use crate::{language, language::list, view::*};
use loom_compiler::{PropKey, Value};
use loom_runtime::{
    identity::InstanceId,
    layout::tree::Kind,
    session::{Input, ListOp},
};

const NARROW: LetterKind = LetterKind { advance: 7.25, line: 13.5, image: |_| [19.5, 16.25], baseline: Some(|text| (!text.starts_with('!')).then_some(9.25)), ..PLAIN };
const WIDE: LetterKind = LetterKind { line: 17., baseline: Some(|text| Some(if text.contains('!') { 5. } else { 13. })), ..PLAIN };

fn open(source: &str, state: &[(&str, Value)], size: [f64; 2], letters: LetterKind) -> View {
    View::new(source, state, Opening { size, letters, ..CHAT })
}

pub type Placed = (u8, [u64; 4], Option<u32>, Option<[u64; 4]>);

pub fn placed(view: &View) -> Vec<Placed> {
    fn collect(view: &View, instance: usize, out: &mut Vec<Placed>) {
        let (element, tree) = (view.element(instance), view.tree());
        if view.property(instance, PropKey::Hidden) == Some(true.into()) {
            return;
        }
        let kind = tree.n(element).kind;
        let choice = (kind == Kind::Fits).then(|| tree.chosen(element)).map(|chosen| tree.children(element).iter().position(|&child| child == chosen).unwrap_or(9) as u32);
        let scroll = matches!(kind, Kind::Scroll | Kind::HScroll).then(|| {
            let (offset, content) = (tree.offset(element), tree.content(element));
            [offset.x, offset.y, content.width, content.height].map(f64::to_bits)
        });
        out.push((kind as u8, view.frame(element).map(f64::to_bits), choice, scroll));
        for at in (0..view.session().instances().len()).filter(|&at| view.session().instances()[at].parent == Some(instance as u32)) {
            collect(view, at, out);
        }
    }
    let mut out = vec![];
    collect(view, 0, &mut out);
    out
}

#[test]
fn an_empty_grid_has_no_height() {
    for grid in ["Grid(columns: 2, spacing: -6)", "LazyGrid(columns: 2, rowSpacing: -6)"] {
        let source = format!("state show = false\n{grid} {{\n    if show {{ Rect().frame(height: 20) }}\n}}");
        let mut view = open(&source, &[], [200., f64::INFINITY], PLAIN);
        for is_shown in [false, true, false] {
            view.change("show", is_shown);
            assert_eq!(view.frame(view.element(0))[3], if is_shown { 20. } else { 0. }, "{grid}");
        }
    }
}

#[test]
fn a_row_without_its_margins_moves_although_its_outer_size_stays() {
    for (margin, sides) in [("inset", 2), ("h: inset", 0), ("v: inset", 2), ("leading: inset", 0), ("trailing: inset", 0), ("top: inset", 1), ("bottom: inset", 1)] {
        let source = format!(
            "state inset = 10
VStack(spacing: 0, alignment: .leading) {{
    Rect().fillWidth().frame(height: 60 - {sides} * inset).margin({margin})
    Rect().frame(width: 70, height: 12)
}}"
        );
        let mut view = open(&source, &[], [240., 72.], NARROW);
        let [row, next] = view.children(view.element(0))[..] else { panic!("two rows") };
        let first = view.frame(row);
        for inset in [0, 10, 0] {
            view.change("inset", inset);
            assert_eq!(view.frame(row), if inset == 0 { [0., 0., 240., 60.] } else { first }, "{margin}");
            assert_eq!(view.frame(next)[1], 60., "{margin}");
        }
    }
}

#[test]
fn a_size_in_points_takes_the_place_of_the_same_size_in_percent() {
    let source = "state percentage = true
ZStack(alignment: .topLeading) {
    VStack(spacing: 0) {
        Rect().frame(width: 40, height: percentage ? \"50%\" : 50)
    }
}";
    let mut view = open(source, &[], [200., 100.], NARROW);
    let stack = view.children(view.element(0))[0];
    let row = view.children(stack)[0];
    for percentage in [false, true, false] {
        view.change("percentage", percentage);
        assert_eq!(view.frame(stack)[3], if percentage { 100. } else { 50. });
        assert_eq!((view.frame(row)[1], view.frame(row)[3]), (if percentage { 25. } else { 0. }, 50.));
    }
    let source = "state fixed = true
VStack {
    HStack(spacing: 0) {
        Text(\"Left\").frame(width: fixed ? 29 : nil)
        Text(\"Last\")
    }
}";
    let mut view = open(source, &[], [50., 100.], NARROW);
    let row = view.children(view.element(0))[0];
    let along = |view: &View| view.children(row).into_iter().map(|text| view.frame(text)).map(|frame| (frame[0], frame[2])).collect::<Vec<_>>();
    assert_eq!(along(&view), [(0., 29.), (29., 21.)]);
    view.change("fixed", false);
    assert_eq!(along(&view), [(0., 25.), (25., 25.)]);
}

const MIXED: &str = r#"state tick = 0
state hide = false
state wide = false
state count = 3
state packing = "start"
VStack(spacing: 2.25, alignment: .leading) {
    for i in range(count) key i {
        VStack(spacing: 1.5, alignment: .trailing) {
            HStack(spacing: 2.5, alignment: .firstBaseline) {
                Text("label \(i) \(tick)").priority(2).margin(top: 0.25, leading: 0.5)
                VStack(spacing: 0.75) { Text("!\(tick % 7)"); Text("detail detail detail") }
                Spacer().frame(width: 1.25)
                Image("icon").alignSelf(.bottom)
            }
            ZStack(alignment: .bottomTrailing) {
                Rect().frame(width: "75%", height: 6.5).margin(h: -0.5, v: 0.25)
                Text("café \(tick % 2)").alignSelf(.topLeading).hidden(hide && i == 0)
            }.frame(minWidth: 17, maxWidth: 100, minHeight: 9)
            if i % 2 == 0 {
                HStack(spacing: 1.25) {
                    Text("\(tick % 9)").grow(2)
                    Spacer()
                    Rect().frame(width: "25%", height: 3.25)
                }.frame(maxWidth: .infinity)
            }
        }.padding(h: 1.25, v: 0.75)
    }
    Grid(columns: 3, spacing: 2.75) {
        Text("Grid \(tick)")
        Rect().frame(height: 7.5).hidden(hide)
        Text("two words")
        Text("tail")
    }
    Wrap(spacing: 2.5) {
        Text("alpha \(tick % 11)")
        Text("beta")
        Text("gamma!")
        Image("token").margin(1.25)
    }
    ViewThatFits {
        Text("wide \(tick)").frame(minWidth: wide ? 300 : 32)
        Text("narrow")
    }
    VStack(spacing: 2, justify: packing) {
        Text("A")
        Rect().frame(height: "20%")
    }.frame(height: 43.25)
    VStack(spacing: 1.25) {
        Text("start")
        Spacer().frame(height: 3.75)
        Spacer()
        Rect().frame(maxHeight: .infinity).grow(2)
    }.frame(height: 40.5)
    ScrollView(.horizontal) {
        HStack(spacing: 2.25) {
            Text("wide \(tick)")
            Spacer().frame(width: 3.5)
            Spacer()
            Text("end").grow()
        }
    }.frame(height: 19.75)
}"#;

#[test]
fn a_page_changed_step_by_step_stands_as_a_new_page() {
    let mut seed = 0xe222_0312_44ea_dc16_u64;
    let mut below = |bound: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 32) % bound
    };
    for width in [71.25, 186.75, 295.5] {
        let size = [width, f64::INFINITY];
        let mut view = open(MIXED, &[], size, NARROW);
        let mut measured = 0;
        for step in 0..48 {
            let state: [(&str, Value); 5] = [
                ("tick", (below(320) as i64).into()),
                ("hide", (below(3) == 0).into()),
                ("wide", (below(2) == 0).into()),
                ("count", (below(6) as i64).into()),
                ("packing", ["start", "end", "spaceBetween", "center", "other"][below(5) as usize].into()),
            ];
            for (name, value) in &state {
                view.set(name, value.clone());
            }
            view.letters.asked.clear();
            view.layout();
            measured += view.letters.asked.len();
            assert!(placed(&view) == placed(&open(MIXED, &state, size, NARROW)), "{width} {step}");
        }
        assert!(measured > 100);
    }
}

#[test]
fn a_spacer_is_empty_when_a_growing_view_takes_all_the_room() {
    for (stack, axis, along) in [("HStack", "Width", 0), ("VStack", "Height", 1)] {
        let source = format!("{stack}(spacing: 2) {{\n    Rect().frame(min{axis}: 70).grow()\n    Spacer()\n    Rect().frame({}: 12)\n}}", axis.to_lowercase());
        let mut view = open(&source, &[], [180.; 2], NARROW);
        for (extent, space) in [(180., 82.), (90., 4.), (86., 0.), (85., 0.), (60., 0.), (40., 0.), (90., 4.), (180., 82.)] {
            view.size = [extent; 2];
            view.layout();
            let [first, spacer, last] = view.children(view.element(0))[..] else { panic!("three views") };
            let [first, spacer, last] = [first, spacer, last].map(|view_at| view.frame(view_at));
            assert_eq!(spacer[along + 2], space, "{stack} {extent}");
            assert_eq!(last[along], first[along] + first[along + 2] + 4. + space, "{stack} {extent}");
        }
    }
    let source = "HStack(spacing: 2.5) {
    Circle().frame(width: 20, height: 20)
    Text(\"long label\").priority(2)
    Rect().frame(width: 10, height: 20)
}.fillWidth()";
    let mut view = open(source, &[], [71.25, f64::INFINITY], NARROW);
    assert_eq!(view.frame(view.first(Kind::Text))[2], 36.);
    view.size[0] = 140.;
    view.layout();
    assert_eq!(view.frame(view.first(Kind::Text))[2], 72.5);
}

#[test]
fn a_choice_that_becomes_flexible_shares_the_room() {
    let fixed = "Rect().frame(width: 30, height: 10)";
    for choices in [
        format!("{fixed}.grow(flexible ? 1 : 0)"),
        format!("{fixed}.frame(maxHeight: flexible ? .infinity : nil)"),
        format!("{fixed}\nRect().grow(1).hidden(!flexible)"),
        format!("{fixed}\nif flexible {{ Rect().grow(1) }}"),
        format!("{fixed}\nSpacer().frame(height: flexible ? nil : 5)"),
        format!("{fixed}\nViewThatFits {{ Rect().grow(flexible ? 1 : 0) }}"),
    ] {
        let source = format!("state flexible = false\nVStack(spacing: 0) {{\n    ViewThatFits {{\n{choices}\n}}\n    Spacer()\n}}");
        let mut view = open(&source, &[], [200., 100.], NARROW);
        let [fits, spacer] = view.children(view.element(0))[..] else { panic!("two views") };
        for flexible in [true, false, true] {
            view.change("flexible", flexible);
            let height = if flexible { 50. } else { 10. };
            assert_eq!(view.children(view.element(0)), [fits, spacer]);
            assert_eq!((view.frame(fits)[3], view.frame(spacer)[1], view.frame(spacer)[3]), (height, height, 100. - height), "{choices}");
        }
    }
    let source = "state wide = false
state hide = false
ViewThatFits {
    Text(\"a\").frame(minWidth: wide ? 60 : 24).padding(h: 2)
    Text(\"bb\").frame(minWidth: 16).hidden(hide)
}";
    let mut view = open(source, &[], [40., 20.], NARROW);
    let fits = view.element(0);
    let [first, second] = view.tree().children(fits)[..] else { panic!("two choices") };
    assert_eq!(view.tree().chosen(fits), first);
    view.change("wide", true);
    assert_eq!(view.tree().chosen(fits), second);
    assert_eq!(view.frame(second), [0., 0., 16., 13.5]);
    view.change("hide", true);
    assert_eq!(view.tree().chosen(fits), first);
}

#[test]
fn a_padded_strip_keeps_its_picture_inside_its_own_room() {
    let source = "ScrollView(.horizontal) {
    Image(\"icon\").frame(width: 80).padding(h: 1.25, v: 0.5)
}.padding(h: 2, v: 1.5)";
    let mut view = open(source, &[], [40., 29.], NARROW);
    let (scroll, image) = (view.element(0), view.first(Kind::Image));
    view.scroll(scroll, [100., 9.], false);
    assert_eq!(view.frame(image), [2., 1.5, 80., 17.25]);
    let content = view.tree().content(scroll);
    assert_eq!(([content.width, content.height], view.offset(scroll)), ([84., 29.], [44., 0.]));
}

#[test]
fn a_centred_view_stands_on_whole_pixels() {
    let source = "ZStack {
    Rect().frame(width: 81, height: 19).id(\"label\")
    Rect().frame(width: 81, height: 51).id(\"overflow\")
    Rect().frame(width: 81, height: 19).alignSelf(.topLeading).id(\"leading\")
}.pixelCenter(\"roundX\").frame(width: 300, height: 50)";
    let mut view = open(source, &[], [300., 50.], WIDE);
    for (scale, label, overflow) in [(1., 16., 0.), (2., 15.5, -0.5), (1., 16., 0.)] {
        view.surface.grid.backing = scale;
        view.page.invalidate_host_layout();
        view.layout();
        let origin = |id: &str| view.frame(view.named(id))[..2].to_vec();
        assert_eq!([origin("label"), origin("overflow"), origin("leading")], [[110., label], [110., overflow], [0., 0.]]);
    }
}

#[test]
fn a_child_taller_than_its_stack_is_centred_only_when_asked() {
    let tops = |modifier: &str| {
        let source = format!(
            "VStack(spacing: 0) {{
    ZStack {{
        Text(\"long text that wraps over a few lines here\").frame(maxWidth: 120).id(\"text\")
    }}.frame(width: 200, height: 36){modifier}.id(\"z\")
    ZStack(alignment: .bottom) {{
        Rect().frame(width: 40, height: 64).id(\"bottom\")
    }}.frame(width: 200, height: 36){modifier}
    HStack(spacing: 0) {{
        Rect().frame(width: 40, height: 50).id(\"cross\")
    }}.frame(width: 200, height: 30){modifier}
    VStack(spacing: 0) {{
        Rect().frame(width: 40, height: 30).id(\"first\")
        Rect().frame(width: 40, height: 30)
    }}.frame(width: 200, height: 40){modifier}
}}.frame(width: 200)"
        );
        let view = open(&source, &[], [200., 400.], WIDE);
        assert_eq!(view.frame(view.named("text"))[3], 51.);
        (view.frame(view.named("z")), ["text", "bottom", "cross", "first"].map(|id| view.frame(view.named(id))[1]))
    };
    let (pinned, aligned) = (tops(""), tops(".alignsOverflow()"));
    assert_eq!(pinned.0, aligned.0);
    assert_eq!(pinned.1, [0.; 4]);
    assert_eq!(aligned.1, [-8., -28., -10., -10.]);
}

#[test]
fn a_new_anchor_moves_short_content_at_once() {
    let source = "state bottom = false\nScrollView(anchor: bottom ? .bottom : .top) {\n    Rect().frame(width: 50, height: 30)\n}";
    let mut view = View::new(source, &[], Opening { size: [200., 100.], insets: Some([4., 6.]), letters: WIDE, ..CHAT });
    let (scroll, child) = (view.element(0), view.first(Kind::Rect));
    assert_eq!(view.frame(child)[1], 4.);
    for is_bottom in [true, false, true, false] {
        view.change("bottom", is_bottom);
        assert_eq!(view.tree().anchors_bottom(scroll), is_bottom);
        assert_eq!(view.frame(child)[1], if is_bottom { 64. } else { 4. });
        assert_eq!(view.tree().scroll(scroll).unwrap().lead, if is_bottom { 60. } else { 0. });
        assert_eq!(view.tree().content(scroll).height, if is_bottom { 100. } else { 40. });
        assert_eq!(view.offset(scroll)[1], 0.);
    }
}

#[test]
fn a_text_that_keeps_its_size_measures_nothing_around_it() {
    let list = "state tick = 0
ScrollView {
    VStack(spacing: 2) {
        for i in range(200) {
            HStack(spacing: 8) {
                Text(\"Row \\(i)\")
                Spacer()
                if i < 3 { Text(\"\\(tick % 10) s\") }
            }.padding(h: 12, v: 4)
        }
    }
}";
    let line = "state tick = 0
VStack(spacing: 2) {
    for i in range(100) {
        HStack(spacing: 8) {
            Text(\"Row \\(i)\")
            Spacer()
            Text(\"\\(tick % 10) s\")
        }.padding(h: 12, v: 4)
    }
}";
    let badge = "state tick = 0
VStack(spacing: 2) {
    for i in range(100) {
        HStack(spacing: 8) {
            ZStack(alignment: .topTrailing) {
                Circle().frame(width: 36, height: 36)
                Text(\"\\((tick + i) % 10)\").padding(h: 4)
            }
            Text(\"Contact \\(i)\")
            Spacer()
        }.padding(h: 12, v: 4)
    }
}";
    for (source, height, most) in [(list, 600., 21), (line, 3000., 100), (badge, 6000., 100)] {
        let mut view = open(source, &[], [320., height], WIDE);
        let (before, measures) = (placed(&view), view.measures());
        view.change("tick", 1);
        assert!(view.measures() - measures <= most, "{}", view.measures() - measures);
        assert!(placed(&view) == before);
        assert!(placed(&open(source, &[("tick", 1.into())], [320., height], WIDE)) == before);
    }
}

#[test]
fn a_row_that_moves_to_another_parent_stands_as_in_a_new_page() {
    let source = "state left = [1, 2, 3]
state right = [4, 5]
state tick = 0
VStack(spacing: 4) {
    VStack(spacing: 2) {
        Text(\"left\")
        for x in left key x { HStack(spacing: 4) { Text(\"L\\(x)\"); Text(tick % 3 == x % 3 ? \"\\(tick + x) wide wide\" : \"\\(tick + x)\") } }
    }
    VStack(spacing: 2) {
        Text(\"right\")
        for x in right key x { HStack(spacing: 4) { Text(\"R\\(x)\"); Text(tick % 2 == 0 ? \"\\(tick * x)\" : \"\\(tick * x) and more\") } }
    }
}";
    let size = [260., 600.];
    let mut view = open(source, &[], size, WIDE);
    let moves: [(&[i64], &[i64]); 6] =
        [(&[1, 3], &[4, 2, 5]), (&[2, 1, 3], &[4, 5]), (&[3], &[1, 4, 2, 5]), (&[1, 2, 3], &[4, 5]), (&[], &[3, 2, 1, 4, 5]), (&[1, 2, 3], &[4, 5])];
    for (step, (left, right)) in moves.into_iter().enumerate() {
        let [left, right] = [left, right].map(|rows| list(rows.iter().copied()));
        let tick = step as i64 * 5;
        view.set("tick", tick + 1);
        view.set("left", left.clone());
        view.set("right", right.clone());
        view.change("tick", tick + 2);
        view.change("tick", tick + 3);
        assert!(placed(&view) == placed(&open(source, &[("left", left), ("right", right), ("tick", (tick + 3).into())], size, WIDE)), "{step}");
    }
}

#[test]
fn a_row_that_left_and_came_back_between_two_layouts_is_laid_out() {
    let source = "state tick = 0
ScrollView {
    List {
        for i in range(50) {
            VStack(spacing: 2) {
                Text(\"Row \\(i)\").id(\"title \\(i)\")
                Text(tick % 2 == 0 ? \"\\(tick + i)\" : \"\\(tick + i) is longer than the row is wide by a lot of words\").id(\"text \\(i)\")
            }.id(\"row \\(i)\")
        }
    }
}";
    let mut view = open(source, &[], [200., 400.], WIDE);
    view.build(0..10);
    for step in 1..=6 {
        view.change("tick", i64::from(step));
        view.build((0..10).filter(|&row| row != step));
        view.set("tick", i64::from(step) * 3);
        view.build(0..10);
        let height = |name: &str| view.frame(view.named(&format!("{name} {step}")))[3];
        let text = view.property_of(&format!("text {step}"));
        let expected = (text.len() as f64 * 7. / 200.).ceil().max(1.) * 17.;
        assert_eq!((height("text"), height("row")), (expected, height("title") + 2. + expected), "{step}");
    }
}

#[test]
fn a_later_side_of_padding_and_margin_outlives_a_change_of_the_earlier_value() {
    for chain in [
        ".padding(compact ? 6 : 12).padding(top: 0)",
        ".padding(h: compact ? 6 : 12).padding(leading: 2)",
        ".padding(top: compact ? 6 : 12).padding(3)",
        ".padding(compact ? 6 : 12).padding(bottom: compact ? 1 : 2)",
        ".margin(compact ? 6 : 12).margin(bottom: 1)",
        ".margin(leading: compact ? 6 : 12).margin(h: 4)",
    ] {
        let source = format!("state compact = false\nVStack {{ Text(\"Title\"){chain}.id(\"title\") }}");
        let mut view = open(&source, &[], [200., 200.], PLAIN);
        for compact in [true, false] {
            view.change("compact", compact);
            assert!(placed(&view) == placed(&open(&source, &[("compact", compact.into())], [200., 200.], PLAIN)), "{chain} {compact}");
        }
    }
}

#[test]
fn a_percentage_is_a_length_and_a_remainder_a_number() {
    let document = language::compile("state width = 50%\u{a0}\nText(str(17%\u{a0}5))");
    assert_eq!(document.state[0].initial, "50%".into());
    assert_eq!(language::Page::of(&document).texts(), ["2"]);
    let document = language::compile("state a = 7\nstate b = 50%\nText(\"\\(a % 4) \\(a %4)\").frame(width: 10%)");
    assert_eq!(document.state[1].initial, "50%".into());
    assert_eq!(language::Page::of(&document).texts(), ["3 3"]);
    let source = "state proportion = 50% // Half the parent width.
ZStack {
    Rect().frame(width: proportion, height: 20).id(\"half\")
    Rect().frame(width: 25% /* One quarter. */ /* Of the parent. */, height: 20).id(\"quarter\")
    Text(str(17% /* The right operand follows
     this block comment. */ 5)).frame(width: 10%).id(\"remainder\")
}.frame(width: 200, height: 80)";
    let view = open(source, &[], [200., 80.], PLAIN);
    assert_eq!(["half", "quarter", "remainder"].map(|id| view.frame(view.named(id))[2]), [100., 50., 20.]);
    assert_eq!(view.property_of("remainder"), "2");
}

#[test]
fn a_page_of_an_old_document_has_the_same_height() {
    let source = "VStack(spacing: 6) { HStack { Text(\"a\"); Spacer(); Text(\"bb\") }.padding(8); Rect().frame(height: 10) }";
    let view = open(source, &[], [200., f64::INFINITY], PLAIN);
    assert_eq!(view.frame(view.element(0))[3], 48.);
    let document = language::compile(
        "VStack {
    Rect().cornerRadius(topLeading: 6, topTrailing: 6)
    Rect().cornerRadius(18).cornerRadius(bottomTrailing: 4)
    Text(\"q\").border(.blue, leading: 4)
    Text(\"r\").border(bottom: 1)
    Rect().border(.separator, 1, dash: [4, 2])
}",
    );
    let count = |key: PropKey| document.nodes.iter().flat_map(|node| &node.props).filter(|prop| prop.key == key).count();
    assert_eq!([PropKey::Corners, PropKey::BorderSides, PropKey::Dash].map(count), [2, 2, 1]);
    language::refusal("Rect().cornerRadius(top: 4)");
}

#[test]
fn the_modifiers_of_a_group_follow_the_state() {
    let source = "state open = false
state log = []
component Details() { Group { Text(\"One\"); Text(\"Two\") } }
VStack {
    Group { Text(\"Direct\").id(\"text\") }.hidden(!open).id(\"direct\").onChange(of: open) { log.append(newValue) }
    Details().hidden(!open).id(\"component\")
    for row in [1, 2] key row { Group { Text(\"Row\") }.hidden(open == (row == 1)).id(\"row-\\(row)\") }
}";
    let mut page = language::Page::new(source);
    for open in [false, true, false] {
        page.set("open", open);
        let hidden = ["direct", "component", "row-1", "row-2"].map(|id| page.property(page.find(id).unwrap(), PropKey::Hidden).unwrap());
        assert_eq!(hidden, [!open, !open, open, !open].map(Value::from));
    }
    assert_eq!(page.value("log"), list([true, false]));
}

#[test]
fn rows_of_two_loops_over_one_list_keep_their_own_keys() {
    let content = "ScrollView(.horizontal) { Rect().frame(width: 900, height: 20) }.frame(height: 20)";
    let list_of = |key: &str| format!("ScrollView {{ List(spacing: 0) {{ for row in rows key row.{key} {{ {content} }}.rowHeight(20) }} }}.frame(height: 100)");
    let stack_of = |key: &str| format!("VStack {{ for row in rows key row.{key} {{ {content} }} }}");
    for ranks in [[101, 102], [2, 1], [1, 2]] {
        for loops in [["id", "rank"].map(list_of), ["id", "rank"].map(stack_of)] {
            let source = format!("state rows = []\nVStack {{\n{}\n{}\n}}", loops[0], loops[1]);
            let row = |at: usize| [("id", at as i64 + 1), ("rank", ranks[at])];
            let rows = list([0, 1].map(|at| language::record(row(at).map(|(name, value)| (name, value.into())))));
            let mut view = open(&source, &[("rows", rows)], [320., 240.], PLAIN);
            let strips = |view: &View| -> Vec<(InstanceId, f64)> {
                view.all(Kind::HScroll).into_iter().map(|strip| (view.identity(strip), view.offset(strip)[0])).collect()
            };
            assert_eq!(strips(&view).len(), 4);
            for (at, strip) in view.all(Kind::HScroll).into_iter().enumerate() {
                view.scroll(strip, [[10., 11., 20., 21.][at], 0.], false);
            }
            let before = strips(&view);
            let [first, second] = [0, 1].map(|at| row(at).map(|(name, value)| (name, Input::Int(value))));
            view.edit(
                "rows",
                &[
                    ListOp::Remove { key: Input::Int(1), at: None },
                    ListOp::Remove { key: Input::Int(2), at: None },
                    ListOp::Insert { at: 0, record: Input::Record(&second) },
                    ListOp::Insert { at: 1, record: Input::Record(&first) },
                ],
            );
            view.layout();
            assert_eq!(strips(&view), [before[1], before[0], before[3], before[2]], "{ranks:?} {source}");
        }
    }
}

struct Album(u64);

impl Album {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % bound
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    fn length(&mut self) -> &'static str {
        self.pick(&["40", "100", "160", "n0", "n1"])
    }

    fn flag(&mut self) -> &'static str {
        self.pick(&["b0", "b1", "b2"])
    }

    fn fill(&mut self) -> String {
        match self.below(6) {
            0 => ".fillWidth()".into(),
            1 => ".fillHeight()".into(),
            2 => format!(".frame(maxWidth: {} ? .infinity : {}).fillHeight()", self.flag(), self.length()),
            _ => ".fillWidth().fillHeight()".into(),
        }
    }

    fn sized(&mut self) -> String {
        match self.below(8) {
            0 => String::new(),
            1 => self.fill(),
            2 => format!(".frame(width: {})", self.length()),
            3 => format!(".frame(width: \"50%\").aspect({})", self.pick(&["1", "2"])),
            4 => format!(".frame(width: \"100%\", height: {})", self.length()),
            5 => format!(".frame(width: {} ? {} : nil, height: {})", self.flag(), self.length(), self.length()),
            _ => format!(".frame(width: {}, height: {})", self.length(), self.length()),
        }
    }

    fn extra(&mut self) -> String {
        let flag = self.flag();
        let hidden = format!(".hidden({flag})");
        self.pick(&["", "", ".padding(5)", ".margin(3)", ".aspect(1.5)", ".alignSelf(.bottomTrailing)", ".frame(minWidth: 60)", &hidden]).into()
    }

    fn picture(&mut self) -> String {
        let name = self.pick(&["p0", "p1", "\"large\"", "\"unknown\""]);
        let size = if self.below(5) == 0 { self.sized() } else { self.fill() };
        format!("Image({name}){size}{}", self.extra())
    }

    fn view(&mut self, depth: usize) -> String {
        if depth >= 5 || self.below(4) == 0 {
            return match self.below(5) {
                0 | 1 => self.picture(),
                2 => format!("Text(s0){}", self.extra()),
                3 => format!("Rect(){}", self.fill()),
                _ => format!("Circle(){}", self.sized()),
            };
        }
        let content = (0..=self.below(3)).map(|_| self.view(depth + 1)).collect::<Vec<_>>().join("\n");
        let stack = match self.below(8) {
            0 => "VStack(spacing: 4, alignment: .leading)".into(),
            1 => format!("HStack(spacing: 4, alignment: {})", self.pick(&[".top", ".firstBaseline"])),
            2 => return format!("Grid(columns: 2, spacing: 4) {{\n{content}\n}}{}", self.sized()),
            3 => return format!("if {} {{\n{content}\n}} else {{\n{}\n}}", self.flag(), self.view(depth + 1)),
            _ => format!("ZStack(alignment: {})", self.pick(&[".center", ".topLeading"])),
        };
        format!("{stack} {{\n{content}\n}}{}{}", self.sized(), self.extra())
    }
}

const PICTURES: LetterKind = LetterKind {
    image: |name| match name {
        "small" => [12., 8.],
        "large" => [500., 320.],
        "wide" => [240., 33.5],
        _ => [20., 20.],
    },
    baseline: Some(|_| Some(12.)),
    ..PLAIN
};

#[test]
fn random_pages_of_pictures_stand_as_new_pages() {
    for seed in 0..60_u64 {
        let mut album = Album(0x7a11_51ed_270b_0000_u64.wrapping_add(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)));
        let source = format!(
            "state n0 = 70
state n1 = 120
state b0 = true
state b1 = false
state b2 = true
state p0 = \"small\"
state p1 = \"large\"
state s0 = \"caption\"
VStack(spacing: 4, alignment: .leading) {{\n{}\n{}\n}}",
            album.view(0),
            album.view(0)
        );
        let size = [300., 400.];
        let mut view = open(&source, &[], size, PICTURES);
        let mut state: Vec<(&str, Value)> = vec![];
        for step in 0..20 {
            let name = album.pick(&["n0", "n1", "b0", "b1", "b2", "p0", "p1", "s0"]);
            let value: Value = match &name[..1] {
                "n" => album.pick(&[0, 30, 70, 120, 260]).into(),
                "b" => (album.below(2) == 0).into(),
                "p" => album.pick(&["small", "large", "wide", "unknown"]).into(),
                _ => album.pick(&["", "caption", "a caption long enough to need more than one line"]).into(),
            };
            state.retain(|(known, _)| *known != name);
            state.push((name, value.clone()));
            view.change(name, value);
            assert!(placed(&view) == placed(&open(&source, &state, size, PICTURES)), "{seed} {step} {name}\n{source}");
        }
    }
}

#[test]
fn a_wide_stack_shrinks_in_linear_time() {
    let texts = (0..20_000).map(|at| {
        let priority = if at % 3 == 0 { format!(".priority({})", at % 5) } else { String::new() };
        format!("Text(\"{}\"){priority}", "a".repeat(1 + at % 13))
    });
    let source = format!("HStack(spacing: 1) {{ {} }}", texts.collect::<Vec<_>>().join(" "));
    let start = std::time::Instant::now();
    let view = View::new(&source, &[], Opening { size: [900., 100_000.], ..CHAT });
    assert_eq!(view.all(Kind::Text).len(), 20_000);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn pixel_center_uses_the_backing_grid_or_rounds_to_whole_points() {
    let source = r#"VStack {
        HStack { Rect().frame(width: 10, height: 37); Rect().frame(width: 10, height: 30).id("device") }.pixelCenter()
        HStack { Rect().frame(width: 10, height: 37); Rect().frame(width: 10, height: 30).id("plain") }
        HStack { Rect().frame(width: 10, height: 56.5); Rect().frame(width: 10, height: 19).id("rounded") }.pixelCenter("round")
        HStack { Rect().frame(width: 10, height: 56.5); Rect().frame(width: 10, height: 19).id("fractional") }.pixelCenter()
        HStack { Rect().frame(width: 10, height: 37); Rect().frame(width: 10, height: 30).id("half") }.pixelCenter("round")
    }"#;
    let view = open(source, &[], [640., 400.], PLAIN);
    for (id, y) in [("device", 3.5), ("plain", 3.), ("rounded", 19.), ("fractional", 18.5), ("half", 4.)] {
        assert_eq!(view.frame(view.named(id))[1], y, "{id}");
    }
}

#[test]
fn pixel_center_rounds_half_points_up_on_both_axes() {
    let source = r#"VStack(spacing: 0) {
        HStack { Rect().frame(width: 16, height: 16).id("floor") }.frame(width: 201, height: 41)
        HStack { Rect().frame(width: 16, height: 16).id("round") }.frame(width: 201, height: 41).pixelCenter("round")
        VStack(alignment: .center) { Rect().frame(width: 91, height: 10); Rect().frame(width: 86, height: 10).id("line") }.pixelCenter("round")
    }"#;
    let view = open(source, &[], [300., 200.], PLAIN);
    assert_eq!(view.frame(view.named("floor"))[..2], [92., 12.]);
    assert_eq!(view.frame(view.named("round"))[..2], [93., 13.]);
    assert_eq!(view.frame(view.named("line"))[0], 3.);
}

#[test]
fn ceil_shares_rounds_up_every_flexible_child() {
    for (modifier, heights, tops) in [
        (".ceilShares()", [90., 90., 90.], [0., 98., 196.]),
        ("", [89., 90., 90.], [0., 97., 195.]),
    ] {
        let source = format!("VStack(spacing: 8) {{ Rect().grow(); Rect().grow(); Rect().grow() }}{modifier}.frame(width: 100, height: 285)");
        let view = open(&source, &[], [100., 285.], PLAIN);
        let rects = view.all(Kind::Rect);
        assert_eq!(rects.len(), 3);
        for (i, rect) in rects.iter().enumerate() {
            let [_, top, _, height] = view.frame(*rect);
            assert_eq!([top, height], [tops[i], heights[i]], "{modifier} at {i}");
        }
    }
}
