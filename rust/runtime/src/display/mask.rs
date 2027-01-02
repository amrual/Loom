use super::effects::{Cap, Join, MaskKind};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum MaskOperand {
    Shape(MaskKind),
    Path {
        data: Arc<str>,
        outline: Vec<f64>,
        stroke: f64,
        trim: Option<[f64; 2]>,
        cap: Cap,
        join: Join,
        even_odd: bool,
    },
    Image {
        name: Arc<str>,
        slice: Option<Arc<str>>,
        asset_scale: Option<f64>,
        flip_owner: bool,
        fallback: Option<MaskKind>,
    },
    Sweep {
        thinking: bool,
        band: Option<f64>,
        alpha: f64,
        period: f64,
    },
    Shimmer,
}

impl MaskOperand {
    pub fn kind(&self) -> MaskKind {
        match self {
            Self::Shape(kind) => *kind,
            Self::Path { .. } => MaskKind::Path,
            Self::Image { .. } => MaskKind::Image,
            Self::Sweep { .. } => MaskKind::Sweep,
            Self::Shimmer => MaskKind::Shimmer,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MaskBand {
    pub center: f64,
    pub reach: f64,
    pub middle: f64,
    pub rest: f64,
}
impl MaskBand {
    pub fn alpha(self, x: f64) -> f64 {
        if self.reach > 0.0 {
            self.middle
                + (self.rest - self.middle) * ((x - self.center).abs() / self.reach).min(1.0)
        } else {
            self.rest
        }
    }
}
impl MaskOperand {
    pub fn moving(name: &str, band: Option<f64>, alpha: Option<f64>, period: Option<f64>) -> Option<Self> {
        match name {
            "shimmer" => Some(Self::Shimmer),
            "pending" | "thinking" => {
                let thinking = name == "thinking";
                Some(Self::Sweep {
                    thinking,
                    band: band.filter(|x| x.is_finite() && *x > 0.),
                    alpha: alpha.filter(|x| x.is_finite()).unwrap_or(if thinking { 0.6 } else { 0.3 }),
                    period: period.filter(|x| x.is_finite()).unwrap_or(1.),
                })
            }
            _ => None,
        }
    }

    pub fn at(&self, width: f64, time: f64) -> Option<MaskBand> {
        use loom_motion::{Preset, TimingCurve};
        let phase = |period, curve: Preset| {
            let t = time % period;
            let t = if t < 0.0 { t + period } else { t };
            TimingCurve::new(curve.control_points()).value(t / period)
        };
        match self {
            Self::Sweep {
                thinking,
                band,
                alpha,
                period,
            } => {
                let band = band
                    .unwrap_or(if *thinking { width.max(80.) } else { 80. })
                    .max(1.);
                let progress = phase(
                    period.clamp(0.05, 60.),
                    if *thinking {
                        Preset::EaseInOut
                    } else {
                        Preset::EaseOut
                    },
                );
                Some(MaskBand {
                    center: (width + band) * progress - band / 2.,
                    reach: band / 2.,
                    middle: alpha.clamp(0., 1.),
                    rest: 1.,
                })
            }
            Self::Shimmer => {
                let t = phase(1.6, Preset::EaseInOut);
                let center = width * (-0.3 + (1.3 - (-0.3)) * t);
                Some(MaskBand {
                    center,
                    reach: width * (0.0 + 1.6 * t) - center,
                    middle: 1.,
                    rest: 0.35,
                })
            }
            _ => None,
        }
    }
}

impl MaskOperand {
    pub fn slice_center(&self, width: usize, height: usize) -> Option<crate::model::Frame> {
        let Self::Image {
            slice: Some(mode),
            asset_scale: Some(scale),
            ..
        } = self
        else {
            return None;
        };
        if !scale.is_finite() || *scale <= 0. {
            return None;
        }
        let (prefix, fields) = mode.trim().split_once(char::is_whitespace)?;
        if prefix != "slice" {
            return None;
        }
        let mut caps = fields
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty());
        let mut next = || {
            caps.next()?
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.)
        };
        let (top, left, bottom, right) = (next()?, next()?, next()?, next()?);
        if caps.next().is_some() {
            return None;
        }
        fn span(length: f64, first: f64, last: f64) -> Option<(f64, f64)> {
            if !length.is_finite() || length <= 0. {
                return None;
            }
            if first + last == 0. {
                return Some((0., 1.));
            }
            let end = first + last + 1.;
            (end <= length).then(|| ((first + 0.49) / length, (length - end + 0.02) / length))
        }
        let (x, width) = span(width as f64 / scale, left, right)?;
        let (y, height) = span(height as f64 / scale, top, bottom)?;
        Some(crate::model::Frame {
            x,
            y,
            width,
            height,
        })
    }
}

impl MaskKind {
    pub fn shell(self, mut frame: crate::model::Frame) -> Option<super::Shell> {
        match self {
            Self::Circle => {
                let dx = ((frame.width - frame.height) / 2.).max(0.);
                let dy = ((frame.height - frame.width) / 2.).max(0.);
                frame.x += dx;
                frame.y += dy;
                frame.width -= 2. * dx;
                frame.height -= 2. * dy;
            }
            Self::Capsule => {}
            _ => return None,
        }
        Some(super::Shell {
            frame,
            radii: [frame.width.min(frame.height) / 2.; 4],
            smooth: false,
        })
    }
}

#[cfg(test)]
mod moving_tests {
    use super::*;

    #[test]
    fn pending_and_thinking_read_their_options() {
        let sample = |name, width| {
            let mask = MaskOperand::moving(name, None, None, None)?;
            let MaskOperand::Sweep { thinking, alpha, period, .. } = mask else { return None };
            Some((thinking, mask.at(width, 0.)?.reach * 2., alpha, period))
        };
        assert_eq!(sample("pending", 200.), Some((false, 80., 0.3, 1.)));
        assert_eq!(sample("thinking", 200.), Some((true, 200., 0.6, 1.)));
        assert_eq!(sample("thinking", 20.), Some((true, 80., 0.6, 1.)));
        let mask = MaskOperand::moving("pending", Some(-4.), Some(1.5), Some(2.)).unwrap();
        assert_eq!(mask, MaskOperand::Sweep { thinking: false, band: None, alpha: 1.5, period: 2. });
        assert_eq!(mask.at(50., 0.).unwrap().reach * 2., 80.);
        let clamped = MaskOperand::moving("pending", None, Some(1.5), Some(0.)).unwrap();
        assert_eq!(clamped.at(50., 0.).unwrap().middle, 1.);
        assert_eq!(clamped.at(50., 0.05), clamped.at(50., 0.));
        assert_ne!(clamped.at(50., 0.025), clamped.at(50., 0.));
        for name in ["shimmer", "circle", ""] {
            assert_eq!(sample(name, 50.), None);
        }
    }

    #[test]
    fn shimmer_alpha_peaks_at_the_middle_of_the_band() {
        let shimmer = MaskOperand::moving("shimmer", None, None, None).unwrap();
        let start = shimmer.at(100., 0.).unwrap();
        let half = shimmer.at(100., 0.8).unwrap();
        let next = shimmer.at(100., 2.4).unwrap();
        assert!((start.center + 30.).abs() <= 1e-6);
        assert!((start.alpha(0.) - 0.35).abs() <= 1e-6);
        assert!((half.center - 50.).abs() <= 1e-6);
        for (x, alpha) in [
            (50., 1.),
            (65., 0.675),
            (35., 0.675),
            (80., 0.35),
            (20., 0.35),
            (90., 0.35),
        ] {
            assert!((half.alpha(x) - alpha).abs() <= 1e-6);
        }
        assert!((next.center - 50.).abs() <= 1e-6);
    }

    #[test]
    fn pending_and_thinking_sample_the_default_band() {
        let start = MaskOperand::moving("pending", None, None, None).unwrap().at(100., 3.).unwrap();
        assert_eq!(
            [start.center, start.reach, start.middle, start.rest],
            [-40., 40., 0.3, 1.]
        );
        let half = MaskOperand::moving("thinking", None, None, None).unwrap().at(100., 0.5).unwrap();
        assert!((half.center - 50.).abs() <= 1e-6);
        assert!((half.alpha(50.) - 0.6).abs() <= 1e-6);
        assert!((half.alpha(0.) - 1.).abs() <= 1e-6);
        assert_eq!(MaskOperand::moving("circle", None, None, None), None);
    }

    #[test]
    fn a_band_keeps_its_curve_and_its_limits() {
        let pending = MaskOperand::moving("pending", None, None, None).unwrap();
        assert!((pending.at(100., 0.5).unwrap().center - 83.2358).abs() <= 1e-4);
        assert!((pending.at(100., -0.5).unwrap().center - 83.2358).abs() <= 1e-4);
        let narrow = MaskOperand::moving("pending", Some(0.25), None, None).unwrap();
        assert_eq!(narrow.at(100., 0.).unwrap().reach, 0.5);
        let reversed = MaskOperand::Shimmer.at(-10., 0.8).unwrap();
        assert!(reversed.reach < 0.);
        assert_eq!(reversed.alpha(reversed.center), 0.35);
    }
}
