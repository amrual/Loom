#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    check::Environment,
    docs::quote,
    json,
    lsp::{
        launch::Launch,
        navigation,
        server::{Hints, Host, Server},
    },
    protocol::{Fields, encode},
    runner::steps::validate,
};

fn value(text: &str) -> Value {
    json::read(text.as_bytes(), 200_000, 48, false).unwrap()
}

struct Client(Server);

impl Client {
    fn new(host: Host) -> Self {
        let mut client = Self(Server::new(Environment::default(), host));
        client.ask("initialize", "{}");
        client
    }

    fn message(&mut self, id: &str, method: &str, params: &str) -> Option<Value> {
        let message = format!(r#"{{{id}"method":{},"params":{params}}}"#, quote(method));
        self.0.handle(Ok(value(&message)), false)
    }

    fn ask(&mut self, method: &str, params: &str) -> Value {
        let answer = self.message(r#""id":1,"#, method, params).unwrap();
        answer.field("result").clone()
    }

    fn at_mark(&mut self, method: &str, source: &str) -> Value {
        let (before, after) = source.split_once('‸').unwrap();
        let position = before.replace("\r\n", "\n").replace('\r', "\n");
        let line = position.rsplit('\n').next().unwrap();
        let text = quote(&format!("{before}{after}"));
        let is_test = ["test ", "frame.", "‸"].iter().any(|s| source.starts_with(s));
        let uri = if is_test { "file:///pages/a.test.loom" } else { "untitled:a" };
        let document = format!(r#"{{"textDocument":{{"uri":"{uri}","text":{text}}}}}"#);
        self.message("", "textDocument/didOpen", &document);
        let (row, column) = (position.matches('\n').count(), line.encode_utf16().count());
        let place = format!(r#"{{"line":{row},"character":{column}}}"#);
        let params = format!(r#"{{"textDocument":{{"uri":"{uri}"}},"position":{place}}}"#);
        self.ask(&format!("textDocument/{method}"), &params)
    }

    fn inserted(&mut self, source: &str) -> String {
        let answer = self.at_mark("completion", source);
        let items = answer.field("items").as_list().unwrap().iter().take(5);
        let texts = items.map(|i| i.field("textEdit").string("newText").unwrap());
        texts.collect::<Vec<_>>().join(" ")
    }

    fn labels(&mut self, source: &str) -> Vec<String> {
        let answer = self.at_mark("completion", source);
        let items = answer.field("items").as_list().unwrap().iter();
        items
            .map(|i| i.string("label").unwrap().to_owned())
            .collect()
    }

    fn hover(&mut self, source: &str) -> String {
        let answer = self.at_mark("hover", source);
        let text = answer.field("contents").string("value").unwrap_or_default();
        let text = text.replace("```loom\n", "").replace("\n```\n\n", " ");
        text.lines().next().unwrap_or_default().to_owned()
    }

    fn help(&mut self, source: &str) -> String {
        let answer = self.at_mark("signatureHelp", source);
        let Some(signatures) = answer.field("signatures").as_list() else {
            return String::new();
        };
        let active = answer.integer("activeParameter").unwrap();
        format!("{} #{active}", signatures[0].string("label").unwrap())
    }

    fn issues(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while self.0.has_work() {
            if let Some(report) = self.0.work() {
                let report = report.field("params");
                assert_eq!(report.string("uri"), Some("untitled:a"));
                let issues = report.field("diagnostics").as_list().unwrap();
                out.extend(
                    issues
                        .iter()
                        .map(|i| i.string("message").unwrap().to_owned()),
                )
            }
        }
        out
    }
}

#[test]
fn completion_uses_only_the_current_line_after_each_lsp_line_ending() {
    let mut client = Client::new(Host::default());
    for newline in ["\n", "\r\n", "\r"] {
        for (first, second, expected) in [
            ("import text", "import ti‸", "time motion haptic"),
            ("state done = true", "state name: ‸", "string int double number bool"),
            ("enum Tab { all, unread }", "state tab: Tab = .‸", "all unread"),
        ] {
            let source = format!("{first}{newline}{second}");
            assert_eq!(client.inserted(&source), expected, "{source:?}");
        }
    }
}

#[test]
fn a_half_typed_type_keeps_the_next_declaration() {
    let mut client = Client::new(Host::default());
    for draft in ["state draft: ", "state draft: [", "let draft: ", "func draft() -> "] {
        for newline in ["\n", "\r\n"] {
            let source = format!("{draft}{newline}state count = 0{newline}Button(\"+\") {{ $cou‸ }}");
            assert_eq!(client.inserted(&source), "count", "{source:?}");
        }
    }
    let source = "type Draft {\n    title: \n    count: int\n}\nstate draft: Draft = { title: \"\", count: 0 }\nText(str(draft.cou‸))";
    assert_eq!(client.inserted(source), "count");
}

#[test]
fn a_type_may_start_on_the_next_line() {
    let mut client = Client::new(Host::default());
    let source = "type Draft { count: int }\nstate draft:\n    Draft = { count: 0 }\nText(str(draft.cou‸))";
    assert_eq!(client.inserted(source), "count");
}

#[test]
fn completion_follows_the_place_in_the_document() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        ("import ti‸", "time motion haptic"),
        (
            "import time\nstate now = 0 from time.‸",
            "tick(intervalMs: ) now() frame()",
        ),
        (
            "import time\nText(\"a\").onTap { await time.‸ }",
            "sleep(ms: )",
        ),
        (
            "import text\nText(text.‸)",
            "trimCharacters(text: ) find(text: , target: ) replacing(text: , target: , replacement: ) double(text: ) digits(text: )",
        ),
        (
            "import text\nText(tex‸)",
            "text. textRuns() Text(\"\") TextField(\"\", text: $)",
        ),
        (
            "state count = 1\nText(\"a\").onTap { count.‸ }",
            "cancel() toggle() append() remove(at: ) count",
        ),
        ("state count = 1\nToggle(\"a\", $‸)", "count"),
        ("state name: ‸", "string int double number bool"),
        (
            "type Song { title: string, length: int }\nstate song: Song = [:]\nText(song.‸)",
            "title length",
        ),
        (
            "type Song { title: string }\nstate songs: [Song] = []\nfor item in songs key item.‸ { Text(\"a\") }",
            "title",
        ),
        (
            "enum Tab { all, unread }\nstate tab: Tab = .‸",
            "all unread",
        ),
        (
            "enum Tab { all, unread }\nstate tab: Tab = .all\nText(tab == .‸ ? \"a\" : \"b\")",
            "all unread",
        ),
        ("enum Tab { all, unread }\nText(Tab.‸)", "all unread allCases"),
        (
            "component Row() { slot header { } }\nRow() { slot ‸ }",
            "content header",
        ),
        ("Text(Span(\"a\").bo‸)", "bold()"),
        (
            "Text(\"a\").textAlign(.‸)",
            "leading center trailing top bottom",
        ),
        ("Text(\"a\").color(.‸)", ""),
        ("Scene3D { Mesh(.‸) }", "box sphere plane cylinder"),
        (
            "Scene3D { Me‸ }",
            "Mesh() MetalView(\"\") Media(\"\") meta mergeRecord()",
        ),
        (
            "Physics { Rect().body(‸) }",
            "acceleration:  airControl:  airJumps:  angularDamping:  breakImpulse: ",
        ),
        (
            "Physics { Rect().body(.‸) }",
            "box breakable capsule chain circle",
        ),
        ("Image(\"a\").cursor(\"po‸\")", "pointingHand"),
        ("Text(\"a // b‸\")", ""),
        ("Text(\"a\") // Te‸", ""),
        (
            "Text(\"\\(formatD‸)\")",
            "formatDate() formatDatePattern() formatDuration()",
        ),
        (
            "func twice(n: int) -> int = n * 2\nText(str(twi‸(5)))",
            "twice",
        ),
        ("HSt‸ { Text(\"a\") }", "HStack"),
        (
            "for song in [1, 2] { Text(so‸) }",
            "song sort() sortBy() sorted() jsonDecode()",
        ),
        (
            "import vec from \"loom:vec3\"\nText(str(vec.do‸))",
            "dot(a: , b: ) qdot(a: , b: )",
        ),
        ("Text(\"a\").onTap { let total = 1\n tot‸ }", "total"),
        (
            "Text(\"🙂é\").pad‸(8)",
            "padding paddingBottom paddingH paddingLeading paddingTop",
        ),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}")
    }
}

#[test]
fn a_span_keeps_its_own_modifiers_along_a_chain() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        ("Text { Span(\"a\").spo‸ }", "spoiler()"),
        ("Text { Span(\"a\").bold().spo‸ }", "spoiler()"),
        ("Text { Span(\"a)\").color(.accent).bold().spo‸ }", "spoiler()"),
        ("Text { Span(\"a\")\n    .bold().spo‸ }", "spoiler()"),
        ("Text { Span(\"a\").bold().padd‸ }", ""),
        (
            "Text(\"a\").bold().padd‸",
            "padding() paddingBottom() paddingH() paddingLeading() paddingTop()",
        ),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}")
    }
}

#[test]
fn a_loop_offers_its_own_modifiers() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        ("VStack { for i in 0..<3 {\n    Text(str(i))\n}.row‸ }", "rowHeight()"),
        ("VStack { for i in 0..<3 {\n    Text(str(i))\n}.onMo‸ }", "onMove {  }"),
        ("VStack { for i in 0..<3 { Text(str(i)) }.row‸ }", "rowHeight()"),
        ("VStack { for i in [{ a: 1 }] { Text(str(i.a)) }.row‸ }", "rowHeight()"),
        ("for i in 0..<3 { HStack { Text(str(i)) }.paddingL‸ }", "paddingLeading()"),
        ("for i in 0..<3 {\n    HStack { Text(str(i)) }.paddingL‸\n}", "paddingLeading()"),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}")
    }
}

#[test]
fn hover_describes_a_parameter_of_a_one_line_function_where_it_is_declared() {
    let mut client = Client::new(Host::default());
    let functions = "func angle(a) = a\nfunc turn(";
    for (list, expected) in [
        ("len‸gth, y) = length + y", "let length *state · This Document*"),
        ("an‸gle, y) = angle + y", "let angle *state · This Document*"),
        ("x, y‸) = x + y", "let y *state · This Document*"),
        ("len‸gth, y) { return length + y }", "let length *state · This Document*"),
    ] {
        assert_eq!(client.hover(&format!("{functions}{list}\nText(\"a\")")), expected, "{list}");
    }
}

#[test]
fn hover_describes_the_name_under_the_pointer() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "import text\nText(str(text.measure‸(\"a\")))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] *pure · public · text*",
        ),
        (
            "import te‸xt\nText(\"a\")",
            "import text *library · public · Libraries*",
        ),
        (
            "state count = 1\nText(str(cou‸nt))",
            "state count *state · This Document*",
        ),
        (
            "component Row(title: string, note = \"a\") { Text(title) }\nRow(tit‸le: \"a\")",
            "title: string *field · Row*",
        ),
        ("frame(wid‸th: 1)", "width?: number *field · .frame*"),
        (
            "enum Tab { all, unread }\nText(Tab.unr‸ead)",
            "Tab.unread *enum · Enum · Tab*",
        ),
        (
            "let handle = 1\nText(\"a\").onTap { let clock = after(1) { }\n clock.can‸cel() }",
            "handle.cancel() *action · public · Timers*",
        ),
        (
            "Text(l10n(\"Chat.Na‸me\"))",
            "l10n(\"Chat.Name\") -> string *string · Localization*",
        ),
        (
            "Text(\"a\").pad‸ding(8)",
            ".padding(all?: number, h?: number, v?: number, top?: number, bottom?: number, leading?: number, trailing?: number) *modifier · Modifiers · Layout*",
        ),
        (
            "Physics { Rect().body(.dyn‸amic) }",
            ".dynamic *enum · Physics*",
        ),
        (
            "on sa‸ve(a) { }\nText(\"a\")",
            "on save(a) *action · This Document*",
        ),
        ("Text(\"a\") // Te‸xt", ""),
    ] {
        assert_eq!(client.hover(source), expected, "{source}")
    }
}

#[test]
fn source_and_await_targets_use_the_import_even_with_a_value_of_the_same_name() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "state time = 0 from time.‸",
            "tick(intervalMs: ) now() frame()",
        ),
        ("state time = 0 from time.no‸w()\nText(str(time))", "now"),
        (
            "state time: double = max(0, 0)\r\nfrom /* 🙂 */ time.no‸",
            "now()",
        ),
        ("state time = 0\non load() { await time.‸ }", "sleep(ms: )"),
        (
            "on load(time) { await(timeout: max(1, 2)) time.sl‸eep(20) }",
            "sleep",
        ),
        (
            "on load() { let time = 0 await /* note */ time.sl‸ }",
            "sleep(ms: )",
        ),
    ] {
        assert_eq!(
            client.inserted(&format!("import time\n{source}")),
            expected,
            "{source}"
        );
    }
}

#[test]
fn expressions_inside_source_and_await_calls_still_complete_the_value() {
    let mut client = Client::new(Host::default());
    for source in [
        "state now = 0 from time.tick(str(time.up‸))",
        "on load() { await time.sleep(str(time.up‸)) }",
        "on load() { await(timeout: time.up‸) time.sleep(20) }",
        "on load() { let x = box.await\n time.up‸ }",
        "state value = box.from\n time.up‸",
        "state text = \" from \" + time.up‸",
        r#"state value = 0 from "\(time.up‸)""#,
        r#"on load() { await "\(time.up‸)" }"#,
        "Text(time.up‸)",
    ] {
        let text = format!("import time\nstate time = 0\n{source}");
        assert!(client.inserted(&text).starts_with("upper"), "{source}");
    }
    let typed = "import time\ntype Clock { hours: int }\nstate time: Clock = [\"hours\": 1]";
    assert_eq!(client.inserted(&format!("{typed}\nText(time.‸)")), "hours");
}

#[test]
fn a_matching_value_never_grants_library_access() {
    let manifest = r#"{"name":"store","functions":[
        {"name":"store.read","kind":"source","access":"app"},
        {"name":"store.write","kind":"async","access":"app"}]}"#;
    let mut client = Client::new(Host {
        manifests: vec![value(manifest)],
        ..Host::default()
    });
    client
        .0
        .environment
        .libraries
        .declare(loom_compiler::libraries::Library::from_json(manifest).unwrap());
    for (source, expected) in [
        ("state store = nil from store.rea‸", "read()"),
        ("on load(store) { await store.wri‸ }", "write()"),
    ] {
        client.0.environment.trust = loom_compiler::Trust::App;
        assert!(!client.inserted(source).contains(expected));
        let text = format!("import store\n{source}");
        assert_eq!(client.inserted(&text), expected);
        client.0.environment.trust = loom_compiler::Trust::User;
        assert_eq!(client.inserted(&text), "");
    }
}

#[test]
fn argument_help_keeps_the_spelling_of_equivalent_local_names() {
    let mut client = Client::new(Host::default());
    for (name, usage) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let function = format!("func {name}(n) = n * 2\nText(str({usage}(‸1)))");
        assert_eq!(client.help(&function), format!("func {name}(n) #0"));
        let component = format!("component T{name}(n) {{ Text(n) }}\nT{usage}(‸n: 1)");
        assert_eq!(client.help(&component), format!("T{name}(n) #0"));
    }
    assert_eq!(client.help("func café(n) = n * 2\nText(str(cafe(‸1)))"), "");
}

#[test]
fn argument_help_matches_equivalent_labels_out_of_order() {
    let mut client = Client::new(Host::default());
    for (name, usage) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let source = format!("component Tile(a, {name}) {{ Text(a) }}\nTile({usage}: ‸2, a: 1)");
        assert_eq!(client.help(&source), format!("Tile(a, {name}) #1"));
    }
}

#[test]
fn argument_help_ignores_comments_between_arguments_and_labels() {
    let mut client = Client::new(Host::default());
    let plain = client.help(r#"Text("x").frame(width: 100, height: ‸24)"#);
    assert!(plain.ends_with(" #1"));
    let edge = format!(
        r#"Text("x").frame /* ) */ {}(width: 100, /*{}*/ height: ‸24)"#,
        " ".repeat(16),
        "x".repeat(4070)
    );
    for source in [
        &edge[..],
        "Text(\"x\").frame(height // a, (\n\n: ‸24)",
        r#"Text("x").frame /* note, ( */ (width: 100, height: ‸24)"#,
        "Text(\"x\").frame // note, ( \r\n (width: 100, height: ‸24)",
        "Text(\"x\").frame /* ( */\n/* ) */(width: 100, height: ‸24)",
        r#"Text("x").frame(width: 100, /* before, a */ height: ‸24)"#,
        r#"Text("x").frame(width: 100, /* ( */ height: ‸24)"#,
        "Text(\"x\").frame(width: 100, // before, a\r\n height: ‸24)",
        r#"Text("x").frame(/* 🙂 */ height: ‸24, width: 100)"#,
        r#"Text("x").frame(/* ) */ height /* : */ : ‸"#,
        r#"Text("/* ) */").frame(width: 100, /* " */ height: ‸24)"#,
    ] {
        assert_eq!(client.help(source), plain, "{source}");
    }
}

#[test]
fn argument_help_keeps_quoted_comment_markers_and_stays_out_of_comments() {
    let mut client = Client::new(Host::default());
    let call = "func pair(a, b) = a + b\nText(pair(";
    for arg in [r#""a // b""#, r#""a /* (, */""#, r#""a \" // b""#] {
        let source = format!("{call}{arg}, ‸");
        assert_eq!(client.help(&source), "func pair(a, b) #1", "{source}");
    }
    assert_eq!(client.help("Text(\"x\").frame(/* height: ‸ */)"), "");
    assert_eq!(client.help("Text(\"x\").frame(// height: ‸"), "");
}

#[test]
fn argument_help_keeps_nested_literals_inside_their_string() {
    let mut client = Client::new(Host::default());
    let expected = client.help(r#"Text(replace("names", ‸"Ada", "B"))"#);
    assert!(expected.starts_with("replace(") && expected.ends_with(" #1"));
    for source in [
        r#"Text(replace("🏷 \(join(["Ada", "Lin"], ", "))", ‸"Ada", "B"))"#,
        r#"Text(replace("\(")")", ‸"Ada", "B"))"#,
        r#"Text(replace("\("(")", /* ) */ ‸"Ada", "B"))"#,
        r#"Text(replace("""a ")" b""", ‸"Ada", "B"))"#,
        r#"Text("\(replace("\(",")", ‸"b", "c"))")"#,
        r#"Text(replace("🏷 \(join(["Ada", "Lin"], // )
        ", "))", ‸"Ada", "B"))"#,
        r#"Text(replace("a", "prefix \(join(["x"], ",")) tail‸", "c"))"#,
    ] {
        assert_eq!(client.help(source), expected, "{source}");
    }
}

#[test]
fn argument_help_counts_the_receiver_of_a_standard_library_call() {
    let mut client = Client::new(Host::default());
    let map = client.help("Text(str(map(range(2), ‸i => i)))");
    assert!(map.ends_with(" #1"));
    assert_eq!(client.help("Text(str(range(2).map(‸i => i)))"), map);
    assert_eq!(
        client.help("state items = [1, 2]\nText(str(items.map(‸i => i)))"),
        map
    );
    assert_eq!(
        client.help("func values(data) = data.items.map(‸i => i)"),
        map
    );
    assert_eq!(
        client.help("import v from \"loom:vec3\"\nText(str(v.map(‸)))"),
        ""
    );
    let slice = client.help("Text(str(slice(range(3), 0, ‸2)))");
    assert!(slice.ends_with(" #2"));
    assert_eq!(client.help("Text(str(range(3).slice(0, ‸2)))"), slice);
}

#[test]
fn argument_help_knows_libraries_modules_and_physics() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "import text\nText(str(text.measure(\"a\", ‸)))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] #1",
        ),
        (
            "import text\nText(str(text.measure(\"a\", lineLimit: ‸)))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] #3",
        ),
        (
            "func twice(n: int) -> int = n * 2\nText(str(twice(‸)))",
            "func twice(n: int) -> int #0",
        ),
        (
            "Text(\"a\").frame(width: 1, ‸)",
            ".frame(width?: number, height?: number, minWidth?: number, maxWidth?: number, minHeight?: number, maxHeight?: number) #1",
        ),
        (
            "Physics { Rect().body(friction: ‸) }",
            ".body(type: BodyKind, shape?: Shape, restitution?: number, friction?: number, drag?: bool) #3",
        ),
        (
            "import vec from \"loom:vec3\"\nText(str(vec.dot([1], ‸)))",
            "vec.dot(a, b) #1",
        ),
        (
            "Text(\"a‸\")",
            "Text(text: string) | Text(spans: [record]) | Text { Span(...) } #0",
        ),
    ] {
        assert_eq!(client.help(source), expected, "{source}")
    }
}

#[test]
fn a_host_gives_its_prelude_libraries_strings_and_choices() {
    let mut hints = Hints::default();
    hints.libraries.insert(0, "notes".into());
    let choices = (
        vec!["draft".into(), "sent".into()],
        "state of a note".into(),
    );
    hints.choices.insert("noteIcon".into(), choices);
    let manifest = r#"{"name":"notes","summary":"Notes.","functions":[]}"#;
    let mut client = Client::new(Host {
        name: "Notebook".into(),
        prelude: Some("component Note(text, pinned = false) { Text(text) }".into()),
        prelude_docs: "| Name | Use |\n|---|---|\n| `Note` | Shows one note. |".into(),
        manifests: vec![value(manifest)],
        strings: [("Notes.Title".to_owned(), "Notes".to_owned())].into(),
        hints,
        ..Host::default()
    });
    assert_eq!(client.inserted("Not‸"), "Note(text: , pinned: )");
    assert_eq!(client.help("Note(‸)"), "Note(text, pinned = false) #0");
    assert_eq!(client.inserted("Text(l10n(\"Not‸\"))"), "Notes.Title");
    assert_eq!(client.inserted("Image(noteIcon(\"s‸\"))"), "sent");
    client.at_mark(
        "hover",
        "Text(l10n(\"Notes.Title\"))\nText(l10n(\"Notes.Text\"))‸",
    );
    assert_eq!(client.issues(), ["unknown localization key Notes.Text"]);
}

#[test]
fn localization_help_is_only_for_the_key_of_the_innermost_call() {
    let mut client = Client::new(Host {
        strings: [("Notes.Title".to_owned(), "Notes".to_owned())].into(),
        ..Host::default()
    });
    for source in [
        r#"Text(l10n(key: "Not‸es.Title", "hello"))"#,
        r#"Text(tr("Not‸es.Title", "hello"))"#,
        r#"Text(l10nPlural("Not‸es.Title", 2))"#,
        r#"Text(l10n("Outer", tr("Not‸es.Title")))"#,
    ] {
        assert_eq!(client.labels(source), ["Notes.Title"], "{source}");
        assert_eq!(
            client.hover(source),
            "l10n(\"Notes.Title\") -> string *string · Localization*",
            "{source}"
        );
    }
    for source in [
        r#"Text(l10n("Notes.Title", "Not‸es.Title"))"#,
        r#"Text(tr("Notes.Title", "one", "Not‸"))"#,
        r#"Text(l10nPlural("Files", 2, "Not‸"))"#,
        r#"Text(l10n("Outer", tr("Notes.Title", "Not‸")))"#,
        r#"Text(l10n("WebApp.Access.Video", "{{‸0}}"))"#,
    ] {
        assert!(client.labels(source).is_empty(), "{source}");
        assert_eq!(client.hover(source), "", "{source}");
    }
}

#[test]
fn an_edit_supersedes_a_module_diagnostic_waiting_to_be_sent() {
    let mut client = Client::new(Host::default());
    let root = std::env::temp_dir().canonicalize().unwrap();
    let module = navigation::uri(&root.join("parts.loom"));
    let page = navigation::uri(&root.join("main.loom"));
    for (uri, text) in [
        (&module, "component Tile() { Text(missing) }"),
        (&page, "import \"./parts.loom\"\nTile()"),
    ] {
        let text = quote(text);
        let params = format!(r#"{{"textDocument":{{"uri":"{uri}","version":1,"text":{text}}}}}"#);
        client.message("", "textDocument/didOpen", &params);
    }
    let first = client.0.work().unwrap();
    assert_eq!(first.field("params").string("uri"), Some(page.as_str()));
    let params = format!(
        r#"{{"textDocument":{{"uri":"{module}","version":2}},"contentChanges":[{{"text":"component Tile() {{ Text(\"ok\") }}"}}]}}"#
    );
    client.message("", "textDocument/didChange", &params);
    let next = client.0.work().unwrap();
    let report = next.field("params");
    assert_eq!(report.string("uri"), Some(module.as_str()));
    assert_eq!(report.integer("version"), Some(2));
    assert!(report.field("diagnostics").as_list().unwrap().is_empty());
}

#[test]
fn a_mistake_in_the_prelude_is_shown_in_the_document() {
    for (prelude, mistake) in [
        ("component Note( {", "expected identifier"),
        (
            "component Note(open = { }) { Text(\"a\") }",
            "expected an expression",
        ),
    ] {
        let mut client = Client::new(Host {
            prelude: Some(prelude.into()),
            ..Host::default()
        });
        client.at_mark("hover", "Text(\"a\")‸");
        assert_eq!(client.issues(), [mistake]);
    }
}

#[test]
fn modules_of_the_host_are_known_in_a_document_without_a_file() {
    let module = "component Mention(name: string) { Text(name) }\nlet limit = 4";
    let environment = Environment {
        modules: [("app:people".to_owned(), module.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");
    let import = "import people from \"app:people\"\n";
    let used = format!("{import}people.Men‸tion(name: \"a\")");
    assert_eq!(client.inserted(&used), "Mention");
    assert_eq!(client.issues(), [""; 0]);
    assert_eq!(
        client.hover(&used),
        "people.Mention(name: string) *component · Module · app:people*"
    );
    assert_eq!(
        client.inserted("import other from \"app:other\"\nother.li‸"),
        "slice() split()"
    );
}

#[test]
fn import_completion_limits_the_ranked_results_and_the_resolve_cache() {
    let mut env = Environment::default();
    let mut host = Host::default();
    for i in 0..=300 {
        let manifest =
            r#"{"name":"pack","functions":[{"name":"pack.read","kind":"pure","access":"public"}]}"#
                .replace("pack", &format!("pack{i:03}"));
        env.libraries
            .declare(loom_compiler::libraries::Library::from_json(&manifest).unwrap());
        host.manifests.push(value(&manifest));
    }
    let mut client = Client(Server::new(env, host));
    client.ask("initialize", "{}");
    let list = client.at_mark("completion", "import pack‸");
    let items = list.field("items").as_list().unwrap();
    assert_eq!(items.len(), 300);
    assert_eq!(items[299].string("label"), Some("pack299"));
    let last = client.ask("completionItem/resolve", &encode(&items[299]));
    assert!(last.contains("documentation"));
    let extra = client.ask(
        "completionItem/resolve",
        r#"{"label":"pack300","data":300}"#,
    );
    assert!(!extra.contains("documentation"));
    assert_eq!(client.inserted("import pack3‸"), "pack300");
}

#[test]
fn a_resolved_completion_has_its_documentation() {
    let mut client = Client::new(Host::default());
    let list = client.at_mark("completion", "import text\nText(text.measur‸)");
    let item = &list.field("items").as_list().unwrap()[0];
    let resolved = client.ask("completionItem/resolve", &encode(item));
    let text = resolved.field("documentation").string("value").unwrap();
    assert!(text.contains("- `font?: any`"), "{text}");
    assert!(text.contains("Returns `[number]`"), "{text}");
}

#[test]
fn a_completed_try_or_catch_keeps_its_block() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        ("Button(\"a\") { tr‸ }", "try {  } catch {  }"),
        ("Button(\"a\") { tr‸ { print(1) } catch err { print(err) } }", "try"),
        ("Button(\"a\") { try { print(1) } cat‸ err { print(err) } }", "catch"),
        ("Button(\"a\") { try { print(1) } cat‸ { print(2) } }", "catch"),
        ("Button(\"a\") { try { print(1) } cat‸ }", "catch {  }"),
        ("Button(\"a\") { try { print(1) } cat‸\nwithAnimation { print(2) } }", "catch {  }"),
    ] {
        let answer = client.at_mark("completion", source);
        let label = expected.split(' ').next();
        let items = answer.field("items").as_list().unwrap();
        let item = items.iter().find(|item| item.string("label") == label);
        let found = item.and_then(|item| item.field("textEdit").string("newText"));
        assert_eq!(found, Some(expected), "{source}");
    }
}

#[test]
fn wrong_arguments_end_the_server_with_code_2() {
    for arguments in [
        &["--unknown", "a"][..],
        &["--trust", "nobody"],
        &["--prelude", "/no/such.loom"],
        &["extra"],
    ] {
        let words: Vec<String> = arguments.iter().map(|word| word.to_string()).collect();
        assert_eq!(Launch::new(&words).run(), 2, "{arguments:?}");
    }
}

#[test]
fn imported_members_follow_equivalent_alias_spellings() {
    let mut client = Client::new(Host::default());
    for (alias, usage) in [
        ("ve\u{212a}", "veK"),
        ("veK", "ve\u{212a}"),
        ("café", "cafe\u{301}"),
        ("cafe\u{301}", "café"),
    ] {
        let start = format!("import {alias} from \"loom:vec3\"\nText(str({usage}.");
        assert_eq!(
            client.inserted(&format!("{start}do‸))")),
            "dot(a: , b: ) qdot(a: , b: )"
        );
        assert_eq!(
            client.help(&format!("{start}dot([1], ‸)))")),
            format!("{usage}.dot(a, b) #1")
        );
        assert_eq!(
            client.hover(&format!("{start}do‸t([1], [2])))")),
            format!("{usage}.dot(a, b) *pure · Module · loom:vec3*")
        );
    }
    let other = "import veK from \"loom:vec3\"\nText(str(vek.";
    assert!(
        !client
            .inserted(&format!("{other}do‸))"))
            .contains("dot(a: ")
    );
    assert_eq!(client.help(&format!("{other}dot([1], ‸)))")), "");
    assert_eq!(client.hover(&format!("{other}do‸t([1], [2])))")), "");
}

#[test]
fn a_parameter_hides_equivalent_state_completions_only_in_its_scope() {
    let mut client = Client::new(Host::default());
    for (state, local) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let start = format!("state {state} = \"global\"\nfunc title({local}: string) = ");
        for (source, name, signature) in [
            (
                format!("{start}caf‸é\nText(title(\"local\"))"),
                local,
                format!("let {local}: string"),
            ),
            (
                format!("{start}{state}‸\nText(title(\"local\"))"),
                local,
                format!("let {local}: string"),
            ),
            (
                format!("{start}{local}\nText(caf‸é)"),
                state,
                format!("state {state}"),
            ),
        ] {
            let list = client.at_mark("completion", &source);
            let mut candidates = list
                .field("items")
                .as_list()
                .unwrap()
                .iter()
                .filter(|i| i.string("label").is_some_and(|s| s.starts_with("caf")));
            let item = candidates.next().unwrap();
            assert!(candidates.next().is_none());
            assert_eq!(item.string("label"), Some(name));
            assert_eq!(item.field("textEdit").string("newText"), Some(name));
            let resolved = client.ask("completionItem/resolve", &encode(item));
            let text = resolved.field("documentation").string("value").unwrap();
            assert!(text.contains(&signature), "{text}");
        }
    }
    let source = "state cafe = 1\nfunc title(cafE) = caf‸E";
    assert!(client.inserted(source).starts_with("cafE cafe"));
}

#[test]
fn a_local_does_not_hide_its_initializer() {
    let mut client = Client::new(Host::default());
    for body in [
        "VStack { let grid = gr‸; Text(str(grid)) }",
        "on load() { let grid = gr‸; emit(\"loaded\", grid) }",
    ] {
        let source = format!("func grid() = 42\n{body}");
        assert!(client.inserted(&source).starts_with("grid()"));
    }
}

#[test]
fn completions_offer_locals_after_the_initializer_and_before_the_next_token() {
    let mut client = Client::new(Host::default());
    let mut offers_local = |source| {
        let list = client.at_mark("completion", source);
        let items = list.field("items").as_list().unwrap();
        let Some(item) = items
            .iter()
            .find(|item| item.string("label") == Some("clock"))
        else {
            return false;
        };
        let resolved = client.ask("completionItem/resolve", &encode(item));
        let text = resolved.field("documentation").string("value").unwrap();
        text.lines().nth(1) == Some("let clock")
    };
    for source in [
        "Text(\"a\").onTap { let clock = after(1) { }‸\n clock.can",
        "Text(\"a\").onTap { let clock = after(1) { }\n‸ clock.can",
        "on load() { let clock = after(1) { ‸ } }",
        "on load() { let clock = after(1) { ‸",
        "on load() { var clock = 1\n    ‸\n    clock += 1 }",
        "import ui\non load() { let clock = await ui.request(1)\n    ‸\n    emit(\"tick\", clock) }",
        "VStack { let clock = n => n + 1\n    ‸\n    Text(str(clock(1))) }",
        "VStack { let clock = str(\n    \"🙂\"\n)\r\n    ‸\r\n    Text(clock) }",
        "component Card(clock: string) { VStack { let clock = clock\n    ‸\n    Text(clock) } }",
    ] {
        assert!(offers_local(source), "{source}");
    }
    for source in [
        "on load() { let clock = after(‸1) { } }",
        "on load() { let clock = 1 +\n    ‸2\n    emit(\"tick\", clock) }",
        "on load() { let clock = 1 + ‸  }",
        "on load() { if true { let clock = 1 }\n    ‸\n}",
        "VStack { let clock = ‸  }",
        "VStack { let clock = n => n + ‸1\n    Text(str(clock(1))) }",
        "VStack { let clock = str(\n    ‸1\n)\n Text(clock) }",
    ] {
        assert!(!offers_local(source), "{source}");
    }
}

#[test]
fn local_completion_and_hover_use_the_same_binding() {
    let mut client = Client::new(Host::default());
    for (source, signature) in [
        (
            "state grid = 1\ncomponent Rows() { VStack { slot row(42) } }\nRows { slot row(grid) { Text(str(gr‸id)) } }",
            "let grid",
        ),
        (
            "state grid = 1\nRows { slot row(grid) { Text(str(grid)) }; slot footer { Text(str(gr‸id)) } }",
            "state grid",
        ),
        (
            "state grid = 1\ncomponent Rows() { VStack { slot row(grid) { Text(str(gr‸id)) } } }",
            "state grid",
        ),
        (
            "state grid = 1\ncomponent Rows() { slot row(grid) { Text(str(gr‸id)) } }",
            "state grid",
        ),
        (
            "tiles(items: range(2)) { slot cell(item, grid) { Text(str(gr‸id)) } }\ncomponent tiles(items) { for i in items { slot cell(i, 2) } }",
            "let grid",
        ),
        (
            "state grid = 1\nRows { slot row(grid) { Text(str(grid)) } }\nText(str(gr‸id))",
            "state grid",
        ),
        ("Rows { slot Text(grid) { Text(str(gr‸id)) } }", "let grid"),
        (
            "ui.Rows { slot row(grid) { VStack { Text(str(gr‸id))",
            "let grid",
        ),
        (
            "state grid = 1\non load() { var grid = gr‸id + 1 }",
            "state grid",
        ),
        (
            "component Card(grid: string) { VStack { let grid = gr‸id; Text(grid) } }",
            "let grid: string",
        ),
        (
            "component Card(grid: string) { VStack { let grid = 1; Text(gr‸id) } }",
            "let grid",
        ),
        (
            "func grid() = 1\nVStack { let grid = gr‸id(); Text(grid) }",
            "func grid()",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(gr‸id) }",
            "let grid",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(str(gr‸id())) }",
            "func grid()",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(\"\\(gr‸id())\") }",
            "func grid()",
        ),
        (
            "state grid = 1\non start() { let grid = after(grid) { gr‸id.cancel() } }",
            "let grid",
        ),
        (
            "func grid(n) = n\nVStack { let grid = n => n + 1; Text(gr‸id(1)) }",
            "let grid",
        ),
        (
            "state grid = 1\nList { for grid in [2] { Text(str(grid)) }.rowHeight(max(1, gr‸id)) }",
            "let grid",
        ),
        (
            "type Row { height: int }\nstate rows: [Row] = []\nList { for grid in rows key grid.height { Text(str(grid.height)) }.onMove(hold: true) { emit(\"move\", from, to) }.rowHeight(gr‸id.height) }",
            "let grid: Row",
        ),
        (
            "state grid = 1\nList { for row, grid in [2] { Text(str(grid)) }.rowHeight(gr‸id) }",
            "state grid",
        ),
        (
            "state grid = 1\nList { for row in [2] { let grid = row; Text(str(grid)) }.rowHeight(gr‸id) }",
            "state grid",
        ),
        (
            "state grid = 1\nList { for grid in [2] { Text(str(grid)) }.rowHeight(grid).onMove { emit(\"move\", gr‸id) } }",
            "state grid",
        ),
        (
            "state grid = 1\nList { for grid in [2] { Text(str(grid)) }.onMove { emit(\"move\", gr‸id) }.rowHeight(grid) }",
            "state grid",
        ),
    ] {
        let list = client.at_mark("completion", source);
        let mut matches = list
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .filter(|item| item.string("label") == Some("grid"));
        let item = matches.next().unwrap();
        assert!(matches.next().is_none());
        let resolved = client.ask("completionItem/resolve", &encode(item));
        let text = resolved.field("documentation").string("value").unwrap();
        assert_eq!(text.lines().nth(1), Some(signature), "{source}");
        assert!(
            client.hover(source).starts_with(&format!("{signature} *")),
            "{source}"
        );
    }
}

#[test]
fn the_arguments_of_a_soft_body_are_explained() {
    let mut client = Client::new(Host::default());
    let answer = client.at_mark("hover", "Physics { Rect().body(.soft, com‸pressibility: 2) }");
    let text = answer.field("contents").string("value").unwrap();
    assert!(text.contains("Gas compliance"), "{text}");
}

#[test]
fn prelude_types_and_enums_complete_and_hover_without_local_type_or_enum() {
    let prelude = concat!(
        "type Account { handle: string, verified: bool }\n",
        "enum Filter { all, unread }\n",
    );
    let mut client = Client::new(Host {
        prelude: Some(prelude.into()),
        ..Host::default()
    });
    for (source, expected) in [
        (
            "state account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.‸)",
            "handle verified",
        ),
        (
            "state account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.ha‸)",
            "handle",
        ),
        (
            "state filter: Filter = .‸\nText(\"a\")",
            "all unread",
        ),
        (
            "state filter: Filter = .all\nText(filter == .‸ ? \"a\" : \"b\")",
            "all unread",
        ),
        (
            "state filter: Filter = .all\nText(Filter.‸)",
            "all unread allCases",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        assert_eq!(client.inserted(source), expected, "{source}");
    }
    for (source, expected) in [
        (
            "state account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.ha‸ndle)",
            "handle: string *field · Record Field*",
        ),
        (
            "state filter: Filter = .un‸read\nText(\"a\")",
            ".unread *enum · Enum*",
        ),
        (
            "state filter: Filter = .all\nText(filter == .un‸read ? \"a\" : \"b\")",
            ".unread *enum · Enum*",
        ),
        (
            "state filter: Filter = .all\nText(Filter.un‸read)",
            ".unread *enum · Enum*",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        assert_eq!(client.hover(source), expected, "{source}");
    }
}

#[test]
fn module_imported_types_and_enums_complete_and_hover_without_local_type_or_enum() {
    let models = concat!(
        "type Account { handle: string, verified: bool }\n",
        "enum Filter { all, unread }\n",
    );
    let environment = Environment {
        modules: [("app:models".to_owned(), models.to_owned())].into(),
        ..Environment::default()
    };
    let mut host_client = Client(Server::new(environment, Host::default()));
    host_client.ask("initialize", "{}");
    for (source, expected) in [
        (
            "import \"app:models\"\nstate account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.‸)",
            "handle verified",
        ),
        (
            "import \"app:models\"\nstate filter: Filter = .‸\nText(\"a\")",
            "all unread",
        ),
        (
            "import \"app:models\"\nstate filter: Filter = .all\nText(filter == .‸ ? \"a\" : \"b\")",
            "all unread",
        ),
        (
            "import \"app:models\"\nText(Filter.‸)",
            "all unread allCases",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        assert_eq!(host_client.inserted(source), expected, "{source}");
    }
    for (source, expected) in [
        (
            "import \"app:models\"\nstate account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.ha‸ndle)",
            "handle: string *field · Record Field*",
        ),
        (
            "import \"app:models\"\nstate filter: Filter = .un‸read\nText(\"a\")",
            ".unread *enum · Enum*",
        ),
        (
            "import \"app:models\"\nText(Filter.un‸read)",
            ".unread *enum · Enum*",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        assert_eq!(host_client.hover(source), expected, "{source}");
    }

    let dir = std::env::temp_dir().join(format!(
        "loom-completion-mod-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("models.loom"), models).unwrap();
    let dir = dir.canonicalize().unwrap();
    let screen = dir.join("screen.loom");
    let uri = navigation::uri(&screen);
    let mut file_client = Client::new(Host::default());
    let at_file = |client: &mut Client, method: &str, source: &str| {
        let (before, after) = source.split_once('‸').unwrap();
        let line = before.rsplit('\n').next().unwrap();
        let text = quote(&format!("{before}{after}"));
        let document = format!(
            r#"{{"textDocument":{{"uri":{},"text":{text}}}}}"#,
            quote(&uri)
        );
        client.message("", "textDocument/didOpen", &document);
        let (row, column) = (before.matches('\n').count(), line.encode_utf16().count());
        let place = format!(r#"{{"line":{row},"character":{column}}}"#);
        let params = format!(
            r#"{{"textDocument":{{"uri":{}}},"position":{place}}}"#,
            quote(&uri)
        );
        client.ask(&format!("textDocument/{method}"), &params)
    };
    for (source, expected) in [
        (
            "import \"./models.loom\"\nstate account: Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.‸)",
            "handle verified",
        ),
        (
            "import \"./models.loom\"\nstate filter: Filter = .‸\nText(\"a\")",
            "all unread",
        ),
        (
            "import models from \"./models.loom\"\nstate account: models.Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.‸)",
            "handle verified",
        ),
        (
            "import models from \"./models.loom\"\nstate filter: models.Filter = .all\nText(filter == .‸ ? \"a\" : \"b\")",
            "all unread",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        let answer = at_file(&mut file_client, "completion", source);
        let items = answer.field("items").as_list().unwrap().iter().take(5);
        let texts: Vec<_> = items
            .map(|i| i.field("textEdit").string("newText").unwrap())
            .collect();
        assert_eq!(texts.join(" "), expected, "{source}");
    }
    for (source, expected) in [
        (
            "import models from \"./models.loom\"\nstate account: models.Account = [\"handle\": \"ada\", \"verified\": true]\nText(account.ha‸ndle)",
            "handle: string *field · Record Field*",
        ),
        (
            "import models from \"./models.loom\"\nstate filter: models.Filter = .all\nText(filter == .un‸read ? \"a\" : \"b\")",
            ".unread *enum · Enum*",
        ),
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        let answer = at_file(&mut file_client, "hover", source);
        let text = answer.field("contents").string("value").unwrap_or_default();
        let text = text.replace("```loom\n", "").replace("\n```\n\n", " ");
        assert_eq!(text.lines().next().unwrap_or_default(), expected, "{source}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn annotation_only_builtin_date_completes_and_hovers_without_type_or_enum_text() {
    let mut client = Client::new(Host::default());
    for source in [
        "state d: date? = dateParse(\"2026-01-01\")\nText(d.se‸)",
        "state d: date? = dateParse(\"2026-01-01\")\nText(d?.se‸)",
        "state d: date? = dateParse(\"2026-01-01\")\nText(d.‸)",
    ] {
        assert!(!source.contains("type") && !source.contains("enum"), "{source}");
        assert_eq!(client.inserted(source), "seconds", "{source}");
    }
    let state_hover = "state d: date? = dateParse(\"2026-01-01\")\nText(d.se‸conds)";
    assert_eq!(client.hover(state_hover), "seconds: number *field · Record Field*");
    for declaration in [
        "state seed: int = 0",
        "let seed: int = 0",
        "var seed: int = 0",
        "func read(d: date) = d",
        "func one() -> int = 1",
        "func identity<T>(a) = a",
    ] {
        let prefix = format!("{declaration}\nText(dateParse(\"2026-01-01\").se‸");
        for suffix in [")", "", ")\nText(\""] {
            let source = format!("{prefix}{suffix}");
            assert!(!source.contains("type") && !source.contains("enum"), "{source}");
            assert_eq!(client.inserted(&source), "seconds", "{source}");
        }
        let hover = format!("{declaration}\nText(dateParse(\"2026-01-01\").se‸conds)");
        assert_eq!(client.hover(&hover), "seconds: number *field · Record Field*", "{hover}");
    }
}

#[test]
fn module_typed_constants_and_enums_complete_and_hover_without_mangled_names() {
    let models = concat!(
        "enum Filter { all, active }\n",
        "type Config { title: string, current: Filter, filters: [Filter], opt: Filter? }\n",
        "let cfg: Config = [\"title\": \"Hi\", \"current\": .active, \"filters\": [.all], \"opt\": nil]\n",
        "let mode: Filter = .active\n",
    );
    let environment = Environment {
        modules: [("app:models".to_owned(), models.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");

    for source in [
        "import \"app:models\"\nText(cfg.‸)",
        "import M from \"app:models\"\nText(M.cfg.‸)",
    ] {
        let list = client.at_mark("completion", source);
        let mut pairs: Vec<_> = list
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item.string("label").unwrap().to_owned(),
                    item.string("detail").unwrap().to_owned(),
                )
            })
            .collect();
        pairs.sort();
        assert_eq!(
            pairs,
            [
                ("current".to_owned(), "Filter".to_owned()),
                ("filters".to_owned(), "[Filter]".to_owned()),
                ("opt".to_owned(), "Filter?".to_owned()),
                ("title".to_owned(), "string".to_owned()),
            ],
            "{source}"
        );
    }

    for (source, expected) in [
        (
            "import \"app:models\"\nText(cfg.ti‸tle)",
            "title: string *field · Record Field*",
        ),
        (
            "import M from \"app:models\"\nText(M.cfg.ti‸tle)",
            "title: string *field · Record Field*",
        ),
        (
            "import \"app:models\"\nText(cfg.cur‸rent)",
            "current: Filter *field · Record Field*",
        ),
        (
            "import M from \"app:models\"\nText(M.cfg.cur‸rent)",
            "current: Filter *field · Record Field*",
        ),
    ] {
        assert_eq!(client.hover(source), expected, "{source}");
        let full = client
            .at_mark("hover", source)
            .field("contents")
            .string("value")
            .unwrap()
            .to_owned();
        assert!(!full.contains('@'), "{source}: {full}");
    }

    for source in [
        "import \"app:models\"\nText(mode == .‸ ? \"a\" : \"b\")",
        "import M from \"app:models\"\nText(M.mode == .‸ ? \"a\" : \"b\")",
        "import \"app:models\"\nText(cfg.current == .‸ ? \"a\" : \"b\")",
        "import M from \"app:models\"\nText(M.cfg.current == .‸ ? \"a\" : \"b\")",
    ] {
        let list = client.at_mark("completion", source);
        let items = list.field("items").as_list().unwrap();
        let mut pairs: Vec<_> = items
            .iter()
            .map(|item| {
                (
                    item.string("label").unwrap().to_owned(),
                    item.string("detail").unwrap().to_owned(),
                )
            })
            .collect();
        pairs.sort();
        assert_eq!(
            pairs,
            [
                ("active".to_owned(), "Filter".to_owned()),
                ("all".to_owned(), "Filter".to_owned()),
            ],
            "{source}"
        );
        for item in items {
            let resolved = client.ask("completionItem/resolve", &encode(item));
            let text = resolved.field("documentation").string("value").unwrap();
            assert!(!text.contains('@'), "{source}: {text}");
            assert!(text.contains("of Filter."), "{source}: {text}");
        }
    }

    for source in [
        "import \"app:models\"\nText(Filter.‸)",
        "import M from \"app:models\"\nText(M.Filter.‸)",
    ] {
        let list = client.at_mark("completion", source);
        let items = list.field("items").as_list().unwrap();
        let mut pairs: Vec<_> = items
            .iter()
            .map(|item| {
                (
                    item.string("label").unwrap().to_owned(),
                    item.string("detail").unwrap().to_owned(),
                )
            })
            .collect();
        pairs.sort();
        assert_eq!(
            pairs,
            [
                ("active".to_owned(), "Filter".to_owned()),
                ("all".to_owned(), "Filter".to_owned()),
                ("allCases".to_owned(), "[Filter]".to_owned()),
            ],
            "{source}"
        );
        for item in items {
            let resolved = client.ask("completionItem/resolve", &encode(item));
            let text = resolved.field("documentation").string("value").unwrap();
            assert!(!text.contains('@'), "{source}: {text}");
            if item.string("label") == Some("allCases") {
                assert!(text.contains("Case allCases of [Filter]."), "{source}: {text}");
            } else {
                assert!(text.contains("of Filter."), "{source}: {text}");
            }
        }
    }

    for (source, snippet) in [
        ("import \"app:models\"\nText(Filter.ac‸tive)", "Case active of Filter."),
        ("import M from \"app:models\"\nText(M.Filter.ac‸tive)", "Case active of Filter."),
        ("import \"app:models\"\nText(Filter.all‸Cases)", "Case allCases of [Filter]."),
        ("import M from \"app:models\"\nText(M.Filter.all‸Cases)", "Case allCases of [Filter]."),
        ("import \"app:models\"\nText(mode == .ac‸tive ? \"a\" : \"b\")", "Case active of Filter."),
        ("import M from \"app:models\"\nText(M.mode == .ac‸tive ? \"a\" : \"b\")", "Case active of Filter."),
    ] {
        let full = client
            .at_mark("hover", source)
            .field("contents")
            .string("value")
            .unwrap()
            .to_owned();
        assert!(!full.contains('@'), "{source}: {full}");
        assert!(full.contains(snippet), "{source}: {full}");
    }
}

#[test]
fn module_types_enums_and_action_functions_complete_hover_and_show_signature_help() {
    let module = concat!(
        "type Account { handle: string, active: bool }\n",
        "enum Filter { all, unread, named(string) }\n",
        "component Badge(label: string) { Text(label) }\n",
        "func formatTag(prefix: string, name: string) -> string = prefix + name\n",
        "func notify(message: string, urgent: bool) { emit(\"notify\", message, urgent) }\n",
        "async func refresh(id: int, force: bool) -> Account { return [\"handle\": str(id), \"active\": force] }\n",
        "let defaultLimit: int = 20\n",
    );
    let environment = Environment {
        modules: [("app:kit".to_owned(), module.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");

    for (source, expected) in [
        ("import \"app:kit\"\nstate account: Acc‸", "Account"),
        ("import \"app:kit\"\nstate filter: Fil‸", "Filter"),
        ("import M from \"app:kit\"\nstate account: M.‸", "Account Filter"),
        ("import M from \"app:kit\"\nstate account: M.Acc‸", "Account"),
        ("import M from \"app:kit\"\nstate filter: M.Fil‸", "Filter"),
        ("import M from \"app:kit\"\nfunc pick(f: M.Fi‸) -> M.Account = f", "Filter"),
        ("import M from \"app:kit\"\nstate account: M‸", "M. number"),
        ("import \"app:kit\"\non load() { await ref‸ }", "refresh(id: , force: )"),
        ("import M from \"app:kit\"\non load() { await M.‸ }", "refresh(id: , force: )"),
        ("import M from \"app:kit\"\non load() { await M.ref‸ }", "refresh(id: , force: )"),
        ("import M from \"app:kit\"\non load() { await M‸ }", "M.refresh(id: , force: )"),
        ("import \"app:kit\"\non load() { not‸ }", "notify(message: , urgent: )"),
        ("import \"app:kit\"\non load() { defau‸ }", "defaultLimit"),
        ("import \"app:kit\"\nText(Acc‸)", "Account"),
        ("import \"app:kit\"\nText(Fil‸)", "Filter filter() filterEq() formatFileSize()"),
        ("import M from \"app:kit\"\nText(M.Acc‸)", "Account"),
        ("import M from \"app:kit\"\nText(M.Fil‸)", "Filter"),
        ("import M from \"app:kit\"\non load() { M.not‸ }", "notify(message: , urgent: )"),
        ("import M from \"app:kit\"\non load() { M.ref‸ }", ""),
        ("import M from \"app:kit\"\non load() { await M.refresh‸ }", "refresh(id: , force: )"),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}");
    }

    assert!(!client.inserted("import \"app:kit\"\nText(not‸)").contains("notify"));
    assert!(!client.inserted("import \"app:kit\"\nText(ref‸)").contains("refresh"));
    assert!(!client.inserted("import \"app:kit\"\non load() { ref‸ }").contains("refresh"));
    assert!(!client.inserted("import M from \"app:kit\"\nText(M.not‸)").contains("notify"));
    assert!(!client.inserted("import M from \"app:kit\"\nText(M.ref‸)").contains("refresh"));
    assert!(!client.inserted("import M from \"app:kit\"\non load() { M.Bad‸ }").contains("Badge"));
    assert!(!client.inserted("import M from \"app:kit\"\non load() { await M.not‸ }").contains("notify"));

    for (source, expected) in [
        (
            "import \"app:kit\"\nstate account: Acc‸ount = [:]",
            "type Account { active: bool, handle: string } *type · Module · app:kit*",
        ),
        (
            "import \"app:kit\"\nstate filter: Fil‸ter = .all",
            "enum Filter { all, unread, named(string) } *type · Module · app:kit*",
        ),
        (
            "import \"app:kit\"\non load() { not‸ify(\"hi\", true) }",
            "notify(message: string, urgent: bool) *action · Module · app:kit*",
        ),
        (
            "import \"app:kit\"\non load() { await ref‸resh(1, false) }",
            "refresh(id: int, force: bool) -> Account *async · Module · app:kit*",
        ),
        (
            "import M from \"app:kit\"\nstate account: M.Acc‸ount = [:]",
            "type M.Account { active: bool, handle: string } *type · Module · app:kit*",
        ),
        (
            "import M from \"app:kit\"\nstate filter: M.Fil‸ter = .all",
            "enum M.Filter { all, unread, named(string) } *type · Module · app:kit*",
        ),
        (
            "import M from \"app:kit\"\non load() { M.not‸ify(\"hi\", true) }",
            "M.notify(message: string, urgent: bool) *action · Module · app:kit*",
        ),
        (
            "import M from \"app:kit\"\non load() { await M.ref‸resh(1, false) }",
            "M.refresh(id: int, force: bool) -> Account *async · Module · app:kit*",
        ),
    ] {
        assert_eq!(client.hover(source), expected, "{source}");
    }

    for (source, expected) in [
        (
            "import \"app:kit\"\non load() { notify(\"hi\", ‸true) }",
            "notify(message: string, urgent: bool) #1",
        ),
        (
            "import \"app:kit\"\non load() { await refresh(1, ‸false) }",
            "refresh(id: int, force: bool) -> Account #1",
        ),
        (
            "import M from \"app:kit\"\non load() { M.notify(\"hi\", ‸true) }",
            "M.notify(message: string, urgent: bool) #1",
        ),
        (
            "import M from \"app:kit\"\non load() { await M.refresh(1, ‸false) }",
            "M.refresh(id: int, force: bool) -> Account #1",
        ),
    ] {
        assert_eq!(client.help(source), expected, "{source}");
    }
}

#[test]
fn prelude_types_enums_functions_and_constants_complete_hover_and_show_signature_help() {
    let prelude = concat!(
        "type Account { handle: string, verified: bool }\n",
        "enum Filter { all, unread, named(string) }\n",
        "func formatBadge(count: int, compact: bool) -> string {\n",
        "    let hiddenInsideFunc = \"secret\"\n",
        "    return compact ? str(count) : hiddenInsideFunc\n",
        "}\n",
        "let defaultSpacing: int = 12\n",
        "component Banner(title: string) {\n",
        "    let hiddenInsideComponent = 1\n",
        "    Text(title)\n",
        "}\n",
    );
    let mut client = Client::new(Host {
        name: "Notebook".into(),
        prelude: Some(prelude.into()),
        prelude_docs: "| Name | Use |\n|---|---|\n| `Account` | User account record. |\n| `formatBadge` | Formats a badge count. |".into(),
        ..Host::default()
    });

    for (source, expected) in [
        ("state account: Acc‸", "Account"),
        ("state filter: Fil‸", "Filter"),
        ("func pick(a: Acc‸) -> Filter = .all", "Account"),
        ("func pick(a: Account) -> Fil‸", "Filter"),
        ("Text(Acc‸)", "Account"),
        ("Text(Fil‸)", "Filter filter() filterEq() formatFileSize()"),
        ("Text(formatB‸)", "formatBadge()"),
        ("Text(str(defaultSp‸))", "defaultSpacing"),
        ("on load() { let x = formatB‸ }", "formatBadge()"),
        ("on load() { let x = defaultSp‸ }", "defaultSpacing"),
        ("on load() { let x = Fil‸ }", "Filter filter() filterEq() formatFileSize()"),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}");
    }

    assert!(!client.inserted("Text(hiddenIn‸)").contains("hiddenInside"));

    for (source, expected) in [
        (
            "state account: Acc‸ount = [:]",
            "type Account { handle: string, verified: bool } *type · Prelude*",
        ),
        (
            "state filter: Fil‸ter = .all",
            "enum Filter { all, unread, named(string) } *type · Prelude*",
        ),
        (
            "Text(formatB‸adge(3, true))",
            "func formatBadge(count: int, compact: bool) -> string *pure · Prelude*",
        ),
        (
            "Text(str(defaultSp‸acing))",
            "let defaultSpacing: int *value · Prelude*",
        ),
    ] {
        assert_eq!(client.hover(source), expected, "{source}");
    }

    assert_eq!(
        client.help("Text(formatBadge(3, ‸true))"),
        "func formatBadge(count: int, compact: bool) -> string #1"
    );
}

#[test]
fn signature_help_prefers_the_import_over_the_host_prelude() {
    let environment = Environment {
        modules: [("app:kit".into(), "func label(id: int) -> string = str(id)".into())].into(),
        ..Environment::default()
    };
    let host = Host {
        prelude: Some("func label(text: string) -> string = text".into()),
        ..Host::default()
    };
    let mut client = Client(Server::new(environment, host));
    client.ask("initialize", "{}");
    assert_eq!(client.help("Text(label(‸))"), "func label(text: string) -> string #0");
    assert_eq!(
        client.help("import \"app:kit\"\nText(label(‸))"),
        "label(id: int) -> string #0"
    );
}

#[test]
fn foreach_completes_and_hovers_over_parameters_typed_locals_and_nested_loops() {
    let mut client = Client::new(Host::default());
    let header = "type Item { title: string, count: int }\n";
    for source in [
        format!("{header}component ListView(items: [Item]) {{ ForEach item in items {{ Text(item.‸) }} }}"),
        format!("{header}component ListView(items: [Item]) {{ ForEach item in items key item.‸ {{ Text(\"a\") }} }}"),
        format!("{header}func walk(items: [Item]) {{ for item in items {{ emit(\"row\", item.‸) }} }}"),
        format!("{header}VStack {{ let items: [Item] = []; ForEach item in items {{ Text(item.‸) }} }}"),
        format!("{header}on load() {{ var items: [Item] = []; for item in items {{ emit(\"row\", item.‸) }} }}"),
        format!("{header}VStack {{ let single: Item = [\"title\": \"a\", \"count\": 1]; Text(single.‸) }}"),
        format!("{header}state groups: [[Item]] = []\nForEach group in groups {{ ForEach item in group {{ Text(item.‸) }} }}"),
        format!("{header}type Group {{ items: [Item] }}\nstate groups: [Group] = []\nForEach group in groups {{ ForEach item in group.items {{ Text(item.‸) }} }}"),
    ] {
        assert_eq!(client.inserted(&source), "title count", "{source}");
    }
    for (source, expected) in [
        (
            format!("{header}component ListView(items: [Item]) {{ ForEach item in items {{ Text(it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}component ListView(items: [Item]) {{ ForEach item in items {{ Text(item.ti‸tle) }} }}"),
            "title: string *field · Type · Item*",
        ),
        (
            format!("{header}func walk(items: [Item]) {{ for item in items {{ emit(\"row\", it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}func walk(items: [Item]) {{ for item in items {{ emit(\"row\", item.ti‸tle) }} }}"),
            "title: string *field · Type · Item*",
        ),
        (
            format!("{header}VStack {{ let items: [Item] = []; ForEach item in items {{ Text(it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}VStack {{ let items: [Item] = []; ForEach item in items {{ Text(item.ti‸tle) }} }}"),
            "title: string *field · Type · Item*",
        ),
        (
            format!("{header}VStack {{ let single: Item = [\"title\": \"a\", \"count\": 1]; Text(si‸ngle.title) }}"),
            "let single: Item *state · This Document*",
        ),
        (
            format!("{header}VStack {{ let single: Item = [\"title\": \"a\", \"count\": 1]; Text(single.ti‸tle) }}"),
            "title: string *field · Type · Item*",
        ),
        (
            format!("{header}state groups: [[Item]] = []\nForEach group in groups {{ ForEach item in group {{ Text(it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}state groups: [[Item]] = []\nForEach group in groups {{ ForEach item in group {{ Text(item.ti‸tle) }} }}"),
            "title: string *field · Type · Item*",
        ),
        (
            format!("{header}type Group {{ items: [Item] }}\nstate groups: [Group] = []\nForEach group in groups {{ ForEach item in group.items {{ Text(it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}type Group {{ items: [Item] }}\nstate groups: [Group] = []\nForEach group in groups {{ ForEach item in group.items {{ Text(item.ti‸tle) }} }}"),
            "title: string *field · Type · Item*",
        ),
    ] {
        assert_eq!(client.hover(&source), expected, "{source}");
    }
    let isolated = concat!(
        "type Other { wrong: string }\n",
        "type Item { title: string }\n",
        "state items: [Item] = []\n",
        "component Ignored(items: [Other]) { Text(\"a\") }\n",
        "VStack { ForEach item in items { Text(item.‸) } }",
    );
    assert_eq!(client.inserted(isolated), "title");
}

#[test]
fn unicode_canonical_equivalence_works_for_variables_fields_loops_and_enums() {
    let mut client = Client::new(Host::default());
    for (decl, usage) in [
        ("café", "cafe\u{301}"),
        ("cafe\u{301}", "café"),
        ("K", "\u{212a}"),
        ("\u{212a}", "K"),
    ] {
        let field = format!("f{decl}");
        let field_use = format!("f{usage}");
        let record_state = format!(
            "type R{decl} {{ {field}: string }}\nstate v{decl}: R{usage} = [\"{field}\": \"hi\"]\nText(v{usage}."
        );
        assert_eq!(client.inserted(&format!("{record_state}‸)")), field, "{decl}/{usage}");
        assert_eq!(
            client.inserted(&format!("{record_state}{field_use}‸)")),
            field,
            "{decl}/{usage}"
        );
        assert_eq!(
            client.hover(&format!("{record_state}f‸{usage})")),
            format!("{field}: string *field · Type · R{usage}*"),
            "{decl}/{usage}"
        );

        let record_local = format!(
            "type R{decl} {{ {field}: string }}\nVStack {{ let v{decl}: R{usage} = [\"{field}\": \"hi\"]; Text(v{usage}.‸) }}"
        );
        assert_eq!(client.inserted(&record_local), field, "{decl}/{usage}");

        let loop_source = format!(
            "type R{decl} {{ {field}: string }}\nstate s{decl}: [R{decl}] = []\nForEach item in s{usage} key item.‸ {{ Text(\"a\") }}"
        );
        assert_eq!(client.inserted(&loop_source), field, "{decl}/{usage}");
        let loop_hover = format!(
            "type R{decl} {{ {field}: string }}\nstate s{decl}: [R{decl}] = []\nForEach item in s{usage} {{ Text(it‸em.{field}) }}"
        );
        assert_eq!(
            client.hover(&loop_hover),
            format!("let item: R{decl} *state · This Document*"),
            "{decl}/{usage}"
        );

        let case = format!("c{decl}");
        let case_use = format!("c{usage}");
        let enum_decl = format!("enum E{decl} {{ {case}, other }}\n");
        assert_eq!(
            client.inserted(&format!("{enum_decl}Text(E{usage}.‸)")),
            format!("{case} other allCases"),
            "{decl}/{usage}"
        );
        assert_eq!(
            client.inserted(&format!("{enum_decl}Text(E{usage}.{case_use}‸)")),
            case,
            "{decl}/{usage}"
        );
        assert_eq!(
            client.hover(&format!("{enum_decl}Text(E{usage}.c‸{usage})")),
            format!("E{decl}.{case} *enum · Enum · E{decl}*"),
            "{decl}/{usage}"
        );
        assert_eq!(
            client.hover(&format!("{enum_decl}Text(E{usage}.all‸Cases)")),
            format!("E{decl}.allCases: [E{decl}] *field · Enum · E{decl}*"),
            "{decl}/{usage}"
        );
        assert_eq!(
            client.inserted(&format!("{enum_decl}state v{decl}: E{usage} = .‸")),
            format!("{case} other"),
            "{decl}/{usage}"
        );
        assert_eq!(
            client.inserted(&format!(
                "{enum_decl}state v{decl}: E{usage} = .other\nText(v{usage} == .‸ ? \"a\" : \"b\")"
            )),
            format!("{case} other"),
            "{decl}/{usage}"
        );

        let shadowed = format!(
            "enum E{decl} {{ {case} }}\nstate E{usage} = \"x\"\nText(E{decl}.up‸)"
        );
        assert!(
            client.inserted(&shadowed).starts_with("upper"),
            "{decl}/{usage}: {}",
            client.inserted(&shadowed)
        );
    }
}

#[test]
fn local_enum_all_cases_completes_and_hovers() {
    let mut client = Client::new(Host::default());
    let list = client.at_mark("completion", "enum Tab { all, unread }\nText(Tab.‸)");
    let items = list.field("items").as_list().unwrap();
    let pairs: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item.string("label").unwrap().to_owned(),
                item.string("detail").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("all".to_owned(), "Tab".to_owned()),
            ("unread".to_owned(), "Tab".to_owned()),
            ("allCases".to_owned(), "[Tab]".to_owned()),
        ]
    );
    let all_cases = items
        .iter()
        .find(|item| item.string("label") == Some("allCases"))
        .unwrap();
    let resolved = client.ask("completionItem/resolve", &encode(all_cases));
    let resolved_text = resolved.field("documentation").string("value").unwrap();
    assert!(resolved_text.contains("Tab.allCases: [Tab]"), "{resolved_text}");
    assert!(resolved_text.contains("Returns `[Tab]`"), "{resolved_text}");

    assert_eq!(
        client.inserted("enum Tab { all, unread }\nText(Tab.allC‸)"),
        "allCases"
    );
    assert_eq!(
        client.hover("enum Tab { all, unread }\nText(Tab.all‸Cases)"),
        "Tab.allCases: [Tab] *field · Enum · Tab*"
    );
    let full_hover = client
        .at_mark("hover", "enum Tab { all, unread }\nText(Tab.all‸Cases)")
        .field("contents")
        .string("value")
        .unwrap()
        .to_owned();
    assert!(full_hover.contains("Returns `[Tab]`"), "{full_hover}");

    let leading = client.at_mark("completion", "enum Tab { all, unread }\nstate tab: Tab = .‸");
    let leading_labels: Vec<_> = leading
        .field("items")
        .as_list()
        .unwrap()
        .iter()
        .map(|item| item.string("label").unwrap())
        .collect();
    assert_eq!(leading_labels, ["all", "unread"]);
}

#[test]
fn qualified_all_cases_is_a_list_even_when_a_case_has_that_name() {
    let mut client = Client::new(Host::default());
    let source = "enum Tab { allCases, unread }\n";
    let reply = client.at_mark("completion", &format!("{source}Text(Tab.allC‸)"));
    let items = reply.field("items").as_list().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].string("label"), Some("allCases"));
    assert_eq!(items[0].string("detail"), Some("[Tab]"));
    assert_eq!(
        client.hover(&format!("{source}Text(Tab.all‸Cases)")),
        "Tab.allCases: [Tab] *field · Enum · Tab*"
    );
    assert_eq!(
        client.inserted(&format!("{source}state tab: Tab = .‸")),
        "allCases unread"
    );
}

#[test]
fn uppercase_module_alias_record_field_hover_beats_stdlib_and_modifiers() {
    let models = concat!(
        "type Config { filter: string, padding: int }\n",
        "let cfg: Config = [\"filter\": \"all\", \"padding\": 8]\n",
    );
    let environment = Environment {
        modules: [("app:models".to_owned(), models.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");
    assert_eq!(
        client.hover("import M from \"app:models\"\nText(M.cfg.fi‸lter)"),
        "filter: string *field · Record Field*"
    );
    assert_eq!(
        client.hover("import M from \"app:models\"\nText(str(M.cfg.pa‸dding))"),
        "padding: int *field · Record Field*"
    );
}

#[test]
fn loop_on_change_and_event_parameters_complete_and_hover() {
    let models = concat!(
        "enum Mode { idle, active }\n",
        "type Item { mode: Mode, title: string }\n",
        "let items: [Item] = [[\"mode\": .idle, \"title\": \"One\"]]\n",
        "let current: Item = [\"mode\": .active, \"title\": \"Two\"]\n",
        "let mode: Mode = .active\n",
    );
    let environment = Environment {
        modules: [("app:models".to_owned(), models.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");

    let header = concat!(
        "enum Mode { idle, active }\n",
        "type Item { mode: Mode, title: string }\n",
        "state items: [Item] = []\n",
        "state maybeItems: [Item]? = nil\n",
        "state picked: Item = [\"mode\": .idle, \"title\": \"Hi\"]\n",
        "state tab: Mode = .idle\n",
        "state query: string = \"\"\n",
        "state flag: bool = false\n",
        "func load() -> [Item] = items\n",
        "async func fetch() -> [Item] { return items }\n",
    );

    let field_pairs = |client: &mut Client, source: &str| -> Vec<(String, String)> {
        let list = client.at_mark("completion", source);
        let mut pairs: Vec<_> = list
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item.string("label").unwrap().to_owned(),
                    item.string("detail").unwrap().to_owned(),
                )
            })
            .collect();
        pairs.sort();
        pairs
    };
    let expected_fields = vec![
        ("mode".to_owned(), "Mode".to_owned()),
        ("title".to_owned(), "string".to_owned()),
    ];
    let expected_modes = vec![
        ("active".to_owned(), "Mode".to_owned()),
        ("idle".to_owned(), "Mode".to_owned()),
    ];

    for source in [
        format!("{header}VStack {{ for item, idx in maybeItems {{ Text(item.‸) }} }}"),
        format!("{header}VStack {{ for item, idx in load() {{ Text(item.‸) }} }}"),
        format!("{header}Button(\"Go\") {{ for item, idx in items {{ let t = item.‸ }} }}"),
        format!("{header}Button(\"Go\") {{ for item in load() {{ let t = item.‸ }} }}"),
        format!("{header}Button(\"Go\") {{ for item in filter(items, x => true) {{ let t = item.‸ }} }}"),
        format!("{header}Button(\"Go\") {{ for item in await fetch() {{ let t = item.‸ }} }}"),
        "import M from \"app:models\"\nButton(\"Go\") { for item in M.items { let t = item.‸ } }".to_owned(),
        format!("{header}Text(\"x\").onChange(of: picked) {{ let t = newValue.‸ }}"),
        format!("{header}Text(\"x\").onChange(of: picked) {{ let t = oldValue.‸ }}"),
        "import M from \"app:models\"\nText(\"x\").onChange(of: M.current) { let t = newValue.‸ }".to_owned(),
        "import M from \"app:models\"\nText(\"x\").onChange(of: M.current) { let t = oldValue.‸ }".to_owned(),
    ] {
        assert_eq!(field_pairs(&mut client, &source), expected_fields, "{source}");
    }

    for source in [
        format!("{header}Button(\"Go\") {{ for item in load() {{ if item.mode == .‸ {{ emit(\"ok\") }} }} }}"),
        format!("{header}Button(\"Go\") {{ for item in filter(items, x => true) {{ if item.mode == .‸ {{ emit(\"ok\") }} }} }}"),
        format!("{header}Text(\"x\").onChange(of: tab) {{ if newValue == .‸ {{ emit(\"ok\") }} }}"),
        format!("{header}Text(\"x\").onChange(of: tab) {{ if oldValue == .‸ {{ emit(\"ok\") }} }}"),
        "import M from \"app:models\"\nText(\"x\").onChange(of: M.mode) { if newValue == .‸ { emit(\"ok\") } }".to_owned(),
        format!("{header}Pager(selection: $tab) {{ Text(\"a\") }}.onChange {{ if newValue == .‸ {{ emit(\"ok\") }} }}"),
    ] {
        assert_eq!(field_pairs(&mut client, &source), expected_modes, "{source}");
    }

    for (source, expected) in [
        (
            format!("{header}VStack {{ for item, idx in maybeItems {{ Text(str(id‸x)) }} }}"),
            "let idx: int *state · This Document*",
        ),
        (
            format!("{header}VStack {{ for item, idx in load() {{ Text(it‸em.title) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}Button(\"Go\") {{ for item, idx in items {{ emit(\"r\", it‸em, idx) }} }}"),
            "let item: Item *state · This Document*",
        ),
        (
            format!("{header}Button(\"Go\") {{ for item, idx in items {{ emit(\"r\", item, id‸x) }} }}"),
            "let idx: int *state · This Document*",
        ),
        (
            format!("{header}Button(\"Go\") {{ for item in filter(items, x => true) {{ let t = item.ti‸tle }} }}"),
            "title: string *field · Record Field*",
        ),
        (
            "import M from \"app:models\"\nButton(\"Go\") { for item in M.items { let t = item.ti‸tle } }".to_owned(),
            "title: string *field · Record Field*",
        ),
        (
            format!("{header}Text(\"x\").onChange(of: picked) {{ emit(\"c\", new‸Value, oldValue) }}"),
            "let newValue: Item *state · This Document*",
        ),
        (
            format!("{header}Text(\"x\").onChange(of: picked) {{ emit(\"c\", newValue, old‸Value) }}"),
            "let oldValue: Item *state · This Document*",
        ),
        (
            "import M from \"app:models\"\nText(\"x\").onChange(of: M.current) { let t = newValue.ti‸tle }".to_owned(),
            "title: string *field · Record Field*",
        ),
        (
            format!("{header}TextField(\"q\", text: $query).onChange {{ emit(\"q\", new‸Value) }}"),
            "let newValue: string *state · This Document*",
        ),
        (
            format!("{header}Toggle(value: $flag, onChange: {{ emit(\"t\", new‸Value) }})"),
            "let newValue: bool *state · This Document*",
        ),
        (
            "Rect().onDrag { emit(\"d\", d‸x, dy, vx, vy, began, ended, modifiers) }".to_owned(),
            "let dx: double *state · This Document*",
        ),
        (
            "Rect().onDrag { emit(\"d\", dx, dy, v‸x, vy, began, ended, modifiers) }".to_owned(),
            "let vx: double *state · This Document*",
        ),
        (
            "Rect().onDrag { emit(\"d\", dx, dy, vx, vy, beg‸an, ended, modifiers) }".to_owned(),
            "let began: bool *state · This Document*",
        ),
        (
            "Rect().onDrag { emit(\"d\", dx, dy, vx, vy, began, ended, modi‸fiers) }".to_owned(),
            "let modifiers: [string] *state · This Document*",
        ),
        (
            "Rect().onScroll { emit(\"s\", inve‸rted, momentumPhase) }".to_owned(),
            "let inverted: bool *state · This Document*",
        ),
        (
            "Rect().onScroll { emit(\"s\", inverted, momentum‸Phase) }".to_owned(),
            "let momentumPhase: string *state · This Document*",
        ),
        (
            "Rect().onHover { emit(\"h\", hover‸ing, x, y) }".to_owned(),
            "let hovering: bool *state · This Document*",
        ),
        (
            "Rect().onHover { emit(\"h\", hovering, ‸x, y) }".to_owned(),
            "let x: double *state · This Document*",
        ),
        (
            "state x: int = 1\nRect().onHover { emit(\"h\", hovering, ‸x) }".to_owned(),
            "state x: int *state · This Document*",
        ),
        (
            "Rect().onTap { emit(\"t\", ‸x, modifiers) }".to_owned(),
            "let x: double *state · This Document*",
        ),
        (
            "Rect().onTap { emit(\"t\", x, modi‸fiers) }".to_owned(),
            "let modifiers: [string] *state · This Document*",
        ),
        (
            "state x: int = 1\nRect().onTap { emit(\"t\", ‸x) }".to_owned(),
            "state x: int *state · This Document*",
        ),
        (
            "Rect().onMenu { emit(\"m\", seg‸ment) }".to_owned(),
            "let segment: int *state · This Document*",
        ),
        (
            "TextField(\"q\", text: $query).onFocus { emit(\"f\", focu‸sed, responder, animated) }".to_owned(),
            "let focused: bool *state · This Document*",
        ),
        (
            "TextField(\"q\", text: $query).onFocus { emit(\"f\", focused, resp‸onder, animated) }".to_owned(),
            "let responder: bool *state · This Document*",
        ),
        (
            "Rect().onPress { emit(\"p\", pres‸sed, x, y) }".to_owned(),
            "let pressed: bool *state · This Document*",
        ),
        (
            "Rect().onMagnify { emit(\"m\", magnifi‸cation, ended, cancelled) }".to_owned(),
            "let magnification: double *state · This Document*",
        ),
        (
            "Rect().onRotate { emit(\"r\", degr‸ees, ended, cancelled) }".to_owned(),
            "let degrees: double *state · This Document*",
        ),
        (
            "List { for r in [1] { Text(str(r)) }.onMove { emit(\"m\", fr‸om, to) } }".to_owned(),
            "let from: int *state · This Document*",
        ),
        (
            "Rect().onScrub { emit(\"s\", phase, val‸ue) }".to_owned(),
            "let value: double *state · This Document*",
        ),
        (
            "Rect().onPage { emit(\"p\", posi‸tion, animated) }".to_owned(),
            "let position: double *state · This Document*",
        ),
        (
            "Rect().onZoom { emit(\"z\", x, ind‸ex) }".to_owned(),
            "let index: int *state · This Document*",
        ),
        (
            "Rect().reveal(trailing: [[\"id\": \"a\"]]) { emit(\"r\", act‸ion) }".to_owned(),
            "let action: string *state · This Document*",
        ),
        (
            "Rect().onSwipe { emit(\"s\", dire‸ction) }".to_owned(),
            "let direction: string *state · This Document*",
        ),
        (
            "Rect().onLink { emit(\"l\", u‸rl) }".to_owned(),
            "let url: string *state · This Document*",
        ),
        (
            "Rect().onDrop { emit(\"d\", kinds, fi‸les, text, pasteboard) }".to_owned(),
            "let files: [string] *state · This Document*",
        ),
        (
            "Rect().onDrop { emit(\"d\", kinds, files, text, paste‸board) }".to_owned(),
            "let pasteboard: string *state · This Document*",
        ),
        (
            "Rect().onDropHover { emit(\"h\", hover‸ing, kinds, files, text) }".to_owned(),
            "let hovering: bool *state · This Document*",
        ),
    ] {
        assert_eq!(client.hover(&source), expected, "{source}");
    }

    assert!(client.inserted(&format!("{header}Text(\"x\").onChange(of: picked) {{ newV‸ }}")).contains("newValue"));
    assert!(client.inserted(&format!("{header}Text(\"x\").onChange(of: picked) {{ oldV‸ }}")).contains("oldValue"));
    assert!(client.inserted("Rect().onDrag { beg‸ }").contains("began"));
    assert!(client.inserted("Rect().onDrop { paste‸ }").contains("pasteboard"));
}

#[test]
fn hover_resolves_theme_color_and_font_tokens_without_hijacking_modifiers() {
    let mut host = Host::default();
    host.hints.colors = ["accent", "background", "border", "cancel"]
        .map(String::from)
        .to_vec();
    host.hints.fonts = ["headline", "body", "caption"]
        .map(String::from)
        .to_vec();
    let mut client = Client::new(host);

    for (source, expected) in [
        (
            "Text(\"a\").color(.ac‸cent)",
            ".accent *token · Theme Colours*",
        ),
        (
            "Rect().fill(.backg‸round)",
            ".background *token · Theme Colours*",
        ),
        (
            "Rect().border(.bor‸der)",
            ".border *token · Theme Colours*",
        ),
        (
            "Rect().background(.backg‸round)",
            ".background *token · Theme Colours*",
        ),
        (
            "Text(\"a\").color(.can‸cel)",
            ".cancel *token · Theme Colours*",
        ),
        (
            "Text(\"a\").color(true ? .ac‸cent : .background)",
            ".accent *token · Theme Colours*",
        ),
        (
            "Text(\"a\").color(true ? .accent : .backg‸round)",
            ".background *token · Theme Colours*",
        ),
        (
            "Text(\"a\").color(light: .ac‸cent, dark: .background)",
            ".accent *token · Theme Colours*",
        ),
        (
            "Text(\"a\").color(light: .accent, dark: .backg‸round)",
            ".background *token · Theme Colours*",
        ),
        (
            "let tint = color(.ac‸cent, opacity: 0.5)\nText(\"a\")",
            ".accent *token · Theme Colours*",
        ),
        (
            "Physics { Rect().joint(color: .ac‸cent) }",
            ".accent *token · Theme Colours*",
        ),
        (
            "Text(\"a\").font(.head‸line)",
            ".headline *token · Font Styles*",
        ),
        (
            "Text(\"a\").font(style: .head‸line)",
            ".headline *token · Font Styles*",
        ),
        (
            "Text(\"a\").font(.bo‸dy)",
            ".body *token · Font Styles*",
        ),
        ("Text(\"a\").color(.unkn‸own)", ""),
        ("Text(\"a\").font(.unkn‸own)", ""),
        ("Text(\"a\").font(size: 14, weight: .head‸line)", ""),
        (
            "state row = [\"accent\": \"#fff\"]\nText(\"a\").color(row.ac‸cent)",
            "",
        ),
    ] {
        assert_eq!(client.hover(source), expected, "{source}");
    }

    let color_hover = client.at_mark("hover", "Text(\"a\").color(.ac‸cent)");
    let color_doc = color_hover
        .field("contents")
        .string("value")
        .unwrap_or_default();
    assert!(color_doc.contains("Theme colour token .accent."));
    assert!(color_doc.contains(".color(.accent)"));

    let font_hover = client.at_mark("hover", "Text(\"a\").font(.head‸line)");
    let font_doc = font_hover
        .field("contents")
        .string("value")
        .unwrap_or_default();
    assert!(font_doc.contains("Theme font style .headline."));
    assert!(font_doc.contains(".font(.headline)"));

    for (source, prefix) in [
        ("Rect().backg‸round(.accent)", ".background("),
        ("Rect().bor‸der(.border)", ".border("),
        ("Rect().background(Rect().bor‸der(.border))", ".border("),
        (
            "Rect().background(VStack { Text(\"a\") }.bor‸der(.border))",
            ".border(",
        ),
        ("Physics { Rect().bo‸dy(.dynamic) }", ".body("),
    ] {
        let got = client.hover(source);
        assert!(
            got.starts_with(prefix) && got.contains("*modifier ·"),
            "{source}: got {got:?}"
        );
    }
}

#[test]
fn a_nested_field_an_item_and_a_result_offer_functions_of_values() {
    let mut client = Client::new(Host::default());
    for receiver in ["item.author.name", "items[0]", "items[0].name", "item?.author.name", "title(item)"] {
        let page = format!(
            "state items = []\nstate item = nil\nfunc title(item) = item.name\nText({receiver}.‸).font(size: 14)"
        );
        let labels = client.labels(&page);
        assert!(labels.iter().any(|label| label == "upper"), "{receiver}: {labels:?}");
        assert!(!labels.iter().any(|label| label == "padding"), "{receiver}");
    }
    for view in ["Text(item.author.name)", "VStack { Text(title(item)) }", "Text(\"a\").bold()"] {
        let labels = client.labels(&format!("state item = nil\nfunc title(item) = item.name\n{view}.‸"));
        assert!(labels.iter().any(|label| label == "padding"), "{view}");
        assert!(!labels.iter().any(|label| label == "upper"), "{view}");
    }
}

#[test]
fn hover_resolves_parameter_labels_after_comments_and_interpolations() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "import text\nText(str(text.measure(\"🌙\", lineLim‸it: 1)))",
            "lineLimit?: int *field · text.measure*",
        ),
        (
            "Text(\"a\").frame(width: 1 /* ( */, hei‸ght: 2)",
            "height?: number *field · .frame*",
        ),
        (
            "component Row(title: string, note = \"a\") { Text(title) }\nRow(\"hi \\(str(\"x\"))\", no‸te: \"b\")",
            "note = \"a\" *field · Row*",
        ),
        (
            "component Row(title: string, note = \"a\") { Text(title) }\nRow(\"hi\" /* ( */, no‸te: \"b\")",
            "note = \"a\" *field · Row*",
        ),
    ] {
        assert_eq!(client.hover(source), expected, "{source}");
    }
}

#[test]
fn a_scene_offers_its_nodes_their_modifiers_and_its_library() {
    let mut client = Client::new(Host::default());
    let scene = |inside: &str| format!("Scene3D(camera: .perspective()) {{\n    {inside}");
    for (source, offered) in [
        (scene("Mo‸"), "Model"),
        (scene("Ter‸"), "Terrain"),
        (
            scene("Model(\"hero.usdz\").‸"),
            "play stop speed time attach events mix",
        ),
        (scene("Terrain(style: .‸"), "smooth blocks"),
        (scene("Terrain(height: .‸"), "noise grid flat"),
        (
            "import g3d\non go() { g3d.‸".to_owned(),
            "play stop setSpeed setTime jointPosition clips joints",
        ),
    ] {
        let labels = client.labels(&source);
        for name in offered.split(' ') {
            assert!(
                labels.iter().any(|label| label == name),
                "{source}: no {name} in {labels:?}"
            );
        }
    }
}

#[test]
fn argument_help_knows_cameras_and_materials() {
    let mut client = Client::new(Host::default());
    let perspective = ".perspective(fov: number = 50, position: [number] = [0, 6, 10], target: [number] = [0, 0, 0])";
    let follow = ".follow(id: string, offset: [number] = [0, 7, 7], target: [number] = [0, 0, 0], smoothing: number = 0.15, fov: number = 45, size?: number, deadZone?: [number], lookAhead?: [number] | number, lookAheadSmoothing: number = 0.3, bounds?: [[number]], shake: number = 0.25, shakeDecay: number = 1.6)";
    for (source, expected) in [
        ("Scene3D(camera: .perspective(‸", format!("{perspective} #0")),
        (
            "Scene3D(background: \"#000\", camera: .perspective(fov: 40, target: ‸)) { }",
            format!("{perspective} #2"),
        ),
        ("Scene3D(camera: .follow(\"hero\", ‸)) { }", format!("{follow} #1")),
        ("Scene3D(camera: .follow(\"hero\", fov: ‸)) { }", format!("{follow} #4")),
        (
            "Physics(camera: .follow(\"hero\", zoom: ‸)) { }",
            ".follow(id: string, smoothing?: number, deadZone?: [number], lookAhead?: [number] | number, lookAheadSmoothing: number = 0.3, bounds?: [number], zoom: number = 1, shake?: number, shakeDecay: number = 1.6) #6".into(),
        ),
        (
            "Physics(camera: .fixed(‸)) { }",
            ".fixed(at: [number], bounds?: [number], zoom: number = 1, shake?: number, shakeDecay: number = 1.6) #0".into(),
        ),
        ("Mesh(.box).material(.unlit(‸))", ".unlit(color: string) #0".into()),
        (
            "Mesh(.box).material(.pbr(\"#fff\", metalness: ‸))",
            ".pbr(color: string, roughness: number = 0.5, metalness: number = 0) #2".into(),
        ),
        (
            "Mesh(.box).material(.shader(\"gem\", ‸))",
            ".shader(name: string, args?: [any], textures?: [any]) #1".into(),
        ),
    ] {
        assert_eq!(client.help(source), expected, "{source}");
    }
    for name in [
        "lambert", "unlit", "pbr", "gloss", "shader", "glyphs", "water",
    ] {
        let source = format!("Mesh(.box).material(.{name}(‸))");
        assert!(
            client.help(&source).starts_with(&format!(".{name}(")),
            "{name}"
        );
    }
    let view = client.help("Text(\"a\").shader(‸)");
    assert!(!view.contains("textures?: [any]"), "{view}");
}

#[test]
fn hover_follows_argument_labels_across_whitespace_and_comments() {
    let mut client = Client::new(Host::default());
    for call in [
        "Row(tit‸le\t: \"A\")",
        "Row(/* caption */ tit‸le: \"A\")",
        "Row(tit‸le /* caption */ : \"A\")",
    ] {
        let source = format!("component Row(title: string) {{ Text(title) }}\n{call}");
        assert_eq!(
            client.hover(&source),
            "title: string *field · Row*",
            "{call}"
        );
    }
}

#[test]
fn test_files_complete_commands_and_expressions() {
    let mut client = Client::new(Host::default());
    let commands = client.labels("test \"a\" {\n    ‸\n}");
    assert_eq!(commands, loom_compiler::fixture::COMMANDS);
    for (source, expected) in [
        ("‸", "test \"name\" {}"),
        ("frame.‸", ""),
        ("test \"a\" {\n    tap(\"b\")\n    sc‸\n}", "scroll()"),
        ("test \"a\" {\n    expect(ele‸)\n}", "element()"),
        ("test \"a\" {\n    expect([sta‸])\n}", "state() startsWith() padStart()"),
        ("test \"a\" {\n    expect(element(\"b\").scr‸)\n}", "scrollOffset"),
        ("test \"a\" {\n    expect(element(\"b\").frame.‸)\n}", "x y width height"),
        ("test \"a\" {\n    expect(state(\"b\").‸)\n}", ""),
        ("test \"a\" {\n    expect(random‸)\n}", ""),
        ("test \"a\" {\n    // ta‸\n}", ""),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}");
    }
}

#[test]
fn test_command_completion_counts_steps_instead_of_comments() {
    let mut client = Client::new(Host::default());
    for comment in ["// night mode", "/* settings */", "/* old steps\n}\n*/"] {
        let source = format!("test \"a\" {{\n    {comment}\n    sc‸\n}}");
        assert_eq!(client.inserted(&source), "scenario() scroll()", "{source}");
    }
    let later = "test \"a\" {\n    tap(\"b\") // {\n    sc‸\n}";
    assert_eq!(client.inserted(later), "scroll()");
    let editing = "test \"a\" {\n    /* old\n    }\n    */\n    sc‸\n    tap(\"";
    assert_eq!(client.inserted(editing), "scenario() scroll()");
}

#[test]
fn test_command_help_ignores_punctuation_in_comments() {
    let mut client = Client::new(Host::default());
    let at =
        |text: &str| format!("test \"a\" {{\n    /* old steps\n    }}\n    */\n    {text}\n}}");
    assert_eq!(client.help(&at("tap(‸)")), "tap(\"id\", x: 30, y: 10) #0");
    assert_eq!(
        client.hover(&at("sw‸ipe /* option */ (\"b\", \"c\")")),
        "swipe(\"row-id\", \"option-id\") *action · Test Command*"
    );
    assert_eq!(
        client.hover(&at("handle(\"b\", /* inputs */ ar‸gs /* values */ : [])")),
        "handle(\"name\", args: […]) *action · Test Command*"
    );
    assert_eq!(
        client.help(&at("scroll(/* 1, 2 */ to: 1, id: ‸)")),
        "scroll(to: 180, id: \"list\") #1"
    );
    assert_eq!(
        client.help(&at("scroll(/* to: */ 1, id: ‸)")),
        "scroll(180, id: \"list\") #1"
    );
    assert_eq!(
        client.help(&at("scroll(‸to: 1)")),
        "scroll(180, id: \"list\") #0"
    );
}

#[test]
fn test_files_explain_commands_and_expressions() {
    let mut client = Client::new(Host::default());
    let at = |text: &str| format!("test \"a\" {{\n    {text}\n}}");
    for (source, expected) in [
        ("tap(‸)", "tap(\"id\", x: 30, y: 10) #0"),
        ("tap(\"b\", y: ‸)", "tap(\"id\", x: 30, y: 10) #2"),
        ("scroll(‸)", "scroll(180, id: \"list\") #0"),
        ("scroll(to: 1, id: ‸)", "scroll(to: 180, id: \"list\") #1"),
        ("set(a: 1, b: ‸)", "set(slot: value, …) #0"),
        ("fixture(‸)", "fixture(\"name\") #0"),
        ("expect(‸)", "expect(expr) #0"),
        ("expect(element(‸))", "element(\"id\") #0"),
        ("expect(tap(‸))", ""),
        ("expect(badge(‸))", ""),
        ("expect(Text(‸))", ""),
        ("expect(count(‸))", "count(collection: list|record|string, predicate?: x => bool) -> int #0"),
    ] {
        assert_eq!(client.help(&at(source)), expected, "{source}");
    }
    for (source, expected) in [
        ("sw‸ipe(\"b\", \"c\")", "swipe(\"row-id\", \"option-id\") *action · Test Command*"),
        ("handle(\"b\", ar‸gs: [])", "handle(\"name\", args: […]) *action · Test Command*"),
        ("expect(element(\"b\").ex‸ists)", "element(\"id\").exists *field · Test Expression*"),
        ("expect(a ? ta‸p : b)", ""),
    ] {
        assert_eq!(client.hover(&at(source)), expected, "{source}");
    }
    assert_eq!(client.help("Text(\"a\").tap(‸)"), "");
}

#[test]
fn the_runner_accepts_every_explained_command() {
    let mut client = Client::new(Host::default());
    for name in loom_compiler::fixture::COMMANDS {
        let source = format!("test \"a\" {{ ‸{name}(1) }}");
        let answer = client.at_mark("hover", &source);
        let text = answer.field("contents").string("value").unwrap();
        let forms = text.strip_prefix("```loom\n").unwrap().split("\n```").next().unwrap();
        for form in forms.lines() {
            let step = form.replace(", …", "").replace("[…]", "[]");
            let test = format!("test \"a\" {{ {step} }}");
            let blocks = loom_compiler::fixture::parse(&test, "test").unwrap();
            let arguments = &blocks[0].steps[0].arguments;
            let keys: Vec<_> = arguments.iter().filter_map(|(key, _)| key.as_deref()).collect();
            let count = arguments.len() - keys.len();
            if *name == "scenario" {
                assert_eq!((count, keys.len()), (1, 0));
            } else {
                assert_eq!(validate(name, count, &keys, false), Ok(()), "{form}");
            }
        }
    }
}

#[test]
fn names_below_an_open_bracket_stay_known() {
    let mut client = Client::new(Host::default());
    for open in [
        "component Card(title) {\n    VStack {\n        Text(title)\n}",
        "component Card(title {\n    Text(title)\n}",
        "type Point {\n    x: number",
        "enum Side {\n    left",
        "state list = [1, 2",
        "func area(width, height) = [width, hei",
    ] {
        for (below, expected) in [
            ("component Row(kind) { Text(kind) }\n\nRo‸w(1)", "Row(kind)"),
            ("func twice(n) = n * 2\n\nText(str(twi‸ce(1)))", "twice(n)"),
            ("state total = 1\n\nText(str(tot‸al))", "total"),
        ] {
            let source = format!("{open}\n\n{below}");
            let found = client.hover(&source);
            assert!(found.contains(expected), "{source}: {found}");
            assert!(found.contains("This Document"), "{source}: {found}");
        }
    }
}
