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
fn a_computed_game_option_is_named() {
    let mut document = one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    let keys = ["world".into(), "camera".into()];
    document.exprs = vec![Expr::new(vec![
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(1)),
        Instr::Binary(loom_compiler::BinaryOp::Add),
        Instr::Push(Value::Int(1)),
        Instr::MakeRecord(keys.into()),
    ])];
    starts("plugin", &document, "Add-on Physics option world must be a literal value");
}

#[test]
fn expression_physics_options_cannot_bypass_limits() {
    for key in ["maxBodies", "hz", "substeps", "world"] {
        let mut document =
            one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
        document.exprs = vec![Expr::new(vec![
            Instr::Push(Value::Int(100_000)),
            Instr::Push(Value::Int(1)),
            Instr::Binary(loom_compiler::BinaryOp::Add),
            Instr::MakeRecord([key.into()].into()),
        ])];
        starts("plugin", &document, &format!("Add-on Physics option {key} must be a literal value"));
    }
    let mut continuous =
        one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    continuous.exprs =
        vec![Expr::new(vec![Instr::Push(Value::Int(100_000)), Instr::MakeRecord(["continuous".into()].into())])];
    starts("plugin", &continuous, "Physics(continuous:) takes true or false");
    let mut unknown = one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    unknown.exprs = vec![Expr::new(vec![Instr::Push(Value::Int(100_000))])];
    starts("plugin", &unknown, "Add-on Physics option dynamic must be a literal value");
}

#[test]
fn mixed_physics_options_keep_literal_limits_and_game_checks() {
    let mut terminal = one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    terminal.exprs = vec![Expr::new(vec![
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(2)),
        Instr::MakeList(2),
        Instr::Push(Value::Bool(false)),
        Instr::Push(Value::Int(60)),
        Instr::Push(Value::Int(2)),
        Instr::MakeRecord(["gravity".into(), "bounds".into(), "hz".into(), "substeps".into()].into()),
    ])];
    passes("plugin", &terminal);

    let mut over_limit = terminal.clone();
    over_limit.exprs[0] = Expr::new(vec![
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(2)),
        Instr::MakeList(2),
        Instr::Push(Value::Bool(false)),
        Instr::Push(Value::Int(121)),
        Instr::Push(Value::Int(2)),
        Instr::MakeRecord(["gravity".into(), "bounds".into(), "hz".into(), "substeps".into()].into()),
    ]);
    starts("plugin", &over_limit, "Add-on Physics steps at most 120");

    let mut computed = terminal.clone();
    computed.exprs[0] = Expr::new(vec![
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(2)),
        Instr::MakeList(2),
        Instr::Push(Value::Bool(false)),
        Instr::Push(Value::Int(60)),
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(1)),
        Instr::Binary(loom_compiler::BinaryOp::Add),
        Instr::MakeRecord(["gravity".into(), "bounds".into(), "hz".into(), "substeps".into()].into()),
    ]);
    starts("plugin", &computed, "Add-on Physics option substeps must be a literal value");

    let mut game = terminal;
    game.exprs[0] = Expr::new(vec![
        Instr::Push(Value::Int(1)),
        Instr::Push(Value::Int(2)),
        Instr::MakeList(2),
        Instr::Push(Value::Int(1)),
        Instr::MakeRecord(["gravity".into(), "world".into()].into()),
    ]);
    starts("plugin", &game, "Physics(world:) belongs to games");

    let mut computed_after =
        one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
    computed_after.exprs = vec![Expr::new(vec![
        Instr::Push(Value::Int(100_000)),
        Instr::Push(Value::Int(60)),
        Instr::Push(Value::Int(1)),
        Instr::Binary(loom_compiler::BinaryOp::Add),
        Instr::MakeRecord(["hz".into(), "gravity".into()].into()),
    ])];
    starts("plugin", &computed_after, "Add-on Physics steps at most 120");

    let mut computed_before = computed_after.clone();
    computed_before.exprs[0] = Expr::new(vec![
        Instr::Push(Value::Int(60)),
        Instr::Push(Value::Int(1)),
        Instr::Binary(loom_compiler::BinaryOp::Add),
        Instr::Push(Value::Int(100_000)),
        Instr::MakeRecord(["gravity".into(), "hz".into()].into()),
    ]);
    starts("plugin", &computed_before, "Add-on Physics steps at most 120");

    let mut branched = computed_after.clone();
    branched.state = vec![loom_compiler::StateSlot { name: "flag".into(), initial: Value::Bool(false) }];
    branched.exprs[0] = Expr::new(vec![
        Instr::Push(Value::Int(100_000)),
        Instr::Slot(0),
        Instr::JumpIfFalse(5),
        Instr::Push(Value::Int(1)),
        Instr::Jump(6),
        Instr::Push(Value::Int(2)),
        Instr::MakeRecord(["hz".into(), "gravity".into()].into()),
    ]);
    starts("plugin", &branched, "Add-on Physics steps at most 120");
}

#[test]
fn duplicate_physics_options_use_last_value() {
    let doc = |code: Vec<Instr>| {
        let mut document =
            one(Node::new(NodeKind::Zstack, vec![Prop::new(PropKey::Physics, PropValue::Expr(0))], vec![]));
        document.exprs = vec![Expr::new(code)];
        document
    };
    for (key, safe, over, expected) in [
        ("maxBodies", 10, 301, "Add-on Physics holds at most 300"),
        ("hz", 60, 121, "Add-on Physics steps at most 120"),
        ("substeps", 1, 5, "Add-on Physics uses at most 4 substeps"),
    ] {
        starts(
            "plugin",
            &doc(vec![
                Instr::Push(Value::Int(safe)),
                Instr::Push(Value::Int(over)),
                Instr::MakeRecord([key.into(), key.into()].into()),
            ]),
            expected,
        );
        passes(
            "plugin",
            &doc(vec![
                Instr::Push(Value::Int(over)),
                Instr::Push(Value::Int(safe)),
                Instr::MakeRecord([key.into(), key.into()].into()),
            ]),
        );
    }
    starts(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Int(60)),
            Instr::Push(Value::Int(1)),
            Instr::Push(Value::Int(1)),
            Instr::Binary(loom_compiler::BinaryOp::Add),
            Instr::MakeRecord(["hz".into(), "hz".into()].into()),
        ]),
        "Add-on Physics option hz must be a literal value",
    );
    starts(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Bool(true)),
            Instr::Push(Value::Int(1)),
            Instr::MakeRecord(["continuous".into(), "continuous".into()].into()),
        ]),
        "Physics(continuous:) takes true or false",
    );
    passes(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Int(1)),
            Instr::Push(Value::Bool(true)),
            Instr::MakeRecord(["continuous".into(), "continuous".into()].into()),
        ]),
    );
    starts(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Bool(false)),
            Instr::Push(Value::Bool(true)),
            Instr::Push(Value::Int(120)),
            Instr::MakeRecord(["continuous".into(), "continuous".into(), "hz".into()].into()),
        ]),
        "Continuous add-on Physics steps at most 60",
    );
    passes(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Bool(true)),
            Instr::Push(Value::Bool(false)),
            Instr::Push(Value::Int(120)),
            Instr::MakeRecord(["continuous".into(), "continuous".into(), "hz".into()].into()),
        ]),
    );
    starts(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Bool(true)),
            Instr::Push(Value::Bool(false)),
            Instr::Push(Value::Int(1)),
            Instr::MakeRecord(["continuous".into(), "continuous".into(), "world".into()].into()),
        ]),
        "Physics(world:) belongs to games",
    );
    passes(
        "plugin",
        &doc(vec![
            Instr::Push(Value::Bool(false)),
            Instr::Push(Value::Bool(true)),
            Instr::Push(Value::Int(1)),
            Instr::MakeRecord(["continuous".into(), "continuous".into(), "world".into()].into()),
        ]),
    );
    let mut ticked = doc(vec![
        Instr::Push(Value::Bool(true)),
        Instr::Push(Value::Bool(false)),
        Instr::MakeRecord(["continuous".into(), "continuous".into()].into()),
    ]);
    ticked.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
    ticked.handlers = vec![Handler { name: "tick".into(), parameters: 1, action: 0 }];
    starts("plugin", &ticked, "on tick is a continuous game loop");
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

#[test]
fn sprite_pixel_dimensions_must_be_positive() {
    for (w, h) in [(0, 100_000), (100_000, 0), (-1, 100_000), (100_000, -1), (-300, -200)] {
        starts(
            "plugin",
            &sprite(art(w, h, 1)),
            "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
        );
    }
}

#[test]
fn sprite_expressions_validate_actual_fields() {
    let expr = |code: Vec<Instr>| {
        let mut document = page(vec![
            physics(&[("continuous", Value::Bool(true))]),
            Node::new(NodeKind::Rect, vec![Prop::new(PropKey::Game, PropValue::Expr(0))], vec![]),
        ]);
        document.state = vec![loom_compiler::StateSlot { name: "flag".into(), initial: Value::Bool(false) }];
        document.exprs = vec![Expr::new(code)];
        document
    };
    let sheet = |w: i64, h: i64, frames: usize| {
        record(&[
            ("fw", Value::Int(w)),
            ("pixels", record(&[("w", Value::Int(w)), ("h", Value::Int(h))])),
            ("clips", list(vec![list(vec![Value::string("a"), list(vec![Value::Int(0); frames])])])),
        ])
    };
    let tiny = sheet(16, 16, 1);
    let huge = sheet(257, 256, 1);
    let many_frames = sheet(16, 16, 65);
    let atlas = record(&[("fw", Value::Int(16)), ("clips", list(vec![])), ("pixels", Value::Int(1))]);

    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(huge.clone()),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "extra".into()].into()),
        ]),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(many_frames),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "extra".into()].into()),
        ]),
        "Add-on sprite sheets play at most 64 frames",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(atlas),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "extra".into()].into()),
        ]),
        "Add-on sprites draw pixels art",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(huge.clone()),
            Instr::Slot(0),
            Instr::JumpIfFalse(6),
            Instr::Push(tiny.clone()),
            Instr::Jump(7),
            Instr::Push(Value::Int(0)),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "clip".into()].into()),
        ]),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Slot(0),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "extra".into()].into()),
        ]),
        "Add-on sprites name a spritesheet declaration",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(huge.clone()),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "sheet".into()].into()),
        ]),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(Value::Int(257)),
            Instr::Push(Value::Int(256)),
            Instr::MakeRecord(["w".into(), "h".into()].into()),
            Instr::MakeRecord(["pixels".into()].into()),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "extra".into()].into()),
        ]),
        "Add-on sprites name a spritesheet declaration",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("tilemap")),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "sheet".into()].into()),
        ]),
        "Tilemap is one of the unsupported views",
    );
    for key in ["layers", "tilesets", "map"] {
        starts(
            "plugin",
            &expr(vec![
                Instr::Push(Value::Null),
                Instr::Push(tiny.clone()),
                Instr::MakeRecord([key.into(), "sheet".into()].into()),
            ]),
            "Tilemap is one of the unsupported views",
        );
    }
    starts(
        "plugin",
        &expr(vec![
            Instr::Slot(0),
            Instr::Push(Value::Int(1)),
            Instr::Push(record(&[("w", Value::Int(16)), ("h", Value::Int(16))])),
            Instr::MakeRecord(["clips".into(), "fw".into(), "pixels".into()].into()),
        ]),
        "Add-on sprite sheets play at most 64 frames",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(list(vec![])),
            Instr::Push(Value::Int(1)),
            Instr::Push(record(&[("w", Value::Int(257)), ("h", Value::Int(256))])),
            Instr::MakeRecord(["clips".into(), "fw".into(), "pixels".into()].into()),
        ]),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(Value::string("tilemap")),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "kind".into(), "sheet".into()].into()),
        ]),
        "Tilemap is one of the unsupported views",
    );
    starts(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("tilemap")),
            Instr::Push(Value::string("sprite")),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "kind".into(), "sheet".into()].into()),
        ]),
        "Tilemap is one of the unsupported views",
    );

    passes(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Slot(0),
            Instr::JumpIfFalse(5),
            Instr::Push(Value::string("run")),
            Instr::Jump(6),
            Instr::Push(Value::string("idle")),
            Instr::Push(tiny.clone()),
            Instr::MakeRecord(["kind".into(), "clip".into(), "sheet".into()].into()),
        ]),
    );
    passes(
        "plugin",
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(tiny),
            Instr::Slot(0),
            Instr::MakeRecord(["kind".into(), "sheet".into(), "clip".into()].into()),
        ]),
    );
    passes(
        "plugin",
        &expr(vec![
            Instr::Push(list(vec![])),
            Instr::Push(Value::Int(1)),
            Instr::Push(record(&[("w", Value::Int(256)), ("h", Value::Int(256))])),
            Instr::MakeRecord(["clips".into(), "fw".into(), "pixels".into()].into()),
        ]),
    );
}

#[test]
fn non_literal_and_duplicate_physics_properties_are_validated() {
    let with_physics = |props: Vec<Prop>| {
        let mut document = one(Node::new(NodeKind::Zstack, props, vec![]));
        document.state = vec![loom_compiler::StateSlot {
            name: "cfg".into(),
            initial: record(&[
                ("continuous", Value::Bool(true)),
                ("maxBodies", Value::Int(4000)),
                ("hz", Value::Int(240)),
                ("substeps", Value::Int(8)),
                ("world", Value::Int(1)),
            ]),
        }];
        document.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
        document
    };
    let constant = |fields: &[(&str, Value)]| Prop::new(PropKey::Physics, PropValue::Constant(record(fields)));

    starts(
        "plugin",
        &with_physics(vec![Prop::new(PropKey::Physics, PropValue::Binding(0))]),
        "Add-on Physics option dynamic must be a literal value",
    );
    starts(
        "plugin",
        &with_physics(vec![Prop::new(PropKey::Physics, PropValue::Action(0))]),
        "Add-on Physics option dynamic must be a literal value",
    );
    for (fields, expected) in [
        (&[("maxBodies", Value::Int(301))][..], "Add-on Physics holds at most 300"),
        (&[("hz", Value::Int(121))][..], "Add-on Physics steps at most 120"),
        (&[("substeps", Value::Int(5))][..], "Add-on Physics uses at most 4 substeps"),
        (&[("world", Value::Int(1))][..], "Physics(world:) belongs to games"),
    ] {
        starts(
            "plugin",
            &with_physics(vec![constant(&[("maxBodies", Value::Int(10))]), constant(fields)]),
            expected,
        );
    }
    starts(
        "plugin",
        &with_physics(vec![constant(&[("maxBodies", Value::Int(10))]), Prop::new(PropKey::Physics, PropValue::Binding(0))]),
        "Add-on Physics option dynamic must be a literal value",
    );
    starts(
        "plugin",
        &with_physics(vec![
            constant(&[("maxBodies", Value::Int(301))]),
            Prop::new(PropKey::Physics, PropValue::Constant(Value::Null)),
        ]),
        "Add-on Physics holds at most 300",
    );
    let mut ticked = with_physics(vec![
        constant(&[("continuous", Value::Bool(true))]),
        constant(&[("continuous", Value::Bool(false))]),
    ]);
    ticked.handlers = vec![Handler { name: "tick".into(), parameters: 1, action: 0 }];
    starts("plugin", &ticked, "on tick is a continuous game loop");
    ticked.nodes[1] = Node::new(
        NodeKind::Zstack,
        vec![constant(&[("continuous", Value::Bool(false))]), constant(&[("continuous", Value::Bool(true))])],
        vec![],
    );
    passes("plugin", &ticked);
    let mut sprite_doc = with_physics(vec![
        constant(&[("continuous", Value::Bool(true))]),
        constant(&[("continuous", Value::Bool(false))]),
    ]);
    sprite_doc.nodes.push(with(NodeKind::Rect, PropKey::Game, record(&[("sheet", art(16, 16, 1))])));
    sprite_doc.nodes[0].children.push(2);
    starts("plugin", &sprite_doc, "Sprite runs on a continuous game clock");
    passes(
        "plugin",
        &with_physics(vec![
            constant(&[("maxBodies", Value::Int(10))]),
            constant(&[("maxBodies", Value::Int(20)), ("hz", Value::Int(60))]),
        ]),
    );
    passes(
        "plugin",
        &with_physics(vec![
            constant(&[("continuous", Value::Bool(true))]),
            constant(&[("continuous", Value::Bool(true)), ("maxBodies", Value::Int(320)), ("hz", Value::Int(60))]),
        ]),
    );
}

#[test]
fn duplicate_particle_and_image_properties_are_validated() {
    let with_particles = |props: Vec<Prop>| {
        let mut document = one(Node::new(NodeKind::Particles, props, vec![]));
        document.state = vec![loom_compiler::StateSlot {
            name: "cfg".into(),
            initial: record(&[("birthRate", Value::Int(500))]),
        }];
        document.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
        document
    };
    let constant = |fields: &[(&str, Value)]| Prop::new(PropKey::Particles, PropValue::Constant(record(fields)));

    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            constant(&[("engine", Value::string("spritekit"))]),
        ]),
        "Add-on particles don't support engine",
    );
    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            Prop::new(PropKey::Particles, PropValue::Binding(0)),
        ]),
        "Add-on particles take literal",
    );
    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            Prop::new(PropKey::Particles, PropValue::Action(0)),
        ]),
        "Add-on particles take literal",
    );
    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            Prop::new(PropKey::Particles, PropValue::Constant(Value::Null)),
        ]),
        "Add-on particles take literal",
    );
    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Int(2))]),
        ]),
        "Add-on particle option duration must be a number of at most 0.5",
    );
    starts(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
            constant(&[("birthRate", Value::Int(1200)), ("duration", Value::Double(0.5))]),
        ]),
        "Add-on particles would emit about 600 in one burst",
    );
    starts(
        "plugin",
        &page(vec![
            Node::new(
                NodeKind::Particles,
                vec![
                    constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
                    constant(&[("birthRate", Value::Int(600)), ("duration", Value::Double(0.5))]),
                ],
                vec![],
            ),
            particles(&[("birthRate", Value::Int(600)), ("duration", Value::Double(0.5))]),
        ]),
        "Add-on particles would emit about 600 in one burst",
    );
    passes(
        "plugin",
        &with_particles(vec![
            constant(&[("birthRate", Value::Int(1200)), ("duration", Value::Double(0.5))]),
            constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
        ]),
    );
    passes(
        "plugin",
        &page(vec![
            Node::new(
                NodeKind::Particles,
                vec![
                    constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
                    constant(&[("birthRate", Value::Int(1)), ("duration", Value::Double(0.1))]),
                ],
                vec![],
            );
            4
        ]),
    );
    starts(
        "plugin",
        &with_particles(vec![
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("star"))),
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("nope"))),
        ]),
        "Add-on particles draw a soft dot",
    );
    starts(
        "plugin",
        &with_particles(vec![
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("star"))),
            Prop::new(PropKey::Image, PropValue::Binding(0)),
        ]),
        "Add-on particles draw a soft dot",
    );
    starts(
        "plugin",
        &with_particles(vec![
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("nope"))),
            Prop::new(PropKey::Image, PropValue::Action(0)),
        ]),
        "Add-on particles draw a soft dot",
    );
    passes(
        "plugin",
        &with_particles(vec![
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("nope"))),
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("star"))),
        ]),
    );
    passes(
        "plugin",
        &with_particles(vec![
            Prop::new(PropKey::Image, PropValue::Constant(Value::string("star"))),
            Prop::new(PropKey::Image, PropValue::Action(0)),
        ]),
    );
    let libraries = loom_compiler::libraries::Libraries::standard();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::Untrusted,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(
        "Particles(\"star\", birthRate: 1, duration: 0.1).particles(birthRate: 1200, duration: 0.5)",
        &options,
    )
    .unwrap()
    .document;
    starts("plugin", &compiled, "Add-on particles would emit about 600 in one burst");
}

#[test]
fn duplicate_game_properties_are_validated() {
    let with_games = |props: Vec<Prop>| {
        let mut document = page(vec![
            physics(&[("continuous", Value::Bool(true))]),
            Node::new(NodeKind::Rect, props, vec![]),
        ]);
        document.state = vec![loom_compiler::StateSlot {
            name: "cfg".into(),
            initial: record(&[("kind", Value::string("sprite"))]),
        }];
        document.actions = vec![loom_compiler::Action { ops: vec![], overlap: Default::default() }];
        document
    };
    let constant = |value: Value| Prop::new(PropKey::Game, PropValue::Constant(value));
    let valid = constant(record(&[("sheet", art(16, 16, 1))]));

    for tilemap in [
        record(&[("layers", Value::Null)]),
        record(&[("tilesets", Value::Null)]),
        record(&[("map", Value::Null)]),
        record(&[("kind", Value::string("tilemap"))]),
    ] {
        starts(
            "plugin",
            &with_games(vec![valid.clone(), constant(tilemap)]),
            "Tilemap is one of the unsupported views",
        );
    }
    starts(
        "plugin",
        &with_games(vec![valid.clone(), constant(record(&[("sheet", art(257, 256, 1))]))]),
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    starts(
        "plugin",
        &with_games(vec![valid.clone(), constant(record(&[("sheet", art(1, 1, 65))]))]),
        "Add-on sprite sheets play at most 64 frames",
    );
    starts(
        "plugin",
        &with_games(vec![valid.clone(), constant(record(&[("sheet", record(&[("pixels", Value::Int(1))]))]))]),
        "Add-on sprites draw pixels art",
    );
    starts(
        "plugin",
        &with_games(vec![valid.clone(), Prop::new(PropKey::Game, PropValue::Binding(0))]),
        "Add-on sprites name a spritesheet declaration",
    );
    starts(
        "plugin",
        &with_games(vec![valid.clone(), Prop::new(PropKey::Game, PropValue::Action(0))]),
        "Add-on sprites name a spritesheet declaration",
    );
    starts(
        "plugin",
        &with_games(vec![valid.clone(), constant(Value::Null)]),
        "Add-on sprites name a spritesheet declaration",
    );
    let mut expr_doc = with_games(vec![valid.clone(), Prop::new(PropKey::Game, PropValue::Expr(0))]);
    expr_doc.exprs = vec![Expr::new(vec![
        Instr::Push(art(257, 256, 1)),
        Instr::MakeRecord(["sheet".into()].into()),
    ])];
    starts(
        "plugin",
        &expr_doc,
        "Add-on sprites draw pixels art declared in the document, at most 65536 pixels",
    );
    passes("plugin", &with_games(vec![valid.clone(), valid]));
}
