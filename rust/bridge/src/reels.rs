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
#[derive(Default)]
pub struct LoomReelTrack {
    pub first: u64,
    pub count: u32,
    pub start: f64,
    pub duration: f64,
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
    pub current: LoomReelTrack,
    pub next: LoomReelTrack,
    pub still: u32,
    pub repeats: f32,
    pub wake: f64,
    pub retry: f64,
    pub tint: bool,
}

impl LoomReel {
    fn time(&self, position: u64) -> f64 {
        let length = u64::from(self.length);
        (position / length) as f64 * self.seconds + (position % length) as f64 * self.step
    }

    fn track(&self, first: u64, count: u32) -> LoomReelTrack {
        let start = self.time(first);
        LoomReelTrack { first, count, start, duration: self.time(first + u64::from(count)) - start }
    }

    fn plan(&mut self, name: &str) {
        let wake = |delay: f64| (delay + 0.005).max(0.01);
        if self.flags & HELD_BACK != 0 {
            self.retry = wake(0.25);
        }
        if self.count == 0 {
            return;
        }
        self.tint = self.flags & TINTABLE != 0 && name.split(':').any(|part| part == "tint");
        if self.seconds <= 0. || self.length == 0 {
            return;
        }
        let end = if self.passes == 0 { f64::INFINITY } else { self.seconds * f64::from(self.passes) - self.elapsed };
        if self.piece > 0 {
            let first = self.number * u64::from(self.piece);
            let next = first + u64::from(self.piece);
            self.current = self.track(first, self.count.min(self.piece));
            if self.count > self.piece {
                self.next = self.track(next, self.count - self.piece);
            }
            self.wake = wake((self.time(next) - self.elapsed).min(end));
        } else {
            if end.is_finite() {
                self.wake = wake(end);
            }
            if self.count > 1 {
                self.current = self.track(0, self.count);
                self.repeats = if self.passes == 0 { f32::INFINITY } else { self.passes as f32 };
                if self.passes > 0 && !name.split(':').any(|part| part == "end=first") {
                    self.still = self.count - 1;
                }
            }
        }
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

pub(crate) fn show(element: u64, name: &str, width: u32, height: u32, is_shown: bool, is_reduced: bool, numbers: &mut [u64]) -> LoomReel {
    show_at(now(), element, name, width, height, is_shown, is_reduced, numbers)
}

fn show_at(now: f64, element: u64, name: &str, width: u32, height: u32, is_shown: bool, is_reduced: bool, numbers: &mut [u64]) -> LoomReel {
    STORE.with_borrow_mut(|store| {
        store.clock_at(now, true, is_reduced);
        let reel = store.reel(0, element, name, width, height, is_shown, numbers.len());
        let mut answer = LoomReel { passes: reel.passes, seconds: reel.seconds, step: reel.step, elapsed: reel.elapsed, piece: reel.piece as u32, number: reel.number, length: reel.length as u32, ..Default::default() };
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
                *number = store.picture(key, index).map_or(0, |picture| picture.0);
                answer.count += 1;
            }
        }
        answer.plan(name);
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
mod tests {
    use super::*;

    #[test]
    fn a_whole_reel_keeps_the_requested_end_and_wakes_after_its_last_pass() {
        let mut reel = LoomReel { count: 4, length: 4, seconds: 1., step: 0.25, passes: 2, elapsed: 0.25, flags: TINTABLE, ..Default::default() };
        reel.plan("frames:a:tint");
        assert_eq!((reel.current.count, reel.current.duration, reel.next.count), (4, 1., 0));
        assert_eq!((reel.still, reel.repeats, reel.wake, reel.tint), (3, 2., 1.755, true));
        let mut first = LoomReel { still: 0, ..reel };
        first.plan("frames:a:end=first");
        assert_eq!((first.still, first.tint), (0, false));
        let mut looping = LoomReel { passes: 0, wake: 0., ..first };
        looping.plan("frames:a:loop");
        assert_eq!((looping.still, looping.repeats, looping.wake), (0, f32::INFINITY, 0.));
    }

    #[test]
    fn the_next_piece_wraps_at_the_pass_boundary_and_the_last_can_be_short() {
        let mut reel = LoomReel { count: 4, length: 5, seconds: 1., step: 0.22, piece: 2, number: 1, elapsed: 0.5, ..Default::default() };
        reel.plan("frames:a:loop");
        assert_eq!((reel.current.first, reel.next.first, reel.next.start), (2, 4, 0.88));
        assert!((reel.next.duration - 0.34).abs() < 1e-12);
        assert_eq!(reel.wake, 0.385);
        let mut last = LoomReel { count: 1, length: 5, seconds: 1., step: 0.22, piece: 2, number: 2, elapsed: 0.999, passes: 1, ..Default::default() };
        last.plan("frames:a:once");
        assert_eq!((last.current.count, last.next.count, last.wake), (1, 0, 0.01));
        let mut waiting = LoomReel { flags: HELD_BACK, ..Default::default() };
        waiting.plan("frames:a");
        assert_eq!((waiting.current.count, waiting.wake, waiting.retry), (0, 0., 0.255));
    }

    #[test]
    fn a_panel_reopened_before_its_files_arrive_shows_every_picture() {
        let mut key = [0; 64];
        let mut pictures = [0; 8];
        let info = FrameInfo { width: 64, height: 64, frames: 8, rate: 30, tintable: false };
        let names: Vec<_> = (0..100).map(|i| format!("frames:k{i}:{}:tint", if i < 8 { "still" } else { "loop" })).collect();
        let mut first = Vec::new();
        for (i, name) in names.iter().enumerate() {
            assert_eq!(show(i as u64, name, 60, 60, true, false, &mut pictures).count, 0);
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
            show(100 + i as u64, name, 60, 60, true, false, &mut pictures);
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
                    2 => assert!(delivered(ask.request, 240, &vec![255; 240 * 60 * ask.count as usize], &mut pictures)),
                    _ => panic!("unexpected close"),
                }
            }
            for (i, name) in names.iter().enumerate() {
                show(100 + i as u64, name, 60, 60, true, false, &mut pictures);
            }
            if let Some(request) = late.take() {
                opened(request, b"k99", Some(info));
            }
        }
        let mut blank = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let reel = show(100 + i as u64, name, 60, 60, true, false, &mut pictures);
            if reel.count == 0 || pictures[..reel.count as usize].contains(&0) {
                blank.push(i);
            }
            forget(100 + i as u64);
        }
        assert!(blank.is_empty(), "blank cells {blank:?}");
    }

    #[test]
    fn a_loop_reaches_the_host_as_numbers_and_leaves_as_released_ones() {
        let (mut key, mut numbers, mut reel) = ([0; 64], [0; 16], LoomReel::default());
        let mut taken = Vec::new();
        for _ in 0..8 {
            reel = show(7, "frames:a:loop", 8, 8, true, false, &mut numbers);
            if taken.len() == 4 {
                assert_eq!(reel.count, 1);
                assert_eq!(numbers[0], taken[0]);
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
        assert_eq!(numbers[..6], taken[..]);
        forget(7);
        assert_eq!(released(&mut numbers), 0, "a loop stays while there is room");
    }

    fn settle(number: u64, name: &str, info: Option<FrameInfo>) -> (LoomReel, Vec<u32>) {
        let (mut key, mut numbers, mut reel, mut asks) = ([0; 64], [0; 16], LoomReel::default(), Vec::new());
        for _ in 0..8 {
            reel = show(number, name, 8, 8, true, false, &mut numbers);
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
        let mut numbers = [0; 16];
        let later = now() + 0.1;
        assert!(show_at(later, flight, "frames:a:loop", 8, 8, true, false, &mut numbers).elapsed > 0.05);
        assert!(effect_end(flight) && effect_end(played) && !effect_end(flight));
        assert_eq!(effect_count(), 0);
        assert!(show_at(later, flight, "frames:a:loop", 8, 8, true, false, &mut numbers).elapsed < 0.01, "the store has forgotten the flight");
    }

    fn walk(element: u64, name: &str, side: u32, frames: usize, wanted: usize) -> Vec<u64> {
        let (mut key, mut numbers) = ([0; 64], vec![0; 1024]);
        let mut made_for = std::collections::HashMap::new();
        let mut seen = Vec::new();
        let mut number = 0;
        while seen.len() < wanted {
            let now = 1. + seen.len() as f64 / 30. + if number > 0 { 1. / 60. } else { 0. };
            let reel = loop {
                let reel = show_at(now, element, name, side, side, true, false, &mut numbers);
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
            let shown = numbers[..reel.count as usize].iter().map(|picture| made_for[picture]);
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
    fn every_frame_of_a_long_loop_reaches_the_host_in_order() {
        assert_eq!(walk(11, "frames:long:loop", 8, 1025, 1100), (0..1100).map(|position| position % 1025).collect::<Vec<_>>());
    }

    #[test]
    fn every_frame_of_a_large_loop_reaches_the_host_in_order() {
        assert_eq!(walk(12, "frames:large:loop", 1280, 6, 14), (0..14).map(|position| position % 6).collect::<Vec<_>>());
    }
}
