use crate::page::*;
use loom_compiler::{Node, NodeKind, PropKey, PropKey::*, PropValue};

fn first(source: &str, kind: NodeKind) -> Node {
    compile(source).nodes.iter().find(|node| node.kind == kind).unwrap_or_else(|| panic!("{source}")).clone()
}

fn has(node: &Node, keys: &[PropKey]) {
    for key in keys {
        assert!(node.prop(*key).is_some(), "{key:?}");
    }
}

#[test]
fn every_modifier_sets_its_own_properties() {
    let text = first(
        r#"state taps = 0
Text("hi")
    .frame(width: 80, height: 24)
    .id("hero")
    .fillWidth()
    .fillHeight()
    .padding(h: 8, v: 4)
    .font(size: 14, weight: "bold")
    .accessibility(label: "greeting")
    .onTap { taps += 1 }
    .margin(top: 2)
    .lineLimit(2)
    .pixelCenter()
    .offset(x: 1, y: 2)
    .textAlign("center")
    .opacity(0.9)
    .clip()
    .pressOpacity(0.5)
    .pressScale(0.95)"#,
        NodeKind::Text,
    );
    has(&text, &[Width, Height, Id, MaxWidth, MaxHeight, PaddingH, PaddingV, FontSize, FontWeight, AccessibilityLabel, OnTap, MarginTop]);
    has(&text, &[LineLimit, PixelCenter, OffsetX, OffsetY, TextAlign, Opacity, Clip, PressOpacity, PressScale]);
    for effect in ["colorEffect(\"tint\", \"#ff0000\")", "distortionEffect(\"wave\", 1.0)", "layerEffect(\"glow\", 2.0)", "shader(\"tint\", \"#00ff00\")"] {
        let node = first(&format!("Text(\"hi\").{effect}"), NodeKind::Text);
        assert_eq!(node.props.iter().filter(|prop| prop.key == Shader).count(), 1, "{effect}");
    }
    let rect = first(
        r##"Rect()
    .shadow(radius: 8, x: 1, y: 2)
    .blur(4)
    .cornerRadius(topLeading: 6, curve: "continuous")
    .animation(duration: 0.3)
    .keyframes(duration: 0.5)
    .colorAnimation(duration: 0.2)
    .aboveNatives(true, inScroll: true)
    .crossfade(0.25, hosted: true)
    .counter(count: 5, kerned: true)
    .tint("accent", opacity: 0.5, grey: true)
    .border(light: "#111111", dark: "#eeeeee", opacity: 0.8, top: 1)
    .hitShape("circle")
    .renderingMode("template")
    .bold()
    .italic()"##,
        NodeKind::Rect,
    );
    has(&rect, &[ShadowStyle, Blur, Corners, Animation, Keyframes, ColorAnimation, AboveNatives, Crossfade, Counter, CounterCount]);
    has(&rect, &[CounterKerned, Tint, GreyTint, BorderSides, BorderColor, HitShape, RenderingMode, FontWeight]);
    let texts = ["Text(\"hi\")", "Text(\"hi\").italic()"].map(|source| first(source, NodeKind::Text).props);
    assert_eq!(texts[0], texts[1]);
}

#[test]
fn a_modifier_with_and_without_labels_sets_what_is_asked() {
    let rect = |modifiers: &str| first(&format!("Rect(){modifiers}"), NodeKind::Rect);
    let constant = |value: &str| Some(PropValue::Constant(value.into()));
    let plain = rect(".shadow(6)");
    assert!(plain.prop(Shadow).is_some() && plain.prop(ShadowStyle).is_none());
    assert!(rect(".shadow()").prop(ShadowStyle).is_none());
    assert_eq!(rect(".fill(\"#ff0000\")").prop(Background).cloned(), constant("#ff0000"));
    has(&rect(".fill(light: \"#111111\", dark: \"#eeeeee\", opacity: 0.5)"), &[Background]);
    let border = rect(".border(top: 1)");
    has(&border, &[BorderSides]);
    assert_eq!(border.prop(BorderColor).cloned(), constant("separator"));
    has(&rect(".stroke(start: 0, end: 0.5)"), &[Stroke]);
    has(&first("ScrollView { Text(\"hi\") }.contentInsets(top: 10, bottom: 12).scrollerInsets(top: 4)", NodeKind::Scroll), &[ContentInsets, ScrollerInsets]);
    has(&first("Text(\"hi\").secretText(\"code\", format: \"digits\")", NodeKind::Text), &[SecretText, SecretFormat]);
    let stroke = "stroke(start:, end:) only trims a Path's stroke; draw the line with .border(color, width), and set caps and joins with .lineCap and .lineJoin";
    for (source, message) in [
        ("Rect().stroke(\"red\")", stroke),
        ("Text(\"x\").onMove {}", ".onMove applies to a for loop"),
        ("Text(\"x\").game(\"a\")", "unknown modifier .game; use Tilemap(\"name\") or Sprite(\"sheet\")"),
        ("Text(\"x\").hitShape(\"square\")", "hitShape takes \"circle\" or \"rect\""),
        ("Text(\"x\").renderingMode(\"mono\")", "renderingMode takes \"original\" or \"template\""),
        ("Text(\"x\").counter(1)", "counter() has one behaviour; it takes count:, kerned: and reversed:"),
        (r#"Text("").color(color(.card, opacity: 1, setAlpha: 1))"#, "color() takes opacity: or setAlpha:, not both"),
        ("Text(\"x\").noSuchMod()", "unknown modifier .noSuchMod"),
        ("Rect().shadow(action: { })", "shadow takes values, not actions"),
        ("Rect().stroke(start: { })", "stroke takes values, not actions"),
    ] {
        assert_eq!(refusal(source), message, "{source}");
    }
}

#[test]
fn bold_follows_its_condition() {
    let mut page = Page::new(
        r#"state tab = 0
VStack {
    Text("Media").bold(tab == 0)
    Text { Span("Files").bold(tab == 1) }
    Text("Links").bold(false)
    Text("Total").bold()
}"#,
    );
    let weights = |page: &Page| page.kinds(NodeKind::Text).into_iter().map(|at| page.property(at, FontWeight).unwrap_or_default().text()).collect::<Vec<_>>();
    let span = |page: &Page| page.property(page.kinds(NodeKind::Text)[1], Spans).unwrap().text();
    assert_eq!(weights(&page), ["bold", "", "", "bold"]);
    assert!(!span(&page).contains("bold"));
    page.set("tab", 1);
    assert_eq!(weights(&page), ["", "", "", "bold"]);
    assert!(span(&page).contains("bold"));
}

#[test]
fn the_views_of_a_scene_work_inside_and_outside_of_it() {
    for view in [
        "Mesh(.box)",
        "Light(.directional)",
        "Voxels(palette: [\"a\": \"#fff\"], size: [1, 1, 1], data: \"a\")",
        "Terrain(size: [4, 4], height: .flat(0))",
        "Model(\"hero.usdz\")",
        "GlyphGrass(density: 10)",
        "NavGrid(\"nav\", size: [4, 4])",
        "Particles3D(count: 10)",
        "Emitter3D(image: \"spark\")",
    ] {
        let [outside, inside] = [view, &format!("Scene3D(camera: .perspective) {{\n{view}\n}}")].map(compile);
        for document in [&outside, &inside] {
            assert!(document.nodes.iter().any(|node| node.prop(Node3d).is_some()), "{view}");
        }
        assert!(inside.nodes.iter().any(|node| node.kind == NodeKind::Scene3D), "{view}");
    }
    assert!(first("Group { Text(\"a\") }", NodeKind::Group).prop(Node3d).is_none());
    let group = compile("Scene3D(camera: .perspective) { Group { Mesh(.box) } }");
    assert!(group.nodes.iter().any(|node| node.kind == NodeKind::Zstack && node.prop(Node3d).is_some()));
    let panel = compile("Scene3D(camera: .perspective) { Panel3D(.texture) { Text(\"hi\") } }");
    assert!(panel.nodes.iter().any(|node| node.prop(Panel3d).is_some()));
    assert_eq!(refusal("Panel3D(.texture) { Text(\"hi\") }"), "unknown view Panel3D");
    let only = "only Mesh, Light, Voxels, Terrain, Model, GlyphGrass, NavGrid, Particles3D, Emitter3D, Sprites3D, Group, Panel3D, for, if and components go inside Scene3D(camera:); Text is not a 3D node";
    assert_eq!(refusal("Scene3D(camera: .perspective) { Text(\"hi\") }"), only);
    assert_eq!(refusal("NoSuchView()"), "unknown view NoSuchView");
}

#[test]
fn a_view_with_a_name_of_its_own_becomes_the_kind_it_stands_for() {
    for (source, kind, keys) in [
        ("LazyGrid(2) { Text(\"a\") }", NodeKind::List, &[Columns][..]),
        ("LazyVGrid(minCellWidth: 80) { Text(\"a\") }", NodeKind::List, &[MinCellWidth]),
        ("MetalView(\"tint\", \"#ff0000\")", NodeKind::Rect, &[Shader]),
        ("state page = 0\nPager(selection: $page) { Text(\"a\"); Text(\"b\") }", NodeKind::Hscroll, &[Pager, Binding]),
        ("state page = 0\nPager(selection: page) { Text(\"a\"); Text(\"b\") }.onChange { page = newValue }", NodeKind::Hscroll, &[Pager, PropKey::Value, OnChange]),
        ("Physics(gravity: 9.8) { Rect() }", NodeKind::Zstack, &[Physics, Align]),
        ("tilemap ground(tileset: \"tiles.png\", tile: [8, 8], columns: 2, legend: [\"#\": 0], data: \"##\")\nTilemap(\"ground\")", NodeKind::Rect, &[Game]),
        ("spritesheet hero(image: \"hero.png\", frame: [8, 8], columns: 2, clips: [\"idle\": [\"frames\": [0]]])\nSprite(\"hero\")", NodeKind::Rect, &[Game]),
        ("GlassWave(level: 0.5)", NodeKind::GlassWave, &[]),
    ] {
        has(&first(source, kind), keys);
    }
    assert!(first("ScrollView(.horizontal) { Text(\"a\") }", NodeKind::Hscroll).prop(Pager).is_none());
    assert_eq!(refusal("LazyGrid(.horizontal, columns: 2) { Text(\"a\") }"), "LazyGrid needs columns: or minCellWidth:");
    assert_eq!(refusal("LazyVGrid { Text(\"a\") }"), "LazyVGrid needs columns: or minCellWidth:");
}

#[test]
fn horizontal_scroll_stores_the_reveal_target_as_text() {
    let doc = compile(r#"ScrollView(.horizontal, reveal: "a") { Text("x") }"#);
    let node = &doc.nodes[doc.root as usize];
    assert_eq!(node.kind, NodeKind::Hscroll);
    assert_eq!(node.prop(Text), Some(&PropValue::Constant("a".into())));
    assert_eq!(compile(r#"ScrollView(axis: "horizontal") { Text("x") }"#).nodes.last().unwrap().kind, NodeKind::Hscroll);
    assert_eq!(compile(r#"ScrollView(.vertical) { Text("x") }"#).nodes.last().unwrap().kind, NodeKind::Scroll);
    refusal(r#"ScrollView(reveal: "a") { Text("x") }"#);
    refusal(r#"ScrollView(.diagonal) { Text("x") }"#);
}

#[test]
fn list_modifiers_reject_unknown_labels_and_wrong_targets() {
    for source in [
        r#"ScrollView { VStack {}.loadMore(direction: "start") }"#,
        r#"Text("a").onMove { emit("m", from, to) }"#,
        r#"for x in range(3) { Text("a") }.onTap { emit("t") }"#,
    ] {
        assert!(!refusal(source).is_empty(), "{source}");
    }
}

#[test]
fn keyframes_reject_a_bezier_with_only_two_coordinates() {
    assert!(!refusal("Rect().keyframes(x: [0, 1], curve: cubicBezier(1, 2))").is_empty());
}
