#![forbid(unsafe_code)]

use loom_compiler::{
    ModuleSource, Options, Trust, compile,
    language::{
        Hints,
        completion::Data,
        cursor::{Context, context},
        entries::{Entry, Library as DocLibrary},
        index::{Index, Search},
        symbols::{Scope, Symbols},
        units::Units,
    },
    libraries::{Libraries, Library},
};
use loom_tools::docs::catalog;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

fn is_in_string(units: &Units, cursor: usize) -> bool {
    matches!(context(units, cursor), Context::Text(_))
}

fn bundled_index(
    prelude: &str,
    extra_libraries: Vec<Arc<DocLibrary>>,
) -> Index {
    catalog::with(|cat| {
        let mut libraries: Vec<Arc<DocLibrary>> = cat
            .manifests
            .iter()
            .map(|m| Arc::new(DocLibrary::read(m)))
            .collect();
        libraries.extend(extra_libraries);
        let entries = cat.entries.iter().map(Entry::bundled).collect();
        Index::new("", prelude, "", libraries, entries)
    })
}

fn query_with<T>(
    source: &str,
    cursor: usize,
    index: &Index,
    hints: &Hints,
    keys: &[Search],
    trust: Trust,
    libraries: &Libraries,
    resolver: &dyn Fn(&str, Option<&str>) -> Result<ModuleSource, String>,
    has_modules: bool,
    source_id: Option<&str>,
    read: impl FnOnce(&Data<'_>) -> T,
) -> T {
    let units = Units::new(source);
    let symbols = Symbols::new(source, &units);
    let modules = BTreeMap::new();
    read(&Data {
        source,
        units: &units,
        symbols: &symbols,
        index,
        hints,
        localized_keys: &|| keys,
        trust,
        prelude: None,
        libraries,
        modules: &modules,
        resolver,
        has_modules,
        source_id,
        cursor,
    })
}

fn default_index() -> Index {
    bundled_index("", vec![])
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn utf16_offset_of(source: &str, needle: &str) -> usize {
    let byte = source.find(needle).expect(needle);
    utf16_len(&source[..byte])
}

fn utf16_rfind_in(source: &str, context_str: &str, name: &str) -> usize {
    let ctx_byte = source.find(context_str).expect(context_str);
    let rel = context_str.rfind(name).expect(name);
    utf16_len(&source[..ctx_byte + rel])
}

fn compile_ok(source: &str) {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).unwrap();
}

#[test]
fn changing_permissions_and_host_vocabulary_refreshes_completions() {
    let manifest_json = r#"{"name":"desk","summary":"","functions":[{"name":"desk.status","kind":"pure","access":"user","permission":"read","summary":"Status"}]}"#;
    let parsed_manifest = loom_compiler::json::parse(manifest_json).unwrap();
    let mut libs = Libraries::standard();
    libs.declare(Library::from_json(manifest_json).unwrap());

    let make_index = |grants: &[&str]| {
        let mut lib = DocLibrary::declared(&parsed_manifest);
        lib.functions.retain(|item| {
            item.permission
                .as_deref()
                .is_none_or(|w| w.is_empty() || grants.contains(&w))
        });
        bundled_index("", vec![Arc::new(lib)])
    };

    let labels = |source: &str, index: &Index, hints: &Hints| -> Vec<String> {
        query_with(
            source,
            utf16_len(source),
            index,
            hints,
            &[],
            Trust::User,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1.into_iter().map(|i| i.label).collect(),
        )
    };

    let mut hints = Hints::default();
    hints.images = vec![Search::new("page")];

    let call = "import desk\nText(str(desk.st";
    assert!(!labels(call, &make_index(&[]), &hints).contains(&"status".to_owned()));
    assert!(labels(call, &make_index(&["read"]), &hints).contains(&"status".to_owned()));
    assert!(!labels(call, &make_index(&[]), &hints).contains(&"status".to_owned()));

    let base_index = make_index(&[]);
    assert_eq!(labels("Image(\"pa", &base_index, &hints), ["page"]);
    hints.images = vec![Search::new("paper")];
    assert_eq!(labels("Image(\"pa", &base_index, &hints), ["paper"]);

    hints.points = vec![Entry::new(
        "panel",
        "string",
        "Panels",
        "panel",
        "Open a panel",
    )];
    assert_eq!(labels("context.point == \"pa", &base_index, &hints), ["panel"]);
    hints.points.clear();
    assert_eq!(labels("context.point == \"pa", &base_index, &hints), Vec::<String>::new());
}

#[test]
fn signature_help_tracks_declarations_across_edits() {
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let help = |source: &str| {
        query_with(
            source,
            utf16_len(source),
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.help(d.cursor),
        )
    };
    let call = "Text(\"new";
    let builtin = help(call).unwrap();
    let helper = "func /* note */ Text(label) = label\n";
    let component = "component\r\nText(caption) { Spacer() }\n";
    for (prefix, name) in [
        (helper.to_owned(), "label"),
        (format!("{helper}{component}"), "caption"),
        (component.to_owned(), "caption"),
    ] {
        let source = format!("{prefix}{call}");
        let found = help(&source).unwrap();
        assert_eq!(found.entry.parameters.first().map(|p| p.name.as_str()), Some(name));
        assert_eq!(found.active, 0);
        let again = help(call).unwrap();
        assert_eq!(again.entry.signature, builtin.entry.signature);
        assert_eq!(again.active, builtin.active);
    }
}

#[test]
fn completion_initials_keep_word_breaks_and_whole_characters() {
    let cases = [
        ("", ""),
        ("__Chat..Preview--Title_", "cpt"),
        ("URLRequest.image2D_Light-mode", "uilm"),
        ("userID9Next.File_name", "uifn"),
        ("9Patch.+Badge", "9+"),
        ("HTTPServer.fooBARBaz", "hfb"),
        ("plain.E\u{301}cran-Язык", "pe\u{301}я"),
        ("Chat.👩🏽‍💻-Title", "c👩🏽‍💻t"),
        ("Row.\r\nNext", "r\r\n"),
    ];
    for (name, expected) in cases {
        let search = Search::new(name);
        assert_eq!(search.initials.as_bytes(), expected.as_bytes(), "{name}");
    }
}

#[test]
fn localization_initials_keep_rank_and_insertion_order() {
    let names = [
        "a_scpt_tail",
        "Settings.ChatPreview.Title",
        "SCPTBranch",
        "SCPT",
        "Settings_chat-Preview.Title",
        "scpt_extra",
    ];
    let keys: Vec<Search> = names.iter().map(|n| Search::new(n)).collect();
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let source = "l10n(\"scpt";
    let (range, items) = query_with(
        source,
        utf16_len(source),
        &index,
        &hints,
        &keys,
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.complete(),
    );
    assert_eq!(range, 6..10);
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        labels,
        [names[3], names[5], names[2], names[1], names[4], names[0]]
    );
    assert!(
        items
            .iter()
            .all(|i| i.insert == i.label && i.doc.name == i.label)
    );
}

#[test]
fn document_symbols_keep_exact_utf16_locations_for_nfc_and_nfd_and_edits() {
    let suffix = "\r\nstate picked: int = 0\r\nText(picked)";
    let composed = format!("// Café 👩🏽‍💻{suffix}");
    let decomposed = format!("// Cafe\u{301} 👩🏽‍💻{suffix}");
    let state_entry = |source: &str| {
        let units = Units::new(source);
        let symbols = Symbols::new(source, &units);
        symbols
            .document_entries()
            .find(|e| e.name == "picked" && e.kind == "state")
            .unwrap()
    };
    let original = state_entry(&composed);
    let fresh = state_entry(&decomposed);
    assert_ne!(fresh.declaration, original.declaration);
    let edited = decomposed.replace("int = 0", "string = \"sample\"");
    let updated = state_entry(&edited);
    assert_eq!(updated.signature, "state picked: string");
}

#[test]
fn completion_respects_block_comments_and_raw_strings() {
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let items_at_end = |source: &str| {
        query_with(
            source,
            utf16_len(source),
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1,
        )
    };
    let in_string_at = |source: &str, cursor: usize| {
        let units = Units::new(source);
        is_in_string(&units, cursor)
    };
    assert!(items_at_end("/* VSt").is_empty());
    assert!(items_at_end("/*\nVSt").is_empty());
    assert!(
        items_at_end("/* \" */ VSt")
            .iter()
            .any(|i| i.label == "VStack")
    );
    assert!(items_at_end("/* \" */ // VSt").is_empty());
    let inside_raw = "Text(\"\"\"\nVSt";
    assert!(in_string_at(inside_raw, utf16_len(inside_raw)));
    assert!(items_at_end(inside_raw).is_empty());
    assert!(
        items_at_end("Text(\"\"\"\n\"\"\" )\nVSt")
            .iter()
            .any(|i| i.label == "VStack")
    );
}

#[test]
fn the_cursor_is_found_in_text_of_every_width() {
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    for word in ["a", "é", "e\u{301}", "Привет", "你好", "👩🏽‍💻", "\\\"", "\\👩🏽‍💻"] {
        let comment = format!("/* {word} VStack \" */");
        let call = " Text(";
        let string = format!("\"{word}");
        let rest = "\")\r\nVSt";
        let source = format!("{comment}{call}{string}{rest}");
        let units = Units::new(&source);
        let opened = utf16_len(&comment) + utf16_len(call);
        let string_len = utf16_len(&string);
        for cursor in 0..=utf16_len(&source) {
            assert_eq!(
                is_in_string(&units, cursor),
                cursor > opened && cursor <= opened + string_len,
                "{word} {cursor}"
            );
        }
        assert!(
            query_with(
                &source,
                utf16_len(word) + 6,
                &index,
                &hints,
                &[],
                Trust::App,
                &libs,
                &|p, _| Err(p.into()),
                false,
                None,
                |d| d.documentation(),
            )
            .is_none()
        );
        let extended = format!("{source}ack");
        assert!(
            query_with(
                &extended,
                utf16_len(&source),
                &index,
                &hints,
                &[],
                Trust::App,
                &libs,
                &|p, _| Err(p.into()),
                false,
                None,
                |d| d.documentation(),
            )
            .is_some()
        );
        assert!(
            query_with(
                &source,
                utf16_len(&comment) - 2,
                &index,
                &hints,
                &[],
                Trust::App,
                &libs,
                &|p, _| Err(p.into()),
                false,
                None,
                |d| d.complete().1,
            )
            .is_empty()
        );
        assert!(
            query_with(
                &source,
                utf16_len(&source),
                &index,
                &hints,
                &[],
                Trust::App,
                &libs,
                &|p, _| Err(p.into()),
                false,
                None,
                |d| d.complete().1,
            )
            .iter()
            .any(|i| i.label == "VStack")
        );
    }
}

#[test]
fn a_string_goes_on_after_its_interpolation() {
    for (source, in_string) in [
        (r#"Text("a \(f("#, false),
        (r#"Text("a \(f(b)"#, false),
        (r#"Text("a \(f(b))"#, true),
        (r#"Text("a \(f("b")) c"#, true),
        (r#"Text("a \(f(b)) c")"#, false),
    ] {
        let units = Units::new(source);
        assert_eq!(
            is_in_string(&units, utf16_len(source)),
            in_string,
            "{source}"
        );
    }
}

#[test]
fn a_prelude_that_only_looks_the_same_is_read_again() {
    let hints = Hints::default();
    let libs = Libraries::standard();
    for name in ["Caf\u{e9}", "Cafe\u{301}", "Caf\u{e9}"] {
        let index = bundled_index(&format!("component {name}() {{ Text(\"a\") }}"), vec![]);
        let labels: Vec<Vec<u8>> = query_with(
            "Caf",
            3,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1.into_iter().map(|i| i.label.into_bytes()).collect(),
        );
        assert!(labels.contains(&name.as_bytes().to_vec()), "{name}");
    }
}

#[test]
fn completion_works_below_an_unclosed_string() {
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    for unclosed in [r#"Text("Hello)"#, r#"Text("Hello \(name)"#, r#"Text("Hello \(name")"#] {
        for ending in ["\n", "\r\n"] {
            let source = format!("VStack {{{ending}{unclosed}{ending}VSt");
            let items = query_with(
                &source,
                utf16_len(&source),
                &index,
                &hints,
                &[],
                Trust::App,
                &libs,
                &|p, _| Err(p.into()),
                false,
                None,
                |d| d.complete().1,
            );
            assert!(items.iter().any(|i| i.label == "VStack"), "{source}");
            let units = Units::new(&source);
            assert!(!is_in_string(&units, utf16_len(&source)), "{source}");
        }
    }
    let typing = "Text(\"Hello\nText(\"VSt";
    assert!(is_in_string(&Units::new(typing), utf16_len(typing)));
    let escaped = "Text(\"Hello\\\nVSt";
    assert!(!is_in_string(&Units::new(escaped), utf16_len(escaped)));
}

#[test]
fn module_entries_preserve_first_import_and_search_order() {
    let source = concat!(
        "import z from \"loom:vec3\"\n",
        "import z from \"./z.loom\"\n",
        "import z from \"./later.loom\"\n",
        "import \"./direct.loom\"\n",
        "import a from \"./a.loom\"\n",
        "Text(\"example\")",
    );
    let requests = RefCell::new(Vec::new());
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let resolver = |path: &str, importer: Option<&str>| -> Result<ModuleSource, String> {
        requests.borrow_mut().push(path.to_owned());
        assert_eq!(importer, Some("screen.loom"));
        Ok(ModuleSource { id: path.to_owned(), text: "func entry() = 0".to_owned() })
    };
    let items = query_with(
        source,
        0,
        &index,
        &hints,
        &[],
        Trust::App,
        &libs,
        &resolver,
        true,
        Some("screen.loom"),
        |d| d.browser_modules(),
    );
    let names: Vec<String> = items
        .iter()
        .map(|item| {
            let sig = item.doc.signature.strip_prefix("let ").unwrap_or(&item.doc.signature);
            sig.split('(').next().unwrap_or(&item.doc.name).to_owned()
        })
        .collect();
    assert_eq!(requests.borrow().as_slice(), ["./direct.loom", "./a.loom"]);
    assert_eq!(&names[..2], ["entry", "a.entry"]);
    assert!(names[2..].iter().all(|n| n.starts_with("z.")));
    assert!(names.iter().any(|n| n == "z.lerp"));
    assert!(!names.iter().any(|n| n == "z.entry"));
}

#[test]
fn module_entries_use_current_files_on_each_read() {
    let source = "import sample from \"./sample.loom\"\nText(\"unfinished";
    let reads = RefCell::new(0usize);
    let module = RefCell::new("func initial() = 0".to_owned());
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let resolver = |path: &str, _importer: Option<&str>| -> Result<ModuleSource, String> {
        *reads.borrow_mut() += 1;
        Ok(ModuleSource { id: path.to_owned(), text: module.borrow().clone() })
    };
    let read_names = || {
        query_with(
            source,
            0,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &resolver,
            true,
            None,
            |d| d.browser_modules(),
        )
        .into_iter()
        .map(|item| {
            let sig = item.doc.signature.strip_prefix("let ").unwrap_or(&item.doc.signature);
            sig.split('(').next().unwrap_or(&item.doc.name).to_owned()
        })
        .collect::<Vec<_>>()
    };
    assert!(read_names().contains(&"sample.initial".to_owned()));
    assert_eq!(*reads.borrow(), 1);
    *module.borrow_mut() = "func changed() = 0".to_owned();
    assert_eq!(read_names(), ["sample.changed"]);
    assert_eq!(*reads.borrow(), 2);
}

#[test]
fn container_size_shows_the_width_parameter_and_optional_result() {
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let prefix = "import text\nText(str(text.";
    let typing = format!("{prefix}containerS");
    let call = format!("{prefix}containerSize(\"Sample\", 13, ");
    let help = query_with(
        &call,
        utf16_len(&call),
        &index,
        &hints,
        &[],
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.help(d.cursor),
    )
    .unwrap();
    assert_eq!(
        help.entry
            .parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["text", "font", "maxWidth"]
    );
    assert_eq!(
        help.entry
            .parameters
            .iter()
            .map(|p| p.is_optional)
            .collect::<Vec<_>>(),
        [false, true, true]
    );
    assert_eq!(help.active, 2);
    assert_eq!(help.entry.returns.as_deref(), Some("[number]?"));

    let suggestions: Vec<_> = query_with(
        &typing,
        utf16_len(&typing),
        &index,
        &hints,
        &[],
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.complete().1,
    )
    .into_iter()
    .filter(|i| i.label == "containerSize")
    .collect();
    let full_call = format!("{call}100)))");
    let hover = query_with(
        &full_call,
        utf16_len(prefix),
        &index,
        &hints,
        &[],
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.documentation(),
    )
    .unwrap();
    assert_eq!(
        suggestions.iter().map(|s| s.doc.signature.as_str()).collect::<Vec<_>>(),
        [help.entry.signature.as_str()]
    );
    assert_eq!(suggestions[0].doc.signature, help.entry.signature);
    assert_eq!(hover.1.signature, help.entry.signature);
    assert_eq!(hover.1.returns, help.entry.returns);
}

#[test]
fn lambda_parameters_and_caught_errors_are_offered_where_they_are_bound() {
    let source = r#"type Person { name: string, online: bool }
state people: [Person] = []
state person: [string] = []
state failure = "none"
async func refresh() { emit("refresh") }
on load() {
    try { await refresh() } catch failure { emit("failed", failure) }
    emit("done", failure)
}
VStack {
    Text(join(map(filter(people, person => person.online), person => person.name), ", "))
    Text(str(reduce(people, 0, (total, person, place) => total + place)))
    let greeting = person => "Hello " + person.name
    Text(str(count(person)) + greeting(first(people)))
    Text(join(map(person, time => time.upper()), ","))
}"#;
    compile_ok(source);
    let units = Units::new(source);
    let symbols = Symbols::new(source, &units);
    let names = |name: &str, context_str: &str| -> Vec<&str> {
        symbols
            .locals_at(utf16_rfind_in(source, context_str, name))
            .into_iter()
            .map(|l| l.name.as_str())
            .collect()
    };
    assert_eq!(names("person", "person => person.online"), ["person"]);
    assert_eq!(names("person", "person => person.name)"), ["person"]);
    assert_eq!(names("total", "=> total + place"), ["total", "person", "place"]);
    assert_eq!(names("person", "\"Hello \" + person.name"), ["greeting", "person"]);
    assert_eq!(names("person", "str(count(person))"), ["greeting"]);
    assert_eq!(names("failure", "\"failed\", failure"), ["failure"]);
    assert_eq!(names("failure", "\"done\", failure"), Vec::<&str>::new());
}

#[test]
fn a_lambda_parameter_hides_the_state_or_library_with_its_name() {
    let source = r#"type Person { name: string, online: bool }
state people: [Person] = []
state person: [string] = []
state failure = "none"
async func refresh() { emit("refresh") }
on load() {
    try { await refresh() } catch failure { emit("failed", failure) }
    emit("done", failure)
}
VStack {
    Text(join(map(filter(people, person => person.online), person => person.name), ", "))
    Text(str(reduce(people, 0, (total, person, place) => total + place)))
    let greeting = person => "Hello " + person.name
    Text(str(count(person)) + greeting(first(people)))
    Text(join(map(person, time => time.upper()), ","))
}"#;
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let labels_after = |ctx: &str| -> Vec<String> {
        let byte = source.find(ctx).expect(ctx) + ctx.len();
        query_with(
            source,
            utf16_len(&source[..byte]),
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1.into_iter().map(|i| i.label).collect(),
        )
    };
    assert_eq!(labels_after("person => person."), ["name", "online"]);
    assert_eq!(labels_after("\"Hello \" + person.n"), ["name", "online"]);
    assert_eq!(
        labels_after("time => time.up").first().map(String::as_str),
        Some("upper")
    );
    for (name, ctx, declaration) in [
        ("person", "person => person.online", "person => person.online"),
        ("failure", "\"failed\", failure", "failure { emit"),
        ("failure", "\"done\", failure", "failure = \"none\""),
        ("person", "str(count(person))", "person: [string]"),
    ] {
        let at = utf16_rfind_in(source, ctx, name);
        let (doc_decl, doc_sig) = query_with(
            source,
            at,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| {
                let (_, doc) = d.documentation().expect(ctx);
                let range = doc.declaration.clone().or_else(|| {
                    d.symbols
                        .document_entries()
                        .find(|e| e.name == doc.name && e.kind == doc.kind)
                        .and_then(|e| e.declaration)
                });
                (range, doc.signature.clone())
            },
        );
        let decl_start = utf16_offset_of(source, declaration);
        assert_eq!(doc_decl, Some(decl_start..decl_start + utf16_len(name)), "{ctx} ({doc_sig})");
    }
}

#[test]
fn hover_fields_never_show_a_state_or_modifier_with_their_name() {
    let source = r##"enum Tab { all, unread }
type Message { body: string, count: int }
type Chat { title: string, message: Message, tab: Tab }
state title = "Inbox"
state unread = 3
state spacing = 4
state chat: Chat = ["title": "", "message": ["body": "", "count": 0], "tab": .unread]
state rows = [["id": 1, "title": "One", "accent": "#ff0000"]]
component Row(title: string, note = "") { Text(title) }
VStack(spacing: 8) {
    for row in rows key row.id {
        Row(title: row.title)
        Text(row["title"]).color(row.accent).id("label")
    }
    for title in ["a"] { Text(title) }
    Text(chat.message.body + str(chat.message.count) + str(rows.count))
    Text(first(rows).title + rows[0].title + (rows[0]?.title ?? title))
}"##;
    compile_ok(source);
    let index = default_index();
    let mut hints = Hints::default();
    hints.colors = vec!["accent".to_owned()];
    let libs = Libraries::standard();
    let hover = |ctx: &str, word: &str| {
        let ctx_byte = source.find(ctx).expect(ctx);
        let word_rel = ctx.find(word).expect(word);
        let start = utf16_len(&source[..ctx_byte + word_rel]);
        query_with(
            source,
            start + 1,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.documentation(),
        )
    };
    for (ctx, word) in [
        ("Row(title: row.title)", "title)"),
        ("row.id {", "id"),
        ("row.accent", "accent"),
        ("first(rows).title", "title"),
        ("rows[0].title", "title"),
        ("rows[0]?.title", "title"),
    ] {
        assert!(hover(ctx, word).is_none(), "{ctx}");
    }
    assert_eq!(hover("chat.message.body", "body").unwrap().1.signature, "body: string");
    assert_eq!(hover("chat.message.count", "count").unwrap().1.signature, "count: int");
    assert_eq!(hover("rows.count", "count").unwrap().1.kind, "stdlib");
    assert_eq!(hover(".id(\"label\")", "id").unwrap().1.kind, "modifier");
    assert_eq!(hover("\"tab\": .unread", "unread").unwrap().1.kind, "enumCase");
}

#[test]
fn hover_labels_and_declarations_show_their_own_entry() {
    let source = r##"enum Tab { all, unread }
type Message { body: string, count: int }
type Chat { title: string, message: Message, tab: Tab }
state title = "Inbox"
state unread = 3
state spacing = 4
state chat: Chat = ["title": "", "message": ["body": "", "count": 0], "tab": .unread]
state rows = [["id": 1, "title": "One", "accent": "#ff0000"]]
component Row(title: string, note = "") { Text(title) }
VStack(spacing: 8) {
    for row in rows key row.id {
        Row(title: row.title)
        Text(row["title"]).color(row.accent).id("label")
    }
    for title in ["a"] { Text(title) }
    Text(chat.message.body + str(chat.message.count) + str(rows.count))
    Text(first(rows).title + rows[0].title + (rows[0]?.title ?? title))
}"##;
    let index = default_index();
    let mut hints = Hints::default();
    hints.colors = vec!["accent".to_owned()];
    let libs = Libraries::standard();
    let hover = |ctx: &str, word: &str| {
        let ctx_byte = source.find(ctx).expect(ctx);
        let word_rel = ctx.find(word).expect(word);
        let start = utf16_len(&source[..ctx_byte + word_rel]);
        query_with(
            source,
            start + 1,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.documentation(),
        )
    };
    let (_, label) = hover("Row(title: row.title)", "title").unwrap();
    assert_eq!(label.signature, "title: string");
    let row_start = utf16_offset_of(source, "Row");
    assert_eq!(label.declaration, Some(row_start..row_start + 3));
    assert_eq!(hover("VStack(spacing: 8)", "spacing").unwrap().1.category, "VStack");
    assert!(hover("type Chat { title: string", "title").is_none());
    for (ctx, word) in [
        ("Row(title: string", "title"),
        ("for title in", "title"),
        ("for row in", "row"),
    ] {
        let (range, declaration) = hover(ctx, word).expect(ctx);
        assert_eq!(declaration.declaration, Some(range), "{ctx}");
    }
    assert_eq!(hover("?? title", "title").unwrap().1.signature, "state title");
}

#[test]
fn loop_key_completion_knows_item_and_index_and_hides_item_in_collection() {
    let declarations = concat!(
        "type Message { id: string, text: string }\n",
        "state messages: [Message] = []\n",
        "state message = \"draft\"\n",
        "state key = \"text\"\n\n",
    );
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    for (use_str, label) in [
        ("VStack { for message in messages key mess§age.id { Text(message.text) } }", "message"),
        ("VStack { for message, place in messages key pla§ce { Text(message.text) } }", "place"),
        ("VStack { for message, place in slice(messages, 0, 9) id pla§ce { Text(message.text) } }", "place"),
        ("VStack { ForEach message in messages key message.te§xt { Text(message.text) } }", "text"),
        ("VStack { for message, place in messages key pla§", "place"),
    ] {
        let marked = format!("{declarations}{use_str}");
        let (before, after) = marked.split_once('§').unwrap();
        let source = format!("{before}{after}");
        let caret = utf16_len(before);
        let items = query_with(
            &source,
            caret,
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1,
        );
        assert_eq!(items.first().map(|i| i.label.as_str()), Some(label), "{use_str}");
    }

    let source = format!(
        "{declarations}VStack {{ for message in messages key message.id {{ Text(message.text) }} }}\nText(message)"
    );
    let item_decl = utf16_offset_of(&source, "message in");
    let state_decl = utf16_offset_of(&source, "message =");
    for (reference, declaration) in [
        ("message.id", item_decl),
        ("message.text", item_decl),
        ("message)", state_decl),
    ] {
        let byte = source.rfind(reference).expect(reference);
        let doc_decl = query_with(
            &source,
            utf16_len(&source[..byte]),
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| {
                let (_, doc) = d.documentation().expect(reference);
                doc.declaration.clone().or_else(|| {
                    d.symbols
                        .document_entries()
                        .find(|e| e.name == doc.name && e.kind == doc.kind)
                        .and_then(|e| e.declaration)
                })
            },
        );
        assert_eq!(doc_decl, Some(declaration..declaration + 7), "{reference}");
    }

    for use_str in [
        "for entry in key {",
        "for entry in [key, message] {",
        "for entry in filter(messages, x => x.text != key) {",
    ] {
        let source = format!("{declarations}VStack {{ {use_str} Text(\"\") }} }}");
        let units = Units::new(&source);
        let symbols = Symbols::new(&source, &units);
        let collection = utf16_offset_of(&source, "entry in ") + 9;
        let end = utf16_offset_of(&source, " { Text");
        assert!(
            !(collection..=end)
                .any(|offset| symbols.locals_at(offset).iter().any(|l| l.name == "entry")),
            "{use_str}"
        );
    }
}

#[test]
fn action_block_completion_scopes_modifiers_and_argument_blocks() {
    let scope_of = |marked: &str| {
        let (before, after) = marked.split_once('§').unwrap();
        let source = format!("{before}{after}");
        let units = Units::new(&source);
        let symbols = Symbols::new(&source, &units);
        symbols.scope(utf16_len(before), &units)
    };
    let action_modifiers = [
        "onTap", "onChange", "onMenu", "onLongPress", "onDoubleTap", "onMagnify", "onRotate",
        "onPress", "onScroll", "onLook", "onHover", "onDrag", "onSwipe", "onSwipeDrag",
        "onFocus", "onLink", "onTextAction", "onRemove", "onLimit", "onScrub", "onPage", "onDrop",
        "onDropHover", "onZoom", "onZoomOut", "reveal", "onReveal", "accessibilityAction",
        "onAccessibilityAction", "onAccessibilityPress", "onAppear", "onDisappear", "onFlight",
        "onMove",
    ];
    for name in action_modifiers {
        assert_eq!(scope_of(&format!("Text(\"\").{name} {{ § }}")), Scope::Action, "{name}");
        assert_eq!(scope_of(&format!("Text(\"\").{name}(1) {{ § }}")), Scope::Action, "{name}");
    }
    assert_eq!(scope_of("Text(\"\").overlay { § }"), Scope::View);

    for call in [
        r#"Button("a", action: { § })"#,
        r#"Text("a", onTap: { if true { § } })"#,
        "Text(\"\").onTap({ § })",
        r#"Text("").reveal(trailing: [["id": "a"]], { § })"#,
        "Toggle(value: true, onChange: { § })",
    ] {
        compile_ok(&call.replace('§', "emit(\"a\")"));
        assert_eq!(scope_of(call), Scope::Action, "{call}");
    }
    assert_eq!(
        scope_of("state item = [\"id\": 1]\nText(str({ ...item, done: § }))"),
        Scope::TopLevel
    );
    assert_eq!(scope_of("Text(str(1))\nVStack(spacing: 4) { § }"), Scope::View);

    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    let prefix = r#"Button("a", action: { em"#;
    let source = format!("{prefix} }})");
    let items = query_with(
        &source,
        utf16_len(prefix),
        &index,
        &hints,
        &[],
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.complete().1,
    );
    assert_eq!(items.first().map(|i| i.label.as_str()), Some("emit"));
}

#[test]
fn member_completion_offers_fields_with_the_caret_inside_a_name() {
    let declarations = concat!(
        "type Message { body: string, bodySize: int, tags: [string] }\n",
        "type Chat { message: Message }\n",
        "state chat: Chat = [\"message\": [\"body\": \"\", \"bodySize\": 0, \"tags\": []]]\n",
        "state chats: [Chat] = []\n\n",
    );
    let index = default_index();
    let hints = Hints::default();
    let libs = Libraries::standard();
    for (use_str, fields) in [
        (r#"VStack { if chat.message.bo§dy == "" { Text("") } }"#, &["body", "bodySize"][..]),
        (r#"VStack { if chat.message.§body == "" { Text("") } }"#, &["body", "bodySize", "tags"]),
        (r#"VStack { if chat.message.body§ == "" { Text("") } }"#, &["body", "bodySize"]),
        ("VStack { for tag in chat.message.ta§gs key tag { Text(tag) } }", &["tags"]),
        ("VStack { for chat in slice(sortBy(chats, x => x.message.bo§dy), 0, 9) { Text(chat.message.body) } }", &["body", "bodySize"]),
        ("Text(chat.message.bo§dy)", &["body", "bodySize"]),
        ("Text(true ? chat.message.bo§dy)", &["body", "bodySize"]),
        ("Text(chat.message.bo§dy]", &["body", "bodySize"]),
    ] {
        let marked = format!("{declarations}{use_str}");
        let (before, after) = marked.split_once('§').unwrap();
        let source = format!("{before}{after}");
        let items = query_with(
            &source,
            utf16_len(before),
            &index,
            &hints,
            &[],
            Trust::App,
            &libs,
            &|p, _| Err(p.into()),
            false,
            None,
            |d| d.complete().1,
        );
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        let kinds: HashSet<&str> = items.iter().map(|i| i.kind).collect();
        assert_eq!(labels, fields, "{use_str}");
        assert_eq!(kinds, HashSet::from(["field"]), "{use_str}");
    }
}

#[test]
fn typed_at_cursor_resolves_prelude_module_and_builtin_date_members_without_local_type_or_enum() {
    let prelude_source = concat!(
        "type Account { handle: string, verified: bool }\n",
        "enum Filter { all, unread }\n",
    );
    let prelude = loom_compiler::Prelude::parse(prelude_source).unwrap();
    let index = bundled_index(prelude_source, vec![]);
    let hints = Hints::default();
    let libs = Libraries::standard();
    let modules = BTreeMap::new();

    for (marked, expected) in [
        (
            "state account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.§)",
            &["handle", "verified"][..],
        ),
        (
            "state filter: Filter = .§\nText(\"a\")",
            &["all", "unread"][..],
        ),
    ] {
        assert!(!marked.contains("type") && !marked.contains("enum"), "{marked}");
        let (before, after) = marked.split_once('§').unwrap();
        let source = format!("{before}{after}");
        let units = Units::new(&source);
        let symbols = Symbols::new(&source, &units);
        let data = Data {
            source: &source,
            units: &units,
            symbols: &symbols,
            index: &index,
            hints: &hints,
            localized_keys: &|| &[],
            trust: Trust::App,
            prelude: Some(&prelude),
            libraries: &libs,
            modules: &modules,
            resolver: &|p, _| Err(p.into()),
            has_modules: false,
            source_id: None,
            cursor: utf16_len(before),
        };
        let (_, items) = data.typed_at_cursor().expect(marked);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, expected, "{marked}");
    }

    let default_idx = default_index();
    let calls = RefCell::new(0usize);
    let resolver = |path: &str, _: Option<&str>| -> Result<ModuleSource, String> {
        *calls.borrow_mut() += 1;
        if path == "./models.loom" {
            Ok(ModuleSource {
                id: path.into(),
                text: prelude_source.into(),
            })
        } else {
            Err(path.into())
        }
    };
    let module_marked = "import \"./models.loom\"\nstate account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.ha§)";
    assert!(!module_marked.contains("type") && !module_marked.contains("enum"));
    let (before, after) = module_marked.split_once('§').unwrap();
    let module_source = format!("{before}{after}");
    let (_, items) = query_with(
        &module_source,
        utf16_len(before),
        &default_idx,
        &hints,
        &[],
        Trust::App,
        &libs,
        &resolver,
        true,
        Some("screen.loom"),
        |d| d.typed_at_cursor().unwrap(),
    );
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["handle", "verified"]);
    assert!(*calls.borrow() > 0);

    for view in ["Text(\"Draft\").pad", "VStack { Text(\"🌙\").pad}"] {
        *calls.borrow_mut() = 0;
        let source = format!("import \"./models.loom\"\n{view}");
        let (_, items) = query_with(
            &source,
            utf16_offset_of(&source, ".pad") + 4,
            &default_idx,
            &hints,
            &[],
            Trust::App,
            &libs,
            &resolver,
            true,
            Some("screen.loom"),
            |d| d.complete(),
        );
        assert!(items.iter().any(|i| i.label == "padding"), "{view}");
        assert_eq!(*calls.borrow(), 1, "{view}");
    }

    let date_marked = "state d: date? = dateParse(\"2026-01-01\")\nText(d.se§)";
    assert!(!date_marked.contains("type") && !date_marked.contains("enum"));
    let (before, after) = date_marked.split_once('§').unwrap();
    let date_source = format!("{before}{after}");
    let (_, items) = query_with(
        &date_source,
        utf16_len(before),
        &default_idx,
        &hints,
        &[],
        Trust::App,
        &libs,
        &|p, _| Err(p.into()),
        false,
        None,
        |d| d.typed_at_cursor().unwrap(),
    );
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["seconds"]);

    *calls.borrow_mut() = 0;
    let plain_marked = "state count = 1\nText(count.§)";
    let (before, after) = plain_marked.split_once('§').unwrap();
    let plain_source = format!("{before}{after}");
    let none = query_with(
        &plain_source,
        utf16_len(before),
        &default_idx,
        &hints,
        &[],
        Trust::App,
        &libs,
        &resolver,
        false,
        None,
        |d| d.typed_at_cursor(),
    );
    assert!(none.is_none());
    assert_eq!(*calls.borrow(), 0);
}

#[test]
fn a_table_of_descriptions_keeps_pipes_in_code_and_every_line_ending() {
    use loom_compiler::language::entries::{cells, table};
    let row = r"| `Row` | `a | b` | ``c | `d` | e`` and x\|y trailing |";
    assert_eq!(
        cells(row),
        [
            "",
            "`Row`",
            "`a | b`",
            "``c | `d` | e`` and x|y trailing",
            ""
        ]
    );
    assert_eq!(
        cells("| `Row` | lone ` tick | kept |"),
        ["", "`Row`", "lone ` tick", "kept", ""]
    );
    let strip = table("| `ColorStrip(a:)` | transition `softGrow|softShrink` and trailing text |");
    assert_eq!(
        strip["ColorStrip"],
        "transition `softGrow|softShrink` and trailing text"
    );
    let text = "| Component | Call | Text |\n|---|---|---|\n| `Foo` | `Foo` | First |\n| `Bar` | `Bar` | Second |\n";
    assert_eq!(table(text).len(), 2);
    assert_eq!(table(&text.replace('\n', "\r\n")), table(text));
}
