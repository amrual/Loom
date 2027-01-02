use super::*;

const HEBREW: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
const ARABIC: &str = "\u{633}\u{644}\u{627}\u{645}";

fn hosted(lines: &[(&str, Edge)]) -> Layout {
    let parts = lines.iter().map(|&(text, edge)| Sample::paragraph(text, |style| style.alignment = edge));
    laid(&Sample::joined(parts), 300., 0.)
}

fn turn_typing(layout: &mut Layout, alignment: Edge) {
    let mut style = style(13.);
    style.paragraph.alignment = alignment;
    layout.typing = Typing { style: Arc::new(style), ..layout.typing.clone() };
}

fn caret(layout: &mut Layout, at: usize) -> f64 {
    layout.caret_frame(at, false).x
}

#[test]
fn the_new_line_after_a_right_to_left_line_takes_the_caret_to_the_right() {
    for word in [HEBREW, ARABIC] {
        let mut layout = hosted(&[(&format!("{word}\n"), Edge::Right)]);
        assert_eq!(caret(&mut layout, 5), 300.);
        assert_eq!(layout.stem(5).x, 300.);
        assert!(layout.is_right_to_left(5));
    }
}

#[test]
fn the_caret_stands_in_the_same_place_after_it_was_away() {
    for (above, edge) in [(HEBREW, Edge::Right), ("abc", Edge::Natural)] {
        let places = [Edge::Natural, Edge::Right].map(|typed| {
            let mut layout = hosted(&[(&format!("{above}\n"), edge)]);
            turn_typing(&mut layout, typed);
            let end = layout.text().len();
            (caret(&mut layout, end), layout.stem(end).x)
        });
        assert_eq!(places[0], places[1]);
        assert_eq!(places[0].0, if edge == Edge::Right { 300. } else { 0. });
    }
}

#[test]
fn two_empty_lines_both_follow_the_line_above() {
    let mut layout = hosted(&[("\u{5e9}\u{5dc}\u{5d5}\u{5dd}\n", Edge::Right), ("\n", Edge::Natural)]);
    assert_eq!((caret(&mut layout, 5), caret(&mut layout, 6)), (300., 300.));
    assert!(layout.is_right_to_left(5) && layout.is_right_to_left(6));
}

#[test]
fn an_empty_line_between_hebrew_and_english_follows_the_one_above() {
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), ("\n", Edge::Natural), ("abc", Edge::Natural)]);
    assert_eq!(caret(&mut layout, 5), 300.);
    assert_eq!(caret(&mut layout, 6), 0.);
}

#[test]
fn a_line_of_digits_or_an_emoji_stays_where_it_was() {
    for visible in ["123", "\u{1f600}"] {
        let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), (visible, Edge::Natural)]);
        assert_eq!(layout.line(5).used.x, 0.);
        let end = layout.text().len();
        assert!(caret(&mut layout, end) < 100.);
    }
}

#[test]
fn a_line_of_spaces_follows_the_line_above() {
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), (" ", Edge::Natural)]);
    let row = layout.line(5);
    near(row.used.x + row.used.width, 300.);
}

#[test]
fn a_first_line_without_letters_keeps_the_direction_of_the_field() {
    let mut right = hosted(&[("\n", Edge::Right), (HEBREW, Edge::Right)]);
    assert_eq!(caret(&mut right, 0), 300.);
    let mut left = hosted(&[("\n", Edge::Natural), (HEBREW, Edge::Right)]);
    assert_eq!(caret(&mut left, 0), 0.);
    let mut empty = Layout::new(settings(300., 0.));
    turn_typing(&mut empty, Edge::Right);
    assert_eq!(caret(&mut empty, 0), 300.);
}

#[test]
fn an_english_letter_turns_the_empty_line_to_the_left() {
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right)]);
    assert_eq!(caret(&mut layout, 5), 300.);
    Sample::plain("a", 13.).put(&mut layout, 5..5);
    assert_eq!(caret(&mut layout, 5), 0.);
}

#[test]
fn a_change_of_the_line_above_turns_the_lines_below_it() {
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), ("\n", Edge::Natural), ("\n", Edge::Natural)]);
    near(caret(&mut layout, 7), 300.);
    Sample::paragraph("abcd", |_| {}).put(&mut layout, 0..4);
    assert_eq!((caret(&mut layout, 5), caret(&mut layout, 6), caret(&mut layout, 7)), (0., 0., 0.));
}

#[test]
fn an_empty_line_of_a_code_block_stays_on_the_left() {
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), ("\n", Edge::Natural), ("12", Edge::Natural)]);
    let mut settings = layout.settings().clone();
    settings.rules = Some(Rules { blocks: vec![5..8], ..Rules::default() });
    settings.rules.as_mut().unwrap().plain.width = 300.;
    settings.rules.as_mut().unwrap().first.width = 300.;
    settings.rules.as_mut().unwrap().following.width = 300.;
    layout.set(settings);
    assert_eq!(caret(&mut layout, 5), 0.);
    assert!(caret(&mut layout, 8) < 100.);

    for (alignment, base) in [(Edge::Left, None), (Edge::Natural, Some(false))] {
        let mut layout = laid(
            &Sample::joined([
                Sample::paragraph(&format!("{HEBREW}\n"), |style| style.alignment = Edge::Right),
                Sample::paragraph("\n", |style| (style.alignment, style.base) = (alignment, base)),
            ]),
            300.,
            0.,
        );
        turn_typing(&mut layout, alignment);
        let mut typed = (*layout.typing.style).clone();
        typed.paragraph.base = base;
        layout.typing.style = Arc::new(typed);
        assert_eq!((caret(&mut layout, 5), caret(&mut layout, 6)), (0., 0.));
    }
}

#[test]
fn a_numbered_text_follows_the_line_above_too() {
    let mut layout = numbered(&format!("{HEBREW}\n\n"), &[(6, 0)]);
    assert!(caret(&mut layout, 5) > 298. && caret(&mut layout, 6) > 298.);
}

#[test]
fn ten_thousand_empty_lines_are_not_looked_through_again_for_a_key() {
    let breaks = "\n".repeat(10_000);
    let mut layout = hosted(&[(&format!("{HEBREW}\n"), Edge::Right), (&breaks, Edge::Natural)]);
    let mut end = layout.text().len();
    assert_eq!(caret(&mut layout, end), 300.);
    assert!(layout.looked <= 2 * 10_002, "{}", layout.looked);
    layout.looked = 0;
    for key in ["\n", "\n", " "] {
        Sample::plain(key, 13.).put(&mut layout, end..end);
        end += 1;
        near(caret(&mut layout, end), 300.);
    }
    assert!(layout.looked <= 12, "{}", layout.looked);
}
