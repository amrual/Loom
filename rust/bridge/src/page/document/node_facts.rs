//! What the host asks about each node and state slot, counted once when the document is decoded. The bits
//! are those of `loom_page.h`.

use loom_compiler::PropKey;
use loom_runtime::{
    document::{Document, Instruction},
    layout::tree::Kind,
    model::{Node, Property, PropertyValue, StringId, Value},
};

pub(crate) const HOLDS_TOOLTIP: u32 = 1 << 0;
pub(crate) const CHANGES_CONTENT: u32 = 1 << 2;
pub(crate) const SWAPS_CONTENT: u32 = 1 << 3;
pub(crate) const ANIMATES: u32 = 1 << 4;
pub(crate) const MATCHES_GEOMETRY: u32 = 1 << 5;
pub(crate) const TIMED: u32 = 1 << 6;
pub(crate) const CUBE: u32 = 1 << 7;
pub(crate) const TILTS: u32 = 1 << 8;
pub(crate) const HOLDS_SCROLLS: u32 = 1 << 9;
pub(crate) const ROWS_SIZED: u32 = 1 << 10;
pub(crate) const ROW_KEY_IS_LOCAL: u32 = 1 << 11;
pub(crate) const LIVE_SCROLL_STYLE: u32 = 1 << 12;
pub(crate) const SCROLL_STYLE: [PropKey; 3] = [PropKey::ScrollIndicators, PropKey::ContentInsets, PropKey::ScrollerInsets];
pub(crate) const STYLED_TEXT: u32 = 1 << 13;
pub(crate) const HIDES_TEXT: u32 = 1 << 14;
pub(crate) const HOLDS_MODEL: u32 = 1 << 15;
pub(crate) const HIDES_LOOSE_TEXT: u32 = 1 << 16;
pub(crate) const HOLDS_FIELDS: u32 = 1 << 24;

/// What the properties of one node say, before the kind of the node is looked at.
const TIP: u32 = 1 << 17;
const CONTENT: u32 = 1 << 18;
const CHANGING: u32 = 1 << 19;
const SCROLLS: u32 = 1 << 20;
const FONT: u32 = 1 << 21;
const PRIVATE: u32 = 1 << 22;
const NODE3D: u32 = 1 << 23;

/// Looked up by the property key: a document is decoded on every first use, so each node is read once.
static BY_KEY: [u32; 512] = {
    let mut facts = [0; 512];
    facts[PropKey::Tooltip as usize] = TIP;
    facts[PropKey::ContentTransition as usize] = CONTENT | CHANGING;
    facts[PropKey::Counter as usize] = CHANGING;
    facts[PropKey::Crossfade as usize] = CHANGING;
    facts[PropKey::Animation as usize] = ANIMATES;
    facts[PropKey::ColorAnimation as usize] = ANIMATES;
    facts[PropKey::Keyframes as usize] = ANIMATES;
    facts[PropKey::MatchedGeometry as usize] = ANIMATES | MATCHES_GEOMETRY;
    facts[PropKey::Speed as usize] = TIMED;
    facts[PropKey::TimeOffset as usize] = TIMED;
    facts[PropKey::BeginTime as usize] = TIMED;
    facts[PropKey::Cube as usize] = CUBE;
    facts[PropKey::PointerTransform as usize] = TILTS;
    facts[PropKey::Font as usize] = FONT;
    facts[PropKey::FontWeight as usize] = FONT;
    facts[PropKey::Node3d as usize] = NODE3D;
    facts[PropKey::Secure as usize] = PRIVATE;
    facts[PropKey::SecretField as usize] = PRIVATE;
    facts
};

fn properties<'a>(document: &'a Document<'_>, node: &Node) -> &'a [Property] {
    node.properties
        .slice(&document.tree.properties)
        .unwrap_or_default()
}

fn children<'a>(document: &'a Document<'_>, node: usize) -> impl Iterator<Item = usize> + 'a {
    let edges = document.tree.nodes[node]
        .children
        .slice(&document.tree.children)
        .unwrap_or_default();
    edges.iter().map(|child| child.0 as usize)
}

/// What the list or scroll area of a node needs from the host.
pub(crate) fn rows_and_scrolling(document: &Document<'_>, node: &Node) -> u32 {
    let property = |key: PropKey| {
        properties(document, node).iter().find(|p| p.key == key as u16).map(|p| p.value)
    };
    let live = |key| matches!(property(key), Some(PropertyValue::Expression(_)));
    match Kind::from_code(node.kind) {
        Some(Kind::ForEach) => {
            let sized = if property(PropKey::RowHeight).is_some() { ROWS_SIZED } else { 0 };
            let local = match property(PropKey::Key) {
                None | Some(PropertyValue::Constant(_)) => true,
                Some(PropertyValue::Expression(expr)) => document
                    .program
                    .expressions
                    .get(expr.0 as usize)
                    .and_then(|range| range.slice(&document.program.instructions))
                    .is_some_and(|code| {
                        code.iter().all(|instruction| match instruction {
                            Instruction::Local(slot) => *slot == node.locals,
                            Instruction::Slot(_)
                            | Instruction::Call(..)
                            | Instruction::Host(..)
                            | Instruction::Apply(..)
                            | Instruction::Each(..) => false,
                            _ => true,
                        })
                    }),
                _ => false,
            };
            sized | if local { ROW_KEY_IS_LOCAL } else { 0 }
        }
        Some(Kind::Scroll) => SCROLLS | if SCROLL_STYLE.into_iter().any(live) { LIVE_SCROLL_STYLE } else { 0 },
        Some(Kind::HScroll | Kind::TokenField) => SCROLLS,
        _ => 0,
    }
}

/// Whether a `node3d` of a node names a model file: a constant record of kind "model", or a record with an
/// "asset" that an expression builds.
fn holds_model(document: &Document<'_>, node: &Node) -> bool {
    let is = |id: StringId, text: &str| {
        document.constants.string(id).is_some_and(|found| loom_strings::equal(found, text))
    };
    let model = |id| {
        document.constants.record(id).is_some_and(|(keys, values)| {
            keys.iter()
                .zip(values)
                .find(|&(&key, _)| is(key, "kind"))
                .is_some_and(|(_, &value)| matches!(value, Value::String(text) if is(text, "model")))
        })
    };
    let builds_asset = |expr: u32| {
        let code = document
            .program
            .expressions
            .get(expr as usize)
            .and_then(|range| range.slice(&document.program.instructions));
        let Some(Instruction::Record(keys)) = code.and_then(<[_]>::last) else {
            return false;
        };
        keys.slice(&document.program.literal_keys)
            .is_some_and(|keys| keys.iter().any(|&key| is(key, "asset")))
    };
    properties(document, node)
        .iter()
        .filter(|property| property.key == PropKey::Node3d as u16)
        .any(|property| match property.value {
            PropertyValue::Constant(Value::Record(id)) => model(id),
            PropertyValue::Expression(expr) => builds_asset(expr.0),
            _ => false,
        })
}

/// One word of bits for each node. `HOLDS_TOOLTIP` marks a node and every node above it, `HOLDS_SCROLLS`
/// only the nodes above.
pub(crate) fn nodes(document: &Document<'_>) -> Vec<u32> {
    let mut marked = 0;
    let mut facts: Vec<u32> = document
        .tree
        .nodes
        .iter()
        .map(|node| {
            let found = properties(document, node)
                .iter()
                .fold(0, |found, property| {
                    found | BY_KEY.get(usize::from(property.key)).copied().unwrap_or(0)
                });
            let mut shape = rows_and_scrolling(document, node);
            if Kind::from_code(node.kind).is_some_and(Kind::is_input) {
                shape |= HOLDS_FIELDS;
            }
            marked |= found | shape;
            let mut facts = shape
                | found & (ANIMATES | MATCHES_GEOMETRY | TIMED | CUBE | TILTS | TIP);
            if found & FONT != 0 && Kind::from_code(node.kind) == Some(Kind::Text) {
                facts |= STYLED_TEXT;
            }
            if found & NODE3D != 0 && holds_model(document, node) {
                facts |= HOLDS_MODEL;
            }
            if found & PRIVATE != 0 {
                let (is_masked, is_named) = (is_masked(document, node), is_named(document, node));
                if is_masked || is_named { facts |= HIDES_TEXT }
                if is_masked && !is_named && bound_slot(document, node).is_none() { facts |= HIDES_LOOSE_TEXT }
            }
            if found & (CONTENT | CHANGING) != 0 {
                facts |= match Kind::from_code(node.kind) {
                    Some(Kind::Text | Kind::Image) if found & CHANGING != 0 => CHANGES_CONTENT,
                    Some(
                        Kind::Text
                        | Kind::Image
                        | Kind::Scroll
                        | Kind::HScroll
                        | Kind::List
                        | Kind::HList,
                    )
                    | None => 0,
                    Some(kind) if !kind.transparent() && found & CONTENT != 0 => SWAPS_CONTENT,
                    Some(_) => 0,
                };
            }
            facts
        })
        .collect();
    if marked & (TIP | SCROLLS | HOLDS_FIELDS) != 0 {
        mark_above(document, &mut facts);
    }
    for fact in &mut facts {
        *fact &= !(TIP | SCROLLS);
    }
    facts
}

/// The decoder takes only trees, so each node that the page reaches has one node above it.
fn mark_above(document: &Document<'_>, facts: &mut [u32]) {
    const NONE: u32 = u32::MAX;
    let (root, nodes) = (document.root.0 as usize, &document.tree.nodes);
    let mut parents = vec![NONE; facts.len()];
    let mut pending = vec![root];
    while let Some(at) = pending.pop() {
        for child in children(document, at) {
            parents[child] = at as u32;
            if nodes[child].children.count > 0 {
                pending.push(child);
            }
        }
    }
    let above = |at: usize| Some(parents[at]).filter(|&parent| parent != NONE).map(|parent| parent as usize);
    for i in 0..facts.len() {
        if facts[i] & (TIP | SCROLLS | HOLDS_FIELDS) == 0 {
            continue;
        }
        // A tooltip counts only on a node that the page shows: one below the root.
        if facts[i] & TIP != 0 && (i == root || above(i).is_some()) {
            facts[i] |= HOLDS_TOOLTIP;
        }
        for (mark, holds) in [(SCROLLS, HOLDS_SCROLLS), (HOLDS_FIELDS, HOLDS_FIELDS), (HOLDS_TOOLTIP, HOLDS_TOOLTIP)] {
            let mut at = i;
            while facts[i] & mark != 0
                && let Some(parent) = above(at).filter(|&parent| facts[parent] & holds == 0)
            {
                facts[parent] |= holds;
                at = parent;
            }
        }
    }
}

fn is_masked(document: &Document<'_>, node: &Node) -> bool {
    properties(document, node).iter().any(|property| {
        property.key == PropKey::Secure as u16 && !matches!(property.value, PropertyValue::Constant(value) if !document.truth(value))
    })
}

fn bound_slot(document: &Document<'_>, node: &Node) -> Option<usize> {
    properties(document, node).iter().rev().find_map(|property| match property.value {
        PropertyValue::Binding(id) if [PropKey::Binding as u16, PropKey::Text as u16].contains(&property.key) => Some(id.0 as usize),
        _ => None,
    })
}

fn is_named(document: &Document<'_>, node: &Node) -> bool {
    properties(document, node).iter().any(|property| {
        property.key == PropKey::SecretField as u16
            && !matches!(property.value, PropertyValue::Constant(Value::String(id)) if document.constants.string(id) == Some(""))
    })
}

/// Which state slots a secure field writes: their values are not shown to tools.
pub(crate) fn secrets(document: &Document<'_>) -> Vec<bool> {
    let mut secret = vec![false; document.slots.len()];
    for node in document.tree.nodes.iter().filter(|node| is_masked(document, node)) {
        if let Some(flag) = bound_slot(document, node).and_then(|slot| secret.get_mut(slot)) {
            *flag = true;
        }
    }
    secret
}
