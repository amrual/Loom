use loom_compiler::{Record, Value};
use loom_runtime::{
    document::{ActionOp, Document},
    letters::letter_has_one_spelling,
    model::TableRange,
};
use loom_strings::equal;
use std::collections::{BTreeMap, BTreeSet};

pub type Names = BTreeSet<String>;
pub type Edges = BTreeMap<&'static str, Names>;

pub const REVERSE_FIELDS: [&str; 6] = [
    "components",
    "contracts",
    "sources",
    "actions",
    "functions",
    "libraries",
];

pub fn validate_window(query: &str, offset: i64, limit: i64) -> Result<(usize, usize), String> {
    if query.is_empty() || !(0..=1_000_000).contains(&offset) || !(1..=1_000_000).contains(&limit) {
        return Err("Expected a graph query, a positive limit and a nonnegative offset".into());
    }
    Ok((offset as usize, limit as usize))
}

pub fn match_screen<'a>(screens: &'a [String], query: &str) -> Option<&'a str> {
    if let Some(found) = screens.iter().find(|name| name.as_str() == query) {
        return Some(found.as_str());
    }
    if query.chars().all(letter_has_one_spelling) {
        return None;
    }
    screens
        .iter()
        .find(|name| equal(name, query))
        .map(String::as_str)
}

pub fn matching_fields(edges: &Edges, query: &str) -> Vec<&'static str> {
    let variants = !query.chars().all(letter_has_one_spelling);
    REVERSE_FIELDS
        .into_iter()
        .filter(|&key| {
            edges.get(key).is_some_and(|names| {
                names.contains(query) || (variants && names.iter().any(|name| equal(name, query)))
            })
        })
        .collect()
}

fn runtime_effects(
    range: TableRange,
    doc: &Document<'_>,
    writes: &mut Names,
    actions: &mut Names,
) {
    let Some(ops) = range.slice(&doc.program.operations) else {
        return;
    };
    let function_name = |index: u32| {
        doc.functions
            .get(index as usize)
            .and_then(|&id| doc.constants.string(id))
            .map(str::to_owned)
    };
    for op in ops {
        match *op {
            ActionOp::Set(slot, _)
            | ActionOp::Append(slot, _)
            | ActionOp::Remove(slot, _)
            | ActionOp::Toggle(slot)
            | ActionOp::SetField(slot, _, _, _)
            | ActionOp::SetIndex(slot, _, _) => {
                if let Some(name) = doc
                    .slots
                    .get(slot.0 as usize)
                    .and_then(|state| doc.constants.string(state.name))
                {
                    writes.insert(name.to_owned());
                }
            }
            ActionOp::Host(ref call) | ActionOp::AwaitHost(ref call, _) => {
                if let Some(name) = function_name(call.function) {
                    actions.insert(name);
                }
            }
            ActionOp::AwaitGroup(_, branches, _) => {
                if let Some(calls) = branches.slice(&doc.program.branches) {
                    for call in calls {
                        if let Some(name) = function_name(call.function) {
                            actions.insert(name);
                        }
                    }
                }
            }
            ActionOp::Animate(_, nested) | ActionOp::Timer(_, _, _, _, nested) => {
                runtime_effects(nested, doc, writes, actions);
            }
            ActionOp::If(_, yes, no) => {
                runtime_effects(yes, doc, writes, actions);
                runtime_effects(no, doc, writes, actions);
            }
            _ => {}
        }
    }
}

pub fn from_runtime_document(
    doc: &Document<'_>,
    components: Names,
    contracts: &BTreeSet<String>,
) -> Edges {
    let mut writes = Names::new();
    let mut actions = Names::new();
    for action in &doc.program.actions {
        runtime_effects(action.ops, doc, &mut writes, &mut actions);
    }
    let functions: Names = doc
        .functions
        .iter()
        .filter_map(|&id| doc.constants.string(id).map(str::to_owned))
        .collect();
    let libraries: Names = functions
        .iter()
        .filter_map(|name| name.split('.').next().map(str::to_owned))
        .collect();
    let sources: Names = doc
        .sources
        .iter()
        .filter_map(|source| {
            doc.functions
                .get(source.call.function as usize)
                .and_then(|&id| doc.constants.string(id))
                .map(str::to_owned)
        })
        .collect();
    let state: Names = doc
        .slots
        .iter()
        .filter_map(|slot| doc.constants.string(slot.name).map(str::to_owned))
        .collect();
    let handlers: Names = doc
        .handlers
        .iter()
        .filter_map(|handler| doc.constants.string(handler.name).map(str::to_owned))
        .collect();
    let matched_contracts: Names = components
        .iter()
        .filter(|name| contracts.contains(*name))
        .cloned()
        .collect();
    Edges::from([
        ("contracts", matched_contracts),
        ("components", components),
        ("sources", sources),
        ("actions", actions),
        ("writes", writes),
        ("state", state),
        ("functions", functions),
        ("libraries", libraries),
        ("handlers", handlers),
    ])
}

pub fn forward_value(
    query: &str,
    has_symbols: bool,
    edges: Edges,
    offset: usize,
    limit: usize,
) -> Value {
    let mut output = Record::empty();
    output.set("screen", Value::string(query));
    output.set("symbols", Value::Bool(has_symbols));
    for (key, values) in edges {
        if values.len() > offset + limit {
            output.set("next", Value::Int((offset + limit) as i64));
        }
        output.set(
            key,
            Value::list(
                values
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|name| Value::string(name))
                    .collect(),
            ),
        );
    }
    Value::Record(output)
}

pub fn reverse_value(
    query: &str,
    total: usize,
    offset: usize,
    limit: usize,
    entries: &[(&str, Option<Edges>)],
) -> Value {
    let mut users = Vec::new();
    let mut failed = Vec::new();
    let mut errors = 0i64;
    let mut scanned = 0usize;
    for (name, graph) in entries {
        scanned += 1;
        let Some(edges) = graph else {
            errors += 1;
            if failed.len() < 10 {
                failed.push(Value::string(name));
            }
            continue;
        };
        let used = matching_fields(edges, query);
        if !used.is_empty() {
            let mut item = Record::empty();
            item.set("screen", Value::string(name));
            item.set(
                "edges",
                Value::list(used.into_iter().map(Value::string).collect()),
            );
            users.push(Value::Record(item));
            if users.len() == limit {
                break;
            }
        }
    }
    let mut output = Record::empty();
    output.set("query", Value::string(query));
    output.set("users", Value::list(users));
    output.set("scanned", Value::Int(scanned as i64));
    if errors > 0 {
        output.set("errors", Value::Int(errors));
        output.set("unavailable", Value::list(failed));
    }
    if offset + scanned < total {
        output.set("next", Value::Int((offset + scanned) as i64));
    }
    Value::Record(output)
}
