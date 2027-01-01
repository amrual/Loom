use super::stage::{Reply, Stage};
use loom_runtime::{controls::keyboard::{OPTION, SHIFT}, session::{Input, Input::{Bool, Double, Int, List, Text}}};

fn pointer(stage: &Stage, kind: i64, [x, y]: [f64; 2], rest: &[Input<'_>], modifiers: u32) -> Vec<u8> {
    let event = [&[Int(kind), Double(x), Double(y)], rest].concat();
    stage.ask(&[Text("pointer"), List(&event), Double(x), Double(y), Int(i64::from(modifiers)), Double(stage.time), Bool(false), Double(3.), Double(0.)])
}

#[test]
fn a_press_on_a_ripple_of_a_page_that_draws_its_frames_is_answered() {
    let stage = Stage::ready_raw(r##"Rect().frame(width: 200, height: 200).ripple("#000000").onTap { emit("tap") }"##);
    assert_eq!(Reply(&pointer(&stage, 0, [50., 50.], &[Int(1)], 0)).emitted(), Vec::<String>::new());
    assert_eq!(Reply(&pointer(&stage, 1, [50., 50.], &[Input::Null, Bool(false)], 0)).emitted(), ["tap"]);
}

fn offset_after_a_press_on_the_bar(draws_frames: bool, modifiers: u32) -> f64 {
    let stage = Stage::ready_raw(r#"ScrollView { Rect().frame(width: 200, height: 1000) }.frame(width: 200, height: 200)"#);
    stage.page(|live| live.surface.renders_frames = draws_frames);
    pointer(&stage, 0, [195., 100.], &[Int(1)], modifiers);
    pointer(&stage, 1, [195., 100.], &[Input::Null, Bool(false)], modifiers);
    stage.page(|live| {
        let list = live.page.snapshot().unwrap().session.instances()[0].identity;
        live.page.scroll_offsets(list).unwrap().0.y
    })
}

#[test]
fn shift_jumps_to_the_pointer_only_where_the_page_draws_its_frames() {
    assert_eq!(offset_after_a_press_on_the_bar(true, SHIFT), 400.);
    assert_eq!(offset_after_a_press_on_the_bar(false, SHIFT), offset_after_a_press_on_the_bar(false, 0));
    assert_eq!(offset_after_a_press_on_the_bar(false, OPTION), 400.);
}

#[test]
fn a_cancelled_press_holds_nothing_afterwards() {
    let mut stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onLongPress { emit("hold") }"#);
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    stage.ask(&[Text("pointer"), List(&[Int(7)]), Double(0.), Double(0.), Int(0), Double(0.), Bool(false), Double(3.), Double(0.)]);
    stage.time = 1.;
    assert_eq!(Reply(&pointer(&stage, 12, [50., 50.], &[Bool(true)], 0)).emitted(), Vec::<String>::new());
}

type Send = fn(&Stage, i64, [f64; 2], &[Input<'_>]) -> Vec<String>;

fn old_way(stage: &Stage, kind: i64, at: [f64; 2], rest: &[Input<'_>]) -> Vec<String> {
    stage.touch(kind, at, rest)
}

fn new_way(stage: &Stage, kind: i64, at: [f64; 2], rest: &[Input<'_>]) -> Vec<String> {
    Reply(&pointer(stage, kind, at, rest, 0)).emitted()
}

fn both<T: std::fmt::Debug + PartialEq>(source: &str, gesture: impl Fn(&mut Stage, Send) -> T) -> T {
    let [old, new] = [old_way as Send, new_way as Send].map(|send| gesture(&mut Stage::ready_raw(source), send));
    assert_eq!(new, old, "{source}");
    new
}

fn down(stage: &Stage, send: Send, at: [f64; 2]) -> Vec<String> {
    send(stage, 0, at, &[Int(1)])
}

fn held(stage: &Stage, send: Send, at: [f64; 2]) -> Vec<String> {
    send(stage, 6, at, &[Double(3.)])
}

fn up(stage: &Stage, send: Send, at: [f64; 2]) -> Vec<String> {
    send(stage, 1, at, &[Input::Null, Bool(false)])
}

fn click(stage: &Stage, send: Send, at: [f64; 2]) -> Vec<String> {
    [down(stage, send, at), up(stage, send, at)].concat()
}

fn focused(stage: &Stage) -> Option<u64> {
    stage.page(|live| live.page.focused_identity().map(|identity| identity.0))
}

#[test]
fn a_press_the_host_says_keeps_the_focus_does_so_by_both_requests() {
    let source = r#"state text = ""
        VStack(spacing: 0) {
            TextField("A", text: $text).frame(width: 200, height: 40).id("a").onFocus { emit("focus", focused) }
            Rect().frame(width: 200, height: 40).onTap { emit("tap") }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    for keeps in [false, true] {
        let [old, new] = [false, true].map(|new| {
            let stage = Stage::ready_raw(source);
            super::interaction::tests::type_field(stage.id, loom_runtime::controls::typing::Typed::Focus(Some(0), None));
            assert_eq!(focused(&stage), Some(stage.identity("a")));
            let send = if new { new_way as Send } else { old_way };
            let missed = [Bool(keeps), Input::List(&[])];
            let rest: &[Input<'_>] = if new { &[Int(1), Bool(false), Bool(false), Bool(keeps)] } else { &[Int(1), Input::List(&missed)] };
            let told = [send(&stage, 0, [50., 150.], rest), up(&stage, send, [50., 150.])].concat();
            (told, focused(&stage).is_some())
        });
        assert_eq!(new, old, "{keeps}");
        assert_eq!(new.1, keeps, "{:?}", new.0);
    }
}

fn place(stage: &Stage, name: &str) -> loom_runtime::model::Frame {
    let element = stage.element(name);
    stage.page(|live| {
        let layout = live.page.snapshot().unwrap().layout;
        layout.shifted_frame(element)
    })
}

#[test]
fn a_held_move_tells_the_hovering_views_by_both_requests() {
    let source = r#"VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50).onHover { emit("one", hovering) }.onTap { emit("tap") }
            Rect().frame(width: 200, height: 50).onHover { emit("two", hovering) }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    let told = both(source, |stage, send| {
        [down(stage, send, [50., 25.]), held(stage, send, [50., 75.]), held(stage, send, [50., 25.]), held(stage, send, [50., 150.]), up(stage, send, [50., 150.])].concat()
    });
    assert!(told.iter().any(|event| event.starts_with("two")), "{told:?}");
}

#[test]
fn a_dragged_row_and_a_swiped_row_hear_the_same_by_both_requests() {
    let reorder = r#"VStack(spacing: 0) {
            for n in [0, 1, 2] key n {
                Rect().frame(width: 200, height: 40).onHover { emit("over", n, hovering) }
            }.onMove { emit("move", from, to) }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    let swipe = r#"VStack(spacing: 0) {
            Rect().fill(.card).frame(width: 200, height: 60).reveal(trailing: [["id": "pin", "title": "Pin"]]) { emit("reveal", action) }.onHover { emit("row", hovering) }
            Rect().frame(width: 200, height: 60).onHover { emit("next", hovering) }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    for (source, path) in [(reorder, [[50., 20.], [50., 70.], [50., 100.]]), (swipe, [[150., 30.], [60., 30.], [60., 90.]])] {
        both(source, |stage, send| {
            let mut told = down(stage, send, path[0]);
            told.extend(held(stage, send, path[1]));
            told.extend(held(stage, send, path[2]));
            told.extend(up(stage, send, path[2]));
            told
        });
    }
}

#[test]
fn a_held_move_of_a_page_the_host_draws_tells_no_view_it_is_hovered() {
    let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onHover { emit("over", hovering) }"#);
    stage.page(|live| live.surface.renders_frames = false);
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    assert_eq!(Reply(&pointer(&stage, 6, [60., 60.], &[Double(3.)], 0)).emitted(), Vec::<String>::new());
}
