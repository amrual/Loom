//! Changing a screen: one typed request that makes the edit and finishes it. It writes the file, the record and the
//! history, each of them whole, in that order. Nothing is compiled here: a text that has to be checked first is
//! handed back with its hash, and the request that finishes names that hash and the hash of what it was made from.

use super::{
    components,
    drafts::{self, Draft, Edit as DraftEdit},
    history::{self, COMPONENTS_ID, History, Move},
    merge, module_catalog,
    policy::Outcome,
    record::{Date, OverrideRecord, State, Versioning, number_date, number_int, object, sha256_text},
    signing::{OverrideError, Signature, Signer},
    storage::{Folder, HistoryStore},
    waiting::Step,
};
use crate::{Record, Value};
use loom_wire_bytes::decode_base64;
use std::{path::PathBuf, rc::Rc};

const CHANGED: &str = "the screen changed while it was being checked; nothing was written, try again";

type Reply = Result<Record, OverrideError>;

struct Edit<'a> {
    fields: &'a Record,
}

fn invalid() -> OverrideError {
    OverrideError::new("invalid change of a screen")
}

fn recorded(record: &OverrideRecord) -> Record {
    object(vec![("record", Value::Record(record.json())), ("report", record.report())])
}

impl<'a> Edit<'a> {
    fn text(&self, name: &str) -> Option<&'a str> {
        self.fields.get(name).and_then(Value::as_str)
    }

    fn need(&self, name: &str) -> Result<&'a str, OverrideError> {
        self.text(name).ok_or_else(invalid)
    }

    fn flag(&self, name: &str) -> bool {
        self.fields.get(name) == Some(&Value::Bool(true))
    }

    fn date(&self) -> Date {
        number_date(self.fields.get("now")).unwrap_or(0.0)
    }

    /// The screen that is meant. The shared components have to be named as such: no screen has their name.
    fn id(&self) -> Result<&'a str, OverrideError> {
        match self.text("id") {
            Some(COMPONENTS_ID) => Err(OverrideError::new("bad screen id")),
            Some(id) => Ok(id),
            None if self.flag("components") => Ok(COMPONENTS_ID),
            None => Err(invalid()),
        }
    }

    fn folder(&self) -> Folder {
        let key = self.text("key").and_then(|key| decode_base64(key.as_bytes()));
        let versioning = self.fields.get("base").and_then(Value::as_record).map(|base| {
            let text = |name: &str| base.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
            let (revision, screen) = (base.get("revision").and_then(number_int).unwrap_or(0), text("screen"));
            let mut versioning = Versioning::new(&text("flavour"), &text("build"), &text("abi"));
            versioning.revision = Rc::new(move || revision);
            versioning.screen = Rc::new(move |_| screen.clone());
            versioning
        });
        let (locked, now) = (self.flag("locked"), self.date());
        Folder {
            directory: self.text("folder").map(PathBuf::from),
            signer: Some(Rc::new(Signer::new(move || key.clone()))),
            require_signatures: self.flag("signed"),
            versioning,
            locked: Some(Rc::new(move |_| locked)),
            now: Some(Rc::new(move || now)),
        }
    }

    fn store(&self) -> HistoryStore {
        let now = self.date();
        HistoryStore::new(self.folder(), move || now)
    }

    /// What the screen shows now: the change while it is shown, else the text that the app serves.
    fn shown(&self, store: &HistoryStore, id: &str) -> String {
        let changed = if id == COMPONENTS_ID { store.shown_source(id) } else { store.folder.active_override_source(id) };
        changed.or_else(|| self.text("base source").map(str::to_owned)).unwrap_or_default()
    }

    /// Refuses to finish when what was checked, or what it was made from, is no longer there.
    fn expect(&self, checked: &str, from: &str) -> Result<(), OverrideError> {
        let differs = |name: &str, text: &str| self.text(name).is_some_and(|hash| hash != sha256_text(text));
        if differs("checked", checked) || differs("from", from) {
            return Err(OverrideError::new(CHANGED));
        }
        Ok(())
    }

    fn difference(&self, before: &str, after: &str, name: &str) -> Value {
        if before == after {
            return Value::string("");
        }
        let Some(diff) = merge::unified_diff(before, after, name, 3) else { return Value::Null };
        let limit = self.fields.get("limit").and_then(number_int).and_then(|limit| usize::try_from(limit).ok());
        let lines = merge::lines(&diff);
        Value::string(&match limit.filter(|&limit| lines.len() > limit) {
            Some(limit) => format!("{}\n… {} more diff lines", lines[..limit].join("\n"), lines.len() - limit),
            None => diff,
        })
    }

    fn changed(&self, store: &HistoryStore, id: &str, before: &str, history: Option<&History>) -> Record {
        let mut fields = history.map_or_else(Vec::new, |history| {
            vec![("report", history.report()), ("cursor", history.cursor())]
        });
        fields.push(("diff", self.difference(before, &self.shown(store, id), &format!("{id}.loom"))));
        object(fields)
    }

    /// Writes a text. `noted` adds it to the history of the screen.
    fn write(&self) -> Reply {
        let (id, source) = (self.id()?, self.need("source")?);
        let (store, base) = (self.store(), self.text("base source"));
        let request = self.text("request").unwrap_or_default();
        let before = self.shown(&store, id);
        self.expect(source, &before)?;
        let prior = self.flag("noted").then(|| store.prepare(id));
        if id == COMPONENTS_ID {
            store.folder.write_components(source)?;
        } else {
            store.folder.write_override(id, source, request, base, State::Current)?;
        }
        let history =
            prior.and_then(|prior| store.installed(&prior, source, request, &history::summary(&before, source), base).ok());
        Ok(self.changed(&store, id, &before, history.as_ref()))
    }

    /// Goes to another version. When its text has to be checked, the first request only hands it back.
    fn step(&self, step: Move) -> Reply {
        let id = self.id()?;
        let (store, base) = (self.store(), self.text("base source"));
        let before = self.shown(&store, id);
        let found = match store.history(id) {
            Ok(found) => found,
            Err(error) if step != Move::Goto(0) => return Err(error),
            Err(_) => {
                store.remove_shown(id)?;
                let fresh = History::new(id, self.date());
                store.save(&fresh)?;
                return Ok(self.changed(&store, id, &before, Some(&fresh)));
            }
        };
        let number = found.target(step)?;
        let candidate = store.candidate(&found, number, base)?;
        if let Some(candidate) = &candidate {
            if self.text("checked").is_none() {
                return Ok(object(vec![
                    ("candidate", Value::string(candidate)),
                    ("version", Value::Int(number)),
                    ("checked", Value::string(&sha256_text(candidate))),
                    ("from", Value::string(&sha256_text(&before))),
                ]));
            }
            self.expect(candidate, &before)?;
        }
        let history = store.show(found, number, &candidate.unwrap_or_default(), base)?;
        Ok(self.changed(&store, id, &before, Some(&history)))
    }

    /// Takes a change back. `noted` keeps its history, so that it can be repeated.
    fn remove(&self) -> Reply {
        let id = self.id()?;
        let store = self.store();
        let before = self.shown(&store, id);
        if self.flag("noted")
            && !store.folder.is_locked(id)
            && let Ok(done) = self.step(Move::Goto(0))
        {
            return Ok(done);
        }
        store.remove_shown(id)?;
        Ok(self.changed(&store, id, &before, None))
    }

    /// Follows the app after an update. A merged text is handed back; the request that finishes carries what the
    /// check found.
    fn follow(&self) -> Reply {
        let id = self.id()?;
        let folder = self.folder();
        let base = self.text("base source");
        let outcome = |outcome: Outcome| {
            let (name, reason) = match outcome {
                Outcome::Current => ("current", None),
                Outcome::Reapplied => ("reapplied", None),
                Outcome::Pending(reason) => ("pending", Some(reason)),
                Outcome::Failed(reason) => ("failed", Some(reason)),
                Outcome::Skipped(reason) => ("skipped", Some(reason)),
            };
            let reason = reason.map_or(Value::Null, |reason| Value::string(&reason));
            object(vec![("outcome", Value::string(name)), ("reason", reason)])
        };
        let candidate = match folder.follow(id, base, self.flag("exists")) {
            Step::Done(done) => return Ok(outcome(done)),
            Step::Check(candidate) => candidate,
        };
        let shown = folder.previous_source(id).unwrap_or_default();
        if self.text("checked").is_none() {
            return Ok(object(vec![
                ("candidate", Value::string(&candidate)),
                ("checked", Value::string(&sha256_text(&candidate))),
                ("from", Value::string(&sha256_text(&shown))),
            ]));
        }
        self.expect(&candidate, &shown)?;
        Ok(outcome(folder.settle(id, &candidate, base.unwrap_or_default(), self.text("problem"))))
    }

    /// The signature of a file over these very bytes, which the caller has read and goes on to use.
    fn signature(&self) -> Reply {
        let path = PathBuf::from(self.need("path")?);
        let signature = match self.folder().signature_of(&path, &self.data()?) {
            Signature::Signed => "signed",
            Signature::Unsigned => "unsigned",
            Signature::Mismatch => "mismatch",
            Signature::NoKey => "no key",
        };
        Ok(object(vec![("signature", Value::string(signature))]))
    }

    /// Whether these very bytes of a file may be used.
    fn check(&self) -> Reply {
        match self.folder().rejection(&PathBuf::from(self.need("path")?), &self.data()?) {
            Some(problem) => Err(OverrideError::new(problem)),
            None => Ok(Record::empty()),
        }
    }

    fn data(&self) -> Result<Vec<u8>, OverrideError> {
        decode_base64(self.need("data")?.as_bytes()).ok_or_else(invalid)
    }

    /// The record of a screen as its file holds it, when it may be trusted.
    fn record(&self) -> Reply {
        Ok(self.folder().record(self.id()?).as_ref().map_or_else(Record::empty, recorded))
    }

    fn records(&self) -> Reply {
        let records = self.folder().records().iter().map(|record| Value::Record(recorded(record))).collect();
        Ok(object(vec![("records", Value::list(records))]))
    }

    fn ids(ids: &[String]) -> Reply {
        let ids = ids.iter().map(|id| Value::string(id)).collect();
        Ok(object(vec![("ids", Value::list(ids))]))
    }

    /// What the folder holds now: two answers differ for a screen when any of its files does.
    fn scan(&self) -> Reply {
        let (files, stamps) = self.folder().stamps();
        let screens = Record::from_pairs(stamps.iter().map(|(id, stamp)| (id.as_str().into(), Value::string(stamp))));
        let files = files.iter().map(|name| Value::string(name)).collect();
        Ok(object(vec![("files", Value::list(files)), ("screens", Value::Record(screens))]))
    }

    fn stale(&self) -> Reply {
        Ok(object(vec![("stale", Value::Bool(self.folder().needs_work(self.id()?)))]))
    }

    fn history(&self) -> Reply {
        let history = self.store().history(self.id()?)?;
        let sources = history.versions.iter().map(|version| Value::string(&version.source)).collect();
        Ok(object(vec![("report", history.report()), ("sources", Value::list(sources))]))
    }

    fn parameter(&self, name: &str) -> Option<&'a str> {
        self.fields.get("params")?.as_record()?.get(name)?.as_str()
    }

    /// The move that a skin tool stands for.
    fn draft_step(&self) -> Result<Option<Move>, OverrideError> {
        let number = |name: &str| self.parameter(name)?.parse().ok();
        Ok(match self.need("method")? {
            "skin_undo" => Some(Move::Undo(number("steps").unwrap_or(1))),
            "skin_redo" => Some(Move::Redo(number("steps").unwrap_or(1))),
            "skin_goto" => Some(Move::Goto(number("version").unwrap_or(-1))),
            _ => None,
        })
    }

    fn draft_key(&self) -> Result<drafts::Key, OverrideError> {
        Ok((self.need("owner")?.into(), self.need("file")?.into()))
    }

    /// The draft that a skin tool works on: the kept one while its text is `original`, else a new one.
    fn draft(&self, original: &str) -> Result<Draft, OverrideError> {
        let kept = self.text("original").and_then(|_| drafts::find(&self.draft_key().ok()?, original));
        Ok(kept.unwrap_or(Draft::new(self.need("id")?, original, self.date())))
    }

    /// A skin tool goes to another version of its draft: the text that the app then checks and stores.
    fn draft_move(&self) -> Reply {
        let Some(step) = self.draft_step()? else {
            return Ok(Record::empty());
        };
        let draft = self.draft(self.need("original")?)?;
        let (source, change) = draft.moved(step)?;
        let (request, title) = change.unzip();
        let text = |text: Option<&str>| text.map_or(Value::Null, Value::string);
        Ok(object(vec![("candidate", Value::string(source)), ("request", text(request)), ("title", text(title))]))
    }

    /// Saves a draft in two requests. The first only says whether the text may be stored; the second, after the app
    /// stored it, moves the history on.
    fn draft_save(&self, keep: bool) -> Reply {
        let source = self.need("source")?;
        let title = self.parameter("component").or_else(|| self.parameter("screen")).unwrap_or("tokens");
        let edit = DraftEdit { request: self.need("method")?, title, date: self.date() };
        let draft = self.draft(self.text("original").unwrap_or(source))?.saved(self.draft_step()?, source, edit)?;
        let cursor = draft.history.cursor();
        if keep {
            drafts::keep(self.draft_key()?, draft);
        }
        Ok(object(vec![("cursor", cursor)]))
    }

    fn reply(&self) -> Reply {
        let count = self.fields.get("count").and_then(number_int).unwrap_or(1);
        let mark = |work: fn(&Edit<'a>, &Folder, &str) -> Result<(), OverrideError>| {
            work(self, &self.folder(), self.id()?).map(|()| Record::empty())
        };
        match self.need("op")? {
            "read" => {
                let source = self.folder().accepted_source(self.id()?)?;
                Ok(object(vec![("source", Value::string(&source))]))
            }
            "record" => self.record(),
            "records" => self.records(),
            "ids" => Self::ids(&self.folder().override_ids()),
            "changed" => Self::ids(&self.folder().changed_ids()),
            "pending" => Ok(object(vec![("changes", Value::list(self.folder().waiting()))])),
            "overridden" => {
                let prelude = self.text("prelude").unwrap_or_default();
                Ok(object(vec![("constants", components::overridden(prelude, self.need("source")?))]))
            }
            "declared" => {
                let source = self.need("source")?;
                let names = components::names(source).iter().map(|name| Value::string(name)).collect();
                let constants = components::constants(source).map(|(name, _)| Value::string(name)).collect();
                Ok(object(vec![("components", Value::list(names)), ("constants", Value::list(constants))]))
            }
            "imports" => {
                let imports = module_catalog::local_imports(self.need("source")?);
                Ok(object(vec![("imports", Value::list(imports.iter().map(|id| Value::string(id)).collect()))]))
            }
            "sensitive" => {
                let is_sensitive = module_catalog::is_sensitive(self.need("source")?);
                Ok(object(vec![("sensitive", Value::Bool(is_sensitive))]))
            }
            "scan" => self.scan(),
            "stale" => self.stale(),
            "history" => self.history(),
            "diff" => {
                let diff = self.difference(self.need("before")?, self.need("after")?, self.need("name")?);
                Ok(object(vec![("diff", diff)]))
            }
            "check" => self.check(),
            "signature" => self.signature(),
            "write" => self.write(),
            "remove" => self.remove(),
            "undo" => self.step(Move::Undo(count)),
            "redo" => self.step(Move::Redo(count)),
            "goto" => self.step(Move::Goto(count)),
            "follow" => self.follow(),
            "requested" => mark(|_, folder, id| {
                folder.mark_redo_requested(id);
                Ok(())
            }),
            "failed" => mark(|edit, folder, id| folder.mark_failed(id, edit.need("reason")?)),
            "waiting" => mark(|_, folder, id| folder.retry(id)),
            "draft report" => Ok(object(vec![("report", self.draft(self.need("original")?)?.history.report())])),
            "draft move" => self.draft_move(),
            "draft check" => self.draft_save(false),
            "draft save" => self.draft_save(true),
            "draft forget" => {
                drafts::forget(self.need("owner")?, self.text("file"));
                Ok(Record::empty())
            }
            _ => Err(invalid()),
        }
    }
}

/// The answer to a change of a screen, or why it was not made.
pub fn change(fields: &Record) -> Result<Record, String> {
    Edit { fields }.reply().map_err(|error| error.0)
}

#[cfg(test)]
mod tests;
