use loom_game::{CameraRig, Point3};

const NONE: Point3 = [0.0; 3];

fn near(a: f32, b: f32, accuracy: f32) -> bool {
    (a - b).abs() <= accuracy
}

fn still(smoothing: f32) -> CameraRig {
    let mut rig = CameraRig::default();
    rig.smoothing = smoothing;
    rig.reset(NONE);
    rig
}

#[test]
fn settles_far_from_the_origin() {
    let mut rig = CameraRig::default();
    rig.reset([9800.0, 0.0, 0.0]);
    let target = [10000.0, 0.0, 0.0];
    rig.step(target, NONE, 1.0 / 120.0);
    assert!(rig.position()[0] < target[0]);
    assert!(!rig.settled());
    (0..600).for_each(|_| rig.step(target, NONE, 1.0 / 120.0));
    assert_eq!(rig.position(), target);
    assert!(rig.settled());
}

#[test]
fn a_clamped_camera_keeps_tracking_until_look_ahead_decays() {
    let mut rig = still(0.0);
    rig.bounds_min = Some(NONE);
    rig.bounds_max = Some([100.0, 100.0, 0.0]);
    rig.look_ahead = [0.25, 0.0, 0.0];
    rig.look_ahead_smoothing = 0.3;
    let target = [90.0, 0.0, 0.0];
    rig.step(target, [300.0, 0.0, 0.0], 0.1);
    rig.step(target, NONE, 0.1);
    assert_eq!(rig.position()[0], 100.0);
    assert!(!rig.settled());
    for _ in 0..60 {
        if rig.settled() {
            break;
        }
        rig.step(target, NONE, 0.1);
    }
    assert!(near(rig.position()[0], target[0], 0.001));
    assert!(rig.settled());
}

#[test]
fn is_not_settled_while_the_last_shake_is_drawn() {
    let mut rig = still(0.0);
    rig.seed(7);
    rig.shake(1.0);
    while rig.trauma() > 0.0 {
        rig.step(NONE, NONE, 1.0 / 60.0);
    }
    assert_ne!(rig.interpolated(0.5), NONE);
    assert!(!rig.settled());
    rig.step(NONE, NONE, 1.0 / 60.0);
    assert_eq!(rig.interpolated(0.5), NONE);
    assert!(rig.settled());
}

#[test]
fn reset_ends_a_shake() {
    let mut rig = still(0.0);
    rig.seed(7);
    rig.shake(0.9);
    rig.step(NONE, NONE, 1.0 / 60.0);
    assert!(rig.trauma() > 0.0);
    let spawn = [100.0, 50.0, 0.0];
    rig.reset(spawn);
    assert_eq!((rig.trauma(), rig.shake_offset()), (0.0, NONE));
    assert!(rig.settled());
    rig.step(spawn, NONE, 1.0 / 60.0);
    assert_eq!(rig.shake_offset(), NONE);
    assert_eq!(rig.interpolated(0.5), spawn);
}

#[test]
fn dead_zone_and_bounds() {
    let mut rig = CameraRig::default();
    rig.smoothing = 0.0;
    rig.dead_zone = [100.0, 60.0, 0.0];
    rig.reset([200.0, 100.0, 0.0]);
    rig.step([240.0, 120.0, 0.0], NONE, 1.0 / 60.0);
    assert_eq!(rig.position(), [200.0, 100.0, 0.0]);
    rig.step([300.0, 100.0, 0.0], NONE, 1.0 / 60.0);
    assert!(near(rig.position()[0], 250.0, 1e-4));
    rig.bounds_min = Some(NONE);
    rig.bounds_max = Some([1000.0, 300.0, 0.0]);
    rig.view_half = [200.0, 150.0, 0.0];
    rig.step([2000.0, -500.0, 0.0], NONE, 1.0 / 60.0);
    assert!(near(rig.position()[0], 800.0, 1e-4));
    assert!(near(rig.position()[1], 150.0, 1e-4));
    rig.view_half = [800.0, 150.0, 0.0];
    rig.step(NONE, NONE, 1.0 / 60.0);
    assert!(near(rig.position()[0], 500.0, 1e-4));
}

#[test]
fn look_ahead_and_smoothing() {
    let mut look = still(0.0);
    look.look_ahead = [0.5, 0.0, 0.0];
    look.look_ahead_smoothing = 0.0;
    look.step(NONE, [100.0, 0.0, 0.0], 1.0 / 60.0);
    assert!(near(look.position()[0], 50.0, 1e-4));

    let (mut once, mut twice) = (still(0.2), still(0.2));
    (0..12).for_each(|_| once.step([100.0, 0.0, 0.0], NONE, 1.0 / 60.0));
    (0..24).for_each(|_| twice.step([100.0, 0.0, 0.0], NONE, 1.0 / 120.0));
    assert!(near(once.position()[0], twice.position()[0], 1e-3));
    assert!(near(once.position()[0], 100.0 * (1.0 - (-1.0_f32).exp()), 0.01));
}

#[test]
fn shake_fades_out() {
    let mut rig = still(0.0);
    rig.seed(7);
    rig.shake(1.0);
    let mut peak = 0.0_f32;
    for _ in 0..120 {
        rig.step(NONE, NONE, 1.0 / 60.0);
        let [x, y, z] = rig.shake_offset();
        peak = peak.max((x * x + y * y + z * z).sqrt());
        assert!(x.abs() <= 8.001);
    }
    assert!(peak > 2.0);
    assert_eq!((rig.trauma(), rig.shake_offset()), (0.0, NONE));
    rig.step(NONE, NONE, 1.0 / 60.0);
    assert!(rig.settled());
    assert_eq!(rig.interpolated(0.5), NONE);
}

#[test]
fn bounds_order_zeros_and_pass_over_nan() {
    let mut rig = CameraRig::default();
    rig.bounds_min = Some([0.0; 3]);
    rig.bounds_max = Some([1.0; 3]);
    let [x, y, z] = rig.clamp([-0.0, f32::NAN, f32::INFINITY]);
    assert_eq!([x.to_bits(), y.to_bits(), z.to_bits()], [0.0_f32, 0.0, 1.0].map(f32::to_bits));
}

#[test]
fn step_shake_ignores_non_positive_and_non_finite_dt() {
    let mut rig = still(0.0);
    rig.seed(7);
    rig.shake(0.8);
    rig.step_shake(1.0 / 60.0);
    let expected_trauma = rig.trauma();
    let expected_offset = rig.shake_offset();
    assert!(expected_trauma > 0.0);
    assert_ne!(expected_offset, NONE);

    for bad_dt in [0.0, -0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        rig.step_shake(bad_dt);
        assert_eq!(rig.trauma(), expected_trauma, "dt={bad_dt}");
        assert_eq!(rig.shake_offset(), expected_offset, "dt={bad_dt}");
    }

    rig.shake(0.5);
    rig.step_shake(1.0 / 60.0);
    assert!(rig.shake_offset().iter().all(|v| v.is_finite()));
    assert_ne!(rig.shake_offset(), NONE);
}
