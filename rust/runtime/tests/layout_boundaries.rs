#![forbid(unsafe_code)]

pub mod layout_support;

use layout_support::{Labels, all, bytes, frames, hosted, named, open, page, place, place_host};
use loom_runtime::{
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::{Frame, SlotId, Trust, Value},
    page::Page,
    session::{Event, Input, Session},
};

#[test]
fn maximum_lengths() {
    let frame = frames(MAXIMUM_LENGTHS_PAGE, 400.0, 230.0);
    assert_eq!(frame("capped").width, 100.0);
    for (id, x, width) in [("rest", 108.0, 292.0), ("alone", 150.0, 100.0), ("after", 30.0, 370.0)] {
        assert_eq!((frame(id).x, frame(id).width), (x, width), "{id}");
    }
    assert_eq!([frame("top").height, frame("bottom").height], [50.0, 150.0]);
}

#[test]
fn infinite_lengths() {
    for code in [WIDTH_PAGE, MAX_WIDTH_PAGE] {
        let frame = frames(code, 200.0, 300.0);
        for (id, x, y, width, height) in [
            ("row", 40.0, 0.0, 160.0, 10.0),
            ("wrapped", 40.0, 0.0, 160.0, 10.0),
            ("fitted", 0.0, 0.0, 200.0, 50.0),
            ("scrolled", 0.0, 10.0, 200.0, 40.0),
            ("anchored", 0.0, 10.0, 200.0, 40.0),
            ("column", 0.0, 170.0, 200.0, 130.0),
        ] {
            assert_eq!(frame(id), Frame { x, y, width, height }, "{id}");
        }
    }
}

#[test]
fn divider_sizes() {
    let frame = frames(DIVIDER_SIZES_PAGE, 300.0, 200.0);
    for (id, width) in [("full", 300.0), ("fixed", 40.0), ("capped", 60.0), ("half", 150.0)] {
        assert_eq!(frame(id).width, width, "{id}");
    }
    assert_eq!([frame("tall").height, frame("short").height], [44.0, 16.0]);
}

#[test]
fn upright_dividers() {
    let data = bytes(UPRIGHT_DIVIDERS_PAGE);
    let mut session = open(&data, &[], Trust::App);
    let list = session.instances().iter().find(|i| session.lazy_rows(i.identity).is_some()).unwrap().identity;
    session.step(&[Event::Rows(list, 0..1)]).unwrap();
    let mut page = page();
    place(&mut page, &session, 300.0, 200.0);
    for (id, height) in [("button", 30.0), ("strip", 40.0), ("list", 50.0)] {
        let f = named(&page, &session, id);
        assert_eq!((f.width, f.height), (1.0, height), "{id}");
    }
}

#[test]
fn minimum_lengths() {
    let frame = frames(MINIMUM_LENGTHS_PAGE, 400.0, 240.0);
    for (id, width) in [
        ("free", 100.0), ("floored", 300.0), ("first", 90.0), ("middle", 60.0),
        ("last", 150.0), ("rest", 50.0), ("wide", 350.0), ("shrunk", 50.0), ("kept", 350.0),
    ] {
        assert_eq!(frame(id).width, width, "{id}");
    }
    assert_eq!([frame("floored").x, frame("last").x], [100.0, 150.0]);
    assert_eq!([frame("top").height, frame("bottom").height], [50.0, 150.0]);
}

#[test]
fn a_row_reserves_the_spacer_minimum_before_shrinking_labels() {
    use loom_runtime::layout::{
        engine::{Layout, Measurer},
        style::LayoutStyle,
        tree::Tree,
    };

    struct Labels(u32);
    impl Measurer for Labels {
        fn text(&mut self, _: &Tree, element: u32, limit: f64) -> TextAnswer {
            let ideal: f64 = if element == self.0 { 56.0 } else { 182.0 };
            TextAnswer { size: size(ideal.min(limit), 17.0), reusable: false }
        }

        fn image(&mut self, _: &Tree, _: u32) -> Size {
            unreachable!()
        }
    }

    for rtl in [false, true] {
        let mut layout = Layout::default();
        layout.right_to_left = rtl;
        let row = layout.create(Kind::HStack, LayoutStyle { spacing: 0.0, ..Default::default() });
        let title = layout.create_default(Kind::Text);
        let gap = layout.create(Kind::Spacer, LayoutStyle { min_width: 10.0, ..Default::default() });
        let value = layout.create_default(Kind::Text);
        layout.set_children(row, &[title, gap, value]);
        for (width, space) in [(240.0, 10.0), (300.0, 62.0), (200.0, 10.0)] {
            layout.layout(&mut Labels(title), row, size(width, 40.0));
            assert_eq!(layout.n(gap).frame.width, space);
            let a = layout.n(title).frame;
            let b = layout.n(value).frame;
            assert_eq!(a.width + space + b.width, width);
            assert_eq!(if rtl { b.x } else { a.x }, 0.0);
        }
    }
}

#[test]
fn changing_minimum() {
    let data = bytes(CHANGING_MINIMUM_PAGE);
    let mut session = open(&data, &[], Trust::App);
    let mut page = page();
    for (minimum, expected) in [(None, [50.0, 150.0]), (Some(20), [100.0, 100.0]), (Some(120), [80.0, 120.0])] {
        if let Some(n) = minimum {
            session.step(&[Event::Set(SlotId(0), Input::Int(n))]).unwrap();
        }
        place(&mut page, &session, 400.0, 200.0);
        assert_eq!(["top", "bottom"].map(|id| named(&page, &session, id).height), expected);
    }
}

#[test]
fn pixel_shares() {
    let data = bytes(PIXEL_SHARES_PAGE);
    for (scale, blob, third) in [(1.0, 169.0, 117.0), (2.0, 169.5, 117.5), (3.0, 169.0 + 1.0 / 3.0, 117.0 + 2.0 / 3.0)] {
        let session = open(&data, &[], Trust::App);
        let mut page = PageLayout::default();
        page.layout.scale = scale;
        place(&mut page, &session, 345.0, 30.0);
        let frame = |id| named(&page, &session, id);
        assert!((frame("blob").x - blob).abs() <= 0.001);
        assert!((frame("lead").width - blob).abs() <= 0.001);
        assert!((frame("thirdLead").width - third).abs() <= 0.001);
        assert_eq!(frame("plainBlob").x, 169.0);
        assert_eq!(frame("blob").width, 6.0);
    }
}

#[test]
fn the_whole_rest_of_a_row_keeps_its_points_at_every_interface_scale() {
    use loom_runtime::layout::{engine::{Layout, Measurer}, style::LayoutStyle, tree::Tree};

    struct Title;
    impl Measurer for Title {
        fn text(&mut self, _: &Tree, _: u32, limit: f64) -> TextAnswer {
            TextAnswer { size: size(105.0_f64.min(limit), 17.0), reusable: false }
        }

        fn image(&mut self, _: &Tree, _: u32) -> Size {
            unreachable!()
        }
    }

    let filling = || LayoutStyle { spacing: 0.0, width: f64::INFINITY, ..Default::default() };
    for factor in [0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] {
        for backing in [1.0, 2.0] {
            for rtl in [false, true] {
                let mut layout = Layout::default();
                (layout.scale, layout.interface_scale, layout.right_to_left) = (backing * factor, factor, rtl);
                let root = layout.create(Kind::HStack, filling());
                let row = layout.create(Kind::HStack, filling());
                let icon = layout.create(Kind::Rect, LayoutStyle { width: 24.0, height: 18.0, ..Default::default() });
                let title = layout.create_default(Kind::Text);
                let rest = layout.create(Kind::Spacer, LayoutStyle::default());
                layout.set_children(row, &[icon, title, rest]);
                layout.set_children(root, &[row]);
                layout.layout(&mut Title, root, size(129.0, 26.0));
                assert_eq!([row, title].map(|e| layout.n(e).frame.width), [129.0, 105.0], "{factor} {backing} {rtl}");
                layout.layout(&mut Title, root, size(128.0, 26.0));
                assert_eq!([row, title].map(|e| layout.n(e).frame.width), [128.0, 104.0], "{factor} {backing} {rtl}");
            }
        }
    }
}

#[test]
fn equal_shares_stay_on_device_pixels_at_an_interface_scale() {
    use loom_runtime::layout::{engine::{Layout, Measurer}, style::LayoutStyle, tree::Tree};

    struct Empty;
    impl Measurer for Empty {
        fn text(&mut self, _: &Tree, _: u32, _: f64) -> TextAnswer {
            unreachable!()
        }

        fn image(&mut self, _: &Tree, _: u32) -> Size {
            unreachable!()
        }
    }

    let filling = || LayoutStyle { spacing: 0.0, width: f64::INFINITY, height: 10.0, ..Default::default() };
    for (factor, width) in [(1.0, 145.0), (1.25, 144.8), (1.5, 145.0 + 1.0 / 3.0)] {
        let mut layout = Layout::default();
        (layout.scale, layout.interface_scale) = (factor, factor);
        let root = layout.create(Kind::HStack, filling());
        let parts = [(); 3].map(|_| layout.create(Kind::Rect, filling()));
        layout.set_children(root, &parts);
        layout.layout(&mut Empty, root, size(width, 10.0));
        let frames = parts.map(|e| layout.n(e).frame);
        for frame in frames {
            assert!((frame.x * factor - (frame.x * factor).round()).abs() < 1e-9, "{factor} {frame:?}");
        }
        assert!((frames[2].x + frames[2].width - width).abs() < 1e-9, "{factor} {frames:?}");
    }
}

#[test]
fn first_baseline() {
    let data = bytes(FIRST_BASELINE_PAGE);
    let mut session = open(&data, &[], Trust::App);
    let mut page = page();
    place(&mut page, &session, 320.0, 200.0);
    let change = (SlotId(0), Input::Text("ab!"));
    session.step(&[Event::Set(change.0, change.1)]).unwrap();
    place(&mut page, &session, 320.0, 200.0);
    let fresh = open(&data, &[change], Trust::App);
    let mut cold = layout_support::page();
    place(&mut cold, &fresh, 320.0, 200.0);
    assert_eq!(all(&page, &session), all(&cold, &fresh));
}

#[test]
fn changing_text() {
    let data = bytes(CHANGING_TEXT_PAGE);
    let mut session = open(&data, &[], Trust::App);
    let mut page = page();
    place(&mut page, &session, 200.0, 400.0);
    let count = session.instances().len();
    let texts = |p: &PageLayout| {
        (0..count).map(|i| p.layout.n(p.element(i).unwrap()))
            .filter(|n| n.kind == Kind::Text).map(|n| n.frame).collect::<Vec<_>>()
    };
    let below = texts(&page)[2];
    for (i, value) in ["1234", "12", "1234", "12", "4321"].into_iter().enumerate() {
        session.step(&[Event::Set(SlotId(0), Input::Text(value))]).unwrap();
        place(&mut page, &session, 200.0, 400.0);
        let frames = texts(&page);
        if i == 0 || i == 4 {
            assert_eq!(frames[1].width, 28.0);
        }
        assert_eq!(frames[1].x + frames[1].width, 200.0);
        assert_eq!(frames[2], below);
    }
}

fn update(session: &mut Session<'_>, changes: &[(u32, Input<'_>)]) -> bool {
    let before = session.revision();
    for &(slot, value) in changes {
        session.step(&[Event::Set(SlotId(slot), value)]).unwrap();
    }
    session.revision() != before
        && session
            .host_changes(Some(before))
            .is_none_or(|(changed, paint_only)| !paint_only && !changed.is_empty())
}

fn stack(data: &[u8], width: f64) -> (Session<'_>, PageLayout) {
    let session = open(data, &[], Trust::Untrusted);
    session.host_changes(None);
    let mut page = page();
    place(&mut page, &session, width, 100.0);
    (session, page)
}

fn children(page: &PageLayout, parent: u32) -> Vec<Frame> {
    page.layout.children(parent).iter().map(|&e| page.layout.n(e).frame).collect()
}

fn row(page: &PageLayout) -> Vec<Frame> {
    children(page, page.layout.children(page.root())[0])
}

#[test]
fn self_alignment() {
    let data = bytes(SELF_ALIGNMENT_PAGE);
    let (mut session, mut page) = stack(&data, 200.0);
    assert_eq!(children(&page, page.root())[0].x, 0.0);
    for (edge, x, width) in
        [("trailing", 180.0, 20.0), ("stretch", 0.0, 200.0), ("center", 90.0, 20.0), ("leading", 0.0, 20.0)]
    {
        assert!(update(&mut session, &[(0, Input::Text(edge))]));
        place(&mut page, &session, 200.0, 100.0);
        let child = children(&page, page.root())[0];
        assert_eq!((child.x, child.width), (x, width), "{edge}");
    }
}

fn heights(page: &PageLayout) -> Vec<f64> {
    children(page, page.root()).iter().map(|f| f.height).collect()
}

#[test]
fn a_weighted_share_on_a_whole_point_does_not_lose_a_point() {
    let data = bytes(WEIGHTED_SPACE_PAGE);
    for (weight, first) in [(0.2899, 28.0), (0.29, 29.0), (0.2901, 29.0)] {
        let session = open(&data, &[(SlotId(0), Input::Double(weight))], Trust::App);
        let mut page = page();
        place(&mut page, &session, 200.0, 129.0);
        assert_eq!(heights(&page), [first, 129.0 - first], "{weight}");
    }
}

#[test]
fn weighted_space() {
    let data = bytes(WEIGHTED_SPACE_PAGE);
    let (mut session, mut page) = stack(&data, 200.0);
    assert_eq!(heights(&page), [50.0, 50.0]);
    for (weight, height) in [(3, 75.0), (0, 10.0), (1, 50.0)] {
        assert!(update(&mut session, &[(0, Input::Int(weight))]));
        place(&mut page, &session, 200.0, 100.0);
        assert_eq!(heights(&page), [height, 100.0 - height]);
        assert_eq!(children(&page, page.root())[1].y, height);
    }
}

fn dimensions(f: Frame) -> (f64, f64) {
    (f.width, f.height)
}

#[test]
fn fill_limits() {
    let data = bytes(FILL_LIMITS_PAGE);
    let (mut session, mut page) = stack(&data, 200.0);
    assert_eq!(dimensions(children(&page, page.root())[0]), (20.0, 10.0));
    for (fill, size) in [(true, (200.0, 50.0)), (false, (20.0, 10.0))] {
        assert!(update(&mut session, &[(0, Input::Bool(fill))]));
        place(&mut page, &session, 200.0, 100.0);
        let frames = children(&page, page.root());
        assert_eq!(dimensions(frames[0]), size);
        assert_eq!(frames.last().unwrap().y, size.1);
    }
}

#[test]
fn infinite_edits() {
    for code in [INFINITE_EDITS0_PAGE, INFINITE_EDITS1_PAGE] {
        let data = bytes(code);
        let (mut session, mut page) = stack(&data, 200.0);
        assert_eq!(dimensions(named(&page, &session, "child")), (20.0, 17.0));
        for (fill, most, expected) in [
            (true, Input::Null, (200.0, 50.0)),
            (true, Input::Int(30), (200.0, 30.0)),
            (false, Input::Null, (20.0, 17.0)),
            (true, Input::Null, (200.0, 50.0)),
        ] {
            assert!(update(&mut session, &[(0, Input::Bool(fill)), (1, most)]));
            place(&mut page, &session, 200.0, 100.0);
            assert_eq!(dimensions(named(&page, &session, "child")), expected);
        }
    }
}

#[test]
fn natural_alignment() {
    let data = bytes(NATURAL_ALIGNMENT_PAGE);
    let (mut session, mut page) = stack(&data, 200.0);
    assert_eq!(row(&page)[0].y, 0.0);
    assert!(update(&mut session, &[(0, Input::Text("bottom"))]));
    place(&mut page, &session, 200.0, 100.0);
    assert_eq!(row(&page)[0].y, 33.0);
}

#[test]
fn cleared_spacer() {
    let data = bytes(CLEARED_SPACER_PAGE);
    let (mut session, mut page) = stack(&data, 200.0);
    assert_eq!(heights(&page), [0.0, 100.0]);
    assert!(update(&mut session, &[(0, Input::Null)]));
    place(&mut page, &session, 200.0, 100.0);
    assert_eq!(heights(&page), [50.0, 50.0]);
}

fn widths(page: &PageLayout) -> Vec<f64> {
    row(page).iter().map(|f| f.width).collect()
}

#[test]
fn text_priority() {
    let data = bytes(TEXT_PRIORITY_PAGE);
    let (mut session, mut page) = stack(&data, 50.0);
    assert_eq!(widths(&page), [35.0, 15.0]);
    assert!(update(&mut session, &[(0, Input::Int(-1))]));
    place(&mut page, &session, 50.0, 100.0);
    assert_eq!(widths(&page), [15.0, 35.0]);
}

#[test]
fn equal_priorities() {
    let data = bytes(EQUAL_PRIORITIES_PAGE);
    let (mut session, mut page) = stack(&data, 330.0);
    assert_eq!(widths(&page), [110.0; 3]);
    for (names, detail) in [(0, -1), (1, 0)] {
        assert!(update(&mut session, &[(0, Input::Int(names)), (1, Input::Int(detail))]));
        for (width, expected) in
            [(420.0, [140.0; 3]), (330.0, [140.0, 140.0, 50.0]), (200.0, [100.0, 100.0, 0.0])]
        {
            place(&mut page, &session, width, 100.0);
            assert_eq!(widths(&page), expected, "{names} over {detail} in {width}");
        }
    }
}

fn placed(page: &PageLayout, session: &Session<'_>) -> Vec<Frame> {
    (1..session.instances().len())
        .map(|i| page.element(i).unwrap())
        .filter(|&e| !page.is_hidden(e) && !page.layout.n(e).kind.transparent())
        .map(|e| page.layout.n(e).frame)
        .collect()
}

fn compare_updates(code: &str, width: f64, steps: i64, choices: u64) {
    let data = bytes(code);
    let mut session = open(&data, &[], Trust::Untrusted);
    session.host_changes(None);
    let mut live = page();
    place(&mut live, &session, width, 900.0);
    let mut seed = 6690_u64;
    let mut draw = |bound| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) % bound
    };
    for step in 0..steps {
        let chosen = draw(choices) as usize + 1;
        let change = match session.state().get(chosen) {
            Some(Value::Bool(b)) => (chosen as u32, Input::Bool(!b)),
            Some(Value::Int(_)) => (chosen as u32, Input::Int(3 + draw(5) as i64)),
            _ => (0, Input::Int(draw(1000) as i64)),
        };
        let edits = [change, (0, Input::Int(step))];
        let count = if session.state().len() == 4 && step % 5 == 0 { 2 } else { 1 };
        if update(&mut session, &edits[..count]) {
            place(&mut live, &session, width, 900.0);
        }
        let state: Vec<_> = session
            .state()
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let input = match *v {
                    Value::Int(n) => Input::Int(n),
                    Value::Bool(b) => Input::Bool(b),
                    _ => panic!("unexpected state {v:?}"),
                };
                (SlotId(i as u32), input)
            })
            .collect();
        let fresh = open(&data, &state, Trust::Untrusted);
        let mut cold = page();
        place(&mut cold, &fresh, width, 900.0);
        assert_eq!(placed(&live, &session), placed(&cold, &fresh), "step {step}");
    }
}

#[test]
fn a_batch_of_dirty_labels_keeps_the_cold_layout() {
    let mut batched = false;
    for code in [MIXED_BOUNDARIES_PAGE, NESTED_TEXT_PAGE, NESTED_BADGES_PAGE] {
        let data = bytes(code);
        let session = open(&data, &[], Trust::Untrusted);
        let mut live = page();
        place(&mut live, &session, 220.0, 900.0);
        let before = placed(&live, &session);
        let labels: Vec<_> = (0..session.instances().len())
            .filter_map(|i| live.element(i))
            .filter(|&e| live.layout.n(e).kind == Kind::Text && !live.is_hidden(e))
            .collect();
        live.layout.tree.begin_marks();
        for &e in labels.iter().rev() {
            live.layout.tree.mark(e, true, loom_runtime::layout::tree::ParentChange::None);
        }
        batched |= live.layout.tree.boundaries.len() > 1;
        place(&mut live, &session, 220.0, 900.0);
        assert!(live.layout.tree.boundaries.is_empty());
        assert_eq!(placed(&live, &session), before);
    }
    assert!(batched);
}

#[test]
fn mixed_boundaries() {
    compare_updates(MIXED_BOUNDARIES_PAGE, 220.0, 300, 8);
}

#[test]
fn nested_text() {
    compare_updates(NESTED_TEXT_PAGE, 180.0, 400, 6);
}

#[test]
fn nested_badges() {
    compare_updates(NESTED_BADGES_PAGE, 180.0, 400, 8);
}

fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}

fn probe(page: &mut Page<'_>, index: usize, width: f64, height: f64) -> (Size, Size) {
    page.prepare_host_rows().unwrap();
    let child = page.session().instances().iter().filter(|i| i.parent == Some(0)).nth(index).unwrap();
    let (answer, _, proposal, _) =
        page.host_element(&mut Labels, Some(child.identity), size(width, height), None, false).unwrap();
    (answer, proposal)
}

fn measures(page: &Page<'_>) -> usize {
    page.snapshot().unwrap().layout.layout.measure_count
}

#[test]
fn text_proposal() {
    let mut page = hosted(&bytes(TEXT_PROPOSAL_PAGE), &[], Trust::Untrusted);
    let first = probe(&mut page, 0, 200.0, f64::INFINITY).0;
    let before = measures(&page);
    for height in [17.0, 400.0] {
        assert_eq!(probe(&mut page, 0, 200.0, height).0, first);
    }
    assert_eq!(measures(&page), before);
    probe(&mut page, 1, 200.0, f64::INFINITY);
    let before = measures(&page);
    assert_eq!(probe(&mut page, 1, 200.0, 400.0).0.height, 400.0);
    assert_eq!(measures(&page), before + 1);
}

#[test]
fn fixed_proposal() {
    let mut page = hosted(&bytes(FIXED_PROPOSAL_PAGE), &[], Trust::Untrusted);
    let bar = probe(&mut page, 0, 200.0, f64::INFINITY).0;
    let stack = probe(&mut page, 1, 200.0, f64::INFINITY).0;
    let before = measures(&page);
    assert_eq!(probe(&mut page, 0, 200.0, 3.0).0, bar);
    assert_eq!(probe(&mut page, 1, 200.0, 20.0).0, stack);
    assert_eq!(measures(&page), before);
    assert_eq!(probe(&mut page, 0, 150.0, 3.0).0.width, 150.0);
    assert_eq!(measures(&page), before + 1);
    probe(&mut page, 2, 200.0, f64::INFINITY);
    probe(&mut page, 3, 200.0, f64::INFINITY);
    let before = measures(&page);
    probe(&mut page, 2, 200.0, 40.0);
    assert_eq!(probe(&mut page, 3, 200.0, 40.0).0.height, 40.0);
    assert_eq!(measures(&page), before + 2);
    let mut fresh = hosted(&bytes(FIXED_PROPOSAL_PAGE), &[], Trust::Untrusted);
    let layout = |p: &mut Page<'_>| {
        place_host(p, &mut Labels, size(200.0, 300.0));
        let s = p.snapshot().unwrap();
        all(s.layout, s.session)
    };
    assert_eq!(layout(&mut page), layout(&mut fresh));
}

#[test]
fn intrinsic_stack() {
    let mut page = hosted(&bytes(INTRINSIC_STACK_PAGE), &[], Trust::Untrusted);
    let inf = f64::INFINITY;
    let natural = probe(&mut page, 0, inf, inf).0;
    assert_eq!(natural, size(46.0, 20.0));
    let before = measures(&page);
    assert_eq!(probe(&mut page, 0, 46.0, 30.0).0, natural);
    let (answer, proposal) = probe(&mut page, 0, 300.0, 5.0);
    assert_eq!(answer, natural);
    assert_eq!(measures(&page), before);
    assert_eq!(proposal.width, inf);
    let (answer, proposal) = probe(&mut page, 0, 30.0, inf);
    assert_eq!((answer.width, proposal.width), (30.0, 30.0));
    for (index, height, expected) in [(1, 40.0, size(100.0, 40.0)), (2, inf, size(42.0, 17.0))] {
        probe(&mut page, index, inf, inf);
        let before = measures(&page);
        let (answer, proposal) = probe(&mut page, index, 100.0, height);
        assert_eq!(answer, expected);
        assert!(measures(&page) > before);
        if index == 2 {
            assert_eq!(proposal.width, 100.0);
        }
    }
}

#[derive(Default)]
struct Images {
    asked: bool,
}

impl TextHost for Images {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: size(7.0, 17.0), reusable: true }
    }

    fn image(&mut self, name: &str) -> Size {
        assert_eq!(name, "a");
        self.asked = true;
        size(500.0, 400.0)
    }
}

fn image_frames<const N: usize>(code: &str, asked: bool, edits: &[bool], ids: [&str; N]) -> [Frame; N] {
    let data = bytes(code);
    let mut session = open(&data, &[], Trust::Untrusted);
    let mut page = page();
    let mut host = Images::default();
    let viewport = size(900.0, 900.0);
    page.layout(&session, &mut host, viewport).unwrap();
    assert_eq!(host.asked, asked);
    for &fixed in edits {
        session.step(&[Event::Set(SlotId(0), Input::Bool(fixed))]).unwrap();
        page.layout(&session, &mut host, viewport).unwrap();
        if !fixed {
            assert!(host.asked);
        }
    }
    ids.map(|id| named(&page, &session, id))
}

#[test]
fn padded_image() {
    let [outer, image, label] = image_frames(PADDED_IMAGE_PAGE, false, &[], ["box", "image", "label"]);
    assert_eq!(dimensions(outer), (120.0, 80.0));
    assert_eq!(image, Frame { x: 10.0, y: 10.0, width: 100.0, height: 60.0 });
    assert_eq!(label, Frame { x: 103.0, y: 53.0, width: 7.0, height: 17.0 });
}

#[test]
fn sized_images() {
    for (cases, width, height) in [
        ([SIZED0_0_PAGE, SIZED0_1_PAGE, SIZED0_2_PAGE], 450.0, 80.0),
        ([SIZED1_0_PAGE, SIZED1_1_PAGE, SIZED1_2_PAGE], 120.0, 450.0),
        ([SIZED2_0_PAGE, SIZED2_1_PAGE, SIZED2_2_PAGE], 450.0, 300.0),
        ([SIZED3_0_PAGE, SIZED3_1_PAGE, SIZED3_2_PAGE], 120.0, 80.0),
        ([SIZED4_0_PAGE, SIZED4_1_PAGE, SIZED4_2_PAGE], 120.0, 80.0),
    ] {
        for code in cases {
            let [outer, image] = image_frames(code, false, &[], ["box", "image"]);
            assert_eq!(dimensions(outer), (width, height));
            assert_eq!(image, Frame { x: 0.0, y: 0.0, width, height });
        }
    }
}

#[test]
fn natural_images() {
    for (code, id, expected) in [
        (NATURAL0_PAGE, "image", (500.0, 400.0)),
        (NATURAL1_PAGE, "image", (120.0, 400.0)),
        (NATURAL2_PAGE, "box", (120.0, 400.0)),
        (NATURAL4_PAGE, "image", (500.0, 400.0)),
        (NATURAL5_PAGE, "image", (500.0, 80.0)),
        (NATURAL6_PAGE, "image", (120.0, 400.0)),
        (NATURAL7_PAGE, "image", (120.0, 400.0)),
        (NATURAL8_PAGE, "image", (500.0, 80.0)),
        (NATURAL9_PAGE, "image", (150.0, 80.0)),
        (NATURAL10_PAGE, "image", (120.0, 400.0)),
        (NATURAL11_PAGE, "image", (120.0, 450.0)),
        (NATURAL12_PAGE, "image", (120.0, 400.0)),
    ] {
        assert_eq!(dimensions(image_frames(code, true, &[], [id])[0]), expected);
    }
    let [margin] = image_frames(NATURAL3_PAGE, true, &[], ["image"]);
    assert_eq!(margin, Frame { x: 5.0, y: 5.0, width: 110.0, height: 70.0 });
}

#[test]
fn changing_constraints() {
    let [image] = image_frames(CHANGING_CONSTRAINTS_PAGE, false, &[], ["image"]);
    assert_eq!(image, Frame { x: 0.0, y: 0.0, width: 120.0, height: 80.0 });
    let [resized] = image_frames(CHANGING_CONSTRAINTS_PAGE, false, &[false], ["image"]);
    assert_eq!(dimensions(resized), (300.0, 200.0));
}

#[test]
fn changing_boxes() {
    for (fixed, natural) in [
        (BOX0_TRUE_PAGE, BOX0_FALSE_PAGE),
        (BOX1_TRUE_PAGE, BOX1_FALSE_PAGE),
        (BOX2_TRUE_PAGE, BOX2_FALSE_PAGE),
    ] {
        let ids = ["box", "image"];
        let initial = image_frames(fixed, false, &[], ids);
        let loose = image_frames(natural, true, &[], ids);
        assert_ne!(initial, loose);
        assert_eq!(image_frames(fixed, false, &[false], ids), loose);
        assert_eq!(image_frames(fixed, false, &[false, true], ids), initial);
    }
}

const SELF_ALIGNMENT_PAGE: &str = concat!(
    "4c4f4f4d040003000465646765076c656164696e670001010502000101010000021100030a0003280b0003146f010000",
    "000002010003000200050201000100000700",
);

const WEIGHTED_SPACE_PAGE: &str = concat!(
    "4c4f4f4d04000200067765696768740001010302000101010000031100030a0003280b000314100100001100030a0003",
    "280b0003141000030200000001010003000200010200000700",
);

const FILL_LIMITS_PAGE: &str = concat!(
    "4c4f4f4d040004000466696c6c08696e66696e697479076c656164696e67000101010002050100080400050207050003",
    "280501000804000502070500031400031100040a0003280b0003140d01000f0101000500000000000201000300020005",
    "030200010200000700",
);

const INFINITE_EDITS0_PAGE: &str = concat!(
    "4c4f4f4d040007000466696c6c046d6f737408696e66696e6974790178056368696c64076c656164696e670002010102",
    "00000305010008040005030705000328050100080400050307050003220101010003030005000005040a01000b01010f",
    "01023000050500110001100003020000000201000300020005060200010200000700",
);

const INFINITE_EDITS1_PAGE: &str = concat!(
    "4c4f4f4d040007000466696c6c046d6f737408696e66696e6974790178056368696c64076c656164696e670002010102",
    "00000305010008040005030705000328050100080400050307050003220101010004030005000005040a01000b01010f",
    "010230000505001b00000100110001100003020000000201000300020005060201020300000700",
);

const NATURAL_ALIGNMENT_PAGE: &str = concat!(
    "4c4f4f4d04000400046564676503746f7003726f77000101050200010101000003030002000005036f0100000100010b",
    "000364010000000001010200000700",
);

const CLEARED_SPACER_PAGE: &str = concat!(
    "4c4f4f4d04000200097265717565737465640001010300000101010000030500010b0100000500000000000101000300",
    "0200010200000700",
);

const TEXT_PRIORITY_PAGE: &str = concat!(
    "4c4f4f4d040004000472616e6b056669727374056f746865720001010302000101010000040300020000050239010000",
    "03000100000503000100010100030002000100000001020300000700",
);

const EQUAL_PRIORITIES_PAGE: &str = concat!(
    "4c4f4f4d04000600056e616d65730664657461696c147477656e7479206c657474657273206669727374147477656e74",
    "79206c657474657273206f74686572147477656e7479206c6574746572732062656c6f77000201030002030000020101",
    "000101010005030002000005033901000003000200000504390100000300020000050539010100010001010003000300",
    "010200000001030400000700",
);

const MIXED_BOUNDARIES_PAGE: &str = concat!(
    "4c4f4f4d0a001200047469636b0477696465046869646505636f756e74036162210361626302782102787904726f7720",
    "372077696465207769646520776964652077696465207769646520776964652077696465207769646520776964652077",
    "6964652077696465016101730120057461696c20056c6162656c0d6669727374426173656c696e65076c656164696e67",
    "0000040103000201030104030c000c090100000308060400030206050808000505070900050609010000030606040003",
    "02060508080005070709000508020103090f01010201100200010000030c060406050101060b080d000509020000050a",
    "0a03071000050902000a0204010000030e06040a01050102120b05020000030406050502000003040604000300060505",
    "00050b010000031406040a0205010000030a060400031406020900050c020000050d01000200000304060006040a0405",
    "00050e010000031606040a0200150300010001000003000100010100000001010003020200010300010000050f000100",
    "020100030802000510020203030001000104000300020001052901060013000001060f00012601070107030001000108",
    "00050000001100020a01090b000306000100010100030403090a0b000004010003020200051104000308050003040305",
    "080c100002270102280103010d03000100010a0010000227000603030003020304280103010f00000001100c00010b00",
    "0364011103000100010b000000010100030804040e1213140000070000",
);

const NESTED_TEXT_PAGE: &str = concat!(
    "4c4f4f4d0a000c00047469636b066e6172726f77016e01212961206c6f6e67206c6162656c2074686174206861732074",
    "6f20736872696e6b20616e6420777261702002207302622102626201780d6669727374426173656c696e65047461696c",
    "000002010300020100080102010300050302000a021201000003080604020000030806040605080e01000003c8010604",
    "0005040a020712010000031406040a0105020000030606040003000605110101120b0502000003040605080c00050501",
    "0000030606040a020711010000031406040005060a020601000200060000030e06040a01090100000304060400030006",
    "050808000507070900050804010000031406040a010013030001000101000300010001020013000001010f0001260103",
    "01020500000003000100010400030001000105000300010000050900010001010003040206070100030100030c040003",
    "08050003040500030405081000022700060803000302030403060308030a030c030e2801000109030001000106000300",
    "0100010700010002010003080200050a020b0c030001000107000300010000050b00010000020e0f0000000110000001",
    "01000304030a0d11120000070000",
);

const NESTED_BADGES_PAGE: &str = concat!(
    "4c4f4f4d0a000d00047469636b066e6172726f7704776964650b20626164676520776964653661206c6f6e6720636f6e",
    "74616374206e616d6520746861742077696c6c206e65656420746f20736872696e6b20616e6420777261702008436f6e",
    "746163742002787801781d20616e642061206c6f74206d6f726520776f72647320746f20777261700b746f7054726169",
    "6c696e6703726564047461696c000003010300020103010008010201120102120b0502000003060605080c01000003c8",
    "0106040005040a02071201000200060000031406040a010f0101120b07020000030406040003000605080c0005050200",
    "0a02070f00050602000a0208010000030606020200060000031406040a0104010000030e06040a0109010000030a0604",
    "000300060508080005070709000508050200000308060400030006050c01010808010000031406040005090a02070c01",
    "0000031406040a0100161200020a00033c0b00033c0003000200010104000304000200010200050a0200010300010001",
    "0200050000001100011100050b0003000100010300020000020506030001000104001200020a0003100b000310000200",
    "000208090300010001050002000104000306020a0b130000010c0f0001260106010d0100030100030c04000308050003",
    "0405020304070e1000022700060a03000302030403060308030a030c030e03100312280100010f030001000107000200",
    "0001110300010000050c0001000002121300000101000304021014150000070000",
);

const TEXT_PROPOSAL_PAGE: &str = concat!(
    "4c4f4f4d04000400096672656520746578740974616c6c207465787408696e66696e6974790000000000030300010000",
    "050100030002000005020f000503000000000200010200000700",
);

const FIXED_PROPOSAL_PAGE: &str = concat!(
    "4c4f4f4d04000300056c6162656c076c656164696e670000000000071100010b000306001100020a0003500b00030600",
    "0300010000050100020002020005020b0003280201021100020b00030664000308001100000000000004000304050600",
    "000700",
);

const INTRINSIC_STACK_PAGE: &str = concat!(
    "4c4f4f4d040004000661626364656603726564036162630000000000091200020a0003280b0003280003000200000501",
    "04000304000200000200011100011100050200030001000005030002000002030403000100000501000200010d000390",
    "030106000000030205070800000700",
);

const PADDED_IMAGE_PAGE: &str = concat!(
    "4c4f4f4d04000900016108696e66696e69747905696d6167650178056c6162656c0e626f74746f6d547261696c696e67",
    "03626f78076c656164696e670000000000040400041d0005010d0005020f000502300005030003000200000504300005",
    "050002000502000506030003140a0003f0010b0003a00130000507020001000002010003000200050801020300000700",
);

const SIZED0_0_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000404",
    "00041d0005010d0005020f00050230000503000200030a0005040b0003a0013000050501000200020d0005020f000502",
    "0101000002010003000200050601020300000700",
);

const SIZED0_1_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000611",
    "0000000400041d0005010d0005020f00050230000503000200020d0005020f0005020200010200030a0005040b0003a0",
    "013000050501020200020d0005020f0005020103000002010003000200050601040500000700",
);

const SIZED0_2_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000604",
    "00041d0005010d0005020f00050230000503000200020d0005020f00050201000200020d0005020f0005020101020003",
    "0a0005040b0003a0013000050501020200020d0005020f0005020103000002010003000200050601040500000700",
);

const SIZED1_0_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000404",
    "00041d0005010d0005020f00050230000503000200030a0003f0010b0005043000050501000200020d0005020f000502",
    "0101000002010003000200050601020300000700",
);

const SIZED1_1_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000611",
    "0000000400041d0005010d0005020f00050230000503000200020d0005020f0005020200010200030a0003f0010b0005",
    "043000050501020200020d0005020f0005020103000002010003000200050601040500000700",
);

const SIZED1_2_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000604",
    "00041d0005010d0005020f00050230000503000200020d0005020f00050201000200020d0005020f0005020101020003",
    "0a0003f0010b0005043000050501020200020d0005020f0005020103000002010003000200050601040500000700",
);

const SIZED2_0_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000404",
    "00041d0005010d0005020f00050230000503000200030a000504340004000000000000f83f3000050501000200020d00",
    "05020f0005020101000002010003000200050601020300000700",
);

const SIZED2_1_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000611",
    "0000000400041d0005010d0005020f00050230000503000200020d0005020f0005020200010200030a00050434000400",
    "0000000000f83f3000050501020200020d0005020f0005020103000002010003000200050601040500000700",
);

const SIZED2_2_PAGE: &str = concat!(
    "4c4f4f4d04000700016108696e66696e69747905696d6167650335302503626f78076c656164696e6700000000000604",
    "00041d0005010d0005020f00050230000503000200020d0005020f00050201000200020d0005020f0005020101020003",
    "0a000504340004000000000000f83f3000050501020200020d0005020f00050201030000020100030002000506010405",
    "00000700",
);

const SIZED3_0_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200030a0003f001340004000000000000f83f3000050401000200020d0005020f",
    "0005020101000002010003000200050501020300000700",
);

const SIZED3_1_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000061100000004",
    "00041d0005010d0005020f00050230000503000200020d0005020f0005020200010200030a0003f00134000400000000",
    "0000f83f3000050401020200020d0005020f0005020103000002010003000200050501040500000700",
);

const SIZED3_2_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000060400041d00",
    "05010d0005020f00050230000503000200020d0005020f00050201000200020d0005020f00050201010200030a0003f0",
    "01340004000000000000f83f3000050401020200020d0005020f00050201030000020100030002000505010405000007",
    "00",
);

const SIZED4_0_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200040a0003f0010b0003a0016400030a3000050401000200020d0005020f0005",
    "020101000002010003000200050501020300000700",
);

const SIZED4_1_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000061100000004",
    "00041d0005010d0005020f00050230000503000200020d0005020f0005020200010200040a0003f0010b0003a0016400",
    "030a3000050401020200020d0005020f0005020103000002010003000200050501040500000700",
);

const SIZED4_2_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000060400041d00",
    "05010d0005020f00050230000503000200020d0005020f00050201000200020d0005020f00050201010200040a0003f0",
    "010b0003a0016400030a3000050401020200020d0005020f0005020103000002010003000200050501040500000700",
);

const NATURAL0_PAGE: &str = concat!(
    "4c4f4f4d04000500016105696d61676503626f78076c656164696e670000000000030400021d00050130000502000200",
    "030a0003f0010b0003a001300005030100000002010003000200050401010200000700",
);

const NATURAL1_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000030400031d00",
    "05010d00050230000503000200030a0003f0010b0003a001300005040100000002010003000200050501010200000700",
);

const NATURAL2_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000030400041d00",
    "05010d0005020f00050230000503000200020a0003f001300005040100000002010003000200050501010200000700",
);

const NATURAL4_PAGE: &str = concat!(
    "4c4f4f4d04000500016108696e66696e69747905696d616765076c656164696e670000000000040400041d0005010d00",
    "05020f000502300005030002000001000200020a0003f0010b0003a00101010000020100030002000504010203000007",
    "00",
);

const NATURAL5_PAGE: &str = concat!(
    "4c4f4f4d04000500016108696e66696e69747905696d616765076c656164696e670000000000040400041d0005010d00",
    "05020f00050230000503000100020d0005020f00050201000200020a0003f0010b0003a0010101000002010003000200",
    "050401020300000700",
);

const NATURAL6_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503353025076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200020a0003f0010b00050401000c000001010000020100030002000505010203",
    "00000700",
);

const NATURAL7_PAGE: &str = concat!(
    "4c4f4f4d04000500016108696e66696e69747905696d616765076c656164696e670000000000040400041d0005010d00",
    "05020f00050230000503000200030a0003f0010b0005023400030201000c000001010000020100030002000504010203",
    "00000700",
);

const NATURAL8_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503353025076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200020a0005040b0003a00101001e000001010000020100030002000505010203",
    "00000700",
);

const NATURAL9_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503353025076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200030a0005040b0003a0010d0003ac0201001e00000101000002010003000200",
    "050501020300000700",
);

const NATURAL10_PAGE: &str = concat!(
    "4c4f4f4d04000500016108696e66696e69747905696d616765076c656164696e670000000000030400041d0005010d00",
    "05020f00050230000503000200020d0003f001340003020100000002010003000200050401010200000700",
);

const NATURAL11_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503353025076c656164696e670000000000040400041d00",
    "05010d0005020f00050230000503000200030a0003f0010b0005040f0003840701000c00000101000002010003000200",
    "050501020300000700",
);

const NATURAL12_PAGE: &str = concat!(
    "4c4f4f4d04000500016108696e66696e69747905696d616765076c656164696e670000000000030400041d0005010d00",
    "05020f00050230000503000200020a0003f001340003000100000002010003000200050401010200000700",
);

const NATURAL3_PAGE: &str = concat!(
    "4c4f4f4d04000600016108696e66696e69747905696d61676503626f78076c656164696e670000000000030400051d00",
    "05010d0005020f0005026400030a30000503000200030a0003f0010b0003a00130000504010000000201000300020005",
    "0501010200000700",
);

const CHANGING_CONSTRAINTS_PAGE: &str = concat!(
    "4c4f4f4d0400070005666978656408696e66696e697479016105696d61676503626f78076c656164696e670001010200",
    "02050100080400050207050003d804050100080400050207050003900300030400041d0005030d01000f010130000504",
    "000200030a0003f0010b0003a001300005050100000002010003000200050601010200000700",
);

const BOX0_TRUE_PAGE: &str = concat!(
    "4c4f4f4d04000700056669786564016108696e66696e69747905696d61676503626f78076c656164696e670001010200",
    "0105010008040003f0010705000000040400041d0005020d0005030f00050330000504000200020d0005030f00050301",
    "000200030a01000b0003a001300005050101000002010003000200050601020300000700",
);

const BOX0_FALSE_PAGE: &str = concat!(
    "4c4f4f4d04000700056669786564016108696e66696e69747905696d61676503626f78076c656164696e670001010100",
    "0105010008040003f0010705000000040400041d0005020d0005030f00050330000504000200020d0005030f00050301",
    "000200030a01000b0003a001300005050101000002010003000200050601020300000700",
);

const BOX1_TRUE_PAGE: &str = concat!(
    "4c4f4f4d04000700056669786564016108696e66696e69747905696d61676503626f78076c656164696e670001010200",
    "0105010008040004000000000000f83f0705000000040400041d0005020d0005030f00050330000504000200020d0005",
    "030f00050301000200030a0003f001340100300005050101000002010003000200050601020300000700",
);

const BOX1_FALSE_PAGE: &str = concat!(
    "4c4f4f4d04000700056669786564016108696e66696e69747905696d61676503626f78076c656164696e670001010100",
    "0105010008040004000000000000f83f0705000000040400041d0005020d0005030f00050330000504000200020d0005",
    "030f00050301000200030a0003f001340100300005050101000002010003000200050601020300000700",
);

const BOX2_TRUE_PAGE: &str = concat!(
    "4c4f4f4d0400080005666978656403353025016108696e66696e69747905696d61676503626f78076c656164696e6700",
    "010102000105010008040005020705000000040400041d0005030d0005040f00050430000505000200020d0005040f00",
    "050401000200030a0003f0010b0100300005060101000002010003000200050701020300000700",
);

const BOX2_FALSE_PAGE: &str = concat!(
    "4c4f4f4d0400080005666978656403353025016108696e66696e69747905696d61676503626f78076c656164696e6700",
    "010101000105010008040005020705000000040400041d0005030d0005040f00050430000505000200020d0005040f00",
    "050401000200030a0003f0010b0100300005060101000002010003000200050701020300000700",
);

const MAXIMUM_LENGTHS_PAGE: &str = concat!(
    "4c4f4f4d0400080006636170706564047265737405616c6f6e6505616674657203746f7006626f74746f6d076c656164",
    "696e6700000000000c1100040b0003140d0003c8011000030230000501001100030b0003141000030230000502000100",
    "02010003100a0003a0060200011100040b0003140d0003c8011000030230000503000100010a0003a00601030500010d",
    "00033c001100030b000314100003023000050400010002010003000a0003a0060205061100040a0003140f0003641000",
    "030230000505001100030a000314100003023000050600000002010003000b0003900302080900000201000300020005",
    "07040204070a0b00000700",
);

const WIDTH_PAGE: &str = concat!(
    "4c4f4f4d0400090008696e66696e69747903726f77077772617070656406666974746564087363726f6c6c656408616e",
    "63686f72656406626f74746f6d06636f6c756d6e0000000000111100020a0003500b000314001100030a0005010b0003",
    "143000050200010001010003000200011100020a0003500b000314001100040a0005010b0003140c0003a00130000503",
    "00140001010003000203041100020b00050130000504001b000001060200010b00036401071100010b00031400110002",
    "0b00050130000505000c00010b00036402090a1100010b000314001100020b00050130000506000c0002550005070b00",
    "0364020c0d1100020b000501300005080000000101000300060205080b0e0f1000000700",
);

const MAX_WIDTH_PAGE: &str = concat!(
    "4c4f4f4d0400090008696e66696e69747903726f77077772617070656406666974746564087363726f6c6c656408616e",
    "63686f72656406626f74746f6d06636f6c756d6e0000000000111100020a0003500b000314001100030d0005010b0003",
    "143000050200010001010003000200011100020a0003500b000314001100040d0005010b0003140c0003a00130000503",
    "00140001010003000203041100020f00050130000504001b000001060200010b00036401071100010b00031400110002",
    "0f00050130000505000c00010b00036402090a1100010b000314001100020f00050130000506000c0002550005070b00",
    "0364020c0d1100020f000501300005080000000101000300060205080b0e0f1000000700",
);

const DIVIDER_SIZES_PAGE: &str = concat!(
    "4c4f4f4d040008000466756c6c05666978656406636170706564033530250468616c660474616c6c0573686f72740000",
    "0000000806000130000501000600020a00035030000502000600020d00037830000503000600020a0005043000050500",
    "06000130000506000600020b0003203000050700010002010003000b000358020405000002010003000a0003d8040500",
    "010203060700000700",
);

const UPRIGHT_DIVIDERS_PAGE: &str = concat!(
    "4c4f4f4d04000700016106627574746f6e0162057374726970046c697374076c656164696e670000000101020001000d",
    "0300010000050100060001300005020003000100000503000700022303000b00033c0300010203000100000501000600",
    "01300005040003000100000503001e00010b000350030405060600013000050500100002270006010300280100010821",
    "00010100030001091e00010b000364010a00000301000300020005060a0003d8040303070b0c00000700",
);

const MINIMUM_LENGTHS_PAGE: &str = concat!(
    "4c4f4f4d04000d00046672656507666c6f6f726564056669727374066d6964646c65046c61737403746f7006626f7474",
    "6f6d0472657374047769646506736872756e6b046b657074076c656164696e670000000000121100030b000314100003",
    "0230000501001100040b0003140c0003d804100003023000050200010002010003000a0003a0060200011100040b0003",
    "140c0003b4011000030230000503001100030b0003141000030230000504001100040b0003140c0003ac021000030230",
    "00050500010002010003000a0003d804030304051100030a0003141000030230000506001100040a0003140e0003ac02",
    "100003023000050700000002010003000b000390030207081100030b0003141000030230000508001100020a0003bc05",
    "0b00031400010004010003000c0003d8041000030230000509010b010002010003000a0003a006020a0c1100040b0003",
    "140d0003c801100003023000050a001100040b0003140c0003bc05100003023000050b00010002010003000a0003a006",
    "020e0f000002010003000200050c050206090d101100000700",
);

const CHANGING_MINIMUM_PAGE: &str = concat!(
    "4c4f4f4d04000400056c6561737403746f7006626f74746f6d00010103ac02000101010000031100030a000314100003",
    "0230000502001100040a0003140e0100100003023000050300000001010003000200010200000700",
);

const PIXEL_SHARES_PAGE: &str = concat!(
    "4c4f4f4d04000700046c65616404626c6f620673686172657309706c61696e4c65616409706c61696e426c6f62097468",
    "6972644c65616400000000000d1100030b000314100004000000000000e03f30000501001100030a00030c0b00031430",
    "000502001100020b000314100004000000000000e03f0001000301000300630005030a0003b205030001021100030b00",
    "0314100004000000000000e03f30000504001100030a00030c0b00031430000505001100020b00031410000400000000",
    "0000e03f00010002010003000a0003b205030405061100030b0003141000048a1f63ee5a42d63f30000506001100020a",
    "00030c0b000314001100020b0003141000043b70ce88d2dee43f0001000301000300630005030a0003b2050308090a00",
    "0002010003000a0003b2050303070b0c00000700",
);

const FIRST_BASELINE_PAGE: &str = concat!(
    "4c4f4f4d04000600017403616263067365636f6e64056c6162656c0d6669727374426173656c696e6500010105020001",
    "010100000503000100010000030001000005030000000101000302020001030001000005040001000201000308020005",
    "050202030400000700",
);

const CHANGING_TEXT_PAGE: &str = concat!(
    "4c4f4f4d040005000174013103526f770562656c6f770001010502000101010000060300010000050300050000000300",
    "010001000001000101000310030001020300010000050400000001010003040203040500000700",
);
