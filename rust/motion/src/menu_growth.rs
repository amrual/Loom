use crate::menu::{EDGE, appearance_origin};
use crate::menu_bubble::{Bubble, FADE_DURATION, duration, frame_count, keyframes};
use crate::{Point, Preset, Rect, Size, SpringCurve, TimingCurve};

pub const STRIP_SCALE: f64 = 0.2;
pub const STRIP_OPACITY: f64 = 0.1;
pub const STRIP_DURATION: f64 = 0.28;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Growth {
    pub shape: Rect,
    pub size: Size,
    pub anchor: Point,
    pub position: Point,
    pub scale: f64,
    pub radius: f64,
    pub seconds: f64,
    pub flipped: bool,
    pub glass: bool,
    pub strip: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub fraction: f64,
    pub shift: Point,
    pub scale: f64,
    pub opacity: f64,
    pub radius: f64,
    pub outer: f64,
    pub rect: Rect,
    pub fade_start: f64,
    pub fade_end: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grown {
    pub count: usize,
    pub seconds: f64,
    pub band: f64,
    pub unfolds: bool,
    pub morphs: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    rows: Vec<[f64; 4]>,
    band: f64,
}

impl Plan {
    pub fn new(rows: Vec<[f64; 4]>, band: f64) -> Option<Self> {
        let whole = |value: &f64| (0. ..=1.).contains(value);
        let valid = (2..=120).contains(&rows.len())
            && rows.as_flattened().iter().all(whole)
            && rows.last() == Some(&[1.; 4])
            && whole(&band);
        valid.then_some(Self { rows, band })
    }
}

fn instants(count: usize) -> impl Iterator<Item = f64> {
    (0..count).map(move |i| i as f64 / (count - 1) as f64)
}

fn unfold(fraction: f64, share: f64) -> f64 {
    if !(fraction < share) {
        return 1.;
    }
    let t = fraction / share - 1.;
    (1. - t * t).sqrt()
}

impl Growth {
    pub fn frames(self, plan: &Plan) -> (Grown, Vec<Frame>) {
        let unfolds = !self.strip && !self.seconds.is_nan();
        let (seconds, frames) = if self.strip {
            (STRIP_DURATION, self.sprung())
        } else if unfolds {
            (self.seconds, self.unfolded(plan))
        } else {
            (duration(), self.bubbled())
        };
        let morphs = !unfolds && !self.strip && !self.glass && frames.iter().any(|frame| frame.radius > self.radius);
        let band = if unfolds { plan.band } else { 0. };
        (Grown { count: frames.len(), seconds, band, unfolds, morphs }, frames)
    }

    fn frame(self, Bubble { fraction, scale, opacity, radius }: Bubble) -> Frame {
        let bounds = Rect { origin: Point::default(), size: self.size };
        let pivot = appearance_origin(self.anchor, bounds, self.position, self.flipped);
        Frame {
            fraction,
            shift: Point { x: pivot.x - pivot.x * scale, y: pivot.y - pivot.y * scale },
            scale,
            opacity,
            radius,
            outer: radius + EDGE,
            ..Frame::default()
        }
    }

    fn bubbled(self) -> Vec<Frame> {
        keyframes(self.scale, self.radius, self.size).map(|bubble| self.frame(bubble)).collect()
    }

    fn sprung(self) -> Vec<Frame> {
        let spring = SpringCurve::settling_in(5., 900., 88., STRIP_DURATION);
        let ease = TimingCurve::new(Preset::EaseOut.control_points());
        instants(frame_count(STRIP_DURATION, 0))
            .map(|fraction| {
                let time = fraction * STRIP_DURATION;
                let shown = ease.value((time / FADE_DURATION).min(1.));
                self.frame(Bubble {
                    fraction,
                    scale: 1. - (1. - STRIP_SCALE) * spring.remaining(time),
                    opacity: STRIP_OPACITY + (1. - STRIP_OPACITY) * shown,
                    radius: self.radius,
                })
            })
            .collect()
    }

    fn unfolded(self, plan: &Plan) -> Vec<Frame> {
        let shape = self.shape;
        if !(self.seconds > 0. && shape.width() > 0. && shape.height() > 0.) {
            return Vec::new();
        }
        let leading = self.anchor.x <= shape.min_x() + shape.width() * 0.5;
        let upper = self.size.height - self.anchor.y <= shape.min_y() + shape.height() * 0.5;
        let place = |fraction, [x, y, opacity, fade]: [f64; 4]| {
            let (width, height) = (shape.width() * x, shape.height() * y);
            let [fade_start, fade_end] =
                if upper { [fade, fade + plan.band] } else { [1. - fade, 1. - fade - plan.band] };
            Frame {
                fraction,
                opacity,
                rect: Rect::new(
                    if leading { shape.min_x() } else { shape.min_x() + shape.width() - width },
                    if upper { shape.min_y() } else { shape.min_y() + shape.height() - height },
                    width,
                    height,
                ),
                fade_start,
                fade_end,
                ..Frame::default()
            }
        };
        let own = |t| [0.5 + 0.5 * unfold(t, 0.6), 0.3 + 0.7 * unfold(t, 0.9), unfold(t, 0.3), 0.];
        instants(frame_count(self.seconds, plan.rows.len()))
            .enumerate()
            .map(|(i, fraction)| place(fraction, plan.rows.get(i).copied().unwrap_or_else(|| own(fraction))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { width: 200., height: 100. };
    const SHAPE: Rect = Rect::new(10., 20., 200., 100.);

    fn growth() -> Growth {
        Growth {
            shape: SHAPE,
            size: Size { width: 240., height: 160. },
            anchor: Point { x: 240., y: 160. },
            position: Point { x: 0.5, y: 0.5 },
            scale: 0.4,
            radius: 12.,
            seconds: 0.25,
            flipped: false,
            glass: false,
            strip: false,
        }
    }

    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} {b}");
    }

    #[test]
    fn a_bubble_grows_out_of_its_anchor_and_ends_in_its_own_place() {
        let bubble = Growth { size: SIZE, anchor: Point { x: 180., y: 80. }, seconds: f64::NAN, ..growth() };
        let count = frame_count(duration(), 0);
        for (flipped, y) in [(false, 30.), (true, -30.)] {
            let (grown, frames) = Growth { flipped, ..bubble }.frames(&Plan::default());
            assert_eq!((grown.count, frames.len()), (count, count));
            assert_eq!((grown.seconds, grown.unfolds, grown.morphs, grown.band), (duration(), false, true, 0.));
            for (frame, bubble) in frames.iter().zip(keyframes(0.4, 12., SIZE)) {
                assert_eq!(
                    [frame.fraction, frame.scale, frame.opacity, frame.radius],
                    [bubble.fraction, bubble.scale, bubble.opacity, bubble.radius]
                );
                assert_eq!(frame.outer, frame.radius + 0.5);
                near(frame.shift.x + 80. * frame.scale, 80., 1e-9);
                near(frame.shift.y + y * frame.scale, y, 1e-9);
            }
            assert_eq!((frames[0].scale, frames[0].opacity, frames[0].radius), (0.4, 0., 50.));
            assert_eq!((frames[count - 1].shift, frames[count - 1].scale), (Point::default(), 1.));
        }
        let corner = Growth { size: SIZE, position: Point::default(), anchor: Point { x: 500., y: -5. }, ..bubble };
        assert_eq!(corner.frames(&Plan::default()).1[0].shift, Point { x: 120., y: 0. });
    }

    #[test]
    fn only_a_panel_without_glass_gets_its_corners_out_of_a_pill() {
        let morphs = |glass, height| {
            let size = Size { height, ..SIZE };
            Growth { size, glass, seconds: f64::NAN, ..growth() }.frames(&Plan::default()).0.morphs
        };
        assert_eq!([morphs(false, 100.), morphs(true, 100.), morphs(false, 24.)], [true, false, false]);
    }

    #[test]
    fn a_strip_springs_out_of_its_anchor_while_it_fades_in() {
        let strip =
            Growth { size: SIZE, anchor: Point { x: 18., y: 100. }, strip: true, seconds: f64::NAN, ..growth() };
        let (grown, frames) = strip.frames(&Plan::default());
        assert_eq!(grown, Grown { count: 35, seconds: 0.28, ..Grown::default() });
        assert_eq!(Growth { seconds: 0.25, ..strip }.frames(&Plan::default()), (grown, frames.clone()));
        let spring = SpringCurve::new(41.0177, 0.655913);
        for frame in &frames {
            near(frame.scale, 1. - 0.8 * spring.remaining(frame.fraction * 0.28), 1e-5);
            near(frame.shift.x + 82. * frame.scale * -1., -82., 1e-9);
            near(frame.shift.y + 50. * frame.scale, 50., 1e-9);
        }
        near(frames[0].scale, 0.2, 1e-15);
        assert_eq!(frames[0].opacity, 0.1);
        assert!(frames.iter().any(|frame| frame.scale > 1.));
        near(frames[34].scale, 1., 1e-3);
        let shown = frames.iter().position(|frame| frame.opacity == 1.).unwrap();
        assert_eq!(shown, 25);
        assert!(
            frames[..=shown].is_sorted_by(|a, b| a.opacity < b.opacity)
                && frames[shown..].iter().all(|frame| frame.opacity == 1.)
        );
    }

    #[test]
    fn a_menu_unfolds_from_the_nearest_corner_and_fades_in_before_it_ends() {
        for (x, y, left, top) in
            [(10., 140., 10., 20.), (110., 90., 10., 20.), (110.1, 90., 110., 20.), (110., 89.9, 10., 90.)]
        {
            let (grown, frames) = Growth { anchor: Point { x, y }, ..growth() }.frames(&Plan::default());
            assert_eq!(grown, Grown { count: 31, seconds: 0.25, unfolds: true, ..Grown::default() });
            assert_eq!((frames[0].rect, frames[0].opacity), (Rect::new(left, top, 100., 30.), 0.));
            assert_eq!((frames[30].rect, frames[30].opacity), (SHAPE, 1.));
            assert_eq!((frames[9].fraction, frames[9].opacity), (0.3, 1.));
            near(frames[9].rect.width(), 186.60254, 1e-5);
            near(frames[9].rect.height(), 82.17492, 1e-5);
        }
        let brief = Growth { seconds: 0.001, ..growth() }.frames(&Plan::default()).1;
        assert_eq!(brief.iter().map(|frame| frame.fraction).collect::<Vec<_>>(), [0., 1.]);
    }

    #[test]
    fn the_rows_of_a_document_replace_the_curves_and_carry_the_fade() {
        let plan = Plan::new(vec![[0.25, 0.5, 0.75, 0.125], [1.; 4]], 0.25).unwrap();
        let (grown, lower) = Growth { anchor: Point { x: 0., y: 0. }, ..growth() }.frames(&plan);
        assert_eq!(grown, Grown { count: 2, seconds: 0.25, band: 0.25, unfolds: true, morphs: false });
        assert_eq!((lower[0].rect, lower[0].opacity), (Rect::new(10., 70., 50., 50.), 0.75));
        assert_eq!([lower[0].fade_start, lower[0].fade_end], [0.875, 0.625]);
        let upper = Growth { anchor: Point { x: 0., y: 160. }, ..growth() }.frames(&plan).1;
        assert_eq!([upper[1].fade_start, upper[1].fade_end], [1., 1.25]);
        let bubble = Growth { seconds: f64::NAN, ..growth() }.frames(&plan).0;
        assert_eq!((bubble.unfolds, bubble.morphs, bubble.band), (false, true, 0.));
        let still = Plan::new(vec![[1.; 4]; 2], 0.).unwrap();
        assert_eq!(growth().frames(&still).0.band, 0.);
    }

    #[test]
    fn nothing_unfolds_without_time_or_room() {
        for (shape, seconds) in
            [(SHAPE, 0.), (SHAPE, -1.), (Rect::new(0., 0., 0., 100.), 1.), (Rect::new(0., 0., 200., 0.), 1.)]
        {
            let (grown, frames) = Growth { shape, seconds, ..growth() }.frames(&Plan::default());
            assert_eq!((grown.count, frames.len()), (0, 0));
        }
    }

    #[test]
    fn a_document_clip_keeps_its_limits_and_ends_complete() {
        let one = [1.; 4];
        for (rows, band, valid) in [
            (vec![one; 120], 0., true),
            (vec![one; 120], 1., true),
            (vec![one; 121], 0.25, false),
            (vec![one], 0.25, false),
            (vec![one, [1., 1.1, 1., 1.], one], 0.25, false),
            (vec![one, [1., 1., 1., -0.1], one], 0.25, false),
            (vec![one, [f64::NAN; 4], one], 0.25, false),
            (vec![one, [1., 1., 1., 0.9]], 0.25, false),
            (vec![one, one], 1.1, false),
        ] {
            assert_eq!(Plan::new(rows.clone(), band).is_some(), valid, "{} {band}", rows.len());
        }
    }
}
