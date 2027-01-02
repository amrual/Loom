use super::*;
use loom_spelling::{Speller, Surroundings, SystemChecker};
use std::{ops::Range, sync::{Arc, Mutex}};

#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl SystemChecker for Heard {
    fn preferred(&self) -> Vec<String> { vec!["en-US".into()] }
    fn supported(&self) -> Vec<String> { vec!["en-US".into()] }
    fn mistakes(&self, _: &[String], words: &[String]) -> Option<Vec<bool>> {
        self.0.lock().unwrap().extend_from_slice(words);
        Some(words.iter().map(|word| ["wrold", "teh"].contains(&word.as_str())).collect())
    }
    fn suggestions(&self, _: &str, _: &str, _: usize) -> Vec<String> { Vec::new() }
    fn learn(&self, _: &str, _: &str) -> bool { false }
}

struct Typing {
    page: u64,
    speller: u64,
    revision: usize,
}

impl Typing {
    fn new(source: &str, speller: u64) -> Self {
        install_field_host();
        let page = hosted(source);
        let handle = find::<PageHandle>(page).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        let mut surface = live.surface;
        surface.viewport = loom_runtime::layout::box_model::Size { width: 400., height: 560. };
        surface.renders_frames = true;
        perform(live, surface, &[], &[], Output::Advance).unwrap();
        drop(guard);
        Self { page, speller, revision: 0 }
    }

    fn with_dictionary(source: &str) -> Self {
        let speller = crate::spelling::given(b"SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n", b"3\nhello\nworld/S\nthe\n").id;
        Self::new(source, speller)
    }

    fn heard_by_a_system(source: &str) -> (Self, Arc<Heard>) {
        let heard = Arc::new(Heard::default());
        let nowhere = std::env::temp_dir().join("loom-no-dictionaries");
        let folders = ["DICPATH", "XDG_DATA_HOME", "XDG_DATA_DIRS", "LOCALAPPDATA"].map(|name| (name, nowhere.clone().into_os_string()));
        let surroundings = Surroundings::new(folders.into_iter().chain([("LANG", "en_US.UTF-8".into())]), nowhere);
        let speller = crate::keep(|_| 0, || Some(Speller::new(surroundings, Some(heard.clone())))).id;
        (Self::new(source, speller), heard)
    }

    fn frame(&mut self) {
        self.revision = crate::spell_page(self.page, self.speller, self.revision, true).unwrap().revision;
    }

    fn send(&mut self, input: Typed<'_>) {
        type_field(self.page, input);
        self.frame();
    }

    fn write(&mut self, text: &str) {
        for letter in text.chars() {
            self.send(Typed::Text(&letter.to_string()));
        }
    }

    fn focus(&mut self, field: usize) {
        self.send(Typed::Focus(Some(field), None));
    }

    fn key(&mut self, code: u16) {
        self.send(Typed::Key { code, letter: None, flags: 0 });
    }

    fn accept(&mut self, word: &str) {
        let letters: Vec<_> = word.encode_utf16().collect();
        self.revision = crate::spelling::accept(self.speller, &letters, false).unwrap();
        self.frame();
    }

    fn identity(&self, name: &str) -> loom_runtime::identity::InstanceId {
        crate::with_page_snapshot(self.page, |s| {
            let at = s.layout.unique_instance(s.session, name, None).unwrap()[0].unwrap();
            s.session.instances()[at as usize].identity
        })
        .unwrap()
    }

    fn marks(&self, name: &str) -> Vec<Range<usize>> {
        let identity = self.identity(name);
        crate::with_page_snapshot(self.page, |s| {
            let at = s.layout.mounted_instance(identity)?;
            Some(s.layout.misspelled(s.layout.element(at as usize)?).map_or_else(Vec::new, |field| field.marks.clone()))
        })
        .flatten()
        .unwrap()
    }

    fn is_left(&self, name: &str) -> bool {
        let identity = self.identity(name);
        let handle = find::<PageHandle>(self.page).unwrap();
        let mut guard = handle.lock().unwrap();
        let request = [Input::Text("spelling"), Input::Int(identity.0 as i64)];
        let answer = crate::page::queries::answer(self.page, guard.as_mut().unwrap(), &request, &mut crate::page::Reason::Unavailable).unwrap();
        answer[12] == 1
    }

    fn tracks_no_field(&self) -> bool {
        find::<PageHandle>(self.page).unwrap().lock().unwrap().as_ref().unwrap().spelling.is_empty()
    }

    fn edit(&self) -> (String, Option<Range<usize>>) {
        crate::with_page_snapshot(self.page, |s| {
            let edit = &s.layout.focused_field().unwrap().1.edit;
            (edit.text().to_owned(), edit.marked())
        })
        .unwrap()
    }

    fn free(self) {
        assert!(crate::free(self.speller));
        assert!(crate::free(self.page));
    }
}

fn one_of_two(modifiers: &str) -> String {
    format!("state text = \"\"\nVStack {{ TextField(\"Message\", text: $text).id(\"name\"){modifiers}.frame(width: 400, height: 90); TextField(\"Other\").id(\"other\") }}")
}

#[test]
fn a_secret_field_of_several_lines_never_reaches_the_checker() {
    let in_a_stack = |arguments: &str, modifier: &str| {
        format!("state text = \"\"\nVStack {{ TextField(\"Message\"{arguments}).id(\"name\"){modifier}.lineLimit(5).frame(width: 400, height: 90) }}")
    };
    let alone = "state text = \"\"\nTextField(\"Message\", text: $text).id(\"name\").lineLimit(5).secure().frame(width: 400, height: 90)";
    for (source, typed, is_bound, reached) in [
        (alone.to_owned(), "wrold ", true, false),
        (in_a_stack(", text: $text", ""), "wrold teh ", true, true),
        (in_a_stack(", text: $text", ".secure()"), "wrold teh ", true, false),
        (in_a_stack("", ".secretField(\"pin\")"), "wrold teh ", false, false),
    ] {
        let (mut typing, heard) = Typing::heard_by_a_system(&source);
        typing.focus(0);
        typing.write(typed);
        if is_bound {
            let value = crate::with_page_snapshot(typing.page, |s| s.session.values().text(s.session.state()[0]).unwrap().to_string());
            assert_eq!(value.as_deref(), Some(typed), "{source}");
        }
        typing.key(115);
        assert_eq!(!heard.0.lock().unwrap().is_empty(), reached, "{source}");
        assert_eq!(typing.marks("name"), if reached { vec![0..5, 6..9] } else { vec![] }, "{source}");
        assert_eq!(typing.tracks_no_field(), !reached, "{source}");
        typing.free();
    }
}

#[test]
fn only_a_field_of_several_lines_is_checked_and_offers_corrections() {
    for (modifiers, is_checked) in [("", false), (".lineLimit(1)", false), (".lineLimit(5)", true)] {
        let (mut typing, heard) = Typing::heard_by_a_system(&one_of_two(modifiers));
        typing.focus(0);
        typing.write("wrold ");
        assert_eq!(typing.marks("name"), if is_checked { vec![0..5] } else { vec![] }, "{modifiers}");
        assert_eq!(!heard.0.lock().unwrap().is_empty(), is_checked, "{modifiers}");
        let word = crate::page::spelling::check(typing.page, typing.speller, typing.revision, true, true, Some(2)).unwrap().word.id;
        assert_eq!(word != 0, is_checked, "{modifiers}");
        if word != 0 {
            assert!(crate::free(word));
        }
        typing.free();
    }
}

#[test]
fn deleting_checks_at_once() {
    let mut typing = Typing::with_dictionary(&one_of_two(".lineLimit(5)"));
    typing.focus(0);
    typing.write("worlds hello");
    typing.send(Typed::Select([6, 6]));
    typing.key(51);
    typing.key(51);
    assert_eq!(typing.edit().0, "worl hello");
    assert_eq!(typing.marks("name"), [0..4]);
    typing.free();
}

#[test]
fn a_change_of_the_dictionary_waits_for_the_composed_text_to_be_cleared() {
    let mut typing = Typing::with_dictionary(&one_of_two(".lineLimit(5)"));
    typing.focus(0);
    typing.write("teh wrold ");
    typing.send(Typed::Marked { text: "ni", start: 2, end: 2 });
    typing.accept("teh");
    assert_eq!(typing.marks("name"), [0..3, 4..9]);
    typing.send(Typed::Marked { text: "", start: 0, end: 0 });
    typing.send(Typed::Unmark);
    assert_eq!(typing.edit(), ("teh wrold ".to_owned(), None));
    assert_eq!(typing.marks("name"), [4..9]);
    typing.free();
}

#[test]
fn marks_stay_when_a_field_loses_the_focus_and_comes_back() {
    let mut typing = Typing::with_dictionary(&one_of_two(".lineLimit(5)"));
    typing.focus(0);
    typing.write("hello wrold");
    typing.focus(1);
    assert!(typing.is_left("name"));
    assert_eq!(typing.marks("name"), [6..11]);
    typing.focus(0);
    assert!(!typing.is_left("name"));
    assert_eq!(typing.marks("name"), [6..11]);
    typing.free();
}

#[test]
fn marks_stay_in_every_field_that_lost_the_focus() {
    let names = ["one", "two", "three"];
    let fields = names.map(|name| format!("TextField(\"Message\", text: ${name}).id(\"{name}\").lineLimit(5).frame(width: 400, height: 60)")).join("; ");
    let mut typing = Typing::with_dictionary(&format!("state one = \"\"\nstate two = \"\"\nstate three = \"\"\nVStack {{ {fields} }}"));
    for _ in 0..2 {
        for field in 0..names.len() {
            typing.focus(field);
            typing.write("wrold ");
        }
    }
    for name in names {
        assert_eq!(typing.marks(name), [0..5, 6..11], "{name}");
    }
    typing.free();
}
