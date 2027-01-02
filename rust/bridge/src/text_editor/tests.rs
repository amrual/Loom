use super::*;
use crate::{DONE, REFUSED, find, free};

mod buttons;

#[derive(Default)]
struct Packet(Output);

impl Packet {
    fn counts(mut self, counts: &[usize]) -> Self {
        for &count in counts {
            self.0.count(count);
        }
        self
    }

    fn numbers(mut self, numbers: &[f64]) -> Self {
        for &number in numbers {
            self.0.number(number);
        }
        self
    }

    fn flags(mut self, flags: &[bool]) -> Self {
        for &flag in flags {
            self.0.flag(flag);
        }
        self
    }

    fn text(mut self, text: &str) -> Self {
        self.0.count(text.len());
        self.0.0.extend(text.as_bytes());
        self
    }
}

const FONT: [f64; 7] = [10. / 0.62, 400., 15., -5., 0., -2., 1.];

const PLAIN: Words = Words::Dictionary(|_| Vec::new());

fn state(range: Range<usize>, text: &str, width: f64) -> Packet {
    let length = text.encode_utf16().count();
    let runs = if length == 0 { vec![] } else { vec![length] };
    state_runs(range, text, width, &runs)
}

fn state_runs(range: Range<usize>, text: &str, width: f64, runs: &[usize]) -> Packet {
    let units: Vec<_> = text.encode_utf16().collect();
    let mut packet =
        Packet::default()
            .flags(&[false])
            .counts(&[range.start, range.end, units.len()]);
    for unit in &units {
        packet.0.0.extend(unit.to_le_bytes());
    }
    packet.0.0.push(1);
    let mut packet = packet.text("").text("").text("").numbers(&FONT[..2]);
    packet = packet.counts(&[0]).flags(&[true]).numbers(&FONT[2..]);
    packet.0.0.push(2);
    packet = packet.counts(&[runs.first().copied().unwrap_or(0), 0]).numbers(&[0.]).flags(&[false; 6]).numbers(&[0.; 9]).flags(&[false]);
    for &length in runs.iter().skip(1) {
        packet.0.0.push(3);
        packet = packet.counts(&[length, 0]);
    }
    packet.0.0.push(0);
    packet.numbers(&[width, 0.]).flags(&[false]).counts(&[0]).flags(&[false])
}

fn typed(packet: Packet) -> Vec<u8> {
    packet.counts(&[0]).numbers(&[1.]).flags(&[false, false]).counts(&[0]).0.0
}

pub(crate) fn opened(text: &str, width: f64) -> u64 {
    let id = open(0, &[]).id;
    read(lay(id, &typed(state(0..0, text, width))));
    id
}

fn read(answer: LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!(answer.state, DONE);
    let bytes = find::<Vec<u8>>(answer.id).unwrap().to_vec();
    assert!(free(answer.id));
    bytes
}

fn text(id: u64) -> String {
    with(id, |kept: &Kept| {
        let editor = kept.0.lock().unwrap();
        editor.layout.text().string(0..editor.layout.text().len())
    })
    .unwrap()
}

fn speller() -> u64 {
    let id = crate::spelling::given(b"SET UTF-8\n", b"3\nhi\nthe\nworld\n").id;
    let letters: Vec<u16> = "the".encode_utf16().collect();
    find::<loom_spelling::Speller>(id).unwrap().settled(&letters, &loom_spelling::Turn::whole(&letters));
    id
}

fn stands(id: u64, token: u64, caret: usize, range: std::ops::Range<usize>) -> bool {
    loop {
        let bytes = read(correction(id, token, 0, caret, range.clone()));
        match u32::from_le_bytes(bytes[..4].try_into().unwrap()) {
            0 => std::thread::yield_now(),
            state => return state == 1,
        }
    }
}

#[test]
fn pending_corrections_and_marks_follow_the_live_editor() {
    let speller = speller();
    let id = opened("🦆\nteh, ", 100.);
    let first = completed(id, 8, true, speller);
    assert_eq!((first.start, first.length), (3, 3));
    assert_eq!(completed(id, 8, true, 0).token.id, 0);
    edit(id, |editor| editor.marks.checked(Span::new(0, 8), &[1, 3, 3, 0]));
    let live = open(id, &[]).id;
    read(lay(live, &typed(state(0..0, "🦆\nteh, wo", 100.))));
    assert_eq!(mark(live, 6).spelling, Span::new(3, 3));
    assert_eq!(mark(id, 6).spelling, Span::default());
    let waiting = completed(live, 10, false, speller);
    assert_eq!((waiting.start, waiting.length), (3, 3));
    assert!(stands(live, waiting.token.id, 10, 3..6));
    assert_eq!(completed(live, 10, false, speller).token.id, 0);
    assert!(!stands(live, waiting.token.id, 6, 3..6));
    read(lay(live, &typed(state(6..7, "!", 100.))));
    assert!(!stands(live, waiting.token.id, 10, 3..6));
    read(lay(live, &typed(state(6..7, ",", 100.))));
    assert!(stands(live, first.token.id, 10, 3..6));
    corrected(live, first.token.id, 3..6);
    assert_eq!(completed(live, 8, true, speller).token.id, 0);
    edit(live, |editor| editor.corrections.forget_places());
    assert_eq!(completed(live, 8, true, speller).token.id, 0);
    for handle in [first.token.id, waiting.token.id, live, id, speller] { assert!(free(handle)) }
}

#[test]
fn a_late_correction_requires_the_same_utf16_context_through_the_space() {
    let speller = speller();
    let id = opened("Hi. Wrold,  ", 100.);
    let place = completed(id, 11, true, speller);
    assert_eq!((place.start, place.length), (4, 5));
    assert_eq!(completed(id, 12, true, speller).token.id, 0);
    assert!(!stands(id, place.token.id, 10, 4..9));
    assert!(stands(id, place.token.id, 12, 4..9));
    for (range, replacement) in [(2..3, ","), (2..3, "."), (10..11, "\t")] {
        read(lay(id, &typed(state(range, replacement, 100.))));
        assert_eq!(stands(id, place.token.id, 12, 4..9), replacement == ".");
    }
    assert!(free(place.token.id) && free(id));
    let id = opened(&("x".repeat(605) + " teh "), 100.);
    let place = completed(id, 610, true, speller);
    assert_eq!((place.start, place.length), (606, 3));
    for (at, still) in [(0, true), (9, true), (10, false)] {
        read(lay(id, &typed(state(at..at + 1, "z", 100.))));
        assert_eq!(stands(id, place.token.id, 610, 606..609), still);
    }
    assert!(free(place.token.id) && free(id) && free(speller));
}

#[test]
fn the_words_of_a_checked_part_are_rows_at_their_places_in_the_text() {
    let speller = speller();
    let id = opened("the\nwrold the wrold", 200.);
    let (mut rows, pending) = checked(id, speller, Span::new(4, 15), None).unwrap();
    assert!(!pending);
    assert_eq!(rows, [1, 0, 4, 5, 1, 0, 14, 5]);
    assert_eq!(text_checking::classify(&mut rows, None, 19).0, 2);
    assert_eq!(rows, [1, 4, 5, 0, 1, 14, 5, 0]);
    let (mut rows, _) = checked(id, speller, Span::new(4, 15), Some(19)).unwrap();
    assert_eq!(text_checking::classify(&mut rows, Some(19), 19), (1, Some(Span::new(14, 5))));
    assert!(checked(id, 0, Span::new(0, 3), None).is_none());
    assert_eq!(checked(id, speller, Span::default(), None), Some((vec![], false)));
    let loading = crate::spelling::given(b"SET UTF-8\n", b"1\nthe\n").id;
    let turn = |letters| loom_spelling::Turn::whole(letters);
    let letters: Vec<u16> = "wrold".encode_utf16().collect();
    find::<loom_spelling::Speller>(loading).unwrap().check(&letters, &turn(&letters));
    assert_eq!(checked(id, loading, Span::default(), None), Some((vec![], true)));
    find::<loom_spelling::Speller>(loading).unwrap().run();
    assert_eq!(checked(id, loading, Span::default(), None), Some((vec![], false)));
    assert!(free(loading));
    assert!(free(id) && free(speller));
}

#[test]
fn a_change_answers_with_the_places_of_the_text() {
    let id = opened("abcdef\n", 40.);
    let bytes = read(lay(id, &typed(state(1..3, "X", 40.))));
    assert_eq!(text(id), "aXdef\n");
    let mut answer = Input(&bytes);
    let used = answer.some(Input::frame).unwrap().unwrap();
    assert_eq!((used.x, used.y, used.width, used.height), (0., 0., 40., 60.));
    let empty = answer.frame().unwrap();
    assert_eq!((empty.y, empty.height), (40., 20.));
    assert_eq!(answer.number(), Some(20.));
    assert_eq!(answer.list(|_| Some(())), Some(vec![]));
    assert_eq!(answer.flag(), Some(false));
    assert_eq!(answer.list(|_| Some(())), Some(vec![]));
    assert_eq!(answer.end(()), Some(()));
}

#[test]
fn a_text_brings_the_rules_of_its_lines() {
    let id = opened("", 40.);
    let mut packet = state(0..0, "ab\ncdefgh\n", 40.);
    packet.0.0.pop();
    packet = packet
        .flags(&[true])
        .numbers(&[0., 0., 0., 0., 5., -5., 3., 4., 10., -10., 0., 0.]);
    let bytes = read(lay(id, &typed(packet.counts(&[1, 3, 10]))));
    let mut answer = Input(&bytes);
    let used = answer.some(Input::frame).unwrap().unwrap();
    assert_eq!(
        (used.x, used.y, used.width, used.height),
        (0., 0., 40., 87.)
    );
    let empty = answer.frame().unwrap();
    assert_eq!((empty.x, empty.y, empty.width), (0., 67., 40.));
    assert_eq!(answer.number(), Some(20.));
    assert_eq!(answer.list(|_| Some(())), Some(vec![]));
    assert_eq!(answer.flag(), Some(false));
    assert_eq!(answer.list(|_| Some(())), Some(vec![]));
    assert_eq!(answer.end(()), Some(()));
    let request = Packet::default().counts(&[0, 10]).flags(&[false]);
    let bytes = read(frames(id, &request.0.0));
    let mut answer = Input(&bytes);
    (
        answer.frame().unwrap(),
        answer.flag().unwrap(),
        answer.frame().unwrap(),
    );
    let lines = answer.list(|answer| {
        let (row, rect) = (answer.range()?, answer.frame()?);
        (
            answer.frame()?,
            answer.number()?,
            answer.range()?,
            answer.point()?,
        );
        answer.list(Input::range)?;
        Some((row, [rect.x, rect.y, rect.width, rect.height]))
    });
    assert_eq!(
        lines.unwrap(),
        [
            (0..3, [0., 0., 40., 20.]),
            (3..6, [5., 20., 35., 23.]),
            (6..10, [10., 43., 30., 24.])
        ]
    );
    answer.list(Input::frame).unwrap();
    assert_eq!(answer.end(()), Some(()));
    let picture = request.numbers(&[0., 0., 40., 87., 2.]).flags(&[false]);
    let reply = read(frames(id, &picture.0.0));
    let mut placed = Input(reply.strip_prefix(bytes.as_slice()).unwrap());
    assert_eq!(placed.count(), Some(0));
    let runs = placed.list(|input| Some((input.range()?, input.point()?.x, input.flag()?)));
    assert_eq!(
        runs.unwrap(),
        [(0..2, 0., false), (3..6, 5., false), (6..9, 10., false)]
    );
    assert_eq!(placed.count(), Some(0));
    assert_eq!(placed.end(()), Some(()));
}

#[test]
fn a_broken_packet_changes_nothing() {
    let id = opened("abc", 40.);
    let whole = typed(state(0..3, "x", 40.));
    for end in 0..whole.len() {
        assert_eq!(lay(id, &whole[..end]).state, REFUSED, "{end}");
    }
    assert_eq!(lay(id, &[&whole[..], &[0]].concat()).state, REFUSED);
    let mut bad_record = whole.clone();
    bad_record[15] = 4;
    assert_eq!(lay(id, &bad_record).state, REFUSED);
    bad_record[15] = 2;
    assert_eq!(lay(id, &bad_record).state, REFUSED);
    assert_eq!(lay(id, &typed(state(0..4, "x", 40.))).state, REFUSED);
    assert_eq!(lay(id, &typed(state(0..3, "x", f64::NAN))).state, REFUSED);
    assert_eq!(text(id), "abc");
    assert_eq!(lay(0, &whole).state, REFUSED);
    read(lay(id, &whole));
    assert_eq!(text(id), "x");
}

#[test]
fn portable_word_deletion_stops_at_a_break_and_textkit_supplies_its_own_edges() {
    let id = opened("one\r\ntwo", 200.);
    let ask = |at, name, words| {
        let pose = Pose { anchor: at, head: at, ..Default::default() };
        target(id, name, pose, None, false, true, words).map(|p| p.anchor..p.head)
    };
    assert_eq!(ask(5, "deleteWordBackward:", PLAIN), Some(3..5));
    assert_eq!(ask(3, "deleteWordForward:", PLAIN), Some(3..5));
    assert_eq!(ask(5, "deleteWordBackward:", Words::Edges(0..8)), Some(0..5));
    assert_eq!(ask(3, "deleteWordForward:", Words::Edges(0..8)), Some(3..8));
    assert!(free(id));
}

#[test]
fn a_key_moves_the_caret_or_names_what_it_erases() {
    let id = opened("ab cd\nef", 200.);
    let ask = |name: &str, anchor, head, height| {
        target(
            id,
            name,
            Pose {
                anchor,
                head,
                ..Pose::default()
            },
            height,
            false,
            false,
            PLAIN,
        )
    };
    let move_of = |name: &str, anchor, head| {
        ask(name, anchor, head, Some(100.)).map(|p| ((p.anchor, p.head, p.upstream), p.has_goal))
    };
    let deletion_of = |name: &str, anchor, head| {
        ask(name, anchor, head, None).map(|p| p.anchor..p.head)
    };
    assert_eq!(move_of("moveRight:", 1, 1), Some(((2, 2, false), false)));
    assert_eq!(move_of("moveDown:", 1, 1), Some(((7, 7, false), true)));
    assert_eq!(move_of("moveToEndOfLineAndModifySelection:", 1, 1), Some(((1, 5, false), false)));
    assert_eq!(deletion_of("deleteBackward:", 2, 2), Some(1..2));
    assert_eq!(deletion_of("deleteToEndOfLine:", 1, 1), Some(1..5));
    for other in ["deleteBackward:", "insertNewline:"] {
        assert_eq!(move_of(other, 1, 1), None);
    }
    for other in ["moveRight:", "insertNewline:"] {
        assert_eq!(deletion_of(other, 1, 1), None);
    }
    assert_eq!(move_of("moveRight:", 9, 9), None);
    assert_eq!(deletion_of("deleteBackward:", 9, 9), None);
    let down = ask("moveDown:", 1, 1, Some(100.)).unwrap();
    let up = target(id, "moveUp:", down, Some(100.), false, false, PLAIN).unwrap();
    assert_eq!((up.anchor, up.head, up.has_goal), (1, 1, true));
    assert_eq!(target(id, "moveUp:", down, Some(f64::NAN), false, false, PLAIN), None);
    assert_eq!(target(id, "moveUp:", Pose { x: f64::NAN, ..down }, Some(100.), false, false, PLAIN), None);
    assert_eq!(target(id, "deleteWordBackward:", down, None, false, true, Words::Edges(0..9)), None);
}

#[test]
fn a_double_click_takes_a_word_of_its_paragraph() {
    let id = opened("ab cd\n我们周末", 200.);
    let word = |at, words| {
        let pose = Pose {
            anchor: at,
            head: at,
            ..Pose::default()
        };
        target(id, "selectWord:", pose, Some(0.), false, false, words).map(|p| p.anchor..p.head)
    };
    let cut = Words::Dictionary(|text| {
        if text == "我们周末" {
            vec![0, 2, 4]
        } else {
            Vec::new()
        }
    });
    assert_eq!(
        [0, 2, 4].map(|at| word(at, PLAIN)),
        [Some(0..2), Some(2..3), Some(3..5)]
    );
    assert_eq!(
        [6, 7, 9].map(|at| word(at, cut.clone())),
        [Some(6..8), Some(6..8), Some(8..10)]
    );
    assert_eq!(word(7, PLAIN), Some(6..10));
    assert_eq!(word(11, PLAIN), None);
}

#[test]
fn pointer_selects_characters_words_and_paragraphs_on_the_grid() {
    let id = opened("one two\nsix", 200.);
    let (mut anchor, mut head) = (0, 0);
    for (phase, x, y, clicks, shift, expected) in [
        (1, 11., 5., 1, false, Some((1, 0))),
        (2, 59., 5., 1, false, Some((1, 5))),
        (3, 59., 5., 1, false, None),
        (1, 5., 25., 1, true, Some((1, 7))),
        (1, 58., 5., 2, false, Some((4, 3))),
        (2, 11., 5., 2, false, Some((0, 7))),
        (3, 11., 5., 1, false, None),
        (1, 11., 5., 3, false, Some((0, 8))),
    ] {
        let given = hit(id, x, y, Touch::default()).hit;
        let result = hit(id, x, y, Touch { phase, clicks, shift, anchor, head, given, inside: false });
        if let Some((start, length)) = expected {
            assert_eq!(result.selection, Span::new(start, length), "{x}, {y}");
            (anchor, head) = (result.pose.anchor, result.pose.head);
        } else {
            assert_eq!(result.pose.anchor, Pose::default().anchor);
        }
    }
    assert!(free(id));
}

#[test]
fn a_released_press_in_the_selection_places_the_caret() {
    let id = opened("one two", 200.);
    let given = hit(id, 31., 10., Touch::default()).hit;
    let down = hit(id, 31., 10., Touch { phase: 1, clicks: 1, inside: true, head: 7, given, ..Default::default() });
    assert!(down.pending);
    assert_eq!(down.pose.anchor, Pose::default().anchor);
    assert_eq!((down.start, down.length), (0, 7));
    let up = hit(id, 31., 10., Touch { phase: 3, head: 7, ..Default::default() });
    assert_eq!(up.selection, Span::new(3, 0));
    assert!(free(id));
}

#[test]
fn the_drag_starts_after_three_points_and_targets_the_first_caret() {
    for (value, width, end, x, dragged) in [("one two three", 200., 8, 59., "two "), ("one two", 100., 7, 25., "two")] {
        let id = opened(value, width);
        let given = hit(id, 55., 10., Touch::default()).hit;
        let down = hit(id, 55., 10., Touch { phase: 1, clicks: 1, inside: true, anchor: 4, head: end, given, ..Default::default() });
        assert!(down.pending);
        let drag = |x| hit(id, x, 10., Touch { phase: 2, anchor: 4, head: end, ..Default::default() });
        if end == 8 {
            assert!(!drag(57.).drag);
        }
        let moved = drag(x);
        assert!(moved.drag);
        assert_eq!(&text(id)[moved.start..moved.start + moved.length], dragged);
        let at = hit(id, 1., 10., Touch::default()).hit.index;
        assert_eq!(at, 0);
        let bytes = read(frames(id, &Packet::default().counts(&[at, at]).flags(&[false]).0.0));
        let caret = Input(&bytes).frame().unwrap();
        assert_eq!((caret.x, caret.y, caret.width, caret.height), (0., 0., 1., 20.));
        assert!(free(id));
    }
}

#[test]
fn hosted_pointer_selects_the_empty_line_after_a_final_break() {
    for text in ["the\n", "אב\n", "a\n\n", "👍🏽\n"] {
        let id = opened(text, 200.);
        let index = text.encode_utf16().count();
        let given = Hit { index, character: index, ..Default::default() };
        let down = hit(id, 0., 40., Touch { phase: 1, clicks: 3, given, ..Default::default() });
        assert_eq!((down.pose.anchor, down.pose.head), (index, index));
        assert!(free(id));
    }
}

#[test]
fn hosted_pointer_selects_paragraphs_and_accessibility_reads_a_whole_emoji() {
    let id = opened("a👩‍👩‍👧‍👦b\nאב", 200.);
    let given = Hit { index: 2, character: 2, ..Default::default() };
    let at = hit(id, 0., 0., Touch { phase: 4, given, ..Default::default() });
    assert_eq!((at.start, at.length), (1, 11));
    let down = hit(id, 0., 0., Touch { phase: 1, clicks: 3, given, ..Default::default() });
    assert_eq!((down.pose.anchor, down.pose.head), (0, 14));
    let given = Hit { index: 15, character: 15, ..Default::default() };
    let drag = hit(id, 1., 20., Touch { phase: 2, given, ..Default::default() });
    assert_eq!((drag.pose.anchor, drag.pose.head), (0, 16));
    assert!(free(id));
}

#[test]
fn a_point_and_a_range_have_places() {
    let id = opened("abcdefgh\nab", 40.);
    assert_eq!(hit(0, 27., 25., Touch::default()).hit, Hit::default());
    assert_eq!(hit(id, f64::NAN, 25., Touch::default()).hit, Hit::default());
    assert_eq!(hit(id, 27., f64::INFINITY, Touch::default()).hit, Hit::default());
    assert_eq!(hit(id, 27., 25., Touch::default()).hit, Hit { index: 7, character: 6, letter: 6, nearest: 7, upstream: false });
    let bytes = read(frames(id, &Packet::default().counts(&[2, 10]).flags(&[false]).0.0));
    let mut answer = Input(&bytes);
    let caret = answer.frame().unwrap();
    assert_eq!((caret.x, caret.y, caret.width, caret.height), (20., 0., 1., 20.));
    assert_eq!(answer.flag(), Some(false));
    assert_eq!(answer.frame().unwrap().width, 0.);
    let lines = answer.list(|answer| {
        let row = answer.range()?;
        (answer.frame()?, answer.frame()?);
        assert_eq!(answer.number()? % 20., 15.);
        let part = answer.range()?;
        let place = (answer.number()?, answer.number()?);
        answer.list(Input::range)?;
        Some((row, part, place))
    });
    assert_eq!(
        lines.unwrap(),
        [(0..4, 2..4, (20., 20.)), (4..9, 4..9, (0., 40.)), (9..11, 9..10, (0., 10.))]
    );
    let bands = answer.list(Input::frame).unwrap();
    let bands: Vec<_> = bands.iter().map(|band| (band.x, band.y, band.width)).collect();
    assert_eq!(bands, [(20., 0., 20.), (0., 20., 40.), (0., 40., 10.)]);
    assert_eq!(answer.end(()), Some(()));
    assert_eq!(frames(id, &Packet::default().counts(&[2, 12]).flags(&[false]).0.0).state, REFUSED);
}

#[test]
fn lines_given_by_the_mac_are_used_as_they_are() {
    let id = open(0, &[]).id;
    let mut packet = state(0..0, "ab\u{5d0}\n", 90.).counts(&[0]).numbers(&[1.]);
    packet = packet.flags(&[true]).numbers(&[17., 18.]).flags(&[true]);
    packet = packet.flags(&[true]).counts(&[0, 4]);
    packet = packet.numbers(&[0., 0., 90., 21., 5., 0., 33., 21., 16.]);
    for (at, left, right) in [(0, 5., 12.), (1, 12., 20.), (2, 20., 33.), (3, 33., 90.)] {
        packet = packet.flags(&[true]).counts(&[at, at + 1]).numbers(&[left, right]);
    }
    packet = packet.flags(&[false, true]).counts(&[4]).numbers(&[0., 7., 28., 15.]);
    packet = packet.counts(&[1, 2, 3]).flags(&[true, false]);
    packet = packet.numbers(&[0., 0., 33., 36.]).numbers(&[0., 21., 90., 15.]);
    let bytes = read(lay(id, &packet.counts(&[0]).0.0));
    let mut answer = Input(&bytes);
    assert_eq!(answer.some(Input::frame).unwrap().unwrap().height, 36.);
    assert_eq!(answer.frame().unwrap().y, 21.);
    assert_eq!(answer.number(), Some(17.));
    let caret = |at: usize| {
        let bytes = read(frames(id, &Packet::default().counts(&[at, at]).flags(&[false]).0.0));
        let frame = Input(&bytes).frame().unwrap();
        (frame.x, frame.y, frame.height)
    };
    assert_eq!([caret(1), caret(2), caret(3)], [(12., 0., 21.), (33., 0., 21.), (20., 0., 21.)]);
    assert_eq!(caret(4), (0., 21., 17.));
    assert_eq!(hit(id, 22., 3., Touch::default()).hit.index, 3);
}

#[test]
fn native_glyphs_can_cover_units_past_the_line_fragment() {
    for (start, end, glyph, limit) in [(83, 85, 83, 90), (163, 180, 176, 182)] {
        let packet = Packet::default().counts(&[start, end]).numbers(&[0., 112., 90., 16., 0., 112., 33., 16., 12.])
            .flags(&[true]).counts(&[glyph, limit]).numbers(&[0., 16.]).flags(&[false, false]);
        let line = Input(&packet.0.0).line().unwrap();
        assert_eq!(line.range, start..end);
        assert_eq!(line.cells[0].range(), glyph..limit);
        assert_eq!(line.rect.height, 16.);
    }
}

#[test]
fn native_glyphs_merge_before_direction_and_visual_order() {
    let mut packet = Packet::default().counts(&[4, 9]).numbers(&[0., 0., 90., 21., 5., 0., 33., 21., 16.]);
    for (start, end, left, right) in [(4, 5, 5., 12.), (5, 7, 24., 30.), (6, 8, 21., 33.), (8, 9, 12., 21.)] {
        packet = packet.flags(&[true]).counts(&[start, end]).numbers(&[left, right]);
    }
    packet = packet.flags(&[false, true]).counts(&[6]).numbers(&[0., 28., 28., 16., 16., 7.]);
    packet = packet.counts(&[2, 0, 1]).flags(&[false]).counts(&[1, 5]).flags(&[true]);
    let line = Input(&packet.0.0).line().unwrap();
    assert_eq!(line.turned, [5..9]);
    assert_eq!(line.carets[5], (9, 12.));
    assert_eq!(line.cells.len(), 3);
    assert!(!line.cells[0].rtl);
    assert_eq!(line.cells[1].start, 8);
    let merged = line.cells[2];
    assert_eq!((merged.range(), merged.min, merged.max, merged.rtl), (5..8, 21., 33., true));
    packet.0.0.pop();
    assert!(Input(&packet.0.0).line().is_none());
}

#[test]
fn typing_request_checks_the_paragraph_up_to_the_caret() {
    let text = "one two\nthree 👍 four\n";
    let id = opened(text, 200.);
    assert_eq!(typed_range(id, 0), Span::default());
    assert_eq!(typed_range(id, 3), Span::new(0, 3));
    assert_eq!(typed_range(id, 8), Span::new(0, 8));
    assert_eq!(typed_range(id, 16), Span::new(8, 8));
    assert_eq!(typed_range(id, text.encode_utf16().count()), Span::new(8, text.encode_utf16().count() as isize - 8));
    assert!(free(id));
    let empty = opened("", 200.);
    assert_eq!(typed_range(empty, 0), Span::default());
    assert!(free(empty));
}

#[test]
fn underlines_and_inks_follow_edits_and_snapshots_in_the_editor() {
    let id = opened("abcdef", 200.);
    let mut marks = state(0..0, "", 200.).counts(&[0]).numbers(&[1.]).flags(&[false, false]).counts(&[3]);
    marks.0.0.push(1);
    marks = marks.counts(&[1, 5]);
    marks.0.0.push(2);
    marks = marks.counts(&[2, 3]);
    marks.0.0.push(3);
    marks = marks.counts(&[0, 6]).flags(&[true]).numbers(&[1., 0., 0., 1.]);
    let bytes = read(lay(id, &marks.0.0));
    let mut answer = Input(&bytes);
    answer.some(Input::frame).unwrap();
    answer.frame().unwrap();
    answer.number().unwrap();
    answer.list(|_| Some(())).unwrap();
    assert_eq!(answer.flag(), Some(true));
    let underlines = answer.list(|input| Some((input.range()?, input.flag()?))).unwrap();
    assert_eq!(underlines, [(1..2, false), (2..3, true), (3..5, false)]);
    let live = open(id, &[]).id;
    let mut shifted = state(0..0, "abXYef", 200.).counts(&[0]).numbers(&[1.]).flags(&[false, false]).counts(&[2]);
    shifted.0.0.push(4);
    shifted = shifted.counts(&[2, 4, 2]);
    shifted.0.0.push(3);
    shifted = shifted.counts(&[0, 2]).flags(&[false]);
    read(lay(live, &shifted.0.0));
    assert_eq!(edit(id, |e| e.underlines.runs().to_vec()), [(1..2, Underline::Marked), (2..3, Underline::Clause), (3..5, Underline::Marked)]);
    assert_eq!(edit(live, |e| e.underlines.runs().to_vec()), [(1..2, Underline::Marked), (4..5, Underline::Marked)]);
    assert_eq!(edit(id, |e| e.inks.runs().to_vec()), [(0..6, [1., 0., 0., 1.])]);
    assert_eq!(edit(live, |e| e.inks.runs().to_vec()), [(4..6, [1., 0., 0., 1.])]);
    assert_eq!(edit(live, |e| e.shown_marks(Some(1..5))), (vec![(1..2, Underline::Marked), (4..5, Underline::Marked)], vec![(0..1, [0., 0., 0., 0.]), (4..5, [1., 0., 0., 1.]), (5..6, [0., 0., 0., 0.])]));
    assert!(free(live) && free(id));
}

fn with_numbers(range: Range<usize>, value: &str, first: bool, tag: u8) -> Vec<u8> {
    let mut packet = Packet(Output(typed(state(range, value, 160.))));
    packet.0.0[0] = tag;
    if tag == 1 || tag == 2 {
        packet.0.flag(first);
        if first {
            packet = packet.counts(&[1; 5]).counts(&[2]);
            for (id, link, fields) in [(1, 0, 15), (0, 7, 4)] {
                packet = packet
                    .counts(&[id])
                    .flags(&[false, true])
                    .counts(&[link, id, 1, 0]);
                packet.0.0.push(fields);
            }
        } else {
            packet.0.count(0);
        }
        packet.0.flag(false);
    }
    packet.0.0
}

fn released(id: u64, packet: &[u8]) -> Vec<u32> {
    let bytes = read(lay(id, packet));
    let mut output = Input(&bytes);
    output.some(Input::frame).unwrap();
    output.frame().unwrap();
    output.number().unwrap();
    assert_eq!(output.count(), Some(0));
    assert_eq!(output.flag(), Some(false));
    assert_eq!(output.count(), Some(0));
    let numbers = output.list(Input::id).unwrap();
    output.end(numbers).unwrap()
}

#[test]
fn the_layout_packet_returns_an_empty_list_then_frees_the_lost_redo_branch() {
    let id = open(0, &[]).id;
    assert!(released(id, &with_numbers(0..0, "a🦆", true, 1)).is_empty());
    assert!(released(id, &with_numbers(0..3, "", false, 2)).is_empty());
    assert!(released(id, &with_numbers(0..0, "", false, 3)).is_empty());
    assert_eq!(text(id), "a🦆");
    assert_eq!(edit(id, |editor| editor.layout.text().number(2)), Some(0));
    assert!(released(id, &with_numbers(0..0, "", false, 4)).is_empty());
    assert_eq!(text(id), "");
    assert_eq!(released(id, &with_numbers(0..0, "", false, 1)), [0]);
    assert!(free(id));
}

#[test]
fn numbered_packets_reject_unknown_steps_missing_references_and_trailing_bytes() {
    let id = open(0, &[]).id;
    let valid = with_numbers(0..0, "abc", true, 1);
    for end in 0..valid.len() {
        assert_eq!(lay(id, &valid[..end]).state, REFUSED);
    }
    for bad in [
        with_numbers(0..0, "", false, 9),
        with_numbers(1..1, "abc", false, 2),
        [valid.as_slice(), &[1]].concat(),
    ] {
        assert_eq!(lay(id, &bad).state, REFUSED);
    }
    assert_eq!(text(id), "");
    assert!(released(id, &valid).is_empty());
    assert_eq!(lay(id, &valid).state, REFUSED);
    assert_eq!(text(id), "abc");
    assert!(free(id));
}

#[test]
fn labels_keep_their_numbers_across_width_changes_and_partial_replacement() {
    let id = open(0, &[]).id;
    let label = |range, value: &str, width| {
        let mut bytes = typed(state(range, value, width));
        bytes[0] = 5;
        read(lay(id, &bytes))
    };
    label(0..0, "ab", 200.);
    let before = edit(id, |editor| editor.layout.text().number(1)).unwrap();
    label(0..0, "", 100.);
    assert_eq!(
        edit(id, |editor| editor.layout.text().number(1)),
        Some(before)
    );
    label(0..1, "c", 100.);
    assert_eq!(text(id), "cb");
    assert_eq!(
        edit(id, |editor| editor.layout.text().number(1)),
        Some(before)
    );
    assert!(free(id));
}

#[test]
fn size_family_weight_and_italic_can_be_omitted_independently() {
    let style = Arc::new(Style {
        font: Arc::new(Font {
            family: "Serif".into(),
            size: 24.,
            weight: 500.,
            flags: 1,
            ..Font::default()
        }),
        ..Style::default()
    });
    for fields in 0..16 {
        let partial = look(style.clone(), fields);
        assert_eq!(partial.size, (fields & 1 != 0).then_some(24.));
        assert_eq!(
            partial.family.as_deref(),
            (fields & 2 != 0).then_some("Serif")
        );
        assert_eq!(partial.weight, (fields & 4 != 0).then_some(500.));
        assert_eq!(partial.italic, (fields & 8 != 0).then_some(true));
    }
}

#[test]
fn an_unregistered_target_cannot_change_the_text_or_reserve_its_number() {
    let id = open(0, &[]).id;
    let valid = with_numbers(0..0, "abc", true, 1);
    let mut invalid = valid.clone();
    let next = invalid.len() - 14;
    invalid[next..next + 4].copy_from_slice(&12u32.to_le_bytes());
    assert_eq!(lay(id, &invalid).state, REFUSED);
    assert_eq!(text(id), "");
    assert!(released(id, &valid).is_empty());
    assert_eq!(text(id), "abc");
    assert!(free(id));
}

#[test]
fn a_label_can_reuse_one_style_in_separate_runs() {
    let id = open(0, &[]).id;
    let mut packet = typed(state_runs(0..0, "a🦆b", 200., &[1, 2, 1]));
    packet[0] = 5;
    assert!(released(id, &packet).is_empty());
    edit(id, |editor| {
        let text = editor.layout.text();
        assert_eq!(text.string(0..4), "a🦆b");
        assert_eq!(text.number(0), text.number(3));
        assert_eq!(text.numbers(0..4).count(), 1);
    });
    assert!(free(id));
}

#[test]
fn measuring_again_keeps_explicit_typing_and_undo() {
    let id = open(0, &[]).id;
    assert!(released(id, &with_numbers(0..0, "a", true, 1)).is_empty());
    let mut edit_packet = with_numbers(1..1, "b", false, 2);
    *edit_packet.last_mut().unwrap() = 1;
    edit_packet.extend(0u32.to_le_bytes());
    assert!(released(id, &edit_packet).is_empty());
    let mut measure = typed(state(0..0, "", 70.));
    measure[0] = 5;
    read(lay(id, &measure));
    assert_eq!(edit(id, |e| e.layout.typing_number()), Some(0));
    assert!(released(id, &with_numbers(0..0, "", false, 3)).is_empty());
    assert_eq!(text(id), "a");
    assert_eq!(edit(id, |e| e.layout.typing_number()), Some(1));
    assert!(free(id));
}

#[test]
fn an_empty_language_label_uses_the_plain_line_height_until_given_a_number() {
    let height = |tag| {
        let mut bytes = typed(state(0..0, "", 160.));
        bytes[0] = tag;
        if tag == 1 {
            bytes.extend([0; 6]);
        }
        let mut state = State::read(&mut Input(&bytes)).unwrap();
        let plain = Arc::make_mut(&mut state.settings.plain);
        plain.size = 12.;
        plain.ascender = 10.;
        plain.descender = -2.;
        let mut editor = Editor::new(Layout::new(Settings::default()));
        state.apply(&mut editor).unwrap();
        editor.layout.last_empty_line().height
    };
    let original = height(0);
    assert!(original > 0.);
    assert_eq!(height(5), original);
    assert_eq!(height(1), original);
}

#[test]
fn disjoint_ime_commit_preserves_whole_surrogate_pairs() {
    let id = opened("", 80.);
    let mut packet = Output(vec![7]);
    for text in ["a😀b", "a🙂b"] {
        packet.count(text.encode_utf16().count());
        for unit in text.encode_utf16() {
            packet.0.extend(unit.to_le_bytes());
        }
    }
    let reply = read(lay(id, &packet.0));
    let mut ranges = Input(&reply);
    assert_eq!(ranges.range(), Some(1..3));
    assert_eq!(ranges.range(), Some(1..3));
    assert_eq!(ranges.end(()), Some(()));
    assert!(free(id));
}
