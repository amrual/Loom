use super::{PointerPage, ask, commands, host, int, list, motion_tests, num, open_hosted, text};
use crate::page::{PageHandle, with_page_snapshot};
use loom_runtime::{layout::tree::Kind, session::Input};

macro_rules! fixture {
    ($id:literal) => { include_str!(concat!("../../../../../Tests/Fixtures/row-pin-", $id, ".loom")) };
}

fn take<const N: usize>(input: &mut &[u8]) -> [u8; N] {
    let (bytes, rest) = input.split_first_chunk().unwrap();
    *input = rest;
    *bytes
}

fn surface(now: f64, scale: f64, flags: usize) -> Vec<u8> {
    list(&[int(200), int(300), num(now), num(scale), int(1), int(flags), vec![0], int(0)])
}

fn page(source: &str, draws: bool) -> u64 {
    extern "C" fn noop(_: u64, _: u32, _: u64, _: usize) {}
    let mode = if draws { "drawsPins" } else { "rawInputs" };
    let config = commands(&[list(&[]), vec![7, 0, 0, 0, 0], vec![0], vec![2], text(mode)]);
    let doc = motion_tests::test_document(source);
    let page = open_hosted(Some(&doc), 2, Some(&config), host::Asker::new(0, noop));
    assert_eq!(page.state, crate::DONE);
    ask(page.id, &[text("render"), surface(1., 1., 0), list(&[])]).unwrap();
    page.id
}

#[path = "../row_pin_behavior_tests.rs"]
mod row_pin_behavior_tests;

struct Pair {
    source: Option<PointerPage>,
    overlay: u64,
    scroll: usize,
    offset: f64,
    now: f64,
    scale: f64,
    flags: usize,
    native: bool,
    keep_departing: bool,
}

impl Drop for Pair {
    fn drop(&mut self) {
        crate::free(self.overlay);
    }
}

impl Pair {
    fn new(overlay: &str, native: bool) -> Self {
        Self::over(&fixture!("source-list").replace("__rows__", "400"), overlay, native)
    }

    fn over(list: &str, overlay: &str, native: bool) -> Self {
        Self::with_overlay(list, page(overlay, !native), native)
    }

    fn with_overlay(list: &str, overlay: u64, native: bool) -> Self {
        let source = PointerPage::at_size(list, 0, [200, 300], 1., 0);
        let scroll = with_page_snapshot(source.0, |s| s.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap();
        Self { source: Some(source), overlay, scroll, offset: 0., now: 1., scale: 1., flags: 0, native, keep_departing: false }
    }

    fn follow(&self, holding: bool, duration: f64) -> Vec<u8> {
        self.show(self.overlay, holding, duration)
    }

    fn show(&self, overlay: u64, holding: bool, duration: f64) -> Vec<u8> {
        let release = if duration > 0. { list(&[num(duration), int(0), int(0), int(1), int(1)]) } else { vec![0] };
        let native = if self.native { list(&[int(self.scroll), num(self.offset), vec![1], vec![if self.keep_departing { 2 } else { 1 }], list(&[]), list(&[])]) } else { vec![0] };
        let pins = list(&[int(self.source.as_ref().map_or(0, |p| p.0 as usize)), vec![if holding { 2 } else { 1 }], release, native]);
        ask(overlay, &[text("render"), surface(self.now, self.scale, self.flags), list(&[]), pins]).unwrap()
    }

    fn scroll(&mut self, offset: f64) {
        self.now += 0.01;
        let moves = list(&[list(&[int(self.scroll), num(offset - self.offset)])]);
        let source = self.source.as_ref().unwrap().0;
        ask(source, &[text("render"), surface(self.now, self.scale, 0), moves]).unwrap();
        assert_eq!(with_page_snapshot(source, |s| s.layout.layout.offset(s.layout.element(self.scroll).unwrap()).y), Some(offset));
        self.offset = offset;
    }

    fn at(&mut self, offset: f64) -> Vec<u8> {
        self.scroll(offset);
        self.follow(false, 0.)
    }

    fn y(&self, name: &str) -> f64 {
        motion_tests::rect(self.overlay, name).y
    }

    fn log(&self) -> Vec<u8> {
        ask(self.overlay, &[text("read"), int(0)]).unwrap()
    }

    fn wake(&self, name: &str) -> Option<f64> {
        let result = crate::page::queries::query(self.overlay, &[Input::Text(name), Input::Double(self.now)]).unwrap();
        (!result.is_empty()).then(|| f64::from_le_bytes(result.try_into().unwrap()))
    }

    fn motion(&self) -> (bool, f64) {
        let data = super::read(crate::page::motion(self.overlay)).unwrap();
        (data[0] & 1 != 0, f64::from_le_bytes(data[1..9].try_into().unwrap()))
    }

    fn native_motion(&self, bytes: &[u8], name: &str) -> (Option<(f64, f64)>, Vec<(f64, f64)>) {
        let handle = crate::find::<PageHandle>(self.overlay).unwrap();
        let guard = handle.lock().unwrap();
        let page = &guard.as_ref().unwrap().page;
        let id = page.session().instances()[page.named_instance(name).unwrap() as usize].identity.0;
        let mut data = &bytes[20..];
        let [flags] = take::<1>(&mut data);
        assert_eq!(flags & 12, 0);
        let _offset = take::<8>(&mut data);
        if flags & 128 == 0 { return (None, vec![]) }
        for _ in 0..u32::from_le_bytes(take(&mut data)) {
            let layer = u64::from_le_bytes(take(&mut data));
            let distance = f64::from_le_bytes(take(&mut data));
            let hop = (distance != 0.).then(|| (distance, f64::from_le_bytes(take(&mut data))));
            if hop.is_some() {
                assert_eq!(std::array::from_fn(|_| f64::from_le_bytes(take(&mut data))), [0.5, 1. + 0.4 / 3., 1., 1.]);
            }
            assert_eq!(take::<1>(&mut data), [0]);
            let begin = f64::from_le_bytes(take(&mut data));
            let release = (0..u32::from_le_bytes(take(&mut data))).map(|_| {
                (f64::from_le_bytes(take(&mut data)) + begin / 0.2, f64::from_le_bytes(take(&mut data)))
            }).collect();
            assert_eq!(u32::from_le_bytes(take(&mut data)), 0);
            if layer == id { return (hop, release) }
        }
        panic!("missing layer for {name}")
    }

    fn count(&self) -> usize {
        let handle = crate::find::<PageHandle>(self.overlay).unwrap();
        let guard = handle.lock().unwrap();
        guard.as_ref().unwrap().page.pin_scroll().unwrap().local.len()
    }
}

#[test]
fn scrolling_frames_do_not_report_individual_pin_coordinates() {
    for native in [false, true] {
        let size = if native { 29 } else { 21 };
        let mut pair = Pair::new(fixture!("bottom-level"), native);
        pair.at(0.);
        for i in 1..=80 { assert_eq!(pair.at(f64::from(i) * 8.).len(), size); }
        let mut leaders = Pair::new(fixture!("leader-switch"), native);
        leaders.at(440.);
        let frames = |pair: &mut Pair| {
            for _ in 0..24 {
                pair.now += 1. / 60.;
                assert_eq!(pair.follow(false, 0.).len(), size);
            }
        };
        let hop = leaders.at(460.);
        assert_eq!(hop[20] & 129, if native { 128 } else { 0 });
        frames(&mut leaders);
        assert_eq!(leaders.follow(true, 0.).len(), size);
        leaders.scroll(520.);
        assert_eq!(leaders.follow(true, 0.).len(), size);
        let release = leaders.follow(false, 0.2);
        assert_eq!(release[20] & 129, if native { 128 } else { 0 });
        frames(&mut leaders);
        let mut rows = Pair::new(fixture!("window"), native);
        rows.at(0.);
        let replaced = rows.at(10_000.);
        if native { assert_eq!(replaced[24] & 129, 1); } else { assert_eq!(replaced.len(), 25); }
        assert_eq!(rows.at(10_001.).len(), size);
        assert_eq!(leaders.motion(), (false, f64::INFINITY));
    }
}

#[test]
fn only_independent_layers_follow_the_prepared_fling() {
    use loom_runtime::display::{Effect, Step};

    let mut pair = Pair::new(r#"
        ZStack(alignment: .topLeading) {
            Rect().fill(.accent).frame(height: 20).fillWidth().rowPin(from: 10, to: 19, line: 8.5).id("day")
            Rect().fill(.accent).frame(height: 20).fillWidth().rowPin(from: 11, to: 19, line: 8.5, level: 1).id("topic")
        }.fillWidth().fillHeight()
    "#, false);
    for offset in [400., 421., 495., 520., 990., 500., 440.] {
        pair.at(offset);
        let y = pair.y("day");
        with_page_snapshot(pair.overlay, |s| {
            let scene = s.display.drawing().unwrap();
            let mut moving = scene.commands.iter().enumerate().filter_map(|(at, command)| {
                let (bounds, origin) = scene.pin_motion(at)?;
                let Step::Group { effect: Effect::Transform(t), .. } = command.step else { panic!() };
                Some((bounds, origin + t.ty))
            });
            let (bounds, sampled) = moving.next().unwrap();
            assert_eq!(bounds.start, 500.);
            assert_eq!(bounds.shift(offset, pair.scale), y);
            assert_eq!(sampled, y);
            assert!(moving.next().is_none());
        }).unwrap();
    }
}

#[test]
fn a_pinned_media_hit_returns_the_existing_local_point() {
    let mut pair = Pair::new(r#"
        ZStack(alignment: .topLeading) {
            ZStack { Media("nested").fillWidth().fillHeight() }.frame(height: 30).fillWidth().rowPin(from: 10, until: nil, line: 8)
        }.fillWidth().fillHeight()
    "#, false);
    let target = |id, y| crate::page::queries::query(id, &[Input::Text("hostTargets"), Input::Double(50.),
        Input::Double(y), Input::Null, Input::List(&[])]).unwrap();
    for (offset, y) in [(300., 210.), (500., 18.), (350., 160.)] {
        pair.at(offset);
        let reply = target(pair.overlay, y);
        assert_eq!(reply.len(), 37);
        assert_eq!(reply[20] & 8, 8);
        assert_eq!(&reply[21..29], &50_f64.to_le_bytes());
        assert_eq!(&reply[29..], &10_f64.to_le_bytes());
    }
    let id = i64::from_le_bytes(target(pair.overlay, 160.)[12..20].try_into().unwrap());
    assert_eq!(pair.at(310.).len(), 21);
    for (y, local, captured) in [(210., 20_f64, true), (245., 55., true), (245., 55., false)] {
        let reply = crate::page::queries::query(pair.overlay, &[Input::Text("hostTargets"), Input::Double(50.),
            Input::Double(y), Input::Null, Input::List(&[]), Input::List(&[Input::Int(id)]), Input::Bool(captured)]).unwrap();
        assert_eq!(reply.len(), 37);
        assert_eq!(&reply[12..20], &id.to_le_bytes());
        assert_eq!(reply[20], 8 | 16);
        assert_eq!(&reply[29..], &local.to_le_bytes());
    }
    pair.source = None;
    pair.follow(false, 0.);
    assert_eq!(target(pair.overlay, 10.).len(), 21);
}

#[test]
fn a_recycled_window_binds_only_new_pins() {
    let mut pair = Pair::new(fixture!("window"), true);
    let mut ids = std::collections::HashSet::new();
    let mut partial = 0;
    for step in (0..120).chain((0..120).rev()) {
        let bytes = pair.at(step as f64 * 75.);
        if bytes.len() == 29 { continue }
        let mut data = &bytes[24..];
        let [flags] = take::<1>(&mut data);
        assert_eq!(flags & 129, 1);
        if flags & 8 != 0 { take::<4>(&mut data); }
        take::<16>(&mut data);
        let mut current = std::collections::HashSet::new();
        let mut created = 0;
        for _ in 0..u32::from_le_bytes(take(&mut data)) {
            let id = u64::from_le_bytes(take(&mut data));
            assert!(current.insert(id));
            take::<4>(&mut data);
            let kept = u32::from_le_bytes(take(&mut data)) == u32::MAX;
            assert_eq!(kept, ids.contains(&id));
            if kept { continue }
            created += 1;
            take::<8>(&mut data);
            for _ in 0..u32::from_le_bytes(take(&mut data)) {
                take::<8>(&mut data);
                let [kind] = take::<1>(&mut data);
                take::<8>(&mut data);
                if kind & 2 != 0 { take::<24>(&mut data); }
            }
        }
        assert!(data.is_empty());
        assert_eq!(current.len(), pair.count());
        if current.len() > 1 && created == 1 && current.len() == ids.len() { partial += 1; }
        ids = current;
    }
    assert!(partial > 10);
}

#[test]
fn an_uninterrupted_native_glide_is_installed_just_once() {
    let mut pair = Pair::new(r#"
        state key = 2
        ZStack { Rect().frame(width: 40, height: 20).rowPin(from: key, until: nil, line: 8).id("pin") }.fillWidth().fillHeight()
    "#, true);
    pair.at(400.);
    let glide = |begin: f64, end: f64| {
        let native = list(&[int(pair.scroll), num(pair.offset), vec![2], vec![1],
            list(&[num(begin), num(end)]), list(&[num((begin - end) * 800.), num(0.)])]);
        let pins = list(&[int(pair.source.as_ref().unwrap().0 as usize), vec![1], vec![0], native]);
        ask(pair.overlay, &[text("render"), surface(begin, pair.scale, 0), list(&[]), pins]).unwrap()
    };
    assert_eq!(glide(2., 2.5)[20] & 129, 128);
    for i in 1..30 {
        assert_eq!(glide(2. + f64::from(i) / 60., 2.5).len(), 29);
    }
    assert_eq!(glide(2.5, 3.)[20] & 129, 128);
    ask(pair.overlay, &[text("send"), num(2.75), list(&[int(0), int(0), int(10)])]).unwrap();
    let updated = glide(2.75, 3.);
    assert_eq!(pair.y("pin"), 100.);
    assert_eq!(updated[20] & 129, 129);
    let mut motion = &updated[29..];
    assert_eq!(u32::from_le_bytes(take(&mut motion)), 1);
    take::<8>(&mut motion);
    assert_eq!(f64::from_le_bytes(take(&mut motion)), 0.);
    assert_eq!(take::<1>(&mut motion), [0]);
    assert_eq!(f64::from_le_bytes(take(&mut motion)), 0.);
    assert_eq!(u32::from_le_bytes(take(&mut motion)), 0);
    assert_eq!(u32::from_le_bytes(take(&mut motion)), 2);
    assert_eq!(f64::from_le_bytes(take(&mut motion)), 2.75);
    assert_eq!(pair.y("pin") + f64::from_le_bytes(take(&mut motion)), 300.);
    assert_eq!(glide(2.8, 3.).len(), 29);
}

#[test]
fn scrolls_source_and_reports_only_changed_layers() {
    for native in [false, true] {
        let mut pair = Pair::new(fixture!("bottom-level"), native);
        let first = pair.at(0.);
        assert_eq!([pair.y("photo"), pair.y("topic")], [254., 50.]);
        assert_eq!(first[20] & 9, if native { 9 } else { 8 });
        assert_eq!(&first[21..25], &(pair.scroll as u32).to_le_bytes());
        if native { assert_eq!(&first[41..45], &3_u32.to_le_bytes()); }
        else { assert_eq!(first.len(), 25); }
        pair.at(400.);
        assert_eq!([pair.y("photo"), pair.y("date"), pair.y("topic")], [207., 0., 30.]);
        let slid = pair.at(401.);
        assert_eq!(pair.y("photo"), 206.);
        assert_eq!(slid[20], 32);
        if native { assert_eq!(&slid[21..], &401_f64.to_le_bytes()); }
        else { assert_eq!(slid.len(), 21); }
        pair.source = None;
        pair.follow(false, 0.);
        assert_eq!(pair.y("photo"), 0.);
        assert_eq!(pair.count(), 0);
    }
}

#[test]
fn held_removed_before_new_leader_and_before_removed_identifiers_are_reused() {
    let mut pair = Pair::new(fixture!("fast-scroll"), false);
    for y in [0., 6., 14., 505.] { pair.at(y); }
    assert_eq!(pair.log(), list(&["d0 true false", "d0 true true", "d0 false false", "d1 true false"].map(text)));
    ask(pair.overlay, &[text("send"), int(2), list(&[int(0), int(1), list(&[int(0)])])]).unwrap();
    pair.now = 2.;
    pair.follow(false, 0.);
    assert_eq!(pair.count(), 1);
    assert!(pair.log().ends_with(&text("d1 false false")));
}

#[test]
fn a_settled_pin_can_follow_the_list_until_its_page_changes() {
    let mut pair = Pair::new(r#"
        state h = 20
        ZStack { Rect().frame(width: 10, height: h).rowPin(from: 0, to: 20, edge: .bottom).id("photo") }.fillWidth().fillHeight()
    "#, false);
    let handle = crate::find::<PageHandle>(pair.overlay).unwrap();
    let current = || {
        let guard = handle.lock().unwrap();
        let live = guard.as_ref().unwrap();
        let mut next = live.surface;
        next.now += 0.1;
        let ready = live.page.pin_geometry_is_current(next);
        next.viewport.height += 1.;
        assert!(!live.page.pin_geometry_is_current(next));
        ready
    };
    assert!(!current());
    pair.at(0.);
    assert!(current());
    assert_eq!(pair.y("photo"), 280.);
    pair.at(75.);
    assert!(current());
    ask(pair.overlay, &[text("send"), num(pair.now), list(&[int(0), int(0), int(36)])]).unwrap();
    assert!(!current());
    pair.at(80.);
    assert!(current());
    assert_eq!(pair.y("photo"), 264.);
}

#[test]
fn following_a_settled_list_does_not_replay_a_held_effect() {
    let mut pair = Pair::new(r#"
        on rowPinHeld(id, held, away) { emit("held", id) }
        ZStack { Rect().frame(width: 20, height: 20).rowPin(id: "a", from: 0, until: 7) }.fillHeight().fillWidth()
    "#, false);
    let effects = |result: Vec<u8>| u32::from_le_bytes(result[16..20].try_into().unwrap());
    assert_eq!(effects(pair.at(0.)), 0);
    assert_eq!(effects(pair.at(6.)), 1);
    assert_eq!(effects(pair.at(7.)), 0);
    assert_eq!(effects(pair.at(8.)), 0);
}

#[test]
fn follows_the_window_and_recycles_only_its_keys() {
    let mut pair = Pair::new(fixture!("window"), false);
    let turn = |id| with_page_snapshot(id, |s| s.display.drawing().unwrap().turn()).unwrap();
    for offset in [0., 10_000., 0., 10_000.] {
        let previous = turn(pair.overlay);
        let reply = pair.at(offset);
        assert_eq!(turn(pair.overlay), previous + 1);
        assert!((2..=7).contains(&pair.count()));
        assert_eq!(&reply[16..20], &0_u32.to_le_bytes());
        if offset > 0. {
            assert_eq!([pair.y("p50"), pair.y("p51")], [170., 270.]);
        }
    }
}

#[test]
fn switches_leaders_holds_and_releases_at_the_actual_positions() {
    for native in [true, false] {
        let mut pair = Pair::new(fixture!("leader-switch"), native);
        pair.at(440.);
        assert_eq!(pair.y("topic"), 28.);
        let hop = pair.at(460.);
        if native {
            assert_eq!(pair.y("topic"), 60.);
            assert_eq!(pair.native_motion(&hop, "topic"), (Some((-32., 0.35)), vec![]));
        } else {
            assert_eq!(pair.y("topic"), 28.);
            pair.now += 0.36;
            pair.follow(false, 0.);
            assert_eq!(pair.y("topic"), 60.);
        }
        pair.flags = 4;
        pair.at(440.);
        assert_eq!(pair.y("topic"), 28.);
        pair.flags = 0;
        pair.follow(true, 0.);
        pair.scroll(460.);
        pair.follow(true, 0.);
        assert_eq!(pair.y("topic"), 28.);
        let release = pair.follow(false, 0.2);
        if native {
            assert_eq!(pair.native_motion(&release, "topic"), (None, vec![(0., -32.), (1., 0.)]));
        } else {
            assert_eq!(pair.y("topic"), 28.);
            pair.now += 0.1;
            pair.follow(false, 0.);
            assert!((pair.y("topic") - 44.).abs() < 0.01);
            let identity = {
                let handle = crate::find::<PageHandle>(pair.overlay).unwrap();
                let guard = handle.lock().unwrap();
                let page = &guard.as_ref().unwrap().page;
                page.session().instances()[page.named_instance("topic").unwrap() as usize].identity
            };
            let query = |key| crate::page::queries::query(pair.overlay, &[Input::Text("presentation"), key, Input::Int(0)]).unwrap();
            let named = query(Input::Text("topic"));
            assert!((f64::from_le_bytes(named[8..16].try_into().unwrap()) - 60.).abs() < 1e-12);
            assert!((f64::from_le_bytes(named[48..56].try_into().unwrap()) + 16.).abs() < 0.01);
            assert_eq!(query(Input::Int(identity.0 as i64)), named);
        }
        pair.now += if native { 0.2 } else { 0.1 };
        pair.follow(false, 0.);
        assert_eq!(pair.y("topic"), 60.);
    }
}

#[test]
fn scroll_notice_starts_and_rests_once() {
    let mut pair = Pair::new(fixture!("motion-notices"), false);
    for y in [0., 10., 20., 30., 40.] { pair.at(y); }
    assert_eq!(pair.log(), list(&[vec![2]]));
    assert_eq!(pair.wake("frameWake"), None);
    assert!((pair.wake("nextWake").unwrap() - 0.2).abs() < 0.001);
    assert_eq!(pair.motion(), (false, pair.now + 0.2));
    for turns in [true, false] {
        assert!((crate::page::page_wait(pair.overlay, 70., turns).unwrap() - 0.2).abs() < 0.001);
        assert!((crate::page::page_wait(pair.overlay, 70.19, turns).unwrap() - 0.01).abs() < 0.001);
    }
    pair.now += 0.18;
    pair.at(50.);
    assert!((crate::page::page_wait(pair.overlay, 70.19, true).unwrap() - 0.2).abs() < 0.001);
    assert!((crate::page::page_wait(pair.overlay, 70.20, true).unwrap() - 0.19).abs() < 0.001);
    pair.now += 0.01;
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[vec![2]]));
    for _ in 0..2 {
        pair.now += 0.25;
        pair.follow(false, 0.);
        assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
        assert_eq!(pair.motion(), (false, f64::INFINITY));
        assert_eq!(pair.wake("frameWake"), None);
        assert_eq!(pair.wake("nextWake"), None);
        assert_eq!(crate::page::page_wait(pair.overlay, 71., true), Some(f64::INFINITY));
    }
}

#[test]
fn rows_arriving_without_movement_do_not_start_a_scroll_notice() {
    let source = fixture!("source-list").replace("__rows__", "40");
    let mut pair = Pair::over(&source, fixture!("motion-notices"), false);
    pair.at(0.);
    assert_eq!(pair.log(), list(&[]));
    let rows = list(&(0..60).map(int).collect::<Vec<_>>());
    let source = pair.source.as_ref().unwrap().0;
    ask(source, &[text("send"), num(pair.now), list(&[int(0), int(0), rows.clone()])]).unwrap();
    pair.at(0.);
    assert_eq!(ask(source, &[text("read"), int(0)]).unwrap(), rows);
    assert_eq!(pair.log(), list(&[]));
    pair.at(10.);
    assert_eq!(pair.log(), list(&[vec![2]]));
    pair.now += 0.4;
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
}

fn edited_list() -> Pair {
    Pair::new(r#"
        state log = []
        on rowPinScroll(moving) { log = log + [moving] }
        ZStack(alignment: .topLeading) { Rect().frame(height: 20).fillWidth().rowPin(from: 10).id("pin") }.fillWidth().fillHeight()
    "#, false)
}

fn edit_source(pair: &Pair, count: usize) {
    let mut rows: Vec<_> = (0..count).map(int).collect();
    rows.swap(10, 11);
    ask(pair.source.as_ref().unwrap().0, &[text("send"), num(pair.now), list(&[int(0), int(0), list(&rows)])]).unwrap();
}

#[test]
fn a_pending_list_edit_does_not_pause_a_release_or_end_scrolling_early() {
    let mut pair = edited_list();
    pair.at(0.);
    pair.at(150.);
    pair.follow(true, 0.);
    pair.scroll(300.);
    pair.follow(true, 0.);
    edit_source(&pair, 40);
    pair.follow(false, 0.2);
    assert_eq!(pair.y("pin"), 350.);
    pair.scroll(300.);
    pair.now += 0.09;
    pair.follow(false, 0.);
    assert!((pair.y("pin") - 300.).abs() < 0.01);
    assert_eq!(pair.log(), list(&[vec![2]]));
    pair.now += 0.11;
    pair.follow(false, 0.);
    assert_eq!(pair.y("pin"), 250.);
    assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
    assert_eq!(pair.motion(), (false, f64::INFINITY));
}

#[test]
fn repeated_edits_follow_the_last_finished_layout_and_scroll() {
    let mut pair = edited_list();
    pair.at(0.);
    pair.at(150.);
    for (i, top) in [350., 400., 360., 360., 360., 360.].into_iter().enumerate() {
        edit_source(&pair, 41 + i);
        pair.follow(false, 0.);
        assert_eq!(pair.y("pin"), top);
        if i <= 3 { assert_eq!(pair.log(), list(&[vec![2]])); }
        if i == 1 { pair.scroll(170.); }
        pair.scroll(if i == 0 { 150. } else { 190. });
        pair.now += 0.09;
    }
    assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
    assert_eq!(pair.motion(), (false, f64::INFINITY));
}

#[test]
fn two_overlays_share_a_source_until_one_detaches_and_the_other_release_expires() {
    let mut pair = edited_list();
    let other = edited_list();
    pair.at(0.);
    pair.show(other.overlay, false, 0.);
    edit_source(&pair, 40);
    pair.follow(false, 0.2);
    pair.show(other.overlay, false, 0.);
    pair.scroll(0.);
    edit_source(&pair, 41);
    pair.now += 0.09;
    pair.follow(false, 0.);
    pair.show(other.overlay, false, 0.);
    assert!((pair.y("pin") - 525.).abs() < 0.01);
    assert_eq!(other.y("pin"), 550.);
    let source = pair.source.take();
    pair.show(other.overlay, false, 0.);
    assert_eq!(other.y("pin"), 0.);
    pair.source = source;
    pair.scroll(30.);
    edit_source(&pair, 42);
    pair.now += 0.3;
    pair.follow(false, 0.);
    assert_eq!(pair.y("pin"), 520.);
    assert!(!pair.motion().0);
}

#[test]
fn the_first_overlay_waiting_for_a_layout_cannot_park_another_overlays_held_pin() {
    let mut pair = edited_list();
    let other = edited_list();
    pair.at(0.);
    pair.follow(true, 0.);
    edit_source(&pair, 40);
    pair.show(other.overlay, false, 0.);
    pair.follow(false, 0.2);
    assert_eq!(pair.y("pin"), 500.);
    pair.scroll(0.);
    pair.now += 0.09;
    pair.follow(false, 0.);
    pair.show(other.overlay, false, 0.);
    assert!((pair.y("pin") - 525.).abs() < 0.01);
    assert_eq!(other.y("pin"), 550.);
}

#[test]
fn a_native_release_waits_for_the_changed_rows_and_delivers_one_path() {
    for delay in [0.01, 0.1, 0.3] {
        let mut pair = Pair::new(fixture!("held-headers"), true);
        pair.at(0.);
        pair.follow(true, 0.);
        edit_source(&pair, 40);
        let started = pair.now;
        let first = pair.follow(false, 0.2);
        assert_eq!(pair.y("d1"), 500.);
        let waiting = pair.follow(false, 0.);
        pair.scroll(0.);
        pair.now = started + delay;
        let reply = pair.follow(false, 0.);
        assert_eq!(reply[20] & 16, 0);
        assert_eq!(pair.y("d1"), 550.);
        let (hop, path) = pair.native_motion(&reply, "d1");
        assert_eq!(hop, None);
        if delay < 0.2 {
            assert_eq!(path.len(), 2);
            assert_eq!([path[0].1, path[1].1], [-50., 0.]);
            assert!((path[0].0 * 0.2 + delay).abs() < 0.0001);
            assert!((path[1].0 * 0.2 - (0.2 - delay)).abs() < 0.0001);
            if delay == 0.1 { assert!((550. + path[0].1 * path[1].0 - 525.).abs() < 0.01); }
        } else {
            assert!(path.is_empty());
        }
        assert_eq!(first[20] & 16, 16);
        assert_eq!(waiting[20] & 16, 16);
        assert_eq!(pair.motion(), (false, f64::INFINITY));
        let next = pair.follow(false, 0.);
        assert_eq!((next[20], next.len()), (0, 29));
    }
}

#[test]
fn detaching_during_a_scroll_ends_the_notice_and_clears_the_wake() {
    for native in [false, true] {
        let mut pair = Pair::new(fixture!("motion-notices"), native);
        pair.at(0.);
        pair.at(40.);
        assert_eq!(crate::page::slide_due(pair.overlay, pair.now + 0.19).map(|turn| turn.0), Some(false));
        assert_eq!(crate::page::slide_due(pair.overlay, pair.now + 0.2).map(|turn| turn.0), Some(true));
        assert_eq!(pair.log(), list(&[vec![2]]));
        pair.source = None;
        pair.follow(false, 0.);
        assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
        assert_eq!(pair.motion(), (false, f64::INFINITY));
        assert_eq!(pair.wake("frameWake"), None);
        assert_eq!(crate::page::slide_due(pair.overlay, pair.now + 0.2).map(|turn| turn.0), Some(false));
        pair.now += 0.3;
        pair.follow(false, 0.);
        assert_eq!(pair.log(), list(&[vec![2], vec![1]]));
    }
}

#[test]
fn parked_and_hidden_pins_do_not_reuse_the_last_shift() {
    let mut pair = Pair::new(r#"
        state from = 1
        state hide = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 100, height: 10).rowPin(from: from, until: nil, line: 0.3).id("pin").hidden(hide)
        }.fillWidth().fillHeight().clip()
    "#, false);
    for (scale, expected) in [(1., 0.), (2., 0.5), (1.5, 0.)] {
        pair.scale = scale;
        pair.at(125.);
        assert_eq!(pair.y("pin"), expected);
    }
    for (slot, value, count) in [(0, int(1000), 1), (1, vec![2], 0), (1, vec![1], 1), (0, int(3), 1)] {
        pair.now += 1.;
        ask(pair.overlay, &[text("send"), num(pair.now), list(&[int(0), int(slot), value])]).unwrap();
        pair.follow(false, 0.);
        assert_eq!(pair.count(), count);
        if count == 1 {
            assert_eq!(pair.y("pin"), if pair.now < 5. { -100_000. } else { 150. - 188. / 1.5 });
        }
    }
}

#[test]
fn a_page_at_rest_with_a_pinned_row_does_not_request_a_frame() {
    for native in [true, false] {
        let mut pair = Pair::new(fixture!("leader-switch"), native);
        let idle = |pair: &Pair| {
            assert_eq!(pair.motion(), (false, f64::INFINITY));
            assert_eq!(pair.wake("frameWake"), None);
            assert_eq!(pair.wake("nextWake"), None);
            assert_eq!(crate::page::page_wait(pair.overlay, pair.now, false), Some(f64::INFINITY));
        };
        pair.at(440.);
        assert_eq!(pair.y("topic"), 28.);
        idle(&pair);
        pair.at(460.);
        if native {
            idle(&pair);
        } else {
            assert_eq!(pair.motion(), (true, f64::INFINITY));
            assert_eq!(pair.wake("frameWake"), Some(0.));
            assert_eq!(pair.wake("nextWake"), Some(0.));
            assert_eq!(crate::page::page_wait(pair.overlay, pair.now, false), Some(0.));
        }
        pair.now += 0.36;
        pair.follow(false, 0.);
        assert_eq!(pair.y("topic"), 60.);
        idle(&pair);
        pair.follow(true, 0.);
        idle(&pair);
        pair.scroll(440.);
        pair.follow(true, 0.);
        idle(&pair);
        pair.follow(false, 0.2);
        assert_eq!(pair.motion().0, !native);
        pair.now += 0.25;
        pair.follow(false, 0.);
        idle(&pair);
    }
}

#[test]
fn a_row_covers_itself_and_a_section_stops_at_the_next_row_or_list_end() {
    let mut pair = Pair::new(r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(height: 8).fillWidth().rowPin(from: 2).id("one")
            Rect().frame(height: 8).fillWidth().rowPin(from: 0, until: 2).id("until")
            Rect().frame(height: 8).fillWidth().rowPin(from: 2, until: nil).id("last")
            Rect().frame(height: 8).fillWidth().rowPin(from: 2, until: 1).id("back")
            Rect().frame(height: 8).fillWidth().rowPin(from: 2, until: 999).id("missing")
            Rect().frame(height: 8).fillWidth().rowPin(from: 2, to: 1).id("before")
            Rect().frame(height: 8).fillWidth().rowPin(from: 2, until: 2).id("empty")
        }.fillWidth().fillHeight()
    "#, false);
    pair.at(0.);
    assert_eq!([pair.y("one"), pair.y("until"), pair.y("last")], [100., 0., 100.]);
    pair.at(200.);
    assert_eq!([pair.y("one"), pair.y("until"), pair.y("last")], [-58., -108., 0.]);
    for name in ["back", "missing", "before", "empty"] { assert_eq!(pair.y(name), -100_000.); }
    pair.at(19_700.);
    assert_eq!(pair.y("last"), 0.);
}

#[test]
fn nested_pins_use_the_list_origin_and_skip_transparent_parents() {
    let mut pair = Pair::over(r#"
        VStack(spacing: 0) {
            Rect().fillWidth().frame(height: 100)
            ScrollView { List(spacing: 0) { for row in range(40) key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
        }.fillWidth().fillHeight()
    "#, r#"
        VStack(spacing: 0) {
            Rect().fillWidth().frame(height: 10)
            if true {
                for n in [0] key n {
                    Rect().fillWidth().frame(height: 20).rowPin(from: 1, until: nil).id("pin")
                }
            }
        }.fillHeight().fillWidth()
    "#, false);
    pair.at(0.);
    assert_eq!(pair.y("pin"), 150.);
    pair.at(120.);
    assert_eq!(pair.y("pin"), 100.);
    pair.at(121.);
    assert_eq!(pair.y("pin"), 100.);
}

#[test]
fn held_changes_are_sorted_with_removed_ids_first_and_no_repeats() {
    let mut pair = Pair::new(r#"
        state log = []
        on rowPinHeld(id, held, away) { log = log + ["\(id) \(held) \(away)"] }
        ZStack(alignment: .topLeading) {
            Rect().fillWidth().frame(height: 20).rowPin(id: "z", from: 0, until: 1)
            Rect().fillWidth().frame(height: 20).rowPin(id: "a", from: 0, until: 2)
            Rect().frame(width: 20 + count(log), height: 20).rowPin(id: "b", from: 1, until: 3).id("b")
        }.fillHeight().fillWidth()
    "#, false);
    pair.at(0.);
    pair.at(6.);
    assert_eq!(motion_tests::rect(pair.overlay, "b").width, 22.);
    pair.at(7.);
    assert_eq!(pair.log(), list(&["a true false", "z true false"].map(text)));
    pair.at(56.);
    assert_eq!(motion_tests::rect(pair.overlay, "b").width, 25.);
    assert_eq!(pair.log(), list(&["a true false", "z true false", "z false false", "a true true", "b true false"].map(text)));
}

#[test]
fn an_entering_pin_releases_from_old_rows_or_stays_when_the_row_is_new() {
    let mut pair = Pair::new(r#"
        state split = false
        ZStack(alignment: .topLeading) {
            Rect().fillWidth().frame(height: 10).rowPin(from: 1, to: 4).id("before")
            if split {
                Rect().fillWidth().frame(height: 10).rowPin(from: 1, to: 4).id("added")
                Rect().fillWidth().frame(height: 10).rowPin(from: 400).id("new")
            }
        }.fillWidth().fillHeight()
    "#, false);
    pair.at(0.);
    pair.follow(true, 0.);
    let rows = list(&(0..=400).map(int).collect::<Vec<_>>());
    ask(pair.source.as_ref().unwrap().0, &[text("send"), num(pair.now), list(&[int(0), int(0), rows])]).unwrap();
    ask(pair.overlay, &[text("send"), num(pair.now), list(&[int(0), int(0), vec![2]])]).unwrap();
    pair.scroll(100.);
    pair.follow(true, 0.);
    assert_eq!(pair.y("before"), 50.);
    pair.follow(false, 1.);
    for (time, top) in [(0., 50.), (0.25, 25.), (0.5, 0.), (0.75, 0.), (1., 0.)] {
        pair.now = 1.02 + time;
        pair.follow(false, 0.);
        for name in ["before", "added"] { assert!((pair.y(name) - top).abs() < 0.01, "{name} at {time}"); }
        assert_eq!(pair.y("new"), 19_900.);
    }
}

#[test]
fn a_hold_stops_an_active_hop_and_does_not_keep_requesting_frames() {
    let mut pair = Pair::new(fixture!("leader-switch"), false);
    pair.at(440.);
    pair.at(460.);
    assert!(pair.motion().0);
    pair.follow(true, 0.);
    assert_eq!(pair.y("topic"), 28.);
    assert_eq!(pair.wake("frameWake"), None);
    pair.now += 1.;
    pair.follow(true, 0.);
    assert_eq!(pair.y("topic"), 28.);
    assert_eq!(pair.wake("frameWake"), None);
    pair.follow(false, 0.2);
    assert_eq!(pair.y("topic"), 28.);
    pair.now += 0.25;
    pair.follow(false, 0.);
    assert_eq!(pair.y("topic"), 60.);
    assert_eq!(pair.wake("frameWake"), None);
}

#[test]
fn a_due_scroll_bar_and_the_next_wheel_step_move_the_header_once() {
    for (x, y) in [(100., 8.), (220., 20.)] {
        let mut pair = Pair::new(r#"Rect().frame(height: 20).fillWidth().rowPin(from: 2, until: nil, line: 8).id("pin")"#, false);
        let source = pair.source.as_ref().unwrap();
        let render = |now| ask(source.0, &[text("render"), surface(now, 1., 4096 | 8), list(&[])]).unwrap();
        let wheel = |now, x, dy| source.send_at(3, [x, 100.], &[int(0), num(dy), int(4), int(0), vec![2], int(0), vec![1]], now);
        let revision = || with_page_snapshot(source.0, |s| s.revision).unwrap();
        render(2.);
        wheel(2., 100., -80.);
        pair.now = 3.1;
        render(pair.now);
        pair.follow(false, 0.);
        assert_eq!(pair.y("pin"), 20.);
        assert_eq!(crate::page::page_wait(source.0, pair.now, false), Some(0.));
        let before = revision();
        pair.now += 0.02;
        wheel(pair.now, x, -15.);
        assert_eq!(revision(), before + 1);
        pair.follow(false, 0.);
        assert_eq!(pair.y("pin"), y);
        pair.now += 2.;
        render(pair.now);
        pair.follow(false, 0.);
        for id in [source.0, pair.overlay] {
            assert_eq!(crate::page::page_wait(id, pair.now, false), Some(f64::INFINITY));
        }
    }
}

#[test]
fn header_tracks_a_drag_of_the_source_scroll_thumb() {
    for scale in [1., 2.] {
        let mut pair = Pair::over(&fixture!("source-list").replace("__rows__", "40"), fixture!("bottom-level"), false);
        let source = pair.source.as_ref().unwrap();
        let place = list(&[int(200), int(300), num(2.), int(1), num(scale), int(4096), int(0), int(0)]);
        ask(source.0, &[text("render"), place, list(&[])]).unwrap();
        pair.scale = scale;
        pair.now = 2.;
        pair.follow(false, 0.);
        assert_eq!(pair.y("topic"), 50.);
        source.send(0, [195., 20.], &[int(1)]);
        for y in [32., 44., 56.] {
            source.send(6, [195., y], &[num(3.)]);
            let actual = with_page_snapshot(source.0, |s| s.layout.layout.offset(s.layout.element(pair.scroll).unwrap()).y).unwrap();
            assert!(actual > pair.offset, "thumb moved to {y}, content offset {actual}");
            pair.offset = actual;
            pair.now += 1. / 60.;
            pair.follow(false, 0.);
            assert_eq!(pair.y("date"), 0.);
            assert_eq!(pair.y("topic"), 30.);
        }
        let end = [195., 56.];
        source.send(1, end, &[list(&end.map(num)), vec![1]]);
        pair.follow(false, 0.);
        assert_eq!(pair.wake("frameWake"), None);
    }
}

#[test]
fn a_date_sliding_out_from_under_the_pointer_reports_leaving() {
    for native in [false, true] {
        let mut pair = Pair::new(r#"
            state over = false
            ZStack(alignment: .topLeading) {
                Rect().frame(height: 20).fillWidth().onHover { over = hovering }.rowPin(from: 1, until: nil, line: 8).id("pin")
            }.fillWidth().fillHeight()
        "#, native);
        pair.flags = (1 << 24) | (1 << 25);
        pair.at(0.);
        let hover = list(&[int(2), num(50.), num(60.), vec![0], vec![1]]);
        ask(pair.overlay, &[text("pointer"), hover, num(50.), num(60.), int(0), num(pair.now), vec![2], int(3), int(0)]).unwrap();
        assert_eq!(pair.log(), vec![2]);
        pair.at(2.);
        assert_eq!(pair.log(), vec![2]);
        pair.at(18.);
        assert_eq!(pair.y("pin"), 32.);
        assert_eq!(pair.log(), vec![1], "native={native}");
    }
}

#[test]
fn a_pin_on_the_document_root_follows_the_list() {
    for native in [false, true] {
        let mut pair = Pair::new(r#"Rect().frame(height: 20).fillWidth().rowPin(from: 1, until: nil, line: 8).id("pin")"#, native);
        for (offset, y) in [(0., 50.), (1., 49.), (70., 8.), (71., 8.)] {
            pair.at(offset);
            assert_eq!(pair.y("pin"), y);
            assert_eq!(pair.count(), 1);
        }
        pair.source = None;
        pair.follow(false, 0.);
        assert_eq!(pair.y("pin"), 0.);
    }
}

#[test]
fn an_unobserved_held_pin_stays_for_its_slide_and_is_forgotten_afterwards() {
    let mut pair = Pair::new(r#"Rect().frame(height: 20).fillWidth().rowPin(id: "header", from: 0, to: 9)"#, true);
    pair.at(10.);
    pair.at(10.);
    pair.keep_departing = true;
    for y in [510., 520.] { assert_eq!(pair.at(y)[20] & 2, 2); }
    pair.keep_departing = false;
    assert_eq!(pair.at(520.)[20] & 2, 0);
    pair.keep_departing = true;
    assert_eq!(pair.at(540.)[20] & 2, 0);
}

#[test]
fn row_keys_follow_equal_length_reorders_and_changes_of_salt() {
    let mut pair = Pair::over(r#"
        state rows = range(40)
        state salt = 0
        ScrollView { List(spacing: 0) {
            for row in rows key row + salt { Rect().frame(height: 50).fillWidth() }.rowHeight(50)
        } }.fillWidth().fillHeight()
    "#, r#"
        ZStack(alignment: .topLeading) {
            for row in [3, 4, 13, 14] key row { Rect().frame(height: 20).fillWidth().rowPin(from: row).id("p\(row)") }
        }.fillWidth().fillHeight()
    "#, false);
    pair.at(0.);
    assert_eq!([pair.y("p3"), pair.y("p4")], [150., 200.]);
    let mut rows: Vec<_> = (0..40).map(int).collect();
    rows.swap(3, 4);
    for (slot, value, ids) in [(0, list(&rows), ["p3", "p4"]), (1, int(10), ["p13", "p14"]), (1, int(0), ["p3", "p4"])] {
        ask(pair.source.as_ref().unwrap().0, &[text("send"), num(pair.now), list(&[int(0), int(slot), value])]).unwrap();
        pair.at(0.);
        assert_eq!(ids.map(|id| pair.y(id)), [200., 150.]);
    }
}

#[test]
fn an_earlier_document_timer_runs_before_the_list_rests() {
    let overlay = motion_tests::test_page(r#"
        state log = []
        on rowPinScroll(moving) {
            log = log + [moving]
            if moving { after(0.05) { log = log + ["timer"] } }
        }
        ZStack { Rect().frame(height: 20).fillWidth().rowPin(from: 0, until: nil) }.fillWidth().fillHeight()
    "#);
    let mut pair = Pair::with_overlay(&fixture!("source-list").replace("__rows__", "40"), overlay, false);
    let tick = |now| ask(overlay, &[text("send"), num(now), list(&[int(2), int(0)])]).unwrap();
    pair.at(0.);
    pair.scroll(10.);
    tick(pair.now);
    pair.follow(false, 0.);
    assert!((crate::page::page_wait(pair.overlay, 50., false).unwrap() - 0.05).abs() < 0.001);
    pair.now += 0.06;
    tick(pair.now);
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[vec![2], text("timer")]));
    assert!((crate::page::page_wait(pair.overlay, 50.06, false).unwrap() - 0.14).abs() < 0.001);
    pair.now += 0.15;
    pair.follow(false, 0.);
    assert_eq!(pair.log(), list(&[vec![2], text("timer"), vec![1]]));
    assert_eq!(crate::page::page_wait(pair.overlay, 50.21, false), Some(f64::INFINITY));
}

fn alternative_lists(native: bool) -> (Pair, usize) {
    let mut pair = Pair::over(r#"
        ViewThatFits {
            HStack { ScrollView { List(spacing: 0) {
                for item in range(40) key item { Rect().frame(height: 20).fillWidth() }.rowHeight(20)
            } }.fillHeight().fillWidth().id("wide") }.frame(minWidth: 480)
            ZStack(alignment: .topLeading) {
                ScrollView(.horizontal) { Rect().frame(width: 600, height: 100) }.fillWidth().frame(height: 100)
                ScrollView { List(spacing: 0) {
                    for item in range(40) key item { Rect().frame(height: 60).fillWidth() }.rowHeight(60)
                } }.fillHeight().fillWidth().id("narrow")
            }.fillHeight().fillWidth()
        }
    "#, r#"
        ZStack(alignment: .topLeading) { Rect().frame(height: 10).fillWidth().rowPin(from: 2).id("pin") }.fillWidth().fillHeight()
    "#, native);
    let source = pair.source.as_ref().unwrap().0;
    let inactive = pair.scroll;
    pair.scroll = {
        let handle = crate::find::<PageHandle>(source).unwrap();
        let guard = handle.lock().unwrap();
        guard.as_ref().unwrap().page.named_instance("narrow").unwrap() as usize
    };
    assert_ne!(inactive, pair.scroll);
    (pair, inactive)
}

#[test]
fn pins_follow_the_vertical_list_of_the_chosen_alternative() {
    let (mut pair, _) = alternative_lists(false);
    pair.at(0.);
    assert_eq!(pair.y("pin"), 120.);
    pair.at(25.);
    assert_eq!(pair.y("pin"), 95.);
}

#[test]
fn a_stale_native_scroll_cannot_move_or_animate_the_chosen_list() {
    let (mut pair, inactive) = alternative_lists(true);
    let chosen = pair.scroll;
    pair.scroll(25.);
    pair.scroll = inactive;
    pair.offset = 0.;
    let first = pair.follow(false, 0.);
    assert_eq!(pair.y("pin"), 95.);
    pair.scroll = chosen;
    pair.offset = 25.;
    assert_eq!(first[20] & 8, 8);
    assert_eq!(&first[21..25], &(pair.scroll as u32).to_le_bytes());
    assert_eq!(pair.at(0.)[20] & 8, 0);
    assert_eq!(pair.y("pin"), 120.);
    pair.offset = 30.;
    pair.follow(false, 0.);
    assert_eq!(pair.y("pin"), 90.);
    pair.follow(true, 0.);
    pair.scroll = inactive;
    pair.offset = 0.;
    let release = pair.follow(false, 0.2);
    assert_eq!(pair.y("pin"), 120.);
    assert!(!pair.motion().0);
    assert_eq!(pair.native_motion(&release, "pin"), (None, vec![(0., -30.), (1., 0.)]));
}
