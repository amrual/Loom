use crate::math::{PI, Vector, cross, difference, divided, dot, least, length, most};
use crate::{Listener, SAMPLE_RATE};

const HEAD_RADIUS: f32 = 0.0875;
const SOUND_SPEED: f32 = 343.0;
const LEAST: f32 = 0.1;
const DARKEST: f32 = 150.0 * PI / 180.0;
const REAR_LOSS: f32 = 0.5;
const HEAD_FRAMES: f32 = HEAD_RADIUS / SOUND_SPEED * SAMPLE_RATE as f32;

pub(crate) const LEAD_FRAMES: f32 = 14.0;
pub(crate) const SHADOW_POLE: f32 = pole(SOUND_SPEED / HEAD_RADIUS / SAMPLE_RATE as f32);

pub(crate) const fn pole(slope: f32) -> f32 {
    slope / (1.0 + slope)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ear {
    pub delay: f32,
    pub shade: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bearing {
    pub left: Ear,
    pub right: Ear,
    pub rear: f32,
    pub distance: f32,
    pub gain: f32,
}

pub(crate) fn heading(offset: Vector) -> (Vector, f32) {
    let reach = most(most(offset[0].abs(), offset[1].abs()), offset[2].abs());
    let is_placed = offset.iter().all(|value| value.is_finite()) && reach > 0.0;
    let scaled = if is_placed {
        divided(offset, reach)
    } else {
        [0.0; 3]
    };
    let size = length(scaled);
    let distance = if is_placed {
        reach * size
    } else if reach.is_infinite() {
        f32::INFINITY
    } else {
        0.0
    };
    let heading = if distance > 1e-4 && is_placed {
        divided(scaled, size)
    } else {
        [0.0; 3]
    };
    (heading, distance)
}

impl Listener {
    pub fn direction(&self, point: [f32; 3]) -> [f32; 3] {
        let (heading, _) = heading(difference(point, self.position));
        let right = cross(self.forward, self.up);
        let up = cross(right, self.forward);
        let ahead = share(heading, self.forward);
        [share(heading, right), share(heading, up), -ahead]
    }
}

impl Bearing {
    pub fn new(offset: [f32; 3], listener: &Listener) -> Self {
        let (heading, distance) = heading(offset);
        let side = share(heading, cross(listener.forward, listener.up));
        let ahead = share(heading, listener.forward);
        Self {
            left: Ear::new((-side).acos()),
            right: Ear::new(side.acos()),
            rear: 1.0 - REAR_LOSS * most(0.0, -ahead),
            distance,
            gain: 1.0,
        }
    }
}

impl Ear {
    fn new(angle: f32) -> Self {
        let path = if angle < PI / 2.0 {
            -angle.cos()
        } else {
            angle - PI / 2.0
        };
        let (middle, swing) = (1.0 + LEAST / 2.0, 1.0 - LEAST / 2.0);
        Self {
            delay: LEAD_FRAMES + HEAD_FRAMES * path,
            shade: middle + swing * (angle / DARKEST * PI).cos(),
        }
    }
}

pub(crate) fn share(heading: Vector, axis: Vector) -> f32 {
    let size = length(axis);
    if size > 1e-6 && size.is_finite() {
        least(1.0, most(-1.0, dot(heading, axis) / size))
    } else {
        0.0
    }
}
