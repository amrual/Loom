#![forbid(unsafe_code)]

use loom_compiler::{Record, Value, json, service};

const LABEL: &str = r#"component Label(text) { Text(text) }"#;

fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Record(Record::from_pairs(fields.into_iter().map(|(key, value)| (key.into(), value))))
}

fn encode(value: &Value) -> Vec<u8> {
    json::encode(value).unwrap().into_bytes()
}

fn diagnostic(source: &str, module: Option<&str>) -> Record {
    let input = encode(&record([
        ("operation", "compile".into()),
        ("trust", "app".into()),
        ("source", source.into()),
        ("modules", module.is_some().into()),
        ("lints", false.into()),
        ("checks", false.into()),
        ("prune", false.into()),
        ("resources", false.into()),
    ]));
    let bytes = service::request(&input, &|kind, question| {
        assert_eq!(kind, 1);
        let request = json::read(&question, 8, 2, true).unwrap();
        let path = request.as_record().unwrap().get("path").unwrap().as_str().unwrap();
        let text = module.expect("unexpected module request");
        Some(encode(&record([("id", path.into()), ("text", text.into())])))
    }).unwrap();
    let newline = bytes.iter().position(|&byte| byte == b'\n').unwrap();
    assert!(bytes[newline + 1..].is_empty(), "{source}");
    let header = json::read(&bytes[..newline], 1 << 20, 16, true).unwrap();
    header.as_record().unwrap().get("failure").unwrap().as_record().unwrap().clone()
}

fn description(diagnostic: &Record) -> String {
    format!(
        "{}:{}: {}",
        diagnostic.get("line").unwrap().as_int().unwrap(),
        diagnostic.get("column").unwrap().as_int().unwrap(),
        diagnostic.get("message").unwrap().as_str().unwrap(),
    )
}

#[test]
fn a_state_declared_twice_is_reported_at_the_second_with_imports_too() {
    for header in [r#"import "./shared.loom""#, "import time"] {
        let source = format!("{header}\nstate query = \"\"\nstate query = \"a\"\nText(query)");
        let error = diagnostic(&source, Some(LABEL));
        assert_eq!(description(&error), "3:7: duplicate state query", "{header}");
    }
}

#[test]
fn a_duplicate_in_a_module_is_reported_in_its_file() {
    let module = format!("{LABEL}\nlet inset = 4\nlet inset = 8");
    let error = diagnostic("import \"./shared.loom\"\nLabel(\"a\")", Some(&module));
    assert_eq!(description(&error), "3:5: duplicate declaration inset");
    assert_eq!(error.get("file").unwrap().as_str(), Some("./shared.loom"));
}

#[test]
fn validation_order_and_call_sites_for_conflicting_properties() {
    let cases = [
        (r#"TextField("field").secretText("x").onTap { emit("tap", x) }"#, "the .onTap of a textField gets no pointer position"),
        (r#"Rect().secretText("x").secretField("y")"#, ".secretField belongs on a TextField or a CodeField"),
        (r#"TextField("field", text: $t).secretField("x")"#, ".secretField keeps the text out of state"),
        (r#"Text("").secretText("x").markdown().selectable()"#, ".secretText draws the host's plain text: leave out .selectable"),
        (r#"Rect().scrollerInsets(top: 8).contentInsets(top: 4)"#, ".contentInsets belongs on a vertical ScrollView"),
        (r#"Label().scrollerInsets(top: 3).secretText("s")"#, ".secretText draws the host's plain text: leave out .markdown"),
        (r#"Label().scrollerInsets(top: 1)"#, ".scrollerInsets belongs on a vertical ScrollView"),
    ];
    for (view, message) in cases {
        let source = format!("state t = \"\"\ncomponent Label() {{ Text(\"test\").markdown() }}\nVStack {{\n    {view}\n}}");
        let error = diagnostic(&source, None);
        assert_eq!(error.get("line").unwrap().as_int(), Some(4), "{view}");
        assert_eq!(error.get("column").unwrap().as_int(), Some(5), "{view}");
        assert!(error.get("message").unwrap().as_str().unwrap().starts_with(message), "{view}: {}", description(&error));
    }
}

fn assert_diagnostic_contains(source: &str, expected: &str) {
    let actual = description(&diagnostic(source, None));
    assert!(actual.contains(expected), "{source}: {actual}");
}

fn assert_diagnostic_description(source: &str, expected: &str) {
    assert_eq!(description(&diagnostic(source, None)), expected, "{source}");
}

#[test]
fn a_mistake_in_a_branch_that_is_never_shown_is_reported() {
    assert_diagnostic_contains(r#"component Row(title, icon = null) {
  if icon != null { Text(missing) } else { Text(title) }
}
Row("a")"#, "missing");
}

#[test]
fn a_mistake_in_an_argument_that_only_a_hidden_branch_reads_is_reported() {
    assert_diagnostic_contains(r#"component Row(title, icon = null) {
  if icon != null { HStack { Image(icon) Text(title) } } else { Text(title).padding(4) }
}
VStack {
  Row("a")
  Row("b", icon: "c")
  Row("d")
  Row(missing, icon: "c")
}"#, "missing");
    assert_diagnostic_contains(r#"component Badge(count, shown = true) {
  if shown { Text("on") } else { Text(count) }
}
component Line(value) { Badge(value) }
VStack {
  Badge(1)
  Line(2)
  Line([3, missing])
}"#, "missing");
}

#[test]
fn a_mistake_in_views_for_a_slot_of_a_hidden_branch_is_reported() {
    assert_diagnostic_contains(r#"component Card(open = false) {
  if open { VStack { content } } else { Text("closed") }
}
VStack {
  Card { Text("a") }
  Card { Text(missing) }
}"#, "missing");
}

#[test]
fn an_argument_that_doubles_at_every_level_stops_at_the_limit() {
    let levels = (1..=28).map(|n| format!("component Level{n}(v) {{ Level{}(v + v) }}", n - 1)).collect::<Vec<_>>().join("\n");
    let source = format!("state n = 1\ncomponent Level0(v, shown = true) {{ if shown {{ Text(\"on\") }} else {{ Text(v) }} }}\n{levels}\nVStack {{ Level0(1) Level28(n) }}");
    assert_diagnostic_contains(&source, "expression too long");
}

#[test]
fn a_missing_quote_is_reported_in_its_line() {
    assert_diagnostic_description(r##"state name = "Ann"
VStack {
    Text("Hello)
    Text("World").color("#ff0000")
    Text("\(name) is here").id("name")
}"##, "3:10: unterminated string");
    assert_diagnostic_description(r#"VStack {
    Text(Hello")
    Text("World").id("world")
}"#, "2:15: unterminated string");
    assert_diagnostic_description(r#"state people = [
    ["name": "Ann, "city": "Oslo"],
    ["name": "Bo", "city": "Rome"]
]
Text("\(count(people)) people")"#, "2:21: expected ',' or ']'");
    assert_diagnostic_description(r#"VStack {
    Text("One").id("one)
    Text("Two · \("a" + "b")").id("two")
    Text("Three").id("three")
}"#, "2:20: unterminated string");
}

#[test]
fn a_string_at_the_end_is_reported_where_it_starts() {
    assert_diagnostic_description("Text(\"One\")\nText(\"Two)\n", "2:6: unterminated string");
    assert_diagnostic_description("Text(\"One\")\nText(\"Two", "2:6: unterminated string");
}

#[test]
fn a_missing_quote_in_a_module_is_reported_in_its_line() {
    let source = "import \"./rows.loom\"\nRow()";
    let module = "component Row() {\n    Text(\"One)\n}\ncomponent Title() { Text(\"Two\") }";
    let error = diagnostic(source, Some(module));
    assert_eq!(description(&error), "2:10: unterminated string");
    assert_eq!(error.get("file").unwrap().as_str(), Some("./rows.loom"));
}

#[test]
fn a_missing_comment_end_is_reported_at_the_comment() {
    assert_diagnostic_description(r#"VStack {
    Text("One") /* the title
    Text("Two")
}
Text("Three")"#, "2:17: unterminated comment");
    assert_diagnostic_description("/* The title\nText(\"One\")", "1:1: unterminated comment");
    assert_diagnostic_description("VStack { Text(\"a\" }\n/* later", "1:19: expected ',' or ')'");
}

#[test]
fn shader_pass_rejects_instance_and_material_shaders() {
    for kind in ["INSTANCE", "MATERIAL"] {
        let source = format!(r#"shader wash """
LOOM_COLOR_EFFECT(wash) {{ return color; }}
"""
shader other """
LOOM_{kind}(other) {{ return half4(1); }}
"""
Text("hi").colorEffect("wash", passes: [["shader": "other"]])"#);
        assert_diagnostic_contains(&source, &format!("other is a LOOM_{kind} shader"));
    }
}

#[test]
fn shader_pass_rejects_place_shader() {
    let source = r#"shader wash """
LOOM_COLOR_EFFECT(wash) { return color; }
"""
shader other """
LOOM_PLACE(other) { return float4x4(1); }
"""
Text("hi").colorEffect("wash", passes: [["shader": "other"]])"#;
    assert_diagnostic_contains(
        source,
        "other is a LOOM_PLACE shader; a shader pass takes a colour, distortion, layer or fill shader",
    );
}

#[test]
fn shader_material_checks_argument_count_and_types() {
    for (args, expected) in [
        (r##"["#ff0000", 1]"##, "reads 1 argument but gets 2"),
        ("[0.5]", "is a colour"),
    ] {
        let source = format!(r#"shader gem """
LOOM_MATERIAL(gem) {{ return loom_color(u.args[0]); }}
"""
Scene3D {{ Mesh(.box).material(.shader("gem", args: {args})) }}"#);
        assert_diagnostic_contains(&source, expected);
    }
}

#[test]
fn shader_declaration_still_requires_its_exact_metal_spelling_after_a_call() {
    let source = r#"shader K """
LOOM_COLOR_EFFECT(K) { return color; }
"""
Text("Label").colorEffect("K")"#;
    let error = diagnostic(source, None);
    assert_eq!(error.get("line").unwrap().as_int(), Some(2));
    let actual = description(&error);
    assert!(actual.contains("must define LOOM_COLOR_EFFECT"), "{actual}");
}
