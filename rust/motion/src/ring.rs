use crate::geometry::Point;
use crate::number::{max, min};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RingCurve {
    Linear,
    EaseOut,
    EaseInOut,
    Hermite(f64, f64),
}

impl RingCurve {
    pub fn value(self, t: f64) -> f64 {
        match self {
            Self::Linear => t,
            Self::EaseOut => 1.0 - (1.0 - t).powf(3.0),
            Self::EaseInOut if t < 0.5 => 4.0 * t * t * t,
            Self::EaseInOut => 1.0 - (-2.0 * t + 2.0).powf(3.0) / 2.0,
            Self::Hermite(a, b) => {
                let square = t * t;
                let cube = square * t;
                (cube - 2.0 * square + t) * a + (-2.0 * cube + 3.0 * square) + (cube - square) * b
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingTrack {
    pub from: f64,
    pub to: f64,
    pub start: f64,
    pub delay: f64,
    pub duration: f64,
    pub curve: RingCurve,
}

impl RingTrack {
    pub fn value(&self, time: f64) -> f64 {
        if time < self.start + self.delay {
            return self.from;
        }
        if self.duration <= 0.0 || self.is_finished(time) {
            return self.to;
        }
        let t = min(1.0, max(0.0, (time - self.start - self.delay) / self.duration));
        self.from + (self.to - self.from) * self.curve.value(t)
    }

    pub fn is_finished(&self, time: f64) -> bool {
        time >= self.end()
    }

    pub fn end(&self) -> f64 {
        self.start + self.delay + self.duration
    }
}

impl RingTrack {
    pub const NUMBERS: usize = 8;

    pub fn from_numbers(numbers: &[f64; Self::NUMBERS]) -> Option<Option<Self>> {
        let &[curve, from, to, start, delay, duration, a, b] = numbers;
        let curve = match curve {
            0.0 => return Some(None),
            1.0 => RingCurve::Linear,
            2.0 => RingCurve::EaseOut,
            3.0 => RingCurve::EaseInOut,
            4.0 => RingCurve::Hermite(a, b),
            _ => return None,
        };
        Some(Some(Self { from, to, start, delay, duration, curve }))
    }

    pub fn numbers(track: Option<&Self>) -> [f64; Self::NUMBERS] {
        let Some(track) = track else { return [0.0; Self::NUMBERS] };
        let (curve, a, b) = match track.curve {
            RingCurve::Linear => (1.0, 0.0, 0.0),
            RingCurve::EaseOut => (2.0, 0.0, 0.0),
            RingCurve::EaseInOut => (3.0, 0.0, 0.0),
            RingCurve::Hermite(a, b) => (4.0, a, b),
        };
        [curve, track.from, track.to, track.start, track.delay, track.duration, a, b]
    }
}

const PROGRESS_DURATION: f64 = 0.2;
const ALPHA_DURATION: f64 = 0.22;
const HANDOFF_DURATION: f64 = 0.3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RingMotion {
    pub target_progress: f64,
    shown_progress: f64,
    alpha: f64,
    progress_track: Option<RingTrack>,
    alpha_track: Option<RingTrack>,
}

pub(crate) struct Fetching {
    pub force: bool,
    pub entering: bool,
    pub clockwise: bool,
    pub animated: bool,
    pub keeps_fade: bool,
}

impl RingMotion {
    pub(crate) fn restored(
        [alpha, shown_progress, target_progress]: [f64; 3],
        progress_track: Option<RingTrack>,
        alpha_track: Option<RingTrack>,
    ) -> Self {
        Self { target_progress, shown_progress, alpha, progress_track, alpha_track }
    }

    pub fn shown_progress(&self) -> f64 {
        self.shown_progress
    }

    pub fn alpha(&self) -> f64 {
        self.alpha
    }

    pub fn progress_track(&self) -> Option<&RingTrack> {
        self.progress_track.as_ref()
    }

    pub fn alpha_track(&self) -> Option<&RingTrack> {
        self.alpha_track.as_ref()
    }

    pub fn is_animating(&self) -> bool {
        self.progress_track.is_some() || self.alpha_track.is_some()
    }

    pub(crate) fn set_fetching(&mut self, progress: f64, change: &Fetching, time: f64) {
        if change.force {
            self.shown_progress = progress;
        } else if change.entering && !change.animated {
            self.shown_progress = 0.0;
        }
        let difference = progress - self.shown_progress;
        let moves = if change.clockwise { difference > 0.0 } else { difference != 0.0 };
        self.progress_track = moves.then_some(RingTrack {
            from: self.shown_progress,
            to: progress,
            start: time,
            delay: 0.0,
            duration: PROGRESS_DURATION,
            curve: RingCurve::Linear,
        });
        if !moves {
            self.shown_progress = progress;
        }
        self.target_progress = progress;
        if change.animated && self.alpha < 1.0 {
            self.alpha_track = Some(RingTrack {
                from: self.alpha,
                to: 1.0,
                start: time,
                delay: 0.0,
                duration: ALPHA_DURATION,
                curve: RingCurve::EaseOut,
            });
        } else if !(change.keeps_fade && self.alpha_track.is_some_and(|track| track.to >= 1.0)) {
            self.alpha_track = None;
            self.alpha = 1.0;
        }
    }

    pub(crate) fn set_idle(&mut self, returns_to_remote: bool, animated: bool, time: f64) -> bool {
        self.target_progress = 0.0;
        if animated && self.alpha > 0.0 {
            let (to, duration, delay) = if returns_to_remote {
                (0.0, HANDOFF_DURATION, 0.08)
            } else {
                (1.0, PROGRESS_DURATION, PROGRESS_DURATION * 0.6)
            };
            self.progress_track = Some(RingTrack {
                from: self.shown_progress,
                to,
                start: time,
                delay: 0.0,
                duration,
                curve: RingCurve::EaseOut,
            });
            self.alpha_track = Some(RingTrack {
                from: self.alpha,
                to: 0.0,
                start: time,
                delay,
                duration: ALPHA_DURATION,
                curve: RingCurve::EaseInOut,
            });
            return false;
        }
        *self = Self::default();
        true
    }

    pub(crate) fn complete_flow(&mut self, progress: f64, time: f64) {
        self.alpha_track = None;
        self.alpha = 1.0;
        let moves = (self.target_progress - progress).abs() > 0.001;
        self.shown_progress = if moves { progress } else { self.target_progress };
        self.progress_track = moves.then_some(RingTrack {
            from: progress,
            to: self.target_progress,
            start: time,
            delay: 0.0,
            duration: HANDOFF_DURATION,
            curve: RingCurve::EaseOut,
        });
    }

    pub(crate) fn advance(&mut self, time: f64) -> Option<f64> {
        if let Some(track) = self.progress_track {
            self.shown_progress = track.value(time);
            if track.is_finished(time) {
                self.progress_track = None;
            }
        }
        let track = self.alpha_track?;
        self.alpha = track.value(time);
        if track.is_finished(time) {
            self.alpha_track = None;
            if self.alpha <= 0.0 {
                self.shown_progress = 0.0;
                self.progress_track = None;
                return Some(track.end());
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowMeasure {
    pub diameter: f64,
    pub radius: f64,
    pub stem_length: f64,
    pub entry_distance: f64,
    pub entry_angle: f64,
}

impl FlowMeasure {
    pub fn new(diameter: f64, center: Point, radius: f64) -> Self {
        let outline = Outline::new(diameter, center, radius);
        let (mut entry_distance, mut last) = (0.0, outline.stem[0]);
        outline.before_entry(|point| {
            entry_distance += (point.x - last.x).hypot(point.y - last.y);
            last = point;
        });
        outline.measure(entry_distance)
    }

    pub fn handoff_progress(&self) -> f64 {
        self.stem_length / (2.0 * PI * self.radius)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlowPath {
    pub measure: FlowMeasure,
    pub points: Vec<Point>,
    pub distances: Vec<f64>,
}

impl FlowPath {
    pub fn new(diameter: f64, center: Point, radius: f64) -> Self {
        let outline = Outline::new(diameter, center, radius);
        let length = 3 + 2 * CUBIC_STEPS + ARC_STEPS;
        let (mut points, mut distances) = (Vec::with_capacity(length), Vec::with_capacity(length));
        points.push(outline.stem[0]);
        distances.push(0.0);
        let mut total = 0.0;
        let mut last = outline.stem[0];
        let mut add = |point: Point| {
            total += (point.x - last.x).hypot(point.y - last.y);
            last = point;
            points.push(point);
            distances.push(total);
        };
        outline.before_entry(&mut add);
        for step in 1..=ARC_STEPS {
            let angle = outline.entry_angle + step as f64 / ARC_STEPS as f64 * 2.0 * PI;
            add(around(center, angle, radius));
        }
        Self { measure: outline.measure(distances[2 + 2 * CUBIC_STEPS]), points, distances }
    }

    pub fn total(&self) -> f64 {
        self.distances[self.distances.len() - 1]
    }
}

const CUBIC_STEPS: usize = 48;
const ARC_STEPS: usize = 180;

struct Outline {
    diameter: f64,
    radius: f64,
    stem: [Point; 2],
    tip: Point,
    cubics: [[Point; 3]; 2],
    entry_angle: f64,
}

impl Outline {
    fn new(diameter: f64, ring_center: Point, radius: f64) -> Self {
        let factor = diameter / 50.0;
        let middle = diameter / 2.0;
        let design = |x: f64, y: f64| Point { x: middle + x * factor, y: middle + y * factor };
        let (length, offset) = (18.0 * factor, 1.0 * factor);
        let stem = [
            Point { x: middle, y: middle - length / 2.0 + offset },
            Point { x: middle, y: middle + length / 2.0 - 1.0 + offset },
        ];
        let tip = Point { x: middle, y: middle + length / 2.0 + offset };
        let control = design(-19.755, 9.240);
        let planned = design(-20.299, 7.769);
        let entry_angle = (planned.y - ring_center.y).atan2(planned.x - ring_center.x);
        let entry = around(ring_center, entry_angle, radius);
        let control = Point { x: control.x + entry.x - planned.x, y: control.y + entry.y - planned.y };
        let cubics = [
            [design(0.0, 21.719), design(-12.189, 21.021), design(-18.283, 11.771)],
            [design(-19.07, 10.577), control, entry],
        ];
        Self { diameter, radius, stem, tip, cubics, entry_angle }
    }

    fn before_entry(&self, mut visit: impl FnMut(Point)) {
        visit(self.stem[1]);
        visit(self.tip);
        let mut start = self.tip;
        for [first, second, end] in self.cubics {
            for step in 1..=CUBIC_STEPS {
                let t = step as f64 / CUBIC_STEPS as f64;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                visit(Point {
                    x: a * start.x + b * first.x + c * second.x + d * end.x,
                    y: a * start.y + b * first.y + c * second.y + d * end.y,
                });
            }
            start = end;
        }
    }

    fn measure(&self, entry_distance: f64) -> FlowMeasure {
        let [from, to] = self.stem;
        FlowMeasure {
            diameter: self.diameter,
            radius: self.radius,
            stem_length: (to.x - from.x).hypot(to.y - from.y),
            entry_distance,
            entry_angle: self.entry_angle,
        }
    }
}

fn around(center: Point, angle: f64, radius: f64) -> Point {
    Point { x: center.x + angle.cos() * radius, y: center.y + angle.sin() * radius }
}

#[derive(Clone, Debug, Default)]
pub struct FlowCache {
    paths: Vec<([f64; 4], FlowPath)>,
}

impl FlowCache {
    const LIMIT: usize = 8;

    pub fn path(&mut self, diameter: f64, center: Point, radius: f64) -> &FlowPath {
        let key = [diameter, center.x, center.y, radius];
        let index = self.paths.iter().position(|(known, _)| *known == key).unwrap_or_else(|| {
            if self.paths.len() >= Self::LIMIT {
                self.paths.clear();
            }
            self.paths.push((key, FlowPath::new(diameter, center, radius)));
            self.paths.len() - 1
        });
        &self.paths[index].1
    }
}
