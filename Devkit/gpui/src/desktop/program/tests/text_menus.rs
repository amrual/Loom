use super::*;
use super::super::super::window::{set_test_left, take_asked};
use gpui::MouseMoveEvent;

type Steps<'a> = [&'a dyn Fn(&Page)];

fn play(source: &str, size: [f32; 2], steps: &Steps<'_>) -> Vec<String> {
    take_asked();
    let (heard, _) = film(source, size, |index, page| {
        let Some(step) = steps.get(index as usize) else { return false };
        step(page);
        true
    });
    set_test_left(false);
    heard
}

pub(super) fn selected(page: &Page) -> Option<String> {
    loom_bridge::selected_text(page.0.id)
}

fn rows(page: &Page) -> Vec<String> {
    let rows = loom_bridge::with_page(page.0.id, |page| page.edit_menus().open().map(|menu| menu.rows.iter().map(|row| row.title.clone()).collect()));
    rows.flatten().unwrap_or_default()
}

fn found(source: &str, size: [f32; 2], y: f32, word: &str) -> [f32; 2] {
    let mut places = Vec::new();
    film(source, size, |index, page| {
        let x = 2. + 4. * index as f32;
        if index > 0 && selected(page).as_deref() == Some(word) {
            places.push(x - 4.);
        }
        left(page, [x, y], 2);
        x < size[0]
    });
    [places[0], places[places.len() - 1]]
}

fn spot(source: &str, size: [f32; 2], y: f32, word: &str) -> [f32; 2] {
    let [first, last] = found(source, size, y, word);
    [(first + last) / 2., y]
}

fn middle(page: &Page, id: &str) -> [f32; 2] {
    let frame = page.ask(&[Input::Text("frame"), Input::Text(id)]).unwrap();
    let [x, y, width, height] = std::array::from_fn(|at| f64::from_le_bytes(frame[at * 8..(at + 1) * 8].try_into().unwrap()));
    [(x + width / 2.) as f32, (y + height / 2.) as f32]
}

fn button(page: &Page, button: MouseButton, [x, y]: [f32; 2], clicks: usize) {
    let (position, modifiers) = (at(x, y), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: clicks }));
}

pub(super) fn left(page: &Page, at: [f32; 2], clicks: usize) {
    button(page, MouseButton::Left, at, clicks);
}

pub(super) fn right(page: &Page, at: [f32; 2]) {
    button(page, MouseButton::Right, at, 1);
}

pub(super) fn drag(page: &Page, from: [f32; 2], to: &[[f32; 2]], clicks: usize, modifiers: Modifiers) {
    let pressed = MouseButton::Left;
    let position = at(from[0], from[1]);
    page.input(PlatformInput::MouseDown(MouseDownEvent { button: pressed, position, modifiers, click_count: clicks, first_mouse: false }));
    for &[x, y] in to {
        page.input(PlatformInput::MouseMove(MouseMoveEvent { position: at(x, y), pressed_button: Some(pressed), modifiers }));
    }
    let [x, y] = *to.last().unwrap_or(&from);
    page.input(PlatformInput::MouseUp(MouseUpEvent { button: pressed, position: at(x, y), modifiers, click_count: clicks }));
}

fn keys(page: &Page, names: &[&'static str]) {
    names.iter().for_each(|name| press(page, name));
}

fn asked() -> Vec<String> {
    take_asked()
}

const NOTHING: [&str; 0] = [];

const WORDS: &str = r#"
    ZStack(alignment: .topLeading) { Text("Hello brave world").selectable().frame(width: 300, height: 40, alignment: .leading).id("text") }
        .frame(width: 300, height: 120, alignment: .topLeading)
"#;

fn fielded(field: &str) -> String {
    format!(r#"
        state shown = "alpha beta"
        ZStack(alignment: .topLeading) {{ {field}.id("field") }}.frame(width: 300, height: 120, alignment: .topLeading)
    "#)
}

const FIELD: &str = r#"TextField("Name", text: $shown).frame(width: 300, height: 40).onChange { emit("name", shown) }"#;
const LEFT: [f32; 2] = [3., 20.];
const RIGHT: [f32; 2] = [290., 20.];

#[test]
fn secret_text_is_never_offered_or_copied() {
    for body in [
        r#"TextField("Password", text: $shown).secure().frame(width: 300, height: 40)"#,
        r#"TextField("Password").secretField("password").frame(width: 300, height: 40)"#,
        r#"KeyEntry(text: shown, selection: [0, 5]).frame(width: 300, height: 40).onChange { emit("edit", newValue) }"#,
        r#"CodeField(count: 6, code: $shown).frame(width: 300, height: 40)"#,
        r#"TextField("Code", text: $shown).contentType("oneTimeCode").frame(width: 300, height: 40)"#,
        r#"Text(shown).secretText("phrase").frame(width: 300, height: 40).onLink { }"#,
        r#"Text(shown).selectable().frame(width: 300, height: 40).preventsCapture()"#,
        r#"VStack { TextField("Name", text: $shown).frame(width: 300, height: 40) }.preventsCapture()"#,
    ] {
        play(&fielded(body), [300., 120.], &[
            &|page| left(page, LEFT, 1),
            &|page| "hidden".chars().for_each(|letter| page.type_character(&letter.to_string())),
            &|page| drag(page, LEFT, &[RIGHT], 1, Modifiers::default()),
            &|page| drag(page, LEFT, &[RIGHT], 2, Modifiers::default()),
            &|page| drag(page, LEFT, &[RIGHT], 3, Modifiers::default()),
            &|page| left(page, LEFT, 2),
            &|page| left(page, RIGHT, 1),
            &|page| keys(page, &["shift-home", "ctrl-a", "ctrl-c"]),
            &|_| {
                let copies_its_own = body.starts_with("KeyEntry") || body.starts_with("VStack") || body.contains("oneTimeCode");
                let leaked: Vec<_> = asked().into_iter().filter(|asked| asked.starts_with("offer") || !copies_its_own).collect();
                assert_eq!(leaked, NOTHING, "{body}");
            },
        ]);
    }
    play(&fielded(FIELD), [300., 120.], &[
        &|page| left(page, LEFT, 2),
        &|_| assert_eq!(asked(), ["offer alpha"]),
    ]);
}

#[test]
fn a_page_that_forbids_selection_gives_no_selection_copy_menu_or_copy() {
    let word = |word| spot(WORDS, [300., 120.], 20., word);
    let (brave, world) = (word("brave"), word("world"));
    for is_forbidden in [false, true] {
        play(WORDS, [300., 120.], &[
            &|page| page.forbid_selection(is_forbidden),
            &|page| left(page, brave, 2),
            &|page| {
                assert_eq!(selected(page).as_deref(), (!is_forbidden).then_some("brave"));
                keys(page, &["ctrl-c"]);
                right(page, brave);
            },
            &|page| {
                assert_eq!(rows(page).is_empty(), is_forbidden);
                let wanted: &[&str] = if is_forbidden { &[] } else { &["offer brave", "copy brave"] };
                assert_eq!(asked(), wanted);
                drag(page, LEFT, &[RIGHT], 1, Modifiers::shift());
            },
            &|page| assert_eq!(selected(page).is_none(), is_forbidden),
        ]);
    }
    play(WORDS, [300., 120.], &[
        &|page| left(page, brave, 2),
        &|page| {
            assert_eq!(asked(), ["offer brave"]);
            page.forbid_selection(true);
        },
        &|page| {
            assert_eq!(selected(page), None);
            keys(page, &["ctrl-c"]);
            right(page, world);
        },
        &|page| {
            assert_eq!(rows(page), NOTHING);
            assert_eq!(asked(), NOTHING);
        },
    ]);
    play(r#"Text("word").frame(width: 300, height: 40).id("text").onLink { }"#, [300., 40.], &[
        &|page| page.forbid_selection(true),
        &|page| right(page, middle(page, "text")),
        &|page| assert_eq!(rows(page), NOTHING),
    ]);
}

#[test]
fn no_way_to_a_selection_or_a_copy_is_left_on_a_page_that_forbids_selection() {
    let source = r#"
        VStack(spacing: 0) {
            Text("Hello brave world").selectable().frame(width: 300, height: 40).id("text")
            Text("Second line").selectable("page").frame(width: 300, height: 40)
        }.onDrop { emit("dropped") }
    "#;
    let shift = Modifiers::shift();
    let heard = play(source, [300., 80.], &[
        &|page| page.forbid_selection(true),
        &|page| left(page, middle(page, "text"), 2),
        &|page| left(page, middle(page, "text"), 3),
        &|page| drag(page, LEFT, &[RIGHT, [290., 60.]], 1, Modifiers::default()),
        &|page| drag(page, [100., 20.], &[], 1, shift),
        &|page| keys(page, &["ctrl-a", "shift-right", "shift-left", "shift-home", "ctrl-c"]),
        &|page| drag(page, LEFT, &[RIGHT], 1, Modifiers::default()),
        &|page| button(page, MouseButton::Middle, LEFT, 1),
        &|page| right(page, middle(page, "text")),
        &|page| {
            assert_eq!(selected(page), None);
            assert_eq!(rows(page), NOTHING);
            let told: Vec<_> = asked().into_iter().filter(|asked| asked != "paste").collect();
            assert_eq!(told, NOTHING);
        },
    ]);
    assert_eq!(heard, NOTHING);
}

#[test]
fn a_secret_text_has_no_copy_menu() {
    let source = r#"Text("word").secretText("phrase").frame(width: 200, height: 40).id("text").onLink { }"#;
    play(source, [200., 40.], &[
        &|page| right(page, [100., 20.]),
        &|page| assert_eq!(rows(page), NOTHING),
    ]);
}

#[test]
fn a_copy_menu_leaves_out_what_a_spoiler_still_covers() {
    let source = r#"
        Text("seen ||hidden|| words").markdown(.rich).frame(width: 300, height: 40, alignment: .leading).id("text").onLink { }
    "#;
    let (word, spoiler, blank) = ([10., 20.], [55., 20.], [290., 20.]);
    play(source, [300., 40.], &[
        &|page| right(page, blank),
        &|page| pick(page, "Copy"),
        &|page| {
            assert_eq!(asked(), ["copy seen  words"]);
            right(page, word);
        },
        &|page| pick(page, "Copy"),
        &|page| {
            assert_eq!(asked(), ["copy seen"]);
            left(page, spoiler, 1);
        },
        &|page| right(page, blank),
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), ["copy seen hidden words"]),
    ]);
    play(r#"Text("||hidden word||").markdown(.rich).frame(width: 200, height: 40).onLink { }"#, [200., 40.], &[
        &|page| right(page, [5., 20.]),
        &|page| assert_eq!(rows(page), NOTHING),
    ]);
}

#[test]
fn a_text_under_prevents_capture_gives_no_selection_or_menu() {
    let source = r#"Text("Hello").selectable().frame(width: 300, height: 40).id("text").preventsCapture().onLink { }"#;
    play(source, [300., 40.], &[
        &|page| left(page, [150., 20.], 2),
        &|page| {
            assert_eq!(selected(page), None);
            right(page, [150., 20.]);
        },
        &|page| {
            assert_eq!(rows(page), NOTHING);
            assert_eq!(asked(), NOTHING);
        },
    ]);
}

#[test]
fn an_inner_page_keeps_its_own_prohibition_frame_after_frame() {
    let inner = r#"Text("Hello").frame(width: 300, height: 40).onLink { }"#;
    let bytes = loom_compiler::compile(inner, &Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false,
    }).unwrap().document.encoded().unwrap();
    for is_forbidden in [false, true] {
        let mut inside = None;
        film(r#"Media("inner").frame(width: 300, height: 40)"#, [300., 40.], |index, page| {
            match index {
                0 => {
                    let environment = Environment::new(&[], &[]).unwrap();
                    let document = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment, passes_through: false };
                    let held = page.embed("inner", document, Inner(Heard::default(), "inner")).unwrap();
                    held.forbid_selection(is_forbidden);
                    inside = Some(held);
                }
                1 | 2 | 3 => {}
                4 => {
                    let menu = inside.as_ref().unwrap().ask(&[Input::Text("textMenuAt"), Input::Double(150.), Input::Double(20.)]);
                    assert_eq!(menu.is_none(), is_forbidden);
                }
                _ => return false,
            }
            true
        });
    }
}

#[test]
fn a_copy_menu_left_open_copies_nothing_once_its_text_may_not_be_copied() {
    let source = r#"
        state locked = false
        Text("Hello").selectable().frame(width: 300, height: 40).id("text").preventsCapture(locked).onLink { }
    "#;
    play(source, [300., 40.], &[
        &|page| right(page, [150., 20.]),
        &|page| {
            assert_eq!(rows(page), ["Copy"]);
            asked();
            assert!(page.set("locked", Input::Bool(true)));
        },
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), NOTHING),
    ]);
    play(source, [300., 40.], &[
        &|page| right(page, [150., 20.]),
        &|page| {
            asked();
            page.forbid_selection(true);
        },
        &|page| {
            assert_eq!(rows(page), NOTHING);
            assert_eq!(asked(), NOTHING);
        },
    ]);
}

#[test]
fn a_protected_text_among_joined_ones_is_never_copied() {
    let source = |locked: bool| format!(r#"
        state locked = {locked}
        VStack(spacing: 0) {{
            Text("one").selectable("page").frame(width: 300, height: 40)
            Text("two").selectable("page").frame(width: 300, height: 40).preventsCapture(locked)
            Text("three").selectable("page").frame(width: 300, height: 40)
        }}
    "#);
    let all = |page: &Page| drag(page, [1., 20.], &[[290., 60.], [290., 100.]], 1, Modifiers::default());
    let hidden = |asked: Vec<String>| assert!(asked.iter().all(|asked| !asked.contains("two")), "{asked:?}");
    play(&source(true), [300., 120.], &[
        &|page| all(page),
        &|page| {
            assert!(selected(page).is_some_and(|text| text.starts_with("one") && !text.contains("two")));
            keys(page, &["ctrl-a", "ctrl-c"]);
            right(page, [150., 20.]);
        },
        &|page| pick(page, "Copy"),
        &|_| {
            let asked = asked();
            assert!(asked.iter().any(|asked| asked.starts_with("copy one")), "{asked:?}");
            hidden(asked);
        },
    ]);
    play(&source(false), [300., 120.], &[
        &|page| all(page),
        &|page| {
            assert!(asked().iter().any(|asked| asked.contains("two")));
            assert!(page.set("locked", Input::Bool(true)));
        },
        &|page| {
            assert_eq!(selected(page), None);
            keys(page, &["ctrl-c"]);
        },
        &|_| hidden(asked()),
    ]);
    play(&source(false), [300., 120.], &[
        &|page| all(page),
        &|page| right(page, [150., 20.]),
        &|page| {
            asked();
            assert!(page.set("locked", Input::Bool(true)));
        },
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), NOTHING),
    ]);
}

#[test]
fn a_right_click_on_a_link_copies_its_address() {
    let source = r#"
        Text("See [our **full** terms](https://example.com/terms) now").markdown().selectable().frame(width: 300, height: 40).id("text").onLink { emit("link", url) }
    "#;
    let words = r#"Text("See [our **full** terms](https://example.com/terms) now").markdown().selectable().frame(width: 300, height: 40)"#;
    let link = spot(words, [300., 40.], 20., "our full terms");
    let heard = play(source, [300., 40.], &[
        &|page| right(page, link),
        &|page| {
            assert_eq!(rows(page), ["Copy Link"]);
            assert_eq!(selected(page).as_deref(), Some("our full terms"));
            pick(page, "Copy Link");
        },
        &|page| {
            assert_eq!(rows(page), NOTHING);
            assert_eq!(asked(), ["copy https://example.com/terms"]);
        },
    ]);
    assert_eq!(heard, NOTHING);
}

#[test]
fn a_text_that_handles_links_copies_the_word_or_all_of_it() {
    let source = r#"Text("Plain footer text").frame(width: 300, height: 40).id("text").onLink { }"#;
    let footer = spot(r#"Text("Plain footer text").selectable().frame(width: 300, height: 40)"#, [300., 40.], 20., "footer");
    play(source, [300., 40.], &[
        &|page| right(page, footer),
        &|page| pick(page, "Copy"),
        &|page| {
            assert_eq!(selected(page), None);
            assert_eq!(asked(), ["copy footer"]);
            right(page, [295., 20.]);
        },
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), ["copy Plain footer text"]),
    ]);
}

#[test]
fn a_double_click_selects_the_whole_link_and_a_drag_goes_on_from_it() {
    let source = r#"Text("See [our **full** terms](https://example.com/terms) or [telegram.org/blog](https://telegram.org/blog) now").markdown().selectable().frame(width: 400, height: 100).onLink { emit("link") }"#;
    let size = [400., 100.];
    let address = found(source, size, 50., "telegram.org/blog");
    let terms = spot(source, size, 50., "our full terms");
    let words = [("See", spot(source, size, 50., "See")), ("now", spot(source, size, 50., "now"))];
    let [telegram, blog] = [[address[0] + 4., 50.], [address[1] - 4., 50.]];
    let now = words[1].1;
    let heard = play(source, size, &[
        &|page| left(page, terms, 2),
        &|page| {
            assert_eq!(selected(page).as_deref(), Some("our full terms"));
            left(page, telegram, 2);
        },
        &|page| {
            assert_eq!(selected(page).as_deref(), Some("telegram.org/blog"));
            left(page, blog, 2);
        },
        &|page| {
            assert_eq!(selected(page).as_deref(), Some("telegram.org/blog"));
            left(page, words[0].1, 2);
        },
        &|page| {
            assert_eq!(selected(page).as_deref(), Some("See"));
            left(page, now, 2);
        },
        &|page| {
            assert_eq!(selected(page).as_deref(), Some("now"));
            drag(page, blog, &[now], 2, Modifiers::default());
        },
        &|page| assert_eq!(selected(page).as_deref(), Some("blog now")),
    ]);
    assert_eq!(heard, NOTHING);
}

#[test]
fn the_own_menu_of_a_text_comes_before_the_copy_menu() {
    let own = r#"Text("Hello world").selectable().frame(width: 300, height: 40).id("text").onMenu { emit("own") }"#;
    let world = spot(r#"Text("Hello world").selectable().frame(width: 300, height: 40)"#, [300., 40.], 20., "world");
    let heard = play(own, [300., 40.], &[
        &|page| left(page, world, 2),
        &|page| right(page, world),
        &|page| assert_eq!(rows(page), NOTHING),
    ]);
    assert_eq!(heard, ["own"]);
    play(r#"Text("Hello world").frame(width: 300, height: 40).id("text")"#, [300., 40.], &[
        &|page| left(page, world, 2),
        &|page| right(page, world),
        &|page| assert_eq!(rows(page), NOTHING),
    ]);
    let row = r#"
        ZStack { Text("Hello world").selectable().frame(width: 300, height: 40).id("text") }.frame(width: 300, height: 40).onMenu { emit("row") }
    "#;
    let heard = play(row, [300., 40.], &[
        &|page| right(page, world),
        &|page| {
            assert_eq!(rows(page), NOTHING);
            left(page, world, 2);
        },
        &|page| right(page, world),
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), ["offer world", "copy world"]),
    ]);
    assert_eq!(heard, ["row"]);
}

#[test]
fn the_selection_is_copied_from_anywhere_in_its_text_and_nowhere_else() {
    let source = r#"
        VStack(spacing: 0) {
            Text("Hello brave world").selectable().frame(width: 300, height: 40).id("text")
            Rect().fill(.blue).frame(width: 300, height: 40).id("rect")
        }
    "#;
    let word = |word| spot(source, [300., 80.], 20., word);
    let (brave, world) = (word("brave"), word("world"));
    play(source, [300., 80.], &[
        &|page| right(page, world),
        &|page| {
            assert_eq!(rows(page), NOTHING);
            left(page, brave, 2);
        },
        &|page| right(page, middle(page, "rect")),
        &|page| {
            assert_eq!(rows(page), NOTHING);
            right(page, world);
        },
        &|page| pick(page, "Copy"),
        &|page| {
            assert_eq!(asked(), ["offer brave", "copy brave"]);
            assert_eq!(selected(page).as_deref(), Some("brave"));
        },
    ]);
}

#[test]
fn a_copy_menu_copies_the_text_it_was_opened_on() {
    let source = r#"
        state shown = "first"
        Text(shown).selectable().frame(width: 300, height: 40).id("text")
    "#;
    let first = spot(r#"Text("first").selectable().frame(width: 300, height: 40)"#, [300., 80.], 40., "first");
    play(source, [300., 80.], &[
        &|page| left(page, first, 2),
        &|page| right(page, first),
        &|page| {
            assert_eq!(asked(), ["offer first"]);
            assert!(page.set("shown", Input::Text("second")));
        },
        &|page| pick(page, "Copy"),
        &|_| assert_eq!(asked(), ["copy first"]),
    ]);
}

#[test]
fn a_field_menu_after_a_copy_menu_copies_the_field() {
    let source = r#"
        state text = "typed"
        VStack(spacing: 0) {
            Text("shown").selectable().frame(width: 300, height: 40).id("text")
            TextField("Name", text: $text).frame(width: 300, height: 40).id("field")
        }
    "#;
    let shown = spot(source, [300., 300.], 130., "shown");
    play(source, [300., 300.], &[
        &|page| left(page, shown, 2),
        &|page| right(page, shown),
        &|page| left(page, [2., 290.], 1),
        &|page| left(page, middle(page, "field"), 1),
        &|page| keys(page, &["ctrl-a"]),
        &|page| right(page, [16., middle(page, "field")[1]]),
        &|page| {
            asked();
            pick(page, "Copy");
        },
        &|_| assert_eq!(asked(), ["copy typed"]),
    ]);
}

#[test]
fn a_menu_of_a_field_or_a_text_closes_when_the_window_is_left() {
    let source = r#"
        state text = "typed"
        VStack(spacing: 0) {
            Text("shown").selectable().frame(width: 300, height: 40).id("text")
            TextField("Name", text: $text).frame(width: 300, height: 40).id("field")
        }
    "#;
    let shown = spot(source, [300., 300.], 130., "shown");
    let field = |page: &Page| right(page, middle(page, "field"));
    let text = |page: &Page| {
        left(page, shown, 2);
        right(page, shown);
    };
    for open in [&field as &dyn Fn(&Page), &text] {
        play(source, [300., 300.], &[
            &|page| open(page),
            &|page| {
                assert!(!rows(page).is_empty());
                set_test_left(true);
                window::loom_host_redraw();
            },
            &|page| {
                assert_eq!(rows(page), NOTHING);
                set_test_left(false);
                window::loom_host_redraw();
            },
            &|page| assert_eq!(rows(page), NOTHING),
        ]);
    }
}

#[test]
fn copy_from_the_edit_menu_takes_the_selected_word_that_an_input_method_marks_meanwhile() {
    let source = r#"
        state text = "one two"
        TextField("Name", text: $text).frame(width: 300, height: 40).onChange { emit("typed", newValue) }
    "#;
    play(source, [300., 200.], &[
        &|page| left(page, [150., 100.], 1),
        &|page| keys(page, &["home", "shift-right", "shift-right", "shift-right"]),
        &|page| right(page, [25., 100.]),
        &|page| page.type_text(field::Edit { kind: 1, range: Some(0..3), text: "one", selected: None, physical: 0, session: field::published().unwrap().0 }),
        &|page| {
            asked();
            pick(page, "Copy");
        },
        &|page| {
            assert_eq!(asked(), ["copy one"]);
            assert_eq!(rows(page), NOTHING);
        },
    ]);
}

#[test]
fn a_mouse_selection_in_a_field_is_offered() {
    play(&fielded(FIELD), [300., 120.], &[
        &|page| left(page, RIGHT, 1),
        &|page| {
            assert_eq!(asked(), NOTHING);
            drag(page, LEFT, &[RIGHT], 1, Modifiers::default());
        },
        &|page| left(page, LEFT, 2),
        &|page| left(page, LEFT, 3),
        &|page| {
            assert_eq!(asked(), ["offer alpha beta", "offer alpha", "offer alpha beta"]);
            left(page, LEFT, 1);
        },
        &|page| keys(page, &["ctrl-a"]),
        &|_| assert_eq!(asked(), ["offer alpha beta"]),
    ]);
}

#[test]
fn a_keyboard_selection_in_a_field_is_offered() {
    play(&fielded(FIELD), [300., 120.], &[
        &|page| left(page, RIGHT, 1),
        &|page| keys(page, &["shift-home"]),
        &|page| {
            assert_eq!(asked(), ["offer alpha beta"]);
            keys(page, &["left", "ctrl-c"]);
        },
        &|page| {
            assert_eq!(asked(), NOTHING);
            keys(page, &["ctrl-a"]);
        },
        &|page| {
            assert_eq!(asked(), ["offer alpha beta"]);
            keys(page, &["right", "shift-left"]);
        },
        &|_| assert_eq!(asked(), ["offer a"]),
    ]);
    play(&fielded(r#"TextField("Name", text: $shown).frame(width: 300, height: 40)"#), [300., 120.], &[
        &|page| left(page, LEFT, 2),
        &|page| page.commit("😎"),
        &|page| {
            assert_eq!(asked(), ["offer alpha"]);
            keys(page, &["shift-left"]);
        },
        &|_| assert_eq!(asked(), ["offer 😎"]),
    ]);
}

#[test]
fn a_field_that_takes_the_focus_by_tab_offers_nothing() {
    let source = r#"
        state shown = "alpha beta"
        VStack(spacing: 0) {
            TextField("Name", text: $shown).frame(width: 300, height: 40)
            TextField("Other", text: $shown).frame(width: 300, height: 40)
        }
    "#;
    play(source, [300., 80.], &[
        &|page| left(page, RIGHT, 1),
        &|page| keys(page, &["tab"]),
        &|page| keys(page, &["shift-tab"]),
        &|page| {
            assert_eq!(asked(), NOTHING);
            keys(page, &["right", "shift-home"]);
        },
        &|_| assert_eq!(asked(), ["offer alpha beta"]),
    ]);
}

#[test]
fn a_mouse_selection_in_text_is_offered() {
    let [end, _] = spot(WORDS, [300., 120.], 20., "world");
    play(WORDS, [300., 120.], &[
        &|page| left(page, LEFT, 1),
        &|page| {
            assert_eq!(asked(), NOTHING);
            left(page, LEFT, 2);
        },
        &|page| left(page, [297., 20.], 1),
        &|page| drag(page, [1., 20.], &[RIGHT], 1, Modifiers::default()),
        &|page| {
            assert_eq!(asked(), ["offer Hello", "offer Hello brave world"]);
            left(page, LEFT, 2);
        },
        &|page| left(page, [297., 20.], 1),
        &|page| {
            assert_eq!(asked(), ["offer Hello"]);
            left(page, LEFT, 2);
        },
        &|page| drag(page, [end, 20.], &[], 1, Modifiers::shift()),
        &|_| {
            let offered = asked();
            assert!(offered.len() == 2 && offered[0] == "offer Hello" && offered[1].starts_with("offer Hello brave w"), "{offered:?}");
        },
    ]);
}

#[test]
fn a_new_selection_of_a_page_takes_the_typing_from_a_view_of_the_app() {
    let [end, _] = spot(WORDS, [300., 120.], 20., "world");
    play(WORDS, [300., 120.], &[
        &|page| page.0.host.types.set(true),
        &|page| left(page, LEFT, 1),
        &|_| assert_eq!(asked(), NOTHING),
        &|page| drag(page, [1., 20.], &[[end, 20.]], 1, Modifiers::default()),
        &|_| assert!(asked().contains(&"yield".to_owned())),
        &|page| mouse_at(page, end, 20., false),
        &|_| assert_eq!(asked(), NOTHING),
        &|page| page.0.host.types.set(false),
        &|page| left(page, LEFT, 2),
        &|_| assert_eq!(asked(), ["offer Hello"]),
    ]);
}

#[test]
fn dragging_back_to_the_press_offers_only_what_is_still_selected() {
    let (from, near) = ([3., 20.], [4.5, 20.]);
    play(WORDS, [300., 120.], &[
        &|page| drag(page, from, &[near, RIGHT, near, from], 1, Modifiers::default()),
        &|page| {
            assert_eq!(asked(), NOTHING);
            drag(page, from, &[near, RIGHT, near, from], 2, Modifiers::default());
        },
        &|_| assert_eq!(asked(), ["offer Hello"]),
    ]);
    let moved = |page: &Page, [x, y]: [f32; 2]| mouse_at(page, x, y, true);
    let mut past = 0.;
    film(WORDS, [300., 120.], |index, page| {
        let x = index as f32 / 4.;
        if index > 0 && past == 0. && selected(page).as_deref() == Some("H") {
            past = x - 0.25;
        }
        drag(page, [0.5, 20.], &[RIGHT, [x, 20.]], 1, Modifiers::default());
        past == 0. && x < 30.
    });
    let (from, near) = ([past - 0.75, 20.], [past + 0.75, 20.]);
    for (clicks, small, back) in [(1, None, "H"), (2, Some("Hello"), "Hello")] {
        play(WORDS, [300., 120.], &[
            &|page| {
                let (button, position, modifiers) = (MouseButton::Left, at(from[0], from[1]), Modifiers::default());
                page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse: false }));
                moved(page, near);
            },
            &|page| {
                assert_eq!(selected(page).as_deref(), small, "{clicks}");
                moved(page, RIGHT);
            },
            &|page| {
                assert_eq!(selected(page).as_deref(), Some("Hello brave world"), "{clicks}");
                moved(page, near);
            },
            &|page| {
                assert_eq!(selected(page).as_deref(), Some(back), "{clicks}");
                moved(page, from);
                let (button, position, modifiers) = (MouseButton::Left, at(from[0], from[1]), Modifiers::default());
                page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: clicks }));
            },
            &|page| assert_eq!(selected(page).as_deref(), small, "{clicks}"),
        ]);
    }
}

#[test]
fn the_clear_button_of_a_search_field_offers_nothing() {
    let field = r#"SearchField("Search", text: $shown).frame(width: 300, height: 40).onChange { emit("search", shown) }"#;
    let heard = play(&fielded(field), [300., 120.], &[
        &|page| left(page, [60., 20.], 1),
        &|page| left(page, [60., 20.], 3),
        &|page| {
            assert_eq!(asked(), ["offer alpha beta"]);
            left(page, [286., 20.], 1);
        },
        &|_| assert_eq!(asked(), NOTHING),
    ]);
    assert_eq!(heard, [r#"search Text("")"#]);
}

#[test]
fn a_middle_click_pastes_into_the_field_at_the_pointer() {
    let heard = play(&fielded(FIELD), [300., 120.], &[
        &|page| button(page, MouseButton::Middle, LEFT, 1),
        &|page| {
            assert_eq!(asked(), ["paste"]);
            window::loom_host_paste(false);
            page.commit("new ");
        },
        &|page| left(page, LEFT, 3),
        &|page| button(page, MouseButton::Middle, RIGHT, 1),
        &|page| {
            assert_eq!(asked(), ["offer new alpha beta", "paste"]);
            page.commit("!");
        },
        &|_| {},
    ]);
    let [typed, pasted] = ["new alpha beta", "new alpha betanew alpha beta"];
    assert_eq!(heard, [typed.to_owned(), pasted.to_owned(), format!("{pasted}!")].map(|text| format!("name Text({text:?})")));
}

#[test]
fn a_middle_click_needs_a_field_that_takes_text() {
    for body in [
        format!("{FIELD}.disabled(true)"),
        format!("{FIELD}.busy(true)"),
        format!("{FIELD}.takesFocus(false)"),
        r#"Rect().frame(width: 300, height: 40).onTap { emit("tap") }"#.into(),
        "Text(shown).selectable().frame(width: 300, height: 40)".into(),
    ] {
        let source = format!(r#"
            state shown = "alpha beta"
            VStack(spacing: 0) {{ {body}; TextField("Other").frame(width: 300, height: 40).onChange {{ emit("other") }} }}
        "#);
        let heard = play(&source, [300., 80.], &[
            &|page| left(page, [150., 60.], 1),
            &|page| button(page, MouseButton::Middle, [150., 20.], 1),
            &|_| assert_eq!(asked(), NOTHING, "{body}"),
        ]);
        assert_eq!(heard, NOTHING, "{body}");
    }
}

fn themed(source: &str, size: [f32; 2], selection: Option<[f64; 4]>, step: impl FnMut(u32, &Page) -> bool) -> image::RgbaImage {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let environment = Environment::new(&[], &[]).unwrap().with_palette(selection.map(|ink| ("selection", ink))).unwrap();
    let pictures: PictureSource = Rc::new(|_| None);
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    picture(document, size, 1., Told(Heard::default()), step).unwrap()
}

#[test]
fn selected_page_text_takes_the_selection_colour_of_the_theme_and_grey_in_a_window_without_the_keys() {
    let leave = |is_left| {
        set_test_left(is_left);
        window::loom_host_redraw();
    };
    let brave = spot(WORDS, [300., 120.], 20., "brave");
    for [is_left, is_dark, is_themed] in [[false, false, false], [true, false, false], [false, true, false], [true, true, false], [false, false, true], [true, false, true]] {
        let mut wanted = [0u8; 3];
        let picture = themed(WORDS, [300., 120.], is_themed.then_some([1., 0., 1., 0.5]), |index, page| {
            match index {
                0 => page.follow_system(System { is_dark, ..System::default() }),
                1 => left(page, brave, 2),
                2 => {
                    let colors = page.read(|page| {
                        let theme = &page.layout.theme;
                        let [red, green, blue, _] = theme.token("accent");
                        (theme.resolve_color("selection").unwrap_or([red, green, blue, 0.3]), theme.token("background"))
                    });
                    let (ink, under) = colors.unwrap();
                    let over = |part: usize| ((ink[part] * ink[3] + under[part] * (1. - ink[3])) * 255.).round() as u8;
                    wanted = if is_left { [0xaa; 3] } else { [over(0), over(1), over(2)] };
                    leave(is_left);
                }
                _ => return false,
            }
            true
        });
        set_test_left(false);
        let is_wanted = |pixel: &&image::Rgba<u8>| pixel.0.iter().zip(wanted).all(|(&part, wanted)| part.abs_diff(wanted) <= 3);
        let filled = picture.pixels().filter(is_wanted).count();
        assert!(filled > 300, "{filled} pixels of {wanted:?}, left: {is_left}, dark: {is_dark}, themed: {is_themed}");
    }
}

#[test]
fn a_right_click_on_the_header_of_a_linked_code_block_selects_nothing() {
    let source = r#"VStack { Text(spans: [["text": "site", "link": "copy", "quote": ["id": "c", "code": true, "header": "Swift", "link": "copy"]]]).font(size: 13).selectable().fillWidth() }.onLink { emit("open", url) }"#;
    let (header, body) = ([20., 90.], [20., 112.]);
    play(source, [200., 200.], &[
        &|page| right(page, header),
        &|page| {
            assert_eq!(rows(page), ["Copy Link"]);
            assert_eq!(selected(page), None);
            keys(page, &["escape"]);
        },
        &|page| right(page, body),
        &|page| assert_eq!(selected(page).as_deref(), Some("site")),
    ]);
    for plain in [source.replace(r#", "link": "copy"]]"#, "]]"), source.replace(r#""link": "copy", "quote""#, r#""quote""#).replace(r#", "link": "copy"]]"#, "]]")] {
        play(&plain, [200., 200.], &[
            &|page| right(page, header),
            &|page| assert_eq!(selected(page), None, "{plain}"),
        ]);
    }
}

#[test]
fn a_middle_click_takes_the_code_cell_under_it_and_pastes() {
    let source = r#"
        state code = "1"
        ZStack(alignment: .topLeading) { CodeField(count: 4, code: $code).id("code").accessibilityLabel("Login code") }
            .frame(width: 300, height: 120, alignment: .topLeading)
    "#;
    let cell = |page: &Page, label: &str| {
        let rows = read_aloud(page);
        let [x, y, width, height] = row(&rows, label).frame;
        [x + width / 2., y + height / 2.]
    };
    let focused = |page: &Page| {
        let rows = read_aloud(page);
        let focused = rows.iter().filter(|row| row.flags & screen_access::FOCUSED != 0);
        focused.map(|row| row.texts[0].clone()).collect::<Vec<_>>()
    };
    let (taken, pasted): (&[&str], &[&str]) = if cfg!(target_os = "linux") { (&["Digit 4 of 4"], &["paste"]) } else { (&[], &[]) };
    play(source, [300., 120.], &[
        &|page| {
            asked();
            button(page, MouseButton::Middle, cell(page, "Digit 4 of 4"), 1);
        },
        &|page| {
            assert_eq!(focused(page), taken);
            assert_eq!(asked(), pasted);
        },
    ]);
}
