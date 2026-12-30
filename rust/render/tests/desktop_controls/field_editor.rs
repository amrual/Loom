//! What the tests of the Swift editor of Linux and Windows expect of a text field, asked of the page.

use crate::{
    desktop_input::{Host, Screen},
    pointer::surface,
};
use loom_runtime::{
    controls::{
        batch::Input as Touch,
        characters::AsciiCharacters,
        input_keys::{System, code},
        keyboard::COMMAND,
        typing::{Found, InputTarget, Rows, Typed},
    },
    session::Input,
};

fn show(source: &str) -> Screen {
    Screen::open(source, surface(300., 400.))
}

/// A frame of the window: after its step the host lets the field follow the document.
fn frame(screen: &mut Screen) {
    screen.frame();
    screen.page.follow_field_text(&AsciiCharacters).unwrap();
}

/// A key, a paste or a composition with the character rules of the engine, as a host gives them: the
/// rules of the harness don't know line breaks.
fn send(screen: &mut Screen, input: Typed<'_>) {
    screen
        .page
        .type_into(
            input,
            &AsciiCharacters,
            &Rows::default(),
            System::Linux,
            screen.surface,
            &mut Host,
        )
        .unwrap();
    screen.hear();
}

fn focus(screen: &mut Screen, id: &str, found: Found) {
    screen.typed(Typed::Find(InputTarget::Name(id), found));
}

fn note(options: &str, text: &str, kind: &str) -> Screen {
    let mut screen = show(&format!(
        r#"state note = "{text}"
        VStack {{ {kind}("Note", text: $note){options}.id("note").fillWidth() }}"#
    ));
    focus(&mut screen, "note", Found::Caret);
    screen
}

fn text(screen: &mut Screen) -> String {
    screen
        .page
        .field_edit()
        .expect("a field has the keys")
        .text()
        .to_owned()
}

fn marked(screen: &mut Screen) -> Option<(usize, usize)> {
    let marked = screen
        .page
        .field_edit()
        .expect("a field has the keys")
        .marked();
    marked.map(|range| (range.start, range.end))
}

fn selected(screen: &mut Screen) -> (usize, usize) {
    let selection = screen
        .page
        .field_edit()
        .expect("a field has the keys")
        .selection();
    (selection.start, selection.end)
}

fn value(screen: &Screen, name: &str) -> String {
    screen
        .page
        .session()
        .values()
        .text(screen.value(name))
        .unwrap()
}

fn key(screen: &mut Screen, name: &str, flags: u32) {
    screen.typed(Typed::Key {
        code: code(name).unwrap_or(0),
        letter: (name.len() == 1).then_some(name),
        flags,
    });
}

fn compose(screen: &mut Screen, draft: &str) {
    let length = draft.encode_utf16().count();
    screen.typed(Typed::Marked {
        text: draft,
        start: length,
        end: length,
    });
}

#[test]
fn a_field_without_a_binding_keeps_typed_text() {
    let mut screen = show(r#"VStack { TextField("Name").id("name") }"#);
    focus(&mut screen, "name", Found::Caret);
    screen.enter("ab");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "ab");
}

#[test]
fn lines_pasted_into_a_one_line_field_keep_a_space_between_them() {
    for (limit, expected) in [
        ("", "one two three"),
        (".lineLimit(4)", "one\ntwo\n\nthree\n"),
    ] {
        let mut screen = note(limit, "", "TextField");
        send(&mut screen, Typed::Paste("one\r\ntwo\n\nthree\n"));
        assert_eq!(text(&mut screen), expected, "{limit}");
        focus(&mut screen, "note", Found::All);
        send(&mut screen, Typed::Paste("one\r\ntwo\n\nthree\n"));
        assert_eq!(text(&mut screen), expected, "{limit}");
    }
}

#[test]
fn pasting_only_line_breaks_leaves_a_one_line_field_as_it_is() {
    for (kind, options) in [
        ("TextField", ""),
        ("TextField", r#".allow("[a-z ]")"#),
        ("SearchField", ""),
    ] {
        let name = format!("{kind}{options}");
        let mut screen = note(options, "hello world", kind);
        screen.enter("s");
        key(&mut screen, "z", COMMAND);
        screen.typed(Typed::Select([6, 11]));
        for breaks in ["\n", "\r\n", "\n\n", "\u{2028}"] {
            screen.typed(Typed::Paste(breaks));
            screen.enter(breaks);
            assert_eq!(text(&mut screen), "hello world", "{name}");
            assert_eq!(selected(&mut screen), (6, 11), "{name}");
            assert!(screen.page.field_edit().unwrap().can_redo(), "{name}");
        }
        compose(&mut screen, "ni");
        screen.typed(Typed::Paste("\r\n"));
        screen.enter("\r\n");
        assert_eq!(text(&mut screen), "hello ni", "{name}");
        assert_eq!(marked(&mut screen), Some((6, 8)), "{name}");
    }
}

#[test]
fn an_equivalent_spelling_from_the_keyboard_reaches_the_document_once() {
    let mut screen = show(
        r#"state name = "e\u{301}"
        VStack { TextField("Name", text: $name).id("name").onChange { emit("typed", newValue) } }"#,
    );
    for _ in 0..2 {
        focus(&mut screen, "name", Found::All);
        screen.enter("\u{e9}");
    }
    frame(&mut screen);
    assert_eq!(
        value(&screen, "name").encode_utf16().collect::<Vec<_>>(),
        [0xe9]
    );
    assert_eq!(screen.take(), ["typed \u{e9}"]);
}

#[test]
fn text_that_the_allow_pattern_does_not_match_is_refused() {
    let mut screen = note(r#".allow("[0-9.,]")"#, "", "TextField");
    screen.enter("12");
    screen.typed(Typed::Select([0, 2]));
    screen.enter("abc");
    screen.typed(Typed::Paste("abc"));
    compose(&mut screen, "abc");
    screen.typed(Typed::Unmark);
    assert_eq!(text(&mut screen), "12");
    assert_eq!(selected(&mut screen), (0, 2));
    assert_eq!(value(&screen, "note"), "12");
}

#[test]
fn drafts_keep_the_allow_pattern_and_the_limit_until_they_are_committed() {
    let cases: [(&str, &[(&str, &[&str])], &[&str]); 4] = [
        (
            "",
            &[("x", &["12x"]), ("xy", &["12x", "12xy"])],
            &["12x", "12xy"],
        ),
        (r#".allow("[0-9]")"#, &[("x", &[]), ("xy", &[])], &[]),
        (r#".allow("[a-z]")"#, &[("x", &[]), ("xy", &[])], &["12xy"]),
        (
            ".limit(3)",
            &[
                ("a", &["12a"]),
                ("abc", &["12a"]),
                ("b", &["12a", "12b"]),
                ("cde", &["12a", "12b"]),
            ],
            &["12a", "12b", "12c"],
        ),
    ];
    for (modifier, drafts, committed) in cases {
        let mut screen = show(&format!(
            r#"state amount = "12"
            VStack {{ TextField("Amount", text: $amount).id("amount"){modifier}.onChange {{ emit("changed", amount) }} }}"#
        ));
        focus(&mut screen, "amount", Found::Caret);
        let mut heard = Vec::new();
        let expect = |expected: &[&str]| {
            expected
                .iter()
                .map(|text| format!("changed {text}"))
                .collect::<Vec<_>>()
        };
        for (draft, expected) in drafts {
            compose(&mut screen, draft);
            frame(&mut screen);
            heard.extend(screen.take());
            assert_eq!(heard, expect(expected), "{modifier} {draft}");
        }
        screen.typed(Typed::Unmark);
        frame(&mut screen);
        heard.extend(screen.take());
        assert_eq!(heard, expect(committed), "{modifier}");
    }
}

#[test]
fn a_bound_field_shows_a_value_that_its_action_restored() {
    let mut screen = show(
        r#"state code = ""
        VStack { TextField("Code", text: $code).id("code").onChange { if code == "1234" { code = "123" } } }"#,
    );
    focus(&mut screen, "code", Found::Caret);
    screen.enter("123");
    screen.enter("4");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "123");
}

#[test]
fn a_composition_outlives_frames_in_a_field_that_formats_its_text() {
    let mut screen = show(
        r#"state name = ""
        VStack { TextField("Name", text: $name).id("name").onChange { name = replace(newValue, " ", "") } }"#,
    );
    focus(&mut screen, "name", Found::Caret);
    for draft in ["ni", "ni h", "ni hao"] {
        compose(&mut screen, draft);
        frame(&mut screen);
        assert_eq!(text(&mut screen), draft);
        assert_eq!(marked(&mut screen), Some((0, draft.len())));
    }
    screen.enter("你 好");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "你好");
    assert_eq!(marked(&mut screen), None);
}

#[test]
fn selecting_everything_finishes_a_composition() {
    for (how, forward) in [
        ("tab", Some(true)),
        ("shift tab", Some(false)),
        ("focus", None),
    ] {
        let mut screen = note("", "", "TextField");
        screen.enter("hello");
        compose(&mut screen, "ni");
        assert_eq!(marked(&mut screen), Some((5, 7)), "{how}");
        match forward {
            // The window ends a composition before it moves the keys.
            Some(forward) => {
                screen.typed(Typed::Unmark);
                screen.traverse(forward);
            }
            None => focus(&mut screen, "note", Found::All),
        }
        frame(&mut screen);
        assert_eq!(marked(&mut screen), None, "{how}");
        assert_eq!(selected(&mut screen), (0, 7), "{how}");
        assert_eq!(value(&screen, "note"), "helloni", "{how}");
        screen.enter("x");
        assert_eq!(text(&mut screen), "x", "{how}");
    }
}

#[test]
fn a_replacement_of_the_whole_text_works_also_when_the_filter_refused_the_composition() {
    for replacement in ["99", ""] {
        let mut screen = note(r#".allow("[0-9]")"#, "12", "TextField");
        compose(&mut screen, "ni");
        assert_eq!(marked(&mut screen), Some((2, 4)));
        // A screen reader's new value reaches the page as a replacement of everything.
        let length = screen.page.field_edit().unwrap().length();
        screen.typed(Typed::Replace {
            range: [0, length],
            text: replacement,
            marked: None,
        });
        frame(&mut screen);
        assert_eq!(text(&mut screen), replacement);
        assert_eq!(marked(&mut screen), None);
        assert_eq!(value(&screen, "note"), replacement);
    }
}

#[test]
fn a_press_beside_a_field_focuses_it() {
    let mut screen = Screen::open(
        r#"VStack(spacing: 0) {
            HStack(spacing: 0) { Rect().frame(width: 50, height: 40); TextField("Name").id("name").frame(width: 150, height: 40) }
            HStack(spacing: 0) { Rect().frame(width: 50, height: 40); TextField("Off").id("off").disabled(true).frame(width: 150, height: 40) }
            Rect().frame(width: 200, height: 40).onTap { emit("tap") }
        }"#,
        surface(200., 120.),
    );
    screen.tap(20., 20.);
    let session = screen.page.focused_identity();
    assert!(session.is_some());
    screen.tap(20., 20.);
    assert_eq!(screen.page.focused_identity(), session);
    screen.tap(20., 60.);
    assert!(!screen.edits());
    screen.tap(20., 20.);
    assert!(screen.edits());
    screen.input(&[Touch::Focus(None)]);
    screen.tap(20., 100.);
    assert!(!screen.edits());
    assert_eq!(screen.take(), ["tap"]);
}

#[test]
fn a_value_replaced_by_the_host_keeps_its_spelling_and_takes_the_new_caret() {
    let mut screen = show(r#"VStack { TextField("Name").id("name") }"#);
    focus(&mut screen, "name", Found::Caret);
    for (given, caret) in [("\u{e9}X", 1), ("e\u{301}X", 2)] {
        // A host that gives a focused field another value replaces all of its text.
        let length = screen.page.field_edit().unwrap().length();
        screen.typed(Typed::Replace {
            range: [0, length],
            text: given,
            marked: None,
        });
        frame(&mut screen);
        screen.typed(Typed::Select([caret, caret]));
    }
    screen.enter("!");
    assert_eq!(
        text(&mut screen).encode_utf16().collect::<Vec<_>>(),
        "e\u{301}!X".encode_utf16().collect::<Vec<_>>()
    );
}

#[test]
fn return_in_a_secret_field_is_given_to_the_host_with_the_text_still_there() {
    let mut screen =
        show(r#"VStack { TextField("Password").secretField("password").id("password") }"#);
    focus(&mut screen, "password", Found::Caret);
    screen.enter("hunter");
    let enter = Typed::Key {
        code: code("enter").unwrap_or(0),
        letter: None,
        flags: 0,
    };
    assert!(screen.outcome(enter).returned);
    assert_eq!(text(&mut screen), "hunter");
}

#[test]
fn tab_passes_fields_that_are_hidden_or_opted_out_and_a_press_of_the_document_may_still_focus_them()
{
    let mut screen = show(
        r#"state hidden = true
        state include = false
        VStack {
            TextField("First").id("first")
            VStack { TextField("Middle").id("middle") }.hidden(hidden)
            VStack { TextField("Last").id("last") }.focusable(include)
        }"#,
    );
    focus(&mut screen, "middle", Found::Caret);
    assert!(!screen.edits(), "a hidden field takes no keys");
    focus(&mut screen, "first", Found::Caret);
    screen.traverse(true);
    let first = screen.page.focused_identity();
    screen.enter("a");
    assert_eq!(text(&mut screen), "a", "the only stop is the first field");
    focus(&mut screen, "last", Found::Caret);
    assert!(screen.edits() && screen.page.focused_identity() != first);
    screen.traverse(false);
    assert_eq!(screen.page.focused_identity(), first);
    screen.set("hidden", Input::Bool(false));
    frame(&mut screen);
    focus(&mut screen, "middle", Found::Caret);
    assert!(screen.edits());
    screen.set("hidden", Input::Bool(true));
    frame(&mut screen);
    assert!(!screen.edits(), "the keys leave a field that is hidden");
}

#[test]
fn the_focused_field_is_named_by_the_nearest_id_and_cleared_on_blur() {
    let mut screen = show(
        r#"state query = ""
        state shown = true
        on check() { emit("current", focusedField) }
        VStack {
            SearchField("Search", text: $query).id("search").onFocus { emit("focus", focused, focusedField) }
            if shown { VStack { TextField("Name") }.id("group") }
            TextField("Password").secretField("password")
        }"#,
    );
    let mut heard = Vec::new();
    let check = |screen: &mut Screen, heard: &mut Vec<String>| {
        screen.send("check", &[]);
        frame(screen);
        heard.extend(screen.take());
    };
    focus(&mut screen, "search", Found::Caret);
    focus(&mut screen, "search", Found::Caret);
    frame(&mut screen);
    screen.traverse(true);
    check(&mut screen, &mut heard);
    screen.traverse(true);
    assert!(screen.edits());
    check(&mut screen, &mut heard);
    screen.traverse(false);
    check(&mut screen, &mut heard);
    screen.input(&[Touch::Focus(None)]);
    check(&mut screen, &mut heard);
    assert_eq!(
        heard,
        [
            "focus true search",
            "focus false ",
            "current group",
            "current ",
            "current group",
            "current "
        ]
    );
}

#[test]
fn only_shift_return_adds_a_line_to_a_tall_field() {
    let mut screen = note(".lineLimit(4)", "one", "TextField");
    key(&mut screen, "enter", 0);
    assert_eq!(text(&mut screen), "one");
    key(
        &mut screen,
        "enter",
        loom_runtime::controls::keyboard::SHIFT,
    );
    assert_eq!(text(&mut screen).matches('\n').count(), 1);
}
