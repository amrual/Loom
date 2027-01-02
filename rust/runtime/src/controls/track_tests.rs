use super::{
    Point,
    scroll::{PageDirection::*, ScrollPosition},
    stretch::wheel_distance,
    track::*,
};
use loom_motion::{
    Curve, CurveKind, Edges, Flight, GlidePlan, GlideSamples, NavigationPlan, Preset,
};

fn scroll(horizontal: bool) -> ScrollPosition {
    let viewport = if horizontal { 300. } else { 200. };
    ScrollPosition {
        value: 0.,
        viewport,
        page_length: ScrollPosition::page_step(viewport, [0.; 2]),
        furthest: 200.,
        horizontal,
        sticks_to_bottom: false,
    }
}

#[test]
fn scroll_moves_inside_content() {
    let mut s = scroll(false);
    for (step, moves, offset, bottom) in [
        (50., true, 50., false),
        (-80., true, 0., false),
        (-1., false, 0., false),
        (199.4, true, 199.4, false),
        (0.1, true, 199.5, true),
        (90., true, 200., true),
        (3., false, 200., true),
        (-0.6, true, 199.4, false),
    ] {
        assert_eq!(s.move_by(step), moves);
        assert!((s.value - offset).abs() <= 1e-9);
        assert_eq!(s.sticks_to_bottom, bottom);
    }
    s.furthest = 0.;
    s.value = 5.;
    assert!(s.move_by(5.));
    assert_eq!(s.value, 0.);
}

#[test]
fn scroll_may_rest_beyond_content() {
    let mut s = scroll(false);
    for (offset, bottom) in [(-30., false), (120., false), (199.5, true), (260., true)] {
        s.settle(offset);
        assert_eq!((s.value, s.sticks_to_bottom), (offset, bottom));
    }
}

#[test]
fn strip_moves_inside_content() {
    let mut s = scroll(true);
    for (step, moves, offset) in [
        (50., true, 50.),
        (-80., true, 0.),
        (-1., false, 0.),
        (500., true, 200.),
        (1., false, 200.),
    ] {
        assert_eq!(s.move_by(step), moves);
        assert_eq!(s.value, offset);
        assert!(!s.sticks_to_bottom);
    }
    s.furthest = 0.;
    s.value = 5.;
    assert!(s.move_by(10.));
    assert_eq!(s.value, 0.);
}

#[test]
fn scroll_is_caught_where_seen() {
    let mut s = scroll(false);
    s.value = 100.;
    for (residual, offset, overshoot) in [
        (0., 100., None),
        (-40., 60., None),
        (90., 190., None),
        (150., 200., Some(-50.)),
        (-120., 0., Some(20.)),
        (100.01, 200., None),
        (100.02, 200., Some(-0.02)),
    ] {
        let caught = s.caught(residual);
        assert_eq!(caught.offset, offset);
        assert_eq!(caught.overshoot.is_some(), overshoot.is_some());
        assert!(
            (caught.overshoot.unwrap_or_default() - overshoot.unwrap_or_default()).abs() <= 1e-9
        );
    }
    assert_eq!(s.value, 100.);
}

fn flight(from: f64, to: f64, bottom: bool) -> Flight {
    Flight::new(
        from,
        to,
        from,
        bottom,
        Curve::new(CurveKind::Preset(Preset::Linear), 2., 0.),
        8.,
    )
}

#[test]
fn flight_uses_remaining_time() {
    let start = flight(60., 150., false);
    assert_eq!(start.place(9.), 105.);
    for (length, offset, target) in [
        (500., 60., 150.),
        (500., 95., 185.),
        (500., 395., 400.),
        (250., 60., 150.),
        (130., 60., 30.),
        (130., 10., 30.),
        (130., -200., 0.),
    ] {
        let mut f = start.clone();
        f.follow(offset, length - 100., None, 9.);
        assert_eq!([f.to, f.shown, f.place(10.)], [target, offset, target]);
        assert!(
            (f.place(9.)
                - if target == offset + 90. {
                    target - 45.
                } else {
                    offset
                })
            .abs()
                <= 1e-9
        );
        f = start.clone();
        f.follow(offset, length - 100., None, 11.);
        assert_eq!(f.place(11.), target);
    }
}

#[test]
fn arrived_flight_stays() {
    for (offset, stays) in [
        (150., true),
        (150.009, true),
        (149.991, true),
        (150.02, false),
        (149., false),
    ] {
        let mut f = flight(offset, 200., true);
        f.follow(offset, 150., None, 9.);
        assert!((f.place(9.) - if stays { 150. } else { offset }).abs() <= 1e-9);
    }
}

#[test]
fn bottom_follows_content() {
    let mut f = flight(60., 200., true);
    f.follow(90., 320., None, 9.);
    assert_eq!([f.to, f.place(9.), f.place(10.)], [320., 90., 320.]);
    assert_eq!(f.end(), 10.);
    f.follow(90., 320., Some(40.), 9.);
    assert_eq!(f.to, 40.);
    f.follow(90., 0., None, 9.);
    assert_eq!(f.to, 0.);
}

#[test]
fn pin_samples_elapsed_time_including_overshoot() {
    let mut p = GlideSamples::default();
    pin_track(&mut p, 40., 2., 2.03125, |t| t * 40.);
    assert_eq!(p.times, [2., 2.0078125, 2.015625, 2.0234375, 2.03125]);
    assert_eq!(p.offsets, [-40., -27.5, -15., -2.5, 10.]);
}

#[test]
fn short_pins_include_both_endpoints() {
    let mut p = GlideSamples::default();
    pin_track(&mut p, -12., 3., 3.00390625, |t| t * 256.);
    assert_eq!(p.times, [3., 3.00390625]);
    assert_eq!(p.offsets, [12., 0.]);
    let capacities = (p.times.capacity(), p.offsets.capacity());
    pin_track(&mut p, 5., 0., 0., |_| 0.);
    assert_eq!(p.times, [0., 0.]);
    assert_eq!(p.offsets, [-5., -5.]);
    assert_eq!(capacities, (p.times.capacity(), p.offsets.capacity()));
}

#[test]
fn pin_sampling_is_bounded() {
    let mut p = GlideSamples::default();
    for (end, count) in [(1e20, 12001), (f64::INFINITY, 2), (f64::NAN, 2)] {
        pin_track(&mut p, 10., 0., end, |_| 0.5);
        assert_eq!(p.times.len(), count);
        assert_eq!(p.offsets.len(), count);
    }
}

#[test]
fn critical_spring_floors_duration() {
    assert_eq!(
        NavigationPlan::spring(0.01).kind,
        NavigationPlan::spring(0.05).kind
    );
    for duration in [0.05, 0.4] {
        let CurveKind::Spring {
            mass,
            stiffness,
            damping,
            ..
        } = NavigationPlan::spring(duration).kind
        else {
            panic!()
        };
        let w = 9.23 / duration;
        assert_eq!([mass, stiffness, damping], [1., w * w, 2. * w]);
    }
}

#[test]
fn glide_keyframes_normalize_times_and_offsets() {
    let mut out = GlideSamples::default();
    let empty = GlideSamples::default();
    let g = GlideTrack {
        samples: &empty,
        position: 0.,
        translation: 0.,
    };
    assert_eq!(g.keyframes(&mut out, GlidePlan::HOLD), None);
    let samples = GlideSamples {
        times: vec![10., 10.5, 11.],
        offsets: vec![0., 25., 50.],
    };
    let g = GlideTrack {
        samples: &samples,
        position: -100.,
        translation: 0.,
    };
    assert_eq!(g.keyframes(&mut out, 0.5), Some(1.5));
    assert_eq!(out.offsets, [100., 75., 50.]);
    assert_eq!(out.times, [0., 0.5 / 1.5, 1. / 1.5, 1.]);
}

#[test]
fn tracking_blend_prune_and_reveal() {
    let b = TrackingBlend {
        from: 20.,
        begin: 10.,
        duration: 1.,
    };
    for (mut existing, at, expected) in [
        (TrackingBlend::default(), 10.5, 5.),
        (b, 10.5, 15.),
        (b, 12., 5.),
    ] {
        existing.restart(5., at, 1.);
        assert_eq!(existing.from, expected);
    }
    assert_eq!(COUNTER_KEY_PRUNE_THRESHOLD, 32);
    assert_eq!(GLIDE_PIN_HOLD_DURATION, 3600.);
    assert_eq!(reveal_displacement(10.2, 4.6, 2.), 14.5);
    assert_eq!(reveal_displacement(10.6, 4.6, 0.), 16.);
}

fn plan(v: f64, max: f64, bounce: bool) -> GlidePlan {
    GlidePlan::new(
        10.,
        500.,
        v,
        Edges {
            furthest: max,
            length: 600.,
            bounces_at_start: bounce,
            bounces_at_end: bounce,
        },
        2.,
        None,
    )
}

#[test]
fn a_glide_moves_one_way_and_rests() {
    let p = plan(3000., 100000., false);
    assert!((p.offset(10.) - 500.).abs() <= 0.001);
    let n = ((p.finish() - 10.) * 60.) as usize;
    assert!(n >= 10);
    for i in 1..=n {
        assert!(p.offset(10. + (i - 1) as f64 / 60.) <= p.offset(10. + i as f64 / 60.));
    }
    assert_eq!(p.offset(p.finish()), p.rest());
    assert_eq!(p.speed(p.finish()), 0.);
}

#[test]
fn stiff_edge_stops_glide() {
    let p = plan(6000., 700., false);
    assert_eq!(p.rest(), 700.);
    assert!(p.offset(p.finish() - 0.001) <= 700.);
    assert!(p.finish() < plan(6000., 100000., false).finish());
}

#[test]
fn bouncing_edge_overshoots_and_returns() {
    let p = plan(6000., 700., true);
    assert!(
        (0..=((p.finish() - 10.) * 120.) as usize).any(|i| p.offset(10. + i as f64 / 120.) > 700.)
    );
    assert_eq!(p.rest(), 700.);
    assert!(p.is_bouncing(p.finish()));
}

#[test]
fn sampled_keys_replay_the_plan() {
    let plan = plan(3000., 100000., false);
    let mut samples = GlideSamples::default();
    plan.samples(10., None, &mut samples);
    assert_eq!(samples.times.first(), Some(&10.));
    assert_eq!(samples.times.last(), Some(&plan.finish()));
    assert_eq!(samples.offsets.last(), Some(&plan.rest()));
    assert!(samples.times.windows(2).all(|t| t[0] < t[1]));
    let track = GlideTrack {
        samples: &samples,
        position: 0.,
        translation: 0.,
    };
    for i in 1..=20 {
        let t = plan.frames().frame(i as f64);
        assert!((track.offset(t) - plan.offset(t)).abs() <= 0.001);
    }
}

#[test]
fn wheel_uses_lines_for_coarse_wheel() {
    let delta = Point { x: 0., y: -2. };
    assert_eq!(wheel_distance(delta, true, None), 2.);
    assert_eq!(wheel_distance(delta, false, None), 48.);
    assert_eq!(wheel_distance(Point { x: -7., y: 0. }, true, None), 0.);
}

#[test]
fn tracking_blend_fades_linearly() {
    let b = TrackingBlend {
        from: 10.,
        begin: 1.,
        duration: 0.5,
    };
    assert_eq!(
        [b.remaining(0.), b.remaining(1.25), b.remaining(2.)],
        [10., 5., 0.]
    );
}

#[test]
fn page_step_follows_axis_and_leaves_sliver() {
    let mut page = scroll(false);
    page.value = 400.;
    assert_eq!(
        [Down, Up, Left, Right].map(|dir| page.turning(dir, None)),
        [Some(576.), Some(224.), None, None]
    );
    let mut strip = scroll(true);
    strip.value = 500.;
    assert_eq!(
        [Right, Left, Up, Down].map(|dir| strip.turning(dir, None)),
        [Some(776.), Some(224.), None, None]
    );
    strip.page_length = ScrollPosition::page_step(10., [0.; 2]);
    assert_eq!(strip.turning(Right, None), Some(501.));
    assert_eq!(ScrollPosition::page_step(200., [12., 8.]), 156.);
}

#[test]
fn reversed_pin_checks_start_before_end() {
    let mut samples = GlideSamples::default();
    pin_track(&mut samples, 2., 2., 1., |t| t);
    let track = GlideTrack {
        samples: &samples,
        position: 0.,
        translation: 10.,
    };
    assert_eq!(track.offset(1.5), 8.);
    assert_eq!(track.offset(2.), 6.);
}

#[test]
fn glide_project_rejects_non_positive_or_non_finite_span() {
    for (initial_times, hold) in [
        (vec![10., 1.], 0.),
        (vec![10., 10., 1.], 0.),
        (vec![10., 11., 1.], -1.),
        (vec![10., 11., 1.], -2.),
        (vec![10., f64::INFINITY, 1.], 0.5),
        (vec![10., f64::NAN, 1.], 0.5),
        (vec![f64::NAN, 11., 1.], 0.5),
        (vec![10., 11., 1.], f64::NAN),
        (vec![10., 11., 1.], f64::INFINITY),
        (vec![-f64::MAX, f64::MAX, 1.], 0.),
    ] {
        let mut times = initial_times.clone();
        let mut offsets = vec![10., 20.];
        assert_eq!(
            GlideTrack::project(&mut times, &mut offsets, 5., hold),
            None,
            "{initial_times:?} hold={hold}"
        );
        assert_eq!(times.len(), initial_times.len());
        assert_eq!(offsets, [10., 20.]);
        for (got, expected) in times.iter().zip(&initial_times) {
            assert_eq!(got.to_bits(), expected.to_bits());
        }
    }

    let mut times = vec![10., 10., 1.];
    let mut offsets = vec![0., 25.];
    assert_eq!(GlideTrack::project(&mut times, &mut offsets, -100., 0.5), Some(0.5));
    assert_eq!(times, [0., 0., 1.]);
    assert_eq!(offsets, [100., 75.]);
}
