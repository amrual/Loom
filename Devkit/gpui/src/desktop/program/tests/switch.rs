use super::{super::System, *};
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};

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

fn bound() -> [NamedBinding<'static, 'static>; 3] {
    let function = |name, max_arguments| NamedBinding { name, kind: FunctionKind::Action, access: Trust::App, min_arguments: 0, max_arguments, replies: &[] };
    [function("ui.pass", 0), function("ui.focus", 2), function("ui.unfocus", 0)]
}

struct Hears(Heard, &'static str);

impl Program for Hears {
    fn event(&mut self, _: &Page, name: &str, args: &[Input<'_>]) {
        let text = args.iter().map(|arg| match arg {
            Input::Text(text) => format!(" {text}"),
            Input::Bool(flag) => format!(" {flag}"),
            Input::Int(number) => format!(" {number}"),
            Input::Double(number) => format!(" {number}"),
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

    fn darkened(&mut self, _: &Page, is_dark: bool) {
        self.0.borrow_mut().push(format!("{}dark {is_dark}", self.1));
    }
}

fn embed(page: &Page, slot: &str, source: &str, heard: &Heard, name: &'static str) -> Page {
    let bytes = compiled(source);
    let environment = Environment::new(&[], &[]).unwrap();
    let functions = bound();
    let document = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &functions, environment, passes_through: false };
    page.embed(slot, document, Hears(heard.clone(), name)).unwrap()
}

type Step<'a> = &'a dyn Fn(&Page, &Heard);

fn run(source: &str, size: [f32; 2], steps: &[Step<'_>]) -> Vec<String> {
    let _guard = exclusive();
    let bytes = compiled(source);
    let heard = Heard::default();
    let functions = bound();
    let environment = Environment::new(&[], &[]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &functions, environment, pictures: Rc::new(|_| None), models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    let told = heard.clone();
    picture(document, size, 1., Hears(heard.clone(), ""), move |index, page| {
        steps.get(index as usize).inspect(|step| step(page, &told)).is_some()
    })
    .unwrap();
    heard.take()
}

fn mark(heard: &Heard, mark: impl Into<String>) {
    heard.borrow_mut().push(mark.into());
}

fn presses(page: &Page, names: &[&'static str]) {
    names.iter().for_each(|&name| press(page, name));
}

fn key_up(page: &Page, name: &'static str) {
    page.input(PlatformInput::KeyUp(KeyUpEvent { keystroke: Keystroke::parse(name).unwrap() }));
}

fn edits(page: &Page) -> bool {
    loom_bridge::with_page(page.0.id, |page| page.focused_identity()).flatten().is_some()
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_document_gets_every_key_by_its_documented_name() {
    let source = r#"
        on key(name, modifiers, repeated) { emit("got", name, modifiers, repeated) }
        Rect().frame(width: 200, height: 100)
    "#;
    let heard = run(source, [200., 100.], &[
        &|page, _| presses(page, &["left", "right", "up", "down", "escape", "home", "end", "space", "pageup", "pagedown", "enter", "backspace", "delete"]),
        &|page, _| press(page, "ctrl-shift-down"),
        &|page, _| page.key("down", 32),
        &|page, _| press(page, "tab"),
    ]);
    let mut known = ["left", "right", "up", "down", "escape", "home", "end", "space", "pageUp", "pageDown", "return", "delete", "forwardDelete"].map(|name| format!("got {name}  false")).to_vec();
    known.extend(["got down shift+ctrl false".to_owned(), "got down  true".to_owned()]);
    assert_eq!(heard, known);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_shortcut_goes_to_the_inner_page_under_the_pointer_before_the_window() {
    let inner = "on key(name) { if name == \"j\" { emit(\"got\", name) } else { ui.pass() } }\nRect().fillWidth().fillHeight()";
    let source = "on key(name) { emit(\"got\", name) }\nMedia(\"one\").fillWidth().fillHeight()";
    let heard = run(source, [200., 100.], &[
        &|page, heard| _ = embed(page, "one", inner, heard, "inner "),
        &|page, _| mouse_at(page, 100., 50., false),
        &|page, _| presses(page, &["ctrl-j", "ctrl-k"]),
    ]);
    assert_eq!(heard, ["inner got j", "got k"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_inner_page_that_holds_the_keyboard_is_asked_before_the_one_under_the_pointer() {
    let child = "on key(name) { if name == \"tab\" || name == \"j\" { emit(\"got\", name) } else { ui.pass() } }\nTextField(\"One\").id(\"button\")";
    let source = "VStack(spacing: 0) { Media(\"one\").frame(width: 200, height: 50); Media(\"two\").frame(width: 200, height: 50) }";
    let first = RefCell::new(None);
    let heard = run(source, [200., 100.], &[
        &|page, heard| {
            *first.borrow_mut() = Some(embed(page, "one", child, heard, "first "));
            embed(page, "two", child, heard, "second ");
        },
        &|_, _| first.borrow().as_ref().unwrap().focus_field("button", false),
        &|_, heard| {
            assert!(edits(first.borrow().as_ref().unwrap()));
            heard.borrow_mut().clear();
        },
        &|page, _| mouse_at(page, 100., 75., false),
        &|page, _| presses(page, &["tab", "ctrl-j"]),
    ]);
    assert_eq!(heard, ["first got tab", "first got j"]);
}

#[test]
fn a_focused_field_keeps_the_keys_until_escape_ends_it() {
    let source = r#"
        on key(name) { emit("got", name) }
        VStack { TextField("Name").id("name") }
    "#;
    let heard = run(source, [200., 100.], &[
        &|page, _| page.focus_field("name", false),
        &|page, _| presses(page, &["left", "escape"]),
        &|page, heard| {
            assert!(!edits(page));
            mark(heard, "ended");
        },
        &|page, _| press(page, "left"),
    ]);
    assert_eq!(heard, ["ended", "got left"]);
}

#[test]
fn an_inner_page_that_is_closed_gets_no_more_keys() {
    let source = r#"
        state open = true
        on key(name) { emit("window", name) }
        VStack(spacing: 0) { if open { Media("one").frame(width: 200, height: 100) } }.frame(width: 200, height: 100)
    "#;
    let inner = "on key(name) { emit(\"child\", name) }\nRect().fillWidth().fillHeight()";
    let heard = run(source, [200., 100.], &[
        &|page, heard| _ = embed(page, "one", inner, heard, ""),
        &|page, _| mouse_at(page, 100., 50., false),
        &|page, _| press(page, "enter"),
        &|page, _| _ = page.set("open", Input::Bool(false)),
        &|page, _| press(page, "enter"),
    ]);
    assert_eq!(heard, ["child return", "window return"]);
}

#[test]
fn a_change_that_moves_the_focus_types_on_into_the_new_field() {
    let source = r#"
        state a = ""
        state b = ""
        VStack(spacing: 0) {
            TextField("A", text: $a).id("a").frame(width: 200, height: 40).onChange { emit("a", newValue); ui.focus("b") }
            TextField("B", text: $b).id("b").frame(width: 200, height: 40).onChange { emit("b", newValue) }
        }
    "#;
    let heard = run(source, [200., 80.], &[
        &|page, _| page.focus_field("a", false),
        &|page, _| press(page, "x"),
        &|_, _| {},
        &|page, _| press(page, "y"),
    ]);
    assert_eq!(heard, ["a x", "b y"]);
}

#[test]
fn an_inner_field_keeps_the_arrows_and_return_from_both_documents() {
    let inner = r#"
        state text = ""
        on key(name) { emit("child", name) }
        TextField("Name", text: $text).id("name").onChange { emit("typed", newValue) }.onTap { emit("sent") }.frame(width: 200, height: 100)
    "#;
    let held = RefCell::new(None);
    let heard = run("on key(name) { emit(\"page\", name) }\nMedia(\"one\").fillWidth().fillHeight()", [200., 100.], &[
        &|page, heard| *held.borrow_mut() = Some(embed(page, "one", inner, heard, "")),
        &|_, _| held.borrow().as_ref().unwrap().focus_field("name", false),
        &|page, _| presses(page, &["a", "b"]),
        &|page, _| presses(page, &["left", "backspace", "enter"]),
    ]);
    assert_eq!(heard, ["typed a", "typed ab", "typed b", "sent"]);
}

#[test]
fn a_field_that_loses_the_focus_can_end_it_or_hand_it_on() {
    let source = r#"
        state q = ""
        state a = ""
        state b = ""
        VStack(spacing: 0) {
            SearchField("Search", text: $q).id("search").onFocus { emit("search", focused); if !focused { ui.unfocus() } }
            TextField("A", text: $a).id("a").onFocus { emit("a", focused); if !focused { ui.focus("b") } }
            TextField("B", text: $b).id("b").onChange { emit("b", newValue) }
        }
    "#;
    let heard = run(source, [200., 120.], &[
        &|page, _| page.focus_field("search", false),
        &|page, _| press(page, "escape"),
        &|page, heard| {
            assert!(!edits(page));
            mark(heard, "ended");
        },
        &|page, _| page.focus_field("a", false),
        &|page, _| press(page, "escape"),
        &|_, _| {},
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, ["search true", "search false", "ended", "a true", "a false", "b z"]);
}

fn first_state(page: &Page) -> String {
    page.read(|page| page.session.values().text(page.session.state()[0]).unwrap()).unwrap()
}

#[test]
fn a_passed_key_or_paste_acts_on_what_the_handler_changed() {
    let source = r#"
        state code = ""
        on fieldKey(name) { if name == "delete" { code = "" }; ui.pass() }
        on paste(id, text) { code = ""; ui.pass() }
        TextField("Code", text: $code).id("code")
    "#;
    let heard = run(source, [200., 100.], &[
        &|page, _| page.focus_field("code", false),
        &|page, _| presses(page, &["1", "2", "3", "4", "left"]),
        &|page, heard| mark(heard, first_state(page)),
        &|page, _| press(page, "backspace"),
        &|page, heard| mark(heard, first_state(page)),
        &|page, _| presses(page, &["o", "l", "d"]),
        &|_, _| field::paste_keyboard("new", false),
        &|page, heard| mark(heard, first_state(page)),
    ]);
    assert_eq!(heard, ["1234", "", "new"]);
}

#[test]
fn a_focus_finds_the_field_and_the_text_that_the_same_action_shows() {
    let source = r#"
        state step = 1
        state first = "old"
        state two = ""
        on next() { step = 2; ui.focus("name") }
        on fill() { first = "abcdef"; ui.focus("first", true) }
        VStack(spacing: 0) {
            if step == 1 { VStack { TextField("One") }.id("name") } else { HStack { TextField("Two", text: $two).id("two").onChange { emit("two", newValue) } }.id("name") }
            TextField("First", text: $first).id("first").onChange { emit("first", newValue) }
        }
    "#;
    let heard = run(source, [200., 100.], &[
        &|page, _| _ = page.handle("next", &[]),
        &|page, _| press(page, "x"),
        &|page, _| page.focus_field("first", false),
        &|page, _| _ = page.handle("fill", &[]),
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, ["two x", "first z"]);
}

#[test]
fn a_focus_waits_for_a_field_that_is_about_to_appear_and_not_for_a_missing_one() {
    let source = r#"
        state open = false
        on key(name) { if name == "end" { open = true; ui.focus("search") } else if name == "home" { ui.focus("missing") } else { ui.pass() } }
        VStack { Text("Title"); if open { TextField("Search").id("search") } }
    "#;
    let edited = |page: &Page, heard: &Heard| mark(heard, edits(page).to_string());
    let heard = run(source, [200., 100.], &[
        &|page, _| press(page, "home"),
        &edited,
        &|page, _| press(page, "end"),
        &edited,
        &|page, _| page.end_typing(),
        &edited,
    ]);
    assert_eq!(heard, ["false", "true", "false"]);
}

const HANDLE: &str = r#"
    VStack(spacing: 0) {
        Rect().frame(width: 100, height: 50).cursor("resizeUpDown").onDrag {}
        Rect().frame(width: 100, height: 50).cursor("pointingHand")
        Rect().frame(width: 100, height: 100)
    }
"#;

fn pointers(steps: &[Step<'_>]) -> Vec<String> {
    let cursor = |page: &Page, heard: &Heard| mark(heard, format!("{:?}", page.0.hands.cursor()));
    let seen = |page: &Page, y: f32, held| mouse_at(page, 20., y, held);
    let (top, middle, bottom) = (move |page: &Page, _: &Heard| seen(page, 20., false), move |page: &Page, _: &Heard| seen(page, 70., false), move |page: &Page, _: &Heard| seen(page, 150., false));
    let mut whole: Vec<Step<'_>> = vec![&top, &cursor, &middle, &cursor, &bottom, &cursor];
    for step in steps {
        whole.push(step);
        whole.push(&cursor);
    }
    let heard = run(HANDLE, [100., 200.], &whole);
    let [resize, hand, arrow] = [0, 1, 2].map(|at| heard[at].clone());
    assert!(resize != hand && hand != arrow && arrow != resize, "{heard:?}");
    heard[3..].iter().map(|code| [(&resize, "resize"), (&hand, "hand"), (&arrow, "arrow")].iter().find(|(known, _)| *known == code).map_or_else(|| code.clone(), |(_, name)| (*name).to_owned())).collect()
}

#[test]
fn a_dragged_handle_keeps_its_pointer_until_the_button_goes_up() {
    let shown = pointers(&[
        &|page, _| mouse_at(page, 20., 20., false),
        &|page, _| hold(page, 20., 20.),
        &|page, _| mouse_at(page, 20., 70., true),
        &|page, _| mouse_at(page, 20., 150., true),
        &|page, _| page.input(PlatformInput::MouseExited(MouseExitEvent { position: at(20., 250.), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() })),
        &|page, _| mouse_at(page, 20., 70., true),
        &|page, _| let_go(page, 20., 70.),
        &|page, _| mouse_at(page, 20., 150., false),
    ]);
    assert_eq!(shown, ["resize", "resize", "resize", "resize", "resize", "resize", "hand", "arrow"]);
}

#[test]
fn a_press_beside_a_handle_keeps_the_arrow_over_it() {
    let shown = pointers(&[
        &|page, _| mouse_at(page, 20., 150., false),
        &|page, _| hold(page, 20., 150.),
        &|page, _| mouse_at(page, 20., 70., true),
        &|page, _| mouse_at(page, 20., 20., true),
        &|page, _| mouse_at(page, 20., 20., false),
    ]);
    assert_eq!(shown, ["arrow", "arrow", "arrow", "arrow", "resize"]);
}

#[test]
fn a_press_that_is_taken_away_frees_the_pointer() {
    let shown = pointers(&[
        &|page, _| mouse_at(page, 20., 20., false),
        &|page, _| hold(page, 20., 20.),
        &|page, _| page.pointer(4, [0.; 2], 0, 0, 0),
        &|page, _| mouse_at(page, 20., 70., true),
    ]);
    assert_eq!(shown, ["resize", "resize", "resize", "hand"]);
}

#[test]
fn a_selection_dragged_off_its_text_keeps_the_text_pointer() {
    let source = r#"
        VStack(spacing: 0) {
            Text("Selectable words in a row").frame(width: 200, height: 50).selectable()
            Rect().frame(width: 200, height: 50).cursor("pointingHand").onTap {}
            Rect().frame(width: 200, height: 100)
        }
    "#;
    let cursor = |page: &Page, heard: &Heard| mark(heard, format!("{:?}", page.0.hands.cursor()));
    let heard = run(source, [200., 200.], &[
        &|page, _| mouse_at(page, 90., 25., false),
        &cursor,
        &|page, _| mouse_at(page, 90., 150., false),
        &cursor,
        &|page, _| mouse_at(page, 90., 25., false),
        &|page, _| hold(page, 90., 25.),
        &|page, _| mouse_at(page, 120., 70., true),
        &cursor,
        &|page, _| mouse_at(page, 120., 150., true),
        &cursor,
        &|page, _| let_go(page, 120., 150.),
        &|page, _| mouse_at(page, 120., 151., false),
        &cursor,
    ]);
    let [beam, arrow] = [heard[0].clone(), heard[1].clone()];
    assert_ne!(beam, arrow);
    assert_eq!(heard[2..], [beam.clone(), beam, arrow]);
}

fn wheel(page: &Page, x: f32, y: f32, delta: ScrollDelta, touch_phase: TouchPhase) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta, touch_phase, ..Default::default() }));
}

fn pixels(page: &Page, [x, y]: [f32; 2], [dx, dy]: [f32; 2], phase: TouchPhase) {
    wheel(page, x, y, ScrollDelta::Pixels(point(px(dx), px(dy))), phase);
}

fn notches(page: &Page, y: f32, lines: f32) {
    wheel(page, 100., y, ScrollDelta::Lines(point(0., lines)), TouchPhase::Moved);
}

const HANDLERS: &str = r#"
    state turned = 0
    VStack(spacing: 0) {
        Rect().frame(width: 200, height: 60).onScroll { turned += dy; emit("wheel", turned) }
        Rect().frame(width: 200, height: 40).onSwipe { emit("swipe", direction) }
    }
"#;

#[test]
fn a_wheel_and_a_touchpad_stay_with_the_handler_they_began_over() {
    let heard = run(HANDLERS, [200., 100.], &[
        &|page, _| notches(page, 20., -2.),
        &|page, heard| {
            notches(page, 80., -1.);
            mark(heard, "notched");
        },
        &|page, _| pixels(page, [100., 20.], [0., -3.], TouchPhase::Moved),
        &|page, _| pixels(page, [100., 80.], [0., -4.], TouchPhase::Moved),
        &|page, _| pixels(page, [100., 80.], [0., 0.], TouchPhase::Ended),
        &|page, heard| {
            mark(heard, "lifted");
            pixels(page, [100., 80.], [0., -4.], TouchPhase::Moved);
        },
    ]);
    let mut wheels = heard.iter().filter(|event| event.starts_with("wheel")).collect::<Vec<_>>();
    wheels.dedup();
    assert_eq!(wheels, ["wheel -2", "wheel -5", "wheel -9"], "{heard:?}");
}

#[test]
fn a_sideways_touchpad_gesture_swipes_once() {
    let heard = run(HANDLERS, [200., 100.], &[
        &|page, _| pixels(page, [100., 80.], [-20., 0.], TouchPhase::Started),
        &|page, _| (0..3).for_each(|_| pixels(page, [100., 80.], [-20., 0.], TouchPhase::Moved)),
        &|page, _| pixels(page, [100., 80.], [0., 0.], TouchPhase::Ended),
    ]);
    assert_eq!(heard, ["swipe 1"]);
}

#[test]
fn a_wheel_tells_the_inner_page_it_turns_the_time_of_the_window() {
    let held = RefCell::new(None);
    let heard = run("Media(\"one\").fillWidth().fillHeight()", [200., 100.], &[
        &|page, heard| *held.borrow_mut() = Some(embed(page, "one", "ScrollView { Rect().frame(width: 200, height: 900) }", heard, "")),
        &|page, _| page.wait(5.),
        &|page, _| notches(page, 50., -1.),
        &|page, heard| {
            let [window, inner] = [page, held.borrow().as_ref().unwrap()].map(|page| page.0.view.get().now);
            mark(heard, format!("{} {}", window >= 5., inner == window));
        },
    ]);
    assert_eq!(heard, ["true true"]);
}

const GAME: &str = "on key(code, down) { emit(\"key\", code, down) }\nPhysics(gravity: [0, 0], bounds: false) { Rect().frame(width: 20, height: 20).body(.platformer) }.frame(width: 200, height: 50)";

#[test]
fn a_game_without_the_keys_hears_no_key_and_no_release() {
    let source = "VStack(spacing: 0) { Media(\"one\").frame(width: 200, height: 50); Media(\"two\").frame(width: 200, height: 50) }";
    let heard = run(source, [200., 100.], &[
        &|page, heard| {
            embed(page, "one", GAME, heard, "one ");
            embed(page, "two", GAME, heard, "two ");
        },
        &|page, _| {
            press(page, "w");
            key_up(page, "w");
        },
        &|_, heard| mark(heard, "pressed"),
        &|page, _| { hold(page, 100., 25.); let_go(page, 100., 25.) },
        &|page, _| {
            press(page, "w");
            key_up(page, "w");
        },
    ]);
    assert_eq!(heard, ["pressed", "one key w true", "one key w false"]);
}

#[test]
fn a_platformer_holds_a_letter_until_it_is_released() {
    let source = r#"
        import p2d
        state held = []
        on look() { held = p2d.keys(); emit("held", join(held, " ")) }
        Physics(gravity: [0, 0], bounds: false) {
            Rect().frame(width: 20, height: 20).offset(x: 20, y: 40).body(.platformer, speed: 100).id("hero")
        }.frame(width: 200, height: 100)
    "#;
    let heard = run(source, [200., 100.], &[
        &|page, _| press(page, "d"),
        &|page, _| _ = page.handle("look", &[]),
        &|page, _| key_up(page, "d"),
        &|page, _| _ = page.handle("look", &[]),
    ]);
    assert_eq!(heard, ["held d", "held "]);
}

#[test]
fn a_shift_press_elsewhere_keeps_the_selection_and_still_taps() {
    let source = r#"
        VStack(alignment: .leading, spacing: 0) {
            Text("one two three").selectable().frame(height: 60)
            Text("a rather long second line").selectable().frame(height: 40)
            Rect().frame(width: 300, height: 60).onTap { emit("tap") }
        }.frame(width: 300, height: 160, alignment: .topLeading)
    "#;
    let click = |page: &Page, [x, y]: [f32; 2], clicks: usize, shift: bool| {
        let (button, position, modifiers) = (MouseButton::Left, at(x, y), Modifiers { shift, ..Default::default() });
        page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse: false }));
        page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: clicks }));
    };
    let chosen = |page: &Page, heard: &Heard| mark(heard, loom_bridge::selected_text(page.0.id).unwrap_or_default());
    let heard = run(source, [300., 160.], &[
        &|page, _| click(page, [8., 30.], 2, false),
        &chosen,
        &|page, _| click(page, [120., 80.], 1, true),
        &chosen,
        &|page, _| click(page, [290., 130.], 1, true),
        &chosen,
        &|page, _| click(page, [120., 80.], 1, false),
        &chosen,
    ]);
    assert_eq!(heard, ["one", "one", "tap", "one", ""]);
}

#[test]
fn an_open_window_turns_dark_and_back_as_the_system_does() {
    let heard = run("Rect()", [100., 100.], &[
        &|page, _| page.follow_system(System { is_dark: true, ..System::default() }),
        &|page, _| page.follow_system(System { is_dark: true, ..System::default() }),
        &|page, _| page.follow_system(System::default()),
    ]);
    assert_eq!(heard, ["dark true", "dark false"]);
}

#[test]
fn nothing_is_described_while_no_screen_reader_listens() {
    let source = "Rect().frame(width: 100, height: 40).accessibility(\"Load\", role: \"button\").onTap { emit(\"loaded\") }";
    let heard = run(source, [100., 40.], &[
        &|_, _| {},
        &|page, _| {
            assert!(page.describe().is_infinite());
            let area = loom_bridge::Frame { x: 0., y: 0., width: 100., height: 40. };
            let (_, items) = loom_bridge::spoken_items(page.0.id, false, area).unwrap();
            assert_eq!(items.len(), 1);
            for item in items {
                page.perform(1 << 61 | item.identity, item.told.part, 0, 0., "");
            }
        },
    ]);
    assert_eq!(heard, Vec::<String>::new());
}

#[test]
fn a_field_of_both_directions_is_told_as_runs_of_one_line() {
    let text = "ab שלום 12";
    let source = format!("state note = \"{text}\"\nTextField(\"Note\", text: $note).id(\"note\").frame(width: 300, height: 40)");
    let heard = run(&source, [300., 40.], &[
        &|page, _| page.focus_field("note", false),
        &|page, heard| {
            let area = loom_bridge::Frame { x: 0., y: 0., width: 300., height: 40. };
            let (_, items) = loom_bridge::spoken_items(page.0.id, true, area).unwrap();
            let speech = items.iter().find_map(|item| item.text.as_ref()).unwrap();
            let mut from = 0;
            let mut tops = Vec::new();
            for (at, run) in speech.runs.runs().enumerate() {
                let end = from + run.characters.iter().map(|&bytes| usize::from(bytes)).sum::<usize>();
                mark(heard, format!("{}|{} {}", text[from..end].trim(), run.joins_previous, run.is_backwards));
                tops.push(speech.lines[at].as_ref().unwrap().frame.y);
                from = end;
            }
            assert!(tops.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.5), "{tops:?}");
        },
    ]);
    assert_eq!(heard, ["ab|false false", "שלום|true true", "12|true false"]);
}

#[test]
fn a_resting_pointer_over_an_inner_page_asks_for_no_frames() {
    let source = r#"
        state n = 1
        VStack(spacing: 0) {
            Media("inner").frame(width: 200, height: 50)
            for i in range(n) key i { Rect().frame(width: 200, height: 10) }
        }.frame(width: 200, height: 100, alignment: .top)
    "#;
    let outer = compiled(source);
    let inner = compiled("Rect().fillWidth().fillHeight().onHover { emit(\"hover\", hovering) }");
    let _guard = exclusive();
    let environment = || Environment::new(&[], &[]).unwrap();
    let document = Document {
        bytes: &outer, trust: Trust::App, is_dark: false, is_right_to_left: false, background: None, glass: None,
        state: &[], functions: &[], environment: environment(), pictures: Rc::new(|_| None),
        models: Vec::new(), sounds: None, fonts: None, menu: None, is_fixture: false, checks_words: false,
    };
    let _shown = Shown;
    let heard = Heard::default();
    let page = Page::start(document, [200., 100.], 1., false, Box::new(Hears(Heard::default(), ""))).unwrap();
    let within = Within { bytes: &inner, trust: Trust::App, state: &[], functions: &[], environment: environment(), passes_through: false };
    page.embed("inner", within, Hears(heard.clone(), "")).unwrap();
    show(&page);
    let mut woken = Vec::new();
    window::capture([200., 100.], 1., hooks(), |index| {
        page.wait(1.);
        page.frame([200., 100.], 1., page.0.view.get().now);
        match index {
            0 => mouse_at(&page, 50., 20., false),
            3..8 => {
                woken.push(window::wake_is_asked());
                mouse_at(&page, 50. + index as f32 % 5., 20., false);
            }
            8 => assert!(page.set("n", Input::Int(3))),
            10 | 11 => woken.push(window::wake_is_asked()),
            _ => return index < 12,
        }
        true
    }).unwrap().unwrap();
    assert_eq!(woken, [false; 7]);
    assert_eq!(heard.take(), ["hover true"]);
}

#[test]
fn rows_moved_by_an_animated_insert_under_a_resting_pointer_hear_their_hover() {
    let source = r#"
        state items = [1, 2, 3, 4, 5]
        on go() { withAnimation(0.3) { items = [0] + items } }
        List(spacing: 0) { for i in items key i { Rect().frame(width: 400, height: 50).onHover { emit("hover", i, hovering) } } }.frame(width: 400, height: 300, alignment: .topLeading)
    "#;
    let later: Step<'_> = &|page, _| page.wait(0.05);
    let mut steps: Vec<Step<'_>> = vec![
        &|page, _| mouse_at(page, 50., 125., false),
        later,
        &|page, heard| { mark(heard, "inserted"); _ = page.handle("go", &[]) },
    ];
    steps.extend([later; 12]);
    let heard = run(source, [400., 300.], &steps);
    assert_eq!(heard, ["hover 3 true", "inserted", "hover 3 false", "hover 2 true"]);
}

#[test]
fn a_selection_dragged_off_its_text_keeps_the_text_pointer() {
    const WORDS: &str = r#"
        VStack(spacing: 0) {
            Text("Selectable words in a row").frame(width: 200, height: 50).selectable()
            Rect().frame(width: 200, height: 50).cursor("pointingHand").onTap {}
            Rect().frame(width: 200, height: 100)
        }
    "#;
    let cursor = |page: &Page, heard: &Heard| mark(heard, format!("{:?}", page.0.hands.cursor()));
    let heard = run(WORDS, [200., 200.], &[
        &|page, _| mouse_at(page, 90., 150., false),
        &cursor,
        &|page, _| mouse_at(page, 90., 25., false),
        &cursor,
        &|page, _| hold(page, 90., 25.),
        &|page, _| mouse_at(page, 120., 70., true),
        &cursor,
        &|page, _| mouse_at(page, 120., 150., true),
        &cursor,
        &|page, _| let_go(page, 120., 150.),
        &cursor,
    ]);
    let [arrow, beam, over_button, below, released] = &heard[..] else { panic!("{heard:?}") };
    assert_ne!(arrow, beam, "{heard:?}");
    assert_eq!([over_button, below, released], [beam, beam, arrow], "{heard:?}");
}
