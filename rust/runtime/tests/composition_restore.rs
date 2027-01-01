#![forbid(unsafe_code)]
use loom_runtime::{
    controls::{
        characters::AsciiCharacters,
        input_keys::System,
        typing::{Rows, Typed, Typing},
    },
    identity::InstanceId,
};

const BACKWARD: Typed<'static> = Typed::Select([3, 0]);
const MARK: Typed<'static> = Typed::Replace { range: [0, 3], text: "bo", marked: Some([2, 2]) };
const EMPTY: Typed<'static> = Typed::Replace { range: [0, 2], text: "", marked: Some([0, 0]) };

fn run(text: &str, events: &[Typed<'_>]) -> (String, usize, usize) {
    let mut typing = Typing::new(InstanceId(1), text, false, 0, System::Mac);
    for event in events {
        typing.apply(&AsciiCharacters, &Rows::default(), System::Mac, *event).unwrap();
    }
    let edit = &typing.editor.edit;
    (edit.text().to_owned(), edit.anchor(), edit.caret())
}

#[test]
fn an_empty_mark_over_the_named_draft_puts_the_selected_name_back() {
    assert_eq!(run("bob", &[BACKWARD, MARK, EMPTY]), ("bob".into(), 3, 0));
}

#[test]
fn a_second_composition_cancels_the_same_way() {
    assert_eq!(run("bob", &[BACKWARD, MARK, EMPTY, MARK, EMPTY]), ("bob".into(), 3, 0));
}

#[test]
fn a_draft_without_a_selection_is_removed() {
    let mark = Typed::Replace { range: [3, 3], text: "bo", marked: Some([2, 2]) };
    let empty = Typed::Replace { range: [3, 5], text: "", marked: Some([0, 0]) };
    assert_eq!(run("bob", &[Typed::Select([3, 3]), mark, empty]), ("bob".into(), 3, 3));
}

#[test]
fn a_commit_keeps_the_composed_text() {
    assert_eq!(run("bob", &[BACKWARD, MARK, Typed::Text("bo")]), ("bo".into(), 2, 2));
}

const ESCAPE: Typed<'static> = Typed::Key { code: 53, letter: None, flags: 0 };
const AGAIN: Typed<'static> = Typed::Replace { range: [0, 3], text: "bob", marked: Some([0, 3]) };
const CHANGED: Typed<'static> = Typed::Replace { range: [0, 3], text: "rob", marked: Some([0, 3]) };

#[test]
fn escape_while_a_name_is_marked_again_leaves_the_name() {
    assert_eq!(run("bob", &[Typed::Select([3, 3]), AGAIN, ESCAPE]), ("bob".into(), 3, 3));
    assert_eq!(run("bob", &[Typed::Select([3, 3]), AGAIN, CHANGED, ESCAPE]), ("bob".into(), 3, 3));
}

#[test]
fn escape_works_the_same_the_second_time() {
    assert_eq!(run("bob", &[Typed::Select([3, 3]), AGAIN, ESCAPE, AGAIN, ESCAPE]), ("bob".into(), 3, 3));
}

#[test]
fn escape_on_a_new_draft_removes_only_the_draft() {
    let mark = Typed::Marked { text: "x", start: 1, end: 1 };
    assert_eq!(run("bob", &[Typed::Select([3, 3]), mark, ESCAPE]), ("bob".into(), 3, 3));
    assert_eq!(run("", &[mark, ESCAPE]), ("".into(), 0, 0));
}
