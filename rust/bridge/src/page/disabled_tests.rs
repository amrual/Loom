use super::pointer_tests::{Pointer, at};
use loom_runtime::{controls::{Point, batch::Input as Touch, wheel::Phase}, session::Input};

const VOLUME: &str = include_str!("../../../../Tests/Fixtures/interaction-volume-slider.loom");

impl Pointer {
    fn middle(&mut self, name: &str, part: f64) -> Point {
        let frame = self.drawn(name);
        at(frame.x + frame.width * part, frame.y + frame.height / 2.)
    }

    fn key(&mut self, key: &str) {
        self.send(&[Touch::Key(key)]);
    }
}

#[test]
fn a_button_disabled_while_pressed_does_not_run_on_release() {
    for (locked, sends) in [(false, "1"), (true, "0")] {
        let mut view = Pointer::open(include_str!("../../../../Tests/Fixtures/pointer-disabled-release.loom"));
        let point = view.middle("send", 0.5);
        view.down(point);
        view.set(0, Input::Bool(locked));
        view.up(point);
        assert_eq!(view.state()[1], sends);
    }
}

#[test]
fn segments_disabled_while_pressed_keep_the_selection() {
    for (locked, tab) in [(false, "1"), (true, "0")] {
        let mut view = Pointer::open(include_str!("../../../../Tests/Fixtures/interaction-disabling-pressed-segments-leaves-the-selection.loom"));
        let point = view.middle("tabs", 0.75);
        view.down(point);
        view.set(0, Input::Bool(locked));
        view.up(point);
        assert_eq!(view.state()[1], tab);
    }
}

#[test]
fn a_focused_slider_ignores_keys_once_it_is_disabled() {
    let mut view = Pointer::open(VOLUME);
    let slider = view.named("volume");
    view.send(&[Touch::Focus(Some(slider))]);
    view.key("right");
    assert_eq!(view.state()[0], "55");
    view.set(1, Input::Bool(true));
    view.key("right");
    assert_eq!(view.state()[0], "55");
}

#[test]
fn a_dragged_slider_stays_once_it_is_disabled() {
    let mut view = Pointer::open(VOLUME);
    let (start, end) = (view.middle("volume", 0.25), view.middle("volume", 0.75));
    view.down(start);
    let held = view.state()[0].clone();
    assert!(held.parse::<f64>().unwrap() < 50.);
    view.set(1, Input::Bool(true));
    view.drag(end);
    view.up(end);
    assert_eq!(view.state()[0], held);
}

#[test]
fn arrows_move_a_focused_vertical_slider_until_it_is_busy() {
    let mut view = Pointer::open(include_str!("../../../../Tests/Fixtures/interaction-up-and-down-arrows-move-a-focused-vertical-slider.loom"));
    let slider = view.named("volume");
    view.send(&[Touch::Focus(Some(slider))]);
    for (key, level) in [("up", "0.75"), ("down", "0.5"), ("down", "0.25")] {
        view.key(key);
        assert_eq!(view.state()[0], level);
    }
    view.set(1, Input::Bool(true));
    view.key("up");
    assert_eq!(view.state()[0], "0.25");
    assert_eq!(view.state()[2], "0");
}

#[test]
fn a_swipe_over_a_disabled_view_goes_to_its_container() {
    let mut view = Pointer::open(include_str!("../../../../Tests/Fixtures/interaction-a-disabled-view-leaves-the-swipe-to-its-container.loom"));
    let point = view.middle("row", 0.5);
    for (phase, dx) in [(Phase::Began, 0.), (Phase::Changed, -80.), (Phase::Ended, 0.)] {
        view.send(&[Touch::Wheel { point, dx, dy: 0., phase, momentum: Phase::None, precise: true, modifiers: 0, inverted: false }]);
    }
    assert_eq!(view.state(), ["1", "0"]);
}

fn scrubbed() -> Pointer {
    Pointer::open(r#"
        state locked = false
        state log = ""
        state seeks = 0
        Slider(0.5, min: 0, max: 1, lineWidth: 5).linear(["live": false])
            .frame(width: 200, height: 16).disabled(locked).id("bar")
            .onScrub { log = log + phase + (value == nil ? " nowhere " : " ") }
            .onChange { seeks += 1 }
    "#)
}

#[test]
fn a_slider_disabled_during_a_scrub_ends_it_without_seeking() {
    let mut view = scrubbed();
    let (start, end) = (view.middle("bar", 0.5), view.middle("bar", 0.95));
    view.hover(start);
    view.down(start);
    assert_eq!(view.state()[1], "hover start nowhere move nowhere ");
    view.set(0, Input::Bool(true));
    view.drag(end);
    view.up(end);
    assert_eq!(view.state()[1..], ["hover start nowhere move nowhere end nowhere ", "0"]);
}

#[test]
fn a_hovered_slider_that_is_disabled_ends_its_scrub_hover() {
    let mut view = scrubbed();
    let point = view.middle("bar", 0.5);
    view.hover(point);
    assert_eq!(view.state()[1], "hover ");
    view.set(0, Input::Bool(true));
    view.hover(at(point.x + 4., point.y));
    assert_eq!(view.state()[1], "hover hover nowhere ");
}

#[test]
fn tab_brings_a_button_into_view_through_nested_scroll_views() {
    let mut view = Pointer::open(include_str!("../../../../Tests/Fixtures/interaction-tab-reveals-the-focused-button-through-nested-scroll-views.loom"));
    let first = view.named("first");
    let place = view.drawn("first");
    view.send(&[Touch::Focus(Some(first))]);
    assert!(view.drawn("nested").y > 400.);
    view.send(&[Touch::Traverse { forward: true }, Touch::RevealFocus]);
    let [button, inner, outer] = ["nested", "inner", "outer"].map(|name| view.drawn(name));
    assert_eq!(inner.y + 160. - button.y, 104.);
    assert_eq!((view.drawn("first").y - place.y, inner.y), (-148., 304.));
    for list in [inner, outer] {
        assert!(button.y >= list.y && button.y + button.height <= list.y + list.height, "{button:?} {list:?}");
    }
    view.send(&[Touch::Traverse { forward: false }, Touch::RevealFocus]);
    assert_eq!(view.drawn("first"), place);
}

#[test]
fn a_segment_release_uses_the_selection_after_the_press() {
    for (options, start, next, inside, picks, rests) in [
        ("", 1, 2, true, "1", "1"),
        ("", 0, 1, true, "", "1"),
        ("", 0, 2, false, "", "2"),
        (", overlapping: true", 0, 2, true, "", "2"),
    ] {
        let mut view = Pointer::open(&format!(r#"
            state tab = {start}
            state picks = ""
            ZStack {{ Segments(titles: ["One", "Two", "Three"], selected: tab{options}).onChange {{ picks = picks + "\(newValue)"; tab = newValue }}.id("tabs") }}
        "#));
        view.surface.reduces_motion = true;
        let id = view.page.snapshot().unwrap().session.instances()[view.named("tabs") as usize].identity;
        let tab = view.page.strip_slots(id).unwrap()[1];
        let tabs = view.drawn("tabs");
        let point = at(tabs.x + tab.x + tab.width / 2., tabs.y + tab.y + tab.height / 2.);
        view.down(point);
        view.set(0, Input::Int(next));
        view.up(if inside { point } else { at(point.x, tabs.y + tabs.height + 30.) });
        assert_eq!(view.state(), [rests, picks], "{start} {next} {options}");
        let shown = view.page.snapshot().unwrap();
        let (_, pill, _) = shown.display.drawing().unwrap().strip_selection(id).unwrap();
        let slot = view.page.strip_slots(id).unwrap()[rests.parse::<usize>().unwrap()];
        let pill = pill.unwrap();
        assert!((pill.x + pill.width / 2. - slot.x - slot.width / 2.).abs() <= 0.5);
    }
}
