use super::*;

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
