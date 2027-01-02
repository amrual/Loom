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

const BIRTHDAY: &str = r#"VStack(spacing: 0) {
    if above { Rect().frame(height: 1) }
    Text("June").selectable().id("date")
    Rect().frame(width: 40, height: 20).onTap { emit("gift") }.preservesTextSelectionOnPress("date")
}"#;

#[test]
fn profile_gift_after_window_input_moves_the_date() {
    let stage = direct(&format!(r#"state above = false
        on windowInput(kind, dx, dy, phase, precise, over, momentum) {{ if kind == "press" {{ above = !above }} }}
        {BIRTHDAY}"#));
    stage.told_by(0, [85., 90.], &[Int(2)]);
    stage.told_by(1, [85., 90.], &[Null, Bool(false)]);
    assert_eq!(super::program::selected_text(stage.id).as_deref(), Some("June"));
    assert_eq!(stage.left(&[[85., 108.]]), ["gift"]);
    assert_eq!(super::program::selected_text(stage.id).as_deref(), Some("June"));
}

#[test]
fn profile_gift_after_a_drag_split_over_batches() {
    let stage = direct(&format!("state above = false\n{BIRTHDAY}"));
    let y = Double(90.);
    let down = [Int(0), Double(81.), y, Int(1)];
    let drag = [Int(6), Double(117.), y, Double(3.)];
    let up = [Int(1), Double(117.), y, Null, Bool(false)];
    let gift = [Int(0), Double(85.), Double(108.), Int(1)];
    let all = [&down[..], &drag, &up, &gift];
    for split in [4, 3, 1] {
        let (first, rest) = all.split_at(split);
        stage.events([85., 108.], first);
        if !rest.is_empty() { stage.events([85., 108.], rest); }
        assert_eq!(super::program::selected_text(stage.id).as_deref(), Some("June"), "{split}");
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
fn a_left_click_does_not_end_a_right_drag_of_the_model() {
    let stage = open(r#"Rect().frame(width: 200, height: 200)
        .onDoubleTap { emit("reset") }
        .onDrag { emit("dragged", dx, dy, began, ended, button) }"#);
    stage.page(|live| live.surface.renders_frames = true);
    assert!(stage.told_by(17, MIDDLE, &[Bool(true)]).0);
    let drag = |kind, x| stage.told_by(kind, [x, 100.], &[Double(3.), Int(0)]).1;
    assert_eq!(drag(18, 120.), ["dragged 20 0 true false right"]);
    assert_eq!(stage.told_by(0, [120., 100.], &[Int(1)]).1, [""; 0]);
    assert_eq!(stage.told_by(6, [125., 100.], &[Double(3.)]).1, [""; 0]);
    assert_eq!(stage.told_by(1, [125., 100.], &[Null, Bool(false), Int(1)]).1, [""; 0]);
    assert_eq!(drag(18, 130.), ["dragged 30 0 false false right"]);
    assert_eq!(drag(19, 130.), ["dragged 30 0 false true right"]);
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
fn releasing_a_stationary_right_press_does_not_end_a_left_drag() {
    for mac in [true, false] {
        let stage = open(&format!(r#"Rect().frame(width: 200, height: 200){TELLS}.onDoubleTap {{ emit("reset") }}"#));
        stage.page(|live| {
            live.display_link = mac;
            live.surface.renders_frames = !mac;
        });
        assert!(stage.told_by(17, MIDDLE, &[Bool(true)]).0);
        assert_eq!(stage.told_by(0, MIDDLE, &[Int(1)]).1, [""; 0]);
        assert_eq!(stage.told_by(6, [120., 100.], &[Double(3.)]).1, ["drag left 20 false "]);
        assert_eq!(stage.told_by(19, [120., 100.], &[Double(3.), Int(0)]), (false, vec![]), "mac={mac}");
        assert_eq!(stage.told_by(6, [130., 100.], &[Double(3.)]).1, ["drag left 30 false "]);
        assert_eq!(stage.told_by(1, [130., 100.], &[Null, Bool(false), Int(1)]).1, ["drag left 30 true "]);
    }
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
fn wheel_target_keeps_local_coordinates_phases_and_modifiers_through_momentum() {
    let mut stage = direct(r#"ZStack(alignment: .topLeading) {
        Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
            .onScroll { emit("at", x, y, dy, t, phase, momentumPhase, momentum, precise, contains(modifiers, "shift")) }
    }.frame(width: 200, height: 200)"#);
    let inside = [130., 70.];
    let outside = [350., 250.];
    for (index, (phase, momentum, expected)) in [
        (1, 0, "at 30 20 1 10 began  false true true"),
        (4, 0, "at 250 200 2 11 changed  false true false"),
        (8, 0, "at 250 200 3 12 ended  false true false"),
        (0, 1, "at 250 200 4 13  began true true false"),
        (0, 4, "at 250 200 5 14  changed true true false"),
        (0, 8, "at 250 200 6 15  ended true true false"),
    ].into_iter().enumerate() {
        stage.time = 10. + index as f64;
        let at = if index == 0 { inside } else { outside };
        let modifiers = if index == 0 { SHIFT } else { 0 };
        let row = [Double(0.), Double(1. + index as f64), Int(phase), Int(momentum), Bool(true), Int(modifiers), Bool(false)];
        assert_eq!(stage.told_by(3, at, &row), (true, vec![expected.into()]));
    }
    assert_eq!(stage.told_by(3, inside, &[Double(0.), Double(7.), Int(0), Int(4), Bool(true), Int(0), Bool(false)]), (false, vec![]));
}

#[test]
fn wheel_target_is_hit_for_each_notch_but_only_once_per_gesture() {
    let stage = direct(r#"VStack(spacing: 0) {
        Rect().frame(width: 200, height: 100).onScroll { emit("wheel", dy, precise, contains(modifiers, "shift")) }
        Rect().frame(width: 200, height: 100)
    }"#);
    let notch = [Double(0.), Double(3.), Int(0), Int(0), Bool(false), Int(SHIFT), Bool(false)];
    assert_eq!(stage.told_by(3, [100., 50.], &notch), (true, vec!["wheel 3 false true".into()]));
    assert_eq!(stage.told_by(3, [100., 150.], &notch), (false, vec![]));
    assert_eq!(stage.roll([0, 0], 3., 0), (true, vec!["wheel 3 true false".into()]));
    assert_eq!(stage.told_by(3, [100., 150.], &[Double(0.), Double(1.), Int(1), Int(0), Bool(true), Int(0), Bool(false)]), (false, vec![]));
    for phase in [[4, 0], [8, 0], [0, 1]] {
        assert_eq!(stage.roll(phase, 1., 0), (false, vec![]));
    }
}

#[test]
fn wheel_target_is_cancelled_once_and_stops_when_disabled() {
    let stage = direct(r#"state locked = false
        Rect().frame(width: 200, height: 200).busy(locked).disabled(locked).onScroll { emit("wheel", phase) }"#);
    assert_eq!(stage.roll([1, 0], 1., 0), (true, vec!["wheel began".into()]));
    assert_eq!(stage.roll([16, 0], 0., 0), (true, vec!["wheel cancelled".into()]));
    assert_eq!(stage.roll([16, 0], 0., 0), (false, vec![]));
    assert_eq!(stage.roll([0, 1], 1., 0), (false, vec![]));
    assert_eq!(stage.roll([1, 0], 1., 0), (true, vec!["wheel began".into()]));
    assert_eq!(stage.events(MIDDLE, &[&[Int(27)], &[Int(27)]]).1, ["wheel cancelled"]);
    assert_eq!(stage.roll([0, 1], 1., 0), (false, vec![]));
    assert_eq!(stage.roll([1, 0], 1., 0), (true, vec!["wheel began".into()]));
    stage.set("locked", Bool(true));
    assert_eq!(stage.roll([4, 0], 2., 0).1, [""; 0]);
}

#[test]
fn wheel_target_yields_to_a_scrolling_control_but_not_a_tap() {
    let stage = direct(r#"ZStack(alignment: .topLeading) {
        Rect().frame(width: 200, height: 200).onScroll { emit("wheel") }.yieldsToControls(true)
        Rect().frame(width: 80, height: 60).onTap { }
        ScrollView { Rect().frame(width: 80, height: 400) }.frame(width: 80, height: 100).margin(leading: 100).id("list")
    }.frame(width: 200, height: 200)"#);
    assert_eq!(stage.wheel([30., 20.], 0., -10.), ["wheel"]);
    assert!(stage.wheel([130., 40.], 0., -10.).is_empty());
    assert_eq!(stage.offset("list"), 10.);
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

fn glide(stage: &Stage, [x, y]: [f64; 2], phase: i64, momentum: i64, dy: f64) -> Vec<String> {
    let row = [Int(3), Double(x), Double(y), Double(0.), Double(dy), Int(phase), Int(momentum), Bool(true), Int(0), Bool(false)];
    stage.events([x, y], &[&[Int(24), Bool(true)], &row]).1
}

#[test]
fn a_handler_disabled_during_a_glide_does_not_hear_its_end() {
    let stage = direct(r#"state off = false
VStack(spacing: 0) {
    Rect().frame(width: 200, height: 100).onScroll { emit("upper", phase, momentumPhase) }.disabled(off)
    Rect().frame(width: 200, height: 100).onScroll { emit("lower", phase, momentumPhase) }
}"#);
    let heard = [(0, 0), (8, 0), (0, 4)].map(|(phase, momentum)| glide(&stage, [100., 50.], phase, momentum, -5.).concat());
    assert_eq!(heard, ["upper began ", "upper ended ", "upper  began"]);
    stage.set("off", Bool(true));
    assert_eq!(glide(&stage, [100., 150.], 0, 0, -5.), ["lower began "]);
}

#[test]
fn a_stopped_glide_ends_where_it_was_in_a_right_to_left_page() {
    let mut stage = direct(r#"Rect().frame(width: 200, height: 200).onScroll { emit("wheel", x, phase, momentumPhase) }"#);
    stage.right_to_left = true;
    stage.draw(0., &[]);
    let heard = [(0, 0), (8, 0), (0, 4)].map(|(phase, momentum)| glide(&stage, [150., 50.], phase, momentum, -5.).concat());
    assert_eq!(heard, ["wheel 50 began ", "wheel 50 ended ", "wheel 50  began"]);
    assert_eq!(glide(&stage, [150., 50.], 0, 0, -5.), ["wheel 50  ended", "wheel 50 began "]);
}

#[test]
fn a_press_on_a_view_that_hides_ends_where_the_pointer_is() {
    for gone in ["VStack { VIEW.hidden(off) }", "VStack { VIEW }.hidden(off)"] {
        let view = r#"Rect().frame(width: 160, height: 160).onPress { emit("press", pressed, x, y) }"#;
        let stage = direct(&format!("state off = false\nZStack {{ Rect().frame(width: 200, height: 200)\n {} }}", gone.replace("VIEW", view)));
        assert_eq!(stage.told_by(0, [150., 100.], &[Int(1)]).1, ["press true 130 80"], "{gone}");
        stage.set("off", Bool(true));
        assert_eq!(stage.told_by(1, [160., 110.], &[Null, Bool(false)]).1, ["press false 140 90"], "{gone}");
    }
}

#[test]
fn sideways_drift_keeps_vertical_scroll_inside_a_swipe_area() {
    for horizontal in [false, true] {
        let mut stage = Stage::open(r#"
            state n = 0
            ZStack(alignment: .topLeading) {
                ScrollView { VStack(spacing: 0) { Rect().frame(height: 900).fillWidth() } }.frame(width: 300, height: 400).id("list")
            }.frame(width: 300, height: 400).onSwipe { n += direction }
        "#);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let steps: &[_] = if horizontal {
            &[(-10., 0., 1), (-30., -1., 4), (-30., 0., 4), (0., 0., 8)]
        } else {
            &[(0., -10., 1), (-1., -12., 4), (-1., -12., 4), (-1., -12., 4), (0., 0., 8)]
        };
        for &(dx, dy, phase) in steps {
            stage.time += 0.016;
            stage.told_by(3, [150., 200.], &[Double(dx), Double(dy), Int(phase), Int(0), Bool(true), Int(0), Bool(false)]);
            stage.draw(stage.time, &[]);
        }
        if horizontal {
            assert_eq!(stage.value("n"), "1");
            assert_eq!(stage.offset("list"), 0.);
        } else {
            assert_eq!(stage.value("n"), "0");
            assert!(stage.offset("list") >= 40.);
        }
    }
}

#[test]
fn drag_speed_uses_timed_moves_and_expires_after_a_pause() {
    for pause in [false, true] {
        let mut stage = Stage::ready(r#"
            state speed = 0
            state vertical = 0
            state beganAt = []
            state calls = 0
            state ends = 0
            Rect().frame(width: 200, height: 200).onDrag {
                speed = vx
                vertical = vy
                if began { beganAt.append(calls) }
                calls += 1
                if ended { ends += 1 }
            }
        "#);
        stage.time = 1.;
        stage.told_by(0, [20., 20.], &[Int(1)]);
        let mut point = [20., 20.];
        for i in 1..=if pause { 2 } else { 6 } {
            let step = f64::from(i);
            stage.time = 1. + step * 0.01;
            point = if pause { [20. + step * 20., 20.] } else { [20. + step * 10., 20. + step * 5.] };
            stage.told_by(6, point, &[Double(3.)]);
        }
        if !pause {
            super::stage::within(stage.value("speed").parse().unwrap(), 1000., 50.);
        }
        stage.time = if pause { 1.5 } else { 1.065 };
        stage.told_by(1, point, &[Null, Bool(false)]);
        assert_eq!(stage.value("beganAt"), "[0]");
        assert_eq!(stage.value("ends"), "1");
        if pause {
            assert_eq!(stage.value("speed"), "0");
        } else {
            super::stage::within(stage.value("speed").parse().unwrap(), 1000., 50.);
            super::stage::within(stage.value("vertical").parse().unwrap(), 500., 25.);
        }
    }
}

#[test]
fn an_immediate_drag_can_begin_and_end_on_release() {
    let mut stage = Stage::ready(r#"
        state log = []
        Rect().frame(width: 200, height: 200).onDrag { log.append([began, ended]) }.dragThreshold(0)
    "#);
    stage.told_by(0, [20., 20.], &[Int(1)]);
    stage.time += 0.01;
    stage.told_by(1, [22., 20.], &[Null, Bool(false)]);
    assert_eq!(stage.value("log"), "[[true, true]]");
}

impl Stage {
    fn tab(&self, forward: bool) -> (u8, Vec<String>) {
        let pair: [&[Input]; 2] = [&[Int(5), Bool(forward)], &[Int(19)]];
        self.events([0.; 2], if self.on_mac { &pair[..1] } else { &pair })
    }
}

#[test]
fn tab_scrolls_every_list_around_what_it_chose() {
    for on_mac in [true, false] {
        let mut stage = open(include_str!("../../../../Tests/Fixtures/interaction-tab-reveals-the-focused-button-through-nested-scroll-views.loom"));
        (stage.on_mac, stage.size) = (on_mac, [300., 400.]);
        stage.draw(1., &[]);
        for (forward, offsets) in [(true, [0., 0.]), (true, [104., 148.]), (false, [104., 0.])] {
            stage.tab(forward);
            stage.draw(2., &[]);
            assert_eq!(["inner", "outer"].map(|name| stage.offset(name)), offsets, "{on_mac} {forward}");
        }
    }
}

#[test]
fn tab_shows_a_target_almost_as_tall_as_its_list_once() {
    for on_mac in [true, false] {
        let mut stage = open(r#"ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 200, height: 100)
            Button("Tall") {}.frame(width: 200, height: 196)
            Rect().frame(width: 200, height: 300)
        } }.frame(width: 200, height: 200).id("list")"#);
        stage.on_mac = on_mac;
        stage.wheel(MIDDLE, 0., -300.);
        assert_eq!(stage.offset("list"), 300.);
        stage.tab(true);
        assert_eq!(stage.offset("list"), 92., "{on_mac}");
    }
}

#[test]
fn a_tab_from_the_window_is_not_offered_to_the_document() {
    for on_mac in [true, false] {
        let mut stage = open(r#"import ui
on key(name) { emit("key", name); ui.pass() }
ScrollView { VStack(spacing: 0) {
    Rect().frame(width: 200, height: 300)
    Button("Last") {}.frame(width: 200, height: 30)
} }.frame(width: 200, height: 200).id("list")"#);
        stage.on_mac = on_mac;
        assert_eq!((stage.tab(true).1, stage.offset("list")), (vec![], 130.), "{on_mac}");
    }
}

#[test]
fn a_tab_that_moves_the_focus_is_answered_as_taken() {
    let one = r#"Button("One") {}.frame(width: 200, height: 30)"#;
    let two = r#"Button("Two") {}.frame(width: 200, height: 30)"#;
    let field = r#"TextField("Name", text: $text).frame(width: 200, height: 30).id("name")"#;
    let gap = "Rect().frame(width: 200, height: 300)";
    for (rows, taken) in [
        ([one, two], [true; 3]),
        ([one, field], [true; 3]),
        ([gap, field], [true, false, false]),
        ([gap, gap], [false; 3]),
    ] {
        for on_mac in [true, false] {
            let rows = rows.join("\n");
            let mut stage = open(&format!("state text = \"\"\nScrollView {{ VStack(spacing: 0) {{ {rows} }} }}.frame(width: 200, height: 200)"));
            stage.on_mac = on_mac;
            assert_eq!([(); 3].map(|()| stage.tab(true).0 & 1 == 1), taken, "{on_mac} {rows}");
        }
    }
}

#[test]
fn a_tab_that_only_drops_the_focus_is_not_answered_as_taken() {
    use loom_runtime::controls::typing::{Found, InputTarget, Typed};
    super::interaction::tests::install_field_host();
    let stage = open(r#"state text = ""
TextField("Name", text: $text).id("name").focusable(false)"#);
    super::interaction::tests::type_field(stage.id, Typed::Find(InputTarget::Name("name"), Found::Caret));
    let focus = || stage.page(|live| live.page.focused_identity());
    assert!(focus().is_some());
    assert_eq!((stage.tab(true).0 & 1, focus()), (0, None));
}

#[test]
fn mac_page_fling_continues_in_a_wrapper_beside_a_raised_header() {
    let mut page = Stage::open(r#"
        state shown = true
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 240, height: 20).zIndex(1)
            if shown { ScrollView { Rect().frame(width: 240, height: 4000) }.id("feed").fillWidth().fillHeight() }
        }.fillWidth().fillHeight()
    "#);
    page.on_mac = true;
    page.size = [240., 160.];
    page.draw(1., &[]);
    for (dy, phase, momentum) in [
        (0., 1, 0), (-10., 4, 0), (-10., 4, 0), (-10., 4, 0),
        (0., 8, 0), (-10., 0, 1), (-10., 0, 4), (-10., 0, 4),
    ] {
        page.told_by(3, [100., 80.], &[Int(0), Double(dy), Int(phase), Int(momentum), Bool(true), Int(0), Bool(false)]);
        page.draw(page.time + 0.016, &[]);
    }
    assert!(page.offset("feed") > 35.);
}

#[test]
fn mac_page_double_click_reaches_a_drag_target_once() {
    let mut page = Stage::open(r#"
        state doubles = 0
        Rect().fill(.accent).frame(width: 80, height: 40).onDoubleTap { doubles += 1 }.onDrag {}
    "#);
    page.on_mac = true;
    page.size = [80., 40.];
    page.draw(1., &[]);
    for (clicks, doubles) in [(1, "0"), (2, "1"), (1, "1")] {
        page.told_by(0, [40., 20.], &[Int(clicks)]);
        page.told_by(1, [40., 20.], &[Null, Bool(false), Int(clicks)]);
        assert_eq!(page.value("doubles"), doubles);
    }
}

#[test]
fn mac_page_host_wheel_turns_once_in_each_direction_and_passes_plain_content() {
    for inverted in [false, true] {
        let mut page = Stage::open(r#"
            state page = 0
            state turns = 0
            Pager(selection: page) { Rect().fill(.accent) Rect().fill(.separator) }.onChange { page = newValue turns = turns + 1 }.frame(width: 100, height: 100).id("pager")
        "#);
        let mut plain = Stage::open("Rect().fill(.accent).frame(width: 100, height: 100)");
        for stage in [&mut page, &mut plain] {
            stage.size = [100., 100.];
            stage.on_mac = true;
            stage.draw(0., &[]);
        }
        let wheel = |stage: &mut Stage, dx: f64, phase| {
            stage.draw(stage.time + 0.016, &[]);
            let delta = if inverted { -dx } else { dx };
            stage.told_by(29, [50., 50.], &[Double(delta), Int(0), Int(phase), Int(0), Bool(inverted)]).0
        };
        for (direction, selected, turns) in [(1., "1", "1"), (-1., "0", "2")] {
            let taken = [(0., 1), (30., 4), (40., 4), (0., 8)].map(|(dx, phase)| wheel(&mut page, dx * direction, phase));
            assert_eq!(taken, [false, true, true, false]);
            assert_eq!(page.value("page"), selected);
            assert_eq!(page.value("turns"), turns);
        }
        assert!(!wheel(&mut plain, 0., 1));
        assert!(!wheel(&mut plain, 30., 4));
    }
}

fn gesture_frame(stage: &Stage, time: f64, flags: i64) {
    let [width, height] = stage.size.map(Double);
    stage.ask(&[Text("render"), List(&[width, height, Double(time), Int(1), Int(1), Int(flags), Null, Int(1)]), List(&[])]);
}

fn gesture_page(source: &str, rtl: bool) -> Stage {
    let mut stage = Stage::open(source);
    stage.size = [400., 300.];
    stage.right_to_left = rtl;
    gesture_frame(&stage, 0., if rtl { 2 } else { 0 });
    stage
}

fn pad(handlers: &str, rtl: bool) -> Stage {
    gesture_page(&format!(r#"
        state log = []
        state scale = 1.0
        state angle = 0.0
        ZStack(alignment: .topLeading) {{
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
                {handlers}
        }}
    "#), rtl)
}

impl Stage {
    #[track_caller]
    fn gesture(&self, time: f64, flags: i64, threshold: f64, event: &[Input<'_>]) {
        let data = self.ask(&[Text("pointer"), List(event), Double(0.), Double(0.), Int(flags), Double(time), Bool(false), Double(threshold), Double(0.), Bool(false)]);
        let mut reply = Reply(&data);
        reply.emitted();
        let changed = reply.byte();
        reply.byte();
        reply.text();
        reply.number();
        reply.count();
        if changed & 8 != 0 {
            reply.0.split_off(..8).unwrap();
        }
    }

    #[track_caller]
    fn expect_gesture(&self, name: &str, expected: Input<'_>) {
        use loom_runtime::{model::Value, values::Values};

        #[track_caller]
        fn check(values: Values<'_>, actual: Value, expected: Input<'_>) {
            match (actual, expected) {
                (Value::List(range), List(items)) => {
                    let list = values.list(range).unwrap();
                    assert_eq!(list.len(), items.len());
                    for (&value, &item) in list.iter().zip(items) {
                        check(values, value, item);
                    }
                }
                (Value::String(id), Text(text)) => assert_eq!(values.string(id).unwrap(), text),
                (Value::Double(a), Double(b)) => assert_eq!(a, b),
                (Value::Int(a), Int(b)) => assert_eq!(a, b),
                (Value::Bool(a), Bool(b)) => assert_eq!(a, b),
                _ => panic!("unexpected {actual:?} for {expected:?}"),
            }
        }

        let index = self.slots.iter().position(|slot| slot == name).unwrap();
        self.page(|live| {
            let session = live.page.session();
            check(session.values(), session.state()[index], expected);
        });
    }
}

#[test]
fn view_swipe_commits_logical_direction_only_on_release() {
    for rtl in [false, true] {
        let stage = Stage::open("state hit = 0\nRect().frame(width: 100, height: 100).onSwipe { hit = direction }");
        let flags = (1 << 25) | if rtl { 2 } else { 0 };
        let surface = [Int(100), Int(100), Int(0), Int(1), Int(1), Int(flags), Null, Int(1)];
        stage.ask(&[Text("render"), List(&surface), List(&[])]);
        for (phase, dx) in [(1, 0), (4, -60), (8, 0)] {
            let event = [Int(3), Int(50), Int(50), Int(dx), Int(0), Int(phase), Int(0), Bool(true), Int(0), Bool(false)];
            let data = stage.ask(&[Text("pointer"), List(&event), Double(0.), Double(0.), Int(0), Double(phase as f64), Bool(false), Double(3.), Double(0.), Bool(false)]);
            let mut reply = Reply(&data);
            reply.emitted();
            reply.byte();
            assert_eq!(reply.byte() & HANDLED != 0, phase == 4);
            let direction = if rtl { -1 } else { 1 };
            stage.expect_gesture("hit", Int(if phase == 8 { direction } else { 0 }));
        }
    }
}

#[test]
fn pointer_elastic_top_edge() {
    for edge in ["top", "bottom", "none"] {
        let page = Stage::open(&format!(r#"
            ScrollView {{ Rect().frame(width: 200, height: 1000) }}.fillWidth().fillHeight().elastic("{edge}").id("feed")
        "#));
        gesture_frame(&page, 0., 4096 | 16777216);
        page.gesture(0.1, 0, 3., &[Int(3), Int(100), Int(100), Int(0), Int(40), Int(1), Int(0), Bool(true), Int(0), Bool(false)]);
        let motion = super::motion(page.id);
        assert_eq!(motion.state, crate::DONE);
        let bytes = crate::find::<Vec<u8>>(motion.id).unwrap();
        assert!(crate::free(motion.id));
        let mut scroll = Reply(&bytes[17..]);
        assert_eq!(scroll.count(), page.instance("feed") as usize);
        scroll.count();
        scroll.0.split_off(..8).unwrap();
        let [_, y, _, _, _, _] = scroll.numbers();
        let pulled = !scroll.0.is_empty() && matches!(scroll.count() as u32, n if n == u32::MAX - 8 || n == u32::MAX - 7);
        assert_eq!(pulled, edge == "top", "{edge}");
        assert!(y > -40.);
        if edge == "top" { assert!(y < 0.); } else { assert_eq!(y, 0.); }
    }
}

#[test]
fn pointer_resting_fingers_keep_one_live_scroll() {
    let page = Stage::open(r#"
        state live = []
        on liveScroll(phase) { if phase != "changed" { live = live + [phase] } }
        ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight().id("feed")
    "#);
    let wheel = |time, dy, phase| {
        page.gesture(time, 0, 3., &[Int(3), Int(100), Int(100), Int(0), Int(dy), Int(phase), Int(0), Bool(true), Int(0), Bool(false)]);
    };
    gesture_frame(&page, 0., 4096 | 16777216);
    wheel(0., 0, 1);
    page.expect_gesture("live", List(&[]));
    wheel(0.1, -20, 4);
    page.expect_gesture("live", List(&[Text("began")]));
    gesture_frame(&page, 1., 4096 | 16777216);
    page.expect_gesture("live", List(&[Text("began")]));
    wheel(2., -20, 4);
    page.expect_gesture("live", List(&[Text("began")]));
    wheel(4., 0, 8);
    gesture_frame(&page, 4.1, 4096 | 16777216);
    page.expect_gesture("live", List(&[Text("began"), Text("ended")]));
}

#[test]
fn pointer_drag_path_after_threshold() {
    let page = pad(".onDrag { log = log + [[dx, dy, x, y, vx, vy, began, ended]] }", false);
    page.gesture(1., 0, 3., &[Int(0), Int(130), Int(70), Int(1)]);
    page.gesture(1.25, 0, 3., &[Int(6), Int(132), Int(70), Int(3)]);
    page.expect_gesture("log", List(&[]));
    page.gesture(1.3125, 0, 3., &[Int(6), Int(150), Int(90), Int(3)]);
    page.gesture(1.375, 0, 3., &[Int(1), Int(170), Int(90), Null, Bool(false), Int(1)]);
    let expected = [
        List(&[Double(20.), Double(20.), Double(30.), Double(20.), Double(288.), Double(320.), Bool(true), Bool(false)]),
        List(&[Double(40.), Double(20.), Double(30.), Double(20.), Double(320.), Double(0.), Bool(false), Bool(true)]),
    ];
    page.expect_gesture("log", List(&expected));
    page.gesture(1.5, 0, 3., &[Int(6), Int(160), Int(95), Int(3)]);
    page.expect_gesture("log", List(&expected));
}

#[test]
fn pointer_click_without_drag() {
    let page = pad(".onDrag { log = log + [dx] }", false);
    for x in [130, 350] {
        page.gesture(1., 0, 3., &[Int(0), Int(x), Int(70), Int(1)]);
        page.gesture(2., 0, 3., &[Int(1), Int(x), Int(70), Null, Bool(false), Int(1)]);
        page.expect_gesture("log", List(&[]));
    }
}

#[test]
fn pointer_drag_modifiers() {
    let page = pad(".onDrag { log = modifiers }", false);
    let option = 1 << 19;
    let control = 1 << 18;
    page.gesture(1., 0, 3., &[Int(0), Int(130), Int(70), Int(1)]);
    page.gesture(2., control | SHIFT | COMMAND | option, 3., &[Int(6), Int(350), Int(250), Int(3)]);
    page.expect_gesture("log", List(&[Text("shift"), Text("cmd"), Text("option"), Text("ctrl")]));
    page.gesture(3., option, 3., &[Int(1), Int(350), Int(250), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[Text("option")]));
}

#[test]
fn pointer_drag_mirrors_horizontal_axis() {
    let page = pad(".onDrag { log = log + [[dx, dy, x, y, vx, began, ended, modifiers]] }", true);
    page.page(|live| {
        let layout = live.page.snapshot().unwrap().layout;
        let tree = &layout.layout.tree;
        let root = layout.element(0).unwrap();
        assert_eq!(tree.n(tree.id(tree.n(root).laid, 0)).frame.x, 220.);
    });
    page.gesture(1., SHIFT, 3., &[Int(0), Int(230), Int(70), Int(1)]);
    page.gesture(1.0625, SHIFT, 3., &[Int(6), Int(250), Int(80), Int(3)]);
    let first = List(&[Double(-20.), Double(10.), Double(70.), Double(20.), Double(-320.), Bool(true), Bool(false), List(&[Text("shift")])]);
    page.expect_gesture("log", List(&[first]));
    page.gesture(1.25, 0, 3., &[Int(1), Int(250), Int(80), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[first, List(&[Double(-20.), Double(10.), Double(70.), Double(20.), Double(0.), Bool(false), Bool(true), List(&[])])]));
}

#[test]
fn pointer_zero_threshold_needs_movement() {
    for (threshold, x, count) in [(0., 130., 0), (3., 130.5, 0), (0., 130.5, 1)] {
        let page = pad(".onDrag { log = log + [ended] }", false);
        page.gesture(1., 0, threshold, &[Int(0), Int(130), Int(70), Int(1)]);
        page.gesture(2., 0, threshold, &[Int(1), Double(x), Int(70), Null, Bool(false), Int(1)]);
        page.expect_gesture("log", List(&[Bool(true)][..count]));
    }
}

#[test]
fn pointer_velocity_uses_recent_samples() {
    use loom_runtime::model::Value;
    let page = pad(".onDrag { log = log + [[vx, vy]] }", false);
    let last = || page.page(|live| {
        let session = live.page.session();
        let values = session.values();
        let Value::List(log) = session.state()[page.slots.iter().position(|s| s == "log").unwrap()] else { panic!() };
        let Value::List(pair) = *values.list(log).unwrap().last().unwrap() else { panic!() };
        let [vx, vy] = values.list(pair).unwrap() else { panic!() };
        [values.double(*vx).unwrap(), values.double(*vy).unwrap()]
    });
    page.gesture(0., 0, 3., &[Int(0), Int(130), Int(70), Int(1)]);
    page.gesture(1., 0, 3., &[Int(6), Int(230), Int(70), Int(3)]);
    page.gesture(1.05, 0, 3., &[Int(6), Int(240), Int(75), Int(3)]);
    let [vx, vy] = last();
    super::stage::within(vx, 200., 0.001);
    super::stage::within(vy, 100., 0.001);
    page.gesture(1.2, 0, 3., &[Int(1), Int(240), Int(75), Null, Bool(false), Int(1)]);
    assert_eq!(last(), [0., 0.]);
}

#[test]
fn pointer_drag_and_press_follow_lazy_row() {
    let page = gesture_page(r#"
        state items = map(range(0, 300), i => ["id": i, "v": i])
        state log = []
        state released = -1
        ScrollView {
            LazyGrid(columns: 3, spacing: 2, cellHeight: 60) {
                for it in items key it.id {
                    Rect().fillWidth().frame(height: 60)
                        .onPress { if !pressed { released = it.v } }
                        .onDrag { log = log + [it.v] }
                }
            }
        }
    "#, false);
    page.gesture(1., 0, 3., &[Int(0), Int(20), Int(20), Int(1)]);
    page.gesture(2., 0, 3., &[Int(6), Int(40), Int(20), Int(3)]);
    let rows: Vec<_> = (0..300).map(|i| [("id", Int(i)), ("v", Int(i + 1000))]).collect();
    let items: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
    page.set("items", List(&items));
    gesture_frame(&page, 0., 0);
    page.gesture(3., 0, 3., &[Int(6), Int(60), Int(30), Int(3)]);
    page.gesture(4., 0, 3., &[Int(1), Int(60), Int(30), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[Int(0), Int(1000), Int(1000)]));
    page.expect_gesture("released", Int(1000));
}

#[test]
fn pointer_drag_ends_on_removed_key() {
    let page = gesture_page(r#"
        state items = [1, 2, 3]
        state log = []
        ScrollView {
            List(spacing: 0) { for it in items key it { Rect().fillWidth().frame(height: 40).onDrag { log = log + [it] } } }
        }
    "#, false);
    page.gesture(1., 0, 3., &[Int(0), Int(20), Int(60), Int(1)]);
    page.gesture(2., 0, 3., &[Int(6), Int(40), Int(60), Int(3)]);
    page.set("items", List(&[Int(1), Int(3)]));
    gesture_frame(&page, 0., 0);
    page.gesture(3., 0, 3., &[Int(1), Int(60), Int(60), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[Int(2), Int(2)]));
}

#[test]
fn pointer_pinch_follows_drag() {
    let page = pad(r#"
        .onDrag { }
        .onMagnify { scale = scale * (1.0 + magnification); log = log + [ended] }
        .onRotate { angle = angle + degrees }
    "#, false);
    page.gesture(0., 0, 3., &[Int(0), Int(130), Int(70), Int(1)]);
    page.gesture(1., 0, 3., &[Int(16), Int(350), Int(250), Bool(false), Int(1), Int(1)]);
    page.gesture(2., 0, 3., &[Int(16), Int(350), Int(250), Bool(false), Int(8), Int(0)]);
    page.gesture(3., 0, 3., &[Int(16), Int(350), Int(250), Bool(true), Int(1), Int(30)]);
    page.gesture(4., 0, 3., &[Int(16), Int(350), Int(250), Bool(true), Int(16), Int(-10)]);
    page.expect_gesture("scale", Double(2.));
    page.expect_gesture("angle", Double(20.));
    page.expect_gesture("log", List(&[Bool(false), Bool(true)]));
    page.gesture(5., 0, 3., &[Int(1), Int(130), Int(70), Null, Bool(false), Int(1)]);
    page.gesture(6., 0, 3., &[Int(16), Int(350), Int(250), Bool(false), Int(1), Int(1)]);
    page.expect_gesture("scale", Double(2.));
}

#[test]
fn pointer_cancel_pinch_and_rotation_once() {
    let page = pad(r#"
        .onMagnify { log = log + [[magnification, ended, x, y, cancelled]] }
        .onRotate { log = log + [[degrees, ended, x, y, cancelled]] }
    "#, false);
    page.gesture(0., 0, 3., &[Int(16), Int(130), Int(70), Bool(false), Int(1), Int(1)]);
    page.gesture(1., 0, 3., &[Int(16), Int(130), Int(70), Bool(true), Int(1), Int(30)]);
    for time in [2., 3.] {
        for rotate in [false, true] {
            page.gesture(time, 0, 3., &[Int(16), Int(130), Int(70), Bool(rotate), Int(16), Int(0)]);
        }
    }
    let cancelled = List(&[Double(0.), Bool(true), Double(30.), Double(20.), Bool(true)]);
    page.expect_gesture("log", List(&[
        List(&[Double(1.), Bool(false), Double(30.), Double(20.), Bool(false)]),
        List(&[Double(30.), Bool(false), Double(30.), Double(20.), Bool(false)]),
        cancelled,
        cancelled,
    ]));
}

#[test]
fn pointer_pinch_starting_outside_stays_outside() {
    let page = pad(".onDrag { }.onMagnify { scale = scale * (1.0 + magnification) }", false);
    page.gesture(0., 0, 3., &[Int(16), Int(350), Int(250), Bool(false), Int(1), Int(1)]);
    page.gesture(1., 0, 3., &[Int(16), Int(130), Int(70), Bool(false), Int(4), Int(1)]);
    page.gesture(2., 0, 3., &[Int(16), Int(130), Int(70), Bool(false), Int(8), Int(0)]);
    page.expect_gesture("scale", Double(1.));
    page.gesture(3., 0, 3., &[Int(16), Int(130), Int(70), Bool(false), Int(1), Int(1)]);
    page.expect_gesture("scale", Double(2.));
}

#[test]
fn pointer_surface_yields_to_controls() {
    let page = gesture_page(r#"
        state log = []
        state wheels = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 400, height: 300)
                .onDrag { log = log + ["drag"] }
                .onPress { log = log + [pressed] }
                .onScroll { wheels += 1 }
                .yieldsToControls(true)
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { }
            ScrollView { Rect().frame(width: 80, height: 400) }.frame(width: 80, height: 100).margin(leading: 250, top: 50)
        }
    "#, false);
    for x in [130, 280] {
        page.gesture(0., 0, 3., &[Int(0), Int(x), Int(70), Int(1)]);
        page.gesture(1., 0, 3., &[Int(6), Int(x + 10), Int(70), Int(3)]);
        page.gesture(2., 0, 3., &[Int(1), Int(x + 10), Int(70), Null, Bool(false), Int(1)]);
        page.expect_gesture("log", List(&[]));
        page.gesture(3., 0, 3., &[Int(3), Int(x), Int(70), Int(0), Int(-10), Int(0), Int(0), Bool(true), Int(0), Bool(false)]);
        page.expect_gesture("wheels", Int(1));
    }
    page.gesture(4., 0, 3., &[Int(0), Int(350), Int(250), Int(1)]);
    page.gesture(5., 0, 3., &[Int(1), Int(350), Int(250), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[Bool(true), Bool(false)]));
}

#[test]
fn pointer_detached_busy_disabled_and_cancelled() {
    let page = gesture_page(r#"
        state shown = true
        state locked = false
        state log = []
        ZStack(alignment: .topLeading) {
            if shown {
                Rect().frame(width: 100, height: 100).busy(locked).disabled(locked)
                    .onPress { log = log + ["p"] }
                    .onDrag { log = log + ["d"] }
                    .onMagnify { log = log + ["m"] }
                    .onScroll { log = log + ["s"] }
            }
            Rect().frame(width: 100, height: 100).margin(leading: 120).onMagnify { log = log + ["other"] }
        }
    "#, false);
    page.gesture(0., 0, 3., &[Int(0), Int(50), Int(50), Int(1)]);
    page.gesture(1., 0, 3., &[Int(6), Int(70), Int(50), Int(3)]);
    page.set("locked", Bool(true));
    gesture_frame(&page, 0., 0);
    page.gesture(2., 0, 3., &[Int(3), Int(50), Int(50), Int(0), Int(-10), Int(0), Int(0), Bool(true), Int(0), Bool(false)]);
    for phase in [1, 16, 4] {
        page.gesture(3., 0, 3., &[Int(16), Int(150), Int(50), Bool(false), Int(phase), Double(0.1)]);
    }
    page.set("shown", Bool(false));
    gesture_frame(&page, 0., 0);
    page.gesture(4., 0, 3., &[Int(6), Int(80), Int(50), Int(3)]);
    page.gesture(5., 0, 3., &[Int(1), Int(80), Int(50), Null, Bool(false), Int(1)]);
    page.expect_gesture("log", List(&[Text("p"), Text("d"), Text("other"), Text("other")]));
}

#[test]
fn a_page_told_not_to_bounce_stays_within_its_ends_under_the_trackpad() {
    for (bounces, holds) in [(true, false), (false, true)] {
        let mut stage = direct(r#"ScrollView { Rect().frame(height: 260).fillWidth() }.fillWidth().fillHeight().id("s")"#);
        stage.ask(&[Text("pointer"), List(&[Int(23), Bool(bounces)]), Double(0.), Double(0.), Int(0), Double(stage.time), Bool(false), Double(3.), Double(0.)]);
        for turn in 0..6 {
            stage.time += 0.016;
            let phase = Int(if turn == 0 { 1 } else { 4 });
            stage.told_by(3, MIDDLE, &[Double(0.), Double(-60.), phase, Int(0), Bool(true), Int(0), Bool(false), Double(0.), Double(-60.), Int(1), Double(stage.time)]);
        }
        let past = stage.page(|live| {
            let at = live.page.named_instance("s").unwrap() as usize;
            let layout = live.page.snapshot().unwrap().layout;
            let (tree, e) = (&layout.layout.tree, layout.element(at).unwrap());
            tree.offset(e).y - tree.max_offset(e)
        });
        assert_eq!(past == 0., holds, "{bounces} {past}");
    }
}
