#![forbid(unsafe_code)]

use loom_compiler::{Options, Record, Trust, Value, compile, edit, libraries::Libraries};

const MULTILINE: &str = r#"VStack {
    Text("a").id("t")
        .font(.title)
        .color(.red)
        .padding(4)
    Text("b")
}"#;

fn edit_source(source: &str, fields: &[(&str, &str)]) -> Result<String, String> {
    let operation =
        Value::Record(Record::from_pairs(fields.iter().map(|(key, value)| ((*key).into(), Value::string(value)))));
    edit::apply(source, &[operation])
}

fn compiled(source: &str) -> Result<Vec<u8>, String> {
    let libraries = Libraries::standard();
    let result = compile(
        source,
        &Options {
            trust: Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .map_err(|error| error.to_string())?;
    result.document.encoded().map_err(|error| error.to_string())
}

fn edit_modifier(source: &str, op: &str, modifier: &str, index: Option<usize>) -> Result<String, String> {
    let mut fields = vec![("op", op), ("element", "t"), ("modifier", modifier)];
    let index = index.map(|i| i.to_string());
    if let Some(index) = &index {
        fields.push(("index", index));
    }
    let result = edit_source(source, &fields)?;
    compiled(&result)?;
    Ok(result)
}

fn rename(name: &str, source: &str) -> Result<String, String> {
    let result = edit_source(source, &[("op", "rename"), ("from", name), ("toName", "renamed")])?;
    compiled(&result)?;
    Ok(result)
}

#[test]
fn structural_edits_match_equivalent_ids_and_refuse_ambiguous_ones() {
    let source = "Text(\"a\").id(\"cafe\u{301}\")";
    let edit = [("op", "set"), ("element", "café"), ("parameter", "0"), ("value", r#""b""#)];
    assert_eq!(edit_source(source, &edit).unwrap(), "Text(\"b\").id(\"cafe\u{301}\")");
    let prior = r#"Text("old").id("café")"#;
    assert_eq!(edit::restore(source, "café", None, prior).unwrap(), prior);
    let both = format!("VStack {{ {source}; {prior} }}");
    assert!(edit_source(&both, &edit).unwrap_err().contains("found 2"));
}

#[test]
fn removes_any_modifier_of_a_multiline_chain() {
    for line in [".font(.title)", ".color(.red)", ".padding(4)"] {
        let name = line[1..].split('(').next().unwrap();
        assert_eq!(
            edit_modifier(MULTILINE, "removeModifier", name, None).unwrap(),
            MULTILINE.replace(&format!("\n        {line}"), ""),
            "{name}"
        );
    }
}

#[test]
fn reorders_to_and_from_the_end_of_a_multiline_chain() {
    let last = edit_modifier(MULTILINE, "reorderModifier", "padding", Some(1)).unwrap();
    assert!(
        last.contains(
            r#"    Text("a").id("t")
        .padding(4)
        .font(.title)
        .color(.red)
    Text("b")"#
        ),
        "{last}"
    );
    let first = edit_modifier(MULTILINE, "reorderModifier", "font", None).unwrap();
    assert!(
        first.contains(
            r#"    Text("a").id("t")
        .color(.red)
        .padding(4)
        .font(.title)
    Text("b")"#
        ),
        "{first}"
    );
}

#[test]
fn comments_stay_with_their_modifier() {
    let source = r#"VStack { Text("a").id("t")
    .font(.title) // big
    // brand colour
    .color(.red) /* warm */
    .padding(4) }"#;
    assert_eq!(
        edit_modifier(source, "removeModifier", "font", None).unwrap(),
        r#"VStack { Text("a").id("t")
    // brand colour
    .color(.red) /* warm */
    .padding(4) }"#
    );
    assert_eq!(
        edit_modifier(source, "removeModifier", "color", None).unwrap(),
        r#"VStack { Text("a").id("t")
    .font(.title) // big
    .padding(4) }"#
    );
    assert_eq!(
        edit_modifier(source, "removeModifier", "padding", None).unwrap(),
        r#"VStack { Text("a").id("t")
    .font(.title) // big
    // brand colour
    .color(.red) /* warm */ }"#
    );
}

#[test]
fn a_line_comment_never_swallows_the_code_after_it() {
    let source = r#"VStack { Text("a").id("t")
    .font(.title) // big
    .padding(4) }"#;
    assert_eq!(
        edit_modifier(source, "removeModifier", "padding", None).unwrap(),
        r#"VStack { Text("a").id("t")
    .font(.title) // big
 }"#
    );
    assert_eq!(
        edit_modifier(source, "reorderModifier", "font", None).unwrap(),
        r#"VStack { Text("a").id("t")
    .padding(4)
    .font(.title) // big
 }"#
    );
    assert_eq!(
        edit_modifier("Text(\"a\").id(\"t\").font(.title) // big\n    .padding(4)", "reorderModifier", "id", Some(1))
            .unwrap(),
        "Text(\"a\").font(.title) // big\n    .id(\"t\")\n    .padding(4)"
    );
}

#[test]
fn line_comment_ending_in_block_terminator_keeps_closing_brace() {
    let source = "VStack { Text(\"a\").id(\"t\") // was /* bold */\n    .padding(4) }";
    assert_eq!(
        edit_modifier(source, "removeModifier", "padding", None).unwrap(),
        "VStack { Text(\"a\").id(\"t\") // was /* bold */\n }"
    );
}

#[test]
fn comment_after_the_last_modifier() {
    assert_eq!(
        edit_modifier(
            "Text(\"a\").id(\"t\")\n    .font(.title)\n    .padding(4) // inset\n",
            "removeModifier",
            "padding",
            None
        )
        .unwrap(),
        "Text(\"a\").id(\"t\")\n    .font(.title)\n"
    );
    assert_eq!(
        edit_modifier("Text(\"a\").id(\"t\").padding(4) // label\n", "removeModifier", "padding", None).unwrap(),
        "Text(\"a\").id(\"t\") // label\n"
    );
}

#[test]
fn removes_the_only_modifier_on_its_own_line() {
    let source = "Text(\"a\")\n    .padding(4)\n";
    assert_eq!(
        edit_source(source, &[("op", "removeModifier"), ("element", "@Text"), ("modifier", "padding")]).unwrap(),
        "Text(\"a\")\n"
    );
}

#[test]
fn crlf_and_single_line_chains() {
    let crlf = MULTILINE.replace('\n', "\r\n");
    assert_eq!(
        edit_modifier(&crlf, "removeModifier", "padding", None).unwrap(),
        crlf.replace("\r\n        .padding(4)", "")
    );
    assert_eq!(
        edit_modifier(r#"Text("a").id("t").font(.title).padding(4)"#, "reorderModifier", "padding", Some(0)).unwrap(),
        r#"Text("a").padding(4).id("t").font(.title)"#
    );
}

#[test]
fn structural_edits_preserve_crlf() {
    let source = "VStack {\r\n    Text(\"a\").id(\"t\")\r\n    Text(\"b\").id(\"other\")\r\n}";
    for operation in [
        [("op", "wrap"), ("element", "t"), ("container", "HStack")],
        [("op", "move"), ("element", "other"), ("before", "t")],
        [("op", "extract"), ("element", "t"), ("component", "ExtractedLabel")],
    ] {
        let result = edit_source(source, &operation).unwrap();
        assert!(!result.replace("\r\n", "").contains('\n'), "{result}");
        compiled(&result).unwrap();
    }
    let comment = "VStack { Text(\"a\").id(\"t\")\r\n    .font(.title) // big\r\n    .padding(4) }";
    assert_eq!(
        edit_modifier(comment, "removeModifier", "padding", None).unwrap(),
        "VStack { Text(\"a\").id(\"t\")\r\n    .font(.title) // big\r\n }"
    );
}

#[test]
fn arguments_of_an_imported_component_are_edited_in_its_own_list() {
    fn change(call: &str, fields: &[(&str, &str)]) -> String {
        let header = "import kit from \"./kit.loom\"\nVStack { ";
        let mut fields = fields.to_vec();
        fields.push(("element", "@kit.Tile"));
        let result = edit_source(&format!("{header}{call} }}"), &fields).unwrap();
        assert!(result.starts_with(header), "{result}");
        result[header.len()..result.len() - 2].to_owned()
    }
    assert_eq!(
        change(r#"kit.Tile(text: "a", size: 2)"#, &[("op", "set"), ("parameter", "text"), ("value", r#""b""#)]),
        r#"kit.Tile(text: "b", size: 2)"#
    );
    assert_eq!(
        change(r#"kit.Tile(text: "a", size: 2)"#, &[("op", "remove"), ("parameter", "text")]),
        "kit.Tile(size: 2)"
    );
    assert_eq!(
        change("kit.Tile", &[("op", "set"), ("parameter", "text"), ("value", r#""b""#)]),
        r#"kit.Tile(text: "b")"#
    );
    assert_eq!(
        change("kit.Tile().padding(4)", &[("op", "set"), ("parameter", "0"), ("modifier", "padding"), ("value", "8")]),
        "kit.Tile().padding(8)"
    );
}

#[test]
fn moved_and_wrapped_views_are_indented_alike_with_crlf() {
    let source = "VStack {\n    HStack {\n        VStack {\n            Text(\"a\")\n\n            Text(\"\"\"\n  raw\n\"\"\")\n        }.id(\"m\")\n    }\n    Text(\"end\").id(\"e\")\n}\n";
    let wide = source.replace('\n', "\r\n");
    for operation in [
        [("op", "wrap"), ("element", "m"), ("container", "ZStack")],
        [("op", "move"), ("element", "m"), ("before", "e")],
        [("op", "extract"), ("element", "m"), ("component", "Middle")],
    ] {
        let expected = edit_source(source, &operation).unwrap().replace('\n', "\r\n");
        assert_eq!(edit_source(&wide, &operation).unwrap(), expected);
    }
}

#[test]
fn extracting_keeps_other_views_of_the_document() {
    let source = r#"VStack { Divider(); if true { Text("a").id("t") } }"#;
    for name in ["Divider", "Text"] {
        assert!(edit_source(source, &[("op", "extract"), ("element", "t"), ("component", name)]).is_err());
    }
    let result = edit_source(source, &[("op", "extract"), ("element", "t"), ("component", "Badge")]).unwrap();
    assert_eq!(compiled(&result).unwrap(), compiled(source).unwrap());
}

#[test]
fn extracted_component_receives_the_names_of_its_surroundings() {
    for (source, call) in [
        (r#"VStack { let size = 4 Text("a").frame(width: size, height: size).id("t") }"#, "Part(size: size)"),
        (
            r#"VStack { inline for item, i in [["name": "a"]] { Text("\(i) \(item.name)").id("t") } }"#,
            "Part(item: item, i: i)",
        ),
        (
            r#"VStack { for item in ["a", "b"] key item { let size = 4 let gap = 2 Text(item).padding(size).id("t") } }"#,
            "Part(item: item, size: size)",
        ),
        (
            "component Rows() { VStack { slot row(1) } }\nRows { slot row(value) { Text(str(value)).id(\"t\") } }",
            "Part(value: value)",
        ),
        (
            "Card(title: \"a\")\ncomponent Card(title, note = \"\") { VStack { Text(title).id(\"t\") } }",
            "Part(title: title)",
        ),
        (
            "state size = 1\nVStack { let size = 4 Text(\"a\").padding(size).onTap { emit(\"tap\") }.id(\"t\") }",
            "Part(size: size)",
        ),
        ("Card { Text(\"a\") }\ncomponent Card() { ZStack { VStack { content }.id(\"t\") } }", "Part() { content }"),
    ] {
        let result = edit_source(source, &[("op", "extract"), ("element", "t"), ("component", "Part")]).unwrap();
        assert!(result.contains(call), "{result}");
        assert_eq!(compiled(&result).unwrap(), compiled(source).unwrap(), "{result}");
    }
}

#[test]
fn setting_an_action_replaces_its_block() {
    let block = r#"{ if ready { emit("old") } }"#;
    let action = r#"{ emit("new") }"#;
    for (view, parameter, modifier) in [
        (r#"Text("a").onTap BLOCK.id("t")"#, "0", Some("onTap")),
        (r#"Text("a").id("t").onTap(exclusive: true) BLOCK"#, "1", Some("onTap")),
        (r#"Text("a").id("t").onChange(of: ready) BLOCK"#, "1", Some("onChange")),
        (r#"Button("Go") BLOCK.id("t")"#, "1", None),
    ] {
        let mut fields = vec![("op", "set"), ("element", "t"), ("parameter", parameter), ("value", action)];
        if let Some(modifier) = modifier {
            fields.push(("modifier", modifier));
        }
        let header = "state ready = true\n";
        let result = edit_source(&format!("{header}{}", view.replace("BLOCK", block)), &fields).unwrap();
        assert_eq!(result, format!("{header}{}", view.replace("BLOCK", action)));
        compiled(&result).unwrap();
    }
    assert_eq!(
        edit_source(
            r#"Button { Text("Go") }.id("t")"#,
            &[("op", "set"), ("element", "t"), ("parameter", "exclusive"), ("value", "true")]
        )
        .unwrap(),
        r#"Button(exclusive: true) { Text("Go") }.id("t")"#
    );
    assert_eq!(
        edit_source(
            r#"VStack() { Text("a") }.id("t")"#,
            &[("op", "set"), ("element", "t"), ("parameter", "0"), ("value", "4")]
        )
        .unwrap(),
        r#"VStack(4) { Text("a") }.id("t")"#
    );
    assert_eq!(
        edit_source(
            r#"Text("a").id("t").onTap { emit("tap") }"#,
            &[("op", "set"), ("element", "t"), ("modifier", "onTap"), ("parameter", "0"), ("value", "max(3, 4)")]
        )
        .unwrap(),
        r#"Text("a").id("t").onTap(max(3, 4)) { emit("tap") }"#
    );
}

#[test]
fn unwrapping_keeps_the_comments_of_the_container() {
    let source = r#"VStack {
    HStack { // the header
        // shown in bold
        Text("a")
            .bold() // for now
    }.id("t")
    Divider()
}"#;
    assert_eq!(
        edit_source(source, &[("op", "unwrap"), ("element", "t")]).unwrap(),
        r#"VStack {
    // the header
    // shown in bold
    Text("a")
        .bold() // for now
    Divider()
}"#
    );
    assert_eq!(
        edit_source(
            "HStack { VStack { Text(\"a\") // label\n}.id(\"t\"); Divider() }",
            &[("op", "unwrap"), ("element", "t")]
        )
        .unwrap(),
        "HStack { Text(\"a\") // label\n; Divider() }"
    );
}

#[test]
fn adding_stays_next_to_the_chain() {
    assert_eq!(
        edit_source(r#"Text("a") // label"#, &[("op", "addModifier"), ("element", "@Text"), ("value", "padding(4)")])
            .unwrap(),
        r#"Text("a").padding(4) // label"#
    );
    assert!(
        edit_source(MULTILINE, &[("op", "addModifier"), ("element", "t"), ("value", r#"padding(4) Text("c")"#)])
            .is_err()
    );
}

#[test]
fn renaming_distinguishes_state_reads_from_labels_and_members() {
    let fields = [("op", "rename"), ("from", "n"), ("toName", "total")];
    for (value, allowed) in [
        (r#"n: \(name) \(format(n: name)) \(name.n)"#, true),
        (r#"\(n)"#, false),
        (r#"\(name) \(format("\(n + 1)"))"#, false),
    ] {
        let source = format!("state n = 1\nstate name = \"a\"\nText(\"{value}\")");
        let result = edit_source(&source, &fields);
        if allowed {
            assert_eq!(result.unwrap(), source.replacen("state n ", "state total ", 1));
        } else {
            assert!(result.is_err(), "{source}");
        }
    }
    let source = "state name = \"a\"\nstate user = [name: \"b\"]\nText(user?.name ?? name).id(\"label\")";
    let result = edit_source(source, &[("op", "rename"), ("element", "label"), ("from", "name"), ("toName", "caption")]).unwrap();
    assert!(result.contains("Text(user?.name ?? caption)"), "{result}");
}

#[test]
fn moving_a_text_preserves_its_multiline_literal() {
    let literal = "\"\"\"\n    first\nsecond\n    \"\"\"";
    let source = format!("VStack {{\n    HStack {{\n        Text({literal}).id(\"text\")\n    }}.id(\"row\")\n    Text(\"other\").id(\"other\")\n}}");
    for edit in [
        &[("op", "wrap"), ("element", "text"), ("container", "ZStack")][..],
        &[("op", "unwrap"), ("element", "row")],
        &[("op", "move"), ("element", "text"), ("before", "row")],
        &[("op", "extract"), ("element", "text"), ("component", "Note")],
    ] {
        let result = edit_source(&source, edit).unwrap();
        compiled(&result).unwrap();
        assert!(result.contains(literal), "{result}");
    }
}

#[test]
fn function_calls_keep_their_name() {
    let source = "state items = [1, 2]\nstate count = 3\nText(str(count(items) + count))";
    assert_eq!(
        rename("count", source).unwrap(),
        "state items = [1, 2]\nstate renamed = 3\nText(str(count(items) + renamed))"
    );
    let interpolated = "state items = [1, 2]\nstate count = 3\nText(\"\\(count(items))\").opacity(count)";
    assert_eq!(
        rename("count", interpolated).unwrap(),
        "state items = [1, 2]\nstate renamed = 3\nText(\"\\(count(items))\").opacity(renamed)"
    );
    assert!(rename("count", "state count = 3\nText(\"\\(count)\")").is_err());
}

#[test]
fn handlers_and_meta_keep_their_name_while_requirements_follow_the_state() {
    for handler in ["on refresh", "on refresh()"] {
        let source = format!("state refresh = 0\n{handler} {{ refresh += 1 }}\nText(str(refresh))");
        assert_eq!(
            rename("refresh", &source).unwrap(),
            format!("state renamed = 0\n{handler} {{ renamed += 1 }}\nText(str(renamed))")
        );
    }
    assert_eq!(
        rename("button", "meta button = \"Done\"\nstate button = 1\nText(str(button))").unwrap(),
        "meta button = \"Done\"\nstate renamed = 1\nText(str(renamed))"
    );
    assert_eq!(
        rename("camera", "requires camera\nstate camera = 1\nText(str(camera))").unwrap(),
        "requires renamed\nstate renamed = 1\nText(str(renamed))"
    );
}

#[test]
fn keywords_stay_when_a_state_has_their_name() {
    for (name, source, expected) in [
        (
            "on",
            "state on = false\non show() { on = true }\nToggle(isOn: $on)",
            "state renamed = false\non show() { renamed = true }\nToggle(isOn: $renamed)",
        ),
        (
            "title",
            "import time\ntitle \"Clock\"\nstate title = \"Noon\"\nText(title)",
            "import time\ntitle \"Clock\"\nstate renamed = \"Noon\"\nText(renamed)",
        ),
        (
            "key",
            "state key = \"b\"\nVStack { for item in [\"a\", \"b\"] key item { Text(item == key ? \"on\" : \"off\") } }",
            "state renamed = \"b\"\nVStack { for item in [\"a\", \"b\"] key item { Text(item == renamed ? \"on\" : \"off\") } }",
        ),
        (
            "content",
            "state content = \"Hi\"\ncomponent Card() { VStack { content }.padding(8) }\nCard { Text(content) }",
            "state renamed = \"Hi\"\ncomponent Card() { VStack { content }.padding(8) }\nCard { Text(renamed) }",
        ),
        (
            "from",
            "import time\nstate from = 0 from time.now(1000)\nText(str(from))",
            "import time\nstate renamed = 0 from time.now(1000)\nText(str(renamed))",
        ),
        (
            "animate",
            "state animate = 0\nfunc bump() { let step = 2 animate { animate += step } }\nText(str(animate)).onTap { bump() }",
            "state renamed = 0\nfunc bump() { let step = 2 animate { renamed += step } }\nText(str(renamed)).onTap { bump() }",
        ),
        (
            "error",
            "state error = \"\"\non load() { try { await fetch() } catch error { emit(\"failed\", error) } }\nasync func fetch() { emit(\"start\") }\nText(error)",
            "state renamed = \"\"\non load() { try { await fetch() } catch renamed { emit(\"failed\", renamed) } }\nasync func fetch() { emit(\"start\") }\nText(renamed)",
        ),
    ] {
        assert_eq!(rename(name, source).unwrap(), expected);
    }
}

#[test]
fn event_values_keep_their_name() {
    for (name, modifiers, expected) in [
        ("hovering", ".onHover { hovering = hovering }", ".onHover { renamed = hovering }"),
        (
            "focused",
            r#".onFocus { if focused { focused = false } else { emit("left", focused) } }"#,
            r#".onFocus { if focused { renamed = false } else { emit("left", focused) } }"#,
        ),
        ("phase", ".onSwipeDrag { phase = phase }", ".onSwipeDrag { renamed = phase }"),
        ("oldValue", ".onChange { oldValue = newValue }", ".onChange { renamed = newValue }"),
        (
            "oldValue",
            r#".onChange(of: oldValue) { emit("was", oldValue) }"#,
            r#".onChange(of: renamed) { emit("was", oldValue) }"#,
        ),
        ("dx", ".onDrag { dx = max(dx, 4) }.offset(x: dx)", ".onDrag { renamed = max(dx, 4) }.offset(x: renamed)"),
    ] {
        assert_eq!(
            rename(name, &format!("state {name} = 0\nText(\"a\"){modifiers}")).unwrap(),
            format!("state renamed = 0\nText(\"a\"){expected}")
        );
    }
    let source = "state from = 0\nVStack { for item in [1, 2] key item { Text(str(item)) }.onMove { from = from } }";
    assert_eq!(
        rename("from", source).unwrap(),
        "state renamed = 0\nVStack { for item in [1, 2] key item { Text(str(item)) }.onMove { renamed = from } }"
    );
}

#[test]
fn state_mixed_with_an_event_value_refuses_the_rename() {
    assert!(rename("x", "state x = 0\nText(\"a\").onDrag { x += dx }").is_err());
    let fields = [("op", "rename"), ("from", "last"), ("toName", "x")];
    assert!(edit_source("state last = 0\nText(\"a\").onDrag { emit(\"moved\", last, dx) }", &fields).is_err());
    assert!(edit_source("state last = 0\nText(\"a\").onDrag { last = dx }", &fields).is_ok());
}

#[test]
fn libraries_slots_and_shaders_keep_their_name() {
    assert_eq!(
        rename("time", "import time\nstate time = 0 from time.now(1000)\non wait() { await time.sleep(1); emit(\"at\", time) }\nText(str(time))").unwrap(),
        "import time\nstate renamed = 0 from time.now(1000)\non wait() { await time.sleep(1); emit(\"at\", renamed) }\nText(str(renamed))"
    );
    assert_eq!(
        rename("header", "state header = \"Hi\"\ncomponent Panel() { VStack { slot header { Text(\"None\") } } }\nPanel { slot header { Text(header) } }").unwrap(),
        "state renamed = \"Hi\"\ncomponent Panel() { VStack { slot header { Text(\"None\") } } }\nPanel { slot header { Text(renamed) } }"
    );
    let shader = "shader wave \"\"\"\nLOOM_COLOR_EFFECT(wave) { return color; }\n\"\"\"\n";
    assert_eq!(
        rename("wave", &format!("state wave = true\n{shader}Rect().shader(\"wave\", animated: wave)")).unwrap(),
        format!("state renamed = true\n{shader}Rect().shader(\"wave\", animated: renamed)")
    );
}

#[test]
fn constant_of_the_document_is_renamed() {
    assert_eq!(
        rename("inset", "let inset = 12\nVStack { let gap = inset / 2 Text(\"a\").padding(gap) }.padding(inset)")
            .unwrap(),
        "let renamed = 12\nVStack { let gap = renamed / 2 Text(\"a\").padding(gap) }.padding(renamed)"
    );
    assert!(rename("inset", "let inset = 12\nVStack { let inset = 4 Text(\"a\").padding(inset) }").is_err());
}

#[test]
fn enum_cases_keep_their_name() {
    let source = "enum Tab { all, unread }\nstate unread = 3\nstate tab: Tab = .unread\nText(tab == Tab.unread ? str(unread) : \"\")";
    assert_eq!(
        rename("unread", source).unwrap(),
        "enum Tab { all, unread }\nstate renamed = 3\nstate tab: Tab = .unread\nText(tab == Tab.unread ? str(renamed) : \"\")"
    );
}

#[test]
fn type_with_the_name_of_the_state_is_renamed_with_its_annotations() {
    assert_eq!(
        rename("tab", "enum tab { all, unread }\nstate tab: tab = .all\nText(tab == .all ? \"a\" : \"b\")").unwrap(),
        "enum renamed { all, unread }\nstate renamed: renamed = .all\nText(renamed == .all ? \"a\" : \"b\")"
    );
    assert_eq!(
        rename("item", "type item { note: string }\ntype pair { first: item, item: int }\nstate item: item = [\"note\": \"a\"]\nText(item.note)").unwrap(),
        "type renamed { note: string }\ntype pair { first: renamed, item: int }\nstate renamed: renamed = [\"note\": \"a\"]\nText(renamed.note)"
    );
}

#[test]
fn component_with_the_name_of_the_state_refuses_the_rename() {
    assert!(
        rename("badge", "component badge { Text(\"new\") }\nstate badge = 1\nVStack { badge(); Text(str(badge)) }")
            .is_err()
    );
}

#[test]
fn annotated_function_parameter_is_not_turned_into_the_state() {
    let source = "state count = 3\nfunc twice(count: int) = count * 2\nText(str(twice(4) + count))";
    assert!(rename("count", source).is_err());
    assert_eq!(
        rename("count", "state count = 3\nfunc twice(count) = count * 2\nText(str(twice(4) + count))").unwrap(),
        "state renamed = 3\nfunc twice(renamed) = renamed * 2\nText(str(twice(4) + renamed))"
    );
}

#[test]
fn every_structural_edit_leaves_a_document_that_compiles() {
    let source = r#"state title = "🍓"
VStack(spacing: max(4, 8)) {
    Text(title).id("label").frame(width: 80).opacity(1)
    Text("title").id("other")
    Text(title == "" ? title : "none")
}.id("group")"#;
    let change = |fields: &[(&str, &str)]| {
        let result = edit_source(source, fields)?;
        compiled(&result).map(|_| result)
    };
    for (fields, expected) in [
        (&[("op", "set"), ("element", "label"), ("parameter", "0"), ("value", "\"hey\"")][..], "Text(\"hey\")"),
        (&[("op", "remove"), ("element", "group"), ("parameter", "spacing")], "VStack()"),
        (&[("op", "set"), ("element", "group"), ("parameter", "spacing"), ("value", "2")], "VStack(spacing: 2)"),
        (&[("op", "set"), ("element", "label"), ("parameter", "height"), ("value", "30"), ("modifier", "frame")], "width: 80, height: 30"),
        (&[("op", "addModifier"), ("element", "label"), ("value", "padding(8)")], ".opacity(1).padding(8)"),
        (&[("op", "reorderModifier"), ("element", "label"), ("modifier", "opacity"), ("index", "0")], ".opacity(1).id("),
        (&[("op", "wrap"), ("element", "label"), ("container", "HStack")], "HStack {\n        Text(title)"),
        (&[("op", "extract"), ("element", "other"), ("component", "Heading")], "component Heading()"),
        (&[("op", "rename"), ("element", "label"), ("from", "title"), ("toName", "caption")], "Text(caption == \"\" ? caption : \"none\")"),
    ] {
        let result = change(fields).unwrap();
        assert!(result.contains(expected), "{expected}: {result}");
    }
    let renamed = change(&[("op", "rename"), ("element", "label"), ("from", "title"), ("toName", "caption")]).unwrap();
    assert!(renamed.contains("Text(caption)") && renamed.contains("Text(\"title\")"));
    assert!(!change(&[("op", "removeModifier"), ("element", "label"), ("modifier", "frame")]).unwrap().contains(".frame"));
    let moved = change(&[("op", "move"), ("element", "other"), ("before", "label")]).unwrap();
    assert!(moved.find("other") < moved.find("label"));
    assert_eq!(edit_source("VStack { Text(\"hello\") }.id(\"group\")", &[("op", "unwrap"), ("element", "group")]).unwrap(), "Text(\"hello\")");
    for refused in [
        &[("op", "set"), ("element", "label"), ("parameter", "0"), ("value", "12) {")][..],
        &[("op", "move"), ("element", "group"), ("destination", "label")],
        &[("op", "wrap"), ("element", "@Text"), ("container", "HStack")],
    ] {
        assert!(change(refused).is_err(), "{refused:?}");
    }
}
