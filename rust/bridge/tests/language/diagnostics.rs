use crate::page::*;
use loom_compiler::{CompileError, Overlap, PropKey, PropValue, ThemeVocabulary, Value};
use loom_runtime::{
    environment::Environment,
    host::{Kind, PureHost},
    model::{self, Trust},
    session::Input,
    values::{Result, Values},
};

fn theme() -> ThemeVocabulary {
    let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    ThemeVocabulary {
        colors: names(&["accent", "background", "card", "secondary", "text", "clear"]),
        fonts: names(&["body", "title", "largeTitle"]),
    }
}

fn warnings(source: &str, theme: Option<&ThemeVocabulary>) -> Vec<CompileError> {
    let plain = compile(source).encoded().unwrap();
    let linted = themed(source, &[], theme).unwrap();
    assert_eq!(linted.document.encoded().unwrap(), plain, "warnings change nothing");
    linted.warnings
}

fn lines(found: &[CompileError]) -> Vec<u32> {
    found.iter().map(|warning| warning.line).collect()
}

fn accepted(source: &str) {
    if let Err(message) = compiled(source, &loom_compiler::libraries::Libraries::standard()) {
        panic!("{message}: {source}");
    }
}

fn refused(source: &str, expected: &str) {
    let message = refusal(source);
    assert!(message.contains(expected), "{source}: {message}");
}

#[test]
fn editor_diagnostics_select_the_missing_name_and_the_misplaced_await() {
    let libraries = loom_compiler::libraries::Libraries::standard();
    let settings = options(&libraries);
    for (source, token) in [
        ("VStack {\n  Text(missing)\n}", "missing"),
        ("import time\nText(await time.sleep(10))\n", "await"),
    ] {
        let error = loom_compiler::compile(source, &settings).err().expect("compiled");
        assert_eq!(error.line, 2);
        if token == "await" {
            assert!(error.message.contains("await is only allowed inside actions"), "{error}");
        }
        let ranges = loom_compiler::diagnostic_ranges(source, [(error.line, error.column)]);
        let start = source.find(token).unwrap();
        assert_eq!(ranges, [start..start + token.len()]);
    }
    assert!(loom_compiler::compile(r#"Text("ok")"#, &settings).is_ok());
}

#[test]
fn a_second_handler_or_function_of_one_name_is_refused_where_it_stands() {
    let pure = "func calculate(value) { value + 1 }";
    let action = "func calculate() { count = count + 1 }";
    for (first, second, message, column) in [
        (pure, pure, "duplicate func calculate", 23),
        (action, pure, "duplicate func calculate", 23),
        (pure, "async func calculate() { emit done() }", "duplicate func calculate", 24),
        ("on select() { count = count + 1 }", "exclusive on select() { count = count + 3 }", "duplicate handler select", 23),
    ] {
        let error = themed(&format!("state count = 0\n{first}\n{second}\nText(\"OK\")"), &[], None).err().unwrap();
        assert_eq!((error.message.as_str(), error.line, error.column), (message, 3, column));
    }
    let mut page = Page::new("state count = 0\nfunc calculate(value) { value + 3 }\non calculate(value) { count = calculate(value) }\nText(\"OK\")");
    page.handle("calculate", &[5.into()]);
    assert_eq!(page.value("count"), 8.into());
}

struct Identity;

impl PureHost for Identity {
    fn reply(&self, _: &str, _: Values<'_>, arguments: &[model::Value]) -> Result<Option<Input<'_>>> {
        Ok(match arguments {
            [model::Value::Int(n)] => Some(Input::Int(*n)),
            _ => None,
        })
    }
}

#[test]
fn functions_that_only_pass_on_a_call_stay_pure_and_actions_stay_actions() {
    let libraries = declared(&[
        r#"{"name":"probe","summary":"","functions":[{"name":"identity","parameters":["value"],"kind":"pure","access":"public","summary":""}]}"#,
    ]);
    let source = r#"import probe
state n = 1
func begin(value) { second(value) }
func second(value) { leaf(value) }
func sibling(value) { leaf(value) }
func leaf(value) = value * 2
func host(value) { probe.identity(value) }
func viaHost(value) { host(value) }
func update(value) { n = value }
func viaAction(value) { update(value) }
on select(value) { viaAction(value) }
Text("\(begin(n)) \(sibling(n)) \(viaHost(n))")"#;
    let document = compiled(source, &libraries).unwrap().document;
    let identity = binding("probe.identity", Kind::Pure, Trust::Untrusted, [1, 1]);
    let mut page = Page::open(&document, Trust::App, &[], &[identity], Environment::default().with_pure_host(&Identity));
    assert_eq!(page.texts(), ["2 2 1"]);
    page.handle("select", &[4.into()]);
    assert_eq!(page.texts(), ["8 8 4"]);
}

#[test]
fn a_first_value_is_worked_out_when_compiled_or_else_when_the_page_opens() {
    let document = compile(
        "state rows = map(range(1000), i => [\"id\": i, \"name\": \"N\" + str(i)])\nstate missing = first([])\nstate plain = 3\nText(\"\\(count(rows))\")",
    );
    assert_eq!(document.state[0].initial.as_list().unwrap().len(), 1000);
    assert_eq!([1, 2].map(|at| document.state[at].initial.clone()), [Value::Null, 3.into()]);
    let page = Page::trusted("VStack {\n    let total = count(map(range(20000), i => [\"id\": i]))\n    Text(\"\\(total)\").id(\"total\")\n}");
    assert_eq!(page.texts(), ["20000"]);
}

#[test]
fn an_unknown_event_is_refused_with_the_way_to_write_it() {
    let scroll = "state y = 0\nScrollView { Text(\"a\") }.onScrollGeometryChange { y = 1 }";
    let error = themed(scroll, &[], None).err().unwrap();
    assert_eq!(error.line, 2);
    let begins = "unknown action modifier .onScrollGeometryChange: bind the offset with ScrollView(offset: $y)";
    assert!(error.message.starts_with(begins) && error.message.ends_with("(`loomc docs onScrollGeometryChange`)"), "{}", error.message);
    for (view, begins) in [
        ("Text(\"x\").task { y = 5 }", "unknown action modifier .task: a document has no appear"),
        ("Text(\"x\").onTapp { y = 5 }", "unknown action modifier .onTapp (did you mean .onTap?)"),
        ("Text(\"x\").banana { y = 5 }", "unknown action modifier .banana; a block goes on .onTap"),
        ("Button(\"x\", onScrollGeometryChange: { y = 2 })", "unknown action argument onScrollGeometryChange: bind the offset"),
    ] {
        let message = refusal(&format!("state y = 0\n{view}"));
        assert!(message.starts_with(begins), "{message}");
    }
    accepted("state y = 0\nVStack { Button(\"x\", action: { y = 2 }); Text(\"t\").onTap { y = 1 }.onMenu { y = 2 }.onLongPress { y = 3 } }");
}

#[test]
fn unknown_colours_and_fonts_are_strict_warnings_with_a_suggestion() {
    let source = r#"state on = false
VStack {
    Text("a").color(.nonexistentToken).background(on ? .card : .bacground)
    Text("b").font(.hugeTitle)
    Text("c", color: .secondry)
}"#;
    let found = warnings(source, Some(&theme()));
    assert_eq!(lines(&found), [3, 3, 4, 5]);
    assert!(found.iter().all(|warning| warning.strict));
    assert!(found[0].message.starts_with("unknown colour token .nonexistentToken; the theme's colour tokens: accent, background"));
    assert_eq!(found[1].message, "unknown colour token .bacground (did you mean .background?)");
    assert!(found[2].message.starts_with("unknown font style .hugeTitle (did you mean .largeTitle?)"));
    assert_eq!(found[3].message, "unknown colour token .secondry (did you mean .secondary?)");
    let known = r##"VStack {
    Text("a").color(.accent, opacity: 0.5).background("#fff|#000").tint(.accent.darker).font(.title)
    Rect().fill(.clear).border(.card, width: 1).background("#11223344").tint("text|none")
}"##;
    assert_eq!(warnings(known, Some(&theme())), []);
}

#[test]
fn a_warning_of_a_component_names_each_token_once_and_each_place() {
    let source = r#"component Label(token) {
    Text("status").color(token)
}
VStack {
    Label(token: .secondry)
    Label(token: .accent)
    Label(token: .bacground)
    Label(token: .secondry)
    Text("separate site").color(.secondry)
}"#;
    let found = warnings(source, Some(&theme()));
    assert_eq!(lines(&found), [2, 2, 9]);
    let second = "unknown colour token .secondry (did you mean .secondary?)";
    let messages: Vec<_> = found.iter().map(|warning| warning.message.as_str()).collect();
    assert_eq!(messages, [second, "unknown colour token .bacground (did you mean .background?)", second]);
    assert!(found.iter().all(|warning| warning.strict));
    let source = "import left from \"./left.loom\"\nimport right from \"./right.loom\"\nVStack { left.Badge(); left.Badge(); right.Badge() }";
    let badge = "export component Badge() { Text(\"Open\").font(.hugeTitle) }";
    let found = themed(source, &[("./left.loom", badge), ("./right.loom", badge)], Some(&theme())).unwrap().warnings;
    assert_eq!(found.iter().map(|warning| (warning.file.as_deref(), warning.line)).collect::<Vec<_>>(), [(Some("./left.loom"), 1), (Some("./right.loom"), 1)]);
    assert!(found.iter().all(|warning| warning.strict && warning.message.starts_with("unknown font style .hugeTitle")));
}

#[test]
fn a_malformed_colour_is_reported_without_a_theme() {
    let found = warnings("VStack {\n    Rect().fill(\"#12345\")\n    Text(\"x\").color(.anything).font(.anything)\n}", None);
    assert_eq!(lines(&found), [2]);
    assert!(found[0].strict && found[0].message.starts_with("malformed colour \"#12345\""));
}

#[test]
fn the_arguments_of_common_modifiers_keep_their_order_and_meaning() {
    let document = compile(
        r#"state label = "ready"
Text(label).frame(80).frame(width: 120, height: 40)
    .padding(h: 8, bottom: 2).margin(left: 4).offset(x: 1, y: -1)
    .font(size: 14, weight: .medium).lineLimit(1).fillWidth().pixelCenter()
    .accessibility(label: label, value: "one", role: .button, help: "tap", selected: true, unclippedFrame: true)
    .onTap(exclusive: true) { label = "done" }.id("button")"#,
    );
    use PropKey::*;
    let node = &document.nodes[document.root as usize];
    let keys: Vec<_> = node.props.iter().map(|prop| prop.key).collect();
    let expected = [
        Text,
        Width,
        Height,
        PaddingH,
        PaddingBottom,
        MarginLeading,
        OffsetX,
        OffsetY,
        FontSize,
        FontWeight,
        LineLimit,
        MaxWidth,
        PixelCenter,
        AccessibilityLabel,
        AccessibilityValue,
        AccessibilityRole,
        AccessibilityHelp,
        AccessibilitySelected,
        AccessibilityUnclippedFrame,
        OnTap,
        Id,
    ];
    assert_eq!(keys, expected);
    let constant = |value: loom_compiler::Value| Some(PropValue::Constant(value));
    assert_eq!(node.prop(Width).cloned(), constant(120.into()));
    assert_eq!(node.prop(MaxWidth).cloned(), constant("infinity".into()));
    assert_eq!(node.prop(AccessibilityHelp).cloned(), constant("tap".into()));
    assert_eq!(node.prop(AccessibilityLabel), node.prop(Text));
    let Some(PropValue::Action(action)) = node.prop(OnTap) else { panic!("no action") };
    assert_eq!(document.actions[*action as usize].overlap, Overlap::Exclusive);
    for source in ["Rect().frame(10, 20)", "Rect().accessibility(hint: true)", "Rect().padding(width: 1)"] {
        refusal(source);
    }
}

#[test]
fn a_labelled_argument_takes_its_parameter_before_the_others_are_counted() {
    let pair = "component Pair(left, right, suffix = left + right) {\n    Text(left + \"/\" + right + \"/\" + suffix)\n}\n";
    let used = "VStack {\n    Pair(\"R\", left: \"L\")\n    Pair(right: \"B\", \"A\", \"C\")\n    Pair(\"X\", suffix: \"!\", \"Y\")\n}";
    assert_eq!(texts(&format!("{pair}{used}")), ["L/R/LR", "A/B/C", "X/Y/!"]);
    for (call, message) in [
        ("Pair(left: 1, left: 2)", "duplicate argument left"),
        ("Pair(bad: 1, bad: 2)", "unknown parameter bad for Pair"),
        ("Pair(left: {})", "parameter left needs a value"),
        ("Pair({}, right: 2)", "missing argument left for Pair"),
        ("Pair(1, 2, 3, 4)", "too many arguments for Pair"),
    ] {
        assert_eq!(refusal(&format!("{pair}{call}")), message);
    }
}

#[test]
fn one_component_may_become_several_views_or_none() {
    let source = r#"component Pair(label) {
    Text(label).frame(width: 22, height: 16).padding(h: 2, v: 3)
    Text("suffix")
}
VStack {
    HStack { Pair("first") }
    HStack {
        Text("before")
        Pair("middle")
        Text("after")
    }
    HStack { if false { Pair("unused") } }
}"#;
    let page = Page::new(source);
    let rows: Vec<Vec<_>> = page
        .kinds(loom_compiler::NodeKind::Hstack)
        .into_iter()
        .map(|row| {
            let children = (0..page.session.instances().len()).filter(|&at| page.session.instances()[at].parent == Some(row as u32));
            children.map(|at| page.property(at, PropKey::Text).unwrap().text()).collect()
        })
        .collect();
    assert_eq!(rows, [vec!["first", "suffix"], vec!["before", "middle", "suffix", "after"], vec![]]);
    assert_eq!(page.property(page.kinds(loom_compiler::NodeKind::Text)[0], PropKey::Width), Some(22.into()));
    refusal("VStack { let unused = undeclared }");
}

#[test]
fn builtins_take_their_optional_arguments_and_a_document_may_use_their_names() {
    for call in [
        "join([1, 2])",
        "join([1, 2], \"-\")",
        "sort([2, 1])",
        "sort([[\"n\": 1]], \"n\")",
        "sum([1, 2])",
        "sum([[\"n\": 1]], \"n\")",
        "range(3)",
        "range(1, 3)",
        "random(1)",
        "random(1, 5)",
        "fixed(1.5)",
        "fixed(1.5, 2)",
        "formatNumber(1.5)",
        "formatDuration(5, \"full\")",
        "slice([1, 2], 1)",
        "slice([1, 2], 0, 1)",
        "substring(\"abc\", 1)",
        "padStart(\"7\", 2)",
        "padEnd(\"7\", 2, \"0\")",
        "hsl(1, 2, 3)",
        "hsla(1, 2, 3, 0.5)",
        "count([1, 2], x => x > 1)",
        "first([1, 2], x => x > 1)",
        "min(1, 2, 3)",
        "max([1, 2])",
    ] {
        accepted(&format!("state out = nil\non run {{ out = {call} }}\nText(\"\")"));
    }
    accepted("state x = 5\nfunc clamp(v) = min(10, max(0, v))\nText(str(clamp(x)))");
}

#[test]
fn an_unknown_escape_in_a_text_is_a_warning() {
    let source = r#"Text("a\rb")
Text("tab\t line\n")
Text("quote \" slash \\ dot \.")
Text("interpolated \(1 + 1)")
Text("nested \(replace("a", "\r", "b"))")"#;
    let found = warnings(source, None);
    assert_eq!(lines(&found), [1, 5]);
    let message = r#"\r is not a string escape: the backslash is dropped and the text keeps "r". For a regular expression write \\r; for a character by its code use fromCodepoints([114])"#;
    assert!(found.iter().all(|warning| warning.message == message && !warning.strict));
    assert_eq!(found[1].column, 30);
    let module = "let digits = \"\\d+\"\nfunc isPrice(text) = regexMatches(text, \"^\\(digits) \\u{20AC}$\")";
    let error = themed(module, &[], None).err().unwrap();
    assert_eq!(error.message, "no views");
    let found = error.into_module_warnings().unwrap();
    assert_eq!(found.iter().map(|warning| (warning.line, &warning.message[..2])).collect::<Vec<_>>(), [(1, "\\d"), (2, "\\u")]);
}

#[test]
fn an_unknown_escape_in_a_function_is_reported_once() {
    let source = r#"state status = ""
func save(text) {
    let order = "Order \(regexExtract(text, "\d+"))"
    status = order
}
func update(text) {
    if status != "Order \(regexExtract(text, "\w+"))" { save(text) }
}
func suffix(text) { trim("\(regexExtract(text, "\s.+"))") }
func unit(text) { return "\(regexExtract(text, "\D+"))" }
Button(suffix(unit(status))) { update("No. 42") }"#;
    let found = warnings(source, None);
    let found: Vec<_> = found.iter().map(|warning| (warning.line, &warning.message[..2])).collect();
    assert_eq!(found, [(3, "\\d"), (7, "\\w"), (9, "\\s"), (10, "\\D")]);
}

#[test]
fn a_transition_of_a_text_on_another_view_is_a_warning() {
    let source = r#"state on = false
VStack {
    Button(on ? "Following" : "Follow") { on.toggle() }.contentTransition("textMorph")
    Button { Text(on ? "On" : "Off").contentTransition("textMorph") }.onTap { on.toggle() }
    HStack { Text(on ? "a" : "b") }.contentTransition("pushUp")
    VStack { if on { Text("x") } }.contentTransition("fade")
}"#;
    let found = warnings(source, None);
    assert_eq!(lines(&found), [3, 5]);
    assert!(found[0].message.starts_with(".contentTransition(\"textMorph\") on Button(\"title\") does nothing"));
    assert!(found[1].message.starts_with(".contentTransition(\"pushUp\") animates the string of a Text; on HStack"));
    assert!(found.iter().all(|warning| !warning.strict));
}

#[test]
fn a_button_whose_title_has_the_colour_of_its_fill_is_a_warning() {
    let source = r#"state on = false
VStack {
    Button("Save") { on.toggle() }
    Button("Update") { on.toggle() }.font(size: 11).color(.accent).padding(10)
    Button("Plain") { on.toggle() }.color(.accent).background(.clear)
    Button("Tab") { on.toggle() }.color(on ? .accentText : .secondary).background(on ? .accent : "")
    Button("Same") { on.toggle() }.color(.red).background(.red)
    Button("Cleared") { on.toggle() }.background("").color(.accent)
    Button { Text("Label").color(.accent) }.onTap { on.toggle() }
}"#;
    let found = warnings(source, None);
    assert_eq!(lines(&found), [4, 7]);
    let filled = "Button(\"title\") draws its title in .accent on a .accent fill, so the title is invisible. A title-form Button is filled with .accent by default; a plain text button is .background(.clear).color(.accent).";
    assert_eq!(found[0].message, filled);
    assert_eq!(found[1].message, "Button(\"title\") draws its title in .red on a .red fill, so the title is invisible.");
    assert!(found.iter().all(|warning| !warning.strict));
    let aliases = r#"VStack {
    Button("Hidden title") {}.foreground(.accent)
    Button("Hidden fill") {}.fill(.accentText)
    Button("Visible title") {}.color(.accent).foreground(.accentText)
    Button("Visible fill") {}.foreground(.accent).background(.accent).fill(.clear)
    Button("Hidden again") {}.foreground(.accentText).color(.accent)
}"#;
    assert_eq!(lines(&warnings(aliases, None)), [2, 3, 6]);
    let tinted = r#"VStack {
    Button("Tinted") {}.color(.accent).background(.accent, opacity: 0.12)
    Button("Themed") {}.color(.white).background(light: .white, dark: .accent)
    Button("Hidden") {}.color(.accent)
}"#;
    assert_eq!(lines(&warnings(tinted, None)), [4]);
}

#[test]
fn warnings_come_in_the_same_order_with_a_source_map() {
    let source = r##"state on = true
component Badge(on) { if on { Text("A") } }
VStack {
    Button("Save") { on.toggle() }.color(.accent)
        .frame(width: 90).padding(4)
        .contentTransition("textMorph")
    Badge(on: on)
        .frame(width: 20).padding(4)
        .color("#12345")
}"##;
    let found = warnings(source, None);
    assert_eq!(lines(&found), [5, 4, 6, 8, 9, 7]);
    assert_eq!(found.iter().filter(|warning| warning.strict).map(|warning| warning.line).collect::<Vec<_>>(), [9]);
    let (with_map, map) = built(source, None, &[]).unwrap();
    assert!(!map.is_empty());
    let told = |warning: &CompileError| (warning.to_string(), warning.strict);
    assert_eq!(with_map.warnings.iter().map(told).collect::<Vec<_>>(), found.iter().map(told).collect::<Vec<_>>());
}

#[test]
fn letters_around_an_interpolation_stay_as_written() {
    for (view, first, second) in [
        (r#"Text("🌙 é \\(name)")"#, "🌙 é \\(name)", "🌙 é \\(name)"),
        (r#"Text("🌙 \(name)·\(name)")"#, "🌙 A·A", "🌙 B·B"),
        ("Text(\"x\u{2}y\")", "x\u{2}y", "x\u{2}y"),
        ("Text(\"x\u{1}name\u{2}y\")", "xAy", "xBy"),
        ("Text(\"\"\"x\u{1}name\u{2}y\"\"\")", "x name y", "x name y"),
    ] {
        let mut page = Page::new(&format!("state name = \"A\"\n{view}"));
        assert_eq!(page.texts(), [first], "{view}");
        page.set("name", "B");
        assert_eq!(page.texts(), [second], "{view}");
    }
    for (source, shown) in [
        (r#"Text("Control \(1 + (2 * 3))")"#, "Control 7"),
        (r#"Text("Status: \(str(")")) / \(str("("))")"#, "Status: ) / ("),
        (r#"Text("Status: \(str("say \"(ready\""))")"#, "Status: say \"(ready\""),
        (r#"Text("Count: \(1 /* ) */ + 2)")"#, "Count: 3"),
        (r#"Text("Outer \("inner \(str(")"))")")"#, "Outer inner )"),
        ("Text(\"Count: \\(1 // )\r\n + 2)\")", "Count: 3"),
    ] {
        assert_eq!(texts(source), [shown], "{source}");
    }
}

#[test]
fn the_stroke_of_a_path_takes_only_the_part_to_draw() {
    for source in [
        r#"Path("M0 0 L10 10").stroke(color(.secondary), width: 2, cap: "round")"#,
        r#"Path("M0 0 L10 10").stroke(.secondary)"#,
        r##"Path("M0 0 L10 10").stroke("#ff0000")"##,
        r#"Path("M0 0 L10 10").stroke(start: 0, width: 2)"#,
    ] {
        refused(source, ".border(color, width)");
    }
    accepted(r#"Path("M0 0 L10 10").border(.secondary, 2).stroke(start: 0, end: 0.5).lineCap("round")"#);
    accepted(r#"Path("M0 0 L10 10").border(.secondary, 2).stroke(0.5)"#);
}

#[test]
fn a_missing_value_fits_an_optional_type_and_a_variable_may_get_its_type_later() {
    for source in [
        "component Row(note = null) { Text(caption(note)) }\nVStack { Row() }",
        "component Row(note = null) {\n    let n: string? = note\n    Text(caption(n))\n}\nVStack { Row() }",
        "VStack {\n    let n = null\n    Text(caption(n))\n}",
    ] {
        assert_eq!(texts(&format!("func caption(note: string?) -> string = note ?? \"none\"\n{source}")), ["none"], "{source}");
    }
    for change in ["if found { name = \"Ada\" }", "for item in [\"Bo\", \"Ada\"] { name = item }"] {
        let mut page = Page::new(&format!(
            "state title: string = \"\"\nstate found = true\non go() {{\n    var name = nil\n    {change}\n    title = name\n}}\nText(title)"
        ));
        page.handle("go", &[]);
        assert_eq!(page.value("title"), "Ada".into(), "{change}");
    }
    let message = refusal("state title: string = \"\"\nButton(\"Go\") {\n    let name = nil\n    title = name\n}");
    assert_eq!(message, "expected string, got nil");
}

#[test]
fn a_long_chain_of_returns_is_refused() {
    let chain = |count: usize| {
        let returns: String = (0..count).map(|n| format!("  if x == {n} {{ return {n} }}\n")).collect();
        format!("func f(x) {{\n{returns}  return 0\n}}\nText(str(f(1)))")
    };
    let deep = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        assert_eq!(refusal(&chain(20_000)), "more than 1024 chained returns in one function");
        accepted(&chain(200));
    });
    deep.unwrap().join().unwrap();
}

#[test]
fn a_walking_grid_takes_lists_of_points_and_shapes() {
    let scene = |arguments: &str| format!("Scene3D {{ NavGrid({arguments}) }}");
    refused(&scene("size: [10, 10], blocked: [1, 2, 0.5]"), "list of shapes");
    for (arguments, message) in [
        ("size: 10", "NavGrid(size:)"),
        ("size: [10, 10], origin: 3", "NavGrid(origin:)"),
        ("size: [10, 10], blocked: 5", "NavGrid(blocked:)"),
        ("size: [10, 10], open: [\"x\": 1, \"z\": 2, \"r\": 1]", "NavGrid(open:)"),
    ] {
        refused(&scene(arguments), message);
    }
    accepted(&scene("size: [10, 10], blocked: [[1, 2, 0.5]]"));
    accepted(&scene("size: [10, 10], origin: nil, blocked: nil"));
    accepted(&format!("state walls = [[1, 2, 0.5]]\n{}", scene("size: [10, 10], blocked: walls")));
}

#[test]
fn invalid_views_assignments_and_handlers_are_refused() {
    for source in [
        "VStack { Foo() }",
        "VStack { Text(missing) }",
        r#"Button("x") { nope = 1 }"#,
        "VStack {",
        "on a { x = 1 }\nText(\"\")",
        "on a { }\non a { }\nText(\"\")",
    ] {
        assert!(!refusal(source).is_empty(), "{source}");
    }
}

#[test]
fn a_record_literal_with_two_hundred_fields_is_refused() {
    let fields = (0..200).map(|i| format!(r#""k{i}": {i}"#)).collect::<Vec<_>>().join(", ");
    refused(&format!("state r = [{fields}]\nText(\"x\")"), "record literal");
}
