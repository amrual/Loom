use crate::media_clock::{MediaClock, MediaEvent, MediaShown, MediaSource, MediaTimeline};
use std::collections::{HashMap, HashSet, VecDeque};

#[path = "reel.rs"]
mod reel;
pub use reel::Reel;

pub const MAX_FRAME_SIDE: u32 = 16_384;
pub const MAX_FRAME_BYTES: usize = 256 << 20;
pub const MAX_ROW_BYTES: usize = MAX_FRAME_SIDE as usize * 4 + 4096;
pub const MAX_BATCH_FRAMES: usize = 4;
pub const MAX_BATCH_STEP: usize = 2;
pub const MAX_FRAME_INDEX: usize = 100_000;
pub const FRAME_RATES: std::ops::RangeInclusive<u32> = 1..=240;
pub const SHOWN_RATE: u32 = 60;
pub const STORE_BYTES: usize = 64 << 20;
pub const MAX_KEY_BYTES: usize = 4096;
const BATCH_BYTES: usize = 1 << 20;
const CLIP_FRAMES: usize = 64;
const KEEP_SECONDS: f64 = 2.;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrameKey {
    pub key: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameAsk {
    Open { key: String },
    Frames { request: u64, frame: FrameKey, first: usize, count: usize, step: usize },
    Close { key: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    pub rate: u32,
    pub tintable: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FramePixels {
    pub row_bytes: usize,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameShown {
    pub index: Option<usize>,
    pub moves: bool,
    pub next_event: Option<f64>,
    pub identical_frames: bool,
    pub tintable: bool,
    pub events: Vec<MediaEvent>,
}

enum SourceState {
    Opening(u64),
    Ready(FrameInfo, MediaTimeline),
    Failed,
}

struct Source {
    state: SourceState,
    used: f64,
    visible: bool,
}

#[derive(Clone, Copy)]
struct Batch {
    request: u64,
    first: usize,
    count: usize,
    step: usize,
}

struct Pictures<P> {
    frames: HashMap<usize, (P, usize)>,
    players: Vec<reel::Playing>,
    asked: Option<Batch>,
    latest: Option<usize>,
    on_screen: Option<usize>,
    failed: bool,
    tintable: bool,
    loops: bool,
    identical_frames: bool,
    total: usize,
    used: f64,
    visible: bool,
}

impl<P> Pictures<P> {
    fn late(&self, clip: &Clip, shown: Option<usize>, wanted: usize, repeats: bool) -> Option<usize> {
        let (range, length) = (clip.first..=clip.last, clip.last - clip.first + 1);
        let behind = |at: usize| (wanted + length).saturating_sub(at) % length;
        let eligible = |at: usize| {
            range.contains(&at) && (repeats || at <= wanted)
                && shown.filter(|own| range.contains(own)).is_none_or(|own| behind(at) < behind(own))
        };
        if shown.is_some() {
            return self.latest.filter(|&at| self.frames.contains_key(&at) && eligible(at));
        }
        self.frames.keys().copied().filter(|&at| eligible(at)).min_by_key(|&at| behind(at))
    }
}

impl<P> Default for Pictures<P> {
    fn default() -> Self {
        Self { frames: HashMap::new(), players: Vec::new(), asked: None, latest: None, on_screen: None, failed: false, tintable: false, loops: false, identical_frames: false, total: 0, used: 0., visible: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ClockId {
    Shared(u64, String),
    Own(u64, u64),
}

#[derive(Clone, Copy)]
struct Clip {
    first: usize,
    last: usize,
    end: usize,
    step: usize,
    passes: u32,
    retained: bool,
}

impl Clip {
    fn frames(self) -> usize {
        (self.last - self.first) / self.step + 1
    }

    fn hold(self, ahead: &mut Vec<usize>) {
        ahead.clear();
        ahead.extend((self.first..=self.last).step_by(self.step));
        if !ahead.contains(&self.end) { ahead.push(self.end); }
    }
}

#[derive(Default)]
struct Clock {
    key: String,
    clip: Option<Clip>,
    clock: MediaClock,
    at: f64,
    shown: Option<MediaShown>,
    last_frame: Option<usize>,
    keeps: bool,
}

struct Element {
    name: String,
    clock: ClockId,
    frame: FrameKey,
    picture: Option<(FrameKey, usize)>,
    index: Option<usize>,
    ahead: Vec<usize>,
    turn: u64,
    told: Option<String>,
    has_failed: bool,
    shown_in_view: bool,
    is_still_reel: bool,
}

pub struct FrameStore<P = FramePixels> {
    sources: HashMap<String, Source>,
    pictures: HashMap<FrameKey, Pictures<P>>,
    clocks: HashMap<ClockId, Clock>,
    elements: HashMap<(u64, u64), Element>,
    kept_owners: HashSet<u64>,
    reels_changed: bool,
    asks: VecDeque<FrameAsk>,
    request: u64,
    bytes: usize,
    turns: HashMap<u64, u64>,
    refused: HashMap<(u64, u64), (String, u64)>,
    now: f64,
    is_active: bool,
    is_reduced: bool,
    budget: reel::Budget,
}

impl<P> Default for FrameStore<P> {
    fn default() -> Self {
        Self {
            sources: HashMap::new(),
            pictures: HashMap::new(),
            clocks: HashMap::new(),
            elements: HashMap::new(),
            kept_owners: HashSet::new(),
            reels_changed: false,
            asks: VecDeque::new(),
            request: 0,
            bytes: 0,
            turns: HashMap::new(),
            refused: HashMap::new(),
            now: 0.,
            is_active: false,
            is_reduced: false,
            budget: Default::default(),
        }
    }
}

pub fn frame_key(name: &str) -> Option<&str> {
    let mut parts = name.strip_prefix("frames:")?.split(':');
    let key = parts.next().filter(|key| !key.is_empty())?;
    parts.next().filter(|mode| ["loop", "once", "still"].contains(mode))?;
    let is_option = |part: &str| {
        ["tint", "paused", "keep"].contains(&part)
            || part.split_once('=').is_some_and(|(name, _)| ["count", "end", "from", "to", "rate", "play", "at"].contains(&name))
    };
    parts.all(is_option).then_some(key)
}

fn stride(rate: u32, source: &MediaSource<'_>) -> usize {
    rate.div_ceil(source.rate().map_or(SHOWN_RATE, |rate| rate.clamp(1, SHOWN_RATE))).max(1) as usize
}

fn end_frame(source: &MediaSource<'_>, (first, last): (usize, usize)) -> usize {
    if source.has("end=first") { first } else { last }
}

fn is_over(source: &MediaSource<'_>, (first, last): (usize, usize), rate: u32, elapsed: f64) -> bool {
    !source.repeats() && elapsed >= (last - first + 1) as f64 / f64::from(rate) * f64::from(source.passes())
}

fn batch_capacity(frame: &FrameKey) -> usize {
    let bytes = frame.width as usize * 4 * frame.height as usize;
    MAX_BATCH_FRAMES.min((BATCH_BYTES / bytes).max(1))
}

impl Clip {
    fn upcoming<P>(
        self, from: usize, plays: bool, repeats: bool, frame: &FrameKey, pictures: &mut Pictures<P>,
        ahead: &mut Vec<usize>, request: &mut u64, asks: &mut VecDeque<FrameAsk>,
    ) {
        let capacity = if plays { batch_capacity(frame) } else { 1 };
        let depth = if plays { capacity + capacity / 2 + 1 } else { 1 };
        ahead.clear();
        ahead.push(from);
        let mut index = from;
        while ahead.len() < depth {
            index += self.step;
            if index > self.last {
                if !repeats { break; }
                index = self.first;
            }
            if ahead.contains(&index) { break; }
            ahead.push(index);
        }
        if plays && !repeats && ahead.len() < depth && !ahead.contains(&self.end) {
            ahead.push(self.end);
        }
        if pictures.failed || pictures.asked.is_some() { return; }
        let ready = ahead.iter().take_while(|at| pictures.frames.contains_key(at)).count();
        if ready > capacity.div_ceil(2) || ready == ahead.len() { return; }
        let first = ahead[ready];
        let step = self.step.min(MAX_BATCH_STEP);
        let count = if self.step > MAX_BATCH_STEP { 1 } else { capacity.min((self.last - first) / step + 1) };
        let count = (0..count).take_while(|number| !pictures.frames.contains_key(&(first + number * step))).count();
        *request += 1;
        pictures.asked = Some(Batch { request: *request, first, count, step });
        #[cfg(feature = "redraw_log")]
        crate::redraw_events::on_frame_ask(first);
        asks.push_back(FrameAsk::Frames { request: *request, frame: frame.clone(), first, count, step });
    }
}

impl FrameStore {
    pub fn deliver(&mut self, request: u64, row_bytes: usize, bytes: &[u8]) -> bool {
        self.deliver_with(request, row_bytes, bytes, |_, bytes| Some(FramePixels { row_bytes, bytes: bytes.to_vec() }))
    }
}

impl<P> FrameStore<P> {
    pub fn begin(&mut self, owner: u64, now: f64, is_active: bool, is_reduced: bool) {
        *self.turns.entry(owner).or_default() += 1;
        (self.now, self.is_active, self.is_reduced) = (now, is_active, is_reduced);
    }

    pub fn keep_owner(&mut self, owner: u64) {
        self.kept_owners.insert(owner);
    }

    fn in_another_size(&self, frame: &FrameKey, source: &MediaSource<'_>, wanted: Option<usize>) -> Option<(&FrameKey, usize)> {
        let side = |frame: &FrameKey| (u64::from(frame.width), u64::from(frame.height));
        let (width, height) = side(frame);
        self.pictures
            .iter()
            .filter(|(other, pictures)| {
                let (w, h) = side(other);
                other.key == frame.key && *other != frame && !pictures.frames.is_empty() && (w * height).abs_diff(h * width) <= w.max(h)
            })
            .filter_map(|(other, pictures)| {
                let range = source.range(pictures.total)?;
                let is_held = |at: &usize| (range.0..=range.1).contains(at) && pictures.frames.contains_key(at);
                let near = || pictures.on_screen.or(pictures.latest).filter(|_| source.repeats() && source.resting(range).is_none());
                Some((other, source.resting(range).or(wanted).filter(is_held).or_else(|| near().filter(is_held))?))
            })
            .min_by_key(|(other, _)| (other.width < frame.width, other.width.abs_diff(frame.width)))
    }

    pub fn show(&mut self, owner: u64, element: u64, name: &str, width: u32, height: u32, is_shown: bool) -> FrameShown {
        let mut shown = FrameShown { index: None, moves: false, next_event: None, identical_frames: false, tintable: false, events: Vec::new() };
        let Some(source) = MediaSource::read(name) else { return shown };
        let Some(key) = frame_key(name).filter(|key| key.len() <= MAX_KEY_BYTES) else {
            let turn = self.turns.get(&owner).copied().unwrap_or(0);
            if self.refused.insert((owner, element), (name.to_owned(), turn)).is_none_or(|(before, _)| before != name) {
                shown.events.push(MediaEvent::Failed);
            }
            return shown;
        };
        self.refused.remove(&(owner, element));
        if !(1..=MAX_FRAME_SIDE).contains(&width)
            || !(1..=MAX_FRAME_SIDE).contains(&height)
            || width as usize * 4 * height as usize > MAX_FRAME_BYTES
        {
            return shown;
        }
        let frame = FrameKey { key: key.to_owned(), width, height };
        let (now, turn) = (self.now, self.turns.get(&owner).copied().unwrap_or(0));
        let element = (owner, element);
        let asks = &mut self.asks;
        let opened = self.sources.entry(frame.key.clone()).or_insert_with(|| {
            asks.push_back(FrameAsk::Open { key: frame.key.clone() });
            self.request += 1;
            Source { state: SourceState::Opening(self.request), used: now, visible: true }
        });
        opened.used = now;
        let pictures = self.pictures.entry(frame.clone()).or_default();
        pictures.used = now;
        shown.tintable = pictures.tintable;
        let id = if source.repeats() { ClockId::Shared(owner, name.to_owned()) } else { ClockId::Own(owner, element.1) };
        if !is_shown
            && let Some(existing) = self.elements.get(&element)
            && existing.turn == turn && existing.shown_in_view && existing.frame == frame && existing.clock == id
        {
            shown.index = existing.picture.as_ref().map(|picture| picture.1);
            return shown;
        }
        if matches!(id, ClockId::Own(..))
            && (self.elements.get(&element).is_some_and(|known| known.frame.key != frame.key)
                || self.clocks.get(&id).is_some_and(|clock| !clock.key.is_empty() && clock.key != frame.key))
        {
            self.clocks.remove(&id);
        }
        let previous = self.elements.get(&element).filter(|known| known.frame == frame && known.clock == id);
        let mut index = previous.and_then(|known| known.index)
            .or_else(|| self.clocks.get(&id).filter(|c| c.key == frame.key).and_then(|c| c.last_frame).filter(|at| pictures.frames.contains_key(at)));
        let mut told = self.elements.get(&element).and_then(|known| known.told.clone());
        let mut has_failed = self.elements.get(&element).is_some_and(|known| known.has_failed && known.frame.key == frame.key);
        let mut ahead = Vec::new();
        let mut total = None;
        let in_clip = |at: usize, count| source.range(count).is_some_and(|range| {
            source.resting(range).map_or((range.0..=range.1).contains(&at), |still| at == still)
        });
        if let SourceState::Ready(info, timeline) = &opened.state
            && let Some(range @ (first, _)) = source.range(info.frames)
        {
            total = Some(info.frames);
            (pictures.tintable, shown.tintable) = (info.tintable, info.tintable);
            pictures.identical_frames &= pictures.total == info.frames;
            (pictures.loops, pictures.total) = (pictures.loops || source.repeats(), info.frames);
            let resting = source.resting(range);
            let holds = self.is_reduced && source.repeats() && resting.is_none();
            let every = stride(info.rate, &source);
            let clip = Clip { first, last: range.1, end: end_frame(&source, range), step: every, passes: source.passes(), retained: false };
            let is_new_clock = !self.clocks.contains_key(&id);
            let waits = is_new_clock && !pictures.frames.contains_key(&first);
            let mut kept = None;
            let (wanted, plays) = if waits {
                let stands = resting.is_some() || ["paused", "manual"].iter().any(|flag| source.has(flag));
                (resting.unwrap_or(first), is_shown && self.is_active && !holds && !stands && info.frames > 1)
            } else if !is_shown {
                let elapsed = self.clocks.get(&id).map_or(0., |clock| clock.clock.elapsed(now.max(clock.at)));
                let passed = (elapsed * f64::from(info.rate) + 1e-9) as usize;
                let stands = resting.unwrap_or(match () {
                    _ if is_over(&source, range, info.rate, elapsed) => end_frame(&source, range),
                    _ => first + passed % (range.1 - first + 1) / every * every,
                });
                let held = index.filter(|at| pictures.frames.contains_key(at))
                    .or_else(|| pictures.late(&clip, index, stands, source.repeats()))
                    .or_else(|| self.clocks.contains_key(&id).then_some(pictures.on_screen).flatten().filter(|at| in_clip(*at, info.frames) && pictures.frames.contains_key(at) && (source.repeats() || *at <= stands)))
                    .unwrap_or(stands);
                (if pictures.frames.contains_key(&stands) { stands } else { held }, false)
            } else {
                let clock = self.clocks.entry(id.clone()).or_default();
                #[cfg(feature = "redraw_log")]
                if is_new_clock {
                    crate::redraw_events::on_clock_create(owner, element.1, &frame.key, matches!(id, ClockId::Shared(..)));
                }
                if clock.key != frame.key {
                    clock.key.clone_from(&frame.key);
                    clock.last_frame = None;
                }
                clock.keeps |= source.has("keep") || source.passes() > 1 || self.kept_owners.contains(&owner);
                let at = if is_new_clock { now } else { now.max(clock.at) };
                let media = match &clock.shown {
                    Some(media) if clock.at == at && matches!(id, ClockId::Shared(..)) => media.clone(),
                    _ => {
                        let media = clock.clock.show(&source, timeline, at, self.is_active);
                        (clock.at, clock.shown) = (at, Some(media.clone()));
                        media
                    }
                };
                let retained = clock.clip.is_some_and(|clip| clip.retained);
                let mut clip = clip;
                clip.retained = retained;
                clock.clip = (media.moves && !holds).then_some(clip);
                if retained { kept = clock.clip; }
                shown.next_event = clock.clip.map(|_| {
                    let next = clock.clock.next_event(&source, range, every, pictures.failed) as f64 - 1e-9;
                    next / f64::from(info.rate) - clock.clock.elapsed(at)
                });
                shown.events = media.events;
                shown.events.retain(|event| !matches!(event, MediaEvent::Loaded { .. }));
                let is_done = is_over(&source, range, info.rate, clock.clock.elapsed(at)) || resting.is_some();
                let wanted = match () {
                    _ if holds => first,
                    _ if is_done => media.frame,
                    _ => first + (media.frame - first) / every * every,
                };
                (wanted, media.moves && !holds)
            };
            clip.upcoming(wanted, plays, source.repeats(), &frame, pictures, &mut ahead, &mut self.request, asks);
            if pictures.frames.contains_key(&wanted) {
                (index, shown.moves) = (Some(wanted), plays);
                let steps = (range.1 - first) / every + 1;
                shown.identical_frames = source.repeats() && (steps == 1 || pictures.identical_frames
                    && (pictures.frames.len() == info.frames || pictures.frames.len() >= steps
                        && (first..=range.1).step_by(every).all(|at| pictures.frames.contains_key(&at))));
            } else {
                let available = |at: &usize| in_clip(*at, pictures.total) && pictures.frames.contains_key(at);
                index = index.filter(available);
                index = pictures.late(&clip, index, wanted, source.repeats()).filter(available).or(index)
                    .or(pictures.on_screen.filter(|at| available(at) && (source.repeats() || self.clocks.contains_key(&id) && *at <= wanted)));
                shown.moves = plays && index.is_some() && !waits && !pictures.failed;
            }
            if let Some(clip) = kept { clip.hold(&mut ahead); }
        }
        if total.is_none() {
            let resting = source.range(pictures.total).and_then(|range| source.resting(range));
            let last = self.clocks.get(&id).filter(|c| c.key == frame.key).and_then(|c| c.last_frame);
            index = resting
                .or(last.filter(|at| in_clip(*at, pictures.total)))
                .or_else(|| pictures.on_screen.filter(|at| {
                    in_clip(*at, pictures.total) && (source.repeats() || *at == 0 && last.is_none())
                }))
                .filter(|at| pictures.frames.contains_key(at));
        }
        if let Some(at) = index
            && let Some(clock) = self.clocks.get_mut(&id).filter(|c| c.key == frame.key)
        {
            clock.last_frame = Some(at);
        }
        pictures.on_screen = index.or(pictures.on_screen);
        let is_gone = matches!(opened.state, SourceState::Failed) || pictures.failed && pictures.frames.is_empty();
        let is_broken = matches!(opened.state, SourceState::Failed) || pictures.failed;
        let picture = index.map(|index| (frame.clone(), index)).or_else(|| {
            let (old, at) = self.elements.get(&element)?.picture.clone()?;
            let cached = self.pictures.get(&old)?;
            let same_clip = old.key == frame.key && in_clip(at, cached.total);
            ((same_clip || source.has("keep") && !is_gone) && cached.frames.contains_key(&at)).then_some((old, at))
        });
        shown.index = picture.as_ref().map(|picture| picture.1);
        #[cfg(feature = "redraw_log")]
        if let (Some(at), Some(count), SourceState::Ready(info, _)) = (shown.index, total, &opened.state) {
            crate::redraw_events::on_show_frame(owner, element.1, &frame.key, at, count, source.repeats(), now, info.rate);
        }
        if let Some((old, _)) = &picture {
            shown.tintable = self.pictures.get(old).is_some_and(|pictures| pictures.tintable);
        }
        if !is_broken && picture.as_ref().is_some_and(|picture| picture.0 == frame) {
            has_failed = false;
        }
        if let Some(frames) = total
            && picture.as_ref().is_some_and(|picture| picture.0.key == frame.key)
            && told.as_deref() != Some(&frame.key)
            && !has_failed
        {
            shown.events.insert(0, MediaEvent::Loaded { frames });
            told = Some(frame.key.clone());
        }
        if is_broken && !has_failed {
            shown.events.push(MediaEvent::Failed);
            has_failed = true;
        }
        if is_broken {
            shown.events.retain(|event| !matches!(event, MediaEvent::Ended { .. }));
        }
        let picture = picture.or_else(|| {
            let (other, at) = self.in_another_size(&frame, &source, ahead.first().copied())?;
            (shown.index, shown.tintable) = (Some(at), self.pictures.get(other)?.tintable);
            Some((other.clone(), at))
        });
        self.unplay(element);
        let name = self.elements.remove(&element).map(|known| known.name).filter(|known| known == name).unwrap_or_else(|| name.to_owned());
        self.elements.insert(element, Element { name, clock: id, frame, picture, index, ahead, turn, told, has_failed, shown_in_view: is_shown, is_still_reel: false });
        shown
    }

    pub fn end(&mut self, owner: u64) {
        let turn = self.turns.get(&owner).copied().unwrap_or(0);
        self.release_reels(owner, Some(turn));
        self.elements.retain(|&(of, _), element| of != owner || element.turn == turn);
        self.refused.retain(|&(of, _), &mut (_, shown)| of != owner || shown == turn);
        self.sweep();
    }

    pub fn close(&mut self, owner: u64) {
        self.release_reels(owner, None);
        self.turns.remove(&owner);
        self.kept_owners.remove(&owner);
        self.clocks.retain(|id, _| !matches!(id, ClockId::Shared(page, _) | ClockId::Own(page, _) if *page == owner));
        self.refused.retain(|&(of, _), _| of != owner);
        self.elements.retain(|&(of, _), _| of != owner);
        self.sweep();
    }

    pub fn close_owners(&mut self, mut closed: impl FnMut(u64) -> bool) {
        let mut stale = HashSet::new();
        for &owner in self.turns.keys().chain(&self.kept_owners) {
            if closed(owner) { stale.insert(owner); }
        }
        for id in self.clocks.keys() {
            let owner = match *id { ClockId::Shared(page, _) | ClockId::Own(page, _) => page };
            if closed(owner) { stale.insert(owner); }
        }
        for &(owner, _) in self.elements.keys() {
            if closed(owner) { stale.insert(owner); }
        }
        for &(owner, _) in self.refused.keys() {
            if closed(owner) { stale.insert(owner); }
        }
        if stale.is_empty() { return; }
        for &owner in &stale {
            self.release_reels(owner, None);
            self.turns.remove(&owner);
            self.kept_owners.remove(&owner);
        }
        self.clocks.retain(|id, _| {
            let owner = match *id { ClockId::Shared(page, _) | ClockId::Own(page, _) => page };
            !stale.contains(&owner)
        });
        self.refused.retain(|&(of, _), _| !stale.contains(&of));
        self.elements.retain(|&(of, _), _| !stale.contains(&of));
        self.sweep();
    }

    pub fn age(&mut self, now: f64) {
        self.now = now;
        let mut expires = false;
        for source in self.sources.values_mut() {
            if source.visible {
                source.used = now;
            } else {
                expires |= matches!(source.state, SourceState::Failed) || now - source.used > KEEP_SECONDS;
            }
        }
        for pictures in self.pictures.values_mut().filter(|pictures| pictures.visible) {
            pictures.used = now;
        }
        if expires || self.reels_changed {
            self.sweep();
        }
    }

    fn sweep(&mut self) {
        self.reels_changed = false;
        let now = self.now;
        let mut seen: HashSet<&ClockId> = HashSet::new();
        let mut held: HashSet<(&FrameKey, usize)> = HashSet::new();
        #[derive(Default)]
        struct VisibleFrame {
            wanted: bool,
            replay: usize,
        }
        let mut frames: HashMap<&FrameKey, VisibleFrame> = HashMap::new();
        for element in self.elements.values() {
            seen.insert(&element.clock);
            frames.entry(&element.frame).or_default().wanted = true;
            if !element.ahead.is_empty() && !self.pictures.get(&element.frame).is_some_and(|pictures| pictures.loops) {
                held.extend(element.ahead.iter().map(|&index| (&element.frame, index)));
            }
            if let Some((frame, index)) = &element.picture {
                frames.entry(frame).or_default();
                held.insert((frame, *index));
            }
        }
        let keys: HashSet<&str> = frames.keys().map(|frame| frame.key.as_str()).collect();
        for (key, source) in &mut self.sources {
            source.visible = keys.contains(key.as_str());
            if source.visible {
                source.used = now;
            }
        }
        let mut unsent: HashSet<String> = HashSet::new();
        self.asks.retain(|ask| match ask {
            FrameAsk::Open { key } => {
                let keeps = keys.contains(key.as_str());
                if !keeps {
                    unsent.insert(key.clone());
                }
                keeps
            }
            FrameAsk::Frames { request, frame, .. } => {
                let keeps = frames.get(frame).is_some_and(|visible| visible.wanted);
                if !keeps
                    && let Some(pictures) = self.pictures.get_mut(frame)
                {
                    pictures.asked = pictures.asked.filter(|batch| batch.request != *request);
                }
                keeps
            }
            FrameAsk::Close { .. } => true,
        });
        let sources = &self.sources;
        let room_for_replays = self.bytes <= STORE_BYTES - BATCH_BYTES;
        let mut retained_keys: HashSet<String> = HashSet::new();
        self.clocks.retain(|id, clock| {
            let visible = seen.contains(id);
            if !visible {
                clock.clock.leave_sight(clock.at);
            } else if room_for_replays && let ClockId::Own(owner, element) = id
                && let Some(clip) = clock.clip.filter(|clip| clip.passes > 1 && !clip.retained && clip.step <= MAX_BATCH_STEP)
                && let Some(item) = self.elements.get(&(*owner, *element))
            {
                let slot = frames.entry(&item.frame).or_default();
                slot.replay = slot.replay.max(clip.frames());
            }
            let keeps = match id {
                ClockId::Own(..) => clock.keeps
                    || visible
                    || now - clock.at <= KEEP_SECONDS
                    || sources.get(&clock.key).is_some_and(|source| source.visible || now - source.used <= KEEP_SECONDS),
                ClockId::Shared(_, name) => frame_key(name)
                    .and_then(|key| sources.get(key))
                    .is_some_and(|source| now - source.used <= KEEP_SECONDS),
            };
            #[cfg(feature = "redraw_log")]
            if !keeps && let ClockId::Own(page, _) = id {
                crate::redraw_events::on_clock_drop(*page, &clock.key);
            }
            if keeps && room_for_replays && matches!(id, ClockId::Own(..))
                && clock.clip.is_some_and(|clip| clip.retained)
                && (visible || now - clock.at <= KEEP_SECONDS)
            {
                retained_keys.insert(clock.key.clone());
            }
            keeps
        });
        let bytes = &mut self.bytes;
        self.pictures.retain(|frame, pictures| {
            let visible = frames.get(frame);
            let is_seen = visible.is_some();
            pictures.visible = is_seen;
            if is_seen {
                pictures.used = now;
            } else {
                (pictures.failed, pictures.asked) = (false, None);
            }
            let replay_frames = visible.map_or(0, |active| active.replay);
            let replay = replay_frames > 0 && !pictures.failed && replay_frames <= CLIP_FRAMES
                && pictures.frames.values().all(|(_, size)| size.saturating_mul(replay_frames) <= BATCH_BYTES);
            let retained = retained_keys.contains(&frame.key) && !pictures.failed && pictures.frames.len() <= CLIP_FRAMES
                && pictures.frames.values().map(|(_, size)| *size).sum::<usize>() <= BATCH_BYTES;
            if !pictures.loops && !replay && !retained {
                pictures.frames.retain(|&index, (_, size)| {
                    let keeps = if is_seen {
                        held.contains(&(frame, index))
                    } else {
                        pictures.on_screen.or(pictures.latest) == Some(index)
                    };
                    if !keeps {
                        *bytes -= *size;
                    }
                    keeps
                });
            }
            is_seen || !pictures.frames.is_empty()
        });
        let drawn: HashSet<&str> =
            self.pictures.iter().filter(|(_, p)| !p.frames.is_empty()).map(|(frame, _)| frame.key.as_str()).collect();
        let asks = &mut self.asks;
        self.sources.retain(|key, source| {
            let is_failed = matches!(source.state, SourceState::Failed);
            let waits = drawn.contains(key.as_str()) && now - source.used <= KEEP_SECONDS;
            let is_kept = source.visible || !is_failed && waits;
            if !is_kept && !is_failed && !unsent.contains(key) {
                asks.push_back(FrameAsk::Close { key: key.clone() });
            }
            is_kept
        });
    }

    pub fn retain_pixels(&mut self, is_alive: impl Fn(&P) -> bool) {
        for pictures in self.pictures.values_mut() {
            let bytes = &mut self.bytes;
            let previous_count = pictures.frames.len();
            pictures.frames.retain(|_, (picture, size)| {
                let keeps = is_alive(picture);
                if !keeps {
                    *bytes -= *size;
                }
                keeps
            });
            pictures.identical_frames &= pictures.frames.len() == previous_count;
            pictures.on_screen = pictures.on_screen.filter(|index| pictures.frames.contains_key(index));
        }
    }

    pub fn opening_request(&self, key: &str) -> Option<u64> {
        match self.sources.get(key)?.state {
            SourceState::Opening(request) => Some(request),
            _ => None,
        }
    }

    pub fn opened(&mut self, key: &str, info: FrameInfo) {
        let Some(source) = self.sources.get_mut(key).filter(|source| matches!(source.state, SourceState::Opening(_)))
        else {
            return;
        };
        let is_valid = (1..=MAX_FRAME_SIDE).contains(&info.width)
            && (1..=MAX_FRAME_SIDE).contains(&info.height)
            && (1..=MAX_FRAME_INDEX + 1).contains(&info.frames)
            && FRAME_RATES.contains(&info.rate);
        source.state = if is_valid {
            let rate = f64::from(info.rate);
            let starts = (0..info.frames).map(|frame| frame as f64 / rate).collect();
            SourceState::Ready(info, MediaTimeline { starts, duration: info.frames as f64 / rate })
        } else {
            SourceState::Failed
        };
    }

    pub fn open_failed(&mut self, key: &str) {
        if let Some(source) = self.sources.get_mut(key) {
            source.state = SourceState::Failed;
        }
    }

    pub fn info(&self, key: &str) -> Option<FrameInfo> {
        match self.sources.get(key)?.state {
            SourceState::Ready(info, _) => Some(info),
            _ => None,
        }
    }

    pub fn deliver_with(&mut self, request: u64, row_bytes: usize, bytes: &[u8], make: impl FnMut(&FrameKey, &[u8]) -> Option<P>) -> bool {
        self.deliver_counted(request, row_bytes, bytes, false, make, None)
    }

    pub fn deliver_animation(
        &mut self,
        request: u64,
        row_bytes: usize,
        bytes: &[u8],
        make: impl FnMut(&FrameKey, &[u8]) -> Option<P>,
        same: fn(&P, &P) -> bool,
    ) -> bool {
        self.deliver_counted(request, row_bytes, bytes, false, make, Some(same))
    }

    pub fn deliver_tight(&mut self, request: u64, row_bytes: usize, bytes: &[u8], make: impl FnMut(&FrameKey, &[u8]) -> Option<P>) -> bool {
        self.deliver_counted(request, row_bytes, bytes, true, make, None)
    }

    fn deliver_counted(
        &mut self,
        request: u64,
        row_bytes: usize,
        bytes: &[u8],
        is_tight: bool,
        mut make: impl FnMut(&FrameKey, &[u8]) -> Option<P>,
        same: Option<fn(&P, &P) -> bool>,
    ) -> bool {
        let Some((frame, batch, compares_frames)) = self.pictures.iter_mut().find_map(|(frame, pictures)| {
            let batch = pictures.asked.filter(|batch| batch.request == request)?;
            pictures.asked = None;
            let compares_frames = pictures.loops && batch.first == 0 && batch.step == 1 && batch.count > 1 && batch.count == pictures.total;
            pictures.identical_frames &= same.is_some() && !compares_frames;
            Some((frame.clone(), batch, compares_frames))
        }) else {
            return false;
        };
        let visible_row = frame.width as usize * 4;
        let size = row_bytes.saturating_mul(frame.height as usize);
        let fits = row_bytes >= visible_row
            && row_bytes <= MAX_ROW_BYTES
            && row_bytes.is_multiple_of(4)
            && size <= MAX_FRAME_BYTES
            && Some(bytes.len()) == size.checked_mul(batch.count);
        if !fits {
            if let Some(pictures) = self.pictures.get_mut(&frame) {
                pictures.failed = true;
            }
            return false;
        }
        let kept = if is_tight { visible_row * frame.height as usize } else { size };
        for (number, pixels) in bytes.chunks_exact(size).enumerate() {
            if self.bytes + kept > STORE_BYTES {
                self.make_room(kept * (batch.count - number));
            }
            let Some(pictures) = self.pictures.get_mut(&frame) else { return false };
            if self.bytes + kept > STORE_BYTES && number > 0 {
                break;
            }
            let index = batch.first + number * batch.step;
            let Some(made) = make(&frame, pixels) else {
                pictures.failed = true;
                return false;
            };
            if !compares_frames && pictures.loops && let Some(same) = same {
                pictures.identical_frames = (pictures.frames.len() == 1 || pictures.identical_frames)
                    && pictures.frames.values().next().is_some_and(|(first, _)| same(first, &made));
            }
            self.bytes += kept;
            #[cfg(feature = "redraw_log")]
            crate::redraw_events::on_deliver(&frame.key, frame.width, frame.height, index);
            if let Some((_, old)) = pictures.frames.insert(index, (made, kept)) {
                self.bytes -= old;
            }
            if number == 0 {
                pictures.latest = Some(index);
            }
            if compares_frames && number + 1 == batch.count {
                let first = &bytes[..size];
                pictures.identical_frames = bytes.chunks_exact(size).skip(1).all(|pixels| {
                    if row_bytes == visible_row { return pixels == first; }
                    pixels.chunks_exact(row_bytes).zip(first.chunks_exact(row_bytes)).all(|(a, b)| a[..visible_row] == b[..visible_row])
                });
            }
        }
        for (_, pictures) in self.pictures.iter_mut().filter(|(other, pictures)| other.key == frame.key && pictures.frames.is_empty()) {
            pictures.failed = false;
        }
        true
    }

    fn make_room(&mut self, needed: usize) {
        self.drop_hidden(needed, true);
        self.drop_later(needed);
        self.drop_hidden(needed, false);
    }

    fn drop_hidden(&mut self, needed: usize, keeps_last: bool) {
        if self.bytes + needed <= STORE_BYTES {
            return;
        }
        let now = self.now;
        let mut hidden: Vec<_> =
            self.pictures.values_mut().filter(|pictures| pictures.used < now && !pictures.frames.is_empty()).collect();
        hidden.sort_by(|a, b| a.used.total_cmp(&b.used));
        for pictures in hidden {
            let last = if keeps_last { pictures.on_screen.or(pictures.latest) } else { None };
            let bytes = &mut self.bytes;
            pictures.frames.retain(|&index, (_, size)| {
                let keeps = *bytes + needed <= STORE_BYTES || last == Some(index);
                if !keeps {
                    *bytes -= *size;
                }
                keeps
            });
        }
    }

    fn drop_later(&mut self, needed: usize) {
        if self.bytes + needed <= STORE_BYTES {
            return;
        }
        let mut held: HashSet<(&FrameKey, usize)> = HashSet::new();
        let mut at: HashMap<&FrameKey, usize> = HashMap::new();
        for element in self.elements.values() {
            held.extend(element.ahead.iter().map(|&index| (&element.frame, index)));
            if let Some((frame, index)) = &element.picture {
                held.insert((frame, *index));
            }
            if let Some(&wanted) = element.ahead.first() {
                at.insert(&element.frame, wanted);
            }
        }
        let mut later: Vec<(usize, FrameKey, usize)> = Vec::new();
        for (frame, pictures) in &self.pictures {
            let Some(&from) = at.get(frame) else { continue };
            for &index in pictures.frames.keys().filter(|&&index| !held.contains(&(frame, index))) {
                let away = (index + pictures.total - from) % pictures.total.max(1);
                later.push((away, frame.clone(), index));
            }
        }
        later.sort_unstable_by_key(|&(away, ..)| std::cmp::Reverse(away));
        for (_, frame, index) in later {
            if self.bytes + needed <= STORE_BYTES {
                return;
            }
            if let Some((_, size)) = self.pictures.get_mut(&frame).and_then(|pictures| pictures.frames.remove(&index)) {
                self.bytes -= size;
            }
        }
    }

    pub fn frames_failed(&mut self, request: u64) {
        if let Some(pictures) =
            self.pictures.values_mut().find(|p| p.asked.is_some_and(|batch| batch.request == request))
        {
            (pictures.asked, pictures.failed) = (None, true);
        }
    }

    pub fn retain_clip(&mut self, owner: u64, element: u64) -> bool {
        let Some(item) = self.elements.get_mut(&(owner, element)) else { return false };
        if matches!(item.clock, ClockId::Shared(..)) { return false; }
        let Some(clip) = self.clocks.get_mut(&item.clock).and_then(|clock| clock.clip.as_mut()) else { return false };
        let Some(pictures) = self.pictures.get_mut(&item.frame) else { return false };
        clip.retained = false;
        if pictures.failed { return false; }
        let frame = &item.frame;
        let bytes = frame.width as usize * frame.height as usize * 4;
        let stepped = clip.frames();
        if clip.step > MAX_BATCH_STEP || stepped > CLIP_FRAMES || bytes.saturating_mul(stepped) > BATCH_BYTES
            || self.bytes + bytes * stepped.saturating_sub(pictures.frames.len()) > STORE_BYTES { return false; }
        clip.retained = true;
        if !pictures.loops { clip.hold(&mut item.ahead); }
        if pictures.asked.is_none() {
            let start = (clip.first..=clip.last).step_by(clip.step).find(|at| !pictures.frames.contains_key(at))
                .or_else(|| (!pictures.frames.contains_key(&clip.end)).then_some(clip.end));
            if let Some(first) = start {
                let step = clip.step;
                let count = (first..=clip.last).step_by(step).take(batch_capacity(frame))
                    .take_while(|at| !pictures.frames.contains_key(at)).count();
                self.request += 1;
                let request = self.request;
                pictures.asked = Some(Batch { request, first, count, step });
                #[cfg(feature = "redraw_log")]
                crate::redraw_events::on_frame_ask(first);
                self.asks.push_back(FrameAsk::Frames { request, frame: frame.clone(), first, count, step });
            }
        }
        true
    }

    pub fn retained_request(&self, request: u64) -> Option<(u64, u64)> {
        let (frame, _) = self.pictures.iter().find(|(_, p)| p.asked.is_some_and(|batch| batch.request == request))?;
        let mut attached = self.elements.iter().filter(|(_, item)| item.frame == *frame);
        let (&key, item) = attached.next()?;
        let clip = self.clocks.get(&item.clock)?.clip?;
        (clip.retained && attached.next().is_none()).then_some(key)
    }

    pub fn watching(&self, key: &str) -> Vec<(u64, u64)> {
        self.elements.iter().filter_map(|(&id, item)| (item.frame.key == key).then_some(id)).collect()
    }

    pub fn awaiting(&self, request: u64) -> Vec<(u64, u64)> {
        let Some((frame, _)) = self.pictures.iter().find(|(_, p)| p.asked.is_some_and(|ask| ask.request == request)) else {
            return Vec::new();
        };
        self.elements.iter().filter_map(|(&id, item)| (item.frame == *frame || item.frame.key == frame.key && item.picture.is_none()).then_some(id)).collect()
    }

    pub fn is_settled(&self, owner: u64, element: u64) -> bool {
        self.elements.get(&(owner, element)).is_some_and(|item| {
            item.picture.as_ref().is_some_and(|(frame, index)| *frame == item.frame && Some(index) == item.ahead.first())
        })
    }

    pub fn is_opening(&self, owner: u64, element: u64) -> bool {
        self.elements.get(&(owner, element)).is_some_and(|item| {
            item.picture.is_some() && !self.clocks.contains_key(&item.clock)
                && self.sources.get(&item.frame.key).is_some_and(|source| matches!(source.state, SourceState::Opening(_)))
        })
    }

    pub fn is_tintable(&self, owner: u64, element: u64) -> bool {
        self.elements.get(&(owner, element)).and_then(|item| self.info(&item.frame.key)).is_some_and(|info| info.tintable)
    }

    pub fn starts_with_page(&self, owner: u64, element: u64) -> bool {
        self.elements.get(&(owner, element)).is_some_and(|item| {
            !self.clocks.contains_key(&item.clock) && self.sources.get(&item.frame.key).is_none_or(|source| match &source.state {
                SourceState::Opening(_) => false,
                SourceState::Ready(info, _) => info.tintable,
                SourceState::Failed => true,
            })
        })
    }

    pub fn start_clip(&mut self, owner: u64, element: u64, now: f64, is_shown: bool) -> Option<bool> {
        let item = self.elements.get(&(owner, element))?;
        let info = self.info(&item.frame.key)?;
        if item.picture.is_some() && (!is_shown || self.clocks.contains_key(&item.clock)) || info.tintable && MediaSource::read(&item.name)?.has("tint") { return None; }
        let (name, width, height) = (item.name.clone(), item.frame.width, item.frame.height);

        let request = self.request;
        let previous = (self.now, self.is_active, self.is_reduced);
        (self.now, self.is_active, self.is_reduced) = (now, true, false);
        self.show(owner, element, &name, width, height, is_shown);
        (self.now, self.is_active, self.is_reduced) = previous;
        Some(self.request != request)
    }

    pub fn shares_loop(&self, owner: u64, element: u64) -> bool {
        let Some(item) = self.elements.get(&(owner, element)) else { return false };
        if matches!(item.clock, ClockId::Shared(..)) {
            return self.elements.iter().all(|(&(page, _), other)| page != owner || other.frame != item.frame || other.clock == item.clock);
        }
        let Some((frame, _)) = &item.picture else { return false };
        let Some(clip) = self.clocks.get(&item.clock).and_then(|clock| clock.clip) else { return false };
        if frame != &item.frame || !self.pictures.get(frame).is_some_and(|p| !p.failed && p.asked.is_none()
            && (clip.first..=clip.last).step_by(clip.step).all(|at| p.frames.contains_key(&at)))
        {
            return false;
        }
        let timing = |element: &Element| {
            let clock = self.clocks.get(&element.clock)?;
            let clip = clock.clip?;
            Some((clock.at, &clock.clock, clip.end, clip.step))
        };
        let Some(playing) = timing(item) else { return false };
        let mut copies = 0;
        for (&(page, _), other) in &self.elements {
            if other.picture != item.picture { continue; }
            if page != owner || other.frame != *frame || !matches!(other.clock, ClockId::Own(..)) || timing(other) != Some(playing) {
                return false;
            }
            copies += 1;
        }
        copies > 1
    }

    pub fn loop_frame(&self, owner: u64, element: u64, now: f64) -> Option<(&P, f64)> {
        let item = self.elements.get(&(owner, element))?;
        let (index, wait) = self.next_picture(item, now, true)?;
        Some((self.picture(&item.frame, index)?, wait))
    }

    pub fn stream_frame(&mut self, owner: u64, element: u64, now: f64) -> Option<(&P, f64, bool)> {
        let item = self.elements.get(&(owner, element))?;
        let Some((index, wait)) = self.next_picture(item, now, false) else {
            return self.pixels(owner, element).map(|picture| (picture, f64::INFINITY, false));
        };
        if let Some(clock) = self.clocks.get_mut(&item.clock).filter(|clock| clock.at != now) {
            (clock.at, clock.shown) = (now, None);
        }
        if item.index == Some(index) {
            return Some((self.picture(&item.frame, index)?, wait, false));
        }
        let request = self.request;
        #[cfg(feature = "redraw_log")]
        let rate = self.info(&item.frame.key).map_or(60, |i| i.rate);
        let item = self.elements.get_mut(&(owner, element))?;
        let pictures = self.pictures.get_mut(&item.frame)?;
        let clip = self.clocks.get(&item.clock).and_then(|clock| clock.clip);
        if pictures.frames.len() < pictures.total && !pictures.failed {
            let clip = clip?;
            if !clip.retained {
                clip.upcoming(index, wait.is_finite(), matches!(item.clock, ClockId::Shared(..)), &item.frame, pictures,
                    &mut item.ahead, &mut self.request, &mut self.asks);
            }
        }
        let arrived = pictures.frames.contains_key(&index).then_some(index);
        if let Some(index) = arrived.or_else(|| pictures.late(&clip?, item.index, index, matches!(item.clock, ClockId::Shared(..)))) {
            item.index = Some(index);
            if let Some((frame, last)) = &mut item.picture && *frame == item.frame { *last = index; }
            if let Some(clock) = self.clocks.get_mut(&item.clock).filter(|c| c.key == item.frame.key) {
                clock.last_frame = Some(index);
            }
            #[cfg(feature = "redraw_log")]
            crate::redraw_events::on_show_frame(owner, element, &item.frame.key, index, pictures.total, matches!(item.clock, ClockId::Shared(..)), now, rate);
        }
        let picture = pictures.frames.get(&item.index?)?;
        Some((&picture.0, wait, self.request != request))
    }

    fn next_picture(&self, item: &Element, now: f64, resident: bool) -> Option<(usize, f64)> {
        let clock = self.clocks.get(&item.clock)?;
        let info = self.info(&item.frame.key)?;
        let clip = clock.clip?;
        let (first, last, every) = (clip.first, clip.last, clip.step);
        if matches!(item.clock, ClockId::Shared(..)) {
            let pictures = self.pictures.get(&item.frame)?;
            if pictures.identical_frames && pictures.frames.len() == pictures.total { return None; }
            if resident && !(first..=last).step_by(every).all(|at| pictures.frames.contains_key(&at)) { return None; }
        }
        let length = last - first + 1;
        let rate = f64::from(info.rate);
        let position = clock.clock.elapsed(now) * rate + 1e-9;
        if matches!(item.clock, ClockId::Own(..)) && position >= length as f64 * f64::from(clip.passes) {
            return Some((clip.end, f64::INFINITY));
        }
        let position = position.rem_euclid(length as f64);
        let at = position as usize / every * every;
        let wait = ((at + every).min(length) as f64 - position) / rate;
        Some((first + at, wait))
    }

    pub fn pixels(&self, owner: u64, element: u64) -> Option<&P> {
        let element = self.elements.get(&(owner, element))?;
        let (frame, index) = element.picture.as_ref()?;
        self.pictures.get(frame)?.frames.get(index).map(|(pixels, _)| pixels)
    }

    pub fn is_asking(&self) -> bool {
        !self.asks.is_empty()
    }

    pub fn take_ask(&mut self) -> Option<FrameAsk> {
        if self.reels_changed { self.sweep(); }
        self.asks.pop_front()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "frames:a:loop";

    struct Host {
        store: FrameStore,
        info: FrameInfo,
        log: Vec<String>,
        waiting: VecDeque<(u64, FrameKey, usize, usize, usize)>,
    }

    impl Host {
        fn new(frames: usize, rate: u32) -> Self {
            Self {
                store: FrameStore::default(),
                info: FrameInfo { width: 8, height: 8, frames, rate, tintable: false },
                log: Vec::new(),
                waiting: VecDeque::new(),
            }
        }

        fn draw(&mut self, now: f64, active: bool, reduced: bool, elements: &[(u64, &str)]) -> Vec<Option<usize>> {
            self.store.begin(0, now, active, reduced);
            let shown = elements.iter().map(|&(element, name)| self.store.show(0, element, name, 8, 8, true).index).collect();
            self.store.end(0);
            while let Some(ask) = self.store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => self.log.push(format!("open {key}")),
                    FrameAsk::Close { key } => self.log.push(format!("close {key}")),
                    FrameAsk::Frames { request, frame, first, count, step } => {
                        self.log.push(format!("{first}+{count}/{step}"));
                        self.waiting.push_back((request, frame, first, count, step));
                    }
                }
            }
            shown
        }

        fn see(&mut self, now: f64, elements: &[(u64, &str)]) -> Vec<Option<usize>> {
            self.draw(now, true, false, elements)
        }

        fn open(&mut self) {
            self.store.opened("a", self.info);
        }

        fn answer(&mut self) -> bool {
            let Some((request, frame, first, count, step)) = self.waiting.pop_front() else { return false };
            let size = (frame.width * 4 * frame.height) as usize;
            let bytes: Vec<u8> = (0..count).flat_map(|number| vec![(first + number * step) as u8; size]).collect();
            self.store.deliver(request, frame.width as usize * 4, &bytes)
        }

        fn log(&mut self) -> Vec<String> {
            std::mem::take(&mut self.log)
        }

        fn started(frames: usize, rate: u32, name: &str) -> Self {
            let mut host = Self::new(frames, rate);
            host.see(0., &[(1, name)]);
            host.open();
            host.log();
            host
        }
    }

    #[test]
    fn two_turns_share_pixels_without_looping_after_the_stop() {
        for (name, end) in [
            ("frames:a:once:count=2:end=first:rate=30:tint", 0),
            ("frames:a:once:count=2:end=last:rate=30:tint", 15),
        ] {
            let mut host = Host::started(16, 16, name);
            host.see(0., &[(1, name)]);
            assert!(host.answer());
            for tick in 0..=32 {
                let frame = if tick == 32 { end } else { tick % 16 };
                assert_eq!(host.see(tick as f64 / 16., &[(1, name)]), [Some(frame)]);
                if tick % 2 == 1 {
                    host.answer();
                }
            }
            assert_eq!(host.log(), ["0+4/1", "4+4/1", "8+4/1", "12+4/1"]);
            assert_eq!(host.store.bytes(), 256);
            assert!(host.store.loop_frame(0, 1, 3.).is_none());
            assert_eq!(host.see(3., &[(1, name)]), [Some(end)]);
            assert!(host.log().is_empty());
        }
    }

    #[test]
    fn a_page_draws_a_loaded_picture_in_every_size_that_waits_for_it() {
        let mut host = Host::started(10, 30, LOOP);
        let see = |host: &mut Host, side: u32| {
            host.store.begin(0, 0.1, true, false);
            host.store.show(0, 1, LOOP, 8, 8, true);
            let shown = host.store.show(0, 2, LOOP, side, side, true).index;
            host.store.end(0);
            shown
        };
        assert_eq!(see(&mut host, 16), None);
        let asks: Vec<_> = std::iter::from_fn(|| host.store.take_ask()).collect();
        let [FrameAsk::Frames { request: small, count, .. }, FrameAsk::Frames { request: large, .. }] = asks[..] else { panic!("{asks:?}") };
        host.store.frames_failed(large);
        assert_eq!(see(&mut host, 16), None);
        assert!(host.store.take_ask().is_none());
        let mut waiting = host.store.awaiting(small);
        waiting.sort_unstable();
        assert_eq!(waiting, [(0, 1), (0, 2)]);
        assert!(host.store.deliver(small, 32, &vec![7; 256 * count]));
        assert_eq!(see(&mut host, 16), Some(0));
        assert_eq!(host.store.pixels(0, 2).map(|pixels| pixels.row_bytes), Some(32));
        assert!(!host.store.is_settled(0, 2));
        assert!(matches!(host.store.take_ask(), Some(FrameAsk::Frames { frame, .. }) if frame.width == 16));
        assert_eq!(see(&mut host, 24), Some(0));
    }

    #[test]
    fn a_film_out_of_sight_closes_two_seconds_after_it_was_last_seen() {
        let mut host = Host::started(4, 4, LOOP);
        host.see(0., &[(1, LOOP)]);
        assert!(host.answer());
        host.see(0.5, &[(1, LOOP)]);
        host.log();
        host.store.age(5.);
        host.store.begin(0, 5.5, true, false);
        host.store.end(0);
        for now in [6., 7.] {
            host.store.age(now);
            assert!(host.store.take_ask().is_none(), "{now}");
            assert!(host.store.bytes() > 0);
        }
        host.store.age(7.1);
        assert_eq!(host.store.take_ask(), Some(FrameAsk::Close { key: "a".into() }));
        assert!(host.store.take_ask().is_none());
    }

    #[test]
    fn pictures_for_a_second_turn_can_make_room_or_leave_early() {
        let name = "frames:a:once:count=2";
        let mut host = Host::started(32, 32, name);
        host.see(0., &[(1, name)]);
        assert!(host.answer());
        for tick in 0..=18 {
            host.see(tick as f64 / 32., &[(1, name)]);
            host.answer();
        }
        assert!(host.store.bytes() >= 19 * 256);
        host.store.make_room(STORE_BYTES - 8 * 256);
        assert!(host.store.bytes() <= 8 * 256);
        assert_eq!(host.see(19. / 32., &[(1, name)]), [Some(19)]);
        host.see(0.7, &[]);
        assert_eq!(host.store.bytes(), 256);
    }

    #[test]
    fn large_replays_do_not_keep_an_earlier_pass() {
        let name = "frames:a:once:count=2";
        for (frames, row) in [(5000, 32), (32, 8192)] {
            let mut host = Host::started(frames, 32, name);
            host.see(0., &[(1, name)]);
            for tick in 0..=18 {
                if let Some((request, _, _, count, _)) = host.waiting.pop_front() {
                    assert!(host.store.deliver(request, row, &vec![0; row * 8 * count]));
                }
                assert_eq!(host.see(tick as f64 / 32., &[(1, name)]), [Some(tick)]);
            }
            assert!(host.store.bytes() <= 7 * row * 8);
        }
    }

    #[test]
    fn replay_leaves_room_to_retain_another_clip() {
        let mut store: FrameStore = FrameStore::default();
        for tick in 0..2 {
            draw(&mut store, tick as f64 / 30., &[(99, 4064)]);
        }
        let first = (1, "frames:a:once:count=2", 60);
        let second = (2, "frames:a:once", 62);
        pass(&mut store, 0.1, &[first]);
        store.opened("a", FrameInfo { width: 60, height: 60, frames: 60, rate: 30, tintable: false });
        for tick in 4..20 {
            pass(&mut store, tick as f64 / 30., &[first]);
            answer(&mut store);
        }
        for tick in 20..24 {
            pass(&mut store, tick as f64 / 30., &[first, second]);
            answer(&mut store);
        }
        assert!(store.retain_clip(0, 2));
    }

    #[test]
    fn equal_pictures_open_once_ask_one_batch_and_keep_one_copy() {
        let mut host = Host::new(30, 30);
        let many: Vec<(u64, &str)> = (0..500).map(|element| (element, LOOP)).collect();
        host.see(0., &many);
        assert_eq!(host.log(), ["open a"]);
        host.open();
        host.see(0.001, &many);
        assert_eq!(host.log(), ["0+4/1"]);
        host.see(0.002, &many);
        assert!(host.log().is_empty());
        assert!(host.answer());
        assert_eq!(host.see(0.003, &many), vec![Some(0); 500]);
        assert_eq!(host.store.bytes(), 4 * 256);
        assert_eq!(host.store.pixels(0, 499).map(|pixels| pixels.bytes[0]), Some(0));
    }

    #[test]
    fn a_small_once_picture_can_finish_inside_the_scene_across_page_updates() {
        let once = "frames:a:once:count=2";
        let mut host = Host::started(60, 30, once);
        host.see(0., &[(1, once)]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, once)]), [Some(0)]);
        assert!(host.store.retain_clip(0, 1));
        let mut batches = 0;
        while let Some(FrameAsk::Frames { request, first, count, step, .. }) = host.store.take_ask() {
            assert_eq!(host.store.retained_request(request), Some((0, 1)));
            batches += 1;
            assert!(batches <= 14);
            let pixels: Vec<_> = (0..count).flat_map(|i| [(first + i * step) as u8; 256]).collect();
            assert!(host.store.deliver(request, 32, &pixels));
            assert!(host.store.retain_clip(0, 1));
        }
        assert_eq!(batches, 14);
        for tick in 0..=360 {
            let time = 1. + f64::from(tick) / 90.;
            let (picture, wait) = host.store.loop_frame(0, 1, time).unwrap();
            assert_eq!(picture.bytes, [if tick == 360 { 59 } else { (tick / 3 % 60) as u8 }; 256]);
            assert_eq!(wait.is_finite(), tick < 360);
            if tick == 50 {
                assert_eq!(host.see(time, &[(1, once)]), [Some(16)]);
                assert!(host.store.retain_clip(0, 1));
            }
        }
        assert!(host.waiting.is_empty());
        assert!(host.store.take_ask().is_none());
        host.see(6., &[]);
        assert!(host.store.loop_frame(0, 1, 6.).is_none());
        assert!(host.store.bytes <= 256);
    }

    #[test]
    fn a_fresh_or_shared_reply_still_notifies_the_page() {
        let once = "frames:a:once";
        let mut host = Host::started(60, 30, once);
        host.see(0., &[(1, once)]);
        assert_eq!(host.store.retained_request(host.waiting[0].0), None);
        assert!(host.answer());
        host.see(1., &[(1, once), (2, once)]);
        assert!(!host.store.shares_loop(0, 1));
        assert!(host.store.retain_clip(0, 1));
        let Some(FrameAsk::Frames { request, .. }) = host.store.take_ask() else { panic!() };
        assert_eq!(host.store.retained_request(request), None);
        host.draw(1.01, false, false, &[(1, once)]);
        assert!(!host.store.retain_clip(0, 1));
        assert!(host.store.loop_frame(0, 1, 1.01).is_none());
        let mut large = Host::started(65, 30, once);
        large.see(0., &[(1, once)]);
        assert!(large.answer());
        large.see(1., &[(1, once)]);
        assert!(!large.store.retain_clip(0, 1));
    }

    #[test]
    fn resident_frames_use_the_playing_clock_without_asking_for_more() {
        let mut host = Host::started(3, 10, LOOP);
        host.see(1., &[(1, LOOP)]);
        assert!(host.store.loop_frame(0, 1, 1.).is_none());
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, LOOP)]), [Some(0)]);
        for tick in 0..90 {
            let now = 1. + f64::from(tick) / 90.;
            let (picture, wait) = host.store.loop_frame(0, 1, now).unwrap();
            assert_eq!(picture.bytes[0], (tick / 9 % 3) as u8);
            assert!((wait - f64::from(9 - tick % 9) / 90.).abs() < 1e-8);
        }
        assert!(host.store.take_ask().is_none());
        host.draw(2., false, false, &[(1, LOOP)]);
        assert!(host.store.loop_frame(0, 1, 2.).is_none());
        host.see(3., &[]);
        assert!(host.store.loop_frame(0, 1, 3.).is_none());
    }

    #[test]
    fn a_long_clip_streams_past_a_delayed_batch_and_keeps_its_last_picture() {
        let name = "frames:a:once";
        let mut host = Host::started(90, 30, name);
        host.see(0., &[(1, name)]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, name)]), [Some(0)]);
        assert!(!host.store.retain_clip(0, 1));
        let mut pending = None;
        for tick in 0..=95 {
            if tick == 7 || tick > 7 && tick % 2 == 0 {
                if let Some((request, first, count)) = pending.take() {
                    let bytes: Vec<_> = (first..first + count).flat_map(|i| [i as u8; 256]).collect();
                    assert!(host.store.deliver(request, 32, &bytes));
                }
            }
            let now = 1. + f64::from(tick) / 30.;
            let (picture, wait, asked) = host.store.stream_frame(0, 1, now).unwrap();
            let expected = if (4..7).contains(&tick) { 3 } else { tick.min(89) };
            assert_eq!(picture.bytes[0], expected as u8, "tick {tick}");
            assert_eq!(wait.is_finite(), tick < 90);
            if asked {
                let Some(FrameAsk::Frames { request, first, count, .. }) = host.store.take_ask() else { panic!() };
                assert!(pending.replace((request, first, count)).is_none());
            }
        }
    }

    #[test]
    fn a_shared_stream_advances_and_requests_the_next_batch_without_showing_the_page_again() {
        let mut host = Host::started(60, 30, LOOP);
        host.see(0., &[(1, LOOP), (2, LOOP)]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, LOOP), (2, LOOP)]), [Some(0), Some(0)]);
        assert!(host.store.shares_loop(0, 1));
        let mut batches = 0;
        for tick in 0..180 {
            let now = 1. + f64::from(tick) / 90.;
            let (frame, wait, asked) = host.store.stream_frame(0, 1, now).unwrap();
            assert_eq!(frame.bytes[0], (tick / 3) as u8);
            assert!((wait - f64::from(3 - tick % 3) / 90.).abs() < 1e-8);
            let (other, _, again) = host.store.stream_frame(0, 2, now).unwrap();
            assert_eq!(other.bytes[0], (tick / 3) as u8);
            assert!(!again);
            if asked {
                let Some(FrameAsk::Frames { request, frame, first, count, step }) = host.store.take_ask() else { panic!() };
                host.waiting.push_back((request, frame, first, count, step));
                assert!(host.answer());
                batches += 1;
            }
            assert!(host.store.take_ask().is_none());
        }
        assert_eq!(batches, 14);
        assert_eq!(host.see(3., &[(1, LOOP), (2, "frames:a:still")]), [Some(0), Some(0)]);
        assert!(!host.store.shares_loop(0, 1));
    }

    #[test]
    fn a_loop_is_resident_with_only_the_pictures_it_shows() {
        for (name, shown) in [("frames:a:loop:rate=30", &[0u8, 2, 4][..]), ("frames:a:loop:from=1:rate=30", &[1, 3, 5]),
            ("frames:a:loop:rate=25", &[0, 3]), ("frames:a:loop:from=2:to=2", &[2])]
        {
            let mut host = Host::started(6, 60, name);
            host.see(0., &[(1, name)]);
            for tick in 1..9 {
                while host.answer() {}
                host.see(f64::from(tick) / 60., &[(1, name)]);
            }
            assert!(host.store.bytes() < 6 * 256, "{name}");
            let mut seen: Vec<u8> = (0..60)
                .map(|tick| host.store.loop_frame(0, 1, 1. + f64::from(tick) / 120.).expect(name).0.bytes[0])
                .collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen, shown, "{name}");
            host.store.retain_pixels(|picture| picture.bytes[0] != *shown.last().unwrap());
            assert!(host.store.loop_frame(0, 1, 1.).is_none(), "{name}");
        }
    }

    #[test]
    fn frames_are_asked_ahead_so_none_is_late() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        for tick in 1..90 {
            let shown = host.see(tick as f64 / 30. + 0.002, &[(1, LOOP)]);
            assert_eq!(shown, [Some(tick % 30)], "tick {tick}");
            host.answer();
            assert!(host.store.bytes() <= 30 * 256, "{}", host.store.bytes());
        }
    }

    #[test]
    fn repeating_pictures_share_one_phase() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.071, &[(1, LOOP)]);
        assert_eq!(host.see(0.072, &[(1, LOOP), (2, LOOP)]), [Some(2), Some(2)]);
        host.answer();
        assert_eq!(host.see(0.105, &[(1, LOOP), (2, LOOP)]), [Some(3), Some(3)]);
        assert!(host.store.shares_loop(0, 1));
        host.see(0.11, &[(1, LOOP), (2, "frames:a:still")]);
        assert!(!host.store.shares_loop(0, 1));
        assert!(!host.store.shares_loop(0, 2));
    }

    #[test]
    fn copies_of_a_decoded_clip_can_only_move_together_on_the_same_schedule() {
        let name = "frames:a:once:count=2:end=first:rate=30:tint";
        for (other, start, shared) in [
            (name, 1., true),
            (name, 1.001, false),
            (name, 0.999, false),
            ("frames:a:once:count=2:end=first:play=9", 1., false),
            ("frames:a:once:count=2:end=first:rate=5", 1., false),
            ("frames:a:once:count=2", 1., false),
            ("frames:a:once:end=first", 1., false),
            ("frames:a:still", 1., false),
            ("frames:a:loop", 1., false),
        ] {
            let mut host = Host::started(2, 10, name);
            host.see(0., &[(1, name)]);
            assert!(host.answer());
            host.see(1., &[(1, name)]);
            assert!(!host.store.shares_loop(0, 1));
            assert_eq!(host.see(start, &[(1, name), (2, other)]), [Some(0), Some(0)]);
            assert_eq!(host.store.shares_loop(0, 1), shared, "{other} at {start}");
            assert_eq!(host.store.shares_loop(0, 2), shared, "{other} at {start}");
        }
    }

    #[test]
    fn a_picture_that_plays_once_starts_when_it_appears() {
        let once = "frames:a:once";
        let mut host = Host::started(30, 30, once);
        host.see(0.001, &[(1, once)]);
        host.answer();
        host.see(0.001, &[(1, once)]);
        host.see(0.072, &[(1, once), (2, once)]);
        host.answer();
        let shown = host.see(0.11, &[(1, once), (2, once)]);
        assert_eq!(shown, [Some(3), Some(1)]);
        host.answer();
        host.see(5., &[(1, once), (2, once)]);
        host.answer();
        assert_eq!(host.see(5.1, &[(1, once), (2, once)]), [Some(29), Some(29)]);
    }

    #[test]
    fn a_picture_off_screen_waits_and_is_closed_later() {
        let mut host = Host::started(300, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.035, &[(1, LOOP)]);
        host.see(0.04, &[]);
        assert_eq!(host.store.bytes(), 1024);
        host.see(1.5, &[]);
        host.log();
        assert_eq!(host.see(1.9, &[(1, LOOP)]), [Some(1)]);
        assert!(host.log().is_empty());
        host.see(5., &[]);
        assert_eq!(host.log(), ["close a"]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn a_once_picture_keeps_its_clock_across_leaving_and_returning_and_stepped_replays_stay_resident() {
        let name = "frames:a:once:count=2:end=first:tint:keep:rate=30";
        let mut host = Host::started(90, 60, name);
        host.see(0., &[(1, name)]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, name)]), [Some(0)]);
        assert!(host.store.retain_clip(0, 1));
        while let Some(FrameAsk::Frames { request, first, count, step, .. }) = host.store.take_ask() {
            let pixels: Vec<_> = (0..count).flat_map(|i| [(first + i * step) as u8; 256]).collect();
            assert!(host.store.deliver(request, 32, &pixels));
            assert!(host.store.retain_clip(0, 1));
        }
        assert_eq!(host.see(1.5, &[(1, name)]), [Some(30)]);
        host.log();
        host.see(1.6, &[]);
        let returned = host.see(2.0, &[(1, name)])[0].unwrap();
        assert!(returned >= 60, "expected frame >= 60 after returning, got {returned}");
        assert!(host.log().is_empty(), "expected no re-open or re-decode on return");
        host.see(2.1, &[(2, name)]);
        host.see(5.0, &[(2, name)]);
        let after_other = host.see(5.1, &[(1, name), (2, name)])[0].unwrap();
        assert_eq!(after_other, 0);
        assert!(!host.store.show(0, 1, name, 8, 8, true).moves);
    }

    #[test]
    fn reduced_motion_keeps_the_requested_still_after_delivery() {
        let name = "frames:a:still:end=last:tint";
        let mut host = Host::started(10, 30, LOOP);
        host.see(0.01, &[(1, LOOP)]);
        assert!(host.answer());
        host.log();
        assert_eq!(host.draw(0.1, true, true, &[(1, name)]), [None]);
        assert_eq!(host.log(), ["9+1/1"]);
        assert!(host.answer());
        assert_eq!(host.draw(0.2, true, true, &[(1, name)]), [Some(9)]);
        assert_eq!(host.draw(2., true, true, &[(1, name)]), [Some(9)]);
        assert!(host.log().is_empty());
    }

    #[test]
    fn an_inactive_window_and_reduced_motion_hold_the_picture() {
        for (active, reduced) in [(false, false), (true, true)] {
            let mut host = Host::started(30, 30, LOOP);
            host.draw(0.001, active, reduced, &[(1, LOOP)]);
            assert_eq!(host.log(), ["0+1/1"]);
            host.answer();
            for now in [0.5, 1.1, 7.3] {
                assert_eq!(host.draw(now, active, reduced, &[(1, LOOP)]), [Some(0)]);
            }
            assert!(host.log().is_empty());
        }
    }

    #[test]
    fn a_fast_source_is_shown_at_sixty_frames_a_second() {
        for (rate, ask) in [(60, "0+4/1"), (120, "0+4/2"), (240, "0+1/2")] {
            let mut host = Host::started(480, rate, LOOP);
            host.see(0.001, &[(1, LOOP)]);
            assert_eq!(host.log(), [ask], "{rate}");
        }
    }

    #[test]
    fn a_slow_source_has_one_batch_in_flight_and_the_last_frame_stays() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.071, &[(1, LOOP)]);
        host.log();
        for now in [0.3, 0.5, 0.7] {
            assert_eq!(host.see(now, &[(1, LOOP)]), [Some(2)]);
        }
        assert!(host.log().is_empty());
        assert_eq!(host.waiting.len(), 1);
    }

    #[test]
    fn a_failed_key_is_asked_again_only_when_it_comes_on_screen_anew() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        let (request, ..) = host.waiting[0];
        host.store.frames_failed(request);
        host.log();
        for tick in 1..50 {
            host.see(f64::from(tick) * 0.02, &[(1, LOOP)]);
        }
        assert!(host.log().is_empty());
        host.see(1.1, &[]);
        host.see(1.2, &[(1, LOOP)]);
        assert_eq!(host.log(), ["close a", "open a"]);

        let mut host = Host::new(30, 30);
        host.see(0., &[(1, LOOP)]);
        host.store.open_failed("a");
        host.log();
        for tick in 1..50 {
            host.see(f64::from(tick) * 0.02, &[(1, LOOP)]);
        }
        assert!(host.log().is_empty());
        host.see(1.1, &[]);
        host.see(1.2, &[(1, LOOP)]);
        assert_eq!(host.log(), ["open a"]);
    }

    #[test]
    fn late_answers_and_wrong_sizes_are_refused() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        assert!(!host.store.deliver(99, 32, &[0; 1024]));
        let (request, ..) = host.waiting[0];
        host.see(0.002, &[]);
        assert!(!host.store.deliver(request, 32, &[0; 1024]));
        for (row, length) in [(28, 896), (33, 1056), (32, 1023), (32, 256), (MAX_ROW_BYTES + 4, 1024)] {
            let mut host = Host::started(30, 30, LOOP);
            host.see(0.001, &[(1, LOOP)]);
            let (request, ..) = host.waiting[0];
            assert!(!host.store.deliver(request, row, &vec![0; length]), "{row} {length}");
            assert_eq!(host.store.bytes(), 0);
        }
    }

    #[test]
    fn an_inactive_page_does_not_stop_a_resident_loop_on_another_page() {
        let mut host = Host::started(3, 10, LOOP);
        host.see(1., &[(1, LOOP)]);
        assert!(host.answer());
        host.see(1., &[(1, LOOP)]);
        host.store.begin(5, 1.05, false, false);
        assert!(!host.store.show(5, 1, LOOP, 8, 8, true).moves);
        host.store.end(5);
        assert!(host.store.loop_frame(5, 1, 1.15).is_none());
        assert!(host.store.shares_loop(0, 1));
        assert_eq!(host.store.bytes(), 3 * 8 * 8 * 4);
        let (picture, wait) = host.store.loop_frame(0, 1, 1.15).unwrap();
        assert_eq!(picture.bytes[0], 1);
        assert!(wait.is_finite());
        assert!(host.store.take_ask().is_none());
        host.store.close(5);
        assert_eq!(host.store.clocks.len(), 1);
    }

    #[test]
    fn pages_share_a_source_and_one_page_does_not_hide_another() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        host.see(0.002, &[(1, LOOP)]);
        host.answer();
        for now in [1., 3., 6.] {
            host.store.begin(5, now, true, false);
            host.store.show(5, 1, LOOP, 8, 8, true);
            host.store.end(5);
        }
        assert!(host.store.bytes() > 0);
        while host.store.take_ask().is_some() {}
        host.store.close(5);
        host.store.close(0);
        assert_eq!(host.store.take_ask(), None);
        host.log();
        host.see(20., &[]);
        assert_eq!(host.log(), ["close a"]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn a_loop_not_shown_in_a_later_pass_keeps_its_frames_while_there_is_room() {
        let mut host = Host::started(30, 30, LOOP);
        host.see(0.001, &[(1, LOOP)]);
        host.answer();
        host.see(0.001, &[(1, LOOP)]);
        assert_eq!(host.see(0.002, &[(1, LOOP)]), [Some(0)]);
        host.see(0.002, &[]);
        assert_eq!(host.store.bytes(), 1024);
    }

    #[test]
    fn a_source_outside_the_limits_counts_as_failed() {
        let good = FrameInfo { width: 8, height: 8, frames: 1, rate: 1, tintable: false };
        for info in [
            FrameInfo { width: 0, ..good },
            FrameInfo { height: MAX_FRAME_SIDE + 1, ..good },
            FrameInfo { frames: 0, ..good },
            FrameInfo { frames: MAX_FRAME_INDEX + 2, ..good },
            FrameInfo { rate: 0, ..good },
            FrameInfo { rate: 241, ..good },
        ] {
            let mut host = Host::new(1, 1);
            host.see(0., &[(1, LOOP)]);
            host.store.opened("a", info);
            host.see(0.1, &[(1, LOOP)]);
            assert_eq!(host.log(), ["open a"], "{info:?}");
            assert_eq!(host.store.info("a"), None);
        }
        let mut store: FrameStore = FrameStore::default();
        store.begin(0, 0., true, false);
        for (width, height) in [(0, 8), (8, MAX_FRAME_SIDE + 1), (MAX_FRAME_SIDE, MAX_FRAME_SIDE)] {
            store.show(0, 1, LOOP, width, height, true);
        }
        assert_eq!(store.take_ask(), None);
    }

    fn draw(store: &mut FrameStore, now: f64, keys: &[(u64, u32)]) -> Vec<Option<usize>> {
        store.begin(0, now, true, false);
        let shown = keys
            .iter()
            .map(|&(key, side)| store.show(0, key, &format!("frames:k{key}:loop"), side, side, true).index)
            .collect();
        store.end(0);
        while let Some(ask) = store.take_ask() {
            match ask {
                FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 1, height: 1, frames: 30, rate: 30, tintable: false }),
                FrameAsk::Frames { request, frame, count, .. } => {
                    let row = frame.width as usize * 4;
                    assert!(store.deliver(request, row, &vec![0; row * frame.height as usize * count]));
                }
                FrameAsk::Close { .. } => {}
            }
        }
        shown
    }

    #[test]
    fn a_full_store_drops_hidden_pictures_first_and_then_frames_ahead() {
        let mut store: FrameStore = FrameStore::default();
        let (big, frame) = (1024, 4 << 20);
        for key in 0..17_u32 {
            for tick in 0..2 {
                draw(&mut store, f64::from(key * 2 + tick) * 0.001, &[(u64::from(key), big)]);
            }
        }
        assert_eq!(store.bytes(), STORE_BYTES);
        assert_eq!(draw(&mut store, 0.1, &[(1, big)]), [Some(0)]);
        assert_eq!(draw(&mut store, 0.101, &[(0, big)]), [None]);
        let all: Vec<_> = (20..40_u64).map(|key| (key, big)).collect();
        for tick in 0..3 {
            draw(&mut store, 0.2 + f64::from(tick) * 0.001, &all);
        }
        assert_eq!(store.bytes(), 40 * frame);
        let mut more = all.clone();
        more.push((40, 256));
        for tick in 0..3 {
            draw(&mut store, 0.21 + f64::from(tick) * 0.001, &more);
        }
        assert_eq!(store.bytes(), 40 * frame + 2 * 256 * 256 * 4);
    }

    fn pass(store: &mut FrameStore, now: f64, shown: &[(u64, &str, u32)]) -> Vec<FrameShown> {
        store.begin(0, now, true, false);
        let answers = shown.iter().map(|&(element, name, side)| store.show(0, element, name, side, side, true)).collect();
        store.end(0);
        answers
    }

    fn answer(store: &mut FrameStore) {
        while let Some(ask) = store.take_ask() {
            if let FrameAsk::Frames { request, frame, count, .. } = ask {
                let row = frame.width as usize * 4;
                store.deliver(request, row, &vec![0; row * frame.height as usize * count]);
            }
        }
    }

    #[test]
    fn a_page_built_only_for_events_hears_what_one_built_for_every_picture_does() {
        let hear = |names: &[(u32, &str, &str)], answers: u32, for_every_picture: bool| {
            let mut store: FrameStore = FrameStore::default();
            pass(&mut store, 0., &[(0, names[0].1, 8)]);
            store.opened("a", FrameInfo { width: 8, height: 8, frames: 10, rate: 30, tintable: false });
            let (mut due, mut turn, mut moves, mut pages, mut heard) = (0., f64::INFINITY, false, 0, Vec::new());
            for tick in 0..360 {
                let now = f64::from(tick) / 90. + 0.002;
                let &(since, name, state) = names.iter().rfind(|step| step.0 <= tick).unwrap();
                let look = |store: &mut FrameStore| match state {
                    "hidden" => f64::INFINITY,
                    _ => store.stream_frame(0, 0, now).map_or(f64::INFINITY, |shown| now + shown.1),
                };
                if now >= turn && since != tick {
                    turn = look(&mut store);
                    if for_every_picture && moves { due = now; }
                }
                if now >= due || since == tick {
                    store.begin(0, now, state != "asleep", false);
                    let shown = (!name.is_empty()).then(|| store.show(0, 0, name, 8, 8, state != "hidden"));
                    store.end(0);
                    pages += 1;
                    turn = look(&mut store);
                    moves = shown.as_ref().is_some_and(|shown| shown.moves);
                    due = shown.as_ref().map_or(f64::INFINITY, |shown| match shown.next_event {
                        _ if shown.index.is_none() => now,
                        Some(wait) if moves => now + wait,
                        _ => f64::INFINITY,
                    });
                    heard.extend(shown.into_iter().flat_map(|shown| shown.events).map(|event| (tick, event)));
                }
                store.opened("b", FrameInfo { width: 8, height: 8, frames: 7, rate: 30, tintable: false });
                if state == "broken" && let Some(FrameAsk::Frames { request, .. }) = store.take_ask() {
                    store.frames_failed(request);
                    due = now;
                }
                if tick % answers == 0 { answer(&mut store); }
            }
            (heard, pages)
        };
        for (names, answers, events, pages) in [
            (&[(0, "frames:a:loop", "")][..], 1, 12, 13),
            (&[(0, "frames:a:loop:at=4", "")], 1, 24, 25),
            (&[(0, "frames:a:loop:at=0,9", "")], 1, 36, 25),
            (&[(0, "frames:a:loop:rate=15:at=3", "")], 1, 24, 25),
            (&[(0, "frames:a:loop:rate=15:at=9", "")], 1, 23, 13),
            (&[(0, "frames:a:loop:from=2:to=7:at=1,5", "")], 1, 40, 41),
            (&[(0, "frames:a:once", "")], 1, 2, 3),
            (&[(0, "frames:a:once:end=first:from=3:at=5", "")], 1, 3, 4),
            (&[(0, "frames:a:once:count=3:at=0,4", "")], 1, 10, 8),
            (&[(0, "frames:a:still", "")], 1, 1, 2),
            (&[(0, "frames:a:loop:paused", "")], 1, 1, 2),
            (&[(0, "frames:a:loop:at=4", "")], 25, 24, 25),
            (&[(0, "frames:a:once", "")], 25, 2, 3),
            (&[(0, "frames:a:loop:at=4", ""), (100, "", ""), (140, "frames:a:loop:at=4", "")], 1, 23, 25),
            (&[(0, "frames:a:loop:at=4", ""), (30, "frames:a:loop:at=4", "hidden"), (54, "", ""), (90, "frames:a:loop:at=4", "")], 1, 21, 24),
            (&[(0, "frames:a:loop:at=4", ""), (100, "frames:a:loop:at=4", "asleep"), (140, "frames:a:loop:at=4", "")], 1, 22, 25),
            (&[(0, "frames:a:loop:at=4", ""), (100, "frames:a:loop:at=4:paused", "")], 1, 7, 9),
            (&[(0, "frames:a:loop:at=4", ""), (100, "frames:b:loop:at=4", "")], 1, 32, 35),
            (&[(0, "frames:a:once:at=4", ""), (20, "frames:b:once:at=4", "")], 1, 5, 8),
            (&[(0, "frames:a:loop:at=3", ""), (2, "frames:a:loop:at=3", "broken")], 1, 3, 6),
            (&[(0, "frames:a:once:at=3,6:end=first", ""), (2, "frames:a:once:at=3,6:end=first", "broken")], 1, 3, 6),
        ] {
            let (heard, built) = hear(names, answers, false);
            assert_eq!(heard, hear(names, answers, true).0, "{names:?} {answers}");
            assert_eq!((heard.len(), built), (events, pages), "{names:?} {answers}: {heard:?}");
        }
    }

    #[test]
    fn a_picture_starts_with_its_first_pixels_and_tells_loaded_with_them() {
        let once = "frames:a:once";
        let mut store: FrameStore = FrameStore::default();
        pass(&mut store, 0., &[(1, once, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 60, rate: 60, tintable: false });
        let shown = pass(&mut store, 0.1, &[(1, once, 8)]).remove(0);
        assert_eq!((shown.index, shown.events), (None, vec![]));
        pass(&mut store, 0.4, &[(1, once, 8)]);
        answer(&mut store);
        let shown = pass(&mut store, 0.41, &[(1, once, 8)]).remove(0);
        assert_eq!((shown.index, shown.events), (Some(0), vec![MediaEvent::Loaded { frames: 60 }]));
    }

    #[test]
    fn a_clip_ahead_of_the_view_shows_its_first_picture_and_starts_only_when_it_is_seen() {
        for name in ["frames:a:once", "frames:a:loop", "frames:a:once:count=2:end=first:tint"] {
            let mut store: FrameStore = FrameStore::default();
            store.begin(0, 0., true, false);
            store.show(0, 1, name, 8, 8, false);
            store.end(0);
            store.opened("a", FrameInfo { width: 8, height: 8, frames: 60, rate: 60, tintable: false });
            assert_eq!(store.start_clip(0, 1, 0.1, false), Some(true));
            answer(&mut store);
            assert!(!store.is_settled(0, 1));
            assert_eq!(store.start_clip(0, 1, 0.2, false), Some(false));
            assert!(store.pixels(0, 1).is_some());
            assert!(store.is_settled(0, 1));
            assert_eq!(store.stream_frame(0, 1, 5.).map(|(_, wait, _)| wait), Some(f64::INFINITY));
            for (now, index) in [(6., 0), (6.02, 1)] {
                let shown = pass(&mut store, now, &[(1, name, 8)]).remove(0);
                answer(&mut store);
                assert_eq!(shown.index, Some(index), "{name} at {now}");
            }
        }
    }

    #[test]
    fn a_clip_that_kept_its_first_picture_starts_when_its_file_opens_again() {
        for name in ["frames:a:once", "frames:a:loop", "frames:a:once:tint"] {
            for tintable in [false, true] {
                let info = FrameInfo { width: 8, height: 8, frames: 60, rate: 60, tintable };
                let mut store: FrameStore = FrameStore::default();
                pass(&mut store, 0., &[(1, name, 8)]);
                store.opened("a", info);
                pass(&mut store, 0.1, &[(1, name, 8)]);
                answer(&mut store);
                pass(&mut store, 0.1, &[(1, name, 8)]);
                store.sources.clear();
                store.clocks.clear();
                store.elements.clear();
                assert_eq!(pass(&mut store, 0.2, &[(1, name, 8)])[0].index, Some(0));
                assert!(store.is_opening(0, 1) && !store.starts_with_page(0, 1));
                store.opened("a", info);
                assert_eq!((store.is_opening(0, 1), store.starts_with_page(0, 1)), (false, tintable));
                if tintable && name.contains("tint") {
                    assert_eq!(store.start_clip(0, 1, 0.3, true), None);
                    continue;
                }
                assert!(store.start_clip(0, 1, 0.3, true).is_some());
                answer(&mut store);
                assert_eq!(store.start_clip(0, 1, 0.4, true), None);
                store.stream_frame(0, 1, 0.3 + 1.01 / 60.);
                assert_eq!(store.elements[&(0, 1)].index, Some(1), "{name}");
            }
        }
    }

    #[test]
    fn a_big_picture_is_asked_one_frame_ahead() {
        let mut store: FrameStore = FrameStore::default();
        let big = [(1, "frames:a:loop", 600)];
        pass(&mut store, 0., &big);
        store.opened("a", FrameInfo { width: 600, height: 600, frames: 60, rate: 60, tintable: false });
        pass(&mut store, 0.001, &big);
        answer(&mut store);
        pass(&mut store, 0.002, &big);
        answer(&mut store);
        for tick in 1..30 {
            let shown = pass(&mut store, 0.002 + (f64::from(tick) + 0.5) / 60., &big).remove(0);
            assert_eq!(shown.index, Some(tick as usize), "tick {tick}");
            answer(&mut store);
        }
        assert!(store.bytes() <= 31 * 600 * 600 * 4, "{}", store.bytes());
    }

    fn late_store(name: &str) -> FrameStore {
        let mut store: FrameStore = FrameStore::default();
        pass(&mut store, 0., &[(0, name, 600)]);
        store.opened("a", FrameInfo { width: 600, height: 600, frames: 60, rate: 60, tintable: false });
        pass(&mut store, 0., &[(0, name, 600)]);
        answer(&mut store);
        store
    }

    #[test]
    fn a_clip_whose_pictures_arrive_late_plays_and_ends_once_on_its_last_picture() {
        let once = "frames:a:once";
        let mut store = late_store(once);
        let (mut shown, mut ends) = (vec![0], 0);
        for tick in 0..80 {
            let now = f64::from(tick) / 30.;
            let picture = pass(&mut store, now, &[(0, once, 600)]).remove(0);
            let index = picture.index.expect("a picture stays");
            assert!(index >= shown[shown.len() - 1] && index as f64 <= now * 60., "tick {tick}: {shown:?} {index}");
            shown.push(index);
            ends += picture.events.iter().filter(|event| matches!(event, MediaEvent::Ended { .. })).count();
            assert_eq!(ends, usize::from(tick >= 30), "tick {tick}");
            if !(28..40).contains(&tick) { answer(&mut store); }
            assert_eq!(index == 59, tick > 41, "tick {tick}: {index}");
        }
        shown.dedup();
        assert!(shown.len() > 20, "{shown:?}");
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn a_streamed_loop_shows_the_pictures_that_arrive_late() {
        let mut store = late_store(LOOP);
        pass(&mut store, 0., &[(0, LOOP, 600)]);
        let mut shown = HashSet::new();
        for tick in 1..30 {
            store.stream_frame(0, 0, f64::from(tick) / 30.).expect("a picture stays");
            shown.insert(store.elements[&(0, 0)].index);
            answer(&mut store);
        }
        assert!(shown.len() > 20, "{shown:?}");
    }

    #[test]
    fn a_clip_of_a_few_pictures_never_shows_one_of_the_whole_loop_beside_it() {
        for clip in ["frames:a:once:from=30:to=40", "frames:a:loop:from=30:to=40"] {
            for is_streamed in [false, true] {
                let mut store = late_store(LOOP);
                let (mut shown, own) = (Vec::new(), |at: &usize| (30..=40).contains(at));
                for tick in 1..90 {
                    let now = f64::from(tick) / 30.;
                    let drawn = if is_streamed && shown.last().is_some_and(own) {
                        store.stream_frame(0, 0, now);
                        store.stream_frame(0, 1, now);
                        store.elements[&(0, 1)].index
                    } else {
                        pass(&mut store, now, &[(0, LOOP, 600), (1, clip, 600)]).remove(1).index
                    };
                    shown.extend(drawn);
                    answer(&mut store);
                }
                let start = shown.iter().position(own).expect("a picture of its own");
                assert!((start == 0 || clip.contains("loop")) && shown[start..].iter().all(own), "{clip} {is_streamed}: {shown:?}");
            }
        }
    }

    #[test]
    fn changing_a_one_shot_range_in_the_same_tick_starts_at_its_own_frame() {
        let first = (1, "frames:a:once");
        let mut host = Host::started(8, 30, first.1);
        host.see(0., &[first]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[first]), [Some(0)]);
        assert_eq!(host.see(1., &[(1, "frames:a:once:from=2")]), [Some(2)]);
    }

    #[test]
    fn a_waiting_loop_never_borrows_a_frame_outside_its_clip() {
        let first = (1, "frames:a:loop:to=3");
        let second = (2, "frames:a:loop:from=4");
        let mut host = Host::started(8, 30, first.1);
        host.see(0., &[first]);
        assert!(host.answer());
        assert_eq!(host.see(0., &[first, second]), [Some(0), None]);
        assert_eq!(host.see(0., &[(1, second.1), second]), [None, None]);
        assert!(host.answer());
        assert_eq!(host.see(0.01, &[first, second]), [Some(0), Some(4)]);
        host.see(0.02, &[]);
        host.see(60., &[]);
        assert_eq!(host.see(61., &[first, second]), [None, Some(4)]);
    }

    #[test]
    fn a_late_copy_never_shows_the_frame_of_another() {
        let once = "frames:a:once";
        let mut store: FrameStore = FrameStore::default();
        pass(&mut store, 0., &[(0, once, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 90, rate: 30, tintable: false });
        let mut before: [Option<(f64, usize)>; 8] = [None; 8];
        for tick in 1..150 {
            let now = f64::from(tick) / 30. + 0.001;
            let copies: Vec<_> = (0..(tick / 12 + 1).min(8) as u64).map(|element| (element, once, 8)).collect();
            for (copy, shown) in pass(&mut store, now, &copies).into_iter().enumerate() {
                let Some(index) = shown.index else { continue };
                let (start, last) = *before[copy].get_or_insert((now, index));
                assert!(index >= last && index as f64 <= (now - start) * 30. + 1., "copy {copy} tick {tick}: {last} {index}");
                before[copy] = Some((start, index));
            }
            if tick % 3 == 0 {
                answer(&mut store);
            }
        }
    }

    #[test]
    fn a_new_size_shows_the_old_picture_until_its_pixels_are_there() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 1, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        for now in [0.003, 0.004] {
            let shown = pass(&mut store, now, &[(1, name, 16)]).remove(0);
            assert_eq!((shown.index, shown.moves), (Some(0), false));
            assert_eq!(store.pixels(0, 1).map(|pixels| pixels.bytes.len()), Some(8 * 8 * 4));
        }
        answer(&mut store);
        pass(&mut store, 0.005, &[(1, name, 16)]);
        assert_eq!(store.pixels(0, 1).map(|pixels| pixels.bytes.len()), Some(16 * 16 * 4));
        assert_eq!(pass(&mut store, 0.006, &[(1, "frames:b:loop", 16)]).remove(0).index, None);
    }

    fn asked(store: &mut FrameStore) -> Vec<String> {
        std::iter::from_fn(|| store.take_ask())
            .map(|ask| match ask {
                FrameAsk::Open { key } => format!("open {key}"),
                FrameAsk::Frames { frame, .. } => format!("frames {}", frame.key),
                FrameAsk::Close { key } => format!("close {key}"),
            })
            .collect()
    }

    #[test]
    fn what_has_left_is_neither_asked_for_nor_kept_open() {
        let mut store: FrameStore = FrameStore::default();
        let info = FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false };
        for (step, key) in ["a", "b", "c"].into_iter().enumerate() {
            pass(&mut store, step as f64 * 0.001, &[(step as u64, &format!("frames:{key}:loop"), 8)]);
        }
        assert_eq!(asked(&mut store), ["open c"]);
        store.opened("c", info);
        pass(&mut store, 0.01, &[(2, "frames:c:loop", 8)]);
        let Some(FrameAsk::Frames { request, .. }) = store.take_ask() else { panic!() };
        pass(&mut store, 0.02, &[(3, "frames:d:loop", 8)]);
        assert_eq!(asked(&mut store), ["open d", "close c"]);
        assert!(!store.deliver(request, 32, &[0; 1024]));
        store.opened("d", info);
        pass(&mut store, 0.03, &[(3, "frames:d:loop", 8)]);
        pass(&mut store, 0.04, &[]);
        assert_eq!(asked(&mut store), ["close d"]);
    }

    #[test]
    fn reopening_a_still_uses_only_the_requested_frame() {
        let mut host = Host::started(8, 10, LOOP);
        host.see(0., &[(1, LOOP)]);
        assert!(host.answer());
        assert_eq!(host.see(1., &[(1, LOOP)]), [Some(0)]);
        assert_eq!(host.see(1.15, &[(1, LOOP)]), [Some(1)]);
        host.see(1.2, &[]);
        host.see(5., &[]);
        let stills = [(2, "frames:a:still"), (3, "frames:a:still:end=last")];
        assert_eq!(host.see(6., &stills), [Some(0), None]);
        host.open();
        assert_eq!(host.see(6.1, &stills), [Some(0), None]);
        assert!(host.answer());
        assert_eq!(host.see(6.2, &stills), [Some(0), Some(7)]);
    }

    #[test]
    fn the_last_frame_stays_after_the_source_is_closed() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        pass(&mut store, 0.003, &[]);
        asked(&mut store);
        pass(&mut store, 60., &[]);
        assert_eq!((asked(&mut store), store.bytes()), (vec!["close a".to_owned()], 1024));
        let shown = pass(&mut store, 600., &[(2, name, 8)]).remove(0);
        assert_eq!((shown.index, store.pixels(0, 2).is_some()), (Some(0), true));
        assert_eq!(asked(&mut store), ["open a"]);
    }

    #[test]
    fn a_rate_asked_by_the_page_limits_the_frames_asked_and_shown() {
        for (name, ask, later) in [("frames:a:loop", "0+4/1", 6), ("frames:a:loop:rate=30", "0+4/2", 6), ("frames:a:loop:rate=20", "0+1/2", 6)] {
            let mut host = Host::started(600, 60, name);
            host.see(0.001, &[(1, name)]);
            assert_eq!(host.log(), [ask], "{name}");
            host.answer();
            host.see(0.002, &[(1, name)]);
            while host.answer() {}
            let shown = host.see(0.002 + 6.5 / 60., &[(1, name)]);
            while host.answer() {}
            let every = 60 / name.rsplit_once('=').map_or(60, |(_, rate)| rate.parse().unwrap());
            let shown = host.see(0.002 + 6.5 / 60., &[(1, name)]).into_iter().next().flatten().or(shown[0]);
            assert_eq!(shown.map(|index| index % every), Some(0), "{name} {later}");
        }
    }

    #[test]
    fn an_ask_that_is_dropped_before_it_leaves_is_made_again() {
        let mut store: FrameStore = FrameStore::default();
        let name = "frames:a:loop";
        pass(&mut store, 0., &[(1, name, 8)]);
        store.opened("a", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
        pass(&mut store, 0.001, &[(1, name, 8)]);
        answer(&mut store);
        pass(&mut store, 0.002, &[(1, name, 8)]);
        pass(&mut store, 0.102, &[(1, name, 8)]);
        pass(&mut store, 0.103, &[(1, name, 16)]);
        while store.take_ask().is_some() {}
        pass(&mut store, 0.104, &[(1, name, 8)]);
        let widths: Vec<_> = std::iter::from_fn(|| store.take_ask())
            .filter_map(|ask| match ask {
                FrameAsk::Frames { frame, .. } => Some(frame.width),
                _ => None,
            })
            .collect();
        assert_eq!(widths, [8]);
    }

    #[test]
    fn a_name_is_read_by_one_rule_and_a_key_that_is_too_long_fails() {
        for name in ["frames:a:loop", "frames:a b.c[d=1]:once:count=2:end=first", "frames:a:still:tint:from=1", "frames:a:loop:rate=30:play=7:paused"] {
            assert!(frame_key(name).is_some(), "{name}");
        }
        for name in ["frames:account:12:loop", "frames:a", "frames:a:12", "frames:a:loop:b", "frames::loop", "gif:a:loop"] {
            assert_eq!(frame_key(name), None, "{name}");
        }
        let long = format!("frames:{}:loop", "k".repeat(MAX_KEY_BYTES + 1));
        let mut store: FrameStore = FrameStore::default();
        for now in [0., 0.1] {
            assert_eq!(pass(&mut store, now, &[(1, &long, 8)]).remove(0).index, None);
        }
        assert_eq!(store.take_ask(), None);
    }

    #[test]
    fn pictures_not_started_ask_for_one_frame_and_then_cost_nothing() {
        let names: Vec<_> = (0..100).map(|number| format!("frames:k{number}:once:end=first:play=0")).collect();
        let ended = "frames:end:still:end=last".to_owned();
        let shown: Vec<_> = names.iter().chain([&ended]).enumerate().map(|(element, name)| (element as u64, name.as_str(), 8)).collect();
        let mut store: FrameStore = FrameStore::default();
        let mut asked = Vec::new();
        for step in 0..40 {
            let answers = pass(&mut store, f64::from(step) / 30., &shown);
            if step > 2 {
                assert!(answers.iter().all(|shown| !shown.moves && shown.events.is_empty()), "{step}");
                assert_eq!(store.take_ask(), None, "{step}");
                assert_eq!((answers[0].index, answers[100].index), (Some(0), Some(29)));
            }
            while let Some(ask) = store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false }),
                    FrameAsk::Frames { request, first, count, .. } => {
                        asked.push((first, count));
                        store.deliver(request, 32, &vec![0; 256 * count]);
                    }
                    FrameAsk::Close { .. } => {}
                }
            }
        }
        assert_eq!(asked.len(), 101, "{asked:?}");
        assert!(asked.iter().all(|&(_, count)| count == 1), "{asked:?}");
        let started = names[0].replace("play=0", "play=1");
        let answers = pass(&mut store, 2., &[(0, &started, 8)]);
        assert!(answers[0].moves, "{answers:?}");
    }

    fn play(mix: &[(usize, u32, usize)]) -> (usize, usize, usize) {
        let pictures: Vec<_> = mix
            .iter()
            .flat_map(|&(number, side, frames)| std::iter::repeat_n((side, frames), number))
            .enumerate()
            .map(|(element, (side, frames))| (element as u64, format!("frames:k{element}:loop"), side, frames))
            .collect();
        let frames: HashMap<String, usize> = pictures.iter().map(|p| (format!("k{}", p.0), p.3)).collect();
        let round = pictures.iter().map(|p| p.3).max().unwrap();
        let mut store: FrameStore<()> = FrameStore::default();
        let (mut first, mut later, mut most) = (0, 0, 0);
        let mut last = vec![0; pictures.len()];
        for step in 0..round * 10 {
            store.begin(0, step as f64 / 30. + if step > 2 { 0.016 } else { 0.001 }, true, false);
            for (element, name, side, count) in &pictures {
                let shown = store.show(0, *element, name, *side, *side, true).index;
                let before = std::mem::replace(&mut last[*element as usize], shown.unwrap_or(0));
                assert!(step < 3 || shown == Some((before + 1) % count), "{name} at {step}: {before} then {shown:?}");
            }
            store.end(0);
            while let Some(ask) = store.take_ask() {
                match ask {
                    FrameAsk::Open { key } => {
                        let info = FrameInfo { width: 8, height: 8, frames: frames[&key], rate: 30, tintable: false };
                        store.opened(&key, info);
                    }
                    FrameAsk::Frames { request, frame, count, .. } => {
                        *if step < round { &mut first } else { &mut later } += count;
                        let row = frame.width as usize * 4;
                        let bytes = vec![0; row * frame.height as usize * count];
                        store.deliver_with(request, row, &bytes, |_, _| Some(()));
                    }
                    FrameAsk::Close { .. } => {}
                }
            }
            most = most.max(store.bytes());
        }
        (first, later, most)
    }

    #[test]
    fn a_loop_that_fits_is_asked_once_and_one_that_does_not_never_makes_the_screen_wait() {
        for mix in [&[(1, 240, 180)][..], &[(100, 40, 60)][..], &[(2, 240, 180), (60, 40, 90)][..]] {
            let (first, later, most) = play(mix);
            println!("{mix:?}: {first} frames asked in the first round, {later} in the nine after it, {most} bytes at most");
            assert!(most <= STORE_BYTES, "{mix:?}: {most}");
            let all: usize = mix.iter().map(|&(number, side, frames)| number * frames * side as usize * side as usize * 4).sum();
            if all <= STORE_BYTES {
                assert_eq!(later, 0, "{mix:?}");
            } else {
                assert!(later < first * 9, "{mix:?}: {later} of {first}");
            }
        }
    }

    fn step(store: &mut FrameStore, now: f64, name: &str, late: &[&str], refused: &[&str], log: &mut Vec<String>) -> (Option<String>, Option<usize>, Vec<MediaEvent>) {
        let shown = pass(store, now, &[(1, name, 8)]).remove(0);
        let key = store.elements.get(&(0, 1)).and_then(|element| element.picture.as_ref()).map(|picture| picture.0.key.clone());
        assert_eq!(key.is_some(), shown.index.is_some());
        let mut waiting = VecDeque::new();
        while let Some(ask) = store.take_ask() {
            match ask {
                FrameAsk::Open { key } if refused.contains(&key.as_str()) => store.open_failed(&key),
                FrameAsk::Open { key } if !late.contains(&key.as_str()) => {
                    store.opened(&key, FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false })
                }
                FrameAsk::Open { key } => waiting.push_back(FrameAsk::Open { key }),
                FrameAsk::Frames { request, frame, count, .. } => {
                    store.deliver(request, 32, &vec![0; 8 * frame.height as usize * 4 * count]);
                }
                FrameAsk::Close { key } => log.push(format!("close {key} at {now}")),
            }
        }
        store.asks.append(&mut waiting);
        (key, shown.index, shown.events)
    }

    #[test]
    fn a_changed_key_keeps_the_old_picture_until_the_new_one_has_its_first_frame() {
        for mode in ["loop", "once", "still"] {
            let mut store: FrameStore = FrameStore::default();
            let mut log = Vec::new();
            let [a, b, c] = ["a", "b", "c"].map(|key| format!("frames:{key}:{mode}:keep"));
            for tick in 0..5 {
                step(&mut store, f64::from(tick) / 30., &a, &[], &[], &mut log);
            }
            let old = step(&mut store, 0.2, &a, &[], &[], &mut log);
            assert_eq!(old.0.as_deref(), Some("a"), "{mode}");
            for (now, name) in [(0.3, &b), (0.4, &c), (5., &c)] {
                let shown = step(&mut store, now, name, &["b", "c"], &[], &mut log);
                assert_eq!((shown.0.as_deref(), shown.1, shown.2), (Some("a"), old.1, vec![]), "{mode} at {now}");
            }
            assert!(!log.iter().any(|line| line.starts_with("close a")), "{mode}: {log:?}");
            store.opened("c", FrameInfo { width: 8, height: 8, frames: 30, rate: 30, tintable: false });
            step(&mut store, 9., &c, &[], &[], &mut log);
            let new = step(&mut store, 9.1, &c, &[], &[], &mut log);
            assert_eq!((new.0.as_deref(), new.1), (Some("c"), Some(0)), "{mode}");
            assert_eq!(new.2, [MediaEvent::Loaded { frames: 30 }], "{mode}");
            for now in [10.9, 11.2, 12.] {
                step(&mut store, now, &c, &[], &[], &mut log);
            }
            let closed: Vec<_> = log.iter().filter(|line| line.starts_with("close a")).collect();
            assert_eq!(closed, ["close a at 11.2"], "{mode}");
        }
    }

    #[test]
    fn a_key_that_cannot_be_opened_is_told_once_and_the_old_picture_goes() {
        let mut store: FrameStore = FrameStore::default();
        let mut log = Vec::new();
        for tick in 0..5 {
            step(&mut store, f64::from(tick) / 30., "frames:a:loop", &[], &[], &mut log);
        }
        let mut told = Vec::new();
        for tick in 5..12 {
            let shown = step(&mut store, f64::from(tick) / 30., "frames:no:loop:keep", &[], &["no"], &mut log);
            assert_eq!(shown.0.as_deref(), (tick == 5).then_some("a"), "{tick}");
            told.extend(shown.2);
        }
        assert_eq!(told, [MediaEvent::Failed]);
        for name in ["frames:account:12:loop", "frames:late:loop"] {
            let told: Vec<_> = (20..30).flat_map(|tick| step(&mut store, f64::from(tick) / 30., name, &["late"], &[], &mut log).2).collect();
            assert_eq!(told.len(), usize::from(name.contains("account")), "{name}: {told:?}");
        }
    }

    #[test]
    fn a_changed_key_drops_the_old_picture_at_once_unless_the_name_keeps_it() {
        let mut store: FrameStore = FrameStore::default();
        let mut log = Vec::new();
        for tick in 0..5 {
            step(&mut store, f64::from(tick) / 30., "frames:a:loop", &[], &[], &mut log);
        }
        let shown = step(&mut store, 0.2, "frames:b:loop", &["b"], &[], &mut log);
        assert_eq!((shown.0, shown.1), (None, None));
        let shown = step(&mut store, 0.3, "frames:b:loop:keep", &["b"], &[], &mut log);
        assert_eq!((shown.0, shown.1), (None, None));
    }

    #[test]
    fn a_refused_name_is_told_again_after_a_good_one_and_forgotten_with_its_element() {
        let mut store: FrameStore = FrameStore::default();
        let (bad, good) = ("frames:account:12:loop", "frames:a:loop");
        let told: Vec<_> = [bad, bad, good, bad, bad]
            .iter()
            .enumerate()
            .map(|(tick, name)| pass(&mut store, tick as f64, &[(1, name, 8)]).remove(0).events.len())
            .collect();
        assert_eq!(told, [1, 0, 0, 1, 0]);
        pass(&mut store, 6., &[]);
        assert!(store.refused.is_empty());
    }

    fn glimpse(host: &mut Host, now: f64, elements: &[(u64, &str, bool)]) -> Vec<(Option<usize>, bool, usize)> {
        host.store.begin(0, now, true, false);
        let shown = elements.iter().map(|&(element, name, is_shown)| {
            let shown = host.store.show(0, element, name, 8, 8, is_shown);
            (shown.index, shown.moves, shown.events.len())
        }).collect();
        host.store.end(0);
        shown
    }

    #[test]
    fn a_picture_out_of_view_stands_on_the_frame_of_its_time_without_moving_or_asking() {
        let mut host = Host::started(4, 10, LOOP);
        let mut twin = Host::started(4, 10, LOOP);
        for host in [&mut host, &mut twin] {
            host.see(0., &[(1, LOOP)]);
            while host.answer() {}
            assert_eq!(glimpse(host, 0., &[(1, LOOP, true)]), [(Some(0), true, 1)]);
            host.log();
        }
        for (now, stands) in [(0.15, 1), (0.25, 2), (5., 2)] {
            assert_eq!(glimpse(&mut host, now, &[(1, LOOP, false)]), [(Some(stands), false, 0)]);
            assert!(host.store.take_ask().is_none());
        }
        let back = glimpse(&mut host, 5.35, &[(1, LOOP, true)]);
        assert_eq!((back[0].0, back[0].1), (Some(1), true));
        let steady = glimpse(&mut twin, 5.35, &[(1, LOOP, true)]);
        assert_eq!((back[0].0, back[0].1), (steady[0].0, steady[0].1));
    }

    #[test]
    fn a_picture_first_met_out_of_view_asks_for_one_frame_and_starts_when_it_is_seen() {
        let mut host = Host::new(4, 10);
        glimpse(&mut host, 0., &[(1, LOOP, false)]);
        host.store.take_ask();
        host.open();
        assert_eq!(glimpse(&mut host, 1., &[(1, LOOP, false)]), [(None, false, 0)]);
        let Some(FrameAsk::Frames { request, frame, first, count, step }) = host.store.take_ask() else { panic!("no ask") };
        assert_eq!((first, count), (0, 1));
        host.waiting.push_back((request, frame, first, count, step));
        assert!(host.answer());
        assert_eq!(glimpse(&mut host, 2., &[(1, LOOP, false)]), [(Some(0), false, 1)]);
        assert_eq!(glimpse(&mut host, 7., &[(1, LOOP, false)]), [(Some(0), false, 0)]);
        assert!(host.store.take_ask().is_none());
        assert_eq!(glimpse(&mut host, 7.5, &[(1, LOOP, true)])[0].0, Some(0));
    }

    #[test]
    fn of_two_equal_pictures_only_the_one_in_view_moves() {
        let mut host = Host::started(4, 10, LOOP);
        host.see(0., &[(1, LOOP), (2, LOOP)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0., &[(1, LOOP, true), (2, LOOP, true)]), [(Some(0), true, 1), (Some(0), true, 1)]);
        for order in [[(2, LOOP, false), (1, LOOP, true)], [(1, LOOP, true), (2, LOOP, false)]] {
            let shown = glimpse(&mut host, 0.25, &order);
            let moving: Vec<u64> = order.iter().zip(&shown).filter(|(_, shown)| shown.1).map(|(one, _)| one.0).collect();
            assert_eq!(moving, [1]);
        }
        assert!(host.store.loop_frame(0, 1, 0.3).is_some());
    }

    #[test]
    fn a_once_picture_out_of_view_ends_by_the_clock_without_moving() {
        let once = "frames:a:once";
        let mut host = Host::started(4, 10, once);
        host.see(0., &[(1, once)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0., &[(1, once, true)]), [(Some(0), true, 1)]);
        host.log();
        assert_eq!(glimpse(&mut host, 0.15, &[(1, once, false)]), [(Some(1), false, 0)]);
        assert!(host.store.take_ask().is_none());
        host.see(9., &[(1, once)]);
        while host.answer() {}
        let back = glimpse(&mut host, 9., &[(1, once, true)]);
        assert_eq!((back[0].0, back[0].1), (Some(3), false));
    }

    #[test]
    fn a_playing_clock_never_steps_backward_after_a_lookahead_turn() {
        let mut host = Host::started(4, 10, LOOP);
        host.see(0., &[(1, LOOP)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0., &[(1, LOOP, true)])[0].0, Some(0));
        assert_eq!(glimpse(&mut host, 0.25, &[(1, LOOP, true)])[0].0, Some(2));
        assert_eq!(glimpse(&mut host, 0.15, &[(1, LOOP, true)])[0].0, Some(2));
        assert_eq!(glimpse(&mut host, 0.15, &[(1, LOOP, false)])[0].0, Some(2));
        assert_eq!(glimpse(&mut host, 0.35, &[(1, LOOP, true)])[0].0, Some(3));
    }

    #[test]
    fn a_once_status_keeps_its_clock_across_twenty_seconds_away_size_tint_and_lookahead() {
        let status_a = "frames:a:once:count=2:end=first:tint:keep:rate=30";
        let status_a_notint = "frames:a:once:count=2:end=first:keep:rate=30";
        let status_b = "frames:b:once:count=2:end=first:tint:keep:rate=30";
        let mut host = Host::started(30, 30, status_a);
        host.see(0., &[(1, status_a)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0., &[(1, status_a, true)])[0].0, Some(0));
        for step in 1..=10 {
            let t = f64::from(step) / 30.;
            host.see(t, &[(1, status_a)]);
            while host.answer() {}
        }
        assert_eq!(glimpse(&mut host, 0.35, &[(1, status_a, true)])[0].0, Some(10));
        host.store.begin(0, 0.4, true, false);
        let visible = host.store.show(0, 1, status_a, 8, 8, true);
        let lookahead = host.store.show(0, 1, status_a, 8, 8, false);
        host.store.end(0);
        assert!(visible.moves);
        assert_eq!(lookahead.index, visible.index);
        host.store.begin(0, 0.45, true, false);
        let resized = host.store.show(0, 1, status_a_notint, 16, 16, true);
        host.store.end(0);
        assert!(resized.moves || host.store.clocks.contains_key(&ClockId::Own(0, 1)));
        let Some(FrameAsk::Frames { first, .. }) = host.store.take_ask() else { panic!("expected ask for resized frame") };
        assert!(first >= 12, "resized/untinted status must keep clock position, got frame {first}");
        host.see(0.5, &[]);
        host.see(25.0, &[]);
        assert!(host.log().iter().any(|l| l == "close a"), "offscreen source must still close after KEEP_SECONDS");
        assert!(host.store.clocks.contains_key(&ClockId::Own(0, 1)), "once clock must stay while page is open");
        host.store.begin(0, 25.1, true, false);
        host.store.show(0, 1, status_a, 8, 8, true);
        host.store.end(0);
        assert!(matches!(host.store.take_ask(), Some(FrameAsk::Open { ref key }) if key == "a"));
        host.store.opened("a", host.info);
        host.store.begin(0, 25.15, true, false);
        let returning = host.store.show(0, 1, status_a, 8, 8, true);
        host.store.end(0);
        assert!(!returning.moves, "finished once status returning after 20 s must not replay");
        let Some(FrameAsk::Frames { request, frame, first, count, step }) = host.store.take_ask() else { panic!("expected resting frame ask") };
        assert_eq!((first, count), (0, 1), "finished status must ask only for its resting frame");
        host.waiting.push_back((request, frame, first, count, step));
        assert!(host.answer());
        let settled = glimpse(&mut host, 25.2, &[(1, status_a, true)])[0];
        assert_eq!((settled.0, settled.1), (Some(0), false));
        let later = glimpse(&mut host, 25.5, &[(1, status_a, true)])[0];
        assert_eq!((later.0, later.1), (Some(0), false));
        host.store.begin(0, 26.0, true, false);
        host.store.show(0, 1, status_b, 8, 8, true);
        host.store.end(0);
        assert!(matches!(host.store.take_ask(), Some(FrameAsk::Open { ref key }) if key == "b"));
        host.store.opened("b", host.info);
        host.see(26.05, &[(1, status_b)]);
        while host.answer() {}
        let changed = glimpse(&mut host, 26.05, &[(1, status_b, true)])[0];
        assert_eq!((changed.0, changed.1), (Some(0), true));
        host.store.close(0);
        assert!(host.store.clocks.is_empty());
    }

    #[test]
    fn a_held_returning_once_status_never_flashes_back_to_frame_zero() {
        let status = "frames:a:once:count=2:end=first:tint:keep:rate=30";
        let mut host = Host::started(60, 30, status);
        host.see(0., &[(1, status)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0., &[(1, status, true)])[0].0, Some(0));
        for tick in 1..=20 {
            let t = f64::from(tick) / 30.;
            host.see(t, &[(1, status)]);
            while host.answer() {}
        }
        assert_eq!(glimpse(&mut host, 0.68, &[(1, status, true)])[0].0, Some(20));
        host.see(0.70, &[(2, status)]);
        while host.answer() {}
        assert_eq!(glimpse(&mut host, 0.70, &[(2, status, false)])[0].0, Some(0));
        host.log();
        let back = glimpse(&mut host, 0.90, &[(1, status, false)])[0];
        assert!(back.0 != Some(0), "held returning status must never flash back to frame 0, got {:?}", back.0);
        assert!(host.log().iter().all(|l| !l.starts_with("0+")), "held returning status must not request frame 0: {:?}", host.log());
    }
}
