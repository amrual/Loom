use super::*;

fn button(page: &Page, button: MouseButton, x: f64, y: f64) {
    let (position, modifiers) = (at(x as f32, y as f32), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
}

fn offered(page: &Page) -> Vec<String> {
    page.with(|page| page.edit_menus().open().map(|menu| menu.rows.iter().filter(|row| row.enabled).map(|row| row.title.clone()).collect::<Vec<_>>())).unwrap().unwrap_or_default()
}

fn caret_cell(page: &Page, first: f64) -> Option<f64> {
    let data = page.ask(&[Input::Text("editing")]).filter(|data| data.len() >= 52)?;
    let number = |at: usize| f64::from_le_bytes(data[20 + at * 8..28 + at * 8].try_into().unwrap());
    Some(((number(0) + number(2) / 2. - first + 20.) / 48.).floor())
}

#[test]
fn the_other_buttons_on_a_code_field_take_the_cell_under_them() {
    let source = r#"state code = "1"
        VStack(spacing: 0) { CodeField(count: 4, code: $code).id("code") }"#;
    let mut seen = Vec::new();
    film(source, [300., 260.], |index, page| {
        let frame = page.element_frame("code").unwrap();
        let first = frame.x + ((frame.width - 204.) / 2.).round() + 30.;
        let y = frame.y + frame.height / 2.;
        match index {
            0 => button(page, MouseButton::Right, first + 96., y),
            1 => {
                seen.push((offered(page), caret_cell(page, first)));
                press(page, "escape");
            }
            2 => {
                seen.push((offered(page), caret_cell(page, first)));
                crate::desktop::window::take_asked();
                button(page, MouseButton::Middle, first + 144., y);
            }
            3 => {
                let pasted = crate::desktop::window::take_asked();
                seen.push((pasted, caret_cell(page, first)));
            }
            _ => return false,
        }
        true
    });
    let mut wanted = vec![(vec!["Paste".to_owned()], Some(2.)), (Vec::new(), Some(2.))];
    wanted.push(if cfg!(target_os = "linux") { (vec!["paste".to_owned()], Some(3.)) } else { (Vec::new(), Some(2.)) });
    assert_eq!(seen, wanted);
}

#[test]
fn a_locked_code_field_opens_no_menu() {
    let source = r#"state code = "1"
        state locked = false
        VStack(spacing: 0) {
            CodeField(count: 4, code: $code).id("code").disabled(locked)
            Rect().frame(width: 100, height: 40).onTap { locked = true }.id("lock")
        }"#;
    let mut seen = Vec::new();
    film(source, [300., 260.], |index, page| {
        let code = page.element_frame("code").unwrap();
        let lock = page.element_frame("lock").unwrap();
        let first = code.x + ((code.width - 204.) / 2.).round() + 30.;
        match index {
            0 => button(page, MouseButton::Left, first, code.y + code.height / 2.),
            1 => button(page, MouseButton::Left, lock.x + 5., lock.y + 5.),
            2 => press(page, "menu"),
            3 => {
                seen.push(offered(page));
                button(page, MouseButton::Right, first, code.y + code.height / 2.);
            }
            4 => seen.push(offered(page)),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, [Vec::<String>::new(), Vec::new()]);
}

#[test]
fn a_right_press_on_a_field_that_does_not_type_yet_keeps_its_menu() {
    let source = "state text = \"\"\nZStack { TextField(\"Name\", text: $text).frame(width: 200, height: 40) }";
    let mut seen = Vec::new();
    film(source, [300., 300.], |index, page| {
        match index {
            0 => button(page, MouseButton::Right, 150., 150.),
            2 => seen.push((!offered(page).is_empty(), page.0.hands.editor().is_some())),
            1 => (),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, [(true, true)]);
}

#[test]
fn a_right_press_on_a_tappable_rect_above_a_search_field_opens_the_menu_of_the_field() {
    let cover = r##"Rect().fill("#336699").frame(width: 200, height: 100).onTap { emit("button") }"##;
    let mut seen = Vec::new();
    for cover in [cover.to_owned(), format!("{cover}.aboveNatives()")] {
        let source = format!("state text = \"\"\nZStack {{ SearchField(\"Find\").frame(width: 200, height: 100)\n{cover} }}");
        film(&source, [300., 300.], |index, page| {
            match index {
                0 => button(page, MouseButton::Right, 150., 150.),
                1 => seen.push((!offered(page).is_empty(), page.0.hands.editor().is_some())),
                _ => return false,
            }
            true
        });
    }
    assert_eq!(seen, [(true, true), (false, false)]);
}

#[test]
fn a_double_press_on_a_field_under_selectable_text_selects_nothing() {
    for (field, takes) in [(r#"TextField("Name")"#, true), (r#"SearchField("Find")"#, true), (r#"SearchField("Find").disabled(true)"#, false)] {
        let source = format!(r#"ZStack {{
            Rect().frame(width: 200, height: 100).onTap {{ emit("behind") }}
            {field}.id("field").frame(width: 200, height: 100)
            Text("Readable text").selectable()
        }}"#);
        let mut seen = None;
        let (heard, _) = film(&source, [200., 100.], |index, page| {
            match index {
                0 => {
                    for click_count in 1..=2 {
                        let (button, position, modifiers) = (MouseButton::Left, at(100., 50.), Modifiers::default());
                        page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
                        page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
                    }
                }
                1 => seen = Some((page.0.hands.editor().is_some(), loom_bridge::selected_text(page.0.id))),
                _ => return false,
            }
            true
        });
        assert_eq!(seen, Some((takes, None)), "{field}");
        assert_eq!(heard, Vec::<String>::new(), "{field}");
    }
}

#[test]
fn the_menu_key_opens_the_menu_in_the_middle_of_a_padded_control() {
    let source = r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 260, height: 400).onTap { emit("back") }
            Toggle(value: true).frame(width: 84, height: 24).padding(leading: 40).onTap {}.onMenu { emit("menu", x, y, rootX, rootY) }.id("switch")
        }"#;
    let (heard, _) = film(source, [260., 400.], |index, page| {
        match index {
            0 => {
                press(page, "tab");
                press(page, "tab");
            }
            1 => press(page, "menu"),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["menu Double(62.0) Double(12.0) Double(62.0) Double(12.0)"]);
}

#[test]
fn a_click_outside_a_page_inside_closes_its_menu_and_is_spent() {
    let source = r#"state text = ""
        VStack(spacing: 0) {
            Media("one").frame(width: 300, height: 100)
            Media("two").frame(width: 300, height: 100)
            Rect().frame(width: 300, height: 100).onTap { emit("outer tap") }
        }.frame(width: 300, height: 300)"#;
    let field = r#"state text = "alpha"
        TextField("In", text: $text).frame(width: 300, height: 40)"#;
    let tapped = r#"Rect().fillWidth().fillHeight().onTap { emit("tap") }"#;
    for (place, height) in [([280., 260.], "outer"), ([280., 160.], "inner")] {
        let heard = Heard::default();
        let mut seen = Vec::new();
        let (outer, _) = film(source, [300., 300.], |index, page| {
            match index {
                0 => {
                    put_inside(page, "one", field, &heard, "one");
                    put_inside(page, "two", tapped, &heard, "two");
                }
                1 => button(page, MouseButton::Right, 20., 50.),
                2 => seen.push(page.tree().iter().any(|page| page.shows_menu() || page.has_popup())),
                3 => button(page, MouseButton::Left, place[0], place[1]),
                4 => seen.push(page.tree().iter().any(|page| page.shows_menu() || page.has_popup())),
                5 => return false,
                _ => (),
            }
            true
        });
        assert_eq!(seen, [true, false], "{height}");
        assert!(!outer.iter().chain(heard.borrow().iter()).any(|line| line.contains("tap")), "{height}: {outer:?}");
    }
}
