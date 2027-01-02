use super::{commands::control, stage::Stage};
use loom_runtime::{display::{Affine, Effect, Step}, session::Input::*};

const OPTIONS: &str = r#"leading: [["id": "read", "title": "Read"]], trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive", "color": .red]]"#;

struct Rows(Stage);

impl Rows {
    fn open(source: &str) -> Self {
        let mut stage = Stage::open(source);
        stage.size = [300., 200.];
        stage.draw(0., &[]);
        Self(stage)
    }

    fn list(reveal: &str) -> Self {
        Self::open(&format!(r#"
            state gone = false
            ScrollView {{ List(spacing: 0) {{ for row in range(gone ? 0 : 20) key row {{
                Rect().frame(height: 50).fillWidth().id("row" + str(row)).onTap {{ emit("tap", row) }}.reveal({reveal}) {{ emit("swipe", row, action) }}
            }} }} }}.id("list")
        "#))
    }

    fn pass(&mut self, seconds: f64) {
        let time = self.0.time + seconds;
        self.0.time = time;
        self.0.ask(&[Text("stepRows"), Double(time)]);
        self.0.draw(time, &[]);
    }

    fn turn(&mut self, at: [f64; 2], [dx, dy]: [f64; 2], phase: i64, momentum: i64, precise: bool) -> Vec<String> {
        self.0.touch(control::WHEEL, at, &[Double(dx), Double(dy), Int(phase), Int(momentum), Bool(precise), Int(0), Bool(true)])
    }

    fn wheel(&mut self, at: [f64; 2], dx: f64, dy: f64) -> Vec<String> {
        self.turn(at, [dx, dy], 0, 0, true)
    }

    fn notch(&mut self, at: [f64; 2], dy: f64) -> Vec<String> {
        self.turn(at, [0., dy], 0, 0, false)
    }

    fn lift(&mut self, at: [f64; 2]) -> Vec<String> {
        self.turn(at, [0.; 2], 8, 0, true)
    }

    fn swipe(&mut self, at: [f64; 2], distance: f64) -> Vec<String> {
        let mut heard = Vec::new();
        for _ in 0..10 {
            self.0.time += 0.05;
            heard.extend(self.wheel(at, distance / 10., 0.));
        }
        self.0.time += 0.2;
        heard.extend(self.lift(at));
        self.pass(0.);
        heard
    }

    fn settle(&mut self, at: [f64; 2], distance: f64) -> Vec<String> {
        let heard = self.swipe(at, distance);
        self.pass(3.);
        heard
    }

    fn places(&self) -> Vec<f64> {
        self.0.page(|live| live.page.swiped_rows().iter().map(|row| row.direction * row.motion.body().value).collect())
    }

    fn is_held(&self) -> bool {
        self.0.page(|live| live.page.held_swipe().is_some())
    }

    fn send(&mut self, event: &[loom_runtime::session::Input<'_>]) -> Vec<String> {
        self.0.events([150., 25.], &[event]).1
    }

    fn escape(&mut self) -> Vec<String> {
        self.send(&[Int(control::KEY), Text("escape")])
    }

    fn click(&mut self, at: [f64; 2]) -> Vec<String> {
        let heard = self.0.click(at);
        self.pass(0.);
        heard
    }
}

const FIRST: [f64; 2] = [150., 25.];

#[test]
fn the_first_movement_of_a_wheel_gesture_locks_its_axis() {
    let mut rows = Rows::list(OPTIONS);
    rows.wheel(FIRST, 2., -10.);
    rows.0.time += 0.02;
    rows.wheel(FIRST, 80., 0.);
    assert!(!rows.is_held());
    rows.lift(FIRST);
    rows.pass(0.);
    assert_eq!((rows.0.offset("list"), rows.places()), (10., vec![]));
    rows.0.time += 1.;
    rows.wheel(FIRST, 40., -2.);
    rows.0.time += 0.02;
    rows.wheel(FIRST, 0., -50.);
    assert_eq!((rows.0.offset("list"), rows.places()), (10., vec![40.]));
    rows.0.time += 5.;
    rows.wheel(FIRST, 5., -50.);
    assert_eq!(rows.places(), [45.]);
    assert!(rows.is_held());
}

#[test]
fn a_mouse_wheel_and_a_mouse_drag_do_not_move_a_row() {
    let mut rows = Rows::list(OPTIONS);
    rows.turn(FIRST, [120., 0.], 0, 0, false);
    assert!(!rows.is_held());
    let mut heard = rows.0.press([50., 25.]);
    heard.extend(rows.0.touch(control::MOVE_PRESS, [200., 25.], &[Double(3.)]));
    heard.extend(rows.0.release([200., 25.]));
    rows.pass(0.);
    assert_eq!((heard, rows.places()), (vec![], vec![]));
}

#[test]
fn a_click_a_notch_escape_and_another_row_close_the_open_one() {
    for closer in 0..3 {
        let mut rows = Rows::list(OPTIONS);
        assert!(rows.settle(FIRST, 60.).is_empty());
        assert!(rows.places().len() == 1 && rows.places()[0] > 40., "{:?}", rows.places());
        let heard = match closer {
            0 => rows.click([200., 25.]),
            1 => rows.notch([150., 125.], -1.),
            _ => rows.escape(),
        };
        rows.pass(3.);
        assert_eq!((heard, rows.places()), (vec![], vec![]), "{closer}");
    }
    let mut rows = Rows::list(OPTIONS);
    rows.settle(FIRST, 60.);
    rows.settle([150., 75.], 60.);
    assert!(rows.places().len() == 1 && rows.places()[0] > 40., "{:?}", rows.places());
    assert_eq!(rows.click([200., 125.]), ["tap 2"]);
}

#[test]
fn a_wheel_after_a_swipe_goes_to_what_is_under_the_pointer_of_the_closing_row() {
    let uncovered = r#"VStack(spacing: 0) {
        ScrollView { Rect().frame(height: 600).fillWidth() }.frame(height: 100).fillWidth().opacity(env.reduceMotion ? 1 : 0.9).id("view").reveal(OPTIONS) { emit("swipe", action) }
        Spacer()
    }"#;
    let moved = r#"VStack(spacing: 0) {
        HStack(spacing: 0) {
            Rect().frame(width: 150, height: 100)
            ScrollView { Rect().frame(height: 600).fillWidth() }.frame(width: 150, height: 100).id("view")
        }.frame(width: 300, height: 100).opacity(env.reduceMotion ? 1 : 0.9).reveal(OPTIONS) { emit("swipe", action) }
        Spacer()
    }"#;
    for (source, x, scrolls) in [(uncovered, 270., true), (moved, 90., false)] {
        let mut rows = Rows::open(&source.replace("OPTIONS", OPTIONS));
        rows.0.reduces_motion = true;
        rows.pass(0.);
        rows.settle(FIRST, -100.);
        assert_eq!(rows.0.offset("view"), 0.);
        rows.notch([x, 25.], -30.);
        rows.pass(0.);
        assert_eq!(rows.0.offset("view") > 0., scrolls, "{x}");
    }
}

#[test]
fn a_hidden_container_drops_the_swipe_of_its_row() {
    let mut rows = Rows::open(&format!(r#"
        state gone = false
        VStack(spacing: 0) {{
            VStack {{ Rect().frame(height: 50).fillWidth().reveal({OPTIONS}) {{ emit("swipe", action) }} }}.hidden(gone)
            Spacer()
        }}
    "#));
    rows.swipe(FIRST, -100.);
    assert_eq!(rows.places().len(), 1);
    rows.0.set("gone", Bool(true));
    rows.pass(0.);
    assert_eq!(rows.places(), Vec::<f64>::new());
}

#[test]
fn a_new_touch_drops_the_axis_and_the_unfinished_swipe_of_the_one_before() {
    let mut page = Rows::open(r#"ScrollView { Rect().frame(width: 300, height: 600).onSwipe { emit("page", direction) } }"#);
    page.wheel(FIRST, 0., -30.);
    page.0.time += 0.01;
    page.send(&[Int(control::CANCEL_SCROLL)]);
    page.wheel(FIRST, -120., 0.);
    assert_eq!(page.lift(FIRST), ["page 1"]);

    let mut view = Rows::open(r#"Rect().frame(width: 300, height: 200).onSwipe { emit("page", direction) }"#);
    assert!(view.wheel(FIRST, -120., 0.).is_empty());
    view.0.time += 0.01;
    view.send(&[Int(control::CANCEL_SCROLL)]);
    view.wheel(FIRST, 120., 0.);
    assert_eq!(view.lift(FIRST), ["page -1"]);
    view.0.time += 0.01;
    assert!(view.turn(FIRST, [120., 0.], 0, 4, true).is_empty());
    view.0.time += 0.01;
    view.send(&[Int(control::CANCEL_SCROLL)]);
    view.wheel(FIRST, -120., 0.);
    assert_eq!(view.lift(FIRST), ["page 1"]);
}

#[test]
fn a_cancelled_swipe_lets_the_next_gesture_scroll_at_once() {
    let mut page = Rows::open(r#"ScrollView { Rect().frame(width: 300, height: 600).onSwipe { emit("page", direction) } }.id("list")"#);
    let mut heard = page.wheel(FIRST, 60., 0.);
    heard.extend(page.send(&[Int(control::CANCEL_SCROLL)]));
    heard.extend(page.wheel(FIRST, 0., -30.));
    heard.extend(page.lift(FIRST));
    page.pass(0.);
    assert_eq!((page.0.offset("list"), heard), (30., vec![]));
    page.0.time += 1.;
    assert_eq!(page.swipe(FIRST, -60.), ["page 1"]);
}

#[test]
fn a_cancelled_page_turn_cannot_settle_later() {
    let mut pager = Rows::open(r#"
        state page = 0
        Pager(selection: $page) { Rect()
Rect() }.frame(width: 300, height: 200).onChange { emit("page", newValue) }.id("pager")
    "#);
    pager.turn(FIRST, [-90., 0.], 1, 0, true);
    pager.turn(FIRST, [-90., 0.], 2, 0, true);
    pager.pass(0.);
    assert_eq!(pager.0.offset("pager"), 180.);
    let mut heard = pager.send(&[Int(control::CANCEL_SCROLL)]);
    pager.pass(1.);
    assert_eq!((pager.0.offset("pager"), heard.len()), (0., 0));
    heard.extend(pager.turn(FIRST, [-90., 0.], 1, 0, true));
    heard.extend(pager.turn(FIRST, [-90., 0.], 2, 0, true));
    heard.extend(pager.lift(FIRST));
    pager.pass(1.);
    assert_eq!(heard, ["page 1"]);
}

#[test]
fn a_drag_of_the_apps_own_reports_its_phases_at_the_width_of_the_moment() {
    for (width, progress) in [(300., "0.1"), (150., "0.2")] {
        let mut view = Rows::open(r#"Rect().fillWidth().frame(height: 200).onSwipeDrag(leading: true) { emit("drag", phase, progress, translation) }"#);
        let at = [50., 25.];
        let mut heard = view.wheel(at, -30., 0.);
        heard.extend(view.lift(at));
        view.0.time += 1.;
        heard.extend(view.wheel(at, 30., 0.));
        view.0.size = [width, 200.];
        view.pass(0.);
        heard.extend(view.wheel(at, 45., 0.));
        heard.extend(view.lift(at));
        heard.extend(view.wheel(at, 30., 0.));
        heard.extend(view.send(&[Int(control::CANCEL_SCROLL)]));
        assert_eq!(heard, [
            "drag began 0 0".to_owned(), "drag changed 0.1 30".into(), "drag changed 0.25 75".into(), "drag ended 0.25 75".into(),
            "drag began 0 0".into(), format!("drag changed {progress} 30"), format!("drag cancelled {progress} 30"),
        ]);
    }
}

#[test]
fn a_wheel_notch_does_not_lose_the_lift_of_a_trackpad() {
    let mut rows = Rows::list(OPTIONS);
    rows.wheel(FIRST, 80., 0.);
    assert!(rows.is_held());
    rows.notch(FIRST, -1.);
    rows.lift(FIRST);
    rows.pass(0.5);
    assert!(!rows.is_held());
}

#[test]
fn a_cancelled_press_on_a_button_of_a_row_can_be_pressed_again() {
    let mut rows = Rows::list(OPTIONS);
    rows.settle(FIRST, -100.);
    let mut heard = rows.0.press([270., 25.]);
    heard.extend(rows.send(&[Int(control::CANCEL_PRESS)]));
    assert!(heard.is_empty(), "{heard:?}");
    assert_eq!(rows.click([270., 25.]), ["swipe 0 archive"]);
}

#[test]
fn a_cancelled_long_press_does_not_cancel_the_button_of_a_row() {
    let mut rows = Rows::open(&format!(r#"
        state log = ""
        VStack(spacing: 0) {{
            Rect().frame(width: 300, height: 50).reveal({OPTIONS}) {{ log = log + "swipe " + action }}
            Rect().fillWidth().frame(height: 50).onLongPress {{ log = log + "hold," }}
            Spacer()
        }}.fillHeight()
    "#));
    rows.0.press([100., 75.]);
    rows.0.time += 1.;
    rows.send(&[Int(control::CHECK_HOLD), Double(100.), Double(75.)]);
    rows.pass(0.);
    assert_eq!(rows.0.value("log"), "hold,");
    rows.send(&[Int(control::CANCEL_PRESS)]);
    rows.settle(FIRST, 80.);
    rows.click([25., 25.]);
    assert_eq!(rows.0.value("log"), "hold,swipe read");
}

#[test]
fn closing_an_open_row_does_not_press_it() {
    for x in [150., 210.] {
        let mut rows = Rows::open(&format!(r#"
            ZStack(alignment: .topLeading) {{
                Rect().fillWidth().fillHeight().onPress {{ emit("behind") }}.onTap {{ emit("tap") }}
                Rect().frame(width: 180, height: 50).onPress {{ emit("press", pressed) }}.reveal({OPTIONS}) {{ }}
            }}.fillWidth().fillHeight()
        "#));
        rows.settle(FIRST, 80.);
        assert_eq!(rows.places().len(), 1);
        let heard = rows.click([x, 25.]);
        rows.pass(3.);
        assert_eq!((heard, rows.places()), (vec![], vec![]), "{x}");
    }
}

#[test]
fn the_release_of_a_tab_beside_an_open_row_selects_it() {
    let mut rows = Rows::open(&format!(r#"
        meta tabGroup = "tabs"
        meta tabGroupState = "group"
        state group = ["selected": 0, "reorder": false, "hidden": false]
        on tabSelect(index, dragged) {{ emit("select", index) }}
        VStack(spacing: 0) {{
            Rect().fillWidth().frame(height: 50).id("row").reveal({OPTIONS}) {{ }}
            HStack(spacing: 0) {{
                Rect().frame(width: 150, height: 48).id("tabs.item.a")
                Rect().frame(width: 150, height: 48).id("tabs.item.b")
            }}.id("tabs").frame(width: 300, height: 48)
            Spacer()
        }}.fillHeight()
    "#));
    rows.settle(FIRST, 80.);
    assert_eq!(rows.places().len(), 1);
    assert_eq!(rows.click([225., 75.]), ["select 1"]);
}

#[test]
fn a_double_click_on_a_button_of_a_row_does_not_tap_its_parent_twice() {
    let mut rows = Rows::open(r#"
        VStack(spacing: 0) {
            Rect().frame(width: 300, height: 50).onTap { emit("tap") }.reveal(leading: [["id": "read", "title": "Read", "closeOnUpdate": true]]) { emit("swipe", action) }
            Spacer()
        }.fillHeight().onDoubleTap { emit("double") }
    "#);
    rows.settle(FIRST, 80.);
    let mut heard = Vec::new();
    for clicks in [1, 2] {
        heard.extend(rows.0.touch(control::PRESS, [25., 25.], &[Int(clicks)]));
        heard.extend(rows.0.release([25., 25.]));
    }
    assert_eq!(heard, ["swipe read"]);
}

#[test]
fn a_filling_button_slides_the_row_from_the_moment_of_its_click() {
    let mut rows = Rows::list(r#"trailing: [["id": "archive", "title": "Archive", "fill": true]]"#);
    rows.settle(FIRST, -100.);
    let open = rows.places()[0];
    assert!((-100. ..-10.).contains(&open), "{open}");
    rows.0.press([270., 25.]);
    rows.0.time += 2.;
    assert_eq!(rows.0.release([270., 25.]), ["swipe 0 archive"]);
    assert_eq!(rows.places(), [open]);
    rows.pass(0.1);
    assert!(rows.places()[0] < open, "{:?} {open}", rows.places());
}

#[test]
fn the_options_of_a_row_follow_its_animated_place() {
    let mut rows = Rows::open(r#"
        state gone = false
        VStack(spacing: 0) {
            Rect().frame(height: gone ? 0 : 100).fillWidth()
            Rect().frame(height: 50).fillWidth().animation(duration: 1, curve: "linear")
                .reveal(trailing: [["id": "pin", "title": "Pin", "icon": "pin"]]) { emit("swipe", action) }
            Spacer()
        }
    "#);
    rows.settle([150., 125.], -100.);
    let drawn = |rows: &Rows| crate::with_page_snapshot(rows.0.id, |snapshot| {
        let commands = &snapshot.display.drawing().unwrap().commands;
        let (at, frame) = commands.iter().enumerate().rev().find_map(|(at, command)| match command.step {
            Step::RowLabel { frame, .. } => Some((at, frame)),
            _ => None,
        }).expect("a label of the option");
        let turns = commands[..at].iter().rev().filter_map(|group| match group.step {
            Step::Group { effect: Effect::Transform(turn), end } if end as usize > at => Some(turn),
            _ => None,
        });
        turns.fold(Affine::moved(0., 0.), |place, turn| place.then(turn)).bounds(frame).y
    }).unwrap();
    let rest = drawn(&rows);
    rows.0.set("gone", Bool(true));
    rows.pass(0.);
    rows.pass(0.5);
    let half = drawn(&rows);
    assert!((half - (rest - 50.)).abs() <= 0.5, "{rest} {half}");
    rows.pass(1.);
    let end = drawn(&rows);
    assert!((end - (rest - 100.)).abs() <= 0.5, "{rest} {end}");
}
