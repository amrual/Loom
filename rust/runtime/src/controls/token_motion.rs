use loom_motion::Curve;

pub const SMALL: f64 = 0.6;
pub const FADE: f64 = 0.2;
pub const SHAKE: f64 = 0.32;
const SHAKE_STEP: f64 = 0.04;
const SHAKE_DISTANCE: f64 = 3.;

pub fn spring() -> Curve {
    Curve::stiff(1., 420., 30., 0.)
}

pub fn ease() -> Curve {
    Curve::named("easeOut", FADE, 0.)
}

pub fn mix(a: f64, b: f64, progress: f64) -> f64 {
    a + (b - a) * progress
}

pub fn travel_curve(reduced: bool) -> Curve {
    if reduced { ease() } else { spring() }
}

pub fn travel(from: [f64; 2], to: [f64; 2], elapsed: f64, reduced: bool) -> [f64; 2] {
    let progress = travel_curve(reduced).progress(elapsed);
    [mix(from[0], to[0], progress), mix(from[1], to[1], progress)]
}

pub fn opacity(from: f64, leaving: bool, elapsed: f64) -> f64 {
    mix(from, if leaving { 0. } else { 1. }, ease().progress(elapsed))
}

pub fn scale(from: f64, leaving: bool, elapsed: f64) -> f64 {
    if leaving {
        mix(from, SMALL, Curve::named("easeIn", FADE, 0.).progress(elapsed))
    } else {
        mix(SMALL, 1., spring().progress(elapsed))
    }
}

pub fn shake(elapsed: f64) -> Option<f64> {
    (0.0..SHAKE).contains(&elapsed).then(|| {
        let phase = (elapsed / SHAKE_STEP) % 2.;
        SHAKE_DISTANCE * (1. - 2. * (phase - 1.).abs())
    })
}

#[test]
fn the_shake_swings_three_points_every_forty_milliseconds() {
    let at = |time| shake(time).map(|by| (by * 100.).round() / 100.);
    assert_eq!([0., 0.02, 0.04, 0.08, 0.3, SHAKE].map(at), [Some(-3.), Some(0.), Some(3.), Some(-3.), Some(0.), None]);
}

#[test]
fn chips_travel_on_a_spring_and_ease_when_motion_is_reduced() {
    assert_eq!(travel([0., 0.], [10., 20.], 0., false), [0., 0.]);
    assert_eq!(travel([0., 0.], [10., 20.], FADE, true), [10., 20.]);
    assert_eq!(travel([0., 0.], [10., 20.], spring().duration, false), [10., 20.]);
    assert_eq!([opacity(0., false, FADE), opacity(1., true, FADE), scale(1., true, FADE), scale(SMALL, false, 0.)], [1., 0., SMALL, SMALL]);
}
