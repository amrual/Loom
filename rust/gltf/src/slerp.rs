use super::math::*;

pub(super) const LANES: usize = 16;
type Lane = [f32; LANES];
type Lanes = [Lane; 4];

#[derive(Clone, Copy)]
pub(super) struct Unit {
    raw: V4,
    unit: V4,
    pub(super) usable: bool,
}
impl Unit {
    pub fn new(raw: V4) -> Self {
        let (unit, usable) = normalized_checked(raw);
        Self { raw, unit, usable }
    }
}
fn dot4(a: V4, b: V4) -> f32 {
    let [x, y, z, w] = std::array::from_fn(|i| a[i] * b[i]);
    if cfg!(target_vendor = "apple") {
        (x + z) + (y + w)
    } else {
        x + y + z + w
    }
}
fn sinc(x: f32) -> f32 {
    if x == 0. { 1. } else { x.sin() / x }
}
pub(super) fn slerp(from: Unit, to: Unit, t: f32) -> V4 {
    let a = from.unit;
    let mut b = if dot4(from.raw, to.raw) < 0. && to.usable {
        to.unit.map(|v| -v)
    } else {
        to.unit
    };
    if dot4(a, b) < 0. {
        b = b.map(|v| -v)
    }
    let angle = 2.
        * length4(std::array::from_fn(|i| a[i] - b[i]))
            .atan2(length4(std::array::from_fn(|i| a[i] + b[i])));
    let whole = sinc(angle);
    let scale = quaternion_reciprocal(whole);
    let before = (1. - t) * angle;
    let first = if before.to_bits() == angle.to_bits() {
        whole
    } else {
        sinc(before)
    };
    let x = first * scale * (1. - t);
    let y = sinc(t * angle) * scale * t;
    rotation_normalize(std::array::from_fn(|i| x * a[i] + y * b[i]))
}
fn products(x: &Lanes, y: &Lanes) -> Lanes {
    std::array::from_fn(|k| std::array::from_fn(|l| x[k][l] * y[k][l]))
}
fn sum4(p: &Lanes) -> Lane {
    std::array::from_fn(|l| {
        if cfg!(target_vendor = "apple") {
            (p[0][l] + p[2][l]) + (p[1][l] + p[3][l])
        } else {
            p[0][l] + p[1][l] + p[2][l] + p[3][l]
        }
    })
}
fn lengths(q: &Lanes) -> Lane {
    sum4(&products(q, q)).map(f32::sqrt)
}
fn negate_where(q: &mut Lanes, negative: &Lane) {
    for lane in q.iter_mut() {
        for (value, sign) in lane.iter_mut().zip(negative) {
            *value = if *sign < 0. { -*value } else { *value };
        }
    }
}
pub(super) fn slerp_lanes(items: &[(Unit, Unit, f32)]) -> [V4; LANES] {
    let count = items.len();
    let pad = items[0];
    let mut raw_a = [[0.; LANES]; 4];
    let mut raw_b = raw_a;
    let mut a = raw_a;
    let mut b = raw_a;
    let mut t = [0.; LANES];
    let mut usable = [true; LANES];
    for l in 0..LANES {
        let (from, to, u) = items.get(l).copied().unwrap_or(pad);
        for k in 0..4 {
            raw_a[k][l] = from.raw[k];
            raw_b[k][l] = to.raw[k];
            a[k][l] = from.unit[k];
            b[k][l] = to.unit[k];
        }
        t[l] = u;
        usable[l] = to.usable;
    }
    let signs = sum4(&products(&raw_a, &raw_b));
    let turned: Lane = std::array::from_fn(|l| if usable[l] { signs[l] } else { 1. });
    negate_where(&mut b, &turned);
    let aligned = sum4(&products(&a, &b));
    negate_where(&mut b, &aligned);
    let difference: Lanes = std::array::from_fn(|k| std::array::from_fn(|l| a[k][l] - b[k][l]));
    let total: Lanes = std::array::from_fn(|k| std::array::from_fn(|l| a[k][l] + b[k][l]));
    let (near, far) = (lengths(&difference), lengths(&total));
    let (mut x, mut y) = ([0.; LANES], [0.; LANES]);
    for l in 0..count {
        let angle = 2. * near[l].atan2(far[l]);
        let whole = sinc(angle);
        let scale = quaternion_reciprocal(whole);
        let before = (1. - t[l]) * angle;
        let first = if before.to_bits() == angle.to_bits() {
            whole
        } else {
            sinc(before)
        };
        x[l] = first * scale * (1. - t[l]);
        y[l] = sinc(t[l] * angle) * scale * t[l];
    }
    let mut v: Lanes =
        std::array::from_fn(|k| std::array::from_fn(|l| x[l] * a[k][l] + y[l] * b[k][l]));
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64")) {
        for l in 0..count {
            let one = rotation_normalize([v[0][l], v[1][l], v[2][l], v[3][l]]);
            for k in 0..4 {
                v[k][l] = one[k];
            }
        }
    } else {
        let len = lengths(&v);
        for lane in v.iter_mut() {
            for (value, length) in lane.iter_mut().zip(len) {
                *value /= length;
            }
        }
    }
    let len = lengths(&v);
    std::array::from_fn(|l| {
        if len[l] > 1e-6 && len[l].is_finite() {
            std::array::from_fn(|k| v[k][l] / len[l])
        } else {
            IDENTITY[3]
        }
    })
}
