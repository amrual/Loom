use super::*;

struct Read {
    text: String,
    letters: Vec<(loom_render::Frame, usize)>,
    rects: Vec<Option<loom_render::Frame>>,
    widest: f64,
    lines: usize,
    truncated: bool,
}

fn read(view: &str) -> Read {
    let source = format!(r#"VStack(alignment: .leading) {{ {view}.id("text") }}"#);
    Screen::open(&source, sized(400., 100., false)).read(|laid, request| {
        let shown = laid.shown_letters(request)?;
        let units: Vec<u16> = request.text.encode_utf16().collect();
        let links: Vec<_> = shown.iter().map(|letter| TextLink { range: letter.units.clone(), text: String::new(), target: String::new(), is_answered: false }).collect();
        let rects = laid.link_frames(request, &links)?;
        Ok(Read {
            text: shown.iter().map(|letter| String::from_utf16_lossy(&units[letter.units.clone()])).collect(),
            letters: shown.iter().map(|letter| (letter.frame, letter.line)).collect(),
            rects,
            widest: laid.block.measured_line(0, false)?.width,
            lines: laid.rows.len(),
            truncated: laid.truncated(&request.text),
        })
    })
}

#[test]
fn every_drawn_character_has_its_place_in_the_text() {
    for line in ["plain text", "Cafe\u{301} 👩‍👧 déjà", "שלום עולם", "one שלום two", "a  b "] {
        let found = read(&format!(r#"Text("{line}").frame(width: 400, height: 40)"#));
        assert_eq!(found.text, line);
        let mut end = 0.;
        for ((letter, _), rect) in found.letters.iter().zip(&found.rects) {
            if let Some(rect) = rect {
                near(letter.x, rect.x, 0.01, line);
                near(letter.width, rect.width, 0.01, line);
                near(letter.y + letter.height / 2., rect.y + rect.height / 2., rect.height / 2., line);
            } else {
                near(letter.x, end, 0.01, line);
                near(letter.width, 0., 0.01, line);
            }
            end = letter.x + letter.width;
        }
    }
}

#[test]
fn lines_keep_their_order_and_a_break_has_no_width() {
    let found = read(r#"Text("one\ntwo three four five\nsix").frame(width: 60, height: 100)"#);
    assert!(found.lines >= 3);
    assert_eq!(found.text, "one\ntwo three four five\nsix");
    let lines: Vec<usize> = found.letters.iter().map(|letter| letter.1).collect();
    assert!(lines.is_sorted(), "{lines:?}");
    assert_eq!((found.letters[3].0.width, found.letters[3].1), (0., 0));
    let mut seen = lines.clone();
    seen.dedup();
    assert_eq!(seen, (0..found.lines).collect::<Vec<_>>());
    assert!(found.letters[0].0.y < found.letters.last().unwrap().0.y);
}

#[test]
fn cut_text_is_not_found() {
    for (mode, start, end) in [("tail", true, false), ("head", false, true), ("middle", true, true)] {
        let found = read(&format!(r#"Text("start a very long hidden middle part end").lineLimit(1).truncation(.{mode}).frame(width: 110, height: 30)"#));
        assert!(found.truncated);
        assert!(!found.text.contains("hidden middle"), "{mode}: {}", found.text);
        assert_eq!(found.text.starts_with("start"), start, "{mode}: {}", found.text);
        assert_eq!(found.text.ends_with("end"), end, "{mode}: {}", found.text);
    }
    let found = read(r#"Text("first\nsecond\nthird").lineLimit(2).frame(width: 300, height: 60)"#);
    assert_eq!(found.text.chars().take(8).collect::<String>(), "first\nse");
}

#[test]
fn every_letter_of_a_ligature_has_a_place() {
    let found = read(r#"Text("office fix").frame(width: 200, height: 40)"#);
    assert_eq!(found.text, "office fix");
    assert!(found.letters.iter().all(|letter| letter.0.width > 0.), "{:?}", found.letters);
    let left = found.letters.iter().map(|letter| letter.0.x).fold(f64::MAX, f64::min);
    let right = found.letters.iter().map(|letter| letter.0.x + letter.0.width).fold(f64::MIN, f64::max);
    near(right - left, found.widest, 0.01, "ligature");
}
