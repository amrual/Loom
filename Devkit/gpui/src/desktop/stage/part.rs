use super::{arc::Arc, Frame, Item, Scene, Shape, Stage, Stop, layer::{self, Round}, stage};
use crate::desktop::{frame_log, window::{ask, due, loom_host_refresh, staged_at}};
use gpui::{Bounds, Pixels};
use std::{
    iter,
    mem::{replace, take},
    ops::Range,
    rc::Rc,
};

#[derive(Clone)]
pub(super) enum Draw {
    Replacement,
    Arrival(loom_render::motion::element_transition::EnteringOpacity, f64, f64),
    Host(extern "C" fn(u32, f64) -> f64),
    Arc(Arc),
    Inline(u64, Option<Rc<Frame>>),
    Parked(Rc<crate::desktop::media::ParkedStill>),
    #[cfg(feature = "desktop")]
    Scene(SceneStep),
    #[cfg(feature = "desktop")]
    Loop(crate::desktop::media::frame_pictures::ResidentLoop, LoopTarget),
    #[cfg(feature = "desktop")]
    Quad(TimedQuad),
    #[cfg(feature = "desktop")]
    Spin(super::soft::Spin),
    #[cfg(feature = "desktop")]
    Fade(Rc<loom_render::drawing::FadeTurn>, usize),
    #[cfg(feature = "desktop")]
    Particles(Rc<super::runtime_render::ParticleStep>, gpui::Point<Pixels>),
    #[cfg(feature = "desktop")]
    Dust(Rc<super::runtime_render::DustStep>, gpui::Point<Pixels>),
    #[cfg(feature = "desktop")]
    DustPage(DustPage),
}

#[cfg(feature = "desktop")]
#[derive(Clone)]
pub(super) enum LoopTarget {
    Image(crate::desktop::media::Draw),
    Row(Rc<super::retained::Row>, gpui::Point<Pixels>, crate::desktop::media::Draw),
}

#[cfg(feature = "desktop")]
impl LoopTarget {
    fn image_area(&self) -> Bounds<Pixels> {
        match self {
            Self::Image(draw) => draw.bounds.intersect(&draw.image),
            Self::Row(_, by, draw) => (draw.bounds + *by).intersect(&(draw.image + *by)),
        }
    }

    fn reach(&self) -> Bounds<Pixels> {
        match self {
            Self::Image(draw) => draw.bounds.intersect(&draw.image),
            Self::Row(row, by, _) => row.ink + *by,
        }
    }
}

#[cfg(feature = "desktop")]
#[derive(Clone, Copy)]
pub(in crate::desktop) struct DustPage {
    pub handle: u64,
    pub hides: u32,
    pub surface: loom_render::list::Surface,
    pub by: gpui::Point<Pixels>,
    pub opacity: f64,
    pub index: usize,
    pub parts: usize,
}

#[cfg(feature = "desktop")]
#[derive(Clone)]
pub(super) struct SceneStep {
    handle: u64,
    index: usize,
    time: f64,
    draw: crate::desktop::media::Draw,
}

#[cfg(feature = "desktop")]
impl SceneStep {
    fn next(&self, elapsed: f64) -> Option<(crate::desktop::media::Draw, f64)> {
        let (texture, wait) = crate::desktop::window::step_scene(self.handle, self.index, self.time + elapsed)?;
        let data = crate::desktop::media::still(texture)?;
        Some((crate::desktop::media::Draw { data, ..self.draw.clone() }, wait))
    }
}

#[cfg(feature = "desktop")]
#[derive(Clone)]
enum QuadClock {
    Blink(loom_render::runtime::HostedBlink),
    Fade(loom_render::drawing::ScrollerFade),
}

#[cfg(feature = "desktop")]
#[derive(Clone)]
pub(super) struct TimedQuad {
    clock: QuadClock,
    clip: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
    radii: gpui::Corners<Pixels>,
    fill: super::Fill,
    edges: gpui::Edges<Pixels>,
    border: gpui::Hsla,
    curve: gpui::CornerCurve,
}

#[cfg(feature = "desktop")]
impl TimedQuad {
    pub(super) fn scroll_limit(&self) -> Option<f64> {
        let QuadClock::Fade(clock) = self.clock else { return None };
        Some(clock.limit())
    }

    pub(super) fn following(&self, position: f64, elapsed: f64) -> (Option<Item>, f64) {
        let QuadClock::Fade(clock) = self.clock else { unreachable!() };
        let (by, height, color, wait) = clock.following(position, elapsed);
        let mut bounds = self.bounds;
        bounds.origin.y += gpui::px(by as f32);
        bounds.size.height = gpui::px(height as f32);
        let color = loom_render::runtime::packed(color, 1.);
        let item = (color & 255 != 0).then(|| Item {
            clip: self.clip, curve: self.curve,
            shape: Shape::Quad(bounds, self.radii, super::Fill::Solid(gpui::rgba(color).into()), self.edges, self.border),
        });
        (item, wait)
    }

    fn sample(&self, time: f64) -> (Option<Item>, f64) {
        let (fill, wait) = match self.clock {
            QuadClock::Blink(clock) => {
                let (shown, wait) = clock.sample(time - staged_at());
                (shown.then_some(self.fill), wait)
            }
            QuadClock::Fade(clock) => {
                let (color, wait) = clock.sample(time);
                let color = loom_render::runtime::packed(color, 1.);
                ((color & 255 != 0).then(|| super::Fill::Solid(gpui::rgba(color).into())), wait)
            }
        };
        let item = fill.map(|fill| Item {
            clip: self.clip, curve: self.curve,
            shape: Shape::Quad(self.bounds, self.radii, fill, self.edges, self.border),
        });
        (item, wait)
    }
}

#[cfg(feature = "desktop")]
impl Stage {
    fn timed_quad(&self, start: usize, clock: QuadClock) -> Option<TimedQuad> {
        match self.frame.items.get(start..) {
            Some([Item { clip, shape: Shape::Quad(bounds, radii, fill @ super::Fill::Solid(_), edges, border), curve }]) =>
                Some(TimedQuad { clock, clip: *clip, bounds: *bounds, radii: *radii, fill: *fill, edges: *edges, border: *border, curve: *curve }),
            _ => None,
        }
    }

    pub(super) fn put_fade(&mut self, start: usize, clock: loom_render::drawing::ScrollerFade) -> bool {
        #[cfg(test)]
        if super::cycle::REFUSES.get() { return false; }
        if !self.can_play() { return false; }
        let Some(step) = self.timed_quad(start, QuadClock::Fade(clock)) else { return false };
        let clip = step.clip;
        self.add_part(Draw::Quad(step), clip, start..self.frame.items.len(), clock.sample(staged_at()).1);
        true
    }

    pub(super) fn put_blink(&mut self, start: usize, clock: loom_render::runtime::HostedBlink) {
        let (shown, wait) = clock.sample(0.);
        let step = self.timed_quad(start, QuadClock::Blink(clock));
        if !shown { self.frame.items.truncate(start); }
        if let Some(step) = step {
            let clip = step.clip;
            self.add_part(Draw::Quad(step), clip, start..self.frame.items.len(), wait);
        } else {
            ask(wait);
        }
    }

    pub(super) fn put_group_fade(&mut self, start: usize, clock: loom_render::drawing::FadeTurn) {
        if !self.can_play() || self.parts.any_after(start) { return; }
        let Some(items) = self.frame.items.get(start..) else { return };
        let Some(alpha) = clock.sample(staged_at()) else { return };
        let Some(last) = items.last() else { return };
        let depth = match &last.shape {
            Shape::Group(super::Group::Over(opacity), _) if *opacity == alpha
                && matches!(items[0].shape, Shape::Group(super::Group::Keep { .. }, _)) => items.len() - 1,
            Shape::Quad(_, _, super::Fill::FadeSheet { color, children }, ..)
                if color.a == 1. - alpha && *children as usize + 1 == items.len() => 0,
            _ => return,
        };
        let end = self.frame.items.len();
        self.add_part(Draw::Fade(Rc::new(clock), depth), last.clip, end - 1..end, 1. / 60.);
    }

    pub(super) fn put_cross_fade(&mut self, start: usize, progress: f32, rate: f32) -> bool {
        if !self.can_play() || self.parts.any_after(start) { return false; }
        let end = self.frame.items.len();
        let Some(items) = self.frame.items.get(start..) else { return false };
        let Some(Item { shape: Shape::Group(super::Group::Over(_) | super::Group::Cross(_), _), clip, .. }) = items.last() else { return false };
        let Some((open, close)) = super::cycle::group_pairs(items).into_iter().find(|pair| pair.1 + 1 == items.len()) else { return false };
        let clock = loom_render::drawing::FadeTurn::linear(progress.into(), rate.into(), staged_at());
        self.add_part(Draw::Fade(Rc::new(clock), close - open), *clip, end - 1..end, 1. / 60.);
        true
    }

    pub(super) fn put_spin(&mut self, at: usize, spin: super::soft::Spin) {
        if let Some([item]) = self.frame.items.get(at..) && self.can_play() && self.groups.is_empty() && let Some(spin) = spin.over(item, self.scale) {
            let clip = item.clip;
            if let Some(time) = spin.pressed_at() {
                let Some(shown) = spin.item(self, time) else { return; };
                self.frame.items[at] = shown;
            }
            let wait = spin.wait(staged_at());
            self.add_part(Draw::Spin(spin), clip, at..at + 1, wait);
        }
    }

    pub(super) fn put_parts(&mut self, scene: &Scene, by: gpui::Point<Pixels>, outer: Bounds<Pixels>, opacity: f64) {
        let first = self.frame.items.len() - scene.items().len();
        if let Some(frame) = &scene.frame {
            self.frame.software_reads.extend(frame.software_reads.iter().map(|read| read.placed(first, by)));
        }
        if let Some(strip) = scene.frame.as_ref().and_then(|f| f.strip.as_ref()) {
            let viewport = strip.viewport + by;
            if opacity == 1. && viewport.is_contained_within(&outer) {
                self.frame.strip = Some(strip.placed(first, by));
            }
        }
        if let Some(frame) = scene.frame.as_ref().filter(|_| opacity == 1.) {
            self.frame.lists.extend(frame.lists.iter().filter_map(|list| list.placed(first, by, &outer)));
        }
        for part in scene.parts.iter() {
            let clip = (part.clip + by).intersect(&outer);
            if clip.is_empty() { continue; }
            let range = first + part.items.start..first + part.items.end;
            let draw = match &part.draw {
                Draw::Arrival(..) | Draw::Fade(..) => part.draw.clone(),
                Draw::Inline(key, _) if !self.parts.is_open() => Draw::Inline(*key, None),
                Draw::Quad(step) => Draw::Quad(TimedQuad { clip, bounds: step.bounds + by, ..step.clone() }),
                Draw::Particles(step, offset) => Draw::Particles(step.clone(), *offset + by),
                Draw::Dust(step, offset) => Draw::Dust(step.clone(), *offset + by),
                Draw::DustPage(page) => Draw::DustPage(DustPage { by: page.by + by, opacity: page.opacity * opacity, ..*page }),
                Draw::Spin(step) => {
                    let placed = step.placed(by, clip);
                    if !step.current() {
                        let Some(now) = placed.item(self, staged_at()) else { ask(0.); continue };
                        self.frame.items[range.start] = now;
                    }
                    Draw::Spin(placed)
                }
                _ => continue,
            };
            if !matches!(draw, Draw::Inline(..)) && (!self.can_play() || opacity != 1. && !matches!(draw, Draw::DustPage(..))) {
                part.retry();
                continue;
            }
            let at = self.parts.drawn.partition_point(|p| p.items.end <= range.start);
            self.add_part(draw, clip, range, part.wait);
            if let Some(added) = self.parts.drawn.last_mut() { added.recorded = part.recorded; }
            self.parts.drawn[at..].rotate_right(1);
        }
    }

    pub(super) fn put_loop(&mut self, start: usize, texture: u32, cycle: crate::desktop::media::frame_pictures::ResidentLoop, wait: f64) -> bool {
        if !self.can_play() || !(0. ..=f64::INFINITY).contains(&wait) { return false; }
        let Some(data) = crate::desktop::media::still_tinted(texture, cycle.staged_tint) else { return false };
        let mut slots = Vec::new();
        let mut hits = 0usize;
        for (at, item) in self.frame.items.iter().enumerate().skip(start) {
            match &item.shape {
                Shape::Row(row, by) if row.pictures.contains(&data.id) && !item.clip.is_empty() => {
                    if self.layers.reads_item(at, &(row.ink + *by))
                        || self.parts.drawn.iter().any(|part| part.items.contains(&at))
                    {
                        return false;
                    }
                    let mut found = None;
                    for inner in &row.items {
                        if let Shape::Image(draw) = &inner.shape && draw.data.id == data.id {
                            if draw.opacity != 1. { return false; }
                            hits += 1;
                            found.get_or_insert_with(|| draw.clone());
                        }
                    }
                    let Some(draw) = found else { return false };
                    slots.push((at, item.clip, LoopTarget::Row(row.clone(), *by, draw)));
                }
                Shape::Image(draw) if draw.data.id == data.id && !item.clip.is_empty() => {
                    if draw.opacity != 1. || layer::drawn(item).is_some_and(|area| self.layers.reads_item(at, &area))
                        || self.parts.drawn.iter().any(|part| part.items.contains(&at))
                    {
                        return false;
                    }
                    hits += 1;
                    slots.push((at, item.clip, LoopTarget::Image(draw.clone())));
                }
                _ => {}
            }
        }
        if slots.is_empty() || hits > 1 && !cycle.shared() { return false; }
        for (at, clip, target) in slots {
            let mut wait = wait;
            if cycle.arrival.is_some() {
                wait = 0.;
            } else if cycle.outline.id != 0 {
                match &target {
                    LoopTarget::Image(draw) if draw.data.size(0).width.0 > 1 => {
                        if let Shape::Image(initial) = &mut self.frame.items[at].shape { initial.opacity *= 0.2; }
                        if !cycle.reduced { wait = 0.; }
                    }
                    LoopTarget::Row(_, _, draw) if draw.data.size(0).width.0 > 1 => {
                        if let Shape::Row(row, _) = &mut self.frame.items[at].shape
                            && let Some(dimmed) = row.dimmed(draw.data.id, 0.2)
                        {
                            *row = dimmed;
                        }
                        if !cycle.reduced { wait = 0.; }
                    }
                    _ => {}
                }
            }
            self.play_slot(at, clip, Draw::Loop(cycle, target), wait);
        }
        if !cycle.restages { cycle.retain(); }
        true
    }

    pub(super) fn play_masked(&mut self) -> bool {
        let plays = self.can_play_masked();
        if plays && let Some(open) = self.groups.last_mut() { open.plays = true; }
        plays
    }

    pub(super) fn retain_grouped(&self, textures: &mut std::collections::HashSet<u32>) {
        if textures.is_empty() { return; }
        let (mut free, mut grouped, mut depth) = (std::collections::HashSet::new(), std::collections::HashSet::new(), 0);
        for item in &self.frame.items {
            depth = super::cycle::depth_after(std::slice::from_ref(item), depth);
            let mut shape = &item.shape;
            while let Shape::Masked(inner, _) = shape { shape = inner; }
            match shape {
                Shape::Image(draw) if depth == 0 && matches!(item.shape, Shape::Image(_)) => { free.insert(draw.data.id); }
                Shape::Image(draw) => { grouped.insert(draw.data.id); }
                Shape::Row(row, _) if depth == 0 => free.extend(row.pictures.iter().copied()),
                Shape::Row(row, _) => grouped.extend(row.pictures.iter().copied()),
                _ => {}
            }
        }
        textures.retain(|texture| crate::desktop::media::still(*texture).is_none_or(|data| grouped.contains(&data.id) || !free.contains(&data.id)));
    }

    pub(super) fn holds_picture(&self, start: usize, texture: u32, tint: u32) -> bool {
        let Some(picture) = crate::desktop::media::still_tinted(texture, tint) else { return true };
        self.frame.items.iter().skip(start).any(|item| item.shape.holds_picture(picture.id))
    }

    pub(super) fn put_scene(&mut self, start: usize, handle: u64, index: usize, texture: u32, time: f64, wait: f64) {
        if crate::desktop::window::plays_scenes() {
            self.play_image(start, texture, wait, |draw| Draw::Scene(SceneStep { handle, index, time, draw }));
        }
    }
}

impl Stage {
    pub(super) fn put_inline(&mut self, key: u64, draw: crate::desktop::media::Draw) {
        let at = self.frame.items.len();
        self.push(Some(draw.bounds), Shape::Image(draw));
        self.keep_inline(at, key);
    }

    pub(super) fn keep_inline(&mut self, at: usize, key: u64) {
        if self.is_painting && !self.parts.is_open() && let Some(Item { clip, shape: Shape::Image(_), .. }) = self.frame.items.get(at) {
            self.add_part(Draw::Inline(key, None), *clip, at..at + 1, f64::INFINITY);
        }
    }

    pub(super) fn park(&mut self, still: crate::desktop::media::ParkedStill) {
        let start = self.frame.items.len();
        let (draw, wait, smooth) = still.sample(0.);
        if let Some(draw) = draw {
            if smooth { self.curve = gpui::CornerCurve::Continuous; }
            self.push(Some(draw.bounds), Shape::Image(draw));
        }
        if !wait.is_finite() { return; }
        if let Some([item]) = self.frame.items.get(start..) && self.can_play() {
            self.add_part(Draw::Parked(Rc::new(still)), item.clip, start..start + 1, wait);
            #[cfg(feature = "capture")]
            crate::desktop::window::image_pace(wait);
        }
    }
    fn play_image(&mut self, start: usize, texture: u32, wait: f64, step: impl FnOnce(crate::desktop::media::Draw) -> Draw) -> u32 {
        if !self.can_play() || !(0. ..f64::INFINITY).contains(&wait) { return 0; }
        let Some(data) = crate::desktop::media::still(texture) else { return 0 };
        let mut hits = self.frame.items.iter().enumerate().skip(start).filter_map(|(at, item)| {
            let Shape::Image(draw) = &item.shape else { return None };
            (std::sync::Arc::ptr_eq(&draw.data, &data) && !item.clip.is_empty()).then_some((at, draw, item.clip))
        });
        let Some((at, draw, clip)) = hits.find(|(at, _, _)| !self.parts.drawn.iter().any(|part| part.items.contains(at))) else { return 0 };
        self.play_slot(at, clip, step(draw.clone()), wait)
    }

    fn play_slot(&mut self, at: usize, clip: Bounds<Pixels>, part: Draw, wait: f64) -> u32 {
        let position = self.parts.drawn.partition_point(|part| part.items.start < at);
        let id = self.add_part(part, clip, at..at + 1, wait);
        self.parts.drawn[position..].rotate_right(1);
        id
    }
}

#[cfg(all(feature = "capture", feature = "desktop"))]
pub(crate) fn blink_count() -> usize {
    stage(|s| s.parts.drawn.iter().filter(|part| matches!(&part.draw, Draw::Quad(TimedQuad { clock: QuadClock::Blink(_), .. }))).count())
}

#[cfg(all(feature = "capture", feature = "desktop"))]
pub(crate) fn blink_tick(index: usize, elapsed: f64) -> Option<f64> {
    stage(|s| s.parts.drawn.iter().filter_map(|part| match &part.draw {
        Draw::Quad(TimedQuad { clock: QuadClock::Blink(clock), .. }) => Some(clock),
        _ => None,
    }).nth(index).map(|step| step.sample(elapsed).1))
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
pub(crate) fn scene_count(handle: u64) -> usize {
    stage(|stage| stage.parts.drawn.iter().filter(|part| matches!(&part.draw, Draw::Scene(s) if s.handle == handle)).count())
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
pub(crate) fn scene_tick(handle: u64, index: usize, elapsed: f64) -> Option<f64> {
    let (step, at) = stage(|s| s.parts.drawn.iter().filter_map(|p| match &p.draw {
        Draw::Scene(step) if step.handle == handle => Some((step.clone(), p.items.start)),
        _ => None,
    }).nth(index))?;
    let (draw, wait) = step.next(elapsed)?;
    stage(|s| {
        s.frame.items.get_mut(at)?.shape = Shape::Image(draw);
        Some(wait)
    })
}

#[derive(Clone)]
pub(super) struct Part {
    number: u32,
    draw: Draw,
    clip: Bounds<Pixels>,
    rounds: Vec<Round>,
    room: Option<Bounds<Pixels>>,
    above: Vec<Bounds<Pixels>>,
    pub(super) items: Range<usize>,
    pub(super) shown: Option<Scene>,
    pub(super) wait: f64,
    pub(super) due: f64,
    follows: bool,
    pub(super) sampled: f64,
    recorded: f64,
}

#[derive(Clone, Default)]
pub(super) struct PartList(Option<Rc<Vec<Part>>>);

impl From<Vec<Part>> for PartList {
    fn from(parts: Vec<Part>) -> Self {
        Self((!parts.is_empty()).then(|| Rc::new(parts)))
    }
}

impl std::ops::Deref for PartList {
    type Target = [Part];

    fn deref(&self) -> &[Part] {
        self.0.as_ref().map_or(&[], |parts| parts.as_slice())
    }
}

impl PartList {
    pub(super) fn edit(&mut self) -> &mut Vec<Part> {
        Rc::make_mut(self.0.get_or_insert_with(Default::default))
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Part> {
        self.0.iter_mut().flat_map(Rc::make_mut)
    }
}

#[derive(Default)]
pub(super) struct Parts {
    open: Option<usize>,
    drawn: Vec<Part>,
    last: u32,
}

impl Parts {
    pub(super) fn begin(&mut self) {
        self.open = None;
        self.drawn.clear();
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn any_after(&self, item: usize) -> bool {
        self.drawn.iter().any(|part| part.items.start > item)
    }

    pub(super) fn round(&mut self, start: usize, round: Round) {
        self.drawn.iter_mut().filter(|part| part.items.start >= start).for_each(|part| part.rounds.push(round));
    }

    pub(super) fn shift(&mut self, start: usize) {
        for part in self.drawn.iter_mut().rev().take_while(|part| part.items.start >= start) {
            part.items = part.items.start + 1..part.items.end + 1;
        }
    }

    pub(super) fn move_to(&mut self, start: usize, place: impl Fn(usize) -> usize) {
        for part in self.drawn.iter_mut().filter(|part| part.items.start >= start) {
            let first = place(part.items.start);
            part.items = first..first + part.items.len();
        }
    }

    pub(super) fn after(&self, start: usize) -> &[Part] {
        &self.drawn[self.drawn.partition_point(|part| part.items.start < start)..]
    }

    pub(super) fn keep(&mut self, start: usize, kept: Vec<Part>) {
        let first = self.drawn.len() - self.after(start).len();
        self.drawn.drain(first..).filter(|part| kept.iter().all(|kept| kept.number != part.number)).for_each(|part| part.retry());
        self.drawn.extend(kept);
    }

    pub(super) fn keep_within(&mut self, start: usize, room: &Bounds<Pixels>) {
        self.drawn.iter_mut().filter(|part| part.items.start >= start).for_each(|part| *part = part.limited(room, iter::empty()));
    }

    pub(super) fn lose(&mut self, start: usize) {
        self.drawn.extract_if(.., |part| part.items.start >= start).for_each(|part| part.retry());
    }
}

impl Stage {
    fn step_items(&mut self, previous: usize) -> (Vec<Item>, Option<Rc<Frame>>) {
        if previous <= 1 { return (Vec::new(), None); }
        let capacity = previous.min(super::MIN_SHRUNK_ITEMS).next_power_of_two();
        if let Some(index) = self.spares.iter().position(|f| f.items.capacity() == capacity && f.stops.capacity() == 0) {
            let mut spare = self.spares.swap_remove(index);
            if let Some(frame) = Rc::get_mut(&mut spare) {
                return (take(&mut frame.items), Some(spare));
            }
        }
        (Vec::with_capacity(capacity), None)
    }

    pub(super) fn can_play(&self) -> bool {
        self.can_play_in(!self.keeps_groups())
    }

    pub(super) fn can_play_masked(&self) -> bool {
        self.can_play_in(true)
    }

    fn can_play_in(&self, mask: bool) -> bool {
        let is_masked = mask && matches!(&self.groups[..], [open] if open.kept == 1);
        self.is_painting && !self.parts.is_open() && self.layering.fades.is_empty() && (self.groups.is_empty() || is_masked) && !self.layers.is_open() && self.blend.is_none() && self.stops.is_empty()
    }

    pub(super) fn drop_items(&mut self, start: usize) {
        self.frame.items.truncate(start);
        self.layers.forget(start);
        self.parts.drawn.extract_if(.., |part| part.items.end > start).for_each(|part| part.retry());
    }

    pub(super) fn add_part(&mut self, draw: Draw, clip: Bounds<Pixels>, items: Range<usize>, wait: f64) -> u32 {
        self.parts.last = self.parts.last.checked_add(1).unwrap_or(1);
        let sampled = staged_at();
        let (due, follows) = due(sampled, wait);
        self.parts.drawn.push(Part { number: self.parts.last, draw, clip, rounds: Vec::new(), room: None, above: Vec::new(), items, shown: None, wait, due, follows, sampled, recorded: sampled });
        self.parts.last
    }

    pub(super) fn put_arrival(&mut self, start: usize, fade: loom_render::motion::element_transition::EnteringOpacity, time: f64, end: f64) {
        if start >= self.frame.items.len() || self.parts.any_after(start) || !self.can_play() { return; }
        let Some(&clip) = self.clips.last() else { return };
        if !self.frame.items[start..].iter().all(|item| match &item.shape {
            Shape::Image(_) => true,
            Shape::Glass(glass) => super::replay::mix_glass(&mut glass.clone(), 1.),
            _ => false,
        }) { return; }
        self.add_part(Draw::Arrival(fade, time - staged_at(), end), clip, start..self.frame.items.len(), 0.);
    }

    pub(super) fn holds(&self, part: &Part, items: &[Item]) -> bool {
        #[cfg(feature = "desktop")]
        if let Draw::Fade(_, length) = part.draw {
            return match items {
                [Item { shape: Shape::Group(super::Group::Over(_) | super::Group::Cross(_), _), .. }] => part.fade_start()
                    .and_then(|at| self.frame.items.get(at)).is_some_and(|item| matches!(item.shape, Shape::Group(super::Group::Keep { .. }, _))),
                [Item { shape: Shape::Quad(_, _, super::Fill::FadeSheet { .. }, ..), .. }] => length == 0,
                _ => false,
            };
        }
        if matches!(part.draw, Draw::Arrival(..)) {
            return part.rounds.is_empty() && part.room.is_none() && part.above.is_empty()
                && items.iter().all(|item| matches!(item.shape, Shape::Image(_) | Shape::Glass(_)));
        }
        if part.inline().is_some() && !matches!(items, [Item { shape: Shape::Image(_), .. }]) { return false; }
        if let Draw::Arc(arc) = &part.draw && arc.is_grouped() {
            return part.rounds.is_empty() && matches!(items, [Item { shape: Shape::Group(super::Group::Keep { .. }, _), .. }, ..])
                && arc.area().is_none_or(|area| !self.layers.reads_item(part.items.start, &area) && part.has_room(layer::whole_pixels(area, self.scale)));
        }
        #[cfg(feature = "desktop")]
        if let Draw::Spin(spin) = &part.draw {
            if spin.is_lens() {
                return matches!(items, [Item { shape: Shape::Glass(_), .. }]) && part.rounds.is_empty() && part.above.is_empty();
            }
            let area = layer::whole_pixels(spin.reach(self.scale).intersect(&part.clip), self.scale);
            return matches!(items, [Item { shape: Shape::Image(_) | Shape::Turned(_) | Shape::Quad(..), .. }])
                && (part.items.start == 0 || !items[0].covers_viewport(self.frame.viewport, self.scale))
                && !self.layers.reads_item(part.items.start, &area) && part.has_room(area)
                && !part.rounds.iter().any(|round| round.trims(&area, self.scale));
        }
        #[cfg(feature = "desktop")]
        if matches!(part.draw, Draw::DustPage(..)) {
            let area = layer::whole_pixels(part.clip, self.scale);
            return part.has_room(area) && !self.layers.reads_item(part.items.start, &area)
                && !part.rounds.iter().any(|round| round.trims(&area, self.scale));
        }
        let is_cut = |round: &Round| round.finds(items, |item| match &item.shape {
            Shape::Group(_, area) => round.trims(&layer::whole_pixels(area.intersect(&item.clip), self.scale), self.scale),
            _ => round.cuts(item, self.scale),
        });
        #[cfg(feature = "desktop")]
        let is_row_loop = matches!(part.draw, Draw::Loop(_, LoopTarget::Row(..)));
        #[cfg(not(feature = "desktop"))]
        let is_row_loop = false;
        !part.rounds.iter().any(is_cut) && items.iter().all(|item| {
            if let Shape::Group(_, area) = &item.shape {
                let area = layer::whole_pixels(area.intersect(&item.clip), self.scale);
                return part.is_particle() && !self.layers.reads_item(part.items.start, &area) && part.has_room(area);
            }
            let is_plain = matches!(item.shape, Shape::Quad(..) | Shape::Path(..) | Shape::Image(_) | Shape::Specks(_))
                || is_row_loop && matches!(item.shape, Shape::Row(..) | Shape::Text(..))
                || part.is_particle() && matches!(item.shape, Shape::Text(..) | Shape::Shadow(..));
            is_plain && layer::drawn(item).is_none_or(|area| !self.layers.reads_item(part.items.start, &area) && part.has_room(layer::whole_pixels(area, self.scale)))
        })
    }

    #[cfg(feature = "desktop")]
    pub(super) fn moves_from(&self, start: usize) -> bool {
        self.frame.cycles.iter().any(|cycling| cycling.item >= start) || self.frame.arcs.iter().any(|arc| arc.item >= start)
            || self.parts.drawn.iter().any(|part| part.items.end > start)
    }

    pub(super) fn end_parts(&mut self) -> Vec<Part> {
        let mut parts = take(&mut self.parts.drawn);
        let is_lost = |part: &mut Part| !self.frame.items.get(part.items.clone()).is_some_and(|items| self.holds(part, items));
        parts.extract_if(.., is_lost).for_each(|part| part.retry());
        parts
    }
}

impl Item {
    pub(super) fn copied(&self) -> Option<Self> {
        Some(Self { shape: super::replay::moved(&self.shape, Default::default(), |start, _| start)?, clip: self.clip, curve: self.curve })
    }
}

#[cfg(feature = "desktop")]
pub(in crate::desktop) fn carried(by: gpui::Point<Pixels>, draw: impl FnOnce() -> f64) -> f64 {
    let (outer, start) = stage(|s| {
        let outer = s.clips.last().copied().unwrap_or_default();
        s.clips.push(outer + gpui::point(-by.x, -by.y));
        (outer, s.frame.items.len())
    });
    let wait = draw();
    stage(|s| {
        s.clips.pop();
        for item in s.frame.items.split_off(start) {
            let shape = match &item.shape {
                Shape::Path(path, fill) if by != Default::default() => s.outline_at(path, by).map(|path| Shape::Path(path, *fill)),
                shape => super::replay::set_down(shape, by, &outer, s.scale, |start, _| start),
            };
            let Some(shape) = shape else { return -1. };
            s.frame.items.push(Item { shape, clip: (item.clip + by).intersect(&outer), curve: item.curve });
        }
        wait
    })
}

impl Part {
    #[cfg(feature = "desktop")]
    fn hosted_dust(&self) -> bool {
        matches!(self.draw, Draw::DustPage(..)) || matches!(&self.draw, Draw::Dust(step, _) if step.hosted())
    }

    fn retry(&self) {
        #[cfg(feature = "desktop")]
        if self.hosted_dust() { return; }
        ask(self.wait);
    }

    pub(super) fn inline(&self) -> Option<(usize, u64)> {
        match self.draw {
            Draw::Inline(key, _) => Some((self.items.start, key)),
            _ => None,
        }
    }

    pub(super) fn fade_start(&self) -> Option<usize> {
        #[cfg(feature = "desktop")]
        if let Draw::Fade(_, length) = self.draw && length > 0 { return self.items.start.checked_sub(length); }
        None
    }

    fn is_particle(&self) -> bool {
        #[cfg(feature = "desktop")]
        if matches!(self.draw, Draw::Particles(..)) { return true; }
        false
    }

    #[cfg(feature = "desktop")]
    fn plays_like(&self, other: &Self) -> bool {
        matches!((&self.draw, &other.draw), (Draw::Particles(own, by), Draw::Particles(step, to)) if Rc::ptr_eq(own, step) && by == to)
            && self.clip == other.clip && self.recorded == other.recorded
    }

    fn suspended(&self) -> bool {
        if matches!(self.draw, Draw::Arc(_)) { return !crate::desktop::surface::visible(); }
        if self.is_particle() {
            if !crate::desktop::surface::visible() { return true; }
            #[cfg(target_os = "android")]
            if gpui_platform::pause_particles() && matches!(&self.draw, Draw::Particles(step, _) if step.rests_with_particles()) { return true; }
        }
        false
    }

    pub(super) fn particle_area(&self) -> Option<Bounds<Pixels>> {
        #[cfg(feature = "desktop")]
        if let Draw::Particles(step, by) = &self.draw { return Some((step.bounds() + *by).intersect(&self.clip)); }
        None
    }

    pub(super) fn picture_area(&self, frame: &Frame) -> Option<Bounds<Pixels>> {
        let area = match &self.draw {
            #[cfg(feature = "desktop")]
            Draw::Loop(_, target) => target.image_area(),
            Draw::Inline(..) => {
                let Shape::Image(draw) = &frame.items.get(self.items.start)?.shape else { return None };
                draw.bounds.intersect(&draw.image)
            }
            _ => return None,
        };
        Some(area.intersect(&self.clip))
    }

    fn in_view(&self, frame: &Frame, scroll: Option<&super::scroll::Scroll>) -> bool {
        if let Some(scroll) = scroll.filter(|scroll| scroll.band.items.contains(&self.items.start)) {
            if !scroll.sample.finished { return true; }
            if let Some(area) = self.picture_area(frame) {
                let by = gpui::point(gpui::px(0.), gpui::px((scroll.band.origin - scroll.sample.position) as f32));
                return (area + by).intersects(&scroll.band.viewport.dilate(gpui::px(1.)));
            }
            return self.moving_area().or_else(|| self.drawn_area(frame.scale)).is_none_or(|area| {
                !(area + scroll.translation(frame.scale)).intersect(&scroll.band.viewport).is_empty()
            });
        }
        if let Some(strip) = frame.strip.as_ref().filter(|strip| strip.items.contains(&self.items.start)) {
            return self.picture_area(frame).or_else(|| self.moving_area()).or_else(|| self.drawn_area(frame.scale))
                .is_none_or(|area| !area.intersect(&strip.viewport).is_empty());
        }
        self.picture_area(frame).is_none_or(|area| area.intersects(&frame.viewport))
    }

    pub(super) fn moving_area(&self) -> Option<Bounds<Pixels>> {
        match &self.draw {
            Draw::Arc(arc) => Some(arc.area()?.intersect(&self.clip)),
            #[cfg(feature = "desktop")]
            Draw::Dust(step, by) if !step.hosted() => Some((step.bounds()? + *by).intersect(&self.clip)),
            _ => self.particle_area(),
        }
    }

    fn drawn_area(&self, scale: f32) -> Option<Bounds<Pixels>> {
        #[cfg(feature = "desktop")]
        match &self.draw {
            Draw::Dust(step, by) => return Some((step.bounds()? + *by).intersect(&self.clip)),
            Draw::Spin(spin) => return Some(spin.reach(scale).intersect(&self.clip)),
            _ => {}
        }
        None
    }

    pub(super) fn overlay_area(&self) -> Option<Bounds<Pixels>> {
        if matches!(&self.draw, Draw::Arc(arc) if arc.is_grouped()) { return None; }
        self.moving_area()
    }

    pub(super) fn paint_direct(&self, scene: &Scene, window: &mut gpui::Window) {
        window.with_content_mask(Some(gpui::ContentMask { bounds: self.clip }), |window| match &self.draw {
            Draw::Arc(arc) => arc.paint(self.sampled, window),
            #[cfg(feature = "desktop")]
            Draw::Particles(step, by) => {
                if let Shape::Image(image) = &scene.items()[self.items.start].shape {
                    step.paint(self.sampled, *by, image, window);
                }
            }
            _ => unreachable!(),
        });
    }

    pub(super) fn can_paint_direct(&self, scene: &Scene) -> bool {
        if !self.rounds.is_empty() || self.room.is_some() || !self.above.is_empty() { return false; }
        if let Draw::Arc(arc) = &self.draw { return !arc.is_grouped(); }
        #[cfg(feature = "desktop")]
        if let Draw::Particles(step, _) = &self.draw
            && step.fixed_image()
            && let Some([first, rest @ ..]) = scene.items().get(self.items.clone())
            && let Shape::Image(image) = &first.shape
            && rest.iter().all(|item| matches!(&item.shape, Shape::Image(draw) if std::sync::Arc::ptr_eq(&draw.data, &image.data)))
        { return true; }
        false
    }

    pub(super) fn reach(&self, stage: &mut Stage) -> Option<Bounds<Pixels>> {
        let area = match &self.draw {
            Draw::Replacement | Draw::Arrival(..) | Draw::Host(_) => self.clip,
            Draw::Inline(..) => return self.picture_area(&stage.frame),
            Draw::Arc(arc) => arc.reach(stage)?,
            Draw::Parked(_) => self.clip,
            #[cfg(feature = "desktop")]
            Draw::Loop(_, target) => target.reach(),
            #[cfg(feature = "desktop")]
            Draw::Scene(step) => step.draw.bounds.intersect(&step.draw.image),
            #[cfg(feature = "desktop")]
            Draw::Quad(step) => step.bounds,
            #[cfg(feature = "desktop")]
            Draw::Spin(spin) => spin.reach(stage.scale),
            #[cfg(feature = "desktop")]
            Draw::Fade(..) => self.clip,
            #[cfg(feature = "desktop")]
            Draw::Particles(step, by) => step.bounds() + *by,
            #[cfg(feature = "desktop")]
            Draw::Dust(..) | Draw::DustPage(..) => self.clip,
        };
        Some(area.intersect(&self.clip))
    }

    #[cfg(feature = "desktop")]
    pub(super) fn scroll_limit(&self) -> Option<f64> {
        let Draw::Quad(step) = &self.draw else { return None };
        step.scroll_limit()
    }

    pub(super) fn can_move_in(&self, band: &Range<usize>) -> bool {
        self.items.end <= band.start || self.items.start >= band.end
            || self.items.start >= band.start && self.items.end <= band.end && !self.is_grouped()
                && self.shown.as_ref().is_none_or(|scene| scene.items().iter().all(super::scroll::moves))
    }

    fn is_grouped(&self) -> bool {
        #[cfg(feature = "desktop")]
        if let Draw::Particles(step, _) = &self.draw { return step.is_grouped(); }
        false
    }

    pub(super) fn is_loop(&self) -> bool {
        #[cfg(feature = "desktop")]
        if matches!(self.draw, Draw::Loop(..)) { return true; }
        false
    }

    pub(super) fn scroll_offset(&self) -> Option<f64> {
        let Draw::Quad(step) = &self.draw else { return None };
        let QuadClock::Fade(clock) = step.clock else { return None };
        Some(clock.offset())
    }

    pub(super) fn thumb(&self, after: usize, origin: f64) -> Option<TimedQuad> {
        let Draw::Quad(step) = &self.draw else { return None };
        let QuadClock::Fade(clock) = step.clock else { return None };
        (self.items == (after..after + 1) && clock.offset() == origin && self.room.is_none()
            && self.above.is_empty() && self.rounds.is_empty()).then(|| step.clone())
    }

    pub(super) fn limited(&self, room: &Bounds<Pixels>, above: impl IntoIterator<Item = Bounds<Pixels>>) -> Self {
        let mut part = self.clone();
        part.room = Some(part.room.map_or(*room, |old| old.intersect(room)));
        part.above.extend(above);
        part
    }

    fn has_room(&self, area: Bounds<Pixels>) -> bool {
        area.is_empty() || self.room.is_none_or(|room| area.is_contained_within(&room)) && !self.above.iter().any(|other| other.intersects(&area))
    }

    fn accept_inline(&mut self) {
        if let Draw::Inline(_, next) = &mut self.draw && let Some(frame) = next.take() {
            let mut scene = Scene::default();
            scene.frame = Some(frame);
            self.shown = Some(scene);
            self.due = f64::INFINITY;
        }
    }

    fn play(&mut self, time: f64, source: &Scene) -> bool {
        #[cfg(feature = "desktop")]
        if let Draw::Fade(clock, _) = &self.draw {
            let Some(alpha) = clock.sample(time) else { return false };
            let before = &source.items()[self.items.start];
            let shape = match before.shape {
                Shape::Group(super::Group::Over(_), area) => Shape::Group(super::Group::Over(alpha), area),
                Shape::Group(super::Group::Cross(_), area) => Shape::Group(super::Group::Cross(alpha), area),
                Shape::Quad(area, corners, super::Fill::FadeSheet { mut color, children }, edges, border) => {
                    color.a = 1. - alpha;
                    Shape::Quad(area, corners, super::Fill::FadeSheet { color, children }, edges, border)
                }
                _ => return false,
            };
            let item = Item { shape, clip: before.clip, curve: before.curve };
            self.shown = Some(Scene::of(Frame { items: vec![item], ..Default::default() }));
            self.sampled = time;
            (self.due, self.follows) = due(time, self.wait);
            return true;
        }
        if let Draw::Arrival(fade, shift, end) = self.draw {
            let alpha = fade.factor(time + shift) as f32;
            let mut items = Vec::with_capacity(self.items.len());
            for before in &source.items()[self.items.clone()] {
                let shape = match &before.shape {
                    Shape::Image(draw) => Shape::Image(crate::desktop::media::Draw { opacity: (draw.opacity * alpha).min(1.), ..draw.clone() }),
                    Shape::Glass(draw) => {
                        let mut glass = draw.clone();
                        if !super::replay::mix_glass(&mut glass, alpha) { return false; }
                        Shape::Glass(glass)
                    }
                    _ => return false,
                };
                items.push(Item { shape, clip: before.clip, curve: before.curve });
            }
            self.due = if time + shift >= end { f64::INFINITY } else { time };
            self.shown = Some(Scene::of(Frame { items, ..Default::default() }));
            return true;
        }
        if matches!(self.draw, Draw::Inline(..)) {
            self.accept_inline();
            return true;
        }
        if let Draw::Arc(arc) = &self.draw && arc.is_grouped() {
            let Some(shown) = source.items().get(self.items.clone()).and_then(|items| arc.play_group(time, items)) else { return false };
            self.shown = Some(shown);
            self.sampled = time;
            (self.due, self.follows) = due(time, self.wait);
            return true;
        }
        let (kept, spare) = stage(|s| {
            s.start(self.clip);
            s.preparing = source.scroll.as_ref().filter(|scroll| scroll.band.items.contains(&self.items.start))
                .and_then(|_| source.frame.as_ref()?.strip.as_ref()).map(super::scroll::Strip::coverage);
            s.parts.open = Some(0);
            let previous = self.shown.as_ref().map_or_else(|| self.items.len(), |last| last.items().len());
            let kept = take(&mut s.frame);
            let (items, spare) = s.step_items(previous);
            s.frame.items = items;
            (kept, spare)
        });
        self.wait = match &mut self.draw {
            Draw::Replacement | Draw::Arrival(..) => f64::INFINITY,
            #[cfg(feature = "desktop")]
            Draw::Fade(..) => f64::INFINITY,
            Draw::Inline(..) => unreachable!(),
            Draw::Host(draw) => draw(self.number, time - staged_at()),
            Draw::Arc(arc) => arc.play(time),
            Draw::Parked(still) => {
                let (draw, wait, smooth) = still.sample(time - staged_at());
                if let Some(draw) = draw {
                    super::loom_smooth_corners(smooth);
                    super::image(draw);
                }
                wait
            }
            #[cfg(feature = "desktop")]
            Draw::Particles(step, by) => {
                crate::desktop::frame_log::source(115);
                step.play(time, *by)
            }
            #[cfg(feature = "desktop")]
            Draw::Dust(step, by) => step.play(time, *by),
            #[cfg(feature = "desktop")]
            Draw::DustPage(page) => crate::desktop::window::step_dust(*page, time - staged_at()),
            #[cfg(feature = "desktop")]
            Draw::Quad(step) => {
                let (item, wait) = step.sample(time);
                if let Some(item) = item { stage(|s| s.frame.items.push(item)); }
                wait
            }
            #[cfg(feature = "desktop")]
            Draw::Spin(step) => stage(|s| {
                let Some(item) = step.item(s, time) else { return -1. };
                s.frame.items.push(item);
                step.wait(time)
            }),
            #[cfg(feature = "desktop")]
            Draw::Loop(cycle, target) => {
                let ready = cycle.outline.id == 0 || cycle.notified || cycle.arrival.is_some();
                let sample = if cycle.restages {
                    cycle.arrival.map(|_| (0, f64::INFINITY))
                } else if ready { cycle.sample(time - staged_at()) } else { None };
                cycle.notified = false;
                let (id, mut wait) = sample.unwrap_or((0, -1.));
                let tint = if id != 0 { cycle.sample_tint() } else { 0 };
                match target {
                    LoopTarget::Image(draw) => {
                        if id != 0 {
                            if let Some(data) = crate::desktop::media::still_tinted(id, tint) {
                                super::image(crate::desktop::media::Draw { data, ..draw.clone() });
                            } else { wait = -1.; }
                        } else if (cycle.restages || cycle.outline.id == 0) && sample.is_some() {
                            super::image(draw.clone());
                        }
                        if cycle.outline.id != 0 {
                            if id != 0 { cycle.arrival.get_or_insert(time); }
                            if let Some(next) = cycle.paint_outline(draw, time) { wait = next; }
                            else if cycle.arrival.is_some() { cycle.finish_outline(); }
                            else { wait = f64::INFINITY; }
                        }
                    }
                    LoopTarget::Row(row, by, draw) => {
                        let clip = self.clip;
                        let has_outline = cycle.outline.id != 0;
                        if id == 0 && !has_outline {
                            if sample.is_some() {
                                stage(|s| s.frame.items.push(Item {
                                    clip,
                                    shape: Shape::Row(row.clone(), *by),
                                    curve: gpui::CornerCurve::Circular,
                                }));
                            }
                        } else {
                            let data = if id != 0 {
                                let found = crate::desktop::media::still_tinted(id, tint);
                                if found.is_none() { wait = -1.; }
                                found
                            } else {
                                None
                            };
                            if id == 0 || data.is_some() {
                                let items = row.expanded(*by, &clip);
                                let keep_original = (cycle.restages || !has_outline) && sample.is_some();
                                if has_outline && id != 0 { cycle.arrival.get_or_insert(time); }
                                let mut outline_next: Option<f64> = None;
                                for mut item in items {
                                    if let Shape::Image(image) = &mut item.shape && image.data.id == draw.data.id {
                                        let shifted = image.clone();
                                        let item_clip = item.clip;
                                        if let Some(data) = &data {
                                            image.data = data.clone();
                                            stage(|s| s.frame.items.push(item));
                                        } else if keep_original {
                                            stage(|s| s.frame.items.push(item));
                                        }
                                        if has_outline {
                                            stage(|s| s.clips.push(item_clip));
                                            if let Some(next) = cycle.paint_outline(&shifted, time) {
                                                outline_next = Some(outline_next.map_or(next, |cur| cur.min(next)));
                                            }
                                            stage(|s| { s.clips.pop(); });
                                        }
                                    } else {
                                        stage(|s| s.frame.items.push(item));
                                    }
                                }
                                if has_outline {
                                    if let Some(next) = outline_next { wait = next; }
                                    else if cycle.arrival.is_some() { cycle.finish_outline(); }
                                    else { wait = f64::INFINITY; }
                                }
                            }
                        }
                    }
                }
                wait
            }
            #[cfg(feature = "desktop")]
            Draw::Scene(step) => {
                if let Some((draw, wait)) = step.next(time - staged_at()) {
                    super::image(draw);
                    wait
                } else {
                    -1.
                }
            }
        };
        let (frame, holds) = stage(|s| {
            s.parts.open = None;
            s.preparing = None;
            s.layers.forget(0);
            let mut frame = replace(&mut s.frame, kept);
            frame_log::staged(frame.items.len(), 0, 0);
            frame.measure(self.clip, s.scale);
            let holds = self.wait >= 0. && s.holds(self, &frame.items);
            (frame, holds)
        });
        #[cfg(feature = "desktop")]
        if !holds && matches!(self.draw, Draw::DustPage(..)) {
            self.due = f64::INFINITY;
            return true;
        }
        self.shown = Some(Scene::of_step(frame, spare));
        (self.due, self.follows) = due(time, self.wait);
        holds
    }
}

#[cfg(feature = "desktop")]
impl crate::desktop::media::frame_pictures::ResidentLoop {
    fn paint_outline(self, draw: &crate::desktop::media::Draw, time: f64) -> Option<f64> {
        use crate::desktop::media::Draw;
        use loom_render::{drawing::MaskBand, geometry::Edges, mask_strips, motion::{Preset, TimingCurve}};
        let ease = TimingCurve::new(Preset::EaseOut.control_points());
        let fade = self.arrival.map_or(1., |start| 1. - ease.value((time - start) / 0.2));
        if fade <= 0. { return None; }
        let data = self.silhouette()?;
        let width = f64::from(draw.image.size.width);
        let center = time.rem_euclid(1.5) / 1.5 * (width + 320.) - 160.;
        let opacity = draw.opacity * fade as f32;
        if self.reduced || width <= 48. {
            let phase = (center - width / 2.) / 160.;
            let pulse = if self.reduced { 0. } else if phase < 0. { ease.value(phase + 1.) } else { 1. - ease.value(phase) };
            super::image(Draw { data, opacity: opacity * (0.2 + 0.28 * pulse) as f32, ..draw.clone() });
        } else {
            let band = MaskBand { center, reach: 160., middle: 0.48, rest: 0.2 };
            let bounds = draw.bounds;
            let area = Edges { left: bounds.left().into(), right: bounds.right().into(), top: bounds.top().into(), bottom: bounds.bottom().into() };
            let scale = stage(|s| f64::from(s.scale).max(1.));
            mask_strips::visit(band, area, scale, [1., draw.image.left().into()], |strip, alpha| {
                let r = strip.points(1.);
                super::loom_clip_push(r.x as f32, r.y as f32, r.width as f32, r.height as f32);
                super::image(Draw { data: data.clone(), opacity: opacity * alpha as f32, ..draw.clone() });
                super::loom_clip_pop();
            });
        }
        Some(if self.reduced && self.arrival.is_none() { f64::INFINITY } else { loom_render::drawing::Endless::EVERY })
    }
}

impl Scene {
    #[cfg(feature = "desktop")]
    pub(super) fn retain_dust(&mut self, handle: u64, hides: u32, surface: loom_render::list::Surface, count: usize) {
        if count <= self.parts.iter().filter(|part| matches!(&part.draw, Draw::Dust(step, _) if step.hosted())).count() { return; }
        let wait = 1. / 30.;
        let (due, follows) = due(staged_at(), wait);
        let clip = super::rect(0., 0., surface.width, surface.height);
        let mut kept = self.parts.0.take().map(Rc::unwrap_or_clone).unwrap_or_default();
        kept.retain(|part| !part.hosted_dust());
        let parts = kept.len();
        let mut start = 0;
        let mut number = kept.iter().map(|part| part.number).max().unwrap_or(0);
        let mut keep = |index, items: Range<usize>| {
            number = number.wrapping_add(1);
            let page = DustPage { handle, hides, surface, by: Default::default(), opacity: 1., index, parts };
            Part {
                number, draw: Draw::DustPage(page), clip, rounds: Vec::new(), room: None,
                above: Vec::new(), items, shown: None, wait, due, follows, sampled: staged_at(), recorded: staged_at(),
            }
        };
        let mut list = Vec::with_capacity(parts * 2 + 1);
        for (index, part) in kept.into_iter().enumerate() {
            list.push(keep(index, start..part.items.start));
            start = part.items.end;
            list.push(part);
        }
        list.push(keep(parts, start..self.items().len()));
        self.parts = list.into();
    }

    #[cfg(feature = "desktop")]
    pub(super) fn dust_ranges(&self) -> Vec<Range<usize>> {
        let mut start = 0;
        let mut ranges = Vec::new();
        for part in self.parts.iter().filter(|part| !part.hosted_dust()) {
            ranges.push(start..part.items.start);
            start = part.items.end;
        }
        ranges.push(start..self.items().len());
        ranges
    }

    #[cfg(feature = "desktop")]
    pub(in crate::desktop) fn elapsed_since_stage(&self) -> f64 {
        (self.time - staged_at()).max(0.)
    }

    #[cfg(all(feature = "capture", feature = "desktop"))]
    pub(crate) fn dust_tick(&self) -> Option<f64> {
        self.visible_parts().filter(|part| part.hosted_dust() && part.due.is_finite()).map(|part| part.wait).reduce(f64::min)
    }

    #[cfg(feature = "desktop")]
    pub(super) fn window_track_count(&self) -> usize {
        self.parts.iter().filter(|part| matches!(part.draw, Draw::Spin(_) | Draw::Fade(..))).count()
    }

    pub(in crate::desktop) fn replace_picture(&mut self, old: gpui::ImageId, image: &std::sync::Arc<gpui::RenderImage>, change: [f32; 4]) -> Option<(bool, bool)> {
        let frame = self.frame.as_ref()?;
        let matches = |item: &Item| matches!(&item.shape, Shape::Image(draw) if draw.data.id == old);
        let copy = Item::copied;
        let pictures = frame.pictures.get_or_init(|| {
            let mut map = std::collections::HashMap::new();
            for (index, item) in frame.items.iter().enumerate() {
                let images = match &item.shape {
                    Shape::Image(draw) => std::slice::from_ref(&draw.data.id),
                    Shape::Row(row, _) => &row.pictures,
                    _ => continue,
                };
                for id in images {
                    map.entry(*id).and_modify(|index| *index = None).or_insert(Some(index));
                }
            }
            map
        });
        let index = match pictures.get(&old) {
            Some(found) => (*found)?,
            None => self.parts.iter().find(|part| matches!(part.draw, Draw::Replacement)
                && part.shown.as_ref().is_some_and(|shown| shown.items().iter().any(matches)))?.items.start,
        };
        let is_behind = self.is_behind(&(index..index + 1));
        let original = frame.items.get(index)?;
        let at = self.parts.partition_point(|part| part.items.end <= index);
        let clip = frame.strip.as_ref().map_or(original.clip, |s| s.original_clip(index, original.clip));
        let mut items = if let Some(part) = self.parts.get(at).filter(|part| part.items.contains(&index)) {
            if !matches!(part.draw, Draw::Replacement) { return None; }
            part.shown.as_ref()?.items().iter().map(copy).collect::<Option<Vec<_>>>()?
        } else if let Shape::Row(row, by) = &original.shape {
            row.expanded(*by, &clip)
        } else {
            vec![Item { clip, ..copy(original)? }]
        };
        let mut targets = items.iter_mut().filter(|item| matches(item));
        let item = targets.next()?;
        if targets.next().is_some() || item.clip.is_empty() { return None; }
        let Shape::Image(draw) = &mut item.shape else { return None };
        let previous = draw.bounds;
        if change != [0.; 4] {
            let is_masked = frame.items[..index].iter().any(|item| matches!(item.shape, Shape::Group(super::Group::Mask, _)));
            if is_masked || draw.bounds != draw.image || !change.iter().all(|v| v.is_finite() && v.abs() < 1_000_000.) { return None; }
            let [dx, dy, dw, dh] = change;
            let rect = &mut draw.image;
            rect.origin += gpui::point(gpui::px(dx), gpui::px(dy));
            rect.size.width += gpui::px(dw);
            rect.size.height += gpui::px(dh);
            if rect.is_empty() { return None; }
            draw.bounds = *rect;
        }
        let moving = self.scroll.as_ref().filter(|scroll| scroll.band.items.contains(&index));
        let area = previous.union(&draw.bounds);
        let visible = if is_behind {
            false
        } else if let Some(scroll) = moving {
            let dy = gpui::px((scroll.band.origin - scroll.sample.position) as f32);
            let area = if item.clip == scroll.band.viewport { area } else { area.intersect(&item.clip) };
            !area.is_empty() && (area + gpui::point(gpui::px(0.), dy)).intersects(&scroll.band.viewport.dilate(gpui::px(2.)))
        } else if self.scroll.as_ref().is_some_and(|scroll| scroll.range().contains(&index)) {
            true
        } else {
            let area = area.intersect(&item.clip);
            !area.is_empty() && (frame.viewport.is_empty() || area.intersects(&frame.viewport.dilate(gpui::px(1.))))
        };
        draw.data = image.clone();
        self.overlays = None;
        let shown = Self::of(Frame { items, ..Default::default() });
        let parts = self.parts.edit();
        if let Some(part) = parts.get_mut(at).filter(|part| part.items.start == index) {
            part.shown = Some(shown);
        } else {
            parts.insert(at, Part {
                draw: Draw::Replacement, items: index..index + 1, clip, shown: Some(shown), number: 0,
                rounds: Vec::new(), room: None, above: Vec::new(), wait: f64::INFINITY, due: f64::INFINITY, follows: false, sampled: self.time, recorded: self.time,
            });
        }
        Some((moving.is_some(), visible))
    }

    fn of_step(frame: Frame, spare: Option<Rc<Frame>>) -> Self {
        if let Some(mut storage) = spare && let Some(slot) = Rc::get_mut(&mut storage) {
            *slot = frame;
            let mut scene = Self::default();
            scene.frame = Some(storage);
            return scene;
        }
        Self::of(frame)
    }

    pub(super) fn of(frame: Frame) -> Self {
        let mut scene = Self::default();
        scene.frame = Some(Rc::new(frame));
        scene
    }

    pub(super) fn parts_in(&self, range: &Range<usize>) -> impl Iterator<Item = (&Range<usize>, &Self)> {
        let is_in = |part: &&Part| part.items.start >= range.start && part.items.end <= range.end;
        self.parts.iter().filter(is_in).filter_map(|part| Some((&part.items, part.shown.as_ref()?)))
    }

    #[cfg(feature = "desktop")]
    pub(super) fn leaving(&self, items: &Range<usize>, moves: impl Fn(&Range<usize>) -> bool) -> Option<Self> {
        let has_cycles = !self.cycles_in(items).is_empty();
        let has_arcs = self.arcs().iter().any(|arc| items.contains(&arc.item));
        if self.parts.is_empty() && !has_cycles && !has_arcs {
            return None;
        }
        let is_in = |part: &Part| !part.items.is_empty() && items.start <= part.items.start && part.items.end <= items.end;
        let goes_on = |part: &&Part| is_in(part) && match &part.draw {
            Draw::Particles(step, _) => !step.is_leaf() || !moves(&part.items),
            Draw::Arc(_) => true,
            Draw::Dust(step, _) => !step.hosted(),
            _ => false,
        };
        let parts: Vec<_> = self.parts.iter().filter(goes_on).cloned().collect();
        if parts.is_empty() && !has_cycles && !has_arcs {
            return None;
        }
        let mut scene = Self::default();
        scene.parts = parts.into();
        scene.frame = self.frame.clone();
        Some(scene)
    }

    #[cfg(feature = "desktop")]
    pub(super) fn plays(&self, item: usize) -> bool {
        self.parts.iter().any(|part| part.items.contains(&item))
    }

    #[cfg(feature = "desktop")]
    pub(super) fn leaves(&self) -> impl Iterator<Item = &Range<usize>> {
        self.parts.iter().filter(|part| matches!(&part.draw, Draw::Particles(step, _) if step.is_leaf())).map(|part| &part.items)
    }

    #[cfg(feature = "desktop")]
    pub(super) fn played(&self, items: &Range<usize>, time: f64) -> Vec<(Range<usize>, Rc<Frame>)> {
        let mut turned = Vec::new();
        for part in self.parts.iter() {
            let mut part = part.clone();
            if !part.suspended() && part.play(time, self) && let Some(frame) = part.shown.as_ref().and_then(|shown| shown.frame.clone()) {
                turned.push((part.items, frame));
            }
        }
        for arc in self.arcs().iter().filter(|arc| items.contains(&arc.item)) {
            let shown = arc.play_group(time, &self.items()[arc.items()]);
            turned.extend(shown.and_then(|shown| Some((arc.items(), shown.frame.clone()?))));
        }
        for cycling in self.cycles_in(items) {
            let Some(mut item) = self.items()[cycling.item].copied() else { continue };
            if let Shape::Path(_, fill) = &mut item.shape { *fill = super::Fill::Solid(cycling.color(self.colors(), time)); }
            turned.push((cycling.items(), Rc::new(Frame { items: vec![item], ..Default::default() })));
        }
        turned.sort_by_key(|(items, _)| items.start);
        turned
    }

    pub(super) fn shows_part(&self, part: &Part) -> bool {
        !self.is_behind(&part.items) && self.frame.as_ref().is_none_or(|frame| part.in_view(frame, self.scroll.as_ref()))
    }

    pub(super) fn visible_parts(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|part| self.shows_part(part))
    }

    #[cfg(feature = "desktop")]
    pub(in crate::desktop) fn received_frames(&mut self, watching: &[(u64, u64)], delivered: bool, outline: bool) -> Option<bool> {
        let frame = self.frame.as_ref()?;
        let mut shown = false;
        let mut shared = false;
        let mut seen = std::collections::HashSet::new();
        for part in self.parts.iter_mut() {
            let Draw::Loop(cycle, _) = &mut part.draw else { continue };
            if !watching.contains(&cycle.address()) { continue; }
            if !outline && (cycle.restages || cycle.reports && !delivered) { return None; }
            if !outline { cycle.notified = true; }
            seen.insert(cycle.address());
            if watching.len() > 1 {
                shared |= delivered && cycle.shared();
            }
            part.due = 0.;
            part.follows = true;
            shown |= !frame.is_behind(&part.items) && part.in_view(frame, self.scroll.as_ref());
        }
        let is_answered = |at: &(u64, u64)| seen.contains(at) || delivered && crate::desktop::media::frame_pictures::is_settled(at);
        (shared || watching.iter().all(is_answered)).then_some(shown)
    }

    pub(in crate::desktop) fn update_inline(&mut self, key: u64, data: std::sync::Arc<gpui::RenderImage>, scale: f32, queued: bool) -> Option<bool> {
        let frame = self.frame.as_ref()?;
        let mut found = false;
        let mut changed = false;
        for index in 0..self.parts.len() {
            let part = &self.parts[index];
            let Draw::Inline(id, next) = &part.draw else { continue };
            if *id != key { continue; }
            found = true;
            if frame.is_behind(&part.items) || !part.in_view(frame, self.scroll.as_ref()) { continue; }
            let item = &frame.items[part.items.start];
            let Shape::Image(draw) = &item.shape else { return None };
            let current = next.as_ref().and_then(|f| f.items.first())
                .or_else(|| part.shown.as_ref()?.items().first()).unwrap_or(item);
            if matches!(&current.shape, Shape::Image(image) if image.data.id == data.id) { continue; }
            let shape = Shape::Image(crate::desktop::media::Draw { data: data.clone(), ..draw.clone() });
            let mut picture = Frame::default();
            picture.items.push(Item { clip: item.clip, curve: item.curve, shape });
            picture.measure(part.clip, scale);
            let part = &mut self.parts.edit()[index];
            part.draw = Draw::Inline(key, Some(Rc::new(picture)));
            part.due = 0.;
            if queued { part.accept_inline(); }
            if self.overlays.as_ref().is_some_and(|page| !page.moves(index)) { self.overlays = None; }
            changed = true;
        }
        if changed {
            stage(|s| s.lingering.push(data));
        }
        found.then_some(changed)
    }

    pub(in crate::desktop) fn accept_inline(&mut self) {
        for index in 0..self.parts.len() {
            let part = &self.parts[index];
            if part.due == 0. && matches!(part.draw, Draw::Inline(_, Some(_))) {
                self.parts.edit()[index].accept_inline();
            }
        }
    }

    pub fn has_parts(&self) -> bool {
        self.visible_parts().next().is_some()
    }

    pub(in crate::desktop) fn same_overlay_frame(&self, other: &Self) -> bool {
        if !self.keeps_overlays() || !other.keeps_overlays()
            || self.parts.len() != other.parts.len() || self.stops() != other.stops() || !self.cycles_alike(other)
        { return false; }
        let mut start = 0;
        for (a, b) in self.parts.iter().zip(other.parts.iter()) {
            if a.items != b.items || a.items.start < start { return false; }
            if let (Draw::Arc(left), Draw::Arc(right)) = (&a.draw, &b.draw)
                && a.clip == b.clip && left.same_motion(right)
            {
                if self.items()[start..a.items.start] != other.items()[start..b.items.start] { return false; }
                start = a.items.end;
            } else if self.look(a) != other.look(b) {
                return false;
            }
        }
        self.items()[start..] == other.items()[start..]
    }

    pub(in crate::desktop) fn repeats_picture(&self, previous: &Self, window: &gpui::Window) -> bool {
        if self.handing_over() { return self.scroll.is_none() && self.repeats_navigation(previous); }
        if let Some(scroll) = &self.scroll
            && previous.scroll.as_ref().is_none_or(|p| !scroll.repeats_at(self.time, p, previous.time, window))
        { return false; }
        let mut due = self.scroll.is_some();
        for (before, after) in previous.parts.iter().zip(self.parts.iter()) {
            if before.due > self.time && before.sampled == after.sampled || !previous.shows_part(before) { continue; }
            #[cfg(feature = "desktop")]
            if matches!(before.draw, Draw::Spin(_)) {
                if self.look(after) != previous.look(before) { return false; }
                due = true;
                continue;
            }
            if matches!(before.draw, Draw::Quad(_)) && previous.look(before).0 == self.look(after).0 {
                due = true;
                continue;
            }
            if !before.is_loop() && before.inline().is_none() { return false; }
            let ([a], [b]) = (previous.look(before).0, self.look(after).0) else { return false };
            let (Shape::Image(a), Shape::Image(b)) = (&a.shape, &b.shape) else { return false };
            if a.data.id != b.data.id && a.data.as_bytes(0).is_none_or(|bytes| b.data.as_bytes(0) != Some(bytes)) { return false; }
            due = true;
        }
        (due || self.visible_cycles().next().is_some()) && self.same_cycle_colors(previous.time)
    }

    pub(in crate::desktop) fn matches_underlay(&self, other: &Self, end: usize) -> bool {
        if end > other.items().len() || self.scroll.is_some() || other.scroll.is_some()
            || !self.cycles_in(&(0..self.items().len())).is_empty() || !other.cycles_in(&(0..end)).is_empty()
        { return false; }
        if self.parts.is_empty() && other.parts.is_empty() {
            self.items() == &other.items()[..end] && self.stops() == other.stops()
        } else {
            self.same_blink(other, end)
        }
    }

    pub(super) fn same_blink(&self, other: &Self, end: usize) -> bool {
        let ([a], [b]) = (&*self.parts, &*other.parts) else { return false };
        let blink = |part: &Part| matches!(part.draw, Draw::Quad(TimedQuad { clock: QuadClock::Blink(_), .. }));
        if !blink(a) || !blink(b) || a.items.start != b.items.start || b.items.end > end { return false; }
        let caret = self.look(a).0;
        matches!(caret, [] | [Item { shape: Shape::Quad(_, _, super::Fill::Solid(_), ..), .. }])
            && caret == other.look(b).0
            && self.items()[..a.items.start] == other.items()[..b.items.start]
            && self.items()[a.items.end..] == other.items()[b.items.end..end]
            && self.stops() == other.stops()
    }

    pub(super) fn parts_alike(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len() && self.parts.iter().zip(other.parts.iter()).all(|(a, b)| a.items == b.items && self.look(a) == other.look(b))
    }

    fn look<'a>(&'a self, part: &'a Part) -> (&'a [Item], &'a [Stop]) {
        part.shown.as_ref().map_or_else(|| (&self.items()[part.items.clone()], self.stops()), |shown| (shown.items(), shown.stops()))
    }

    #[cfg(test)]
    pub(in crate::desktop) fn particle_due(&self) -> Option<f64> {
        self.visible_parts().find(|part| part.is_particle()).map(|part| part.due)
    }

    fn next_arc(&self) -> Option<f64> {
        self.parts.iter().filter(|part| matches!(part.draw, Draw::Arc(_)) && self.shows_part(part))
            .map(|part| part.due).reduce(f64::min)
    }

    pub(super) fn next_part(&self, follows: bool) -> Option<f64> {
        let mut next = None;
        let mut arc = None;
        for part in self.parts.iter() {
            if part.follows != follows || !part.due.is_finite() || next.is_some_and(|at| part.due >= at) {
                continue;
            }
            if part.suspended() || !self.shows_part(part) {
                continue;
            }
            if follows || !part.is_particle() || arc.get_or_insert_with(|| self.next_arc()).is_none_or(|at| {
                let refresh = loom_host_refresh();
                part.due.max(self.time + refresh) + refresh < at
            }) {
                next = Some(part.due);
            }
        }
        next
    }

    pub fn next_look(&self) -> Option<f64> {
        if self.scrolling() || self.advancing() { Some(self.time) } else { self.next_part(true) }
    }

    fn blink_changed(&self, part: &Part, time: f64) -> bool {
        let Draw::Quad(TimedQuad { clock: QuadClock::Blink(clock), .. }) = &part.draw else { return false };
        let visible = !self.look(part).0.is_empty();
        clock.sample(time - staged_at()).0 != visible
    }

    #[cfg(feature = "desktop")]
    pub(in crate::desktop) fn catch_up(&mut self, shown: Option<&Self>) {
        for at in 0..self.parts.len() {
            let part = &self.parts[at];
            if part.recorded >= self.time || !part.is_particle() || part.suspended() || !self.shows_part(part) { continue; }
            let last = shown.and_then(|scene| scene.parts.iter().find(|last| last.plays_like(part)));
            let part = &mut self.parts.edit()[at];
            if let Some(last) = last {
                part.shown = last.shown.clone();
                (part.wait, part.due, part.follows, part.sampled) = (last.wait, last.due, last.follows, last.sampled);
                if part.due > self.time { continue; }
            }
            if !part.play(self.time, &Self::default()) {
                part.shown = None;
                part.retry();
            }
        }
    }

    pub fn step(&self, time: f64) -> Option<Self> {
        self.clone().advance_parts(time, self)
    }

    pub(super) fn advance_parts(mut self, time: f64, source: &Scene) -> Option<Self> {
        self.time = time;
        self.reuse_layers(source.time)?;
        if let Some(scroll) = &mut self.scroll { scroll.advance(time)?; }
        let direct = self.overlays.as_ref().is_some_and(|page| page.direct());
        let turns_arc = self.next_arc().is_some_and(|at| at <= time);
        let through = if self.scroll.is_some() && !turns_arc { time + 1e-9 } else { time };
        for i in 0..self.parts.len() {
            let part = &self.parts[i];
            if part.due > through && !(self.scroll.is_some() && source.blink_changed(part, time)) { continue; }
            if part.suspended() || !source.shows_part(part) { continue; }
            let part = &mut self.parts.edit()[i];
            let previous = part.due;
            if direct {
                part.sampled = time;
                (part.due, part.follows) = due(time, part.wait);
            } else if !part.play(time, source) || self.scroll.as_ref().is_some_and(|scroll| !part.can_move_in(&scroll.band.items)) {
                return None;
            }
            if turns_arc && part.is_particle() && !part.follows && previous + part.wait > time {
                part.due = previous + part.wait;
            }
        }
        Some(self)
    }
}

pub fn loom_part_begin() {
    stage(|s| {
        s.parts.open = s.can_play().then_some(s.frame.items.len());
    });
}

pub fn loom_part_end(wait: f64, draw: extern "C" fn(u32, f64) -> f64) -> u32 {
    stage(|s| {
        let clip = s.clips.last().copied().filter(|clip| (0. ..f64::INFINITY).contains(&wait) && !clip.is_empty());
        let (Some(start), Some(clip)) = (s.parts.open.take(), clip) else { return 0 };
        s.add_part(Draw::Host(draw), clip, start..s.frame.items.len(), wait)
    })
}

#[test]
fn a_step_reuses_a_small_matching_spare_and_leaves_the_page_buffer_alone() {
    let mut stage = Stage::default();
    let items = Vec::with_capacity(32);
    let buffer = items.as_ptr();
    let small = Rc::new(Frame { items, snapshot: 42, ..Default::default() });
    let address = Rc::as_ptr(&small);
    stage.spares.push(small);
    stage.spares.push(Rc::new(Frame { items: Vec::with_capacity(1024), ..Default::default() }));
    let (next, spare) = stage.step_items(30);
    assert_eq!(next.as_ptr(), buffer);
    assert!(next.is_empty());
    let shown = Scene::of_step(Frame { items: next, ..Default::default() }, spare);
    let frame = shown.frame.as_ref().unwrap();
    assert_eq!(Rc::as_ptr(frame), address);
    assert_eq!(frame.snapshot, 0);
    assert_eq!(stage.spares.len(), 1);
    assert_eq!(stage.spares[0].items.capacity(), 1024);
    assert_eq!(stage.step_items(usize::MAX).0.capacity(), super::MIN_SHRUNK_ITEMS);
    assert_eq!(stage.step_items(0).0.capacity(), 0);
}

#[test]
fn a_shared_or_observed_frame_cannot_become_step_storage() {
    let mut stage = Stage::default();
    stage.frame.items = Vec::with_capacity(64);
    let shared = Rc::new(Frame { items: Vec::with_capacity(32), snapshot: 42, ..Default::default() });
    stage.recycle(shared.clone());
    assert!(stage.spares.is_empty());
    assert_eq!(shared.snapshot, 42);
    let observer = Rc::downgrade(&shared);
    stage.recycle(shared);
    assert!(observer.upgrade().is_none());
    assert!(stage.spares.is_empty());
    let unique = Rc::new(Frame { items: Vec::with_capacity(32), snapshot: 7, ..Default::default() });
    let address = Rc::as_ptr(&unique);
    stage.recycle(unique);
    let (items, spare) = stage.step_items(30);
    assert_eq!(items.capacity(), 32);
    assert_eq!(Rc::as_ptr(spare.as_ref().unwrap()), address);
    assert_eq!(stage.frame.items.capacity(), 64);
}

#[test]
fn a_changing_part_starts_from_its_last_step_and_can_disappear() {
    use super::{begin, end, loom_quad, rect, reset};
    thread_local! { static INITIAL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    extern "C" fn draw(_: u32, elapsed: f64) -> f64 {
        INITIAL.set(stage(|s| s.frame.items.capacity()));
        let count = match elapsed.round() as u32 {
            0 => 30,
            1 => 12,
            2 => 0,
            3 => 80,
            _ => 1,
        };
        for x in 0..count {
            loom_quad(x as f32, 0., 1., 4., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        }
        0.25
    }

    let _guard = crate::desktop::media::tests::exclusive();
    reset();
    begin(rect(0., 0., 100., 10.), 1.);
    loom_part_begin();
    assert_ne!(loom_part_end(draw(0, 0.), draw), 0);
    let original = end();
    let mut scene = original.clone();
    for (i, (initial, count)) in [(32, 12), (16, 0), (0, 80), (super::MIN_SHRUNK_ITEMS, 1)].into_iter().enumerate() {
        scene = scene.step(original.time + (i + 1) as f64).unwrap();
        assert_eq!(INITIAL.get(), initial);
        assert_eq!(scene.parts[0].shown.as_ref().unwrap().items().len(), count);
    }
    assert_eq!(original.items().len(), 30);
    reset();
}

#[test]
fn only_a_step_that_changes_a_part_copies_the_list() {
    use super::{begin, end, loom_quad, rect, reset};
    extern "C" fn draw(_: u32, _: f64) -> f64 {
        loom_quad(0., 0., 1., 4., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        1.
    }

    let _guard = crate::desktop::media::tests::exclusive();
    reset();
    begin(rect(0., 0., 100., 10.), 1.);
    loom_part_begin();
    assert_ne!(loom_part_end(draw(0, 0.), draw), 0);
    let scene = end();
    let due = scene.parts[0].due;
    let waiting = scene.step(scene.time).unwrap();
    assert_eq!(scene.parts.as_ptr(), waiting.parts.as_ptr());
    let played = waiting.step(due).unwrap();
    assert_ne!(played.parts.as_ptr(), scene.parts.as_ptr());
    assert!(played.parts[0].due > due);
    assert_eq!(waiting.parts[0].due, due);
    assert_eq!(scene.parts[0].due, due);
    assert!(scene.parts[0].shown.is_none());
    assert_eq!(played.parts[0].shown.as_ref().unwrap().items().len(), 1);
    reset();
}

#[test]
fn each_clock_takes_the_earliest_visible_finite_deadline() {
    let part = |at: usize, due, follows| Part {
        number: at as u32,
        draw: Draw::Replacement,
        clip: Default::default(),
        rounds: Vec::new(),
        room: None,
        above: Vec::new(),
        items: at..at + 1,
        shown: None,
        wait: 0.,
        due,
        follows,
        sampled: 0.,
        recorded: 0.,
    };
    let mut scene = Scene::of(Frame { hidden: 1, ..Default::default() });
    scene.parts = vec![
        part(0, 1., false),
        part(1, 7., false),
        part(2, f64::NEG_INFINITY, false),
        part(3, 4., true),
        part(4, f64::NAN, true),
        part(5, 5., false),
        part(6, 5., false),
        part(7, 9., false),
    ].into();
    assert_eq!(scene.next_part(false), Some(5.));
    assert_eq!(scene.next_part(true), Some(4.));
    scene.parts.edit()[3].due = f64::INFINITY;
    assert_eq!(scene.next_part(true), None);
}

#[test]
fn empty_scenes_have_no_shared_list_to_allocate_or_detach() {
    let mut scene = Scene::default();
    scene.accept_inline();
    assert!(scene.parts.0.is_none());
    let copy = scene.step(0.).unwrap();
    assert!(copy.parts.0.is_none());
}

#[test]
fn a_packed_row_accepts_one_picture_change_and_keeps_the_other_instances() {
    use crate::desktop::media::{Draw, tests::dummy_image};
    let clip = super::rect(0., 0., 360., 72.);
    let mut stage = Stage { clips: vec![clip], ..Stage::default() };
    let first = dummy_image(1, 1);
    let shared = dummy_image(2, 2);
    let last = dummy_image(4, 4);
    for (i, data) in [&first, &shared, &shared, &last].into_iter().enumerate() {
        let rect = super::rect(i as f32 * 64., 8., 48., 48.);
        stage.frame.items.push(Item {
            shape: Shape::Image(Draw::whole(rect, data.clone())),
            clip, curve: gpui::CornerCurve::Circular,
        });
    }
    stage.retain_row(&mut super::replay::LoomStretch::default());
    assert_eq!(stage.frame.items.len(), 1);
    let mut scene = Scene::of(stage.frame);
    let original = scene.clone();
    let mut id = first.id;
    assert!(scene.replace_picture(shared.id, &first, [0.; 4]).is_none());
    assert!(scene.replace_picture(id, &last, [f32::NAN; 4]).is_none());
    for _ in 0..100 {
        let next = dummy_image(24, 24);
        assert_eq!(scene.replace_picture(id, &next, [0.; 4]), Some((false, true)));
        id = next.id;
        let part = scene.parts_in(&(0..1)).next().unwrap().1;
        assert_eq!(part.items().len(), 4);
        for (item, expected) in part.items().iter().zip([id, shared.id, shared.id, last.id]) {
            let Shape::Image(draw) = &item.shape else { panic!() };
            assert_eq!(draw.data.id, expected);
            assert_eq!(item.clip, clip);
        }
    }
    assert!(original.parts.is_empty());
    assert_eq!(scene.parts.len(), 1);
}

#[test]
fn a_scroll_samples_a_caret_at_its_transition_before_the_idle_wakeup() {
    use super::{ScrollBand, begin, end, loom_quad, rect};
    use loom_render::{presentation::Motion, runtime::HostedBlink};

    let _guard = crate::desktop::media::tests::exclusive();
    let viewport = rect(0., 0., 100., 60.);
    let start = staged_at();
    let motion = Motion::to(start, 0., 0., 20., 2.).unwrap();
    begin(viewport, 1.);
    loom_quad(0., 10., 40., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
    loom_quad(70., 10., 2., 20., 0., 0., 0., 0., 0x00ffffff, 0., 0);
    stage(|s| s.put_blink(1, HostedBlink { color: 0x00ffffff, elapsed: 0., interval: 0.5 }));
    let mut scene = end();
    scene.carry(ScrollBand { generation: 5, items: 0..1, viewport, prepared: 0. ..=20., origin: 0., motion }, start).unwrap();
    for (after, visible) in [(0.495, true), (0.505, false), (1.005, true)] {
        scene = scene.step(start + after).unwrap();
        assert_eq!(!scene.look(&scene.parts[0]).0.is_empty(), visible);
    }
}

#[test]
fn restarting_a_visible_caret_beside_a_gradient_only_changes_its_deadline() {
    use super::{begin, end, loom_gradient, loom_gradient_stop, loom_quad, rect};
    use loom_render::runtime::HostedBlink;

    let _guard = crate::desktop::media::tests::exclusive();
    let start = staged_at();
    let arrange = |ink, elapsed| {
        begin(rect(0., 0., 100., 60.), 1.);
        loom_gradient(45.);
        loom_gradient_stop(0., ink);
        loom_gradient_stop(1., 0x4080c0ff);
        loom_quad(0., 0., 40., 60., 0., 0., 0., 0., 0, 0., 0);
        loom_quad(70., 10., 2., 20., 0., 0., 0., 0., 0x00ffffff, 0., 0);
        stage(|s| s.put_blink(1, HostedBlink { color: 0x00ffffff, elapsed, interval: 0.5 }));
        loom_quad(80., 0., 8., 20., 0., 0., 0., 0., 0xffcc00ff, 0., 0);
        end()
    };
    let color = 0x102030ff;
    let mut scene = arrange(color, 0.);
    let mut changes = 0;
    for tick in 1..=6 {
        scene = scene.step(start + 0.5 * f64::from(tick) + 0.02).unwrap();
        changes += usize::from(!arrange(color, 0.).looks_like(&scene));
        assert!(arrange(color, 0.5 * f64::from(tick)).looks_like(&scene));
        assert!(!arrange(0x801020ff, 0.).looks_like(&scene));
    }
    assert_eq!(changes, 3);
}
