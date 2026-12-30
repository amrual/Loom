use super::{Symbols, Units};

fn scan(source: &str) -> Symbols {
    let tokens = loom_compiler::SyntaxScan::edited(source, None)
        .map(|(tokens, _)| tokens)
        .unwrap_or_else(|| loom_compiler::language::units::partial(source));
    Symbols::from_tokens(tokens, &Units::new(source))
}

#[test]
fn partial_lexing_keeps_source_calls_on_the_right_state() {
    let source = "state total = 0\nstate q = \"open\nstate rows = [] from db.rows()";
    let lines = loom_compiler::language::units::partial(source);
    let lines: std::collections::BTreeSet<_> = lines.iter().map(|token| token.loc.line).collect();
    assert_eq!(lines, [1, 2, 3].into());
    let symbols = scan(source);
    let total = symbols.states.iter().find(|s| s.name == "total").unwrap();
    assert!(total.call.is_none());
}

#[test]
fn shadowed_bindings_are_separate_locals() {
    let symbols = scan(
        r#"state title: int = 1
component Badge(title: string) {
    VStack {
        Text(title + "/before")
        VStack {
            let title =
                title + "/initializer"
            Text(title + "/inside")
        }
        Text(title + "/after")
    }
}
VStack {
    Badge(title: "parameter")
    VStack {
        let title = title + 1
        Text(title)
    }
    Text(str(title))
}"#,
    );
    let names: Vec<_> = symbols.locals.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["title", "title", "title"]);
}

#[test]
fn identifiers_in_defaults_are_not_parameters() {
    let symbols = scan(
        r#"state title: int = 1
component Badge(label: int = max(0, title), suffix) {
    Text(str(title))
}"#,
    );
    let names: Vec<_> = symbols.locals.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["label", "suffix"]);
}

#[test]
fn open_scope_reaches_the_last_utf16_unit() {
    let source = r#"state entries: [string] = ["A"]
async func refresh(seed: int) {
    for entry, position in entries {
        let label = str(position)
        emit inside(label)
    }
    emit outside(seed)
}
VStack {
    let outer = "A"
    HStack {
        let inner = outer
        Text(insideView)
    }
    Text(afterSibling)
}
VStack {
    let unfinished = "B"
    Text(atEnd)"#;
    let symbols = scan(source);
    let local = symbols
        .locals
        .iter()
        .find(|l| l.name == "unfinished")
        .unwrap();
    assert_eq!(local.scope.end, source.encode_utf16().count());
}

#[test]
fn declaration_shapes_include_nested_defaults() {
    let symbols = scan(
        r#"type Row {
    id: string,
    meta: [string: int]?
}
enum Status { idle, busy }
state items: [Row] = []
func helper(a: [string], b: int?) -> string {
    return "ok"
}
component Badge(label: string, config: [string: any] = ["n": fn(1, 2), "k": [3, 4]], active: bool = true) {
    VStack {
        Text(label).onTap {
            let tapped = active
        }
    }
}
VStack {
    Badge(label: "hi")
}"#,
    );
    let row = &symbols.types["Row"];
    assert_eq!(
        row,
        &[
            ("id".into(), "string".into()),
            ("meta".into(), "[string: int]?".into())
        ]
    );
    assert_eq!(symbols.enums["Status"], ["idle", "busy"]);
    assert_eq!(symbols.functions.len(), 1);
    let function = &symbols.functions[0];
    assert_eq!(function.name, "helper");
    assert_eq!(
        function
            .parameters
            .iter()
            .map(|p| p.ty.as_deref())
            .collect::<Vec<_>>(),
        [Some("[string]"), Some("int?")]
    );
    assert_eq!(function.returns.as_deref(), Some("string"));
    assert_eq!(symbols.components.len(), 1);
    let badge = &symbols.components[0];
    assert_eq!(badge.name, "Badge");
    let parameters: Vec<_> = badge
        .parameters
        .iter()
        .map(|p| (p.name.as_str(), p.ty.as_deref(), p.default.as_deref()))
        .collect();
    assert_eq!(
        parameters,
        [
            ("label", Some("string"), None),
            (
                "config",
                Some("[string: any]"),
                Some(r#"["n": fn(1, 2), "k": [3, 4]]"#)
            ),
            ("active", Some("bool"), Some("true")),
        ]
    );
}
