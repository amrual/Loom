#![forbid(unsafe_code)]

pub mod desktop_input;

use desktop_input::{Screen, Wheel, at, near, square};
use loom_runtime::{
    controls::{Point, paging::Fling, wheel::Phase},
    layout::box_model::Size,
    model::Value,
    page::Surface,
    session::{Event, Input},
};

const POINT: Point = Point { x: 100., y: 50. };
const SIZE: Size = Size {
    width: 200.,
    height: 200.,
};

const NESTED: &str = r#"ScrollView { VStack(spacing: 0) {
    ScrollView { Rect().frame(width: 200, height: 250) }.id("inner").frame(width: 200, height: 100)
    Rect().frame(width: 200, height: 600)
} }.id("outer")"#;

const LONG: &str = r#"ScrollView { Rect().frame(width: 200, height: 9000) }.id("list")"#;

const TABS: &str = r#"state shown = true
ScrollView { VStack(spacing: 0) {
    if shown { ScrollView(.horizontal, wheel: "horizontal") { Rect().frame(width: 300, height: 100) }.id("tabs").fillWidth().frame(height: 100) }
    Rect().frame(width: 200, height: 900)
} }.id("list")"#;

fn open(source: &str) -> Screen {
    Screen::open(source, square(200.))
}

impl Screen {
    fn drag(&mut self, dx: f64, dy: f64, steps: usize) {
        for _ in 0..steps {
            self.now += 0.016;
            self.scroll(POINT, dx, dy, true);
            self.frame();
        }
    }

    fn flick(&mut self, dx: f64, dy: f64) -> bool {
        for _ in 0..4 {
            self.now += 0.01;
            self.scroll(POINT, dx / 4., dy / 4., true);
        }
        self.lift()
    }

    fn glides(&mut self, dy: f64, steps: usize) -> usize {
        for step in 1..=steps {
            self.now += 1. / 60.;
            if !self.glide(POINT, 0., dy) {
                return step;
            }
        }
        steps
    }

    fn y(&self, id: &str) -> f64 {
        self.offset(id).y
    }

    fn x(&self, id: &str) -> f64 {
        self.offset(id).x
    }

    fn scrolled(&self) -> Vec<(u32, Point)> {
        let tree = &self.page.snapshot().unwrap().layout.layout.tree;
        let offsets = (0..tree.nodes.len() as u32).map(|e| (e, tree.offset(e)));
        offsets
            .filter(|(_, offset)| offset.x != 0. || offset.y != 0.)
            .map(|(e, offset)| (e, at(offset.x, offset.y)))
            .collect()
    }

    fn turn_notches(&mut self, notches: f64) {
        self.rolls = true;
        self.scroll(POINT, 0., -120. * notches, false);
    }

    fn rest(&mut self, rate: f64) -> usize {
        let rests = |_: &usize| {
            self.now += 1. / rate;
            let rolls = self.roll();
            let pixels = self.y("list") * self.surface.grid.backing;
            assert!(near(pixels, pixels.round(), 1e-6), "{pixels}");
            !rolls
        };
        (1..=200).find(rests).unwrap_or(0)
    }
}

struct Flick {
    screen: Screen,
    fling: Fling,
}

impl Flick {
    fn over(screen: Screen, dy: f64) -> Self {
        let mut flick = Self {
            screen,
            fling: Fling::default(),
        };
        for _ in 0..12 {
            flick.screen.now += 0.008;
            flick.fling.track(at(0., dy), flick.screen.now);
            flick.screen.scroll(POINT, 0., dy, true);
        }
        flick.screen.now += 0.008;
        assert!(!flick.screen.lift());
        flick.fling.start(flick.screen.now, 1.);
        flick
    }

    fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.screen.now += 1. / 60.;
            if let Some(step) = self.fling.step(self.screen.now) {
                if step != Point::default() && !self.screen.glide(POINT, step.x, step.y) {
                    self.fling.stop();
                } else if !self.fling.moving() {
                    self.screen.end_glide();
                }
            }
            self.screen.frame();
        }
    }

    fn y(&self) -> f64 {
        self.screen.y("list")
    }
}

#[test]
fn a_glide_stops_at_the_end_of_the_content() {
    let mut screen = open(r#"ScrollView { Rect().frame(width: 200, height: 300) }.id("list")"#);
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-25., 60), 3);
    assert_eq!(screen.y("list"), 100.);
    assert!(!screen.glide(POINT, 0., 25.));
    assert_eq!(screen.y("list"), 100.);
}

#[test]
fn a_glide_stays_in_the_view_of_its_gesture() {
    let mut screen = open(NESTED);
    assert!(!screen.flick(0., -100.));
    assert_eq!(screen.glides(-20., 60), 3);
    assert_eq!((screen.y("inner"), screen.y("outer")), (150., 0.));
    screen.now += 1.;
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-10., 5), 5);
    assert_eq!(screen.y("outer"), 90.);
}

#[test]
fn a_view_that_arrives_under_the_pointer_gets_no_glide() {
    let mut screen = open(
        r#"ScrollView { VStack(spacing: 0) {
    Rect().frame(width: 200, height: 100)
    Rect().frame(width: 200, height: 300).onScroll { emit("wheel", phase + "/" + momentumPhase, momentum) }
    Rect().frame(width: 200, height: 600)
} }.id("list")"#,
    );
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-10., 10), 10);
    assert_eq!(screen.take(), [""; 0]);
    assert_eq!(screen.y("list"), 140.);
    screen.now += 1.;
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-10., 2), 2);
    assert!(!screen.glide(POINT, 0., 0.));
    assert!(!screen.glide(POINT, 0., 0.));
    let fingers = [
        "wheel began/ false",
        "wheel changed/ false",
        "wheel changed/ false",
        "wheel changed/ false",
        "wheel ended/ false",
    ];
    let inertia = [
        "wheel /began true",
        "wheel /changed true",
        "wheel /ended true",
    ];
    assert_eq!(screen.take(), [&fingers[..], &inertia].concat());
    assert_eq!(screen.y("list"), 140.);
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-10., 2), 2);
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.take(), [&fingers[..], &inertia, &fingers].concat());
}

#[test]
fn fingers_that_cross_into_the_outer_list_glide_there() {
    let mut screen = open(NESTED);
    assert!(!screen.flick(0., -200.));
    assert_eq!((screen.y("inner"), screen.y("outer")), (150., 50.));
    assert_eq!(screen.glides(-10., 5), 5);
    assert_eq!(screen.y("outer"), 100.);
}

#[test]
fn a_glide_ends_when_its_view_is_gone() {
    let mut screen = open(
        r#"state gone = false
on hide() { gone = true }
VStack { Rect().frame(width: 200, height: 200).onScroll { emit("wheel") } }.hidden(gone)"#,
    );
    assert!(!screen.flick(0., -40.));
    assert_eq!(screen.glides(-10., 2), 2);
    assert_eq!(screen.events.len(), 7);
    screen.send("hide", &[]);
    screen.frame();
    assert!(!screen.glide(POINT, 0., -10.));
    assert_eq!(screen.events.len(), 7);
}

#[test]
fn a_glide_stops_when_its_list_disappears_without_moving_the_list_below() {
    let source = r#"state hidden = false
state alpha = 1
state parent = 1
ZStack {
    ScrollView { Rect().frame(width: 200, height: 600) }.id("list")
    ZStack {
        ScrollView { Rect().frame(width: 200, height: 600) }.id("overlay").hidden(hidden).opacity(alpha)
    }.opacity(parent)
}"#;
    let offsets = |screen: &Screen| (screen.y("overlay"), screen.y("list"));
    let momentum = |screen: &mut Screen| {
        screen.now += 0.016;
        screen.turn(Wheel {
            point: POINT,
            delta: at(0., -10.),
            precise: true,
            phase: Phase::None,
            momentum: Phase::Changed,
        })
    };
    for (name, hide, show) in [
        ("hidden", Input::Bool(true), Input::Bool(false)),
        ("alpha", Input::Int(0), Input::Int(1)),
        ("parent", Input::Int(0), Input::Int(1)),
    ] {
        for started in [false, true] {
            let mut screen = open(source);
            screen.scroll(POINT, 0., -20., true);
            assert!(!screen.lift());
            if started {
                screen.now += 0.016;
                assert!(screen.glide(POINT, 0., -10.));
            }
            let y = if started { 30. } else { 20. };
            assert_eq!(offsets(&screen), (y, 0.));
            screen.set(name, hide);
            screen.now += 0.016;
            assert!(!screen.glide(POINT, 0., -10.), "{name} {started}");
            assert_eq!(screen.page.glide_owner(), None);
            assert!(!momentum(&mut screen));
            assert_eq!(offsets(&screen), (y, 0.));
            screen.set(name, show);
            assert!(!momentum(&mut screen));
            assert_eq!(offsets(&screen), (y, 0.));
            screen.scroll(POINT, 0., -10., true);
            assert_eq!(offsets(&screen), (y + 10., 0.));
        }
    }
}

#[test]
fn a_flick_runs_on_as_on_the_mac() {
    for (dy, way) in [(-8., 158.), (-16., 397.), (-32., 1000.)] {
        let mut flick = Flick::over(open(LONG), dy);
        flick.run(18);
        assert!(
            flick.screen.page.glide_owner().is_some() || way < 200.,
            "{dy}"
        );
        flick.run(90);
        assert!(near(flick.y(), -12. * dy + way, 2.), "{dy}: {}", flick.y());
        assert!(!flick.fling.moving());
        assert!(!flick.screen.glide(POINT, 0., dy));
    }
}

#[test]
fn a_scroll_of_the_document_ends_a_glide() {
    let source =
        format!("import scroll\non top() {{ scroll.toOffset(\"list\", 50, false) }}\n{LONG}");
    let mut flick = Flick::over(open(&source), -32.);
    flick.run(6);
    assert!(flick.y() > 600.);
    flick.screen.send("top", &[]);
    flick.run(90);
    assert_eq!(flick.y(), 50.);
}

#[test]
fn a_glide_runs_into_rows_that_arrive() {
    let screen = open(
        r#"state rows = 20
on more() { rows = 60 }
ScrollView { VStack(spacing: 0) { for row in range(rows) { Rect().frame(width: 200, height: 40) } } }.id("list")"#,
    );
    let mut flick = Flick::over(screen, -32.);
    flick.run(3);
    flick.screen.send("more", &[]);
    let steps: Vec<_> = (0..90)
        .map(|_| {
            let before = flick.y();
            flick.run(1);
            flick.y() - before
        })
        .collect();
    assert!(near(steps[0], 56., 2.), "{}", steps[0]);
    assert!(
        steps
            .windows(2)
            .all(|pair| pair[1] <= pair[0] + 1. && pair[1] >= 0.),
        "{steps:?}"
    );
    assert!(near(flick.y(), 12. * 32. + 1000., 2.), "{}", flick.y());
}

#[test]
fn a_flick_bounces_at_the_end() {
    let mut flick = Flick::over(
        open(r#"ScrollView { Rect().frame(width: 200, height: 700) }.id("list")"#),
        -32.,
    );
    let mut furthest = 0_f64;
    for _ in 0..90 {
        flick.run(1);
        furthest = furthest.max(flick.y());
    }
    assert!(furthest > 515. && furthest < 540., "{furthest}");
    assert_eq!(flick.y(), 500.);
}

#[test]
fn a_flick_tells_a_view_its_momentum_and_its_end() {
    let source = r#"Rect().frame(width: 200, height: 200).onScroll { emit("wheel", phase + "/" + momentumPhase) }"#;
    let mut flick = Flick::over(open(source), -16.);
    flick.run(90);
    let events = flick.screen.take();
    let count = |name| events.iter().filter(|event| *event == name).count();
    assert_eq!((count("wheel ended/"), count("wheel /began")), (1, 1));
    assert!(count("wheel /changed") > 20, "{events:?}");
    assert_eq!(events.last().unwrap(), "wheel /ended");
}

#[test]
fn reduced_motion_has_no_glide() {
    let mut screen = Screen::open(
        NESTED,
        Surface {
            reduces_motion: true,
            ..square(200.)
        },
    );
    assert!(screen.flick(0., -40.));
    assert!(!screen.glide(POINT, 0., -20.));
    assert_eq!(screen.y("inner"), 40.);
}

#[test]
fn a_lift_starts_the_next_gesture_on_its_own_axis() {
    let mut screen = open(TABS);
    assert!(!screen.flick(0., -8.));
    assert!(!screen.flick(-40., 0.));
    assert_eq!(screen.x("tabs"), 40.);
}

#[test]
fn a_cancelled_wheel_starts_the_next_gesture_on_its_own_axis() {
    let mut screen = open(TABS);
    screen.scroll(POINT, 0., -8., true);
    screen.input(&[loom_runtime::controls::batch::Input::CancelScroll]);
    assert!(!screen.flick(-40., 0.));
    assert_eq!(screen.x("tabs"), 40.);
}

#[test]
fn the_strip_keeps_both_the_movement_and_the_axis_across_its_edge() {
    let mut screen = open(TABS);
    let below = at(100., 102.);
    screen.scroll(at(100., 97.), -48., 0., true);
    screen.scroll(below, -48., -32., true);
    assert_eq!(screen.x("tabs"), 96.);
    screen.scroll(below, 0., -48., true);
    assert_eq!(screen.y("list"), 0.);
    assert!(!screen.lift());
    assert!(screen.glide(below, -2., 0.));
    assert_eq!(screen.x("tabs"), 98.);
}

#[test]
fn one_gesture_and_its_glide_stay_in_one_pane() {
    let pane =
        "ScrollView { Rect().frame(width: 100, height: 500) }.frame(width: 100, height: 200)";
    let mut screen = open(&format!(
        "HStack(spacing: 0) {{ {pane}.id(\"left\"); {pane}.id(\"right\") }}"
    ));
    let (left, right) = (at(98., 50.), at(102., 50.));
    let offsets = |screen: &Screen| (screen.y("left"), screen.y("right"));
    screen.scroll(left, 0., -48., true);
    screen.scroll(right, 0., -48., true);
    assert_eq!(offsets(&screen), (96., 0.));
    assert!(!screen.lift());
    assert!(screen.glide(right, 0., -10.));
    assert_eq!(offsets(&screen), (106., 0.));
    screen.scroll(right, 0., -20., true);
    assert_eq!(offsets(&screen), (106., 20.));
    screen.scroll(left, 0., -40., false);
    screen.scroll(right, 0., -40., false);
    assert_eq!(offsets(&screen), (146., 60.));
    screen.scroll(left, 0., -10., true);
    screen.now += 0.3;
    screen.scroll(right, 0., -10., true);
    assert_eq!(offsets(&screen), (156., 70.));
}

#[test]
fn a_list_in_a_strip_keeps_its_gesture_only_while_it_overflows() {
    let source = r#"state height = 400
ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 0) {
    ScrollView { Rect().frame(width: 100, height: height) }.frame(width: 100, height: 200).id("list")
    Rect().frame(width: 400, height: 200)
} }.id("strip")"#;
    let (mut first, mut second) = (open(source), open(source));
    let (inside, outside) = (at(98., 50.), at(102., 50.));
    first.scroll(inside, 0., -20., true);
    second.scroll(outside, -10., 0., true);
    first.scroll(outside, -30., -5., true);
    assert_eq!((first.y("list"), first.x("strip")), (25., 0.));
    first.set("height", Input::Int(80));
    first.frame();
    first.scroll(outside, -30., -5., true);
    assert_eq!(first.x("strip"), 30.);
    second.scroll(inside, -5., -20., true);
    assert_eq!(second.x("strip"), 15.);
}

#[test]
fn the_list_takes_a_gesture_when_its_tabs_go_away() {
    for scale in [1., 2.] {
        let mut screen = open(TABS);
        screen.surface.grid.backing = scale;
        screen.drag(-8., 0., 2);
        assert_eq!(screen.x("tabs"), 16.);
        screen.set("shown", Input::Bool(false));
        screen.frame();
        assert_eq!(screen.page.named_instance("tabs"), None);
        screen.drag(-1., -12., 3);
        assert_eq!(screen.y("list"), 36., "{scale}");
        assert_eq!(screen.scrolled(), [(screen.element("list"), at(0., 36.))]);
    }
}

#[test]
fn the_list_takes_a_gesture_when_its_tabs_fit_after_a_resize() {
    for scale in [1., 2.] {
        let mut screen = open(TABS);
        screen.surface.grid.backing = scale;
        screen.drag(-8., 0., 2);
        screen.surface.viewport = Size {
            width: 320.,
            ..SIZE
        };
        screen.frame();
        screen.drag(-1., -12., 3);
        assert_eq!(screen.y("list"), 36., "{scale}");
    }
}

#[test]
fn a_notch_travels_its_whole_way_over_several_frames() {
    for (rate, scale) in [(30., 1.), (60., 1.), (144., 1.5), (165., 1.), (500., 1.25)] {
        let mut screen = open(LONG);
        screen.surface.grid.backing = scale;
        screen.frame();
        screen.turn_notches(1.);
        assert!(
            near(screen.y("list"), 5.4, 0.5),
            "{rate}: {}",
            screen.y("list")
        );
        let frames = screen.rest(rate);
        assert!(
            near(screen.y("list"), 120., 0.001),
            "{rate}: {}",
            screen.y("list")
        );
        assert!(near(frames as f64 / rate, 0.33, 0.02), "{rate}: {frames}");
    }
}

#[test]
fn notches_add_up_and_the_other_way_drops_the_rest() {
    let mut screen = open(LONG);
    screen.turn_notches(2.);
    screen.turn_notches(1.);
    screen.rest(60.);
    assert!(near(screen.y("list"), 360., 0.001), "{}", screen.y("list"));
    screen.turn_notches(1.);
    let turned = screen.y("list");
    screen.turn_notches(-1.);
    screen.rest(60.);
    assert!(
        near(screen.y("list"), turned - 120., 0.001),
        "{turned} {}",
        screen.y("list")
    );
}

#[test]
fn the_roll_ends_at_the_edge_and_when_it_is_stopped() {
    let mut screen = open(r#"ScrollView { Rect().frame(width: 200, height: 260) }.id("list")"#);
    let limit = screen.end("list");
    screen.turn_notches(5.);
    screen.rest(60.);
    assert_eq!((screen.y("list"), limit), (60., 60.));
    screen.turn_notches(-1.);
    let held = screen.y("list");
    assert!(held < limit && held > 0., "{held}");
    screen.stop_wheel();
    assert!(!screen.roll());
    assert_eq!(screen.y("list"), held);
}

#[test]
fn a_list_jumps_with_reduced_motion_and_an_action_hears_one_notch() {
    let mut still = Screen::open(
        LONG,
        Surface {
            reduces_motion: true,
            ..square(200.)
        },
    );
    still.turn_notches(1.);
    assert_eq!(still.y("list"), 120.);
    let mut screen = open(
        "state heard = 0\nZStack { Rect().frame(width: 200, height: 100).onScroll { heard = heard + 1 } }",
    );
    screen.turn_notches(1.);
    for _ in 0..200 {
        screen.now += 1. / 60.;
        screen.roll();
    }
    assert_eq!(screen.value("heard"), Value::Int(1));
}

fn furthest_pull(total: f64, scale: f64, lifts: bool, towards_end: bool) -> (f64, f64) {
    let height = 720.;
    let surface = Surface { viewport: Size { width: 400., height }, ..square(400.) };
    let mut screen = Screen::open(
        r#"ScrollView(anchor: .bottom) { List(spacing: 0) { for row in range(300) key row { Rect().frame(width: 400, height: 60) } } }.id("list").frame(width: 400, height: 720)"#,
        surface,
    );
    screen.surface.grid.backing = scale;
    let point = at(200., 360.);
    let sign = if towards_end { -1. } else { 1. };
    screen.scroll(point, 0., sign * 1_000_000., false);
    screen.now += 0.1;
    screen.frame();
    let beyond = |screen: &Screen| {
        let past = if towards_end { screen.y("list") - screen.end("list") } else { -screen.y("list") };
        past.max(0.)
    };
    let edge = if towards_end { screen.end("list") } else { 0. };
    let offset = screen.y("list");
    assert!(near(offset, edge, 0.5), "offset {offset}, edge {edge}");
    let weights: Vec<f64> = (0..72).map(|step| (-f64::from(step) / 14.4).exp()).collect();
    let sum: f64 = weights.iter().sum();
    let unresisted = if towards_end && !cfg!(any(target_os = "linux", target_os = "windows")) {
        total / sum
    } else {
        0.
    };
    let pull = height * unresisted / (height - unresisted) + 0.075 * (total - unresisted);
    let band = height * pull / (height + pull);
    let mut most = 0.0_f64;
    for weight in weights {
        screen.now += 1. / 120.;
        screen.scroll(point, 0., sign * total * weight / sum, true);
        screen.frame();
        most = most.max(beyond(&screen));
    }
    if lifts {
        screen.lift();
    }
    for _ in 0..30 {
        screen.now += 1. / 60.;
        screen.frame();
    }
    (most, band)
}

#[test]
fn a_flick_at_an_end_of_a_chat_stays_in_the_band() {
    for (total, scale, lifts, towards_end) in [
        (1200., 1., false, true),
        (2500., 1., false, true),
        (2500., 2., false, true),
        (2500., 2., true, true),
        (1200., 1., false, false),
        (2500., 2., false, false),
    ] {
        let (most, band) = furthest_pull(total, scale, lifts, towards_end);
        assert!(most > 0. && most <= band * 1.5, "{total} {scale} {lifts} {towards_end}: {most} of {band}");
    }
}

fn change_from_the_app(screen: &mut Screen, shown: bool) {
    let event = Event::Set(screen.slot("shown"), Input::Bool(shown));
    screen
        .page
        .with_session(|session| session.step(&[event]).map(drop))
        .unwrap();
    screen.frame();
}

#[test]
fn a_pulled_list_and_a_turned_wheel_arrive_when_the_app_changes_the_page() {
    let above = r#"VStack(spacing: 0) {
    if shown { Rect().frame(width: 200, height: 10) }
    ScrollView { Rect().frame(width: 200, height: 9000) }.id("list").frame(width: 200, height: 150)
}"#;
    let around = r#"ScrollView { VStack(spacing: 0) {
    if shown { Rect().frame(width: 200, height: 10) }
    ScrollView { Rect().frame(width: 200, height: 9000) }.id("list").frame(width: 200, height: 150)
} }"#;
    let point = at(100., 80.);
    for (name, page) in [("above", above), ("around", around)] {
        for shown in [false, true] {
            let source = format!("state shown = {shown}\n{page}");
            for pull in [30., -30.] {
                let mut screen = open(&source);
                if pull < 0. {
                    screen.scroll(point, 0., -20_000., false);
                    screen.now += 0.1;
                    screen.frame();
                }
                let rest = screen.y("list");
                for _ in 0..5 {
                    screen.now += 0.01;
                    screen.scroll(point, 0., pull, true);
                }
                screen.lift();
                assert!((screen.y("list") - rest) * pull < 0., "{name} {shown} {pull}");
                change_from_the_app(&mut screen, !shown);
                for _ in 0..40 {
                    screen.now += 1. / 60.;
                    screen.frame();
                }
                assert_eq!(screen.y("list"), rest, "{name} {shown} {pull}");
            }
            let mut screen = open(&source);
            screen.rolls = true;
            screen.scroll(point, 0., -240., false);
            change_from_the_app(&mut screen, !shown);
            screen.rest(60.);
            assert!(near(screen.y("list"), 240., 0.001), "{name} {shown} {}", screen.y("list"));
        }
    }
}

#[test]
fn a_gesture_tells_its_view_the_end_when_the_app_changes_the_page() {
    let point = at(100., 80.);
    for shown in [false, true] {
        let page = |action: &str| {
            open(&format!(
                r#"state shown = {shown}
state glides = 0
state ends = 0
VStack(spacing: 0) {{
    if shown {{ Rect().frame(width: 200, height: 10) }}
    ZStack {{ Rect().frame(width: 200, height: 150) }}.{action}
}}"#
            ))
        };
        let mut swiped = page("onSwipe { ends = ends + 1 }");
        for step in 0..4 {
            if step == 2 {
                change_from_the_app(&mut swiped, !shown);
            }
            swiped.now += 0.01;
            swiped.scroll(point, -20., 0., true);
        }
        swiped.lift();
        assert_eq!(swiped.value("ends"), Value::Int(1), "{shown}");

        let handler = r#"onScroll { if momentum { glides = glides + 1 } else if phase == "ended" { ends = ends + 1 } }"#;
        for glides in [false, true] {
            let mut heard = page(handler);
            heard.scroll(point, 0., -10., true);
            if !glides {
                change_from_the_app(&mut heard, !shown);
            }
            heard.lift();
            assert_eq!(heard.value("ends"), Value::Int(1), "{shown} {glides}");
            assert_eq!(heard.glides(-10., 2), 2);
            let before = heard.value("glides");
            if glides {
                change_from_the_app(&mut heard, !shown);
            }
            assert_eq!(heard.glides(-10., 2), 2, "{shown} {glides}");
            assert_eq!((before, heard.value("glides")), (Value::Int(2), Value::Int(4)), "{shown} {glides}");
        }
    }
}
