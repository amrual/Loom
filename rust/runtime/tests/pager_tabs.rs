#![forbid(unsafe_code)]

#[allow(dead_code)]
#[rustfmt::skip]
#[path = "../../runtime-proof/random/wire.rs"]
mod wire;

use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        batch::{Input as Touch, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::{SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input},
};
use wire::Val;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        unreachable!()
    }

    fn image(&mut self, _: &str) -> Size {
        unreachable!()
    }
}

fn number(event: &Val, key: &str) -> f64 {
    event.field(key).and_then(Val::as_f64).unwrap()
}

fn kind(event: &Val) -> &str {
    event.field("kind").unwrap().as_str().unwrap()
}

fn send(page: &mut Page<'_>, mut surface: Surface, event: &Val) {
    surface.now = number(event, "at");
    let phase = event.field("phase").and_then(Val::as_str);
    let kind = kind(event);
    let input = match kind {
        "select" => {
            let args = [Input::Int(event.field("index").unwrap().as_int().unwrap())];
            page.step(&[Event::Handler("jump", &args)], &[], surface, &mut Host)
                .unwrap();
            return;
        }
        "frame" => {
            page.step(&[], &[], surface, &mut Host).unwrap();
            return;
        }
        "click" => {
            let point = Point {
                x: number(event, "x"),
                y: number(event, "y"),
            };
            match phase.unwrap() {
                "began" => Touch::ClickPress { point, clicks: 1 },
                "ended" => Touch::Release {
                    point,
                    window_local: None,
                    cancelled: false,
                },
                other => panic!("click {other}"),
            }
        }
        "wheel" | "swipe" => {
            let delta = |k| event.field(k).map_or(0., |v| v.as_f64().unwrap());
            let (dx, dy) = if kind == "swipe" {
                (number(event, "by"), 0.)
            } else {
                (delta("dx"), -delta("by"))
            };
            Touch::Wheel {
                point: Point {
                    x: surface.viewport.width / 2.,
                    y: surface.viewport.height / 2.,
                },
                dx,
                dy,
                phase: match phase {
                    None => Phase::None,
                    Some("began") => Phase::Began,
                    Some("changed") => Phase::Changed,
                    Some("ended") => Phase::Ended,
                    Some(other) => panic!("swipe {other}"),
                },
                momentum: Phase::None,
                precise: true,
                modifiers: 0,
                inverted: true,
            }
        }
        other => panic!("unknown event {other}"),
    };
    let timed = TimedInput {
        time: surface.now,
        event: input,
    };
    page.step_inputs(&[], &[timed], surface, &mut Host, |_, _, _| {
        Default::default()
    })
    .unwrap();
}

fn reading(page: &Page<'_>, heard: &mut usize) -> String {
    let view = page.snapshot().unwrap();
    let tree = &view.layout.layout.tree;
    let element = |kind| {
        let i = view
            .session
            .instances()
            .iter()
            .position(|node| node.kind == kind as u8)
            .unwrap();
        view.layout.element(i).unwrap()
    };
    let pager = element(Kind::HScroll);
    assert!(tree.is_pager(pager));
    let scroll = tree.scroll(pager).unwrap();
    let round = |x: f64| ((x * 1e6).round() / 1e6 + 0.).to_string();
    let places = tree
        .children(pager)
        .iter()
        .map(|&e| round(tree.n(e).frame.x - scroll.offset.x))
        .collect::<Vec<_>>()
        .join(",");
    let list = round(tree.offset(element(Kind::Scroll)).y);
    let values = view.session.values();
    let &[
        Value::Int(state),
        Value::Record(group),
        Value::Bool(locked),
        Value::List(log),
    ] = view.session.state()
    else {
        panic!("pager state")
    };
    let [Value::Int(tab)] = values.record(group).unwrap().1 else {
        panic!("tab selection")
    };
    let mut line = format!("{} {state} {tab} {locked} {places} {list}", scroll.value);
    let calls = values.list(log).unwrap();
    for call in &calls[*heard..] {
        let Value::List(args) = call else {
            panic!("call")
        };
        let fields = values.list(*args).unwrap().iter().map(|&item| match item {
            Value::Double(n) => round(n),
            _ => values.text(item).unwrap(),
        });
        line.push(' ');
        line.push_str(&fields.collect::<Vec<_>>().join(":"));
    }
    *heard = calls.len();
    line
}

fn known_difference(case: &str, step: usize) -> Option<(&'static str, &'static str)> {
    let spring = "slide position during a tab click";
    Some(match (case, step) {
        ("catch the glide", 6) => (
            spring,
            "1 1 1 false -299.851246,100.148754,500.148754 0",
        ),
        ("catch the glide", 7) => (
            spring,
            "1 1 1 false -291.303357,108.696643,508.696643 0 page:0.728258:false",
        ),
        ("catch the glide", 8) => (
            spring,
            "1 1 1 false -256.303357,143.696643,543.696643 0 page:0.640758:false",
        ),
        ("catch the glide", 9) => (
            spring,
            "1 1 1 false -221.303357,178.696643,578.696643 0 page:0.553258:false",
        ),
        ("catch the glide", 10) => (
            spring,
            "0 0 0 false -221.303357,178.696643,178.696643 0 change:0 page:0:true",
        ),
        ("tab during a turn", 6) => (
            spring,
            "1 1 1 false -299.851246,100.148754,500.148754 0 preview:2:true",
        ),
        ("tab during a turn", 7) => (
            spring,
            "2 2 2 false 73.696643,73.696643,473.696643 0 select:2:false preview:-1:true",
        ),
        ("tab during a programmatic turn", 2) => (
            spring,
            "1 1 1 false -217.911356,182.088644,582.088644 0 preview:2:true",
        ),
        ("tab during a programmatic turn", 3) => (
            spring,
            "2 2 2 false 133.993896,133.993896,533.993896 0 select:2:false preview:-1:true",
        ),
        _ => return None,
    })
}

#[test]
fn recorded_pager_and_tab_events() {
    let source = include_str!("fixtures/pager-tabs.json").replace("\r\n", "\n");
    let inputs = wire::parse_json(&source).unwrap();
    let viewport = inputs.field("page").unwrap();
    let mut reference = include_str!("fixtures/pager-tabs.txt").lines();
    let checksum = format!("crc32 {:08x}", loom_wire_bytes::crc32(source.as_bytes()));
    assert_eq!(
        reference.next(),
        Some(checksum.as_str()),
        "record Swift again after changing the page or its events"
    );
    let bytes = loom_wire_bytes::decode_base64(reference.next().unwrap().as_bytes()).unwrap();
    let columns = reference.next().unwrap();
    println!("{columns}");
    let mut unexpected = Vec::new();
    let events = inputs.field("events").unwrap().as_list().unwrap();
    let mut lines = source
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| line.starts_with("{\"at\""));
    assert!(events.is_sorted_by(|a, b| number(a, "at") < number(b, "at")));
    for sequence in events.chunk_by(|_, next| kind(next) != "open") {
        let case = &sequence[0];
        assert_eq!(kind(case), "open");
        let name = case.field("about").unwrap().as_str().unwrap();
        assert_eq!(reference.next(), Some(name));
        let flag = |key| case.field(key).is_some_and(|v| v.as_bool().unwrap());
        let surface = Surface {
            now: number(case, "at"),
            viewport: Size {
                width: number(viewport, "width"),
                height: number(viewport, "height"),
            },
            right_to_left: flag("rightToLeft"),
            ..Surface::default()
        };
        let state = [(SlotId(2), Input::Bool(flag("locked")))];
        let mut page =
            Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut Host).unwrap();
        let mut heard = 0;
        for (step, event) in sequence.iter().enumerate() {
            let action = lines.next().expect("one event per line");
            if step > 0 {
                send(&mut page, surface, event);
            }
            let actual = reading(&page, &mut heard);
            let swift = reference.next().unwrap();
            let (note, expected) = match known_difference(name, step) {
                Some(known) => known,
                None if actual == swift => continue,
                None => ("new difference", swift),
            };
            let report =
                format!("{name}, step {step}, {action} ({note})\nSwift {swift}\nRust  {actual}");
            if actual != expected || actual == swift {
                unexpected.push(format!("{report}\nExpected {expected}"));
            } else {
                println!("{report}");
            }
        }
    }
    assert!(lines.next().is_none() && reference.next().is_none());
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n"));
}

fn fixture_bytes() -> Vec<u8> {
    let encoded = include_str!("fixtures/pager-tabs.txt").lines().nth(1).unwrap();
    loom_wire_bytes::decode_base64(encoded.as_bytes()).unwrap()
}

fn fixture_surface(now: f64, right_to_left: bool) -> Surface {
    Surface {
        now,
        viewport: Size { width: 400., height: 248. },
        right_to_left,
        ..Surface::default()
    }
}

fn swipe_input(time: f64, dx: f64, dy: f64, phase: Phase, momentum: Phase) -> TimedInput<'static> {
    TimedInput {
        time,
        event: Touch::Wheel {
            point: Point { x: 200., y: 124. },
            dx,
            dy,
            phase,
            momentum,
            precise: true,
            modifiers: 0,
            inverted: true,
        },
    }
}

#[test]
fn rest_pager_resets_turn_and_dispatches_on_page() {
    let bytes = fixture_bytes();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[(SlotId(2), Input::Bool(false))],
        &[],
        fixture_surface(0., false),
        &mut Host,
    )
    .unwrap();
    let mut heard = 0;
    for (at, dx, phase) in [
        (0.05, 0., Phase::Began),
        (0.07, -30., Phase::Changed),
        (0.09, -30., Phase::Changed),
    ] {
        let input = swipe_input(at, dx, 0., phase, Phase::None);
        page.step_inputs(&[], &[input], fixture_surface(at, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    }
    assert_eq!(reading(&page, &mut heard), "0 0 0 false -60,340,340 0 page:0.15:false");
    let pager = page.named_instance("pager").unwrap();
    assert_eq!(page.rest_pager(pager), Some(()));
    page.step(&[], &[], fixture_surface(0.11, false), &mut Host).unwrap();
    assert_eq!(reading(&page, &mut heard), "0 0 0 false 0,400,400 0 page:0:false");
    let view = page.snapshot().unwrap();
    let e = view.layout.element(pager as usize).unwrap();
    let scroll = view.layout.layout.tree.scroll(e).unwrap();
    assert_eq!(scroll.pager_offset, 0.);
    assert_eq!(scroll.pager_keep, -1);
}

#[test]
fn cancelled_pager_swipe_settles_back_and_dispatches_on_page() {
    let bytes = fixture_bytes();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[(SlotId(2), Input::Bool(false))],
        &[],
        fixture_surface(0., false),
        &mut Host,
    )
    .unwrap();
    let mut heard = 0;
    for (at, dx, phase) in [
        (0.05, 0., Phase::Began),
        (0.07, -60., Phase::Changed),
        (0.09, -60., Phase::Changed),
        (0.11, -60., Phase::Changed),
    ] {
        let input = swipe_input(at, dx, 0., phase, Phase::None);
        page.step_inputs(&[], &[input], fixture_surface(at, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    }
    assert_eq!(
        reading(&page, &mut heard),
        "0 0 0 false -180,220,220 0 page:0.3:false page:0.45:false"
    );
    let cancel = swipe_input(0.13, 0., 0., Phase::Cancelled, Phase::None);
    page.step_inputs(&[], &[cancel], fixture_surface(0.13, false), &mut Host, |_, _, _| {
        Default::default()
    })
    .unwrap();
    assert_eq!(reading(&page, &mut heard), "0 0 0 false -180,220,220 0 page:0:true");
    page.step(&[], &[], fixture_surface(0.65, false), &mut Host).unwrap();
    assert_eq!(reading(&page, &mut heard), "0 0 0 false 0,400,400 0");
}

#[test]
fn momentum_after_pager_release_is_swallowed_until_ended() {
    let bytes = fixture_bytes();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[(SlotId(2), Input::Bool(false))],
        &[],
        fixture_surface(0., false),
        &mut Host,
    )
    .unwrap();
    for (at, dx, phase) in [
        (0.05, 0., Phase::Began),
        (0.07, -30., Phase::Changed),
        (0.09, -30., Phase::Changed),
        (0.65, 0., Phase::Ended),
    ] {
        let input = swipe_input(at, dx, 0., phase, Phase::None);
        page.step_inputs(&[], &[input], fixture_surface(at, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    }
    let m1 = swipe_input(0.67, 0., -80., Phase::None, Phase::Changed);
    let (_, changes) = page
        .step_inputs(&[], &[m1], fixture_surface(0.67, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    assert!(changes.contains(&loom_runtime::controls::batch::Change::Consumed));
    let m_end = swipe_input(0.69, 0., -80., Phase::None, Phase::Ended);
    let (_, changes) = page
        .step_inputs(&[], &[m_end], fixture_surface(0.69, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    assert!(changes.contains(&loom_runtime::controls::batch::Change::Consumed));
    let mut heard = 0;
    let line = reading(&page, &mut heard);
    assert!(line.contains(" 0 "), "{line}");
    let after = swipe_input(0.71, 0., -80., Phase::None, Phase::None);
    page.step_inputs(&[], &[after], fixture_surface(0.71, false), &mut Host, |_, _, _| {
        Default::default()
    })
    .unwrap();
    let line = reading(&page, &mut heard);
    assert!(line.ends_with(" 80"), "{line}");
}

#[test]
fn multi_event_wheel_batch_matches_step_by_step_turn() {
    let bytes = fixture_bytes();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[(SlotId(2), Input::Bool(false))],
        &[],
        fixture_surface(0., false),
        &mut Host,
    )
    .unwrap();
    let batch = [
        swipe_input(0.05, 0., 0., Phase::Began, Phase::None),
        swipe_input(0.07, -30., 0., Phase::Changed, Phase::None),
        swipe_input(0.09, -30., 0., Phase::Changed, Phase::None),
        swipe_input(0.11, -30., 0., Phase::Changed, Phase::None),
        swipe_input(0.13, 0., 0., Phase::Ended, Phase::None),
    ];
    page.step_inputs(&[], &batch, fixture_surface(0.13, false), &mut Host, |_, _, _| {
        Default::default()
    })
    .unwrap();
    let mut heard = 0;
    assert_eq!(
        reading(&page, &mut heard),
        "1 1 1 false -90,310,710 0 page:0.15:false page:0.225:false change:1 page:1:true"
    );
    page.step(&[], &[], fixture_surface(0.65, false), &mut Host).unwrap();
    assert_eq!(reading(&page, &mut heard), "1 1 1 false -400,0,400 0");
}

#[test]
fn cancel_scroll_ends_active_pager_turn_and_dispatches_on_page() {
    let bytes = fixture_bytes();
    let mut page = Page::open_bytes(
        &bytes,
        Trust::App,
        &[(SlotId(2), Input::Bool(false))],
        &[],
        fixture_surface(0., false),
        &mut Host,
    )
    .unwrap();
    let mut heard = 0;
    for (at, dx, phase) in [
        (0.05, 0., Phase::Began),
        (0.07, -30., Phase::Changed),
        (0.09, -30., Phase::Changed),
    ] {
        let input = swipe_input(at, dx, 0., phase, Phase::None);
        page.step_inputs(&[], &[input], fixture_surface(at, false), &mut Host, |_, _, _| {
            Default::default()
        })
        .unwrap();
    }
    assert_eq!(reading(&page, &mut heard), "0 0 0 false -60,340,340 0 page:0.15:false");
    let cancel = TimedInput { time: 0.11, event: Touch::CancelScroll };
    page.step_inputs(&[], &[cancel], fixture_surface(0.11, false), &mut Host, |_, _, _| {
        Default::default()
    })
    .unwrap();
    assert_eq!(reading(&page, &mut heard), "0 0 0 false 0,400,400 0 page:0:false");
}
