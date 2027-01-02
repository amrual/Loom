use super::*;

const UI: &str = r#"{"name": "ui", "functions": [
    {"name": "ui.pass", "kind": "action", "access": "app"},
    {"name": "ui.focus", "parameters": ["id", "selectAll"], "optional": 1, "kind": "action", "access": "app"},
    {"name": "ui.unfocus", "kind": "action", "access": "app"}
]}"#;

fn compiled(source: &str) -> Vec<u8> {
    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(UI).unwrap());
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    loom_compiler::compile(&format!("import ui\n{source}"), &options).unwrap().document.encoded().unwrap()
}

struct Keys(Heard, &'static str);

impl Program for Keys {
    fn note(&mut self, note: Note<'_>) {
        if let Note::Copied(text) = note {
            self.0.borrow_mut().push(format!("{}copied {text}", self.1));
        }
    }

    fn event(&mut self, _: &Page, name: &str, args: &[Input<'_>]) {
        let text = args.iter().map(|arg| match arg {
            Input::Text(text) => format!(" {text}"),
            Input::Bool(flag) => format!(" {flag}"),
            Input::List(list) => format!(" {}", list.iter().filter_map(|item| if let Input::Text(text) = item { Some(*text) } else { None }).collect::<Vec<_>>().join("+")),
            other => format!(" {other:?}"),
        });
        self.0.borrow_mut().push(format!("{}{name}{}", self.1, text.collect::<String>()));
    }

    fn call(&mut self, page: &Page, _: Call, name: &str, args: &[Input<'_>]) {
        match (name, args.first()) {
            ("ui.focus", Some(Input::Text(id))) => page.focus_field(id, matches!(args.get(1), Some(Input::Bool(true)))),
            ("ui.unfocus", _) => page.end_typing(),
            _ => (),
        }
    }
}

fn bound() -> [NamedBinding<'static, 'static>; 3] {
    let function = |name, max_arguments| NamedBinding { name, kind: FunctionKind::Action, access: Trust::App, min_arguments: 0, max_arguments, replies: &[] };
    [function("ui.pass", 0), function("ui.focus", 2), function("ui.unfocus", 0)]
}

fn embed(page: &Page, slot: &str, source: &str, heard: &Heard, name: &'static str) {
    let bytes = compiled(source);
    let environment = Environment::new(&[], &[]).unwrap();
    let functions = bound();
    let document = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &functions, environment, passes_through: false };
    page.embed(slot, document, Keys(heard.clone(), name)).unwrap();
}

fn run(source: &str, steps: &[&dyn Fn(&Page, &Heard)]) -> Vec<String> {
    run_sized(source, 200., steps)
}

fn run_sized(source: &str, height: f32, steps: &[&dyn Fn(&Page, &Heard)]) -> Vec<String> {
    let _guard = exclusive();
    let bytes = compiled(source);
    let heard = Heard::default();
    let functions = bound();
    let pictures: PictureSource = Rc::new(|_| None);
    let environment = Environment::new(&[], &[]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &functions, environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    let told = heard.clone();
    picture(document, [200., height], 1., Keys(heard.clone(), ""), move |index, page| {
        steps.get(index as usize).inspect(|step| step(page, &told)).is_some()
    })
    .unwrap();
    heard.take()
}

fn take(heard: &Heard, mark: &str) {
    heard.borrow_mut().push(mark.to_owned());
}

fn key_up(page: &Page, name: &'static str) {
    page.input(PlatformInput::KeyUp(KeyUpEvent { keystroke: Keystroke::parse(name).unwrap() }));
}

const HELD_CONTROL: u32 = 2 | 16 | 32;

const REPORTS: &str = "on key(name, modifiers, repeated) { emit(\"got\", name, modifiers, repeated) }\n";

#[cfg(not(target_os = "macos"))]
#[test]
fn shortcuts_reach_the_document_by_their_documented_names() {
    let source = format!("{REPORTS}Rect().frame(width: 200, height: 100)");
    let heard = run(&source, &[&|page, _| {
        for name in ["ctrl-f", "ctrl-r", "ctrl-t", "ctrl-j", "ctrl-c", "ctrl-0", "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9", "ctrl-shift-f"] {
            press(page, name);
        }
        for name in ["ctrl-'", "ctrl-,", "ctrl--", "ctrl-.", "ctrl-/", "ctrl-;", "ctrl-=", "ctrl-[", "ctrl-]", "ctrl-`", "ctrl-\\", "ctrl-alt-f"] {
            press(page, name);
        }
    }, &|page, _| page.key("1", HELD_CONTROL)]);
    let mut known = ["search", "cmdR", "cmdT", "j", "c"].map(|name| format!("got {name} ctrl false")).to_vec();
    known.extend((0..10).map(|digit| format!("got cmd{digit} ctrl false")));
    known.extend(["got f shift+ctrl false".to_owned(), "got cmd1 ctrl true".to_owned()]);
    assert_eq!(heard, known);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_focused_field_keeps_its_editing_shortcuts_and_gives_away_the_others() {
    let source = r#"
        state first = ""
        on fieldKey(name, id) { emit("field", name, id); ui.pass() }
        on key(name) { emit("key", name) }
        TextField("First", text: $first).id("first").frame(width: 200, height: 40).onChange { emit("typed", newValue) }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("first", false),
        &|page, _| ["a", "b", "ctrl-a", "ctrl-x", "ctrl-z", "ctrl-f", "ctrl-b"].into_iter().for_each(|key| press(page, key)),
    ]);
    assert_eq!(heard, ["typed a", "typed ab", "typed ", "copied ab", "typed ab", "field search first", "key search", "field b first", "key b"]);
}

#[test]
fn a_field_key_handler_sees_the_keys_of_an_entry_first() {
    let source = r#"
        on fieldKey(name, id, send, modifiers) { if name == "up" || name == "tab" { emit("field", id, name) } else { ui.pass() } }
        KeyEntry(text: "12", selection: [2, 2]).frame(width: 100, height: 40).id("entry").onChange { emit("entry", newValue.name) }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("entry", false),
        &|page, _| ["shift-up", "tab", "left"].into_iter().for_each(|key| press(page, key)),
    ]);
    assert_eq!(heard, ["entry Null", "field entry up", "field entry tab", "entry left"]);
}

#[test]
fn a_field_key_handler_moves_the_focus_with_tab_and_a_passed_tab_stays_there() {
    let source = r#"
        state a = ""
        state b = ""
        state c = ""
        state moves = false
        on fieldKey(name, id) {
            if name == "tab" && !moves { moves = true; ui.focus("c") } else if name == "tab" { ui.focus("c"); ui.pass() } else { ui.pass() }
        }
        VStack(spacing: 0) {
            TextField("A", text: $a).id("a").frame(width: 200, height: 40).onChange { emit("a", newValue) }
            TextField("B", text: $b).id("b").frame(width: 200, height: 40).onChange { emit("b", newValue) }
            TextField("C", text: $c).id("c").frame(width: 200, height: 40).onChange { emit("c", newValue) }
        }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("a", false),
        &|page, _| ["tab", "x"].into_iter().for_each(|key| press(page, key)),
        &|page, _| page.focus_field("a", false),
        &|page, _| ["tab", "y"].into_iter().for_each(|key| press(page, key)),
    ]);
    assert_eq!(heard, ["c x", "c xy"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_shortcut_leaves_marked_text_alone_in_a_field_of_any_page() {
    let source = r#"
        state text = ""
        on fieldKey(name) { emit("field", name); ui.pass() }
        on key(name) { emit("window", name) }
        VStack(spacing: 0) {
            TextField("Out", text: $text).id("out").frame(width: 200, height: 40)
            Media("one").frame(width: 200, height: 40)
        }
    "#;
    let inner = "state text = \"\"\nTextField(\"In\", text: $text).frame(width: 200, height: 40)";
    let heard = run_sized(source, 80., &[
        &|page, heard| embed(page, "one", inner, heard, "inner "),
        &|page, _| page.focus_field("out", false),
        &|page, _| page.compose("ka", None),
        &|page, _| press(page, "ctrl-f"),
        &|_, heard| take(heard, "marked"),
        &|page, _| click(page, 20., 60.),
        &|page, _| page.compose("ka", None),
        &|page, _| press(page, "ctrl-f"),
        &|_, heard| take(heard, "marked inside"),
        &|page, _| page.compose("", None),
        &|page, _| press(page, "ctrl-f"),
        &|page, _| press(page, "tab"),
    ]);
    assert_eq!(heard, ["marked", "marked inside", "window search"]);
}

#[test]
fn a_key_that_the_inner_page_does_not_take_goes_to_the_page_around_it() {
    let source = r#"
        on key(name) { if name == "never" { ui.pass() } else { emit("window", name) } }
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50)
            Media("one").frame(width: 200, height: 50)
        }
    "#;
    let inner = "on key(name) { if name == \"left\" { emit(\"child\", name) } else { ui.pass() } }\nRect().fillWidth().fillHeight()";
    let heard = run_sized(source, 100., &[
        &|page, heard| embed(page, "one", inner, heard, ""),
        &|page, _| mouse_at(page, 100., 75., false),
        &|page, _| ["left", "right", "escape", "tab"].into_iter().for_each(|key| press(page, key)),
        &|page, _| mouse_at(page, 100., 25., false),
        &|page, _| press(page, "left"),
    ]);
    assert_eq!(heard, ["child left", "window right", "window escape", "window tab", "window left"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_paste_with_no_field_is_the_v_key() {
    let source = format!("{REPORTS}Rect().frame(width: 200, height: 100)");
    let heard = run(&source, &[&|page, _| ["ctrl-v", "ctrl-shift-v"].into_iter().for_each(|key| press(page, key))]);
    assert_eq!(heard, ["got v ctrl false", "got v shift+ctrl false"]);
}

#[test]
fn a_passed_key_or_paste_stays_out_of_the_field_that_took_the_focus() {
    let source = r#"
        state draft = "Important"
        state tag = ""
        state note = ""
        state title = ""
        on fieldKey(name, id) { if id == "note" { ui.focus("title") } else if id == "tag" { ui.focus("draft", true) }; ui.pass() }
        on paste(id, text) { if id == "tag" { ui.focus("draft", true) }; ui.pass() }
        VStack(spacing: 0) {
            TextField("Draft", text: $draft).id("draft").frame(width: 200, height: 30).onChange { emit("draft", newValue) }.onTap { emit("sent") }
            TextField("Tag", text: $tag).id("tag").frame(width: 200, height: 30).onChange { emit("tag", newValue) }
            TextField("Note", text: $note).lineLimit(3).id("note").frame(width: 200, height: 60).onChange { emit("note", newValue) }
            TextField("Title", text: $title).id("title").frame(width: 200, height: 30).onChange { emit("title", newValue) }
        }
    "#;
    let acts: [(&str, fn(&Page)); 5] = [
        ("backspace", |page| press(page, "backspace")),
        ("delete", |page| press(page, "delete")),
        ("enter", |page| press(page, "enter")),
        ("paste", |_| field::paste_keyboard("pasted", false)),
        ("shift-enter", |page| press(page, "shift-enter")),
    ];
    for (name, act) in acts {
        let from = if name == "shift-enter" { "note" } else { "tag" };
        let heard = run(source, &[
            &|page, _| page.focus_field(from, false),
            &|page, _| act(page),
            &|_, heard| take(heard, name),
            &|page, _| press(page, "z"),
        ]);
        let landed = if from == "note" { "title z" } else { "draft z" };
        assert_eq!(heard, [name, landed]);
    }
}

#[test]
fn a_passed_key_or_paste_still_acts_on_the_field_when_the_handler_ends_the_focus() {
    let source = r#"
        state first = ""
        on fieldKey(name) { if name == "return" { ui.unfocus() }; ui.pass() }
        on paste(id, text) { ui.unfocus(); ui.pass() }
        TextField("First", text: $first).id("first").frame(width: 200, height: 30).onChange { emit("first", newValue) }.onTap { emit("sent", first) }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("first", false),
        &|page, _| ["a", "b", "enter", "z"].into_iter().for_each(|key| press(page, key)),
        &|page, _| page.focus_field("first", false),
        &|_, _| field::paste_keyboard("cd", false),
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, ["first a", "first ab", "sent ab", "first abcd"]);
}

const GAME: &str = r##"
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().fill("#3a7d44").frame(width: 200, height: 40).offset(x: 0, y: 100).body(.static)
        Rect().fill("#e5484d").frame(width: 20, height: 40).offset(x: 20, y: 60).body(.platformer, speed: 100).id("hero")
    }.frame(width: 200, height: 100)
"##;

const HEARS_KEYS: &str = "on key(code, down) { emit(\"key\", code, down) }\n";

#[test]
fn a_field_that_takes_the_keys_lets_go_of_the_keys_of_a_game() {
    let source = format!("{HEARS_KEYS}state name = \"\"\nVStack(spacing: 0) {{ {GAME}\n TextField(\"Name\", text: $name).id(\"name\").frame(width: 200, height: 30) }}");
    let heard = run(&source, &[
        &|page, _| press(page, "right"),
        &|page, heard| {
            page.focus_field("name", false);
            take(heard, "typing");
        },
        &|page, _| {
            page.key("right", 32);
            press(page, "left");
            key_up(page, "left");
            key_up(page, "right");
        },
    ]);
    assert_eq!(heard, ["key right true", "key right false", "typing"]);
}

#[test]
fn an_inner_game_lets_go_of_its_keys_when_they_are_released_and_when_it_leaves() {
    let source = "state shown = true\nVStack(spacing: 0) { if shown { Media(\"one\").frame(width: 200, height: 100) } }.fillWidth().fillHeight().frame(alignment: .topLeading)";
    let game = format!("{HEARS_KEYS}{GAME}");
    let heard = run(source, &[
        &|page, heard| embed(page, "one", &game, heard, ""),
        &|page, _| mouse_at(page, 100., 50., false),
        &|page, _| {
            press(page, "up");
            key_up(page, "up");
        },
        &|_, heard| take(heard, "released"),
        &|page, _| press(page, "right"),
        &|page, heard| {
            take(heard, "replaced");
            embed(page, "one", &game, heard, "new ");
        },
        &|page, _| mouse_at(page, 100., 51., false),
        &|page, _| press(page, "right"),
        &|page, heard| {
            take(heard, "leaves");
            page.set("shown", Input::Bool(false));
        },
        &|_, _| {},
    ]);
    assert_eq!(heard, ["key up true", "key up false", "released", "key right true", "replaced", "key right false", "new key right true", "leaves", "new key right false"]);
}

#[test]
fn a_held_menu_key_opens_nothing() {
    let source = r#"Rect().fill(.red).frame(width: 100, height: 40).onTap {}.onMenu { emit("menu") }"#;
    let heard = run(source, &[
        &|page, _| press(page, "tab"),
        &|page, heard| {
            page.key("menu", 32);
            take(heard, "held");
        },
        &|page, _| press(page, "menu"),
    ]);
    assert_eq!(heard, ["held", "menu"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_passed_shortcut_arrives_as_its_letter() {
    let source = "on key(name, modifiers) { emit(\"got\", name, modifiers); ui.pass() }\nRect().frame(width: 200, height: 100)";
    let heard = run(source, &[&|page, _| ["ctrl-f", "ctrl-7", "ctrl-l"].into_iter().for_each(|key| press(page, key))]);
    assert_eq!(heard, ["got search ctrl", "got f ctrl", "got cmd7 ctrl", "got 7 ctrl", "got l ctrl"]);
}

#[test]
fn tab_reaches_a_document_that_can_pass_it_before_the_focus_moves() {
    let source = r#"
        state taken = true
        on key(name, modifiers) { if name == "tab" && taken { taken = false; emit("tab", modifiers) } else { ui.pass() } }
        Button("One") { emit("pressed") }.id("button")
    "#;
    let heard = run(source, &[
        &|page, _| press(page, "shift-tab"),
        &|page, heard| {
            take(heard, "asked");
            press(page, "enter");
        },
        &|page, _| press(page, "tab"),
        &|page, _| press(page, "enter"),
    ]);
    assert_eq!(heard, ["tab shift", "asked", "pressed"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn an_open_menu_of_an_inner_field_keeps_the_shortcuts() {
    let source = "on key(name) { emit(\"window\", name) }\nMedia(\"one\").fillWidth().fillHeight()";
    let inner = "TextField(\"Name\").frame(width: 200, height: 100)";
    let heard = run(source, &[
        &|page, heard| embed(page, "one", inner, heard, "inner "),
        &|page, _| click(page, 100., 100.),
        &|page, _| press(page, "ctrl-f"),
        &|page, heard| {
            take(heard, "menu");
            page.click([100., 100.], true);
        },
        &|_, _| {},
        &|page, _| press(page, "ctrl-f"),
    ]);
    assert_eq!(heard, ["window search", "menu"]);
}

#[test]
fn a_passed_shift_return_adds_a_line_only_to_a_field_that_keeps_the_keys() {
    let source = r#"
        state note = ""
        state title = ""
        state moves = false
        on fieldKey(name, id, send, modifiers) { emit("field", name, id, send, modifiers); if moves { ui.focus("title") }; ui.pass() }
        VStack(spacing: 0) {
            TextField("Note", text: $note).lineLimit(3).id("note").frame(width: 200, height: 80).onChange { emit("note", newValue) }.onTap { emit("sent", note) }
            TextField("Title", text: $title).id("title").frame(width: 200, height: 40).onChange { emit("title", newValue) }
        }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("note", false),
        &|page, _| ["a", "shift-enter", "enter"].into_iter().for_each(|key| press(page, key)),
        &|page, _| assert!(page.set("moves", Input::Bool(true))),
        &|page, _| press(page, "shift-enter"),
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, [
        "note a", "field return note false shift", "note a\n", "field return note true ", "sent a\n", "field return note false shift", "title z",
    ]);
}

#[test]
fn a_passed_key_ends_when_its_field_is_gone() {
    let source = r#"
        state open = true
        on fieldKey(name) { open = false; ui.pass() }
        on key(name) { emit("key", name) }
        VStack { if open { TextField("Name").id("name").onTap { emit("sent") } } }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("name", false),
        &|page, _| press(page, "enter"),
        &|_, _| {},
        &|page, _| press(page, "left"),
    ]);
    assert_eq!(heard, ["key return", "key left"]);
}

mod beside;
mod inside;

#[test]
fn a_press_on_a_segment_takes_the_keys_from_the_focused_view() {
    const TABS: &str = r#"
        state tab = 0
        VStack(spacing: 0) { Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").id("tabs") }.frame(width: 400, height: 100)
    "#;
    film(TABS, [400., 100.], |index, page| {
        match index {
            0 => press(page, "tab"),
            1 => {
                assert!(page.with(|page| page.focused_identity()).flatten().is_some());
                hold(page, 200., 50.);
            }
            2 => {
                assert!(page.with(|page| page.focused_identity()).flatten().is_none());
                let interaction = loom_bridge::query(page.0.id, &[Input::Text("segmentInteraction"), Input::Text("tabs")]).unwrap();
                assert_ne!(interaction[0], 0, "the strip follows the press");
            }
            3 => let_go(page, 200., 50.),
            _ => return false,
        }
        true
    });
}
