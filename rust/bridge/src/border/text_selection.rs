use loom_render::{Frame, selection_shape};
use loom_runtime::controls::shown_text;
use std::ops::Range;

const BYTES: bool = false;
const UNITS: bool = true;

fn word(text: &str, offset: isize, utf16: bool) -> Option<Range<isize>> {
    let range = crate::page::interaction::shown_word(text, offset.try_into().ok()?, utf16)?;
    Some(range.start as isize..range.end as isize)
}

fn paragraph(text: &str, offset: isize, utf16: bool) -> Range<isize> {
    let range = shown_text::paragraph(text, offset.try_into().unwrap(), utf16);
    range.start as isize..range.end as isize
}

fn copy(text: &str, range: Range<isize>, utf16: bool) -> String {
    shown_text::copy(text, range.start as usize..range.end as usize, utf16).unwrap().to_string()
}

fn length(text: &str, utf16: bool) -> isize {
    (if utf16 { text.encode_utf16().count() } else { text.len() }) as isize
}

#[test]
fn a_word_is_the_same_at_every_position_in_both_encodings() {
    for shown in ["e\u{301}_Б9", "hello", "שלום", "!"] {
        let text = format!("before {shown} after");
        for utf16 in [UNITS, BYTES] {
            let whole = 7..7 + length(shown, utf16);
            for offset in whole.clone() {
                assert_eq!(word(&text, offset, utf16), Some(whole.clone()), "{shown} {offset}");
            }
            assert_eq!(copy(&text, whole, utf16), shown);
        }
    }
}

#[test]
fn a_word_of_a_text_without_spaces_is_the_one_of_the_dictionary() {
    crate::page::interaction::tests::install_field_host();
    let text = "(我们明天去北京)";
    for utf16 in [UNITS, BYTES] {
        let mut at = 1;
        for shown in ["我们", "明天", "去", "北京"] {
            let whole = at..at + length(shown, utf16);
            for offset in whole.clone() {
                assert_eq!(word(text, offset, utf16), Some(whole.clone()), "{shown} {offset}");
            }
            assert_eq!(copy(text, whole.clone(), utf16), shown);
            at = whole.end;
        }
    }
}

#[test]
fn ascii_letters_digits_and_three_marks_join_a_word() {
    for unit in 0..0x80_u8 {
        let mark = char::from(unit);
        let text = format!("a{mark}b");
        let wanted = if "_'.".contains(mark) || mark.is_ascii_alphanumeric() { 0..3 } else { 1..2 };
        for utf16 in [UNITS, BYTES] {
            assert_eq!(word(&text, 1, utf16), Some(wanted.clone()), "{unit}");
        }
    }
}

#[test]
fn a_mark_inside_a_word_keeps_it_whole() {
    for shown in ["don't", "It\u{2019}s", "3.14", "1,234.5", "example.com", "l\u{2019}e\u{301}t\u{e9}", "e\u{301}'a"] {
        let text = format!("({shown}).");
        for utf16 in [UNITS, BYTES] {
            let whole = 1..1 + length(shown, utf16);
            for offset in whole.clone() {
                assert_eq!(word(&text, offset, utf16), Some(whole.clone()), "{shown} {offset}");
            }
        }
    }
    for (text, offset, wanted) in [
        ("I don't know", 3, "don't"),
        ("I don't know", 5, "don't"),
        ("It\u{2019}s 3.14, or 1,234.5", 1, "It\u{2019}s"),
        ("Pi is 3.14, or 1,234.5", 7, "3.14"),
        ("Pi is 3.14, or 1,234.5", 16, "1,234.5"),
        ("see example.com.", 6, "example.com"),
        ("see example.com.", 15, "."),
        ("one,two 'three'", 1, "one"),
        ("one,two 'three'", 10, "three"),
        ("Wait...", 5, "."),
    ] {
        assert_eq!(copy(text, word(text, offset, BYTES).unwrap(), BYTES), wanted, "{text} {offset}");
    }
}

#[test]
fn a_mark_beside_a_word_is_not_part_of_it() {
    for (text, offset, wanted) in [
        ("one,two", 1, 0..3),
        ("one,two", 3, 3..4),
        ("'three'", 3, 1..6),
        ("'three'", 6, 6..7),
        ("Wait...", 5, 5..6),
        ("a.1", 1, 1..2),
    ] {
        for utf16 in [UNITS, BYTES] {
            assert_eq!(word(text, offset, utf16), Some(wanted.clone()), "{text} {offset}");
        }
    }
}

#[test]
fn a_word_keeps_an_emoji_whole_and_ends_with_the_text() {
    let text = "one,👩‍👧,two.";
    let emoji = 4..4 + length("👩‍👧", BYTES);
    for offset in emoji.clone() {
        assert_eq!(word(text, offset, BYTES), Some(emoji.clone()));
    }
    assert_eq!(word(text, 3, BYTES), Some(3..4));
    assert_eq!(word(" x🙂y\u{fffd} ", 3, BYTES), Some(2..6));
    assert_eq!(word(text, length(text, UNITS), UNITS), None);
    assert_eq!(word(text, -1, UNITS), None);
    assert_eq!(word("", 0, UNITS), None);
    assert_eq!(word("hello", isize::MAX, BYTES), Some(5..5));
    assert_eq!(word("", 3, BYTES), Some(0..0));
}

#[test]
fn a_paragraph_ends_at_a_line_feed_in_both_encodings() {
    let middle = "漢🙂\r";
    let text = format!("\n{middle}\nlast\n");
    for utf16 in [UNITS, BYTES] {
        let whole = 1..1 + length(middle, utf16);
        for offset in whole.clone() {
            assert_eq!(paragraph(&text, offset, utf16), whole);
        }
        assert_eq!(copy(&text, whole.clone(), utf16), middle);
        assert_eq!(paragraph(&text, 0, utf16), 1..1);
        assert_eq!(paragraph(&text, whole.end, utf16), whole.end + 1..whole.end + 1);
    }
    let end = length(&text, BYTES);
    assert_eq!(paragraph(&text, end, BYTES), end..end);
    assert_eq!(paragraph("", isize::MAX, UNITS), 0..0);
    assert_eq!(paragraph("a\u{2028}b", 2, BYTES), 0..5);
}

#[test]
fn the_corner_of_a_selection_is_a_quarter_of_its_line() {
    assert_eq!([20., 3., 0., f64::NAN].map(|height| selection_shape::radius(height)), [5., 0.75, 0., 0.]);
}

fn groups(rects: [Frame; 2]) -> Vec<Vec<Frame>> {
    let marks = selection_shape::groups(&rects, selection_shape::LINE_WIDTH);
    marks.chunk_by(|_, next| next.kind != 1).map(|group| group.iter().map(|mark| mark.rect).collect()).collect()
}

#[test]
fn overlapping_rows_share_one_group_and_separated_rows_do_not() {
    let first = Frame { x: 0., y: 0., width: 100., height: 10. };
    let next = |y| Frame { x: 10., y, width: 50., height: 10. };
    let joined = groups([first, next(8.)]);
    assert_eq!(joined.len(), 1);
    let edges: Vec<_> = joined[0].iter().map(|r| [r.y, r.y + r.height]).collect();
    assert_eq!(edges, [[0., 9.], [9., 18.]]);
    assert_eq!(groups([first, next(30.)]).len(), 2);
}

#[test]
fn the_word_and_the_paragraph_of_a_press_keep_whole_characters() {
    let part_of = |text: &str, range: Range<isize>| shown_text::copy(text, range.start as usize..range.end as usize, BYTES).unwrap().to_owned();
    let word = |text: &str, offset| part_of(text, word(text, offset, BYTES).unwrap());
    let paragraph_text = |text: &str, offset| part_of(text, paragraph(text, offset, BYTES));
    let greeting = "Héllo wörld_1!";
    assert_eq!([2, 8, 15].map(|at| word(greeting, at)), ["Héllo", "wörld_1", "!"]);
    assert_eq!(word("a 👩‍👧 b", 5), "👩‍👧");
    assert_eq!(word("don't", 3), "don't");
    assert_eq!(word("word", 4), "");
    assert_eq!(paragraph_text("one\ntwo three\nfour", 6), "two three");
    let text = "one\r\n🙂 two\n";
    assert_eq!(paragraph_text(text, 1), "one\r");
    assert_eq!(paragraph(text, 4, BYTES), 5..5);
    assert_eq!(word(text, 6), "🙂");
    assert_eq!(paragraph_text(text, 10), "🙂 two");
    let end = length(text, BYTES);
    assert_eq!(paragraph(text, end, BYTES), end..end);
    for (start, end) in [(6, 9), (0, usize::MAX)] {
        assert_eq!(shown_text::copy(text, start..end, BYTES), None);
    }
}

#[test]
fn shown_words_and_paragraphs_around_a_character() {
    assert_eq!(word("hello big world", 7, UNITS), Some(6..9));
    assert_eq!(word("hello", 4, UNITS), Some(0..5));
    assert_eq!(paragraph("one\ntwo\nthree", 5, UNITS), 4..7);
    assert_eq!(paragraph("one\ntwo\nthree", 9, UNITS), 8..13);
}

#[test]
fn shown_words_keep_marks_numbers_and_underscores_but_stop_at_punctuation() {
    let text = "e\u{301}_Б9+例!";
    for at in 0..5 {
        assert_eq!(word(text, at, UNITS), Some(0..5));
    }
    for at in 5..length(text, UNITS) {
        assert_eq!(word(text, at, UNITS), Some(at..at + 1));
    }
}

#[test]
fn shown_words_at_both_halves_of_a_surrogate_pair_use_utf16_offsets() {
    for (at, expected) in (1..=5).zip([1..2, 2..4, 2..4, 4..6, 4..6]) {
        assert_eq!(word(" x🙂y\u{fffd} ", at, UNITS), Some(expected));
        assert_eq!(word(" x𐐀y\u{fffd} ", at, UNITS), Some(1..6));
    }
}

#[test]
fn shown_paragraphs_exclude_line_feeds_and_keep_carriage_returns() {
    let text = "\nабзац\n";
    for at in 1..=5 {
        assert_eq!(paragraph(text, at, UNITS), 1..6);
    }
    assert_eq!(paragraph(text, 0, UNITS), 1..1);
    assert_eq!(paragraph(text, 6, UNITS), 7..7);
    assert_eq!(paragraph("\n", 0, UNITS), 1..1);
    assert_eq!(paragraph("text\n", 5, UNITS), 5..5);
    let text = "a\n漢字🙂\r\nlast";
    for at in 2..=6 {
        assert_eq!(paragraph(text, at, UNITS), 2..7);
    }
    assert_eq!(paragraph(text, 7, UNITS), 8..8);
    assert_eq!(paragraph(text, 11, UNITS), 8..12);
}
