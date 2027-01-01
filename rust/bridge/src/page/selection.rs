use super::{LivePage, Measurements, frame::Writer, input::*, interaction::{scalar, shown_word}};
use crate::find_text;
use loom_runtime::{
    controls::{Point, batch::{Input as Control, TimedInput}, keyboard::{COMMAND, CONTROL, SHIFT}, shown_text},
    identity::InstanceId,
    layout::page::TextSpot,
    model::{Frame, Value},
    page::Snapshot,
    session::Input,
};
use std::ops::Range;

const GLYPHS: u32 = 10;
const SELECTABLE: u16 = 56;
const BEHIND: u32 = 0xaaaa_aaff;

const CHARACTER: u8 = 0;
const WORD: u8 = 1;
const PARAGRAPH: u8 = 2;

const LOOK: i64 = 0;
const DRAG: i64 = -1;
const GROW: i64 = -2;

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
    range: Range<usize>,
    press: Option<Point>,
    dragged: bool,
}

fn selectable(s: &Snapshot<'_, '_>, instance: u32) -> Option<(InstanceId, bool)> {
    let item = s.session.instances().get(instance as usize)?;
    let props = item.properties.slice(s.session.properties())?;
    let value = props.iter().rev().find(|p| p.key == SELECTABLE && p.action.is_none())?.value;
    let values = s.session.values();
    values.truth(value).ok()?.then(|| (item.identity, matches!(value, Value::String(id) if values.string(id).ok() == Some("all"))))
}

impl Selection {
    fn new(mut spot: TextSpot, unit: u8, direct: bool, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<Self> {
        let identity = snap.session.instances().get(spot.instance as usize)?.identity;
        let (source, mut links) = (spot.text.clone(), Vec::new());
        if direct && let Some((text, ranges)) = shown_words(snap, metrics, spot.instance) {
            (spot.text, links) = (text, ranges);
        }
        Some(Self {
            spot, direct, source, links, identity, resources: snap.resources, cached: Vec::new(), lines: Vec::new(), glyphs: Vec::new(),
            headers: Vec::new(), tie: Tie::Recorded, unit, anchor: 0..0, range: 0..0, press: None, dragged: false,
        })
    }

    fn link_range(&self, snap: &Snapshot<'_, '_>, at: usize) -> Option<Range<usize>> {
        if self.direct { self.links.iter().find(|link| link.contains(&at)).cloned() } else { self.spot.link_range(snap.session.values(), at) }
    }

    fn place(&mut self, snap: &Snapshot<'_, '_>, metrics: &Measurements) -> Option<(f64, f64)> {
        if self.direct {
            let spot = &self.spot;
            let measured = super::interaction::measured_rows(snap, metrics.hosted.as_ref(), spot.instance, spot.inner, &spot.text, None)?;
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
        let instance = snap.layout.mounted_instance(self.identity)?;
        selectable(snap, instance)?;
        if self.direct && loom_runtime::controls::field_capture::protected_ancestor(snap.session, instance as usize) { return None }
        if !self.direct && snap.layout.is_hidden(snap.layout.element(instance as usize)?) { return None }
        if self.tie == Tie::Passed { return Some(()) }
        let mut spot = snap.layout.text_spot(snap.session, instance, Point::default()).ok()??;
        if spot.text != self.source { return None }
        spot.text.clone_from(&self.spot.text);
        if instance != self.spot.instance { self.cached.clear(); }
        if spot.inner != self.spot.inner || spot.layout != self.spot.layout || snap.resources != self.resources {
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

    fn extend(&mut self, p: Point, shift: bool) {
        let Some(line) = self.line(p) else { return };
        let (anchor, reached) = if shift {
            if p.x >= line.left + line.width { return; }
            let at = self.offset(line, p.x, false);
            (&self.range, at..at)
        } else {
            (&self.anchor, self.span(self.offset(line, p.x, self.unit != CHARACTER)))
        };
        let range = union(anchor.clone(), reached);
        if self.range != range {
            self.range = range;
            self.cached.clear();
        }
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
        for (i, line) in self.lines.iter().enumerate() {
            let mut spans: Vec<_> = self.glyphs[line.glyphs.clone()].iter()
                .filter(|g| self.range.contains(&g.bytes.start))
                .map(|g| g.left..g.right).collect();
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
            for part in spans {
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
        Some(w.0)
    }
}

fn asked_by_swift(direct: bool, metrics: &Measurements) -> bool {
    !direct && super::library::page_spots().is_some() && metrics.hosted.as_ref().is_some_and(|host| host.own_spots().is_none())
}

fn shown_words(snap: &Snapshot<'_, '_>, metrics: &Measurements, instance: u32) -> Option<(String, Vec<Range<usize>>)> {
    if loom_runtime::controls::field_capture::protected_ancestor(snap.session, instance as usize) { return None }
    let mut request = Vec::new();
    super::host::append_text_measure(snap.session, instance, &mut request)?;
    let (_, text, links) = metrics.hosted.as_ref()?.asker.ask_with(super::host::SHOWN_TEXT, &mut request, |reply| packet(reply, |value| super::shown_text(list(value)?)))?;
    let byte = |unit: usize| {
        let mut units = 0;
        text.char_indices().find(|(_, c)| { units += c.len_utf16(); units > unit }).map_or(text.len(), |(at, _)| at)
    };
    let links = links.iter().map(|(units, _)| byte(units.start)..byte(units.end)).collect();
    Some((text, links))
}

pub(super) fn check(selection: &mut Option<Selection>, snap: &Snapshot<'_, '_>, metrics: &Measurements) {
    if let Some(selected) = selection && !asked_by_swift(selected.direct, metrics)
        && selected.refresh(snap, metrics).is_none() {
        *selection = None;
    }
}

impl LivePage {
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
        let mut w = Writer(Vec::new());
        w.count(offered.iter().filter(|&&allow| allow).count())?;
        for ((command, selector), allowed) in EditCommand::EDITING.into_iter().zip(selectors).zip(offered) {
            if !allowed { continue }
            w.byte(command.opens_group().into())?;
            w.string(&command.title(|_| None))?;
            w.string(selector)?;
        }
        Some(w.0)
    }

    pub(super) fn text_menu(&mut self, point: Point) -> Option<Vec<u8>> {
        use loom_compiler::PropKey::{OnLink, OnMenu};
        let (Some(hit), _) = self.page.menu_hits(point, None).ok()? else { return None };
        let snap = self.page.snapshot().ok()?;
        let instances = snap.session.instances();
        let acts = |at: u32, key: loom_compiler::PropKey| {
            let props = instances.get(at as usize).and_then(|item| item.properties.slice(snap.session.properties()));
            props.is_some_and(|props| props.iter().any(|p| p.key == key as u16 && p.action.is_some()))
        };
        let above = |at: &u32| instances.get(*at as usize)?.parent;
        let spot = snap.layout.text_spot(snap.session, hit.instance, hit.point).ok()??;
        let identity = instances.get(hit.instance as usize)?.identity;
        let is_selectable = selectable(&snap, hit.instance).is_some();
        let target = match self.metrics.text_hit(&spot, snap.session)?.press {
            Some(super::TextPress::Link(target)) => Some(target),
            Some(_) => return None,
            None => None,
        };
        let mut place = Selection::new(spot, WORD, true, &snap, &self.metrics)?;
        let is_anywhere = acts(hit.instance, OnLink)
            || !place.links.is_empty() && std::iter::successors(above(&hit.instance), above).any(|at| acts(at, OnLink));
        if acts(hit.instance, OnMenu) || !is_anywhere && !is_selectable { return None }
        let (top, height) = place.place(&snap, &self.metrics)?;
        let p = place.spot.point;
        let line = place.line(p)?;
        let is_inside = hit_line(line, p, top, height);
        let at = place.offset(line, p.x, true);
        let link = target.as_ref().and_then(|_| place.link_range(&snap, at));
        let word = if is_inside { shown_word(&place.spot.text, at, false) } else { None };
        let text = place.spot.text.clone();
        let units = |range: &Range<usize>| -> Option<[Input<'static>; 2]> {
            Some([text.get(..range.start)?, text.get(range.clone())?].map(|part| Input::Int(part.encode_utf16().count() as i64)))
        };
        let held = self.selected().filter(|(held, _)| held.identity == identity).and_then(|(held, _)| units(&held.range));
        if !is_anywhere && target.is_none() && held.is_none() { return None }
        let [chosen, linked] = [&word, &link].map(|range| range.as_ref().and_then(units));
        fn list<'a>(range: &'a Option<[Input<'static>; 2]>) -> Input<'a> { range.as_ref().map_or(Input::Null, |range| Input::List(range)) }
        let parts = [list(&linked), Input::Null];
        let reply = super::text_menu::menu(&[
            Input::Text(&text), Input::Bool(is_anywhere), list(&held), if target.is_some() { Input::List(&parts) } else { Input::Null }, list(&chosen),
            Input::Bool(false), Input::Bool(false), Input::Bool(false), Input::Bool(is_selectable),
        ])?;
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
            self.metrics.presses.get_mut(index).and_then(Option::take)
        };
        if shift && let Some(mut selection) = self.selection.take()
            && (!selection.range.is_empty() || spot.as_ref().is_some_and(|h| h.instance == selection.spot.instance))
        {
            if let Some(local) = self.page.text_point(point, selection.spot.instance) {
                selection.extend(local, true);
            }
            selection.press = None;
            return Some(selection);
        }
        let spot = spot?;
        let snap = self.page.snapshot().ok()?;
        let (_, whole) = selectable(&snap, spot.instance)?;
        let unit = find_text::unit(clicks as isize, whole);
        let p = spot.point;
        let mut selection = Selection { press: Some(point), ..Selection::new(spot, unit, self.display_link, &snap, &self.metrics)? };
        let (top, height) = selection.place(&snap, &self.metrics)?;
        if !selection.covers(p, top, height) { return None }
        let at = selection.offset(selection.line(p)?, p.x, unit != CHARACTER);
        let link = if unit == WORD {
            selection.link_range(&snap, at)
        } else { None };
        selection.anchor = link.unwrap_or_else(|| selection.span(at));
        selection.range = selection.anchor.clone();
        Some(selection)
    }

    pub(super) fn select_at(&mut self, way: Input<'_>, ask: &[Input<'_>]) -> Option<Vec<u8>> {
        let &[Input::Int(mode), x, y, given, letters] = ask else { return None };
        let point = Point { x: number(x)?, y: number(y)? };
        let id = super::row_ways::rows(&self.page, &[way])?.pop()??;
        let snap = self.page.snapshot().ok()?;
        if mode == DRAG {
            let s = self.selection.as_mut().filter(|s| s.identity == id)?;
            s.refresh(&snap, &self.metrics)?;
            if !s.dragged && s.press.is_some_and(|from| (point.x - from.x).hypot(point.y - from.y) <= 2.) { return None }
            s.dragged = true;
            s.extend(point, false);
            return s.answer(true);
        }
        let instance = snap.layout.mounted_instance(id)?;
        let whole = selectable(&snap, instance).map(|found| found.1);
        if mode != LOOK && whole.is_none() { return None }
        let unit = match mode {
            LOOK => WORD,
            GROW => CHARACTER,
            clicks => find_text::unit(clicks as isize, whole == Some(true)),
        };
        let spot = snap.layout.text_spot(snap.session, instance, point).ok()??;
        let mut s = Selection::new(spot, unit, false, &snap, &self.metrics)?;
        let (top, height) = if matches!(letters, Input::Null) {
            s.place(&snap, &self.metrics)?
        } else {
            let found = host_letters(letters)?;
            (s.spot.text, s.lines, s.glyphs, s.tie) = (found.text, found.lines, found.glyphs, Tie::Passed);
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
        if mode == GROW {
            s.range = given?;
            s.extend(point, true);
            return s.answer(true);
        }
        let covered = s.covers(point, top, height);
        if mode != LOOK && !covered { return None }
        let at = s.offset(s.line(point)?, point.x, unit != CHARACTER);
        s.anchor = given.filter(|_| unit == WORD).unwrap_or_else(|| s.span(at));
        s.range = s.anchor.clone();
        s.press = Some(point);
        let answer = s.answer(covered);
        if mode != LOOK { self.selection = Some(s); }
        answer
    }

    pub(super) fn mark_selection(&mut self) -> Option<()> {
        use loom_runtime::layout::page::MarkedText;
        check(&mut self.selection, &self.page.snapshot().ok()?, &self.metrics);
        let s = self.selection.as_ref().filter(|s| !s.range.is_empty())?;
        let from = s.spot.text[..s.range.start].encode_utf16().count() as u32;
        let to = from + s.spot.text[s.range.clone()].encode_utf16().count() as u32;
        let rects = s.rects().into_iter().map(|[x, y, width, height]| Frame { x, y, width, height }).collect();
        let color = if self.surface.behind { BEHIND } else { 0 };
        self.page.mark_text(Some((s.identity, MarkedText { from, to, color, stamp: 0 })), rects);
        Some(())
    }

    fn selected(&mut self) -> Option<(&Selection, Snapshot<'_, '_>)> {
        self.selection.as_ref()?;
        let snap = self.page.snapshot().ok()?;
        check(&mut self.selection, &snap, &self.metrics);
        Some((self.selection.as_ref().filter(|s| !s.range.is_empty())?, snap))
    }

    pub(super) fn selected_string(&mut self) -> Option<String> {
        let (selection, _) = self.selected()?;
        selection.spot.text.get(selection.range.clone()).map(str::to_owned)
    }

    pub(super) fn selection_copy(&mut self, args: &[Input<'_>]) -> Option<Vec<u8>> {
        let (s, snap) = self.selected()?;
        let mut w = Writer(Vec::new());
        if !args.is_empty() {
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
        if args.is_empty() {
            w.u32(s.spot.instance)?;
            w.count(s.spot.text.get(..s.range.start)?.encode_utf16().count())?;
        }
        Some(w.0)
    }

    pub(super) fn update_selection(&mut self, events: &[TimedInput<'_>], modifiers: u32) -> Option<String> {
        let mut copy = String::new();
        let mut index = 0;
        for input in events {
            match input.event {
                Control::ClickPress { point, clicks } => {
                    self.selection = self.press_text(index, point, clicks, modifiers & SHIFT != 0);
                    index += 1;
                }
                Control::MovePress { point, .. } => {
                    if let Some(s) = &mut self.selection && let Some(start) = s.press
                        && (s.dragged || (point.x - start.x).hypot(point.y - start.y) > 2.)
                        && let Some(local) = self.page.text_point(point, s.spot.instance)
                    {
                        s.dragged = true;
                        s.extend(local, false);
                    }
                }
                Control::Release { .. } | Control::CancelPress => {
                    if let Some(s) = &mut self.selection { s.press = None; }
                }
                Control::Key("c") if modifiers & (CONTROL | COMMAND) != 0 => {
                    if let Some(s) = &self.selection { copy = s.spot.text.get(s.range.clone())?.to_owned(); }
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
            unit: 1, anchor: 5..9, range: 5..9, press: None, dragged: false,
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
