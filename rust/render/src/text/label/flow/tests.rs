use super::*;
use crate::text::label::walk::{self, Lines, Room, balanced};
use crate::text::label::{Clusters, Label, Letter, Line, Look, Mark, Missing, Source, Span};
use crate::text::line_fit::Reading;
use crate::text::stack::Stack;
use std::{cell::Cell, sync::OnceLock};

pub(in crate::text::label) fn held(text: &str) -> Label {
    let units: Vec<u16> = text.encode_utf16().collect();
    let letters: Vec<_> = (0..units.len() as isize)
        .map(|location| Letter { location, length: 1, advance: 10., color: false })
        .collect();
    let breaks: Vec<isize> = (1..=units.len() as isize)
        .filter(|&end| {
            matches!(units[end as usize - 1], 0x20 | 0x0a) || end as usize == units.len()
        })
        .collect();
    let mut readings: Vec<Reading> = Vec::new();
    for (at, letter) in text.chars().enumerate() {
        let level = isize::from(letter.is_ascii_uppercase());
        match readings.last_mut() {
            Some(last) if last.level == level => last.end = at as isize + 1,
            _ => readings.push(Reading { end: at as isize + 1, level, paragraph: 0 }),
        }
    }
    if readings.iter().all(|reading| reading.level == 0) {
        readings.clear();
    }
    let looks = [Look { ascent: 8., descent: 2., ..Look::default() }];
    let source = Source {
        units: &units,
        spans: &[Span { end: units.len() as isize, style: 0 }],
        looks: &looks,
        fonts: Vec::new(),
        breaks: None,
        readings: &readings,
    };
    Label::unshaped(source)
        .finished(&letters, &units, Some(&breaks))
        .unwrap()
}

type Marker = fn(isize, bool) -> Result<Mark<'static>, Missing>;

fn ellipsis(_: isize, _: bool) -> Result<Mark<'static>, Missing> {
    static LINE: OnceLock<Line> = OnceLock::new();
    let line = LINE.get_or_init(|| held("…").line(0, 1, true).unwrap());
    Ok(Mark { line, looks: &[] })
}

pub(in crate::text::label) fn with(
    text: &str,
    run: impl Fn(&mut Clusters<'_, 'static, Marker>) -> Result<(), Missing>,
) {
    let label = held(text);
    let mut mark: Marker = ellipsis;
    loop {
        let mut source = Clusters { label: &label, mark: &mut mark, held: None, draws: true };
        match run(&mut source) {
            Ok(()) => return,
            Err(Missing::Letters(wanted)) => {
                let letters: Vec<_> = (wanted.start..wanted.start + wanted.length)
                    .map(|location| Letter { location, length: 1, advance: 10., color: false })
                    .collect();
                label.supply(wanted, &letters);
            }
            Err(missing) => panic!("{missing:?}"),
        }
    }
}

fn shown<S: LineSource>(source: &S, lines: &[S::Line]) -> Vec<(isize, isize, f64)> {
    lines
        .iter()
        .map(|line| {
            let measure = source.measure(line);
            (measure.start, measure.length, measure.ink())
        })
        .collect()
}

fn options(length: isize, limit: isize, width: f64, quote: bool) -> Options {
    Options { length, limit, width, line_height: 20., spacing: 2., quote, ..Options::default() }
}

fn room(width: f64, truncation: u8) -> Room {
    Room {
        width,
        truncation,
        hard_breaks: true,
        cuts_only_when_text_remains: true,
        ..Room::default()
    }
}

fn wrapped<S: LineSource>(
    source: &mut S,
    room: Room,
    limit: isize,
) -> Result<Lines<S::Line>, S::Stop> {
    let mut laid = Lines::default();
    let stacking = Stack { limit, mode: 0 }.stacking(0, 17., 2., 0.);
    assert!(walk::stack(source, stacking, room, &mut laid)?);
    Ok(laid)
}

fn flowed<S: LineSource>(
    source: &mut S,
    options: &Options,
    blocks: &[Block],
    reserve: f64,
) -> Result<Flowed<S::Line>, S::Stop> {
    let mut laid = Flowed::new(options, blocks);
    flow(source, options, blocks, reserve, 0, &mut laid)?;
    Ok(laid)
}

fn lines<L: Clone>(laid: &Flowed<L>) -> Vec<L> {
    laid.rows.iter().map(|row| row.line.clone()).collect()
}

#[test]
fn a_wrap_takes_whole_words_and_cuts_only_its_last_allowed_line() {
    with("aaa bbb ccc ddd", |source| {
        let all = wrapped(source, room(35., 0), 0)?;
        assert_eq!(
            shown(source, &all.lines),
            [(0, 4, 30.), (4, 4, 30.), (8, 4, 30.), (12, 3, 30.)]
        );
        assert!(!all.truncated && all.source.is_none());
        let cut = wrapped(source, room(35., 0), 2)?;
        assert_eq!(shown(source, &cut.lines), [(0, 4, 30.), (4, 11, 30.)]);
        assert!(cut.truncated);
        assert_eq!(shown(source, cut.source.as_slice()), [(4, 11, 110.)]);
        let clipped = wrapped(source, room(35., walk::CLIP), 2)?;
        assert_eq!(shown(source, &clipped.lines), [(0, 4, 30.), (4, 4, 30.)]);
        assert!(clipped.truncated && clipped.source.is_none());
        let whole = wrapped(source, room(35., walk::CLIP), 4)?;
        assert!(!whole.truncated && whole.lines.len() == 4);
        Ok(())
    });
}

#[test]
fn a_wide_letter_that_ends_the_text_is_cut_unless_only_remaining_text_is_cut() {
    with("w", |source| {
        let kept = wrapped(source, room(5., 0), 1)?;
        assert_eq!(shown(source, &kept.lines), [(0, 1, 10.)]);
        assert!(!kept.truncated && !kept.lines[0].row.cut);
        let label = Room { cuts_only_when_text_remains: false, ..room(12., 0) };
        let whole = wrapped(source, label, 1)?;
        assert!(!whole.truncated && whole.source.is_none());
        let narrow = wrapped(source, Room { width: 5., ..label }, 1)?;
        assert!(narrow.truncated && narrow.source.is_none());
        Ok(())
    });
    with("ab\ncd", |source| {
        let marked = wrapped(source, room(75., 1), 1)?;
        assert_eq!(shown(source, &marked.lines), [(0, 5, 50.)]);
        assert!(marked.truncated);
        let label = Room { cuts_only_when_text_remains: false, ..room(75., 1) };
        assert!(!wrapped(source, label, 1)?.truncated);
        Ok(())
    });
}

#[test]
fn a_wrap_indents_its_first_line_and_goes_on_after_kept_lines() {
    with("aaa bbb ccc", |source| {
        let all = wrapped(source, Room { indent: 40., ..room(75., 0) }, 0)?;
        assert_eq!(shown(source, &all.lines), [(0, 4, 30.), (4, 7, 70.)]);
        let kept = Room { indent: 40., start: 4, done: 1, ..room(75., 0) };
        let rest = wrapped(source, kept, 2)?;
        assert_eq!(shown(source, &rest.lines), [(4, 7, 70.)]);
        assert!(!rest.truncated);
        Ok(())
    });
}

#[test]
fn a_hard_break_ends_the_last_wrapped_line_with_the_mark_and_a_wide_mark_leaves_the_line() {
    with("ab\ncd ef", |source| {
        let cut = wrapped(source, room(75., 0), 1)?;
        assert!(cut.truncated);
        let line = &cut.lines[0];
        assert_eq!((line.row.cut, line.row.length, line.row.width), (true, 2, 30.));
        let narrow = wrapped(source, room(5., 1), 1)?;
        assert_eq!(shown(source, &narrow.lines), [(0, 1, 10.)]);
        assert!(!narrow.lines[0].row.cut && narrow.truncated);
        Ok(())
    });
}

#[test]
fn balancing_finds_the_narrowest_width_of_the_same_line_count() {
    with("aaa bbb ccc ddd", |source| {
        assert_eq!(balanced(source, 135.)?, 70.);
        assert_eq!(balanced(source, 500.)?, 500.);
        assert_eq!(balanced(source, f64::MAX)?, f64::MAX);
        Ok(())
    });
}

#[test]
fn a_quote_insets_its_lines_and_boxes_them_together() {
    with("aa\nbb cc\ndd", |source| {
        let blocks =
            [Block { start: 3, length: 6, id: 0, padding: 4., trailing: 20., ..Block::default() }];
        let laid = flowed(source, &options(11, 0, 68., true), &blocks, 0.)?;
        assert_eq!(
            shown(source, &lines(&laid)),
            [(0, 3, 20.), (3, 3, 20.), (6, 3, 20.), (9, 2, 20.)]
        );
        assert!(!laid.truncated && laid.source.is_none());
        assert_eq!((laid.rows[1].x, laid.rows[1].boxed, laid.rows[0].boxed), (8., true, false));
        assert_eq!(laid.boxes.len(), 1);
        assert_eq!((laid.boxes[0].start, laid.boxes[0].index), (3, 0));
        Ok(())
    });
}

#[test]
fn a_quote_narrower_than_its_mark_shows_the_mark_and_a_paragraph_cuts_the_line() {
    with("aaa bbb", |source| {
        let quote = flowed(source, &options(7, 1, 5., true), &[], 0.)?;
        assert!(quote.truncated && quote.rows[0].marked && quote.source.is_some());
        let paragraph = flowed(source, &options(7, 1, 5., false), &[], 0.)?;
        assert!(paragraph.truncated && !paragraph.rows[0].marked);
        assert!(paragraph.rows[0].line.row.cut);
        Ok(())
    });
}

#[test]
fn a_paragraph_cuts_its_last_allowed_line_within_the_reserved_room() {
    with("aaa bbb ccc ddd", |source| {
        let laid = flowed(source, &options(15, 2, 75., false), &[], 30.)?;
        let found = shown(source, &lines(&laid));
        assert_eq!(found, [(0, 8, 70.), (8, 7, 70.)]);
        assert!(!laid.truncated);
        let cut = flowed(source, &options(15, 1, 75., false), &[], 30.)?;
        assert_eq!((cut.rows.len(), cut.truncated), (1, true));
        assert_eq!((cut.rows[0].line.row.cut, cut.rows[0].line.row.width), (true, 40.));
        Ok(())
    });
}

#[test]
fn a_last_allowed_line_read_from_the_right_leaves_the_insets_out_of_the_width() {
    let width = |text: &str, limit, blocks: &[Block], cut: Options| {
        let found = Cell::new(0.);
        with(text, |source| {
            found.set(flowed(source, &Options { limit, ..cut }, blocks, 0.)?.flow.width);
            Ok(())
        });
        found.get()
    };
    let cut = Options { has_cut: true, cut_width: 60., cut_height: 30., ..options(4, 0, 300., false) };
    for leading_cut in [true, false] {
        let cut = Options { leading_cut, ..cut };
        assert_eq!(["word", "WORD"].map(|text| width(text, 0, &[], cut)), [100., 100.]);
        assert_eq!(["word", "WORD"].map(|text| width(text, 1, &[], cut)), [100., 40.]);
        assert_eq!(width("WORD", 2, &[], cut), 100.);
    }
    let block = Block { length: 4, padding: 4., trailing: 20., ..Block::default() };
    let plain = options(4, 0, 300., false);
    assert_eq!([0, 1].map(|limit| width("WORD", limit, &[block], plain)), [68., 40.]);
}
