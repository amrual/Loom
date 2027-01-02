use crate::body_steps::clamp_linear_lane;
use crate::contact_softness::ContactSoftness;
use crate::joints::{Joint, JointType, Ready};
use crate::math::{V2, cross, cross_sv, dot, left_perp, length, max, min, normalize, relative_angle, rotate};
use crate::shared_state::SharedState;

#[derive(Clone, Copy)]
struct Motion {
    va: V2,
    wa: f32,
    vb: V2,
    wb: f32,
}

#[derive(Clone, Copy)]
struct Terms {
    bias: f32,
    mass_scale: f32,
    impulse_scale: f32,
}

impl Terms {
    const HARD: Self = Self { bias: 0.0, mass_scale: 1.0, impulse_scale: 0.0 };

    #[inline]
    fn soft(s: ContactSoftness, c: f32) -> Self {
        Self { bias: s.bias_rate * c, mass_scale: s.mass_scale, impulse_scale: s.impulse_scale }
    }

    #[inline]
    fn limit(r: &Ready, c: f32, use_bias: bool) -> Self {
        if c > 0.0 {
            Self { bias: c / r.h, ..Self::HARD }
        } else if use_bias {
            Self::soft(r.softness, c)
        } else {
            Self::HARD
        }
    }
}

#[derive(Clone, Copy)]
struct Placed {
    dp: V2,
    dq: V2,
}

#[inline(always)]
fn load(states: &[SharedState], a: usize, b: usize) -> (Motion, Placed, Placed) {
    let (a, b) = (states[a].load(), states[b].load());
    let motion = Motion { va: a.v, wa: a.w, vb: b.v, wb: b.w };
    (motion, Placed { dp: a.dp, dq: a.dq }, Placed { dp: b.dp, dq: b.dq })
}

impl Motion {
    #[inline(always)]
    fn store(self, states: &[SharedState], a: usize, b: usize) {
        states[a].set_velocity(self.va, self.wa);
        states[b].set_velocity(self.vb, self.wb);
    }

    #[inline]
    fn relative_velocity(&self, ra: V2, rb: V2) -> V2 {
        self.vb + cross_sv(self.wb, rb) - self.va - cross_sv(self.wa, ra)
    }

    #[inline]
    fn apply(&mut self, r: &Ready, ra: V2, rb: V2, impulse: V2) {
        self.va -= r.m_a * impulse;
        self.wa -= r.i_a * cross(ra, impulse);
        self.vb += r.m_b * impulse;
        self.wb += r.i_b * cross(rb, impulse);
    }

    #[inline]
    fn turn(&mut self, r: &Ready, impulse: f32) {
        self.wa -= r.i_a * impulse;
        self.wb += r.i_b * impulse;
    }
}

#[inline]
fn solve22(k11: f32, k12: f32, k22: f32, b: V2) -> V2 {
    let mut det = k11 * k22 - k12 * k12;
    if det != 0.0 {
        det = 1.0 / det;
    }
    V2::new(det * (k22 * b.x - k12 * b.y), det * (k11 * b.y - k12 * b.x))
}

#[inline]
pub(crate) fn clamp(x: f32, limit: f32) -> f32 {
    min(max(x, -limit), limit)
}

#[inline]
fn point_mass(r: &Ready, ra: V2, rb: V2, b: V2) -> V2 {
    let k11 = r.m_a + r.m_b + ra.y * ra.y * r.i_a + rb.y * rb.y * r.i_b;
    let k12 = -ra.y * ra.x * r.i_a - rb.y * rb.x * r.i_b;
    let k22 = r.m_a + r.m_b + ra.x * ra.x * r.i_a + rb.x * rb.x * r.i_b;
    solve22(k11, k12, k22, b)
}

pub fn warm_start(j: &Joint, r: &Ready, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let ra = rotate(sa.dq, r.anchor_a);
    let rb = rotate(sb.dq, r.anchor_b);
    let mut p = j.linear_impulse;
    let mut axial = 0.0;
    match j.kind {
        JointType::Revolute => axial = j.motor_impulse + j.lower_impulse - j.upper_impulse,
        JointType::Distance => {
            let d = sb.dp - sa.dp + r.delta_center + rb - ra;
            let axis = normalize(d);
            p = (j.linear_impulse.x + j.spring_impulse + j.lower_impulse - j.upper_impulse) * axis;
        }
        JointType::Weld | JointType::Motor | JointType::Mouse => axial = j.angular_impulse,
        JointType::Prismatic | JointType::Wheel => {
            warm_start_axis(j, r, &mut m, (sa, sb), ra, rb);
            m.store(states, a, b);
            return;
        }
    }
    if j.kind != JointType::Mouse {
        m.va -= r.m_a * p;
        m.wa -= r.i_a * (cross(ra, p) + axial);
        states[a].set_velocity(m.va, m.wa);
    }
    m.vb += r.m_b * p;
    m.wb += r.i_b * (cross(rb, p) + axial);
    states[b].set_velocity(m.vb, m.wb);
}

fn warm_start_axis(j: &Joint, r: &Ready, m: &mut Motion, (sa, sb): (Placed, Placed), ra: V2, rb: V2) {
    let prismatic = j.kind == JointType::Prismatic;
    let axis = rotate(sa.dq, r.axis_a);
    let perp = left_perp(axis);
    let d = sb.dp - sa.dp + r.delta_center + rb - ra;
    let motor = j.motor_impulse * if prismatic { 1.0 } else { 0.0 };
    let axial = j.spring_impulse + motor + j.lower_impulse - j.upper_impulse;
    let across = j.linear_impulse.x;
    let p = axial * axis + across * perp;
    let (a1, a2) = (cross(d + ra, axis), cross(rb, axis));
    let (s1, s2) = (cross(d + ra, perp), cross(rb, perp));
    let angular = if prismatic { j.angular_impulse } else { j.motor_impulse };
    m.va -= r.m_a * p;
    m.wa -= r.i_a * (axial * a1 + across * s1 + angular);
    m.vb += r.m_b * p;
    m.wb += r.i_b * (axial * a2 + across * s2 + angular);
}

pub fn solve(j: &mut Joint, r: &Ready, states: &[SharedState], use_bias: bool) {
    match j.kind {
        JointType::Revolute => solve_revolute(j, r, use_bias, states),
        JointType::Distance => solve_distance(j, r, use_bias, states),
        JointType::Weld => solve_weld(j, r, use_bias, states),
        JointType::Mouse => solve_mouse(j, r, states),
        JointType::Motor => solve_motor(j, r, states),
        JointType::Prismatic | JointType::Wheel => solve_axis(j, r, use_bias, states),
    }
}

fn point_constraint(
    j: &mut Joint,
    r: &Ready,
    m: &mut Motion,
    (a, b): (&Placed, &Placed),
    soft: ContactSoftness,
    use_bias: bool,
) {
    let ra = rotate(a.dq, r.anchor_a);
    let rb = rotate(b.dq, r.anchor_b);
    let cdot = m.relative_velocity(ra, rb);
    let (mut bias, mut mass_scale, mut impulse_scale) = (V2::ZERO, 1.0, 0.0);
    if use_bias {
        let sep = b.dp - a.dp + rb - ra + r.delta_center;
        bias = soft.bias_rate * sep;
        mass_scale = soft.mass_scale;
        impulse_scale = soft.impulse_scale;
    }
    let solved = point_mass(r, ra, rb, cdot + bias);
    let impulse = -mass_scale * solved - impulse_scale * j.linear_impulse;
    j.linear_impulse += impulse;
    m.apply(r, ra, rb, impulse);
}

fn solve_revolute(j: &mut Joint, r: &Ready, use_bias: bool, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let fixed_rotation = r.i_a + r.i_b == 0.0;
    if j.enable_motor && !fixed_rotation {
        let cdot = m.wb - m.wa - j.motor_speed;
        let impulse = -r.axial_mass * cdot;
        let old = j.motor_impulse;
        j.motor_impulse = clamp(old + impulse, r.h * j.max_motor_torque);
        m.turn(r, j.motor_impulse - old);
    }
    if j.enable_limit && !fixed_rotation {
        let joint_angle = j.delta_angle + relative_angle(sb.dq, sa.dq);
        let t = Terms::limit(r, joint_angle - j.lower, use_bias);
        let cdot = m.wb - m.wa;
        let impulse = -r.axial_mass * t.mass_scale * (cdot + t.bias) - t.impulse_scale * j.lower_impulse;
        let next = max(j.lower_impulse + impulse, 0.0);
        let change = next - j.lower_impulse;
        j.lower_impulse = next;
        m.turn(r, change);
        let t = Terms::limit(r, j.upper - joint_angle, use_bias);
        let cdot = m.wa - m.wb;
        let impulse = -r.axial_mass * t.mass_scale * (cdot + t.bias) - t.impulse_scale * j.upper_impulse;
        let next = max(j.upper_impulse + impulse, 0.0);
        let change = next - j.upper_impulse;
        j.upper_impulse = next;
        m.wa += r.i_a * change;
        m.wb -= r.i_b * change;
    }
    point_constraint(j, r, &mut m, (&sa, &sb), r.softness, use_bias);
    m.store(states, a, b);
}

fn solve_weld(j: &mut Joint, r: &Ready, use_bias: bool, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let t = if use_bias || j.angular_hertz > 0.0 {
        Terms::soft(r.angular_softness, relative_angle(sb.dq, sa.dq) + j.delta_angle)
    } else {
        Terms::HARD
    };
    let cdot = m.wb - m.wa;
    let impulse = -r.axial_mass * t.mass_scale * (cdot + t.bias) - t.impulse_scale * j.angular_impulse;
    j.angular_impulse += impulse;
    m.turn(r, impulse);
    point_constraint(j, r, &mut m, (&sa, &sb), r.spring_softness, use_bias || j.linear_hertz > 0.0);
    m.store(states, a, b);
}

fn solve_distance(j: &mut Joint, r: &Ready, use_bias: bool, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let ra = rotate(sa.dq, r.anchor_a);
    let rb = rotate(sb.dq, r.anchor_b);
    let d = sb.dp - sa.dp + r.delta_center + rb - ra;
    let len = length(d);
    let axis = normalize(d);
    let cra = cross(ra, axis);
    let crb = cross(rb, axis);
    let k = r.m_a + r.m_b + r.i_a * cra * cra + r.i_b * crb * crb;
    let axial_mass = if k > 0.0 { 1.0 / k } else { 0.0 };
    let solve = |t: Terms, cdot: f32, held: f32| {
        -t.mass_scale * axial_mass * (cdot + t.bias) - t.impulse_scale * held
    };
    if j.enable_spring && j.min_length < j.max_length {
        if j.hertz > 0.0 {
            let cdot = dot(axis, m.relative_velocity(ra, rb));
            let impulse = solve(Terms::soft(r.spring_softness, len - j.length), cdot, j.spring_impulse);
            j.spring_impulse += impulse;
            m.apply(r, ra, rb, impulse * axis);
        }
        if j.min_length > 0.0 || j.enable_limit {
            let t = Terms::limit(r, len - j.min_length, use_bias);
            let cdot = dot(axis, m.relative_velocity(ra, rb));
            let next = max(0.0, j.lower_impulse + solve(t, cdot, j.lower_impulse));
            let change = next - j.lower_impulse;
            j.lower_impulse = next;
            m.apply(r, ra, rb, change * axis);
        }
        if j.max_length < f32::MAX {
            let t = Terms::limit(r, j.max_length - len, use_bias);
            let cdot = -dot(axis, m.relative_velocity(ra, rb));
            let next = max(0.0, j.upper_impulse + solve(t, cdot, j.upper_impulse));
            let change = next - j.upper_impulse;
            j.upper_impulse = next;
            m.apply(r, ra, rb, -change * axis);
        }
    } else {
        let t = if use_bias { Terms::soft(r.softness, len - j.length) } else { Terms::HARD };
        let cdot = dot(axis, m.relative_velocity(ra, rb));
        let impulse = solve(t, cdot, j.linear_impulse.x);
        j.linear_impulse.x += impulse;
        m.apply(r, ra, rb, impulse * axis);
    }
    m.store(states, a, b);
}

fn solve_mouse(j: &mut Joint, r: &Ready, states: &[SharedState]) {
    let shared = &states[j.body_b as usize];
    let state = shared.load();
    let (mut v, mut w) = (state.v, state.w);
    let most = j.max_force * r.h;
    if r.i_b > 0.0 {
        let s = r.angular_softness;
        let impulse = s.mass_scale * (-w / r.i_b) - s.impulse_scale * j.angular_impulse;
        let old = j.angular_impulse;
        j.angular_impulse = clamp(old + impulse, most);
        w += r.i_b * (j.angular_impulse - old);
    }
    let rb = rotate(state.dq, r.anchor_b);
    let cdot = v + cross_sv(w, rb);
    let sep = state.dp + rb + r.delta_center;
    let s = r.spring_softness;
    let (mb, ib) = (r.m_b, r.i_b);
    let k11 = mb + ib * rb.y * rb.y;
    let k12 = -ib * rb.x * rb.y;
    let k22 = mb + ib * rb.x * rb.x;
    let solved = solve22(k11, k12, k22, cdot + s.bias_rate * sep);
    let impulse = held_impulse(j, -s.mass_scale * solved - s.impulse_scale * j.linear_impulse, most);
    v += mb * impulse;
    w += ib * cross(rb, impulse);
    shared.set_velocity(v, w);
}

fn held_impulse(j: &mut Joint, impulse: V2, most: f32) -> V2 {
    let old = j.linear_impulse;
    j.linear_impulse += impulse;
    let l = length(j.linear_impulse);
    if l == f32::INFINITY && j.linear_impulse.x.is_finite() && j.linear_impulse.y.is_finite() {
        let (x, y) = clamp_linear_lane(j.linear_impulse.x, j.linear_impulse.y, most);
        j.linear_impulse = V2::new(x, y);
    } else if l > most && l > 0.0 {
        j.linear_impulse *= most / l;
    }
    j.linear_impulse - old
}

fn solve_motor(j: &mut Joint, r: &Ready, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let c = relative_angle(sb.dq, sa.dq) + j.delta_angle - j.angular_offset;
    let s = r.angular_softness;
    let cdot = m.wb - m.wa;
    let impulse = -r.axial_mass * s.mass_scale * (cdot + s.bias_rate * c) - s.impulse_scale * j.angular_impulse;
    let old = j.angular_impulse;
    j.angular_impulse = clamp(old + impulse, j.max_torque * r.h);
    m.turn(r, j.angular_impulse - old);
    let ra = rotate(sa.dq, r.anchor_a);
    let rb = rotate(sb.dq, r.anchor_b);
    let sep = sb.dp - sa.dp + rb - ra + r.delta_center - rotate(sa.dq, j.linear_offset);
    let s = r.spring_softness;
    let cdot = m.relative_velocity(ra, rb);
    let solved = point_mass(r, ra, rb, cdot + s.bias_rate * sep);
    let impulse = held_impulse(j, -s.mass_scale * solved - s.impulse_scale * j.linear_impulse, j.max_force * r.h);
    m.apply(r, ra, rb, impulse);
    m.store(states, a, b);
}

struct Axis {
    axis: V2,
    a1: f32,
    a2: f32,
    mass: f32,
}

impl Axis {
    #[inline]
    fn speed(&self, m: &Motion) -> f32 {
        dot(self.axis, m.vb - m.va) + self.a2 * m.wb - self.a1 * m.wa
    }

    #[inline]
    fn apply(&self, r: &Ready, m: &mut Motion, impulse: f32) {
        let p = impulse * self.axis;
        m.va -= r.m_a * p;
        m.wa -= r.i_a * impulse * self.a1;
        m.vb += r.m_b * p;
        m.wb += r.i_b * impulse * self.a2;
    }
}

fn solve_axis(j: &mut Joint, r: &Ready, use_bias: bool, states: &[SharedState]) {
    let (a, b) = (j.body_a as usize, j.body_b as usize);
    let (mut m, sa, sb) = load(states, a, b);
    let ra = rotate(sa.dq, r.anchor_a);
    let rb = rotate(sb.dq, r.anchor_b);
    let d = sb.dp - sa.dp + r.delta_center + rb - ra;
    let axis = rotate(sa.dq, r.axis_a);
    let translation = dot(axis, d);
    let (a1, a2) = (cross(d + ra, axis), cross(rb, axis));
    let k = r.m_a + r.m_b + r.i_a * a1 * a1 + r.i_b * a2 * a2;
    let along = Axis { axis, a1, a2, mass: if k > 0.0 { 1.0 / k } else { 0.0 } };
    if j.enable_spring && j.hertz > 0.0 {
        let s = r.spring_softness;
        let cdot = along.speed(&m);
        let bias = s.bias_rate * translation;
        let impulse = -along.mass * s.mass_scale * (cdot + bias) - s.impulse_scale * j.spring_impulse;
        j.spring_impulse += impulse;
        along.apply(r, &mut m, impulse);
    }
    if j.enable_motor {
        let prismatic = j.kind == JointType::Prismatic;
        let impulse = if prismatic {
            along.mass * (j.motor_speed - along.speed(&m))
        } else {
            -r.axial_mass * (m.wb - m.wa - j.motor_speed)
        };
        let old = j.motor_impulse;
        j.motor_impulse = clamp(old + impulse, j.max_motor_torque * r.h);
        let change = j.motor_impulse - old;
        if prismatic { along.apply(r, &mut m, change) } else { m.turn(r, change) }
    }
    if j.enable_limit {
        let t = Terms::limit(r, translation - j.lower, use_bias);
        let cdot = along.speed(&m);
        let impulse = -along.mass * t.mass_scale * (cdot + t.bias) - t.impulse_scale * j.lower_impulse;
        let next = max(j.lower_impulse + impulse, 0.0);
        let change = next - j.lower_impulse;
        j.lower_impulse = next;
        along.apply(r, &mut m, change);
        let t = Terms::limit(r, j.upper - translation, use_bias);
        let cdot = dot(axis, m.va - m.vb) + a1 * m.wa - a2 * m.wb;
        let impulse = -along.mass * t.mass_scale * (cdot + t.bias) - t.impulse_scale * j.upper_impulse;
        let next = max(j.upper_impulse + impulse, 0.0);
        let change = next - j.upper_impulse;
        j.upper_impulse = next;
        along.apply(r, &mut m, -change);
    }
    let perp = left_perp(axis);
    let across = Axis { axis: perp, a1: cross(d + ra, perp), a2: cross(rb, perp), mass: 0.0 };
    if j.kind == JointType::Prismatic {
        let turned = relative_angle(sb.dq, sa.dq) + j.delta_angle;
        hold_line_and_angle(j, r, &mut m, &across, V2::new(dot(perp, d), turned), use_bias);
    } else {
        hold_line(j, r, &mut m, &across, dot(perp, d), use_bias);
    }
    m.store(states, a, b);
}

fn hold_line_and_angle(j: &mut Joint, r: &Ready, m: &mut Motion, across: &Axis, c: V2, use_bias: bool) {
    let (s1, s2) = (across.a1, across.a2);
    let cdot = V2::new(across.speed(m), m.wb - m.wa);
    let (mut bias, mut mass_scale, mut impulse_scale) = (V2::ZERO, 1.0, 0.0);
    if use_bias {
        bias = r.softness.bias_rate * c;
        mass_scale = r.softness.mass_scale;
        impulse_scale = r.softness.impulse_scale;
    }
    let k11 = r.m_a + r.m_b + r.i_a * s1 * s1 + r.i_b * s2 * s2;
    let k12 = r.i_a * s1 + r.i_b * s2;
    let mut k22 = r.i_a + r.i_b;
    if k22 == 0.0 {
        k22 = 1.0;
    }
    let solved = solve22(k11, k12, k22, cdot + bias);
    let old = V2::new(j.linear_impulse.x, j.angular_impulse);
    let impulse = -mass_scale * solved - impulse_scale * old;
    j.linear_impulse.x += impulse.x;
    j.angular_impulse += impulse.y;
    let p = impulse.x * across.axis;
    m.va -= r.m_a * p;
    m.wa -= r.i_a * (impulse.x * s1 + impulse.y);
    m.vb += r.m_b * p;
    m.wb += r.i_b * (impulse.x * s2 + impulse.y);
}

fn hold_line(j: &mut Joint, r: &Ready, m: &mut Motion, across: &Axis, c: f32, use_bias: bool) {
    let k = r.m_a + r.m_b + r.i_a * across.a1 * across.a1 + r.i_b * across.a2 * across.a2;
    let mass = if k > 0.0 { 1.0 / k } else { 0.0 };
    let t = if use_bias { Terms::soft(r.softness, c) } else { Terms::HARD };
    let cdot = across.speed(m);
    let impulse = -t.mass_scale * mass * (cdot + t.bias) - t.impulse_scale * j.linear_impulse.x;
    j.linear_impulse.x += impulse;
    across.apply(r, m, impulse);
}
