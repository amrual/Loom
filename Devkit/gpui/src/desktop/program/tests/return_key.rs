use super::*;

#[test]
fn return_and_escape_in_a_field_of_a_page() {
    let source = r#"
        meta returnKey = "submit"
        state note = ""
        state draft = ""
        on submit() { emit("returned") }
        VStack(spacing: 10) {
            TextField("Note", text: $note).fillWidth().id("note")
            TextField("Draft", text: $draft).lineLimit(4).fillWidth().id("draft")
        }
    "#;
    let mut written = Vec::new();
    let (heard, _) = film(source, [300., 160.], |index, page| {
        match index {
            0 => page.focus_field("note", false),
            1 => page.type_character("one"),
            2 => press(page, "enter"),
            3 => page.focus_field("draft", false),
            4 => page.type_character("two"),
            5 => press(page, "enter"),
            6 => {
                written.push(text(page, 1));
                press(page, "shift-enter");
            }
            7 => press(page, "escape"),
            8 => press(page, "backspace"),
            9 => written.extend([text(page, 0), text(page, 1)]),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["returned"]);
    assert_eq!(written, ["two", "one", "two\n"]);
}

fn text(page: &Page, slot: usize) -> String {
    page.read(|page| page.session.values().text(page.session.state()[slot]).unwrap()).unwrap()
}

#[test]
fn a_space_that_an_input_method_commits_into_an_offered_field_is_a_press_of_space() {
    let source = r#"Rect().frame(width: 60, height: 40).onTap { emit("pressed") }"#;
    let (heard, _) = film(source, [300., 300.], |index, page| {
        match index {
            0 => press(page, "tab"),
            1 => super::super::super::field::loom_host_field(9, true, c"".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 0., 0.),
            2 => page.commit(" "),
            3 => super::super::super::field::loom_host_field(0, false, c"".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 0., 0.),
            _ => return false,
        }
        true
    });
    assert_eq!(heard, ["pressed"]);
}
