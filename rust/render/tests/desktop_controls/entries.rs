use crate::{
    desktop_input::{Host, Screen, at},
    pointer::surface,
};
use loom_runtime::{
    access::{Allowed, Told, ToldRole},
    controls::{
        batch::Input as Touch,
        input_keys::{System, code},
        keyboard::{COMMAND, OPTION, SHIFT},
        typing::{Outcome, Press, Report, Rows, Segmented, Typed},
    },
    identity::InstanceId,
    layout::tree::Kind,
    model::Frame,
    page::ContextMenu,
    session::Input,
};

const TELL: &str = r#"emit("edit", newValue.kind, newValue.name, newValue.shift, newValue.focused, newValue.text)"#;
const PLACE: Frame = Frame { x: 0., y: 40., width: 200., height: 40. };

fn letters(text: &str) -> Vec<usize> {
    text.char_indices().map(|(at, letter)| at + letter.len_utf8()).collect()
}

fn page(text: &str, selection: &str, modifiers: &str, tell: &str) -> Screen {
    show(&format!(
        r#"
        state amount = "{text}"
        state sel = {selection}
        state on = false
        VStack(spacing: 0, alignment: .leading) {{
            TextField("Before").frame(width: 200, height: 40).id("before")
            KeyEntry(text: amount, selection: sel).frame(width: 200, height: 40).id("entry")
                .accessibility(label: "Amount", value: amount + " coins"){modifiers}
                .onChange {{ {tell} }}.onTap {{ emit("submit", amount) }}
            TextField("After").frame(width: 200, height: 40).id("after")
        }}"#
    ))
}

fn entry(selection: &str, modifiers: &str) -> Screen {
    page("12.5", selection, modifiers, TELL)
}

fn plain() -> Screen {
    entry("[4, 4]", "")
}

fn ready(mut screen: Screen) -> Screen {
    screen.press_entry(30., 50., 1, false);
    screen.take();
    screen
}

fn show(source: &str) -> Screen {
    Screen::open(source, surface(200., 120.))
}

impl Screen {
    fn give(&mut self, input: Typed<'_>) -> Option<String> {
        let rules = Segmented { clusters: letters, words: letters };
        let outcome = self.page.edit_input(input, &rules, &Rows::default(), System::Linux, self.surface, &mut Host, true).unwrap();
        self.hear();
        self.page.perform_entry_reports(&outcome, self.surface, &mut Host).unwrap();
        self.hear();
        outcome.copied
    }

    fn press_entry(&mut self, x: f64, y: f64, clicks: i64, extends: bool) {
        self.down(x, y);
        self.give(Typed::Focus(None, Some(Press { point: at(x, y), clicks, extends })));
        self.up(x, y);
        self.frame();
    }

    fn give_key(&mut self, name: &str, flags: u32) -> Option<String> {
        let letter = (name.len() == 1).then_some(name);
        self.give(Typed::Key { code: code(name).unwrap(), letter, flags })
    }

    fn give_keys(&mut self, names: &[&str], flags: u32) {
        for name in names {
            self.give_key(name, flags);
        }
    }

    fn give_letters(&mut self, text: &str) {
        for letter in text.chars() {
            self.give(Typed::Text(letter.encode_utf8(&mut [0; 4])));
        }
    }

    fn leave_with(&mut self, forward: bool) {
        self.traverse(forward);
        self.give(Typed::Unmark);
    }

    fn log(&self) -> Vec<String> {
        self.events.iter().map(|event| told(event)).collect()
    }

    fn spoken_entry(&mut self) -> Option<(InstanceId, Told)> {
        let nodes = self.page.session().instances();
        let entry = nodes.iter().position(|node| node.kind == Kind::KeyEntry as u8).unwrap();
        let identity = nodes[entry].identity;
        self.spoken_rows().into_iter().find(|row| row.instance as usize == entry).map(|row| (identity, row))
    }
}

fn told(event: &str) -> String {
    let Some(fields) = event.strip_prefix("edit ") else { return event.to_owned() };
    let [kind, name, shift, focused, text] = fields.splitn(5, ' ').collect::<Vec<_>>()[..] else { panic!("{event}") };
    match kind {
        "insert" | "paste" | "set" => format!("{kind}:{text}"),
        "command" if shift == "true" => format!("{name}+shift"),
        "command" => name.to_owned(),
        "focus" if focused == "true" => "focus".to_owned(),
        "focus" => "blur".to_owned(),
        _ => kind.to_owned(),
    }
}

#[test]
fn clicks_focus_and_report_the_point_inside_the_entry() {
    let tell = r#"emit("edit", newValue.kind, newValue.x, newValue.y, newValue.clicks, newValue.shift, newValue.wasFocused)"#;
    let mut screen = page("12.5", "[4, 4]", "", tell);
    screen.press_entry(30., 50., 1, false);
    assert!(screen.edits());
    screen.press_entry(30., 50., 2, true);
    assert_eq!(screen.take(), ["edit focus     ", "edit click 30 10 1 false false", "edit click 30 10 2 true true"]);
}

#[test]
fn a_drag_reports_points_until_the_release() {
    let mut screen = page("12.5", "[4, 4]", "", r#"emit("edit", newValue.kind, newValue.x, newValue.y, newValue.clicks)"#);
    screen.down(30., 50.);
    let press = |x, y| Press { point: at(x, y), clicks: 2, extends: false };
    screen.give(Typed::Focus(None, Some(press(30., 50.))));
    screen.take();
    for (x, y) in [(90., 50.), (260., 10.)] {
        screen.drag_to(x, y);
        screen.give(Typed::Drag(press(x, y)));
    }
    screen.up(260., 10.);
    screen.input(&[Touch::Hover { point: at(90., 50.), leave_local: None, content_changed: false }]);
    assert_eq!(screen.take(), ["edit drag 90 10 2", "edit drag 260 -30 2"]);
}

#[test]
fn typed_characters_and_keys_arrive_as_records() {
    let mut screen = ready(plain());
    screen.give_letters("1., ");
    assert_eq!(screen.log(), ["insert:1", "insert:.", "insert:,", "insert: "]);
    screen.take();
    screen.give_keys(&["backspace", "delete", "left", "right", "home", "end", "up", "down", "a", "c", "x", "z", "pageup", "pagedown"], 0);
    screen.give_key("a", COMMAND);
    assert_eq!(screen.log(), ["deleteBackward", "deleteForward", "left", "right", "home", "end", "home", "end", "selectAll"]);
    screen.take();
    screen.give_keys(&["backspace", "delete", "left", "right"], OPTION);
    screen.give_keys(&["backspace", "left", "right", "home", "end"], SHIFT);
    screen.give_key("left", OPTION | SHIFT);
    let shifted = ["left+shift", "right+shift", "home+shift", "end+shift", "home+shift"];
    assert_eq!(screen.log(), [&["deleteToStart", "deleteToEnd", "home", "end", "deleteBackward"][..], &shifted].concat());
}

#[test]
fn paste_copy_and_cut_use_the_documents_selection() {
    let mut screen = ready(page("1🙂34.5", "[3, 1]", "", TELL));
    screen.give(Typed::Paste("7,25"));
    screen.give(Typed::Paste("8"));
    for name in ["c", "x"] {
        assert_eq!(screen.give_key(name, COMMAND).as_deref(), Some("🙂3"));
    }
    assert_eq!(screen.log(), ["paste:7,25", "paste:8", "cut"]);
    screen.set("sel", Input::List(&[Input::Int(2), Input::Int(2)]));
    screen.frame();
    for name in ["c", "x"] {
        assert_eq!(screen.give_key(name, COMMAND), None);
    }
    assert_eq!(screen.log().len(), 3);
}

#[test]
fn return_submits_the_text_and_escape_ends_editing() {
    let mut screen = ready(plain());
    screen.give_key("enter", 0);
    assert_eq!(screen.take(), ["submit 12.5"]);
    screen.give_key("escape", 0);
    assert!(!screen.edits());
    assert_eq!(screen.log(), ["blur"]);
}

#[test]
fn tab_moves_through_the_entry_in_document_order() {
    let mut screen = plain();
    screen.press_entry(30., 10., 1, false);
    for (forward, expected) in [(true, "focus"), (true, "blur"), (false, "focus"), (false, "blur")] {
        screen.leave_with(forward);
        assert_eq!(screen.log().last().unwrap(), expected);
    }
    assert_eq!(screen.log().len(), 4);
    screen.give(Typed::Text("a"));
    assert_eq!(screen.page.field_edit().unwrap().text(), "a");
}

#[test]
fn every_key_sees_the_documents_answer_to_the_one_before() {
    let mut screen = show(
        r#"
        state amount = ""
        component Field(text) {
            KeyEntry(text: text, selection: [0, count(text)]).frame(width: 200, height: 120).id("entry")
                .onChange { if newValue.kind == "insert" { amount = text + newValue.text } }.onTap { emit("submit", text) }
        }
        Field(text: amount)"#,
    );
    screen.press_entry(30., 50., 1, false);
    screen.give_letters("740");
    assert_eq!(screen.give_key("c", COMMAND).as_deref(), Some("740"));
    screen.give_key("enter", 0);
    assert_eq!(screen.take(), ["submit 740"]);
}

#[test]
fn a_disabled_entry_keeps_the_keyboard_but_ignores_edits() {
    let mut screen = ready(entry("[0, 2]", ".disabled(on)"));
    screen.turn_on(true);
    assert!(screen.edits());
    screen.give_letters("1");
    screen.give(Typed::Paste("2"));
    screen.give_keys(&["backspace", "enter"], 0);
    screen.give_keys(&["a", "x"], COMMAND);
    screen.press_entry(30., 50., 1, false);
    assert_eq!(screen.spoken_entry().unwrap().1.allowed, Allowed::REVEAL);
    assert!(screen.log().is_empty());
    assert_eq!(screen.give_key("c", COMMAND).as_deref(), Some("12"));
    screen.turn_on(false);
    screen.give_letters("1");
    assert_eq!(screen.log(), ["insert:1"]);
    screen.turn_on(true);
    screen.leave_with(true);
    assert_eq!(screen.log(), ["insert:1", "blur"]);
    screen.give(Typed::Text("a"));
    assert_eq!(screen.page.field_edit().unwrap().text(), "a");
    screen.leave_with(false);
    assert_eq!(screen.log(), ["insert:1", "blur"]);
}

#[test]
fn a_busy_entry_keeps_the_keyboard_but_ignores_edits() {
    let mut screen = ready(entry("[0, 2]", ".busy(on)"));
    screen.turn_on(true);
    screen.give_letters("1");
    screen.give(Typed::Paste("2"));
    assert_eq!(screen.give_key("x", COMMAND), None);
    screen.give_keys(&["backspace", "enter"], 0);
    assert!(!screen.spoken_entry().unwrap().1.is_enabled);
    assert!(screen.log().is_empty());
    screen.turn_on(false);
    screen.give_letters("1");
    assert_eq!(screen.log(), ["insert:1"]);
}

#[test]
fn a_hidden_entry_loses_the_keyboard() {
    let mut screen = ready(entry("[4, 4]", ".hidden(on)"));
    screen.turn_on(true);
    assert!(!screen.edits());
    screen.give(Typed::Unmark);
    assert_eq!(screen.log(), ["blur"]);
    screen.give_letters("1");
    assert_eq!(screen.log(), ["blur"]);
}

#[test]
fn composed_text_arrives_once_when_the_input_method_finishes() {
    let mut screen = ready(plain());
    for text in ["7", "78"] {
        screen.give(Typed::Marked { text, start: 0, end: text.len() });
    }
    assert!(screen.log().is_empty());
    screen.give(Typed::Text("78"));
    screen.give(Typed::Unmark);
    assert_eq!(screen.log(), ["insert:78"]);
    screen.give(Typed::Marked { text: "9", start: 0, end: 1 });
    screen.give(Typed::Replace { range: [0, 1], text: "9", marked: None });
    screen.give(Typed::Unmark);
    assert_eq!(screen.log(), ["insert:78", "insert:9"]);
    screen.give(Typed::Marked { text: "5", start: 0, end: 1 });
    screen.press_entry(30., 10., 1, false);
    assert_eq!(screen.log().last().unwrap(), "blur");
}

#[test]
fn rows_changed_between_keys_take_the_hover() {
    let mut screen = show(
        r#"
        state amount = ""
        VStack(spacing: 0, alignment: .leading) {
            KeyEntry(text: amount, selection: [0, 0]).frame(width: 200, height: 40)
                .onChange { if newValue.kind == "insert" { amount = amount + newValue.text } }
            List {
                for name in amount == "" ? ["a", "x"] : ["b", "c"] key name {
                    Rect().frame(width: 200, height: 40).onHover { emit("hover", name, hovering) }
                }
            }.frame(width: 200, height: 80)
        }"#,
    );
    screen.page.set_keeps_hovered(true);
    screen.press_entry(30., 10., 1, false);
    screen.input(&[Touch::Hover { point: at(30., 60.), leave_local: None, content_changed: false }]);
    screen.frame();
    assert_eq!(screen.events, ["hover a true"]);
    for letter in ["1", "2"] {
        screen.give(Typed::Text(letter));
        screen.input(&[Touch::Hover { point: at(30., 60.), leave_local: None, content_changed: true }]);
    }
    assert_eq!(screen.events, ["hover a true", "hover a false", "hover b true"]);
}

#[test]
fn the_input_method_gets_no_text() {
    let mut screen = ready(plain());
    screen.give(Typed::Marked { text: "に", start: 0, end: 1 });
    screen.give(Typed::Unmark);
    screen.give(Typed::Select([0, 2]));
    screen.give(Typed::Text(""));
    assert!(screen.log().is_empty());
    assert!(screen.page.field_edit().is_none());
    assert_eq!(screen.page.entry_frame(), Some(PLACE));
    screen.give(Typed::Text("9"));
    screen.give_keys(&["backspace", "left", "enter"], 0);
    assert_eq!(screen.log(), ["insert:9", "deleteBackward", "left", "submit 12.5"]);
}

#[test]
fn a_screen_reader_gets_a_text_field_and_sets_its_value() {
    let mut screen = plain();
    let (identity, shown) = screen.spoken_entry().unwrap();
    assert_eq!([&*shown.label, &*shown.value, &*shown.help], ["Amount", "12.5", "12.5 coins"]);
    assert_eq!(shown.role, ToldRole::Field);
    assert_eq!(shown.allowed, Allowed(Allowed::FOCUS.0 | Allowed::EDIT.0 | Allowed::REVEAL.0));
    assert!(!shown.is_focused);
    let at = screen.page.session().instances().iter().position(|node| node.identity == identity).unwrap();
    assert!(screen.page.focus_spoken(identity, 0, screen.surface, &mut Host).unwrap());
    let reports = vec![(at, Report::Entry(loom_runtime::controls::key_entry::Action::Text("set", "7")))];
    screen.page.perform_entry_reports(&Outcome { reports, ..Outcome::default() }, screen.surface, &mut Host).unwrap();
    screen.hear();
    assert_eq!(screen.log(), ["set:7"]);
    screen.give(Typed::Unmark);
    assert_eq!(screen.log(), ["set:7", "focus"]);
    assert!(screen.spoken_entry().unwrap().1.is_focused);
    let (_, locked) = entry("[4, 4]", ".disabled(true)").spoken_entry().unwrap();
    assert!(!locked.is_enabled);
    assert_eq!(locked.allowed, Allowed::REVEAL);
    assert!(entry("[4, 4]", ".accessibility(role: \"sensitive\")").spoken_entry().is_none());
}

#[test]
fn broken_selections_stay_inside_the_text() {
    let cases = [
        ("[]", None),
        ("nil", None),
        ("[\"a\", 2]", None),
        ("[-5, 2]", Some("12")),
        ("[3, 900]", Some("5")),
        ("[900, -900]", Some("12.5")),
        ("[2]", None),
    ];
    for (selection, expected) in cases {
        let mut screen = show(&format!(
            r#"KeyEntry(text: "12.5", selection: {selection}).frame(width: 200, height: 120).id("entry").onChange {{ emit("edit", newValue.kind) }}"#
        ));
        screen.press_entry(30., 50., 1, false);
        assert_eq!(screen.give_key("c", COMMAND).as_deref(), expected, "{selection}");
    }
}

#[test]
fn the_entry_takes_no_edit_menu() {
    let mut screen = plain();
    screen.press_entry(30., 10., 1, false);
    assert!(screen.page.field_edit().is_some());
    let mut screen = ready(plain());
    assert!(screen.page.field_edit().is_none());
    assert!(matches!(screen.page.context_menu(at(30., 50.), true).unwrap(), ContextMenu::None));
    assert!(screen.log().is_empty());
}

#[test]
fn a_scaled_entry_or_time_picker_tells_the_place_where_it_is_drawn() {
    for (modifiers, place) in [
        (".offset(x: 6, y: 4)", Frame { x: 6., y: 44., width: 120., height: 40. }),
        (".scale(0.5)", Frame { x: 30., y: 50., width: 60., height: 20. }),
    ] {
        let open = |control: &str| {
            let mut screen = show(&format!("VStack(spacing: 0, alignment: .leading) {{ {control}.frame(width: 120, height: 40){modifiers}.id(\"field\") }}"));
            let field = screen.page.named_instance("field").unwrap();
            screen.input(&[Touch::Focus(Some(field))]);
            screen
        };
        assert_eq!(open(r#"KeyEntry(text: "12", selection: [0, 0])"#).page.entry_frame(), Some(place), "{modifiers}");
        assert_eq!(open(r#"TimePicker(time: ["hours": 9, "minutes": 5])"#).page.time_frame(), Some(place), "{modifiers}");
    }
}

#[test]
fn copy_reports_handled_only_when_it_copies_selected_text() {
    let rules = Segmented { clusters: letters, words: letters };
    let mut screen = ready(entry("[0, 2]", ".disabled(on)"));
    let key = screen.page.edit_input(Typed::Key { code: code("c").unwrap(), letter: Some("c"), flags: COMMAND }, &rules, &Rows::default(), System::Linux, screen.surface, &mut Host, true).unwrap();
    assert_eq!((key.handled, key.copied.as_deref()), (true, Some("12")));
    let selector = screen.page.edit_input(Typed::Key { code: u16::MAX, letter: Some("copy:"), flags: COMMAND }, &rules, &Rows::default(), System::Linux, screen.surface, &mut Host, true).unwrap();
    assert_eq!((selector.handled, selector.copied.as_deref()), (true, Some("12")));
    screen.turn_on(true);
    let locked = screen.page.edit_input(Typed::Key { code: code("c").unwrap(), letter: Some("c"), flags: COMMAND }, &rules, &Rows::default(), System::Linux, screen.surface, &mut Host, true).unwrap();
    assert_eq!((locked.handled, locked.copied.as_deref()), (true, Some("12")));
    let mut empty = ready(plain());
    let none = empty.page.edit_input(Typed::Key { code: code("c").unwrap(), letter: Some("c"), flags: COMMAND }, &rules, &Rows::default(), System::Linux, empty.surface, &mut Host, true).unwrap();
    assert_eq!((none.handled, none.copied), (false, None));
}
