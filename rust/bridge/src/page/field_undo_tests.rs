use super::*;
use loom_runtime::controls::keyboard::{COMMAND, OPTION, SHIFT};

/// The key that works by words.
const WORD: u32 = if cfg!(target_os = "macos") { OPTION } else { COMMAND };

fn page(source: &str) -> u64 {
    install_field_host();
    let id = open(source);
    type_field(id, Typed::Focus(Some(0), None));
    id
}

fn shown(id: u64) -> (String, std::ops::Range<usize>, String) {
    crate::with_page_snapshot(id, |s| {
        let edit = &s.layout.focused_field().unwrap().1.edit;
        (
            edit.text().to_owned(),
            edit.selection(),
            edit.selected().to_owned(),
        )
    })
    .unwrap()
}

fn key(id: u64, code: u16, letter: Option<&str>, flags: u32) {
    type_field(
        id,
        Typed::Key {
            code,
            letter,
            flags,
        },
    );
}

fn undo(id: u64) -> String {
    key(id, 6, Some("z"), COMMAND);
    shown(id).0
}

#[test]
fn a_word_goes_with_the_space_behind_it_on_windows_only() {
    let id = page(
        "state note = \"one two three\"\nSearchField(\"Note\", text: $note).frame(width: 200)",
    );
    let is_windows = cfg!(windows);
    if cfg!(target_os = "macos") {
        type_field(id, Typed::Select([0, 0]));
        key(id, 124, None, COMMAND);
        assert_eq!(shown(id).1.end, 13);
    }
    type_field(id, Typed::Select([0, 0]));
    key(id, 124, None, WORD);
    let start = if is_windows { 4 } else { 3 };
    assert_eq!(shown(id).1, start..start);
    key(id, 124, None, WORD | SHIFT);
    assert_eq!(shown(id).2, if is_windows { "two " } else { " two" });
    key(id, 123, None, WORD | SHIFT);
    assert_eq!(shown(id).1, start..4);
    type_field(id, Typed::Select([0, 0]));
    key(id, 117, None, WORD);
    assert_eq!(
        shown(id).0,
        if is_windows {
            "two three"
        } else {
            " two three"
        }
    );
    assert_eq!(undo(id), "one two three");
    assert!(crate::free(id));
}

#[test]
fn the_edit_menu_offers_what_can_be_done_with_the_selection() {
    let id = page("state note = \"one two\"\nTextField(\"Note\", text: $note).frame(width: 200)");
    let offered = || ask_editor(id, "menu").unwrap();
    type_field(id, Typed::Select([0, 3]));
    assert_eq!(offered(), [0, 0, 1, 1, 1, 1, 1]);
    type_field(id, Typed::Select([3, 3]));
    assert_eq!(offered(), [0, 0, 0, 0, 1, 0, 1]);
    assert!(crate::free(id));
}
