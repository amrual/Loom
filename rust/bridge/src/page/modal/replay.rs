use super::super::{motion_tests::compiled, stage::Stage};
use super::*;
use Input::Double;

const LAYOUT: &str = include_str!("../../../../compiler/plans/ModalLayout.loom");

fn open() -> Stage {
    Stage::ready(LAYOUT)
}

fn ask<T>(page: &Stage, args: &[Input<'_>], read: impl FnOnce(Input<'_>) -> T) -> T {
    let answer = page.ask(&[&[Text("modal")][..], args].concat());
    let bytes = [b"LPI1".as_slice(), &answer].concat();
    loom_runtime::session::packet::page(&bytes, read).unwrap()
}

fn field<'a>(input: Input<'a>, name: &str) -> Input<'a> {
    let Record(fields) = input else { panic!("{input:?}") };
    fields.iter().find(|f| f.0 == name).map_or(Null, |f| f.1)
}

fn send(page: &Stage, args: &[Input<'_>]) {
    ask(page, args, |_| ());
}

const ROOT: [Input<'static>; 4] = [
    List(&[Int(0), Int(0), Int(420), Int(310)]),
    Int(5),
    Bool(false),
    List(&[Int(0), Int(0), Int(80), Int(60)]),
];
const POLICY: [Input<'static>; 4] = [Bool(true), Bool(false), Bool(false), Bool(false)];
const NORMAL: [Input<'static>; 6] =
    [Bool(true), Bool(true), Bool(false), Bool(false), Bool(true), Bool(false)];
const STILL: [Input<'static>; 5] = [Bool(false); 5];
const BUTTON: [Input<'static>; 5] = [Bool(true), Bool(true), Bool(false), Bool(false), Bool(false)];

fn ready<'a>(page: &Stage, id: Input<'a>, source: Input<'a>, focus: Input<'a>) -> [Input<'a>; 7] {
    send(page, &[Text("present"), id, Text("bottom"), Bool(false), Null]);
    [Text("ready"), id, source, focus, Null, ROOT[0], ROOT[1]]
}

fn register(page: &Stage, id: Input<'_>, parent: i64) {
    bind(page, id, parent, &[], 3, &NORMAL, &STILL);
}

fn bind(
    page: &Stage,
    id: Input<'_>,
    parent: i64,
    windows: &[Input<'_>],
    priority: i64,
    traits: &[Input<'_>],
    animation: &[Input<'_>],
) {
    let args = [
        Text("open"),
        id,
        Int(parent),
        List(windows),
        Int(priority),
        List(traits),
        List(&ROOT),
        Bool(false),
        Double(0.3),
        List(animation),
    ];
    ask(page, &args, |result| {
        let rect = list(field(result, "rect")).unwrap();
        assert_eq!(number(rect[2]), Some(410.));
    });
}

const A: Input<'static> = List(&[Int(11), Int(7), Int(2)]);
const B: Input<'static> = List(&[Int(11), Int(20), Int(1)]);

fn dismiss(page: &Stage, id: Input<'_>) {
    send(page, &[Text("close"), id, Bool(true), Bool(false), Bool(false)]);
}

#[test]
fn modal_window_replies_keep_preview_input_and_full_screen_placement() {
    let page = open();
    let mut traits = [Bool(true), Bool(false), Bool(false), Bool(false), Null, Bool(false)];
    let mut root = ROOT;
    root[2] = Bool(true);
    for id in [A, B] {
        let below = target(id) == target(B);
        traits[5] = Bool(below);
        let args = [
            Text("open"),
            id,
            Int(0),
            List(&[]),
            Int(0),
            List(&traits),
            List(&root),
            Bool(false),
            Int(0),
            List(&STILL),
        ];
        ask(&page, &args, |reply| {
            assert!(matches!(field(reply, "preview"), Bool(b) if b != below));
            assert!(matches!(field(reply, "blocks"), Bool(b) if b == below));
            assert_eq!(number(list(field(reply, "initial")).unwrap()[2]), Some(420.));
            assert_eq!(number(list(field(reply, "rect")).unwrap()[2]), Some(410.));
        });
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert_eq!(target(field(r, "escape")), target(id));
            assert_eq!(target(field(r, "enter")), target(B).filter(|_| below));
        });
    }
}

#[test]
fn a_page_names_the_facts_of_its_sheet_and_missing_facts_are_ordinary() {
    let page = open();
    let opened = |id, facts| {
        let args =
            [Text("sheet"), id, Int(0), facts, Bool(false), ROOT[0], ROOT[1], Bool(false), Bool(false)];
        ask(&page, &args, |r| {
            let Text(motion) = field(r, "motion") else { panic!("{r:?}") };
            let yes = ["animated", "focus", "escape", "enter", "anyKey", "pointer", "preview"]
                .map(|name| matches!(field(r, name), Bool(true) | Record(_)));
            (motion.to_owned(), yes, number(list(field(r, "rect")).unwrap()[2]))
        })
    };
    let ordinary = ("bottom".to_owned(), [true, true, true, true, true, false, false], Some(410.));
    assert_eq!(opened(A, Null), ordinary);
    assert_eq!(opened(B, Record(&[("motion", Text("alpha")), ("focus", Bool(false))])), (
        "alpha".to_owned(),
        [true, false, true, true, true, false, false],
        Some(410.)
    ));
    let quiet = [("animated", Bool(false)), ("keys", Bool(false)), ("focus", Null)];
    let third = List(&[Int(11), Int(30), Int(1)]);
    assert_eq!(opened(third, Record(&quiet)).1, [false, false, true, false, false, false, true]);
    let keys = |escape, enter| {
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert_eq!(target(field(r, "escape")), target(escape));
            assert_eq!(target(field(r, "enter")), target(enter));
        });
    };
    keys(third, B);
    dismiss(&page, third);
    keys(B, B);
    dismiss(&page, B);
    keys(A, A);
    let wrong = [("motion", Int(3)), ("keys", Text("no")), ("focus", Int(1)), ("priority", Bool(true))];
    let fourth = List(&[Int(11), Int(40), Int(1)]);
    assert_eq!(opened(fourth, Record(&wrong)), ordinary);
    keys(fourth, fourth);
    let [urgent, later] = [50, 60].map(|owner| [Int(11), Int(owner), Int(1)]);
    opened(List(&urgent), Record(&[("priority", Int(9))]));
    opened(List(&later), Null);
    keys(List(&urgent), List(&urgent));
}

#[test]
fn every_entrance_gives_the_page_its_own_steps() {
    let source = [4., 6., 60., 90.];
    let from = source.map(Double);
    let bounds = [0, 0, 800, 600].map(Int);
    let target = [250, 200, 300, 200].map(Int);
    let entrances: &[(Input<'_>, &[&str])] = &[
        (Null, &["opacity", "position"]),
        (Text("bottom"), &["opacity", "position"]),
        (Text("scale"), &["opacity", "spring"]),
        (Text("rect"), &["opacity", "position", "scaleX", "scaleY"]),
        (Text("none"), &["opacity"]),
        (Text("alpha"), &[]),
        (Text("background"), &[]),
    ];
    for &(motion, expected) in entrances {
        let page = open();
        let facts = [("motion", motion), ("from", List(&from))];
        let sheet = [Text("sheet"), A, Int(0), Record(&facts), Bool(false), List(&bounds), Int(0), Bool(false), Bool(false)];
        ask(&page, &sheet, |opening| {
            let kind = field(opening, "motion");
            let ordinary = ask(&page, &[Text("present"), A, kind, Bool(false), Null], |reply| {
                matches!(field(reply, "ordinary"), Bool(true))
            });
            let args = [kind, Bool(false), Bool(ordinary), Bool(false), field(opening, "from"), List(&target), Null];
            page.page(|live| {
                let answer = plan(&mut live.page, "enterSheet", &args).unwrap();
                let values = live.page.session().values();
                let Value::List(steps) = values.lookup(answer, "body").unwrap() else { panic!() };
                let steps = values.list(steps).unwrap();
                let properties: Vec<_> = steps.iter().map(|&step| {
                    values.text(values.lookup(step, "property").unwrap()).unwrap()
                }).collect();
                assert_eq!(properties, expected, "{motion:?}");
                if matches!(motion, Text("rect")) {
                    let Value::List(rect) = values.lookup(steps[1], "source").unwrap() else { panic!() };
                    let sides: Vec<_> = values.list(rect).unwrap().iter().map(|&side| values.double(side).unwrap()).collect();
                    assert_eq!(sides, source);
                }
            });
        });
    }
}

#[test]
fn sheet_close_uses_live_motion_settings_and_only_lands_a_held_region() {
    let page = open();
    for (owner, (success, callback, live, animated, morphs, reduced, expected)) in [
        (true, true, true, Null, Null, false, [true, true, true]),
        (true, true, true, Bool(false), Null, false, [false, false, true]),
        (true, true, true, Bool(true), Bool(false), false, [true, false, true]),
        (true, true, true, Bool(true), Bool(true), true, [true, false, true]),
        (false, true, true, Null, Null, false, [true, true, false]),
        (true, false, true, Null, Null, false, [true, true, false]),
        (true, true, false, Null, Null, false, [true, true, false]),
    ].into_iter().enumerate() {
        let id = List(&[Int(11), Int(owner as i64 + 1), Int(1)]);
        send(&page, &[Text("sheet"), id, Int(0), Null, Bool(false), ROOT[0], ROOT[1], Bool(false), Bool(true)]);
        send(&page, &ready(&page, id, Null, Bool(true)));
        send(&page, &[Text("started"), id, Bool(success), Bool(callback), Bool(live)]);
        ask(&page, &[Text("close"), id, Bool(true), animated, morphs, Bool(reduced)], |r| {
            let flags = ["animated", "stored", "regionLands"].map(|name| matches!(field(r, name), Bool(true)));
            assert_eq!(flags, expected, "case {owner}");
        });
        send(&page, &[Text("gone"), id, Bool(true)]);
    }
}

#[test]
fn only_a_sheet_that_stops_presses_grows_from_what_was_pressed() {
    let page = open();
    for (case, (button, region)) in [(true, false), (false, true), (false, false)].into_iter().enumerate() {
        for (offset, redirects) in [false, true].into_iter().enumerate() {
            let id = [Int((case * 2 + offset) as i64 + 1), Int(70), Int(1)];
            let facts = [("redirects", Bool(redirects))];
            let sheet = [
                Text("sheet"), List(&id), Int(0), Record(&facts), Bool(false), ROOT[0], ROOT[1], Bool(button), Bool(region),
            ];
            send(&page, &sheet);
            let plan = [Text("present"), List(&id), Text("bottom"), Bool(false), Null];
            let grown = ask(&page, &plan, |r| {
                assert!(matches!(field(r, "ordinary"), Bool(true)));
                ["source", "region", "snapshot"].map(|from| matches!(field(r, from), Bool(true)))
            });
            assert_eq!(grown, [button, region, case == 2].map(|from| from && !redirects), "{case} {redirects}");
            send(&page, &[Text("ready"), List(&id), Null, Bool(false), List(&[]), ROOT[0], ROOT[1]]);
            let close = [Text("close"), List(&id), Bool(true), Bool(true), Bool(false)];
            let lands = ask(&page, &close, |r| matches!(field(r, "stored"), Bool(true)));
            assert_eq!(lands, case < 2 && !redirects, "{case} {redirects}");
        }
    }
}

#[test]
fn a_sheet_page_answers_keys_from_its_own_facts_and_footer() {
    let page = open();
    register(&page, A, 0);
    let route = |event, facts, footer, action, consume| {
        ask(&page, &[Text("route"), A, Text(event), facts, footer], |r| {
            assert!(matches!(field(r, "action"), Text(value) if value == action), "{event} {r:?}");
            assert!(matches!(field(r, "consume"), Bool(value) if value == consume), "{event} {r:?}");
        });
    };
    let kept = Record(&[("closable", Bool(false))]);
    let busy = Record(&[("loading", Bool(true))]);
    route("escape", kept, Null, "askEscape", true);
    route("rejected", Null, Null, "close", false);
    route("rejected", kept, Null, "ignore", false);
    route("enter", Null, Record(&[]), "askReturn", false);
    route("enter", Null, busy, "ignore", true);
}

#[test]
fn sheet_pages_take_keys_in_turn_and_give_the_keyboard_back_in_their_own_window() {
    let page = open();
    let at = |window, owner| [Int(window), Int(owner), Int(1)];
    let (below, first, name_field) = (at(1, 1), at(1, 2), at(1, 3));
    let (second, code_field) = (at(1, 4), at(1, 5));
    let (elsewhere, other, search_field) = (at(2, 6), at(2, 7), at(2, 8));
    let focus = |field: &[Input<'_>], inside: Input<'_>| {
        send(&page, &[Text("focus"), List(field), inside]);
    };
    let keys = |window| {
        ask(&page, &[Text("state"), Int(window), Int(0)], |r| {
            ["escape", "enter", "keys", "focus"].map(|event| name(target(field(r, event)))).join(" ")
        })
    };
    let show = |id: &[Input<'_>], facts: Input<'_>, field_id: &[Input<'_>]| {
        let id = List(id);
        let flat = Bool(false);
        send(&page, &[Text("sheet"), id, Int(0), facts, flat, ROOT[0], ROOT[1], flat, flat]);
        let waiting = keys(1);
        ask(&page, &ready(&page, id, Null, Bool(true)), |r| {
            assert!(matches!(field(r, "takeFocus"), Bool(true)));
        });
        send(&page, &[Text("started"), id, flat, flat]);
        focus(field_id, id);
        waiting
    };
    let route = |id: &[Input<'_>], event, facts, footer| {
        ask(&page, &[Text("route"), List(id), Text(event), facts, footer], |r| {
            let Text(action) = field(r, "action") else { panic!("{event} {r:?}") };
            (action.to_owned(), matches!(field(r, "consume"), Bool(true)))
        })
    };
    let close = |id: &[Input<'_>]| {
        ask(&page, &[Text("close"), List(id), Bool(true), Bool(true), Bool(false)], |r| {
            (name(target(field(r, "restore"))), matches!(field(r, "guardReturn"), Bool(true)))
        })
    };
    let gone = |id: &[Input<'_>]| {
        ask(&page, &[Text("gone"), List(id), Bool(true)], |r| name(target(field(r, "restore"))))
    };
    let asked = |action: &str, consume| (action.to_owned(), consume);

    focus(&below, Null);
    focus(&elsewhere, Null);
    assert_eq!(show(&first, Null, &name_field), "2 2 2 1");
    assert_eq!(keys(1), "2 2 2 3");
    let kept = Record(&[("closable", Bool(false))]);
    let footer = Record(&[("loading", Bool(false))]);
    show(&second, kept, &code_field);
    show(&other, Null, &search_field);
    assert_eq!((keys(1), keys(2)), ("4 4 4 5".into(), "7 7 7 8".into()));
    assert_eq!(snapshot(&page, 1), "24/4/-/24/4/N/5");

    assert_eq!(route(&second, "enter", kept, footer), asked("askReturn", false));
    assert_eq!(route(&other, "enter", Null, Null), asked("askReturn", false));
    assert_eq!(route(&second, "escape", kept, footer), asked("askEscape", true));
    assert_eq!(route(&second, "rejected", kept, footer), asked("ignore", false));
    assert_eq!(keys(1), "4 4 4 5");

    assert_eq!(close(&second), ("3".into(), false));
    focus(&name_field, List(&first));
    assert_eq!(keys(1), "2 2 2 3");
    assert_eq!(gone(&second), "-");
    assert_eq!((keys(1), keys(2)), ("2 2 2 3".into(), "7 7 7 8".into()));
    assert_eq!(route(&first, "escape", Null, Null), asked("askEscape", true));
    assert_eq!(route(&first, "rejected", Null, Null), asked("close", false));
    assert_eq!(close(&first), ("-".into(), true));
    assert_eq!(keys(1), "- - - 3");
    assert_eq!(gone(&first), "1");
    assert_eq!((keys(1), keys(2)), ("- - - 1".into(), "7 7 7 8".into()));
    assert_eq!((close(&other), gone(&other)), (("-".into(), true), "6".into()));
    assert_eq!((keys(1), keys(2)), ("- - - 1".into(), "- - - 6".into()));
}

#[test]
fn modal_window_action_and_default_consumption_follow_current_policy() {
    let page = open();
    register(&page, A, 0);
    let route = |event, loading, action, consume| {
        let mut policy = POLICY;
        policy[3] = Bool(loading);
        ask(&page, &[Text("route"), A, Text(event), List(&policy)], |r| {
            assert!(matches!(field(r, "action"), Text(value) if value == action));
            assert!(matches!(field(r, "consume"), Bool(value) if value == consume));
        });
    };
    route("escape", false, "askEscape", true);
    route("enter", false, "askReturn", false);
    route("enter", true, "ignore", true);
    dismiss(&page, A);
    route("cancel", false, "ignore", false);
}

#[test]
fn modal_window_navigation_keeps_the_front_content_exempt() {
    let page = open();
    let other = List(&[Int(12), Int(22), Int(1)]);
    let check = |covered, except, top, count| {
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert!(matches!(field(r, "covered"), Bool(b) if b == covered));
            assert_eq!(target(field(r, "navigationException")), target(except));
            assert_eq!(target(field(r, "top")), target(top));
            assert_eq!(list(field(r, "active")).unwrap().len(), count);
        })
    };
    register(&page, other, 0);
    check(false, Null, Null, 0);
    register(&page, A, 0);
    check(true, A, A, 1);
    register(&page, B, 0);
    check(true, B, B, 2);
    dismiss(&page, B);
    check(true, A, A, 1);
    dismiss(&page, A);
    check(false, Null, Null, 0);
}

#[test]
fn modal_window_direct_page_waits_for_the_sheet_to_attach() {
    let page = open();
    register(&page, A, 0);
    send(&page, &ready(&page, A, Null, Bool(true)));
    register(&page, B, 0);
    let check = |visible| {
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert_eq!(target(field(r, "top")), target(B));
            assert_eq!(target(field(r, "placedTop")), target(visible));
        })
    };
    check(A);
    send(&page, &ready(&page, B, Null, Bool(true)));
    check(B);
}

#[test]
fn modal_window_drops_released_and_removed_sheets_in_order() {
    let page = open();
    let middle = List(&[Int(11), Int(10), Int(1)]);
    let order = |ids: &[Input<'_>]| {
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            let active = list(field(r, "active")).unwrap();
            assert!(active.iter().copied().map(target).eq(ids.iter().copied().map(target)));
            assert_eq!(target(field(r, "top")), ids.last().copied().and_then(target));
        })
    };
    for id in [A, middle, B] {
        register(&page, id, 0);
    }
    order(&[A, middle, B]);
    for (id, rest) in [(middle, &[A, B][..]), (A, &[B]), (A, &[B]), (B, &[])] {
        send(&page, &[Text("gone"), id, Bool(true)]);
        order(rest);
    }
}

#[test]
fn modal_window_only_the_final_release_restores_a_shared_control() {
    for [first, last] in [[A, B], [B, A]] {
        let page = open();
        for id in [A, B] {
            bind(&page, id, 0, &[], 3, &NORMAL, &BUTTON);
            send(&page, &ready(&page, id, Int(42), Null));
            ask(&page, &[Text("started"), id, Bool(true), Bool(false)], |r| {
                assert_eq!(integer(field(r, "hide")), (target(id) == target(A)).then_some(42));
            });
        }
        for (id, release) in [(first, None), (first, None), (last, Some(42)), (last, None)] {
            ask(&page, &[Text("gone"), id, Bool(true)], |r| {
                assert_eq!(integer(field(r, "release")), release);
            });
        }
    }
}

#[test]
fn modal_window_accessibility_orders_content_once_and_ignores_hidden_roots() {
    for (below, overlay, order) in [(true, false, "7PC7"), (true, true, "7C7"), (false, false, "7P")] {
        let page = open();
        let mut traits = NORMAL;
        traits[3] = Bool(overlay);
        traits[5] = Bool(below);
        bind(&page, A, 0, &[], 0, &traits, &STILL);
        let visible = |want: &str| {
            ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
                assert_eq!(layers(field(r, "accessible")), want);
            })
        };
        visible("-");
        let mut args = ready(&page, A, Null, Null);
        args[4] = List(&[Int(88)]);
        send(&page, &args);
        for hidden in [false, true, false] {
            send(&page, &[Text("chrome"), A, Bool(false), Bool(false), Int(0), Bool(true), Bool(hidden), Bool(true)]);
            visible(if hidden { "-" } else { order });
        }
    }
}

#[test]
fn modal_return_follows_the_latest_binding() {
    let page = open();
    register(&page, A, 0);
    dismiss(&page, A);
    send(&page, &[Text("handBack"), A, Bool(true)]);
    register(&page, B, 0);
    let enter = |id, action, guard, consume| {
        ask(&page, &[Text("key"), Int(11), Text("enter"), Bool(false)], |result| {
            assert_eq!(target(field(result, "recipient")), target(id));
            assert!(matches!(field(result, "action"), Text(a) if a == action));
            assert_eq!(target(field(result, "fallback")), target(guard));
            assert!(matches!(field(result, "consume"), Bool(b) if b == consume));
        })
    };
    enter(B, "askReturn", A, true);
    send(&page, &[Text("policy"), B, Bool(true), Bool(false), Bool(false), Bool(true)]);
    enter(B, "ignore", Null, true);
    send(&page, &[Text("handBack"), A, Bool(true)]);
    enter(A, "ignore", Null, true);
    send(&page, &[Text("gone"), A, Bool(true)]);
    send(&page, &[Text("policy"), B, Bool(true), Bool(false), Bool(false), Bool(false)]);
    enter(B, "askReturn", Null, false);
}

#[test]
fn modal_overlay_is_shown_in_its_host_and_main_windows() {
    let page = open();
    register(&page, A, 0);
    let child = List(&[Int(13), Int(2), Int(1)]);
    bind(&page, child, 0, &[Int(12), Int(11)], 3, &NORMAL, &STILL);
    for window in [11, 12, 13] {
        ask(&page, &[Text("state"), Int(window), Int(0)], |r| {
            assert_eq!(target(field(r, "top")), target(child));
            assert_eq!(list(field(r, "active")).unwrap().len(), usize::from(window != 12));
        });
    }
    let redirected = |placed, expected| {
        ask(&page, &[Text("top"), Int(14), Bool(placed), List(&[child, A])], |r| {
            assert_eq!(target(field(r, "top")), target(expected));
        });
    };
    redirected(false, child);
    redirected(true, Null);
    dismiss(&page, child);
    redirected(false, A);
    ask(&page, &[Text("state"), Int(11), Int(0)], |r| assert_eq!(target(field(r, "top")), target(A)));
}

#[test]
fn modal_passcode_overlay_precedes_a_later_alert() {
    let page = open();
    let mut overlay = NORMAL;
    overlay[3] = Bool(true);
    bind(&page, A, 0, &[], 4, &overlay, &STILL);
    send(&page, &ready(&page, A, Null, Bool(true)));
    register(&page, B, 0);
    send(&page, &ready(&page, B, Null, Bool(true)));
    ask(&page, &[Text("state"), Int(11), Int(0)], |r| assert_eq!(layers(field(r, "layers")), "207"));
    for event in ["escape", "enter", "any"] {
        ask(&page, &[Text("key"), Int(11), Text(event), Bool(false)], |r| {
            assert_eq!(target(field(r, "recipient")), target(A));
        });
    }
}

#[test]
fn modal_disappearance_during_growth_unregisters_without_restoring() {
    let page = open();
    send(&page, &[Text("focus"), B, Null]);
    bind(&page, A, 0, &[], 3, &NORMAL, &BUTTON);
    send(&page, &ready(&page, A, Int(5), Bool(true)));
    send(&page, &[Text("chrome"), A, Bool(false), Bool(true), Double(0.3)]);
    ask(&page, &[Text("started"), A, Bool(true), Bool(false)], |r| {
        assert!(matches!(field(r, "hide"), Int(5)));
    });
    ask(&page, &[Text("gone"), A, Bool(true)], |r| {
        assert!(matches!(field(r, "release"), Int(5)));
        assert!(matches!(field(r, "restore"), Null));
    });
    assert_eq!(snapshot(&page, 11), "-/-/-/-/-/N/-");
    ask(&page, &[Text("key"), Int(11), Text("escape"), Bool(false)], |r| {
        assert!(matches!(field(r, "recipient"), Null));
    });
}

#[test]
fn modal_ready_reads_live_focus_but_keeps_the_bound_preview() {
    for (preview, focus, expected) in [(false, Null, B), (false, Bool(false), Null), (true, Bool(true), B)] {
        let page = open();
        send(&page, &[Text("focus"), B, Null]);
        let mut traits = NORMAL;
        if preview {
            traits[1] = Bool(false);
            traits[4] = Null;
        }
        bind(&page, A, 0, &[], 3, &traits, &STILL);
        send(&page, &ready(&page, A, Null, focus));
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert_eq!(target(field(r, "focus")), target(expected));
        });
    }
}

#[test]
fn modal_hand_back_skips_invalid_focus() {
    let page = open();
    for reason in ["lostField", "closedWindow", "movedFocus"] {
        send(&page, &[Text("focus"), B, Null]);
        register(&page, A, 0);
        send(&page, &ready(&page, A, Null, Bool(true)));
        dismiss(&page, A);
        match reason {
            "lostField" => send(&page, &[Text("forget"), B]),
            "movedFocus" => send(&page, &[Text("focus"), B, Null]),
            _ => (),
        }
        for step in ["handBack", "gone"] {
            ask(&page, &[Text(step), A, Bool(reason != "closedWindow")], |reply| {
                assert!(matches!(field(reply, "restore"), Null), "{reason} {step}");
            });
        }
    }
}

#[test]
fn modal_closing_presses_follow_rebinding_order() {
    let page = open();
    register(&page, A, 0);
    register(&page, B, 0);
    dismiss(&page, B);
    dismiss(&page, A);
    let presses = |order| {
        ask(&page, &[Text("key"), Int(11), Text("pointer"), Bool(false)], |result| {
            let finished = list(field(result, "finish")).unwrap();
            assert_eq!(finished.iter().copied().map(target).collect::<Vec<_>>(), order);
        })
    };
    presses([target(A), target(B)]);
    send(&page, &[Text("handBack"), B, Bool(true)]);
    presses([target(B), target(A)]);
}

#[test]
fn modal_refused_growth_keeps_the_button_visible() {
    use loom_motion::{Rect, Size, modal::ModalMorphRun};

    let page = open();
    bind(&page, A, 0, &[], 3, &NORMAL, &BUTTON);
    ask(&page, &ready(&page, A, Int(5), Bool(true)), |r| {
        assert!(matches!(field(r, "motion"), Text("grow")));
        assert!(matches!(field(r, "hide"), Null));
    });
    let button = Rect::new(1., 1., 20., 20.);
    let sheet = Rect::new(0., 0., 80., 60.);
    let content = ModalMorphRun::moves_content(Size { width: 0.5, height: 60. });
    let started = ModalMorphRun::can_start(false, content, button, sheet);
    assert!(!started);
    ask(&page, &[Text("started"), A, Bool(started), Bool(false)], |r| {
        assert!(matches!(field(r, "hide"), Null));
    });
    send(&page, &[Text("appeared"), A, Bool(false), Bool(false)]);
    ask(&page, &[Text("held"), Int(5)], |r| assert!(matches!(field(r, "count"), Int(0))));
}

#[test]
fn modal_region_and_snapshot_keep_their_own_source_behavior() {
    let page = open();
    for (region, callback, motion) in
        [(true, true, "region"), (true, false, "region"), (false, false, "snapshot")]
    {
        let id = A;
        let animation = [Bool(true), Bool(false), Bool(region), Bool(false), Bool(false)];
        bind(&page, id, 0, &[], 3, &NORMAL, &animation);
        ask(&page, &ready(&page, id, Null, Bool(true)), |r| {
            assert_eq!(answered(r).1, motion)
        });
        ask(&page, &[Text("started"), id, Bool(true), Bool(callback)], |r| {
            assert!(matches!(field(r, "hide"), Null));
            assert_eq!(matches!(field(r, "regionHold"), Bool(true)), callback);
        });
        ask(&page, &[Text("close"), id, Bool(true), Bool(false), Bool(false)], |r| {
            assert!(matches!(field(r, "release"), Null));
            assert_eq!(matches!(field(r, "regionHold"), Bool(false)), callback);
        });
        send(&page, &[Text("gone"), id, Bool(true)]);
    }
}

#[test]
fn modal_handoff_uses_current_chrome() {
    let page = open();
    register(&page, A, 0);
    send(&page, &ready(&page, A, Null, Bool(true)));
    for (full, blur, alpha, dim) in [
        (false, false, 0., false),
        (true, false, 0.3, false),
        (false, true, 0.3, false),
        (false, false, 0.3, true),
    ] {
        send(&page, &[Text("chrome"), A, Bool(full), Bool(blur), Double(alpha)]);
        ask(&page, &[Text("state"), Int(11), Int(0)], |r| {
            assert_eq!(target(field(r, "blur")), blur.then(|| target(A).unwrap()));
        });
        register(&page, B, 0);
        ask(&page, &ready(&page, B, Null, Bool(true)), |r| {
            assert_eq!(target(field(r, "dimmed")), dim.then(|| target(A).unwrap()));
        });
        dismiss(&page, B);
        send(&page, &[Text("gone"), B, Bool(true)]);
    }
}

#[test]
fn modal_focus_and_completions_are_scoped_to_the_owner_generation() {
    let page = open();
    let sheet = [Int(11), Int(7), Int(2)];
    let field_id = [Int(11), Int(9), Int(3)];
    let previous = [Int(11), Int(9), Int(2)];
    send(&page, &[Text("focus"), List(&field_id), Null]);
    let show = |id, parent| {
        register(&page, id, parent);
        send(&page, &ready(&page, id, Null, Bool(true)));
    };
    send(&page, &[Text("floating"), Int(11), Int(42), Int(6), Bool(true)]);
    show(List(&sheet), 42);
    send(&page, &[Text("appeared"), List(&sheet), Bool(true), Bool(false)]);
    ask(&page, &[Text("state"), Int(11), Int(0)], |result| {
        assert!(matches!(field(result, "cover"), Null));
        assert!(matches!(field(result, "accessible"), Null));
        assert!(list(field(result, "layers")).unwrap().is_empty());
    });
    ask(&page, &[Text("state"), Int(11), Int(42)], |result| {
        assert_eq!(target(field(result, "cover")), target(List(&sheet)));
        assert_eq!(layers(field(result, "layers")), "7P");
    });
    send(&page, &[Text("floating"), Int(11), Int(42), Int(6), Bool(false)]);
    let inner = [Int(11), Int(19), Int(4)];
    let upper = [Int(11), Int(20), Int(1)];
    send(&page, &[Text("focus"), List(&inner), List(&sheet)]);
    show(List(&upper), 0);
    send(&page, &[Text("policy"), List(&upper), Bool(true), Bool(false), Bool(false), Bool(true)]);
    ask(&page, &[Text("key"), Int(11), Text("enter"), Bool(false)], |result| {
        assert!(matches!(field(result, "consume"), Bool(true)));
        assert!(matches!(field(result, "action"), Text("ignore")));
    });
    send(&page, &[Text("focus"), List(&[Int(11), Int(21), Int(1)]), List(&upper)]);
    ask(&page, &[Text("close"), List(&upper), Bool(true), Bool(false), Bool(false)], |result| {
        assert_eq!(target(field(result, "restore")), target(List(&inner)));
    });
    send(&page, &[Text("gone"), List(&upper), Bool(true)]);
    send(&page, &[Text("forget"), List(&previous)]);
    send(&page, &[Text("close"), List(&sheet), Bool(true), Bool(false), Bool(false)]);
    send(&page, &[Text("gone"), List(&[Int(11), Int(7), Int(1)]), Bool(true)]);
    ask(&page, &[Text("state"), Int(11), Int(0)], |result| {
        assert_eq!(target(field(result, "focus")), target(List(&inner)));
        assert!(matches!(field(result, "accessible"), Null));
    });
    ask(&page, &[Text("handBack"), List(&sheet), Bool(true)], |result| {
        assert_eq!(target(field(result, "restore")), target(List(&field_id)));
    });
    ask(&page, &[Text("key"), Int(11), Text("enter"), Bool(false)], |result| {
        assert!(matches!(field(result, "consume"), Bool(true)));
    });
    ask(&page, &[Text("gone"), List(&sheet), Bool(true)], |result| {
        assert!(matches!(field(result, "restore"), Null));
    });
}

fn name(id: Option<Target>) -> String {
    id.map_or_else(|| "-".into(), |id| id.owner.to_string())
}

fn layers(value: Input<'_>) -> String {
    let Some(items) = list(value) else { return "-".into() };
    let mut result = String::new();
    for &item in items {
        let &[Text(kind), Int(id), _] = list(item).unwrap() else { panic!("{item:?}") };
        match kind {
            "root" => result += &id.to_string(),
            "content" => result += &format!("C{id}"),
            "floating" => result.push('P'),
            _ => panic!("{kind}"),
        }
    }
    if result.is_empty() { "-".into() } else { result }
}

fn snapshot(page: &Stage, window: u64) -> String {
    ask(page, &[Text("state"), Int(window as i64), Int(0)], |result| {
        let active = list(field(result, "active")).unwrap();
        let order: String = active.iter().map(|&id| name(target(id))).collect();
        let who = |key| name(target(field(result, key)));
        let cover = if matches!(field(result, "cover"), Null) { "N" } else { "Y" };
        let order = if order.is_empty() { "-" } else { &order };
        format!(
            "{order}/{}/{}/{}/{}/{cover}/{}",
            who("top"),
            who("blur"),
            layers(field(result, "layers")),
            layers(field(result, "accessible")),
            who("focus")
        )
    })
}

fn answered(reply: Input<'_>) -> (String, String) {
    let dim = name(target(field(reply, "dimmed")));
    let motion = match field(reply, "motion") {
        Text(value) => value.to_owned(),
        _ => panic!("{reply:?}"),
    };
    if motion == "land" {
        assert!(matches!(field(reply, "landing"), Text("shape")));
    }
    (dim, motion)
}

fn replay(page: &Stage, commands: &[&str], expected: &[&str], case: &str) {
    let mut hosts = [0; 4];
    let mut generations = [0; 4];
    let mut kinds = [0; 4];
    let mut opening = [false; 4];
    let mut source = true;
    let mut key = [true; 3];
    for window in [1, 2] {
        send(page, &[Text("focus"), List(&[Int(window), Int(8), Int(1)]), Null]);
    }
    for (index, token) in commands.iter().enumerate() {
        let (command, at) = token.split_once(':').unwrap();
        let [op, digit] = *command.as_bytes() else { panic!("{command}") };
        let i = (digit - b'0') as usize;
        let window = Int(i as i64);
        let mut dim = "-".to_owned();
        let mut moving = "-".to_owned();
        let mut heard = String::new();
        let opens = b"nbljoyvsuim".contains(&op);
        if opens && kinds[i] == 0 {
            kinds[i] = op;
            generations[i] += 1;
            hosts[i] = if matches!(op, b'j' | b'y') { 2 } else { 1 };
        }
        let kind = kinds[i];
        let id = [Int(hosts[i]), Int(i as i64), Int(generations[i])];
        let grows = matches!(kind, b's' | b'u');
        let appeared = || send(page, &[Text("appeared"), List(&id), Bool(kind == b'v'), Bool(false)]);
        let check_restore = |reply: Input<'_>, step: &str| {
            if matches!(case, "lostField" | "closedWindow" | "movedFocus") {
                assert!(matches!(field(reply, "restore"), Null), "{case} {step}");
            }
        };
        let gone = |id: Input<'_>| {
            ask(page, &[Text("gone"), id, Bool(key[hosts[i] as usize])], |reply| {
                check_restore(reply, "gone");
                if case == "one" {
                    assert_eq!(
                        target(field(reply, "restore")),
                        Some(Target { window: 1, owner: 8, generation: 1 })
                    );
                }
                if case == "shared" {
                    assert_eq!(matches!(field(reply, "release"), Int(5)), index + 1 == commands.len());
                }
            });
        };
        match op {
            _ if opens => {
                let mut bind = NORMAL;
                if kind == b'l' {
                    bind[1] = Bool(false);
                }
                if kind == b'o' {
                    bind[2] = Bool(true);
                    bind[3] = Bool(true);
                }
                if matches!(kind, b'l' | b'o') {
                    bind[4] = Null;
                }
                bind[5] = Bool(kind == b'm');
                let also = if kind == b'j' { List(&[Int(1)]) } else { List(&[]) };
                send(
                    page,
                    &[
                        Text("open"),
                        List(&id),
                        Int(0),
                        also,
                        Int(3),
                        List(&bind),
                        List(&ROOT),
                        Bool(kind == b'b'),
                        Double(0.3),
                        List(if grows { &BUTTON } else { &STILL }),
                    ],
                );
                if kind == b'i' {
                    send(page, &[Text("policy"), List(&id), Bool(false), Bool(false), Bool(false), Bool(true)]);
                }
            }
            b'r' => {
                let kind_name = if grows { "rect" } else { "bottom" };
                send(page, &[Text("present"), List(&id), Text(kind_name), Bool(kind == b'u'), Null]);
                let from = if source && grows { Int(5) } else { Null };
                let focus = if matches!(kind, b'l' | b'o') { Null } else { Bool(true) };
                let (d, motion) = ask(page, &[Text("ready"), List(&id), from, focus, Null, ROOT[0], ROOT[1]], answered);
                dim = d;
                if motion != "none" {
                    opening[i] = true;
                    moving = format!("{motion}{i}");
                    ask(page, &[Text("started"), List(&id), Bool(true), Bool(false)], |reply| {
                        if case == "shared" {
                            assert_eq!(matches!(field(reply, "hide"), Int(5)), i == 1);
                        }
                    });
                } else {
                    appeared();
                }
            }
            b'c' => {
                if kind == b's' {
                    let phase = if opening[i] { Phase::Opening } else { Phase::Presented };
                    page.page(|p| {
                        let stack = p.modal_stack.as_ref().unwrap();
                        assert!(stack.sheet(target(List(&id)).unwrap()).unwrap().phase == phase, "{case}");
                    });
                    opening[i] = false;
                }
                let close = [Text("close"), List(&id), Bool(key[hosts[i] as usize]), Bool(true), Bool(kind == b'u')];
                let (d, stored) = ask(page, &close, |reply| {
                    check_restore(reply, "close");
                    (answered(reply).0, matches!(field(reply, "stored"), Bool(true)))
                });
                dim = d;
                let destination = [Bool(source), Bool(false), Bool(false), Bool(grows), Bool(false)];
                let motion = if stored {
                    ask(page, &[Text("landing"), List(&id), List(&destination)], answered).1
                } else {
                    "none".into()
                };
                if motion != "none" {
                    moving = format!("{motion}{i}");
                } else {
                    gone(List(&id));
                    kinds[i] = 0;
                }
            }
            b'f' if opening[i] => {
                appeared();
                opening[i] = false;
            }
            b'f' => gone(List(&id)),
            b'B' => ask(page, &[Text("handBack"), List(&id), Bool(key[hosts[i] as usize])], |reply| {
                check_restore(reply, "handBack");
                if case == "handBack" {
                    assert_eq!(
                        target(field(reply, "restore")),
                        Some(Target { window: 1, owner: 8, generation: 1 })
                    );
                }
            }),
            b'g' => send(page, &[Text("floating"), window, Int(0), Int(7), Bool(true)]),
            b'h' => source = false,
            b'x' => send(page, &[Text("forget"), List(&[window, Int(8), Int(1)])]),
            b'w' => key[i] = false,
            b'z' => send(page, &[Text("focus"), List(&[window, Int(7), Int(1)]), Null]),
            _ => {
                let event = match op {
                    b'e' | b'q' => "escape",
                    b'k' => "enter",
                    b't' => "any",
                    b'p' => "pointer",
                    b'a' => "background",
                    b'd' => "defaultBackground",
                    _ => panic!("{command}"),
                };
                let command = if matches!(op, b'a' | b'd') {
                    vec![Text("route"), List(&id), Text(event)]
                } else {
                    vec![Text("key"), window, Text(event), Bool(op == b'q')]
                };
                ask(page, &command, |result| {
                    for &closing in list(field(result, "finish")).unwrap() {
                        heard += &format!("{}.finish", name(target(closing)));
                        gone(closing);
                    }
                    if let Some(id) = target(field(result, "recipient")) {
                        let Text(action) = field(result, "action") else { panic!("{result:?}") };
                        heard += &format!("{}.{action}", id.owner);
                    }
                    if !heard.is_empty() {
                        heard += if matches!(field(result, "consume"), Bool(true)) { ".1" } else { ".0" };
                    }
                });
            }
        }
        if heard.is_empty() {
            heard.push('-');
        }
        let held = ask(page, &[Text("held"), Int(5)], |reply| {
            if case == "shared" && command == "r2" {
                assert!(matches!(field(reply, "count"), Int(2)));
            }
            if matches!(field(reply, "count"), Int(0)) { "free" } else { "held" }
        });
        let actual = format!("{} {} {dim} {held} {moving} {heard}", snapshot(page, 1), snapshot(page, 2));
        assert_eq!(actual, expected[at.parse::<usize>().unwrap()], "{case} step {} {command}", index + 1);
    }
}

#[test]
fn modal_page_matches_the_swift_recording() {
    let document = compiled(LAYOUT);
    let mut expected = Vec::new();
    let mut cases = 0;
    let mut chains = 0;
    for line in include_str!("../../../tests/fixtures/modal.txt").lines() {
        let (case, data) = line.split_once(' ').unwrap();
        if let Some(index) = case.strip_prefix('=') {
            assert_eq!(index.parse::<usize>().unwrap(), expected.len());
            expected.push(data);
        } else {
            let commands: Vec<_> = data.split_whitespace().collect();
            if case.starts_with("chain") {
                assert_eq!(commands.len(), 60);
                chains += 1;
            } else {
                cases += 1;
            }
            let mut page = Stage::open_document(LAYOUT, document.clone(), 2);
            page.draw(0., &[]);
            replay(&page, &commands, &expected, case);
        }
    }
    assert_eq!((cases, chains), (24, 300));
}
