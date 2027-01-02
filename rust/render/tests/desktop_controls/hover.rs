use crate::{
    desktop_input::{Host, Screen, at},
    pointer::surface,
};
use loom_runtime::{
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        scroll::Indicator,
        tracking::Phase,
    },
    model::Frame,
    session::Input,
};

const AWAY: Point = Point { x: 290., y: 390. };
const LEFT: Option<Point> = Some(Point { x: -1., y: -2. });

struct Pointer {
    view: Screen,
    leave: Option<Point>,
    searches: usize,
}

impl Pointer {
    fn open(views: &str) -> Self {
        let source = format!("state moved = false\nstate brought = false\nstate shown = true\nZStack(alignment: .topLeading) {{ VStack(alignment: .leading, spacing: 0) {{\n{views}\n}} }}.fillWidth().fillHeight()");
        Self { view: Screen::open(&source, surface(300., 400.)), leave: LEFT, searches: 0 }
    }

    fn over(&mut self, point: Point, content_changed: bool) {
        let event = Touch::Hover { point, leave_local: self.leave, content_changed };
        let (surface, input) = (self.view.surface, TimedInput { time: self.view.now, event });
        let (_, changes) = self.view.page.step_inputs(&[], &[input], surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        if changes.contains(&Change::SearchHoverAgain) {
            self.searches += 1;
            self.view.page.retry_hover(input, surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        }
        self.view.hear();
    }

    fn place(&mut self, name: &str, x: f64, y: f64) -> Point {
        let Frame { x: left, y: top, .. } = self.view.place(name);
        at(left + x, top + y)
    }

    fn enter(&mut self, name: &str, x: f64, y: f64) {
        let point = self.place(name, x, y);
        self.over(point, false);
    }

    fn content(&mut self, name: &str, x: f64, y: f64) {
        let point = self.place(name, x, y);
        self.over(point, true);
    }
}

const VIEWS: &str = r#"
    Rect().frame(width: 40, height: 40).scale(moved ? 0 : 1).id("a").onHover { emit("a", hovering, x, y) }
    Rect().frame(width: 40, height: 40).id("b").onHover { emit("b", hovering, x, y) }
    Rect().frame(width: 40, height: 40).id("plain").onHover { emit("plain", hovering) }
    Rect().frame(width: 40, height: 40).id("quiet")
"#;

#[test]
fn a_move_tells_the_old_view_before_the_new_one() {
    let mut pointer = Pointer::open(VIEWS);
    for (name, x, y) in [("a", 1., 2.), ("a", 1., 2.), ("b", 3., 4.), ("plain", 5., 6.), ("plain", 7., 8.), ("quiet", 1., 1.)] {
        pointer.enter(name, x, y);
    }
    pointer.over(AWAY, false);
    let heard = ["a true 1 2", "a true 1 2", "a false -1 -2", "b true 3 4", "b false -1 -2", "plain true", "plain false"];
    assert_eq!(pointer.view.take(), heard);
    assert_eq!(pointer.searches, 0);
}

#[test]
fn a_view_that_cannot_say_where_the_pointer_left_gets_the_last_point() {
    let mut pointer = Pointer::open(VIEWS);
    pointer.leave = None;
    pointer.enter("a", 1., 2.);
    pointer.view.set("moved", Input::Bool(true));
    pointer.over(AWAY, false);
    assert_eq!(pointer.view.take(), ["a true 1 2", "a false 1 2"]);
    let mut pointer = Pointer::open(VIEWS);
    pointer.leave = None;
    pointer.enter("a", 1., 2.);
    pointer.over(AWAY, false);
    assert_eq!(pointer.view.take(), ["a true 1 2", "a false 290 390"]);
}

#[test]
fn moving_content_repeats_nothing_that_stayed_in_place() {
    let mut pointer = Pointer::open(VIEWS);
    pointer.content("a", 1., 2.);
    pointer.content("a", 1., 2.);
    assert_eq!(pointer.view.take(), ["a true 1 2"]);
    pointer.content("a", 1., 3.);
    assert_eq!(pointer.view.take(), ["a true 1 3"]);
    assert_eq!(pointer.searches, 0);
}

#[test]
fn moving_content_looks_again_after_the_old_view_reacted() {
    for (brought, heard) in [("plain", "plain true"), ("b", "b true 1 2")] {
        let mut pointer = Pointer::open(&format!(r#"
            Rect().frame(width: 40, height: moved ? 0 : 40).id("a").onHover {{ emit("a", hovering, x, y); if !hovering {{ brought = true }} }}
            if brought {{
                Rect().frame(width: 40, height: 40).id("{brought}").onHover {{ if "{brought}" == "b" {{ emit("b", hovering, x, y) }} else {{ emit("plain", hovering) }} }}
            }}
            Rect().frame(width: 40, height: 40).id("next").onHover {{ emit("next", hovering) }}
        "#));
        let point = pointer.place("a", 1., 2.);
        pointer.over(point, false);
        pointer.view.set("moved", Input::Bool(true));
        assert_eq!(pointer.place("next", 1., 2.), point);
        pointer.over(point, true);
        assert_eq!(pointer.view.take(), ["a true 1 2", "a false -1 -2", heard]);
        assert_eq!(pointer.searches, 1);
        assert_eq!(pointer.place(brought, 1., 2.), point);
        pointer.over(AWAY, false);
        assert_eq!(pointer.view.take(), [if brought == "b" { "b false -1 -2" } else { "plain false" }]);
    }
}

#[test]
fn only_a_host_that_keeps_the_hovered_view_hears_that_a_removed_one_was_left() {
    for keeps in [true, false] {
        let mut pointer = Pointer::open(r#"
            if shown { Rect().frame(width: 40, height: 40).id("a").onHover { emit("a", hovering, x, y) } }
        "#);
        pointer.view.page.set_keeps_hovered(keeps);
        pointer.enter("a", 1., 2.);
        assert_eq!(pointer.view.take(), ["a true 1 2"]);
        pointer.view.set("shown", Input::Bool(false));
        pointer.over(AWAY, false);
        let heard: &[&str] = if keeps { &["a false 1 2"] } else { &[] };
        assert_eq!(pointer.view.take(), heard, "{keeps}");
    }
}

const QUESTIONS: [&str; 5] = ["action", "color", "content", "scrub", "chart"];

fn charted(view: &Screen, chart: u32) -> bool {
    let shown = view.page.snapshot().unwrap();
    let element = shown.layout.element(chart as usize).unwrap();
    let bounds = Frame { x: 0., y: 0., width: 240., height: 180. };
    shown.display.drawing().unwrap().commands.iter().filter(|command| command.element == element).any(|command| {
        let chart = command.chart(shown.session, shown.layout).unwrap();
        chart.is_some_and(|chart| chart.stroke_chart(bounds, 1., false).unwrap().unwrap().overlay.is_some())
    })
}

fn answers(views: &[(&str, &str)], point: Point) -> [Option<String>; 5] {
    let front_first: Vec<_> = views.iter().rev().map(|(name, view)| format!("{view}.frame(width: 240, height: 180).id(\"{name}\")")).collect();
    let mut view = Screen::open(&format!("state level = 0.0\nZStack {{\n{}\n}}", front_first.join("\n")), surface(240., 180.));
    let name = |view: &Screen, at: u32| {
        views.iter().map(|(name, _)| *name).find(|name| view.page.named_instance(name) == Some(at)).unwrap().to_owned()
    };
    let changes = view.changes_after(Touch::Hover { point, leave_local: None, content_changed: false });
    let mut found = [const { None }; 5];
    for change in changes {
        let (question, instance) = match change {
            Change::Hover { instance, inside: true, .. } => (0, instance),
            Change::HoverColor(Some(instance)) => (1, instance),
            Change::HoverContent(Some(instance)) => (2, instance),
            Change::Scrub { instance, phase: Phase::Hover, value: Some(_), .. } => (3, instance),
            _ => continue,
        };
        assert_eq!(found[question].replace(name(&view, instance)), None);
    }
    found[4] = views.iter().map(|(name, _)| *name).find(|name| charted(&view, view.page.named_instance(name).unwrap())).map(str::to_owned);
    found
}

const CHART: &str = r##"Chart(type: .line, series: [["id": "a", "name": "A", "color": "#2ea6ff", "values": [10, 40, 20]]], x: [1704067200, 1704153600, 1704240000])"##;

#[test]
fn each_question_is_answered_by_the_view_that_holds_it() {
    let views = |busy: &str| {
        [
            ("chart", CHART),
            ("action", "Rect().onHover { emit(\"a\") }"),
            ("color", "Rect().hoverColor(.highlight)"),
            ("content", "Button { Image(\"plain\").hoverImage(\"over\") }"),
            ("scrub", "Slider(value: $level).onScrub { emit(\"s\") }"),
        ].map(|(name, view)| (name, format!("{view}{}", if name == busy { ".busy(true)" } else { "" })))
    };
    for busy in [""].into_iter().chain(QUESTIONS) {
        let views = views(busy);
        let views = views.each_ref().map(|(name, view)| (*name, view.as_str()));
        let expected = QUESTIONS.map(|name| (name != busy).then(|| name.to_owned()));
        assert_eq!(answers(&views, at(120., 90.)), expected, "busy {busy:?}");
    }
}

#[test]
fn the_first_view_answers_and_a_disabled_one_is_passed() {
    let views = [
        ("off", "Rect().disabled(true).hoverColor(.highlight).onHover { emit(\"a\") }"),
        ("feedback", "Rect().hoverColor(.highlight)"),
        ("under", "Rect().hoverColor(.highlight).onHover { emit(\"a\") }"),
        ("last", "Rect().onHover { emit(\"a\") }"),
        ("quiet", "Slider(value: $level)"),
        ("offbar", "Slider(value: $level).onScrub { emit(\"s\") }.disabled(true)"),
    ];
    let expected = [Some("under"), Some("feedback"), None, None, None].map(|name| name.map(str::to_owned));
    assert_eq!(answers(&views, at(120., 90.)), expected);
}

#[test]
fn a_view_shows_its_own_shape_and_a_step_and_a_button_show_a_hand() {
    let mut view = Screen::open(r#"
        VStack {
            Rect().frame(height: 20).id("shape").cursor("crosshair").disabled(true)
            StepSlider(value: 0, steps: ["a", "b"]).frame(width: 200).id("steps").onChange { emit("s") }
            StepSlider(value: 0, steps: ["a", "b"]).frame(width: 200).id("off").onChange { emit("s") }.disabled(true)
            Button { Rect().frame(width: 80, height: 20) }.id("button")
            Rect().frame(height: 20).id("tap").onTap { emit("t") }
            Rect().frame(height: 20).id("silent").onTap { emit("t") }.accessibilityRole("none")
            Button { Rect().frame(width: 80, height: 20) }.id("offbutton").disabled(true)
            Rect().frame(height: 20).id("rest")
        }
    "#, surface(200., 400.));
    let mut shape = |name: &str, buttons: bool, over_step: bool| {
        let Frame { x, y, width, height } = view.place(name);
        let across = (0..100).map(|i| x + width * f64::from(i) / 100.);
        let points = across.flat_map(|x| (0..20).map(move |i| at(x, y + height * f64::from(i) / 20.)));
        let cursors: Vec<_> = points.map(|point| view.page.cursor_at(point, buttons).unwrap().map(str::to_owned)).collect();
        if over_step { cursors.into_iter().find(Option::is_some).flatten() } else { cursors[1010].clone() }
    };
    let views = ["shape", "steps", "off", "button", "tap", "silent", "offbutton", "rest"];
    let (cross, hand) = (Some("crosshair"), Some("pointingHand"));
    assert_eq!(views.map(|name| shape(name, false, true)).each_ref().map(Option::as_deref), [cross, hand, None, None, None, None, None, None]);
    assert_eq!(views.map(|name| shape(name, true, false)).each_ref().map(Option::as_deref), [cross, None, None, hand, hand, None, None, None]);
}

fn half(view: &str) -> Screen {
    Screen::open(&format!("VStack(spacing: 0) {{ {view}; Rect().frame(width: 200, height: 100) }}"), surface(200., 200.))
}

pub fn move_asks(screen: &mut Screen, x: f64, y: f64) -> bool {
    let before = screen.page.revision().unwrap();
    screen.changes_after(Touch::Hover { point: at(x, y), leave_local: Some(at(-1., -2.)), content_changed: false });
    screen.page.revision().unwrap() != before
}

#[test]
fn a_move_asks_for_a_frame_only_when_it_changes_what_is_shown() {
    let mut plain = Screen::open(r#"VStack { Text("Title"); Rect().frame(width: 200, height: 100).onTap { emit("tap") } }"#, surface(200., 200.));
    move_asks(&mut plain, 20., 20.);
    for i in 0..100 {
        assert!(!move_asks(&mut plain, 20. + f64::from(i), 20. + f64::from(i % 7)), "{i}");
    }

    for view in [
        "Rect().frame(width: 200, height: 100).hoverColor(.red)",
        r##"Button { Text("Title").hoverTint("#FF0000") }.frame(width: 200, height: 100).onTap {}"##,
    ] {
        let mut screen = half(view);
        for (y, asks) in [(20., true), (70., false), (150., true), (160., false)] {
            assert_eq!(move_asks(&mut screen, 20., y), asks, "{view} {y}");
        }
    }

    let chart = r##"Chart(type: .line, series: [["id": "y", "name": "Joined", "color": "#34C759", "values": [1.0, 2.0, 3.0]]], x: [1704067200.0, 1704153600.0, 1704240000.0])"##;
    let pair = format!("{chart}.frame(width: 100, height: 100)");
    for (view, points) in [
        (format!("{chart}.frame(width: 200, height: 100)"), [60., 90.]),
        (format!("HStack(spacing: 0) {{ {pair}; {pair} }}"), [50., 150.]),
    ] {
        let mut screen = half(&view);
        move_asks(&mut screen, 20., 150.);
        for x in points {
            assert!(move_asks(&mut screen, x, 40.), "{view} {x}");
        }
        assert!(move_asks(&mut screen, 20., 150.), "{view}");
        assert!(!move_asks(&mut screen, 30., 160.), "{view}");
    }

    let mut screen = Screen::open("ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 800) } }.frame(width: 200, height: 200)", surface(200., 200.));
    screen.surface.indicator = Some(Indicator { width: 2., expanded: 4., radius: 2., inset: 4., top: None, bottom: None, hold: 1., fade: 0.3, color: None });
    screen.frame();
    move_asks(&mut screen, 20., 150.);
    for (x, y, asks) in [(195., 20., true), (195., 90., false), (20., 150., true), (30., 150., false)] {
        assert_eq!(move_asks(&mut screen, x, y), asks, "bar {x} {y}");
    }
}

#[test]
fn handlers_of_the_pointer_hear_the_entry_the_exit_and_the_moves_they_ask_for() {
    for (handler, moves) in [
        (r#"onHover { emit("hover", hovering ? "in" : "out") }"#, [1, 0, 1]),
        (r#"onHover { emit("hover", str(x), str(y)) }"#, [1, 1, 1]),
    ] {
        let mut screen = half(&format!("Rect().frame(width: 200, height: 100).{handler}"));
        for ((x, y), heard) in [(20., 50.), (90., 50.), (20., 150.)].into_iter().zip(moves) {
            move_asks(&mut screen, x, y);
            assert_eq!(screen.take().len(), heard, "{handler} {x} {y}");
        }
    }
    let mut screen = half(r#"Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": false]).frame(width: 200, height: 100).onScrub { emit("scrub", str(value)) }"#);
    for x in [20., 90., 150.] {
        move_asks(&mut screen, x, 50.);
        assert_eq!(screen.take().len(), 1, "scrub {x}");
    }
}

#[test]
fn a_view_that_follows_the_pointer_asks_for_a_frame_at_every_move() {
    let mut screen = half(r#"ZStack { Rect().frame(width: 100, height: 100).pointerTransform(reference: "card", translation: 10) }.frame(width: 200, height: 100).id("card")"#);
    for i in 0..5 {
        assert!(move_asks(&mut screen, 20. + f64::from(i), 20.), "{i}");
    }
}
