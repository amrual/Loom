use crate::math::{Transform, V3, inv_rotate};

pub use crate::shapes::Proxy;

pub const DEFAULT_MAX_DISTANCE_ITERATIONS: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SimplexVertex {
    pub w_a: V3,
    pub w_b: V3,
    pub w: V3,
    pub a: f32,
    pub i_a: i32,
    pub i_b: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DistanceOutput {
    pub point_a: V3,
    pub point_b: V3,
    pub normal: V3,
    pub distance: f32,
    pub overlap: bool,
    pub iterations: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SimplexSupports {
    pub a: [i32; 4],
    pub b: [i32; 4],
}

impl SimplexSupports {
    #[inline(always)]
    pub fn contains(self, i_a: usize, i_b: usize) -> bool {
        let ia = i_a as i32;
        let ib = i_b as i32;
        (self.a[0] == ia && self.b[0] == ib)
            || (self.a[1] == ia && self.b[1] == ib)
            || (self.a[2] == ia && self.b[2] == ib)
            || (self.a[3] == ia && self.b[3] == ib)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Simplex {
    pub v0: SimplexVertex,
    pub v1: SimplexVertex,
    pub v2: SimplexVertex,
    pub v3: SimplexVertex,
    pub count: usize,
}

impl Default for Simplex {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl Simplex {
    #[inline(always)]
    pub const fn new() -> Self {
        let zero = SimplexVertex {
            w_a: V3::ZERO,
            w_b: V3::ZERO,
            w: V3::ZERO,
            a: 0.0,
            i_a: 0,
            i_b: 0,
        };
        let mut v0 = zero;
        v0.a = 1.0;
        Self {
            v0,
            v1: zero,
            v2: zero,
            v3: zero,
            count: 0,
        }
    }

    #[inline(always)]
    pub fn get(&self, i: usize) -> SimplexVertex {
        match i {
            0 => self.v0,
            1 => self.v1,
            2 => self.v2,
            _ => self.v3,
        }
    }

    #[inline(always)]
    pub fn set(&mut self, i: usize, v: SimplexVertex) {
        match i {
            0 => self.v0 = v,
            1 => self.v1 = v,
            2 => self.v2 = v,
            _ => self.v3 = v,
        }
    }

    #[inline(always)]
    pub fn supports(&self) -> SimplexSupports {
        SimplexSupports {
            a: [
                self.v0.i_a,
                if self.count > 1 { self.v1.i_a } else { -1 },
                if self.count > 2 { self.v2.i_a } else { -1 },
                if self.count > 3 { self.v3.i_a } else { -1 },
            ],
            b: [self.v0.i_b, self.v1.i_b, self.v2.i_b, self.v3.i_b],
        }
    }

    #[inline(always)]
    pub fn closest(&self) -> V3 {
        let mut p = self.v0.w * self.v0.a;
        if self.count > 1 {
            p += self.v1.w * self.v1.a;
        }
        if self.count > 2 {
            p += self.v2.w * self.v2.a;
        }
        if self.count > 3 {
            p += self.v3.w * self.v3.a;
        }
        p
    }

    #[inline(always)]
    pub fn witness(&self) -> (V3, V3) {
        let mut a = self.v0.w_a * self.v0.a;
        let mut b = self.v0.w_b * self.v0.a;
        if self.count > 1 {
            a += self.v1.w_a * self.v1.a;
            b += self.v1.w_b * self.v1.a;
        }
        if self.count > 2 {
            a += self.v2.w_a * self.v2.a;
            b += self.v2.w_b * self.v2.a;
        }
        if self.count > 3 {
            a += self.v3.w_a * self.v3.a;
            b += self.v3.w_b * self.v3.a;
        }
        (a, b)
    }

    pub fn solve2(&mut self) {
        let a = self.v0.w;
        let b = self.v1.w;
        let e = b - a;
        let t = -a.dot(e);
        if t <= 0.0 {
            self.v0.a = 1.0;
            self.count = 1;
            return;
        }
        let ee = e.dot(e);
        if t >= ee {
            self.v0 = self.v1;
            self.v0.a = 1.0;
            self.count = 1;
            return;
        }
        let s = t / ee;
        self.v0.a = 1.0 - s;
        self.v1.a = s;
    }

    pub fn solve3(&mut self) {
        let a = self.v0.w.to_d3();
        let b = self.v1.w.to_d3();
        let c = self.v2.w.to_d3();
        let ab = b - a;
        let ac = c - a;
        let ap = -a;
        let d1 = ab.dot(ap);
        let d2 = ac.dot(ap);
        if d1 <= 0.0 && d2 <= 0.0 {
            self.v0.a = 1.0;
            self.count = 1;
            return;
        }
        let bp = -b;
        let d3 = ab.dot(bp);
        let d4 = ac.dot(bp);
        if d3 >= 0.0 && d4 <= d3 {
            self.v0 = self.v1;
            self.v0.a = 1.0;
            self.count = 1;
            return;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 && d1 - d3 > 0.0 {
            let s = d1 / (d1 - d3);
            self.v0.a = (1.0 - s) as f32;
            self.v1.a = s as f32;
            self.count = 2;
            return;
        }
        let cp = -c;
        let d5 = ab.dot(cp);
        let d6 = ac.dot(cp);
        if d6 >= 0.0 && d5 <= d6 {
            self.v0 = self.v2;
            self.v0.a = 1.0;
            self.count = 1;
            return;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 && d2 - d6 > 0.0 {
            let s = d2 / (d2 - d6);
            self.v1 = self.v2;
            self.v0.a = (1.0 - s) as f32;
            self.v1.a = s as f32;
            self.count = 2;
            return;
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 && (d4 - d3) + (d5 - d6) > 0.0 {
            let s = (d4 - d3) / ((d4 - d3) + (d5 - d6));
            self.v0 = self.v1;
            self.v1 = self.v2;
            self.v0.a = (1.0 - s) as f32;
            self.v1.a = s as f32;
            self.count = 2;
            return;
        }
        let denom = 1.0 / (va + vb + vc);
        let s = vb * denom;
        let t = vc * denom;
        self.v0.a = (1.0 - s - t) as f32;
        self.v1.a = s as f32;
        self.v2.a = t as f32;
    }

    pub fn solve4(&mut self) -> bool {
        let a = self.v0.w;
        let b = self.v1.w;
        let c = self.v2.w;
        let d = self.v3.w;
        let outside = |p: V3, q: V3, r: V3, s: V3| -> bool {
            let n = (q - p).cross(r - p);
            let sp = (-p).dot(n);
            let sd = (s - p).dot(n);
            sp * sd < 0.0
        };
        let volume = (d - a).dot((b - a).cross(c - a));
        let scale = (b - a)
            .len_sq()
            .max((c - a).len_sq().max((d - a).len_sq()));
        let flat = volume * volume <= 1e-10 * scale * scale * scale;
        let o_abc = flat || outside(a, b, c, d);
        let o_acd = flat || outside(a, c, d, b);
        let o_adb = flat || outside(a, d, b, c);
        let o_bdc = flat || outside(b, d, c, a);
        if !o_abc && !o_acd && !o_adb && !o_bdc {
            return true;
        }
        let mut best = Simplex::new();
        let mut best_dist = f32::INFINITY;
        let me = *self;
        let mut try_face = |i: usize, j: usize, k: usize| {
            let mut s = Simplex::new();
            s.v0 = me.get(i);
            s.v1 = me.get(j);
            s.v2 = me.get(k);
            s.count = 3;
            s.solve3();
            let p = s.closest();
            let dd = p.dot(p);
            if dd < best_dist {
                best_dist = dd;
                best = s;
            }
        };
        if o_abc {
            try_face(0, 1, 2);
        }
        if o_acd {
            try_face(0, 2, 3);
        }
        if o_adb {
            try_face(0, 3, 1);
        }
        if o_bdc {
            try_face(1, 3, 2);
        }
        *self = best;
        false
    }
}

pub fn p3_distance(
    a: &Proxy<'_>,
    b: &Proxy<'_>,
    xf_b: Transform,
    max_iterations: usize,
) -> DistanceOutput {
    let mut s = Simplex::new();
    let av0 = a.vertex(0);
    let bv0 = xf_b.apply(b.vertex(0));
    s.v0 = SimplexVertex {
        w_a: av0,
        w_b: bv0,
        w: bv0 - av0,
        a: 1.0,
        i_a: 0,
        i_b: 0,
    };
    s.count = 1;
    let mut iter = 0usize;
    let mut overlap = false;
    while iter < max_iterations {
        let supports = s.supports();
        match s.count {
            2 => s.solve2(),
            3 => s.solve3(),
            4 => overlap = s.solve4(),
            _ => {}
        }
        if overlap {
            break;
        }
        let v = s.closest();
        let vv = v.dot(v);
        if vv < 1e-12 {
            overlap = true;
            break;
        }
        let d = -v;
        let i_a = a.support(-d);
        let w_a = a.vertex(i_a);
        let i_b = b.support(inv_rotate(xf_b.q, d));
        let w_b = xf_b.apply(b.vertex(i_b));
        iter += 1;
        if supports.contains(i_a, i_b) {
            break;
        }
        let w = w_b - w_a;
        if vv - v.dot(w) <= 1e-6 * vv {
            break;
        }
        let next_idx = s.count;
        s.set(
            next_idx,
            SimplexVertex {
                w_a,
                w_b,
                w,
                a: 0.0,
                i_a: i_a as i32,
                i_b: i_b as i32,
            },
        );
        s.count += 1;
    }
    let (mut p_a, mut p_b) = s.witness();
    if overlap {
        return DistanceOutput {
            point_a: p_a,
            point_b: p_b,
            normal: V3::new(0.0, 1.0, 0.0),
            distance: -(a.radius + b.radius),
            overlap: true,
            iterations: iter,
        };
    }
    let delta = p_b - p_a;
    let dist = delta.len();
    let n = if dist > 1e-9 {
        delta / dist
    } else {
        V3::new(0.0, 1.0, 0.0)
    };
    p_a += n * a.radius;
    p_b -= n * b.radius;
    DistanceOutput {
        point_a: p_a,
        point_b: p_b,
        normal: n,
        distance: dist - a.radius - b.radius,
        overlap: false,
        iterations: iter,
    }
}

#[inline(always)]
pub fn p3_distance_default(a: &Proxy<'_>, b: &Proxy<'_>, xf_b: Transform) -> DistanceOutput {
    p3_distance(a, b, xf_b, DEFAULT_MAX_DISTANCE_ITERATIONS)
}

#[inline(always)]
pub fn closest_segment_segment(p1: V3, q1: V3, p2: V3, q2: V3) -> (f32, f32) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    if a <= 1e-12 && e <= 1e-12 {
        return (0.0, 0.0);
    }
    if a <= 1e-12 {
        return (0.0, (f / e).clamp(0.0, 1.0));
    }
    let c = d1.dot(r);
    if e <= 1e-12 {
        return ((-c / a).clamp(0.0, 1.0), 0.0);
    }
    let b = d1.dot(d2);
    let denom = a * e - b * b;
    let mut s = if denom > 1e-12 {
        ((b * f - c * e) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + f) / e;
    if t < 0.0 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else if t > 1.0 {
        t = 1.0;
        s = ((b - c) / a).clamp(0.0, 1.0);
    }
    (s, t)
}

#[inline(always)]
pub fn closest_on_segment(p: V3, a: V3, b: V3) -> V3 {
    let e = b - a;
    let ee = e.dot(e);
    if ee < 1e-12 {
        return a;
    }
    a + e * ((p - a).dot(e) / ee).clamp(0.0, 1.0)
}
