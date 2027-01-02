#[path = "navigation_events.rs"]
mod navigation_events;

use super::super::{
    queries::query,
    stage::{Reply, Stage, packet},
};
use super::*;
use Input::{Bool, Double, Int, List, Text};
use loom_runtime::model::Frame;

fn ask(stage: &Stage, args: &[Input<'_>]) -> Vec<u8> {
    stage.ask(&[&[Text("navigation")][..], args].concat())
}

fn advance(stage: &Stage, data: &[u8]) -> u32 {
    let answer = crate::loom_page_advance(stage.id, data.as_ptr(), data.len());
    if answer.id != 0 {
        crate::free(answer.id);
    }
    answer.state
}

fn navigation_stage(width: f64, rtl: bool) -> Stage {
    let mut stage = Stage::open(include_str!("../../../../compiler/plans/NavigationLayout.loom"));
    stage.size = [width, 600.];
    stage.right_to_left = rtl;
    stage.draw(0., &[]);
    stage
}

fn open(width: f64, rtl: bool, reduced: bool) -> Stage {
    let mut stage = navigation_stage(width, rtl);
    ask(&stage, &[Text("open"), Int(1), Int('A' as i64), Int(1), Double(0.4), Bool(reduced)]);
    stage.draw(0., &[]);
    stage
}

fn scroll(stage: &Stage, phase: Phase, dx: f64, source: &[&str]) -> Vec<u8> {
    let y = if source.contains(&"diagonal") { 1. } else { 0. };
    ask(
        stage,
        &[
            Text("scroll"),
            Int(phase.0 as i64),
            Double(dx),
            Double(y),
            Double(stage.time),
            Bool(source.contains(&"horizontal")),
        ],
    )
}

fn play(stage: &mut Stage, input: &str) -> Vec<u8> {
    let number = |s: &str| s.parse::<f64>().unwrap();
    let wait = |stage: &mut Stage, millis| {
        stage.draw(stage.time + number(millis) / 1000., &[]);
    };
    let event: Vec<_> = input.split_whitespace().collect();
    let answer = match event.as_slice() {
        ["window", width, direction, options @ ..] => {
            *stage = open(number(width), *direction == "rtl", options.contains(&"reduced"));
            return vec![];
        }
        ["wait", millis] => {
            wait(stage, millis);
            return vec![];
        }
        ["push", name, options @ ..] => ask(
            stage,
            &[
                Text("push"),
                Int(name.parse::<char>().unwrap() as i64),
                Int(1),
                Bool(options.contains(&"full")),
                Bool(options.contains(&"disabled")),
                Bool(options.contains(&"distance")),
            ],
        ),
        ["header", height] => ask(stage, &[Text("header"), Int(7), Double(number(height))]),
        ["sheet", state] => ask(stage, &[Text("covered"), Bool(*state == "on")]),
        [action @ ("removeFromStack" | "removeUntil"), id] => ask(stage, &[Text(action), Int(id.parse().unwrap())]),
        [action @ ("root" | "back" | "abort" | "removeAll")] => ask(stage, &[Text(action)]),
        ["escape" | "left" | "command" | "pointer"] => ask(stage, &[Text("key")]),
        ["begin", dx, source @ ..] => scroll(stage, Phase::BEGAN, number(dx), source),
        ["move", dx, millis] => {
            wait(stage, millis);
            scroll(stage, Phase::CHANGED, number(dx), &[])
        }
        [end @ ("end" | "cancel"), millis] => {
            wait(stage, millis);
            scroll(stage, if *end == "end" { Phase::ENDED } else { Phase::CANCELLED }, 0., &[])
        }
        _ => panic!("unknown event {input}"),
    };
    stage.draw(stage.time, &[]);
    answer
}

fn slots(stage: &Stage) -> Vec<(u64, Frame, f64, f64, Vec<u8>)> {
    let packet = query(stage.id, &[Text("mediaSlots")]).unwrap();
    let mut r = Reply(&packet);
    let mut slots = Vec::new();
    for _ in 0..r.count() {
        assert_eq!(r.byte(), loom_runtime::layout::tree::Kind::Media as u8);
        let id = u64::from_le_bytes(*r.0.split_off(..8).unwrap().first_chunk().unwrap());
        r.0 = &r.0[12..];
        let [x, y, width, height, parent] = r.numbers();
        let flags = r.byte();
        assert_eq!((flags & !4, r.count(), r.count()), (0, 0, 0));
        let y = if flags & 4 != 0 {
            let [dx, dy, sx, sy] = r.numbers();
            super::super::stage::near(dx, 0.);
            assert_eq!((sx, sy), (1., 1.));
            y + dy
        } else {
            y
        };
        let [_, alpha] = r.numbers();
        for _ in 0..r.count() {
            assert_eq!(r.byte(), 0);
        }
        let properties = r.count();
        let child = r.0.split_off(..properties).unwrap().to_vec();
        slots.push((id, Frame { x, y, width, height }, parent, alpha, child));
    }
    assert!(r.0.is_empty());
    slots
}

fn view(stage: &Stage, name: &str) -> (Frame, f64) {
    let key = stage.identity(name);
    let (_, frame, parent, alpha, _) = slots(stage).into_iter().find(|&(id, ..)| id == key).unwrap();
    (frame, parent * alpha)
}

fn number(v: f64) -> String {
    if v == 0. {
        "0".into()
    } else if v.fract() == 0. {
        v.to_string()
    } else {
        format!("{v:.6}")
    }
}

fn snapshot(stage: &Stage, answer: &[u8]) -> String {
    let taken = match answer.first() {
        Some(1) => "yes",
        Some(0) => "no",
        _ => "-",
    };
    let phases = answer
        .iter()
        .skip(1)
        .map(|&v| format!("{:?}", nav::read_phase(v)).to_lowercase())
        .collect::<Vec<_>>()
        .join(",");
    let phases = if phases.is_empty() { "-" } else { &phases };
    let name = |id| char::from_u32(id as u32).unwrap();
    let (mut line, layers) = stage.page(|live| {
        let stack = &live.screen_stack.as_ref().unwrap().stack;
        let order: String = stack.order.screens().iter().copied().map(name).collect();
        let displayed = name(stack.order.displayed());
        let lock = if stack.order.locked() { "locked" } else { "free" };
        let tracking = if stack.gesture.is_some() { "+swipe" } else { "" };
        let running = if stack.moving() { "moving" } else { "still" };
        (format!("{taken} {order} {displayed} {lock}{tracking} {phases} {running}"), stack.layers().to_vec())
    });
    let media = slots(stage);
    let mut rendered = media.iter();
    let mut read = |slot: &str| {
        let &(id, frame, parent, opacity, ref child) = rendered.next().unwrap();
        assert_eq!(id, stage.identity(slot), "paint order at {slot}");
        let names = child.windows(slot.len()).filter(|part| *part == slot.as_bytes()).count();
        assert_eq!(names, 2, "the slot and its child page at {slot}");
        (frame, parent, opacity)
    };
    for layer in layers {
        let id = layer.screen;
        let name = name(id);
        let back = if name == 'A' { "" } else { "+" };
        let (_, backdrop, level) = read(&format!("backdrop:{id}:1"));
        let (body, body_parent, alpha) = read(&format!("page:{id}:1"));
        let (bar, bar_parent, bar_alpha) = read(&format!("bar:{id}:1{back}"));
        let opacity = body_parent * alpha;
        assert_eq!(bar_parent * bar_alpha, opacity, "bar opacity for {name}");
        assert_eq!(level, opacity, "backdrop page opacity for {name}");
        let mut motion = String::new();
        let running = stage.page(|live| {
            let layout = live.page.snapshot().unwrap().layout;
            let at = live.page.named_instance(&format!("backdrop:{id}:1")).unwrap();
            let shade = layout.layout.tree.host(layout.element(at as usize).unwrap()).unwrap();
            let slide = layout.layout.tree.host(shade).unwrap();
            let body = *layout.layout.tree.children(slide).last().unwrap();
            [slide, body, shade].map(|e| layout.implicit_motion(e))
        });
        for (runs, flag) in running.into_iter().zip(['s', 'f', 'b']) {
            if runs {
                motion.push(flag);
            }
        }
        if motion.is_empty() {
            motion.push('-');
        }
        line.push_str(&format!(
            " | {name} {},{} {} {} {name}{back}@{},{} {motion}",
            number(body.x),
            number(body.y),
            number(opacity),
            number(backdrop),
            number(bar.x),
            number(bar.y)
        ));
    }
    for (header, height) in stage.page(|live| {
        live.screen_stack.as_ref().unwrap().headers.iter().map(|h| (h.name.clone(), h.real)).collect::<Vec<_>>()
    }) {
        assert_eq!(read(&header).0.height, height);
    }
    assert!(rendered.next().is_none(), "unexpected child page");
    line
}

#[test]
fn page_navigation_matches_the_swift_recording() {
    let mut stage = open(400., false, false);
    let mut events = 0;
    for (i, line) in include_str!("../../../tests/fixtures/navigation.txt").lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let (input, swift) = line.split_once(" | ").unwrap();
        let answer = play(&mut stage, input);
        assert_eq!(snapshot(&stage, &answer), swift, "line {}: {input}", i + 1);
        events += 1;
    }
    assert_eq!(events, 129, "incomplete navigation recording");
}

fn popping() -> Stage {
    let mut stage = open(400., false, false);
    pop(&mut stage);
    stage
}

fn pop(stage: &mut Stage) {
    for command in ["push B", "wait 500", "push C", "wait 500", "back", "wait 60"] {
        play(stage, command);
    }
}

#[test]
fn old_completion_cannot_release_a_returned_page_or_unlock_its_turn() {
    let mut stage = popping();
    let turn = stage.page(|live| live.screen_stack.as_ref().unwrap().stack.displayed().turn);
    play(&mut stage, "push C");
    stage.page(|live| {
        let stack = &mut live.screen_stack.as_mut().unwrap().stack;
        assert_eq!(stack.order.depart(turn, true, false, false), loom_motion::stack::Departure::Stay);
        stack.order.unlock(turn);
        assert!(stack.order.locked());
        assert_eq!(stack.displayed().screen, 'C' as u64);
    });
    play(&mut stage, "wait 350");
    assert!(stage.page(|live| live.screen_stack.as_ref().unwrap().stack.order.locked()));
    play(&mut stage, "wait 60");
    assert!(!stage.page(|live| live.screen_stack.as_ref().unwrap().stack.order.locked()));
}

#[test]
fn reversing_a_pop_resumes_the_visible_slide_and_backdrop() {
    let mut stage = popping();
    let read = |s: &Stage| (view(s, "page:67:1").0.x, view(s, "backdrop:67:1").1);
    let (x, alpha) = read(&stage);
    assert!(x > 0. && x < 400. && alpha > 0. && alpha < 1.);
    play(&mut stage, "push C");
    assert_eq!(read(&stage), (x, alpha));
    play(&mut stage, "wait 60");
    let (back, shade) = read(&stage);
    assert!(back < x && shade > alpha);

    reverse_committed_swipe(false);
    reverse_committed_swipe(true);
}

fn reverse_committed_swipe(delayed: bool) {
    let mut stage = open(360., false, true);
    for event in ["push B disabled", "wait 500", "push C distance", "wait 500", "begin 5", "move 5 10", "move 200 200"]
    {
        play(&mut stage, event);
    }
    assert_eq!(play(&mut stage, "cancel 20"), [1, 3]);
    let backdrop = |stage: &Stage| {
        let id = stage.identity("backdrop:67:1");
        slots(stage).into_iter().find(|s| s.0 == id).unwrap().2
    };
    if delayed {
        play(&mut stage, "wait 50");
    }
    let fading = backdrop(&stage);
    if delayed {
        assert!(fading > 0. && fading < 1.);
    } else {
        assert_eq!(fading, 1.);
    }
    assert_eq!(play(&mut stage, "push C"), [1]);
    assert_eq!(backdrop(&stage), fading);
    assert_eq!(view(&stage, "page:67:1").1, 0.);
    play(&mut stage, "wait 60");
    if delayed {
        assert!(backdrop(&stage) > fading);
    }
    let alpha = view(&stage, "page:67:1").1;
    assert!(alpha > 0. && alpha < 1., "returning opacity {alpha}");
    play(&mut stage, "wait 400");
    assert_eq!(view(&stage, "page:67:1").1, 1.);
}

#[test]
fn pushing_during_a_swipe_restores_the_departing_page_first() {
    let mut stage = open(400., false, false);
    for event in ["push B", "wait 500", "begin 5", "move 5 10", "move 200 200"] {
        play(&mut stage, event);
    }
    let (page, alpha) = view(&stage, "page:66:1");
    assert_eq!((page.x, alpha), (200., 0.));
    assert_eq!(play(&mut stage, "push C"), [1]);
    let (page, alpha) = view(&stage, "page:66:1");
    assert_eq!((page.x, alpha), (0., 1.));
    assert_eq!(view(&stage, "page:67:1").0.x, 400.);
    assert!(stage.page(|live| live.page.named_instance("page:65:1").is_none()));
}

#[test]
fn a_full_swipe_retires_the_page_by_the_last_wake() {
    let mut stage = open(400., false, false);
    for event in ["push B", "wait 500", "begin 5", "move 5 10", "move 400 200"] {
        play(&mut stage, event);
    }
    assert_eq!(play(&mut stage, "end 100"), [1, 3]);
    assert_eq!(stage.wake(), None);
    assert!(stage.page(|live| live.page.named_instance("page:66:1").is_none()));
}

#[test]
fn releasing_after_an_undrawn_move_or_resize_retires_the_page() {
    let results = [false, true].map(|resize| {
        let mut stage = open(400., false, false);
        for event in ["push B", "wait 500", "begin 5", "move 5 10"] {
            play(&mut stage, event);
        }
        play(&mut stage, if resize { "move 300 200" } else { "move 400 200" });
        stage.time += 0.1;
        if !resize {
            assert_eq!(scroll(&stage, Phase::CHANGED, -100., &[]), [1, 2]);
        }
        assert_eq!(scroll(&stage, Phase::ENDED, 0., &[]), [1, 3]);
        if resize {
            stage.size[0] = 500.;
        }
        assert_eq!(stage.draw(stage.time, &[]), None);
        stage.page(|live| {
            (live.page.named_instance("page:66:1").is_none(), live.screen_stack.as_ref().unwrap().stack.order.locked())
        })
    });
    assert_eq!(results, [(true, false); 2]);
}

#[test]
fn a_header_needs_a_finite_nonnegative_height() {
    let stage = open(400., false, false);
    for height in [-1., f64::INFINITY, f64::NAN] {
        let data = packet(b"LPS1LPI1", &[Text("navigation"), Text("header"), Int(7), Double(height)]);
        assert_eq!(advance(&stage, &data), crate::REFUSED);
    }
    assert!(stage.page(|live| live.screen_stack.as_ref().unwrap().headers.is_empty()));
}

#[test]
fn resizing_while_opening_a_header_reserves_its_displayed_height() {
    let mut stage = open(400., false, false);
    stage.size[0] = 500.;
    play(&mut stage, "header 40");
    let frame = view(&stage, "page:65:1").0;
    assert_eq!((frame.y, frame.height), (40., 560.));
}

#[test]
fn a_long_push_finishes_on_the_last_frame_requested_by_the_renderer() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("open"), Int(1), Int(65), Int(1), Double(11.), Bool(false)]);
    stage.draw(0., &[]);
    play(&mut stage, "push B");
    assert!(stage.wake().is_some());
    while let Some(delay) = stage.wake() {
        assert!(stage.time < 11.);
        stage.draw(stage.time + if delay == 0. { 1. / 60. } else { delay }, &[]);
    }
    assert!((10.0..10.1).contains(&stage.time), "last frame at {}", stage.time);
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    assert_eq!(stage.page(|live| live.page.host_motion_schedule()), (false, f64::INFINITY));
    let gone = stage.page(|live| live.page.named_instance("page:65:1").is_none());
    assert_eq!((gone, ask(&stage, &[Text("back")])[0]), (true, 1));
}

#[test]
fn pushing_the_root_keeps_its_record_and_the_next_back_target() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("open"), Int(1), Int(65), Int(1), Double(0.), Bool(false)]);
    assert_eq!(ask(&stage, &[Text("field"), Int(1), Int(65), Int(1), Int(46)]), [1]);
    assert_eq!(play(&mut stage, "push B"), [1]);
    assert_eq!(play(&mut stage, "push A"), [1]);
    let root = play(&mut stage, "root");
    assert_eq!(play(&mut stage, "push C"), [1]);
    assert_eq!(play(&mut stage, "back"), [1]);
    assert_eq!(root, [0]);
    assert_eq!(ask(&stage, &[Text("field"), Int(1), Int(65), Int(1), Input::Null]), 46u64.to_le_bytes());
    assert_eq!(view(&stage, "page:65:1").0.x, 0.);
}

#[test]
fn pushing_an_existing_page_moves_its_state_to_the_top_once() {
    let mut stage = open(400., false, false);
    play(&mut stage, "push B full");
    play(&mut stage, "wait 500");
    assert_eq!(ask(&stage, &[Text("field"), Int(1), Int(66), Int(1), Int(46)]), [1]);
    play(&mut stage, "push C");
    play(&mut stage, "wait 500");
    assert_eq!(play(&mut stage, "push B"), [1]);
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    stage.page(|live| {
        let nav = live.screen_stack.as_ref().unwrap();
        assert_eq!(nav.stack.order.screens(), &[65, 67, 66]);
        assert!(nav.active().metrics.full_slide);
    });
    assert_eq!(ask(&stage, &[Text("field"), Int(1), Int(66), Int(1), Input::Null]), 46u64.to_le_bytes());
}

#[test]
fn opening_a_new_stack_discards_the_previous_header_and_reservation() {
    for dismiss in [false, true] {
        let mut stage = open(400., false, false);
        play(&mut stage, "header 40");
        play(&mut stage, "wait 300");
        assert_eq!(view(&stage, "page:65:1").0.height, 560.);
        if dismiss {
            play(&mut stage, "header 0");
            play(&mut stage, "wait 90");
            assert!(view(&stage, "page:65:1").0.y > 0.);
        }
        ask(&stage, &[Text("open"), Int(2), Int(66), Int(1), Double(0.4), Bool(false)]);
        stage.draw(stage.time, &[]);
        let frame = view(&stage, "page:66:1").0;
        assert_eq!((frame.y, frame.height), (0., 600.));
        assert!(stage.page(|live| live.page.named_instance("header:7").is_none()));
    }
}

#[test]
fn only_finite_nonnegative_durations_can_open_a_stack() {
    let mut stage = Stage::open(include_str!("../../../../compiler/plans/NavigationLayout.loom"));
    stage.draw(0., &[]);
    let install = |duration| {
        let data = packet(
            b"LPS1LPI1",
            &[Text("navigation"), Text("open"), Int(1), Int(65), Int(1), Double(duration), Bool(false)],
        );
        advance(&stage, &data)
    };
    assert_eq!([f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -1.].map(install), [crate::REFUSED; 4]);
    assert!(stage.page(|live| live.screen_stack.is_none()));
    assert_eq!(install(0.), crate::DONE);
    assert_eq!(ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false)]), [1]);
    assert_eq!(ask(&stage, &[Text("back")]), [1]);
    play(&mut stage, "push B");
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
}

#[test]
fn a_new_backing_scale_finishes_the_push_by_the_last_wake() {
    let mut stage = open(400., false, false);
    play(&mut stage, "push B");
    assert!(stage.wake().is_some());
    stage.time = 0.06;
    let mut surface = stage.surface();
    surface[4] = Int(2);
    let data = packet(b"LPS1LPI1", &[Text("render"), List(&surface), List(&[])]);
    assert_eq!(advance(&stage, &data), crate::DONE);
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    assert_eq!(stage.wake(), None);
    assert_eq!(stage.page(|live| live.page.host_motion_schedule()), (false, f64::INFINITY));
    let gone = stage.page(|live| live.page.named_instance("page:65:1").is_none());
    assert_eq!((gone, ask(&stage, &[Text("back")])[0]), (true, 1));
}

#[test]
fn clock_tick_finishes_the_push_before_the_next_command() {
    let results = ["clock", "frame", "placedTree"].map(|path| {
        let mut stage = open(400., false, false);
        play(&mut stage, "push B");
        stage.time = 0.5;
        let surface = stage.surface();
        let data = match path {
            "clock" => [b"LPI0".as_slice(), &stage.time.to_le_bytes()].concat(),
            "frame" => packet(b"LPI1", &[List(&surface), List(&[]), List(&[]), List(&[])]),
            _ => packet(b"LPS1LPI1", &[Text(path), List(&surface), List(&[])]),
        };
        assert_eq!(advance(&stage, &data), crate::DONE, "{path}");
        let gone = stage.page(|live| live.page.named_instance("page:65:1").is_none());
        (gone, ask(&stage, &[Text("back")])[0])
    });
    assert_eq!(results, [(true, 1); 3]);
}

#[test]
fn a_new_generation_starts_apart_from_the_departing_page() {
    let mut stage = popping();
    let old = view(&stage, "page:67:1");
    ask(&stage, &[Text("push"), Int(67), Int(2), Bool(false), Bool(false), Bool(false)]);
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:67:1"), old);
    assert_eq!(view(&stage, "page:67:2").0.x, 400.);
    play(&mut stage, "wait 350");
    assert!(stage.page(|live| live.page.named_instance("page:67:1").is_none()));
    assert_eq!(ask(&stage, &[Text("back")]), [0]);
    play(&mut stage, "wait 60");
    assert_eq!(view(&stage, "page:67:2").0.x, 0.);
    assert_eq!(ask(&stage, &[Text("back")]), [1]);
}

#[test]
fn installed_depth_drives_both_the_transition_and_the_swipe() {
    let mut stage = open(600., false, false);
    stage.set("tokens", Input::Record(&[("navigationDepth", Int(4))]));
    for event in ["push B", "wait 500", "push C", "wait 500", "back"] {
        play(&mut stage, event);
    }
    let start = view(&stage, "page:66:1").0.x;
    for event in ["wait 500", "begin 5", "move 5 10", "move 200 200"] {
        play(&mut stage, event);
    }
    assert_eq!((start, view(&stage, "page:65:1").0.x), (-150., -100.));
}

#[test]
fn a_late_first_frame_starts_the_slide_and_backdrop_together() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false)]);
    stage.size[0] = 800.;
    assert!(stage.draw(10., &[]).is_some());
    assert_eq!(view(&stage, "page:66:1").0.x, 800.);
    assert_eq!(view(&stage, "backdrop:66:1").1, 0.);
    stage.draw(10.06, &[]);
    let progress = view(&stage, "page:66:1").0.x / 800.;
    assert!((progress - 0.60247498).abs() < 1e-8);
    assert!((view(&stage, "page:65:1").0.x + 267. * (1. - progress)).abs() < 1e-6);
    assert_eq!(number(view(&stage, "backdrop:66:1").1), "0.916016");
}

#[test]
fn a_popped_page_lives_until_its_last_frame() {
    let mut stage = popping();
    stage.page(|live| {
        let nav = live.screen_stack.as_ref().unwrap();
        assert_eq!(nav.stack.order.screens(), &['A' as u64, 'B' as u64]);
        assert_eq!(nav.screens.len(), 2);
    });
    play(&mut stage, "wait 330");
    assert!(view(&stage, "page:67:1").0.x > 0.);
    play(&mut stage, "wait 20");
    stage.page(|live| {
        assert!(live.page.named_instance("page:67:1").is_none());
        assert!(!live.screen_stack.as_ref().unwrap().screens.contains_key(&('C' as u64)));
    });
}

#[test]
fn a_field_returns_once_to_the_same_window_page_and_generation() {
    let mut stage = open(400., false, false);
    let field = |w, p, g, f| ask(&stage, &[Text("field"), Int(w), Int(p), Int(g), f]);
    assert_eq!(field(1, 65, 1, Int(46)), [1]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    let take = |stage: &Stage, w, p, g| ask(stage, &[Text("field"), Int(w), Int(p), Int(g), Input::Null]);
    assert!(take(&stage, 1, 65, 1).is_empty());
    play(&mut stage, "back");
    assert!(take(&stage, 2, 65, 1).is_empty());
    assert!(take(&stage, 1, 65, 2).is_empty());
    play(&mut stage, "sheet on");
    assert!(take(&stage, 1, 65, 1).is_empty());
    play(&mut stage, "sheet off");
    assert_eq!(take(&stage, 1, 65, 1), 46u64.to_le_bytes());
    assert!(take(&stage, 1, 65, 1).is_empty());
}

#[test]
fn reversing_a_header_keeps_the_bottom_edge_in_place() {
    let mut stage = open(400., false, false);
    play(&mut stage, "header 40");
    stage.time = 0.09;
    play(&mut stage, "header 0");
    let page = view(&stage, "page:65:1").0;
    assert!(page.y > 0. && page.y < 40., "{page:?}");
    let header = view(&stage, "header:7").0;
    assert_eq!((header.y + header.height, header.height), (page.y, 40.));
    assert!((page.y + page.height - 600.).abs() < 1e-6, "{page:?}");
    play(&mut stage, "wait 60");
    assert!(view(&stage, "header:7").0.y < header.y);
    play(&mut stage, "wait 220");
    assert_eq!(snapshot(&stage, &[]), "- A A free - still | A 0,0 1 1 A@0,0 -");
    assert_eq!(view(&stage, "page:65:1").0.height, 600.);
}

#[test]
fn reduced_motion_places_the_header_without_sliding_the_rows() {
    for reduced in [false, true] {
        let mut stage = open(400., false, reduced);
        play(&mut stage, "header 40");
        assert_eq!(view(&stage, "header:7").0.height, 40.);
        let records = stage.value("navigation");
        let revision = |stage: &Stage| stage.page(|live| live.page.snapshot().unwrap().revision);
        let before = revision(&stage);
        play(&mut stage, "wait 90");
        assert_eq!(stage.value("navigation"), records);
        let y = view(&stage, "bar:65:1").0.y;
        let page = view(&stage, "page:65:1").0;
        assert_eq!(page.y, y);
        assert!((view(&stage, "header:7").0.y + 40. - y).abs() < 1e-6);
        assert!((page.y + page.height - 600.).abs() < 1e-6, "{page:?}");
        if reduced {
            assert_eq!(y, 40.);
        } else {
            assert!(y > 0. && y < 40.);
            assert_eq!(revision(&stage), before + 1);
        }
        play(&mut stage, "wait 150");
        assert_eq!(view(&stage, "page:65:1").0.height, 560.);
    }
}

fn has(stage: &Stage, name: &str) -> bool {
    stage.page(|live| live.page.named_instance(name).is_some())
}

fn order(stage: &Stage) -> Vec<u64> {
    stage.page(|live| live.screen_stack.as_ref().unwrap().stack.order.screens().to_vec())
}

fn header(stage: &mut Stage, slot: &str, id: i64, height: i64, real: i64) {
    ask(stage, &[Text("header"), Text(slot), Int(id), Int(height), Int(real)]);
    stage.draw(stage.time, &[]);
}

#[test]
fn headers_stack_real_frames_and_reserve_only_the_requested_heights() {
    let mut stage = open(500., false, true);
    header(&mut stage, "additional", 3, 7, 7);
    header(&mut stage, "audio", 2, 30, 34);
    header(&mut stage, "call", 1, 20, 26);
    let rows = ["header:1", "header:2", "header:3"].map(|slot| view(&stage, slot).0);
    assert_eq!(rows.map(|r| (r.y, r.height)), [(0., 26.), (26., 34.), (60., 7.)]);
    assert_eq!(view(&stage, "page:65:1").0.y, 57.);
    assert_eq!(view(&stage, "bar:65:1").0.height, 74.);
    ask(&stage, &[Text("hide"), Text("audio")]);
    stage.draw(0., &[]);
    assert!(!has(&stage, "header:2"));
    assert_eq!(view(&stage, "page:65:1").0.y, 27.);
    assert_eq!(view(&stage, "header:3").0.y, 26.);
}

#[test]
fn a_zero_reservation_can_resize_replace_and_return_during_dismissal() {
    let mut stage = open(800., false, false);
    header(&mut stage, "call", 1, 0, 40);
    assert_eq!(view(&stage, "header:1").0.height, 40.);
    assert_eq!(view(&stage, "page:65:1").0.y, 0.);
    header(&mut stage, "call", 1, 40, 40);
    assert_eq!(view(&stage, "page:65:1").0.y, 40.);
    header(&mut stage, "call", 2, 40, 40);
    play(&mut stage, "wait 50");
    assert!(view(&stage, "header:1").0.y < 0.);
    header(&mut stage, "call", 1, 40, 40);
    play(&mut stage, "wait 300");
    assert_eq!(view(&stage, "header:1").0.y, 0.);
    assert!(!has(&stage, "header:2"));
}

#[test]
fn reducing_motion_mid_header_settles_and_the_next_change_can_animate() {
    let mut stage = open(400., false, false);
    play(&mut stage, "header 40");
    play(&mut stage, "wait 60");
    stage.reduces_motion = true;
    play(&mut stage, "wait 10");
    let page = view(&stage, "page:65:1").0;
    assert_eq!((page.y, page.height, stage.wake()), (40., 560., None));
    stage.reduces_motion = false;
    play(&mut stage, "header 0");
    play(&mut stage, "wait 50");
    assert!((0. ..40.).contains(&view(&stage, "page:65:1").0.y));
    stage.reduces_motion = true;
    play(&mut stage, "wait 10");
    assert!(!has(&stage, "header:7"));
    assert_eq!(view(&stage, "page:65:1").0.height, 600.);
}

fn push_page(stage: &mut Stage, id: i64, keep: i64, opaque: bool) {
    let traits = Input::Record(&[("keepLeft", Int(keep)), ("opaque", Bool(opaque))]);
    ask(stage, &[Text("push"), Int(id), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(stage.time, &[]);
}

#[test]
fn pushing_the_exposed_page_again_slides_it_in_from_the_edge() {
    for rtl in [false, true] {
        let mut stage = open(900., rtl, false);
        ask(&stage, &[Text("section"), Double(0.4), Input::Null, Text("linear")]);
        play(&mut stage, "push B");
        play(&mut stage, "wait 500");
        push_page(&mut stage, 67, 300, true);
        for event in ["wait 500", "push D", "wait 100"] {
            play(&mut stage, event);
        }
        assert_eq!(view(&stage, "page:66:1").0.x, 0.);
        let exposed = stage.identity("page:66:1");
        for (event, x) in [("push B", 900.), ("wait 100", 675.), ("wait 300", 0.)] {
            play(&mut stage, event);
            super::super::stage::near(view(&stage, "page:66:1").0.x, if rtl { -x } else { x });
            let covered = slots(&stage).iter().any(|&(id, frame, parent, alpha, _)| {
                id == exposed && frame.x == 0. && frame.width >= 300. && parent * alpha == 1.
            });
            assert_eq!(covered, x > 0., "{event} rtl={rtl}");
        }
    }
}

#[test]
fn a_second_split_keeps_the_left_edge_covered_during_the_interrupted_push() {
    let mut stage = open(900., false, false);
    push_page(&mut stage, 66, 300, true);
    play(&mut stage, "wait 500");
    play(&mut stage, "push C");
    push_page(&mut stage, 68, 300, true);
    for event in ["wait 0", "wait 90"] {
        play(&mut stage, event);
        assert!(view(&stage, "page:67:1").0.x > 0.);
        assert!(has(&stage, "page:65:1"));
        assert_eq!(view(&stage, "page:65:1").0.x, 0.);
    }
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:67:1").0.x, 0.);
    assert!(!has(&stage, "page:65:1"));
}

#[test]
fn a_kept_page_survives_the_slide_and_cancel_but_the_split_leaves_on_push() {
    for rtl in [false, true] {
        let mut stage = open(900., rtl, true);
        play(&mut stage, "header 40");
        push_page(&mut stage, 66, 300, true);
        play(&mut stage, "wait 500");
        let page = view(&stage, "page:66:1").0;
        assert_eq!((page.x, page.width), (if rtl { 0. } else { 300. }, 600.));
        assert_eq!(view(&stage, "header:7").0.x, page.x);
        assert!(has(&stage, "page:65:1"));
        assert_eq!(play(&mut stage, if rtl { "begin -5" } else { "begin 5" }), [1, 1]);
        play(&mut stage, "cancel 50");
        play(&mut stage, "wait 500");
        assert!(has(&stage, "page:65:1"));
        for event in ["push C", "wait 90"] {
            play(&mut stage, event);
            assert!(has(&stage, "page:65:1"), "split neighbour missing at {event}");
            let (left, opacity) = view(&stage, "page:65:1");
            assert_eq!((left.x, left.width, opacity), (0., 900., 1.));
            let x = view(&stage, "page:67:1").0.x.abs();
            if event == "push C" {
                assert_eq!(x, 900.);
            } else {
                assert!(x > 0. && x < 900.);
            }
        }
        play(&mut stage, "wait 500");
        assert_eq!(order(&stage), [65, 67]);
        assert!(!has(&stage, "page:65:1"));
    }
    let mut stage = open(300., false, false);
    push_page(&mut stage, 66, 300, true);
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:66:1").0.width, 300.);
    assert!(!has(&stage, "page:65:1"));
    stage.size[0] = 900.;
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:66:1").0.x, 300.);
    assert_eq!(view(&stage, "page:65:1").0.x, 0.);

    let mut stage = open(300., false, false);
    let split = Input::Record(&[("keepLeft", Int(300))]);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), split]);
    stage.size[0] = 900.;
    stage.draw(0., &[]);
    assert_eq!(view(&stage, "page:65:1").0.x, 0.);
    stage.size[0] = 300.;
    play(&mut stage, "wait 90");
    stage.size[0] = 900.;
    play(&mut stage, "wait 90");
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:66:1").0.x, 300.);
    assert_eq!(view(&stage, "page:65:1").0.x, 0.);

    let mut stage = open(900., false, false);
    let traits = Input::Record(&[("keepLeft", Int(300)), ("animated", Bool(false))]);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(0., &[]);
    let immediate = has(&stage, "page:65:1");
    assert_eq!(view(&stage, "page:66:1").0.x, 300.);
    push_page(&mut stage, 66, 300, true);
    assert_eq!((immediate, has(&stage, "page:65:1")), (true, true));
    assert_eq!(view(&stage, "page:66:1").0.x, 300.);
    push_page(&mut stage, 67, 300, true);
    play(&mut stage, "wait 500");
    assert_eq!(order(&stage), [65, 67]);
    assert_eq!(view(&stage, "page:67:1").0.x, 300.);
    assert_eq!(view(&stage, "page:65:1").0.x, 0.);
    assert!(!has(&stage, "page:66:1"));
}

#[test]
fn a_transparent_page_has_a_stage_sized_underlay_only_while_changing() {
    let mut stage = open(800., false, true);
    play(&mut stage, "header 40");
    push_page(&mut stage, 66, 0, false);
    let layer = view(&stage, "underlay:66:1").0;
    assert_eq!((layer.y, layer.width, layer.height), (0., 800., 600.));
    assert!(!has(&stage, "underlay:65:1"));
    play(&mut stage, "wait 500");
    assert!(!has(&stage, "underlay:66:1"));
    for step in ["push C", "wait 500", "begin 5", "move 5 10", "move 200 200"] {
        play(&mut stage, step);
    }
    assert!(has(&stage, "underlay:66:1"));
    assert_eq!(view(&stage, "page:67:1").1, 0.5);
    play(&mut stage, "cancel 500");
    play(&mut stage, "wait 500");
    assert!(!has(&stage, "underlay:66:1"));
}

#[test]
fn section_shift_and_duration_apply_to_the_slide_and_cancel() {
    let mut stage = open(800., false, false);
    ask(&stage, &[Text("section"), Double(0.25), Int(60), Text("easeOut")]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 125");
    super::super::stage::near(view(&stage, "page:65:1").0.x, -60. * super::super::stage::eased(0.5));
    play(&mut stage, "wait 125");
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    for step in ["begin 5", "move 5 10"] {
        play(&mut stage, step);
    }
    assert_eq!(view(&stage, "page:65:1").0.x, -60.);
    for step in ["move 200 200", "cancel 500", "wait 250"] {
        play(&mut stage, step);
    }
    assert!(!has(&stage, "page:65:1"));
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    ask(&stage, &[Text("section"), Double(0.4), Input::Null, Text("linear")]);
    for step in ["begin 5", "move 5 10", "move 400 200", "cancel 500", "wait 100"] {
        play(&mut stage, step);
    }
    super::super::stage::near(view(&stage, "page:66:1").1, 0.5);
}

#[test]
fn removing_a_middle_page_and_truncating_the_stack_forgets_fields() {
    let mut stage = open(400., false, false);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    assert_eq!(ask(&stage, &[Text("field"), Int(1), Int(66), Int(1), Int(46)]), [1]);
    for step in ["push C", "wait 500", "push D", "wait 500"] {
        play(&mut stage, step);
    }
    assert_eq!(play(&mut stage, "removeFromStack 66"), [1]);
    assert_eq!(order(&stage), [65, 67, 68]);
    assert!(has(&stage, "page:68:1"));
    play(&mut stage, "removeUntil 67");
    assert_eq!(order(&stage), [65, 67]);
    assert!(has(&stage, "page:67:1"));
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    assert!(ask(&stage, &[Text("field"), Int(1), Int(66), Int(1), Input::Null]).is_empty());
    play(&mut stage, "removeFromStack 66");
    assert!(has(&stage, "page:67:1"));
    play(&mut stage, "removeUntil 99");
    assert_eq!(order(&stage), [65]);
    play(&mut stage, "removeAll");
    assert!(order(&stage).is_empty() && slots(&stage).is_empty());
}

fn dragged() -> Stage {
    let mut stage = open(400., false, false);
    for step in ["push B", "wait 500", "begin 5", "move 5 10", "move 220 200"] {
        play(&mut stage, step);
    }
    stage
}

#[test]
fn abort_releases_the_gesture_immediately_and_ignores_the_late_end() {
    let mut stage = dragged();
    assert_eq!(play(&mut stage, "abort"), [1, 4]);
    assert_eq!(play(&mut stage, "end 10"), [0]);
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    assert_eq!(view(&stage, "page:66:1").1, 1.);
    assert!(!has(&stage, "page:65:1"));
    assert_eq!(order(&stage), [65, 66]);
}

#[test]
fn a_committed_swipe_waits_for_the_app_and_can_still_be_vetoed() {
    let mut stage = dragged();
    let commit = |s: &Stage| {
        let reply = ask(
            s,
            &[Text("scroll"), Int(Phase::ENDED.0 as i64), Int(0), Int(0), Double(s.time), Bool(false), Input::Null],
        );
        assert_eq!(&reply[..2], &[1, 3]);
        Int(i64::from_le_bytes(reply[2..].try_into().unwrap()))
    };
    let ticket = commit(&stage);
    assert_eq!(order(&stage), [65, 66]);
    assert_eq!(ask(&stage, &[Text("leave"), ticket, Bool(false)]), [1, 4]);
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    for step in ["begin 5", "move 5 10", "move 220 200"] {
        play(&mut stage, step);
    }
    let next = commit(&stage);
    assert_eq!(ask(&stage, &[Text("leave"), ticket, Bool(true)]), [0]);
    assert_eq!(ask(&stage, &[Text("leave"), next, Bool(true)]), [1]);
    assert_eq!(order(&stage), [65]);

    let mut stage = dragged();
    let ticket = commit(&stage);
    play(&mut stage, "sheet on");
    play(&mut stage, "sheet off");
    assert_eq!(ask(&stage, &[Text("leave"), ticket, Bool(true)]), [0]);
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    assert_eq!(order(&stage), [65, 66]);
}

fn completion(stage: &Stage, turn: i64, status: &str, retired: &[[i64; 2]]) {
    let pairs: Vec<_> = retired.iter().map(|&pair| pair.map(Int)).collect();
    let retired: Vec<_> = pairs.iter().map(|pair| List(pair)).collect();
    let expected = Input::Record(&[("turn", Int(turn)), ("status", Text(status)), ("retired", List(&retired))]);
    assert_eq!(ask(stage, &[Text("completion")]), packet(&[], &[expected])[5..]);
}

#[test]
fn a_turn_answers_once_and_retires_only_generations_that_left_the_last_frame() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("completion")]);
    pop(&mut stage);
    completion(&stage, 1, "shown", &[]);
    completion(&stage, 2, "shown", &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    ask(&stage, &[Text("push"), Int(67), Int(2), Bool(false), Bool(false), Bool(false)]);
    stage.draw(stage.time, &[]);
    completion(&stage, 3, "cancelled", &[]);
    play(&mut stage, "wait 350");
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    play(&mut stage, "wait 60");
    completion(&stage, 4, "shown", &[[67, 1]]);
    play(&mut stage, "removeFromStack 66");
    completion(&stage, 5, "shown", &[[66, 1]]);
    play(&mut stage, "removeAll");
    completion(&stage, 6, "shown", &[[65, 1], [67, 2]]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
}

#[test]
fn a_reversed_turn_cannot_retire_a_returning_generation() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("completion")]);
    pop(&mut stage);
    play(&mut stage, "push C");
    play(&mut stage, "wait 500");
    for (turn, status) in [(1, "shown"), (2, "shown"), (3, "cancelled"), (4, "shown")] {
        completion(&stage, turn, status, &[]);
    }
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    completion(&stage, 5, "shown", &[[67, 1]]);
}

#[test]
fn the_page_and_real_bar_share_the_headers_and_column_insets() {
    let mut stage = open(900., false, true);
    ask(&stage, &[Text("columns"), Int(20), Int(30)]);
    header(&mut stage, "call", 7, 40, 46);
    let traits = Input::Record(&[
        ("left", Int(10)),
        ("top", Int(8)),
        ("right", Int(12)),
        ("bottom", Int(14)),
        ("keepLeft", Int(300)),
        ("keepTop", Int(5)),
        ("barHeight", Int(50)),
        ("barIsReal", Bool(true)),
    ]);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(0., &[]);
    play(&mut stage, "wait 500");
    let header = view(&stage, "header:7").0;
    assert_eq!((header.x, header.width), (320., 550.));
    let bar = view(&stage, "bar:66:1+").0;
    assert_eq!((bar.x, bar.y, bar.width, bar.height), (310., 53., 578., 56.));
    let page = view(&stage, "page:66:1").0;
    assert_eq!((page.x, page.y, page.width, page.height), (330., 109., 528., 477.));
    let backdrop = view(&stage, "backdrop:66:1").0;
    assert_eq!((backdrop.y, backdrop.height), (0., 586.));
    stage.size[0] = 300.;
    stage.right_to_left = true;
    stage.draw(stage.time, &[]);
    let header = view(&stage, "header:7").0;
    assert_eq!((header.x, header.width), (20., 250.));
    let bar = view(&stage, "bar:66:1+").0;
    assert_eq!((bar.x, bar.width), (12., 278.));
}

#[test]
fn a_page_behind_the_player_keeps_its_bottom_at_the_window_edge() {
    let mut stage = open(400., false, false);
    let traits = Input::Record(&[("extendsBehindHeaders", Bool(true)), ("barHeight", Int(50))]);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(0., &[]);
    play(&mut stage, "wait 500");
    play(&mut stage, "header 40");
    for wait in ["wait 100", "wait 150"] {
        play(&mut stage, wait);
        let page = view(&stage, "page:66:1").0;
        assert_eq!((page.y, page.height), (0., 600.));
        let player = view(&stage, "header:7").0;
        let bar = view(&stage, "bar:66:1+").0;
        super::super::stage::near(bar.height - 50., player.y + player.height);
    }
}

#[test]
fn absorbing_overflow_keeps_the_original_slide_deadline() {
    for (option, height, real, y) in [("absorbsHeaderOverflow", 0, 40, 40.), ("extendsBehindHeaders", 52, 66, 0.)] {
        let mut stage = open(400., false, false);
        ask(&stage, &[Text("section"), Double(0.4), Input::Null, Text("linear")]);
        let options = Input::Record(&[(option, Bool(true))]);
        ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), options]);
        stage.draw(0., &[]);
        play(&mut stage, "wait 100");
        header(&mut stage, "audio", 7, height, real);
        for _ in 0..6 {
            play(&mut stage, "wait 50");
        }
        let page = view(&stage, "page:66:1").0;
        super::super::stage::near(page.x, 0.);
        assert_eq!((page.y, page.height), (y, 600. - y));
    }
}

#[test]
fn a_settled_call_stays_put_during_overlapping_header_entries() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("headerMotion"), Double(0.2), Text("linear")]);
    header(&mut stage, "call", 7, 40, 40);
    play(&mut stage, "wait 500");
    header(&mut stage, "audio", 8, 0, 40);
    for tick in 0..=15 {
        if tick == 5 {
            header(&mut stage, "additional", 9, 40, 40);
        }
        super::super::stage::near(view(&stage, "header:7").0.y, 0.);
        play(&mut stage, "wait 20");
    }
}

#[test]
fn two_headers_before_one_draw_enter_from_the_top_edge() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("headerMotion"), Double(0.2), Text("linear")]);
    ask(&stage, &[Text("header"), Text("call"), Int(7), Int(40), Int(40)]);
    header(&mut stage, "audio", 8, 0, 40);
    for y in [-40., -20., 0.] {
        super::super::stage::near(view(&stage, "header:7").0.y, y);
        super::super::stage::near(view(&stage, "header:8").0.y, y * 2. + 40.);
        play(&mut stage, "wait 100");
    }
}

#[test]
fn hiding_the_player_halfway_through_entry_keeps_its_position_with_or_without_a_call() {
    for call in [false, true] {
        let mut stage = open(400., false, false);
        ask(&stage, &[Text("headerMotion"), Double(0.2), Text("linear")]);
        if call {
            header(&mut stage, "call", 7, 40, 40);
            play(&mut stage, "wait 500");
        }
        header(&mut stage, "audio", 8, 52, 66);
        play(&mut stage, "wait 100");
        let y = view(&stage, "header:8").0.y;
        super::super::stage::near(y, if call { -13. } else { -33. });
        ask(&stage, &[Text("hide"), Text("audio")]);
        stage.draw(stage.time, &[]);
        super::super::stage::near(view(&stage, "header:8").0.y, y);
        play(&mut stage, "wait 100");
        super::super::stage::near(view(&stage, "header:8").0.y, (y - 66.) / 2.);
    }
}

#[test]
fn dismissing_an_entering_player_starts_at_its_visible_position() {
    for (height, real) in [(0, 40), (52, 66)] {
        let mut stage = open(400., false, false);
        header(&mut stage, "audio", 7, height, real);
        play(&mut stage, "wait 60");
        let y = view(&stage, "header:7").0.y;
        assert!(y > -(real as f64) && y < 0.);
        ask(&stage, &[Text("hide"), Text("audio")]);
        for event in ["wait 0", "wait 60", "wait 60"] {
            play(&mut stage, event);
            let player = view(&stage, "header:7").0;
            if event == "wait 0" {
                super::super::stage::near(player.y, y);
            }
            let bar = view(&stage, "bar:65:1").0;
            super::super::stage::near(bar.y + bar.height - 64., player.y + real as f64);
        }
    }
}

#[test]
fn resizing_across_the_split_during_a_slide_still_finishes_the_turn() {
    for (before, after, x) in [(900., 300., 0.), (400., 300., 0.), (300., 900., 300.)] {
        let mut stage = open(before, false, false);
        ask(&stage, &[Text("completion")]);
        let split = Input::Record(&[("keepLeft", Int(300))]);
        ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), split]);
        stage.draw(0., &[]);
        play(&mut stage, "wait 16");
        stage.size[0] = after;
        stage.draw(stage.time, &[]);
        while let Some(delay) = stage.wake() {
            assert!(stage.time < 1.);
            stage.draw(stage.time + delay.max(1. / 60.), &[]);
        }
        completion(&stage, 1, "shown", &[]);
        assert_eq!(view(&stage, "page:66:1").0.x, x);
        assert_eq!(view(&stage, "backdrop:66:1").1, 1.);
    }
}

#[test]
fn resizing_a_split_preserves_the_underlying_bar_height() {
    let mut stage = open(900., false, false);
    let options = Input::Record(&[("absorbsHeaderOverflow", Bool(true)), ("barHeight", Int(50))]);
    ask(&stage, &[Text("open"), Int(1), Int(65), Int(1), Double(0.4), Bool(false), options]);
    stage.draw(0., &[]);
    header(&mut stage, "audio", 7, 0, 40);
    play(&mut stage, "wait 500");
    push_page(&mut stage, 66, 300, true);
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "bar:65:1").0.height, 50.);
    stage.size[0] = 800.;
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "bar:65:1").0.height, 50.);
    assert_eq!(view(&stage, "page:65:1").0.y, 50.);
}

#[test]
fn header_layout_stops_at_rest_and_floating_overflow_only_resizes_the_bar() {
    use loom_runtime::layout::engine::take_work;
    for (height, real) in [(0, 40), (52, 66)] {
        let mut stage = open(400., false, false);
        ask(&stage, &[Text("headerMotion"), Double(0.2), Text("linear")]);
        let page_stamp = |stage: &Stage| {
            let page = stage.element("page:65:1");
            stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.n(page).stamp)
        };
        for hide in [false, true] {
            if hide {
                ask(&stage, &[Text("hide"), Text("audio")]);
                stage.draw(stage.time, &[]);
            } else {
                header(&mut stage, "audio", 7, height, real);
            }
            let start = stage.time;
            let stamp = page_stamp(&stage);
            take_work();
            for tick in 1..=12 {
                stage.draw(start + tick as f64 / 50., &[]);
                let (measured, arranged) = take_work();
                if tick > 10 {
                    assert_eq!((measured, arranged), (0, 0));
                } else if height == 0 {
                    assert_eq!(page_stamp(&stage), stamp);
                    let progress = if hide { 10 - tick } else { tick };
                    super::super::stage::near(view(&stage, "bar:65:1").0.height, 64. + 4. * progress as f64);
                    let limit = if hide && tick == 10 { 3 } else { 2 };
                    assert!(measured <= limit && arranged <= limit);
                }
            }
        }
        for event in
            ["wait 20", "push B", "wait 40", "wait 100", "wait 500", "begin 4", "move 4 8", "move 60 8", "wait 20"]
        {
            play(&mut stage, event);
            let work = take_work();
            if !matches!(event, "push B" | "wait 500" | "begin 4") {
                assert_eq!(work, (0, 0), "{event}");
            }
        }
    }
}

#[test]
fn a_floating_player_enters_in_one_page_step() {
    for duration in [0.2, 0.] {
        let mut stage = open(400., false, false);
        ask(&stage, &[Text("headerMotion"), Double(duration), Text("easeOut")]);
        let revision = |s: &Stage| s.page(|live| live.page.snapshot().unwrap().revision);
        let before = revision(&stage);
        header(&mut stage, "audio", 7, 0, 40);
        assert_eq!(revision(&stage) - before, 1);
    }
}

#[test]
fn the_bar_tracks_header_overflow_during_entry_and_dismissal() {
    let mut stage = open(400., false, false);
    let traits =
        Input::Record(&[("extendsBehindHeaders", Bool(true)), ("barHeight", Int(50)), ("animated", Bool(false))]);
    ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(0., &[]);
    header(&mut stage, "audio", 7, 0, 40);
    for hide in [false, true] {
        if hide {
            ask(&stage, &[Text("hide"), Text("audio")]);
            stage.draw(stage.time, &[]);
        }
        for wait in ["wait 0", "wait 60", "wait 60"] {
            play(&mut stage, wait);
            let player = view(&stage, "header:7").0;
            let bar = view(&stage, "bar:66:1+").0;
            super::super::stage::near(bar.height - 50., player.y + player.height);
        }
        play(&mut stage, "wait 500");
        assert_eq!(view(&stage, "bar:66:1+").0.height, if hide { 50. } else { 90. });
    }
}

#[test]
fn changing_the_root_and_inserting_do_not_replace_the_visible_page() {
    let mut stage = open(400., false, false);
    play(&mut stage, "push C");
    play(&mut stage, "wait 500");
    assert_eq!(ask(&stage, &[Text("insert"), Int(66), Int(1), Int(1)]), [1]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(1)]), [1]);
    stage.draw(stage.time, &[]);
    assert_eq!(order(&stage), [68, 66, 67]);
    assert!(has(&stage, "page:67:1"));
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert!(has(&stage, "page:66:1"));
    let replace = Input::Record(&[("clearStack", Bool(true)), ("animated", Bool(false))]);
    ask(&stage, &[Text("push"), Int(69), Int(1), Bool(false), Bool(false), Bool(false), replace]);
    stage.draw(stage.time, &[]);
    assert_eq!(order(&stage), [68, 69]);
    assert_eq!(view(&stage, "page:69:1").0.x, 0.);
    play(&mut stage, "back");
    assert!(has(&stage, "page:68:1"));
}

#[test]
fn reopening_cancels_the_old_turn_without_reusing_its_number() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("completion")]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 50");
    ask(&stage, &[Text("open"), Int(1), Int(65), Int(2), Double(0.4), Bool(false)]);
    stage.draw(stage.time, &[]);
    completion(&stage, 1, "cancelled", &[]);
    completion(&stage, 2, "shown", &[[65, 1], [66, 1]]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    completion(&stage, 3, "shown", &[]);
}

#[test]
fn a_late_reader_cannot_release_the_same_generation_twice() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("completion")]);
    for step in ["push B", "wait 500", "back", "push B", "wait 500", "back"] {
        play(&mut stage, step);
    }
    for turn in 1..=3 {
        completion(&stage, turn, "shown", &[]);
    }
    completion(&stage, 4, "shown", &[[66, 1]]);
}

#[test]
fn replacing_a_tied_root_keeps_only_its_live_generation() {
    let mut stage = open(900., false, false);
    ask(&stage, &[Text("completion")]);
    push_page(&mut stage, 66, 300, true);
    play(&mut stage, "wait 500");
    completion(&stage, 1, "shown", &[]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(65), Int(2)]), [1]);
    stage.draw(stage.time, &[]);
    assert!(has(&stage, "page:65:2"));
    assert!(!has(&stage, "page:65:1"));
    completion(&stage, 2, "shown", &[[65, 1]]);
    stage.size[0] = 800.;
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:66:1").0.width, 500.);
    assert_eq!(view(&stage, "page:65:2").0.width, 800.);
    play(&mut stage, "back");
    assert!(has(&stage, "page:65:2"));
}

#[test]
fn changing_a_header_does_not_restart_the_page_slide() {
    let mut stage = open(400., false, false);
    header(&mut stage, "audio", 7, 40, 40);
    play(&mut stage, "wait 300");
    play(&mut stage, "push B");
    play(&mut stage, "wait 50");
    let x = view(&stage, "page:66:1").0.x;
    assert!(x > 0. && x < 400.);
    header(&mut stage, "audio", 7, 44, 44);
    super::super::stage::near(view(&stage, "page:66:1").0.x, x);
    assert_eq!(view(&stage, "page:66:1").0.y, 44.);
    header(&mut stage, "audio", 8, 44, 44);
    assert_eq!(view(&stage, "header:8").0.y, -44.);
    play(&mut stage, "wait 100");
    let y = view(&stage, "header:8").0.y;
    assert!(y > -44. && y < 0.);
    play(&mut stage, "wait 400");
    assert_eq!(view(&stage, "header:8").0.y, 0.);
    assert!(!has(&stage, "header:7"));
}

#[test]
fn skin_motion_changes_only_the_addressed_stack_and_can_return_to_its_defaults() {
    let first = open(400., false, false);
    let mut other = navigation_stage(400., false);
    ask(&other, &[Text("open"), Int(2), Int('B' as i64), Int(1), Double(0.4), Bool(false)]);
    other.draw(0., &[]);
    let motion = |s: &Stage| s.page(|live| {
        let n = live.screen_stack.as_ref().unwrap();
        (n.section, n.curve.clone(), n.header_duration, n.header_curve.clone())
    });
    let standard = motion(&other);
    ask(&first, &[Text("section"), Double(0.24), Int(100), Text("easeOutCirc")]);
    ask(&first, &[Text("headerMotion"), Double(0.15), Text("linear")]);
    assert_eq!(
        motion(&first),
        (Some((0.24, Some(100.))), "cubic-bezier(0, 0.55, 0.45, 1)".into(), 0.15, "linear".into())
    );
    assert_eq!(motion(&other), standard);
    ask(&first, &[Text("section"), Input::Null]);
    ask(&first, &[Text("headerMotion"), Input::Null]);
    assert_eq!(motion(&first), standard);
}

#[test]
fn section_values_clamp_to_zero_and_reset_to_the_stage_motion() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("section"), Int(-1), Int(-40), Text("linear")]);
    play(&mut stage, "push B");
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
    assert!(!has(&stage, "page:65:1"));
    ask(&stage, &[Text("section"), Input::Null]);
    play(&mut stage, "push C");
    assert_eq!(view(&stage, "page:67:1").0.x, 400.);
    play(&mut stage, "wait 100");
    assert!(view(&stage, "page:66:1").0.x < 0.);
}

#[test]
fn a_hidden_bar_leaves_the_reserved_or_hosted_column_to_its_owner() {
    for (rtl, kind, value, x, width) in
        [(false, "reserved", 100, 20., 780.), (false, "hosted", 100, 20., 880.), (true, "hosted", 40, 10., 860.)]
    {
        let mut stage = open(900., rtl, true);
        ask(&stage, &[Text("columns"), Int(20), Int(30)]);
        header(&mut stage, "call", 7, 40, 46);
        let traits = Input::Record(&[
            (kind, Int(value)),
            ("barHeight", Int(0)),
            ("absorbsHeaderOverflow", Bool(true)),
            ("animated", Bool(false)),
        ]);
        ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), traits]);
        stage.draw(0., &[]);
        let page = view(&stage, "page:66:1").0;
        assert_eq!((page.x, page.y, page.width, page.height), (x, 46., width, 554.));
        assert!(!has(&stage, "bar:66:1+"));
    }
}

#[test]
fn the_skin_can_set_a_linear_header_duration_and_load_only_below_call_and_audio() {
    let mut stage = open(500., false, false);
    stage.size[1] = 400.;
    stage.draw(0., &[]);
    ask(&stage, &[Text("columns"), Int(60), Int(40)]);
    ask(&stage, &[Text("headerMotion"), Int(1), Text("linear")]);
    header(&mut stage, "call", 7, 48, 48);
    play(&mut stage, "wait 500");
    super::super::stage::near(view(&stage, "page:65:1").0.y, 24.);
    play(&mut stage, "wait 500");
    header(&mut stage, "call", 7, 20, 26);
    header(&mut stage, "audio", 8, 30, 34);
    header(&mut stage, "additional", 9, 7, 7);
    stage.page(|live| {
        let session = live.page.session();
        let values = session.values();
        let nav = live.screen_stack.as_ref().unwrap();
        let main = values.lookup(session.state()[nav.slot.0 as usize], "mainPage").unwrap();
        let loom_runtime::model::Value::List(range) = main else { panic!() };
        let rect: Vec<_> = values.list(range).unwrap().iter().map(|&v| values.text(v).unwrap()).collect();
        assert_eq!(rect, ["0", "50", "400", "350"]);
    });
}

#[test]
fn the_root_and_an_inserted_page_keep_their_own_surface_traits() {
    let mut stage = open(800., false, false);
    let traits = Input::Record(&[("opaque", Bool(false)), ("barHeight", Int(0))]);
    ask(&stage, &[Text("open"), Int(1), Int(65), Int(2), Double(0.4), Bool(false), traits]);
    stage.draw(0., &[]);
    assert!(!has(&stage, "bar:65:2"));
    play(&mut stage, "push C");
    assert!(has(&stage, "underlay:65:2"));
    play(&mut stage, "wait 500");
    assert_eq!(ask(&stage, &[Text("insert"), Int(66), Int(1), Int(1), traits]), [1]);
    play(&mut stage, "back");
    assert!(has(&stage, "underlay:66:1"));
    play(&mut stage, "wait 500");
    assert!(!has(&stage, "bar:66:1+") && !has(&stage, "underlay:66:1"));
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(1), traits]), [1]);
    play(&mut stage, "back");
    assert!(has(&stage, "page:68:1") && !has(&stage, "bar:68:1"));
}

#[test]
fn a_host_can_dismiss_one_header_without_motion() {
    let mut stage = open(400., false, false);
    header(&mut stage, "call", 1, 40, 40);
    play(&mut stage, "wait 250");
    header(&mut stage, "audio", 2, 30, 34);
    play(&mut stage, "wait 250");
    ask(&stage, &[Text("hide"), Text("call"), Bool(false)]);
    stage.draw(stage.time, &[]);
    assert!(!has(&stage, "header:1"));
    assert_eq!(view(&stage, "header:2").0.y, 0.);
    assert_eq!(view(&stage, "page:65:1").0.y, 30.);
    assert_eq!(stage.wake(), None);
}

#[test]
fn reinserting_a_page_cannot_move_it_past_the_displayed_page() {
    let mut stage = open(400., false, false);
    for step in ["push B", "wait 500", "push C", "wait 500"] {
        play(&mut stage, step);
    }
    let inserted = ask(&stage, &[Text("insert"), Int(66), Int(1), Int(2)]);
    assert_eq!(play(&mut stage, "begin 5"), [1, 1]);
    play(&mut stage, "abort");
    assert_eq!(inserted, [0]);
    assert_eq!(order(&stage), [65, 66, 67]);
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert!(has(&stage, "page:66:1"));
}

#[test]
fn zero_cannot_replace_the_root_or_register_a_page() {
    let mut stage = open(400., false, false);
    let opened = ask(&stage, &[Text("open"), Int(1), Int(0), Int(1), Double(0.4), Bool(false)]);
    for step in ["push B", "wait 500", "root", "wait 500"] {
        play(&mut stage, step);
    }
    assert_eq!(opened, [0]);
    assert!(has(&stage, "page:65:1"));
    assert_eq!(ask(&stage, &[Text("push"), Int(0), Int(1), Bool(false), Bool(false), Bool(false)]), [0]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    assert_eq!(ask(&stage, &[Text("insert"), Int(0), Int(1), Int(1)]), [0]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(0), Int(1)]), [0]);
    assert_eq!(order(&stage), [65, 66]);
}

#[test]
fn a_temporary_chat_leaves_on_push_and_retires_after_the_slide() {
    let mut stage = open(400., false, false);
    ask(&stage, &[Text("completion")]);
    for step in ["push B", "wait 500", "push C", "wait 500"] {
        play(&mut stage, step);
    }
    completion(&stage, 1, "shown", &[]);
    completion(&stage, 2, "shown", &[]);
    let traits = Input::Record(&[("removeOnExit", Bool(true))]);
    ask(&stage, &[Text("push"), Int(68), Int(1), Bool(false), Bool(false), Bool(false), traits]);
    stage.draw(stage.time, &[]);
    assert!(has(&stage, "page:67:1"));
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    play(&mut stage, "wait 500");
    completion(&stage, 3, "shown", &[[67, 1]]);
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert_eq!(order(&stage), [65, 66]);
    assert!(has(&stage, "page:66:1"));
}

#[test]
fn a_legacy_client_does_not_accumulate_unread_completions() {
    let mut stage = open(400., false, false);
    for _ in 0..8 {
        for step in ["push B", "wait 500", "back"] {
            play(&mut stage, step);
        }
    }
    assert!(stage.page(|live| live.screen_stack.as_ref().unwrap().turns.replies.is_empty()));
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    completion(&stage, 17, "shown", &[]);
}

#[test]
fn embedded_and_always_animated_stacks_slide_back_to_the_root() {
    for embedded in [true, false] {
        let mut stage = open(400., false, false);
        if embedded {
            let options = Input::Record(&[("main", Bool(false))]);
            ask(&stage, &[Text("open"), Int(1), Int(65), Int(1), Double(0.4), Bool(false), options]);
            stage.draw(0., &[]);
            play(&mut stage, "push B");
        } else {
            let options = Input::Record(&[("always", Bool(true))]);
            ask(&stage, &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), options]);
            stage.draw(0., &[]);
        }
        play(&mut stage, "wait 500");
        play(&mut stage, "back");
        play(&mut stage, "wait 100");
        let x = view(&stage, "page:66:1").0.x;
        assert!(x > 0. && x < 400.);
        play(&mut stage, "wait 400");
        assert!(!has(&stage, "page:66:1"));
    }
}

#[test]
fn an_interrupted_pop_keeps_only_the_live_split_neighbour() {
    let mut stage = open(900., false, false);
    ask(&stage, &[Text("completion")]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    completion(&stage, 1, "shown", &[]);
    let pop = Input::Record(&[("style", Text("pop"))]);
    ask(&stage, &[Text("push"), Int(66), Int(2), Bool(false), Bool(false), Bool(false), pop]);
    stage.draw(stage.time, &[]);
    let split = Input::Record(&[("keepLeft", Int(300)), ("animated", Bool(false))]);
    ask(&stage, &[Text("push"), Int(67), Int(1), Bool(false), Bool(false), Bool(false), split]);
    stage.draw(stage.time, &[]);
    completion(&stage, 2, "cancelled", &[]);
    completion(&stage, 3, "shown", &[[66, 1]]);
    assert_eq!(view(&stage, "page:66:2").0.x, 0.);
    assert_eq!(view(&stage, "page:67:1").0.x, 300.);
    play(&mut stage, "header 40");
    assert!(!has(&stage, "page:66:1"));
    assert!(has(&stage, "page:66:2"));
    assert_eq!(stage.page(|live| live.screen_stack.as_ref().unwrap().stack.layers().len()), 2);
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:66:2").0.x, 0.);
    assert_eq!(view(&stage, "page:67:1").0.x, 300.);
}

#[test]
fn a_cleared_stack_can_be_rebuilt_before_back() {
    let mut stage = open(400., false, false);
    for step in ["push D", "wait 500", "removeAll"] {
        play(&mut stage, step);
    }
    let answers = [65, 66, 67, 68].map(|id| ask(&stage, &[Text("insert"), Int(id), Int(1), Int(id - 65)]));
    let back = play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert_eq!(answers, [[1]; 4]);
    assert_eq!(back, [1]);
    assert_eq!(order(&stage), [65, 66, 67]);
    assert!(has(&stage, "page:67:1"));
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert!(has(&stage, "page:66:1"));
}

#[test]
fn appending_screens_waits_for_the_destination() {
    let mut stage = open(400., false, false);
    for id in [66, 67] {
        assert_eq!(ask(&stage, &[Text("insert"), Int(id), Int(1), Int(id - 65)]), [1]);
        stage.draw(stage.time, &[]);
        assert!(has(&stage, "page:65:1"));
        assert_eq!(play(&mut stage, "begin 5"), [0]);
    }
    play(&mut stage, "removeUntil 67");
    assert_eq!(order(&stage), [65, 66, 67]);
    assert!(has(&stage, "page:67:1"));
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert!(has(&stage, "page:66:1"));
}

#[test]
fn back_can_slide_forward_or_return_immediately() {
    for animated in [true, false] {
        let mut stage = open(400., false, false);
        for step in ["push B", "wait 500", "push C", "wait 500"] {
            play(&mut stage, step);
        }
        let field = if animated { ("style", Text("push")) } else { ("animated", Bool(false)) };
        let options = Input::Record(&[field]);
        assert_eq!(ask(&stage, &[Text("back"), options]), [1]);
        stage.draw(stage.time, &[]);
        play(&mut stage, "wait 100");
        let x = view(&stage, "page:66:1").0.x;
        if animated {
            assert!(x > 0. && x < 400.);
        } else {
            assert_eq!(x, 0.);
            assert!(!has(&stage, "page:67:1"));
        }
    }
}

#[test]
fn hiding_an_absent_call_does_not_finish_the_audio_dismissal() {
    let mut stage = open(400., false, false);
    header(&mut stage, "audio", 2, 30, 34);
    play(&mut stage, "wait 500");
    ask(&stage, &[Text("hide"), Text("audio")]);
    stage.draw(stage.time, &[]);
    play(&mut stage, "wait 60");
    let y = view(&stage, "page:65:1").0.y;
    assert!(y > 0. && y < 30.);
    ask(&stage, &[Text("hide"), Text("call"), Bool(false)]);
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:65:1").0.y, y);
    assert!(has(&stage, "header:2"));
    play(&mut stage, "wait 500");
    assert!(!has(&stage, "header:2"));
}

#[test]
fn narrowing_before_replacing_the_root_releases_only_the_old_generation() {
    let mut stage = open(900., false, false);
    ask(&stage, &[Text("completion")]);
    push_page(&mut stage, 66, 300, true);
    play(&mut stage, "wait 500");
    completion(&stage, 1, "shown", &[]);
    stage.size[0] = 300.;
    stage.draw(stage.time, &[]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(65), Int(2)]), [1]);
    stage.draw(stage.time, &[]);
    completion(&stage, 2, "shown", &[[65, 1]]);
    play(&mut stage, "header 40");
    assert!(!has(&stage, "page:65:1"));
    stage.size[0] = 900.;
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:65:2").0.x, 0.);
}

#[test]
fn two_immediate_pushes_rebuild_chat_and_info_after_remove_all() {
    let mut stage = open(400., false, false);
    play(&mut stage, "removeAll");
    let options = Input::Record(&[("animated", Bool(false)), ("style", Text("none"))]);
    let replies = [66, 67]
        .map(|id| ask(&stage, &[Text("push"), Int(id), Int(1), Bool(false), Bool(false), Bool(false), options]));
    stage.draw(stage.time, &[]);
    assert_eq!(replies, [[1]; 2]);
    assert_eq!(order(&stage), [66, 67]);
    assert_eq!(view(&stage, "page:67:1").0.x, 0.);
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert_eq!(view(&stage, "page:66:1").0.x, 0.);
}

#[test]
fn back_to_a_list_replacing_the_default_empty_page_animates() {
    for (id, generation) in [(66, 1), (65, 2)] {
        let mut stage = open(400., false, false);
        assert_eq!(ask(&stage, &[Text("setRoot"), Int(id), Int(generation)]), [1]);
        stage.draw(stage.time, &[]);
        for step in ["push C", "wait 500", "back", "wait 100"] {
            play(&mut stage, step);
        }
        assert!(has(&stage, "page:67:1"), "immediate return to {id}:{generation}");
        let x = view(&stage, "page:67:1").0.x;
        assert!(x > 0. && x < 400.);
    }
}

#[test]
fn desktop_section_uses_the_skin_curve_and_shift() {
    let sample = |curve| {
        let mut stage = open(800., false, false);
        ask(&stage, &[Text("section"), Double(0.24), Int(100), Text(curve)]);
        play(&mut stage, "push B");
        play(&mut stage, "wait 120");
        let x = view(&stage, "page:65:1").0.x;
        play(&mut stage, "wait 120");
        assert_eq!(view(&stage, "page:66:1").0.x, 0.);
        x
    };
    let x = sample("easeOutCirc");
    super::super::stage::near(x, -100. * loom_motion::bezier([0., 0.55, 0.45, 1.], 0.5));
    assert_eq!(x, sample("cubic-bezier(0, 0.55, 0.45, 1)"));
    assert_eq!(sample("desktop"), sample("cubic-bezier(0.16, 0.72, 0.24, 1)"));
    assert_eq!(sample("cubicBezier(0.4, 0, 0.8, 0.4)"), sample("cubic-bezier(0.4, 0, 0.8, 0.4)"));
}

#[test]
fn resizing_a_split_swipe_repositions_both_pages_before_another_event() {
    let mut stage = open(900., false, false);
    push_page(&mut stage, 66, 300, true);
    for step in ["wait 500", "begin 5", "move 5 8", "move 60 8"] {
        play(&mut stage, step);
    }
    assert_eq!(view(&stage, "page:66:1").0.x, 360.);
    stage.size[0] = 300.;
    stage.draw(stage.time, &[]);
    let (page, alpha) = view(&stage, "page:66:1");
    assert_eq!((page.x, page.width, view(&stage, "page:65:1").0.x), (60., 300., -80.));
    super::super::stage::near(alpha, 0.6);
}

#[test]
fn an_empty_stack_keeps_window_updates_until_the_rebuild() {
    let mut stage = open(400., false, false);
    header(&mut stage, "call", 1, 40, 40);
    play(&mut stage, "wait 500");
    play(&mut stage, "removeAll");
    play(&mut stage, "sheet on");
    ask(&stage, &[Text("hide"), Text("call"), Bool(false)]);
    ask(&stage, &[Text("columns"), Int(20), Int(30)]);
    for id in [66, 67] {
        let options = Input::Record(&[("style", Text("none"))]);
        ask(&stage, &[Text("push"), Int(id), Int(1), Bool(false), Bool(false), Bool(false), options]);
    }
    stage.draw(stage.time, &[]);
    assert_eq!(play(&mut stage, "escape"), [0]);
    assert_eq!(play(&mut stage, "begin 5"), [0]);
    assert_eq!(order(&stage), [66, 67]);
    assert!(!has(&stage, "header:1"));
    let page = view(&stage, "page:67:1").0;
    assert_eq!((page.x, page.width), (20., 350.));
    play(&mut stage, "sheet off");
    assert_eq!(play(&mut stage, "escape"), [1]);
}

#[test]
fn a_returning_pop_restores_the_backdrop_of_the_same_generation() {
    let mut stage = popping();
    let options = Input::Record(&[("style", Text("pop"))]);
    ask(&stage, &[Text("push"), Int(67), Int(1), Bool(false), Bool(false), Bool(false), options]);
    stage.draw(stage.time, &[]);
    let first = view(&stage, "backdrop:67:1").1;
    play(&mut stage, "wait 500");
    assert_eq!((first, view(&stage, "backdrop:67:1").1), (1., 1.));
}

#[test]
fn inserted_pages_respect_disabled_and_distance_only_swipes() {
    let mut stage = open(360., false, false);
    for (id, name) in [(66, "disabled"), (67, "distanceOnly")] {
        let options = Input::Record(&[(name, Bool(true)), ("fullSlide", Bool(true))]);
        assert_eq!(ask(&stage, &[Text("insert"), Int(id), Int(1), Int(id - 65), options]), [1]);
    }
    play(&mut stage, "removeUntil 67");
    for step in ["begin 4", "move 4 8", "move 60 8"] {
        play(&mut stage, step);
    }
    assert_eq!(view(&stage, "page:66:1").0.x, -300.);
    assert_eq!(play(&mut stage, "end 5"), [1, 4]);
    play(&mut stage, "wait 500");
    assert_eq!(order(&stage), [65, 66, 67]);
    play(&mut stage, "back");
    play(&mut stage, "wait 500");
    assert_eq!(play(&mut stage, "begin 5"), [0, 1]);
}

#[test]
fn an_immediate_call_dismissal_preserves_the_departing_audio_row() {
    let mut stage = open(400., false, false);
    header(&mut stage, "call", 1, 40, 40);
    header(&mut stage, "audio", 2, 30, 34);
    play(&mut stage, "wait 500");
    ask(&stage, &[Text("hide"), Text("audio")]);
    stage.draw(stage.time, &[]);
    play(&mut stage, "wait 60");
    let y = view(&stage, "header:2").0.y;
    ask(&stage, &[Text("hide"), Text("call"), Bool(false)]);
    stage.draw(stage.time, &[]);
    assert!(!has(&stage, "header:1"));
    assert_eq!(view(&stage, "page:65:1").0.y, 0.);
    super::super::stage::near(view(&stage, "header:2").0.y, y);
    play(&mut stage, "wait 40");
    assert!(view(&stage, "header:2").0.y < y);
    play(&mut stage, "wait 500");
    assert!(!has(&stage, "header:2"));
}

#[derive(Default)]
struct NavigationChecks {
    answered: i64,
    known: std::collections::BTreeSet<(u64, u64)>,
}

fn check_navigation(stage: &Stage, checks: &mut NavigationChecks, turn: i64) {
    let NavigationChecks { answered, known } = checks;
    let (layers, still, released, live) = stage.page(|live| {
        let nav = live.screen_stack.as_ref().unwrap();
        let layers = nav.stack.layers();
        let order = nav.stack.order.screens();
        let still = !nav.stack.moving() && nav.stack.gesture.is_none();
        let current = |id| (id, nav.screens[&id].generation);
        for layer in layers {
            let pair = (layer.screen, layer.generation);
            assert!(
                nav.screens.get(&pair.0).is_some_and(|s| s.generation == pair.1)
                    || nav.turns.retired.iter().any(|(id, s)| (*id, s.generation) == pair)
            );
        }
        for (_, status, released) in &nav.turns.replies {
            assert!(*status != "cancelled" || released.is_empty());
            for pair in released {
                assert!(!order.iter().any(|&id| current(id) == *pair));
                assert!(!layers.iter().any(|l| (l.screen, l.generation) == *pair));
            }
        }
        if order.is_empty() {
            assert!(layers.is_empty());
        } else {
            let active = nav.stack.order.displayed();
            let at = order.iter().position(|&id| id == active).unwrap();
            let split = nav.screens[&active].metrics.kept_left(stage.size[0]) > 0.;
            let neighbour = (split && at > 0).then(|| current(order[at - 1]));
            let mut tied = layers.iter().filter(|l| l.tied).map(|l| (l.screen, l.generation));
            assert_eq!(tied.next(), neighbour);
            assert_eq!(tied.next(), None);
            if still {
                assert_eq!(layers.len(), 1 + usize::from(neighbour.is_some()));
                let last = layers.last().unwrap();
                assert_eq!((last.screen, last.generation), current(active));
            }
        }
        let live = order.iter().copied().map(current).chain(layers.iter().map(|l| (l.screen, l.generation))).collect();
        let released = nav.turns.replies.back().map(|(_, _, pairs)| pairs.clone()).unwrap_or_default();
        (layers.to_vec(), still, released, live)
    });
    known.extend(&live);
    while *answered + 1 < turn {
        *answered += 1;
        completion(stage, *answered, "cancelled", &[]);
    }
    if still && *answered < turn {
        *answered += 1;
        let expected = known.difference(&live).copied().collect::<Vec<_>>();
        known.clone_from(&live);
        let mut actual = released.clone();
        actual.sort_unstable();
        assert_eq!(actual, expected);
        let pairs = released.iter().map(|&(id, g)| [id as i64, g as i64]).collect::<Vec<_>>();
        completion(stage, *answered, "shown", &pairs);
        for (id, g) in released {
            assert!(!has(stage, &format!("page:{id}:{g}")));
        }
    }
    assert!(ask(stage, &[Text("completion")]).is_empty());
    assert!((*answered..=*answered + 1).contains(&turn));
    if still {
        assert_eq!(turn, *answered);
        for layer in layers {
            let (page, opacity) = view(stage, &format!("page:{}:{}", layer.screen, layer.generation));
            let x = if layer.tied { 0. } else { layer.metrics.kept_left(stage.size[0]) };
            super::super::stage::near(page.x, x);
            super::super::stage::near(page.y + page.height, stage.size[1]);
            assert_eq!(opacity, 1.);
            assert_eq!(view(stage, &format!("backdrop:{}:{}", layer.screen, layer.generation)).1, 1.);
        }
    }
}

fn navigation_chain(mut seed: u64, actions: usize) {
    let extended = actions > 20;
    let mut random = |bound: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % bound
    };
    let mut stage = open(900., false, false);
    ask(&stage, &[Text("completion")]);
    let mut checks = NavigationChecks::default();
    let issued = std::cell::Cell::new(0);
    let count = |accepted: bool| issued.set(issued.get() + i64::from(accepted));
    let check_navigation = |stage: &Stage, checks: &mut NavigationChecks| check_navigation(stage, checks, issued.get());
    let ask = |stage: &Stage, args: &[Input<'_>]| {
        let reply = ask(stage, args);
        if matches!(
            args.first(),
            Some(Text("push" | "insert" | "setRoot" | "removeAll" | "removeFromStack" | "root" | "back" | "leave"))
        ) {
            count(reply == [1]);
        }
        reply
    };
    let mut covered = false;
    check_navigation(&stage, &mut checks);
    for _ in 0..100 {
        let (locked, ticket) = stage.page(|live| {
            let n = live.screen_stack.as_ref().unwrap();
            (n.stack.order.locked(), n.decision)
        });
        let screens = order(&stage);
        let id = Int(65 + random(6) as i64);
        let generation = Int(1 + random(3) as i64);
        let keep = Int(300 * random(2) as i64);
        let style = Text(["none", "pop", "push"][random(3)]);
        let slot = random(3);
        let header_slot = Text(["call", "audio", "additional"][slot]);
        let action = random(actions);
        if covered && !screens.is_empty() {
            ask(&stage, &[Text("key")]);
            assert_eq!(order(&stage), screens);
        }
        if let Some(ticket) = ticket {
            ask(&stage, &[Text("leave"), Int(ticket as i64), Bool(random(2) == 0)]);
        } else if screens.is_empty() || action < 5 {
            let options = Input::Record(&[("keepLeft", keep), ("style", style)]);
            ask(&stage, &[Text("push"), id, generation, Bool(false), Bool(false), Bool(false), options]);
        } else {
            let target = Int(screens[random(screens.len())] as i64);
            let mut step = |stage: &mut Stage, input| {
                let answer = play(stage, input);
                count(answer == [1] || answer == [1, 3]);
                check_navigation(stage, &mut checks);
                answer
            };
            match action {
                5 if !locked => {
                    let index = Int(1 + random(screens.len()) as i64);
                    if extended {
                        let traits = Input::Record(&[("disabled", Bool(slot == 0)), ("distanceOnly", Bool(slot == 1))]);
                        ask(&stage, &[Text("insert"), id, generation, index, traits]);
                    } else {
                        ask(&stage, &[Text("insert"), id, generation, index]);
                    }
                }
                6 if !locked => {
                    ask(&stage, &[Text("setRoot"), id, generation]);
                }
                7 | 8 => {
                    ask(&stage, &[Text("back"), Input::Record(&[("style", style)])]);
                }
                9 => {
                    ask(&stage, &[Text("root")]);
                }
                10 => {
                    ask(&stage, &[Text("removeFromStack"), target]);
                }
                11 => {
                    ask(&stage, &[Text("removeAll")]);
                    if extended && order(&stage).is_empty() {
                        covered = random(2) == 0;
                        ask(&stage, &[Text("covered"), Bool(covered)]);
                        ask(&stage, &[Text("header"), header_slot, Int(slot as i64 + 7), Int(38), Int(38)]);
                        ask(&stage, &[Text("columns"), Int(0), Int(20)]);
                        stage.draw(stage.time, &[]);
                        assert!(has(&stage, &format!("header:{}", slot + 7)));
                    }
                }
                12 => {
                    covered = random(2) == 0;
                    ask(&stage, &[Text("covered"), Bool(covered)]);
                }
                13 => {
                    ask(&stage, &[Text("header"), header_slot, Int(slot as i64 + 7), Int(38), Int(38)]);
                }
                14 => {
                    ask(&stage, &[Text("hide"), header_slot]);
                }
                15 => stage.reduces_motion = !stage.reduces_motion,
                16 | 17 => {
                    let drag = if extended { "move 60 16" } else { "move 500 16" };
                    for event in ["begin 5", "move 5 16", drag] {
                        play(&mut stage, event);
                        check_navigation(&stage, &mut checks);
                    }
                    if extended {
                        stage.size[0] = [300., 400., 900.][random(3)];
                        stage.reduces_motion = !stage.reduces_motion;
                        stage.draw(stage.time, &[]);
                        check_navigation(&stage, &mut checks);
                        let active = stage.page(|live| {
                            let n = live.screen_stack.as_ref().unwrap();
                            n.stack.gesture.map(|_| *n.stack.displayed())
                        });
                        if let Some(active) = active {
                            assert!(!covered);
                            let (frame, alpha) = view(&stage, &format!("page:{}:{}", active.screen, active.generation));
                            assert!(frame.x < stage.size[0] && frame.x + frame.width > 0. && alpha > 0.);
                        }
                    }
                    match random(3) {
                        0 => {
                            scroll(&stage, Phase::CANCELLED, 0., &[]);
                        }
                        1 => {
                            scroll(&stage, Phase::ENDED, 0., &[]);
                        }
                        _ => {
                            ask(
                                &stage,
                                &[
                                    Text("scroll"),
                                    Int(Phase::ENDED.0 as i64),
                                    Int(0),
                                    Int(0),
                                    Double(stage.time),
                                    Bool(false),
                                    Input::Null,
                                ],
                            );
                        }
                    }
                    count(order(&stage).len() < screens.len());
                }
                20 => {
                    ask(&stage, &[Text("columns"), Int(0), Int(0)]);
                }
                21 if !locked && screens.len() > 1 => {
                    let active = stage.page(|live| *live.screen_stack.as_ref().unwrap().stack.displayed());
                    step(&mut stage, "back");
                    let options = Input::Record(&[("style", Text("pop"))]);
                    ask(
                        &stage,
                        &[
                            Text("push"),
                            Int(active.screen as i64),
                            Int(active.generation as i64),
                            Bool(false),
                            Bool(false),
                            Bool(false),
                            options,
                        ],
                    );
                }
                22 if !stage.reduces_motion => {
                    for (name, id) in [("call", 7), ("audio", 8)] {
                        ask(&stage, &[Text("header"), Text(name), Int(id), Int(38), Int(38)]);
                    }
                    stage.draw(stage.time, &[]);
                    play(&mut stage, "wait 500");
                    assert_eq!(view(&stage, "header:8").0.y, 38.);
                    check_navigation(&stage, &mut checks);
                    ask(&stage, &[Text("hide"), Text("audio")]);
                    stage.draw(stage.time, &[]);
                    play(&mut stage, "wait 60");
                    let y = view(&stage, "header:8").0.y;
                    ask(&stage, &[Text("hide"), Text("call"), Bool(false)]);
                    stage.draw(stage.time, &[]);
                    assert!(has(&stage, "header:8"));
                    super::super::stage::near(view(&stage, "header:8").0.y, y);
                }
                23 if stage.size[0] > 300. && !screens.contains(&71) && !screens.contains(&72) => {
                    push_page(&mut stage, 71, 300, true);
                    count(true);
                    step(&mut stage, "wait 0");
                    step(&mut stage, "wait 500");
                    let (left, root) = stage.page(|live| {
                        let nav = live.screen_stack.as_ref().unwrap();
                        (*nav.stack.layers().iter().find(|l| l.tied).unwrap(), nav.root)
                    });
                    let name = format!("page:{}:{}", left.screen, left.generation);
                    step(&mut stage, "push H");
                    assert!(has(&stage, &name));
                    play(&mut stage, "wait 90");
                    assert_eq!(view(&stage, &name).0.x, 0.);
                    if left.screen != root {
                        let (id, generation) = (Int(left.screen as i64), Int(left.generation as i64));
                        ask(&stage, &[Text("push"), id, generation, Bool(false), Bool(false), Bool(false)]);
                        step(&mut stage, "wait 0");
                        super::super::stage::near(view(&stage, &name).0.x, stage.size[0]);
                    }
                }
                24 if !stage.reduces_motion => {
                    step(&mut stage, "wait 500");
                    for name in ["call", "audio", "additional"] {
                        ask(&stage, &[Text("hide"), Text(name), Bool(false)]);
                    }
                    step(&mut stage, "wait 0");
                    let bar = stage.page(|live| {
                        let nav = live.screen_stack.as_ref().unwrap();
                        let l = nav.stack.displayed();
                        let back = if l.screen == nav.root { "" } else { "+" };
                        format!("bar:{}:{}{back}", l.screen, l.generation)
                    });
                    header(&mut stage, "audio", 8, 0, 40);
                    step(&mut stage, "wait 60");
                    super::super::stage::near(view(&stage, &bar).0.height - 64., view(&stage, "header:8").0.y + 40.);
                    ask(&stage, &[Text("hide"), Text("audio"), Bool(false)]);
                    step(&mut stage, "wait 0");
                    ask(&stage, &[Text("headerMotion"), Double(0.2), Text("linear")]);
                    header(&mut stage, "call", 7, 40, 40);
                    step(&mut stage, "wait 500");
                    let (height, real) = if slot == 0 { (0, 40) } else { (52, 66) };
                    header(&mut stage, "audio", 8, height, real);
                    step(&mut stage, "wait 100");
                    if slot == 0 {
                        header(&mut stage, "additional", 9, 40, 40);
                        step(&mut stage, "wait 100");
                        super::super::stage::near(view(&stage, "header:7").0.y, 0.);
                    } else {
                        let y = view(&stage, "header:8").0.y;
                        ask(&stage, &[Text("hide"), Text("audio")]);
                        step(&mut stage, "wait 0");
                        super::super::stage::near(view(&stage, "header:8").0.y, y);
                    }
                }
                25 if !locked => {
                    step(&mut stage, "removeUntil 0");
                    ask(&stage, &[Text("setRoot"), Int(65), Int(2)]);
                    step(&mut stage, "wait 0");
                    step(&mut stage, "push B");
                    step(&mut stage, "wait 500");
                    step(&mut stage, "back");
                    assert!(has(&stage, "page:66:1"));
                }
                26 if !covered && !screens.contains(&76) && !screens.contains(&77) => {
                    let drag = format!("move {} 200", stage.size[0] * 0.55);
                    for event in ["push L", "wait 500", "push M distance", "wait 500", "begin 5", "move 5 10", &drag] {
                        step(&mut stage, event);
                    }
                    assert_eq!(step(&mut stage, "cancel 20"), [1, 3]);
                    if random(2) == 1 {
                        step(&mut stage, "wait 50");
                    }
                    step(&mut stage, "push M");
                    step(&mut stage, "wait 60");
                    let alpha = view(&stage, "page:77:1").1;
                    assert!(alpha > 0. && alpha < 1.);
                }
                _ => stage.size[0] = [300., 400., 900.][random(3)],
            }
        }
        stage.draw(stage.time, &[]);
        check_navigation(&stage, &mut checks);
        let pause = [0., 0.016, 0.09, 0.5][random(4)];
        if pause > 0. {
            stage.draw(stage.time + pause, &[]);
            check_navigation(&stage, &mut checks);
        }
    }
    play(&mut stage, "abort");
    check_navigation(&stage, &mut checks);
    let deadline = stage.time + 2.;
    while let Some(delay) = stage.wake() {
        assert!(stage.time < deadline);
        stage.draw(stage.time + delay.max(1. / 60.), &[]);
        check_navigation(&stage, &mut checks);
    }
    assert_eq!(checks.answered, issued.get());
}

#[test]
fn mixed_navigation_preserves_layers_and_completions() {
    for (seed, actions) in [(902, 20), (907, 20), (2001, 23), (2001, 27)] {
        navigation_chain(seed, actions);
    }
}

#[test]
fn navigation_layout_tokens_control_swipe_and_shadow_then_restore_defaults() {
    use loom_motion::pages::{PageMetrics, StageGeometry, SwipeBackPlan};
    let mut stage = navigation_stage(600., false);
    let custom = [("navigationDepth", Int(4)), ("modalShadowRadius", Int(8))];
    for (tokens, delta, previous, radius) in [(&custom[..], 200., -100., 8), (&[], 150., -150., 20)] {
        stage.set("tokens", Input::Record(tokens));
        stage.ask(&[Text("send"), Double(stage.time), List(&[Int(1), Text("metrics"), List(&[])])]);
        let depth = stage.page(|live| {
            let session = live.page.session();
            let values = session.values();
            let plan = session.state()[stage.slots.iter().position(|name| name == "plan").unwrap()];
            let metric = |name| values.integer(values.lookup(plan, name).unwrap()).unwrap();
            assert_eq!(metric("radius"), radius);
            metric("depth") as f64
        });
        let geometry = StageGeometry { depth, ..StageGeometry::new(600.) };
        let page = PageMetrics::default();
        let swipe = SwipeBackPlan::new(geometry, page, page, None);
        assert_eq!(swipe.frame(delta).previous_x, previous);
    }
}
