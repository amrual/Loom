mod common;

use std::rc::Rc;

use common::*;

use loom_compiler::{
    Action, ActionOp, Document, Expr, Instr, Node, NodeKind, Options, Prop, PropKey, PropValue, Source, StateSlot,
    Trust, Value, libraries::Libraries,
};
use loom_page_rules::{Place, check};

const BUDGET: &str =
    "Widget exceeds 1024 views, 4096 expressions, 512 actions, 128 slots, 12 sources or 512 KiB compiled";
const UNSUPPORTED: &str = "Widget uses an unsupported view, effect or asset. Use procedural game art and SF Symbols.";
const EFFECTS: &str = "Use at most four procedural emitters and one tilemap, outside loops";

fn reason(document: &Document) -> Option<String> {
    check("widget", &document.encoded().unwrap()).map(|refusal| refusal.reason)
}

fn refused(document: &Document, expected: &str) {
    assert_eq!(reason(document).as_deref(), Some(expected));
}

fn allowed(document: &Document) {
    assert_eq!(reason(document), None);
}

fn calling(names: &[&str]) -> Document {
    let mut document = page(vec![]);
    document.functions = names.iter().map(|&name| name.into()).collect();
    document
}

#[test]
fn unknown_sets_and_unreadable_bytes_are_refused() {
    let bytes = page(vec![]).encoded().unwrap();
    assert_eq!(check("widget", &bytes), None);
    assert_eq!(check("nope", &bytes).unwrap().reason, "unknown rule set nope");
    for broken in [&[][..], &bytes[..bytes.len() - 1], b"LOOM\xff\xff"] {
        assert!(check("widget", broken).unwrap().reason.starts_with("the page cannot be read: "));
    }
}

#[test]
fn only_the_functions_of_the_widget_libraries() {
    allowed(&calling(&["time.now", "format.number"]));
    for name in ["events.send", "audio.play", "theme.color", "nope.x"] {
        let document = calling(&["time.now", name]);
        let refusal = check("widget", &document.encoded().unwrap()).unwrap();
        assert_eq!((refusal.place, refusal.reason), (Place::Function(1), format!("unknown function {name}")));
    }
}

#[test]
fn asynchronous_pages_name_the_first_used_function() {
    let mut document = calling(&["nope.unused", "nope.used"]);
    document.actions = vec![Action {
        ops: vec![ActionOp::Host { function: 1, args: vec![] }],
        overlap: loom_compiler::Overlap::Exclusive,
    }];
    refused(&document, "unknown function nope.used");
    document.actions[0].overlap = loom_compiler::Overlap::Together;
    refused(&document, "unknown function nope.unused");
}

#[test]
fn state_size() {
    let mut document = page(vec![]);
    let slot = |initial| vec![StateSlot { name: "s".into(), initial }];
    document.state = slot(list(vec![Value::Null; 16383]));
    allowed(&document);
    document.state = slot(list(vec![Value::Null; 16384]));
    refused(&document, BUDGET);
    let nest = |depth| (0..depth).fold(Value::Null, |inner, _| list(vec![inner]));
    document.state = slot(nest(16));
    allowed(&document);
    document.state = slot(nest(17));
    refused(&document, BUDGET);
}

#[test]
fn view_count() {
    allowed(&page(vec![node(NodeKind::Text); 1023]));
    refused(&page(vec![node(NodeKind::Text); 1024]), BUDGET);
}

#[test]
fn expression_count() {
    let mut document = page(vec![]);
    document.exprs = vec![Expr::new(vec![Instr::Push(Value::Int(1))]); 4096];
    allowed(&document);
    document.exprs.push(document.exprs[0].clone());
    refused(&document, BUDGET);
}

#[test]
fn action_count() {
    let mut document = page(vec![]);
    document.actions = vec![Action { ops: vec![], overlap: Default::default() }; 512];
    allowed(&document);
    document.actions.push(document.actions[0].clone());
    refused(&document, BUDGET);
}

#[test]
fn slot_count() {
    let mut document = page(vec![]);
    document.state = (0..128).map(|i| StateSlot { name: format!("s{i}").into(), initial: Value::Null }).collect();
    allowed(&document);
    document.state.push(StateSlot { name: "last".into(), initial: Value::Null });
    refused(&document, BUDGET);
}

#[test]
fn source_count() {
    let mut document = calling(&["time.now"]);
    document.state = vec![StateSlot { name: "s".into(), initial: Value::Null }];
    let source = Source { slot: 0, function: 0, args: vec![] };
    document.sources = vec![source.clone(); 12].into();
    allowed(&document);
    document.sources = vec![source; 13].into();
    refused(&document, BUDGET);
}

#[test]
fn compiled_size() {
    let sized = |size: usize| page(vec![with(NodeKind::Text, PropKey::Text, Value::string(&"a".repeat(size)))]);
    let base = sized(500_000).encoded().unwrap().len() - 500_000;
    allowed(&sized((512 << 10) - base));
    refused(&sized((512 << 10) - base + 1), BUDGET);
}

#[test]
fn unlisted_and_blocked_views() {
    let cases = [
        (
            NodeKind::Media,
            "Media is one of the unsupported views in message widgets: it plays account photos and videos through the app's media players, which reaches host data",
        ),
        (
            NodeKind::CodeField,
            "CodeField is one of the unsupported views in message widgets: it imitates Telegram's sign-in code entry, a phishing risk; use TextField",
        ),
        (
            NodeKind::Svg,
            "Svg is one of the unsupported views in message widgets: compiled vector paths are not bounded by the add-on budget; use SF Symbols or package images",
        ),
    ];
    for (kind, expected) in cases {
        let refusal = check("widget", &page(vec![node(NodeKind::Text), node(kind)]).encoded().unwrap()).unwrap();
        assert_eq!((refusal.place, refusal.reason.as_str()), (Place::Node(2), expected));
    }
    let unlisted = reason(&page(vec![node(NodeKind::KeyEntry)])).unwrap();
    assert!(
        unlisted.starts_with("keyEntry is one of the unsupported views in message widgets; use VStack, HStack, "),
        "{unlisted}"
    );
    assert!(unlisted.ends_with(", FireTimer, Scene3D, Particles"), "{unlisted}");
    for kind in [NodeKind::Conditional, NodeKind::ForEach, NodeKind::Bind, NodeKind::Scene3D, NodeKind::Particles] {
        allowed(&page(vec![node(kind)]));
    }
}

#[test]
fn blocked_modifiers() {
    let cases = [
        (PropKey::Svg, "Svg"),
        (PropKey::Shader, ".shader"),
        (PropKey::Rasterize, ".rasterize"),
        (PropKey::Replicate, ".replicate"),
        (PropKey::OnDrop, ".onDrop"),
        (PropKey::OnDropHover, ".onDrop"),
        (PropKey::Markdown, "markdown and rich text"),
        (PropKey::Rich, "markdown and rich text"),
        (PropKey::MaskContent, ".mask(content)"),
        (PropKey::Sound, "sound"),
        (PropKey::Audio, "sound"),
    ];
    for (key, name) in cases {
        let reason = reason(&page(vec![with(NodeKind::Text, key, Value::Int(1))])).unwrap();
        assert!(
            reason.starts_with(&format!("{name} is one of the unsupported views in message widgets: ")),
            "{reason}"
        );
    }
}

fn glass() -> Node {
    with(NodeKind::Rect, PropKey::Backdrop, record(&[("material", Value::string("menu"))]))
}

#[test]
fn raw_backdrop_filters() {
    allowed(&page(vec![glass()]));
    let reason =
        reason(&page(vec![with(NodeKind::Rect, PropKey::Backdrop, record(&[("blur", Value::Int(3))]))])).unwrap();
    assert!(reason.starts_with("Raw backdrop filters are one of the unsupported views in message widgets"), "{reason}");
}

#[test]
fn glass_count() {
    allowed(&page(vec![glass(); 16]));
    refused(&page(vec![glass(); 17]), "Glass and material backgrounds are limited to 16 views per document");
}

#[test]
fn glass_in_loops() {
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        refused(
            &page(vec![Node::new(kind, vec![], vec![2]), glass()]),
            "Glass and material backgrounds can't repeat inside for loops or lists; put one behind the whole list",
        );
    }
}

fn particles(fields: &[(&str, Value)]) -> Document {
    page(vec![with(NodeKind::Particles, PropKey::Particles, record(fields))])
}

#[test]
fn particle_options() {
    allowed(&particles(&[("color", Value::string("#fff")), ("velocity", Value::Int(1000))]));
    for name in ["engine", "file", "image", "cells"] {
        refused(&particles(&[(name, Value::string("a"))]), UNSUPPORTED);
    }
    for (name, maximum) in [("size", 32), ("lifetime", 5), ("lifetimeRange", 2), ("birthRate", 100), ("velocity", 1000)]
    {
        allowed(&particles(&[(name, Value::Int(maximum))]));
        refused(&particles(&[(name, Value::Int(maximum + 1))]), UNSUPPORTED);
        refused(&particles(&[(name, Value::Int(-maximum - 1))]), UNSUPPORTED);
        refused(&particles(&[(name, Value::Double(f64::INFINITY))]), UNSUPPORTED);
    }
    refused(&particles(&[("size", Value::string("big"))]), UNSUPPORTED);
    refused(&page(vec![with(NodeKind::Particles, PropKey::Particles, Value::Int(1))]), UNSUPPORTED);
    refused(&page(vec![with(NodeKind::Particles, PropKey::Image, Value::string("star"))]), UNSUPPORTED);
    allowed(&page(vec![with(NodeKind::Image, PropKey::Image, Value::string("star"))]));
}

#[test]
fn model_assets() {
    let node3d = |value| page(vec![with(NodeKind::Vstack, PropKey::Node3d, value)]);
    allowed(&node3d(record(&[("kind", Value::string("box"))])));
    refused(&node3d(record(&[("kind", Value::string("model"))])), UNSUPPORTED);
    refused(&node3d(record(&[("asset", Value::string("a"))])), UNSUPPORTED);
    refused(&node3d(Value::Int(1)), UNSUPPORTED);
    let built = |key: &str| {
        let mut document =
            page(vec![Node::new(NodeKind::Vstack, vec![Prop::new(PropKey::Node3d, PropValue::Expr(0))], vec![])]);
        document.exprs = vec![Expr::new(vec![Instr::Push(Value::Int(1)), Instr::MakeRecord([Rc::from(key)].into())])];
        document
    };
    allowed(&built("size"));
    refused(&built("asset"), UNSUPPORTED);
    let mut model = built("kind");
    model.exprs =
        vec![Expr::new(vec![Instr::Push(Value::string("model")), Instr::MakeRecord([Rc::from("kind")].into())])];
    refused(&model, UNSUPPORTED);
    model.exprs =
        vec![Expr::new(vec![Instr::Push(Value::string("box")), Instr::MakeRecord([Rc::from("kind")].into())])];
    allowed(&model);
}

#[test]
fn literal_model_kind_with_dynamic_or_duplicate_fields_is_refused() {
    let expr = |code: Vec<Instr>| {
        let mut document =
            page(vec![Node::new(NodeKind::Vstack, vec![Prop::new(PropKey::Node3d, PropValue::Expr(0))], vec![])]);
        document.state = vec![StateSlot { name: "s".into(), initial: Value::Int(1) }];
        document.exprs = vec![Expr::new(code)];
        document
    };
    refused(
        &expr(vec![
            Instr::Push(Value::string("model")),
            Instr::Slot(0),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("scale")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Slot(0),
            Instr::Push(Value::string("model")),
            Instr::MakeRecord([Rc::from("scale"), Rc::from("kind")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("model")),
            Instr::Push(Value::Int(1)),
            Instr::Push(Value::Int(2)),
            Instr::Binary(loom_compiler::BinaryOp::Add),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("scale")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("box")),
            Instr::Push(Value::string("model")),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("kind")].into()),
        ]),
        UNSUPPORTED,
    );
    allowed(&expr(vec![
        Instr::Push(Value::string("box")),
        Instr::Slot(0),
        Instr::MakeRecord([Rc::from("kind"), Rc::from("scale")].into()),
    ]));
    allowed(&expr(vec![Instr::Slot(0), Instr::MakeRecord([Rc::from("kind")].into())]));
    refused(
        &expr(vec![
            Instr::Push(Value::string("model")),
            Instr::Slot(0),
            Instr::JumpIfFalse(5),
            Instr::Push(Value::Int(1)),
            Instr::Jump(6),
            Instr::Push(Value::Int(2)),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("scale")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Slot(0),
            Instr::JumpIfFalse(4),
            Instr::Push(Value::Int(1)),
            Instr::Jump(5),
            Instr::Push(Value::Int(2)),
            Instr::Push(Value::string("model")),
            Instr::MakeRecord([Rc::from("scale"), Rc::from("kind")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("model")),
            Instr::Slot(0),
            Instr::ShortCircuit(loom_compiler::BinaryOp::And, 4),
            Instr::Slot(0),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("visible")].into()),
        ]),
        UNSUPPORTED,
    );
    let mut mapped = expr(vec![
        Instr::Push(Value::string("model")),
        Instr::Slot(0),
        Instr::Each(loom_compiler::EachOp::Map, 1, 0),
        Instr::MakeRecord([Rc::from("kind"), Rc::from("items")].into()),
    ]);
    mapped.exprs.push(Expr::new(vec![Instr::Local(0)]));
    refused(&mapped, UNSUPPORTED);
    refused(
        &expr(vec![
            Instr::Slot(0),
            Instr::JumpIfFalse(4),
            Instr::Push(Value::string("model")),
            Instr::Jump(5),
            Instr::Push(Value::string("model")),
            Instr::MakeRecord([Rc::from("kind")].into()),
        ]),
        UNSUPPORTED,
    );
    allowed(&expr(vec![
        Instr::Slot(0),
        Instr::JumpIfFalse(4),
        Instr::Push(Value::string("model")),
        Instr::Jump(5),
        Instr::Push(Value::string("box")),
        Instr::MakeRecord([Rc::from("kind")].into()),
    ]));
    allowed(&expr(vec![
        Instr::Push(Value::string("box")),
        Instr::Slot(0),
        Instr::JumpIfFalse(5),
        Instr::Push(Value::Int(1)),
        Instr::Jump(6),
        Instr::Push(Value::Int(2)),
        Instr::MakeRecord([Rc::from("kind"), Rc::from("scale")].into()),
    ]));
    for prefix in [
        Instr::Field("a".into()),
        Instr::Store(0),
        Instr::Binary(loom_compiler::BinaryOp::Add),
        Instr::JumpIfFalse(1),
    ] {
        refused(
            &expr(vec![
                prefix,
                Instr::Push(Value::string("model")),
                Instr::MakeRecord([Rc::from("kind")].into()),
            ]),
            UNSUPPORTED,
        );
    }
}

fn tilemap(change: &str, value: Value) -> Value {
    let pixels = record(&[("pixels", record(&[("w", Value::Int(1))]))]);
    let mut fields = vec![
        ("w", Value::Int(64)),
        ("h", Value::Int(128)),
        ("tw", Value::Int(16)),
        ("th", Value::Int(16)),
        ("tilesets", list(vec![pixels])),
        ("layers", list(vec![Value::Int(0); 4])),
    ];
    if let Some(field) = fields.iter_mut().find(|field| field.0 == change) {
        field.1 = value;
    }
    record(&[("kind", Value::string("tilemap")), ("map", record(&fields))])
}

#[test]
fn game_art() {
    let game = |value| page(vec![with(NodeKind::Rect, PropKey::Game, value)]);
    let sheet = |pixels| record(&[("kind", Value::string("sprite")), ("sheet", record(&[("pixels", pixels)]))]);
    allowed(&game(sheet(record(&[]))));
    refused(&game(sheet(Value::Int(1))), UNSUPPORTED);
    allowed(&game(tilemap("", Value::Null)));
    for (field, value) in [
        ("h", Value::Int(129)),
        ("w", Value::Int(0)),
        ("tw", Value::Int(17)),
        ("th", Value::Int(0)),
        ("tilesets", list(vec![])),
        ("tilesets", list(vec![record(&[])])),
        ("layers", list(vec![Value::Int(0); 5])),
    ] {
        refused(&game(tilemap(field, value)), UNSUPPORTED);
    }
}

#[test]
fn emitters_and_tilemaps() {
    allowed(&page(vec![node(NodeKind::Particles); 4]));
    refused(&page(vec![node(NodeKind::Particles); 5]), EFFECTS);
    let map = with(NodeKind::Rect, PropKey::Game, tilemap("", Value::Null));
    allowed(&page(vec![map.clone()]));
    refused(&page(vec![map.clone(); 2]), EFFECTS);
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        for child in [node(NodeKind::Particles), map.clone()] {
            refused(&page(vec![Node::new(kind, vec![], vec![2]), child]), EFFECTS);
        }
    }
}

#[test]
fn duplicate_game_properties_cannot_bypass_tilemap_limits() {
    let sprite = record(&[("kind", Value::string("sprite")), ("sheet", record(&[("pixels", record(&[]))]))]);
    let map = tilemap("", Value::Null);
    let plain_map = with(NodeKind::Rect, PropKey::Game, map.clone());
    let masked_map = Node::new(
        NodeKind::Rect,
        vec![
            Prop::new(PropKey::Game, PropValue::Constant(sprite.clone())),
            Prop::new(PropKey::Game, PropValue::Constant(map)),
        ],
        vec![],
    );
    allowed(&page(vec![masked_map.clone()]));
    refused(&page(vec![masked_map.clone(); 2]), EFFECTS);
    refused(&page(vec![plain_map, masked_map.clone()]), EFFECTS);
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        refused(&page(vec![Node::new(kind, vec![], vec![2]), masked_map.clone()]), EFFECTS);
    }

    let map_data = match tilemap("", Value::Null) {
        Value::Record(fields) => fields.get("map").cloned().unwrap(),
        _ => unreachable!(),
    };
    let expr_masked = |nodes: Vec<Node>| {
        let mut document = page(nodes);
        document.exprs = vec![Expr::new(vec![
            Instr::Push(Value::string("tilemap")),
            Instr::Push(map_data.clone()),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("map")].into()),
        ])];
        document
    };
    let expr_node = Node::new(
        NodeKind::Rect,
        vec![
            Prop::new(PropKey::Game, PropValue::Constant(sprite)),
            Prop::new(PropKey::Game, PropValue::Expr(0)),
        ],
        vec![],
    );
    allowed(&expr_masked(vec![expr_node.clone()]));
    refused(&expr_masked(vec![expr_node.clone(); 2]), EFFECTS);
    for kind in [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist] {
        refused(&expr_masked(vec![Node::new(kind, vec![], vec![2]), expr_node.clone()]), EFFECTS);
    }
}

#[test]
fn operations_in_a_block() {
    let block = |ops| {
        let mut document = page(vec![]);
        document.state = vec![StateSlot { name: "s".into(), initial: Value::Bool(false) }];
        document.exprs = vec![Expr::new(vec![Instr::Push(Value::Bool(true))])];
        document.actions = vec![Action { ops, overlap: Default::default() }];
        document
    };
    let toggles = |count| vec![ActionOp::Toggle { slot: 0 }; count];
    for count in [128, 129] {
        let nested = [
            toggles(count),
            vec![ActionOp::Animate { duration: 1, curve: None, ops: toggles(count) }],
            vec![ActionOp::IfElse { cond: 0, then: toggles(count), otherwise: vec![] }],
            vec![ActionOp::IfElse { cond: 0, then: vec![], otherwise: toggles(count) }],
        ];
        for ops in nested {
            let expected = (count > 128).then_some("Widget action exceeds 128 operations");
            assert_eq!(reason(&block(ops)).as_deref(), expected);
        }
    }
}

#[test]
fn compiled_vector_paths() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r#"Svg("<svg viewBox='0 0 2 2'><path d='M0 0L2 2Z'/></svg>")"#;
    let mut document = loom_compiler::compile(source, &options).unwrap().document;
    assert!(!document.vectors().is_empty());
    for node in &mut document.nodes {
        *node = Node::new(NodeKind::Text, vec![], node.children.clone());
    }
    refused(&document, UNSUPPORTED);
}

#[test]
fn built_game_art() {
    let pixels = record(&[("pixels", record(&[]))]);
    let built = |kind: &str, keys: &[&str], data: Value| {
        let mut document =
            page(vec![Node::new(NodeKind::Rect, vec![Prop::new(PropKey::Game, PropValue::Expr(0))], vec![])]);
        let code = vec![
            Instr::Push(Value::string(kind)),
            Instr::Push(data),
            Instr::MakeRecord(keys.iter().map(|&key| Rc::from(key)).collect()),
        ];
        document.exprs = vec![Expr::new(code)];
        document
    };
    allowed(&built("sprite", &["kind", "sheet"], pixels.clone()));
    refused(&built("tilemap", &["kind", "sheet"], pixels.clone()), UNSUPPORTED);
    refused(&built("sprite", &["other", "sheet"], pixels.clone()), UNSUPPORTED);
    refused(&built("sprite", &["sheet", "kind"], pixels.clone()), UNSUPPORTED);
    refused(&built("sprite", &["kind", "map", "sheet"], pixels.clone()), UNSUPPORTED);
    refused(&built("sprite", &["kind", "sheet"], record(&[])), UNSUPPORTED);
}

#[test]
fn built_game_art_validates_actual_kind_and_rejects_duplicate_kind() {
    let pixels = record(&[("pixels", record(&[]))]);
    let map = tilemap("", Value::Null);
    let map_data = match map {
        Value::Record(fields) => fields.get("map").cloned().unwrap(),
        _ => unreachable!(),
    };
    let expr = |code: Vec<Instr>| {
        let mut document =
            page(vec![Node::new(NodeKind::Rect, vec![Prop::new(PropKey::Game, PropValue::Expr(0))], vec![])]);
        document.state = vec![StateSlot { name: "s".into(), initial: Value::Int(1) }];
        document.exprs = vec![Expr::new(code)];
        document
    };
    allowed(&expr(vec![
        Instr::Push(Value::string("sprite")),
        Instr::Slot(0),
        Instr::Push(pixels.clone()),
        Instr::MakeRecord([Rc::from("kind"), Rc::from("frame"), Rc::from("sheet")].into()),
    ]));
    allowed(&expr(vec![
        Instr::Push(Value::string("sprite")),
        Instr::Slot(0),
        Instr::JumpIfFalse(5),
        Instr::Push(Value::Int(1)),
        Instr::Jump(6),
        Instr::Push(Value::Int(2)),
        Instr::Push(pixels.clone()),
        Instr::MakeRecord([Rc::from("kind"), Rc::from("frame"), Rc::from("sheet")].into()),
    ]));
    refused(
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(Value::string("tilemap")),
            Instr::Push(pixels.clone()),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("kind"), Rc::from("sheet")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("tilemap")),
            Instr::Push(Value::string("sprite")),
            Instr::Push(map_data),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("kind"), Rc::from("map")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::MakeRecord([Rc::from("wrapped")].into()),
            Instr::Push(pixels.clone()),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("sheet")].into()),
        ]),
        UNSUPPORTED,
    );
    refused(
        &expr(vec![
            Instr::Push(Value::string("sprite")),
            Instr::Push(Value::string("other")),
            Instr::Push(pixels),
            Instr::MakeRecord([Rc::from("kind"), Rc::from("sheet")].into()),
        ]),
        UNSUPPORTED,
    );
}

#[test]
fn values_the_page_does_not_hold_as_constants() {
    let bound = |kind, key, value| {
        let mut document = page(vec![Node::new(kind, vec![Prop::new(key, value)], vec![])]);
        document.state = vec![StateSlot { name: "s".into(), initial: Value::Null }];
        document.exprs = vec![Expr::new(vec![Instr::Push(record(&[("size", Value::Int(1))]))])];
        document
    };
    refused(&bound(NodeKind::Particles, PropKey::Particles, PropValue::Expr(0)), UNSUPPORTED);
    refused(&bound(NodeKind::Vstack, PropKey::Node3d, PropValue::Binding(0)), UNSUPPORTED);
}
