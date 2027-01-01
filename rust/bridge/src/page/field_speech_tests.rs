use super::*;
use loom_runtime::{controls::field_speech::FieldSpeech, model::SlotId, session::Event};
use loom_text_tools::Position;

struct Heard {
    value: String,
    selects: bool,
    speech: Option<FieldSpeech>,
    identity: i64,
}

fn heard(id: u64, name: &str) -> Heard {
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    let live = guard.as_mut().unwrap();
    let nodes = live
        .page
        .spoken_nodes(&crate::page::Spoken(true, None, None, None, false))
        .unwrap();
    let shown = live.page.snapshot().unwrap();
    let at = shown
        .layout
        .unique_instance(shown.session, name, None)
        .unwrap()[0]
        .unwrap();
    let node = nodes
        .iter()
        .find(|node| node.instance == at && node.role != loom_runtime::access::Role::ScrollBar)
        .unwrap();
    let speech = field_speech(&shown, node);
    Heard {
        value: node.value.clone().unwrap_or_default(),
        selects: loom_runtime::access::spoken_field(shown.session, shown.layout, node)
            .unwrap()
            .is_some(),
        speech,
        identity: shown.session.instances()[at as usize].identity.0 as i64,
    }
}

fn read_aloud(id: u64) {
    let answer = crate::page::accessibility_in(
        id,
        false,
        Frame {
            x: 0.,
            y: 0.,
            width: 200.,
            height: 100.,
        },
        &[],
    );
    assert_eq!(answer.state, crate::DONE);
    assert!(crate::free(answer.id));
}

fn offers_selection(id: u64, name: &str) -> bool {
    let identity = heard(id, name).identity;
    let area = Frame { x: 0., y: 0., width: 200., height: 100. };
    let answer = crate::page::accessibility_in(id, false, area, &[]);
    let bytes = find::<Vec<u8>>(answer.id).unwrap();
    assert!(crate::free(answer.id));
    let end = 12 + u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let flags = packet(&bytes[12..end], |root| {
        list(root)?.iter().find_map(|&row| {
            let row = list(row)?;
            (integer::<i64>(row[0])? == identity).then(|| integer::<u32>(row[3]))?
        })
    })
    .unwrap();
    assert!(flags & 1 << 17 != 0 && bytes.len() > end);
    flags & 1 << 13 != 0
}

fn select(id: u64, name: &str, choice: &str) -> bool {
    use Input::{Bool, Int, Null, Text};
    let identity = heard(id, name).identity;
    let data = written(&[
        Int(identity),
        Bool(false),
        Int(8),
        Null,
        Text(choice),
        Int(0),
        Int(0),
        Int(200),
        Int(100),
        Int(0),
    ]);
    let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
    let answer = accessibility_action(
        id,
        revision,
        0,
        14,
        Some(&[b"LPI1", data.as_slice()].concat()),
    );
    answer.state == crate::DONE && crate::free(answer.id)
}

fn selection(id: u64) -> (usize, usize, Option<std::ops::Range<usize>>) {
    crate::with_page_snapshot(id, |s| {
        let edit = &s.layout.focused_field().unwrap().1.edit;
        (edit.anchor(), edit.caret(), edit.marked())
    })
    .unwrap()
}

fn set(id: u64, slot: u32, value: Input<'_>) {
    let handle = find::<PageHandle>(id).unwrap();
    let mut guard = handle.lock().unwrap();
    let live = guard.as_mut().unwrap();
    perform(
        live,
        live.surface,
        &[Event::Set(SlotId(slot), value)],
        &[],
        Output::Advance,
    )
    .unwrap();
}

fn characters(speech: &FieldSpeech) -> Vec<Vec<u8>> {
    speech
        .runs
        .runs()
        .map(|run| run.characters.to_vec())
        .collect()
}

fn joined(speech: &FieldSpeech, text: &str) -> String {
    speech.runs.runs().map(|run| &text[run.bytes]).collect()
}

fn page(source: &str) -> u64 {
    install_field_host();
    open(source)
}

#[test]
fn only_the_focused_field_tells_its_caret() {
    let id = page(
        "state note = \"one 👍🏽\"\nTextField(\"Note\", text: $note).id(\"note\").frame(width: 200)",
    );
    let calm = heard(id, "note");
    assert!(calm.selects);
    let calm = calm.speech.unwrap();
    assert_eq!(characters(&calm), [vec![1, 1, 1, 1, 8]]);
    assert!(calm.selection.is_none() && calm.lines.is_empty());
    assert!(select(id, "note", "0 5 0 1"));
    assert_eq!(selection(id), (8, 1, None));
    let told = heard(id, "note").speech.unwrap().selection.unwrap();
    assert_eq!(
        (told.anchor, told.caret),
        (
            Position {
                run: 0,
                character: 5
            },
            Position {
                run: 0,
                character: 1
            }
        )
    );
    assert!(crate::free(id));
}

#[test]
fn an_empty_field_has_one_empty_run() {
    let id =
        page("state note = \"\"\nTextField(\"Note\", text: $note).id(\"note\").frame(width: 200)");
    assert_eq!(
        characters(&heard(id, "note").speech.unwrap()),
        [Vec::<u8>::new()]
    );
    assert!(select(id, "note", "0 0 0 0"));
    assert_eq!(
        heard(id, "note").speech.unwrap().selection.unwrap().caret,
        Position {
            run: 0,
            character: 0
        }
    );
    assert!(crate::free(id));
}

#[test]
fn the_text_of_every_field_is_its_value() {
    install_field_host();
    let id = hosted(
        "state note = \"one two\"
        VStack {
            TextField(\"Note\", text: $note).id(\"note\")
            SearchField(\"Find\", text: $note).id(\"find\")
            TokenField(\"To\", text: $note, tokens: [[\"id\": 1, \"title\": \"Ann\"]]).id(\"to\")
        }",
    );
    for name in ["note", "find", "to"] {
        for _ in 0..2 {
            let told = heard(id, name);
            let speech = told.speech.unwrap();
            assert_eq!(joined(&speech, &told.value), told.value, "{name}");
            assert_eq!(
                speech.runs.runs().map(|run| run.bytes.len()).sum::<usize>(),
                told.value.len(),
                "{name}"
            );
            assert!(select(id, name, "0 1 0 3"), "{name}");
            assert_eq!(selection(id), (1, 3, None), "{name}");
        }
    }
    assert!(crate::free(id));
}

#[test]
fn a_secure_or_secret_field_gives_no_text() {
    let id = page(
        "state word = \"hunter2\"
        VStack {
            TextField(\"Secure\", text: $word).secure().id(\"secure\")
            TextField(\"Secret\").secretField(\"password\").id(\"secret\")
            SearchField(\"Search\", text: $word).secure().id(\"search\")
            TokenField(\"Token\", text: $word, tokens: []).secure().id(\"token\")
            CodeField(count: 7, code: $word).accessibilityLabel(\"Code\")
            TextField(\"Open\", text: $word).id(\"open\")
        }",
    );
    for name in ["secure", "secret", "search", "token"] {
        for _ in 0..2 {
            let told = heard(id, name);
            assert!(told.speech.is_none(), "{name}");
            assert!(!select(id, name, "0 0 0 0"), "{name}");
        }
    }
    let open = heard(id, "open").speech.unwrap();
    assert_eq!(joined(&open, "hunter2"), "hunter2");
    assert!(crate::free(id));
}

fn assert_secret(id: u64, step: &str) {
    let told = heard(id, "note");
    assert!(told.speech.is_none(), "{step}");
    assert_eq!(told.value, "", "{step}");
    assert!(!select(id, "note", "0 0 0 1"), "{step}");
}

#[test]
fn a_field_that_becomes_secure_while_focused_gives_no_text() {
    let id = page(
        "state hides = false\nstate word = \"hunter2\"\nTextField(\"Note\", text: $word).secure(hides).id(\"note\")",
    );
    assert!(select(id, "note", "0 1 0 3"));
    for step in ["first", "second"] {
        let told = heard(id, "note");
        assert_eq!(told.value, "hunter2", "{step}");
        assert_eq!(
            characters(&told.speech.unwrap()).concat().len(),
            7,
            "{step}"
        );
        set(id, 0, Input::Bool(true));
        assert_eq!(selection(id).0, 1, "{step}");
        assert_secret(id, step);
        set(id, 0, Input::Bool(false));
    }
    assert!(crate::free(id));
}

#[test]
fn a_field_that_gets_a_secret_name_while_focused_gives_no_text() {
    let id = page("state name = \"\"\nTextField(\"Note\").secretField(name).id(\"note\")");
    type_field(id, Typed::Focus(Some(0), None));
    type_field(id, Typed::Text("open"));
    let told = heard(id, "note");
    assert_eq!(told.value, "open");
    assert_eq!(characters(&told.speech.unwrap()).concat().len(), 4);
    for name in ["one", "two"] {
        set(id, 0, Input::Text(name));
        assert_secret(id, name);
        type_field(id, Typed::Focus(Some(0), None));
        type_field(id, Typed::Text("hunter"));
        assert_secret(id, name);
    }
    set(id, 0, Input::Text(""));
    let plain = heard(id, "note");
    assert!(!plain.value.contains("hunter"), "{}", plain.value);
    assert_eq!(joined(&plain.speech.unwrap(), &plain.value), plain.value);
    assert!(crate::free(id));
}

#[test]
fn the_selection_action_takes_runs_and_characters_and_refuses_the_rest() {
    let id = page(
        "state note = \"one two\"
        state other = \"abc\"
        state off = false
        state waiting = false
        VStack {
            TextField(\"Note\", text: $note).disabled(off).busy(waiting).id(\"note\")
            TextField(\"Other\", text: $other).id(\"other\")
        }",
    );
    assert!(select(id, "note", "0 1 0 5"));
    assert_eq!(selection(id), (1, 5, None));
    assert!(select(id, "note", "0 5 0 1"));
    assert_eq!(selection(id), (5, 1, None));
    assert!(select(id, "other", "0 2 0 2"));
    assert_eq!(
        heard(id, "other").speech.unwrap().selection.unwrap().caret,
        Position {
            run: 0,
            character: 2
        }
    );
    assert!(heard(id, "note").speech.unwrap().selection.is_none());
    let focused = || {
        crate::with_page_snapshot(id, |s| {
            s.layout.focused_field().unwrap().1.edit.text().to_owned()
        })
        .unwrap()
    };
    for refused in ["", "0 1", "9 0 0 1", "a b c d", "0 0 0 0 0"] {
        assert!(!select(id, "note", refused), "{refused}");
        assert_eq!(focused(), "abc", "{refused}");
    }
    for slot in [2, 3] {
        set(id, slot, Input::Bool(true));
        assert!(heard(id, "note").speech.is_some());
        assert!(!offers_selection(id, "note"));
        assert!(!select(id, "note", "0 0 0 1"));
        assert_eq!(focused(), "abc");
        set(id, slot, Input::Bool(false));
        assert!(offers_selection(id, "note"));
    }
    assert!(crate::free(id));
}

#[test]
fn a_selection_in_text_that_has_changed_stays_between_its_characters() {
    let id = page("state note = \"one two three\"\nTextField(\"Note\", text: $note).id(\"note\")");
    assert!(select(id, "note", "0 0 0 0"));
    read_aloud(id);
    set(id, 0, Input::Text("a👨‍👩‍👧"));
    assert!(select(id, "note", "0 4 0 13"));
    let length = "a👨‍👩‍👧".encode_utf16().count();
    assert_eq!(selection(id), (1, length, None));
    assert!(crate::free(id));
}

#[test]
fn a_selection_waits_for_the_input_method() {
    let id = page("state note = \"one\"\nTextField(\"Note\", text: $note).id(\"note\")");
    assert!(select(id, "note", "0 3 0 3"));
    type_field(
        id,
        Typed::Marked {
            text: "ni",
            start: 2,
            end: 2,
        },
    );
    assert!(!offers_selection(id, "note"));
    select(id, "note", "0 0 0 1");
    assert_eq!(selection(id), (5, 5, Some(3..5)));
    assert!(crate::free(id));
}

#[test]
fn the_runs_follow_the_text_after_typing() {
    let id = page("state note = \"ab שלום 12\"\nTextField(\"Note\", text: $note).id(\"note\")");
    assert_eq!(
        joined(&heard(id, "note").speech.unwrap(), "ab שלום 12"),
        "ab שלום 12"
    );
    assert!(select(id, "note", "0 0 0 0"));
    type_field(id, Typed::Text("x"));
    assert_eq!(
        joined(&heard(id, "note").speech.unwrap(), "xab שלום 12"),
        "xab שלום 12"
    );
    assert!(crate::free(id));
}

#[test]
fn each_word_of_a_text_without_spaces_starts_a_word_for_the_screen_reader() {
    let id = page(
        "state note = \"say 我们明天去北京\"\nTextField(\"Note\", text: $note).id(\"note\").frame(width: 200)",
    );
    for edited in [false, true] {
        if edited {
            assert!(select(id, "note", "0 11 0 11"));
        }
        let speech = heard(id, "note").speech.unwrap();
        let words: Vec<_> = speech.runs.runs().map(|run| run.words.to_vec()).collect();
        assert_eq!(words, [[0, 4, 6, 8, 9]], "{edited}");
    }
    assert!(crate::free(id));
}
