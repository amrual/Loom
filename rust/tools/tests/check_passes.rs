#![forbid(unsafe_code)]
mod support;

use loom_tools::{Value, check::Environment, json, protocol::Fields};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

trait ListField {
    fn get_field(&self, key: &str) -> Option<&[Value]>;
}

impl ListField for Value {
    fn get_field(&self, key: &str) -> Option<&[Value]> {
        self.field(key).as_list()
    }
}

fn run(folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .current_dir(folder)
        .env_remove("LOOM_DEVELOPER_CLI")
        .args(args)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn check_lines(source: &str, expected_check: &str) -> Vec<i64> {
    let folder = support::Folder::new();
    let file = folder.join("screen.loom");
    fs::write(&file, source).unwrap();
    let report = Environment::default().check(&file).unwrap();
    let parsed = json::parse(&report.json()).unwrap();
    parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .filter(|issue| issue.string("check") == Some(expected_check))
        .filter_map(|issue| issue.integer("line"))
        .collect()
}

fn places(source: &str) -> Vec<String> {
    let folder = support::Folder::new();
    let file = folder.join("screen.loom");
    fs::write(&file, source).unwrap();
    let report = Environment::default().check(&file).unwrap();
    let parsed = json::parse(&report.json()).unwrap();
    let mut found: Vec<String> = parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .map(|issue| {
            format!(
                "{} {}",
                issue.integer("line").unwrap_or(0),
                issue.string("check").unwrap_or("-")
            )
        })
        .collect();
    found.sort();
    found
}

fn check_json(source: &str) -> loom_tools::Value {
    let folder = support::Folder::new();
    let file = folder.join("screen.loom");
    fs::write(&file, source).unwrap();
    let report = Environment::default().check(&file).unwrap();
    json::parse(&report.json()).unwrap()
}

fn compile_warnings(source: &str) -> Vec<String> {
    let libraries = loom_compiler::libraries::Libraries::standard();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .warnings
        .into_iter()
        .map(|w| w.message)
        .collect()
}

#[test]
fn fixed_text_translated_in_fixed_box_warns() {
    assert_eq!(
        check_lines(
            r#"VStack {
    Text(l10n("Settings.Title")).frame(width: 80, height: 18)
    Text(l10nPlural("Inbox.Messages", 2)).frame(80, height: 18)
    Text(l10n("Settings.Title")).frame(width: 80.5, height: 18.5)
}"#,
            "fixed-text"
        ),
        vec![2, 3, 4]
    );
}

#[test]
fn fixed_text_that_can_grow_or_has_line_rule_does_not_warn() {
    assert_eq!(
        check_lines(
            r#"state width = 80
VStack {
    Text(l10n("Settings.Title")).frame(width: 80)
    Text(l10n("Settings.Title")).frame(height: 18)
    Text(l10n("Settings.Title")).frame(width: width, height: 18)
    Text(l10n("Settings.Title")).frame(width: 80, height: 18).lineLimit(1)
    Text(l10n("Settings.Title")).frame(width: 80, height: 18).lineBreak(.middle)
    Text(l10n("Settings.Title")).frame(width: 80, minHeight: 18)
    Text("12:30").frame(width: 80, height: 18)
}"#,
            "fixed-text"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn fixed_text_component_used_twice_warns_once() {
    assert_eq!(
        check_lines(
            r#"component Label() { Text(l10n("Settings.Title")).frame(width: 80, height: 18) }
VStack { Label(); Label() }"#,
            "fixed-text"
        ),
        vec![1]
    );
}

#[test]
fn fixed_text_only_check_reports_it() {
    let source = "VStack {\n    Text(l10n(\"Settings.Title\")).frame(width: 80, height: 18)\n}\n";
    let folder = support::Folder::new();
    fs::write(folder.join("screen.loom"), source).unwrap();
    let output = run(&folder, &["check", "screen.loom", "--json"]);
    assert!(output.status.success(), "{}", text(&output));
    let payload = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let issues: Vec<_> = payload
        .get_field("issues")
        .unwrap()
        .iter()
        .filter(|i| i.string("check") == Some("fixed-text"))
        .collect();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].integer("line"), Some(2));
    assert_eq!(issues[0].string("severity"), Some("warning"));
    assert!(
        issues[0]
            .string("message")
            .unwrap()
            .contains("Translated text in a fixed width and height")
    );
    assert!(
        !compile_warnings(source)
            .iter()
            .any(|m| m.contains("Translated text in a fixed width"))
    );
}

#[test]
fn frame_work_list_work_following_scroll_offset_warns() {
    assert_eq!(
        check_lines(
            r#"state y = 0
state items = [3, 1, 2]
VStack {
    ScrollView(offset: $y) {
        Text(str(sort(items)[0] + y))
    }
    Text(join(unique(items), ",") + str(y))
}"#,
            "frame-work"
        ),
        vec![5, 7]
    );
}

#[test]
fn frame_work_in_func_or_lambda_reading_offset_warns() {
    assert_eq!(
        check_lines(
            r#"state y = 0
state items = [3, 1, 2]
func top(list, off) { sort(list)[0] + off }
func near(list, off) {
    sortBy(list, it => it - off)
}
VStack {
    ScrollView(offset: $y) { Text(str(top(items, y))) }
    Text(str(near(items, y)[0]))
}"#,
            "frame-work"
        ),
        vec![3, 5]
    );
}

#[test]
fn frame_work_tick_handler_that_filters_warns() {
    assert_eq!(
        check_lines(
            r#"state source = [3, 1, 2]
state shown = []
Text(str(len(shown)))
on tick(dt) {
    shown = filter(source, it => it > 1)
}"#,
            "frame-work"
        ),
        vec![5]
    );
    assert_eq!(
        check_lines(
            r#"state source = [3, 1, 2]
state shown = []
func ordered(list) { unique(list) }
Text(str(len(shown)))
on tick(dt) {
    shown = ordered(source)
}"#,
            "frame-work"
        ),
        vec![5]
    );
}

#[test]
fn frame_work_scroll_or_drag_block_that_sorts_warns() {
    assert_eq!(
        check_lines(
            r#"state source = [3, 1, 2]
state items = []
VStack {
    Text("a").onScroll { items = sort(source) }
    Text("b").onDrag { items = unique(source) }
}"#,
            "frame-work"
        ),
        vec![4, 5]
    );
}

#[test]
fn frame_work_list_kept_by_handler_itself_does_not_warn() {
    assert_eq!(
        check_lines(
            r#"state bursts = [1, 2, 3]
state carried = [4, 5]
func alive(list, now) { filter(list, b => b > now) }
Text(str(len(bursts) + len(carried)))
on tick(dt) {
    bursts = filter(bursts, b => b > dt)
    carried = alive(carried, dt)
}
Text("x").onDrag { carried = sort(carried) }"#,
            "frame-work"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn frame_work_expression_reading_slot_set_every_frame_warns() {
    assert_eq!(
        check_lines(
            r#"state t = 0.0
state items = [3, 1, 2]
Text(join(sort(items), ",") + str(t))
on tick(dt) { t = t + dt }"#,
            "frame-work"
        ),
        vec![3]
    );
}

#[test]
fn frame_work_not_following_frame_does_not_warn() {
    assert_eq!(
        check_lines(
            r#"state y = 0
state t = 0.0
state items = [3, 1, 2]
func top(list) { sort(list)[0] }
VStack {
    ScrollView(offset: $y) {
        VStack {
            Text(str(sort(items)[0]))
            Text(join(items, ",")).opacity(y / 100)
            Text(str(top(items)))
            Text("x").onTap { items = sort(items) }
        }
    }
    Text("a").onScroll { t = t + 1 }
    Text(str(len(items))).opacity(t)
}
on tick(dt) {
    t = t + dt
    if t > 3 { items = sort(items) }
}"#,
            "frame-work"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn frame_work_geometry_position_in_scroll_view_warns_only_for_position() {
    assert_eq!(
        check_lines(
            r#"state g = nil
state fixed = nil
state items = [3, 1, 2]
VStack {
    ScrollView { Text("a").geometry($g) }
    Text("b").geometry($fixed)
    Text(str(sort(items)[0] + g.rootY))
    Text(str(sort(items)[0] + g.width))
    Text(str(sort(items)[0] + fixed.rootY))
}"#,
            "frame-work"
        ),
        vec![7]
    );
}

#[test]
fn frame_work_same_work_reached_twice_warns_once() {
    assert_eq!(
        check_lines(
            r#"state y = 0
state items = [3, 1, 2]
component Row() { Text(str(sort(items)[0] + y)) }
ScrollView(offset: $y) { VStack { Row(); Row() } }"#,
            "frame-work"
        ),
        vec![3]
    );
}

#[test]
fn frame_work_binding_slot_does_not_own_expression() {
    assert_eq!(
        check_lines(
            r#"state flag = false
state y = 0
state items = [3, 1, 2]
VStack {
    Text("tap").onTap { y = sort(items)[0] + y }
    Toggle(isOn: $flag)
    ScrollView(offset: $y) { Text("s") }
}"#,
            "frame-work"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn frame_work_only_check_reports_it() {
    let source = "state y = 0\nstate items = [3, 1, 2]\nScrollView(offset: $y) {\n    Text(str(sort(items)[0] + y))\n}\n";
    let folder = support::Folder::new();
    fs::write(folder.join("screen.loom"), source).unwrap();
    let output = run(&folder, &["check", "screen.loom", "--json"]);
    assert!(output.status.success(), "{}", text(&output));
    let payload = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let issues: Vec<_> = payload
        .get_field("issues")
        .unwrap()
        .iter()
        .filter(|i| i.string("check") == Some("frame-work"))
        .collect();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].integer("line"), Some(4));
    assert_eq!(issues[0].string("severity"), Some("warning"));
    assert!(
        issues[0]
            .string("message")
            .unwrap()
            .contains("on every frame of a scroll")
    );
    assert!(
        !compile_warnings(source)
            .iter()
            .any(|m| m.contains("on every frame of a scroll"))
    );
}

#[test]
fn animated_layout_size_of_large_subtree_warns() {
    assert_eq!(
        check_lines(
            r#"state w = 100
VStack {
    VStack {
        Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11")
    }.frame(width: w)
    Button("Go") { withAnimation(0.3) { w = 300 } }
}"#,
            "animated-layout"
        ),
        vec![3]
    );
}

#[test]
fn animated_layout_padding_warns_and_own_animation_alone_does_not() {
    assert_eq!(
        check_lines(
            r#"state inset = 0
state h = 80
VStack {
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.padding(leading: inset)
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.frame(height: h).animation(0.3)
    Button("Go") { withAnimation(0.3) { inset = 20 } }
    Button("Tall") { h = 200 }
}"#,
            "animated-layout"
        ),
        vec![4]
    );
}

#[test]
fn animated_layout_small_views_and_plain_changes_do_not_warn() {
    assert_eq!(
        check_lines(
            r#"state w = 100
state plain = 100
VStack {
    Rect().fill(.accent).frame(width: w, height: 8)
    VStack { Text("1"); Text("2"); Text("3") }.frame(width: w)
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.frame(width: plain)
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.frame(width: 100)
    Button("Go") { withAnimation(0.3) { w = 300 }; plain = 300 }
}"#,
            "animated-layout"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn animated_layout_transform_and_opening_section_do_not_warn() {
    assert_eq!(
        check_lines(
            r#"state x = 0
state open = false
VStack {
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.offset(x: x)
    VStack {
        Text("Items")
        if open { VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10") } }
    }.frame(height: open ? 200 : 40).clip()
    VStack { Text("Items"); if open { VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10") } } }.frame(height: open ? 200 : 40)
    Button("Go") { withAnimation(0.3) { x = 20; open.toggle() } }
}"#,
            "animated-layout"
        ),
        Vec::<i64>::new()
    );
}

#[test]
fn animated_layout_component_used_twice_warns_once() {
    assert_eq!(
        check_lines(
            r#"state w = 100
component Panel() {
    VStack { Text("1"); Text("2"); Text("3"); Text("4"); Text("5"); Text("6"); Text("7"); Text("8"); Text("9"); Text("10"); Text("11") }.frame(width: w)
}
VStack { Panel(); Panel(); Button("Go") { withAnimation(0.3) { w = 300 } } }"#,
            "animated-layout"
        ),
        vec![3]
    );
}

#[test]
fn animated_layout_only_check_reports_it() {
    let source = "state w = 100\nVStack {\n    VStack { Text(\"1\"); Text(\"2\"); Text(\"3\"); Text(\"4\"); Text(\"5\"); Text(\"6\"); Text(\"7\"); Text(\"8\"); Text(\"9\"); Text(\"10\"); Text(\"11\") }.frame(width: w)\n    Button(\"Go\") { withAnimation(0.3) { w = 300 } }\n}\n";
    let folder = support::Folder::new();
    fs::write(folder.join("screen.loom"), source).unwrap();
    let output = run(&folder, &["check", "screen.loom", "--json"]);
    assert!(output.status.success(), "{}", text(&output));
    let payload = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let issues: Vec<_> = payload
        .get_field("issues")
        .unwrap()
        .iter()
        .filter(|i| i.string("check") == Some("animated-layout"))
        .collect();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].integer("line"), Some(3));
    assert_eq!(issues[0].string("severity"), Some("warning"));
    assert!(
        issues[0]
            .string("message")
            .unwrap()
            .contains("An animated size, padding or spacing")
    );
    assert!(
        !compile_warnings(source)
            .iter()
            .any(|m| m.contains("An animated size, padding or spacing"))
    );
}

fn hidden_buttons(declarations: &str, element: &str, inside: &str) -> Vec<String> {
    let parsed = check_json(&format!("{declarations}VStack {{\n{inside}\n}}{element}\n"));
    parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .map(|issue| {
            assert_eq!(issue.string("check"), Some("hidden-button"), "{}", issue.string("message").unwrap());
            assert_eq!(issue.string("severity"), Some("warning"));
            let message = issue.string("message").unwrap().strip_prefix("Screen readers can't reach ").unwrap();
            message.split_once(" here: ").unwrap().0.to_owned()
        })
        .collect()
}

const SAVE: &str = r#"Button("Save") { emit("save") }"#;

#[test]
fn hidden_button_names_what_is_lost_where_it_is_and_what_to_do() {
    let parsed = check_json(
        "state open = false\nVStack {\n    Text(\"Ana\")\n    Button(\"More\") { open = true; emit(\"more\") }\n}.accessibility(\"Ana\", role: \"button\")\n",
    );
    let issues = parsed.get_field("issues").unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].string("check"), Some("hidden-button"));
    assert_eq!((issues[0].integer("line"), issues[0].integer("column")), (Some(4), Some(5)));
    assert_eq!(
        issues[0].string("message"),
        Some(
            "Screen readers can't reach more, open here: the view on line 2 is read as one element, without the views inside it. Give that view role: \"groupWithChildren\", or offer the same action on it with .accessibilityAction (loom docs accessibility)"
        )
    );
}

#[test]
fn hidden_button_is_found_inside_every_role_that_is_read_as_one_element() {
    for role in [
        "button", "checkBox", "checkbox", "radioButton", "radio", "switch", "staticText", "staticTextValue", "text", "sensitive",
        "link", "slider", "levelIndicator", "progressIndicator", "group", "row", "menuItem",
    ] {
        assert_eq!(hidden_buttons("", &format!(".accessibility(\"Ana\", role: \"{role}\")"), SAVE), ["save"], "{role}");
    }
}

#[test]
fn hidden_button_is_quiet_where_the_children_are_read() {
    for role in ["groupWithChildren", "buttonWithChildren", "menu", "tabGroup"] {
        assert!(hidden_buttons("", &format!(".accessibility(\"Ana\", role: \"{role}\")"), SAVE).is_empty(), "{role}");
    }
    assert!(hidden_buttons("", "", SAVE).is_empty());
    assert!(hidden_buttons("", ".accessibility(\"Ana\")", SAVE).is_empty());
    let nested = format!("VStack {{ {SAVE} }}.accessibility(\"Ana\", role: \"button\")");
    assert_eq!(hidden_buttons("", ".accessibility(\"Ana\", role: \"groupWithChildren\")", &nested), ["save"]);
}

#[test]
fn hidden_button_looks_inside_a_view_whose_tap_only_closes() {
    for name in ["close", "cancelEdit", "hideMenu", "dismiss", "onClose", "CLOSE"] {
        assert_eq!(hidden_buttons("", &format!(".onTap {{ emit(\"{name}\") }}"), SAVE), ["save"], "{name}");
    }
    assert_eq!(hidden_buttons("", ".onTap { }", SAVE), ["save"]);
    assert_eq!(hidden_buttons("", ".onAccessibilityPress { emit(\"close\") }", SAVE), ["save"]);
    assert!(hidden_buttons("", ".onTap { emit(\"open\") }", SAVE).is_empty());
    assert!(hidden_buttons("", ".onTap { emit(\"close\"); emit(\"open\") }", SAVE).is_empty());
    assert!(hidden_buttons("", ".onAccessibilityPress { emit(\"open\") }", SAVE).is_empty());
}

#[test]
fn hidden_button_is_quiet_when_the_element_offers_the_same() {
    let element = ".accessibility(\"Ana\", role: \"row\")";
    for offer in [
        ".accessibilityAction(\"Save\") { emit(\"save\") }",
        ".accessibilityAdjustable(increment: { emit(\"save\") }, decrement: { })",
        ".onMenu { emit(\"save\") }",
    ] {
        assert!(hidden_buttons("", &format!("{element}{offer}"), SAVE).is_empty(), "{offer}");
    }
    assert_eq!(hidden_buttons("", &format!("{element}.accessibilityAction(\"Share\") {{ emit(\"share\") }}"), SAVE), ["save"]);
    assert_eq!(hidden_buttons("", &format!("{element}.onDrag {{ emit(\"save\") }}"), SAVE), ["save"]);
    assert!(hidden_buttons("", ".onTap { emit(\"close\") }", "Button(\"Close\") { emit(\"close\") }").is_empty());
    let scroll = format!("ScrollView(offset: $y) {{ VStack {{ {SAVE} }} }}{element}");
    assert_eq!(hidden_buttons("state y = 0\n", "", &scroll), ["save"]);
    assert!(hidden_buttons("state y = 0\n", "", &format!("{scroll}.onChange {{ emit(\"save\") }}")).is_empty());
}

#[test]
fn hidden_button_of_a_component_is_checked_in_every_element() {
    let declarations = "component Save() { Button(\"Save\") { emit(\"save\") } }\n";
    let element = "VStack { Save() }.accessibility(\"Ana\", role: \"row\")";
    let offers = format!("{element}.onMenu {{ emit(\"save\") }}");
    assert!(hidden_buttons(declarations, "", &format!("{offers}\n{offers}")).is_empty());
    assert_eq!(hidden_buttons(declarations, "", &format!("{offers}\n{element}")), ["save"]);
    assert_eq!(hidden_buttons(declarations, "", &format!("{element}\n{offers}")), ["save"]);
}

#[test]
fn hidden_button_counts_a_field_and_its_change() {
    let field = "TextField(value: \"\", placeholder: \"Name\").onChange { emit(\"rename\") }";
    assert_eq!(hidden_buttons("", ".accessibility(\"Ana\", role: \"group\")", field), ["rename"]);
    let outside = format!(
        "VStack {{ TextField(value: \"\", placeholder: \"Name\").accessibility(\"Name\", role: \"group\").onChange {{ emit(\"save\") }}; {SAVE} }}"
    );
    assert!(hidden_buttons("", "", &outside).is_empty());
    assert_eq!(
        hidden_buttons("", ".accessibility(\"Ana\", role: \"group\")", "Rect().onAccessibilityPress { emit(\"save\") }"),
        ["save"]
    );
    assert!(hidden_buttons("", ".accessibility(\"Ana\", role: \"group\")", "Rect().onMenu { emit(\"save\") }").is_empty());
}

#[test]
fn hidden_button_skips_what_nobody_sees_or_hears() {
    let element = ".accessibility(\"Ana\", role: \"group\")";
    for outer in ["image", "none"] {
        assert!(hidden_buttons("", &format!(".accessibility(\"Ana\", role: \"{outer}\")"), SAVE).is_empty(), "{outer}");
    }
    assert!(hidden_buttons("", element, &format!("VStack {{ {SAVE} }}.accessibility(role: \"none\")")).is_empty());
    assert!(hidden_buttons("", element, &format!("VStack {{ {SAVE} }}.hidden(true)")).is_empty());
    assert_eq!(hidden_buttons("", element, &format!("VStack {{ {SAVE} }}.hidden(false)")), ["save"]);
    assert_eq!(hidden_buttons("state away = true\n", element, &format!("VStack {{ {SAVE} }}.hidden(away)")), ["save"]);
}

#[test]
fn hidden_button_reads_every_kind_of_action() {
    let declarations = "import time\nstate on = false\nstate rows = [[\"name\": \"a\"]]\nstate names = [\"a\"]\nstate later = \"\"\nfunc step(n) { emit(\"step\", n) }\n";
    for (action, hidden) in [
        ("on = true", "on"),
        ("on.toggle()", "on"),
        ("names.append(\"b\")", "names"),
        ("names.remove(at: 0)", "names"),
        ("names[0] = \"c\"", "names"),
        ("rows[0].name = \"c\"", "rows"),
        ("withAnimation(0.2) { on = true }", "on"),
        ("after(200) { emit(\"late\") }", "late"),
        ("if on { emit(\"yes\") } else { emit(\"no\") }", "no, yes"),
        ("step(3)", "step"),
        ("time.cancelAwaits()", "time.cancelAwaits"),
        ("later = await time.sleep(100)", "later, time.sleep"),
        ("if on { later = await time.sleep(1) }; emit(\"after\")", "after, later, time.sleep"),
    ] {
        assert_eq!(
            hidden_buttons(declarations, ".accessibility(\"Ana\", role: \"button\")", &format!("Button(\"Go\") {{ {action} }}")),
            [hidden],
            "{action}"
        );
    }
}

#[test]
fn hidden_button_follows_the_roles_of_the_engine() {
    for role in ["tab", "heading", "busyIndicator"] {
        assert_eq!(hidden_buttons("", &format!(".accessibility(\"Ana\", role: \"{role}\")"), SAVE), ["save"], "{role}");
    }
    for offer in ["", ".onTap { emit(\"close\") }"] {
        assert!(hidden_buttons("", &format!(".accessibility(\"Ana\", role: \"radioGroup\"){offer}"), SAVE).is_empty(), "{offer}");
    }
}

#[test]
fn hidden_button_reads_calls_that_wait_together() {
    for group in ["all", "race"] {
        let button = format!("Button(\"Go\") {{ let done = await {group}(time.sleep(1), time.sleep(2)); emit(\"done\") }}");
        assert_eq!(hidden_buttons("import time\n", ".accessibility(\"Ana\", role: \"button\")", &button), ["done, time.sleep"], "{group}");
    }
}

#[test]
fn hidden_button_in_a_component_is_reported_once_and_can_be_exempted() {
    let source = "component Save() {\n    Button(\"Save\") { emit(\"save\") }\n}\nVStack { Save(); Save() }.accessibility(\"Ana\", role: \"button\")\n";
    assert_eq!(places(source), ["2 hidden-button"]);
    let exempted = source.replacen(
        "{ emit(\"save\") }",
        "{ emit(\"save\") } // loom check: allow hidden-button: the same button is in the menu",
        1,
    );
    assert_eq!(places(&exempted), Vec::<String>::new());
}

#[test]
fn hidden_button_of_the_prelude_is_reported_where_the_page_uses_it() {
    let folder = support::Folder::new();
    fs::write(
        folder.join("prelude.loom"),
        "component Save() {\n    HStack { Button(\"Save\") { emit(\"save\") } }\n}\ncomponent Card() {\n    VStack { Save() }.accessibility(\"Ana\", role: \"button\")\n}\ncomponent Tools() {\n    HStack { Save() }\n}\n",
    )
    .unwrap();
    let screen = folder.join("screen.loom");
    fs::write(&screen, "VStack {\n    Save()\n    Card()\n    VStack {\n        Save()\n    }.accessibility(\"Ana\", role: \"button\")\n    VStack {\n        Tools()\n    }.accessibility(\"Ana\", role: \"button\")\n}\n").unwrap();
    let report = Environment::default().check(&screen).unwrap();
    let parsed = json::parse(&report.json()).unwrap();
    let found: Vec<_> = parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .map(|issue| {
            let (_, around) = issue.string("message").unwrap().split_once("the view on line ").unwrap();
            (issue.integer("line").unwrap(), around.split_once(' ').unwrap().0)
        })
        .collect();
    assert_eq!(found, [(3, "3"), (5, "4"), (8, "7")]);
}

#[test]
fn hidden_button_of_an_imported_file_points_into_that_file() {
    let folder = support::Folder::new();
    fs::write(folder.join("parts.loom"), "component Save() {\n    Button(\"Save\") { emit(\"save\") }\n}\n").unwrap();
    let screen = folder.join("screen.loom");
    fs::write(&screen, "import \"./parts.loom\"\nVStack { Save() }.accessibility(\"Ana\", role: \"button\")\n").unwrap();
    let parsed = json::parse(&Environment::default().check(&screen).unwrap().json()).unwrap();
    let issues = parsed.get_field("issues").unwrap();
    assert_eq!(issues.len(), 1);
    assert!(issues[0].string("file").unwrap().ends_with("parts.loom"));
    assert_eq!(issues[0].integer("line"), Some(2));
    assert!(issues[0].string("message").unwrap().contains(" here: a view around it is read as one element"));
}

const CHIP: &str = "Text(l10n(\"Badge.Count\")).frame(width: 24, height: 24)";

#[test]
fn exemption_warning_is_named_after_its_check() {
    assert_eq!(
        places(&format!("VStack {{\n    {CHIP}\n}}\n")),
        vec!["2 fixed-text"]
    );
}

#[test]
fn exemption_on_line_or_line_above_drops_warning() {
    assert_eq!(
        places(&format!(
            "VStack {{\n    {CHIP} // loom check: allow fixed-text: a number in a round badge\n}}\n"
        )),
        Vec::<String>::new()
    );
    assert_eq!(
        places(&format!(
            "VStack {{\n    // loom check: allow fixed-text: a number in a round badge\n    {CHIP}\n}}\n"
        )),
        Vec::<String>::new()
    );
}

#[test]
fn adjacent_exemptions_keep_the_first_match_and_report_unused_lines() {
    let allow = "// loom check: allow fixed-text:";
    let source = format!(
        "VStack {{
    {CHIP} {allow} first badge
    {allow} next badge
    {CHIP} {allow} redundant
    {CHIP}
    {allow}
    {CHIP} {allow} last badge
    {CHIP}
}}"
    );
    assert_eq!(
        places(&source),
        vec!["4 -", "5 fixed-text", "6 -", "8 fixed-text"]
    );
}

#[test]
fn exemption_drops_only_its_check_at_its_place() {
    let source = format!(
        "VStack {{\n    {CHIP} // loom check: allow fixed-text: a number in a round badge\n    {CHIP}\n    Text(\"a\\qb\")\n}}"
    );
    assert_eq!(places(&source), vec!["3 fixed-text", "4 string-escape"]);
    assert_eq!(
        places(&format!(
            "VStack {{\n    {CHIP} // loom check: allow string-escape: not this one\n}}\n"
        )),
        vec!["2 -", "2 fixed-text"]
    );
}

#[test]
fn exemption_on_line_above_does_not_reach_line_after_next() {
    assert_eq!(
        places(&format!(
            "VStack {{\n    // loom check: allow fixed-text: a badge\n    Text(\"1\")\n    {CHIP}\n}}\n"
        )),
        vec!["2 -", "4 fixed-text"]
    );
}

#[test]
fn exemption_without_reason_warns_and_exempts_nothing() {
    for form in ["allow fixed-text", "allow fixed-text:", "allow fixed-text:   "] {
        assert_eq!(
            places(&format!("VStack {{\n    {CHIP} // loom check: {form}\n}}\n")),
            vec!["2 -", "2 fixed-text"],
            "{form}"
        );
    }
    let parsed = check_json(&format!(
        "VStack {{\n    {CHIP} // loom check: allow fixed-text\n}}\n"
    ));
    let message = parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .find(|i| i.string("check").is_none())
        .and_then(|i| i.string("message"))
        .unwrap();
    assert!(message.contains("no reason"), "{message}");
}

#[test]
fn exemption_unknown_name_or_unknown_form_warns() {
    let source = format!("VStack {{\n    {CHIP} // loom check: allow fixed-txt: a badge\n}}\n");
    assert_eq!(places(&source), vec!["2 -", "2 fixed-text"]);
    let parsed = check_json(&source);
    let message = parsed
        .get_field("issues")
        .unwrap()
        .iter()
        .find(|i| i.string("check").is_none())
        .and_then(|i| i.string("message"))
        .unwrap();
    assert!(message.contains("fixed-txt"), "{message}");
    assert_eq!(
        places(&format!(
            "VStack {{\n    {CHIP} // loom check: ignore fixed-text: a badge\n}}\n"
        )),
        vec!["2 -", "2 fixed-text"]
    );
}

#[test]
fn exemption_matching_nothing_warns_with_column() {
    let parsed = check_json(
        "VStack {\n    Text(\"12:30\").frame(width: 24, height: 24) // loom check: allow fixed-text: a badge\n}\n",
    );
    let issues = parsed.get_field("issues").unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].string("check"), None);
    assert_eq!(issues[0].string("severity"), Some("warning"));
    assert_eq!(issues[0].integer("line"), Some(2));
    assert_eq!(issues[0].integer("column"), Some(48));
    assert!(
        issues[0]
            .string("message")
            .unwrap()
            .contains("matches no fixed-text warning")
    );
}

#[test]
fn exemption_marker_inside_string_is_ignored() {
    assert_eq!(
        places("VStack {\n    Text(\"// loom check: allow fixed-text\")\n}\n"),
        Vec::<String>::new()
    );
}

#[test]
fn exemption_uses_the_actual_line_comment() {
    let source = r#"VStack {
    Text("quote \" // loom check: allow fixed-text: example")
    Text("loom check: \q") // loom check: allow string-escape: literal example
    Text("a\qb") /* // loom check: allow string-escape: example */
}"#;
    assert_eq!(places(source), vec!["4 string-escape"]);
}

#[test]
fn exemption_column_counts_characters() {
    let parsed = check_json("Text(\"🌎\") // loom check: malformed\n");
    let issues = parsed.get_field("issues").unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].integer("column"), Some(11));
}

#[test]
fn exemption_uses_the_resolved_module_source() {
    let folder = support::Folder::new();
    let screen = folder.join("Screen.loom");
    fs::write(&screen, "import parts from \"./Parts.loom\"\nVStack { parts.Badge() }\n").unwrap();
    let mut env = Environment::default();
    env.modules.insert(
        "./Parts.loom".into(),
        format!("component Badge() {{\n    {CHIP} // loom check: allow fixed-text: round badge\n}}\n"),
    );
    let parsed = json::parse(&env.check(&screen).unwrap().json()).unwrap();
    assert!(parsed.get_field("issues").unwrap().is_empty(), "{parsed:?}");
}

#[test]
fn exemption_can_exempt_compiler_warning() {
    let plain = "VStack {\n    Text(\"a\\qb\")\n}\n";
    let exempted = "VStack {\n    Text(\"a\\qb\") // loom check: allow string-escape: the text is a path\n}\n";
    assert_eq!(places(plain), vec!["2 string-escape"]);
    assert_eq!(places(exempted), Vec::<String>::new());
}

#[test]
fn exemption_fix_leaves_exempted_place_alone() {
    let folder = support::Folder::new();
    let file = folder.join("screen.loom");
    let fade = "VStack {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n";
    fs::write(&file, fade).unwrap();
    let found = Environment::default().run(&file, true, false).unwrap();
    let found_json = json::parse(&found.json()).unwrap();
    assert_eq!(found_json.get_field("repaired").unwrap().len(), 1);

    let exempted = "VStack {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2) // loom check: allow timeline-end: it fades out on purpose\n}\n";
    fs::write(&file, exempted).unwrap();
    let kept = Environment::default().run(&file, true, false).unwrap();
    let kept_json = json::parse(&kept.json()).unwrap();
    assert!(kept_json.get_field("repaired").is_none());
    assert_eq!(kept_json.get_field("issues").unwrap().len(), 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), exempted);
}

#[test]
fn exemption_can_exempt_animated_layout_warning() {
    let rows = (1..=11)
        .map(|n| format!("Text(\"{n}\")"))
        .collect::<Vec<_>>()
        .join("; ");
    let plain = format!(
        "state w = 100\nVStack {{\n    VStack {{ {rows} }}.frame(width: w)\n    Button(\"Go\") {{ withAnimation(0.3) {{ w = 300 }} }}\n}}\n"
    );
    let exempted = format!(
        "state w = 100\nVStack {{\n    VStack {{ {rows} }}.frame(width: w) // loom check: allow animated-layout: the header must grow with its rows\n    Button(\"Go\") {{ withAnimation(0.3) {{ w = 300 }} }}\n}}\n"
    );
    assert_eq!(places(&plain), vec!["3 animated-layout"]);
    assert_eq!(places(&exempted), Vec::<String>::new());
}

#[test]
fn exemption_cannot_exempt_strict_errors_and_works_in_imported_modules() {
    let folder = support::Folder::new();
    let parts = folder.join("Parts.loom");
    let screen = folder.join("Screen.loom");
    fs::write(
        &parts,
        format!("component Badge() {{\n    {CHIP} // loom check: allow fixed-text: round badge\n}}\n"),
    )
    .unwrap();
    fs::write(&screen, "import parts from \"./Parts.loom\"\nVStack { parts.Badge() }\n").unwrap();
    let report = Environment::default().check(&screen).unwrap();
    let parsed = json::parse(&report.json()).unwrap();
    assert_eq!(parsed.get_field("issues").unwrap().len(), 0);

    let strict_file = folder.join("Strict.loom");
    fs::write(
        &strict_file,
        "VStack {\n    Text(\"a\").unknownMod(1) // loom check: allow bad-constant: not exemptable\n}\n",
    )
    .unwrap();
    let strict_report = Environment::default().check(&strict_file).unwrap();
    assert!(!strict_report.ok());
    let strict_json = json::parse(&strict_report.json()).unwrap();
    let strict_issues = strict_json.get_field("issues").unwrap();
    assert!(strict_issues.iter().any(|i| i.string("severity") == Some("error") && i.string("check").is_none()));
}

#[test]
fn exemption_json_names_the_check() {
    let parsed = check_json(&format!("VStack {{\n    {CHIP}\n}}\n"));
    let issues = parsed.get_field("issues").unwrap();
    assert_eq!(issues[0].string("check"), Some("fixed-text"));
}

#[test]
fn broken_mock_files_point_at_the_fault() {
    let folder = support::Folder::new();
    let screen = folder.join("screen.loom");
    fs::write(&screen, "state n = 1\nText(\"{n}\")\n").unwrap();
    let mock = folder.join("screen.mock.json");
    for (source, line, column, message) in [
        ("{\n  \"state\": {\"n\": 2}\n  \"theme\": \"dark\"\n}\n", Some(3), Some(3), "Invalid JSON"),
        ("\u{feff}{\"strings\": {\"é🙂\": \"x\" \"y\"}}", Some(1), Some(24), "Invalid JSON"),
        ("{\"colour\": 1}", None, None, "screen.mock.json: unknown scenario field colour"),
    ] {
        fs::write(&mock, source).unwrap();
        let report = Environment::default().check(folder.join("").as_path()).unwrap();
        let parsed = json::parse(&report.json()).unwrap();
        let issues = parsed.get_field("issues").unwrap();
        assert_eq!(issues.len(), 1, "{}", report.json());
        assert_eq!(issues[0].integer("line"), line, "{}", report.json());
        assert_eq!(issues[0].integer("column"), column, "{}", report.json());
        assert!(issues[0].string("message").is_some_and(|found| found.ends_with(message)));
    }
}
