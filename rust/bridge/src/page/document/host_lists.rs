use loom_compiler::{PropKey, changes::decoders::is_valid_screen_id};
use loom_runtime::{
    document::{ActionOp, Document, HostCall, Instruction, asks_image_sizes},
    environment::Environment,
    layout::tree::Kind,
    model::{ExprId, Property, PropertyValue, StringId, TableRange, Value},
    session::{Input, expression::evaluate},
};
use std::collections::HashSet;

const SCREENS: usize = 64;
const DEPTH: usize = 4;

pub(crate) const READS_IMAGE_SIZES: u32 = 1 << 0;
pub(crate) const WAITS: u32 = 1 << 1;

pub(super) fn flags(document: &Document<'_>) -> u32 {
    let waits = document.program.actions.iter().any(|action| action.exclusive)
        || document.program.operations.iter().any(|op| matches!(op, ActionOp::AwaitHost(..) | ActionOp::AwaitGroup(..) | ActionOp::Jump(_)));
    (if asks_image_sizes(document) { READS_IMAGE_SIZES } else { 0 }) | if waits { WAITS } else { 0 }
}

pub(super) fn exclusive(document: &Document<'_>) -> Vec<u32> {
    let actions = document.program.actions.iter().enumerate();
    actions.filter(|(_, action)| action.exclusive).map(|(index, _)| index as u32).collect()
}

#[derive(Default)]
struct Names<'a> {
    seen: HashSet<&'a str>,
    found: Vec<u32>,
}

impl<'a> Names<'a> {
    fn add(&mut self, document: &'a Document<'_>, id: StringId) {
        if let Some(text) = document.constants.string(id)
            && !text.is_empty()
            && self.seen.insert(text)
        {
            self.found.push(id.0);
        }
    }
}

fn texts(document: &Document<'_>, wanted: impl Fn(&Property) -> bool) -> Vec<u32> {
    let mut names = Names::default();
    for node in &document.tree.nodes {
        for property in node.properties.slice(&document.tree.properties).unwrap_or_default() {
            if let PropertyValue::Constant(Value::String(id)) = property.value
                && wanted(property)
            {
                names.add(document, id);
            }
        }
    }
    names.found
}

pub(super) fn images(document: &Document<'_>) -> Vec<u32> {
    let keys = [PropKey::Image as u16, PropKey::Checkmark as u16, PropKey::CancelIcon as u16];
    texts(document, |property| keys.contains(&property.key))
}

pub(super) fn ids(document: &Document<'_>) -> Vec<u32> {
    texts(document, |property| property.key == PropKey::Id as u16)
}

pub(super) fn roles(document: &Document<'_>) -> Vec<u32> {
    texts(document, |property| property.key == PropKey::AccessibilityRole as u16)
}

pub(super) fn events(document: &Document<'_>) -> Vec<[u32; 2]> {
    let mut seen = HashSet::new();
    let operations = document.program.operations.iter();
    let emitted = operations.filter_map(|operation| match operation {
        ActionOp::Emit(name, arguments) => Some([name.0, arguments.count]),
        _ => None,
    });
    emitted.filter(|&event| seen.insert(event)).collect()
}

struct Screens<'a, 'd> {
    document: &'a Document<'d>,
    names: Names<'a>,
}

impl Screens<'_, '_> {
    fn text(&mut self, id: StringId) {
        if self.names.found.len() < SCREENS
            && self
                .document
                .constants
                .string(id)
                .is_some_and(|text| text.contains('.') && is_valid_screen_id(text))
        {
            self.names.add(self.document, id);
        }
    }

    fn value(&mut self, value: Value, depth: usize) {
        match value {
            Value::String(id) => self.text(id),
            Value::List(range) if depth < DEPTH => {
                for &item in self.document.constants.list(range).unwrap_or_default() {
                    self.value(item, depth + 1);
                }
            }
            Value::Record(id) if depth < DEPTH => {
                let Some((keys, values)) = self.document.constants.record(id) else {
                    return;
                };
                for &key in keys {
                    self.text(key);
                }
                for &item in values {
                    self.value(item, depth + 1);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn screens(document: &Document<'_>) -> Vec<u32> {
    let mut screens = Screens { document, names: Names::default() };
    for instruction in &document.program.instructions {
        match instruction {
            Instruction::Push(value) => screens.value(*value, 0),
            Instruction::Record(keys) => {
                for &key in keys.slice(&document.program.literal_keys).unwrap_or_default() {
                    screens.text(key);
                }
            }
            _ => {}
        }
    }
    for slot in &document.slots {
        screens.value(slot.initial, 0);
    }
    for property in &document.tree.properties {
        if let PropertyValue::Constant(value) = property.value {
            screens.value(value, 0);
        }
    }
    screens.names.found
}

pub(super) fn plan(document: &Document<'_>) -> Option<u32> {
    if document.slots.len() != 1 || !document.sources.is_empty() {
        return None;
    }
    let tree = &document.tree;
    let root = tree.node(document.root)?;
    if !matches!(Kind::from_code(root.kind)?, Kind::VStack | Kind::HStack | Kind::ZStack) {
        return None;
    }
    let row = tree.node(*root.children.slice(&tree.children)?.first()?)?;
    if Kind::from_code(row.kind)? != Kind::Bind {
        return None;
    }
    let items = row.properties.slice(&tree.properties)?.iter().find(|p| p.key == PropKey::Items as u16)?;
    match items.value {
        PropertyValue::Expression(expression) => Some(expression.0),
        _ => None,
    }
}

pub(super) fn opening(document: &Document<'_>) -> Vec<[u32; 2]> {
    let program = &document.program;
    let operations = document
        .handler("openingMeta")
        .and_then(|handler| program.actions.get(handler.action.0 as usize))
        .and_then(|action| action.ops.slice(&program.operations))
        .unwrap_or_default();
    let entry = |operation: &ActionOp| match operation {
        ActionOp::Emit(key, arguments) => {
            Some([key.0, arguments.slice(&program.arguments)?.first()?.0])
        }
        _ => None,
    };
    operations.iter().filter_map(entry).collect()
}

fn constant_text(document: &Document<'_>, expression: ExprId) -> Option<String> {
    let program = &document.program;
    let code = program.expressions.get(expression.0 as usize)?.slice(&program.instructions)?;
    if let &[Instruction::Push(value)] = code {
        let Value::String(id) = value else { return None; };
        return document.constants.string(id).map(Into::into);
    }
    let joins = |instruction: &Instruction| {
        matches!(instruction, Instruction::Push(_) | Instruction::Concat(_) | Instruction::Binary(ADD))
    };
    if !code.iter().all(joins) {
        return None;
    }
    let slots = vec![Input::Null; document.slots.len()];
    evaluate(document, expression, &slots, &[], Environment::default(), false, |values, value, _| match value {
        Value::String(id) => values.string(id).ok().map(Into::into),
        _ => None,
    })
    .ok()?
}

const ADD: u8 = loom_compiler::BinaryOp::Add as u8;

fn call(document: &Document<'_>, call: &HostCall, argument: usize) -> (u32, Option<String>) {
    let arguments = call.arguments.slice(&document.program.arguments).unwrap_or_default();
    (call.function, arguments.get(argument).and_then(|&expression| constant_text(document, expression)))
}

pub(super) fn calls(document: &Document<'_>) -> Vec<(u32, Option<String>)> {
    let mut found = Vec::new();
    for operation in &document.program.operations {
        match operation {
            ActionOp::Host(host) | ActionOp::AwaitHost(host, _) => found.push(call(document, host, 0)),
            ActionOp::AwaitGroup(_, branches, _) => {
                let branches = branches.slice(&document.program.branches).unwrap_or_default();
                found.extend(branches.iter().map(|branch| call(document, branch, 0)));
            }
            _ => {}
        }
    }
    found
}

pub(super) fn source_calls(document: &Document<'_>) -> Vec<(u32, Option<String>)> {
    document.sources.iter().map(|source| call(document, &source.call, 1)).collect()
}

pub(super) fn fields(document: &Document<'_>) -> Vec<u32> {
    let mut names = Names::default();
    for instruction in &document.program.instructions {
        if let Instruction::Field(name) = instruction {
            names.add(document, *name);
        }
    }
    names.found
}

pub(super) fn sole_events(document: &Document<'_>) -> Vec<u32> {
    let sole = |mut operations: TableRange| {
        loop {
            match operations.slice(&document.program.operations)? {
                &[ActionOp::Emit(name, _)] => return Some(name.0),
                &[ActionOp::If(_, yes, no)] if no.count == 0 => operations = yes,
                _ => return None,
            }
        }
    };
    document.program.actions.iter().map(|action| sole(action.ops).unwrap_or(u32::MAX)).collect()
}
