use super::*;
use loom_render::Kind;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0; 3];
const GREEN: [u8; 3] = [0, 255, 0];
const HALVES: &str = "HStack(spacing: 0) { Rect().fill(\"#FF0000\").frame(width: 10, height: 20) Rect().fill(\"#0000FF\").frame(width: 10, height: 20) }.frame(width: 20, height: 20).id(\"art\")";
const ART: &str = "[\"element\": \"art\"]";
const READERS: &str = r#"
    shader paint """
    LOOM_FILL(paint) { return half4(inputs.sample0(position / u.size)); }
    """
    shader wide """
    LOOM_FILL(wide) { return half4(inputs.sample0(position / u.size * float2(2.0, 1.0))); }
    """
    shader green """
    LOOM_FILL(green) { return half4(0, 1, 0, 1); }
    """
    shader reduced """
    LOOM_FILL(reduced) { return half4(inputs.sample0(position / u.size, 10.0)); }
    """
    shader tint """
    LOOM_COLOR_EFFECT(tint) { return half4(inputs.sample0(position / u.size)) * color.a; }
    """
    shader over """
    LOOM_LAYER_EFFECT(over) { return half4(inputs.sample0(position / u.size)) * layer.sample(position).a; }
    """
    shader glaze """
    LOOM_MATERIAL(glaze) { return half4(inputs.sample0(float2(0.75, 0.5)).rgb, 1); }
    """
    shader stamp """
    LOOM_INSTANCE(stamp) { return half4(inputs.sample0(instance.uv)); }
    """
"#;

fn trusted<const N: usize>(reader: &str, art: &str, places: [f64; N], trust: Trust) -> [[u8; 3]; N] {
    let page = format!("{READERS}\nHStack(spacing: 0) {{ ZStack {{ {art} }}.frame(width: 20, height: 20).opacity(0) {reader} }}.frame(width: 40, height: 20).background(\"#000000\")");
    let shown = Shown::compiled(&compiled(&page, Trust::App), [40., 20.], 1., 0., trust).shot();
    places.map(|x| shown.rgb(20. + x, 10.))
}

fn pixels(reader: &str, art: &str) -> [[u8; 3]; 2] {
    trusted(reader, art, [5., 15.], Trust::App)
}

fn fill(name: &str, input: &str) -> String {
    format!("MetalView(\"{name}\", textures: [{input}]).frame(width: 20, height: 20)")
}

#[test]
fn a_fill_reads_a_view_that_is_not_shown() {
    assert_eq!(pixels(&fill("paint", ART), HALVES), [RED, BLUE]);
    assert_eq!(pixels(&fill("paint", ART), &format!("{HALVES}.opacity(0.2).offset(x: 7).rotation(90)")), [RED, BLUE]);
    let wide = |input: &str| trusted(&fill("wide", input), HALVES, [2., 7., 12.], Trust::App);
    assert_eq!(wide("[\"element\": \"art\", \"wrap\": \"zero\", \"filter\": \"trilinear\"]"), [RED, BLUE, BLACK]);
    assert_eq!(wide(ART), [RED, BLUE, BLUE]);
}

#[test]
fn effects_passes_and_records_read_a_view() {
    let plate = "Rect().fill(\"#FFFFFF\").frame(width: 20, height: 20)";
    for reader in [
        format!("{plate}.colorEffect(\"tint\", textures: [{ART}])"),
        format!("{plate}.layerEffect(\"over\", textures: [{ART}])"),
        format!("MetalView(\"green\", passes: [[\"shader\": \"tint\"]], textures: [{ART}]).frame(width: 20, height: 20)"),
        format!("MetalView(\"stamp\", instances: [[\"x\": 10, \"y\": 10, \"width\": 20, \"height\": 20]], textures: [{ART}]).frame(width: 20, height: 20)"),
    ] {
        assert_eq!(pixels(&reader, HALVES), [RED, BLUE], "{reader}");
    }
}

#[test]
fn a_picture_is_read_into_a_fill_and_through_its_passes() {
    let mirror = "shader mirror \"\"\"\nLOOM_LAYER_EFFECT(mirror) { return layer.sample(float2(u.size.x - position.x, position.y)); }\n\"\"\"";
    let pictures = Pictures::new().bitmap("art", [40, 20], 1., |x, _| if x < 20 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
    pictures.show();
    for passes in ["", ", passes: [[\"shader\": \"mirror\"], [\"shader\": \"mirror\"]]"] {
        let view = format!("{READERS}\n{mirror}\nMetalView(\"paint\", textures: [[\"asset\": \"art\"]]{passes}).frame(width: 40, height: 20)");
        let shown = Shown::open(&view, 40., 20., 1.).at(0.2).shot();
        assert_eq!([4., 35.].map(|x| shown.rgb(x, 10.)), [RED, BLUE], "{passes}");
    }
}

#[test]
fn a_material_of_a_scene_reads_a_view() {
    let scene = "Scene3D(camera: [\"position\": [0, 0, 3], \"target\": [0, 0, 0]]) { Mesh(.box).size([9, 9, 1]).material(.shader(\"glaze\", textures: [[\"element\": \"art\", \"wrap\": \"zero\"]])) }.frame(width: 20, height: 20)";
    assert_eq!(pixels(scene, HALVES), [BLUE; 2]);
    assert_eq!(pixels(scene, &format!("{HALVES}.hidden(true)")), [BLACK; 2]);
}

#[test]
fn a_reduced_picture_is_read_at_its_level() {
    let [left, right] = pixels(&fill("reduced", "[\"element\": \"art\", \"filter\": \"trilinear\"]"), HALVES);
    assert!(left == right && left[0] > 60 && left[2] > 60, "{left:?} {right:?}");
    assert_eq!(pixels(&fill("reduced", ART), HALVES), [RED, BLUE]);
}

#[test]
fn hidden_and_foreign_views_stay_clear() {
    let paint = fill("paint", ART);
    for art in [format!("{HALVES}.hidden(true)"), format!("ZStack {{ {HALVES} }}.hidden(true)")] {
        assert_eq!(pixels(&paint, &art), [BLACK; 2], "{art}");
    }
    assert_eq!(trusted(&paint, HALVES, [5., 15.], Trust::Untrusted), [BLACK; 2]);
    assert_eq!(pixels(&fill("paint", "[\"element\": \"nobody\"]"), HALVES), [BLACK; 2]);
    assert_eq!(pixels(&format!("ZStack {{ {} }}.id(\"loop\")", fill("paint", "[\"element\": \"loop\"]")), HALVES), [BLACK; 2]);
}

#[test]
fn views_that_read_each_other_end() {
    let one = format!("ZStack {{ {} }}.id(\"one\")", fill("paint", "[\"element\": \"two\"]"));
    let two = format!("ZStack {{ {} Rect().fill(\"#00FF00\").frame(width: 20, height: 20) }}.id(\"two\")", fill("paint", "[\"element\": \"one\"]"));
    assert_eq!(pixels(&fill("paint", "[\"element\": \"one\"]"), &format!("{one} {two}")), [GREEN; 2]);
}

#[test]
fn only_new_pixels_change_the_stamp_of_an_image() {
    let _guard = media::tests::exclusive();
    let id = media::loom_image_create();
    let show = |red: u8| {
        assert!(media::loom_image_push(id, 1, 1, Some([red, 102, 0, 255].as_slice().into())));
        media::loom_image_stamp(id)
    };
    assert_eq!(media::loom_image_stamp(id), 0);
    let first = show(255);
    assert_eq!(show(255), first);
    assert_ne!(show(0), first);
    media::loom_image_close(id);
}

const DIGITS: &str = r#"
    shader digits """
    LOOM_INSTANCE(digits) {
        float4 box = instance.cellBox;
        float2 local = (position - instance.args.xy - box.xy) / box.zw;
        if (box.z <= 0.0 || local.x < 0.0 || local.y < 0.0 || local.x > 1.0 || local.y > 1.0) { return half4(0); }
        float alpha = float(inputs.sample0(instance.cellRect.xy + local * instance.cellRect.zw).a) * instance.opacity;
        return half4(0, 0, 0, half(alpha));
    }
    """
"#;
const EIGHT: &str = "MetalView(\"digits\", instances: [[\"glyph\": \"8\", \"x\": 48, \"y\": 32, \"width\": 96, \"height\": 64, \"args\": [48, 44]]], textures: [[\"glyphs\": \"8\", \"size\": 34, \"weight\": \"bold\", \"design\": \"rounded\", \"outline\": true]]";

struct Inked {
    bounds: [f64; 4],
    center: [f64; 2],
    weight: f64,
}

impl Inked {
    fn is_near(&self, other: &Self, away: f64) -> bool {
        self.bounds.iter().zip(other.bounds).all(|(a, b)| (a - b).abs() <= away)
    }
}

fn paper(view: &str) -> String {
    format!("ZStack(alignment: .topLeading) {{ Rect().frame(width: 96, height: 64).fill(\"#FFFFFF\")\n{view} }}")
}

fn inked(source: &str, scale: f32, trust: Trust) -> Inked {
    let picture = Shown::compiled(&compiled(source, Trust::App), [96., 64.], scale, 0., trust).shot().picture;
    let (mut bounds, mut sum, mut weight) = ([f64::INFINITY, f64::INFINITY, 0., 0.], [0.; 2], 0.);
    for (x, y, pixel) in picture.enumerate_pixels() {
        let (x, y, dark) = (f64::from(x), f64::from(y), f64::from(255 - pixel.0[0]));
        if dark > 64. {
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
        sum = [sum[0] + x * dark, sum[1] + y * dark];
        weight += dark;
    }
    Inked { bounds, center: sum.map(|part| part / weight.max(1.)), weight }
}

fn digit(glyph: &str, atlas: &str, outline: bool, x: f64) -> String {
    let view = format!("MetalView(\"digits\", instances: [[\"glyph\": \"{glyph}\", \"x\": 48, \"y\": 32, \"width\": 96, \"height\": 64, \"args\": [{x}, 44]]], textures: [[\"glyphs\": \"{atlas}\", \"size\": 34, \"weight\": \"bold\", \"design\": \"rounded\", \"outline\": {outline}]]).frame(width: 96, height: 64)");
    format!("{DIGITS}\n{}", paper(&view))
}

fn amount(glyph: &str) -> Inked {
    inked(&digit(glyph, "0123456789.", true, 48.), 2., Trust::App)
}

#[test]
fn a_digit_of_an_atlas_stands_where_a_text_puts_it() {
    for scale in [1., 2.] {
        for glyph in ["1", "4", "8", "."] {
            let text = paper(&format!("HStack(spacing: 0, alignment: .firstBaseline) {{ Rect().frame(width: 40, height: 44).fill(\"#FFFFFF\")\nText(\"{glyph}\").font(size: 34, weight: .bold, design: .rounded).color(\"#000000\") }}"));
            let expected = inked(&text, scale, Trust::App);
            let shown = Shown::open(&format!("ZStack {{ Text(\"{}\").font(size: 34, weight: .bold, design: .rounded) }}", glyph.repeat(20)), 900., 64., scale);
            let page = shown.page.snapshot().unwrap();
            let at = page.session.instances().iter().position(|item| item.kind == Kind::Text as u8).unwrap();
            let advance = page.layout.layout.tree.n(page.layout.element(at).unwrap()).frame.width / 20.;
            for (outline, x) in [(true, 40. + advance / 2.), (false, 40.)] {
                let drawn = inked(&digit(glyph, "0123456789.", outline, x), scale, Trust::App);
                let name = format!("{glyph} {scale} {outline}: {:?} {:?} {:?} {:?}", drawn.bounds, expected.bounds, drawn.center, expected.center);
                assert!(drawn.is_near(&expected, 1.), "{name}");
                assert!(drawn.center.iter().zip(expected.center).all(|(a, b)| (a - b).abs() < 0.5), "{name}");
                assert!((drawn.weight / expected.weight - 1.).abs() <= 0.12, "{name}");
            }
        }
    }
}

#[test]
fn a_glyph_outside_the_atlas_and_an_untrusted_document_draw_nothing() {
    assert!(amount("7").weight > 0.);
    assert_eq!(amount("x").weight, 0.);
    assert_eq!(inked(&digit(" ", "1 2", true, 48.), 2., Trust::App).weight, 0.);
    assert_eq!(inked(&digit("7", "0123456789.", true, 48.), 2., Trust::User).weight, 0.);
}

#[test]
fn passes_read_what_the_instances_of_an_atlas_left() {
    let expected = amount("8");
    let drawn = |shaders: &str, passes: &str| inked(&format!("{shaders}\n{}", paper(&format!("{EIGHT}{passes}).frame(width: 96, height: 64)"))), 2., Trust::App);
    let atlas = "MetalView(\"atlas\", \"#000000\", instances: [[\"glyph\": \"8\", \"x\": 48, \"y\": 44]], textures: [[\"glyphs\": \"8\", \"size\": 34, \"weight\": \"bold\", \"design\": \"rounded\", \"outline\": true]]).frame(width: 96, height: 64)";
    assert_eq!(inked(&paper(atlas), 2., Trust::App).bounds, expected.bounds);
    let red = DIGITS.replace("half4(0, 0, 0, half(alpha))", "half4(half(alpha), 0, 0, 0)");
    let kept = format!("{red}\nshader kept \"\"\"\nLOOM_LAYER_EFFECT(kept) {{ return half4(0, layer.sample(position).r, 0, 0); }}\n\"\"\"\nshader shown \"\"\"\nLOOM_LAYER_EFFECT(shown) {{ return half4(0, 0, 0, layer.sample(position).g); }}\n\"\"\"");
    let shown = drawn(&kept, ", passes: [[\"shader\": \"kept\"], [\"shader\": \"shown\"]]");
    assert_eq!(shown.bounds, expected.bounds);
    assert!((shown.weight / expected.weight - 1.).abs() <= 0.02);
    assert_eq!(drawn(&kept, ", passes: [[\"shader\": \"kept\"], [\"shader\": \"lost\"]]").weight, 0.);
    let soft = format!("{DIGITS}\nshader soft \"\"\"\nLOOM_LAYER_EFFECT(soft) {{\nint radius = int(u.args[0].x);\nfloat alpha = 0;\nfor (int x = -radius; x <= radius; x++) {{ alpha += float(layer.sample(position + float2(x, 0) / u.scale).a); }}\nreturn half4(0, 0, 0, half(alpha / float(2 * radius + 1)));\n}}\n\"\"\"");
    let blurred = drawn(&soft, ", passes: [[\"shader\": \"soft\", \"args\": [[1, 0, 0, 0]]]]");
    assert!((blurred.weight / expected.weight - 1.).abs() <= 0.05);
    assert!(blurred.is_near(&expected, 2.), "{:?} {:?}", blurred.bounds, expected.bounds);
}
