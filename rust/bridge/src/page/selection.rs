use super::{LivePage, Measurements, frame::Writer, input::*, interaction::{scalar, shown_word}};
use crate::find_text;
use loom_compiler::PropKey;
use loom_runtime::{
    controls::{Point, batch::{Input as Control, TimedInput}, keyboard::{COMMAND, CONTROL, OPTION, SHIFT}, page::PointerRoute, shown_text},
    identity::InstanceId,
    layout::page::{MarkedText, TextSpot},
    model::{Frame, Value},
    page::Snapshot,
    session::Input,
};
use std::{cmp::Ordering, ops::Range};

const GLYPHS: u32 = 10;
const BEHIND: u32 = 0xaaaa_aaff;

const CHARACTER: u8 = 0;
const WORD: u8 = 1;
const PARAGRAPH: u8 = 2;

const LOOK: i64 = 0;
const DRAG: i64 = -1;
const GROW: i64 = -2;
const KEEP: i64 = -3;
const SET: i64 = -4;

pub(crate) fn union<T: Ord>(a: Range<T>, b: Range<T>) -> Range<T> {
    a.start.min(b.start)..a.end.max(b.end)
}

pub(crate) fn hit(x: f64, y: f64, width: f64, height: f64) -> bool {
    x >= 0. && y >= 0. && x <= width && y <= height
}

fn hit_line(line: &Line, p: Point, top: f64, height: f64) -> bool {
    hit(p.x - line.left, p.y - top, line.width, height)
}

#[derive(PartialEq)]
struct Glyph {
    bytes: Range<usize>,
    left: f64,
    right: f64,
    backwards: bool,
}

#[derive(PartialEq)]
struct Line {
    start: usize,
    end: usize,
    end_x: f64,
    left: f64,
    width: f64,
    middle: f64,
    y: f64,
    height: f64,
    glyphs: Range<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Tie {
    Recorded,
    Start,
    Passed,
}

impl Line {
    fn offset(&self, glyphs: &[Glyph], x: f64, under: bool, tie: Tie) -> usize {
        let x = x - self.left;
        let x = if tie == Tie::Start { f64::from(x as f32) } else { x };
        let distance = |g: &Glyph| (g.left - x).max(x - g.right);
        let row = &glyphs[self.glyphs.clone()];
        let held = row.iter().find(|g| tie != Tie::Recorded && x >= g.left && x < g.right);
        let is_break = |g: &Glyph| tie == Tie::Start && g.right <= g.left;
        let nearer = |a: &&Glyph, b: &&Glyph| is_break(a).cmp(&is_break(b)).then(distance(a).total_cmp(&distance(b)));
        let Some(g) = held.or_else(|| row.iter().min_by(nearer)) else {
            return self.start;
        };
        let middle = g.left + g.right;
        if under || tie == Tie::Start && x * 2. == middle || (x * 2. < middle) != g.backwards {
            g.bytes.start
        } else {
            g.bytes.end
        }
    }

    /// The part of `link` that stands on this line, the one nearest to `x`: x, y, width, height.
    fn part(&self, glyphs: &[Glyph], link: &Range<usize>, x: f64) -> Option<[f64; 4]> {
        let row = glyphs[self.glyphs.clone()].iter().filter(|g| link.contains(&g.bytes.start));
        let mut spans: Vec<[f64; 2]> = row.map(|g| [g.left, g.right]).collect();
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        spans.dedup_by(|next, held| {
            let touches = next[0] <= held[1] + 0.5;
            if touches { held[1] = held[1].max(next[1]) }
            touches
        });
        let away = |span: &[f64; 2]| (span[0] - (x - self.left)).max(x - self.left - span[1]);
        let [left, right] = spans.into_iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
        Some([self.left + left, self.y, right - left, self.height])
    }
}

struct HostLetters {
    text: String,
    lines: Vec<Line>,
    glyphs: Vec<Glyph>,
}

fn host_letters(value: Input<'_>) -> Option<HostLetters> {
    let &[Input::Text(shown), rows] = list(value)? else { return None };
    let mut bytes = Vec::with_capacity(shown.len() + 1);
    for (at, c) in shown.char_indices() {
        bytes.extend(std::iter::repeat_n(at, c.len_utf16()));
    }
    bytes.push(shown.len());
    let byte = |unit: Input<'_>| bytes.get(integer::<usize>(unit)?).copied();
    let place = |value| scalar(value).filter(|x| x.is_finite());
    let (mut lines, mut glyphs) = (Vec::<Line>::new(), Vec::new());
    let mut below = None;
    for &row in list(rows)? {
        let &[start, end, baseline, ascent, descent, letters] = list(row)? else { return None };
        let (start, end) = (byte(start)?, byte(end)?);
        let (baseline, ascent, descent) = (place(baseline)?, place(ascent)?, place(descent)?);
        let first = glyphs.len();
        for &letter in list(letters)? {
            let &[from, to, left, right, Input::Bool(backwards)] = list(letter)? else { return None };
            let bytes = byte(from)?..byte(to)?;
            if bytes.is_empty() || bytes.start < start || bytes.end > end { return None }
            glyphs.push(Glyph { bytes, left: place(left)?, right: place(right)?, backwards });
        }
        let row = &mut glyphs[first..];
        let left = row.iter().map(|g| g.left).reduce(f64::min).unwrap_or(0.);
        let right = row.iter().map(|g| g.right).reduce(f64::max).unwrap_or(left);
        for g in row { (g.left, g.right) = (g.left - left, g.right - left); }
        let (y, height) = (baseline - ascent, ascent + descent);
        let middle = below.map_or(y + height / 2., |(middle, bottom): (f64, f64)| 2. * bottom - middle);
        below = Some((middle, y + height));
        lines.push(Line { start, end, end_x: right - left, left, width: right - left, middle, y, height, glyphs: first..glyphs.len() });
    }
    Some(HostLetters { text: shown.to_owned(), lines, glyphs })
}

pub(super) struct Selection {
    spot: TextSpot,
    headers: Vec<Frame>,
    tie: Tie,
    direct: bool,
    source: String,
    links: Vec<Range<usize>>,
    pub(super) identity: InstanceId,
    resources: u64,
    cached: Vec<u8>,
    lines: Vec<Line>,
    glyphs: Vec<Glyph>,
    unit: u8,
    anchor: Range<usize>,
    link_word: Option<Range<usize>>,
    range: Range<usize>,
    press: Option<Point>,
    dragged: bool,
    joins: bool,
    head: Option<usize>,
    others: Vec<Selection>,
}

fn property(s: &Snapshot<'_, '_>, instance: u32, key: PropKey) -> Option<Value> {
    let props = s.session.instances().get(instance as usize)?.properties.slice(s.session.properties())?;
    Some(props.iter().rev().find(|p| p.key == key as u16 && p.action.is_none())?.value)
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Parts,
    Whole,
    Joined,
    Never,
}

fn way(s: &Snapshot<'_, '_>, instance: u32) -> Option<(InstanceId, Way)> {
    let item = s.session.instances().get(instance as usize)?;
    let value = property(s, instance, PropKey::Selectable)?;
    let values = s.session.values();
    let way = match value {
        Value::String(id) => match values.string(id).ok()? {
            "all" => Way::Whole,
            "page" => Way::Joined,
            "never" => Way::Never,
            _ => Way::Parts,
        },
        _ => Way::Parts,
    };
    values.truth(value).ok()?.then_some((item.identity, way))
}

fn selectable(s: &Snapshot<'_, '_>, instance: u32) -> Option<(InstanceId, Way)> {
    way(s, instance).filter(|&(_, way)| way != Way::Never)
}

struct Piece {
    instance: u32,
    start: usize,
    length: usize,
    breaks: bool,
}

fn drawn_by_app(snap: &Snapshot<'_, '_>, instance: u32) -> bool {
    snap.session.instances().get(instance as usize).and_then(|item| item.properties.slice(snap.session.properties()))
        .is_some_and(|props| loom_runtime::layout::host_text::host_text_ref(props, snap.session.values()).is_some())
}

fn joined_texts(snap: &Snapshot<'_, '_>, direct: bool) -> Vec<u32> {
    (0..snap.session.instances().len() as u32).filter(|&at| {
        selectable(snap, at).is_some_and(|(_, way)| way == Way::Joined)
            && (direct || !drawn_by_app(snap, at))
            && snap.layout.element(at as usize).is_some_and(|element| !snap.layout.is_hidden(element))
            && !loom_runtime::controls::field_capture::protected_ancestor(snap.session, at as usize)
    }).collect()
}

fn moved(old: &str, new: &str, range: &Range<usize>) -> Option<Range<usize>> {
    if new.starts_with(old.get(..range.end)?) { return Some(range.clone()) }
    let start = new.len().checked_sub(old.len() - range.start)?;
    new.ends_with(old.get(range.start..)?).then(|| start..start + range.len())
}

pub(super) fn without(range: Range<usize>, covered: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut shown = vec![range];
    for hidden in covered {
        shown = shown.into_iter().flat_map(|part| {
            [part.start..hidden.start.clamp(part.start, part.end), hidden.end.clamp(part.start, part.end)..part.end]
        }).filter(|part| !part.is_empty()).collect();
    }
    shown
}

fn utf16(text: &str, at: usize) -> Option<usize> {
    Some(text.get(..at)?.encode_utf16().count())
}

impl Selection {
    fn new(mut spot: TextSpot, unit: u8, direct: bool, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<Self> {
        let identity = snap.session.instances().get(spot.instance as usize)?.identity;
        let joins = selectable(snap, spot.instance).is_some_and(|(_, way)| way == Way::Joined);
        if joins && loom_runtime::controls::field_capture::protected_ancestor(snap.session, spot.instance as usize) { return None }
        let (source, mut links) = (spot.text.clone(), Vec::new());
        if direct && let Some(words) = shown_words(snap, metrics, spot.instance) {
            (spot.text, links) = (words.text, words.links);
        }
        Some(Self {
            joins, head: None, others: Vec::new(), spot, direct, source, links, identity, resources: snap.resources, cached: Vec::new(), lines: Vec::new(), glyphs: Vec::new(),
            headers: Vec::new(), tie: Tie::Recorded, unit, anchor: 0..0, link_word: None, range: 0..0, press: None, dragged: false,
        })
    }

    fn link_range(&self, snap: &Snapshot<'_, '_>, at: usize) -> Option<Range<usize>> {
        if self.direct { self.links.iter().find(|link| link.contains(&at)).cloned() } else { self.spot.link_range(snap.session.values(), at) }
    }

    fn place(&mut self, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<(f64, f64)> {
        if self.direct {
            let spot = &self.spot;
            let measured = super::interaction::measured_rows(snap, metrics, spot.instance, spot.inner, &spot.text, None)?;
            let top = measured.rows.first()?.y;
            let last = measured.rows.last()?;
            let height = last.y + last.height - top;
            self.glyphs.clear();
            self.lines.clear();
            self.cached.clear();
            let mut characters = loom_strings::characters(&spot.text);
            let (mut byte, mut unit) = (0, 0);
            for row in measured.rows {
                while unit < row.units.start {
                    let ch = characters.next()?;
                    byte += ch.len();
                    unit += ch.encode_utf16().count();
                }
                let first = self.glyphs.len();
                let start = byte;
                let mut end_x = row.places.place(unit)?.x;
                let (mut left, mut right) = (end_x, end_x);
                while unit < row.units.end {
                    let ch = characters.next()?;
                    let from = end_x;
                    unit += ch.encode_utf16().count();
                    end_x = row.places.place(unit)?.x;
                    left = left.min(end_x);
                    right = right.max(end_x);
                    self.glyphs.push(Glyph { bytes: byte..byte + ch.len(), left: from.min(end_x), right: from.max(end_x), backwards: from > end_x });
                    byte += ch.len();
                }
                for g in &mut self.glyphs[first..] { g.left -= left; g.right -= left; }
                let [y, height] = row.band.unwrap_or([row.y, row.height]);
                self.lines.push(Line {
                    start, end: byte, end_x: end_x - left, left, width: right - left,
                    middle: row.y + row.height / 2., y, height, glyphs: first..self.glyphs.len(),
                });
            }
            return Some((top, height));
        }
        if let Some(spots) = super::library::page_spots() {
            let hosted = metrics.hosted.as_ref()?;
            let _fonts = hosted.library.as_ref().map(|library| library.lend_fonts());
            let letters = (spots.letters)(hosted, TextSpot { text: self.source.clone(), ..self.spot.clone() }, snap.session)?;
            let mut lines = Vec::with_capacity(letters.lines.len());
            let mut glyphs = Vec::new();
            for line in letters.lines {
                let first = glyphs.len();
                glyphs.extend(line.letters.into_iter().map(|g| Glyph { bytes: g.bytes, left: g.left, right: g.right, backwards: g.backwards }));
                lines.push(Line {
                    start: line.bytes.start, end: line.bytes.end, end_x: line.end_x, left: line.left, width: line.width,
                    middle: line.middle, y: line.y, height: line.height, glyphs: first..glyphs.len(),
                });
            }
            self.keep(lines, glyphs);
            (self.spot.text, self.headers, self.tie) = (letters.text, letters.headers, Tie::Start);
            return Some((letters.top, letters.height));
        }
        let mut query = self.spot.instance.to_le_bytes().to_vec();
        metrics.hosted.as_ref()?.asker.ask_with(GLYPHS, &mut query, |answer| {
            packet(answer, |value| self.read(value))
        })
    }

    fn read(&mut self, value: Input<'_>) -> Option<(f64, f64)> {
        let spot = &self.spot;
        let &[height, line_height, rows] = list(value)? else { return None };
        let height = scalar(height)?;
        let top = spot.inner.y + ((spot.inner.height - height) / 2.).round().max(0.);
        let line_height = scalar(line_height)?;
        let mut lines = Vec::new();
        let mut glyphs = Vec::new();
        for &row in list(rows)? {
            let &[start, end, lead, width, mid, baseline, descent, end_x, parts] = list(row)? else { return None };
            let (start, end) = (integer(start)?, integer(end)?);
            spot.text.get(start..end)?;
            let first = glyphs.len();
            let mut next = start;
            for &part in list(parts)? {
                let &[a, b, left, right, Input::Bool(backwards)] = list(part)? else { return None };
                let bytes = integer(a)?..integer(b)?;
                if bytes.start != next || bytes.is_empty() || bytes.end > end || !spot.text.is_char_boundary(bytes.end) {
                    return None;
                }
                next = bytes.end;
                glyphs.push(Glyph { bytes, left: scalar(left)?, right: scalar(right)?, backwards });
            }
            let band = find_text::selection_band(scalar(baseline)?, line_height, scalar(descent)?, 0.);
            lines.push(Line {
                start, end, end_x: scalar(end_x)?, left: spot.inner.x + scalar(lead)?, width: scalar(width)?,
                middle: top + scalar(mid)?, y: top + band.y, height: band.height, glyphs: first..glyphs.len(),
            });
        }
        self.keep(lines, glyphs);
        Some((top, height))
    }

    fn keep(&mut self, lines: Vec<Line>, glyphs: Vec<Glyph>) {
        if self.lines != lines || self.glyphs != glyphs {
            self.lines = lines;
            self.glyphs = glyphs;
            self.cached.clear();
        }
    }

    fn refresh(&mut self, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<()> {
        self.refresh_text(snap, metrics)?;
        self.others.iter_mut().try_for_each(|other| other.refresh_text(snap, metrics))
    }

    fn change_text(&mut self, source: String, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<()> {
        let text = if self.direct { shown_words(snap, metrics, self.spot.instance)?.text } else { source.clone() };
        let range = moved(&self.spot.text, &text, &self.range)?;
        let place = |at: usize| (at >= self.range.start && at <= self.range.end).then(|| range.start + at - self.range.start);
        self.anchor = place(self.anchor.start)?..place(self.anchor.end)?;
        self.link_word = None;
        self.head = match self.head {
            Some(head) => Some(place(head)?),
            None => None,
        };
        self.range = range;
        (self.source, self.spot.text) = (source, text);
        self.cached.clear();
        Some(())
    }

    fn refresh_text(&mut self, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<()> {
        let instance = snap.layout.mounted_instance(self.identity)?;
        selectable(snap, instance)?;
        if self.direct && loom_runtime::controls::field_capture::protected_ancestor(snap.session, instance as usize) { return None }
        if !self.direct && snap.layout.is_hidden(snap.layout.element(instance as usize)?) { return None }
        if instance != self.spot.instance { self.spot.instance = instance; self.cached.clear(); }
        if self.tie == Tie::Passed { return Some(()) }
        let mut spot = snap.layout.text_spot(snap.session, instance, Point::default()).ok()??;
        let changes = spot.text != self.source;
        if changes {
            if !self.joins { return None }
            self.spot.instance = instance;
            self.change_text(std::mem::take(&mut spot.text), snap, metrics)?;
        }
        spot.text.clone_from(&self.spot.text);
        if changes || spot.inner != self.spot.inner || spot.layout != self.spot.layout || snap.resources != self.resources {
            self.spot = spot;
            self.resources = snap.resources;
            self.place(snap, metrics)?;
        }
        Some(())
    }

    fn offset(&self, line: &Line, x: f64, under: bool) -> usize {
        line.offset(&self.glyphs, x, under, self.tie)
    }

    fn line(&self, p: Point) -> Option<&Line> {
        let index = self.lines.windows(2).rposition(|pair| pair[0].middle + pair[1].middle <= 2. * p.y);
        self.lines.get(index.map_or(0, |i| i + 1))
    }

    fn span(&self, at: usize) -> Range<usize> {
        match self.unit {
            CHARACTER => at..at,
            WORD => shown_word(&self.spot.text, at, false).unwrap_or(at..at),
            PARAGRAPH => shown_text::paragraph(&self.spot.text, at, false),
            _ => 0..self.spot.text.len(),
        }
    }

    fn reached(&self, p: Point) -> Option<Range<usize>> {
        Some(self.span(self.offset(self.line(p)?, p.x, self.unit != CHARACTER)))
    }

    fn set(&mut self, range: Range<usize>) {
        if self.range != range {
            self.range = range;
            self.cached.clear();
        }
    }

    fn parts(&self) -> impl Iterator<Item = &Selection> {
        let first = self.others.iter().take_while(|other| other.spot.instance < self.spot.instance).count();
        self.others[..first].iter().chain(std::iter::once(self)).chain(&self.others[first..])
    }

    fn is_empty(&self) -> bool {
        self.parts().all(|part| part.range.is_empty())
    }

    fn runs_backwards(&self, at: usize) -> bool {
        let line = self.lines.iter().rev().find(|line| line.start <= at).or(self.lines.first());
        line.is_some_and(|line| !line.glyphs.is_empty() && line.end_x * 2. < line.width)
    }

    fn shown(&self, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<Vec<Range<usize>>> {
        let element = snap.layout.element(self.spot.instance as usize)?;
        if self.tie == Tie::Passed || snap.layout.is_uncovered(element) { return Some(vec![self.range.clone()]) }
        let words = if self.direct { shown_words(snap, metrics, self.spot.instance) } else { None };
        let covered = match words {
            Some(words) => (words.text == self.spot.text).then_some(words.covered)?,
            None => {
                let units = snap.layout.searched_text(snap.session, self.spot.instance).ok()??.covered;
                units.iter().map(|units| byte(&self.spot.text, units.start as usize)..byte(&self.spot.text, units.end as usize)).collect()
            }
        };
        Some(without(self.range.clone(), &covered))
    }

    fn drag_anchor(&self, same_text: bool, reached: &Range<usize>) -> &Range<usize> {
        if self.dragged && self.unit == WORD && let Some(word) = &self.link_word
            && (!same_text || reached.end <= self.anchor.start || reached.start >= self.anchor.end)
        {
            return word;
        }
        &self.anchor
    }

    fn extend(&mut self, p: Point, shift: bool) {
        let Some(line) = self.line(p) else { return };
        let (anchor, reached) = if shift {
            if p.x >= line.left + line.width { return; }
            let at = self.offset(line, p.x, false);
            (&self.range, at..at)
        } else {
            let reached = self.span(self.offset(line, p.x, self.unit != CHARACTER));
            (self.drag_anchor(true, &reached), reached)
        };
        self.set(union(anchor.clone(), reached));
    }

    fn encode(&self) -> Option<Vec<u8>> {
        let mut w = Writer(Vec::new());
        w.u32(self.spot.instance)?;
        let text = self.spot.text.get(self.range.clone())?;
        let start = self.spot.text[..self.range.start].encode_utf16().count();
        w.count(start)?;
        w.count(start + text.encode_utf16().count())?;
        w.string(text)?;
        if self.range.is_empty() {
            w.count(0)?;
            return Some(w.0);
        }
        let rects = self.rects();
        w.count(rects.len())?;
        for rect in rects { w.floats(&rect)?; }
        Some(w.0)
    }

    fn rects(&self) -> Vec<[f64; 4]> {
        let mut rects = Vec::new();
        let mut spans = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            spans.clear();
            spans.extend(self.glyphs[line.glyphs.clone()].iter()
                .filter(|g| self.range.contains(&g.bytes.start))
                .map(|g| g.left..g.right));
            if spans.is_empty() && self.range.contains(&line.end)
                && self.lines.get(i + 1).is_some_and(|next| next.start > line.end)
            {
                spans.push(line.end_x..line.end_x);
            }
            spans.sort_by(|a, b| a.start.total_cmp(&b.start));
            spans.dedup_by(|next, last| {
                let joins = next.start - last.end < 0.01;
                if joins { last.end = last.end.max(next.end); }
                joins
            });
            for part in &spans {
                rects.push([line.left + part.start, line.y, part.end - part.start, line.height]);
            }
        }
        rects
    }

    fn covers(&self, p: Point, top: f64, height: f64) -> bool {
        let Some(line) = self.line(p) else { return false };
        let x = p.x - line.left;
        if self.tie == Tie::Passed {
            return p.y >= line.y && p.y <= line.y + line.height
                && self.glyphs[line.glyphs.clone()].iter().any(|g| x >= g.left && x < g.right);
        }
        hit_line(line, p, top, height) && !self.headers.iter().any(|h| hit(p.x - h.x, p.y - h.y, h.width, h.height))
    }

    fn answer(&self, covered: bool) -> Option<Vec<u8>> {
        let mut w = Writer(vec![covered.into()]);
        w.count(self.range.start)?;
        w.count(self.range.end)?;
        w.string(&self.spot.text)?;
        let reached: usize = self.others.iter().map(|other| other.range.len()).sum();
        let backward = self.others.iter().any(|other| !other.range.is_empty() && other.spot.instance < self.spot.instance);
        w.count(reached * 2 + usize::from(backward))?;
        Some(w.0)
    }
}

fn asked_by_swift(direct: bool, metrics: &Measurements) -> bool {
    !direct && super::library::page_spots().is_some() && metrics.hosted.as_ref().is_some_and(|host| !host.has_own_pictures())
}

fn only_selected(snap: &Snapshot<'_, '_>, instance: u32) -> bool {
    property(snap, instance, PropKey::SelectionOnlyTextMenu).is_some_and(|v| v == Value::Null || snap.session.values().truth(v) == Ok(true))
}

fn keeps(snap: &Snapshot<'_, '_>, pressed: InstanceId, selected: u32) -> bool {
    snap.layout.mounted_instance(pressed).is_some_and(|pressed| loom_runtime::layout::flights::preserves_selection(snap.session, pressed, selected))
}

struct Words {
    text: String,
    links: Vec<Range<usize>>,
    covered: Vec<Range<usize>>,
}

fn byte(text: &str, unit: usize) -> usize {
    let mut units = 0;
    text.char_indices().find(|(_, c)| { units += c.len_utf16(); units > unit }).map_or(text.len(), |(at, _)| at)
}

fn shown_words(snap: &Snapshot<'_, '_>, metrics: &Measurements, instance: u32) -> Option<Words> {
    if loom_runtime::controls::field_capture::protected_ancestor(snap.session, instance as usize) { return None }
    let mut request = Vec::new();
    super::host::append_text_measure(snap.session, instance, &mut request)?;
    let shown = metrics.hosted.as_ref()?.asker.ask_with(super::host::SHOWN_TEXT, &mut request, |reply| packet(reply, |value| super::shown_text(list(value)?)))?;
    let bytes = |units: &Range<usize>| byte(&shown.text, units.start)..byte(&shown.text, units.end);
    let links = shown.links.iter().map(|(units, _)| bytes(units)).collect();
    let covered = shown.covered.iter().map(bytes).collect();
    Some(Words { links, covered, text: shown.text })
}

pub(super) fn check(selection: &mut Option<Selection>, snap: &Snapshot<'_, '_>, metrics: &Measurements) {
    if let Some(selected) = selection && selected.refresh(snap, metrics).is_none() {
        *selection = None;
    }
}

impl LivePage {
    fn guards(&mut self, selection: &Selection) -> bool {
        self.surface.forbids_selection
            || self.surface.guards_private && selection.parts().any(|part| self.page.keeps_private(part.identity.0))
    }

    pub(super) fn drop_guarded(&mut self) {
        if let Some(selection) = self.selection.take() && !self.guards(&selection) {
            self.selection = Some(selection);
        }
    }

    pub(super) fn selected_identities(&self) -> Vec<u64> {
        self.selection.iter().flat_map(Selection::parts).map(|part| part.identity.0).collect()
    }

    pub(super) fn selection_menu(&mut self) -> Option<Vec<u8>> {
        use loom_runtime::controls::edit_menu::EditCommand;
        let selectors = ["undo:", "redo:", "cut:", "copy:", "paste:", "delete:", "selectAll:"];
        let offered = if let Some(actions) = super::code::offered(self, selectors) {
            actions
        } else if let Some(actions) = self.page.offered_edits().ok()? {
            actions
        } else {
            self.selected()?;
            EditCommand::EDITING.map(|item| item == EditCommand::Copy)
        };
        let mut rows = Vec::new();
        for ((command, selector), allowed) in EditCommand::EDITING.into_iter().zip(selectors).zip(offered) {
            if !allowed { continue }
            rows.push((command.opens_group(), command.title(|_| None), selector));
            if command == EditCommand::Paste && self.page.offers_writing("pasteAsPlainText:").ok()? == Some(true) {
                rows.push((false, "Paste and Match Style".into(), "pasteAsPlainText:"));
            }
        }
        if self.page.offers_writing("lookUpInDictionary:").ok()? == Some(true) {
            if let Some(first) = rows.first_mut() { first.0 = true }
            rows.insert(0, (false, "Look Up".into(), "lookUpInDictionary:"));
        }
        if self.page.offers_writing("pasteAsPlainText:").ok()? == Some(true) {
            use loom_runtime::controls::editor_menu::{Item, WRITING};
            for (index, item) in WRITING.iter().enumerate() {
                if let Item::Submenu(title, _) = item {
                    rows.push((index == 0, (*title).into(), item.action()));
                }
            }
        }
        let mut w = Writer(Vec::new());
        w.count(rows.len())?;
        for (opens_group, title, selector) in rows {
            w.byte(opens_group.into())?;
            w.string(&title)?;
            w.string(selector)?;
        }
        Some(w.0)
    }

    /// `look` asks only for the link under `point` and its frame on that line, and selects nothing.
    pub(super) fn text_menu(&mut self, point: Point, look: bool) -> Option<Vec<u8>> {
        use PropKey::{OnLink, OnMenu};
        if !look && self.surface.forbids_selection { return None }
        let (Some(hit), _) = self.page.menu_hits(point, None).ok()? else { return None };
        let snap = self.page.snapshot().ok()?;
        let instances = snap.session.instances();
        let acts = |at: u32, key: PropKey| {
            let props = instances.get(at as usize).and_then(|item| item.properties.slice(snap.session.properties()));
            props.is_some_and(|props| props.iter().any(|p| p.key == key as u16 && p.action.is_some()))
        };
        let above = |at: &u32| instances.get(*at as usize)?.parent;
        let spot = snap.layout.text_spot(snap.session, hit.instance, hit.point).ok()??;
        let identity = instances.get(hit.instance as usize)?.identity;
        if self.surface.guards_private && loom_runtime::controls::field_capture::protected_ancestor(snap.session, hit.instance as usize) { return None }
        let way = way(&snap, hit.instance).map(|(_, way)| way);
        if way == Some(Way::Never) && !look || property(&snap, hit.instance, PropKey::SecretText).is_some() { return None }
        let is_selectable = way.is_some();
        let found = self.metrics.text_hit(&spot, snap.session)?;
        let target = match found.press {
            Some(super::TextPress::Link(target)) => Some(target),
            Some(_) => return None,
            None => None,
        };
        let own = self.metrics.own_link(&spot, snap.session);
        let mut place = Selection::new(spot, WORD, self.display_link, &snap, &self.metrics)?;
        let is_anywhere = acts(hit.instance, OnLink)
            || !place.links.is_empty() && std::iter::successors(above(&hit.instance), above).any(|at| acts(at, OnLink));
        if !look && (acts(hit.instance, OnMenu) || !is_anywhere && !is_selectable) { return None }
        let (top, height) = place.place(&snap, &self.metrics)?;
        let p = place.spot.point;
        let line = place.line(p)?;
        let is_inside = hit_line(line, p, top, height);
        let at = place.offset(line, p.x, true);
        let link = target.as_ref().filter(|_| found.header.is_none()).and_then(|_| own.unwrap_or_else(|| place.link_range(&snap, at)));
        if look {
            let mut w = Writer(Vec::new());
            w.string(target.as_deref()?)?;
            if let Some((_, frame)) = found.header {
                w.floats(&[frame.x + point.x - p.x, frame.y + point.y - p.y, frame.width, frame.height])?;
            } else if let Some([x, y, width, height]) = link.as_ref().and_then(|link| line.part(&place.glyphs, link, p.x)) {
                w.floats(&[x + point.x - p.x, y + point.y - p.y, width, height])?;
            }
            return Some(w.0);
        }
        let word = if is_inside { shown_word(&place.spot.text, at, false) } else { None };
        let text = place.spot.text.clone();
        let units = |range: &Range<usize>| -> Option<[Input<'static>; 2]> {
            Some([text.get(..range.start)?, text.get(range.clone())?].map(|part| Input::Int(part.encode_utf16().count() as i64)))
        };
        let selection_only = only_selected(&snap, hit.instance);
        let whole = 0..text.len();
        let kept = std::mem::replace(&mut place.range, whole.clone());
        let visible = place.shown(&snap, &self.metrics)?;
        place.range = kept;
        let covered = visible.iter().fold(vec![whole], |hidden, shown| hidden.into_iter().flat_map(|part| without(part, std::slice::from_ref(shown))).collect());
        let covered = covered.iter().map(|range| Some(utf16(&text, range.start)?..utf16(&text, range.end)?)).collect::<Option<Vec<_>>>()?;
        let held = self.selected().and_then(|(held, _)| {
            let part = held.parts().find(|part| part.identity == identity && !part.range.is_empty())?;
            Some(utf16(&text, part.range.start)?..utf16(&text, part.range.end)?)
        });
        if !is_anywhere && target.is_none() && held.is_none() { return None }
        let [chosen, linked] = [&word, &link].map(|range| range.as_ref().and_then(units));
        fn list<'a>(range: &'a Option<[Input<'static>; 2]>) -> Input<'a> { range.as_ref().map_or(Input::Null, |range| Input::List(range)) }
        let header = found.header.as_ref().map(|(title, _)| title.as_str());
        let parts = [list(&linked), header.map_or(Input::Null, Input::Text)];
        let reply = if let Some(held) = &held {
            super::text_menu::held(held, &self.selected_string()?, header.or_else(|| link.clone().and_then(|link| text.get(link))), selection_only)?
        } else {
            super::text_menu::menu_without(&[
                Input::Text(&text), Input::Bool(is_anywhere), Input::Null, if target.is_some() { Input::List(&parts) } else { Input::Null }, list(&chosen),
                Input::Bool(selection_only), Input::Bool(false), Input::Bool(false), Input::Bool(is_selectable),
            ], &covered)?
        };
        if is_selectable && held.is_none() && let Some(range) = if target.is_some() { link } else { word } {
            (place.anchor, place.range) = (range.clone(), range);
            self.selection = Some(place);
        }
        let mut w = Writer(Vec::new());
        w.u32(self.page.snapshot().ok()?.layout.mounted_instance(identity)?)?;
        w.byte(target.is_some().into())?;
        w.string(target.as_deref().unwrap_or(""))?;
        w.put(&reply)?;
        Some(w.0)
    }

    fn press_text(&mut self, index: usize, point: Point, clicks: u32, shift: bool) -> Option<Selection> {
        let spot = if self.display_link {
            self.page.selectable_text_at(point).ok().flatten().and_then(|target| {
                let snap = self.page.snapshot().ok()?;
                snap.layout.text_spot(snap.session, target.instance, target.local).ok()?
            })
        } else {
            let taken = matches!(self.page.pointer_route_with_platform(point, true, false, false, |_, _| false), Ok(PointerRoute::Editor(_)));
            self.metrics.presses.get_mut(index).and_then(Option::take).filter(|_| !taken)
        };
        if shift && spot.is_none() && let Some(selection) = &mut self.selection
            && self.page.text_is_covered(point, selection.spot.instance).ok()?
        {
            selection.press = None;
            return self.selection.take();
        }
        if shift && self.selection.as_ref().is_some_and(|selection| selection.joins && !selection.is_empty()) {
            self.selection.as_mut()?.unit = CHARACTER;
            self.reach_point(point);
            let selection = self.selection.as_mut()?;
            (selection.press, selection.dragged) = (Some(point), false);
            return self.selection.take();
        }
        if shift && let Some(mut selection) = self.selection.take()
            && (!selection.range.is_empty() || spot.as_ref().is_some_and(|h| h.instance == selection.spot.instance))
        {
            (selection.anchor, selection.unit) = (selection.range.clone(), CHARACTER);
            if let Some(local) = self.page.text_point(point, selection.spot.instance) {
                selection.extend(local, true);
            }
            (selection.press, selection.dragged) = (Some(point), false);
            return Some(selection);
        }
        let spot = spot?;
        let snap = self.page.snapshot().ok()?;
        let (_, way) = selectable(&snap, spot.instance)?;
        let unit = find_text::unit(clicks as isize, way == Way::Whole);
        let p = spot.point;
        let own = if unit == WORD { self.metrics.own_link(&spot, snap.session) } else { None };
        let mut selection = Selection { press: Some(point), ..Selection::new(spot, unit, self.display_link, &snap, &self.metrics)? };
        let (top, height) = selection.place(&snap, &self.metrics)?;
        if !selection.covers(p, top, height) { return None }
        let at = selection.offset(selection.line(p)?, p.x, unit != CHARACTER);
        let link = if unit == WORD {
            own.unwrap_or_else(|| selection.link_range(&snap, at))
        } else { None };
        if link.is_some() { selection.link_word = Some(selection.span(at)); }
        selection.anchor = link.unwrap_or_else(|| selection.span(at));
        selection.range = selection.anchor.clone();
        Some(selection)
    }

    pub(super) fn select_at(&mut self, way: Input<'_>, ask: &[Input<'_>]) -> Option<Vec<u8>> {
        let id = super::row_ways::rows(&self.page, &[way])?.pop()??;
        let asks = match *ask {
            [] => Some(None),
            [x, y] => Some(Some(Point { x: number(x)?, y: number(y)? })),
            _ => None,
        };
        if let Some(under) = asks {
            check(&mut self.selection, &self.page.snapshot().ok()?, &self.metrics);
            let s = self.selection.as_ref()?;
            let mut parts = s.parts().filter(|part| part.identity == id);
            let holds = parts.any(|part| match under {
                Some(p) => part.rects().iter().any(|&[x, y, width, height]| hit(p.x - x, p.y - y, width, height)),
                None => part.identity == s.identity || !part.range.is_empty(),
            });
            return if holds { s.answer(true) } else { None };
        }
        if let [Input::Int(KEEP)] = ask {
            let (s, snap) = self.selected()?;
            return if keeps(&snap, id, s.spot.instance) { s.answer(true) } else { None };
        }
        let &[Input::Int(mode), x, y, given, letters, ref page @ ..] = ask else { return None };
        let point = Point { x: number(x)?, y: number(y)? };
        let page = match *page {
            [x, y] => Some(Point { x: number(x)?, y: number(y)? }),
            _ => None,
        };
        let snap = self.page.snapshot().ok()?;
        if mode == DRAG {
            let s = self.selection.as_mut().filter(|s| s.identity == id)?;
            s.refresh(&snap, &self.metrics)?;
            let from = s.press?;
            if !s.dragged && (point.x - from.x).hypot(point.y - from.y) <= 2. { return None }
            s.dragged = true;
            match page.filter(|_| s.joins) {
                Some(page) => self.reach_point(page)?,
                None => s.extend(point, false),
            }
            return self.selection.as_ref()?.answer(true);
        }
        let instance = snap.layout.mounted_instance(id)?;
        let whole = selectable(&snap, instance).map(|found| found.1);
        if mode != LOOK && whole.is_none() { return None }
        let unit = match mode {
            LOOK => WORD,
            GROW | SET => CHARACTER,
            clicks => find_text::unit(clicks as isize, whole == Some(Way::Whole)),
        };
        let spot = snap.layout.text_spot(snap.session, instance, point).ok()??;
        let own = if mode > 0 && unit == WORD && matches!(given, Input::Null) { self.metrics.own_link(&spot, snap.session).flatten() } else { None };
        let mut s = Selection::new(spot, unit, false, &snap, &self.metrics)?;
        let (top, height) = if matches!(letters, Input::Null) {
            s.place(&snap, &self.metrics)?
        } else {
            let found = host_letters(letters)?;
            (s.spot.text, s.lines, s.glyphs, s.tie, s.joins) = (found.text, found.lines, found.glyphs, Tie::Passed, false);
            (0., 0.)
        };
        let given = match given {
            Input::Null => None,
            _ => {
                let &[from, to] = list(given)? else { return None };
                let range = integer(from)?..integer(to)?;
                s.spot.text.get(range.clone())?;
                Some(range)
            }
        };
        if mode == SET {
            s.range = given?;
            s.anchor = s.range.clone();
            let answer = s.answer(true);
            self.selection = Some(s);
            return answer;
        }
        if mode == GROW {
            s.range = given?;
            let held = self.selection.as_mut().filter(|held| held.identity == id && held.range == s.range);
            if s.joins && let Some(page) = page && let Some(held) = held {
                held.press = None;
                held.unit = CHARACTER;
                self.reach_point(page)?;
            } else {
                s.anchor = s.range.clone();
                s.extend(point, true);
                self.selection = Some(s);
            }
            return self.selection.as_ref()?.answer(true);
        }
        let covered = s.covers(point, top, height);
        if mode != LOOK && !covered { return None }
        let at = s.offset(s.line(point)?, point.x, unit != CHARACTER);
        s.anchor = given.filter(|_| unit == WORD).or(own).unwrap_or_else(|| s.span(at));
        s.range = s.anchor.clone();
        s.press = Some(point);
        let answer = s.answer(covered);
        if mode != LOOK { self.selection = Some(s); }
        answer
    }

    pub(super) fn text_at(&mut self, way: Input<'_>, x: Input<'_>, y: Input<'_>) -> Option<Vec<u8>> {
        let id = super::row_ways::rows(&self.page, &[way])?.pop()??;
        let point = Point { x: number(x)?, y: number(y)? };
        let snap = self.page.snapshot().ok()?;
        let instance = snap.layout.mounted_instance(id)?;
        let found = self.metrics.own_point(&snap.layout.text_spot(snap.session, instance, point).ok()??, snap.session)??;
        let has_links = loom_runtime::access::has_links(snap.session, snap.layout, instance).ok()?;
        let facts = [found.is_on_letters, found.is_inside, found.press == Some(super::TextPress::Hidden), has_links, found.touches_spoiler];
        let mut w = Writer(Vec::new());
        w.string(&found.text)?;
        w.byte(facts.iter().enumerate().map(|(bit, &is_so)| u8::from(is_so) << bit).sum())?;
        if let (Some(super::TextPress::Link(target)), Some(link)) = (found.press, found.link) {
            w.string(&target)?;
            w.string(&link.title)?;
            (w.count(link.bytes.start)?, w.count(link.bytes.end)?);
            w.floats(&[link.frame.x, link.frame.y, link.frame.width, link.frame.height])?;
        }
        Some(w.0)
    }

    pub(super) fn mark_asked(&mut self, id: InstanceId, mark: MarkedText, rects: Vec<Frame>) -> Option<()> {
        let snap = self.page.snapshot().ok()?;
        check(&mut self.selection, &snap, &self.metrics);
        let others = self.selection.iter().filter(|s| s.identity == id).flat_map(|s| &s.others).filter(|other| !other.range.is_empty());
        let others = others.map(|other| {
            let (from, to) = (other.range.start as u32, other.range.end as u32);
            (other.identity, MarkedText { from, to, ..mark }, Vec::new())
        });
        let marks = std::iter::once((id, mark, rects)).chain(others).collect();
        self.page.mark_texts(marks);
        Some(())
    }

    pub(super) fn clear_mark(&mut self) {
        self.selection.take_if(|held| !held.is_empty());
        self.page.mark_text(None, Vec::new());
    }

    pub(super) fn menu_on(&mut self, way: Input<'_>, args: &[Input<'_>]) -> Option<Vec<u8>> {
        let id = super::row_ways::rows(&self.page, &[way])?.pop()??;
        let snap = self.page.snapshot().ok()?;
        let only = only_selected(&snap, snap.layout.mounted_instance(id)?);
        let mut args = args.to_vec();
        let &[Input::Text(text), _, _, link, _, Input::Bool(asked), Input::Bool(paragraph), Input::Bool(disabled), _] = &args[..] else { return None };
        let only = only || asked;
        args[5] = Input::Bool(only);
        let held = self.selected().and_then(|(held, _)| {
            let part = held.parts().find(|part| part.identity == id && !part.range.is_empty())?;
            Some(utf16(&part.spot.text, part.range.start)?..utf16(&part.spot.text, part.range.end)?)
        });
        let Some(held) = held.filter(|_| !disabled || !only && !paragraph) else { return super::text_menu::menu(&args) };
        let link = super::text_menu::link_name(text, link)?;
        super::text_menu::held(&held, &self.selected_string()?, link, only)
    }

    pub(super) fn mark_selection(&mut self) -> Option<()> {
        check(&mut self.selection, &self.page.snapshot().ok()?, &self.metrics);
        let s = self.selection.as_ref().filter(|s| !s.is_empty())?;
        let theme = &self.page.snapshot().ok()?.layout.theme;
        let faded = || { let [red, green, blue, _] = theme.token("accent"); [red, green, blue, 0.3] };
        let [red, green, blue, opacity] = theme.resolve_color("selection").unwrap_or_else(faded).map(|part| (part * 255.).round() as u8);
        let color = if self.surface.behind { BEHIND } else { u32::from_be_bytes([red, green, blue, opacity]) };
        let marks = s.parts().filter(|part| !part.range.is_empty()).map(|part| {
            let (from, to) = (part.range.start as u32, part.range.end as u32);
            let rects = part.rects().into_iter().map(|[x, y, width, height]| Frame { x, y, width, height }).collect();
            Some((part.identity, MarkedText { from, to, color, stamp: 0 }, rects))
        }).collect::<Option<Vec<_>>>()?;
        self.page.mark_texts(marks);
        Some(())
    }

    fn selected(&mut self) -> Option<(&Selection, Snapshot<'_, '_>)> {
        self.selection.as_ref()?;
        let snap = self.page.snapshot().ok()?;
        check(&mut self.selection, &snap, &self.metrics);
        Some((self.selection.as_ref().filter(|s| !s.is_empty())?, snap))
    }

    fn selected_pieces(&mut self) -> Option<(String, Vec<Piece>)> {
        self.selected()?;
        let snap = self.page.snapshot().ok()?;
        let (mut text, mut pieces) = (String::new(), Vec::new());
        for part in self.selection.as_ref()?.parts() {
            let mut breaks = !text.is_empty();
            for range in part.shown(&snap, &self.metrics)? {
                let shown = part.spot.text.get(range.clone())?;
                if shown.is_empty() { continue }
                if breaks { text.push('\n'); }
                text.push_str(shown);
                let length = shown.encode_utf16().count();
                pieces.push(Piece { instance: part.spot.instance, start: utf16(&part.spot.text, range.start)?, length, breaks });
                breaks = false;
            }
        }
        (!pieces.is_empty()).then_some((text, pieces))
    }

    pub(super) fn selected_string(&mut self) -> Option<String> {
        self.selected_pieces().map(|(text, _)| text)
    }

    fn reach_point(&mut self, point: Point) -> Option<()> {
        let texts = joined_texts(&self.page.snapshot().ok()?, self.display_link);
        let mut nearest = None;
        for instance in texts {
            let Some(local) = self.page.text_point(point, instance) else { continue };
            let snap = self.page.snapshot().ok()?;
            let Some(area) = snap.layout.text_spot(snap.session, instance, Point::default()).ok().flatten().map(|spot| spot.inner) else { continue };
            let outside = |at: f64, start: f64, length: f64| (start - at).max(at - start - length).max(0.);
            let distance = [outside(local.y, area.y, area.height), outside(local.x, area.x, area.width)];
            if nearest.is_none_or(|(_, _, least)| distance < least) { nearest = Some((instance, local, distance)); }
        }
        let (instance, local, _) = nearest?;
        let reached = self.part(instance)?.reached(local)?;
        self.reach(instance, reached)
    }

    fn part(&mut self, instance: u32) -> Option<&mut Selection> {
        let snap = self.page.snapshot().ok()?;
        let home = self.selection.as_mut()?;
        if home.spot.instance == instance { return Some(home) }
        let identity = snap.session.instances().get(instance as usize)?.identity;
        let found = home.others.iter().position(|other| other.identity == identity);
        let at = match found {
            Some(at) => at,
            None => {
                let spot = snap.layout.text_spot(snap.session, instance, Point::default()).ok()??;
                let mut part = Selection::new(spot, home.unit, home.direct, &snap, &self.metrics)?;
                part.place(&snap, &self.metrics)?;
                home.others.push(part);
                home.others.len() - 1
            }
        };
        let part = &mut home.others[at];
        part.unit = home.unit;
        Some(part)
    }

    fn reach(&mut self, head: u32, reached: Range<usize>) -> Option<()> {
        let texts = joined_texts(&self.page.snapshot().ok()?, self.display_link);
        let home = self.selection.as_mut()?;
        let at = |instance| texts.iter().position(|&text| text == instance);
        let (from, to) = (at(home.spot.instance)?, at(head)?);
        let (anchor, length) = (home.drag_anchor(from == to, &reached).clone(), home.spot.text.len());
        home.head = None;
        match from.cmp(&to) {
            Ordering::Equal => {
                home.head = Some(if reached.start < anchor.start { reached.start } else { reached.end });
                home.set(union(anchor, reached.clone()));
            }
            Ordering::Less => home.set(anchor.start..length),
            Ordering::Greater => home.set(0..anchor.end),
        }
        let between = if from < to { &texts[from + 1..=to] } else { &texts[to..from] };
        for &instance in between {
            let part = self.part(instance)?;
            let length = part.spot.text.len();
            let (range, place) = if instance != head {
                (0..length, None)
            } else if from < to {
                (0..reached.end, Some(reached.end))
            } else {
                (reached.start..length, Some(reached.start))
            };
            part.set(range.clone());
            (part.anchor, part.head) = (range, place);
        }
        let home = self.selection.as_mut()?;
        home.others.retain(|other| between.contains(&other.spot.instance));
        home.others.sort_by_key(|other| other.spot.instance);
        Some(())
    }

    pub(super) fn step_selection(&mut self, right: bool) -> Option<()> {
        check(&mut self.selection, &self.page.snapshot().ok()?, &self.metrics);
        let texts = joined_texts(&self.page.snapshot().ok()?, self.display_link);
        let place = |instance| texts.iter().position(|&text| text == instance);
        let home = self.selection.as_mut().filter(|home| home.joins)?;
        if home.parts().all(|part| part.head.is_none()) {
            if home.range.is_empty() { return None }
            home.head = Some(home.range.end);
        }
        home.unit = CHARACTER;
        let part = home.parts().find(|part| part.head.is_some())?;
        let mut offset = part.head?;
        let forward = right != part.runs_backwards(offset);
        let (from, mut at) = (place(home.spot.instance)?, place(part.spot.instance)?);
        let is_ahead = at > from || at == from && offset > home.anchor.start;
        let anchor = if is_ahead { home.anchor.start } else { home.anchor.end };
        home.anchor = anchor..anchor;
        loop {
            let text = &self.part(texts[at])?.spot.text;
            let next = if forward {
                loom_strings::characters(&text[offset..]).next().map(|letter| offset + letter.len())
            } else {
                loom_strings::characters(&text[..offset]).last().map(|letter| offset - letter.len())
            };
            if let Some(next) = next {
                offset = next;
                break;
            }
            let last = if forward { texts.len() - 1 } else { 0 };
            if at == last { break }
            at = if forward { at + 1 } else { at - 1 };
            offset = if forward { 0 } else { self.part(texts[at])?.spot.text.len() };
        }
        while at > from && offset == 0 {
            at -= 1;
            offset = self.part(texts[at])?.spot.text.len();
        }
        while at < from && offset == self.part(texts[at])?.spot.text.len() {
            at += 1;
            offset = 0;
        }
        self.reach(texts[at], offset..offset)
    }

    pub(super) fn selection_copy(&mut self, args: &[Input<'_>]) -> Option<Vec<u8>> {
        let mut w = Writer(Vec::new());
        if args.is_empty() {
            let (text, pieces) = self.selected_pieces()?;
            w.string(&text)?;
            w.count(pieces.len())?;
            for piece in pieces {
                w.u32(piece.instance)?;
                w.count(piece.start)?;
                w.count(piece.length)?;
                w.byte(piece.breaks.into())?;
            }
            return Some(w.0);
        }
        let (s, snap) = self.selected()?;
        {
            let at = s.spot.instance;
            let name = snap.layout.id(snap.session, snap.layout.element(at as usize)?);
            if name.is_empty() || snap.layout.unique_instance(snap.session, &name, None).ok()? != [Some(at), None] { return None }
            match args {
                [Input::Bool(true)] => {
                    w.string(&name)?;
                    w.count(s.spot.text.get(..s.range.start)?.encode_utf16().count())?;
                }
                [Input::Text(id), Input::Bool(true)] if *id == name => {
                    self.selection = None;
                    self.page.mark_text(None, Vec::new());
                    return Some(vec![1]);
                }
                _ => return None,
            }
        }
        w.string(s.spot.text.get(s.range.clone())?)?;
        Some(w.0)
    }

    pub(super) fn prepare_selection(&mut self) {
        self.page.select_on_press(self.selection.as_ref().map(|s| (s.spot.instance, s.identity)));
    }

    pub(super) fn update_selection(&mut self, events: &[TimedInput<'_>], modifiers: u32) -> Option<String> {
        let mut copy = String::new();
        let mut index = 0;
        for input in events {
            match input.event {
                Control::ClickPress { .. } if self.page.pressed_scroll_bar().is_some() => index += 1,
                Control::ClickPress { point, clicks } => {
                    if let Some(s) = &mut self.selection && !s.is_empty() && self.page.keeps_selection(index, s.identity) {
                        s.press = None;
                    } else {
                        self.selection = self.press_text(index, point, clicks, modifiers & SHIFT != 0).filter(|selection| !self.guards(selection));
                    }
                    index += 1;
                }
                Control::MovePress { point, .. } => {
                    if let Some(s) = &mut self.selection && let Some(start) = s.press
                        && (s.dragged || (point.x - start.x).hypot(point.y - start.y) > 2.)
                    {
                        if s.joins {
                            s.dragged = true;
                            self.reach_point(point);
                        } else if let Some(local) = self.page.text_point(point, s.spot.instance) {
                            s.dragged = true;
                            s.extend(local, false);
                        }
                    }
                }
                Control::Release { .. } | Control::CancelPress => {
                    if let Some(s) = &mut self.selection {
                        if let Some(word) = s.link_word.take() && (s.range.start > s.anchor.start || s.range.end < s.anchor.end) {
                            s.anchor = word;
                        }
                        s.press = None;
                    }
                }
                Control::Key("c") if modifiers & (CONTROL | COMMAND) != 0 => {
                    copy = self.selected_string().unwrap_or_default();
                }
                Control::Key(name @ ("left" | "right")) if modifiers & (SHIFT | CONTROL | OPTION | COMMAND) == SHIFT => {
                    self.step_selection(name == "right");
                }
                _ => {}
            }
        }
        self.metrics.presses.clear();
        Some(copy)
    }

    pub(super) fn select_text(&mut self, events: &[TimedInput<'_>], modifiers: u32, w: &mut Writer) -> Option<()> {
        if asked_by_swift(self.display_link, &self.metrics) {
            self.metrics.presses.clear();
            return Some(());
        }
        let copy = self.update_selection(events, modifiers)?;
        if let Some(s) = &mut self.selection {
            if s.cached.is_empty() { s.cached = s.encode()?; }
            w.put(b"LPT1")?;
            w.string(&copy)?;
            w.put(&s.cached)?;
        }
        Some(())
    }
}

#[test]
fn selection_copy_scopes_utf16_and_clear_to_the_owning_text() {
    use super::{queries::query, stage::{Reply, Stage}};
    use Input::{Bool, Text};
    let stage = Stage::ready(r#"VStack {
        Text("🦆a🌱b").selectable().id("one")
        Text("🦆a🌱b").selectable().id("two")
        Text("🦆a🌱b").selectable().id("private").preventsCapture()
    }"#);
    let select = |name: &str| stage.page(|live| {
        live.display_link = true;
        let at = live.page.named_instance(name).unwrap();
        let snap = live.page.snapshot().unwrap();
        let spot = snap.layout.text_spot(snap.session, at, Point::default()).unwrap().unwrap();
        let identity = selectable(&snap, at).unwrap().0;
        live.selection = Some(Selection {
            source: spot.text.clone(), links: Vec::new(), spot, identity, resources: snap.resources, direct: true, headers: Vec::new(), tie: Tie::Recorded, cached: Vec::new(), lines: Vec::new(), glyphs: Vec::new(),
            unit: 1, anchor: 5..9, link_word: None, range: 5..9, press: None, dragged: false, joins: false, head: None, others: Vec::new(),
        });
    });
    let copy = Text("selectionCopy");
    select("private");
    assert!(query(stage.id, &[copy, Bool(true)]).is_none());
    assert!(query(stage.id, &[copy]).is_none());
    select("one");
    assert!(query(stage.id, &[copy, Text("two"), Bool(true)]).is_none());
    let bytes = query(stage.id, &[copy, Bool(true)]).unwrap();
    let mut reply = Reply(&bytes);
    assert_eq!((reply.text(), reply.count(), reply.text()), ("one".into(), 3, "🌱".into()));
    assert!(reply.0.is_empty());
    assert_eq!(Reply(&query(stage.id, &[copy]).unwrap()).text(), "🌱");
    assert_eq!(query(stage.id, &[copy, Text("one"), Bool(true)]), Some(vec![1]));
    assert!(query(stage.id, &[copy]).is_none());
}

#[test]
fn a_pointer_on_the_edge_of_a_letter_is_on_the_next_one() {
    let glyph = |start: usize, backwards| Glyph { bytes: start..start + 3, left: start as f64 * 10., right: start as f64 * 10. + 30., backwards };
    let line = Line { start: 0, end: 9, end_x: 90., left: 5., width: 90., middle: 10., y: 0., height: 20., glyphs: 0..3 };
    let row = |backwards| [0, 3, 6].map(|start| glyph(start, backwards));
    let at = |x, under, tie| line.offset(&row(false), x, under, tie);
    assert_eq!([Tie::Recorded, Tie::Start, Tie::Passed].map(|tie| at(35., true, tie)), [0, 3, 3]);
    assert_eq!([Tie::Recorded, Tie::Start, Tie::Passed].map(|tie| at(35., false, tie)), [3, 3, 3]);
    assert_eq!([Tie::Recorded, Tie::Start, Tie::Passed].map(|tie| at(50., false, tie)), [6, 3, 6]);
    assert_eq!([50. + 1e-12, 50. - 1e-12, 50.01].map(|x| at(x, false, Tie::Start)), [3, 3, 6]);
    assert_eq!([35. + 1e-12, 35. - 1e-12, 34.99].map(|x| at(x, true, Tie::Start)), [3, 3, 0]);
    assert_eq!([Tie::Recorded, Tie::Start, Tie::Passed].map(|tie| line.offset(&row(true), 50., false, tie)), [3, 3, 3]);
    assert_eq!([Tie::Start, Tie::Passed].map(|tie| [at(-9., true, tie), at(999., true, tie), at(999., false, tie)]), [[0, 6, 9]; 2]);
}

#[test]
fn a_pointer_past_the_end_of_a_line_is_not_on_its_line_break() {
    let glyph = |bytes, left, right| Glyph { bytes, left, right, backwards: true };
    let glyphs = [glyph(3..4, 0., 0.), glyph(0..3, 1e-9, 30.)];
    let line = Line { start: 0, end: 4, end_x: 0., left: 0., width: 30., middle: 10., y: 0., height: 20., glyphs: 0..2 };
    assert_eq!([true, false].map(|under| line.offset(&glyphs, -9., under, Tie::Start)), [0, 3]);
    let line = Line { glyphs: 0..1, ..line };
    assert_eq!(line.offset(&glyphs, -9., true, Tie::Start), 3);
}

#[test]
fn a_mark_on_nonselectable_preview_text_does_not_enable_copy_on_double_click() {
    use super::{drawn_press_tests::pointer, queries::query, stage::Stage};
    use Input::{Bool, Int, List, Null, Text};

    let mut stage = Stage::open(r#"Text("Mock protected preview").selectable(false).id("body")"#);
    stage.size = [220., 60.];
    stage.draw(0., &[]);
    let body = stage.instance("body");
    let way = stage.page(|live| {
        let instances = live.page.session().instances();
        instances.iter().take(body as usize + 1).flat_map(|item| [Int(item.node.0.into()), Int(0), Null]).collect::<Vec<_>>()
    });
    assert_eq!(query(stage.id, &[Text("markText"), List(&way), Int(0), Int(4), Int(0xff007aff)]), Some(vec![1]));
    stage.page(|live| {
        let mark = live.page.snapshot().unwrap().layout.marked_text(body).unwrap();
        assert_eq!((mark.from, mark.to), (0, 4));
        assert_eq!(&live.page.snapshot().unwrap().layout.text_spot(live.page.session(), body, Point::default()).unwrap().unwrap().text[..4], "Mock");
    });
    assert_eq!(query(stage.id, &[Text("markText")]), Some(vec![1]));
    let set = [Int(SET), Int(0), Int(0), List(&[Int(0), Int(4)]), Null];
    assert!(query(stage.id, &[Text("markText"), List(&way), List(&set)]).is_none());
    assert!(query(stage.id, &[Text("selectionCopy")]).is_none());
    stage.page(|live| assert!(live.selection.is_none()));
    let center = [110., 30.];
    stage.time = 1.;
    pointer(&stage, 0, center, &[Int(2)], 0);
    stage.time = 2.;
    pointer(&stage, 1, center, &[Null, Bool(false)], 0);
    for command in ["selectionMenu", "selectionCopy"] {
        assert!(query(stage.id, &[Text(command)]).is_none());
    }
    stage.page(|live| assert!(live.selection.is_none()));
}
