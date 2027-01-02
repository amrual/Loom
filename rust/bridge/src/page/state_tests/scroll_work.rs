use super::{PointerPage, ask, int, list, motion_tests, num, text};
use crate::{border::loom_ca_present, mac_display::{COLLECTED, slide_tests::{keep_layers, layers_on_page}}, page::{PageHandle, media_slots::{ORDERS, RECORDS}, queries}};
use loom_runtime::{layout::tree::Kind, model::SlotId, session::{Event, Input}};
use std::collections::HashMap;

const ROWS: &str = r##"
state tall = 300
state mark = "a"
state gone = -1
VStack(spacing: 0) {
    Text(mark).frame(height: 40).fillWidth()
    ScrollView { List(spacing: 0) {
        for i in range(60) key i {
            ZStack(alignment: .topLeading) {
                Rect().fill("#3388cc").frame(width: 260, height: 200)
                VStack { Media("film\\(i)").frame(width: 120, height: 90) }.frame(width: 100, height: 80).cornerRadius(12).clip()
                Media("art\\(i)").frame(width: 12, height: 12).transition("fade|fade")
                if gone != i { Rect().fill("#20c040").frame(width: 50, height: 30).offset(x: 130, y: 90).transition("fade|fade") }
                Text("row \\(i)").offset(x: 20, y: 120)
            }.frame(height: i == 2 ? tall : 300).fillWidth()
        }
    } }.fillWidth().fillHeight().id("list")
}
"##;
const SIZE: [usize; 2] = [300, 640];
const FLAGS: usize = 16 | 16777216 | 1 << 25;

fn bound() -> String {
    let hears = r#".id("list").onChange(of: ["part": floor(at / 900)]) { emit("part", newValue) }"#;
    ROWS.replacen("VStack(spacing: 0) {", "state at = 0\nVStack(spacing: 0) {", 1).replace("ScrollView {", "ScrollView(offset: $at) {").replace(r#".id("list")"#, hears)
}

struct View {
    page: PointerPage,
    display: std::cell::Cell<u64>,
    context: usize,
    now: f64,
    cursor: i64,
    controls: bool,
}

impl View {
    fn open(source: &str, context: usize) -> Self {
        Self::hosting(source, context, false)
    }

    fn hosting(source: &str, context: usize, controls: bool) -> Self {
        let page = PointerPage::at_size(source, 0, SIZE, 1000., FLAGS);
        motion_tests::hosted(page.0);
        let mut view = Self { page, display: std::cell::Cell::new(0), context, now: 1000., cursor: 0, controls };
        view.render();
        view
    }

    fn render(&mut self) {
        let bar = list(&[num(6.), vec![0], num(2.), num(3.), vec![0], vec![0], num(1.), num(0.3), vec![0]]);
        let surface = list(&[int(SIZE[0]), int(SIZE[1]), num(self.now), int(1), int(2), int(FLAGS), num(1.), int(0), vec![0], vec![0], list(&[]), list(&[num(8.), vec![1]]), vec![0], vec![0], bar]);
        ask(self.page.0, &[text("render"), surface, list(&[])]).unwrap();
        self.slots();
        assert_ne!(loom_ca_present(&self.display, self.page.0, 2., false, self.context, Some(keep_layers), 0., std::ptr::null(), 0), crate::FAILED);
    }

    fn slots(&mut self) {
        let kinds = [Input::Int(Kind::Media as i64)];
        let sent = queries::query(self.page.0, &[Input::Text("mediaSlots"), Input::List(&kinds), Input::Int(self.cursor), Input::Bool(self.controls), Input::List(&[]), Input::Bool(false), Input::List(&[])]).unwrap();
        self.cursor = i64::from_le_bytes(sent[..8].try_into().unwrap());
    }

    fn step(&mut self, dy: f64, momentum: usize) {
        self.now += 1. / 120.;
        self.page.send_at(3, [100., 300.], &[num(0.), num(dy), int(0), int(momentum), vec![2], int(0), vec![2], num(0.), num(dy), int(1), num(self.now)], self.now);
    }

    fn wheel(&mut self, dy: f64, momentum: usize) -> [usize; 2] {
        (COLLECTED.set(0), RECORDS.set(0));
        self.step(dy, momentum);
        self.now += 0.001;
        self.render();
        [COLLECTED.get(), RECORDS.get()]
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        {
            let page = crate::find::<PageHandle>(self.page.0).unwrap();
            let mut page = page.lock().unwrap();
            page.as_mut().unwrap().page.with_session(|s| s.step(&[Event::Set(SlotId(slot), value)])).unwrap();
        }
        self.now += 0.01;
        self.render();
    }

    fn records(&self) -> (Vec<(u64, Vec<u8>)>, HashMap<u64, Vec<f64>>) {
        let page = crate::find::<PageHandle>(self.page.0).unwrap();
        let page = page.lock().unwrap();
        let live = page.as_ref().unwrap();
        (live.media.all(), live.hosted_views.places())
    }

    fn composed(&self) -> u64 {
        crate::with_page_snapshot(self.page.0, |s| s.display.drawing().unwrap().turn()).unwrap()
    }

    fn offset(&self) -> f64 {
        crate::with_page_snapshot(self.page.0, |s| {
            let scroll = s.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8).unwrap();
            s.layout.layout.offset(s.layout.element(scroll).unwrap()).y
        }).unwrap()
    }

    fn agrees(&self, when: &str) {
        let fresh = std::cell::Cell::new(0);
        assert_ne!(loom_ca_present(&fresh, self.page.0, 2., false, self.context + 1, Some(keep_layers), 0., std::ptr::null(), 0), crate::FAILED);
        let (shown, wanted) = (layers_on_page(self.display.get(), self.context), layers_on_page(fresh.get(), self.context + 1));
        let seen = |f: &[f64; 4]| f[1] < SIZE[1] as f64 && f[1] + f[3] > 40.;
        for (key, place) in wanted.iter().filter(|(_, place)| seen(place)) {
            let at = shown.get(key).unwrap_or_else(|| panic!("{when}: {key:?} at {place:?} is not shown"));
            assert!(at.iter().zip(place).all(|(a, b)| (a - b).abs() < 1e-6), "{when}: {key:?} stands at {at:?}, not {place:?}");
        }
        assert!(crate::free(fresh.get()));
    }
}

fn is_same_record([a, b]: [&[u8]; 2], pages: [u64; 2]) -> bool {
    let [own, other] = pages.map(u64::to_le_bytes);
    let mut at = 0;
    while at < a.len().max(b.len()) {
        if a.get(at..at + 8) == Some(&own) && b.get(at..at + 8) == Some(&other) { at += 8; continue }
        if a.get(at) != b.get(at) { return false }
        at += 1;
    }
    true
}

impl Drop for View {
    fn drop(&mut self) { assert!(crate::free(self.display.get())); }
}

#[test]
fn wheel_steps_between_two_frames_compose_one_scene_also_when_the_document_hears_them() {
    for (context, heard) in [(800, "liveScroll(phase, y, id, t)"), (820, "windowInput(kind, dx, dy, phase, precise, over, momentum)")] {
        let source = format!("on {heard} {{ if phase != \"changed\" {{ emit(\"live\", phase) }} }}\n{ROWS}");
        let mut view = View::open(&source, context);
        view.wheel(-20., 1);
        for frame in 0..30 {
            let (before, offset) = (view.composed(), view.offset());
            for _ in 0..3 { view.step(-10., 4); }
            view.now += 0.001;
            view.render();
            assert_eq!(view.offset(), offset + 30.);
            assert_eq!(view.composed() - before, 1, "{heard} frame {frame}");
            view.agrees(&format!("{heard} frame {frame}"));
        }
    }
}

#[test]
fn a_scroll_draws_the_scene_only_where_it_reaches_what_is_not_drawn() {
    for (context, source) in [(100, ROWS), (120, &bound())] {
        let mut view = View::open(source, context);
        let mut drawn = 0;
        for frame in 0..60 {
            let before = view.offset();
            let [scenes, _] = view.wheel(-20., if frame == 0 { 1 } else { 4 });
            assert_eq!(view.offset(), before + 20.);
            assert!(scenes <= 1, "{context} frame {frame}: {scenes} scenes");
            drawn += scenes;
            view.agrees(&format!("{context} frame {frame}"));
        }
        assert!(drawn <= 15, "{context}: {drawn} scenes in 60 frames");
    }
}

#[test]
fn rows_behind_a_scroll_leave_together_and_not_one_in_each_frame() {
    let source = "ScrollView { List(spacing: 0) { for i in range(400) key i { Text(\"row \\(i)\").frame(width: 260, height: 50) } } }.fillWidth().fillHeight()";
    let mut view = View::open(source, 140);
    for frame in 0..60 { view.wheel(-20., if frame == 0 { 1 } else { 4 }); }
    let drawn: usize = (0..120).map(|frame| {
        let [scenes, _] = view.wheel(-20., 4);
        view.agrees(&format!("frame {frame}"));
        scenes
    }).sum();
    assert!((48..=56).contains(&drawn), "{drawn} scenes in 120 frames");
}

#[test]
fn a_scroll_writes_no_records_of_hosted_views_that_only_moved() {
    for (context, source) in [(200, ROWS), (300, &bound())] {
        let (mut view, mut twin) = (View::open(source, context), View::open(source, context + 50));
        let (mut written, mut all) = (0, 0);
        for frame in 0..60 {
            let momentum = if frame == 0 { 1 } else { 4 };
            written += view.wheel(-20., momentum)[1];
            twin.cursor = 0;
            all += twin.wheel(-20., momentum)[1];
            let ((records, places), (known, wanted)) = (view.records(), twin.records());
            assert_eq!(places, wanted, "{context} frame {frame}");
            let known: HashMap<u64, Vec<u8>> = known.into_iter().collect();
            assert_eq!(records.len(), known.len());
            for (id, record) in records {
                assert!(is_same_record([&record, &known[&id]], [view.page.0, twin.page.0]), "{context} frame {frame}: the record of {id} differs");
            }
        }
        assert!(written * 4 < all, "{context}: {written} of {all} records written");
    }
}

#[test]
fn a_scroll_keeps_the_order_of_the_views_of_an_app_that_hosts_its_controls() {
    let rows = ROWS.replace(r#".transition("fade|fade")"#, "");
    let (mut view, mut twin) = (View::hosting(&rows, 980, true), View::hosting(&rows, 981, true));
    let mut walks = 0;
    for frame in 0..60 {
        if frame % 20 == 19 {
            for view in [&mut view, &mut twin] { view.set(2, Input::Int(frame / 10)); }
        }
        let momentum = if frame == 0 { 1 } else { 4 };
        ORDERS.set(0);
        view.wheel(-20., momentum);
        walks += ORDERS.replace(0);
        twin.cursor = 0;
        twin.wheel(-20., momentum);
        assert_eq!(ORDERS.get(), 1, "frame {frame}");
        let ((records, places), (known, wanted)) = (view.records(), twin.records());
        assert_eq!(places, wanted, "frame {frame}");
        let known: HashMap<u64, Vec<u8>> = known.into_iter().collect();
        assert_eq!(records.len(), known.len(), "frame {frame}");
        for (id, record) in records {
            assert!(is_same_record([&record, &known[&id]], [view.page.0, twin.page.0]), "frame {frame}: the record of {id} differs");
        }
    }
    assert!(walks <= 15, "{walks} walks in 60 frames");
}

#[test]
fn a_page_that_changes_while_it_scrolls_is_drawn_again() {
    let mut view = View::open(ROWS, 400);
    for frame in 0..6 { view.wheel(-20., if frame == 0 { 1 } else { 4 }); }
    for step in 0..12 {
        COLLECTED.set(0);
        match step % 3 {
            0 => view.set(1, Input::Text(if step % 2 == 0 { "b" } else { "c" })),
            1 => view.set(0, Input::Int(300 + step * 10)),
            _ => { view.wheel(-15., 4); }
        }
        assert!(step % 3 == 2 || COLLECTED.get() == 1, "step {step}");
        view.agrees(&format!("step {step}"));
    }
}

#[test]
fn a_view_that_leaves_after_a_scroll_stays_where_it_stood() {
    let (mut view, mut twin) = (View::open(ROWS, 600), View::open(ROWS, 700));
    for frame in 0..4 {
        for view in [&mut view, &mut twin] { view.wheel(-20., if frame == 0 { 1 } else { 4 }); }
        twin.render();
        for raised in [true, false] { assert_ne!(loom_ca_present(&twin.display, twin.page.0, 2., raised, twin.context, Some(keep_layers), 0., std::ptr::null(), 0), crate::FAILED); }
    }
    COLLECTED.set(0);
    for view in [&mut view, &mut twin] { view.set(2, Input::Int(1)); }
    assert_eq!(COLLECTED.get(), 2);
    let (shown, wanted) = (layers_on_page(view.display.get(), 600), layers_on_page(twin.display.get(), 700));
    let left: Vec<_> = wanted.iter().filter(|(key, _)| key.0 == 1 << 63).map(|(_, place)| *place).collect();
    assert!(left.contains(&[130., 350., 50., 30.]), "{left:?}");
    for (key, place) in &wanted {
        let at = shown.get(key).unwrap_or_else(|| panic!("{key:?} at {place:?} is not shown"));
        assert!(at.iter().zip(place).all(|(a, b)| (a - b).abs() < 1e-6), "{key:?} stands at {at:?}, not {place:?}");
    }
}

#[test]
fn a_scroll_to_and_past_both_ends_keeps_every_layer_in_place() {
    for (context, source) in [(500, ROWS), (520, &bound())] {
        let mut view = View::open(&source.replace("range(60)", "range(4)"), context);
        for frame in 0..60 {
            view.wheel(if (15..45).contains(&frame) { 60. } else { -60. }, if frame == 0 { 1 } else { 4 });
            view.agrees(&format!("{context} frame {frame} at {}", view.offset()));
        }
    }
}

const HOVERED: &str = r#"
state rows = range(0, 40)
state over = "-"
state told = ""
ScrollView { List(spacing: 0) {
    for i in rows key i {
        Text("row \(i)").frame(width: 300, height: 40).id("r\(i)").hoverColor("accent").onTap {}
            .onHover { if hovering { over = "r\(i)"; told = told + "+\(i)" } else { over = "-"; told = told + "-\(i)" } }
    }
} }.fillWidth().fillHeight()
"#;

impl View {
    fn hovered(&self) -> [String; 2] {
        crate::with_page_snapshot(self.page.0, |s| {
            let lit = s.layout.highlighted().and_then(|at| s.layout.element(at as usize)).map_or("-".to_owned(), |e| s.layout.id(s.session, e));
            [s.session.values().text(s.session.state()[1]).unwrap(), lit]
        }).unwrap()
    }

    fn told(&self) -> String {
        crate::with_page_snapshot(self.page.0, |s| s.session.values().text(s.session.state()[2]).unwrap()).unwrap()
    }

    fn point(&mut self, kind: usize, y: f64, extra: &[Vec<u8>]) {
        self.now += 0.01;
        self.page.send_at(kind, [100., y], extra, self.now);
        self.render();
    }

    fn hover(&mut self, y: f64) {
        self.point(2, y, &[vec![0], vec![1]]);
    }

    fn leave(&mut self) {
        self.now += 0.01;
        for left in [&[int(2)][..], &[int(2), vec![0]]] {
            ask(self.page.0, &[text("pointer"), list(left), num(0.), num(0.), int(0), num(self.now), vec![2], int(3), int(0)]).unwrap();
        }
        self.render();
    }

    fn rest(&mut self) {
        self.now += 1.;
        self.render();
    }

    fn without(&mut self, gone: i64) {
        let rows: Vec<_> = (0..40).filter(|&row| row != gone).map(Input::Int).collect();
        self.set(0, Input::List(&rows));
        self.rest();
    }
}

#[test]
fn the_row_that_comes_under_a_resting_pointer_is_hovered_on_a_direct_page() {
    let mut view = View::open(HOVERED, 900);
    view.hover(300.);
    assert_eq!(view.hovered(), ["r7", "r7"]);
    for (phase, momentum) in [(1, 0), (2, 0), (4, 0), (0, 1)] {
        view.now += 0.1;
        view.page.send_at(3, [100., 300.], &[num(0.), num(-40.), int(phase), int(momentum), vec![2], int(0), vec![2], num(0.), num(-40.), int(1), num(view.now)], view.now);
        view.render();
    }
    for _ in 0..20 {
        view.step(-10., 4);
        view.render();
    }
    view.step(0., 8);
    view.rest();
    let row = ((view.offset() + 300.) / 40.) as usize;
    assert!(row > 9, "{row}");
    assert_eq!(view.hovered(), [format!("r{row}"), format!("r{row}")]);
    let told = view.told();
    let rows: Vec<usize> = told.split('+').skip(1).map(|part| part.split('-').next().unwrap().parse().unwrap()).collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{told}");
    assert_eq!(told.matches('-').count(), rows.len() - 1, "{told}");
    view.rest();
    assert_eq!(view.told(), told);
}

#[test]
fn a_file_held_over_reordered_chats_lights_the_new_recipient_before_landing() {
    let source = r#"
        state rows = range(0, 40)
        state recipient = ""
        state log = ""
        ScrollView { List(spacing: 0) {
            for i in rows key i {
                Text("chat \(i)").frame(width: 300, height: 40).dropKinds("files")
                    .onDropHover { log += (hovering ? "+" : "-") + str(i) }
                    .onDrop { recipient = str(i) }
            }
        } }.fillWidth().fillHeight()
    "#;
    for phase in ["land", "leave"] {
        let mut view = View::open(source, 930);
        let drag = |id, phase| {
            ask(id, &[text("drop"), text(phase), num(100.), num(300.), int(1), list(&[text("/a.txt")]), text(""), text("")]).unwrap();
        };
        drag(view.page.0, "over");
        view.rest();
        assert_eq!(view.told(), "+7");
        let mut rows: Vec<_> = (0..40).map(Input::Int).collect();
        rows.swap(7, 8);
        view.set(0, Input::List(&rows));
        assert_eq!(view.told(), "+7-7+8");
        drag(view.page.0, phase);
        assert_eq!(view.hovered()[0], if phase == "land" { "8" } else { "" });
        rows.swap(7, 8);
        view.set(0, Input::List(&rows));
        assert_eq!(view.told(), "+7-7+8-8");
    }
}

#[test]
fn a_row_that_replaces_a_removed_one_is_hovered_on_a_direct_page() {
    let mut view = View::open(HOVERED, 920);
    view.hover(300.);
    view.without(7);
    assert_eq!(view.hovered(), ["r8", "r8"]);
    assert!(view.told().ends_with("+8"), "{}", view.told());
}

#[test]
fn cancelling_a_stationary_press_keeps_the_pointer_over_the_results() {
    let source = HOVERED.replace(".onTap {}", ".onTap {}.onLongPress {}.windowPointerPress()");
    for left in [true, false] {
        let mut view = View::open(&source, 950);
        view.hover(300.);
        view.point(0, 300., &[int(1)]);
        if left { view.leave(); }
        ask(view.page.0, &[text("pointer"), list(&[int(7)]), num(0.), num(0.), int(0), num(view.now), vec![2], int(3), int(0)]).unwrap();
        view.without(3);
        let expected = if left { "-" } else { "r8" };
        assert_eq!(view.hovered(), [expected, expected], "left={left}");
        let told = view.told();
        view.rest();
        assert_eq!(view.told(), told);
    }
}

#[test]
fn a_pointer_that_left_or_holds_a_button_hovers_no_new_row_on_a_direct_page() {
    let mut view = View::open(HOVERED, 940);
    view.hover(300.);
    view.leave();
    assert_eq!(view.hovered(), ["-", "-"]);
    view.without(7);
    view.wheel(-120., 0);
    view.rest();
    assert_eq!(view.hovered(), ["-", "-"]);

    let mut view = View::open(HOVERED, 960);
    view.hover(300.);
    view.point(0, 300., &[int(1)]);
    let told = view.told();
    view.without(3);
    assert_eq!(view.told(), told);
    view.point(6, 250., &[int(3)]);
    let told = view.told();
    view.without(4);
    assert_eq!(view.told(), told);
    view.point(1, 250., &[vec![0], vec![1]]);
    view.rest();
    let row = view.hovered();
    assert_eq!(row[0], row[1]);
    assert_ne!(row[0], "-");
}

#[test]
fn a_list_that_glides_under_a_resting_pointer_builds_no_page_for_rows_that_hear_nothing() {
    let quiet = HOVERED.lines().filter(|line| !line.contains(".onHover")).collect::<Vec<_>>().join("\n");
    let plain = quiet.replace(".hoverColor(\"accent\").onTap {}", "");
    let work = |source: &str, context: usize, rests: bool| {
        let mut view = View::open(source, context);
        if rests { view.hover(300.) } else { view.rest() }
        let seen = |view: &View| crate::with_page_snapshot(view.page.0, |s| [s.session.evaluations(), s.session.revision(), s.display.drawing().unwrap().turn()]).unwrap();
        let before = seen(&view);
        for step in 0..40 {
            view.step(-60., if step == 0 { 1 } else { 4 });
            view.now += 0.02;
            view.render();
        }
        let (after, lit) = (seen(&view), view.hovered()[1].clone());
        for _ in 0..5 {
            view.rest();
        }
        let still = seen(&view);
        for _ in 0..5 {
            view.rest();
        }
        assert_eq!(seen(&view), still);
        ([after[0] - before[0], after[1] - before[1], after[2] - before[2]], lit)
    };
    let (gone, resting) = (work(&plain, 980, false), work(&plain, 1000, true));
    assert_eq!(resting, gone);
    let (gone, resting) = (work(&quiet, 1020, false), work(&quiet, 1040, true));
    assert_eq!(resting.0[..2], gone.0[..2]);
    assert_eq!(gone.1, "-");
    assert_ne!(resting.1, "-");
}

impl View {
    fn notch(&mut self, dx: f64, dy: f64, precise: bool, shift: bool) -> [f64; 2] {
        let before = self.scrolled();
        self.now += 1.;
        let exact = vec![1 + u8::from(precise)];
        let held = if shift { loom_runtime::controls::keyboard::SHIFT } else { 0 };
        self.page.send_at(3, [100., 100.], &[num(dx), num(dy), int(0), int(0), exact, int(held as usize), vec![1], num(dx), num(dy), int(1), num(self.now)], self.now);
        for _ in 0..60 {
            self.now += 1. / 60.;
            self.render();
        }
        let after = self.scrolled();
        [after[0] - before[0], after[1] - before[1]]
    }

    fn scrolled(&self) -> [f64; 2] {
        crate::with_page_snapshot(self.page.0, |s| [Kind::HScroll, Kind::Scroll].map(|kind| {
            let Some(at) = s.session.instances().iter().position(|i| i.kind == kind as u8) else { return 0. };
            let offset = s.layout.layout.offset(s.layout.element(at).unwrap());
            offset.x + offset.y
        })).unwrap()
    }
}

#[test]
fn a_notch_of_the_wheel_moves_a_direct_page_by_the_steps_of_the_mac() {
    let list = "ScrollView { VStack(spacing: 0) { for i in range(60) key i { Rect().frame(height: 40).fillWidth() } } }.fillWidth().fillHeight()";
    let strip = |wheel: &str, count: usize| format!("ScrollView {{ VStack(spacing: 0) {{
        ScrollView(.horizontal{wheel}) {{ HStack(spacing: 0) {{ for i in range({count}) key i {{ Rect().frame(width: 40, height: 200) }} }} }}.frame(height: 200).fillWidth()
        Rect().frame(height: 2000).fillWidth()
    }} }}.fillWidth().fillHeight()");
    let (plain, sideways, passes) = (strip("", 60), strip(", wheel: \"horizontal\"", 60), strip(", wheel: \"pass\"", 60));
    let cases = [
        (list, 0., -1., false, false, [0., 24.]),
        (list, 0., -7.5, false, false, [0., 180.]),
        (list, 0., -30., true, false, [0., 30.]),
        (&plain, 0., -1., false, false, [12., 0.]),
        (&plain, -1., 0., false, false, [12., 0.]),
        (&plain, -7.5, 0., false, true, [90., 0.]),
        (&plain, 0., -15., true, false, [15., 0.]),
        (&sideways, -1., 0., false, false, [12., 0.]),
        (&sideways, -2., 0., false, true, [24., 0.]),
        (&sideways, 0., -1., false, false, [0., 24.]),
        (&passes, 0., -1., false, false, [12., 0.]),
        (&passes, 0., -7.5, false, false, [90., 0.]),
    ];
    let moved: Vec<_> = cases.iter().enumerate().map(|(at, &(source, dx, dy, precise, shift, _))| View::open(source, 1100 + 20 * at).notch(dx, dy, precise, shift)).collect();
    assert_eq!(moved, cases.map(|case| case.5));
    let mut view = View::open(&strip(", wheel: \"pass\"", 8), 1400);
    let steps: Vec<_> = (0..4).map(|_| view.notch(0., -1., false, false)).collect();
    assert_eq!(steps, [[12., 0.], [8., 0.], [0., 24.], [0., 24.]]);
}

fn swipe(page: &PointerPage, at: [f64; 2], start: f64) {
    motion_tests::hosted(page.0);
    for (time, dx, phase) in [(0., 0., 1), (0.016, -60., 4), (0.032, -60., 4), (0.048, -60., 4), (0.6, 0., 8)] {
        let now = start + time;
        page.send_at(3, at, &[num(dx), int(0), int(phase), int(0), vec![2], int(0), vec![2], num(dx), int(0), int(1), num(now)], now);
        let surface = list(&[int(400), int(330), num(now), int(1), int(1), int(FLAGS), int(0), int(0)]);
        ask(page.0, &[text("render"), surface, list(&[])]).unwrap();
    }
}

#[test]
fn direct_pager_respects_overlays_and_their_bounds() {
    let pages = r#"
        state page = 0
        ZStack(alignment: .top) {
            Pager(selection: $page) {
                ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\(i)").frame(height: 40) } } }.id("p0")
                ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\(i)").frame(height: 40) } } }.id("p1")
            }.fillWidth().fillHeight().id("pager")
            OVERLAY
        }.fillWidth().fillHeight()
    "#;
    let strip = [200., 20.];
    let below = [200., 200.];
    for (overlay, point, next) in [
        (r#"Rect().frame(height: 40).fillWidth().blocksPaging().id("strip")"#, strip, Some(below)),
        (r#"ZStack { Rect().frame(height: 40).fillWidth().id("inner") }.frame(height: 40).fillWidth().blocksPaging().id("strip")"#, strip, Some(below)),
        (r#"ZStack { Rect().frame(width: 100, height: 40).blocksPaging().id("pill") }.fillWidth().frame(height: 40).id("strip")"#, strip, Some([20., 20.])),
        (r#"Rect().frame(height: 400).fillWidth().onTap {}.swallowsScroll().id("cover")"#, below, None),
    ] {
        let page = PointerPage::at_size(&pages.replace("OVERLAY", overlay), 0, [400, 330], 1., FLAGS);
        swipe(&page, point, 2.);
        assert_eq!(ask(page.0, &[text("read"), int(0)]).unwrap(), int(0), "{overlay}");
        {
            let handle = crate::find::<PageHandle>(page.0).unwrap();
            let lock = handle.lock().unwrap();
            let live = &lock.as_ref().unwrap().page;
            let snap = live.snapshot().unwrap();
            let element = |name| snap.layout.element(live.named_instance(name).unwrap() as usize).unwrap();
            assert_eq!(snap.layout.layout.offset(element("pager")).x, 0.);
            let second = element("p1");
            assert!(!snap.display.layers.iter().any(|layer| layer.element == second));
        }
        if let Some(point) = next {
            swipe(&page, point, 12.);
            assert_eq!(ask(page.0, &[text("read"), int(0)]).unwrap(), int(1), "{overlay}");
        }
    }
    for source in [
        pages.replace("OVERLAY", r#"Rect().frame(height: 40).fillWidth().id("strip")"#),
        pages.replace("OVERLAY", r#"Rect().frame(height: 40).fillWidth().blocksPaging(false).id("strip")"#),
        r#"
            state page = 0
            ZStack(alignment: .top) {
                Rect().frame(height: 40).fillWidth().blocksPaging().id("under")
                Pager(selection: $page) { Rect().id("p0"); Rect().id("p1") }.fillWidth().fillHeight().id("pager")
            }.fillWidth().fillHeight()
        "#.to_owned(),
    ] {
        let page = PointerPage::at_size(&source, 0, [400, 330], 1., FLAGS);
        swipe(&page, strip, 2.);
        assert_eq!(ask(page.0, &[text("read"), int(0)]).unwrap(), int(1), "{source}");
    }
}
