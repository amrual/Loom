#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    display::{Affine, Effect, Grid, Step},
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::{Kind, NIL},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Scroll, Surface},
    session::{Event, Input, Instance, ListOp},
};

struct Rects;

impl AccessHost for Rects {}

impl TextHost for Rects {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

struct Shown<'a> {
    page: Page<'a>,
    surface: Surface,
}

impl<'a> Shown<'a> {
    fn open(bytes: &'a [u8], value: Input<'_>, height: f64, offset: f64) -> Self {
        let surface = Surface {
            viewport: Size {
                width: 100.,
                height,
            },
            grid: Grid {
                factor: 1.,
                backing: 2.,
            },
            row_keep: Some(4.),
            now: 1.,
            ..Surface::default()
        };
        let page = Page::open_bytes(
            bytes,
            Trust::App,
            &[(SlotId(0), value)],
            &[],
            surface,
            &mut Rects,
        )
        .unwrap();
        let mut shown = Self { page, surface };
        shown.step(&[]);
        if offset > 0. {
            let instance = shown.scroll();
            shown
                .page
                .step(
                    &[],
                    &[Scroll {
                        instance,
                        distance: offset,
                    }],
                    surface,
                    &mut Rects,
                )
                .unwrap();
            shown.step(&[]);
        }
        assert_eq!(shown.offset(), offset);
        shown
    }

    fn scroll(&self) -> u32 {
        let shown = self.page.snapshot().unwrap();
        let is_scroll = |at: &usize| {
            shown.layout.element(*at).is_some_and(|e| {
                matches!(
                    shown.layout.layout.tree.n(e).kind,
                    Kind::Scroll | Kind::HScroll
                )
            })
        };
        (0..shown.session.instances().len())
            .find(is_scroll)
            .unwrap() as u32
    }

    fn step(&mut self, events: &[Event<'_>]) {
        self.page
            .step(events, &[], self.surface, &mut Rects)
            .unwrap();
    }

    fn move_rows(&mut self, field: Option<&str>, moves: &[(i64, i64)]) {
        let ops: Vec<_> = moves
            .iter()
            .map(|&(key, to)| ListOp::Move {
                key: Input::Int(key),
                to,
                from: None,
            })
            .collect();
        self.step(&[Event::ListOps {
            slot: SlotId(0),
            field,
            generation: None,
            ops: &ops,
        }]);
    }

    fn offset(&self) -> f64 {
        let shown = self.page.snapshot().unwrap();
        shown
            .layout
            .layout
            .tree
            .offset(shown.layout.element(self.scroll() as usize).unwrap())
            .y
    }

    fn part(&self, key: i64) -> Option<InstanceId> {
        let shown = self.page.snapshot().unwrap();
        let (rows, tree) = (shown.session.instances(), &shown.layout.layout.tree);
        let mut part = shown.layout.element(
            rows.iter()
                .position(|row| row.row_key == Some(Value::Int(key)))?,
        )?;
        while tree.n(part).kind.transparent() {
            part = tree.children(part)[0];
        }
        (0..rows.len())
            .find(|&at| shown.layout.element(at) == Some(part))
            .map(|at| rows[at].identity)
    }

    fn tops(&self) -> Vec<(i64, f64)> {
        let shown = self.page.snapshot().unwrap();
        let tree = &shown.layout.layout.tree;
        let mut tops = Vec::new();
        for (at, row) in shown.session.instances().iter().enumerate() {
            let Some(Value::Int(key)) = row.row_key else {
                continue;
            };
            let Some(mut leaf) = shown.layout.element(at) else {
                continue;
            };
            while tree.n(leaf).kind.transparent() {
                leaf = tree.children(leaf)[0];
            }
            let (mut top, mut e) = (-self.offset(), leaf);
            while e != NIL {
                top += tree.n(e).frame.y;
                e = tree.n(e).parent;
            }
            if top + tree.n(leaf).frame.height > 0. && top < self.surface.viewport.height {
                tops.push((key, top));
            }
        }
        tops.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        tops
    }

    fn leaving(&self) -> Vec<(u64, Affine)> {
        let shown = self.page.snapshot().unwrap();
        let exits = &shown.display.drawing().unwrap().exits;
        exits
            .samples
            .iter()
            .map(|sample| (sample.id, sample.since(None).1))
            .collect()
    }

    fn painted(&self) -> Vec<i64> {
        let shown = self.page.snapshot().unwrap();
        let commands = &shown.display.drawing().unwrap().commands;
        let fills = commands
            .iter()
            .filter(|command| matches!(command.step, Step::Fill { .. }));
        fills
            .filter_map(|command| key(shown.session.instances(), command.instance))
            .collect()
    }

    fn fading(&self) -> Vec<i64> {
        let shown = self.page.snapshot().unwrap();
        let rows = shown.session.instances();
        let scene = shown.display.drawing().unwrap();
        let mut keys = Vec::new();
        for (at, command) in scene.commands.iter().enumerate() {
            let Step::Group {
                effect: Effect::Opacity(_),
                end,
            } = command.step
            else {
                continue;
            };
            keys.extend(
                scene.commands[at..end as usize]
                    .iter()
                    .filter_map(|inside| key(rows, inside.instance)),
            );
        }
        keys.dedup();
        keys
    }
}

fn key(rows: &[Instance], at: u32) -> Option<i64> {
    let row = std::iter::successors(rows.get(at as usize), |row| rows.get(row.parent? as usize))
        .find(|row| row.row_key.is_some())?;
    match row.row_key {
        Some(Value::Int(key)) => Some(key),
        _ => None,
    }
}

const CHATS: &str = r#"
state rows = ["pinned": [], "rest": []]
ScrollView { List(spacing: 0) {
    for row in rows.pinned key row.id { Rect().frame(width: 100, height: row.height) }
    for row in rows.rest key row.id { Rect().frame(width: 100, height: row.height) }
} }.frame(width: 100, height: 700)
"#;

fn chats(bytes: &[u8], offset: f64, tall: Option<i64>) -> Shown<'_> {
    let rows = |ids: std::ops::Range<i64>| -> Vec<_> {
        ids.map(|id| {
            [
                ("id", Input::Int(id)),
                (
                    "height",
                    Input::Int(if Some(id) == tall { 900 } else { 70 }),
                ),
            ]
        })
        .collect()
    };
    let (pinned, rest) = (rows(0..5), rows(5..60));
    let pinned: Vec<_> = pinned.iter().map(|row| Input::Record(row)).collect();
    let rest: Vec<_> = rest.iter().map(|row| Input::Record(row)).collect();
    Shown::open(
        bytes,
        Input::Record(&[
            ("pinned", Input::List(&pinned)),
            ("rest", Input::List(&rest)),
        ]),
        700.,
        offset,
    )
}

fn joined(first: &[i64], then: std::ops::RangeInclusive<i64>) -> Vec<i64> {
    first.iter().copied().chain(then).collect()
}

#[test]
fn a_list_keeps_its_place_when_a_list_operation_moves_rows() {
    let bytes = compiled(CHATS);
    let placed = |ids: Vec<i64>| -> Vec<_> {
        ids.into_iter()
            .enumerate()
            .map(|(at, id)| (id, at as f64 * 70. - 25.))
            .collect()
    };
    for (name, start, field, moves, end, ids) in [
        (
            "the first visible row to the top",
            725.,
            "rest",
            &[(10, 0)][..],
            725.,
            joined(&[9], 11..=20),
        ),
        (
            "the first visible row to the end",
            725.,
            "rest",
            &[(10, 54)],
            655.,
            joined(&[9], 11..=20),
        ),
        (
            "a row from below to the top",
            725.,
            "rest",
            &[(40, 0)],
            795.,
            joined(&[], 10..=20),
        ),
        (
            "the third visible row to the top",
            725.,
            "rest",
            &[(12, 0)],
            795.,
            joined(&[10, 11], 13..=21),
        ),
        (
            "several rows to the top",
            725.,
            "rest",
            &[(10, 0), (12, 0), (40, 0)],
            865.,
            joined(&[9, 11], 13..=21),
        ),
        (
            "the first visible row of an earlier list to its top",
            165.,
            "pinned",
            &[(2, 0)],
            165.,
            joined(&[1], 3..=12),
        ),
    ] {
        let mut page = chats(&bytes, start, None);
        let first = start as i64 / 70;
        assert_eq!(
            page.tops(),
            placed(joined(&[], first..=first + 10)),
            "{name}"
        );
        page.move_rows(Some(field), moves);
        assert_eq!((page.offset(), page.tops()), (end, placed(ids)), "{name}");
    }
}

#[test]
fn a_list_without_another_visible_row_does_not_follow_the_moved_one() {
    let bytes = compiled(CHATS);
    let after: Vec<_> = (12..=22)
        .enumerate()
        .map(|(at, id)| (id, at as f64 * 70. - 30.))
        .collect();
    for (to, tops) in [
        (
            0,
            vec![(10, -450.), (5, 450.), (6, 520.), (7, 590.), (8, 660.)],
        ),
        (54, after),
    ] {
        let mut page = chats(&bytes, 800., Some(10));
        assert_eq!(page.tops(), [(10, -100.)]);
        page.move_rows(Some("rest"), &[(10, to)]);
        assert_eq!((page.offset(), page.tops()), (800., tops), "{to}");
    }
}

fn grid(header: i64) -> Vec<u8> {
    compiled(&format!(
        "state photos = []
ScrollView {{ VStack(spacing: 0) {{
    Rect().frame(width: 100, height: {header})
    LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) {{ for photo in photos key photo.id {{ Rect().frame(width: 10, height: 50) }} }}
}} }}.frame(width: 100, height: 700)"
    ))
}

fn with_photos<T>(ids: impl IntoIterator<Item = i64>, run: impl FnOnce(Input<'_>) -> T) -> T {
    let photos: Vec<_> = ids.into_iter().map(|id| [("id", Input::Int(id))]).collect();
    let photos: Vec<_> = photos.iter().map(|photo| Input::Record(photo)).collect();
    run(Input::List(&photos))
}

#[test]
fn a_grid_keeps_its_place_when_its_first_visible_cells_leave() {
    for (name, header, start, cells, end) in [
        ("the first visible cell leaves", 0, 60., &[3][..], 60.),
        ("the first two leave", 0, 60., &[3, 4], 60.),
        ("the first row leaves", 0, 60., &[3, 4, 5], 10.),
        ("the second visible cell leaves", 0, 60., &[4], 60.),
        (
            "the first cell leaves below the header",
            100,
            60.,
            &[0],
            60.,
        ),
        (
            "the first visible cell leaves past the header",
            100,
            170.,
            &[3],
            170.,
        ),
    ] {
        let bytes = grid(header);
        let mut page = with_photos(0..90, |photos| Shown::open(&bytes, photos, 700., start));
        let ids: Vec<_> = (0..90).filter(|id| !cells.contains(id)).collect();
        with_photos(ids.clone(), |photos| {
            page.step(&[Event::Set(SlotId(0), photos)])
        });
        let tops = ids
            .iter()
            .enumerate()
            .map(|(at, &id)| (id, (header + at as i64 / 3 * 50) as f64 - end));
        let tops: Vec<_> = tops.filter(|&(_, top)| top > -50. && top < 700.).collect();
        assert_eq!((page.offset(), page.tops()), (end, tops), "{name}");
    }
}

#[test]
fn a_grid_keeps_its_place_when_its_first_row_of_cells_moves() {
    let bytes = grid(100);
    let mut page = with_photos(0..90, |photos| Shown::open(&bytes, photos, 700., 60.));
    let mut tops = page.tops();
    assert_eq!(tops.len(), 42);
    page.move_rows(None, &[(0, 89), (1, 89), (2, 89)]);
    tops.retain(|row| row.0 > 2);
    assert_eq!((page.offset(), page.tops()), (10., tops));
}

fn feed(list: &str, axis: &str) -> Vec<u8> {
    compiled(&format!(
        "meta structuralAnimation = 0.4
state rows = range(0, 60)
ScrollView{axis} {{ {list}(spacing: 0) {{ for row in rows key row {{ Rect().frame(width: 20, height: 20).background(\"#ff0000\") }} }} }}.frame(width: 100, height: 100)"
    ))
}

fn moved<'a>(
    bytes: &'a [u8],
    look: (bool, Option<&str>),
    (key, to): (i64, i64),
) -> (Shown<'a>, Option<InstanceId>) {
    let rows: Vec<_> = (0..60).map(Input::Int).collect();
    let mut page = Shown::open(bytes, Input::List(&rows), 100., 0.);
    page.page.follow_row_moves(look.0, look.1);
    page.step(&[]);
    let row = page.part(key);
    page.move_rows(None, &[(key, to)]);
    page.surface.now += 0.1;
    page.step(&[]);
    (page, row)
}

#[test]
fn a_moved_row_with_one_end_off_screen_fades() {
    let bytes = feed("List", "");
    for (step, fades, leaves, comes) in [
        ((1, 30), true, true, false),
        ((30, 1), true, false, true),
        ((5, 1), true, false, true),
        ((1, 3), true, false, false),
        ((1, 30), false, false, false),
    ] {
        let (page, row) = moved(&bytes, (fades, None), step);
        let left: Vec<_> = row
            .filter(|_| leaves)
            .map(|row| (row.0, Affine::moved(0., 0.)))
            .into_iter()
            .collect();
        assert_eq!(left.len(), usize::from(leaves));
        assert_eq!(page.leaving(), left, "{step:?} {fades}");
        assert_eq!(
            page.fading(),
            if comes { vec![step.0] } else { vec![] },
            "{step:?} {fades}"
        );
    }
}

#[test]
fn moved_rows_are_lifted_in_every_list_that_has_a_backdrop() {
    for (list, axis) in [("List", ""), ("HList", "(.horizontal)")] {
        let bytes = feed(list, axis);
        for (step, order) in [((1, 3), [0, 2, 3, 1, 4]), ((3, 1), [0, 3, 1, 2, 4])] {
            for backdrop in [None, Some("accent")] {
                let (page, _) = moved(&bytes, (false, backdrop), step);
                let mut order = order.to_vec();
                if backdrop.is_some() {
                    order.retain(|&row| row != step.0);
                    order.push(step.0);
                }
                let mut painted = page.painted();
                painted.retain(|&row| row < 5);
                assert_eq!(painted, order, "{list} {backdrop:?} {step:?}");
            }
        }
    }
}

#[test]
fn rows_that_leave_in_several_changes_before_one_frame_all_fade() {
    let rows: Vec<_> = (0..60).map(Input::Int).collect();
    let ops = |op| Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: op };
    let to = |key, to| [ListOp::Move { key: Input::Int(key), to, from: None }];
    let (first, second, third, back, in_place) = (to(6, 0), to(8, 0), to(9, 0), to(6, 6), to(20, 20));
    let new = [ListOp::Insert { at: 0, record: Input::Int(100) }];
    let gone = [ListOp::Remove { key: Input::Int(6), at: None }];
    let same = [ListOp::Update { key: Input::Int(8), record: Input::Int(8), at: None }];
    let list = r##"ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 20, height: 20).background("#ff0000") } } }.frame(width: 100, height: 100)"##;
    for lists in [1, 2] {
        let bytes = compiled(&format!("meta structuralAnimation = 0.4\nstate rows = range(0, 60)\nVStack(spacing: 0) {{ {} }}", [list; 2][..lists].join("\n")));
        for (name, changes, count) in [
            ("one", vec![ops(&first)], 1),
            ("two", vec![ops(&first), ops(&second)], 2),
            ("three", vec![ops(&first), ops(&second), ops(&third)], 3),
            ("a new row after it", vec![ops(&first), ops(&new)], 1),
            ("an update without a change after it", vec![ops(&first), ops(&same)], 1),
            ("a move to the same place after it", vec![ops(&first), ops(&in_place)], 1),
            ("there and back", vec![ops(&first), ops(&back)], 0),
            ("removed after it", vec![ops(&first), ops(&gone)], 1),
            ("another list after it", vec![ops(&first), Event::Set(SlotId(0), Input::List(&rows[..40]))], 0),
        ] {
            let mut page = Shown::open(&bytes, Input::List(&rows), 200., 100.);
            page.page.follow_row_moves(true, None);
            page.step(&[]);
            for change in changes {
                page.page.with_session(|session| session.step(&[change]).map(drop)).unwrap();
            }
            page.step(&[]);
            page.surface.now += 0.1;
            page.step(&[]);
            assert_eq!(page.leaving().len(), count, "{lists} {name}");
        }
    }
}

#[test]
fn animated_host_moves_preserve_the_anchor_and_realized_rows() {
    let bytes = compiled(
        "state rows = range(0, 60)
ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 20, height: 20) } } }",
    );
    let rows: Vec<_> = (0..60).map(Input::Int).collect();
    let mut scrolled = Shown::open(&bytes, Input::List(&rows), 100., 200.);
    scrolled.page.set_structural_animation(0.4);
    scrolled.move_rows(None, &[(12, 2)]);
    assert_eq!(scrolled.offset(), 220.);

    let mut top = Shown::open(&bytes, Input::List(&rows), 100., 0.);
    assert!(top.part(5).is_some());
    top.page.set_structural_animation(0.4);
    top.move_rows(None, &[(5, 1)]);
    assert!(top.part(5).is_some());
}
