use super::is_library;
use loom_compiler::{
    Action, ActionOp, DebugSymbols, Document, Expr, Node, NodeKind, PropKey, PropValue, SourceSite,
};
use std::collections::{HashMap, HashSet};

pub(crate) const LARGE_SUBTREE: usize = 12;
pub(crate) const NAME: &str = "animated-layout";
pub(crate) const MESSAGE: &str = "An animated size, padding or spacing on a view with a large subtree: every frame lays out all of its views again and can drop frames. Animate .offset(x:y:), .scale(…) or .opacity(…) instead, they move the view without layout, or give the animated number to a small view (loom docs animation)";

pub(crate) fn sites(document: &Document, symbols: Option<&DebugSymbols>) -> Vec<SourceSite> {
    let Some(sites) = symbols.map(|s| &s.node_sites) else {
        return Vec::new();
    };
    if document.nodes.is_empty() {
        return Vec::new();
    }
    let animated = animated_slots(&document.actions);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut sizes = HashMap::new();
    for (index, node) in document.nodes.iter().enumerate() {
        let id = index as i32;
        let Some(site) = sites.get(&id) else {
            continue;
        };
        if site.line == 0 || is_library(site.file.as_deref()) || !animates(node, &animated, &document.exprs) {
            continue;
        }
        if node.kind.is_transparent() || subtree_size(id, &document.nodes, &mut sizes, 0) < LARGE_SUBTREE {
            continue;
        }
        if node.prop(PropKey::Clip).is_some() || changes_content(id, &animated, document, 0) {
            continue;
        }
        if seen.insert(site.clone()) {
            found.push(site.clone());
        }
    }
    found
}

fn written_slot(op: &ActionOp) -> Option<i32> {
    match *op {
        ActionOp::Set { slot, .. }
        | ActionOp::Append { slot, .. }
        | ActionOp::Remove { slot, .. }
        | ActionOp::Toggle { slot }
        | ActionOp::SetField { slot, .. }
        | ActionOp::SetIndex { slot, .. } => Some(slot),
        _ => None,
    }
}

fn animated_slots(actions: &[Action]) -> HashSet<usize> {
    fn walk(ops: &[ActionOp], inside: bool, slots: &mut HashSet<usize>) {
        for op in ops {
            if inside
                && let Some(slot) = written_slot(op)
                && let Ok(slot) = usize::try_from(slot)
            {
                slots.insert(slot);
            }
            let nested = inside || matches!(op, ActionOp::Animate { .. });
            match op {
                ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => walk(ops, nested, slots),
                ActionOp::IfElse { then, otherwise, .. } => {
                    walk(then, nested, slots);
                    walk(otherwise, nested, slots);
                }
                _ => {}
            }
        }
    }
    let mut slots = HashSet::new();
    for action in actions {
        walk(&action.ops, false, &mut slots);
    }
    slots
}

fn is_layout(key: PropKey) -> bool {
    matches!(
        key,
        PropKey::Spacing
            | PropKey::Padding
            | PropKey::PaddingH
            | PropKey::PaddingV
            | PropKey::PaddingTop
            | PropKey::PaddingBottom
            | PropKey::PaddingLeading
            | PropKey::PaddingTrailing
            | PropKey::Width
            | PropKey::Height
            | PropKey::MinWidth
            | PropKey::MaxWidth
            | PropKey::MinHeight
            | PropKey::MaxHeight
            | PropKey::Margin
            | PropKey::MarginH
            | PropKey::MarginV
            | PropKey::MarginTop
            | PropKey::MarginBottom
            | PropKey::MarginLeading
            | PropKey::MarginTrailing
    )
}

fn animates(node: &Node, animated: &HashSet<usize>, exprs: &[Expr]) -> bool {
    if animated.is_empty() {
        return false;
    }
    for prop in &node.props {
        if !is_layout(prop.key) {
            continue;
        }
        if let PropValue::Expr(index) = prop.value
            && let Some(expr) = usize::try_from(index).ok().and_then(|i| exprs.get(i))
            && expr.deps().iter().any(|slot| animated.contains(slot))
        {
            return true;
        }
    }
    false
}

fn subtree_size(id: i32, nodes: &[Node], memo: &mut HashMap<i32, usize>, depth: usize) -> usize {
    if depth >= 128 {
        return 0;
    }
    let Some(node) = usize::try_from(id).ok().and_then(|i| nodes.get(i)) else {
        return 0;
    };
    if let Some(&known) = memo.get(&id) {
        return known;
    }
    let mut total = usize::from(!node.kind.is_transparent());
    for &child in &node.children {
        total += subtree_size(child, nodes, memo, depth + 1);
    }
    memo.insert(id, total);
    total
}

fn changes_content(id: i32, animated: &HashSet<usize>, document: &Document, depth: usize) -> bool {
    if depth >= 128 {
        return false;
    }
    let Some(node) = usize::try_from(id).ok().and_then(|i| document.nodes.get(i)) else {
        return false;
    };
    if matches!(node.kind, NodeKind::Conditional | NodeKind::ForEach) {
        for prop in &node.props {
            if let PropValue::Expr(index) = prop.value
                && let Some(expr) = usize::try_from(index).ok().and_then(|i| document.exprs.get(i))
                && expr.deps().iter().any(|slot| animated.contains(slot))
            {
                return true;
            }
        }
    }
    for &child in &node.children {
        if changes_content(child, animated, document, depth + 1) {
            return true;
        }
    }
    false
}
