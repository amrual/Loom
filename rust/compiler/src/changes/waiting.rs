//! After the build or the screen has moved on, each stored change is kept, merged onto the new screen, or queued to
//! be redone. A merged screen is checked by the caller, who has the compiler, between `follow` and `settle`.

use super::{
    decoders::is_valid_screen_id,
    policy::{Candidate, MAX_OVERRIDES, Outcome, ReconciliationPolicy, SOURCE_UNAVAILABLE},
    record::{MAX_REASON, OverrideRecord, State, bounded, sha256_hex, sha256_text},
    rules::{is_template, screen_id_of_file},
    signing::OverrideError,
    storage::Folder,
};
use crate::Value;
use loom_strings::characters;
use std::{collections::BTreeMap, fs, path::PathBuf};

const MAX_REPORTED_TEXT: usize = 64 * 1024;

/// The answer for a change, or the merged source that has to pass the checks first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Done(Outcome),
    Check(String),
}

fn skipped(reason: &str) -> Step {
    Step::Done(Outcome::Skipped(reason.into()))
}

impl Folder {
    fn file(&self, id: &str) -> Option<PathBuf> {
        self.directory.as_ref().map(|directory| directory.join(format!("{id}.loom")))
    }

    fn entries(&self) -> impl Iterator<Item = fs::DirEntry> {
        self.directory
            .as_ref()
            .and_then(|directory| fs::read_dir(directory).ok())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.entries().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        names.sort();
        names
    }

    /// The IDs of regular files for changed screens in the folder, sorted.
    pub fn changed_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .entries()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !is_template(name))
            .filter_map(|name| name.strip_suffix(".loom").filter(|id| is_valid_screen_id(id)).map(str::to_owned))
            .collect();
        ids.sort();
        ids
    }

    /// The changed screens that follow an update, at most 64.
    pub fn override_ids(&self) -> Vec<String> {
        let mut ids = self.changed_ids();
        ids.truncate(MAX_OVERRIDES);
        ids
    }

    /// The files that belong to a screen or to the components, and one hash for each of these over all its files.
    pub fn stamps(&self) -> (Vec<String>, BTreeMap<String, String>) {
        let (mut files, mut stamps) = (Vec::new(), BTreeMap::<String, String>::new());
        for name in self.names() {
            let Some(id) = screen_id_of_file(&name) else { continue };
            let Some(data) = self.directory.as_ref().and_then(|directory| fs::read(directory.join(&name)).ok()) else {
                continue;
            };
            let stamp = stamps.entry(id).or_default();
            *stamp = sha256_text(&format!("{stamp}{name}\n{}", sha256_hex(&data)));
            files.push(name);
        }
        (files, stamps)
    }

    fn policy(&self, id: &str, data: &[u8]) -> ReconciliationPolicy {
        ReconciliationPolicy::new(self.record(id), &sha256_hex(data))
    }

    /// Whether the stored record doesn't already settle the change for the running screen.
    pub fn needs_work(&self, id: &str) -> bool {
        let (Some(current), Some(path)) = (self.current_base(id), self.file(id)) else {
            return false;
        };
        !self.is_locked(id)
            && self.read_source(&path).is_ok_and(|data| self.policy(id, &data).outcome(&current).is_none())
    }

    /// Follows the running screen: `new_base` is its source, `has_screen` whether this app has it.
    pub fn follow(&self, id: &str, new_base: Option<&str>, has_screen: bool) -> Step {
        let Some(current) = self.current_base(id) else {
            return skipped("versions are not tracked");
        };
        if self.is_locked(id) {
            return skipped("locked screen");
        }
        let Some(path) = self.file(id) else {
            return skipped("no override folder");
        };
        let Ok(data) = self.read_source(&path) else {
            return skipped("no readable change");
        };
        if self.rejection(&path, &data).is_some() {
            return skipped("the change is not signed");
        }
        let Ok(text) = str::from_utf8(&data) else {
            return skipped("the change is not UTF-8");
        };
        let policy = self.policy(id, &data);
        if let Some(outcome) = policy.outcome(&current) {
            return Step::Done(outcome);
        }
        let Some(new_base) = new_base else {
            return Step::Done(self.wait(id, SOURCE_UNAVAILABLE));
        };
        if !has_screen {
            return Step::Done(self.wait(id, &format!("this app has no screen {id}")));
        }
        match policy.candidate(text, new_base) {
            Candidate::Apply(source) => Step::Check(source),
            Candidate::Pending(reason) => Step::Done(self.wait(id, &reason)),
        }
    }

    /// Writes a merged screen that passed the checks, or keeps the change waiting with the problem.
    pub fn settle(&self, id: &str, candidate: &str, new_base: &str, problem: Option<&str>) -> Outcome {
        if let Some(problem) = problem {
            return self.wait(id, &format!("the merged screen fails the checks: {problem}"));
        }
        match self.write_override(id, candidate, "", Some(new_base), State::Reapplied) {
            Ok(()) => Outcome::Reapplied,
            Err(error) => self.wait(id, &format!("can't save the merged screen: {error}")),
        }
    }

    fn wait(&self, id: &str, reason: &str) -> Outcome {
        let data = self.file(id).and_then(|path| self.read_source(&path).ok()).unwrap_or_default();
        if let Some(next) = self.policy(id, &data).pending_record(id, reason, self.clock()) {
            let _ = self.write_record(&next);
        }
        Outcome::Pending(reason.to_owned())
    }

    pub fn records(&self) -> Vec<OverrideRecord> {
        self.override_ids().iter().filter_map(|id| self.record(id)).collect()
    }

    /// The changes that are not shown, each with what a new attempt starts from: the difference to the old screen, or
    /// the whole text when there is none.
    pub fn waiting(&self) -> Vec<Value> {
        let text = |text: &str| Value::string(&characters(text).take(MAX_REPORTED_TEXT).collect::<String>());
        let report = |record: OverrideRecord| {
            let mut report = record.report();
            if let Value::Record(report) = &mut report {
                if !record.diff.is_empty() {
                    report.set("diff", text(&record.diff));
                } else if let Some(previous) = self.previous_source(&record.id) {
                    report.set("previousSource", text(previous.strip_prefix('\u{feff}').unwrap_or(&previous)));
                }
            }
            report
        };
        self.records().into_iter().filter(|record| !record.state.is_active()).map(report).collect()
    }

    /// The text of a change, whether it may be shown or not.
    pub fn previous_source(&self, id: &str) -> Option<String> {
        let path = self.file(id).filter(|_| is_valid_screen_id(id))?;
        String::from_utf8(self.read_source(&path).ok()?).ok()
    }

    pub fn mark_redo_requested(&self, id: &str) {
        let Some(mut record) = self.record(id).filter(|record| record.state == State::Pending) else {
            return;
        };
        let date = self.clock();
        record.redo_requested = Some(date);
        record.attempts += 1;
        record.updated = date;
        let _ = self.write_record(&record);
    }

    pub fn mark_failed(&self, id: &str, reason: &str) -> Result<(), OverrideError> {
        let Some(mut record) = self.record(id) else {
            return Err(OverrideError::new(format!("{id} has no change waiting to be redone")));
        };
        if record.state != State::Pending && record.state != State::Failed {
            return Err(OverrideError::new(format!("{id} is {}, not waiting to be redone", record.state.raw_value())));
        }
        record.state = State::Failed;
        record.reason = bounded(if reason.is_empty() { "the redo did not succeed" } else { reason }, MAX_REASON);
        record.updated = self.clock();
        self.write_record(&record)
    }

    pub fn retry(&self, id: &str) -> Result<(), OverrideError> {
        let Some(mut record) = self.record(id).filter(|record| record.state == State::Failed) else {
            return Err(OverrideError::new(format!("{id} has no failed change to retry")));
        };
        record.state = State::Pending;
        record.redo_requested = None;
        record.updated = self.clock();
        self.write_record(&record)
    }
}
