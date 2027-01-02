use super::{Pair, ask, int, list, num, text};
use crate::page::{form_tests::compiled, queries::query, stage::Reply, with_page_snapshot};
use loom_runtime::session::Input::{Bool, Double, Text};

fn pins(source: &str) -> Pair {
    let rows = include_str!("../../../../Tests/Fixtures/row-pin-source-list.loom").replace("__rows__", "40");
    let mut pair = Pair::over(&rows, source, false);
    pair.at(0.);
    pair
}

const HEADERS: &str = include_str!("../../../../Tests/Fixtures/row-pin-held-headers.loom");

impl Pair {
    fn pinned_y(&self, name: &str) -> f64 {
        with_page_snapshot(self.overlay, |s| {
            let item = s
                .session
                .instances()
                .iter()
                .enumerate()
                .find(|(i, _)| s.layout.instance_has_id(s.session, *i as u32, name).unwrap())
                .unwrap()
                .1;
            assert!(
                item.properties
                    .slice(s.session.properties())
                    .unwrap()
                    .iter()
                    .any(|prop| prop.key == loom_compiler::PropKey::RowPin as u16)
            );
        })
        .unwrap();
        self.y(name)
    }

    fn hit(&self, y: f64) -> Option<String> {
        query(self.overlay, &[Text("tap"), Double(50.), Double(y), Bool(true)]).map(|data| Reply(&data).text())
    }

    fn set_pin_state(&mut self, slot: usize, value: Vec<u8>) {
        self.now += 0.01;
        ask(
            self.overlay,
            &[text("send"), num(self.now), list(&[int(0), int(slot), value])],
        )
        .unwrap();
    }
}

#[test]
fn headers_wait_at_their_rows_hold_and_leave_with_them() {
    let mut pair = pins(HEADERS);
    for (offset, first, second) in [(0., 8., 500.), (200., 8., 300.), (490., -10., 10.)] {
        pair.at(offset);
        assert_eq!([pair.pinned_y("d0"), pair.pinned_y("d1")], [first, second]);
    }
    pair.at(700.);
    assert_eq!(pair.pinned_y("d1"), 8.);
    assert_eq!(pair.log(), list(&[text("d1")]));
}

#[test]
fn rerendered_header_keeps_its_drawn_hit_area() {
    let mut pair = pins(HEADERS);
    pair.at(700.);
    pair.set_pin_state(0, list(&[]));
    pair.follow(false, 0.);
    assert_eq!(pair.pinned_y("d1"), 8.);
    assert_eq!(pair.hit(15.).as_deref(), Some("d1"));
    assert_eq!(pair.hit(60.), None);
    assert_eq!(pair.hit(2.), None);
}

#[test]
fn detaching_and_reattaching_the_list_updates_header_hits() {
    let mut pair = pins(HEADERS);
    pair.at(700.);
    assert_eq!(pair.pinned_y("d1"), 8.);
    assert_eq!(pair.hit(15.).as_deref(), Some("d1"));
    let source = pair.source.take();
    pair.follow(false, 0.);
    assert_eq!(pair.pinned_y("d1"), 0.);
    assert_eq!(pair.hit(5.).as_deref(), Some("d3"));
    pair.source = source;
    pair.follow(false, 0.);
    assert_eq!(pair.pinned_y("d1"), 8.);
}

#[test]
fn bottom_pin_and_second_level_follow_the_same_list() {
    let mut pair = pins(include_str!("../../../../Tests/Fixtures/row-pin-bottom-level.loom"));
    assert_eq!([pair.pinned_y("photo"), pair.pinned_y("topic")], [254., 50.]);
    pair.at(400.);
    assert_eq!(
        [pair.pinned_y("photo"), pair.pinned_y("date"), pair.pinned_y("topic")],
        [207., 0., 30.]
    );
}

#[test]
fn held_and_away_changes_report_each_crossing_and_removal() {
    let mut pair = pins(include_str!("../../../../Tests/Fixtures/row-pin-fast-scroll.loom"));
    for (offset, messages) in [
        (6., &["d0 true false"][..]),
        (14., &["d0 true true"]),
        (505., &["d0 false false", "d1 true false"]),
    ] {
        pair.at(offset);
        assert_eq!(pair.log(), list(&messages.iter().map(|s| text(s)).collect::<Vec<_>>()));
        pair.set_pin_state(0, list(&[]));
    }
    pair.set_pin_state(1, list(&[int(0)]));
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[text("d1 false false")]));
}

#[test]
fn absent_rows_hide_the_pin_and_invalid_ranges_are_rejected() {
    let pair =
        pins(r#"ZStack { Rect().frame(height: 20).fillWidth().rowPin(from: 999).id("lost") }.fillWidth().fillHeight()"#);
    assert!(pair.pinned_y("lost") < -1000.);
    for invalid in [
        "Rect().rowPin(to: 3)",
        "Rect().rowPin(from: 1, to: 3, until: 4)",
        "Rect().rowPin(from: 3, edge: .leading)",
    ] {
        assert!(compiled(invalid, loom_compiler::Trust::App).is_err(), "{invalid}");
    }
}

#[test]
fn a_run_of_scroll_steps_announces_motion_and_rest_once() {
    let mut pair = pins(include_str!("../../../../Tests/Fixtures/row-pin-motion-notices.loom"));
    for step in 1..=5 {
        pair.at(f64::from(step * 10));
    }
    assert_eq!(pair.log(), list(&[vec![2]]));
    pair.now += 0.4;
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
}
