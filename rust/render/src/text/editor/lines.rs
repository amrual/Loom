use super::{
    layout::Settings,
    passage::{Passage, Shown, is_space},
    source::{Attachment, Edge, Font, ParagraphStyle, Text, breaks_line},
};
use crate::text::line_geometry::{self, Caret};
use loom_runtime::{controls::tooltip::starts_right_to_left, model::Frame};
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

pub(super) fn union(all: Option<Frame>, next: Frame) -> Frame {
    let Some(all) = all else { return next };
    let (x, y) = (all.x.min(next.x), all.y.min(next.y));
    let (right, bottom) = (
        (all.x + all.width).max(next.x + next.width),
        (all.y + all.height).max(next.y + next.height),
    );
    Frame {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}

pub(super) fn common(one: &Range<usize>, other: &Range<usize>) -> Range<usize> {
    let start = one.start.max(other.start);
    start..one.end.min(other.end).max(start)
}

#[derive(Clone, Copy)]
pub(super) struct Height {
    ascent: f64,
    descent: f64,
    bottom: f64,
}

impl Height {
    pub fn of(font: &Font) -> Self {
        let (ascent, descent) = (font.ascender, -font.descender);
        let raise = if matches!(&*font.family, "Helvetica" | "Courier") {
            ((ascent + descent) * 0.2).round()
        } else {
            0.
        };
        Self {
            ascent: ascent.round() + raise,
            descent: descent.round(),
            bottom: descent.round() + font.leading.max(0.),
        }
    }

    fn attachment(item: &Attachment) -> Self {
        let descent = item.drop().round();
        Self {
            ascent: item.rise().round(),
            descent,
            bottom: descent,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            ascent: self.ascent.max(other.ascent),
            descent: self.descent.max(other.descent),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn line(&self, style: &ParagraphStyle, spaced: bool) -> (f64, f64) {
        let body = style.height(self.ascent + self.descent);
        let gap = if spaced && style.line_spacing > 0. {
            style.line_spacing
        } else {
            self.bottom - self.descent
        };
        (body + gap, body - self.descent)
    }

    pub fn typed(&self) -> f64 {
        (self.ascent + self.bottom).round()
    }

    pub fn ending(&self, style: &ParagraphStyle) -> f64 {
        style.height(self.ascent + self.descent) + (self.bottom - self.descent).round()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub start: usize,
    pub length: usize,
    pub min: f64,
    pub max: f64,
    pub rtl: bool,
}

impl Cell {
    pub fn range(&self) -> Range<usize> {
        self.start..self.start + self.length
    }

    fn fraction(&self, x: f64) -> f64 {
        if self.max <= self.min {
            return if x < self.min || self.rtl { 0. } else { 1. };
        }
        let part = ((x - self.min) / (self.max - self.min)).clamp(0., 1.);
        if self.rtl { 1. - part } else { part }
    }

    fn placed(self, place: impl Fn(f64) -> f64) -> Self {
        Self {
            min: place(self.min),
            max: place(self.max),
            ..self
        }
    }
}

fn extent<'a>(cells: impl IntoIterator<Item = &'a Cell>) -> Option<Edges> {
    cells.into_iter().fold(None, |all: Option<Edges>, cell| {
        Some(match all {
            Some(all) => Edges {
                left: all.left.min(cell.min),
                right: all.right.max(cell.max),
            },
            None => Edges {
                left: cell.min,
                right: cell.max,
            },
        })
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Edges {
    pub left: f64,
    pub right: f64,
}

impl Edges {
    fn clamp(&self, x: f64) -> f64 {
        self.right.min(self.left.max(x))
    }
}

pub(super) struct Word {
    range: Range<usize>,
    shown: Shown,
    x: f64,
}

pub(super) struct Part<'a> {
    pub range: Range<usize>,
    pub shown: &'a Shown,
    pub x: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    pub range: Range<usize>,
    pub rect: Frame,
    pub used: Frame,
    pub baseline: f64,
    pub cells: Vec<Cell>,
    pub carets: Vec<(usize, f64)>,
    pub turned: Vec<Range<usize>>,
}

impl Given {
    pub fn glyph(&mut self, range: Range<usize>, min: f64, max: f64) {
        if let Some(cell) = self.cells.last_mut()
            && cell.start.max(range.start) < cell.range().end.min(range.end)
        {
            let end = cell.range().end.max(range.end);
            cell.start = cell.start.min(range.start);
            cell.length = end - cell.start;
            cell.min = cell.min.min(min);
            cell.max = cell.max.max(max);
        } else {
            self.cells.push(Cell { start: range.start, length: range.len(), min, max, rtl: false });
        }
    }

    pub fn order_visually(&mut self) {
        for cell in &mut self.cells {
            cell.rtl = self.turned.iter().any(|run| run.contains(&cell.start));
        }
        self.cells.sort_by(|a, b| {
            (a.min, a.max).partial_cmp(&(b.min, b.max)).unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

#[derive(Default)]
pub(super) struct Line {
    pub range: Range<usize>,
    pub visible: Range<usize>,
    pub rect: Frame,
    pub used: Frame,
    pub baseline: f64,
    pub offset: usize,
    shown: Option<Shown>,
    words: Vec<Word>,
    rtl: bool,
    edges: Edges,
    end: f64,
    shift: f64,
    gaps: Vec<f64>,
    gap: f64,
    cells: OnceLock<Vec<Cell>>,
    carets: Vec<(usize, f64)>,
    turned: Vec<Range<usize>>,
}

fn measured(line: &Shown, visible: &Range<usize>, offset: usize) -> Vec<Cell> {
    let glyphs = || line.glyphs.iter().filter(|glyph| !glyph.token);
    let mut starts: Vec<_> = glyphs()
        .map(|glyph| glyph.location as usize - offset)
        .collect();
    let ordered = starts.windows(2).all(|pair| pair[0] < pair[1]);
    if !ordered {
        starts.sort_unstable();
    }
    glyphs()
        .enumerate()
        .map(|(index, glyph)| {
            let start = glyph.location as usize - offset;
            let next = starts
                .get(if ordered {
                    index + 1
                } else {
                    starts.partition_point(|&at| at <= start)
                })
                .copied();
            let length = next.unwrap_or(visible.end).saturating_sub(start);
            Cell {
                start,
                length,
                min: glyph.x,
                max: glyph.x + glyph.advance,
                rtl: glyph.rtl,
            }
        })
        .collect()
}

fn words(cells: &[Cell], spaces: &[Cell]) -> Vec<Cell> {
    let mut words: Vec<Cell> = Vec::new();
    let mut open = false;
    let mut space_index = 0;
    for cell in cells {
        if spaces.get(space_index).is_some_and(|space| space.start == cell.start) {
            space_index += 1;
            open = false;
            continue;
        }
        match words.last_mut().filter(|word| {
            open && (word.range().end == cell.start || cell.range().end == word.start)
        }) {
            Some(word) => {
                let (start, end) = (
                    word.start.min(cell.start),
                    word.range().end.max(cell.range().end),
                );
                *word = Cell {
                    start,
                    length: end - start,
                    max: cell.max,
                    ..*word
                };
            }
            None => words.push(*cell),
        }
        open = true;
    }
    words
}

struct Room {
    rect: Frame,
    before: f64,
    height: f64,
    baseline: f64,
    edges: Edges,
    padding: f64,
    stretches: bool,
}

impl Line {
    fn new(
        passage: &Passage,
        range: Range<usize>,
        visible: Range<usize>,
        shown: Option<Shown>,
        rtl: bool,
        edge: Edge,
        room: Room,
    ) -> Self {
        let Room {
            rect,
            before,
            height,
            baseline,
            edges,
            padding,
            stretches,
        } = room;
        let offset = passage.offset;
        let (width, inked) = shown
            .as_ref()
            .map_or((0., 0.), |line| (line.laid.width, line.ink()));
        let mut whole = Edges {
            left: 0.,
            right: width,
        };
        let mut ink = if inked <= 0. && edge == Edge::Right {
            whole
        } else {
            Edges {
                left: 0.,
                right: inked,
            }
        };
        let mut spaces = Vec::new();
        let mut raw = Vec::new();
        if let Some(line) = shown
            .as_ref()
            .filter(|line| stretches || line.laid.contains_rtl && line.kept == line.glyphs.len())
        {
            raw = measured(line, &visible, offset);
            let end = passage.ink_end(&visible);
            let shows = |cell: &&Cell| cell.start < end;
            whole = extent(&raw).unwrap_or(whole);
            ink = extent(raw.iter().filter(shows)).unwrap_or(if rtl {
                Edges {
                    left: whole.right,
                    right: whole.right,
                }
            } else {
                ink
            });
            if stretches {
                spaces = raw
                    .iter()
                    .filter(shows)
                    .filter(|cell| is_space(passage.unit(cell.start)))
                    .copied()
                    .collect();
            }
        }
        let free = edges.right - edges.left - (ink.right - ink.left);
        let gap = if spaces.is_empty() {
            0.
        } else {
            free.max(0.) / spaces.len() as f64
        };
        let shift = match edge {
            Edge::Right if spaces.is_empty() => edges.left + free - ink.left,
            Edge::Center => edges.left + (free / 2.).max(0.) - ink.left,
            _ => edges.left - ink.left,
        };
        let mut line = Self {
            range,
            visible,
            rect,
            baseline: before + baseline,
            offset,
            shown,
            rtl,
            edges,
            end: rect.x + rect.width - padding,
            shift,
            gaps: spaces.iter().map(|space| space.min).collect(),
            gap,
            ..Self::default()
        };
        let left = line.place(whole.left);
        line.used = Frame {
            x: left - padding,
            y: rect.y + before,
            width: line.place(whole.right) - left + padding * 2.,
            height,
        };
        if !spaces.is_empty() {
            line.words = words(&raw, &spaces)
                .into_iter()
                .filter_map(|word| {
                    let shown = passage.line(word.start, word.length, None, 0.)?;
                    let left = extent(&measured(&shown, &word.range(), offset))
                        .filter(|_| shown.laid.contains_rtl)
                        .map_or(0., |edges| edges.left);
                    Some(Word {
                        range: word.range(),
                        shown,
                        x: line.moved(word.min) - left,
                    })
                })
                .collect();
        }
        line
    }

    fn given(line: &Given, text: &Text, start: usize, top: f64) -> Self {
        let local = |range: &Range<usize>| range.start - start..range.end - start;
        let lifted = |frame: &Frame| Frame {
            y: frame.y - top,
            ..*frame
        };
        let range = local(&line.range);
        let ending = text.break_length(line.range.end).min(range.len());
        let cells = line.cells.iter().map(|cell| Cell {
            start: cell.start - start,
            ..*cell
        });
        Self {
            visible: range.start..range.end - ending,
            range,
            rect: lifted(&line.rect),
            used: lifted(&line.used),
            baseline: line.baseline,
            cells: OnceLock::from(cells.collect::<Vec<_>>()),
            carets: line
                .carets
                .iter()
                .map(|caret| (caret.0 - start, caret.1))
                .collect(),
            turned: line.turned.iter().map(local).collect(),
            ..Self::default()
        }
    }

    fn moved(&self, x: f64) -> f64 {
        x + self.shift + self.gaps.partition_point(|&start| start < x - 0.001) as f64 * self.gap
    }

    fn place(&self, x: f64) -> f64 {
        self.edges.clamp(self.moved(x))
    }

    pub fn words(&self) -> impl Iterator<Item = (&Range<usize>, f64)> {
        self.words.iter().map(|word| (&word.range, word.x))
    }

    pub fn pieces(&self) -> impl Iterator<Item = Part<'_>> {
        let whole = self
            .shown
            .iter()
            .filter(|_| self.words.is_empty())
            .map(|shown| Part {
                range: self.visible.clone(),
                shown,
                x: self.shift,
            });
        whole.chain(self.words.iter().map(|word| Part {
            range: word.range.clone(),
            shown: &word.shown,
            x: word.x,
        }))
    }

    pub fn cells(&self) -> &[Cell] {
        self.cells.get_or_init(|| {
            let mut cells: Vec<_> = self
                .shown
                .iter()
                .flat_map(|line| measured(line, &self.visible, self.offset))
                .map(|cell| cell.placed(|x| self.place(x)))
                .collect();
            let ending = self.newline(&cells);
            if self.rtl {
                cells.splice(0..0, ending);
            } else {
                cells.extend(ending);
            }
            cells
        })
    }

    fn newline(&self, cells: &[Cell]) -> Vec<Cell> {
        let place = extent(cells).map(|edges| if self.rtl { edges.left } else { edges.right });
        let start = place.unwrap_or(self.used.x + self.used.width / 2.);
        (self.visible.end..self.range.end)
            .map(|unit| {
                let is_last = unit + 1 == self.range.end;
                Cell {
                    start: unit,
                    length: 1,
                    min: start,
                    max: if self.rtl || !is_last {
                        start
                    } else {
                        start.max(self.end)
                    },
                    rtl: self.rtl,
                }
            })
            .collect()
    }

    pub fn cell(&self, at: usize) -> Option<&Cell> {
        self.cells().iter().find(|cell| cell.range().contains(&at))
    }

    pub fn hit(&self, x: f64) -> (usize, f64) {
        let cells = self.cells();
        let Some(cell) = cells.iter().find(|cell| x < cell.max).or(cells.last()) else {
            return (self.range.start, 0.);
        };
        let is_text = self.visible.contains(&cell.start) || x < cell.min;
        (cell.start, if is_text { cell.fraction(x) } else { 1. })
    }

    pub fn extent(&self, part: &Range<usize>) -> Option<(Range<usize>, f64, f64)> {
        self.cells()
            .iter()
            .filter(|cell| !common(&cell.range(), part).is_empty())
            .fold(None, |all, cell| {
                let range = cell.range();
                Some(match all {
                    Some((whole, min, max)) => (
                        range.start.min(whole.start)..range.end.max(whole.end),
                        cell.min.min(min),
                        cell.max.max(max),
                    ),
                    None => (range, cell.min, cell.max),
                })
            })
    }

    pub fn caret(&self, at: usize) -> Caret {
        let place = |x| self.place(x);
        let Some(line) = &self.shown else {
            let given = self.carets.iter().rfind(|caret| caret.0 <= at);
            let x = given.map_or_else(|| self.edges.clamp(self.shift), |caret| caret.1);
            return Caret {
                primary: x,
                secondary: x,
            };
        };
        let start = self.visible.start + self.offset;
        let caret = line_geometry::caret(
            &line.glyphs,
            line.kept,
            start as isize,
            self.visible.len() as isize,
            (at + self.offset) as isize,
        );
        Caret {
            primary: place(caret.primary),
            secondary: place(caret.secondary),
        }
    }

    pub fn right_to_left(&self) -> Vec<Range<usize>> {
        let Some(line) = &self.shown else {
            return self.turned.clone();
        };
        if !line.laid.contains_rtl {
            return Vec::new();
        }
        let glyphs = &line.glyphs;
        let mut runs = vec![line_geometry::Run::default(); glyphs.len()];
        let count = line_geometry::runs(glyphs, &mut runs).unwrap_or(0);
        let moved = |at: isize| at as usize - self.offset;
        runs[..count]
            .iter()
            .filter(|run| run.rtl)
            .map(|run| moved(run.location)..moved(run.location + run.length))
            .collect()
    }
}

#[derive(Clone)]
pub(super) struct Window {
    pub start: usize,
    pub top: f64,
    pub height: f64,
    pub lines: Arc<Vec<Line>>,
    reach: usize,
    end: usize,
    drops: Arc<Vec<(usize, f64)>>,
}

impl Window {
    const LENGTH: usize = 512;
    const MARGIN: usize = 256;

    pub fn line_at(&self, y: f64) -> &Line {
        &self.lines[self
            .lines
            .partition_point(|line| line.rect.y <= y)
            .saturating_sub(1)]
    }

    pub fn drop(&self, at: usize) -> f64 {
        self.drops
            .iter()
            .find(|item| item.0 == at)
            .map_or(0., |item| item.1)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Edit {
    pub location: usize,
    pub length: usize,
    pub delta: isize,
}

fn steady(blocks: &[Range<usize>], length: usize) -> Option<Range<usize>> {
    match blocks {
        [] => Some(0..0),
        [block] if block.start <= 1 && block.end >= length => {
            Some(block.start..block.end - length + 2)
        }
        _ => None,
    }
}

pub(super) struct Paragraph {
    pub windows: Vec<Window>,
    pub height: f64,
    pub used: Option<Frame>,
    pub first: bool,
    pub spaced: bool,
    pub blocks: Vec<Range<usize>>,
    style: ParagraphStyle,
    rtl: bool,
    pub leaned: Option<bool>,
}

impl Paragraph {
    pub fn new(
        text: &Text,
        range: Range<usize>,
        first: bool,
        settings: &Settings,
        previous: Option<(Arc<Self>, Edit)>,
        leaned: Option<bool>,
    ) -> Self {
        let mut setter = Setter::new(text, range, first, settings);
        if leaned == Some(true) {
            setter.style.alignment = Edge::Right;
        }
        let length = setter.range.len();
        let blocks = settings.blocks(&setter.range);
        let mut windows: Vec<Window> = Vec::new();
        let (mut height, mut start) = (0., 0);
        let previous = previous.filter(|(old, edit)| {
            let steady = steady(&blocks, length);
            old.first == first
                && old.style == setter.style
                && old.rtl == setter.rtl
                && steady.is_some()
                && steady == self::steady(&old.blocks, length.saturating_add_signed(-edit.delta))
        });
        while start < length {
            let mut stop = None;
            if let Some((old, edit)) = &previous {
                let old = &old.windows;
                let after = start > edit.location + edit.length;
                let from = if after {
                    start.saturating_add_signed(-edit.delta)
                } else {
                    start
                };
                let index = old.partition_point(|window| window.start < from);
                if let Some(window) = old.get(index).filter(|window| {
                    window.start == from && (after || from + window.reach < edit.location)
                }) {
                    let kept = if after {
                        &old[index..]
                    } else {
                        std::slice::from_ref(window)
                    };
                    for window in kept {
                        windows.push(Window {
                            start: window.start + start - from,
                            top: height,
                            ..window.clone()
                        });
                        height += window.height;
                    }
                    if after {
                        break;
                    }
                    start += window.end;
                    continue;
                }
                let place = |window: &Window| window.start.saturating_add_signed(edit.delta);
                let next = old.partition_point(|window| {
                    place(window) <= start.max(edit.location + edit.length)
                });
                stop = old.get(next).map(|window| place(window) - start);
            }
            let window = setter.window(start, height, stop);
            height += window.height;
            start += window.end;
            windows.push(window);
        }
        let used = windows
            .iter()
            .flat_map(|window| {
                window.lines.iter().map(|line| Frame {
                    y: line.used.y + window.top,
                    ..line.used
                })
            })
            .fold(None, |all, line| Some(union(all, line)));
        Self {
            windows,
            height,
            used,
            first,
            spaced: setter.style.before != 0.,
            blocks,
            style: setter.style,
            rtl: setter.rtl,
            leaned,
        }
    }

    pub fn given(text: &Text, range: Range<usize>, lines: &[Given]) -> Self {
        let (first, last) = (&lines[0].rect, &lines[lines.len() - 1].rect);
        let height = last.y + last.height - first.y;
        let drops = text.runs(range.clone()).filter_map(|(run, style)| {
            style
                .attachment
                .map(|item| run.map(move |at| (at - range.start, item.offset)))
        });
        let drops = Arc::new(drops.flatten().collect());
        let lines = lines
            .iter()
            .map(|line| Line::given(line, text, range.start, first.y));
        Self {
            windows: vec![Window {
                start: 0,
                top: 0.,
                height,
                lines: Arc::new(lines.collect()),
                reach: range.len(),
                end: range.len(),
                drops,
            }],
            height,
            used: None,
            first: false,
            spaced: false,
            blocks: Vec::new(),
            style: ParagraphStyle::default(),
            rtl: false,
            leaned: None,
        }
    }

    pub fn window_at(&self, y: f64) -> &Window {
        &self.windows[self
            .windows
            .partition_point(|window| window.top <= y)
            .saturating_sub(1)]
    }
}

struct Setter<'a> {
    text: &'a Text,
    range: Range<usize>,
    contents: usize,
    first: bool,
    settings: &'a Settings,
    style: ParagraphStyle,
    rtl: bool,
}

impl<'a> Setter<'a> {
    fn new(text: &'a Text, range: Range<usize>, first: bool, settings: &'a Settings) -> Self {
        let mut style = text
            .style(range.start)
            .map(|style| style.paragraph)
            .unwrap_or_default();
        let contents = text.paragraph(range.start).1 - range.start;
        let rtl = style.base.unwrap_or_else(|| {
            starts_right_to_left(&text.string(range.start..range.start + contents))
        });
        if text.numbered && style.alignment == Edge::Natural && rtl {
            style.alignment = Edge::Right;
        }
        Self {
            text,
            range,
            contents,
            first,
            settings,
            style,
            rtl,
        }
    }

    fn window(&self, start: usize, top: f64, stop: Option<usize>) -> Window {
        let mut reach = Window::LENGTH + Window::MARGIN;
        loop {
            if let Some(window) = self.fitting(start, top, stop, reach.min(self.contents - start)) {
                return window;
            }
            reach *= 2;
        }
    }

    fn fitting(&self, start: usize, top: f64, stop: Option<usize>, reach: usize) -> Option<Window> {
        let whole = start + reach == self.contents;
        let end =
            stop.filter(|&stop| stop < reach)
                .unwrap_or(if whole { reach } else { Window::LENGTH });
        let first = self.range.start + start;
        let passage = Passage::new(self.text, first..first + reach, start == 0, self.rtl);
        let length = self.range.len();
        let mut lines: Vec<Line> = Vec::new();
        let (mut at, mut y) = (0, 0.);
        let mut add = |visible: Range<usize>, taken: usize, last: bool| {
            let next = visible.start + taken;
            let line = self.line(&passage, start, visible, taken, last, y);
            y = line.rect.y + line.rect.height;
            lines.push(line);
            next
        };
        while at < end {
            let opens = start + at == 0;
            let edges =
                self.settings
                    .edges(&self.settings.rect(0., first + at), &self.style, opens);
            let count = if self.settings.one_line {
                reach
            } else {
                passage.count(at, edges.right - edges.left, self.style.start(opens))
            };
            if !whole && at + count >= reach {
                return None;
            }
            let ending = (at..at + count).position(|unit| breaks_line(passage.unit(unit)));
            at = if let Some(length) = ending {
                let taken = if self.settings.one_line {
                    self.range.len()
                } else {
                    length + 1
                };
                add(
                    at..at + length,
                    taken,
                    start + at + length + 1 == self.range.len(),
                )
            } else {
                let last = whole && at + count == reach;
                add(
                    at..at + count,
                    if last { length - start - at } else { count },
                    last,
                )
            };
        }
        if whole && at >= reach && start + at < length {
            at = add(at..at, length - start - at, true);
        }
        Some(Window {
            start,
            top,
            reach: if whole { length - start } else { reach },
            end: at,
            height: y,
            lines: Arc::new(lines),
            drops: Arc::new(
                passage
                    .items
                    .iter()
                    .map(|item| (item.0, item.1.drop()))
                    .collect(),
            ),
        })
    }

    fn line(
        &self,
        passage: &Passage,
        start: usize,
        visible: Range<usize>,
        length: usize,
        last: bool,
        y: f64,
    ) -> Line {
        let (settings, style) = (self.settings, &self.style);
        let terminated = length > visible.len();
        let opens = start + visible.start == 0;
        let character = self.range.start + start + visible.start;
        let room = settings.edges(&settings.rect(0., character), style, opens);
        let shown = passage.line(
            visible.start,
            visible.len(),
            settings.one_line.then_some(room.right - room.left),
            style.start(opens),
        );
        let unstyled = || {
            self.text.style(character).map_or_else(
                || Height::of(&settings.plain),
                |style| Height::of(&style.font),
            )
        };
        let height = shown
            .as_ref()
            .map_or_else(unstyled, |line| self.height(passage, line, &visible));
        let (body, baseline) = height.line(style, !last || terminated);
        let before = if opens {
            settings.before(style, self.first, character)
        } else {
            0.
        };
        let after = if last && terminated {
            settings.after(style, self.range.end - 1)
        } else {
            0.
        };
        let rect = Frame {
            y,
            ..settings.rect(before + body + after, character)
        };
        let room = Room {
            rect,
            before,
            height: body,
            baseline: if shown.is_some() { baseline } else { body },
            edges: settings.edges(&rect, style, opens),
            padding: settings.padding,
            stretches: style.justified && !last && !terminated,
        };
        Line::new(
            passage,
            visible.start..visible.start + length,
            visible,
            shown,
            self.rtl,
            style.edge(),
            room,
        )
    }

    fn height(&self, passage: &Passage, line: &Shown, visible: &Range<usize>) -> Height {
        let mut last = isize::MIN;
        let fonts = line
            .glyphs
            .iter()
            .filter(|glyph| std::mem::replace(&mut last, glyph.style) != glyph.style)
            .filter_map(|glyph| {
                let style = passage.style(glyph.style).or_else(|| passage.style(0))?;
                (glyph.style < 0 || style.attachment.is_none()).then(|| Height::of(&style.font))
            });
        let items = passage
            .items
            .iter()
            .filter(|item| visible.contains(&item.0))
            .map(|item| Height::attachment(&item.1));
        fonts
            .chain(items)
            .reduce(Height::union)
            .unwrap_or_else(|| Height::of(&self.settings.plain))
    }
}
