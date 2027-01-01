use super::is_library;
use loom_compiler::{Builtin, DebugSymbols, Document, Expr, Instr, NodeKind, Prop, PropKey, PropValue, SourceSite, Value};
use std::collections::HashSet;

pub(crate) const NAME: &str = "fixed-text";
pub(crate) const MESSAGE: &str = "Translated text in a fixed width and height: a longer language wraps to more lines than the frame holds, and they are cut. Drop the fixed height so the text can grow, or end it with .lineLimit(n) where an ellipsis is meant (loom docs text)";

pub(crate) fn sites(document: &Document, symbols: Option<&DebugSymbols>) -> Vec<SourceSite> {
    let Some(sites) = symbols.map(|s| &s.node_sites) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for (index, node) in document.nodes.iter().enumerate() {
        if node.kind != NodeKind::Text || !is_boxed(&node.props, &document.exprs) {
            continue;
        }
        let Some(site) = sites.get(&(index as i32)) else {
            continue;
        };
        if site.line == 0 || is_library(site.file.as_deref()) || !seen.insert(site.clone()) {
            continue;
        }
        found.push(site.clone());
    }
    found
}

fn is_boxed(props: &[Prop], exprs: &[Expr]) -> bool {
    let mut translated = false;
    let mut width = false;
    let mut height = false;
    for prop in props {
        match prop.key {
            PropKey::Text => translated = is_translation(&prop.value, exprs),
            PropKey::Width => width = is_fixed(&prop.value),
            PropKey::Height => height = is_fixed(&prop.value),
            PropKey::LineLimit
            | PropKey::Truncation
            | PropKey::Spans
            | PropKey::Grow
            | PropKey::MinWidth
            | PropKey::MaxWidth
            | PropKey::MinHeight
            | PropKey::MaxHeight => return false,
            _ => {}
        }
    }
    translated && width && height
}

fn is_translation(value: &PropValue, exprs: &[Expr]) -> bool {
    let PropValue::Expr(index) = *value else {
        return false;
    };
    let Some(expr) = usize::try_from(index).ok().and_then(|i| exprs.get(i)) else {
        return false;
    };
    matches!(expr.code.last(), Some(Instr::Call(Builtin::L10n | Builtin::L10nPlural, _)))
}

fn is_fixed(value: &PropValue) -> bool {
    let PropValue::Constant(constant) = value else {
        return false;
    };
    match constant {
        Value::Int(_) | Value::Double(_) => constant.as_finite_double().unwrap_or(0.0) > 0.0,
        _ => false,
    }
}
