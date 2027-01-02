use super::{
    math::*,
    scene::sanitize,
    skin::Skeleton,
    slerp::{LANES, Unit, slerp, slerp_lanes},
    *,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

pub(super) fn check_duration(index: usize, duration: f32, limit: f32) -> Result<()> {
    if duration <= limit {
        return Ok(());
    }
    let mut text = format!("{limit:?}");
    if let Some((mantissa, exponent)) = text.split_once('e')
        && let Ok(power) = exponent.parse::<i32>()
    {
        text = format!("{mantissa}e{power:+03}");
    } else if limit.is_nan() {
        text = "nan".into();
    }
    Err(LimitExceeded(format!(
        "animation {index} is longer than {text} s"
    )))
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Linear,
    Step,
    Cubic,
}
#[derive(Copy, Clone)]
pub(super) struct Sampler {
    pub input: usize,
    pub output: usize,
    pub mode: Mode,
}
pub(super) struct Animation {
    pub name: String,
    pub samplers: Vec<Sampler>,
    channels: BTreeMap<usize, [Option<usize>; 3]>,
    pub weights: BTreeMap<usize, usize>,
}
pub(super) struct Animations {
    pub entries: Vec<Animation>,
    pub animated: Vec<bool>,
    pub morphed: Vec<bool>,
}
pub(super) struct Clip {
    pub name: String,
    pub duration: f32,
    pub tracks: Vec<(usize, Arc<Track>)>,
    pub index: usize,
}
pub(super) struct Track {
    pub times: Arc<[f32]>,
    pub values: [Vec<f32>; 3],
}
#[derive(Clone)]
pub(super) struct Data {
    pub times: Arc<[f32]>,
    pub values: Arc<[f32]>,
    pub mode: Mode,
    pub components: usize,
}
fn list<'r, 'a>(o: &'r Object<'a>, key: &str, limit: usize) -> Result<Vec<&'r Object<'a>>> {
    o.list(key, limit).map_err(|e| match e {
        Malformed(s) => Malformed(s.replacen(key, &format!("animation {key}"), 1)),
        LimitExceeded(_) => LimitExceeded(format!("more than {limit} animation {key}")),
        _ => e,
    })
}
impl Animations {
    pub fn new(
        root: &Object<'_>,
        nodes: usize,
        store: &Store<'_>,
        options: Options,
    ) -> Result<Self> {
        let mut animated = vec![false; nodes];
        let mut morphed = vec![false; nodes];
        let mut entries = Vec::new();
        let mut left = options.channels;
        let count = store.accessors().len();
        for (ai, a) in root
            .list("animations", options.animations.saturating_mul(4))?
            .into_iter()
            .enumerate()
        {
            let mut samplers = Vec::new();
            for (si, s) in list(a, "samplers", options.channels)?
                .into_iter()
                .enumerate()
            {
                let what = format!("animation {ai} sampler {si}");
                let input = s.required("input", count, &what)?;
                let output = s.required("output", count, &what)?;
                let mode = match s.string("interpolation").unwrap_or("LINEAR") {
                    "LINEAR" => Mode::Linear,
                    "STEP" => Mode::Step,
                    "CUBICSPLINE" => Mode::Cubic,
                    _ => return Err(Malformed(format!("{what} interpolation is invalid"))),
                };
                samplers.push(Sampler {
                    input,
                    output,
                    mode,
                })
            }
            let items = list(a, "channels", options.channels)?;
            left = left.checked_sub(items.len()).ok_or_else(|| {
                LimitExceeded(format!("more than {} animation channels", options.channels))
            })?;
            let mut weights = BTreeMap::new();
            let mut channels = BTreeMap::new();
            for (ci, c) in items.iter().enumerate() {
                let what = format!("animation {ai} channel {ci}");
                let sampler = c.required("sampler", samplers.len(), &what)?;
                let t = c
                    .object("target")
                    .ok_or_else(|| Malformed(format!("{what} has no target")))?;
                let Some(node) = t.optional("node", nodes, &what)? else {
                    continue;
                };
                let path = match t.string("path") {
                    Some("translation") => 0,
                    Some("rotation") => 1,
                    Some("scale") => 2,
                    Some("weights") => {
                        weights.insert(node, sampler);
                        morphed[node] = true;
                        continue;
                    }
                    _ => return Err(Malformed(format!("{what} path is invalid"))),
                };
                channels.entry(node).or_insert([None; 3])[path] = Some(sampler);
                animated[node] = true
            }
            let name = sanitize(
                a.string("name"),
                &format!("animation{ai}"),
                options.limits.name_bytes,
            );
            entries.push(Animation {
                name,
                samplers,
                channels,
                weights,
            })
        }
        Ok(Self {
            entries,
            animated,
            morphed,
        })
    }
    pub fn clips(
        &self,
        store: &mut Store<'_>,
        skeleton: &Skeleton,
        limits: Limits,
    ) -> Result<Vec<Clip>> {
        let mut clips = Vec::new();
        let mut names = HashSet::new();
        let mut left = limits.total_keys;
        for (ai, a) in self.entries.iter().enumerate() {
            let mut tracks = Vec::new();
            let mut duration = 0f32;
            let mut cache = HashMap::<(usize, usize), Data>::new();
            let mut sampled = HashMap::<[Option<usize>; 3], Arc<Track>>::new();
            let mut clocks = HashMap::<Vec<(usize, Mode)>, Arc<[f32]>>::new();
            for (&node, &slots) in &a.channels {
                let joints = &skeleton.by_node[node];
                if joints.is_empty() {
                    continue;
                }
                let track = if let Some(v) = sampled.get(&slots) {
                    v.clone()
                } else {
                    let mut data = [None, None, None];
                    for (path, &sampler) in slots.iter().enumerate() {
                        let Some(i) = sampler else { continue };
                        let key = (i, path);
                        if let Some(d) = cache.get(&key) {
                            data[path] = Some(d.clone());
                            continue;
                        }
                        let d = a.samplers[i].data(
                            store,
                            path == 1,
                            limits,
                            &format!("animation {ai} sampler {i}"),
                        )?;
                        cache.insert(key, d.clone());
                        data[path] = Some(d)
                    }
                    let present = data.iter().flatten().collect::<Vec<_>>();
                    let key: Vec<_> = slots
                        .iter()
                        .flatten()
                        .map(|&i| {
                            let s = a.samplers[i];
                            (s.input, s.mode)
                        })
                        .collect();
                    let merged = clocks.entry(key).or_insert_with(|| merge(&present).into());
                    let times = track_times(merged, &present, limits.keys_per_track)?;
                    let Some(&end) = times.last() else { continue };
                    duration = duration.max(end);
                    let values = data.map(|s| s.map_or_else(Vec::new, |d| d.sampled(&times)));
                    let track = Arc::new(Track { times, values });
                    sampled.insert(slots, track.clone());
                    track
                };
                for &j in joints {
                    left = left.checked_sub(track.times.len()).ok_or_else(|| {
                        LimitExceeded(format!("more than {} keyframes", limits.total_keys))
                    })?;
                    tracks.push((j, track.clone()))
                }
            }
            if tracks.is_empty() {
                continue;
            }
            check_duration(ai, duration, limits.duration)?;
            let name = unique(&a.name, ai, &mut names, limits);
            tracks.sort_unstable_by_key(|t| t.0);
            clips.push(Clip {
                name,
                duration,
                tracks,
                index: ai,
            });
            if clips.len() > limits.clips {
                return Err(LimitExceeded(format!(
                    "more than {} animations",
                    limits.clips
                )));
            }
        }
        Ok(clips)
    }
}
pub(super) fn unique(
    raw: &str,
    index: usize,
    names: &mut HashSet<String>,
    limits: Limits,
) -> String {
    let mut name = raw.to_owned();
    let mut suffix = 2;
    while names.contains(&name) {
        let base = sanitize(
            Some(raw),
            &format!("animation{index}"),
            limits.name_bytes.saturating_sub(8).max(1),
        );
        name = format!("{base}_{suffix}");
        suffix += 1;
    }
    names.insert(name.clone());
    name
}
impl Sampler {
    pub fn times(self, store: &mut Store<'_>, limits: Limits, what: &str) -> Result<Arc<[f32]>> {
        if store.accessors()[self.input].element() != "SCALAR" {
            return Err(Malformed(format!("{what} input is not scalar")));
        }
        let times = store.floats(self.input, &["SCALAR"], &format!("{what} input"))?;
        if times.first().is_some_and(|n| *n < 0.) || times.windows(2).any(|p| p[1] < p[0]) {
            return Err(Malformed(format!(
                "{what} times are negative or decreasing"
            )));
        }
        if times.len() > limits.keys_per_track.saturating_mul(4) {
            return Err(LimitExceeded(format!("{what} has too many keyframes")));
        }
        Ok(times)
    }
    fn data(
        self,
        store: &mut Store<'_>,
        rotation: bool,
        limits: Limits,
        what: &str,
    ) -> Result<Data> {
        let times = self.times(store, limits, what)?;
        let components = if rotation { 4 } else { 3 };
        let values = store.floats(
            self.output,
            &[if rotation { "VEC4" } else { "VEC3" }],
            &format!("{what} output"),
        )?;
        if times
            .len()
            .checked_mul(components * if self.mode == Mode::Cubic { 3 } else { 1 })
            != Some(values.len())
        {
            return Err(Malformed(format!(
                "{what} output count does not match its input"
            )));
        }
        Ok(Data {
            times,
            values,
            components,
            mode: self.mode,
        })
    }
}
pub(super) fn merge(samplers: &[&Data]) -> Vec<f32> {
    let mut times = Vec::new();
    let mut steps = HashSet::new();
    let mut jumps = HashSet::new();
    for s in samplers {
        times.extend_from_slice(&s.times);
        for pair in s.times.windows(2) {
            let gap = pair[1] - pair[0];
            if gap <= 0. {
                continue;
            }
            if s.mode == Mode::Step {
                let t = pair[1];
                times.push(f32::from_bits(t.to_bits() - 1).min(t - 1e-4f32.min(0.5 * gap)));
                if t - s.times[0] > 1e-6 {
                    steps.insert(t.to_bits());
                }
            } else if gap <= 1e-6 {
                jumps.extend(pair.iter().map(|t| t.to_bits()));
            }
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut unique = Vec::with_capacity(times.len());
    let mut start = 0.;
    for t in times {
        if unique.is_empty()
            || t - start > 1e-6
            || (t > start && (jumps.contains(&t.to_bits()) || jumps.contains(&start.to_bits())))
        {
            unique.push(t);
            start = t
        } else if steps.contains(&t.to_bits())
            && let Some(last) = unique.last_mut()
        {
            *last = t
        }
    }
    unique
}
pub(super) fn track_times(
    merged: &Arc<[f32]>,
    samplers: &[&Data],
    max: usize,
) -> Result<Arc<[f32]>> {
    let mut times = merged.clone();
    let cubic: Vec<_> = samplers.iter().filter(|s| s.mode == Mode::Cubic).collect();
    if !cubic.is_empty() && merged.len() > 1 {
        let mut dense = Vec::new();
        for pair in merged.windows(2) {
            let mut pieces = 2;
            for s in &cubic {
                pieces = pieces.max(s.pieces(pair[0], pair[1])?)
            }
            for p in 0..pieces {
                dense.push(pair[0] + (pair[1] - pair[0]) * (p as f32 / pieces as f32))
            }
        }
        dense.push(merged[merged.len() - 1]);
        times = dense.into()
    }
    if times.len() > max && max >= 2 {
        let lo = f64::from(times[0]);
        let hi = f64::from(times[times.len() - 1]);
        times = (0..max)
            .map(|i| (lo + (hi - lo) * (i as f64 / (max - 1) as f64)) as f32)
            .collect();
    }
    Ok(times)
}
impl Data {
    fn pieces(&self, start: f32, end: f32) -> Result<usize> {
        let middle = start + (end - start) * 0.5;
        let hi = self.times.partition_point(|&v| v <= middle);
        if hi == 0 || hi == self.times.len() {
            return Ok(1);
        }
        let span = self.times[hi] - self.times[hi - 1];
        let c = self.components;
        let values = &self.values[(hi - 1) * 3 * c..];
        let mut bend = 0f32;
        let mut reach = 0f32;
        for i in 0..c {
            let delta = values[4 * c + i] - values[c + i];
            let leaving = span * values[2 * c + i];
            let arriving = span * values[3 * c + i];
            bend = bend
                .max((6. * delta - 4. * leaving - 2. * arriving).abs())
                .max((6. * delta - 2. * leaving - 4. * arriving).abs());
            reach = reach
                .max(delta.abs())
                .max(leaving.abs())
                .max(arriving.abs())
        }
        if reach <= 0. || !reach.is_finite() || !bend.is_finite() {
            return Ok(1);
        }
        let share = ((end - start) / span).min(1.);
        let pieces = (share * (bend / (0.08 * reach)).sqrt()).ceil();
        if !pieces.is_finite() || pieces > 32. {
            return Err(LimitExceeded(
                "animation subdivision exceeds the read budget".into(),
            ));
        }
        Ok(pieces as usize)
    }
    fn sampled(&self, times: &[f32]) -> Vec<f32> {
        let c = self.components;
        let mut values = vec![0.; times.len() * c];
        let ordered = self.times.iter().all(|t| !t.is_nan());
        let rotating = c == 4 && self.mode == Mode::Linear;
        let units: Vec<Unit> = if rotating {
            (0..self.times.len())
                .map(|k| Unit::new(self.key(k)))
                .collect()
        } else {
            Vec::new()
        };
        let mut pending = Vec::with_capacity(LANES);
        let mut places = Vec::with_capacity(LANES);
        let (mut cursor, mut before) = (0, f32::NEG_INFINITY);
        for (index, &t) in times.iter().enumerate() {
            let hi = if ordered && t >= before {
                before = t;
                while cursor < self.times.len() && self.times[cursor] <= t {
                    cursor += 1;
                }
                cursor
            } else {
                self.times.partition_point(|&x| x <= t)
            };
            let inside = hi >= 1
                && hi < self.times.len()
                && t > self.times[0]
                && t < self.times[self.times.len() - 1];
            if inside && self.mode == Mode::Linear {
                let (lo, span) = (hi - 1, self.times[hi] - self.times[hi - 1]);
                let u = if span > 1e-9 {
                    ((t - self.times[lo]) / span).clamp(0., 1.)
                } else {
                    0.
                };
                if c == 3 {
                    let (a, b) = (
                        &self.values[lo * 3..lo * 3 + 3],
                        &self.values[hi * 3..hi * 3 + 3],
                    );
                    values[index * 3..index * 3 + 3].copy_from_slice(&[
                        a[0] + u * (b[0] - a[0]),
                        a[1] + u * (b[1] - a[1]),
                        a[2] + u * (b[2] - a[2]),
                    ]);
                    continue;
                }
                if rotating {
                    pending.push((units[lo], units[hi], u));
                    places.push(index);
                    if pending.len() == LANES {
                        self.flush(&mut values, &mut pending, &mut places);
                    }
                    continue;
                }
            }
            let mut v = self.sample(t, hi, &units);
            if c == 4 {
                v = normalized(v)
            }
            values[index * c..index * c + c].copy_from_slice(&v[..c]);
        }
        self.flush(&mut values, &mut pending, &mut places);
        values
    }
    fn flush(
        &self,
        values: &mut [f32],
        pending: &mut Vec<(Unit, Unit, f32)>,
        places: &mut Vec<usize>,
    ) {
        if pending.is_empty() {
            return;
        }
        let results = slerp_lanes(pending);
        for (&index, v) in places.iter().zip(results) {
            values[index * 4..index * 4 + 4].copy_from_slice(&v);
        }
        pending.clear();
        places.clear();
    }
    fn key(&self, k: usize) -> V4 {
        let c = self.components;
        let data = &self.values[k * c..k * c + c];
        let mut key = [0.; 4];
        key[..c].copy_from_slice(data);
        key
    }
    fn sample(&self, t: f32, hi: usize, units: &[Unit]) -> V4 {
        let c = self.components;
        let cubic = self.mode == Mode::Cubic;
        let value = |k| self.key(if cubic { k * 3 + 1 } else { k });
        let last = self.times.len() - 1;
        if last == 0 || t <= self.times[0] {
            return value(0);
        }
        if t >= self.times[last] {
            return value(last);
        }
        let lo = hi - 1;
        let span = self.times[hi] - self.times[lo];
        let u = if span > 1e-9 {
            ((t - self.times[lo]) / span).clamp(0., 1.)
        } else {
            0.
        };
        let a = value(lo);
        let b = value(hi);
        match self.mode {
            Mode::Step => a,
            Mode::Linear if c == 4 => slerp(units[lo], units[hi], u),
            Mode::Linear => std::array::from_fn(|i| a[i] + u * (b[i] - a[i])),
            Mode::Cubic => {
                let u2 = u * u;
                let u3 = u2 * u;
                let h00 = 2. * u3 - 3. * u2 + 1.;
                let h10 = u3 - 2. * u2 + u;
                let h01 = -2. * u3 + 3. * u2;
                let h11 = u3 - u2;
                let x = self.key(lo * 3 + 2);
                let y = self.key(hi * 3);
                std::array::from_fn(|i| {
                    h00 * a[i] + h10 * span * x[i] + h01 * b[i] + h11 * span * y[i]
                })
            }
        }
    }
}

#[test]
fn a_cubic_reach_too_small_for_the_deviation_budget_is_refused() {
    let data = Data {
        times: Arc::from([0., 1.]),
        values: Arc::from([0., 0., 0., 0., f32::from_bits(1), 0.]),
        mode: Mode::Cubic,
        components: 1,
    };
    assert_eq!(
        track_times(&data.times, &[&data], 8),
        Err(LimitExceeded(
            "animation subdivision exceeds the read budget".into()
        ))
    );
    let ordinary = Data {
        values: Arc::from([0., 0., 0., 0., 1., 0.]),
        ..data
    };
    let times = track_times(&ordinary.times, &[&ordinary], 16).unwrap();
    assert_eq!(times.len(), 10);
    assert_eq!((times[0], times[9]), (0., 1.));
}

#[test]
fn track_times_does_not_overflow_for_large_durations() {
    let source: Arc<[f32]> = (0..101).map(|i| i as f32 * 1e35).collect();
    let data = Data {
        times: source.clone(),
        values: Arc::from(vec![0.; source.len() * 3]),
        mode: Mode::Linear,
        components: 3,
    };
    let times = track_times(&source, &[&data], 100).unwrap();
    assert_eq!(times.len(), 100);
    assert!(times.iter().all(|t| t.is_finite()));
    assert!(times.windows(2).all(|p| p[0] <= p[1]));
    assert_eq!(times[0], source[0]);
    assert_eq!(times[99], source[100]);
}
