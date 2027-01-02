use std::array::from_fn;

use crate::lanes::{F4, LANES, M4, transpose};
use crate::math::V2;
use crate::physics_world::body_flags::DYNAMIC;
use crate::shared_state::{LocalState, SharedState};
use crate::types::BodySim;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Speeds {
    pub x: F4,
    pub y: F4,
    pub turn: F4,
    pub damping: F4,
    pub turn_damping: F4,
}

impl Speeds {
    pub fn set(&mut self, lane: usize, sim: &BodySim, gravity: V2, h: f32) {
        let push = h * sim.inv_mass * (sim.mass * sim.gravity_scale * gravity + sim.force);
        self.x.0[lane] = push.x;
        self.y.0[lane] = push.y;
        self.turn.0[lane] = h * sim.inv_i * sim.torque;
        self.damping.0[lane] = 1.0 / (1.0 + h * sim.linear_damping);
        self.turn_damping.0[lane] = 1.0 / (1.0 + h * sim.angular_damping);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BodyStage {
    Velocities { most_linear: f32, most_angular: f32 },
    Places { h: f32 },
}

pub(crate) type BodyRun = fn(BodyStage, &[i32], &[Speeds], &[SharedState]);

pub(crate) fn run(stage: BodyStage, bodies: &[i32], speeds: &[Speeds], states: &[SharedState]) {
    match stage {
        BodyStage::Velocities { most_linear, most_angular } => {
            velocities(most_linear, most_angular, bodies, speeds, states);
        }
        BodyStage::Places { h } => places(h, bodies, states),
    }
}

pub(crate) fn run_local(
    stage: BodyStage,
    bodies: &[i32],
    speeds: &[Speeds],
    shared: &[SharedState],
    local: &mut [LocalState],
) {
    match stage {
        BodyStage::Velocities { most_linear, most_angular } => {
            let (most, most_turn) = (F4::splat(most_linear), F4::splat(most_angular));
            for (chunk, step) in bodies.chunks(LANES).zip(speeds) {
                let mut motions = [F4::ZERO; LANES];
                let mut flags = [0u32; LANES];
                for (lane, &i) in chunk.iter().enumerate() {
                    motions[lane] = local[i as usize].motion;
                    flags[lane] = shared[i as usize].flags();
                }
                let [vx, vy, w, _] = transpose(motions);
                let (x, y) = (vx * step.damping + step.x, vy * step.damping + step.y);
                let turn = w * step.turn_damping + step.turn;
                let limit = M4::above(turn, F4::ZERO).pick(most_turn, most_turn.flipped());
                let turn = M4::above(turn * turn, most_turn * most_turn).pick(limit, turn);
                let squared = x * x + y * y;
                let less = M4::above(squared, most * most).pick(most / squared.sqrt(), F4::ONE);
                let (cx, cy) = clamp_linear(x, y, most, squared, less);
                let moves = M4::any_bit(flags, DYNAMIC);
                let out = transpose([moves.pick(cx, vx), moves.pick(cy, vy), moves.pick(turn, w), F4::ZERO]);
                for (lane, &i) in chunk.iter().enumerate() {
                    local[i as usize].motion = out[lane];
                }
            }
        }
        BodyStage::Places { h } => {
            let h = F4::splat(h);
            for chunk in bodies.chunks(LANES) {
                let mut motions = [F4::ZERO; LANES];
                let mut places = [F4::ZERO; LANES];
                for (lane, &i) in chunk.iter().enumerate() {
                    let s = local[i as usize];
                    motions[lane] = s.motion;
                    places[lane] = s.place;
                }
                let [vx, vy, w, _] = transpose(motions);
                let [px, py, qx, qy] = transpose(places);
                let turn = h * w;
                let (x, y) = (qx - turn * qy, qy + turn * qx);
                let length = (x * x + y * y).sqrt();
                let turns = M4::above(length, F4::ZERO);
                let out = transpose([
                    px + h * vx,
                    py + h * vy,
                    turns.pick(x / length, F4::ONE),
                    turns.pick(y / length, F4::ZERO),
                ]);
                for (lane, &i) in chunk.iter().enumerate() {
                    local[i as usize].place = out[lane];
                }
            }
        }
    }
}

fn velocities(most_linear: f32, most_angular: f32, bodies: &[i32], speeds: &[Speeds], states: &[SharedState]) {
    let (most, most_turn) = (F4::splat(most_linear), F4::splat(most_angular));
    for (chunk, step) in bodies.chunks(LANES).zip(speeds) {
        let held: [Option<&SharedState>; LANES] = from_fn(|lane| chunk.get(lane).map(|&i| &states[i as usize]));
        let [vx, vy, w, flags] = transpose(held.map(|state| state.map_or(F4::ZERO, SharedState::motion)));
        let (x, y) = (vx * step.damping + step.x, vy * step.damping + step.y);
        let turn = w * step.turn_damping + step.turn;
        let limit = M4::above(turn, F4::ZERO).pick(most_turn, most_turn.flipped());
        let turn = M4::above(turn * turn, most_turn * most_turn).pick(limit, turn);
        let squared = x * x + y * y;
        let less = M4::above(squared, most * most).pick(most / squared.sqrt(), F4::ONE);
        let (cx, cy) = clamp_linear(x, y, most, squared, less);
        let moves = M4::any_bit(flags.0.map(f32::to_bits), DYNAMIC);
        let out = transpose([moves.pick(cx, vx), moves.pick(cy, vy), moves.pick(turn, w), F4::ZERO]);
        for (state, F4([vx, vy, w, _])) in held.into_iter().flatten().zip(out) {
            state.set_velocity_row(vx, vy, w);
        }
    }
}

#[inline]
pub(crate) fn clamp_linear_lane(x: f32, y: f32, most: f32) -> (f32, f32) {
    let (dx, dy, limit) = (f64::from(x), f64::from(y), f64::from(most));
    let length = (dx * dx + dy * dy).sqrt();
    if length > limit { (((dx / length) * limit) as f32, ((dy / length) * limit) as f32) } else { (x, y) }
}

#[inline]
fn clamp_linear(x: F4, y: F4, most: F4, squared: F4, less: F4) -> (F4, F4) {
    let (mut cx, mut cy) = (x * less, y * less);
    if squared.0.contains(&f32::INFINITY) {
        for lane in 0..LANES {
            if squared.0[lane] == f32::INFINITY && x.0[lane].is_finite() && y.0[lane].is_finite() {
                (cx.0[lane], cy.0[lane]) = clamp_linear_lane(x.0[lane], y.0[lane], most.0[lane]);
            }
        }
    }
    (cx, cy)
}

fn places(h: f32, bodies: &[i32], states: &[SharedState]) {
    let h = F4::splat(h);
    for chunk in bodies.chunks(LANES) {
        let held: [Option<&SharedState>; LANES] = from_fn(|lane| chunk.get(lane).map(|&i| &states[i as usize]));
        let mut vx = F4::ZERO;
        let mut vy = F4::ZERO;
        let mut w = F4::ZERO;
        for (lane, state) in held.into_iter().enumerate() {
            if let Some(state) = state {
                let [x, y, turn] = state.velocity_row();
                vx.0[lane] = x;
                vy.0[lane] = y;
                w.0[lane] = turn;
            }
        }
        let [px, py, qx, qy] = transpose(held.map(|state| state.map_or(F4::ZERO, SharedState::place)));
        let turn = h * w;
        let (x, y) = (qx - turn * qy, qy + turn * qx);
        let length = (x * x + y * y).sqrt();
        let turns = M4::above(length, F4::ZERO);
        let out = transpose([
            px + h * vx,
            py + h * vy,
            turns.pick(x / length, F4::ONE),
            turns.pick(y / length, F4::ZERO),
        ]);
        for (state, row) in held.into_iter().flatten().zip(out) {
            state.set_place_row(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{integrate_rotation, length_squared, rotation};
    use crate::physics_world::body_flags::AWAKE;
    use crate::types::BodyState;

    fn body(i: i32) -> BodyState {
        let n = i as f32;
        BodyState {
            v: V2::new(n * 3.7 - 40.0, 25.0 - n * 1.9),
            w: n * 11.0 - 120.0,
            flags: AWAKE | if i % 5 == 3 { 0 } else { DYNAMIC },
            dp: V2::new(n * 0.01, -n * 0.02),
            dq: if i == 6 { V2::ZERO } else { rotation(n * 0.3) },
        }
    }

    fn sim(i: i32) -> BodySim {
        BodySim {
            mass: 2.0,
            inv_mass: 0.5,
            inv_i: 0.25,
            gravity_scale: 1.0,
            force: V2::new(i as f32, 3.0),
            torque: 5.0 - i as f32,
            linear_damping: 0.1 * i as f32,
            angular_damping: 0.2,
            ..BodySim::default()
        }
    }

    #[test]
    fn four_bodies_at_once_move_like_one_by_one() {
        let (h, most, most_turn, gravity) = (1.0 / 240.0, 30.0, 90.0, V2::new(0.0, -10.0));
        for count in 0..=19 {
            let bodies: Vec<i32> = (0..count).map(|i| (i * 7) % 19).collect();
            let states: Vec<_> = (0..19).map(|i| SharedState::from(body(i))).collect();
            let mut speeds = vec![Speeds::default(); bodies.len().div_ceil(LANES)];
            for (k, &i) in bodies.iter().enumerate() {
                speeds[k / LANES].set(k % LANES, &sim(i), gravity, h);
            }
            let faster = BodyStage::Velocities { most_linear: most, most_angular: most_turn };
            for stage in [faster, BodyStage::Places { h }] {
                run(stage, &bodies, &speeds, &states);
            }
            for i in 0..19 {
                let (mut state, sim) = (body(i), sim(i));
                if bodies.contains(&i) {
                    if state.flags & DYNAMIC != 0 {
                        let push = h * sim.inv_mass * (sim.mass * gravity + sim.force);
                        state.v = state.v * (1.0 / (1.0 + h * sim.linear_damping)) + push;
                        state.w = state.w * (1.0 / (1.0 + h * sim.angular_damping)) + h * sim.inv_i * sim.torque;
                        state.w = state.w.clamp(-most_turn, most_turn);
                        if length_squared(state.v) > most * most {
                            state.v *= most / length_squared(state.v).sqrt();
                        }
                    }
                    state.dp += h * state.v;
                    state.dq = integrate_rotation(state.dq, h * state.w);
                }
                assert_eq!(states[i as usize].load(), state, "{i} of {count}");
            }
        }
    }

    #[test]
    fn linear_speed_clamp_preserves_direction_when_squared_speed_overflows() {
        let most = 400.0;
        let most_turn = 90.0;
        let cases = [
            (V2::new(1.67e20, 0.0), V2::new(most, 0.0)),
            (V2::new(-3e38, 3e38), V2::new(-most / 2.0_f32.sqrt(), most / 2.0_f32.sqrt())),
            (V2::new(0.0, -3e38), V2::new(0.0, -most)),
            (V2::new(1e20, 2e20), V2::new(most / 5.0_f32.sqrt(), 2.0 * most / 5.0_f32.sqrt())),
        ];
        let bodies = [0, 1, 2, 3];
        let mut speeds = [Speeds::default()];
        for lane in 0..LANES {
            speeds[0].damping.0[lane] = 1.0;
            speeds[0].turn_damping.0[lane] = 1.0;
        }
        let stage = BodyStage::Velocities { most_linear: most, most_angular: most_turn };
        let initial = |i: usize| BodyState { v: cases[i].0, flags: AWAKE | DYNAMIC, ..BodyState::default() };

        let states: Vec<_> = (0..LANES).map(|i| SharedState::from(initial(i))).collect();
        run(stage, &bodies, &speeds, &states);
        for (i, &(_, expected)) in cases.iter().enumerate() {
            let v = states[i].load().v;
            assert!(
                (v.x - expected.x).abs() < 1e-3 && (v.y - expected.y).abs() < 1e-3,
                "run lane {i}: got {v:?}, expected {expected:?}"
            );
        }

        let shared: Vec<_> = (0..LANES).map(|i| SharedState::from(initial(i))).collect();
        let mut local: Vec<_> = shared.iter().map(|s| LocalState { motion: s.motion(), place: s.place() }).collect();
        run_local(stage, &bodies, &speeds, &shared, &mut local);
        for (i, &(_, expected)) in cases.iter().enumerate() {
            let v = V2::new(local[i].motion.0[0], local[i].motion.0[1]);
            assert!(
                (v.x - expected.x).abs() < 1e-3 && (v.y - expected.y).abs() < 1e-3,
                "run_local lane {i}: got {v:?}, expected {expected:?}"
            );
        }
    }
}
