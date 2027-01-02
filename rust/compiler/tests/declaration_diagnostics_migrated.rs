#![forbid(unsafe_code)]

use loom_compiler::{CompileError, Compiled, Options, Trust, compile, libraries::Libraries};

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    let libraries = Libraries::standard();
    compile(
        source,
        &Options {
            trust: Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: true,
            pixels: false,
        },
    )
}

fn diagnostic(source: &str) -> CompileError {
    compiled(source).err().unwrap_or_else(|| panic!("expected compile diagnostic: {source}"))
}

#[test]
fn duplicate_assets_and_shaders_report_the_declaration() {
    for declaration in ["voxels a(1)", "pixels a(1)", "shader a \"\"\"\nx\n\"\"\""] {
        let source = format!("{declaration}\n{declaration}\nText(\"x\")");
        let failure = diagnostic(&source);
        assert_eq!(failure.line as usize, declaration.lines().count() + 1, "{declaration}: {failure}");
        assert_eq!(failure.column, 8, "{declaration}");
    }
}

#[test]
fn an_action_function_value_in_an_action_asks_for_await() {
    for body in ["seen += 1", "await time.sleep(1)"] {
        let source = format!("import time\nstate seen = 0\nstate n = 0\nfunc pick() {{\n    {body}\n    return 1\n}}\nButton(\"x\") {{\n    let r = pick()\n    n = r\n}}");
        let message = diagnostic(&source).message;
        assert!(message.ends_with("call it with `await`"), "{source}: {message}");
        compiled(&source.replace("= pick()", "= await pick()")).unwrap();
    }
}

#[test]
fn action_function_syntax_error_reports_its_own_location() {
    let source = r#"state n = 0
state items = [["id": 1, "n": 1]]
func bump() {
    n += 1
    if n > 3 { n = 0 }
    items[0].n == 1
}
Button("x") { bump() }"#;
    let failure = diagnostic(source);
    assert_eq!((failure.line, failure.column), (6, 16));
}

#[test]
fn nested_action_function_syntax_error_reports_its_own_line() {
    let source = r#"state n = 0
func bump(k) {
    if k > 0 {
        for i in range(k) {
            n = n + (i *
        }
    }
}
Button("x") { bump(2) }"#;
    assert_eq!(diagnostic(source).line, 6);
}

#[test]
fn pure_and_expression_function_errors_point_inside_body() {
    assert_eq!(diagnostic("func f(x) {\n    let a = x + 1\n    return a +\n}\nText(\"\\(f(1))\")").line, 4);
    assert_eq!(diagnostic("func f(x) { x + }\nText(\"\\(f(1))\")").column, 17);
    assert_eq!(
        diagnostic("state n = 0\nfunc f() {\n    let a = 1\n    n = a\n    n = (\n}\nButton(\"x\") { f() }").line,
        6
    );
    assert!(compiled("func f(x) { x + 1 }\nfunc g(x) {\n    let y = x * 2\n    return y\n}\nText(\"\\(f(1)) \\(g(2))\")").is_ok());
}

#[test]
fn interpolated_event_names_and_titles_are_errors() {
    for word in ["emit", "send"] {
        let source = format!(r#"state id = 1
Button("Open") {{ {word}("open-\(id)", id) }}"#);
        let failure = diagnostic(&source);
        assert_eq!((failure.line, failure.column), (2, 23), "{word}: {failure}");
        assert!(failure.message.contains("needs an event name as a string literal"), "{failure}");
    }
    let failure = diagnostic(r#"state unread = 3
title "Chats \(unread)"
Text("")"#);
    assert_eq!(failure.line, 2);
    assert_eq!(failure.message, r"title is plain text and cannot hold \(…)");
    assert!(compiled(r#"title "Chats"
Button("Open") { emit("open", "id-\(1)") }"#).is_ok());
}

#[test]
fn typed_record_presence_diagnostics_are_deterministic() {
    let source = |fields: &str| format!(r#"type Reading {{ zeta: int, b: int?, alpha: int, kept: int }}
state reading: Reading = [{fields}]
Text("sample")"#);
    for fields in [r#""kept": 1, "alpha": 2, "zeta": 3, "b": 4"#, r#""kept": 1, "alpha": 2, "zeta": 3"#] {
        assert!(compiled(&source(fields)).is_ok(), "{fields}");
    }
    let missing = diagnostic(&source(r#""kept": 1"#));
    assert_eq!(missing.message, "missing field alpha on Reading");
    assert_eq!(missing.line, 2);
    for (fields, message) in [
        (r#""kept": 1, "alpha": 2"#, "missing field zeta on Reading"),
        (r#""kept": 1, "typo": 4"#, "unknown field typo on Reading"),
        (r#""kept": 1, "kept": 4"#, "duplicate field kept on Reading"),
        (r#""kept": "four""#, "expected int, got string"),
    ] {
        assert_eq!(diagnostic(&source(fields)).message, message, "{fields}");
    }
}

#[test]
fn typed_record_spread_checks_required_literal_fields() {
    let failure = diagnostic(r#"type User { name: string, age: int }
state u: User = [...["name": "Ada"], "name": "Grace"]
Text("\(u.age)")"#);
    assert_eq!(failure.message, "missing field age on User");
    assert!(compiled(r#"type User { name: string, age: int }
state u: User = [...["name": "Ada"], "age": 36]
Text("\(u.age)")"#).is_ok());
}

#[test]
fn typed_dictionary_spread_checks_entries_and_leading_literals() {
    let source = |value: &str| format!(r#"state scores: [string: int] = ["ann": 1]
on add() {{ scores = {value} }}
Text("")"#);
    for value in [r#"["bob": 2, ...scores]"#, r#"[...scores, "bob": 2]"#] {
        assert!(compiled(&source(value)).is_ok(), "{value}");
    }
    assert_eq!(diagnostic(&source(r#"[...scores, "bob": "two"]"#)).message, "expected int, got string");
    let record = r#"type Pair { ann: int, bob: int }
state pair: Pair = ["ann": 1, "bob": 2]
"#;
    assert!(compiled(&format!("{record}{}", source(r#"[...pair, "cat": 3]"#))).is_ok());
}

#[test]
fn typed_dictionary_spread_and_merge_check_keys() {
    let source = |value: &str| {
        format!(
            "state scores: [int: int] = [:]\nstate other: [int: int] = [:]\non add() {{ scores = {value} }}\nText(\"\")"
        )
    };
    for value in [
        r#"[...scores, "bob": 2]"#,
        r#"["bob": 2, ...scores]"#,
        r#"mergeRecord(scores, ["bob": 2])"#,
    ] {
        assert_eq!(diagnostic(&source(value)).message, "expected int, got string", "{value}");
    }
    assert_eq!(
        diagnostic(r#"state scores: [int: int] = mergeRecord(["a": 1], ["b": 2])
Text("")"#)
        .message,
        "expected int, got string"
    );
    assert_eq!(
        diagnostic(
            "enum Key { a, b }\nstate scores: [Key: int] = [:]\non add() { scores = [...scores, \"a\": 1] }\nText(\"\")"
        )
        .message,
        "expected Key, got string"
    );
    assert_eq!(
        diagnostic(
            "type Pair { ann: int, bob: int }\nstate pair: Pair = [\"ann\": 1, \"bob\": 2]\nstate scores: [int: int] = [:]\non add() { scores = [...pair, \"cat\": 3] }\nText(\"\")"
        )
        .message,
        "expected [int: int], got Pair"
    );
    assert!(compiled(&source("mergeRecord(scores, other)")).is_ok());
    assert!(compiled(&source("mergeRecord(scores, [:])")).is_ok());
}

#[test]
fn a_local_merge_record_closure_takes_its_own_arguments() {
    let source = |assignment: &str| format!(r#"type Score {{ total: int }}
state score: Score = ["total": 0]
state scores: [string: int] = [:]
Button("Add") {{
    let mergeRecord = (a, b) => ["total": a + b]
    {assignment}
}}"#);
    for target in ["score", "scores"] {
        compiled(&source(&format!("{target} = mergeRecord(1, 2)"))).unwrap();
    }
    assert_eq!(
        diagnostic(&source("scores = mergeRecord(1)")).message,
        "wrong number of closure arguments for mergeRecord"
    );
    assert_eq!(
        diagnostic(&source(r#"scores = [...scores, "bob": "two"]"#)).message,
        "expected int, got string"
    );
}

#[test]
fn a_local_number_does_not_replace_the_merge_record_builtin() {
    let source = r#"state scores: [string: int] = [:]
Button("Add") {
    let mergeRecord = 1
    scores = mergeRecord(scores, ["bob": "two"])
}"#;
    assert_eq!(diagnostic(source).message, "expected int, got string");
}

#[test]
fn a_rejected_name_is_reported_at_the_name() {
    let many = (0..17).map(|i| format!("p{i}")).collect::<Vec<_>>().join(", ");
    for (source, line, column, message) in [
        ("meta icon = \"a\"\nmeta icon = \"b\"\nText(\"\")", 2, 6, "duplicate meta icon"),
        ("meta requires = \"a\"\nText(\"\")", 1, 6, "meta requires is written by the compiler"),
        ("type Row { id: int }\ntype Row { id: int }\nText(\"\")", 2, 6, "duplicate type Row"),
        ("enum Tab { all }\nenum Tab { all }\nText(\"\")", 2, 6, "duplicate type Tab"),
        ("component Row(title, title) { Text(title) }\nText(\"\")", 1, 22, "duplicate parameter title"),
        ("func sum(a, a) = a\nText(\"\")", 1, 13, "duplicate parameter a"),
        ("on save(item, item) { }\nText(\"\")", 1, 15, "duplicate parameter item"),
        ("exclusive on refresh(a, b, a) { }\nText(\"\")", 1, 28, "duplicate parameter a"),
        ("func same<T, T>(a: T) -> T = a\nText(\"\")", 1, 14, "invalid type parameter T"),
        ("on openingMeta { }\nText(\"\")", 1, 4, "on openingMeta is written by the compiler"),
        ("state shape = .box(size: 1, size: 2)\nText(\"\")", 1, 29, "duplicate argument size"),
        (&format!("func sum({many}) = p0\nText(\"\")"), 1, 6, "func sum takes at most 16 parameters"),
    ] {
        let failure = diagnostic(source);
        assert!(failure.message.starts_with(message), "{source}: {failure}");
        assert_eq!((failure.line, failure.column), (line, column), "{source}: {failure}");
    }
}

#[test]
fn one_name_for_the_item_and_index_of_a_loop_is_a_warning_at_the_second_name() {
    let loops = |names: &str| {
        [
            (format!("for {names} in [1, 2] {{ Text(str(x)) }}"), 1),
            (format!("inline for {names} in [1, 2] {{ Text(str(x)) }}"), 1),
            (format!("state n = 0\nButton(\"b\") {{\n    for {names} in [1, 2] {{ n += x }}\n}}"), 3),
        ]
    };
    let warnings = |source: &str| {
        let found = compiled(source).unwrap().warnings;
        found.into_iter().filter(|w| w.lint() == Some("loop-names")).collect::<Vec<_>>()
    };
    let drawn = |source: &str| format!("{:?}", compiled(source).unwrap().document.encoded());
    for ((source, line), (other, _)) in loops("x, x").into_iter().zip(loops("y, x")) {
        let found = warnings(&source);
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        let column = source.lines().nth(line - 1).unwrap().find("x, x").unwrap() + 4;
        assert_eq!((found[0].line as usize, found[0].column as usize), (line, column), "{source}");
        assert_eq!(drawn(&source), drawn(&other), "{source}");
        assert!(warnings(&other).is_empty(), "{other}");
    }
    for (source, _) in loops("_, _") {
        let source = source.replace("str(x)", "\"a\"").replace("n += x", "n += 1");
        assert!(warnings(&source).is_empty(), "{source}");
    }
}

#[test]
fn a_ternary_with_nil_or_optional_list_coalesces_into_a_typed_list() {
    let source = |expr: &str| {
        format!(
            "state flag: bool = true\nstate maybe: [int]? = nil\nstate items: [int] = []\nButton(\"x\") {{\n    items = {expr}\n}}"
        )
    };
    compiled(&source("(flag ? [1, 2] : nil) ?? [3]")).unwrap();
    compiled(&source("(flag ? nil : [1, 2]) ?? [3]")).unwrap();
    compiled(&source("(flag ? maybe : [1, 2]) ?? [3]")).unwrap();
    compiled(&source("(flag ? (flag ? [1] : nil) : nil) ?? [2]")).unwrap();
    assert_eq!(diagnostic(&source("(flag ? [\"bad\"] : nil) ?? [3]")).message, "expected int, got string");
    assert_eq!(diagnostic(&source("(flag ? [1, 2] : \"bad\") ?? [3]")).message, "expected [int], got string");
    assert_eq!(diagnostic(&source("(flag ? [1, 2] : nil) ?? [\"bad\"]")).message, "expected int, got string");
}

#[test]
fn bare_return_in_a_typed_action_function_checks_the_return_type() {
    let rejected = diagnostic(
        "state n = 0\nasync func pick(flag: bool) -> int {\n    if flag {\n        return\n    }\n    return 1\n}\nButton(\"x\") {\n    let r = await pick(true)\n    n = r\n}",
    );
    assert_eq!(rejected.message, "expected int, got nil");
    assert_eq!(rejected.line, 4);
    let sync_rejected = diagnostic(
        "state n = 0\nfunc pick() -> int {\n    n += 1\n    if n == 1 {\n        return\n    }\n    return 2\n}\nButton(\"x\") {\n    let r = await pick()\n    n = r\n}",
    );
    assert_eq!(sync_rejected.message, "expected int, got nil");
    assert_eq!(sync_rejected.line, 5);
    let optional = "state n = 0\nasync func pick(flag: bool) -> int? {\n    if flag {\n        return\n    }\n    return 1\n}\nButton(\"x\") {\n    let r = await pick(true)\n    n = r ?? 0\n}";
    assert!(compiled(optional).is_ok());
    let untyped = "state n = 0\nasync func pick(flag: bool) {\n    if flag {\n        return\n    }\n    n = 1\n}\nButton(\"x\") { await pick(true) }";
    assert!(compiled(untyped).is_ok());
    let in_timer = "state n = 0\nasync func pick() -> int {\n    after(1) {\n        if n == 0 {\n            return\n        }\n        n = 2\n    }\n    return 1\n}\nButton(\"x\") {\n    let r = await pick()\n    n = r\n}";
    assert!(compiled(in_timer).is_ok());
}
