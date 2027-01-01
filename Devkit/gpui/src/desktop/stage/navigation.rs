use super::{Scene, Shape, Stage, cycle, group, stage, staged_at, text};
use crate::desktop::glass::Panel;
use gpui::{App, Bounds, EffectContents, EffectFormat, EffectImage, EffectTexture, ScaledPixels, Window};
use loom_bridge::FiniteTrack;
use loom_render::motion::pages::{StageGeometry, SwipePhase, SwipeTracker};
use loom_render::{presentation::{Motion, Sample}, runtime::PageLayout};
use safer_ffi::prelude::*;
use std::{collections::VecDeque, ops::Range, rc::Rc, sync::Arc};

const LIMIT: u64 = 48 << 20;
const MAX_TRACKS: usize = 16;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomPageTrack {
    pub clock: u64,
    pub layer: u64,
    pub view: u64,
    pub time: f64,
    pub target: f64,
    pub base: f64,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub grip_left: f64,
    pub grip_width: f64,
    pub first: usize,
    pub end: usize,
    pub views: usize,
    pub tracks: usize,
    pub property: u8,
    pub extent: f64,
    pub distance: f64,
    pub speed: f64,
    pub depth: f64,
    pub active_x: f64,
    pub previous_x: f64,
    pub active: bool,
    pub full: bool,
    pub rtl: bool,
    pub inverted: bool,
    pub shape_x: f64,
    pub shape_y: f64,
    pub shape_width: f64,
    pub shape_height: f64,
    pub stroke_width: f64,
    pub stroke: u32,
}

impl LoomPageTrack {
    fn axis(self) -> u8 { match self.property { 3 => 1, 4..=12 => 0, axis => axis } }
}

#[derive(Clone, Copy)]
struct SheetContact {
    y: f64,
    time: f64,
    sample: Sample,
}

#[derive(Clone)]
struct Track {
    spec: LoomPageTrack,
    clock: Option<FiniteTrack>,
    anchor: f64,
    continuation: Option<Motion>,
    finger: Option<SheetContact>,
}

impl Track {
    fn end(&self) -> f64 {
        if self.finger.is_some() { return self.anchor; }
        self.continuation.map_or(self.anchor + self.clock.as_ref().map_or(0., |c| c.end - self.spec.time), |motion| motion.end_time())
    }

    fn position(&self, time: f64) -> f64 {
        if let Some(finger) = self.finger { return finger.sample.position; }
        match self.continuation {
            Some(motion) => motion.sample(time).position,
            None => self.clock.as_ref().map_or(0., |c| c.value(self.spec.time + (time - self.anchor))) + self.spec.target,
        }
    }

    fn sample(&self, time: f64) -> Sample {
        if let Some(finger) = self.finger { return finger.sample; }
        if let Some(motion) = self.continuation { return motion.sample(time); }
        let t = self.spec.time + (time - self.anchor);
        let value = |at| self.clock.as_ref().map_or(0., |c| c.value(at)) + self.spec.target;
        let finished = time >= self.end();
        let velocity = if finished { 0. } else { (value(t + 0.00001) - value(t - 0.00001)) / 0.00002 };
        Sample { position: value(t), velocity, finished }
    }

    fn catches(&self, x: f64, y: f64, time: f64) -> bool {
        let spec = self.spec;
        spec.property == 1 && spec.grip_width > 0. && time < self.end()
            && (spec.grip_left..spec.grip_left + spec.grip_width).contains(&x)
            && (0.0..32.).contains(&(y - self.position(time)))
    }

    fn carries(&self, item: &super::Item, scale: f32) -> bool {
        let spec = self.spec;
        let Shape::Backdrop(blur) = &item.shape else { return spec.property < 5 || !matches!(item.shape, Shape::Glass(_)) };
        let fills = |area| crate::desktop::blend::area(area, scale) == crate::desktop::blend::area(blur.bounds, scale);
        match spec.property {
            0..5 => true,
            5 => fills(item.clip.intersect(&blur.bounds)),
            6 => {
                let [x, y, w, h] = [spec.shape_x, spec.shape_y, spec.shape_width, spec.shape_height].map(|side| side as f32);
                spec.stroke_width == 0. && blur.radii == Default::default() && fills(super::rect(x, y, w, h))
            }
            _ => false,
        }
    }

    fn drag(&mut self, phase: gpui::TouchPhase, y: f64, time: f64) {
        use gpui::TouchPhase::*;
        let Some(clock) = &self.clock else { return };
        let mut finger = self.finger.unwrap_or_else(|| SheetContact { y, time, sample: self.sample(time) });
        if y != finger.y {
            let dy = y - finger.y;
            finger.sample.position += dy;
            if time > finger.time { finger.sample.velocity = (dy / (time - finger.time)).clamp(-8000., 8000.); }
            (finger.y, finger.time) = (y, time);
        }
        if matches!(phase, Started | Moved) {
            self.finger = Some(finger);
            return;
        }
        self.finger = None;
        let speed = if phase == Cancelled || time - finger.time > 0.04 { 0. } else { finger.sample.velocity };
        self.continuation = Motion::to(time, finger.sample.position, speed, self.spec.target + clock.to, clock.end - clock.start);
        self.publish();
    }

    fn publish(&self) {
        let spec = self.spec;
        if let (Some(motion), Some(clock)) = (self.continuation, &self.clock) {
            loom_bridge::continue_window_track(spec.clock, spec.layer, spec.axis(), clock.start,
                self.anchor - spec.time, spec.target, motion);
        }
    }

    fn release_section(&mut self) {
        let Some(clock) = &self.clock else { return };
        if self.spec.speed == 0. || self.spec.property != 0 { return; }
        let duration = clock.end - clock.start;
        if duration <= 0. || !duration.is_finite() { return; }
        let from = clock.value(clock.start);
        let distance = clock.to - from;
        let limit = 3. * distance.abs() / duration;
        let speed = self.spec.speed.clamp(-limit, limit);
        self.continuation = Motion::to(self.anchor + (clock.start - self.spec.time),
            self.spec.target + from, speed, self.spec.target + clock.to, duration);
    }

    fn follow(&mut self, old: &Self) {
        let Some(clock) = &self.clock else { return };
        if old.spec.layer == self.spec.layer && old.clock.as_ref().is_some_and(|c| c.start == clock.start) && old.spec.target == self.spec.target {
            self.continuation = old.continuation;
            self.finger = old.finger;
        } else if !clock.has_keyframes() && self.anchor < old.end() {
            let sample = old.sample(self.anchor);
            self.continuation = Motion::to(self.anchor, sample.position, sample.velocity, self.spec.target + clock.to, self.end() - self.anchor);
        }
    }
}

#[derive(Default)]
pub(super) struct Draft {
    tracks: Vec<Track>,
    pub(super) marks: Vec<(usize, u16)>,
    size: [u32; 2],
    pub(super) rejected: bool,
}

fn bytes([w, h]: [u32; 2], count: usize) -> Option<u64> {
    let cost = u64::from(w).checked_mul(u64::from(h))?.checked_mul(4)?.checked_mul(count as u64)?;
    (cost > 0 && cost <= LIMIT).then_some(cost)
}

pub(in crate::desktop) fn reject() {
    stage(|s| s.navigation.rejected = true);
}

pub(crate) fn offer(spec: LoomPageTrack) -> bool {
    if spec.extent != 0. { return stage(|s| s.offer(spec, None)); }
    let Some(clock) = loom_bridge::window_track(spec.clock, spec.layer, spec.axis(), spec.tracks) else {
        stage(|s| s.navigation.tracks.clear());
        return false;
    };
    stage(|s| s.offer(spec, clock))
}

impl Stage {
    pub(in crate::desktop) fn offer(&mut self, spec: LoomPageTrack, clock: impl Into<Option<FiniteTrack>>) -> bool {
        let clock = clock.into();
        let draft = &mut self.navigation;
        let size = [self.frame.viewport.size.width, self.frame.viewport.size.height].map(|side| (f32::from(side) * self.scale).ceil() as u32);
        if !self.is_painting || draft.rejected || !super::loom_glass_supported() || super::SHOWS_DAMAGE.get()
            || ![spec.time, spec.target, spec.base, spec.shape_x, spec.shape_y, spec.shape_width, spec.shape_height, spec.stroke_width, spec.width, spec.height, spec.grip_left, spec.grip_width, spec.left, spec.top, spec.extent, spec.distance, spec.speed, spec.depth, spec.active_x, spec.previous_x].into_iter().all(f64::is_finite)
            || spec.property > 12 || spec.property >= 5 && (spec.shape_width <= 0. || spec.shape_height <= 0.)
            || spec.width <= 0. || spec.height <= 0. || clock.as_ref().is_some_and(|c| !c.end.is_finite() || c.end <= spec.time)
            || clock.is_none() && (spec.extent <= 0. || spec.depth <= 0. || spec.tracks != 2 || spec.property != 0)
            || !(1..=MAX_TRACKS).contains(&spec.tracks) || spec.first >= spec.end || spec.end > spec.views
            || draft.tracks.len() >= spec.tracks || bytes(size, 1).is_none()
            || draft.tracks.iter().any(|other| other.spec.view == spec.view && other.spec.property == spec.property
                && other.spec.first < spec.end && spec.first < other.spec.end)
        {
            draft.tracks.clear();
            return false;
        }
        draft.size = size;
        let mut track = Track { spec, clock, anchor: staged_at(), continuation: None, finger: None };
        track.release_section();
        draft.tracks.push(track);
        true
    }
}

pub(super) struct PageCuts {
    ranges: [[usize; 3]; 2],
    marks: Box<[(usize, u16)]>,
}

impl Draft {
    fn page_ranges(&self) -> Option<[[usize; 3]; 2]> {
        let [a, b] = self.tracks.as_slice() else { return None };
        let ranges = [a.spec, b.spec];
        if ranges.iter().any(|spec| spec.property != 0)
            || a.spec.first < b.spec.end && b.spec.first < a.spec.end { return None; }
        Some(ranges.map(|s| [s.views, s.first, s.end]))
    }

    pub(super) fn page_cuts(&self) -> Option<Box<PageCuts>> {
        if self.marks.is_empty() { return None; }
        Some(Box::new(PageCuts { ranges: self.page_ranges()?, marks: self.marks.as_slice().into() }))
    }

    pub(super) fn restore_cuts(&mut self, cuts: Option<&PageCuts>) -> bool {
        let Some(cuts) = cuts else { return false };
        if self.page_ranges() != Some(cuts.ranges) { return false; }
        self.marks.clear();
        self.marks.extend_from_slice(&cuts.marks);
        true
    }

    fn mask(&self, index: usize) -> u16 {
        self.tracks.iter().enumerate().fold(0, |mask, (i, track)| {
            if (track.spec.first..track.spec.end).contains(&index) { mask | (1 << i) } else { mask }
        })
    }

    fn boundaries(&self, layout: &PageLayout, elements: impl Iterator<Item=u32>) -> Option<VecDeque<(usize, u16)>> {
        let spec = self.tracks.first()?.spec;
        let tree = &layout.layout.tree;
        let mut root = layout.root();
        for _ in 0..128 {
            if spec.views <= 1 { break; }
            let &[only] = tree.children(root) else { break };
            root = only;
        }
        let children = tree.children(root);
        if children.len() != spec.views || self.tracks.len() != spec.tracks { return None; }
        let mut masks = vec![0; tree.nodes.len()];
        for (index, &child) in children.iter().enumerate() {
            masks[child as usize] = self.mask(index);
        }
        let fades = self.tracks.iter().enumerate().fold(0u16, |mask, (i, track)| {
            if track.spec.property == 2 { mask | (1 << i) } else { mask }
        });
        let mut previous = 0;
        let mut child = root;
        let mut cuts = VecDeque::new();
        for (at, mut e) in elements.enumerate() {
            for _ in 0..128 {
                if e == root || e == layout.root() { break; }
                let parent = tree.nodes.get(e as usize)?.parent;
                if parent == root { break; }
                e = parent;
            }
            let mask = *masks.get(e as usize)?;
            if mask != previous || mask & fades != 0 && child != e {
                cuts.push_back((at, mask));
                previous = mask;
            }
            child = e;
        }
        Some(cuts)
    }

    pub(super) fn active(&self) -> bool { !self.tracks.is_empty() }
}

pub(in crate::desktop) fn boundaries(layout: Option<&PageLayout>, elements: impl Iterator<Item=u32>) -> VecDeque<(usize, u16)> {
    stage(|s| layout.and_then(|layout| s.navigation.boundaries(layout, elements)).unwrap_or_default())
}

pub(in crate::desktop) fn mark(mask: u16) {
    stage(|s| s.navigation.marks.push((s.frame.items.len(), mask)));
}

#[derive(Clone, Default)]
struct Span {
    patch: Option<Bounds<ScaledPixels>>,
    tail: Range<usize>,
    items: Range<usize>,
    tracks: u16,
    fixed: Vec<(gpui::ContentMask<gpui::Pixels>, gpui::CornerCurve, gpui::PaintQuad)>,
}

#[derive(Clone)]
struct Plan {
    tracks: Vec<Track>,
    spans: Vec<Span>,
    opaque: bool,
    front_cover: Option<Bounds<ScaledPixels>>,
    size: [u32; 2],
    scale: f32,
    end: f64,
}

impl Plan {
    fn replaces_page(&self, index: usize, area: Bounds<ScaledPixels>, opacity: f32) -> bool {
        match index {
            0 => self.opaque,
            1 => opacity == 1. && self.front_cover == Some(area),
            _ => false,
        }
    }

    fn sample(&self, mask: u16, time: f64, finger: Option<Finger>) -> ([f32; 2], f32, Bounds<ScaledPixels>, group::Transform) {
        let (mut x, mut y) = (0., 0.);
        let mut opacity = 1.;
        let (mut zoom, mut vertical) = (1., 1.);
        let mut shape = group::Transform::default();
        let scale = f64::from(self.scale);
        let mut clip = [0., 0., f64::from(self.size[0]), f64::from(self.size[1])];
        let mut clipped = None;
        for (i, track) in self.tracks.iter().enumerate().rev() {
            if mask & (1 << i) == 0 { continue; }
            let spec = track.spec;
            let value = if let Some(finger) = finger {
                let (x, alpha) = finger.pose(spec, finger.tracker.distance);
                opacity *= f64::from(alpha);
                x
            } else { track.position(time) };
            if clipped != Some(spec.view) {
                clipped = Some(spec.view);
                clip[0] = clip[0].max((spec.left * zoom + x) * scale);
                clip[1] = clip[1].max((spec.top * vertical + y) * scale);
                clip[2] = clip[2].min(((spec.left + spec.width) * zoom + x) * scale);
                clip[3] = clip[3].min(((spec.top + spec.height) * vertical + y) * scale);
            }
            match spec.property {
                0 => x += (value - spec.base) * zoom,
                1 => y += (value - spec.base) * vertical,
                4 => clip[2] = clip[2].min(((spec.base + value.max(0.)) * zoom + x) * scale),
                3 => clip[3] = clip[3].min(((spec.base + value.max(0.)) * vertical + y) * scale),
                5 | 7 | 8 => {
                    let factor = value.max(0.);
                    if spec.property != 8 {
                        x += (spec.shape_x + spec.shape_width * 0.5) * zoom * (1. - factor);
                        zoom *= factor;
                    }
                    if spec.property != 7 {
                        y += (spec.shape_y + spec.shape_height * 0.5) * vertical * (1. - factor);
                        vertical *= factor;
                    }
                }
                9 => clip[0] = clip[0].max(((spec.shape_x + value) * zoom + x) * scale),
                10 => clip[1] = clip[1].max(((spec.shape_y + value) * vertical + y) * scale),
                11 => clip[2] = clip[2].min(((spec.shape_x + spec.shape_width - value) * zoom + x) * scale),
                12 => clip[3] = clip[3].min(((spec.shape_y + spec.shape_height - value) * vertical + y) * scale),
                6 => {
                    shape.rect = [spec.shape_x, spec.shape_y, spec.shape_width, spec.shape_height].map(|v| (v * scale) as f32);
                    shape.radius = (value.max(0.) * scale) as f32;
                }
                _ => opacity *= value.clamp(0., 1.),
            }
        }
        let [l, t, r, b] = clip.map(|v| ScaledPixels::from(v.round() as f32));
        shape.zoom = [zoom as f32, vertical as f32];
        let offset = [x, y].map(|v| if zoom == 1. && vertical == 1. { (v * scale).round() as f32 } else { (v * scale) as f32 });
        (offset, opacity as f32, Bounds::from_corners(gpui::point(l, t), gpui::point(r, b)), shape)
    }
}

pub(super) fn texture(size: [u32; 2]) -> Rc<EffectImage> {
    Rc::new(EffectImage {
        texture: EffectTexture { size, format: EffectFormat::Rgba8Unorm, mip_levels: 1 },
        contents: EffectContents::Kept,
    })
}

#[derive(Clone)]
enum Layer {
    Fixed,
    Texture(Rc<EffectImage>, Bounds<ScaledPixels>),
    Dim(f32),
    Stroke(f32, u32),
    Blur(gpui::Bounds<gpui::Pixels>, Box<crate::desktop::backdrop::Backdrop>),
    Glass(crate::desktop::glass::Glass, Rc<Panel>),
}

impl Layer {
    fn bytes(&self) -> u64 {
        if let Self::Texture(image, _) = self { bytes(image.texture.size, 1).unwrap() } else { 0 }
    }

    fn placed(&self, by: [f32; 2], clip: Bounds<ScaledPixels>) -> ([f32; 2], Bounds<ScaledPixels>) {
        let Self::Texture(_, area) = self else { return (by, clip) };
        let moved = *area + gpui::point(ScaledPixels::from(by[0]), ScaledPixels::from(by[1]));
        ([moved.left().as_f32(), moved.top().as_f32()], clip.intersect(&moved))
    }
}

#[derive(Clone, Copy)]
struct Finger {
    tracker: SwipeTracker,
    time: f64,
}

impl Finger {
    fn begin(spec: LoomPageTrack, time: f64) -> Self {
        let mut tracker = SwipeTracker::new(1., time);
        tracker.phase = SwipePhase::Changed;
        tracker.distance = spec.distance;
        tracker.velocity = spec.speed;
        Self { tracker, time }
    }

    fn pose(self, s: LoomPageTrack, distance: f64) -> (f64, f32) {
        let stage = StageGeometry { depth: s.depth, ..StageGeometry::new(s.extent) };
        let frame = stage.swipe(distance, s.active_x, s.previous_x, s.full);
        let shift = if s.active { frame.travelled } else { frame.previous_x - s.previous_x };
        (s.target + if s.rtl { -shift } else { shift }, if s.active { frame.active_opacity } else { 1. })
    }

    fn speed(self, time: f64) -> f64 {
        if time - self.time < SwipeTracker::FLING_WINDOW { self.tracker.velocity } else { 0. }
    }

    fn release(self, old: LoomPageTrack, track: &mut Track) {
        let Some(clock) = &track.clock else { return };
        let position = self.pose(old, self.tracker.distance).0;
        let scale = if old.active || old.full { 1. } else { old.depth };
        let speed = self.speed(track.anchor) / scale * if old.rtl { -1. } else { 1. };
        track.continuation = Motion::to(track.anchor, position, speed, track.spec.target + clock.to, track.end() - track.anchor);
    }
}

#[derive(Clone)]
pub(super) struct Navigation {
    finger: Option<Finger>,
    plan: Arc<Plan>,
    layers: Vec<Layer>,
    changed: Vec<usize>,
    direct: std::cell::Cell<bool>,
}

impl Scene {
    pub(in crate::desktop) fn presented_layers(&mut self) {
        if let Some(n) = &mut self.navigation && !n.direct.get() && !n.changed.is_empty() { Rc::make_mut(n).changed.clear(); }
    }

    pub(in crate::desktop) fn held_by_finger(&self) -> bool {
        self.navigation.as_ref().is_some_and(|n| n.plan.tracks.iter().any(|t| t.finger.is_some()))
    }

    pub(in crate::desktop) fn drag_sheet(&mut self, phase: gpui::TouchPhase, x: f64, y: f64, time: f64) -> Option<()> {
        if ![x, y, time].into_iter().all(f64::is_finite) { return None; }
        let n = self.navigation.as_ref()?;
        let index = n.plan.tracks.iter().rposition(|track| {
            if phase == gpui::TouchPhase::Started { track.catches(x, y, time) } else { track.finger.is_some() }
        })?;
        let plan = Arc::make_mut(&mut Rc::make_mut(self.navigation.as_mut()?).plan);
        plan.tracks[index].drag(phase, y, time);
        plan.end = plan.tracks.iter().map(Track::end).fold(time, f64::max);
        Some(())
    }

    pub(in crate::desktop) fn finish_navigation(&mut self) -> Option<usize> {
        let n = self.navigation.take()?;
        let [track] = n.plan.tracks.as_slice() else { return None };
        if track.spec.property != 2 || track.position(self.time) != 0. { return None; }
        let [page, overlay, tail @ ..] = n.plan.spans.as_slice() else { return None };
        (page.tracks == 0 && overlay.tracks != 0 && tail.iter().all(|s| s.tracks != 0)).then_some(page.items.end)
    }

    pub(in crate::desktop) fn handing_over(&self) -> bool { self.navigation.is_some() }

    pub(in crate::desktop) fn hand_over(&mut self, previous: Option<&Self>, scale: f32) -> bool {
        let mut draft = stage(|s| std::mem::take(&mut s.navigation));
        if !draft.active() { return true; }
        if self.scroll.is_some() || self.next_thumb().is_some() || !self.arcs().is_empty()
            || draft.marks.is_empty() || draft.tracks.len() != draft.tracks[0].spec.tracks { return false; }
        let mut spans = Vec::new();
        let (mut first, mut tracks) = (0, 0);
        for (end, next) in draft.marks.into_iter().chain([(self.items().len(), 0)]) {
            if first != end {
                let Some(items) = self.items().get(first..end) else { return false };
                if cycle::depth_after(items, 0) != 0 { return false; }
                let mut fixed = Vec::new();
                if tracks == 0 && items.len() <= 4 && !self.has_animation_in(&(first..end))
                    && items.iter().all(|item| matches!(item.shape, Shape::Quad(_, _, super::Fill::Solid(_), ..))) {
                    for item in items {
                        let Shape::Quad(bounds, radii, super::Fill::Solid(color), edges, border) = &item.shape else { return false };
                        let bounds = super::settled(super::keep_thin(*bounds, scale), scale);
                        fixed.push((gpui::ContentMask { bounds: item.clip }, item.curve,
                            gpui::quad(bounds, radii.clamp_radii_for_quad_size(bounds.size), *color, *edges, *border, gpui::BorderStyle::Solid)));
                    }
                }
                if fixed.is_empty() && (tracks != 0 || first != 0) {
                    let mut depth = 0;
                    for (at, item) in (first..end).zip(items) {
                        depth = cycle::depth_after(std::slice::from_ref(item), depth);
                        if depth == 0 && matches!(item.shape, Shape::Backdrop(_) | Shape::Glass(_)) {
                            if first < at { spans.push(Span { items: first..at, tracks, ..Default::default() }); }
                            spans.push(Span { items: at..at+1, tracks, ..Default::default() });
                            first = at + 1;
                        }
                    }
                }
                if first < end { spans.push(Span { items: first..end, tracks, fixed, ..Default::default() }); }
            }
            (first, tracks) = (end, next);
        }
        if self.parts.iter().any(|part| !spans.iter().any(|s| s.fixed.is_empty() && s.items.start <= part.items.start && s.items.end >= part.items.end)) { return false; }
        let old = previous.and_then(|scene| scene.navigation.as_deref().map(|n| (n, scene)))
            .filter(|(n, _)| n.plan.size == draft.size && n.plan.scale == scale);
        let finger = if draft.tracks.iter().any(|t| t.clock.is_none()) {
            if draft.tracks.iter().any(|t| t.clock.is_some()) || draft.tracks.iter().filter(|t| t.spec.active).count() != 1 { return false; }
            let active = draft.tracks.iter().find(|t| t.spec.active).unwrap();
            let previous = old.and_then(|(n, _)| n.finger.filter(|_| n.plan.tracks.iter().any(|t| t.spec.view == active.spec.view && t.spec.active)));
            Some(previous.unwrap_or_else(|| Finger::begin(active.spec, active.anchor)))
        } else { None };
        if finger.is_none() && let Some((n, _)) = old {
            for track in &mut draft.tracks {
                if let Some(before) = n.plan.tracks.iter().find(|t| t.spec.view == track.spec.view && t.spec.property == track.spec.property) {
                    if let Some(finger) = n.finger {
                        finger.release(before.spec, track);
                    } else { track.follow(before); }
                }
            }
        }
        let end = draft.tracks.iter().map(Track::end).fold(self.time, f64::max);
        let screen = group::full(draft.size);
        let centers = |area: Bounds<ScaledPixels>| area.map(|v| gpui::px(v.as_f32() / scale))
            .dilate(gpui::px((super::PIXEL_TOLERANCE - 0.5) / scale));
        let still = spans.first().filter(|s| s.tracks == 0 && s.fixed.is_empty());
        let page = still.and_then(|span| {
            let items = &self.items()[span.items.clone()];
            let mut area = screen;
            if !self.has_animation_in(&span.items) {
                let bottom = items.iter().map(|item| item.clip.bottom()).fold(gpui::px(0.), |a,b| a.max(b));
                area.size.height = area.size.height.min(ScaledPixels::from((f32::from(bottom) * scale).ceil()));
            }
            items[0].covers_viewport(centers(area), scale).then_some(area)
        });
        let opaque = page.is_some();
        let viewport = centers(page.unwrap_or(screen));
        let held = previous.and_then(|scene| scene.navigation.as_ref()).map_or(0, |n| n.bytes());
        if !opaque && finger.is_none() && !self.parts.is_empty() && draft.tracks.iter().all(|t| t.spec.property == 0) {
            let textures = spans.iter().filter(|span| span.fixed.is_empty() && !matches!(self.items()[span.items.start].shape,
                Shape::Glass(_) | Shape::Backdrop(_))).count();
            let mut room = LIMIT.saturating_sub(held + bytes(draft.size, textures).unwrap_or(LIMIT));
            for i in (0..spans.len()).rev() {
                if room == 0 { break; }
                let span = &mut spans[i];
                if span.tracks == 0 || !self.items()[span.items.start].covers_viewport(centers(screen), scale) { continue; }
                let Some(patch) = self.page_patch(span, scale, screen, &mut room) else { continue };
                span.tail = patch.items.end..span.items.end;
                span.items.end = patch.items.start;
                spans.insert(i + 1, patch);
            }
        }
        let front_cover = if let [_, front] = spans.as_slice()
            && front.fixed.is_empty() && !self.has_animation_in(&front.items)
            && let [background, rest @ ..] = &self.items()[front.items.clone()]
            && matches!(background.shape, Shape::Quad(..))
            && let Some(area) = group::area(background.clip, scale)
            && background.covers_viewport(centers(area), scale)
            && rest.iter().all(|item| matches!(item.shape, Shape::Quad(..) | Shape::Image(..) | Shape::Text(..) | Shape::Row(..)))
        {
            Some(area)
        } else { None };
        let plan = Plan { tracks: draft.tracks, spans, opaque, front_cover, size: draft.size, scale, end };
        let old = old.map(|(n, scene)| (n, scene, cycle::matching_items(scene, self)));
        let mut layers = Vec::new();
        let mut fresh = 0;
        let mut changed = Vec::new();
        for (i, span) in plan.spans.iter().enumerate() {
            if !span.fixed.is_empty() {
                layers.push(Layer::Fixed);
                continue;
            }
            let item = &self.items()[span.items.start];
            if plan.tracks.iter().enumerate().any(|(i,t)| span.tracks & (1 << i) != 0 && !t.carries(item, scale)) { return false; }
            match &item.shape {
                Shape::Backdrop(blur) if span.items.len() == 1 => {
                    layers.push(Layer::Blur(item.clip, blur.clone()));
                    continue;
                }
                Shape::Glass(glass) if span.items.len() == 1 => {
                    if plan.tracks.iter().enumerate().any(|(i,t)| t.spec.property >= 3 && span.tracks & (1 << i) != 0) { return false; }
                    if plan.tracks.iter().enumerate().any(|(i,t)| t.spec.property == 2 && span.tracks & (1 << i) != 0)
                        && !super::replay::fade_glass(&mut glass.clone(), 0.5) { return false; }
                    layers.push(Layer::Glass(glass.clone(), Rc::new(Panel::new(span.items.start))));
                    continue;
                }
                _ => {}
            }
            if i > 0 && self.items()[span.items.clone()].iter().chain(&self.items()[span.tail.clone()])
                .any(|item| matches!(item.shape, Shape::Backdrop(_) | Shape::Glass(_))) { return false; }
            if let Some((_, track)) = plan.tracks.iter().enumerate().find(|(i,t)|
                t.spec.property == 6 && t.spec.stroke_width > 0. && span.tracks & (1 << i) != 0) {
                if span.items.len() != 1 || !matches!(item.shape, Shape::Image(_)) { return false; }
                layers.push(Layer::Stroke(track.spec.stroke_width as f32, track.spec.stroke));
                continue;
            }
            if i == 1 && let Some(base) = page && plan.spans.len() == 3 && span.items.len() == 1
                && let Shape::Quad(bounds, radii, super::Fill::Solid(color), edges, _) = &item.shape
                && color.l == 0. && *radii == Default::default() && *edges == Default::default()
                && bounds.intersect(&item.clip).intersect(&viewport) == viewport
                && !self.has_animation_in(&span.items)
                && plan.tracks.iter().enumerate().all(|(index, t)| span.tracks & (1 << index) == 0 ||
                    t.spec.property == 2 && t.spec.left <= f64::from(viewport.left()) && t.spec.top <= f64::from(viewport.top())
                    && t.spec.left + t.spec.width >= f64::from(viewport.right())
                    && t.spec.top + t.spec.height >= f64::from(viewport.bottom())
                    && (base == screen || ((t.spec.top + t.spec.height) * f64::from(scale)).round() <= f64::from(base.bottom().as_f32()))) {
                layers.push(Layer::Dim(color.a));
                continue;
            }
            let area = if let Some(area) = span.patch {
                area
            } else if i == 0 && span.tracks == 0 {
                page.unwrap_or(screen)
            } else if self.has_animation_in(&span.items) {
                screen
            } else {
                self.items()[span.items.clone()].iter().map(|item| super::damage::covered(item, scale))
                    .filter(|b| !b.is_empty()).reduce(|a, b| a.union(&b))
                    .and_then(|b| group::area(b.dilate(gpui::px(2.)), scale))
                    .map(|b| b.intersect(&screen)).filter(|b| !b.is_empty()).unwrap_or(screen)
            };
            let size = [area.size.width, area.size.height].map(|v| v.as_f32() as u32);
            let reused = old.and_then(|(n, scene, equal)| {
                let before = n.plan.spans.get(i)?;
                if n.changed.contains(&i) { return None; }
                if scene.has_animation_in(&before.items) || self.has_animation_in(&span.items)
                    || !super::retained::same_layer(&scene.items()[before.items.clone()], &self.items()[span.items.clone()], equal)
                    || !super::retained::same_layer(&scene.items()[before.tail.clone()], &self.items()[span.tail.clone()], equal) { return None; }
                matches!(n.layers[i], Layer::Texture(_, bounds) if bounds == area).then(|| n.layers[i].clone())
            });
            if let Some(layer) = reused {
                layers.push(layer);
            } else {
                let Some(cost) = bytes(size, 1) else { return false };
                fresh += cost;
                if fresh > LIMIT { return false; }
                changed.push(i);
                layers.push(Layer::Texture(texture(size), area));
            }
        }
        if held + fresh > LIMIT { return false; }
        for track in &plan.tracks { track.publish(); }
        self.navigation = Some(Rc::new(Navigation { finger, plan: Arc::new(plan), layers, changed, direct: Default::default() }));
        true
    }

    fn page_patch(&self, span: &Span, scale: f32, screen: Bounds<ScaledPixels>, room: &mut u64) -> Option<Span> {
        if !self.cycles_in(&span.items).is_empty() { return None; }
        let mut area = None;
        let mut parts = self.parts.iter().rev().filter(|part| span.items.contains(&part.items.start)).peekable();
        let end = parts.peek()?.items.end;
        let mut start = end;
        for part in parts {
            if part.items.end != start || part.items.is_empty() { return None; }
            let reach = part.overlay_area()?;
            area = Some(area.map_or(reach, |bounds: Bounds<gpui::Pixels>| bounds.union(&reach)));
            start = part.items.start;
        }
        let bounds = group::area(area?.dilate(gpui::px(2.)), scale)?.intersect(&screen);
        let patch = bounds.map(|v| gpui::px(v.as_f32() / scale));
        for item in self.items().get(end..span.items.end)? {
            if super::layer::drawn(item)?.dilate(gpui::px(2.)).intersects(&patch) { return None; }
        }
        let pixels = |area: Bounds<ScaledPixels>| area.size.width.as_f32() * area.size.height.as_f32();
        if bounds.is_empty() || start == span.items.start || pixels(bounds) * 2. > pixels(screen) { return None; }
        let size = [bounds.size.width, bounds.size.height].map(|side| side.as_f32() as u32);
        *room = room.checked_sub(bytes(size, 1)?)?;
        Some(Span { items: start..end, tracks: span.tracks, patch: Some(bounds), ..Default::default() })
    }

    fn has_animation_in(&self, items: &Range<usize>) -> bool {
        !self.cycles_in(items).is_empty() || self.parts.iter().any(|part| items.contains(&part.items.start))
    }

    pub(in crate::desktop) fn finger_sample(&self) -> Option<(f64, f64, f64)> {
        let finger = self.navigation.as_ref()?.finger?;
        Some((finger.tracker.distance, finger.tracker.velocity, finger.time))
    }

    pub(in crate::desktop) fn drag_page(&mut self, delta: f64, time: f64, pending: bool) -> Option<()> {
        let navigation = self.navigation.as_mut()?;
        let mut finger = navigation.finger?;
        let spec = navigation.plan.tracks.iter().find(|t| t.spec.active)?.spec;
        if !delta.is_finite() || !time.is_finite() { return None; }
        finger.tracker.track(SwipeTracker::finger_delta(delta, spec.inverted, spec.rtl), time);
        finger.tracker.settle(finger.tracker.distance.clamp(0., (spec.extent - spec.active_x).max(0.)));
        finger.time = time;
        let next = Rc::make_mut(navigation);
        next.finger = Some(finger);
        if !pending && !next.direct.get() { next.changed.clear(); }
        Some(())
    }

    pub(in crate::desktop) fn advancing(&self) -> bool {
        self.navigation.as_ref().is_some_and(|n| self.time < n.plan.end)
    }

    pub(in crate::desktop) fn sliding_pages(&self) -> bool {
        let Some(n) = &self.navigation else { return false };
        let mut slides = n.plan.tracks.iter().filter(|t| t.spec.property == 0 && t.end() > self.time);
        let Some(first) = slides.next() else { return false };
        slides.any(|t| t.spec.first >= first.spec.end || t.spec.end <= first.spec.first)
    }

    fn paint_translated(&self, range: Range<usize>, by: [f32; 2], scale: f32, clip: Bounds<ScaledPixels>, window: &mut Window, cx: &mut App) {
        let offset = gpui::point(gpui::px(by[0] / scale), gpui::px(by[1] / scale));
        let outer = clip.map(|v| gpui::px(v.as_f32() / scale));
        let mut letters = text::Letters::default();
        let mut last = None;
        for item in &self.items()[range] {
            let bounds = (item.clip + offset).intersect(&outer);
            if bounds.is_empty() || item.is_outside() { continue; }
            let shifted = match item.shape {
                Shape::Glass(_) | Shape::Backdrop(_) | Shape::Pattern(_) =>
                    super::replay::set_down(&item.shape, offset, &outer, scale, |start, _| start),
                _ => None,
            };
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| window.with_corner_curve(item.curve, |window| {
                if let Some(shape) = shifted {
                    shape.paint(self.stops(), window, cx, &mut last, &mut letters);
                } else {
                    item.shape.paint_at(offset, self.stops(), window, cx, &mut last, &mut letters);
                }
            }));
        }
    }

    pub(in crate::desktop) fn compose(&self, window: &mut Window, cx: &mut App) {
        let navigation = self.navigation.as_ref().unwrap();
        let plan = &navigation.plan;
        self.show_cursor(window);
        let direct = !navigation.changed.is_empty() && group::preparing(window, cx)
            && plan.tracks.iter().all(|t| t.spec.property <= 1)
            && self.scroll.is_none() && self.parts.is_empty() && self.visible_cycles().next().is_none();
        navigation.direct.set(direct);
        if !direct && !navigation.changed.is_empty() {
            let mut letters = text::Letters::default();
            group::begin_frame();
            if !plan.opaque || navigation.changed[0] != 0 { group::erase(plan.size, window); }
            for &i in &navigation.changed {
                let span = &plan.spans[i];
                if let Some(area) = span.patch && let Layer::Texture(image, bounds) = &navigation.layers[i - 1] {
                    let offset = [bounds.left().as_f32(), bounds.top().as_f32()];
                    window.paint_backdrop_effect(Rc::new(group::page_effect(image.clone(), offset, 1., area, true)));
                }
                self.paint_items(span.items.clone(), &mut letters, window, cx);
                if !span.tail.is_empty() { self.paint_items(span.tail.clone(), &mut letters, window, cx); }
                if let Layer::Texture(image, area) = &navigation.layers[i] { group::capture(image.clone(), *area, window); }
            }
        }
        navigation.present(self.time, direct.then_some(self), window, cx);
        crate::desktop::frame_log::motion(|| plan.tracks.iter().any(|track| {
            self.time > track.anchor && track.position(self.time) != track.position(track.anchor)
        }));
    }

    pub(super) fn repeats_navigation(&self, previous: &Self) -> bool {
        let (Some(n), Some(old)) = (&self.navigation, &previous.navigation) else { return false };
        if !Rc::ptr_eq(n, old) || !n.changed.is_empty() || n.direct.get() || n.finger.is_some()
            || n.plan.tracks.first().is_none_or(|track| track.spec.property > 1) {
            return false;
        }
        n.plan.spans.chunk_by(|a, b| a.tracks == b.tracks).all(|spans| {
            let mask = spans[0].tracks;
            mask == 0 || n.plan.sample(mask, previous.time, None) == n.plan.sample(mask, self.time, None)
        }) && !n.layers.iter().any(|layer| matches!(layer, Layer::Glass(glass, _) if glass.opening()))
    }

    pub(super) fn reuse_layers(&mut self, before: f64) -> Option<()> {
        let Some(n) = &self.navigation else { return Some(()) };
        if n.direct.get() { return Some(()); }
        if n.changed.is_empty() && self.parts.is_empty() && self.visible_cycles().next().is_none() { return Some(()); }
        let mut changed = Vec::new();
        let mut layers = None;
        for (i, span) in n.plan.spans.iter().enumerate() {
            if self.parts.iter().any(|part| part.due <= self.time && span.items.contains(&part.items.start) && self.shows_part(part))
                || self.cycles_in(&span.items).iter().any(|c| c.color(self.colors(), self.time) != c.color(self.colors(), before)) {
                changed.push(i);
                let Layer::Texture(image, _) = &mut layers.get_or_insert_with(|| n.layers.clone())[i] else { return None };
                *image = texture(image.texture.size);
            }
        }
        let Some(layers) = layers else {
            self.presented_layers();
            return Some(());
        };
        if n.bytes() + changed.iter().map(|&i| layers[i].bytes()).sum::<u64>() > LIMIT { return None; }
        self.navigation = Some(Rc::new(Navigation { finger: n.finger, plan: n.plan.clone(), layers, changed, direct: Default::default() }));
        Some(())
    }

    #[cfg(test)]
    pub(in crate::desktop) fn captured_bytes(&self) -> u64 {
        self.navigation.as_ref().map_or(0, |n| n.changed.iter().map(|&i| n.layers[i].bytes()).sum())
    }

    #[cfg(test)]
    pub(in crate::desktop) fn layer_stats(&self) -> (u64, usize) {
        self.navigation.as_ref().map_or((0, 0), |n| (n.bytes(), n.changed.len()))
    }
}

fn trim_covered_edge(clip: &mut Bounds<ScaledPixels>, cover: Bounds<ScaledPixels>) {
    let overlap = clip.intersect(&cover);
    if overlap.is_empty() || overlap.size.height != clip.size.height { return; }
    if overlap.left() == clip.left() {
        clip.origin.x = overlap.right();
    } else if overlap.right() != clip.right() {
        return;
    }
    clip.size.width = clip.size.width - overlap.size.width;
}

impl Navigation {
    fn bytes(&self) -> u64 {
        self.layers.iter().map(Layer::bytes).sum()
    }

    fn present(&self, time: f64, direct: Option<&Scene>, window: &mut Window, cx: &mut App) {
        let pose = |i: usize| self.plan.sample(self.plan.spans[i].tracks, time, self.finger);
        if direct.is_none() && self.plan.opaque && let [Layer::Texture(base, _), middle @ .., Layer::Texture(image, _)] = self.layers.as_slice()
            && matches!(middle, [] | [Layer::Dim(_)]) {
            let dim = if let [Layer::Dim(alpha)] = middle { alpha * pose(1).1 } else { 0. };
            let i = self.layers.len() - 1;
            let (by, opacity, clip, shape) = pose(i);
            if !shape.active() {
                let (by, clip) = self.layers[i].placed(by, clip);
                if clip.is_empty() || clip.intersect(&group::full(base.texture.size)) == clip {
                    return group::panel(base, image, by, opacity, dim, clip, window);
                }
            }
        }
        let mut start = 0;
        if direct.is_none() && self.plan.opaque && let [Layer::Texture(base, _), Layer::Glass(glass, panel), tail @ ..] = self.layers.as_slice()
            && !glass.opening() {
            let (by, opacity, clip, _) = pose(1);
            let offset = gpui::point(gpui::px(by[0]), gpui::px(by[1]));
            let place = || {
                if opacity == 1. && time < self.plan.end && Panel::needed(window.initial_effect_frame_time())
                    && let Some(effect) = panel.sliding(&glass.effect, offset.scale(1.), window, cx)
                    && let Some(placed) = super::replay::translate_glass(effect, offset.scale(1.)) {
                    return Some(Rc::new(placed));
                }
                let mut placed = if time < self.plan.end && by.iter().all(|v| v.fract() == 0.)
                    && let Some(effect) = panel.full(&glass.effect, true, window, cx)
                    && let Some(placed) = super::replay::translate_glass(effect, offset.scale(1.)) {
                    let mut lens = glass.clone();
                    lens.replace_effect(Rc::new(placed), 1.);
                    lens
                } else {
                    super::replay::place_glass(glass, offset, 1.)?
                };
                super::replay::fade_glass(&mut placed, opacity.into()).then_some(placed.effect)
            };
            if !clip.is_empty() && opacity > 0. && let Some(placed) = place() {
                let foreground = match tail {
                    [Layer::Texture(image, _)] => {
                        let (by, opacity, clip, shape) = pose(2);
                        let (by, clip) = tail[0].placed(by, clip);
                        (!shape.active()).then_some((image, (by, opacity, clip)))
                    }
                    _ => None,
                };
                if (base.texture.size == self.plan.size || placed.bounds.bottom().as_f32() <= base.texture.size[1] as f32)
                    && group::behind_glass(base, &placed, foreground, window) {
                    start = 2 + usize::from(foreground.is_some());
                }
            }
        }
        let mut batch: Option<gpui::BackdropEffect> = None;
        let poses = self.plan.spans[start..].chunk_by(|a, b| a.tracks == b.tracks).flat_map(|spans| {
            std::iter::repeat_n(self.plan.sample(spans[0].tracks, time, self.finger), spans.len())
        });
        let mut layers = self.layers.iter().enumerate().skip(start).zip(poses).map(|((i, layer), pose)| (i, layer, pose)).peekable();
        while let Some((i, layer, (by, opacity, clip, shape))) = layers.next() {
            if clip.is_empty() || opacity <= 0. { continue; }
            if let Layer::Texture(image, area) = layer {
                if let Some(scene) = direct {
                    scene.paint_translated(self.plan.spans[i].items.clone(), by, self.plan.scale, clip, window, cx);
                    continue;
                }
                let effect = if shape.active() {
                    let Some(effect) = shape.effect(image, *area, by, opacity, clip) else { continue };
                    effect
                } else {
                    let (by, mut clip) = layer.placed(by, clip);
                    if i == 0 && let Some(cover) = self.plan.front_cover
                        && let Some(&(_, front, (shift, alpha, bounds, transform))) = layers.peek()
                        && alpha == 1. && !transform.active()
                    {
                        let offset = gpui::point(ScaledPixels::from(shift[0]), ScaledPixels::from(shift[1]));
                        let (_, front) = front.placed(shift, bounds);
                        trim_covered_edge(&mut clip, (cover + offset).intersect(&front));
                    }
                    if clip.is_empty() { continue; }
                    group::page_effect(image.clone(), by, opacity, clip, self.plan.replaces_page(i, *area, opacity))
                };
                if let Some(batch) = &mut batch {
                    batch.bounds = batch.bounds.union(&effect.bounds);
                    batch.steps.extend(effect.steps);
                } else {
                    batch = Some(effect);
                }
                continue;
            }
            if let Some(effect) = batch.take() { window.paint_backdrop_effect(Rc::new(effect)); }
            match layer {
                Layer::Texture(..) => unreachable!(),
                Layer::Stroke(width, color) => {
                    let [l,t,w,h] = shape.rect.map(|v| v * shape.zoom[0] / self.plan.scale);
                    let bounds = super::rect(l + by[0] / self.plan.scale, t + by[1] / self.plan.scale, w, h);
                    let radius = gpui::px(shape.radius * shape.zoom[0] / self.plan.scale);
                    let mask = clip.map(|v| gpui::px(v.as_f32() / self.plan.scale));
                    window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| window.paint_quad(
                        gpui::quad(bounds, radius, gpui::transparent_black(), gpui::px(width * shape.zoom[0]),
                            gpui::Hsla::from(gpui::rgba(*color)).opacity(opacity), gpui::BorderStyle::Solid)));
                }
                Layer::Dim(alpha) => {
                    let bounds = clip.map(|v| gpui::px(v.as_f32() / self.plan.scale));
                    window.paint_quad(gpui::fill(bounds, gpui::black().opacity(alpha * opacity)));
                }
                Layer::Fixed => {
                    for (mask, curve, quad) in &self.plan.spans[i].fixed {
                        window.with_content_mask(Some(*mask), |window| window.with_corner_curve(*curve, |window| window.paint_quad(quad.clone())));
                    }
                }
                Layer::Blur(mask, blur) => {
                    let offset = gpui::point(gpui::px(by[0] / self.plan.scale), gpui::px(by[1] / self.plan.scale));
                    let zoom = shape.zoom[0];
                    let bounds = (mask.map(|v| v * zoom) + offset).intersect(&clip.map(|v| gpui::px(v.as_f32() / self.plan.scale)));
                    let mut live = blur.as_ref().clone();
                    let [_, _, w, h] = shape.rect;
                    if w > 0. {
                        let radius = shape.radius.min(w / 2.).min(h / 2.) / self.plan.scale;
                        live.radii = super::corners(radius, radius, radius, radius);
                    }
                    live.place(live.bounds.map(|v| v * zoom) + offset, zoom, opacity);
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        if direct.is_some() { live.paint_opening(window, cx); } else { live.paint(window); }
                    });
                }
                Layer::Glass(glass, _) => {
                    let offset = gpui::point(gpui::px(by[0]), gpui::px(by[1]));
                    if let Some(mut placed) = super::replay::place_glass(glass, offset, 1.)
                        && super::replay::fade_glass(&mut placed, opacity.into()) {
                        placed.paint(window, cx);
                    }
                }
            }
        }
        if let Some(effect) = batch { window.paint_backdrop_effect(Rc::new(effect)); }
    }
}

#[cfg(test)]
pub(in crate::desktop) fn first_page() {
    stage(|s| s.navigation.marks.push((0, 1)));
}

#[cfg(test)]
pub(in crate::desktop) fn test_track(spec: LoomPageTrack, from: f64, to: f64, duration: f64) -> bool {
    use loom_animation_clock::{Kind, Preset, Timing};
    test_timing(spec, from, to, Timing::new(Kind::Timing(Preset::Linear), duration, 0.))
}

#[cfg(test)]
pub(in crate::desktop) fn test_timing(spec: LoomPageTrack, from: f64, to: f64, timing: loom_animation_clock::Timing) -> bool {
    use loom_animation_clock::{Change, LayerState, Output, Property, Timeline};
    let mut timeline = Timeline::new();
    let id = timeline.make_layer(LayerState { position_x: from, position_y: from, opacity: from, ..Default::default() });
    let property = [Property::PositionX, Property::PositionY, Property::Opacity][spec.axis() as usize];
    timeline.commit(10., &[Change { layer: id, property, destination: to, timing: Some(timing), frames: None, token: None }], &mut Output::default());
    let Some(clock) = timeline.finite_track(id, property) else { return false };
    stage(|s| s.offer(spec, clock))
}

#[cfg(test)]
pub(in crate::desktop) fn test_glass(x: f32, dark: bool, opacity: f32) {
    let program = if dark { include_bytes!("../../glass/fixtures/regular-pill-night-0.bin").as_slice() }
        else { include_bytes!("../../glass/fixtures/regular-pill-day-0.bin").as_slice() };
    let glass = crate::desktop::glass::Glass::with_content(program).unwrap();
    let mut placed = super::replay::place_glass(&glass, gpui::point(gpui::px(x), gpui::px(-30.)), 2.).unwrap();
    assert!(super::replay::fade_glass(&mut placed, opacity.into()));
    super::glass(placed);
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    use loom_animation_clock::{Change, Kind, LayerState, Output, Preset, Property, Timeline, Timing};

    #[test]
    fn a_sliding_page_blends_only_while_it_can_show_the_other_page() {
        let size = [120, 90];
        let full = group::full(size);
        let mut plan = Plan { tracks: vec![], spans: vec![], opaque: false, front_cover: Some(full), size, scale: 1., end: 1. };
        let blends = |page: &Plan, opacity| (0..2).filter(|&i| !page.replaces_page(i, full, opacity)).count();
        assert_eq!(blends(&plan, 1.), 1);
        assert_eq!(blends(&plan, 0.99), 2);
        plan.front_cover = Some(group::full([119, 90]));
        assert_eq!(blends(&plan, 1.), 2);
        plan.front_cover = None;
        assert_eq!(blends(&plan, 1.), 2);
    }

    #[test]
    fn only_a_covered_edge_can_shorten_the_lower_page() {
        let lower = group::full([120, 90]);
        for (x, y, w, h, left, width) in [
            (60, 0, 120, 90, 0, 60), (-30, 0, 120, 90, 90, 30), (0, 0, 120, 90, 120, 0),
            (30, 0, 40, 90, 0, 120), (60, 1, 120, 90, 0, 120), (120, 0, 120, 90, 0, 120),
        ] {
            let mut clip = lower;
            let cover = group::full([w, h]) + gpui::point(ScaledPixels::from(x as f32), ScaledPixels::from(y as f32));
            trim_covered_edge(&mut clip, cover);
            assert_eq!([clip.left().as_f32(), clip.size.width.as_f32()], [left as f32, width as f32]);
        }
    }

    #[test]
    fn a_slide_keeps_the_same_layers_between_picture_deadlines() {
        let size = [120, 90];
        let plan = Plan { tracks: vec![], spans: vec![Span { items: 0..1, ..Default::default() }], opaque: false, front_cover: None, size, scale: 1., end: 1. };
        let layers = vec![Layer::Texture(texture(size), group::full(size))];
        let mut stage = Stage::default();
        stage.add_part(super::super::part::Draw::Replacement, Bounds::default(), 0..1, 1.);
        let mut scene = Scene::default();
        scene.parts = stage.parts.after(0).to_vec().into();
        scene.navigation = Some(Rc::new(Navigation { finger: None, plan: Arc::new(plan), layers, changed: vec![], direct: Default::default() }));
        scene.frame = Some(Rc::new(super::super::Frame { hidden: 1, ..Default::default() }));
        scene.parts.edit()[0].due = 0.;
        let covered = scene.navigation.clone().unwrap();
        scene.reuse_layers(0.).unwrap();
        assert!(Rc::ptr_eq(&covered, scene.navigation.as_ref().unwrap()));
        assert_eq!(scene.layer_stats().1, 0);
        scene.frame = None;
        scene.parts.edit()[0].due = 1.;
        let mut copies = 0;
        for tick in 1..=100 {
            let previous = scene.navigation.clone().unwrap();
            scene.time = f64::from(tick) / 100.;
            scene.reuse_layers(scene.time - 0.01).unwrap();
            copies += usize::from(!Rc::ptr_eq(&previous, scene.navigation.as_ref().unwrap()));
            assert_eq!(scene.layer_stats().1, usize::from(tick == 100));
        }
        assert_eq!(copies, 1);
    }

    #[test]
    fn showing_the_items_directly_does_not_publish_an_empty_texture() {
        let size = [120, 90];
        let plan = Plan { tracks: vec![], spans: vec![Span { items: 0..1, ..Default::default() }], opaque: false, front_cover: None, size, scale: 1., end: 1. };
        let layers = vec![Layer::Texture(texture(size), group::full(size))];
        let mut scene = Scene::default();
        scene.navigation = Some(Rc::new(Navigation {
            finger: None, plan: Arc::new(plan), layers, changed: vec![0], direct: std::cell::Cell::new(true),
        }));
        scene.presented_layers();
        scene.reuse_layers(0.).unwrap();
        assert_eq!(scene.layer_stats(), (120 * 90 * 4, 1));
        scene.navigation.as_ref().unwrap().direct.set(false);
        scene.presented_layers();
        assert_eq!(scene.layer_stats(), (120 * 90 * 4, 0));
    }

    fn track(from: f64, target: f64, timing: Timing) -> Track {
        let mut clock = Timeline::new();
        let layer = clock.make_layer(LayerState { position_x: from, ..Default::default() });
        let property = Property::PositionX;
        let mut out = Output::default();
        clock.commit(5., &[Change { layer, property, destination: 0., timing: Some(timing), frames: None, token: None }], &mut out);
        let curve = clock.finite_track(layer, property).unwrap();
        let spec = LoomPageTrack { target, time: 5., width: 120., height: 90., ..Default::default() };
        let track = Track { clock: Some(curve), spec, anchor: 10., continuation: None, finger: None };
        for tick in 0..=90 {
            let time = f64::from(tick) / 90.;
            clock.advance(5. + time, &mut out);
            assert!((track.position(10. + time) - target - clock.presentation(layer, property).unwrap()).abs() < 1e-8);
        }
        track
    }

    #[test]
    fn a_reversal_and_a_second_target_keep_position_and_velocity() {
        for timing in [Timing::new(Kind::Timing(Preset::EaseInOut), 1., 0.), Timing::spring(1., 0.25, 0.)] {
            let mut page = track(120., 0., timing);
            for (at, target) in [(10.5, 120.), (10.6, -40.)] {
                let mut next = track(-120., target, timing);
                next.anchor = at;
                let before = page.sample(at);
                assert!(before.velocity.abs() > 0.01);
                next.follow(&page);
                let after = next.sample(at);
                assert_eq!(before.position, after.position);
                assert_eq!(before.velocity, after.velocity);
                assert_eq!(next.sample(next.end()).position, target);
                page = next;
            }
        }
    }

    #[test]
    fn a_finished_fade_does_not_replace_the_next_curve_while_a_spring_runs() {
        let timing = Timing::new(Kind::Timing(Preset::EaseOut), 0.2, 0.);
        let before = track(-1., 1., timing);
        let mut after = track(1., 0., timing);
        after.anchor = 10.3;
        let at = after.anchor + 0.05;
        let expected = after.position(at);
        after.follow(&before);
        assert_eq!(after.position(at), expected);
        assert!(after.continuation.is_none());
    }

    #[test]
    fn turning_an_image_back_keeps_the_authored_return_spring() {
        use loom_animation_clock::{Frames, Keyframe};
        let timing = Timing::new(Kind::Timing(Preset::Linear), 1., 0.);
        let old = track(10., 0., timing);
        let mut timeline = Timeline::new();
        let layer = timeline.make_layer(LayerState { position_x: 5., ..Default::default() });
        let frames = Frames { keyframes: vec![Keyframe { time: 0.25, value: 4.5 }], segments: None };
        let property = Property::PositionX;
        timeline.commit(7., &[Change { layer, property, destination: 10., timing: Some(timing),
            frames: Some(Arc::new(frames)), token: None }], &mut Output::default());
        let mut next = Track { clock: timeline.finite_track(layer, property), spec: LoomPageTrack { time: 7., ..old.spec },
            anchor: 10.5, continuation: None, finger: None };
        next.follow(&old);
        assert_eq!(next.position(10.5), old.position(10.5));
        assert_eq!(next.position(10.75), 4.5);
        assert_eq!(next.position(11.5), 10.);
    }

    #[test]
    fn paging_lifts_the_two_lists_together_and_stays_inside_their_edges() {
        let timing = Timing::new(Kind::Spring { mass: 3., stiffness: 1000., damping: 500., spring_duration: 0.5 }, 0.4, 0.);
        for sign in [-1., 1.] {
            for velocity in [240., 18000.] {
                let mut outgoing = track(90. * sign, -120. * sign, timing);
                let mut incoming = track(90. * sign, 0., timing);
                for page in [&mut outgoing, &mut incoming] {
                    page.spec.speed = -velocity * sign;
                    page.release_section();
                }
                assert_eq!(incoming.sample(10.).position, 90. * sign);
                if velocity == 240. { assert_eq!(outgoing.sample(10.).velocity, -velocity * sign); }
                for n in 0..=40 {
                    let time = 10. + f64::from(n) / 100.;
                    let x = incoming.position(time) * sign;
                    assert!((-1e-9..=90.000000001).contains(&x));
                    assert!((x - outgoing.position(time) * sign - 120.).abs() < 1e-9);
                }
                assert_eq!(incoming.sample(incoming.end()).position, 0.);
            }
        }
    }

    #[test]
    fn lift_continues_both_pages_from_the_finger_in_either_direction() {
        for rtl in [false, true] {
            for active in [false, true] {
                for full in [false, true] {
                    let width = 360.;
                    let sign = if rtl { -1. } else { 1. };
                    let start = if full { -width } else { -width / 3. };
                    let old = LoomPageTrack { active, extent: width, depth: 3., rtl, full, previous_x: start,
                        target: if active { 0. } else { start * sign }, distance: 90., speed: 720., ..Default::default() };
                    let finger = Finger::begin(old, 10.);
                    let factor = if full || active { 1. } else { 3. };
                    let position = old.target + sign * 90. / factor;
                    for target in [old.target, if active { width * sign } else { 0. }] {
                        for age in [0.01, 0.3] {
                            let mut next = track(position - target, target, Timing::spring(1., 0.25, 0.));
                            next.anchor += age;
                            finger.release(old, &mut next);
                            let first = next.sample(next.anchor);
                            assert_eq!(first.position, position);
                            assert_eq!(first.velocity, if age < 0.08 { sign * 720. / factor } else { 0. });
                            assert_eq!(next.sample(next.end()).position, target);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn catching_a_sheet_and_letting_go_preserves_position_and_speed() {
        use gpui::TouchPhase::*;
        let mut sheet = track(44., 46., Timing::new(Kind::Timing(Preset::EaseOut), 0.2, 0.));
        sheet.spec.property = 1;
        sheet.spec.grip_left = 16.;
        sheet.spec.grip_width = 88.;
        let before = sheet.sample(10.1);
        let y = before.position + 5.;
        assert!(!sheet.catches(0., y, 10.1));
        assert!(!sheet.catches(32., y + 40., 10.1));
        assert!(sheet.catches(32., y, 10.1));
        sheet.drag(Started, y, 10.1);
        assert_eq!(sheet.sample(10.3), before);
        sheet.drag(Moved, y + 8., 10.32);
        sheet.drag(Moved, y + 12., 10.34);
        sheet.drag(Ended, y + 12., 10.35);
        let release = sheet.sample(10.35);
        assert!((release.position - before.position - 12.).abs() < 1e-8);
        assert!((release.velocity - 200.).abs() < 1e-8);
        assert!(sheet.position(10.351) > release.position);
        assert_eq!(sheet.position(10.56), 46.);
        let caught = sheet.sample(10.385);
        sheet.drag(Started, y, 10.385);
        sheet.drag(Cancelled, y, 10.39);
        assert_eq!(sheet.position(10.39), caught.position);
        assert_eq!(sheet.sample(10.39).velocity, 0.);
    }

    #[test]
    fn a_parent_moves_the_clip_and_the_child_moves_inside_it() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Plan>();
        let linear = Timing::new(Kind::Timing(Preset::Linear), 1., 0.);
        let parent = track(40., 0., linear);
        let mut child = track(-10., 0., linear);
        child.spec.view = 1;
        child.spec.left = 4.;
        child.spec.width = 30.;
        let mut fade = track(1., 0., linear);
        fade.spec.property = 2;
        let plan = Plan { tracks: vec![fade, child, parent], spans: Vec::new(), opaque: false, front_cover: None, size: [240, 180], scale: 2., end: 11. };
        let (by, alpha, clip, _) = plan.sample(7, 10.5, None);
        assert_eq!(by, [30., 0.]);
        assert_eq!(alpha, 0.5);
        assert_eq!([clip.left().as_f32(), clip.right().as_f32()], [48., 108.]);
        assert_eq!(plan.sample(4, 10.5, None).0, [40., 0.]);
    }

    #[test]
    fn oversized_windows_decline_before_allocating() {
        assert_eq!(bytes([1080, 2400], 3), Some(31_104_000));
        assert_eq!(bytes([1080, 2400], 5), None);
        assert_eq!(bytes([u32::MAX; 2], 1), None);
        assert_eq!(bytes([0, 120], 2), None);
    }
}
