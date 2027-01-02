use super::{Reader, SPOKEN, field_editing_tests::{edit, focus}};
use crate::page::{drawn_press_tests::{place, pointer}, motion_tests::compiled, stage::Stage};
use loom_runtime::{model::Value, session::Input::{Bool, Double, Int, List, Null, Text}};

const SEARCH: &str = include_str!("../../../../Tests/Fixtures/search-query.loom");

#[test]
fn releasing_a_held_tile_without_moving_ends_the_drag_without_tapping() {
    let source = include_str!("../../../../Tests/Fixtures/press-tile.loom")
        .replace("__hold__", ".onLongPress(delay: 0.25) { holds += 1 }");
    let mut stage = Stage::open_document(&source, compiled(&source), 0);
    stage.size = [300., 200.];
    stage.on_mac = true;
    stage.draw(0., &[]);
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    stage.time = 0.25;
    stage.ask(&[Text("pointer"), List(&[Int(12), Bool(true)]), Int(50), Int(50), Int(0), Double(stage.time), Bool(false), Double(3.), Double(0.)]);
    pointer(&stage, 1, [50., 50.], &[Null, Bool(false)], 0);
    assert_eq!(stage.value("ends"), "1");
    assert_eq!(stage.value("taps"), "0");
}

#[test]
fn search_rejects_newlines_and_leading_spaces_but_keeps_internal_spaces() {
    let mut page = Reader::with(SEARCH, [400., 100.], SPOKEN);
    focus(&mut page, "q");
    for text in ["\n", " "] {
        edit(&page, &[Int(12), Text(text)]);
        page.draw();
        assert_eq!(page.state("q"), "");
    }
    crate::with_page_snapshot(page.id, |s| {
        let Value::List(seen) = s.session.state()[5] else { panic!() };
        assert!(s.session.values().list(seen).unwrap().is_empty());
    }).unwrap();
    for text in ["a", " ", "b"] {
        edit(&page, &[Int(12), Text(text)]);
        page.draw();
    }
    assert_eq!(page.state("q"), "a b");
}

#[test]
fn search_speaks_the_updated_placeholder() {
    let mut page = Reader::with(SEARCH, [400., 100.], SPOKEN);
    page.set("hint", Text("Suche"));
    assert_eq!(page.labels(), ["Suche"]);
}

#[test]
fn a_wheel_over_search_scrolls_the_page() {
    let mut stage = Stage::open(r#"state q = ""
        Scroll { VStack(spacing: 0) { SearchField("Search", text: $q).id("q").frame(height: 30); Rect().frame(height: 400) } }.id("list").frame(width: 400, height: 100)"#);
    stage.size = [400., 100.];
    stage.draw(0., &[]);
    let field = place(&stage, "q");
    stage.wheel([field.x + field.width / 2., field.y + field.height / 2.], 0., -20.);
    assert_eq!(stage.offset("list"), 20.);
}
