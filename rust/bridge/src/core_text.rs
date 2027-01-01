#![forbid(unsafe_code)]

use crate::border::system::{Chars, Line, List, Object, Setter, Text, Typesetter};
use loom_render::text::{
    MeasuredLine,
    block_layout::{Backdrop, Block, Options},
    label::{
        self, Wanted,
        flow::{self, Flowed},
        walk::{self, BALANCE, LineSource, Lines, Measure, Room},
    },
    letter_breaks,
    stack::Stacking,
};

const LINE_OFFSET: f64 = 100.;
const WINDOW: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ask {
    pub label: label::Ask,
    pub first: isize,
    pub exact: bool,
    pub hard_breaks: bool,
    pub prose: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Found {
    pub width: f64,
    pub height: f64,
    pub box_width: f64,
    pub boxes: usize,
    pub mark_at: isize,
    pub wants_mark: bool,
    pub mark_styled: bool,
    pub truncated: bool,
    pub has_source: bool,
    pub is_short: bool,
    pub stacking: Stacking,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Row {
    pub location: isize,
    pub length: isize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub boxed: bool,
    pub contains_rtl: bool,
}

pub struct Known<'a> {
    pub lines: &'a Object<List>,
    pub spans: &'a [Wanted],
}

pub struct Given<'a> {
    pub text: &'a Object<Text>,
    pub setter: Setter<'a>,
    pub filler: &'a Object<Chars>,
    pub mark: Option<&'a Object<Line>>,
    pub known: Option<Known<'a>>,
}

pub enum Stop {
    Refused,
    Mark { at: isize, styled: bool },
}

#[derive(Clone)]
pub struct Piece {
    line: Object<Line>,
    start: isize,
    length: isize,
}

struct Units {
    held: [u16; WINDOW],
    first: isize,
    count: isize,
}

impl Units {
    fn at(&mut self, text: &Object<Text>, at: isize) -> u16 {
        if at < self.first || at >= self.first + self.count {
            let length = text.len();
            self.count = length.min(WINDOW as isize);
            self.first = (at - WINDOW as isize / 2).clamp(0, length - self.count);
            if !text.characters(self.first, &mut self.held[..self.count as usize]) {
                self.count = 0;
            }
        }
        let place = usize::try_from(at - self.first).unwrap_or_default();
        self.held.get(place).copied().unwrap_or_default()
    }
}

struct Typeset<'a> {
    given: &'a Given<'a>,
    length: isize,
    first: isize,
    offset: f64,
    units: Units,
    prose: bool,
    made: Vec<Piece>,
}

impl Typeset<'_> {
    fn piece(&mut self, start: isize, count: isize, offset: f64) -> Result<Piece, Stop> {
        let length = count.min(self.length - start);
        let known = self.given.known.as_ref().and_then(|known| {
            let at = known.spans.iter().position(|span| (span.start, span.length) == (start, length))?;
            known.lines.line(at)
        });
        let line = known.or_else(|| self.given.setter.line(start - self.first, length, offset));
        let piece = Piece { line: line.ok_or(Stop::Refused)?, start, length };
        self.made.push(piece.clone());
        Ok(piece)
    }
}

impl LineSource for Typeset<'_> {
    type Line = Piece;
    type Stop = Stop;

    fn len(&self) -> isize {
        self.length
    }

    fn suggested(&mut self, start: isize, width: f64) -> Result<isize, Stop> {
        if start >= self.length {
            return Ok(0);
        }
        let (first, setter) = (self.first, &self.given.setter);
        if self.prose {
            let (units, text) = (&mut self.units, self.given.text);
            let count = letter_breaks::length_of_line(
                |at| units.at(text, at + first),
                self.length - first,
                start - first,
                width,
                || setter.suggest_cluster(start - first, width).unwrap_or_default(),
            );
            if let Some(count) = count {
                return Ok(count);
            }
        }
        setter.suggest_line(start - first, width).ok_or(Stop::Refused)
    }

    fn cluster_end(&mut self, start: isize, width: f64) -> Result<isize, Stop> {
        let count = self.given.setter.suggest_cluster(start - self.first, width);
        Ok(start + count.ok_or(Stop::Refused)?.max(1) - 1)
    }

    fn composed(&mut self, start: isize) -> isize {
        self.given.text.composed_length(start).unwrap_or(self.length - start)
    }

    fn paragraph(&mut self, start: isize) -> Result<(isize, isize), Stop> {
        self.given.text.line_bounds(start).ok_or(Stop::Refused)
    }

    fn line(&mut self, start: isize, count: isize) -> Result<Piece, Stop> {
        self.piece(start, count, self.offset)
    }

    fn closing(&mut self, start: isize, count: isize) -> Result<Piece, Stop> {
        self.piece(start, count, 0.)
    }

    fn mark(&mut self, at: isize, styled: bool) -> Result<f64, Stop> {
        self.given.mark.map(Object::width).ok_or(Stop::Mark { at, styled })
    }

    fn cut(&mut self, piece: &Piece, room: f64, truncation: u8) -> Result<Option<Piece>, Stop> {
        let kind = match truncation {
            1 => 2,
            2 => 0,
            _ => 1,
        };
        let mark = self.given.mark.ok_or(Stop::Refused)?;
        Ok(piece.line.truncated(room, kind, mark).map(|line| Piece { line, ..*piece }))
    }

    fn marked(&mut self) -> Result<Piece, Stop> {
        let line = self.given.mark.cloned().ok_or(Stop::Refused)?;
        Ok(Piece { line, start: 0, length: 0 })
    }

    fn contains_rtl(&self, piece: &Piece) -> bool {
        piece.line.contains_rtl()
    }

    fn measure(&self, piece: &Piece) -> Measure {
        Measure {
            start: piece.start,
            length: piece.length,
            width: piece.line.width(),
            trailing: piece.line.trailing(),
        }
    }

    fn broken(
        &mut self,
        start: isize,
        contents_end: isize,
        width: f64,
        mark: f64,
    ) -> Result<Piece, Stop> {
        let (text, held) = (self.given.text, self.given.mark.ok_or(Stop::Refused)?);
        let line = (|| {
            let kept = text.filled_prefix(contents_end, self.given.filler, width)?;
            let typesetter = Object::<Typesetter>::new(&kept)?;
            let setter = Setter::of(&typesetter, kept.len());
            let paragraph = if contents_end > start {
                setter.line(start, contents_end - start, 0.)?.width()
            } else {
                0.
            };
            let length = kept.len() - start;
            let room = width.min((paragraph + mark).ceil());
            let line = setter.line(start, length, 0.)?.truncated(room, 1, held);
            Some(Piece { line: line.unwrap_or_else(|| held.clone()), start, length })
        })();
        line.ok_or(Stop::Refused)
    }
}

pub fn lay(
    given: &Given,
    ask: Ask,
    options: Option<&Options>,
    blocks: &[Block],
    rows: &mut [Row],
    boxes: &mut [Backdrop],
) -> Option<(Object<List>, Found)> {
    let label::Ask { width, cuts_only_when_text_remains: is_page, .. } = ask.label;
    let length = given.text.len();
    let has_room = if is_page || options.is_some() { !width.is_nan() } else { width > 0. && width.is_finite() };
    if (length <= 0 && !is_page) || !has_room || ask.first < 0 || ask.first > length {
        return None;
    }
    let mut units = Units { held: [0; WINDOW], first: 0, count: 0 };
    let prose = ask.prose && ask.first < length && letter_breaks::reads(units.at(given.text, ask.first));
    let mut source = Typeset {
        given,
        length,
        first: ask.first,
        offset: if is_page || options.is_some_and(|options| options.quote) { 0. } else { LINE_OFFSET },
        units,
        prose,
        made: Vec::new(),
    };
    let laid = match options {
        Some(options) => flowed(&mut source, ask.label, options, blocks, rows, boxes),
        None => stacked(&mut source, ask, rows),
    };
    let (lines, found) = match laid {
        Ok(laid) => laid,
        Err(Stop::Refused) => return None,
        Err(Stop::Mark { at, styled }) => {
            let found = Found { wants_mark: true, mark_at: at, mark_styled: styled, ..Found::default() };
            (std::mem::take(&mut source.made), found)
        }
    };
    Some((Object::<List>::of(lines.iter().map(|piece| &piece.line))?, found))
}

fn flowed(
    source: &mut Typeset,
    ask: label::Ask,
    options: &Options,
    blocks: &[Block],
    rows: &mut [Row],
    boxes: &mut [Backdrop],
) -> Result<(Vec<Piece>, Found), Stop> {
    let mut laid = Flowed::new(options, blocks);
    flow::flow(source, options, blocks, ask.reserve, ask.truncation, &mut laid)?;
    for (slot, row) in rows.iter_mut().zip(&laid.rows) {
        let Piece { start, length, .. } = row.line;
        *slot = Row { location: start, length, x: row.x, y: row.y, boxed: row.boxed, ..Row::default() };
    }
    boxes.iter_mut().zip(&laid.boxes).for_each(|(slot, found)| *slot = *found);
    let is_short = rows.len() < laid.rows.len() || boxes.len() < laid.boxes.len();
    let has_source = options.quote && laid.source.is_some();
    let found = Found {
        width: laid.flow.width,
        height: laid.flow.height,
        box_width: laid.flow.box_width,
        boxes: laid.boxes.len(),
        truncated: laid.truncated,
        has_source,
        is_short,
        ..Found::default()
    };
    Ok((laid.rows.into_iter().map(|row| row.line).chain(laid.source.filter(|_| has_source)).collect(), found))
}

fn stacked(source: &mut Typeset, ask: Ask, rows: &mut [Row]) -> Result<(Vec<Piece>, Found), Stop> {
    let label::Ask { width, height, spacing, lift, stack, alignment, truncation, .. } = ask.label;
    let stacking = stack.stacking(alignment, height, spacing, lift);
    let balances = truncation == BALANCE;
    let room = Room {
        width: if balances && stacking.ends_at <= 0 { walk::balanced(source, width)? } else { width },
        truncation: if balances { 0 } else { truncation },
        hard_breaks: ask.hard_breaks,
        start: ask.label.start,
        done: ask.label.above,
        indent: ask.label.indent,
        cuts_only_when_text_remains: ask.label.cuts_only_when_text_remains,
    };
    let mut laid = Lines::default();
    if !walk::stack(source, stacking, room, &mut laid)?
        || (laid.lines.is_empty() && !(ask.label.cuts_only_when_text_remains && ask.label.start == source.length))
    {
        return Err(Stop::Refused);
    }
    let mut found = Found {
        truncated: laid.truncated,
        has_source: ask.label.cuts_only_when_text_remains && laid.source.is_some(),
        stacking,
        ..Found::default()
    };
    if ask.label.cuts_only_when_text_remains {
        let above = usize::try_from(ask.label.above).map_err(|_| Stop::Refused)?;
        let count = above.checked_add(laid.lines.len()).ok_or(Stop::Refused)?;
        if let Some(rows) = rows.get_mut(..count) {
            for (slot, piece) in rows[above..].iter_mut().zip(&laid.lines) {
                *slot = Row {
                    location: piece.start,
                    length: piece.length,
                    width: source.measure(piece).ink(),
                    contains_rtl: (ask.label.natural || stack.limit == 0) && piece.line.contains_rtl(),
                    ..Row::default()
                };
            }
            let measures: Vec<_> = rows.iter().map(|row| MeasuredLine {
                width: row.width,
                right_to_left: row.contains_rtl,
            }).collect();
            (found.width, found.height) = ask.label.place(&measures, |place| {
                let row = &mut rows[place.line];
                (row.x, row.y) = (place.x, place.baseline);
            });
        } else {
            found.is_short = true;
        }
    } else {
        found.width = laid.lines.iter().fold(0f64, |widest, piece| {
            let ink = source.measure(piece).ink();
            widest.max(if ask.exact { ink } else { ink.ceil() })
        });
    }
    let has_source = found.has_source;
    Ok((laid.lines.into_iter().chain(laid.source.filter(|_| has_source)).collect(), found))
}
