pub type V3 = [f32; 3];
pub type V4 = [f32; 4];
pub type Matrix = [V4; 4];
pub const IDENTITY: Matrix = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];
pub fn matrix(values: &[f32]) -> Matrix {
    std::array::from_fn(|i| std::array::from_fn(|j| values[i * 4 + j]))
}
pub fn product(a: &Matrix, b: &Matrix) -> Matrix {
    b.map(|v| transform(a, v))
}
pub fn transform(a: &Matrix, v: V4) -> V4 {
    std::array::from_fn(|row| {
        let mut value = a[0][row] * v[0];
        for i in 1..4 {
            value = add_product(a[i][row], v[i], value)
        }
        value
    })
}
pub fn finite(m: &Matrix) -> bool {
    (0..4).all(|i| (m[0][i] + m[1][i] + m[2][i] + m[3][i]).is_finite())
}
pub fn cross([a, b, c]: V3, [d, e, f]: V3) -> V3 {
    [b * f - c * e, c * d - a * f, a * e - b * d]
}
pub fn dot(a: V3, b: V3) -> f32 {
    let [x, y, z] = std::array::from_fn(|i| a[i] * b[i]);
    x + y + z
}
fn length4_f64(q: V4) -> f64 {
    let [x, y, z, w] = q.map(|n| {
        let d = f64::from(n);
        d * d
    });
    (x + y + z + w).sqrt()
}
pub fn length4(q: V4) -> f32 {
    let [x, y, z, w] = q.map(|n| n * n);
    let sq = if cfg!(target_vendor = "apple") {
        (x + z) + (y + w)
    } else {
        x + y + z + w
    };
    if sq.is_normal() || !q.iter().all(|n| n.is_finite()) {
        sq.sqrt()
    } else {
        length4_f64(q) as f32
    }
}
pub(super) fn normalized_checked(q: V4) -> (V4, bool) {
    let l = length4(q);
    if l > 1e-6 && l.is_finite() {
        return (q.map(|v| v / l), true);
    }
    if !l.is_finite() && q.iter().all(|n| n.is_finite()) {
        let l = length4_f64(q);
        return (q.map(|v| (f64::from(v) / l) as f32), true);
    }
    (IDENTITY[3], false)
}
pub fn normalized(q: V4) -> V4 {
    normalized_checked(q).0
}
fn add_product(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}
pub fn tqs(t: V3, [x, y, z, w]: V4, s: V3) -> Matrix {
    let q = [x, y, z, w];
    let mut m = IDENTITY;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        m[i][i] = if cfg!(target_vendor = "apple") {
            let next = (i + 1) % 4;
            let second = q[next] * q[next];
            let mut v = add_product(q[i], q[i], if next == 3 { second } else { -second });
            for d in 2..4 {
                let axis = (i + d) % 4;
                let part = q[axis];
                v = add_product(if axis == 3 { part } else { -part }, part, v)
            }
            v
        } else {
            1. - 2. * (q[j] * q[j] + q[k] * q[k])
        };
        m[i][j] = 2. * add_product(q[i], q[j], q[k] * w);
        m[i][k] = 2. * add_product(q[i], q[k], -q[j] * w);
    }
    m[3] = [t[0], t[1], t[2], 1.];
    for (col, scale) in m.iter_mut().zip(s) {
        for v in &mut col[..3] {
            *v *= scale
        }
    }
    m
}
pub fn quaternion_reciprocal(x: f32) -> f32 {
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64")) && (0.5..8.0).contains(&x) {
        let bits = x.to_bits();
        let bucket = 256 + ((bits >> 15) & 255);
        let denom = 2 * bucket + 1;
        let significand = (262144 + bucket) / denom;
        let exponent = (bits >> 23) - 126;
        let mut r = significand as f32 / (256 << exponent) as f32;
        for _ in 0..2 {
            r *= (-x).mul_add(r, 2.0)
        }
        r
    } else {
        x.recip()
    }
}
fn quaternion([a, b, c]: [V3; 3]) -> V4 {
    let ratio = |value: f32, r: f32| {
        if cfg!(target_vendor = "apple") {
            value * quaternion_reciprocal(r)
        } else {
            value / r
        }
    };
    let trace = a[0] + b[1] + c[2];
    if trace >= 0.0 {
        let r = 2.0 * (1.0 + trace).sqrt();
        [
            ratio(b[2] - c[1], r),
            ratio(c[0] - a[2], r),
            ratio(a[1] - b[0], r),
            r * 0.25,
        ]
    } else if a[0] >= b[1] && a[0] >= c[2] {
        let r = 2.0 * (1.0 - b[1] - c[2] + a[0]).sqrt();
        [
            r * 0.25,
            ratio(a[1] + b[0], r),
            ratio(a[2] + c[0], r),
            ratio(b[2] - c[1], r),
        ]
    } else if b[1] >= c[2] {
        let r = 2.0 * (1.0 - a[0] - c[2] + b[1]).sqrt();
        [
            ratio(a[1] + b[0], r),
            r * 0.25,
            ratio(b[2] + c[1], r),
            ratio(c[0] - a[2], r),
        ]
    } else {
        let r = 2.0 * (1.0 - a[0] - b[1] + c[2]).sqrt();
        [
            ratio(a[2] + c[0], r),
            ratio(b[2] + c[1], r),
            r * 0.25,
            ratio(a[1] - b[0], r),
        ]
    }
}
pub fn xyz([x, y, z, _]: V4) -> V3 {
    [x, y, z]
}
pub fn decompose(m: Matrix) -> (V3, V4, V3) {
    let [a, b, c, t] = m.map(xyz);
    let [x, y, z] = [a, b, c].map(|v| v.map(f64::from));
    let mut s = [x, y, z].map(|v| dot64(v, v).sqrt() as f32);
    if dot64(x, cross64(y, z)) < 0.0 {
        s[0] = -s[0]
    }
    let least = 1e-8 * s.iter().fold(0f32, |n, v| n.max(v.abs())).min(1.);
    if s.iter().filter(|n| n.abs() <= least).count() > 1 || s.iter().any(|n| !n.is_finite()) {
        return (
            t,
            IDENTITY[3],
            s.map(|v| if v.is_finite() { v } else { 0.0 }),
        );
    }
    let mut rot: [V3; 3] = std::array::from_fn(|i| xyz(m[i]).map(|v| v / s[i]));
    for i in 0..3 {
        if s[i].abs() <= least {
            rot[i] = cross(rot[(i + 1) % 3], rot[(i + 2) % 3])
        }
    }
    (t, normalized(quaternion(rot)), s)
}

pub fn srgb(n: f32) -> f32 {
    let c = n.clamp(0., 1.);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
pub fn triangles(mut indices: Vec<u32>, mode: usize) -> Vec<u32> {
    if mode == 4 {
        indices.truncate(indices.len() / 3 * 3);
        return indices;
    }
    let mut out = Vec::with_capacity(indices.len().saturating_sub(2) * 3);
    for (i, values) in indices.windows(3).enumerate() {
        let (a, b, c) = (values[0], values[1], values[2]);
        out.extend(if mode == 6 {
            [b, c, indices[0]]
        } else if i & 1 == 0 {
            [a, b, c]
        } else {
            [b, a, c]
        })
    }
    out
}
pub(super) fn cross64([a, b, c]: [f64; 3], [d, e, f]: [f64; 3]) -> [f64; 3] {
    [b * f - c * e, c * d - a * f, a * e - b * d]
}
pub(super) fn dot64(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn is_mirrored(m: &Matrix) -> bool {
    let [x, y, z, _] = m.map(|v| xyz(v).map(f64::from));
    let det = dot64(x, cross64(y, z));
    let length = |v| dot64(v, v).sqrt();
    -det > 1e-7 * (length(x) * length(y) * length(z))
}
pub fn flip(indices: &mut [u32]) {
    for tri in indices.as_chunks_mut::<3>().0 {
        tri.swap(1, 2)
    }
}
pub fn bake(
    m: &Matrix,
    positions: &mut [f32],
    normals: &mut [f32],
    cards: &mut [f32],
    indices: &mut [u32],
) {
    if *m == IDENTITY && m[3][..3].iter().all(|v| v.to_bits() == 0) {
        for v in positions {
            *v += 0.0
        }
    } else {
        for p in positions.as_chunks_mut::<3>().0 {
            *p = xyz(transform(m, [p[0], p[1], p[2], 1.]))
        }
    }
    let [a, b, c, _] = m.map(xyz);
    let [x, y, z] = [a, b, c].map(|v| v.map(f64::from));
    if !cards.is_empty() {
        let det = x[0] * (y[1] * z[2] - y[2] * z[1]) - y[0] * (x[1] * z[2] - x[2] * z[1])
            + z[0] * (x[1] * y[2] - x[2] * y[1]);
        let scale = det.abs().powf(1.0 / 3.0);
        for n in cards {
            *n = (f64::from(*n) * scale).clamp(-30.0, 30.) as f32
        }
    }
    let [la, lb, lc] = [a, b, c].map(|v| dot(v, v).sqrt());
    let det = dot(a, cross(b, c));
    let invertible = det.abs() > 1e-7 * (la * lb * lc);
    let mut mirrored = invertible && det < 0.;
    let mut precise = None;
    let mat = if invertible {
        [cross(b, c), cross(c, a), cross(a, b)].map(|col| col.map(|v| v * (1. / det)))
    } else {
        let cof = [cross64(y, z), cross64(z, x), cross64(x, y)];
        let d = dot64(x, cof[0]);
        let [lx, ly, lz] = [x, y, z].map(|v| dot64(v, v).sqrt());
        if d.abs() > 1e-7 * (lx * ly * lz) {
            precise = Some(cof);
            mirrored = d < 0.
        }
        let largest = la.max(lb).max(lc);
        if largest > 0. {
            let [a, b, c] = [a, b, c].map(|v| v.map(|n| n / largest));
            [cross(b, c), cross(c, a), cross(a, b)]
        } else {
            [a, b, c]
        }
    };
    let fallback = [0., 1., 0.];
    for n in normals.as_chunks_mut::<3>().0 {
        *n = if let Some(cof) = precise {
            let [a, b, c] = n.map(f64::from);
            let u = std::array::from_fn(|i| cof[0][i] * a + cof[1][i] * b + cof[2][i] * c);
            let len = dot64(u, u).sqrt();
            if len > 0. && len.is_finite() {
                u.map(|v| (v / if mirrored { -len } else { len }) as f32)
            } else {
                fallback
            }
        } else {
            let u = std::array::from_fn(|i| mat[0][i] * n[0] + mat[1][i] * n[1] + mat[2][i] * n[2]);
            let len = dot(u, u).sqrt();
            if len > 1e-8 && len.is_finite() {
                u.map(|v| v / len)
            } else {
                fallback
            }
        }
    }
    if mirrored {
        flip(indices)
    }
}

pub fn rotation_normalize(v: V4) -> V4 {
    if !cfg!(all(target_vendor = "apple", target_arch = "aarch64")) {
        let len = length4(v);
        if len.is_normal() {
            return v.map(|n| n / len);
        }
        if len != 0. && v.iter().all(|n| n.is_finite()) {
            let len = length4_f64(v);
            return v.map(|n| (f64::from(n) / len) as f32);
        }
        return IDENTITY[3];
    }
    let [x, y, z, w] = v.map(|n| n * n);
    let square = (x + z) + (y + w);
    if square == 0. {
        return IDENTITY[3];
    }
    if !(0.25..4.).contains(&square) {
        return normalized(v);
    }
    let base = if square >= 1. { 0.5 } else { 1. };
    let m = f64::from(square * base * base);
    let steps = if m < 0.5 { 512. } else { 256. };
    let midpoint = ((m * steps).floor() + 0.5) / steps;
    let mut inv = (256. / midpoint.sqrt()).round() as f32 / 256. * base;
    for _ in 0..2 {
        inv *= (-square).mul_add(inv * inv, 3.) * 0.5;
    }
    v.map(|n| n * inv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slerp::{Unit, slerp};

    fn assert_close(actual: V4, expected: V4, tol: f32) {
        for (a, e) in actual.into_iter().zip(expected) {
            assert!(
                a.is_finite() && (a - e).abs() <= tol,
                "got {actual:?}, expected {expected:?}"
            );
        }
    }

    #[test]
    fn length4_and_normalized_handle_extreme_finite_quaternions() {
        let tiny = f32::from_bits(1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(length4([1e20, 0., 0., 0.]), 1e20);
        assert_eq!(length4([-1e20, 0., 0., 0.]), 1e20);
        assert!((length4([1.5e38, 2.0e38, 0., 0.]) - 2.5e38).abs() <= 1e32);
        assert_eq!(length4([1e-20, 0., 0., 0.]), 1e-20);
        assert_eq!(length4([1e-25, 0., 0., 0.]), 1e-25);
        assert_eq!(length4([tiny, 0., 0., 0.]), tiny);
        assert_eq!(length4([0.; 4]), 0.);
        assert!(length4([f32::NAN, 0., 0., 0.]).is_nan());
        assert!(length4([f32::INFINITY, 0., 0., 0.]).is_infinite());
        assert!(length4([f32::NEG_INFINITY, 0., 0., 0.]).is_infinite());

        assert_close(normalized([1e20, 0., 0., 0.]), [1., 0., 0., 0.], 1e-6);
        assert_close(normalized([-1e20, 0., 0., 0.]), [-1., 0., 0., 0.], 1e-6);
        assert_close(normalized([3e38, 3e38, 0., 0.]), [h, h, 0., 0.], 1e-6);
        assert_close(normalized([-f32::MAX, f32::MAX, 0., 0.]), [-h, h, 0., 0.], 1e-6);
        assert_close(normalized([f32::MAX; 4]), [0.5; 4], 1e-6);
        assert_eq!(normalized([1e-20, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(normalized([1e-25, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(normalized([tiny, tiny, 0., 0.]), IDENTITY[3]);
        assert_eq!(normalized([0.; 4]), IDENTITY[3]);
        assert_eq!(normalized([f32::NAN, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(normalized([f32::INFINITY, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(normalized([f32::NEG_INFINITY, 0., 0., 0.]), IDENTITY[3]);

        assert_close(rotation_normalize([1e20, 0., 0., 0.]), [1., 0., 0., 0.], 1e-6);
        assert_close(rotation_normalize([-1e20, 0., 0., 0.]), [-1., 0., 0., 0.], 1e-6);
        assert_close(rotation_normalize([-f32::MAX, f32::MAX, 0., 0.]), [-h, h, 0., 0.], 1e-6);
        assert_close(rotation_normalize([f32::MAX; 4]), [0.5; 4], 1e-6);
        let (expected_unit, expected_pair) =
            if cfg!(all(target_vendor = "apple", target_arch = "aarch64")) {
                (IDENTITY[3], IDENTITY[3])
            } else {
                ([1., 0., 0., 0.], [h, h, 0., 0.])
            };
        assert_close(rotation_normalize([1e-20, 0., 0., 0.]), expected_unit, 1e-6);
        assert_close(rotation_normalize([1e-25, 0., 0., 0.]), expected_unit, 1e-6);
        assert_close(rotation_normalize([tiny, 0., 0., 0.]), expected_unit, 1e-6);
        assert_close(rotation_normalize([tiny, tiny, 0., 0.]), expected_pair, 1e-6);
        assert_eq!(rotation_normalize([0.; 4]), IDENTITY[3]);
        assert_eq!(rotation_normalize([f32::NAN, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(rotation_normalize([f32::INFINITY, 0., 0., 0.]), IDENTITY[3]);
        assert_eq!(rotation_normalize([f32::NEG_INFINITY, 0., 0., 0.]), IDENTITY[3]);

        let a = Unit::new([f32::MAX; 4]);
        let b = Unit::new([1e20, 0., 0., 0.]);
        let c = Unit::new([-f32::MAX, f32::MAX, 0., 0.]);
        let bad_tiny = Unit::new([1e-25, 0., 0., 0.]);
        let bad_inf = Unit::new([f32::NEG_INFINITY, 0., 0., 0.]);
        assert!(a.usable);
        assert!(b.usable);
        assert!(c.usable);
        assert!(!bad_tiny.usable);
        assert!(!bad_inf.usable);
        assert_close(slerp(a, a, 0.5), [0.5; 4], 1e-5);
        assert_close(slerp(b, b, 0.5), [1., 0., 0., 0.], 1e-5);
        assert_close(slerp(c, c, 0.5), [-h, h, 0., 0.], 1e-5);
    }
}
