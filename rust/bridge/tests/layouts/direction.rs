use crate::{
    language::{list, record},
    view::*,
};
use loom_compiler::Value;
use loom_runtime::layout::tree::{Kind, NIL};

fn open(source: &str, state: &[(&str, Value)], size: [f64; 2], right_to_left: bool) -> View {
    View::new(source, state, Opening { size, right_to_left, ..CHAT })
}

fn left(view: &View, id: &str) -> f64 {
    let tree = view.tree();
    let mut element = view.named(id);
    let mut x = 0.;
    while element != NIL {
        let node = tree.n(element);
        if !node.kind.transparent() {
            x += node.frame.x;
        }
        if matches!(node.kind, Kind::Scroll | Kind::HScroll) && element != view.named(id) {
            x -= tree.offset(element).x;
        }
        element = node.parent;
    }
    x
}

#[test]
fn stacks_padding_and_margins_start_at_the_leading_side() {
    let source = "VStack(alignment: .leading, spacing: 0) {
    HStack(spacing: 4) {
        Rect().frame(width: 20, height: 10).id(\"a\")
        Rect().frame(width: 30, height: 10).id(\"b\")
    }.padding(leading: 6).id(\"row\")
    Rect().frame(width: 10, height: 10).margin(leading: 3).id(\"m\")
    Spacer()
}";
    for (right_to_left, places) in [(false, [6., 30., 3.]), (true, [74., 40., 87.])] {
        let mut view = open(source, &[], [100., 60.], right_to_left);
        assert_eq!(["a", "b", "m"].map(|id| left(&view, id)), places);
        for (turned, places) in [(!right_to_left, [[74., 40., 87.], [6., 30., 3.]]), (right_to_left, [[6., 30., 3.], [74., 40., 87.]])] {
            view.surface.right_to_left = turned;
            view.layout();
            assert_eq!(["a", "b", "m"].map(|id| left(&view, id)), places[usize::from(right_to_left)]);
        }
    }
}

#[test]
fn a_view_with_its_own_direction_keeps_its_order_and_a_stack_turns_its_alignment() {
    let own = "VStack(alignment: .leading, spacing: 0) {
    HStack(spacing: 0) {
        Rect().frame(width: 20, height: 10).id(\"a\")
        Rect().frame(width: 30, height: 10).id(\"b\")
    }.layoutDirection(.leftToRight)
    Spacer()
}";
    let view = open(own, &[], [100., 60.], true);
    assert_eq!(["a", "b"].map(|id| left(&view, id)), [50., 70.]);
    let layered = "ZStack(alignment: .leading) {
    Rect().frame(width: 20, height: 10).id(\"lead\")
    Rect().frame(width: 10, height: 10).alignSelf(.trailing).id(\"trail\")
}.frame(width: 100, height: 60)";
    for (right_to_left, places) in [(false, [0., 90.]), (true, [80., 0.])] {
        let view = open(layered, &[], [100., 60.], right_to_left);
        assert_eq!(["lead", "trail"].map(|id| left(&view, id)), places);
    }
}

#[test]
fn a_strip_opens_at_its_leading_side() {
    let source = "ScrollView(.horizontal) {
    HStack(spacing: 0) {
        Rect().frame(width: 100, height: 10).id(\"first\")
        Rect().frame(width: 200, height: 10)
    }
}.frame(width: 100, height: 10).id(\"s\")";
    for (right_to_left, offset) in [(false, 0.), (true, 200.)] {
        let view = open(source, &[], [100., 60.], right_to_left);
        assert_eq!(view.offset(view.named("s")), [offset, 0.]);
        assert_eq!(view.frame(view.named("first")), [offset, 0., 100., 10.]);
    }
}

#[test]
fn turning_an_open_page_keeps_the_row_of_a_list() {
    let source = "ScrollView {
    VStack(spacing: 0) {
        for row in range(0, 30) {
            HStack(spacing: 0) {
                Rect().frame(width: 30, height: 20).id(\"row\" + str(row))
                Spacer()
            }.fillWidth()
        }
    }
}.frame(width: 100, height: 80).id(\"list\")";
    let mut view = open(source, &[], [100., 80.], false);
    view.scroll_to(100.);
    for (turned, x) in [(false, 0.), (true, 70.), (false, 0.)] {
        view.surface.right_to_left = turned;
        view.layout();
        assert_eq!(view.visible(view.named("list"))["row5"], [x, 0., 30., 20.]);
    }
}

#[test]
fn rows_are_mirrored_and_a_long_strip_builds_those_at_its_right_end() {
    let rows = "state items = [1, 2, 3]
ScrollView {
    List {
        for i in items key i {
            HStack(spacing: 0) {
                Text(\"\\(i)\").id(\"label-\\(i)\")
                Spacer()
                Rect().frame(width: 10, height: 10).id(\"dot-\\(i)\")
            }.frame(height: 20)
        }
    }
}.frame(height: 80)";
    let view = open(rows, &[], [100., 80.], true);
    assert_eq!(left(&view, "dot-2"), 0.);
    assert!(left(&view, "label-2") > 80.);
    let strip = "state items = []
ScrollView(.horizontal) {
    List(.horizontal, spacing: 4) {
        for item in items key item.id { Rect().frame(width: 60).fillHeight().id(\"cell-\\(item.id)\") }
    }
}.frame(width: 400, height: 80).id(\"strip\")";
    let items = list((0..10_000).map(|id| record([("id", id.into())])));
    let view = open(strip, &[("items", items)], [400., 80.], true);
    let built = view.rows(0);
    assert!(built.len() < 40 && built.contains(&0) && built.contains(&5), "{built:?}");
    assert_eq!(["cell-0", "cell-1"].map(|id| left(&view, id)), [340., 276.]);
}

#[test]
fn page_direction_keeps_horizontal_offsets_and_edges_relative_to_leading() {
    use loom_runtime::session::{Event, Input};
    let source = r#"import scroll
state y = -1
state g = null
ScrollView(.horizontal, offset: $y) {
    HStack(spacing: 0) {
        Rect().fill("red").frame(width: 100, height: 10).id("first")
        Rect().fill("blue").frame(width: 40, height: 10).id("second")
        Rect().fill("red").frame(width: 160, height: 10)
    }
}.frame(width: 100, height: 10).geometry($g).id("s")
on edge(name) { scroll.to("s", name, false) }
on item(name) { scroll.to("second", name, false) }
on by(points) { scroll.by("s", points, false) }"#;
    for right_to_left in [false, true] {
        let opening = Opening { right_to_left, trust: loom_runtime::model::Trust::Untrusted, size: [100., 60.], ..CHAT };
        let mut view = View::new(source, &[], opening);
        let check = |view: &View, leading: i64| {
            let x = if right_to_left { 200 - leading } else { leading };
            assert_eq!(view.offset(view.named("s"))[0], x as f64);
            assert_eq!(view.value("y").as_double(), Some(leading as f64));
            let geometry = view.value("g");
            let fields = geometry.as_record().unwrap();
            assert_eq!(fields.get("x").unwrap().as_double(), Some(leading as f64));
            assert_eq!(fields.get("fromTrailing").unwrap().as_double(), Some((200 - leading) as f64));
        };
        check(&view, 0);
        for (handler, argument, leading) in [
            ("edge", Input::Text("trailing"), 200),
            ("by", Input::Int(-50), 150),
            ("edge", Input::Text("leading"), 0),
            ("item", Input::Text("leading"), 100),
            ("item", Input::Text("trailing"), 40),
        ] {
            let event = Event::Handler(handler, &[argument]);
            view.page.step(&[event], &[], view.surface, &mut view.letters).unwrap();
            check(&view, leading);
        }
    }
}

#[test]
fn page_direction_is_visible_to_document_text() {
    let source = r#"VStack { Text(env.rtl ? "right" : "left").id("t") }"#;
    for (rtl, expected) in [(false, "left"), (true, "right")] {
        let page = open(source, &[("env.rtl", rtl.into())], [100., 60.], rtl);
        assert_eq!(page.property_of("t"), expected);
    }
}
