#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    display::{Grid, HostWallpaper},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        rows::Rows,
        tree::NIL,
    },
    model::{SlotId, Trust, Value},
    page::{HostPlacement, Page, Scroll, Surface},
    session::{Event, HostRows, Input, ListOp},
};

const LIST: &str = r#"
state compact = false
state rows = [["id": 1, "extra": 1], ["id": 2, "extra": 2], ["id": 3, "extra": 3]]
ScrollView {
    List(spacing: 0) {
        for row in rows key row.id {
            Rect().frame(height: (compact ? 20 : 40) + row.extra)
        }.rowHeight((compact ? 20 : 40) + row.extra)
    }
}
"#;

struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn document(source: &str) -> Vec<u8> {
    loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap()
}

fn surface() -> Surface {
    Surface {
        viewport: Size { width: 320., height: 72. },
        grid: Grid { factor: 1., backing: 2. },
        ..Surface::default()
    }
}

fn open(bytes: &[u8]) -> Box<Page<'static>> {
    Page::prepare_hosted(
        bytes,
        Trust::App,
        &[],
        None,
        &[],
        Default::default(),
        surface(),
        None,
        vec![],
        (HostWallpaper::Plain, 0),
        true,
        false,
        false,
        Default::default(),
        &mut Host,
    )
    .unwrap()
}

fn list(page: &Page<'_>) -> usize {
    page.session().instances().iter().position(|i| page.session().lazy_rows(i.identity).is_some()).unwrap()
}

fn rows<'a>(page: &'a Page<'_>) -> &'a Rows {
    let layout = page.snapshot().unwrap().layout;
    layout.layout.tree.rows(layout.element(list(page)).unwrap())
}

fn place(page: &mut Page<'_>, visible: u32) {
    let node = page.session().instances()[list(page)].node.0;
    page.set_host_rows(vec![HostRows { node, range: 0..visible, retained: vec![] }]);
    let options = HostPlacement {
        curve: None,
        heights: vec![],
        holds_hidden_pages: false,
        resize: false,
        reflow: false,
        margin: 250.,
        least_pass_limit: 16_384,
        measures_per_view: 64,
        fractional: false,
    };
    page.place_host_frames(&mut Host, surface(), options, &[], vec![], (false, 0, None)).unwrap();
}

fn compact() -> Event<'static> {
    Event::Set(SlotId(0), Input::Bool(true))
}

fn patch() -> Event<'static> {
    Event::ListOps {
        slot: SlotId(1),
        field: None,
        generation: None,
        ops: &[ListOp::Patch { key: Input::Int(2), fields: &[("extra", Input::Int(8))], at: None }],
    }
}

#[test]
fn an_outer_change_refreshes_both_sides_of_a_list_edit() {
    let bytes = document(LIST);
    let replace = Event::ListOps {
        slot: SlotId(1),
        field: None,
        generation: None,
        ops: &[
            ListOp::Remove { key: Input::Int(1), at: None },
            ListOp::Insert {
                at: 1,
                record: Input::Record(&[("id", Input::Int(4)), ("extra", Input::Int(7))]),
            },
        ],
    };
    for (events, heights, offsets, total, keys) in [
        (vec![compact()], [21., 22., 23.], [0., 21., 43.], 66., [1, 2, 3]),
        (vec![compact(), patch()], [21., 28., 23.], [0., 21., 49.], 72., [1, 2, 3]),
        (vec![patch(), compact()], [21., 28., 23.], [0., 21., 49.], 72., [1, 2, 3]),
        (vec![compact(), replace], [22., 27., 23.], [0., 22., 49.], 72., [2, 4, 3]),
    ] {
        for read in [false, true] {
            let mut page = open(&bytes);
            place(&mut page, 0);
            let id = page.session().instances()[list(&page)].identity;
            let initial = rows(&page);
            assert!(initial.valid);
            assert_eq!(initial.elements, [NIL; 3]);
            assert_eq!(initial.heights, [41., 42., 43.]);
            assert_eq!(initial.offsets, [0., 41., 83.]);
            assert_eq!(initial.total, 126.);
            for (index, event) in events.iter().enumerate() {
                page.with_session(|s| s.step(std::slice::from_ref(event))).unwrap();
                if read && index == 0 {
                    page.host_row_facts(id).unwrap();
                }
            }
            for _ in 0..2 {
                place(&mut page, 0);
                assert_eq!(page.host_row_facts(id).unwrap().heights, heights);
                let actual = page.with_session(|s| s.with_row_keys(id, 0..3, |_, k| k.to_vec())).unwrap();
                assert_eq!(actual, keys.map(Value::Int));
                let list = rows(&page);
                assert_eq!(list.elements, [NIL; 3]);
                assert_eq!(list.heights, heights, "read {read}, keys {keys:?}");
                assert_eq!(list.offsets, offsets);
                assert_eq!(list.total, total);
            }
        }
    }
}

#[test]
fn an_unrelated_hint_change_keeps_measurements_outside_the_window() {
    for hint in ["nil", "20"] {
        let bytes = document(&format!(
            r#"
state extra = 0
state rows = [["id": 1], ["id": 2], ["id": 3]]
ScrollView {{
    List(spacing: 0) {{
        for row in rows key row.id {{
            Rect().frame(height: 30).hidden(row.id == 2)
        }}.rowHeight(row.id == 3 ? 20 + extra : {hint})
    }}
}}
"#
        ));
        let mut page = open(&bytes);
        for (visible, last) in [(2, 20.), (0, 20.), (0, 25.)] {
            if last == 25. {
                page.with_session(|s| s.step(&[Event::Set(SlotId(0), Input::Int(5))])).unwrap();
            }
            place(&mut page, visible);
            let r = rows(&page);
            assert_eq!(
                r.heights.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                [30., -0., last].map(f64::to_bits),
                "{hint} {visible} {last}"
            );
            assert_eq!(r.offsets, [0., 30., 30.]);
            assert_eq!(r.total, 30. + last);
        }
    }
}

#[test]
fn the_same_scroll_reaches_the_same_rows_as_a_fresh_compact_page() {
    let bytes = document(LIST);
    let records: Vec<_> =
        (1..=120).map(|i| [("id", Input::Int(i)), ("extra", Input::Int((i - 1) % 3 + 1))]).collect();
    let items: Vec<_> = records.iter().map(|row| Input::Record(row)).collect();
    let new = |compact| {
        Page::open_bytes(
            &bytes,
            Trust::App,
            &[(SlotId(1), Input::List(&items)), (SlotId(0), Input::Bool(compact))],
            &[],
            surface(),
            &mut Host,
        )
        .unwrap()
    };
    let mut edited = new(false);
    let mut fresh = new(true);
    let at = |now| Surface { now, ..surface() };
    edited.step(&[compact(), patch()], &[], at(0.2), &mut Host).unwrap();
    fresh.step(&[patch()], &[], at(0.2), &mut Host).unwrap();
    for (time, distance) in [(0.3, 44.), (0.3 + 1. / 60., 1200.)] {
        let scroll = [Scroll { instance: 0, distance }];
        edited.step(&[], &scroll, at(time), &mut Host).unwrap();
        fresh.step(&[], &scroll, at(time), &mut Host).unwrap();
        assert_eq!(rows(&edited).heights, rows(&fresh).heights);
        assert_eq!(rows(&edited).offsets, rows(&fresh).offsets);
        assert_eq!(rows(&edited).total, 2646.);
    }
    for page in [&edited, &fresh] {
        let snap = page.snapshot().unwrap();
        let tree = &snap.layout.layout.tree;
        let y = tree.offset(snap.layout.element(0).unwrap()).y;
        assert_eq!(y, 1244.);
        let visible: Vec<_> = rows(page)
            .elements
            .iter()
            .enumerate()
            .filter(|(_, row)| **row != NIL)
            .filter_map(|(i, &row)| {
                let f = tree.n(tree.children(row)[0]).frame;
                (f.y + f.height > y && f.y < y + 72.).then_some(i + 1)
            })
            .collect();
        assert_eq!(visible, [57, 58, 59, 60]);
    }
}

#[test]
fn patch_read_then_change_only_a_different_hint() {
    let bytes = document(&LIST.replace("(compact ? 20 : 40)", "(row.id == 3 && compact ? 20 : 40)"));
    let mut page = open(&bytes);
    place(&mut page, 0);
    let id = page.session().instances()[list(&page)].identity;
    page.with_session(|s| s.step(&[patch()])).unwrap();
    assert_eq!(page.host_row_facts(id).unwrap().heights, [41., 48., 43.]);
    page.with_session(|s| s.step(&[compact()])).unwrap();
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [41., 48., 23.]);
}

#[test]
fn a_structural_edit_before_read_preserves_the_unaffected_heights() {
    let bytes = document(&LIST.replace("(compact ? 20 : 40)", "(row.id == 3 && compact ? 20 : 40)"));
    let mut page = open(&bytes);
    place(&mut page, 0);
    let id = page.session().instances()[list(&page)].identity;
    let remove = Event::ListOps {
        slot: SlotId(1),
        field: None,
        generation: None,
        ops: &[ListOp::Remove { key: Input::Int(1), at: None }],
    };
    page.with_session(|s| s.step(&[remove])).unwrap();
    assert_eq!(page.host_row_facts(id).unwrap().heights, [42., 43.]);
    page.with_session(|s| s.step(&[patch()])).unwrap();
    assert_eq!(page.host_row_facts(id).unwrap().heights, [48., 43.]);
    page.with_session(|s| s.step(&[compact()])).unwrap();
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [48., 23.]);
}

fn patch_and_read(page: &mut Page<'_>, key: i64, extra: i64) -> Vec<f64> {
    let id = page.session().instances()[list(page)].identity;
    let fields = [("extra", Input::Int(extra))];
    let ops = [ListOp::Patch { key: Input::Int(key), fields: &fields, at: None }];
    let event = Event::ListOps { slot: SlotId(1), field: None, generation: None, ops: &ops };
    page.with_session(|s| s.step(&[event])).unwrap();
    page.host_row_facts(id).unwrap().heights.clone()
}

#[test]
fn an_unknown_hint_between_separate_changes_replaces_the_old_height() {
    let bytes = document(&LIST.replace(
        "}.rowHeight((compact ? 20 : 40) + row.extra)",
        "}.rowHeight(compact && row.id == 2 ? nil : 40 + row.extra)",
    ));
    let mut page = open(&bytes);
    place(&mut page, 0);
    let id = page.session().instances()[list(&page)].identity;
    assert_eq!(patch_and_read(&mut page, 1, 8), [48., 42., 43.]);
    assert_eq!(patch_and_read(&mut page, 3, 8), [48., 42., 48.]);
    page.with_session(|s| s.step(&[compact()])).unwrap();
    place(&mut page, 0);
    assert_eq!(page.host_row_facts(id).unwrap().heights, [48., -1., 48.]);
    let r = rows(&page);
    assert_eq!(r.heights, [48., 0., 48.]);
    assert_eq!(r.heights[1].to_bits(), 0);
}

fn parked() -> Box<Page<'static>> {
    let bytes = document(
        &LIST
            .replace("Rect().frame(height: (compact ? 20 : 40) + row.extra)", "Rect().frame(height: 30)")
            .replace("(compact ? 20 : 40) + row.extra", "(compact && row.id != 2 ? 20 : 40) + row.extra"),
    );
    let mut page = open(&bytes);
    place(&mut page, 2);
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [30., 30., 43.]);
    assert_eq!(rows(&page).elements, [NIL; 3]);
    page
}

#[test]
fn a_measured_row_between_separate_changes_keeps_its_height() {
    let mut page = parked();
    let id = page.session().instances()[list(&page)].identity;
    assert_eq!(patch_and_read(&mut page, 1, 8), [48., 42., 43.]);
    assert_eq!(patch_and_read(&mut page, 3, 8), [48., 42., 48.]);
    assert_eq!(patch_and_read(&mut page, 1, 7), [47., 42., 48.]);
    page.with_session(|s| s.step(&[compact()])).unwrap();
    place(&mut page, 0);
    assert_eq!(page.host_row_facts(id).unwrap().heights, [27., 42., 28.]);
    assert_eq!(rows(&page).heights, [27., 30., 28.]);
    assert_eq!(rows(&page).total, 85.);
}

#[test]
fn reverting_one_edit_preserves_its_measurement_before_placement() {
    let mut page = parked();
    assert_eq!(patch_and_read(&mut page, 1, 8), [48., 42., 43.]);
    assert_eq!(patch_and_read(&mut page, 1, 1), [41., 42., 43.]);
    assert_eq!(patch_and_read(&mut page, 3, 8), [41., 42., 48.]);
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [30., 30., 48.]);
}

#[test]
fn a_row_leaving_the_window_receives_its_changed_hint() {
    let bytes = document(&LIST.replace("(compact ? 20 : 40)", "(compact && row.id == 2 ? 20 : 40)"));
    let mut page = open(&bytes);
    place(&mut page, 2);
    assert_ne!(rows(&page).elements[1], NIL);
    let id = page.session().instances()[list(&page)].identity;
    page.with_session(|s| s.step(&[compact()])).unwrap();
    page.with_session(|s| s.step(&[patch()])).unwrap();
    assert_eq!(page.host_row_facts(id).unwrap().heights, [41., 28., 43.]);
    place(&mut page, 0);
    assert_eq!(rows(&page).elements, [NIL; 3]);
    assert_eq!(rows(&page).heights, [41., 28., 43.]);
    assert_eq!(rows(&page).offsets, [0., 41., 69.]);
    assert_eq!(rows(&page).total, 112.);
}

#[test]
fn two_edits_before_placement_preserve_the_measurement_between_them() {
    let mut page = parked();
    assert_eq!(patch_and_read(&mut page, 1, 8), [48., 42., 43.]);
    assert_eq!(patch_and_read(&mut page, 3, 8), [48., 42., 48.]);
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [48., 30., 48.]);
}

#[test]
fn a_realized_row_is_measured_again_when_its_hint_changes() {
    let bytes = document(
        &LIST.replace("Rect().frame(height: (compact ? 20 : 40) + row.extra)", "Rect().frame(height: 30)"),
    );
    let mut page = open(&bytes);
    place(&mut page, 2);
    assert_eq!(rows(&page).heights, [30., 30., 43.]);
    page.with_session(|s| s.step(&[compact(), patch()])).unwrap();
    place(&mut page, 2);
    assert_eq!(rows(&page).heights, [30., 30., 23.]);
    assert_eq!(rows(&page).total, 83.);
}

#[test]
fn a_row_that_moves_to_the_top_leaves_every_row_its_own_height() {
    let bytes = document(LIST);
    let before = [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6)];
    for after in [
        vec![(6, 1), (5, 2), (4, 3), (3, 4), (2, 5), (1, 6)],
        vec![(6, 6), (1, 1), (2, 2), (3, 3), (4, 4), (7, 7), (5, 50)],
        vec![(6, 6), (1, 1), (2, 2), (3, 3), (4, 4), (5, 50)],
        vec![(1, 1), (2, 2), (3, 3), (4, 4), (7, 7), (6, 6), (5, 50)],
        vec![(4, 4), (3, 3), (2, 2), (1, 10), (5, 5)],
    ] {
        let mut page = open(&bytes);
        for list in [&before[..], &after] {
            let fields: Vec<_> = list.iter().map(|&(id, extra)| [("id", Input::Int(id)), ("extra", Input::Int(extra))]).collect();
            let items: Vec<_> = fields.iter().map(|row| Input::Record(row)).collect();
            page.with_session(|s| s.step(&[Event::Set(SlotId(1), Input::List(&items))])).unwrap();
            place(&mut page, 0);
        }
        let heights: Vec<_> = after.iter().map(|&(_, extra)| 40. + extra as f64).collect();
        assert_eq!(rows(&page).heights, heights);
        assert_eq!(rows(&page).total, heights.iter().sum::<f64>());
    }
}

#[test]
fn one_batch_preserves_the_measured_row_between_two_patches() {
    for keys in [[1, 3], [3, 1]] {
        let mut page = parked();
        let ops = keys.map(|id| ListOp::Patch {
            key: Input::Int(id),
            fields: &[("extra", Input::Int(8))],
            at: None,
        });
        assert!(page.with_session(|s| s.apply_list_ops(SlotId(1), None, &ops)).unwrap());
        if keys[0] == 3 {
            let id = page.session().instances()[list(&page)].identity;
            assert_eq!(page.host_row_facts(id).unwrap().heights, [48., 42., 48.]);
        }
        for _ in 0..2 {
            place(&mut page, 0);
            assert_eq!(rows(&page).heights, [48., 30., 48.]);
            assert_eq!(rows(&page).offsets, [0., 48., 78.]);
            assert_eq!(rows(&page).total, 126.);
        }
    }
}

#[test]
fn a_local_batch_keeps_a_measured_zero_as_the_row_leaves_the_window() {
    let bytes = document(r#"state rows = [["id":1], ["id":2], ["id":3], ["id":4], ["id":5], ["id":6]]
        ScrollView { List(spacing: 0) {
            for row in rows key row.id {
                Rect().frame(height: row.id == 2 ? 0 : 30)
            }.rowHeight(row.h ?? 40)
        } }"#);
    let mut page = open(&bytes);
    place(&mut page, 2);
    assert_eq!(rows(&page).heights[1].to_bits(), (-0.0_f64).to_bits());
    let patch = |id| ListOp::Patch {
        key: Input::Int(id),
        fields: &[("h", Input::Int(48))],
        at: None,
    };
    assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, &[patch(1), patch(3)])).unwrap());
    place(&mut page, 0);
    let r = rows(&page);
    assert_eq!(r.heights[1].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(r.offsets, [0., 48., 48., 96., 136., 176.]);
    assert_eq!(r.total, 216.);
    assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, &[patch(2)])).unwrap());
    place(&mut page, 0);
    assert_eq!(rows(&page).heights[1], 48.);
    assert_eq!(rows(&page).total, 264.);
}

#[test]
fn edits_without_height_changes_leave_measured_rows_alone() {
    let mut page = parked();
    let ops = [1, 3].map(|id| ListOp::Patch {
        key: Input::Int(id),
        fields: &[("read", Input::Bool(true))],
        at: None,
    });
    assert!(page.with_session(|s| s.apply_list_ops(SlotId(1), None, &ops)).unwrap());
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [30., 30., 43.]);
}

#[test]
fn a_later_patch_keeps_measurements_with_the_moved_keys() {
    let bytes = document(r#"state rows = [["id":1], ["id":2], ["id":3]]
        ScrollView { List(spacing: 0) {
            for row in rows key row.id {
                Rect().frame(height: row.id == 1 ? 30 : 50)
            }.rowHeight(row.h ?? 42)
        } }"#);
    for (park, field, both) in [(false, "read", false), (false, "h", false), (true, "read", false), (true, "h", false), (true, "h", true)] {
        let mut page = open(&bytes);
        place(&mut page, 2);
        assert_eq!(rows(&page).heights, [30., 50., 42.]);
        if park {
            place(&mut page, 0);
            assert_eq!(rows(&page).heights, [30., 50., 42.]);
            assert_eq!(rows(&page).elements, [NIL; 3]);
        }
        let id = page.session().instances()[list(&page)].identity;
        let moved = ListOp::Move { key: Input::Int(2), to: 0, from: Some(1) };
        assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, &[moved])).unwrap());
        assert_eq!(page.host_row_facts(id).unwrap().heights, [42.; 3]);
        let fields = [(field, Input::Int(60))];
        let ops = [
            ListOp::Patch { key: Input::Int(2), fields: &[("read", Input::Bool(true))], at: None },
            ListOp::Patch { key: Input::Int(3), fields: &fields, at: None },
        ];
        let patches = if both { &ops[..] } else { &ops[1..] };
        assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, patches)).unwrap());
        place(&mut page, 0);
        let last = if field == "h" { 60. } else { 42. };
        assert_eq!(rows(&page).heights, [50., 30., last], "{field}, park={park}, both={both}");
        assert_eq!(rows(&page).offsets, [0., 50., 80.]);
    }
}

#[test]
fn a_local_reorder_keeps_parked_measurements_outside_the_edit() {
    let bytes = document(r#"state rows = [1, 2, 3, 4, 5, 6]
        ScrollView { List(spacing: 0) {
            for row in rows key row { Rect().frame(height: 30) }.rowHeight(42)
        } }"#);
    let mut page = open(&bytes);
    place(&mut page, 2);
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [30., 30., 42., 42., 42., 42.]);
    let values = [1, 2, 3, 4, 6, 5].map(Input::Int);
    page.with_session(|s| s.step(&[Event::Set(SlotId(0), Input::List(&values))])).unwrap();
    place(&mut page, 0);
    assert_eq!(rows(&page).heights, [30., 30., 42., 42., 42., 42.]);
    assert_eq!(rows(&page).total, 228.);
}

#[test]
fn moved_keys_with_new_heights_can_keep_the_same_positional_hints() {
    let bytes = document(LIST);
    for splice in [true, false] {
        let mut page = open(&bytes);
        place(&mut page, 0);
        let records = [
            Input::Record(&[("id", Input::Int(2)), ("extra", Input::Int(1))]),
            Input::Record(&[("id", Input::Int(1)), ("extra", Input::Int(2))]),
        ];
        let replace = [ListOp::Splice { at: 0, count: 2, records: &records }];
        let edits = [
            ListOp::Move { key: Input::Int(2), to: 0, from: Some(1) },
            ListOp::Patch { key: Input::Int(2), fields: &[("extra", Input::Int(1))], at: None },
            ListOp::Patch { key: Input::Int(1), fields: &[("extra", Input::Int(2))], at: None },
        ];
        let ops = if splice { &replace[..] } else { &edits[..] };
        assert!(page.with_session(|s| s.apply_list_ops(SlotId(1), None, ops)).unwrap());
        place(&mut page, 0);
        assert_eq!(rows(&page).heights, [41., 42., 43.], "splice={splice}");
        assert_eq!(rows(&page).offsets, [0., 41., 83.]);
    }
}

#[test]
fn moving_a_row_to_an_unknown_hint_restores_the_estimate() {
    for unknown in [0, 1] {
        let initial = if unknown == 0 { r#"["id":2], ["id":1,"h":42]"# } else { r#"["id":1,"h":42], ["id":2]"# };
        let bytes = document(&format!(r#"state rows = [{initial}, ["id":3,"h":42]]
            ScrollView {{ List(spacing: 0) {{
                for row in rows key row.id {{ Rect().frame(height: 30) }}.rowHeight(row.h)
            }} }}"#));
        let mut page = open(&bytes);
        place(&mut page, 0);
        assert_eq!(rows(&page).heights[unknown].to_bits(), 0);
        assert_eq!(rows(&page).heights[1 - unknown], 42.);
        let mut records = [
            Input::Record(&[("id", Input::Int(2)), ("h", Input::Int(42))]),
            Input::Record(&[("id", Input::Int(1))]),
        ];
        if unknown == 0 {
            records.reverse();
        }
        let op = ListOp::Splice { at: 0, count: 2, records: &records };
        assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, &[op])).unwrap());
        place(&mut page, 0);
        assert_eq!(rows(&page).heights[unknown].to_bits(), 0);
        assert_eq!(rows(&page).heights[1 - unknown], 42.);
    }
}

#[test]
fn replacing_a_record_keeps_measured_row_heights_and_positions() {
    let bytes = document(r#"state rows = []
        ScrollView { List(spacing: 0) {
            for row in rows key row.id { Rect().frame(height: 30).id(row.id) }.rowHeight(20)
        } }"#);
    let mut page = open(&bytes);
    let names = ["row0", "row1", "row2", "row3", "row4", "row5"];
    for read in [false, true] {
        let records = names.map(|id| [("id", Input::Text(id)), ("read", Input::Bool(read && id == "row1"))]);
        let items = records.each_ref().map(|record| Input::Record(record));
        page.with_session(|s| s.step(&[Event::Set(SlotId(0), Input::List(&items))])).unwrap();
        place(&mut page, 6);
        let tree = &page.snapshot().unwrap().layout.layout.tree;
        assert_eq!(rows(&page).heights, [30.; 6]);
        for (i, &row) in rows(&page).elements.iter().enumerate() {
            assert_ne!(row, NIL);
            assert_eq!(tree.n(tree.children(row)[0]).frame.y, i as f64 * 30.);
        }
    }
}

#[test]
fn delayed_replies_resize_only_their_unreserved_rows() {
    use loom_compiler::libraries::Library;
    use loom_runtime::host::{Binding, Effect, Kind};

    let mut libraries = Libraries::standard();
    libraries.declare(
        Library::from_json(
            r#"{"name":"sample","summary":"Test requests","functions":[
        {"name":"fetch","parameters":["id"],"kind":"async","returnType":"string"},
        {"name":"cached","parameters":[],"kind":"source","returnType":"string"}
    ]}"#,
        )
        .unwrap(),
    );
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let fetch = Binding {
        name: "sample.fetch",
        kind: Kind::Async,
        access: Trust::Untrusted,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[],
    };
    let surface = Surface { viewport: Size { width: 180., height: 200. }, ..surface() };
    for (initial, target, reserved) in
        [("[:]", "result[row]", false), ("nil", "result", false), ("nil", "result", true)]
    {
        let conditional = format!(
            "if {target} == nil {{ Rect().frame(height: 24).onAppear {{ {target} = await sample.fetch(row) }} }} else {{ Rect().frame(height: 64) }}"
        );
        let body = if reserved { format!("ZStack {{ {conditional} }}.frame(height: 64)") } else { conditional };
        let source = format!(
            "import sample
state rows = [1, 2]
state result = {initial}
ScrollView {{ List(spacing: 0) {{ for row in rows key row {{ {body} }} }} }}.frame(height: 200)"
        );
        let bytes = loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[fetch], surface, &mut Host).unwrap();
        assert_eq!(rows(&page).heights, [if reserved { 64. } else { 24. }; 2]);
        let mut calls = page
            .session()
            .effects()
            .iter()
            .filter_map(|effect| {
                let Effect::Await { request, branch, args, .. } = effect else { return None };
                let [Value::Int(row)] = args[..] else { panic!("missing row") };
                Some((row, *request, *branch))
            })
            .collect::<Vec<_>>();
        calls.sort_unstable();
        if initial == "[:]" {
            assert_eq!(calls.iter().map(|call| call.0).collect::<Vec<_>>(), [1, 2]);
            for ((_, request, branch), value) in calls.into_iter().rev().zip(["second", "first"]) {
                let reply = Event::Reply { request, branch, answer: Ok(Input::Text(value)) };
                page.step(&[reply], &[], surface, &mut Host).unwrap();
                if value == "second" {
                    assert_eq!(rows(&page).heights, [24., 64.]);
                }
            }
            let session = page.session();
            let Value::Record(id) = session.state()[1] else { panic!("missing results") };
            let (keys, values) = session.values().record(id).unwrap();
            assert_eq!(keys.iter().map(|&key| session.values().string(key).unwrap()).collect::<Vec<_>>(), ["1", "2"]);
            let [Value::String(first), Value::String(second)] = values else { panic!("missing answers") };
            assert_eq!(session.values().string(*first).unwrap(), "first");
            assert_eq!(session.values().string(*second).unwrap(), "second");
        } else {
            assert!(!calls.is_empty());
            assert_eq!(page.session().state()[1], Value::Null);
            for (_, request, branch) in calls {
                let reply = Event::Reply { request, branch, answer: Ok(Input::Text("ready")) };
                page.step(&[reply], &[], surface, &mut Host).unwrap();
            }
            let Value::String(answer) = page.session().state()[1] else { panic!("missing answer") };
            assert_eq!(page.session().values().string(answer).unwrap(), "ready");
        }
        assert_eq!(rows(&page).heights, [64., 64.]);
    }
}
