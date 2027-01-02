pub mod sections;

use super::{Point, swift_max, swift_min, swipe_wheel::EventPhase};

pub const SETTLE_DURATION: f64 = 0.4;
pub const VELOCITY_WINDOW: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    None,
    Offer(f64),
    Begin(f64),
    Track(f64),
    Cancel,
    Release(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Axis {
    #[default]
    Idle,
    Undecided,
    Horizontal,
    Vertical,
}

#[derive(Clone, Default)]
pub struct Paging {
    axis: Axis,
    began_passed: bool,
    swallows_momentum: bool,
    samples: Vec<(f64, f64)>,
    pub selected_at_start: Option<i64>,
    pub(crate) parked: Option<f64>,
}

fn velocity(now: f64, samples: impl Iterator<Item = (f64, f64)>) -> f64 {
    let mut recent = samples.filter(|(t, _)| now - t <= VELOCITY_WINDOW);
    let Some((first, x)) = recent.next() else {
        return 0.;
    };
    let span = swift_max(now - first, 1. / 60.);
    recent.fold(0. + x, |sum, (_, d)| sum + d) / span
}

pub fn finger_delta(x: f64, inverted: bool) -> f64 {
    if inverted { x } else { -x }
}

impl Paging {
    pub fn is_paging(&self) -> bool {
        self.axis == Axis::Horizontal
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.axis = Axis::Idle;
        self.began_passed = false;
        self.swallows_momentum = false;
        self.selected_at_start = None;
        self.parked = None;
    }

    pub fn record(&mut self, now: f64, delta: f64) {
        self.axis = Axis::Horizontal;
        self.samples.retain(|&(at, _)| now - at <= VELOCITY_WINDOW);
        self.samples.push((now, delta));
    }

    pub fn record_offset(&mut self, now: f64, selected: i64, previous: f64, offset: f64) -> i64 {
        self.selected_at_start.get_or_insert(selected);
        self.record(now, offset - previous);
        neighbor(selected, offset).unwrap_or(-1)
    }

    pub fn velocity(&self, now: f64) -> f64 {
        velocity(now, self.samples.iter().copied())
    }

    pub fn handle<B: Into<Option<bool>>>(
        &mut self,
        phase: EventPhase,
        momentum: EventPhase,
        delta: Point,
        time: f64,
        inverted: bool,
        can_begin: impl FnOnce(f64) -> B,
    ) -> (bool, Step) {
        let pass = (false, Step::None);
        let end = EventPhase::ENDED.0 | EventPhase::CANCELLED.0;
        if momentum.0 != 0 {
            let consumed = self.swallows_momentum;
            if momentum.0 & end != 0 {
                self.swallows_momentum = false;
            }
            return (consumed, Step::None);
        }
        if phase.0 == 0 {
            return pass;
        }
        if phase.0 & (EventPhase::BEGAN.0 | EventPhase::MAY_BEGIN.0) != 0 {
            self.samples.clear();
            self.axis = Axis::Undecided;
            self.began_passed = false;
            self.swallows_momentum = false;
        }
        if phase.0 & end != 0 {
            if std::mem::take(&mut self.axis) != Axis::Horizontal {
                return pass;
            }
            self.swallows_momentum = true;
            let step = if phase.0 & EventPhase::CANCELLED.0 != 0 {
                Step::Cancel
            } else {
                Step::Release(self.velocity(time))
            };
            return (!self.began_passed, step);
        }
        let dx = finger_delta(delta.x, inverted);
        let step = match self.axis {
            Axis::Idle | Axis::Vertical => return pass,
            Axis::Undecided => {
                if delta.x == 0. && delta.y == 0. {
                    self.began_passed |= phase.0 & EventPhase::BEGAN.0 != 0;
                    return pass;
                }
                let accepts = if delta.x.abs() > delta.y.abs() {
                    let Some(accepts) = can_begin(dx).into() else {
                        return (false, Step::Offer(dx));
                    };
                    accepts
                } else {
                    false
                };
                if !accepts {
                    self.axis = Axis::Vertical;
                    return pass;
                }
                self.axis = Axis::Horizontal;
                Step::Begin(dx)
            }
            Axis::Horizontal => Step::Track(dx),
        };
        self.samples.push((time, dx));
        (true, step)
    }

    pub fn release_target(
        &mut self,
        selected: i64,
        count: i64,
        disabled: bool,
        offset: f64,
        width: f64,
        speed: f64,
    ) -> i64 {
        if self.selected_at_start.take() != Some(selected)
            || disabled
            || selected < 0
            || selected >= count
            || !(width > 0.)
        {
            return selected;
        }
        let destination = target(selected, offset, width, speed);
        if (0..count).contains(&destination) {
            destination
        } else {
            selected
        }
    }
}

pub fn offset(current: f64, delta: f64, selected: i64, count: i64, width: f64) -> f64 {
    let low = if selected == count.saturating_sub(1) {
        0.
    } else {
        -width
    };
    let high = if selected == 0 { 0. } else { width };
    swift_min(swift_max(current + delta, low), high)
}

pub fn neighbor(selected: i64, offset: f64) -> Option<i64> {
    if offset > 0. {
        selected.checked_sub(1)
    } else if offset < 0. {
        selected.checked_add(1)
    } else {
        None
    }
}

pub fn target(selected: i64, offset: f64, width: f64, speed: f64) -> i64 {
    let Some(next) = neighbor(selected, offset) else {
        return selected;
    };
    let change = if speed.abs() > 180. {
        (speed > 0.) == (offset > 0.)
    } else {
        offset.abs() > width * 0.35
    };
    if change { next } else { selected }
}

pub fn glide_plan(now: f64, speed: f64, scale: f64) -> loom_motion::GlidePlan {
    loom_motion::GlidePlan::new(
        now,
        0.,
        speed,
        loom_motion::Edges {
            furthest: 1e8,
            length: 1.,
            bounces_at_start: false,
            bounces_at_end: false,
        },
        scale,
        None,
    )
}

impl Glide for loom_motion::GlidePlan {
    fn finish(&self) -> f64 {
        self.finish()
    }
    fn offset(&self, now: f64) -> f64 {
        self.offset(now)
    }
}

impl Fling<loom_motion::GlidePlan> {
    pub fn start(&mut self, now: f64, scale: f64) {
        self.lift(now, scale, glide_plan)
    }
}

pub trait Glide {
    fn finish(&self) -> f64;
    fn offset(&self, now: f64) -> f64;
}

#[derive(Clone)]
struct Course<G> {
    plan: G,
    direction: Point,
    travelled: f64,
}

#[derive(Clone)]
pub struct Fling<G = loom_motion::GlidePlan> {
    moves: Vec<(f64, Point, bool)>,
    course: Option<Course<G>>,
}

impl<G> Default for Fling<G> {
    fn default() -> Self {
        Self {
            moves: Vec::new(),
            course: None,
        }
    }
}

impl<G: Glide> Fling<G> {
    pub fn moving(&self) -> bool {
        self.course.is_some()
    }

    pub fn track(&mut self, delta: Point, now: f64) {
        self.track_sample(delta, now, true);
    }

    pub fn track_sample(&mut self, delta: Point, now: f64, handled: bool) {
        self.course = None;
        self.moves
            .retain(|(time, _, _)| (0.0..=VELOCITY_WINDOW).contains(&(now - time)));
        self.moves.push((now, delta, handled));
    }

    pub fn velocity(&self, now: f64) -> Point {
        if self.moves.len() < 2 || !self.moves.last().is_some_and(|(t, _, _)| now - t <= 0.05) {
            return Point::default();
        }
        Point {
            x: velocity(now, self.moves.iter().map(|&(t, d, _)| (t, d.x))),
            y: velocity(now, self.moves.iter().map(|&(t, d, _)| (t, d.y))),
        }
    }

    pub fn lift(&mut self, now: f64, scale: f64, plan: impl FnOnce(f64, f64, f64) -> G) {
        let handled = self
            .moves
            .iter()
            .any(|&(at, _, handled)| handled && now - at <= VELOCITY_WINDOW);
        let v = if handled {
            self.velocity(now)
        } else {
            Point::default()
        };
        let speed = v.x.hypot(v.y);
        self.stop();
        if speed > 0. {
            let plan = plan(now, speed, scale);
            if plan.finish() > now {
                self.course = Some(Course {
                    plan,
                    direction: Point {
                        x: v.x / speed,
                        y: v.y / speed,
                    },
                    travelled: 0.,
                });
            }
        }
    }

    pub fn step(&mut self, now: f64) -> Option<Point> {
        let course = self.course.as_mut()?;
        let travelled = course.plan.offset(now);
        let moved = travelled - course.travelled;
        course.travelled = travelled;
        let result = Point {
            x: course.direction.x * moved,
            y: course.direction.y * moved,
        };
        if !(now < course.plan.finish()) {
            self.course = None;
        }
        Some(result)
    }

    pub fn stop(&mut self) {
        self.moves.clear();
        self.course = None;
    }
}

#[cfg(test)]
#[path = "paging_tests.rs"]
mod tests;
