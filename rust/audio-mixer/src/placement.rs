use crate::Listener;
use crate::math::{PI, Vector, least, most};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub pan: f32,
    pub attenuation: f32,
}

fn clamp(value: f32, low: f32, high: f32) -> f32 {
    least(most(value, low), high)
}

fn unit(vector: [f64; 3]) -> [f32; 3] {
    let norm = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    vector.map(|value| (value / norm) as f32)
}

pub(crate) fn nearness(point: Vector, listener: Vector, range: f32) -> f32 {
    if range <= 0.0 {
        return 1.0;
    }
    let dx = f64::from(point[0]) - f64::from(listener[0]);
    let dy = f64::from(point[1]) - f64::from(listener[1]);
    let dz = f64::from(point[2]) - f64::from(listener[2]);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let share = clamp((distance / f64::from(range)) as f32, 0.0, 1.0);
    let squared = share * share;
    let rest = 1.0 - squared * squared;
    rest * rest
}

impl Placement {
    pub fn new(pan: f32, offset: Option<[f32; 3]>, range: f32, rolloff: f32) -> Self {
        let Some([x, y, _]) = offset.filter(|_| range > 0.0) else {
            return Self {
                pan,
                attenuation: 1.0,
            };
        };
        let dx = f64::from(x);
        let dy = f64::from(y);
        let range = f64::from(range);
        let distance = (dx * dx + dy * dy).sqrt();
        let nearness = clamp((1.0 - distance / range) as f32, 0.0, 1.0);
        let smoothed = nearness * nearness * (3.0 - 2.0 * nearness);
        Self {
            pan: clamp((f64::from(pan) + dx / (range * 0.5)) as f32, -1.0, 1.0),
            attenuation: if rolloff != 1.0 && rolloff > 0.0 {
                smoothed.powf(rolloff)
            } else {
                smoothed
            },
        }
    }

    pub fn point(&self, listener: &Listener) -> [f32; 3] {
        let forward = listener.forward.map(f64::from);
        let up = listener.up.map(f64::from);
        let side = [
            forward[1] * up[2] - forward[2] * up[1],
            forward[2] * up[0] - forward[0] * up[2],
            forward[0] * up[1] - forward[1] * up[0],
        ];
        let right = unit(side);
        let ahead = unit(forward);
        let angle = self.pan * PI / 2.0;
        let (sine, cosine) = (angle.sin(), angle.cos());
        std::array::from_fn(|axis| {
            listener.position[axis] + right[axis] * sine + ahead[axis] * cosine
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearness_avoids_overflow_and_underflow() {
        assert_eq!(nearness([1e20, 0.0, 0.0], [0.0, 0.0, 0.0], 2e20), 0.87890625);
        assert_eq!(nearness([2e38, 0.0, 0.0], [-2e38, 0.0, 0.0], f32::MAX), 0.0);
        assert_eq!(nearness([1e-25, 0.0, 0.0], [0.0, 0.0, 0.0], 1e-25), 0.0);
        assert_eq!(nearness([1e-25, 0.0, 0.0], [0.0, 0.0, 0.0], 2e-25), 0.87890625);
        let tiny = f32::from_bits(1);
        assert_eq!(nearness([tiny, 0.0, 0.0], [0.0, 0.0, 0.0], tiny), 0.0);
        assert!(nearness([f32::NAN, 0.0, 0.0], [0.0, 0.0, 0.0], 10.0).is_nan());
        assert_eq!(nearness([10.0, 0.0, 0.0], [0.0, 0.0, 0.0], 0.0), 1.0);
        assert_eq!(nearness([10.0, 0.0, 0.0], [0.0, 0.0, 0.0], -1.0), 1.0);
    }

    #[test]
    fn placement_new_avoids_overflow_underflow_and_subnormal_range_div_zero() {
        let far = Placement::new(0.0, Some([1e20, 0.0, 0.0]), 2e20, 1.0);
        assert_eq!(far.attenuation, 0.5);
        assert_eq!(far.pan, 1.0);

        let tiny = Placement::new(0.0, Some([1e-25, 0.0, 0.0]), 1e-25, 1.0);
        assert_eq!(tiny.attenuation, 0.0);
        assert_eq!(tiny.pan, 1.0);

        let sub = f32::from_bits(1);
        let center_sub = Placement::new(0.0, Some([0.0, 0.0, 0.0]), sub, 1.0);
        assert_eq!(center_sub.attenuation, 1.0);
        assert_eq!(center_sub.pan, 0.0);

        let half_sub = Placement::new(0.0, Some([sub, 0.0, 0.0]), 4.0 * sub, 1.0);
        assert_eq!(half_sub.attenuation, 0.84375);
        assert_eq!(half_sub.pan, 0.5);

        let inf_range = Placement::new(0.25, Some([1e20, 0.0, 0.0]), f32::INFINITY, 1.0);
        assert_eq!(inf_range.attenuation, 1.0);
        assert_eq!(inf_range.pan, 0.25);

        let normal = Placement::new(0.0, Some([3.0, 4.0, 0.0]), 10.0, 1.0);
        assert_eq!(normal.attenuation, 0.5);
        assert_eq!(normal.pan, 0.6);

        let no_offset = Placement::new(-0.3, None, 10.0, 1.0);
        assert_eq!(no_offset, Placement { pan: -0.3, attenuation: 1.0 });
        let neg_range = Placement::new(0.4, Some([1.0, 0.0, 0.0]), -5.0, 1.0);
        assert_eq!(neg_range, Placement { pan: 0.4, attenuation: 1.0 });
        let nan_range = Placement::new(0.4, Some([1.0, 0.0, 0.0]), f32::NAN, 1.0);
        assert_eq!(nan_range, Placement { pan: 0.4, attenuation: 1.0 });
    }

    #[test]
    fn placement_point_avoids_overflow_and_underflow() {
        let unit_listener = Listener {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
        };
        let expected_center = Placement { pan: 0.0, attenuation: 1.0 }.point(&unit_listener);
        let expected_right = Placement { pan: 1.0, attenuation: 1.0 }.point(&unit_listener);

        let huge = Listener {
            position: [0.0, 0.0, 0.0],
            forward: [1e20, 0.0, 0.0],
            up: [0.0, 1e20, 0.0],
        };
        assert_eq!(Placement { pan: 0.0, attenuation: 1.0 }.point(&huge), expected_center);
        assert_eq!(Placement { pan: 1.0, attenuation: 1.0 }.point(&huge), expected_right);

        let tiny = f32::from_bits(1);
        let subnormal = Listener {
            position: [0.0, 0.0, 0.0],
            forward: [tiny, 0.0, 0.0],
            up: [0.0, tiny, 0.0],
        };
        assert_eq!(Placement { pan: 0.0, attenuation: 1.0 }.point(&subnormal), expected_center);
        assert_eq!(Placement { pan: 1.0, attenuation: 1.0 }.point(&subnormal), expected_right);

        let max_diag = Listener {
            position: [0.0, 0.0, 0.0],
            forward: [f32::MAX, f32::MAX, 0.0],
            up: [0.0, f32::MAX, f32::MAX],
        };
        assert!(
            Placement { pan: 0.5, attenuation: 1.0 }
                .point(&max_diag)
                .iter()
                .all(|value| value.is_finite())
        );

        let nearly_parallel = Listener {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 1e-30, 0.0],
            up: [1.0, 0.0, 0.0],
        };
        let point = Placement { pan: 1.0, attenuation: 1.0 }.point(&nearly_parallel);
        assert!(point.iter().all(|value| value.is_finite()));
        assert!((point[2] + 1.0).abs() < 1e-6);
    }
}
