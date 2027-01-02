use crate::number::unit;
use crate::{KeyframeClock, KeyframeOptions, Point, Rect, Segments, Size, Timing, Track};

const LIMIT: f64 = 1e6;

pub const MASK_TRACKS: [&str; 5] = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"];

fn bounded_by(value: f64, limit: f64) -> f64 {
    if value.is_finite() { value.clamp(-limit, limit) } else { 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskFrame {
    pub rect: Rect,
    pub radius: f64,
    pub inverted: bool,
    pub is_continuous: bool,
}

impl MaskFrame {
    pub fn new(rect: Rect, radius: f64, inverted: bool, is_continuous: bool) -> Self {
        Self {
            rect,
            radius: radius.min(rect.size.width / 2.0).min(rect.size.height / 2.0).max(0.0),
            inverted,
            is_continuous,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaskTrack {
    pub name: &'static str,
    pub path: &'static str,
    pub values: Vec<f64>,
    pub additive: bool,
}

pub struct MaskPlan {
    pub samples: [Option<Channel>; 5],
    layer: Rect,
    limit: f64,
    inverted: bool,
    continuous: bool,
    circular: bool,
}

impl MaskPlan {
    pub fn new(
        input: [Option<(Vec<f64>, Option<Timing>)>; 5],
        options: &KeyframeOptions,
        layer: Rect,
        y_sign: f64,
        limit: f64,
        inverted: bool,
        continuous: bool,
        circular: bool,
    ) -> Option<Self> {
        let mut any = false;
        let mut samples = [const { None }; 5];
        for (index, item) in input.into_iter().enumerate() {
            let Some((values, own)) = item else { continue };
            if values.is_empty() {
                continue;
            }
            any = true;
            let shifts = index >= 3;
            let sign = if index == 4 { y_sign } else { 1.0 };
            let cleaned: Vec<f64> = values
                .into_iter()
                .map(|v| {
                    let b = bounded_by(v, limit);
                    if shifts { b * sign } else { b.max(0.0) }
                })
                .collect();
            let segments = Segments::new(cleaned.len(), options, own);
            samples[index] = Some(Channel { values: cleaned, segments });
        }
        any.then_some(Self { samples, layer, limit, inverted, continuous, circular })
    }

    pub fn inverted(&self) -> bool {
        self.inverted
    }

    pub fn ring(&self) -> f64 {
        if !self.inverted {
            return 0.0;
        }
        let whole_w = bounded_by(self.layer.size.width, self.limit);
        let whole_h = bounded_by(self.layer.size.height, self.limit);
        let shift = [3, 4]
            .into_iter()
            .filter_map(|i| self.samples[i].as_ref())
            .flat_map(|c| c.values.iter().map(|v| v.abs()))
            .fold(0.0_f64, f64::max);
        whole_w + whole_h + 2.0 * shift
    }

    pub fn bounds(&self) -> Rect {
        let size = self.shown(f64::INFINITY, None, false).rect.size;
        let ring = self.ring();
        Rect::new(0.0, 0.0, size.width + 2.0 * ring, size.height + 2.0 * ring)
    }

    pub fn position(&self) -> Point {
        let rect = self.shown(f64::INFINITY, None, false).rect;
        Point { x: rect.origin.x + rect.size.width / 2.0, y: rect.origin.y + rect.size.height / 2.0 }
    }

    pub fn radius(&self) -> f64 {
        self.samples[2].as_ref().and_then(|c| c.values.last().copied()).unwrap_or(0.0) + self.ring()
    }

    pub fn is_continuous(&self, smooth: bool) -> bool {
        self.continuous || !self.circular && smooth
    }

    pub fn tracks(&self) -> Vec<MaskTrack> {
        let ring = self.ring();
        let specs: [(usize, &'static str, &'static str, bool); 5] = [
            (0, "maskWidth", "bounds.size.width", false),
            (1, "maskHeight", "bounds.size.height", false),
            (2, "maskRadius", "cornerRadius", false),
            (3, "maskX", "position.x", true),
            (4, "maskY", "position.y", true),
        ];
        specs
            .into_iter()
            .filter_map(|(index, name, path, additive)| {
                let sampled = self.samples[index].as_ref()?;
                let last = sampled.values.last().copied().unwrap_or(0.0);
                let values = sampled
                    .values
                    .iter()
                    .map(|&v| match index {
                        0 | 1 => v + 2.0 * ring,
                        2 => v + ring,
                        _ => v - last,
                    })
                    .collect();
                Some(MaskTrack { name, path, values, additive })
            })
            .collect()
    }

    pub fn shown(&self, progress: f64, frame: Option<Rect>, smooth: bool) -> MaskFrame {
        let value = |index: usize| {
            self.samples[index]
                .as_ref()
                .map(|c| bounded_by(Track { values: &c.values, segments: &c.segments }.value(progress), self.limit))
        };
        let bounds = frame.unwrap_or(self.layer);
        let whole_w = bounded_by(bounds.size.width, self.limit);
        let whole_h = bounded_by(bounds.size.height, self.limit);
        let width = value(0).unwrap_or(whole_w).max(0.0);
        let height = value(1).unwrap_or(whole_h).max(0.0);
        let x = bounds.origin.x + (whole_w - width) / 2.0 + value(3).unwrap_or(0.0);
        let y = bounds.origin.y + (whole_h - height) / 2.0 + value(4).unwrap_or(0.0);
        MaskFrame::new(Rect::new(x, y, width, height), value(2).unwrap_or(0.0), self.inverted, self.is_continuous(smooth))
    }

    pub fn reveal_frames(&self) -> Vec<(f64, Rect)> {
        let Some(width) = self.samples[0].as_ref() else { return Vec::new() };
        width.segments.keys().iter().map(|&t| (t, self.shown(t, None, false).rect)).collect()
    }
}

pub struct Channel {
    pub values: Vec<f64>,
    pub segments: Segments,
}

pub struct Mirror {
    pub clock: KeyframeClock,
    pub end: f64,
    pub opacity: f64,
    pub size: Size,
    pub channels: [Option<Channel>; 11],
}

fn bounded(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value.clamp(-LIMIT, LIMIT) } else { fallback }
}

fn aligned(values: &[f64], times: Option<&[f64]>, keys: &[f64]) -> Vec<f64> {
    if values.len() < 2 {
        return vec![values.first().copied().unwrap_or_default(); keys.len()];
    }
    let last = values.len() - 1;
    let times = times.filter(|times| times.len() == values.len());
    let time = |i: usize| times.map_or_else(|| i as f64 / last as f64, |times| times[i]);
    let mut next = 1;
    keys.iter().map(|&key| {
        if key <= time(0) {
            return values[0];
        }
        while next <= last && !(key <= time(next)) {
            next += 1;
        }
        if next > last {
            return values[last];
        }
        let start = time(next - 1);
        let length = time(next) - start;
        let fraction = if length > 0. { (key - start) / length } else { 1. };
        values[next - 1] + (values[next] - values[next - 1]) * fraction
    }).collect()
}

pub const TRANSFORMS: [&str; 6] = ["x", "y", "scale", "scaleX", "scaleY", "rotation"];

#[derive(Debug, PartialEq)]
pub struct Poses<'a> {
    channels: [std::borrow::Cow<'a, [f64]>; 6],
    count: usize,
    sign: f64,
    pub track: Option<usize>,
    pub timed: bool,
}

impl<'a> Poses<'a> {
    pub fn new(input: [Option<&'a [f64]>; 6], times: &[f64], flipped: bool) -> Option<Self> {
        let mut tracks = input.into_iter().enumerate().filter_map(|(i, samples)| Some((i, samples?)));
        let (first, values) = tracks.next()?;
        let mut track = Some(first);
        let mut count = values.len();
        let mut uniform = true;
        for (_, samples) in tracks {
            track = None;
            uniform &= count == samples.len();
            count = count.max(samples.len());
        }
        let mut keys = Vec::new();
        if !uniform {
            keys.resize(count, 0.);
            Segments::space(&mut keys);
        }
        let channels = input.map(|samples| {
            let Some(samples) = samples else { return std::borrow::Cow::Borrowed(&[] as &[f64]) };
            if uniform {
                std::borrow::Cow::Borrowed(samples)
            } else {
                std::borrow::Cow::Owned(aligned(samples, Some(times), &keys))
            }
        });
        let sign = if flipped { 1. } else { -1. };
        Some(Self { channels, count, sign, track, timed: uniform && times.len() == count })
    }

    pub fn samples(&self) -> impl ExactSizeIterator<Item = [f64; 5]> {
        let sign = self.sign;
        (0..self.count).map(move |i| {
            let get = |index: usize, fallback| self.channels[index].get(i).copied().unwrap_or(fallback);
            let scale = get(2, 1.);
            [get(0, 0.), sign * get(1, 0.), scale * get(3, 1.), scale * get(4, 1.),
             get(5, 0.) * std::f64::consts::PI / 180. * sign]
        })
    }
}

pub fn mask_sign(flipped: bool, down: f64) -> f64 {
    if flipped == (down < 0.) { -1. } else { 1. }
}

impl Mirror {
    pub fn channels(mut input: [Option<(Vec<f64>, Option<Timing>)>; 13], mut options: KeyframeOptions) -> [Option<Channel>; 11] {
        let mut channels = [const { None }; 11];
        for index in 4..11 {
            let Some((mut values, own)) = input[index].take() else { continue };
            if values.is_empty() {
                continue;
            }
            if index == 4 || index == 5 {
                for value in values.iter_mut().filter(|value| value.is_finite()) {
                    *value = if index == 4 { unit(*value) } else { value.max(0.) };
                }
            }
            channels[index] = Some(Channel { segments: Segments::new(values.len(), &options, own), values });
        }
        let mut tracks = input.iter().flatten();
        let Some((first, timing)) = tracks.next() else { return channels };
        let mut count = first.len();
        let mut own = *timing;
        let mut uniform = true;
        for (values, _) in tracks {
            uniform &= values.len() == count;
            count = count.max(values.len());
            own = None;
        }
        if count == 0 {
            return channels;
        }
        let times = if uniform { None } else { options.times.take() };
        let segments = Segments::new(count, &options, own);
        let mut samples = |index: usize| {
            input[index].take().map(|(values, _)| {
                if uniform { values } else { aligned(&values, times.as_deref(), segments.keys()) }
            })
        };
        let scale = samples(11);
        for (index, channel) in channels[..4].iter_mut().enumerate() {
            let mut values = samples(index).unwrap_or_else(|| vec![if index < 2 { 0. } else { 1. }; count]);
            if index >= 2 && let Some(scale) = &scale {
                for (value, scale) in values.iter_mut().zip(scale) {
                    *value *= scale;
                }
            }
            *channel = Some(Channel { segments: segments.clone(), values });
        }
        channels
    }

    pub fn sample(&self, now: f64) -> ([f64; 11], bool) {
        let progress = self.clock.progress(now);
        (self.at(progress.unwrap_or(self.end)), progress.is_none())
    }

    pub fn at(&self, part: f64) -> [f64; 11] {
        let [x, y, sx, sy, opacity, radius, mask_x, mask_y, mask_width, mask_height, mask_radius] =
            self.channels.each_ref().map(|channel| {
                channel
                    .as_ref()
                    .map(|channel| Track { values: &channel.values, segments: &channel.segments }.value(part))
            });
        let opacity = opacity.filter(|v| v.is_finite()).map_or(f64::NAN, |v| unit(v) * self.opacity);
        let radius = radius.filter(|v| v.is_finite()).map_or(f64::NAN, |v| bounded(v, 0.0).max(0.0));
        let whole_width = bounded(self.size.width, 0.0);
        let whole_height = bounded(self.size.height, 0.0);
        let width = mask_width.map_or(whole_width, |v| bounded(v, 0.0)).max(0.0);
        let height = mask_height.map_or(whole_height, |v| bounded(v, 0.0)).max(0.0);
        let mask_x = (whole_width - width) / 2.0 + bounded(mask_x.unwrap_or(0.0), 0.0);
        let mask_y = (whole_height - height) / 2.0 + bounded(mask_y.unwrap_or(0.0), 0.0);
        let mask_radius = bounded(mask_radius.unwrap_or(0.0), 0.0).min(width / 2.0).min(height / 2.0).max(0.0);
        [
            bounded(x.unwrap_or(0.0), 0.0),
            bounded(y.unwrap_or(0.0), 0.0),
            bounded(sx.unwrap_or(1.0), 1.0),
            bounded(sy.unwrap_or(1.0), 1.0),
            opacity,
            radius,
            mask_x,
            mask_y,
            width,
            height,
            mask_radius,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{Channel, Mirror};
    use crate::{KeyframeClock, KeyframeOptions, Segments, Size, Timing};

    fn channel<const N: usize>(values: [f64; N], timing: Timing) -> Option<Channel> {
        Some(Channel {
            values: values.into(),
            segments: Segments::new(N, &KeyframeOptions { timing, ..KeyframeOptions::default() }, None),
        })
    }

    #[test]
    fn mixed_transforms_share_one_grid_and_clamp_before_playback() {
        let mut input = [const { None }; 13];
        let own = Timing::Bezier([0.25, 0., 0.75, 0.]);
        input[0] = Some((vec![0., 10., 25.], Some(own)));
        input[1] = Some((vec![4.], None));
        input[2] = Some((vec![2., 3., 4., 5., 6.], None));
        input[4] = Some((vec![-1., 3.], None));
        input[5] = Some((vec![-1., 5.], None));
        input[11] = Some((vec![1., 2.], None));
        let options = KeyframeOptions { times: Some(vec![0., 0.25, 1.]), timing: Timing::LINEAR, ..KeyframeOptions::default() };
        let channels = Mirror::channels(input, options);
        let channel = |i: usize| channels[i].as_ref().unwrap();
        assert_eq!(channel(0).segments.keys(), [0., 0.25, 0.5, 0.75, 1.]);
        assert!(channel(0).segments.curve(0).is_none());
        assert_eq!(channel(0).values, [0., 10., 15., 20., 25.]);
        assert_eq!(channel(1).values, [4.; 5]);
        assert_eq!(channel(2).values, [2., 3.75, 6., 8.75, 12.]);
        assert_eq!(channel(3).values, [1., 1.25, 1.5, 1.75, 2.]);
        assert_eq!(channel(4).values, [0., 1.]);
        assert_eq!(channel(5).values, [0., 5.]);
    }

    #[test]
    fn a_single_scale_keeps_its_times_and_curve_on_both_axes() {
        let mut input = [const { None }; 13];
        let points = [0.25, 0., 0.75, 0.];
        input[11] = Some((vec![0., 1., 2.], Some(Timing::Bezier(points))));
        let options = KeyframeOptions { times: Some(vec![0., 0.1, 1.]), timing: Timing::LINEAR, ..KeyframeOptions::default() };
        let channels = Mirror::channels(input, options);
        for channel in &channels[2..4] {
            let channel = channel.as_ref().unwrap();
            assert_eq!(channel.values, [0., 1., 2.]);
            assert_eq!(channel.segments.keys(), [0., 0.1, 1.]);
            assert_eq!(channel.segments.curve(0), Some(points));
        }
    }

    #[test]
    fn mask_width_and_offset_follow_their_own_curves() {
        use crate::{Preset, Track};

        let options = KeyframeOptions::default();
        let ease_in = Timing::Preset(Preset::EaseIn);
        let ease_out = Timing::Preset(Preset::EaseOut);
        let mut input = [const { None }; 13];
        input[6] = Some((vec![-40., 40.], Some(ease_out)));
        input[8] = Some((vec![0., 100.], Some(ease_in)));
        input[9] = Some((vec![0., 100.], None));
        let mirror = Mirror {
            clock: KeyframeClock::starting(&options, 0.),
            end: 1.,
            opacity: 1.,
            size: Size { width: 100., height: 80. },
            channels: Mirror::channels(input, options),
        };
        let (pose, ended) = mirror.sample(0.25);
        assert!(!ended);
        let (width, height) = (pose[8], pose[9]);
        let offset = pose[6] + width / 2. - 50.;
        let sample = |values: [f64; 2], timing| {
            let track = channel(values, timing).unwrap();
            Track { values: &track.values, segments: &track.segments }.value(0.25)
        };
        assert!((width - sample([0., 100.], ease_in)).abs() <= 1e-3);
        assert!(width < 20.);
        assert!((height - 25.).abs() <= 1e-3);
        assert!((offset - sample([-40., 40.], ease_out)).abs() <= 1e-3);
        assert!(offset > -15.);
    }

    #[test]
    fn samples_rest_curve_and_reversed_repeats() {
        let options = KeyframeOptions {
            duration: 2.0,
            delay: 2.0,
            repeat_count: 2.0,
            autoreverse: true,
            ..KeyframeOptions::default()
        };
        let mut mirror = Mirror {
            clock: KeyframeClock::new(&options, 3.0, 0.0, |time| time),
            end: 0.0,
            opacity: 0.5,
            size: Size { width: 100.0, height: 80.0 },
            channels: std::array::from_fn(|_| None),
        };
        let (idle, ended) = mirror.sample(3.0);
        assert_eq!(&idle[..4], &[0.0, 0.0, 1.0, 1.0]);
        assert!(idle[4].is_nan() && idle[5].is_nan());
        assert!(!ended);

        mirror.channels[0] = channel([0.0, 8.0], Timing::Bezier([0.25, 0.0, 0.75, 0.0]));
        mirror.channels[4] = channel([0.0, 1.0], Timing::LINEAR);
        assert_eq!(mirror.sample(4.0).0[0], 0.0);
        for now in [6.0, 8.0, 10.0, 12.0] {
            let (pose, ended) = mirror.sample(now);
            assert_eq!(pose[0], 1.0);
            assert_eq!(pose[4], 0.25);
            assert!(!ended);
        }
        assert_eq!(mirror.sample(7.0).0[0], 8.0);
        let (pose, ended) = mirror.sample(13.0);
        assert_eq!(pose[0], 0.0);
        assert!(ended);
        mirror.end = 1.0;
        assert_eq!(mirror.sample(13.0).0[0], 8.0);
    }

    #[test]
    fn limits_sampled_geometry_and_mask_radius() {
        let mut mirror = Mirror {
            clock: KeyframeClock::starting(&KeyframeOptions::default(), 0.0),
            end: 1.0,
            opacity: 1.0,
            size: Size { width: 2e6, height: 100.0 },
            channels: std::array::from_fn(|_| None),
        };
        for (index, value) in [(0, -2e6), (2, f64::NAN), (5, 2e6), (6, 2e6), (7, -8.0), (8, 80.0), (9, 40.0), (10, 2e6)]
        {
            mirror.channels[index] = channel([value], Timing::LINEAR);
        }
        let (pose, _) = mirror.sample(0.5);
        assert_eq!(pose[0], -1e6);
        assert_eq!(pose[2], 1.0);
        assert_eq!(pose[5], 1e6);
        assert_eq!(&pose[6..], &[1_499_960.0, 22.0, 80.0, 40.0, 20.0]);

        mirror.channels[8] = None;
        mirror.channels[9] = channel([f64::NAN], Timing::LINEAR);
        assert_eq!(&mirror.sample(0.5).0[6..], &[1e6, 42.0, 1e6, 0.0, 0.0]);
    }
}

#[cfg(test)]
mod pose_tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn empty_single_clamped_and_custom_key_times() {
        assert_eq!(aligned(&[], None, &[0.5]), [0.]);
        assert_eq!(aligned(&[7.], None, &[0.25]), [7.]);
        assert_eq!(aligned(&[10., 20., 30.], None, &[-0.5, 0.25, 1.5]), [10., 15., 30.]);
        let samples = aligned(&[0., 100., 200.], Some(&[0., 0.2, 1.]), &[0.1, 0.6]);
        assert!((samples[0] - 50.).abs() < 0.0001 && (samples[1] - 150.).abs() < 0.0001);
        assert_eq!(aligned(&[1., 2., 3.], Some(&[0.5, 0.5, 1.]), &[0.5]), [1.]);
    }

    #[test]
    fn flipped_uniform_and_mixed_transform_tracks() {
        for flipped in [false, true] {
            let input: [&[f64]; 6] = [&[0., 20.], &[10., 30.], &[1., 2.], &[], &[], &[0., 90.]];
            let pose = Poses::new(input.map(|v| (!v.is_empty()).then_some(v)), &[], flipped).unwrap();
            assert_eq!(pose.track, None);
            assert_eq!(pose.samples().len(), 2);
            let sign = if flipped { 1. } else { -1. };
            assert_eq!(pose.samples().nth(1).unwrap(), [20., 30. * sign, 2., 2., sign * PI / 2.]);
        }
        assert!(Poses::new([None; 6], &[], true).is_none());
        let pose = Poses::new([Some(&[0., 100.]), None, None, Some(&[1., 2., 3.]), None, None], &[0., 0.5, 1.], true).unwrap();
        assert_eq!(pose.samples().len(), 3);
        assert!(!pose.timed);
        assert_eq!(pose.samples().nth(1).unwrap(), [50., 0., 2., 1., 0.]);
    }

    #[test]
    fn a_moment_uses_the_curve_of_the_whole_pose() {
        let sample = |input: [&[f64]; 6], times: Option<Vec<f64>>, flipped, progress| {
            let pose = Poses::new(input.map(|v| (!v.is_empty()).then_some(v)), times.as_deref().unwrap_or_default(), flipped).unwrap();
            let own = (pose.track == Some(0)).then_some(Timing::named("easeIn"));
            let options = KeyframeOptions { times, ..Default::default() };
            let keys = Segments::new(pose.samples().len(), &options, own);
            let part = keys.sample(progress).unwrap();
            let a = pose.samples().nth(part.from).unwrap();
            let b = pose.samples().nth(part.to).unwrap();
            std::array::from_fn::<_, 5, _>(|i| a[i] + (b[i] - a[i]) * part.fraction)
        };
        let times = Some(vec![0., 0.25, 1.]);
        let input: [&[f64]; 6] = [&[0., 20., 60.], &[], &[1., 2., 4.], &[], &[1., 3., 1.], &[0., 90., 180.]];
        assert_eq!(sample(input, times.clone(), true, 0.625), [40., 0., 3., 5., PI * 0.75]);
        assert_eq!(sample(input, times.clone(), true, 0.), [0., 0., 1., 1., 0.]);
        assert_eq!(sample(input, times.clone(), true, 1.), [60., 0., 4., 4., PI]);
        let mut only: [&[f64]; 6] = [&[]; 6];
        only[0] = input[0];
        assert!(sample(only, times, true, 0.625)[0] < 35.);
        only[1] = &[0., 10.];
        assert_eq!(sample(only, None, false, 0.5), [20., -5., 1., 1., 0.]);
    }

    #[test]
    fn a_mask_moves_down_in_a_flipped_parent() {
        assert_eq!(mask_sign(true, 1.), 1.);
        assert_eq!(mask_sign(true, -1.), -1.);
        assert_eq!(mask_sign(false, -1.), 1.);
    }
}

#[cfg(test)]
mod mask_plan_tests {
    use super::*;

    const LAYER: Rect = Rect { origin: Point { x: 0.0, y: 0.0 }, size: Size { width: 100.0, height: 60.0 } };

    fn plan(
        entries: &[(&str, &[f64])],
        y_sign: f64,
        inverted: bool,
        continuous: bool,
        circular: bool,
    ) -> Option<MaskPlan> {
        let mut input = [const { None }; 5];
        for &(name, values) in entries {
            if let Some(index) = MASK_TRACKS.iter().position(|&track| track == name) {
                input[index] = Some((values.to_vec(), None));
            }
        }
        MaskPlan::new(input, &KeyframeOptions::default(), LAYER, y_sign, f64::MAX, inverted, continuous, circular)
    }

    #[test]
    fn the_mask_rests_where_its_last_frame_leaves_it() {
        let p = plan(&[("maskWidth", &[10.0, 40.0]), ("maskX", &[-30.0, 5.0]), ("maskRadius", &[0.0, 8.0])], 1.0, false, false, false).unwrap();
        assert_eq!(p.bounds(), Rect::new(0.0, 0.0, 40.0, 60.0));
        assert_eq!(p.position(), Point { x: 55.0, y: 30.0 });
        assert_eq!(p.radius(), 8.0);
        assert_eq!(p.ring(), 0.0);
        let tracks = p.tracks();
        assert_eq!(tracks.iter().map(|t| t.name).collect::<Vec<_>>(), vec!["maskWidth", "maskRadius", "maskX"]);
        assert_eq!(tracks.iter().map(|t| t.path).collect::<Vec<_>>(), vec!["bounds.size.width", "cornerRadius", "position.x"]);
        assert_eq!(tracks.iter().map(|t| t.additive).collect::<Vec<_>>(), vec![false, false, true]);
        assert_eq!(tracks[2].values, vec![-35.0, 0.0]);
    }

    #[test]
    fn a_flipped_parent_turns_only_the_vertical_shift() {
        let p = plan(&[("maskX", &[0.0, 4.0]), ("maskY", &[0.0, 10.0])], -1.0, false, false, false).unwrap();
        assert_eq!(p.position(), Point { x: 54.0, y: 20.0 });
        assert_eq!(p.tracks().into_iter().map(|t| t.values).collect::<Vec<_>>(), vec![vec![-4.0, 0.0], vec![10.0, 0.0]]);
    }

    #[test]
    fn negative_sizes_collapse_instead_of_turning_inside_out() {
        let p = plan(&[("maskWidth", &[20.0, -5.0]), ("maskRadius", &[-3.0, -1.0])], 1.0, false, false, false).unwrap();
        assert_eq!(p.bounds().size.width, 0.0);
        assert_eq!(p.radius(), 0.0);
        assert_eq!(p.tracks().into_iter().map(|t| t.values).collect::<Vec<_>>(), vec![vec![20.0, 0.0], vec![0.0, 0.0]]);
    }

    #[test]
    fn an_inverted_mask_grows_a_ring_that_covers_the_layer_at_its_furthest_shift() {
        let p = plan(&[("maskWidth", &[10.0, 40.0]), ("maskRadius", &[2.0, 8.0]), ("maskX", &[-30.0, 0.0])], 1.0, true, false, false).unwrap();
        assert!(p.inverted());
        assert_eq!(p.ring(), 220.0);
        assert_eq!(p.bounds().size, Size { width: 480.0, height: 500.0 });
        assert_eq!(p.radius(), 228.0);
        assert_eq!(
            p.tracks().into_iter().map(|t| t.values).collect::<Vec<_>>(),
            vec![vec![450.0, 480.0], vec![222.0, 228.0], vec![-30.0, 0.0]]
        );
    }

    #[test]
    fn the_corner_shape_follows_the_mask_before_the_layer() {
        let check = |continuous, circular| {
            let p = plan(&[("maskWidth", &[1.0, 2.0])], 1.0, false, continuous, circular).unwrap();
            let resting = [false, true].map(|s| p.shown(f64::INFINITY, None, s).is_continuous);
            assert_eq!([false, true].map(|s| p.is_continuous(s)), resting);
            assert_eq!([false, true].map(|s| p.shown(0.5, None, s).is_continuous), resting);
            resting
        };
        assert_eq!(check(false, false), [false, true]);
        assert_eq!(check(false, true), [false, false]);
        assert_eq!(check(true, true), [true, true]);
    }

    #[test]
    fn a_moment_shows_the_mask_in_the_middle_of_the_view() {
        let entries: &[(&str, &[f64])] = &[
            ("maskWidth", &[-10.0, 40.0]),
            ("maskHeight", &[10.0, 30.0]),
            ("maskX", &[-8.0, 4.0]),
            ("maskY", &[2.0, 10.0]),
            ("maskRadius", &[1.0, 23.0]),
        ];
        let p = plan(entries, 1.0, true, false, false).unwrap();
        let half = p.shown(0.5, None, false);
        assert_eq!(half, MaskFrame::new(Rect::new(38.0, 26.0, 20.0, 20.0), 12.0, true, false));
        assert_eq!(half.radius, 10.0);
        assert_eq!(p.shown(f64::INFINITY, None, false), MaskFrame::new(Rect::new(34.0, 25.0, 40.0, 30.0), 15.0, true, false));
        assert_eq!(p.shown(0.5, Some(Rect::new(0.0, 0.0, 200.0, 60.0)), false).rect, Rect::new(88.0, 26.0, 20.0, 20.0));
        let flipped = plan(entries, -1.0, true, false, false).unwrap().shown(0.5, None, false).rect;
        assert_eq!(flipped.origin.y + flipped.size.height / 2.0, 24.0);
        assert!(plan(&[("opacity", &[0.0, 1.0])], 1.0, false, false, false).is_none());
    }

    #[test]
    fn a_mask_far_larger_than_the_view_keeps_its_size_and_place() {
        let p = plan(&[("maskWidth", &[2_000_000.0, 2_000_000.0]), ("maskX", &[750_000.0, 750_000.0])], 1.0, false, false, false).unwrap();
        let rect = Rect::new(-249_950.0, 0.0, 2_000_000.0, 60.0);
        assert_eq!(p.bounds().size.width, 2_000_000.0);
        assert_eq!(p.position(), Point { x: 750_050.0, y: 30.0 });
        assert_eq!(p.tracks().into_iter().map(|t| t.values).collect::<Vec<_>>(), vec![vec![2_000_000.0, 2_000_000.0], vec![0.0, 0.0]]);
        assert_eq!(p.shown(0.5, None, false).rect, rect);
        assert_eq!(p.shown(f64::INFINITY, None, false).rect, rect);
    }

    #[test]
    fn values_that_are_not_numbers_stay_in_the_view() {
        let p = plan(&[("maskWidth", &[f64::NAN, f64::INFINITY]), ("maskX", &[f64::NEG_INFINITY, 1e300]), ("maskHeight", &[])], 1.0, false, false, false).unwrap();
        assert_eq!(p.shown(f64::INFINITY, None, false), MaskFrame::new(Rect::new(1e300, 0.0, 0.0, 60.0), 0.0, false, false));
        assert_eq!(p.tracks().into_iter().map(|t| t.name).collect::<Vec<_>>(), vec!["maskWidth", "maskX"]);
    }
}
