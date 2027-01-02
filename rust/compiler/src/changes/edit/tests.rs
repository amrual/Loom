//! A request that dies between two files, at every such place and for every action, and drafts that were not stored.

use super::change;
use crate::{
    Record, Value,
    changes::{
        record::{base64, object},
        storage::{Folder, HistoryStore, faults},
    },
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const BASE: &str = "Text(\"one\")\nText(\"two\")\nText(\"three\")\nText(\"four\")\nText(\"five\")\n";
const FILE: [&str; 2] = ["home.loom", "home.loom.sig"];
const RECORD: [&str; 2] = ["home.loom.record", "home.loom.record.sig"];
const HISTORY: [&str; 2] = ["home.loom.history", "home.loom.history.sig"];

fn text(value: &str) -> Value {
    Value::string(value)
}

fn of(word: &str) -> String {
    BASE.replace("one", word)
}

struct Screen(PathBuf);

impl Screen {
    fn new() -> Self {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let name = format!("interrupted-{}-{}", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn fields(&self, op: &str, build: &str, more: &[(&str, Value)]) -> Record {
        let base = [("flavour", text("app")), ("build", text(build)), ("abi", text("a")), ("screen", text(""))];
        let mut base = object(base.to_vec());
        base.set("revision", Value::Int(3));
        let mut fields = object(vec![
            ("folder", text(self.0.to_str().unwrap())),
            ("signed", Value::Bool(true)),
            ("key", text(&base64(&[7; 32]))),
            ("now", Value::Double(1_700_000_000.25)),
            ("id", text("home")),
            ("noted", Value::Bool(true)),
            ("base", Value::Record(base)),
            ("base source", text(BASE)),
            ("exists", Value::Bool(true)),
            ("op", text(op)),
        ]);
        for (name, value) in more {
            fields.set(name, value.clone());
        }
        fields
    }

    fn write(&self, source: &str) {
        change(&self.fields("write", "100", &[("source", text(source))])).unwrap();
    }

    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let entries = fs::read_dir(&self.0).unwrap().flatten();
        entries.map(|e| (e.file_name().into_string().unwrap(), fs::read(e.path()).unwrap())).collect()
    }

    fn restore(&self, files: &BTreeMap<String, Vec<u8>>) {
        for name in self.files().keys() {
            fs::remove_file(self.0.join(name)).unwrap();
        }
        for (name, data) in files {
            fs::write(self.0.join(name), data).unwrap();
        }
    }

    fn store(&self, build: &str) -> HistoryStore {
        let fields = self.fields("history", build, &[]);
        let folder: Folder = super::Edit { fields: &fields }.folder();
        HistoryStore::new(folder, || 0.0)
    }

    /// What the next start shows.
    fn shown(&self, build: &str) -> String {
        self.store(build).folder.active_override_source("home").unwrap_or_else(|| BASE.into())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a request that dies after each of its files in turn. `order` is what it writes or removes.
fn interrupted(screen: &Screen, request: &Record, build: &str, order: &[[&str; 2]]) {
    let (old, shown) = (screen.files(), screen.shown(build));
    let done = faults::after(usize::MAX, || drop(change(request).unwrap()));
    assert_eq!(done, order.concat(), "the order of the files");
    let (new, next) = (screen.files(), screen.shown(build));
    for files in 0..done.len() {
        screen.restore(&old);
        faults::after(files, || drop(change(request)));
        let now = screen.shown(build);
        assert!([&shown, &next, &BASE.to_owned()].contains(&&now), "{files}: {now}");
        let history = |files: &BTreeMap<String, Vec<u8>>| files.get(HISTORY[0]).cloned();
        if history(&screen.files()) != history(&old)
            && let Ok(Some(found)) = screen.store(build).load("home")
        {
            let version = found.version(found.current).map_or(BASE, |version| &version.source);
            assert_eq!(now, version, "{files}: the history names a text that is not shown");
        }
        screen.write(&of("again"));
        assert_eq!(screen.shown("100"), of("again"), "{files}");
    }
    screen.restore(&new);
}

/// A step or an update: the first request gives the hashes, the one that finishes is interrupted.
fn finishing(screen: &Screen, op: &str, build: &str, more: &[(&str, Value)]) -> Record {
    let first = change(&screen.fields(op, build, more)).unwrap();
    let mut more = more.to_vec();
    for name in ["checked", "from"] {
        if let Some(hash) = first.get(name) {
            more.push((name, hash.clone()));
        }
    }
    screen.fields(op, build, &more)
}

#[test]
fn an_interrupted_save() {
    let screen = Screen::new();
    screen.write(&of("1"));
    let request = screen.fields("write", "100", &[("source", text(&of("2")))]);
    interrupted(&screen, &request, "100", &[FILE, RECORD, HISTORY]);
}

#[test]
fn an_interrupted_undo_redo_go_to_and_original() {
    let screen = Screen::new();
    screen.write(&of("1"));
    screen.write(&of("2"));
    screen.write(&of("3"));
    let count = |count| [("count", Value::Int(count))];
    let written = [FILE, RECORD, RECORD, HISTORY];
    for (op, number) in [("undo", 1), ("redo", 1), ("goto", 1)] {
        interrupted(&screen, &finishing(&screen, op, "100", &count(number)), "100", &written);
    }
    // Going back to the original has no text to check: its first request is the one that writes.
    let original = screen.fields("goto", "100", &count(0));
    interrupted(&screen, &original, "100", &[FILE, RECORD, HISTORY]);
}

#[test]
fn an_interrupted_update_of_the_app() {
    let screen = Screen::new();
    screen.write(&of("uno"));
    let new = BASE.replace("five", "cinque");
    let more = [("base source", text(&new))];
    let request = finishing(&screen, "follow", "101", &more);
    let (old, merged) = (screen.files(), new.replace("one", "uno"));
    let done = faults::after(usize::MAX, || drop(change(&request).unwrap()));
    assert_eq!(done, [FILE, RECORD].concat(), "the order of the files");
    for files in 0..done.len() {
        screen.restore(&old);
        faults::after(files, || drop(change(&request)));
        // Until both are written the app shows its own screen; the change is never shown half carried.
        assert_eq!(screen.store("101").folder.active_override_source("home"), None, "{files}");
        let again = finishing(&screen, "follow", "101", &more);
        let outcome = change(&again).unwrap();
        let expected = match files {
            0 => "reapplied",
            // A text without its signature is refused and left alone, as when the app wrote it.
            1 => "skipped",
            // The merged text is there without its record: it waits to be redone, and is not lost.
            _ => "pending",
        };
        assert_eq!(outcome.get("outcome"), Some(&text(expected)), "{files}: {outcome:?}");
        if files == 0 {
            assert_eq!(screen.shown("101"), merged);
        }
    }
}

#[test]
fn a_draft_moves_on_only_when_it_was_stored() {
    let draft = |op: &str, original: Option<&str>, method: &str, source: &str| {
        let params = object(vec![("component", text("Label"))]);
        change(&object(vec![
            ("op", text(op)),
            ("owner", text("this test")),
            ("file", text("/drafts/draft.tgskin")),
            ("id", text("draft")),
            ("original", original.map_or(Value::Null, text)),
            ("method", text(method)),
            ("params", Value::Record(params)),
            ("source", text(source)),
        ]))
    };
    let moved = |original: &str, method: &str| draft("draft move", Some(original), method, "");
    let nothing = Some("draft is already the original version; nothing to undo".to_owned());
    draft("draft check", Some("a"), "skin_override", "b").unwrap();
    assert_eq!(moved("b", "skin_undo").err(), nothing, "a text that was checked and never stored is no version");
    draft("draft save", Some("a"), "skin_override", "b").unwrap();
    let back = moved("b", "skin_undo").unwrap();
    assert_eq!((back.get("candidate"), back.get("title")), (Some(&text("a")), Some(&text("Label"))));
    let wrong = draft("draft check", Some("b"), "skin_undo", "b").unwrap_err();
    assert_eq!(wrong, "Draft history changed during validation");
    draft("draft save", Some("b"), "skin_undo", "a").unwrap();
    assert_eq!(moved("a", "skin_redo").unwrap().get("candidate"), Some(&text("b")));
    assert!(moved("a", "skin_override").unwrap().get("candidate").is_none());
    draft("draft forget", None, "", "").unwrap();
    assert!(moved("a", "skin_redo").is_err());
}

#[test]
fn a_source_names_the_files_it_imports_and_whether_it_is_sensitive() {
    let asked = |op: &str, source: &str| {
        let answer = change(&object(vec![("op", text(op)), ("source", text(source))])).unwrap();
        answer.get(op).unwrap().clone()
    };
    let source = "import \"./a.loom\"\r\nimport ui\r\nimport \"./b.loom\"\r\nmeta sensitive = true";
    assert_eq!(asked("imports", source), Value::list(vec![text("a"), text("b")]));
    assert_eq!(asked("sensitive", source), Value::Bool(true));
    let plain = "meta sensitive = false\nText(1)";
    assert_eq!(asked("imports", plain), Value::list(Vec::new()));
    assert_eq!(asked("sensitive", plain), Value::Bool(false));
    for op in ["imports", "sensitive"] {
        assert!(change(&object(vec![("op", text(op))])).is_err());
    }
}
