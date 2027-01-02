use crate::curve::{Timing, bezier};
use crate::number::{max, min, unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Blur,
    DashPhase,
    LineWidth,
    Trim,
    Other,
}

impl Property {
    pub fn named(name: &str) -> Self {
        match name {
            "blur" => Self::Blur,
            "lineDashPhase" => Self::DashPhase,
            "lineWidth" => Self::LineWidth,
            "strokeStart" | "strokeEnd" => Self::Trim,
            _ => Self::Other,
        }
    }

    pub fn played(self, value: f64, maximum_blur: f64) -> f64 {
        match self {
            Self::Blur => min(maximum_blur, max(0.0, value)),
            Self::LineWidth => max(0.0, value),
            Self::Trim => unit(value),
            Self::DashPhase | Self::Other => value,
        }
    }
}

pub fn folds_offset(name: &str, values: usize, matrices: Option<usize>) -> bool {
    matches!(name, "x" | "y") && matrices == Some(values)
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyframeOptions {
    pub times: Option<Vec<f64>>,
    pub duration: f64,
    pub repeat_count: f32,
    pub autoreverse: bool,
    pub delay: f64,
    pub timing: Timing,
    pub curves: Vec<Timing>,
    pub since: Option<f64>,
    pub is_global: bool,
    pub offset: f64,
}

impl Default for KeyframeOptions {
    fn default() -> Self {
        Self {
            times: None,
            duration: 1.0,
            repeat_count: 0.0,
            autoreverse: false,
            delay: 0.0,
            timing: Timing::LINEAR,
            curves: Vec::new(),
            since: None,
            is_global: false,
            offset: 0.0,
        }
    }
}

type KeyCurve = Option<[f64; 4]>;

fn key_curve(timing: Timing) -> KeyCurve {
    let points = timing.control_points().map(|value| f64::from(value as f32));
    (points != [0.0, 0.0, 1.0, 1.0]).then_some(points)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub from: usize,
    pub to: usize,
    pub fraction: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segments {
    keys: Vec<f64>,
    curves: Vec<KeyCurve>,
    is_ordered: bool,
}

impl Segments {
    pub fn space(keys: &mut [f64]) {
        let last = keys.len().saturating_sub(1).max(1) as f64;
        for (index, key) in keys.iter_mut().enumerate() {
            *key = index as f64 / last;
        }
    }

    pub fn new(count: usize, options: &KeyframeOptions, own: Option<Timing>) -> Self {
        let keys = match &options.times {
            Some(times) if times.len() == count => times.clone(),
            _ => {
                let mut keys = vec![0.; count];
                Self::space(&mut keys);
                keys
            }
        };
        let curves = match own {
            Some(timing) => vec![key_curve(timing)],
            None if options.curves.is_empty() => vec![key_curve(options.timing)],
            None => options.curves.iter().copied().map(key_curve).collect(),
        };
        let is_ordered = keys.is_sorted();
        Self { keys, curves, is_ordered }
    }

    pub fn keys(&self) -> &[f64] {
        &self.keys
    }

    pub fn curve(&self, index: usize) -> Option<[f64; 4]> {
        self.curves[index.min(self.curves.len() - 1)]
    }

    pub fn stays_between(&self) -> bool {
        self.curves.iter().flatten().all(|&[_, from, _, to]| (0. ..=1.).contains(&from) && (0. ..=1.).contains(&to))
    }

    pub fn covers_all(&self) -> bool {
        self.is_ordered && self.keys.first() == Some(&0.0) && self.keys.last() == Some(&1.0)
    }

    pub fn sample(&self, progress: f64) -> Option<Segment> {
        self.sample_as(progress, progress, |key| key)
    }

    pub fn sample_warped(&self, warp: &KeyframeWarp) -> Option<Segment> {
        self.sample_as(warp.progress, warp.shown, |key| warp.map(key))
    }

    fn sample_as(&self, progress: f64, shown: f64, map: impl Fn(f64) -> f64) -> Option<Segment> {
        Self::locate(&self.keys, self.is_ordered, |i| self.curve(i), progress, shown, map)
    }

    pub fn sample_keys(keys: &[f64], ordered: bool, curves: &[[f32; 4]], progress: f64, warp: Option<&KeyframeWarp>) -> Option<Segment> {
        let curve = |i: usize| {
            let points = *curves.get(i).or_else(|| curves.last())?;
            (points != [0., 0., 1., 1.]).then(|| points.map(f64::from))
        };
        match warp {
            Some(w) => Self::locate(keys, ordered, curve, w.progress, w.shown, |key| w.map(key)),
            None => Self::locate(keys, ordered, curve, progress, progress, |key| key),
        }
    }

    fn locate(keys: &[f64], ordered: bool, curve: impl Fn(usize) -> KeyCurve, progress: f64, shown: f64, map: impl Fn(f64) -> f64) -> Option<Segment> {
        let (first, last) = (*keys.first()?, *keys.last()?);
        if progress.is_nan() || first.is_nan() || progress < first {
            return Some(Segment { from: 0, to: 0, fraction: 0.0 });
        }
        let end = keys.len() - 1;
        if last.is_nan() || progress >= last {
            return Some(Segment { from: end, to: end, fraction: 0.0 });
        }
        let inner = &keys[1..end];
        let index = if ordered && inner.len() > 16 {
            inner.partition_point(|key| progress >= *key)
        } else {
            inner.iter().position(|key| key.is_nan() || progress < *key).unwrap_or(inner.len())
        };
        let (start, stop) = (map(keys[index]), map(keys[index + 1]));
        let mut fraction = if stop > start { (shown - start) / (stop - start) } else { 1.0 };
        if let Some(points) = curve(index) {
            fraction = bezier(points, fraction);
        }
        Some(Segment { from: index, to: index + 1, fraction })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Track<'a> {
    pub values: &'a [f64],
    pub segments: &'a Segments,
}

impl Track<'_> {
    pub fn value(&self, progress: f64) -> f64 {
        self.value_in(self.segments.sample(progress))
    }

    pub fn warped_value(&self, warp: &KeyframeWarp) -> f64 {
        self.value_in(self.segments.sample_warped(warp))
    }

    pub fn value_in(&self, segment: Option<Segment>) -> f64 {
        Self::interpolate(self.values, segment)
    }

    pub fn rest(&self, progress: f64) -> Option<f64> {
        Self::rest_on(self.segments.keys(), self.values, progress)
    }

    #[inline]
    pub fn uniform(values: &[f64], progress: f64) -> f64 {
        let Some(&first) = values.first() else { return 0. };
        if values.len() == 1 || !(progress > 0.) { return first; }
        let end = values.len() - 1;
        if progress >= 1. { return values[end]; }
        let slot = progress * end as f64;
        let mut i = (slot as usize).min(end - 1);
        let fraction = if end.is_power_of_two() {
            slot - i as f64
        } else {
            let key = |i: usize| i as f64 / end as f64;
            if i > 0 && progress < key(i) { i -= 1; }
            if i + 1 < end && progress >= key(i + 1) { i += 1; }
            let left = key(i);
            (progress - left) / (key(i + 1) - left)
        };
        values[i] + (values[i + 1] - values[i]) * fraction
    }

    pub fn interpolate(values: &[f64], segment: Option<Segment>) -> f64 {
        let Some((segment, end)) = segment.and_then(|segment| Some((segment, *values.get(segment.to)?))) else {
            return values.last().copied().unwrap_or(0.0);
        };
        let start = values[segment.from];
        if segment.from == segment.to { start } else { start + (end - start) * segment.fraction }
    }

    pub fn rest_on(keys: &[f64], values: &[f64], progress: f64) -> Option<f64> {
        if values.len() != keys.len() || keys.is_empty() {
            return None;
        }
        let held = keys.iter().rposition(|key| *key <= progress).unwrap_or(0);
        let value = values[held];
        match values[held + 1..].iter().position(|next| *next != value) {
            Some(unchanged) => Some(keys[held + unchanged]).filter(|key| *key > progress),
            None => Some(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct KeyframeClock {
    start: f64,
    duration: f64,
    offset: f64,
    cycle: f64,
    total: f64,
}

impl KeyframeClock {
    pub fn starting(options: &KeyframeOptions, start: f64) -> Self {
        let duration = max(0.001, options.duration);
        let cycle = duration * if options.autoreverse { 2.0 } else { 1.0 };
        let repeats = if options.repeat_count >= 1.0 { options.repeat_count } else { 1.0 };
        let total = if repeats == f32::INFINITY { f64::INFINITY } else { cycle * f64::from(repeats) };
        Self { start, duration, offset: options.offset, cycle, total }
    }

    pub fn new(options: &KeyframeOptions, now: f64, media_offset: f64, local: impl Fn(f64) -> f64) -> Self {
        let begin = options.since.map_or(now, |since| since - media_offset);
        let mut clock = Self::starting(options, local(begin) + options.delay);
        if options.is_global && options.since.is_none() {
            let begin = now + options.delay;
            clock.start = local(begin) - begin % clock.cycle;
        }
        clock
    }

    pub fn move_on(&mut self, by: f64) {
        self.start -= by;
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn end(&self) -> f64 {
        self.start - self.offset + self.total
    }

    pub fn origin(&self) -> f64 {
        self.start - self.offset
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        now - self.start + self.offset
    }

    fn in_cycle(&self, now: f64, elapsed: f64) -> f64 {
        if elapsed < self.cycle && now < self.origin() + self.cycle {
            return elapsed;
        }
        if self.cycle == 1.0 {
            return elapsed.fract();
        }
        let lap = (elapsed / self.cycle).round();
        let boundary = lap * self.cycle;
        if lap < 9007199254740992.0 && boundary < self.total && now == self.origin() + boundary {
            return 0.;
        }
        elapsed % self.cycle
    }

    pub fn progress(&self, now: f64) -> Option<f64> {
        let elapsed = self.elapsed(now);
        if elapsed.is_nan() || self.total.is_nan() || elapsed >= self.total {
            return None;
        }
        if elapsed <= 0.0 {
            return Some(0.0);
        }
        let phase = self.in_cycle(now, elapsed) / self.duration;
        Some(if phase > 1.0 { 2.0 - phase } else { phase })
    }

    pub fn wait(&self, progress: f64, now: f64) -> Option<f64> {
        if self.cycle != self.duration {
            return None;
        }
        let elapsed = self.elapsed(now);
        let passed = if elapsed <= 0.0 { elapsed } else { self.in_cycle(now, elapsed) };
        Some(min(progress * self.duration - passed, self.total - elapsed))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeTimeline {
    pub from: f64,
    pub to: f64,
    pub duration: f64,
    pub curve: Timing,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct KeyframeWarp {
    progress: f64,
    shown: f64,
    from: f64,
    span: f64,
    duration: f64,
    shape: Shape,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Shape {
    points: [f64; 4],
    mode: u64,
}

impl KeyframeWarp {
    pub fn finished() -> Self {
        Self {
            progress: f64::NAN, shown: 0., from: 0., span: 0., duration: 0.,
            shape: Shape { points: [0.; 4], mode: 0 },
        }
    }

    pub fn new(timeline: &KeyframeTimeline, since: f64, duration: f64, now: f64) -> Option<Self> {
        let shown = (now - since) / timeline.duration;
        if shown >= 1.0 {
            return None;
        }
        let shape = Shape::new(timeline.curve);
        let span = timeline.to - timeline.from;
        let progress = if shown < 0.0 {
            f64::NEG_INFINITY
        } else {
            (timeline.from + span * shape.forward(unit(shown))) / duration
        };
        Some(Self { progress, shown: max(0.0, shown), from: timeline.from, span, duration, shape })
    }

    pub fn progress(&self) -> f64 {
        self.progress
    }

    fn map(&self, key: f64) -> f64 {
        self.shape.inverse(unit((key * self.duration - self.from) / self.span))
    }
}

impl Shape {
    fn new(timing: Timing) -> Self {
        let points = match timing {
            Timing::Bezier(points) => points,
            Timing::Preset(_) => match key_curve(timing) {
                Some(points) => points,
                None => return Self { points: [0.; 4], mode: 0 },
            },
        };
        let [x1, y1, x2, y2] = points;
        let is_smooth = (x1 - 1.0 / 3.0).abs() < 1e-5
            && y1.abs() < 1e-9
            && (x2 - 2.0 / 3.0).abs() < 1e-5
            && (y2 - 1.0).abs() < 1e-9;
        Self { points, mode: if is_smooth { 1 } else { 2 } }
    }

    fn forward(&self, x: f64) -> f64 {
        let [x1, y1, x2, y2] = self.points;
        match self.mode {
            0 => x,
            1 => x * x * (3.0 - 2.0 * x),
            _ => cubic(y1, y2, solve(x, x1, x2)),
        }
    }

    fn inverse(&self, y: f64) -> f64 {
        if y <= 0.0 {
            return 0.0;
        }
        if y >= 1.0 {
            return 1.0;
        }
        let [x1, y1, x2, y2] = self.points;
        match self.mode {
            0 => y,
            1 => {
                let k = 1.0 - 2.0 * y;
                0.5 - (k.atan2(max(0.0, 1.0 - k * k).sqrt()) / 3.0).sin()
            }
            _ => cubic(x1, x2, solve(y, y1, y2)),
        }
    }
}

fn cubic(a: f64, b: f64, s: f64) -> f64 {
    3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s
}

fn solve(target: f64, a: f64, b: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..52 {
        let middle = (low + high) / 2.0;
        if cubic(a, b, middle) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlStep {
    pub values: Option<Vec<(String, f64)>>,
    pub events: Vec<usize>,
}

pub struct ControlTimeline {
    clock: KeyframeClock,
    autoreverse: bool,
    tracks: Vec<(String, Vec<f64>, Segments)>,
    event_times: Vec<f64>,
    fired: usize,
    delivered: Option<Vec<f64>>,
    finished: bool,
}

impl ControlTimeline {
    pub fn new(options: &KeyframeOptions, start: f64, params: Vec<(String, Vec<f64>)>, event_times: Vec<f64>) -> Self {
        let tracks = params
            .into_iter()
            .map(|(name, values)| {
                let segments = Segments::new(values.len(), options, None);
                (name, values, segments)
            })
            .collect();
        Self {
            clock: KeyframeClock::starting(options, start),
            autoreverse: options.autoreverse,
            tracks,
            event_times,
            fired: 0,
            delivered: None,
            finished: false,
        }
    }

    pub fn from_state(
        options: &KeyframeOptions,
        start: f64,
        params: Vec<(String, Vec<f64>)>,
        event_times: Vec<f64>,
        fired: usize,
        delivered: Option<Vec<f64>>,
        finished: bool,
    ) -> Self {
        let mut timeline = Self::new(options, start, params, event_times);
        timeline.fired = fired;
        timeline.delivered = delivered;
        timeline.finished = finished;
        timeline
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn fired(&self) -> usize {
        self.fired
    }

    pub fn redeliver(&mut self) {
        self.delivered = None;
    }

    pub fn values_at(&self, u: f64) -> Vec<f64> {
        self.tracks
            .iter()
            .map(|(_, values, segments)| {
                let Some(&first_key) = segments.keys().first() else {
                    return values.first().copied().unwrap_or(0.0);
                };
                if u > first_key {
                    Track { values, segments }.value(u)
                } else {
                    values.first().copied().unwrap_or(0.0)
                }
            })
            .collect()
    }

    pub fn step(&mut self, now: f64, reduced: bool) -> ControlStep {
        let moment = if reduced { None } else { Some((self.clock.progress(now), self.clock.elapsed(now))) };
        if moment.and_then(|(progress, _)| progress).is_none() {
            self.finished = true;
        }
        let u = moment
            .and_then(|(progress, _)| progress)
            .unwrap_or(if self.autoreverse { 0.0 } else { 1.0 });
        let mut events = Vec::new();
        if let Some((_, elapsed)) = moment {
            let pass = min(elapsed, self.clock.duration()) / self.clock.duration();
            while self.fired < self.event_times.len() && (self.event_times[self.fired] <= pass || self.finished) {
                events.push(self.fired);
                self.fired += 1;
            }
        } else {
            self.fired = self.event_times.len();
        }
        let mut values = None;
        if !self.tracks.is_empty() {
            let sampled = self.values_at(u);
            if self.delivered.as_ref() != Some(&sampled) {
                self.delivered = Some(sampled.clone());
                values = Some(
                    self.tracks
                        .iter()
                        .map(|(name, _, _)| name.clone())
                        .zip(sampled)
                        .collect(),
                );
            }
        }
        ControlStep { values, events }
    }
}

#[cfg(test)]
mod control_timeline_tests {
    use super::*;
    use crate::curve::Preset;

    fn make_options(
        times: Option<Vec<f64>>,
        duration: f64,
        repeat_count: f32,
        autoreverse: bool,
        offset: f64,
        timing: Timing,
        curves: Vec<Timing>,
    ) -> KeyframeOptions {
        KeyframeOptions {
            times,
            duration,
            repeat_count,
            autoreverse,
            delay: 0.0,
            timing,
            curves,
            since: None,
            is_global: false,
            offset,
        }
    }

    fn value(step: &ControlStep, name: &str) -> Option<f64> {
        step.values
            .as_ref()?
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| *value)
    }

    #[test]
    fn control_timeline_linear_interpolation_and_deduplication() {
        let options = make_options(None, 1.0, 1.0, false, 0.0, Timing::LINEAR, Vec::new());
        let mut timeline = ControlTimeline::new(&options, 10.0, vec![("width".into(), vec![0.0, 100.0])], Vec::new());
        assert_eq!(value(&timeline.step(9.0, false), "width"), Some(0.0));
        assert!(timeline.step(9.5, false).values.is_none());
        assert!((value(&timeline.step(10.5, false), "width").unwrap() - 50.0).abs() < 0.001);
        assert!(!timeline.finished());
        timeline.redeliver();
        assert!((value(&timeline.step(10.5, false), "width").unwrap() - 50.0).abs() < 0.001);
        assert!((value(&timeline.step(11.0, false), "width").unwrap() - 100.0).abs() < 0.001);
        assert!(timeline.finished());
    }

    #[test]
    fn control_timeline_bezier_timing_and_per_segment_curves() {
        let ease_out = make_options(None, 1.0, 1.0, false, 0.0, Timing::Preset(Preset::EaseOut), Vec::new());
        let mut timeline = ControlTimeline::new(&ease_out, 0.0, vec![("width".into(), vec![0.0, 100.0])], Vec::new());
        assert!(value(&timeline.step(0.5, false), "width").unwrap() > 60.0);

        let segmented = make_options(
            Some(vec![0.0, 0.25, 1.0]),
            1.0,
            1.0,
            false,
            0.0,
            Timing::LINEAR,
            vec![Timing::LINEAR, Timing::Bezier([0.0, 0.0, 1.0, 1.0])],
        );
        let mut seg_timeline = ControlTimeline::new(&segmented, 0.0, vec![("x".into(), vec![0.0, 50.0, 100.0])], Vec::new());
        assert!((value(&seg_timeline.step(0.125, false), "x").unwrap() - 25.0).abs() < 0.001);
        assert!((value(&seg_timeline.step(0.625, false), "x").unwrap() - 75.0).abs() < 0.001);
    }

    #[test]
    fn control_timeline_autoreverse_repeat_offset_and_events() {
        let options = make_options(None, 2.0, 2.0, true, 0.5, Timing::LINEAR, Vec::new());
        let mut timeline = ControlTimeline::new(&options, 0.0, vec![("width".into(), vec![0.0, 100.0])], vec![0.25, 0.9]);
        let first = timeline.step(0.0, false);
        assert!((value(&first, "width").unwrap() - 25.0).abs() < 0.001);
        assert_eq!(first.events, vec![0]);

        let back = timeline.step(2.5, false);
        assert!((value(&back, "width").unwrap() - 50.0).abs() < 0.001);
        assert_eq!(back.events, vec![1]);

        let end = timeline.step(8.0, false);
        assert!(timeline.finished());
        assert!((value(&end, "width").unwrap() - 0.0).abs() < 0.001);
        assert!(end.events.is_empty());
    }

    #[test]
    fn control_timeline_infinite_repeat_and_reduced_motion() {
        let infinite_opts = make_options(None, 1.0, f32::INFINITY, false, 0.0, Timing::LINEAR, Vec::new());
        let mut infinite = ControlTimeline::new(&infinite_opts, 0.0, vec![("width".into(), vec![0.0, 100.0])], Vec::new());
        let sample = infinite.step(5.25, false);
        assert!(!infinite.finished());
        assert!((value(&sample, "width").unwrap() - 25.0).abs() < 0.001);

        let reduced_opts = make_options(None, 1.0, 1.0, false, 0.0, Timing::LINEAR, Vec::new());
        let mut reduced = ControlTimeline::new(&reduced_opts, 0.0, vec![("width".into(), vec![0.0, 100.0])], vec![0.5]);
        let settled = reduced.step(0.1, true);
        assert!(reduced.finished());
        assert!((value(&settled, "width").unwrap() - 100.0).abs() < 0.001);
        assert!(settled.events.is_empty());
    }
}
