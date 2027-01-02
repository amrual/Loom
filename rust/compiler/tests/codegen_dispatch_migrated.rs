#![forbid(unsafe_code)]

use loom_compiler::libraries::Libraries;
use loom_compiler::{CompileError, Compiled, Node, NodeKind, Options, PropKey, Trust, compile};

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    compile(source, &Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    })
}

fn first_child(source: &str, kind: NodeKind) -> Node {
    compiled(source)
        .unwrap_or_else(|error| panic!("{source}: {error}"))
        .document.nodes.into_iter()
        .find(|node| node.kind == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} in {source}"))
}

fn error_message(source: &str) -> String {
    compiled(source).err().unwrap_or_else(|| panic!("expected a compile error: {source}")).message
}

#[test]
fn on_change_with_and_without_of_label_dispatch_distinctly() {
    let of_node = first_child(r#"state value = 0
state hits = 0
Text("x").onChange(of: value) { hits += 1 }"#, NodeKind::Text);
    assert!(of_node.props.iter().any(|prop| prop.key == PropKey::ChangeOf));
    assert!(of_node.props.iter().any(|prop| prop.key == PropKey::OnChangeOf));
    assert!(!of_node.props.iter().any(|prop| prop.key == PropKey::OnChange));

    let plain_node = first_child(r#"state value = ""
state hits = 0
TextField(text: $value).onChange { hits += 1 }"#, NodeKind::TextField);
    assert!(plain_node.props.iter().any(|prop| prop.key == PropKey::OnChange));
    assert!(!plain_node.props.iter().any(|prop| prop.key == PropKey::ChangeOf));
    assert!(!plain_node.props.iter().any(|prop| prop.key == PropKey::OnChangeOf));

    assert_eq!(error_message("state a = 0\nText(\"x\").onChange(of: a)"),
        ".onChange(of: value) { … } takes one value and one action block, which reads newValue and oldValue");
}

#[test]
fn list_and_scroll_view_axes() {
    for (view, vertical, horizontal) in [("List", NodeKind::List, NodeKind::Hlist), ("ScrollView", NodeKind::Scroll, NodeKind::Hscroll)] {
        let _ = first_child(&format!("{view}(.horizontal) {{ Rect() }}"), horizontal);
        let _ = first_child(&format!("{view}(axis: \"vertical\") {{ Rect() }}"), vertical);
        let _ = first_child(&format!("{view}(axis: \"horizontal\") {{ Rect() }}"), horizontal);
        for argument in [".diagonal", "axis: 1", "axis: \"diagonal\""] {
            assert_eq!(error_message(&format!("{view}({argument}) {{ Rect() }}")),
                format!("{view} axis must be .horizontal or .vertical"));
        }
    }
    assert_eq!(error_message("ScrollView(reveal: 1) { Rect() }"), "reveal: needs ScrollView(.horizontal)");
}

#[test]
fn adjustable_requires_both_labelled_blocks() {
    for modifier in [
        ".accessibilityAdjustable(increment: { size += 0.1 })",
        ".accessibilityAdjustable { size += 0.1 }",
        ".accessibilityAdjustable(increment: { size += 0.1 }, decrement: { size -= 0.1 }, decrement: { size = 0 })",
        ".accessibilityAdjustable(increment: 1, decrement: { size -= 0.1 })",
    ] {
        assert!(compiled(&format!("state size = 0.5\nRect(){modifier}")).is_err(), "{modifier}");
    }
}

#[test]
fn accessibility_slots_are_declared_only_when_read() {
    let reads = compiled(r#"VStack {
    Text(env.reduceMotion ? "still" : "moving").id("motion")
    Text(env.reduceTransparency ? "opaque" : "clear").id("transparency")
}"#).unwrap().document;
    let other = compiled(r#"Text(env.rtl ? "r" : "l")"#).unwrap().document;
    assert!(reads.state.iter().any(|slot| slot.name.as_ref() == "env.reduceMotion"));
    assert!(reads.state.iter().any(|slot| slot.name.as_ref() == "env.reduceTransparency"));
    assert!(!other.state.iter().any(|slot| slot.name.as_ref() == "env.reduceMotion"));
    assert!(other.state.iter().any(|slot| slot.name.as_ref() == "env.rtl"));
}

#[test]
fn document_events_reject_extra_parameters() {
    assert!(compiled("on liveScroll(phase, y, id, t, extra) {}\nText(\"x\")").is_err());
    assert!(compiled("on windowInput(a, b, c, d, e, f, g, h) {}\nText(\"x\")").is_err());
    compiled("on liveScroll(phase) {}\nText(\"x\")").unwrap();
}

#[test]
fn flight_accepts_a_target_and_landing_but_not_speed() {
    compiled("state seen = nil\nRect().flightTarget(\"a\").onFlight { seen = landing.x }").unwrap();
    assert!(compiled(r#"Rect().flightTarget(id: "a", speed: 2)"#).is_err());
}

#[test]
fn only_named_hit_shapes_compile() {
    assert!(compiled(r#"Rect().hitShape("oval")"#).is_err());
    assert!(compiled("Rect().hitShape()").is_err());
    compiled("state on = true\nRect().hitShape(on ? \"circle\" : \"rect\")").unwrap();
}

#[test]
fn horizontal_lists_and_lazy_stacks_emit_horizontal_list_nodes() {
    let document = compiled(r##"state items = []
ScrollView(.horizontal) {
    List(.horizontal, spacing: 4) {
        for item in items key item.id {
            Rect().fill("#336699").frame(width: item.w).fillHeight().id("col\(item.id)")
        }
    }
}.frame(width: 400, height: 80)"##).unwrap().document;
    assert!(document.nodes.iter().any(|node| node.kind == NodeKind::Hlist));
    assert!(!document.nodes.iter().any(|node| node.kind == NodeKind::List));
    first_child("ScrollView(.horizontal) { LazyHStack { for i in range(3) { Rect() } } }", NodeKind::Hlist);
}

#[test]
fn plain_hover_omits_the_pointer_property() {
    let has_point = |source| compiled(source).unwrap().document.nodes.iter()
        .any(|node| node.props.iter().any(|prop| prop.key == PropKey::HoverPoint));
    assert!(!has_point(include_str!("../../../Tests/Fixtures/hover-point-bytecode-1.loom")));
    assert!(has_point(include_str!("../../../Tests/Fixtures/hover-point-bytecode-2.loom")));
}

#[test]
fn symbol_emits_one_record_and_rejects_unknown_or_repeated_labels() {
    use loom_compiler::{PropValue, Record, Value};
    let image = |args: &str| format!(r#"Image("lock.fill").symbol({args}).frame(width: 24, height: 24)"#);
    let doc = compiled(&image(r#"size: 18, weight: .semibold, fallback: "icon.optionLock""#)).unwrap().document;
    let symbols = doc.nodes.iter().flat_map(|n| &n.props).filter(|p| p.key == PropKey::Symbol);
    let record = Record::from_pairs([
        ("size".into(), Value::Int(18)),
        ("weight".into(), Value::string("semibold")),
        ("fallback".into(), Value::string("icon.optionLock")),
    ]);
    assert!(symbols.map(|p| &p.value).eq([&PropValue::Constant(Value::Record(record))]));
    for args in ["scale: 2", "size: 2, size: 3"] {
        assert!(compiled(&image(args)).is_err(), "{args}");
    }
}

#[test]
fn grayscale_and_rendering_mode_reject_other_arguments() {
    for modifier in [
        "grayscale()", "grayscale(1)", "grayscale(linear: true, amount: 1)",
        "renderingMode()", "renderingMode(\"colour\")",
    ] {
        assert!(compiled(&format!("Image(\"a\").{modifier}")).is_err(), "{modifier}");
    }
}

#[test]
fn a_menu_is_marked_only_when_it_reads_the_pointer() {
    let has_point = |body: &str| compiled(&format!("state n = 0\nText(\"a\").onMenu {{ let k = n + 1; n = {body} }}"))
        .unwrap().document.nodes.iter().any(|node| node.prop(PropKey::MenuPoint).is_some());
    assert!(!has_point("k"));
    assert!(has_point("k + rootX"));
}

#[test]
fn mix_colors_needs_a_fraction() {
    assert!(compiled("state out = nil\non run { out = mixColors(.background, .text) }\nText(\"\")").is_err());
    assert!(compiled("Text(str(mixColors(.a, .b)))").is_err());
}
