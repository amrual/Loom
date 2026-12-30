use super::{Loop, LoopPart, Rgba, finite::Tracks};
use crate::{
    controls::{
        Point,
        token_input::{TokenChipState, TokenState},
        token_motion::{self as motion, FADE, SHAKE, SMALL},
        tokens::Scroll,
    },
    model::Frame,

};

const FLASH: f64 = 0.7;
const FLASH_HOLD: f64 = 0.64;

#[derive(Clone, Debug, PartialEq)]
pub struct TokenChip {
    pub id: i64,
    pub part: u32,
    pub title: String,
    pub frame: Frame,
    pub chosen: bool,
    pub failed: bool,
    pub leaving: bool,
    pub scale: f64,
    pub pose: Option<Loop>,
    pub shake: Option<Loop>,
    pub clear: Option<Loop>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TokenFieldSample {
    pub bare: bool,
    pub background: Rgba,
    pub size: [f64; 2],
    pub content: f64,
    pub offset: f64,
    pub chips: Vec<TokenChip>,
    pub hint: String,
    pub hint_area: Frame,
    pub hint_opacity: f64,
    pub hint_pose: Option<Loop>,
    pub knob: Option<(Frame, Loop)>,
    pub grows: [Option<Loop>; 2],
    pub shakes: u32,
}

#[derive(Clone, Copy)]
struct Travel {
    from: [f64; 2],
    start: f64,
    reduced: bool,
}

impl Travel {
    fn at(self, to: [f64; 2], now: f64) -> [f64; 2] {
        motion::travel(self.from, to, now - self.start, self.reduced)
    }

    fn duration(self) -> f64 {
        motion::travel_curve(self.reduced).duration
    }

    fn is_over(self, now: f64) -> bool {
        now >= self.start + self.duration()
    }

    fn put(self, to: [f64; 2], tracks: &mut Tracks) {
        for (axis, path) in [5, 6].into_iter().enumerate() {
            if self.from[axis] != to[axis] {
                tracks.scalar(path, self.start, self.duration(), 2., |elapsed| {
                    motion::travel(self.from, to, elapsed, self.reduced)[axis] - to[axis]
                });
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Fade {
    start: f64,
    opacity: f64,
    scale: f64,
    pops: bool,
}

impl Fade {
    fn scaling(self, leaving: bool) -> f64 {
        if self.pops && !leaving { motion::spring().duration } else { FADE }
    }

    fn is_over(self, now: f64, leaving: bool) -> bool {
        now >= self.start + self.scaling(leaving)
    }
}

struct Kept {
    id: i64,
    part: u32,
    title: String,
    frame: Frame,
    chosen: bool,
    failed: bool,
    travel: Option<Travel>,
    fade: Option<Fade>,
    shake: Option<f64>,
}

impl Kept {
    fn new(chip: &TokenChipState<'_>, fade: Option<Fade>) -> Self {
        Self {
            id: chip.id,
            part: chip.part,
            title: chip.title.to_owned(),
            frame: chip.frame,
            chosen: chip.chosen,
            failed: chip.failed,
            travel: None,
            fade,
            shake: None,
        }
    }

    fn position(&self, now: f64) -> [f64; 2] {
        let to = [self.frame.x, self.frame.y];
        self.travel.map_or(to, |travel| travel.at(to, now))
    }

    fn appearance(&self, now: f64) -> (f64, f64) {
        let Some(fade) = self.fade else { return (1., 1.) };
        let elapsed = now - fade.start;
        let scale = if fade.pops { motion::scale(fade.scale, false, elapsed) } else { 1. };
        (scale, motion::opacity(fade.opacity, false, elapsed))
    }

    fn sample(&self, leaving: bool) -> TokenChip {
        let mut pose = Tracks::default();
        let mut clear = Tracks::default();
        if let Some(travel) = self.travel {
            travel.put([self.frame.x, self.frame.y], &mut pose);
        }
        if let Some(fade) = self.fade {
            let opacity = |elapsed| motion::opacity(fade.opacity, leaving, elapsed);
            pose.scalar(0, fade.start, FADE, 255., opacity);
            if fade.pops {
                pose.scalar(1, fade.start, fade.scaling(leaving), self.frame.width, |elapsed| {
                    motion::scale(fade.scale, leaving, elapsed)
                });
            }
            if !leaving {
                clear.scalar(0, fade.start, FADE, 255., opacity);
            }
        }
        let mut shake = Tracks::default();
        if let Some(start) = self.shake {
            shake.scalar(5, start, SHAKE, 3., |elapsed| motion::shake(elapsed.min(SHAKE - 1e-9)).unwrap_or(0.));
        }
        TokenChip {
            id: self.id,
            part: self.part,
            title: self.title.clone(),
            frame: self.frame,
            chosen: self.chosen,
            failed: self.failed,
            leaving,
            scale: if leaving && self.fade.is_some_and(|fade| fade.pops) { SMALL } else { 1. },
            pose: play(pose),
            shake: play(shake),
            clear: play(clear),
        }
    }
}

fn play(tracks: Tracks) -> Option<Loop> {
    (!tracks.rows.is_empty()).then(|| tracks.play(LoopPart::Turn))
}

#[derive(Clone, Copy, Default)]
struct Grow {
    from: f64,
    to: f64,
    start: f64,
}

impl Grow {
    fn at(self, now: f64) -> f64 {
        motion::mix(self.from, self.to, motion::ease().progress(now - self.start))
    }

    fn follow(&mut self, to: f64, animated: bool, now: f64) {
        if self.to != to {
            *self = Self { from: if animated { self.at(now) } else { to }, to, start: now };
        } else if now >= self.start + FADE {
            self.from = to;
        }
    }

    fn sample(self, width: f64) -> Option<Loop> {
        let mut tracks = Tracks::default();
        if self.from != self.to {
            tracks.sample(19, self.start, FADE, 1., |elapsed| [width, self.at(self.start + elapsed)]);
        }
        play(tracks)
    }
}

#[derive(Default)]
pub(crate) struct TokenMemory {
    pub(crate) instance: u32,
    width: Option<f64>,
    chips: Vec<Kept>,
    leaving: Vec<Kept>,
    heights: [Grow; 2],
    hint_at: [f64; 2],
    hint_travel: Option<Travel>,
    hint_opacity: f64,
    hint_fade: Option<(f64, f64)>,
    offset: f64,
    flashed: Option<f64>,
    failed: Vec<i64>,
    pub(crate) sample: TokenFieldSample,
}

impl TokenMemory {
    pub(crate) fn update(&mut self, state: &TokenState<'_>, time: Option<f64>, reduced: bool) -> Option<f64> {
        let now = time.unwrap_or(0.);
        let first = self.width.is_none();
        let animated = time.is_some() && self.width == Some(state.size.width);
        self.width = Some(state.size.width);
        self.settle(now);
        self.follow_chips(state, animated, now, reduced);
        if self.failed != state.failed {
            self.failed = state.failed.to_vec();
            let mut shakes = false;
            for chip in self.chips.iter_mut().filter(|chip| chip.failed && time.is_some()) {
                chip.shake = Some(now);
                shakes = true;
            }
            self.sample.shakes = self.sample.shakes.wrapping_add(u32::from(shakes));
        }
        self.follow_hint(state, animated, now);
        for (grow, height) in self.heights.iter_mut().zip([state.size.height, state.content]) {
            grow.follow(height, animated, now);
        }
        if time.is_some() && !first && self.offset != state.offset {
            self.flashed = Some(now);
        }
        self.offset = state.offset;
        let scroll = Scroll {
            offset: state.offset,
            content: state.content,
            size: Point { x: state.size.width, y: state.size.height },
        };
        if !scroll.overflows() || !animated && !first {
            self.flashed = None;
        }
        let [field, content] = self.heights;
        let sample = &mut self.sample;
        sample.size = [state.size.width, state.size.height];
        sample.content = state.content;
        sample.offset = state.offset;
        sample.grows = [field.sample(state.size.width), content.sample(state.size.width)];
        sample.chips.clear();
        sample.chips.extend(self.leaving.iter().map(|chip| chip.sample(true)));
        sample.chips.extend(self.chips.iter().map(|chip| chip.sample(false)));
        sample.knob = self.flashed.zip(scroll.knob()).map(|(start, frame)| (frame, flash(start)));
        state.hint.clone_into(&mut sample.hint);
        sample.hint_area = state.hint_area;
        sample.hint_opacity = if state.is_empty { self.hint_opacity } else { 0. };
        let mut hint = Tracks::default();
        if let Some(travel) = self.hint_travel {
            travel.put(self.hint_at, &mut hint);
        }
        if let Some((from, start)) = self.hint_fade.filter(|_| state.is_empty) {
            let to = self.hint_opacity;
            hint.scalar(0, start, FADE, 255., |elapsed| motion::mix(from, to, motion::ease().progress(elapsed)));
        }
        sample.hint_pose = play(hint);
        let chips = sample.chips.iter().flat_map(|chip| [&chip.pose, &chip.shake, &chip.clear]);
        let knob = sample.knob.as_ref().map(|knob| &knob.1);
        let loops = chips.chain(&sample.grows).chain([&sample.hint_pose]).flatten().chain(knob);
        loops.filter_map(Loop::cleanup).reduce(f64::max)
    }

    fn settle(&mut self, now: f64) {
        self.leaving.retain(|chip| chip.fade.is_some_and(|fade| !fade.is_over(now, true)));
        for chip in &mut self.chips {
            chip.travel = chip.travel.filter(|travel| !travel.is_over(now));
            chip.fade = chip.fade.filter(|fade| !fade.is_over(now, false));
            chip.shake = chip.shake.filter(|&start| now < start + SHAKE);
        }
        for chip in &mut self.leaving {
            chip.travel = chip.travel.filter(|travel| !travel.is_over(now));
            chip.shake = chip.shake.filter(|&start| now < start + SHAKE);
        }
        self.hint_travel = self.hint_travel.filter(|travel| !travel.is_over(now));
        self.hint_fade = self.hint_fade.filter(|fade| now < fade.1 + FADE);
        self.flashed = self.flashed.filter(|&start| now < start + FLASH);
    }

    fn follow_chips(&mut self, state: &TokenState<'_>, animated: bool, now: f64, reduced: bool) {
        let mut old: Vec<_> = std::mem::take(&mut self.chips).into_iter().map(Some).collect();
        let places: crate::hashing::Map<_, _> = old.iter().enumerate().filter_map(|(at, chip)| {
            chip.as_ref().map(|chip| ((chip.id, chip.part), at))
        }).collect();
        let entrance = Fade { start: now, opacity: 0., scale: SMALL, pops: !reduced };
        for chip in &state.chips {
            let kept = places.get(&(chip.id, chip.part)).and_then(|&at| old[at].take());
            let Some(mut kept) = kept else {
                self.chips.push(Kept::new(chip, animated.then_some(entrance)));
                continue;
            };
            if (kept.frame.x, kept.frame.y) != (chip.frame.x, chip.frame.y) {
                kept.travel = animated.then(|| Travel { from: kept.position(now), start: now, reduced });
            }
            kept.frame = chip.frame;
            chip.title.clone_into(&mut kept.title);
            (kept.chosen, kept.failed) = (chip.chosen, chip.failed);
            self.chips.push(kept);
        }
        if !animated {
            self.leaving.clear();
            return;
        }
        for mut chip in old.into_iter().flatten() {
            let (scale, opacity) = chip.appearance(now);
            chip.fade = Some(Fade { start: now, opacity, scale, pops: !reduced });
            chip.failed = state.failed.contains(&chip.id);
            self.leaving.push(chip);
        }
    }

    fn follow_hint(&mut self, state: &TokenState<'_>, animated: bool, now: f64) {
        let at = [state.hint_area.x, state.hint_area.y];
        let opacity = if state.chips.is_empty() { 1. } else { 0. };
        if at != self.hint_at {
            let from = self.hint_travel.map_or(self.hint_at, |travel| travel.at(self.hint_at, now));
            self.hint_travel = animated.then_some(Travel { from, start: now, reduced: true });
            self.hint_at = at;
        }
        if opacity != self.hint_opacity {
            let from = self.hint_fade.map_or(self.hint_opacity, |(from, start)| {
                motion::mix(from, self.hint_opacity, motion::ease().progress(now - start))
            });
            self.hint_fade = animated.then_some((from, now));
            self.hint_opacity = opacity;
        }
    }
}

fn flash(start: f64) -> Loop {
    let row = |time, opacity| [8., time, opacity, 0., 0., 1., 1.];
    let tracks = Tracks {
        rows: vec![[7., 0., 3., start, FLASH, 0., 1.], row(0., 1.), row(FLASH_HOLD, 1.), row(1., 0.)],
        end: start + FLASH,
        entrance: false,
    };
    tracks.play(LoopPart::Turn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::box_model::Size;

    const WIDTH: f64 = 300.;

    fn state<'a>(chips: &[(i64, f64)], failed: &'a [i64], offset: f64, content: f64, width: f64) -> TokenState<'a> {
        let chips = chips.iter().map(|&(id, x)| TokenChipState {
            id,
            part: id as u32,
            title: "A",
            frame: Frame { x, y: 4., width: 74., height: 22. },
            chosen: false,
            failed: failed.contains(&id),
        });
        TokenState {
            chips: chips.collect(),
            failed,
            size: Size { width, height: content.min(108.) },
            content,
            offset,
            editor: Frame::default(),
            hint: "Find",
            hint_area: Frame { x: 11., y: 7., width: 40., height: 16. },
            is_empty: true,
            enabled: true,
        }
    }

    #[test]
    fn a_first_draw_moves_nothing_but_shakes_the_failed() {
        let mut memory = TokenMemory::default();
        let end = memory.update(&state(&[(1, 5.), (2, 84.)], &[2], 0., 30., WIDTH), Some(1.), false);
        let [first, second] = memory.sample.chips.as_slice() else { panic!("two chips") };
        assert!(first.pose.is_none() && first.shake.is_none() && first.clear.is_none());
        assert!(second.pose.is_none() && second.shake.is_some());
        assert_eq!((memory.sample.shakes, end), (1, Some(1. + SHAKE)));
    }

    #[test]
    fn nothing_moves_without_a_clock_or_after_a_new_width() {
        let mut memory = TokenMemory::default();
        memory.update(&state(&[(1, 5.)], &[], 0., 30., WIDTH), None, false);
        assert_eq!(memory.update(&state(&[(2, 84.)], &[2], 0., 56., WIDTH), None, false), None);
        assert_eq!((memory.sample.chips.len(), memory.sample.shakes), (1, 0));
        assert_eq!(memory.update(&state(&[(3, 5.)], &[2], 0., 30., 200.), Some(2.), false), None);
        assert_eq!(memory.sample.chips.len(), 1);
    }

    #[test]
    fn a_chip_removed_while_it_appears_leaves_from_what_is_shown() {
        let mut memory = TokenMemory::default();
        memory.update(&state(&[], &[], 0., 30., WIDTH), Some(1.), false);
        memory.update(&state(&[(1, 5.)], &[], 0., 30., WIDTH), Some(1.), false);
        memory.update(&state(&[], &[], 0., 30., WIDTH), Some(1.05), false);
        let kept = &memory.leaving[0];
        let fade = kept.fade.unwrap();
        assert_eq!((fade.opacity, fade.scale), (motion::opacity(0., false, 1.05 - 1.), motion::scale(SMALL, false, 1.05 - 1.)));
        assert!(memory.sample.chips[0].leaving && memory.sample.hint_pose.is_some());
        assert_eq!(memory.update(&state(&[], &[], 0., 30., WIDTH), Some(2.), false), None);
        assert!(memory.sample.chips.is_empty() && memory.sample.hint_pose.is_none());
    }

    #[test]
    fn the_knob_flashes_only_when_an_overflowing_field_moves() {
        let mut memory = TokenMemory::default();
        memory.update(&state(&[], &[], 0., 134., WIDTH), Some(1.), false);
        assert!(memory.sample.knob.is_none());
        let end = memory.update(&state(&[], &[], 26., 134., WIDTH), Some(2.), false);
        let (frame, _) = memory.sample.knob.as_ref().unwrap();
        assert_eq!((frame.x, frame.width, end), (WIDTH - 9., 6., Some(2. + FLASH)));
        memory.update(&state(&[], &[], 0., 30., WIDTH), Some(2.1), false);
        assert!(memory.sample.knob.is_none());
    }
}
