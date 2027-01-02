use crate::{DONE, LoomBridgeAnswer, REFUSED_ANSWER, bytes, find, keep, with};
use loom_compiler::changes::prelude_cache::plan::Plan;
use loom_compiler::{
    Record, Value,
    changes::{
        prelude_cache::{
            Build, Changes, Entry, Folder, Found, PreludeCache, Screen, StoredCopy, Table, texts,
        },
        record::object,
    },
    json,
};
use loom_runtime::binary::{DecodeProfile, read_state_table};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

mod worker;

const NODE_LIMIT: usize = 1 << 20;
const DEPTH_LIMIT: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LoomPreludeCacheOpening {
    pub cache: LoomBridgeAnswer,
    pub table: LoomBridgeAnswer,
}

impl LoomPreludeCacheOpening {
    pub const fn without_cache(answer: LoomBridgeAnswer) -> Self {
        Self {
            cache: answer,
            table: answer,
        }
    }
}

pub fn open(
    previous: u64,
    request: &[u8],
    own_key: &[u8],
    bundled_key: &[u8],
) -> LoomPreludeCacheOpening {
    if request == br#"{"worker":true}"# && own_key.is_empty() && bundled_key.is_empty() {
        return LoomPreludeCacheOpening {
            cache: keep(|_| 0, || Some(Mutex::new(Plan::default()))),
            table: REFUSED_ANSWER,
        };
    }
    let worker = find::<Mutex<Plan>>(previous);
    let previous = match &worker {
        Some(worker) => worker::locked(worker).disk.clone(),
        None => find::<PreludeCache>(previous),
    };
    let Some((cache, table)) = opened(previous, request, own_key, bundled_key) else {
        return LoomPreludeCacheOpening::without_cache(REFUSED_ANSWER);
    };
    if let Some(worker) = worker {
        let mut plan = worker::locked(&worker);
        plan.disk = Some(Arc::new(cache));
        let restored = plan.current.is_none() && table.is_some();
        if restored {
            plan.current = table.map(Arc::new);
        }
        return LoomPreludeCacheOpening {
            cache: status(true),
            table: status(restored),
        };
    }
    LoomPreludeCacheOpening {
        cache: keep(|_| 0, || Some(cache)),
        table: table.map_or(REFUSED_ANSWER, |table| {
            let entries = table.entries.iter();
            let entries = entries.map(|(id, entry)| (id.as_str(), entry.value()));
            let ineligible = table.ineligible.iter().map(|id| Value::string(id));
            answer(object(vec![
                ("entries", Value::Record(object(entries.collect()))),
                ("ineligible", Value::list(ineligible.collect())),
            ]))
        }),
    }
}

fn opened(
    previous: Option<Arc<PreludeCache>>,
    request: &[u8],
    own_key: &[u8],
    bundled_key: &[u8],
) -> Option<(PreludeCache, Option<Table>)> {
    let request = record(request)?;
    let build = Build {
        abi: text(&request, "abi")?.into(),
        version: whole(&request, "v")?,
        trust: whole(&request, "trust")?,
        refuses_sensitive: flag(&request, "sensitive")?,
    };
    let own = folder(&request, "own", own_key)?;
    let bundled = folder(&request, "bundled", bundled_key)?;
    let cache = PreludeCache::new(build, own, bundled, previous.as_deref());
    let table = match request.get("index") {
        Some(index) => {
            let index = index.as_record()?;
            let (prelude, components) = (text(index, "prelude")?, text(index, "components")?);
            cache.restore(prelude, components, flag(index, "stale")?)
        }
        None => None,
    };
    Some((cache, table))
}

pub fn store(cache: u64, request: &[u8], document: &[u8]) -> LoomBridgeAnswer {
    if let Some(plan) = find::<Mutex<Plan>>(cache) {
        return worker::handle(&plan, request, document).unwrap_or(REFUSED_ANSWER);
    }
    let Some(request) = record(request) else {
        return REFUSED_ANSWER;
    };
    if flag(&request, "prefix") == Some(true) {
        return prefix(document);
    }
    with(cache, |cache: &PreludeCache| {
        if let Some(id) = text(&request, "read") {
            return bytes(|| cache.document(id, text(&request, "key")?));
        }
        if request.get("find").is_some() {
            return bytes(|| {
                let fields = match found(cache, &request, document)? {
                    Found::Copy(entry) => entry.value(),
                    Found::Unaffected => strings(["served", "", ""]),
                    Found::NeedsChanges => strings(["changes", "", ""]),
                    Found::Nothing { key } => strings(["", "", &key]),
                };
                Some(json::printed(&fields).into_bytes())
            });
        }
        if let Some(entry) = request.get("entry") {
            let (Some(entry), Some(modules), Some(id)) = (
                Entry::from_value(entry),
                request.get("modules").and_then(texts),
                text(&request, "id"),
            ) else {
                return REFUSED_ANSWER;
            };
            return status(cache.store(id, &StoredCopy { entry, modules }, document));
        }
        if request.get("entries").is_some() {
            let Some((table, older, is_skin)) = settled(&request) else {
                return REFUSED_ANSWER;
            };
            if let Some(older) = older {
                cache.clean(&table, older, is_skin);
            }
            return status(cache.store_index(&table));
        }
        text(&request, "broken").inspect(|key| cache.discard(key));
        REFUSED_ANSWER
    })
    .unwrap_or(REFUSED_ANSWER)
}

fn found(cache: &PreludeCache, request: &Record, document: &[u8]) -> Option<Found> {
    let size = |name| usize::try_from(whole(request, name)?).ok();
    let (source, rest) = str::from_utf8(document)
        .ok()?
        .split_at_checked(size("source")?)?;
    let changes = if !flag(request, "compares")? {
        Changes::Unknown
    } else if request.get("base").is_none() {
        Changes::Kept
    } else {
        let (base, prelude) = rest.split_at_checked(size("base")?)?;
        Changes::Between { base, prelude }
    };
    let screen = Screen {
        id: text(request, "find").or_else(|| text(request, "id"))?,
        source,
        folder: text(request, "folder")?,
        prelude: text(request, "prelude")?,
        keeps_sensitive: flag(request, "keepsSensitive")?,
    };
    Some(cache.find(&screen, changes))
}

fn strings(fields: [&str; 3]) -> Value {
    Value::list(fields.map(Value::string).into())
}

fn status(ok: bool) -> LoomBridgeAnswer {
    if ok {
        LoomBridgeAnswer::empty(DONE)
    } else {
        REFUSED_ANSWER
    }
}

fn prefix(document: &[u8]) -> LoomBridgeAnswer {
    match read_state_table(document, DecodeProfile::Bundled) {
        Ok(state) => {
            let functions = state
                .functions
                .into_iter()
                .map(|id| Value::string(state.constants.string(id).unwrap_or_default()))
                .collect();
            answer(object(vec![("functions", Value::list(functions))]))
        }
        Err(error) => answer(object(vec![
            ("error", Value::string(&error.message)),
            ("offset", Value::Int(error.offset as i64)),
        ])),
    }
}

fn settled(request: &Record) -> Option<(Table, Option<Vec<BTreeSet<String>>>, bool)> {
    let entries = request.get("entries")?.as_record()?.iter();
    let table = Table {
        prelude: text(request, "prelude")?.into(),
        components: text(request, "components")?.into(),
        entries: entries
            .map(|(id, entry)| Some((id.to_string(), Entry::from_value(entry)?)))
            .collect::<Option<_>>()?,
        ineligible: keys(request.get("ineligible")?)?,
    };
    let older = match request.get("older") {
        Some(older) => Some(older.as_list()?.iter().map(keys).collect::<Option<_>>()?),
        None => None,
    };
    Some((table, older, flag(request, "skin")?))
}

fn answer(record: Record) -> LoomBridgeAnswer {
    bytes(|| Some(json::printed(&Value::Record(record)).into_bytes()))
}

fn record(input: &[u8]) -> Option<Record> {
    json::read(input, NODE_LIMIT, DEPTH_LIMIT, true)?
        .as_record()
        .cloned()
}

fn folder(request: &Record, name: &str, key: &[u8]) -> Option<Option<Folder>> {
    let Some(folder) = request.get(name) else {
        return key.is_empty().then_some(None);
    };
    let folder = folder.as_record()?;
    Some(Some(Folder {
        path: text(folder, "path")?.into(),
        abi: text(folder, "abi")?.into(),
        key: key.try_into().ok()?,
    }))
}

fn text<'a>(request: &'a Record, name: &str) -> Option<&'a str> {
    request.get(name)?.as_str()
}

fn whole(request: &Record, name: &str) -> Option<i64> {
    match request.get(name)? {
        Value::Int(number) => Some(*number),
        _ => None,
    }
}

fn flag(request: &Record, name: &str) -> Option<bool> {
    match request.get(name)? {
        Value::Bool(flag) => Some(*flag),
        _ => None,
    }
}

fn keys(value: &Value) -> Option<BTreeSet<String>> {
    let keys = value.as_list()?.iter();
    keys.map(|key| key.as_str().map(str::to_owned)).collect()
}

#[cfg(test)]
mod tests;
