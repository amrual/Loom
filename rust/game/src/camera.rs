use crate::{
    Point3,
    number::{HALF_TURN, max, min},
};
use std::array::from_fn;

const TURN: f32 = 2.0 * HALF_TURN;

#[derive(Clone, Debug, PartialEq)]
pub struct CameraRig {
    pub smoothing: f32,
    pub dead_zone: Point3,
    pub look_ahead: Point3,
    pub look_ahead_smoothing: f32,
    pub bounds_min: Option<Point3>,
    pub bounds_max: Option<Point3>,
    pub view_half: Point3,
    pub shake_amplitude: Point3,
    pub shake_frequency: f32,
    pub shake_decay: f32,
    position: Point3,
    previous: Point3,
    shake_offset: Point3,
    previous_shake: Point3,
    trauma: f32,
    anchor: Point3,
    lead: Point3,
    returning: bool,
    started: bool,
    shake_time: f32,
    phases: Point3,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            smoothing: 0.15,
            dead_zone: [0.0; 3],
            look_ahead: [0.0; 3],
            look_ahead_smoothing: 0.3,
            bounds_min: None,
            bounds_max: None,
            view_half: [0.0; 3],
            shake_amplitude: [8.0, 8.0, 0.0],
            shake_frequency: 18.0,
            shake_decay: 1.6,
            position: [0.0; 3],
            previous: [0.0; 3],
            shake_offset: [0.0; 3],
            previous_shake: [0.0; 3],
            trauma: 0.0,
            anchor: [0.0; 3],
            lead: [0.0; 3],
            returning: false,
            started: false,
            shake_time: 0.0,
            phases: [0.37, 1.91, 3.13],
        }
    }
}

fn plus(a: Point3, b: Point3) -> Point3 {
    from_fn(|axis| a[axis] + b[axis])
}

fn minus(a: Point3, b: Point3) -> Point3 {
    from_fn(|axis| a[axis] - b[axis])
}

fn towards(from: Point3, gap: Point3, share: f32) -> Point3 {
    from_fn(|axis| from[axis] + gap[axis] * share)
}

fn length_squared([x, y, z]: Point3) -> f32 {
    x * x + y * y + z * z
}

#[inline(always)]
fn smaller(a: f32, b: f32) -> f32 {
    let same = f32::from_bits(a.to_bits() | b.to_bits());
    let other = if (b < a) | a.is_nan() { b } else { a };
    if a == b { same } else { other }
}

#[inline(always)]
fn larger(a: f32, b: f32) -> f32 {
    let same = f32::from_bits(a.to_bits() & b.to_bits());
    let other = if (b > a) | a.is_nan() { b } else { a };
    if a == b { same } else { other }
}

impl CameraRig {
    pub fn position(&self) -> Point3 {
        self.position
    }

    pub fn previous(&self) -> Point3 {
        self.previous
    }

    pub fn shake_offset(&self) -> Point3 {
        self.shake_offset
    }

    pub fn previous_shake(&self) -> Point3 {
        self.previous_shake
    }

    pub fn trauma(&self) -> f32 {
        self.trauma
    }

    pub fn anchor(&self) -> Point3 {
        self.anchor
    }

    pub fn lead(&self) -> Point3 {
        self.lead
    }

    pub fn started(&self) -> bool {
        self.started
    }

    pub fn reset(&mut self, target: Point3) {
        self.anchor = target;
        self.lead = [0.0; 3];
        self.returning = false;
        self.position = self.clamp(target);
        self.previous = self.position;
        self.shake_offset = [0.0; 3];
        self.previous_shake = [0.0; 3];
        self.trauma = 0.0;
        self.shake_time = 0.0;
        self.started = true;
    }

    pub fn aim(&mut self, target: Point3) {
        self.anchor = target;
    }

    pub fn fit(&mut self, view_half: Point3) {
        self.view_half = view_half;
        self.position = self.clamp(self.position);
        self.previous = self.clamp(self.previous);
    }

    pub fn seed(&mut self, value: u64) {
        let mut state = value.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        self.phases = from_fn(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1 << 24) as f32 * TURN
        });
    }

    pub fn shake(&mut self, amount: f32) {
        if amount.is_finite() {
            self.trauma = min(1.0, max(self.trauma, 0.0) + max(0.0, amount));
        }
    }

    pub fn settled(&self) -> bool {
        !self.started
            || self.trauma == 0.0
                && self.shake_offset == [0.0; 3]
                && self.previous_shake == [0.0; 3]
                && length_squared(minus(self.goal(), self.position)) < 1e-6
                && self.position == self.previous
                && (!self.returning || length_squared(minus(self.clamp(self.anchor), self.position)) < 1e-6)
    }

    pub fn goal(&self) -> Point3 {
        self.clamp(plus(self.anchor, self.lead))
    }

    pub fn step(&mut self, target: Point3, velocity: Point3, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        if !self.started {
            self.reset(target);
        }
        let from = self.position;
        self.previous = from;
        self.previous_shake = self.shake_offset;
        let mut lead = from_fn(|axis| velocity[axis] * self.look_ahead[axis]);
        if self.look_ahead_smoothing > 0.0 {
            let gap = minus(lead, self.lead);
            let share = if gap == [0.0; 3] { 1.0 } else { 1.0 - (-dt / self.look_ahead_smoothing).exp() };
            lead = towards(self.lead, gap, share);
        }
        let share = if self.smoothing > 0.0 { 1.0 - (-dt / self.smoothing).exp() } else { 1.0 };
        let anchor = from_fn(|axis| {
            let half = self.dead_zone[axis] * 0.5;
            let delta = target[axis] - self.anchor[axis];
            let side = if delta == 0.0 { 0.0 } else { 1.0_f32.copysign(delta) };
            let edge = target[axis] - side * half;
            if delta.abs() > half { edge } else { self.anchor[axis] }
        });
        (self.lead, self.anchor) = (lead, anchor);
        let destination = plus(anchor, lead);
        let want = self.clamp(destination);
        self.returning = velocity == [0.0; 3] && want != destination && lead != [0.0; 3];
        let gap = minus(want, from);
        self.position = if self.smoothing > 0.0 && gap != [0.0; 3] {
            let near = towards(from, gap, share);
            let stuck = share > 0.0 && near == from;
            let arrived = length_squared(minus(want, near)) < 1e-8;
            self.clamp(if stuck || arrived { want } else { near })
        } else {
            want
        };
        self.step_shake(dt);
    }

    pub fn step_shake(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        self.shake_offset = [0.0; 3];
        if self.trauma.is_nan() || self.trauma <= 0.0 {
            return;
        }
        self.shake_time += dt;
        let power = self.trauma * self.trauma;
        self.trauma = max(0.0, self.trauma - self.shake_decay * dt);
        if self.trauma == 0.0 {
            return;
        }
        let time = self.shake_time * self.shake_frequency * TURN;
        let [x, y, z] = self.phases;
        let wave = |slow: f32, first: f32, fast: f32, second: f32| {
            (time * slow + first).sin() * 0.6 + (time * fast + second).sin() * 0.4
        };
        let waves = [wave(1.0, x, 2.31, y), wave(1.13, y, 2.73, z), wave(0.91, z, 1.97, x)];
        self.shake_offset = from_fn(|axis| self.shake_amplitude[axis] * waves[axis] * power);
    }

    #[inline]
    pub fn clamp(&self, point: Point3) -> Point3 {
        let (Some(low), Some(high)) = (self.bounds_min, self.bounds_max) else { return point };
        from_fn(|axis| {
            let (a, b) = (low[axis] + self.view_half[axis], high[axis] - self.view_half[axis]);
            let middle = (low[axis] + high[axis]) * 0.5;
            let inside = smaller(larger(point[axis], smaller(a, b)), larger(a, b));
            if a > b { middle } else { inside }
        })
    }

    #[inline]
    pub fn interpolated(&self, alpha: f32) -> Point3 {
        let share = max(0.0, min(1.0, alpha));
        from_fn(|axis| {
            self.previous[axis]
                + (self.position[axis] - self.previous[axis]) * share
                + self.previous_shake[axis]
                + (self.shake_offset[axis] - self.previous_shake[axis]) * share
        })
    }
}
