use super::stage::{Reply, Stage};
use loom_compiler::{Options, Trust, libraries::{Libraries, Library}};
use loom_runtime::session::{Input, Input::{Bool, Double, Int, List, Null, Text}};

const MIDDLE: [f64; 2] = [100., 100.];
const HANDLED: u8 = 4;
const SHIFT: i64 = 1 << 17;
const COMMAND: i64 = 1 << 20;

fn open(source: &str) -> Stage {
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"user"}]}"#).unwrap());
    let options = Options { trust: Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let document = loom_compiler::compile(source, &options).unwrap_or_else(|error| panic!("{error:?}\n{source}")).document;
    let mut stage = Stage::open_document(source, document, 2);
    stage.draw(0., &[]);
    stage
}

fn direct(source: &str) -> Stage {
    let stage = open(source);
    stage.page(|live| live.display_link = true);
    stage
}

impl Stage {
    fn told_by(&self, kind: i64, [x, y]: [f64; 2], rest: &[Input<'_>]) -> (bool, Vec<String>) {
        let event = [&[Int(kind), Double(x), Double(y)], rest].concat();
        let reply = self.ask(&[Text("pointer"), List(&event), Double(x), Double(y), Int(0), Double(self.time), Bool(false), Double(3.), Double(0.)]);
        let events = Reply(&reply).emitted();
        (self.handled(&reply), events)
    }

    fn left(&self, points: &[[f64; 2]]) -> Vec<String> {
        let (first, last) = (points[0], points[points.len() - 1]);
        let mut events = self.told_by(0, first, &[Int(1)]).1;
        for &point in &points[1..] {
            events.extend(self.told_by(6, point, &[Double(3.)]).1);
        }
        events.extend(self.told_by(1, last, &[Null, Bool(false)]).1);
        events
    }
}

#[test]
fn a_tap_waits_for_the_release_and_a_drag_rules_it_out() {
    for body in [
        r#"Rect().frame(width: 100, height: 100).onTap { emit("tap") }.onDrag { emit("drag", ended) }"#,
        r#"ZStack { Rect().frame(width: 60, height: 60).onTap { emit("tap") } }.frame(width: 100, height: 100).onDrag { emit("drag", ended) }"#,
        r#"ZStack { Rect().frame(width: 60, height: 60).onDrag { emit("drag", ended) } }.frame(width: 100, height: 100).onTap { emit("tap") }"#,
    ] {
        let stage = direct(body);
        assert_eq!(stage.told_by(0, MIDDLE, &[Int(1)]).1, [""; 0], "{body}");
        assert_eq!(stage.told_by(1, MIDDLE, &[Null, Bool(false)]).1, ["tap"], "{body}");
        assert_eq!(stage.left(&[MIDDLE, [101., 101.]]), ["tap"], "{body}");
        assert_eq!(stage.left(&[MIDDLE, [110., 100.]]), ["drag false", "drag true"], "{body}");
        assert_eq!(stage.left(&[MIDDLE, [110., 100.], MIDDLE]), ["drag false", "drag false", "drag true"], "{body}");
        assert_eq!(stage.left(&[MIDDLE]), ["tap"], "{body}");
    }
}

impl Stage {
    fn handled(&self, reply: &[u8]) -> bool {
        let mut reply = Reply(reply);
        reply.emitted();
        reply.byte();
        reply.byte() & HANDLED != 0
    }

    fn right(&self, points: &[[f64; 2]]) -> (bool, Vec<String>) {
        let (is_taken, mut events) = self.told_by(15, points[0], &[]);
        for &point in &points[1..] {
            events.extend(self.told_by(18, point, &[Double(3.), Int(SHIFT)]).1);
        }
        events.extend(self.told_by(19, points[points.len() - 1], &[Double(3.), Int(0)]).1);
        (is_taken, events)
    }

    fn roll(&self, [phase, momentum]: [i64; 2], dy: f64, modifiers: i64) -> (bool, Vec<String>) {
        self.told_by(3, [100., 50.], &[Double(0.), Double(dy), Int(phase), Int(momentum), Bool(true), Int(modifiers), Bool(true)])
    }
}

const TELLS: &str = r#".onDrag { emit("drag", button, dx, ended, join(modifiers, "+")) }"#;

#[test]
fn a_drag_that_reads_the_button_hears_the_right_one_too() {
    let stage = direct(&format!("ZStack {{ Rect().frame(width: 100, height: 100){TELLS} }}.frame(width: 200, height: 200)"));
    let away = [120., 100.];
    assert_eq!(stage.left(&[MIDDLE, away]), ["drag left 20 false ", "drag left 20 true "]);
    assert_eq!(stage.right(&[MIDDLE, away]), (true, vec!["drag right 20 false shift".into(), "drag right 20 true ".into()]));
    assert_eq!(stage.right(&[MIDDLE, [101., 100.]]), (true, vec![]));
    assert_eq!(stage.right(&[[20., 20.], away]), (false, vec![]));
    assert_eq!(stage.left(&[MIDDLE, away]), ["drag left 20 false ", "drag left 20 true "]);
}

#[test]
fn a_drag_that_does_not_read_the_button_stays_with_the_left_one() {
    for source in [
        r#"Rect().frame(width: 100, height: 100).onDrag { let far = dx * 2; emit("drag", far, ended) }"#,
        r#"state button = 40
Rect().frame(width: 100, height: 100).onDrag { let far = button; emit("drag", far, ended) }"#,
    ] {
        let stage = direct(source);
        assert_eq!(stage.right(&[MIDDLE, [120., 100.]]), (false, vec![]));
        assert_eq!(stage.left(&[MIDDLE, [120., 100.]]), ["drag 40 false", "drag 40 true"]);
    }
}

#[test]
fn the_nearest_of_a_menu_and_a_right_drag_takes_the_press() {
    let away = [120., 100.];
    let on_top = |inner: &str, outer: &str| {
        direct(&format!("ZStack {{ Rect().frame(width: 60, height: 60){inner} }}.frame(width: 140, height: 140){outer}"))
    };
    let menu = r#".onMenu { emit("menu") }"#;
    for (inner, outer, taken, events) in [
        (TELLS, menu, true, ["drag right 20 false shift", "drag right 20 true "].as_slice()),
        (menu, TELLS, true, &["menu"]),
        ("", &format!("{TELLS}{menu}"), true, &["menu"]),
        (r#".onDrag { emit("left") }"#, menu, true, &["menu"]),
        (r#".onDrag { emit("left") }"#, TELLS, true, &["drag right 20 false shift", "drag right 20 true "]),
    ] {
        let stage = on_top(inner, outer);
        assert_eq!(stage.right(&[MIDDLE, away]), (taken, events.iter().map(|event| (*event).to_owned()).collect()), "{inner} {outer}");
    }
    let stage = on_top(TELLS, menu);
    assert_eq!(stage.right(&[[40., 40.]]), (true, vec!["menu".into()]));
}

#[test]
fn a_press_that_a_menu_takes_is_not_left_to_the_view_around() {
    for (source, events) in [
        (r#"ZStack { Rect().frame(width: 100, height: 100).onMenu { emit("menu") } }.frame(width: 200, height: 200)"#, vec!["menu".to_owned()]),
        (r#"ZStack { Rect().frame(width: 100, height: 100).onTap { }.onMenu { } }.frame(width: 200, height: 200)"#, vec![]),
    ] {
        let stage = direct(source);
        assert_eq!(stage.told_by(15, MIDDLE, &[]), (true, events), "{source}");
        assert!(!stage.told_by(15, [10., 10.], &[]).0, "{source}");
    }
    assert!(!direct(r#"Rect().frame(width: 100, height: 100).onTap { }"#).told_by(15, MIDDLE, &[]).0);
}

#[test]
fn one_button_drags_at_a_time() {
    let stage = direct(&format!(r#"Rect().frame(width: 100, height: 100){TELLS}.onTap {{ emit("tap") }}"#));
    assert_eq!(stage.told_by(0, MIDDLE, &[Int(1)]).1, [""; 0]);
    assert_eq!(stage.told_by(6, [120., 100.], &[Double(3.)]).1, ["drag left 20 false "]);
    assert!(!stage.told_by(15, [120., 100.], &[]).0);
    for kind in [18, 19] {
        assert_eq!(stage.told_by(kind, [125., 100.], &[Double(3.), Int(0)]), (false, vec![]));
    }
    assert_eq!(stage.told_by(1, [130., 100.], &[Null, Bool(false)]).1, ["drag left 30 true "]);

    assert!(stage.told_by(15, MIDDLE, &[]).0);
    assert_eq!(stage.left(&[MIDDLE]), ["tap"]);
    assert_eq!(stage.told_by(18, [120., 100.], &[Double(3.), Int(0)]), (false, vec![]));

    assert!(stage.told_by(15, MIDDLE, &[]).0);
    assert_eq!(stage.told_by(18, [120., 100.], &[Double(3.), Int(0)]), (true, vec!["drag right 20 false ".into()]));
    assert_eq!(stage.told_by(19, [120., 100.], &[Double(3.), Int(0)]), (true, vec!["drag right 20 true ".into()]));
    assert_eq!(stage.left(&[MIDDLE]), ["tap"]);
}

#[test]
fn a_host_that_keeps_its_own_menus_begins_a_right_drag_by_itself() {
    let stage = direct(&format!(r#"Rect().frame(width: 100, height: 100){TELLS}"#));
    assert_eq!(stage.told_by(17, MIDDLE, &[Bool(true)]), (true, vec![]));
    assert_eq!(stage.told_by(18, [120., 100.], &[Double(3.), Int(0)]), (true, vec!["drag right 20 false ".into()]));
    assert_eq!(stage.told_by(17, MIDDLE, &[]), (false, vec![]));
    assert_eq!(stage.told_by(19, [120., 100.], &[Double(3.), Int(0)]), (true, vec!["drag right 20 true ".into()]));
    let stage = direct(r#"Rect().frame(width: 100, height: 100).onMenu { emit("menu") }"#);
    assert_eq!(stage.told_by(17, MIDDLE, &[Bool(true)]), (false, vec![]));
}

#[test]
fn a_right_drag_outlives_its_row_like_a_left_one() {
    let told = [("left", 0, 6, 1), ("right", 15, 18, 19)].map(|(button, down, moved, up)| {
        let mut stage = direct(&format!("state rows = [1, 2]\nScrollView {{ LazyVStack(spacing: 0) {{ for row in rows key row {{ Rect().frame(width: 200, height: 150){TELLS} }} }} }}.frame(width: 200, height: 200)"));
        let left = down == 0;
        stage.told_by(down, MIDDLE, if left { &[Int(1)] } else { &[] });
        let begun = stage.told_by(moved, [120., 100.], if left { &[Double(3.)] } else { &[Double(3.), Int(0)] }).1;
        assert_eq!(begun, [format!("drag {button} 20 false ")]);
        stage.draw(1., &[("rows", List(&[Int(2)]))]);
        stage.told_by(up, [130., 100.], if left { &[Null, Bool(false)] } else { &[Double(3.), Int(0)] }).1
    });
    assert_eq!(told, [["drag left 30 true "], ["drag right 30 true "]]);
}

fn list(rows: &str) -> Stage {
    direct(&format!(r#"import ui
ScrollView {{ VStack(spacing: 0) {{
    {rows}
    Rect().frame(width: 200, height: 900)
}} }}.frame(width: 200, height: 200).id("list")"#))
}

fn zoom() -> Stage {
    list(r#"Rect().frame(width: 200, height: 100).onScroll {
        emit("wheel", dy, phase)
        if !contains(modifiers, "cmd") { ui.pass() }
    }"#)
}

#[test]
fn a_wheel_that_a_handler_leaves_scrolls_the_list_around_it() {
    let stage = zoom();
    assert_eq!(stage.roll([0, 0], -20., COMMAND), (true, vec!["wheel -20 ".into()]));
    assert_eq!(stage.offset("list"), 0.);
    assert_eq!(stage.roll([0, 0], -20., 0), (true, vec!["wheel -20 ".into()]));
    assert_eq!(stage.offset("list"), 20.);
    assert_eq!(stage.roll([0, 0], -10., 0), (true, vec!["wheel -10 ".into()]));
    assert_eq!(stage.offset("list"), 30.);
    assert_eq!(stage.roll([0, 0], -20., COMMAND), (true, vec!["wheel -20 ".into()]));
    assert_eq!(stage.offset("list"), 30.);
}

#[test]
fn the_first_event_decides_for_the_whole_scroll_gesture() {
    let stage = zoom();
    assert_eq!(stage.roll([1, 0], -10., 0), (true, vec!["wheel -10 began".into()]));
    assert_eq!(stage.offset("list"), 10.);
    for (phase, offset) in [([4, 0], 20.), ([8, 0], 30.), ([0, 1], 40.), ([0, 4], 50.), ([0, 8], 60.)] {
        assert_eq!(stage.roll(phase, -10., COMMAND).1, [""; 0], "{phase:?}");
        assert_eq!(stage.offset("list"), offset, "{phase:?}");
    }
    let stage = zoom();
    assert_eq!(stage.roll([1, 0], -10., COMMAND), (true, vec!["wheel -10 began".into()]));
    assert_eq!(stage.roll([4, 0], -10., 0), (true, vec!["wheel -10 changed".into()]));
    assert_eq!(stage.roll([8, 0], 0., 0), (true, vec!["wheel 0 ended".into()]));
    assert_eq!(stage.offset("list"), 0.);
}

#[test]
fn a_wheel_that_nothing_on_the_page_takes_is_left_to_the_view_around_the_page() {
    let page = |block: &str| direct(&format!("import ui\nRect().frame(width: 200, height: 200).onScroll {{ {block} }}"));
    let stage = page(r#"emit("wheel"); ui.pass()"#);
    for phase in [[0, 0], [1, 0]] {
        assert_eq!(stage.roll(phase, -20., 0), (false, vec!["wheel".into()]), "{phase:?}");
    }
    for phase in [[4, 0], [8, 0], [0, 1], [0, 8]] {
        assert_eq!(stage.roll(phase, -20., 0), (false, vec![]), "{phase:?}");
    }
    let stage = page(r#"emit("wheel")"#);
    for phase in [[0, 0], [1, 0], [4, 0], [8, 0]] {
        assert_eq!(stage.roll(phase, -20., 0), (true, vec!["wheel".into()]), "{phase:?}");
    }
    assert_eq!(direct("Rect().frame(width: 200, height: 200)").roll([1, 0], -20., 0), (false, vec![]));
}

#[test]
fn a_wheel_of_a_hosted_page_is_left_to_its_list() {
    let stage = zoom();
    let turn = |modifiers| {
        let row = [Int(3), Double(100.), Double(50.), Double(0.), Double(-20.), Int(0), Int(0), Bool(true), Int(modifiers), Bool(true)];
        stage.events([100., 50.], &[&[Int(24), Bool(true)], &row]).1
    };
    assert_eq!(turn(COMMAND), ["wheel -20 began"]);
    assert_eq!(stage.offset("list"), 0.);
    let stage = zoom();
    let row = [Int(3), Double(100.), Double(50.), Double(0.), Double(-20.), Int(0), Int(0), Bool(true), Int(0), Bool(true)];
    assert_eq!(stage.events([100., 50.], &[&[Int(24), Bool(true)], &row]).1, ["wheel -20 began"]);
    assert_eq!(stage.offset("list"), 20.);
    assert_eq!(stage.events([100., 50.], &[&row]).1, [""; 0]);
    assert_eq!(stage.offset("list"), 40.);
}

#[test]
fn a_host_that_keeps_its_own_drags_moves_with_the_left_button() {
    let stage = open(r#"state told = ""
    for row in [7] key row {
        Rect().frame(width: 100, height: 100).onDrag { let twice = dx * 2; told = "\(row) \(button) \(twice)" }
    }"#);
    let action = stage.page(|live| {
        let session = live.page.snapshot().unwrap().session;
        let found = session.properties().iter().find(|property| property.key == 74);
        found.and_then(|property| property.action).unwrap().0
    });
    let drag = [Int(7), Int(0), Double(20.), Double(0.), Bool(false), Double(0.), Double(0.), Double(0.), Double(0.), Bool(true), List(&[])];
    stage.ask(&[Text("send"), Double(0.), List(&[Int(9), Int(i64::from(action)), List(&drag), Text("")])]);
    assert_eq!(stage.value("told"), "7 left 40");
}

#[test]
fn a_wheel_goes_from_handler_to_handler_until_one_keeps_it() {
    let stage = direct(r#"import ui
state keeps = false
state seen = 0
ZStack {
    if seen < 3 { Rect().frame(width: 10, height: 10) }
    Rect().frame(width: 100, height: 200).onScroll { emit("inner", phase); seen += 1; ui.pass() }
}.frame(width: 200, height: 200).onScroll { emit("outer", phase); if !keeps { ui.pass() } }"#);
    assert_eq!(stage.roll([0, 0], -20., 0), (false, vec!["inner ".into(), "outer ".into()]));
    stage.set("keeps", Bool(true));
    for _ in 0..3 {
        assert_eq!(stage.roll([0, 0], -20., 0), (true, vec!["inner ".into(), "outer ".into()]));
    }
    assert_eq!(stage.roll([1, 0], -20., 0), (true, vec!["inner began".into(), "outer began".into()]));
    assert_eq!(stage.roll([4, 0], -20., 0), (true, vec!["outer changed".into()]));
    assert_eq!(stage.roll([8, 0], 0., 0), (true, vec!["outer ended".into()]));
}

#[test]
fn a_handler_of_a_hosted_page_hears_the_gesture_and_the_glide_as_its_host_sends_them() {
    let stage = list(r#"Rect().frame(width: 200, height: 100).onScroll { emit("wheel", phase, momentumPhase, dy) }"#);
    let turn = |phase, momentum, dy| {
        let row = [Int(3), Double(100.), Double(50.), Double(0.), Double(dy), Int(phase), Int(momentum), Bool(true), Int(0), Bool(false)];
        stage.events([100., 50.], &[&[Int(24), Bool(true)], &row])
    };
    let steps = [(0, 0, -20.), (0, 0, -20.), (8, 0, 0.), (0, 4, -5.), (0, 4, -5.), (0, 8, 0.)];
    let heard: Vec<_> = steps.iter().flat_map(|&(phase, momentum, dy)| turn(phase, momentum, dy).1).collect();
    assert_eq!(heard, ["wheel began  -20", "wheel changed  -20", "wheel ended  0", "wheel  began -5", "wheel  changed -5", "wheel  ended 0"]);
    assert_eq!(stage.offset("list"), 0.);
}

#[test]
fn a_gesture_that_a_host_never_ended_rests_and_the_next_one_finds_its_handler() {
    let mut stage = direct(r#"VStack(spacing: 0) {
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Rect().frame(width: 200, height: 900).onScroll { emit("row") } } }.frame(width: 200, height: 100).id("list")
        Rect().frame(width: 200, height: 100).onScroll { emit("wheel", phase) }
    }"#);
    let turn = |stage: &Stage, y| {
        let row = [Int(3), Double(100.), Double(y), Double(0.), Double(-20.), Int(0), Int(0), Bool(true), Int(0), Bool(false)];
        stage.events([100., y], &[&[Int(24), Bool(true)], &row]).1
    };
    assert_eq!(turn(&stage, 20.), [""; 0]);
    assert_eq!(turn(&stage, 60.), [""; 0]);
    assert_eq!(stage.offset("list"), 40.);
    stage.draw(1., &[]);
    assert_eq!(turn(&stage, 150.), ["wheel began"]);
}
