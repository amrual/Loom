use super::*;

const UNSPACED: [&[&str]; 5] = [
    &["我们", "明天", "去", "北京", "大学", "图书", "馆", "看书"],
    &["新しい", "写真", "を", "送", "って", "くだ", "さい"],
    &["ฉัน", "ชอบ", "อ่าน", "หนังสือ"],
    &["ကျွန်တော်", "စာအုပ်", "ဖတ်", "တယ်"],
    &["អាន", "សៀវភៅ"],
];

fn field(note: &str, options: &str, mut work: impl FnMut(usize, &Page) -> bool) {
    let source = format!("state note = \"{note}\"\nVStack {{ TextField(\"Note\", text: $note){options}.id(\"note\") }}");
    let mut is_done = false;
    film(&source, [300., 100.], |index, page| {
        if index == 0 {
            page.focus_field("note", false);
            return true;
        }
        let goes_on = work(index as usize - 1, page);
        is_done = !goes_on;
        goes_on
    });
    assert!(is_done);
}

fn clicked(note: &str, options: &str, mut points: impl FnMut(&Page) -> Vec<[f64; 2]>) -> Vec<String> {
    let (mut places, mut copied) = (Vec::new(), Vec::new());
    field(note, options, |step, page| {
        if step == 0 {
            places = points(page);
        } else {
            copied.push(selected(page));
        }
        let Some(&[x, y]) = places.get(step) else { return false };
        double_click(page, x, y);
        true
    });
    copied
}

fn range_box(page: &Page, start: usize, end: usize) -> [f64; 4] {
    let answer = page.editor(&[Input::Int(start as i64), Input::Int(end as i64)]).unwrap();
    crate::desktop::program::input::Reader(&answer).frame().unwrap()
}

fn selected(page: &Page) -> String {
    loom_bridge::with_page(page.0.id, |page| page.field_edit().unwrap().selected().to_owned()).unwrap()
}

fn double_click(page: &Page, x: f64, y: f64) {
    let (button, position, modifiers) = (MouseButton::Left, at(x as f32, y as f32), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 2, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 2 }));
}

#[test]
fn any_part_of_a_letter_selects_its_word_in_both_directions() {
    let spaced: [&[&str]; 4] = [&["one", " ", "two", ",", " ", "three"], &["שלום", " ", "עולם"], &["שלום", " ", "abc", " ", "עולם"], &["one", " ", "שלום", " ", "two"]];
    for words in spaced.into_iter().chain(UNSPACED) {
        let text = words.concat();
        let letters: Vec<&str> = words.iter().flat_map(|&word| loom_strings::characters(word).map(move |_| word)).collect();
        let mut units = 0;
        let places: Vec<_> = loom_strings::characters(&text).map(|letter| {
            let start = units;
            units += letter.encode_utf16().count();
            (start, units)
        }).collect();
        let copied = clicked(&text, ".fillWidth()", |page| {
            let area = page.element_frame("note").unwrap();
            let mut points = Vec::new();
            for &(start, end) in &places {
                let [x, y, width, height] = range_box(page, start, end);
                for part in [0.1, 0.4, 0.6, 0.9] {
                    points.extend([area.y + 3., y + height / 2., area.y + area.height - 3.].map(|row| [x + width * part, row]));
                }
            }
            points
        });
        let expected: Vec<&str> = letters.iter().flat_map(|&word| [word; 12]).collect();
        assert_eq!(copied, expected, "{text}");
    }
}

#[test]
fn the_word_keys_stop_at_the_same_words() {
    let khmer: &[&str] = &["ខ្ញុំ", "ចូលចិត្ត", "អាន", "សៀវភៅ"];
    for words in UNSPACED.into_iter().chain([khmer]) {
        let text = words.concat();
        let first = loom_strings::characters(&text).next().unwrap().encode_utf16().count();
        let mut keys: Vec<&'static str> = vec!["home"];
        keys.extend(words.iter().map(|_| "alt-shift-right"));
        keys.push("end");
        keys.extend(words.iter().map(|_| "alt-shift-left"));
        let mut copied = Vec::new();
        field(&text, ".fillWidth()", |step, page| {
            if step == 0 {
                let [x, y, width, height] = range_box(page, 0, first);
                double_click(page, x + width / 2., y + height / 2.);
                return true;
            }
            let shown = selected(page);
            if !shown.is_empty() {
                copied.push(shown);
            }
            let Some(&name) = keys.get(step - 1) else { return false };
            press(page, name);
            true
        });
        let mut expected = vec![words[0].to_owned()];
        expected.extend((0..words.len()).map(|last| words[..=last].concat()));
        expected.extend((0..words.len()).rev().map(|first| words[first..].concat()));
        assert_eq!(copied, expected, "{text}");
    }
}

#[test]
fn the_room_after_a_wrapped_line_selects_its_last_space() {
    let copied = clicked("hello wonderful world of things", ".lineLimit(4).frame(width: 170)", |page| {
        let area = page.element_frame("note").unwrap();
        [(0, 1), (30, 31)].map(|(start, end)| {
            let [_, y, _, height] = range_box(page, start, end);
            [area.x + area.width - 11., y + height / 2.]
        }).to_vec()
    });
    assert_eq!(copied, [" ", "things"]);
}
