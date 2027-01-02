use crate::math::{D3, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Gravity,
    Wind,
    Magnet,
    Drag,
    Buoyancy,
    Vortex,
}

impl FieldKind {
    pub fn from_raw(raw: &str) -> Option<Self> {
        Some(match raw {
            "gravity" => Self::Gravity,
            "wind" => Self::Wind,
            "magnet" => Self::Magnet,
            "drag" => Self::Drag,
            "buoyancy" => Self::Buoyancy,
            "vortex" => Self::Vortex,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub kind: FieldKind,
    pub center: V3,
    pub half: Option<V3>,
    pub radius: f32,
    pub vector: V3,
    pub strength: f32,
    pub mask: u32,
}

impl Field {
    pub fn acceleration(&self, point: V3, velocity: V3, gravity: V3, category: u32) -> V3 {
        if self.mask & category == 0 {
            return V3::ZERO;
        }
        let delta = self.center.to_d3() - point.to_d3();
        let apart = delta.abs();
        if self.half.is_some_and(|half| {
            !(apart.x <= half.x as f64 && apart.y <= half.y as f64 && apart.z <= half.z as f64)
        }) {
            return V3::ZERO;
        }
        let squared = delta.len_sq();
        if !squared.is_finite() {
            return V3::ZERO;
        }
        if self.radius > 0. && squared > (self.radius as f64) * (self.radius as f64) {
            return V3::ZERO;
        }
        match self.kind {
            FieldKind::Gravity => self.vector - gravity,
            FieldKind::Wind => self.vector * self.strength,
            FieldKind::Drag => velocity * -self.strength.clamp(0., 60.),
            FieldKind::Buoyancy => -gravity * self.strength - velocity * 2.,
            FieldKind::Magnet | FieldKind::Vortex if squared <= 0.000001 => V3::ZERO,
            FieldKind::Magnet => {
                let distance = squared.sqrt();
                (delta * (self.strength as f64 * self.fade(distance) / distance)).to_v3()
            }
            FieldKind::Vortex => {
                let axis = self.vector.to_d3();
                let length = axis.len();
                let swirl = if length.is_finite() && length > 0.000001 {
                    let crossed = axis.cross(D3::ZERO - delta);
                    D3::new(crossed.x / length, crossed.y / length, crossed.z / length)
                } else {
                    D3::new(0., 0., 1.).cross(D3::ZERO - delta)
                };
                let turn = swirl.len();
                if turn.is_finite() && turn > 0.000001 {
                    (swirl * (self.strength as f64 * self.fade(squared.sqrt()) / turn)).to_v3()
                } else {
                    V3::ZERO
                }
            }
        }
    }

    fn fade(&self, distance: f64) -> f64 {
        if self.radius > 0. { 1. - distance / self.radius as f64 } else { 1. }
    }
}

pub fn acceleration(fields: &[Field], point: V3, velocity: V3, gravity: V3, category: u32) -> V3 {
    fields.iter().fold(V3::ZERO, |sum, field| sum + field.acceleration(point, velocity, gravity, category))
}
