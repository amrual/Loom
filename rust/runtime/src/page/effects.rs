use crate::display::{Rgba, Theme};
use crate::model::{Frame, Trust};

pub fn draws(name: &str) -> bool {
    name.starts_with("frames:") && loom_motion::MediaSource::read(name).is_some()
}

pub const MAX_SIDE: f64 = 4096.;
pub const MAX_DISTANCE: f64 = 16384.;
pub const MAX_DURATION: f64 = 60.;

fn is_finite(rect: Frame) -> bool {
    [rect.x, rect.y, rect.width, rect.height].iter().all(|side| side.is_finite())
}

pub fn limit(trust: Trust) -> usize {
    if trust == Trust::App { 64 } else { 8 }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sides {
    One(f64),
    Two(Option<f64>, Option<f64>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Named(String),
    Rect(Frame),
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub then: Option<String>,
    pub tint: Option<String>,
    pub elevation: f64,
    pub scale: f64,
    pub size: Option<Sides>,
    pub anchor: String,
    pub inset: f64,
    pub duration: Option<f64>,
}

impl Default for Options {
    fn default() -> Self {
        Self { then: None, tint: None, elevation: 50., scale: 2., size: None, anchor: "center".into(), inset: 0., duration: None }
    }
}

impl Options {
    fn is_finite(&self) -> bool {
        let sides = match self.size {
            None => [None; 2],
            Some(Sides::One(side)) => [Some(side); 2],
            Some(Sides::Two(width, height)) => [width, height],
        };
        [Some(self.elevation), Some(self.scale), Some(self.inset), self.duration, sides[0], sides[1]].iter().flatten().all(|number| number.is_finite())
    }

    fn duration(&self, fallback: f64) -> f64 {
        self.duration.unwrap_or(fallback).clamp(0., MAX_DURATION)
    }

    fn size(&self, fallback: [f64; 2]) -> [f64; 2] {
        let [width, height] = match self.size {
            None => fallback,
            Some(Sides::One(side)) => [side; 2],
            Some(Sides::Two(width, height)) => {
                let width = width.unwrap_or(fallback[0]);
                [width, height.unwrap_or(width)]
            }
        };
        [width.clamp(0., MAX_SIDE), height.clamp(0., MAX_SIDE)]
    }

    fn center(&self, rect: Frame, right_to_left: bool) -> [f64; 2] {
        let (left, right, inset) = (rect.x, rect.x + rect.width, self.inset.clamp(-MAX_DISTANCE, MAX_DISTANCE));
        let middle = [rect.x + rect.width / 2., rect.y + rect.height / 2.];
        match self.anchor.as_str() {
            "leading" => [if right_to_left { right - inset } else { left + inset }, middle[1]],
            "trailing" => [if right_to_left { left + inset } else { right - inset }, middle[1]],
            "top" => [middle[0], rect.y + inset],
            "bottom" => [middle[0], rect.y + rect.height - inset],
            _ => middle,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub flies: bool,
    pub name: String,
    pub from: Place,
    pub at: String,
    pub options: Options,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub elevation: f64,
    pub scale: f64,
}

impl Flight {
    const POINTS: usize = 10;

    fn point(&self, index: usize) -> [f64; 2] {
        self.point_at(index as f64 / (Self::POINTS - 1) as f64)
    }

    #[inline]
    pub fn point_at(&self, k: f64) -> [f64; 2] {
        let ([ax, ay], [bx, by]) = (self.from, self.to);
        let x = ax * (1. - k) + bx * k;
        if (ay - by).abs() < 5. && (ax - bx).abs() < 5. {
            return [x, ay * (1. - k) + by * k];
        }
        let middle = ay + if ay > by { self.elevation } else { -self.elevation };
        [x, ay * 2. * (k - 0.5) * (k - 1.) - middle * 4. * k * (k - 1.) + by * 2. * k * (k - 0.5)]
    }

    pub fn pose(&self, progress: f64) -> ([f64; 2], f64) {
        let place = progress * (Self::POINTS - 1) as f64;
        let leg = (place as usize).min(Self::POINTS - 2);
        let along = place - leg as f64;
        let (a, b) = (self.point(leg), self.point(leg + 1));
        ([a[0] + (b[0] - a[0]) * along, a[1] + (b[1] - a[1]) * along], 1. + (self.scale - 1.) * (1. - (progress * 2. - 1.).abs()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub frame: Frame,
    pub duration: f64,
    pub flight: Option<Flight>,
}

fn around([x, y]: [f64; 2], [width, height]: [f64; 2]) -> Frame {
    Frame { x: x - width / 2., y: y - height / 2., width, height }
}

impl Plan {
    fn new(size: [f64; 2], center: [f64; 2], duration: f64, flight: Option<Flight>) -> Option<Self> {
        if !center.iter().all(|v| v.abs() <= f64::from(f32::MAX)) {
            return None;
        }
        (size[0] > 0. && size[1] > 0.).then(|| Self { frame: around(center, size), duration, flight })
    }

    pub fn play(target: Frame, options: &Options, right_to_left: bool) -> Option<Self> {
        if !options.is_finite() || !is_finite(target) {
            return None;
        }
        Self::new(options.size([target.width, target.height]), options.center(target, right_to_left), options.duration(3.), None)
    }

    pub fn fly(start: Frame, target: Frame, options: &Options) -> Option<Self> {
        if !options.is_finite() || !is_finite(start) || !is_finite(target) {
            return None;
        }
        let duration = options.duration(0.2);
        let middle = |rect: Frame| [rect.x + rect.width / 2., rect.y + rect.height / 2.];
        let (from, to) = (middle(start), middle(target));
        let [dx, dy] = [0, 1].map(|axis| (from[axis] - to[axis]).clamp(-MAX_DISTANCE, MAX_DISTANCE));
        let distance = dx.hypot(dy);
        if !distance.is_finite() {
            return None;
        }
        let near = if distance > MAX_DISTANCE { MAX_DISTANCE / distance } else { 1. };
        let flight = Flight {
            from: [to[0] + dx * near, to[1] + dy * near],
            to,
            elevation: options.elevation.clamp(-MAX_DISTANCE, MAX_DISTANCE),
            scale: options.scale.clamp(0., MAX_SIDE),
        };
        if duration > 0. { Self::new(options.size([target.width, target.height]), flight.to, duration, Some(flight)) } else { None }
    }

    pub fn frame_at(&self, elapsed: f64) -> Frame {
        let Some(flight) = self.flight.filter(|_| self.duration > 0.) else { return self.frame };
        let (center, scale) = flight.pose((elapsed / self.duration).clamp(0., 1.));
        around(center, [(self.frame.width * scale).min(MAX_SIDE), (self.frame.height * scale).min(MAX_SIDE)])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub number: u64,
    pub name: String,
    pub plan: Plan,
    pub started: f64,
    awaiting_picture: bool,
    animated: bool,
    then: Option<String>,
    tint: Option<String>,
}

impl Running {
    pub fn new(number: u64, name: &str, plan: Plan, started: f64) -> Self {
        Self { number, name: name.to_owned(), plan, started, awaiting_picture: false, animated: false, then: None, tint: None }
    }

    pub fn tint(&self, theme: &Theme) -> Option<(&str, Rgba)> {
        let name = self.tint.as_deref()?;
        Some((name, theme.resolve_color(name)?))
    }

    pub fn frame_at(&self, now: f64) -> Frame {
        self.plan.frame_at(self.elapsed(now))
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        if self.awaiting_picture { 0. } else { (now - self.started).max(0.) }
    }

    pub fn awaiting_picture(&self) -> bool {
        self.awaiting_picture
    }

    pub fn flies(&self) -> bool {
        self.plan.flight.is_some()
    }
}

#[derive(Default)]
pub(crate) struct Effects {
    pub(super) first_frame: bool,
    running: Vec<Running>,
    ended: Vec<u64>,
    thens: Vec<String>,
    changed: bool,
}

impl Effects {
    pub(crate) fn running(&self) -> &[Running] {
        &self.running
    }

    pub(crate) fn begin(&mut self, call: Call, plan: Option<Plan>, limit: usize, now: f64) {
        match plan.filter(|_| self.running.len() < limit) {
            Some(plan) => {
                let awaiting_picture = !draws(&call.name);
                let tint = call.options.tint.filter(|_| !awaiting_picture);
                self.running.push(Running {
                    number: 0, name: call.name, plan, started: now, awaiting_picture, animated: false, then: call.options.then, tint,
                });
                self.changed = true;
            }
            None => self.thens.extend(call.options.then),
        }
    }

    fn end_where(&mut self, mut is_over: impl FnMut(&Running) -> bool) {
        let (over, running) = std::mem::take(&mut self.running).into_iter().partition(|effect| is_over(effect));
        self.running = running;
        for effect in over {
            self.changed = true;
            self.ended.extend((effect.number != 0).then_some(effect.number));
            self.thens.extend(effect.then);
        }
    }

    pub(crate) fn shown(&mut self, number: u64, now: f64, length: Option<f64>) {
        let Some(effect) = self.running.iter_mut().find(|effect| effect.number == number && effect.awaiting_picture) else { return };
        effect.started = now;
        effect.awaiting_picture = false;
        effect.animated = length.is_some();
        if let Some(length) = length.filter(|_| !effect.flies()) {
            effect.plan.duration = effect.plan.duration.min(length);
        }
        self.changed = true;
    }

    pub(crate) fn expire(&mut self, now: f64) {
        self.end_where(|effect| !effect.awaiting_picture && now - effect.started >= effect.plan.duration);
    }

    pub(crate) fn number(&mut self, mut begin: impl FnMut(&str, bool) -> u64, mut is_over: impl FnMut(u64) -> bool) {
        for effect in self.running.iter_mut().filter(|effect| effect.number == 0) {
            effect.number = begin(&effect.name, effect.plan.flight.is_some());
        }
        self.end_where(|effect| effect.number == 0 || is_over(effect.number));
    }

    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed) || self.running.iter().any(|effect| effect.flies() && !effect.awaiting_picture)
    }

    pub(crate) fn drain(&mut self) -> Vec<u64> {
        self.first_frame = false;
        self.end_where(|_| true);
        self.thens.clear();
        self.take_ended()
    }

    pub(crate) fn take_ended(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ended)
    }

    pub(crate) fn take_thens(&mut self) -> Vec<String> {
        std::mem::take(&mut self.thens)
    }

    pub(crate) fn moves(&self, renders_frames: bool) -> bool {
        !self.thens.is_empty() || self.running.iter().any(|effect| {
            !effect.awaiting_picture && (effect.flies() || effect.animated || renders_frames && draws(&effect.name))
        })
    }

    pub(crate) fn due(&self) -> Option<f64> {
        self.running.iter().filter(|effect| !effect.awaiting_picture).map(|effect| effect.started + effect.plan.duration).reduce(f64::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::session::Input::{self, Double, Int, List, Null, Record, Text};

    const ROW: Frame = Frame { x: 10., y: 100., width: 200., height: 30. };

    fn host(fields: &[(&str, Input<'_>)]) -> Options {
        Options::from_host(Record(fields)).unwrap()
    }

    #[test]
    fn missing_options_use_the_defaults() {
        for value in [Null, Text("x"), Record(&[]), Record(&[("then", Text(""))])] {
            let options = Options::from_host(value).unwrap();
            assert_eq!(options.then, None);
            assert_eq!([options.elevation, options.scale, options.duration(3.)], [50., 2., 3.]);
            assert_eq!(options.size([200., 30.]), [200., 30.]);
            assert_eq!(options.center(ROW, false), [110., 115.]);
        }
        let options = host(&[("then", Text("land")), ("elevation", Int(20)), ("scale", Double(1.5)), ("duration", Int(-1))]);
        assert_eq!(options.then.as_deref(), Some("land"));
        assert_eq!([options.elevation, options.scale, options.duration(3.)], [20., 1.5, 0.]);
    }

    #[test]
    fn a_tint_is_a_colour_of_the_theme_for_drawn_frames_only() {
        let tint = |value| host(&[("tint", value)]).tint;
        for name in ["text", "#ff0000", "#000000|#ffffff", "nowhere"] {
            assert_eq!(tint(Text(name)).as_deref(), Some(name));
        }
        for value in [Null, Int(3), Text(""), Text("clear"), Text("none"), Text("#12"), List(&[Text("text")])] {
            assert_eq!(tint(value), None);
        }
        let themes = [false, true].map(Theme::standard);
        let inks = |name: &str, tint: &str| {
            let mut effects = Effects::default();
            let options = Options { tint: Some(tint.into()), ..Options::default() };
            let plan = Plan::play(TARGET, &options, false);
            effects.begin(Call { name: name.into(), options, ..call("then") }, plan, 8, 0.);
            themes.each_ref().map(|theme| effects.running()[0].tint(theme).map(|(_, ink)| ink))
        };
        assert_eq!(inks("frames:a:once", "text"), themes.each_ref().map(|theme| Some(theme.token("text"))));
        assert_ne!(themes[0].token("text"), themes[1].token("text"));
        assert_eq!(inks("frames:a:once", "#000000|#ffffff"), [Some([0., 0., 0., 1.]), Some([1.; 4])]);
        assert_eq!(inks("frames:a:once", "nowhere"), [None; 2]);
        assert_eq!(inks("sticker:1", "text"), [None; 2]);
    }

    #[test]
    fn a_size_is_one_number_or_two_sides() {
        let size = |value| host(&[("size", value)]).size([30., 20.]);
        assert_eq!(size(Int(80)), [80.; 2]);
        assert_eq!(size(Int(-8)), [0.; 2]);
        assert_eq!(size(List(&[Int(40), Int(10)])), [40., 10.]);
        assert_eq!(size(List(&[Int(40)])), [40.; 2]);
        assert_eq!(size(List(&[Text("wide"), Int(10)])), [30., 10.]);
        assert_eq!(size(List(&[])), [30.; 2]);
        assert_eq!(size(Text("big")), [30., 20.]);
        assert_eq!(size(Null), [30., 20.]);
    }

    #[test]
    fn numbers_that_are_not_finite_fall_back_to_the_host_defaults() {
        for bad in [Double(f64::NAN), Double(f64::INFINITY), Double(f64::NEG_INFINITY), Text("inf")] {
            let options = host(&[("size", bad), ("inset", bad), ("anchor", Text("leading")), ("elevation", bad), ("scale", bad)]);
            assert_eq!(options.size([200., 30.]), [200., 30.]);
            assert_eq!(options.center(ROW, false), [10., 115.]);
            assert_eq!([options.elevation, options.scale], [50., 2.]);
            assert_eq!(host(&[("size", List(&[bad, Int(12)]))]).size([200., 30.]), [200., 12.]);
            assert_eq!(host(&[("size", List(&[Int(12), bad]))]).size([200., 30.]), [12., 12.]);
        }
    }

    #[test]
    fn the_anchor_follows_the_reading_direction() {
        let center = |anchor, rtl| host(&[("anchor", Text(anchor)), ("inset", Int(14))]).center(ROW, rtl);
        assert_eq!(center("leading", false), [24., 115.]);
        assert_eq!(center("trailing", false), [196., 115.]);
        assert_eq!(center("leading", true), [196., 115.]);
        assert_eq!(center("trailing", true), [24., 115.]);
        assert_eq!(center("top", false), [110., 114.]);
        assert_eq!(center("bottom", false), [110., 116.]);
        assert_eq!(center("elsewhere", false), [110., 115.]);
    }

    #[test]
    fn an_effect_is_centred_on_its_anchor_and_stays_for_its_duration() {
        let plain = Plan::play(ROW, &host(&[]), false).unwrap();
        assert_eq!((plain.frame, plain.duration, plain.flight), (ROW, 3., None));

        let anchored = host(&[
            ("size", Int(80)),
            ("anchor", Text("trailing")),
            ("inset", Int(14)),
            ("duration", Double(1.5)),
        ]);
        let trailing = Plan::play(ROW, &anchored, false).unwrap();
        let expected = Frame {
            x: 156.,
            y: 75.,
            width: 80.,
            height: 80.,
        };
        assert_eq!(trailing.frame, expected);
        assert_eq!(trailing.duration, 1.5);
        assert_eq!(
            Plan::play(ROW, &anchored, true).unwrap().frame,
            Frame {
                x: -16.,
                ..expected
            }
        );
    }

    #[test]
    fn a_flight_bends_away_from_the_target_and_a_short_one_is_straight() {
        let points = |from, to, count: usize| {
            let flight = Flight {
                from,
                to,
                elevation: 50.,
                scale: 1.,
            };
            (0..count)
                .map(|i| flight.point_at(i as f64 / (count - 1) as f64))
                .collect::<Vec<_>>()
        };
        let up = points([30., 270.], [220., 60.], Flight::POINTS);
        assert_eq!(up.len(), 10);
        assert_eq!(up[0], [30., 270.]);
        assert!((up[9][0] - 220.).abs() <= 1e-9);
        assert!((up[9][1] - 60.).abs() <= 1e-9);
        assert!(up[4][1] > 270.);
        let down = points([30., 60.], [220., 270.], Flight::POINTS);
        assert!(down[3][1] < 60.);

        let short = points([10., 10.], [14., 12.], 3);
        assert_eq!(short, [[10., 10.], [12., 11.], [14., 12.]]);
        assert_ne!(points([0., 0.], [5., 0.], 3)[1][1], 0.);
        assert_ne!(points([0., 0.], [0., 5.], 3)[1][1], 2.5);
    }

    #[test]
    fn the_parabola_matches_the_reaction_flight_in_unflipped_space() {
        let unflip = |[x, y]: [f64; 2]| [x, 400. - y];
        assert_eq!(Flight::POINTS, 10);
        for (from, to) in [([20., 300.], [200., 60.]), ([250., 40.], [30., 350.])] {
            let flight = Flight { from, to, elevation: 50., scale: 1. };
            let ([x1, y1], [x3, y3]) = (unflip(from), unflip(to));
            let x2 = (x1 + x3) / 2.;
            let y2 = y1 - if y1 < y3 { 50. } else { -50. };
            let d = (x1 - x2) * (x1 - x3) * (x2 - x3);
            let a = (x3 * (y2 - y1) + x2 * (y1 - y3) + x1 * (y3 - y2)) / d;
            let b = (x1 * x1 * (y2 - y3) + x3 * x3 * (y1 - y2) + x2 * x2 * (y3 - y1)) / d;
            let c = (x2 * x2 * (x3 * y1 - x1 * y3) + x2 * (x1 * x1 * y3 - x3 * x3 * y1) + x1 * x3 * (x3 - x1) * y2) / d;
            for step in 0..10 {
                let k = step as f64 / 9.;
                let x = x1 * (1. - k) + x3 * k;
                let [rx, ry] = unflip([x, a * x * x + b * x + c]);
                let [ox, oy] = flight.point(step);
                assert!((rx - ox).abs() <= 0.001, "x at {step} for {from:?} to {to:?}: {rx} != {ox}");
                assert!((ry - oy).abs() <= 0.01, "y at {step} for {from:?} to {to:?}: {ry} != {oy}");
            }
        }
        let vertical = Flight { from: [10., 100.], to: [10., 10.], elevation: 50., scale: 1. };
        for step in 0..10 {
            assert!(vertical.point(step).iter().all(|n| n.is_finite()), "vertical flight at {step}");
        }
    }

    #[test]
    fn a_flight_ends_centred_on_its_target() {
        let start = Frame { x: 20., y: 260., width: 20., height: 20. };
        let options = host(&[("size", Int(26)), ("elevation", Int(30)), ("scale", Double(1.5))]);
        let plan = Plan::fly(start, ROW, &options).unwrap();
        assert_eq!(plan.frame, Frame { x: 97., y: 102., width: 26., height: 26. });
        assert_eq!(plan.duration, 0.2);
        assert_eq!(plan.flight, Some(Flight { from: [30., 270.], to: [110., 115.], elevation: 30., scale: 1.5 }));
        assert_eq!(Plan::fly(start, ROW, &host(&[])).unwrap().frame, ROW);
    }

    #[test]
    fn nothing_runs_without_area_or_flight_time() {
        let empty = Frame { width: 0., ..ROW };
        let zero = host(&[("duration", Int(0))]);
        assert!(Plan::play(empty, &host(&[]), false).is_none());
        assert!(Plan::play(empty, &host(&[("size", Int(20))]), false).is_some());
        assert!(Plan::play(ROW, &host(&[("size", List(&[Int(20), Int(-1)]))]), false).is_none());
        assert!(Plan::fly(ROW, empty, &host(&[])).is_none());
        assert!(Plan::fly(ROW, ROW, &zero).is_none());
        assert!(Plan::play(ROW, &zero, false).is_some());
        assert!(Plan::fly(empty, ROW, &host(&[])).is_some());
    }

    #[test]
    fn a_flight_grows_on_its_way_and_lands_at_its_own_size() {
        let start = Frame { x: 0., y: 200., width: 20., height: 20. };
        let plan = Plan::fly(start, ROW, &host(&[("size", Int(20)), ("duration", Int(2))])).unwrap();
        let flight = Flight { from: [10., 210.], to: [110., 115.], elevation: 50., scale: 2. };
        assert_eq!(plan.flight, Some(flight));
        let path: [[f64; 2]; 10] = std::array::from_fn(|i| flight.point_at(i as f64 / 9.));
        let step = 2. / 9.;
        let grown = 20. + 40. / 9.;
        let expected = [
            (-1., path[0], 20.), (0., path[0], 20.), (step, path[1], grown),
            (step * 8., path[8], grown), (2., path[9], 20.), (9., path[9], 20.),
        ];
        for (time, [x, y], side) in expected {
            let frame = plan.frame_at(time);
            assert!((frame.x + frame.width / 2. - x).abs() < 0.001);
            assert!((frame.y + frame.height / 2. - y).abs() < 0.001);
            assert!((frame.width - side).abs() < 0.001);
            assert!((frame.height - side).abs() < 0.001);
        }
        let top = plan.frame_at(1.);
        assert!((top.width - 40.).abs() < 0.001);
        assert!((top.y + top.height / 2. - (path[4][1] + path[5][1]) / 2.).abs() < 0.001);
        assert!(top.y + top.height / 2. > 210.);
        assert_eq!(Plan::play(ROW, &host(&[]), false).unwrap().frame_at(1.), ROW);
    }

    const TARGET: Frame = Frame { x: 100., y: 40., width: 30., height: 20. };

    fn call(then: &str) -> Call {
        Call { flies: false, name: "frames:a:once".into(), from: Place::Nowhere, at: "seat".into(), options: Options { then: Some(then.into()), ..Options::default() } }
    }

    #[test]
    fn only_a_frames_name_with_a_known_form_is_the_engines_own() {
        assert!(draws("frames:a:once") && draws("frames:a:loop") && draws("frames:a:still"));
        for name in ["", "sticker", "frames", "lottie:a", "image:a"] {
            assert!(!draws(name), "{name}");
        }
    }

    #[test]
    fn a_played_effect_sits_at_its_anchor_with_its_size_and_three_seconds() {
        let plain = Plan::play(TARGET, &Options::default(), false).unwrap();
        assert_eq!((plain.frame, plain.duration, plain.flight), (TARGET, 3., None));
        let options = |anchor: &str| Options { anchor: anchor.into(), inset: 4., size: Some(Sides::One(10.)), ..Options::default() };
        let x = |anchor: &str, rtl| Plan::play(TARGET, &options(anchor), rtl).unwrap().frame.x + 5.;
        assert_eq!([x("leading", false), x("trailing", false), x("leading", true), x("trailing", true)], [104., 126., 126., 104.]);
        let y = |anchor: &str| Plan::play(TARGET, &options(anchor), false).unwrap().frame.y + 5.;
        assert_eq!([y("top"), y("bottom"), y("center"), y("else")], [44., 56., 50., 50.]);
        let sized = |size| Plan::play(TARGET, &Options { size: Some(size), ..Options::default() }, false).map(|plan| [plan.frame.width, plan.frame.height]);
        assert_eq!(sized(Sides::Two(Some(8.), None)), Some([8., 8.]));
        assert_eq!(sized(Sides::Two(None, Some(6.))), Some([30., 6.]));
        assert_eq!(sized(Sides::Two(None, None)), Some([30., 30.]));
        assert_eq!((sized(Sides::One(0.)), sized(Sides::One(-3.)), sized(Sides::Two(Some(4.), Some(0.)))), (None, None, None));
        let lasting = |duration| Plan::play(TARGET, &Options { duration: Some(duration), ..Options::default() }, false).unwrap().duration;
        assert_eq!([lasting(1.5), lasting(-2.)], [1.5, 0.]);
    }

    #[test]
    fn a_flight_bends_away_from_the_target_and_grows_halfway() {
        let start = Frame { x: 0., y: 190., width: 20., height: 20. };
        let plan = Plan::fly(start, TARGET, &Options::default()).unwrap();
        let flight = plan.flight.unwrap();
        assert_eq!((flight.from, flight.to, plan.duration, plan.frame), ([10., 200.], [115., 50.], 0.2, TARGET));
        assert_eq!((flight.pose(0.), flight.pose(1.)), (([10., 200.], 1.), ([115., 50.], 1.)));
        let (middle, scale) = flight.pose(0.5);
        assert_eq!(scale, 2.);
        assert!((middle[0] - 62.5).abs() < 1e-9 && middle[1] > 200., "{middle:?}");
        let down = Flight { from: [0., 0.], to: [100., 100.], elevation: 50., scale: 1. };
        assert!(down.pose(0.5).0[1] < 0.);
        let short = Flight { from: [0., 0.], to: [4., 4.], elevation: 50., scale: 3. };
        assert_eq!(short.pose(0.5), ([2., 2.], 3.));
        let halfway = plan.frame_at(0.1);
        assert_eq!([halfway.width, halfway.height, halfway.x + 30.], [60., 40., middle[0]]);
        assert_eq!((plan.frame_at(-1.), plan.frame_at(9.)), (around([10., 200.], [30., 20.]), TARGET));
        assert_eq!(Plan::fly(start, TARGET, &Options { duration: Some(0.), ..Options::default() }), None);
        assert_eq!(Plan::fly(start, TARGET, &Options { size: Some(Sides::One(0.)), ..Options::default() }), None);
    }

    const WILD: [f64; 3] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    const START: Frame = Frame { x: 0., y: 190., width: 20., height: 20. };

    fn both(options: &Options) -> [Option<Plan>; 2] {
        [Plan::play(TARGET, options, false), Plan::fly(START, TARGET, options)]
    }

    #[test]
    fn an_effect_with_a_size_that_is_not_finite_is_refused() {
        for wild in WILD {
            for size in [Sides::One(wild), Sides::Two(Some(wild), Some(4.)), Sides::Two(Some(4.), Some(wild)), Sides::Two(None, Some(wild))] {
                assert_eq!(both(&Options { size: Some(size.clone()), ..Options::default() }), [None, None], "{size:?}");
            }
            assert_eq!(both(&Options { scale: wild, ..Options::default() }), [None, None], "scale {wild}");
        }
    }

    #[test]
    fn an_effect_with_a_place_or_a_distance_that_is_not_finite_is_refused() {
        for wild in WILD {
            assert_eq!(both(&Options { inset: wild, anchor: "top".into(), ..Options::default() }), [None, None], "inset {wild}");
            assert_eq!(both(&Options { elevation: wild, ..Options::default() }), [None, None], "elevation {wild}");
            for side in 0..4 {
                let mut sides = [0., 190., 20., 20.];
                sides[side] = wild;
                let rect = Frame { x: sides[0], y: sides[1], width: sides[2], height: sides[3] };
                assert_eq!(Plan::fly(rect, TARGET, &Options::default()), None, "start {side} {wild}");
                assert_eq!(Plan::fly(START, rect, &Options::default()), None, "target {side} {wild}");
                assert_eq!(Plan::play(rect, &Options::default(), false), None, "seat {side} {wild}");
            }
        }
        let far = Frame { x: f64::MAX, y: 0., width: f64::MAX, height: 0. };
        let overflow = Frame { width: f64::MAX, height: 10., ..far };
        assert_eq!(Plan::play(overflow, &Options::default(), false), None);
        assert_eq!(Plan::fly(START, overflow, &Options::default()), None);
        let high = Frame { y: f64::MAX, ..TARGET };
        assert_eq!(Plan::fly(START, high, &Options::default()), None);
        let plan = Plan::fly(far, TARGET, &Options::default()).unwrap();
        assert!(is_finite(plan.frame_at(0.)) && is_finite(plan.frame_at(0.1)));
    }

    #[test]
    fn an_effect_with_a_duration_that_is_not_finite_is_refused() {
        for wild in WILD {
            assert_eq!(both(&Options { duration: Some(wild), ..Options::default() }), [None, None], "{wild}");
        }
        let mut effects = Effects::default();
        let mut call = call("refused");
        call.options.duration = Some(f64::INFINITY);
        let plan = Plan::play(TARGET, &call.options, false);
        effects.begin(call, plan, 8, 1.);
        assert_eq!((effects.running().len(), effects.due(), effects.take_thens()), (0, None, vec!["refused".to_owned()]));
    }

    #[test]
    fn an_oversized_effect_is_drawn_no_larger_than_the_largest_side() {
        let sized = |size| both(&Options { size: Some(size), ..Options::default() }).map(|plan| plan.map(|plan| [plan.frame.width, plan.frame.height]));
        assert_eq!(sized(Sides::One(1e9)), [Some([MAX_SIDE; 2]); 2]);
        assert_eq!(sized(Sides::Two(Some(f64::MAX), Some(7.))), [Some([MAX_SIDE, 7.]); 2]);
        assert_eq!(sized(Sides::Two(None, Some(MAX_SIDE + 1.))), [Some([30., MAX_SIDE]); 2]);
        assert_eq!(sized(Sides::One(MAX_SIDE)), [Some([MAX_SIDE; 2]); 2]);
        let wide = Frame { width: 1e7, height: 1e7, ..TARGET };
        assert_eq!(Plan::play(wide, &Options::default(), false).map(|plan| [plan.frame.width, plan.frame.height]), Some([MAX_SIDE; 2]));
        let grown = Plan::fly(START, TARGET, &Options { scale: 1e12, size: Some(Sides::One(100.)), ..Options::default() }).unwrap();
        assert_eq!(grown.flight.unwrap().scale, MAX_SIDE);
        let halfway = grown.frame_at(0.1);
        assert_eq!([halfway.width, halfway.height], [MAX_SIDE; 2]);
    }

    #[test]
    fn a_flight_from_too_far_starts_at_the_longest_distance_from_its_target() {
        let length = |flight: Flight| (flight.from[0] - flight.to[0]).hypot(flight.from[1] - flight.to[1]);
        let from = |x: f64, y: f64| Plan::fly(Frame { x, y, width: 0., height: 0. }, TARGET, &Options::default()).unwrap().flight.unwrap();
        let level = from(1e9, 50.);
        assert_eq!((level.from, level.to), ([115. + MAX_DISTANCE, 50.], [115., 50.]));
        for flight in [from(-1e12, 1e12), from(1e300, -1e300), from(115., -1e7)] {
            assert!((length(flight) - MAX_DISTANCE).abs() < 1e-6, "{flight:?}");
        }
        let near = from(115. + MAX_DISTANCE, 50.);
        assert_eq!(near.from, [115. + MAX_DISTANCE, 50.]);
        let high = Plan::fly(START, TARGET, &Options { elevation: 1e12, ..Options::default() }).unwrap().flight.unwrap();
        let low = Plan::fly(START, TARGET, &Options { elevation: -1e12, ..Options::default() }).unwrap().flight.unwrap();
        assert_eq!((high.elevation, low.elevation), (MAX_DISTANCE, -MAX_DISTANCE));
        let inset = Plan::play(TARGET, &Options { anchor: "top".into(), inset: 1e12, size: Some(Sides::One(10.)), ..Options::default() }, false).unwrap();
        assert_eq!(inset.frame.y + 5., 40. + MAX_DISTANCE);
    }

    #[test]
    fn an_overlong_effect_lasts_no_longer_than_the_longest_duration() {
        let lasting = |duration| both(&Options { duration: Some(duration), ..Options::default() }).map(|plan| plan.map(|plan| plan.duration));
        assert_eq!(lasting(1e9), [Some(MAX_DURATION); 2]);
        assert_eq!(lasting(f64::MAX), [Some(MAX_DURATION); 2]);
        assert_eq!(lasting(MAX_DURATION), [Some(MAX_DURATION); 2]);
        assert_eq!(lasting(59.), [Some(59.); 2]);
        assert_eq!(lasting(-1e9), [Some(0.), None]);
        let mut effects = Effects::default();
        let mut call = call("late");
        call.options.duration = Some(1e9);
        let plan = Plan::play(TARGET, &call.options, false);
        effects.begin(call, plan, 8, 10.);
        assert_eq!(effects.due(), Some(10. + MAX_DURATION));
        effects.expire(10. + MAX_DURATION);
        assert_eq!((effects.running().len(), effects.take_thens()), (0, vec!["late".to_owned()]));
    }

    #[test]
    fn a_named_effect_waits_for_the_first_picture_and_ends_on_its_last_frame() {
        let mut effects = Effects::default();
        let mut named = call("land");
        named.name = "effect:9".into();
        effects.begin(named, Plan::play(TARGET, &Options::default(), false), 8, 1.);
        effects.number(|_, _| 1, |_| false);
        effects.expire(9.);
        assert_eq!((effects.due(), effects.moves(true), effects.running()[0].elapsed(9.)), (None, false, 0.));
        effects.shown(1, 9., Some(0.5));
        assert_eq!((effects.due(), effects.moves(true)), (Some(9.5), true));
        effects.shown(1, 9.4, Some(0.5));
        effects.expire(9.4);
        assert_eq!(effects.running().len(), 1);
        effects.expire(9.6);
        assert_eq!((effects.take_thens(), effects.take_ended()), (vec!["land".to_owned()], vec![1]));
        effects.expire(10.);
        assert!(effects.take_thens().is_empty());
    }

    #[test]
    fn a_named_flight_waits_at_its_start_then_keeps_its_path_duration() {
        let mut effects = Effects::default();
        let mut named = call("land");
        named.name = "sticker:1".into();
        let start = Frame { x: 20., y: 260., width: 20., height: 20. };
        let seat = Frame { x: 200., y: 40., width: 40., height: 40. };
        let plan = Plan::fly(start, seat, &Options { duration: Some(0.9), size: Some(Sides::One(26.)), ..Options::default() });
        effects.begin(named, plan, 8, 1.);
        effects.number(|_, _| 1, |_| false);
        assert_eq!(effects.running()[0].frame_at(9.), Frame { x: 17., y: 257., width: 26., height: 26. });
        effects.shown(1, 9., Some(0.5));
        let middle = effects.running()[0].frame_at(9.3);
        let expected = Flight { from: [30., 270.], to: [220., 60.], elevation: 50., scale: 1. }.point(3);
        assert!((middle.x + middle.width / 2. - expected[0]).abs() < 0.01);
        assert!((middle.y + middle.height / 2. - expected[1]).abs() < 0.01);
        effects.expire(9.6);
        assert!(effects.moves(true));
        effects.expire(9.91);
        assert_eq!(effects.take_thens(), ["land"]);
        assert!(effects.running().is_empty());
        effects.expire(12.);
        assert!(effects.take_thens().is_empty());
    }

    #[test]
    fn named_effects_keep_their_anchor_and_reject_a_fourth_and_fifth_at_the_limit() {
        let mut effects = Effects::default();
        let seat = Frame { x: 200., y: 40., width: 40., height: 40. };
        let options = Options {
            size: Some(Sides::One(80.)), anchor: "trailing".into(), inset: 14., duration: Some(2.), ..Options::default()
        };
        let plan = Plan::play(seat, &options, false);
        for _ in 0..5 {
            let mut named = call("land");
            named.name = "effect:9".into();
            effects.begin(named, plan, 3, 1.);
        }
        assert_eq!((effects.running().len(), effects.take_thens().len()), (3, 2));
        let mut next = 0;
        effects.number(|_, _| { next += 1; next }, |_| false);
        for number in 1..=3 {
            effects.shown(number, 1., None);
        }
        assert_eq!(effects.due(), Some(3.));
        assert!(!effects.moves(true));
        effects.expire(2.9);
        assert_eq!(effects.running()[0].frame_at(2.9), Frame { x: 186., y: 20., width: 80., height: 80. });
        effects.expire(3.1);
        assert!(effects.running().is_empty());
        assert_eq!(effects.take_thens(), ["land", "land", "land"]);
    }

    #[test]
    fn an_effect_ends_by_its_time_or_by_its_number_and_names_its_handler_once() {
        let mut effects = Effects::default();
        let plan = Plan::play(TARGET, &Options::default(), false);
        effects.begin(call("first"), plan, 8, 10.);
        effects.begin(call("second"), plan, 8, 11.);
        assert_eq!((effects.due(), effects.moves(false), effects.moves(true)), (Some(13.), false, true));
        let mut next = 0;
        effects.number(|name, flies| {
            next += 1;
            assert_eq!((name, flies), ("frames:a:once", false));
            next
        }, |_| false);
        effects.number(|_, _| unreachable!(), |_| false);
        assert_eq!(effects.running().iter().map(|effect| effect.number).collect::<Vec<_>>(), [1, 2]);
        effects.expire(12.9);
        assert_eq!((effects.running().len(), effects.take_thens().len()), (2, 0));
        assert!(effects.take_changed() && !effects.take_changed());
        effects.number(|_, _| unreachable!(), |number| number == 2);
        effects.number(|_, _| unreachable!(), |number| number == 2);
        assert!(effects.take_changed() && !effects.take_changed());
        assert_eq!((effects.take_thens(), effects.take_ended(), effects.due()), (vec!["second".to_owned()], vec![2], Some(13.)));
        effects.expire(13.);
        assert!(effects.moves(false));
        assert_eq!((effects.take_thens(), effects.take_ended(), effects.due(), effects.moves(true)), (vec!["first".to_owned()], vec![1], None, false));
    }

    #[test]
    fn an_effect_without_a_plan_a_number_or_a_free_place_only_names_its_handler() {
        let mut effects = Effects::default();
        effects.begin(call("planless"), None, 8, 0.);
        let plan = Plan::play(TARGET, &Options::default(), false);
        for _ in 0..8 {
            effects.begin(call("kept"), plan, limit(Trust::User), 0.);
        }
        effects.begin(call("ninth"), plan, limit(Trust::User), 0.);
        assert_eq!((effects.running().len(), effects.take_thens()), (8, vec!["planless".to_owned(), "ninth".to_owned()]));
        assert_eq!((limit(Trust::App), limit(Trust::User), limit(Trust::Untrusted)), (64, 8, 8));
        let mut asked = 0;
        effects.number(|_, _| {
            asked += 1;
            if asked == 3 { 0 } else { asked }
        }, |_| false);
        assert_eq!((effects.running().len(), effects.take_thens(), effects.take_ended()), (7, vec!["kept".to_owned()], vec![]));
        let flight = Plan::fly(Frame { x: 0., y: 0., width: 2., height: 2. }, TARGET, &Options::default());
        effects.begin(Call { flies: true, ..call("flown") }, flight, 64, 5.);
        assert!(effects.moves(false) && effects.running().last().unwrap().flies());
        assert_eq!(effects.running().last().unwrap().frame_at(5.2), TARGET);
    }
}
