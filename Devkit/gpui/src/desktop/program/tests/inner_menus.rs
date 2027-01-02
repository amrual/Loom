use super::*;
use super::super::super::window::take_asked;

const HOLDS: &str = r#"
    state text = ""
    VStack(spacing: 0) {
        TextField("Out", text: $text).frame(width: 300, height: 40).onChange { emit("outer typed", newValue) }
        Rect().fill(.white).frame(width: 300, height: 60).onMenu { emit("outer menu") }
        Media("one").padding(10).frame(width: 300, height: 60)
        Rect().fill(.white).frame(width: 300, height: 140)
    }.frame(width: 300, height: 300, alignment: .top)
"#;

const INNER_FIELD: &str = r#"
    state text = "alpha beta"
    TextField("In", text: $text).frame(width: 280, height: 40).onChange { emit("typed", newValue) }
"#;

const INNER_WORDS: &str = r#"
    ZStack(alignment: .topLeading) { Text("Hello brave world").selectable().frame(width: 280, height: 40, alignment: .leading) }
        .frame(width: 280, height: 40, alignment: .topLeading)
"#;

fn run(source: &str, inner: &str, mut step: impl FnMut(u32, &Page, &Page) -> bool) -> (Vec<String>, Vec<String>) {
    take_asked();
    let heard = Heard::default();
    let mut inside = None;
    let (outer, _) = film(source, [300., 300.], |index, page| {
        match (index, &inside) {
            (0, _) => inside = Some(put_inside(page, "one", inner, &heard, "one")),
            (_, Some(inside)) => return step(index - 1, page, inside),
            _ => return false,
        }
        true
    });
    (outer, heard.take())
}

fn button(page: &Page, button: MouseButton, [x, y]: [f32; 2], click_count: usize) {
    let (position, modifiers) = (at(x, y), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
}

fn right(page: &Page, at: [f32; 2]) {
    button(page, MouseButton::Right, at, 1);
}

fn offered(page: &Page) -> Vec<String> {
    page.with(|page| {
        let rows = page.edit_menus().open().map(|menu| menu.rows.iter().filter(|row| row.enabled).map(|row| row.title.clone()).collect());
        rows.unwrap_or_default()
    }).unwrap()
}

fn placed(root: &Page, inside: &Page) -> Option<([f64; 2], bool, bool)> {
    let tokens = inside.with(|page| page.menu_tokens()).unwrap();
    root.with(|page| page.edit_menus().open().map(|menu| ([menu.anchor.x, menu.anchor.y], menu.tokens == Some(tokens), menu.hosted == Some(inside.0.id)))).unwrap()
}

fn selection(page: &Page) -> Option<std::ops::Range<usize>> {
    page.with(|page| page.field_edit().map(|edit| edit.selection())).unwrap()
}

const IN_FIELD: [f32; 2] = [30., 130.];
const FAR_IN_FIELD: [f32; 2] = [280., 130.];

#[test]
fn the_edit_menu_of_a_field_of_an_inner_page_opens_and_edits_there() {
    let (outer, heard) = run(HOLDS, INNER_FIELD, |index, page, inside| {
        match index {
            0 => right(page, FAR_IN_FIELD),
            1 => {
                assert_eq!(offered(page), ["Paste", "Select All"]);
                assert_eq!(placed(page, inside), Some(([280., 130.], true, true)));
                assert!(offered(inside).is_empty());
                pick(page, "Select All");
            }
            2 => right(page, IN_FIELD),
            3 => pick(page, "Cut"),
            4 => assert!(!page.shows_menu()),
            _ => return false,
        }
        true
    });
    assert_eq!((outer, heard), (Vec::new(), vec![r#"one typed Text("")"#.to_owned()]));
    assert_eq!(take_asked().into_iter().filter(|asked| asked.starts_with("copy")).collect::<Vec<_>>(), ["copy alpha beta"]);
}

#[test]
fn the_menu_key_opens_the_edit_menu_of_a_field_of_an_inner_page() {
    run(HOLDS, INNER_FIELD, |index, page, inside| {
        match index {
            0 => click(page, 280., 130.),
            1 => press(page, "menu"),
            2 => assert_eq!(placed(page, inside).map(|(_, tokens, hosted)| (tokens, hosted)), Some((true, true))),
            _ => return false,
        }
        true
    });
}

#[test]
fn the_copy_menu_of_text_of_an_inner_page_opens_and_copies() {
    run(HOLDS, INNER_WORDS, |index, page, inside| {
        match index {
            0 => button(page, MouseButton::Left, IN_FIELD, 2),
            1 => right(page, IN_FIELD),
            2 => {
                assert_eq!(offered(page), ["Copy"]);
                assert_eq!(placed(page, inside), Some(([30., 130.], false, false)));
                take_asked();
                pick(page, "Copy");
            }
            3 => assert_eq!(take_asked(), ["copy Hello"]),
            _ => return false,
        }
        true
    });
}

#[test]
fn an_inner_page_that_forbids_selection_takes_its_copy_menu_with_it() {
    run(HOLDS, INNER_WORDS, |index, page, inside| {
        match index {
            0 => button(page, MouseButton::Left, IN_FIELD, 2),
            1 => right(page, IN_FIELD),
            2 => {
                assert!(page.shows_menu());
                inside.forbid_selection(true);
            }
            3 => assert!(!page.shows_menu()),
            _ => return false,
        }
        true
    });
}

fn secret_fields() -> [String; 3] {
    [r#"TextField("In", text: $text).secure()"#, r#"TextField("In").secretField("password")"#, r#"TextField("In", text: $text).preventsCapture()"#]
        .map(|field| format!("state text = \"alpha beta\"\n{field}.frame(width: 280, height: 40)"))
}

#[test]
fn a_secret_field_of_an_inner_page_offers_and_copies_nothing() {
    for (case, inner) in secret_fields().into_iter().enumerate() {
        run(HOLDS, &inner, |index, page, _| {
            match index {
                0 => button(page, MouseButton::Left, IN_FIELD, 1),
                1 => "hidden".chars().for_each(|letter| page.type_character(&letter.to_string())),
                2 => button(page, MouseButton::Left, IN_FIELD, 3),
                3 => ["ctrl-a", "shift-home", "ctrl-c"].into_iter().for_each(|name| press(page, name)),
                4 => right(page, IN_FIELD),
                5 if case < 2 => {
                    let rows = offered(page);
                    assert!(rows.contains(&"Paste".to_owned()) && !rows.iter().any(|row| row == "Copy" || row == "Cut"), "{inner} {rows:?}");
                    let read = read_aloud(page);
                    assert!(read.iter().all(|row| row.texts.iter().all(|text| !text.contains("alpha") && !text.contains("hidden"))), "{inner}");
                }
                _ => return index < 7,
            }
            true
        });
        let told: Vec<_> = take_asked().into_iter().filter(|asked| asked.starts_with("offer") || case < 2).collect();
        assert_eq!(told, Vec::<String>::new(), "{inner}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_middle_click_pastes_into_a_secret_field_of_an_inner_page() {
    for inner in secret_fields() {
        run(HOLDS, &inner, |index, page, _| {
            match index {
                0 => button(page, MouseButton::Middle, IN_FIELD, 1),
                1 => assert_eq!(take_asked(), ["paste"], "{inner}"),
                _ => return false,
            }
            true
        });
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_middle_click_pastes_into_the_field_of_an_inner_page() {
    let (outer, heard) = run(HOLDS, INNER_FIELD, |index, page, _| {
        match index {
            0 => click(page, 100., 20.),
            1 => button(page, MouseButton::Middle, FAR_IN_FIELD, 1),
            2 => {
                assert_eq!(take_asked(), ["paste"]);
                window::loom_host_paste(false);
                page.commit("new ");
            }
            3 => {}
            _ => return false,
        }
        true
    });
    assert_eq!((outer, heard), (Vec::new(), vec![r#"one typed Text("alpha betanew ")"#.to_owned()]));
}

#[test]
fn a_right_press_through_a_plain_button_opens_the_menu_of_the_field_below() {
    for field in [r#"TextField("Name", text: $text)"#, r#"SearchField("Find", text: $text)"#] {
        let source = format!(r#"
            state text = "abc"
            ZStack(alignment: .topLeading) {{
                {field}.frame(width: 300, height: 40)
                Button("x") {{ emit("button") }}.frame(width: 60, height: 40)
            }}.frame(width: 300, height: 300, alignment: .topLeading)
        "#);
        film(&source, [300., 300.], |index, page| {
            match index {
                0 => right(page, [20., 20.]),
                1 => assert!(offered(page).contains(&"Select All".to_owned()), "{field} {:?}", offered(page)),
                _ => return false,
            }
            true
        });
    }
}

#[test]
fn a_right_press_on_a_button_above_an_inner_page_opens_no_menu_of_its_field() {
    let source = r#"
        ZStack(alignment: .topLeading) {
            Media("one").frame(width: 300, height: 40)
            Button("x") { emit("button") }.frame(width: 60, height: 40)
        }.frame(width: 300, height: 300, alignment: .topLeading)
    "#;
    run(source, INNER_FIELD, |index, page, inside| {
        match index {
            0 => right(page, [20., 20.]),
            1 => assert!(!page.shows_menu() && !inside.shows_menu()),
            _ => return false,
        }
        true
    });
}

#[test]
fn a_right_press_on_either_half_of_a_selected_letter_keeps_the_selection() {
    let source = r#"
        state text = "mmmmmm"
        ZStack(alignment: .topLeading) { TextField("Name", text: $text).frame(width: 300, height: 40) }.frame(width: 300, height: 300, alignment: .topLeading)
    "#;
    let mut letters = [[0.; 4]; 2];
    let mut kept = Vec::new();
    film(source, [300., 300.], |index, page| {
        let at = |letter: [f64; 4], part: f64| [(letter[0] + letter[2] * part) as f32, (letter[1] + letter[3] / 2.) as f32];
        match index {
            0 => press(page, "tab"),
            1 => ["home", "right", "shift-right", "shift-right"].into_iter().for_each(|name| press(page, name)),
            2 => {
                let letter = |start| input::Reader(&page.editor(&[Input::Int(start), Input::Int(start + 1)]).unwrap()).frame().unwrap();
                letters = [letter(1), letter(2)];
                right(page, at(letters[1], 0.8));
            }
            3 | 5 => {
                kept.push(selection(page));
                press(page, "escape");
            }
            4 => right(page, at(letters[0], 0.2)),
            6 => right(page, [290., 20.]),
            7 => kept.push(selection(page)),
            _ => return false,
        }
        true
    });
    assert_eq!(kept[..2], [Some(1..3), Some(1..3)]);
    assert_eq!(kept[2].clone().map(|selection| selection.is_empty()), Some(true));
}

#[test]
fn an_own_menu_of_selectable_text_wins_over_copy() {
    let source = r#"
        ZStack(alignment: .topLeading) {
            Text("Hello brave world").selectable().frame(width: 300, height: 40, alignment: .leading).onMenu { emit("own") }
        }.frame(width: 300, height: 300, alignment: .topLeading)
    "#;
    let (heard, _) = film(source, [300., 300.], |index, page| {
        match index {
            0 => button(page, MouseButton::Left, [20., 20.], 2),
            1 => right(page, [20., 20.]),
            2 => assert!(!page.shows_menu()),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["own"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_middle_click_pastes_into_a_field_of_the_window_while_an_inner_page_has_the_keys() {
    let (outer, heard) = run(HOLDS, INNER_FIELD, |index, page, _| {
        match index {
            0 => click(page, 100., 130.),
            1 => {
                take_asked();
                button(page, MouseButton::Middle, [100., 20.], 1);
            }
            2 => {
                assert_eq!(take_asked(), ["paste"]);
                window::loom_host_paste(false);
                page.commit("new ");
            }
            3 => {}
            _ => return false,
        }
        true
    });
    assert_eq!((outer, heard), (vec![r#"outer typed Text("new ")"#.to_owned()], Vec::new()));
}

#[test]
fn the_edit_menu_of_a_scaled_mirrored_or_scrolled_inner_field_opens_under_the_pointer() {
    const FIELD: &str = r#"
        state text = "word"
        TextField("Name", text: $text).fillWidth().fillHeight()
    "#;
    for (place, point, turned) in [
        (r#"Media("one").frame(width: 100, height: 30).scale(1.5).margin(leading: 40, top: 40)"#, [90., 55.], false),
        (r#"Media("one").frame(width: 100, height: 30).scale(0.5).margin(leading: 0, top: 10)"#, [50., 25.], false),
        (r#"Media("one").frame(width: 100, height: 30).scaleX(-1)"#, [50., 15.], false),
        (r#"ScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 40); Media("one").frame(width: 100, height: 30); Rect().frame(width: 100, height: 900) } }.frame(width: 100, height: 200)"#, [50., 35.], true),
    ] {
        let source = format!("ZStack(alignment: .topLeading) {{ {place} }}.frame(width: 420, height: 260, alignment: .topLeading)");
        let heard = Heard::default();
        let mut inside = None;
        film(&source, [420., 260.], |index, page| {
            match index {
                0 => inside = Some(put_inside(page, "one", FIELD, &heard, "one")),
                1 => {
                    if turned {
                        page.wheel_by([50., 150.], [0., -20.]);
                    }
                }
                2 => right(page, point),
                3 => {
                    let (frame, size) = page.with(|page| {
                        let menu = page.edit_menus().open().unwrap();
                        (menu.frame, [menu.frame.width, menu.frame.height])
                    }).unwrap();
                    let [x, y] = point.map(f64::from);
                    assert!((frame.x - 0.01..=frame.x + frame.width + 0.01).contains(&x) && (frame.y - 0.01..=frame.y + frame.height + 0.01).contains(&y), "{place} {frame:?}");
                    assert_eq!(size, [160., 210.], "{place}");
                    pick(page, "Select All");
                }
                4 => assert_eq!(selection(inside.as_ref().unwrap()), Some(0..4), "{place}"),
                _ => return index < 5,
            }
            true
        });
    }
}

#[test]
fn the_copy_menu_of_a_view_lower_than_itself_stays_whole_in_the_window_and_copies() {
    let text = r#"VStack(spacing: 0) { Text("Copyable").onLink { }.id("text") }.fillWidth().fillHeight()"#;
    let heard = Heard::default();
    take_asked();
    film(r#"ZStack(alignment: .topLeading) { Media("one").frame(width: 100, height: 18) }.frame(width: 420, height: 260, alignment: .topLeading)"#, [420., 260.], |index, page| {
        match index {
            0 => _ = put_inside(page, "one", text, &heard, "one"),
            1 => right(page, [50., 9.]),
            2 => {
                assert_eq!(offered(page), ["Copy"]);
                let frame = page.with(|page| page.edit_menus().open().map(|menu| menu.frame)).unwrap().unwrap();
                assert!(frame.x >= 0. && frame.y >= 0. && frame.x + frame.width <= 420. && frame.y + frame.height <= 260. && frame.height > 18., "{frame:?}");
                take_asked();
                pick(page, "Copy");
            }
            3 => assert_eq!(take_asked(), ["copy Copyable"]),
            _ => return false,
        }
        true
    });
}

#[test]
fn a_screen_reader_reads_the_edit_menu_of_an_inner_field() {
    run(HOLDS, INNER_FIELD, |index, page, inside| {
        match index {
            0 => right(page, FAR_IN_FIELD),
            1 => {
                let rows = read_aloud(page);
                assert_eq!(labels(&rows), ["Undo", "Redo", "Cut", "Copy", "Paste", "Delete", "Select All"]);
                let enabled: Vec<_> = rows.iter().filter(|row| row.flags & IS_DISABLED == 0).map(|row| &*row.texts[0]).collect();
                assert_eq!(enabled, offered(page));
                assert!(rows.iter().all(|row| row.flags & screen_access::FOCUSED == 0));
                press(page, "down");
            }
            2 => {
                let rows = read_aloud(page);
                let focused: Vec<_> = rows.iter().filter(|row| row.flags & screen_access::FOCUSED != 0).map(|row| &*row.texts[0]).collect();
                assert_eq!(focused, ["Paste"]);
                act(page, row(&rows, "Select All"), PRESSES, f64::NAN, "");
            }
            3 => {
                assert!(!page.shows_menu());
                assert_eq!(selection(inside), Some(0..10));
            }
            _ => return false,
        }
        true
    });
}

#[test]
fn an_open_menu_of_an_inner_page_takes_the_keys_before_its_focused_control() {
    const CHILD: &str = r#"ZStack(alignment: .topLeading) { VStack(spacing: 0, alignment: .leading) { Button("Press") { emit("pressed") }.id("button").frame(width: 200, height: 40); Text("Copyable").onLink { }.id("text") } }.fillWidth().fillHeight()"#;
    let heard = Heard::default();
    let mut inside = None;
    let mut button_focus = None;
    let focused = |inside: &Option<Page>| inside.as_ref().and_then(|page| page.with(|page| page.focused_identity()).flatten());
    take_asked();
    film(r#"Media("one").fillWidth().fillHeight()"#, [300., 300.], |index, page| {
        match index {
            0 => inside = Some(put_inside(page, "one", CHILD, &heard, "one")),
            1 => {
                click(page, 250., 250.);
                press(page, "tab");
            }
            2 => {
                button_focus = focused(&inside);
                assert!(button_focus.is_some());
            }
            3 | 7 => right(page, [10., 48.]),
            4 => {
                assert_eq!(offered(page), ["Copy"]);
                press(page, "enter");
            }
            5 => {
                assert_eq!(offered(page), ["Copy"]);
                press(page, "space");
            }
            6 => {
                assert_eq!(offered(page), ["Copy"]);
                press(page, "escape");
            }
            8 => {
                assert_eq!(offered(page), ["Copy"]);
                assert_eq!(focused(&inside), button_focus);
                assert!(heard.borrow().is_empty());
                take_asked();
                press(page, "down");
                press(page, "enter");
            }
            9 => {
                assert_eq!(take_asked(), ["copy Copyable"]);
                assert!(offered(page).is_empty());
                assert!(heard.borrow().is_empty());
                press(page, "enter");
            }
            10 => assert_eq!(heard.take(), ["one pressed"]),
            _ => return false,
        }
        true
    });
}
