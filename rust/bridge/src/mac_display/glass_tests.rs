use super::*;
use crate::page::motion_tests::test_page;

fn collect(source: &str) -> Tree {
    collected(test_page(source))
}

fn collected(page: u64) -> Tree {
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten();
    assert!(crate::free(page));
    tree.unwrap_or_else(|| panic!("{}", presenter.reason))
}

#[test]
fn floating_glass_appears_over_an_unchanged_list() {
    use crate::page::{host::tests::hosted_surface, motion_tests::{test_document, turn}};
    let source = include_str!("../../../../Tests/Fixtures/rust-page-floating-glass.loom");
    let page = hosted_surface(&test_document(source), 1, 1 << 31);
    let id = open().id;
    let state = find::<Mutex<Presenter>>(id).unwrap();
    for shown in [false, true, false, true] {
        turn(page, shown);
        assert_eq!(present(id, page, 2., 0, slide_tests::accept), Some(1));
        let state = state.lock().unwrap();
        let nodes = &state.previous.nodes;
        let mut panes = nodes.iter().filter(|(_, n)| n.style.kind == 40);
        if shown {
            let (_, node) = panes.next().unwrap();
            let pane = &node.style;
            assert_eq!(pane.flags, 1 << 15);
            assert_eq!(pane.frame[1], 24.);
            assert_eq!(pane.frame[3], 36.);
            assert_eq!(pane.args[3], 0.);
            assert_eq!(pane.radii[0], 999.);
            crate::page::with_display(page, |_, labels| {
                let owner = labels.label(node.resource_instance).unwrap();
                assert_eq!(&owner[..8], &0f64.to_le_bytes());
                assert_eq!(owner[10], 0);
            }).unwrap();
        }
        assert!(panes.next().is_none());
    }
    assert!(crate::free(id) && crate::free(page));
}

#[test]
fn a_translated_group_has_its_own_size_even_when_the_contents_overflow() {
    let tree = collect(r##"ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            Rect().fill("#aaddff").frame(width: 100, height: 100).offset(x: -20, y: -20)
            Rect().fill("#ffffff").frame(width: 12, height: 15)
        }.frame(width: 60, height: 60).opacity(0.75).offset(x: 40, y: 10).id("group")
    }"##);
    for kind in [5, 6] {
        let group = tree.nodes.iter().find(|(_, n)| n.style.kind == kind).unwrap();
        assert_eq!(&group.1.style.frame[2..], &[60., 60.]);
    }
}

#[test]
fn glass_is_below_the_contents_and_limited_to_its_own_group() {
    let tree = collect(include_str!("../../../../Tests/Fixtures/rust-page-glass.loom"));
    let node = |id: &u64| &tree.nodes.iter().find(|n| n.0 == *id).unwrap().1;
    let children = &node(&0).children;
    let group = node(&children[0]);
    assert_eq!(group.style.kind, GLASS_GROUP);
    assert_eq!(group.style.frame, [8., 12., 212., 40.]);
    assert_eq!(group.children.iter().map(|id| node(id).style.frame[0]).collect::<Vec<_>>(), [0., 46., 172.]);
    assert!(group.children.iter().all(|id| node(id).style.kind == 40));
    assert_eq!(children.len(), 3);
    assert_eq!(node(&children[2]).style.kind, 40);
}

#[test]
fn a_mask_counts_the_glass_container_once_and_keeps_both_shapes_in_the_stencil() {
    let tree = collect(include_str!("../../../../Tests/Fixtures/rust-masked-glass.loom"));
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let mask = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
    let group = node(mask.children[0]);
    assert_eq!(group.style.kind, GLASS_GROUP);
    assert_eq!(group.children.len(), 2);
    assert_eq!(mask.style.args[0], 1.);
    assert_eq!(mask.children.len(), 3);
}

#[test]
fn a_mask_counts_a_wallpaper_and_its_pattern_as_one_layer() {
    let paper = r##"Rect().gradient(type: "wallpaper", colors: ["#ff0000", "#0000ff"], pattern: "pattern", patternSize: [40, 40]).frame(width: 100, height: 100)"##;
    let shape = r##"Rect().fill("#000000").frame(width: 60, height: 60)"##;
    for (content, mask, expected) in [(paper, shape, [1, 2]), (paper, "Spacer()", [1, 1]), (shape, paper, [1, 2]), (paper, paper, [1, 2])] {
        let tree = collect(&format!("ZStack {{ {content}.mask {{ {mask} }} }}"));
        let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
        let masked = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
        assert_eq!([masked.style.args[0] as usize, masked.children.len()], expected, "{content} {mask}");
        assert_eq!(node(masked.children[0]).style.kind, if content == paper { 42 } else { 28 });
        let patterns = tree.nodes.iter().filter(|(_, n)| n.style.kind == 42).map(|(_, n)| n.children.len()).collect::<Vec<_>>();
        assert_eq!(patterns, vec![1; [content, mask].iter().filter(|&&part| part == paper).count()]);
    }
}

#[test]
fn segments_paint_their_glass_only_once() {
    let tree = collect(r#"
        Segments(titles: ["Posts", "Media", "Files"], selected: 1, fit: true)
            .glass(radius: 20, tintAlpha: 0.3).frame(width: 220, height: 40)
    "#);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 13).count(), 1);
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 40));
}

#[test]
fn an_unblended_group_leaves_the_covered_pane_in_paint_order() {
    let tree = collect(r#"ZStack(alignment: .topLeading) {
        Rect().fill(.accent).frame(width: 60, height: 24)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10).offsetY(40)
    }.frame(width: 160, height: 100).glassGroup()"#);
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    assert_eq!(group.children.len(), 1);
    let pane = tree.nodes.iter().find(|(id, _)| group.children.contains(id)).unwrap();
    assert_eq!(pane.1.style.frame[1], 40.);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 2);
}

#[test]
fn a_covered_pane_does_not_prevent_a_later_uncovered_pane_from_joining() {
    let tree = collect(r#"ZStack(alignment: .topLeading) {
        Rect().fill(.accent).frame(width: 60, height: 24)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10).offsetY(40)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10)
        ZStack {}.frame(width: 40, height: 20).glass(radius: 10).offsetY(80)
    }.frame(width: 160, height: 120).glassGroup()"#);
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    let offsets = group.children.iter().map(|id| {
        tree.nodes.iter().find(|(node, _)| node == id).unwrap().1.style.frame[1]
    }).collect::<Vec<_>>();
    assert_eq!(offsets, [40., 80.]);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 3);
}

#[test]
fn pressing_a_card_keeps_panes_at_rest_and_scales_about_the_card_center() {
    let mut tree = Tree::default();
    let mut card = Node::default();
    card.style.kind = 6;
    card.style.flags = 4;
    card.style.frame = [140., 110., 120., 80.];
    card.style.args = [1.1, 0., 0., 1.1, -6., -4.];
    tree.nodes.push((1, card));
    let frame = [218., 152., 20., 20.];
    let groups = [(0, 1, 0), (1, 0, 0)];
    let GroupedPanel { frame: resting, press, .. } = grouped_panel(&tree, &groups, 0, 1, 0, None, frame, 5., |_| Some(1.)).unwrap();
    assert_eq!(resting, frame);
    assert_eq!([press[0], press[3], press[4]], [1.1, 1.1, 1.]);
    assert!((press[1] - 2.8).abs() < 1e-8 && (press[2] - 1.2).abs() < 1e-8);
    tree.nodes[0].1.style.flags = 0;
    assert!(grouped_panel(&tree, &groups, 0, 1, 0, None, frame, 5., |_| None).is_none());
}

#[test]
fn an_entering_pane_stays_in_its_blending_group_and_carries_its_fade() {
    let mut tree = Tree::default();
    let mut fade = Node::default();
    fade.style.kind = 5;
    fade.style.args[0] = 0.25;
    tree.nodes.push((1, fade));
    let frame = [20., 14., 40., 40.];
    let groups = [(0, 1, 0), (1, 0, 0)];
    let pane = grouped_panel(&tree, &groups, 0, 1, 0, None, frame, 5., |_| None).unwrap();
    assert_eq!((pane.frame, pane.opacity), (frame, 0.25));
    assert!(grouped_panel(&tree, &groups, 0, 1, 0, None, frame, 0., |_| None).is_none());
}

#[test]
fn only_plain_ancestors_share_their_glass_group_with_nested_panes() {
    let tree = collect(r#"ZStack {
        ZStack {}.frame(width: 40, height: 40).glass(radius: 16).aboveNatives()
        ZStack { ZStack {}.frame(width: 20, height: 20).glass(radius: 10) }
            .frame(width: 40, height: 40).glass(radius: 16, interactive: true)
        ZStack { ZStack {}.frame(width: 20, height: 20).glass(radius: 10) }
            .frame(width: 40, height: 40).glass(radius: 16)
    }.glassGroup(spacing: 5)"#);
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    assert_eq!(group.children.len(), 3);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 5);
}

#[test]
fn no_container_for_empty_or_baked_glass() {
    for source in [
        "Rect().fill(.accent).frame(width: 10, height: 10)",
        "ZStack { Rect().fill(.accent).frame(width: 10, height: 10) }.glassGroup(spacing: 5)",
        r#"ZStack { Rect().frame(width: 20, height: 20).glass(radius: 10, look: "baked") }.glassGroup(spacing: 5)"#,
    ] {
        assert!(collect(source).nodes.iter().all(|(_, n)| n.style.kind != GLASS_GROUP));
    }
}

#[test]
fn chat_header_and_composer_do_not_merge_with_each_other_or_with_the_tab_bar() {
    let tree = collect(r#"
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Rect().fill(.accent).frame(width: 20, height: 12)
                ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 124, height: 40).glass(radius: 20, interactive: true)
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, interactive: true)
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, interactive: true)
            }.glassGroup(spacing: 5)
            ZStack { Rect().frame(width: 20, height: 20).glass(radius: 10) }.glassGroup(spacing: 8)
            ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 260, height: 48).glass(radius: 24, tintAlpha: 0.15)
            ZStack { Rect().fill(.accent).frame(width: 20, height: 12) }.frame(width: 120, height: 40).glass(radius: 20).aboveNatives()
        }
    "#);
    let groups = tree.nodes.iter().filter(|(_, n)| n.style.kind == GLASS_GROUP).collect::<Vec<_>>();
    assert_eq!(groups.iter().map(|(_, n)| (n.style.args[0], n.children.len())).collect::<Vec<_>>(), [(5., 3), (8., 1)]);
    let root = &tree.nodes.iter().find(|n| n.0 == 0).unwrap().1;
    assert_eq!(root.children[0], groups[0].0);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 6);
}

#[test]
fn text_and_image_backdrops_have_their_own_paint_and_change_independently() {
    use crate::page::{
        element_into, host::tests::hosted_document, motion_tests::test_document, with_display,
    };
    let doc = test_document(
        r#"VStack {
        Text("Title").frame(width: 74, height: 40).glass(radius: 20, appearance: "dark")
        Text("Title").frame(width: 74, height: 40).glass(radius: 10, appearance: "light")
        Image("icon").frame(width: 30, height: 30).glass(radius: 12)
    }"#,
    );
    let id = hosted_document(&doc, 1);
    let mut presenter = Presenter::default();
    let tree = with_display(id, |s, labels| {
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    })
    .flatten()
    .unwrap();
    let panels = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.style.kind == 40)
        .collect::<Vec<_>>();
    assert_eq!(panels.len(), 3);
    assert_ne!(panels[0].look, panels[1].look);
    for panel in panels {
        for (resource, glass) in [(panel.resource_instance, true), (panel.instance, false)] {
            let mut bytes = [0; 512];
            let row = element_into(id, resource, &mut bytes);
            assert_eq!(row.state, crate::DONE);
            let row = &bytes[..row.length];
            if glass {
                assert_eq!(&row[11..17], &[0; 6]);
                assert_eq!(row.len(), if panel.style.flags & (1 << 15) != 0 { 25 } else { 50 });
            }
            assert!(!row.windows(5).any(|s| s == b"glass"));
            assert_eq!(
                row.windows(5).any(|s| s == b"Title") || row.windows(4).any(|s| s == b"icon"),
                !glass
            );
        }
    }
    assert!(crate::free(id));
}

#[test]
fn a_held_or_pinned_row_stays_in_the_content_of_its_mask() {
    use crate::page::motion_tests::hosted;
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = |pin: &str| hosted(test_page(&format!(r##"
        ScrollView {{ VStack(spacing: 0) {{
            for i in range(3) key i {{ ZStack {{ Rect().fill("#dddddd").frame(width: 100, height: 40) }}{pin} }}
        }}.mask {{ Rect().fill("#000000").frame(width: 60, height: 120) }} }}.fillHeight()
    "##)));
    let pinned = page(".rowPin(id: str(i), from: i, until: i + 1, line: 0)");
    let plain = page("");
    let rows: Vec<_> = with_page_snapshot(plain, |s| {
        s.session.instances().iter().filter(|one| one.kind == Kind::ZStack as u8).map(|one| one.identity.0).collect()
    }).unwrap();
    for (page, held, holders) in [(plain, None, 0), (plain, Some(rows[0]), 1), (plain, Some(rows[2]), 1), (pinned, None, 3)] {
        let id = open().id;
        if let Some(row) = held {
            hold(id, row, true);
        }
        assert_eq!(present(id, page, 2., 0, accept), Some(1));
        let state = find::<Mutex<Presenter>>(id).unwrap();
        let state = state.lock().unwrap();
        let nodes = &state.previous.nodes;
        assert_eq!(nodes.iter().filter(|(_, node)| matches!(node.style.kind, HELD | PINNED)).count(), holders);
        let mask = &nodes.iter().find(|(_, node)| node.style.kind == 19).unwrap().1;
        if page == pinned {
            assert_eq!((mask.style.args[0], mask.children.len()), (1., 2));
            let content = &nodes.iter().find(|(id, _)| *id == mask.children[0]).unwrap().1;
            assert_eq!(content.style.kind, PIN_SCROLL);
            assert_eq!(content.children, nodes.iter().filter(|(_, n)| n.style.kind == PINNED).map(|(id, _)| *id).collect::<Vec<_>>());
        } else {
            assert_eq!((mask.style.args[0], mask.children.len()), (3., 4), "{holders} {held:?}");
        }
        drop(state);
        assert!(crate::free(id));
    }
    assert!(crate::free(plain) && crate::free(pinned));
}

#[test]
fn pins_in_a_stencil_scroll_separately_from_its_content() {
    let tree = collected(crate::page::motion_tests::hosted(test_page(r##"
        ZStack {
            Rect().fill("#dddddd").frame(width: 80, height: 40).rowPin(id: "a", from: 0, line: 0)
        }.mask {
            Rect().fill("#000000").frame(width: 60, height: 40).rowPin(id: "b", from: 1, line: 0)
        }
    "##)));
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let mask = &tree.nodes.iter().find(|(_, n)| n.style.kind == 19).unwrap().1;
    assert_eq!((mask.style.args[0], mask.children.len()), (1., 2));
    for &id in &mask.children {
        assert_eq!(node(id).style.kind, PIN_SCROLL);
        assert_eq!(node(id).children.len(), 1);
        assert_eq!(node(node(id).children[0]).style.kind, PINNED);
    }
}

#[test]
fn a_forced_blur_sits_above_the_panels_background_and_below_its_children() {
    let tree = collect(r##"
        ZStack {
            Rect().fill("#ff0000").frame(width: 10, height: 10)
        }.frame(width: 340, height: 138).background("#ffffff80").cornerRadius(20)
            .backdrop(["material": "glass", "radius": 20, "tint": "card@0.35", "appearance": "dark", "shadow": false, "border": false, "forceBlur": true])
    "##);
    let node = |id| &tree.nodes.iter().find(|n| n.0 == id).unwrap().1;
    let layers = node(0).children.iter().map(|&id| node(id)).collect::<Vec<_>>();
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[1].style.kind, 40);
    assert_eq!(layers[0].style.frame, layers[1].style.frame);
    assert_eq!(&layers[0].style.color[..3], &[1.; 3]);
    assert_eq!(layers[2].style.color, [1., 0., 0., 1.]);
}

#[test]
fn glass_panels_and_groups_hold_no_content() {
    let tree = collect(r##"ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            ZStack { Rect().fill("#ff0000").frame(width: 10, height: 10) }.frame(width: 40, height: 40).glass(radius: 20)
            ZStack {}.frame(width: 40, height: 40).glass(radius: 12).margin(leading: 50)
        }.frame(width: 90, height: 40).glassGroup(spacing: 0).margin(leading: 8, top: 12)
        ZStack { Rect().fill("#0000ff").frame(width: 10, height: 10) }.frame(width: 40, height: 40)
            .glass(radius: 8, contentLensing: true).margin(leading: 120, top: 12)
    }.fillWidth().fillHeight()"##);
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != 40 || n.children.is_empty() && n.style.flags == glass::TINT));
    assert!(tree.nodes.iter().all(|(_, n)| n.style.kind != GLASS_GROUP || n.style.flags == 0));
}

#[test]
fn row_pin_layers_cover_their_own_boxes_in_page_coordinates() {
    let tree = collect(r##"ZStack(alignment: .topLeading) {
        Rect().fill("#aaddff").frame(width: 36, height: 36).margin(leading: 12)
            .rowPin(id: "photo", from: 0, to: 4, edge: .bottom)
        Rect().fill("#ffaa55").frame(width: 110, height: 24).margin(leading: 125)
            .rowPin(id: "header", from: 0, to: 19, line: 8)
    }.fillWidth().fillHeight()"##);
    let pins = tree.nodes.iter().filter(|(_, n)| n.style.kind == PINNED).map(|(_, n)| n.style.frame).collect::<Vec<_>>();
    assert_eq!(pins, [[12., 0., 36., 36.], [125., 0., 110., 24.]]);
}

#[test]
fn inactive_motion_tracks_keep_the_interactive_panes_in_one_blending_group() {
    let tree = collect(r#"
        ZStack(alignment: .topLeading) {
            for m in [["id": "clip", "x": 0, "w": 40], ["id": "field", "x": 46, "w": 120], ["id": "voice", "x": 172, "w": 40]] key m.id {
                ZStack {}.frame(width: m.w, height: 40).glass(radius: 20, interactive: true)
                    .margin(leading: m.x).id(m.id)
                    .keyframes(scale: [], x: [], y: [], opacity: [], duration: 0, curve: "linear")
            }
            ZStack {}.frame(width: 40, height: 40).glass(radius: 20).keyframes(scale: [1, 2], duration: 1)
        }.frame(width: 212, height: 40).glassGroup(spacing: 5)
    "#);
    let groups = tree.nodes.iter().filter(|(_, n)| n.style.kind == GLASS_GROUP).collect::<Vec<_>>();
    assert_eq!(groups.len(), 1);
    let group = &groups[0].1;
    assert_eq!(group.style.args[0], 5.);
    assert_eq!(group.children.len(), 3);
}

#[test]
fn thumb_lens_advances_only_on_changes_and_restarts_after_removal() {
    let plan = |x, progress, scale, width| {
        let mut style = Style::default();
        style.thumb_lens(Frame { x: 0., y: 0., width, height: 40. }, [x, 20., 40., 30., progress, scale]);
        style
    };
    let first = plan(10., 0., 2., 200.);
    let mut shown = None::<Style>;
    let advance = |shown: &mut Option<Style>, next: &Style| {
        if shown.as_ref().is_some_and(|old| matches!(old.change(next), Change::Same)) {
            return false;
        }
        *shown = Some(next.clone());
        true
    };
    assert!(advance(&mut shown, &first));
    assert!(!advance(&mut shown, &first));
    for next in [
        plan(10., 1., 2., 200.),
        plan(60., 0., 2., 200.),
        plan(10., 0., 1., 200.),
        plan(10., 0., 2., 80.),
    ] {
        assert!(advance(&mut shown, &next));
        assert!(shown.as_ref() == Some(&next));
    }
    shown = None;
    assert!(shown.is_none());
    assert!(advance(&mut shown, &first));
    let raised = plan(10., 0.5, 2., 80.);
    assert_eq!(raised.color, [-32., -32., 144., 114.]);
    assert_eq!(raised.flags, 3);
    assert_eq!(first.flags, 5);
    assert_eq!(plan(10., f64::NAN, 2., 80.).flags, 0);
    let mut empty = Style::default();
    empty.thumb_lens(Frame { x: 0., y: 0., width: 80., height: 40. }, [10., 20., 0., 30., 0.5, 2.]);
    assert_eq!(empty.flags, 1);
}

#[test]
fn a_thumb_lens_node_carries_its_plan() {
    let track = loom_runtime::model::Frame { x: 5., y: 6., width: 80., height: 40. };
    let node = |args| {
        let mut style = super::Style::default();
        style.thumb_lens(track, args);
        style
    };
    let raised = node([60., 20., 40., 30., 2., 0.5]);
    assert_eq!((raised.kind, raised.flags), (super::THUMB_LENS, super::THUMB_SHOWN | super::THUMB_SURFACE));
    assert_eq!(raised.frame, [5., 6., 80., 40.]);
    assert_eq!(raised.args, [60., 20., 40., 30., 1., 1.]);
    assert_eq!(raised.color, [-32., -32., 164., 114.]);
    assert_eq!(raised.radii, [-128., -128., 356., 306.]);
    assert_eq!(raised.inner, [15., 0.]);
    assert_eq!(node([10., 20., 40., 30., 0., 2.]).flags, super::THUMB_SHOWN | super::THUMB_CLOSES);
    assert_eq!(node([10., f64::NAN, 40., 30., 0.5, 2.]).flags, 0);
}

struct GlassPage {
    id: u64,
    time: f64,
}

impl GlassPage {
    fn open(source: &str) -> Self {
        Self { id: crate::page::motion_tests::hosted(test_page(source)), time: 10. }
    }

    fn touch(&mut self, after: f64, event: loom_runtime::controls::batch::Input<'_>) -> Tree {
        use loom_runtime::controls::{actions::Tap, batch::TimedInput};
        self.time += after;
        crate::page::motion_tests::touch_direct(self.id, self.time, event);
        let mut presenter = Presenter::default();
        let tree = with_page_snapshot(self.id, |s| presenter.collect(s, 2., &mut None)).flatten();
        tree.unwrap_or_else(|| panic!("{}", presenter.reason))
    }
}

fn at(x: f64, y: f64) -> loom_runtime::controls::Point {
    loom_runtime::controls::Point { x, y }
}

fn panes(tree: &Tree) -> Vec<[f64; 6]> {
    tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).map(|(_, n)| {
        let [across, x, y, fade, down, _] = n.style.args;
        [across, x, y, fade, down, n.style.radii[2]]
    }).collect()
}

fn pulled(tree: &Tree) -> Vec<(u32, [f64; 2], bool)> {
    tree.nodes.iter().filter(|(_, n)| n.style.kind == 6 && n.style.flags & 4 != 0)
        .map(|(_, n)| (n.instance, [n.style.args[0], n.style.args[3]], n.looped.is_some())).collect()
}

const PRESSED_GROUP: &str = r##"ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        ZStack { Rect().fill("#ff0000").frame(width: 10, height: 10) }.frame(width: 40, height: 40)
            .glass(radius: 20, interactive: true).onTap { }
        ZStack {}.frame(width: 40, height: 40).glass(radius: 20, pressedBy: ["voice"], carries: ["icon"]).margin(leading: 60)
    }.frame(width: 160, height: 40).glassGroup(spacing: 5)
    ZStack { Rect().fill("#00ff00").frame(width: 20, height: 20).id("icon") }.frame(width: 40, height: 40)
        .onTap { }.id("voice").margin(leading: 60)
    Rect().fill("#0000ff").frame(width: 20, height: 20).onTap { }.margin(leading: 120)
}.frame(width: 420, height: 1360)"##;

#[test]
fn a_press_stretches_the_glass_of_a_direct_page_inside_its_group() {
    use loom_runtime::controls::batch::Input as Touch;
    let mut page = GlassPage::open(PRESSED_GROUP);
    let rest = page.touch(0., Touch::CancelPress);
    assert_eq!(panes(&rest), [[0.; 6]; 2]);
    assert!(pulled(&rest).is_empty());

    let lifted = page.touch(1., Touch::ClickPress { point: at(20., 20.), clicks: 1 });
    let [pressed, still] = panes(&lifted)[..] else { panic!() };
    assert!((pressed[0] - 1.1).abs() < 1e-9 && (pressed[4] - 1.1).abs() < 1e-9 && pressed[5] == 2., "{pressed:?}");
    assert!(pressed[1].abs() < 1e-9 && pressed[2].abs() < 1e-9 && still == [0.; 6]);
    let shown = pulled(&lifted);
    assert_eq!((shown.len(), shown[0].2), (1, true));
    assert!((shown[0].1[0] - 1.1).abs() < 1e-9);

    let dragged = page.touch(0.05, Touch::MovePress { point: at(40., 20.), threshold: 3. });
    let [pressed, _] = panes(&dragged)[..] else { panic!() };
    assert!(pressed[0] > 1.1 && pressed[4] < 1.1 && pressed[1] > 0. && pressed[2].abs() < 1e-6 && pressed[5] == 0., "{pressed:?}");
    assert!(!pulled(&dragged)[0].2);

    let released = page.touch(0.05, Touch::Release { point: at(200., 300.), window_local: None, cancelled: false });
    assert_eq!(panes(&released)[0], [1., 0., 0., 0., 1., 3.]);
    assert!(pulled(&released)[0].2);

    let rest = page.touch(3., Touch::CancelPress);
    assert_eq!(panes(&rest), [[0.; 6]; 2]);
    assert!(pulled(&rest).is_empty());
    assert!(crate::free(page.id));
}

#[test]
fn a_control_beside_its_glass_presses_it_and_what_the_glass_carries() {
    use loom_runtime::controls::batch::Input as Touch;
    let mut page = GlassPage::open(PRESSED_GROUP);
    page.touch(0., Touch::CancelPress);
    let lifted = page.touch(1., Touch::ClickPress { point: at(80., 20.), clicks: 1 });
    let [still, pressed] = panes(&lifted)[..] else { panic!() };
    assert!(still == [0.; 6] && (pressed[0] - 1.1).abs() < 1e-9 && pressed[5] == 2., "{pressed:?}");
    let shown = pulled(&lifted);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown.iter().all(|(_, scale, _)| (scale[0] - 1.1).abs() < 1e-9));
    page.touch(0.1, Touch::Release { point: at(80., 20.), window_local: None, cancelled: false });
    let elsewhere = page.touch(3., Touch::ClickPress { point: at(130., 10.), clicks: 1 });
    assert_eq!((pulled(&elsewhere), panes(&elsewhere)), (vec![], vec![[0.; 6]; 2]));
    assert!(crate::free(page.id));
}

#[test]
fn only_glass_outside_a_row_pin_joins_its_group() {
    let tree = collected(crate::page::motion_tests::hosted(test_page(r#"
        ZStack(alignment: .topLeading) {
            ZStack {}.frame(width: 100, height: 40).glass(radius: 20).margin(top: 240).id("field")
            ZStack {
                ZStack {}.frame(width: 60, height: 20).glass(radius: 10).id("date")
            }.rowPin(from: 0, to: 39)
            ZStack {}.frame(width: 40, height: 40).glass(radius: 20).margin(leading: 110, top: 240).id("button")
        }.fillWidth().fillHeight().glassGroup(spacing: 8)
    "#)));
    let group = &tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap().1;
    let widths = group
        .children
        .iter()
        .map(|id| tree.nodes.iter().find(|(node, _)| node == id).unwrap().1.style.frame[2])
        .collect::<Vec<_>>();
    assert_eq!(widths, [100., 40.]);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 3);
}

#[test]
fn zero_spacing_panes_use_the_lowest_clear_tier_and_overflow_covers_later_panes() {
    let tree = collect(r#"ZStack(alignment: .topLeading) {
        ZStack {}.frame(width: 40, height: 20).glass()
        ZStack {}.frame(width: 40, height: 20).glass().offsetX(30)
        ZStack {}.frame(width: 40, height: 20).glass().offsetX(60)
        ZStack {}.frame(width: 40, height: 20).glass().offsetX(90)
        ZStack {}.frame(width: 40, height: 20).glass().offsetX(120)
        ZStack {}.frame(width: 40, height: 20).glass().offsetX(170)
    }.frame(width: 220, height: 40).glassGroup().offsetX(12)"#);
    let (id, host) = tree.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap();
    assert_eq!(host.children.len(), 4);
    let panes = tree.nodes.iter().filter(|(_, n)| n.style.kind == 40)
        .map(|(_, n)| (n.style.radii[3] as u64, ((n.style.flags >> glass::TIER) & 3) as usize)).collect::<Vec<_>>();
    assert_eq!(panes, [(*id, 0), (*id, 1), (*id, 2), (0, 0), (0, 0), (*id, 0)]);
}

#[test]
fn reordering_members_changes_the_order_of_the_native_group() {
    let page = test_page(r#"state reverseOrder = false
        HStack {
            for item in (reverseOrder ? ["b", "a"] : ["a", "b"]) key item {
                ZStack {}.frame(width: 20, height: 20).glass().id(item)
            }
        }.glassGroup(spacing: 4)"#);
    let handle = open().id;
    let order = || {
        assert!(present(handle, page, 2., 0, slide_tests::accept).is_some());
        let state = crate::find::<Mutex<Presenter>>(handle).unwrap();
        let state = state.lock().unwrap();
        let (id, group) = state.previous.nodes.iter().find(|(_, n)| n.style.kind == GLASS_GROUP).unwrap();
        let members = state.previous.nodes.iter().filter(|(_, n)| n.style.kind == 40 && n.style.radii[3] == *id as f64)
            .map(|(key, _)| *key).collect::<Vec<_>>();
        assert_eq!(members.len(), 2);
        assert_eq!(members, group.children);
        members
    };
    let first = order();
    crate::page::motion_tests::turn(page, true);
    assert_eq!(order(), [first[1], first[0]]);
    assert!(crate::free(handle) && crate::free(page));
}

#[test]
fn pressing_a_button_above_a_scrolled_list_stretches_only_its_glass_at_rest() {
    use loom_runtime::controls::batch::Input as Touch;
    let mut page = GlassPage::open(r#"ZStack(alignment: .topLeading) {
        ScrollView {
            List(spacing: 0) {
                for item in [1, 2, 3, 4, 5, 6, 7, 8] key item {
                    Rect().fill(.accent).frame(width: 420, height: 300)
                }
            }
        }.frame(width: 420, height: 1360)
        HStack(spacing: 10) {
            ZStack {}.frame(width: 40, height: 40).glass(interactive: true).onTap { }.id("first")
            ZStack {}.frame(width: 40, height: 40).glass(interactive: true).onTap { }.id("second")
        }.glassGroup(spacing: 5)
    }.frame(width: 420, height: 1360)"#);
    let handle = open().id;
    assert!(present(handle, page.id, 2., 0, slide_tests::accept).is_some());
    let scroll = with_page_snapshot(page.id, |s| s.session.instances().iter().position(|one| one.kind == Kind::Scroll as u8)).flatten().unwrap();
    let packet = crate::page::motion_tests::packet(None, Some(scroll as u32));
    assert_eq!(crate::page::step(page.id, Some(&packet), crate::page::Output::Host).state, crate::DONE);
    let frames = |tree: &Tree| tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).map(|(_, n)| n.style.frame).collect::<Vec<_>>();
    let rest = page.touch(0., Touch::CancelPress);
    let pressed = page.touch(0.1, Touch::ClickPress { point: at(20., 20.), clicks: 1 });
    let dragged = page.touch(0.05, Touch::MovePress { point: at(40., 20.), threshold: 3. });
    assert_eq!(with_page_snapshot(page.id, |s| s.layout.layout.tree.offset(s.layout.element(scroll).unwrap()).y), Some(23.));
    assert_eq!(frames(&rest), frames(&pressed));
    assert_eq!(frames(&rest), frames(&dragged));
    let [first, second] = panes(&dragged)[..] else { panic!() };
    assert!(first[0] > 1.1 && first[4] < 1.1 && first[1] > 0.);
    assert_eq!(second, [0.; 6]);
    assert!(crate::free(handle) && crate::free(page.id));
}

#[test]
fn baked_panes_use_the_same_quantized_tint_with_or_without_a_shadow() {
    let tree = collect(r#"HStack {
        Rect().frame(width: 40, height: 20).glass(radius: 10, appearance: "dark", tint: [0, 0, 1], tintAlpha: 0.96, look: "baked")
        Rect().frame(width: 40, height: 20).glass(radius: 10, appearance: "dark", tint: [0, 0, 1], tintAlpha: 0.96, shadow: false, look: "baked")
    }"#);
    let panes: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.style.kind == 40).map(|(_, n)| n.style.color).collect();
    assert_eq!(panes, [[2., 2., 247., 240.].map(|v| v / 255.); 2]);
}

#[test]
fn reducing_transparency_on_an_open_page_replaces_glass_and_material_with_opaque_fills() {
    use crate::page::{Output, motion_tests, step};
    let id = test_page(r#"VStack {
        Rect().frame(width: 90, height: 40).glass(radius: 18, tint: [1, 0, 0, 0.5])
        Rect().frame(width: 92, height: 40).glass(radius: 16, look: "baked")
        Rect().frame(width: 94, height: 40).backdrop(material: "menu")
    }.glassGroup(spacing: 4)"#);
    let mut presenter = Presenter::default();
    for reduced in [false, true, false] {
        let mut packet = motion_tests::packet(None, None);
        packet[60] = if reduced { 32 } else { 0 };
        assert_eq!(step(id, Some(&packet), Output::Host).state, crate::DONE);
        let tree = with_page_snapshot(id, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        let count = |kind| tree.nodes.iter().filter(|(_, n)| n.style.kind == kind).count();
        assert_eq!(count(40), if reduced { 0 } else { 3 });
        assert_eq!(count(GLASS_GROUP), if reduced { 0 } else { 1 });
        if reduced {
            for width in [90., 92., 94.] {
                assert!(tree.nodes.iter().any(|(_, n)| n.style.frame[2] == width && n.style.color[3] == 1.));
            }
        }
    }
    assert!(crate::free(id));
}

#[test]
fn material_tint_and_edges_follow_the_window_appearance_and_blending() {
    let tree = collect(r##"VStack {
        Rect().frame(width: 80, height: 40).backdrop(material: "titlebar", appearance: "dark", followsWindow: true)
        Rect().frame(width: 82, height: 40).backdrop(material: "titlebar", blending: "behindWindow", edge: "material")
        Rect().frame(width: 84, height: 40).backdrop(material: "menu", appearance: "light", edge: "layer")
        Rect().frame(width: 86, height: 40).backdrop(material: "menu", tint: "#ff0000", blending: "behindWindow")
    }"##);
    let panel = |width| &tree.nodes.iter().find(|(_, n)| n.style.kind == 40 && n.style.frame[2] == width).unwrap().1.style;
    assert_eq!(panel(80.).flags, glass::MATERIAL | glass::TINT | 1 | 2 | 32);
    assert_eq!(panel(80.).color, [0., 0., 0., 0.2]);
    assert_eq!(panel(82.).flags, glass::MATERIAL | 4 | 8);
    assert_eq!(panel(84.).flags, glass::MATERIAL | 8 | 16);
    assert_eq!(panel(86.).flags, glass::MATERIAL | 4 | glass::TINT);
    assert_eq!(panel(86.).color, [1., 0., 0., 1.]);
}
