use super::*;

fn field(text: &str, modifiers: &str, binding: &str, is_right_to_left: bool, mut step: impl FnMut(u32, &Page, &Heard) -> bool) -> Vec<String> {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let source = format!("state text = \"{text}\"\nVStack {{ TextField(\"Password\"{binding}).secure(){modifiers}.id(\"password\").frame(width: 200) }}");
    let bytes = loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap();
    let document = Document {
        bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left, background: None, glass: None,
        state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(), pictures: Rc::new(|_| None),
        models: Vec::new(), sounds: None, fonts: None, menu: None, is_fixture: false, checks_words: false,
    };
    let heard = Heard::default();
    let told = heard.clone();
    picture(document, [240., 100.], 1., Told(heard.clone()), |index, page| {
        if index == 0 {
            page.focus_field("password", false);
            return true;
        }
        step(index - 1, page, &told)
    }).unwrap();
    heard.take()
}

fn caret(page: &Page) -> usize {
    loom_bridge::with_page(page.0.id, |page| page.field_edit().unwrap().caret()).unwrap()
}

fn content(page: &Page) -> String {
    loom_bridge::with_page(page.0.id, |page| page.field_edit().unwrap().text().to_owned()).unwrap()
}

fn caret_box(page: &Page) -> [f64; 4] {
    page.0.hands.caret.get()
}

fn range_box(page: &Page, start: i64, end: i64) -> [f64; 4] {
    let answer = page.editor(&[Input::Int(start), Input::Int(end)]).unwrap();
    crate::desktop::program::input::Reader(&answer).frame().unwrap()
}

#[test]
fn a_click_beside_a_dot_puts_the_caret_between_whole_characters() {
    const OFFSETS: [usize; 4] = [0, 1, 2, 3];
    for is_right_to_left in [false, true] {
        let mut carets = Vec::new();
        let mut clicked = 0;
        field("a👩‍👧b", "", ", text: $text", is_right_to_left, |index, page, _| {
            match index {
                0 => _ = page.press_key("home", false),
                1..=3 => {
                    carets.push(caret_box(page));
                    page.press_key("right", false);
                }
                4 => {
                    carets.push(caret_box(page));
                    assert_eq!(caret(page), 3, "{is_right_to_left}");
                    let [x, _, width, _] = range_box(page, 0, 7);
                    assert!(x <= carets[0][0] && x + width >= carets[3][0], "{is_right_to_left} {x} {width} {carets:?}");
                }
                _ => {
                    let probe = (index - 5) as usize;
                    if probe > 0 {
                        let before = probe - 1;
                        assert_eq!(caret(page), OFFSETS[before / 2 + before % 2], "{is_right_to_left} {before}");
                    }
                    if probe == 6 {
                        return false;
                    }
                    let [left, right] = [carets[probe / 2], carets[probe / 2 + 1]];
                    let (middle, step) = ((left[0] + right[0]) / 2., right[0] - left[0]);
                    assert!(step.abs() > 4., "{carets:?}");
                    let part = if probe % 2 == 0 { -0.25 } else { 0.25 };
                    page.click([middle + step * part, left[1] + left[3] / 2.], false);
                    clicked += 1;
                }
            }
            true
        });
        assert_eq!(clicked, 6);
    }
}

#[test]
fn a_backspace_takes_a_whole_dot_and_is_told_as_deleted() {
    for (is_hidden, presses) in [(true, 4), (false, 7)] {
        let modifiers = format!(r#".secure({is_hidden}).secretField("password").onChange {{ emit("kind", newValue.kind) }}"#);
        let heard = field("", &modifiers, "", false, |index, page, _| {
            let index = index as usize;
            if index == 0 {
                page.type_character("รหัสที่");
                return true;
            }
            if index > 1 && index <= presses + 1 || index == 1 {
                let text = content(page);
                let count = if is_hidden { loom_strings::characters(&text).count() } else { text.encode_utf16().count() };
                assert_eq!(count, presses + 1 - index, "{is_hidden} {index}");
            }
            if index <= presses + 1 {
                page.press_key("backspace", false);
                return true;
            }
            false
        });
        let mut expected = vec![r#"kind Text("type")"#];
        expected.extend(std::iter::repeat_n(r#"kind Text("delete")"#, presses));
        assert_eq!(heard, expected, "{is_hidden}");
    }
}

#[test]
fn a_long_password_works_at_both_ends() {
    const COUNT: usize = 10_000;
    for is_right_to_left in [false, true] {
        for (name, end, away, part) in [("home", 0, "right", -0.25), ("end", COUNT, "left", 0.25)] {
            let mut at = [0.; 4];
            let mut is_done = false;
            field(&"a".repeat(COUNT), "", ", text: $text", is_right_to_left, |index, page, _| {
                match index {
                    0 => _ = page.press_key(name, false),
                    1 => {
                        at = caret_box(page);
                        assert_eq!(caret(page), end, "{is_right_to_left} {name}");
                        let shown = page.element_frame("password").unwrap();
                        assert!(at[0] >= shown.x + 10. && at[0] + at[2] <= shown.x + shown.width - 10., "{at:?} {shown:?}");
                        page.press_key(away, false);
                    }
                    2 => {
                        let beside = caret_box(page);
                        let (middle, step) = ((at[0] + beside[0]) / 2., (beside[0] - at[0]).abs());
                        at[0] = middle + step * part;
                        (0..4).for_each(|_| _ = page.press_key(away, false));
                    }
                    3 => {
                        assert_eq!(caret(page), if end == 0 { 5 } else { COUNT - 5 });
                        page.click([at[0], at[1] + at[3] / 2.], false);
                    }
                    4 => {
                        assert_eq!(caret(page), end, "{is_right_to_left} {name}");
                        is_done = true;
                    }
                    _ => return false,
                }
                true
            });
            assert!(is_done);
        }
    }
}
