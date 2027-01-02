use super::{
    FirstLineIndent, LineGrid, MeasuredLine, PlacedLine, TextAlignment, TextFlow,
    block_layout::{Backdrop, Block, Options},
    editor::{self, Font},
    line_fit::{self, Reading, Shaped, index_at},
    line_geometry::{self, Laid, Paragraph, Placed, Question},
    stack::{self, Stack},
};
use loom_text_tools::composed_starts;
pub mod flow;
pub mod walk;
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Letter {
    pub location: isize,
    pub length: isize,
    pub advance: f64,
    pub color: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub end: isize,
    pub style: isize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub ascent: f64,
    pub descent: f64,
    pub leading: f64,
    pub kern: f64,
    pub width: f64,
    pub font: isize,
    pub attached: bool,
    pub token: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub location: isize,
    pub length: isize,
    pub width: f64,
    pub trailing: f64,
    pub ascent: f64,
    pub descent: f64,
    pub leading: f64,
    pub x: f64,
    pub y: f64,
    pub cut_start: isize,
    pub cut_end: isize,
    pub logical: isize,
    pub glyphs: usize,
    pub runs: usize,
    pub contains_rtl: bool,
    pub starts_rtl: bool,
    pub cut: bool,
    pub boxed: bool,
    pub marked: bool,
}

#[derive(Clone, Default)]
pub struct Line {
    pub row: Row,
    clusters: Vec<Shaped>,
    levels: Vec<isize>,
    pub placed: Vec<Placed>,
    rtl: bool,
}

impl Line {
    fn ink(&self) -> f64 {
        self.row.width - self.row.trailing
    }

    fn set(&mut self, laid: Laid) {
        self.row.set(laid);
        self.rtl = laid.reads_rtl;
        if !laid.ordered {
            self.levels.clear();
        }
        if laid.kept < 0 {
            self.placed.clear();
        }
    }
}

impl Row {
    fn set(&mut self, laid: Laid) {
        (self.width, self.trailing, self.logical) = (laid.width, laid.trailing, laid.kept);
        (self.contains_rtl, self.starts_rtl) = (laid.contains_rtl, laid.starts_rtl);
    }
}

struct Read {
    row: Row,
    laid: Laid,
    levels: Vec<isize>,
    moved: Vec<Shaped>,
    indices: Range<usize>,
}

pub struct Mark<'a> {
    pub line: &'a Line,
    pub looks: &'a [Look],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wanted {
    pub start: isize,
    pub length: isize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missing {
    Letters(Wanted),
    Mark { at: isize, styled: bool },
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Ask {
    pub start: isize,
    pub length: isize,
    pub width: f64,
    pub height: f64,
    pub spacing: f64,
    pub lift: f64,
    pub indent: f64,
    pub reserve: f64,
    pub above: isize,
    pub stack: Stack,
    pub alignment: u8,
    pub truncation: u8,
    pub cuts_only_when_text_remains: bool,
    pub keeps_widest_line: bool,
    pub breaks_clusters: bool,
    pub natural: bool,
    pub indents_from_right: bool,
    pub fixed: bool,
    pub fixed_baseline: f64,
}

impl Ask {
    pub fn place(&self, lines: &[MeasuredLine], put: impl FnMut(PlacedLine)) -> (f64, f64) {
        let grid = if self.fixed {
            LineGrid::field_line(self.height, self.fixed_baseline)
        } else {
            LineGrid::new(self.height, self.spacing, self.lift)
        };
        let indent = FirstLineIndent::new(self.indent, self.width, self.indents_from_right);
        let flow = TextFlow::measure(lines, grid, self.width, indent, self.above == 0);
        let alignment = match self.alignment {
            0 => TextAlignment::Start,
            1 => TextAlignment::Centre,
            _ => TextAlignment::End,
        };
        flow.place(alignment, self.natural).for_each(put);
        flow.size()
    }
}

#[derive(Default)]
pub struct Stacked {
    pub lines: Vec<Line>,
    pub width: f64,
    pub height: f64,
    pub truncated: bool,
    pub has_source: bool,
    pub boxes: Vec<Backdrop>,
    pub box_width: f64,
    pub keeps: line_fit::Widths,
}

type Reshaped = HashMap<(isize, isize), Arc<[Shaped]>>;

#[derive(Default)]
struct Progress {
    ask: Ask,
    laid: walk::Lines<Line>,
    balanced: Option<f64>,
    filled: bool,
    kept: Option<Vec<(isize, isize, Option<f64>)>>,
    size: f64,
    checked: usize,
}

struct Flowing {
    ask: Ask,
    options: Options,
    blocks: Vec<Block>,
    laid: flow::Flowed<Line>,
}

const WHITE: u8 = 1;
const TAB: u8 = 2;
const COMPOSED: u8 = 4;

#[inline]
fn whitespace(unit: u16) -> bool {
    if unit < 128 {
        matches!(unit, 0x09..=0x0d | 0x20)
    } else {
        char::from_u32(unit.into()).is_some_and(char::is_whitespace)
    }
}

fn starts(class: &u8) -> bool {
    class & COMPOSED != 0
}

fn class(unit: u16) -> u8 {
    u8::from(whitespace(unit)) * WHITE + u8::from(unit == 9) * TAB
}

pub struct Label {
    classes: Vec<u8>,
    unlike: Vec<(usize, usize)>,
    spans: Vec<Span>,
    looks: Vec<Look>,
    fonts: Vec<Font>,
    clusters: Vec<Shaped>,
    readings: Vec<Reading>,
    tabs: bool,
    reshaped: Mutex<Reshaped>,
    progress: Mutex<Option<Progress>>,
    flowing: Mutex<Option<Flowing>>,
}

pub struct Source<'a> {
    pub units: &'a [u16],
    pub spans: &'a [Span],
    pub looks: &'a [Look],
    pub fonts: Vec<Font>,
    pub breaks: Option<&'a [isize]>,
    pub readings: &'a [Reading],
}

impl Label {
    pub fn open(source: Source) -> Option<Self> {
        let (units, breaks) = (source.units, source.breaks);
        let label = Self::unshaped(source);
        let letters = label.letters(0, units);
        label.finished(&letters, units, breaks)
    }

    fn unshaped(source: Source) -> Self {
        let Source {
            units,
            spans,
            looks,
            fonts,
            readings,
            ..
        } = source;
        let mut classes: Vec<u8> = units.iter().map(|&unit| class(unit)).collect();
        let mut unlike = Vec::new();
        composed_starts(
            units,
            |start| classes[start] |= COMPOSED,
            |at, length| unlike.push((at, length)),
        );
        unlike.sort_unstable();
        Self {
            classes,
            unlike,
            spans: spans.to_vec(),
            looks: looks.to_vec(),
            fonts,
            clusters: Vec::new(),
            readings: readings.to_vec(),
            tabs: false,
            reshaped: Default::default(),
            progress: Default::default(),
            flowing: Default::default(),
        }
    }

    fn finished(
        mut self,
        letters: &[Letter],
        units: &[u16],
        breaks: Option<&[isize]>,
    ) -> Option<Self> {
        self.clusters = self.shape(letters);
        self.tabs = line_fit::prepare(&mut self.clusters, units, breaks)?;
        Some(self)
    }

    pub fn len(&self) -> isize {
        self.classes.len() as isize
    }

    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }

    pub fn tabs(&self) -> bool {
        self.tabs
    }

    pub fn looks(&self) -> &[Look] {
        &self.looks
    }

    fn look(&self, style: isize) -> Look {
        usize::try_from(style).ok().and_then(|style| self.looks.get(style)).copied().unwrap_or_default()
    }

    fn alike(&self, first: isize, second: isize) -> bool {
        let (first, second) = (self.look(first), self.look(second));
        !first.attached
            && !second.attached
            && (first.font, first.kern) == (second.font, second.kern)
    }

    fn letters(&self, start: isize, units: &[u16]) -> Vec<Letter> {
        let end = start + units.len() as isize;
        let mut letters = Vec::with_capacity(units.len());
        let (mut at, mut first) = (start, self.spans.partition_point(|run| run.end <= start));
        while let Some(run) = self.spans.get(first).filter(|_| at < end) {
            let look = self.look(run.style);
            let mut last = first;
            while self.spans[last].end < end
                && self
                    .spans
                    .get(last + 1)
                    .is_some_and(|next| self.alike(run.style, next.style))
            {
                last += 1;
            }
            let stop = end.min(self.spans[last].end);
            let Some(part) = units.get((at - start) as usize..(stop - start) as usize) else {
                break;
            };
            if look.attached {
                letters.push(Letter {
                    location: at,
                    length: stop - at,
                    advance: look.width,
                    color: false,
                });
            } else if let Some(font) = self.fonts.get(look.font as usize) {
                let shaped = editor::letters(&String::from_utf16_lossy(part), font, look.kern);
                letters.extend(shaped.into_iter().map(
                    |editor::Letter {
                         start,
                         length,
                         advance,
                         color,
                     }| Letter {
                        location: at + start as isize,
                        length: length as isize,
                        advance,
                        color,
                    },
                ));
            }
            (at, first) = (stop, last + 1);
        }
        letters
    }

    fn shape(&self, letters: &[Letter]) -> Vec<Shaped> {
        let mut clusters: Vec<Shaped> = Vec::with_capacity(letters.len());
        let mut span = 0;
        let mut cached: Option<(isize, Look)> = None;
        for letter in letters {
            let place = usize::try_from(letter.location)
                .ok()
                .zip(usize::try_from(letter.length).ok())
                .filter(|&(_, length)| length > 0)
                .and_then(|(start, length)| self.classes.get(start..start.checked_add(length)?));
            let Some(classes) = place else { continue };
            if self.spans.get(span).is_none_or(|run| run.end <= letter.location)
                || span > 0 && self.spans[span - 1].end > letter.location
            {
                span = self.spans.partition_point(|run| run.end <= letter.location);
            }
            let Some(run) = self.spans.get(span) else { continue };
            let look = match cached {
                Some((style, look)) if style == run.style => look,
                _ => {
                    let look = self.look(run.style);
                    cached = Some((run.style, look));
                    look
                }
            };
            let is_tab = classes[0] & TAB != 0;
            let advance = if is_tab && !look.attached {
                0.
            } else {
                letter.advance
            };
            if let Some(last) = clusters.last_mut() {
                last.joins = if last.style == run.style {
                    (!look.attached).into()
                } else {
                    self.alike(last.style, run.style).into()
                };
            }
            let is_white = if classes.len() == 1 {
                classes[0] & WHITE != 0
            } else {
                classes.iter().all(|&class| class & WHITE != 0)
            };
            clusters.push(Shaped {
                location: letter.location,
                length: letter.length,
                style: run.style,
                advance,
                whitespace: is_white.into(),
                tab: (is_tab && classes.len() == 1).into(),
                token: look.token.into(),
                color: letter.color.into(),
                ..Shaped::default()
            });
        }
        clusters
    }

    fn supply(&self, wanted: Wanted, letters: &[Letter]) {
        let shaped = self.shape(letters).into();
        self.reshaped().insert((wanted.start, wanted.length), shaped);
    }

    pub fn reshape(&self, wanted: Wanted, units: &[u16]) {
        let Wanted { start, length } = wanted;
        if let Some(part) = units
            .get(start as usize..)
            .and_then(|rest| rest.get(..length as usize))
        {
            self.supply(wanted, &self.letters(start, part));
        }
    }

    fn reshaped(&self) -> std::sync::MutexGuard<'_, Reshaped> {
        self.reshaped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn metrics(&self, clusters: &[Shaped], more: &[Look]) -> (f64, f64, f64) {
        let own = self.looks.len() as isize;
        let mut found: Option<(f64, f64, f64)> = None;
        let mut last = -1;
        for cluster in clusters {
            if cluster.style == last {
                continue;
            }
            last = cluster.style;
            let look = if cluster.style < own {
                self.look(cluster.style)
            } else {
                more.get((cluster.style - own) as usize).copied().unwrap_or_default()
            };
            found = Some(found.map_or((look.ascent, look.descent, look.leading), |(ascent, descent, leading)| {
                (ascent.max(look.ascent), descent.max(look.descent), leading.max(look.leading))
            }));
        }
        found.unwrap_or_default()
    }

    fn read_range(
        &self,
        source: &[Shaped],
        first: usize,
        end: usize,
        start: isize,
        taken: isize,
        placed: &mut [Placed],
        keep_levels: bool,
    ) -> Option<Read> {
        let count = end - first;
        let line = &source[first..end];
        let mut level_stack = [0isize; 128];
        let mut level_heap = Vec::new();
        let use_heap = !self.readings.is_empty() && count > level_stack.len();
        let levels_buf = if self.readings.is_empty() {
            &mut [][..]
        } else if use_heap {
            level_heap.resize(count, 0);
            level_heap.as_mut_slice()
        } else {
            &mut level_stack[..count]
        };
        let mut moved = if self.tabs && line.iter().any(|c| c.tab != 0) {
            line.to_vec()
        } else {
            Vec::new()
        };
        let found = line_geometry::read_range(
            source,
            &self.readings,
            first,
            end,
            start,
            levels_buf,
            &mut moved,
            placed,
            true,
        );
        if found.splits_run {
            return None;
        }
        let indices = found.first..found.first + found.count;
        let levels = if keep_levels && found.line.ordered {
            if use_heap {
                level_heap.truncate(found.count);
                level_heap
            } else {
                level_stack[..found.count].to_vec()
            }
        } else {
            Vec::new()
        };
        moved.truncate(found.count);
        let (ascent, descent, leading) = self.metrics(&source[indices.clone()], &[]);
        let glyphs = if found.line.kept < 0 { 0 } else { found.count.min(placed.len()) };
        let mut row = Row { location: start, length: taken, ascent, descent, leading, glyphs, ..Default::default() };
        row.set(found.line);
        Some(Read { row, laid: found.line, levels, moved, indices })
    }

    pub fn taken(&self, start: isize, count: isize) -> isize {
        count.min(self.len().saturating_sub(start)).max(0)
    }

    fn shaped<T>(
        &self,
        start: isize,
        count: isize,
        mut read: impl FnMut(&[Shaped], isize) -> Option<T>,
    ) -> Result<T, Missing> {
        let taken = self.taken(start, count);
        let own = if taken == 0 { &[] } else { &self.clusters[..] };
        if let Some(found) = read(own, taken) {
            return Ok(found);
        }
        let wanted = Wanted { start, length: taken };
        let shaped = self.reshaped().get(&(start, taken)).cloned().ok_or(Missing::Letters(wanted))?;
        read(&shaped, taken).ok_or(Missing::Letters(wanted))
    }

    pub fn line(&self, start: isize, count: isize, draws: bool) -> Result<Line, Missing> {
        self.shaped(start, count, |source, taken| {
            let first = index_at(source, start);
            let end = index_at(source, start.saturating_add(taken)).max(first);
            if line_fit::splits(source, first) || line_fit::splits(source, end) {
                return None;
            }
            let len = end - first;
            let mut placed = vec![Placed::default(); if draws { len } else { 0 }];
            let read = self.read_range(source, first, end, start, taken, &mut placed, true)?;
            let clusters = if read.moved.is_empty() { source[read.indices].to_vec() } else { read.moved };
            let mut line = Line { row: read.row, clusters, levels: read.levels, placed, rtl: false };
            line.set(read.laid);
            Some(line)
        })
    }

    pub fn keeps(&self, start: isize, count: isize, width: f64) -> Option<line_fit::Widths> {
        let ends = [start.saturating_add(self.taken(start, count))];
        line_fit::widths(&self.clusters, index_at(&self.clusters, start), &ends, width)
    }

    pub fn found(&self, question: Question, shaped: &[Shaped]) -> line_geometry::Found {
        let text = Paragraph { clusters: &self.clusters, parts: &self.readings, length: self.len(), shaped };
        line_geometry::found(text, question, &mut [], &mut [], &mut [])
    }

    fn fit(&self, start: isize, width: f64, wraps: bool) -> Result<line_geometry::Found, Missing> {
        let mut question = Question { start, width, wraps, ..Default::default() };
        let mut shaped: Option<Arc<[Shaped]>> = None;
        loop {
            let found = self.found(question, shaped.as_deref().unwrap_or_default());
            if !found.reshape {
                return Ok(found);
            }
            let wanted = Wanted { start, length: found.length };
            shaped = Some(
                self.reshaped()
                    .get(&(start, found.length))
                    .cloned()
                    .ok_or(Missing::Letters(wanted))?,
            );
            (question.reshaped, question.covered, question.limit) = (true, found.length, found.end);
        }
    }

    fn count(&self, start: isize, width: f64) -> Result<isize, Missing> {
        Ok(self.fit(start, width, true)?.length)
    }

    pub fn cluster_length(&self, start: isize, width: f64) -> Result<isize, Missing> {
        Ok(self.fit(start, width, false)?.length)
    }

    fn cluster_end(&self, start: isize, width: f64) -> Result<isize, Missing> {
        Ok(start + (self.fit(start, width, false)?.length - 1).max(0))
    }

    fn composed(&self, start: isize) -> isize {
        let at = (start as usize).min(self.classes.len().saturating_sub(1));
        if let Ok(found) = self.unlike.binary_search_by_key(&at, |&(at, _)| at) {
            return self.unlike[found].1 as isize;
        }
        let first = self.classes.get(..=at).and_then(|before| before.iter().rposition(starts)).unwrap_or(0);
        let after = self.classes.get(at + 1..).unwrap_or_default();
        let end = after.iter().position(starts).map_or(self.classes.len(), |next| at + 1 + next);
        (end - first) as isize
    }

    pub fn cut(&self, line: &Line, width: f64, mark: &Mark, truncation: u8) -> Line {
        let own = self.looks.len() as isize;
        let capacity = line.clusters.len() + mark.line.clusters.len();
        let mut clusters = vec![Shaped::default(); capacity];
        let mut levels = vec![0; if line.levels.is_empty() { 0 } else { capacity }];
        let mut placed = vec![Placed::default(); capacity];
        let kept = line_geometry::Kept { clusters: &mut clusters, levels: &mut levels, placed: &mut placed };
        let source = line_geometry::Line {
            clusters: &line.clusters,
            levels: &line.levels,
            rtl: line.rtl,
            location: line.row.location,
            length: line.row.length,
        };
        let marked = line_geometry::Mark { clusters: &mark.line.clusters, styles: own };
        let Some(clip) = line_geometry::cut(source, marked, width - mark.line.row.width, truncation, kept) else {
            return line.clone();
        };
        clusters.truncate(clip.count);
        levels.truncate(clip.count);
        placed.truncate(clip.count);
        let (ascent, descent, leading) = self.metrics(&clusters, mark.looks);
        let row = Row {
            ascent,
            descent,
            leading,
            cut: true,
            cut_start: clip.start,
            cut_end: clip.end,
            ..line.row
        };
        let mut cut = Line { row, clusters, levels, placed, rtl: false };
        cut.set(clip.line);
        cut
    }

    pub fn stack<'a>(
        &self,
        ask: Ask,
        mark: impl FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
    ) -> Result<Option<Stacked>, Missing> {
        self.stack_lines(ask, true, &mut [], mark)
    }

    pub fn stack_lines<'a>(
        &self,
        ask: Ask,
        draws: bool,
        kept: &mut [Row],
        mut mark: impl FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
    ) -> Result<Option<Stacked>, Missing> {
        let Ask { width, height, spacing, lift, stack, alignment, truncation, .. } = ask;
        if ask.length >= 0 {
            let line = self.line(ask.start, ask.length, draws)?;
            let mut line = self.cut(&line, width, &mark(0, true)?, truncation);
            if !draws {
                line.placed.clear();
            }
            return Ok(Some(Stacked { width: line.row.width, lines: vec![line], truncated: true, ..Default::default() }));
        }
        let stacking = stack.stacking(alignment, height, spacing, lift);
        let page = ask.cuts_only_when_text_remains && ask.keeps_widest_line && stacking.composes;
        let has_room = if ask.cuts_only_when_text_remains { !width.is_nan() } else { width > 0. && width.is_finite() };
        if !has_room || (self.is_empty() && !page) {
            return Ok(None);
        }
        let held = self.progress().take().filter(|held| held.ask == ask);
        let mut progress = held.unwrap_or_else(|| Progress { ask, ..Progress::default() });
        let sized = self.fill(&mut progress, stacking, draws, &mut mark).and_then(|()| {
            if page {
                return Ok(None);
            }
            let widest = progress.laid.lines.iter().fold(0f64, |widest, line| widest.max(line.ink().ceil()));
            if !ask.keeps_widest_line && stack.mode != stack::SINGLE && widest > 0. {
                self.size(&mut progress, widest, width).map(Some)
            } else {
                Ok(Some(widest))
            }
        });
        let widest = match sized {
            Ok(widest) => widest,
            Err(missing) => {
                *self.progress() = Some(progress);
                return Err(missing);
            }
        };
        let walk::Lines { mut lines, truncated, source } = progress.laid;
        if lines.is_empty() && !(page && ask.start == self.len()) {
            return Ok(None);
        }
        let (width, height) = if let Some(widest) = widest {
            for (index, line) in lines.iter_mut().enumerate() {
                let turned = if index as isize + 1 == stacking.contains_at {
                    line.row.contains_rtl
                } else {
                    line.row.starts_rtl
                };
                let rtl = stacking.ltr != stacking.rtl && turned;
                let flush = if rtl { stacking.rtl } else { stacking.ltr };
                line.row.x = if stacking.skip_leading && flush == 0. {
                    0.
                } else {
                    ((widest - line.ink()) * flush).max(0.)
                };
                line.row.y = index as f64 * stacking.advance + stacking.first;
            }
            (widest, lines.len() as f64 * stacking.advance)
        } else {
            let measures: Vec<_> = kept.iter().chain(lines.iter().map(|line| &line.row))
                .map(|row| MeasuredLine { width: row.width - row.trailing, right_to_left: row.contains_rtl })
                .collect();
            let mut rows = kept.iter_mut().chain(lines.iter_mut().map(|line| &mut line.row));
            ask.place(&measures, |place| {
                if let Some(row) = rows.next() {
                    (row.x, row.y) = (place.x, place.baseline);
                }
            })
        };
        let has_source = ask.cuts_only_when_text_remains && source.is_some();
        if has_source {
            if let Some(source) = source {
                lines.push(source);
            }
        }
        Ok(Some(Stacked { lines, width, height, truncated, has_source, ..Default::default() }))
    }

    pub fn flow<'a>(
        &self,
        ask: Ask,
        options: &Options,
        blocks: &[Block],
        mark: impl FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
    ) -> Result<Stacked, Missing> {
        self.flow_lines(ask, options, blocks, true, mark)
    }

    pub fn flow_lines<'a>(
        &self,
        ask: Ask,
        options: &Options,
        blocks: &[Block],
        draws: bool,
        mut mark: impl FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
    ) -> Result<Stacked, Missing> {
        let held = || self.flowing.lock().unwrap_or_else(PoisonError::into_inner);
        let known = held().take().filter(|held| held.ask == ask && held.options == *options && held.blocks == blocks);
        let mut laid = known.map_or_else(|| flow::Flowed::new(options, blocks), |held| held.laid);
        let mut source = Clusters { label: self, mark: &mut mark, held: None, draws };
        if let Err(missing) = flow::flow(&mut source, options, blocks, ask.reserve, ask.truncation, &mut laid) {
            *held() = Some(Flowing { ask, options: *options, blocks: blocks.to_vec(), laid });
            return Err(missing);
        }
        let flow::Flowed { rows, boxes, truncated, source, flow } = laid;
        let mut lines: Vec<Line> = rows.into_iter().map(|row| {
            let flow::Row { mut line, x, y, boxed, marked } = row;
            (line.row.x, line.row.y, line.row.boxed, line.row.marked) = (x, y, boxed, marked);
            if marked || !draws {
                line.placed.clear();
            }
            line
        }).collect();
        let has_source = options.quote && source.is_some();
        if has_source {
            if let Some(mut source) = source {
                if !draws {
                    source.placed.clear();
                }
                lines.push(source);
            }
        }
        Ok(Stacked { lines, width: flow.width, height: flow.height, truncated, has_source, boxes, box_width: flow.box_width, ..Default::default() })
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Option<Progress>> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fill<'a>(
        &self,
        progress: &mut Progress,
        stacking: stack::Stacking,
        draws: bool,
        mark: &mut impl FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
    ) -> Result<(), Missing> {
        if progress.filled {
            return Ok(());
        }
        let Ask { width, truncation, start, above, indent, cuts_only_when_text_remains, .. } = progress.ask;
        let balances = truncation == walk::BALANCE;
        let mut source = Clusters { label: self, mark, held: None, draws };
        let width = match progress.balanced {
            Some(width) => width,
            None if balances && stacking.ends_at <= 0 => walk::balanced(&mut source, width)?,
            None => width,
        };
        progress.balanced = Some(width);
        let room = walk::Room {
            width,
            truncation: if balances { 0 } else { truncation },
            hard_breaks: true,
            start,
            done: above,
            indent,
            cuts_only_when_text_remains,
        };
        walk::stack(&mut source, stacking, room, &mut progress.laid)?;
        progress.filled = true;
        Ok(())
    }

    fn size(&self, progress: &mut Progress, natural: f64, width: f64) -> Result<f64, Missing> {
        let widest = if self.tabs || width >= f64::MAX { natural } else { width };
        if progress.kept.is_none() {
            progress.size = natural;
        }
        let kept = progress.kept.get_or_insert_with(|| {
            let lines = progress.laid.lines.iter().filter(|line| !line.row.cut);
            lines
                .map(|line| {
                    let at = if width == 0. { f64::from_bits(1) } else { width };
                    let room = self
                        .keeps(line.row.location, line.row.length, at)
                        .map(|widths| (widths.lower.max(f64::from_bits(1)), widths.upper))
                        .filter(|&(lower, upper)| lower < upper)
                        .map(|(lower, _)| width.min(lower.ceil()));
                    (line.row.location, line.row.length, room)
                })
                .collect()
        });
        while let Some(&(location, length, room)) = kept.get(progress.checked) {
            let room = room.unwrap_or(widest);
            if room > progress.size && self.count(location, progress.size)? != length {
                (progress.size, progress.checked) = (room, 0);
            } else {
                progress.checked += 1;
            }
        }
        Ok(progress.size)
    }
}

struct Clusters<'s, 'a, F> {
    label: &'s Label,
    mark: &'s mut F,
    held: Option<Mark<'a>>,
    draws: bool,
}

impl<'a, F> walk::LineSource for Clusters<'_, 'a, F>
where
    F: FnMut(isize, bool) -> Result<Mark<'a>, Missing>,
{
    type Line = Line;
    type Stop = Missing;

    fn len(&self) -> isize {
        self.label.len()
    }

    fn suggested(&mut self, start: isize, width: f64) -> Result<isize, Missing> {
        self.label.count(start, width)
    }

    fn cluster_end(&mut self, start: isize, width: f64) -> Result<isize, Missing> {
        self.label.cluster_end(start, width)
    }

    fn composed(&mut self, start: isize) -> isize {
        self.label.composed(start)
    }

    fn paragraph(&mut self, start: isize) -> Result<(isize, isize), Missing> {
        let fit = self.label.fit(start, f64::INFINITY, true)?;
        let end = fit.first + fit.count;
        let hard = self.label.clusters.get(end.wrapping_sub(1)).filter(|_| fit.count > 0);
        let length = self.len();
        Ok(hard.filter(|cluster| cluster.hard != 0).map_or((length, length), |cluster| {
            (cluster.location, cluster.location + cluster.length)
        }))
    }

    fn line(&mut self, start: isize, count: isize) -> Result<Line, Missing> {
        self.label.line(start, count, self.draws)
    }

    fn mark(&mut self, at: isize, styled: bool) -> Result<f64, Missing> {
        let mark = (self.mark)(at, styled)?;
        let width = mark.line.row.width;
        self.held = Some(mark);
        Ok(width)
    }

    fn cut(&mut self, line: &Line, room: f64, truncation: u8) -> Result<Option<Line>, Missing> {
        Ok(self.held.as_ref().map(|mark| {
            let mut cut = self.label.cut(line, room, mark, truncation);
            if !self.draws {
                cut.placed.clear();
            }
            cut
        }))
    }

    fn marked(&mut self) -> Result<Line, Missing> {
        Ok(self.held.as_ref().map_or_else(Line::default, |mark| {
            let mut line = mark.line.clone();
            if !self.draws {
                line.placed.clear();
            }
            line
        }))
    }

    fn refuses(&self, mark: f64, room: f64) -> bool {
        mark > room
    }

    fn contains_rtl(&self, line: &Line) -> bool {
        line.row.contains_rtl
    }

    fn measure(&self, line: &Line) -> walk::Measure {
        let Row { location, length, width, trailing, .. } = line.row;
        walk::Measure { start: location, length, width, trailing }
    }
}

#[cfg(test)]
mod tests;
