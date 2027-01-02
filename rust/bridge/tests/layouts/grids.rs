use crate::{
    language::{binding, compiled, declared, list, record},
    view::*,
};
use loom_compiler::{PropKey, Value};
use loom_runtime::{
    environment::Environment,
    host::{Kind as Function, PureHost},
    layout::{rows::is_measured, tree::Kind},
    model::{self, Trust},
    session::{Input, ListOp},
    values::{Result, Values},
};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const GRID: &str = "state items = []
ScrollView {
    LazyGrid(columns: 4, spacing: 8, rowSpacing: 12) {
        for item in items key item.id {
            if item.head {
                Rect().frame(height: 24).section()
            } else {
                Rect().frame(height: item.h)
            }
        }
    }
}";

const ADAPTIVE: &str = "state items = []
ScrollView {
    LazyGrid(minCellWidth: 60, spacing: 4, cellHeight: 40) {
        for item in items key item.id {
            if item.head { Rect().frame(height: 24).sticky() }
            else { Rect().frame(height: 40) }
        }
    }
}";

const PAGE: Opening = Opening { size: [320., 480.], ..CHAT };

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    id: i64,
    height: f64,
    is_head: bool,
}

fn cell(id: i64) -> Cell {
    Cell { id, height: 50., is_head: false }
}

fn head(id: i64) -> Cell {
    Cell { is_head: true, ..cell(id) }
}

fn cells(cells: impl IntoIterator<Item = Cell>) -> Value {
    list(cells.into_iter().map(|cell| record([("id", cell.id.into()), ("h", cell.height.into()), ("head", cell.is_head.into())])))
}

fn open(source: &str, items: &[Cell]) -> View {
    View::new(source, &[("items", cells(items.iter().copied()))], PAGE)
}

fn built(source: &str, items: &[Cell]) -> View {
    let mut view = open(source, items);
    view.build(0..items.len() as u32);
    view
}

fn patched(view: &mut View, key: i64, height: f64) {
    view.edit("items", &[ListOp::Patch { key: Input::Int(key), fields: &[("h", Input::Double(height))], at: None }]);
}

fn rects(view: &View) -> Vec<[f64; 4]> {
    view.all(Kind::Rect).into_iter().map(|cell| view.frame(cell)).collect()
}

#[test]
fn only_changed_rows_are_measured_again_and_stand_as_in_a_new_layout() {
    for container in ["LazyGrid(columns: 4, spacing: 8, rowSpacing: 12)", "List(spacing: 6)"] {
        let source = format!(
            "state items = []\nScrollView {{ {container} {{ for item in items key item.id {{ Text(\"cell \\(item.id)\").frame(height: item.h) }} }} }}"
        );
        let mut items: Vec<_> = (0..24).map(|id| Cell { height: (40 + id % 5) as f64, ..cell(id) }).collect();
        let mut view = built(&source, &items);
        for changed in [&[23][..], &[0, 9, 10], &[5]] {
            for &id in changed {
                items[id].height = 90. + id as f64;
                patched(&mut view, id as i64, items[id].height);
            }
            view.letters.asked.clear();
            view.layout();
            let mut asked = std::mem::take(&mut view.letters.asked);
            asked.dedup();
            assert!(asked.iter().all(|text| changed.iter().any(|id| *text == format!("cell {id}"))), "{changed:?} {asked:?}");
            view.layout();
            assert!(view.letters.asked.is_empty());
            let new = built(&source, &items);
            assert_eq!(view.geometry().offsets, new.geometry().offsets);
            let frames = |view: &View| view.all(Kind::Text).into_iter().map(|text| view.frame(text)).collect::<Vec<_>>();
            assert_eq!(frames(&view), frames(&new));
        }
    }
}

#[test]
fn sticky_rows_and_sections_follow_separate_edits() {
    let source = "state items = []
ScrollView {
    List(spacing: 0) {
        for item in items key item.id {
            Rect().frame(height: item.h).sticky(item.head).section(item.id == 42)
        }
    }
}";
    let short = |id| Cell { height: 24., ..head(id) };
    let mut items: Vec<_> = (0..100).map(cell).collect();
    let mut view = open(source, &items);
    let mut check = |items: &[Cell], headers: &[usize], section: usize| {
        view.change("items", cells(items.iter().copied()));
        let facts = view.facts();
        assert_eq!(facts.sticky, headers);
        let mut sections = [headers, &[section]].concat();
        sections.sort();
        assert_eq!(facts.sections, sections);
    };
    check(&items, &[], 42);
    items[0] = short(0);
    items[5] = short(5);
    check(&items, &[0, 5], 42);
    items[5] = cell(5);
    items.insert(1, short(100));
    check(&items, &[0, 1], 43);
    items[81] = short(80);
    items.remove(99);
    check(&items, &[0, 1, 81], 43);
    items[48] = short(47);
    items[51] = short(50);
    check(&items, &[0, 1, 48, 51, 81], 43);
}

#[test]
fn a_header_at_one_index_reads_only_that_row() {
    for condition in ["i == 2", "2 == i"] {
        let source = format!(
            "state items = []
ScrollView {{
    List {{
        for item, i in items key item.id {{
            if {condition} {{ Text(\"Header\").sticky(item.head).section() }}
            Text(\"Row\")
        }}
    }}
}}"
        );
        let mut items: Vec<_> = (0..500).map(cell).collect();
        items[2] = head(2);
        let mut view = open(&source, &items);
        let node = view.session().instances()[view.lists()[0]].node.0;
        assert_eq!(view.page.with_session(|session| session.header_inputs(node)).unwrap().single, Some(2));
        let facts = view.facts();
        assert_eq!((&*facts.sticky, &*facts.sections), (&[2][..], &[2][..]));
        view.change("items", cells(items[..2].iter().copied()));
        assert!(view.facts().sections.is_empty());
        view.change("items", cells(items.iter().rev().copied()));
        let facts = view.facts();
        assert_eq!((&*facts.sticky, &*facts.sections), (&[][..], &[2][..]));
    }
}

#[test]
fn a_key_with_a_prefix_is_read_from_the_item() {
    let source = "state items = []\nScrollView { List { for item in items key \"row:\\(item.id)\" { Text(\"Row\") } } }";
    let items = list((0..500).map(|id| record([("id", id.into())])).chain([record([("id", "東京".into())])]));
    let mut view = View::new(source, &[("items", items)], PAGE);
    let list = view.session().instances()[view.lists()[0]];
    let mut find = |key: &str| view.page.with_session(|session| session.lazy_index_in(list.identity, Input::Text(key), None)).unwrap();
    assert_eq!((find("row:東京"), find("row:42")), (Some(500), Some(42)));
    view.build([42]);
    let row = view.session().instances().iter().find(|row| row.row_index == Some(42)).unwrap().row_key.unwrap();
    assert_eq!(view.session().values().text(row).unwrap(), "row:42");
}

#[test]
fn headers_that_read_their_neighbours_follow_the_edits_of_a_list() {
    for (condition, is_local) in [
        ("i == 0 || item.h != items[i - 1].h", true),
        ("item.h != items[i + 1].h && show", false),
        ("items[i - 2].h == items[i + 1].h", false),
        ("i == 3 || items[i - 1].head", false),
        ("i == items.count - 1 || items[i - 1].head", false),
        ("(show ? others : items)[i - 1].head", false),
    ] {
        let source = format!(
            "state items = []
state others = [[\"head\": true], [\"head\": false], [\"head\": true]]
state show = true
ScrollView {{
    List(spacing: 0) {{
        for item, i in items key item.id {{
            if {condition} {{ Rect().frame(height: 24).sticky() }}
            Rect().frame(height: 40)
        }}
    }}
}}"
        );
        let tall = |id, height| Cell { height, ..cell(id) };
        let mut items: Vec<_> = (0..400).map(|id| Cell { height: (id / 3 % 2) as f64, is_head: id % 5 == 0, ..cell(id) }).collect();
        let mut view = open(&source, &items);
        view.facts();
        let mut check = |items: &[Cell], ops: &[ListOp<'_>]| {
            let before = view.session().evaluations();
            view.edit("items", ops);
            let sticky = view.facts().sticky.clone();
            if is_local {
                assert!(view.session().evaluations() - before < 100, "{condition}");
            }
            view.layout();
            assert_eq!(sticky, open(&source, items).facts().sticky, "{condition}");
        };
        let fields = |cell: Cell| [("id", Input::Int(cell.id)), ("h", Input::Double(cell.height)), ("head", Input::Bool(cell.is_head))];
        let (last, first) = (tall(400, 5.), tall(401, 6.));
        items.push(last);
        check(&items, &[ListOp::Insert { at: 400, record: Input::Record(&fields(last)) }]);
        items.insert(0, first);
        check(&items, &[ListOp::Insert { at: 0, record: Input::Record(&fields(first)) }]);
        items.remove(0);
        check(&items, &[ListOp::Remove { key: Input::Int(401), at: Some(0) }]);
        items.remove(200);
        check(&items, &[ListOp::Remove { key: Input::Int(200), at: Some(200) }]);
        let moved = items.remove(10);
        items.insert(300, moved);
        check(&items, &[ListOp::Move { key: Input::Int(10), to: 300, from: Some(10) }]);
        items[50] = Cell { height: 9., ..head(51) };
        check(&items, &[ListOp::Patch { key: Input::Int(51), fields: &[("h", Input::Double(9.)), ("head", Input::Bool(true))], at: Some(50) }]);
        items.splice(100..100, [tall(402, 7.), tall(403, 7.)]);
        items.remove(20);
        let moved = items.remove(250);
        items.insert(5, moved);
        check(
            &items,
            &[
                ListOp::Insert { at: 100, record: Input::Record(&fields(tall(402, 7.))) },
                ListOp::Insert { at: 101, record: Input::Record(&fields(tall(403, 7.))) },
                ListOp::Remove { key: Input::Int(21), at: Some(20) },
                ListOp::Move { key: Input::Int(moved.id), to: 5, from: Some(250) },
            ],
        );
    }
}

#[test]
fn cells_share_a_row_that_is_as_tall_as_the_tallest() {
    let mut items: Vec<_> = (0..6).map(cell).collect();
    items[1].height = 70.;
    let view = built(GRID, &items);
    let rows = view.geometry();
    assert_eq!(rows.offsets, [0., 0., 0., 0., 82., 82.]);
    assert_eq!((rows.total, rows.row_start(5), rows.heights[5]), (132., 4, 50.));
    assert_eq!(rows.cells.as_ref().unwrap().width, 74.);
    let mut view = built(&GRID.replace("spacing: 8", "spacing: 0"), &(0..6).map(cell).collect::<Vec<_>>());
    for (width, cell) in [(0., 0.), (320., 80.)] {
        view.size[0] = width;
        view.layout();
        assert_eq!(view.geometry().cells.as_ref().unwrap().width, cell);
    }
}

#[test]
fn a_sticky_header_that_was_never_measured_has_the_height_of_the_others() {
    let items: Vec<_> = (0..6).map(|id| Cell { is_head: id % 2 == 0, ..cell(id) }).collect();
    let source = GRID.replace(".section()", ".section().sticky()");
    let mut view = View::new(&source, &[], PAGE);
    view.set("items", cells(items));
    view.build([0, 1]);
    assert!(!is_measured(view.geometry().heights[2]));
    let list = view.element(view.lists()[0]);
    for (top, y) in [(160., 160.), (190., 172.), (270., 258.)] {
        let snapshot = view.page.snapshot().unwrap();
        let (row, by, mixed) = snapshot.layout.header_at(list, snapshot.viewport, top).unwrap();
        assert!(!mixed);
        assert_eq!(view.geometry().offsets[row as usize] + by, y);
    }
}

#[test]
fn a_section_starts_its_columns_again() {
    let items = [head(0), cell(1), cell(2), head(3), cell(4), cell(5), cell(6), cell(7), cell(8)];
    let view = built(GRID, &items);
    let rows = view.geometry();
    assert_eq!(rows.headers, [0, 3]);
    assert_eq!(rows.offsets, [0., 36., 36., 98., 134., 134., 134., 134., 196.]);
    let mut items: Vec<_> = (0..10).map(cell).collect();
    (items[2], items[8]) = (head(2), head(8));
    let mut view = built(GRID, &items);
    let rows = view.geometry();
    assert_eq!(rows.headers, [2, 8]);
    let starts = [0, 1, 2, 3, 7, 8, 9].map(|index| rows.section_start(index));
    assert_eq!(starts, [(0, false), (0, false), (2, true), (3, false), (3, false), (8, true), (9, false)]);
    assert_eq!((rows.offsets[2], rows.offsets[7], rows.heights[7]), (62., 160., 50.));
    patched(&mut view, 6, 40.);
    view.layout();
    let rows = view.geometry();
    assert_eq!(rows.offsets, [0., 0., 62., 98., 98., 98., 98., 160., 222., 258.]);
    assert_eq!(rows.total, 308.);
}

#[test]
fn a_changed_cell_moves_only_the_rows_below_it() {
    let mut items: Vec<_> = (0..20).map(cell).collect();
    let mut view = built(GRID, &items);
    let before = rects(&view);
    assert_eq!(before.len(), 20);
    items[5].height = 80.;
    view.set("items", cells(items.iter().copied()));
    view.build(0..20);
    let after = rects(&view);
    assert_eq!(after[5][3], 80.);
    for index in 0..20 {
        assert_eq!(after[index][1] - before[index][1], if index < 8 { 0. } else { 30. }, "{index}");
    }
    view.layout();
    assert_eq!(rects(&view), after);
    view.set("items", cells([cell(0), cell(1)]));
    view.build(0..2);
    assert_eq!(view.geometry().offsets, [0., 0.]);
}

#[test]
fn a_grid_of_equal_cells_uses_their_height_before_they_are_built() {
    let source = "state items = range(7)
ScrollView {
    LazyGrid(columns: 2, spacing: 4, cellHeight: 60) {
        for i in items key i {
            if i == 2 { Rect().frame(height: 44).section() }
            else { Rect().frame(height: 60) }
        }
    }
}";
    let mut view = View::new(source, &[], Opening { size: [320., 480.], ..CHAT });
    view.build(0..7);
    assert_eq!(view.geometry().offsets, [0., 0., 64., 112., 112., 176., 176.]);
    assert_eq!((view.geometry().heights[2], view.geometry().total), (44., 236.));
    let even = "state items = []
ScrollView { LazyGrid(columns: 4, spacing: 8, rowSpacing: 12, cellHeight: 40) { for item in items key item.id { Rect().frame(height: 40) } } }";
    let mut view = built(even, &(0..12).map(cell).collect::<Vec<_>>());
    view.size[0] = 400.;
    view.layout();
    let rows = view.geometry();
    assert_eq!(rows.cells.as_ref().unwrap().columns, 4);
    assert_eq!(rows.offsets, [0., 0., 0., 0., 52., 52., 52., 52., 104., 104., 104., 104.]);
}

#[test]
fn cells_out_of_view_take_the_new_size_and_the_section_stays_when_they_return() {
    let source = "state items = []
state tile = 60
ScrollView {
    LazyGrid(columns: 2, spacing: 4, cellHeight: tile) {
        for item in items key item.id {
            if item.head { Rect().frame(height: 44).section() }
            else { Rect().frame(height: tile) }
        }
    }
}";
    let mut items: Vec<_> = (0..11).map(cell).collect();
    items[4] = head(4);
    let mut view = built(source, &items);
    assert_eq!(rects(&view)[4][1], 128.);
    view.build(4..11);
    view.change("tile", 30);
    let rows = view.geometry();
    assert_eq!((rows.estimate, rows.heights[0], rows.total), (30., 30., 214.));
    let offsets = [0., 0., 34., 34., 68., 116., 116., 150., 150., 184., 184.];
    assert_eq!(rows.offsets, offsets);
    assert_eq!(rects(&view)[0][1], 68.);
    view.build(0..11);
    assert_eq!(view.geometry().offsets, offsets);
    assert_eq!(rects(&view)[4][1], 68.);
}

fn at(view: &View, id: i64) -> f64 {
    view.tops()[&id.to_string()]
}

#[test]
fn an_edit_above_the_screen_keeps_the_first_cell_in_its_place() {
    let source = GRID.replace("height: item.h)", "height: item.h).id(str(item.id))");
    let mut view = View::new(&source, &[("items", cells((0..200).map(cell)))], Opening { size: [320., 180.], ..CHAT });
    let scroll = view.first(Kind::Scroll);
    view.scroll(scroll, [0., view.geometry().offsets[40] + 7.], false);
    assert_eq!(at(&view, 40), -7.);
    patched(&mut view, 36, 80.);
    view.layout();
    assert_eq!((view.geometry().offsets[40], at(&view, 40)), (650., -7.));
    view.edit("items", &[ListOp::Patch { key: Input::Int(36), fields: &[("head", Input::Bool(true))], at: None }]);
    view.layout();
    assert_eq!(view.geometry().headers, [36]);
    assert_eq!((view.geometry().offsets[40], at(&view, 40)), (594., -7.));
    assert!(view.rows(0).len() < 200);
}

#[test]
fn an_edit_and_a_removal_before_one_layout_keep_the_first_cell_that_is_left() {
    let mut view = built(GRID, &(0..120).map(cell).collect::<Vec<_>>());
    let scroll = view.first(Kind::Scroll);
    view.scroll(scroll, [0., view.geometry().offsets[40] + 7.], false);
    let left = |view: &View, index: usize| view.geometry().offsets[index] - view.offset(scroll)[1];
    let before = left(&view, 44);
    patched(&mut view, 36, 80.);
    let removals: Vec<_> = (40..44).map(|id| ListOp::Remove { key: Input::Int(id), at: None }).collect();
    view.edit("items", &removals);
    view.build(0..116);
    assert_eq!(left(&view, 40), before);
}

#[test]
fn a_change_of_paint_does_not_hold_an_old_place() {
    let source = "state items = []
state columns = 4
ScrollView {
    LazyGrid(columns: columns, spacing: 8, rowSpacing: 12) {
        for item in items key item.id {
            VStack { VStack { Rect().frame(height: item.h).opacity(item.head ? 0.5 : 1) } }
        }
    }
}";
    let mut view = built(source, &(0..120).map(cell).collect::<Vec<_>>());
    let scroll = view.first(Kind::Scroll);
    let left = |view: &View, index: usize| view.geometry().offsets[index] - view.offset(scroll)[1];
    let paint = |view: &mut View, is_head: bool, next: usize| {
        view.edit_paint("items", None, &[ListOp::Patch { key: Input::Int(20), fields: &[("head", Input::Bool(is_head))], at: None }]);
        view.scroll(scroll, [0., view.geometry().offsets[next] + 7.], false);
    };
    view.scroll(scroll, [0., view.geometry().offsets[20] + 7.], false);
    paint(&mut view, true, 40);
    patched(&mut view, 36, 80.);
    view.layout();
    assert_eq!((view.geometry().offsets[40], left(&view, 40)), (650., -7.));
    paint(&mut view, false, 60);
    view.change("columns", 3);
    assert_eq!(left(&view, 60), -7.);
}

#[test]
fn a_grid_keeps_its_place_through_edits_and_widths() {
    let mut items: Vec<_> = (0..180).map(|id| Cell { is_head: id % 31 == 0, ..cell(id) }).collect();
    let opening = |width: f64| Opening { size: [width, 240.], ..CHAT };
    let show = |items: &[Cell], width: f64| {
        let mut view = View::new(ADAPTIVE, &[("items", cells(items.iter().copied()))], opening(width));
        view.build(0..items.len() as u32);
        view
    };
    let mut view = show(&items, 320.);
    let mut seed = 191_u64;
    let mut below = |bound: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % bound
    };
    for step in 0..80 {
        let scroll = view.first(Kind::Scroll);
        let top = view.geometry().offsets[30 + below(90)] + 7.;
        view.scroll(scroll, [0., top], false);
        let rows = view.geometry();
        let is_shown = |at: &usize| rows.offsets[*at] + rows.heights[*at] > top && rows.offsets[*at] < top + 240. && !rows.headers.contains(at);
        let shown: Vec<_> = (0..items.len()).filter(is_shown).map(|at| (items[at], rows.offsets[at] - top)).collect();
        let index = items.iter().position(|item| *item == shown[0].0).unwrap();
        match step % 5 {
            0 => {}
            1 => {
                let new = Cell { is_head: step % 2 == 0, ..cell(200 + step) };
                items.insert(0, new);
                let fields = [("id", Input::Int(new.id)), ("h", Input::Double(new.height)), ("head", Input::Bool(new.is_head))];
                view.edit("items", &[ListOp::Insert { at: 0, record: Input::Record(&fields) }]);
            }
            2 => {
                items.remove(index);
                view.set("items", cells(items.iter().copied()));
            }
            3 => {
                let moved = items.remove(index);
                items.insert(65, moved);
                view.edit("items", &[ListOp::Move { key: Input::Int(moved.id), to: 65, from: None }]);
            }
            _ => {
                items.swap(index, 90);
                view.set("items", cells(items.iter().copied()));
            }
        }
        view.size[0] = 200. + below(350) as f64;
        view.build(0..items.len() as u32);
        let new = show(&items, view.size[0]);
        let (rows, expected) = (view.geometry(), new.geometry());
        assert_eq!((&rows.offsets, &rows.headers), (&expected.offsets, &expected.headers), "{step}");
        let (kept, distance) = shown.iter().find(|(item, _)| items.contains(item)).unwrap();
        let at = items.iter().position(|item| item == kept).unwrap();
        let target = (expected.offsets[at] - distance).clamp(0., view.furthest(scroll));
        assert!((view.offset(scroll)[1] - target).abs() <= 0.5, "{step}: {} {target}", view.offset(scroll)[1]);
    }
}

#[test]
fn a_grid_of_many_cells_holds_its_place_while_its_width_changes() {
    let mut view = View::new(ADAPTIVE, &[("items", cells((0..50_000).map(cell)))], PAGE);
    let scroll = view.first(Kind::Scroll);
    for step in 0..60 {
        let columns = view.geometry().cells.as_ref().unwrap().columns;
        let first = 25_000 / columns * columns;
        view.scroll(scroll, [0., view.geometry().offsets[first] + 9.], false);
        view.build(first as u32..first as u32 + 120);
        view.size[0] = if view.size[0] < 450. { 460. + f64::from(step * 7 % 160) } else { 210. + f64::from(step * 11 % 210) };
        view.layout();
        assert!((view.geometry().offsets[first] - view.offset(scroll)[1] + 9.).abs() <= 0.5, "{step}");
        assert_eq!(view.rows(0).len(), 120);
    }
}

#[test]
fn a_grid_whose_screen_was_removed_stays_inside_its_content() {
    let mut items: Vec<_> = (0..120).map(cell).collect();
    let mut view = built(ADAPTIVE, &items);
    view.size = [320., 140.];
    view.layout();
    let scroll = view.first(Kind::Scroll);
    view.scroll(scroll, [0., view.geometry().offsets[35] + 8.], false);
    items.drain(35..65);
    view.size[0] = 200.;
    view.set("items", cells(items.iter().copied()));
    view.build(0..90);
    assert_eq!(view.offset(scroll)[1], view.geometry().offsets[35] + 8.);
    items.insert(0, cell(999));
    view.set("items", cells(items.iter().copied()));
    view.size[0] = 320.;
    view.scroll(scroll, [0., 25.], false);
    assert_eq!(view.offset(scroll)[1], 25.);
    view.scroll(scroll, [0., view.furthest(scroll)], false);
    view.set("items", cells(items[..30].iter().copied()));
    view.build(0..30);
    assert_eq!(view.offset(scroll)[1], view.furthest(scroll));
    view.set("items", Value::list(vec![]));
    view.build([]);
    assert_eq!(view.offset(scroll)[1], 0.);
}

#[test]
fn a_row_built_after_a_change_shows_the_new_values() {
    let source = "state items = []
state columns = 4
state suffix = \"a\"
state extra = false
state changes = 0
ScrollView {
    LazyGrid(columns: columns, spacing: 2) {
        for it in items key it.id {
            VStack {
                Text(\"\\(it.id)-\\(suffix)\").onChange(of: suffix) { changes += 1 }
                if extra { Rect().frame(height: 6) }
            }.frame(height: 30)
        }
    }
}";
    let mut view = open(source, &(0..20).map(cell).collect::<Vec<_>>());
    view.build([0, 1]);
    view.build([1]);
    view.set("columns", 8);
    view.change("suffix", "b");
    view.build([5]);
    let shown = |view: &View| {
        let session = view.session();
        let texts = (0..session.instances().len()).filter_map(|at| view.property(at, PropKey::Text));
        texts.map(|text| text.text()).collect::<Vec<_>>()
    };
    assert_eq!(shown(&view), ["5-b"]);
    assert_eq!(view.value("changes"), 1.into());
    view.set("extra", true);
    view.build([6]);
    assert_eq!((shown(&view), view.all(Kind::Rect).len()), (vec!["6-b".into()], 1));
}

#[derive(Default)]
struct Asked(AtomicUsize);

impl PureHost for Asked {
    fn reply(&self, name: &str, _: Values<'_>, arguments: &[model::Value]) -> Result<Option<Input<'_>>> {
        self.0.fetch_add(1, Relaxed);
        Ok(match (name, arguments) {
            ("probe.header", [model::Value::Int(index)]) => Some(Input::Bool(index % 4 == 0)),
            _ => Some(Input::Text("title")),
        })
    }
}

fn asking(source: &str) -> (View, &'static Asked) {
    let function = |name: &str| format!(r#"{{"name":"{name}","parameters":["index"],"kind":"pure","access":"public","summary":""}}"#);
    let module = format!(r#"{{"name":"probe","summary":"","functions":[{},{}]}}"#, function("header"), function("title"));
    let document = compiled(source, &declared(&[&module])).unwrap().document;
    let asked: &'static Asked = Box::leak(Box::default());
    let used = if source.contains("probe.header") { "probe.header" } else { "probe.title" };
    let bindings = [binding(used, Function::Pure, Trust::Untrusted, [1, 1])];
    let opening = Opening { size: [320., 0.], ..CHAT };
    (View::open(&document, &[], opening, &bindings, Environment::default().with_pure_host(asked)), asked)
}

#[test]
fn a_header_asks_the_host_once_for_each_item_and_once_for_a_new_one() {
    for modifier in ["sticky", "section"] {
        let source = format!(
            "import probe
state items = range(12)
state spare = 0
ScrollView {{
    LazyGrid(columns: 3) {{
        for item in items key item {{
            if probe.header(item) {{ Rect().{modifier}() }}
            else {{ Rect() }}
        }}
    }}
}}"
        );
        let (mut view, asked) = asking(&source);
        view.build([]);
        let facts = view.facts();
        assert_eq!(facts.sections, [0, 4, 8]);
        assert_eq!(facts.sticky, if modifier == "sticky" { vec![0, 4, 8] } else { vec![] });
        let before = asked.0.load(Relaxed);
        view.edit("items", &[ListOp::Insert { at: 5, record: Input::Int(16) }]);
        assert_eq!(view.facts().sections, [0, 4, 5, 9]);
        assert_eq!(asked.0.load(Relaxed) - before, 1);
    }
}

#[test]
fn a_search_for_headers_leaves_the_other_values_of_a_row_alone() {
    let source = "import probe
state items = range(1000)
ScrollView {
    List {
        for item in items key item {
            let title = probe.title(item)
            let group = item % 100
            let header = group == 0
            Text(title).sticky(header)
        }
    }
}";
    let (mut view, asked) = asking(source);
    view.build([]);
    let before = asked.0.load(Relaxed);
    assert_eq!(view.facts().sticky, (0..1000).step_by(100).collect::<Vec<_>>());
    assert!(before < 100, "{before}");
    view.build([5]);
    assert_eq!(asked.0.load(Relaxed) - before, 1);
}

fn numbered(source: &str, items: impl IntoIterator<Item = i64>, size: [f64; 2]) -> View {
    View::new(source, &[("items", ids(items))], Opening { size, ..CHAT })
}

fn ids(items: impl IntoIterator<Item = i64>) -> Value {
    list(items.into_iter().map(|id| record([("id", id.into())])))
}

fn spot(view: &View, id: i64) -> [f64; 4] {
    view.frame(view.named(&format!("c{id}")))
}

fn columns(view: &View) -> (usize, f64) {
    let cells = view.geometry().cells.as_ref().unwrap();
    (cells.columns, cells.width)
}

const THREE: &str = "state items = []
ScrollView {
    LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
        for item in items key item.id {
            if item.id % 100 == 99 { Text(\"Section\").frame(height: 30).fillWidth().HEAD.id(\"c\\(item.id)\") }
            else { Rect().frame(width: 109, height: 100).id(\"c\\(item.id)\") }
        }
    }
}";

#[test]
fn cells_fill_the_columns_and_a_section_takes_a_row_of_its_own() {
    let source = THREE.replace("HEAD", "section()");
    let view = numbered(&source, 0..7, [347., 400.]);
    let places = [0, 1, 2, 3, 6].map(|id| spot(&view, id));
    assert_eq!(places, [[0., 0.], [119., 0.], [238., 0.], [0., 110.], [0., 220.]].map(|[x, y]| [x, y, 109., 100.]));
    assert_eq!(view.geometry().offsets, [0., 0., 0., 110., 110., 110., 220.]);
    assert_eq!((view.geometry().total, columns(&view)), (320., (3, 109.)));
    let view = numbered(&source, [99, 1, 2, 3, 4, 199, 11], [347., 400.]);
    assert_eq!([99, 199].map(|id| spot(&view, id)), [[0., 0., 347., 30.], [0., 260., 347., 30.]]);
    assert_eq!([1, 4, 11].map(|id| spot(&view, id)), [40., 150., 300.].map(|y| [0., y, 109., 100.]));
    assert_eq!(view.geometry().headers, [0, 5]);
    let adaptive = "state items = []
ScrollView { LazyGrid(minCellWidth: 90, spacing: 10) { for item in items key item.id { Rect().frame(height: 50).id(\"c\\(item.id)\") } } }";
    let view = numbered(adaptive, 0..10, [400., 400.]);
    assert_eq!((columns(&view), spot(&view, 5)), ((4, 92.5), [102.5, 60., 92.5, 50.]));
    let uneven = "state items = []
ScrollView { LazyGrid(columns: 2, spacing: 4, rowSpacing: 12) { for item in items key item.id { Rect().frame(height: item.id == 1 ? 80 : 40).id(\"c\\(item.id)\") } } }";
    let view = numbered(uneven, 0..4, [204., 400.]);
    assert_eq!([0, 1, 2].map(|id| spot(&view, id)), [[0., 0., 100., 40.], [104., 0., 100., 80.], [0., 92., 100., 40.]]);
    assert_eq!(view.geometry().total, 132.);
}

#[test]
fn a_grid_builds_the_whole_rows_near_the_screen_and_pins_the_header_above_them() {
    let mut view = numbered(&THREE.replace("HEAD", "sticky()"), (0..300).map(|id| (id + 99) % 300), [347., 400.]);
    view.scroll_to(1_000.);
    assert_eq!(view.geometry().headers, [0, 100, 200]);
    assert_eq!(view.facts().sticky, [0, 100, 200]);
    let list = view.element(view.lists()[0]);
    let snapshot = view.page.snapshot().unwrap();
    assert_eq!(snapshot.layout.header_at(list, snapshot.viewport, 1_000.).unwrap().0, 0);
    let plain = THREE.replace("== 99", "== 100").replace("HEAD", "section()");
    let mut view = numbered(&plain, 0..6_000, [347., 400.]);
    assert!(view.rows(0).len() < 60);
    for top in [2_250., 100_000.] {
        view.scroll_to(top);
        let (built, first) = (view.rows(0), (top / 110.) as u32 * 3);
        assert!(built.len() < 80 && (first..first + 12).all(|row| built.contains(&row)), "{top} {built:?}");
    }
    assert_eq!(view.geometry().total, 2_000. * 110. - 10.);
    let instances = view.session().instances().len();
    view.change("items", ids(1..6_000));
    assert!(view.session().instances().len().abs_diff(instances) < 10);
    assert_eq!(view.geometry().offsets[3], 110.);
}

#[test]
fn inserting_a_row_above_the_grid_keeps_the_visible_cells_in_place() {
    let plain = THREE.replace("== 99", "== 100").replace("HEAD", "section()");
    let mut view = numbered(&plain, 0..600, [347., 400.]);
    view.scroll_to(2200.);
    let before = view.tops()["c63"];
    view.change("items", ids(-3..600));
    view.layout();
    assert!((view.tops()["c63"] - before).abs() <= 0.5);
}

#[test]
fn a_horizontal_list_builds_the_selected_column_outside_the_initial_viewport() {
    let source = include_str!("../../../../Tests/Fixtures/platform-scroll-column.loom");
    let mut view = numbered(source, 0..0, [300., 30.]);
    view.change("items", ids(0..300));
    for id in ["c250", "c20"] {
        if id == "c20" {
            view.change("selected", id);
        }
        let [x, _, width, _] = view.visible(view.first(Kind::HScroll))[id];
        assert!(x >= -0.5 && x + width <= 300.5, "{id} at {x}");
    }
}

fn sections(grid: &str, header: &str) -> String {
    format!(
        "state items = []
ScrollView {{
    LazyGrid({grid}) {{
        for item in items key item.id {{
            if item.id % 61 == 0 {{ {header}.fillWidth().sticky().id(\"c\\(item.id)\") }}
            else {{ Rect().frame(height: 96).fillWidth().id(\"c\\(item.id)\") }}
        }}
    }}
}}"
    )
}

const ALBUM: &str = "Text(\"Album\").frame(height: 32)";

#[test]
fn a_new_width_moves_the_cells_of_a_section_only_when_the_columns_change() {
    let mut view = numbered(&sections("minCellWidth: 120, spacing: 8, rowSpacing: 8, cellHeight: 96", ALBUM), 0..300, [776., 400.]);
    view.scroll_to(100.);
    let resized = |view: &mut View, width: f64| {
        view.size[0] = width;
        view.layout();
        (view.geometry().offsets.clone(), view.geometry().total, columns(view).0)
    };
    let before = resized(&mut view, 800.);
    assert_eq!((before.0[7], before.2), (144., 6));
    assert_eq!(resized(&mut view, 848.), before);
    assert_eq!((spot(&view, 0)[2], spot(&view, 7)[2]), (848., columns(&view).1));
    let after = resized(&mut view, 918.);
    assert_eq!((after.0[7], after.2), (40., 7));
    assert!(after.1 < before.1);
    let fractional = sections("minCellWidth: 120, spacing: 8, rowSpacing: 8.3, cellHeight: 96.1", ALBUM);
    let mut view = numbered(&fractional, 0..120, [776., 400.]);
    let offsets = view.geometry().offsets.clone();
    view.change("items", ids((0..120).map(|id| if id == 100 { 1_001 } else { id })));
    for width in [848., 776.] {
        assert_eq!(resized(&mut view, width).0, offsets);
    }
}

#[test]
fn sections_that_change_or_wrap_during_a_resize_move_the_cells_below_them() {
    let grid = "minCellWidth: 120, spacing: 8, rowSpacing: 8, cellHeight: 96";
    let mut view = numbered(&sections(grid, ALBUM), 0..100, [776., 400.]);
    let mut items: Vec<_> = (0..100).collect();
    items.swap(4, 61);
    view.set("items", ids(items));
    view.size[0] = 848.;
    view.layout();
    assert_eq!(view.geometry().headers, [0, 4]);
    assert_eq!(view.geometry().offsets[4..6], [144., 184.]);
    assert_eq!((spot(&view, 61)[2], spot(&view, 5)[1]), (848., 184.));
    let long = format!("Text(\"{}\").font(size: 16)", "Trip photos and illustrations ".repeat(4));
    let mut view = numbered(&sections("columns: 6, spacing: 8, rowSpacing: 8, cellHeight: 96", &long), 0..30, [1_130., 400.]);
    let first = view.geometry().offsets[1];
    view.size[0] = 510.;
    view.layout();
    let (second, header) = (view.geometry().offsets[1], spot(&view, 0));
    assert!(second > first);
    assert_eq!((second, spot(&view, 1)[1]), (header[3] + 8., second));
}

#[test]
fn a_grid_of_a_known_height_an_eager_grid_and_a_list_place_their_views() {
    let even = "state items = []
ScrollView { LazyGrid(columns: 4, spacing: 2, cellHeight: 60) { for item in items key item.id { Rect().id(\"c\\(item.id)\") } } }";
    let view = numbered(even, 0..4_001, [406., 400.]);
    assert_eq!((view.geometry().offsets[4_000], view.geometry().total), (62_000., 1_001. * 62. - 2.));
    assert_eq!(spot(&view, 5), [102., 62., 100., 60.]);
    let eager = "LazyGrid(columns: 2, spacing: 6) { for id in [0, 1, 2] { Rect().frame(height: 30).id(\"c\\(id)\") } }";
    let view = View::new(eager, &[], Opening { size: [206., 200.], every_row: true, ..CHAT });
    assert_eq!([1, 2].map(|id| spot(&view, id)), [[106., 0., 100., 30.], [0., 36., 100., 30.]]);
    let plain = "state items = []
ScrollView { List(spacing: 0) { for item in items key item.id { Rect().frame(height: 20).fillWidth().id(\"c\\(item.id)\") } } }";
    let view = numbered(plain, 0..2, [347., 400.]);
    assert!(view.geometry().cells.is_none());
    assert_eq!(spot(&view, 1), [0., 20., 347., 20.]);
    let inside = "state items = []
ScrollView {
    List(spacing: 0) {
        Rect().frame(height: 20).fillWidth()
        LazyGrid(columns: 3, spacing: 10) {
            for item in items key item.id { Rect().frame(height: 50).id(\"c\\(item.id)\") }
        }.frame(width: 320).margin(leading: 16)
    }
}";
    let view = numbered(inside, 0..6, [400., 400.]);
    let grid = view.tree().n(view.tree().n(view.element(view.lists()[0])).parent).frame;
    assert_eq!(grid.x, 16.);
    assert_eq!([1, 4].map(|id| spot(&view, id)), [[110., 0., 100., 50.], [110., 60., 100., 50.]]);
    assert!(compiled("LazyGrid(spacing: 4) { Text(\"a\") }", &declared(&[])).is_err());
    assert!(compiled("ScrollView { LazyGrid(3) { Text(\"a\") } }", &declared(&[])).is_ok());
}

#[test]
fn lazy_grid_sticky_sections_pin_above_the_scrolled_cells() {
    let source = r##"state items = []
ScrollView {
    LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
        for item in items key item.id {
            if item.id % 100 == 0 {
                Text("Section").frame(height: 30).fillWidth().background(.background).sticky().id("c\(item.id)")
            } else {
                Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\(item.id)")
            }
        }
    }
}"##;
    let mut view = View::new(source, &[], Opening { trust: Trust::Untrusted, size: [347., 400.], ..CHAT });
    view.change("items", ids(0..300));
    view.scroll_to(1000.);
    assert_eq!(view.geometry().headers, [0, 100, 200]);
    assert_eq!(view.facts().sticky, [0, 100, 200]);
    let list = view.element(view.lists()[0]);
    let snapshot = view.page.snapshot().unwrap();
    assert_eq!(snapshot.layout.header_at(list, snapshot.viewport, 1000.).unwrap().0, 0);
}

const CELLS: &str = r##"state items = []
ScrollView {
    LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
        for item in items key item.id {
            Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\(item.id)")
        }
    }
}"##;

#[test]
fn lazy_grid_row_height_hints_place_unbuilt_rows() {
    let source = CELLS.replace("height: 100", "height: item.id < 3 ? 50 : 100");
    let mut view = View::new(&source, &[], Opening { trust: Trust::Untrusted, size: [347., 300.], ..CHAT });
    let node = view.session().instances()[view.lists()[0]].node.0;
    view.heights = vec![(node, (0..900).map(|id| if id < 3 { 50. } else { 100. }).collect())];
    view.change("items", ids(0..900));
    assert_eq!(view.geometry().offsets[3], 60.);
    assert_eq!(view.geometry().offsets[897], 60. + 298. * 110.);
    assert_eq!(view.tree().content(view.first(Kind::Scroll)).height, 60. + 299. * 110. - 10.);
}

#[test]
fn lazy_grid_move_destinations_stay_within_the_section() {
    let source = r##"state items = []
ScrollView {
    LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
        for item in items key item.id {
            if item.id % 10 == 0 {
                Text("S").frame(height: 30).fillWidth().section().id("c\(item.id)")
            } else {
                Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\(item.id)")
            }
        }.onMove { emit("move", from, to) }
    }
}"##;
    let mut view = View::new(source, &[], Opening { trust: Trust::Untrusted, size: [347., 400.], ..CHAT });
    view.change("items", ids([0, 1, 2, 3, 10, 11, 12]));
    let snapshot = view.page.snapshot().unwrap();
    let moves = loom_runtime::access::row_ranges(snapshot.session, snapshot.layout, view.lists()[0] as u32).unwrap().unwrap();
    let range = |i| moves.iter().find(|m| (m.start..=m.end).contains(&i)).map(|m| m.range.clone());
    assert_eq!(range(2), Some(1..=3));
    assert_eq!(range(5), Some(5..=6));
    assert_eq!(range(4), None);
}

#[test]
fn lazy_grid_reveal_finds_unbuilt_rows_by_id() {
    let source = include_str!("../../../../Tests/Fixtures/platform-scroll-unrealized.loom");
    let mut view = View::new(source, &[], Opening { trust: Trust::Untrusted, size: [347., 400.], ..CHAT });
    view.change("items", ids(0..2000));
    assert!(view.page.named_instance("c1500").is_none());
    assert!(view.page.reveal_row("c1500", 2., false, false));
    view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
    let y = view.tops()["c1500"];
    assert!(y >= -0.5 && y + 40. <= 400.5);
    assert!(view.offset(view.first(Kind::Scroll))[1] > 10000.);
    assert!(view.page.reveal_row("c1001", 2., false, false));
    view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
    assert!(view.page.named_instance("c1001").is_some());
    assert!(!view.page.reveal_row("missing", 2., false, false));
}

#[test]
fn lazy_grid_resize_keeps_the_leading_cell_of_a_partial_row() {
    let source = CELLS.replace("columns: 3", "minCellWidth: 100");
    let mut view = View::new(&source, &[], Opening { trust: Trust::Untrusted, size: [347., 400.], ..CHAT });
    view.change("items", ids(0..600));
    view.scroll_to(2320.);
    let before = view.tops()["c63"];
    assert!((before + 10.).abs() <= 0.5);
    view.size = [550., 400.];
    view.layout();
    assert!((view.tops()["c63"] - before).abs() <= 0.5);
}

#[test]
fn emoji_picker_cells_keep_their_columns_and_sizes_across_appearance_changes() {
    let source = r#"state items = []
ScrollView {
    LazyGrid(columns: 4, spacing: 4, cellHeight: 44) {
        for it in items key it.id {
            if it.header { Text(it.title).font(size: 12).fillWidth().background(.background).section().sticky().id("h\(it.id)") }
            else if it.animated { Media("emoji:\(it.hue)").frame(width: 34, height: 34).id("c\(it.id)") }
            else { Text(it.title).font(size: 22).fillWidth().fillHeight().id("c\(it.id)") }
        }
    }.padding(h: 8)
}.grow()"#;
    let items = list((0..120).map(|id: i64| {
        let header = id % 20 == 0;
        let title = if header { format!("S{}", id / 20) } else { format!("c{id}") };
        record([("id", id.into()), ("header", header.into()), ("title", title.as_str().into()), ("animated", false.into()), ("hue", id.into())])
    }));
    let mut view = View::new(source, &[], Opening { trust: Trust::Untrusted, size: [360., 480.], ..CHAT });
    view.change("items", items);
    let frames = |view: &View| (0..120).filter_map(|id| {
        let at = view.page.named_instance(&format!("c{id}"))?;
        Some(view.frame(view.element(at as usize)))
    }).collect::<Vec<_>>();
    let scroll = view.first(Kind::Scroll);
    let owner = view.identity(scroll);
    view.page.scroll_by_key(owner, 64., false).unwrap();
    view.layout();
    assert_eq!(view.offset(scroll)[1], 64.);
    let day = frames(&view);
    assert!(!day.is_empty());
    view.surface.dark = true;
    view.layout();
    view.page.scroll_by_key(owner, 4., false).unwrap();
    view.layout();
    assert_eq!(view.offset(scroll)[1], 68.);
    let night = frames(&view);
    assert_eq!(day.len(), night.len());
    for (a, b) in day.iter().zip(night) {
        for i in [0, 2, 3] {
            assert!((a[i] - b[i]).abs() <= 0.5, "{a:?} vs {b:?}");
        }
    }
}
