use super::{HELD, Presenter, Style, hold, is_root, open, present, slide};
use crate::page::{Output, motion_tests, step};
use loom_runtime::layout::tree::Kind;
use std::{collections::HashMap, sync::Mutex};

const PAGE: &str = "4c4f4f4d040002000723666630303030000000000002110003110005010a0003c8010b0003f02e000c00020a0003c8010b0003900301000100000700";

thread_local! { static REPAINTED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) }; }

pub(crate) fn kind(style: &Style) -> u32 { style.kind }
pub(crate) fn flags(style: &Style) -> u32 { style.flags }

pub(crate) fn follows_scroll(handle: u64, page: u64, row: (u32, u32)) -> bool {
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter()
        .position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap();
    let group = super::slide::inside_layers(handle, page, u32::MAX, scroll as u32).unwrap();
    let row = super::slide::inside_layers(handle, page, row.0, row.1).unwrap();
    assert!(!group.is_empty() && !row.is_empty());
    row.iter().any(|id| group.contains(id))
}

pub(crate) fn sample_rows(handle: u64, page: u64, target: u64) -> (usize, usize) {
    REPAINTED.with_borrow_mut(Vec::clear);
    present(handle, page, 2., 1, accept).unwrap();
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    crate::with_page_snapshot(page, |s| {
        let items = s.session.instances();
        let at = items.iter().position(|item| item.identity.0 == target).unwrap();
        let row = s.layout.element(at).unwrap();
        let mut other = 0;
        let mut moving = 0;
        for (id, node) in &state.previous.nodes {
            if is_root(*id) { continue; }
            let Some(element) = s.layout.element(node.instance as usize) else { continue };
            if s.layout.is_inside(element, row) {
                moving += 1;
            } else if row != element && !s.layout.is_inside(row, element) && REPAINTED.with_borrow(|ids| ids.contains(id)) {
                other += 1;
            }
        }
        (moving, other)
    }).unwrap()
}

pub(crate) extern "C" fn accept(track: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    if track == 1 && event == 2 { REPAINTED.with_borrow_mut(|ids| ids.push(id)); }
    true
}

thread_local! { static LAYERS: std::cell::RefCell<HashMap<(usize, u64), Style>> = std::cell::RefCell::default(); }

pub(crate) extern "C" fn keep_layers(display: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    if matches!(event, 2 | 8 | 9) { LAYERS.with_borrow_mut(|layers| layers.insert((display, id), style.clone())); }
    true
}

pub(crate) fn layers_on_page(handle: u64, display: usize) -> HashMap<(u64, u32, u32), [f64; 4]> {
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let sent = LAYERS.with_borrow(HashMap::clone);
    let at: HashMap<u64, usize> = state.previous.nodes.iter().enumerate().map(|(at, (id, _))| (*id, at)).collect();
    let mut found = HashMap::new();
    let mut open: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| is_root(*id)).map(|(id, _)| (*id, [0.; 2])).collect();
    while let Some((id, around)) = open.pop() {
        let style = sent.get(&(display, id)).cloned().unwrap_or_default();
        let place = [0, 1].map(|axis| around[axis] + style.frame[axis] + style.shift[axis]);
        if !is_root(id) { found.insert(state.previous.places[at[&id]].0, [place[0], place[1], style.frame[2], style.frame[3]]); }
        let turned = if style.kind == 6 { [style.args[4], style.args[5]] } else { [0.; 2] };
        let start = [0, 1].map(|axis| style.inner[axis] + style.frame[axis] - turned[axis]);
        open.extend(state.previous.nodes[at[&id]].1.children.iter().map(|&child| (child, [place[0] - start[0], place[1] - start[1]])));
    }
    found
}

fn on_a_page(body: impl Fn(u64, u32, &dyn Fn(f64) -> Option<bool>)) {
    let page = motion_tests::page(PAGE);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    body(page, scroll, &|distance| slide::slide(id.id, page, scroll, distance, 2., 0, accept));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_fresh_page_can_be_pulled_over_its_edge() {
    on_a_page(|_, _, slide| {
        assert_eq!([-2., -40., -182.5, 0.].map(slide), [Some(true); 4]);
    });
}

#[test]
fn a_fresh_page_never_slides_into_what_is_not_drawn() {
    on_a_page(|_, _, slide| {
        assert_eq!([0.5, 40.].map(slide), [Some(false); 2]);
        assert_eq!(slide(-40.), Some(true));
        assert_eq!(slide(0.5), Some(false));
    });
}

fn scroll_on(page: u64, scroll: u32, looks_ahead: bool) {
    let mut packet = motion_tests::packet(None, Some(scroll));
    packet[60] = if looks_ahead { 16 } else { 0 };
    assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
}

#[test]
fn a_page_that_moved_on_waits_for_its_next_picture() {
    on_a_page(|page, scroll, slide| {
        scroll_on(page, scroll, true);
        assert_eq!(slide(-1.), Some(false));
    });
}

#[test]
fn away_from_its_edges_a_page_slides_only_as_far_as_it_looked_ahead() {
    for (looks_ahead, expected) in [(false, [0., 0.]), (true, [f64::NEG_INFINITY, 480.])] {
        on_a_page(|page, scroll, _| {
            scroll_on(page, scroll, looks_ahead);
            let range = crate::with_page_snapshot(page, |s| {
                let e = s.layout.element(scroll as usize)?;
                Some(s.layout.slides_freely(s.session, e, s.display.surface()?.0)?.1)
            });
            assert_eq!(range.flatten(), Some(expected));
        });
    }
}

#[test]
fn a_grid_and_its_raised_heading_slide_without_repainting() {
    use std::cell::RefCell;
    thread_local! { static SENT: RefCell<Vec<(u32, u64, [f64; 2])>> = const { RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            SENT.with_borrow_mut(|updates| updates.push((event, id, s.inner)));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill("#ff0000").frame(width: 100, height: 100).aboveNatives()
                LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                    for i in range(60) key i {
                        Rect().fill("#3388cc").frame(width: 116, height: 154)
                    }
                }.frame(width: 368)
            }
        }.fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    scroll_on(page, scroll, true);
    for (raised, planes) in [(false, 1), (true, 2)] {
        let id = open().id;
        assert_eq!(super::present_raised(id, page, 2., raised, 0, accept, None), Some(1));
        let mut clips = slide::inside_layers(id, page, u32::MAX - 1, 0).unwrap();
        assert_eq!(clips.len(), planes);
        clips.sort_unstable();
        for step in 1..=60 {
            let distance = f64::from(step * 2);
            assert_eq!(slide::slide(id, page, scroll, distance, 2., 0, record), Some(true), "step {step}");
            let mut updates = SENT.take();
            updates.sort_unstable_by_key(|&(_, layer, _)| layer);
            let expected: Vec<_> = clips.iter().map(|&layer| (8, layer, [0., distance])).collect();
            assert_eq!(updates, expected, "raised {raised}, step {step}");
        }
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn a_list_with_something_raised_in_a_row_follows_a_pull_past_either_end() {
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(2) key i {
                    ZStack {
                        Rect().fill("#3388cc").frame(width: 116, height: 150)
                        if i == 1 { Rect().fill("#ff0000").frame(width: 40, height: 40).aboveNatives() }
                    }.frame(height: 150)
                }.rowHeight(150)
            }
        }.fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    for (raised, groups) in [(false, 1), (true, 2)] {
        let id = open().id;
        assert_eq!(super::present_raised(id, page, 2., raised, 3, keep_layers, None), Some(1));
        let state = crate::find::<Mutex<Presenter>>(id).unwrap();
        assert_eq!(state.lock().unwrap().previous.nodes.iter().filter(|(_, node)| node.style.flags == super::LIST_CONTENT).count(), groups);
        let before = layers_on_page(id, 3);
        for distance in [-40., 0., 24.] {
            assert_eq!(slide::slide(id, page, scroll, distance, 2., 3, keep_layers), Some(true), "raised {raised}, {distance}");
            let fills: Vec<f64> = layers_on_page(id, 3).iter().filter(|(_, frame)| matches!(frame[2], 40. | 116.)).map(|(key, frame)| before[key][1] - frame[1]).collect();
            assert!(fills.len() == 3 && fills.iter().all(|&by| by == distance), "raised {raised}, {distance}: {fills:?}");
        }
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn a_scroll_and_its_list_content_reuse_their_own_child_lists() {
    let page = motion_tests::test_page(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(100) key i {
                    Rect().fill("#3388cc").frame(width: 116, height: 40)
                }.rowHeight(40)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##);
    let mut presenter = Presenter::default();
    let mut buffers = None;
    for _ in 0..3 {
        let tree = crate::with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        let (content, rows) = tree.nodes.iter().find(|(_, n)| n.style.flags == super::LIST_CONTENT).unwrap();
        let (_, scroll) = tree.nodes.iter().find(|(_, n)| n.children.contains(content)).unwrap();
        assert_eq!(scroll.children, [*content]);
        assert!(rows.children.len() > scroll.children.capacity());
        let current = (scroll.children.as_ptr(), rows.children.as_ptr());
        assert_eq!(*buffers.get_or_insert(current), current);
        presenter.spare = tree.emptied();
    }
    assert!(crate::free(page));
}

#[test]
fn a_slide_goes_on_from_where_a_scrolled_frame_left_the_rows() {
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(20) key i {
                    ZStack {
                        Rect().fill("#3388cc").frame(width: 116, height: 150)
                        if i % 3 == 1 { Rect().fill("#ff0000").frame(width: 40, height: 40).aboveNatives() }
                    }.frame(height: 150)
                }.rowHeight(150)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    for raised in [false, true] {
        let id = open().id;
        scroll_on(page, scroll, true);
        assert!(super::present_raised(id, page, 2., raised, 3, keep_layers, None).is_some());
        let mut kept = 0;
        for by in [7_i64, 9, -12, 15, -4, -10, 6] {
            let mut packet = motion_tests::packet(None, Some(scroll));
            let end = packet.len() - 8;
            packet[end..].copy_from_slice(&by.to_le_bytes());
            packet[60] = 16;
            assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
            assert!(super::present_raised(id, page, 2., raised, 3, keep_layers, None).is_some());
            let state = crate::find::<Mutex<Presenter>>(id).unwrap();
            kept += usize::from(state.lock().unwrap().slide.as_ref().is_some_and(|plan| plan.slid.is_some()));
            let other = open().id;
            assert!(super::present_raised(other, page, 2., raised, 4, keep_layers, None).is_some());
            let drawn = layers_on_page(other, 4);
            for distance in [3., -2., 0.] {
                if slide::slide(id, page, scroll, distance, 2., 3, keep_layers) != Some(true) { continue }
                for (key, frame) in layers_on_page(id, 3).iter().filter(|(_, frame)| matches!(frame[2], 40. | 116.)) {
                    if let Some(new) = drawn.get(key) {
                        assert_eq!(frame[1], new[1] - distance, "raised {raised}, {by}, {distance}");
                    }
                }
            }
            assert!(crate::free(other));
        }
        assert!(kept > 0, "raised {raised}: no frame was slid");
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn every_layer_keeps_its_place_through_fast_scrolls_in_both_directions() {
    fn offset(page: u64, scroll: u32) -> [f64; 2] {
        crate::with_page_snapshot(page, |s| {
            let e = s.layout.element(scroll as usize).unwrap();
            [s.layout.layout.tree.offset(e).y, s.layout.layout.tree.max_offset(e)]
        }).unwrap()
    }
    fn scroll_to(page: u64, scroll: u32, target: f64) {
        let mut packet = motion_tests::packet(None, Some(scroll));
        packet[60] = 16;
        let last = packet.len() - 8;
        packet[last - 1] = 4;
        packet[last..].copy_from_slice(&(target - offset(page, scroll)[0]).to_le_bytes());
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        assert!((offset(page, scroll)[0] - target).abs() < 1e-6);
    }
    for (rows, raised) in [(5, false), (5, true), (60, false), (60, true)] {
        let source = r##"
            ZStack(alignment: .topLeading) {
                ScrollView {
                    List(spacing: 0) {
                        for i in range(ROWS) key i {
                            ZStack {
                                Rect().fill("#3388cc").frame(width: 116, height: 150)
                                if i % 3 == 1 { Rect().fill("#ff0000").frame(width: 40, height: 40).aboveNatives() }
                            }.frame(height: 150)
                        }.rowHeight(150)
                    }
                }.fillWidth().fillHeight()
                Rect().fill("#00ff00").frame(width: 34, height: 34).aboveNatives()
            }.fillWidth().fillHeight()
        "##.replace("ROWS", &rows.to_string());
        let [page, still] = [0; 2].map(|_| motion_tests::hosted(motion_tests::test_page(&source)));
        let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
        let id = open().id;
        super::present_raised(id, page, 2., raised, 6, keep_layers, None).unwrap();
        let end = offset(page, scroll)[1];
        let (mut at, mut by, mut slid) = (0., 37., 0);
        for turn in 0..200 {
            at += by;
            if turn % 7 == 6 || at < -90. || at > end + 90. { by = -by.signum() * f64::from(23 + turn * 31 % 90); }
            let shown = offset(page, scroll)[0];
            let rest = f64::clamp(at, 0., end);
            if turn % 5 != 4 && slide::slide(id, page, scroll, at - shown, 2., 6, keep_layers) == Some(true) {
                slid += 1;
            } else {
                scroll_to(page, scroll, rest);
                super::present_raised(id, page, 2., raised, 6, keep_layers, None).unwrap();
                if at != rest && slide::slide(id, page, scroll, at - rest, 2., 6, keep_layers) != Some(true) { at = rest; }
            }
            scroll_to(still, scroll, rest);
            let fresh = open().id;
            super::present_raised(fresh, still, 2., raised, 7, keep_layers, None).unwrap();
            let (shown, expected) = (layers_on_page(id, 6), layers_on_page(fresh, 7));
            let mut compared = 0;
            for (key, frame) in expected.iter().filter(|(_, frame)| matches!(frame[2], 34. | 40. | 116.)) {
                let place = if frame[2] == 34. { frame[1] } else { frame[1] + rest - at };
                if place + frame[3] <= 0. || place >= 480. { continue; }
                compared += 1;
                let found = shown.get(key).map(|layer| layer[1]);
                assert!(found.is_some_and(|y| (y - place).abs() < 1e-6), "rows {rows}, raised {raised}, turn {turn} at {at}: {found:?} instead of {place}");
            }
            assert!(compared > 2);
            LAYERS.with_borrow_mut(|layers| layers.retain(|key, _| key.0 != 7));
            assert!(crate::free(fresh));
        }
        assert!(slid > 50, "{slid}");
        assert!(crate::free(id) && crate::free(page) && crate::free(still));
    }
}

#[test]
fn a_held_row_keeps_its_content_in_place_while_the_list_scrolls() {
    static SENT: Mutex<Option<HashMap<u64, Style>>> = Mutex::new(None);
    extern "C" fn keep(_: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            SENT.lock().unwrap().get_or_insert_default().insert(id, style.clone());
        }
        true
    }
    fn misplaced(handle: u64) -> Vec<[f64; 2]> {
        let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
        let state = state.lock().unwrap();
        let sent = SENT.lock().unwrap();
        let sent = sent.as_ref().unwrap();
        let mut found = Vec::new();
        let mut open: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| is_root(*id)).map(|(id, _)| (*id, [0.; 2])).collect();
        while let Some((id, around)) = open.pop() {
            let node = &state.previous.nodes.iter().find(|(other, _)| *other == id).unwrap().1;
            let style = sent.get(&id).cloned().unwrap_or_default();
            let place = [0, 1].map(|axis| around[axis] + style.frame[axis] + style.shift[axis]);
            let start = if is_root(id) || matches!(style.kind, 4 | HELD) { [0, 1].map(|axis| style.frame[axis] + style.inner[axis]) } else { [0.; 2] };
            if !is_root(id) && [0, 1].iter().any(|&axis| (place[axis] - node.style.frame[axis]).abs() > 1e-6) {
                found.push([place[1], node.style.frame[1]]);
            }
            open.extend(node.children.iter().map(|&child| (child, [place[0] - start[0], place[1] - start[1]])));
        }
        found
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView { VStack(spacing: 0) {
            for i in range(9) key i {
                ZStack {
                    Rect().fill("#dddddd").frame(width: 100, height: 600)
                    Rect().fill("#cc0000").frame(width: 20, height: 20)
                }
            }
        } }.fillHeight()
    "##));
    let (scroll, rows) = crate::with_page_snapshot(page, |s| {
        let list = s.session.instances();
        let rows: Vec<_> = list.iter().filter(|one| one.kind == Kind::ZStack as u8).map(|one| one.identity.0).collect();
        (list.iter().position(|one| one.kind == Kind::Scroll as u8).unwrap() as u32, rows)
    }).unwrap();
    for held in [None, Some(rows[0]), Some(rows[1])] {
        SENT.lock().unwrap().take();
        let id = open().id;
        for (offset, is_held) in [(0_i64, true), (23, true), (140, true), (90, true), (117, false), (60, false), (0, false)] {
            if let Some(row) = held {
                hold(id, row, is_held);
            }
            let mut packet = motion_tests::packet(None, Some(scroll));
            let end = packet.len() - 8;
            packet[end..].copy_from_slice(&offset.to_le_bytes());
            assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
            assert!(present(id, page, 2., 0, keep).is_some());
            assert_eq!(misplaced(id), Vec::<[f64; 2]>::new(), "held {held:?} at {offset}");
        }
        assert!(crate::free(id));
    }
    assert!(crate::free(page));
}

#[test]
fn an_empty_hit_target_scrolls_with_the_badge_it_covers() {
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().background("#45779daa").frame(width: 112, height: 22).cornerRadius(11, curve: "continuous")
                            .offset(x: 154, y: 4).animation(duration: 0.25, curve: "easeOut")
                        Rect().fill("#ffffff").frame(width: 96, height: 17).offset(x: 162, y: 7)
                        Rect().frame(width: 112, height: 22).offset(x: 154, y: 4)
                            .accessibility("Today", role: "button").onAccessibilityPress { emit("choose", i) }
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.fillWidth().fillHeight()
    "##));
    assert_shared_slide(page, 1., 20);
}

#[test]
fn a_picture_and_its_centered_overlay_share_fractional_scroll_steps() {
    let doc = motion_tests::test_document(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#3366ff").frame(width: 4, height: 116).offset(x: 38, y: 12)
                        Image("cover").frame(width: 292, height: 108).offset(x: 48, y: 16)
                        ZStack {
                            Image("play").frame(width: 28, height: 28)
                        }.frame(width: 292, height: 108).offset(x: 48, y: 16).hitThrough()
                        ZStack {}.frame(width: 292, height: 108).offset(x: 48, y: 16).hitThrough()
                        Image("photo").frame(width: 56, height: 56).cornerRadius(8).offset(x: 352, y: 8)
                        Image("tile").frame(width: 26, height: 24).cornerRadius(3).offset(x: 352, y: 68)
                        Image("tile").frame(width: 26, height: 24).cornerRadius(3).offset(x: 382, y: 68)
                        Image("thumbnail").frame(width: 30, height: 30).offset(x: 352, y: 96)
                        HStack {
                            Image("reaction").frame(width: 12, height: 12)
                            Text("47")
                        }.frame(width: 44, height: 20).background("#3377ffaa").cornerRadius(10).offset(x: 56, y: 98)
                        Image("share").frame(width: 28, height: 28).glass(radius: 14).offset(x: 300, y: 82)
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1.125, 40);
}

#[test]
fn a_counter_bar_and_its_hit_area_scroll_with_the_post() {
    let doc = motion_tests::test_document(r##"
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().background("#168acd26").frame(width: 315, height: 1).offset(x: 46, y: 72)
                        for j in range(3) key j {
                            Image("avatar").frame(width: 22, height: 22).cornerRadius(11)
                                .offset(x: 65 + j * 19, y: 82)
                        }
                        Text("24 Comments").font(size: 13).lineLimit(1).counter().offset(x: 132, y: 84)
                        Image("arrow").frame(width: 12, height: 12).offset(x: 348, y: 87)
                        ZStack {}.frame(width: 315, height: 42).offset(x: 46, y: 72).hitThrough().id("comments-\(i)")
                    }.frame(height: 144).fillWidth()
                }.rowHeight(144)
            }
        }.scrollIndicators(false).fillWidth().fillHeight()
    "##);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1., 60);
    assert_shared_slide(crate::page::host::tests::hosted_document(&doc, 1), 1.125, 60);
}

fn assert_shared_slide(page: u64, delta: f64, transforms: usize) {
    thread_local! { static WRITES: std::cell::RefCell<Vec<(u32, u64, u32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 8 | 9) {
            WRITES.with_borrow_mut(|writes| writes.push((event, id, style.kind)));
        }
        true
    }
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    packet[last - 1] = 4;
    packet[last..].copy_from_slice(&delta.to_le_bytes());
    let mut content = Vec::new();
    for y in 1..=61 {
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        present(id, page, 2., 0, record).unwrap();
        let writes = WRITES.take();
        if y == 1 {
            assert!(writes.iter().filter(|&&(event, _, kind)| event == 2 && kind == 6).count() >= transforms, "{writes:?}");
            content = slide::inside_layers(id, page, u32::MAX, scroll).unwrap();
            assert_eq!(content.len(), 1);
        } else {
            assert_eq!(writes, [(8, content[0], 5)], "step {y}");
        }
    }
    assert!(crate::free(id) && crate::free(page));
}

pub(crate) fn jump_rows(handle: u64, page: u64, scroll: u32) -> (HashMap<i64, u64>, Vec<u64>, usize) {
    thread_local! { static WRITTEN: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 2 | 8 | 9) {
            WRITTEN.with_borrow_mut(|ids| ids.push(id));
        }
        true
    }
    present(handle, page, 2., 0, record).unwrap();
    let layers = slide::inside_layers(handle, page, u32::MAX, scroll).unwrap();
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let slid = state.slide.as_ref().and_then(|plan| plan.slid).unwrap_or(0.);
    let rows = state.previous.nodes.iter().filter_map(|(id, n)| {
        (n.style.frame[2..] == [300., 56.]).then_some(((n.style.frame[1] - slid).round() as i64, *id))
    }).collect();
    (rows, WRITTEN.take(), layers.len())
}

#[test]
fn grouped_rows_stay_in_content_coordinates_while_a_heading_collapses() {
    thread_local! { static CHANGES: std::cell::RefCell<Vec<(u32, u64, u32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, id: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 3 | 8 | 9) {
            CHANGES.with_borrow_mut(|updates| updates.push((event, id, s.kind)));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    ZStack(alignment: .topLeading) {
                        Rect().gradient(space: "tint").frame(height: 69).fillWidth().cornerRadius(26)
                        Rect().fill("#ff0000").frame(width: 52, height: 52).cornerRadius(26)
                        Rect().fill("#445566").frame(width: 20, height: 20).margin(leading: 140, top: 6)
                    }.frame(width: 380, height: 69).margin(top: 100)
                    Rect().fill("#112233").frame(height: 16).fillWidth()
                    ZStack(alignment: .topLeading) {
                        VStack(spacing: 0) {
                            for i in range(4) key i {
                                Rect().gradient(space: "tint").cornerRadius(0.01, curve: "path").frame(height: 57).fillWidth()
                            }
                        }.fillWidth()
                        VStack(spacing: 0) {
                            for i in range(4) key i {
                                Rect().fill("#ff0000").frame(width: 80, height: 18).margin(top: 19, bottom: 20)
                            }
                        }
                    }.frame(width: 380, height: 228).cornerRadius(18, curve: "path").clip()
                    Rect().fill("#112233").frame(height: 16).fillWidth()
                    Spacer().frame(height: 1800)
                }.fillWidth()
            }.fillHeight()
            Rect().fill("#445566").frame(width: 90, height: 22)
                .offset(x: 125, y: 110).scrollPath(offset: 0, at: [0, 60], x: [125, 145], y: [110, 50], scale: [1, 0.8])
        }.fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    packet[last..].copy_from_slice(&1i64.to_le_bytes());
    let mut heading = None;
    for y in 1..=90 {
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        present(id, page, 2., 0, record).unwrap();
        let changes = CHANGES.take();
        if y == 1 {
            assert_eq!(changes.iter().filter(|&&(event, _, kind)| event == 0 && kind == 15).count(), 2);
            let state = crate::find::<Mutex<Presenter>>(id).unwrap();
            let state = state.lock().unwrap();
            for (_, gradient) in state.previous.nodes.iter().filter(|(_, n)| n.style.kind == 15) {
                assert_eq!(gradient.style.frame[3], 1360.);
            }
            heading = changes.iter().find(|&&(event, _, kind)| event == 2 && kind == 6).map(|&(_, id, _)| id);
            continue;
        }
        let mut expected = vec![(8, 4), (8, 5), (8, 5)];
        if y <= 60 {
            expected.extend([(0, 6), (2, 6)]);
        }
        let mut actual = changes.iter().map(|&(event, id, kind)| {
            if kind == 6 { assert_eq!(Some(id), heading); }
            (event, kind)
        }).collect::<Vec<_>>();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected, "step {y}");
    }
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn headings_travelling_together_share_their_raised_plane() {
    thread_local! { static WRITES: std::cell::RefCell<Vec<(u32, u32, f64)>> = const { std::cell::RefCell::new(Vec::new()) }; }
    extern "C" fn record(_: usize, event: u32, _: u64, _: u64, _: u32, s: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if matches!(event, 0 | 2 | 3 | 8 | 9) {
            WRITES.with_borrow_mut(|updates| updates.push((event, s.kind, s.inner[1])));
        }
        true
    }
    let page = motion_tests::hosted(motion_tests::test_page(r##"
        ZStack(alignment: .topLeading) {
            ScrollView {
                Rect().fill("#112233").frame(height: 2200).fillWidth()
            }.fillHeight()
            ZStack(alignment: .topLeading) {
                Rect().fill("#445566").frame(width: 90, height: 22)
                    .offset(y: 110).scrollPath(offset: 0, at: [0, 60], y: [110, 50])
                Rect().fill("#778899").frame(width: 80, height: 18)
                    .offset(y: 134).scrollPath(offset: 0, at: [0, 60], y: [134, 74])
            }.fillWidth().fillHeight().aboveNatives()
        }.fillWidth().fillHeight()
    "##));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let id = open().id;
    present(id, page, 2., 0, record).unwrap();
    WRITES.take();
    let mut packet = motion_tests::packet(None, Some(scroll));
    let last = packet.len() - 8;
    for direction in [1i64, -1] {
        packet[last..].copy_from_slice(&direction.to_le_bytes());
        for step_no in 1..=60 {
            assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
            present(id, page, 2., 0, record).unwrap();
            let offset = f64::from(if direction > 0 { step_no } else { 60 - step_no });
            let mut changes = WRITES.take();
            changes.sort_by_key(|change| change.0);
            assert_eq!(changes, [(8, 4, offset), (9, 0, offset)]);
        }
    }
    assert!(crate::free(id) && crate::free(page));
}

pub(crate) fn raised(page: u64, scale: f64) -> (Vec<u32>, usize) {
    let handle = open().id;
    assert_eq!(present(handle, page, scale, 0, accept), Some(1));
    let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let nodes: HashMap<_, _> = state.previous.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let (mut open, mut found) = (nodes[&super::UPPER_ROOT].children.clone(), Vec::new());
    while let Some(id) = open.pop() {
        open.extend(&nodes[&id].children);
        if nodes[&id].children.is_empty() { found.push(nodes[&id].instance) }
    }
    found.sort_unstable();
    let count = nodes.len();
    drop(state);
    assert!(crate::free(handle));
    (found, count)
}

pub(crate) fn presented(page: u64) -> u64 {
    let id = open();
    assert!(present(id.id, page, 2., 0, accept).is_some());
    id.id
}

pub(crate) fn slides(handle: u64, page: u64, scroll: u32, distance: f64) -> Option<bool> {
    slide::slide(handle, page, scroll, distance, 2., 0, accept)
}

#[test]
fn a_frame_that_only_scrolled_is_slid_by_the_page() {
    use super::{SlideMove, SlideTurn, turn};
    let page = motion_tests::page(PAGE);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let scroll = crate::with_page_snapshot(page, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap() as u32;
    let moved = |distance| SlideMove { distance, scroll, vertical: true, ..SlideMove::default() };
    let frame = |moves: &[SlideMove], shown| turn(id.id, page, moves, shown, 2., 0., 0, accept);
    let still = (u32::MAX, 0.);
    let revision = crate::with_page_snapshot(page, |s| s.revision).unwrap();
    let slid = |distance| SlideTurn { distance, revision, scroll, slid: true, render: false, due: false };
    assert_eq!(frame(&[moved(-40.)], still), slid(-40.));
    assert_eq!(frame(&[moved(-40.)], (scroll, -40.)), SlideTurn { slid: false, ..slid(-40.) });
    assert_eq!(frame(&[moved(0.)], (scroll, -40.)), slid(0.));
    assert_eq!(frame(&[], (scroll, -40.)), slid(0.));
    assert_eq!(frame(&[moved(-40.), moved(-3.)], still), SlideTurn::RENDER);
    assert_eq!(frame(&[SlideMove { vertical: false, ..moved(-40.) }], still), SlideTurn::RENDER);
    assert_eq!(frame(&[SlideMove { missing: true, ..moved(0.) }], still), SlideTurn::RENDER);
    assert_eq!(frame(&[moved(f64::NAN)], still), SlideTurn::RENDER);
    assert_eq!(frame(&[moved(40.)], still), SlideTurn::RENDER);
    assert_eq!(frame(&[SlideMove { bounce: -40.3, ..moved(-40.3) }], (u32::MAX, f64::NAN)), slid(-40.5));
    assert_eq!(frame(&[moved(-40.5)], (u32::MAX, f64::NAN)), slid(-40.5));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_slide_says_when_the_page_has_work_due() {
    use super::{SlideTurn, turn};
    let asked = |page, now| {
        let turn = turn(0, page, &[], (u32::MAX, 0.), 2., now, 0, accept);
        assert_eq!(Some(turn.revision), crate::with_page_snapshot(page, |s| s.revision));
        SlideTurn { revision: 0, ..turn }
    };
    let idle = SlideTurn { distance: 0., revision: 0, scroll: u32::MAX, slid: false, render: false, due: false };
    let due = SlideTurn { due: true, ..idle };
    let timed = motion_tests::test_page("state shown = false\nif shown { Rect().frame(height: 10).onAppear { after(2) { emit(\"done\", 1) } } }\nSpacer()");
    assert_eq!(asked(timed, 100.), idle);
    motion_tests::change(timed, 1., true);
    let answer = crate::page::motion(timed);
    let at = f64::from_le_bytes(crate::find::<Vec<u8>>(answer.id).unwrap()[1..9].try_into().unwrap());
    assert!(at.is_finite() && crate::free(answer.id));
    assert_eq!(asked(timed, at - 0.1), idle);
    assert_eq!(asked(timed, at), due);
    let moving = motion_tests::test_page("ScrollView { VStack { Rect().frame(height: 2000) Rect().frame(height: 100).id(\"end\") } }.frame(width: 200, height: 200)");
    assert_eq!(asked(moving, 0.), idle);
    let jump = crate::scroll::request("end", 0, "", 0., true, f64::NAN).unwrap();
    assert!(crate::page::request_scroll(moving, jump, None, true).is_some());
    assert_eq!(asked(moving, 0.), due);
    assert!(crate::free(timed) && crate::free(moving));
}

#[test]
fn hosted_views_keep_the_order_of_the_document_between_the_planes() {
    use loom_runtime::session::Input;
    let document = motion_tests::test_document(r##"
        meta nativesFollowPaintOrder = true
        ZStack(alignment: .topLeading) {
            Rect().fill("#102030").frame(width: 200, height: 180).belowNatives()
            Media("later").frame(width: 40, height: 20).zIndex(1)
            Media("first").frame(width: 40, height: 20)
            Media("raised").frame(width: 40, height: 20).aboveNatives()
            Media("layer:drawn").frame(width: 24, height: 24)
            Rect().fill("#ff0000").frame(width: 30, height: 30).margin(leading: 10, top: 10).aboveNatives()
            ScrollView {
                ZStack(alignment: .topLeading) {
                    Media("scrolled").frame(width: 140, height: 80).margin(leading: 20, top: 40)
                    Rect().fill("#00ff00").frame(width: 40, height: 20).margin(leading: 60, top: 70).aboveNatives()
                }.frame(width: 180, height: 260)
            }.frame(width: 180, height: 100).margin(leading: 10, top: 60)
        }.frame(width: 200, height: 180)
    "##);
    let page = crate::page::host::tests::hosted_document(&document, 2);
    let display = super::open_with_controls(true).id;
    motion_tests::render(page, 200, 180);
    let names: Vec<_> = crate::with_page_snapshot(page, |s| {
        let mut names = Vec::new();
        s.layout.visit_paint_order(|kind, at| {
            if kind == Kind::Media { names.push(s.session.instances()[at as usize].identity.0) }
        });
        names
    }).unwrap();
    assert_eq!(names.len(), 5);
    let slots = crate::page::query(page, &[Input::Text("mediaSlots"), Input::List(&[Input::Int(Kind::Media as i64)]), Input::Int(0), Input::Bool(false), Input::List(&[]), Input::Bool(false), Input::List(&[])]).unwrap();
    assert_eq!(u32::from_le_bytes(slots[8..12].try_into().unwrap()), 4, "drawn media is no hosted view");
    let mut at = 16;
    let mut ranked = Vec::new();
    while at < slots.len() {
        let length = u32::from_le_bytes(slots[at..at + 4].try_into().unwrap()) as usize;
        let record = &slots[at + 4..at + 4 + length];
        ranked.push((u32::from_le_bytes(record[..4].try_into().unwrap()), u64::from_le_bytes(record[5..13].try_into().unwrap())));
        at += 4 + length;
    }
    ranked.sort_unstable();
    let order: Vec<_> = ranked.iter().map(|slot| slot.1).collect();
    assert!(order.iter().all(|id| names.contains(id)));
    assert_eq!(order, names.iter().copied().filter(|id| order.contains(id)).collect::<Vec<_>>());
    let raised = |display| {
        let state = crate::find::<Mutex<Presenter>>(display).unwrap();
        let state = state.lock().unwrap();
        let below = |root| {
            let (mut open, mut drawn) = (vec![root], 0);
            while let Some(id) = open.pop() {
                let Some((_, node)) = state.previous.nodes.iter().find(|(known, _)| *known == id) else { continue };
                drawn += usize::from(id != root && node.children.is_empty());
                open.extend(&node.children);
            }
            drawn
        };
        (below(super::LOWER_ROOT), below(super::UPPER_ROOT))
    };
    assert_eq!(present(display, page, 2., 0, accept), Some(1));
    assert_eq!(raised(display), (1, 2));
    assert_eq!(super::present_raised(display, page, 2., true, 0, accept, None), Some(1));
    assert_eq!(raised(display), (1, 3));
    assert!(crate::free(display) && crate::free(page));
}
