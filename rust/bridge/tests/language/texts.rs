use crate::page::*;
use loom_compiler::{Value, json};

#[test]
fn the_case_the_edges_and_the_parts_of_a_text_are_those_that_swift_recorded() {
    let mut lines = include_str!("text_functions.txt").lines().map(|line| {
        let recorded = json::read(line.as_bytes(), 1 << 10, 2, true).unwrap();
        recorded.as_list().unwrap().iter().map(Value::text).collect::<Vec<_>>()
    });
    let parts = lines.next().unwrap();
    let mut page = Page::trusted(
        "state parts = []\nstate changed = []\nstate found = []\non read(text, line) { changed = [lower(text), upper(text), trim(text), line] }\non search(text) { found = map(parts, part => contains(text, part) ? \"1\" : \"0\") }\nText(\"\")",
    );
    page.set("parts", list(parts.iter().map(String::as_str)));
    let mut searched = 0;
    for (at, line) in lines.enumerate() {
        let text = line[0].as_str();
        page.handle("read", &[text.into(), (at as i64).into()]);
        let changed = page.value("changed").as_list().unwrap()[..3].iter().map(Value::text).collect::<Vec<_>>();
        assert_eq!(changed, line[1..4], "{text:?}");
        if let Some(expected) = line.get(4) {
            page.handle("search", &[text.into()]);
            assert_eq!(page.value("found").as_list().unwrap().iter().map(Value::text).collect::<String>(), *expected, "{text:?}");
            searched += 1;
        }
    }
    assert_eq!((searched, parts.len()), (355, 165));
}

#[test]
fn a_part_that_ends_in_nul_is_found_only_as_a_whole() {
    let mut page = Page::new("state result = nil\non find(text, part) { result = contains(text, part) }\nText(\"\")");
    let mut found = |text: Value, part: Value| {
        page.handle("find", &[text, part]);
        page.value("result") == true.into()
    };
    for letter in ["й", "é", "日", "👍", "ß", "a"] {
        for tail in ["\0", "\0\0", "\0a"] {
            let part = format!("{letter}{tail}");
            let texts = [letter.to_owned(), format!("5 {letter}"), format!("5 {part}!")];
            assert_eq!(texts.map(|text| found(text.as_str().into(), part.as_str().into())), [false, false, true], "{part:?}");
        }
    }
    assert!(found("a\0й".into(), "\0".into()));
    assert!(!found("cafe\u{301}".into(), "cafe".into()) && found("café".into(), "cafe\u{301}".into()));
    assert!(!found(12345.into(), "234".into()) && found("12345".into(), 234.into()) && found("abc".into(), Value::Null));
    let mut page = Page::new("state result = nil\non go() { result = contains(\"й\", jsonParse(\"\\\"й\\\\u0000\\\"\")) }\nText(\"\")");
    page.handle("go", &[]);
    assert_eq!(page.value("result"), false.into());
}

#[test]
fn a_value_that_is_no_text_changes_its_case_as_its_text() {
    let mut page = Page::new("state out = nil\non read(value) { out = [lower(value), upper(value), str(value)] }\nText(\"\")");
    for value in [42.into(), Value::Double(-1.5), true.into(), Value::Null, list(["A"]), record([("K", "V".into())])] {
        page.handle("read", &[value]);
        let out: Vec<_> = page.value("out").as_list().unwrap().iter().map(Value::text).collect();
        assert_eq!(out[..2], [out[2].to_lowercase(), out[2].to_uppercase()]);
    }
}

#[test]
fn a_folded_inline_emoji_keeps_its_id_and_utf16_range() {
    use loom_compiler::{PropKey, PropValue};
    use loom_runtime::{session::Input, span_storage::composed};
    let document = compile(r#"Text { Span("a "); Span("👍").emoji("42") }"#);
    let spans = document.nodes.iter().flat_map(|node| &node.props).find(|p| p.key == PropKey::Spans).unwrap();
    let PropValue::Constant(list @ Value::List(_)) = &spans.value else { panic!("expected folded spans") };
    let emojis = composed(input(list), "", Input::Null, "", |values, parsed| {
        Some(parsed.runs.iter().filter_map(|run| {
            let attributes = read(values, run.attributes);
            let id = attributes.as_record()?.get("emoji")?.as_str()?;
            Some((id.to_owned(), run.location, run.length))
        }).collect::<Vec<_>>())
    }).unwrap();
    assert_eq!(emojis, [("42".to_owned(), 2, 2)]);
    assert_eq!(refusal(r#"Text { Span("👍").emoji() }"#), ".emoji needs a custom emoji id");
}
