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
