//! What the tests of the Swift editor of Linux and Windows expect of a text field, asked of the page.

use crate::{
    desktop_input::{Host, Screen, at},
    pointer::surface,
};
use loom_runtime::{
    controls::{
        batch::Input as Touch,
        characters::AsciiCharacters,
        input_keys::{System, code},
        keyboard::COMMAND,
        typing::{Found, InputTarget, Keeper, Press, Rows, Typed},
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
    for letter in ["a", "b"] {
        screen.enter(letter);
        frame(&mut screen);
    }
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
    let mut screen = show(
        r#"state amount = ""
        VStack { TextField("Amount", text: $amount).allow("[0-9.,]").id("amount") }"#,
    );
    focus(&mut screen, "amount", Found::Caret);
    screen.enter("12");
    screen.typed(Typed::Select([0, 2]));
    screen.enter("abc");
    screen.typed(Typed::Paste("abc"));
    compose(&mut screen, "abc");
    screen.typed(Typed::Unmark);
    assert_eq!(text(&mut screen), "12");
    assert_eq!(selected(&mut screen), (0, 2));
    assert_eq!(value(&screen, "amount"), "12");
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
    for typed in ["123", "4"] {
        screen.enter(typed);
        frame(&mut screen);
    }
    assert_eq!(text(&mut screen), "123");
}

#[test]
fn a_search_draft_follows_a_changed_bound_query() {
    let mut screen = show(r#"state query = ""
        VStack {
            SearchField("Search", text: $query).id("search")
            TextField("Other").id("other")
        }"#);
    focus(&mut screen, "search", Found::Caret);
    screen.enter("cat ");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "cat ");
    assert_eq!(value(&screen, "query"), "cat");
    focus(&mut screen, "other", Found::Caret);
    focus(&mut screen, "search", Found::Caret);
    assert_eq!(text(&mut screen), "cat ");

    screen.set("query", Input::Text(""));
    assert_eq!(value(&screen, "query"), "");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "");
    screen.set("query", Input::Text("cat"));
    frame(&mut screen);
    assert_eq!(text(&mut screen), "cat");
    focus(&mut screen, "search", Found::Caret);
    screen.enter("s");
    frame(&mut screen);

    assert_eq!(text(&mut screen), "cats");
    assert_eq!(value(&screen, "query"), "cats");
}

#[test]
fn a_search_draft_keeps_trailing_space_for_the_same_bound_query() {
    let mut screen = show(r#"state query = ""
        VStack {
            SearchField("Search", text: $query).id("search")
            TextField("Other", text: $query).id("other")
        }"#);
    focus(&mut screen, "search", Found::Caret);
    screen.enter("cat ");
    frame(&mut screen);
    assert_eq!(text(&mut screen), "cat ");
    assert_eq!(value(&screen, "query"), "cat");

    focus(&mut screen, "other", Found::Caret);
    frame(&mut screen);
    focus(&mut screen, "search", Found::Caret);
    frame(&mut screen);

    assert_eq!(text(&mut screen), "cat ");
    assert_eq!(value(&screen, "query"), "cat");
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
fn a_press_moves_the_keys_from_field_to_field_and_each_hears_it_once() {
    let mut screen = show(
        r#"state first = ""
        state last = ""
        VStack(spacing: 0) {
            TextField("First", text: $first).frame(width: 300, height: 40).onFocus { emit("first", focused) }
            TextField("Last", text: $last).frame(width: 300, height: 40).onFocus { emit("last", focused) }
        }.fillHeight()"#,
    );
    let top = screen.surface.viewport.height / 2. - 40.;
    for (y, text) in [(top + 20., "a"), (top + 60., "b"), (top + 60., "c"), (top + 20., "d")] {
        screen.tap(150., y);
        screen.typed(Typed::Text(text));
    }
    let values = ["first", "last"].map(|name| screen.page.session().values().text(screen.value(name)).unwrap().to_owned());
    assert_eq!(values, ["ad", "bc"]);
    assert_eq!(screen.take(), ["first true", "first false", "last true", "last false", "first true"]);
}

#[test]
fn a_field_under_selectable_text_takes_the_press() {
    for (field, focuses) in [(r#"SearchField("Find")"#, true), (r#"TextField("Name")"#, true), (r#"SearchField("Find").disabled(true)"#, false)] {
        let mut screen = Screen::open(
            &format!(r#"ZStack {{ Rect().frame(width: 200, height: 100).onTap {{ emit("behind") }}; {field}.id("field").frame(width: 200, height: 100); Text("Readable text").selectable() }}"#),
            surface(200., 100.),
        );
        for clicks in 1..=2 {
            screen.down_again(100., 50., clicks);
            if let Some((found, false)) = screen.page.search_press(at(100., 50.), 1.).unwrap() {
                screen.typed(Typed::Find(InputTarget::Mounted(found), Found::Caret));
            } else if !screen.page.declines_focus_at(at(100., 50.)).unwrap() {
                screen.typed(Typed::Focus(None, Some(Press { point: at(100., 50.), clicks: clicks.into(), extends: false })));
            }
            screen.up(100., 50.);
        }
        assert_eq!(screen.page.focused_identity().is_some(), focuses, "{field}");
        assert_eq!(screen.take(), Vec::<String>::new(), "{field}");
    }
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
    let field = screen.page.named_instance("password").unwrap();
    assert_eq!(screen.page.secret_name(field as usize).as_deref(), Some("password"));
}

#[test]
fn a_press_that_leaves_a_composing_field_tells_the_host_its_text_once() {
    let mut screen = show(r#"VStack(spacing: 0) { TextField("Note").limit(3).id("note"); Text("Next").id("next") }"#);
    focus(&mut screen, "note", Found::Caret);
    let next = screen.area("next");
    let point = at(next.x + 5., next.y + 5.);
    let inputs = [
        Typed::Marked { text: "abcdef", start: 6, end: 6 },
        Typed::Focus(None, Some(Press { point, clicks: 1, extends: false })),
    ];
    let mut heard = Vec::new();
    for input in inputs {
        if let Some((Keeper::Name(name), text)) = screen.outcome(input).stored {
            heard.push(format!("{name} {text}"));
        }
    }
    frame(&mut screen);
    assert_eq!(heard, ["note abc"]);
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
        state locked = false
        on check() { emit("current", focusedField) }
        VStack {
            SearchField("Search", text: $query).id("search").disabled(locked).onFocus { emit("focus", focused, focusedField) }
            if shown { VStack { TextField("Name") }.id("group") }
            TextField("Password").secretField("password")
            Text("[" + focusedField + "]").id("shown")
        }"#,
    );
    let label = |screen: &Screen| {
        let instance = screen.page.named_instance("shown").unwrap();
        let snapshot = screen.page.snapshot().unwrap();
        snapshot.layout.content(snapshot.session, instance).unwrap().0
    };
    let mut heard = Vec::new();
    let check = |screen: &mut Screen, heard: &mut Vec<String>| {
        screen.send("check", &[]);
        frame(screen);
        heard.extend(screen.take());
    };
    focus(&mut screen, "search", Found::Caret);
    focus(&mut screen, "search", Found::Caret);
    frame(&mut screen);
    assert_eq!(label(&screen), "[search]");
    screen.traverse(true);
    check(&mut screen, &mut heard);
    screen.traverse(true);
    assert!(screen.edits());
    check(&mut screen, &mut heard);
    screen.traverse(false);
    check(&mut screen, &mut heard);
    key(&mut screen, "escape", 0);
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
    heard.clear();
    focus(&mut screen, "search", Found::Caret);
    screen.set("locked", Input::Bool(true));
    frame(&mut screen);
    screen.traverse(true);
    check(&mut screen, &mut heard);
    screen.set("shown", Input::Bool(false));
    frame(&mut screen);
    frame(&mut screen);
    assert_eq!(label(&screen), "[]");
    check(&mut screen, &mut heard);
    assert_eq!(heard, ["focus true search", "focus false ", "current group", "current "]);
}

#[test]
fn the_menu_of_every_kind_of_text_field_is_in_the_language_of_the_app() {
    use loom_runtime::{controls::field::TextEdit, environment::Environment, model::Trust, page::Page};
    let words = [("VoiceOver.Common.Undo", "Отменить"), ("VoiceOver.Common.Redo", "Повторить"), ("uRl-iY-unG.title", "Вырезать"),
        ("x3v-GG-iWU.title", "Копировать"), ("gVA-U4-sdL.title", "Вставить"), ("pa3-QI-u2k.title", "Удалить"), ("Ruw-6m-B2m.title", "Выбрать все")];
    for modifiers in ["", ".secure()", ".lineLimit(5)"] {
        let environment = Environment::default().with_translation_lookup(move |key| words.iter().find(|word| word.0 == key).map(|word| word.1.to_owned()));
        let bytes = crate::desktop_input::compiled(&format!(r#"VStack {{ TextField("Note"){modifiers} }}"#));
        let mut page = Page::open_owned_with_environment(&bytes, Trust::App, &[], &[], environment, surface(300., 400.), &mut Host).unwrap();
        let field = page.snapshot().unwrap().session.instances()[1].identity;
        let offer = page.edit_offer(field, &TextEdit::new("hello", 0, false), None).unwrap();
        let titles: Vec<_> = offer.commands.iter().map(|offered| offered.title.as_str()).collect();
        assert_eq!(titles, words.map(|word| word.1), "{modifiers}");
    }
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

#[test]
fn every_key_starts_from_the_text_that_the_handler_of_the_one_before_left() {
    let mut cleared = show(
        r#"state name = ""
        TextField("Name", text: $name).id("input").onChange { emit("edit", name); name = "" }"#,
    );
    focus(&mut cleared, "input", Found::Caret);
    cleared.enter("a");
    cleared.enter("a");
    frame(&mut cleared);
    cleared.enter("a");
    assert_eq!(cleared.take(), ["edit a", "edit a", "edit a"]);

    let mut replaced = show(
        r#"state name = ""
        TextField("Name", text: $name).id("input").onChange { emit("edit", name); name = "x" }"#,
    );
    focus(&mut replaced, "input", Found::Caret);
    replaced.enter("日本");
    replaced.enter("!");
    assert_eq!(replaced.take(), ["edit 日本", "edit x!"]);
}

#[test]
fn typing_starts_from_the_text_that_return_and_backspace_leave() {
    let mut screen = show(
        r#"state draft = ""
        TextField("Message", text: $draft).id("input").onTap { emit("send", draft); draft = "" }.onRemove { draft = "bob" }"#,
    );
    focus(&mut screen, "input", Found::Caret);
    for text in ["hi", "a"] {
        screen.enter(text);
        key(&mut screen, "enter", 0);
    }
    key(&mut screen, "backspace", 0);
    screen.enter("!");
    key(&mut screen, "enter", 0);
    screen.enter("b");
    key(&mut screen, "enter", 0);
    assert_eq!(screen.take(), ["send hi", "send a", "send bob!", "send b"]);
}

#[test]
fn backspace_at_the_start_runs_on_remove_only_where_nothing_is_left_to_erase() {
    for (field, text, count) in [
        (r#"TokenField("Add", text: $query, tokens: [])"#, "", 2),
        (r#"TokenField("Add", text: $query, tokens: [])"#, "ab", 2),
        (r#"TokenField("Add", text: $query, tokens: [["id": 1, "title": "Ann"]])"#, "", 0),
        (r#"TextField("Add", text: $query)"#, "", 2),
        (r#"TextField("Add", text: $query)"#, "ab", 0),
    ] {
        let mut screen = show(&format!(
            r#"state query = "{text}"
            VStack {{ {field}.id("input").onRemove {{ if id == nil {{ emit("remove") }} }} }}"#
        ));
        focus(&mut screen, "input", Found::Caret);
        key(&mut screen, "home", 0);
        for _ in 0..2 {
            key(&mut screen, "backspace", 0);
        }
        assert_eq!(screen.take().len(), count, "{field} {text}");
    }
}

#[test]
fn typing_inside_a_text_in_capitals_keeps_the_caret() {
    let mut screen = show(
        r#"state code = "ABCD"
        TextField("Code", text: $code).id("input").onChange { code = upper(newValue) }.onTap { emit("code", code) }"#,
    );
    focus(&mut screen, "input", Found::Caret);
    screen.typed(Typed::Select([1, 1]));
    screen.enter("x");
    frame(&mut screen);
    screen.enter("y");
    key(&mut screen, "enter", 0);
    assert_eq!(screen.take(), ["code AXYBCD"]);
}

#[test]
fn a_field_that_is_the_whole_page_takes_clicks_tab_and_its_name_until_it_is_locked() {
    let mut screen = show(
        r#"state locked = false
        TextField("Name").id("name").disabled(locked).frame(width: 200, height: 100)"#,
    );
    screen.tap(50., 50.);
    assert!(screen.edits());
    for letter in ["a", "b"] {
        frame(&mut screen);
        screen.enter(letter);
    }
    assert_eq!(text(&mut screen), "ab");
    screen.input(&[Touch::Focus(None)]);
    assert!(!screen.edits());
    screen.traverse(true);
    assert!(screen.edits());
    key(&mut screen, "escape", 0);
    assert!(!screen.edits());
    focus(&mut screen, "name", Found::Caret);
    assert!(screen.edits());
    screen.set("locked", Input::Bool(true));
    frame(&mut screen);
    assert!(!screen.edits());
    focus(&mut screen, "name", Found::Caret);
    assert!(!screen.edits());
    screen.traverse(true);
    assert!(!screen.edits());
}

#[test]
fn tab_scrolls_the_focused_field_into_view() {
    let mut screen = Screen::open(
        r#"ScrollView { VStack { TextField("First").id("first"); Rect().frame(height: 300); TextField("Last").id("last") } }.fillWidth().fillHeight().id("page")"#,
        surface(200., 100.),
    );
    screen.traverse(true);
    screen.traverse(true);
    frame(&mut screen);
    let last = screen.page.focused_identity();
    assert!(screen.offset("page").y > 200.);
    screen.traverse(false);
    frame(&mut screen);
    assert_eq!(screen.offset("page").y, 0.);
    assert!(screen.edits() && screen.page.focused_identity() != last);
}

const KINDS: [&str; 3] = [
    r#"TextField("Note", text: $note)"#,
    r#"TextField("Note", text: $note).lineLimit(4)"#,
    r#"SearchField("Find", text: $note)"#,
];

#[test]
fn a_field_focused_before_the_first_picture_is_edited_by_the_page() {
    for kind in KINDS {
        let mut screen = Screen::initial(
            &format!(
                r#"state note = "one"
                VStack {{ TextField("First").id("first"); {kind}.id("note").fillWidth() }}"#
            ),
            surface(300., 400.),
        );
        focus(&mut screen, "note", Found::Caret);
        for _ in 0..2 {
            frame(&mut screen);
        }
        assert!(screen.edits(), "{kind}");
        screen.enter("x");
        frame(&mut screen);
        assert_eq!(text(&mut screen), "onex", "{kind}");
        assert_eq!(value(&screen, "note"), "onex", "{kind}");
    }
}

#[test]
fn every_kind_of_field_is_typed_in_the_page() {
    type Holds = fn(&mut Screen) -> bool;
    let cases: [(&str, Holds); 4] = [
        (r#"TextField("Key", text: $note).secure()"#, |screen| value(screen, "note").ends_with('7')),
        (r#"TextField("Key").secretField("kept")"#, |screen| {
            screen.page.secret_text("kept").is_some_and(|secret| secret.ends_with('7'))
        }),
        (r#"CodeField(count: 5, code: $code)"#, |screen| value(screen, "code") == "7"),
        (r#"TokenField("To", text: $note, tokens: [])"#, |screen| text(screen).ends_with('7')),
    ];
    for (body, holds) in cases {
        let mut screen = show(&format!(
            r#"state note = "one two three"
            state other = "abc def"
            state code = ""
            VStack {{ {body}.id("key").fillWidth() }}"#
        ));
        focus(&mut screen, "key", Found::Caret);
        frame(&mut screen);
        let key = screen.page.named_instance("key").unwrap() as usize;
        let identity = screen.page.session().instances()[key].identity;
        assert_eq!(screen.page.focused_identity(), Some(identity), "{body}");
        screen.enter("7");
        frame(&mut screen);
        assert!(holds(&mut screen), "{body}");
    }
}
