use super::{Point, stretch};
use crate::{identity::InstanceId, layout::page::PageLayout, session::Session};
use loom_motion::{
    AxisMode, Edges, GestureVelocity, GlideFrames, GlidePlan, Phase, RubberBand, ScrollEvent,
    TrackpadGesture, clamped,
};

const IDLE_HOLD: f64 = 0.1;
const GESTURE_HOLD: f64 = 0.5;
const WHEEL_REST: f64 = 0.1;
const LIVE_END: f64 = 0.05;
const SAME: f64 = 1e-3;
const ELASTIC: u16 = 225;

struct WheelStep {
    origin: f64,
    by: f64,
    place: bool,
}

fn trackpad(edges: Edges, origin: f64, scale: f64, event: &ScrollEvent) -> TrackpadGesture {
    let monitor = GestureVelocity::new(event.unaccelerated, event.timestamp, AxisMode::PerEvent);
    let mut band = RubberBand::new(edges.geometry(), origin);
    band.points_per_pixel = 1. / scale.max(1.);
    TrackpadGesture::new(monitor, band)
}

fn trackpad_step(gesture: &mut TrackpadGesture, edges: Edges, origin: f64, lift: bool) -> WheelStep {
    gesture.geometry = edges.geometry();
    if (gesture.origin() - origin).abs() > 1e-6 {
        gesture.move_origin(origin);
    }
    let position = if lift { gesture.lift().0 } else { gesture.synchronize().origin };
    let held = stretch::held(edges, position);
    if held != position {
        gesture.move_origin(held);
    }
    WheelStep {
        origin: held,
        by: held - origin,
        place: stretch::stretches(edges, origin) || stretch::stretches(edges, held),
    }
}

pub fn advanced_frame(target: f64, now: f64, period: f64) -> f64 {
    let step = if period > 0. { period } else { 1. / 60. };
    if target < now {
        target + ((now - target) / step).ceil() * step
    } else {
        target
    }
}

struct GlideTick {
    offset: f64,
    done: bool,
    elastic: bool,
    position: bool,
}

impl GlideTick {
    fn at(plan: &GlidePlan, time: f64, current: f64, limit: f64, prepare: bool) -> Self {
        let done = time >= plan.finish();
        let offset = if done { plan.rest() } else { plan.offset(time) };
        Self::new(offset, done, current, limit, prepare && !done)
    }
    fn new(offset: f64, done: bool, current: f64, limit: f64, prepare: bool) -> Self {
        let elastic = offset < 0. || offset > limit;
        Self {
            offset,
            done,
            elastic,
            position: prepare || current != offset || elastic,
        }
    }
}

#[derive(Default)]
pub(crate) struct WheelPolicy {
    pub(crate) clear_touch: bool,
    pub(crate) momentum: bool,
    pub(crate) momentum_ended: bool,
    pub(crate) gesture: bool,
    pub(crate) lifted: bool,
    pub(crate) touch_down: bool,
    pub(crate) may_begin: bool,
    pub(crate) began: bool,
    pub(crate) defer_start: bool,
    pub(crate) defer_change: bool,
}

#[derive(Default)]
struct WheelMotion {
    reset: bool,
    defer: bool,
    acquire: bool,
    release: bool,
    prime: bool,
    mark: bool,
    frames: bool,
}

impl WheelPolicy {
    fn event(phase: u64, momentum: u64, precise: bool, can_defer: bool, hold: bool) -> Self {
        let contains = |flags: u64, mask: Phase| flags & mask.0 != 0;
        let ended = |flags| contains(flags, Phase::ENDED) || contains(flags, Phase::CANCELLED);
        let may_begin = contains(phase, Phase::MAY_BEGIN);
        let began = contains(phase, Phase::BEGAN);
        let phase = Phase(phase);
        let defer_start = phase == Phase::BEGAN && can_defer && hold;
        let defer_change = phase == Phase::CHANGED && can_defer;
        Self {
            clear_touch: phase == Phase::NONE && momentum == 0,
            momentum: phase == Phase::NONE && momentum != 0,
            momentum_ended: ended(momentum),
            gesture: precise && phase != Phase::NONE,
            lifted: ended(phase.0),
            touch_down: may_begin || began,
            may_begin,
            began,
            defer_start,
            defer_change,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn motion(
        &self,
        same: bool,
        ended: bool,
        direct: bool,
        can_defer: bool,
        holds: bool,
        tracking: bool,
        gliding: bool,
        primed: bool,
    ) -> WheelMotion {
        let reset = self.may_begin || self.began || !same || ended;
        let defer = !self.may_begin && (self.defer_start || self.defer_change && !direct);
        let tracking = if self.may_begin {
            can_defer && holds
        } else {
            (self.began || tracking) && (!self.lifted || defer)
        };
        WheelMotion {
            reset,
            defer,
            acquire: self.touch_down && !self.lifted,
            release: !defer && !self.may_begin && self.lifted,
            prime: self.may_begin && tracking,
            mark: !self.may_begin && !defer && tracking && !primed,
            frames: defer || can_defer && (tracking || !self.may_begin && gliding),
        }
    }
}

fn steps_directly(period: f64, divisor: f64, elapsed: f64) -> bool {
    let native = if period > 0. {
        period / divisor.max(1.)
    } else {
        1. / 120.
    };
    elapsed >= native * 0.75
}

fn wheel_queue(queued: f64, dy: f64, offset: f64, limit: f64) -> f64 {
    let start = clamped(offset, limit);
    queued.max(-start).min(limit - start) + dy
}

fn reversed(queued: f64, dy: f64) -> bool {
    (queued < 0. && dy > 0.) || (queued > 0. && dy < 0.)
}

#[derive(Default)]
struct WheelMove {
    start: f64,
    settle: bool,
    report: bool,
}

fn wheel_move(value: f64, limit: f64, delta: f64) -> WheelMove {
    let start = clamped(value, limit);
    WheelMove {
        start,
        settle: value != start,
        report: clamped(start + delta, limit) != start,
    }
}

pub fn release_bounce(value: f64, limit: f64, velocity: f64) -> f64 {
    let held = clamped(value, limit);
    if value != held {
        held
    } else if velocity != 0. {
        f64::INFINITY
    } else {
        f64::NAN
    }
}

#[repr(C)]
#[derive(Default)]
pub struct EditorScroll {
    pub offset: f64,
    pub recovery: f64,
    pub handled: bool,
    pub stop: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct EditorViewport {
    pub action: u32,
    pub content: f64,
    pub height: f64,
    pub value: f64,
    pub bottom: f64,
    pub unit: f64,
    pub phase: u64,
    pub momentum: u64,
    pub time: f64,
    pub duration: f64,
}

pub mod viewport_action {
    pub const WHEEL: u32 = 0;
    pub const SCROLL: u32 = 1;
    pub const RESIZE: u32 = 2;
    pub const REVEAL: u32 = 3;
    pub const DRAG: u32 = 4;
    pub const TICK: u32 = 5;
    pub const STOP: u32 = 6;
    pub const RESET: u32 = 7;
}

struct Recovery {
    from: f64,
    target: f64,
    start: f64,
    duration: f64,
}

#[derive(Default)]
pub struct EditorWheel {
    owned: bool,
    offset: f64,
    recovery: Option<Recovery>,
}

impl EditorWheel {
    pub fn update(&mut self, event: EditorViewport) -> EditorScroll {
        use super::{field_viewport::FieldViewport, text_drag::LONGEST_SCROLL};
        use viewport_action::*;
        let limit = (event.content - event.height).max(0.);
        let offset = self.offset;
        let mut step = EditorScroll { offset, recovery: f64::NAN, ..Default::default() };
        match event.action {
            WHEEL => {
                let unit = if event.phase == 0 && event.momentum == 0 { event.unit } else { 1. };
                step = self.turn(offset, limit, event.value * unit, event.phase, event.momentum, self.recovery.is_some());
                if step.stop {
                    self.recovery = None;
                }
                if step.recovery.is_finite() {
                    if event.duration > 0. && event.duration.is_finite() {
                        self.recovery = Some(Recovery {
                            from: step.offset, target: step.recovery,
                            start: event.time, duration: event.duration,
                        });
                    } else {
                        step.offset = step.recovery;
                        step.recovery = f64::NAN;
                        self.recovery = None;
                        step.stop = true;
                    }
                }
            }
            TICK => {
                let Some(bounce) = &self.recovery else { return EditorScroll { stop: true, ..step } };
                let t = ((event.time - bounce.start) / bounce.duration).clamp(0., 1.);
                step.offset = bounce.target + (bounce.from - bounce.target) * (1. - t).powi(3);
                if t >= 1. {
                    self.recovery = None;
                    step.stop = true;
                }
            }
            STOP | RESET => {
                if event.action == RESET { step.offset = 0. }
                step.stop = true;
                self.recovery = None;
            }
            action => {
                step.offset = match action {
                    SCROLL => clamped(event.value, limit),
                    RESIZE if self.recovery.is_none() => clamped(offset, limit),
                    REVEAL if event.value < 0. || event.bottom > event.height => {
                        FieldViewport::follow(offset, event.value, (event.bottom - event.height).min(event.value), limit)
                    }
                    DRAG if limit > 0. && event.value.is_finite() => {
                        let past = event.value - event.value.clamp(event.height.min(0.), event.height.max(0.));
                        if past == 0. { return step }
                        clamped(offset + past.clamp(-LONGEST_SCROLL, LONGEST_SCROLL), limit)
                    }
                    _ => return step,
                };
                self.recovery = None;
                step.stop = true;
            }
        }
        self.offset = step.offset;
        step
    }

    pub fn turn(&mut self, offset: f64, limit: f64, delta: f64, phase: u64, momentum: u64, bouncing: bool) -> EditorScroll {
        let policy = WheelPolicy::event(phase, momentum, true, false, false);
        let proposed = offset - delta;
        let mut step = EditorScroll { offset, recovery: f64::NAN, ..Default::default() };
        if policy.clear_touch {
            step.offset = clamped(proposed, limit);
            step.handled = step.offset != offset;
            step.stop = step.handled;
            return step;
        }
        if policy.touch_down {
            self.owned = limit > 0.;
        }
        if !self.owned {
            return step;
        }
        step.handled = true;
        if momentum == 0 {
            step.stop = true;
            step.offset = if (0.0..=limit).contains(&proposed) {
                proposed
            } else {
                let overshoot = (offset - clamped(offset, limit)).abs();
                offset - delta * 0.5 / (1. + overshoot / 40.)
            };
        } else if !bouncing && (0.0..=limit).contains(&offset) {
            step.offset = clamped(proposed, limit);
        }
        if policy.lifted || policy.momentum_ended {
            step.recovery = release_bounce(step.offset, limit, 0.);
        }
        step
    }
}

#[derive(Default)]
struct Batch {
    amount: f64,
    flush: bool,
    wait: bool,
    step: bool,
}

fn batch(queued: f64, same: bool, dy: f64, deferred: bool, offset: f64, limit: f64) -> Batch {
    let flush = !deferred || !same;
    let amount = if flush {
        dy
    } else if reversed(queued, dy) {
        wheel_queue(queued, dy, offset, limit)
    } else {
        queued + dy
    };
    Batch {
        amount,
        flush,
        wait: deferred,
        step: !deferred && dy != 0.,
    }
}

#[derive(Default)]
struct Activity {
    notify: bool,
    schedule: bool,
    delay: f64,
}

fn activity(phase: u8, live: bool, handles: bool, same: bool, rest: f64) -> Activity {
    match phase {
        0 if handles && !live => Activity {
            notify: !same,
            schedule: true,
            delay: rest,
        },
        1 => Activity {
            notify: !live,
            ..Default::default()
        },
        2 => Activity {
            notify: live,
            ..Default::default()
        },
        3 if live => Activity {
            schedule: true,
            delay: LIVE_END,
            ..Default::default()
        },
        _ => Activity::default(),
    }
}

#[derive(Default)]
struct Drift {
    moved: f64,
    translate: bool,
}

#[allow(clippy::too_many_arguments)]
fn drift(
    owned: bool,
    same: bool,
    setting: bool,
    current: f64,
    previous: f64,
    delta: f64,
    explicit: bool,
    limit: f64,
    last_limit: f64,
) -> Drift {
    let moved = if explicit { delta } else { current - previous };
    let translate = owned && same && !setting && (moved.abs() > 1e-6 || limit != last_limit);
    Drift { moved, translate }
}

fn sample_glide(current: f64, last: f64, track: f64, tracked: bool, limit: f64) -> GlideTick {
    let offset = if tracked {
        track + (current - last)
    } else {
        current
    };
    GlideTick::new(offset, false, current, limit, false)
}

fn settle_after_stop(offset: f64, limit: f64, touch: bool) -> f64 {
    if touch {
        f64::NAN
    } else {
        release_bounce(offset, limit, 0.)
    }
}

#[allow(clippy::too_many_arguments)]
fn frame_end(
    active: bool,
    queued: bool,
    dirty: bool,
    tracking: bool,
    gliding: bool,
    rendered: bool,
    elapsed: f64,
    gesture: f64,
    idle: f64,
) -> u8 {
    if !active && !queued && !dirty && elapsed > if tracking || gliding { gesture } else { idle } {
        2
    } else {
        u8::from(tracking && rendered)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub now: f64,
    pub frame_target: f64,
    pub frame_period: f64,
    pub rate_divisor: f64,
    pub replays: bool,
    pub screen_rate: Option<f64>,
}

impl Clock {
    fn glide_time(self) -> f64 {
        if self.replays || self.frame_target <= 0. {
            self.now
        } else {
            advanced_frame(self.frame_target, self.now, self.frame_period)
        }
    }
    fn glide_frames(self, time: f64) -> Option<GlideFrames> {
        if self.replays {
            return Some(GlideFrames::new(time, GlidePlan::REPLAY_PERIOD));
        }
        let phase = if self.frame_target > 0. { self.frame_target } else { time };
        Some(GlideFrames::new(phase, 1. / self.screen_rate?.max(1.)))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub point: Point,
    pub event: ScrollEvent,
    pub precise: bool,
    pub can_defer: bool,
    pub holds: bool,
    pub bounces: bool,
    pub forced: Option<u32>,
    pub applied: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub clock: Clock,
    pub scale: f64,
    pub slide: Option<(u32, f64)>,
    pub heard: bool,
    pub wheel: Option<Wheel>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub framing: bool,
    pub finished: bool,
    pub acquired: bool,
    pub due: f64,
    pub touched: Option<u32>,
    pub events: Vec<(u32, bool, bool)>,
    pub moved: Vec<(u32, f64, bool)>,
    pub course: Option<Course>,
    pub same_course: bool,
    pub quiet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Course {
    Drag { scroll: u32, values: [f64; 3] },
    Glide { scroll: u32, values: [f64; 12] },
}

struct Place {
    scroll: InstanceId,
    at: f64,
    seen: f64,
    limit: f64,
}

struct Trackpad {
    scroll: InstanceId,
    gesture: TrackpadGesture,
    ended: bool,
    dirty: bool,
}

struct Glide {
    scroll: InstanceId,
    plan: GlidePlan,
    scale: f64,
    last_model: f64,
    last_limit: f64,
}

struct Live {
    scroll: InstanceId,
    end: f64,
}

#[derive(Default)]
pub struct NativeScroll {
    places: Vec<Place>,
    latched: Option<InstanceId>,
    touched: Option<InstanceId>,
    pending: Option<(InstanceId, f64)>,
    trackpad: Option<Trackpad>,
    glide: Option<Glide>,
    live: Vec<Live>,
    wheeled: Option<(InstanceId, f64)>,
    clock: Clock,
    scale: f64,
    bounces: bool,
    framing: bool,
    primed: bool,
    marked: bool,
    tracking: bool,
    gliding: bool,
    last_input: f64,
    last_direct: f64,
    last_touch: f64,
    finished: bool,
    acquired: bool,
    events: Vec<(InstanceId, bool, bool)>,
    moved: Vec<(InstanceId, bool)>,
    course: Option<Course>,
    told: Option<(bool, f64, Option<u32>)>,
    event: bool,
}

impl NativeScroll {
    pub(crate) fn running_glide(&self) -> Option<InstanceId> {
        self.glide.as_ref().map(|g| g.scroll)
    }

    fn moving(&self) -> Option<InstanceId> {
        self.running_glide()
            .or(self.pending.map(|p| p.0))
            .or(self.trackpad.as_ref().map(|t| t.scroll))
    }

    pub fn followed(&mut self, scroll: InstanceId, to: f64, limit: f64) {
        if let Some(place) = self.places.iter_mut().find(|p| p.scroll == scroll) {
            let stretched = place.at != clamped(place.at, place.limit);
            if !(stretched && (clamped(place.at, limit) - to).abs() <= SAME) {
                place.at = to;
            }
            (place.seen, place.limit) = (to, limit);
        }
    }

    fn drop_scroll(&mut self, scroll: InstanceId) {
        if self.glide.as_ref().is_some_and(|g| g.scroll == scroll) {
            self.glide = None;
            self.latched = None;
            self.end_live(scroll);
        }
        if self.pending.is_some_and(|p| p.0 == scroll) {
            self.pending = None;
        }
        if self.trackpad.as_ref().is_some_and(|t| t.scroll == scroll) {
            self.trackpad = None;
        }
    }

    fn end_live(&mut self, scroll: InstanceId) {
        if let Some(at) = self.live.iter().position(|l| l.scroll == scroll) {
            self.live.remove(at);
            self.events.push((scroll, false, true));
        }
    }

    fn end_wheel(&mut self) {
        if let Some((scroll, _)) = self.wheeled.take() {
            self.events.push((scroll, false, false));
        }
    }

    fn expire(&mut self, now: f64) {
        if self.wheeled.is_some_and(|w| w.1 <= now) {
            self.end_wheel();
        }
        while let Some(scroll) = self.live.iter().find(|l| l.end <= now).map(|l| l.scroll) {
            self.end_live(scroll);
        }
    }

    pub fn report(&mut self, layout: &PageLayout) -> Report {
        let instance = |scroll| layout.live(scroll).and_then(|e| layout.instance(e));
        let due = self
            .live
            .iter()
            .map(|l| l.end)
            .chain(self.wheeled.map(|w| w.1))
            .fold(f64::INFINITY, f64::min);
        let course = self.course(layout);
        let told = (self.framing, due, self.touched.and_then(instance));
        let (finished, acquired) = (std::mem::take(&mut self.finished), std::mem::take(&mut self.acquired));
        let events: Vec<_> = self
            .events
            .drain(..)
            .filter_map(|(scroll, started, gesture)| Some((instance(scroll)?, started, gesture)))
            .collect();
        let moved: Vec<_> = self
            .moved
            .drain(..)
            .filter_map(|(scroll, user)| {
                let place = self.places.iter().find(|p| p.scroll == scroll)?;
                Some((instance(scroll)?, place.at, user))
            })
            .collect();
        let waits_for_frame = self.framing
            && matches!((&course, &self.course),
                (Some(Course::Drag { scroll, values }), Some(Course::Drag { scroll: held, values: kept })) if scroll == held && values[..2] == kept[..2]);
        let quiet = self.event
            && !finished
            && !acquired
            && events.is_empty()
            && moved.is_empty()
            && self.told == Some(told)
            && (course == self.course || waits_for_frame);
        let same_course = quiet || course == self.course;
        if !quiet {
            (self.course, self.told) = (course, Some(told));
        }
        let (framing, due, touched) = told;
        Report { framing, finished, acquired, due, touched, events, moved, course, same_course, quiet }
    }

    fn course(&self, layout: &PageLayout) -> Option<Course> {
        let instance = |scroll| layout.live(scroll).and_then(|e| layout.instance(e));
        let now = self.clock.glide_time();
        if let Some(glide) = &self.glide {
            let plan = &glide.plan;
            let (edges, frames) = (plan.edges(), plan.frames());
            return (now < plan.finish()).then(|| instance(glide.scroll)).flatten().map(|scroll| Course::Glide {
                scroll,
                values: [
                    plan.anchor_time(),
                    plan.anchor(),
                    plan.momentum().input().velocity,
                    plan.finish(),
                    plan.rest(),
                    edges.furthest,
                    edges.length,
                    f64::from(u8::from(edges.bounces_at_start)),
                    f64::from(u8::from(edges.bounces_at_end)),
                    glide.scale,
                    frames.phase(),
                    frames.period(),
                ],
            });
        }
        let trackpad = self.trackpad.as_ref()?;
        if !self.tracking || trackpad.ended || now - self.last_touch >= LIVE_END {
            return None;
        }
        let place = self.places.iter().find(|p| p.scroll == trackpad.scroll)?;
        Some(Course::Drag {
            scroll: instance(trackpad.scroll)?,
            values: [place.at, trackpad.gesture.release_velocity(), self.last_touch + LIVE_END],
        })
    }
}

pub struct Turn<'a, 'doc> {
    pub state: &'a mut NativeScroll,
    pub layout: &'a mut PageLayout,
    pub session: &'a Session<'doc>,
    pub slide: Option<(u32, f64)>,
}

impl Turn<'_, '_> {
    pub(crate) fn begin(&mut self, input: &Input) {
        self.state.clock = input.clock;
        self.slide = input.slide;
        if let Some(wheel) = &input.wheel {
            self.state.bounces = wheel.bounces;
        }
        self.state.scale = input.scale;
        self.state.event = input.wheel.is_some();
        if !input.heard {
            (self.state.course, self.state.told) = (None, None);
        }
        self.reconcile();
        let layout = &*self.layout;
        self.state.live.retain(|l| layout.live(l.scroll).is_some());
        self.state.expire(input.clock.now);
    }

    fn reconcile(&mut self) {
        for at in (0..self.state.places.len()).rev() {
            let Place { scroll, at: model, seen, .. } = self.state.places[at];
            let Some(e) = self.layout.live(scroll) else {
                self.state.places.remove(at);
                self.state.drop_scroll(scroll);
                continue;
            };
            let busy = self.state.glide.as_ref().is_some_and(|g| g.scroll == scroll)
                || self.state.pending.is_some_and(|p| p.0 == scroll)
                || self.state.trackpad.as_ref().is_some_and(|t| t.scroll == scroll && (!t.ended || t.dirty));
            if busy {
                let tree = &self.layout.layout.tree;
                let (offset, limit) = (tree.offset(e).y, tree.max_offset(e));
                self.state.places[at] = Place { scroll, at: model + offset - seen, seen: offset, limit };
            } else {
                self.state.places.remove(at);
            }
        }
    }

    fn slid(&self) -> Option<(InstanceId, f64)> {
        let (instance, distance) = self.slide?;
        let e = self.layout.element(instance as usize)?;
        Some((self.layout.identity(e), distance))
    }

    fn mounted(&self, scroll: InstanceId) -> Option<u32> {
        self.layout.live(scroll)
    }

    fn limit(&self, scroll: InstanceId) -> f64 {
        self.mounted(scroll).map_or(0., |e| self.layout.layout.tree.max_offset(e))
    }

    fn place_of(&mut self, scroll: InstanceId) -> usize {
        if let Some(at) = self.state.places.iter().position(|p| p.scroll == scroll) {
            return at;
        }
        let offset = self.mounted(scroll).map_or(0., |e| self.layout.layout.tree.offset(e).y);
        let slide = self.slid().filter(|s| s.0 == scroll).map_or(0., |s| s.1);
        let limit = self.limit(scroll);
        self.state.places.push(Place { scroll, at: offset + slide, seen: offset, limit });
        self.state.places.len() - 1
    }

    fn position(&mut self, scroll: InstanceId) -> f64 {
        let at = self.place_of(scroll);
        self.state.places[at].at
    }

    fn set_position(&mut self, scroll: InstanceId, value: f64) {
        let at = self.place_of(scroll);
        self.state.places[at].at = value;
    }

    fn shown(&mut self, scroll: InstanceId, user: bool) {
        match self.state.moved.iter_mut().find(|m| m.0 == scroll) {
            Some(moved) => moved.1 |= user,
            None => self.state.moved.push((scroll, user)),
        }
    }

    fn release_held(&mut self, scroll: InstanceId) {
        let Some(e) = self.mounted(scroll) else { return };
        if self.layout.holds_row(e) {
            let instance = self.layout.instance(e);
            let _ = self.layout.hold_row(self.session, instance, None, 0., false);
        }
    }

    fn edges(&self, scroll: InstanceId) -> Edges {
        let (mut top, mut bottom) = (true, true);
        let (mut furthest, mut length) = (0., 0.);
        if let Some(e) = self.mounted(scroll) {
            let tree = &self.layout.layout.tree;
            (furthest, length) = (tree.max_offset(e), tree.n(e).frame.height);
            let item = self.layout.instance(e).and_then(|at| self.session.instances().get(at as usize));
            if let Some(props) = item.and_then(|item| item.properties.slice(self.session.properties())) {
                for p in props.iter().filter(|p| p.key == ELASTIC) {
                    if let Ok(policy) = super::page::elastic_policy(self.session.values(), p.value) {
                        (top, bottom) = policy;
                    }
                }
            }
        }
        stretch::edges(furthest, length, top, bottom, false, self.state.bounces)
    }

    fn start_frames(&mut self) {
        if !self.state.framing {
            self.state.framing = true;
            self.state.primed = false;
        }
    }

    pub(crate) fn latched(&self) -> bool {
        self.state.latched.is_some_and(|scroll| self.mounted(scroll).is_some())
    }

    pub(crate) fn policy(&self, wheel: &Wheel) -> WheelPolicy {
        let holds = wheel.holds && self.state.framing && self.state.primed;
        let event = &wheel.event;
        WheelPolicy::event(event.phase.0, event.momentum_phase.0, wheel.precise, wheel.can_defer, holds)
    }

    pub(crate) fn absorb_momentum(&mut self, policy: &WheelPolicy, event: &ScrollEvent) -> bool {
        if policy.clear_touch {
            self.state.touched = None;
        }
        if !policy.momentum {
            return false;
        }
        let Some(scroll) = self.state.glide.as_ref().map(|g| g.scroll) else { return true };
        let Some(trackpad) = &mut self.state.trackpad else { return true };
        trackpad.gesture.observe_momentum(event);
        if !policy.momentum_ended {
            return true;
        }
        let gesture = trackpad.gesture;
        let now = self.state.clock.now;
        if gesture.momentum_end_freezes_glide(self.position(scroll)) {
            let sample = match &self.state.glide {
                Some(glide) if !self.state.clock.replays => glide.plan.momentum_end_sample_time(now),
                _ => now,
            };
            self.stop_glide(true, Some(sample));
        }
        true
    }

    pub(crate) fn wheel(&mut self, wheel: &Wheel, policy: &WheelPolicy, hit: Option<u32>) -> bool {
        if !policy.gesture && self.state.glide.is_some() {
            self.stop_glide(false, None);
        }
        let identity = |layout: &PageLayout, instance: Option<u32>| {
            instance.and_then(|at| layout.element(at as usize)).map(|e| layout.identity(e))
        };
        let forced = identity(self.layout, wheel.forced);
        let hit = identity(self.layout, hit);
        if policy.gesture {
            self.gesture_step(wheel, policy, forced, hit)
        } else {
            self.wheel_step(wheel, forced.or(hit))
        }
    }

    fn wheel_step(&mut self, wheel: &Wheel, target: Option<InstanceId>) -> bool {
        self.state.latched = target;
        let Some((scroll, e)) = target.and_then(|s| Some((s, self.mounted(s)?))) else { return false };
        self.layout.cancel_scroll(e);
        let [x, y] = wheel.event.accelerated;
        let dy = stretch::wheel_distance(Point { x, y }, wheel.precise, None);
        self.state.last_input = self.state.clock.now;
        let same = self.state.pending.is_some_and(|p| p.0 == scroll);
        let queued = self.state.pending.map_or(0., |p| p.1);
        let position = self.position(scroll);
        let step = batch(queued, same, dy, wheel.can_defer, position, self.limit(scroll));
        if step.wait {
            if step.flush {
                self.flush();
            }
            self.state.pending = Some((scroll, step.amount));
            self.start_frames();
        } else {
            self.flush();
            if step.step {
                self.scroll_by_wheel(step.amount, scroll);
            }
        }
        true
    }

    fn gesture_step(&mut self, wheel: &Wheel, policy: &WheelPolicy, forced: Option<InstanceId>, hit: Option<InstanceId>) -> bool {
        if policy.lifted {
            self.state.touched = None;
        }
        if policy.touch_down {
            self.state.latched = forced.or(hit);
        }
        let latched = self.state.latched.filter(|&s| self.mounted(s).is_some());
        let Some(scroll) = latched.or(forced).or(hit) else { return false };
        let Some(e) = self.mounted(scroll) else { return false };
        if !(self.layout.layout.tree.n(e).frame.height > 0.) {
            return false;
        }
        let same = self.state.trackpad.as_ref().is_some_and(|t| t.scroll == scroll);
        let ended = self.state.trackpad.as_ref().is_some_and(|t| t.ended);
        let direct = policy.defer_change && self.steps_directly(wheel.applied);
        let motion = policy.motion(
            same,
            ended,
            direct,
            wheel.can_defer,
            wheel.holds,
            self.state.tracking,
            self.state.gliding,
            self.state.primed,
        );
        if motion.acquire {
            self.layout.cancel_scroll(e);
            self.state.touched = Some(scroll);
            self.state.acquired = true;
        }
        self.stop_glide(true, None);
        self.state.last_input = self.state.clock.now;
        self.state.last_touch = self.state.clock.glide_time();
        if policy.may_begin {
            self.begin_trackpad(scroll, &wheel.event);
            if motion.prime {
                self.state.tracking = true;
                self.start_frames();
            }
            return true;
        }
        if motion.reset {
            self.begin_trackpad(scroll, &wheel.event);
        } else if let Some(trackpad) = &mut self.state.trackpad {
            trackpad.gesture.receive(&wheel.event);
        }
        if policy.began {
            self.state.tracking = true;
            self.begin_live(scroll);
        }
        if motion.defer {
            if let Some(trackpad) = &mut self.state.trackpad {
                trackpad.dirty = true;
            }
            self.start_frames();
            return true;
        }
        self.synchronize(scroll);
        if motion.release {
            self.state.tracking = false;
            self.release(scroll);
        }
        if motion.frames {
            self.start_frames();
        }
        if motion.mark {
            (self.state.last_direct, self.state.marked) = (self.state.clock.now, true);
        }
        true
    }

    fn steps_directly(&self, applied: f64) -> bool {
        let clock = self.state.clock;
        !self.state.primed
            && self.state.pending.is_none()
            && !self.state.trackpad.as_ref().is_some_and(|t| t.dirty)
            && clock.rate_divisor > 0.
            && steps_directly(clock.frame_period, clock.rate_divisor, clock.now - if self.state.marked { self.state.last_direct.max(applied) } else { self.state.last_direct })
    }

    fn flush(&mut self) {
        if let Some(scroll) = self.state.trackpad.as_ref().filter(|t| t.dirty).map(|t| t.scroll) {
            if let Some(trackpad) = &mut self.state.trackpad {
                trackpad.dirty = false;
            }
            if self.mounted(scroll).is_some() {
                self.synchronize(scroll);
            }
        }
        let Some((scroll, dy)) = self.state.pending.take() else { return };
        if self.mounted(scroll).is_some() && dy != 0. {
            self.scroll_by_wheel(dy, scroll);
        }
    }

    fn scroll_by_wheel(&mut self, dy: f64, scroll: InstanceId) {
        let position = self.position(scroll);
        let motion = wheel_move(position, self.limit(scroll), dy);
        if motion.settle {
            self.place(scroll, motion.start, true);
        }
        if motion.report {
            self.report_wheel(scroll);
        }
        self.scroll_by_user(scroll, dy);
    }

    fn scroll_by_user(&mut self, scroll: InstanceId, dy: f64) {
        if self.state.glide.as_ref().is_some_and(|g| g.scroll == scroll) {
            self.stop_glide(true, None);
        }
        self.release_held(scroll);
        let position = self.position(scroll);
        let next = clamped(position + dy, self.limit(scroll));
        if next != position {
            self.set_position(scroll, next);
            self.shown(scroll, true);
        }
    }

    fn place(&mut self, scroll: InstanceId, y: f64, force: bool) {
        if y == self.position(scroll) && !force {
            return;
        }
        self.release_held(scroll);
        self.set_position(scroll, y);
        self.shown(scroll, false);
    }

    fn report_wheel(&mut self, scroll: InstanceId) {
        let live = self.state.live.iter().any(|l| l.scroll == scroll);
        let same = self.state.wheeled.is_some_and(|w| w.0 == scroll);
        let plan = activity(0, live, self.session.has_handler("liveScroll"), same, WHEEL_REST);
        if !plan.schedule {
            return;
        }
        if plan.notify {
            self.state.end_wheel();
            self.state.events.push((scroll, true, false));
        }
        self.state.wheeled = Some((scroll, self.state.clock.now + plan.delay));
    }

    fn begin_live(&mut self, scroll: InstanceId) {
        self.state.end_wheel();
        match self.state.live.iter_mut().find(|l| l.scroll == scroll) {
            Some(live) => live.end = f64::INFINITY,
            None => {
                self.state.live.push(Live { scroll, end: f64::INFINITY });
                self.state.events.push((scroll, true, true));
            }
        }
    }

    fn schedule_live_end(&mut self, scroll: InstanceId) {
        let now = self.state.clock.now;
        if let Some(live) = self.state.live.iter_mut().find(|l| l.scroll == scroll) {
            live.end = now + LIVE_END;
        }
    }

    fn begin_trackpad(&mut self, scroll: InstanceId, event: &ScrollEvent) {
        let (edges, position) = (self.edges(scroll), self.position(scroll));
        let gesture = trackpad(edges, position, self.state.scale, event);
        self.state.trackpad = Some(Trackpad { scroll, gesture, ended: false, dirty: false });
    }

    fn synchronize(&mut self, scroll: InstanceId) {
        if let Some(trackpad) = &mut self.state.trackpad {
            trackpad.dirty = false;
            self.move_by_trackpad(scroll, false);
        }
    }

    fn move_by_trackpad(&mut self, scroll: InstanceId, lift: bool) {
        let (edges, position) = (self.edges(scroll), self.position(scroll));
        let Some(trackpad) = &mut self.state.trackpad else { return };
        let step = trackpad_step(&mut trackpad.gesture, edges, position, lift);
        if step.by == 0. {
            return;
        }
        if step.place {
            self.place(scroll, step.origin, false);
        } else {
            self.scroll_by_user(scroll, step.by);
        }
    }

    fn release(&mut self, scroll: InstanceId) {
        let Some(trackpad) = &mut self.state.trackpad else { return self.schedule_live_end(scroll) };
        trackpad.ended = true;
        self.move_by_trackpad(scroll, true);
        let Some(seed) = self.state.trackpad.as_ref().map(|t| t.gesture.release_velocity()) else { return };
        let position = self.position(scroll);
        let recovery = release_bounce(position, self.limit(scroll), seed);
        if !recovery.is_nan() && self.start_glide(scroll, seed) {
            return;
        }
        if recovery.is_finite() {
            self.place(scroll, recovery, true);
        }
        self.schedule_live_end(scroll);
    }

    fn start_glide(&mut self, scroll: InstanceId, velocity: f64) -> bool {
        if self.mounted(scroll).is_none() {
            return false;
        }
        self.stop_glide(true, None);
        let time = self.state.clock.now;
        let model = self.position(scroll);
        let Some(frames) = self.state.clock.glide_frames(time) else { return false };
        let scale = self.state.scale;
        let plan = GlidePlan::new(time, model, velocity, self.edges(scroll), scale, Some(frames));
        if !(plan.finish() > time) {
            return false;
        }
        self.state.glide = Some(Glide { scroll, plan, scale, last_model: model, last_limit: self.limit(scroll) });
        self.state.gliding = true;
        self.state.last_input = self.state.clock.now;
        self.tick_glide();
        self.start_frames();
        true
    }

    fn rebase(&mut self) {
        let Some(scroll) = self.state.glide.as_ref().map(|g| g.scroll) else { return };
        let (position, limit) = (self.position(scroll), self.limit(scroll));
        let Some(glide) = &mut self.state.glide else { return };
        let step = drift(true, true, false, position, glide.last_model, 0., false, limit, glide.last_limit);
        if step.translate {
            (glide.last_model, glide.last_limit) = (position, limit);
            glide.plan = glide.plan.translated(step.moved, limit);
        }
    }

    fn set_glide_model(&mut self, scroll: InstanceId, tick: &GlideTick) {
        if tick.elastic {
            self.place(scroll, tick.offset, false);
        } else if tick.position {
            self.place(scroll, tick.offset, true);
        }
        self.shown(scroll, false);
    }

    fn tick_glide(&mut self) -> bool {
        let Some(scroll) = self.state.glide.as_ref().map(|g| g.scroll) else { return false };
        if self.mounted(scroll).is_none() {
            self.finish_glide();
            return false;
        }
        let time = self.state.clock.glide_time();
        self.rebase();
        let (position, limit) = (self.position(scroll), self.limit(scroll));
        let Some(glide) = &self.state.glide else { return false };
        let tick = GlideTick::at(&glide.plan, time, position, limit, true);
        self.state.last_input = self.state.clock.now;
        self.set_glide_model(scroll, &tick);
        let position = self.position(scroll);
        if let Some(glide) = &mut self.state.glide {
            glide.last_model = position;
        }
        if tick.done {
            self.finish_glide();
        }
        true
    }

    fn finish_glide(&mut self) {
        let Some(glide) = self.state.glide.take() else { return };
        self.state.latched = None;
        self.state.finished = true;
        self.state.end_live(glide.scroll);
    }

    fn stop_glide(&mut self, touching: bool, sample: Option<f64>) {
        let Some(glide) = self.state.glide.take() else { return };
        let scroll = glide.scroll;
        if self.mounted(scroll).is_none() {
            return;
        }
        let offset = glide.plan.offset(sample.unwrap_or(self.state.clock.now));
        let (position, limit) = (self.position(scroll), self.limit(scroll));
        let tick = sample_glide(position, glide.last_model, offset, true, limit);
        self.set_glide_model(scroll, &tick);
        self.state.latched = None;
        self.state.end_live(scroll);
        let position = self.position(scroll);
        let rebound = settle_after_stop(position, limit, touching);
        if rebound.is_finite() && !self.start_glide(scroll, 0.) {
            self.place(scroll, rebound, true);
        }
    }

    pub(crate) fn frame(&mut self) {
        if !self.state.framing {
            return;
        }
        (self.state.primed, self.state.marked) = (true, false);
        self.flush();
        let active = self.tick_glide();
        let elapsed = self.state.clock.now - self.state.last_input;
        let step = frame_end(
            active,
            self.state.pending.is_some(),
            self.state.trackpad.as_ref().is_some_and(|t| t.dirty),
            self.state.tracking,
            self.state.gliding,
            self.state.trackpad.as_ref().is_some_and(|t| self.mounted(t.scroll).is_some()),
            elapsed,
            GESTURE_HOLD,
            IDLE_HOLD,
        );
        if step == 2 {
            (self.state.tracking, self.state.gliding, self.state.framing) = (false, false, false);
        }
    }

    pub(crate) fn yield_to(&mut self, instance: u32, edge: f64) {
        let Some(e) = self.layout.element(instance as usize) else { return };
        let scroll = self.layout.identity(e);
        if self.state.moving() != Some(scroll) {
            return;
        }
        let Some(&Place { at, limit, .. }) = self.state.places.iter().find(|p| p.scroll == scroll) else { return };
        if (at - clamped(at, limit)) * edge > 0. {
            return;
        }
        self.state.drop_scroll(scroll);
        self.state.places.retain(|p| p.scroll != scroll);
    }

    pub(crate) fn host_takes(&mut self, instance: u32) {
        let Some(e) = self.layout.element(instance as usize) else { return };
        let scroll = self.layout.identity(e);
        if self.state.glide.as_ref().is_some_and(|g| g.scroll == scroll) {
            self.state.glide = None;
            self.state.latched = None;
            self.state.end_live(scroll);
        }
        if self.state.pending.is_some_and(|p| p.0 == scroll) {
            self.state.pending = None;
        }
        self.state.places.retain(|p| p.scroll != scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_wheel_reveals_tall_carets_and_clamps_when_a_growing_field_shrinks() {
        use viewport_action::*;
        let mut wheel = EditorWheel::default();
        let event = |action, value, bottom| EditorViewport {
            action, value, bottom, height: 40., content: 100., ..Default::default()
        };
        assert_eq!(wheel.update(event(REVEAL, 20., 80.)).offset, 20.);
        assert_eq!(wheel.update(event(DRAG, 104., 0.)).offset, 44.);
        assert_eq!(wheel.update(event(REVEAL, -4., 16.)).offset, 40.);
        assert_eq!(wheel.update(EditorViewport { content: 25., ..event(RESIZE, 0., 0.) }).offset, 0.);
    }

    #[test]
    fn editor_wheel_recovers_until_interrupted_by_a_scroll() {
        use viewport_action::*;
        let mut wheel = EditorWheel::default();
        let wheel_event = |phase, value| EditorViewport {
            action: WHEEL, content: 40., height: 20., value, phase, duration: 1., ..Default::default()
        };
        wheel.update(wheel_event(Phase::BEGAN.0, 16.));
        assert_eq!(wheel.update(wheel_event(Phase::ENDED.0, 0.)).recovery, 0.);
        let tick = || EditorViewport { action: TICK, time: 0.5, ..Default::default() };
        assert_eq!(wheel.update(tick()).offset, -1.);
        wheel.update(EditorViewport { action: SCROLL, ..wheel_event(0, 9.) });
        let stopped = wheel.update(tick());
        assert!(stopped.stop);
        assert_eq!(stopped.offset, 9.);
    }

    #[test]
    fn editor_wheel_passes_the_whole_gesture_and_only_consumes_legacy_movement() {
        let mut wheel = EditorWheel::default();
        assert!(!wheel.turn(0., 0., -4., Phase::MAY_BEGIN.0, 0, false).handled);
        assert!(!wheel.turn(0., 10., -4., Phase::CHANGED.0, 0, false).handled);
        assert!(!wheel.turn(0., 10., -4., 0, Phase::BEGAN.0, false).handled);
        assert!(!wheel.turn(0., 10., 4., 0, 0, false).handled);
        let step = wheel.turn(0., 10., -20., 0, 0, true);
        assert!(step.handled && step.stop && step.recovery.is_nan());
        assert_eq!(step.offset, 10.);
    }

    #[test]
    fn editor_wheel_softens_pull_and_recovers_on_release_or_cancellation() {
        let mut wheel = EditorWheel::default();
        let pull = wheel.turn(0., 20., 80., Phase::BEGAN.0, 0, true);
        assert!(pull.handled && pull.stop);
        assert_eq!(pull.offset, -40.);
        let lift = wheel.turn(pull.offset, 20., 8., Phase::ENDED.0, 0, false);
        assert_eq!((lift.offset, lift.recovery), (-42., 0.));
        let coast = wheel.turn(-12., 20., 10., 0, Phase::CHANGED.0, true);
        assert!(coast.handled && !coast.stop && coast.recovery.is_nan());
        assert_eq!(coast.offset, -12.);
        assert_eq!(wheel.turn(8., 20., -40., 0, Phase::CHANGED.0, false).offset, 20.);
        assert_eq!(wheel.turn(24., 20., 0., 0, Phase::CANCELLED.0, true).recovery, 20.);
    }

    #[test]
    fn coalescing_keeps_the_reversed_distance_at_edges() {
        let turn = batch(38., true, -8., true, 92., 100.);
        assert_eq!(turn.amount, 0.);
        assert!(turn.wait && !turn.flush && !turn.step);
        assert_eq!(batch(20., true, 4., true, 90., 100.).amount, 24.);
        assert!(batch(5., false, 0., true, 0., 5.).flush);
        assert!(batch(0., false, 9., false, 0., 5.).step);
    }

    #[test]
    fn only_the_first_wheel_event_reports_the_start() {
        assert!(activity(0, false, true, false, 0.2).notify);
        let next = activity(0, false, true, true, 0.2);
        assert!(!next.notify && next.schedule && next.delay == 0.2);
        assert!(!activity(0, true, true, false, 0.2).schedule);
        assert!(!activity(1, true, true, false, 0.).notify);
        assert!(activity(2, true, true, false, 0.).notify);
        assert!(!activity(3, false, true, false, 0.).schedule);
    }

    #[test]
    fn touch_defers_until_frames_and_releases_on_lift() {
        let motion = |phase: Phase, direct| {
            WheelPolicy::event(phase.0, 0, true, true, true)
                .motion(true, false, direct, true, true, true, false, true)
        };
        let down = motion(Phase::BEGAN, false);
        assert!(down.reset && down.defer && down.frames && down.acquire);
        assert!(!motion(Phase::CHANGED, true).defer);
        let up = motion(Phase::ENDED, false);
        assert!(up.release && !up.reset && !up.defer);
    }
    #[test]
    fn wheel_at_an_edge_recovers_before_requesting_the_next_delta() {
        let step = wheel_move(-15., 80., -1.);
        assert_eq!(step.start, 0.);
        assert!(step.settle && !step.report);
        assert!(wheel_move(-15., 80., 1.).report);
        assert_eq!(release_bounce(108., 80., 0.), 80.);
        assert!(release_bounce(60., 80., 0.).is_nan());
    }

    #[test]
    fn glide_rebases_after_movement_or_a_new_limit() {
        let rebase = |delta, limit| drift(true, true, false, 0., 0., delta, true, limit, 100.).translate;
        assert!(!rebase(0., 100.));
        assert!(!rebase(1e-6, 100.));
        assert!(rebase(0.01, 100.));
        assert!(rebase(-0.01, 100.));
        assert!(rebase(0., 120.));
    }

    #[test]
    fn moving_content_and_changing_extent_request_one_rebase() {
        let changed = drift(true, true, false, 120., 100., 0., false, 800., 800.);
        assert!(changed.translate && changed.moved == 20.);
        assert!(drift(true, true, false, 100., 100., 0., false, 820., 800.).translate);
        assert!(!drift(true, true, true, 120., 100., 0., false, 820., 800.).translate);
        assert!(!drift(true, false, false, 120., 100., 0., false, 820., 800.).translate);
        let nested = drift(true, true, false, 120., 100., 4., true, 820., 800.);
        assert_eq!(nested.moved, 4.);
    }
    #[test]
    fn catch_uses_the_live_origin_unless_a_presentation_track_exists() {
        let positioned = sample_glide(125., 100., 90., true, 500.);
        assert!(positioned.position && !positioned.elastic && positioned.offset == 115.);
        let live = sample_glide(125., 100., 0., false, 500.);
        assert!(!live.position && live.offset == 125.);
        assert_eq!(settle_after_stop(525., 500., false), 500.);
        assert!(settle_after_stop(525., 500., true).is_nan());
        assert!(settle_after_stop(125., 500., false).is_nan());
    }

    #[test]
    fn held_frame_survives_input_and_stops_at_rest() {
        let step = |queued, tracking, elapsed| {
            frame_end(
                false, queued, false, tracking, false, true, elapsed, 0.5, 0.1,
            )
        };
        assert_eq!(step(false, true, 0.2), 1);
        assert_eq!(step(false, true, 0.6), 2);
        assert_eq!(step(true, false, 0.6), 0);
        assert_eq!(step(false, false, 0.2), 2);
    }
}
