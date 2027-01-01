use crate::text::stack::{FIT, LAST, Stacking, WHOLE};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measure {
    pub start: isize,
    pub length: isize,
    pub width: f64,
    pub trailing: f64,
}

impl Measure {
    pub fn ink(self) -> f64 {
        self.width - self.trailing
    }
}

#[derive(Clone, Copy, Default)]
pub struct Room {
    pub width: f64,
    pub truncation: u8,
    pub hard_breaks: bool,
    pub start: isize,
    pub done: isize,
    pub indent: f64,
    pub cuts_only_when_text_remains: bool,
}

pub const BALANCE: u8 = 3;
pub const CLIP: u8 = 4;

#[derive(Clone)]
pub struct Lines<L> {
    pub lines: Vec<L>,
    pub truncated: bool,
    pub source: Option<L>,
}

impl<L> Default for Lines<L> {
    fn default() -> Self {
        Self { lines: Vec::new(), truncated: false, source: None }
    }
}

pub trait LineSource {
    type Line: Clone;
    type Stop;

    fn len(&self) -> isize;
    fn is_empty(&self) -> bool {
        self.len() <= 0
    }
    fn suggested(&mut self, start: isize, width: f64) -> Result<isize, Self::Stop>;
    fn cluster_end(&mut self, start: isize, width: f64) -> Result<isize, Self::Stop>;
    fn composed(&mut self, start: isize) -> isize;
    fn paragraph(&mut self, start: isize) -> Result<(isize, isize), Self::Stop>;
    fn line(&mut self, start: isize, count: isize) -> Result<Self::Line, Self::Stop>;
    fn mark(&mut self, at: isize, styled: bool) -> Result<f64, Self::Stop>;
    fn cut(
        &mut self,
        line: &Self::Line,
        room: f64,
        truncation: u8,
    ) -> Result<Option<Self::Line>, Self::Stop>;
    fn marked(&mut self) -> Result<Self::Line, Self::Stop>;
    fn measure(&self, line: &Self::Line) -> Measure;
    fn contains_rtl(&self, line: &Self::Line) -> bool;

    fn closing(&mut self, start: isize, count: isize) -> Result<Self::Line, Self::Stop> {
        self.line(start, count)
    }

    fn refuses(&self, _mark: f64, _room: f64) -> bool {
        false
    }

    fn broken(
        &mut self,
        start: isize,
        contents_end: isize,
        width: f64,
        mark: f64,
    ) -> Result<Self::Line, Self::Stop> {
        let paragraph = self.line(start, contents_end - start)?;
        let room = width.min((self.measure(&paragraph).width + mark).ceil());
        self.shortened(&paragraph, room, 0)
    }

    fn shortened(
        &mut self,
        line: &Self::Line,
        room: f64,
        truncation: u8,
    ) -> Result<Self::Line, Self::Stop> {
        match self.cut(line, room, truncation)? {
            Some(cut) => Ok(cut),
            None => self.marked(),
        }
    }
}

fn count<S: LineSource>(source: &mut S, start: isize, width: f64) -> Result<isize, S::Stop> {
    let suggested = source.suggested(start, width)?;
    if suggested > 0 {
        return Ok(suggested);
    }
    Ok(source.cluster_end(start, width)? - start + 1)
}

pub fn balanced<S: LineSource>(source: &mut S, width: f64) -> Result<f64, S::Stop> {
    let length = source.len();
    let mut lines = |width: f64, most: isize| -> Result<isize, S::Stop> {
        let (mut start, mut found) = (0, 0);
        while start < length && found <= most {
            start += count(source, start, width)?;
            found += 1;
        }
        Ok(found)
    };
    let target = lines(width, isize::MAX)?;
    if target <= 1 || width >= f64::MAX {
        return Ok(width);
    }
    let (mut low, mut high) = (1., width);
    while high - low > 1. {
        let middle = f64::floor((low + high) / 2.);
        if middle <= low {
            break;
        }
        if lines(middle, target)? > target {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(high)
}

pub fn stack<S: LineSource>(
    source: &mut S,
    stacking: Stacking,
    room: Room,
    out: &mut Lines<S::Line>,
) -> Result<bool, S::Stop> {
    let length = source.len();
    let mut start = out.lines.last().map_or(room.start, |line| {
        let measure = source.measure(line);
        measure.start + measure.length
    });
    while start < length {
        let number = room.done + out.lines.len() as isize;
        let width = if number == 0 { room.width - room.indent } else { room.width };
        let ending = if number + 1 == stacking.ends_at { stacking.end } else { 0 };
        if ending == WHOLE {
            let line = source.closing(0, length)?;
            out.truncated = source.measure(&line).ink() > width;
            out.lines.push(if out.truncated {
                source.mark(0, true)?;
                source.shortened(&line, width, room.truncation)?
            } else {
                line
            });
            return Ok(true);
        }
        if ending == LAST && !room.cuts_only_when_text_remains && room.truncation != CLIP {
            last(source, start, None, Room { width, ..room }, out)?;
            return Ok(true);
        }
        let mut count = source.suggested(start, width)?.max(0);
        if count == 0 {
            if !stacking.composes {
                break;
            }
            count = if room.cuts_only_when_text_remains {
                source.cluster_end(start, width)? - start + 1
            } else {
                source.composed(start)
            };
        }
        let remains = count < length - start;
        if ending == LAST && remains && room.truncation != CLIP {
            last(source, start, Some(count), Room { width, ..room }, out)?;
            return Ok(true);
        }
        if ending != FIT || !remains || room.truncation == CLIP {
            out.lines.push(source.line(start, count)?);
            if ending == LAST || (ending == FIT && room.truncation == CLIP) {
                out.truncated = remains;
                return Ok(true);
            }
            start += count;
            continue;
        }
        let rest = source.line(start, length - start)?;
        source.mark(start + count - 1, true)?;
        let mut limit = width;
        let mut result = rest.clone();
        if source.measure(&rest).width > width {
            let Some(cut) = source.cut(&rest, limit, room.truncation)? else {
                return Ok(false);
            };
            result = cut;
            for _ in 0..4 {
                let overflow = source.measure(&result).width - width;
                if !(overflow > 0. && limit - overflow > 1.) {
                    break;
                }
                let Some(narrower) = source.cut(&rest, limit - overflow, room.truncation)? else {
                    break;
                };
                result = narrower;
                limit -= overflow;
            }
        }
        out.lines.push(result);
        out.truncated = true;
        return Ok(true);
    }
    Ok(true)
}

fn last<S: LineSource>(
    source: &mut S,
    start: isize,
    kept: Option<isize>,
    room: Room,
    out: &mut Lines<S::Line>,
) -> Result<(), S::Stop> {
    let Room { width, truncation, hard_breaks, .. } = room;
    let rest = source.len() - start;
    if hard_breaks && truncation == 0 {
        let (contents_end, end) = source.paragraph(start)?;
        if contents_end < end && end < source.len() {
            let mark = closing_mark(source, start, width)?;
            let line = source.broken(start, contents_end, width, mark)?;
            if kept.is_some() {
                out.source = Some(source.closing(start, rest)?);
            }
            out.truncated = true;
            out.lines.push(line);
            return Ok(());
        }
    }
    let line = source.closing(start, rest)?;
    out.truncated = kept.is_some();
    if source.measure(&line).ink() <= width {
        if kept.is_some() {
            out.source = Some(line.clone());
        }
        out.lines.push(line);
        return Ok(());
    }
    let mark = closing_mark(source, start, width)?;
    let cut =
        if source.refuses(mark, width) { None } else { source.cut(&line, width, truncation)? };
    let shown = match (cut, kept) {
        (Some(cut), _) => cut,
        (None, Some(count)) => source.line(start, count)?,
        (None, None) if source.refuses(mark, width) => {
            let suggested = source.suggested(start, width)?;
            let count = if suggested > 0 { suggested } else { source.composed(start) };
            source.line(start, count)?
        }
        (None, None) => source.marked()?,
    };
    out.truncated = true;
    out.source = kept.map(|_| line);
    out.lines.push(shown);
    Ok(())
}

fn closing_mark<S: LineSource>(source: &mut S, start: isize, width: f64) -> Result<f64, S::Stop> {
    let at = (source.len() - 1).min(source.cluster_end(start, width)?);
    source.mark(at, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::stack::Stack;

    #[derive(Clone, Debug, PartialEq)]
    enum Made {
        Line(isize, isize),
        Closing(isize, isize),
        Cut(Box<Made>, f64),
        Mark,
    }

    struct Letters {
        text: &'static str,
        mark: f64,
        refuses: bool,
        stuck: Option<f64>,
        marked_at: Vec<(isize, bool)>,
    }

    impl Letters {
        fn new(text: &'static str) -> Self {
            Self { text, mark: 1., refuses: false, stuck: None, marked_at: Vec::new() }
        }

        fn width(&self, made: &Made) -> (f64, f64) {
            match made {
                Made::Line(start, count) | Made::Closing(start, count) => {
                    let part = &self.text[*start as usize..(*start + *count) as usize];
                    (part.len() as f64, (part.len() - part.trim_end().len()) as f64)
                }
                Made::Cut(_, room) => (self.stuck.unwrap_or(*room), 0.),
                Made::Mark => (self.mark, 0.),
            }
        }
    }

    impl LineSource for Letters {
        type Line = Made;
        type Stop = ();

        fn len(&self) -> isize {
            self.text.len() as isize
        }

        fn suggested(&mut self, start: isize, width: f64) -> Result<isize, ()> {
            let rest = &self.text[start as usize..];
            if let Some(at) = rest.find('\n').filter(|&at| at as f64 <= width) {
                return Ok(at as isize + 1);
            }
            Ok((width.max(0.) as isize).min(rest.len() as isize))
        }

        fn cluster_end(&mut self, start: isize, width: f64) -> Result<isize, ()> {
            Ok(start + (width as isize).max(1) - 1)
        }

        fn composed(&mut self, _start: isize) -> isize {
            2
        }

        fn paragraph(&mut self, start: isize) -> Result<(isize, isize), ()> {
            let length = self.len();
            Ok(self.text[start as usize..]
                .find('\n')
                .map_or((length, length), |at| (start + at as isize, start + at as isize + 1)))
        }

        fn line(&mut self, start: isize, count: isize) -> Result<Made, ()> {
            Ok(Made::Line(start, count))
        }

        fn closing(&mut self, start: isize, count: isize) -> Result<Made, ()> {
            Ok(Made::Closing(start, count))
        }

        fn mark(&mut self, at: isize, styled: bool) -> Result<f64, ()> {
            self.marked_at.push((at, styled));
            Ok(self.mark)
        }

        fn cut(&mut self, line: &Made, room: f64, _truncation: u8) -> Result<Option<Made>, ()> {
            Ok((!self.refuses).then(|| Made::Cut(Box::new(line.clone()), room)))
        }

        fn marked(&mut self) -> Result<Made, ()> {
            Ok(Made::Mark)
        }

        fn contains_rtl(&self, _: &Self::Line) -> bool {
            false
        }

        fn measure(&self, line: &Made) -> Measure {
            let (width, trailing) = self.width(line);
            let (start, length) = match line {
                Made::Line(start, count) | Made::Closing(start, count) => (*start, *count),
                _ => (0, 0),
            };
            Measure { start, length, width, trailing }
        }
    }

    const STANDARD: u8 = 0;
    const COMPACT: u8 = 1;
    const SINGLE: u8 = 3;

    fn run(
        source: &mut Letters,
        mode: u8,
        limit: isize,
        width: f64,
    ) -> (Option<bool>, Vec<Made>) {
        let stacking = Stack { mode, limit }.stacking(0, 17., 2., 0.);
        let mut out = Lines::default();
        let room = Room { width, hard_breaks: true, ..Room::default() };
        let laid = stack(source, stacking, room, &mut out).unwrap();
        (laid.then_some(out.truncated), out.lines)
    }

    #[test]
    fn a_single_line_is_cut_only_when_its_ink_is_wider_than_the_room() {
        let whole = Made::Closing(0, 6);
        let mut source = Letters::new("abcd  ");
        assert_eq!(run(&mut source, SINGLE, 1, 4.), (Some(false), vec![whole.clone()]));
        assert!(source.marked_at.is_empty());
        assert_eq!(
            run(&mut source, SINGLE, 1, 3.),
            (Some(true), vec![Made::Cut(Box::new(whole), 3.)])
        );
        assert_eq!(source.marked_at, [(0, true)]);
        source.refuses = true;
        assert_eq!(run(&mut source, SINGLE, 1, 3.), (Some(true), vec![Made::Mark]));
    }

    #[test]
    fn the_last_allowed_line_takes_the_rest_and_the_mark_of_the_cut_place() {
        let mut source = Letters::new("abcdefghij");
        assert_eq!(
            run(&mut source, STANDARD, 2, 4.),
            (Some(true), vec![Made::Line(0, 4), Made::Cut(Box::new(Made::Closing(4, 6)), 4.)])
        );
        assert_eq!(source.marked_at, [(7, false)]);
        assert_eq!(
            run(&mut source, STANDARD, 3, 4.),
            (Some(false), vec![Made::Line(0, 4), Made::Line(4, 4), Made::Closing(8, 2)])
        );
        source.mark = 9.;
        source.refuses = true;
        assert_eq!(run(&mut source, STANDARD, 1, 4.), (Some(true), vec![Made::Mark]));
    }

    #[test]
    fn a_hard_break_ends_the_last_line_with_the_mark_after_the_paragraph() {
        let mut source = Letters::new("abc\ndefgh");
        let paragraph = Made::Cut(Box::new(Made::Line(0, 3)), 4.);
        assert_eq!(run(&mut source, STANDARD, 1, 8.), (Some(true), vec![paragraph]));
        assert_eq!(source.marked_at, [(7, false)]);
        let stacking = Stack { mode: STANDARD, limit: 1 }.stacking(0, 17., 2., 0.);
        let mut out = Lines::default();
        let room = Room { width: 8., ..Room::default() };
        assert_eq!(stack(&mut source, stacking, room, &mut out), Ok(true));
        assert!(out.truncated);
        assert_eq!(out.lines, [Made::Cut(Box::new(Made::Closing(0, 9)), 8.)]);
    }

    #[test]
    fn a_fitted_line_narrows_at_most_four_times_and_fails_without_a_first_cut() {
        let rest = Box::new(Made::Line(4, 6));
        let mut source = Letters::new("abcdefghij");
        source.stuck = Some(4.25);
        assert_eq!(
            run(&mut source, COMPACT, 2, 4.),
            (Some(true), vec![Made::Line(0, 4), Made::Cut(rest, 3.)])
        );
        assert_eq!(source.marked_at, [(7, true)]);
        source.refuses = true;
        assert_eq!(run(&mut source, COMPACT, 2, 4.).0, None);
    }

    #[test]
    fn a_line_that_fits_no_letter_takes_a_whole_character_or_ends_a_compact_text() {
        let mut source = Letters::new("abcd");
        assert_eq!(
            run(&mut source, STANDARD, 0, 0.5),
            (Some(false), vec![Made::Line(0, 2), Made::Line(2, 2)])
        );
        assert_eq!(run(&mut source, COMPACT, 0, 0.5), (Some(false), vec![]));
    }
}
