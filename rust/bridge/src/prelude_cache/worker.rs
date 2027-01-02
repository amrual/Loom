use super::*;
use loom_compiler::changes::{
    prelude_cache::{
        Compiled,
        plan::{Delivery, ResultKind, Status},
    },
    record::sha256_hex,
};
use std::sync::{MutexGuard, PoisonError};

pub(super) fn locked(plan: &Mutex<Plan>) -> MutexGuard<'_, Plan> {
    plan.lock().unwrap_or_else(PoisonError::into_inner)
}

fn number(request: &Record, field: &str) -> Option<usize> {
    whole(request, field)?.try_into().ok()
}

fn int(n: usize) -> Value {
    Value::Int(n as i64)
}

fn ids(names: impl IntoIterator<Item = String>) -> Value {
    Value::list(names.into_iter().map(|id| Value::string(&id)).collect())
}

fn reply(fields: Vec<(&str, Value)>) -> LoomBridgeAnswer {
    answer(object(fields))
}

fn index(value: usize) -> LoomBridgeAnswer {
    reply(vec![("index", int(value))])
}

fn delivery(result: Delivery) -> LoomBridgeAnswer {
    if !result.notify && !result.drop {
        return status(true);
    }
    reply(vec![
        ("notify", Value::Bool(result.notify)),
        ("prewarm", Value::Bool(result.prewarm)),
        ("repair", Value::Bool(result.repaired_only)),
        ("drop", Value::Bool(result.drop)),
    ])
}

fn lookup(plan: &mut Plan, id: &str, served: &str, listing: bool, same: bool) -> LoomBridgeAnswer {
    let scan = !listing && !plan.documents.settled(id, same);
    let mut fields = Vec::new();
    let state = match plan.status(id, served, listing) {
        Status::Inactive => "inactive",
        Status::Waiting => "waiting",
        Status::Unavailable => "unavailable",
        Status::Changed => {
            fields.push(("refresh", Value::Bool(!listing && plan.rewarm(id, false))));
            "changed"
        }
        Status::Failure(reason) => {
            fields.push(("reason", Value::string(reason)));
            "failure"
        }
        Status::Served => "served",
        Status::Document(_) if listing => "document",
        Status::Document(_) => {
            let Some(entry) = plan.current.as_ref().and_then(|t| t.entries.get(id)) else {
                return REFUSED_ANSWER;
            };
            let hit = plan.documents.open(id, &entry.key);
            if hit && !scan {
                return status(true);
            }
            fields.push(("retained", Value::Bool(hit)));
            fields.push(("key", Value::string(&entry.key)));
            fields.push(("file", Value::Bool(entry.compiled == Compiled::File)));
            "document"
        }
    };
    fields.push(("scan", Value::Bool(scan)));
    fields.push(("state", Value::string(state)));
    reply(fields)
}

pub(super) fn handle(
    worker: &Mutex<Plan>,
    request: &[u8],
    data: &[u8],
) -> Option<LoomBridgeAnswer> {
    if let Some((&mode @ (1 | 2), id)) = request.split_first() {
        let (id, served) = (str::from_utf8(id).ok()?, str::from_utf8(data).ok()?);
        return Some(lookup(&mut locked(worker), id, served, false, mode == 2));
    }
    let request = record(request)?;
    let op = text(&request, "op")?;
    let id = || text(&request, "id");
    let key = || text(&request, "key");
    let path = || text(&request, "path");
    let pass = || number(&request, "pass");
    let item = || number(&request, "item");
    let served = || text(&request, "served");
    let open = || texts(request.get("open")?);
    let names = || {
        request
            .get("names")?
            .as_list()?
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
    };
    let done = status(true);
    match op {
        "read" => {
            let (disk, entry) = {
                let plan = locked(worker);
                let entry = plan.document(id()?, number(&request, "switch"))?;
                if entry.key != key()? {
                    return None;
                }
                (plan.disk.clone()?, entry.clone())
            };
            return match entry.compiled {
                Compiled::File => Some(bytes(|| disk.document(id()?, &entry.key))),
                Compiled::Memory(data) => {
                    let length = data.len();
                    Some(crate::keep_shared(data, length))
                }
                _ => None,
            };
        }
        "broken" => {
            let disk = locked(worker).disk.clone()?;
            disk.discard(key()?);
            return Some(done);
        }
        "find" => {
            let disk = locked(worker).pass(pass()?)?.disk.clone();
            let result = match found(&disk, &request, data)? {
                Found::NeedsChanges => return Some(reply(vec![("changes", Value::Bool(true))])),
                Found::Nothing { key } => {
                    locked(worker)
                        .pass(pass()?)?
                        .compile(item()?, key, text(&request, "folder")?);
                    return Some(reply(vec![("compile", Value::Bool(true))]));
                }
                Found::Unaffected => ResultKind::Unaffected,
                Found::Copy(entry) => ResultKind::Cached(entry),
            };
            return Some(delivery(locked(worker).record(
                pass()?,
                id()?,
                served()?,
                result,
                false,
            )?));
        }
        "module" => {
            let hash = sha256_hex(data);
            locked(worker)
                .pass(pass()?)?
                .module(item()?, path()?, hash)?;
            return Some(done);
        }
        "compiled" => {
            let compiled = if let Some(reason) = text(&request, "failure") {
                Compiled::Failure(reason.into())
            } else if flag(&request, "unchanged") == Some(true) {
                Compiled::Served
            } else if !data.is_empty() {
                Compiled::Memory(Arc::default())
            } else {
                return None;
            };
            let (disk, job) = {
                let mut plan = locked(worker);
                plan.compiles += 1;
                let pass = plan.pass(pass()?)?;
                (pass.disk.clone(), pass.take_job(item()?)?)
            };
            let rebuilt = !job.modules.is_empty();
            let entry = job.store(&disk, id()?, compiled, data);
            let result = locked(worker).record(
                pass()?,
                id()?,
                served()?,
                ResultKind::Compiled(entry),
                rebuilt,
            )?;
            return Some(delivery(result));
        }
        "complete" => {
            let (disk, table, older, summary) = {
                let mut plan = locked(worker);
                let (summary, full) = plan.complete(pass()?)?;
                let older = full.then(|| {
                    plan.stashed
                        .iter()
                        .map(|t| t.entries.values().map(|e| e.key.clone()).collect())
                        .collect()
                });
                (plan.disk.clone()?, plan.current.clone()?, older, summary)
            };
            if let Some(older) = older {
                disk.clean(
                    &table,
                    older,
                    text(&request, "skin") == Some(&table.components),
                );
            }
            disk.store_index(&table);
            return Some(reply(vec![
                ("screens", int(summary.screens)),
                ("compiled", int(summary.compiled)),
                ("cached", int(summary.cached)),
                ("failed", int(summary.failed)),
                ("skipped", int(summary.skipped)),
                ("unaffected", int(summary.unaffected)),
                (
                    "relieve",
                    Value::Bool(summary.compiled + summary.cached + summary.unaffected > 0),
                ),
                ("retry", ids(summary.transient)),
            ]));
        }
        _ => {}
    }
    let mut plan = locked(worker);
    Some(match op {
        "stats" => reply(vec![
            (
                "primed",
                Value::Bool(plan.current.as_ref().is_some_and(|t| !t.entries.is_empty())),
            ),
            ("screens", int(plan.retained_screens())),
            ("compiles", int(plan.compiles)),
            ("requests", int(plan.requests)),
            ("count", int(plan.documents.count())),
            ("cost", int(plan.documents.cost())),
            ("scans", int(plan.documents.scans)),
            ("maxCount", int(plan.documents.max_count)),
            ("maxCost", int(plan.documents.max_cost)),
            ("stashLimit", int(plan.stash_limit())),
            (
                "stashed",
                ids(plan.stashed.iter().map(|t| t.prelude.clone())),
            ),
        ]),
        "limits" => {
            if let Some(n) = number(&request, "maxCount") {
                plan.documents.max_count = n;
            }
            if let Some(n) = number(&request, "maxCost") {
                plan.documents.max_cost = n;
            }
            if let Some(n) = number(&request, "stashed") {
                plan.stash_limit = Some(n);
            }
            done
        }
        "refresh" => {
            plan.generation += 1;
            index(plan.generation)
        }
        "current" => status(plan.generation == number(&request, "generation")?),
        "clear" => {
            let previous = plan.clear(flag(&request, "notify")?);
            reply(vec![
                ("previous", ids(previous)),
                ("index", int(plan.generation)),
            ])
        }
        "restore" => status(
            plan.generation == number(&request, "generation")? && plan.restore(key()?, path()?),
        ),
        "begin" => {
            if number(&request, "generation").is_some_and(|g| g != plan.generation) {
                return None;
            }
            let wanted = if let Some(value) = request.get("ids") {
                Some(keys(value)?)
            } else {
                None
            };
            let (serial, changed, restored) = plan.begin(key()?, path()?, wanted)?;
            reply(vec![
                ("index", int(serial)),
                ("changed", Value::Bool(changed)),
                ("restored", ids(restored)),
            ])
        }
        "prepared" => status(plan.prepared(key()?, path()?, &open()?)),
        "prepare" => index(plan.prepare(key()?, path()?, &open()?)?),
        "merge" => reply(vec![("added", ids(plan.merge(pass()?)?))]),
        "stage" => {
            let (serial, decode) = plan.stage(key()?, path()?, open()?)?;
            reply(vec![("index", int(serial)), ("decode", ids(decode))])
        }
        "confirm" => status(plan.confirm(pass()?, &open()?)),
        "cancel" => {
            plan.cancel_switch(pass()?, flag(&request, "broken").unwrap_or(false));
            done
        }
        "unstage" => {
            plan.unstage();
            done
        }
        "list" => {
            let full = plan.list(pass()?, &names()?, keys(request.get("open")?)?)?;
            reply(vec![("full", Value::Bool(full))])
        }
        "abandon" => {
            plan.abandon(pass()?);
            done
        }
        "batch" => index(
            plan.pass(pass()?)?
                .batch(flag(&request, "first")?, number(&request, "limit")?),
        ),
        "next" => index(plan.pass(pass()?)?.next(flag(&request, "first")?)?),
        "opening" => {
            let (serial, item) = plan.opening(id()?)?;
            reply(vec![("pass", int(serial)), ("index", int(item))])
        }
        "close" => {
            plan.close_queue(pass()?);
            done
        }
        "transient" => {
            plan.compiles += 1;
            status(plan.pass(pass()?)?.transient(item()?, id()?))
        }
        "skip" | "failure" => {
            let outcome = if op == "failure" {
                ResultKind::Failed(text(&request, "failure")?.into())
            } else {
                ResultKind::Skipped
            };
            delivery(plan.record(pass()?, id()?, served()?, outcome, false)?)
        }
        "status" => lookup(&mut plan, id()?, served()?, true, false),
        "unchanged" => {
            status(plan.current.as_ref()?.entries.get(id()?)?.compiled == Compiled::Served)
        }
        "retained" => status(plan.documents.contains(id()?, key()?)),
        "refuse" => status(plan.refuse(id()?)),
        "missing" => status(plan.rewarm(id()?, true)),
        "document" => {
            let entry = plan.document(id()?, number(&request, "switch"))?;
            reply(vec![
                ("retained", Value::Bool(plan.documents.contains(id()?, &entry.key))),
                ("key", Value::string(&entry.key)),
                ("file", Value::Bool(entry.compiled == Compiled::File)),
            ])
        }
        "keep" => {
            let result = plan.keep(
                id()?,
                key()?,
                number(&request, "bytes")?,
                flag(&request, "child")?,
            )?;
            reply(vec![
                ("keep", Value::Bool(result.keep)),
                ("remove", ids(result.removed)),
            ])
        }
        "children" => reply(vec![("wanted", ids(plan.children(id()?, &names()?)?))]),
        "finished" => {
            plan.documents.finished(id()?);
            done
        }
        "purge" => {
            plan.documents.purge();
            done
        }
        _ => return None,
    })
}
