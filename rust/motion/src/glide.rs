use crate::momentum::{Momentum, MomentumInput};
use crate::number::{max, min};
use crate::rubber_band::BandGeometry;

const UNBOUNDED: f64 = 1e8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub furthest: f64,
    pub length: f64,
    pub bounces_at_start: bool,
    pub bounces_at_end: bool,
}

impl Edges {
    pub fn geometry(&self) -> BandGeometry {
        let minimum = if self.bounces_at_start { 0.0 } else { -UNBOUNDED };
        let beyond = if self.bounces_at_end { 0.0 } else { UNBOUNDED };
        BandGeometry::between(minimum, max(0.0, self.furthest) + beyond, self.length)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlideFrames {
    phase: f64,
    period: f64,
}

impl GlideFrames {
    pub fn new(phase: f64, period: f64) -> Self {
        Self { phase, period: if period.is_finite() && period > 0.0 { period } else { 1.0 / 60.0 } }
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn period(&self) -> f64 {
        self.period
    }

    pub fn frame(&self, index: f64) -> f64 {
        self.phase + index * self.period
    }

    pub fn nearest_index(&self, time: f64) -> f64 {
        ((time - self.phase) / self.period).round()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlideSamples {
    pub times: Vec<f64>,
    pub offsets: Vec<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct GlidePlan {
    anchor_time: f64,
    edges: Edges,
    scale: f64,
    frames: GlideFrames,
    momentum: Momentum,
    finish: f64,
    rest: f64,
    bounce_time: Option<f64>,
    lower: f64,
    upper: f64,
}

impl GlidePlan {
    pub const HOLD: f64 = 1.0 / 240.0;
    pub const REPLAY_PERIOD: f64 = 1.0 / 120.0;

    pub fn new(time: f64, anchor: f64, velocity: f64, edges: Edges, scale: f64, frames: Option<GlideFrames>) -> Self {
        let scale = max(1.0, scale);
        let velocity = if velocity.is_finite() { velocity } else { 0.0 };
        let input = MomentumInput { origin: anchor, velocity, tolerance: 1.0 / scale, ..MomentumInput::default() };
        let frames = frames.unwrap_or_else(|| GlideFrames::new(time, Self::REPLAY_PERIOD));
        Self::along(time, input, edges, scale, frames)
    }

    fn along(time: f64, input: MomentumInput, edges: Edges, scale: f64, frames: GlideFrames) -> Self {
        let geometry = edges.geometry();
        let momentum = Momentum::new(MomentumInput {
            document_origin: geometry.document_origin,
            document_height: geometry.document_height,
            clip_height: geometry.clip_height,
            constrained_min_origin: geometry.constrained_origin,
            ..input
        });
        let high = max(0.0, edges.furthest);
        let lower = if edges.bounces_at_start { f64::NEG_INFINITY } else { 0.0 };
        let upper = if edges.bounces_at_end { f64::INFINITY } else { high };
        let mut duration = momentum.duration_until_stop();
        if let Some(hit) = stiff_edge_hit(&momentum, lower, upper) {
            duration = min(duration, hit);
        }
        let edge = min(max(momentum.destination(), lower), upper);
        Self {
            anchor_time: time,
            edges,
            scale,
            frames,
            momentum,
            finish: time + if duration.is_finite() { duration } else { 0.0 },
            rest: min(max(edge, 0.0), high),
            bounce_time: momentum.duration_until_rubber_band().map(|start| time + start),
            lower,
            upper,
        }
    }

    pub fn anchor_time(&self) -> f64 {
        self.anchor_time
    }

    pub fn anchor(&self) -> f64 {
        self.momentum.input().origin
    }

    pub fn edges(&self) -> &Edges {
        &self.edges
    }

    pub fn frames(&self) -> &GlideFrames {
        &self.frames
    }

    pub fn momentum(&self) -> &Momentum {
        &self.momentum
    }

    pub fn finish(&self) -> f64 {
        self.finish
    }

    pub fn rest(&self) -> f64 {
        self.rest
    }

    pub fn bounce_time(&self) -> Option<f64> {
        self.bounce_time
    }

    pub fn time_reaching(&self, offset: f64) -> f64 {
        let direction = if self.rest >= self.anchor() { 1.0 } else { -1.0 };
        let distance = (offset - self.anchor()) * direction;
        if distance.is_nan() || distance <= 0.0 {
            return self.anchor_time;
        }
        let displacement = self.momentum.free_flight_displacement();
        if !((self.rest - offset) * direction > 0.0 && distance < displacement) {
            return f64::INFINITY;
        }
        let left = (displacement - distance) / self.momentum.constant();
        self.anchor_time + self.momentum.free_flight_duration() - left.powf(0.25)
    }

    pub fn translated(&self, distance: f64, furthest: f64) -> Self {
        let input = self.momentum.input();
        let moved = MomentumInput { origin: input.origin + distance, ..*input };
        Self::along(self.anchor_time, moved, Edges { furthest, ..self.edges }, self.scale, self.frames)
    }

    pub fn shifted_time(&self, delta: f64) -> Self {
        Self {
            anchor_time: self.anchor_time + delta,
            frames: GlideFrames::new(self.frames.phase + delta, self.frames.period),
            finish: self.finish + delta,
            bounce_time: self.bounce_time.map(|start| start + delta),
            ..*self
        }
    }

    pub fn is_bouncing(&self, time: f64) -> bool {
        self.bounce_time.is_some_and(|start| time >= start)
    }

    pub fn momentum_end_sample_time(&self, time: f64) -> f64 {
        let index = self.frames.nearest_index(time);
        let nearest = self.frames.frame(index);
        let target = if nearest < time { self.frames.frame(index + 1.0) } else { nearest };
        if self.is_bouncing(target) { time } else { target }
    }

    pub fn speed(&self, time: f64) -> f64 {
        if time < self.finish { self.momentum.speed(max(0.0, time - self.anchor_time)).abs() } else { 0.0 }
    }

    pub fn offset(&self, time: f64) -> f64 {
        if time >= self.finish {
            return self.rest;
        }
        let mut position = self.momentum.position(max(0.0, time - self.anchor_time));
        if position < self.lower {
            position = self.lower;
        }
        if position > self.upper {
            position = self.upper;
        }
        position
    }

    pub fn samples(&self, start: f64, limit: Option<f64>, samples: &mut GlideSamples) {
        let GlideSamples { times, offsets } = samples;
        times.clear();
        offsets.clear();
        let done = max(min(self.finish, limit.unwrap_or(self.finish)), start);
        let last = if done == f64::INFINITY { start } else { done };
        let half = self.frames.period / 2.0;
        let mut index = self.frames.nearest_index(start);
        let mut value = self.offset(self.frames.frame(index));
        times.push(start);
        offsets.push(value);
        loop {
            index += 1.0;
            let frame = self.frames.frame(index);
            let key = frame - half;
            if key.is_nan() || last.is_nan() || key >= last {
                break;
            }
            let next = self.offset(frame);
            if next == value {
                continue;
            }
            value = next;
            if key <= start {
                offsets[0] = next;
                continue;
            }
            times.push(key);
            offsets.push(next);
        }
        times.push(done);
        let is_whole = done >= self.finish;
        offsets.push(if is_whole {
            self.rest
        } else {
            self.offset(self.frames.frame(self.frames.nearest_index(done)))
        });
    }
}

fn stiff_edge_hit(momentum: &Momentum, lower: f64, upper: f64) -> Option<f64> {
    let (origin, destination) = (momentum.input().origin, momentum.destination());
    let edge = if destination > upper {
        upper
    } else if destination < lower {
        lower
    } else {
        return None;
    };
    let direction = if destination >= origin { 1.0 } else { -1.0 };
    let distance = (edge - origin) * direction;
    if distance.is_nan() || distance <= 0.0 {
        return Some(0.0);
    }
    let displacement = momentum.free_flight_displacement();
    if displacement.is_nan() || displacement <= distance {
        return Some(momentum.free_flight_duration());
    }
    let left = (displacement - max(distance - 0.5, 0.0)) / momentum.constant();
    Some(momentum.free_flight_duration() - left.powf(0.25))
}
