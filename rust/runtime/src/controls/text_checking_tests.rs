use super::*;

fn units(text: &str) -> isize {
    text.encode_utf16().count() as isize
}

#[test]
fn ranges_are_clamped_to_the_text() {
    assert_eq!(Span::new(3, 4).clamp(10), Span::new(3, 4));
    assert_eq!(Span::new(8, 9).clamp(10), Span::new(8, 2));
    assert_eq!(Span::new(10, 1).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(-4, 6).clamp(10), Span::new(0, 6));
    assert_eq!(Span::new(2, -1).clamp(10), Span::new(2, 0));
    assert_eq!(Span::new(NOT_FOUND, 3).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(0, 5).clamp(0), Span::new(0, 0));
    assert_eq!(Span::new(4, 2).clamp(-3), Span::new(0, 0));
    assert_eq!(Span::new(isize::MAX - 1, 9).clamp(isize::MAX), Span::new(isize::MAX - 1, 1));
}

#[test]
fn edits_join_into_one_waiting_range() {
    let first = record_edit(None, Span::new(10, 3), 3, 20);
    assert_eq!(first, Span::new(10, 3));
    let second = record_edit(Some(first), Span::new(2, 4), 2, 22);
    assert_eq!(second, Span::new(2, 13));
    assert_eq!(record_edit(Some(second), Span::new(0, 1), -10, 12), Span::new(0, 12));
    let later = record_edit(Some(Span::new(2, 4)), Span::new(10, 2), 2, 22);
    assert_eq!(later, Span::new(2, 10));
    assert_eq!(record_edit(Some(later), Span::new(8, 0), -15, 5), Span::new(2, 3));
    assert_eq!(record_edit(Some(Span::new(3, 2)), Span::new(3, 0), -9, 4), Span::new(0, 3));
    assert_eq!(record_edit(None, Span::new(0, 0), 0, 0), Span::new(0, 0));
    assert_eq!(record_edit(Some(Span::new(0, 0)), Span::new(0, 0), -4, 0), Span::new(0, 0));
}

#[test]
fn an_edit_at_either_end_of_the_text_stays_inside_it() {
    let length = units("ab");
    assert_eq!(record_edit(None, Span::new(length, 0), 0, length), Span::new(2, 0));
    assert_eq!(record_edit(None, Span::new(0, 5), 5, length), Span::new(0, 2));
    assert_eq!(record_edit(Some(Span::new(0, 1)), Span::new(length - 1, 1), 1, length), Span::new(0, 2));
    assert_eq!(record_edit(Some(Span::new(1, 1)), Span::new(0, 1), 1, length), Span::new(0, 2));
}

#[test]
fn a_correction_that_changes_the_length_moves_what_waits_after_it() {
    let waiting = Span::new(12, 5);
    assert_eq!(record_edit(Some(waiting), Span::new(4, 9), 6, 40), Span::new(4, 19));
    assert_eq!(record_edit(Some(waiting), Span::new(4, 2), -3, 40), Span::new(4, 10));
    assert_eq!(record_edit(Some(waiting), Span::new(14, 1), 3, 40), Span::new(12, 5));
    assert_eq!(adjusted_caret(20, &[4, 3, 9], 40), 26);
    assert_eq!(adjusted_caret(20, &[4, 9, 3], 40), 14);
}

#[test]
fn offsets_count_utf16_units_of_emoji_composed_and_right_to_left_text() {
    let text = "e\u{301} 👍🏽 שלום abc";
    let length = units(text);
    assert_eq!(length, 16);
    let emoji = Span::new(units("e\u{301} "), units("👍🏽"));
    assert_eq!(emoji, Span::new(3, 4));
    let hebrew = Span::new(emoji.end() + 1, units("שלום"));
    let mut rows = [SPELLING, 0, emoji.location, emoji.length, SPELLING, 0, hebrew.location, hebrew.length, SPELLING, 0, 13, 9];
    assert_eq!(classify(&mut rows, Some(hebrew.location + 2), length), (2, Some(hebrew)));
    assert_eq!(rows[..8], [SPELLING, 3, 4, 0, SPELLING, 13, 3, 0]);
    assert_eq!(record_edit(Some(hebrew), emoji, emoji.length - 1, length), Span::new(3, 12));
    assert!(!rechecks(hebrew, Span::new(hebrew.end(), 0)));
    assert!(rechecks(hebrew, Span::new(hebrew.end() + 1, 0)));
    assert_eq!(next([emoji, hebrew], emoji), Some(hebrew));
}

#[test]
fn the_word_being_typed_is_skipped_and_grammar_details_are_placed_in_the_sentence() {
    let mut rows = [SPELLING, 0, 0, 4, SPELLING, 0, 8, 4, GRAMMAR, 20, 2, 3, GRAMMAR, 20, 7, 2, SPELLING, 0, 30, 10, GRAMMAR, 38, 0, 0];
    assert_eq!(classify(&mut rows, Some(10), 35), (4, Some(Span::new(8, 4))));
    assert_eq!(rows[..16], [SPELLING, 0, 4, 0, GRAMMAR, 22, 3, 0, GRAMMAR, 27, 2, 0, SPELLING, 30, 5, 0]);
    let mut ends = [SPELLING, 0, 0, 3, SPELLING, 0, 7, 3];
    assert_eq!(classify(&mut ends, Some(0), 10), (1, Some(Span::new(0, 3))));
    assert_eq!(classify(&mut [SPELLING, 0, 7, 3], Some(10), 10), (0, Some(Span::new(7, 3))));
    assert_eq!(classify(&mut [SPELLING, 0, 7, 3], None, 10), (1, None));
    assert_eq!(classify(&mut [SPELLING, 0, NOT_FOUND, 3, 9, 0, 1, 1], Some(2), 10), (0, None));
    assert_eq!(classify(&mut [], Some(0), 0), (0, None));
    assert_eq!(classify(&mut [SPELLING, 0, 0, 3], None, 0), (0, None));
}

#[test]
fn a_skipped_word_is_checked_again_once_the_caret_leaves_it() {
    let skipped = Span::new(5, 5);
    assert!(!rechecks(skipped, Span::new(5, 0)));
    assert!(!rechecks(skipped, Span::new(10, 0)));
    assert!(rechecks(skipped, Span::new(6, 2)));
    assert!(rechecks(skipped, Span::new(4, 0)));
    assert!(rechecks(skipped, Span::new(11, 0)));
    assert!(!rechecks(Span::new(0, 0), Span::new(0, 0)));
}

#[test]
fn marks_prefer_spelling() {
    assert_eq!([0, 1, 2, 3, 4, 6].map(mark), [0, SPELLING, GRAMMAR, SPELLING, 0, GRAMMAR]);
}

#[test]
fn the_next_misspelling_wraps_to_the_first() {
    let places = [Span::new(5, 3), Span::new(15, 2)];
    assert_eq!(next([], Span::new(0, 0)), None);
    assert_eq!(next(places, Span::new(0, 0)), Some(places[0]));
    assert_eq!(next(places, Span::new(2, 3)), Some(places[0]));
    assert_eq!(next(places, Span::new(2, 4)), Some(places[1]));
    assert_eq!(next(places, Span::new(10, 0)), Some(places[1]));
    assert_eq!(next(places, Span::new(18, 2)), Some(places[0]));
}

#[test]
fn typed_letters_choose_the_kinds_to_look_for() {
    let all = QUOTE | DASH | CORRECTION | REPLACEMENT;
    assert_eq!(typing_kinds(true, true, all), QUOTE | DASH);
    assert_eq!(typing_kinds(true, false, all), QUOTE | DASH);
    assert_eq!(typing_kinds(false, true, all), DASH | CORRECTION | REPLACEMENT);
    assert_eq!(typing_kinds(false, false, all), DASH);
    assert_eq!(typing_kinds(false, true, QUOTE), 0);
    assert_eq!(typing_kinds(true, true, QUOTE), QUOTE);
    assert_eq!(typing_kinds(false, true, CORRECTION), CORRECTION);
}

#[test]
fn substitutions_are_planned_from_the_end_without_overlaps() {
    let rows = [0, 9, 1, 1, 7, 2, 2, 4, 5, 3, 0, 3];
    let mut order = [isize::MAX; 6];
    assert_eq!(plan(&rows, 10, 1, None, &mut order), 2);
    assert_eq!(order[..2], [0, 1]);
    assert_eq!(plan(&[2, 0, 9, 3, 0, 9, 2, 0, 8], 10, 1, None, &mut order), 1);
    assert_eq!(order[0], 0);
    assert_eq!(plan(&[1, 4, 2, 1, 4, 2], 6, 1, None, &mut order), 1);
    assert_eq!(plan(&[2, 3, 0, 3, 3, 0, 0, 3, 1], 4, 1, None, &mut order), 3);
    assert_eq!(order[..3], [0, 1, 2]);
    assert_eq!(plan(&[0, 0, 1], 1, 1, None, &mut []), 0);
    assert_eq!(plan(&[], 0, 0, None, &mut order), 0);
    assert_eq!(plan(&[7, 0, 1], 1, 1, None, &mut order), 0);
}

#[test]
fn the_caret_follows_replacements_before_it() {
    assert_eq!(adjusted_caret(10, &[8, 2, 1, 2, 3, 5], 11), 11);
    assert_eq!(adjusted_caret(15, &[], 10), 10);
    assert_eq!(adjusted_caret(5, &[5, 2, 6], 20), 5);
    assert_eq!(adjusted_caret(5, &[3, 2, 0], 20), 3);
    assert_eq!(adjusted_caret(0, &[0, 0, 4], 4), 4);
}

#[test]
fn dots_stay_inside_the_word_and_under_the_baseline() {
    let mut places = [0.; 8];
    assert_eq!(dots([10., 30.], 14., [0., 20.], 0., 0., &mut places), (26., 5));
    assert_eq!(places, [0., 4., 8., 12., 16., 0., 0., 0.]);
    assert_eq!(dots([10., 20.], 14., [3., 9.5], 2., 100., &mut places), (117.5, 2));
    assert_eq!(places[..2], [5., 9.]);
    assert_eq!(dots([0., 20.], 10., [0., 2.], 0., 0., &mut places).1, 0);
    assert_eq!(dots([0., 20.], 10., [0., 20.], 0., 0., &mut []).1, 5);
    assert_eq!(dots([0., 20.], 10., [0., f64::INFINITY], 0., 0., &mut []).1, MOST_DOTS);
    assert_eq!(dots([0., 20.], 10., [f64::NAN, 9.], 0., 0., &mut []).1, 0);
    assert_eq!(dots([0., 20.], 10., [1e300, f64::INFINITY], 0., 0., &mut []).1, 1);
}

#[test]
fn a_range_that_is_missing_negative_or_too_long_is_clamped() {
    assert_eq!(Span::new(isize::MAX, 5).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(-3, 8).clamp(10), Span::new(0, 8));
    assert_eq!(Span::new(4, -2).clamp(10), Span::new(4, 0));
    assert_eq!(Span::new(14, 5).clamp(10), Span::new(10, 0));
    assert_eq!(Span::new(6, 20).clamp(10), Span::new(6, 4));
    assert_eq!(Span::new(2, 3).clamp(0), Span::new(0, 0));
    assert_eq!(Span::new(2, 3).clamp(-5), Span::new(0, 0));
}

#[test]
fn a_later_edit_keeps_what_waits_before_it_and_a_shrink_is_clamped() {
    let first = record_edit(None, Span::new(2, 3), 1, 20);
    let second = record_edit(Some(first), Span::new(10, 2), 2, 22);
    assert_eq!(second, Span::new(2, 10));
    assert_eq!(record_edit(Some(second), Span::new(8, 0), -15, 5), Span::new(2, 3));
}

#[test]
fn a_plan_drops_misses_and_overlaps_and_starts_from_the_end() {
    let rows = [2, 0, 2, 0, 4, 1, 2, 0, 3, 3, 1, 2, 1, 2, 2, 0, 8, 1, 1, 6, 2];
    let mut order = [isize::MAX; 7];
    assert_eq!(plan(&rows, 9, 1, None, &mut order), 2);
    assert_eq!(order[..2], [5, 6]);
    let mut order = [isize::MAX; 3];
    assert_eq!(plan(&[2, 0, 3, 3, 1, 2, 2, 0, 2], 4, 1, None, &mut order), 1);
    assert_eq!(order[0], 0);
}

#[test]
fn the_caret_moves_by_replacements_before_it_and_stays_in_the_text() {
    assert_eq!(adjusted_caret(10, &[12, 2, 5, 4, 3, 5, 0, 2, 1], 20), 11);
    assert_eq!(adjusted_caret(15, &[], 10), 10);
    assert_eq!(adjusted_caret(6, &[2, 4, 1], 8), 3);
}

#[test]
fn the_next_misspelling_follows_the_selection_and_wraps() {
    assert_eq!(next([], Span::new(0, 0)), None);
    let places = [Span::new(2, 3), Span::new(10, 2), Span::new(18, 2)];
    assert_eq!(next(places, Span::new(0, 0)), Some(places[0]));
    assert_eq!(next(places, Span::new(2, 3)), Some(places[1]));
    assert_eq!(next(places, Span::new(10, 0)), Some(places[1]));
    assert_eq!(next(places, Span::new(18, 2)), Some(places[0]));
}

#[test]
fn dots_are_counted_first_and_then_placed_under_the_line() {
    let line = |line: [f64; 2], baseline: f64, bounds: [f64; 2], inset: f64, origin: f64| {
        let mut places = vec![0.; dots(line, baseline, bounds, inset, origin, &mut []).1];
        let (y, count) = dots(line, baseline, bounds, inset, origin, &mut places);
        assert_eq!(count, places.len());
        (y, places)
    };
    let (y, places) = line([10., 24.], 13., [5., 15.5], 3., 4.);
    assert_eq!(places.len(), 3);
    for (place, expected) in places.iter().zip([8., 12., 16.]) {
        assert!((place - expected).abs() <= 0.001, "{place}");
    }
    assert!((y - 25.5).abs() <= 0.001, "{y}");
    assert!((DOT - 2.5).abs() <= 0.001);
    let (y, places) = line([10., 30.], 12., [0., 6.4], 0., 2.);
    assert_eq!(places.len(), 1);
    assert!((y - 26.).abs() <= 0.001, "{y}");
    assert!(line([0., 10.], 8., [0., 2.4], 5., 0.).1.is_empty());
}

#[test]
fn flags_move_with_the_text() {
    for (range, text, expected) in [
        (5..5, "XY", "..###..###...."),
        (2..2, "XY", "....######...."),
        (8..8, "XY", "..######......"),
        (4..6, "XYZ", "..##...##...."),
        (4..6, "", "..####...."),
        (0..4, "Q", ".####...."),
        (1..9, "XYZ", "......."),
    ] {
        let mut marks = Marks::default();
        marks.checked(Span::new(0, 12), &[SPELLING, 2, 6, 0]);
        let old = Span::new(range.start, range.end - range.start);
        let delta = units(text) - old.length;
        marks.replace(old, delta, 0);
        let shown: String = (0..12 + delta).map(|i| if marks.at(i).is_some() { '#' } else { '.' }).collect();
        assert_eq!(shown, expected);
    }
}

#[test]
fn edits_preserve_each_character_and_only_join_equal_marks() {
    for start in 0..=8 {
        for end in start..=8 {
            for inserted in 0..=4 {
                let mut marks = Marks::default();
                marks.checked(Span::new(0, 8), &[SPELLING, 1, 6, 0, GRAMMAR, 3, 2, 0]);
                let mut expected = vec![0, SPELLING, SPELLING, GRAMMAR, GRAMMAR, SPELLING, SPELLING, 0];
                expected.splice(start..end, std::iter::repeat_n(0, inserted));
                let old = Span::new(start as isize, (end - start) as isize);
                marks.replace(old, inserted as isize - old.length, 0);
                let actual: Vec<_> = (0..expected.len()).map(|at| marks.at(at as isize).unwrap_or_default().1).collect();
                assert_eq!(actual, expected, "{start}..{end} replaced with {inserted}");
                let runs = expected.chunk_by(|a, b| a == b).filter(|run| run[0] != 0).count();
                assert_eq!(marks.runs().len(), runs);
            }
        }
    }
}

#[test]
fn flags_join_split_and_clear() {
    let mut marks = Marks::default();
    marks.checked(Span::new(0, 8), &[SPELLING, 0, 2, 0, GRAMMAR, 4, 2, 0, SPELLING, 2, 2, 0]);
    assert_eq!(marks.runs(), &[(Span::new(0, 4), SPELLING), (Span::new(4, 2), GRAMMAR)]);
    assert_eq!(marks.at(5).unwrap().1, GRAMMAR);
    marks.checked(Span::new(1, 4), &[]);
    assert_eq!(marks.runs(), &[(Span::new(0, 1), SPELLING), (Span::new(5, 1), GRAMMAR)]);
}

#[test]
fn misspelling_at_or_before_the_caret() {
    let mut marks = Marks::default();
    let word = Span::new(4, 3);
    assert_eq!(marks.misspelling(0), None);
    marks.checked(word, &[SPELLING, 4, 3, 0]);
    for index in -1..=12 {
        assert_eq!(marks.misspelling(index), (4..=7).contains(&index).then_some(word));
    }
    marks.checked(word, &[GRAMMAR, 4, 3, 0]);
    assert_eq!(marks.misspelling(5), None);
}

#[test]
fn growing_a_composition_keeps_later_paragraphs_in_the_pending_check() {
    let mut session = Session::default();
    let original = units("a字\ntypo");
    session.record(Span::new(0, original), 0, original);
    assert_eq!(session.take_pending(true), None);
    let draft = units("文字入力の候補😀");
    let length = original + draft - 1;
    session.record(Span::new(1, draft), draft - 1, length);
    assert_eq!(session.take_pending(true), None);
    session.record(Span::new(2, 2), 2, length + 2);
    assert_eq!(session.take_pending(false), Some(Span::new(0, length + 2)));
    assert_eq!(session.take_pending(false), None);
    let part = Span::new(4, 8);
    assert_eq!(record_edit(Some(part), Span::new(7, 3), 2, 40), Span::new(4, 10));
    assert_eq!(record_edit(Some(part), Span::new(7, 3), 0, 40), part);
    assert_eq!(record_edit(Some(part), Span::new(14, 3), 2, 40), Span::new(4, 13));
}

#[test]
fn session_defers_pending_while_composing_and_rechecks_skipped_when_caret_leaves() {
    let mut session = Session::default();
    session.record(Span::new(10, 3), 3, 20);
    assert_eq!(session.pending, Some(Span::new(10, 3)));
    session.record(Span::new(2, 4), 2, 22);
    assert_eq!(session.pending, Some(Span::new(2, 13)));
    session.record(Span::new(0, 1), -10, 12);
    assert_eq!(session.pending, Some(Span::new(0, 12)));
    assert_eq!(session.take_pending(true), None);
    assert_eq!(session.pending, Some(Span::new(0, 12)));
    assert_eq!(session.take_pending(false), Some(Span::new(0, 12)));
    assert_eq!(session.pending, None);
    session.skipped = Some(Span::new(5, 5));
    assert_eq!(session.take_skipped(Span::new(5, 0)), None);
    assert_eq!(session.take_skipped(Span::new(10, 0)), None);
    assert_eq!(session.skipped, Some(Span::new(5, 5)));
    assert_eq!(session.take_skipped(Span::new(6, 2)), Some(Span::new(5, 5)));
    assert_eq!(session.skipped, None);
    session.skipped = Some(Span::new(3, 4));
    assert_eq!(session.take_skipped(Span::new(8, 0)), Some(Span::new(3, 4)));
    session.skipped = Some(Span::new(3, 4));
    session.record(Span::new(1, 1), 1, 11);
    session.reset();
    assert_eq!((session.pending, session.skipped), (None, None));
}
