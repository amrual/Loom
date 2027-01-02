use super::{Kind, LayerId, Output, PRESETS, Property, Words, put};
use loom_animation_clock::{Completion, FiniteTrack, Timing};
use loom_motion::layer_motion::mirror::{Channel, Mirror};
use loom_motion::layer_motion::runs::{Playback, Run, Runs, Value};
use loom_motion::transforms::{Affine, Matrix};
use loom_motion::{Curve, CurveKind, KeyframeClock, KeyframeOptions, Point, Rect, Segments, Size, TimingCurve};

pub(super) const RUN: u64 = 1 << 63;
const NEW: u64 = u64::MAX;
const ALL: u64 = u64::MAX;
const UNATTENDED: u64 = u64::MAX - 1;
const COVER: u64 = u64::MAX - 2;
const WITH_COVERED: u64 = 0x80;
const POSE: u64 = 0x40;
const POSE_WIDTH: usize = 11;
const KIND: u32 = 56;
const KINDS: [u8; 11] = [0, 1, 2, 5, 7, 8, 6, 9, 10, 11, 12];
const MOST_KEYS: usize = 512;
const AUTOREVERSES: u64 = 1;
const MAY_USE_WINDOW: u64 = 1 << 1;
const IS_FLIPPED: u64 = 1 << 2;
const PROPERTIES: [&str; 22] = [
    "opacity", "cornerRadius", "borderWidth", "position", "bounds", "transform", "backgroundColor", "borderColor",
    "colors", "locations", "startPoint", "endPoint", "path", "fillColor", "strokeColor", "lineWidth", "miterLimit",
    "strokeStart", "strokeEnd", "contents", "transition", "arrival",
];
const MOVING: [&str; 3] = ["position", "bounds", "transform"];
const LARGEST: usize = 16;

const COMPLETES: u64 = 1;
const ADDITIVE: u64 = 1 << 1;
const STAYS: u64 = 1 << 2;
const REPEATS: u64 = 1 << 3;
const DISCRETE: u64 = 1 << 4;
const FILLS_BEFORE: u64 = 1 << 5;
const FILLS_AFTER: u64 = 1 << 6;
const IS_CURVE: u64 = 1 << 7;
const FROM_SHOWN: u64 = 1 << 8;
const HAS_MODEL: u64 = 1 << 9;
const IS_CENTERED: u64 = 1 << 10;

const IS_RUNNING: u64 = 1;
const IS_REPEATING: u64 = 1 << 1;
const MOVES: u64 = 1 << 2;
const SAME_POSE: u64 = 1 << 3;
const NO_REDRAW: u64 = 1 << 4;
const HAS_ARRIVAL: u64 = 1 << 5;

fn width(value: &Value) -> usize {
    match value {
        Value::Number(_) => 1,
        Value::Point(_) | Value::Size(_) => 2,
        Value::Rect(_) | Value::Color(_) => 4,
        Value::Transform(_) => 16,
        Value::Numbers(values) => values.len(),
        Value::Colors(values) => values.len() * 4,
    }
}

fn write_value(value: &Value, out: &mut Vec<u64>) {
    let mut add = |numbers: &[f64]| out.extend(numbers.iter().map(|number| number.to_bits()));
    match value {
        Value::Number(v) => add(&[*v]),
        Value::Point(v) => add(&[v.x, v.y]),
        Value::Size(v) => add(&[v.width, v.height]),
        Value::Rect(v) => add(&[v.origin.x, v.origin.y, v.size.width, v.size.height]),
        Value::Color(v) => add(v),
        Value::Transform(Matrix(v)) => add(v),
        Value::Numbers(v) => add(v),
        Value::Colors(v) => add(v.as_flattened()),
    }
}

impl Words<'_> {
    fn numbers<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut numbers = [0.0; N];
        for number in &mut numbers {
            *number = self.number()?;
        }
        Some(numbers)
    }

    fn list(&mut self) -> Option<Vec<f64>> {
        (0..self.count(1)?).map(|_| self.number()).collect()
    }

    fn name(&mut self) -> Option<String> {
        let length = usize::try_from(self.next()?).ok()?;
        let words = length.div_ceil(8);
        if words > self.0.len() {
            return None;
        }
        let mut bytes: Vec<u8> = (0..words).filter_map(|_| self.next()).flat_map(u64::to_le_bytes).collect();
        bytes.truncate(length);
        String::from_utf8(bytes).ok()
    }

    fn value(&mut self) -> Option<Value> {
        Some(match self.next()? {
            0 => Value::Number(self.number()?),
            1 => self.numbers().map(|[x, y]| Value::Point(Point { x, y }))?,
            2 => self.numbers().map(|[width, height]| Value::Size(Size { width, height }))?,
            3 => self.numbers().map(|[x, y, width, height]| Value::Rect(Rect::new(x, y, width, height)))?,
            4 => Value::Color(self.numbers()?),
            5 => Value::Transform(Matrix(self.numbers()?)),
            6 => Value::Numbers(self.list()?),
            7 => Value::Colors((0..self.count(4)?).map(|_| self.numbers()).collect::<Option<_>>()?),
            _ => return None,
        })
    }

    fn options(&mut self) -> Option<KeyframeOptions> {
        let times = Some(self.list()?);
        let curves = (0..self.count(4)?).map(|_| self.numbers().map(loom_motion::Timing::Bezier)).collect::<Option<_>>()?;
        Some(KeyframeOptions { times, curves, ..KeyframeOptions::default() })
    }

    fn curve(&mut self) -> Option<Curve> {
        let (timing, is_finite) = self.timing_parts()?;
        let kind = match timing.kind {
            Kind::Timing(preset) => {
                use loom_motion::Preset::{Default, EaseIn, EaseInOut, EaseOut, Linear};
                let at = PRESETS.iter().position(|known| *known == preset)?;
                CurveKind::Preset([Linear, EaseIn, EaseOut, EaseInOut, Default][at])
            }
            Kind::Bezier(a, b, c, d) => CurveKind::Bezier([a, b, c, d]),
            Kind::Spring { mass, stiffness, damping, spring_duration } => {
                CurveKind::Spring { mass, stiffness, damping, spring_duration }
            }
        };
        Some(Curve::new(kind, if is_finite { timing.duration } else { f64::NAN }, timing.delay))
    }
}

fn finite(curve: Curve, start: f64, duration: f64, axis: u8, from: f64, to: f64) -> Option<FiniteTrack> {
    use loom_motion::Preset;
    let kind = match curve.kind {
        CurveKind::Preset(preset) => Kind::Timing(PRESETS[match preset {
            Preset::Linear => 0,
            Preset::EaseIn => 1,
            Preset::EaseOut => 2,
            Preset::EaseInOut => 3,
            Preset::Default => 4,
        }]),
        CurveKind::Bezier([a, b, c, d]) => Kind::Bezier(a, b, c, d),
        CurveKind::Spring { mass, stiffness, damping, spring_duration } => {
            Kind::Spring { mass, stiffness, damping, spring_duration }
        }
    };
    let property = *super::PROPERTIES.get(axis as usize)?;
    FiniteTrack::between(property, from, to, start, Timing::new(kind, duration, 0.0))
}

pub(super) struct Frames {
    key: u64,
    mirror: Mirror,
    pose: [f64; POSE_WIDTH],
    is_over: bool,
    is_flipped: bool,
    end: Option<f64>,
    tracks: Vec<(u8, FiniteTrack)>,
    held: [Option<f64>; 13],
}

fn axis(kind: u8) -> u8 {
    if kind == 1 || kind == 2 { kind } else { 0 }
}

impl Frames {
    fn insets(&self, pose: &[f64; POSE_WIDTH]) -> [f64; 4] {
        let Size { width, height } = self.mirror.size;
        let (top, bottom) = (pose[7], height - (pose[7] + pose[9]));
        let (top, bottom) = if self.is_flipped { (bottom, top) } else { (top, bottom) };
        [pose[6], top, width - (pose[6] + pose[8]), bottom]
    }

    fn windows(&self, start: f64, duration: f64) -> Option<Vec<(u8, FiniteTrack)>> {
        let channels = &self.mirror.channels;
        let keys = channels.iter().flatten().next()?.segments.keys();
        let is_plain = |channel: &Channel| {
            let segments = &channel.segments;
            segments.keys() == keys && segments.covers_all() && channel.values.iter().all(|value| value.is_finite())
                && (0..keys.len()).all(|index| segments.curve(index).is_none())
        };
        if !(2..=MOST_KEYS).contains(&keys.len()) || channels[10].is_some() || !channels.iter().flatten().all(is_plain) {
            return None;
        }
        let poses: Vec<_> = keys.iter().map(|key| self.mirror.at(*key)).collect();
        let is_even = poses.iter().all(|pose| pose[2] == pose[3]);
        let is_masked = channels[6..].iter().any(Option::is_some);
        let timing = Timing::new(Kind::Timing(PRESETS[0]), duration, 0.0);
        let mut tracks = Vec::new();
        for kind in KINDS {
            let (is_drawn, rest) = match kind {
                2 => (channels[4].is_some(), None),
                6 => (channels[5].is_some(), None),
                5 => (is_even, Some(1.0)),
                7 | 8 => (!is_even, Some(1.0)),
                9.. => (is_masked, Some(0.0)),
                _ => (true, Some(0.0)),
            };
            if !is_drawn {
                continue;
            }
            let value = |pose: &[f64; POSE_WIDTH]| match kind {
                2 => pose[4],
                5 | 7 => pose[2],
                6 => pose[5],
                8 => pose[3],
                9.. => self.insets(pose)[usize::from(kind) - 9],
                _ => pose[usize::from(kind)],
            };
            let values: Vec<f64> = poses.iter().map(value).collect();
            if values.iter().any(|value| *value != values[0]) {
                let property = super::PROPERTIES[usize::from(axis(kind))];
                tracks.push((kind, FiniteTrack::through(property, keys, &values, start, timing)?));
            } else if rest.is_some_and(|rest| values[0] != rest) {
                return None;
            }
        }
        Some(tracks)
    }

    fn advance(&mut self, now: f64) {
        (self.pose, self.is_over) = self.mirror.sample(now);
        if self.is_over {
            return;
        }
        for (kind, parts) in [(0, 0..1), (1, 1..2), (2, 4..5), (5, 2..4), (6, 5..6), (7, 2..3), (8, 3..4)] {
            if let Some(held) = self.held[kind] {
                self.pose[parts].fill(held);
            }
        }
        if self.held[9..].iter().any(Option::is_some) {
            let mut insets = self.insets(&self.pose);
            for (inset, held) in insets.iter_mut().zip(&self.held[9..]) {
                *inset = held.unwrap_or(*inset);
            }
            let [left, top, right, bottom] = insets;
            let Size { width, height } = self.mirror.size;
            let y = if self.is_flipped { bottom } else { top };
            self.pose[6..10].copy_from_slice(&[left, y, (width - left - right).max(0.0), (height - top - bottom).max(0.0)]);
        }
    }

    fn holds(&self, word: u64) -> bool {
        word & !(0x7f << KIND) == self.key
    }

    fn moves(&self) -> bool {
        self.mirror.channels.iter().enumerate().any(|(index, channel)| index != 4 && channel.is_some())
    }
}

#[derive(Default)]
struct Player {
    runs: Runs<u64>,
    frames: Option<Frames>,
    transform: Option<Matrix>,
    moment: f64,
    shown: Vec<u64>,
    rests: bool,
}

impl Player {
    fn room(&self) -> usize {
        let frames = self.frames.as_ref().map_or(0, |frames| 5 + POSE_WIDTH + 2 * frames.tracks.len());
        4 + frames + self.runs.entries().map(|(_, run, _)| room(run.values())).sum::<usize>()
    }

    fn plays_frames(&self) -> bool {
        self.frames.as_ref().is_some_and(|frames| !frames.is_over)
    }

    fn is_empty(&self) -> bool {
        self.runs.is_empty() && !self.plays_frames()
    }

    fn advance(&mut self, now: f64, ends: &mut Vec<(u64, bool)>) {
        self.moment = self.moment.max(now);
        self.runs.advance(self.moment, ends);
        let Some(frames) = self.frames.as_mut().filter(|frames| !frames.is_over) else { return };
        frames.advance(self.moment);
        if frames.is_over {
            ends.push((frames.key, true));
        }
    }

    fn remove_all(&mut self, ends: &mut Vec<(u64, bool)>) {
        self.runs.remove_all(ends);
        if let Some(frames) = self.frames.as_mut().filter(|frames| !frames.is_over) {
            frames.is_over = true;
            ends.push((frames.key, false));
        }
    }

    fn moves(&self) -> bool {
        self.plays_frames()
            || self.runs.entries().any(|(_, run, _)| run.playback.is_running(self.moment, run.values().len()))
    }

    fn tracks(&self) -> Vec<(u64, u8)> {
        let mut tracks = Vec::new();
        for (key, run, covered) in self.runs.entries() {
            let Some((_, channels)) = run.window(self.moment).filter(|_| !covered) else { return Vec::new() };
            tracks.extend(channels.into_iter().flatten().map(|channel| (key, channel.kind)));
        }
        if let Some(frames) = self.frames.as_ref().filter(|frames| !frames.is_over) {
            tracks.extend(frames.tracks.iter().map(|(kind, _)| (frames.key | u64::from(*kind) << KIND, *kind)));
        }
        tracks
    }

    fn write(&mut self, place: u64, always: bool) -> bool {
        let now = self.moment;
        let (mut flags, mut ids, mut parts, mut count) = (0, 0, Vec::new(), 0);
        let mut block = vec![place, 0];
        let mut arrival = None;
        block.push(self.runs.next_event(now).unwrap_or(f64::NAN).to_bits());
        let end = self.runs.transition_end().into_iter().chain(self.frames.as_ref().and_then(|frames| frames.end));
        block.push(end.reduce(f64::max).unwrap_or(f64::NAN).to_bits());
        if let Some(frames) = &self.frames {
            if !frames.is_over {
                block.push(frames.key);
                (flags, ids) = (IS_RUNNING | if frames.moves() { MOVES } else { 0 }, 1);
            }
            parts.extend([POSE | (POSE_WIDTH as u64) << 8, frames.key]);
            parts.extend(frames.pose.map(f64::to_bits));
            count = 1;
        }
        let mut seen: Vec<&str> = Vec::new();
        for (key, run, _) in self.runs.entries() {
            block.push(key);
            ids += 1;
            let property = run.path().0;
            if run.playback.is_running(now, run.values().len()) {
                flags |= if run.playback.repeats { IS_REPEATING } else { IS_RUNNING };
                flags |= if MOVING.contains(&property) { MOVES } else { 0 };
            }
            let Some(index) = PROPERTIES.iter().position(|name| *name == property) else { continue };
            if seen.contains(&property) {
                continue;
            }
            seen.push(property);
            let model = (property == "transform").then(|| Value::Transform(self.transform.unwrap_or(Matrix::IDENTITY)));
            let covers = index < 2 && self.runs.entries().any(|(_, run, covered)| covered && run.path().0 == property);
            for uncovered in [true, false] {
                if !uncovered && !covers {
                    continue;
                }
                let Some(shown) = self.runs.shown(property, now, model.as_ref(), uncovered) else { continue };
                let id = index as u64 | if uncovered { 0 } else { WITH_COVERED };
                if property == "arrival" && let Value::Number(progress) = shown.value {
                    let begin = if key == shown.key {
                        run.playback.begin
                    } else {
                        let Some((_, visible, _)) = self.runs.entries().find(|(id, _, _)| *id == shown.key) else { continue };
                        visible.playback.begin
                    };
                    arrival = Some([id | 2 << 8, shown.key, begin.to_bits(), progress.to_bits()]);
                    flags |= HAS_ARRIVAL;
                    count += 1;
                    continue;
                }
                parts.extend([id | (width(&shown.value) as u64) << 8 | u64::from(shown.over_model) << 32, shown.key]);
                write_value(&shown.value, &mut parts);
                count += 1;
            }
        }
        let tracks = self.tracks();
        block[1] = ids | count << 16 | (tracks.len() as u64) << 32 | flags << 48;
        for (key, kind) in tracks {
            block.extend([key, u64::from(kind)]);
        }
        if let Some(fade) = arrival {
            block.extend(fade);
        }
        let (previous, pixels) = if self.shown.is_empty() {
            (&[][..], &[][..])
        } else {
            self.shown[1] &= !((SAME_POSE | NO_REDRAW) << 48);
            let sizes = self.shown[1];
            let tracks_end = 4 + (sizes & 0xffff) as usize + 2 * ((sizes >> 32) & 0xffff) as usize;
            self.shown.split_at(tracks_end + if sizes >> 48 & HAS_ARRIVAL != 0 { 4 } else { 0 })
        };
        if pixels == parts {
            if !always && previous == block {
                return false;
            }
            block[1] |= SAME_POSE << 48;
            let had_arrival = previous.get(1).is_some_and(|sizes| sizes >> 48 & HAS_ARRIVAL != 0);
            if had_arrival == arrival.is_some() && (!had_arrival || previous[previous.len() - 2..] == block[block.len() - 2..]) {
                block[1] |= NO_REDRAW << 48;
            }
        }
        block.extend(parts);
        self.shown = block;
        true
    }
}

fn room(values: &[Value]) -> usize {
    11 + 2 * values.iter().map(width).max().unwrap_or(0).max(LARGEST)
}

struct Slot {
    generation: u32,
    player: Option<Player>,
}

#[derive(Default)]
pub(super) struct Players {
    slots: Vec<Slot>,
    changed: Vec<usize>,
    ends: Vec<(u64, bool)>,
}

pub(super) enum Order {
    Play { now: f64, place: u64, replaced: u64, key: u64, run: Box<Run>, flags: u64, model: Option<Value> },
    Stop { now: f64, place: u64, key: u64 },
    Turn { place: u64, transform: Matrix },
    Frames { now: f64, frames: Box<Frames> },
}

impl Order {
    pub(super) fn read(operation: u64, words: &mut Words) -> Option<Self> {
        match operation {
            super::PLAY => Self::play(words),
            super::STOP => Some(Self::Stop { now: words.number()?, place: words.next()?, key: words.next()? }),
            super::FRAMES => Self::frames(words),
            _ => Some(Self::Turn { place: words.next()?, transform: Matrix::affine(Affine(words.numbers()?)) }),
        }
    }

    fn frames(words: &mut Words) -> Option<Self> {
        let (now, key) = (words.number()?, words.next()?);
        let [start, duration, offset, repeat_count, end, opacity, width, height] = words.numbers()?;
        let (repeat_count, flags) = (repeat_count as f32, words.next()?);
        let autoreverse = flags & AUTOREVERSES != 0;
        let duration = duration.max(0.001);
        let options = KeyframeOptions { duration, offset, repeat_count, autoreverse, ..words.options()? };
        let mut input = [const { None }; 13];
        for track in &mut input {
            let timing = match words.next()? {
                0 => continue,
                value @ (1 | 2) => value,
                _ => return None,
            };
            let values = words.list()?;
            let own = if timing == 2 { Some(loom_motion::Timing::Bezier(words.numbers()?)) } else { None };
            *track = Some((values, own));
        }
        let rotates = input[12].is_some();
        let clock = KeyframeClock::starting(&options, start);
        let channels = Mirror::channels(input, options);
        let mirror = Mirror { clock, end, opacity, size: Size { width, height }, channels };
        let (pose, _) = mirror.sample(now);
        let plays_once = repeat_count == 0.0 && !autoreverse;
        let mut frames = Box::new(Frames {
            key,
            mirror,
            pose,
            is_over: false,
            is_flipped: flags & IS_FLIPPED != 0,
            end: plays_once.then_some(start - offset + duration),
            tracks: Vec::new(),
            held: [None; 13],
        });
        if flags & MAY_USE_WINDOW != 0 && !rotates && plays_once && start == now && offset == 0.0 {
            frames.tracks = frames.windows(start, duration).unwrap_or_default();
        }
        Some(Self::Frames { now, frames })
    }

    fn play(words: &mut Words) -> Option<Self> {
        let (now, place, replaced, key) = (words.number()?, words.next()?, words.next()?, words.next()?);
        let (flags, path) = (words.next()?, words.name()?);
        let has = |flag| flags & flag != 0;
        let model = if has(HAS_MODEL) { Some(words.value()?) } else { None };
        let mut values = (0..words.count(2)?).map(|_| words.value()).collect::<Option<Vec<_>>>()?;
        let mut run = if has(IS_CURVE) {
            let to = values.pop()?;
            let from = values.pop().unwrap_or_else(|| to.clone());
            let curve = words.curve()?;
            let mut run = Run::curve(&path, from, to, curve, now);
            run.follows_window = has(IS_CENTERED) && curve.delay == 0.0;
            run
        } else {
            let [begin, duration, offset] = words.numbers()?;
            let segments = Segments::new(values.len(), &words.options()?, None);
            let whole = if words.next()? == 1 { Some(TimingCurve::new(words.numbers()?)) } else { None };
            let playback = Playback { offset, fills_before: has(FILLS_BEFORE), ..Playback::new(begin, duration) };
            Run::keyframes(&path, values, playback, segments, whole)
        };
        (run.playback.repeats, run.playback.discrete) = (has(REPEATS), has(DISCRETE));
        (run.playback.fills_after, run.removes, run.additive) = (has(FILLS_AFTER), !has(STAYS), has(ADDITIVE));
        run.completion = has(COMPLETES).then_some(key);
        Some(Self::Play { now, place, replaced, key, run: Box::new(run), flags, model })
    }

    fn room(&self) -> usize {
        match self {
            Self::Play { run, .. } => 4 + room(run.values()),
            Self::Frames { frames, .. } => 9 + POSE_WIDTH + 2 * frames.tracks.len(),
            _ => 0,
        }
    }
}

impl Players {
    fn live(&self) -> impl Iterator<Item = &Player> {
        self.slots.iter().filter_map(|slot| slot.player.as_ref())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.live().next().is_none()
    }

    pub(super) fn room(&self, order: Option<&Order>) -> usize {
        let held: usize = self.live().map(Player::room).sum::<usize>() + order.map_or(0, Order::room);
        if held == 0 { 0 } else { 2 + held }
    }

    pub(super) fn running(&self) -> usize {
        self.live().map(|player| player.tracks().len()).sum()
    }

    fn find(&mut self, place: u64) -> Option<(usize, &mut Player)> {
        let index = place as u32 as usize;
        let slot = self.slots.get_mut(index)?;
        if slot.generation != (place >> 32) as u32 {
            return None;
        }
        Some((index, slot.player.as_mut()?))
    }

    fn open(&mut self) -> usize {
        let player = Some(Player::default());
        if let Some(index) = self.slots.iter().position(|slot| slot.player.is_none()) {
            self.slots[index].player = player;
            return index;
        }
        self.slots.push(Slot { generation: 0, player });
        self.slots.len() - 1
    }

    pub(super) fn take(&mut self, order: Order, out: &mut Output) -> Option<u64> {
        let mut ends = std::mem::take(&mut self.ends);
        let index = match order {
            Order::Play { now, place, replaced, key, mut run, flags, model } => {
                let index = if place == NEW { self.open() } else { self.find(place)?.0 };
                let player = self.slots[index].player.as_mut()?;
                let property = run.path().0.to_owned();
                if let Some(model) = &model && flags & FROM_SHOWN != 0 {
                    let shown = player.runs.value(&property, player.moment, model, false);
                    if let Some(from) = shown.as_ref().unwrap_or(model).value(run.path().1) {
                        run.starts(from);
                    }
                }
                if let ("transform", Some(Value::Transform(model))) = (property.as_str(), model) {
                    player.transform = Some(model);
                }
                player.moment = player.moment.max(now);
                player.runs.remove(replaced, &mut ends);
                player.runs.add(key, *run, player.moment, &mut ends);
                index
            }
            Order::Stop { now, place, key } => {
                let (index, player) = self.find(place)?;
                match key {
                    ALL => player.remove_all(&mut ends),
                    UNATTENDED => {
                        for key in player.runs.unattended_keys().collect::<Vec<_>>() {
                            player.runs.remove(key, &mut ends);
                        }
                    }
                    COVER => player.runs.cover(),
                    _ => player.runs.remove(key, &mut ends),
                }
                player.advance(now, &mut ends);
                index
            }
            Order::Turn { place, transform } => {
                let (index, player) = self.find(place)?;
                player.transform = Some(transform);
                index
            }
            Order::Frames { now, frames } => {
                let index = self.open();
                let player = self.slots[index].player.as_mut()?;
                player.moment = player.moment.max(now);
                player.frames = Some(*frames);
                index
            }
        };
        let place = index as u64 | u64::from(self.slots[index].generation) << 32;
        self.report(index, true);
        self.finish(ends, out);
        Some(place)
    }

    pub(super) fn advance(&mut self, now: f64, out: &mut Output) {
        let mut ends = std::mem::take(&mut self.ends);
        for index in 0..self.slots.len() {
            let Some(player) = self.slots[index].player.as_mut().filter(|player| !player.rests) else { continue };
            player.advance(now, &mut ends);
            self.report(index, false);
        }
        self.finish(ends, out);
    }

    fn report(&mut self, index: usize, always: bool) {
        let slot = &mut self.slots[index];
        let place = index as u64 | u64::from(slot.generation) << 32;
        let Some(player) = &mut slot.player else { return };
        player.rests = !player.moves() && player.runs.next_event(player.moment).is_none();
        if player.write(place, always) {
            self.changed.push(index);
        }
    }

    fn finish(&mut self, mut ends: Vec<(u64, bool)>, out: &mut Output) {
        out.completions.extend(ends.drain(..).map(|(token, finished)| Completion { token, finished }));
        self.ends = ends;
    }

    pub(super) fn write(&mut self, mut at: usize, output: &mut [u8]) {
        if self.is_empty() {
            return;
        }
        put(output, at, self.changed.len() as u64);
        let mut next = f64::INFINITY;
        for player in self.live() {
            next = next.min(if player.moves() { f64::NEG_INFINITY } else { player.runs.next_event(player.moment).unwrap_or(next) });
        }
        put(output, at + 1, next.to_bits());
        at += 2;
        for index in self.changed.drain(..) {
            let slot = &mut self.slots[index];
            let Some(player) = &slot.player else { continue };
            for word in &player.shown {
                put(output, at, *word);
                at += 1;
            }
            if player.is_empty() {
                slot.player = None;
                slot.generation = slot.generation.wrapping_add(1);
            }
        }
    }

    fn player(&self, key: u64) -> Option<(&Player, &Run)> {
        self.live().find_map(|player| {
            player.runs.entries().find(|(known, _, _)| *known == key).map(|(_, run, _)| (player, run))
        })
    }

    pub(super) fn track(&self, key: u64, axis: u8) -> Option<FiniteTrack> {
        let Some((player, run)) = self.player(key) else {
            let frames = self.live().find_map(|player| player.frames.as_ref().filter(|frames| !frames.is_over && frames.holds(key)))?;
            let (_, track) = frames.tracks.iter().find(|(kind, _)| u64::from(*kind) == key >> KIND & 0x7f)?;
            return (self::axis((key >> KIND & 0x7f) as u8) == axis).then(|| track.clone());
        };
        let (curve, channels) = run.window(player.moment)?;
        let channel = channels.into_iter().flatten().find(|channel| channel.axis == axis)?;
        finite(curve, run.playback.begin, run.playback.duration, axis, channel.from, channel.to)
    }

    pub(super) fn hold(&mut self, layer: LayerId, property: Property, value: f64) {
        let key = super::layer_word(layer);
        for player in self.slots.iter_mut().filter_map(|slot| slot.player.as_mut()) {
            if let Some(run) = player.runs.run_mut(key) {
                run.held[usize::from(property == Property::PositionY)] = Some(value);
            }
            if let Some(frames) = player.frames.as_mut().filter(|frames| frames.holds(key))
                && let Some(held) = frames.held.get_mut((key >> KIND & 0x7f) as usize)
            {
                *held = Some(value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: [f64; 6] = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    struct Clock(u64);

    struct Block {
        place: u64,
        ids: Vec<u64>,
        flags: u64,
        next: f64,
        end: f64,
        tracks: Vec<(u64, u64)>,
        parts: Vec<(u64, u64, u64, Vec<f64>)>,
    }

    struct Reply {
        place: u64,
        ends: Vec<(u64, u64)>,
        next: f64,
        blocks: Vec<Block>,
    }

    fn bits(numbers: &[f64]) -> impl Iterator<Item = u64> {
        numbers.iter().map(|number| number.to_bits())
    }

    impl Clock {
        fn send(&mut self, input: &[u64], length: usize) -> Option<Vec<u64>> {
            let input: Vec<u8> = input.iter().flat_map(|word| word.to_le_bytes()).collect();
            let mut output = vec![0; length * 8];
            let answer = super::super::step(self.0, &input, &mut output);
            if answer.state != crate::DONE {
                return None;
            }
            if self.0 == 0 {
                self.0 = answer.id;
            }
            Some(output.as_chunks().0.iter().map(|word| u64::from_le_bytes(*word)).collect())
        }

        fn ask(&mut self, input: &[u64]) -> Reply {
            let words = self.send(input, 400).unwrap();
            let count = words[2] as usize;
            let ends = (0..count).map(|i| (words[3 + 2 * i], words[4 + 2 * i])).collect();
            let mut at = 3 + 2 * count;
            let (blocks, next) = (words[at], f64::from_bits(words[at + 1]));
            at += 2;
            let mut take = || {
                at += 1;
                words[at - 1]
            };
            let blocks = (0..blocks)
                .map(|_| {
                    let (place, sizes) = (take(), take());
                    let (next, end) = (f64::from_bits(take()), f64::from_bits(take()));
                    let ids = (0..sizes & 0xffff).map(|_| take()).collect();
                    let tracks = (0..sizes >> 32 & 0xffff).map(|_| (take(), take())).collect();
                    let parts = (0..sizes >> 16 & 0xffff)
                        .map(|_| {
                            let (head, key) = (take(), take());
                            let numbers = (0..head >> 8 & 0xff_ffff).map(|_| f64::from_bits(take())).collect();
                            (head & 0xff, head >> 32, key, numbers)
                        })
                        .collect();
                    Block { place, ids, flags: sizes >> 48, next, end, tracks, parts }
                })
                .collect();
            Reply { place: words[1], ends, next, blocks }
        }

        fn tick(&mut self, now: f64) -> Reply {
            self.ask(&[super::super::COMMIT, now.to_bits(), 0])
        }
    }

    impl Drop for Clock {
        fn drop(&mut self) {
            crate::free(self.0);
        }
    }

    fn head(now: f64, place: u64, replaced: u64, key: u64, flags: u64, path: &str) -> Vec<u64> {
        let mut words = vec![super::super::PLAY, now.to_bits(), place, replaced, RUN | key, flags, path.len() as u64];
        words.extend(path.as_bytes().chunks(8).map(|part| {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            u64::from_le_bytes(word)
        }));
        words
    }

    fn fade(now: f64, place: u64, replaced: u64, key: u64, flags: u64, from: f64, to: f64) -> Vec<u64> {
        let mut words = head(now, place, replaced, key, flags | IS_CURVE, "opacity");
        words.extend([2, 0, from.to_bits(), 0, to.to_bits(), 1 << 8]);
        words.extend(bits(&LINEAR));
        words
    }

    fn slide(now: f64, place: u64, key: u64, from: [f64; 2]) -> Vec<u64> {
        let mut words = head(now, place, 0, key, IS_CURVE | ADDITIVE | IS_CENTERED, "position");
        words.extend([2, 1]);
        words.extend(bits(&from));
        words.extend([1, 0, 0, 1 << 8]);
        words.extend(bits(&LINEAR));
        words
    }

    #[test]
    fn one_answer_carries_every_layer_that_changed() {
        let mut clock = Clock(0);
        let first = clock.ask(&fade(1.0, NEW, 0, 1, COMPLETES, 0.0, 1.0));
        let second = clock.ask(&slide(1.0, NEW, 2, [40.0, 0.0]));
        assert_ne!(first.place, second.place);
        assert_eq!(second.blocks.len(), 1);
        let half = clock.tick(1.5);
        assert_eq!(half.next, f64::NEG_INFINITY);
        assert_eq!(half.blocks.iter().map(|block| block.place).collect::<Vec<_>>(), [first.place, second.place]);
        assert_eq!(half.blocks[0].parts, [(0, 0, RUN | 1, vec![0.5])]);
        assert_eq!(half.blocks[1].parts, [(3, u64::from(u32::MAX), RUN | 2, vec![20.0, 0.0])]);
        assert_eq!([half.blocks[0].flags, half.blocks[1].flags], [IS_RUNNING, IS_RUNNING | MOVES]);
        assert_eq!([half.blocks[0].next, half.blocks[0].end], [2.0, 2.0]);
        assert!(half.ends.is_empty());
        let last = clock.tick(2.0);
        assert_eq!(last.ends, [(RUN | 1, 1)]);
        assert!(last.blocks.iter().all(|block| block.ids.is_empty() && block.parts.is_empty()));
        assert!(clock.send(&[super::super::STOP, 0, first.place, ALL], 400).is_none(), "a place ends with its runs");
        let again = clock.ask(&fade(3.0, NEW, 0, 3, 0, 0.0, 1.0));
        assert_eq!(again.place as u32, first.place as u32);
        assert_ne!(again.place, first.place);
    }

    #[test]
    fn an_arrival_redraws_without_changing_the_layer_pixels() {
        let mut clock = Clock(0);
        let held = clock.ask(&fade(0.0, NEW, 0, 1, STAYS | FILLS_AFTER, 0.0, 0.5));
        clock.tick(1.0);
        let mut arrival = head(2.0, held.place, 0, 2, 0, "arrival");
        arrival.extend([2, 0, 0, 0, 1f64.to_bits()]);
        arrival.extend(bits(&[2.0, 1.0, 0.0]));
        arrival.extend([0, 1]);
        arrival.extend(bits(&[0.0, 0.0, 1.0, 1.0]));
        arrival.push(0);
        let started = clock.ask(&arrival);
        assert_eq!(started.blocks[0].flags, IS_RUNNING | HAS_ARRIVAL | SAME_POSE);
        let half = clock.tick(2.5);
        assert_eq!(half.blocks[0].flags, IS_RUNNING | HAS_ARRIVAL | SAME_POSE);
        assert_eq!(half.blocks[0].parts[0], (21, 0, RUN | 2, vec![2., 0.5]));
        assert_eq!(half.blocks[0].parts[1], (0, 0, RUN | 1, vec![0.5]));
        assert!(clock.tick(2.5).blocks.is_empty());
        let stop = |time: f64, key| [super::super::STOP, time.to_bits(), held.place, key];
        assert_eq!(clock.ask(&stop(2.5, 0)).blocks[0].flags, IS_RUNNING | HAS_ARRIVAL | SAME_POSE | NO_REDRAW);
        assert_eq!(clock.tick(3.0).blocks[0].flags, SAME_POSE);
        assert_eq!(clock.ask(&stop(3.0, ALL)).blocks[0].flags, 0);
    }

    #[test]
    fn a_still_layer_is_not_answered_and_needs_no_step() {
        let mut clock = Clock(0);
        let held = clock.ask(&fade(0.0, NEW, 0, 1, STAYS | FILLS_AFTER, 0.0, 0.5));
        let end = clock.tick(1.0);
        assert_eq!((end.blocks[0].parts.clone(), end.blocks[0].flags), (vec![(0, 0, RUN | 1, vec![0.5])], 0));
        assert_eq!(end.next, f64::INFINITY);
        assert!(clock.tick(2.0).blocks.is_empty());
        let mut late = head(2.0, held.place, RUN | 1, 2, IS_CURVE, "opacity");
        late.extend([2, 0, 0, 0, 1f64.to_bits(), 1 << 8]);
        late.extend(bits(&[0.0, 0.0, 0.0, 0.0, 1.0, 5.0]));
        let late = clock.ask(&late);
        assert_eq!((late.next, late.blocks[0].next, late.blocks[0].ids.clone()), (7.0, 7.0, vec![RUN | 2]));
        assert!(clock.tick(6.0).blocks.is_empty());
        assert_eq!(clock.tick(7.5).blocks[0].parts[0].3, [0.5]);
    }

    #[test]
    fn a_replaced_run_ends_unfinished_and_the_next_starts_from_what_is_shown() {
        let mut clock = Clock(0);
        let grow = |clock: &mut Clock, now: f64, place, replaced, key, to: f64, flags| {
            let mut words = head(now, place, replaced, key, IS_CURVE | HAS_MODEL | COMPLETES | flags, "transform.scale");
            words.push(5);
            words.extend(bits(Matrix::IDENTITY.0.as_slice()));
            words.extend([1, 0, to.to_bits(), 1 << 8]);
            words.extend(bits(&LINEAR));
            clock.ask(&words)
        };
        let first = grow(&mut clock, 0.0, NEW, 0, 1, 3.0, FROM_SHOWN);
        assert_eq!(first.blocks[0].parts[0].3[0], 1.0);
        let place = first.place;
        let second = grow(&mut clock, 0.0, place, RUN | 1, 2, 2.0, FROM_SHOWN);
        assert_eq!(second.ends, [(RUN | 1, 0)]);
        assert_eq!(clock.tick(0.5).blocks[0].parts[0].3[0], 1.5);
        let mut words = head(0.5, place, RUN | 2, 3, IS_CURVE | HAS_MODEL | FROM_SHOWN, "transform.scale");
        words.push(5);
        words.extend(bits(Matrix::IDENTITY.0.as_slice()));
        words.extend([1, 0, 1f64.to_bits(), 1 << 8]);
        words.extend(bits(&LINEAR));
        assert_eq!(clock.ask(&words).blocks[0].parts[0].3[0], 1.5);
        let mut turned = vec![super::super::TURN, place];
        turned.extend(bits(&[2.0, 0.0, 0.0, 2.0, 7.0, 8.0]));
        let parts = &clock.ask(&turned).blocks[0].parts[0].3;
        assert_eq!([parts[0], parts[12], parts[13]], [1.5, 7.0, 8.0]);
    }

    #[test]
    fn a_spring_without_a_start_uses_the_presented_scale() {
        let mut clock = Clock(0);
        let spring = Curve::spring(0.4, 0.2, 0.);
        let CurveKind::Spring { mass, stiffness, damping, spring_duration } = spring.kind else { panic!() };
        let scale = |now, place, key, to: f64, flags| {
            let mut words = head(now, place, 0, key, IS_CURVE | HAS_MODEL | FROM_SHOWN | flags, "transform.scale");
            words.push(5);
            words.extend(bits(&Matrix::IDENTITY.0));
            words.extend([1, 0, to.to_bits(), (1 << 8) | 1]);
            words.extend(bits(&[mass, stiffness, damping, spring_duration, spring.duration, 0.]));
            words
        };
        let place = clock.ask(&scale(0., NEW, 1, 2., STAYS | FILLS_AFTER)).place;
        let shown = clock.tick(0.1).blocks[0].parts[0].3[0];
        assert!((1.1..=1.9).contains(&shown));
        let shrink = clock.ask(&scale(0.1, place, 2, 1., 0));
        assert!((shrink.blocks[0].parts[0].3[0] - shown).abs() <= 1e-9);
        let next = clock.tick(0.1 + 1. / 240.).blocks[0].parts[0].3[0];
        assert!((next - shown).abs() <= 0.05);
    }

    #[test]
    fn covered_runs_are_told_apart() {
        let mut clock = Clock(0);
        let place = clock.ask(&fade(0.0, NEW, 0, 1, 0, 0.2, 0.2)).place;
        let covered = clock.ask(&[super::super::STOP, 0, place, COVER]);
        assert_eq!(covered.blocks[0].parts, [(WITH_COVERED, 0, RUN | 1, vec![0.2])]);
        let both = clock.ask(&fade(0.0, place, 0, 2, ADDITIVE, 0.1, 0.1));
        assert_eq!(both.blocks[0].parts[0], (0, u64::from(u32::MAX), RUN | 2, vec![0.1]));
        assert_eq!(both.blocks[0].parts[1].0, WITH_COVERED);
        let rest = clock.ask(&[super::super::STOP, 0, place, UNATTENDED]);
        assert!(rest.blocks[0].ids.is_empty());
    }

    #[test]
    fn a_window_reads_the_runs_it_draws_and_gives_their_place_back() {
        let mut clock = Clock(0);
        let started = clock.ask(&slide(1.0, NEW, 1, [40.0, 20.0]));
        assert_eq!(started.blocks[0].tracks, [(RUN | 1, 0), (RUN | 1, 1)]);
        assert!(crate::window_track(clock.0, RUN | 1, 0, 1).is_none(), "both axes are drawn or none");
        let track = crate::window_track(clock.0, RUN | 1, 1, 2).unwrap();
        assert_eq!((track.start, track.value(1.5)), (1.0, 10.0));
        let motion = loom_render::presentation::Motion::to(11.0, 20.0, 3.0, 0.0, 1.0).unwrap();
        crate::continue_window_track(clock.0, RUN | 1, 1, track.start, 10.0, 0.0, motion);
        let half = clock.tick(1.5);
        assert_eq!(half.blocks[0].parts[0].3, [20.0, motion.sample(11.5).position]);
        let fade = clock.ask(&fade(1.5, started.place, 0, 2, 0, 0.0, 1.0));
        assert!(fade.blocks[0].tracks.is_empty(), "one motion the window can't draw keeps the page drawing");
    }

    #[test]
    fn keyframes_answer_their_whole_pose_until_they_end_or_are_cut() {
        let mut clock = Clock(0);
        let frames = |key: u64, repeats: f64| {
            let mut words = played(0., key, 0, &[(0, &[0., 8., 0.]), (4, &[0., 1.]), (8, &[40., 20.])]);
            words[3] = 0.5f64.to_bits();
            words[6] = repeats.to_bits();
            words
        };
        let pose = |reply: &Reply| reply.blocks[0].parts[0].3.clone();
        let first = clock.ask(&frames(1, 0.0));
        assert_eq!((first.next, first.blocks[0].flags), (f64::NEG_INFINITY, IS_RUNNING | MOVES));
        assert_eq!((first.blocks[0].end, first.blocks[0].tracks.len()), (2.5, 0));
        assert_eq!(pose(&first)[..5], [0.0, 0.0, 1.0, 1.0, 0.0]);
        assert!(pose(&first)[5].is_nan());
        let half = clock.tick(1.5);
        assert_eq!((pose(&half)[0], pose(&half)[4]), (8.0, 0.25));
        assert_eq!(pose(&half)[6..], [35.0, 0.0, 30.0, 80.0, 0.0]);
        let last = clock.tick(2.5);
        assert_eq!((last.ends.as_slice(), last.blocks[0].ids.len()), ([(RUN | 1, 1)].as_slice(), 0));
        assert_eq!((pose(&last)[0], pose(&last)[4]), (0.0, 0.5));
        let endless = clock.ask(&frames(2, f64::INFINITY));
        let place = endless.place;
        assert_eq!(pose(&clock.tick(1001.5))[0], 8.0);
        let cut = clock.ask(&[super::super::STOP, 1001.5f64.to_bits(), place, ALL]);
        assert_eq!((cut.ends.as_slice(), cut.blocks[0].ids.len()), ([(RUN | 2, 0)].as_slice(), 0));
        let room = 3 + 2 + 9 + POSE_WIDTH;
        assert!(clock.send(&frames(3, 0.0), room - 1).is_none());
        assert!(clock.send(&frames(3, 0.0), room).is_some());
        assert!(clock.send(&[super::super::COMMIT, 2000f64.to_bits(), 0], room).is_some());
    }

    fn played(now: f64, key: u64, flags: u64, channels: &[(usize, &[f64])]) -> Vec<u64> {
        let mut words = vec![super::super::FRAMES, now.to_bits(), RUN | key];
        words.extend(bits(&[now, 2.0, 0.0, 0.0, 1.0, 0.5, 100.0, 80.0]));
        words.extend([flags, 0, 1]);
        words.extend(bits(&[0.0, 0.0, 1.0, 1.0]));
        for index in 0..13 {
            if let Some((_, values)) = channels.iter().find(|(known, _)| *known == index) {
                words.extend([1, values.len() as u64]);
                words.extend(bits(values));
            } else {
                words.push(0);
            }
        }
        words
    }

    #[test]
    fn a_window_plays_plain_keyframes_and_their_clip() {
        let mut clock = Clock(0);
        let (width, shift): (&[f64], &[f64]) = (&[20.0, 60.0, 100.0], &[0.0, 10.0, 0.0]);
        let channels = [(0, &[0.0, 8.0, 0.0][..]), (2, &[1.0, 2.0, 1.0]), (3, &[1.0, 2.0, 1.0]), (4, &[0.0, 1.0, 0.0]), (7, shift), (8, width), (9, &[40.0, 40.0, 80.0])];
        for (flags, top, bottom) in [(MAY_USE_WINDOW, 30.0, 10.0), (MAY_USE_WINDOW | IS_FLIPPED, 10.0, 30.0)] {
            let started = clock.ask(&played(1.0, 1, flags, &channels));
            let tracks = &started.blocks[0].tracks;
            assert_eq!(tracks.iter().map(|track| track.1).collect::<Vec<_>>(), [0, 2, 5, 9, 10, 11, 12]);
            for ((word, kind), value) in tracks.iter().zip([8.0, 0.5, 2.0, 20.0, top, 20.0, bottom]) {
                let at = if *kind == 2 { 2 } else { 0 };
                assert_eq!(*word, RUN | 1 | kind << KIND);
                let track = crate::window_track(clock.0, *word, at, tracks.len()).unwrap();
                assert_eq!((track.start, track.end.round(), track.value(2.0), track.has_keyframes()), (1.0, 3.0, value, true), "{kind}");
                assert!(crate::window_track(clock.0, *word, 1, tracks.len()).is_none());
            }
            let last = clock.tick(3.0);
            assert!(last.blocks[0].tracks.is_empty());
            assert_eq!(last.ends, [(RUN | 1, 1)]);
        }
    }

    #[test]
    fn a_window_refuses_keyframes_it_can_not_draw() {
        let mut clock = Clock(0);
        let mut count = |flags, channels: &[(usize, &[f64])]| {
            let reply = clock.ask(&played(1.0, 1, flags, channels));
            clock.ask(&[super::super::STOP, 1f64.to_bits(), reply.place, ALL]);
            reply.blocks[0].tracks.len()
        };
        let moved: (usize, &[f64]) = (0, &[0.0, 8.0]);
        assert_eq!(count(MAY_USE_WINDOW, &[moved]), 1);
        assert_eq!(count(0, &[moved]), 0);
        assert_eq!(count(MAY_USE_WINDOW, &[moved, (12, &[0., 90.])]), 0);
        assert_eq!(count(MAY_USE_WINDOW | AUTOREVERSES, &[moved]), 0);
        assert_eq!(count(MAY_USE_WINDOW, &[moved, (1, &[4.0, 4.0])]), 0, "a still offset is not at rest");
        assert_eq!(count(MAY_USE_WINDOW, &[moved, (4, &[0.5, 0.5])]), 1, "the page draws a still opacity");
        assert_eq!(count(MAY_USE_WINDOW, &[moved, (4, &[0.0, 0.5, 1.0])]), 0, "keys differ");
        assert_eq!(count(MAY_USE_WINDOW, &[moved, (10, &[0.0, 4.0])]), 0, "the radius of a clip moves");
        assert_eq!(count(MAY_USE_WINDOW, &[(0, &[f64::NAN, 8.0])]), 0);
        assert_eq!(count(MAY_USE_WINDOW, &[(0, &[0.0])]), 0);
    }

    #[test]
    fn the_page_follows_a_held_window_track() {
        let mut clock = Clock(0);
        let channels = [(0, &[0.0, 8.0][..]), (6, &[0.0, 8.0]), (8, &[20.0, 60.0])];
        let started = clock.ask(&played(1.0, 1, MAY_USE_WINDOW, &channels));
        let tracks = &started.blocks[0].tracks;
        let motion = loom_render::presentation::Motion::to(1.0, 20.0, 3.0, 0.0, 2.0).unwrap();
        for (word, kind) in tracks.iter().filter(|track| [0, 9].contains(&track.1)) {
            assert!(crate::window_track(clock.0, *word, 0, tracks.len()).is_some(), "{kind}");
            crate::continue_window_track(clock.0, *word, 0, 1.0, 0.0, 0.0, motion);
        }
        let (held, half) = (motion.sample(2.0).position, clock.tick(2.0));
        let pose = &half.blocks[0].parts[0].3;
        assert_eq!([pose[0], pose[6], pose[7]], [held, held, 0.0]);
        assert_eq!(pose[8], 100.0 - held - 26.0);
        assert_eq!(clock.tick(3.0).blocks[0].parts[0].3[0], 8.0);
    }

    #[test]
    fn a_short_answer_or_a_broken_order_changes_nothing() {
        let mut clock = Clock(0);
        let place = clock.ask(&fade(0.0, NEW, 0, 1, COMPLETES, 0.0, 1.0)).place;
        let tick = [super::super::COMMIT, 2f64.to_bits(), 0];
        assert!(clock.send(&tick, 3 + 2 + 4 + 43 - 1).is_none());
        let more = fade(0.0, place, 0, 2, 0, 0.0, 1.0);
        assert!(clock.send(&more, 3 + 2 + 4 + 43).is_none());
        for end in 1..more.len() {
            assert!(clock.send(&more[..end], 400).is_none(), "{end}");
        }
        let mut endless = head(0.0, place, 0, 3, 0, "locations");
        endless.extend([1, 6, u64::MAX]);
        assert!(clock.send(&endless, 400).is_none());
        let words = clock.send(&tick, 3 + 2 + 4 + 43).unwrap();
        assert_eq!(&words[2..5], &[1, RUN | 1, 1]);
    }
}
