use super::stage::{Reply, Stage};
use loom_runtime::{controls::keyboard::{OPTION, SHIFT}, session::{Input, Input::{Bool, Double, Int, List, Text}}};

pub(super) fn pointer(stage: &Stage, kind: i64, [x, y]: [f64; 2], rest: &[Input<'_>], modifiers: u32) -> Vec<u8> {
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
    let mut stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onTap { emit("tap") }.onLongPress { emit("hold") }"#);
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    stage.ask(&[Text("pointer"), List(&[Int(7)]), Double(0.), Double(0.), Int(0), Double(0.), Bool(false), Double(3.), Double(0.)]);
    assert_eq!(Reply(&pointer(&stage, 1, [50., 50.], &[Input::Null, Bool(false)], 0)).emitted(), Vec::<String>::new());
    stage.time = 1.;
    assert_eq!(Reply(&pointer(&stage, 12, [50., 50.], &[Bool(true)], 0)).emitted(), Vec::<String>::new());
}

type Send = fn(&Stage, i64, [f64; 2], &[Input<'_>]) -> Vec<String>;

#[test]
fn window_release_rejects_a_cover_or_control_even_for_a_double_click() {
    use loom_runtime::controls::keyboard::CONTROL;
    let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onTap { emit("tap") }.onDoubleTap { emit("double") }.windowPointerPress()"#);
    for (reached, modifiers, clicks, taps) in [(false, 0, 2, false), (true, CONTROL, 2, false), (true, 0, 1, true)] {
        pointer(&stage, 0, [50., 50.], &[Int(clicks)], 0);
        let reply = pointer(&stage, 1, [50., 50.], &[Bool(reached), Bool(false), Int(clicks)], modifiers);
        assert_eq!(Reply(&reply).emitted(), if taps { vec!["tap"] } else { Vec::new() });
    }
}

#[test]
fn a_host_hold_uses_the_last_drag_point_and_fires_only_once() {
    let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onTap {}.onLongPress { emit("held") }"#);
    for (x, fires) in [(52.5, false), (51., true)] {
        pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
        pointer(&stage, 6, [x, 50.], &[Double(3.)], 0);
        let reply = stage.ask(&[Text("pointer"), List(&[Int(12), Bool(true)]), Int(50), Int(50), Int(0), Double(stage.time), Bool(false), Double(3.), Double(0.)]);
        assert_eq!(Reply(&reply).emitted(), if fires { vec!["held"] } else { Vec::new() });
        stage.page(|live| assert!(live.hold_point.is_none()));
        pointer(&stage, 1, [x, 50.], &[Input::Null, Bool(false)], 0);
    }
}

#[test]
fn leaving_the_host_ends_both_the_hover_look_and_the_action() {
    let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onHover { emit("hover", hovering) }"#);
    let over = pointer(&stage, 2, [50., 50.], &[Input::Null, Bool(false)], 0);
    assert_eq!(Reply(&over).emitted(), ["hover true"]);
    let leave = || stage.ask(&[Text("pointer"), List(&[Int(2), Input::Null, Input::Null]), Int(0), Int(0), Int(0), Double(stage.time), Bool(false), Double(3.), Double(0.)]);
    assert_eq!(Reply(&leave()).emitted(), ["hover false"]);
    assert!(Reply(&leave()).emitted().is_empty());
}

#[test]
fn a_drag_belongs_only_to_the_pressed_entry_until_release() {
    let stage = Stage::ready_linked(r#"KeyEntry(text: "123", selection: [1, 2])
        .frame(width: 200, height: 200).onChange {
            if newValue.kind == "click" || newValue.kind == "drag" {
                emit("entry", newValue.kind, newValue.x, newValue.shift)
            }
        }"#, false);
    stage.page(|live| live.display_link = true);
    let press = pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    assert_eq!(Reply(&press).emitted(), ["entry click 50 false"]);
    let drag = || pointer(&stage, 6, [90., 50.], &[Double(3.)], SHIFT);
    assert_eq!(Reply(&drag()).emitted(), ["entry drag 90 true"]);
    pointer(&stage, 1, [90., 50.], &[Input::Null, Bool(false)], 0);
    assert!(Reply(&drag()).emitted().is_empty());
}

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
fn a_press_with_the_hosts_word_on_focus_is_answered_as_by_the_field_request() {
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
        assert!(new.1, "{:?}", new.0);
    }
}

pub(super) fn place(stage: &Stage, name: &str) -> loom_runtime::model::Frame {
    let element = stage.element(name);
    stage.page(|live| {
        let layout = live.page.snapshot().unwrap().layout;
        layout.shifted_frame(element)
    })
}

#[test]
fn a_held_move_tells_the_hovering_views_what_the_field_request_tells_them() {
    let source = r#"VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50).onHover { emit("one", hovering) }.onTap { emit("tap") }
            Rect().frame(width: 200, height: 50).onHover { emit("two", hovering) }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    let told = both(source, |stage, send| {
        [down(stage, send, [50., 25.]), held(stage, send, [50., 75.]), held(stage, send, [50., 25.]), held(stage, send, [50., 150.]), up(stage, send, [50., 150.])].concat()
    });
    assert_eq!(told, ["one true", "one false"]);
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

fn tail(answer: &[u8]) -> (Vec<String>, Option<String>, Option<String>) {
    let mut reply = Reply(answer);
    let events = reply.emitted();
    let (changed, flags) = (reply.byte(), reply.byte());
    reply.text();
    reply.number();
    reply.count();
    assert_eq!(flags & 64, 0);
    let link = (changed & 2 != 0).then(|| reply.text());
    let drag = (changed & 4 != 0).then(|| reply.text());
    assert!(changed & !7 == 0 && (reply.0.is_empty() || reply.0 == [0; 4]), "{:?}", reply.0);
    (events, link, drag)
}

fn click_link(stage: &Stage, clicks: i64) -> (Vec<String>, Option<String>) {
    pointer(stage, 0, [6., 8.], &[Int(clicks)], 0);
    let (events, link, drag) = tail(&pointer(stage, 1, [6., 8.], &[Input::Null, Bool(false)], 0));
    assert_eq!(drag, None);
    (events, link)
}

fn linked(source: &str, draws_frames: bool) -> Stage {
    at_top_left(source, false, draws_frames)
}

fn at_top_left(source: &str, hidden: bool, draws_frames: bool) -> Stage {
    let stage = Stage::ready_linked(&format!("VStack(alignment: .leading, spacing: 0) {{ {source}\n Spacer() }}.fillWidth().fillHeight()"), hidden);
    stage.page(|live| live.surface.renders_frames = draws_frames);
    stage
}

const PLAIN: &str = r#"Text(spans: [["text": "go there", "link": "https://example.org/a?b=1"]])"#;

#[test]
fn a_link_that_no_handler_takes_reaches_a_host_that_draws_its_frames_once() {
    let stage = linked(PLAIN, true);
    assert_eq!(click_link(&stage, 1), (Vec::new(), Some("https://example.org/a?b=1".to_owned())));
    assert_eq!(click_link(&stage, 2), (Vec::new(), None));
    assert_eq!(stage.page(|live| live.page.take_unhandled_link()), None);
}

#[test]
fn a_link_with_a_handler_and_a_hidden_link_leave_the_host_nothing_to_open() {
    let taken = linked(&format!(r#"{PLAIN}.onLink {{ emit("link", url) }}"#), true);
    assert_eq!(click_link(&taken, 1), (vec!["link https://example.org/a?b=1".to_owned()], None));
    let hidden = at_top_left(r#"Text(spans: [["text": "secret words", "link": "https://example.org/a?b=1", "spoiler": true]])"#, true, true);
    assert_eq!(click_link(&hidden, 1), (Vec::new(), None));
}

#[test]
fn a_page_that_the_host_draws_is_told_of_no_link_and_keeps_none_for_a_later_click() {
    let stage = linked(PLAIN, false);
    assert_eq!(click_link(&stage, 1), (Vec::new(), None));
    assert_eq!(stage.page(|live| live.page.take_unhandled_link()), None);
    let earlier = linked(PLAIN, true);
    earlier.touch(0, [6., 8.], &[Int(1)]);
    earlier.touch(1, [6., 8.], &[Input::Null, Bool(false)]);
    assert_eq!(click_link(&earlier, 2), (Vec::new(), None));
}

#[test]
fn a_press_on_a_search_field_and_on_its_clear_button_does_the_same_by_both_requests() {
    let source = r#"state find = "ann"
        SearchField("Find", text: $find).id("find").frame(width: 200, height: 30).onChange { emit("change", find) }.onFocus { emit("focus", focused) }.onTap { emit("submit") }"#;
    for (from_field, place_in) in [(false, 0.3), (true, 0.3), (false, 0.91), (true, 0.91)] {
        both(source, |stage, send| {
            let field = place(stage, "find");
            let middle = field.y + field.height / 2.;
            let mut told = Vec::new();
            if from_field {
                told.extend(click(stage, send, [field.x + field.width * 0.3, middle]));
            }
            told.extend(down(stage, send, [field.x + field.width * place_in, middle]));
            let pressed = focused(stage).is_some();
            told.extend(up(stage, send, [field.x + field.width * place_in, middle]));
            (told, pressed, focused(stage).is_some(), stage.value("find"))
        });
    }
}

#[test]
fn a_moved_selection_is_offered_for_a_drag_at_the_same_moment_by_both_requests() {
    super::interaction::tests::install_field_host();
    let source = r#"state hidden = false
        state word = "alpha beta"
        TextField("Word", text: $word).secure(hidden).frame(width: 200, height: 50).id("word")"#;
    for (private, pressed) in [(false, true), (false, false), (true, false)] {
        let offered = both(source, |stage, send| {
            if private {
                stage.set("hidden", Bool(true));
                stage.draw(0., &[]);
            }
            if pressed {
                super::interaction::tests::press_word(stage.id);
            } else {
                use loom_runtime::controls::typing::Typed;
                super::interaction::tests::type_field(stage.id, Typed::Focus(Some(0), None));
                super::interaction::tests::type_field(stage.id, Typed::Select([0, 5]));
            }
            [12., 13., 15., 60.].map(|x| {
                held(stage, send, [x, 25.]);
                super::queries::query(stage.id, &[Text("editing"), Text("drag")]).unwrap()[12]
            })
        });
        assert_eq!(offered, if pressed { [0, 1, 1, 1] } else { [0; 4] }, "{private} {pressed}");
    }
}

#[test]
fn the_pointer_request_hands_a_drawn_page_the_text_to_drag_once() {
    super::interaction::tests::install_field_host();
    let source = r#"state hidden = false
        state word = "alpha beta"
        TextField("Word", text: $word).secure(hidden).frame(width: 200, height: 50).id("word")"#;
    for (private, drawn) in [(false, true), (false, false), (true, true)] {
        let mut stage = Stage::ready_raw(source);
        if private {
            stage.set("hidden", Bool(true));
            stage.draw(0., &[]);
        }
        stage.page(|live| live.surface.renders_frames = drawn);
        if private {
            use loom_runtime::controls::typing::Typed;
            super::interaction::tests::type_field(stage.id, Typed::Focus(Some(0), None));
            super::interaction::tests::type_field(stage.id, Typed::Select([0, 5]));
        } else {
            super::interaction::tests::press_word(stage.id);
        }
        let offered = [12., 13., 15., 60.].map(|x| tail(&pointer(&stage, 6, [x, 25.], &[Double(3.)], 0)).2);
        let expected = if drawn && !private { [None, Some("alpha".to_owned()), None, None] } else { [None, None, None, None] };
        assert_eq!(offered, expected, "{private} {drawn}");
        super::interaction::tests::type_field(stage.id, loom_runtime::controls::typing::Typed::Select([0, 0]));
        let withdrawn = tail(&pointer(&stage, 6, [70., 25.], &[Double(3.)], 0)).2;
        assert_eq!(withdrawn, (drawn && !private).then(String::new), "{private} {drawn}");
    }
}

#[test]
fn a_release_with_the_copy_key_of_a_drawn_page_copies_the_dragged_text() {
    super::interaction::tests::install_field_host();
    let source = r#"state word = "alpha beta"
        TextField("Word", text: $word).frame(width: 200, height: 50).id("word")"#;
    let control = loom_runtime::controls::keyboard::CONTROL;
    for (held, grown) in [(2 | 16 | control, true), (control, false)] {
        let stage = Stage::ready_raw(source);
        stage.page(|live| live.surface.renders_frames = true);
        super::interaction::tests::press_word(stage.id);
        pointer(&stage, 6, [15., 25.], &[Double(3.)], held);
        pointer(&stage, 1, [190., 25.], &[Input::Null, Bool(false)], held);
        let typed = stage.page(|live| live.page.field_edit().unwrap().text().len());
        assert_eq!(typed > "alpha beta".len(), grown, "{held}");
    }
}

#[test]
fn a_drag_that_lost_its_release_ends_before_the_next_press_where_the_page_draws_its_frames() {
    for drawn in [true, false] {
        let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onDrag { emit("drag", dx, ended, began) }"#);
        stage.page(|live| live.surface.renders_frames = drawn);
        let events = |kind, x, rest: &[Input<'_>]| Reply(&pointer(&stage, kind, [x, 100.], rest, 0)).emitted();
        events(0, 100., &[Int(1)]);
        assert_eq!(events(6, 120., &[Double(3.)]), ["drag 20 false true"]);
        let ended: &[&str] = if drawn { &["drag 20 true false"] } else { &[] };
        assert_eq!(events(0, 100., &[Int(1)]), ended, "{drawn}");
        assert_eq!(events(6, 120., &[Double(3.)]), ["drag 20 false true"]);
        assert_eq!(events(1, 120., &[Input::Null, Bool(false)]), ["drag 20 true false"]);
        assert_eq!(events(0, 100., &[Int(1)]), Vec::<String>::new());
    }
}

#[test]
fn the_pointer_request_names_the_dragged_view_only_to_a_page_that_draws_its_frames() {
    for drawn in [true, false] {
        let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onDrag { }"#);
        stage.page(|live| live.surface.renders_frames = drawn);
        let dragged = |kind, rest: &[Input<'_>]| {
            let answer = pointer(&stage, kind, [100., 100.], rest, 0);
            let mut reply = Reply(&answer);
            reply.emitted();
            let (changed, _) = (reply.byte(), reply.byte());
            (reply.text(), reply.number(), reply.count());
            (changed & 8 != 0).then(|| u64::from_le_bytes(*reply.0.first_chunk().unwrap()))
        };
        let pressed = dragged(0, &[Int(1)]);
        assert_eq!(pressed.is_some(), drawn);
        assert_eq!(dragged(6, &[Double(3.)]), pressed);
        assert_eq!(dragged(1, &[Input::Null, Bool(false)]), None);
    }
}

#[test]
fn a_drag_inside_a_held_row_gives_up_the_row() {
    let stage = Stage::ready_raw(r#"state items = ["a"]
        VStack { for item in items key item { Rect().frame(width: 200, height: 200).onDrag { emit("drag") } }.onMove(hold: true) { emit("move") } }"#);
    stage.page(|live| live.surface.renders_frames = true);
    pointer(&stage, 0, [100., 100.], &[Int(1)], 0);
    assert!(stage.page(|live| live.page.is_reordering()));
    assert_eq!(Reply(&pointer(&stage, 6, [120., 100.], &[Double(3.)], 0)).emitted(), ["drag"]);
    assert!(!stage.page(|live| live.page.is_reordering()));
}

#[test]
fn a_cancelled_press_of_a_screen_that_went_away_reports_no_scrub_end_by_both_requests() {
    let source = r#"state level = 0.5
        Slider(value: $level, lineWidth: 5).linear(["live": false]).onScrub { if phase == "end" { emit("end") } }.frame(width: 200, height: 16)"#;
    for reports in [true, false] {
        let ended = both(source, |stage, send| {
            down(stage, send, [100., 100.]);
            let cancel = [Int(7), Bool(reports)];
            if std::ptr::fn_addr_eq(send, old_way as Send) {
                stage.events([0., 0.], &[&cancel]).1
            } else {
                Reply(&stage.ask(&[Text("pointer"), List(&cancel), Double(0.), Double(0.), Int(0), Double(0.), Bool(false), Double(3.), Double(0.)])).emitted()
            }
        });
        assert_eq!(ended, if reports { vec!["end".to_owned()] } else { Vec::new() }, "{reports}");
    }
}

#[test]
fn a_release_handed_back_by_a_menu_that_opened_late_leaves_the_drag_without_an_end() {
    let source = r#"Rect().frame(width: 200, height: 200).onPress { emit("press", pressed, x) }.onDrag { emit("drag", dx, ended) }"#;
    for handed in [true, false] {
        let stage = Stage::ready_raw(source);
        stage.page(|live| live.surface.renders_frames = true);
        let events = |kind, x, rest: &[Input<'_>]| Reply(&pointer(&stage, kind, [x, 100.], rest, 0)).emitted();
        events(0, 100., &[Int(1)]);
        events(6, 120., &[Double(3.)]);
        let release = [Input::Null, Bool(true), Bool(true)];
        let ended: &[&str] = if handed { &["press false 130"] } else { &["press false 130", "drag 30 true"] };
        assert_eq!(events(1, 130., &release[..if handed { 3 } else { 2 }]), ended, "{handed}");
        assert_eq!(events(0, 100., &[Int(1)]), ["press true 100"], "{handed}");
    }
}

fn calls(source: &str, gesture: impl Fn(&mut Stage) -> Vec<String>) -> Vec<String> {
    let mut stage = Stage::ready_raw(source);
    stage.page(|live| live.surface.renders_frames = true);
    gesture(&mut stage)
}

#[test]
fn a_held_press_of_a_button_runs_its_long_press_and_no_tap() {
    let heard = calls(r#"Button("Send") { emit("tap") }.onLongPress { emit("hold") }.frame(width: 200, height: 200)"#, |stage| {
        let mut heard = down(stage, new_way, [100., 100.]);
        stage.time = 1.;
        heard.extend(Reply(&pointer(stage, 12, [100., 100.], &[Bool(true)], 0)).emitted());
        heard.extend(up(stage, new_way, [100., 100.]));
        heard
    });
    assert_eq!(heard, ["hold"]);
}

fn restored_slider(slider: &str, modifier: &str) -> Vec<String> {
    let source = format!(r#"state off = false
        VStack {{ {slider}.frame(width: 200, height: 40).onChange {{ emit("change") }} }}{modifier}"#);
    calls(&source, |stage| {
        down(stage, new_way, [40., 100.]);
        stage.draw(0.1, &[("off", Bool(true))]);
        stage.draw(0.2, &[("off", Bool(false))]);
        let mut events = held(stage, new_way, [160., 100.]);
        events.extend(up(stage, new_way, [160., 100.]));
        assert!(!click(stage, new_way, [60., 100.]).is_empty());
        events
    })
}

#[test]
fn a_restored_slider_waits_for_a_new_drag() {
    for slider in ["Slider(0)", r#"Slider(0, lineWidth: 4).linear(["live": false])"#] {
        assert!(restored_slider(slider, ".hidden(off)").is_empty(), "{slider}");
        assert_eq!(restored_slider(slider, ".opacity(off ? 0 : 1)"), ["change"]);
    }
}

#[test]
fn a_restored_knob_waits_for_a_new_drag() {
    for slider in ["Slider(0, knob: 16).disabled(off)", "Slider(0, knob: 16).busy(off)"] {
        assert!(restored_slider(slider, "").is_empty(), "{slider}");
    }
    assert_eq!(restored_slider("Slider(0)", ".busy(off)"), ["change"]);
}

#[test]
fn a_restored_segment_waits_for_a_new_press() {
    for modifier in [".hidden(off)", ".disabled(off)", ".busy(off)"] {
        let source = format!(r#"state off = false
            Segments(titles: ["One", "Two"], selected: 0).frame(width: 200, height: 40).onChange {{ emit("pick") }}{modifier}"#);
        let heard = calls(&source, |stage| {
            down(stage, new_way, [150., 100.]);
            stage.draw(0.1, &[("off", Bool(true))]);
            stage.draw(0.2, &[("off", Bool(false))]);
            let events = up(stage, new_way, [150., 100.]);
            assert_eq!(click(stage, new_way, [150., 100.]), ["pick"]);
            events
        });
        assert!(heard.is_empty(), "{modifier}: {heard:?}");
    }
}

#[test]
fn a_double_click_runs_the_double_tap_before_the_second_tap() {
    let heard = calls(r#"Rect().frame(width: 200, height: 200).onTap { emit("tap") }.onDoubleTap { emit("double") }"#, |stage| {
        [1, 2].iter().flat_map(|&clicks| {
            let mut heard = Reply(&pointer(stage, 0, [60., 60.], &[Int(clicks)], 0)).emitted();
            heard.extend(Reply(&pointer(stage, 1, [60., 60.], &[Input::Null, Bool(false), Int(clicks)], 0)).emitted());
            heard
        }).collect()
    });
    assert_eq!(heard, ["tap", "double", "tap"]);
}

#[test]
fn a_click_on_a_switch_reports_one_change() {
    let heard = calls(r#"state on = false
        Toggle($on).onChange { emit("change") }.frame(width: 200, height: 200)"#, |stage| click(stage, new_way, [100., 100.]));
    assert_eq!(heard, ["change"]);
}

#[test]
fn a_click_on_a_scene_runs_its_tap_once() {
    let heard = calls(r#"on tap3d(id, x, y, z) { emit("tap3d") }
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box).size(2) }.frame(width: 200, height: 200)"#, |stage| {
        let mut scenes = loom_render::scene_pictures::ScenePictures::default();
        crate::with_page_snapshot(stage.id, |snapshot| scenes.prepare_frame(&snapshot, 1., true).unwrap()).unwrap();
        click(stage, new_way, [100., 100.])
    });
    assert_eq!(heard, ["tap3d"]);
}

#[test]
fn a_link_of_a_text_that_has_its_own_tap_goes_to_the_host_and_runs_no_tap() {
    let stage = linked(&format!(r#"{PLAIN}.onTap {{ emit("tap") }}"#), true);
    assert_eq!(click_link(&stage, 1), (Vec::new(), Some("https://example.org/a?b=1".to_owned())));
}

#[test]
fn a_drag_of_a_view_that_can_be_tapped_reports_every_move_and_the_release_and_no_tap() {
    let heard = calls(r#"Rect().frame(width: 200, height: 200).onTap { emit("tap") }.onDrag { emit("drag") }"#, |stage| {
        let mut heard = down(stage, new_way, [20., 60.]);
        heard.extend(held(stage, new_way, [60., 60.]));
        heard.extend(held(stage, new_way, [100., 60.]));
        heard.extend(up(stage, new_way, [100., 60.]));
        heard
    });
    assert_eq!(heard, ["drag", "drag", "drag"]);
}

#[test]
fn turned_raised_clipped_scrolled_and_unplaced_views_take_the_same_press_by_both_requests() {
    let sources = [
        r#"Rect().frame(width: 120, height: 20).onTap { emit("turned") }.rotation(45).frame(width: 200, height: 200).onTap { emit("under") }"#,
        r#"ZStack { Rect().frame(width: 100, height: 100).onTap { emit("raised") }.zIndex(1)
            Rect().frame(width: 200, height: 200).onTap { emit("over") } }"#,
        r#"ZStack { Rect().frame(width: 200, height: 200).onTap { emit("under") }
            Rect().frame(width: 200, height: 200).onTap { emit("inside") }.frame(width: 60, height: 60).clip() }"#,
        r#"ScrollView { VStack(spacing: 0) { for n in [0, 1, 2, 3, 4, 5, 6, 7] key n { Rect().frame(width: 200, height: 60).onTap { emit("row", n) } } } }.frame(width: 200, height: 200).id("list")"#,
    ];
    for source in sources {
        both(source, |stage, send| {
            if source.starts_with("ScrollView") {
                stage.wheel([100., 100.], 0., -130.);
                stage.draw(0., &[]);
            }
            [[100., 100.], [145., 145.], [60., 60.], [100., 25.], [180., 100.]].map(|at| click(stage, send, at))
        });
    }
    let unplaced = r#"state shown = false
        VStack(spacing: 0) {
            if shown { Rect().frame(width: 200, height: 100).onTap { emit("new") }.onAppear { emit("appear") } }
            Rect().frame(width: 200, height: 100).onTap { emit("old") }
        }.frame(width: 200, height: 200, alignment: .top)"#;
    both(unplaced, |stage, send| {
        stage.set("shown", Bool(true));
        [click(stage, send, [100., 50.]), click(stage, send, [100., 150.])]
    });
}

fn cancels() -> Vec<u8> {
    let mut route = crate::page::frame::Writer(Vec::new());
    route.byte(6).unwrap();
    route.string("escape").unwrap();
    route.byte(7).unwrap();
    route.byte(0).unwrap();
    route.0
}

#[test]
fn escape_cancels_a_held_press_on_the_mac() {
    let stage = Stage::ready_raw(r#"Button("Send") { emit("tap") }.frame(width: 200, height: 200)"#);
    let route = || crate::page::queries::query(stage.id, &[Text("focusRoute"), Int(53), Input::Null, Int(0), Bool(false), Bool(true), Bool(true), Bool(true), Bool(false), Input::Null]).unwrap();
    let idle = route();
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    assert_eq!(route(), cancels());
    let (flags, _) = stage.events([0., 0.], &[&[Int(4), Text("escape"), Bool(false), Bool(false)]]);
    assert_ne!(flags & 1, 0);
    let up = || pointer(&stage, 1, [50., 50.], &[Input::Null, Bool(false)], 0);
    assert_eq!(Reply(&up()).emitted(), Vec::<String>::new());
    assert_eq!(route(), idle);
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    assert_eq!(Reply(&up()).emitted(), ["tap"]);
}

#[test]
fn escape_cancels_a_row_reorder_on_the_mac() {
    let stage = Stage::ready_raw(r#"state items = ["a", "b", "c"]
        VStack(spacing: 0) { for item in items key item { Rect().frame(width: 200, height: 60) }.onMove { emit("move", from, to) } }"#);
    stage.page(|live| live.surface.renders_frames = true);
    let drag = || {
        pointer(&stage, 0, [100., 30.], &[Int(1)], 0);
        pointer(&stage, 6, [100., 150.], &[Double(3.)], 0);
    };
    let up = || Reply(&pointer(&stage, 1, [100., 150.], &[Input::Null, Bool(false)], 0)).emitted();
    drag();
    let route = crate::page::queries::query(stage.id, &[Text("focusRoute"), Int(53), Input::Null, Int(0), Bool(false), Bool(true), Bool(true), Bool(true), Bool(false), Input::Null]).unwrap();
    assert_eq!(route, cancels());
    let (flags, _) = stage.events([0., 0.], &[&[Int(4), Text("escape"), Bool(false), Bool(false)]]);
    assert_ne!(flags & 1, 0);
    assert!(!stage.page(|live| live.page.is_reordering()));
    assert_eq!(up(), Vec::<String>::new());
    drag();
    assert_eq!(up(), ["move 0 2"]);
}

#[test]
fn escape_cancels_a_running_drag_on_the_mac() {
    let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onDrag { emit("drag") }"#);
    let drag = |x| Reply(&pointer(&stage, 6, [x, 50.], &[Double(3.)], 0)).emitted();
    let up = || Reply(&pointer(&stage, 1, [150., 50.], &[Input::Null, Bool(false)], 0)).emitted();
    pointer(&stage, 0, [50., 50.], &[Int(1)], 0);
    assert_eq!(drag(80.), ["drag"]);
    let route = crate::page::queries::query(stage.id, &[Text("focusRoute"), Int(53), Input::Null, Int(0), Bool(false), Bool(true), Bool(true), Bool(true), Bool(false), Input::Null]).unwrap();
    assert_eq!(route, cancels());
    stage.events([0., 0.], &[&[Int(4), Text("escape"), Bool(false), Bool(false)]]);
    assert_eq!(drag(150.), Vec::<String>::new());
    assert_eq!(up(), Vec::<String>::new());
}

fn switch_page(body: &str) -> (Stage, [f64; 2]) {
    let body = if body.starts_with("Button") { body.to_owned() } else { format!("VStack {{ {body} }}") };
    let mut stage = Stage::open(&format!(r#"state on = false
        state taps = 0
        state locked = false
        state asked = []
        {body}"#));
    stage.size = [200., 100.];
    stage.on_mac = true;
    stage.draw(1., &[]);
    let at = stage.instance("switch");
    let frame = stage.page(|live| live.page.scroll_frame(at, None).unwrap().unwrap());
    let center = [frame.x + frame.width * 0.5, frame.y + frame.height * 0.5];
    (stage, center)
}

fn switch_on(stage: &Stage) -> bool {
    let id = loom_runtime::identity::InstanceId(stage.identity("switch"));
    stage.page(|live| live.page.snapshot().unwrap().display.drawing().unwrap().switch_pose(id).unwrap().0)
}

#[test]
fn switch_press_respects_the_row_and_its_binding() {
    for body in [
        r#"Toggle(value: on).id("switch").onTap { on = !on }"#,
        r#"Toggle(isOn: $on).id("switch")"#,
        r#"HStack { Toggle(value: on).id("switch") }.frame(width: 180, height: 44).onTap { on = !on }"#,
    ] {
        let (stage, at) = switch_page(body);
        stage.click(at);
        assert_eq!(stage.value("on"), "true", "{body}");
        assert!(switch_on(&stage), "{body}");
    }
}

#[test]
fn switch_press_waits_for_the_host_only_if_controlled() {
    for controlled in [false, true] {
        let (mut stage, at) = switch_page(&format!(r#"Toggle(value: on).id("switch").controlled({controlled}).onTap {{ taps += 1 }}"#));
        stage.click(at);
        assert_eq!(stage.value("taps"), "1");
        assert_eq!(switch_on(&stage), !controlled);
        stage.draw(1.1, &[("on", Bool(true))]);
        assert!(switch_on(&stage));
        for allow in [false, true] {
            let (stage, [x, y]) = switch_page(&format!(r#"HStack {{
                Text("Row"); Spacer(); Toggle(value: on).controlled({controlled}).id("switch")
            }}.frame(width: 180, height: 44).onTap {{ taps += 1; if {allow} {{ on = !on }} }}"#));
            stage.press([x, y]);
            stage.touch(6, [x + 12., y], &[Double(3.)]);
            assert!(switch_on(&stage));
            stage.release([x + 12., y]);
            assert_eq!(stage.value("taps"), "1");
            assert_eq!(stage.value("on"), allow.to_string());
            assert_eq!(switch_on(&stage), allow || !controlled);
        }
    }
}

#[test]
fn switch_press_disabled_rows_explain_and_restore_their_value() {
    for (body, drag, lock) in [
        (r#"Toggle(isOn: $on).disabled(true).onTap { taps += 1 }.id("switch")"#, false, false),
        (r#"HStack { Toggle(value: false).id("switch") }.disabled(true).onTap { taps += 1 }"#, true, false),
        (r#"Button { Toggle(value: false).controlled(true).id("switch") }.disabled(locked).onTap { taps += 1 }"#, true, true),
    ] {
        let (mut stage, [x, y]) = switch_page(body);
        stage.press([x, y]);
        if lock { stage.draw(1.01, &[("locked", Bool(true))]); }
        let end = [if drag { x + 12. } else { x }, y];
        if drag {
            stage.touch(6, end, &[Double(3.)]);
        }
        let preview = switch_on(&stage);
        stage.release(end);
        assert_eq!(stage.value("taps"), if lock { "0" } else { "1" }, "{body}");
        assert_eq!(stage.value("on"), "false");
        assert!(!switch_on(&stage), "{body}");
        assert_eq!(preview, drag, "{body}");
    }
}

#[test]
fn switch_press_stays_cancelled_if_the_button_is_enabled_again() {
    let (mut stage, [x, y]) = switch_page(r#"Button {
        Toggle(value: false).controlled(true).id("switch")
    }.disabled(locked).onTap { taps += 1 }"#);
    stage.press([x, y]);
    stage.draw(1.01, &[("locked", Bool(true))]);
    stage.touch(6, [x + 12., y], &[Double(3.)]);
    assert!(switch_on(&stage));
    stage.draw(1.02, &[("locked", Bool(false))]);
    stage.release([x + 12., y]);
    assert!(!switch_on(&stage));
    assert_eq!(stage.value("taps"), "0");
    stage.click([x, y]);
    assert_eq!(stage.value("taps"), "1");
}

#[test]
fn switch_press_uses_the_last_requested_side() {
    for drag in [false, true] {
        let (stage, [x, y]) = switch_page(r#"Toggle(value: on).onChange { asked = asked + [newValue] }.id("switch")"#);
        stage.click([x, y]);
        assert!(switch_on(&stage));
        if drag {
            stage.press([x + 10., y]);
            stage.touch(6, [x - 10., y], &[Double(3.)]);
            stage.release([x - 10., y]);
        } else {
            stage.click([x, y]);
        }
        assert!(!switch_on(&stage));
        stage.page(|live| {
            let session = live.page.session();
            let values = session.values();
            let loom_runtime::model::Value::List(log) = session.state()[3] else { panic!() };
            let asked = values.list(log).unwrap();
            assert_eq!(asked, [loom_runtime::model::Value::Bool(true), loom_runtime::model::Value::Bool(false)]);
        });
    }
    for answered in [false, true] {
        let (mut stage, [x, y]) = switch_page(r#"Toggle(value: on).onTap { taps += 1 }.id("switch")"#);
        if !answered { stage.click([x, y]); }
        let end = [x + if answered { 10. } else { 14. }, y];
        stage.press([x + if answered { -10. } else { 10. }, y]);
        stage.touch(6, end, &[Double(3.)]);
        if answered { stage.draw(1.1, &[("on", Bool(true))]); }
        stage.release(end);
        assert!(switch_on(&stage));
        assert_eq!(stage.value("taps"), if answered { "0" } else { "1" });
    }
}
