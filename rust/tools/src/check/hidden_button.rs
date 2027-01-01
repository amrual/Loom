use super::is_library;
use loom_compiler::{ActionOp, DebugSymbols, Document, Node, PropKey, PropValue, SourceSite, Value};
use loom_runtime::access::Role;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

pub(crate) const NAME: &str = "hidden-button";

struct Element<'a> {
    index: i32,
    offers: BTreeSet<&'a str>,
}

pub(crate) fn sites(document: &Document, symbols: Option<&DebugSymbols>) -> Vec<(SourceSite, String)> {
    let Some(symbols) = symbols else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut pending: Vec<(i32, Option<Rc<Element>>)> = vec![(document.root, None)];
    while let Some((index, mut element)) = pending.pop() {
        let Some(node) = usize::try_from(index).ok().and_then(|i| document.nodes.get(i)) else {
            continue;
        };
        let role = constant(node, PropKey::AccessibilityRole).and_then(Value::as_str).unwrap_or("");
        if role == "none" || constant(node, PropKey::Hidden).is_some_and(Value::is_truthy) {
            continue;
        }
        let taps = effects(document, node, &[PropKey::OnTap, PropKey::OnAccessibilityPress]);
        if let Some(element) = &element {
            let does = &taps | &effects(document, node, &[PropKey::OnChange]);
            let hidden: Vec<_> = does.difference(&element.offers).copied().collect();
            if !hidden.is_empty()
                && let Some(site) = page_site(index, symbols)
            {
                found.push((site.clone(), message(&hidden, site, page_site(element.index, symbols))));
            }
        } else if !Role::exposes_children(role) {
            if role == "image" || !taps.iter().all(|name| closes(name)) {
                continue;
            }
            if node.prop(PropKey::OnTap).is_some() || !taps.is_empty() || Role::named(role).is_some() {
                let others = [
                    PropKey::OnAccessibilityAction,
                    PropKey::OnAccessibilityAdjust,
                    PropKey::OnChange,
                    PropKey::OnMenu,
                ];
                let offers = &taps | &effects(document, node, &others);
                element = Some(Rc::new(Element { index, offers }));
            }
        }
        pending.extend(node.children.iter().rev().map(|&child| (child, element.clone())));
    }
    found
}

fn message(hidden: &[&str], site: &SourceSite, element: Option<&SourceSite>) -> String {
    let around = match element {
        Some(element) if element.file == site.file => format!("the view on line {}", element.line),
        _ => "a view around it".to_owned(),
    };
    format!(
        "Screen readers can't reach {} here: {around} is read as one element, without the views inside it. Give that view role: \"groupWithChildren\", or offer the same action on it with .accessibilityAction (loom docs accessibility)",
        hidden.join(", ")
    )
}

fn page_site(index: i32, symbols: &DebugSymbols) -> Option<&SourceSite> {
    let mut site = symbols.node_sites.get(&index);
    let mut call = symbols.node_calls.get(&index).copied();
    while site.is_none_or(|site| site.line == 0 || is_library(site.file.as_deref())) {
        let caller = symbols.calls.get(usize::try_from(call?).ok()?)?;
        site = Some(&caller.site);
        call = caller.parent;
    }
    site
}

fn constant(node: &Node, key: PropKey) -> Option<&Value> {
    match node.prop(key) {
        Some(PropValue::Constant(value)) => Some(value),
        _ => None,
    }
}

fn closes(effect: &str) -> bool {
    let effect = effect.to_lowercase();
    ["close", "cancel", "hide", "dismiss"].iter().any(|word| effect.contains(word))
}

fn effects<'a>(document: &'a Document, node: &Node, keys: &[PropKey]) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut visited = HashSet::new();
    let mut actions: Vec<i32> = keys
        .iter()
        .filter_map(|&key| match node.prop(key) {
            Some(PropValue::Action(action)) => Some(*action),
            _ => None,
        })
        .collect();
    while let Some(index) = actions.pop() {
        if visited.insert(index)
            && let Some(action) = usize::try_from(index).ok().and_then(|i| document.actions.get(i))
        {
            collect(document, &action.ops, &mut found, &mut actions);
        }
    }
    found
}

fn collect<'a>(document: &'a Document, ops: &'a [ActionOp], found: &mut BTreeSet<&'a str>, next: &mut Vec<i32>) {
    let function = |index: i32| usize::try_from(index).ok().and_then(|i| document.functions.get(i)).map(|name| &**name);
    for op in ops {
        match op {
            ActionOp::Emit { name, .. } => {
                found.insert(name);
            }
            ActionOp::Set { slot, .. }
            | ActionOp::Append { slot, .. }
            | ActionOp::Remove { slot, .. }
            | ActionOp::Toggle { slot }
            | ActionOp::SetField { slot, .. }
            | ActionOp::SetIndex { slot, .. } => {
                found.extend(usize::try_from(*slot).ok().and_then(|i| document.state.get(i)).map(|slot| &*slot.name));
            }
            ActionOp::Host { function: index, .. } => found.extend(function(*index)),
            ActionOp::AwaitHost { function: index, site, .. } => {
                found.extend(function(*index));
                next.push(site.resume);
            }
            ActionOp::AwaitGroup { branches, site, .. } => {
                found.extend(branches.iter().filter_map(|branch| function(branch.function)));
                next.push(site.resume);
            }
            ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => collect(document, ops, found, next),
            ActionOp::IfElse { then, otherwise, .. } => {
                collect(document, then, found, next);
                collect(document, otherwise, found, next);
            }
            ActionOp::Jump { action } => next.push(*action),
            ActionOp::CancelTimer { .. } | ActionOp::Bind { .. } | ActionOp::SetLocal { .. } => {}
        }
    }
}
