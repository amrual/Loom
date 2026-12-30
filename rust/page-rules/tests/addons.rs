mod common;

use common::*;
use loom_compiler::{Expr, Handler, Instr, Node, NodeKind, Prop, PropKey, PropValue, Value};

const PHYSICS_LOOP: &str = "Physics can't repeat inside for loops or lists; each container is its own simulation";

fn reason(set: &str, document: &loom_compiler::Document) -> String {
    refusal(set, document).map(|refusal| refusal.reason).unwrap_or_default()
}

#[track_caller]
fn starts(set: &str, document: &loom_compiler::Document, expected: &str) {
    let reason = reason(set, document);
    assert!(!expected.is_empty() && reason.starts_with(expected), "{set}: {reason:?} instead of {expected:?}");
}

#[track_caller]
fn passes(set: &str, document: &loom_compiler::Document) {
    assert_eq!(reason(set, document), "", "{set}");
}

fn physics(fields: &[(&str, Value)]) -> Node {
    with(NodeKind::Zstack, PropKey::Physics, record(fields))
}

fn one(node: Node) -> loom_compiler::Document {
    page(vec![node])
}

fn looped(kind: NodeKind, node: Node) -> loom_compiler::Document {
    page(vec![Node::new(kind, vec![], vec![2]), node])
}

#[test]
fn views_of_each_profile() {
    for set in ["plugin", "pluginBackground"] {
        starts(set, &one(node(NodeKind::Media)), "Media is one of the unsupported views in ");
        starts(set, &one(node(NodeKind::KeyEntry)), "keyEntry is one of the unsupported views in ");
        passes(set, &one(node(NodeKind::Text)));
    }
    passes("plugin", &one(node(NodeKind::Scene3D)));
    starts(
        "pluginBackground",
        &one(node(NodeKind::Scene3D)),
        "Scene3D is one of the unsupported views in background add-on entries: background entries",
    );
    starts(
        "pluginBackground",
        &one(node(NodeKind::Particles)),
        "Particles is one of the unsupported views in background add-on entries",
    );
}

#[test]
fn modifiers_of_each_profile() {
    let cases = [
        ("pluginBackground", PropKey::Particles, "Particles is one of"),
        (
            "pluginBackground",
            PropKey::Physics,
            "Physics is one of the unsupported views in background add-on entries: background",
        ),
        ("pluginBackground", PropKey::Game, "Sprite and Tilemap is one of"),
        ("plugin", PropKey::Shader, ".shader is one of"),
        ("pluginBackground", PropKey::Shader, ".shader is one of"),
        ("plugin", PropKey::Replicate, ".replicate is one of"),
    ];
    for (set, key, expected) in cases {
        starts(set, &one(with(NodeKind::Text, key, Value::Int(1))), expected);
    }
    for set in ["plugin", "pluginBackground"] {
        passes(set, &one(with(NodeKind::Text, PropKey::Sound, Value::Int(1))));
    }
}

#[test]
fn glass_of_each_profile() {
    let glass = with(NodeKind::Rect, PropKey::Backdrop, record(&[("material", Value::string("menu"))]));
    for set in ["plugin", "pluginBackground"] {
        passes(set, &page(vec![glass.clone(); 16]));
        starts(set, &page(vec![glass.clone(); 17]), "Glass and material backgrounds are limited to 16");
    }
}

#[test]
fn physics_containers() {
    passes("plugin", &page(vec![physics(&[]); 4]));
    starts(
        "plugin",
        &page(vec![physics(&[]); 5]),
        "Use at most 4 Physics containers per add-on document; they share one cap of 320 bodies",
    );
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        starts("plugin", &looped(kind, physics(&[])), PHYSICS_LOOP);
    }
}

#[test]
fn physics_options() {
    let running = ("continuous", Value::Bool(true));
    starts("plugin", &one(physics(&[("continuous", Value::Int(1))])), "Physics(continuous:) takes true or false");
    for (name, maximum, expected) in [
        ("maxBodies", 300, "Add-on Physics holds at most 300 bodies"),
        ("hz", 120, "Add-on Physics steps at most 120 times"),
        ("substeps", 4, "Add-on Physics uses at most 4 substeps"),
    ] {
        passes("plugin", &one(physics(&[(name, Value::Int(maximum))])));
        starts("plugin", &one(physics(&[(name, Value::Int(maximum + 1))])), expected);
        starts("plugin", &one(physics(&[(name, Value::Double(f64::NEG_INFINITY))])), expected);
    }
    passes("plugin", &one(physics(&[running.clone(), ("maxBodies", Value::Int(320)), ("hz", Value::Int(60))])));
    starts(
        "plugin",
        &one(physics(&[running.clone(), ("maxBodies", Value::Int(321))])),
        "Add-on Physics holds at most 320",
    );
    starts(
        "plugin",
        &one(physics(&[running.clone(), ("hz", Value::Int(61))])),
        "Continuous add-on Physics steps at most 60",
    );
    for key in ["camera", "world", "timeScale", "tickHz"] {
        starts("plugin", &one(physics(&[(key, Value::Int(1))])), &format!("Physics({key}:) belongs to games"));
        passes("plugin", &one(physics(&[running.clone(), (key, Value::Int(1))])));
    }
    starts("plugin", &one(physics(&[("world", Value::Int(1)), ("camera", Value::Int(1))])), "Physics(camera:)");
}

#[test]
fn game_loops() {
    for name in ["tick", "fixedTick"] {
        let mut document = one(physics(&[]));
        document.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
        document.handlers = vec![Handler { name: name.into(), parameters: 1, action: 0 }];
        starts("plugin", &document, &format!("on {name} is a continuous game loop"));
        document.nodes[1] = physics(&[("continuous", Value::Bool(true))]);
        passes("plugin", &document);
    }
}

fn sprite(sheet: Value) -> loom_compiler::Document {
    page(vec![
        physics(&[("continuous", Value::Bool(true))]),
        with(NodeKind::Rect, PropKey::Game, record(&[("sheet", sheet)])),
    ])
}

fn art(w: i64, h: i64, frames: usize) -> Value {
    record(&[
        ("pixels", record(&[("w", Value::Int(w)), ("h", Value::Int(h))])),
        ("clips", list(vec![list(vec![Value::string("a"), list(vec![Value::Int(0); frames])])])),
    ])
}

#[test]
fn sprites() {
    passes("plugin", &sprite(art(256, 256, 64)));
    starts(
        "plugin",
        &sprite(art(257, 256, 1)),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts("plugin", &sprite(record(&[("pixels", Value::Int(1))])), "Add-on sprites draw pixels art");
    starts("plugin", &sprite(art(1, 1, 65)), "Add-on sprite sheets play at most 64 frames");
    starts("plugin", &sprite(Value::Int(1)), "Add-on sprites name a spritesheet declaration");
    for key in ["layers", "tilesets"] {
        starts("plugin", &one_sprite(record(&[(key, Value::Null)])), "Tilemap is one of the unsupported views");
    }
    starts("plugin", &one_sprite(record(&[("kind", Value::string("tilemap"))])), "Tilemap is one of");
    starts(
        "plugin",
        &one(with(NodeKind::Rect, PropKey::Game, Value::Int(1))),
        "Sprite runs on a continuous game clock",
    );
}

fn one_sprite(value: Value) -> loom_compiler::Document {
    page(vec![physics(&[("continuous", Value::Bool(true))]), with(NodeKind::Rect, PropKey::Game, value)])
}

fn particles(fields: &[(&str, Value)]) -> Node {
    with(NodeKind::Particles, PropKey::Particles, record(fields))
}

#[test]
fn particle_emitters() {
    let quiet = particles(&[("birthRate", Value::Int(1))]);
    for set in ["plugin"] {
        passes(set, &page(vec![quiet.clone(); 4]));
        starts(
            set,
            &page(vec![quiet.clone(); 5]),
            if set == "plugin" { "Add-ons use at most 4 particle" } else { "Overlays use at most 4 particle" },
        );
        let loops: &[NodeKind] =
            if set == "plugin" { &[NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] } else { &[NodeKind::ForEach] };
        for &kind in loops {
            let word = if set == "plugin" { "Add-on" } else { "Overlay" };
            starts(set, &looped(kind, quiet.clone()), &format!("{word} particle emitters can't repeat"));
        }
        starts(
            set,
            &one(with(NodeKind::Particles, PropKey::Particles, Value::Int(1))),
            if set == "plugin" { "Add-on particles take literal" } else { "Overlay particles take literal" },
        );
        let mut document =
            one(Node::new(NodeKind::Particles, vec![Prop::new(PropKey::Particles, PropValue::Expr(0))], vec![]));
        document.exprs = vec![Expr::new(vec![Instr::Push(record(&[]))])];
        starts(
            set,
            &document,
            if set == "plugin" { "Add-on particles take literal" } else { "Overlay particles take literal" },
        );
        for image in [Value::string("nope"), Value::Int(1)] {
            starts(
                set,
                &one(with(NodeKind::Particles, PropKey::Image, image)),
                if set == "plugin" { "Add-on particles draw a soft dot" } else { "Overlay particles draw a soft dot" },
            );
        }
        for image in ["", "star"] {
            passes(set, &one(with(NodeKind::Particles, PropKey::Image, Value::string(image))));
        }
    }
}

#[test]
fn particle_options() {
    for (set, word) in [("plugin", "Add-on")] {
        let cell = record(&[("birthRate", Value::Int(1))]);
        let cells = |count| list(vec![cell.clone(); count]);
        passes(set, &one(particles(&[("cells", cells(4)), ("color", Value::string("a")), ("shape", record(&[]))])));
        for bad in [cells(0), cells(5), Value::Int(1)] {
            starts(set, &one(particles(&[("cells", bad)])), &format!("{word} particles take 1–4 cells"));
        }
        starts(
            set,
            &one(particles(&[("cells", list(vec![record(&[("cells", cells(1))])]))])),
            &format!("{word} particles take 1–4 cells"),
        );
        starts(
            set,
            &one(particles(&[("cells", list(vec![Value::Int(1)]))])),
            &format!("Each {} particle cell", word.to_lowercase()),
        );
        starts(set, &one(particles(&[("image", Value::string("nope"))])), &format!("{word} particle image must be"));
        starts(
            set,
            &one(particles(&[("color", Value::Int(1))])),
            &format!("{word} particle option color takes a string"),
        );
        starts(set, &one(particles(&[("engine", Value::Int(1))])), &format!("{word} particles don't support engine"));
        starts(
            set,
            &one(particles(&[("velocity", Value::Int(1001))])),
            &format!("{word} particle option velocity must be a number of at most 1000"),
        );
        starts(
            set,
            &one(particles(&[("velocity", Value::string("fast"))])),
            &format!("{word} particle option velocity"),
        );
    }
}

#[test]
fn add_on_particle_limits() {
    let quiet = ("birthRate", Value::Int(1));
    for (name, maximum, text) in [
        ("birthRate", 6000.0, "6000"),
        ("duration", 0.5, "0.5"),
        ("size", 48.0, "48"),
        ("scale", 4.0, "4"),
        ("scaleRange", 4.0, "4"),
    ] {
        let document = one(particles(&[(name, Value::Double(maximum + 0.001))]));
        starts("plugin", &document, &format!("Add-on particle option {name} must be a number of at most {text}"));
    }
    passes("plugin", &one(particles(&[quiet.clone(), ("lifetime", Value::Int(1)), ("lifetimeRange", Value::Int(1))])));
    starts(
        "plugin",
        &one(particles(&[quiet.clone(), ("lifetime", Value::Double(1.5)), ("lifetimeRange", Value::Int(1))])),
        "Add-on particles live at most 2 s",
    );
    passes("plugin", &one(particles(&[("birthRate", Value::Int(600))])));
    starts(
        "plugin",
        &one(particles(&[("birthRate", Value::Int(602))])),
        "Add-on particles would emit about 301 in one burst; the limit is 300",
    );
}

#[test]
fn the_first_game_option_in_order_is_named() {
    let mut document = one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    let keys = ["world".into(), "camera".into()];
    document.exprs =
        vec![Expr::new(vec![Instr::Push(Value::Int(1)), Instr::Push(Value::Int(1)), Instr::MakeRecord(keys.into())])];
    starts("plugin", &document, "Physics(camera:)");
}

#[test]
fn expression_physics_options_cannot_bypass_limits() {
    for key in ["continuous", "maxBodies", "hz", "substeps", "world"] {
        let mut document =
            one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
        document.exprs =
            vec![Expr::new(vec![Instr::Push(Value::Int(100_000)), Instr::MakeRecord([key.into()].into())])];
        starts("plugin", &document, &format!("Add-on Physics option {key} must be a literal value"));
    }
    let mut unknown = one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    unknown.exprs = vec![Expr::new(vec![Instr::Push(Value::Int(100_000))])];
    starts("plugin", &unknown, "Add-on Physics option dynamic must be a literal value");
}

#[test]
fn a_sheet_without_a_wrapper_is_read() {
    let sheet = |w| {
        let pixels = record(&[("w", Value::Int(w)), ("h", Value::Int(1))]);
        one_sprite(record(&[("clips", list(vec![])), ("fw", Value::Int(1)), ("pixels", pixels)]))
    };
    passes("plugin", &sheet(65536));
    starts("plugin", &sheet(65537), "Add-on sprites draw pixels art");
}

#[test]
fn a_negative_duration_takes_nothing_from_the_burst() {
    let over = particles(&[("birthRate", Value::Int(602))]);
    let negative = particles(&[("birthRate", Value::Int(6000)), ("duration", Value::Double(-0.5))]);
    starts("plugin", &page(vec![over, negative]), "Add-on particles would emit about 301");
}
