#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
use super::apple_math::inverse;
use super::*;
use loom_raster_3d::ShadowProjection;

fn unit_f64(v: V) -> Option<V> {
    let [x, y, z] = v.map(f64::from);
    let l = (x * x + y * y + z * z).sqrt();
    (l > 0. && l.is_finite()).then(|| [(x / l) as f32, (y / l) as f32, (z / l) as f32])
}

#[inline(always)]
pub fn look_at(eye: V, target: V, up: V) -> Matrix {
    let delta: [f64; 3] = std::array::from_fn(|i| f64::from(target[i]) - f64::from(eye[i]));
    let l = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    let f = if l > 1e-6 && l.is_finite() {
        delta.map(|x| (x / l) as f32)
    } else {
        [0., 0., -1.]
    };
    let u = match unit_f64(up) {
        Some(unit_up) if dot(f, unit_up).abs() <= 0.999 => unit_up,
        _ if f[1].abs() <= 0.999 => [0., 1., 0.],
        _ => [0., 0., -1.],
    };
    let s = unit_f64(cross(f, u)).unwrap_or([1., 0., 0.]);
    let t = cross(s, f);
    [
        [s[0], t[0], -f[0], 0.],
        [s[1], t[1], -f[1], 0.],
        [s[2], t[2], -f[2], 0.],
        [-dot(s, eye), -dot(t, eye), dot(f, eye), 1.],
    ]
}
#[inline(always)]
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Matrix {
    let y = 1. / f64::from(fov_y * 0.5).tan() as f32;
    let z = far / (near - far);
    [
        [y / aspect, 0., 0., 0.],
        [0., y, 0., 0.],
        [0., 0., z, -1.],
        [0., 0., z * near, 0.],
    ]
}
#[inline(always)]
pub fn ortho(w: f32, h: f32, near: f32, far: f32) -> Matrix {
    let z = 1. / (near - far);
    [
        [1. / w, 0., 0., 0.],
        [0., 1. / h, 0., 0.],
        [0., 0., z, 0.],
        [0., 0., near * z, 1.],
    ]
}
#[inline(always)]
pub fn planes(m: Matrix) -> [V4; 6] {
    let row = |i| [m[0][i], m[1][i], m[2][i], m[3][i]];
    let (x, y, z, w) = (row(0), row(1), row(2), row(3));
    let normalize = |p: V4| {
        let [px, py, pz] = xyz(p).map(f64::from);
        let l = (px * px + py * py + pz * pz).sqrt();
        if l > 0. && l.is_finite() {
            [
                (px / l) as f32,
                (py / l) as f32,
                (pz / l) as f32,
                (f64::from(p[3]) / l) as f32,
            ]
        } else {
            p
        }
    };
    [
        normalize(add(w, x)), normalize(sub(w, x)),
        normalize(add(w, y)), normalize(sub(w, y)),
        normalize(z), normalize(sub(w, z)),
    ]
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: V,
    pub target: V,
    pub up: V,
    pub ortho_size: Option<f32>,
    pub shift: [f32; 2],
    pub fov: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0., 6., 10.],
            target: [0.; 3],
            up: [0., 1., 0.],
            ortho_size: None,
            shift: [0.; 2],
            fov: 50.,
        }
    }
}
impl Camera {
    #[inline(always)]
    pub fn lens(self, distance: f32, aspect: f32) -> Matrix {
        let mut m = if let Some(size) = self.ortho_size {
            let h = size.max(0.01) / 2.;
            ortho(h * aspect, h, 0.1, distance * 4. + 100.)
        } else {
            let near = (distance * 0.02).max(0.05);
            let far = distance * 6. + 120.;
            perspective(self.fov.clamp(1., 170.) * PI / 180., aspect, near, far)
        };
        if self.shift != [0.; 2] {
            for col in &mut m {
                for (i, s) in self.shift.into_iter().enumerate() {
                    col[i] += s.clamp(-4., 4.) * col[3]
                }
            }
        }
        m
    }
    #[inline(always)]
    pub fn project(self, [w, h]: [f32; 2]) -> Projection {
        let turn = look_at(self.position, self.target, self.up);
        let distance = length(sub(self.position, self.target)).max(0.1);
        let matrix = multiply(self.lens(distance, w.max(1.) / h.max(1.)), turn);
        Projection {
            matrix,
            planes: planes(matrix),
            right: std::array::from_fn(|i| turn[i][0]),
            up: std::array::from_fn(|i| turn[i][1]),
            distance,
            ortho: self.ortho_size.is_some(),
        }
    }
}
#[derive(Clone, Copy)]
pub struct Projection {
    pub matrix: Matrix,
    pub planes: [V4; 6],
    pub right: V,
    pub up: V,
    pub distance: f32,
    pub ortho: bool,
}
#[inline(always)]
fn line(inv: Matrix, x: f32, y: f32, epsilon: f32) -> Option<(V, V, f32)> {
    let near = transform(inv, [x, y, 0., 1.]);
    let far = transform(inv, [x, y, 1., 1.]);
    if !(near[3].abs() > epsilon && far[3].abs() > epsilon) {
        return None;
    }
    let divide = |[x, y, z, w]: V4| [x / w, y / w, z / w];
    let a = divide(near);
    let b = divide(far);
    let [dx, dy, dz] = std::array::from_fn(|i| f64::from(b[i]) - f64::from(a[i]));
    let l = (dx * dx + dy * dy + dz * dz).sqrt();
    (l > 0. && l.is_finite())
        .then(|| (a, [(dx / l) as f32, (dy / l) as f32, (dz / l) as f32], l as f32))
}
impl Projection {
    pub fn ray(&self, [x, y]: [f64; 2], [w, h]: [f64; 2]) -> Option<(V, V)> {
        if !(w > 0. && h > 0.) {
            return None;
        }
        let (o, d, _) = line(
            inverse(self.matrix)?,
            (x / w) as f32 * 2. - 1.,
            1. - (y / h) as f32 * 2.,
            0.,
        )?;
        Some((o, d))
    }
    pub fn shadow(&self, direction: V, fog_far: Option<f32>) -> ShadowProjection {
        let fallback = ShadowProjection {
            matrix: IDENTITY,
            texel: 0.,
            bias: 0.0015,
        };
        let Some(inv) = inverse(self.matrix) else {
            return fallback;
        };
        let reach = fog_far
            .unwrap_or(if self.ortho {
                self.distance * 4. + 100.
            } else {
                self.distance * 3. + 20.
            })
            .min(self.distance * 3. + 40.);
        let mut view = look_at(direction.map(|x| -x), [0.; 3], [0., 1., 0.]);
        let mut lo = [f32::MAX; 3];
        let mut hi = [-f32::MAX; 3];
        for (x, y) in [
            (-1., -1.),
            (1., -1.),
            (-1., 1.),
            (1., 1.),
            (0., 0.),
            (0., -1.),
            (0., 1.),
        ] {
            let Some((o, d, span)) = line(inv, x, y, 1e-9) else {
                continue;
            };
            if span <= 1e-6 {
                continue;
            }
            let mut t = reach.min(span);
            if d[1] < -1e-4 && o[1] > 0. {
                t = t.min(-o[1] / d[1])
            }
            for lift in [-0.5, 4.] {
                let p = transform(
                    view,
                    point(add(add(o, scale(d, t.max(0.))), [0., lift, 0.])),
                );
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i])
                }
            }
        }
        if lo[0] > hi[0] || lo[1] > hi[1] {
            return fallback;
        }
        let raw = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5 + 1.;
        let extent = 1.15f32
            .powf((raw.max(1.).ln() / 1.15f32.ln()).ceil())
            .min(4096.);
        let texel = extent * 2. / 1024.;
        for i in 0..2 {
            view[3][i] -= ((lo[i] + hi[i]) / 2. / texel).round() * texel
        }
        let near = -(hi[2] + 80.);
        let far = -(lo[2] - 2.);
        ShadowProjection {
            matrix: multiply(ortho(extent, extent, near, far), view),
            texel,
            bias: texel * 0.6 / (far - near).max(1.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_looking_along_its_z_up_axis_can_still_pick_the_target() {
        for z in [-5., 5.] {
            let view = Camera {
                position: [0., 0., z],
                up: [0., 0., 1.],
                ..Camera::default()
            }
            .project([800., 600.]);
            let (_, direction) = view.ray([400., 300.], [800., 600.]).unwrap();
            assert!(direction[2] * z.signum() < -0.999);
        }
    }

    #[test]
    fn the_planes_of_a_view_bound_what_it_shows() {
        let unit =
            std::array::from_fn(|column| std::array::from_fn(|row| f32::from(column == row)));
        let from = |distance| look_at([0., 0., distance], [0.; 3], [0., 1., 0.]);
        let (sin, cos) = 0.5f32.sin_cos();
        let sides =
            |x: f32, z: f32, w: f32| [[x, 0., z, w], [-x, 0., z, w], [0., x, z, w], [0., -x, z, w]];
        for (matrix, around, ends) in [
            (
                unit,
                sides(1., 0., 1.),
                [[0., 0., 1., 0.], [0., 0., -1., 1.]],
            ),
            (
                multiply(perspective(1., 1., 0.1, 50.), from(10.)),
                sides(cos, -sin, sin * 10.),
                [[0., 0., -1., 9.9], [0., 0., 1., 40.]],
            ),
            (
                multiply(ortho(3., 3., 0.1, 20.), from(5.)),
                sides(1., 0., 3.),
                [[0., 0., -1., 4.9], [0., 0., 1., 15.]],
            ),
        ] {
            for (found, expected) in planes(matrix).iter().zip(around.iter().chain(&ends)) {
                for (a, b) in found.iter().zip(expected) {
                    assert!((a - b).abs() < 2e-3, "{found:?} is not {expected:?}");
                }
            }
        }
    }

    #[test]
    fn look_at_handles_extreme_and_unnormalized_inputs() {
        let assert_orthonormal = |m: Matrix, label: &str| {
            let s = [m[0][0], m[1][0], m[2][0]];
            let t = [m[0][1], m[1][1], m[2][1]];
            let f = [-m[0][2], -m[1][2], -m[2][2]];
            for v in [s, t, f] {
                assert!(v.into_iter().all(f32::is_finite), "{label}: non-finite {m:?}");
                assert!((length(v) - 1.).abs() < 1e-5, "{label}: non-unit {v:?}");
            }
            assert!(dot(s, t).abs() < 1e-5, "{label}: s·t {}", dot(s, t));
            assert!(dot(s, f).abs() < 1e-5, "{label}: s·f {}", dot(s, f));
            assert!(dot(t, f).abs() < 1e-5, "{label}: t·f {}", dot(t, f));
            assert!(dot(cross(s, t), f) < -0.999, "{label}: handedness");
        };
        assert_orthonormal(look_at([0., 0., 1e20], [0.; 3], [0., 1., 0.]), "far eye");
        assert_orthonormal(
            look_at([0., 0., -2e38], [0., 0., 2e38], [0., 1., 0.]),
            "overflowing delta",
        );
        assert_orthonormal(
            look_at([0., 0., 5.], [0.; 3], [0., 0., 0.5]),
            "short parallel up",
        );
        assert_orthonormal(look_at([0., 0., 5.], [0.; 3], [0., 1e20, 0.]), "huge up");
        assert_orthonormal(
            look_at([0., 0., 5.], [0.; 3], [0., 1e-20, 0.]),
            "tiny up",
        );
        assert_orthonormal(
            look_at([0., 0., 5.], [0.; 3], [0., f32::from_bits(1), 0.]),
            "subnormal up",
        );
        assert_orthonormal(look_at([5., 0., 0.], [0.; 3], [0.; 3]), "zero up");
        assert_orthonormal(
            look_at([5., 0., 0.], [0.; 3], [f32::NAN, 1., 0.]),
            "nan up",
        );
        assert_orthonormal(
            look_at([5., 0., 0.], [0.; 3], [0., f32::INFINITY, 0.]),
            "inf up",
        );
        let parallel = look_at([0., 0., 5.], [0.; 3], [0., 0., 2.]);
        assert_orthonormal(parallel, "long parallel up");
        let zero_up_x = look_at([5., 0., 0.], [0.; 3], [0.; 3]);
        assert!((zero_up_x[1][1] - 1.).abs() < 1e-5, "{zero_up_x:?}");
    }

    #[test]
    fn planes_and_line_handle_overflow_and_subnormal_vectors() {
        for mag in [1e20f32, f32::MAX, 1e-20, f32::from_bits(1)] {
            let m = [
                [mag, 0., 0., 0.],
                [0., mag, 0., 0.],
                [0., 0., mag, 0.],
                [0., 0., 0., mag],
            ];
            for p in planes(m) {
                let n = xyz(p);
                let l = (f64::from(n[0]).powi(2) + f64::from(n[1]).powi(2) + f64::from(n[2]).powi(2)).sqrt();
                assert!((l - 1.).abs() < 1e-5, "mag={mag:e}: {p:?}");
                assert!((p[3].abs() - 1.).abs() < 1e-5 || p[3] == 0., "mag={mag:e}: {p:?}");
            }
        }
        for mag in [1e20f32, 1e-20, f32::from_bits(1)] {
            let inv = [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., mag, 0.],
                [0., 0., 0., 1.],
            ];
            let (origin, direction, span) = line(inv, 0., 0., 0.).expect("valid ray");
            assert_eq!(origin, [0.; 3]);
            assert_eq!(direction, [0., 0., 1.]);
            assert!((span - mag).abs() <= mag * 1e-5);
        }
    }
}
