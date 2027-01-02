const PLACES: usize = 128;
const SHIFT: u32 = 23 - PLACES.trailing_zeros();
const MASK: u32 = (1 << SHIFT) - 1;
const HALF: i32 = 1 << (SHIFT - 1);
const DOUBT: f64 = 5e-11;

pub(crate) struct Power {
    exponent: f64,
    offset: f64,
    scales: [f64; 16],
    poly: [[f64; 4]; PLACES],
}

impl Power {
    pub fn new(exponent: f64, scale: f64, offset: f64) -> Self {
        let half = f64::from(HALF);
        let inv23 = 2.0_f64.powi(-23);
        let c1 = exponent;
        let c2 = c1 * (exponent - 1.0) / 2.0;
        let c3 = c2 * (exponent - 2.0) / 3.0;
        Self {
            exponent,
            offset,
            scales: std::array::from_fn(|halvings| scale * (-(halvings as f64) * exponent).exp2()),
            poly: std::array::from_fn(|index| {
                let middle = 1.0 + index as f64 / PLACES as f64 + half * inv23;
                let base = middle.powf(exponent);
                let step = inv23 / middle;
                [base, base * c1 * step, base * c2 * step * step, base * c3 * step * step * step]
            }),
        }
    }

    #[inline(always)]
    pub fn of(&self, value: f32) -> f32 {
        let bits = value.to_bits();
        let idx = 127_u32.wrapping_sub(bits >> 23) as usize;
        if idx < 16 {
            let scale = self.scales[idx];
            let [c0, c1, c2, c3] = self.poly[(bits >> SHIFT) as usize & (PLACES - 1)];
            let rem = f64::from((bits & MASK) as i32 - HALF);
            let scaled = scale * (c0 + rem * (c1 + rem * (c2 + rem * c3)));
            let val = scaled + self.offset;
            let err = scaled * DOUBT;
            let low = (val - err) as f32;
            let high = (val + err) as f32;
            if low == high {
                return low;
            }
        }
        (self.scales[0] * f64::from(value).powf(self.exponent) + self.offset) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::Power;

    #[test]
    fn a_power_is_nearer_than_its_doubt() {
        for (exponent, scale, offset, start) in [
            (2.4, 1.0, 0.0, 0.001_f32),
            (1.0 / 2.4, 1.0, 0.0, 0.001_f32),
            (1.0 / 2.4, 1.055, -0.055, 0.0031308_f32),
        ] {
            let power = Power::new(exponent, scale, offset);
            for bits in (start.to_bits()..=1.0_f32.to_bits()).step_by(97) {
                let value = f32::from_bits(bits);
                let exact = (scale * f64::from(value).powf(exponent) + offset) as f32;
                assert_eq!(power.of(value).to_bits(), exact.to_bits(), "{exponent} {value}");
            }
            for edge in [
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                0.0,
                -0.0,
                f32::MIN_POSITIVE,
                1e-40,
                -0.5,
                2.0,
                1.0_f32.next_down(),
                1.0,
                1.0_f32.next_up(),
                2.0_f32.powi(-15).next_down(),
                2.0_f32.powi(-15),
                2.0_f32.powi(-15).next_up(),
            ] {
                let exact = (scale * f64::from(edge).powf(exponent) + offset) as f32;
                assert_eq!(power.of(edge).to_bits(), exact.to_bits(), "{exponent} edge {edge}");
            }
        }
    }
}
