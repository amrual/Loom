use super::{
    bidi::Bidi,
    layout::{Layout, Row},
    source::{Edge, Style},
};
use loom_runtime::{
    controls::{
        Point,
        editing::{Caret as Place, PageMetrics, TextGeometry},
        selection_geometry::{Band, Caret, past_end, snap, upstream},
    },
    display::contains_right_to_left,
    model::Frame,
};
use loom_text_tools::composed_sequence;
use std::{cell::RefCell, ops::Range, sync::Arc};

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub index: usize,
    pub character: usize,
    pub letter: usize,
    pub nearest: usize,
    pub upstream: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typing {
    pub style: Arc<Style>,
    pub height: f64,
    pub line_height: f64,
    pub caret_width: f64,
}

pub fn empty_caret(edge: Edge, indent: f64, padding: f64, room: f64, caret: f64) -> f64 {
    match edge {
        Edge::Right => padding.max(room - padding - caret),
        Edge::Center => padding.max((room - caret) / 2.),
        _ => indent + padding,
    }
}

impl Layout {
    fn holds_right_to_left(&self, range: Range<usize>) -> bool {
        self.text()
            .string(range)
            .split('\u{200f}')
            .any(contains_right_to_left)
    }

    pub fn is_soft_start(&mut self, at: usize) -> bool {
        at > 0
            && at < self.text().len()
            && self.text().break_length(at) == 0
            && self.line(at).range.start == at
    }

    fn row(&mut self, at: usize, upstream: bool) -> Option<Row> {
        let length = self.text().len();
        if length == 0 || at >= length && self.text().break_length(length) > 0 {
            return None;
        }
        let at = if upstream && self.is_soft_start(at) {
            at - 1
        } else {
            at.min(length - 1)
        };
        Some(self.line(at))
    }

    fn contents(&self, row: &Row) -> Range<usize> {
        let trailing = self.text().break_length(row.range.end).min(row.range.len());
        row.range.start..row.range.end - trailing
    }

    fn turns(&mut self, range: &Range<usize>) -> bool {
        !range.is_empty()
            && (!self.is_given() && self.is_right_to_left(range.start)
                || self.holds_right_to_left(range.clone()))
    }

    pub fn turned(&mut self, row: &Row) -> Vec<Range<usize>> {
        let range = self.contents(row);
        if self.turns(&range) {
            self.right_to_left(&range)
        } else {
            Vec::new()
        }
    }

    pub(super) fn bidi(&mut self, row: &Row) -> Option<Bidi> {
        let range = self.contents(row);
        if !self.turns(&range) {
            return None;
        }
        let base = self.is_right_to_left(range.start);
        let mut stops = vec![(range.start, self.line_caret(range.start, range.start))];
        let mut at = range.start;
        while at < range.end {
            at = composed_sequence(self.text().units(), at).end;
            stops.push((at, self.line_caret(range.start, at)));
        }
        Some(Bidi {
            runs: self.right_to_left(&range),
            full: row.range.clone(),
            range,
            base,
            stops,
        })
    }

    fn letter_step(&self, at: usize, forward: bool) -> usize {
        let units = self.text().units();
        if forward {
            if at >= units.len() {
                units.len()
            } else {
                composed_sequence(units, at).end
            }
        } else {
            at.checked_sub(1)
                .map_or(0, |before| composed_sequence(units, before).start)
        }
    }

    fn across(&mut self, from: Place, right: bool) -> Place {
        let forward = right != self.is_right_to_left(from.index);
        let current = self.row(from.index, from.upstream);
        let line = current
            .as_ref()
            .and_then(|row| self.bidi(row))
            .filter(|line| line.holds(from.index));
        let mut target = match line {
            Some(line) => line.target(from, right, self.text().units()),
            None => Place {
                index: self.letter_step(from.index, forward),
                upstream: false,
            },
        };
        if self.text().break_length(target.index + 1) == 2 {
            target.index = if forward { target.index + 1 } else { target.index - 1 };
        }
        let Some(landed) = self.row(target.index, target.upstream).filter(|row| {
            current
                .as_ref()
                .is_none_or(|current| current.range != row.range)
        }) else {
            return target;
        };
        if let Some(other) = self.bidi(&landed) {
            let inward = forward != other.base;
            return other
                .step(
                    if inward {
                        f64::NEG_INFINITY
                    } else {
                        f64::INFINITY
                    },
                    inward,
                    self.text().len(),
                )
                .unwrap_or(target);
        }
        if target.upstream {
            return Place {
                index: self.letter_step(target.index, false),
                upstream: false,
            };
        }
        target
    }

    pub fn caret_frame(&mut self, at: usize, upstream: bool) -> Frame {
        let length = self.text().len();
        let at = at.min(length);
        let width = self.typing.caret_width;
        if upstream && self.is_soft_start(at) {
            let line = self.line(at - 1).rect;
            return Caret::Wrap(self.trailing(at - 1)).frame(line, width);
        }
        let Some(row) = self.row(at, false) else {
            let line = self.last_empty_line();
            let room = if line.width > 0. {
                line.width
            } else {
                self.settings().width
            };
            let style = if length == 0 {
                self.typing.style.paragraph
            } else {
                self.ending_style()
            };
            let padding = self.settings().padding;
            let x = empty_caret(style.edge(), style.first_indent, padding, room, width);
            return Frame {
                x: line.x + x,
                y: if length == 0 { 0. } else { line.y },
                width,
                height: self.typing.height,
            };
        };
        let caret = if let Some(line) = self.bidi(&row).filter(|line| line.holds(at)) {
            let caret = self.line_caret(line.range.start, at);
            Caret::Bidi {
                primary: caret.primary,
                secondary: caret.secondary,
                upstream,
            }
        } else if at < length {
            Caret::Glyph(self.glyph(at).x)
        } else {
            Caret::Trailing(self.trailing(at - 1))
        };
        caret.frame(row.rect, width)
    }

    pub fn stem(&mut self, at: usize) -> Frame {
        let length = self.text().len();
        if at >= length
            && let Some((_, used)) = self.ending()
        {
            return Frame {
                x: used.x + used.width / 2.,
                width: 0.,
                ..used
            };
        }
        let row = self.line(at.min(length.saturating_sub(1)));
        let x = match self.bidi(&row).filter(|line| line.holds(at)) {
            Some(line) => self.line_caret(line.range.start, at).primary,
            None if at < length => row.rect.x + self.glyph(at).x,
            None => self.trailing(length.saturating_sub(1)),
        };
        Frame {
            x,
            width: 0.,
            ..row.used
        }
    }

    fn insertion(&mut self, point: Point, character: usize, fraction: f64) -> usize {
        let length = self.text().len();
        if length == 0 || point.y < 0. {
            return 0;
        }
        let bottom = self.used().map_or(0., |used| used.y + used.height);
        if past_end(point.y, bottom, self.last_empty_line()) {
            return length;
        }
        if character >= length {
            return length;
        }
        let ending = self.text().break_length(character + 1);
        if ending > 0 {
            return character + 1 - ending;
        }
        let row = self.line(character);
        let edges = |layout: &mut Self, letter: &Range<usize>| {
            layout
                .frame(letter)
                .map(|frame| (frame.x, frame.x + frame.width))
        };
        let (left, right) = (row.used.x, row.used.x + row.used.width);
        if let Some(index) = self
            .bidi(&row)
            .and_then(|line| line.index(point.x, left, right, |letter| edges(self, letter)))
        {
            return index;
        }
        let letter = composed_sequence(self.text().units(), character);
        snap(letter.start, letter.len(), fraction)
    }

    pub fn pick(&mut self, point: Point) -> Hit {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Hit::default();
        }
        let (letter, fraction) = self.hit(point);
        let index = self.insertion(point, letter, fraction);
        let character = if index == 0 || index == self.text().len() { index } else { letter };
        let nearest = if fraction <= 0.5 || self.text().is_empty() {
            letter
        } else {
            let end = composed_sequence(self.text().units(), letter).end;
            end.min(self.line(letter).range.end)
        };
        let caret = self.caret_frame(index, false);
        let other = self.caret_frame(index, true);
        let upstream = upstream(
            point,
            Point {
                x: caret.x,
                y: caret.y,
            },
            other.x,
            self.is_soft_start(index),
        );
        Hit { index, character, letter, nearest, upstream }
    }

    pub fn bands(&mut self, range: &Range<usize>) -> Vec<Frame> {
        if range.is_empty() {
            return Vec::new();
        }
        let whole = self.text().paragraph(range.start).0..self.text().paragraph(range.end - 1).2;
        let mixes = self.holds_right_to_left(whole);
        let (mut end, mut rtl) = (0, false);
        let mut bands = Vec::new();
        for segment in self.segments(range) {
            if segment.continues && segment.range.start >= end {
                end = self.text().paragraph(segment.range.start).2;
                rtl = self.is_right_to_left(segment.range.start);
            }
            let band = Band {
                line: segment.line,
                origin: Point::default(),
                continues: segment.continues,
                rtl,
            };
            if mixes {
                let mut parts = self.boxes(&segment.range);
                if segment.continues {
                    let line = self.line(segment.range.start).range;
                    parts.push(self.frame(&line).unwrap_or(segment.bounds));
                }
                let count = band.parts(&mut parts);
                bands.extend_from_slice(&parts[..count]);
            } else {
                let (first, second) = band.single(segment.bounds);
                bands.push(first);
                bands.extend(second);
            }
        }
        let length = self.text().len();
        if range.end == length && self.text().break_length(length) > 0 {
            let empty = self.last_empty_line();
            if empty.width > 0. && empty.height > 0. {
                bands.push(Frame {
                    width: self.typing.caret_width,
                    ..empty
                });
            }
        }
        bands
    }
}

pub(super) struct Shown<'a> {
    pub layout: RefCell<&'a mut Layout>,
    pub height: f64,
}

impl TextGeometry for Shown<'_> {
    fn right_to_left(&self, at: usize) -> bool {
        self.layout.borrow_mut().is_right_to_left(at)
    }

    fn visual_step(&self, from: Place, right: bool) -> Option<Place> {
        Some(self.layout.borrow_mut().across(from, right))
    }

    fn line(&self, at: Place) -> Range<usize> {
        let mut layout = self.layout.borrow_mut();
        let end = layout.text().len();
        layout
            .row(at.index, at.upstream)
            .map_or(end..end, |row| row.range)
    }

    fn caret(&self, at: Place) -> Frame {
        self.layout.borrow_mut().caret_frame(at.index, at.upstream)
    }

    fn closest(&self, point: Point) -> Place {
        let mut layout = self.layout.borrow_mut();
        let (letter, fraction) = layout.hit(point);
        let index = layout.insertion(point, letter, fraction);
        Place {
            index,
            upstream: layout.is_soft_start(index) && point.y < layout.caret_frame(index, false).y,
        }
    }

    fn metrics(&self) -> PageMetrics {
        let mut layout = self.layout.borrow_mut();
        let used_height = layout.used().map_or(0., |used| used.y + used.height);
        PageMetrics {
            used_height,
            visible_height: self.height,
            line_height: layout.typing.line_height,
        }
    }
}
