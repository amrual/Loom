use crate::page::*;
use loom_compiler::{Options, PropKey, PropValue, Trust, Value, libraries::Libraries};

fn error(source: &str, trust: Trust) -> Option<String> {
    let libraries = Libraries::standard();
    loom_compiler::compile(source, &Options { trust, ..options(&libraries) }).err().map(|error| error.message)
}

fn check(cases: &[(&str, bool)]) {
    for &(source, admitted) in cases {
        assert_eq!(error(source, Trust::App).is_none(), admitted, "{source}");
    }
}

fn constant(source: &str, key: PropKey) -> Vec<Value> {
    let document = compile(source);
    assert_eq!(document.nodes.len(), 1, "{source}");
    let properties = document.nodes[0].props.iter().filter(|property| property.key == key);
    let values = properties.map(|property| match &property.value {
        PropValue::Constant(value) => value.clone(),
        other => panic!("{other:?}"),
    });
    values.collect()
}

#[test]
fn a_secret_stands_only_in_a_plain_text_or_a_field_without_a_binding() {
    check(&[
        ("Text(\"\").secretText(\"a\")", true),
        ("Text(\"\").secretText(\"a\").font(size: 17)", true),
        ("Text(\"\").secretText(\"a\").selectable()", false),
        ("Text(\"\").secretText(\"a\").markdown()", false),
        ("Text { Span(\"x\") }.secretText(\"a\")", false),
        ("Text(spans: [[\"text\": \"a\", \"host\": \"h\"]]).secretText(\"a\")", false),
        ("TextField(\"x\").secretText(\"a\")", false),
        ("Rect().secretText(\"a\")", false),
        ("Text(\"\").secretText(\"a\", format: \"1. %@\")", true),
        ("Text(\"\").secretText(\"a\", format: \"1. %@\").selectable()", false),
        ("Rect().secretText(\"a\", format: \"%@\")", false),
        ("TextField(\"x\").secretField(\"a\")", true),
        ("CodeField(count: 4).secretField(\"a\")", true),
        ("state t = \"\"\nTextField(\"x\", text: $t).secretField(\"a\")", false),
        ("state c = \"\"\nCodeField(count: 4, code: $c).secretField(\"a\")", false),
        ("Text(\"x\").secretField(\"a\")", false),
    ]);
}

#[test]
fn spans_symbols_and_counters_take_only_their_own_modifiers() {
    check(&[
        ("Text { Text(\"a\") }", false),
        ("Text { Span(\"a\").padding(4) }", false),
        ("Text { Span(\"a\", \"b\") }", false),
        ("Text { Span(\"👍\").emoji() }", false),
        ("Image(\"lock.fill\").symbol(scale: 2)", false),
        ("Image(\"lock.fill\").symbol(size: 2, size: 3)", false),
        ("Text(\"a\").counter(\"rolling\")", false),
        ("Media(\"d\").snapshotSource(padding: 2)", false),
        ("Text(\"a\").onTextAction { emit(\"go\", id) }", true),
    ]);
    let spans = constant(
        "Text { Span(\"a\"); Span(\"b\").bold().color(.red, opacity: 0.5); Span(\"c\").code(); Span(\"👍\").emoji(\"42\"); Span(\"d\").spoiler() }",
        PropKey::Spans,
    );
    let [spans] = &spans[..] else { panic!("{spans:?}") };
    let spans = spans.as_list().unwrap();
    assert_eq!(spans.len(), 5);
    assert_eq!(spans[1], record([("text", "b".into()), ("weight", "bold".into()), ("color", "red@0.5".into())]));
    assert_eq!(spans[3], record([("text", "👍".into()), ("emoji", "42".into())]));
    assert_eq!(spans[4], record([("text", "d".into()), ("spoiler", true.into())]));
    let symbol = "Image(\"lock.fill\").symbol(size: 18, weight: .semibold, fallback: \"icon.optionLock\").frame(width: 24, height: 24)";
    let shown = [("size", 18.into()), ("weight", "semibold".into()), ("fallback", "icon.optionLock".into())];
    assert_eq!(constant(symbol, PropKey::Symbol), [record(shown)]);
    let page = Page::new("state n = 1\nVStack { Text(\"\\(n)\").counter() Text(\"b 1\").counter(count: \"1\", reversed: true) }");
    let texts = page.kinds(loom_compiler::NodeKind::Text);
    assert!(texts.iter().all(|&text| page.property(text, PropKey::Counter).is_some()));
    assert_eq!(page.property(texts[1], PropKey::CounterCount), Some("1".into()));
    assert_eq!(page.property(texts[1], PropKey::CounterReversed), Some(true.into()));
    let snapshot = "HStack { VStack { Text(\"1\") }.id(\"amount\") Media(\"diamond\").snapshotSource([\"amount\"], padding: 2).frame(width: 40, height: 40) }";
    assert!(compile(snapshot).meta.get("shaderTextureLayers").is_some());
}

#[test]
fn a_colour_that_never_changes_is_written_as_one_text() {
    for (source, key, shown) in [
        ("Text(\"a\").color(.accent, opacity: 0.12)", PropKey::Foreground, "accent@0.12".into()),
        ("Rect().background(light: \"#fff\", dark: \"#1c1c1e\")", PropKey::Background, "#ffffffff|#1c1c1eff".into()),
        ("Rect().fill(color(dark: .white, light: .black, opacity: 0.5))", PropKey::Background, "black@0.5|white@0.5".into()),
        ("Rect().fill(hsl(210, 60, 45))", PropKey::Background, "#2e73b8ff".into()),
        ("Rect().border(.red, 2, opacity: 0.3)", PropKey::BorderColor, "red@0.3".into()),
        ("Rect().border(.red, 2, opacity: 0.3)", PropKey::BorderWidth, Value::Int(2)),
    ] {
        assert_eq!(constant(source, key), [shown], "{source}");
    }
    let chosen = compile("state on = true\nText(\"a\").color(on ? .accent : .muted, opacity: 0.4)");
    assert!(matches!(chosen.nodes[0].prop(PropKey::Foreground), Some(PropValue::Expr(_))));
    check(&[("Text(\"a\").color(.accent, light: \"#fff\")", false), ("Text(\"a\").color(color(.accent, tint: 0.3))", false)]);
}

const RED: &str = "shader solid \"\"\"
LOOM_FILL(solid) {
    return loom_color(u.args[0]);
}
\"\"\"
";

#[test]
fn a_call_of_a_shader_is_checked_against_its_block() {
    let dim = "shader dim \"\"\"\nLOOM_COLOR_EFFECT(dim) { return color * half(loom_arg(u, 0, 0.5)); }\n\"\"\"\n";
    for (block, call, message) in [
        (RED, "Text(\"a\").shader(\"solid\")", Some("MetalView")),
        (RED, "MetalView(\"solid\", \"red\", 2)", Some("reads 1 argument but gets 2")),
        (RED, "MetalView(\"solid\", 3)", Some("is a colour")),
        (dim, "Text(\"a\").colorEffect(\"dim\", 0.3)", None),
        (dim, "Text(\"a\").layerEffect(\"dim\")", Some("needs a layer shader")),
        (dim, "Text(\"a\").colorEffect(\"dim\", \"red\")", Some("is a number")),
        ("shader x \"\"\"\nLOOM_FILL(y) { return half4(1); }\n\"\"\"\n", "Text(\"a\")", Some("must define")),
    ] {
        let found = error(&format!("{block}{call}"), Trust::App);
        match message {
            Some(message) => assert!(found.as_ref().is_some_and(|found| found.contains(message)), "{call}: {found:?}"),
            None => assert_eq!(found, None, "{call}"),
        }
    }
}

#[test]
fn a_document_without_trust_gets_the_shaders_of_the_engine_and_plain_blocks() {
    let metal = RED.replace("loom_color(u.args[0])", "loom_color(u.args[0]) * half(metal::fast::sin(1.5707964))");
    for trust in [Trust::Untrusted, Trust::User] {
        assert!(error(&format!("{metal}Text(\"a\")"), trust).unwrap().contains("needs app trust"));
    }
    assert_eq!(error(&format!("{RED}MetalView(\"solid\", \"red\")"), Trust::Untrusted), None);
    assert!(error("Text(\"a\").shader(\"mine\")", Trust::Untrusted).unwrap().contains("built-in"));
    assert_eq!(error("Text(\"a\").colorEffect(\"glow\", \"red\")", Trust::Untrusted), None);
}

const PLACED: &str = "shader dots \"\"\"
LOOM_INSTANCE(dots) {
    float2 d = instance.uv - 0.5;
    return dot(d, d) < 0.25 ? half4(half3(instance.args.rgb), 1) * half(instance.opacity) : half4(0);
}
\"\"\"
shader dotsPlace \"\"\"
LOOM_PLACE(dotsPlace) {
    float i = instance.index;
    float x = 4.0 + i * 8.0 + u.args[0].x;
    float4 look = i < 1.0 ? float4(1, 0, 0, 1) : float4(0, 0, 1, 1);
    return float4x4(float4(x, 4, 4, 0), look, float4(0), float4(i < 2.0 ? 1.0 : 0.0, 0, 0, 0));
}
\"\"\"
";

#[test]
fn instances_that_a_shader_places_need_a_placement_and_a_number() {
    let spot = |body: &str| format!("shader spot \"\"\"\nLOOM_PLACE(spot) {{ return float4x4({body}, float4(0), float4(0), float4(1)); }}\n\"\"\"\n");
    for (source, trust, admitted) in [
        (format!("{PLACED}state shift = 0\nMetalView(\"dots\", shift, instances: 3, place: \"dotsPlace\")"), Trust::Untrusted, true),
        (format!("{PLACED}MetalView(\"dots\", place: \"dotsPlace\")"), Trust::App, false),
        (format!("{PLACED}MetalView(\"dotsPlace\", instances: 3)"), Trust::App, false),
        (format!("{PLACED}MetalView(\"dots\", instances: 3, place: \"dots\")"), Trust::App, false),
        (format!("{PLACED}MetalView(\"dots\", instances: 3, place: \"missing\")"), Trust::App, false),
        (format!("{PLACED}MetalView(\"dots\", instances: 100000, place: \"dotsPlace\")"), Trust::User, false),
        (spot("float4(position, 1, 0)"), Trust::Untrusted, false),
        (spot("float4(inputs.sample0(float2(0)).r)"), Trust::Untrusted, false),
    ] {
        assert_eq!(error(&source, trust).is_none(), admitted, "{source}");
    }
}

#[test]
fn effects_of_the_engine_take_their_clock_textures_and_arguments() {
    let mosaic = "let starts = map(range(24), (i) => 0.1 + 0.02 * (i % 6) + 0.05 * floor(i / 6))
Image(\"avatar\").frame(width: 60, height: 42).cornerRadius(21).clip()
    .layerEffect(\"mosaic\", [6, 4], 0.08, [2, 4], [0.5, 0.5], textures: [[\"values\": starts, \"width\": 6, \"height\": 4]], animated: true)";
    let clock = "state since = 0.0
state from = 0.0
Rect().fill(\"#FF0000\").frame(width: 8, height: 4)
    .layerEffect(\"mosaic\", [2, 1], 0.08, animated: true, clock: [\"since\": since, \"from\": from, \"to\": 2.1, \"duration\": 0.15, \"curve\": [0.333333, 0, 0.666667, 1]])";
    check(&[
        (mosaic, true),
        (clock, true),
        ("Rect().layerEffect(\"mosaic\", [2, 1], animated: true, clock: [\"start\": 1])", false),
        ("Rect().frame(width: 8, height: 8).layerEffect(\"identity\", still: true)", false),
    ]);
    for source in [
        "Rect().fill(\"red\").layerEffect(\"mosaic\", [4, 4], 0.08)",
        "Rect().fill(\"red\").layerEffect(\"scatter\", [2], [0.4, 0.1, 0.1], [-1, 0], [60, 0.4], [0, -40, 0.8, 4], [0.3, 0.6], animated: true)",
        "MetalView(\"gradient\", \"#FF0000\", \"#0000FF\", still: true).frame(width: 8, height: 8)",
        "MetalView(\"gradient\", still: true, passes: [[\"blur\": 2]]).frame(width: 8, height: 8)",
    ] {
        assert_eq!(error(source, Trust::User), None, "{source}");
    }
}

#[test]
fn an_alignment_beside_a_full_width_is_the_one_of_the_frame() {
    let encoded = |modifiers: &str| compile(&format!("ZStack {{ Text(\"Name\") }}{modifiers}")).encoded().unwrap();
    assert_eq!(encoded(".fillWidth(alignment: .leading)"), encoded(".frame(alignment: .leading).fillWidth()"));
}
