use crate::{desktop_input::Screen, pointer::surface};
use loom_runtime::{
    controls::{
        Point,
        batch::{Input as Touch, Pinch},
        keyboard::{COMMAND, OPTION, SHIFT},
        wheel::Phase,
    },
    identity::InstanceId,
    session::Input,
};

fn open(source: &str, width: f64, height: f64) -> Screen {
    Screen::open(source, surface(width, height))
}

fn square(source: &str) -> Screen {
    open(source, 100., 100.)
}

impl Screen {
    fn dragged(&mut self, points: &[(f64, f64)], clicks: u32) -> Vec<String> {
        self.take();
        self.down_again(points[0].0, points[0].1, clicks);
        for &(x, y) in &points[1..] {
            self.drag_to(x, y);
        }
        let &(x, y) = points.last().unwrap();
        self.up_again(x, y, clicks);
        self.take()
    }

    fn twice(&mut self, x: f64, y: f64) -> Vec<String> {
        self.take();
        for clicks in [1, 2] {
            self.click_again(x, y, clicks);
        }
        self.frame_at(self.now + 0.42);
        self.take()
    }

    fn pinch(&mut self, x: f64, y: f64, phase: Phase) {
        self.input(&[Touch::Pinch { kind: Pinch::Magnify, point: Point { x, y }, phase, amount: 0. }]);
    }

    fn searched(&mut self, x: f64, y: f64) -> Option<InstanceId> {
        self.page.search_press(Point { x, y }, 1.).unwrap().map(|(field, _)| field)
    }

    fn turn_to(&mut self, time: f64, name: &str, on: bool) {
        self.set(name, Input::Bool(on));
        self.frame_at(time);
    }
}

fn releases_only(modifier: &str) {
    let source = format!(
        r#"
        state locked = false
        Button {{ Text("Send") }}.frame(width: 100, height: 100).{modifier}(locked)
            .onPress {{ emit("press", pressed) }}.onTap {{ emit("tap") }}
            .onDoubleTap {{ emit("double") }}.onLongPress {{ emit("hold") }}"#
    );
    for (clicks, delay, again) in [(1, 0.2, false), (2, 0.2, false), (1, 0.4, false), (1, 0.2, true), (1, 0.4, true)] {
        let mut screen = square(&source);
        screen.down_again(50., 50., clicks);
        screen.turn_to(0.1, "locked", true);
        assert!(screen.page.hold_deadline().is_none());
        if again {
            screen.turn_to(0.15, "locked", false);
        }
        screen.hold_until(50., 50., delay);
        screen.up_again(50., 50., clicks);
        assert_eq!(screen.take(), ["press true", "press false"], "{clicks} {delay} {again}");
        screen.turn_to(1., "locked", false);
        screen.click(50., 50.);
        assert_eq!(screen.events, ["press true", "press false", "tap"], "{clicks} {delay} {again}");
    }
}

#[test]
fn disabling_a_pressed_button_only_releases_the_press() {
    releases_only("disabled");
}

#[test]
fn a_pressed_button_that_turns_busy_only_releases_the_press() {
    releases_only("busy");
}

#[test]
fn a_disabled_view_does_not_double_tap_or_long_press() {
    let mut screen = square(
        r#"
        HStack { Text("Details") }.frame(width: 100, height: 100).disabled(true)
            .onTap { emit("explain") }.onDoubleTap { emit("double") }.onLongPress { emit("hold") }"#,
    );
    screen.down_again(50., 50., 2);
    screen.hold_until(50., 50., 0.4);
    screen.up_again(50., 50., 2);
    assert_eq!(screen.events, ["explain"]);
}

#[test]
fn a_double_tap_or_press_only_view_does_not_swallow_the_tap_around_it() {
    let mut screen = square(
        r#"
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 50).onDoubleTap { emit("like") }
            Rect().frame(width: 100, height: 50).onPress { emit("press", pressed) }
        }.onTap { emit("open") }"#,
    );
    screen.click(50., 25.);
    screen.click(50., 75.);
    assert_eq!(screen.events, ["open", "press true", "press false", "open"]);
}

#[test]
fn a_disabled_row_can_still_explain_why_it_is_disabled() {
    let mut screen = square(
        r#"
        HStack { Text("Details") }.frame(width: 100, height: 100)
            .disabled(true).onTap { emit("explain") }"#,
    );
    screen.click(50., 50.);
    assert_eq!(screen.events, ["explain"]);
}

#[test]
fn a_filter_preserves_typing_but_a_control_above_it_takes_focus() {
    let mut screen = open(
        r#"
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40)
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().frame(height: 40).takesFocus(false).onTap { emit("filter") }
                Rect().frame(width: 40, height: 40).onTap { emit("above") }
            }
            Rect().fillWidth().frame(height: 40).onTap { emit("query", query) }
        }"#,
        200.,
        120.,
    );
    for (point, letters) in [((100., 20.), "ab"), ((100., 60.), "cd"), ((20., 60.), "ef")] {
        screen.tap(point.0, point.1);
        screen.write(letters);
    }
    screen.tap(100., 100.);
    assert_eq!(screen.events, ["filter", "above", "query abcd"]);
}

#[test]
fn presses_and_double_taps_report_the_point() {
    let mut screen = square(
        r#"
        Rect().frame(width: 40, height: 40).margin(leading: 30, top: 10)
            .onPress { emit("press", pressed, x, y) }
            .onDoubleTap { emit("double", x, y) }"#,
    );
    screen.down(40., 30.);
    screen.drag_to(90., 5.);
    screen.up(90., 5.);
    assert_eq!(screen.take(), ["press true 10 20", "press false 60 -5"]);
    screen.click_again(40., 30., 2);
    assert_eq!(screen.take(), ["press true 10 20", "press false 10 20", "double 10 20"]);
    screen.down(40., 30.);
    screen.drag_to(90., 5.);
    screen.move_to(40., 30.);
    screen.down(40., 30.);
    assert_eq!(screen.events, ["press true 10 20", "press false 60 -5", "press true 10 20"]);
}

#[test]
fn a_press_is_released_after_a_long_press() {
    let mut screen = square(
        r#"
        Rect().frame(width: 100, height: 100)
            .onPress { emit("press", pressed) }
            .onLongPress { emit("hold") }
            .onTap { emit("tap") }"#,
    );
    screen.down(50., 50.);
    screen.drag_to(52., 52.);
    screen.hold_until(52., 52., 0.349);
    assert_eq!(screen.events, ["press true"]);
    screen.hold_until(52., 52., 0.35);
    assert_eq!(screen.events, ["press true", "hold"]);
    screen.up(52., 52.);
    assert_eq!(screen.events, ["press true", "hold", "press false"]);
}

#[test]
fn a_view_is_pressed_with_the_control_inside_it() {
    let controls: [(&str, &[&str]); 8] = [
        ("Rect().onTap { emit(\"tap\") }", &["press true", "press false", "tap"]),
        ("Button(\"Open\") { emit(\"tap\") }", &["press true", "press false", "tap"]),
        ("Toggle(false).onChange { emit(\"on\", newValue) }", &["press true", "press false", "on true"]),
        ("Slider(0, min: 0, max: 100).onChange { emit(\"slide\", newValue) }", &["press true", "slide 50", "press false"]),
        ("Rect().onTap { emit(\"tap\") }.busy(true)", &["press true", "press false"]),
        ("Rect().onTap { emit(\"explain\") }.onPress { emit(\"off\") }.disabled(true)", &["press true", "press false", "explain"]),
        ("Rect().onPress { emit(\"inner\", pressed) }", &["inner true", "inner false"]),
        ("TextField(\"Name\")", &[]),
    ];
    for (control, expected) in controls {
        let source = format!("VStack {{ {control}.frame(width: 100, height: 100) }}.onPress {{ emit(\"press\", pressed) }}");
        let mut screen = square(&source);
        screen.click(50., 50.);
        assert_eq!(screen.events, expected, "{control}");
    }
}

#[test]
fn a_press_that_leaves_a_control_is_released_on_the_view_around_it() {
    let source = r#"
        VStack { Rect().frame(width: 40, height: 40).onTap { emit("tap") } }.padding(20)
            .onPress { emit("press", pressed, x, y) }"#;
    let mut screen = open(source, 80., 80.);
    screen.down(30., 40.);
    screen.drag_to(70., 5.);
    screen.up(70., 5.);
    assert_eq!(screen.events, ["press true 30 40", "press false 70 5"]);
}

#[test]
fn a_press_yields_only_to_a_control_above_the_view() {
    let around: &[&str] = &["press true", "press false", "above"];
    for (modifier, above) in [("", around), (".yieldsToControls()", &["above"])] {
        let mut screen = square(&format!(
            r#"
            ZStack(alignment: .topLeading) {{
                VStack {{ Rect().frame(width: 100, height: 100).onTap {{ emit("inside") }} }}.onPress {{ emit("press", pressed) }}{modifier}
                Rect().frame(width: 40, height: 40).onTap {{ emit("above") }}
            }}"#
        ));
        for (at, expected) in [(20., above), (70., &["press true", "press false", "inside"])] {
            screen.click(at, at);
            assert_eq!(screen.take(), expected, "{modifier} {at}");
        }
    }
}

#[test]
fn a_press_is_released_on_its_own_row_after_the_list_scrolls() {
    let source = r#"
        ScrollView { List(spacing: 0) { for row in range(200) key row {
            VStack { Rect().frame(width: 100, height: 40).onLongPress { emit("hold", row) } }.onPress { emit("press", row, pressed) }
        } } }"#;
    let mut screen = open(source, 100., 200.);
    screen.down(50., 20.);
    screen.hold_until(50., 20., 1.);
    screen.scroll(Point { x: 50., y: 20. }, 0., -4000., true);
    screen.frame_at(2.);
    screen.up(50., 20.);
    assert_eq!(screen.events, ["press 0 true", "hold 0", "press 0 false"]);
}

#[test]
fn moving_three_points_cancels_a_long_press() {
    let mut screen = square(r#"Rect().frame(width: 100, height: 100).onLongPress { emit("hold") }"#);
    screen.down(50., 50.);
    screen.drag_to(50., 53.);
    screen.hold_until(50., 53., 1.);
    assert!(screen.events.is_empty());
}

#[test]
fn a_second_press_starts_its_own_delay() {
    let mut screen = square(r#"Rect().frame(width: 100, height: 100).onLongPress(delay: 0.5) { emit("hold") }"#);
    screen.down(50., 50.);
    screen.hold_until(50., 50., 0.25);
    screen.down(50., 50.);
    screen.hold_until(50., 50., 0.6);
    assert!(screen.events.is_empty());
    screen.hold_until(50., 50., 0.75);
    assert_eq!(screen.events, ["hold"]);
}

#[test]
fn a_tap_lists_the_held_modifiers() {
    let mut screen = square(
        r#"
        Rect().frame(width: 100, height: 100)
            .onTap { emit("tap", contains(modifiers, "shift"), join(modifiers, "+")) }"#,
    );
    let point = Point { x: 50., y: 50. };
    for mask in [0, SHIFT, OPTION, COMMAND, SHIFT | OPTION | COMMAND] {
        screen.input_with(&[Touch::ClickPress { point, clicks: 1 }], mask);
        screen.input_with(&[Touch::Release { point, window_local: None, cancelled: false }], mask);
    }
    assert_eq!(screen.events, ["tap false ", "tap true shift", "tap false option", "tap false cmd", "tap true shift+cmd+option"]);
}

#[test]
fn a_double_click_passes_the_point_and_still_taps() {
    let source = r#"
        VStack {
            Rect().frame(width: 100, height: 100)
                .onDoubleTap { emit("double", x, y) }
                .onTap { emit("tap") }
        }.padding(20)"#;
    let mut screen = open(source, 140., 140.);
    assert_eq!(screen.twice(50., 60.), ["tap", "double 30 40", "tap"]);
}

#[test]
fn a_double_click_in_a_control_is_not_a_double_tap_of_the_view_around_it() {
    let source = r#"
        state name = "Alice"
        state tab = 0
        state size = 0
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onTap { emit("tap") }
            TextField("Name", text: $name).frame(width: 200, height: 40)
            Segments(titles: ["One", "Two"], binding: $tab).frame(width: 200, height: 40)
            StepSlider(value: size, steps: ["S", "M", "L"]).padding(h: 14, v: 12).frame(width: 200, height: 70).onChange { size = newValue; emit("size", newValue) }
        }
        .onDoubleTap { emit("double", x, y) }"#;
    let mut screen = open(source, 200., 190.);
    assert_eq!(screen.twice(100., 20.), ["tap", "double 100 20", "tap"]);
    assert!(screen.twice(100., 60.).is_empty());
    assert!(screen.twice(100., 100.).is_empty());
    assert_eq!(screen.twice(100., 167.), ["size 1"]);
}

const TAPS: &str = r#"Rect().frame(width: 200, height: 200).onTap { emit("tap") }.onDoubleTap { emit("double") }"#;

#[test]
fn a_press_that_moved_three_points_does_not_tap() {
    let mut screen = open(TAPS, 200., 200.);
    let (start, near, far) = ((100., 100.), (102., 100.), (112., 100.));
    assert_eq!(screen.dragged(&[start, near], 1), ["tap"]);
    assert!(screen.dragged(&[start, (103., 100.)], 1).is_empty());
    assert!(screen.dragged(&[start, far, start], 1).is_empty());
    assert_eq!(screen.dragged(&[start, near], 2), ["double", "tap"]);
    assert!(screen.dragged(&[start, far, start], 2).is_empty());
    assert_eq!(screen.dragged(&[start], 1), ["tap"]);
    screen.down(100., 100.);
    screen.up(112., 100.);
    assert_eq!(screen.events, ["tap"]);
}

#[test]
fn the_threshold_of_a_drag_view_counts_for_the_taps_it_covers() {
    let source = r#"
        HStack(spacing: 0) {
            VStack { Rect().frame(width: 100, height: 200).onTap { emit("inside") } }.onDrag { emit("drag", ended) }.dragThreshold(10)
            Rect().frame(width: 100, height: 200).onTap { emit("beside") }
        }"#;
    let mut screen = open(source, 200., 200.);
    assert_eq!(screen.dragged(&[(50., 100.), (56., 100.)], 1), ["inside"]);
    assert_eq!(screen.dragged(&[(50., 100.), (60., 100.)], 1), ["drag false", "drag true"]);
    assert!(screen.dragged(&[(150., 100.), (156., 100.)], 1).is_empty());
}

#[test]
fn a_view_that_leaves_during_its_press_silences_no_other() {
    let source = r#"
        state covered = true
        ZStack { Rect().onPress { emit("below", pressed) }; if covered { Rect().onPress { covered = false } } }"#;
    let mut screen = open(source, 200., 200.);
    screen.down(100., 100.);
    screen.frame_at(1.);
    screen.up(100., 100.);
    assert_eq!(screen.dragged(&[(100., 100.)], 1), ["below true", "below false"]);
}

#[test]
fn a_dragged_toggle_still_turns() {
    let source = "state on = false\nToggle(isOn: $on).frame(width: 200, height: 200).onChange { emit(\"on\", newValue) }";
    let mut screen = open(source, 200., 200.);
    assert_eq!(screen.dragged(&[(40., 100.), (160., 100.)], 1), ["on true"]);
    assert_eq!(screen.dragged(&[(160., 100.), (40., 100.)], 1), ["on false"]);
}

#[test]
fn a_long_press_looks_at_the_pointer_when_it_starts() {
    let moves: [(&[f64], &[&str]); 3] = [(&[102.5, 100.], &["hold"]), (&[102.5], &[]), (&[105., 100.], &[])];
    for (moves, expected) in moves {
        let mut screen = open(r#"Rect().frame(width: 200, height: 200).onLongPress { emit("hold") }"#, 200., 200.);
        screen.down(100., 100.);
        for &y in moves {
            screen.drag_to(100., y);
        }
        screen.hold_until(100., *moves.last().unwrap(), 1.);
        assert_eq!(screen.events, expected, "{moves:?}");
    }
}

#[test]
fn a_view_disabled_or_busy_during_the_hold_runs_no_long_press() {
    for modifier in ["disabled", "busy"] {
        let source = format!("state waits = false\nRect().frame(width: 200, height: 200).onLongPress {{ emit(\"hold\") }}.{modifier}(waits)");
        let mut screen = open(&source, 200., 200.);
        for (waits, expected) in [(true, &[][..]), (false, &["hold"])] {
            let time = screen.now;
            screen.down(100., 100.);
            screen.turn_to(time + 0.1, "waits", waits);
            screen.hold_until(100., 100., time + 1.);
            assert_eq!(screen.take(), expected, "{modifier}");
            screen.up(100., 100.);
            screen.turn_to(time + 2., "waits", false);
        }
    }
}

#[test]
fn a_view_with_a_press_takes_the_gestures_of_the_view_below() {
    let source = r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200)
                .onDrag { emit("drag", ended) }.onMenu { emit("menu") }.onMagnify { emit("pinch", ended) }.yieldsToControls()
            Rect().frame(width: 60, height: 60).onPress { emit("press", pressed) }
        }"#;
    let mut screen = open(source, 200., 200.);
    let mut gestures = |at: f64| {
        let mut seen = screen.dragged(&[(at, at), (at + 20., at)], 1);
        screen.right_click(at, at);
        screen.pinch(at, at, Phase::Began);
        screen.pinch(at, at, Phase::Ended);
        seen.append(&mut screen.take());
        seen
    };
    assert_eq!(gestures(30.), ["press true", "press false"]);
    assert_eq!(gestures(100.), ["drag false", "drag true", "menu", "pinch false", "pinch true"]);
}

#[test]
fn a_view_with_a_press_above_a_filter_takes_the_focus() {
    let source = r#"
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40)
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().frame(height: 40).takesFocus(false)
                Rect().frame(width: 40, height: 40).onPress { }
            }
            Rect().fillWidth().frame(height: 120).takesFocus(false).onTap { emit("query", query) }
        }"#;
    let mut screen = open(source, 200., 200.);
    screen.tap(100., 20.);
    screen.write("ab");
    screen.tap(100., 60.);
    screen.write("cd");
    screen.tap(100., 140.);
    screen.tap(20., 60.);
    screen.write("ef");
    screen.tap(100., 140.);
    assert_eq!(screen.events, ["query abcd", "query abcd"]);
}

#[test]
fn segments_disabled_during_a_press_keep_their_selection() {
    let source = r#"
        state locked = false
        state tab = 0
        Segments(titles: ["First", "Second"], binding: $tab).frame(width: 200, height: 100).disabled(locked).onChange { emit("tab", newValue) }"#;
    let mut screen = open(source, 200., 100.);
    screen.down(150., 50.);
    screen.turn_to(1., "locked", true);
    screen.up(150., 50.);
    assert!(screen.events.is_empty());
    screen.turn_to(2., "locked", false);
    screen.click(150., 50.);
    assert_eq!(screen.events, ["tab 1"]);
}

#[test]
fn a_held_view_stays_pressed_until_the_button_is_released() {
    let source = r##"VStack { Rect().fill("#ff0000").frame(width: 100, height: 100).onTap { emit("tap") }.onLongPress { emit("hold") } }"##;
    let mut screen = open(source, 200., 200.);
    screen.page.set_scene_only(true);
    screen.surface.resources += 1;
    screen.down(100., 100.);
    screen.hold_until(100., 100., 1.);
    let shows = |screen: &mut Screen| {
        let time = screen.now;
        screen.frame_at(time);
        screen.frame_at(time + 0.5);
        screen.dims()
    };
    assert!(shows(&mut screen));
    screen.up(100., 100.);
    assert!(!shows(&mut screen));
    assert_eq!(screen.events, ["hold"]);
    screen.down(100., 100.);
    screen.hold_until(100., 100., 3.);
    screen.drag_to(199., 199.);
    assert!(!shows(&mut screen));
    screen.drag_to(100., 100.);
    assert!(shows(&mut screen));
    screen.up(100., 100.);
    assert!(!shows(&mut screen));
    assert_eq!(screen.events, ["hold", "hold"]);
}

#[test]
fn a_view_above_natives_takes_the_press_from_the_control_under_it() {
    for (control, x) in [
        ("SearchField(\"Find\")", 60.),
        ("TokenField(\"To\", text: $text, tokens: [])", 60.),
        ("ColorPicker(color: \"#ff0000\").onChange { emit(\"color\") }", 60.),
        ("TimePicker(time: [\"hours\": 9, \"minutes\": 5])", 160.),
        ("CodeField(count: 2)", 60.),
        ("KeyEntry(text: \"12\", selection: [0, 0]).onChange { emit(\"entry\") }", 60.),
        ("TextField(\"Name\")", 60.),
    ] {
        let source = format!(
            r##"
            state text = ""
            ZStack {{
                {control}.frame(width: 200, height: 100)
                Rect().fill("#336699").frame(width: 200, height: 100).onTap {{ emit("button") }}.aboveNatives()
            }}"##
        );
        let mut screen = open(&source, 200., 100.);
        screen.tap(x, 50.);
        assert_eq!(screen.events, ["button"], "{control}");
        assert!(!screen.edits(), "{control}");
    }
}

#[test]
fn two_clicks_on_a_bound_control_see_the_previous_change() {
    for (source, events) in [
        (r#"state tab = 1
            Segments(titles: ["A", "B"], binding: $tab).frame(width: 200, height: 100)
                .onChange { emit("changed", tab, newValue) }.onTap { emit("tap") }"#,
            &["changed 0 0", "tap", "tap"][..]),
        (r#"state enabled = false
            Toggle(isOn: $enabled).frame(width: 200, height: 100).onChange { emit("changed", enabled) }"#,
            &["changed true", "changed false"][..]),
    ] {
        let mut screen = Screen::open(source, surface(200., 100.));
        screen.click(50., 50.);
        screen.click(50., 50.);
        assert_eq!(screen.take(), events);
    }
}

#[test]
fn the_visible_alternative_alone_reports_appearance() {
    let source = r#"ViewThatFits {
        HStack { Text("wide").onAppear { emit("wide") }.onDisappear { emit("hideWide") } }.frame(minWidth: 500)
        Text("narrow").onAppear { emit("narrow") }.onDisappear { emit("hideNarrow") }
    }"#;
    let mut screen = Screen::initial(source, surface(200., 100.));
    screen.hear();
    assert_eq!(screen.take(), ["narrow"]);
    screen.surface.viewport.width = 600.;
    screen.frame_at(1.);
    screen.frame_at(2.);
    assert_eq!(screen.take(), ["hideNarrow", "wide"]);
    screen.surface.viewport.width = 200.;
    screen.frame_at(3.);
    assert_eq!(screen.take(), ["hideWide", "narrow"]);
}

#[test]
fn geometry_reports_real_returns_but_stops_layout_feedback() {
    let mut screen = Screen::initial(r#"state bounds = nil
        Rect().fillWidth().fillHeight().geometry($bounds).onChange { emit("width", newValue.width) }"#, surface(200., 100.));
    screen.hear();
    for (frame, width) in [400., 200., 200.].into_iter().enumerate() {
        screen.surface.viewport.width = width;
        screen.frame_at((frame + 1) as f64 / 60.);
    }
    assert_eq!(screen.take(), ["width 200", "width 400", "width 200"]);

    for (width, expected) in [
        ("width", &["width 50", "width 100", "width 50"][..]),
        ("bounds.width == 50 ? 100 : 50", &["width 50", "width 100"][..]),
    ] {
        let source = format!(r#"state width = 50
            state bounds = nil
            HStack {{
                Rect().frame(width: {width}, height: 10).geometry($bounds).onChange {{ emit("width", newValue.width) }}
                Spacer()
            }}"#);
        let mut screen = Screen::initial(&source, surface(200., 100.));
        screen.hear();
        if width == "width" {
            for (time, value) in [(1., 100), (2., 50)] {
                screen.set("width", Input::Int(value));
                screen.frame_at(time);
            }
        } else {
            for time in [0.1, 0.5, 1., 2.] {
                screen.frame_at(time);
            }
        }
        assert_eq!(screen.take(), expected);
    }
}

#[test]
fn scroll_handlers_receive_logical_coordinates() {
    for (modifier, expected) in [
        ("", "scroll -5 3 150 50"),
        (".flipsForRightToLeft()", "scroll -5 3 150 50"),
        (".layoutDirection(.leftToRight)", "scroll 5 3 50 50"),
    ] {
        let source = format!(r#"Rect().frame(width: 200, height: 100){modifier}.onScroll {{ emit("scroll", dx, dy, x, y) }}"#);
        let mut area = surface(200., 100.);
        area.right_to_left = true;
        let mut screen = Screen::open(&source, area);
        screen.scroll(crate::desktop_input::at(50., 50.), 5., 3., true);
        assert_eq!(screen.take(), [expected], "{modifier}");
    }
}

#[test]
fn a_hidden_view_does_not_complete_a_hold_while_transparent_targets_do() {
    let mut seen = Vec::new();
    for (suffix, parent) in [(".hidden(gone)", ""), ("", ".hidden(gone)"), (".opacity(gone ? 0 : 1)", ""), ("", ".opacity(gone ? 0 : 1)")] {
        let source = format!(r#"
state gone = false
ZStack {{ Rect().frame(width: 200, height: 200).onLongPress {{ emit("hold") }}{suffix} }}{parent}
"#);
        let mut screen = open(&source, 200., 200.);
        screen.down(100., 100.);
        screen.turn_to(0.1, "gone", true);
        screen.hold_until(100., 100., 1.);
        seen.push(screen.take());
        screen.up(100., 100.);
        screen.turn_to(2., "gone", false);
        screen.down(100., 100.);
        screen.hold_until(100., 100., 3.);
        assert_eq!(screen.take(), ["hold"]);
        screen.up(100., 100.);
    }
    assert_eq!(seen, [Vec::<String>::new(), vec![], vec!["hold".to_owned()], vec!["hold".to_owned()]]);
}

#[test]
fn an_explicit_long_press_on_a_transparent_target_still_works() {
    let mut screen = open(r#"Rect().frame(width: 200, height: 200).opacity(0).onLongPress { emit("hold") }"#, 200., 200.);
    screen.down(100., 100.);
    screen.hold_until(100., 100., 1.);
    assert_eq!(screen.take(), ["hold"]);
    screen.up(100., 100.);
}

#[test]
fn a_click_and_a_screen_reader_find_the_new_place_while_a_matched_view_moves() {
    let place = "Rect().fill(\"#0000ff\").matchedGeometry(\"m\").accessibility(\"Box\", role: \"button\").frame(width: 40, height: 40)";
    let source = format!(
        "state on = false
        ZStack(alignment: .topLeading) {{
            if on {{ {place}.margin(leading: 150, top: 100).animation(\"linear\", duration: 1).onTap {{ emit(\"tap\") }} }} else {{ {place} }}
        }}.fillWidth().fillHeight()"
    );
    let mut screen = open(&source, 200., 160.);
    screen.set_at(1., "on", Input::Bool(true));
    screen.frame_at(1.1);
    screen.click(20., 20.);
    assert!(screen.events.is_empty(), "{:?}", screen.events);
    screen.click(170., 120.);
    assert_eq!(screen.events, ["tap"]);
    let boxes: Vec<_> = screen.spoken_rows().iter().map(|row| row.frame).filter(|frame| frame.width == 40.).map(|frame| (frame.x, frame.y)).collect();
    assert_eq!(boxes, [(150., 100.)]);
}

#[test]
fn a_click_and_a_screen_reader_meet_the_new_content_during_a_swap() {
    let mut screen = open(r#"
        state page = 0
        ZStack {
            ZStack {
                if page == 0 { Text("one").frame(width: 80, height: 40).onTap { emit("old") } }
                else { Text("two").frame(width: 80, height: 40).onTap { emit("new") } }
            }.contentTransition("pushFromRight")
        }.fillWidth().fillHeight()"#, 200., 120.);
    screen.set("page", Input::Int(1));
    screen.frame_at(1.);
    screen.click(100., 60.);
    assert_eq!(screen.take(), ["new"]);
    assert_eq!(screen.spoken_rows().iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["two"]);

    let mut screen = open("state text = \"one\"\nVStack { Text(text).contentTransition(\"push\").frame(width: 200, height: 100) }", 200., 100.);
    screen.set("text", Input::Text("two"));
    screen.frame_at(1.);
    assert_eq!(screen.spoken_rows().iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["two"]);
}

#[test]
fn an_empty_counter_says_nothing() {
    let mut screen = open("VStack { Text(\"\").counter() }", 200., 100.);
    assert_eq!(screen.spoken_rows().len(), 0);
}

#[test]
fn a_rolling_text_is_read_as_its_end() {
    let mut screen = open("VStack { Text(\"$1,234.56\").roll(pending: true, at: 0) }", 200., 100.);
    assert_eq!(screen.spoken_rows().iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["$1,234.56"]);
}

#[test]
fn other_views_leave_the_press_to_the_control_under_them() {
    let button = r##"Rect().fill("#336699").frame(width: 200, height: 100).onTap { emit("button") }"##;
    for (control, x) in [
        (r#"SearchField("Find")"#, 60.),
        (r#"TokenField("To", text: $text, tokens: [])"#, 60.),
        (r##"ColorPicker(color: "#ff0000").onChange { emit("color") }"##, 60.),
        (r#"TimePicker(time: ["hours": 9, "minutes": 5])"#, 160.),
        ("CodeField(count: 2)", 60.),
        (r#"KeyEntry(text: "12", selection: [0, 0]).onChange { emit("entry") }"#, 60.),
    ] {
        for cover in [
            button.to_owned(),
            format!("{button}.aboveNatives().hitThrough()"),
            format!("{button}.opacity(0).aboveNatives()"),
            "HStack { Spacer() }.frame(width: 200, height: 100).aboveNatives()".to_owned(),
        ] {
            let source = format!("state text = \"\"\nZStack {{ {control}.frame(width: 200, height: 100)\n{cover} }}");
            let mut screen = open(&source, 200., 100.);
            screen.tap(x, 50.);
            assert!(!screen.events.iter().any(|event| event == "button"), "{control} {cover}");
            assert!(screen.edits() || !screen.events.is_empty() || screen.searched(x, 50.).is_some(), "{control} {cover}");
        }
    }
}

#[test]
fn a_field_inside_a_view_above_natives_takes_its_press() {
    let stack = |content: &str| format!(r##"VStack(spacing: 0) {{ {content} }}.background("#336699").aboveNatives()"##);
    let labelled = |field: &str| format!(r##"ZStack {{ {field}.id("inside").frame(width: 200, height: 100); Text("Name").frame(width: 200, height: 100) }}.background("#336699").aboveNatives()"##);
    for cover in [
        stack(r#"SearchField("Name").id("inside").frame(width: 200, height: 100)"#),
        labelled(r#"TextField("")"#),
        labelled(r#"SearchField("")"#),
    ] {
        let source = format!("ZStack {{ SearchField(\"Find\").frame(width: 200, height: 100)\n{cover} }}");
        let mut screen = open(&source, 200., 100.);
        screen.tap(60., 50.);
        let inside = screen.page.named_instance("inside").unwrap() as usize;
        let inside = screen.page.session().instances()[inside].identity;
        let taken = screen.page.focused_identity().or(screen.searched(60., 50.));
        assert_eq!(taken, Some(inside), "{cover}");
    }
}

#[test]
fn a_structurally_hidden_and_restored_tap_requires_a_fresh_press() {
    for (view, parent) in [(".hidden(!shown)", ""), ("", ".hidden(!shown)")] {
        for control in ["Rect()", "Button { Text(\"Send\") }"] {
            let source = format!(r#"state shown = true
                ZStack {{ {control}.frame(width: 100, height: 100){view}.onTap {{ emit("tap") }} }}{parent}"#);
            let mut screen = square(&source);
            screen.down(50., 50.);
            screen.turn_to(0.1, "shown", false);
            screen.turn_to(0.2, "shown", true);
            screen.up(50., 50.);
            assert!(screen.take().is_empty(), "stale tap: {control}, {view}/{parent}");
            screen.click(50., 50.);
            assert_eq!(screen.take(), ["tap"], "fresh tap: {control}, {view}/{parent}");
        }
    }
}

#[test]
fn a_structurally_hidden_pressed_view_only_releases_its_press_handler() {
    for (view, parent) in [(".hidden(!shown)", ""), ("", ".hidden(!shown)")] {
        let source = format!(r#"state shown = true
            ZStack {{ Button {{ Text("Send") }}.frame(width: 100, height: 100){view}
                 .onPress {{ emit("press", pressed) }}.onTap {{ emit("tap") }} }}{parent}"#);
        let mut screen = square(&source);
        screen.down(50., 50.);
        screen.turn_to(0.1, "shown", false);
        screen.turn_to(0.2, "shown", true);
        screen.up(50., 50.);
        assert_eq!(screen.take(), ["press true", "press false"], "{view}/{parent}");
        screen.click(50., 50.);
        assert_eq!(screen.take(), ["press true", "press false", "tap"]);
    }
}

#[test]
fn a_tap_survives_an_unrelated_hidden_view() {
    let mut screen = square(r#"state shown = true
        ZStack { Rect().frame(width: 1, height: 1).hidden(!shown)
                 Rect().frame(width: 100, height: 100).onTap { emit("tap") } }"#);
    screen.down(50., 50.);
    screen.turn_to(0.1, "shown", false);
    screen.turn_to(0.2, "shown", true);
    screen.up(50., 50.);
    assert_eq!(screen.take(), ["tap"]);
}

#[test]
fn a_tap_remains_live_across_explicit_opacity_zero() {
    for (view, parent) in [(".opacity(shown ? 1 : 0)", ""), ("", ".opacity(shown ? 1 : 0)")] {
        let source = format!(r#"state shown = true
            ZStack {{ Rect().frame(width: 100, height: 100){view}.onTap {{ emit("tap") }} }}{parent}"#);
        let mut screen = square(&source);
        screen.down(50., 50.);
        screen.turn_to(0.1, "shown", false);
        screen.turn_to(0.2, "shown", true);
        screen.up(50., 50.);
        assert_eq!(screen.take(), ["tap"], "{view}/{parent}");
    }
}

#[test]
fn disabling_a_pressed_send_button_blocks_release() {
    let source = include_str!("../../../../Tests/Fixtures/pointer-disabled-release.loom");
    let mut screen = open(source, 300., 400.);
    let button = screen.place("send");
    let point = Point { x: button.x + button.width / 2., y: button.y + button.height / 2. };
    screen.down(point.x, point.y);
    screen.set("locked", Input::Bool(true));
    let send = screen.page.named_instance("send").unwrap();
    assert!(screen.page.hit_target(point, |id, target| id == send && target.control.disabled).unwrap().is_some());
    screen.up(point.x, point.y);
    assert_eq!(screen.value("sends"), loom_runtime::model::Value::Int(0));
}
