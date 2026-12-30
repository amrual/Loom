#![forbid(unsafe_code)]

fn bytecode(source: &str) -> Vec<u8> {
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
        .document
        .encoded()
        .unwrap()
}

fn rendered_text(bytes: &[u8]) -> Vec<String> {
    use loom_runtime::{binary::DecodeProfile, document::decode, model::Trust, session::Session};
    let session =
        Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    session
        .properties()
        .iter()
        .filter(|p| p.key == 0)
        .map(|p| session.values().text(p.value).unwrap())
        .collect()
}

use loom_tools::formatter::format;

#[test]
fn spread_lines_keep_the_indent_of_their_brackets() {
    let source = r####"action add(item) {
items = [
...items,
item
]
}"####;
    let expected = r####"action add(item) {
    items = [
        ...items,
        item
    ]
}"####;
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn brackets_opened_on_one_line_indent_once() {
    let source = r####"func rows() = groups([
[1, 2],
filter([
3
], item => item != nil)
], {
gap: 4
})"####;
    let expected = r####"func rows() = groups([
    [1, 2],
    filter([
        3
    ], item => item != nil)
], {
    gap: 4
})"####;
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn blocks_are_indented_from_the_line_that_opens_them() {
    let formatted = r####"VStack {
    Text("Save")
        .color(isDone ?
            .green :
            .red)
        .onTap {
            count += 1
            emit("save", count)
            // the host answers later
        }
        // as wide as the title
        .padding(4)
    Physics(fields: [
        .gravity(center: [200, 75]),
        .wind(center: [65, 100])
    ])
    Row(title: "One",
        value: user
            ?.name) {
        Text("Two")
    }
    join(["a", "b"], [
        "c"
    ])
}"####;
    let flat = formatted
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(format(&flat, "    ", 1).0, formatted);
    assert_eq!(format(formatted, "    ", 1).0, formatted);
}

#[test]
fn wrapped_expressions_are_indented_once() {
    let formatted = r####"func width(kind) =
    kind == "wide" ? 320
    : kind == "narrow" ? 160
    : 240
on add(item) {
    if isReady &&
        item.price > 0 {
        items = items
            + [item]
    }
    total +=
        price({
            ...item,
            count: 1
        })
}
VStack {
    let isReady = count(items) > 1 &&
        // set by the host
        isLoaded &&
        !isBusy
    let names = map(items, item =>
        item.name)
    Text(isReady
        ? "ready"
        : "loading")
}"####;
    let flat = formatted
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(format(&flat, "    ", 1).0, formatted);
    assert_eq!(format(formatted, "    ", 1).0, formatted);
    assert_eq!(
        format("on a { x =\n1 } on b {\ny = 2\n}", "    ", 1).0,
        "on a { x =\n        1 } on b {\n    y = 2\n}"
    );
}

#[test]
fn block_comments_move_as_a_whole() {
    let source = r####"VStack {
  /*
  HStack {
      Text("old")
          .bold()


      Text("older")
  }
  */
  Text("new") /* first
                 second */
  Text("newest") /*
Text("outdented")
      */
}"####;
    let expected = r####"VStack {
    /*
    HStack {
        Text("old")
            .bold()


        Text("older")
    }
    */
    Text("new") /* first
                   second */
    Text("newest") /*
Text("outdented")
      */
}"####;
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn formatting_preserves_ordinary_multiline_string_values() {
    let source = r####"VStack {
 Text("Control"); Text("Plain
  Café 👩🏽‍💻


 same indent")
 Text("Count: \(1 + 2)
   same café")
}"####;
    let expected = r####"VStack {
    Text("Control"); Text("Plain
  Café 👩🏽‍💻


 same indent")
    Text("Count: \(1 + 2)
   same café")
}"####;
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        let source = source.replace(&format!("Plain{ending}"), &format!("Plain   {ending}"));
        let expected = expected.replace(&format!("Plain{ending}"), &format!("Plain   {ending}"));
        let before = bytecode(&source);
        let after = bytecode(&format(&source, "    ", 1).0);
        assert_eq!(before, after);
        let values = rendered_text(&before);
        assert_eq!(
            values,
            [
                "Control".to_owned(),
                ["Plain   ", "  Café 👩🏽‍💻", "", "", " same indent"].join(ending),
                ["Count: 3", "   same café"].join(ending)
            ]
        );
        assert_eq!(rendered_text(&after), values);
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn indentation_preserves_repeated_multiline_strings_and_source_positions() {
    let source = r####"VStack {
 Text("""
  Café 👩🏽‍💻 (unchanged)
    café [indent]
  """)

 Text("""
 second verbatim
""")
  // bracket in a comment [
 Text("Value \(3 + 2)")
}"####;
    let expected = r####"VStack {
    Text("""
  Café 👩🏽‍💻 (unchanged)
    café [indent]
  """)

    Text("""
 second verbatim
""")
    // bracket in a comment [
    Text("Value \(3 + 2)")
}"####;
    let compact_source = source.replace("\n\n", "\n").replace('\n', "\r\n");
    let compact_expected = expected.replace("\n\n", "\n").replace('\n', "\r\n");
    assert_eq!(format(&compact_source, "    ", 1).0, compact_expected);
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn indentation_after_lexer_recovery_ignores_quoted_and_commented_brackets() {
    let lines = [
        "VStack {",
        "Text(\"Café 👋\") `",
        "HStack {",
        "Text(\"]}\") // {",
        "}",
        ".padding(4)",
        "}",
    ];
    let expected = [
        "VStack {",
        "  Text(\"Café 👋\") `",
        "  HStack {",
        "    Text(\"]}\") // {",
        "  }",
        "    .padding(4)",
        "}",
    ];
    for ending in ["\n", "\r\n"] {
        assert_eq!(
            format(&lines.join(ending), "  ", 1).0,
            expected.join(ending)
        );
    }
}

#[test]
fn formatting_keeps_multiline_strings_after_an_unexpected_character() {
    let literals = [
        "Text(\"\"\"",
        "      <svg>",
        "",
        "",
        "    {  ",
        "\"\"\")",
        "Text(\"first",
        "      second\")",
    ];
    let expected = [
        "VStack {",
        "    Text(\"Café\") #",
        "    Text(\"\"\"",
        "      <svg>",
        "",
        "",
        "    {  ",
        "\"\"\")",
        "    Text(\"first",
        "      second\")",
        "    Spacer()",
        "}",
    ];
    let source = [
        &["VStack {", "Text(\"Café\") #"][..],
        &literals,
        &["Spacer()", "}"],
    ]
    .concat();
    for ending in ["\r\n", "\n"] {
        let text = format(&source.join(ending), "    ", 1).0;
        assert_eq!(text, expected.join(ending));
        assert_eq!(format(&text, "    ", 1).0, text);
    }
}

#[test]
fn formatting_keeps_crlf_and_collapses_extra_blank_lines() {
    let source = [
        "VStack {",
        " Text(\"one\")   ",
        " ",
        "\t",
        " Text(\"two\")  ",
        "}",
        "",
        "",
    ]
    .join("\n");
    let expected = [
        "VStack {",
        "    Text(\"one\")",
        "",
        "    Text(\"two\")",
        "}",
        "",
    ]
    .join("\n");
    for ending in ["\n", "\r\n"] {
        let source = source.replace("\n", ending);
        let expected = expected.replace("\n", ending);
        assert_eq!(bytecode(&format(&source, "    ", 1).0), bytecode(&source));
        assert_eq!(format(&source, "    ", 1).0, expected);
        assert_eq!(format(&expected, "    ", 1).0, expected);
    }
}

#[test]
fn the_source_of_a_shader_is_left_alone() {
    let source = "VStack {\nText(\"a\")\n}\nshader dim \"\"\"\nLOOM_COLOR_EFFECT(dim) {\n        return color;\n}\n\"\"\"\n";
    let (formatted, _) = loom_compiler::formatter::format(source, "    ", 1);
    assert!(formatted.contains("    Text(\"a\")"), "{formatted}");
    let shader = |text: &str| {
        text.split_once("shader dim")
            .map(|(_, rest)| rest.to_owned())
    };
    assert_eq!(shader(&formatted), shader(source));
}
