use super::*;
use super::super::super::window::take_asked;
use loom_bridge::commands::typing;

const SIZE: [f32; 2] = [300., 400.];
const KINDS: [&str; 3] = [
    r#"TextField("Note", text: $note)"#,
    r#"TextField("Note", text: $note).lineLimit(4)"#,
    r#"SearchField("Find", text: $note)"#,
];
const TWO_FIELDS: &str = r#"
    state note = ""
    state draft = ""
    VStack(spacing: 10) {
        TextField("Note", text: $note).fillWidth().id("note")
        TextField("Draft", text: $draft).lineLimit(4).fillWidth().id("draft")
    }
"#;

fn filled(body: &str) -> String {
    format!("state note = \"one two three\"\nstate other = \"abc def\"\nstate code = \"\"\nVStack {{ {body} }}")
}

type Step<'a> = Box<dyn FnMut(&Page) + 'a>;

fn play<'a>(source: &str, mut steps: Vec<Step<'a>>) {
    take_asked();
    let count = steps.len();
    let mut played = 0;
    film(source, SIZE, |index, page| {
        let Some(step) = steps.get_mut(index as usize) else { return false };
        step(page);
        played += 1;
        true
    });
    assert_eq!(played, count);
}

fn step<'a>(run: impl FnMut(&Page) + 'a) -> Step<'a> {
    Box::new(run)
}

fn focus(page: &Page, id: &str) {
    page.type_row(&[Input::Int(typing::FOCUS), Input::Text(id), Input::Int(0)]);
}

fn text(page: &Page) -> String {
    loom_bridge::with_page(page.0.id, |page| page.field_edit().unwrap().text().to_owned()).unwrap()
}

fn selection(page: &Page) -> std::ops::Range<usize> {
    loom_bridge::with_page(page.0.id, |page| page.field_edit().unwrap().selection()).unwrap()
}

fn focused(page: &Page, id: &str) -> bool {
    loom_bridge::with_page(page.0.id, |page| {
        let field = page.named_instance(id)? as usize;
        Some(page.focused_identity()? == page.session().instances()[field].identity)
    })
    .unwrap()
    .unwrap_or(false)
}

fn value(page: &Page, slot: usize) -> String {
    loom_bridge::with_page(page.0.id, |page| page.session().values().text(page.session().state()[slot]).unwrap()).unwrap()
}

fn placing<'a>(offset: usize, spot: &'a Cell<[f32; 2]>) -> impl Iterator<Item = Step<'a>> {
    const CLICKS: u32 = 25;
    let found = Rc::new(RefCell::new(Vec::new()));
    (0..=CLICKS).map(move |index| {
        let found = found.clone();
        step(move |page| {
            let [left, y, _, height] = element(page, "note");
            let [x, y] = [left + 2. + 4. * index as f32, y + height / 2.];
            if index > 0 && selection(page) == (offset..offset) {
                found.borrow_mut().push(x - 4.);
            }
            if index < CLICKS {
                click(page, x, y);
            } else {
                let found = found.borrow();
                assert!(!found.is_empty(), "no place for {offset}");
                spot.set([(found[0] + found[found.len() - 1]) / 2., y]);
            }
        })
    })
}

fn button(page: &Page, button: MouseButton, [x, y]: [f32; 2]) {
    let (position, modifiers) = (at(x, y), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
}

fn offered(page: &Page) -> Option<Vec<String>> {
    loom_bridge::with_page(page.0.id, |page| page.edit_menus().open().map(|menu| menu.rows.iter().filter(|row| row.enabled).map(|row| row.title.clone()).collect())).unwrap()
}

fn element(page: &Page, id: &str) -> [f32; 4] {
    let frame = page.ask(&[Input::Text("frame"), Input::Text(id)]).unwrap();
    std::array::from_fn(|at| f64::from_le_bytes(frame[at * 8..(at + 1) * 8].try_into().unwrap()) as f32)
}

#[test]
fn a_press_on_the_next_field_takes_the_keyboard_there() {
    for kind in KINDS {
        let source = filled(&format!(r#"TextField("Other", text: $other).id("other").fillWidth(); {kind}.id("note").fillWidth()"#));
        let spot = Cell::new([0.; 2]);
        let mut steps = vec![step(|page| focus(page, "other")), step(|page| focus(page, "note"))];
        steps.extend(placing(4, &spot));
        steps.extend([
            step(|page| click(page, spot.get()[0], spot.get()[1])),
            step(|page| {
                assert!(focused(page, "note"), "{kind}");
                assert_eq!(selection(page), 4..4, "{kind}");
                page.type_character("x");
            }),
            step(|page| assert_eq!([text(page), value(page, 1)], ["one xtwo three", "abc def"], "{kind}")),
        ]);
        play(&source, steps);
    }
}

#[test]
fn a_right_click_keeps_the_undo_of_a_typed_text() {
    for (id, slot) in [("draft", 1), ("note", 0)] {
        let spot = Cell::new([0.; 2]);
        let spot = &spot;
        let mut steps = vec![step(move |page| {
            let [x, y, _, height] = element(page, id);
            spot.set([x + 20., y + height / 2.]);
            click(page, x + 20., y + height / 2.);
        })];
        steps.extend(["h", "e", "l", "l", "o"].map(|letter| step(move |page| page.type_character(letter))));
        steps.extend([
            step(move |page| {
                assert_eq!(value(page, slot), "hello", "{id}");
                button(page, MouseButton::Right, spot.get());
            }),
            step(move |page| {
                assert!(offered(page).is_some_and(|rows| rows.contains(&"Undo".to_owned())), "{id}");
                pick(page, "Undo");
            }),
            step(move |page| {
                assert_eq!(value(page, slot), "", "{id}");
                press(page, "ctrl-shift-z");
            }),
            step(move |page| assert_eq!(value(page, slot), "hello", "{id}")),
        ]);
        play(TWO_FIELDS, steps);
    }
}

#[test]
fn a_field_takes_letters_and_undo_after_its_menu_is_closed_with_escape() {
    let spot = Cell::new([0.; 2]);
    let spot = &spot;
    let mut steps = vec![step(move |page| {
        let [x, y, _, _] = element(page, "draft");
        spot.set([x + 20., y + 12.]);
        let [x, y, _, _] = element(page, "note");
        click(page, x + 20., y + 12.);
        press(page, "tab");
    })];
    steps.extend(["h", "e", "l", "l", "o"].map(|letter| step(move |page| page.type_character(letter))));
    steps.extend([
        step(|page| button(page, MouseButton::Right, spot.get())),
        step(|page| {
            assert!(offered(page).is_some());
            press(page, "escape");
        }),
        step(|page| {
            assert!(offered(page).is_none());
            assert!(focused(page, "draft"));
            page.type_character("x");
        }),
        step(|page| {
            let text = value(page, 1);
            assert_eq!([text.chars().count(), text.matches('x').count()], [6, 1]);
            for _ in 0..3 {
                press(page, "ctrl-z");
            }
        }),
        step(|page| assert_eq!(value(page, 1), "")),
    ]);
    play(TWO_FIELDS, steps);
}

#[test]
fn the_menu_keeps_the_selection_and_offers_what_can_be_done() {
    for kind in KINDS {
        let source = filled(&format!(r#"{kind}.id("note").fillWidth()"#));
        let rows = |names: &[&str]| Some(names.iter().map(|&name| name.to_owned()).collect::<Vec<_>>());
        let (two, six) = (Cell::new([0.; 2]), Cell::new([0.; 2]));
        let right = |page: &Page, spot: &Cell<[f32; 2]>| button(page, MouseButton::Right, spot.get());
        let copied = || take_asked().into_iter().filter(|asked| asked.starts_with("copy ")).collect::<Vec<_>>();
        let mut steps = vec![step(|page| focus(page, "note"))];
        steps.extend(placing(2, &two));
        steps.extend(placing(6, &six));
        steps.extend([
            step(|page| page.type_row(&[Input::Int(typing::SELECT), Input::Int(4), Input::Int(8)])),
            step(|page| right(page, &six)),
            step(|page| {
                assert_eq!(offered(page), rows(&["Cut", "Copy", "Paste", "Delete", "Select All"]), "{kind}");
                assert_eq!(selection(page), 4..8, "{kind}");
                take_asked();
                pick(page, "Cut");
            }),
            step(|page| {
                assert_eq!(text(page), "one three", "{kind}");
                assert_eq!(copied(), ["copy two "], "{kind}");
                right(page, &two);
            }),
            step(|page| {
                assert_eq!(offered(page), rows(&["Undo", "Paste", "Select All"]), "{kind}");
                assert_eq!(selection(page), 2..2, "{kind}");
                pick(page, "Undo");
            }),
            step(|page| {
                assert_eq!(text(page), "one two three", "{kind}");
                right(page, &two);
            }),
            step(|page| {
                assert!(offered(page).is_some_and(|rows| rows.contains(&"Redo".to_owned())), "{kind}");
                pick(page, "Redo");
            }),
            step(|page| {
                assert_eq!(text(page), "one three", "{kind}");
                right(page, &two);
            }),
            step(|page| pick(page, "Select All")),
            step(|page| right(page, &two)),
            step(|page| {
                assert_eq!(offered(page), rows(&["Undo", "Cut", "Copy", "Paste", "Delete"]), "{kind}");
                pick(page, "Delete");
            }),
            step(|page| assert_eq!(text(page), "", "{kind}")),
        ]);
        play(&source, steps);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_middle_button_pastes_at_its_place_and_not_over_the_selection() {
    for kind in KINDS {
        let source = filled(&format!(r#"{kind}.id("note").fillWidth()"#));
        let spot = Cell::new([0.; 2]);
        let mut steps = vec![step(|page| focus(page, "note"))];
        steps.extend(placing(4, &spot));
        steps.extend([
            step(|page| page.type_row(&[Input::Int(typing::SELECT), Input::Int(0), Input::Int(8)])),
            step(|page| {
                take_asked();
                button(page, MouseButton::Middle, spot.get());
            }),
            step(|page| {
                assert_eq!(take_asked().into_iter().filter(|asked| asked == "paste").count(), 1, "{kind}");
                window::loom_host_paste(false);
                page.commit("new ");
            }),
            step(|page| assert_eq!(text(page), "one new two three", "{kind}")),
        ]);
        play(&source, steps);
    }
}

const COMPOSER: &str = r#"
    state draft = ""
    VStack(spacing: 0) {
        TextField("Composer", text: $draft).frame(width: 300, height: 40).onChange { emit("composed", newValue) }
        Media("inner").frame(width: 300, height: 160)
    }
"#;

const DECLINING: &str = r#"
    meta acceptsFocus = false
    state query = ""
    VStack(spacing: 0) {
        TextField("Search", text: $query).frame(width: 300, height: 40).onChange { emit("found", newValue) }
        TextField("Off", text: $query).disabled(true).frame(width: 300, height: 40)
        Rect().fill(.blue).frame(width: 300, height: 80)
    }
"#;

#[test]
fn a_page_that_declines_focus_takes_the_keys_only_for_a_press_on_its_own_editable_field() {
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let compiled = |source: &str| loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let relay = r#"
        meta acceptsFocus = false
        Media("deeper").frame(width: 300, height: 160)
    "#;
    for is_nested in [false, true] {
        let (declining, relay) = (compiled(DECLINING), compiled(relay));
        let heard = Heard::default();
        let told = heard.clone();
        let (composed, _) = film(COMPOSER, [300., 200.], |index, page| {
            let within = |bytes| Within { bytes, trust: Trust::App, state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(), passes_through: false };
            match index {
                0 => click(page, 20., 20.),
                1 if is_nested => {
                    let middle = page.embed("inner", within(&relay), Inner(told.clone(), "middle")).unwrap();
                    middle.embed("deeper", within(&declining), Inner(told.clone(), "inner")).unwrap();
                }
                1 => _ = page.embed("inner", within(&declining), Inner(told.clone(), "inner")).unwrap(),
                3 => press(page, "a"),
                4 => click(page, 20., 160.),
                5 => press(page, "b"),
                6 => click(page, 20., 100.),
                7 => press(page, "c"),
                8 => click(page, 20., 60.),
                9 => press(page, "d"),
                10 => click(page, 20., 160.),
                11 => press(page, "e"),
                _ => return index < 13,
            }
            true
        });
        assert_eq!(composed, [r#"composed Text("a")"#, r#"composed Text("ab")"#, r#"composed Text("abc")"#], "{is_nested}");
        assert_eq!(heard.take(), [r#"inner found Text("d")"#, r#"inner found Text("de")"#], "{is_nested}");
    }
}
