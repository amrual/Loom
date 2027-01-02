#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Budget {
    pub bodies: usize,
    pub joints: usize,
    pub particles: usize,
    pub containers: usize,
    pub seconds: f64,
    pub fps: f64,
    pub milliseconds: f64,
    pub slow_frames: usize,
    pub steps: usize,
    pub hz: f64,
    pub moving: usize,
    pub fixed: usize,
    pub game_fps: f64,
    pub game_hz: f64,
    pub game_steps: usize,
    pub cpu: f64,
    pub over_seconds: usize,
    pub idle: f64,
    pub sprites: usize,
    pub pixels: usize,
    pub frames: usize,
    pub games: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Input {
    pub actions: u64,
    pub focused: bool,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Pause {
    #[default]
    None,
    Focus,
    Idle,
    Cpu,
    Limit,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub runs: usize,
    pub refused: usize,
    pub seconds: f64,
    pub cpu: f64,
    pub frames: usize,
    pub steps: usize,
    pub pause: Pause,
}

#[derive(Default)]
struct Run {
    pub stats: Stats,
    actions: Option<u64>,
    milliseconds: f64,
    slow_frames: usize,
    idle: f64,
    window: f64,
    over_seconds: usize,
}

impl Run {
    fn admit(&mut self, input: Input, game: bool) -> bool {
        if !input.visible {
            return false;
        }
        if game && !input.focused {
            if self.stats.pause == Pause::None {
                self.stats.pause = Pause::Focus;
            }
            return false;
        }
        let fresh = self.actions != Some(input.actions);
        if !fresh && !matches!(self.stats.pause, Pause::Focus | Pause::None) {
            self.stats.refused = self.stats.refused.saturating_add(1);
            return false;
        }
        if game && self.actions.is_some() && self.stats.pause == Pause::None {
            return true;
        }
        if fresh || self.stats.pause == Pause::Focus {
            let new_run = self.actions.is_none() || self.stats.pause != Pause::Focus;
            *self = Self {
                actions: Some(input.actions),
                stats: Stats {
                    runs: self.stats.runs.saturating_add(usize::from(new_run)),
                    refused: self.stats.refused,
                    ..Stats::default()
                },
                ..Self::default()
            };
        }
        true
    }

    fn account(
        &mut self,
        budget: &Budget,
        game: bool,
        actions: u64,
        elapsed: f64,
        steps: usize,
        ms: f64,
    ) -> Pause {
        let dt = elapsed.clamp(0., 0.25);
        let stats = &mut self.stats;
        stats.frames = stats.frames.saturating_add(1);
        stats.steps = stats.steps.saturating_add(steps);
        stats.seconds += dt;
        self.milliseconds += ms;
        if game {
            if self.actions != Some(actions) {
                self.actions = Some(actions);
                self.idle = 0.;
            } else {
                self.idle += dt;
            }
            self.window += dt;
            if self.window >= 1. {
                stats.cpu = self.milliseconds / self.window;
                self.over_seconds = if stats.cpu > budget.cpu {
                    self.over_seconds + 1
                } else {
                    0
                };
                self.milliseconds = 0.;
                self.window = 0.;
            }
            if self.over_seconds >= budget.over_seconds {
                stats.pause = Pause::Cpu;
            } else if self.idle >= budget.idle {
                stats.pause = Pause::Idle;
            }
        } else {
            self.slow_frames = if ms > budget.milliseconds {
                self.slow_frames + 1
            } else {
                0
            };
            if stats.seconds >= budget.seconds
                || stats.frames as f64 >= (budget.seconds * budget.fps).ceil() + 2.
                || stats.steps as f64 >= (budget.seconds * budget.hz).ceil()
                || self.milliseconds >= budget.seconds * budget.fps * budget.milliseconds
                || self.slow_frames >= budget.slow_frames
            {
                stats.pause = Pause::Limit;
            }
        }
        stats.pause
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin() -> Budget {
        Budget {
            seconds: 2.,
            fps: 60.,
            hz: 120.,
            milliseconds: 4.,
            slow_frames: 8,
            cpu: 40.,
            over_seconds: 3,
            idle: 60.,
            ..Budget::default()
        }
    }

    fn present(actions: u64) -> Input {
        Input {
            actions,
            focused: true,
            visible: true,
        }
    }

    #[test]
    fn first_run_and_direct_input_each_buy_one_bounded_run() {
        let mut run = Run::default();
        let limits = plugin();
        assert!(run.admit(present(0), false));
        for _ in 0..6 {
            assert_eq!(run.account(&limits, false, 0, 0.25, 4, 1.), Pause::None);
        }
        assert!(run.admit(present(1), false));
        assert_eq!(run.stats.seconds, 0.);
        assert_eq!(run.stats.runs, 2);
        for _ in 0..7 {
            assert!(run.admit(present(1), false));
            assert_eq!(run.account(&limits, false, 1, 0.25, 4, 1.), Pause::None);
        }
        assert_eq!(run.account(&limits, false, 1, 0.25, 4, 1.), Pause::Limit);
        assert!(!run.admit(
            Input {
                visible: false,
                ..present(1)
            },
            false
        ));
        assert!(!run.admit(present(1), false));
        assert_eq!(run.stats.refused, 1);
        assert!(run.admit(present(2), false));
        assert_eq!(run.stats.runs, 3);
    }

    #[test]
    fn each_time_step_frame_and_cpu_limit_stops_a_run() {
        for (count, dt, steps, cost) in [
            (8, 1., 1, 1.),
            (60, 0.01, 4, 1.),
            (122, 0.001, 0, 1.),
            (8, 0.01, 1, 4.1),
            (120, 0.001, 1, 4.),
        ] {
            let mut run = Run::default();
            assert!(run.admit(present(0), false));
            for i in 1..=count {
                let reason = run.account(&plugin(), false, 0, dt, steps, cost);
                assert_eq!(reason, if i < count { Pause::None } else { Pause::Limit });
            }
            assert!(!run.admit(present(0), false));
        }
    }

    #[test]
    fn eight_consecutive_slow_frames_end_only_the_current_run() {
        for scale in [1., 16.] {
            let mut limits = plugin();
            limits.milliseconds *= scale;
            let mut run = Run::default();
            assert!(run.admit(present(0), false));
            for frame in 1..=8 {
                let reason = run.account(&limits, false, 0, 1. / 30., 4, limits.milliseconds + 1.);
                assert_eq!(reason, if frame < 8 { Pause::None } else { Pause::Limit });
            }
            assert!(!run.admit(present(0), false));
            assert!(run.admit(present(1), false));
            assert_eq!(run.stats.pause, Pause::None);
        }
    }

    #[test]
    fn three_expensive_seconds_freeze_a_game_until_input() {
        for scale in [1., 16.] {
            let mut limits = plugin();
            limits.cpu *= scale;
            let mut run = Run::default();
            assert!(run.admit(present(0), true));
            for _ in 0..105 {
                if run.account(&limits, true, 0, 1. / 30., 2, 15. * scale) == Pause::Cpu {
                    break;
                }
            }
            assert_eq!(run.stats.pause, Pause::Cpu);
            assert!(run.stats.cpu > limits.cpu);
            assert!(!run.admit(present(0), true));
            assert!(run.admit(present(1), true));
        }
    }

    #[test]
    fn game_focus_resumes_without_granting_idle_or_cpu_credit() {
        let mut run = Run::default();
        let limits = plugin();
        let unfocused = Input {
            focused: false,
            ..present(0)
        };
        assert!(run.admit(present(0), true));
        assert!(!run.admit(unfocused, true));
        assert_eq!(run.stats.pause, Pause::Focus);
        assert!(run.admit(present(0), true));
        assert_eq!(run.stats.runs, 1);
        for i in 1..=12 {
            let reason = run.account(&limits, true, 0, 0.25, 2, 10.1);
            assert_eq!(reason, if i < 12 { Pause::None } else { Pause::Cpu });
        }
        assert!(!run.admit(unfocused, true));
        assert!(!run.admit(present(0), true));
        assert!(run.admit(present(1), true));
        for _ in 0..239 {
            assert_eq!(run.account(&limits, true, 1, 0.25, 2, 1.), Pause::None);
        }
        assert!(run.admit(present(2), true));
        assert_eq!(run.account(&limits, true, 2, 0.25, 2, 1.), Pause::None);
        for i in 1..=240 {
            let reason = run.account(&limits, true, 2, 0.25, 2, 1.);
            assert_eq!(reason, if i < 240 { Pause::None } else { Pause::Idle });
        }
        assert!(!run.admit(present(2), true));
        assert!(run.admit(present(3), true));
    }
}

use super::{Config, Simulation, Simulations};
use crate::identity::InstanceId;
use loom_physics_2d::types::BodyType;

pub(super) struct Surface {
    pub limits: Budget,
    input: Input,
    runs: [Run; 2],
}

#[derive(Default)]
pub(super) struct Room {
    pub moving: usize,
    pub fixed: usize,
    pub total: usize,
    pub statics: usize,
    pub interval: f64,
    pub sprite: bool,
    pub refused: usize,
}

#[derive(Default)]
pub(super) struct Charge {
    seconds: f64,
    steps: usize,
    milliseconds: f64,
}

impl Charge {
    pub fn record(&mut self, seconds: f64, steps: i64, start: std::time::Instant) {
        self.seconds = self.seconds.max(seconds);
        self.steps = self.steps.max(steps as usize);
        self.milliseconds += start.elapsed().as_secs_f64() * 1000.;
    }
}

impl Budget {
    pub(super) fn apply(&self, config: &mut Config) {
        config.continuous &= self.games;
        let hz = if config.continuous {
            self.game_hz
        } else {
            self.hz
        };
        config.hz = config.hz.min(hz.max(1.) as i64);
        config.substeps = config.substeps.min(4);
        config.time_scale = config.time_scale.min(1.);
        config.limit = config.limit.min(self.bodies);
    }
}

impl Surface {
    pub(super) fn admit(&mut self, game: bool) -> bool {
        self.runs[usize::from(game)].admit(self.input, game)
    }

    pub(super) fn blocked(&self, game: bool) -> bool {
        let run = &self.runs[usize::from(game)];
        !self.input.visible
            || game && !self.input.focused
            || run.actions == Some(self.input.actions)
                && !matches!(run.stats.pause, Pause::None | Pause::Focus)
    }
}

impl Simulations {
    pub(in crate::display::scene) fn sprite_clock(&self, id: InstanceId) -> Option<(f64, bool)> {
        self.surface.as_ref()?;
        let sim = self
            .worlds
            .values()
            .find(|s| s.members.contains_key(&id))
            .or_else(|| self.worlds.get(&self.order[..self.drawn].first().copied().or(self.primary)?))?;
        Some((
            sim.clock.time(),
            !sim.blocked && !sim.config.paused && sim.config.time_scale > 0.,
        ))
    }

    pub(in crate::display::scene) fn sprite_speed(&self, container: Option<InstanceId>, timed: bool) -> f32 {
        match container.and_then(|id| self.worlds.get(&id)) {
            Some(sim) if sim.blocked || sim.config.paused => 0.,
            Some(sim) if !timed => sim.clock.time_scale() as f32,
            _ => 1.,
        }
    }

    pub(in crate::display::scene) fn animate_sprite(&mut self, id: InstanceId) {
        let world = self
            .worlds
            .iter()
            .find(|(_, s)| s.members.contains_key(&id))
            .map(|(&id, _)| id)
            .or_else(|| self.order[..self.drawn].first().copied())
            .or(self.primary);
        if let Some(world) = world
            && let Some(room) = self.worlds.get_mut(&world).and_then(|s| s.room.as_mut())
        {
            room.sprite = true;
        }
    }

    pub(super) fn room(&self, id: InstanceId, config: &Config) -> Option<Room> {
        let b = &self.surface.as_ref()?.limits;
        let mut room = Room {
            moving: if config.continuous {
                b.moving
            } else {
                b.bodies
            },
            fixed: if config.continuous { b.fixed } else { b.bodies },
            total: b.bodies,
            interval: 1. / if config.continuous { b.game_fps } else { b.fps }.max(1.),
            sprite: false,
            refused: 0,
            statics: self.worlds.get(&id).map_or(0, |sim| sim.count_types().1),
        };
        for (&other, sim) in &self.worlds {
            if other == id {
                continue;
            }
            let (moving, fixed) = sim.count_types();
            room.moving = room.moving.saturating_sub(moving);
            room.fixed = room.fixed.saturating_sub(fixed);
            room.total = room.total.saturating_sub(moving + fixed);
        }
        Some(room)
    }

    pub(super) fn admit(&mut self, id: InstanceId) -> bool {
        let Some(surface) = &mut self.surface else {
            return true;
        };
        let Some(sim) = self.worlds.get_mut(&id) else {
            return false;
        };
        sim.blocked = !surface.admit(sim.config.continuous);
        !sim.blocked
    }

    pub(super) fn account(&mut self, charges: [Charge; 2]) {
        let Some(surface) = &mut self.surface else {
            return;
        };
        for (i, charge) in charges.into_iter().enumerate() {
            if charge.seconds <= 0. {
                continue;
            }
            let game = i == 1;
            let pause = surface.runs[i].account(
                &surface.limits,
                game,
                surface.input.actions,
                charge.seconds,
                charge.steps,
                charge.milliseconds,
            );
            if pause == Pause::None {
                continue;
            }
            for sim in self
                .worlds
                .values_mut()
                .filter(|s| s.config.continuous == game)
            {
                sim.blocked = true;
                sim.confetti.clear();
                sim.end_letters();
                sim.release_grab();
            }
            self.changed = true;
        }
    }

    fn set_budget(&mut self, limits: Option<Budget>, input: Input) -> bool {
        if self.surface.as_ref().map(|s| s.limits) != limits {
            for sim in self.worlds.values_mut() {
                sim.release_maps();
            }
            self.worlds.clear();
            self.order.clear();
            self.primary = None;
            self.drawn = 0;
            self.surface = limits.map(|limits| {
                Box::new(Surface {
                    limits,
                    input,
                    runs: Default::default(),
                })
            });
        } else if let Some(surface) = &mut self.surface {
            if surface.input == input {
                return false;
            }
            surface.input = input;
            for sim in self.worlds.values_mut() {
                let game = sim.config.continuous;
                sim.blocked = surface.blocked(game);
                if game && !input.focused || sim.active() {
                    sim.blocked = !surface.admit(game);
                }
            }
        } else {
            return false;
        }
        self.changed = true;
        true
    }
}

impl Simulation {
    fn count_types(&self) -> (usize, usize) {
        let fixed = self.room.as_ref().map_or_else(
            || {
                self.members
                    .values()
                    .filter(|m| m.body.kind == BodyType::Static)
                    .count()
            },
            |room| room.statics,
        );
        (self.members.len() - fixed + self.letter_count(), fixed)
    }

    pub(super) fn admits_body(&self, kind: BodyType) -> bool {
        let Some(room) = &self.room else { return true };
        let (moving, fixed) = self.count_types();
        if moving + fixed >= room.total {
            return false;
        }
        if kind == BodyType::Static {
            fixed < room.fixed
        } else {
            moving < room.moving
        }
    }
}

impl crate::display::Scene {
    pub(in crate::display) fn has_physics_budget(&self) -> bool {
        self.game_pictures.limit.is_some()
    }

    pub(crate) fn set_physics_budget(&mut self, limits: Option<Budget>, input: Input) -> bool {
        if limits.is_none() && std::sync::LazyLock::get(&self.simulations).is_none() {
            return false;
        }
        let Ok(mut sims) = self.simulations.lock() else {
            return false;
        };
        if sims.surface.as_ref().map(|s| s.limits) != limits {
            self.game_pictures = Default::default();
            self.game_pictures.limit = limits.map(|b| {
                let caps = loom_scene_2d::SpriteBudget {
                    sprites: b.sprites,
                    pixels: b.pixels,
                    frames: b.frames,
                };
                Box::new(super::super::game_art::pictures::SpriteLimit::new(caps))
            });
        }
        sims.set_budget(limits, input)
    }

    pub fn physics_run(&self, game: bool) -> Option<Stats> {
        Some(self.existing_physics()?.surface.as_ref()?.runs[usize::from(game)].stats)
    }
}

#[derive(Default)]
pub struct Usage {
    pub bodies: usize,
    pub moving: usize,
    pub joints: usize,
    pub particles: usize,
    pub hz: i64,
    pub max_steps: i64,
    pub substeps: i32,
    pub fps: f64,
    pub worlds: usize,
    pub awake: usize,
    pub steps: usize,
    pub sprites: usize,
    pub steering: usize,
    pub gliding: usize,
    pub left: usize,
    pub games: usize,
    pub reads: usize,
    pub refused: usize,
    pub running: bool,
    pub paused: bool,
    pub continuous: bool,
}

impl crate::display::Scene {
    pub fn physics_usage(&self) -> Option<Usage> {
        let mut used = Usage { sprites: self.sprites.len(), ..Usage::default() };
        let Some(shared) = std::sync::LazyLock::get(&self.simulations) else {
            return Some(used);
        };
        let sims = shared.lock().ok()?;
        used.worlds = sims.worlds.len();
        used.reads = sims.reads;
        for sim in sims.worlds.values() {
            let (moving, fixed) = sim.count_types();
            used.bodies += moving + fixed;
            used.awake += sim.world.awake_body_count();
            used.running |= sim.active();
            used.left += sim.facing_left.values().filter(|&&left| left).count();
            used.games += usize::from(sim.config.continuous);
            for drive in sim.drives.values() {
                match drive {
                    super::movement::Drive::Glide { .. } => used.gliding += 1,
                    super::movement::Drive::Steer { .. } => used.steering += 1,
                }
            }
            used.refused += sim.room.as_ref().map_or(0, |room| room.refused);
            used.moving += moving;
            used.joints += sim.world.joint_count();
            used.particles += sim.confetti.count();
        }
        if let Some(sim) = sims.primary.and_then(|id| sims.worlds.get(&id)) {
            used.fps = sim.room.as_ref().map_or(0., |room| 1. / room.interval);
            used.hz = sim.clock.hz();
            used.steps = sim.clock.steps() as usize;
            used.paused = sim.config.paused || sim.blocked && sim.room.is_none();
            used.continuous = sim.config.continuous;
            used.max_steps = sim.clock.max_steps();
            used.substeps = sim.config.substeps;
        }
        Some(used)
    }
}
