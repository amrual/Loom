use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    document::{Document, Instruction},
    model::{ExprId, Node, PropertyValue, Value},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Page,
    Function(usize),
    Node(usize),
    Action(usize),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    pub place: Place,
    pub reason: String,
}

impl Refusal {
    pub(crate) fn page(reason: impl Into<String>) -> Self {
        Self::at(Place::Page, reason)
    }

    pub(crate) fn at(place: Place, reason: impl Into<String>) -> Self {
        Self { place, reason: reason.into() }
    }
}

pub(crate) type Verdict = Result<(), Refusal>;

pub(crate) struct Page<'a> {
    pub(crate) document: Document<'a>,
    pub(crate) bytes: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Fields<'p> {
    page: &'p Page<'p>,
    keys: &'p [loom_runtime::model::StringId],
    values: &'p [Value],
}

impl<'p> Fields<'p> {
    pub(crate) fn iter(self) -> impl Iterator<Item = (&'p str, Value)> {
        self.keys.iter().zip(self.values).map(move |(&key, &value)| (self.page.string(key), value))
    }

    pub(crate) fn get(self, name: &str) -> Option<Value> {
        self.iter().find(|(key, _)| loom_strings::equal(key, name)).map(|(_, value)| value)
    }

    pub(crate) fn has(self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

impl<'a> Page<'a> {
    pub(crate) fn string(&self, id: loom_runtime::model::StringId) -> &str {
        self.document.constants.string(id).unwrap_or_default()
    }

    pub(crate) fn nodes(&self) -> impl Iterator<Item = (usize, &Node)> {
        self.document.tree.nodes.iter().enumerate()
    }

    pub(crate) fn props(&self, node: &Node) -> impl Iterator<Item = (u16, PropertyValue)> {
        node.properties.slice(&self.document.tree.properties).unwrap_or_default().iter().map(|p| (p.key, p.value))
    }

    pub(crate) fn prop(&self, node: &Node, key: PropKey) -> Option<PropertyValue> {
        self.props(node).find(|&(name, _)| name == key as u16).map(|(_, value)| value)
    }

    pub(crate) fn is(node: &Node, kind: NodeKind) -> bool {
        u16::from(node.kind) == kind as u16
    }

    pub(crate) fn below(&self, loops: &[NodeKind]) -> Vec<bool> {
        let nodes = &self.document.tree.nodes;
        let children = |node: &Node| node.children.slice(&self.document.tree.children).unwrap_or_default();
        let mut below = vec![false; nodes.len()];
        let mut pending: Vec<_> = nodes
            .iter()
            .filter(|node| loops.iter().any(|&kind| Self::is(node, kind)))
            .flat_map(|node| children(node).iter().copied())
            .collect();
        while let Some(id) = pending.pop() {
            let index = id.0 as usize;
            let Some(node) = nodes.get(index) else { continue };
            if !std::mem::replace(&mut below[index], true) {
                pending.extend_from_slice(children(node));
            }
        }
        below
    }

    pub(crate) fn repeated(&self) -> Vec<bool> {
        self.below(&[NodeKind::ForEach, NodeKind::List, NodeKind::Hlist])
    }

    pub(crate) fn handlers(&self) -> impl Iterator<Item = &str> {
        self.document.handlers.iter().map(|handler| self.string(handler.name))
    }

    pub(crate) fn pushed(&self, expr: ExprId) -> impl Iterator<Item = Value> {
        self.code(expr).unwrap_or_default().iter().filter_map(|instruction| match instruction {
            Instruction::Push(value) => Some(*value),
            _ => None,
        })
    }

    pub(crate) fn truthy(&'a self, value: Value) -> bool {
        match value {
            Value::Null => false,
            Value::Bool(b) => b,
            Value::Int(i) => i != 0,
            Value::Double(d) => d != 0.0,
            Value::String(_) => self.text(value).is_some_and(|text| !text.is_empty()),
            Value::List(_) => self.list(value).is_some_and(|items| !items.is_empty()),
            Value::Record(_) => self.record(value).is_some_and(|fields| fields.iter().next().is_some()),
            Value::Spans(_) => true,
        }
    }

    pub(crate) fn code(&self, expr: ExprId) -> Option<&[Instruction]> {
        self.document.program.expressions.get(expr.0 as usize)?.slice(&self.document.program.instructions)
    }

    pub(crate) fn built_keys(&'a self, expr: ExprId) -> Option<impl Iterator<Item = &'a str>> {
        let Instruction::Record(keys) = self.code(expr)?.last()? else { return None };
        Some(keys.slice(&self.document.program.literal_keys)?.iter().map(move |&key| self.string(key)))
    }

    pub(crate) fn builds(&'a self, expr: ExprId, name: &str) -> bool {
        self.built_keys(expr).is_some_and(|mut keys| keys.any(|key| loom_strings::equal(key, name)))
    }

    pub(crate) fn record(&'a self, value: Value) -> Option<Fields<'a>> {
        let Value::Record(id) = value else { return None };
        let (keys, values) = self.document.constants.record(id)?;
        Some(Fields { page: self, keys, values })
    }

    pub(crate) fn list(&self, value: Value) -> Option<&[Value]> {
        let Value::List(range) = value else { return None };
        self.document.constants.list(range)
    }

    pub(crate) fn text(&self, value: Value) -> Option<&str> {
        let Value::String(id) = value else { return None };
        self.document.constants.string(id)
    }

    pub(crate) fn double(&self, value: Value) -> Option<f64> {
        match value {
            Value::Int(i) => Some(i as f64),
            Value::Double(d) => Some(d),
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            Value::String(_) => loom_runtime::number::parse_double(self.text(value)?),
            _ => None,
        }
    }

    pub(crate) fn int(&self, value: Value) -> Option<i64> {
        match value {
            Value::Int(i) => Some(i),
            Value::Double(d) => (d.is_finite() && d.abs() < 9.2e18).then_some(d as i64),
            Value::Bool(b) => Some(b.into()),
            Value::String(_) => loom_runtime::number::parse_int(self.text(value)?),
            _ => None,
        }
    }

    pub(crate) fn fits_value_budget(&'a self, maximum: usize) -> bool {
        let mut left = maximum as i64;
        self.document.slots.iter().all(|slot| self.fits(slot.initial, 0, &mut left))
    }

    fn fits(&'a self, value: Value, depth: usize, left: &mut i64) -> bool {
        *left -= 32;
        if *left < 0 || depth > 16 {
            return false;
        }
        match value {
            Value::List(_) => {
                self.list(value).is_some_and(|items| items.iter().all(|&item| self.fits(item, depth + 1, left)))
            }
            Value::Record(_) => self.record(value).is_some_and(|fields| {
                fields.iter().all(|(key, item)| {
                    *left -= key.len() as i64;
                    self.fits(item, depth + 1, left)
                })
            }),
            Value::String(_) => {
                *left -= self.text(value).map_or(0, str::len) as i64;
                *left >= 0
            }
            Value::Spans(_) => false,
            _ => true,
        }
    }
}
