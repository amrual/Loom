mod common;

use std::rc::Rc;

use common::{node, page, record, refusal, with};
use loom_compiler::{
    Action, ActionOp, Document, Node, NodeKind, Overlap, PropKey, Source, StateSlot, Value,
};
use loom_page_rules::{Place, check};

fn reason(set: &str, document: &Document) -> String {
    refusal(set, document).map(|refusal| refusal.reason).unwrap_or_default()
}

fn status() -> Node {
    with(NodeKind::Media, PropKey::Image, Value::String("skin.status".into()))
}

/// One broken rule each, in the order they are checked.
fn broken() -> Vec<(&'static str, Box<dyn Fn(&mut Document)>)> {
    let add = |node: Node| {
        move |document: &mut Document| {
            let index = document.nodes.len() as i32;
            document.nodes.push(node.clone());
            document.nodes[0].children.push(index);
        }
    };
    vec![
        ("shows media only as skin.status", Box::new(add(node(NodeKind::Media)))),
        ("has no inputs", Box::new(add(node(NodeKind::TextField)))),
        ("at most 2048 views", Box::new(|d| d.nodes.extend(vec![node(NodeKind::Text); 2048]))),
        ("at most 8192 expressions", Box::new(|d| d.exprs.extend(vec![loom_compiler::Expr::new(vec![]); 8193]))),
        ("at most 128 states", Box::new(|d| {
            d.state.extend((0..129).map(|i| StateSlot { name: format!("s{i}").into(), initial: Value::Null }))
        })),
        ("at most 8 sources", Box::new(|d| {
            d.functions.push("skin.account".into());
            d.state.push(StateSlot { name: "from".into(), initial: Value::Null });
            d.sources = vec![Source { slot: 0, function: 0, args: vec![] }; 9].into();
        })),
        ("at most 512 actions", Box::new(|d| {
            d.actions.extend(vec![Action { ops: vec![], overlap: Overlap::default() }; 513])
        })),
        ("declares no screen settings", Box::new(|d| {
            d.meta = loom_compiler::Record::from_pairs([(Rc::from("title"), Value::Int(1))].into_iter())
        })),
        ("state of a skin screen is too large", Box::new(|d| {
            d.state.push(StateSlot { name: "big".into(), initial: Value::String("a".repeat(513 << 10).into()) })
        })),
        ("unsupported views in background", Box::new(add(node(NodeKind::Scene3D)))),
        ("Raw backdrop filters", Box::new(add(with(
            NodeKind::Vstack,
            PropKey::Backdrop,
            record(&[("blur", Value::Int(4))]),
        )))),
        ("sends no events", Box::new(|d| {
            d.actions.push(Action {
                ops: vec![ActionOp::Emit { name: "go".into(), args: vec![] }],
                overlap: Overlap::default(),
            })
        })),
        ("can't call app.open", Box::new(|d| d.functions.push("app.open".into()))),
    ]
}

#[test]
fn a_passive_screen_is_admitted_by_both_sets() {
    let document = page(vec![node(NodeKind::Text), node(NodeKind::Image)]);
    for set in ["skin", "skinReplacement"] {
        assert_eq!(refusal(set, &document), None, "{set}");
    }
}

#[test]
fn each_rule_refuses_with_its_own_reason() {
    for (expected, break_it) in broken() {
        let mut document = page(vec![node(NodeKind::Text)]);
        break_it(&mut document);
        let got = reason("skin", &document);
        assert!(got.contains(expected), "expected {expected:?}, got {got:?}");
    }
}

#[test]
fn of_two_broken_rules_the_earlier_one_answers() {
    let rules = broken();
    for (index, (expected, first)) in rules.iter().enumerate() {
        for (later, second) in &rules[index + 1..] {
            let mut document = page(vec![node(NodeKind::Text)]);
            second(&mut document);
            first(&mut document);
            let got = reason("skin", &document);
            assert!(got.contains(expected), "{expected:?} before {later:?}, got {got:?}");
        }
    }
}

#[test]
fn an_added_screen_shows_the_status_and_calls_the_skin_functions() {
    let mut document = page(vec![status()]);
    document.functions = ["account", "open", "switchAccount", "night", "status", "show"]
        .map(|name| Rc::from(format!("skin.{name}")))
        .to_vec();
    assert_eq!(refusal("skin", &document), None);
    let replaced = reason("skinReplacement", &document);
    assert!(replaced.contains("unsupported views"), "{replaced}");
    document.nodes.truncate(1);
    document.nodes[0].children.clear();
    let refused = refusal("skinReplacement", &document).unwrap();
    assert_eq!((refused.place, refused.reason.as_str()), (Place::Function(0), "A skin screen can't call skin.account"));
}

#[test]
fn contract_version_is_the_only_setting() {
    let mut document = page(vec![]);
    document.meta = loom_compiler::Record::from_pairs([(Rc::from("contractVersion"), Value::Int(2))].into_iter());
    assert_eq!(refusal("skin", &document), None);
}

#[test]
fn bytes_that_are_no_page_are_refused() {
    let mut bytes = page(vec![node(NodeKind::Text)]).encoded().unwrap();
    for set in ["skin", "skinReplacement"] {
        for cut in 0..bytes.len() {
            assert!(check(set, &bytes[..cut]).is_some(), "{set} {cut}");
        }
    }
    bytes[4] = u8::MAX;
    assert!(check("skin", &bytes).is_some());
}

#[test]
fn duplicate_image_properties_on_media_must_all_be_skin_status() {
    use loom_compiler::{Expr, Instr, Prop, PropValue};

    let media_with = |props: Vec<Prop>| {
        let mut document = page(vec![Node::new(NodeKind::Media, props, vec![])]);
        document.state = vec![StateSlot { name: "s".into(), initial: Value::String("other".into()) }];
        document.exprs = vec![Expr::new(vec![Instr::Push(Value::String("other".into()))])];
        document.actions = vec![Action { ops: vec![], overlap: Overlap::default() }];
        document
    };
    let status_prop = Prop::new(PropKey::Image, PropValue::Constant(Value::String("skin.status".into())));
    for other in [
        PropValue::Constant(Value::String("other".into())),
        PropValue::Constant(Value::Int(1)),
        PropValue::Constant(Value::Null),
        PropValue::Expr(0),
        PropValue::Binding(0),
        PropValue::Action(0),
    ] {
        let other_prop = Prop::new(PropKey::Image, other);
        let after = refusal("skin", &media_with(vec![status_prop.clone(), other_prop.clone()])).unwrap();
        assert_eq!((after.place, after.reason.as_str()), (Place::Node(1), "A skin screen shows media only as skin.status"));
        let before = refusal("skin", &media_with(vec![other_prop, status_prop.clone()])).unwrap();
        assert_eq!((before.place, before.reason.as_str()), (Place::Node(1), "A skin screen shows media only as skin.status"));
    }
    assert_eq!(refusal("skin", &media_with(vec![status_prop.clone(), status_prop])), None);
}
