use super::interaction::{dispatch, tests::written};
use super::motion_tests::{hosted, test_page};
use super::{Output, find, step, PageHandle};
use loom_motion::{Edges, GlideFrames, GlidePlan};
use loom_runtime::session::Input;
use std::collections::HashMap;

const FRAME: f64 = 1. / 120.;
const BEGAN: i64 = 1;
const CHANGED: i64 = 4;
const ENDED: i64 = 8;
const MAY_BEGIN: i64 = 32;

struct Read<'a>(&'a [u8]);

impl Read<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_at(N);
        self.0 = rest;
        head.try_into().unwrap()
    }
    fn byte(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take())
    }
}

#[derive(Default, Debug)]
struct Native {
    consumed: bool,
    flags: u8,
    due: f64,
    touched: u32,
    events: Vec<(u32, u8)>,
    moved: Vec<(u32, f64, u8)>,
    course: Option<(u32, Vec<f64>)>,
}

fn native(bytes: &[u8], before: &mut Option<(u32, Vec<f64>)>) -> Native {
    let mut r = Read(bytes);
    let consumed = r.byte() != 0;
    let mut n = Native { consumed, flags: r.byte(), due: r.f64(), touched: r.u32(), ..Default::default() };
    for _ in 0..r.u32() {
        n.events.push((r.u32(), r.byte()));
    }
    for _ in 0..r.u32() {
        n.moved.push((r.u32(), r.f64(), r.byte()));
    }
    if n.flags & 6 == 0 {
        *before = None;
    } else if n.flags & 32 == 0 {
        let scroll = r.u32();
        let count = if n.flags & 2 != 0 { 3 } else { 12 };
        *before = Some((scroll, (0..count).map(|_| r.f64()).collect()));
    }
    n.course = before.clone();
    assert!(r.0.is_empty());
    n
}

fn record(kind: u8, flags: u8, slid: u32, clock: [f64; 6], wheel: Option<(i64, i64, i64, [f64; 9])>) -> Vec<u8> {
    let mut bytes = b"LPN1".to_vec();
    bytes.extend([kind, flags]);
    bytes.extend(slid.to_le_bytes());
    clock.iter().for_each(|value| bytes.extend(value.to_le_bytes()));
    if let Some((phase, momentum, count, values)) = wheel {
        bytes.extend([phase as u8, momentum as u8]);
        bytes.extend((count as u32).to_le_bytes());
        bytes.extend(u32::MAX.to_le_bytes());
        values.iter().for_each(|value| bytes.extend(value.to_le_bytes()));
    }
    bytes
}

#[derive(Clone, Copy, PartialEq)]
enum Follows {
    Slides,
    Presents,
}

struct Host {
    id: u64,
    list: u32,
    offsets: HashMap<u32, f64>,
    slid: u32,
    point: f64,
    count: i64,
    pace: [f64; 2],
    replays: bool,
    rate: Option<i64>,
    now: f64,
    can_defer: bool,
    applied: f64,
    holds: bool,
    follows: Follows,
    events: Vec<(u32, u8)>,
    course: Option<(u32, Vec<f64>)>,
    heard: bool,
    quiet: bool,
    last: Native,
}

impl Drop for Host {
    fn drop(&mut self) {
        assert!(crate::free(self.id));
    }
}

fn surface(height: i64, backing: i64) -> Vec<Input<'static>> {
    [400, height, 0, 1, backing, 16, 1, 1].map(Input::Int).to_vec()
}

fn named(id: u64, name: &str) -> u32 {
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    guard.as_mut().unwrap().page.named_instance(name).unwrap()
}

fn page(source: &str) -> Host {
    host_for(test_page(source))
}

fn host_for(id: u64) -> Host {
    let id = hosted(id);
    let mut host = Host {
        id,
        list: 0,
        offsets: HashMap::new(),
        slid: 0,
        point: 100.,
        count: 0,
        pace: [0.; 2],
        replays: true,
        rate: None,
        now: 1000.,
        can_defer: false,
        applied: 0.,
        holds: true,
        follows: Follows::Slides,
        events: Vec::new(),
        course: None,
        heard: false,
        quiet: false,
        last: Native::default(),
    };
    host.present(&[]);
    host.list = named(id, "list");
    host.slid = host.list;
    host
}

fn list(rows: usize) -> Host {
    page(&format!(
        "ScrollView {{ VStack(spacing: 0) {{ for i in range({rows}) key i {{ Rect().fill(\"#ff0000\").frame(height: 40).fillWidth() }} }} }}.frame(width: 300, height: 400).id(\"list\")"
    ))
}

impl Host {
    fn layout_of(&self, scroll: u32) -> f64 {
        crate::with_page_snapshot(self.id, |s| {
            let e = s.layout.element(scroll as usize).unwrap();
            s.layout.layout.offset(e).y
        })
        .unwrap()
    }

    fn offset_of(&self, scroll: u32) -> f64 {
        self.offsets.get(&scroll).copied().unwrap_or_else(|| self.layout_of(scroll))
    }

    fn offset(&self) -> f64 {
        self.offset_of(self.list)
    }

    fn revision(&self) -> u64 {
        let handle = find::<PageHandle>(self.id).unwrap();
        let mut guard = handle.lock().unwrap();
        guard.as_mut().unwrap().page.revision().unwrap()
    }

    fn present(&mut self, scrolls: &[(u32, f64)]) {
        let surface = surface(400, 2);
        let rows: Vec<[Input<'static>; 2]> = scrolls.iter().map(|&(at, by)| [Input::Int(at.into()), Input::Double(by)]).collect();
        let rows: Vec<Input<'_>> = rows.iter().map(|row| Input::List(row)).collect();
        let packet = [b"LPI1".as_slice(), &written(&[Input::List(&surface), Input::List(&[]), Input::List(&[]), Input::List(&rows)])].concat();
        let answer = step(self.id, Some(&packet), Output::Host);
        assert_eq!(answer.state, crate::DONE);
        if answer.id != 0 {
            assert!(crate::free(answer.id));
        }
    }

    fn scroll_to(&mut self, offset: f64) {
        let by = offset - self.layout_of(self.list);
        self.present(&[(self.list, by)]);
        self.offsets.insert(self.list, offset);
    }

    fn flags(&self) -> u8 {
        u8::from(self.replays) << 4 | u8::from(self.heard) << 5
    }

    fn clock(&self) -> [f64; 6] {
        [self.now, 0., self.pace[0], self.pace[1], 2., self.offset_of(self.slid) - self.layout_of(self.slid)]
    }

    fn send(&mut self, record: &[u8]) -> bool {
        let revision = self.revision();
        let answer = dispatch(self.id, Some(record));
        assert_eq!(answer.state, crate::DONE);
        self.quiet = answer.length == 0;
        if self.quiet {
            assert_eq!(answer.id, 0);
            assert_eq!(self.revision(), revision);
            return true;
        }
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        assert_eq!(self.revision(), revision);
        let read = native(&data, &mut self.course);
        for &(scroll, offset, _) in &read.moved {
            self.offsets.insert(scroll, offset);
            self.slid = scroll;
        }
        self.events.extend(&read.events);
        self.heard = read.flags & 1 != 0;
        let moved = read.moved.clone();
        let consumed = read.consumed;
        self.last = read;
        if self.follows == Follows::Presents {
            for (scroll, offset, _) in moved {
                let layout = self.layout_of(scroll);
                let limit = self.limit(scroll);
                self.present(&[(scroll, offset.clamp(0., limit) - layout)]);
            }
        }
        consumed
    }

    fn take(&mut self) {
        let row = [Input::Text("holdRow"), Input::Int(self.list.into())];
        let command = [b"LPS1LPI1".as_slice(), &written(&row)].concat();
        let answer = dispatch(self.id, Some(&command));
        assert_eq!(answer.state, crate::DONE);
        if answer.id != 0 {
            assert!(crate::free(answer.id));
        }
    }

    fn limit(&self, scroll: u32) -> f64 {
        crate::with_page_snapshot(self.id, |s| {
            let e = s.layout.element(scroll as usize).unwrap();
            s.layout.layout.tree.max_offset(e)
        })
        .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn event(&mut self, y: f64, dy: f64, phase: i64, momentum: i64, precise: bool, time: f64) -> bool {
        let flags = self.flags() | u8::from(precise) | u8::from(self.can_defer) << 1 | u8::from(self.holds) << 2 | 1 << 3;
        let rate = self.rate.map_or(-1., |rate| rate as f64);
        let values = [self.point, y, 0., dy, 0., dy, time, self.applied, rate];
        let record = record(3, flags, self.slid, self.clock(), Some((phase, momentum, self.count, values)));
        self.send(&record)
    }

    fn wheel(&mut self, dy: f64, phase: i64) -> bool {
        let time = self.now;
        self.event(100., dy, phase, 0, true, time)
    }

    fn momentum(&mut self, dy: f64, momentum: i64) -> bool {
        let time = self.now;
        self.event(100., dy, 0, momentum, true, time)
    }

    fn coarse(&mut self, lines: f64) -> bool {
        let time = self.now;
        self.event(100., lines, 0, 0, false, time)
    }

    fn frame(&mut self) {
        let record = record(10, self.flags(), self.slid, self.clock(), None);
        self.send(&record);
    }

    fn advance(&mut self) {
        self.now += FRAME;
        self.frame();
    }

    fn framing(&self) -> bool {
        self.last.flags & 1 != 0
    }

    fn glide(&self) -> Option<&[f64]> {
        (self.last.flags & 4 != 0).then(|| &self.last.course.as_ref().unwrap().1[..])
    }

    fn flick(&mut self, delta: f64) {
        self.wheel(delta, BEGAN);
        for _ in 0..4 {
            self.advance();
            self.wheel(delta, CHANGED);
        }
        self.wheel(0., ENDED);
    }

    fn rest(&mut self) {
        for _ in 0..2000 {
            self.advance();
            if !self.framing() {
                return;
            }
        }
        panic!("the frames never stopped");
    }
}

fn plan(values: &[f64]) -> GlidePlan {
    let edges = Edges { furthest: values[5], length: values[6], bounces_at_start: values[7] != 0., bounces_at_end: values[8] != 0. };
    GlidePlan::new(values[0], values[1], values[2], edges, values[9], Some(GlideFrames::new(values[10], values[11])))
}

struct Tick {
    event: Option<(f64, f64, i64)>,
    origin: f64,
    velocity: f64,
}

fn replay(own_frames: bool, follows: Follows) {
    let text = include_str!("../../../../Tests/Fixtures/appkit-trackpad-pipeline.json");
    let root = loom_compiler::json::read(text.as_bytes(), usize::MAX, 24, false).unwrap();
    let cases = get(&root, "cases").items();
    assert_eq!(cases.len(), 25);
    let mut frames = 0;
    let mut glides = 0;
    for case in cases {
        let name = format!("{:?} own_frames={own_frames}", get(case, "id"));
        let setup = get(case, "setup");
        let momentum = get(case, "momentum");
        let samples = get(momentum, "samples");
        let ticks: Vec<Tick> = get(case, "ticks")
            .items()
            .iter()
            .map(|tick| Tick {
                event: field(tick, "eventPhase").map(|phase| {
                    (get(tick, "eventScrollingDelta").items()[1].number(), get(tick, "eventTimestamp").number(), phase.number() as i64)
                }),
                origin: get(tick, "canonicalOrigin").items()[1].number(),
                velocity: get(tick, "sharedVelocity").items()[1].number(),
            })
            .collect();
        let height = get(setup, "documentFrame").items()[3].number();
        let start = get(setup, "startOrigin").items()[1].number();
        let mut host = list((height / 40.) as usize);
        host.can_defer = own_frames;
        host.follows = follows;
        host.scroll_to(start);
        assert_eq!(host.offset(), start, "{name}");
        let settle = |host: &mut Host| {
            if own_frames {
                host.advance();
            }
        };
        let compare = |host: &Host, tick: &Tick, index: usize| {
            assert_eq!(host.offset(), tick.origin, "{name} tick {index}");
            let velocity = match (host.last.flags & 6, &host.last.course) {
                (2, Some((_, values))) => values[1],
                (4, Some((_, values))) => values[2],
                (0, None) if tick.event.is_none_or(|(_, _, phase)| phase == ENDED) => {
                    assert_eq!(tick.velocity, 0., "{name} tick {index}");
                    assert!(host.glide().is_none());
                    0.
                }
                _ => panic!("{name} tick {index}: missing velocity"),
            };
            assert!((velocity - tick.velocity).abs() <= 0.01 + tick.velocity.abs() * 1e-5, "{name} tick {index}: {velocity} {}", tick.velocity);
        };
        let first = get(setup, "initDelta").items()[1].number().round();
        host.event(100., first, BEGAN, 0, true, get(setup, "initTimestamp").number());
        settle(&mut host);
        compare(&host, &ticks[0], 0);
        let mut release = None;
        for (index, tick) in ticks.iter().enumerate().skip(1) {
            let Some((delta, time, phase)) = tick.event else {
                assert!(release.is_some(), "{name}: missing event before lift");
                compare(&host, tick, index);
                continue;
            };
            let ended = phase == ENDED;
            if ended {
                release = Some(host.now);
            }
            host.event(100., delta.round(), phase, 0, true, time);
            if !ended {
                settle(&mut host);
            }
            compare(&host, tick, index);
        }
        let release = release.unwrap();
        let destination = get(momentum, "destinationOrigin").items()[1].number();
        let per_millisecond = doubles(get(samples, "posY_ms"));
        let per_frame = doubles(get(samples, "posY_at_k_over_120s"));
        if per_millisecond.len() <= 1 {
            assert!(host.glide().is_none(), "{name}");
            assert_eq!(host.offset(), destination, "{name}");
            continue;
        }
        glides += 1;
        let values = host.glide().unwrap_or_else(|| panic!("{name}: no glide")).to_vec();
        assert_eq!(values.len(), 12, "{name}");
        assert!(per_frame.len() > 1, "{name}");
        let seed = get(momentum, "initialVelocity").items()[1].number();
        let duration = get(momentum, "durationUntilStop").number();
        assert_eq!(values[0], release, "{name}");
        assert_eq!(values[1], get(momentum, "initialOrigin").items()[1].number(), "{name}");
        assert!((values[2] - seed).abs() <= 0.01 + seed.abs() * 1e-5, "{name}");
        assert_eq!(values[4], destination, "{name}");
        assert!((values[3] - values[0] - duration).abs() <= 1e-3, "{name}");
        let live = plan(&values);
        for (k, expected) in per_millisecond.iter().enumerate() {
            assert_eq!(live.offset(release + k as f64 / 1000.), *expected, "{name} ms {k}");
        }
        for (k, position) in per_frame.iter().enumerate().skip(1) {
            host.now = release + k as f64 / 120.;
            host.frame();
            let due = (k as f64 / 120.) >= duration;
            assert!(host.glide().is_some() || due, "{name}: the glide ended early at frame {k}");
            assert_eq!(host.offset(), if due { destination } else { *position }, "{name} frame {k}");
            frames += 1;
        }
        for _ in 0..60 {
            host.advance();
        }
        assert!(host.glide().is_none(), "{name}");
        assert_eq!(host.offset(), destination, "{name} rests");
    }
    assert!(glides > 10 && frames > 1000, "{glides} {frames}");
}

use loom_compiler::Value;

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.as_record().unwrap().get(name)
}

fn get<'a>(value: &'a Value, name: &str) -> &'a Value {
    field(value, name).unwrap_or_else(|| panic!("no {name}"))
}

trait Json {
    fn items(&self) -> &[Value];
    fn number(&self) -> f64;
}

impl Json for Value {
    fn items(&self) -> &[Value] {
        self.as_list().unwrap()
    }
    fn number(&self) -> f64 {
        self.as_double().unwrap()
    }
}

fn doubles(value: &Value) -> Vec<f64> {
    let Value::String(text) = value else { panic!("{value:?}") };
    let data = loom_wire_bytes::decode_base64(text.as_bytes()).unwrap();
    data.chunks_exact(8).map(|bytes| f64::from_le_bytes(bytes.try_into().unwrap())).collect()
}

#[test]
fn the_recorded_appkit_chain_holds_when_every_event_is_applied_at_once() {
    replay(false, Follows::Slides);
}

#[test]
fn the_recorded_appkit_chain_holds_when_every_event_waits_for_its_frame() {
    replay(true, Follows::Slides);
}

#[test]
fn the_recorded_appkit_chain_holds_when_the_host_presents_each_move() {
    replay(false, Follows::Presents);
}

fn two_lists() -> Host {
    page("HStack(spacing: 0) { ScrollView { VStack(spacing: 0) { for i in range(50) key i { Rect().frame(height: 40).fillWidth() } } }.frame(width: 200, height: 400).id(\"list\")\n ScrollView { VStack(spacing: 0) { for i in range(50) key i { Rect().frame(height: 40).fillWidth() } } }.frame(width: 200, height: 400).id(\"other\") }")
}

#[test]
fn one_gesture_holds_one_scroll_and_a_new_one_takes_another() {
    let mut host = two_lists();
    let other = named(host.id, "other");
    assert!(host.wheel(-10., BEGAN));
    for x in [300., 300., 100.] {
        host.advance();
        host.point = x;
        assert!(host.wheel(-10., CHANGED));
        assert_eq!(host.last.touched, host.list);
    }
    host.point = 300.;
    host.wheel(0., ENDED);
    assert_eq!(host.last.touched, u32::MAX);
    assert!(host.offset() > 10.);
    assert_eq!(host.offset_of(other), 0.);
    host.rest();
    let first = host.offset();
    host.wheel(-10., BEGAN);
    host.advance();
    host.wheel(-10., CHANGED);
    assert!(host.offset_of(other) > 0.);
    assert_eq!(host.offset(), first);
}

#[test]
fn a_drag_rubber_bands_only_on_elastic_edges() {
    for (edges, stretches) in [("top", true), ("bottom", false)] {
        let mut host = page(&format!(
            "ScrollView {{ VStack(spacing: 0) {{ for i in range(50) key i {{ Rect().frame(height: 40).fillWidth() }} }} }}.frame(width: 300, height: 400).elastic(\"{edges}\").id(\"list\")"
        ));
        host.wheel(40., BEGAN);
        assert_eq!(host.offset() < 0., stretches, "{edges} {}", host.offset());
        assert!(host.offset() > -40.);
    }
}

#[test]
fn direct_fling_travels_as_far_as_the_layer_host() {
    use super::state_tests::{PointerPage, int, num};
    use crate::mac_display::slide_tests::accept;
    let source = r#"ScrollView { VStack(spacing: 0) { for i in range(60) key i { Rect().frame(height: 65).fillWidth() } } }.frame(width: 300, height: 400).id("list")"#;
    let lift = [(-8., 1, 0), (-14., 4, 0), (-19., 4, 0), (-22., 4, 0), (0., 8, 0)];
    let drift = [(-9., 0, 1), (-6., 0, 4), (-4., 0, 4), (-1., 0, 4), (0., 0, 8)];
    for (count, tail) in [(0, &drift[..]), (4, &drift[..]), (4, &[][..])] {
        let mut old = page(source);
        old.count = count;
        let direct = PointerPage::at_size(source, 0, [400, 400], old.now, 1 << 25);
        hosted(direct.0);
        let display = std::cell::Cell::new(0);
        let scroll = named(direct.0, "list") as usize;
        let offset = || crate::with_page_snapshot(direct.0, |s| s.layout.layout.offset(s.layout.element(scroll).unwrap()).y).unwrap();
        let show = |time| crate::border::loom_ca_present(&display, direct.0, 2., false, 0, Some(accept), time, std::ptr::null(), 0);
        show(0.);
        for (dy, phase, momentum) in lift.into_iter().chain(tail.iter().copied()) {
            old.advance();
            show(old.now);
            old.event(100., dy, phase, momentum, true, old.now);
            direct.send_at(3, [100., 100.], &[int(0), num(dy), int(phase as usize), int(momentum as usize),
                vec![2], int(0), vec![1], int(0), num(dy), int(count as usize), num(old.now)], old.now);
            show(0.);
        }
        for _ in 0..360 {
            old.advance();
            let next = show(old.now);
            assert_ne!(next, crate::FAILED);
            if !old.framing() && next & 4 == 0 { break; }
        }
        assert!(old.offset() > 100.);
        assert!((offset() - old.offset()).abs() <= 1., "count {count} direct {} old {}", offset(), old.offset());
        assert!(crate::free(display.get()));
    }
}

#[test]
fn direct_fling_goes_on_when_the_list_changes_under_it() {
    use super::state_tests::{PointerPage, int, num};
    use crate::mac_display::slide_tests::accept;
    let list = |stack: &str, first: &str, height: &str| format!(
        "state rows = 60\nScrollView {{ {stack}(spacing: 0) {{ for i in range({first}, 60 + {first}) key i {{ Rect().frame(height: {height}).fillWidth() }} }} }}.frame(width: 300, height: 400).id(\"list\")");
    let (eager, lazy) = (list("VStack", "0", "65").replace("60 + 0", "rows"), list("LazyVStack", "0", "40 + i % 5 * 20").replace("60 + 0", "rows"));
    let above = list("LazyVStack", "60 - rows", "65");
    let jumps = format!("import scroll\n{eager}").replace(".frame(width: 300", ".onChange(of: rows) { scroll.to(\"list\", \"top\", false) }.frame(width: 300");
    for (source, rows) in [(&jumps, Some(90)), (&eager, None), (&eager, Some(90)), (&eager, Some(50)), (&lazy, None), (&lazy, Some(90)), (&above, Some(70))] {
        for pull in [-8., -60.] {
            let mut old = page(source);
            (old.count, old.follows) = (4, Follows::Presents);
            let direct = PointerPage::at_size(source, 0, [400, 400], old.now, 1 << 25);
            hosted(direct.0);
            let display = std::cell::Cell::new(0);
            let scroll = named(direct.0, "list") as usize;
            let offset = || crate::with_page_snapshot(direct.0, |s| s.layout.layout.offset(s.layout.element(scroll).unwrap()).y).unwrap();
            let show = |time| crate::border::loom_ca_present(&display, direct.0, 2., false, 0, Some(accept), time, std::ptr::null(), 0);
            show(0.);
            for (dy, phase) in [(pull, 1), (pull * 1.5, 4), (pull * 2., 4), (pull * 2., 4), (0., 8)] {
                old.advance();
                show(old.now);
                old.event(100., dy, phase, 0, true, old.now);
                direct.send_at(3, [100., 100.], &[int(0), num(dy), int(phase as usize), int(0),
                    vec![2], int(0), vec![1], int(0), num(dy), int(4), num(old.now)], old.now);
                show(0.);
            }
            for frame in 0..600 {
                if frame == 5 && let Some(rows) = rows {
                    super::motion_tests::change_slot(old.id, old.now, Input::Int(rows));
                    super::motion_tests::change_slot(direct.0, old.now, Input::Int(rows));
                }
                old.advance();
                let next = show(old.now);
                assert_ne!(next, crate::FAILED);
                if frame > 5 && !old.framing() && next & 4 == 0 { break; }
            }
            let expected = if *source == jumps { 0. } else { old.offset() };
            assert!((offset() - expected).abs() <= 1., "{source} rows {rows:?} pull {pull}: direct {} old {expected}", offset());
            assert!(crate::free(display.get()));
        }
    }
}

#[test]
fn a_lift_starts_its_glide_at_the_rate_of_its_row_and_none_without_one() {
    for rate in [Some(90), None] {
        let mut host = list(200);
        (host.replays, host.rate) = (false, rate);
        host.flick(-60.);
        assert_eq!(host.glide().map(|glide| glide[11]), rate.map(|rate| 1. / rate as f64), "{rate:?}");
    }
}

#[test]
fn a_wheel_turn_rebounds_a_stretched_glide_at_the_rate_of_its_row_and_none_without_one() {
    for rate in [Some(90), None] {
        let mut host = list(200);
        (host.replays, host.rate) = (false, Some(120));
        host.flick(40.);
        host.advance();
        assert!(host.glide().is_some() && host.offset() < 0.);
        (host.can_defer, host.rate) = (true, rate);
        host.coarse(-1.);
        assert_eq!(host.glide().map(|glide| glide[11]), rate.map(|rate| 1. / rate as f64), "{rate:?}");
        assert_eq!(host.offset() < 0., rate.is_some(), "{}", host.offset());
    }
}

#[test]
fn a_touch_stops_a_glide_where_it_is() {
    let mut host = list(200);
    let handle = find::<PageHandle>(host.id).unwrap();
    let running = || handle.lock().unwrap().as_ref().unwrap().page.running_glide();
    assert!(running().is_none());
    host.flick(-60.);
    assert!(host.glide().is_some());
    assert!(running().is_some());
    for _ in 0..6 {
        host.advance();
    }
    let values = host.glide().unwrap().to_vec();
    host.now += FRAME / 2.;
    host.wheel(0., MAY_BEGIN);
    assert!(host.glide().is_none());
    assert!(running().is_none());
    assert_eq!(host.offset(), plan(&values).offset(host.now));
    let caught = host.offset();
    for _ in 0..30 {
        host.advance();
    }
    assert_eq!(host.offset(), caught);
    assert!(host.framing(), "a resting finger holds the frame rate");
}

#[test]
fn the_systems_momentum_is_dropped_and_our_own_glide_runs() {
    let mut host = list(200);
    let mut alone = list(200);
    host.flick(-30.);
    alone.flick(-30.);
    for _ in 0..10 {
        host.advance();
        alone.advance();
        assert!(host.momentum(-500., CHANGED));
        assert_eq!(host.offset(), alone.offset());
    }
    assert!(host.glide().is_some());
    let mut idle = list(200);
    assert!(idle.momentum(-500., BEGAN));
    assert_eq!(idle.offset(), 0.);
}

#[test]
fn the_end_of_the_systems_momentum_freezes_only_from_70_points_a_second() {
    for (delta, froze) in [(-10., true), (-0.25, false)] {
        let mut host = list(2000);
        host.count = 3;
        host.flick(-30.);
        host.momentum(delta, BEGAN);
        for _ in 0..6 {
            host.advance();
            host.momentum(delta, CHANGED);
        }
        let values = host.glide().unwrap().to_vec();
        host.now += FRAME / 2.;
        host.momentum(0., ENDED);
        assert_eq!(host.glide().is_none(), froze, "{delta}");
        let held = plan(&values);
        assert!((host.offset() - held.offset(host.now)).abs() <= 12.);
    }
}

#[test]
fn one_rubber_band_lasts_the_whole_gesture() {
    let mut host = list(50);
    host.wheel(10., BEGAN);
    for _ in 0..10 {
        host.advance();
        host.wheel(20., CHANGED);
    }
    let pulled = host.offset();
    assert!(pulled < -5. && pulled > -150., "{pulled}");
    host.can_defer = true;
    host.wheel(0., CHANGED);
    for _ in 0..3 {
        host.now += 0.2;
        host.frame();
        assert!(host.glide().is_none() && host.offset() == pulled, "a held band waits for the lift");
    }
    host.can_defer = false;
    host.advance();
    host.wheel(-20., CHANGED);
    assert!(host.offset() < pulled * 0.8, "pushing back retraces the band: {}", host.offset());
    for _ in 0..9 {
        host.advance();
        host.wheel(-20., CHANGED);
    }
    assert!(host.offset().abs() <= 2., "{}", host.offset());
    for _ in 0..10 {
        host.advance();
        host.wheel(20., CHANGED);
    }
    assert!((host.offset() - pulled).abs() <= 2., "{} {pulled}", host.offset());
    host.wheel(0., ENDED);
    assert!(host.glide().is_some(), "a stretched band returns by a glide");
    host.rest();
    assert_eq!(host.offset(), 0.);
}

#[test]
fn a_change_of_limits_moves_the_running_glide() {
    let mut host = page("state rows = 200\non shrink() { rows = 30 }\nScrollView { VStack(spacing: 0) { for i in range(rows) key i { Rect().frame(height: 40).fillWidth() } } }.frame(width: 300, height: 400).id(\"list\")");
    host.flick(-60.);
    host.advance();
    let before = host.glide().unwrap().to_vec();
    assert_eq!(before[5], 7600.);
    assert!(before[4] > 800., "{}", before[4]);
    super::motion_tests::change_slot(host.id, 0., Input::Int(30));
    assert_eq!(host.limit(host.list), 800.);
    host.advance();
    let after = host.glide().unwrap().to_vec();
    assert_eq!(after[5], 800.);
    host.rest();
    assert_eq!(host.offset(), 800.);
}

#[test]
fn a_coarse_wheel_moves_24_points_a_line_once_a_frame() {
    let mut host = list(200);
    host.coarse(-1.);
    assert_eq!(host.offset(), 24.);
    assert!(!host.framing());
    host.can_defer = true;
    host.now += 1.;
    host.coarse(-1.);
    host.coarse(-1.);
    assert_eq!(host.offset(), 24.);
    assert!(host.framing());
    host.advance();
    assert_eq!(host.offset(), 72.);
    assert_eq!(host.last.moved.len(), 1);
    host.rest();
    assert_eq!(host.offset(), 72.);
}

#[test]
fn a_coarse_wheel_catches_a_glide() {
    let mut host = list(200);
    host.flick(-60.);
    host.advance();
    let at = host.offset();
    host.can_defer = true;
    host.coarse(-1.);
    assert!(host.glide().is_none(), "the wheel stops the glide before its frame");
    assert_eq!(host.offset(), at);
    host.advance();
    assert_eq!(host.offset(), at + 24.);
}

#[test]
fn a_lift_without_a_fling_ends_the_live_scroll_after_50_milliseconds() {
    let mut host = list(200);
    host.wheel(-2., BEGAN);
    assert_eq!(host.events, [(host.list, 3)]);
    host.now += 1.;
    host.wheel(0., CHANGED);
    host.now += 1.;
    host.wheel(0., ENDED);
    assert!(host.glide().is_none());
    assert_eq!(host.last.due, host.now + 0.05);
    host.now += 0.049;
    host.frame();
    assert_eq!(host.events.len(), 1);
    host.now += 0.0011;
    host.frame();
    assert_eq!(host.events, [(host.list, 3), (host.list, 2)]);
    host.wheel(0., BEGAN);
    host.wheel(-20., CHANGED);
    host.wheel(0., ENDED);
    let end = host.now + 0.05;
    assert_eq!(host.last.due, end);
    host.momentum(-30., BEGAN);
    assert_eq!(host.last.due, end);
    host.now = end;
    host.frame();
    assert_eq!(host.events, [(host.list, 3), (host.list, 2), (host.list, 3), (host.list, 2)]);
}

#[test]
fn a_glide_ends_the_live_scroll_when_it_rests() {
    let mut host = list(200);
    host.flick(-30.);
    assert_eq!(host.events, [(host.list, 3)]);
    host.now += 0.06;
    host.frame();
    assert_eq!(host.events.len(), 1);
    host.rest();
    assert_eq!(host.events, [(host.list, 3), (host.list, 2)]);
}

#[test]
fn a_wheel_is_live_until_it_rests() {
    let mut host = page("on liveScroll() {}\nScrollView { VStack(spacing: 0) { for i in range(200) key i { Rect().frame(height: 40).fillWidth() } } }.frame(width: 300, height: 400).id(\"list\")");
    host.coarse(-1.);
    assert_eq!(host.events, [(host.list, 1)]);
    host.now += 0.08;
    host.coarse(-1.);
    host.now += 0.08;
    host.frame();
    assert_eq!(host.events.len(), 1);
    host.now += 0.03;
    host.frame();
    assert_eq!(host.events, [(host.list, 1), (host.list, 0)]);
}

#[test]
fn a_move_of_the_hosts_own_drops_the_glide() {
    for follows in [Follows::Slides, Follows::Presents] {
        let mut host = list(200);
        host.follows = follows;
        host.flick(-60.);
        host.advance();
        host.take();
        host.scroll_to(100.);
        host.slid = host.list;
        host.advance();
        assert!(host.glide().is_none());
        assert_eq!(host.offset(), 100.);
        host.wheel(-2., BEGAN);
        host.advance();
        host.wheel(-2., CHANGED);
        assert!(host.offset() > 100. && host.offset() < 110., "{}", host.offset());
    }
}

#[test]
fn a_move_from_a_stretched_edge_to_that_edge_drops_the_glide() {
    let mut host = list(50);
    host.wheel(40., BEGAN);
    for _ in 0..5 {
        host.advance();
        host.wheel(60., CHANGED);
    }
    host.wheel(0., ENDED);
    host.advance();
    assert!(host.glide().is_some() && host.offset() < 0.);
    host.take();
    host.offsets.insert(host.list, 0.);
    host.advance();
    assert!(host.glide().is_none());
    assert_eq!(host.offset(), 0.);
    for _ in 0..30 {
        host.advance();
        assert!(host.last.moved.is_empty());
    }
}

#[test]
fn content_shifted_by_a_request_carries_the_glide() {
    let mut host = list(200);
    host.flick(-60.);
    host.advance();
    let rest = host.glide().unwrap()[4];
    let shown = host.offset();
    host.scroll_to(shown + 400.);
    host.slid = host.list;
    host.advance();
    let after = host.glide().expect("the glide goes on");
    assert!((after[4] - rest - 400.).abs() < 1., "{} {rest}", after[4]);
    assert!(host.offset() > shown + 400.);
}

#[test]
fn a_page_without_native_loops_hears_no_native_wheel_and_scrolls_as_before() {
    let source = "ScrollView { VStack(spacing: 0) { for i in range(50) key i { Rect().frame(height: 40).fillWidth() } } }.frame(width: 300, height: 400).id(\"list\")";
    let mut host = Host { id: test_page(source), list: 0, offsets: HashMap::new(), slid: 0, point: 100., count: 0, pace: [0.; 2], replays: true, rate: None, now: 1., can_defer: false, applied: 0., holds: true, follows: Follows::Slides, events: Vec::new(), course: None, heard: false, quiet: false, last: Native::default() };
    host.present(&[]);
    host.list = named(host.id, "list");
    use Input::{Bool, Int, List};
    let native = record(3, 9, host.list, [1., 0., 0., 0., 2., 0.], Some((BEGAN, 0, 1, [100., 100., 0., -10., 0., -10., 0., 0., -1.])));
    assert_ne!(dispatch(host.id, Some(&native)).state, crate::DONE);
    assert_eq!(host.layout_of(host.list), 0.);
    let surface = surface(400, 2);
    let rows = [List(&[Int(3), Int(100), Int(100), Int(0), Int(-10), Int(0), Int(0), Bool(true), Int(0), Bool(false)])];
    let written = written(&[List(&surface), List(&[]), List(&[Int(0), Int(0), Int(0)]), List(&rows)]);
    let plain = dispatch(host.id, Some(&[b"LPI1".as_slice(), &written].concat()));
    assert_eq!(plain.state, crate::DONE);
    assert!(crate::free(plain.id));
    assert_eq!(host.layout_of(host.list), 10.);
}

#[test]
fn deferred_events_answer_nothing_until_something_changes() {
    let mut host = list(200);
    host.can_defer = true;
    host.wheel(-10., BEGAN);
    host.advance();
    let expiry = |host: &Host| host.course.as_ref().unwrap().1[2];
    let told = expiry(&host);
    for _ in 0..5 {
        host.now += 0.001;
        assert!(host.wheel(-10., CHANGED) && host.quiet);
    }
    host.advance();
    assert!(!host.quiet && !host.last.moved.is_empty() && expiry(&host) > told);
    host.wheel(-10., CHANGED);
    assert!(host.quiet);
    (host.heard, host.course) = (false, None);
    host.now += 0.001;
    host.wheel(-10., CHANGED);
    assert!(!host.quiet && host.framing() && host.last.flags & 34 == 2 && host.course.is_some());
    host.wheel(-10., CHANGED);
    assert!(host.quiet);
    host.wheel(0., ENDED);
    assert!(!host.quiet && host.glide().is_some());
}

#[test]
fn a_malformed_record_is_refused_and_changes_nothing() {
    let mut host = list(50);
    let clock = [host.now, 0., 0., 0., 2., 0.];
    let values = [100., 100., 0., -10., 0., -10., host.now, 0., -1.];
    let good = record(3, 9, host.list, clock, Some((BEGAN, 0, 1, values)));
    let mut bad = vec![good[..good.len() - 1].to_vec(), [&good[..], &[0]].concat(), record(4, 0, host.list, clock, None), record(10, 1, host.list, clock, None), record(3, 128, host.list, clock, Some((BEGAN, 0, 1, values)))];
    for at in 0..6 {
        let mut clock = clock;
        clock[at] = f64::NAN;
        bad.push(record(3, 9, host.list, clock, Some((BEGAN, 0, 1, values))));
    }
    for at in 0..9 {
        let mut values = values;
        values[at] = f64::INFINITY;
        bad.push(record(3, 9, host.list, clock, Some((BEGAN, 0, 1, values))));
    }
    for record in bad {
        assert_ne!(dispatch(host.id, Some(&record)).state, crate::DONE, "{record:?}");
    }
    assert_eq!(host.offset(), 0.);
    assert!(host.send(&good) && host.offset() == 10.);
}

#[test]
fn a_frame_inside_the_prepared_range_needs_no_present() {
    use crate::mac_display::slide_tests::{presented, slides};
    let mut host = list(50);
    let presenter = presented(host.id);
    let revision = host.revision();
    host.wheel(10., BEGAN);
    for _ in 0..10 {
        host.advance();
        host.wheel(20., CHANGED);
        let distance = (host.offset() * 2.).round() / 2.;
        assert_eq!(slides(presenter, host.id, host.list, distance), Some(true), "{distance}");
    }
    host.wheel(0., ENDED);
    while host.glide().is_some() {
        host.advance();
        let distance = (host.offset() * 2.).round() / 2.;
        assert_eq!(slides(presenter, host.id, host.list, distance), Some(true), "{distance}");
    }
    host.present(&[]);
    assert_eq!(host.revision(), revision);
    assert_eq!(host.layout_of(host.list), 0.);
    assert!(crate::free(presenter));
}

#[test]
fn a_slide_in_the_middle_of_a_list_needs_no_present() {
    use crate::mac_display::slide_tests::{presented, slides};
    let mut host = list(100);
    host.scroll_to(1560.);
    host.scroll_to(1600.);
    host.slid = host.list;
    let presenter = presented(host.id);
    let revision = host.revision();
    let slid = |host: &Host| {
        let distance = ((host.offset() - host.layout_of(host.list)) * 2.).round() / 2.;
        assert!(distance != 0., "{distance}");
        assert_eq!(slides(presenter, host.id, host.list, distance), Some(true), "{distance}");
    };
    host.wheel(-2., BEGAN);
    for _ in 0..4 {
        host.advance();
        host.wheel(-12., CHANGED);
        slid(&host);
    }
    host.wheel(0., ENDED);
    for _ in 0..8 {
        host.advance();
        slid(&host);
    }
    assert!(host.glide().is_some() && host.offset() > 1650. && host.offset() < 2400., "{}", host.offset());
    assert_eq!(host.revision(), revision);
    assert_eq!(host.layout_of(host.list), 1600.);
    assert!(crate::free(presenter));
}

#[test]
fn a_scroll_asked_for_takes_a_stretched_glide_down() {
    let mut host = list(50);
    host.wheel(40., BEGAN);
    for _ in 0..5 {
        host.advance();
        host.wheel(60., CHANGED);
    }
    host.wheel(0., ENDED);
    host.advance();
    assert!(host.glide().is_some() && host.offset() < 0.);
    let request = crate::scroll::request("list", 0, "bottom", 0., false, f64::NAN).unwrap();
    super::request_scroll(host.id, request, None, true).unwrap();
    host.advance();
    assert!(host.glide().is_none());
}

#[test]
fn frames_are_held_a_tenth_of_a_second_and_half_a_second_under_a_finger() {
    let mut host = list(200);
    host.can_defer = true;
    host.coarse(-1.);
    host.advance();
    host.now += 0.08;
    host.frame();
    assert!(host.framing());
    host.now += 0.02;
    host.frame();
    assert!(!host.framing());
    host.now += 1.;
    host.wheel(-2., BEGAN);
    host.advance();
    host.now += 0.45;
    host.frame();
    assert!(host.framing());
    host.now += 0.06;
    host.frame();
    assert!(!host.framing());
}

#[test]
fn a_step_is_direct_three_quarters_of_a_frame_after_the_last_direct_one() {
    let mut host = list(200);
    host.can_defer = true;
    host.pace = [1. / 60., 1.];
    host.wheel(-2., BEGAN);
    assert_eq!(host.offset(), 2.);
    host.now += 0.013;
    host.wheel(-2., CHANGED);
    assert_eq!(host.offset(), 4.);
    host.now += 0.012;
    host.wheel(-2., CHANGED);
    assert_eq!(host.offset(), 4.);
    host.advance();
    assert_eq!(host.offset(), 6.);
}

#[test]
fn the_hosts_slow_step_holds_the_queued_deltas_for_the_frame() {
    let mut host = list(200);
    host.can_defer = true;
    host.pace = [1. / 60., 1.];
    host.wheel(-2., BEGAN);
    host.now += 0.02;
    host.applied = host.now;
    host.wheel(-2., CHANGED);
    assert_eq!(host.offset(), 2.);
    host.advance();
    assert_eq!(host.offset(), 4.);
}

#[test]
fn a_moved_plan_resynchronizes_the_momentum_like_appkit() {
    let text = include_str!("../../../../Tests/Fixtures/swift-glide.json");
    let root = loom_compiler::json::read(text.as_bytes(), usize::MAX, 24, false).unwrap();
    let recorded = get(&root, "translated").items();
    let cases: [[f64; 5]; 6] = [
        [1000.25, 2800., 20000., 37.4, 20037.4], [1000., 2800., 20000., 0., 1600.], [9000., 4000., 9500., 120.5, 9620.5],
        [2000., -3000., 20000., -44.5, 20000.], [500., 40000., 200000., 12.25, 200012.25], [300., -900., 5000., 0., 9000.],
    ];
    assert_eq!(recorded.len(), cases.len());
    for (model, [from, velocity, furthest, distance, limit]) in recorded.iter().zip(cases) {
        let first = plan(&[10., from, velocity, 0., 0., furthest, 400., 1., 1., 2., 10., 1. / 120.]);
        let moved = first.translated(distance, limit);
        let name = format!("{from} {velocity} {distance}");
        assert_eq!(moved.anchor(), get(model, "origin").number(), "{name}");
        assert_eq!(moved.momentum().input().velocity, get(model, "velocity").number(), "{name}");
        assert_eq!(moved.anchor_time(), first.anchor_time(), "{name}");
        assert!((moved.finish() - 10. - get(model, "durationUntilStop").number()).abs() <= 1e-12, "{name}");
        assert_eq!(moved.rest(), get(model, "destinationOrigin").number(), "{name}");
        for (i, position) in get(model, "positions").items().iter().enumerate() {
            assert_eq!(moved.offset(10. + i as f64 / 1000.), position.number(), "{name} ms {i}");
        }
    }
}

#[test]
fn the_end_of_momentum_does_not_advance_into_a_bounce() {
    let first = plan(&[0., 1500., 3000., 0., 0., 1600., 400., 1., 1., 2., 0., 1. / 120.]);
    let bounce = first.bounce_time().unwrap();
    assert_eq!(first.momentum_end_sample_time(bounce - 1e-6), bounce - 1e-6);
    assert_eq!(first.momentum_end_sample_time(bounce), bounce);
}

#[test]
fn the_period_of_a_link_is_clamped_and_the_period_of_a_timer_is_kept() {
    use super::interaction::native_scroll_record;
    let read = |flags, period| {
        let clock = [1., 1.01, period, 1., 2., 0.];
        let wheel = [100., 100., 0., -10., 0., -10., 1., 0., -1.];
        let frame = native_scroll_record(&record(10, flags, u32::MAX, clock, None)[4..]).map(|input| input.clock.frame_period);
        let turned = native_scroll_record(&record(3, flags, u32::MAX, clock, Some((BEGAN, 0, 1, wheel)))[4..]).map(|input| input.clock.frame_period);
        assert_eq!(frame, turned);
        frame
    };
    for period in [f64::NEG_INFINITY, -1., 0., 1e-4, 1. / 480., 1. / 60., 0.1, 0.2, 3., f64::INFINITY] {
        assert_eq!(read(64, period), Some(loom_animation_clock::clamped_frame_period(period)));
        assert_eq!(read(0, period), Some(period).filter(|period| period.is_finite()));
    }
    assert_eq!([read(64, f64::NAN), read(0, f64::NAN)], [None, None]);
}

fn layer_list(modifier: &str, rows: usize) -> Host {
    let document = super::motion_tests::test_document(&layer_source(modifier, rows));
    host_for(super::host::tests::hosted_surface(&document, 0, 0))
}

fn layer_source(modifier: &str, rows: usize) -> String {
    format!(r#"
        state name = "x"
        ScrollView {{
            VStack(spacing: 0) {{
                for i in range(4) {{ Text("Row \(i)").frame(height: 40).fillWidth().id("r\(i)") }}
                TextField("Name", text: $name).frame(height: 30).fillWidth().id("name")
                for i in range({rows}) {{ Text("Tail \(i)").frame(height: 40).fillWidth() }}
            }}
        }}{modifier}.frame(width: 300, height: 400).id("list")
    "#)
}

#[test]
fn layer_scroll_page_down_and_track_click_allow_for_both_insets() {
    use Input::{Bool, Int, Text};
    let mut page = super::stage::Stage::open(&layer_source(".contentInsets(top: 136, bottom: 20)", 60));
    page.size = [300., 400.];
    page.on_mac = true;
    page.draw(0., &[]);
    page.events([0., 0.], &[&[Int(4), Text("pagedown"), Bool(true)]]);
    page.draw(0., &[]);
    assert_eq!(page.offset("list"), 220.);
    page.click([295., 390.]);
    assert_eq!(page.offset("list"), 440.);
}

#[test]
fn layer_scroll_unwinds_a_stretch_before_scrolling() {
    let mut host = layer_list("", 60);
    host.wheel(0., BEGAN);
    host.wheel(60., CHANGED);
    assert!(host.offset() < 0.);
    host.wheel(-60., CHANGED);
    assert!(host.offset().abs() <= 0.5);
    host.wheel(-30., CHANGED);
    assert!((host.offset() - 30.).abs() <= 0.5);
}

#[test]
fn layer_scroll_stretches_only_the_enabled_edge() {
    let mut bottom = layer_list(r#".elastic("bottom")"#, 60);
    bottom.wheel(0., BEGAN);
    bottom.wheel(80., CHANGED);
    assert_eq!(bottom.offset(), 0.);
    let limit = bottom.limit(bottom.list);
    bottom.scroll_to(limit);
    bottom.wheel(-80., CHANGED);
    assert!(bottom.offset() > limit + 2.);
    let mut none = layer_list(r#".elastic("none")"#, 60);
    none.wheel(0., BEGAN);
    none.wheel(80., CHANGED);
    assert_eq!(none.offset(), 0.);
}

#[test]
fn layer_scroll_short_list_bounces_only_under_the_trackpad() {
    let mut host = layer_list("", 2);
    crate::with_page_snapshot(host.id, |snapshot| {
        let list = snapshot.layout.element(host.list as usize).unwrap();
        let tree = &snapshot.layout.layout.tree;
        assert!(tree.content(list).height <= tree.n(list).frame.height);
    }).unwrap();
    host.wheel(0., BEGAN);
    host.wheel(80., CHANGED);
    assert!(host.offset() < -2.);
    host.wheel(0., ENDED);
    for _ in 0..120 {
        host.advance();
    }
    assert_eq!(host.offset(), 0.);
    host.coarse(3.);
    assert_eq!(host.offset(), 0.);
}

#[test]
fn layer_scroll_stretch_crosses_the_dead_zone_between_twelve_and_sixteen() {
    let mut host = layer_list("", 60);
    host.wheel(0., BEGAN);
    for _ in 0..3 {
        host.wheel(4., CHANGED);
    }
    assert_eq!(host.offset(), 0.);
    host.wheel(4., CHANGED);
    assert_eq!(host.offset(), -1.);
}

#[test]
fn layer_scroll_rubber_bands_from_the_first_delta_on_each_drag() {
    let mut host = layer_list("", 60);
    for _ in 0..2 {
        host.wheel(0., MAY_BEGIN);
        host.wheel(4., BEGAN);
        for _ in 0..49 {
            host.wheel(4., CHANGED);
        }
        let expected = -(400_f64 * (1. - 1. / (1. + 0.075 * 200. / 400.))).floor();
        assert_eq!(host.offset(), expected);
        host.wheel(0., ENDED);
        for _ in 0..120 {
            host.advance();
        }
        assert_eq!(host.offset(), 0.);
    }
}
