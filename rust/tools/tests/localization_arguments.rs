#![forbid(unsafe_code)]

use loom_tools::check::Environment;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let path = parent.join(format!(
            "loom-l10n-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_localized_text_that_needs_more_values_than_the_call_gives_is_reported() {
    let dir = Folder::new();
    let env = Environment {
        strings: [
            (
                "Peer.Status.LastSeenAt".to_owned(),
                "last seen %@ at %@".to_owned(),
            ),
            (
                "Chat.Gift.Stars".to_owned(),
                "You won **%1$@** and **%2$@**".to_owned(),
            ),
            (
                "Chat.Members_other".to_owned(),
                "%1$d members, %2$@ online".to_owned(),
            ),
            ("Greeting".to_owned(), "Hello, %@!".to_owned()),
            ("Pair".to_owned(), "%@ and %@".to_owned()),
            (
                "Premium.Boarding.FileSize.Info".to_owned(),
                "%2$@ per each document".to_owned(),
            ),
            ("Later".to_owned(), "%2$@ and %3$@".to_owned()),
            ("Twice".to_owned(), "%1$@, again %1$@".to_owned()),
            ("Percent".to_owned(), "%%d is 100%% of %@".to_owned()),
            ("Mixed".to_owned(), "%@ and %1$@".to_owned()),
            ("Three".to_owned(), "%1$@, %2$@, %1$@, %3$f".to_owned()),
        ]
        .into_iter()
        .collect(),
        ..Environment::default()
    };
    let file = dir.write(
        "screen.loom",
        r#"VStack {
    Text(l10n("Peer.Status.LastSeenAt", "now"))
    Text(l10n("Chat.Gift.Stars", "gold"))
    Text(l10nPlural("Chat.Members", 2))
    Text(l10n("Greeting"))
    Text(l10n("Greeting", "Ana"))
    Text(l10n("Pair", "a", "b"))
    Text(l10n("Premium.Boarding.FileSize.Info", "4 GB"))
    Text(l10n("Later", "x", "y"))
    Text(l10n("Twice", "x"))
    Text(l10n("Percent", "x"))
    Text(l10n("Mixed", "x"))
    Text(l10n("Three", "x", "y"))
    Text(l10n("Missing.Key", "x"))
    Text("Title: \(tr("Missing.Title"))")
}"#,
    );
    let report = env.check(&file).unwrap().json();
    assert_eq!(
        report
            .matches("\"check\":\"localization-arguments\"")
            .count(),
        4,
        "{report}"
    );
    for (line, key, needed, values) in [
        (2, "Peer.Status.LastSeenAt", 2, 1),
        (3, "Chat.Gift.Stars", 2, 1),
        (4, "Chat.Members_other", 2, 1),
        (13, "Three", 3, 2),
    ] {
        let message = format!(
            "the text of \\\"{key}\\\" needs {needed} values, but this call gives {values}, so it does not show in full"
        );
        assert!(report.contains(&format!("\"line\":{line},")), "{report}");
        assert!(
            report.contains(&format!("\"message\":\"{message}\"")),
            "{report}"
        );
    }
    assert!(
        report.contains("unknown localization key Missing.Key"),
        "{report}"
    );
    let missing = report.find("unknown localization key Missing.Key").unwrap();
    let title = report
        .find("unknown localization key Missing.Title")
        .unwrap();
    let warning = report.find("localization-arguments").unwrap();
    assert!(missing < title && title < warning, "{report}");
}

#[test]
fn long_integer_placeholders_are_counted_like_the_formatter() {
    let dir = Folder::new();
    let env = Environment {
        strings: [
            ("LongPair".to_owned(), "%ld of %lld".to_owned()),
            ("LongPositional".to_owned(), "%2$lld after %1$ld".to_owned()),
            ("LongMixed".to_owned(), "%1$@ and %2$lld".to_owned()),
            ("LongRepeated".to_owned(), "%1$lld, again %1$ld".to_owned()),
            ("InvalidLength".to_owned(), "%llld %l@ %l".to_owned()),
        ]
        .into_iter()
        .collect(),
        ..Environment::default()
    };
    let file = dir.write(
        "screen.loom",
        r#"VStack {
    Text(l10n("LongPair", 1))
    Text(l10n("LongPositional", 1))
    Text(l10n("LongMixed", "a"))
    Text(l10n("LongRepeated", 1))
    Text(l10n("InvalidLength", 1))
}"#,
    );
    let report = env.check(&file).unwrap().json();
    assert_eq!(
        report
            .matches("\"check\":\"localization-arguments\"")
            .count(),
        3,
        "{report}"
    );
    for (line, key, needed, values) in [
        (2, "LongPair", 2, 1),
        (3, "LongPositional", 2, 1),
        (4, "LongMixed", 2, 1),
    ] {
        let message = format!(
            "the text of \\\"{key}\\\" needs {needed} values, but this call gives {values}, so it does not show in full"
        );
        assert!(report.contains(&format!("\"line\":{line},")), "{report}");
        assert!(
            report.contains(&format!("\"message\":\"{message}\"")),
            "{report}"
        );
    }
}
