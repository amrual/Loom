use super::*;

#[test]
#[cfg(target_os = "linux")]
fn the_other_mouse_buttons_take_the_cell_under_them() {
    let source = r#"
        state code = "1"
        state name = ""
        state locked = false
        VStack(spacing: 0) {
            CodeField(count: 4, code: $code).id("code").accessibilityLabel("Login code").disabled(locked)
                .onChange { emit("edit", newValue.kind, newValue.code) }.onTap { emit("submit", code) }
            TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
        }
    "#;
    let mut seen = Vec::new();
    film(source, [300., 120.], |index, page| {
        let frame = page.element_frame("code").unwrap();
        let first = frame.x + ((frame.width - 204.) / 2.).round() + 10.;
        let click = |cell: u32, button| {
            let x = first + 20. + f64::from(cell) * 48.;
            let (position, modifiers) = (at(x as f32, (frame.y + frame.height / 2.) as f32), Modifiers::default());
            page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
            page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
        };
        let focused = || {
            let data = page.ask(&[Input::Text("editing")])?;
            let number = |place: usize| f64::from_le_bytes(data[20 + place * 8..28 + place * 8].try_into().unwrap());
            Some(((number(0) + number(2) / 2. - first) / 48.).floor() as i32)
        };
        match index {
            0 => {
                let _ = crate::desktop::window::take_asked();
                click(2, MouseButton::Right);
            }
            1 => {
                seen.push((focused(), crate::desktop::window::take_asked().iter().filter(|asked| *asked == "paste").count()));
                click(3, MouseButton::Middle);
            }
            2 => seen.push((focused(), crate::desktop::window::take_asked().iter().filter(|asked| *asked == "paste").count())),
            _ => return false,
        }
        true
    });
    assert_eq!(seen, [(Some(2), 0), (Some(3), 1)]);
}
