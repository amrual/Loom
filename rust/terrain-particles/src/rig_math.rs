pub(crate) const PI: f32 = std::f32::consts::PI.next_down();
const TAU: f32 = 2.0 * PI;

pub type Vec3 = [f32; 3];
pub type Quat = [f32; 4];
pub type Mat4 = [[f32; 4]; 4];

pub const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];
pub const IDENTITY_MATRIX: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];
const APPLE_SIMD: bool = cfg!(all(target_vendor = "apple", target_arch = "aarch64"));

pub(crate) const SIDE: Vec3 = [1.0, 0.0, 0.0];
pub(crate) const UP: Vec3 = [0.0, 1.0, 0.0];
pub(crate) const DOWN: Vec3 = [0.0, -1.0, 0.0];
pub(crate) const FORWARD: Vec3 = [0.0, 0.0, 1.0];

#[inline(always)]
pub(crate) fn atan2(y: f32, x: f32) -> f32 {
    f64::from(y).atan2(f64::from(x)) as f32
}

#[inline(always)]
pub fn add<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] + b[i])
}

#[inline(always)]
pub fn sub<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] - b[i])
}

#[inline(always)]
pub fn scale<const N: usize>(a: [f32; N], k: f32) -> [f32; N] {
    a.map(|x| x * k)
}

#[inline(always)]
pub fn fused(a: f32, b: f32, c: f32) -> f32 {
    if APPLE_SIMD {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

const ESTIMATED: std::ops::Range<f32> = f32::MIN_POSITIVE..8.507_059e37;

const ESTIMATES: ([u8; 256], [u8; 256]) = {
    let mut inv = [0; 256];
    let mut root = [0; 256];
    let mut i = 0;
    while i < 256 {
        let n = 2 * i as u32 + 513;
        inv[i] = ((1u32 << 19) / n).div_ceil(2) as u8;
        let scaled = if i < 128 { n * 2 - 512 } else { n - 512 };
        root[i] = ((1u32 << 28) / scaled).isqrt().div_ceil(2) as u8;
        i += 1;
    }
    (inv, root)
};

#[inline]
fn reciprocal(x: f32) -> f32 {
    if !APPLE_SIMD || !ESTIMATED.contains(&x.abs()) {
        return 1.0 / x;
    }
    let (bits, sign) = (x.abs().to_bits(), x.signum());
    let estimate = u32::from(ESTIMATES.0[(bits >> 15) as u8 as usize]);
    let r = f32::from_bits((253 - (bits >> 23)) << 23 | estimate << 15) * sign;
    let r = r * (-x).mul_add(r, 2.0);
    r * (-x).mul_add(r, 2.0)
}

#[inline]
fn reciprocal_root(x: f32) -> f32 {
    if !APPLE_SIMD || !ESTIMATED.contains(&x) {
        return 1.0 / x.sqrt();
    }
    let bits = x.to_bits();
    let estimate = u32::from(ESTIMATES.1[(bits >> 16) as u8 as usize]);
    let r = f32::from_bits(((380 - (bits >> 23)) / 2) << 23 | estimate << 15);
    let r = r * ((-x).mul_add(r * r, 3.0) / 2.0);
    r * ((-x).mul_add(r * r, 3.0) / 2.0)
}

#[inline]
pub fn dot4(a: Quat, b: Quat) -> f32 {
    let [x, y, z, w] = std::array::from_fn(|i| a[i] * b[i]);
    if APPLE_SIMD {
        (x + z) + (y + w)
    } else {
        ((x + y) + z) + w
    }
}

#[inline]
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[0] * b[0] + a[1] * b[1]) + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        fused(a[1], b[2], -(a[2] * b[1])),
        fused(a[2], b[0], -(a[0] * b[2])),
        fused(a[0], b[1], -(a[1] * b[0])),
    ]
}

#[inline]
pub fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

pub fn normalized(v: Vec3, fallback: Vec3) -> Vec3 {
    let len = length(v);
    if len > 1e-8 && len.is_finite() {
        v.map(|x| x / len)
    } else {
        fallback
    }
}

fn unit(v: Vec3) -> Vec3 {
    let len = length(v);
    v.map(|x| x / len)
}

#[inline]
pub fn unit_quat(q: Quat) -> Quat {
    let len = dot4(q, q);
    if len == 0.0 {
        IDENTITY
    } else if APPLE_SIMD {
        scale(q, reciprocal_root(len))
    } else {
        let len = len.sqrt();
        q.map(|x| x / len)
    }
}

#[inline]
pub fn inverse_quat(q: Quat) -> Quat {
    let len = dot4(q, q);
    let conjugate = [-q[0], -q[1], -q[2], q[3]];
    if APPLE_SIMD {
        scale(conjugate, reciprocal(len))
    } else {
        conjugate.map(|x| x / len)
    }
}

fn xyz([x, y, z, _]: Quat) -> Vec3 {
    [x, y, z]
}

#[inline]
pub fn mul_quat(a: Quat, b: Quat) -> Quat {
    if APPLE_SIMD {
        let [x, y, z, w] = b;
        let rows = [[w, z, -y, x], [-z, w, x, y], [y, -x, w, z], [-x, -y, -z, w]];
        return rows.map(|r| fused(a[0], r[0], a[1] * r[1]) + fused(a[2], r[2], a[3] * r[3]));
    }
    let a_imag = xyz(a);
    let b_imag = xyz(b);
    let [x, y, z] = add(
        add(scale(b_imag, a[3]), scale(a_imag, b[3])),
        cross(a_imag, b_imag),
    );
    [x, y, z, a[3] * b[3] - dot(a_imag, b_imag)]
}

pub(crate) fn act(q: Quat, v: Vec3) -> Vec3 {
    let u = xyz(q);
    let s = q[3];
    add(
        add(scale(u, 2.0 * dot(u, v)), scale(v, s * s - dot(u, u))),
        scale(cross(u, v), 2.0 * s),
    )
}

pub fn axis_angle(angle: f32, axis: Vec3) -> Quat {
    let half = angle / 2.0;
    let [x, y, z] = scale(axis, half.sin());
    [x, y, z, half.cos()]
}

pub fn from_to(a: Vec3, b: Vec3) -> Quat {
    fn half_turn(from: Vec3, half: Vec3) -> Quat {
        let [x, y, z] = cross(from, half);
        [x, y, z, dot(from, half)]
    }

    let u = normalized(a, FORWARD);
    let v = normalized(b, FORWARD);
    let cosine = dot(u, v);
    if cosine > 0.999_999 {
        return IDENTITY;
    }
    if cosine < -0.999_999 {
        let mut axis = cross(SIDE, u);
        if length(axis) < 1e-4 {
            axis = cross(UP, u);
        }
        return axis_angle(PI, unit(axis));
    }
    let half = unit(add(u, v));
    if cosine >= 0.0 {
        half_turn(u, half)
    } else {
        mul_quat(
            half_turn(half, unit(add(half, v))),
            half_turn(u, unit(add(u, half))),
        )
    }
}

#[inline]
pub fn slerp(from: Quat, to: Quat, t: f32) -> Quat {
    fn sinc(x: f32) -> f32 {
        if x == 0.0 { 1.0 } else { x.sin() / x }
    }

    let to = if dot4(from, to) >= 0.0 {
        to
    } else {
        to.map(|x| -x)
    };
    let diff = sub(from, to);
    let sum = add(from, to);
    let angle = 2.0 * atan2(dot4(diff, diff).sqrt(), dot4(sum, sum).sqrt());
    let k = reciprocal(sinc(angle));
    let from_weight = sinc((1.0 - t) * angle) * k * (1.0 - t);
    let to_weight = sinc(t * angle) * k * t;
    unit_quat(std::array::from_fn(|i| {
        fused(from_weight, from[i], to_weight * to[i])
    }))
}

#[inline]
pub fn slerp_from_identity(to: Quat, t: f32) -> Quat {
    let x2 = to[0] * to[0];
    let y2 = to[1] * to[1];
    let z2 = to[2] * to[2];
    if !(x2 + y2 + z2).is_finite() {
        return slerp(IDENTITY, to, t);
    }
    let to = if to[3] >= 0.0 {
        to
    } else {
        [-to[0], -to[1], -to[2], -to[3]]
    };
    let dw = 1.0 - to[3];
    let sw = 1.0 + to[3];
    let (diff_sq, sum_sq) = if APPLE_SIMD {
        let xz = x2 + z2;
        (xz + (y2 + dw * dw), xz + (y2 + sw * sw))
    } else {
        let xyz = (x2 + y2) + z2;
        (xyz + dw * dw, xyz + sw * sw)
    };
    let angle = 2.0 * atan2(diff_sq.sqrt(), sum_sq.sqrt());
    let one_minus_t = 1.0 - t;
    let (from_weight, to_weight) = if angle == 0.0 {
        (one_minus_t, t)
    } else {
        let k = reciprocal(angle.sin() / angle);
        let a1 = one_minus_t * angle;
        let a2 = t * angle;
        let s1 = if a1 == 0.0 { 1.0 } else { a1.sin() / a1 };
        let s2 = if a2 == 0.0 { 1.0 } else { a2.sin() / a2 };
        (s1 * k * one_minus_t, s2 * k * t)
    };
    unit_quat([
        fused(from_weight, 0.0, to_weight * to[0]),
        fused(from_weight, 0.0, to_weight * to[1]),
        fused(from_weight, 0.0, to_weight * to[2]),
        fused(from_weight, 1.0, to_weight * to[3]),
    ])
}

pub fn limited(q: Quat, max_angle: f32) -> Quat {
    let angle = 2.0 * atan2(length(xyz(q)), q[3].abs());
    if angle > max_angle && angle > 1e-6 {
        slerp(IDENTITY, q, max_angle / angle)
    } else {
        q
    }
}

pub fn wrap(angle: f32) -> f32 {
    let mut x = angle % TAU;
    if x > PI {
        x -= TAU;
    }
    if x < -PI {
        x += TAU;
    }
    x
}

pub fn approach(dt: f32, rate: f32) -> f32 {
    if dt > 0.0 {
        1.0 - (-dt * rate).exp()
    } else {
        0.0
    }
}

#[inline(always)]
pub fn compose(translation: Vec3, [x, y, z, w]: Quat, [sx, sy, sz]: Vec3) -> Mat4 {
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (xw, yw, zw) = (x * w, y * w, z * w);
    if APPLE_SIMD {
        let sum = |a, b, c, d| 2.0 * fused(a, b, c * d);
        let diagonal = |a: f32, b: f32, c: f32| fused(w, w, fused(-c, c, fused(a, a, -(b * b))));
        let last = fused(-y, y, fused(-x, x, fused(z, z, w * w)));
        let middle = fused(-x, x, fused(w, w, fused(y, y, -(z * z))));
        return [
            [
                diagonal(x, y, z) * sx,
                sum(x, y, z, w) * sx,
                sum(x, z, -y, w) * sx,
                0.0,
            ],
            [
                sum(x, y, -z, w) * sy,
                middle * sy,
                sum(y, z, x, w) * sy,
                0.0,
            ],
            [sum(z, x, y, w) * sz, sum(y, z, -x, w) * sz, last * sz, 0.0],
            [translation[0], translation[1], translation[2], 1.0],
        ];
    }
    [
        [
            (1.0 - 2.0 * (yy + zz)) * sx,
            2.0 * (xy + zw) * sx,
            2.0 * (xz - yw) * sx,
            0.0,
        ],
        [
            2.0 * (xy - zw) * sy,
            (1.0 - 2.0 * (zz + xx)) * sy,
            2.0 * (yz + xw) * sy,
            0.0,
        ],
        [
            2.0 * (xz + yw) * sz,
            2.0 * (yz - xw) * sz,
            (1.0 - 2.0 * (yy + xx)) * sz,
            0.0,
        ],
        [translation[0], translation[1], translation[2], 1.0],
    ]
}

#[inline(always)]
pub fn transform(m: Mat4, [x, y, z, w]: Quat) -> Quat {
    let [c0, c1, c2, c3] = m;
    [
        fused(c3[0], w, fused(c2[0], z, fused(c1[0], y, c0[0] * x))),
        fused(c3[1], w, fused(c2[1], z, fused(c1[1], y, c0[1] * x))),
        fused(c3[2], w, fused(c2[2], z, fused(c1[2], y, c0[2] * x))),
        fused(c3[3], w, fused(c2[3], z, fused(c1[3], y, c0[3] * x))),
    ]
}

#[inline(always)]
pub fn multiply(left: Mat4, right: Mat4) -> Mat4 {
    [
        transform(left, right[0]),
        transform(left, right[1]),
        transform(left, right[2]),
        transform(left, right[3]),
    ]
}

pub fn translation(m: Mat4) -> Vec3 {
    xyz(m[3])
}

pub fn point(m: Mat4, [x, y, z]: Vec3) -> Vec3 {
    xyz(transform(m, [x, y, z, 1.0]))
}

pub fn direction(m: Mat4, [x, y, z]: Vec3) -> Vec3 {
    xyz(transform(m, [x, y, z, 0.0]))
}

pub fn rotation(m: Mat4) -> Quat {
    let [a, b, c] = [xyz(m[0]), xyz(m[1]), xyz(m[2])];
    let (la, lb, lc) = (length(a), length(b), length(c));
    if !(la > 1e-8 && lb > 1e-8 && lc > 1e-8) {
        return IDENTITY;
    }
    let [ax, ay, az] = a.map(|x| x / la);
    let [bx, by, bz] = b.map(|x| x / lb);
    let [cx, cy, cz] = c.map(|x| x / lc);
    let trace = ax + by + cz;
    let q = if trace >= 0.0 {
        let r = 2.0 * (1.0 + trace).sqrt();
        [(bz - cy) / r, (cx - az) / r, (ay - bx) / r, r / 4.0]
    } else if ax >= by && ax >= cz {
        let r = 2.0 * (1.0 - by - cz + ax).sqrt();
        [r / 4.0, (ay + bx) / r, (az + cx) / r, (bz - cy) / r]
    } else if by >= cz {
        let r = 2.0 * (1.0 - ax - cz + by).sqrt();
        [(ay + bx) / r, r / 4.0, (bz + cy) / r, (cx - az) / r]
    } else {
        let r = 2.0 * (1.0 - ax - by + cz).sqrt();
        [(az + cx) / r, (bz + cy) / r, r / 4.0, (ay - bx) / r]
    };
    unit_quat(q)
}

pub fn inverse([a, b, c, d]: Mat4) -> Option<Mat4> {
    fn pairs([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> [f32; 6] {
        [
            ax * by - bx * ay,
            ax * bz - bx * az,
            ax * bw - bx * aw,
            ay * bz - by * az,
            ay * bw - by * aw,
            az * bw - bz * aw,
        ]
    }

    let [l0, l1, l2, l3, l4, l5] = pairs(a, b);
    let [u0, u1, u2, u3, u4, u5] = pairs(c, d);
    let det = (l0 * u5 - l1 * u4 + l2 * u3) + l3 * u2 - l4 * u1 + l5 * u0;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    let [cx, cy, cz, cw] = c;
    let [dx, dy, dz, dw] = d;
    let result = [
        [
            by * u5 - bz * u4 + bw * u3,
            az * u4 - ay * u5 - aw * u3,
            dy * l5 - dz * l4 + dw * l3,
            cz * l4 - cy * l5 - cw * l3,
        ],
        [
            bz * u2 - bx * u5 - bw * u1,
            ax * u5 - az * u2 + aw * u1,
            dz * l2 - dx * l5 - dw * l1,
            cx * l5 - cz * l2 + cw * l1,
        ],
        [
            bx * u4 - by * u2 + bw * u0,
            ay * u2 - ax * u4 - aw * u0,
            dx * l4 - dy * l2 + dw * l0,
            cy * l2 - cx * l4 - cw * l0,
        ],
        [
            by * u1 - bx * u3 - bz * u0,
            ax * u3 - ay * u1 + az * u0,
            dy * l1 - dx * l3 - dz * l0,
            cx * l3 - cy * l1 + cz * l0,
        ],
    ]
    .map(|col| scale(col, 1.0 / det));
    result
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_mantissas_match_the_rounded_quotients() {
        for i in 0..256 {
            let bits = (i as u32) << 16;
            let scaled = if bits & 0x80_0000 == 0 {
                (bits >> 14 & 0x1fc) + 0x202
            } else {
                (bits >> 15 & 0xfe) + 0x101
            };
            let root = (f64::from(1 << 28) / f64::from(scaled)).sqrt().ceil() as u32 / 2;
            assert_eq!(ESTIMATES.1[i], root as u8);
            let scaled = (i as u32 * 2) + 0x201;
            assert_eq!(ESTIMATES.0[i], ((1u32 << 19) / scaled).div_ceil(2) as u8);
        }
    }

    #[test]
    fn opposite_parallel_and_zero_directions() {
        assert_eq!(from_to([0.0; 3], [0.0; 3]), IDENTITY);
        assert_eq!(from_to(SIDE, [4.0, 0.0, 0.0]), IDENTITY);
        let opposite = from_to(SIDE, [-1.0, 0.0, 0.0]);
        assert_eq!(opposite, axis_angle(PI, [0.0, 0.0, -1.0]));
        assert_eq!(limited(opposite, 0.0), IDENTITY);
        assert_eq!(limited(opposite, TAU), opposite);
        assert_eq!(wrap(-TAU).to_bits(), (-0.0_f32).to_bits());
        assert_eq!(wrap(PI), PI);
        assert_eq!(wrap(-PI), -PI);
    }

    #[test]
    fn limited_uses_shortest_arc_for_negative_scalar_quaternion() {
        let small = axis_angle(0.4, UP);
        let negated = small.map(|v| -v);
        assert_eq!(limited(negated, 1.0), negated);
        let clamped = limited(negated, 0.2);
        let expected = axis_angle(0.2, UP);
        assert!(dot4(clamped, expected).abs() > 1.0 - 1e-6);
        assert!(length(sub(act(clamped, SIDE), act(expected, SIDE))) < 1e-5);
        assert_eq!(limited([0.0, 0.0, 0.0, -1.0], 0.5), [0.0, 0.0, 0.0, -1.0]);
        let over_half = axis_angle(TAU - 0.4, UP);
        assert_eq!(limited(over_half, 1.0), over_half);
        let clamped_over = limited(over_half, 0.2);
        let expected_over = axis_angle(-0.2, UP);
        assert!(length(sub(act(clamped_over, SIDE), act(expected_over, SIDE))) < 1e-5);
    }

    #[test]
    fn affine_columns_and_singular_inverse() {
        let m = compose([1.0, -2.0, 3.0], IDENTITY, [0.25, 4.0, 2.0]);
        assert_eq!(translation(m), [1.0, -2.0, 3.0]);
        assert_eq!(direction(m, [2.0, 3.0, 1.0]), [0.5, 12.0, 2.0]);
        assert_eq!(point(m, [2.0, 3.0, 1.0]), [1.5, 10.0, 5.0]);
        assert_eq!(
            inverse(m).map(|inv| multiply(inv, m)),
            Some(IDENTITY_MATRIX)
        );
        let singular = compose([1.0; 3], IDENTITY, [1.0, 0.0, 1.0]);
        assert_eq!(rotation(singular), IDENTITY);
        assert_eq!(inverse(singular), None);
    }

    #[test]
    fn slerp_from_identity_matches_general_slerp_bit_exact() {
        let quats = [
            IDENTITY,
            [0.0, 0.0, 0.0, -1.0],
            [-0.0, 0.0, -0.0, -0.0],
            [0.0, 0.6, 0.0, 0.8],
            [0.0, -0.6, 0.0, -0.8],
            [0.5, -0.5, 0.5, 0.5],
            [-0.5, 0.5, -0.5, -0.5],
            [0.123, -0.456, 0.789, 0.391],
            [-0.123, 0.456, -0.789, -0.391],
            [1e-5, -2e-5, 3e-5, 1.0],
            [f32::NAN, 0.0, 0.0, 1.0],
            [f32::INFINITY, 0.0, 0.0, 1.0],
        ];
        for q in quats {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let a = slerp(IDENTITY, q, t);
                let b = slerp_from_identity(q, t);
                for i in 0..4 {
                    if a[i].is_nan() {
                        assert!(b[i].is_nan());
                    } else {
                        assert_eq!(a[i].to_bits(), b[i].to_bits(), "q={q:?} t={t} i={i}");
                    }
                }
            }
        }
    }

    #[test]
    fn unit_quat_returns_identity_when_squared_length_is_zero() {
        let zero_cases = [
            [0.0, 0.0, 0.0, 0.0],
            [-0.0, 0.0, -0.0, -0.0],
            [1e-23, 0.0, 0.0, 0.0],
            [f32::from_bits(1), 0.0, 0.0, 0.0],
        ];
        for q in zero_cases {
            assert_eq!(unit_quat(q), IDENTITY, "q={q:?}");
        }
        let subnormal_len = unit_quat([1e-20, 0.0, 0.0, 0.0]);
        assert!(subnormal_len[0].is_finite() && (subnormal_len[0] - 1.0).abs() < 1e-4);
        assert_eq!(subnormal_len[1..], [0.0, 0.0, 0.0]);
        assert_eq!(slerp_from_identity([0.0, 0.0, 0.0, 0.0], 1.0), IDENTITY);
        assert_eq!(slerp(IDENTITY, [-0.0, 0.0, -0.0, -0.0], 1.0), IDENTITY);
        assert!(unit_quat([f32::NAN, 0.0, 0.0, 1.0]).iter().all(|v| v.is_nan()));
        let inf = unit_quat([f32::INFINITY, 0.0, 0.0, 1.0]);
        assert!(inf[0].is_nan() && inf[1..] == [0.0, 0.0, 0.0]);
        let scaled = unit_quat([0.0, 3.0, 0.0, 4.0]);
        assert!((scaled[1] - 0.6).abs() < 1e-6);
        assert!((scaled[3] - 0.8).abs() < 1e-6);
        assert_eq!(unit_quat([-0.0, -0.0, -0.0, -0.0]), IDENTITY);
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SwayState {
    pub x: f32,
    pub z: f32,
    pub vx: f32,
    pub vz: f32,
}

impl SwayState {
    pub fn step(self, target: [f32; 2], stiffness: f32, damping: f32, dt: f32) -> Self {
        let steps = (dt * 120.).ceil().clamp(1., 8.) as usize;
        let h = dt / steps as f32;
        let k = stiffness * stiffness;
        let drag = 2. * damping * stiffness;
        let mut tilt = [self.x, self.z];
        let mut velocity = [self.vx, self.vz];
        for _ in 0..steps {
            let acceleration = sub(scale(sub(target, tilt), k), scale(velocity, drag));
            velocity = add(velocity, scale(acceleration, h));
            tilt = add(tilt, scale(velocity, h));
        }
        let angle = (tilt[0] * tilt[0] + tilt[1] * tilt[1]).sqrt();
        if angle > 1.2 {
            tilt = scale(tilt, 1.2 / angle);
        }
        Self {
            x: tilt[0],
            z: tilt[1],
            vx: velocity[0],
            vz: velocity[1],
        }
    }

    pub fn matrix(x: f32, z: f32) -> Mat4 {
        let squared = x * x + z * z;
        let angle = squared.sqrt();
        if angle <= 1e-5 || !angle.is_finite() {
            return IDENTITY_MATRIX;
        }
        let axis = [z, 0., -x];
        let axis = if APPLE_SIMD {
            scale(axis, reciprocal_root(squared))
        } else {
            axis.map(|v| v / angle)
        };
        let squash = (angle * 0.15).min(0.2);
        let width = 1. + squash * 0.5;
        compose(
            [0.; 3],
            axis_angle(angle, axis),
            [width, 1. - squash, width],
        )
    }
}

#[test]
fn sway_substeps_and_squash_preserve_the_root() {
    let start = SwayState::default();
    assert_eq!(SwayState::matrix(0., 0.), IDENTITY_MATRIX);
    let tick = |s: SwayState, dt| s.step([0.25, -0.5], 6., 0.6, dt);
    let a = tick(start, 1. / 60.);
    let b = tick(tick(start, 1. / 120.), 1. / 120.);
    assert_eq!([a.x, a.z, a.vx, a.vz], [b.x, b.z, b.vx, b.vz]);
    let clamped = start.step([1000., 0.], 20., 1., 1. / 60.);
    assert!((clamped.x - 1.2).abs() < 1e-6);
    let matrix = SwayState::matrix(clamped.x, clamped.z);
    assert_eq!(matrix[3], [0., 0., 0., 1.]);
    assert!(matrix[1][0] > 0.);
}
