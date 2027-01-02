use crate::{
    language::{list, record},
    view::*,
};
use loom_compiler::Value;
use loom_runtime::{
    layout::{rows::known, tree::{Kind, NIL}},
    model,
    session::{Input, ListOp},
};
use std::ops::RangeInclusive;

const MESSAGES: &str = "state messages = []
ScrollView { List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } } }.id(\"chat\")";

fn message(id: i64) -> Value {
    record([("id", id.into()), ("text", "word ".repeat(1 + (id * 7 % 23) as usize).as_str().into())])
}

fn messages(ids: impl IntoIterator<Item = i64>) -> Value {
    list(ids.into_iter().map(message))
}

fn boxes(sizes: impl IntoIterator<Item = i64>) -> Value {
    list(sizes.into_iter().enumerate().map(|(id, height)| record([("id", (id as i64).into()), ("height", height.into())])))
}

fn every_row(opening: Opening) -> Opening {
    Opening { every_row: true, ..opening }
}

#[test]
fn a_list_holds_its_rows_in_place() {
    let source = "state rows = range(60)
ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20).fillWidth() } } }.fillWidth().fillHeight()";
    let mut view = View::new(source, &[], Opening { size: [100., 100.], ..CHAT });
    for _ in 0..2 {
        view.change("rows", list(0..60));
        view.scroll_to(210.);
        for (rows, offset) in [
            ((0..60).collect::<Vec<i64>>(), 210.),
            ((1..60).collect(), 190.),
            ([70, 71].into_iter().chain(1..60).collect(), 230.),
            ([70, 71].into_iter().chain(1..50).collect(), 230.),
        ] {
            view.change("rows", list(rows));
            assert_eq!(view.offset(view.first(Kind::Scroll)), [0., offset]);
        }
        view.scroll_to(90.);
        assert_eq!(view.offset(view.first(Kind::Scroll)), [0., 90.]);
    }
}

#[test]
fn rows_built_for_the_screen_stand_where_a_full_layout_has_them() {
    let state = [("messages", messages(0..2_000))];
    let mut lazy = View::new(MESSAGES, &state, CHAT);
    let mut full = View::new(MESSAGES, &state, every_row(CHAT));
    for step in (0..120).step_by(3) {
        for view in [&mut lazy, &mut full] {
            view.scroll_to(f64::from(step) * 90.);
        }
        let expected = full.visible(full.first(Kind::Scroll));
        assert!(!expected.is_empty());
        assert_eq!(lazy.visible(lazy.first(Kind::Scroll)), expected, "{step}");
        let rows = lazy.rows(0);
        assert!(rows.len() < 120 && rows.is_sorted(), "{step}");
    }
}

#[test]
fn cells_built_for_the_screen_stand_where_a_full_layout_has_them() {
    let source = "state photos = []
ScrollView { LazyGrid(columns: 4, spacing: 3) { for p in photos key p.id { Rect().id(str(p.id)).frame(width: \"100%\").aspect(1) } } }";
    let opening = Opening { size: [409., 500.], ..CHAT };
    let state = [("photos", list((0..4_000).map(|id| record([("id", id.into())]))))];
    let mut lazy = View::new(source, &state, opening);
    let mut full = View::new(source, &state, every_row(opening));
    for offset in [0., 700., 20_000., 19_500., 90_000.] {
        for view in [&mut lazy, &mut full] {
            view.scroll_to(offset);
        }
        let [a, b] = [&lazy, &full].map(|view| view.first(Kind::Scroll));
        assert_eq!(lazy.tree().content(a), full.tree().content(b));
        let expected = full.visible(b);
        assert!(!expected.is_empty());
        assert_eq!(lazy.visible(a), expected, "{offset}");
        assert!(lazy.rows(0).len() < 120);
    }
}

fn groups(count: i64, title: bool, rows: impl Fn(i64) -> i64) -> Value {
    list((0..count).map(|id| record([("id", id.into()), ("title", title.into()), ("rows", list(0..rows(id)))])))
}

fn grouped(container: &str) -> String {
    format!(
        "state groups = []
ScrollView {{ {container} {{ for group in groups key group.id {{
    if group.title {{ Rect().id(\"title-\\(group.id)\").frame(height: 30).fillWidth() }}
    for row in group.rows key row {{ Rect().id(\"\\(group.id)-\\(row)\").frame(height: 70).fillWidth() }}
}} }} }}"
    )
}

#[test]
fn groups_built_for_the_screen_stand_where_a_full_layout_has_them() {
    let source = grouped("List(spacing: 0)");
    for title in [false, true] {
        let state = [("groups", groups(2_000, title, |_| 3))];
        let [mut lazy, mut full] = [CHAT, every_row(CHAT)].map(|opening| View::new(&source, &state, opening));
        assert!(lazy.rows(0).len() <= 8, "{title}: {:?}", lazy.rows(0));
        for offset in [0., 100_000., 100_130., 99_000., 180_000., 35.] {
            let [(place, seen), expected] = [&mut lazy, &mut full].map(|view| {
                view.scroll_to(offset);
                let scroll = view.first(Kind::Scroll);
                (view.offset(scroll), view.visible(scroll))
            });
            assert!(!seen.is_empty());
            assert_eq!((place, seen), expected, "{title} {offset}");
            assert!(lazy.rows(0).len() < 40, "{title} {offset}: {:?}", lazy.rows(0));
        }
    }
}

#[test]
fn a_jump_into_groups_ends_at_the_group_that_stood_there() {
    for (container, sizes) in [("List(spacing: 0)", 5), ("LazyGrid(columns: 2, spacing: 0)", 1)] {
        let state = [("groups", groups(20_000, false, |id| 1 + id % sizes))];
        let mut view = View::new(&grouped(container), &state, CHAT);
        let tops = view.geometry().offsets.clone();
        let group = tops.partition_point(|&top| top <= 100_000.) - 1;
        view.scroll_to(100_000.);
        let scroll = view.first(Kind::Scroll);
        assert_eq!(view.visible(scroll)[&format!("{group}-0")][1], tops[group] - 100_000., "{container}");
        let place = view.offset(scroll);
        view.layout();
        assert_eq!(view.offset(scroll), place, "{container}");
        assert!(view.rows(0).len() < 40, "{container}: {:?}", view.rows(0));
    }
}

#[test]
fn a_hidden_list_builds_no_rows_while_its_scroll_moves() {
    let source = "state shut = false
state messages = []
ScrollView { VStack(spacing: 0) {
    List(spacing: 0) { for m in messages key m.id { Text(m.text) } }.hidden(shut)
    Rect().frame(width: 10, height: 9000)
} }";
    let mut view = View::new(source, &[("messages", messages(0..1_000))], CHAT);
    view.change("shut", true);
    let revision = view.session().revision();
    let rows = view.rows(0);
    view.scroll_to(6_000.);
    assert_eq!((view.session().revision(), view.rows(0)), (revision, rows));
}

#[test]
fn a_scrolled_strip_keeps_its_place_out_of_view() {
    let source = "ScrollView { List(spacing: 0) { for r in range(400) key r {
    ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in range(100) key i { Text(\"item\") } } }.frame(height: 20)
} } }";
    let mut view = View::new(source, &[], CHAT);
    let strip = view.first(Kind::HScroll);
    view.scroll(strip, [700., 0.], false);
    let identity = view.identity(strip);
    for offset in [5_000., 5_000., 0.] {
        view.scroll_to(offset);
        let others = view.all(Kind::HScroll).into_iter().filter(|&other| view.identity(other) != identity);
        assert!(others.map(|other| view.offset(other)).all(|offset| offset == [0., 0.]));
    }
    let strip = view.first(Kind::HScroll);
    assert_eq!((view.identity(strip), view.offset(strip)), (identity, [700., 0.]));
    assert!(view.rows(0).len() < 90);
}

#[test]
fn strips_from_right_to_left_are_released_and_keep_the_start_they_were_scrolled_to() {
    let opening = Opening { right_to_left: true, ..CHAT };
    let source = "ScrollView { List(spacing: 0) { for r in range(600) key r {
    ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in range(60) key i { Text(\"item\") } } }.frame(height: 20)
} } }";
    let mut view = View::new(source, &[], opening);
    for step in 1..40 {
        view.scroll_to(f64::from(step) * 200.);
    }
    assert!(view.rows(0).len() < 120);
    let source = "ScrollView { List(spacing: 0) { for r in range(600) key r {
    ScrollView(.horizontal, reveal: \"item 40\") { List(.horizontal, spacing: 0) { for i in range(60) key i { Text(\"item\").id(\"item \\(i)\") } } }.frame(height: 20)
} } }";
    let mut view = View::new(source, &[], opening);
    let strip = view.first(Kind::HScroll);
    let start = view.tree().content(strip).width - view.frame(strip)[2];
    view.scroll(strip, [start, 0.], false);
    for y in [6_000., 0.] {
        view.scroll_to(y);
    }
    assert!((view.offset(view.first(Kind::HScroll))[0] - start).abs() < 0.01);
}

const STRIP: Opening = Opening { size: [200., 40.], ..CHAT };

fn strip(row: &str, is_centred: bool, tab: i64, tabs: &Value) -> View {
    let justify = if is_centred { ", justify: .center" } else { "" };
    let source = format!(
        "state tabs = []
state tab = 0
ScrollView(.horizontal, reveal: \"tab \\(tab)\"{justify}) {{
    {row} {{ for t in tabs key t.id {{ Text(\"tab\").frame(width: t.height, height: 20).id(\"tab \\(t.id)\") }} }}.padding(8)
}}.frame(height: 40).fillWidth()"
    );
    View::new(&source, &[("tabs", tabs.clone()), ("tab", tab.into())], STRIP)
}

const CELLS: &str = "List(.horizontal, spacing: 0)";

fn uneven() -> Value {
    boxes((0..40).map(|at| [60, 180, 40, 100, 40, 120, 60, 40][at % 8]))
}

#[test]
fn a_strip_shows_its_tab_after_its_cells_are_measured() {
    for is_centred in [false, true] {
        for (widths, offset) in [([96, 110, 44], 66.), ([76, 130, 52], 74.), ([130, 84, 60], 90.)] {
            let mut view = strip(CELLS, is_centred, 2, &boxes(widths));
            let scroll = view.first(Kind::HScroll);
            assert_eq!(view.offset(scroll)[0], offset, "{widths:?}");
            view.layout();
            assert_eq!(view.offset(scroll)[0], offset, "{widths:?}");
        }
    }
    let mut view = strip(CELLS, true, 40, &boxes([100; 60]));
    for _ in 0..2 {
        let scroll = view.first(Kind::HScroll);
        assert!(view.visible(scroll).contains_key("tab 40"));
        assert_eq!(view.tree().content(scroll).width, 6_016.);
        for row in view.rows(0) {
            assert_eq!(view.frame(view.named(&format!("tab {row}")))[0], f64::from(8 + row * 100));
        }
        view.layout();
    }
}

#[test]
fn a_strip_scrolled_away_from_its_tab_is_not_pulled_back_by_new_cells() {
    for is_centred in [false, true] {
        for tab in [12, 21, 39] {
            let mut view = strip(CELLS, is_centred, tab, &uneven());
            let scroll = view.first(Kind::HScroll);
            assert!(view.offset(scroll)[0] > 0., "{tab}");
            while view.offset(scroll)[0] > 0. {
                let (before, at) = (view.visible(scroll), view.offset(scroll)[0]);
                let step = at.min(50.);
                view.scroll(scroll, [at - step, 0.], false);
                let after = view.visible(scroll);
                for (id, frame) in &before {
                    assert!(after.get(id).is_none_or(|now| now[0] == frame[0] + step), "{tab} {id}");
                }
                view.layout();
                assert_eq!(view.visible(scroll), after, "{tab}");
            }
            assert_eq!(view.visible(scroll)["tab 0"][0], 8.);
        }
        let mut view = strip(CELLS, is_centred, 6, &uneven());
        let scroll = view.first(Kind::HScroll);
        assert!(view.offset(scroll)[0] > 0.);
        view.scroll(scroll, [0., 0.], false);
        assert_eq!(view.visible(scroll)["tab 0"][0], 8.);
    }
}

#[test]
fn a_strip_reveals_its_tab_again_when_the_tab_returns() {
    let tabs = boxes([36; 40]);
    for row in ["HStack(spacing: 0)", CELLS] {
        let mut view = strip(row, true, 20, &tabs);
        let scroll = view.first(Kind::HScroll);
        assert_eq!(view.offset(scroll)[0], 646., "{row}");
        view.change("tabs", Value::list(vec![]));
        assert_eq!(view.offset(scroll)[0], 0., "{row}");
        view.change("tabs", tabs.clone());
        assert_eq!(view.offset(scroll)[0], 646., "{row} loaded again");
        view.change("tab", -1);
        view.scroll(scroll, [0., 0.], false);
        view.change("tab", 20);
        assert_eq!(view.offset(scroll)[0], 646., "{row} chosen again");
    }
}

#[test]
fn a_scroll_up_from_the_bottom_is_kept_over_rows_shorter_than_expected() {
    let source = "ScrollView(anchor: .bottom) { List(spacing: 0) { for i in range(600) key i { Rect().frame(width: 10, height: i > 597 || i == 0 ? 300 : i % 3 == 0 ? 12 : 90) } } }";
    let mut lazy = View::new(source, &[], CHAT);
    let mut full = View::new(source, &[], every_row(CHAT));
    for _ in 0..12 {
        let left = [&mut lazy, &mut full].map(|view| {
            let scroll = view.first(Kind::Scroll);
            view.scroll(scroll, [0., view.offset(scroll)[1] - 37.5], false);
            assert!(!view.tree().sticks_to_bottom(scroll));
            view.furthest(scroll) - view.offset(scroll)[1]
        });
        assert!((left[0] - left[1]).abs() <= 0.5, "{left:?}");
    }
}

#[test]
fn new_rows_far_below_keep_the_distance_to_the_bottom() {
    let items = |count: i64, title: &str| {
        list((0..count).map(|id| {
            let height = if (200..285).contains(&id) { 90 } else { 30 };
            record([("id", id.into()), ("title", title.into()), ("height", height.into())])
        }))
    };
    for container in ["ScrollView(anchor: .bottom)", "ScrollView"] {
        for appended in [0, 1] {
            let source = format!(
                "state items = []\n{container} {{ List(spacing: 0) {{ for item in items key item.id {{ VStack {{ Text(item.title).frame(width: 10, height: item.height) }} }} }} }}"
            );
            let mut view = View::new(&source, &[("items", items(300, "a"))], CHAT);
            let scroll = view.first(Kind::Scroll);
            for distance in [0., 0., 0., 250., 500., 750., 1_000., 750., 500., 250., 37.5, 37.5] {
                view.scroll(scroll, [0., view.furthest(scroll) - distance], false);
            }
            assert!(!view.rows(0).contains(&274));
            let extent = view.furthest(scroll);
            if appended == 0 {
                let changes: Vec<_> = (260..300).rev().map(|id| ListOp::Patch { key: Input::Int(id), fields: &[("title", Input::Text("b"))], at: Some(id as usize) }).collect();
                view.edit("items", &changes);
                view.layout();
            } else {
                view.change("items", items(300 + appended, "b"));
            }
            assert!(view.furthest(scroll) < extent - 100.);
            assert!(!view.tree().sticks_to_bottom(scroll));
            let left = view.furthest(scroll) - view.offset(scroll)[1];
            assert!((left - 37.5 - appended as f64 * 30.).abs() <= 0.5, "{container} {appended}: {left}");
        }
    }
}

#[test]
fn rows_stay_in_place_when_an_earlier_list_of_the_scroll_grows() {
    let source = "state pinned = []
state messages = []
ScrollView { VStack(spacing: 0) {
    List(spacing: 0) { for m in pinned key m.id { Rect().frame(width: 10, height: 20) } }
    List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } }
} }";
    let mut view = View::new(source, &[("pinned", messages(0..3)), ("messages", messages(0..500))], CHAT);
    view.scroll_to(5_000.);
    let before = view.tops();
    assert!(before.len() > 2);
    view.change("pinned", messages(0..8));
    assert_eq!(view.tops(), before);
}

#[test]
fn cells_stay_in_place_when_the_content_above_changes_its_height() {
    let source = "state header = 100
state banner = false
state pinned = []
state stickers = []
state far = 50
state photos = []
CONTAINER { VStack(spacing: 0) {
    Rect().frame(width: 10, height: header)
    if banner { Rect().frame(width: 10, height: 60) }
    List(spacing: 0) { for m in pinned key m.id { Rect().frame(width: 10, height: 40) } }
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in stickers key m.id { Rect().frame(width: 10, height: 40) } }
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: m.id == 2 ? far : 50).id(str(m.id)) } }
} }";
    for container in ["ScrollView", "ScrollView(anchor: .bottom)"] {
        for (name, value, offset) in [
            ("header", 180.into(), 1_010.),
            ("header", 20.into(), 1_010.),
            ("banner", true.into(), 1_010.),
            ("pinned", messages(0..6), 1_010.),
            ("stickers", messages(0..9), 1_010.),
            ("far", 110.into(), 360.),
        ] {
            let state = [("pinned", messages(0..3)), ("stickers", messages(0..3)), ("photos", messages(0..900))];
            let mut view = View::new(&source.replace("CONTAINER", container), &state, CHAT);
            view.scroll_to(offset);
            let before = view.tops();
            assert!(before.len() > 20);
            view.change(name, value);
            view.layout();
            assert_ne!(view.offset(view.first(Kind::Scroll))[1], offset, "{container} {name}");
            assert_eq!(view.tops(), before, "{container} {name}");
        }
    }
}

#[test]
fn rows_that_arrive_while_a_list_is_pulled_past_its_edge_do_not_move_the_others() {
    for (name, anchor, is_above, rows) in [
        ("older messages above a chat", "(anchor: .bottom)", true, 0..400),
        ("the next page below a list", "", false, 100..400),
        ("a new row above a list at its end", "", false, 99..200),
    ] {
        let source = MESSAGES.replace("ScrollView {", &format!("ScrollView{anchor} {{"));
        let mut view = View::new(&source, &[("messages", messages(100..200))], CHAT);
        let scroll = view.first(Kind::Scroll);
        for _ in 0..4 {
            view.scroll(scroll, [0., if is_above { 0. } else { view.furthest(scroll) }], false);
        }
        view.scroll(scroll, [0., if is_above { -30. } else { view.furthest(scroll) + 30. }], true);
        let before = view.tops();
        assert!(!before.is_empty(), "{name}");
        view.change("messages", messages(rows));
        let after = view.tops();
        for (id, top) in before {
            assert_eq!(after.get(&id), Some(&top), "{name} {id}");
        }
    }
}

#[test]
fn a_list_keeps_its_items_along_either_axis_when_others_come_or_go() {
    for (scroll, rows, kind) in [("ScrollView", "List(", Kind::Scroll), ("ScrollView(.horizontal)", "List(.horizontal, ", Kind::HScroll)] {
        let axis = usize::from(kind == Kind::Scroll);
        for right_to_left in [false, true] {
            for (name, start, pull, items, moves) in [
                ("ten arrive before", 410., 0., 90..=199, 0.),
                ("one leaves before", 410., 0., 101..=199, 0.),
                ("two arrive at the start of a list that stands there", 0., 0., 98..=199, 82.),
                ("ten arrive after a list pulled past its end", f64::INFINITY, 30., 100..=209, 0.),
                ("ten arrive before it", f64::INFINITY, 30., 90..=199, 0.),
                ("one leaves before it", f64::INFINITY, 30., 101..=199, 0.),
            ] {
                let source = format!(
                    "state first = 100\nstate last = 199\n{scroll} {{ {rows}spacing: 0) {{ for i in range(first, last + 1) key i {{ Rect().frame(width: 40 + i % 3, height: 40 + i % 3).id(str(i)) }} }} }}"
                );
                let mut view = View::new(&source, &[], Opening { size: [200., 200.], right_to_left, ..CHAT });
                let scroll = view.first(kind);
                let is_turned = right_to_left && axis == 0;
                let way = if is_turned { -1. } else { 1. };
                let end = |view: &View| {
                    let content = view.tree().content(scroll);
                    (if axis == 0 { content.width } else { content.height }) - 200.
                };
                let at = |along: f64| if axis == 0 { [along, 0.] } else { [0., along] };
                for _ in 0..6 {
                    let furthest = end(&view);
                    let along = if is_turned { furthest - start } else { start };
                    view.scroll(scroll, at(along.clamp(0., furthest)), false);
                }
                view.scroll(scroll, at(view.offset(scroll)[axis] + pull * way), pull != 0.);
                let shown = |view: &View| -> Vec<(i64, f64)> {
                    let places = view.visible(scroll).into_iter().map(|(id, frame)| (id.parse().unwrap(), frame[axis]));
                    places.filter(|(_, along)| *along >= -39.).collect()
                };
                let kept = |(id, along): &(i64, f64)| (items.contains(id) && (-39.0..200.).contains(&(along + moves * way))).then_some((*id, along + moves * way));
                let before: Vec<_> = shown(&view).iter().filter_map(kept).collect();
                view.set("first", *items.start());
                view.change("last", *items.end());
                assert!(before.len() > 2, "{name}");
                let after = shown(&view);
                for place in &before {
                    assert!(after.contains(place), "{kind:?} {right_to_left} {name}: {place:?} {after:?}");
                }
            }
        }
    }
}

#[test]
fn a_grid_keeps_its_place_when_the_first_cells_in_sight_leave() {
    let source = "state photos = []
ScrollView { VStack(spacing: 0) {
    Rect().frame(width: 10, height: 100)
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: 50).id(str(m.id)) } }
} }";
    for (start, cells, end) in [(1_010., 54..=54, 1_010.), (1_010., 54..=55, 1_010.), (1_010., 54..=56, 960.), (60., 0..=0, 60.)] {
        let mut view = View::new(source, &[("photos", messages(0..900))], CHAT);
        view.scroll_to(start);
        let before = view.tops();
        let next = (cells.end() + 1).to_string();
        assert!(before.contains_key(&cells.start().to_string()));
        view.change("photos", messages((0..900).filter(|id| !cells.contains(id))));
        assert_eq!(view.offset(view.first(Kind::Scroll))[1], end, "{cells:?}");
        assert_eq!(view.tops()[&next], before[&next], "{cells:?}");
    }
}

#[test]
fn the_header_of_a_section_does_not_hold_the_place_of_its_cells() {
    let source = "state header = 100
state title = 30
state photos = []
ScrollView { VStack(spacing: 0) {
    Rect().frame(width: 10, height: header)
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) {
        for m in photos key m.id { Text(m.text).frame(width: 10, height: m.id % 61 == 0 ? title : 50).id(str(m.id)).section(m.id % 61 == 0) }
    }
} }";
    let mut view = View::new(source, &[("photos", messages(0..900))], CHAT);
    view.scroll_to(1_140.);
    let mut before = view.tops();
    assert!(before.len() > 20);
    assert_eq!(before.remove("61"), Some(-10.));
    view.change("title", 70);
    let mut after = view.tops();
    after.remove("61");
    assert_eq!(after, before);
}

#[test]
fn a_grid_holds_the_first_column_on_both_sides_of_a_section() {
    let source = "state above = 100
state title = 30
state photos = []
ScrollView { VStack(spacing: 0) {
    Rect().frame(height: above)
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0, cellHeight: 50) {
        for m in photos key m.id {
            Text(m.text).frame(width: 10, height: m.id == 60 ? title : m.id % 60 == 0 ? 30 : 50)
                .id(str(m.id)).section(m.id % 60 == 0)
        }
    }
} }";
    let mut view = View::new(source, &[("photos", messages(0..240))], CHAT);
    view.scroll_to(1_085.);
    let scroll = view.first(Kind::Scroll);
    let before = view.visible(scroll);
    assert_eq!([before["58"][1], before["59"][1]], [-5.; 2]);
    view.change("above", 120);
    assert_eq!(view.offset(scroll)[1], 1_105.);
    assert_eq!(view.visible(scroll), before);
    view.scroll_to(1_160.);
    let mut before = view.visible(scroll);
    assert!(!before.contains_key("58"));
    assert_eq!([before["60"][1], before["61"][1]], [-10., 20.]);
    view.set("above", 150);
    view.change("title", 70);
    assert_eq!(view.offset(scroll)[1], 1_230.);
    let mut after = view.visible(scroll);
    assert_eq!(after.remove("60").unwrap()[1], -50.);
    before.remove("60");
    assert_eq!(after, before);
}

#[test]
fn the_heights_of_rows_follow_the_entries_of_a_record() {
    let source = "state messages = [\"b\": [\"height\": 30]]
ScrollView { List { for entry in messages { Text(entry.key) }.rowHeight(entry.value.height) } }";
    let mut view = View::new(source, &[], CHAT);
    assert_eq!(view.facts().heights, [30.]);
    let entry = |height: i64| record([("height", height.into())]);
    view.change("messages", record([("a", entry(50)), ("b", entry(30))]));
    assert_eq!(view.facts().heights, [50., 30.]);
}

fn tall(key: i64) -> f64 {
    (30 + (key * 37) % 90) as f64
}

fn told(is_told: bool, keys: RangeInclusive<i64>) -> View {
    let source = "state rows = []
ScrollView(anchor: .bottom) { List(spacing: 0) { for row in rows key row.k { Rect().frame(height: row.h).fillWidth() } } }";
    let mut view = View::new(source, &[], Opening { size: [300., 400.], ..CHAT });
    tell(&mut view, is_told, keys);
    view
}

fn tell(view: &mut View, is_told: bool, keys: RangeInclusive<i64>) {
    let node = view.session().instances()[view.lists()[0]].node.0;
    view.heights = if is_told { vec![(node, keys.clone().map(tall).collect())] } else { vec![] };
    view.change("rows", list(keys.map(|key| record([("k", key.into()), ("h", tall(key).into())]))));
}

fn stands_exactly(view: &View, keys: RangeInclusive<i64>) -> f64 {
    let total = keys.clone().map(tall).sum();
    let offsets: Vec<_> = keys.clone().map(|key| (*keys.start()..key).map(tall).sum::<f64>()).collect();
    assert_eq!(view.geometry().offsets, offsets);
    assert_eq!(view.tree().content(view.first(Kind::Scroll)).height, total);
    total
}

#[test]
fn heights_told_by_the_host_place_every_row_before_it_is_built() {
    let mut view = told(true, 1..=400);
    let scroll = view.first(Kind::Scroll);
    let total = stands_exactly(&view, 1..=400);
    assert!(view.rows(0).len() < 100);
    let mut offset = total - 400.;
    assert_eq!(view.offset(scroll)[1], offset);
    while offset > 0. {
        offset = (offset - 45.).max(0.);
        view.scroll(scroll, [0., offset], false);
        assert_eq!(view.offset(scroll)[1], offset);
        assert_eq!(view.tree().content(scroll).height, total);
    }
    let unknown = told(false, 1..=400);
    assert_ne!(unknown.tree().content(unknown.first(Kind::Scroll)).height, total);
}

#[test]
fn heights_told_with_an_edit_place_the_rows_it_adds() {
    let mut view = told(true, 101..=400);
    tell(&mut view, true, 1..=400);
    stands_exactly(&view, 1..=400);
    tell(&mut view, true, 1..=401);
    let total = stands_exactly(&view, 1..=401);
    assert_eq!(view.offset(view.first(Kind::Scroll))[1], total - 400.);
}

const COLUMNS: &str = "state items = []
ScrollView(.horizontal) { List(.horizontal, spacing: 4) { for item in items key item.id { Rect().frame(width: item.w).fillHeight().id(str(item.id)) } } }.frame(width: 400, height: 80)";

fn columns(count: i64, width: fn(i64) -> i64, right_to_left: bool) -> (View, u32) {
    let items = list((0..count).map(|id| record([("id", id.into()), ("w", width(id).into())])));
    let view = View::new(COLUMNS, &[("items", items)], Opening { size: [400., 80.], right_to_left, ..CHAT });
    let strip = view.first(Kind::HScroll);
    (view, strip)
}

fn move_by(view: &mut View, strip: u32, distance: f64) {
    let furthest = view.tree().content(strip).width - 400.;
    view.scroll(strip, [(view.offset(strip)[0] + distance).clamp(0., furthest), 0.], false);
}

fn uneven_columns(id: i64) -> i64 {
    if id % 3 == 0 { 120 } else { 40 }
}

#[test]
fn a_long_strip_builds_the_columns_in_view_and_releases_the_others() {
    let (mut view, strip) = columns(10_000, |_| 60, false);
    assert_eq!(view.geometry().offsets.len(), 10_000);
    assert!(view.rows(0).len() < 40);
    assert_eq!(view.geometry().offsets[1], 64.);
    assert_eq!(view.tree().content(strip).width, 639_996.);
    assert_eq!(view.frame(view.named("2")), [128., 0., 60., 80.]);
    move_by(&mut view, strip, 320_000.);
    for _ in 0..20 {
        move_by(&mut view, strip, 1.);
    }
    let rows = view.rows(0);
    assert!(rows.contains(&5_002) && !rows.contains(&3) && rows.len() < 60);
    assert_eq!(view.offset(strip)[0], 320_020.);
    assert_eq!(view.visible(strip)["5002"], [108., 0., 60., 80.]);
}

#[test]
fn a_strip_of_uneven_columns_shows_each_with_its_own_width() {
    let (mut view, strip) = columns(2_000, uneven_columns, false);
    move_by(&mut view, strip, 20_000.);
    for _ in 0..5 {
        move_by(&mut view, strip, 1.);
    }
    let shown = view.visible(strip);
    assert!(shown.len() > 3 && shown.values().any(|frame| frame[0] <= 0.));
    for (id, frame) in shown {
        assert_eq!(frame[2], uneven_columns(id.parse().unwrap()) as f64, "{id}");
    }
}

#[test]
fn columns_from_right_to_left_stay_in_place_while_others_are_measured() {
    let (mut view, strip) = columns(2_000, uneven_columns, true);
    let mut check = |view: &mut View, distance: f64| {
        let before = view.visible(strip);
        let (id, frame) = before.iter().find(|(_, frame)| (100. ..250.).contains(&frame[0])).unwrap();
        move_by(view, strip, distance);
        assert!((view.visible(strip)[id][0] - (frame[0] - distance)).abs() <= 0.5, "{id}");
        let (width, offsets) = (view.tree().content(strip).width, &view.geometry().offsets);
        for row in view.rows(0) {
            let [x, _, own, _] = view.frame(view.named(&row.to_string()));
            assert!((x + own - (width - offsets[row as usize])).abs() <= 0.5, "{row}");
        }
    };
    for _ in 0..10 {
        check(&mut view, -50.);
    }
    move_by(&mut view, strip, -20_000.);
    move_by(&mut view, strip, -1.);
    for _ in 0..20 {
        check(&mut view, 50.);
    }
}

fn even(height: i64, count: i64) -> View {
    let source = format!("state rows = range({count})\nScrollView {{ List(spacing: 0) {{ for row in rows key row {{ Rect().frame(height: {height}).fillWidth() }} }} }}");
    View::new(&source, &[], Opening { size: [300., 800.], ..CHAT })
}

#[test]
fn a_new_list_builds_the_rows_its_first_ones_ask_for() {
    let view = even(200, 200);
    let rows = view.rows(0);
    assert!(rows[0] == 0 && (4..=7).contains(&rows.len()), "{rows:?}");
    assert_eq!((view.geometry().estimate, view.geometry().offsets[5]), (200., 1_000.));
    let rows = even(30, 400).rows(0);
    assert!(rows.len() * 30 >= 800);
    assert_eq!(rows, (0..rows.len() as u32).collect::<Vec<_>>());
}

struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

type Sized = (i64, i64);

fn sized(rows: &[Sized]) -> Value {
    list(rows.iter().map(|&(id, height)| record([("id", id.into()), ("h", height.into())])))
}

fn listed(rows: &[Sized], spacing: i64, key: &str) -> View {
    let source = format!("state items = []\nScrollView {{ List(spacing: {spacing}) {{ for item, i in items key {key} {{ Rect().frame(height: item.h).fillWidth().id(\"\\(item.id) at \\(i)\") }} }} }}");
    View::new(&source, &[("items", sized(rows))], Opening { size: [400., 600.], ..CHAT })
}

#[track_caller]
fn stands_in_order(view: &View, rows: &[Sized], spacing: i64, key: impl Fn(usize) -> i64, context: &str) {
    let (state, tree) = (view.geometry(), view.tree());
    assert_eq!([state.elements.len(), state.offsets.len(), state.heights.len()], [rows.len(); 3], "{context}");
    let list = view.lists()[0] as u32;
    let instances = view.session().instances();
    let mut built = vec![];
    for row in instances.iter().filter(|item| item.parent == Some(list)) {
        let index = row.row_index.unwrap() as usize;
        assert_eq!(row.row_key, Some(model::Value::Int(key(index))), "{context}");
        let view = view.named(&format!("{} at {index}", rows[index].0));
        assert_eq!([state.heights[index], tree.n(view).frame.height], [rows[index].1 as f64; 2], "{context} {index}");
        assert_eq!(tree.n(view).frame.y, state.offsets[index], "{context} {index}");
        built.push(state.elements[index]);
    }
    assert_eq!(built, state.elements.iter().copied().filter(|&row| row != NIL).collect::<Vec<_>>(), "{context}");
    assert_eq!(built.is_empty(), rows.is_empty(), "{context}");
    let mut y = 0.;
    for (index, (&offset, &height)) in state.offsets.iter().zip(&state.heights).enumerate() {
        assert!((offset - y).abs() <= 0.01, "{context} {index}: {offset} is not {y}");
        y += known(height, state.estimate) + if index + 1 < rows.len() { spacing as f64 } else { 0. };
    }
    assert!((state.total - y).abs() <= 0.01, "{context}: {} is not {y}", state.total);
}

#[test]
fn random_edits_keep_the_rows_offsets_and_heights_of_a_list_in_order() {
    for spacing in [0, 3] {
        let mut random = SplitMix(17 + spacing as u64);
        let mut rows: Vec<Sized> = (0..400).map(|id| (id, [22, 44, 44, 66][id as usize % 4])).collect();
        let mut view = listed(&rows, spacing, "item.id");
        let mut next = 10_000;
        for step in 0..160 {
            let (kind, count) = (random.below(9), rows.len());
            match kind {
                0 if count > 0 => drop(rows.remove(random.below(count))),
                1 => {
                    let (added, at) = (random.below(4) as i64 + 1, random.below(count + 1));
                    rows.splice(at..at, (next + 1..=next + added).map(|id| (id, [22, 44, 88][id as usize % 3])));
                    next += added;
                }
                2 if count > 0 => {
                    let row = &mut rows[random.below(count)];
                    row.1 = if row.1 == 44 { 88 } else { 44 };
                }
                3 if count > 2 => {
                    let (from, to) = (random.below(count), random.below(count - 1));
                    let row = rows.remove(from);
                    rows.insert(to, row);
                }
                4 if count > 10 => {
                    let (to, from) = (random.below(count / 2), count / 2 + random.below(count / 2));
                    rows.remove(from);
                    next += 1;
                    rows.insert(to, (next, 44));
                }
                5 => {
                    let scroll = view.first(Kind::Scroll);
                    let y = view.offset(scroll)[1] + random.below(4_000) as f64 - 1_500.;
                    view.scroll_to(y.clamp(0., view.furthest(scroll)));
                    continue;
                }
                6 if count > 0 => {
                    let from = random.below(count);
                    rows.drain(from..count.min(from + random.below(30) + 1));
                }
                7 => {
                    next += 1;
                    rows.push((next, 44));
                }
                _ => {
                    next += 1;
                    rows.insert(0, (next, 22));
                }
            }
            view.change("items", sized(&rows));
            stands_in_order(&view, &rows, spacing, |at| rows[at].0, &format!("spacing {spacing} step {step} kind {kind}"));
            if rows.is_empty() {
                rows = vec![(1, 44)];
            }
        }
    }
}

#[test]
fn a_row_put_in_front_moves_the_index_that_the_other_rows_read() {
    let mut rows: Vec<Sized> = (0..30).map(|id| (id, 44)).collect();
    let mut view = listed(&rows, 0, "item.id");
    rows.insert(2, (500, 44));
    view.change("items", sized(&rows));
    stands_in_order(&view, &rows, 0, |at| rows[at].0, "by id");

    let mut rows: Vec<Sized> = (0..40).map(|id| (id, 44)).collect();
    let mut view = listed(&rows, 0, "i");
    rows.insert(1, (99, 88));
    view.change("items", sized(&rows));
    stands_in_order(&view, &rows, 0, |at| at as i64, "by index");
}

#[test]
fn edits_of_a_long_list_measure_only_the_rows_in_view() {
    let mut rows: Vec<Sized> = (0..10_000).map(|id| (id, 44)).collect();
    let mut view = listed(&rows, 0, "item.id");
    rows.insert(3, (-1, 44));
    rows.remove(600);
    rows[5].1 = 88;
    let measures = view.measures();
    view.change("items", sized(&rows));
    assert_eq!(view.geometry().offsets[9_998], 9_998. * 44. + 44.);
    assert!(view.measures() - measures < 200, "{}", view.measures() - measures);
}

const CARDS: &str = r#"state count = 12
state selected = ""
ScrollView {
    VStack(spacing: 0) {
        Text("top").frame(height: 40)
        ScrollView(.horizontal, reveal: selected) {
            Spacer().frame(width: 5)
            for i in range(count) key i { Rect().frame(width: 90, height: 74).id("t\(i)") }
            Spacer().frame(width: 10)
        }
        Text("bottom").frame(height: 40)
    }
}"#;

#[test]
fn horizontal_cards_set_the_strip_height_and_leave_room_at_both_ends() {
    let view = View::new(CARDS, &[], Opening { size: [300., 400.], ..CHAT });
    let strip = view.first(Kind::HScroll);
    assert_eq!(view.frame(strip), [0., 40., 300., 74.]);
    let content = view.tree().content(strip);
    assert_eq!([content.width, content.height], [1095., 74.]);
    assert_eq!(view.offset(strip), [0., 0.]);
    let cards = view.all(Kind::Rect);
    assert_eq!(cards.len(), 12);
    for (index, card) in cards.into_iter().enumerate() {
        assert_eq!(view.frame(card), [5. + index as f64 * 90., 0., 90., 74.]);
    }
}

#[test]
fn horizontal_cards_reveal_visible_and_clamped_targets_at_even_and_odd_widths() {
    let centered = CARDS.replace("reveal: selected", "reveal: selected, justify: .center");
    for (source, count, target, width, offset) in [
        (CARDS, 12, "t0", 300., 0.),
        (CARDS, 12, "t1", 300., 0.),
        (CARDS, 12, "t8", 300., 620.),
        (CARDS, 12, "t11", 300., 795.),
        (CARDS, 2, "t1", 300., 0.),
        (CARDS, 12, "t8", 301., 620.),
        (&centered, 12, "t0", 300., 0.),
        (&centered, 12, "t2", 300., 80.),
        (&centered, 12, "t11", 300., 795.),
        (&centered, 12, "t2", 301., 79.5),
        (&centered, 2, "t1", 300., 0.),
    ] {
        let state = [("selected", target.into()), ("count", count.into())];
        let view = View::new(source, &state, Opening { size: [width, 400.], ..CHAT });
        assert_eq!(view.offset(view.first(Kind::HScroll))[0], offset, "{target} at {width}");
    }
}

#[test]
fn horizontal_cards_keep_manual_scroll_until_the_target_or_content_changes() {
    let opening = Opening { size: [300., 400.], ..CHAT };
    let centered = CARDS.replace("reveal: selected", "reveal: selected, justify: .center");
    for (source, offset) in [(CARDS, 620.), (centered.as_str(), 530.)] {
        let mut view = View::new(source, &[("selected", "t8".into())], opening);
        let strip = view.first(Kind::HScroll);
        assert_eq!(view.offset(strip)[0], 620.);
        view.change("selected", "t7");
        assert_eq!(view.offset(strip)[0], offset);
        view.scroll(strip, [0., 0.], false);
        view.change("count", 12);
        assert_eq!(view.offset(strip)[0], 0.);
        view.change("selected", "t10");
        assert_eq!(view.offset(strip)[0], 795.);
    }
    let mut view = View::new(CARDS, &[("selected", "t9".into()), ("count", 3.into())], opening);
    let strip = view.first(Kind::HScroll);
    assert_eq!(view.offset(strip)[0], 0.);
    view.change("count", 12);
    assert_eq!(view.offset(strip)[0], 710.);
    view.scroll(strip, [0., 0.], false);
    view.change("count", 14);
    assert_eq!(view.offset(strip)[0], 710.);

    let mut view = View::new(CARDS, &[("selected", "t11".into())], opening);
    let strip = view.first(Kind::HScroll);
    assert_eq!(view.offset(strip)[0], 795.);
    view.change("count", 4);
    assert_eq!(view.offset(strip)[0], 75.);
}

#[test]
fn horizontal_cards_wait_for_a_nonzero_viewport_before_revealing() {
    let source = r#"ScrollView(.horizontal, reveal: "t8") {
        for i in range(12) key i { Rect().frame(width: 90, height: 74).id("t\(i)") }
    }"#;
    let mut view = View::new(source, &[], Opening { size: [0., 74.], ..CHAT });
    let strip = view.first(Kind::HScroll);
    assert_eq!(view.offset(strip)[0], 0.);
    view.size[0] = 300.;
    view.layout();
    assert_eq!(view.offset(strip)[0], 615.);
}

#[test]
fn live_resize_defers_kept_rows_without_losing_the_anchor_or_the_final_cell_width() {
    let messages = r#"state items = []
ScrollView {
    List(spacing: 0) {
        Text("First").padding(h: 12, v: 8).fillWidth()
        VStack(spacing: 0) { for i in range(4) { Text(str(i)).padding(h: 12, v: 8).fillWidth() } }.fillWidth()
        for item in items key item.id {
            VStack(spacing: 2, alignment: .leading) {
                Text(item.title).font(size: 14, weight: "medium").lineLimit(1)
                Text(item.body).font(size: 13).fillWidth()
            }.padding(h: 12, v: 8).fillWidth().id(str(item.id))
        }
    }
}.fillWidth().fillHeight()"#;
    let grid = r#"state items = []
ScrollView {
    LazyGrid(columns: 3, spacing: 8, rowSpacing: 8, cellHeight: 110) {
        for item in items key item.id {
            VStack(spacing: 4, alignment: .leading) {
                Rect().fill(.accent).frame(height: 76).fillWidth()
                Text(item.title).font(size: 12).lineLimit(1).fillWidth()
            }.padding(4).id(str(item.id))
        }
    }.padding(12)
}.fillWidth().fillHeight()"#;
    let grouped = r#"state head = []
state pinned = []
state rest = []
ScrollView {
    List(spacing: 0) {
        for row in head key row.id {
            Text(row.body).padding(h: 12, v: 8).fillWidth()
        }
        if count(pinned) > 0 {
            VStack(spacing: 0) {
                for row in pinned key row.id {
                    Text(row.body).padding(h: 12, v: 8).fillWidth()
                }
            }.fillWidth()
        }
        for row in rest key row.id {
            VStack(spacing: 2, alignment: .leading) {
                Text(row.title).font(size: 14, weight: "medium").lineLimit(1)
                Text(row.body).font(size: 13).fillWidth()
            }.padding(h: 12, v: 8).fillWidth().id(row.id)
        }
    }
}.fillWidth().fillHeight()"#;
    for (source, count, size, steps, minimum, budget, delta) in [
        (messages, 400, [300., 480.], 60, 60, 2., 6000),
        (grid, 500, [360., 600.], 80, 120, 1.5, 6000),
        (grouped, 400, [300., 480.], 60, 60, 2., 240),
        (grid, 500, [360., 600.], 80, 120, 1.5, 400),
    ] {
        let grouped_row = |i: i64| {
            let body = if i % 2 == 0 { format!("Short message {i}") } else {
                format!("Message {i} with enough words to wrap across multiple lines when the window narrows and unwrap when it widens again")
            };
            record([("id", format!("r{i}").as_str().into()), ("title", format!("Row {i}").as_str().into()), ("body", body.as_str().into())])
        };
        let state = if source == grouped {
            vec![("head", list([grouped_row(0)])), ("pinned", list((1..5).map(grouped_row))), ("rest", list((5..405).map(grouped_row)))]
        } else {
            let items = list((0..count).map(|id: i64| {
                let body = if id % 2 == 1 { "Short message" } else {
                    "Message with enough words to wrap across multiple lines when the window narrows and unwrap when it widens again"
                };
                record([("id", id.into()), ("title", format!("Item {id}").as_str().into()), ("body", body.into())])
            }));
            vec![("items", items)]
        };
        let mut view = View::new(source, &state, Opening {
            size, letters: LetterKind { breaks_words: true, ..PLAIN }, ..CHAT
        });
        let rest = view.lists().len() - 1;
        let node = view.session().instances()[view.lists()[rest]].node.0;
        view.page.set_host_rows(vec![loom_runtime::session::HostRows::sparse(node, (0..240).collect()).unwrap()]);
        view.layout();
        let realized = view.rows(rest).len();
        assert!(realized > minimum);
        for offset in (delta..=6000).step_by(delta) {
            view.scroll_to(offset as f64);
        }
        let (anchor, top) = view.tops().into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let before = view.measures();
        for step in 1..=steps {
            view.surface.viewport.width = size[0] + f64::from(step);
            let options = loom_runtime::page::HostPlacement {
                curve: None, heights: vec![], holds_hidden_pages: false, resize: true, reflow: false,
                margin: if delta == 6000 { 250. } else { 200. }, least_pass_limit: 16_384, measures_per_view: 64, fractional: false,
            };
            view.page.place_host_frames(&mut view.letters, view.surface, options, &[], vec![], (false, 0, None)).unwrap();
        }
        let measured = (view.measures() - before) as f64 / f64::from(steps);
        assert!(measured < realized as f64 * budget, "{measured} per step for {realized} kept rows");
        if source != grid {
            assert!((view.tops()[&anchor] - top).abs() <= 0.5);
            assert!(view.page.finish_host_resize());
        } else {
            view.page.finish_host_resize();
        }
        view.size[0] = view.surface.viewport.width;
        view.layout();
        assert!(!view.page.finish_host_resize());
        assert!(!view.page.snapshot().unwrap().layout.layout.has_deferred_resize());
        if source != grid {
            assert!((view.tops()[&anchor] - top).abs() <= 0.5);
        } else {
            assert!(!view.rows(0).is_empty());
            for index in view.rows(0) {
                let cell = view.named(&index.to_string());
                assert!((view.frame(cell)[2] - (440. - 24. - 16.) / 3.).abs() <= 0.5);
            }
        }
    }
}

#[test]
fn prepending_older_history_keeps_the_first_visible_message_and_bottom_distance() {
    let source = format!(r#"{}.id("history")"#, include_str!("../../../../Tests/Fixtures/history-scroll-owner.loom").trim_end());
    let mut view = View::new(&source, &[], Opening { trust: model::Trust::Untrusted, size: [300., 400.], ..CHAT });
    let node = view.session().instances()[view.lists()[0]].node.0;
    let publish = |view: &mut View, start| {
        let height = |key: i64| (40 + (key * 37) % 90) as f64;
        view.heights = vec![(node, (start..=200).map(height).collect())];
        view.change("rows", list((start..=200).map(|key| record([("k", key.into()), ("h", height(key).into())]))));
    };
    let first = |view: &View| view.tops().into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    publish(&mut view, 101);
    let scroll = view.named("history");
    let delta = view.furthest(scroll) - 1500. - view.offset(scroll)[1];
    view.page.scroll_by_key(view.identity(scroll), delta, false).unwrap();
    view.layout();
    let before = first(&view);
    publish(&mut view, 1);
    let after = first(&view);
    assert_eq!(after.0, before.0);
    assert!((after.1 - before.1).abs() <= 0.01);
    let scroll = view.named("history");
    assert!((view.furthest(scroll) - view.offset(scroll)[1] - 1500.).abs() <= 0.01);
}

#[test]
fn a_programmatic_scroll_does_not_dispatch_live_scroll() {
    let source = r#"state phases = []
state inputs = []
on liveScroll(phase, y, id, t) { phases = phases + [[phase, y, id, t > 0]] }
on windowInput(kind, dx, dy, phase, precise, over, momentum) { inputs = inputs + [[kind, dy, phase, precise, over]] }
ScrollView {
    VStack(spacing: 0) {
        for i in range(60) { Text("Row \(i)").frame(height: 40).fillWidth() }
    }
}.id("feed")"#;
    let mut view = View::new(source, &[], Opening { size: [300., 400.], ..CHAT });
    let owner = view.identity(view.named("feed"));
    view.page.scroll_by_key(owner, 120., false).unwrap();
    view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
    assert_eq!(view.offset(view.named("feed"))[1], 120.);
    assert_eq!(view.value("phases"), Value::list(vec![]));
}

#[path = "stability.rs"]
mod stability;
