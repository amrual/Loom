#![forbid(unsafe_code)]

use loom_compiler::libraries::Libraries;
use loom_compiler::{Options, Trust, compile};

fn refusal(source: &str) -> Option<String> {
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
    compile(source, &options).err().map(|error| error.to_string())
}

fn expect(cases: &[(&str, &str)]) {
    for (source, message) in cases {
        assert_eq!(refusal(source).as_deref(), Some(*message), "{source}");
    }
}

fn accept(sources: &[&str]) {
    for source in sources {
        assert_eq!(refusal(source), None, "{source}");
    }
}

#[test]
fn an_unknown_type_names_the_type_to_write() {
    expect(&[
        ("state n: String = \"a\"\nText(n)", "1:7: unknown type String: write string"),
        ("state n: boolean = true\nText(\"a\")", "1:7: unknown type boolean: write bool"),
        ("state n: integer = 1\nText(\"a\")", "1:7: unknown type integer: write int"),
        ("state n: float = 1\nText(\"a\")", "1:7: unknown type float: write double"),
        (
            "state n: array = []\nText(\"a\")",
            "1:7: unknown type array: write the type of one item in brackets, as in [string]",
        ),
        (
            "type Row { id: string }\nstate rows: [Rwo] = []\nText(\"a\")",
            "2:7: unknown type Rwo (did you mean Row?)",
        ),
        ("state n: Ticket = nil\nText(\"a\")", "1:7: unknown type Ticket"),
    ]);
    accept(&["type float { a: int }\nstate n: float? = nil\nText(\"a\")"]);
}

#[test]
fn an_unknown_field_names_the_near_field() {
    let row = "type Row { id: string, title: string }\nstate rows: [Row] = []\n";
    for (page, message) in [
        ("List { for r in rows key r.id { Text(r.titel) } }", "3:40: unknown field titel on Row (did you mean title?)"),
        (
            "Button(\"b\") { rows[0].titel = \"b\" }",
            "3:15: unknown field titel on Row (did you mean title?)",
        ),
        (
            "state r: Row = [\"id\": \"a\", \"titel\": \"b\"]\nText(r.title)",
            "3:7: unknown field titel on Row (did you mean title?)",
        ),
        ("List { for r in rows key r.id { Text(r.price) } }", "3:40: unknown field price on Row"),
    ] {
        assert_eq!(refusal(&format!("{row}{page}")).as_deref(), Some(message), "{page}");
    }
}

#[test]
fn the_length_of_a_list_or_a_text_is_its_count() {
    expect(&[
        ("state xs: [int] = [1, 2]\nText(\"\\(xs.length)\")", "2:12: unknown field length on [int]: write count"),
        ("state xs: [int] = [1, 2]\nif xs.size > 0 { Text(\"a\") }", "2:7: unknown field size on [int]: write count"),
        ("state t: string = \"a\"\nText(\"\\(t.length)\")", "2:11: unknown field length on string: write count"),
        ("state t: string = \"a\"\nif t.empty { Text(\"a\") }", "2:6: unknown field empty on string (did you mean isEmpty?)"),
        ("state n: int = 1\nText(\"\\(n.length)\")", "2:11: unknown field length on int"),
    ]);
    accept(&["type Box { size: int }\nstate b: Box = [\"size\": 1]\nText(\"\\(b.size)\")"]);
}

#[test]
fn an_unknown_enum_case_names_the_near_case() {
    let mode = "enum Mode { compact, regular }\nstate m: Mode = .compact\n";
    for (page, message) in [
        ("if m == Mode.regluar { Text(\"a\") }", "3:14: unknown case regluar on Mode (did you mean regular?)"),
        ("if m == .regluar { Text(\"a\") }", "3:9: unknown case regluar on Mode (did you mean regular?)"),
        ("Button(\"b\") { m = .compat }", "3:15: unknown case compat on Mode (did you mean compact?)"),
        ("if m == .closed { Text(\"a\") }", "3:9: unknown case closed on Mode"),
    ] {
        assert_eq!(refusal(&format!("{mode}{page}")).as_deref(), Some(message), "{page}");
    }
}

#[test]
fn an_unknown_span_modifier_names_the_near_modifier() {
    expect(&[
        ("Text { Span(\"a\").bodl() }", "1:18: Span has no modifier .bodl (did you mean .bold?)"),
        ("Text { Span(\"a\").underlined() }", "1:18: Span has no modifier .underlined (did you mean .underline?)"),
        ("Text { Span(\"a\").foregroundColor(.red) }", "1:18: Span has no modifier .foregroundColor (did you mean .color?)"),
        ("Text { Span(\"a\").padding(2) }", "1:18: Span has no modifier .padding"),
    ]);
    accept(&["Text { Span(\"a\").bold().underline().color(.red) }"]);
}

#[test]
fn an_unknown_action_names_the_near_action_function() {
    let page = "state n = 0\nfunc increase(by) { n += by }\n";
    for (action, message) in [
        ("incraese(2)", "3:15: unknown function incraese (did you mean increase?)"),
        ("emmit(\"x\")", "3:15: unknown function emmit (did you mean emit?)"),
        ("refresh()", "3:15: unknown function refresh"),
    ] {
        let source = format!("{page}Button(\"b\") {{ {action} }}");
        assert_eq!(refusal(&source).as_deref(), Some(message), "{action}");
    }
    accept(&["state n = 0\nfunc increase(by) { n += by }\nButton(\"b\") { increase(2) }"]);
}

#[test]
fn an_assignment_sign_that_loom_has_not_names_the_assignment_to_write() {
    for (action, message) in [
        ("n /= 2", "2:17: there is no /=: write n = n / 2"),
        ("n %= 2", "2:17: there is no %=: write n = n % 2"),
        ("n ??= 2", "2:17: there is no ??=: write n = n ?? 2"),
        ("n =+ 1", "2:18: write += instead of =+"),
        ("n =* 2", "2:18: write *= instead of =*"),
        ("let x =+ 1", "2:22: expected an expression"),
    ] {
        let source = format!("state n = 1\nButton(\"b\") {{ {action} }}");
        assert_eq!(refusal(&source).as_deref(), Some(message), "{action}");
    }
    let row = "type Row { total: int }\nstate rows: [Row] = []\nstate sum = 1\n";
    for (action, message) in [
        ("sum /= rows.count", "there is no /=: write sum = sum / rows.count"),
        ("sum %= sum + 1", "there is no %=: write sum = sum % (...)"),
        ("rows[0].total /= 2", "there is no /=: write rows[0].total = rows[0].total / 2"),
        ("rows[0].total =+ 2", "write += instead of =+"),
        ("let x: int =+ 1", "expected an expression"),
    ] {
        let found = refusal(&format!("{row}Button(\"b\") {{ {action} }}")).unwrap();
        assert_eq!(found.split_once(": ").unwrap().1, message, "{action}");
    }
    accept(&["state n = 1\nButton(\"b\") { n =-1 }", "state n = 1\nButton(\"b\") { n = n / 2 }"]);
}

#[test]
fn an_unknown_list_change_names_the_change_to_write() {
    let takes = "xs takes = value, += value, -= value, *= value, .toggle(), .append(value) or .remove(at: index)";
    for (method, end) in [
        ("push", " (did you mean .append?)"),
        ("apend", " (did you mean .append?)"),
        ("removeAt", " (did you mean .remove?)"),
        ("toggel", " (did you mean .toggle?)"),
        ("removeAll", "; to empty a list write xs = []"),
        ("sort", ""),
    ] {
        let found = refusal(&format!("state xs = [1]\nButton(\"b\") {{ xs.{method}(0) }}")).unwrap();
        let (_, message) = found.split_once(" unknown ").unwrap();
        assert_eq!(message, format!("mutation .{method}(): {takes}{end}"));
    }
    let rows = "type Row { tags: [string] }\nstate rows: [Row] = []\n";
    let found = refusal(&format!("{rows}Button(\"b\") {{ rows[0].tags.clear() }}")).unwrap();
    assert!(found.ends_with("; to empty a list write rows[0].tags = []"), "{found}");
}

#[test]
fn a_comma_between_the_views_of_a_block_is_named() {
    let message = "a block takes no comma between its lines: remove this comma";
    for (source, place) in [
        ("VStack { Text(\"a\"), Text(\"b\") }", "1:19"),
        ("VStack {\n    Text(\"a\").bold(),\n    Text(\"b\")\n}", "2:21"),
        ("state n = 1\nButton(\"b\") { n = 2, n = 3 }", "2:20"),
    ] {
        assert_eq!(refusal(source), Some(format!("{place}: {message}")), "{source}");
    }
    expect(&[
        ("enum Mode { a,, b }\nText(\"a\")", "1:15: expected identifier"),
        ("VStack { Text(\"a\")., Text(\"b\") }", "1:19: expected identifier"),
    ]);
    accept(&["VStack { Text(\"a\") Text(\"b\") }", "enum Mode { a, b }\nText(\"a\")"]);
}

#[test]
fn a_list_type_of_another_language_names_the_loom_type() {
    expect(&[
        (
            "state n: string[] = []\nText(\"a\")",
            "1:16: a list type has its brackets outside: write [string] instead of string[]",
        ),
        ("state n: Array<string> = []\nText(\"a\")", "1:15: write [string] instead of Array<string>"),
        (
            "state n: Map<string, int> = [:]\nText(\"a\")",
            "1:13: write [string: int] instead of Map<string, int>",
        ),
        ("type Row { tag: Optional<string> }\nText(\"a\")", "1:25: write string? instead of Optional<string>"),
        (
            "component Card(tags: string[]) { Text(\"a\") }\nCard(tags: [])",
            "1:28: a list type has its brackets outside: write [string] instead of string[]",
        ),
    ]);
    for (written, message) in [
        ("int[]", "a list type has its brackets outside: write [int] instead of int[]"),
        ("Row[]?", "a list type has its brackets outside: write [Row]? instead of Row[]?"),
        ("String[][]", "a list type has its brackets outside: write [[string]] instead of String[][]"),
        ("[int][]", "a list type has its brackets outside: write [[int]] instead of [int][]"),
        ("Array<Row>", "write [Row] instead of Array<Row>"),
        ("Array<Array<Int>>", "write [[int]] instead of Array<Array<Int>>"),
        ("Map<string, Row[]>", "write [string: [Row]] instead of Map<string, Row[]>"),
        ("Optional<Row>", "write Row? instead of Optional<Row>"),
    ] {
        let source = format!("type Row {{ id: string }}\nstate n: {written} = nil\nText(\"a\")");
        let found = refusal(&source).unwrap();
        assert_eq!(found.split_once(": ").unwrap().1, message, "{written}");
    }
    accept(&["state n: [string] = []\nText(\"a\")", "state n: [string: int] = [:]\nText(\"a\")"]);
}

#[test]
fn a_comment_with_dashes_names_the_comment_sign() {
    expect(&[
        ("-- the title\nText(\"a\")", "1:1: a comment starts with //, not --"),
        ("state n = 1\nButton(\"b\") {\n    n = 2\n    n--\n}", "4:6: there is no --: write -= 1"),
    ]);
    accept(&["// the title\nText(\"a\")"]);
}

#[test]
fn a_loop_of_another_language_names_the_loom_loop() {
    let loops = |head: &str| format!("state rows = [1]\nstate n = 3\nVStack {{ {head} {{ Text(\"a\") }} }}");
    for (head, message) in [
        ("for row of rows", "3:18: write for row in rows instead of for row of rows"),
        ("for row of range(n) key row", "3:18: write for row in range(n) instead of for row of range(n)"),
        ("for row of rows id row.id", "3:18: write for row in rows instead of for row of rows"),
        ("for i in 0..<5", "3:20: write range(5) instead of 0..<5"),
        ("for i in 0..n", "3:20: write range(n) instead of 0..n"),
        ("for i in 1...5", "3:20: write range(1, 6) instead of 1...5"),
        ("for i in 0..=rows.count", "3:20: write range(rows.count + 1) instead of 0..=rows.count"),
        ("for i in n..<count(rows) key i", "3:20: write range(n, count(rows)) instead of n..<count(rows)"),
    ] {
        assert_eq!(refusal(&loops(head)).as_deref(), Some(message), "{head}");
    }
    accept(&[
        &loops("for row in rows key row"),
        &loops("for i in range(5) key i"),
        &loops("for i in range(1, 6) key i"),
        &loops("for i in range(n, count(rows)) key i"),
        &loops("for i in range(count(rows) + 1) key i"),
    ]);
}

#[test]
fn a_function_result_after_a_colon_names_the_arrow() {
    expect(&[
        ("func two(): int { return 2 }\nText(\"a\")", "1:11: write -> int instead of : int"),
        ("func two(n: int): String[] { return [] }\nText(\"a\")", "1:17: write -> [string] instead of : String[]"),
        ("func two(): Void { }\nText(\"a\")", "1:11: expected '='"),
    ]);
    accept(&["func two() -> int = 2\nText(\"a\")"]);
}

#[test]
fn a_type_declaration_of_another_language_names_the_loom_declaration() {
    let comma = "a type has a comma between its fields: write";
    for (declared, message) in [
        ("type Row { id: string; title: string }", format!("1:24: {comma} , instead of ;")),
        ("type Row {\n    id: string\n    title: string\n}", format!("3:5: {comma} , before title")),
        ("type Row {\n    id: string;\n    title: string;\n}", format!("3:5: {comma} , instead of ;")),
        ("type Row = { id: string }", "1:10: a type takes no =: write type Row { ... }".into()),
        ("type Row { id?: string }", "1:14: write id: string? instead of id?: string".into()),
        ("type Row { n: int, tags?: String[] }", "1:24: write tags: [string]? instead of tags?: String[]".into()),
    ] {
        assert_eq!(refusal(&format!("{declared}\nText(\"a\")")), Some(message), "{declared}");
    }
    expect(&[("enum Mode { a b }\nText(\"a\")", "1:15: expected ',' or '}'")]);
    accept(&["type Row {\n    id: string,\n    tags: [string]?,\n}\nText(\"a\")"]);
}

#[test]
fn a_record_in_braces_names_the_square_brackets() {
    let page = |value: &str| {
        format!("type Row {{ id: string, n: int }}\nstate rows: [Row] = []\nButton(\"b\") {{ rows.append({value}) }}")
    };
    let message = "a record has square brackets: write";
    for (value, end) in [
        ("{ id: \"a\", n: 1 }", "[id: ...] instead of { id: ... }"),
        ("{ \"n\": 1, \"id\": \"a\" }", "[\"n\": ...] instead of { \"n\": ... }"),
    ] {
        assert_eq!(refusal(&page(value)), Some(format!("3:27: {message} {end}")), "{value}");
    }
    accept(&[&page("[id: \"a\", n: 1]"), &page("[\"n\": 1, \"id\": \"a\"]")]);
}

#[test]
fn an_argument_with_an_equals_sign_names_the_colon() {
    let message = "an argument has a colon after its name: write";
    for (source, found) in [
        ("Text(\"a\").frame(width = 10)", format!("1:23: {message} width: instead of width =")),
        ("VStack(spacing = 8) { Text(\"a\") }", format!("1:16: {message} spacing: instead of spacing =")),
    ] {
        assert_eq!(refusal(source), Some(found), "{source}");
    }
    expect(&[
        ("state on = 1\nText(\"a\").opacity(on = 1)", "2:22: expected ',' or ')'"),
        ("Text(max(a = 1, 2))", "1:12: expected ',' or ')'"),
    ]);
    accept(&["Text(\"a\").frame(width: 10)", "VStack(spacing: 8) { Text(\"a\") }"]);
}

#[test]
fn a_first_value_after_a_colon_names_the_equals_sign() {
    let message = "a type follows : and a value follows =: write";
    for (source, found) in [
        ("state n: 1\nText(\"a\")", format!("1:10: {message} state n = 1")),
        ("let name: \"Ann\"\nText(name)", format!("1:11: {message} let name = \"Ann\"")),
    ] {
        assert_eq!(refusal(source), Some(found), "{source}");
    }
    accept(&["state n = 1\nText(\"a\")", "state n: int = 1\nText(\"a\")"]);
}

#[test]
fn includes_names_contains() {
    expect(&[("state xs = [1]\nText(xs.includes(1))", "2:6: unknown function includes on xs; write xs.contains(…)")]);
    accept(&["state xs = [1]\nText(xs.contains(1))"]);
}

#[test]
fn upper_case_names_upper() {
    expect(&[("state s = \"a\"\nText(s.toUpperCase())", "2:6: unknown function toUpperCase on s; write s.upper()")]);
    accept(&["state s = \"a\"\nText(s.upper())"]);
}

#[test]
fn lower_case_names_lower() {
    expect(&[("state s = \"A\"\nText(s.toLowerCase())", "2:6: unknown function toLowerCase on s; write s.lower()")]);
    accept(&["state s = \"A\"\nText(s.lower())"]);
}

#[test]
fn to_string_names_str() {
    expect(&[("state n = 1\nText(n.toString())", "2:6: unknown function toString on n; write n.str()")]);
    accept(&["state n = 1\nText(n.str())"]);
}

#[test]
fn column_names_the_vertical_stack() {
    expect(&[("Column { Text(\"a\") }", "1:1: unknown view Column; write VStack for a column")]);
    accept(&["VStack { Text(\"a\") }", "component Column() { Text(\"a\") }\nColumn()"]);
}

#[test]
fn row_names_the_horizontal_stack() {
    expect(&[("Row { Text(\"a\") }", "1:1: unknown view Row; write HStack for a row")]);
    accept(&["HStack { Text(\"a\") }", "component Row() { Text(\"a\") }\nRow()"]);
}

#[test]
fn row_suggests_the_pages_rows_component_before_hstack() {
    expect(&[("component Rows() { Text(\"a\") }\nRow()", "2:1: unknown view Row (did you mean Rows?)")]);
}

#[test]
fn column_suggests_the_pages_columns_component_before_vstack() {
    expect(&[(
        "component Columns() { Text(\"a\") }\nColumn()",
        "2:1: unknown view Column (did you mean Columns?)",
    )]);
}

#[test]
fn box_names_the_layered_stack() {
    expect(&[("Box { Text(\"a\") }", "1:1: unknown view Box; write ZStack to layer views")]);
    accept(&["ZStack { Text(\"a\") }", "component Box() { Text(\"a\") }\nBox()"]);
}

#[test]
fn alpha_names_opacity() {
    expect(&[("Text(\"a\").alpha(0.5)", "1:11: unknown modifier .alpha: write .opacity(0.5) for half opacity")]);
    accept(&["Text(\"a\").opacity(0.5)"]);
}

#[test]
fn a_comment_after_a_view_is_not_a_decrement() {
    expect(&[("Text(\"a\") -- title", "1:11: a comment starts with //, not --")]);
    accept(&["Text(\"a\") // title"]);
}

#[test]
fn a_built_in_view_one_letter_away_wins_over_a_component_two_letters_away() {
    expect(&[
        ("component Buttons() { Text(\"a\") }\nButon(\"b\") { }", "2:1: unknown view Buton (did you mean Button?)"),
        ("component Sliders() { Text(\"a\") }\nSlder(\"b\")", "2:1: unknown view Slder (did you mean Slider?)"),
        ("component Toggles() { Text(\"a\") }\nTogle()", "2:1: unknown view Togle (did you mean Toggle?)"),
        ("component Spacers() { Text(\"a\") }\nSpacr()", "2:1: unknown view Spacr (did you mean Spacer?)"),
        ("component TextFields() { Text(\"a\") }\nTextFild()", "2:1: unknown view TextFild (did you mean TextField?)"),
        ("component VStacks() { Text(\"a\") }\nVStak()", "2:1: unknown view VStak (did you mean VStack?)"),
    ]);
}

#[test]
fn equally_close_view_names_keep_the_alphabetical_tiebreaker() {
    expect(&[("component Buxton() { Text(\"a\") }\nButon()", "2:1: unknown view Buton (did you mean Button?)")]);
}

#[test]
fn spelling_hints_slice_non_ascii_lines_accurately() {
    assert_eq!(
        refusal("type Row { id: string, n: int }\nstate rows: [Row] = []\nButton(\"b\") { rows.append({ \"😀\": 1 }) }"),
        Some("3:27: a record has square brackets: write [\"😀\": ...] instead of { \"😀\": ... }".into()),
    );
    assert_eq!(
        refusal("type Row { id: string, n: int }\nstate rows: [Row] = []\nButton(\"👩🏽‍💻\") { rows.append({ id: 1 }) }"),
        Some("3:27: a record has square brackets: write [id: ...] instead of { id: ... }".into()),
    );
    assert_eq!(
        refusal("state name: \"👩🏽‍💻\" Text(name)"),
        Some("1:13: a type follows : and a value follows =: write state name = \"👩🏽‍💻\"".into()),
    );
    assert_eq!(
        refusal("state nai\u{0308}ve: Array<string> = []\nText(\"a\")"),
        Some("1:19: write [string] instead of Array<string>".into()),
    );
    assert_eq!(
        refusal("type Row { a: string /* 👩🏽‍💻 */; b: string }\nText(\"a\")"),
        Some("1:31: a type has a comma between its fields: write , instead of ;".into()),
    );
}
