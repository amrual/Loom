mod common;

use common::*;
use loom_compiler::{Expr, Instr, Node, NodeKind, Prop, PropKey, PropValue, Value};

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

fn one(node: Node) -> loom_compiler::Document {
    page(vec![node])
}

fn looped(kind: NodeKind, node: Node) -> loom_compiler::Document {
    page(vec![Node::new(kind, vec![], vec![2]), node])
}

fn particles(fields: &[(&str, Value)]) -> Node {
    with(NodeKind::Particles, PropKey::Particles, record(fields))
}

#[test]
fn views_of_each_profile() {
    let set = "overlay";
    starts(set, &one(node(NodeKind::Media)), "Media is one of the unsupported views in ");
    starts(set, &one(node(NodeKind::KeyEntry)), "keyEntry is one of the unsupported views in ");
    passes(set, &one(node(NodeKind::Text)));
    starts(
        "overlay",
        &one(node(NodeKind::Toggle)),
        "Toggle is one of the unsupported views in screen overlays; use VStack, HStack, ZStack, Group, Spacer, Text,",
    );
}

#[test]
fn modifiers_of_each_profile() {
    let cases = [
        (
            "overlay",
            PropKey::Physics,
            "Physics is one of the unsupported views in screen overlays: screen overlays stay",
        ),
        ("overlay", PropKey::Game, "Sprite and Tilemap is one of"),
        ("overlay", PropKey::Sound, "sound is one of"),
    ];
    for (set, key, expected) in cases {
        starts(set, &one(with(NodeKind::Text, key, Value::Int(1))), expected);
    }
    passes("overlay", &one(with(NodeKind::Text, PropKey::Shader, Value::Int(1))));
}

#[test]
fn glass_of_each_profile() {
    let glass = with(NodeKind::Rect, PropKey::Backdrop, record(&[("material", Value::string("menu"))]));
    let set = "overlay";
    passes(set, &page(vec![glass.clone(); 16]));
    starts(set, &page(vec![glass.clone(); 17]), "Glass and material backgrounds are limited to 16");
}

#[test]
fn particle_emitters() {
    let quiet = particles(&[("birthRate", Value::Int(1))]);
    let set = "overlay";
    passes(set, &page(vec![quiet.clone(); 4]));
    starts(set, &page(vec![quiet.clone(); 5]), "Overlays use at most 4 particle");
    let loops = [NodeKind::ForEach];
    for kind in loops {
        let word = "Overlay";
        starts(set, &looped(kind, quiet.clone()), &format!("{word} particle emitters can't repeat"));
    }
    starts(set, &one(with(NodeKind::Particles, PropKey::Particles, Value::Int(1))), "Overlay particles take literal");
    let mut document =
        one(Node::new(NodeKind::Particles, vec![Prop::new(PropKey::Particles, PropValue::Expr(0))], vec![]));
    document.exprs = vec![Expr::new(vec![Instr::Push(record(&[]))])];
    starts(set, &document, "Overlay particles take literal");
    for image in [Value::string("nope"), Value::Int(1)] {
        starts(set, &one(with(NodeKind::Particles, PropKey::Image, image)), "Overlay particles draw a soft dot");
    }
    for image in ["", "star"] {
        passes(set, &one(with(NodeKind::Particles, PropKey::Image, Value::string(image))));
    }
}

#[test]
fn particle_options() {
    let (set, word) = ("overlay", "Overlay");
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
    starts(set, &one(particles(&[("color", Value::Int(1))])), &format!("{word} particle option color takes a string"));
    starts(set, &one(particles(&[("engine", Value::Int(1))])), &format!("{word} particles don't support engine"));
    starts(
        set,
        &one(particles(&[("velocity", Value::Int(1001))])),
        &format!("{word} particle option velocity must be a number of at most 1000"),
    );
    starts(set, &one(particles(&[("velocity", Value::string("fast"))])), &format!("{word} particle option velocity"));
    starts("overlay", &one(particles(&[("duration", Value::Int(0))])), "Overlay particles don't support duration");
}

#[test]
fn overlay_limits() {
    for (name, maximum) in
        [("birthRate", 60), ("lifetime", 12), ("lifetimeRange", 4), ("size", 48), ("scale", 4), ("scaleRange", 4)]
    {
        let document = one(particles(&[("birthRate", Value::Int(1)), (name, Value::Int(-maximum - 1))]));
        starts("overlay", &document, &format!("Overlay particle option {name} must be a number of at most {maximum}"));
    }
    passes("overlay", &one(particles(&[("birthRate", Value::Int(50)), ("lifetime", Value::Int(10))])));
    let crowd = one(particles(&[("birthRate", Value::Int(51)), ("lifetime", Value::Int(10))]));
    starts("overlay", &crowd, "Overlay particles would keep about 510 alive at once; the limit is 500");
    let shader = with(NodeKind::Text, PropKey::Shader, Value::Int(1));
    passes("overlay", &page(vec![shader.clone(); 2]));
    starts("overlay", &page(vec![shader; 3]), "Overlays use at most 2 views with .shader");
    passes("overlay", &one(node(NodeKind::Scene3D)));
    starts("overlay", &page(vec![node(NodeKind::Scene3D); 2]), "Overlays use at most 1 Scene3D");
}

#[test]
fn what_an_emitter_keeps_alive() {
    let kept = |rate: i64, lifetime: i64, range: i64| {
        particles(&[
            ("birthRate", Value::Int(rate)),
            ("lifetime", Value::Int(lifetime)),
            ("lifetimeRange", Value::Int(range)),
        ])
    };
    starts("overlay", &one(kept(51, 6, 4)), "Overlay particles would keep about 510 alive");
    for takes_nothing in [kept(-60, 12, 0), kept(60, -12, 0)] {
        let page = page(vec![kept(60, 8, 0), takes_nothing, kept(30, 1, 0)]);
        starts("overlay", &page, "Overlay particles would keep about 51");
    }
}

#[test]
fn duplicate_particles_and_image_properties_are_all_checked() {
    let spec = |fields: &[(&str, Value)]| Prop::new(PropKey::Particles, PropValue::Constant(record(fields)));
    let img = |value: PropValue| Prop::new(PropKey::Image, value);
    let node_with = |kind: NodeKind, props: Vec<Prop>| {
        let mut document = one(Node::new(kind, props, vec![]));
        document.state = vec![loom_compiler::StateSlot {
            name: "cfg".into(),
            initial: record(&[("engine", Value::Int(1))]),
        }];
        document.exprs = vec![Expr::new(vec![Instr::Push(record(&[]))])];
        document
    };
    let quiet = spec(&[("birthRate", Value::Int(1))]);
    let heavy = spec(&[("birthRate", Value::Int(60)), ("lifetime", Value::Int(12))]);
    let full = spec(&[("birthRate", Value::Int(50)), ("lifetime", Value::Int(10))]);

    starts(
        "overlay",
        &node_with(NodeKind::Particles, vec![quiet.clone(), heavy.clone()]),
        "Overlay particles would keep about 720 alive at once; the limit is 500",
    );
    starts(
        "overlay",
        &node_with(NodeKind::Particles, vec![heavy, quiet.clone()]),
        "Overlay particles would keep about 720 alive at once; the limit is 500",
    );
    starts(
        "overlay",
        &node_with(NodeKind::Particles, vec![quiet.clone(), spec(&[("engine", Value::Int(1))])]),
        "Overlay particles don't support engine",
    );
    starts(
        "overlay",
        &node_with(NodeKind::Text, vec![quiet.clone(), spec(&[("engine", Value::Int(1))])]),
        "Overlay particles don't support engine",
    );
    for bad in [
        Prop::new(PropKey::Particles, PropValue::Expr(0)),
        Prop::new(PropKey::Particles, PropValue::Binding(0)),
        Prop::new(PropKey::Particles, PropValue::Constant(Value::Null)),
    ] {
        starts(
            "overlay",
            &node_with(NodeKind::Particles, vec![quiet.clone(), bad]),
            "Overlay particles take literal",
        );
    }
    passes("overlay", &node_with(NodeKind::Particles, vec![full.clone(), full]));
    let four_emitters = page(vec![
        Node::new(NodeKind::Particles, vec![quiet.clone(), quiet.clone()], vec![]),
        particles(&[("birthRate", Value::Int(1))]),
        particles(&[("birthRate", Value::Int(1))]),
        particles(&[("birthRate", Value::Int(1))]),
    ]);
    passes("overlay", &four_emitters);
    let sum_over = page(vec![
        Node::new(NodeKind::Particles, vec![quiet.clone(), spec(&[("birthRate", Value::Int(50)), ("lifetime", Value::Int(10))])], vec![]),
        particles(&[("birthRate", Value::Int(10)), ("lifetime", Value::Int(1))]),
    ]);
    starts("overlay", &sum_over, "Overlay particles would keep about 510 alive at once; the limit is 500");

    for bad in [
        PropValue::Constant(Value::string("nope")),
        PropValue::Constant(Value::Int(1)),
        PropValue::Constant(Value::Null),
        PropValue::Expr(0),
        PropValue::Binding(0),
    ] {
        starts(
            "overlay",
            &node_with(
                NodeKind::Particles,
                vec![img(PropValue::Constant(Value::string("star"))), img(bad)],
            ),
            "Overlay particles draw a soft dot",
        );
    }
    starts(
        "overlay",
        &node_with(
            NodeKind::Particles,
            vec![
                img(PropValue::Constant(Value::string("nope"))),
                img(PropValue::Constant(Value::string("star"))),
            ],
        ),
        "Overlay particles draw a soft dot",
    );
    passes(
        "overlay",
        &node_with(
            NodeKind::Particles,
            vec![
                img(PropValue::Constant(Value::string(""))),
                img(PropValue::Constant(Value::string("star"))),
            ],
        ),
    );
    passes(
        "overlay",
        &node_with(
            NodeKind::Text,
            vec![quiet, img(PropValue::Constant(Value::string("nope")))],
        ),
    );
}
