use super::host::{Plan, with_plan};
use super::*;
use crate::session::Input;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LayerSurface {
    pub colors: usize,
    pub pictures: usize,
    pub is_shape: bool,
    pub is_gradient: bool,
    pub is_contents: bool,
    pub mixes_color: bool,
}

#[derive(Default)]
pub struct LayerTrack {
    pub name: &'static str,
    pub path: &'static str,
    pub width: usize,
    pub values: Vec<f64>,
    pub times: Vec<f64>,
    pub curves: Vec<[f64; 4]>,
    pub whole: Option<[f64; 4]>,
    pub duration: f64,
    pub since: Option<f64>,
    pub delay: f64,
    pub offset: f64,
    pub additive: bool,
    pub fills_before: bool,
    pub fills_after: bool,
    pub stays: bool,
    pub repeats: bool,
    pub discrete: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LayerPose {
    pub model: [f64; 16],
    pub size: loom_motion::Size,
    pub anchor: loom_motion::Point,
    pub pivot: loom_motion::Point,
    pub opacity: f64,
    pub flipped: bool,
    pub has_pivot: bool,
    pub leaves: bool,
}

impl LayerPose {
    pub fn track(&self, kind: u8, duration: f64, count: usize) -> Option<LayerTrack> {
        let (enter, exit, path, width) = match kind {
            6 => ("loom.appear", "loom.retireScale", "transform", 16),
            9 => ("loom.appearOpacity", "loom.retire", "opacity", 1),
            10 => ("loom.appear", "loom.retireScale", "position", 2),
            11 => ("loom.appearSlide", "loom.retireSlide", "position", 2),
            _ => return None,
        };
        Some(LayerTrack {
            name: if self.leaves { exit } else { enter },
            path, width, duration,
            additive: width == 2,
            stays: self.leaves,
            fills_before: true,
            fills_after: self.leaves,
            times: Vec::with_capacity(count),
            values: Vec::with_capacity(count * width),
            ..Default::default()
        })
    }

    pub fn scale(&self, factor: f64) -> Matrix {
        let mut pivot = if self.has_pivot && !self.leaves {
            self.pivot
        } else {
            loom_motion::Point { x: self.size.width * 0.5, y: self.size.height * 0.5 }
        };
        pivot.x -= self.size.width * self.anchor.x;
        pivot.y -= self.size.height * self.anchor.y;
        Matrix(self.model).concat(Matrix::IDENTITY.scaled_about(factor, pivot))
    }
}

#[test]
fn a_hosted_view_scales_around_its_middle_or_its_pivot() {
    let mut pose = LayerPose {
        model: Matrix::IDENTITY.0,
        size: loom_motion::Size { width: 80., height: 30. },
        pivot: loom_motion::Point { x: 80., y: 30. },
        ..Default::default()
    };
    for (x, y, pivot, shift) in [(0.5, 0.5, false, [0., 0.]), (0., 0., false, [20., 7.5]), (0.5, 0., true, [20., 15.])] {
        pose.anchor = loom_motion::Point { x, y };
        pose.has_pivot = pivot;
        let m = pose.scale(0.5).0;
        assert_eq!([m[0], m[5]], [0.5, 0.5]);
        assert_eq!([m[12], m[13]], shift);
    }
    pose.model = Matrix::IDENTITY.translated(6., -4., 0.).0;
    assert_eq!(pose.scale(0.5).0[12..14], [23., 13.]);
    pose.leaves = true;
    assert_eq!(pose.scale(0.5).0[12..14], [3., 5.5]);
}

fn read<T>(input: Input<'_>, name: &str, read: impl FnOnce(Values<'_>, Value) -> Option<T>) -> Option<T> {
    let Input::Record(fields) = input else { return None };
    let constants = crate::binary::Constants::default();
    let mut arena = crate::values::Arena::default();
    let value = fields.iter().find(|field| field.0 == name)?.1.value(&constants, &mut arena).ok()?;
    read(Values { constants: &constants, arena: &arena }, value)
}

fn number(input: Input<'_>, name: &str) -> Option<f64> {
    read(input, name, |values, value| values.double(value))
}

fn flag(input: Input<'_>, name: &str) -> bool {
    read(input, name, |values, value| Some(truthy(values, value))).unwrap_or(false)
}

fn points(timing: Timing) -> [f64; 4] {
    timing.control_points().map(|point| f64::from(point as f32))
}

fn least(value: f64) -> f64 {
    if value >= 0. { value } else { 0. }
}

fn pairs(a: Option<&Vec<f64>>, b: Option<&Vec<f64>>) -> Option<Vec<f64>> {
    let (a, b) = (a?, b?);
    (a.len() == b.len()).then(|| a.iter().zip(b).flat_map(|(&a, &b)| [a, b]).collect())
}

fn channels(values: Values<'_>, plan: &Plan<'_>, surface: LayerSurface, is_absolute: bool) -> Vec<LayerTrack> {
    let numbers = |name| plan.numbers.iter().find(|track| track.0 == name).map(|track| &track.1);
    let params = |name| plan.params.iter().find(|track| track.0 == name).map(|track| &track.1);
    let lists = |name| plan.lists.iter().find(|track| track.0 == name).map(|track| track.1.iter());
    let track = |name, path, width, values| LayerTrack { name, path, width, values, ..Default::default() };
    let mut channels = Vec::new();
    if is_absolute {
        channels.extend(pairs(numbers("x"), numbers("y")).map(|places| track("position", "position", 2, places)));
        channels.extend(pairs(numbers("width"), numbers("height")).map(|sizes| {
            track("bounds", "bounds", 2, sizes.into_iter().map(least).collect())
        }));
    }
    let turns = lists("matrix")
        .map(|frames| frames.filter_map(|&frame| matrix(values, frame)).flat_map(|turn| turn.0).collect())
        .or_else(|| Some(numbers("scale")?.iter().flat_map(|&s| Matrix::affine(Affine([s, 0., 0., s, 0., 0.])).0).collect()));
    channels.extend(turns.map(|turns| track("transform", "transform", 16, turns)));
    if !is_absolute {
        for (name, is_across) in [("x", true), ("y", false)] {
            channels.extend(numbers(name).map(|offsets| LayerTrack {
                additive: true,
                ..track(name, "position", 2, offsets.iter().flat_map(|&by| if is_across { [by, 0.] } else { [0., by] }).collect())
            }));
        }
        for (name, path) in [("width", "bounds.size.width"), ("height", "bounds.size.height")] {
            channels.extend(numbers(name).map(|sizes| track(name, path, 1, sizes.clone())));
        }
    }
    for name in ["cornerRadius", "opacity"] {
        channels.extend(numbers(name).map(|items| track(name, name, 1, items.clone())));
    }
    if surface.mixes_color {
        let path = if surface.is_shape { "fillColor" } else { "backgroundColor" };
        channels.extend(params("color").map(|parts| track("color", path, 1, parts.clone())));
    }
    if !surface.is_gradient { return channels }
    channels.extend(pairs(params("endX"), params("endY")).map(|ends| track("endPoint", "endPoint", 2, ends)));
    let stops = lists("gradientStops").filter(|_| surface.colors > 0).and_then(|frames| {
        let mut stops = Vec::new();
        for (index, &frame) in frames.enumerate() {
            let row = letters::list(values, Some(frame)).unwrap_or_default().iter();
            stops.extend(row.filter_map(|&stop| values.double(stop)).map(|stop| least(stop).min(1.)));
            if stops.len() != (index + 1) * surface.colors { return None }
        }
        Some(stops)
    });
    channels.extend(stops.map(|stops| track("gradientStops", "locations", surface.colors, stops)));
    channels
}

pub fn tracks(input: Input<'_>, surface: LayerSurface) -> Option<(usize, Vec<LayerTrack>)> {
    if let Input::List([Input::Text("captureHint"), Input::Double(shown)]) = input {
        use crate::controls::capture_hint::{FADE_IN, VISIBLE_DURATION, FADE_OUT};
        let duration = VISIBLE_DURATION + FADE_OUT;
        return Some((0, vec![LayerTrack {
            path: "opacity",
            width: 1,
            values: vec![shown.clamp(0., 1.), 1., 1., 0.],
            times: vec![0., FADE_IN / duration, VISIBLE_DURATION / duration, 1.],
            duration,
            ..Default::default()
        }]));
    }
    match surface {
        LayerSurface { is_contents: false, .. } => Some((0, run(input, surface)?)),
        LayerSurface { pictures: 0, .. } => Some((0, vec![fade(input)?])),
        _ => Some(pictures(input, surface.pictures - 1)),
    }
}

fn run(input: Input<'_>, surface: LayerSurface) -> Option<Vec<LayerTrack>> {
    number(input, "duration").filter(|&duration| duration > 0.)?;
    let (is_absolute, keeps) = (flag(input, "absolute"), flag(input, "keep"));
    let whole = read(input, "timelineCurve", timing).map(points);
    with_plan(input, |values, plan| {
        let mut tracks = channels(values, &plan, surface, is_absolute);
        let has_matrix = plan.lists.iter().any(|track| track.0 == "matrix");
        let Plan { options, timing, .. } = plan;
        let is_alone = !is_absolute && tracks.len() == 1;
        let is_late = options.delay > 0. || options.since.is_some();
        for track in &mut tracks {
            let count = track.values.len() / track.width;
            let source = if track.name == "transform" {
                if has_matrix { "matrix" } else { "scale" }
            } else {
                track.name
            };
            let own = timing.iter().rfind(|own| own.0 == source).map(|own| own.1);
            track.curves = match (whole, own, options.curves.last()) {
                (Some(_), ..) => Vec::new(),
                (None, None, Some(&last)) => {
                    (0..count - 1).map(|at| points(*options.curves.get(at).unwrap_or(&last))).collect()
                }
                (None, own, _) => vec![points(own.unwrap_or(options.timing))],
            };
            track.times = options.times.clone().filter(|times| times.len() == count).unwrap_or_default();
            if is_alone { track.name = "" }
            (track.whole, track.duration) = (whole, options.duration);
            (track.since, track.delay) = (options.since, options.delay);
            (track.fills_before, track.fills_after, track.stays) = (is_late, keeps, keeps);
        }
        tracks
    })
}

fn fade(input: Input<'_>) -> Option<LayerTrack> {
    read(input, "transition", |values, value| (text(values, value) == Some("fade")).then_some(()))?;
    let duration = number(input, "duration").filter(|&duration| duration > 0.)?.min(60.);
    let whole = read(input, "curve", timing).map(points);
    Some(LayerTrack { path: "transition", width: 1, values: vec![0., 1.], whole, duration, ..Default::default() })
}

fn pictures(input: Input<'_>, last: usize) -> (usize, Vec<LayerTrack>) {
    let frame = read(input, "frame", |values, value| values.integer(value)).unwrap_or(0);
    let shown = usize::try_from(frame.max(0)).map_or(last, |frame| frame.min(last));
    let finite = |name| number(input, name).filter(|number| number.is_finite());
    let duration = finite("duration").filter(|&duration| last > 0 && duration > 0.);
    let track = duration.map(|duration| {
        let repeats = flag(input, "repeat");
        LayerTrack {
            path: "contents",
            width: 1,
            duration,
            since: finite("since"),
            offset: finite("offset").unwrap_or(0.),
            stays: repeats,
            repeats,
            discrete: true,
            ..Default::default()
        }
    });
    (shown, Vec::from_iter(track))
}

#[test]
fn a_capture_hint_fades_from_its_shown_opacity_and_holds_before_leaving() {
    let (_, tracks) = tracks(Input::List(&[Input::Text("captureHint"), Input::Double(0.4)]), LayerSurface::default()).unwrap();
    assert_eq!(tracks.len(), 1);
    let track = &tracks[0];
    assert_eq!(track.path, "opacity");
    assert_eq!(track.duration, 2.8);
    assert_eq!(track.values, [0.4, 1., 1., 0.]);
    assert_eq!(track.times, [0., 0.15 / 2.8, 2.5 / 2.8, 1.]);
}

#[test]
fn one_curve_covers_the_values_and_their_key_times() {
    use crate::session::Input::{Double, Int, List, Record};
    use loom_motion::TimingCurve;
    use loom_motion::layer_motion::runs::{Playback, Run, Value::Number};

    let (_, tracks) = tracks(Record(&[
        ("opacity", List(&[Int(0), Double(0.2), Int(1)])),
        ("times", List(&[Int(0), Double(0.25), Int(1)])),
        ("timelineCurve", List(&[Double(0.4), Int(0), Double(0.2), Int(1)])),
        ("duration", Int(1)),
    ]), LayerSurface::default()).unwrap();
    let [track] = tracks.as_slice() else { panic!() };
    assert_eq!(track.path, "opacity");
    assert!(track.curves.is_empty());
    let options = KeyframeOptions { times: Some(track.times.clone()), ..Default::default() };
    let run = Run::keyframes(
        track.path,
        track.values.iter().copied().map(Number).collect(),
        Playback::new(track.delay, track.duration),
        Segments::new(track.values.len(), &options, None),
        track.whole.map(TimingCurve::new),
    );
    for (time, expected) in [(0.25, 0.18927), (0.5, 0.7606), (0.75, 0.95666)] {
        let Some(Number(shown)) = run.value_at(time) else { panic!() };
        assert!((shown - expected).abs() <= 0.0001, "{time}: {shown}");
    }
}

#[test]
fn replacing_then_removing_a_hosted_fade_completes_each_run_once() {
    use crate::session::Input::{Int, List, Record};
    use loom_motion::layer_motion::runs::{Playback, Run, Runs, Value::Number};

    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    for (id, start, end) in [(1, 0, 1), (2, 1, 0)] {
        let (_, tracks) = tracks(Record(&[
            ("opacity", List(&[Int(start), Int(end)])),
            ("duration", Int(10)),
        ]), LayerSurface::default()).unwrap();
        let [track] = tracks.as_slice() else { panic!() };
        assert_eq!((track.name, track.path), ("", "opacity"));
        let options = KeyframeOptions {
            curves: track.curves.iter().copied().map(Timing::Bezier).collect(),
            ..Default::default()
        };
        let mut run = Run::keyframes(
            track.path,
            track.values.iter().copied().map(Number).collect(),
            Playback::new(track.delay, track.duration),
            Segments::new(track.values.len(), &options, None),
            None,
        );
        run.completion = Some(id);
        runs.add("fade", run, 0., &mut ends);
    }
    assert_eq!(ends, [(1, false)]);
    assert_eq!(runs.value("opacity", 0., &Number(1.), false), Some(Number(1.)));
    runs.remove_all(&mut ends);
    assert_eq!(ends, [(1, false), (2, false)]);
    assert!(runs.is_empty());
    runs.advance(20., &mut ends);
    assert_eq!(ends, [(1, false), (2, false)]);
}

#[test]
fn transform_track_keeps_scale_and_matrix_own_curves() {
    use crate::session::Input::{Double, Int, List, Record, Text};

    let ease_in = points(super::super::timing::named_timing("easeIn").unwrap());
    let ease_in_out = points(super::super::timing::named_timing("easeInOut").unwrap());
    let linear = points(Timing::LINEAR);
    let m0 = List(&[Int(1), Int(0), Int(0), Int(1), Int(0), Int(0)]);
    let m1 = List(&[Int(2), Int(0), Int(0), Int(2), Int(0), Int(0)]);
    let m2 = List(&[Int(1), Int(0), Int(0), Int(1), Int(0), Int(10)]);

    let (_, scaled) = tracks(
        Record(&[
            ("scale", List(&[Double(0.5), Int(1), Double(1.5)])),
            ("duration", Int(1)),
            ("curve", Text("easeOut")),
            ("scaleCurve", Text("easeInOut")),
            ("curves", List(&[Text("easeIn"), Text("linear")])),
        ]),
        LayerSurface::default(),
    )
    .unwrap();
    assert_eq!(scaled.len(), 1);
    assert_eq!(scaled[0].path, "transform");
    assert_eq!(scaled[0].curves, [ease_in_out]);

    let (_, matrix) = tracks(
        Record(&[
            ("matrix", List(&[m0, m1, m2])),
            ("scale", List(&[Int(1), Int(2), Int(3)])),
            ("duration", Int(2)),
            ("curve", Text("easeIn")),
            ("matrixCurve", Text("linear")),
            ("scaleCurve", Text("easeInOut")),
        ]),
        LayerSurface::default(),
    )
    .unwrap();
    assert_eq!(matrix.len(), 1);
    assert_eq!(matrix[0].path, "transform");
    assert_eq!(matrix[0].curves, [linear]);

    let (_, matrix_default) = tracks(
        Record(&[
            ("matrix", List(&[m0, m1])),
            ("scale", List(&[Int(1), Int(2)])),
            ("duration", Int(1)),
            ("curve", Text("easeIn")),
            ("scaleCurve", Text("easeInOut")),
        ]),
        LayerSurface::default(),
    )
    .unwrap();
    assert_eq!(matrix_default.len(), 1);
    assert_eq!(matrix_default[0].curves, [ease_in]);

    let (_, empty_matrix) = tracks(
        Record(&[
            ("matrix", List(&[])),
            ("scale", List(&[Int(1), Int(2)])),
            ("duration", Int(1)),
            ("curve", Text("easeOut")),
            ("scaleCurve", Text("easeInOut")),
        ]),
        LayerSurface::default(),
    )
    .unwrap();
    assert_eq!(empty_matrix.len(), 1);
    assert_eq!(empty_matrix[0].curves, [ease_in_out]);
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LayerMirror {
    pub pose: LayerPose,
    pub counts: [isize; 10],
    pub duration: f64,
    pub delay: f64,
    pub repeats: f64,
    pub max_duration: f64,
    pub max_repeats: f64,
    pub max_blur: f64,
    pub down: f64,
    pub joins: bool,
    pub holds: bool,
    pub reverses: bool,
}

impl LayerMirror {
    pub fn playback(&self) -> ([f64; 4], u8) {
        let limit = |value, maximum| if maximum < value { maximum } else { value };
        let duration = limit(self.duration, self.max_duration);
        let delay = limit(self.delay, self.max_duration);
        let repeats = limit(self.repeats, self.max_repeats);
        let direction = loom_motion::layer_motion::mirror::mask_sign(self.pose.flipped, self.down);
        let flags = u8::from(self.reverses)
            | u8::from(self.joins || self.delay > 0.) << 1
            | u8::from(self.holds) << 2
            | u8::from(self.holds || repeats == f64::INFINITY) << 3;
        ([duration, delay, repeats, direction], flags)
    }

    pub fn tracks(&self, input: [&[f64]; 10]) -> Vec<LayerTrack> {
        use loom_motion::layer_motion::mirror::{Poses, TRANSFORMS};
        let [x, y, scale, sx, sy, angle, opacity, radius, blur, times] = input;
        let mut tracks = Vec::with_capacity(4);
        let channels = [x, y, scale, sx, sy, angle];
        let present = std::array::from_fn(|i| (!channels[i].is_empty() || self.counts[i] == 0).then_some(channels[i]));
        if let Some(poses) = Poses::new(present, times, self.pose.flipped) {
            let cx = self.pose.size.width * (0.5 - self.pose.anchor.x);
            let cy = self.pose.size.height * (0.5 - self.pose.anchor.y);
            let model = Matrix(self.pose.model);
            let mut values = Vec::with_capacity(poses.samples().len() * 16);
            for [x, y, sx, sy, angle] in poses.samples() {
                let mut matrix = Matrix::IDENTITY.translated(cx + x, cy + y, 0.);
                if angle != 0. { matrix = matrix.rotated(angle, [0., 0., 1.]); }
                matrix = matrix.scaled(sx, sy, 1.).translated(-cx, -cy, 0.);
                values.extend(if model == Matrix::IDENTITY { matrix } else { matrix.concat(model) }.0);
            }
            tracks.push(LayerTrack {
                name: poses.track.map_or("", |index| TRANSFORMS[index]),
                path: "transform", width: 16, values,
                times: if poses.timed { times.to_vec() } else { Vec::new() },
                ..Default::default()
            });
        }
        for (index, name, source) in [(6, "opacity", opacity), (7, "cornerRadius", radius), (8, "blur", blur)] {
            if source.is_empty() && self.counts[index] != 0 { continue }
            if name == "blur" && (source.is_empty() || !(self.max_blur > 0.)) { continue }
            let values = source.iter().map(|&value| match name {
                "opacity" => Property::Trim.played(value, 0.) * self.pose.opacity,
                "cornerRadius" => value.max(0.),
                _ => Property::Blur.played(value, self.max_blur),
            }).collect();
            tracks.push(LayerTrack {
                name, path: name, width: 1, values,
                times: if times.len() == source.len() { times.to_vec() } else { Vec::new() },
                ..Default::default()
            });
        }
        tracks
    }
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    fn mirror() -> LayerMirror {
        LayerMirror {
            pose: LayerPose { flipped: true, model: Matrix::IDENTITY.0, opacity: 0.5, ..Default::default() },
            counts: [-1; 10], duration: 4., repeats: 1., reverses: true, max_duration: 3., max_repeats: 5., max_blur: 20.,
            ..Default::default()
        }
    }

    #[test]
    fn mirror_track_order_keys_and_host_limits() {
        let mut m = mirror();
        let tracks = m.tracks([&[0., 10.], &[], &[1., 2.], &[], &[], &[], &[-1., 0.5, 3.], &[-4., 8.], &[0., 90.], &[]]);
        assert_eq!(tracks.iter().map(|t| t.path).collect::<Vec<_>>(), ["transform", "opacity", "cornerRadius", "blur"]);
        assert_eq!(tracks[0].name, "");
        assert_eq!([tracks[0].values[12], tracks[0].values[28]], [0., 10.]);
        assert_eq!(tracks[1].values, [0., 0.25, 0.5]);
        assert_eq!(tracks[2].values, [0., 8.]);
        assert_eq!(tracks[3].values, [0., 20.]);
        m.max_blur = 0.;
        let mut input: [&[f64]; 10] = [&[]; 10];
        input[8] = &[0., 5.];
        assert!(m.tracks(input).is_empty());
        input[5] = &[0., 90.];
        assert_eq!(m.tracks(input)[0].name, "rotation");
    }

    #[test]
    fn a_supplied_empty_scale_is_sampled_at_zero_and_an_absent_one_at_one() {
        let mut m = mirror();
        let input: [&[f64]; 10] = [&[1., 2.], &[], &[], &[], &[], &[], &[], &[], &[], &[]];
        assert_eq!(m.tracks(input)[0].values[0], 1.);
        m.counts[2] = 0;
        m.counts[6] = 0;
        let tracks = m.tracks(input);
        assert_eq!(tracks[0].values[0], 0.);
        assert_eq!(tracks[0].name, "");
        assert_eq!(tracks[1].path, "opacity");
        assert!(tracks[1].values.is_empty());
    }

    #[test]
    fn mirror_key_times_belong_only_to_matching_tracks() {
        let tracks = mirror().tracks([&[0., 4., 8.], &[], &[], &[], &[], &[], &[0., 1., 0.], &[0., 8.], &[], &[0., 0.2, 1.]]);
        assert_eq!(tracks[0].times, [0., 0.2, 1.]);
        assert_eq!(tracks[1].times, [0., 0.2, 1.]);
        assert!(tracks[2].times.is_empty());
    }

    #[test]
    fn mirror_delay_repeat_and_start_modes() {
        let mut m = mirror();
        assert_eq!(m.playback(), ([3., 0., 1., 1.], 1));
        m.delay = 1.;
        assert_eq!(m.playback(), ([3., 1., 1., 1.], 3));
        m.delay = 60.;
        m.repeats = f64::INFINITY;
        assert_eq!(m.playback(), ([3., 3., 5., 1.], 3));
        m.delay = 0.;
        m.joins = true;
        assert_eq!(m.playback(), ([3., 0., 5., 1.], 3));
        m.max_repeats = f64::INFINITY;
        assert_eq!(m.playback().1, 11);
        m.holds = true;
        assert_eq!(m.playback().1, 15);
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SlotPlayback {
    pub model: [f64; 16],
    pub anchor: loom_motion::Point,
    pub height: f64,
    pub frame: f64,
    pub media_now: f64,
    pub wall_now: f64,
    pub begin: f64,
    pub media: f64,
    pub width: usize,
    pub kind: u8,
    pub flipped: bool,
    pub flips: bool,
}

impl SlotPlayback {
    fn anchored(&self, matrix: Matrix) -> Matrix {
        if matrix == Matrix::IDENTITY { return matrix }
        let (x, y) = (self.anchor.x, self.anchor.y);
        let mut pose = Matrix::IDENTITY.translated(x, y, 0.)
            .concat(matrix)
            .concat(Matrix::IDENTITY.translated(-x, -y, 0.));
        if !self.flipped {
            let flip = Matrix::IDENTITY.scaled(1., -1., 1.);
            pose = flip.concat(pose).concat(flip);
        }
        pose.0[2] = 0.;
        pose.0[6] = 0.;
        pose.0[10] = 1.;
        pose.0[14] = 0.;
        pose
    }

    pub fn read(&mut self, input: &[u8], output: &mut [f64]) -> Option<()> {
        if self.kind == 0 {
            return (input.is_empty() && output.is_empty() && self.project(output)).then_some(());
        }
        if self.width == 0 || input.len() != output.len().checked_mul(8)? { return None }
        let stride = self.width.checked_add(1)?;
        if output.len() % stride != 0 { return None }
        let (times, values) = output.split_at_mut(output.len() / stride);
        for ((time, row), bytes) in times.iter_mut().zip(values.chunks_exact_mut(self.width)).zip(input.chunks_exact(stride.checked_mul(8)?)) {
            *time = f64::from_le_bytes(bytes[..8].try_into().ok()?);
            for (number, chunk) in row.iter_mut().zip(bytes[8..].chunks_exact(8)) {
                *number = f64::from_le_bytes(chunk.try_into().ok()?);
            }
        }
        self.project(values).then_some(())
    }

    fn project(&mut self, samples: &mut [f64]) -> bool {
        if self.kind == 0 {
            self.model = self.anchored(Matrix(self.model)).0;
            return true;
        }
        let valid = match self.kind {
            6 => self.width == 16,
            7 => self.width == 4,
            8 => self.width > 0 && self.width % 2 == 0,
            9 => self.width == 1,
            _ => false,
        };
        if !valid || samples.len() % self.width != 0 { return false }
        self.begin = if self.media > 0. {
            self.media
        } else if self.media < 0. || self.begin < self.frame {
            self.media_now + self.begin - if self.media == 0. { self.frame } else { self.wall_now }
        } else { 0. };
        if self.kind == 6 {
            for row in samples.chunks_exact_mut(16) {
                let matrix = Matrix(std::array::from_fn(|i| row[i]));
                row.copy_from_slice(&self.anchored(matrix).0);
            }
        } else if self.flips && self.kind == 7 {
            for rect in samples.chunks_exact_mut(4) {
                rect[1] = self.height - rect[1] - rect[3];
            }
        } else if self.flips && self.kind == 8 {
            for point in samples.chunks_exact_mut(2) {
                point[1] = self.height - point[1];
            }
        }
        true
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;
    use loom_motion::Point;

    #[test]
    fn an_identity_stays_an_identity() {
        for flipped in [false, true] {
            let mut pose = SlotPlayback {
                anchor: Point { x: 40., y: 30. }, flipped, model: Matrix::IDENTITY.0, ..Default::default()
            };
            assert!(pose.project(&mut []));
            assert_eq!(pose.model, Matrix::IDENTITY.0);
        }
    }

    #[test]
    fn a_scale_keeps_its_place_relative_to_the_anchor() {
        let mut pose = SlotPlayback {
            anchor: Point { x: 10., y: 20. }, flipped: true, kind: 6, width: 16, ..Default::default()
        };
        let mut matrix = Matrix::IDENTITY.scaled(2., 3., 1.).0;
        assert!(pose.project(&mut matrix));
        assert_eq!(matrix, Matrix::IDENTITY.translated(10., 40., 0.).scaled(2., 3., 1.).0);
    }

    #[test]
    fn depth_is_flattened() {
        let turned = Matrix::IDENTITY.translated(5., 7., 9.).rotated(std::f64::consts::PI / 6., [1., 0., 0.]);
        let pose = SlotPlayback { flipped: true, ..Default::default() }.anchored(turned).0;
        assert_eq!([pose[2], pose[6], pose[10], pose[14]], [0., 0., 1., 0.]);
        assert!((pose[5] - turned.0[5]).abs() < 1e-9);
    }

    #[test]
    fn an_unflipped_host_mirrors_the_vertical_axis() {
        let slot = SlotPlayback { anchor: Point { x: 1., y: 2. }, ..Default::default() };
        let pose = slot.anchored(Matrix::IDENTITY.translated(4., 6., 0.)).0;
        assert_eq!([pose[12], pose[13], pose[5]], [4., -6., 1.]);
    }

    #[test]
    fn slot_rows_keep_their_key_times() {
        let mut slot = SlotPlayback { kind: 9, width: 1, ..Default::default() };
        let input: Vec<_> = [0., 1., 0.25, 0.6, 1., 0.].into_iter().flat_map(f64::to_le_bytes).collect();
        let mut result = [0.; 6];
        slot.read(&input, &mut result).unwrap();
        assert_eq!(result, [0., 0.25, 1., 1., 0.6, 0.]);
        assert!(slot.read(&input[..47], &mut result).is_none());
        slot.width = 4;
        assert!(slot.read(&input, &mut result).is_none());
    }

    #[test]
    fn mirrored_clips_share_the_frame_or_media_start() {
        let mut slot = SlotPlayback {
            kind: 7, width: 4, flips: true, height: 60., frame: 4., begin: 3., media_now: 8., wall_now: 20., ..Default::default()
        };
        let mut rect = [1., 2., 12., 15.];
        assert!(slot.project(&mut rect));
        assert_eq!(rect, [1., 43., 12., 15.]);
        assert_eq!(slot.begin, 7.);
        slot.kind = 8;
        slot.begin = 18.;
        slot.media = -1.;
        assert!(slot.project(&mut rect));
        assert_eq!(rect, [1., 17., 12., 45.]);
        assert_eq!(slot.begin, 6.);
        slot.media = 35.;
        assert!(slot.project(&mut rect));
        assert_eq!(slot.begin, 35.);
        slot.media = 0.;
        assert!(slot.project(&mut rect));
        assert_eq!(slot.begin, 0.);
        assert!(!slot.project(&mut rect[..3]));
    }
}
