use super::{swift_max, swift_min};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Indicator {
    pub width: f64,
    pub expanded: f64,
    pub radius: f64,
    pub inset: f64,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    pub hold: f64,
    pub fade: f64,
    pub color: Option<[f64; 4]>,
}

impl Indicator {
    pub fn knobs(
        style: Option<Self>,
        size: [f64; 2],
        content: f64,
        offset: f64,
        scale: f64,
        scroll: [f64; 2],
        chrome: [f64; 2],
    ) -> Option<[([f64; 4], f64); 2]> {
        let [top, bottom] = style.map_or(scroll.map(|inset| inset.max(0.)), |style| style.insets(scroll, chrome));
        let bar = Scroller { start: top, track: (size[1] - top - bottom).max(24.), visible: size[1], content };
        if !bar.needed() {
            return None;
        }
        let (y, height) = bar.knob(offset, scale);
        let inset = style.map_or(Scroller::INSET, |style| style.inset);
        let radius = style.map_or(f64::NAN, |style| style.radius);
        let widths = style.map_or([Scroller::WIDTH, Scroller::HOVER_WIDTH], |style| [style.width, style.expanded]);
        Some([(widths[0], false), (widths[1], true)].map(|(width, expanded)| {
            ([size[0] - inset - width, y, width, height], Scroller::radius(width, expanded, radius))
        }))
    }

    pub fn insets(self, scroll: [f64; 2], chrome: [f64; 2]) -> [f64; 2] {
        Scroller::track_insets(scroll, chrome, [self.top, self.bottom])
    }

    pub fn reach(self) -> f64 {
        Scroller::REACH.max(self.inset + self.width.max(self.expanded))
    }

    pub fn valid(self) -> bool {
        [self.width, self.expanded, self.radius, self.inset, self.hold, self.fade]
            .into_iter().chain(self.top).chain(self.bottom).all(|v| (0.0..=1e7).contains(&v))
            && self.color.is_none_or(|rgba| rgba.into_iter().all(|v| (0.0..=1.).contains(&v)))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollPosition {
    pub value: f64,
    pub furthest: f64,
    pub viewport: f64,
    pub page_length: f64,
    pub horizontal: bool,
    pub sticks_to_bottom: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaughtScroll {
    pub offset: f64,
    pub overshoot: Option<f64>,
}

impl ScrollPosition {
    pub fn caught(self, residual: f64) -> CaughtScroll {
        let shown = self.value + residual;
        let offset = self.clamp(shown);
        CaughtScroll {
            offset,
            overshoot: ((shown - offset).abs() > 0.01).then_some(offset - shown),
        }
    }

    pub fn settle(&mut self, offset: f64) {
        self.value = offset;
        if !self.horizontal {
            self.sticks_to_bottom = offset >= self.furthest - 0.5;
        }
    }

    pub fn page_step(viewport: f64, insets: [f64; 2]) -> f64 {
        swift_max(1., viewport - insets[0] - insets[1] - 24.)
    }

    pub fn turning(self, direction: PageDirection, from: Option<f64>) -> Option<f64> {
        use PageDirection::*;
        if matches!(direction, Left | Right) != self.horizontal {
            return None;
        }
        let step = if matches!(direction, Left | Up) {
            -self.page_length
        } else {
            self.page_length
        };
        Some(from.unwrap_or(self.value) + step)
    }

    pub fn clamp(self, value: f64) -> f64 {
        swift_min(self.furthest, swift_max(0., value))
    }

    pub fn move_by(&mut self, distance: f64) -> bool {
        let value = self.clamp(self.value + distance);
        if self.value == value {
            return false;
        }
        self.settle(value);
        true
    }

    pub fn step_to(self, part: Frame, view: Frame, insets: [f64; 2]) -> f64 {
        let (low, high, size) = if self.horizontal {
            (part.x, part.x + part.width, view.width)
        } else {
            (part.y, part.y + part.height, view.height)
        };
        let (top, bottom) = (insets[0].max(0.), size - insets[1].max(0.));
        let (from, to) = if !self.horizontal && top < bottom { (top, bottom) } else { (0., size) };
        if low < from {
            low - from
        } else if high > to {
            (high - to).min(low - from)
        } else {
            0.
        }
    }

    pub fn at_percent(self, percent: f64) -> f64 {
        if percent.is_finite() {
            self.furthest * (swift_min(100., swift_max(0., percent)) / 100.)
        } else {
            self.value
        }
    }

    pub fn scrolled_percent(self) -> f64 {
        let fraction = if self.furthest > 0. {
            self.value / self.furthest
        } else {
            0.
        };
        let low = if self.value >= 0.5 { 1. } else { 0. };
        let high = if self.furthest - self.value >= 0.5 { 99. } else { 100. };
        swift_min(high, swift_max(low, (fraction * 100.).round()))
    }

    pub fn page_percent(self) -> f64 {
        if self.furthest > 0. {
            swift_min(100., (self.page_length / self.furthest) * 100.)
        } else {
            100.
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelRoll {
    rest: f64,
    pub(super) pending: f64,
    speed: f64,
    time: f64,
}

impl WheelRoll {
    const PACE: f64 = 20.;

    pub fn joined(self, distance: f64) -> Option<Self> {
        (self.rest * distance > 0.).then_some(Self {
            rest: distance + self.rest,
            pending: distance + self.pending,
            ..self
        })
    }

    pub fn started(distance: f64, now: f64) -> Self {
        Self {
            rest: distance,
            pending: distance,
            speed: 0.,
            time: now - 1. / 60.,
        }
    }

    pub fn advance(self, position: &mut ScrollPosition, now: f64, scale: f64) -> Option<Self> {
        let past = now - self.time;
        let bend = Self::PACE * self.rest - self.speed;
        let fade = (-Self::PACE * past).exp();
        let left = (self.rest + bend * past) * fade;
        let finished = left.abs() < 1.;
        let rounded = if finished { 0. } else { (left * scale).round() / scale };
        let mut pending = self.pending;
        if rounded.abs() < pending.abs() {
            let destination = position.value + pending;
            let wanted = destination - rounded;
            let reached = position.clamp(wanted);
            if position.value != reached {
                position.settle(reached);
            }
            if (wanted - reached).abs() > 1e-6 {
                return None;
            }
            pending = destination - reached;
        }
        (!finished).then_some(Self {
            rest: left,
            pending,
            speed: Self::PACE * left - bend * fade,
            time: now,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroller {
    pub start: f64,
    pub track: f64,
    pub visible: f64,
    pub content: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollerPress {
    Holds { grab: f64, moves: bool },
    Pages(f64),
}

impl Scroller {
    pub fn track_insets(scroll: [f64; 2], chrome: [f64; 2], extra: [Option<f64>; 2]) -> [f64; 2] {
        [0, 1].map(|i| extra[i].map_or(scroll[i], |by| scroll[i].max(chrome[i]) + by))
    }
    pub fn radius(width: f64, expanded: bool, radius: f64) -> f64 {
        if expanded { width / 2. } else { radius.min(width / 2.) }
    }
    pub(crate) fn over(s: &ScrollPosition, insets: [f64; 2], margin: f64) -> Option<Self> {
        let [top, bottom] = insets.map(|inset| swift_max(0., inset) + margin);
        let bar = Self {
            start: top,
            track: s.viewport - top - bottom,
            visible: s.viewport,
            content: s.viewport + s.furthest,
        };
        (!s.horizontal && bar.track > 0. && bar.needed()).then_some(bar)
    }
    pub fn needed(self) -> bool {
        self.content > self.visible + 1.
    }
    pub fn length(self, offset: f64) -> f64 {
        let full = swift_min(
            self.track,
            swift_max(24., self.track * self.visible / self.content),
        );
        let past = swift_max(
            swift_max(0., -offset),
            offset - (self.content - self.visible),
        );
        swift_max(swift_min(full, 8.), full - past)
    }
    pub fn position(self, offset: f64, length: f64) -> f64 {
        self.start
            + (self.track - length)
                * swift_min(1., swift_max(0., offset / (self.content - self.visible)))
    }
    pub fn knob(self, offset: f64, scale: f64) -> (f64, f64) {
        let snap = |v: f64| if scale > 0. && scale.is_finite() { (v * scale).round() / scale } else { v };
        let length = self.length(offset);
        let rounded = snap(length);
        let length = if rounded > 0. { rounded } else { length };
        (snap(self.position(offset, length)), length)
    }
    pub fn offset(self, point: f64, grab: f64, length: f64) -> f64 {
        swift_min(
            1.,
            swift_max(
                0.,
                (point - self.start - length * grab) / swift_max(1., self.track - length),
            ),
        ) * (self.content - self.visible)
    }
    pub fn press(point: f64, knob: f64, length: f64, jumps: bool, page: f64) -> ScrollerPress {
        if point >= knob && point <= knob + length {
            ScrollerPress::Holds {
                grab: (point - knob) / length,
                moves: false,
            }
        } else if jumps {
            ScrollerPress::Holds {
                grab: 0.5,
                moves: true,
            }
        } else {
            ScrollerPress::Pages(if point < knob { -page } else { page })
        }
    }
    pub fn page_offset(self, s: ScrollPosition, point: f64, scale: f64) -> Option<f64> {
        let (knob, length) = self.knob(s.value, scale);
        let wanted = if point < knob {
            s.value - s.page_length
        } else if point > knob + length {
            s.value + s.page_length
        } else {
            s.value
        };
        let offset = s.clamp(wanted);
        ((offset - s.value).abs() > 0.01).then_some(offset)
    }
}

impl Scroller {
    pub const REACH: f64 = 12.;
    pub const WIDTH: f64 = 3.;
    pub const HOVER_WIDTH: f64 = 7.;
    pub const INSET: f64 = 2.;
    pub const TOKENS_MARGIN: f64 = 2.;
    pub const TOKENS_WIDTH: f64 = 6.;
    pub const TOKENS_HOVER_WIDTH: f64 = 8.;
    pub const PAGE_PAUSE: f64 = 0.4;
    pub const PAGE_INTERVAL: f64 = 0.1;

    pub fn strength(age: f64, hold: f64, fade: f64) -> f64 {
        if fade > 0. {
            swift_max(0., swift_min(1., (hold + fade - age) / fade))
        } else {
            f64::from(age < hold)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bar(track: f64, visible: f64, content: f64) -> Scroller {
        Scroller {
            start: 0.,
            track,
            visible,
            content,
        }
    }
    fn scroller() -> Scroller {
        Scroller {
            start: 10.,
            ..bar(200., 300., 1200.)
        }
    }
    #[test]
    fn visible_share_and_minimum_length() {
        for at in [0., 900.] {
            assert_eq!(scroller().length(at), 50.);
        }
        assert_eq!(bar(200., 200., 100_000.).length(0.), 24.);
        assert_eq!(bar(6., 200., 1000.).length(0.), 6.);
    }
    #[test]
    fn overscroll_squeezes() {
        for (at, expected) in [(-10., 40.), (915., 35.), (-500., 8.)] {
            assert_eq!(scroller().length(at), expected);
        }
        assert_eq!(bar(6., 200., 1000.).length(-500.), 6.);
    }
    #[test]
    fn stays_in_track() {
        for (at, expected) in [(-30., 10.), (450., 85.), (2000., 160.)] {
            assert_eq!(scroller().position(at, 50.), expected);
        }
    }
    #[test]
    fn drag_preserves_grab() {
        for (point, expected) in [(110., 450.), (0., 0.), (500., 900.)] {
            assert_eq!(scroller().offset(point, 0.5, 50.), expected);
        }
        assert_eq!(bar(24.5, 30., 90.).offset(0.5, 0., 24.), 30.);
    }
    #[test]
    fn press_pages_jumps_or_grabs() {
        use ScrollerPress::*;
        for (point, jumps, expected) in [
            (
                85.,
                false,
                Holds {
                    grab: 0.,
                    moves: false,
                },
            ),
            (
                95.,
                true,
                Holds {
                    grab: 0.2,
                    moves: false,
                },
            ),
            (
                135.,
                false,
                Holds {
                    grab: 1.,
                    moves: false,
                },
            ),
            (
                40.,
                true,
                Holds {
                    grab: 0.5,
                    moves: true,
                },
            ),
            (40., false, Pages(-276.)),
            (136., false, Pages(276.)),
        ] {
            assert_eq!(Scroller::press(point, 85., 50., jumps, 276.), expected);
        }
    }
    #[test]
    fn overflow_exceeds_one_point() {
        assert!(!bar(200., 200., 201.).needed());
        assert!(bar(200., 200., 202.).needed());
    }
    fn skin(width: f64, expanded: f64, radius: f64) -> Indicator {
        Indicator { width, expanded, radius, inset: 4., top: Some(6.), bottom: Some(7.), hold: 1., fade: 0.3, color: None }
    }

    #[test]
    fn a_skin_chooses_the_knob_width_radius_and_inset() {
        let knobs = |style, offset| Indicator::knobs(style, [200., 200.], 1000., offset, 2., [10., 40.], [30., 20.]).unwrap();
        let [resting, hover] = knobs(Some(skin(8., 10., 2.)), 0.);
        assert_eq!((resting.0[..3].to_vec(), resting.1), (vec![188., 36., 8.], 2.));
        assert_eq!((hover.0[..3].to_vec(), hover.1), (vec![186., 36., 10.], 5.));
        let end = knobs(Some(skin(8., 10., 2.)), 800.)[0].0;
        assert_eq!(end[1] + end[3], 153.);
        assert_eq!(knobs(Some(skin(14., 16., 2.)), 0.)[0].0[0], 182.);
        assert_eq!(knobs(Some(skin(3., 7., 5.)), 0.)[0].1, 1.5);
        let [plain, wide] = knobs(None, 800.);
        assert_eq!((plain.0[0], plain.0[2], plain.1), (195., 3., 1.5));
        assert_eq!((wide.0[0], wide.0[2], wide.1), (191., 7., 3.5));
        assert_eq!(plain.0[1] + plain.0[3], 160.);
        assert_eq!(knobs(None, 0.)[0].0[1], 10.);
    }

    #[test]
    fn content_that_fits_has_no_knob() {
        assert_eq!(Indicator::knobs(None, [200., 200.], 201., 0., 2., [0.; 2], [0.; 2]), None);
    }

    #[test]
    fn skin_gaps_respect_both_scroller_and_chrome_insets() {
        let ([scroll, chrome], none) = ([[10., 40.], [30., 20.]], None);
        assert_eq!(Scroller::track_insets(scroll, chrome, [none, none]), [10., 40.]);
        assert_eq!(Scroller::track_insets(scroll, chrome, [Some(6.), Some(7.)]), [36., 47.]);
        assert_eq!(Scroller::track_insets(scroll, chrome, [none, Some(7.)]), [10., 47.]);
    }

    #[test]
    fn bar_sizes() {
        assert_eq!(
            [
                Scroller::REACH,
                Scroller::WIDTH,
                Scroller::HOVER_WIDTH,
                Scroller::INSET
            ],
            [12., 3., 7., 2.]
        );
        assert_eq!([Scroller::TOKENS_MARGIN, Scroller::TOKENS_WIDTH, Scroller::TOKENS_HOVER_WIDTH], [2., 6., 8.]);
    }
    #[test]
    fn a_notch_of_the_wheel_rolls_to_where_it_points() {
        let mut position = ScrollPosition {
            value: 0.,
            furthest: 500.,
            viewport: 100.,
            page_length: 76.,
            horizontal: false,
            sticks_to_bottom: false,
        };
        let mut roll = Some(WheelRoll::started(40., 1.));
        let mut shown = Vec::new();
        let mut now = 1.;
        while let Some(going) = roll {
            roll = going.advance(&mut position, now, 1.);
            shown.push(position.value);
            now += 1. / 60.;
        }
        assert_eq!(shown[..5], [2., 6., 11., 15., 20.]);
        assert_eq!(position.value, 40.);
        assert!(shown.windows(2).all(|pair| pair[0] <= pair[1]));
        let first = WheelRoll::started(40., 1.);
        assert!(first.joined(-40.).is_none());
        assert!(first.joined(40.).is_some());
    }
    #[test]
    fn bar_holds_and_fades() {
        for age in [0., 1.] {
            assert_eq!(Scroller::strength(age, 1., 0.3), 1.);
        }
        assert!((Scroller::strength(1.15, 1., 0.3) - 0.5).abs() <= 0.001);
        assert_eq!(Scroller::strength(2., 1., 0.3), 0.);
        assert_eq!([1., 1.625, 1.75].map(|age| Scroller::strength(age, 1.5, 0.25)), [1., 0.5, 0.]);
        assert_eq!([0.5, 1.].map(|age| Scroller::strength(age, 1., 0.)), [1., 0.]);
    }
    #[test]
    fn track_hold_pages_until_knob_covers_pointer() {
        let bar = scroller();
        let at = |value: f64| ScrollPosition {
            value,
            furthest: 900.,
            viewport: 300.,
            page_length: 276.,
            horizontal: false,
            sticks_to_bottom: false,
        };
        assert_eq!(bar.page_offset(at(450.), 40., 0.), Some(174.));
        assert_eq!(bar.page_offset(at(450.), 160., 0.), Some(726.));
        assert_eq!(bar.page_offset(at(450.), 85., 0.), None);
        assert_eq!(bar.page_offset(at(450.), 110., 0.), None);
        assert_eq!(bar.page_offset(at(450.), 135., 0.), None);
        assert_eq!(bar.page_offset(at(0.), 5., 0.), None);
        assert_eq!(bar.page_offset(at(900.), 200., 0.), None);
        assert_eq!(bar.page_offset(at(800.), 200., 0.), Some(900.));
        assert_eq!(bar.page_offset(at(899.995), 200., 0.), None);
        assert_eq!(bar.page_offset(at(450.), 84.9, 2.), Some(174.));
        assert_eq!(bar.page_offset(at(450.), 85., 2.), None);
    }

    #[test]
    fn a_reveal_uses_the_nearer_edge_and_keeps_an_oversize_item_at_its_start() {
        let list = ScrollPosition { value: 0., furthest: 900., viewport: 100., page_length: 80., horizontal: false, sticks_to_bottom: false };
        let step = |start: f64, end: f64| list.step_to(
            Frame { x: 0., y: start, width: 1., height: end - start },
            Frame { x: 0., y: 0., width: 1., height: 100. },
            [10., 10.],
        );
        for (start, end, distance) in [(10., 90., 0.), (5., 20., -5.), (80., 95., 5.), (20., 150., 10.), (10., 150., 0.), (5., 150., -5.)] {
            assert_eq!(step(start, end), distance, "{start} {end}");
        }
    }
}
