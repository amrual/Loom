use super::is_library;
use loom_compiler::{
    ActionOp, Builtin, DebugSymbols, Document, EachOp, Expr, Instr, NodeKind, PropKey, PropValue, SourceSite, Value,
};
use std::collections::{HashMap, HashSet};

pub(crate) const NAME: &str = "frame-work";
pub(crate) const MESSAGE: &str = "This sorts, filters or joins a list on every frame of a scroll, drag or animation, so frames drop once the list is long. Compute it once, in a state slot or a let that depends only on the data and not on the offset, or in a func of the data only, and use the result here (loom docs lists)";

fn is_heavy_builtin(builtin: Builtin) -> bool {
    matches!(builtin, Builtin::Sort | Builtin::FilterEq | Builtin::Unique | Builtin::Join)
}

fn is_heavy_each(op: EachOp) -> bool {
    matches!(op, EachOp::Filter | EachOp::SortBy | EachOp::GroupBy)
}

#[derive(Clone)]
struct Culprit {
    site: Option<SourceSite>,
}

pub(crate) fn sites(document: &Document, symbols: Option<&DebugSymbols>, source: Option<&str>) -> Vec<SourceSite> {
    let exprs = &document.exprs;
    let mut scrolled = HashSet::new();
    mark_scrolled(document, document.root, false, &mut scrolled);

    let mut per_frame = HashSet::new();
    let mut geometry = Vec::new();
    let mut handler_actions: Vec<(i32, Option<i32>)> = Vec::new();
    for (index, node) in document.nodes.iter().enumerate() {
        for prop in &node.props {
            match (prop.key, &prop.value) {
                (PropKey::ScrollBinding, PropValue::Constant(Value::Int(slot))) => {
                    if let Ok(slot) = usize::try_from(*slot) {
                        per_frame.insert(slot);
                    }
                }
                (PropKey::GeometryBinding, PropValue::Constant(Value::Int(slot))) => {
                    if scrolled.contains(&(index as i32))
                        && let Ok(slot) = usize::try_from(*slot)
                    {
                        geometry.push(slot);
                    }
                }
                (PropKey::OnScroll | PropKey::OnDrag, PropValue::Action(action)) => {
                    handler_actions.push((*action, Some(index as i32)));
                }
                _ => {}
            }
        }
    }
    for handler in &document.handlers {
        if handler.name.as_ref() == "tick" {
            handler_actions.push((handler.action, None));
        }
    }
    if handler_actions.is_empty() && per_frame.is_empty() && geometry.is_empty() {
        return Vec::new();
    }
    for &(action, _) in &handler_actions {
        for op in top_level(action, document) {
            if let ActionOp::Set { slot, expr } = *op
                && let Some(e) = usize::try_from(expr).ok().and_then(|i| exprs.get(i))
                && e.code.iter().any(is_local)
                && let Ok(slot) = usize::try_from(slot)
            {
                per_frame.insert(slot);
            }
        }
    }

    let mut frame_written = HashSet::new();
    for &(action, _) in &handler_actions {
        for op in top_level(action, document) {
            visit_op(op, &mut |visited| {
                if let Some(slot) = written_slot(visited) {
                    frame_written.insert(slot);
                }
            });
        }
    }

    let mut memo: HashMap<i32, Option<Culprit>> = HashMap::new();
    let reads = |expr: &Expr| -> bool {
        if expr.deps().iter().any(|slot| per_frame.contains(slot)) {
            return true;
        }
        expr.field_deps()
            .iter()
            .any(|field| geometry.contains(&field.slot) && matches!(field.name.as_ref(), "rootX" | "rootY"))
    };

    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut report = |culprit: Culprit, fallback: Option<SourceSite>| {
        let site = [culprit.site, fallback]
            .into_iter()
            .flatten()
            .find(|site| site.line > 0 && !is_library(site.file.as_deref()));
        if let Some(site) = site
            && seen.insert(site.clone())
        {
            found.push(site);
        }
    };

    let mut owners = HashMap::new();
    for (index, node) in document.nodes.iter().enumerate() {
        for prop in &node.props {
            match prop.value {
                PropValue::Expr(e) | PropValue::Binding(e) => {
                    owners.entry(e).or_insert(index as i32);
                }
                _ => {}
            }
        }
    }

    for (index, expr) in exprs.iter().enumerate() {
        let e = index as i32;
        let Some(&owner) = owners.get(&e) else {
            continue;
        };
        if !reads(expr) {
            continue;
        }
        let mut active = HashSet::new();
        let Some(hit) = culprit(e, exprs, symbols, &mut active, &mut memo) else {
            continue;
        };
        let fallback = symbols.and_then(|s| s.node_sites.get(&owner).cloned());
        report(hit, fallback);
    }

    for &(action, node) in &handler_actions {
        let fallback = node
            .and_then(|n| symbols.and_then(|s| s.node_sites.get(&n).cloned()))
            .or_else(|| tick_site(source));
        for op in top_level(action, document) {
            for e in op_expressions(op) {
                let mut active = HashSet::new();
                if let Some(hit) = data_culprit(e, &[], exprs, symbols, &frame_written, &mut active) {
                    report(hit, fallback.clone());
                }
            }
        }
    }

    found
}

fn mark_scrolled(document: &Document, index: i32, inside: bool, scrolled: &mut HashSet<i32>) {
    let Some(node) = usize::try_from(index).ok().and_then(|i| document.nodes.get(i)) else {
        return;
    };
    if inside && !scrolled.insert(index) {
        return;
    }
    let scrolls = matches!(
        node.kind,
        NodeKind::Scroll | NodeKind::List | NodeKind::Grid | NodeKind::Hscroll | NodeKind::Hlist
    );
    for &child in &node.children {
        mark_scrolled(document, child, inside || scrolls, scrolled);
    }
}

fn expr_site(symbols: Option<&DebugSymbols>, index: i32) -> Option<SourceSite> {
    symbols.and_then(|s| s.expressions.get(&index)).map(|sym| sym.site.clone())
}

fn culprit(
    index: i32,
    exprs: &[Expr],
    symbols: Option<&DebugSymbols>,
    active: &mut HashSet<i32>,
    memo: &mut HashMap<i32, Option<Culprit>>,
) -> Option<Culprit> {
    let expr = usize::try_from(index).ok().and_then(|i| exprs.get(i))?;
    if let Some(known) = memo.get(&index) {
        return known.clone();
    }
    if !active.insert(index) {
        return None;
    }
    let mut found = None;
    for instruction in &expr.code {
        if found.is_some() {
            break;
        }
        match *instruction {
            Instr::Call(builtin, _) if is_heavy_builtin(builtin) => {
                found = Some(Culprit { site: expr_site(symbols, index) });
            }
            Instr::Each(op, function, _) => {
                if is_heavy_each(op) {
                    found = Some(Culprit {
                        site: expr_site(symbols, function).or_else(|| expr_site(symbols, index)),
                    });
                } else {
                    found = culprit(function, exprs, symbols, active, memo);
                }
            }
            Instr::Apply(function, _) => {
                found = culprit(function, exprs, symbols, active, memo);
            }
            _ => {}
        }
    }
    active.remove(&index);
    memo.insert(index, found.clone());
    found
}

fn data_culprit(
    index: i32,
    params: &[bool],
    exprs: &[Expr],
    symbols: Option<&DebugSymbols>,
    frame_written: &HashSet<i32>,
    active: &mut HashSet<i32>,
) -> Option<Culprit> {
    let expr = usize::try_from(index).ok().and_then(|i| exprs.get(i))?;
    if !active.insert(index) {
        return None;
    }
    let code = &expr.code;
    let is_data = |position: usize| -> bool {
        match code.get(position) {
            Some(Instr::Slot(slot)) => !frame_written.contains(slot),
            Some(Instr::Local(local)) => {
                usize::try_from(*local).ok().and_then(|i| params.get(i).copied()).unwrap_or(false)
            }
            _ => false,
        }
    };
    let atomic = |position: usize| -> bool {
        matches!(code.get(position), Some(Instr::Slot(_) | Instr::Local(_) | Instr::Push(_)))
    };
    let mut found = None;
    for (position, instruction) in code.iter().enumerate() {
        match *instruction {
            Instr::Call(builtin, argc) if is_heavy_builtin(builtin) => {
                let argc = argc as usize;
                if let Some(first) = position.checked_sub(argc)
                    && (first..position).all(atomic)
                    && is_data(first)
                {
                    found = Some(Culprit { site: expr_site(symbols, index) });
                    break;
                }
            }
            Instr::Each(op, function, _) => {
                if is_heavy_each(op) {
                    if let Some(prev) = position.checked_sub(1)
                        && is_data(prev)
                    {
                        found = Some(Culprit {
                            site: expr_site(symbols, function).or_else(|| expr_site(symbols, index)),
                        });
                        break;
                    }
                } else if let Some(hit) = data_culprit(function, &[], exprs, symbols, frame_written, active) {
                    found = Some(hit);
                    break;
                }
            }
            Instr::Apply(function, argc) => {
                let argc = argc as usize;
                let flags = if let Some(first) = position.checked_sub(argc)
                    && (first..position).all(atomic)
                {
                    (first..position).map(is_data).collect::<Vec<_>>()
                } else {
                    vec![false; argc]
                };
                if let Some(hit) = data_culprit(function, &flags, exprs, symbols, frame_written, active) {
                    found = Some(hit);
                    break;
                }
            }
            _ => {}
        }
    }
    active.remove(&index);
    found
}

fn top_level<'a>(action: i32, document: &'a Document) -> Vec<&'a ActionOp> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = vec![action];
    while let Some(next) = queue.pop() {
        let Some(action) = usize::try_from(next).ok().and_then(|i| document.actions.get(i)) else {
            continue;
        };
        if !visited.insert(next) {
            continue;
        }
        for op in &action.ops {
            out.push(op);
            if let ActionOp::Jump { action: target } = *op {
                queue.push(target);
            }
        }
    }
    out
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

fn visit_op(op: &ActionOp, body: &mut impl FnMut(&ActionOp)) {
    body(op);
    match op {
        ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => {
            for child in ops {
                visit_op(child, body);
            }
        }
        ActionOp::IfElse { then, otherwise, .. } => {
            for child in then {
                visit_op(child, body);
            }
            for child in otherwise {
                visit_op(child, body);
            }
        }
        _ => {}
    }
}

fn op_expressions(op: &ActionOp) -> Vec<i32> {
    let mut out = Vec::new();
    let mut push = |e: i32| {
        if e >= 0 {
            out.push(e);
        }
    };
    match op {
        ActionOp::Set { expr, .. }
        | ActionOp::Append { expr, .. }
        | ActionOp::Remove { index: expr, .. }
        | ActionOp::CancelTimer { expr }
        | ActionOp::Bind { expr }
        | ActionOp::SetLocal { expr, .. }
        | ActionOp::IfElse { cond: expr, .. } => push(*expr),
        ActionOp::SetField { index, expr, .. } | ActionOp::SetIndex { index, expr, .. } => {
            push(*index);
            push(*expr);
        }
        ActionOp::Emit { args, .. } | ActionOp::Host { args, .. } => {
            out.extend_from_slice(args);
        }
        ActionOp::Timer { key, delay, .. } => {
            push(*delay);
            if let Some(key) = *key {
                push(key);
            }
        }
        ActionOp::AwaitHost { args, site, .. } => {
            for &arg in args {
                push(arg);
            }
            push(site.timeout);
        }
        ActionOp::AwaitGroup { branches, site, .. } => {
            for branch in branches {
                for &arg in &branch.args {
                    push(arg);
                }
            }
            push(site.timeout);
        }
        ActionOp::Toggle { .. } | ActionOp::Animate { .. } | ActionOp::Jump { .. } => {}
    }
    out
}

fn is_local(instruction: &Instr) -> bool {
    matches!(instruction, Instr::Local(_))
}

fn tick_site(source: Option<&str>) -> Option<SourceSite> {
    let source = source?;
    for (offset, line) in source.split('\n').enumerate() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let Some(rest) = trimmed.strip_prefix("on tick") else {
            continue;
        };
        if matches!(rest.chars().next(), None | Some('(' | ' ' | '{')) {
            let indent = line.len() - trimmed.len();
            return Some(SourceSite {
                file: None,
                line: (offset + 1) as u32,
                column: (indent + 1) as u32,
            });
        }
    }
    None
}
