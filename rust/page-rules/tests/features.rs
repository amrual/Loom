mod common;

use common::*;
use loom_compiler::{Document, Expr, Handler, Instr, Node, NodeKind, Prop, PropKey, PropValue, Value};
use loom_page_rules::{PARTICLES, engine_features};
use loom_runtime::{binary::DecodeProfile, document::decode};

fn found(document: &Document) -> Vec<(&'static str, String)> {
    let bytes = document.encoded().unwrap();
    let features = engine_features(&decode(&bytes, DecodeProfile::Standard).unwrap());
    features.into_iter().map(|feature| (feature.version, feature.name)).collect()
}

#[track_caller]
fn only(document: &Document, version: &'static str, name: &str) {
    assert_eq!(found(document), [(version, name.to_owned())]);
}

fn text(value: &str) -> Value {
    Value::string(value)
}

fn set(key: PropKey, value: Value) -> Document {
    page(vec![with(NodeKind::Rect, key, value)])
}

fn node3d(fields: &[(&str, Value)]) -> Document {
    set(PropKey::Node3d, record(fields))
}

fn scene(fields: &[(&str, Value)]) -> Document {
    set(PropKey::Scene3d, record(fields))
}

/// A page whose `key` is computed: the steps of the expression are `pushed` and then a record of `keys`.
fn computed(key: PropKey, pushed: &[Value], keys: &[&str]) -> Document {
    let mut code: Vec<Instr> = pushed.iter().cloned().map(Instr::Push).collect();
    code.extend(keys.iter().map(|_| Instr::Push(Value::Int(0))));
    code.push(Instr::MakeRecord(keys.iter().map(|&key| key.into()).collect()));
    let mut document = page(vec![Node::new(NodeKind::Rect, vec![Prop::new(key, PropValue::Expr(0))], vec![])]);
    document.exprs = vec![Expr::new(code)];
    document
}

fn calling(name: &str) -> Document {
    let mut document = page(vec![]);
    document.functions = vec![name.into()];
    document
}

fn handling(names: &[&str], mut document: Document) -> Document {
    document.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
    document.handlers = names.iter().map(|&name| Handler { name: name.into(), parameters: 0, action: 0 }).collect();
    document
}

#[test]
fn a_plain_page_uses_nothing() {
    assert_eq!(found(&page(vec![node(NodeKind::Text)])), []);
}

#[test]
fn physics_particles_and_games() {
    only(&calling("p2d.impulse"), "1.2.0", "Physics or p2d");
    let physics = |fields: &[(&str, Value)]| set(PropKey::Physics, record(fields));
    only(&physics(&[]), "1.2.0", "Physics or p2d");
    only(&page(vec![node(NodeKind::Particles)]), "1.2.0", PARTICLES);
    only(&set(PropKey::Particles, record(&[])), "1.2.0", PARTICLES);
    let base = ("1.2.0", "Physics or p2d".to_owned());
    let game = |name: &str| ("1.5.0", name.to_owned());
    for on in [physics(&[("continuous", Value::Bool(true))]), computed(PropKey::Physics, &[], &["continuous"])] {
        assert_eq!(found(&on), [base.clone(), game("Physics(continuous: true)")]);
    }
    assert_eq!(found(&physics(&[("continuous", Value::Bool(false))])), std::slice::from_ref(&base));
    let two = page(vec![with(NodeKind::Rect, PropKey::Physics, record(&[])); 2]);
    assert_eq!(found(&two), [base.clone(), game("several Physics containers")]);
    assert_eq!(found(&calling("p2d.steer")), [base.clone(), game("p2d.steer")]);
    only(&set(PropKey::Game, record(&[])), "1.5.0", "Sprite");
    for tick in ["tick", "fixedTick"] {
        assert_eq!(found(&handling(&[tick], physics(&[]))), [base.clone(), game("on tick next to Physics")]);
        assert_eq!(found(&handling(&[tick], page(vec![]))), []);
    }
}

#[test]
fn duplicate_physics_properties_are_all_checked_without_double_counting() {
    let base = ("1.2.0", "Physics or p2d".to_owned());
    let game = |name: &str| ("1.5.0", name.to_owned());
    let node_with = |props: Vec<Prop>| page(vec![Node::new(NodeKind::Rect, props, vec![])]);
    let prop = |value: Value| Prop::new(PropKey::Physics, PropValue::Constant(value));
    let mut expr_override = node_with(vec![prop(record(&[])), Prop::new(PropKey::Physics, PropValue::Expr(0))]);
    expr_override.exprs = vec![Expr::new(vec![Instr::Push(Value::Bool(true)), Instr::MakeRecord(["continuous".into()].into())])];
    let mut null_expr_after =
        node_with(vec![prop(record(&[("continuous", Value::Bool(true))])), Prop::new(PropKey::Physics, PropValue::Expr(0))]);
    null_expr_after.exprs = vec![Expr::new(vec![Instr::Push(Value::Null)])];
    for doc in [
        node_with(vec![prop(Value::Null), prop(record(&[("continuous", Value::Bool(true))]))]),
        node_with(vec![prop(record(&[("continuous", Value::Bool(false))])), prop(record(&[("continuous", Value::Bool(true))]))]),
        expr_override,
        node_with(vec![prop(record(&[("continuous", Value::Bool(true))])), prop(Value::Null)]),
        null_expr_after,
    ] {
        assert_eq!(found(&doc), [base.clone(), game("Physics(continuous: true)")]);
    }
    let two_nodes = page(vec![
        Node::new(NodeKind::Rect, vec![prop(Value::Null), prop(record(&[("continuous", Value::Bool(true))]))], vec![]),
        with(NodeKind::Rect, PropKey::Physics, record(&[])),
    ]);
    assert_eq!(
        found(&two_nodes),
        [base.clone(), game("Physics(continuous: true)"), game("several Physics containers")]
    );
    let ticked = handling(
        &["tick"],
        node_with(vec![prop(Value::Null), prop(record(&[("continuous", Value::Bool(true))]))]),
    );
    assert_eq!(
        found(&ticked),
        [base, game("Physics(continuous: true)"), game("on tick next to Physics")]
    );
}

#[test]
fn handlers_and_calls() {
    for name in ["composerInput", "composerCommand"] {
        only(&handling(&[name], page(vec![])), "1.3.0", "on composerInput or on composerCommand");
    }
    only(&calling("bot.call"), "1.4.0", "bot.call");
    only(&calling("haptic.tap"), "1.6.0", "haptic");
    only(&calling("plugin.snapshot"), "1.8.0", "plugin.snapshot");
    only(&calling("plugin.share"), "1.8.0", "plugin.share");
    for query in ["g3d.time", "g3d.path", "g3d.reachable", "g3d.nearestFree"] {
        only(&calling(query), "1.8.0", query);
    }
    only(&handling(&["hover3d"], page(vec![])), "1.8.0", "on hover3d");
    only(&calling("plugin.pay"), "1.9.0", "plugin.pay");
    only(&calling("socket.send"), "1.9.0", "socket");
}

#[test]
fn ascii_scenes() {
    for on in [node3d(&[("ascii", text("x"))]), scene(&[("ascii", record(&[]))]), computed(PropKey::Node3d, &[], &["ascii"])] {
        only(&on, "1.7.0", "Scene3D .ascii");
    }
}

#[test]
fn several_scenes() {
    let one = || with(NodeKind::Scene3D, PropKey::Scene3d, record(&[]));
    only(&page(vec![one(), one()]), "1.8.0", "several Scene3D views");
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        only(&page(vec![Node::new(kind, vec![], vec![2]), one()]), "1.8.0", "several Scene3D views");
    }
    assert_eq!(found(&page(vec![one()])), []);
}

#[test]
fn keys_of_a_3d_node() {
    let keys = [
        ("footIK", ".footIK"),
        ("lookAt", ".lookAt"),
        ("springs", ".springBones"),
        ("locomotion", ".locomotion"),
        ("asciiExposure", ".ascii(exposure:) on a 3D node"),
        ("asciiFill", ".ascii(fill:) on a 3D node"),
        ("asciiEdges", ".ascii(edges:) on a 3D node"),
        ("asciiDetail", ".ascii(detail:) on a 3D node"),
        ("asciiTint", ".ascii(tint:) on a 3D node"),
        ("hoverable", ".hoverable"),
        ("part", "Model .part"),
        ("grass", "GlyphGrass"),
        ("navgrid", "NavGrid"),
        ("sway", ".sway"),
        ("particles", "Particles3D"),
        ("meshes", "Model .meshes"),
    ];
    for (key, name) in keys {
        only(&node3d(&[(key, Value::Int(1))]), "1.8.0", name);
        only(&computed(PropKey::Node3d, &[], &[key]), "1.8.0", name);
    }
}

#[test]
fn materials_and_mixes_of_a_3d_node() {
    for kind in ["glyphs", "water"] {
        let name = format!(".material(.{kind})");
        only(&node3d(&[("material", text(kind))]), "1.8.0", &name);
        only(&node3d(&[("material", record(&[("case", text(kind))]))]), "1.8.0", &name);
        only(&computed(PropKey::Node3d, &[text(kind)], &["x"]), "1.8.0", &name);
    }
    only(&node3d(&[("mix", list(vec![record(&[("additive", Value::Int(1))])]))]), "1.8.0", "additive .mix");
    only(&computed(PropKey::Node3d, &[], &["additive"]), "1.8.0", "additive .mix");
    let hero = computed(PropKey::Node3d, &[text("hero")], &["ascii"]);
    assert_eq!(found(&hero), [("1.7.0", "Scene3D .ascii".to_owned()), ("1.8.0", ".ascii(.hero)".to_owned())]);
    let hero = node3d(&[("ascii", text("hero"))]);
    assert_eq!(found(&hero), [("1.7.0", "Scene3D .ascii".to_owned()), ("1.8.0", ".ascii(.hero)".to_owned())]);
}

#[test]
fn keys_of_a_scene() {
    let shadows = "Scene3D(shadowStrength:, shadowAmbient:, contactShadows:)";
    only(&scene(&[("vignette", Value::Int(1))]), "1.8.0", "Scene3D(vignette:)");
    only(&computed(PropKey::Scene3d, &[], &["vignette", "camera"]), "1.8.0", "Scene3D(vignette:)");
    assert_eq!(found(&computed(PropKey::Scene3d, &[], &["vignette"])), []);
    only(&scene(&[("tiltShift", Value::Int(1))]), "1.8.0", "Scene3D(tiltShift:)");
    only(&computed(PropKey::Scene3d, &[], &["tiltShift"]), "1.8.0", "Scene3D(tiltShift:)");
    for key in
        ["shadowStrength", "shadowAmbient", "contactShadows", "hoverPaused", "frost", "gust", "wetness", "mist", "cloudShadows"]
    {
        only(&scene(&[(key, Value::Int(1))]), "1.8.0", shadows);
        only(&computed(PropKey::Scene3d, &[], &[key]), "1.8.0", shadows);
    }
    let readable = "Scene3D .ascii(quiet:, outline:, focus:, groundDim:, aerial:)";
    for key in ["quiet", "outline", "focus", "groundDim", "aerial", "aerialRange", "crisp", "levels"] {
        let asked = scene(&[("ascii", record(&[(key, Value::Int(1))]))]);
        assert_eq!(found(&asked), [("1.7.0", "Scene3D .ascii".to_owned()), ("1.8.0", readable.to_owned())]);
        only(&computed(PropKey::Scene3d, &[], &[key]), "1.8.0", readable);
    }
}

#[test]
fn glyphs_beyond_ascii_and_model_colors() {
    let star = || text("a★");
    let held = |name: &str, value: Value| record(&[(name, value)]);
    let particles = "Unicode glyphs in Particles3D";
    let alphabets = "Unicode glyphs in .glyphs(alphabets:)";
    let cases = [
        (("materialColors", Value::Int(1)), "Model .materialColors"),
        (("grass", held("glyphs", star())), "Unicode glyphs in GlyphGrass"),
        (("material", held("alphabet", star())), "Unicode glyphs in .material(.glyphs) or .material(.water)"),
        (("material", held("alphabets", held("a", star()))), alphabets),
        (("material", held("alphabets", held("a", held("alphabet", star())))), alphabets),
        (("particles", held("glyphs", star())), particles),
        (("particles", held("splash", star())), particles),
        (("particles", held("splash", held("glyphs", star()))), particles),
    ];
    for ((key, value), name) in cases {
        let all = found(&node3d(&[(key, value)]));
        assert_eq!(all.last(), Some(&("1.9.0", name.to_owned())), "{key}: {all:?}");
    }
    only(&computed(PropKey::Node3d, &[star()], &["x"]), "1.9.0", "Unicode glyphs in a 3D node");
    only(&computed(PropKey::Node3d, &[], &["materialColors"]), "1.9.0", "Model .materialColors");
    let pushed = computed(PropKey::Node3d, &[held("materialColors", Value::Int(1))], &["x"]);
    only(&pushed, "1.9.0", "Model .materialColors");
    assert_eq!(found(&computed(PropKey::Node3d, &[text("plain")], &["x"])), []);
}

fn compiled(source: &str) -> Document {
    let libraries = loom_compiler::libraries::Libraries::standard();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document
}

fn of_scene(body: &str) -> Vec<(&'static str, String)> {
    found(&compiled(&format!("Scene3D(background: \"#000\") {{ {body} }}.frame(height: 100)")))
}

/// The cases that the Swift tests of `LoomSceneDocument` compiled from source.
#[test]
fn scenes_from_source() {
    let one = "Scene3D(shadows: false) { Mesh(.box) }.frame(height: 100)";
    assert_eq!(found(&compiled(one)), []);
    only(&compiled(&format!("VStack {{ for i in range(3) key i {{ {one} }} }}")), "1.8.0", "several Scene3D views");
    assert_eq!(of_scene("Mesh(.box)"), []);
    let newest = |body: &str| of_scene(body).into_iter().find(|(version, _)| *version == "1.9.0").map(|(_, name)| name);
    let plain = r##"Particles3D(count: 20, glyphs: "*") Mesh(.box).material(.glyphs("#fff", alphabet: "#=")) Model("dog.glb").color("#f00")"##;
    assert_eq!(newest(plain), None);
    for body in [
        r##"Model("dog.glb").materialColors(["hood": "#111111"])"##,
        r##"Particles3D(count: 20, glyphs: "₿")"##,
        r##"Particles3D(count: 20, glyphs: "*", collide: true, splash: ["glyphs": "°"])"##,
        r##"GlyphGrass(area: [2, 2], glyphs: "↑")"##,
        r##"Mesh(.box).material(.glyphs("#fff", alphabet: "█"))"##,
        r##"Mesh(.box).material(.glyphs("#fff", alphabets: ["hood": ["alphabet": "♥"]]))"##,
    ] {
        assert!(newest(body).is_some(), "{body}");
    }
    let bound = "state hood = \"#111111\"\nScene3D(background: \"#000\") { Model(\"dog.glb\").materialColors([\"hood\": hood]) }.frame(height: 100)";
    assert!(found(&compiled(bound)).contains(&("1.9.0", "Model .materialColors".to_owned())));
    let dynamic = "state suffix = \"$\"\nstate n = 20\nScene3D(background: \"#000\") { Particles3D(count: n, glyphs: \"₿\" + suffix) }.frame(height: 100)";
    assert!(found(&compiled(dynamic)).iter().any(|(version, _)| *version == "1.9.0"));
}
