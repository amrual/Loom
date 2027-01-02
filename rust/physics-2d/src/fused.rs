use std::arch::x86_64::*;

use crate::body_steps::{BodyStage, Speeds, clamp_linear_lane};
use crate::contact_softness::ContactSoftness;
use crate::joint_rows::{JointStage, RevoluteRow};
use crate::lanes::{F4, I4, LANES};
use crate::physics_world::body_flags::DYNAMIC;
use crate::shared_state::SharedState;
use crate::solver::{Bounce, Bundle, PointW, Restitution, Rolling, Solve};
use crate::wide_vector::V2W;

type V = __m256;
type Bundles<'a> = [&'a mut Bundle; 2];
type Points<'a, const P: usize> = [&'a mut [PointW; P]; 2];

#[target_feature(enable = "avx2,fma")]
#[inline]
fn splat(x: f32) -> V {
    _mm256_set1_ps(x)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn mad(a: V, b: V, c: V) -> V {
    _mm256_fmadd_ps(a, b, c)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn nmad(a: V, b: V, c: V) -> V {
    _mm256_fnmadd_ps(a, b, c)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn mul(a: V, b: V) -> V {
    _mm256_mul_ps(a, b)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn add(a: V, b: V) -> V {
    _mm256_add_ps(a, b)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn sub(a: V, b: V) -> V {
    _mm256_sub_ps(a, b)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn neg(a: V) -> V {
    _mm256_sub_ps(_mm256_setzero_ps(), a)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn most(a: V, b: V) -> V {
    _mm256_blendv_ps(a, b, _mm256_cmp_ps::<_CMP_GE_OQ>(b, a))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn least(a: V, b: V) -> V {
    _mm256_blendv_ps(a, b, _mm256_cmp_ps::<_CMP_LT_OQ>(b, a))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn step(edge: V, x: V) -> V {
    _mm256_andnot_ps(_mm256_cmp_ps::<_CMP_LT_OQ>(x, edge), _mm256_set1_ps(1.0))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn both(low: F4, high: F4) -> V {
    let four = |F4([a, b, c, d]): F4| _mm_setr_ps(a, b, c, d);
    _mm256_set_m128(four(high), four(low))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn halves(v: V) -> [F4; 2] {
    let four = |v: __m128| {
        F4([
            _mm_cvtss_f32(v),
            _mm_cvtss_f32(_mm_movehdup_ps(v)),
            _mm_cvtss_f32(_mm_movehl_ps(v, v)),
            _mm_cvtss_f32(_mm_shuffle_ps::<3>(v, v)),
        ])
    };
    [four(_mm256_castps256_ps128(v)), four(_mm256_extractf128_ps::<1>(v))]
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn wide<R>(rows: &[&mut R; 2], field: impl Fn(&R) -> F4) -> V {
    both(field(rows[0]), field(rows[1]))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn put<R>(rows: &mut [&mut R; 2], v: V, field: impl Fn(&mut R) -> &mut F4) {
    let [low, high] = halves(v);
    let [first, second] = rows;
    *field(first) = low;
    *field(second) = high;
}

static NOBODY: SharedState = SharedState::new();

macro_rules! held {
    ($states:expr, $ids:expr) => {{
        let ([I4([a, b, c, d]), I4([e, f, g, h])], states) = ($ids, $states);
        [a, b, c, d, e, f, g, h].map(|i| states.get(i as usize).unwrap_or(&NOBODY))
    }};
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn words(v: __m128) -> [u64; 2] {
    let v = _mm_castps_pd(v);
    [_mm_cvtsd_f64(v).to_bits(), _mm_cvtsd_f64(_mm_unpackhi_pd(v, v)).to_bits()]
}

macro_rules! gather {
    ($word:literal, $held:expr) => {{
        let [a, b, c, d, e, f, g, h] = $held;
        let four = |a: &SharedState, b: &SharedState, c: &SharedState, d: &SharedState| {
            let word = |state: &SharedState| f64::from_bits(state.word::<$word>());
            _mm256_castpd_ps(_mm256_setr_pd(word(a), word(b), word(c), word(d)))
        };
        let (first, last) = (four(a, b, e, f), four(c, d, g, h));
        (_mm256_shuffle_ps::<0x88>(first, last), _mm256_shuffle_ps::<0xdd>(first, last))
    }};
}

macro_rules! scatter {
    ($motion:expr, $held:expr, $writes:expr) => {
        scatter!($motion, $held, $writes, set_velocity_words)
    };
    ($motion:expr, $held:expr, $writes:expr, $set:ident) => {{
        let (motion, held, writes): (Motion, _, u8) = ($motion, $held, $writes);
        let [a, b, c, d, e, f, g, h]: [&SharedState; 8] = held;
        let two = |bits: u8, places: __m128, turns: __m128, first: &SharedState, second: &SharedState| {
            let ([place, place2], [turn, turn2]) = (words(places), words(turns));
            if writes & bits & 0x55 != 0 {
                first.$set([place, turn]);
            }
            if writes & bits & 0xaa != 0 {
                second.$set([place2, turn2]);
            }
        };
        let (places, turns) = (_mm256_unpacklo_ps(motion.x, motion.y), _mm256_unpacklo_ps(motion.w, motion.flags));
        two(0x03, _mm256_castps256_ps128(places), _mm256_castps256_ps128(turns), a, b);
        two(0x30, _mm256_extractf128_ps::<1>(places), _mm256_extractf128_ps::<1>(turns), e, f);
        let (places, turns) = (_mm256_unpackhi_ps(motion.x, motion.y), _mm256_unpackhi_ps(motion.w, motion.flags));
        two(0x0c, _mm256_castps256_ps128(places), _mm256_castps256_ps128(turns), c, d);
        two(0xc0, _mm256_extractf128_ps::<1>(places), _mm256_extractf128_ps::<1>(turns), g, h);
    }};
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn four(F4([a, b, c, d]): F4) -> __m128 {
    _mm_setr_ps(a, b, c, d)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn lanes(v: __m128) -> F4 {
    F4([
        _mm_cvtss_f32(v),
        _mm_cvtss_f32(_mm_movehdup_ps(v)),
        _mm_cvtss_f32(_mm_movehl_ps(v, v)),
        _mm_cvtss_f32(_mm_shuffle_ps::<3>(v, v)),
    ])
}

#[target_feature(enable = "avx2,fma")]
#[inline]
pub fn columns([a, b, c, d]: [[u64; 2]; LANES]) -> [F4; LANES] {
    let row = |row: [u64; 2]| {
        let [low, high] = row.map(f64::from_bits);
        _mm_castpd_ps(_mm_setr_pd(low, high))
    };
    let (a, b, c, d) = (row(a), row(b), row(c), row(d));
    let (xy, xy2) = (_mm_unpacklo_ps(a, b), _mm_unpacklo_ps(c, d));
    let (zw, zw2) = (_mm_unpackhi_ps(a, b), _mm_unpackhi_ps(c, d));
    [
        lanes(_mm_movelh_ps(xy, xy2)),
        lanes(_mm_movehl_ps(xy2, xy)),
        lanes(_mm_movelh_ps(zw, zw2)),
        lanes(_mm_movehl_ps(zw2, zw)),
    ]
}

#[target_feature(enable = "avx2,fma")]
#[inline]
pub fn rows([x, y, w, flags]: [F4; LANES]) -> [[u64; 2]; LANES] {
    let (x, y, w, flags) = (four(x), four(y), four(w), four(flags));
    let ([a, b], [c, d]) = (words(_mm_unpacklo_ps(x, y)), words(_mm_unpackhi_ps(x, y)));
    let ([e, f], [g, h]) = (words(_mm_unpacklo_ps(w, flags)), words(_mm_unpackhi_ps(w, flags)));
    [[a, e], [b, f], [c, g], [d, h]]
}

macro_rules! motion {
    ($held:expr) => {{
        let ((x, y), (w, flags)) = (gather!(0, $held), gather!(4, $held));
        Motion { x, y, w, flags }
    }};
}

#[derive(Clone, Copy)]
struct Motion {
    x: V,
    y: V,
    w: V,
    flags: V,
}

#[derive(Clone, Copy)]
struct Arms {
    ax: V,
    ay: V,
    bx: V,
    by: V,
}

struct Pair {
    a: Motion,
    b: Motion,
    m_a: V,
    i_a: V,
    m_b: V,
    i_b: V,
    nx: V,
    ny: V,
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn arms<const P: usize>(p: &Points<P>, j: usize) -> Arms {
    Arms { ax: wide(p, |p| p[j].ax), ay: wide(p, |p| p[j].ay), bx: wide(p, |p| p[j].bx), by: wide(p, |p| p[j].by) }
}

impl Pair {
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn new(a: Motion, b: Motion, c: &Bundles) -> Self {
        Self {
            a,
            b,
            m_a: wide(c, |c| c.masses.m_a),
            i_a: wide(c, |c| c.masses.i_a),
            m_b: wide(c, |c| c.masses.m_b),
            i_b: wide(c, |c| c.masses.i_b),
            nx: wide(c, |c| c.nx),
            ny: wide(c, |c| c.ny),
        }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn speed(&self, r: &Arms) -> (V, V) {
        let (a, b) = (&self.a, &self.b);
        (sub(nmad(b.w, r.by, b.x), nmad(a.w, r.ay, a.x)), sub(mad(b.w, r.bx, b.y), mad(a.w, r.ax, a.y)))
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn push(&mut self, r: &Arms, px: V, py: V) {
        let (a, b) = (&mut self.a, &mut self.b);
        a.x = nmad(self.m_a, px, a.x);
        a.y = nmad(self.m_a, py, a.y);
        a.w = nmad(self.i_a, nmad(r.ay, px, mul(r.ax, py)), a.w);
        b.x = mad(self.m_b, px, b.x);
        b.y = mad(self.m_b, py, b.y);
        b.w = mad(self.i_b, nmad(r.by, px, mul(r.bx, py)), b.w);
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn push_normal<const P: usize>(&mut self, points: &mut Points<P>, j: usize, r: &Arms, old: V, next: V) {
        let applied = sub(next, old);
        put(points, next, |p| &mut p[j].n_imp);
        let max_n = _mm256_max_ps(applied, wide(points, |p| p[j].max_n));
        put(points, max_n, |p| &mut p[j].max_n);
        self.push(r, mul(applied, self.nx), mul(applied, self.ny));
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn turn(&mut self, c: &Bundles, impulse: V) {
        let rolls = c.each_ref().map(|c| if c.rolls { -1 } else { 0 });
        let rolls = _mm256_castsi256_ps(_mm256_set_m128i(_mm_set1_epi32(rolls[1]), _mm_set1_epi32(rolls[0])));
        self.a.w = _mm256_blendv_ps(self.a.w, nmad(self.i_a, impulse, self.a.w), rolls);
        self.b.w = _mm256_blendv_ps(self.b.w, mad(self.i_b, impulse, self.b.w), rolls);
    }
}

#[target_feature(enable = "avx2,fma")]
pub fn warm_start<const P: usize>(
    states: &[SharedState],
    c: Bundles,
    points: Points<P>,
    rolling: Option<[&mut Rolling; 2]>,
) {
    let (ha, hb) = (held!(states, [c[0].a, c[1].a]), held!(states, [c[0].b, c[1].b]));
    let mut pair = Pair::new(motion!(ha), motion!(hb), &c);
    for j in 0..P {
        let (n_imp, t_imp) = (wide(&points, |p| p[j].n_imp), wide(&points, |p| p[j].t_imp));
        let px = mad(n_imp, pair.nx, mul(t_imp, pair.ny));
        let py = nmad(t_imp, pair.nx, mul(n_imp, pair.ny));
        pair.push(&arms(&points, j), px, py);
    }
    if let Some(rolling) = rolling {
        pair.turn(&c, wide(&rolling, |row| row.impulse));
    }
    scatter!(pair.a, ha, c[0].write_a | c[1].write_a << 4);
    scatter!(pair.b, hb, c[0].write_b | c[1].write_b << 4);
}

#[target_feature(enable = "avx2,fma")]
pub fn solve<const P: usize>(
    solve: &Solve,
    states: &[SharedState],
    c: Bundles,
    mut points: Points<P>,
    rolling: Option<[&mut Rolling; 2]>,
) {
    let (zero, one) = (splat(0.0), splat(1.0));
    let (neg_max_bias, inv_h) = (splat(-solve.max_bias), splat(solve.inv_h));
    let (ha, hb) = (held!(states, [c[0].a, c[1].a]), held!(states, [c[0].b, c[1].b]));
    let mut pair = Pair::new(motion!(ha), motion!(hb), &c);
    let ((apx, apy), (_, das)) = (gather!(2, ha), gather!(3, ha));
    let ((bpx, bpy), (_, dbs)) = (gather!(2, hb), gather!(3, hb));
    let (dpx, dpy, nx, ny) = (sub(bpx, apx), sub(bpy, apy), pair.nx, pair.ny);
    let soft = [solve.soft_row(c[0]), solve.soft_row(c[1])];
    let bias_rate = both(soft[0].bias_rate, soft[1].bias_rate);
    let mass_scale = both(soft[0].mass_scale, soft[1].mass_scale);
    let impulse_scale = both(soft[0].impulse_scale, soft[1].impulse_scale);
    let mut total = zero;
    let mut normal = [zero; P];
    for j in 0..P {
        let r = arms(&points, j);
        let ax = nmad(das, r.ay, r.ax);
        let ay = mad(das, r.ax, r.ay);
        let bx = nmad(dbs, r.by, r.bx);
        let by = mad(dbs, r.bx, r.by);
        let base = wide(&points, |p| p[j].base);
        let s = mad(sub(add(dpx, bx), ax), nx, mad(sub(add(dpy, by), ay), ny, base));
        let soft = step(s, zero);
        let hard = sub(one, soft);
        let bias = add(mul(soft, _mm256_max_ps(neg_max_bias, mul(bias_rate, s))), mul(hard, mul(s, inv_h)));
        let (dvx, dvy) = pair.speed(&r);
        let vn = mad(dvx, nx, mul(dvy, ny));
        let n_imp = wide(&points, |p| p[j].n_imp);
        let mass = mul(wide(&points, |p| p[j].n_mass), mad(soft, mass_scale, hard));
        let impulse = nmad(mass, add(vn, bias), neg(mul(mul(soft, impulse_scale), n_imp)));
        let next = _mm256_max_ps(zero, add(n_imp, impulse));
        total = add(total, next);
        normal[j] = next;
        pair.push_normal(&mut points, j, &r, n_imp, next);
    }
    let (tx, ty) = (ny, neg(nx));
    let friction = wide(&c, |c| c.friction);
    for j in 0..P {
        let r = arms(&points, j);
        let (dvx, dvy) = pair.speed(&r);
        let vt = mad(dvx, tx, mul(dvy, ty));
        let limit = mul(friction, normal[j]);
        let t_imp = wide(&points, |p| p[j].t_imp);
        let next = nmad(wide(&points, |p| p[j].t_mass), vt, t_imp);
        let next = least(most(next, neg(limit)), limit);
        put(&mut points, next, |p| &mut p[j].t_imp);
        let applied = sub(next, t_imp);
        pair.push(&r, mul(applied, tx), mul(applied, ty));
    }
    if let Some(mut rolling) = rolling {
        let limit = mul(wide(&rolling, |row| row.resistance), total);
        let old = wide(&rolling, |row| row.impulse);
        let turned = mul(neg(wide(&rolling, |row| row.mass)), sub(pair.b.w, pair.a.w));
        let next = least(most(add(old, turned), neg(limit)), limit);
        put(&mut rolling, next, |row| &mut row.impulse);
        pair.turn(&c, sub(next, old));
    }
    scatter!(pair.a, ha, c[0].write_a | c[1].write_a << 4);
    scatter!(pair.b, hb, c[0].write_b | c[1].write_b << 4);
}

#[target_feature(enable = "avx2,fma")]
pub fn restitution<const P: usize>(
    e: &Restitution,
    states: &[SharedState],
    c: Bundles,
    mut points: Points<P>,
    bounces: Option<[&mut Bounce; 2]>,
) {
    let Some(bounces) = bounces else { return };
    let (zero, one, neg_threshold) = (splat(0.0), splat(1.0), splat(-e.threshold));
    let (ha, hb) = (held!(states, [c[0].a, c[1].a]), held!(states, [c[0].b, c[1].b]));
    let mut pair = Pair::new(motion!(ha), motion!(hb), &c);
    let restitution = wide(&bounces, |row| row.restitution);
    let has_e = sub(one, step(restitution, zero));
    for j in 0..P {
        let r = arms(&points, j);
        let rel_v = wide(&bounces, |row| row.speed[j]);
        let pressed = sub(one, step(wide(&points, |p| p[j].max_n), zero));
        let active = mul(mul(has_e, step(rel_v, neg_threshold)), pressed);
        let (dvx, dvy) = pair.speed(&r);
        let vn = mad(dvx, pair.nx, mul(dvy, pair.ny));
        let n_imp = wide(&points, |p| p[j].n_imp);
        let impulse = mul(neg(wide(&points, |p| p[j].n_mass)), mad(restitution, rel_v, vn));
        let next = add(mul(active, _mm256_max_ps(zero, add(n_imp, impulse))), mul(sub(one, active), n_imp));
        pair.push_normal(&mut points, j, &r, n_imp, next);
    }
    scatter!(pair.a, ha, c[0].write_a | c[1].write_a << 4);
    scatter!(pair.b, hb, c[0].write_b | c[1].write_b << 4);
}

type Rows<'a> = &'a mut [RevoluteRow; 2];

#[derive(Clone, Copy)]
struct Two {
    x: V,
    y: V,
}

impl Two {
    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn of(rows: &[RevoluteRow; 2], field: impl Fn(&RevoluteRow) -> &V2W) -> Self {
        let [first, second] = rows.each_ref().map(field);
        Self { x: both(first.x, second.x), y: both(first.y, second.y) }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn rotate(self, v: Self) -> Self {
        Self {
            x: sub(mul(self.x, v.x), mul(self.y, v.y)),
            y: add(mul(self.y, v.x), mul(self.x, v.y)),
        }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn cross(self, v: Self) -> V {
        sub(mul(self.x, v.y), mul(self.y, v.x))
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn turned(self, speed: V) -> Self {
        Self { x: mul(flipped(speed), self.y), y: mul(speed, self.x) }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn plus(self, v: Self) -> Self {
        Self { x: add(self.x, v.x), y: add(self.y, v.y) }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn minus(self, v: Self) -> Self {
        Self { x: sub(self.x, v.x), y: sub(self.y, v.y) }
    }

    #[target_feature(enable = "avx2,fma")]
    #[inline]
    fn times(self, k: V) -> Self {
        Self { x: mul(k, self.x), y: mul(k, self.y) }
    }
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn flipped(v: V) -> V {
    _mm256_xor_ps(v, splat(-0.0))
}

#[target_feature(enable = "avx2,fma")]
#[inline]
fn writes(m: &Motion, moves: u8, fixed: u8) -> u8 {
    if fixed == 0 {
        return moves;
    }
    let zero = _mm256_setzero_ps();
    let zeros = add(add(mul(m.x, zero), mul(m.y, zero)), mul(m.w, zero));
    let finite = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_EQ_OQ>(zeros, zero)) as u8;
    moves | fixed & !finite
}

#[target_feature(enable = "avx2,fma")]
pub fn revolute(stage: JointStage, rows: Rows, soft: ContactSoftness, states: &[SharedState]) {
    let (ha, hb) = (held!(states, [rows[0].a, rows[1].a]), held!(states, [rows[0].b, rows[1].b]));
    let (mut a, mut b) = (motion!(ha), motion!(hb));
    let two = |(x, y): (V, V)| Two { x, y };
    let field = |field: fn(&RevoluteRow) -> F4| both(field(&rows[0]), field(&rows[1]));
    let (m_a, i_a) = (field(|row| row.m_a), field(|row| row.i_a));
    let (m_b, i_b) = (field(|row| row.m_b), field(|row| row.i_b));
    let ra = two(gather!(3, ha)).rotate(Two::of(rows, |row| &row.anchor_a));
    let rb = two(gather!(3, hb)).rotate(Two::of(rows, |row| &row.anchor_b));
    let old = Two::of(rows, |row| &row.linear_impulse);
    let (mut p, mut turn_a, mut turn_b) = (old, ra.cross(old), rb.cross(old));
    match stage {
        JointStage::WarmStart => {
            let axial = field(|row| row.axial);
            (turn_a, turn_b) = (add(turn_a, axial), add(turn_b, axial));
        }
        JointStage::Solve(use_bias) => {
            let speed = Two { x: b.x, y: b.y }.plus(rb.turned(b.w)).minus(Two { x: a.x, y: a.y }).minus(ra.turned(a.w));
            let mut bias = Two { x: splat(0.0), y: splat(0.0) };
            let (mut mass_scale, mut impulse_scale) = (splat(-1.0), splat(0.0));
            if use_bias {
                let moved = two(gather!(2, hb)).minus(two(gather!(2, ha)));
                let apart = moved.plus(rb).minus(ra).plus(Two::of(rows, |row| &row.delta_center));
                bias = apart.times(splat(soft.bias_rate));
                (mass_scale, impulse_scale) = (splat(-soft.mass_scale), splat(soft.impulse_scale));
            }
            let speed = speed.plus(bias);
            let mass = add(m_a, m_b);
            let k11 = add(add(mass, mul(mul(ra.y, ra.y), i_a)), mul(mul(rb.y, rb.y), i_b));
            let k12 = sub(mul(mul(flipped(ra.y), ra.x), i_a), mul(mul(rb.y, rb.x), i_b));
            let k22 = add(add(mass, mul(mul(ra.x, ra.x), i_a)), mul(mul(rb.x, rb.x), i_b));
            let det = sub(mul(k11, k22), mul(k12, k12));
            let is_zero = _mm256_cmp_ps::<_CMP_EQ_OQ>(det, splat(0.0));
            let det = _mm256_blendv_ps(_mm256_div_ps(splat(1.0), det), det, is_zero);
            let solved = Two {
                x: sub(mul(k22, speed.x), mul(k12, speed.y)),
                y: sub(mul(k11, speed.y), mul(k12, speed.x)),
            };
            p = solved.times(det).times(mass_scale).minus(old.times(impulse_scale));
            (turn_a, turn_b) = (ra.cross(p), rb.cross(p));
            let next = old.plus(p);
            let ([x, x2], [y, y2]) = (halves(next.x), halves(next.y));
            rows[0].linear_impulse = V2W { x, y };
            rows[1].linear_impulse = V2W { x: x2, y: y2 };
        }
    }
    (a.x, a.y) = (sub(a.x, mul(m_a, p.x)), sub(a.y, mul(m_a, p.y)));
    (b.x, b.y) = (add(b.x, mul(m_b, p.x)), add(b.y, mul(m_b, p.y)));
    a.w = sub(a.w, mul(i_a, turn_a));
    b.w = add(b.w, mul(i_b, turn_b));
    let writes_a = writes(&a, rows[0].moves_a | rows[1].moves_a << 4, rows[0].fixed_a | rows[1].fixed_a << 4);
    let writes_b = writes(&b, rows[0].moves_b | rows[1].moves_b << 4, rows[0].fixed_b | rows[1].fixed_b << 4);
    scatter!(a, ha, writes_a);
    scatter!(b, hb, writes_b);
}

#[target_feature(enable = "avx2,fma")]
pub fn bodies(stage: BodyStage, bodies: &[i32], speeds: &[Speeds], states: &[SharedState]) {
    let above = |a: V, b: V| _mm256_cmp_ps::<_CMP_GT_OQ>(a, b);
    let mut speeds = speeds.chunks(2);
    for bodies in bodies.chunks(2 * LANES) {
        let mut ids = [-1; 2 * LANES];
        ids[..bodies.len()].copy_from_slice(bodies);
        let held = ids.map(|i| states.get(i as usize).unwrap_or(&NOBODY));
        let writes = (0xff_u32 >> (2 * LANES - bodies.len())) as u8;
        let Motion { x: vx, y: vy, w, .. } = motion!(held);
        match stage {
            BodyStage::Velocities { most_linear, most_angular } => {
                let [a, b, c, d, e, f, g, h] = held.map(|body| body.flags() as i32);
                let flags = _mm256_castsi256_ps(_mm256_setr_epi32(a, b, c, d, e, f, g, h));
                let Some([first, rest @ ..]) = speeds.next() else { return };
                let second = rest.first().copied().unwrap_or_default();
                let step = |field: fn(&Speeds) -> F4| both(field(first), field(&second));
                let damping = step(|s| s.damping);
                let x = add(mul(vx, damping), step(|s| s.x));
                let y = add(mul(vy, damping), step(|s| s.y));
                let turn = add(mul(w, step(|s| s.turn_damping)), step(|s| s.turn));
                let (most, most_turn) = (splat(most_linear), splat(most_angular));
                let limit = _mm256_blendv_ps(flipped(most_turn), most_turn, above(turn, splat(0.0)));
                let turn = _mm256_blendv_ps(turn, limit, above(mul(turn, turn), mul(most_turn, most_turn)));
                let squared = add(mul(x, x), mul(y, y));
                let slower = _mm256_div_ps(most, _mm256_sqrt_ps(squared));
                let less = _mm256_blendv_ps(splat(1.0), slower, above(squared, mul(most, most)));
                let (mut cx, mut cy) = (mul(x, less), mul(y, less));
                let overflow = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_EQ_OQ>(squared, splat(f32::INFINITY)));
                if overflow != 0 {
                    let (mut xs, mut ys) = (halves(cx), halves(cy));
                    let (rxs, rys) = (halves(x), halves(y));
                    for lane in 0..(2 * LANES) {
                        if overflow & (1 << lane) != 0 {
                            let (half, i) = (lane / LANES, lane % LANES);
                            let (rx, ry) = (rxs[half].0[i], rys[half].0[i]);
                            if rx.is_finite() && ry.is_finite() {
                                (xs[half].0[i], ys[half].0[i]) = clamp_linear_lane(rx, ry, most_linear);
                            }
                        }
                    }
                    cx = both(xs[0], xs[1]);
                    cy = both(ys[0], ys[1]);
                }
                let dynamic = _mm256_set1_epi32(DYNAMIC as i32);
                let moves = _mm256_and_si256(_mm256_castps_si256(flags), dynamic);
                let moves = _mm256_castsi256_ps(_mm256_cmpeq_epi32(moves, dynamic));
                let x = _mm256_blendv_ps(vx, cx, moves);
                let y = _mm256_blendv_ps(vy, cy, moves);
                scatter!(Motion { x, y, w: _mm256_blendv_ps(w, turn, moves), flags }, held, writes);
            }
            BodyStage::Places { h } => {
                let ((px, py), (qx, qy)) = (gather!(2, held), gather!(3, held));
                let h = splat(h);
                let turn = mul(h, w);
                let (x, y) = (sub(qx, mul(turn, qy)), add(qy, mul(turn, qx)));
                let length = _mm256_sqrt_ps(add(mul(x, x), mul(y, y)));
                let turns = above(length, splat(0.0));
                let row = Motion {
                    x: add(px, mul(h, vx)),
                    y: add(py, mul(h, vy)),
                    w: _mm256_blendv_ps(splat(1.0), _mm256_div_ps(x, length), turns),
                    flags: _mm256_blendv_ps(splat(0.0), _mm256_div_ps(y, length), turns),
                };
                scatter!(row, held, writes, set_place_words);
            }
        }
    }
}
