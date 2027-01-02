use super::{
    lines::{Edges, Edit, Given, Height, Line, Paragraph, Window, common, union},
    selection::Typing,
    source::{Edge, Font, ParagraphStyle, Style, Styled, Text, breaks_line},
};
use crate::text::line_geometry::Caret;
use loom_runtime::{
    controls::{
        Point,
        history::{History, Phase},
        numbers::{Attribute, EmptyTexts, Look, Numbers, Run},
        tooltip::{starts_right_to_left, strong_direction},
    },
    model::Frame,
};
use std::{collections::HashSet, ops::Range, sync::Arc};

pub const UNLIMITED: f64 = 10_000_000.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub x: f64,
    pub width: f64,
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub plain: Room,
    pub first: Room,
    pub following: Room,
    pub blocks: Vec<Range<usize>>,
}

impl Rules {
    fn room(&self, character: usize, edge: impl Fn(&Range<usize>) -> usize) -> &Room {
        let index = self.blocks.partition_point(|block| block.end <= character);
        match self.blocks.get(index).filter(|it| it.start <= character) {
            Some(block) if edge(block) == character => &self.first,
            Some(_) => &self.following,
            None => &self.plain,
        }
    }

    fn opening(&self, character: usize) -> &Room {
        self.room(character, |block| block.start)
    }

    fn closing(&self, character: usize) -> &Room {
        self.room(character, |block| block.end - 1)
    }

    fn within(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let first = self
            .blocks
            .partition_point(|block| block.end <= range.start);
        self.blocks[first..]
            .iter()
            .take_while(|block| block.start < range.end)
            .map(|block| {
                (block.start + 1).saturating_sub(range.start)
                    ..block.end.min(range.end + 1) - range.start
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub width: f64,
    pub padding: f64,
    pub one_line: bool,
    pub rules: Option<Rules>,
    pub plain: Arc<Font>,
}

impl Settings {
    pub(super) fn rect(&self, height: f64, character: usize) -> Frame {
        let full = Frame {
            x: 0.,
            y: 0.,
            width: if self.width > 0. {
                self.width
            } else {
                UNLIMITED
            },
            height,
        };
        let room = self.rules.as_ref().map(|rules| rules.opening(character));
        room.map_or(full, |room| {
            let width = full.width + room.width;
            Frame {
                x: room.x + width.min(0.),
                width: width.abs(),
                ..full
            }
        })
    }

    fn lays_like(&self, other: &Self) -> bool {
        let rooms = |it: &Self| {
            it.rules
                .as_ref()
                .map(|it| [it.plain, it.first, it.following])
        };
        rooms(self) == rooms(other)
            && self.width == other.width
            && self.padding == other.padding
            && self.one_line == other.one_line
            && self.plain == other.plain
    }

    pub(super) fn blocks(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        self.rules
            .as_ref()
            .map_or_else(Vec::new, |rules| rules.within(range))
    }

    pub(super) fn edges(&self, rect: &Frame, style: &ParagraphStyle, first: bool) -> Edges {
        let left = rect.x + self.padding + style.start(first);
        let start = if style.tail_indent > 0. {
            rect.x + self.padding
        } else {
            rect.x + rect.width - self.padding
        };
        Edges {
            left,
            right: left.max(start + style.tail_indent),
        }
    }

    pub(super) fn before(&self, style: &ParagraphStyle, first: bool, character: usize) -> f64 {
        match &self.rules {
            Some(rules) => rules.opening(character).before,
            None if first => 0.,
            None => style.before,
        }
    }

    pub(super) fn after(&self, style: &ParagraphStyle, character: usize) -> f64 {
        self.rules
            .as_ref()
            .map_or(style.after, |rules| rules.closing(character).after)
    }
}

struct Entry {
    length: usize,
    known: Option<Arc<Paragraph>>,
    edited: Option<(Arc<Paragraph>, Edit)>,
}

impl Entry {
    fn new(length: usize) -> Self {
        Self {
            length,
            known: None,
            edited: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Lean {
    rtl: bool,
    right: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub range: Range<usize>,
    pub rect: Frame,
    pub used: Frame,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub row: Row,
    pub range: Range<usize>,
    pub line: Frame,
    pub bounds: Frame,
    pub baseline: f64,
    pub continues: bool,
    pub words: Vec<(Range<usize>, f64)>,
}

impl Segment {
    pub fn whole(&self) -> Frame {
        Frame {
            x: self.bounds.x,
            width: self.bounds.width,
            ..self.line
        }
    }
}

pub enum NumberedStep {
    Replace {
        range: Range<usize>,
        units: Vec<u16>,
        runs: Vec<Run<usize>>,
        typing: Option<u32>,
        remember: bool,
    },
    Undo,
    Redo,
}

struct Replacement {
    range: Range<usize>,
    units: Vec<u16>,
    runs: Vec<Run<usize>>,
    typing: u32,
}

struct Numbered {
    table: Numbers<Arc<Style>>,
    typing: u32,
    history: History<Replacement>,
}

impl Numbered {
    fn new(empty: EmptyTexts) -> Self {
        let mut table = Numbers::default();
        table.empty = empty;
        Self {
            table,
            typing: empty.paragraph,
            history: History::new(100),
        }
    }

    fn release(&mut self, text: &Text) -> Vec<u32> {
        let mut held = HashSet::from([self.typing]);
        held.extend(text.numbers(0..text.len()).map(|run| run.number));
        self.table.include_references(&mut held);
        if self.table.registered().all(|number| held.contains(&number)) {
            return Vec::new();
        }
        for change in self.history.values() {
            held.insert(change.typing);
            held.extend(change.runs.iter().map(|run| run.number));
        }
        self.table.include_references(&mut held);
        let mut free: Vec<_> = self
            .table
            .registered()
            .filter(|n| !held.contains(n))
            .collect();
        free.sort_unstable();
        for &number in &free {
            self.table.remove(number);
        }
        free
    }

    fn apply(&mut self, layout: &mut Layout, step: NumberedStep) -> Option<()> {
        let table = &self.table;
        match step {
            NumberedStep::Replace {
                range,
                units,
                runs,
                typing,
                remember,
            } => {
                let length = runs.iter().try_fold(0usize, |length, run| {
                    table.look(run.number)?;
                    (run.text > 0).then_some(())?;
                    length.checked_add(run.text)
                })?;
                if range.start > range.end
                    || range.end > layout.text.len()
                    || length != units.len()
                    || typing.is_some_and(|number| table.look(number).is_none())
                {
                    return None;
                }
                if remember {
                    self.history.add(
                        None,
                        layout.inverse(range.clone(), units.len(), self.typing),
                    );
                } else {
                    self.history.clear();
                }
                let caret = range.start + length;
                layout.install(table, range, &units, runs);
                self.typing = typing
                    .or_else(|| table.typing(caret, layout.text.len(), |at| layout.text.number(at)))
                    .unwrap_or(table.empty.paragraph);
            }
            NumberedStep::Undo | NumberedStep::Redo => {
                let phase = match step {
                    NumberedStep::Undo if self.history.can_undo(true, false) => Phase::Undoing,
                    NumberedStep::Redo if self.history.can_redo(true) => Phase::Redoing,
                    _ => return None,
                };
                self.history.apply(
                    phase,
                    true,
                    |_| {},
                    |history, change| {
                        let Replacement {
                            range,
                            units,
                            runs,
                            typing,
                        } = change.value;
                        history.add(
                            None,
                            layout.inverse(range.clone(), units.len(), self.typing),
                        );
                        layout.install(table, range, &units, runs);
                        self.typing = typing;
                    },
                );
            }
        }
        let style = table.look(self.typing)?.style.clone();
        layout.typing.height = Layout::typed_height(&style.font);
        layout.typing.style = style;
        let paragraph = layout.typing.style.paragraph;
        if paragraph.alignment == Edge::Natural
            && paragraph.base.is_none()
            && layout.is_right_to_left(layout.text.len().saturating_sub(1))
        {
            Arc::make_mut(&mut layout.typing.style).paragraph.alignment = Edge::Right;
        }
        Some(())
    }
}

#[derive(Default)]
pub struct Layout {
    numbered: Option<Box<Numbered>>,
    text: Text,
    empty_style: Option<Arc<Style>>,
    leans: Vec<Option<Option<Lean>>>,
    #[cfg(test)]
    pub(super) looked: usize,
    settings: Settings,
    entries: Vec<Entry>,
    starts: Vec<usize>,
    tops: Vec<f64>,
    used: Option<Option<Frame>>,
    given: Option<(Frame, Frame)>,
    pub typing: Typing,
}

struct Place {
    paragraph: Arc<Paragraph>,
    window: usize,
    line: usize,
    start: usize,
    top: f64,
}

impl Place {
    fn window(&self) -> &Window {
        &self.paragraph.windows[self.window]
    }

    fn line(&self) -> &Line {
        &self.window().lines[self.line]
    }

    fn row(&self) -> Row {
        let line = self.line();
        Row {
            range: moved(&line.range, self.start),
            rect: self.lowered(&line.rect),
            used: self.lowered(&line.used),
        }
    }

    fn lowered(&self, frame: &Frame) -> Frame {
        Frame {
            y: frame.y + self.top,
            ..*frame
        }
    }
}

fn moved(range: &Range<usize>, start: usize) -> Range<usize> {
    range.start + start..range.end + start
}

impl Layout {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            starts: vec![0],
            tops: vec![0.],
            ..Self::default()
        }
    }

    pub fn text(&self) -> &Text {
        &self.text
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set(&mut self, settings: Settings) {
        self.configure(settings, false);
    }

    fn configure(&mut self, settings: Settings, label: bool) {
        let same_mode = std::mem::replace(&mut self.text.label, label) == label;
        let old = std::mem::replace(&mut self.settings, settings);
        let is_same = same_mode && old == self.settings && old.rules.is_none();
        if is_same || self.given.is_some() {
            return;
        }
        let kept = same_mode && old.lays_like(&self.settings);
        for (index, entry) in self.entries.iter_mut().enumerate() {
            let range = self.starts[index]..self.starts[index] + entry.length;
            let known = entry.known.as_ref();
            if !kept || known.is_some_and(|known| known.blocks != self.settings.blocks(&range)) {
                *entry = Entry::new(entry.length);
            }
        }
        self.moved(0);
    }

    pub fn give(&mut self, used: Frame, extra: Frame, lines: &[Given]) {
        self.given = Some((used, extra));
        let is_joined = |line: &Given, next: &Given| {
            self.paragraph(line.range.start) == self.paragraph(next.range.start)
        };
        let paragraphs: Vec<_> = lines.chunk_by(is_joined).collect();
        for lines in paragraphs {
            let index = self.paragraph(lines[0].range.start);
            let whole = self.starts[index]
                ..self.starts[index] + self.entries.get(index).map_or(0, |entry| entry.length);
            let is_whole = lines[0].range.start == whole.start
                && lines[lines.len() - 1].range.end == whole.end
                && lines
                    .windows(2)
                    .all(|pair| pair[0].range.end == pair[1].range.start);
            if is_whole && !whole.is_empty() {
                self.entries[index] = Entry {
                    known: Some(Arc::new(Paragraph::given(&self.text, whole, lines))),
                    ..Entry::new(self.entries[index].length)
                };
            }
        }
        self.moved(0);
    }

    pub(super) fn is_given(&self) -> bool {
        self.given.is_some()
    }

    pub fn invalidate(&mut self) {
        for entry in &mut self.entries {
            *entry = Entry::new(entry.length);
        }
        self.moved(0);
    }

    pub fn next_number(&self) -> Option<u32> {
        self.numbered
            .as_ref()
            .and_then(|state| state.table.registered().max())
            .unwrap_or(0)
            .checked_add(1)
    }

    pub fn typing_number(&self) -> Option<u32> {
        self.numbered.as_ref().map(|state| state.typing)
    }

    pub fn numbered_step(
        &mut self,
        empty: Option<EmptyTexts>,
        registrations: Vec<(u32, Attribute, Look<Arc<Style>>)>,
        step: NumberedStep,
    ) -> Option<Vec<u32>> {
        let first = self.numbered.is_none();
        if first != empty.is_some() || first && !self.text.is_empty() {
            return None;
        }
        let mut state = self
            .numbered
            .take()
            .unwrap_or_else(|| Box::new(Numbered::new(empty.unwrap())));
        let mut added = Vec::new();
        let result = (|| {
            for (number, attribute, look) in registrations {
                if !state.table.register_look(number, attribute, look) {
                    return None;
                }
                added.push(number);
            }
            if let Some(empty) = empty {
                for number in [
                    empty.paragraph,
                    empty.code,
                    empty.quote,
                    empty.author,
                    empty.caption,
                ] {
                    state.table.look(number)?;
                }
            }
            state.apply(self, step)?;
            Some(state.release(&self.text))
        })();
        if result.is_none() {
            for number in added {
                state.table.remove(number);
            }
        }
        if result.is_some() || !first {
            self.numbered = Some(state);
        }
        result
    }

    fn inverse(&self, range: Range<usize>, length: usize, typing: u32) -> Replacement {
        Replacement {
            range: range.start..range.start + length,
            units: self.text.units()[range.clone()].to_vec(),
            runs: self.text.numbers(range).collect(),
            typing,
        }
    }

    fn install(
        &mut self,
        table: &Numbers<Arc<Style>>,
        range: Range<usize>,
        units: &[u16],
        runs: Vec<Run<usize>>,
    ) {
        self.text.numbered = true;
        let styles = runs.into_iter().map(|run| Run {
            number: run.number,
            text: (run.text, table.look(run.number).unwrap().style.clone()),
        });
        self.replace_runs(range, units, styles);
    }

    pub fn replace(
        &mut self,
        range: Range<usize>,
        units: &[u16],
        styles: impl IntoIterator<Item = Styled>,
    ) {
        self.numbered = None;
        self.text.numbered = false;
        self.replace_runs(
            range,
            units,
            styles.into_iter().map(|text| Run { text, number: 0 }),
        );
    }

    fn replace_runs(
        &mut self,
        range: Range<usize>,
        units: &[u16],
        styles: impl IntoIterator<Item = Run<Styled>>,
    ) {
        self.empty_style = None;
        let last = self.text.len();
        let region = self.paragraphs(range.start.saturating_sub(1), last.min(range.end));
        self.text.replace_runs(range.clone(), units, styles);
        self.split(region, range, units.len());
    }

    pub(in crate::text) fn clear_paragraph(&mut self, style: Arc<Style>) {
        self.replace(0..self.text.len(), &[], []);
        self.empty_style = Some(style);
    }

    fn paragraphs(&self, first: usize, last: usize) -> Range<usize> {
        if self.entries.is_empty() {
            0..0
        } else {
            self.paragraph(first)..self.paragraph(last) + 1
        }
    }

    fn paragraph(&self, character: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= character)
            .saturating_sub(1)
            .min(self.entries.len().saturating_sub(1))
    }

    fn split(&mut self, region: Range<usize>, edit: Range<usize>, length: usize) {
        let delta = length as isize - edit.len() as isize;
        let end = self.starts[region.end].saturating_add_signed(delta);
        let mut fresh = Vec::new();
        let mut location = self.starts[region.start];
        while location < end {
            let next = self.text.paragraph(location).2;
            fresh.push(Entry::new(next - location));
            location = next;
        }
        if fresh.len() == region.len() {
            for (entry, old) in fresh.iter_mut().zip(region.clone()) {
                let (start, length) = (self.starts[old], self.entries[old].length);
                let known = self.entries[old].known.take();
                if (edit.start >= start + length || edit.end <= start) && entry.length == length {
                    entry.known = known;
                } else if edit.start >= start && edit.end <= start + length {
                    entry.edited = known.map(|known| {
                        (
                            known,
                            Edit {
                                location: edit.start - start,
                                length: edit.len().saturating_add_signed(delta),
                                delta,
                            },
                        )
                    });
                }
            }
        }
        self.entries.splice(region.clone(), fresh);
        self.starts.truncate(region.start + 1);
        let mut start = self.starts[region.start];
        self.starts
            .extend(self.entries[region.start..].iter().map(|entry| {
                start += entry.length;
                start
            }));
        self.moved(region.start.saturating_sub(1));
    }

    fn moved(&mut self, index: usize) {
        self.tops.truncate(index + 1);
        self.leans.truncate(index);
        self.used = None;
    }

    fn block(&self, index: usize) -> Option<usize> {
        let at = self.starts[index];
        let blocks = &self.settings.rules.as_ref()?.blocks;
        let block = blocks.get(blocks.partition_point(|block| block.end <= at))?;
        (block.start <= at).then_some(block.start)
    }

    fn own(&self, index: usize) -> Option<Lean> {
        let (start, contents, _) = self.text.paragraph(self.starts[index]);
        let style = self.text.style(start).map(|style| style.paragraph).unwrap_or_default();
        let rtl = style.base.or_else(|| strong_direction(&self.text.string(start..contents)))?;
        let turns = rtl && (self.text.numbered || style.base == Some(true));
        let right = style.alignment == Edge::Right || style.alignment == Edge::Natural && turns;
        Some(Lean { rtl, right })
    }

    fn lean(&mut self, index: usize) -> Option<Lean> {
        if index >= self.entries.len() {
            return None;
        }
        if self.leans.len() <= index {
            self.leans.resize(index + 1, None);
        }
        let block = self.block(index);
        let mut first = index;
        let found = loop {
            if let Some(known) = self.leans[first].filter(|_| self.block(first) == block) {
                break known;
            }
            #[cfg(test)]
            {
                self.looked += 1;
            }
            let own = self.own(first);
            if own.is_some() || first == 0 || block.is_some_and(|block| self.starts[first] <= block) {
                break own;
            }
            first -= 1;
        };
        for at in first..=index {
            if self.block(at) == block {
                self.leans[at] = Some(found);
            }
        }
        found
    }

    fn blank(&self, index: usize) -> bool {
        let (start, contents, _) = self.text.paragraph(self.starts[index]);
        let is_space = |&unit: &u16| char::from_u32(unit.into()).is_some_and(char::is_whitespace);
        self.text.units()[start..contents].iter().all(is_space)
    }

    fn leaning(&mut self, index: usize) -> Option<bool> {
        if self.given.is_some() {
            return None;
        }
        let style = self.text.style(self.starts[index])?.paragraph;
        if style.alignment != Edge::Natural || style.base.is_some() || !self.blank(index) {
            return None;
        }
        Some(self.lean(index).is_some_and(|lean| lean.right))
    }

    fn typeset(&mut self, index: usize) -> Arc<Paragraph> {
        let first = index == 0;
        let known = self.entries[index]
            .known
            .clone()
            .filter(|known| known.first == first || !known.spaced);
        if let Some(known) = known
            && known.leaned.is_none_or(|right| self.lean(index).is_some_and(|lean| lean.right) == right)
        {
            return known;
        }
        let leaning = self.leaning(index);
        let entry = &mut self.entries[index];
        let range = self.starts[index]..self.starts[index] + entry.length;
        let paragraph = Arc::new(Paragraph::new(
            &self.text,
            range,
            index == 0,
            &self.settings,
            entry.edited.take(),
            leaning,
        ));
        entry.known = Some(paragraph.clone());
        paragraph
    }

    fn top(&mut self, index: usize) -> f64 {
        while self.tops.len() <= index {
            let last = self.tops.len() - 1;
            let height = self.typeset(last).height;
            self.tops.push(self.tops[last] + height);
        }
        self.tops[index]
    }

    fn shown(&self) -> Range<usize> {
        0..if self.settings.one_line {
            self.entries.len().min(1)
        } else {
            self.entries.len()
        }
    }

    fn place(&mut self, character: usize) -> Option<Place> {
        if self.entries.is_empty() {
            return None;
        }
        let index = self.paragraph(character);
        let paragraph = self.typeset(index);
        let local = character - self.starts[index];
        let window = paragraph
            .windows
            .partition_point(|window| window.start <= local)
            .saturating_sub(1);
        let start = paragraph.windows[window].start;
        let line = paragraph.windows[window]
            .lines
            .partition_point(|line| line.range.start <= local - start)
            .saturating_sub(1);
        let top = self.top(index) + paragraph.windows[window].top;
        Some(Place {
            window,
            line,
            start: self.starts[index] + start,
            top,
            paragraph,
        })
    }

    fn visit(&mut self, range: &Range<usize>, mut body: impl FnMut(&Place, Range<usize>)) {
        if range.is_empty() || self.entries.is_empty() {
            return;
        }
        let shown = common(&self.paragraphs(range.start, range.end - 1), &self.shown());
        for index in shown {
            let paragraph = self.typeset(index);
            let (top, first) = (self.top(index), self.starts[index]);
            let from = paragraph
                .windows
                .partition_point(|window| window.start + first <= range.start)
                .saturating_sub(1);
            for window in from..paragraph.windows.len() {
                let start = first + paragraph.windows[window].start;
                if start >= range.end {
                    break;
                }
                let local = range.start.saturating_sub(start)..range.end - start;
                let lines = paragraph.windows[window].lines.len();
                let from = paragraph.windows[window]
                    .lines
                    .partition_point(|line| line.range.start <= local.start)
                    .saturating_sub(1);
                for line in from..lines {
                    let place = Place {
                        window,
                        line,
                        start,
                        top: top + paragraph.windows[window].top,
                        paragraph: paragraph.clone(),
                    };
                    let part = common(&place.line().range, &local);
                    if part.is_empty() {
                        break;
                    }
                    body(&place, part);
                }
            }
        }
    }

    pub fn used(&mut self) -> Option<Frame> {
        if let Some((used, _)) = self.given {
            return Some(used);
        }
        if let Some(used) = self.used {
            return used;
        }
        let mut result = None;
        for index in self.shown() {
            let top = self.top(index);
            if let Some(used) = self.typeset(index).used {
                result = Some(union(
                    result,
                    Frame {
                        y: used.y + top,
                        ..used
                    },
                ));
            }
        }
        if let Some((_, used)) = self.ending() {
            result = Some(union(result, used));
        }
        self.used = Some(result);
        result
    }

    pub fn last_empty_line(&mut self) -> Frame {
        self.ending().map_or(Frame::default(), |ending| ending.0)
    }

    pub(super) fn ending_style(&mut self) -> ParagraphStyle {
        let length = self.text.len();
        let last = match length.checked_sub(1) {
            _ if self.numbered.is_some() => Some(&self.typing.style),
            Some(last) => self.text.style(last),
            None => self.empty_style.as_ref(),
        };
        let mut style = last.map(|style| style.paragraph).unwrap_or_default();
        if length > 0
            && style.base.is_none()
            && matches!(style.alignment, Edge::Natural | Edge::Right)
            && let Some(lean) = self.lean(self.entries.len() - 1)
        {
            style.alignment = if lean.right { Edge::Right } else { Edge::Natural };
        }
        style
    }

    pub(super) fn ending(&mut self) -> Option<(Frame, Frame)> {
        if let Some((_, extra)) = self.given {
            return (extra.height > 0.).then_some((extra, extra));
        }
        let length = self.text.len();
        if length > 0 && (self.settings.one_line || !breaks_line(self.text.units()[length - 1])) {
            return None;
        }
        let last = match length.checked_sub(1) {
            _ if self.numbered.is_some() => Some(&self.typing.style),
            Some(last) => self.text.style(last),
            None => self.empty_style.as_ref(),
        };
        let height = Height::of(last.map_or(&self.settings.plain, |style| &style.font));
        let mut style = self.ending_style();
        let height = height.ending(&style);
        let before = self.settings.before(&style, length == 0, length);
        let top = self.top(self.entries.len());
        let rect = self.settings.rect(before + height, length);
        if self.empty_style.is_some() {
            let width = (rect.width - self.settings.padding * 2.).max(0.);
            style.first_indent = style.first_indent.clamp(0., width);
        }
        let edges = self.settings.edges(&rect, &style, true);
        let x = match style.edge() {
            Edge::Right => edges.right,
            Edge::Center => (edges.left + edges.right) / 2.,
            _ => edges.left,
        };
        let padding = self.settings.padding;
        Some((
            Frame { y: top, ..rect },
            Frame {
                x: x - padding,
                y: top + before,
                width: padding * 2.,
                height,
            },
        ))
    }

    pub fn typed_height(font: &Font) -> f64 {
        Height::of(font).typed()
    }

    pub fn line(&mut self, character: usize) -> Row {
        let Some(place) = self.place(character) else {
            return Row {
                range: 0..0,
                rect: self.last_empty_line(),
                used: self.used().unwrap_or_default(),
            };
        };
        place.row()
    }

    pub(in crate::text) fn fit_label(&mut self, width: f64) -> (f64, usize) {
        let length = self.text.len();
        let whole = self
            .entries
            .first()
            .and_then(|entry| entry.known.as_ref())
            .and_then(|paragraph| paragraph.windows.first())
            .and_then(|window| window.lines.first())
            .is_some_and(|line| line.visible.len() == length);
        if !whole && self.text.units().iter().copied().any(breaks_line) {
            let mut title = self.text.units().to_vec();
            for unit in &mut title {
                if breaks_line(*unit) {
                    *unit = u16::from(b' ');
                }
            }
            let styles = self
                .text
                .runs(0..length)
                .map(|(part, style)| (part.len(), style.clone()))
                .collect::<Vec<_>>();
            self.replace(0..length, &title, styles);
        }
        self.configure(
            Settings {
                width,
                one_line: true,
                plain: self.settings.plain.clone(),
                ..Settings::default()
            },
            true,
        );
        let Some(place) = self.place(0) else {
            return (0., 0);
        };
        let Some(part) = place.line().pieces().next() else {
            return (0., 0);
        };
        let shown = part.shown;
        let visible = if shown.kept == shown.glyphs.len() {
            length
        } else if shown.kept == 0 {
            0
        } else {
            let last = shown.glyphs[shown.kept - 1].logical;
            let glyph = &shown.glyphs[last as usize];
            (glyph.location + glyph.length) as usize
        };
        (shown.laid.width, visible)
    }

    pub fn segments(&mut self, range: &Range<usize>) -> Vec<Segment> {
        self.frame_segments(range, false)
    }

    pub fn frame_segments(&mut self, range: &Range<usize>, include_words: bool) -> Vec<Segment> {
        let mut segments = Vec::new();
        self.visit(range, |place, part| {
            let line = place.line();
            let Some((extent, min, max)) = line.extent(&part) else {
                return;
            };
            let row = place.row();
            segments.push(Segment {
                range: moved(&extent, place.start),
                line: row.rect,
                bounds: Frame {
                    x: min,
                    width: max - min,
                    ..row.used
                },
                baseline: row.rect.y + line.baseline + place.window().drop(part.start),
                continues: range.end > row.range.end,
                words: if include_words && part == line.range {
                    line.words()
                        .map(|(range, x)| (moved(range, place.start), x))
                        .collect()
                } else {
                    Vec::new()
                },
                row,
            });
        });
        segments
    }

    pub fn frame(&mut self, range: &Range<usize>) -> Option<Frame> {
        self.segments(range)
            .iter()
            .fold(None, |all, segment| Some(union(all, segment.bounds)))
    }

    pub fn boxes(&mut self, range: &Range<usize>) -> Vec<Frame> {
        let mut boxes = Vec::new();
        self.visit(range, |place, part| {
            let used = place.lowered(&place.line().used);
            let cells = place
                .line()
                .cells()
                .iter()
                .filter(|cell| !common(&cell.range(), &part).is_empty());
            boxes.extend(cells.map(|cell| Frame {
                x: cell.min,
                width: cell.max - cell.min,
                ..used
            }));
        });
        boxes
    }

    pub fn glyph(&mut self, character: usize) -> Point {
        let Some(place) = self.place(character) else {
            return Point::default();
        };
        let (line, local) = (place.line(), character - place.start);
        let Some(cell) = line.cell(local) else {
            return Point::default();
        };
        let x = if cell.start == local || cell.rtl {
            cell.min
        } else {
            cell.max
        };
        Point {
            x: x - line.rect.x,
            y: line.baseline + place.window().drop(local),
        }
    }

    pub fn trailing(&mut self, character: usize) -> f64 {
        self.place(character)
            .and_then(|place| {
                place
                    .line()
                    .cell(character - place.start)
                    .map(|cell| cell.max)
            })
            .unwrap_or(0.)
    }

    pub(super) fn line_caret(&mut self, line: usize, at: usize) -> Caret {
        self.place(line).map_or(Caret::default(), |place| {
            place.line().caret(at - place.start)
        })
    }

    pub(super) fn right_to_left(&mut self, range: &Range<usize>) -> Vec<Range<usize>> {
        let Some(place) = self.place(range.start) else {
            return Vec::new();
        };
        place
            .line()
            .right_to_left()
            .iter()
            .map(|run| common(&moved(run, place.start), range))
            .filter(|run| !run.is_empty())
            .collect()
    }

    pub fn hit(&mut self, point: Point) -> (usize, f64) {
        if self.entries.is_empty() || point.x.is_nan() || !(point.y >= 0.) {
            return (0, 0.);
        }
        while self.tops.len() <= self.entries.len() && self.tops[self.tops.len() - 1] <= point.y {
            self.top(self.tops.len());
        }
        if self.tops[self.tops.len() - 1] <= point.y {
            return (self.text.len() - 1, 1.);
        }
        let index = self.tops.partition_point(|&top| top <= point.y) - 1;
        let (paragraph, y) = (self.typeset(index), point.y - self.tops[index]);
        let window = paragraph.window_at(y);
        let (character, fraction) = window.line_at(y - window.top).hit(point.x);
        (self.starts[index] + window.start + character, fraction)
    }

    pub fn attachments(&mut self) -> Vec<(usize, Frame, Point)> {
        let items: Vec<_> = self
            .text
            .runs(0..self.text.len())
            .filter(|(_, style)| style.attachment.is_some())
            .flat_map(|(range, _)| range)
            .collect();
        items
            .into_iter()
            .map(|at| {
                let Some(place) = self.place(at) else {
                    return (at, self.last_empty_line(), Point::default());
                };
                let line = place.line();
                let rect = place.lowered(&line.rect);
                let local = at - place.start;
                let glyph = match line.cell(local) {
                    Some(cell) => {
                        let x = if cell.start == local || cell.rtl {
                            cell.min
                        } else {
                            cell.max
                        };
                        Point {
                            x: x - line.rect.x,
                            y: line.baseline + place.window().drop(local),
                        }
                    }
                    None => Point::default(),
                };
                (at, rect, glyph)
            })
            .collect()
    }

    pub(super) fn drawn(&mut self, area: Frame, mut body: impl FnMut(&Text, &Line, usize, f64)) {
        let bottom = area.y + area.height;
        for index in self.shown() {
            let top = self.top(index);
            if top >= bottom {
                return;
            }
            let paragraph = self.typeset(index);
            if top + paragraph.height <= area.y {
                continue;
            }
            for window in &paragraph.windows {
                let top = top + window.top;
                let shown = window.lines.iter().filter(|line| {
                    line.rect.y + top < bottom && line.rect.y + line.rect.height + top > area.y
                });
                for line in shown {
                    body(&self.text, line, self.starts[index] + window.start, top);
                }
            }
        }
    }

    pub fn is_right_to_left(&mut self, index: usize) -> bool {
        let (start, contents, end) = self.text.paragraph(index);
        let base = self
            .text
            .style(start)
            .and_then(|style| style.paragraph.base);
        if let Some(base) = base {
            return end > start && base;
        }
        if contents > start {
            return starts_right_to_left(&self.text.string(start..contents));
        }
        !self.entries.is_empty() && self.lean(self.paragraph(start)).is_some_and(|lean| lean.rtl)
    }

    #[cfg(test)]
    pub(super) fn paragraph_known(&self, index: usize) -> Option<Arc<Paragraph>> {
        self.entries[index].known.clone()
    }

    pub fn paragraph_at(&self, index: usize) -> Range<usize> {
        if self.entries.is_empty() {
            return 0..0;
        }
        let paragraph = self.paragraph(index);
        self.starts[paragraph]..self.starts[paragraph + 1]
    }
}
