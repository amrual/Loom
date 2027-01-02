use super::pointer_tests::{Host, Pointer, at};
use loom_runtime::{
    access::{AccessNode, Allowed, Told},
    controls::{actions::Tap, batch::{Input as Touch, Pinch}, wheel::Phase},
    model::Frame,
    page::AccessAction,
    session::Input,
};

fn surface(yields: bool) -> Pointer {
    Pointer::open(&format!(r#"
        state presses = 0
        state drags = 0
        state scrolls = 0
        state pinches = 0
        state cancels = 0
        state taps = 0
        ZStack(alignment: .topLeading) {{
            Rect().frame(width: 400, height: 300)
                .onDrag {{ drags += 1 }}
                .onPress {{ if pressed {{ presses += 1 }} }}
                .onMagnify {{
                    pinches += 1
                    if cancelled {{ cancels += 1 }}
                }}
                .onScroll {{ scrolls += 1 }}
                .yieldsToControls({yields})
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap {{ taps += 1 }}
            ScrollView {{ Rect().frame(width: 80, height: 400) }}.frame(width: 80, height: 100).margin(leading: 250, top: 50)
        }}
    "#))
}

const CONTROL: (f64, f64) = (130., 70.);
const SCROLLING: (f64, f64) = (280., 90.);
const EMPTY: (f64, f64) = (20., 250.);

fn count(view: &Pointer, slot: usize) -> u32 {
    view.state()[slot].parse().unwrap()
}

impl Pointer {
    fn pinch(&mut self, (x, y): (f64, f64), phase: Phase, amount: f64) {
        self.send(&[Touch::Pinch { kind: Pinch::Magnify, point: at(x, y), phase, amount }]);
    }

    fn wheel(&mut self, (x, y): (f64, f64)) {
        self.surface.now += 1.;
        let (phase, momentum) = (Phase::None, Phase::None);
        self.send(&[Touch::Wheel { point: at(x, y), dx: 0., dy: 5., phase, momentum, precise: true, modifiers: 0, inverted: false }]);
    }

    fn keys(&mut self, name: &str, keys: &[&str]) {
        let instance = self.named(name);
        self.send(&[Touch::Focus(Some(instance))]);
        keys.iter().for_each(|key| self.send(&[Touch::Key(key)]));
    }

    fn settle(&mut self) {
        self.surface.now += 1.;
        self.send(&[Touch::ReportSteps]);
    }

    fn node(&self, name: &str) -> (u32, AccessNode) {
        let instance = self.named(name);
        let access = self.page.snapshot().unwrap().access;
        let row = access.iter().position(|node| node.instance == instance).unwrap_or_else(|| panic!("{name}: {:?}", access.iter().map(|node| (node.instance, &node.label)).collect::<Vec<_>>()));
        (row as u32, access[row].clone())
    }

    fn act(&mut self, name: &str, action: AccessAction) -> bool {
        let (row, _) = self.node(name);
        let revision = self.page.snapshot().unwrap().revision;
        self.page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap()
    }

    fn told(&mut self, name: &str) -> Told {
        let instance = self.named(name);
        let area = Frame { x: 0., y: 0., width: 300., height: 400. };
        let rows = self.page.told(&Host, area, &mut Host).unwrap().unwrap();
        rows.into_iter().find(|row| row.instance == instance).unwrap()
    }
}

#[test]
fn a_surface_that_yields_leaves_presses_and_drags_to_the_controls_above_it() {
    for (yields, points, expected) in [(true, CONTROL, 0), (true, SCROLLING, 0), (true, EMPTY, 1), (false, CONTROL, 1), (false, SCROLLING, 1)] {
        let mut view = surface(yields);
        view.down(at(points.0, points.1));
        assert_eq!(count(&view, 0), expected, "press {yields} {points:?}");
        view.drag(at(points.0 + 10., points.1));
        assert_eq!(count(&view, 1), expected, "drag {yields} {points:?}");
        view.up(at(points.0 + 10., points.1));
    }
}

#[test]
fn a_scrolling_surface_yields_only_to_a_scroll_view() {
    for (yields, point, expected) in [(true, SCROLLING, 0), (true, CONTROL, 1), (true, EMPTY, 1), (false, SCROLLING, 1)] {
        let mut view = surface(yields);
        view.wheel(point);
        assert_eq!(count(&view, 2), expected, "{yields} {point:?}");
    }
}

#[test]
fn a_pinch_yields_and_tells_when_it_is_cancelled() {
    let mut view = surface(true);
    view.pinch(CONTROL, Phase::Began, 0.1);
    assert_eq!(count(&view, 3), 0);
    view.send(&[Touch::CancelPinches]);
    view.pinch(EMPTY, Phase::Began, 0.1);
    view.pinch(EMPTY, Phase::Cancelled, 0.);
    assert_eq!((count(&view, 3), count(&view, 4)), (2, 1));
    view.pinch(EMPTY, Phase::Began, 0.1);
    view.pinch(EMPTY, Phase::Ended, 0.);
    assert_eq!(count(&view, 4), 1);
}

#[test]
fn a_menu_surface_yields_to_a_control_without_a_menu() {
    let page = |yields: bool| Pointer::open(&format!(r#"
        ZStack(alignment: .topLeading) {{
            Rect().frame(width: 400, height: 300).onMenu {{ }}.yieldsToControls({yields}).id("surface")
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap {{ }}
            Rect().frame(width: 80, height: 60).margin(leading: 250, top: 50).onTap {{ }}.onMenu {{ }}.id("menuControl")
        }}
    "#));
    let mut view = page(true);
    view.menu(at(130., 70.));
    assert!(view.menus.is_empty());
    view.menu(at(280., 70.));
    view.menu(at(20., 250.));
    assert_eq!(view.menus, [view.named("menuControl"), view.named("surface")]);
    let mut view = page(false);
    view.menu(at(130., 70.));
    assert_eq!(view.menus, [view.named("surface")]);
    let mut view = Pointer::open(r#"
        ZStack(alignment: .topLeading) {
            VStack { Text("Copyable").selectable().frame(width: 400, height: 300) }.onMenu { }.yieldsToControls()
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { }
        }
    "#);
    view.menu(at(130., 70.));
    assert!(view.menus.is_empty());
    view.menu(at(20., 250.));
    assert_eq!(view.menus.len(), 1);
}

#[test]
fn a_view_can_decline_the_keyboard_for_presses_on_it() {
    let mut view = Pointer::open(r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 400, height: 300).onPress { }.takesFocus(false)
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { }
            Rect().frame(width: 80, height: 60).margin(leading: 250, top: 50).onPress { }.takesFocus(true)
        }
    "#);
    assert!(view.page.has_declines_focus().unwrap());
    assert_eq!([(20., 250.), (130., 70.), (280., 70.)].map(|(x, y)| view.page.declines_focus_at(at(x, y)).unwrap()), [true, false, false]);
    let mut view = surface(false);
    assert!(!view.page.has_declines_focus().unwrap());
    assert!(!view.page.declines_focus_at(at(20., 250.)).unwrap());
}

const PRESSES: &str = r#"
    state downs = 0
    state ups = 0
    state lastX = -1.0
    state lastY = -1.0
    state taps = 0
    state drags = 0
    state longs = 0
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
            .onPress {
                if pressed { downs += 1 } else { ups += 1 }
                lastX = x
                lastY = y
            }
            .onTap { taps += 1 }
            .onDrag { drags += 1 }
            .onLongPress { longs += 1 }
        Rect().frame(width: 80, height: 60).margin(leading: 250, top: 50).onTap { taps += 10 }
    }
"#;

#[test]
fn a_still_click_presses_releases_and_taps() {
    let mut view = Pointer::open(PRESSES);
    view.down(at(130., 70.));
    assert_eq!(view.state(), ["1", "0", "30", "20", "0", "0", "0"]);
    view.up(at(130., 70.));
    assert_eq!(view.state(), ["1", "1", "30", "20", "1", "0", "0"]);
}

#[test]
fn a_release_arrives_after_a_drag_and_outside_the_view() {
    let mut view = Pointer::open(PRESSES);
    view.down(at(130., 70.));
    view.drag(at(330., 200.));
    assert_eq!(view.state(), ["1", "0", "30", "20", "0", "1", "0"]);
    view.up(at(330., 200.));
    assert_eq!(view.state(), ["1", "1", "230", "150", "0", "2", "0"]);
}

#[test]
fn a_view_without_the_handler_only_taps() {
    let mut view = Pointer::open(PRESSES);
    view.click(at(270., 70.));
    assert_eq!(view.state(), ["0", "0", "-1", "-1", "10", "0", "0"]);
}

#[test]
fn an_unfinished_press_ends_when_another_begins_or_the_page_loses_it() {
    let mut view = Pointer::open(PRESSES);
    view.down(at(130., 70.));
    view.down(at(130., 70.));
    assert_eq!(view.state()[..2], ["2", "1"]);
    view.send(&[Touch::PressHandlerEnd { point: None }]);
    assert_eq!(view.state()[..4], ["2", "2", "30", "20"]);
    view.send(&[Touch::PressHandlerEnd { point: Some(at(130., 70.)) }]);
    assert_eq!(view.state()[..2], ["2", "2"]);
}

const PENDING: u32 = 0;

fn busy(body: &str) -> Pointer {
    Pointer::open(&format!("state pending = false\nstate taps = 0\nstate rowTaps = 0\nstate on = false\n{body}"))
}

fn row(modifier: &str) -> Pointer {
    busy(&format!(r#"
        ZStack(alignment: .topLeading) {{
            HStack {{
                Text("Revoke").id("title")
                Spacer()
                Toggle(value: on).onTap {{ taps += 10 }}.id("switch")
            }}.frame(width: 260, height: 44).margin(leading: 20, top: 20).onTap {{ rowTaps += 1 }}{modifier}.id("row")
            HStack {{ Toggle(value: on).onTap {{ taps += 10 }}.id("alone") }}.frame(width: 60, height: 30).margin(leading: 20, top: 200){modifier}
            Rect().frame(width: 32, height: 32).margin(leading: 20, top: 100).onTap {{ taps += 1 }}.id("other")
        }}
    "#))
}

#[test]
fn a_busy_view_ignores_clicks_on_itself_and_its_children() {
    let mut view = row(".busy(pending)");
    let (title, switch, other) = (at(60., 42.), at(262., 42.), at(36., 116.));
    view.click(title);
    view.click(switch);
    assert_eq!(view.state()[1..3], ["10", "1"]);
    view.set(PENDING, Input::Bool(true));
    view.click(title);
    view.click(switch);
    assert_eq!(view.state()[1..3], ["10", "1"]);
    view.click(other);
    assert_eq!(view.state()[1..3], ["11", "1"]);
    view.set(PENDING, Input::Bool(false));
    view.click(title);
    assert_eq!(view.state()[1..3], ["11", "2"]);
}

#[test]
fn a_busy_view_ignores_keys_and_a_screen_reader() {
    let mut view = row(".busy(pending)");
    view.keys("row", &["space", "return"]);
    assert!(view.act("row", AccessAction::Press));
    assert!(view.act("alone", AccessAction::Press));
    assert_eq!(view.state()[1..3], ["10", "3"]);
    view.set(PENDING, Input::Bool(true));
    view.keys("row", &["space", "return"]);
    assert!(!view.act("row", AccessAction::Press));
    assert!(!view.act("alone", AccessAction::Press));
    assert_eq!(view.state()[1..3], ["10", "3"]);
}

#[test]
fn arrow_keys_do_not_move_a_busy_slider() {
    let mut view = busy(r#"
        state level = 0.5
        state step = 1
        VStack {
            Slider(value: $level).frame(width: 200, height: 30).id("slider")
            StepSlider(value: step, steps: ["A", "B", "C"]).padding(h: 14, v: 12).frame(width: 200).onChange { step = newValue }.id("steps")
        }.busy(pending)
    "#);
    let start = view.state();
    view.set(PENDING, Input::Bool(true));
    view.keys("slider", &["right"]);
    view.keys("steps", &["right"]);
    assert_eq!(view.state()[4..], start[4..]);
    view.set(PENDING, Input::Bool(false));
    view.keys("slider", &["right"]);
    view.keys("steps", &["right"]);
    assert_ne!(view.state()[4], start[4]);
    assert_eq!(view.state()[5], "2");
}

#[test]
fn a_screen_reader_asks_a_busy_parent_again_at_each_action() {
    let mut view = busy(r#"
        VStack {
            Text("Size").id("size")
                .onTap { taps += 1 }
                .onMenu { taps += 1 }
                .accessibilityAdjustable(increment: { taps += 1 }, decrement: { taps += 1 })
                .accessibilityAction("Reset") { taps += 1 }
        }.busy(pending)
    "#);
    let actions = [AccessAction::Press, AccessAction::Menu(None), AccessAction::Increment, AccessAction::Decrement, AccessAction::Named(0)];
    for (pending, taps) in [(true, "0"), (false, "5"), (true, "5")] {
        view.set(PENDING, Input::Bool(pending));
        for action in actions {
            assert_eq!(view.act("size", action), !pending, "{action:?}");
        }
        assert_eq!(view.state()[1], taps);
    }
}

#[test]
fn a_clicked_segment_is_the_pressed_element_of_the_page() {
    let mut view = busy(r#"
        state side = 0
        VStack { Segments(titles: ["A", "B"], binding: $side).frame(width: 200, height: 40).id("tabs") }
    "#);
    let tabs = view.drawn("tabs");
    view.click(at(tabs.x + tabs.width * 0.75, tabs.y + tabs.height / 2.));
    assert_eq!(view.state()[4], "1");
    let instance = view.named("tabs");
    assert_eq!(view.page.activated(), Some(view.page.snapshot().unwrap().session.instances()[instance as usize].identity));
}

#[test]
fn picking_a_segment_runs_its_own_tap_but_not_its_parents() {
    let document = super::motion_tests::test_document(r#"
        state own = 0
        state parent = 0
        VStack {
            VStack { Segments(titles: ["A", "B"], selected: 0).onTap { own += 1 }.id("s") }.onTap { parent += 1 }
        }
    "#);
    let mut view = Pointer::load(document, loom_runtime::model::Trust::Untrusted, 300., 200.);
    let instance = view.named("s");
    view.send(&[Touch::Pick { instance, index: 1 }]);
    assert_eq!(view.state(), ["1", "0"]);
}

#[test]
fn links_and_segments_wait_for_a_busy_parent() {
    let link = r#"VStack { Text("[Terms](terms)").markdown().onLink { taps += 1 }.id("part") }.busy(pending)"#;
    let tabs = r#"VStack {
        Segments(titles: [["id": "a", "title": "One"], ["id": "b", "title": "Two"]], selected: 0).onTap { taps += 1 }.onMenu { taps += 1 }.id("part")
    }.busy(pending)"#;
    let cases: [(&str, &[AccessAction]); 2] = [(link, &[AccessAction::Link(0)]), (tabs, &[AccessAction::Segment(1), AccessAction::Menu(Some(1))])];
    for (source, actions) in cases {
        let mut view = busy(source);
        for pending in [true, false] {
            view.set(PENDING, Input::Bool(pending));
            for &action in actions {
                assert_eq!(view.act("part", action), !pending, "{action:?}");
            }
            assert_eq!(count(&view, 1) as usize, if pending { 0 } else { actions.len() });
        }
    }
}

#[test]
fn a_busy_part_opens_the_menu_of_its_parent() {
    let mut view = busy(r#"VStack { Text("Size").busy(true).id("size") }.onMenu { taps += 1 }"#);
    let told = view.told("size");
    assert!(told.allowed == Allowed::MENU && told.value.is_empty());
    assert!(view.act("size", AccessAction::Menu(None)));
    assert_eq!(view.state()[1], "1");
    for source in [r#"VStack { Text("Size").id("size") }.onMenu { taps += 1 }.busy(true)"#, r#"VStack { Text("Size").disabled(true).busy(true).id("size") }.onMenu { taps += 1 }"#] {
        let mut view = busy(source);
        assert!(view.told("size").allowed == Allowed::default());
        assert!(!view.act("size", AccessAction::Menu(None)));
        assert_eq!(view.state()[1], "0");
    }
}

#[test]
fn a_busy_view_keeps_its_look_and_says_that_it_loads() {
    let mut view = busy(r##"
        VStack {
            HStack { Text("Log Out All Websites") }
                .frame(width: 280, height: 44).background("#336699").onTap { rowTaps += 1 }
                .accessibility("Log Out All Websites", value: "3").busy(pending).id("row")
            HStack { Text("Revoke"); Toggle(value: on).onTap { taps += 10 }.id("switch") }.busy(pending)
        }
    "##);
    let look = view.colors("row");
    let switch = view.told("switch").on;
    assert!(!look.is_empty() && switch == Some(false));
    for (pending, value) in [(false, "3"), (true, "3, Loading"), (false, "3")] {
        view.set(PENDING, Input::Bool(pending));
        let row = view.told("row");
        assert_eq!((row.value.as_str(), view.node("row").1.enabled), (value, true));
        assert_eq!(view.told("switch").on, switch);
        assert_eq!(view.colors("row"), look);
        assert_eq!(view.page.shows_busy().unwrap(), pending);
    }
}

#[test]
fn a_page_knows_when_something_on_it_is_busy() {
    for (modifier, shown) in [("", [false; 3]), (".busy(pending)", [false, true, false]), (".busy(true)", [true; 3])] {
        let mut view = row(modifier);
        for (pending, shown) in [false, true, false].into_iter().zip(shown) {
            view.set(PENDING, Input::Bool(pending));
            assert_eq!(view.page.shows_busy().unwrap(), shown, "{modifier} {pending}");
        }
    }
}

#[test]
fn a_press_begun_before_the_wait_changes_nothing_on_release() {
    let mut view = busy(r#"
        state step = 0
        state tab = 0
        VStack {
            StepSlider(value: step, steps: ["A", "B", "C"]).padding(h: 14, v: 12).frame(width: 200).onChange { step = newValue }.id("steps")
            Segments(titles: ["A", "B", "C"], binding: $tab).frame(width: 200, height: 40).id("tabs")
        }.busy(pending)
    "#);
    let (track, tabs) = (view.drawn("steps"), view.drawn("tabs"));
    let third = at(track.x + track.width - 30., track.y + track.height / 2. + 12.);
    let last = at(tabs.x + tabs.width * 5. / 6., tabs.y + tabs.height / 2.);
    for point in [third, last] {
        view.down(point);
        view.set(PENDING, Input::Bool(true));
        view.up(point);
        view.settle();
        view.set(PENDING, Input::Bool(false));
    }
    assert_eq!(view.state()[4..], ["0", "0"]);
    view.click(third);
    view.click(last);
    view.settle();
    assert_eq!(view.state()[4..], ["2", "2"]);
}
