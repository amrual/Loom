use super::{
    FillBlur,
    motion::{Blended, Pace, Track},
    shader::{Shader, ShaderArguments, ShaderInstance, ShaderPass},
};
use loom_motion::{Curve, CurveKind, Spring};
use std::sync::Arc;

fn mixed<const N: usize>(from: [f32; N], to: [f32; N], by: f64) -> [f32; N] {
    std::array::from_fn(|at| from[at] + (to[at] - from[at]) * by as f32)
}

impl Blended for ShaderArguments {
    fn blended(self, to: Self, by: f64) -> Self {
        std::array::from_fn(|at| mixed(self[at], to[at], by))
    }
}

impl FillBlur {
    fn is_like(&self, other: &Self) -> bool {
        self.scale == other.scale && self.flags == other.flags
    }

    fn toward(self, to: Self, by: f64) -> Self {
        Self { radius: mixed(self.radius, to.radius, by), within: mixed(self.within, to.within, by), ..to }
    }
}

impl ShaderPass {
    fn is_like(&self, other: &Self) -> bool {
        let blurs = match (&self.blur, &other.blur) {
            (Some(own), Some(other)) => own.is_like(other),
            (own, other) => own.is_none() && other.is_none(),
        };
        blurs && self.name == other.name && self.scale == other.scale
    }

    fn toward(self, to: Self, by: f64) -> Self {
        let blur = self.blur.zip(to.blur).map(|(from, to)| from.toward(to, by));
        Self { arguments: self.arguments.blended(to.arguments, by), blur, ..to }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Passes {
    steps: Vec<ShaderPass>,
    blurs: Vec<FillBlur>,
}

impl Passes {
    fn of(shader: &Shader) -> Self {
        Self { steps: shader.passes.clone(), blurs: shader.blurs.clone() }
    }

    fn are_like(&self, shader: &Shader) -> bool {
        self.steps.len() == shader.passes.len()
            && self.blurs.len() == shader.blurs.len()
            && self.steps.iter().zip(&shader.passes).all(|(own, other)| own.is_like(other))
            && self.blurs.iter().zip(&shader.blurs).all(|(own, other)| own.is_like(other))
    }
}

impl Blended for Passes {
    fn blended(self, to: Self, by: f64) -> Self {
        Self {
            steps: self.steps.into_iter().zip(to.steps).map(|(from, to)| from.toward(to, by)).collect(),
            blurs: self.blurs.into_iter().zip(to.blurs).map(|(from, to)| from.toward(to, by)).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Instances(Option<Arc<[ShaderInstance]>>);

impl Instances {
    fn aligned(&self, target: &Self, speeds: &mut Vec<[f32; 11]>) -> Self {
        let (Some(old), Some(new)) = (&self.0, &target.0) else { return target.clone() };
        if old.len() == new.len() && old.iter().zip(new.iter()).all(|(a, b)| a.key == b.key && a.cell == b.cell && a.glyph == b.glyph) {
            return self.clone();
        }
        let keys: crate::hashing::Map<_, _> = old.iter().enumerate().filter_map(|(i, item)| Some((item.key.as_deref()?, i))).collect();
        let mut aligned = new.clone();
        let incoming = std::mem::take(speeds);
        for (index, item) in Arc::make_mut(&mut aligned).iter_mut().enumerate() {
            let source = match &item.key {
                Some(key) => keys.get(key.as_ref()).copied(),
                None => old.get(index).filter(|old| old.key.is_none()).map(|_| index),
            };
            if let Some(i) = source { item.values = old[i].values; }
            if !incoming.is_empty() {
                speeds.push(source.map_or([0.; 11], |i| incoming[i]));
            }
        }
        Self(Some(aligned))
    }
}

impl Blended for Instances {
    fn blended(self, mut to: Self, by: f64) -> Self {
        if let (Some(old), Some(new)) = (self.0, &mut to.0) {
            for (before, after) in old.iter().zip(Arc::make_mut(new)) {
                after.values = mixed(before.values, after.values, by);
            }
        }
        to
    }
}

fn spring(curve: Curve) -> Option<(Spring, f64)> {
    let CurveKind::Spring { mass, stiffness, damping, spring_duration } = curve.kind else { return None };
    if !(mass > 0. && stiffness > 0. && damping >= 0. && curve.duration > 0.) { return None; }
    let mass = mass.max(0.001);
    let scale = if spring_duration > 0. { spring_duration / curve.duration } else { 1. };
    let spring = Spring {
        response: std::f64::consts::TAU / (stiffness / mass).sqrt(),
        damping: (damping / (2. * (mass * stiffness).max(0.0001).sqrt())).min(1.),
    };
    (spring.response.is_finite() && spring.damping.is_finite() && scale.is_finite()).then_some((spring, scale))
}

pub(super) struct ShaderGlide {
    name: Arc<str>,
    arguments: Track<ShaderArguments>,
    passes: Track<Passes>,
    instances: Track<Instances>,
    speeds: Vec<[f32; 11]>,
    shown: (ShaderArguments, Passes, Instances),
    pub is_unseen: bool,
    pub is_stopped: bool,
}

impl ShaderGlide {
    pub fn new(shader: &Shader) -> Self {
        let passes = Passes::of(shader);
        Self {
            name: Arc::clone(&shader.name),
            arguments: Track::new(shader.arguments),
            passes: Track::new(passes.clone()),
            instances: Track::new(Instances(shader.instances.clone())),
            speeds: Vec::new(),
            shown: (shader.arguments, passes, Instances(shader.instances.clone())),
            is_unseen: false,
            is_stopped: false,
        }
    }

    fn sample_instances(&self, mut shown: Instances, now: f64, outgoing: Option<&mut Vec<[f32; 11]>>) -> Instances {
        if self.speeds.is_empty() && outgoing.is_none() { return shown; }
        let Some((from, curve, start)) = self.instances.origin() else { return shown };
        let Some((spring, scale)) = spring(curve) else { return shown };
        let elapsed = now - start - curve.delay;
        if elapsed < 0. {
            if let Some(outgoing) = outgoing { outgoing.extend_from_slice(&self.speeds); }
            return shown;
        }
        if !(elapsed >= 0. && elapsed < curve.duration) { return shown; }
        let (Some(from), Some(target), Some(items)) = (&from.0, &self.instances.target().0, &mut shown.0) else { return shown };
        let step = spring.step(elapsed * scale);
        let mut outgoing = outgoing;
        if let Some(outgoing) = &mut outgoing { outgoing.reserve(items.len()); }
        for (i, item) in Arc::make_mut(items).iter_mut().enumerate() {
            let initial = self.speeds.get(i).copied().unwrap_or([0.; 11]);
            let mut speeds = [0.; 11];
            for j in 0..11 {
                let goal = f64::from(target[i].values[j]);
                let distance = f64::from(from[i].values[j]) - goal;
                let (offset, speed) = step.apply(distance, f64::from(initial[j]) / scale);
                let value = (goal + offset) as f32;
                let speed = (speed * scale) as f32;
                if value.is_finite() && speed.is_finite() {
                    if initial[j] != 0. { item.values[j] = value; }
                    speeds[j] = speed;
                }
            }
            if let Some(outgoing) = &mut outgoing { outgoing.push(speeds); }
        }
        shown
    }

    pub fn aim(&mut self, shader: &Shader, pace: Option<Pace>, stands: bool, now: f64, tail: f64) {
        if stands || self.is_unseen || self.name != shader.name {
            *self = Self::new(shader);
            return;
        }
        let turns = pace.filter(|_| self.passes.target().are_like(shader));
        let target = Instances(shader.instances.clone());
        let instances = if let Some(pace) = pace.filter(|_| self.instances.target() != &target) {
            let mut speeds = Vec::new();
            let current = self.sample_instances(self.instances.value(now), now, Some(&mut speeds));
            let current = current.aligned(&target, &mut speeds);
            if spring(pace.curve).is_some() && speeds.iter().flatten().any(|&speed| speed != 0.) {
                self.instances = Track::with_motion(current, target, pace);
                self.speeds = speeds;
                self.sample_instances(self.instances.value(now), now, None)
            } else {
                self.instances = Track::new(current);
                self.speeds.clear();
                self.instances.aim_after(target, Some(pace), false, now, tail)
            }
        } else {
            let instances = self.instances.aim_after(target, pace, false, now, tail);
            if self.instances.origin().is_none() { self.speeds.clear(); }
            self.sample_instances(instances, now, None)
        };
        self.shown = (
            self.arguments.aim_after(shader.arguments, pace.filter(|_| shader.animates_arguments), false, now, tail),
            self.passes.aim_after(Passes::of(shader), turns, false, now, tail),
            instances,
        );
    }

    pub fn look(&mut self, now: f64) {
        let instances = self.sample_instances(self.instances.value(now), now, None);
        self.shown = (self.arguments.value(now), self.passes.value(now), instances);
    }

    pub fn runs(&self) -> bool {
        self.arguments.runs() || self.passes.runs() || self.instances.runs()
    }

    pub fn only_arguments(&self) -> bool {
        self.arguments.runs() && !self.passes.runs() && !self.instances.runs()
    }

    pub fn argument_end(&self) -> Option<f64> {
        self.arguments.origin().map(|(_, curve, start)| start + (curve.delay + curve.duration))
    }

    pub fn move_on(&mut self, by: f64) {
        self.arguments.move_on(by);
        self.passes.move_on(by);
        self.instances.move_on(by);
    }

    pub fn dress(&self, shader: &mut Shader) {
        let (arguments, Passes { steps, blurs }, Instances(instances)) = &self.shown;
        shader.instances.clone_from(instances);
        shader.arguments = *arguments;
        shader.passes.clone_from(steps);
        shader.blurs.clone_from(blurs);
        shader.glides = self.runs() && !self.is_stopped;
    }
}

#[test]
fn reordered_shader_instances_keep_their_spring_velocity() {
    use super::{effects::Fields, theme::Theme, timing::MotionLimits};
    use crate::{binary::Constants, layout::tree::Kind, session::Input, values::{Arena, Values}};

    let constants = Constants::default();
    let mut arena = Arena::default();
    let record = Input::Record(&[
        ("value", Input::Text("quad")), ("fill", Input::Bool(true)),
        ("instances", Input::List(&[
            Input::Record(&[("key", Input::Text("a")), ("x", Input::Int(0))]),
            Input::Record(&[("key", Input::Text("b")), ("x", Input::Int(50))]),
        ])),
    ]).value(&constants, &mut arena).unwrap();
    let fields = Fields { values: Values { constants: &constants, arena: &arena }, record };
    let mut shader = Shader::read(&fields, record, Kind::Rect, &mut Theme::standard(false), &MotionLimits::TRUSTED)
        .unwrap().unwrap();
    let mut glide = ShaderGlide::new(&shader);
    let mut delayed = ShaderGlide::new(&shader);
    let mut at_target = ShaderGlide::new(&shader);
    let curve = loom_motion::Curve::spring(0.3, 0.2, 0.);
    assert!(!glide.runs());
    Arc::make_mut(shader.instances.as_mut().unwrap())[0].values[0] = 100.;
    glide.aim(&shader, Some(Pace::new(curve, 0.)), false, 0., 0.);
    delayed.aim(&shader, Some(Pace::new(curve, 0.)), false, 0., 0.);
    at_target.aim(&shader, Some(Pace::new(curve, 0.)), false, 0., 0.);
    assert!(glide.runs());
    let frame = 1. / 60.;
    for step in 1..=6 {
        glide.look(f64::from(step) * frame);
    }
    let shown = glide.shown.2.0.as_ref().unwrap();
    let mid = shown[0].values[0];
    assert!(mid > 5. && mid < 100.);
    assert_eq!(shown[1].values[0], 50.);
    let next = Arc::make_mut(shader.instances.as_mut().unwrap());
    next.swap(0, 1);
    next[0].values[0] = 40.;
    next[1].values[0] = 20.;
    let now = 6. * frame;
    let mut at_current_position = shader.clone();
    let instances = Arc::make_mut(at_current_position.instances.as_mut().unwrap());
    instances[0].values[0] = 50.;
    instances[1].values[0] = mid;
    at_target.aim(&at_current_position, Some(Pace::new(curve, now)), false, now, 0.);
    assert!(at_target.runs());
    assert_eq!(at_target.shown.2.0.as_ref().unwrap()[1].values[0], mid);
    at_target.look(now + frame);
    assert!(at_target.shown.2.0.as_ref().unwrap()[1].values[0] > mid);
    let waiting = loom_motion::Curve::spring(0.3, 0.2, 0.5);
    delayed.aim(&shader, Some(Pace::new(waiting, now)), false, now, 0.);
    delayed.look(now + frame);
    assert_eq!(delayed.shown.2.0.as_ref().unwrap()[1].values[0], mid);
    let mut revised = shader.clone();
    Arc::make_mut(revised.instances.as_mut().unwrap())[0].values[0] = 45.;
    delayed.aim(&revised, Some(Pace::new(curve, now + frame)), false, now + frame, 0.);
    delayed.look(now + 2. * frame);
    glide.aim(&shader, Some(Pace::new(curve, now)), false, now, 0.);
    let reordered = glide.shown.2.0.as_ref().unwrap();
    assert_eq!(reordered[1].values[0], mid);
    assert_eq!(reordered[0].values[0], 50.);
    glide.look(now + frame);
    let moved = glide.shown.2.0.as_ref().unwrap()[1].values[0];
    assert!(moved > mid, "the next frame should still move forward: {mid} -> {moved}");
    assert_eq!(delayed.shown.2.0.as_ref().unwrap()[1].values[0], moved);
    let spring = Spring { response: 0.3, damping: 0.8 };
    let (_, velocity) = spring.step(now).apply(-100., 0.);
    let (offset, _) = spring.step(frame).apply(f64::from(mid) - 20., velocity);
    assert!((f64::from(moved) - (20. + offset)).abs() < 0.0001);
    glide.aim(&shader, Some(Pace::new(curve, now + frame)), false, now + frame, 0.);
    assert_eq!(glide.shown.2.0.as_ref().unwrap()[1].values[0], moved);
    assert!(glide.shown.2.0.as_ref().unwrap()[0].values[0] < 50.);
    let linear = loom_motion::Curve::named("linear", 1., 0.5);
    delayed.aim(&shader, Some(Pace::new(linear, now + 2. * frame)), false, now + 2. * frame, 0.);
    assert!(delayed.speeds.is_empty());
    delayed.aim(&revised, Some(Pace::new(curve, now + 3. * frame)), false, now + 3. * frame, 0.);
    delayed.look(now + 4. * frame);
    assert!(delayed.shown.2.0.as_ref().unwrap()[1].values[0] < moved);
    glide.look(now + 241. * frame);
    let settled = glide.shown.2.0.as_ref().unwrap();
    assert_eq!((settled[0].values[0], settled[1].values[0]), (40., 20.));
    glide.aim(&shader, Some(Pace::new(curve, now + 241. * frame)), false, now + 241. * frame, 0.);
    assert!(!glide.runs());
    assert!(glide.speeds.is_empty());

    let next = Arc::make_mut(shader.instances.as_mut().unwrap());
    next.swap(0, 1);
    next[0].values[0] = 0.;
    next[1].values[0] = 50.;
    let linear = loom_motion::Curve::named("linear", 1., 0.);
    glide.aim(&shader, Some(Pace::new(linear, 5.)), false, 5., 0.);
    glide.look(5.5);
    let half = glide.shown.2.0.as_ref().unwrap();
    assert_eq!((half[0].values[0], half[1].values[0]), (10., 45.));
    glide.aim(&shader, Some(Pace::new(linear, 6.1)), false, 6.1, 0.);
    assert_eq!(glide.shown.2.0, shader.instances);
    assert!(!glide.runs());
}

#[test]
fn retargeted_shader_instances_follow_keys_and_keep_the_new_glyph_and_cell() {
    let item = |key: &str, position, cell| ShaderInstance {
        key: Some(Arc::from(key)), values: [position; 11], cell, glyph: Some(Arc::from(format!("glyph{cell}"))),
    };
    let first = Instances(Some(Arc::from([item("a", 0., 1), item("b", 10., 2)])));
    let next = Instances(Some(Arc::from([item("b", 20., 3), item("c", 40., 4), item("a", 30., 5)])));
    let curve = loom_motion::Curve::named("linear", 1., 0.);
    let mut track = Track::new(first.aligned(&next, &mut Vec::new()));
    track.aim(next, Some(Pace::new(curve, 0.)), false, 0.);
    let midpoint = track.value(0.5);
    assert_eq!(midpoint.0.as_deref().unwrap(), &[item("b", 15., 3), item("c", 40., 4), item("a", 15., 5)]);
    let last = Instances(Some(Arc::from([item("a", 5., 1)])));
    track = Track::new(midpoint.aligned(&last, &mut Vec::new()));
    track.aim(last.clone(), Some(Pace::new(curve, 0.5)), false, 0.5);
    assert_eq!(track.value(1.).0.as_deref().unwrap(), &[item("a", 10., 1)]);
    assert_eq!(track.value(1.5), last);
}

#[test]
fn blend_and_pass_shape_rules() {
    let mut from = ShaderArguments::default();
    let mut to = ShaderArguments::default();
    from[0] = [0.0, 10.0, 20.0, 30.0];
    to[0] = [10.0, 20.0, 30.0, 40.0];
    assert_eq!(from.blended(to, 0.5)[0], [5.0, 15.0, 25.0, 35.0]);

    let blur_a = ShaderPass {
        name: None,
        arguments: ShaderArguments::default(),
        scale: [1.0, 1.0],
        pointer: None,
        blur: Some(FillBlur { radius: [0.005, 0.005], scale: [1.0, 1.0], flags: 0, within: [0.0; 4] }),
    };
    let blur_b = ShaderPass {
        blur: Some(FillBlur { radius: [4.0, 4.0], scale: [1.0, 1.0], flags: 0, within: [0.0; 4] }),
        ..blur_a.clone()
    };
    let swap = ShaderPass {
        name: Some(Arc::from("swap")),
        arguments: ShaderArguments::default(),
        scale: [1.0, 1.0],
        pointer: None,
        blur: None,
    };
    assert!(blur_a.is_like(&blur_b));
    assert!(swap.is_like(&swap));
    assert!(!blur_a.is_like(&swap));
}

#[test]
fn spring_handles_invalid_and_extreme_frame_times() {
    let defaults = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let mut end_values = defaults;
    end_values[0] = 24.0;
    let start = Instances(Some(Arc::from([ShaderInstance { key: None, values: defaults, cell: 0, glyph: None }])));
    let end = Instances(Some(Arc::from([ShaderInstance { key: None, values: end_values, cell: 0, glyph: None }])));
    let curve = loom_motion::Curve::spring(0.3, 0.2, 0.0);
    let mut track = Track::new(start.clone());
    track.aim(end.clone(), Some(Pace::new(curve, 0.0)), false, 0.0);
    for invalid in [f64::NAN, -1.0] {
        assert_eq!(track.value(invalid), start);
    }
    assert_eq!(track.value(f64::INFINITY), end);
    assert_eq!(track.value(f64::from(f32::MAX)), end);
    assert_eq!(track.aim(end.clone(), None, false, f64::from(f32::MAX)), end);
    assert!(!track.runs());
}
