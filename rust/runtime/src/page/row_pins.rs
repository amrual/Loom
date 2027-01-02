use super::{AccessHost, Event, Input, Page, Session, Surface, TextHost};
use crate::{
    display::{PinBounds, PinLayer, PinSpan},
    hashing::Map,
    identity::{InstanceId, encoded},
    layout::rows::known,
    model::Value,
    values::{Error, Result, Values},
};
use loom_motion::TimingCurve;
use std::{collections::BTreeMap, ops::Range, sync::{Arc, Mutex, Weak}};

const ROW_PIN: u16 = 292;
const PARKED: f64 = -100_000.;
pub const HOP_CURVE: [f64; 4] = [0.5, 1. + 0.4 / 3., 1., 1.];
const HOP_DURATION: f64 = 0.35;

type Key = Vec<u8>;

struct Rule {
    id: String,
    first: Key,
    last: Option<Key>,
    before: bool,
    bottom: bool,
    level: isize,
    bounds: PinBounds,
}

impl Rule {
    fn read(values: Values<'_>, raw: Value, height: f64) -> Option<Self> {
        let Value::Record(record) = raw else { return None };
        let (keys, fields) = values.record(record).ok()?;
        let get = |key| keys.iter().rposition(|&k| values.string(k).ok() == Some(key)).map(|i| fields[i]);
        let number = |key| get(key).and_then(|v| values.double(v)).filter(|n| n.is_finite()).unwrap_or(0.);
        let from = get("from").filter(|v| *v != Value::Null)?;
        let until = get("until");
        let last = until.or_else(|| get("to").filter(|v| *v != Value::Null)).unwrap_or(from);
        Some(Self {
            id: get("id").and_then(|v| values.text(v).ok()).unwrap_or_default(),
            first: encoded(values, &[from]).ok()?,
            last: (last != Value::Null).then(|| encoded(values, &[last])).transpose().ok()?,
            before: until.is_some() && last != Value::Null,
            bottom: get("edge").and_then(|v| values.text(v).ok()).as_deref() == Some("bottom"),
            level: get("level").and_then(|v| values.integer(v)).unwrap_or(0) as isize,
            bounds: PinBounds { start: number("top"), end: number("bottom"), line: number("line"), height },
        })
    }

    fn layer(&self, list: &List) -> Option<PinLayer> {
        let rows = &list.rows;
        let first = *rows.indices.get(&self.first)?;
        let last = match &self.last {
            Some(key) => *rows.indices.get(key)?,
            None => rows.offsets.len().checked_sub(1)?,
        };
        PinLayer::resolve(rows.offsets[first], rows.offsets[last], rows.heights[last], rows.origin,
            list.height, first as isize, last as isize, self.before, self.bottom, self.level, self.bounds)
    }
}

struct Rows {
    list: InstanceId,
    revision: u64,
    indices: Arc<Map<Key, usize>>,
    offsets: Vec<f64>,
    heights: Vec<f64>,
    origin: f64,
}

impl Rows {
    fn range(&self, top: f64, end: f64, last: Option<(usize, Range<usize>)>) -> Range<usize> {
        PinBounds::rows(&self.offsets, &self.heights, self.origin, top, end, last)
    }
}

#[derive(Clone)]
struct List {
    rows: Arc<Rows>,
    stamp: ([u64; 3], u64, u64),
    offset: f64,
    limit: f64,
    height: f64,
    y: f64,
}

impl List {
    fn moved(&self, was: &Self) -> bool {
        if !PinLayer::moved(was.offset, was.limit, self.offset, self.limit, true) { return false }
        let rows = &self.rows;
        let old = &was.rows;
        if Arc::ptr_eq(rows, old) { return true }
        let shown = old.range(was.offset, was.offset + was.height, None);
        !old.indices.iter().any(|(key, &i)| shown.contains(&i) && rows.indices.get(key).is_some_and(|&j| {
            PinLayer::keeps(rows.origin, rows.offsets[j], old.origin, old.offsets[i], self.offset - was.offset)
        }))
    }

    fn same_geometry(&self, other: &Self) -> bool {
        self.y == other.y && self.height == other.height && Arc::ptr_eq(&self.rows, &other.rows)
    }
}

pub(super) type Readers = Weak<Mutex<Published>>;

pub(super) struct Published {
    scroll: Option<u32>,
    list: Result<Option<List>>,
    turn: u64,
}

impl Published {
    fn previous(&self) -> Option<&List> { self.list.as_ref().ok()?.as_ref() }
}

struct Entry {
    at: u32,
    id: InstanceId,
    y: f64,
    rule: Rule,
}

impl Page<'_> {
    pub fn pin_geometry_is_current(&self, surface: Surface) -> bool {
        if !self.layout.limits.draws_pins || self.host_changed || self.pin_scroll().is_none()
            || surface.now < self.surface.now
            || surface != (Surface { now: surface.now, ..self.surface })
            || surface.accessibility || !self.layout.host_texts.is_empty()
            || !self.session.effects().is_empty() || self.session.animation().is_some()
            || self.effects.first_frame || !self.effects.running().is_empty()
            || self.display.drawing().is_some_and(|scene| scene.passive_shader_clock || scene.physics_changed()) {
            return false
        }
        let (moving, due) = self.motion_schedule();
        !moving && surface.now < due
    }

    fn entries(&self) -> Vec<Entry> {
        let session = self.session();
        session.instances().iter().enumerate().filter_map(|(at, instance)| {
            let props = instance.properties.slice(session.properties())?;
            let raw = props.iter().rev().find(|p| p.key == ROW_PIN && p.action.is_none())?.value;
            let e = self.layout.element(at)?;
            if self.layout.is_left_out(e, true) { return None }
            let frame = self.layout.frame_after(e, None);
            let rule = Rule::read(session.values(), raw, frame.height)?;
            Some(Entry { at: at as u32, id: instance.identity, y: frame.y, rule })
        }).collect()
    }

    fn wait_for_rows(&mut self) -> Arc<Mutex<Published>> {
        if let Some(shared) = self.pin_readers.as_ref().and_then(Weak::upgrade) { return shared }
        let shared = Arc::new(Mutex::new(Published { scroll: None, list: Ok(None), turn: 0 }));
        self.pin_readers = Some(Arc::downgrade(&shared));
        shared
    }

    pub(super) fn publish_pin_rows(&mut self) {
        let Some(readers) = self.pin_readers.as_ref().and_then(Weak::upgrade) else {
            self.pin_readers = None;
            return
        };
        let Ok(mut rows) = readers.lock() else { return };
        rows.scroll = self.scroll_instance(None);
        rows.list = match rows.scroll {
            Some(at) => self.pin_list(at, rows.previous(), None, self.surface.now),
            None => Ok(None),
        };
        rows.turn = rows.turn.wrapping_add(1);
    }

    fn pin_list(&mut self, instance: u32, previous: Option<&List>, follow: Option<&mut Follow>, now: f64) -> Result<Option<List>> {
        let layout = &self.layout;
        let Some(scroll) = layout.element(instance as usize) else { return Ok(None) };
        let Some((list, origin, rows)) = layout.pin_rows(scroll) else { return Ok(None) };
        let tree = &layout.layout.tree;
        let y = layout.frame_after(scroll, None).y;
        let height = tree.n(scroll).frame.height;
        let limit = tree.max_offset(scroll);
        let offset = match follow {
            Some(Follow { native_offset: Some((at, offset)), .. }) if *at == instance => *offset,
            Some(follow) if follow.native => {
                follow.path.clear();
                follow.suppress_hop = true;
                follow.keep_departing = false;
                tree.offset(scroll).y
            }
            follow => {
                if let Some(follow) = follow && let Some(flight) = layout.scroll_flight(scroll) {
                    let steps = ((flight.end() - now) * 60.).ceil().clamp(0., 4096.) as usize;
                    follow.path.extend((0..steps).map(|n| flight.place(now + n as f64 / 60.)));
                    follow.path.push(flight.to);
                }
                tree.offset(scroll).y
            }
        };
        let stamp = (layout.shape(), layout.row_generation, self.session.revision());
        if let Some(old) = previous && old.stamp == stamp && old.rows.list == list && old.rows.origin == origin {
            return Ok(Some(List { rows: old.rows.clone(), stamp, y, height, limit, offset }));
        }
        let revision = if let Some(old) = previous && old.rows.list == list
            && (old.stamp.2 == stamp.2 || self.session.rearranged_since(old.stamp.2).is_some_and(|edit| !edit.from_list_ops)) {
            old.rows.revision
        } else {
            self.session.row_facts_revision(list)?
        };
        let size = rows.offsets.len();
        let previous = previous.map(|p| &p.rows).filter(|r| r.list == list && r.revision == revision && r.offsets.len() == size);
        let estimate = rows.resolved_estimate();
        let rows = if let Some(old) = previous.filter(|old| old.origin == origin && old.offsets == rows.offsets
            && old.heights.iter().zip(&rows.heights).all(|(&a, &b)| a == known(b, estimate))) {
            old.clone()
        } else {
            let indices = if let Some(old) = previous {
                old.indices.clone()
            } else {
                self.session.with_row_keys(list, 0..size as u32, |values, keys| {
                    let mut indices = Map::with_capacity_and_hasher(keys.len(), Default::default());
                    for (i, &key) in keys.iter().enumerate() {
                        indices.entry(encoded(values, &[key])?).or_insert(i);
                    }
                    Ok(Arc::new(indices))
                })??
            };
            Arc::new(Rows { list, revision, origin, indices, offsets: rows.offsets.clone(),
                heights: rows.heights.iter().map(|&h| known(h, estimate)).collect() })
        };
        Ok(Some(List { rows, stamp, y, height, limit, offset }))
    }
}

#[derive(Clone)]
struct Placed {
    first: Key,
    last: Option<Key>,
    top: f64,
    resting: PinBounds,
    leader: Option<String>,
    content: bool,
}

impl Placed {
    fn drift(&self, distance: f64) -> f64 { if self.content { distance } else { 0. } }
}

struct Frozen {
    list: List,
    pins: Map<InstanceId, Placed>,
}

impl Frozen {
    fn release(&self, entry: &Entry, resting: PinBounds, top: f64) -> Vec<(f64, f64)> {
        let known = self.pins.get(&entry.id);
        let previous = known.map(|p| p.resting).or_else(|| entry.rule.layer(&self.list).map(|l| relative(l.bounds, self.list.offset)));
        let mut frames = Vec::new();
        if let Some(start) = previous {
            resting.motion(start, known.map(|p| p.top), Some(top), |t, v| frames.push((t, v)));
        }
        frames
    }
}

pub struct Transition {
    pub start: f64,
    pub duration: f64,
    pub timing: TimingCurve,
}

struct Move {
    start: f64,
    duration: f64,
    timing: TimingCurve,
    frames: Vec<(f64, f64)>,
}

impl Move {
    fn value(&self, now: f64) -> f64 {
        let progress = self.timing.value((now - self.start) / self.duration);
        let next = self.frames.partition_point(|(t, _)| *t <= progress).clamp(1, self.frames.len() - 1);
        let (t, a) = self.frames[next - 1];
        let (end, b) = self.frames[next];
        if end == t { b } else { a + (b - a) * (progress - t) / (end - t) }
    }
}

pub struct Follow {
    pub source: u64,
    pub holding: bool,
    pub release: Option<Transition>,
    pub native: bool,
    pub native_offset: Option<(u32, f64)>,
    pub suppress_hop: bool,
    pub keep_departing: bool,
    pub path: Vec<f64>,
    pub flight_end: Option<f64>,
}

pub enum Notice {
    Window(Range<usize>),
    Held(String, bool, bool),
    Scrolling(bool),
}

#[derive(Default)]
pub struct Motion {
    residual: f64,
    pub hop: Option<(f64, f64)>,
    pub release: Vec<(f64, f64)>,
    pub begin_offset: f64,
    pub glide: Vec<(f64, f64)>,
}

impl Motion {
    fn play(&mut self, id: InstanceId, moves: &mut Map<InstanceId, Vec<Move>>, follow: &Follow, surface: Surface) -> f64 {
        if let Some((hop, duration)) = self.hop.take() {
            moves.entry(id).or_default().push(Move { start: surface.now, duration,
                timing: TimingCurve::new(HOP_CURVE), frames: vec![(0., hop), (1., 0.)] });
        }
        if !self.release.is_empty() && let Some(release) = &follow.release {
            moves.entry(id).or_default().push(Move { start: release.start, duration: release.duration,
                timing: release.timing, frames: std::mem::take(&mut self.release) });
        }
        if let Some(active) = moves.get_mut(&id) {
            active.retain(|m| !surface.reduces_motion && m.start + m.duration > surface.now);
            self.residual = active.iter().map(|m| m.value(surface.now)).sum();
        }
        self.residual
    }
}

#[derive(Default, PartialEq)]
pub struct NativeTracks {
    pub layers: Vec<(u32, InstanceId, f64)>,
    pub rules: Vec<PinLayer>,
    pub viewport: f64,
    pub scale: f64,
}

impl NativeTracks {
    pub fn retains(&self, index: usize, old: &Self, was: usize) -> bool {
        self.layers[index].2 == old.layers[was].2 && self.scale == old.scale && self.viewport == old.viewport
            && self.rules.get(index) == old.rules.get(was) && self.leaders(index).eq(old.leaders(was))
    }

    pub fn leaders(&self, at: usize) -> impl Iterator<Item = PinBounds> + '_ {
        self.rules.get(at).filter(|p| p.level != 0).into_iter().flat_map(|pin| {
            self.rules.iter().filter(move |other| pin.follows(other)).map(|l| l.bounds)
        })
    }
}

#[derive(Default)]
pub struct RowPins {
    source: u64,
    pub scroll: Option<u32>,
    list: Option<List>,
    anchor: f64,
    previous: f64,
    revision: u64,
    viewport: Option<(usize, Range<usize>)>,
    held: BTreeMap<String, bool>,
    placed: Map<InstanceId, Placed>,
    frozen: Option<Frozen>,
    waiting: Option<Arc<Mutex<Published>>>,
    release: Option<(u64, Transition)>,
    moves: Map<InstanceId, Vec<Move>>,
    rest: Option<f64>,
    slides: bool,
    scale: f64,
    pub motions: Map<InstanceId, Motion>,
    pub departing: bool,
    flight_end: Option<f64>,
    pub tracks: NativeTracks,
    pub previous_tracks: Option<NativeTracks>,
    pub moved: bool,
    pub regroup: bool,
    pub native_offset: f64,
}

fn relative(bounds: PinBounds, offset: f64) -> PinBounds {
    PinBounds { start: bounds.start - offset, end: bounds.end - offset, ..bounds }
}

impl RowPins {
    pub fn pending_release(&self) -> bool { self.release.is_some() }

    pub fn residual(&self, id: InstanceId) -> f64 { self.motions.get(&id).map_or(0., |m| m.residual) }

    fn bind(&mut self, tracks: NativeTracks) {
        if self.tracks != tracks {
            self.previous_tracks.get_or_insert(std::mem::replace(&mut self.tracks, tracks));
        }
    }

    fn position(&mut self, page: &mut Page<'_>, spans: &[(InstanceId, f64, PinSpan, Option<(PinBounds, f64)>)], offset: f64) -> Result<()> {
        let previous = page.track_pins(spans, offset, self.scale)?;
        let plan = page.pin_scroll().ok_or(Error::InvalidReference)?;
        self.regroup |= previous.as_ref().is_none_or(|old| old.local != plan.local || old.tracks != plan.tracks);
        self.moved |= self.regroup || previous.as_ref().is_none_or(|old| old.offset != plan.offset);
        Ok(())
    }

    pub fn schedule(&self) -> (bool, f64) {
        (!self.moves.is_empty(), self.rest.unwrap_or(f64::INFINITY))
    }

    fn changes(&mut self, next: BTreeMap<String, bool>, notices: &mut Vec<Notice>) {
        for id in self.held.keys().filter(|id| !next.contains_key(*id)) {
            notices.push(Notice::Held(id.clone(), false, false));
        }
        for (id, &away) in &next {
            if self.held.get(id) != Some(&away) { notices.push(Notice::Held(id.clone(), true, away)) }
        }
        self.held = next;
    }

    fn read_list(&mut self, source: Option<&mut Page<'_>>, follow: &mut Follow, now: f64) -> Result<Option<List>> {
        if follow.holding || follow.release.is_some() { self.release = None; }
        let Some(page) = source else {
            self.waiting = None;
            self.scroll = None;
            return Ok(None)
        };
        if page.host_changed {
            let readers = self.waiting.get_or_insert_with(|| page.wait_for_rows());
            let rows = readers.lock().map_err(|_| Error::PageFault)?;
            if let Some(release) = follow.release.take() {
                self.release = Some((rows.turn, release));
            }
            if self.release.as_ref().is_some_and(|(turn, _)| *turn == rows.turn) { follow.holding = true; }
            if rows.turn == 0 { return Ok(self.list.clone()) }
            self.scroll = rows.scroll;
            return rows.list.clone()
        }
        let readers = self.waiting.take();
        let saved = readers.as_ref().map(|readers| readers.lock()).transpose().map_err(|_| Error::PageFault)?;
        let previous = saved.as_deref().and_then(Published::previous).or(self.list.as_ref());
        self.scroll = page.scroll_instance(None);
        match self.scroll {
            Some(at) => page.pin_list(at, previous, Some(follow), now),
            None => Ok(None),
        }
    }

    pub fn read(&mut self, page: &Page<'_>, source: Option<&mut Page<'_>>, follow: &mut Follow, surface: Surface) -> Result<Vec<Notice>> {
        let mut notices = Vec::new();
        self.previous_tracks = None;
        self.moved = false;
        self.regroup = false;
        if self.source != follow.source {
            if self.rest.is_some() { notices.push(Notice::Scrolling(false)); }
            *self = Self { source: follow.source, held: std::mem::take(&mut self.held),
                previous_tracks: (!self.tracks.layers.is_empty()).then(|| std::mem::take(&mut self.tracks)),
                moved: true, ..Self::default() };
        }
        if (follow.holding || follow.release.is_some()) && self.frozen.is_none() && let Some(list) = &self.list {
            let mut pins = self.placed.clone();
            for (id, pin) in &mut pins {
                let drift = self.anchor - list.offset;
                pin.resting = relative(pin.resting, -drift);
                pin.top += pin.drift(drift) + self.motions.get(id).map_or(0., |m| m.residual);
            }
            self.moves.clear();
            self.frozen = Some(Frozen { list: list.clone(), pins });
        }
        self.motions.clear();
        if follow.flight_end.is_none() { self.flight_end = None; }
        let list = self.read_list(source, follow, surface.now)?;
        if !follow.holding && let Some((_, release)) = self.release.take() && surface.now < release.start + release.duration {
            follow.release = Some(release);
        }
        if let Some(list) = &list {
            if page.session.has_handler("rowPinScroll") && self.list.as_ref().is_some_and(|old| list.moved(old)) {
                if self.rest.is_none() { notices.push(Notice::Scrolling(true)); }
                self.rest = Some(surface.now + 0.2);
            }
            if (!follow.holding || self.frozen.is_none()) && page.session.has_handler("rowPinRows") {
                let offset = if follow.native { list.offset } else { follow.path.last().copied().unwrap_or(list.offset) };
                let range = list.rows.range(offset, list.height, Some(self.viewport.clone().unwrap_or_default()));
                if !range.is_empty() {
                    self.viewport = Some((list.rows.offsets.len(), range.clone()));
                    notices.push(Notice::Window(range));
                }
            }
        }
        if self.rest.is_some_and(|t| surface.now >= t) {
            self.rest = None;
            notices.push(Notice::Scrolling(false));
        }
        self.slides &= !follow.holding && self.frozen.is_none() && self.moves.is_empty() && follow.path.is_empty()
            && self.list.as_ref().zip(list.as_ref()).is_some_and(|(a, b)| a.same_geometry(b));
        self.previous = self.list.as_ref().map_or(0., |old| old.offset);
        self.list = list;
        Ok(notices)
    }

    pub fn render(&mut self, page: &mut Page<'_>, follow: &Follow, surface: Surface, host: &mut (impl TextHost + AccessHost),
        mut notices: Vec<Notice>, mut glide: impl FnMut(&[f64]) -> Vec<(f64, f64)>) -> Result<()> {
        Session::project_with(page, |page| &mut page.session, |page| {
            let (mut notices, mut scroll): (Vec<_>, Vec<_>) = notices.drain(..).partition(|n| matches!(n, Notice::Window(_)));
            for pass in 0..=4 {
                if !notices.is_empty() {
                    let args: Vec<_> = notices.iter().map(|notice| match notice {
                        Notice::Window(r) => ("rowPinRows", vec![Input::Int(r.start as i64), Input::Int((r.end - 1) as i64)]),
                        Notice::Held(id, held, away) => ("rowPinHeld", vec![Input::Text(id), Input::Bool(*held), Input::Bool(*away)]),
                        Notice::Scrolling(moving) => ("rowPinScroll", vec![Input::Bool(*moving)]),
                    }).collect();
                    let events: Vec<_> = args.iter().map(|(name, values)| Event::Handler(name, values)).collect();
                    let geometry = Surface { collecting_pins: page.layout.limits.draws_pins, ..surface };
                    page.step(&events, &[], geometry, host)?;
                }
                notices = self.place(page, follow, surface, &mut glide)?;
                notices.append(&mut scroll);
                if notices.is_empty() || pass == 4 { break }
            }
            if page.host_changed { page.step(&[], &[], surface, host)?; }
            if self.moved && surface.host_row_tracks {
                let places = page.places();
                if let Some(state) = &mut page.interaction && state.controls.resting_pointer().is_some() {
                    state.resting.stir(places, true);
                    page.look_again(surface, host)?;
                }
            }
            Ok(())
        })
    }

    fn place(&mut self, page: &mut Page<'_>, follow: &Follow, surface: Surface,
        mut glide: impl FnMut(&[f64]) -> Vec<(f64, f64)>) -> Result<Vec<Notice>> {
        let scale = surface.grid.density().max(1.);
        let native = follow.native;
        let previous = page.pin_scroll().map(|p| p.offset);
        if let Some(list) = &self.list && self.slides && scale == self.scale && self.revision == page.session.revision() && page.slide_pins(list.offset) {
            self.moved |= previous != page.pin_scroll().map(|p| p.offset);
            self.native_offset = list.offset;
            return Ok(Vec::new());
        }
        self.revision = page.session.revision();
        let entries = page.entries();
        let mut spans = Vec::with_capacity(entries.len());
        let mut held = BTreeMap::new();
        self.slides = false;
        self.scale = scale;
        self.departing = false;
        if let Some(list) = &self.list {
            let offset = list.offset;
            if self.frozen.is_some() && follow.holding {
                let old = page.pin_scroll().map(|p| p.screen()).unwrap_or_default();
                for entry in &entries {
                    spans.push((entry.id, old.get(&entry.id).copied().unwrap_or(PARKED), PinSpan::default(), None));
                }
                if native && !self.tracks.layers.iter().map(|t| (t.0, t.1)).eq(entries.iter().map(|e| (e.at, e.id))) {
                    let layers = entries.iter().zip(&spans).map(|(e, &(_, shift, _, _))| (e.at, e.id, shift)).collect();
                    self.bind(NativeTracks { layers, scale, ..NativeTracks::default() });
                    self.native_offset = 0.;
                }
                self.position(page, &spans, 0.)?;
                return Ok(Vec::new());
            }
            let mut tracks = NativeTracks {
                rules: entries.iter().map(|e| e.rule.layer(list).unwrap_or_default()).collect(),
                layers: if native { entries.iter().map(|e| (e.at, e.id, list.y - e.y)).collect() } else { Vec::new() },
                scale, viewport: list.height,
            };
            let mut leaders = vec![0; entries.len()];
            let mut placed = Map::with_capacity_and_hasher(entries.len(), Default::default());
            let new_flight = follow.flight_end.zip(self.flight_end).is_none_or(|(end, old)| (end - old).abs() > 1e-7);
            self.flight_end = follow.flight_end;
            let spot = if native { offset } else { follow.path.last().copied().unwrap_or(offset) };
            let can_hop = !surface.reduces_motion && self.frozen.is_none() && follow.path.is_empty()
                && !follow.suppress_hop && (0.0..=list.limit).contains(&offset);
            for (index, (entry, layer)) in entries.iter().zip(&tracks.rules).enumerate() {
                let id = entry.id;
                if layer.edge == 0 {
                    self.moves.remove(&id);
                    self.motions.remove(&id);
                    let previous = self.placed.get(&id).filter(|old| old.first == entry.rule.first && old.last == entry.rule.last);
                    let mut shift = PARKED;
                    if let Some(old) = previous && let Some(plan) = page.pin_scroll() && let Some(&local) = plan.local.get(&id) {
                        shift = if plan.fixed(id) { local } else { local - plan.offset };
                        placed.insert(id, old.clone());
                    }
                    if native { tracks.layers[index].2 = shift; }
                    spans.push((id, shift, PinSpan::default(), None));
                    continue;
                }
                let count = layer.leaders(&tracks.rules, &mut leaders);
                let leading = &leaders[..count];
                let bounds = layer.bounds;
                let above = leading.iter().map(|&i| tracks.rules[i].bounds);
                let pin = bounds.along(offset, scale, list.height, above.clone(), &follow.path, native || follow.path.is_empty(), spot);
                let rule = &entry.rule;
                if pin.held {
                    held.insert(rule.id.clone(), pin.away);
                } else if follow.keep_departing && pin.top + bounds.height <= offset && let Some(&away) = self.held.get(&rule.id) {
                    held.insert(rule.id.clone(), away);
                    self.departing = true;
                }
                let leader = usize::try_from(pin.leader).ok().map(|n| entries[leading[n]].rule.id.clone());
                let top = pin.top - offset;
                let resting = relative(bounds, offset);
                let mut shift = pin.shift + list.y - entry.y;
                if self.placed.get(&id).is_some_and(|old| old.first != rule.first || old.last != rule.last) {
                    self.moves.remove(&id);
                }
                let mut motion = Motion::default();
                if can_hop && let Some(old) = self.placed.get(&id)
                    && old.leader.is_some() && leader.is_some() && old.leader != leader {
                    let distance = old.top + old.drift(self.anchor - self.previous) - top;
                    if distance.abs() > 0.25 { motion.hop = Some((distance, HOP_DURATION)) }
                }
                if !surface.reduces_motion && let Some(release) = &follow.release && let Some(old) = &self.frozen {
                    motion.release = old.release(entry, resting, top);
                    if native && release.start < surface.now {
                        motion.begin_offset = release.start - surface.now;
                    }
                }
                let keeps_glide = || {
                    let old = &self.tracks;
                    let was = if old.layers.get(index).is_some_and(|layer| layer.1 == id) { Some(index) }
                        else { old.layers.iter().position(|layer| layer.1 == id) };
                    was.is_some_and(|was| tracks.retains(index, old, was))
                };
                if native && !follow.path.is_empty() && (new_flight || !keeps_glide()) {
                    let mut turns = Vec::new();
                    bounds.turns(above.clone(), |y| turns.push(y));
                    motion.glide = glide(&turns);
                    for (_, y) in &mut motion.glide {
                        *y = bounds.placement(*y, scale, list.height, above.clone()).top - *y - top;
                    }
                }
                if !native { shift += motion.play(id, &mut self.moves, follow, surface); }
                if motion.residual != 0. || motion.hop.is_some() || !motion.release.is_empty() || !motion.glide.is_empty() {
                    self.motions.insert(id, motion);
                }
                spans.push((id, shift, pin.span, (!native && leading.is_empty()).then_some((bounds, pin.shift))));
                placed.insert(id, Placed { first: rule.first.clone(), last: rule.last.clone(), top, resting, leader, content: pin.span.content });
            }
            self.moves.retain(|id, moves| placed.contains_key(id) && !moves.is_empty());
            self.anchor = offset;
            self.previous = offset;
            self.placed = placed;
            self.frozen = follow.holding.then(|| Frozen { list: list.clone(), pins: self.placed.clone() });
            self.slides = !self.departing && !follow.holding && self.moves.is_empty() && follow.path.is_empty();
            if native {
                self.bind(tracks);
                self.native_offset = offset;
            }
            self.position(page, &spans, offset)?;
        } else {
            self.placed.clear();
            self.frozen = None;
            self.moves.clear();
            self.viewport = None;
            if follow.source != 0 {
                spans.extend(entries.iter().map(|entry| (entry.id, PARKED, PinSpan::default(), None)));
            }
            if native {
                let layers = entries.iter().zip(&spans).map(|(e, &(_, shift, _, _))| (e.at, e.id, shift)).collect();
                self.bind(NativeTracks { layers, scale, ..NativeTracks::default() });
                self.native_offset = 0.;
            }
            self.position(page, &spans, 0.)?;
        }
        let mut notices = Vec::new();
        self.changes(held, &mut notices);
        if !page.session.has_handler("rowPinHeld") { notices.clear(); }
        Ok(notices)
    }
}
