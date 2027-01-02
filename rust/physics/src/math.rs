use core::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

pub const LINEAR_SLOP: f32 = 0.005;
pub const SPECULATIVE_DISTANCE: f32 = 4.0 * LINEAR_SLOP;
pub const AABB_MARGIN: f32 = 0.1;
pub const HUGE: f32 = 1e18;
pub const SWIFT_FLOAT_PI: f32 = f32::from_bits(0x4049_0fda);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl V3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline(always)]
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline(always)]
    pub const fn from_array(a: [f32; 3]) -> Self {
        Self {
            x: a[0],
            y: a[1],
            z: a[2],
        }
    }

    #[inline(always)]
    pub fn axis(self, i: usize) -> f32 {
        match i {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    #[inline(always)]
    pub fn set_axis(&mut self, i: usize, v: f32) {
        match i {
            0 => self.x = v,
            1 => self.y = v,
            _ => self.z = v,
        }
    }

    #[inline(always)]
    pub fn dot(self, b: Self) -> f32 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }

    #[inline(always)]
    pub fn cross(self, b: Self) -> Self {
        Self {
            x: self.y * b.z - self.z * b.y,
            y: self.z * b.x - self.x * b.z,
            z: self.x * b.y - self.y * b.x,
        }
    }

    #[inline(always)]
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline(always)]
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    #[inline(always)]
    pub fn dist_sq(self, b: Self) -> f32 {
        (self - b).len_sq()
    }

    #[inline(always)]
    pub fn dist(self, b: Self) -> f32 {
        (self - b).len()
    }

    #[inline(always)]
    pub fn normalize(self) -> Self {
        let l = self.len();
        Self {
            x: self.x / l,
            y: self.y / l,
            z: self.z / l,
        }
    }

    #[inline(always)]
    pub fn norm_or_zero(self) -> Self {
        let l = self.len();
        if l < 1e-12 {
            Self::ZERO
        } else {
            Self {
                x: self.x / l,
                y: self.y / l,
                z: self.z / l,
            }
        }
    }

    #[inline(always)]
    pub fn min(self, b: Self) -> Self {
        Self {
            x: self.x.min(b.x),
            y: self.y.min(b.y),
            z: self.z.min(b.z),
        }
    }

    #[inline(always)]
    pub fn max(self, b: Self) -> Self {
        Self {
            x: self.x.max(b.x),
            y: self.y.max(b.y),
            z: self.z.max(b.z),
        }
    }

    #[inline(always)]
    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        self.max(lo).min(hi)
    }

    #[inline(always)]
    pub fn abs(self) -> Self {
        Self {
            x: self.x.abs(),
            y: self.y.abs(),
            z: self.z.abs(),
        }
    }

    #[inline(always)]
    pub fn max_component(self) -> f32 {
        self.x.max(self.y).max(self.z)
    }

    #[inline(always)]
    pub fn min_component(self) -> f32 {
        self.x.min(self.y).min(self.z)
    }

    #[inline(always)]
    pub fn to_d3(self) -> D3 {
        D3 {
            x: self.x as f64,
            y: self.y as f64,
            z: self.z as f64,
        }
    }
}

impl Add for V3 {
    type Output = Self;
    #[inline(always)]
    fn add(self, r: Self) -> Self {
        Self::new(self.x + r.x, self.y + r.y, self.z + r.z)
    }
}

impl AddAssign for V3 {
    #[inline(always)]
    fn add_assign(&mut self, r: Self) {
        self.x += r.x;
        self.y += r.y;
        self.z += r.z;
    }
}

impl Sub for V3 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, r: Self) -> Self {
        Self::new(self.x - r.x, self.y - r.y, self.z - r.z)
    }
}

impl SubAssign for V3 {
    #[inline(always)]
    fn sub_assign(&mut self, r: Self) {
        self.x -= r.x;
        self.y -= r.y;
        self.z -= r.z;
    }
}

impl Mul<f32> for V3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

impl Mul<V3> for f32 {
    type Output = V3;
    #[inline(always)]
    fn mul(self, v: V3) -> V3 {
        V3::new(self * v.x, self * v.y, self * v.z)
    }
}

impl Mul<V3> for V3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, r: Self) -> Self {
        Self::new(self.x * r.x, self.y * r.y, self.z * r.z)
    }
}

impl MulAssign<f32> for V3 {
    #[inline(always)]
    fn mul_assign(&mut self, s: f32) {
        self.x *= s;
        self.y *= s;
        self.z *= s;
    }
}

impl Div<f32> for V3 {
    type Output = Self;
    #[inline(always)]
    fn div(self, s: f32) -> Self {
        Self::new(self.x / s, self.y / s, self.z / s)
    }
}

impl Div<V3> for V3 {
    type Output = Self;
    #[inline(always)]
    fn div(self, r: Self) -> Self {
        Self::new(self.x / r.x, self.y / r.y, self.z / r.z)
    }
}

impl DivAssign<f32> for V3 {
    #[inline(always)]
    fn div_assign(&mut self, s: f32) {
        self.x /= s;
        self.y /= s;
        self.z /= s;
    }
}

impl Neg for V3 {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self::new(0.0 - self.x, 0.0 - self.y, 0.0 - self.z)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl D3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    #[inline(always)]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    pub const fn splat(v: f64) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline(always)]
    pub fn axis(self, i: usize) -> f64 {
        match i {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    #[inline(always)]
    pub fn set_axis(&mut self, i: usize, v: f64) {
        match i {
            0 => self.x = v,
            1 => self.y = v,
            _ => self.z = v,
        }
    }

    #[inline(always)]
    pub fn dot(self, b: Self) -> f64 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }

    #[inline(always)]
    pub fn cross(self, b: Self) -> Self {
        Self {
            x: self.y * b.z - self.z * b.y,
            y: self.z * b.x - self.x * b.z,
            z: self.x * b.y - self.y * b.x,
        }
    }

    #[inline(always)]
    pub fn len_sq(self) -> f64 {
        self.dot(self)
    }

    #[inline(always)]
    pub fn len(self) -> f64 {
        self.len_sq().sqrt()
    }

    #[inline(always)]
    pub fn normalize(self) -> Self {
        let l = self.len();
        Self::new(self.x / l, self.y / l, self.z / l)
    }

    #[inline(always)]
    pub fn abs(self) -> Self {
        Self::new(self.x.abs(), self.y.abs(), self.z.abs())
    }

    #[inline(always)]
    pub fn min(self, b: Self) -> Self {
        Self::new(self.x.min(b.x), self.y.min(b.y), self.z.min(b.z))
    }

    #[inline(always)]
    pub fn max(self, b: Self) -> Self {
        Self::new(self.x.max(b.x), self.y.max(b.y), self.z.max(b.z))
    }

    #[inline(always)]
    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        self.max(lo).min(hi)
    }

    #[inline(always)]
    pub fn to_v3(self) -> V3 {
        V3::new(self.x as f32, self.y as f32, self.z as f32)
    }
}

impl Add for D3 {
    type Output = Self;
    #[inline(always)]
    fn add(self, r: Self) -> Self {
        Self::new(self.x + r.x, self.y + r.y, self.z + r.z)
    }
}

impl Sub for D3 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, r: Self) -> Self {
        Self::new(self.x - r.x, self.y - r.y, self.z - r.z)
    }
}

impl Mul<f64> for D3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

impl Mul<D3> for f64 {
    type Output = D3;
    #[inline(always)]
    fn mul(self, v: D3) -> D3 {
        D3::new(self * v.x, self * v.y, self * v.z)
    }
}

impl Div<f64> for D3 {
    type Output = Self;
    #[inline(always)]
    fn div(self, s: f64) -> Self {
        Self::new(self.x / s, self.y / s, self.z / s)
    }
}

impl Neg for D3 {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self::new(0.0 - self.x, 0.0 - self.y, 0.0 - self.z)
    }
}

#[inline(always)]
pub(crate) fn clamp_vector(v: V3, limit: f32) -> V3 {
    let vv = v.len_sq();
    if vv > limit * limit {
        if vv == f32::INFINITY && v.x.is_finite() && v.y.is_finite() && v.z.is_finite() {
            let d = v.to_d3();
            let len = d.len();
            let max = f64::from(limit);
            V3::new(
                ((d.x / len) * max) as f32,
                ((d.y / len) * max) as f32,
                ((d.z / len) * max) as f32,
            )
        } else {
            v * (limit / vv.sqrt())
        }
    } else {
        v
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(16))]
pub struct F4(pub [f32; 4]);

impl F4 {
    pub const ZERO: Self = Self([0.0; 4]);
    pub const ONE: Self = Self([1.0; 4]);

    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self([x, y, z, w])
    }

    #[inline(always)]
    pub const fn splat(v: f32) -> Self {
        Self([v, v, v, v])
    }

    #[inline(always)]
    pub const fn from_v3(v: V3, w: f32) -> Self {
        Self([v.x, v.y, v.z, w])
    }

    #[inline(always)]
    pub const fn xyz(self) -> V3 {
        V3::new(self.0[0], self.0[1], self.0[2])
    }

    #[inline(always)]
    pub fn dot(self, b: Self) -> f32 {
        self.0[0] * b.0[0] + self.0[1] * b.0[1] + self.0[2] * b.0[2] + self.0[3] * b.0[3]
    }

    #[inline(always)]
    pub fn min(self, b: Self) -> Self {
        Self([
            self.0[0].min(b.0[0]),
            self.0[1].min(b.0[1]),
            self.0[2].min(b.0[2]),
            self.0[3].min(b.0[3]),
        ])
    }

    #[inline(always)]
    pub fn max(self, b: Self) -> Self {
        Self([
            self.0[0].max(b.0[0]),
            self.0[1].max(b.0[1]),
            self.0[2].max(b.0[2]),
            self.0[3].max(b.0[3]),
        ])
    }

    #[inline(always)]
    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        self.max(lo).min(hi)
    }

    #[inline(always)]
    pub fn abs(self) -> Self {
        Self([
            self.0[0].abs(),
            self.0[1].abs(),
            self.0[2].abs(),
            self.0[3].abs(),
        ])
    }

    #[inline(always)]
    pub fn sqrt(self) -> Self {
        Self([
            self.0[0].sqrt(),
            self.0[1].sqrt(),
            self.0[2].sqrt(),
            self.0[3].sqrt(),
        ])
    }

    #[inline(always)]
    pub fn step(edge: Self, x: Self) -> Self {
        Self([
            if x.0[0] < edge.0[0] { 0.0 } else { 1.0 },
            if x.0[1] < edge.0[1] { 0.0 } else { 1.0 },
            if x.0[2] < edge.0[2] { 0.0 } else { 1.0 },
            if x.0[3] < edge.0[3] { 0.0 } else { 1.0 },
        ])
    }

    #[inline(always)]
    pub fn select_lt(self, other: Self) -> Self {
        Self([
            if other.0[0] < self.0[0] { other.0[0] } else { self.0[0] },
            if other.0[1] < self.0[1] { other.0[1] } else { self.0[1] },
            if other.0[2] < self.0[2] { other.0[2] } else { self.0[2] },
            if other.0[3] < self.0[3] { other.0[3] } else { self.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_gt(self, other: Self) -> Self {
        Self([
            if other.0[0] > self.0[0] { other.0[0] } else { self.0[0] },
            if other.0[1] > self.0[1] { other.0[1] } else { self.0[1] },
            if other.0[2] > self.0[2] { other.0[2] } else { self.0[2] },
            if other.0[3] > self.0[3] { other.0[3] } else { self.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_ge(a: Self, b: Self, when_ge: Self, when_lt: Self) -> Self {
        Self([
            if a.0[0] >= b.0[0] { when_ge.0[0] } else { when_lt.0[0] },
            if a.0[1] >= b.0[1] { when_ge.0[1] } else { when_lt.0[1] },
            if a.0[2] >= b.0[2] { when_ge.0[2] } else { when_lt.0[2] },
            if a.0[3] >= b.0[3] { when_ge.0[3] } else { when_lt.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_gt_val(a: Self, b: Self, when_gt: Self, when_le: Self) -> Self {
        Self([
            if a.0[0] > b.0[0] { when_gt.0[0] } else { when_le.0[0] },
            if a.0[1] > b.0[1] { when_gt.0[1] } else { when_le.0[1] },
            if a.0[2] > b.0[2] { when_gt.0[2] } else { when_le.0[2] },
            if a.0[3] > b.0[3] { when_gt.0[3] } else { when_le.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_lt_val(a: Self, b: Self, when_lt: Self, when_ge: Self) -> Self {
        Self([
            if a.0[0] < b.0[0] { when_lt.0[0] } else { when_ge.0[0] },
            if a.0[1] < b.0[1] { when_lt.0[1] } else { when_ge.0[1] },
            if a.0[2] < b.0[2] { when_lt.0[2] } else { when_ge.0[2] },
            if a.0[3] < b.0[3] { when_lt.0[3] } else { when_ge.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_le_val(a: Self, b: Self, when_le: Self, when_gt: Self) -> Self {
        Self([
            if a.0[0] <= b.0[0] { when_le.0[0] } else { when_gt.0[0] },
            if a.0[1] <= b.0[1] { when_le.0[1] } else { when_gt.0[1] },
            if a.0[2] <= b.0[2] { when_le.0[2] } else { when_gt.0[2] },
            if a.0[3] <= b.0[3] { when_le.0[3] } else { when_gt.0[3] },
        ])
    }

    #[inline(always)]
    pub fn select_eq_val(a: Self, b: Self, when_eq: Self, when_ne: Self) -> Self {
        Self([
            if a.0[0] == b.0[0] { when_eq.0[0] } else { when_ne.0[0] },
            if a.0[1] == b.0[1] { when_eq.0[1] } else { when_ne.0[1] },
            if a.0[2] == b.0[2] { when_eq.0[2] } else { when_ne.0[2] },
            if a.0[3] == b.0[3] { when_eq.0[3] } else { when_ne.0[3] },
        ])
    }

    #[inline(always)]
    pub fn neg_mul_add(self, b: Self, c: Self) -> Self {
        fused_neg_mul_add_f4(self, b, c)
    }

    #[inline(always)]
    pub fn mul_add(self, b: Self, c: Self) -> Self {
        fused_mul_add_f4(self, b, c)
    }
}

pub(crate) trait Multiply {
    fn mad(a: F4, b: F4, c: F4) -> F4;

    #[inline(always)]
    fn nmad(a: F4, b: F4, c: F4) -> F4 {
        Self::mad(-a, b, c)
    }
}

pub(crate) struct Portable;

impl Multiply for Portable {
    #[inline(always)]
    fn mad(a: F4, b: F4, c: F4) -> F4 {
        fused_mul_add_f4(a, b, c)
    }
}

#[cfg(target_arch = "x86_64")]
pub(crate) struct Fused;

#[cfg(target_arch = "x86_64")]
impl Multiply for Fused {
    #[inline(always)]
    fn mad(a: F4, b: F4, c: F4) -> F4 {
        F4([
            a.0[0].mul_add(b.0[0], c.0[0]),
            a.0[1].mul_add(b.0[1], c.0[1]),
            a.0[2].mul_add(b.0[2], c.0[2]),
            a.0[3].mul_add(b.0[3], c.0[3]),
        ])
    }
}

#[inline(always)]
pub fn fused_mul_add_f32(a: f32, b: f32, c: f32) -> f32 {
    #[cfg(all(target_arch = "x86_64", not(target_feature = "fma")))]
    {
        let sum = (a as f64) * (b as f64) + (c as f64);
        let lo = (sum * f64::from_bits(0x3fef_ffff_ffff_ffff)) as f32;
        let hi = (sum * f64::from_bits(0x3ff0_0000_0000_0001)) as f32;
        if lo.to_bits() == hi.to_bits() {
            hi
        } else {
            a.mul_add(b, c)
        }
    }
    #[cfg(not(all(target_arch = "x86_64", not(target_feature = "fma"))))]
    {
        a.mul_add(b, c)
    }
}

#[inline(always)]
pub fn fused_mul_add_f4(a: F4, b: F4, c: F4) -> F4 {
    #[cfg(all(target_arch = "x86_64", not(target_feature = "fma")))]
    {
        let s0 = (a.0[0] as f64) * (b.0[0] as f64) + (c.0[0] as f64);
        let s1 = (a.0[1] as f64) * (b.0[1] as f64) + (c.0[1] as f64);
        let s2 = (a.0[2] as f64) * (b.0[2] as f64) + (c.0[2] as f64);
        let s3 = (a.0[3] as f64) * (b.0[3] as f64) + (c.0[3] as f64);
        let lo_f = f64::from_bits(0x3fef_ffff_ffff_ffff);
        let hi_f = f64::from_bits(0x3ff0_0000_0000_0001);
        let l0 = (s0 * lo_f) as f32;
        let h0 = (s0 * hi_f) as f32;
        let l1 = (s1 * lo_f) as f32;
        let h1 = (s1 * hi_f) as f32;
        let l2 = (s2 * lo_f) as f32;
        let h2 = (s2 * hi_f) as f32;
        let l3 = (s3 * lo_f) as f32;
        let h3 = (s3 * hi_f) as f32;
        let diff = (l0.to_bits() ^ h0.to_bits())
            | (l1.to_bits() ^ h1.to_bits())
            | (l2.to_bits() ^ h2.to_bits())
            | (l3.to_bits() ^ h3.to_bits());
        if diff == 0 {
            F4([h0, h1, h2, h3])
        } else {
            fused_mul_add_f4_exact(a, b, c)
        }
    }
    #[cfg(not(all(target_arch = "x86_64", not(target_feature = "fma"))))]
    {
        F4([
            a.0[0].mul_add(b.0[0], c.0[0]),
            a.0[1].mul_add(b.0[1], c.0[1]),
            a.0[2].mul_add(b.0[2], c.0[2]),
            a.0[3].mul_add(b.0[3], c.0[3]),
        ])
    }
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "fma")))]
#[inline(never)]
fn fused_mul_add_f4_exact(a: F4, b: F4, c: F4) -> F4 {
    F4([
        a.0[0].mul_add(b.0[0], c.0[0]),
        a.0[1].mul_add(b.0[1], c.0[1]),
        a.0[2].mul_add(b.0[2], c.0[2]),
        a.0[3].mul_add(b.0[3], c.0[3]),
    ])
}

#[inline(always)]
pub fn fused_neg_mul_add_f4(a: F4, b: F4, c: F4) -> F4 {
    #[cfg(all(target_arch = "x86_64", not(target_feature = "fma")))]
    {
        fused_mul_add_f4(-a, b, c)
    }
    #[cfg(not(all(target_arch = "x86_64", not(target_feature = "fma"))))]
    {
        F4([
            (-a.0[0]).mul_add(b.0[0], c.0[0]),
            (-a.0[1]).mul_add(b.0[1], c.0[1]),
            (-a.0[2]).mul_add(b.0[2], c.0[2]),
            (-a.0[3]).mul_add(b.0[3], c.0[3]),
        ])
    }
}

#[inline(always)]
pub fn transpose4(r0: F4, r1: F4, r2: F4, r3: F4) -> (F4, F4, F4, F4) {
    (
        F4([r0.0[0], r1.0[0], r2.0[0], r3.0[0]]),
        F4([r0.0[1], r1.0[1], r2.0[1], r3.0[1]]),
        F4([r0.0[2], r1.0[2], r2.0[2], r3.0[2]]),
        F4([r0.0[3], r1.0[3], r2.0[3], r3.0[3]]),
    )
}

impl Add for F4 {
    type Output = Self;
    #[inline(always)]
    fn add(self, r: Self) -> Self {
        Self([
            self.0[0] + r.0[0],
            self.0[1] + r.0[1],
            self.0[2] + r.0[2],
            self.0[3] + r.0[3],
        ])
    }
}

impl AddAssign for F4 {
    #[inline(always)]
    fn add_assign(&mut self, r: Self) {
        self.0[0] += r.0[0];
        self.0[1] += r.0[1];
        self.0[2] += r.0[2];
        self.0[3] += r.0[3];
    }
}

impl Sub for F4 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, r: Self) -> Self {
        Self([
            self.0[0] - r.0[0],
            self.0[1] - r.0[1],
            self.0[2] - r.0[2],
            self.0[3] - r.0[3],
        ])
    }
}

impl SubAssign for F4 {
    #[inline(always)]
    fn sub_assign(&mut self, r: Self) {
        self.0[0] -= r.0[0];
        self.0[1] -= r.0[1];
        self.0[2] -= r.0[2];
        self.0[3] -= r.0[3];
    }
}

impl Mul for F4 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, r: Self) -> Self {
        Self([
            self.0[0] * r.0[0],
            self.0[1] * r.0[1],
            self.0[2] * r.0[2],
            self.0[3] * r.0[3],
        ])
    }
}

impl Mul<f32> for F4 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: f32) -> Self {
        Self([self.0[0] * s, self.0[1] * s, self.0[2] * s, self.0[3] * s])
    }
}

impl Mul<F4> for f32 {
    type Output = F4;
    #[inline(always)]
    fn mul(self, v: F4) -> F4 {
        F4([self * v.0[0], self * v.0[1], self * v.0[2], self * v.0[3]])
    }
}

impl MulAssign for F4 {
    #[inline(always)]
    fn mul_assign(&mut self, r: Self) {
        self.0[0] *= r.0[0];
        self.0[1] *= r.0[1];
        self.0[2] *= r.0[2];
        self.0[3] *= r.0[3];
    }
}

impl Div for F4 {
    type Output = Self;
    #[inline(always)]
    fn div(self, r: Self) -> Self {
        Self([
            self.0[0] / r.0[0],
            self.0[1] / r.0[1],
            self.0[2] / r.0[2],
            self.0[3] / r.0[3],
        ])
    }
}

impl Div<f32> for F4 {
    type Output = Self;
    #[inline(always)]
    fn div(self, s: f32) -> Self {
        Self([self.0[0] / s, self.0[1] / s, self.0[2] / s, self.0[3] / s])
    }
}

impl Neg for F4 {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self([-self.0[0], -self.0[1], -self.0[2], -self.0[3]])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    #[inline(always)]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    #[inline(always)]
    pub const fn from_f4(v: F4) -> Self {
        Self {
            x: v.0[0],
            y: v.0[1],
            z: v.0[2],
            w: v.0[3],
        }
    }

    #[inline(always)]
    pub const fn to_f4(self) -> F4 {
        F4([self.x, self.y, self.z, self.w])
    }

    #[inline(always)]
    pub fn from_axis_angle(angle: f32, axis: V3) -> Self {
        let half = angle * 0.5;
        let s = half.sin();
        let c = half.cos();
        Self {
            x: axis.x * s,
            y: axis.y * s,
            z: axis.z * s,
            w: c,
        }
    }

    #[inline(always)]
    pub const fn imag(self) -> V3 {
        V3::new(self.x, self.y, self.z)
    }

    #[inline(always)]
    pub const fn real(self) -> f32 {
        self.w
    }

    #[inline(always)]
    pub const fn conjugate(self) -> Self {
        Self {
            x: -self.x,
            y: -self.y,
            z: -self.z,
            w: self.w,
        }
    }

    #[inline(always)]
    pub fn dot(self, b: Self) -> f32 {
        self.x * b.x + self.y * b.y + self.z * b.z + self.w * b.w
    }

    #[inline(always)]
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline(always)]
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    #[inline(always)]
    pub fn normalize(self) -> Self {
        let l = self.len();
        Self {
            x: self.x / l,
            y: self.y / l,
            z: self.z / l,
            w: self.w / l,
        }
    }

    #[inline(always)]
    pub fn act(self, v: V3) -> V3 {
        let u = self.imag();
        let s = self.real();
        u * (2.0 * u.dot(v)) + v * (s * s - u.dot(u)) + u.cross(v) * (2.0 * s)
    }

    #[inline(always)]
    pub fn slerp(start: Self, end: Self, t: f32) -> Self {
        let from = start.to_f4();
        let end_v = end.to_f4();
        let to = if from.dot(end_v) >= 0.0 { end_v } else { -end_v };
        let diff = from - to;
        let sum = from + to;
        let angle = 2.0 * diff.dot(diff).sqrt().atan2(sum.dot(sum).sqrt());
        let scale = 1.0 / sinc(angle);
        let from_w = sinc((1.0 - t) * angle) * scale * (1.0 - t);
        let to_w = sinc(t * angle) * scale * t;
        let res = from * from_w + to * to_w;
        Self::from_f4(res).normalize()
    }
}

#[inline(always)]
fn sinc(x: f32) -> f32 {
    if x == 0.0 { 1.0 } else { x.sin() / x }
}

impl Mul for Quat {
    type Output = Self;
    #[inline(always)]
    fn mul(self, b: Self) -> Self {
        let a_im = self.imag();
        let b_im = b.imag();
        let im = b_im * self.w + a_im * b.w + a_im.cross(b_im);
        let r = self.w * b.w - a_im.dot(b_im);
        Self::new(im.x, im.y, im.z, r)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct M3 {
    pub cols: [V3; 3],
}

impl M3 {
    pub const ZERO: Self = Self {
        cols: [V3::ZERO, V3::ZERO, V3::ZERO],
    };

    #[inline(always)]
    pub const fn from_cols(c0: V3, c1: V3, c2: V3) -> Self {
        Self { cols: [c0, c1, c2] }
    }

    #[inline(always)]
    pub const fn from_diagonal(d: V3) -> Self {
        Self {
            cols: [
                V3::new(d.x, 0.0, 0.0),
                V3::new(0.0, d.y, 0.0),
                V3::new(0.0, 0.0, d.z),
            ],
        }
    }

    #[inline(always)]
    pub const fn from_scalar(s: f32) -> Self {
        Self::from_diagonal(V3::splat(s))
    }

    #[inline(always)]
    pub fn from_rows(r0: V3, r1: V3, r2: V3) -> Self {
        Self::from_cols(r0, r1, r2).transpose()
    }

    #[inline(always)]
    pub fn from_quat(q: Quat) -> Self {
        let xx = q.x * q.x;
        let yy = q.y * q.y;
        let zz = q.z * q.z;
        let xy = q.x * q.y;
        let xz = q.x * q.z;
        let yz = q.y * q.z;
        let xw = q.x * q.w;
        let yw = q.y * q.w;
        let zw = q.z * q.w;
        Self::from_cols(
            V3::new(1.0 - 2.0 * (yy + zz), 2.0 * (xy + zw), 2.0 * (xz - yw)),
            V3::new(2.0 * (xy - zw), 1.0 - 2.0 * (zz + xx), 2.0 * (yz + xw)),
            V3::new(2.0 * (xz + yw), 2.0 * (yz - xw), 1.0 - 2.0 * (yy + xx)),
        )
    }

    #[inline(always)]
    pub fn transpose(self) -> Self {
        let [a, b, c] = self.cols;
        Self::from_cols(
            V3::new(a.x, b.x, c.x),
            V3::new(a.y, b.y, c.y),
            V3::new(a.z, b.z, c.z),
        )
    }

    #[inline(always)]
    pub fn determinant(self) -> f32 {
        self.cols[0].dot(self.cols[1].cross(self.cols[2]))
    }

    #[inline(always)]
    pub fn inverse(self) -> Self {
        let [a, b, c] = self.cols;
        let scale = 1.0 / self.determinant();
        Self::from_cols(
            b.cross(c) * scale,
            c.cross(a) * scale,
            a.cross(b) * scale,
        )
        .transpose()
    }

    #[inline(always)]
    pub fn mul_vec(self, v: V3) -> V3 {
        self.cols[0] * v.x + self.cols[1] * v.y + self.cols[2] * v.z
    }

    #[inline(always)]
    pub fn mul_mat(self, b: Self) -> Self {
        Self::from_cols(
            self.mul_vec(b.cols[0]),
            self.mul_vec(b.cols[1]),
            self.mul_vec(b.cols[2]),
        )
    }
}

impl Add for M3 {
    type Output = Self;
    #[inline(always)]
    fn add(self, b: Self) -> Self {
        Self::from_cols(
            self.cols[0] + b.cols[0],
            self.cols[1] + b.cols[1],
            self.cols[2] + b.cols[2],
        )
    }
}

impl AddAssign for M3 {
    #[inline(always)]
    fn add_assign(&mut self, b: Self) {
        self.cols[0] += b.cols[0];
        self.cols[1] += b.cols[1];
        self.cols[2] += b.cols[2];
    }
}

impl Sub for M3 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, b: Self) -> Self {
        Self::from_cols(
            self.cols[0] - b.cols[0],
            self.cols[1] - b.cols[1],
            self.cols[2] - b.cols[2],
        )
    }
}

impl Mul<f32> for M3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: f32) -> Self {
        Self::from_cols(self.cols[0] * s, self.cols[1] * s, self.cols[2] * s)
    }
}

impl Mul<V3> for M3 {
    type Output = V3;
    #[inline(always)]
    fn mul(self, v: V3) -> V3 {
        self.mul_vec(v)
    }
}

impl Mul<M3> for M3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, b: Self) -> Self {
        self.mul_mat(b)
    }
}

#[inline(always)]
pub fn p3_rotation(rotation: Quat) -> Quat {
    let length = rotation.len();
    if length > 1e-6 {
        Quat::new(
            rotation.x / length,
            rotation.y / length,
            rotation.z / length,
            rotation.w / length,
        )
    } else {
        Quat::IDENTITY
    }
}

#[inline(always)]
pub fn rotate(q: Quat, v: V3) -> V3 {
    let u = q.imag();
    let t = u.cross(v) * 2.0;
    v + t * q.real() + u.cross(t)
}

#[inline(always)]
pub fn inv_rotate(q: Quat, v: V3) -> V3 {
    let u = -q.imag();
    let t = u.cross(v) * 2.0;
    v + t * q.real() + u.cross(t)
}

#[inline(always)]
pub fn any_perpendicular(n: V3) -> V3 {
    let a = if n.x.abs() < 0.57735 {
        V3::new(1.0, 0.0, 0.0)
    } else if n.y.abs() < 0.57735 {
        V3::new(0.0, 1.0, 0.0)
    } else {
        V3::new(0.0, 0.0, 1.0)
    };
    n.cross(a).normalize()
}

#[inline(always)]
pub fn tangent_basis(n: V3) -> (V3, V3) {
    let t1 = any_perpendicular(n);
    (t1, n.cross(t1))
}

#[inline(always)]
pub fn integrate_quat(q: Quat, w: V3, h: f32) -> Quat {
    let dq = Quat::new(w.x, w.y, w.z, 0.0) * q;
    let r = Quat::from_f4(q.to_f4() + dq.to_f4() * (0.5 * h));
    r.normalize()
}

#[inline(always)]
pub fn quat_axis_angle(q: Quat) -> V3 {
    let mut v = q.to_f4();
    if v.0[3] < 0.0 {
        v = -v;
    }
    let im = V3::new(v.0[0], v.0[1], v.0[2]);
    let s = im.len();
    if s < 1e-7 {
        return im * 2.0;
    }
    let angle = 2.0 * s.atan2(v.0[3]);
    im * (angle / s)
}

#[inline(always)]
pub fn world_inertia(q: Quat, local: M3) -> M3 {
    let r = M3::from_quat(q);
    r * local * r.transpose()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    pub p: V3,
    pub q: Quat,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        p: V3::ZERO,
        q: Quat::IDENTITY,
    };

    #[inline(always)]
    pub const fn new(p: V3, q: Quat) -> Self {
        Self { p, q }
    }

    #[inline(always)]
    pub fn apply(self, v: V3) -> V3 {
        self.p + rotate(self.q, v)
    }

    #[inline(always)]
    pub fn inv_apply(self, v: V3) -> V3 {
        inv_rotate(self.q, v - self.p)
    }

    #[inline(always)]
    pub fn mul(self, b: Self) -> Self {
        Self {
            p: self.apply(b.p),
            q: self.q * b.q,
        }
    }

    #[inline(always)]
    pub fn inv_mul(self, b: Self) -> Self {
        Self {
            p: inv_rotate(self.q, b.p - self.p),
            q: self.q.conjugate() * b.q,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aabb {
    pub lower: V3,
    pub upper: V3,
}

impl Aabb {
    pub const ZERO: Self = Self {
        lower: V3::ZERO,
        upper: V3::ZERO,
    };

    #[inline(always)]
    pub const fn new(lower: V3, upper: V3) -> Self {
        Self { lower, upper }
    }

    #[inline(always)]
    pub fn overlaps(self, b: Self) -> bool {
        self.lower.x <= b.upper.x
            && b.lower.x <= self.upper.x
            && self.lower.y <= b.upper.y
            && b.lower.y <= self.upper.y
            && self.lower.z <= b.upper.z
            && b.lower.z <= self.upper.z
    }

    #[inline(always)]
    pub fn contains(self, b: Self) -> bool {
        self.lower.x <= b.lower.x
            && self.lower.y <= b.lower.y
            && self.lower.z <= b.lower.z
            && b.upper.x <= self.upper.x
            && b.upper.y <= self.upper.y
            && b.upper.z <= self.upper.z
    }

    #[inline(always)]
    pub fn union(self, b: Self) -> Self {
        Self {
            lower: self.lower.min(b.lower),
            upper: self.upper.max(b.upper),
        }
    }

    #[inline(always)]
    pub fn cost(self) -> f32 {
        let d = self.upper - self.lower;
        2.0 * (d.x * d.y + d.y * d.z + d.z * d.x)
    }

    #[inline(always)]
    pub fn inflated(self, m: f32) -> Self {
        let v = V3::splat(m);
        Self {
            lower: self.lower - v,
            upper: self.upper + v,
        }
    }

    #[inline(always)]
    pub fn center(self) -> V3 {
        (self.lower + self.upper) * 0.5
    }

    #[inline(always)]
    pub fn extents(self) -> V3 {
        (self.upper - self.lower) * 0.5
    }
}
