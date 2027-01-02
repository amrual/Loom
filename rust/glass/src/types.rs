#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl Size {
    pub const ONE: Self = Self::new(1.0, 1.0);

    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn min_x(&self) -> f64 {
        self.x
    }

    pub fn min_y(&self) -> f64 {
        self.y
    }

    pub fn max_x(&self) -> f64 {
        self.x + self.width
    }

    pub fn max_y(&self) -> f64 {
        self.y + self.height
    }

    pub fn mid_x(&self) -> f64 {
        self.x + self.width / 2.0
    }

    pub fn mid_y(&self) -> f64 {
        self.y + self.height / 2.0
    }

    pub fn center(&self) -> Point {
        Point::new(self.mid_x(), self.mid_y())
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect::new(
            x,
            y,
            self.max_x().max(other.max_x()) - x,
            self.max_y().max(other.max_y()) - y,
        )
    }

    pub fn inset(&self, dx: f64, dy: f64) -> Rect {
        Rect::new(
            self.x + dx,
            self.y + dy,
            self.width - 2.0 * dx,
            self.height - 2.0 * dy,
        )
    }

    pub fn offset(&self, dx: f64, dy: f64) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.width, self.height)
    }
}

impl Rgba {
    pub const fn new(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }
}

pub const HALF_NORMAL_MIN: f32 = f32::from_bits(0x3880_0000);
pub const HALF_STEP: f32 = f32::from_bits(0x3380_0000);

#[inline]
pub fn half_round(x: f32) -> f32 {
    let bits = x.to_bits();
    let sign = bits & 0x8000_0000;
    let mag = bits & 0x7fff_ffff;
    if (0x3880_0000..0x4780_0000).contains(&mag) {
        let rounded = mag.wrapping_add(0x0fff + ((mag >> 13) & 1)) & !0x1fff;
        let out = if rounded == 0x4780_0000 { 0x7f80_0000 } else { rounded };
        return f32::from_bits(sign | out);
    }
    if mag < 0x3880_0000 {
        let rounded = (f32::from_bits(mag) + 0.5) - 0.5;
        return f32::from_bits(sign | rounded.to_bits());
    }
    if mag > 0x7f80_0000 {
        x
    } else {
        f32::from_bits(sign | 0x7f80_0000)
    }
}

pub fn swift_min(x: f64, y: f64) -> f64 {
    if y < x { y } else { x }
}

pub fn swift_max(x: f64, y: f64) -> f64 {
    if y >= x { y } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ref_half_round(x: f32) -> f32 {
        if !x.is_finite() || x == 0.0 {
            return x;
        }
        let a = x.abs();
        let quantum = if a < HALF_NORMAL_MIN {
            HALF_STEP
        } else {
            f32::from_bits((a.to_bits() & 0x7f80_0000) - (10 << 23))
        };
        let r = (a / quantum).round_ties_even() * quantum;
        let v = if r > 65504.0 { f32::INFINITY } else { r };
        if x < 0.0 { -v } else { v }
    }

    #[test]
    fn half_round_matches_reference_at_every_boundary_and_special_value() {
        let cases = [
            0.0_f32,
            -0.0,
            f32::from_bits(1),
            f32::from_bits(0x8000_0001),
            f32::MIN_POSITIVE,
            -f32::MIN_POSITIVE,
            1e-9,
            -1e-9,
            HALF_STEP * 0.5,
            -HALF_STEP * 0.5,
            HALF_STEP,
            -HALF_STEP,
            HALF_STEP * 1.5,
            -HALF_STEP * 1.5,
            HALF_STEP * 2.5,
            -HALF_STEP * 2.5,
            HALF_NORMAL_MIN - HALF_STEP * 0.5,
            -(HALF_NORMAL_MIN - HALF_STEP * 0.5),
            HALF_NORMAL_MIN,
            -HALF_NORMAL_MIN,
            HALF_NORMAL_MIN.next_down(),
            HALF_NORMAL_MIN.next_up(),
            1.0,
            -1.0,
            f32::from_bits(0x3f80_1000),
            f32::from_bits(0x3f80_3000),
            f32::from_bits(0xbf80_3000),
            f32::from_bits(0x3fff_f000),
            f32::from_bits(0x3fff_efff),
            65504.0,
            -65504.0,
            f32::from_bits(0x477f_efff),
            f32::from_bits(0xc77f_efff),
            f32::from_bits(0x477f_f000),
            f32::from_bits(0xc77f_f000),
            f32::from_bits(0x477f_ffff),
            f32::from_bits(0xc77f_ffff),
            65536.0,
            -65536.0,
            f32::MAX,
            -f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::from_bits(0x7fc0_0000),
            f32::from_bits(0x7fc0_1234),
            f32::from_bits(0xffc0_5678),
            f32::from_bits(0x7f80_0001),
            f32::from_bits(0xff80_0042),
        ];
        for x in cases {
            assert_eq!(
                half_round(x).to_bits(),
                ref_half_round(x).to_bits(),
                "bits={:08x}",
                x.to_bits()
            );
        }
        for exp in -26..=16 {
            let base = 2.0_f32.powi(exp);
            for frac in 0..=32u32 {
                let x = base * (1.0 + frac as f32 / 16.0);
                for v in [x, -x, x.next_down(), x.next_up()] {
                    assert_eq!(
                        half_round(v).to_bits(),
                        ref_half_round(v).to_bits(),
                        "exp={exp} bits={:08x}",
                        v.to_bits()
                    );
                }
            }
        }
    }
}
