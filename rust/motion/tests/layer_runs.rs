use loom_motion::layer_motion::runs::{Run, Runs, Value, Value::Number};
use loom_motion::transforms::Matrix;
use loom_motion::{Curve, CurveKind, Point, Preset, Rect, Size};

const LINEAR: Curve = Curve::new(CurveKind::Preset(Preset::Linear), 1.0, 0.0);
const STILL: Curve = Curve { duration: 9.0, ..LINEAR };
const MODEL_POSITION: Value = Value::Point(Point { x: 20.0, y: 20.0 });

fn point(x: f64, y: f64) -> Value {
    Value::Point(Point { x, y })
}

#[test]
fn typed_properties_are_sampled_at_halfway() {
    let size = |width, height| Value::Size(Size { width, height });
    let rect = |x, y, width, height| Value::Rect(Rect::new(x, y, width, height));
    let moved = |x, y| Value::Transform(Matrix::IDENTITY.translated(x, y, 0.0));
    let (blue, clear) = ([0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 0.0]);
    let middle_color = [0.5, 0.0, 0.5, 0.5];
    let cases = [
        (Number(0.0), Number(3.0), Number(1.5)),
        (Number(1.0), Number(2.0), Number(1.5)),
        (point(0.0, 4.0), point(2.0, 0.0), point(1.0, 2.0)),
        (size(2.0, 0.0), size(4.0, 6.0), size(3.0, 3.0)),
        (rect(0.0, 0.0, -10.0, 0.0), rect(2.0, 4.0, 10.0, 8.0), rect(1.0, 2.0, 0.0, 4.0)),
        (Value::Color(blue), Value::Color(clear), Value::Color(middle_color)),
        (moved(0.0, 0.0), moved(10.0, 4.0), moved(5.0, 2.0)),
        (Value::Numbers(vec![0.0, 1.0]), Value::Numbers(vec![1.0, 1.0]), Value::Numbers(vec![0.5, 1.0])),
        (Value::Colors(vec![blue, blue]), Value::Colors(vec![clear, blue]), Value::Colors(vec![middle_color, blue])),
    ];
    for (from, to, halfway) in cases {
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        runs.add("any", Run::curve("any", from, to, LINEAR, 0.0), 0.0, &mut ends);
        assert_eq!(runs.value("any", 0.5, &halfway, false), Some(halfway));
    }
}

#[test]
fn only_motion_that_ends_has_an_end() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    assert_eq!(runs.transition_end(), None);
    runs.add("fade", Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, 0.0), 0.0, &mut ends);
    let mut fast =
        Run::curve("position.x", Number(0.0), Number(1.0), Curve { duration: 6.0, delay: 1.0, ..LINEAR }, 0.0);
    fast.playback.speed = 2.0;
    fast.completion = Some(1);
    runs.add("x", fast, 0.0, &mut ends);
    assert_eq!(runs.transition_end(), Some(4.0));

    let mut held = Run::curve("cornerRadius", Number(0.0), Number(1.0), LINEAR, 0.0);
    held.removes = false;
    held.playback.fills_after = true;
    runs.add("kept", held, 0.0, &mut ends);
    let mut endless = Run::curve("position.y", Number(0.0), Number(1.0), STILL, 0.0);
    endless.playback.repeats = true;
    runs.add("y", endless, 0.0, &mut ends);
    let mut still = Run::curve("position.y", Number(0.0), Number(1.0), STILL, 0.0);
    still.playback.speed = 0.0;
    runs.add("still", still, 0.0, &mut ends);
    assert_eq!(runs.transition_end(), Some(4.0));
    assert!(runs.unattended_keys().eq(["fade", "still"]));
}

#[test]
fn covered_animations_are_left_out_on_request() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    runs.add("old", Run::curve("opacity", Number(0.2), Number(0.2), STILL, 0.0), 0.0, &mut ends);
    runs.cover();
    assert_eq!(runs.value("opacity", 1.0, &Number(1.0), true), None);
    let mut new = Run::curve("opacity", Number(0.1), Number(0.1), STILL, 0.0);
    new.additive = true;
    runs.add("new", new, 0.0, &mut ends);
    assert_eq!(runs.value("opacity", 1.0, &Number(0.5), true), Some(Number(0.6)));
    let shown = runs.shown("opacity", 1.0, None, true).unwrap();
    assert_eq!((shown.value, shown.over_model, shown.key), (Number(0.1), u32::MAX, "new"));
    let shown = runs.shown("opacity", 1.0, None, false).unwrap();
    assert_eq!((shown.value, shown.over_model), (Number(0.2 + 0.1), 0));
}

#[test]
fn a_value_names_the_parts_that_still_follow_the_model() {
    let origin = point(9.0, 9.0);
    let size = Value::Size(Size { width: 5.0, height: 6.0 });
    for (path, value, additive, shown, over_model) in [
        ("position.x", Number(3.0), false, point(3.0, 0.0), 0b1110),
        ("position.y", Number(3.0), true, point(0.0, 3.0), 0b1111),
        ("bounds.size.height", Number(4.0), false, Value::Rect(Rect::new(0.0, 0.0, 0.0, 4.0)), 0b0111),
        ("bounds.origin", origin, false, Value::Rect(Rect::new(9.0, 9.0, 0.0, 0.0)), 0b1100),
        ("bounds", size.clone(), false, Value::Rect(Rect::new(0.0, 0.0, 5.0, 6.0)), 0b0011),
        ("bounds", size, true, Value::Rect(Rect::new(0.0, 0.0, 5.0, 6.0)), 0b1111),
        ("opacity", Number(0.5), false, Number(0.5), 0),
    ] {
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        let mut run = Run::curve(path, value.clone(), value, STILL, 0.0);
        run.additive = additive;
        runs.add(path, run, 0.0, &mut ends);
        let property = path.split('.').next().unwrap();
        let found = runs.shown(property, 1.0, None, false).unwrap();
        assert_eq!((found.value, found.over_model & 0b1111), (shown, over_model), "{path}");
    }
}

#[test]
fn a_window_takes_only_the_motions_it_can_draw() {
    use loom_motion::layer_motion::runs::Channel;
    let run = |path, from, to, additive| {
        let mut run = Run::curve(path, from, to, LINEAR, 2.0);
        (run.additive, run.follows_window) = (additive, true);
        run
    };
    let channel = |kind, axis, from, to| Some(Channel { kind, axis, from, to });
    let slide = run("position", point(4.0, 8.0), point(0.0, 0.0), true);
    assert_eq!(slide.window(2.0).unwrap().1, [channel(0, 0, 4.0, 0.0), channel(1, 1, 8.0, 0.0)]);
    assert!(slide.window(3.0).is_none());
    let across = run("position", point(4.0, 0.0), point(0.0, 0.0), true);
    assert_eq!(across.window(2.0).unwrap().1, [channel(0, 0, 4.0, 0.0), None]);
    assert_eq!(run("transform.scale", Number(0.5), Number(1.0), false).window(2.0).unwrap().1[0], channel(5, 0, 0.5, 1.0));
    assert_eq!(run("opacity", Number(0.0), Number(1.0), false).window(2.0).unwrap().1[0], channel(2, 2, 0.0, 1.0));
    assert_eq!(run("cornerRadius", Number(0.0), Number(9.0), false).window(2.0).unwrap().1[0], channel(6, 0, 0.0, 9.0));
    for run in [
        run("position", point(4.0, 1.0), point(0.0, 1.0), true),
        run("position", point(4.0, 0.0), point(0.0, 0.0), false),
        run("transform.scale", Number(0.0), Number(1.0), false),
        run("opacity", Number(1.0), Number(1.0), false),
        run("opacity", Number(0.0), Number(1.0), true),
        run("borderWidth", Number(0.0), Number(1.0), false),
        Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, 2.0),
    ] {
        assert!(run.window(2.0).is_none(), "{:?}", run.path());
    }
}

#[test]
fn a_place_held_by_the_window_replaces_the_sample() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let mut run = Run::curve("position", point(10.0, 20.0), point(0.0, 0.0), LINEAR, 0.0);
    run.additive = true;
    runs.add(1, run, 0.0, &mut ends);
    runs.run_mut(1).unwrap().held[1] = Some(3.0);
    assert_eq!(runs.shown("position", 0.5, None, false).unwrap().value, point(5.0, 3.0));
    assert!(runs.run_mut(2).is_none());
}

#[test]
fn sums_follow_the_order_in_which_animations_were_added() {
    let place = |steps: &[(f64, f64, bool)]| {
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        for (index, &(x, y, additive)) in steps.iter().enumerate() {
            let mut run = Run::curve("position", point(x, y), point(x, y), STILL, 0.0);
            run.additive = additive;
            runs.add(index, run, 0.0, &mut ends);
        }
        runs.value("position", 1.0, &MODEL_POSITION, false)
    };
    assert_eq!(place(&[(100.0, 0.0, true), (50.0, 50.0, false)]), Some(point(50.0, 50.0)));
    assert_eq!(place(&[(50.0, 50.0, false), (100.0, 0.0, true), (1.0, 2.0, true)]), Some(point(151.0, 52.0)));
}

#[test]
fn two_additive_animations_of_one_property_run_side_by_side() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    for (key, from, duration, completion) in [("across", point(100.0, 0.0), 1.0, 1), ("down", point(0.0, 40.0), 2.0, 2)]
    {
        let mut run = Run::curve("position", from, point(0.0, 0.0), Curve { duration, ..LINEAR }, 0.0);
        run.additive = true;
        run.completion = Some(completion);
        runs.add(key, run, 0.0, &mut ends);
    }
    assert_eq!(runs.value("position", 0.5, &MODEL_POSITION, false), Some(point(70.0, 50.0)));
    assert_eq!(
        runs.value("position", 0.5, &point(0.0, 0.0), false),
        Some(point(50.0, 30.0)),
        "the model moves under them"
    );
    runs.advance(1.0, &mut ends);
    assert_eq!(runs.value("position", 1.0, &MODEL_POSITION, false), Some(point(20.0, 40.0)));
    assert!(runs.keys().eq(["down"]));
    assert_eq!(ends, [(1, true)]);
    runs.remove("down", &mut ends);
    assert_eq!(runs.value("position", 1.0, &MODEL_POSITION, false), None);
    assert_eq!(ends, [(1, true), (2, false)]);
}

#[test]
fn an_interrupted_spring_goes_on_from_where_it_is() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let spring = Curve::spring(0.4, 0.3, 0.0);
    let mut there = Run::curve("position.x", Number(0.0), Number(100.0), spring, 0.0);
    there.completion = Some(1);
    runs.add("position", there, 0.0, &mut ends);
    let Some(Value::Point(before)) = runs.value("position", 0.1, &MODEL_POSITION, false) else {
        panic!("the first spring must show a position");
    };
    assert!((10.0..=95.0).contains(&before.x), "{before:?}");
    let mut back = Run::curve("position.x", Number(before.x), Number(0.0), spring, 0.1);
    back.completion = Some(2);
    runs.add("position", back, 0.1, &mut ends);
    assert_eq!(runs.value("position", 0.1, &MODEL_POSITION, false), Some(Value::Point(before)));
    let Some(Value::Point(after)) = runs.value("position", 0.101, &MODEL_POSITION, false) else {
        panic!("the replacement spring must show a position");
    };
    assert!((after.x - before.x).abs() <= 0.5, "{before:?} to {after:?}");
    runs.advance(60.0, &mut ends);
    assert_eq!(ends, [(1, false), (2, true)]);
    assert_eq!(runs.keys().next(), None);
}

#[test]
fn completions_come_once_with_the_right_flag() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    for (key, now, removes, completion) in
        [("a", 0.0, true, 1), ("b", 0.0, false, 2), ("c", 0.0, true, 3), ("c", 0.5, true, 4)]
    {
        let mut run = Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, now);
        run.removes = removes;
        run.playback.fills_after = !removes;
        run.completion = Some(completion);
        runs.add(key, run, now, &mut ends);
    }
    assert_eq!(ends, [(3, false)]);
    runs.advance(1.0, &mut ends);
    runs.advance(1.0, &mut ends);
    assert_eq!(ends, [(3, false), (1, true), (2, true)]);
    runs.remove("c", &mut ends);
    runs.remove("c", &mut ends);
    assert_eq!(ends, [(3, false), (1, true), (2, true), (4, false)]);
    assert_eq!(runs.value("opacity", 5.0, &Number(0.0), false), Some(Number(1.0)));
    assert!(!runs.is_running(5.0));
    runs.remove_all(&mut ends);
    assert_eq!(ends.len(), 4);
    assert_eq!(runs.value("opacity", 5.0, &Number(0.0), false), None);
}

#[test]
fn a_delayed_animation_needs_no_frames_and_names_its_next_moment() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let mut late = Run::curve("opacity", Number(0.0), Number(1.0), Curve { delay: 0.5, ..LINEAR }, 10.0);
    late.completion = Some(1);
    runs.add("late", late, 10.0, &mut ends);
    assert_eq!([10.0, 10.4, 10.5, 11.4, 11.5].map(|now| runs.is_running(now)), [false, false, true, true, false]);
    assert_eq!(
        [10.0, 10.4, 10.5, 11.4].map(|now| runs.next_event(now)),
        [Some(10.5), Some(10.5), Some(11.5), Some(11.5)]
    );
    runs.add("silent", Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, 10.0), 10.0, &mut ends);
    assert_eq!(runs.next_event(10.6), Some(11.5), "the silent run needs no end event");
    runs.remove("late", &mut ends);
    assert_eq!(runs.next_event(10.6), None);
    let mut looped = Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, 20.0);
    looped.playback.repeats = true;
    runs.add("silent", looped, 10.0, &mut ends);
    assert_eq!([runs.next_event(10.0), runs.next_event(25.0)], [Some(20.0), None]);
}

#[test]
fn what_cannot_be_played_ends_at_once() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let instant = Curve { duration: 0.0, ..LINEAR };
    let mut none = Run::curve("opacity", Number(0.0), Number(0.5), instant, 0.0);
    none.completion = Some(1);
    runs.add("a", none, 0.0, &mut ends);
    let mut held = Run::curve("opacity", Number(0.0), Number(0.5), instant, 0.0);
    held.completion = Some(2);
    held.removes = false;
    held.playback.fills_after = true;
    runs.add("held", held, 0.0, &mut ends);
    assert!(runs.keys().eq(["held"]));
    assert_eq!(ends, [(1, true), (2, true)]);
    assert_eq!(runs.value("opacity", 1.0, &Number(0.0), false), Some(Number(0.5)));
    ends.clear();

    let spring = |mass, stiffness| Curve {
        kind: CurveKind::Spring { mass, stiffness, damping: 1.0, spring_duration: 0.0 },
        ..LINEAR
    };
    let broken = [
        (LINEAR, f64::NAN, 1.0),
        (LINEAR, 0.0, f64::INFINITY),
        (Curve { duration: f64::NAN, ..LINEAR }, 0.0, 1.0),
        (Curve { duration: f64::INFINITY, ..LINEAR }, 0.0, 1.0),
        (Curve { kind: CurveKind::Bezier([2.0, 0.0, 0.0, 1.0]), ..LINEAR }, 0.0, 1.0),
        (spring(0.0, 1.0), 0.0, 1.0),
        (spring(1.0, f64::NAN), 0.0, 1.0),
    ];
    for (index, (curve, from, to)) in broken.into_iter().enumerate() {
        let mut run = Run::curve("opacity", Number(from), Number(to), curve, 0.0);
        run.completion = Some(3);
        runs.add("b", run, 0.0, &mut ends);
        assert_eq!(ends.get(index), Some(&(3, false)), "{curve:?} from {from} to {to}");
    }
    assert_eq!(ends, [(3, false); 7]);
    assert!(runs.keys().eq(["held"]));
}

#[test]
fn extreme_times_stay_within_the_values() {
    use loom_motion::layer_motion::runs::Playback;
    use loom_motion::{KeyframeOptions, Segments};

    let extremes = [1e-310, f64::from_bits(1), 1.0, 1e300, f64::MAX];
    let segments = Segments::new(3, &KeyframeOptions::default(), None);
    for duration in extremes {
        for speed in extremes.into_iter().chain([0.0]) {
            for offset in [0.0, -f64::MAX, f64::MAX] {
                for (repeats, discrete) in [(true, true), (true, false), (false, true), (false, false)] {
                    let playback = Playback {
                        speed,
                        offset,
                        repeats,
                        discrete,
                        fills_after: true,
                        ..Playback::new(0.0, duration)
                    };
                    let mut run = Run::keyframes(
                        "x",
                        vec![Number(0.0), Number(1.0), Number(2.0)],
                        playback,
                        segments.clone(),
                        None,
                    );
                    run.removes = false;
                    let (mut runs, mut ends) = (Runs::default(), Vec::new());
                    runs.add("x", run, 0.0, &mut ends);
                    for now in [0.0, 0.5, 1e9, f64::MAX] {
                        let shown = runs.value("x", now, &Number(0.0), false);
                        assert!(
                            matches!(shown, Some(Number(value)) if (0.0..=2.0).contains(&value)),
                            "{playback:?} at {now}: {shown:?}"
                        );
                        runs.advance(now, &mut ends);
                    }
                }
            }
        }
    }
}

#[test]
fn springs_settle_and_move_as_in_core_animation() {
    let measured = [
        (1.0, 100.0, 10.0, 1.4727003346780927),
        (1.0, 157.9, 25.13, 0.9062537844901495),
        (3.0, 1000.0, 500.0, 0.6),
        (1.0, 100.0, 1.0, 13.91321015404625),
        (1.0, 100.0, 20.0, 1.0),
        (1.0, 100.0, 40.0, 1.0),
        (2.0, 50.0, 5.0, 5.709949219777522),
        (1.0, 1000.0, 5.0, 2.7936290965492487),
        (1.0, 1.0, 2.0, 9.3),
        (1.0, 157.9, 20.0, 0.7746818360646033),
        (10000.0, 1.0, 1.0, 138254.8576536679),
        (1.0, 100.0, 0.0, 3.4028234663852886e38),
    ];
    let spring = |mass, stiffness, damping, spring_duration| {
        Curve::new(CurveKind::Spring { mass, stiffness, damping, spring_duration }, 0.5, 0.0)
    };
    for (mass, stiffness, damping, expected) in measured {
        let curve = spring(mass, stiffness, damping, 0.0);
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        runs.add("x", Run::curve("x", Number(0.0), Number(100.0), curve, 0.0), 0.0, &mut ends);
        let end = runs.transition_end().expect("the spring has a settling time");
        assert!((end / expected - 1.0).abs() <= 1e-9, "{curve:?}: expected {expected}, got {end}");
    }
    for (mass, stiffness, damping, expected) in
        [(3.0, 1000.0, 500.0, 54.47784066200256), (1.0, 100.0, 10.0, 34.02998447418213)]
    {
        let curve = spring(mass, stiffness, damping, 0.0);
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        runs.add("x", Run::curve("x", Number(0.0), Number(100.0), curve, 0.0), 0.0, &mut ends);
        let Some(Number(shown)) = runs.value("x", 0.1, &Number(0.0), false) else {
            panic!("expected a sampled spring value");
        };
        assert!((shown - expected).abs() <= 1e-3, "{curve:?}: expected {expected}, got {shown}");
    }
    let curve = spring(1.0, 1.0, 1.0, 3.0);
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    runs.add("x", Run::curve("x", Number(0.0), Number(100.0), curve, 0.0), 0.0, &mut ends);
    assert_eq!(runs.transition_end(), Some(0.5));
}

#[test]
fn spring_sampling_uses_the_minimum_mass_for_decay_and_frequency() {
    let curve =
        Curve::new(CurveKind::Spring { mass: 1e-5, stiffness: 1.0, damping: 0.06, spring_duration: 1.0 }, 1.0, 0.0);
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    runs.add("x", Run::curve("x", Number(0.0), Number(100.0), curve, 0.0), 0.0, &mut ends);
    let Some(Number(shown)) = runs.value("x", 0.1, &Number(0.0), false) else {
        panic!("expected a sampled spring value");
    };
    let expected = 84.74168118078147;
    assert!((shown - expected).abs() <= 1e-12, "expected {expected}, got {shown}");
}

#[test]
fn the_content_stays_in_place_at_every_moment_of_two_timings() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let whole = Rect::new(0.0, 0.0, 100.0, 60.0);
    let center = Point { x: 50.0, y: 30.0 };
    for (key, path, from, to, duration) in [
        ("across bounds", "bounds", Value::Rect(Rect::new(50.0, 0.0, -50.0, 0.0)), Value::Rect(Rect::ZERO), 0.1),
        ("across position", "position", point(25.0, 0.0), point(0.0, 0.0), 0.1),
        ("down bounds", "bounds", Value::Rect(Rect::new(0.0, 42.0, 0.0, -42.0)), Value::Rect(Rect::ZERO), 0.2),
        ("down position", "position", point(0.0, 21.0), point(0.0, 0.0), 0.2),
    ] {
        let mut run = Run::curve(path, from, to, Curve { duration, ..LINEAR }, 0.0);
        run.additive = true;
        runs.add(key, run, 0.0, &mut ends);
    }
    let model_bounds = Value::Rect(whole);
    let model_position = Value::Point(center);
    for (now, across, down) in [(0.0, 1.0, 1.0), (0.05, 0.5, 0.75), (0.15, 0.0, 0.25), (0.25, 0.0, 0.0)] {
        runs.advance(now, &mut ends);
        let Value::Rect(bounds) = runs.value("bounds", now, &model_bounds, false).unwrap_or(Value::Rect(whole)) else {
            panic!("the bounds must be a rectangle");
        };
        let Value::Point(position) =
            runs.value("position", now, &model_position, false).unwrap_or(Value::Point(center))
        else {
            panic!("the position must be a point");
        };
        for (shown, expected) in [
            (bounds.min_x(), 50.0 * across),
            (bounds.min_y(), 42.0 * down),
            (bounds.width(), 100.0 - 50.0 * across),
            (bounds.height(), 60.0 - 42.0 * down),
            (position.x - bounds.width() / 2.0 - bounds.min_x(), 0.0),
            (position.y - bounds.height() / 2.0 - bounds.min_y(), 0.0),
        ] {
            assert!((shown - expected).abs() <= 1e-9, "{now}: expected {expected}, got {shown}");
        }
    }
    assert_eq!(runs.keys().next(), None);
}

#[test]
fn curved_key_times_and_host_objects_use_the_same_clock() {
    use loom_motion::layer_motion::runs::Playback;
    use loom_motion::{KeyframeOptions, Segments, TimingCurve};
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    let keys = KeyframeOptions { times: Some(vec![0.0, 0.25, 1.0]), ..KeyframeOptions::default() };
    let whole = TimingCurve::new([0.0, 0.0, 0.58, 1.0]);
    let progress = whole.value(0.5);
    let at = Playback::new(0.0, 2.0);
    runs.add(
        1,
        Run::keyframes(
            "opacity",
            vec![Number(0.0), Number(0.1), Number(1.0)],
            at,
            Segments::new(3, &keys, None),
            Some(whole),
        ),
        0.0,
        &mut ends,
    );
    let shown = |runs: &Runs<_>, property| runs.shown(property, 1.0, None, false).unwrap().value;
    assert_eq!(shown(&runs, "opacity"), Number(0.1 + 0.9 * ((progress - 0.25) / 0.75)));
    let mut image = Run::keyframes(
        "contents",
        vec![Number(3.0), Number(9.0), Number(2.0)],
        at,
        Segments::new(3, &keys, None),
        None,
    );
    image.playback.discrete = true;
    runs.add(2, image, 0.0, &mut ends);
    assert_eq!(shown(&runs, "contents"), Number(9.0));
}

#[test]
fn removed_completions_precede_retained_fills_even_when_the_fill_started_first() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    for id in 1..=4 {
        let mut run = Run::curve("opacity", Number(0.0), Number(1.0), LINEAR, 0.0);
        run.removes = id % 2 == 0;
        run.completion = Some(id);
        runs.add(id, run, 0.0, &mut ends);
    }
    runs.remove(3, &mut ends);
    runs.advance(1.0, &mut ends);
    assert_eq!(ends, [(3, false), (2, true), (4, true), (1, true)]);
    assert!(runs.keys().eq([1]));
}

#[test]
fn interrupted_position_springs_continue_at_the_presented_center() {
    let spring = Curve::spring(0.4, 0.2, 0.0);
    for additive in [false, true] {
        let (mut runs, mut ends) = (Runs::default(), Vec::new());
        let (from, to) = if additive {
            (point(-20., 0.), point(0., 0.))
        } else {
            (point(40., 40.), point(140., 40.))
        };
        let mut first = Run::curve("position", from, to, spring, 0.);
        first.additive = additive;
        first.removes = additive;
        first.completion = Some(1);
        runs.add("first", first, 0., &mut ends);
        let center = |runs: &Runs<_>, time, x| {
            let model = point(x, 40.);
            let Value::Point(position) = runs.value("position", time, &model, false).unwrap_or(model) else { panic!() };
            assert_eq!(position.y, 40.);
            position.x
        };
        let mut now = 0.;
        let mut shown = 40.;
        for _ in 0..if additive { 1 } else { 8 } {
            now += if additive { 0.05 } else { 1. / 60. };
            runs.advance(now, &mut ends);
            shown = center(&runs, now, 40.);
        }
        let (key, from, to, model, count, limit) = if additive {
            runs.remove("first", &mut ends);
            ("second", point(shown - 100., 0.), point(0., 0.), 100., 90, 12.)
        } else {
            let presented = runs.shown("position", now, None, false).unwrap().value;
            assert_eq!(presented, point(shown, 40.));
            assert!((60.0..=135.0).contains(&shown));
            ("first", presented, point(40., 40.), 40., 60, 14.)
        };
        let mut back = Run::curve("position", from, to, spring, now);
        back.additive = additive;
        back.completion = Some(2);
        runs.add(key, back, now, &mut ends);
        assert!((center(&runs, now, model) - shown).abs() <= 1e-9);
        for _ in 0..count {
            now += 1. / 60.;
            runs.advance(now, &mut ends);
            let next = center(&runs, now, model);
            assert!((next - shown).abs() < limit, "{now}: {shown} -> {next}");
            shown = next;
        }
        assert_eq!(ends, [(1, false), (2, true)]);
        assert_eq!(shown, model);
        assert!(runs.is_empty());
    }
}

#[test]
fn simultaneous_slides_follow_a_moving_model_until_removed_by_key() {
    let (mut runs, mut ends) = (Runs::default(), Vec::new());
    for (key, offset) in [("across", point(100., 0.)), ("down", point(0., 40.))] {
        let mut run = Run::curve("position", offset, point(0., 0.), LINEAR, 0.);
        run.additive = true;
        runs.add(key, run, 0., &mut ends);
    }
    let frame = |runs: &Runs<_>, model| {
        let Value::Point(center) = runs.value("position", 0.5, &model, false).unwrap() else { panic!() };
        Rect::new(center.x - 20., center.y - 20., 40., 40.)
    };
    assert_eq!(frame(&runs, point(40., 40.)), Rect::new(70., 40., 40., 40.));
    assert_eq!(frame(&runs, point(10., 10.)), Rect::new(40., 10., 40., 40.));
    runs.remove("across", &mut ends);
    assert_eq!(frame(&runs, point(10., 10.)), Rect::new(-10., 10., 40., 40.));
    assert!(runs.keys().eq(["down"]));
}
