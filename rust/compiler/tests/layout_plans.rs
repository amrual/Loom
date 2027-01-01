#![forbid(unsafe_code)]

#[path = "../plans.rs"]
mod plans;

use loom_compiler::{ActionOp, Document, Expr, Instr, PropKey, PropValue, Value};
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn the_bundled_pages_compile() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("plans");
    let names = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "loom"))
        .map(|file| file.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(names, BTreeSet::from(plans::NAMES.map(String::from)));
    for name in plans::NAMES {
        let source = fs::read_to_string(folder.join(format!("{name}.loom"))).unwrap();
        let bytes = plans::compile(name, &source).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(bytes.starts_with(b"LOOM"), "{name}");
    }
}

#[test]
fn invalid_layout_source_is_rejected() {
    assert!(plans::compile("test", "state =").is_err());
}

fn one_text(name: &str) -> (Document, Vec<(PropKey, PropValue)>) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("plans").join(format!("{name}.loom"));
    let page = plans::document(name, &fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(page.nodes.len(), 1, "{name}");
    let props = page.nodes[0].props.iter().map(|prop| (prop.key, prop.value.clone())).collect();
    (page, props)
}

fn states(page: &Document) -> Vec<(&str, Value)> {
    page.state.iter().map(|slot| (&*slot.name, slot.initial.clone())).collect()
}

fn text(value: &str) -> Value {
    Value::String(value.into())
}

fn constant(value: Value) -> PropValue {
    PropValue::Constant(value)
}

#[test]
fn the_page_of_a_rich_text_takes_its_spans_and_says_which_link_was_pressed() {
    let (page, props) = one_text("AttributedText");
    assert_eq!(
        states(&page),
        [("content", Value::List(Default::default())), ("smooth", Value::Bool(false)), ("role", text("none"))]
    );
    assert_eq!(
        props,
        [
            (PropKey::Spans, PropValue::Expr(0)),
            (PropKey::SmoothFonts, PropValue::Expr(1)),
            (PropKey::PaddingH, constant(Value::Int(2))),
            (PropKey::PaddingV, constant(Value::Int(3))),
            (PropKey::AccessibilityRole, PropValue::Expr(2)),
        ]
    );
    let slots = [0, 1, 2].map(|slot| Expr::new(vec![Instr::Slot(slot)]));
    assert_eq!(page.exprs[..3], slots);
    let [link] = page.handlers.as_slice() else { panic!("{:?}", page.handlers) };
    assert_eq!((&*link.name, link.parameters), ("link", 1));
    let [op] = page.actions[link.action as usize].ops.as_slice() else { panic!("{:?}", page.actions) };
    assert_eq!(*op, ActionOp::Emit { name: "attributedTextLink".into(), args: vec![3] });
    assert_eq!(page.exprs[3], Expr::new(vec![Instr::Local(0)]));
}

#[test]
fn the_page_of_a_picture_of_text_takes_its_size() {
    let (page, props) = one_text("TextPicture");
    assert_eq!(states(&page), [("width", Value::Int(0)), ("height", Value::Int(0))]);
    assert_eq!(
        props,
        [
            (PropKey::Text, constant(text(" "))),
            (PropKey::Id, constant(text("label"))),
            (PropKey::Width, PropValue::Expr(0)),
            (PropKey::Height, PropValue::Expr(1)),
        ]
    );
}

#[test]
fn a_notice_shows_its_words_as_they_are() {
    let (page, props) = one_text("Notice");
    assert_eq!(states(&page), [("message", text(""))]);
    assert_eq!(page.exprs, [Expr::new(vec![Instr::Slot(0)])]);
    assert_eq!(
        props,
        [
            (PropKey::Text, PropValue::Expr(0)),
            (PropKey::FontSize, constant(Value::Int(12))),
            (PropKey::Foreground, constant(text("#ff3b30"))),
        ]
    );
}
