use crate::number::unit;
use crate::{KeyframeClock, Segments, Size, Track};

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

impl Mirror {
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
