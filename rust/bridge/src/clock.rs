#![forbid(unsafe_code)]

use loom_animation_clock::{
    Change, Kind, LayerId, LayerState, Output, Preset, Property,
    Timeline, Timing,
};
use std::sync::{Mutex, PoisonError};

mod layers;

#[repr(C)]
#[derive(Default)]
pub(crate) struct ParsedCurve {
    duration: f64,
    delay: f64,
    pub(crate) points: [f64; 4],
    pub(crate) kind: u32,
}

impl ParsedCurve {
    pub(crate) fn timing(timing: loom_motion::Timing) -> Self {
        use loom_motion::{Preset, Timing};
        let kind = match timing {
            Timing::Preset(Preset::Linear) => 1,
            Timing::Preset(Preset::EaseIn) => 2,
            Timing::Preset(Preset::EaseOut) => 3,
            Timing::Preset(Preset::EaseInOut) => 4,
            Timing::Preset(Preset::Default) => 5,
            Timing::Bezier(_) => 6,
        };
        Self { points: timing.control_points(), kind, ..Self::default() }
    }

    pub(crate) fn curve((duration, curve): (f64, Option<loom_motion::Curve>)) -> Self {
        use loom_motion::{CurveKind, Timing};
        let Some(curve) = curve else { return Self { duration, ..Self::default() } };
        let value = match curve.kind {
            CurveKind::Preset(p) => Self::timing(Timing::Preset(p)),
            CurveKind::Bezier(points) => Self::timing(Timing::Bezier(points)),
            CurveKind::Spring { mass, stiffness, damping, spring_duration } => Self {
                points: [mass, stiffness, damping, spring_duration], kind: 7, ..Self::default()
            },
        };
        Self { duration, delay: curve.delay, ..value }
    }

    pub(crate) fn value(bytes: Option<&[u8]>) -> Self {
        let Some(data) = bytes else { return Self::default() };
        loom_runtime::session::packet::page(data, |input| {
            Self::curve(loom_runtime::display::input_curve(input))
        }).unwrap_or_default()
    }

    pub(crate) fn continuing(self, distance: f64, remaining: f64, next: f64) -> Self {
        if self.kind == 0 || distance == 0. || next == 0. || remaining == 0. || ![distance, remaining, next].iter().all(|v| v.is_finite()) {
            return Self::default();
        }
        let [x1, y1, x2, y2] = self.points;
        let progress = 1. - remaining / distance;
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..28 {
            let t = (lo + hi) * 0.5;
            let u = 1. - t;
            let y = t * (3. * u * (u * y1 + t * y2) + t * t);
            if y < progress { lo = t; } else { hi = t; }
        }
        let t = (lo + hi) * 0.5;
        let u = 1. - t;
        let derivative = |a, b| u * u * a + 2. * u * t * (b - a) + t * t * (1. - b);
        let speed = derivative(y1, y2) / derivative(x1, x2) * distance / next;
        let lead = (1. / 3_f64).min(0.8 / speed.abs());
        Self::bezier([lead, speed * lead, 2. / 3., 1.])
    }

    fn bezier(points: [f64; 4]) -> Self {
        loom_runtime::display::bezier_timing(points).map(Self::timing).unwrap_or_default()
    }
}

const HEADER: usize = 3;
const LAYER: u64 = 0;
const REMOVE: u64 = 1;
const COMMIT: u64 = 2;
const PLAY: u64 = 3;
const STOP: u64 = 4;
const TURN: u64 = 5;
const FRAMES: u64 = 6;
const HAS_TIMING: u64 = 1;
const PRESETS: [Preset; 5] = [
    Preset::Linear,
    Preset::EaseIn,
    Preset::EaseOut,
    Preset::EaseInOut,
    Preset::Default,
];
const PROPERTIES: [Property; 3] = [Property::PositionX, Property::PositionY, Property::Opacity];

struct Continuation {
    layer: LayerId,
    property: Property,
    start: f64,
    shift: f64,
    target: f64,
    motion: loom_render::presentation::Motion,
}

struct Held {
    continuing: Vec<Continuation>,
    timeline: Timeline,
    out: Output,
    changes: Vec<Change>,
    players: layers::Players,
}

impl Held {
    fn new() -> Self {
        Self {
            continuing: Vec::new(),
            timeline: Timeline::new(),
            out: Output::default(),
            changes: Vec::new(),
            players: layers::Players::default(),
        }
    }

    fn track(&self, layer: LayerId, property: Property) -> Option<FiniteTrack> {
        let word = layer_word(layer);
        if word & layers::RUN == 0 {
            self.timeline.finite_track(layer, property)
        } else {
            self.players.track(word, property as u8)
        }
    }
}

fn held<R>(handle: u64, work: impl FnOnce(&mut Held) -> R) -> Option<R> {
    let clock = crate::find::<Mutex<Held>>(handle)?;
    let mut guard = clock.lock().unwrap_or_else(PoisonError::into_inner);
    Some(work(&mut guard))
}

struct Words<'a>(std::slice::Iter<'a, [u8; 8]>);

impl Words<'_> {
    fn next(&mut self) -> Option<u64> {
        self.0.next().copied().map(u64::from_le_bytes)
    }

    fn number(&mut self) -> Option<f64> {
        self.next().map(f64::from_bits)
    }

    fn count(&mut self, per: usize) -> Option<usize> {
        let count = usize::try_from(self.next()?).ok()?;
        (count.checked_mul(per)? <= self.0.len()).then_some(count)
    }

    fn layer(&mut self) -> Option<LayerId> {
        let word = self.next()?;
        Some(LayerId::new(word as u32, (word >> 32) as u32))
    }

    fn timing(&mut self) -> Option<Timing> {
        let (timing, is_finite) = self.timing_parts()?;
        Some(Timing::from_parts(timing.kind, timing.duration, timing.delay, is_finite))
    }

    fn timing_parts(&mut self) -> Option<(Timing, bool)> {
        let head = self.next()?;
        let [a, b, c, d] = [
            self.number()?,
            self.number()?,
            self.number()?,
            self.number()?,
        ];
        let kind = match head & 0xff {
            0 => Kind::Timing(*PRESETS.get((head >> 16) as usize)?),
            1 => Kind::Spring {
                mass: a,
                stiffness: b,
                damping: c,
                spring_duration: d,
            },
            2 => Kind::Bezier(a, b, c, d),
            _ => return None,
        };
        Some((Timing::new(kind, self.number()?, self.number()?), head >> 8 & 1 == 1))
    }

    fn change(&mut self) -> Option<Change> {
        let layer = self.layer()?;
        let property = *PROPERTIES.get(usize::try_from(self.next()?).ok()?)?;
        let destination = self.number()?;
        let token = self.next()?;
        let flags = self.next()?;
        if flags & !HAS_TIMING != 0 {
            return None;
        }
        let timing = if flags & HAS_TIMING == 0 {
            None
        } else {
            Some(self.timing()?)
        };
        Some(Change {
            layer,
            property,
            destination,
            timing,
            frames: None,
            token: (token != 0).then_some(token),
        })
    }
}

fn words_for(slots: usize, running: usize, changes: usize) -> usize {
    HEADER + PROPERTIES.len() * slots + 2 * (running + changes)
}

pub use loom_animation_clock::FiniteTrack;

pub fn window_track(clock: u64, place: u64, axis: u8, count: usize) -> Option<FiniteTrack> {
    held(clock, |clock| {
        if clock.timeline.running() + clock.players.running() != count { return None; }
        let layer = LayerId::new(place as u32, (place >> 32) as u32);
        clock.track(layer, *PROPERTIES.get(axis as usize)?)
    })?
}

pub fn continue_window_track(clock: u64, place: u64, axis: u8, start: f64, shift: f64, target: f64, motion: loom_render::presentation::Motion) {
    held(clock, |clock| {
        let layer = LayerId::new(place as u32, (place >> 32) as u32);
        let Some(&property) = PROPERTIES.get(axis as usize) else { return };
        clock.continuing.retain(|c| c.layer != layer || c.property != property);
        clock.continuing.push(Continuation { layer, property, start, shift, target, motion });
    });
}

fn layer_word(layer: LayerId) -> u64 {
    u64::from(layer.index()) | u64::from(layer.generation()) << 32
}

fn put(output: &mut [u8], at: usize, word: u64) {
    output[at * 8..at * 8 + 8].copy_from_slice(&word.to_le_bytes());
}

fn write(held: &mut Held, output: &mut [u8]) {
    let Held { timeline, out, players, .. } = held;
    put(output, 0, timeline.running() as u64);
    put(output, 2, out.completions.len() as u64);
    for update in &out.updates {
        let at = HEADER + PROPERTIES.len() * update.layer.index() as usize;
        put(output, at + update.property as usize, update.value.to_bits());
    }
    let mut at = HEADER + PROPERTIES.len() * timeline.slots();
    for completion in &out.completions {
        put(output, at, completion.token);
        put(output, at + 1, u64::from(completion.finished));
        at += 2;
    }
    players.write(at, output);
}

fn apply(held: &mut Held, chunks: &[[u8; 8]], output: &mut [u8]) -> bool {
    let mut words = Words(chunks.iter());
    let Some(operation) = words.next() else {
        return false;
    };
    held.out.clear();
    let (slots, room) = (held.timeline.slots(), held.players.room(None));
    match operation {
        LAYER => {
            let (Some(x), Some(y), Some(opacity)) =
                (words.number(), words.number(), words.number())
            else {
                return false;
            };
            if output.len() < (words_for(slots + 1, 0, 0) + room) * 8 {
                return false;
            }
            let layer = held.timeline.make_layer(LayerState {
                position_x: x,
                position_y: y,
                opacity,
            });
            put(output, 1, layer_word(layer));
            let start = HEADER + PROPERTIES.len() * layer.index() as usize;
            for (i, property) in PROPERTIES.into_iter().enumerate() {
                let initial = held.timeline.presentation(layer, property).unwrap();
                put(output, start + i, initial.to_bits());
            }
        }
        REMOVE => {
            let Some(layer) = words.layer() else {
                return false;
            };
            if output.len() < (words_for(slots, held.timeline.running(), 0) + room) * 8 {
                return false;
            }
            held.timeline.remove(layer, &mut held.out);
            held.continuing.retain(|c| c.layer != layer);
        }
        COMMIT => {
            let (Some(time), Some(count)) = (words.number(), words.count(5)) else {
                return false;
            };
            if output.len() < (words_for(slots, held.timeline.running(), count) + room) * 8 {
                return false;
            }
            match count {
                0 => held.timeline.advance(time, &mut held.out),
                1 => {
                    let Some(change) = words.change() else {
                        return false;
                    };
                    held.timeline
                        .commit(time, std::slice::from_ref(&change), &mut held.out);
                }
                _ => {
                    held.changes.clear();
                    for _ in 0..count {
                        let Some(change) = words.change() else {
                            held.changes.clear();
                            return false;
                        };
                        held.changes.push(change);
                    }
                    held.timeline.commit(time, &held.changes, &mut held.out);
                    held.changes.clear();
                }
            }
            let mut continuing = std::mem::take(&mut held.continuing);
            continuing.retain(|c| {
                let Some(track) = held.track(c.layer, c.property) else { return false };
                if track.start != c.start { return false; }
                let shown = c.motion.sample(time + c.shift).position - c.target;
                let value = if c.property == Property::Opacity { shown.clamp(0., 1.) } else { shown };
                if layer_word(c.layer) & layers::RUN != 0 {
                    held.players.hold(c.layer, c.property, value);
                } else if let Some(update) = held.out.updates.iter_mut().find(|u| u.layer == c.layer && u.property == c.property) {
                    update.value = value;
                } else {
                    held.out.updates.push(loom_animation_clock::Update { layer: c.layer, property: c.property, value });
                }
                true
            });
            held.continuing = continuing;
            held.players.advance(time, &mut held.out);
        }
        PLAY..=FRAMES => {
            let Some(order) = layers::Order::read(operation, &mut words) else { return false };
            if output.len() < (words_for(slots, 0, 0) + held.players.room(Some(&order))) * 8 {
                return false;
            }
            let Some(place) = held.players.take(order, &mut held.out) else { return false };
            put(output, 1, place);
        }
        _ => return false,
    }
    write(held, output);
    true
}

pub(crate) fn step(handle: u64, input: &[u8], output: &mut [u8]) -> crate::LoomBridgeAnswer {
    let (chunks, rest) = input.as_chunks::<8>();
    if !rest.is_empty() {
        return crate::REFUSED_ANSWER;
    }
    if handle == 0 {
        let mut next = Held::new();
        if !apply(&mut next, chunks, output) {
            return crate::REFUSED_ANSWER;
        }
        return crate::keep(|_: &Mutex<Held>| 0, || Some(Mutex::new(next)));
    }
    if held(handle, |held| apply(held, chunks, output)).unwrap_or(false) {
        crate::LoomBridgeAnswer::empty(crate::DONE)
    } else {
        crate::REFUSED_ANSWER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizing_continues_the_presented_velocity() {
        let mut curve = ParsedCurve::timing(loom_motion::Timing::Preset(loom_motion::Preset::EaseOut));
        let mut distance = 16.;
        for (progress, delta) in [(0.3, 16.), (0.4, 16.), (0.6, -16.), (0.55, -16.)] {
            let y = |x| distance * loom_motion::bezier(curve.points, x);
            let remaining = distance - y(progress);
            let next = remaining + delta;
            let speed = (y(progress + 1e-5) - y(progress - 1e-5)) / 2e-5;
            curve = curve.continuing(distance, remaining, next);
            let initial = next * loom_motion::bezier(curve.points, 1e-5) / 1e-5;
            assert!((initial - speed).abs() < 0.01, "{initial} vs {speed}");
            distance = next;
        }
        assert_eq!(curve.continuing(distance, 0., 16.).kind, 0);
    }

    fn bits(numbers: &[f64]) -> Vec<u64> {
        numbers.iter().map(|number| number.to_bits()).collect()
    }

    fn raw_answer(handle: u64, input: &[u64], length: usize) -> (crate::LoomBridgeAnswer, Vec<u64>) {
        let bytes: Vec<u8> = input.iter().flat_map(|word| word.to_le_bytes()).collect();
        let mut output = vec![0xff; length * 8];
        let answer = step(handle, &bytes, &mut output);
        let words = output
            .as_chunks::<8>()
            .0
            .iter()
            .copied()
            .map(u64::from_le_bytes)
            .collect();
        (answer, words)
    }

    fn raw(handle: u64, input: &[u64], length: usize) -> Option<Vec<u64>> {
        let (answer, words) = raw_answer(handle, input, length);
        (answer.state == crate::DONE && answer.id == 0).then_some(words)
    }

    fn step_of(handle: u64, input: &[u64], running: usize, changes: usize) -> Option<Vec<u64>> {
        raw(handle, input, words_for(1, running, changes))
    }

    fn open_timeline() -> u64 {
        let (answer, words) = raw_answer(0, &[COMMIT, 0f64.to_bits(), 0], words_for(0, 0, 0));
        assert_eq!(answer.state, crate::DONE);
        assert_ne!(answer.id, 0);
        assert_eq!((words[0], words[2]), (0, 0));
        answer.id
    }

    fn open_layer() -> (u64, u64) {
        let input = [&[LAYER][..], &bits(&[0.0, 0.0, 1.0])].concat();
        let (answer, words) = raw_answer(0, &input, words_for(2, 0, 0));
        assert_eq!(answer.state, crate::DONE);
        assert_ne!(answer.id, 0);
        (answer.id, words[1])
    }

    fn layer_of(handle: u64) -> u64 {
        let input = [&[LAYER][..], &bits(&[0.0, 0.0, 1.0])].concat();
        raw(handle, &input, words_for(2, 0, 0)).unwrap()[1]
    }

    fn linear() -> Vec<u64> {
        [&[1 << 8][..], &bits(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0])].concat()
    }

    #[test]
    fn a_commit_and_an_advance_give_what_the_timeline_gives() {
        let (handle, id) = open_layer();
        let mut input = vec![
            COMMIT,
            0f64.to_bits(),
            1,
            id,
            0,
            10f64.to_bits(),
            7,
            HAS_TIMING,
        ];
        input.extend(linear());
        let done = step_of(handle, &input, 1, 1).unwrap();
        assert_eq!((done[0], done[2]), (1, 0));
        assert_eq!(done[3], u64::MAX);
        let layer = LayerId::new(id as u32, (id >> 32) as u32);
        assert_eq!(held(handle, |h| h.timeline.model(layer, Property::PositionX)).flatten(), Some(10.0));
        let half = step_of(handle, &[COMMIT, 0.5f64.to_bits(), 0], 1, 0).unwrap();
        assert_eq!((half[0], half[2]), (1, 0));
        assert_eq!(f64::from_bits(half[3]), 5.0);
        let end = step_of(handle, &[COMMIT, 2f64.to_bits(), 0], 1, 0).unwrap();
        assert_eq!((end[0], end[2]), (0, 1));
        assert_eq!(end[3], 10f64.to_bits());
        assert_eq!(&end[6..8], &[7, 1]);
        assert!(crate::free(handle));
        assert!(!crate::free(handle));
    }

    fn card_fade(handle: u64, layer: u64, time: f64, from: f64, to: f64) -> Vec<u64> {
        let start = [COMMIT, time.to_bits(), 1, layer, 2, from.to_bits(), 0, 0];
        let reply = step_of(handle, &start, 1, 1).unwrap();
        assert_eq!(card_opacity(&reply).unwrap_or(from), from);
        let mut run = vec![COMMIT, time.to_bits(), 1, layer, 2, to.to_bits(), 1, HAS_TIMING];
        run.push((2 << 16) | (1 << 8));
        run.extend(bits(&[0.0, 0.0, 0.0, 0.0, 0.2, 0.0]));
        step_of(handle, &run, 1, 1).unwrap()
    }

    fn card_opacity(reply: &[u64]) -> Option<f64> {
        assert_eq!(&reply[3..5], &[u64::MAX; 2]);
        (reply[5] != u64::MAX).then(|| f64::from_bits(reply[5]))
    }

    fn card_frame(handle: u64, time: f64) -> Vec<u64> {
        step_of(handle, &[COMMIT, time.to_bits(), 0], 1, 0).unwrap()
    }

    #[test]
    fn a_touch_reads_the_reversed_presentation_on_the_host_clock() {
        let (handle, layer) = open_layer();
        assert!(window_track(0, layer, 2, 1).is_none());
        card_fade(handle, layer, 3., 1., 0.);
        let track = window_track(handle, layer, 2, 1).unwrap();
        assert!(window_track(handle, layer, 2, 2).is_none());
        let motion = loom_render::presentation::Motion::to(10., 0.4, 1., 0., track.end - 3.).unwrap();
        continue_window_track(handle, layer, 2, track.start, 7., 0., motion);
        let shown = card_opacity(&card_frame(handle, 3.05)).unwrap();
        assert!((shown - motion.sample(10.05).position).abs() < 1e-8);
        card_frame(handle, 5.);
        assert!(window_track(handle, layer, 2, 1).is_none());
        assert!(crate::free(handle));
    }

    #[test]
    fn opening_popover_only_animates_opacity() {
        let (handle, layer) = open_layer();
        let reply = card_fade(handle, layer, 0.0, 0.0, 1.0);
        assert_eq!(card_opacity(&reply).unwrap_or(0.0), 0.0);
        for (time, range, running) in [
            (0.05, 0.01..0.99, 1),
            (0.10, 0.5..0.999, 1),
            (0.25, 1.0..1.01, 0),
        ] {
            let frame = card_frame(handle, time);
            assert!(range.contains(&card_opacity(&frame).unwrap()), "at {time}: {frame:?}");
            assert_eq!(frame[0], running);
        }
        assert!(crate::free(handle));
    }

    #[test]
    fn closing_popover_fades_in_place_until_the_completion() {
        let (handle, layer) = open_layer();
        let reply = card_fade(handle, layer, 1.0, 1.0, 0.0);
        assert_eq!(reply[0], 1);
        for time in [1.0, 1.05, 1.10, 1.15] {
            let frame = card_frame(handle, time);
            assert_eq!((frame[2], frame[0]), (0, 1));
            assert!(card_opacity(&frame).unwrap_or(1.0) > 0.0);
        }
        let end = card_frame(handle, 1.26);
        assert_eq!(card_opacity(&end), Some(0.0));
        assert_eq!((end[2], end[0]), (1, 0));
        assert_eq!(&end[6..8], &[1, 1]);
        assert!(crate::free(handle));
    }

    #[test]
    fn reversing_a_popover_fade_starts_from_the_shown_opacity() {
        let (handle, layer) = open_layer();
        card_fade(handle, layer, 0.0, 0.0, 1.0);
        let shown = card_opacity(&card_frame(handle, 0.05)).unwrap();
        let reverse = card_fade(handle, layer, 0.05, shown, 0.0);
        assert!((card_opacity(&reverse).unwrap_or(shown) - shown).abs() <= 0.004);
        assert!(card_opacity(&card_frame(handle, 0.10)).unwrap() < shown);
        assert!(crate::free(handle));
    }

    #[test]
    fn a_short_buffer_a_broken_call_and_an_unknown_timeline_change_nothing() {
        let (refused, _) = raw_answer(0, &[], words_for(1, 0, 0));
        assert_eq!((refused.state, refused.id), (crate::REFUSED, 0));
        let (short_open, _) = raw_answer(0, &[LAYER, 0, 0, 0], words_for(1, 0, 0) - 1);
        assert_eq!((short_open.state, short_open.id), (crate::REFUSED, 0));
        let (handle, id) = open_layer();
        assert!(step_of(handle, &[], 1, 0).is_none());
        assert!(step_of(handle, &[9], 1, 0).is_none());
        assert!(step_of(handle, &[COMMIT, 0f64.to_bits(), 1, id, 0], 1, 1).is_none());
        assert!(step_of(handle, &[COMMIT, 0f64.to_bits(), u64::MAX], 1, 0).is_none());
        assert!(step_of(handle, &[COMMIT, 0, 1, id, 0, 0, 0, 4], 1, 1).is_none());
        assert!(raw(handle, &[LAYER, 0, 0, 0], words_for(2, 0, 0) - 1).is_none());
        assert!(raw(handle, &[REMOVE, id], words_for(1, 0, 0) - 1).is_none());
        assert!(raw(handle, &[COMMIT, 0f64.to_bits(), 0], 3).is_none());
        assert!(step_of(u64::MAX, &[COMMIT, 0f64.to_bits(), 0], 1, 0).is_none());
        let again = step_of(handle, &[COMMIT, 0f64.to_bits(), 0], 1, 0).unwrap();
        assert_eq!((again[0], again[2]), (0, 0));
        let gone = step_of(handle, &[REMOVE, id], 1, 0).unwrap();
        assert_eq!((gone[0], gone[2]), (0, 0));
        assert_eq!(layer_of(handle) & 0xffff_ffff, 0);
        crate::free(handle);
    }

    #[test]
    fn two_slots_keep_untouched_axes_across_ticks_and_reuse() {
        let mut handle = 0;
        let mut bytes = [0u8; 14 * 8];
        let word = |output: &[u8], at: usize| u64::from_le_bytes(output[at * 8..at * 8 + 8].try_into().unwrap());
        let mut send = |input: &[u64], output: &mut [u8]| {
            let input: Vec<_> = input.iter().flat_map(|w| w.to_le_bytes()).collect();
            let answer = step(handle, &input, output);
            assert_eq!(answer.state, crate::DONE);
            if handle == 0 {
                assert_ne!(answer.id, 0);
                handle = answer.id;
            } else {
                assert_eq!(answer.id, 0);
            }
        };
        send(&[LAYER, f64::NAN.to_bits(), 8f64.to_bits(), 2f64.to_bits()], &mut bytes);
        let first = word(&bytes, 1);
        let open = [LAYER, 9f64.to_bits(), 3f64.to_bits(), 0.5f64.to_bits()];
        send(&open, &mut bytes);
        let second = word(&bytes, 1);
        let mut input = vec![COMMIT, 0, 2, first, 0, 10f64.to_bits(), 7, HAS_TIMING];
        input.extend(linear());
        input.extend([second, 1, 7f64.to_bits(), 8, HAS_TIMING]);
        input.extend(linear());
        send(&input, &mut bytes);
        send(&[COMMIT, 0.5f64.to_bits(), 0], &mut bytes);
        let shown = |output: &[u8]| [3, 4, 5, 6, 7, 8].map(|i| f64::from_bits(word(output, i)));
        assert_eq!(shown(&bytes), [5., 8., 1., 9., 5., 0.5]);
        send(&[REMOVE, first], &mut bytes);
        assert_eq!([2, 9, 10].map(|i| word(&bytes, i)), [1, 7, 0]);
        send(&open, &mut bytes);
        let third = word(&bytes, 1);
        assert_ne!(first, third);
        assert_eq!(first as u32, third as u32);
        send(&[REMOVE, first], &mut bytes);
        send(&[COMMIT, 1f64.to_bits(), 0], &mut bytes);
        assert_eq!([2, 9, 10].map(|i| word(&bytes, i)), [1, 8, 1]);
        assert_eq!(shown(&bytes), [9., 3., 0.5, 9., 7., 0.5]);
        assert!(crate::free(handle));
    }

    #[test]
    fn clocks_with_the_same_slot_keep_their_own_tracks_and_lifetimes() {
        let (a, left) = open_layer();
        let (b, right) = open_layer();
        assert_eq!(left, right);
        card_fade(a, left, 1., 1., 0.);
        card_fade(b, right, 1., 0., 1.);
        assert_eq!(&step_of(a, &[REMOVE, left], 1, 0).unwrap()[6..8], &[1, 0]);
        assert!(crate::free(a));
        assert!(step_of(a, &[COMMIT, 2f64.to_bits(), 0], 1, 0).is_none());
        assert!(window_track(b, right, 2, 1).is_some());
        let frame = card_frame(b, 2.);
        assert_eq!(card_opacity(&frame), Some(1.));
        assert_eq!(&frame[6..8], &[1, 1]);
        assert!(crate::free(b));
    }

    #[test]
    fn a_timeline_made_on_one_thread_runs_on_any_other() {
        let handle = std::thread::spawn(open_timeline).join().unwrap();
        let id = layer_of(handle);
        let other = std::thread::spawn(move || {
            assert!(step_of(handle, &[REMOVE, id], 0, 0).is_some());
            assert!(crate::free(handle));
            open_timeline()
        })
        .join()
        .unwrap();
        assert!(!crate::free(handle));
        assert!(other != handle);
        assert!(crate::free(other));
    }
}
