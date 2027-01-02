#![forbid(unsafe_code)]

use loom_compiler::{Document, ModuleSource, NodeKind, Options, PropKey, Trust, compile, libraries::Libraries};

fn compile_page(source: &str) -> Result<Document, String> {
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).map(|c| c.document).map_err(|e| e.to_string())
}

#[test]
fn recursive_components_finish_reading_the_visible_branch_before_checking_it() {
    for body in [
        r#"if n > 0 { Text("\(n)") Steps(n - 1) }"#,
        r#"if n == 0 { Text("0") } else { Text("\(n)") Steps(n - 1) }"#,
    ] {
        compile_page(&format!("component Steps(n) {{ {body} }}\nVStack {{ Steps(3) }}")).unwrap();
    }
}

#[test]
fn an_unknown_screen_meta_key_still_compiles() {
    compile_page("meta cancelButtonState = \"cancel\"\nstate cancel = \"\"\nText(\"a\")").unwrap();
}

#[test]
fn mutable_local_shadows_state_for_indexed_writes() {
    for before in ["", "await time.sleep(1)\n"] {
        let page = format!("import time\nstate items = [1]\nButton(\"Go\") {{ var items = [0]\n{before}items[0] = 2 }}");
        assert!(compile_page(&page).unwrap_err().ends_with("items is a local var here; assign it a new value with ="));
    }
}

#[test]
fn local_references_use_canonically_equivalent_names() {
    for (name, use_name) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café"), ("K", "K"), ("K", "K")] {
        let source = format!(
            "func next({name}) {{ let twice = {use_name} * 2\nreturn twice + {name} }}\ncomponent Shown({name}) {{ let last = {use_name}\nText(str(next(last))) }}\nShown({name}: 5)"
        );
        compile_page(&source).unwrap();
    }
}

#[test]
fn member_completion_reports_declared_fields_and_cases() {
    assert_eq!(
        compile_page("type Item { title: string }\nstate item: Item = [\"title\": \"Hi\"]\nText(item.@loomCompleteMember)").unwrap_err(),
        r#"TypeCompletion(fields: [("title", "string")], isEnum: false)"#
    );
    assert_eq!(
        compile_page("enum Tab { all, unread }\nstate tab: Tab = .@loomCompleteMember\nText(tab)").unwrap_err(),
        r#"TypeCompletion(fields: [("all", "Tab"), ("unread", "Tab")], isEnum: true)"#
    );
}

#[test]
fn field_events_and_id_follow_the_one_input_across_component_copies() {
    let page = compile_page(r#"
        state name = ""
        state count = 0
        component Named(title) { VStack { Text(title) Text("label") TextField(text: $name) } }
        VStack { Named("a").id("input").onChange { count += 1 } Named("a") Named("a").onFocus { count = 0 } }
    "#).unwrap();
    let inputs: Vec<_> = page.nodes.iter().filter(|n| n.kind == NodeKind::TextField).collect();
    assert_eq!(inputs.len(), 3);
    let has = |index: usize, key| inputs[index].props.iter().any(|p| p.key == key);
    assert!(has(0, PropKey::Id));
    assert!(has(0, PropKey::OnChange));
    assert!(!has(1, PropKey::OnChange));
    assert!(!has(1, PropKey::OnFocus));
    assert!(has(2, PropKey::OnFocus));
}

#[test]
fn typed_action_arguments_are_checked_at_the_call() {
    let source = r#"type Item { title: string }
state title = ""
func open(item: Item) { title = item.title }
async func load(item: Item) { title = item.title }
on go() { open(["title": "One"]); await load(2) }
Text(title)"#;
    assert_eq!(compile_page(source).unwrap_err(), "5:35: expected Item, got int");
}

#[test]
fn dictionary_member_type_follows_the_value_and_optional_container() {
    for member in ["first", "last", "count", "isEmpty"] {
        let source = format!("state data: [string: string]? = nil\nfunc read(d: [string: string]?) -> string = d.{member}\nText(read(data))");
        assert_eq!(compile_page(&source).unwrap_err(), "2:6: expected string, got string?");
    }
}

#[test]
fn module_duplicates_point_to_the_declaration_and_entry_names_use_their_own_namespaces() {
    let imported = |source: &str, module: &str| {
        let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.to_string(), text: module.to_string() });
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        };
        compile(&format!("import \"./shared.loom\"\n{source}"), &options).map(|_| ())
    };
    let label = r#"component Label(text) { Text(text) }"#;
    let error = imported("state query = 0\nstate query = 1\nText(query)", label).unwrap_err();
    assert_eq!(error.to_string(), "3:7: duplicate state query");
    imported("state total = 2\nfunc total(items) = count(items)\nText(str(total) + str(total([1])))", label).unwrap();
    let error = imported("Label(1)", &format!("{label}\nlet inset = 4\nlet inset = 8")).unwrap_err();
    assert_eq!(error.to_string(), "3:5: duplicate declaration inset");
    assert_eq!(error.file.as_deref(), Some("./shared.loom"));
}

#[test]
fn asynchronous_writes_use_the_same_type_checks_as_inline_actions() {
    let conditional = r#"import api
state n: int = 0
Button("Go") {
    n = n == 0 ? await api.fetch(1) : "bad"
}"#;
    assert_eq!(compile_page(conditional).unwrap_err(), "4:5: expected int, got string");
    for statement in [r#"values.append("no")"#, r#"values[0] = "no""#, r#"n += "no""#] {
        let source = format!("state values: [int] = [0]\nstate n: int = 0\nasync func wait() {{ n = 0 }}\non go() {{ await wait(); {statement} }}\nText(n)");
        assert!(compile_page(&source).unwrap_err().ends_with("expected int, got string"));
    }
}

#[test]
fn nested_module_types_and_function_bodies_use_their_defining_module() {
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource {
        id: path.to_owned(),
        text: match path {
            "./wrong.loom" => "type Item { n: int }\nlet bad: Item = [\"title\": 42]",
            "./status.loom" => "export enum Status { idle, done(string) }",
            "./base.loom" => "func shout(value) { upper(value) }",
            _ => "import \"./base.loom\"\nfunc heading(value) { shout(value) }",
        }.to_string(),
    });
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: Some(&resolver),
        source_id: None,
        lints: false,
        pixels: false,
    };
    let e = compile("import \"./wrong.loom\"\nText(str(bad))", &options).err().unwrap();
    assert_eq!(e.file.as_deref(), Some("./wrong.loom"));
    assert_eq!(e.message, "unknown field title on Item");
    let source = r#"import ui from "./status.loom"
import "./heading.loom"
state status: ui.Status = ui.Status.done("ok")
Text(match(status, ui.Status.done, value => heading(value), "fallback")).frame(width: 50).padding(2)"#;
    assert!(compile(source, &options).unwrap().warnings.is_empty());
}

#[test]
fn modifier_warnings_keep_their_prelude_section_and_location() {
    let prelude = loom_compiler::Prelude::parse(r#"component Badge(on) { if on { Rect() } else { Circle() } }
component Tile(on) {
    ZStack { Badge(on: on).margin(4) }
}
//@family chat
component Dot(on) {
    ZStack { Badge(on: on).id("dot"); Rect().frame(width: 6, height: 6).padding(3) }
}"#).unwrap();
    let options = Options {
        trust: Trust::App,
        prelude: Some(&prelude),
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let source = "state on = true\nVStack { Tile(on: on); Tile(on: on); Dot(on: on); Dot(on: !on) }";
    let result = compile(source, &options).unwrap();
    let sites: Vec<_> = result.warnings.iter().map(|w| (w.file.as_deref(), w.line, w.column)).collect();
    assert_eq!(sites, [(Some("prelude"), 3, 14), (Some("prelude/chat"), 2, 14), (Some("prelude/chat"), 2, 73)]);
}

#[test]
fn format_builtins_reject_missing_and_extra_arguments() {
    for expression in [
        "dateParts()", r#"dateParts(1, "UTC", 3)"#, "shortTime(1)", r#"uses12HourClock("en", 1)"#,
        "datePattern()", "formatPercent()", "currencyName()", "formatUnits(1)",
        "formatUnits(1, 2, 3, 4, 5, 6, 7)", "formatDate()",
    ] {
        assert!(compile_page(&format!("Text(str({expression}))")).is_err(), "{expression}");
    }
}

#[test]
fn a_local_format_units_function_has_its_own_arity() {
    compile_page("func formatUnits(a) = a\nText(str(formatUnits(1)))").unwrap();
}

#[test]
fn typed_module_constants_enforce_types_and_complete_members() {
    let models = concat!(
        "enum Filter { all, active }\n",
        "type Config { title: string, filter: Filter, filters: [Filter], opt: Filter? }\n",
        "let cfg: Config = [\"title\": \"Hi\", \"filter\": .active, \"filters\": [.all], \"opt\": nil]\n",
        "let mode: Filter = .active\n",
    );
    let prelude_constants = concat!(
        "let pcfg: PreludeConfig = [\"label\": \"Ok\"]\n",
        "let pmode: PreludeMode = .ready\n",
    );
    let prelude = loom_compiler::Prelude::parse(concat!(
        "type PreludeConfig { label: string }\n",
        "enum PreludeMode { idle, ready }\n",
    ))
    .unwrap();
    let resolver = |path: &str, _: Option<&str>| {
        let text = match path {
            "./models.loom" => models,
            "./pconst.loom" => prelude_constants,
            _ => return Err(format!("missing {path}")),
        };
        Ok(ModuleSource { id: path.to_owned(), text: text.to_owned() })
    };
    let run = |source: &str, with_prelude: bool| {
        let options = Options {
            trust: Trust::App,
            prelude: with_prelude.then_some(&prelude),
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        };
        compile(source, &options).map(|_| ()).map_err(|e| e.to_string())
    };
    for source in [
        "import \"./models.loom\"\nText(cfg.title)",
        "import \"./models.loom\"\nText(mode == .active ? \"a\" : \"b\")",
        "import M from \"./models.loom\"\nText(M.cfg.title)",
        "import M from \"./models.loom\"\nText(M.mode == .active ? \"a\" : \"b\")",
    ] {
        run(source, false).unwrap();
    }
    for (source, expected) in [
        ("import \"./models.loom\"\nText(cfg.missing)", "unknown field missing on Config"),
        ("import M from \"./models.loom\"\nText(M.cfg.missing)", "unknown field missing on Config"),
        ("import \"./models.loom\"\nText(mode == .missing ? \"a\" : \"b\")", "unknown case missing on Filter"),
        ("import M from \"./models.loom\"\nText(M.mode == .missing ? \"a\" : \"b\")", "unknown case missing on Filter"),
        ("import \"./models.loom\"\nText(cfg.filter == .missing ? \"a\" : \"b\")", "unknown case missing on Filter"),
        ("import M from \"./models.loom\"\nText(M.cfg.filter == .missing ? \"a\" : \"b\")", "unknown case missing on Filter"),
    ] {
        assert!(run(source, false).unwrap_err().ends_with(expected), "{source}");
    }
    for (source, expected) in [
        ("import \"./pconst.loom\"\nText(pcfg.missing)", "unknown field missing on PreludeConfig"),
        ("import P from \"./pconst.loom\"\nText(P.pcfg.missing)", "unknown field missing on PreludeConfig"),
        ("import \"./pconst.loom\"\nText(pmode == .missing ? \"a\" : \"b\")", "unknown case missing on PreludeMode"),
        ("import P from \"./pconst.loom\"\nText(P.pmode == .missing ? \"a\" : \"b\")", "unknown case missing on PreludeMode"),
    ] {
        assert!(run(source, true).unwrap_err().ends_with(expected), "{source}");
    }
    let expected_fields = r#"TypeCompletion(fields: [("filter", "Filter"), ("filters", "[Filter]"), ("opt", "Filter?"), ("title", "string")], isEnum: false)"#;
    assert_eq!(run("import \"./models.loom\"\nText(cfg.@loomCompleteMember)", false).unwrap_err(), expected_fields);
    assert_eq!(run("import M from \"./models.loom\"\nText(M.cfg.@loomCompleteMember)", false).unwrap_err(), expected_fields);
    let expected_prelude = r#"TypeCompletion(fields: [("label", "string")], isEnum: false)"#;
    assert_eq!(run("import \"./pconst.loom\"\nText(pcfg.@loomCompleteMember)", true).unwrap_err(), expected_prelude);
    assert_eq!(run("import P from \"./pconst.loom\"\nText(P.pcfg.@loomCompleteMember)", true).unwrap_err(), expected_prelude);
}

#[test]
fn member_completion_strips_module_mangling_from_enum_names() {
    let models = concat!(
        "enum Filter { all, active }\n",
        "type Config { filter: Filter }\n",
        "let cfg: Config = [\"filter\": .active]\n",
        "let mode: Filter = .active\n",
    );
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.to_owned(), text: models.to_owned() });
    let run = |source: &str| {
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        };
        compile(source, &options).err().unwrap().to_string()
    };
    let bare = r#"TypeCompletion(fields: [("all", "Filter"), ("active", "Filter")], isEnum: true)"#;
    for source in [
        "import \"./models.loom\"\nText(mode == .@loomCompleteMember ? \"a\" : \"b\")",
        "import M from \"./models.loom\"\nText(M.mode == .@loomCompleteMember ? \"a\" : \"b\")",
        "import \"./models.loom\"\nText(cfg.filter == .@loomCompleteMember ? \"a\" : \"b\")",
        "import M from \"./models.loom\"\nText(M.cfg.filter == .@loomCompleteMember ? \"a\" : \"b\")",
        "import \"./models.loom\"\nstate c: Config = [\"filter\": .active]\nText(c.filter == .@loomCompleteMember ? \"a\" : \"b\")",
        "import M from \"./models.loom\"\nstate c: M.Config = [\"filter\": .active]\nText(c.filter == .@loomCompleteMember ? \"a\" : \"b\")",
    ] {
        assert_eq!(run(source), bare, "{source}");
    }
    let qualified = r#"TypeCompletion(fields: [("active", "Filter"), ("all", "Filter"), ("allCases", "[Filter]")], isEnum: true)"#;
    for source in [
        "import \"./models.loom\"\nText(Filter.@loomCompleteMember)",
        "import M from \"./models.loom\"\nText(M.Filter.@loomCompleteMember)",
    ] {
        assert_eq!(run(source), qualified, "{source}");
    }
}

#[test]
fn a_tap_without_coordinates_needs_no_point_and_a_long_press_has_no_root_x() {
    let page = compile_page(r#"Text("a").onTap { emit("tap") }"#).unwrap();
    assert!(!page.nodes.iter().flat_map(|node| &node.props).any(|prop| prop.key == PropKey::TapPoint));
    assert!(compile_page(r#"Text("a").onLongPress { emit("at", rootX) }"#).is_err());
}

#[test]
fn a_local_timer_binding_shadows_tap_and_hover_coordinates() {
    let has_prop = |source: &str, key: PropKey| {
        compile_page(source)
            .unwrap()
            .nodes
            .iter()
            .flat_map(|node| &node.props)
            .any(|prop| prop.key == key)
    };
    let in_body = r#"Text("a").onTap { let x = after(0.1) { emit("done", x) } }"#;
    assert!(!has_prop(in_body, PropKey::TapPoint), "TapPoint set for timer local in body");
    let after_timer = "Text(\"a\").onTap { let x = after(0.1) { emit(\"tick\") }\n emit(\"started\", x) }";
    assert!(!has_prop(after_timer, PropKey::TapPoint), "TapPoint set for timer local after body");
    let in_hover = r#"Text("a").onHover { let x = after(0.1) { emit("done", x) } }"#;
    assert!(!has_prop(in_hover, PropKey::HoverPoint), "HoverPoint set for timer local in body");
    let in_delay = r#"Text("a").onTap { let x = after(x) { emit("done", x) } }"#;
    assert!(has_prop(in_delay, PropKey::TapPoint), "TapPoint missing for outer coordinate in timer delay");
    let in_key = r#"Text("a").onTap { let x = debounce(x, 0.1) { emit("done", x) } }"#;
    assert!(has_prop(in_key, PropKey::TapPoint), "TapPoint missing for outer coordinate in timer key");
}

#[test]
fn a_tap_does_not_bind_the_menu_segment() {
    let source = r#"state picked = 0
VStack { Rect().frame(width: 10, height: 10).onTap { picked = segment } }"#;
    assert!(compile_page(source).is_err());
}

#[test]
fn loop_and_event_locals_complete_members_and_feed_contract_without_extra_compile_errors() {
    let models = concat!(
        "enum Mode { idle, active }\n",
        "type Item { mode: Mode, title: string }\n",
        "let items: [Item] = [[\"mode\": .idle, \"title\": \"One\"]]\n",
        "let current: Item = [\"mode\": .active, \"title\": \"Two\"]\n",
        "let mode: Mode = .active\n",
    );
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.to_owned(), text: models.to_owned() });
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: Some(&resolver),
        source_id: None,
        lints: false,
        pixels: false,
    };

    let item_fields = r#"TypeCompletion(fields: [("mode", "Mode"), ("title", "string")], isEnum: false)"#;
    let mode_cases = r#"TypeCompletion(fields: [("idle", "Mode"), ("active", "Mode")], isEnum: true)"#;
    let header = concat!(
        "enum Mode { idle, active }\n",
        "type Item { mode: Mode, title: string }\n",
        "state list: [Item] = []\n",
        "state picked: Item = [\"mode\": .idle, \"title\": \"Hi\"]\n",
        "state tab: Mode = .idle\n",
        "func load() -> [Item] = list\n",
        "async func fetch() -> [Item] { return list }\n",
    );

    for source in [
        format!("{header}Button(\"Go\") {{ for item in list {{ let t = item.@loomCompleteMember }} }}"),
        format!("{header}Button(\"Go\") {{ for item in load() {{ let t = item.@loomCompleteMember }} }}"),
        format!("{header}Button(\"Go\") {{ for item in filter(list, x => true) {{ let t = item.@loomCompleteMember }} }}"),
        format!("{header}Button(\"Go\") {{ for item in await fetch() {{ let t = item.@loomCompleteMember }} }}"),
        "import M from \"./models.loom\"\nButton(\"Go\") { for item in M.items { let t = item.@loomCompleteMember } }".to_owned(),
        format!("{header}Text(\"x\").onChange(of: picked) {{ let t = newValue.@loomCompleteMember }}"),
        format!(r#"{header}Text("x").onChange(of: picked) {{ let t = "\(newValue.@loomCompleteMember)" }}"#),
        format!("{header}Text(\"x\").onChange(of: picked) {{ let t = oldValue.@loomCompleteMember }}"),
        "import M from \"./models.loom\"\nText(\"x\").onChange(of: M.current) { let t = newValue.@loomCompleteMember }".to_owned(),
        "import M from \"./models.loom\"\nText(\"x\").onChange(of: M.current) { let t = oldValue.@loomCompleteMember }".to_owned(),
    ] {
        assert_eq!(compile(&source, &options).err().unwrap().to_string(), item_fields, "{source}");
    }

    for source in [
        format!("{header}Button(\"Go\") {{ for item in load() {{ if item.mode == .@loomCompleteMember {{ emit(\"ok\") }} }} }}"),
        format!("{header}Text(\"x\").onChange(of: tab) {{ if newValue == .@loomCompleteMember {{ emit(\"ok\") }} }}"),
        format!("{header}Text(\"x\").onChange(of: tab) {{ if oldValue == .@loomCompleteMember {{ emit(\"ok\") }} }}"),
        "import M from \"./models.loom\"\nText(\"x\").onChange(of: M.mode) { if newValue == .@loomCompleteMember { emit(\"ok\") } }".to_owned(),
        format!("{header}Pager(selection: $tab) {{ Text(\"a\") }}.onChange {{ if newValue == .@loomCompleteMember {{ emit(\"ok\") }} }}"),
    ] {
        assert_eq!(compile(&source, &options).err().unwrap().to_string(), mode_cases, "{source}");
    }

    let contract_source = concat!(
        "type Item { title: string }\n",
        "state items: [Item] = []\n",
        "state current: Item = [\"title\": \"Hi\"]\n",
        "state query: string = \"\"\n",
        "async func fetch() -> [Item] { return items }\n",
        "VStack {\n",
        "    for item, idx in items key item.title {\n",
        "        Button(item.title) { emit(\"viewRow\", item, idx) }\n",
        "    }.onMove { emit(\"move\", from, to) }\n",
        "    Button(\"Run\") {\n",
        "        for item, idx in items { emit(\"actionRow\", item, idx) }\n",
        "        for item, idx in await fetch() { emit(\"asyncRow\", item, idx) }\n",
        "    }\n",
        "    Text(\"x\").onChange(of: current) { emit(\"changed\", oldValue, newValue) }\n",
        "    TextField(\"q\", text: $query).onChange { emit(\"edited\", newValue) }.onFocus { emit(\"focus\", focused, responder, animated) }\n",
        "    Rect().onDrag { emit(\"drag\", dx, dy, ended, x, y, vx, vy, began, modifiers) }\n",
        "    Rect().onScroll { emit(\"scroll\", dx, dy, phase, momentum, x, y, t, precise, modifiers, inverted, momentumPhase) }\n",
        "    Rect().onHover { emit(\"hover\", hovering, x, y) }\n",
        "    Rect().onPress { emit(\"press\", pressed, x, y) }\n",
        "    Rect().onMagnify { emit(\"magnify\", magnification, ended, x, y, cancelled) }\n",
        "    Rect().onRotate { emit(\"rotate\", degrees, ended, x, y, cancelled) }\n",
        "    Rect().onScrub { emit(\"scrub\", phase, value) }\n",
        "    Rect().onPage { emit(\"page\", position, animated) }\n",
        "    Rect().onZoom { emit(\"zoom\", x, index) }\n",
        "    Rect().reveal(trailing: [[\"id\": \"a\"]]) { emit(\"reveal\", action) }\n",
        "    Rect().onSwipe { emit(\"swipe\", direction) }\n",
        "    Rect().onLink { emit(\"link\", url) }\n",
        "    Rect().onDrop { emit(\"drop\", kinds, files, text, pasteboard) }\n",
        "    Rect().onDropHover { emit(\"dropHover\", hovering, kinds, files, text) }\n",
        "    Rect().onTap { emit(\"tap\", x, y, modifiers) }\n",
        "    Rect().onMenu { emit(\"menu\", x, y, segment) }\n",
        "}\n",
    );
    let found = loom_compiler::contract(contract_source, &options).unwrap();
    let event_types = |name: &str| -> Vec<String> {
        found
            .events
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("missing event {name}"))
            .arguments
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(event_types("viewRow"), ["Item", "int"]);
    assert_eq!(event_types("move"), ["int", "int"]);
    assert_eq!(event_types("actionRow"), ["Item", "int"]);
    assert_eq!(event_types("asyncRow"), ["Item", "int"]);
    assert_eq!(event_types("changed"), ["Item", "Item"]);
    assert_eq!(event_types("edited"), ["string"]);
    assert_eq!(event_types("focus"), ["bool", "bool", "bool"]);
    assert_eq!(event_types("drag"), ["double", "double", "bool", "double", "double", "double", "double", "bool", "[string]"]);
    assert_eq!(event_types("scroll"), ["double", "double", "string", "bool", "double", "double", "double", "bool", "[string]", "bool", "string"]);
    assert_eq!(event_types("hover"), ["bool", "double", "double"]);
    assert_eq!(event_types("press"), ["bool", "double", "double"]);
    assert_eq!(event_types("magnify"), ["double", "bool", "double", "double", "bool"]);
    assert_eq!(event_types("rotate"), ["double", "bool", "double", "double", "bool"]);
    assert_eq!(event_types("scrub"), ["string", "double"]);
    assert_eq!(event_types("page"), ["double", "bool"]);
    assert_eq!(event_types("zoom"), ["double", "int"]);
    assert_eq!(event_types("reveal"), ["string"]);
    assert_eq!(event_types("swipe"), ["string"]);
    assert_eq!(event_types("link"), ["string"]);
    assert_eq!(event_types("drop"), ["[string]", "[string]", "string", "string"]);
    assert_eq!(event_types("dropHover"), ["bool", "[string]", "[string]", "string"]);
    assert_eq!(event_types("tap"), ["double", "double", "[string]"]);
    assert_eq!(event_types("menu"), ["double", "double", "int"]);

    let pixel_options = Options { pixels: true, ..options };
    compile("state pos: int = 0\nRect().onDrag { pos = dx }", &pixel_options).unwrap();

    for valid_swift_source in [
        "// @loomCompleteMember\nstate pos: int = 0\nRect().onDrag { pos = dx }",
        "let label = \"@loomCompleteMember\"\nstate pos: int = 0\nRect().onDrag { pos = dx }",
        "state pos: int = 0\nRect().onDrag { pos = dx }",
        "type Item { id: string }\nstate selected: Item? = nil\nstate current: Item = [\"id\": \"a\"]\nText(\"\").onChange(of: selected) { if newValue != nil { current = newValue } }",
        "state label: string = \"\"\nVStack { for row, i in [\"a\"] { Button(row) { label = i } } }",
        "type Item { id: string }\nstate items: [Item?] = []\nstate current: Item = [\"id\": \"a\"]\nButton(\"Go\") { for item in items { if item != nil { current = item } } }",
    ] {
        compile_page(valid_swift_source).unwrap_or_else(|e| panic!("unexpected error for {valid_swift_source}: {e}"));
    }

    assert!(
        compile_page("type Item { id: string }\nstate items: [Item] = []\nVStack { for item in items { Text(item.missing) } }")
            .unwrap_err()
            .ends_with("unknown field missing on Item")
    );
}

#[test]
fn focused_field_reads_its_own_slot_when_pixels_are_present() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: true,
    };
    let source = r#"state query: string = ""
VStack {
    Text(focusedField)
    Text(str(floor(12px)))
    TextField("Search", text: $query).id("search").padding(24px)
}"#;
    let document = compile(source, &options).unwrap().document;
    let focus_slot = document.state.iter().position(|s| &*s.name == "$focusedField").unwrap();
    let scale_slot = document.state.iter().position(|s| &*s.name == "#scale").unwrap();
    assert_ne!(focus_slot, scale_slot);
    let text_expr = document
        .nodes
        .iter()
        .find(|n| n.kind == loom_compiler::NodeKind::Text)
        .and_then(|n| match n.prop(loom_compiler::PropKey::Text) {
            Some(loom_compiler::PropValue::Expr(id)) => Some(&document.exprs[*id as usize]),
            _ => None,
        })
        .unwrap();
    assert_eq!(text_expr.deps(), &[focus_slot]);
    let mut slots: Vec<_> = document.state.iter().map(|s| s.initial.clone()).collect();
    slots[scale_slot] = loom_compiler::Value::Double(2.0);
    slots[focus_slot] = loom_compiler::Value::string("search");
    let mut steps = 0;
    assert_eq!(
        loom_compiler::vm::eval(text_expr, &slots, &document.exprs, &mut steps),
        loom_compiler::Value::string("search")
    );

    let without_state = compile("VStack { Text(focusedField); Rect().padding(12px) }", &options)
        .unwrap()
        .document;
    let focus_slot = without_state.state.iter().position(|s| &*s.name == "$focusedField").unwrap();
    let scale_slot = without_state.state.iter().position(|s| &*s.name == "#scale").unwrap();
    assert_ne!(focus_slot, scale_slot);
    let expr = without_state
        .nodes
        .iter()
        .find(|n| n.kind == loom_compiler::NodeKind::Text)
        .and_then(|n| match n.prop(loom_compiler::PropKey::Text) {
            Some(loom_compiler::PropValue::Expr(id)) => Some(&without_state.exprs[*id as usize]),
            _ => None,
        })
        .unwrap();
    assert_eq!(expr.deps(), &[focus_slot]);
    let mut slots: Vec<_> = without_state.state.iter().map(|s| s.initial.clone()).collect();
    slots[scale_slot] = loom_compiler::Value::Double(3.0);
    slots[focus_slot] = loom_compiler::Value::string("field");
    assert_eq!(
        loom_compiler::vm::eval(expr, &slots, &without_state.exprs, &mut steps),
        loom_compiler::Value::string("field")
    );

    let plain_options = Options { pixels: false, ..options };
    let plain = compile("state query: string = \"\"\nVStack { Text(focusedField) }", &plain_options)
        .unwrap()
        .document;
    let plain_focus = plain.state.iter().position(|s| &*s.name == "$focusedField").unwrap();
    assert_eq!(plain_focus, 1);
    let plain_expr = plain
        .nodes
        .iter()
        .find(|n| n.kind == loom_compiler::NodeKind::Text)
        .and_then(|n| match n.prop(loom_compiler::PropKey::Text) {
            Some(loom_compiler::PropValue::Expr(id)) => Some(&plain.exprs[*id as usize]),
            _ => None,
        })
        .unwrap();
    assert_eq!(plain_expr.deps(), &[plain_focus]);
}

#[test]
fn action_for_each_uses_builtin_count_when_shadowed() {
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
    let cases = [
        "state items = [\"a\", \"b\"]\nstate seen = []\nButton(\"Run\") { let count = xs => 0\nfor x in items { seen.append(x) } }",
        "state items = [\"a\", \"b\"]\nstate seen = []\nVStack { let count = xs => 0\nButton(\"Run\") { for x in items { seen.append(x) } } }",
        "state items = [\"a\", \"b\"]\nstate seen = []\ncomponent C(count) { Button(\"Run\") { for x in items { seen.append(x) } } }\nC(count: (a, b) => a + b)",
    ];
    for source in cases {
        let document = compile(source, &options).unwrap_or_else(|e| panic!("{source}: {e}")).document;
        let condition = document
            .actions
            .iter()
            .flat_map(|action| &action.ops)
            .find_map(|op| match op {
                loom_compiler::ActionOp::IfElse { cond, .. } => Some(&document.exprs[*cond as usize]),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing loop condition for {source}"));
        assert!(
            condition.code.iter().any(|instr| matches!(instr, loom_compiler::Instr::Call(loom_compiler::Builtin::Count, 1))),
            "{source}: expected Builtin::Count in {:?}",
            condition.code
        );
    }
}
