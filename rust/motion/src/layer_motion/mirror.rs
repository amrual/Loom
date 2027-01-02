use crate::number::unit;
use crate::{KeyframeClock, KeyframeOptions, Segments, Size, Timing, Track};

const LIMIT: f64 = 1e6;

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

fn aligned(values: Vec<f64>, times: Option<&[f64]>, keys: &[f64]) -> Vec<f64> {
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
                if uniform { values } else { aligned(values, times.as_deref(), segments.keys()) }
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
