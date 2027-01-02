use super::stage::{Stage, ease, eased, near, numbers, within};
use loom_runtime::session::Input::{Bool, Double, Int, List, Text};

const BLUE: [f64; 4] = [0., 0., 1., 1.];
const LIST: &str = r##"
    state items = [1, 2, 3]
    state tall = false
    state tint = "#ff0000"
    state shift = 0
    ZStack(alignment: .topLeading) { ScrollView { List(spacing: 0) { for item in items key item {
        Rect().fill(tint).frame(height: tall && item == 1 ? 50 : 20).fillWidth().opacity(tint == "#ff0000" ? 1 : 0.5).id("\(item)")
    } } }.fillWidth().height(80).offset(x: shift).id("scroll")
    Rect().frame(width: 20, height: 20).margin(leading: shift).id("box") }.fillWidth().fillHeight()
"##;

impl Stage {
    fn placed(&self, name: &str) -> f64 {
        let at = self.instance(name) as usize;
        self.page(|live| {
            let layout = live.page.snapshot().unwrap().layout;
            layout.layout.tree.n(layout.element(at).unwrap()).frame.y
        })
    }
}

fn structural(source: &str) -> Stage {
    Stage::ready(&format!("meta structuralAnimation = 1\n{source}"))
}

fn all(count: i64) -> String {
    format!("{:?}", (1..=count).collect::<Vec<_>>())
}

fn column(state: &str, views: &str) -> String {
    format!("{state}\nZStack(alignment: .topLeading) {{ VStack(spacing: 0) {{ {views} }} }}.fillWidth().fillHeight()")
}

#[test]
fn suppressed_rows_take_their_new_places_without_requesting_frames() {
    let source = r#"meta structuralAnimation = 1
        state items = [1, 2, 3]
        ScrollView { List(spacing: 0) { for item in items key item {
            Rect().frame(height: 20).fillWidth().id("\(item)")
        } } }.fillWidth().height(80).id("scroll")"#;
    let items = numbers([9, 1, 2, 3]);
    for suppress in [false, true] {
        let mut stage = Stage::open(source);
        stage.ask(&[Text("rowMoves"), Int(if suppress { 2 } else { 0 }), loom_runtime::session::Input::Null]);
        assert_eq!(stage.draw(0., &[]), None);
        let first = stage.draw(1., &[("items", List(&items))]);
        let middle = stage.draw(1.5, &[]);
        let top = stage.look("1").frame.y;
        if suppress {
            within(top, 20., 1e-6);
        } else {
            within(top, 20. * eased(0.5), 1e-6);
            assert!(top > 0. && top < 20.);
        }
        assert_eq!((first.is_none(), middle.is_none()), (suppress, suppress), "{first:?} {middle:?} {top}");
        let part = if suppress { 1. } else { eased(0.5) };
        for (row, from) in [("1", 0.), ("2", 20.), ("3", 40.)] {
            within(stage.look(row).frame.y, from + 20. * part, 1e-6);
        }
        if suppress {
            stage.animate(ease(1.));
            let more = numbers([8, 9, 1, 2, 3]);
            assert!(stage.draw(2., &[("items", List(&more))]).is_some());
            assert_eq!((stage.look("1").frame.y, stage.placed("1")), (20., 40.));
            assert!(stage.draw(2.5, &[]).is_some());
            within(stage.look("1").frame.y, 20. + 20. * eased(0.5), 1e-6);
            assert_eq!(stage.draw(3., &[]), None);
            assert_eq!(stage.look("1").frame.y, 40.);
        }
    }
}

#[test]
fn rows_slide_when_a_row_is_added_removed_or_resized() {
    let (added, removed) = (numbers([1, 9, 2, 3]), numbers([2, 3]));
    for (change, from, to) in [(("items", List(&added)), 20., 40.), (("items", List(&removed)), 20., 0.), (("tall", Bool(true)), 20., 50.)] {
        let mut stage = structural(LIST);
        assert!(stage.draw(1., &[change]).is_some());
        assert_eq!((stage.look("2").frame.y, stage.placed("2")), (from, to));
        assert!(stage.draw(1.5, &[]).is_some());
        near(stage.look("2").frame.y, from + (to - from) * eased(0.5));
        assert_eq!(stage.draw(2., &[]), None);
        assert_eq!(stage.look("2").frame.y, to);
        assert_eq!(stage.draw(3., &[]), None);
        assert!(!stage.look("2").covers);
    }
}

#[test]
fn every_old_row_starts_where_it_was_when_a_row_comes_above() {
    let mut stage = structural(LIST);
    stage.draw(1., &[("items", List(&numbers([9, 1, 2, 3])))]);
    let rows = ["1", "2", "3"];
    assert_eq!(
        rows.map(|row| (stage.look(row).frame.y, stage.placed(row))),
        [(0., 20.), (20., 40.), (40., 60.)]
    );
    assert_eq!((stage.look("9").frame.y, stage.placed("9")), (0., 0.));
}

#[test]
fn a_growing_row_changes_its_height_with_the_rows_below() {
    let mut stage = structural(LIST);
    stage.draw(1., &[("tall", Bool(true))]);
    stage.draw(1.5, &[]);
    let row = stage.look("1").frame;
    near(row.y, 0.);
    near(row.height, 20. + 30. * eased(0.5));
    near(stage.look("2").frame.y, row.y + row.height);
}

#[test]
fn a_structural_update_animates_only_place_and_size() {
    let mut stage = structural(LIST);
    stage.draw(1., &[("items", List(&numbers([9, 1, 2, 3]))), ("tint", Text("#0000ff"))]);
    stage.draw(1.5, &[]);
    let row = stage.look("1");
    near(row.frame.y, 20. * eased(0.5));
    assert_eq!((row.opacity, row.fill), (0.5, BLUE));
}

#[test]
fn other_updates_apply_at_once_in_a_structural_document() {
    let mut stage = structural(LIST);
    assert_eq!(stage.draw(1., &[("tint", Text("#0000ff"))]), None);
    assert_eq!(stage.draw(2., &[("shift", Int(50))]), None);
    assert_eq!(stage.look("box").frame.x, 50.);
    assert!(stage.draw(3., &[("tall", Bool(true))]).is_some());
    assert_eq!(stage.draw(5., &[("shift", Int(0))]), None);
}

#[test]
fn rows_jump_without_a_structural_duration_and_slide_with_the_one_of_the_host() {
    let items = numbers([9, 1, 2, 3]);
    let change = [("items", List(&items))];
    for seconds in ["", "meta structuralAnimation = 0\n"] {
        let mut stage = Stage::ready(&format!("{seconds}{LIST}"));
        assert_eq!(stage.draw(1., &change), None);
        assert_eq!(stage.look("1").frame.y, 20.);
    }
    let mut host = Stage::ready(LIST);
    super::queries::query(host.id, &[Text("structuralAnimation"), Double(1.)]).unwrap();
    assert!(host.draw(1., &change).is_some());
    assert_eq!(host.look("1").frame.y, 0.);
}

#[test]
fn children_of_a_stack_make_room() {
    let mut stage = structural(&column("state on = false\nstate gone = true", r#"if on { Rect().frame(width: 40, height: 20).id("new") }; Rect().frame(width: 40, height: 20).hidden(gone).id("back"); Rect().frame(width: 40, height: 20).id("box")"#));
    stage.draw(1., &[("on", Bool(true))]);
    assert_eq!(["box", "new"].map(|name| stage.look(name).frame.y), [0.; 2]);
    stage.draw(1.5, &[]);
    near(stage.look("box").frame.y, 20. * eased(0.5));
}

#[test]
fn a_structural_update_does_not_animate_borders_and_shadows() {
    let mut stage = structural(&column("state on = false\nstate more = false", r##"
        if on { Rect().frame(width: 40, height: 20) }
        if more { Rect().frame(width: 40, height: 20) }
        Rect().frame(width: 40, height: 20).border("#000000", top: more ? 12 : on ? 8 : 4).shadow(color: "#000000", radius: more ? 20 : on ? 12 : 4, x: 0, y: 0, opacity: more ? 1 : on ? 0.75 : 0.25).id("box")
        Path(more ? "M0 0 L80 0" : on ? "M0 0 L40 0" : "M0 0 L0 40").contentMode("original").border("#000000", 2).stroke(start: 0, end: more ? 0.5 : on ? 1 : 0.25).frame(width: 40, height: 40).id("line")
    "##));
    let mut from = 0.;
    for (name, time, to, radius, opacity) in [("on", 1., 20., 12., 0.75), ("more", 1.5, 40., 20., 1.)] {
        assert!(stage.draw(time, &[(name, Bool(true))]).is_some());
        stage.draw(time + 0.25, &[]);
        let (look, line) = (stage.look("box"), stage.look("line"));
        near(look.frame.y, from + (to - from) * eased(0.25));
        assert_eq!((look.side, look.shadow_radius, look.shadow_opacity), (None, Some(radius), Some(opacity)));
        assert_eq!((line.path, line.trim), (None, None));
        from = to * eased(0.5);
    }
}

#[test]
fn a_returning_view_starts_in_place_in_a_structural_update() {
    let mut stage = structural(&column("state on = false\nstate gone = false", r#"if on { Rect().frame(width: 40, height: 20) }; Rect().frame(width: 40, height: 20).hidden(gone).id("back"); Rect().frame(width: 40, height: 20).id("box")"#));
    stage.draw(1., &[("gone", Bool(true))]);
    assert_eq!(stage.draw(3., &[]), None);
    stage.draw(4., &[("gone", Bool(false)), ("on", Bool(true))]);
    assert_eq!(["back", "box"].map(|name| stage.look(name).frame.y), [20., 0.]);
}

#[test]
fn a_returning_component_starts_in_place_and_moves_in_the_next_update() {
    let back = r#"Rect().frame(width: 40, height: 20).id("back")"#;
    for body in [back.to_owned(), format!("if parts > 0 {{ {back} }}"), format!("for part in range(parts) key part {{ {back} }}"), format!("let part = parts\n{back}")] {
        let state = format!("state on = false\nstate gone = false\nstate parts = 1\ncomponent Card() {{ {body} }}");
        let mut stage = structural(&column(&state, "if on { Rect().frame(width: 40, height: 20) }; Card().hidden(gone)"));
        stage.draw(1., &[("gone", Bool(true))]);
        assert_eq!(stage.draw(3., &[]), None, "{body}");
        stage.draw(4., &[("gone", Bool(false)), ("on", Bool(true))]);
        assert_eq!(stage.look("back").frame.y, 20., "{body}");
        assert_eq!(stage.draw(6., &[]), None, "{body}");
        stage.draw(7., &[("on", Bool(false))]);
        assert_eq!(stage.look("back").frame.y, 20., "{body}");
        assert_eq!(stage.draw(9., &[]), None, "{body}");
        assert_eq!(stage.look("back").frame.y, 0., "{body}");
    }
}

#[test]
fn a_structural_update_during_another_one_goes_on_from_what_is_shown() {
    let mut stage = structural(LIST);
    stage.draw(1., &[("items", List(&numbers([9, 1, 2, 3])))]);
    stage.draw(1.5, &[("items", List(&numbers([1, 2, 3]))), ("tint", Text("#0000ff"))]);
    let shown = 20. * eased(0.5);
    let row = stage.look("1");
    near(row.frame.y, shown);
    assert_eq!(row.opacity, 0.5);
    stage.draw(2., &[]);
    near(stage.look("1").frame.y, shown * (1. - eased(0.5)));
    assert_eq!(stage.draw(2.5, &[]), None);
    assert_eq!(stage.look("1").frame.y, 0.);
}

#[test]
fn the_animation_of_a_row_and_of_the_host_win_over_the_structural_one() {
    let mut own = structural(r#"state items = [1, 2]
        ZStack(alignment: .topLeading) { List(spacing: 0) { for item in items key item { Rect().frame(height: 20).fillWidth().animation(duration: 2, curve: "linear").id("\(item)") } } }.fillWidth().fillHeight()"#);
    own.draw(1., &[("items", List(&numbers([9, 1, 2])))]);
    own.draw(1.5, &[]);
    near(own.look("1").frame.y, 5.);
    let mut asked = structural(LIST);
    asked.animate(ease(2.));
    asked.draw(1., &[("items", List(&numbers([9, 1, 2, 3]))), ("tint", Text("#0000ff"))]);
    asked.draw(2., &[]);
    let row = asked.look("1");
    near(row.frame.y, 20. * eased(0.5));
    near(row.opacity, 1. - 0.5 * eased(0.5));
}

#[test]
fn an_update_and_an_earlier_structural_one_between_two_frames_both_run() {
    let mut stage = Stage::ready(&format!("meta structuralAnimation = 0.5\n{LIST}"));
    stage.set("items", List(&numbers([9, 1, 2, 3])));
    stage.place();
    stage.animate(ease(1.));
    stage.draw(1., &[("shift", Int(50))]);
    assert_eq!(stage.look("1").frame.y, 0.);
    stage.draw(1.5, &[]);
    near(stage.look("1").frame.y, 20. * eased(0.5));
    near(stage.look("box").frame.x, 50. * eased(0.5));
}

#[test]
fn plain_views_are_drawn_where_the_update_moves_them() {
    let source = r#"state on = false
        ZStack(alignment: .topLeading) { VStack(spacing: 0, alignment: .leading) { if on { Rect().frame(width: 20, height: 40) }; HStack(spacing: 0) { Image("face").frame(width: 20, height: 20) } } }.fillWidth().fillHeight()"#;
    for asked in [true, false] {
        let mut stage = if asked { Stage::ready(source) } else { structural(source) };
        stage.draw(0., &[]);
        assert_eq!(stage.pictures()["face"].y, 0.);
        if asked {
            stage.animate(ease(1.));
        }
        stage.draw(1., &[("on", Bool(true))]);
        assert_eq!(stage.pictures()["face"].y, 0.);
        stage.draw(1.5, &[]);
        near(stage.pictures()["face"].y, 40. * eased(0.5));
        stage.draw(2., &[]);
        assert_eq!(stage.pictures()["face"].y, 40.);
    }
}

#[test]
fn structural_updates_between_two_frames_start_from_the_last_frame() {
    let mut stage = structural(LIST);
    for items in [&[9, 1, 2, 3][..], &[8, 9, 1, 2, 3]] {
        stage.set("items", List(&numbers(items.iter().copied())));
        stage.place();
    }
    stage.draw(1., &[]);
    assert_eq!(stage.look("1").frame.y, 0.);
    stage.draw(1.5, &[]);
    near(stage.look("1").frame.y, 40. * eased(0.5));
}

#[test]
fn a_structural_update_keeps_an_earlier_animated_one() {
    let mut stage = structural(LIST);
    stage.animate(ease(1.));
    stage.set("tint", Text("#0000ff"));
    stage.place();
    stage.draw(1., &[("items", List(&numbers([9, 1, 2, 3])))]);
    stage.draw(1.5, &[]);
    let row = stage.look("1");
    near(row.opacity, 1. - 0.5 * eased(0.5));
    near(row.frame.y, 20. * eased(0.5));
}

#[test]
fn a_growing_field_moves_what_is_below_it() {
    for (view, moves) in [("TextField(\"\")", true), ("Rect()", false)] {
        let mut stage = structural(&format!(r#"state tall = false
            ZStack(alignment: .topLeading) {{ VStack(spacing: 0, alignment: .leading) {{ {view}.frame(width: 100, height: tall ? 60 : 30); Rect().frame(width: 40, height: 20).id("box") }} }}.fillWidth().fillHeight()"#));
        assert_eq!(stage.draw(1., &[("tall", Bool(true))]).is_some(), moves, "{view}");
        stage.draw(1.5, &[]);
        near(stage.look("box").frame.y, if moves { 30. + 30. * eased(0.5) } else { 60. });
    }
}

#[test]
fn rows_slide_in_and_out_of_the_window() {
    let mut stage = structural(&format!(r#"state items = {}
        ScrollView {{ List(spacing: 0) {{ for item in items key item {{ Image("\(item)").frame(width: 20, height: 20) }} }} }}.fillWidth().fillHeight()"#, all(6)));
    let whole = std::mem::replace(&mut stage.size, [200., 60.]);
    stage.draw(0., &[]);
    assert_eq!(stage.pictures()["3"].y, 40.);
    stage.draw(1., &[("items", List(&numbers((7..=9).chain(1..=6))))]);
    assert_eq!(stage.pictures()["3"].y, 40.);
    stage.draw(1.1, &[]);
    near(stage.pictures()["3"].y, 40. + 60. * eased(0.1));
    stage.size = whole;
    assert_eq!(stage.draw(3., &[]), None);
    stage.size = [200., 60.];
    stage.draw(3., &[]);
    stage.draw(4., &[("items", List(&numbers(1..=6)))]);
    assert_eq!(stage.pictures()["1"].y, 60.);
    stage.draw(4.5, &[]);
    near(stage.pictures()["1"].y, 60. - 60. * eased(0.5));
}

#[test]
fn a_new_row_from_a_recycled_one_appears_in_place() {
    let mut stage = Stage::ready(&format!(r#"meta structuralAnimation = 1
        state items = {}
        ScrollView {{ List(spacing: 0) {{ for item in items key item {{ ZStack {{ Rect().frame(width: 20, height: 20) }}.frame(height: 20).fillWidth().id("\(item)") }} }} }}.fillWidth().fillHeight().id("scroll")"#, all(400)));
    for (time, offset) in [(1., 2000.), (2., 4000.), (3., 0.)] {
        stage.scroll("scroll", offset);
        stage.draw(time, &[]);
    }
    stage.draw(4., &[("items", List(&numbers([1, 2, 901, 902, 903].into_iter().chain(3..=400))))]);
    assert_eq!(["901", "902", "903"].map(|name| stage.look(name).moves), [false; 3]);
    assert_eq!(["901", "3"].map(|name| stage.look(name).frame.y), [40.; 2]);
}

#[test]
fn scrolling_and_a_new_window_size_do_not_start_a_structural_animation() {
    let mut stage = Stage::ready(r#"meta structuralAnimation = 1
        state shift = 0
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 10 + shift); List(spacing: 0) { for row in range(400) key row {
            Rect().frame(height: 20 + row % 3 * 7).fillWidth().id("\(row)")
        } } } }.scrollIndicators(false).fillWidth().fillHeight().id("scroll")"#);
    for frame in 1..=20 {
        stage.scroll("scroll", f64::from(frame) * 210.);
        assert_eq!(stage.draw(f64::from(frame) / 60., &[]), None, "{frame}");
    }
    assert_eq!(stage.draw(1., &[("shift", Int(5))]), None);
    stage.size = [150., 120.];
    assert_eq!(stage.draw(2., &[]), None);
}

#[test]
fn a_view_in_a_held_row_moves_only_inside_it() {
    let mut stage = Stage::ready(&format!(r#"meta structuralAnimation = 1
        state items = {}
        state low = false
        ScrollView {{ List(spacing: 0) {{ for item in items key item {{ ZStack(alignment: .topLeading) {{ Image("\(item)").frame(width: 20, height: 20).margin(top: low ? 4 : 0) }}.frame(height: 24).fillWidth() }} }} }}.fillWidth().fillHeight().id("scroll")"#, all(30)));
    stage.scroll("scroll", 120.);
    stage.draw(0.5, &[]);
    assert_eq!(stage.pictures()["6"].y, 0.);
    stage.draw(1., &[("items", List(&numbers([91, 92].into_iter().chain(1..=30)))), ("low", Bool(true))]);
    within(stage.pictures()["6"].y, 0., 0.02);
    for (time, y) in [(1.5, 4. * eased(0.5)), (2., 4.)] {
        stage.draw(time, &[]);
        within(stage.pictures()["6"].y, y, 0.02);
    }
}

#[test]
fn a_list_in_a_held_row_keeps_its_own_place() {
    let mut stage = Stage::ready(&format!(r#"meta structuralAnimation = 1
        state items = {}
        state inner = {}
        ScrollView {{ List(spacing: 0) {{ for item in items key item {{
            if item == 7 {{ ScrollView {{ List(spacing: 0) {{ for item in inner key item {{ Image("s\(item)").frame(width: 20, height: 20) }} }} }}.fillWidth().frame(height: 40).id("inner") }} else {{ Image("\(item)").frame(width: 20, height: 20) }}
        }} }} }}.fillWidth().fillHeight().id("scroll")"#, all(30), all(10)));
    stage.scroll("scroll", 100.);
    stage.draw(0.5, &[]);
    stage.scroll("inner", 160.);
    stage.draw(0.5, &[]);
    assert_eq!(stage.pictures()["s9"].y, 20.);
    let (items, inner) = (numbers([91, 92].into_iter().chain(1..=30)), numbers(3..=10));
    let changes = [("items", List(&items)), ("inner", List(&inner))];
    for (time, changes) in [(1., &changes[..]), (1.5, &[]), (2., &[])] {
        stage.draw(time, changes);
        let drawn = stage.pictures();
        within(drawn["s9"].y, 20., 0.02);
        within(drawn["s10"].y, 40., 0.02);
    }
}

#[test]
fn list_move_slides_the_visible_row_on_the_axis_of_its_list() {
    use loom_runtime::session::Input::Null;
    for (axis, list, width, height, backdrop) in [
        ("vertical", "List", 40, 20, Null),
        ("horizontal", "HList", 20, 40, Text("card")),
    ] {
        let (cell_width, cell_height) = if list == "List" { (100, 20) } else { (20, 100) };
        let mut page = Stage::open(&format!(r##"
            meta structuralAnimation = 0.4
            state rows = range(60)
            ScrollView(.{axis}) {{
                {list}(spacing: 0) {{
                    for row in rows key row {{
                        ZStack {{ Rect().fill("#ff0000").frame(width: {width}, height: {height}) }}
                            .frame(width: {cell_width}, height: {cell_height}).id("row" + str(row))
                    }}
                }}
            }}.frame(width: 100, height: 100)
        "##));
        page.size = [100., 100.];
        page.on_mac = true;
        page.draw(0., &[]);
        assert_eq!(page.ask(&[Text("rowMoves"), Int(1), backdrop]), [1]);
        let change = [Int(4), Int(3), Int(1), Null];
        let changes = [List(&change)];
        let event = [Int(7), Int(0), Null, Null, List(&changes), Int(11), Double(0.4), Double(0.), Text("easeOut"), List(&[])];
        page.ask(&[Text("send"), Double(1.), List(&event)]);
        let position = |page: &Stage, id| {
            let frame = page.look(id).frame;
            if list == "List" { frame.y } else { frame.x }
        };
        page.draw(1., &[]);
        within(position(&page, "row3"), 60., 1.);
        page.draw(1.12, &[]);
        let mid = position(&page, "row3");
        assert!(mid > 20. && mid < 60., "{axis} {mid}");
        page.draw(1.401, &[]);
        assert_eq!(position(&page, "row3"), 20.);
        assert_eq!(position(&page, "row1"), 40.);
    }
}

#[test]
fn renderer_insertion_slides_the_row_and_grows_its_card_without_fading_the_new_color() {
    for (duration, body) in [
        (0., r#"VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40) }; Rect().frame(width: 100, height: 40).fill(.accent).id("below") }"#),
        (0.2, r#"VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40).fill(.accent) }; Rect().frame(width: 100, height: 40).fill(show ? .accent : .separator).id("below") }"#),
        (0.2, r#"List(spacing: 0) { if show { Text("new").frame(height: 40) }; Text("row").frame(height: 40).fillWidth().id("below") }"#),
    ] {
        let mut stage = Stage::open(&format!("state show = false\n{body}"));
        stage.size = [300.; 2];
        stage.draw(0., &[]);
        super::queries::query(stage.id, &[Text("structuralAnimation"), Double(duration)]).unwrap();
        let before = stage.look("below");
        assert_eq!(stage.draw(1., &[("show", Bool(true))]).is_some(), duration > 0.);
        let start = stage.look("below");
        stage.draw(1.1, &[]);
        let middle = stage.look("below");
        stage.draw(1.2, &[]);
        let end = stage.look("below");
        assert!(end.frame.y > before.frame.y, "{body}");
        near(start.frame.y, if duration == 0. { end.frame.y } else { before.frame.y });
        near(middle.frame.y, start.frame.y + (end.frame.y - start.frame.y) * eased(0.5));
        assert_eq!(start.fill, end.fill);
        assert_eq!(middle.fill, end.fill);
    }
    let mut card = Stage::open(r#"state show = false
        VStack(spacing: 0) { VStack(spacing: 0) {
            Rect().frame(width: 100, height: 40)
            if show { Rect().frame(width: 100, height: 40) }
        }.background(.card).cornerRadius(10).clip().id("card") }"#);
    card.size = [300.; 2];
    card.draw(0., &[]);
    super::queries::query(card.id, &[Text("structuralAnimation"), Double(0.2)]).unwrap();
    card.draw(1., &[("show", Bool(true))]);
    near(card.look("card").frame.height, 40.);
    card.draw(1.1, &[]);
    near(card.look("card").frame.height, 40. + 40. * eased(0.5));
    card.draw(1.2, &[]);
    near(card.look("card").frame.height, 80.);
}

#[test]
fn renderer_explicit_animation_reaches_row_opacity_and_position() {
    for flat in [true, false] {
        let mut stage = Stage::open(if flat {
            r#"meta structuralAnimation = 0.2
            state dim = false
            List { Text("Row").opacity(dim ? 0.25 : 1).onTap { withAnimation(0.3) { dim = !dim } }.id("row") }"#
        } else {
            r#"meta structuralAnimation = 0.2
            state dim = false
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40).fill(.accent).onTap { withAnimation(0.3) { dim = !dim } }.id("button")
                if dim { Rect().frame(width: 100, height: 40) }
                Rect().frame(width: 100, height: 40).opacity(dim ? 0.5 : 1).fill(.accent).id("row")
            }"#
        });
        stage.size = [300.; 2];
        stage.draw(0., &[]);
        if flat { assert_eq!(stage.draw(1., &[("dim", Bool(true))]), None); }
        let start = stage.look("row");
        let button = stage.look(if flat { "row" } else { "button" }).frame;
        stage.click([button.x + button.width / 2., button.y + button.height / 2.]);
        stage.draw(stage.time, &[]);
        let now = stage.time;
        let (from, to) = if flat { (0.25, 1.) } else { (1., 0.5) };
        assert_eq!(start.opacity, from);
        stage.draw(now + 0.15, &[]);
        assert!((from.min(to)..from.max(to)).contains(&stage.look("row").opacity));
        let middle = stage.look("row");
        if !flat { assert!(middle.frame.y > start.frame.y); }
        stage.draw(now + 0.299, &[]);
        assert_ne!(stage.look("row").opacity, to);
        stage.draw(now + 0.3, &[]);
        near(stage.look("row").opacity, to);
        if !flat { assert!(stage.look("row").frame.y > middle.frame.y); }
    }
}

#[test]
fn renderer_titled_button_defaults_yield_to_explicit_modifiers() {
    use loom_runtime::model::Value;
    let mut stage = Stage::open(r#"state off = true
        HStack {
            Button("Default") { }.id("default")
            Button("Styled") { }.background(.secondary).cornerRadius(2).id("styled")
            Button("Off") { }.disabled(off).id("off")
            Button { Text("Label") }.onTap { }.id("label")
        }"#);
    stage.size = [600., 100.];
    stage.draw(0., &[]);
    let [plain, styled, label] = ["default", "styled", "label"].map(|name| stage.instance(name) as usize);
    stage.page(|live| {
        let snapshot = live.page.snapshot().unwrap();
        let session = snapshot.session;
        let instances = session.instances();
        let property = |at: usize, key| instances[at].properties.slice(session.properties()).unwrap().iter().rev().find(|p| p.key == key).map(|p| p.value);
        let name = |at, key| match property(at, key) {
            Some(Value::String(id)) => Some(session.values().string(id).unwrap()),
            _ => None,
        };
        assert_eq!(name(plain, 17), Some("accent"));
        assert_eq!(name(plain, 18), Some("accentText"));
        assert_ne!(name(styled, 17), name(plain, 17));
        assert!(property(label, 17).is_none());
        let title = instances.iter().position(|item| item.parent == Some(plain as u32)).unwrap();
        assert!(matches!(property(title, 27), Some(Value::Int(1))));
        let height = |at| snapshot.layout.layout.tree.n(snapshot.layout.element(at).unwrap()).frame.height;
        within(height(plain), height(title).ceil() + 12., 1.);
    });
    assert_eq!(stage.look("default").radii, [8.; 4]);
    assert_eq!(stage.look("styled").radii, [2.; 4]);
    assert_eq!(stage.look("default").opacity, 1.);
    assert_eq!(stage.look("off").opacity, 0.5);
    stage.draw(1., &[("off", Bool(false))]);
    assert_eq!(stage.look("off").opacity, 1.);
}
