use super::*;
use loom_compiler::{SyntaxScan, TokenKind};

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> u8 {
        let (first, rest) = self.0.split_first().unwrap();
        self.0 = rest;
        *first
    }

    fn count(&mut self) -> usize {
        let (first, rest) = self.0.split_first_chunk::<4>().unwrap();
        self.0 = rest;
        u32::from_le_bytes(*first) as usize
    }

    fn text(&mut self) -> String {
        let length = self.count();
        let (text, rest) = self.0.split_at(length);
        self.0 = rest;
        str::from_utf8(text).unwrap().to_owned()
    }

    fn some(&mut self) -> Option<String> {
        (self.byte() == 1).then(|| self.text())
    }

    fn range(&mut self) -> Range<usize> {
        let start = self.count();
        start..start + self.count()
    }

    fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.count()).map(|_| read(self)).collect()
    }

    fn entry(&mut self) -> Read {
        let [name, title, kind, signature, category] = std::array::from_fn(|_| self.text());
        let parameters = self.list(|input| {
            let name = input.text();
            let _ = (input.some(), input.some(), input.byte(), input.some());
            name
        });
        let (returns, shape) = (self.some(), self.some());
        let access = self.byte();
        let permission = self.some();
        let [summary, detail] = std::array::from_fn(|_| self.text());
        let (example, insert) = (self.some(), self.some());
        let place = match self.byte() {
            0 => String::new(),
            1 => format!("text {:?}", self.range()),
            2 => format!("library {} {:?}", self.text(), self.some()),
            3 => format!("module {}", self.text()),
            4 => format!("prelude {:?} {}", self.range(), self.text()),
            _ => format!("page {} {}", self.text(), self.text()),
        };
        Read {
            name,
            title,
            kind,
            signature,
            category,
            parameters,
            returns,
            shape,
            access,
            permission,
            summary,
            detail,
            example,
            insert,
            place,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Read {
    name: String,
    title: String,
    kind: String,
    signature: String,
    category: String,
    parameters: Vec<String>,
    returns: Option<String>,
    shape: Option<String>,
    access: u8,
    permission: Option<String>,
    summary: String,
    detail: String,
    example: Option<String>,
    insert: Option<String>,
    place: String,
}

#[derive(Debug, PartialEq)]
struct Row {
    label: String,
    edit: Option<(Range<usize>, String)>,
    entry: Read,
}

#[derive(Debug, PartialEq)]
struct Seen {
    range: Range<usize>,
    rows: Vec<Row>,
    in_string: bool,
    help: Option<(usize, Read)>,
    article: Option<(Range<usize>, Read)>,
}

impl Seen {
    fn row(&self, label: &str) -> &Row {
        self.rows
            .iter()
            .find(|row| row.label == label)
            .unwrap_or_else(|| {
                panic!(
                    "{label}: {:?}",
                    self.rows.iter().map(|row| &row.label).collect::<Vec<_>>()
                )
            })
    }
}

const SHOP: &str = r#"{"name":"shop","summary":"A shop","functions":[
    {"name":"shop.price","kind":"pure","access":"public","parameters":["item"],"returnType":"Price","summary":"The price"},
    {"name":"shop.cart.add","kind":"action","access":"app","parameters":["item"],"permission":"cart","summary":"Adds an item"}]}"#;

fn editor(trust: u8, more: &str) -> Editor {
    Editor::new(
        format!(r#"{{"name":"host","trust":{trust},"keys":[],"libraries":[{SHOP}]{more}}}"#)
            .as_bytes(),
    )
    .unwrap()
}

fn module(kind: u32, question: Vec<u8>) -> Option<Vec<u8>> {
    assert_eq!(kind, 1);
    let question = json::read(&question, 16, 8, true).unwrap();
    let text = "component Card(title: string) { Text(title) }\\ntype Tile { name: string }\\nlet gap: int = 3";
    Some(
        format!(
            r#"{{"id":{:?},"text":"{text}"}}"#,
            question.string("path").unwrap()
        )
        .into_bytes(),
    )
}

fn question(source: &str) -> Question<'_> {
    Question {
        source,
        id: None,
        has_modules: true,
        place: None,
        call: None,
        pointer: None,
        search: None,
        marks: &[],
    }
}

fn at(editor: &Editor, marked: &str) -> Seen {
    let place = marked.split('§').next().unwrap().encode_utf16().count();
    let source = marked.replace('§', "");
    let answer = editor.answer(
        &Question {
            place: Some(place),
            call: Some(place),
            pointer: Some(place),
            ..question(&source)
        },
        &module,
    );
    let mut input = Reader(&answer);
    assert!(input.list(Reader::range).is_empty());
    let seen = Seen {
        range: input.range(),
        rows: input.list(|input| {
            let label = input.text();
            let _ = (input.text(), input.text(), input.text(), input.byte());
            let edit = (input.byte() == 1).then(|| (input.range(), input.text()));
            Row {
                label,
                edit,
                entry: input.entry(),
            }
        }),
        in_string: input.byte() == 1,
        help: (input.byte() == 1).then(|| (input.count(), input.entry())),
        article: (input.byte() == 1).then(|| (input.range(), input.entry())),
    };
    assert!(input.0.is_empty());
    seen
}

#[test]
fn signature_help_keeps_the_component_labels_and_view_hints() {
    let more =
        r#","prelude":"component ToggleRow(title: string, on: bool = false) { Text(title) }""#;
    let editor = editor(2, more);
    for (source, name, parameters, active) in [
        ("ToggleRow(§", "ToggleRow", &["title", "on"][..], 0),
        (
            "component Own(a: int, b: int) { }\nOwn(1, §",
            "Own",
            &["a", "b"],
            1,
        ),
        ("Image(§", "Image", &["name"], 0),
    ] {
        let (index, entry) = at(&editor, source).help.unwrap();
        assert_eq!(entry.title, name);
        assert_eq!(entry.parameters, parameters);
        assert_eq!(index, active);
    }
    assert!(at(&editor, "Text(1) §").help.is_none());
}

fn browse(
    editor: &Editor,
    source: &str,
    query: &str,
    filter: &str,
) -> Vec<(String, Option<String>, bool, Vec<Read>)> {
    let answer = editor.answer(
        &Question {
            search: Some((query, filter)),
            ..question(source)
        },
        &module,
    );
    let mut input = Reader(&answer);
    assert!(input.list(Reader::range).is_empty());
    let sections = input.list(|input| {
        (
            input.text(),
            input.some(),
            input.byte() == 1,
            input.list(Reader::entry),
        )
    });
    assert!(input.0.is_empty());
    sections
}

fn names(sections: &[(String, Option<String>, bool, Vec<Read>)]) -> Vec<String> {
    sections
        .iter()
        .flat_map(|section| &section.3)
        .map(|entry| entry.title.clone())
        .collect()
}

#[test]
fn one_answer_holds_the_list_the_edits_the_help_and_the_article_of_a_place() {
    let seen = at(&editor(2, ""), "import shop\nText(shop.pri§ce(\"a\"))");
    assert_eq!(seen.range, 22..25);
    let row = seen.row("price");
    assert_eq!(row.edit, Some((22..27, "price".into())));
    assert_eq!(
        (row.entry.title.as_str(), row.entry.place.as_str()),
        ("shop.price", "library shop Some(\"shop.price\")")
    );
    assert!(!seen.in_string);
    let (range, article) = seen.article.clone().unwrap();
    assert_eq!((range, &article), (17..27, &row.entry));

    let seen = at(&editor(2, ""), "import shop\nText(shop.price(\"a§\"))");
    assert!(seen.in_string);
    let (active, help) = seen.help.unwrap();
    assert_eq!(
        (active, help.title.as_str(), help.parameters),
        (0, "shop.price", vec!["item".to_owned()])
    );
}

#[test]
fn an_entry_says_where_it_was_declared() {
    let lines = "    Text(1)\\r\\n".repeat(20);
    let long = format!(
        r#","prelude":"component Long() {{\r\n{lines}}}\r\nlet inset = 4","shapes":[{{"equals":[],"contains":["price"],"shape":"{{ amount }}"}}]"#
    );
    let editor = editor(2, &long);
    let entry = |marked: &str, label: &str| at(&editor, marked).row(label).entry.clone();
    let prelude = entry("Lon§", "Long").place;
    assert!(
        prelude.starts_with("prelude 0..") && prelude.ends_with("    Text(1)\n    …"),
        "{prelude}"
    );
    assert_eq!(prelude.lines().count(), 13);
    assert_eq!(
        entry("import shop\nText(shop.pr§", "price")
            .shape
            .as_deref(),
        Some("{ amount }")
    );
    assert_eq!(
        entry("import shop\non tap() { shop.ca§ }", "cart").place,
        ""
    );
    assert_eq!(entry("Text(1).padd§", "padding").title, ".padding");
    assert_eq!(entry("Text(\"a\").foregr§", "foreground").kind, "modifier");
    let own = entry("state total: int = 1\nText(str(to§))", "total");
    assert_eq!(
        (own.place.as_str(), own.category.as_str()),
        ("text 6..11", "This Document")
    );
    let imported = "import kit from \"./kit.loom\"\nstate x: kit.Ti§";
    assert_eq!(
        (entry(imported, "Tile").title, entry(imported, "Tile").place),
        ("kit.Tile".into(), "module ./kit.loom".into())
    );
    let cancel = browse(&editor, "", "TimerHandle", "timers")
        .remove(0)
        .3
        .remove(0);
    assert_eq!(
        (cancel.title.as_str(), cancel.place.as_str()),
        ("TimerHandle.cancel", "page state Timers")
    );
}

#[test]
fn every_place_of_a_broken_text_has_an_answer() {
    let editor = editor(2, "");
    let source = "if context.point == \"mes\" { Text(\"\") }\nText(\"é🙂 \").sp\nimport \n// a comment here\nText(\"open";
    for at in 0..=source.encode_utf16().count() {
        editor.answer(
            &Question {
                place: Some(at),
                call: Some(at),
                pointer: Some(at),
                ..question(source)
            },
            &module,
        );
    }
    let seen = at(&editor, "Text(1)\nText(§\"open");
    assert_eq!(seen.row("VStack").edit, None);
}

#[test]
fn a_view_brings_its_description_and_its_page() {
    let entry = at(&editor(2, ""), "Togg§").row("Toggle").entry.clone();
    assert!(
        entry.detail.starts_with("A switch, 44x24."),
        "{}",
        entry.detail
    );
    assert!(entry.place.starts_with("page "), "{}", entry.place);
    let entry = at(&editor(2, ""), "Text(formatCurr§")
        .row("formatCurrency")
        .entry
        .clone();
    assert_eq!(
        (entry.detail, entry.place.as_str()),
        (entry.summary, "page stdlib Standard library")
    );
}

#[test]
fn terrain_view_points_to_scene3d_page() {
    let sections = browse(&editor(2, ""), "", "", "views");
    let terrain = sections
        .into_iter()
        .flat_map(|section| section.3)
        .find(|entry| entry.name == "Terrain")
        .unwrap();
    assert_eq!(terrain.place, "page scene3d Terrain");
}

#[test]
fn browser_catalog_categories_for_views_modifiers_and_stdlib() {
    let empty = Editor::new(br#"{"name":"Loom","trust":2,"keys":[],"libraries":[]}"#).unwrap();
    let libraries = loom_compiler::libraries::STANDARD
        .lines()
        .collect::<Vec<_>>()
        .join(",");
    let standard = Editor::new(
        format!(r#"{{"name":"Loom","trust":2,"keys":[],"libraries":[{libraries}]}}"#).as_bytes(),
    )
    .unwrap();
    for (editor, filter, category, expected) in [
        (
            &empty,
            "views",
            "Views",
            [("VStack", "Views · Layout"), ("Text", "Views · Text")],
        ),
        (
            &empty,
            "modifiers",
            "Modifiers",
            [("padding", "Modifiers · Layout"), ("font", "Modifiers · Text")],
        ),
        (
            &standard,
            "stdlib",
            "Standard Library",
            [
                ("count", "Standard Library · Collections"),
                ("str", "Standard Library · Strings"),
            ],
        ),
    ] {
        let prefix = format!("{category} · ");
        let mut entries = BTreeMap::new();
        for entry in browse(editor, "", "", filter)
            .into_iter()
            .flat_map(|section| section.3)
        {
            assert!(
                entry.category == category || entry.category.starts_with(&prefix),
                "{}: {}",
                entry.name,
                entry.category
            );
            assert!(entries.insert(entry.name, entry.category).is_none());
        }
        for (name, value) in expected {
            assert_eq!(
                entries.get(name).map(String::as_str),
                Some(value),
                "{name}"
            );
        }
    }
}

#[test]
fn browser_catalog_preserves_pipes_inside_markdown_code_spans() {
    let editor = Editor::new(br#"{"name":"Loom","trust":2,"keys":[],"libraries":[]}"#).unwrap();
    let mut views = BTreeMap::new();
    for entry in browse(&editor, "", "", "views")
        .into_iter()
        .flat_map(|section| section.3)
    {
        assert!(views.insert(entry.name, entry.detail).is_none());
    }
    let toggle = &views["Toggle"];
    assert!(toggle.starts_with("A switch, 44x24."), "{toggle}");
    assert!(toggle.contains("Tests `tap` it."), "{toggle}");
    let code_field = &views["CodeField"];
    assert!(
        code_field.contains("\"type\" | \"delete\" | \"paste\""),
        "{code_field}"
    );
    assert!(code_field.contains("shakes it for a wrong code."), "{code_field}");
    let lazy_grid = &views["LazyGrid"];
    assert!(lazy_grid.contains("`.section()` or `.sticky()`"), "{lazy_grid}");
    assert!(
        lazy_grid.contains("Use it instead of a `List` of chunked `HStack` rows;"),
        "{lazy_grid}"
    );
    let search_field = &views["SearchField"];
    assert!(search_field.contains("`onFocus { … }`"), "{search_field}");
    assert!(search_field.contains("tests read the slot."), "{search_field}");
    let chart = &views["Chart"];
    assert!(chart.starts_with("An interactive chart drawn by Loom"), "{chart}");
    assert!(chart.contains("`onZoom` and `onZoomOut`."), "{chart}");
}

#[test]
fn an_extension_point_keeps_the_words_of_its_host() {
    let point = r#","points":[{"name":"menu","qualifiedName":"context.point.menu","category":"Plugins","signature":"menu","summary":"A button","detail":"A long text","returnType":"string","access":1,"parameters":[{"name":"id","type":"int","optional":true}]},{"name":"meadow","category":"Plugins","signature":"meadow","summary":"","access":2}]"#;
    let seen = at(&editor(1, point), "if context.point == \"me§\" { }");
    assert_eq!(seen.rows.len(), 1);
    let entry = &seen.row("menu").entry;
    assert_eq!(
        (
            entry.title.as_str(),
            entry.category.as_str(),
            entry.detail.as_str()
        ),
        ("context.point.menu", "Plugins", "A long text")
    );
    assert_eq!(
        (entry.returns.as_deref(), entry.parameters.as_slice()),
        (Some("string"), &["id".to_owned()][..])
    );
}

#[test]
fn a_search_finds_words_without_regard_to_case_and_composition() {
    let editor = editor(
        2,
        r#","prelude":"component Café() { Text(1) }\ncomponent Paint() { Text(2) }""#,
    );
    let found = |query: &str| names(&browse(&editor, "", query, "prelude"));
    assert_eq!(found(""), ["Café", "Paint"]);
    for query in ["caf", " CAFÉ ", "cafe\u{301}", "ca"] {
        assert_eq!(found(query), ["Café"], "{query}");
    }
    assert!(found("cafe").is_empty());
    assert_eq!(found("pa"), ["Paint"]);
    assert_eq!(found("prelude"), ["Café", "Paint"]);
    assert!(browse(&editor, "", "zzqx", "all").is_empty());
}

#[test]
fn document_rows_are_refiltered_for_each_normalized_query() {
    let libraries = loom_compiler::libraries::STANDARD
        .lines()
        .collect::<Vec<_>>()
        .join(",");
    let editor = Editor::new(
        format!(r#"{{"name":"Loom","trust":2,"keys":[],"libraries":[{libraries}]}}"#).as_bytes(),
    )
    .unwrap();
    let source = "state probeLeft = 1\nstate probeRight = 2\nText(probeLeft)";
    let found = |query| names(&browse(&editor, source, query, "all"));
    assert_eq!(found("probe"), ["probeLeft", "probeRight"]);
    assert_eq!(found("PROBE "), ["probeLeft", "probeRight"]);
    assert_eq!(found("probeL"), ["probeLeft"]);
    assert_eq!(found("probeR"), ["probeRight"]);
}

#[test]
fn the_libraries_of_a_text_come_first_and_follow_the_trust_of_the_reader() {
    let desk = r#","libraryOrder":["shop"]"#;
    let config = |trust| {
        let libraries = format!(
            r#"[{{"name":"desk","functions":[{{"name":"desk.open","access":"public","parameters":[]}}]}},{SHOP}]"#
        );
        Editor::new(
            format!(r#"{{"trust":{trust},"keys":[],"libraries":{libraries}{desk}}}"#).as_bytes(),
        )
        .unwrap()
    };
    let titles = |trust, source: &str| {
        let sections = browse(&config(trust), source, "", "libraries");
        sections
            .iter()
            .map(|section| (section.0.clone(), section.2))
            .collect::<Vec<_>>()
    };
    let owned = |list: &[(&str, bool)]| {
        list.iter()
            .map(|(title, known)| ((*title).to_owned(), *known))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        titles(2, ""),
        owned(&[("shop · cart", false), ("shop", false), ("desk", false)])
    );
    assert_eq!(
        titles(2, "import desk"),
        owned(&[("desk", true), ("shop · cart", false), ("shop", false)])
    );
    assert_eq!(titles(1, ""), owned(&[("shop", false), ("desk", false)]));
    assert_eq!(
        names(&browse(&config(2), "", "adds an", "libraries")),
        ["shop.cart.add"]
    );
    assert!(browse(&config(1), "", "adds an", "libraries").is_empty());
}

#[test]
fn a_library_shows_the_own_names_of_a_text_and_of_its_modules_only_without_a_filter() {
    let editor = editor(2, "");
    let source =
        "import kit from \"./kit.loom\"\ntype Row { id: string }\ncomponent Own() { Text(1) }";
    let sections = browse(&editor, source, "", "all");
    assert_eq!(
        [&sections[0].0, &sections[1].0],
        ["This Document", "Imported Modules"]
    );
    assert_eq!(names(&sections[..1]), ["Own", "Row"]);
    assert_eq!(sections[0].3[1].shape.as_deref(), Some("{ id: string }"));
    assert_eq!(names(&sections[1..2]), ["kit.Card", "kit.Tile", "kit.gap"]);
    assert_eq!(sections[1].3[1].insert.as_deref(), Some("kit.Tile"));
    let asked = std::cell::Cell::new(0);
    let ask = |kind, bytes| {
        asked.set(asked.get() + 1);
        module(kind, bytes)
    };
    editor.answer(
        &Question {
            search: Some(("", "views")),
            ..question(source)
        },
        &ask,
    );
    assert_eq!(asked.get(), 0);
    editor.answer(
        &Question {
            search: Some(("", "all")),
            place: Some(3),
            ..question(source)
        },
        &ask,
    );
    assert_eq!(asked.get(), 1);
}

#[test]
fn only_granted_functions_are_offered_to_a_user() {
    let grants = |list: &str| {
        let library = r#"[{"name":"desk","functions":[{"name":"desk.status","access":"user","permission":"read","parameters":[]}]}]"#;
        let editor = Editor::new(
            format!(r#"{{"trust":1,"keys":[],"libraries":{library}{list}}}"#).as_bytes(),
        )
        .unwrap();
        at(&editor, "import desk\nText(str(desk.st§").rows.len()
    };
    assert_eq!(
        [
            grants(r#","grants":[]"#),
            grants(r#","grants":["read"]"#),
            grants("")
        ],
        [0, 1, 1]
    );
}

#[test]
fn the_card_of_a_library_leaves_out_the_functions_whose_permission_is_missing() {
    let function = |name, kind, access, permission: &str| {
        format!(
            r#"{{"name":"desk.{name}","kind":"{kind}","access":"{access}","parameters":[]{permission}}}"#
        )
    };
    let functions = [
        function("status", "pure", "user", r#","permission":"read""#),
        function("write", "action", "user", r#","permission":"write""#),
        function("hidden", "action", "app", ""),
    ]
    .join(",");
    let editor = |grants: &str| {
        Editor::new(
            format!(
                r#"{{"trust":1,"keys":[],"libraries":[{{"name":"desk","summary":"A desk.","functions":[{functions}]}}]{grants}}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let card = |editor: &Editor| at(editor, "import de§sk").article.unwrap().1.detail;
    let granted = editor(r#","grants":["read"]"#);
    assert_eq!(card(&granted), "A desk.\n\nIncludes 1 action, 1 pure.");
    assert_eq!(card(&editor("")), "A desk.\n\nIncludes 2 actions, 1 pure.");
    let rows = at(&granted, "import desk\ndesk.§").rows;
    let labels: Vec<_> = rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["status"]);
    let found = browse(&granted, "import desk", "desk", "libraries");
    let found: Vec<_> = found[0].3.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(found, ["status", "write"]);
}

#[test]
fn places_of_mistakes_are_found_without_a_look_at_the_rest() {
    let source = "Text(\"é\")\r\n  missing(1)";
    let (first, second) = ([Int(1), Int(1)], [Int(2), Int(3)]);
    let marks = [List(&first), List(&second)];
    let editor = editor(2, "");
    let answer = editor.answer(
        &Question {
            marks: &marks,
            ..question(source)
        },
        &module,
    );
    assert_eq!(Reader(&answer).list(Reader::range), [0..4, 13..20]);
    assert!(editor.document.lock().unwrap().is_none());
}

fn assert_fresh(document: &Document) {
    let source = &document.source;
    let fresh = loom_compiler::language::units::partial(source);
    let end = |tokens: &[loom_compiler::Token]| {
        let tokens: Vec<_> = tokens
            .iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .cloned()
            .collect();
        service::token_values(&tokens)
    };
    let whole = SyntaxScan::edited(source, None).map_or(fresh, |(tokens, _)| tokens);
    assert_eq!(end(&document.symbols.tokens), end(&whole), "{source}");
}

#[test]
fn an_edited_text_is_read_like_a_new_one() {
    let tails = [
        "    Text(val)\n}",
        "    Text(value)\n}",
        "    Text(value)",
        "    Text(value)\n}\n",
        "    Text(\"Café\")\n}",
        "    Text(\"Cafe\u{301}\")\n}",
        "    Text(\"Café 👩🏽‍💻\")\n}",
        "    Text(\"Café \\(value)\")\n}",
        "    Text(\"Café \\(value\")\n}",
        "    Text(\"Café \\(value)\")\n}",
        "    Text(\"\"\"\n    multi\n    line\n    \"\"\")\n}",
        "    Text(\"\"\"\n    multi\n    other\n    \"\"\")\n}",
        "    Text(\"\"\"\n    multi\n    other\n",
        "    /* closed\n    */ Text(value)\n}",
        "    /* open\n",
        "    /* open\n    still a comment\n    */ Text(value)\n}",
        "    Text(20%)\n}",
        "    Text(20% 3)\n}",
        "    Text(20%\n    3)\n}",
        "    Text(20%    3)\n}",
        "    Text(20%\n    3)\n}",
        "    § Text(value)\n}",
        "    Text(value)\n}",
    ];
    let comments = "// an unchanged comment with no token\n".repeat(18);
    let head =
        format!("state value: string = \"👩🏽‍💻\"\n// change this comment\n{comments}VStack {{\n");
    for ending in ["\n", "\r\n"] {
        let mut sources: Vec<_> = tails
            .iter()
            .map(|tail| format!("{head}{tail}").replace('\n', ending))
            .collect();
        let last = sources.last().unwrap().clone();
        let extended = format!(
            "{last}{ending}{}",
            format!("// added comment with no token{ending}").repeat(18)
        );
        sources.extend([format!("{extended}Text(1)"), format!("{extended}Text(2)")]);
        let edited = last.replace("change this comment", "edited comment");
        sources.extend([edited.clone(), edited.replace("state value", "state item")]);
        let mut previous = None;
        for source in &sources {
            let document = Document::new(source, previous);
            assert_fresh(&document);
            previous = Some(document);
        }
    }
    let long = "Text(\"🧩\")\n".repeat(400);
    assert_fresh(&Document::new(
        &format!("{long}Text(\"end\")"),
        Some(Document::new(&long, None)),
    ));
}

#[test]
fn a_text_edited_at_random_is_read_like_a_new_one() {
    let block = "state name = \"a\"\r\nVStack(spacing: 5%) {\n    Text(\"\\(name) и 👩🏽‍💻\") // note\n    Text(\"\"\"\n  raw\n  \"\"\")\n    /* over\n lines */\n    name.count + 1.5\n}\n".repeat(12);
    let parts = [
        "a",
        "name",
        " ",
        "\"",
        "\"\"\"",
        "/*",
        "*/",
        "//",
        "\\(",
        ")",
        "{",
        "}",
        "5%",
        "§",
        "\n",
        "\r\n",
        "\n\n\n",
        "и",
        "👩🏽‍💻",
        "\u{301}",
        "",
        "",
        "",
        "Text(\"x\")\nlet b = 2\n",
    ];
    let mut seed = 5u64;
    let mut roll = |count: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % count
    };
    for _ in 0..4 {
        let mut document = Document::new(&block, None);
        for step in 0..250 {
            let mut letters: Vec<_> = document.source.chars().collect();
            let start = roll(letters.len() + 1);
            let long = if roll(12) == 0 { 600 } else { 6 };
            let length = if roll(3) == 0 { roll(long) } else { 0 };
            let end = letters.len().min(start + length);
            letters.splice(start..end, parts[roll(parts.len())].chars());
            let next = if step % 40 == 39 {
                block.clone()
            } else {
                letters.into_iter().collect()
            };
            document = Document::new(&next, Some(document));
            assert_fresh(&document);
        }
    }
}

#[test]
fn changing_permissions_and_host_vocabulary_refreshes_completions() {
    let library = r#"[{"name":"desk","summary":"","functions":[{"name":"status","parameters":[],"parameterDetails":[],"optional":0,"kind":"pure","access":"user","returnType":null,"summary":"Status","permission":"read","examples":[]}]}]"#;
    let labels = |extra: &str, source: &str| {
        let config = format!(r#"{{"name":"host","trust":1,"keys":[],"libraries":{library},{extra}}}"#);
        let host = Editor::new(config.as_bytes()).unwrap();
        let seen = at(&host, &format!("{source}§"));
        seen.rows.into_iter().map(|row| row.label).collect::<Vec<_>>()
    };
    let call = "import desk\nText(str(desk.st";
    assert!(!labels(r#""grants":[],"images":["page"]"#, call).contains(&"status".into()));
    assert!(labels(r#""grants":["read"],"images":["page"]"#, call).contains(&"status".into()));
    assert!(!labels(r#""grants":[],"images":["page"]"#, call).contains(&"status".into()));
    assert_eq!(labels(r#""grants":[],"images":["page"]"#, r#"Image("pa"#), vec!["page"]);
    assert_eq!(labels(r#""grants":[],"images":["paper"]"#, r#"Image("pa"#), vec!["paper"]);
    let point = r#""points":[{"name":"panel","qualifiedName":"panel","category":"Panels","signature":"panel","parameters":[],"summary":"Open a panel","detail":"Open a panel"}]"#;
    assert_eq!(
        labels(&format!(r#""grants":[],"images":[],{point}"#), r#"context.point == "pa"#),
        vec!["panel"]
    );
    assert!(labels(r#""grants":[],"images":[],"points":[]"#, r#"context.point == "pa"#).is_empty());
}

#[test]
fn completion_symbol_cache_uses_exact_source_positions_and_refreshes_after_edits() {
    let uncached = editor(2, "");
    let cached = editor(2, "");
    let state_entry = |host: &Editor, source: &str| {
        browse(host, source, "picked", "all")
            .into_iter()
            .flat_map(|(_, _, _, items)| items)
            .find(|entry| entry.name == "picked" && entry.kind == "state")
            .unwrap()
    };
    let suffix = "\r\nstate picked: int = 0\r\nText(picked)";
    let composed = format!("// Café 👩🏽‍💻{suffix}");
    let decomposed = format!("// Cafe\u{301} 👩🏽‍💻{suffix}");
    let original = state_entry(&cached, &composed);
    assert_eq!(state_entry(&cached, &composed), original);
    let fresh = state_entry(&uncached, &decomposed);
    assert_ne!(fresh.place, original.place);
    assert_eq!(state_entry(&cached, &decomposed), fresh);
    let edited = decomposed.replace("int = 0", "string = \"sample\"");
    let updated = state_entry(&cached, &edited);
    assert_eq!(updated, state_entry(&uncached, &edited));
    assert_eq!(updated.signature, "state picked: string");
}

#[test]
fn a_prelude_that_only_looks_the_same_is_read_again() {
    for name in ["Caf\u{e9}", "Cafe\u{301}", "Caf\u{e9}"] {
        let prelude = format!("component {name}() {{ Text(\"a\") }}");
        let extra = format!(
            r#","prelude":{}"#,
            json::encode(&loom_compiler::Value::string(&prelude)).unwrap()
        );
        let host = editor(2, &extra);
        let labels: Vec<_> = at(&host, "Caf§")
            .rows
            .into_iter()
            .map(|row| row.label.into_bytes())
            .collect();
        assert!(labels.contains(&name.as_bytes().to_vec()), "{name}");
    }
}

#[test]
fn module_entries_skip_imports_in_other_tabs() {
    use std::cell::{Cell, RefCell};
    let source = "import sample from \"./sample.loom\"\nText(\"unfinished";
    let reads = Cell::new(0usize);
    let module_text = RefCell::new("func initial() = 0");
    let host = editor(2, "");
    let run = |query: &str, filter: &str| {
        let mut ask = question(source);
        ask.has_modules = true;
        ask.search = Some((query, filter));
        let bytes = host.answer(&ask, &|kind, raw| {
            if kind != 1 {
                return None;
            }
            reads.set(reads.get() + 1);
            let req = json::read(&raw, 8, 2, true)?;
            let path = req.as_record()?.get("path")?.as_str()?;
            let body = format!(
                r#"{{"id":"{path}","text":"{}"}}"#,
                *module_text.borrow()
            );
            Some(body.into_bytes())
        });
        let mut read = Reader(&bytes);
        let _ = read.list(Reader::range);
        read.list(|input| {
            (
                input.text(),
                input.some(),
                input.byte() == 1,
                input.list(Reader::entry),
            )
        })
    };

    let first = run("initial", "all");
    assert!(names(&first).contains(&"sample.initial".into()));
    assert_eq!(run("initial", "all"), first);
    assert_eq!(reads.get(), 2);
    let _ = run("", "views");
    assert_eq!(reads.get(), 2);

    *module_text.borrow_mut() = "func changed() = 0";
    assert!(!names(&run("initial", "all")).contains(&"sample.initial".into()));
    let changed = run("changed", "all");
    let imported = changed
        .iter()
        .find(|(title, ..)| title == "Imported Modules")
        .unwrap();
    assert_eq!(
        imported.3.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
        ["sample.changed"]
    );
    let refreshed = run("", "all");
    let entries = refreshed
        .iter()
        .find(|(title, ..)| title == "Imported Modules")
        .unwrap();
    assert_eq!(
        entries.3.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
        ["sample.changed"]
    );
    assert_eq!(reads.get(), 5);
}

#[test]
fn the_index_refreshes_when_libraries_change() {
    let source = "import sample\nText(\"Example\")";
    let original = r#"{"name":"host","trust":2,"keys":[],"libraries":[{"name":"sample","summary":"Sample library","functions":[{"name":"sample.group.publicCall","parameters":["label"],"parameterDetails":[{"name":"label","type":"any"}],"optional":0,"kind":"pure","access":"app","returnType":"string","summary":"Public entry","permission":null,"examples":[]}]}]}"#;
    let replacement = r#"{"name":"host","trust":2,"keys":[],"libraries":[{"name":"sample","summary":"Sample library","functions":[{"name":"sample.next","parameters":[],"parameterDetails":[],"optional":0,"kind":"pure","access":"app","returnType":null,"summary":"New direct entry","permission":null,"examples":[]}]}]}"#;
    let first = Editor::new(original.as_bytes()).unwrap();
    let plain = browse(&first, "Text(\"Example\")", "", "libraries");
    let imported = browse(&first, source, "", "libraries");
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].1.as_deref(), Some("sample"));
    assert!(!plain[0].2);
    assert_eq!(
        plain[0].3.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
        ["sample.group.publicCall"]
    );
    assert_eq!(imported[0].0, "sample · group");
    assert!(imported[0].2);
    assert_eq!(imported[0].3, plain[0].3);

    let second = Editor::new(replacement.as_bytes()).unwrap();
    let updated = browse(&second, source, "", "libraries");
    assert_eq!(
        updated.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
        ["sample"]
    );
    assert_eq!(names(&updated), vec!["sample.next"]);
    let entry = &updated[0].3[0];
    assert_eq!(
        [
            entry.name.as_str(),
            entry.title.as_str(),
            entry.signature.as_str(),
            entry.summary.as_str()
        ],
        ["next", "sample.next", "sample.next()", "New direct entry"]
    );
    assert_eq!(entry.place, r#"library sample Some("sample.next")"#);
}
