//! What `PortableTextFlowTests` of the app asks of the text inside a block, asked of its layout.

use super::*;
use loom_text_tools::composed_sequence;

const HEBREW: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";

fn stems(laid: &mut Layout) -> Vec<f64> {
    (0..=laid.text().len()).map(|at| laid.stem(at).x).collect()
}

#[test]
fn lines_cover_the_text_and_stand_on_each_other() {
    let text = "Several words that wrap in a narrow column\nshort\n\nend\n";
    for mut laid in [
        plain(text, width("Several words")),
        laid(&Sample::plain(text, 16.), 120., 0.),
    ] {
        let rows = rows(&mut laid);
        assert!(rows.len() > 5);
        assert_eq!(pieces(&mut laid).concat(), text);
        let mut starts: Vec<_> = rows
            .iter()
            .map(|row| laid.text().paragraph(row.range.start).0)
            .collect();
        starts.dedup();
        assert_eq!(starts, [0, 43, 49, 50]);
        for pair in rows.windows(2) {
            near(bottom(&pair[0].used), pair[1].used.y);
        }
        let whole = 0..laid.text().len();
        let segments = laid.segments(&whole);
        assert_eq!(segments.len(), rows.len());
        for segment in segments
            .iter()
            .filter(|segment| segment.row.used.width > 0.)
        {
            let used = segment.row.used;
            assert!(used.y < segment.baseline && segment.baseline < bottom(&used));
        }
        assert!(bottom(&laid.used().unwrap()) > bottom(&rows.last().unwrap().used));
    }
}

#[test]
fn a_point_finds_its_character_in_every_line() {
    let hebrew = format!("{HEBREW} \u{5e2}\u{5d5}\u{5dc}\u{5dd}");
    let samples = [
        ("Hello wide world of words", "Hello wide ", 3),
        (&hebrew, HEBREW, 2),
        (
            "a\u{1f468}\u{200d}\u{1f469}b",
            "a\u{1f468}\u{200d}\u{1f469}b",
            1,
        ),
    ];
    for (text, line, count) in samples {
        let mut laid = plain(text, width(line) + 1.);
        assert_eq!(rows(&mut laid).len(), count, "{text}");
        for mut laid in [laid, super::laid(&Sample::plain(text, 16.), 90., 0.)] {
            let mut at = 0;
            while at < laid.text().len() {
                let letter = composed_sequence(laid.text().units(), at);
                let place = laid.frame(&letter).unwrap();
                if place.width > 1. {
                    let hit = laid.pick(Point {
                        x: place.x + place.width / 2.,
                        y: place.y + place.height / 2.,
                    });
                    assert_eq!(hit.letter, letter.start, "{text}");
                    assert!((letter.start..=letter.end).contains(&hit.nearest), "{text}");
                }
                at = letter.end;
            }
        }
    }
}

#[test]
fn a_right_to_left_text_starts_at_the_right_edge() {
    let mut sample = Sample::plain(HEBREW, 16.);
    sample.0[0].1.paragraph.alignment = Edge::Right;
    for mut laid in [
        styled(HEBREW, 200., 0., |style| style.alignment = Edge::Right),
        laid(&sample, 200., 0.),
    ] {
        let places = stems(&mut laid);
        near(places[0], 200.);
        assert!(places.is_sorted_by(|one, next| one > next), "{places:?}");
    }
}

#[test]
fn the_caret_stands_after_a_wrap_and_after_a_line_break() {
    for size in [13., 16.] {
        let word = laid(&Sample::plain("abc ", size), 200., 0.)
            .frame(&(0..4))
            .unwrap()
            .width;
        let mut laid = laid(&Sample::plain("abc def\nghi\n", size), word + 4., 0.);
        let lines = rows(&mut laid);
        assert!(lines.len() > 2);
        near(laid.stem(4).y, lines[1].used.y);
        near(laid.stem(7).y, lines[1].used.y);
        assert!(laid.stem(7).x > laid.stem(6).x);
        near(laid.stem(12).x, 0.);
        assert!(laid.stem(12).y > laid.stem(11).y);
    }
}

#[test]
fn mixed_directions_keep_one_caret_for_every_place() {
    for size in [13., 16.] {
        let places = stems(&mut laid(
            &Sample::plain(&format!("abc {HEBREW} def"), size),
            300.,
            0.,
        ));
        assert!(
            places[..3].is_sorted_by(|one, next| one < next),
            "{places:?}"
        );
        assert!(
            places[5..8].is_sorted_by(|one, next| one > next),
            "{places:?}"
        );
        assert!(
            places[..12].iter().all(|place| *place < places[12]),
            "{places:?}"
        );
    }
}

#[test]
fn a_point_beside_a_mixed_line_finds_the_letter_at_that_edge() {
    for size in [13., 16.] {
        let mut laid = laid(&Sample::plain(&format!("abc {HEBREW}"), size), 300., 0.);
        let used = laid.line(0).used;
        let mut nearest = |x| laid.pick(Point { x, y: 5. }).nearest;
        assert_eq!(nearest(right(&used) + 90.), 4);
        assert_eq!(nearest(used.x - 90.), 0);
    }
}

#[test]
fn hello_has_height_a_selection_and_a_caret_at_each_end() {
    let mut layout = laid(&Sample::plain("Hello", 16.), 300., 0.);
    assert_eq!(layout.text().len(), 5);
    assert!(layout.used().unwrap().height > 0.);
    assert!(layout.stem(0).x < layout.stem(5).x);
    assert!(!layout.segments(&(0..5)).is_empty());
    assert_eq!(layout.pick(Point { x: -50., y: 5. }).nearest, 0);
}

#[test]
fn a_tap_beyond_the_short_last_line_finds_its_end() {
    let text = "For decades they were just math. Now we photograph them.";
    let mut layout = laid(&Sample::plain(text, 16.), 300., 0.);
    let middle = |caret: Frame| caret.y + caret.height / 2.;
    let end = layout.text().len();
    let y = middle(layout.stem(end));
    assert!(y > middle(layout.stem(0)));
    assert_eq!(layout.pick(Point { x: 5000., y }).nearest, end);
}
