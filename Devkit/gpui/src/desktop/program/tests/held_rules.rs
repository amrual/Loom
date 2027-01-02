use super::*;

const SHAKEN: &str = r#"
    state code = "12"
    VStack(spacing: 0) {
        Rect().frame(width: 40, height: 20).id("box")
        HStack { TextField("Name").id("inner") }.id("row")
        TextField("Password").secretField("auth.password").id("secret")
        HStack { TextField("Password").secretField("card").id("field") }.id("card")
        CodeField(count: 4, code: $code).id("code")
        KeyEntry(text: "", selection: [0, 0]).id("shortcut")
    }
"#;

fn beeps(shakes: &[(&str, bool, bool)]) -> usize {
    BEEPS.set(0);
    watched(SHAKEN, [400., 200.], |index, page, _| {
        if index == 1 {
            shakes.iter().for_each(|&(id, is_whole, is_silent)| page.shake(id, is_whole, is_silent));
        }
        index < 4
    });
    BEEPS.get()
}

#[test]
fn a_shake_beeps_once_unless_it_is_silent() {
    let cases = [
        ("box", false, false, 1), ("box", false, true, 0), ("row", false, true, 0), ("auth.password", false, true, 0), ("code", false, true, 0),
        ("card", true, false, 1), ("code", true, false, 1), ("shortcut", true, false, 1), ("missing", true, false, 1),
    ];
    for (id, is_whole, is_silent, expected) in cases {
        assert_eq!(beeps(&[(id, is_whole, is_silent)]), expected, "{id} {is_whole} {is_silent}");
    }
    assert_eq!(beeps(&[("missing", false, false), ("other", false, true)]), 1);
    assert_eq!(beeps(&[("inner", false, false), ("inner", false, false)]), 1);
}

#[test]
fn a_wrong_key_of_a_code_beeps_and_return_does_not() {
    BEEPS.set(0);
    let mut counts = Vec::new();
    let source = r#"
        state code = "12"
        VStack { CodeField(count: 4, code: $code).id("code").onTap { code = "" } }
    "#;
    watched(source, [400., 200.], |index, page, _| {
        match index {
            1 => page.focus_field("code", false),
            2 => press(page, "left"),
            3 => page.type_character("x"),
            5 => {
                counts.push(BEEPS.get());
                press(page, "enter");
            }
            7 => counts.push(BEEPS.get()),
            _ => (),
        }
        index < 7
    });
    assert_eq!(counts, [1, 1]);
}

#[test]
fn held_text_lights_up_no_button_that_moves_under_it() {
    let source = r##"
        state note = "one two three"
        state other = "abc def"
        VStack(spacing: 0) {
            TextField("Note", text: $note).frame(height: 30).id("note")
            if other != "" { Rect().fill("#808080").frame(width: 300, height: 90) }
            Rect().fill("#0000ff").frame(width: 300, height: 250).hoverColor(.red).onTap {}
        }
    "##;
    let colour = |is_let_go: bool| {
        let mut was_held = false;
        let (_, image) = film(source, [300., 400.], |index, page| {
            match index {
                1 => {
                    for click_count in [1, 2] {
                        let (button, position, modifiers) = (MouseButton::Left, at(12., 30.), Modifiers::default());
                        page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
                        page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
                    }
                }
                3 => hold(page, 12., 30.),
                4 => mouse_at(page, 150., 110., true),
                6 => _ = page.set("other", Input::Text("")),
                9 => {
                    was_held = page.with(|page| page.offered_drag().is_some()).unwrap();
                    if is_let_go {
                        let_go(page, 150., 110.);
                    }
                }
                _ => (),
            }
            index < 12
        });
        assert!(was_held);
        image.get_pixel(150, 110).0
    };
    let [held, let_go_of] = [false, true].map(colour);
    assert!(held[2] > 200 && held[0] < 60, "held {held:?}");
    assert!(let_go_of[0] > 200 && let_go_of[2] < 120, "let go {let_go_of:?}");
}
