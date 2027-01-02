#![forbid(unsafe_code)]

use loom_compiler::libraries::Libraries;
use loom_compiler::{CompileError, Compiled, ModuleSource, Options, Trust, compile};

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    compile(source, &Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    })
}

fn failure(source: &str) -> CompileError {
    compiled(source).err().unwrap_or_else(|| panic!("expected a compile error: {source}"))
}

fn diagnostic(source: &str) -> String {
    compiled(source).err().map_or_else(|| "compiled".into(), |e| e.to_string())
}

#[test]
fn syntax_error_in_action_func_body_names_the_target_grammar() {
    let error = failure(r#"state n = 0
state items = [["id": 1, "n": 1]]
func bump() {
    n += 1
    items[0].n == 1
}
Button("x") { bump() }"#);
    assert_eq!(error.line, 5);
    assert_eq!(error.message, "expected =, +=, -=, *=, .toggle(), .append(value) or .remove(at: index) after items[…].n");
}

#[test]
fn targets_deeper_than_one_index_and_one_field_name_the_grammar() {
    let deep = failure("state items = [[\"f\": [[\"g\": 1]]]]\nButton(\"x\") { items[0].f[0].g = 2 }");
    assert!(deep.message.contains("an assignment target is name, name.field, name[i] or name[i].field"), "{}", deep.message);
    let chain = failure("state rec = [\"a\": [\"b\": 1]]\nButton(\"x\") { rec.a.b = 2 }");
    assert!(chain.message.contains("assign the whole item"), "{}", chain.message);
    let unknown = failure("state items = [[\"tags\": []]]\nButton(\"x\") { items[0].tags.push(1) }");
    assert!(unknown.message.starts_with("unknown mutation .push(): items[…].tags takes"), "{}", unknown.message);
}

#[test]
fn compound_assignment_to_let_reports_let_error() {
    let error = failure(r#"Button("Go") {
    let x = 1
    x += 2
}"#).to_string();
    assert!(error.contains("x is a let; declare it with var to change it"), "{error}");
}

#[test]
fn an_unknown_method_of_a_value_is_not_taken_for_a_library() {
    let cases = [
        ("state name = \"Ann\"\nText(name.uppercased())", "2:6: unknown function uppercased on name"),
        ("state items = [1]\nVStack { for item in items { Text(item.formatted()) } }", "2:35: unknown function formatted on item"),
        ("component Row(title) { Text(title.capitalized()) }\nRow(title: \"a\")", "1:29: unknown function capitalized on title"),
        ("func shout(text) = text.uppercased()\nText(shout(\"a\"))", "1:20: unknown function uppercased on text"),
        ("state items = [1]\nButton(\"Send\") { emit(\"send\", items.joined(\",\")) }", "2:31: unknown function joined on items"),
    ];
    for (source, expected) in cases {
        let found = diagnostic(source);
        assert!(found.starts_with(expected), "{found}, expected {expected}");
    }
}

#[test]
fn an_unknown_method_of_a_field_is_reported_at_its_name() {
    let found = diagnostic("state user = [\"name\": \"Ann\"]\nText(user.name.uppercased())");
    assert!(found.starts_with("2:16: unknown function uppercased"), "{found}");
}

#[test]
fn a_function_of_the_document_is_named() {
    assert_eq!(diagnostic("state name = \"Ann\"\nfunc shout(text) = upper(text)\nText(name.shout())"),
        "3:6: unknown function shout on name; write shout(name)");
}

#[test]
fn methods_and_libraries_keep_working() {
    for source in [
        "state name = \"Ann\"\nText(name.upper().trim())",
        "state user = [\"tags\": [\"a\"]]\nText(user.tags.join(\", \"))",
        "import format\nstate format = 1\nText(format.bytes(1536))",
        "enum Tab { all, unread }\nText(Tab.from(\"all\") ?? \"\")",
    ] {
        assert_eq!(diagnostic(source), "compiled", "{source}");
    }
    assert_eq!(diagnostic("Text(format.bytes(1536))"), "1:6: add `import format` to use format.bytes");
}

#[test]
fn keys_named_like_list_members_are_checked() {
    for member in ["first", "last", "count", "isEmpty"] {
        let source = format!("state totals: [string: int] = [\"{member}\": 2]\nfunc shout(s: string) -> string = upper(s)\nText(shout(totals.{member}))");
        let error = failure(&source).to_string();
        assert!(error.contains("expected string, got int"), "{error}");
    }
}

#[test]
fn lists_and_strings_keep_their_member_types() {
    for member in ["names.count", "names.first", "title.count"] {
        let source = format!("state names: [string] = [\"Ada\"]\nstate title: string = \"Ada\"\nfunc shout(s: string) -> string = upper(s)\nText(shout({member}))");
        assert!(compiled(&source).is_err(), "{member}");
    }
}

#[test]
fn calling_a_module_function_that_is_not_pure_names_the_module() {
    let source = "import rules from \"./rules.loom\"\nstate out = 0\non run(v) {\n    out = rules.bump(v)\n}\nText(\"\")";
    let module = "func ok(v) = v\nfunc bump(v) {\n    if v > 0 {\n        return 1\n    }\n}";
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.into(), text: module.into() });
    let error = compile(source, &Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: Some(&resolver),
        source_id: None,
        lints: false,
        pixels: false,
    }).err().expect("expected a compile error").to_string();
    assert!(error.contains("rules.bump is not a function rules exports"), "{error}");
    assert!(!error.contains("add `import"), "{error}");
}

#[test]
fn timer_let_binding_rejects_mutations_even_when_shadowing_state() {
    let changes = [
        "t = 1",
        "t = \"bad\"",
        "t += 1",
        "t.toggle()",
        "t.append(1)",
        "t.remove(at: 0)",
        "t[0] = 1",
        "t.f = 1",
        "t = after(0.2) { emit(\"done\") }",
    ];
    for state_decl in ["state t = []", "state t: int = 0"] {
        for prefix in ["", "for i in [1] { emit(\"tick\") }\n    "] {
            for timer in [
                "after(0.1)",
                "every(0.1)",
                "debounce(\"k\", 0.1)",
                "throttle(\"k\", 0.1)",
            ] {
                for change in changes {
                    let after_timer = format!(
                        "{state_decl}\nButton(\"Go\") {{\n    {prefix}let t = {timer} {{ emit(\"done\") }}\n    {change}\n}}"
                    );
                    let error = failure(&after_timer).to_string();
                    assert!(
                        error.contains("t is a let; declare it with var to change it"),
                        "{state_decl} / {timer} / {change}: {error}"
                    );
                }
                let inside_timer = format!(
                    "{state_decl}\nButton(\"Go\") {{\n    {prefix}let t = {timer} {{ t = 1 }}\n}}"
                );
                let error = failure(&inside_timer).to_string();
                assert!(
                    error.contains("t is a let; declare it with var to change it"),
                    "{state_decl} / {timer} inside: {error}"
                );
            }
        }
    }
    compiled("state t = 0\nButton(\"Go\") {\n    var t = after(0.1) { emit(\"done\") }\n    t = 1\n    t = after(0.2) { emit(\"done\") }\n}").unwrap();
}

#[test]
fn compound_assignment_to_immutable_local_reports_let_error() {
    for (source, name) in [
        ("Rect().onDrag { x += 1 }", "x"),
        ("Rect().onDrag { y -= 1 }", "y"),
        ("on run(x) { x += 1 }\nText(\"\")", "x"),
        ("on run(x) { x *= 2 }\nText(\"\")", "x"),
        ("VStack { for item in [1, 2] { Button(\"Go\") { item += 1 } } }", "item"),
        ("Rect().onSwipeDrag { progress += 1 }", "progress"),
    ] {
        let error = failure(source).to_string();
        let expected = format!("{name} is a let; declare it with var to change it");
        assert!(error.contains(&expected), "{source}: {error}");
    }
    compiled("state progress = 0\nRect().onSwipeDrag { progress *= 2 }").unwrap();
}

#[test]
fn unbound_param_and_module_scope_shadowing_typed_state_report_slot_error() {
    for (source, expected) in [
        (
            "state count: int = 0\ncomponent Row(count) { Button(\"Go\") { count = \"bad\" } }\nRow(count: 1)",
            "count was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "state count: int = 0\ncomponent Row(count) { Button(\"Go\") { count += \"bad\" } }\nRow(count: 1)",
            "count was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "state count: int = 0\ncomponent Row(count) { Button(\"Go\") { count.toggle() } }\nRow(count: 1)",
            "count was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "state items: [int] = []\ncomponent Row(items) { Button(\"Go\") { items.append(\"bad\") } }\nRow(items: [])",
            "items was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "state items: [int] = [0]\ncomponent Row(items) { Button(\"Go\") { items[0] = \"bad\" } }\nRow(items: [0])",
            "items was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "type RowData { count: int }\nstate row: RowData = [\"count\": 0]\ncomponent Card(row) { Button(\"Go\") { row.count = \"bad\" } }\nCard(row: [\"count\": 0])",
            "row was not given a $binding, so an action cannot change it; pass $slot",
        ),
        (
            "state count: int = 0\nVStack {\n    let count = 1\n    Button(\"Go\") { count = \"bad\" }\n}",
            "count is a let; declare it with var to change it",
        ),
        (
            "state count: int = 0\nstate other: int = 1\nVStack {\n    let count = other + 1\n    Button(\"Go\") { count = \"bad\" }\n}",
            "count is a let; declare it with var to change it",
        ),
        (
            "state x = 0\nstate y = 1\ncomponent Row(p) { Button(\"Go\") { p = 2 } }\nVStack {\n    let x = y + 1\n    Row(p: $x)\n}",
            "unknown state x: binding: takes $slot",
        ),
        (
            "state x = 0\ncomponent Row(p) { Button(\"Go\") { p = 2 } }\nVStack {\n    let x = 1\n    Row(p: $x)\n}",
            "expected a $binding: binding: takes $slot",
        ),
    ] {
        let error = failure(source).to_string();
        assert!(error.contains(expected), "{source}: {error}");
    }

    let module = r#"component Panel() {
    Button("Go") { count = "bad" }
}
component Bound(count) {
    Button("Go") { count = 1 }
}"#;
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.into(), text: module.into() });
    let with_module = |source: &str| {
        compile(source, &Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        })
        .err()
        .expect("expected a compile error")
        .to_string()
    };
    let module_error = with_module("import kit from \"./kit.loom\"\nstate count: int = 0\nkit.Panel()");
    assert!(module_error.contains("unknown state count"), "{module_error}");
    let bound_error = with_module("import kit from \"./kit.loom\"\nstate text: string = \"\"\nkit.Bound(count: $text)");
    assert!(bound_error.contains("expected string, got int"), "{bound_error}");
    let unbound_error = with_module("import kit from \"./kit.loom\"\nstate count: int = 0\nkit.Bound(count: 1)");
    assert!(unbound_error.contains("count was not given a $binding"), "{unbound_error}");
}


#[test]
fn a_method_of_an_imported_constant_is_called() {
    let module = "export let names = [\"Ann\", \"Bob\"]\nexport let title = \"Team\"\nexport let owner = [\"name\": \"Ann\"]\nexport func shout(text) = text.upper()";
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.into(), text: module.into() });
    let result = |value: &str| {
        compile(&format!("import theme from \"./theme.loom\"\nText(str({value}))"), &Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        })
        .err()
        .map_or_else(|| "compiled".into(), |e| e.to_string())
    };
    for value in [
        "theme.names.count()",
        "theme.names.join(\", \")",
        "theme.title.upper()",
        "theme.owner.name.upper().trim()",
        "theme.shout(theme.title)",
    ] {
        assert_eq!(result(value), "compiled", "{value}");
    }
    let unknown = result("theme.names.missing()");
    assert!(unknown.contains("theme.names.missing is not a function theme exports"), "{unknown}");
    let two = result("theme.count()");
    assert!(two.contains("theme.count is not a function theme exports"), "{two}");
}

#[test]
fn a_too_deep_target_in_a_function_names_the_grammar() {
    let error = |statement: &str| {
        let source = format!("state s = [\"a\": [\"b\": 1]]\nfunc bump() {{ {statement} }}\nText(\"x\")");
        compile(&source, &Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        })
        .err()
        .map_or_else(|| "compiled".into(), |e| e.to_string())
    };
    for statement in ["s.a.b = 2", "s.a.b += 2", "s.a.b -= 2", "s.a.b *= 2"] {
        let message = error(statement);
        assert!(message.contains("an assignment target is name"), "{statement}: {message}");
    }
}

#[test]
fn mutable_local_shadowing_typed_state_reports_local_var_error() {
    let cases = [
        ("state flag: string = \"a\"", "var flag = true", "flag.toggle()", "flag"),
        ("state items: int = 0", "var items = [1]", "items.append(2)", "items"),
        ("state items: [string] = []", "var items = [1]", "items.append(2)", "items"),
        ("state items: int = 0", "var items = [1]", "items.remove(at: 0)", "items"),
        ("state items: int = 0", "var items = [1]", "items[0] = 2", "items"),
        ("state items: [string] = []", "var items = [1]", "items[0] = 2", "items"),
        ("state row: int = 0", "var row = [\"on\": false]", "row.on = true", "row"),
        ("type Row { on: string }\nstate row: Row = [\"on\": \"a\"]", "var row = [\"on\": false]", "row.on = true", "row"),
    ];
    for (state_decl, local_decl, mutation, name) in cases {
        for suspension in ["", "await time.sleep(1)\n    "] {
            let source = format!(
                "import time\n{state_decl}\nButton(\"Go\") {{\n    {local_decl}\n    {suspension}{mutation}\n}}"
            );
            let error = failure(&source).to_string();
            let expected = format!("{name} is a local var here; assign it a new value with =");
            assert!(error.contains(&expected), "{source}: {error}");
        }
    }
    let shadowed_param = "state flag: string = \"a\"\ncomponent Row(flag) {\n    Button(\"Go\") {\n        var flag = true\n        flag.toggle()\n    }\n}\nRow(flag: \"x\")";
    let error = failure(shadowed_param).to_string();
    assert!(error.contains("flag is a local var here; assign it a new value with ="), "{error}");
}
