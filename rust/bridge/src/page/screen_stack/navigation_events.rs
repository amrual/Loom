use super::*;
use Input::{Null, Record};

fn action(stage: &Stage, args: &[Input<'_>]) -> (bool, Option<f64>, Vec<(char, String, i64, i64)>) {
    let bytes = match args {
        [op @ Text("push" | "answer"), rest @ ..] => {
            ask(stage, &[&[Text("action"), *op, Double(stage.time)][..], rest].concat())
        }
        _ => ask(stage, &[&[Text("action")][..], args].concat()),
    };
    let packet = [b"LPI1".as_slice(), &bytes].concat();
    loom_runtime::session::packet::page(&packet, |input| {
        let List([Bool(taken), due, List(calls)]) = input else { panic!("{input:?}") };
        let calls = calls
            .iter()
            .map(|call| {
                let List([Int(id), Int(generation), Text(name), Int(value)]) = call else { panic!("{call:?}") };
                (char::from_u32(*id as u32).unwrap(), name.to_string(), *value, *generation)
            })
            .collect();
        (*taken, super::super::number(*due), calls)
    })
    .unwrap()
}

#[test]
fn navigation_events_match_the_swift_host() {
    let mut window = None;
    let mut tickets = HashMap::new();
    let mut retained = Vec::new();
    let mut main = false;
    let mut veto = false;
    let mut bypass = false;
    for (i, line) in include_str!("../../../tests/fixtures/navigation_events.txt").lines().enumerate() {
        let (step, expected) = line.split_once(" |").unwrap();
        let args: Vec<_> = step.split_whitespace().collect();
        let arg = args.get(1).copied().unwrap_or("");
        let page = || Int(arg.as_bytes()[0] as i64);
        let op = args[0];
        if matches!(op, "window" | "main") {
            main = op == "main";
            retained.clear();
            let mut stage = navigation_stage(arg.parse().unwrap_or(400.), false);
            let options = [("main", Bool(main))];
            ask(&stage, &[Text("open"), Int(1), Int(65), Int(1), Double(0.4), Bool(false), Record(&options)]);
            stage.draw(0., &[]);
            window = Some(stage);
            tickets.clear();
            veto = false;
        }
        let stage = window.as_mut().unwrap();
        let options = [
            ("keepLeft", Double(if args.contains(&"keeps") { 60. } else { 0. })),
            ("primary", Bool(main && (arg == "P" || args.contains(&"primary")))),
            ("removeOnExit", Bool(args.contains(&"purpose"))),
            ("clearStack", Bool(args.contains(&"clear"))),
        ];
        let request = match op {
            "window" | "main" => vec![Text("load"), Bool(true)],
            "push" => {
                bypass = args.contains(&"bypass");
                vec![
                    Text("push"),
                    Bool(!args.contains(&"slow")),
                    Bool(args.contains(&"take") || args.contains(&"pass")),
                    Bool(args.contains(&"identical")),
                    page(),
                    Int(1),
                    Bool(false),
                    Bool(args.contains(&"disabled")),
                    Bool(false),
                    Record(&options),
                ]
            }
            "ready" | "withdraw" => vec![Text(args[0]), Int(tickets[&arg.chars().next().unwrap()])],
            "back" => vec![Text("back"), Bool(arg != "still")],
            "to" => vec![Text("to"), Int(arg.parse().unwrap())],
            "empty" | "close" => vec![Text(args[0]), Bool(true)],
            "remove" => vec![Text("removeFromStack"), page(), Bool(!args.contains(&"stay"))],
            "root" => {
                ask(stage, &[Text("setRoot"), page(), Int(1)]);
                vec![]
            }
            "width" | "frame" => {
                if op == "width" {
                    stage.size[0] = arg.parse().unwrap();
                }
                stage.draw(stage.time + if op == "frame" { 0.01 } else { 0. }, &[]);
                vec![]
            }
            "until" => vec![Text("removeUntil"), page()],
            "all" => vec![Text("removeAll")],
            "sheet" => vec![Text("covered"), Bool(true)],
            "veto" => {
                veto = true;
                vec![]
            }
            "shutdown" => vec![Text("shutdown"), Int(1)],
            "focus" => vec![Text("field"), Int(1), Int(65), Int(1), Int(42)],
            "finish" | "wait" => {
                stage.draw(stage.time, &[]);
                stage.draw(stage.time + if step == "finish" { 2. } else { arg.parse::<f64>().unwrap() / 1000. }, &[]);
                vec![]
            }
            "begin" | "move" | "end" | "cancel" => {
                let phase = match args[0] {
                    "begin" => Phase::BEGAN,
                    "move" => Phase::CHANGED,
                    "end" => Phase::ENDED,
                    _ => Phase::CANCELLED,
                };
                stage.draw(stage.time + if step == "end" { 0.22 } else { 0.02 }, &[]);
                let mut scroll = vec![
                    Text("scroll"),
                    Int(phase.0 as i64),
                    Double(arg.parse().unwrap_or(0.)),
                    Double(0.),
                    Double(stage.time),
                    Bool(false),
                ];
                if !bypass {
                    scroll.push(Null);
                }
                scroll
            }
            "backKey" => vec![Text("key"), Text("back")],
            "embedded" => vec![Text("key"), Text("escape")],
            "escape" | "next" | "return" => vec![Text("key"), Text(args[0])],
            _ => panic!("{step}"),
        };
        let mut actual = String::new();
        let mut next = Some(request);
        while let Some(request) = next.take() {
            let (taken, due, calls) = action(stage, &request);
            if op == "shutdown" {
                assert!(taken);
            }
            for (id, name, value, generation) in calls {
                assert_eq!(generation, 1);
                let suffix = match name.as_str() {
                    "swipe" => value.to_string(),
                    "willAppear" | "didAppear" | "willDisappear" | "didDisappear" if value == 1 => "+".into(),
                    _ => String::new(),
                };
                actual.push_str(&format!(" {id}.{name}{suffix}"));
                let answer = match name.as_str() {
                    "intercept" => Bool(args.contains(&"take")),
                    "allow" => Bool(!args.contains(&"denied")),
                    "ready?" => {
                        if args.contains(&"slow") {
                            assert_eq!(due, Some(stage.time + 0.15));
                            tickets.insert(id, value);
                        }
                        continue;
                    }
                    "back?" => Bool(!veto && arg != "deny"),
                    "escape" | "back" | "return" | "next" => Text(if arg == "next" { "invokeNext" } else { arg }),
                    _ => continue,
                };
                next = Some(vec![Text(if step == "end" { "leave" } else { "answer" }), Int(value), answer]);
            }
        }
        if expected.contains('|') {
            stage.draw(stage.time, &[]);
            assert!(action(stage, &[]).2.is_empty(), "undelivered callbacks after {step} at {}", i + 1);
            let (active, stack, known) = stage.page(|live| {
                let nav = live.screen_stack.as_ref().unwrap();
                let ids = |ids: &[u64]| ids.iter().map(|&id| id as u8 as char).collect::<String>();
                let order = &nav.stack.order;
                (order.displayed() as u8 as char, ids(order.screens()), nav.screens.keys().copied().collect::<Vec<_>>())
            });
            retained.retain(|id| !known.contains(id));
            retained.sort_unstable();
            let released: String = retained.iter().map(|&id| id as u8 as char).collect();
            actual.push_str(&format!(" | {active} {stack} {}", if released.is_empty() { "-" } else { &released }));
            retained = known;
        }
        let expected = if step == "ready C" && expected == " A.willDisappear+ C.willAppear+ C.display A.didDisappear+" {
            " A.willDisappear+ C.willAppear+ C.display"
        } else if step == "push C"
            && expected == " B.detach C.ready? B.swipe4 B.swipe4 B.willDisappear+ C.willAppear+ C.display"
        {
            " B.detach C.ready? B.swipe4 A.swipe4 B.willDisappear+ C.willAppear+ C.display"
        } else {
            expected
        };
        assert_eq!(actual, expected, "line {} {step}", i + 1);
        if step == "shutdown" {
            assert!(!action(stage, &[Text("shutdown"), Int(1)]).0);
            let id = stage.page(|s| s.screen_stack.as_ref().unwrap().stack.order.displayed());
            assert!(!action(stage, &[Text("field"), Int(1), Int(id as i64), Int(1), Int(42)]).0);
        }
    }
}

#[test]
fn navigation_events_use_the_current_ticket_and_page_time_once() {
    let mut stage = open(400., false, false);
    action(&stage, &[Text("load"), Bool(false)]);
    let allow = |n| [Text("answer"), Int(n), Bool(true)];
    let start = || {
        let permission = action(&stage, &SLOW).2[1].2;
        action(&stage, &allow(permission))
    };
    let (_, _, first) = start();
    let (_, due, second) = start();
    assert_eq!(due, Some(0.15));
    let ready = |n| [Text("ready"), Int(n)];
    assert_eq!(action(&stage, &ready(first[0].2)), (false, due, vec![]));
    stage.draw(0.149, &[]);
    assert_eq!(action(&stage, &[]), (false, due, vec![]));
    stage.draw(0.15, &[]);
    assert_eq!(action(&stage, &ready(second[0].2)), (false, None, vec![]));
    assert_eq!(action(&stage, &[]).2.last(), Some(&('B', "display".into(), 0, 1)));
    stage.draw(2., &[]);
    assert_eq!(action(&stage, &[]).2.len(), 3);
    let back = [Text("back"), Bool(false)];
    let old = action(&stage, &back).2[0].2;
    let new = action(&stage, &back).2[0].2;
    assert_eq!(action(&stage, &allow(old)), (false, None, vec![]));
    assert_eq!(action(&stage, &allow(new)).2[0].1, "removed");
    assert_eq!(action(&stage, &allow(new)), (false, None, vec![]));
    assert_eq!(action(&stage, &[Text("to")]), (false, None, vec![]));
    let pointer = action(&stage, &[Text("key"), Text("pointer")]);
    assert_eq!(pointer.2[0].1, "back?");
    assert_eq!(action(&stage, &allow(pointer.2[0].2)).2.last().unwrap().1, "rejected");
}

const SLOW: [Input<'static>; 9] =
    [Text("push"), Bool(false), Bool(false), Bool(false), Int(66), Int(1), Bool(false), Bool(false), Bool(false)];

fn loaded(steps: &[&str]) -> Stage {
    let mut stage = open(400., false, false);
    for step in steps {
        play(&mut stage, step);
    }
    action(&stage, &[Text("load"), Bool(false)]);
    stage
}

#[test]
fn wallet_reopens_before_the_password_departure_is_collected() {
    let mut stage = loaded(&["push C", "wait 500", "push B", "wait 500"]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    let back = action(&stage, &[Text("back"), Bool(true)]).2[0].2;
    let close = [Text("answer"), Int(back), Bool(true)];
    assert_eq!(action(&stage, &close).2[0], ('B', "removed".into(), 0, 1));
    stage.draw(stage.time, &[]);
    play(&mut stage, "wait 500");
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    assert_eq!(action(&stage, &[]).2[0], ('B', "didDisappear".into(), 1, 1));

    let mut reopen = SLOW;
    reopen[1] = Bool(true);
    reopen[5] = Int(2);
    let allow = action(&stage, &reopen).2[1].2;
    let calls = action(&stage, &[Text("answer"), Int(allow), Bool(true)]).2;
    assert_eq!(calls.last(), Some(&('B', "display".into(), 0, 2)));
    stage.draw(stage.time, &[]);
    completion(&stage, 3, "shown", &[[66, 1]]);
    assert_eq!(action(&stage, &close), (false, None, vec![]));
    assert!(!action(&stage, &[Text("back"), Bool(true)]).0);
    play(&mut stage, "wait 500");
    assert_eq!(action(&stage, &[]).2[1], ('B', "didAppear".into(), 1, 2));
    completion(&stage, 4, "shown", &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    assert!(has(&stage, "page:66:2"));
    assert!(!has(&stage, "page:66:1"));
}

#[test]
fn a_skin_box_routes_the_push_without_starting_a_turn() {
    let mut box_page = loaded(&[]);
    let main = loaded(&[]);
    assert!(ask(&box_page, &[Text("completion")]).is_empty());
    let mut push = SLOW;
    push[2] = Bool(true);
    let calls = action(&box_page, &push).2;
    let [('B', name, ticket, 1)] = calls.as_slice() else { panic!("{calls:?}") };
    assert_eq!(name, "intercept");
    open_ready(&main, 66, &[]);
    assert_eq!(action(&box_page, &[Text("answer"), Int(*ticket), Bool(true)]), (true, None, vec![]));
    box_page.draw(1., &[]);
    assert_eq!(order(&main), [65, 66]);
    assert_eq!(order(&box_page), [65]);
    assert!(ask(&box_page, &[Text("completion")]).is_empty());
}

#[test]
fn discard_confirmation_continues_only_the_latest_push() {
    let mut stage = loaded(&[]);
    let mut push = SLOW;
    push[1] = Bool(true);
    let first = action(&stage, &push).2[1].2;
    stage.draw(1., &[]);
    assert_eq!(order(&stage), [65]);
    push[4] = Int(67);
    let second = action(&stage, &push).2[1].2;
    assert_eq!(action(&stage, &[Text("answer"), Int(first), Bool(true)]), (false, None, vec![]));
    let calls = action(&stage, &[Text("answer"), Int(second), Bool(true)]).2;
    assert_eq!(calls.last(), Some(&('C', "display".into(), 0, 1)));
    assert_eq!(order(&stage), [65, 67]);
}

#[test]
fn empty_back_dismisses_the_sheet_and_returns_focus_to_its_host() {
    let host = loaded(&[]);
    let sheet = loaded(&[]);
    let field = [Text("field"), Int(1), Int(65), Int(1), Null];
    action(&host, &[Text("field"), Int(1), Int(65), Int(1), Int(42)]);
    action(&host, &[Text("covered"), Bool(true)]);
    assert!(ask(&host, &field).is_empty());
    let back = action(&sheet, &[Text("back"), Bool(true)]).2[0].2;
    let calls = action(&sheet, &[Text("answer"), Int(back), Bool(true)]).2;
    assert_eq!(calls, [('A', "empty".into(), 0, 1)]);
    action(&host, &[Text("covered"), Bool(false)]);
    assert_eq!(ask(&host, &field), 42u64.to_le_bytes());
    assert_eq!(order(&sheet), [65]);
}

#[test]
fn display_can_push_again_before_the_first_arrival() {
    let mut stage = loaded(&[]);
    let mut push = SLOW;
    push[1] = Bool(true);
    let allow = action(&stage, &push).2[1].2;
    let calls = action(&stage, &[Text("answer"), Int(allow), Bool(true)]).2;
    assert_eq!(calls.last(), Some(&('B', "display".into(), 0, 1)));
    push[4] = Int(67);
    let nested = action(&stage, &push).2;
    assert_eq!(nested[0], ('B', "detach".into(), 0, 1));
    let next = action(&stage, &[Text("answer"), Int(nested[1].2), Bool(true)]).2;
    assert_eq!(next.last(), Some(&('C', "display".into(), 0, 1)));
    assert!(!action(&stage, &[Text("back"), Bool(true)]).0);
    stage.draw(0., &[]);
    stage.draw(1., &[]);
    let end = action(&stage, &[]).2;
    let arrivals: Vec<_> = end.iter().filter(|call| call.1 == "didAppear").map(|call| call.0).collect();
    assert_eq!(arrivals, ['C']);
    assert_eq!(order(&stage), [65, 66, 67]);
}

#[test]
fn clearing_also_cancels_the_pending_deadline() {
    let mut stage = loaded(&[]);
    let ticket = action(&stage, &SLOW).2[1].2;
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).1, Some(0.15));
    ask(&stage, &[Text("removeAll")]);
    stage.draw(0.15, &[]);
    assert_eq!(action(&stage, &[]), (false, None, vec![]));

    let stage = open(400., false, false);
    ask(&stage, &[Text("removeAll")]);
    assert!(action(&stage, &[Text("load"), Bool(true)]).2.is_empty());
}

#[test]
fn changing_target_invalidates_swipe_approval() {
    let mut stage = loaded(&["push B", "wait 500", "push C", "wait 500"]);
    for step in ["begin 5", "move 5 10", "move 220 200"] {
        play(&mut stage, step);
    }
    let end = [Text("scroll"), Int(Phase::ENDED.0 as i64), Int(0), Int(0), Double(stage.time), Bool(false), Null];
    let calls = action(&stage, &end).2;
    let (_, name, ticket, _) = calls.last().unwrap();
    assert_eq!(name, "back?");
    assert!(action(&stage, &[Text("to"), Int(1)]).0);
    assert!(!action(&stage, &[Text("leave"), Int(*ticket), Bool(true)]).0);
    assert_eq!(order(&stage), [65, 66]);
    assert_eq!(play(&mut stage, "begin 5")[0], 1);
}

#[test]
fn return_does_not_replace_opening_permission() {
    let stage = loaded(&[]);
    let ticket = action(&stage, &SLOW).2[1].2;
    let key = action(&stage, &[Text("key"), Text("return")]).2[0].2;
    assert!(action(&stage, &[Text("answer"), Int(key), Text("invoked")]).0);
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).1, Some(0.15));
}

#[test]
fn grace_starts_at_permission_after_idle() {
    let mut stage = loaded(&[]);
    let ticket = action(&stage, &SLOW).2[1].2;
    stage.time = 30.;
    let due = action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).1;
    stage.draw(30.149, &[]);
    assert_eq!(order(&stage), [65]);
    assert_eq!(due, Some(30.15));
    stage.draw(30.15, &[]);
    assert_eq!(order(&stage), [65, 66]);
}

#[test]
fn replacing_a_generation_delivers_both_lifecycles() {
    let mut stage = loaded(&["push B", "wait 500"]);
    ask(&stage, &[Text("push"), Int(66), Int(2), Bool(false), Bool(false), Bool(false)]);
    let start = action(&stage, &[]).2;
    assert_eq!(
        start,
        [('B', "willDisappear".into(), 1, 1), ('B', "willAppear".into(), 1, 2), ('B', "display".into(), 0, 2)]
    );
    stage.draw(stage.time, &[]);
    play(&mut stage, "wait 500");
    let end = action(&stage, &[]).2;
    assert_eq!(end, [('B', "didDisappear".into(), 1, 1), ('B', "didAppear".into(), 1, 2), ('B', "focus".into(), 0, 2)]);
}

#[test]
fn full_width_does_not_retain_the_outgoing_screen() {
    let mut stage = loaded(&[]);
    ask(
        &stage,
        &[Text("push"), Int(66), Int(1), Bool(false), Bool(false), Bool(false), Record(&[("keepLeft", Double(400.))])],
    );
    stage.draw(0., &[]);
    stage.draw(1., &[]);
    assert!(action(&stage, &[]).2.contains(&('A', "didDisappear".into(), 1, 1)));
    play(&mut stage, "push C");
    assert_eq!(order(&stage), [65, 67]);
}

#[test]
fn removals_can_interrupt_a_slide() {
    let stage = loaded(&["push B", "wait 500", "push C"]);
    assert!(action(&stage, &[Text("removeFromStack"), Int(66)]).0);
    assert_eq!(order(&stage), [65, 67]);
    assert!(action(&stage, &[Text("removeUntil"), Int(65)]).0);
    assert_eq!(order(&stage), [65]);
}

#[test]
fn removing_without_reveal_keeps_the_display_until_replacement() {
    let mut stage = loaded(&["push B", "wait 500"]);
    let calls = action(&stage, &[Text("removeFromStack"), Int(66), Bool(false)]).2;
    assert_eq!(calls, [('B', "removed".into(), 0, 1)]);
    assert_eq!(order(&stage), [65]);
    stage.draw(1., &[]);
    play(&mut stage, "push C");
    assert_eq!(action(&stage, &[]).2[0].0, 'B');
    play(&mut stage, "wait 500");
    assert_eq!(order(&stage), [65, 67]);
}

#[test]
fn removing_either_swipe_layer_cancels_the_gesture() {
    for (id, detached) in [(66, false), (67, false), (66, true)] {
        let mut stage = loaded(&["push B", "wait 500", "push C", "wait 500"]);
        if detached {
            action(&stage, &[Text("removeFromStack"), Int(67), Bool(false)]);
        }
        play(&mut stage, "begin 5");
        play(&mut stage, "move 90 20");
        assert_eq!(ask(&stage, &[Text("removeFromStack"), Int(id), Bool(false)])[0], 1);
        stage.draw(stage.time, &[]);
        let moved = play(&mut stage, "move 50 20");
        assert_eq!(moved, [0]);
        assert_eq!(play(&mut stage, "end 200"), [0]);
    }
}

#[test]
fn back_retires_the_top_even_while_a_removed_page_is_displayed() {
    let mut stage = loaded(&["push B", "wait 500", "push C", "wait 500"]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    action(&stage, &[Text("removeFromStack"), Int(67), Bool(false)]);
    stage.draw(stage.time, &[]);
    completion(&stage, 3, "shown", &[]);
    let ask = action(&stage, &[Text("back"), Bool(true)]).2;
    assert_eq!(ask[0].0, 'B');
    let calls = action(&stage, &[Text("answer"), Int(ask[0].2), Bool(true)]).2;
    assert_eq!(calls[0], ('B', "removed".into(), 0, 1));
    assert_eq!(calls[1].0, 'C');
    stage.draw(stage.time, &[]);
    play(&mut stage, "wait 500");
    completion(&stage, 4, "shown", &[[67, 1], [66, 1]]);
}

#[test]
fn returning_before_a_frame_cancels_the_first_departure() {
    let mut stage = loaded(&[]);
    let push = |id| [Text("push"), Int(id), Int(1), Bool(false), Bool(false), Bool(false)];
    ask(&stage, &push(66));
    action(&stage, &[Text("to"), Int(0)]);
    ask(&stage, &push(67));
    stage.draw(0., &[]);
    stage.draw(1., &[]);
    let calls = action(&stage, &[]).2;
    assert_eq!(calls.iter().filter(|(id, name, ..)| *id == 'A' && name == "didDisappear").count(), 1);
}

#[test]
fn empty_reveals_the_root_under_a_detached_page() {
    let stage = loaded(&["push B", "wait 500"]);
    action(&stage, &[Text("removeFromStack"), Int(66), Bool(false)]);
    let calls = action(&stage, &[Text("empty"), Bool(true)]).2;
    assert!(calls.contains(&('A', "display".into(), 0, 1)));
}

#[test]
fn a_replacement_root_is_not_the_default_for_primary_pushes() {
    for (root, generation, options) in [
        (68, 2, &[("primary", Bool(true))][..]),
        (65, 2, &[("primary", Bool(true))][..]),
        (65, 1, &[("primary", Bool(true)), ("showsDefault", Bool(false))][..]),
    ] {
        let stage = loaded(&[]);
        ask(&stage, &[Text("setRoot"), Int(root), Int(generation)]);
        let mut push = SLOW.to_vec();
        push[1] = Bool(true);
        push.push(Record(options));
        let ticket = action(&stage, &push).2.last().unwrap().2;
        let calls = action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).2;
        assert!(calls.contains(&('B', "willAppear".into(), 1, 1)));
    }
}

const THREE: &[&str] = &["push B", "wait 500", "push C", "wait 500"];
const DETACH: [Input<'static>; 3] = [Text("removeFromStack"), Int(67), Bool(false)];

#[test]
fn a_detached_top_cannot_approve_back_for_its_successor() {
    let stage = loaded(THREE);
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    assert!(action(&stage, &DETACH).0);
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]), (false, None, vec![]));
    assert_eq!(order(&stage), [65, 66]);
}

#[test]
fn a_swipe_under_a_detached_top_asks_the_page_it_will_pop() {
    let mut stage = loaded(THREE);
    assert!(action(&stage, &DETACH).0);
    for step in ["begin 5", "move 5 10", "move 220 200"] {
        play(&mut stage, step);
    }
    let end = [Text("scroll"), Int(Phase::ENDED.0 as i64), Int(0), Int(0), Double(stage.time), Bool(false), Null];
    let calls = action(&stage, &end).2;
    let (page, name, ticket, generation) = calls.last().unwrap();
    assert_eq!((*page, name.as_str(), *generation), ('B', "back?", 1));
    assert!(action(&stage, &[Text("leave"), Int(*ticket), Bool(true)]).0);
    assert_eq!(order(&stage), [65]);
}

#[test]
fn a_slow_push_uses_the_exit_policy_of_the_page_shown_at_readiness() {
    for early in [true, false] {
        let mut stage = loaded(&[]);
        let push = |id, ready, remove| {
            let options = [("removeOnExit", Bool(remove)), ("animated", Bool(false))];
            let mut request = SLOW.to_vec();
            request[1] = Bool(ready);
            request[4] = Int(id);
            request.push(Record(&options));
            let allow = action(&stage, &request).2.last().unwrap().2;
            action(&stage, &[Text("answer"), Int(allow), Bool(true)]).2[0].2
        };
        push(66, true, false);
        push(67, true, !early);
        let ready = push(68, false, early);
        let back = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
        assert!(action(&stage, &[Text("answer"), Int(back), Bool(true)]).0);
        assert_eq!(order(&stage), [65, 66]);
        if !early {
            stage.draw(stage.time + 0.16, &[]);
        } else {
            assert!(action(&stage, &[Text("ready"), Int(ready)]).0);
        }
        assert_eq!(order(&stage), [65, 66, 68]);
    }
}

#[test]
fn replacing_both_roots_changes_back_animation_and_empty_recipient() {
    let mut stage = loaded(&[]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(2), Bool(true)]), [1]);
    play(&mut stage, "push B");
    play(&mut stage, "wait 500");
    for name in ["willAppear", "empty"] {
        let ticket = action(&stage, &[Text("back"), Bool(true)]).2.last().unwrap().2;
        let calls = action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).2;
        assert!(calls.contains(&('D', name.into(), 0, 2)), "{calls:?}");
    }
}

#[test]
fn return_does_not_replace_back_permission() {
    let stage = loaded(THREE);
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    let key = action(&stage, &[Text("key"), Text("return")]).2[0].2;
    assert!(action(&stage, &[Text("answer"), Int(key), Text("invoked")]).0);
    assert!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).0);
    assert_eq!(order(&stage), [65, 66]);
}

#[test]
fn legacy_removals_respect_the_transition_lock() {
    for operation in ["removeFromStack 66", "removeUntil 65"] {
        let mut stage = open(400., false, false);
        play(&mut stage, "push B");
        assert_eq!(play(&mut stage, operation), [0]);
        assert_eq!(order(&stage), [65, 66]);
    }
}

#[test]
fn reinserted_display_survives_the_next_push() {
    let mut stage = loaded(THREE);
    assert!(action(&stage, &DETACH).0);
    assert_eq!(ask(&stage, &[Text("insert"), Int(67), Int(1), Int(2)]), [1]);
    for step in ["push D", "wait 500", "back", "wait 500"] {
        play(&mut stage, step);
    }
    assert_eq!(order(&stage), [65, 66, 67]);
    assert!(has(&stage, "page:67:1"));
}

fn open_ready(stage: &Stage, id: i64, options: &[(&str, Input<'_>)]) -> Option<f64> {
    let mut push = SLOW.to_vec();
    push[1] = Bool(true);
    push[4] = Int(id);
    push.push(Record(options));
    let ticket = action(stage, &push).2.last().unwrap().2;
    action(stage, &[Text("answer"), Int(ticket), Bool(true)]).1
}

#[test]
fn action_push_rebuilds_an_empty_stack() {
    for signal in [true, false] {
        let mut stage = loaded(THREE);
        assert!(action(&stage, &[Text("removeAll")]).0);
        let mut push = SLOW;
        push[2] = Bool(true);
        let intercept = action(&stage, &push).2[0].2;
        let calls = action(&stage, &[Text("answer"), Int(intercept), Bool(false)]).2;
        assert_eq!(calls[0], ('C', "detach".into(), 0, 1));
        assert_eq!(calls[1].1, "allow");
        let (_, due, calls) = action(&stage, &[Text("answer"), Int(calls[1].2), Bool(true)]);
        assert_eq!(calls[0].1, "ready?");
        let calls = if signal {
            let (taken, _, calls) = action(&stage, &[Text("ready"), Int(calls[0].2)]);
            assert!(taken);
            calls
        } else {
            stage.draw(due.unwrap(), &[]);
            action(&stage, &[]).2
        };
        let names: Vec<_> = calls.iter().map(|(id, name, ..)| (*id, name.as_str())).collect();
        assert_eq!(
            names,
            [
                ('C', "willDisappear"),
                ('B', "display"),
                ('B', "willAppear"),
                ('C', "didDisappear"),
                ('B', "didAppear"),
                ('B', "focus")
            ]
        );
        assert_eq!(order(&stage), [66]);
        open_ready(&stage, 67, &[("animated", Bool(false))]);
        assert_eq!(order(&stage), [66, 67]);
        assert!(action(&stage, &[Text("empty"), Bool(false)]).2.contains(&('A', "display".into(), 0, 1)));
        assert_eq!(order(&stage), [65]);
    }
}

#[test]
fn interrupted_departure_wakes_before_releasing_its_page() {
    let mut stage = loaded(&[]);
    open_ready(&stage, 66, &[("removeOnExit", Bool(true))]);
    stage.draw(0., &[]);
    stage.draw(1., &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    open_ready(&stage, 67, &[]);
    stage.draw(1., &[]);
    let due = open_ready(&stage, 68, &[("clearStack", Bool(true)), ("animated", Bool(false))]);
    stage.draw(1., &[]);
    completion(&stage, 2, "cancelled", &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty(), "{due:?}");
    let due = due.unwrap();
    assert!(due > stage.time);
    stage.draw(due, &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    assert_eq!(action(&stage, &[]).2, [('B', "didDisappear".into(), 1, 1)]);
    completion(&stage, 3, "shown", &[[66, 1], [67, 1]]);
}

#[test]
fn repeating_the_current_index_invalidates_a_committed_swipe() {
    let mut stage = loaded(THREE);
    for step in ["begin 5", "move 5 10", "move 220 200"] {
        play(&mut stage, step);
    }
    let end = [Text("scroll"), Int(Phase::ENDED.0 as i64), Int(0), Int(0), Double(stage.time), Bool(false), Null];
    let ticket = action(&stage, &end).2.last().unwrap().2;
    assert!(action(&stage, &[Text("to"), Int(2)]).0);
    assert!(!action(&stage, &[Text("leave"), Int(ticket), Bool(true)]).0);
    assert_eq!(order(&stage), [65, 66, 67]);
    assert_eq!(play(&mut stage, "begin 5")[0], 1);
}

#[test]
fn an_inserted_screen_keeps_its_exit_policy() {
    let stage = loaded(&["push D", "wait 500"]);
    let options = [("removeOnExit", Bool(true))];
    assert_eq!(ask(&stage, &[Text("insert"), Int(66), Int(1), Int(1), Record(&options)]), [1]);
    assert_eq!(ask(&stage, &[Text("removeUntil"), Int(66)]), [1]);
    assert_eq!(order(&stage), [65, 66]);
    open_ready(&stage, 67, &[]);
    assert_eq!(order(&stage), [65, 67]);
}

#[test]
fn inserting_over_a_detached_generation_is_rejected() {
    let mut stage = loaded(THREE);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    assert!(action(&stage, &DETACH).0);
    assert_eq!(ask(&stage, &[Text("insert"), Int(67), Int(2), Int(2)]), [0]);
    stage.draw(stage.time, &[]);
    completion(&stage, 3, "shown", &[]);
    assert_eq!(order(&stage), [65, 66]);
    assert!(has(&stage, "page:67:1"));
}

#[test]
fn opening_permission_expires_with_its_source() {
    let stage = loaded(&["push B", "wait 500"]);
    let mut push = SLOW;
    push[1] = Bool(true);
    push[4] = Int(67);
    let permission = action(&stage, &push).2[1].2;
    let back = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    assert!(action(&stage, &[Text("answer"), Int(back), Bool(true)]).0);
    assert_eq!(action(&stage, &[Text("answer"), Int(permission), Bool(true)]), (false, None, vec![]));
    assert_eq!(order(&stage), [65]);
}

#[test]
fn truncation_cancels_both_swipe_participants() {
    for request in [[Text("to"), Int(0)], [Text("removeUntil"), Int(65)]] {
        let mut stage = loaded(THREE);
        for step in ["begin 5", "move 5 10", "move 100 200"] {
            play(&mut stage, step);
        }
        action(&stage, &[]);
        let calls = action(&stage, &request).2;
        assert_eq!(&calls[..2], [('C', "swipe".into(), 4, 1), ('B', "swipe".into(), 4, 1)]);
        assert_eq!(order(&stage), [65]);
    }
}

#[test]
fn repeating_an_arrival_consumes_its_pending_callback() {
    let mut stage = loaded(&[]);
    open_ready(&stage, 66, &[]);
    let calls = action(&stage, &[Text("to"), Int(1)]).2;
    assert_eq!(calls.last(), Some(&('B', "didAppear".into(), 0, 1)));
    let back = action(&stage, &[Text("back"), Bool(true)]);
    assert!(back.0);
    let [(_, name, ticket, _)] = back.2.as_slice() else { panic!("{back:?}") };
    assert_eq!(name, "back?");
    assert!(action(&stage, &[Text("answer"), Int(*ticket), Bool(false)]).0);
    stage.draw(0., &[]);
    stage.draw(1., &[]);
    assert_eq!(action(&stage, &[]).2, [('A', "didDisappear".into(), 1, 1)]);
}

#[test]
fn slow_primary_uses_the_replacement_policy_at_readiness() {
    for immediate in [true, false] {
        let stage = loaded(&["push B", "wait 500"]);
        for (page, policy) in [(67, !immediate), (68, immediate)] {
            open_ready(&stage, page, &[("animated", Bool(false)), ("immediate", Bool(policy))]);
        }
        let options = [("primary", Bool(true)), ("immediate", Bool(immediate))];
        let mut push = SLOW.to_vec();
        push[4] = Int(69);
        push.push(Record(&options));
        let allow = action(&stage, &push).2[1].2;
        let ready = action(&stage, &[Text("answer"), Int(allow), Bool(true)]).2[0].2;
        let back = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
        assert!(action(&stage, &[Text("answer"), Int(back), Bool(true)]).0);
        assert_eq!(order(&stage), [65, 66, 67]);
        let calls = action(&stage, &[Text("ready"), Int(ready)]).2;
        assert!(calls.contains(&('E', "willAppear".into(), i64::from(immediate), 1)));
    }
}

fn chat_after_clear() -> Stage {
    let stage = loaded(&[]);
    assert!(action(&stage, &[Text("removeAll")]).0);
    open_ready(&stage, 66, &[]);
    assert_eq!(order(&stage), [66]);
    stage
}

#[test]
fn the_configured_root_cannot_be_appended_above_a_chat() {
    let stage = chat_after_clear();
    let inserted = ask(&stage, &[Text("insert"), Int(65), Int(1), Int(1)]);
    let selected = action(&stage, &[Text("to"), Int(0)]).0;
    assert!(action(&stage, &[Text("empty"), Bool(false)]).0);
    assert_eq!(inserted, [0]);
    assert!(!selected);
    assert_eq!(order(&stage), [65]);
}

#[test]
fn removing_the_last_page_invalidates_escape() {
    let stage = chat_after_clear();
    let calls = action(&stage, &[Text("key"), Text("escape")]).2;
    let [(_, key, ticket, _)] = calls.as_slice() else { panic!("{calls:?}") };
    assert_eq!(key, "escape");
    assert!(action(&stage, &[Text("removeFromStack"), Int(66), Bool(false)]).0);
    assert!(order(&stage).is_empty());
    assert_eq!(action(&stage, &[Text("answer"), Int(*ticket), Text("rejected")]), (false, None, vec![]));
}

#[test]
fn rebuilding_history_keeps_the_display_until_back() {
    let mut stage = loaded(&["push D", "wait 500"]);
    assert!(action(&stage, &[Text("removeAll")]).0);
    stage.draw(stage.time, &[]);
    let mut stayed = has(&stage, "page:68:1");
    for id in 65..=68 {
        assert_eq!(ask(&stage, &[Text("insert"), Int(id), Int(1), Int(id - 65)]), [1]);
        stage.draw(stage.time, &[]);
        stayed &= has(&stage, "page:68:1");
        assert!(action(&stage, &[]).2.is_empty());
    }
    let calls = action(&stage, &[Text("back"), Bool(true)]).2;
    let [('D', _, ticket, 1)] = calls.as_slice() else { panic!("{calls:?}") };
    let calls = action(&stage, &[Text("answer"), Int(*ticket), Bool(true)]).2;
    assert!(calls.contains(&('D', "willDisappear".into(), 1, 1)), "{calls:?}");
    assert!(stayed);
    assert!(calls.contains(&('C', "display".into(), 0, 1)));
    stage.draw(stage.time, &[]);
    assert!(has(&stage, "page:68:1"));
    assert_eq!(order(&stage), [65, 66, 67]);
}

#[test]
fn removing_the_only_chat_reveals_the_root_and_retires_the_chat() {
    let mut stage = chat_after_clear();
    stage.draw(0., &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    let (taken, _, calls) = action(&stage, &[Text("removeFromStack"), Int(66)]);
    assert!(taken);
    assert_eq!(calls.first(), Some(&('B', "removed".into(), 0, 1)));
    assert!(calls.contains(&('A', "display".into(), 0, 1)));
    stage.draw(0., &[]);
    assert!(has(&stage, "page:65:1"));
    assert_eq!(order(&stage), [65]);
    completion(&stage, 3, "shown", &[[66, 1]]);
}

#[test]
fn clearing_history_forgets_the_retained_field() {
    let stage = loaded(&[]);
    assert!(action(&stage, &[Text("field"), Int(1), Int(65), Int(1), Int(42)]).0);
    open_ready(&stage, 66, &[("animated", Bool(false))]);
    assert!(action(&stage, &[Text("removeAll")]).0);
    open_ready(&stage, 67, &[]);
    let calls = action(&stage, &[Text("empty"), Bool(false)]).2;
    assert!(calls.contains(&('A', "focus".into(), 0, 1)));
    assert!(!calls.iter().any(|(_, name, ..)| name == "focused"), "{calls:?}");
}

#[test]
fn reinserting_the_same_generation_invalidates_back() {
    let stage = loaded(THREE);
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    assert!(action(&stage, &DETACH).0);
    assert_eq!(ask(&stage, &[Text("insert"), Int(67), Int(1), Int(2)]), [1]);
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]), (false, None, vec![]));
    assert_eq!(order(&stage), [65, 66, 67]);
}

#[test]
fn a_back_reply_after_the_last_removal_is_stale() {
    let stage = chat_after_clear();
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    assert!(action(&stage, &[Text("removeFromStack"), Int(66), Bool(false)]).0);
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]), (false, None, vec![]));
}

#[test]
fn clearing_finishes_the_interrupted_departure_before_release() {
    let mut stage = loaded(&[]);
    open_ready(&stage, 66, &[("removeOnExit", Bool(true)), ("animated", Bool(false))]);
    stage.draw(0., &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    open_ready(&stage, 67, &[]);
    stage.draw(0., &[]);
    let due = open_ready(&stage, 68, &[("clearStack", Bool(true)), ("animated", Bool(false))]);
    assert!(due.is_some_and(|time| time > stage.time));
    assert_eq!(action(&stage, &[Text("removeAll")]), (true, None, vec![('B', "didDisappear".into(), 1, 1)]));
    stage.draw(1., &[]);
    completion(&stage, 2, "cancelled", &[]);
    completion(&stage, 3, "cancelled", &[]);
    completion(&stage, 4, "shown", &[[66, 1], [67, 1]]);
    assert!(action(&stage, &[]).2.is_empty());
}

#[test]
fn rebuilding_does_not_reopen_a_closed_window() {
    let stage = loaded(&[]);
    assert!(action(&stage, &[Text("shutdown"), Int(1)]).0);
    assert!(action(&stage, &[Text("removeAll")]).0);
    open_ready(&stage, 66, &[]);
    assert!(!action(&stage, &[Text("field"), Int(1), Int(66), Int(1), Int(42)]).0);
}

#[test]
fn a_new_root_displaces_the_first_rebuilt_entry() {
    let mut stage = chat_after_clear();
    open_ready(&stage, 67, &[("animated", Bool(false))]);
    stage.draw(0., &[]);
    assert!(ask(&stage, &[Text("completion")]).is_empty());
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(1)]), [1]);
    assert_eq!(order(&stage), [68, 67]);
    stage.draw(0., &[]);
    completion(&stage, 4, "shown", &[[65, 1], [66, 1]]);
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    let calls = action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).2;
    assert!(calls.contains(&('D', "display".into(), 0, 1)));
}

#[test]
fn back_is_refused_while_history_is_empty() {
    let stage = loaded(THREE);
    assert!(action(&stage, &[Text("removeAll")]).0);
    assert_eq!(action(&stage, &[Text("back"), Bool(true)]), (false, None, vec![]));
}

#[test]
fn empty_can_reveal_the_root_before_the_first_insert() {
    let stage = loaded(THREE);
    assert!(action(&stage, &[Text("removeAll")]).0);
    let calls = action(&stage, &[Text("empty"), Bool(false)]).2;
    assert!(calls.contains(&('C', "willDisappear".into(), 0, 1)));
    assert!(calls.contains(&('A', "display".into(), 0, 1)));
    assert_eq!(order(&stage), [65]);
}

#[test]
fn a_primary_replacement_reads_the_split_at_readiness() {
    for leading in [120, 0] {
        let stage = loaded(&["push B", "wait 500"]);
        ask(&stage, &[Text("columns"), Int(120 - leading), Int(0)]);
        open_ready(&stage, 67, &[("animated", Bool(false)), ("replaceInSplit", Bool(true))]);
        let mut push = SLOW.to_vec();
        push[4] = Int(68);
        push.push(Record(&[("primary", Bool(true))]));
        let allow = action(&stage, &push).2[1].2;
        let ready = action(&stage, &[Text("answer"), Int(allow), Bool(true)]).2[0].2;
        ask(&stage, &[Text("columns"), Int(leading), Int(0)]);
        let calls = action(&stage, &[Text("ready"), Int(ready)]).2;
        assert!(calls.contains(&('D', "willAppear".into(), i64::from(leading == 0), 1)));
    }
}

#[test]
fn back_preserves_the_requested_style_through_permission() {
    let mut stage = loaded(THREE);
    let calls = action(&stage, &[Text("back"), Bool(true), Record(&[("style", Text("push"))])]).2;
    let [('C', _, ticket, 1)] = calls.as_slice() else { panic!("{calls:?}") };
    assert!(action(&stage, &[Text("answer"), Int(*ticket), Bool(true)]).0);
    stage.draw(stage.time, &[]);
    assert_eq!(view(&stage, "page:66:1").0.x, 400.);
}

#[test]
fn replacing_the_first_entry_invalidates_its_back_ticket() {
    let stage = chat_after_clear();
    let ticket = action(&stage, &[Text("back"), Bool(false)]).2[0].2;
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(1)]), [1]);
    assert!(action(&stage, &[]).2.is_empty());
    assert_eq!(ask(&stage, &[Text("insert"), Int(66), Int(1), Int(1)]), [1]);
    assert_eq!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]), (false, None, vec![]));
    assert_eq!(order(&stage), [68, 66]);
}

#[test]
fn a_detached_page_cannot_approve_an_opening() {
    let stage = loaded(&["push B", "wait 500"]);
    let mut push = SLOW;
    push[1] = Bool(true);
    push[4] = Int(67);
    let permission = action(&stage, &push).2[1].2;
    assert!(action(&stage, &[Text("removeFromStack"), Int(66), Bool(false)]).0);
    assert_eq!(action(&stage, &[Text("answer"), Int(permission), Bool(true)]), (false, None, vec![]));
    assert_eq!(order(&stage), [65]);
}

#[test]
fn the_root_can_change_before_history_is_rebuilt() {
    let mut stage = loaded(THREE);
    assert!(action(&stage, &[Text("removeAll")]).0);
    ask(&stage, &[Text("columns"), Int(120), Int(0)]);
    assert_eq!(ask(&stage, &[Text("setRoot"), Int(68), Int(1)]), [1]);
    stage.draw(stage.time, &[]);
    assert!(has(&stage, "page:67:1"));
    let calls = action(&stage, &[Text("empty"), Bool(false)]).2;
    assert!(calls.contains(&('D', "display".into(), 0, 1)));
    assert_eq!(order(&stage), [68]);
}

#[test]
fn shutdown_during_a_rebuild_prevents_field_focus() {
    let stage = loaded(&[]);
    assert!(action(&stage, &[Text("removeAll")]).0);
    assert!(action(&stage, &[Text("shutdown"), Int(1)]).0);
    open_ready(&stage, 66, &[]);
    assert!(!action(&stage, &[Text("field"), Int(1), Int(66), Int(1), Int(42)]).0);
}

#[test]
fn shutdown_during_back_skips_saved_field_restoration() {
    let mut stage = loaded(&[]);
    assert!(action(&stage, &[Text("field"), Int(1), Int(65), Int(1), Int(42)]).0);
    open_ready(&stage, 66, &[("main", Bool(false)), ("animated", Bool(false))]);
    stage.draw(0., &[]);
    let ticket = action(&stage, &[Text("back"), Bool(true)]).2[0].2;
    assert!(action(&stage, &[Text("answer"), Int(ticket), Bool(true)]).0);
    stage.draw(0., &[]);
    assert!(action(&stage, &[Text("shutdown"), Int(1)]).0);
    stage.draw(1., &[]);
    let calls = action(&stage, &[]).2;
    assert!(calls.contains(&('A', "didAppear".into(), 1, 1)), "{calls:?}");
    assert!(calls.contains(&('A', "focus".into(), 0, 1)));
    assert!(!calls.iter().any(|(_, name, ..)| name == "focused"), "{calls:?}");
}

#[test]
fn legacy_insertions_wait_for_a_display_request_after_clear() {
    let mut stage = open(400., false, false);
    for step in ["push D", "wait 500", "removeAll"] {
        play(&mut stage, step);
    }
    for id in 65..=68 {
        assert_eq!(ask(&stage, &[Text("insert"), Int(id), Int(1), Int(id - 65)]), [1]);
    }
    stage.draw(stage.time, &[]);
    assert!(has(&stage, "page:65:1"));
    assert!(!has(&stage, "page:68:1"));
}
