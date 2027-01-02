use crate::{desktop_input::Screen, pointer::surface};
use loom_runtime::{
    controls::Point,
    layout::box_model::Size,
    model::Value,
    session::Input,
};

const EXAMPLE: &str = r#"
    import p2d
    state hits = 0
    state pair = ""
    state rests = 0
    state x = 80
    state shown = true
    state still = false
    state height = 480
    on collide(a, b, speed) { hits += 1; if pair == "" { pair = a + "|" + b } }
    on settle() { rests += 1 }
    on shake() { p2d.shake(500) }
    ZStack(align: .topLeading) {
        if shown {
            Physics(gravity: [0, 1600], paused: still) {
                Text("a").padding(14).frame(width: 150, height: 86).background(.accent).cornerRadius(16)
                    .offset(x: 30, y: 20).body(.dynamic, restitution: 0.25, drag: true).id("a")
                Circle().frame(width: 44, height: 44).offset(x: x, y: 300).body(.static).id("post")
            }.frame(width: 320, height: height).id("world")
        }
    }.frame(width: 320, height: 480)"#;

const DOWN: u32 = 4;
const DRAG: u32 = 5;
const UP: u32 = 6;
const CANCEL: u32 = 7;

struct Stats {
    worlds: usize,
    bodies: usize,
    steps: u64,
    updates: u64,
    held: bool,
    running: bool,
}

fn open(source: &str) -> Screen {
    Screen::open(source, surface(320., 480.))
}

fn near(value: f64, expected: f64, accuracy: f64) {
    assert!((value - expected).abs() <= accuracy, "{value} is not {expected}");
}

impl Screen {
    fn runs(&mut self, seconds: f64) {
        for _ in 0..(seconds * 60.).round().max(1.) as usize {
            self.frame_at(self.now + 1. / 60.);
        }
    }

    fn center(&mut self, id: &str) -> Point {
        let frame = self.place(id);
        Point { x: frame.x + frame.width / 2., y: frame.y + frame.height / 2. }
    }

    fn stats(&self) -> Stats {
        let shown = self.page.snapshot().unwrap();
        let (worlds, bodies, steps, updates, held, running) = shown.display.drawing().and_then(|scene| scene.physics_stats()).unwrap_or_default();
        Stats { worlds, bodies, steps: steps as u64, updates, held, running }
    }

    fn is_calm(&self) -> bool {
        let shown = self.page.snapshot().unwrap();
        !shown.moves_on && shown.display.drawing().is_none_or(|scene| scene.next_wake().is_none())
    }

    fn changes(&mut self, name: &str, value: Input<'_>) {
        self.set(name, value);
        self.frame();
    }

    fn number(&self, name: &str) -> f64 {
        match self.value(name) {
            Value::Int(value) => value as f64,
            Value::Double(value) => value,
            other => panic!("{other:?}"),
        }
    }

    fn text_of(&self, name: &str) -> String {
        self.page.session().values().text(self.value(name)).unwrap().to_string()
    }

    fn finds(&mut self, id: &str, point: Point) -> bool {
        let instance = self.page.named_instance(id).unwrap();
        self.page.hits_at(point).unwrap().iter().any(|hit| hit.instance == instance)
    }

    fn does(&mut self, name: &str) {
        self.send(name, &[]);
        self.settle();
    }

    fn grab(&mut self, phase: u32, x: f64, y: f64) {
        assert!(self.page.physics_pointer(phase, [x, y]).is_some(), "{phase} at {x} {y}");
        self.frame();
    }

    fn pieces(&self, id: &str) -> (usize, Vec<u32>) {
        let shown = self.page.snapshot().unwrap();
        let instance = self.page.named_instance(id).unwrap() as usize;
        let identity = shown.session.instances()[instance].identity;
        let (total, colors) = shown.display.drawing().unwrap().confetti(identity).unwrap();
        (total, colors.into_iter().map(|color| color as u32).collect())
    }
}

#[test]
fn a_card_falls_hits_the_post_and_comes_to_rest() {
    let mut screen = open(EXAMPLE);
    near(screen.center("a").y, 63., 0.001);
    let frame = screen.area("a");
    screen.runs(0.25);
    near(screen.center("a").y, 63. + 0.5 * 1600. * 0.25 * 0.25, 8.);
    assert_eq!(screen.number("hits"), 0.);
    screen.runs(0.3);
    let mut pair: Vec<_> = screen.text_of("pair").split('|').map(str::to_owned).collect();
    pair.sort();
    assert_eq!(pair, ["a", "post"]);
    screen.runs(6.);
    assert_eq!(screen.number("rests"), 1.);
    assert_eq!(screen.area("a"), frame);
    assert!(screen.center("a").y > 200.);
    let steps = screen.stats().steps;
    assert!(screen.is_calm());
    screen.runs(0.5);
    assert_eq!((screen.stats().steps, screen.number("rests")), (steps, 1.));
}

#[test]
fn a_card_that_lands_flat_reports_one_collision() {
    let mut screen = open(r#"
        state hits = 0
        state speed = 0.0
        on collide(a, b, v) { hits += 1; speed = v }
        Physics(gravity: [0, 1000], bounds: false) {
            Rect().frame(width: 60, height: 40).offset(x: 100, y: 0).body(.dynamic).id("card")
            Rect().frame(width: 320, height: 20).offset(x: 0, y: 240).body(.static).id("floor")
        }.frame(width: 320, height: 480)"#);
    screen.runs(3.);
    assert_eq!(screen.number("hits"), 1.);
    near(screen.number("speed"), f64::sqrt(2. * 1000. * 200.), 20.);
    near(screen.center("card").y, 220., 1.);
    assert!(screen.is_calm());
}

#[test]
fn a_turned_body_is_drawn_and_hit_where_it_is() {
    let mut screen = open(r#"
        import p2d
        state taps = 0
        state rotation = -1.0 from p2d.angle("bar", 0)
        state everybody = [:] from p2d.positions(0)
        on turn() { p2d.place("bar", 160, 300, 90) }
        Physics(gravity: [0, 0]) {
            ZStack(align: .topLeading) {
                Rect().frame(width: 20, height: 20).onTap { taps += 1 }.id("corner")
            }.frame(width: 120, height: 20).offset(x: 100, y: 100).body(.dynamic).id("bar")
        }.frame(width: 320, height: 480)"#);
    screen.does("turn");
    screen.runs(1. / 30.);
    assert_eq!(screen.number("rotation"), 90.);
    assert!(screen.text_of("everybody").contains("160") && screen.text_of("everybody").contains("300"), "{}", screen.text_of("everybody"));
    let bar = screen.place("bar");
    near(bar.width, 20., 0.01);
    near(bar.height, 120., 0.01);
    let (center, end) = (screen.center("bar"), screen.center("corner"));
    for (value, expected) in [(center.x, 160.), (center.y, 300.), (end.x, 160.), (end.y, 250.)] {
        near(value, expected, 0.01);
    }
    assert!(screen.finds("corner", end));
    let old = Point { x: 110., y: 110. };
    assert!(!screen.finds("corner", old) && !screen.finds("bar", old));
    screen.click(end.x, end.y);
    assert_eq!(screen.number("taps"), 1.);
}

#[test]
fn a_turned_body_with_padding_is_hit_where_it_is_drawn() {
    let mut screen = open(r#"
        import p2d
        on turn() { p2d.place("bar", 160, 300, 90) }
        Physics(gravity: [0, 0]) {
            Image("").frame(width: 120, height: 40).padding(leading: 40).offset(x: 100, y: 100).body(.dynamic).accessibilityLabel("Bar").id("bar")
        }.frame(width: 320, height: 480)"#);
    screen.does("turn");
    screen.runs(1. / 30.);
    let shown = screen.spoken_rows().into_iter().find(|row| row.label == "Bar").unwrap().frame;
    near(shown.width, 40., 0.001);
    near(shown.height, 80., 0.001);
    let (x, y) = (shown.x + shown.width / 2., shown.y + shown.height / 2.);
    for (across, down) in [(-0.475, -0.475), (0.475, -0.475), (-0.475, 0.475), (0.475, 0.475)] {
        assert!(screen.finds("bar", Point { x: x + shown.width * across, y: y + shown.height * down }), "{across} {down}");
    }
}

#[test]
fn a_soft_body_falls_and_is_hit_dragged_and_left_to_rest() {
    let mut screen = open(r##"
        Physics(gravity: [0, 900]) {
            Circle().frame(width: 80, height: 80).background("#ff0000").offset(x: 40, y: 20).body(.soft, drag: true).id("it")
        }.frame(width: 320, height: 480)"##);
    let start = screen.center("it");
    screen.runs(12.);
    let end = screen.center("it");
    assert!(end.y > start.y + 200.);
    assert!(screen.finds("it", end) && !screen.finds("it", start));
    assert!(!screen.stats().running);
    screen.grab(DOWN, end.x, end.y);
    for step in 1..=20 {
        screen.grab(DRAG, end.x + f64::from(step) * 6., end.y - f64::from(step) * 3.);
        screen.runs(1. / 60.);
    }
    screen.runs(1.);
    assert!(screen.center("it").x > end.x + 60.);
    screen.grab(UP, end.x + 120., end.y - 60.);
    screen.runs(12.);
    assert!(!screen.stats().running);
}

#[test]
fn a_scrolled_body_on_a_spring_lags_behind() {
    let mut screen = open(r#"
        ScrollView {
            VStack(spacing: 0) {
                Physics(gravity: [0, 0], inertia: 1) {
                    Rect().frame(width: 40, height: 40).offset(x: 20, y: 200).body(.dynamic).joint(kind: .spring, hertz: 3).id("row")
                }.frame(width: 320, height: 480)
                Rect().frame(width: 320, height: 600)
            }
        }.frame(width: 320, height: 480)"#);
    screen.runs(1.);
    assert!(screen.is_calm());
    near(screen.center("row").y, 220., 0.01);
    screen.scroll(Point { x: 100., y: 100. }, 0., -30., true);
    screen.frame();
    near(screen.center("row").y, 220., 0.5);
    assert!(!screen.is_calm());
    screen.runs(6.);
    near(screen.center("row").y, 190., 0.5);
}

#[test]
fn a_world_that_is_shown_again_does_not_jump_by_the_scroll_it_missed() {
    let mut screen = open(r#"
        state shown = true
        ScrollView {
            VStack(spacing: 0) {
                VStack(spacing: 0) {
                    if shown {
                        Physics(gravity: [0, 0], inertia: 1) {
                            Rect().frame(width: 40, height: 40).offset(x: 20, y: 200).body(.dynamic).joint(kind: .spring, hertz: 3).id("row")
                        }.frame(width: 320, height: 480)
                    }
                }.frame(width: 320, height: 480)
                Rect().frame(width: 320, height: 600)
            }
        }.frame(width: 320, height: 480)"#);
    screen.runs(1.);
    let point = Point { x: 100., y: 100. };
    screen.scroll(point, 0., -30., true);
    screen.runs(6.);
    screen.changes("shown", Input::Bool(false));
    screen.scroll(point, 0., -30., true);
    screen.runs(1.);
    screen.changes("shown", Input::Bool(true));
    near(screen.center("row").y, 160., 0.5);
}

#[test]
fn a_drag_carries_the_card_and_a_release_throws_it() {
    let mut screen = open(EXAMPLE);
    screen.grab(DOWN, 105., 63.);
    for step in 1..=10 {
        screen.grab(DRAG, 105. + f64::from(step) * 10., 63.);
        screen.runs(1. / 60.);
    }
    let held = screen.center("a");
    assert!(held.x > 150. && held.y < 110., "{held:?}");
    screen.grab(UP, 205., 63.);
    screen.runs(0.1);
    let thrown = screen.center("a");
    assert!(thrown.x > held.x + 10. && thrown.y > held.y + 3., "{held:?} {thrown:?}");
    screen.runs(8.);
    assert!(screen.is_calm());
    let place = screen.center("a");
    screen.grab(DOWN, place.x, place.y);
    assert!(!screen.is_calm() && screen.stats().held);
    screen.page.physics_pointer(CANCEL, [place.x, place.y]);
    screen.frame();
    assert!(!screen.stats().held);
}

#[test]
fn a_pause_holds_the_world_without_frames() {
    let mut screen = open(EXAMPLE);
    screen.runs(0.2);
    screen.changes("still", Input::Bool(true));
    let place = screen.center("a");
    assert!(screen.is_calm());
    screen.runs(1.);
    assert_eq!(screen.center("a"), place);
    screen.changes("still", Input::Bool(false));
    screen.runs(0.1);
    assert!(screen.center("a").y > place.y + 20.);
}

#[test]
fn a_world_follows_its_views_its_size_and_its_removal() {
    let mut screen = open(EXAMPLE);
    screen.runs(5.);
    assert_eq!(screen.stats().bodies, 3);
    assert!(screen.center("a").y <= 480.);
    screen.changes("x", Input::Int(250));
    near(screen.center("post").x, 272., 0.01);
    screen.runs(5.);
    let low = screen.center("a").y;
    assert!(low > 480. - 87. && low < 480. - 42., "{low}");
    assert!(screen.is_calm());
    screen.changes("height", Input::Int(900));
    screen.runs(5.);
    assert!(screen.center("a").y > 900. - 87.);
    screen.changes("shown", Input::Bool(false));
    assert_eq!(screen.stats().bodies, 0);
    assert!(screen.is_calm());
    screen.changes("shown", Input::Bool(true));
    assert_eq!(screen.stats().bodies, 3);
    near(screen.center("a").y, 63., 0.001);
}

#[test]
fn a_broken_body_is_gone_until_a_reset() {
    let mut screen = open(r#"
        import p2d
        on resetWorld() { p2d.reset() }
        Physics(gravity: [0, 1000]) {
            Rect().fill("red").frame(width: 32, height: 32).offset(x: 40, y: 20).body(.breakable, breakImpulse: 0.005).id("fragile")
        }.frame(width: 320, height: 480)"#);
    let start = Point { x: 56., y: 36. };
    screen.runs(2.);
    assert!(!screen.finds("fragile", start));
    screen.does("resetWorld");
    screen.frame();
    assert!(screen.finds("fragile", start));
}

#[test]
fn values_and_actions_of_a_world_reach_the_document() {
    let mut screen = open(r#"
        import p2d
        state ball = [0, 0] from p2d.position("ball", 0)
        state under = ""
        state x = 0.0
        on read() { x = ball[0] }
        VStack(spacing: 0, align: .leading) {
            Physics(gravity: [0, 0]) {
                Circle().frame(width: 40, height: 40).offset(x: 20, y: 20).body(.dynamic).id("ball")
            }.frame(width: 320, height: 400)
            Button("Go") {
                p2d.velocity("ball", 100, 0)
                under = p2d.pointQuery(40, 40) ?? "none"
            }.frame(width: 320, height: 40).id("go")
        }.frame(width: 320, height: 480)"#);
    screen.runs(1.);
    assert!(screen.is_calm());
    let go = screen.center("go");
    screen.click(go.x, go.y);
    assert_eq!(screen.text_of("under"), "ball");
    screen.runs(0.5);
    screen.does("read");
    near(screen.number("x"), 90., 3.);
    near(screen.center("ball").x, 90., 3.);
}

#[test]
fn strange_arguments_keep_the_places_finite() {
    let list = [Input::Double(1e300), Input::Double(f64::NAN)];
    for value in [
        Input::Double(f64::NAN), Input::Double(f64::INFINITY), Input::Double(1e300), Input::Double(-1e300), Input::Double(1e-300), Input::Text("x"), Input::Null, Input::Bool(true),
        Input::List(&list),
    ] {
        let mut screen = open(r#"
            state v = 0
            Physics(gravity: [v, v], scale: v, hz: v, substeps: v, seed: v, maxBodies: 5, timeScale: v, inertia: v, world: v, fields: v) {
                Rect().frame(width: 30, height: 30).offset(x: 40, y: 40).body(.dynamic, density: v, friction: v, restitution: v, velocity: [v, v], spin: v, drag: true).id("a")
                Rect().frame(width: 30, height: 30).offset(x: 90, y: 90).body(.dynamic, shape: v, radius: v, gravityScale: v).joint(to: "a", length: v, hertz: v).id("b")
            }.frame(width: 320, height: 480)"#);
        screen.changes("v", value);
        screen.runs(0.3);
        for id in ["a", "b"] {
            let frame = screen.place(id);
            assert!([frame.x, frame.y, frame.width, frame.height].into_iter().all(f64::is_finite), "{value:?} {id}");
        }
    }
}

#[test]
fn the_same_document_gives_the_same_places() {
    let places = || {
        let mut screen = open(EXAMPLE);
        screen.does("shake");
        (0..60).map(|_| { screen.runs(1. / 60.); screen.center("a") }).collect::<Vec<_>>()
    };
    let first = places();
    assert_eq!(first, places());
    assert_ne!(first[0], first[59]);
}

#[test]
fn several_worlds_fall_on_their_own() {
    let mut screen = open(r#"
        HStack(spacing: 0) {
            Physics(gravity: [0, 1000]) { Rect().frame(width: 20, height: 20).body(.dynamic, drag: true).id("left") }.frame(width: 160, height: 480)
            Physics(gravity: [0, 0]) { Rect().frame(width: 20, height: 20).body(.dynamic, drag: true).id("right") }.frame(width: 160, height: 480)
        }.frame(width: 320, height: 480)"#);
    screen.runs(0.4);
    assert_eq!(screen.stats().worlds, 2);
    assert!(screen.center("left").y > 60.);
    near(screen.center("right").y, 10., 0.001);
    screen.grab(DOWN, 170., 10.);
    screen.grab(DRAG, 250., 200.);
    screen.runs(0.5);
    screen.grab(UP, 250., 200.);
    assert!(screen.center("right").y > 100.);
}

#[test]
fn a_world_syncs_only_after_a_change() {
    let mut screen = open(r#"
        state x = 0
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 20, height: 20).offset(x: x, y: 20).body(.static).id("post")
        }"#);
    screen.frame();
    let first = screen.stats().updates;
    screen.frame();
    assert_eq!(screen.stats().updates, first);
    screen.changes("x", Input::Int(40));
    let changed = screen.stats();
    assert!(changed.updates != first && changed.worlds == 1);
    near(screen.center("post").x, 50., 0.001);
    screen.surface.viewport = Size { width: 400., height: 500. };
    screen.frame();
    let resized = screen.stats();
    assert!(resized.updates != changed.updates && resized.worlds == 1);
}

#[test]
fn a_document_without_physics_has_no_world_and_no_frames() {
    let mut screen = open(r#"VStack { Text("a") Rect().frame(width: 10, height: 10) }"#);
    screen.frame();
    let stats = screen.stats();
    assert_eq!((stats.worlds, stats.bodies), (0, 0));
    assert!(screen.is_calm());
}

#[test]
fn a_burst_adds_pieces_that_fade_and_settle_once() {
    let mut screen = open(r##"
        import p2d
        state rests = 0
        on settle() { rests += 1 }
        on colors() { p2d.burst(160, 120, 40, 700, ["#ff0000", "#00ff00"]) }
        on shower() { p2d.confetti(20) }
        on bad() { p2d.burst(0.0 / 0.0, 100, 10) }
        Physics(gravity: [0, 1200]) {
            Rect().frame(width: 40, height: 40).offset(x: 10, y: 10).opacity(0)
        }.frame(width: 320, height: 480).id("world")"##);
    screen.does("colors");
    let (total, colors) = screen.pieces("world");
    assert_eq!((total, colors.len()), (40, 40));
    assert!(colors.iter().all(|color| [0xff0000, 0x00ff00].contains(color)), "{colors:x?}");
    screen.does("shower");
    assert_eq!(screen.pieces("world").0, 60);
    screen.does("bad");
    assert_eq!(screen.pieces("world").0, 60);
    screen.runs(5.);
    assert_eq!(screen.pieces("world"), (0, vec![]));
    assert_eq!(screen.number("rests"), 1.);
    assert!(screen.is_calm());
    let steps = screen.stats().steps;
    screen.runs(0.5);
    assert_eq!((screen.stats().steps, screen.number("rests")), (steps, 1.));
}


#[test]
fn the_camera_moves_presses_with_the_views() {
    let mut screen = Screen::open(
        r#"import p2d
        state taps = 0
        state fixed = 0
        ZStack(align: .topLeading) {
            Physics(gravity: [0, 0], bounds: false, camera: .fixed(at: [500, 300], zoom: 2)) {
                Rect().frame(width: 20, height: 20).offset(x: 500, y: 300).onTap { taps += 1 }.id("card")
                Rect().frame(width: 20, height: 20).offset(x: 460, y: 290).body(.dynamic, drag: true).id("ball")
            }.frame(width: 160, height: 120).id("world")
            Text("score").frame(width: 60, height: 20).onTap { fixed += 1 }
        }.frame(width: 160, height: 120)"#,
        surface(160., 120.),
    );
    let within = |screen: &mut Screen, id: &str, x: f64, y: f64| {
        let instance = screen.page.named_instance(id).unwrap();
        let hits = screen.page.hits_at(Point { x, y }).unwrap();
        hits.into_iter().find(|hit| hit.instance == instance).map(|hit| [hit.point.x, hit.point.y])
    };
    for (x, y, local) in [(80., 60., [0., 0.]), (100., 80., [10., 10.]), (119., 99., [19.5, 19.5])] {
        assert_eq!(within(&mut screen, "card", x, y), Some(local));
    }
    for (x, y, counts) in [(118., 98., [1., 0.]), (125., 98., [1., 0.]), (78., 98., [1., 0.]), (10., 10., [1., 1.])] {
        screen.click(x, y);
        assert_eq!(["taps", "fixed"].map(|name| screen.number(name)), counts, "{x} {y}");
    }
    within(&mut screen, "ball", 20., 60.).unwrap().map(|local| near(local, 10., 0.001));
    screen.grab(DOWN, 20., 60.);
    screen.grab(DRAG, 60., 60.);
    screen.runs(1.);
    near(within(&mut screen, "ball", 60., 60.).unwrap()[0], 10., 3.);
    screen.grab(UP, 60., 60.);
}
