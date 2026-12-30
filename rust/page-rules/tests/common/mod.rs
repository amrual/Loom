#![allow(dead_code)]

use std::rc::Rc;

use loom_compiler::{
    Document, Node, NodeKind, Options, Prop, PropKey, PropValue, Record, Trust, Value, libraries::Libraries,
};
use loom_page_rules::{Refusal, check};

pub fn refusal(set: &str, document: &Document) -> Option<Refusal> {
    check(set, &document.encoded().unwrap())
}

pub fn empty() -> Document {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::Untrusted,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile("VStack {}", &options).unwrap().document
}

pub fn page(nodes: Vec<Node>) -> Document {
    let mut document = empty();
    let held: Vec<i32> = nodes.iter().flat_map(|node| node.children.clone()).collect();
    let top = (1..=nodes.len() as i32).filter(|index| !held.contains(index)).collect();
    document.nodes = vec![Node::new(NodeKind::Vstack, vec![], top)];
    document.nodes.extend(nodes);
    document.root = 0;
    document
}

pub fn node(kind: NodeKind) -> Node {
    Node::new(kind, vec![], vec![])
}

pub fn with(kind: NodeKind, key: PropKey, value: Value) -> Node {
    Node::new(kind, vec![Prop::new(key, PropValue::Constant(value))], vec![])
}

pub fn record(fields: &[(&str, Value)]) -> Value {
    Value::Record(Record::from_pairs(fields.iter().map(|(key, value)| (Rc::from(*key), value.clone()))))
}

pub fn list(items: Vec<Value>) -> Value {
    Value::List(Rc::new(items))
}
