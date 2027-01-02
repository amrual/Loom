use super::*;
use super::super::{PRESSES, act, read_aloud, row};
use gpui::{TouchDragEvent, TouchPhase};

fn two_fields(handler: &str) -> String {
    format!(
        r#"
        state first = ""
        state last = ""
        {handler}
        on key(name) {{ emit("key", name) }}
        VStack(spacing: 0) {{
            TextField("First", text: $first).id("first").frame(width: 200, height: 30).onChange {{ emit("first", newValue) }}
            TextField("Last", text: $last).id("last").frame(width: 200, height: 30).onChange {{ emit("last", newValue) }}
        }}
    "#
    )
}

#[test]
fn keys_typed_into_a_field_reach_the_document_first() {
    let source = two_fields(r#"on fieldKey(name, id, send, modifiers) { emit("field", name, id, send, join(modifiers, "+")) }"#);
    let keys = [
        ("left", "left"), ("right", "right"), ("up", "up"), ("down", "down"), ("home", "home"), ("end", "end"), ("tab", "tab"), ("escape", "escape"),
        ("pageup", "pageUp"), ("pagedown", "pageDown"), ("backspace", "delete"), ("delete", "forwardDelete"),
    ];
    let heard = run(&source, &[
        &|page, _| press(page, "left"),
        &|page, _| page.focus_field("first", false),
        &|page, _| ["a", "b"].into_iter().for_each(|key| press(page, key)),
        &|page, _| keys.into_iter().for_each(|(key, _)| press(page, key)),
        &|page, _| ["enter", "shift-enter", "ctrl-left", "ctrl-a"].into_iter().for_each(|key| press(page, key)),
        &|_, _| field::paste_keyboard("new", false),
    ]);
    let mut wanted = vec!["key left".to_owned(), "first a".into(), "first ab".into()];
    wanted.extend(keys.iter().map(|(_, name)| format!("field {name} first false ")));
    wanted.extend(["field return first true ", "field return first false shift", "field left first false ctrl", "first new"].map(str::to_owned));
    assert_eq!(heard, wanted);
}

#[test]
fn a_field_key_can_move_the_focus_select_and_end_it() {
    let source = two_fields(r#"on fieldKey(name, id) { if name == "tab" { ui.focus(id == "first" ? "last" : "first", true) } else if name == "escape" { ui.unfocus() } else { ui.pass() } }"#);
    let heard = run(&source, &[
        &|page, _| page.focus_field("first", false),
        &|page, _| ["a", "b"].into_iter().for_each(|key| press(page, key)),
        &|page, _| press(page, "tab"),
        &|page, _| press(page, "c"),
        &|page, _| press(page, "tab"),
        &|page, _| press(page, "z"),
        &|page, _| press(page, "escape"),
        &|page, heard| {
            take(heard, "ended");
            press(page, "q");
        },
    ]);
    assert_eq!(heard, ["first a", "first ab", "last c", "first z", "ended"]);
}

#[test]
fn a_focus_that_waited_takes_the_keys_from_an_inner_field() {
    let source = r#"
        state open = false
        state text = ""
        on show() { open = true; ui.focus("search") }
        VStack(spacing: 0) {
            Media("one").frame(width: 200, height: 50)
            if open { TextField("Search", text: $text).id("search").frame(width: 200, height: 30).onChange { emit("search", newValue) } }
        }
    "#;
    let inner = "state text = \"\"\nTextField(\"Inner\", text: $text).frame(width: 200, height: 40).onChange { emit(\"inner\", newValue) }";
    let heard = run_sized(source, 80., &[
        &|page, heard| embed(page, "one", inner, heard, ""),
        &|page, _| click(page, 100., 25.),
        &|page, _| press(page, "a"),
        &|page, _| assert!(page.handle("show", &[])),
        &|_, _| {},
        &|page, _| press(page, "b"),
    ]);
    assert_eq!(heard, ["inner a", "search b"]);
}

#[test]
fn a_field_key_can_move_the_focus_to_a_time_picker() {
    let source = r#"
        state name = ""
        on fieldKey(key) { if key == "tab" { ui.focus("time") } else { emit("field", key); ui.pass() } }
        VStack(spacing: 0) {
            TextField("Name", text: $name).id("name").frame(width: 200, height: 40).onChange { emit("name", newValue) }
            TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30).id("time").onChange { emit("time", newValue.hours) }
        }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("name", false),
        &|page, _| press(page, "tab"),
        &|page, _| press(page, "2"),
        &|page, _| press(page, "left"),
        &|page, _| press(page, "3"),
    ]);
    assert!(matches!(&heard[..], [typed, after] if typed == "time Int(2)" && after.starts_with("time ")), "{heard:?}");
}

struct Published(Heard);

impl Program for Published {
    fn note(&mut self, note: Note<'_>) {
        if let Note::Field { text: Some(text), .. } = note
            && self.0.borrow().last().is_none_or(|last| last != text)
        {
            self.0.borrow_mut().push(text.to_owned());
        }
    }

    fn event(&mut self, _: &Page, _: &str, _: &[Input<'_>]) {}

    fn call(&mut self, page: &Page, _: Call, name: &str, args: &[Input<'_>]) {
        if let ("ui.focus", Some(Input::Text(id))) = (name, args.first()) {
            page.focus_field(id, false);
        }
    }
}

#[test]
fn a_change_that_moves_the_focus_reports_the_new_field() {
    let _guard = exclusive();
    let bytes = compiled(
        r#"
        state a = "old"
        state b = "new"
        VStack(spacing: 0) {
            TextField("A", text: $a).id("a").frame(width: 200, height: 40).onChange { ui.focus("b") }
            TextField("B", text: $b).id("b").frame(width: 200, height: 40)
        }
    "#,
    );
    let heard = Heard::default();
    let functions = bound();
    let pictures: PictureSource = Rc::new(|_| None);
    let environment = Environment::new(&[], &[]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &functions, environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    picture(document, [200., 80.], 1., Published(heard.clone()), |index, page| {
        match index {
            0 => page.focus_field("a", false),
            1 => press(page, "x"),
            2 => (),
            _ => return false,
        }
        true
    })
    .unwrap();
    assert_eq!(heard.borrow().last().map(String::as_str), Some("new"), "{:?}", heard.borrow());
}

#[test]
fn a_field_of_an_inner_page_asks_its_own_document() {
    let source = r#"
        on fieldKey(name) { emit("window", name) }
        on paste(id, text) { emit("window paste", text) }
        Media("one").fillWidth().fillHeight()
    "#;
    let inner = r#"
        state name = ""
        on fieldKey(key, id) { emit("child", key, id) }
        on paste(id, text) { emit("child paste", text) }
        TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
    "#;
    let heard = run_sized(source, 40., &[
        &|page, heard| embed(page, "one", inner, heard, ""),
        &|page, _| click(page, 100., 20.),
        &|page, _| press(page, "tab"),
        &|_, _| field::paste_keyboard("x", false),
    ]);
    assert_eq!(heard, ["child tab name", "child paste x"]);
}

#[test]
fn a_field_inside_a_game_keeps_its_letters() {
    let source = format!("{HEARS_KEYS}state name = \"\"\nVStack(spacing: 0) {{ TextField(\"Name\", text: $name).frame(width: 200, height: 40).onChange {{ emit(\"name\", newValue) }}\n {GAME} }}");
    let heard = run_sized(&source, 140., &[
        &|page, _| click(page, 100., 20.),
        &|page, _| {
            press(page, "w");
            key_up(page, "w");
        },
        &|page, _| {
            press(page, "left");
            key_up(page, "left");
        },
    ]);
    assert_eq!(heard, ["name w"]);
}

#[test]
fn a_pressed_token_of_an_inner_page_takes_the_keyboard() {
    let source = r#"
        state text = ""
        VStack(spacing: 0) {
            TextField("Outer", text: $text).id("outer").frame(width: 200, height: 40).onChange { emit("outer", newValue) }
            Media("one").frame(width: 200, height: 100)
        }
    "#;
    let inner = r#"
        state query = ""
        TokenField("Find", text: $query, tokens: [["id": 1, "title": "Alice"]]).frame(width: 200).onRemove { emit("remove", id) }
    "#;
    let heard = run_sized(source, 140., &[
        &|page, heard| embed(page, "one", inner, heard, ""),
        &|page, _| page.focus_field("outer", false),
        &|page, _| act(page, row(&read_aloud(page), "Alice"), PRESSES, f64::NAN, ""),
        &|page, _| press(page, "backspace"),
    ]);
    assert_eq!(heard, ["remove Int(1)"]);
}

#[test]
fn clearing_a_shared_query_closes_only_the_search_without_the_keyboard() {
    let source = r#"
        state query = "cat"
        on clear() { query = "" }
        VStack(spacing: 0) {
            SearchField("First", text: $query).id("a").frame(width: 200, height: 30).onFocus { emit("a", focused, responder) }.onChange { emit("a typed", newValue) }
            SearchField("Second", text: $query).id("b").frame(width: 200, height: 30).onFocus { emit("b", focused, responder) }.onChange { emit("b typed", newValue) }
        }
    "#;
    let heard = run_sized(source, 60., &[
        &|page, _| click(page, 100., 15.),
        &|page, _| press(page, "tab"),
        &|page, heard| {
            take(heard, "clear");
            assert!(page.handle("clear", &[]));
        },
        &|page, _| page.wait(1.),
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, ["a true true", "a true false", "b true true", "clear", "a false false", "b typed z"]);
}

#[test]
fn disabling_a_search_cancels_a_press_on_its_cross() {
    let source = r#"
        state query = "cat"
        state locked = false
        on read() { emit("query", query) }
        SearchField("Search", text: $query).frame(width: 200, height: 30).disabled(locked)
    "#;
    let heard = run_sized(source, 30., &[
        &|page, _| hold(page, 182., 15.),
        &|page, _| assert!(page.set("locked", Input::Bool(true))),
        &|page, _| assert!(page.set("locked", Input::Bool(false))),
        &|page, _| let_go(page, 182., 15.),
        &|page, _| assert!(page.handle("read", &[])),
        &|page, _| click(page, 182., 15.),
        &|page, _| assert!(page.handle("read", &[])),
    ]);
    assert_eq!(heard, ["query cat", "query "]);
}

#[test]
fn a_seek_bar_hears_the_start_and_the_end_of_a_finger() {
    let source = r#"Slider(20.0, min: 0, max: 100, lineWidth: 4).frame(width: 200, height: 20).onScrub { emit("scrub", phase) }.onChange { emit("seek", round(newValue)) }"#;
    let finger = |page: &Page, phase, x| page.input(PlatformInput::TouchDrag(TouchDragEvent { phase, start_position: point(px(50.), px(10.)), position: point(px(x), px(10.)) }));
    let heard = run_sized(source, 20., &[
        &|page, _| finger(page, TouchPhase::Started, 50.),
        &|page, _| finger(page, TouchPhase::Moved, 100.),
        &|page, _| finger(page, TouchPhase::Ended, 100.),
    ]);
    let scrubs = heard.iter().filter(|event| *event == "scrub start" || *event == "scrub end").collect::<Vec<_>>();
    assert_eq!(scrubs, ["scrub start", "scrub end"]);
    assert_eq!(heard.iter().rfind(|event| event.starts_with("seek")).map(String::as_str), Some("seek Int(50)"), "{heard:?}");
}

const PICKER: &str = r#"TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 200, height: 40)"#;

fn spoken(page: &Page) -> Vec<loom_bridge::SpokenItem> {
    let area = loom_bridge::Frame { x: 0., y: 0., width: 200., height: 80. };
    loom_bridge::spoken_items(page.0.id, false, area).unwrap().1
}

fn focused_part(page: &Page) -> Option<u32> {
    spoken(page).into_iter().find(|item| item.told.is_focused).map(|item| item.told.part)
}

fn hours(page: &Page) -> [f32; 2] {
    let frame = spoken(page).into_iter().find(|item| item.told.part == 1).unwrap().told.frame;
    [(frame.x + frame.width / 2.) as f32, (frame.y + frame.height / 2.) as f32]
}

#[test]
fn tab_wraps_from_the_minutes_to_the_hours_when_a_time_picker_is_the_only_stop() {
    let heard = run_sized(PICKER, 60., &[
        &|page, _| {
            let [x, y] = hours(page);
            click(page, x, y);
        },
        &|page, heard| {
            heard.borrow_mut().push(format!("{:?}", focused_part(page)));
            press(page, "tab");
        },
        &|page, heard| {
            heard.borrow_mut().push(format!("{:?}", focused_part(page)));
            press(page, "tab");
        },
        &|page, heard| heard.borrow_mut().push(format!("{:?}", focused_part(page))),
    ]);
    assert_eq!(heard, ["Some(1)", "Some(2)", "Some(1)"]);
}

#[test]
fn an_inner_time_picker_gets_the_keys() {
    let picker = r#"
        state time = ["hours": 9, "minutes": 5]
        VStack(spacing: 0, alignment: .leading) {
            TimePicker(time: time).frame(width: 120, height: 30).onChange { emit("time", newValue.hours, newValue.minutes); time = newValue }
            TextField("Name").frame(width: 120, height: 30).id("name")
        }
    "#;
    let child = std::cell::RefCell::new(None);
    let heard = run_sized(r#"Media("screen:child").fillWidth().fillHeight()"#, 60., &[
        &|page, heard| *child.borrow_mut() = Some(inner(page, picker, heard)),
        &|_, _| {},
        &|page, _| {
            let [x, y] = hours(child.borrow().as_ref().unwrap());
            click(page, x, y);
        },
        &|page, _| press(page, "1"),
        &|page, _| press(page, "tab"),
        &|page, _| press(page, "2"),
        &|page, _| press(page, "escape"),
        &|page, heard| heard.borrow_mut().push(format!("{:?} {:?}", focused_part(page), focused_part(child.borrow().as_ref().unwrap()))),
    ]);
    assert_eq!(heard, ["time Int(1) Int(5)", "time Int(1) Int(2)", "None None"]);
}

fn inner(page: &Page, source: &str, heard: &Heard) -> Page {
    let bytes = compiled(source);
    let environment = Environment::new(&[], &[]).unwrap();
    let functions = bound();
    let document = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &functions, environment, passes_through: false };
    page.embed("screen:child", document, Keys(heard.clone(), "")).unwrap()
}
