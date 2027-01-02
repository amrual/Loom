#![forbid(unsafe_code)]

use loom_compiler::{Options, Trust, compile, libraries::Libraries};

fn compile_page(source: &str) -> Result<(), String> {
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
    compile(source, &options).map(drop).map_err(|e| e.to_string())
}

const SETUP: &str = "enum Tab { all, unread }\ntype P { id: string, n: int, note: string? }\nstate rows: [P] = []\nstate numbers: [int] = []\nstate tabs: [Tab] = []";

#[test]
fn a_list_joined_to_a_typed_list_is_checked() {
    for (change, message) in [
        (r#"rows = rows + [["id": "a"]]"#, "missing field n on P"),
        (r#"rows += [["id": "a", "n": 1, "m": 2]]"#, "unknown field m on P"),
        (r#"rows = [["id": 1, "n": 1]] + rows"#, "expected string, got int"),
        (r#"rows = rows + rows + [["id": "a"]]"#, "missing field n on P"),
        (r#"numbers += ["x"]"#, "expected int, got string"),
        (r#"tabs = tabs + ["unred"]"#, "expected Tab, got string"),
    ] {
        let error = compile_page(&format!("{SETUP}\nButton(\"go\") {{ {change} }}")).unwrap_err();
        assert!(error.ends_with(message), "{change}: {error}");
    }
}

#[test]
fn a_correct_join_still_compiles() {
    for change in [
        r#"rows = rows + [["id": "a", "n": 1]]"#,
        r#"rows += [["id": "a", "n": 1, "note": "x"]] + rows"#,
        "rows += []",
        "numbers = numbers + numbers + [1]",
        "tabs += [.all]",
    ] {
        compile_page(&format!("{SETUP}\nButton(\"go\") {{ {change} }}")).unwrap();
    }
}

#[test]
fn non_literal_operands_joined_to_a_typed_list_are_checked() {
    let setup = "type P { id: string, n: int, note: string? }\nstate rows: [P] = []\nstate maybeRows: [P]? = nil\nstate names: [string] = []\nstate maybeNames: [string]? = nil\nstate numbers: [int] = []\nstate maybeNumbers: [int]? = nil\n";
    for (change, message) in [
        ("numbers = names + [1]", "expected [int], got [string]"),
        ("numbers = [1] + names", "expected [int], got [string]"),
        ("numbers += names", "expected [int], got [string]"),
        ("numbers = maybeNumbers + [1]", "expected [int], got [int]?"),
        ("maybeNumbers = maybeNames + [1]", "expected [int]?, got [string]?"),
        ("maybeNumbers = names + [1]", "expected [int], got [string]"),
        ("maybeNumbers = maybeNumbers + map(names, s => s)", "expected int, got string"),
        (r#"maybeRows = maybeRows + [["id": "a"]]"#, "missing field n on P"),
        (r#"numbers = filter(names, s => s != "") + [1]"#, "expected [int], got [string]"),
        ("numbers = numbers + map(names, s => s)", "expected int, got string"),
        (r#"rows = rows + (true ? [["id": "a"]] : [])"#, "missing field n on P"),
        (r#"rows = rows + (maybeNames ?? [])"#, "expected [P]?, got [string]?"),
        (r#"rows = names + [["id": "a", "n": 1]]"#, "expected [P], got [string]"),
    ] {
        let error = compile_page(&format!("{setup}Button(\"go\") {{ {change} }}")).unwrap_err();
        assert!(error.ends_with(message), "{change}: {error}");
    }
}

#[test]
fn matching_non_literal_joins_still_compile() {
    let setup = "type P { id: string, n: int }\nstate rows: [P] = []\nstate maybeRows: [P]? = nil\nstate loose = []\nstate numbers: [int] = []\nstate maybeNumbers: [int]? = nil\nstate doubles: [double] = []\n";
    for change in [
        r#"rows = (maybeRows ?? []) + rows"#,
        r#"rows = rows + (true ? [["id": "a", "n": 1]] : [])"#,
        r#"rows = rows + loose"#,
        "doubles = numbers + doubles",
        "maybeNumbers = maybeNumbers + [1]",
        "maybeNumbers += [1]",
        "maybeNumbers = maybeNumbers + maybeNumbers",
        r#"maybeRows = maybeRows + [["id": "a", "n": 1]]"#,
        r#"maybeRows = (maybeRows ?? []) + rows"#,
    ] {
        assert_eq!(compile_page(&format!("{setup}Button(\"go\") {{ {change} }}")), Ok(()), "{change}");
    }
}

#[test]
fn shadowed_map_in_typed_list_join_is_not_treated_as_builtin() {
    let source = "state names: [string] = []\nstate numbers: [int] = []\nButton(\"go\") {\n  let map = (xs, k) => [1]\n  numbers = numbers + map(names, \"id\")\n}";
    assert_eq!(compile_page(source), Ok(()));
}

#[test]
fn a_long_join_compiles() {
    let joins = " + [[id: 1]]".repeat(128);
    let page = format!(
        "type P {{ id: int }}\nstate rows: [P] = []\nButton(\"a\") {{ rows = rows{joins} }}\n"
    );
    let compiled = std::thread::Builder::new().stack_size(16 << 20).spawn(move || compile_page(&page)).unwrap().join().unwrap();
    assert_eq!(compiled, Ok(()));
}
