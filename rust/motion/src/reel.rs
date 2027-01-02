use super::{
    batch_capacity, end_frame, frame_key, is_over, Batch, Clock, ClockId, Element, FrameAsk, FrameKey, FrameStore, Source, SourceState,
    MAX_BATCH_STEP, MAX_FRAME_SIDE, MAX_KEY_BYTES, SHOWN_RATE, STORE_BYTES,
};
use std::collections::HashMap;
use crate::media_clock::{MediaEvent, MediaShown, MediaSource};

const REEL_BYTES: usize = STORE_BYTES / 4;

#[derive(PartialEq, Eq, Hash)]
struct Held {
    frame: FrameKey,
    first: usize,
    last: usize,
    every: usize,
}

pub(super) struct Playing {
    at: (u64, u64),
    held: Held,
    clock: ClockId,
    piece: usize,
    requested_step: usize,
    window: usize,
    is_settled: bool,
}

const WHOLE_BYTES: usize = STORE_BYTES / 4 * 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reel {
    pub frames: Vec<usize>,
    pub preview: Option<usize>,
    pub piece: usize,
    pub number: u64,
    pub length: usize,
    pub key: Option<FrameKey>,
    pub seconds: f64,
    pub step: f64,
    pub elapsed: f64,
    pub passes: u32,
    pub tintable: bool,
    pub is_held_back: bool,
    pub events: Vec<MediaEvent>,
}

impl Playing {
    fn whole(&self) -> bool {
        self.is_settled && self.piece == 0
    }

    fn requested_bytes(players: &[Playing]) -> u64 {
        let Some(one) = players.first() else { return 0 };
        let frame = &one.held.frame;
        Self::frames(players, true) as u64 * u64::from(frame.width) * u64::from(frame.height) * 4
    }

    fn frames(players: &[Playing], requested: bool) -> usize {
        let step = |p: &Playing| if requested { p.requested_step } else { p.held.every };
        let mut ranges = players.iter().filter(|p| requested || p.whole());
        let Some(one) = ranges.next() else { return 0 };
        let last = ranges.clone().map(|p| p.held.last).max();
        let Some(last) = last else { return (one.held.last - one.held.first) / step(one) + 1 };
        if one.held.first == 0 && step(one) == 1 && one.held.last >= last { return one.held.last + 1; }
        let mut marked = vec![0u64; one.held.last.max(last) / 64 + 1];
        for p in std::iter::once(one).chain(ranges) {
            for index in (p.held.first..=p.held.last).step_by(step(p)) {
                marked[index / 64] |= 1 << (index % 64);
            }
        }
        marked.iter().map(|word| word.count_ones() as usize).sum()
    }
}

#[derive(Default)]
pub(super) struct Budget {
    requested: u64,
    whole: usize,
    windows: usize,
    streaming: usize,
    stills: usize,
}

impl Budget {
    fn count(&mut self, players: &[Playing], add: bool) {
        let Some(one) = players.first() else { return };
        let requested = Playing::requested_bytes(players);
        if add { self.requested += requested; } else { self.requested -= requested; }
        let adjust = |value: &mut usize, bytes| if add { *value += bytes } else { *value -= bytes };
        let frame = &one.held.frame;
        adjust(&mut self.whole, Playing::frames(players, false) * frame.width as usize * frame.height as usize * 4);
        for (i, one) in players.iter().enumerate() {
            if one.whole() || players.iter().any(|p| p.whole() && p.held == one.held)
                || players[..i].iter().any(|p| p.held == one.held && p.clock == one.clock)
            {
                continue;
            }
            adjust(&mut self.windows, one.window);
            adjust(&mut self.streaming, 1);
        }
    }
}

fn position_at(seconds: f64, pass: f64, step: f64, length: usize) -> usize {
    let seconds = seconds + step * 1e-6;
    let passes = (seconds / pass).floor();
    passes as usize * length + (((seconds - passes * pass) / step) as usize).min(length - 1)
}

impl<P> FrameStore<P> {
    fn in_flight(&self) -> usize {
        self.pictures
            .iter()
            .filter_map(|(frame, pictures)| Some(pictures.asked?.count * frame.width as usize * 4 * frame.height as usize))
            .sum()
    }

    fn room_for(&mut self, needed: usize) -> bool {
        if self.bytes + needed <= STORE_BYTES {
            return true;
        }
        let mut held: HashMap<&FrameKey, Vec<u64>> = HashMap::new();
        for element in self.elements.values().filter(|element| !element.ahead.is_empty()) {
            let marked = held.entry(&element.frame).or_default();
            for &index in &element.ahead {
                if marked.len() <= index / 64 {
                    marked.resize(index / 64 + 1, 0);
                }
                marked[index / 64] |= 1 << (index % 64);
            }
        }
        let mut oldest: Vec<_> = self.pictures.iter_mut().filter(|(_, pictures)| !pictures.frames.is_empty()).collect();
        oldest.sort_by(|a, b| a.1.used.total_cmp(&b.1.used));
        for keep_preview in [true, false] {
            let limit = if keep_preview { STORE_BYTES - STORE_BYTES / 16 } else { STORE_BYTES };
            for (frame, pictures) in &mut oldest {
                if self.bytes + needed <= limit {
                    return true;
                }
                let preview = pictures.on_screen.or(pictures.latest);
                let marked = held.get(*frame);
                let is_held = |index: usize| marked.and_then(|words| words.get(index / 64)).is_some_and(|word| word >> (index % 64) & 1 == 1);
                let bytes = &mut self.bytes;
                pictures.frames.retain(|&index, (_, size)| {
                    let keeps = *bytes + needed <= limit || keep_preview && preview == Some(index) || is_held(index);
                    if !keeps {
                        *bytes -= *size;
                    }
                    keeps
                });
            }
        }
        self.bytes + needed <= STORE_BYTES
    }

    pub fn reel(&mut self, owner: u64, element: u64, name: &str, width: u32, height: u32, is_shown: bool, room: usize) -> Reel {
        let mut reel = Reel::default();
        if room == 0 {
            return reel;
        }
        let at = (owner, element);
        let Some(source) = MediaSource::read(name) else { return reel };
        let Some(key) = frame_key(name).filter(|key| key.len() <= MAX_KEY_BYTES) else {
            if self.refused.insert(at, (name.to_owned(), 0)).is_none_or(|(before, _)| before != name) {
                reel.events.push(MediaEvent::Failed);
            }
            return reel;
        };
        let refused = self.refused.remove(&at);
        if !(1..=MAX_FRAME_SIDE).contains(&width)
            || !(1..=MAX_FRAME_SIDE).contains(&height)
            || width as usize * 4 * height as usize > STORE_BYTES
        {
            let shown = (format!("{name} {width}x{height}"), 0);
            if refused.as_ref() != Some(&shown) {
                reel.events.push(MediaEvent::Failed);
            }
            self.refused.insert(at, shown);
            return reel;
        }
        let before = self.unplay(at);
        let frame = FrameKey { key: key.to_owned(), width, height };
        let now = self.now;
        let id = if source.repeats() { ClockId::Shared(owner, name.to_owned()) } else { ClockId::Own(owner, element) };
        if matches!(id, ClockId::Own(..))
            && (self.elements.get(&at).is_some_and(|known| known.frame.key != frame.key)
                || self.clocks.get(&id).is_some_and(|clock| !clock.key.is_empty() && clock.key != frame.key))
        {
            self.clocks.remove(&id);
        }
        let is_new = self.elements.get(&at).is_none_or(|known| known.clock != id || known.frame != frame);
        if is_new {
            self.leaving(at);
            self.reels_changed = true;
        }
        let mut open = || {
            self.request += 1;
            self.asks.push_back(FrameAsk::Open { key: frame.key.clone() });
            SourceState::Opening(self.request)
        };
        let opened = self.sources.entry(frame.key.clone()).or_insert_with(|| Source { state: open(), used: now, visible: true });
        let mounts = is_new && !self.elements.contains_key(&at);
        if mounts && matches!(opened.state, SourceState::Failed) {
            opened.state = open();
        }
        opened.used = now;
        let pictures = self.pictures.entry(frame.clone()).or_default();
        pictures.used = now;
        pictures.failed &= !mounts || !pictures.frames.is_empty();
        let mut told = self.elements.get(&at).and_then(|known| known.told.clone());
        let mut has_failed = self.elements.get(&at).is_some_and(|known| known.has_failed && known.frame.key == frame.key);
        let mut ahead = Vec::new();
        let mut ask = None;
        let mut events = Vec::new();
        let mut moving = false;
        if let SourceState::Ready(info, timeline) = &opened.state
            && let Some(range @ (first, last)) = source.range(info.frames)
        {
            (pictures.tintable, pictures.total) = (info.tintable, info.frames);
            reel.tintable = info.tintable;
            pictures.loops |= source.repeats();
            let requested_step = info.rate.div_ceil(source.rate().map_or(SHOWN_RATE, |rate| rate.clamp(1, SHOWN_RATE))).max(1) as usize;
            let resting = source.resting(range);
            let holds = self.is_reduced && source.repeats() && resting.is_none();
            let plays = !holds && resting.is_none() && !source.has("paused") && last > first;
            let bytes = width as usize * 4 * height as usize;
            let short_loop = plays && source.repeats() && info.frames <= super::CLIP_FRAMES && source.rate().is_none()
                && requested_step == 1 && first == 0 && last + 1 == info.frames;
            let pressure = short_loop && self.budget.requested - Playing::requested_bytes(&pictures.players)
                + (info.frames * bytes) as u64 > STORE_BYTES as u64;
            let every = if pressure && info.frames.div_ceil(2) * bytes <= WHOLE_BYTES { 2 } else { requested_step };
            let length = (last - first) / every + 1;
            let step_seconds = every as f64 / f64::from(info.rate);
            let held = (STORE_BYTES / bytes).min(room);
            let per_second = (f64::from(info.rate) / every as f64).ceil() as usize;
            let total = length.saturating_mul(bytes);
            let mine = Held { frame: frame.clone(), first, last, every };
            let settled = before.as_ref().filter(|playing| playing.is_settled && playing.held == mine).map(|playing| playing.piece);
            let clock = self.clocks.entry(id.clone()).or_insert_with(Clock::default);
            if clock.key != frame.key {
                clock.key.clone_from(&frame.key);
            }
            let pass_seconds = (last - first + 1) as f64 / f64::from(info.rate);
            let at_position = |seconds: f64| position_at(seconds, pass_seconds, step_seconds, length);
            let mut number = 0;
            let (moves, stands) = if is_shown {
                let media = clock.clock.show(&source, timeline, now, self.is_active && !holds);
                clock.at = now;
                events = media.events;
                let is_exact = resting.is_some() || is_over(&source, range, info.rate, clock.clock.elapsed(now));
                let stands = match () {
                    _ if holds => first,
                    _ if is_exact => media.frame,
                    _ => first + (media.frame - first) / every * every,
                };
                (plays && media.moves, stands)
            } else {
                if matches!(id, ClockId::Own(..)) {
                    clock.clock.leave_sight(now);
                }
                let position = if clock.shown.is_some() { at_position(clock.clock.elapsed(now)) % length } else { 0 };
                let is_done = clock.shown.is_some() && is_over(&source, range, info.rate, clock.clock.elapsed(now));
                let stands = resting.unwrap_or(if is_done { end_frame(&source, range) } else { first + position * every });
                (false, stands)
            };
            let whole = || settled == Some(0) || pictures.players.iter().any(|one| one.whole() && one.held == mine);
            let (piece, spare) = if !moves || length <= room && total <= WHOLE_BYTES && whole() {
                (0, 0)
            } else {
                let shared = pictures.players.iter().any(|p| p.held == mine && p.clock == id);
                let sharers = (self.budget.streaming + usize::from(!shared)).max(1);
                let whole_bytes = self.budget.whole;
                let free = (STORE_BYTES / 8 * 7).saturating_sub(whole_bytes);
                let share = (free / sharers).min(REEL_BYTES);
                let window = ((share / 2) / bytes).max((free / sharers / 2 / bytes).min(4));
                let spare = free.saturating_sub(self.budget.windows + self.budget.stills);
                let part = per_second.min(window).min(held / 2).min(spare / 2 / bytes).max(1);
                let piece = match settled {
                    Some(0) => 0,
                    Some(before) => before.min(part),
                    None if length <= room && total <= share.min(spare) && whole_bytes + total <= WHOLE_BYTES => 0,
                    None => part,
                };
                let piece = if piece == 0 && (length > room || total > WHOLE_BYTES) { part } else { piece };
                (piece, spare)
            };
            let wanted = if !moves {
                vec![stands]
            } else if piece == 0 {
                (first..=last).step_by(every).collect()
            } else {
                let started = if clock.shown.is_some() { clock.clock.elapsed(now) } else { 0. };
                let end = if source.repeats() { usize::MAX } else { length.saturating_mul(source.passes() as usize) };
                number = (at_position(started).min(end.saturating_sub(1)) / piece) as u64;
                let from = number as usize * piece;
                let pieces = if held >= 2 && spare / 2 >= bytes { 2 } else { 1 };
                (from..(from + pieces * piece).min(end)).map(|position| first + position % length * every).collect()
            };
            reel.piece = if moves { piece } else { 0 };
            reel.number = number;
            reel.length = if moves { length } else { 1 };
            events.retain(|event| matches!(event, MediaEvent::Ended { .. }));
            reel.events = events;
            let is_complete = wanted.iter().all(|index| pictures.frames.contains_key(index));
            ahead = wanted;
            let wanted_count = ahead.len();
            let end = end_frame(&source, range);
            if moves && !source.repeats() && !ahead.contains(&end) {
                ahead.push(end);
            }
            if moves {
                let is_settled = is_complete || settled.is_some();
                let window = wanted_count.min(length) * bytes;
                moving = true;
                self.budget.count(&pictures.players, false);
                pictures.players.push(Playing { at, held: mine, clock: id.clone(), piece, requested_step, window, is_settled });
                self.budget.count(&pictures.players, true);
            }
            if is_complete && is_shown && (resting.is_none() || pictures.frames.contains_key(&first)) {
                clock.shown.get_or_insert_with(|| MediaShown { frame: first, moves: true, events: Vec::new() });
            } else if is_shown && (clock.shown.is_none() || moves && !source.repeats() && clock.clock.elapsed(now) == 0.) {
                clock.shown = None;
                clock.clock = Default::default();
                reel.events.retain(|event| !matches!(event, MediaEvent::Ended { .. }));
            }
            if is_complete {
                reel.frames = ahead[..wanted_count].to_vec();
                (reel.seconds, reel.step) = if moves { (pass_seconds, step_seconds) } else { (0., 0.) };
                reel.elapsed = clock.clock.elapsed(now);
                reel.passes = if source.repeats() { 0 } else { source.passes() };
                has_failed &= pictures.failed;
                if told.as_deref() != Some(&frame.key) && !has_failed {
                    reel.events.insert(0, MediaEvent::Loaded { frames: info.frames });
                    told = Some(frame.key.clone());
                }
            } else {
                reel.preview = Some(stands).filter(|at| pictures.frames.contains_key(at)).or_else(|| {
                    pictures.on_screen.filter(|at| source.repeats() && (first..=last).contains(at) && pictures.frames.contains_key(at))
                });
            }
            if !pictures.failed
                && pictures.asked.is_none()
                && let Some(from) = ahead.iter().position(|index| !pictures.frames.contains_key(index))
            {
                let start = ahead[from];
                let step = every.min(MAX_BATCH_STEP);
                let count = if every > MAX_BATCH_STEP {
                    1
                } else {
                    let follows = |(at, index): &(usize, &usize)| **index == start + at * step && !pictures.frames.contains_key(*index);
                    ahead[from..].iter().enumerate().take(batch_capacity(&frame)).take_while(follows).count()
                };
                ask = Some((start, step, count));
            }
        } else if source.repeats() {
            reel.preview = pictures.on_screen.filter(|at| pictures.frames.contains_key(at));
            reel.tintable = pictures.tintable;
        }
        let is_broken = matches!(opened.state, SourceState::Failed) || pictures.failed;
        if let Some(index) = reel.preview.or_else(|| reel.frames.first().copied()) {
            pictures.on_screen = Some(index);
            reel.key = Some(frame.clone());
        } else if let Some((other, at)) = self.in_another_size(&frame, &source, ahead.first().copied()) {
            (reel.preview, reel.key) = (Some(at), Some(other.clone()));
            reel.tintable = self.pictures.get(other).is_some_and(|pictures| pictures.tintable);
        }
        if is_broken && !has_failed {
            reel.events.push(MediaEvent::Failed);
            has_failed = true;
        }
        if is_broken {
            reel.events.retain(|event| !matches!(event, MediaEvent::Ended { .. }));
        }
        let turn = self.turns.get(&owner).copied().unwrap_or(0);
        if !moving { self.budget.stills += width as usize * 4 * height as usize; }
        let name = self.elements.remove(&at).map(|known| known.name).filter(|known| known == name).unwrap_or_else(|| name.to_owned());
        self.elements.insert(at, Element { name, clock: id, frame: frame.clone(), picture: None, index: None, ahead, turn, told, has_failed, shown_in_view: true, is_still_reel: !moving });
        if let Some((first, step, mut count)) = ask {
            let size = frame.width as usize * 4 * frame.height as usize;
            let flight = self.in_flight();
            if !self.room_for(flight + count * size) {
                count = STORE_BYTES.saturating_sub(self.bytes + flight) / size;
            }
            if count == 0 {
                reel.is_held_back = true;
            } else if let Some(pictures) = self.pictures.get_mut(&frame) {
                self.request += 1;
                pictures.asked = Some(Batch { request: self.request, first, count, step });
                self.asks.push_back(FrameAsk::Frames { request: self.request, frame, first, count, step });
            }
        }
        reel
    }

    pub fn picture(&self, frame: &FrameKey, index: usize) -> Option<&P> {
        self.pictures.get(frame)?.frames.get(&index).map(|(pixels, _)| pixels)
    }

    pub(super) fn unplay(&mut self, at: (u64, u64)) -> Option<Playing> {
        let element = self.elements.get(&at)?;
        let is_still_reel = element.is_still_reel;
        let frame = &element.frame;
        let players = &mut self.pictures.get_mut(frame)?.players;
        if let Some(i) = players.iter().position(|p| p.at == at) {
            self.budget.count(players, false);
            let old = players.swap_remove(i);
            self.budget.count(players, true);
            Some(old)
        } else {
            if is_still_reel {
                self.budget.stills = self.budget.stills.saturating_sub(frame.width as usize * 4 * frame.height as usize);
            }
            None
        }
    }

    pub(super) fn release_reels(&mut self, owner: u64, keep_turn: Option<u64>) {
        if self.budget.stills + self.budget.windows + self.budget.whole == 0 { return; }
        let removed: Vec<_> = self
            .elements
            .iter()
            .filter(|&(&(of, _), element)| of == owner && keep_turn.is_none_or(|turn| element.turn != turn))
            .map(|(&at, _)| at)
            .collect();
        for at in removed { self.unplay(at); }
    }

    fn leaving(&mut self, at: (u64, u64)) {
        let Some(known) = self.elements.get(&at) else { return };
        if let Some(clock) = self.clocks.get_mut(&known.clock) {
            clock.at = self.now;
        }
        if let Some(source) = self.sources.get_mut(&known.frame.key) {
            source.used = self.now;
        }
    }

    pub fn forget_at(&mut self, now: f64, owner: u64, element: u64) {
        self.now = now;
        self.forget(owner, element);
    }

    pub fn forget(&mut self, owner: u64, element: u64) {
        self.leaving((owner, element));
        self.refused.remove(&(owner, element));
        self.unplay((owner, element));
        self.reels_changed |= self.elements.remove(&(owner, element)).is_some();
        if self.elements.is_empty() { self.sweep(); }
    }

    pub fn clock_at(&mut self, now: f64, is_active: bool, is_reduced: bool) {
        (self.now, self.is_active, self.is_reduced) = (now, is_active, is_reduced);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use super::super::FrameInfo;
    use super::*;

    fn run(store: &mut FrameStore, now: f64, name: &str, side: u32, frames: usize) -> (Reel, Vec<String>) {
        run_as(store, 1, now, name, side, frames)
    }

    fn run_as(store: &mut FrameStore, element: u64, now: f64, name: &str, side: u32, frames: usize) -> (Reel, Vec<String>) {
        let mut log = Vec::new();
        store.clock_at(now, true, false);
        for _ in 0..2000 {
            let reel = store.reel(0, element, name, side, side, true, 1024);
            let mut asked = false;
            while let Some(ask) = store.take_ask() {
                asked = true;
                match ask {
                    FrameAsk::Open { key } if key == "gone" => store.open_failed(&key),
                    FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: side, height: side, frames, rate: 30, tintable: false }),
                    FrameAsk::Frames { request, frame, first, count, step } => {
                        log.push(format!("{first}+{count}/{step}"));
                        store.deliver(request, frame.width as usize * 4, &vec![0; (frame.width * frame.height * 4) as usize * count]);
                    }
                    FrameAsk::Close { key } => log.push(format!("close {key}")),
                }
            }
            if !asked {
                return (reel, log);
            }
        }
        panic!("the reel never settled");
    }

    #[test]
    fn whole_loop_copies_share_frames_as_rows_enter_and_leave() {
        let mut store = FrameStore::default();
        let name = "frames:a:loop";
        let (first, _) = run(&mut store, 1., name, 24, 36);
        assert_eq!(first.frames, (0..36).collect::<Vec<_>>());
        let bytes = 36 * 24 * 24 * 4;
        for id in 2..=100 {
            let (copy, asks) = run_as(&mut store, id, 1.1, name, 24, 36);
            assert_eq!(copy.frames, first.frames);
            assert_eq!(copy.piece, 0);
            assert!(asks.is_empty());
            assert_eq!(store.bytes(), bytes);
        }
        for id in 1..100 {
            store.forget(0, id);
        }
        let (last, asks) = run_as(&mut store, 100, 1.2, name, 24, 36);
        assert_eq!(last.frames, first.frames);
        assert!(asks.is_empty());
        assert_eq!(store.bytes(), bytes);
        let small = store.reel(0, 101, name, 24, 24, true, 8);
        assert!(small.piece > 0 && small.frames.len() <= 8);
    }

    #[test]
    fn repeated_reels_keep_live_sources_fresh_and_expire_hidden_ones() {
        let mut store = FrameStore::default();
        let name = "frames:a:loop";
        run(&mut store, 1., name, 12, 4);
        run_as(&mut store, 2, 1., "frames:b:loop", 12, 4);
        let (copy, asks) = run_as(&mut store, 3, 4., name, 12, 4);
        assert_eq!(copy.frames.len(), 4);
        assert!(asks.is_empty());
        assert_eq!(store.sources["b"].used, 4.);
        store.forget_at(5., 0, 2);
        let (_, held) = run_as(&mut store, 4, 6., name, 12, 4);
        assert!(held.is_empty());
        assert_eq!(store.sources["b"].used, 5.);
        assert_eq!(store.sources["a"].used, 6.);
        let (next, log) = run_as(&mut store, 5, 8., name, 12, 4);
        assert_eq!(next.frames, copy.frames);
        assert_eq!(log, ["close b"]);
        store.forget_at(9., 0, 1);
        store.forget_at(9., 0, 3);
        store.forget_at(9., 0, 4);
        store.forget_at(9., 0, 5);
        store.age(10.);
        assert!(store.take_ask().is_none());
        store.age(12.);
        assert_eq!(store.take_ask(), Some(FrameAsk::Close { key: "a".into() }));
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn a_pending_open_belongs_to_the_last_copy_even_across_owners() {
        let mut store: FrameStore<()> = FrameStore::default();
        let name = "frames:pending:loop";
        store.clock_at(1., true, false);
        for owner in 1..=3 {
            store.reel(owner, 1, name, 24, 24, true, 32);
        }
        store.forget_at(1.1, 1, 1);
        store.close(2);
        assert_eq!(store.take_ask(), Some(FrameAsk::Open { key: "pending".into() }));
        assert!(store.take_ask().is_none());
        store.forget_at(1.2, 3, 1);
        assert_eq!(store.take_ask(), Some(FrameAsk::Close { key: "pending".into() }));
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn no_host_slots_request_no_frames() {
        let mut store: FrameStore<()> = FrameStore::default();
        store.clock_at(1., true, false);
        assert_eq!(store.reel(0, 1, "frames:a:loop", 1536, 1536, true, 0), Reel::default());
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn scrolling_packs_show_the_first_batch_while_the_rest_is_late() {
        let mut mac = FrameStore::default();
        let mut desktop = FrameStore::default();
        let mut replies = [Vec::new(), Vec::new()];
        let names: Vec<_> = (0..576).map(|id| format!("frames:k{id}:loop:tint")).collect();
        let mut previous = 0..0;
        let (mut available, mut missing) = (0, 0);
        for (tick, row) in (0..=64).chain((0..64).rev()).enumerate() {
            let now = 1. + tick as f64 / 60.;
            let visible = row * 8..row * 8 + 64;
            for id in previous.clone().filter(|id| !visible.contains(id)) {
                mac.forget_at(now, 0, id as u64);
                desktop.forget_at(now, 0, id as u64);
            }
            mac.clock_at(now, true, false);
            desktop.begin(0, now, true, false);
            for (store, pending) in [&mut mac, &mut desktop].into_iter().zip(&mut replies) {
                for batch in pending.drain(..) {
                    give(store, batch, 0);
                }
            }
            for id in visible.clone() {
                let name = &names[id];
                let reel = mac.reel(0, id as u64, name, 60, 60, true, 1024);
                let shown = desktop.show(0, id as u64, name, 60, 60, true);
                if shown.index.is_some() {
                    available += 1;
                    if let Some(key) = &reel.key {
                        let at = reel.frames.first().copied().or(reel.preview).unwrap();
                        assert!(mac.picture(key, at).is_some());
                    } else {
                        missing += 1;
                    }
                }
            }
            desktop.end(0);
            for (store, pending) in [&mut mac, &mut desktop].into_iter().zip(&mut replies) {
                *pending = drain(store, 24);
                assert!(pending.len() <= visible.len());
                assert!(pending.iter().all(|(_, key, _)| names[visible.clone()].iter().any(|name| frame_key(name) == Some(&key.key))));
            }
            previous = visible;
        }
        assert!(available > 6000);
        assert_eq!(missing, 0);
    }

    #[test]
    fn copies_cost_no_extra_frames_and_sixty_full_rate_loops_fit() {
        let mut store: FrameStore<()> = FrameStore::default();
        let names: Vec<_> = (0..80).map(|id| format!("frames:k{}:loop:tint", id % 60)).collect();
        store.clock_at(1., true, false);
        for _ in 0..32 {
            for (at, name) in names.iter().enumerate() {
                let reel = store.reel(0, at as u64, name, 68, 68, true, 1024);
                if !reel.frames.is_empty() { assert_eq!(reel.step, 1. / 30.); }
            }
            for batch in drain(&mut store, 60) { give(&mut store, batch, 0); }
        }
        assert_eq!(store.budget.requested, 60 * 60 * 68 * 68 * 4);
        for (at, name) in names.iter().enumerate() {
            assert_eq!(store.reel(0, at as u64, name, 68, 68, true, 1024).step, 1. / 30.);
        }
    }

    #[test]
    fn a_full_panel_finishes_asking_for_loops() {
        let mut store = FrameStore::default();
        let names: Vec<_> = (0..80).map(|id| format!("frames:k{id}:loop:tint")).collect();
        let mut wake = [0.; 80];
        let mut batches = [0; 6];
        for tick in 0..180 {
            let now = 1. + tick as f64 / 30.;
            store.clock_at(now, true, false);
            for _ in 0..65 {
                for (at, name) in names.iter().enumerate() {
                    if wake[at] > now + 1e-6 { continue; }
                    let reel = store.reel(0, at as u64, name, 68, 68, true, 1024);
                    if !reel.frames.is_empty() {
                        assert_eq!(reel.seconds, 2.);
                        assert!(reel.step <= 1. / 15.);
                        wake[at] = if reel.piece == 0 { f64::INFINITY } else {
                            now + (reel.number + 1) as f64 * reel.piece as f64 * reel.step - reel.elapsed
                        };
                    }
                }
                let pending = drain(&mut store, 60);
                if pending.is_empty() && wake.iter().all(|at| *at > now + 1e-6) { break; }
                batches[tick / 30] += pending.len();
                for batch in pending { give(&mut store, batch, 0); }
                assert!(store.bytes() <= STORE_BYTES);
            }
        }
        assert!(wake.iter().all(|at| *at > 0.));
        assert_eq!(&batches[1..], &[0; 5], "{batches:?}");
    }

    #[test]
    fn a_loop_is_asked_once_whole_and_told_when_it_is_complete() {
        let mut store: FrameStore = FrameStore::default();
        let (reel, log) = run(&mut store, 1., "frames:a:loop", 8, 10);
        assert_eq!(reel.frames, (0..10).collect::<Vec<_>>());
        assert_eq!((reel.passes, reel.seconds, reel.elapsed), (0, 10. / 30., 0.));
        assert_eq!(log, ["0+4/1", "4+4/1", "8+2/1"]);
        assert!((0..10).all(|index| store.picture(reel.key.as_ref().unwrap(), index).is_some()));
        let (later, log) = run(&mut store, 3.5, "frames:a:loop", 8, 10);
        assert_eq!((later.frames.len(), later.elapsed, later.events, log), (10, 2.5, vec![], vec![]));
    }

    #[test]
    fn once_counts_its_passes_and_stands_on_its_end_frame() {
        for (name, passes, end) in [("frames:a:once", 1, 9), ("frames:a:once:count=3:end=first", 3, 0)] {
            let mut store: FrameStore = FrameStore::default();
            let (reel, _) = run(&mut store, 1., name, 8, 10);
            assert_eq!((reel.passes, reel.frames.len(), &reel.events[..]), (passes, 10, &[MediaEvent::Loaded { frames: 10 }][..]), "{name}");
            let (done, _) = run(&mut store, 1. + f64::from(passes) * 10. / 30. + 0.01, name, 8, 10);
            assert_eq!((done.frames, done.events), (vec![end], vec![MediaEvent::Ended { frame: 9 }]), "{name}");
        }
    }

    #[test]
    fn reduced_motion_keeps_the_requested_still_in_a_reel() {
        let mut store: FrameStore = FrameStore::default();
        run(&mut store, 1., "frames:a:loop", 8, 10);
        store.clock_at(2., true, true);
        for (name, frame) in [("frames:a:still:end=last:tint", 9), ("frames:a:still", 0), ("frames:a:loop", 0)] {
            let reel = store.reel(0, 1, name, 8, 8, true, 1024);
            assert_eq!((reel.frames, reel.seconds), (vec![frame], 0.), "{name}");
        }
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn a_reel_that_stands_asks_for_one_frame() {
        for (name, frame) in [("frames:a:still", 0), ("frames:a:still:end=last", 9), ("frames:a:loop:paused", 0), ("frames:a:loop:play=0", 0), ("frames:a:once:from=4:to=4", 4)] {
            let mut store: FrameStore = FrameStore::default();
            let (reel, log) = run(&mut store, 1., name, 8, 10);
            assert_eq!(reel.frames, [frame], "{name}");
            assert_eq!(log.len(), 1, "{name}: {log:?}");
        }
    }

    #[test]
    fn a_range_and_a_rate_choose_the_frames() {
        let mut store: FrameStore = FrameStore::default();
        let (reel, _) = run(&mut store, 1., "frames:a:loop:from=2:to=7:rate=15", 8, 10);
        assert_eq!((reel.frames, reel.seconds), (vec![2, 4, 6], 6. / 30.));
    }

    #[test]
    fn a_key_that_cannot_be_opened_is_told_once() {
        let mut store: FrameStore = FrameStore::default();
        let (reel, _) = run(&mut store, 1., "frames:gone:loop", 8, 10);
        let told: Vec<_> = reel.events.into_iter().chain(run(&mut store, 2., "frames:gone:loop", 8, 10).0.events).collect();
        assert!(told.len() <= 1, "{told:?}");
        store.forget(0, 1);
        assert!(store.elements.is_empty());
    }

    #[test]
    fn two_sizes_of_a_late_picture_both_show_its_first_frame_even_after_one_failed() {
        let (row, bubble) = ("frames:a:loop:rate=30:tint", "frames:a:loop");
        for fails in [false, true] {
            let mut store: FrameStore<()> = FrameStore::default();
            store.clock_at(1., true, false);
            assert_eq!(store.reel(0, 1, row, 16, 16, true, 1024).preview, None);
            assert_eq!(store.reel(0, 2, bubble, 20, 20, true, 1024).preview, None);
            assert!(drain(&mut store, 10).is_empty());
            store.clock_at(40., true, false);
            store.reel(0, 1, row, 16, 16, true, 1024);
            let small = drain(&mut store, 10).remove(0);
            if fails {
                store.frames_failed(small.0);
                assert_eq!(store.reel(0, 1, row, 16, 16, true, 1024).events, [MediaEvent::Failed]);
                assert!(drain(&mut store, 10).is_empty());
                store.reel(0, 3, row, 16, 16, true, 1024);
                let again = drain(&mut store, 10).remove(0);
                store.frames_failed(again.0);
            }
            store.reel(0, 2, bubble, 20, 20, true, 1024);
            let large = drain(&mut store, 10).remove(0);
            let key = large.1.clone();
            give(&mut store, large, 0);
            let shown = store.reel(0, 1, row, 16, 16, true, 1024);
            assert_eq!((shown.preview, shown.key), (Some(0), Some(key)), "{fails}");
            let asked = drain(&mut store, 10);
            assert_eq!(asked.len(), usize::from(fails));
            give(&mut store, asked.into_iter().next().unwrap_or(small), 0);
            let own = store.reel(0, 1, row, 16, 16, true, 1024);
            assert_eq!((own.preview, own.key.map(|key| key.width)), (Some(0), Some(16)), "{fails}");
        }
    }

    #[test]
    fn a_range_that_does_not_fit_comes_in_pieces_that_meet_exactly() {
        let mut store: FrameStore = FrameStore::default();
        let (first, _) = run(&mut store, 1., "frames:a:loop", 512, 180);
        assert_eq!((first.piece, first.number, first.seconds), (8, 0, 6.));
        assert_eq!(first.frames, (0..16).collect::<Vec<_>>());
        let (second, _) = run(&mut store, 1. + 8. / 30. + 0.1, "frames:a:loop", 512, 180);
        assert_eq!((second.number, second.frames), (1, (8..24).collect()));
        let (wrapped, _) = run(&mut store, 1. + 176. / 30. + 0.1, "frames:a:loop", 512, 180);
        assert_eq!(wrapped.number, 22);
        assert_eq!(wrapped.frames[..6], [176, 177, 178, 179, 0, 1]);
        assert!(store.bytes() <= STORE_BYTES);
    }

    #[test]
    fn a_reel_nobody_sees_holds_one_frame() {
        let mut store: FrameStore = FrameStore::default();
        run(&mut store, 1., "frames:a:loop", 8, 10);
        let hidden = store.reel(0, 1, "frames:a:loop", 8, 8, false, 1024);
        assert_eq!((hidden.frames.len(), hidden.seconds), (1, 0.));
        assert_eq!(run(&mut store, 1.5, "frames:a:loop", 8, 10).0.frames.len(), 10);
    }

    #[test]
    fn a_replacement_waits_for_its_first_reel() {
        for initial in ["frames:a:once:from=0:to=2", "frames:a:once:from=3:to=5:play=0"] {
            let mut store: FrameStore = FrameStore::default();
            run(&mut store, 1., initial, 8, 6);
            let name = "frames:a:once:from=3:to=5:play=1";
            store.clock_at(2., true, false);
            assert!(store.reel(0, 1, name, 8, 8, true, 1024).frames.is_empty());
            let Some(FrameAsk::Frames { request, count, .. }) = store.take_ask() else { panic!() };
            store.clock_at(2.2, true, false);
            assert!(store.deliver(request, 32, &vec![0; 256 * count]));
            let ready = store.reel(0, 1, name, 8, 8, true, 1024);
            assert_eq!((ready.frames, ready.elapsed, ready.events), (vec![3, 4, 5], 0., vec![]), "{initial}");
            assert_eq!(run(&mut store, 2.4, name, 8, 6).0.events, [MediaEvent::Ended { frame: 5 }]);
        }
    }

    #[test]
    fn an_end_is_told_once_for_each_playing_and_not_while_nobody_sees() {
        let ends = |reel: &Reel| reel.events.iter().filter(|event| matches!(event, MediaEvent::Ended { .. })).count();
        let mut store: FrameStore = FrameStore::default();
        run(&mut store, 1., "frames:a:once:play=1", 8, 10);
        assert_eq!(ends(&run(&mut store, 2., "frames:a:once:play=1", 8, 10).0), 1);
        assert_eq!(ends(&run(&mut store, 2.1, "frames:a:once:play=1", 8, 10).0), 0);
        assert_eq!(ends(&run(&mut store, 3., "frames:a:once:play=2", 8, 10).0), 0);
        assert_eq!(ends(&run(&mut store, 4., "frames:a:once:play=2", 8, 10).0), 1);
        let name = "frames:b:once";
        run(&mut store, 5., name, 8, 10);
        store.clock_at(5.1, true, false);
        assert_eq!(ends(&store.reel(0, 1, name, 8, 8, false, 1024)), 0);
        store.clock_at(9., true, false);
        assert_eq!(ends(&store.reel(0, 1, name, 8, 8, false, 1024)), 0);
        assert_eq!(ends(&run(&mut store, 9.1, name, 8, 10).0), 1);
        run(&mut store, 10., "frames:c:once", 8, 10);
        assert_eq!(ends(&run(&mut store, 10.1, "frames:c:once:paused", 8, 10).0), 0);
        assert_eq!(ends(&run(&mut store, 14., "frames:c:once:paused", 8, 10).0), 0);
    }

    fn walk(name: &str, side: u32, frames: usize, wanted: usize) -> Vec<usize> {
        let mut store: FrameStore = FrameStore::default();
        let mut seen = Vec::new();
        let mut number = 0;
        while seen.len() < wanted {
            let now = 1. + seen.len() as f64 / 30. + if number > 0 { 1. / 60. } else { 0. };
            let (reel, _) = run(&mut store, now, name, side, frames);
            assert!(store.bytes() <= STORE_BYTES, "{} bytes", store.bytes());
            assert!(!reel.frames.is_empty() && reel.seconds > 0., "{name} {side}: stands at {:?}", reel.frames);
            if reel.piece == 0 {
                return reel.frames.iter().cycle().take(wanted).copied().collect();
            }
            assert_eq!(reel.number, number, "{name} {side}");
            seen.extend(reel.frames.iter().take(reel.piece).copied());
            number += 1;
        }
        seen.truncate(wanted);
        seen
    }

    fn in_order(frames: usize, wanted: usize) -> Vec<usize> {
        (0..wanted).map(|position| position % frames).collect()
    }

    #[test]
    fn a_loop_longer_than_the_room_of_the_host_plays_every_frame() {
        assert_eq!(walk("frames:a:loop", 8, 1025, 1100), in_order(1025, 1100));
    }

    #[test]
    fn a_loop_of_large_frames_plays_every_frame() {
        assert_eq!(walk("frames:a:loop", 1280, 6, 14), in_order(6, 14));
    }

    #[test]
    fn a_loop_of_frames_as_large_as_the_store_plays_every_frame() {
        assert_eq!(walk("frames:a:loop", 4096, 3, 7), in_order(3, 7));
    }

    #[test]
    fn once_in_pieces_ends_on_its_last_short_piece() {
        let mut store: FrameStore = FrameStore::default();
        let (mut seen, name) = (Vec::new(), "frames:a:once");
        for number in 0..3 {
            let (reel, _) = run(&mut store, 1. + seen.len() as f64 / 30. + if number > 0 { 1. / 60. } else { 0. }, name, 1280, 9);
            assert!(reel.seconds > 0., "stands at {:?}", reel.frames);
            seen.extend(reel.frames.iter().take(reel.piece).copied());
        }
        assert_eq!(seen, (0..9).collect::<Vec<_>>());
        let (done, _) = run(&mut store, 1. + 9. / 30. + 0.02, name, 1280, 9);
        assert_eq!((done.frames, done.events), (vec![8], vec![MediaEvent::Ended { frame: 8 }]));
    }

    fn plays_on(store: &mut FrameStore, element: u64, start: f64, name: &str, frames: usize, wanted: usize) {
        let mut position = 0;
        while position < wanted {
            let now = start + position as f64 / 30. + 1. / 60.;
            let (reel, _) = run_as(store, element, now, name, 8, frames);
            assert!(reel.frames.len() <= 1024, "{name}: {} frames", reel.frames.len());
            assert!(store.bytes() <= STORE_BYTES, "{name}: {} bytes", store.bytes());
            let at = if reel.piece == 0 { position % reel.frames.len() } else { position - reel.number as usize * reel.piece };
            assert_eq!(reel.frames.get(at), Some(&(position % frames)), "{name} at position {position}, piece {} number {}", reel.piece, reel.number);
            position += if reel.piece == 0 { 1 } else { (reel.number as usize + 1) * reel.piece - position };
        }
    }

    #[test]
    fn a_loop_whose_range_grows_plays_in_pieces() {
        let mut store: FrameStore = FrameStore::default();
        assert_eq!(run(&mut store, 1., "frames:a:loop:to=9", 8, 1025).0.frames.len(), 10);
        plays_on(&mut store, 1, 2., "frames:a:loop", 1025, 1100);
    }

    #[test]
    fn two_ranges_of_one_source_keep_the_limits() {
        let mut store: FrameStore = FrameStore::default();
        assert_eq!(run(&mut store, 1., "frames:a:loop:to=9", 8, 1025).0.frames.len(), 10);
        plays_on(&mut store, 2, 2., "frames:a:loop", 1025, 1100);
        assert_eq!(run(&mut store, 60., "frames:a:loop:to=9", 8, 1025).0.frames.len(), 10);
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }
    }

    struct Watched {
        name: String,
        side: u32,
        room: usize,
        is_shown: bool,
        is_news: bool,
        wake: f64,
        waits_since: Option<f64>,
        given: Option<(Reel, f64)>,
    }

    fn random_name(random: &mut Random) -> String {
        let mut name = format!("frames:{}:", ["a", "b", "c"][random.below(3)]);
        let once = random.below(3) == 0;
        name += if once { "once" } else { "loop" };
        let total = 1100;
        if random.below(2) == 0 {
            let from = random.below(total);
            let to = from + [0, 1, 3, 9, 40, 200, 1100][random.below(7)];
            name += &format!(":from={from}:to={}", to.min(total - 1));
        } else if random.below(2) == 0 {
            name += &format!(":to={}", [9, 100, 1023, 1024][random.below(4)]);
        }
        if random.below(3) == 0 {
            name += &format!(":rate={}", [1, 7, 15, 30, 60][random.below(5)]);
        }
        if once && random.below(2) == 0 {
            name += &format!(":play={}", 1 + random.below(3));
        }
        name
    }

    fn frames_of(name: &str) -> (usize, usize, usize) {
        let option = |key: &str| name.split(':').find_map(|part| part.strip_prefix(key)?.parse::<usize>().ok());
        let (first, last) = (option("from=").unwrap_or(0), option("to=").unwrap_or(1099));
        (first, last, 30usize.div_ceil(option("rate=").unwrap_or(60).min(60)).max(1))
    }

    fn random_run(seed: u64, steps: usize) {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (most, sides): (usize, &[u32]) = [(40, &[8, 64, 132, 200, 360, 512][..]), (6, &[132, 360, 512][..]), (1, &[8, 512, 1280][..])][random.below(3)];
        let mut store: FrameStore<()> = FrameStore::default();
        let mut watched: HashMap<u64, Watched> = HashMap::new();
        let mut now = 1.;
        let mut is_late = seed % 2 == 1;
        let mut pending: Vec<(u64, FrameKey, usize)> = Vec::new();
        let mut failed: HashSet<(String, u32)> = HashSet::new();
        let mut delivered = false;
        for step in 0..=steps {
            let is_last = step == steps;
            if is_last {
                is_late = false;
                watched.values_mut().for_each(|one| one.is_news = true);
            } else {
                now += [1. / 30., 1. / 30., 1. / 30., 0.5, 7.][random.below(5)];
            }
            if !is_last && (random.below(4) == 0 || watched.is_empty()) {
                let element = random.below(most) as u64;
                let choice = random.below(6);
                if choice == 0 && watched.remove(&element).is_some() {
                    store.forget(0, element);
                } else {
                    let one = watched.entry(element).or_insert_with(|| Watched {
                        name: random_name(&mut random),
                        side: sides[random.below(sides.len())],
                        room: 1024,
                        is_shown: true,
                        is_news: true,
                        wake: 0.,
                        waits_since: None,
                        given: None,
                    });
                    match choice {
                        1 => one.name = random_name(&mut random),
                        2 => one.side = sides[random.below(sides.len())],
                        3 => one.room = [1, 2, 3, 16, 200, 1024][random.below(6)],
                        4 => one.is_shown = !one.is_shown,
                        _ => {}
                    }
                    (one.is_news, one.given) = (true, None);
                }
            }
            store.clock_at(now, true, false);
            for _ in 0..10_000 {
                let mut elements: Vec<u64> = watched.keys().copied().collect();
                elements.sort_unstable();
                for element in elements {
                    let one = watched.get_mut(&element).unwrap();
                    if !(one.is_news || one.wake <= now + 1e-6 || delivered && one.waits_since.is_some()) {
                        continue;
                    }
                    let reel = store.reel(0, element, &one.name, one.side, one.side, one.is_shown, one.room);
                    one.is_news = false;
                    one.wake = f64::INFINITY;
                    assert!(reel.frames.len() <= one.room, "seed {seed} step {step}: {} frames for room {}: {}", reel.frames.len(), one.room, one.name);
                    if reel.frames.is_empty() {
                        if reel.is_held_back {
                            one.wake = now + 0.25;
                        }
                        one.waits_since.get_or_insert(now);
                        continue;
                    }
                    one.waits_since = None;
                    if reel.seconds > 0. {
                        let passes = if reel.passes == 0 { f64::INFINITY } else { f64::from(reel.passes) };
                        if reel.piece > 0 {
                            let next = (reel.number as usize + 1) * reel.piece;
                            let at = (next / reel.length) as f64 * reel.seconds + (next % reel.length) as f64 * reel.step;
                            one.wake = now + (at - reel.elapsed).max(0.);
                        }
                        if passes.is_finite() {
                            one.wake = one.wake.min(now + (passes * reel.seconds - reel.elapsed).max(0.));
                        }
                    }
                    one.given = Some((reel, now));
                }
                delivered = false;
                let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
                if asks.is_empty() && pending.is_empty() {
                    break;
                }
                for ask in asks {
                    match ask {
                        FrameAsk::Open { key } => {
                            store.opened(&key, FrameInfo { width: 8, height: 8, frames: 1100, rate: 30, tintable: false });
                            delivered = true;
                        }
                        FrameAsk::Frames { request, frame, count, .. } => pending.push((request, frame, count)),
                        FrameAsk::Close { .. } => {}
                    }
                }
                let now_given = if is_late { random.below(pending.len() + 1) } else { pending.len() };
                for _ in 0..now_given {
                    let (request, frame, count) = pending.swap_remove(random.below(pending.len()));
                    delivered = true;
                    if is_late && random.below(100) == 0 {
                        store.frames_failed(request);
                        failed.insert((frame.key.clone(), frame.width));
                        continue;
                    }
                    let row = frame.width as usize * 4 + if is_late { [0, 64][random.below(2)] } else { 0 };
                    store.deliver_tight(request, row, &vec![0; row * frame.height as usize * count], |_, _| Some(()));
                    assert!(store.bytes() <= STORE_BYTES, "seed {seed} step {step}: {} bytes", store.bytes());
                }
                if now_given == 0 && !delivered {
                    break;
                }
            }
            let in_flight = store.in_flight();
            assert!(store.bytes() + in_flight <= STORE_BYTES, "seed {seed} step {step}: {} held, {in_flight} in flight", store.bytes());
            for one in watched.values() {
                let is_failed = failed.contains(&(one.name.split(':').nth(1).unwrap_or_default().to_owned(), one.side));
                let is_due = one.waits_since.is_some_and(|since| is_last || seed % 2 == 0 && now - since >= 60.);
                assert!(is_failed || !is_due, "seed {seed} step {step}: {} {} waits for ever, shown {}", one.name, one.side, one.is_shown);
                let Some((reel, at)) = &one.given else { continue };
                if reel.seconds == 0. || one.waits_since.is_some() || one.wake <= now + 1e-6 {
                    continue;
                }
                let (first, last, every) = frames_of(&one.name);
                let length = (last - first) / every + 1;
                assert_eq!(reel.length, length, "seed {seed} step {step}: {}", one.name);
                let position = position_at(reel.elapsed + now - at, reel.seconds, reel.step, length);
                if reel.passes > 0 && position >= length * reel.passes as usize {
                    continue;
                }
                let index = if reel.piece == 0 { Some(position % reel.frames.len()) } else { position.checked_sub(reel.number as usize * reel.piece) };
                let shown = index.and_then(|index| reel.frames.get(index));
                assert_eq!(shown, Some(&(first + position % length * every)), "seed {seed} step {step}: {} position {position} piece {} number {}", one.name, reel.piece, reel.number);
            }
        }
    }

    #[test]
    fn random_elements_keep_the_limits_and_show_their_frames() {
        let number = |key: &str, short: u64| std::env::var(key).ok().and_then(|text| text.parse().ok()).unwrap_or(short);
        let from = number("REEL_SEED", 0);
        for seed in from..from + number("REEL_SEEDS", 6) {
            random_run(seed, number("REEL_STEPS", 300) as usize);
        }
    }

    struct Sight {
        name: String,
        from: usize,
        wake: f64,
        is_waiting: bool,
        given: Option<Reel>,
        start: f64,
    }

    fn crowd(groups: &[(usize, usize)], side: u32) {
        crowd_of(&groups.iter().map(|&(from, count)| (from, count, 180)).collect::<Vec<_>>(), side);
    }

    fn crowd_of(groups: &[(usize, usize, usize)], side: u32) {
        let mut store: FrameStore<()> = FrameStore::default();
        let mut sights: Vec<Sight> = Vec::new();
        for &(from, count, frames) in groups {
            for _ in 0..count {
                let name = format!("frames:k{}:loop:to={}", sights.len(), frames - 1);
                sights.push(Sight { name, from, wake: 0., is_waiting: true, given: None, start: 0. });
            }
        }
        for tick in 0..150 {
            let now = 1. + tick as f64 / 30.;
            store.clock_at(now, true, false);
            let mut is_news = true;
            for _ in 0..1000 {
                for (element, sight) in sights.iter_mut().enumerate() {
                    if tick < sight.from || !(sight.wake <= now + 1e-6 || sight.is_waiting && is_news) {
                        continue;
                    }
                    let reel = store.reel(0, element as u64, &sight.name, side, side, true, 1024);
                    sight.is_waiting = reel.frames.is_empty();
                    sight.wake = f64::INFINITY;
                    if !sight.is_waiting {
                        assert!(reel.seconds > 0., "tick {tick}: {} stands", sight.name);
                        if reel.piece > 0 {
                            sight.wake = now + ((reel.number + 1) as f64 * reel.piece as f64 / 30. - reel.elapsed).max(0.);
                        }
                        if sight.given.is_none() {
                            sight.start = now - reel.elapsed;
                        }
                        sight.given = Some(reel);
                    }
                }
                is_news = false;
                let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
                if asks.is_empty() {
                    break;
                }
                for ask in asks {
                    is_news = true;
                    match ask {
                        FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: side, height: side, frames: 180, rate: 30, tintable: false }),
                        FrameAsk::Frames { request, frame, count, .. } => {
                            let row = frame.width as usize * 4;
                            store.deliver_with(request, row, &vec![0; row * frame.height as usize * count], |_, _| Some(()));
                            assert!(store.bytes() <= STORE_BYTES, "tick {tick}: {} bytes", store.bytes());
                        }
                        FrameAsk::Close { .. } => {}
                    }
                }
            }
            for sight in &sights {
                let Some(reel) = &sight.given else { continue };
                let position = ((now - sight.start) * 30. + 1e-6) as usize;
                let at = if reel.piece == 0 { Some(position % reel.frames.len()) } else { position.checked_sub(reel.number as usize * reel.piece) };
                let shown = at.and_then(|at| reel.frames.get(at));
                let frames = sight.name.rsplit('=').next().and_then(|to| to.parse::<usize>().ok()).unwrap() + 1;
                assert_eq!(shown, Some(&(position % frames)), "tick {tick}: {} at position {position}, piece {} number {}", sight.name, reel.piece, reel.number);
            }
        }
        assert!(sights.iter().all(|sight| sight.given.is_some() && !sight.is_waiting), "a loop never played");
    }

    #[test]
    fn thirty_loops_keep_advancing_when_another_joins() {
        crowd(&[(0, 29), (45, 1)], 132);
    }

    #[test]
    fn a_panel_that_opens_over_playing_loops_leaves_them_advancing() {
        crowd(&[(0, 4), (45, 26)], 132);
    }

    #[test]
    fn a_panel_of_thirty_loops_plays_them_all() {
        crowd(&[(0, 30)], 132);
    }

    #[test]
    fn forty_large_loops_all_play_within_the_store() {
        crowd(&[(0, 40)], 512);
    }

    #[test]
    fn loops_that_join_whole_ones_fit_with_one_frame_each() {
        crowd_of(&[(0, 3, 30), (45, 25, 180)], 360);
    }

    fn drain(store: &mut FrameStore<()>, frames: usize) -> Vec<(u64, FrameKey, usize)> {
        let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
        asks.into_iter()
            .filter_map(|ask| match ask {
                FrameAsk::Open { key } => {
                    store.opened(&key, FrameInfo { width: 8, height: 8, frames, rate: 30, tintable: false });
                    None
                }
                FrameAsk::Frames { request, frame, count, .. } => Some((request, frame, count)),
                FrameAsk::Close { .. } => None,
            })
            .collect()
    }

    fn give(store: &mut FrameStore<()>, (request, frame, count): (u64, FrameKey, usize), padding: usize) {
        let row = frame.width as usize * 4 + padding;
        store.deliver_tight(request, row, &vec![0; row * frame.height as usize * count], |_, _| Some(()));
        assert!(store.bytes() <= STORE_BYTES, "{} bytes", store.bytes());
    }

    #[test]
    fn two_loops_as_large_as_the_store_never_ask_for_both_at_once() {
        let mut store: FrameStore<()> = FrameStore::default();
        let mut waits = false;
        for turn in 0..6 {
            store.clock_at(1. + f64::from(turn) / 30., true, false);
            let mut out = Vec::new();
            for element in [1, 2] {
                waits |= store.reel(0, element, &format!("frames:k{element}:loop"), 4096, 4096, true, 1024).is_held_back;
            }
            out.extend(drain(&mut store, 3));
            assert!(out.len() <= 1, "{} asks out", out.len());
            out.into_iter().for_each(|ask| give(&mut store, ask, 0));
        }
        assert!(waits);
        store.forget(0, 1);
        store.clock_at(2., true, false);
        assert!(!store.reel(0, 2, "frames:k2:loop", 4096, 4096, true, 1024).is_held_back);
        drain(&mut store, 3).into_iter().for_each(|ask| give(&mut store, ask, 0));
        assert!(!store.reel(0, 2, "frames:k2:loop", 4096, 4096, true, 1024).frames.is_empty());
    }

    #[test]
    fn padded_rows_are_counted_without_their_padding() {
        let mut store: FrameStore<()> = FrameStore::default();
        for _ in 0..3 {
            store.clock_at(1., true, false);
            store.reel(0, 1, "frames:a:loop", 4096, 4096, true, 1024);
            drain(&mut store, 1).into_iter().for_each(|ask| give(&mut store, ask, 64));
        }
        assert_eq!(store.bytes(), STORE_BYTES);
    }

    #[test]
    fn a_frame_larger_than_the_store_fails() {
        let mut store: FrameStore<()> = FrameStore::default();
        store.clock_at(1., true, false);
        assert_eq!(store.reel(0, 1, "frames:a:loop", 4097, 4096, true, 1024).events, [MediaEvent::Failed]);
        assert!(store.reel(0, 1, "frames:a:loop", 4097, 4096, true, 1024).events.is_empty());
        assert!(store.take_ask().is_none());
    }

    #[test]
    fn a_playback_that_has_ended_shows_the_frame_it_reports() {
        for (name, end) in [("frames:a:once:rate=15", 5), ("frames:a:once:rate=15:from=1:end=first", 1), ("frames:a:once:rate=15:from=1", 5)] {
            let mut store: FrameStore = FrameStore::default();
            run(&mut store, 1., name, 8, 6);
            store.clock_at(3., true, false);
            let done = store.reel(0, 1, name, 8, 8, true, 1024);
            assert_eq!((done.frames, done.events), (vec![end], vec![MediaEvent::Ended { frame: 5 }]), "{name}");
            let mut store: FrameStore = FrameStore::default();
            let mut shown = None;
            for tick in 0..90 {
                store.begin(0, 1. + f64::from(tick) / 30., true, false);
                shown = store.show(0, 1, name, 8, 8, true).index;
                store.end(0);
                while let Some(ask) = store.take_ask() {
                    match ask {
                        FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 8, height: 8, frames: 6, rate: 30, tintable: false }),
                        FrameAsk::Frames { request, count, .. } => {
                            store.deliver(request, 32, &vec![0; 256 * count]);
                        }
                        FrameAsk::Close { .. } => {}
                    }
                }
            }
            assert_eq!(shown, Some(end), "{name}");
        }
    }

    #[derive(Default)]
    struct Seen {
        frame: Option<usize>,
        events: Vec<String>,
    }

    fn served(store: &mut FrameStore<()>, info: impl Fn(&str) -> (usize, u32), asked: &mut HashMap<(String, u32, u32), usize>) -> bool {
        let mut fails = |key: &str, width: u32, height: u32| {
            let count = asked.entry((key.to_owned(), width, height)).or_default();
            *count += 1;
            key == "f" || (key == "g" && width > 0 || key == "h" && width == 0) && *count == 1
        };
        let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
        let answered = !asks.is_empty();
        for ask in asks {
            match ask {
                FrameAsk::Open { key } if key == "h" && fails(&key, 0, 0) => store.open_failed(&key),
                FrameAsk::Open { key } => {
                    let (frames, rate) = info(&key);
                    store.opened(&key, FrameInfo { width: 8, height: 8, frames, rate, tintable: false });
                }
                FrameAsk::Frames { request, frame, .. } if fails(&frame.key, frame.width, frame.height) => store.frames_failed(request),
                FrameAsk::Frames { request, frame, count, .. } => {
                    let row = frame.width as usize * 4;
                    store.deliver_tight(request, row, &vec![0; row * frame.height as usize * count], |_, _| Some(()));
                }
                FrameAsk::Close { .. } => {}
            }
        }
        answered
    }

    impl Seen {
        fn tell(&mut self, events: &[MediaEvent]) {
            for event in events {
                if matches!(event, MediaEvent::Loaded { .. } | MediaEvent::Ended { .. } | MediaEvent::Failed) {
                    self.events.push(format!("{event:?}"));
                }
            }
            self.events.sort();
            self.events.dedup();
        }
    }

    fn any_name(random: &mut Random) -> String {
        let mut name = format!("frames:{}:{}", ["a", "b", "c", "d", "e", "f", "g", "h"][random.below(8)], ["loop", "once", "once", "still"][random.below(4)]);
        if random.below(3) == 0 {
            name += &format!(":from={}", [0, 1, 3, 5, 700][random.below(5)]);
        }
        if random.below(3) == 0 {
            name += &format!(":to={}", [0, 1, 4, 5, 100, 1099][random.below(6)]);
        }
        if random.below(2) == 0 {
            name += &format!(":rate={}", 1 + random.below(60));
        }
        for (option, one_in) in [(":count=2", 5), (":count=3", 8), (":end=first", 5), (":end=last", 8), (":keep", 6), (":paused", 8)] {
            if random.below(one_in) == 0 {
                name += option;
            }
        }
        if random.below(4) == 0 {
            name += &format!(":play={}", random.below(4));
        }
        name
    }

    fn against_linux(seed: u64, ticks: usize) {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let sources: Vec<(usize, u32)> = (0..4).map(|_| ([1, 2, 6, 1100][random.below(4)], [1, 7, 24, 30, 60, 120][random.below(6)])).collect();
        let info = |key: &str| if ["f", "g", "h"].contains(&key) { (6, 30) } else { sources.get(usize::from(key.as_bytes()[0] - b'a')).copied().unwrap_or((0, 0)) };
        let mut linux: FrameStore<()> = FrameStore::default();
        let mut mac: FrameStore<()> = FrameStore::default();
        let mut name = any_name(&mut random);
        let mut now = 1.;
        let mut log = Vec::new();
        let (mut width, mut linux_asked, mut mac_asked) = (8, HashMap::new(), HashMap::new());
        for tick in 0..ticks {
            now += [0.0137137, 0.0341341, 0.1013013, 0.5029029, 7.0031031][random.below(5)];
            let (before, narrow) = (name.clone(), width);
            let is_forgotten = random.below(30) == 0;
            match random.below(20) {
                3 => width = 24 - width,
                0 => name = any_name(&mut random),
                1 => name = name.strip_suffix(":paused").map_or_else(|| format!("{name}:paused"), str::to_owned),
                2 => name = format!("{}:play={}", name.split(":play=").next().unwrap(), random.below(4)),
                _ => {}
            }
            let (mut old, mut new) = (Seen::default(), Seen::default());
            if name != before || width != narrow || is_forgotten {
                linux.begin(0, now - 1e-7, true, false);
                old.tell(&linux.show(0, 1, &before, narrow, 8, true).events);
                linux.end(0);
                mac.clock_at(now - 1e-7, true, false);
                new.tell(&mac.reel(0, 1, &before, narrow, 8, true, 1024).events);
            }
            if is_forgotten {
                linux.begin(0, now - 1e-7, true, false);
                linux.end(0);
                mac.forget(0, 1);
            }
            for _ in 0..2000 {
                linux.begin(0, now, true, false);
                let shown = linux.show(0, 1, &name, width, 8, true);
                linux.end(0);
                old.tell(&shown.events);
                old.frame = shown.index;
                if !served(&mut linux, info, &mut linux_asked) {
                    break;
                }
            }
            let mut is_on_an_edge = false;
            for _ in 0..2000 {
                mac.clock_at(now, true, false);
                let reel = mac.reel(0, 1, &name, width, 8, true, 1024);
                new.tell(&reel.events);
                new.frame = if reel.frames.is_empty() {
                    None
                } else if reel.seconds == 0. {
                    Some(reel.frames[0])
                } else {
                    let within = reel.elapsed % reel.seconds / reel.step;
                    let passes = reel.elapsed / reel.seconds;
                    is_on_an_edge = (within - within.round()).abs() < 1e-5 || (passes - passes.round()).abs() < 1e-6;
                    let position = position_at(reel.elapsed, reel.seconds, reel.step, reel.length);
                    let index = if reel.piece == 0 { position % reel.frames.len() } else { position - reel.number as usize * reel.piece };
                    reel.frames.get(index).copied()
                };
                if !served(&mut mac, info, &mut mac_asked) {
                    break;
                }
            }
            log.push(format!("{tick} {now:.4} {name} {:?}: show {:?} {:?}, reel {:?} {:?}", info(name.split(':').nth(1).unwrap()), old.frame, old.events, new.frame, new.events));
            let key = name.split(':').nth(1).unwrap();
            let is_there = !["f", "g", "h"].contains(&key) && info(key).0 > 0;
            assert!(
                (!is_there || is_on_an_edge || old.frame == new.frame) && old.events == new.events,
                "seed {seed}\n{}",
                log[log.len().saturating_sub(5)..].join("\n")
            );
        }
    }

    #[test]
    fn a_reel_shows_and_tells_what_the_linux_path_does() {
        let setting = |name: &str, default: u64| std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(default);
        let first = setting("REEL_SEED", 0);
        for seed in first..first + setting("REEL_SEEDS", 200) {
            against_linux(seed, setting("REEL_STEPS", 200) as usize);
        }
    }

    #[test]
    fn a_loop_nobody_showed_resumes_where_it_was() {
        for name in ["frames:b:loop", "frames:a:loop"] {
            let mut store: FrameStore = FrameStore::default();
            run(&mut store, 1., name, 8, 90);
            store.clock_at(2., true, false);
            store.reel(0, 1, name, 8, 8, true, 1024);
            if name == "frames:b:loop" {
                run(&mut store, 2., "frames:b:loop:paused", 8, 90);
            } else {
                store.forget(0, 1);
            }
            let (again, _) = run(&mut store, 4., name, 8, 90);
            assert!((again.elapsed - 1.).abs() < 1e-6, "{name}: {}", again.elapsed);
        }
    }

    #[test]
    fn a_batch_that_fails_after_the_loop_was_told_loaded_is_told_too() {
        let mut store: FrameStore<()> = FrameStore::default();
        let mut events = Vec::new();
        for (now, fails) in [(1., false), (1.05, true), (1.1, false), (1.15, false)] {
            store.clock_at(now, true, false);
            for _ in 0..100 {
                events.extend(store.reel(0, 1, "frames:a:loop", 8, 8, true, 2).events);
                let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
                if asks.is_empty() {
                    break;
                }
                for ask in asks {
                    match ask {
                        FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 8, height: 8, frames: 10, rate: 30, tintable: false }),
                        FrameAsk::Frames { request, .. } if fails => store.frames_failed(request),
                        FrameAsk::Frames { request, count, .. } => {
                            store.deliver_tight(request, 32, &vec![0; 256 * count], |_, _| Some(()));
                        }
                        FrameAsk::Close { .. } => {}
                    }
                }
            }
        }
        assert_eq!(events, [MediaEvent::Loaded { frames: 10 }, MediaEvent::Failed]);
    }

    fn resized(is_reel: bool, name: &str, sizes: &[(u32, usize)], broken: &[usize], opens: bool) -> Vec<Vec<MediaEvent>> {
        let mut store: FrameStore<()> = FrameStore::default();
        let (mut now, mut told) = (1., Vec::new());
        for (number, &(side, ticks)) in sizes.iter().enumerate() {
            let mut events = Vec::new();
            for _ in 0..ticks {
                now += 0.0341341;
                for _ in 0..200 {
                    if is_reel {
                        store.clock_at(now, true, false);
                        events.extend(store.reel(0, 1, name, side, side, true, 1024).events);
                    } else {
                        store.begin(0, now, true, false);
                        events.extend(store.show(0, 1, name, side, side, true).events);
                        store.end(0);
                    }
                    let asks: Vec<_> = std::iter::from_fn(|| store.take_ask()).collect();
                    if asks.is_empty() {
                        break;
                    }
                    for ask in asks {
                        match ask {
                            FrameAsk::Open { key } if opens => store.open_failed(&key),
                            FrameAsk::Open { key } => store.opened(&key, FrameInfo { width: 8, height: 8, frames: 10, rate: 30, tintable: false }),
                            FrameAsk::Frames { request, .. } if broken.contains(&number) => store.frames_failed(request),
                            FrameAsk::Frames { request, count, .. } => {
                                store.deliver_tight(request, side as usize * 4, &vec![0; (side * side * 4) as usize * count], |_, _| Some(()));
                            }
                            FrameAsk::Close { .. } => {}
                        }
                    }
                }
            }
            events.retain(|event| matches!(event, MediaEvent::Loaded { .. } | MediaEvent::Ended { .. } | MediaEvent::Failed));
            events.dedup();
            told.push(events);
        }
        told
    }

    const LOADED: MediaEvent = MediaEvent::Loaded { frames: 10 };
    const ENDED: MediaEvent = MediaEvent::Ended { frame: 9 };

    #[test]
    fn a_failure_at_one_size_does_not_silence_the_next_one() {
        for is_reel in [false, true] {
            let told = resized(is_reel, "frames:a:once", &[(8, 2), (16, 40)], &[0], false);
            assert_eq!(told, [vec![MediaEvent::Failed], vec![LOADED, ENDED]], "reel {is_reel}");
        }
    }

    #[test]
    fn a_later_failure_at_another_size_is_told_again() {
        for is_reel in [false, true] {
            let told = resized(is_reel, "frames:a:loop", &[(8, 2), (16, 20), (32, 2)], &[0, 2], false);
            assert_eq!(told, [vec![MediaEvent::Failed], vec![LOADED], vec![MediaEvent::Failed]], "reel {is_reel}");
        }
    }

    #[test]
    fn a_source_that_shows_nothing_at_three_sizes_says_failed_once() {
        for (is_reel, opens) in [(false, false), (false, true), (true, false), (true, true)] {
            let told = resized(is_reel, "frames:a:once", &[(8, 20), (16, 20), (32, 20)], &[0, 1, 2], opens);
            assert_eq!(told, [vec![MediaEvent::Failed], vec![], vec![]], "reel {is_reel}, opening {opens}");
        }
    }

    struct Failing {
        store: FrameStore<()>,
        now: f64,
        fail_at: usize,
        asked: usize,
        is_reel: bool,
        blank: HashSet<u64>,
    }

    impl Failing {
        fn tick(&mut self, shown: &[(u64, &str, bool)]) -> Vec<(u64, MediaEvent)> {
            self.now += 0.0341341;
            let mut events = Vec::new();
            for _ in 0..200 {
                if self.is_reel {
                    self.store.clock_at(self.now, true, false);
                    for &(element, name, is_shown) in shown {
                        events.extend(self.store.reel(0, element, name, 8, 8, is_shown, 2).events.into_iter().map(|event| (element, event)));
                    }
                } else {
                    self.store.begin(0, self.now, true, false);
                    for &(element, name, _) in shown.iter().filter(|one| one.2) {
                        let shown = self.store.show(0, element, name, 8, 8, true);
                        if shown.index.is_none() {
                            self.blank.insert(element);
                        } else {
                            self.blank.remove(&element);
                        }
                        events.extend(shown.events.into_iter().map(|event| (element, event)));
                    }
                    self.store.end(0);
                }
                let asks: Vec<_> = std::iter::from_fn(|| self.store.take_ask()).collect();
                if asks.is_empty() {
                    break;
                }
                for ask in asks {
                    let (is_broken, is_batch) = match &ask {
                        FrameAsk::Open { key } => (key == "a" && self.fail_at == self.asked, false),
                        FrameAsk::Frames { frame, .. } => (frame.key == "a" && self.fail_at == self.asked, true),
                        FrameAsk::Close { .. } => continue,
                    };
                    if matches!(&ask, FrameAsk::Open { key } if key == "a") || matches!(&ask, FrameAsk::Frames { frame, .. } if frame.key == "a") {
                        self.asked += 1;
                    }
                    match ask {
                        FrameAsk::Open { key } if is_broken => self.store.open_failed(&key),
                        FrameAsk::Open { key } => self.store.opened(&key, FrameInfo { width: 8, height: 8, frames: 10, rate: 30, tintable: false }),
                        FrameAsk::Frames { request, .. } if is_broken && is_batch => self.store.frames_failed(request),
                        FrameAsk::Frames { request, count, .. } => {
                            self.store.deliver_tight(request, 32, &vec![0; 256 * count], |_, _| Some(()));
                        }
                        FrameAsk::Close { .. } => {}
                    }
                }
            }
            events
        }
    }

    fn check(events: &[(u64, MediaEvent)], element: u64, failures: usize, what: &str) {
        let told: Vec<_> = events.iter().filter(|one| one.0 == element).map(|one| one.1).collect();
        let loaded = told.iter().filter(|event| matches!(event, MediaEvent::Loaded { .. })).count();
        let failed = told.iter().position(|event| *event == MediaEvent::Failed);
        assert!(loaded <= 1, "{what}: {told:?}");
        assert_eq!(told.iter().filter(|event| **event == MediaEvent::Failed).count(), failures, "{what}: {told:?}");
        assert!(failed.is_none_or(|at| !told[at..].iter().any(|event| matches!(event, MediaEvent::Loaded { .. } | MediaEvent::Ended { .. }))), "{what}: {told:?}");
    }

    #[test]
    fn a_failure_at_any_step_is_told_once() {
        for (is_reel, name, fail_at) in [false, true].into_iter().flat_map(|is_reel| {
            ["frames:a:loop", "frames:a:once", "frames:a:once:count=2"].into_iter().flat_map(move |name| (0..30).map(move |at| (is_reel, name, at)))
        }) {
            for pair in [false, true] {
                let what = format!("reel {is_reel} {name} fails at ask {fail_at}, two {pair}");
                let mut host = Failing { store: FrameStore::default(), now: 1., fail_at, asked: 0, is_reel, blank: HashSet::new() };
                let elements: &[u64] = if pair { &[1, 2] } else { &[1] };
                let on = |name: &'static str, is_shown: bool| elements.iter().map(|&element| (element, name, is_shown)).collect::<Vec<_>>();
                let mut events = Vec::new();
                (0..30).for_each(|_| events.extend(host.tick(&on(name, true))));
                let failures = usize::from(host.asked > fail_at);
                if is_reel {
                    (0..3).for_each(|_| events.extend(host.tick(&on(name, false))));
                    (0..6).for_each(|_| events.extend(host.tick(&on(name, true))));
                }
                elements.iter().for_each(|&element| check(&events, element, failures, &what));
                for &(element, event) in &events {
                    assert!(is_reel || !matches!(event, MediaEvent::Loaded { .. }) || !host.blank.contains(&element), "{what}: the picture went");
                }
                for name in ["frames:g:loop", name] {
                    host.fail_at = usize::MAX;
                    let after: Vec<_> = (0..30).flat_map(|_| host.tick(&on(name, true))).collect();
                    for &element in elements {
                        check(&after, element, 0, &format!("{what}, then {name}"));
                        let loaded = after.iter().filter(|one| one.0 == element && matches!(one.1, MediaEvent::Loaded { .. })).count();
                        assert_eq!(loaded, 1, "{what}, then {name}: {after:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn six_stickers_of_a_chat_all_play() {
        crowd(&[(0, 6)], 360);
    }

    #[test]
    fn end_and_show_keep_reel_budget_and_players_in_sync() {
        let mut store = FrameStore::default();
        let name = "frames:loop:loop:tint";
        let still_name = "frames:still:still";
        let key = FrameKey { key: "loop".to_owned(), width: 32, height: 32 };
        let frame_bytes = 32 * 32 * 4;

        store.begin(0, 1., true, false);
        store.show(0, 2, still_name, 32, 32, true);
        store.begin(0, 2., true, false);
        store.reel(0, 1, name, 32, 32, true, 1024);
        assert_eq!(store.budget.stills, frame_bytes);
        store.end(0);
        assert_eq!(store.budget.stills, frame_bytes);

        store.show(0, 2, still_name, 32, 32, true);
        store.forget(0, 2);
        assert_eq!(store.budget.stills, frame_bytes);
        store.forget(0, 1);
        assert_eq!(store.budget.stills, 0);

        store.begin(0, 3., true, false);
        store.reel(0, 3, still_name, 32, 32, true, 1024);
        assert_eq!(store.budget.stills, frame_bytes);
        store.begin(0, 4., true, false);
        store.end(0);
        assert_eq!(store.budget.stills, 0);

        store.begin(0, 5., true, false);
        run_as(&mut store, 4, 5., name, 32, 4);
        assert_eq!(store.budget.requested, 4 * frame_bytes as u64);
        assert_eq!(store.budget.whole, 4 * frame_bytes);
        assert_eq!(store.pictures[&key].players.len(), 1);
        store.begin(0, 6., true, false);
        store.end(0);
        assert_eq!(store.budget.requested, 0);
        assert_eq!(store.budget.whole, 0);
        assert_eq!(store.budget.windows, 0);
        assert_eq!(store.budget.streaming, 0);
        assert_eq!(store.budget.stills, 0);
        assert!(store.pictures.get(&key).is_none_or(|pictures| pictures.players.is_empty()));

        store.begin(0, 7., true, false);
        run_as(&mut store, 5, 7., name, 32, 4);
        assert_eq!(store.budget.requested, 4 * frame_bytes as u64);
        assert_eq!(store.pictures[&key].players.len(), 1);
        store.show(0, 5, still_name, 32, 32, true);
        assert_eq!(store.budget.requested, 0);
        assert_eq!(store.budget.whole, 0);
        assert_eq!(store.budget.windows, 0);
        assert_eq!(store.budget.streaming, 0);
        assert_eq!(store.budget.stills, 0);
        assert!(store.pictures.get(&key).is_none_or(|pictures| pictures.players.is_empty()));

        store.begin(0, 8., true, false);
        store.reel(0, 6, still_name, 32, 32, true, 1024);
        assert_eq!(store.budget.stills, frame_bytes);
        store.show(0, 6, still_name, 32, 32, true);
        assert_eq!(store.budget.stills, 0);
    }
}
