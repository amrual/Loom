use super::*;

fn field(modifiers: &str, name: &str, width: u32, mut work: impl FnMut(u32, &Page) -> bool) {
    let source = format!("state name = \"{name}\"\nVStack(alignment: .leading) {{ TextField(\"Name of the bot\", text: $name){modifiers}.id(\"name\").frame(width: {width}) }}");
    film(&source, [300., 120.], |index, page| {
        if index == 0 {
            page.focus_field("name", false);
            return true;
        }
        work(index - 1, page)
    });
}

fn from_area(page: &Page) -> [f64; 2] {
    let area = page.element_frame("name").unwrap();
    let [x, _, width, _] = page.0.hands.caret.get();
    [x - area.x - 10., x + width - area.x - 10.]
}

fn measured(text: &str, key: &'static str) -> f64 {
    let mut width = 0.;
    field(".prefix(\"@\")", text, 600, |index, page| {
        match index {
            0 => press(page, key),
            1 => width = from_area(page)[0],
            _ => return false,
        }
        true
    });
    width
}

#[test]
fn a_long_text_shows_the_prefix_at_its_start_and_the_suffix_at_its_end() {
    let name = "a_long_name_for_a_field";
    let (before, end, prefix) = (measured(name, "end"), measured("a_long_name_for_a_fieldbot", "end"), measured(name, "home"));
    let mut is_done = false;
    field(r#".prefix("@").suffix(name == "" ? "" : "bot")"#, name, 90, |index, page| {
        let room = page.element_frame("name").unwrap().width - 20.;
        assert!(end > room, "{end} {room}");
        match index {
            0 => press(page, "end"),
            1 => {
                let left = before - from_area(page)[0];
                assert!((left..=left + room).contains(&(end - 1.)), "{left} {room} {end}");
                press(page, "home");
            }
            2 => {
                let [start, caret_end] = from_area(page);
                let left = prefix - start;
                assert!(left.abs() <= 1., "{left}");
                assert!(caret_end <= room, "{caret_end} {room}");
                is_done = true;
            }
            _ => return false,
        }
        true
    });
    assert!(is_done);
}
