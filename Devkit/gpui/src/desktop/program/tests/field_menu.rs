use super::*;

#[test]
fn the_menu_key_and_a_right_click_open_the_edit_menu_and_keep_the_selection() {
    let source = r#"
        state text = "mmmm mm"
        ZStack(alignment: .topLeading) { TextField("Name", text: $text).frame(width: 300, height: 40) }.frame(width: 300, height: 260, alignment: .topLeading)
    "#;
    let mut shown = Vec::new();
    let (_, _) = film(source, [300., 260.], |index, page| {
        let keys = |names: &[&'static str]| names.iter().for_each(|name| press(page, name));
        match index {
            0 => keys(&["tab"]),
            1 => keys(&["home", "shift-right", "shift-right"]),
            2 => keys(&["menu"]),
            3 => {
                shown.push(menu_and_selection(page));
                keys(&["escape"]);
            }
            4 => keys(&["home", "right", "right", "shift-left", "shift-left"]),
            5 => {
                shown.push(menu_and_selection(page));
                let (button, position, modifiers) = (MouseButton::Right, at(8., 20.), Modifiers::default());
                page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
                page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
            }
            6 => shown.push(menu_and_selection(page)),
            _ => return false,
        }
        true
    });
    let offered = ["Cut", "Copy", "Paste", "Delete", "Select All"].map(str::to_owned).to_vec();
    assert_eq!(shown, [(offered.clone(), Some(0..2)), (Vec::new(), Some(0..2)), (offered, Some(0..2))]);
}

fn menu_and_selection(page: &Page) -> (Vec<String>, Option<std::ops::Range<usize>>) {
    page.with(|page| {
        let rows = page.edit_menus().open().map(|menu| menu.rows.iter().filter(|row| row.enabled).map(|row| row.title.clone()).collect());
        (rows.unwrap_or_default(), page.field_edit().map(|edit| edit.selection()))
    }).unwrap()
}

#[test]
fn an_input_method_marking_under_the_edit_menu_keeps_a_backwards_selection_only_for_the_same_text() {
    let source = r#"VStack { TextField("Name").id("name").frame(width: 300, height: 30) }"#;
    for (kind, marked, is_kept, text, selection) in [
        (1, Some(0..5), true, "hello", 2..5),
        (1, Some(0..5), false, "help!", 5..5),
        (1, Some(0..5), false, "", 2..5),
        (1, None, false, "hello", 7..7),
        (3, Some(0..1), true, "", 0..1),
        (4, None, false, " you", 6..6),
    ] {
        let mut shown = None;
        film(source, [400., 300.], |index, page| {
            let session = || field::published().unwrap().0;
            match index {
                0 => press(page, "tab"),
                1 => page.commit("hello"),
                2 => (0..3).for_each(|_| _ = press(page, "shift-left")),
                3 => {
                    let caret = super::super::input::rect(session(), 3, 3);
                    let (button, position, modifiers) = (MouseButton::Right, at(caret.x + caret.w / 2., caret.y + caret.h / 2.), Modifiers::default());
                    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
                    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
                }
                4 => {
                    assert!(page.shows_menu());
                    page.type_text(field::Edit { kind, range: marked.clone(), text, selected: None, physical: 0, session: session() });
                }
                5 => {
                    let edited = page.with(|page| page.field_edit().map(|edit| edit.selection())).unwrap();
                    shown = Some((page.shows_menu(), edited, typed_field().unwrap()));
                }
                _ => return false,
            }
            true
        });
        let (is_open, edited, (published, composed)) = shown.unwrap();
        assert_eq!((is_open, edited), (is_kept, Some(selection)), "{marked:?} {text:?}");
        assert_eq!(composed.is_some(), kind == 1 && !text.is_empty(), "{published:?} {composed:?}");
    }
}
