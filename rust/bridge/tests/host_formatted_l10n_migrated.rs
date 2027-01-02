#![forbid(unsafe_code)]

use loom_compiler::{Options, Trust as CompileTrust, compile, libraries::Libraries, source_index};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    environment::Environment,
    format::fill,
    layout::tree::Kind,
    model::{SlotId, Trust},
    session::{Event, Input, Session},
};
use std::sync::{Arc, Mutex};

fn compile_doc(source: &str) -> Vec<u8> {
    let libraries = Libraries::standard();
    let options = Options {
        trust: CompileTrust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).unwrap().document.encoded().unwrap()
}

fn texts(session: &Session<'_>) -> Vec<String> {
    let values = session.values();
    session
        .instances()
        .iter()
        .filter(|item| item.kind == Kind::Text as u8)
        .map(|item| {
            item.properties
                .slice(session.properties())
                .unwrap_or_default()
                .iter()
                .rev()
                .find(|p| p.key == 0 && p.action.is_none())
                .map(|p| values.text(p.value).unwrap())
                .unwrap_or_default()
        })
        .collect()
}

type FormatCalls = Arc<Mutex<Vec<(String, Vec<i64>)>>>;

fn plural_environment() -> (Environment<'static>, FormatCalls) {
    let calls: FormatCalls = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&calls);
    let env = Environment::default()
        .with_translation_lookup(|key| {
            Some(if key == "Files_other" { "%d files" } else { key }.to_owned())
        })
        .with_translation_formatting(move |values, key, args| {
            let ints: Vec<i64> = args.iter().filter_map(|&v| values.integer(v)).collect();
            recorded.lock().unwrap().push((key.to_owned(), ints));
            if key != "Files_other" {
                return None;
            }
            let n = args.first().and_then(|&v| values.integer(v))?;
            Some(if n == 1 { "1 file".to_owned() } else { format!("{n} files") })
        });
    (env, calls)
}

#[test]
fn host_formatter_picks_the_plural_form() {
    let bytes = compile_doc("state n = 1\nText(l10n(\"Files_other\", n))");
    let (env, calls) = plural_environment();
    let mut session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session), ["1 file"]);
    session.step(&[Event::Set(SlotId(0), Input::Int(3))]).unwrap();
    assert_eq!(texts(&session), ["3 files"]);
    let log = calls.lock().unwrap();
    assert_eq!(log.last().map(|(k, v)| (k.as_str(), v.as_slice())), Some(("Files_other", &[3][..])));
}

#[test]
fn plurals_still_reach_the_host_when_the_screen_uses_library_functions() {
    let bytes = compile_doc(
        "import format\nstate n = 1\nVStack { Text(format.bytes(1536)); Text(l10n(\"Files_other\", n)) }",
    );
    let (env, calls) = plural_environment();
    let mut session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session), ["1.5 KB", "1 file"]);
    session.step(&[Event::Set(SlotId(0), Input::Int(0))]).unwrap();
    assert_eq!(texts(&session).last().map(String::as_str), Some("0 files"));
    assert_eq!(calls.lock().unwrap().last().map(|(_, v)| v.as_slice()), Some(&[0][..]));
}

#[test]
fn keys_without_arguments_never_reach_the_formatter() {
    let bytes = compile_doc("Text(l10n(\"Title\"))");
    let (env, calls) = plural_environment();
    let session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session), ["Title"]);
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn engine_formatting_runs_when_the_host_declines_and_without_a_host_formatter() {
    let bytes = compile_doc("Text(l10n(\"%2$@ and %1$@\", \"a\", \"b\"))");
    let (env, _) = plural_environment();
    let session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session), ["b and a"]);

    let bytes = compile_doc("Text(l10n(\"K\", 2))");
    let env = Environment::new(&[("K", "%d items")], &[]).unwrap();
    let session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session), ["2 items"]);
}

#[test]
fn plural_and_catalog_lookup_pick_the_same_form_for_signed_counts() {
    let bytes = compile_doc(
        r##"state change = 1
VStack {
    Text(plural(change, "# point", "# points"))
    Text(l10nPlural("Points", change))
}"##,
    );
    let env = Environment::new(
        &[("Points_one", "%d point"), ("Points_other", "%d points")],
        &[],
    )
    .unwrap();
    let mut session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    for (change, expected) in [
        (1, "1 point"),
        (-1, "-1 point"),
        (0, "0 points"),
        (-2, "-2 points"),
        (21, "21 points"),
    ] {
        session.step(&[Event::Set(SlotId(0), Input::Int(change))]).unwrap();
        assert_eq!(texts(&session), [expected, expected]);
    }
}

#[test]
fn static_localization_references_use_the_runtime_plural_key_and_scan_interpolations() {
    let source = r#"state count = 3
state key = "Dynamic"
VStack {
    Text(l10n("Title"))
    Text(l10nPlural("Files", count))
    Text(l10nPlural("Files_other", count))
    Text(l10nPlural(key, count))
    Text(tr("Done"))
}"#;
    let mut refs = Vec::new();
    source_index::scan(source, |key, line| refs.push((key.to_owned(), line)), |_| {}).unwrap();
    let keys: Vec<&str> = refs.iter().map(|(k, _)| k.as_str()).collect();
    let lines: Vec<u32> = refs.iter().map(|(_, l)| *l).collect();
    assert_eq!(keys, ["Title", "Files_other", "Files_other", "Done"]);
    assert_eq!(lines, [4, 5, 6, 8]);

    let bytes = compile_doc(source);
    let (env, calls) = plural_environment();
    let session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[],
        env,
    )
    .unwrap();
    assert_eq!(texts(&session)[1], "3 files");
    assert_eq!(calls.lock().unwrap().first().map(|(k, _)| k.as_str()), Some("Files_other"));

    let interpolated = r#"state count = 3
VStack {
    Text("\(l10n("Title")): \(count)")
    Text("\(tr("Done")) \("(\(l10nPlural("Files", count)))")")
}"#;
    let mut interp_refs = Vec::new();
    source_index::scan(
        interpolated,
        |key, line| interp_refs.push((key.to_owned(), line)),
        |_| {},
    )
    .unwrap();
    let interp_keys: Vec<&str> = interp_refs.iter().map(|(k, _)| k.as_str()).collect();
    let interp_lines: Vec<u32> = interp_refs.iter().map(|(_, l)| *l).collect();
    assert_eq!(interp_keys, ["Title", "Done", "Files_other"]);
    assert_eq!(interp_lines, [3, 4, 4]);
}

#[test]
fn the_engine_fills_long_integers_and_keeps_plain_percent_signs() {
    for (template, args, expected) in [
        ("%ld of %lld", vec!["1", "2"], "1 of 2"),
        ("%2$lld after %1$ld", vec!["1", "2"], "2 after 1"),
        ("%llld %l@ %l", vec!["1"], "%llld %l@ %l"),
        ("100% of %@, {0}%", vec!["a"], "100% of a, a%"),
        ("%2$@/{0}", vec!["", "🌐\0x"], "🌐\0x/"),
    ] {
        let values: Vec<String> = args.into_iter().map(str::to_owned).collect();
        assert_eq!(fill(template, &values).as_deref(), Some(expected));
    }
}

#[test]
fn host_translation_of_rule_arguments_and_plural_fallback() {
    let bytes = compile_doc(
        r#"state output = nil
on one(n) { output = l10n("votes", n ?? 0) }
on many(n) { output = l10nPlural("item", n) }
Spacer()"#,
    );
    let env = Environment::default()
        .with_translation_lookup(|key| Some(if key == "item_other" { "%d items" } else { "View Votes ()" }.to_owned()))
        .with_translation_formatting(|values, key, args| {
            (values.integer(*args.first()?) == Some(87)).then(|| format!("{key} 87"))
        });
    let mut page =
        Session::open_with_environment(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App, &[], &[], env)
            .unwrap();
    for (handler, n, expected) in [("one", 87, "votes 87"), ("many", 87, "item_other 87"), ("many", 3, "3 items")] {
        page.step(&[Event::Handler(handler, &[Input::Int(n)])]).unwrap();
        let loom_runtime::model::Value::String(result) = page.state()[0] else { panic!("missing output") };
        assert_eq!(page.values().string(result).unwrap(), expected);
    }
}

#[test]
fn host_translation_refresh_reaches_a_recycled_row() {
    let bytes = compile_doc(
        r#"state items = []
ScrollView {
    List {
        for it in items key it.id { HStack { Text(it.title); Text(l10n("share")) } }
    }
}"#,
    );
    let titles: Vec<_> = (0..8).map(|i| format!("t{i}")).collect();
    let records: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| [("id", Input::Int(i as i64)), ("title", Input::Text(title))])
        .collect();
    let items: Vec<_> = records.iter().map(|fields| Input::Record(fields)).collect();
    let mut page = Session::open_with_host(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[(SlotId(0), Input::List(&items))],
        &[],
    )
    .unwrap();
    let language =
        |lang: &'static str| Environment::default().with_translation_lookup(move |key| Some(format!("{key}-{lang}")));
    page.refresh_environment(language("en")).unwrap();
    let list = page.instances().iter().find(|i| page.lazy_rows(i.identity).is_some()).unwrap();
    let (list, node) = (list.identity, list.node.0);
    page.step(&[Event::Rows(list, 0..2)]).unwrap();
    assert_eq!(texts(&page), ["t0", "share-en", "t1", "share-en"]);
    page.step(&[Event::Rows(list, 1..2)]).unwrap();
    page.refresh_environment(language("de")).unwrap();
    page.project_changes(&[loom_runtime::session::HostRows::sparse(node, vec![1, 4]).unwrap()]).unwrap();
    assert_eq!(texts(&page), ["t1", "share-de", "t4", "share-de"]);
}
