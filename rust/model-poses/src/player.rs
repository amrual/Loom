use crate::blend;
use crate::bounds::{higher, lower};
use crate::clip::Clip;
use crate::model::Model;
use loom_terrain_particles::rig::LocalPose;
use loom_terrain_particles::rig_math::{IDENTITY_MATRIX, Mat4};

const MAX_LAYERS: usize = 4;
const LONGEST_BLEND: f32 = 10.0;
const FASTEST: f32 = 20.0;
const SHORTEST_CLIP: f32 = 1e-6;

#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub clip: usize,
    pub weight: f32,
    pub joint: Option<usize>,
    pub sync: bool,
    pub looped: bool,
    pub additive: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    Mix,
    Replace,
    Add,
}

struct Blend<'a> {
    clip: &'a Clip,
    time: f32,
    weight: f32,
    joint: Option<usize>,
    mode: Mode,
}

#[derive(Clone, Copy, Debug)]
struct ActiveLayer {
    spec: Layer,
    time: f32,
}

#[derive(Clone, Copy, Debug)]
struct Moment {
    clip: usize,
    time: f32,
    looped: bool,
}

#[derive(Debug)]
enum Origin {
    Clip(Moment),
    Snapshot(Vec<LocalPose>, Vec<f32>),
}

#[derive(Debug)]
struct Crossfade {
    origin: Origin,
    duration: f32,
    elapsed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub clip: usize,
    pub from: f32,
    pub to: f32,
    pub looped: bool,
}

#[derive(Debug, Default)]
pub struct Scratch {
    local: Vec<LocalPose>,
    other: Vec<LocalPose>,
    offsets: Vec<LocalPose>,
    global: Vec<Mat4>,
    weights: Vec<f32>,
}

#[derive(Debug)]
pub struct Player {
    clip: Option<usize>,
    time: f32,
    looped: bool,
    speed: f32,
    playing: bool,
    crossfade: Option<Crossfade>,
    locomotion: Option<(usize, f32)>,
    layers: Vec<ActiveLayer>,
    weights: Vec<f32>,
    dirty: bool,
}

fn part(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn fit(value: f32, duration: f32, looped: bool) -> f32 {
    if duration <= SHORTEST_CLIP {
        0.0
    } else if !looped {
        higher(0.0, lower(duration, value))
    } else if (0.0..duration).contains(&value) {
        value
    } else {
        let rest = value % duration;
        if rest < 0.0 { rest + duration } else { rest }
    }
}

impl Span {
    pub fn crosses(self, time: f32, duration: f32) -> bool {
        if self.to >= self.from {
            if self.looped && self.to >= duration {
                self.to - self.from >= duration
                    || (time > self.from && time <= duration)
                    || (time >= 0. && time <= self.to % duration)
            } else {
                time > self.from && time <= self.to
            }
        } else if self.looped && self.to < 0. {
            self.from - self.to >= duration
                || (time >= 0. && time < self.from)
                || (time >= fit(self.to, duration, true) && time <= duration)
        } else {
            time >= self.to && time < self.from
        }
    }
}

impl Player {
    pub fn new(model: &Model) -> Self {
        Self {
            clip: None,
            time: 0.0,
            looped: true,
            speed: 1.0,
            playing: false,
            crossfade: None,
            locomotion: None,
            layers: Vec::new(),
            weights: model.layout.rest.clone(),
            dirty: true,
        }
    }

    pub fn clip(&self) -> Option<usize> {
        self.clip
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    pub fn is_looped(&self) -> bool {
        self.looped
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn is_finished(&self, model: &Model) -> bool {
        let end = self.clip.and_then(|clip| model.duration(clip)).filter(|_| !self.looped);
        end.is_some_and(|end| if self.speed < 0. { self.time <= 0. } else { self.time >= end })
    }

    pub fn is_blending(&self) -> bool {
        self.crossfade.is_some()
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_active(&self, model: &Model) -> bool {
        self.playing && self.clip.is_some() && self.speed != 0.0
            || self.is_blending()
            || self.layers.iter().any(|layer| {
                let rate = self.rate(layer);
                let duration = model.duration(layer.spec.clip).unwrap_or_default();
                let moves = layer.spec.looped
                    || if rate > 0.0 {
                        layer.time < duration
                    } else {
                        layer.time > 0.0
                    };
                layer.spec.weight > 0.0
                    && !layer.spec.sync
                    && rate != 0.0
                    && duration > SHORTEST_CLIP
                    && moves
            })
    }

    fn rate(&self, layer: &ActiveLayer) -> f32 {
        if layer.spec.additive { 1.0 } else { self.speed }
    }

    pub fn play(
        &mut self,
        model: &Model,
        clip: usize,
        looped: bool,
        blend: f32,
        speed: Option<f32>,
        start: Option<f32>,
    ) {
        let Some(next) = model.duration(clip) else {
            return;
        };
        let blend = if blend.is_finite() {
            blend.clamp(0.0, LONGEST_BLEND)
        } else {
            0.0
        };
        self.crossfade = self.clip.filter(|_| blend > 1e-4).map(|current| Crossfade {
            origin: if self.is_blending() {
                let mut scratch = Scratch::default();
                scratch.fit(model);
                self.base_pose(model, &mut scratch);
                self.base_weights(model, &mut scratch.weights);
                Origin::Snapshot(scratch.local, self.weights.clone())
            } else {
                Origin::Clip(Moment {
                    clip: current,
                    time: self.time,
                    looped: self.looped,
                })
            },
            duration: blend,
            elapsed: 0.0,
        });
        if let Some(speed) = speed.filter(|speed| speed.is_finite()) {
            self.speed = speed.clamp(-FASTEST, FASTEST);
        }
        self.clip = Some(clip);
        self.looped = looped;
        self.time = start
            .filter(|start| start.is_finite())
            .map_or(0.0, |start| fit(start, next, looped));
        self.playing = true;
        self.dirty = true;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.dirty |= self.crossfade.take().is_some();
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(-FASTEST, FASTEST);
        }
    }

    pub fn set_time(&mut self, model: &Model, time: f32) {
        if !time.is_finite() {
            return;
        }
        self.time = match self.clip {
            Some(clip) => fit(time, model.duration(clip).unwrap_or_default(), self.looped),
            None => higher(0.0, time),
        };
        self.dirty = true;
    }

    pub fn set_locomotion(&mut self, model: &Model, clip: Option<usize>, weight: f32) {
        let next = clip
            .filter(|&clip| model.duration(clip).is_some())
            .map(|clip| (clip, part(weight)));
        let same = match (self.locomotion, next) {
            (Some((a, x)), Some((b, y))) => a == b && (x - y).abs() <= 1e-5,
            (a, b) => a == b,
        };
        if !same {
            self.locomotion = next;
            self.dirty = true;
        }
    }

    pub fn set_layers(&mut self, model: &Model, layers: &[Layer]) {
        let mut next: Vec<ActiveLayer> = Vec::with_capacity(layers.len().min(MAX_LAYERS));
        for spec in layers
            .iter()
            .filter(|spec| model.duration(spec.clip).is_some())
            .take(MAX_LAYERS)
        {
            let same = self
                .layers
                .iter()
                .find(|layer| layer.spec.clip == spec.clip);
            next.push(ActiveLayer {
                spec: Layer {
                    weight: part(spec.weight),
                    ..*spec
                },
                time: same.map_or(0.0, |layer| layer.time),
            });
        }
        let key = |layer: &ActiveLayer| {
            let spec = layer.spec;
            (spec.clip, spec.joint, spec.sync, spec.looped, spec.additive)
        };
        if next.iter().map(key).eq(self.layers.iter().map(key)) {
            for (layer, next) in self.layers.iter_mut().zip(next) {
                self.dirty |= layer.spec.weight != next.spec.weight;
                layer.spec.weight = next.spec.weight;
            }
        } else {
            self.layers = next;
            self.dirty = true;
        }
    }

    pub fn advance(&mut self, model: &Model, dt: f32) -> Option<Span> {
        if !(dt > 0.0 && dt.is_finite()) {
            return None;
        }
        let speed = self.speed;
        let duration = |clip: usize| model.duration(clip).unwrap_or_default();
        for layer in self
            .layers
            .iter_mut()
            .filter(|layer| !layer.spec.sync && layer.spec.weight > 0.0)
        {
            let rate = if layer.spec.additive { 1.0 } else { speed };
            let next = fit(
                layer.time + dt * rate,
                duration(layer.spec.clip),
                layer.spec.looped,
            );
            self.dirty |= next != layer.time;
            layer.time = next;
        }
        if let Some(fade) = &mut self.crossfade {
            fade.elapsed += dt;
            if let Origin::Clip(from) = &mut fade.origin {
                from.time = fit(from.time + dt * speed, duration(from.clip), from.looped);
            }
            if fade.elapsed >= fade.duration {
                self.crossfade = None;
            }
            self.dirty = true;
        }
        let clip = self.clip.filter(|_| self.playing)?;
        let step = dt * speed;
        if step == 0.0 {
            return None;
        }
        self.dirty = true;
        let end = duration(clip);
        if end <= SHORTEST_CLIP {
            self.time = 0.0;
            self.playing = self.looped;
            return None;
        }
        let from = self.time;
        let mut to = from + step;
        if self.looped {
            self.time = fit(to, end, true);
        } else {
            to = if step > 0.0 {
                lower(end, to)
            } else {
                higher(0.0, to)
            };
            self.playing = if step > 0.0 { to < end } else { to > 0.0 };
            self.time = to;
        }
        Some(Span {
            clip,
            from,
            to,
            looped: self.looped,
        })
    }

    pub fn weights(&self, model: &Model, submesh: usize) -> &[f32] {
        match model.layout.starts.get(submesh..) {
            Some([start, end, ..]) => &self.weights[*start..*end],
            _ => &[],
        }
    }

    pub fn pose<'a>(&mut self, model: &Model, scratch: &'a mut Scratch) -> &'a [LocalPose] {
        scratch.fit(model);
        self.pose_weights(model, scratch);
        self.place(model, scratch);
        self.dirty = false;
        &scratch.local
    }

    pub fn joints<'a>(&self, model: &Model, scratch: &'a mut Scratch) -> &'a [Mat4] {
        scratch.fit(model);
        self.place(model, scratch);
        model.compose(&scratch.local, &mut scratch.global);
        &scratch.global
    }

    fn place(&self, model: &Model, scratch: &mut Scratch) {
        self.base_pose(model, scratch);
        for blend in self.blends(model) {
            blend.apply(model, scratch);
        }
    }

    pub fn evaluate(&mut self, model: &Model, scratch: &mut Scratch, skin: &mut [Mat4]) {
        self.pose(model, scratch);
        model.compose(&scratch.local, &mut scratch.global);
        model.skin(&scratch.global, skin);
    }

    fn blends<'a>(&'a self, model: &'a Model) -> impl Iterator<Item = Blend<'a>> {
        let phase = self.clip.and_then(|clip| {
            let duration = model.duration(clip)?;
            (duration > SHORTEST_CLIP).then(|| higher(0.0, lower(1.0, self.time / duration)))
        });
        let walk = self
            .locomotion
            .zip(phase)
            .map(move |((clip, weight), phase)| {
                let clip = &model.clips()[clip];
                Blend {
                    clip,
                    time: phase * clip.duration(),
                    weight,
                    joint: None,
                    mode: Mode::Mix,
                }
            });
        let layers = self.layers.iter().map(move |ActiveLayer { spec, time }| {
            let clip = &model.clips()[spec.clip];
            Blend {
                clip,
                time: phase
                    .filter(|_| spec.sync)
                    .map_or(*time, |phase| phase * clip.duration()),
                weight: spec.weight,
                joint: spec.joint,
                mode: if spec.additive {
                    Mode::Add
                } else {
                    Mode::Replace
                },
            }
        });
        walk.into_iter()
            .chain(layers)
            .filter(|blend| blend.weight > 0.)
    }

    fn fade(&self) -> Option<(&Origin, f32)> {
        let fade = self.crossfade.as_ref()?;
        Some((
            &fade.origin,
            higher(0.0, lower(1.0, fade.elapsed / fade.duration)),
        ))
    }

    fn base_pose(&self, model: &Model, scratch: &mut Scratch) {
        let bind = model.bind();
        scratch.sample(bind, self.clip.map(|i| &model.clips()[i]), self.time);
        let Some((origin, share)) = self.fade() else {
            return;
        };
        let from = match origin {
            Origin::Clip(moment) => {
                let clip = &model.clips()[moment.clip];
                if !clip.covers_all(bind.len()) {
                    scratch.other.copy_from_slice(bind);
                }
                clip.sample(moment.time, &mut scratch.other);
                &scratch.other
            }
            Origin::Snapshot(pose, _) => pose,
        };
        mix_from(&mut scratch.local, from, share);
    }

    fn base_weights(&mut self, model: &Model, other: &mut [f32]) {
        let layout = &model.layout;
        let mut weights = std::mem::take(&mut self.weights);
        match self.clip {
            Some(clip) => layout.pose(&model.clips()[clip].morphs, self.time, &mut weights),
            None => weights.copy_from_slice(&layout.rest),
        }
        if let Some((origin, share)) = self.fade() {
            let from = match origin {
                Origin::Clip(moment) => {
                    layout.pose(&model.clips()[moment.clip].morphs, moment.time, other);
                    &*other
                }
                Origin::Snapshot(_, weights) => weights,
            };
            crate::morph::Layout::fade(&mut weights, from, share);
        }
        self.weights = weights;
    }

    fn pose_weights(&mut self, model: &Model, scratch: &mut Scratch) {
        if self.weights.is_empty() {
            return;
        }
        self.base_weights(model, &mut scratch.weights);
        let mut weights = std::mem::take(&mut self.weights);
        for blend in self.blends(model) {
            blend.apply_to_weights(model, &mut weights);
        }
        self.weights = weights;
    }
}

impl Blend<'_> {
    fn apply(&self, model: &Model, scratch: &mut Scratch) {
        match self.joint {
            None => scratch.mix(
                model.bind(),
                self.clip,
                self.time,
                self.weight,
                self.mode,
                |_| true,
            ),
            Some(joint) => {
                let ranks = model.subtree(joint);
                scratch.mix(
                    model.bind(),
                    self.clip,
                    self.time,
                    self.weight,
                    self.mode,
                    |joint| ranks.contains(&model.rank(joint)),
                );
            }
        }
    }

    fn apply_to_weights(&self, model: &Model, weights: &mut [f32]) {
        let w = self.weight;
        let within = |joint| model.holds(self.joint, joint);
        model.layout.mix(&self.clip.morphs, self.time, w, self.mode, within, weights);
    }
}

fn mix_from(local: &mut [LocalPose], from: &[LocalPose], share: f32) {
    for (local, from) in local.iter_mut().zip(from) {
        *local = blend::toward(from, local, share);
    }
}

impl Scratch {
    pub fn sample(&mut self, bind: &[LocalPose], clip: Option<&Clip>, time: f32) {
        if let Some(clip) = clip.filter(|clip| clip.covers_all(bind.len())) {
            if self.local.len() != bind.len() {
                self.local.resize(bind.len(), LocalPose::default());
            }
            clip.sample(time, &mut self.local);
            return;
        }
        if self.local.len() == bind.len() {
            self.local.copy_from_slice(bind);
        } else {
            self.local.clear();
            self.local.extend_from_slice(bind);
        }
        if let Some(clip) = clip {
            clip.sample_masked(time, &mut self.local, |_| true);
        }
    }

    fn mix(
        &mut self,
        bind: &[LocalPose],
        clip: &Clip,
        time: f32,
        weight: f32,
        mode: Mode,
        includes: impl Fn(usize) -> bool,
    ) {
        if mode == Mode::Add {
            if clip.apply_additive(time, weight, &mut self.local, &includes) {
                return;
            }
            self.prepare_additive(bind, clip, time, weight);
            for j in clip.joints().filter(|&j| includes(j)) {
                self.local[j] = blend::add(&self.local[j], &self.offsets[j]);
            }
            return;
        }
        if clip.apply_mix(
            time,
            weight,
            mode == Mode::Replace,
            &mut self.local,
            &includes,
        ) {
            return;
        }
        if self.other.len() != bind.len() {
            self.other.resize(bind.len(), LocalPose::default());
        }
        for joint in clip.joints() {
            if includes(joint) {
                self.other[joint] = bind[joint];
            }
        }
        clip.sample_masked(time, &mut self.other, &includes);
        for joint in clip.joints().filter(|&j| includes(j)) {
            let (local, other) = (&mut self.local[joint], &self.other[joint]);
            *local = match mode {
                Mode::Replace if weight >= 1.0 => *other,
                _ => blend::toward(local, other, weight),
            };
        }
    }

    fn prepare_additive(&mut self, bind: &[LocalPose], clip: &Clip, time: f32, weight: f32) {
        if self.offsets.len() != bind.len() {
            self.offsets.resize(bind.len(), LocalPose::default());
        }
        if clip.prepare_additive(time, weight, &mut self.offsets) {
            return;
        }
        if self.other.len() == bind.len() {
            self.other.copy_from_slice(bind);
        } else {
            self.other.clear();
            self.other.extend_from_slice(bind);
        }
        clip.sample(time, &mut self.other);
        self.offsets.copy_from_slice(bind);
        clip.first(&mut self.offsets);
        for i in clip.joints() {
            self.offsets[i] = blend::offset(&self.other[i], &self.offsets[i], weight);
        }
    }

    fn fit(&mut self, model: &Model) {
        let count = model.bind().len();
        if self.local.len() != count {
            self.local.resize(count, LocalPose::default());
        }
        if self.other.len() != count {
            self.other.resize(count, LocalPose::default());
        }
        if self.offsets.len() != count {
            self.offsets.resize(count, LocalPose::default());
        }
        if self.global.len() != count {
            self.global.resize(count, IDENTITY_MATRIX);
        }
        let weights = model.layout.rest.len();
        if self.weights.len() != weights {
            self.weights.resize(weights, 0.0);
        }
    }

    pub fn global(&self) -> &[Mat4] {
        &self.global
    }

    pub fn local(&self) -> &[LocalPose] {
        &self.local
    }
}
