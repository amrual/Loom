#![forbid(unsafe_code)]

use loom_motion::{FrameAsk, FrameInfo, FrameStore, MediaEvent};
use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
    time::Instant,
};

pub(crate) struct Picture(u64);

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = RELEASED.try_with(|released| released.borrow_mut().push(self.0));
    }
}

thread_local! {
    static RELEASED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static STORE: RefCell<FrameStore<Picture>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct ReelFrame {
    pub picture: u64,
    pub time: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Installation {
    first: u64,
    count: u32,
    piece: u32,
    width: u32,
    height: u32,
    preview: bool,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct View {
    width: f64,
    height: f64,
    scale: f64,
    installed: Installation,
    shown: bool,
    reduced: bool,
    changed: bool,
    resized: bool,
    same_source: bool,
    same_tint: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct Track {
    offset: f64,
    duration: f64,
    start: usize,
    count: usize,
    number: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct Outline {
    kind: u32,
    radius: f64,
    edge: f64,
    length: f64,
    from: f64,
    to: f64,
    seconds: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct LoomReel {
    pub count: u32,
    pub passes: u32,
    pub flags: u32,
    pub total: u32,
    pub end_frame: u32,
    pub length: u32,
    pub piece: u32,
    pub number: u64,
    pub seconds: f64,
    pub elapsed: f64,
    pub step: f64,
    width: u32,
    height: u32,
    clear: bool,
    cancel_outline: bool,
    tint: bool,
    reuse: bool,
    rest: usize,
    wake: f64,
    repeats: f32,
    retire_before: u64,
    installation: Installation,
    outline: Outline,
    current: Track,
    following: Track,
}

impl View {
    fn pixels(&self, points: f64) -> u32 {
        let scaled = (points * self.scale).round();
        if scaled.is_finite() { scaled.max(1.) as u32 } else { u32::MAX }
    }

    fn placeholder(&self) -> Outline {
        let width = self.width;
        let mut outline = Outline { kind: 1, radius: 4_f64.min(width.min(self.height) / 2.), ..Outline::default() };
        if !self.reduced && width > 0. {
            outline.seconds = 1.5;
            if width <= 48. {
                outline.kind = 2;
                outline.edge = width / 2. / (width + 320.);
            } else {
                outline.kind = 3;
                outline.from = -160.;
                outline.to = width + 160.;
                outline.length = 2. * (width + 320.);
                outline.edge = 160. / outline.length;
            }
        }
        outline
    }
}

impl LoomReel {
    fn plan(&mut self, name: &str, view: View, frames: &mut [ReelFrame]) {
        let mut keep = false;
        self.tint = false;
        let mut first = self.passes == 0;
        for part in name.split(':') {
            match part {
                "keep" => keep = true,
                "end=first" => first = true,
                "tint" => self.tint = self.flags & TINTABLE != 0,
                _ => {}
            }
        }
        let installed = view.installed.first != 0;
        self.clear = view.changed && !(installed && keep);
        self.cancel_outline = self.clear || !view.shown || view.resized;
        if self.flags & HELD_BACK != 0 { self.wake = 0.255; }
        if self.flags & PREVIEW != 0 && installed && !self.clear {
            self.count = 0;
            return;
        }
        if self.count == 0 {
            if view.shown && (!installed || self.clear) && self.width <= 2048 && self.height <= 2048 {
                let mut parts = name.split(':').skip(1);
                let key = match parts.next() {
                    Some("data") => parts.next().unwrap_or("data"),
                    other => other.unwrap_or_default(),
                };
                if (1..=loom_motion::MAX_KEY_BYTES).contains(&key.len()) {
                    self.outline = view.placeholder();
                }
            }
            return;
        }
        let count = self.count as usize;
        let frames = &mut frames[..count];
        self.installation = if self.piece == 0 {
            Installation { first: frames[0].picture, count: self.count, preview: self.flags & PREVIEW != 0, ..Installation::default() }
        } else {
            Installation { first: u64::MAX, piece: self.piece, width: self.width, height: self.height, ..Installation::default() }
        };
        self.reuse = view.same_source && (!self.tint || view.same_tint) && view.installed == self.installation;
        if self.seconds <= 0. || self.length == 0 { return; }
        let mut next = if self.passes == 0 { f64::INFINITY } else { self.seconds * f64::from(self.passes) };
        self.repeats = if self.passes == 0 { f32::INFINITY } else { self.passes as f32 };
        if self.piece == 0 && !first { self.rest = count - 1; }
        if self.piece > 0 || count > 1 {
            let length = u64::from(self.length);
            let time = |at: u64| (at / length) as f64 * self.seconds + (at % length) as f64 * self.step;
            let piece = if self.piece == 0 { count } else { self.piece as usize };
            self.retire_before = self.number.saturating_sub(1);
            for (i, (track, part)) in [&mut self.current, &mut self.following].into_iter().zip(frames.chunks_mut(piece)).enumerate() {
                let number = self.number + i as u64;
                let at = number * piece as u64;
                let begin = time(at);
                let duration = time(at + part.len() as u64) - begin;
                *track = Track { offset: begin - self.elapsed, duration, start: i * piece, count: part.len(), number };
                for (index, frame) in part.iter_mut().enumerate() {
                    frame.time = (time(at + index as u64) - begin) / duration;
                }
            }
            if self.piece > 0 { next = next.min(time((self.number + 1) * piece as u64)); }
        }
        if next.is_finite() { self.wake = (next - self.elapsed + 0.005).max(0.01); }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LoomReelAsk {
    pub kind: u32,
    pub key_length: u32,
    pub request: u64,
    pub width: u32,
    pub height: u32,
    pub first: u32,
    pub count: u32,
    pub step: u32,
}

const TINTABLE: u32 = 1;
const LOADED: u32 = 2;
pub(crate) const ENDED: u32 = 4;
pub(crate) const FAILED: u32 = 8;
const HELD_BACK: u32 = 16;
const PREVIEW: u32 = 32;

fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub(crate) fn show(element: u64, name: &str, view: View, numbers: &mut [ReelFrame]) -> LoomReel {
    show_at(now(), element, name, view, numbers)
}

fn show_at(now: f64, element: u64, name: &str, view: View, numbers: &mut [ReelFrame]) -> LoomReel {
    STORE.with_borrow_mut(|store| {
        let (width, height) = (view.pixels(view.width), view.pixels(view.height));
        store.clock_at(now, true, view.reduced);
        let reel = store.reel(0, element, name, width, height, view.shown, numbers.len());
        let mut answer = LoomReel { width, height, passes: reel.passes, seconds: reel.seconds, step: reel.step, elapsed: reel.elapsed, piece: reel.piece as u32, number: reel.number, length: reel.length as u32, ..Default::default() };
        if reel.tintable {
            answer.flags |= TINTABLE;
        }
        if reel.is_held_back {
            answer.flags |= HELD_BACK;
        }
        for event in reel.events {
            match event {
                MediaEvent::Loaded { frames } => {
                    answer.flags |= LOADED;
                    answer.total = u32::try_from(frames).unwrap_or(u32::MAX);
                }
                MediaEvent::Ended { frame } => {
                    answer.flags |= ENDED;
                    answer.end_frame = u32::try_from(frame).unwrap_or(u32::MAX);
                }
                MediaEvent::Failed => answer.flags |= FAILED,
                MediaEvent::Looped { .. } | MediaEvent::Reached { .. } => {}
            }
        }
        if let Some(key) = &reel.key {
            if reel.preview.is_some() {
                answer.flags |= PREVIEW;
            }
            for (number, &index) in numbers.iter_mut().zip(reel.frames.iter().chain(&reel.preview)) {
                *number = ReelFrame { picture: store.picture(key, index).map_or(0, |picture| picture.0), time: 0. };
                answer.count += 1;
            }
        }
        answer.plan(name, view, numbers);
        answer
    })
}

pub(crate) fn forget(element: u64) {
    STORE.with_borrow_mut(|store| store.forget_at(now(), 0, element));
}

pub(crate) fn take_ask(key: &mut [u8]) -> LoomReelAsk {
    let Some(ask) = STORE.with_borrow_mut(FrameStore::take_ask) else { return LoomReelAsk::default() };
    let (mut answer, name) = match ask {
        FrameAsk::Open { key } => {
            let request = STORE.with_borrow(|store| store.opening_request(&key)).unwrap_or_default();
            (LoomReelAsk { kind: 1, request, ..Default::default() }, key)
        }
        FrameAsk::Frames { request, frame, first, count, step } => {
            let answer = LoomReelAsk {
                kind: 2,
                request,
                width: frame.width,
                height: frame.height,
                first: first as u32,
                count: count as u32,
                step: step as u32,
                key_length: 0,
            };
            (answer, frame.key)
        }
        FrameAsk::Close { key } => (LoomReelAsk { kind: 3, ..Default::default() }, key),
    };
    let length = name.len().min(key.len());
    key[..length].copy_from_slice(&name.as_bytes()[..length]);
    answer.key_length = length as u32;
    answer
}

pub(crate) fn opened(request: u64, key: &[u8], info: Option<FrameInfo>) {
    let Ok(key) = std::str::from_utf8(key) else { return };
    STORE.with_borrow_mut(|store| {
        if store.opening_request(key) != Some(request) {
            return;
        }
        match info {
            Some(info) => store.opened(key, info),
            None => store.open_failed(key),
        }
    });
}

pub(crate) fn delivered(request: u64, row_bytes: usize, bytes: &[u8], numbers: &mut [u64]) -> bool {
    let mut at = 0;
    STORE.with_borrow_mut(|store| {
        store.deliver_tight(request, row_bytes, bytes, |_, _| {
            let number = NEXT.replace(NEXT.get() + 1);
            *numbers.get_mut(at)? = number;
            at += 1;
            Some(Picture(number))
        })
    })
}

pub(crate) fn failed(request: u64) {
    STORE.with_borrow_mut(|store| store.frames_failed(request));
}

pub(crate) fn released(numbers: &mut [u64]) -> usize {
    RELEASED.with_borrow_mut(|released| {
        let count = released.len().min(numbers.len());
        for (to, from) in numbers.iter_mut().zip(released.drain(..count)) {
            *to = from;
        }
        count
    })
}

const EFFECT: u64 = 1 << 63;

struct Effect {
    number: u64,
    flies: bool,
    is_over: bool,
    shown: Option<(f64, Option<f64>)>,
}

thread_local! {
    static EFFECTS: RefCell<Vec<Effect>> = const { RefCell::new(Vec::new()) };
    static NEXT_EFFECT: Cell<u64> = const { Cell::new(1) };
}

pub(crate) fn draws(name: &str) -> bool {
    loom_runtime::page::effects::draws(name)
}

pub(crate) fn effect_begin(name: &str, flies: bool) -> u64 {
    if !draws(name) {
        return 0;
    }
    start_effect(flies)
}

pub(crate) fn start_effect(flies: bool) -> u64 {
    let number = EFFECT | NEXT_EFFECT.replace(NEXT_EFFECT.get() + 1);
    EFFECTS.with_borrow_mut(|effects| effects.push(Effect { number, flies, is_over: false, shown: None }));
    number
}

pub(crate) fn picture_shown(number: u64, now: f64, length: Option<f64>) {
    EFFECTS.with_borrow_mut(|effects| {
        if let Some(effect) = effects.iter_mut().find(|effect| effect.number == number) {
            effect.shown.get_or_insert((now, length));
        }
    })
}

pub(crate) fn effect_needs_turn(number: u64) -> bool {
    EFFECTS.with_borrow(|effects| effects.iter().any(|effect| effect.number == number && (effect.is_over || effect.shown.is_some())))
}

pub(crate) fn take_picture(number: u64) -> Option<(f64, Option<f64>)> {
    EFFECTS.with_borrow_mut(|effects| effects.iter_mut().find(|effect| effect.number == number)?.shown.take())
}

pub(crate) fn effect_note(number: u64, flags: u32) -> bool {
    EFFECTS.with_borrow_mut(|effects| {
        let Some(effect) = effects.iter_mut().find(|effect| effect.number == number) else { return true };
        effect.is_over |= flags & FAILED != 0 || !effect.flies && flags & ENDED != 0;
        effect.is_over
    })
}

pub(crate) fn effect_end(number: u64) -> bool {
    let known = EFFECTS.with_borrow_mut(|effects| {
        let before = effects.len();
        effects.retain(|effect| effect.number != number);
        effects.len() != before
    });
    if known {
        forget(number);
    }
    known
}

#[cfg(test)]
pub(crate) fn effect_count() -> usize {
    EFFECTS.with_borrow(Vec::len)
}

#[cfg(test)]
pub(crate) fn visible(side: u32) -> View {
    View { width: side.into(), height: side.into(), scale: 1., shown: true, ..View::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_reel_keeps_the_requested_end_and_wakes_after_its_last_pass() {
        let mut frames = [ReelFrame::default(); 4];
        let mut reel = LoomReel { count: 4, length: 4, seconds: 1., step: 0.25, passes: 2, elapsed: 0.25, flags: TINTABLE, ..Default::default() };
        reel.plan("frames:a:tint", visible(8), &mut frames);
        assert_eq!((reel.current.count, reel.current.duration, reel.following.count), (4, 1., 0));
        assert_eq!((reel.rest, reel.repeats, reel.wake, reel.tint), (3, 2., 1.755, true));
        let mut first = LoomReel { rest: 0, ..reel };
        first.plan("frames:a:end=first", visible(8), &mut frames);
        assert_eq!((first.rest, first.tint), (0, false));
        let mut looping = LoomReel { passes: 0, wake: 0., ..first };
        looping.plan("frames:a:loop", visible(8), &mut frames);
        assert_eq!((looping.rest, looping.repeats, looping.wake), (0, f32::INFINITY, 0.));
    }

    #[test]
    fn the_next_piece_wraps_at_the_pass_boundary_and_the_last_can_be_short() {
        let mut frames = [ReelFrame::default(); 4];
        let mut reel = LoomReel { count: 4, length: 5, seconds: 1., step: 0.22, piece: 2, number: 1, elapsed: 0.5, ..Default::default() };
        reel.plan("frames:a:loop", visible(8), &mut frames);
        assert_eq!((reel.current.number * u64::from(reel.piece), reel.following.number * u64::from(reel.piece), reel.following.offset + reel.elapsed), (2, 4, 0.88));
        assert!((reel.following.duration - 0.34).abs() < 1e-12);
        assert_eq!(reel.wake, 0.385);
        let mut last = LoomReel { count: 1, length: 5, seconds: 1., step: 0.22, piece: 2, number: 2, elapsed: 0.999, passes: 1, ..Default::default() };
        last.plan("frames:a:once", visible(8), &mut frames);
        assert_eq!((last.current.count, last.following.count, last.wake), (1, 0, 0.01));
        let mut waiting = LoomReel { flags: HELD_BACK, ..Default::default() };
        waiting.plan("frames:a", visible(8), &mut frames);
        assert_eq!((waiting.current.count, waiting.wake), (0, 0.255));
    }

    #[test]
    fn a_panel_reopened_before_its_files_arrive_shows_every_picture() {
        let mut key = [0; 64];
        let mut pictures = [ReelFrame::default(); 8];
        let info = FrameInfo { width: 64, height: 64, frames: 8, rate: 30, tintable: false };
        let names: Vec<_> = (0..100).map(|i| format!("frames:k{i}:{}:tint", if i < 8 { "still" } else { "loop" })).collect();
        let mut first = Vec::new();
        for (i, name) in names.iter().enumerate() {
            assert_eq!(show(i as u64, name, visible(60), &mut pictures).count, 0);
            let ask = take_ask(&mut key);
            assert_eq!(ask.kind, 1);
            first.push((key[..ask.key_length as usize].to_vec(), ask.request));
        }
        opened(first[0].1, &first[0].0, None);
        for i in 1..100 {
            forget(i);
        }
        for _ in 1..100 {
            assert_eq!(take_ask(&mut key).kind, 3);
        }
        for (i, name) in names.iter().enumerate() {
            show(100 + i as u64, name, visible(60), &mut pictures);
        }
        forget(0);
        opened(first[1].1, &first[1].0, None);
        let mut late = None;
        for _ in 0..5 {
            loop {
                let ask = take_ask(&mut key);
                let id = &key[..ask.key_length as usize];
                match ask.kind {
                    0 => break,
                    1 if id == b"k99" => late = Some(ask.request),
                    1 => opened(ask.request, id, Some(info)),
                    2 => assert!(delivered(ask.request, 240, &vec![255; 240 * 60 * ask.count as usize], &mut [0; 8])),
                    _ => panic!("unexpected close"),
                }
            }
            for (i, name) in names.iter().enumerate() {
                show(100 + i as u64, name, visible(60), &mut pictures);
            }
            if let Some(request) = late.take() {
                opened(request, b"k99", Some(info));
            }
        }
        let mut blank = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let reel = show(100 + i as u64, name, visible(60), &mut pictures);
            if reel.count == 0 || pictures[..reel.count as usize].iter().any(|frame| frame.picture == 0) {
                blank.push(i);
            }
            forget(100 + i as u64);
        }
        assert!(blank.is_empty(), "blank cells {blank:?}");
    }

    #[test]
    fn a_loop_reaches_the_host_as_numbers_and_leaves_as_released_ones() {
        let (mut key, mut numbers, mut reel) = ([0; 64], [ReelFrame::default(); 16], LoomReel::default());
        let mut taken = Vec::new();
        for _ in 0..8 {
            reel = show(7, "frames:a:loop", visible(8), &mut numbers);
            if taken.len() == 4 {
                assert_eq!(reel.count, 1);
                assert_eq!(numbers[0].picture, taken[0]);
                assert_eq!(reel.flags, TINTABLE | PREVIEW);
                assert_eq!(reel.seconds, 0.);
            }
            let ask = take_ask(&mut key);
            match ask.kind {
                1 => opened(ask.request, &key[..ask.key_length as usize], Some(FrameInfo { width: 8, height: 8, frames: 6, rate: 30, tintable: true })),
                2 => {
                    let mut made = [0; 4];
                    assert!(delivered(ask.request, 32, &vec![0; 256 * ask.count as usize], &mut made));
                    taken.extend(made.into_iter().filter(|&number| number != 0));
                }
                _ => break,
            }
        }
        assert_eq!((reel.count, reel.passes, reel.flags), (6, 0, TINTABLE | LOADED));
        assert_eq!(numbers[..6].iter().map(|frame| frame.picture).collect::<Vec<_>>(), taken);
        forget(7);
        assert_eq!(released(&mut [0; 16]), 0, "a loop stays while there is room");
    }

    fn settle(number: u64, name: &str, info: Option<FrameInfo>) -> (LoomReel, Vec<u32>) {
        let (mut key, mut numbers, mut reel, mut asks) = ([0; 64], [ReelFrame::default(); 16], LoomReel::default(), Vec::new());
        for _ in 0..8 {
            reel = show(number, name, visible(8), &mut numbers);
            let ask = take_ask(&mut key);
            asks.push(ask.kind);
            match ask.kind {
                1 => opened(ask.request, &key[..ask.key_length as usize], info),
                2 => {
                    let mut made = [0; 8];
                    assert!(delivered(ask.request, 32, &vec![0; 256 * ask.count as usize], &mut made[..ask.count as usize]));
                }
                _ => break,
            }
        }
        (reel, asks)
    }

    #[test]
    fn an_effect_named_by_frames_asks_the_frame_source_and_not_the_host() {
        let number = effect_begin("frames:a:once", false);
        assert!(number & EFFECT != 0 && draws("frames:a:once"));
        let (reel, asks) = settle(number, "frames:a:once", Some(FrameInfo { width: 8, height: 8, frames: 6, rate: 30, tintable: false }));
        assert_eq!((asks[0], reel.count > 0, effect_count()), (1, true, 1));
        assert!(effect_end(number));
    }

    #[test]
    fn other_effect_names_stay_with_the_host() {
        for name in ["sticker:7", "effect:9", "", "frames", "frames:", "x", "lottie:frames:a"] {
            assert_eq!((effect_begin(name, false), draws(name)), (0, false), "{name}");
        }
        let mut key = [0; 64];
        assert_eq!((effect_count(), take_ask(&mut key).kind), (0, 0));
        assert!(effect_note(0, 0) && !effect_end(0));
    }

    #[test]
    fn an_effect_with_an_unknown_key_draws_nothing_and_is_over() {
        let number = effect_begin("frames:gone:once", false);
        assert!(!effect_note(number, 0));
        let (reel, _) = settle(number, "frames:gone:once", None);
        assert_eq!((reel.count, reel.flags & FAILED), (0, FAILED));
        assert!(effect_note(number, reel.flags) && effect_note(number, 0));
        assert!(effect_end(number) && !effect_end(number));
    }

    #[test]
    fn a_flight_lasts_past_the_end_of_its_frames_and_frees_its_registration() {
        let (flight, played) = (effect_begin("frames:a:loop", true), effect_begin("frames:a:once", false));
        assert_ne!(flight, played);
        assert_eq!((effect_note(flight, ENDED), effect_note(played, ENDED), effect_note(flight, FAILED)), (false, true, true));
        settle(flight, "frames:a:loop", Some(FrameInfo { width: 8, height: 8, frames: 6, rate: 30, tintable: false }));
        let mut numbers = [ReelFrame::default(); 16];
        let later = now() + 0.1;
        assert!(show_at(later, flight, "frames:a:loop", visible(8), &mut numbers).elapsed > 0.05);
        assert!(effect_end(flight) && effect_end(played) && !effect_end(flight));
        assert_eq!(effect_count(), 0);
        assert!(show_at(later, flight, "frames:a:loop", visible(8), &mut numbers).elapsed < 0.01, "the store has forgotten the flight");
    }

    fn walk(element: u64, name: &str, side: u32, frames: usize, wanted: usize) -> Vec<u64> {
        let (mut key, mut numbers) = ([0; 64], vec![ReelFrame::default(); 1024]);
        let mut made_for = std::collections::HashMap::new();
        let mut seen = Vec::new();
        let mut number = 0;
        while seen.len() < wanted {
            let now = 1. + seen.len() as f64 / 30. + if number > 0 { 1. / 60. } else { 0. };
            let reel = loop {
                let reel = show_at(now, element, name, visible(side), &mut numbers);
                let mut asked = false;
                loop {
                    let ask = take_ask(&mut key);
                    match ask.kind {
                        0 => break,
                        1 => opened(ask.request, &key[..ask.key_length as usize], Some(FrameInfo { width: side, height: side, frames, rate: 30, tintable: false })),
                        2 => {
                            let mut made = [0; 4];
                            let size = (side * side * 4) as usize;
                            assert!(delivered(ask.request, side as usize * 4, &vec![0; size * ask.count as usize], &mut made));
                            for (at, &picture) in made.iter().take(ask.count as usize).enumerate() {
                                made_for.insert(picture, u64::from(ask.first + at as u32 * ask.step));
                            }
                        }
                        _ => {}
                    }
                    asked = true;
                }
                if !asked {
                    break reel;
                }
            };
            assert!(reel.count > 0 && reel.seconds > 0., "{name} {side}: stands");
            let shown = numbers[..reel.count as usize].iter().map(|frame| made_for[&frame.picture]);
            if reel.piece == 0 {
                return shown.cycle().take(wanted).collect();
            }
            seen.extend(shown.take(reel.piece as usize));
            number += 1;
        }
        seen.truncate(wanted);
        seen
    }

    #[test]
    fn a_loaded_reel_runs_without_a_page_revision_and_rests_after_scrolling_away() {
        let name = "frames:clip:once";
        let mut key = [0; 64];
        let mut frames = [ReelFrame::default(); 16];
        let mut view = visible(8);
        let waiting = show_at(1., 8, name, view, &mut frames);
        assert_eq!((waiting.count, waiting.outline.kind, waiting.wake), (0, 2, 0.));
        let ask = take_ask(&mut key);
        opened(ask.request, b"clip", Some(FrameInfo { width: 8, height: 8, frames: 4, rate: 4, tintable: false }));
        show_at(1., 8, name, view, &mut frames);
        let ask = take_ask(&mut key);
        assert!(delivered(ask.request, 32, &[0; 1024], &mut [0; 4]));
        let start = show_at(1., 8, name, view, &mut frames);
        assert_eq!((start.current.count, start.rest, start.wake, start.repeats), (4, 3, 1.005, 1.));
        assert_eq!(frames[..4].iter().map(|f| f.time).collect::<Vec<_>>(), [0., 0.25, 0.5, 0.75]);
        view.installed = start.installation;
        view.same_source = true;
        assert!(show_at(1.1, 8, name, view, &mut frames).reuse);
        view.shown = false;
        let hidden = show_at(1.3, 8, name, view, &mut frames);
        assert!(!hidden.reuse && hidden.cancel_outline);
        assert_eq!((hidden.count, hidden.current.count, hidden.wake), (1, 0, 0.));
        assert_eq!(show_at(3., 8, name, view, &mut frames).flags & ENDED, 0);
        view.shown = true;
        let resumed = show_at(4., 8, name, view, &mut frames);
        assert_eq!((resumed.current.count, resumed.flags & ENDED, resumed.end_frame), (0, ENDED, 3));
        assert_eq!(show_at(4.1, 8, name, view, &mut frames).flags & ENDED, 0);
        forget(8);
    }

    #[test]
    fn pieces_span_pass_boundaries_and_keep_the_previous_piece_until_the_next() {
        let mut frames = [ReelFrame { picture: 7, time: 0. }; 4];
        let mut reel = LoomReel {
            count: 4, piece: 2, number: 2, length: 3, seconds: 1., step: 0.4, elapsed: 1.5,
            ..LoomReel::default()
        };
        reel.plan("frames:a:loop", visible(8), &mut frames);
        assert_eq!((reel.current.number, reel.following.number, reel.retire_before), (2, 3, 1));
        assert_eq!((reel.current.start, reel.following.start), (0, 2));
        assert!((reel.current.offset + 0.1).abs() < 1e-6);
        assert!((reel.current.duration - 0.6).abs() < 1e-6);
        assert!((frames[1].time - 2. / 3.).abs() < 1e-6);
        assert_eq!((reel.following.offset, reel.wake), (0.5, 0.505));
        assert!(reel.repeats.is_infinite());
    }

    #[test]
    fn outlines_follow_motion_size_and_source_changes() {
        let mut view = visible(24);
        let waiting = |view: View, name| {
            let mut reel = LoomReel { width: view.pixels(view.width), height: view.pixels(view.height), ..LoomReel::default() };
            reel.plan(name, view, &mut []);
            reel
        };
        let name = "frames:new:still:keep";
        let small = waiting(view, name);
        assert_eq!((small.outline.kind, small.outline.radius, small.outline.seconds), (2, 4., 1.5));
        view.width = 56.;
        let wide = waiting(view, name);
        assert_eq!((wide.outline.kind, wide.outline.length, wide.outline.to), (3, 752., 216.));
        view.reduced = true;
        assert_eq!(waiting(view, name).outline.kind, 1);
        view.changed = true;
        view.installed.first = 3;
        let kept = waiting(view, name);
        assert!(!kept.clear && kept.outline.kind == 0);
        assert!(waiting(view, "frames:new:still").clear);
        view.installed.first = 0;
        view.width = 2048.5;
        assert_eq!(waiting(view, name).outline.kind, 0);
        assert_eq!(view.pixels(f64::NAN), u32::MAX);
        assert_eq!(view.pixels(-1.), 1);
        assert_eq!(view.pixels(2.5), 3);
    }

    #[test]
    fn every_frame_of_a_long_loop_reaches_the_host_in_order() {
        assert_eq!(walk(11, "frames:long:loop", 8, 1025, 1100), (0..1100).map(|position| position % 1025).collect::<Vec<_>>());
    }

    #[test]
    fn every_frame_of_a_large_loop_reaches_the_host_in_order() {
        assert_eq!(walk(12, "frames:large:loop", 1280, 6, 14), (0..14).map(|position| position % 6).collect::<Vec<_>>());
    }
}
