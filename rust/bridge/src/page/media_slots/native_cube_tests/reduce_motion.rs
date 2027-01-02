use super::*;

// Never call the native-pose or media-slot queries: only read actual Rect draw
// commands, scene wakes, and the existing nextWake/frameWake bridge answers.
fn render_drawn_cube(stage: &mut Stage, time: f64, progress: Option<f64>, reduced: bool) {
    // Stage::draw puts the real RendersFrames and ReduceMotion flags in its
    // surface packet. A plain placement or an env-only flag cannot pass this.
    stage.reduces_motion = reduced;
    match progress {
        Some(p) => { stage.draw(time, &[("progress", Input::Double(p))]); }
        None => { stage.draw(time, &[]); }
    }
    stage.page(|live| assert_eq!(live.surface.reduces_motion, reduced));
}

#[track_caller]
fn expect_drawn_cube_wake(stage: &Stage, moving: bool) {
    let (due, frame) = with_page_snapshot(stage.id, |s| {
        let scene = s.display.drawing().unwrap();
        (scene.next_wake(), scene.frame_wake())
    }).unwrap();
    // Independent internal and existing bridge-public wake signals must agree.
    for (name, wake) in [("scene", due), ("scene frame", frame),
        ("host nextWake", stage.due()), ("host frameWake", stage.wake())] {
        assert_eq!(wake.is_some(), moving, "{name} at {}: {wake:?}", stage.time);
    }
}

#[track_caller]
fn drawn_cube_levels(stage: &Stage, visible: [bool; 2]) -> [f64; 2] {
    let faces = draws(stage);
    assert_eq!(faces.map(|s| s.is_some()), visible, "drawn Rect faces at {}", stage.time);
    // open() has a 0.75 outer opacity and 0.625 model leaf opacity; the
    // cube should replace the latter, not multiply it.
    let levels = faces.map(|s| s.map_or(0., |(_, opacity)| opacity / 0.75));
    near(levels[0] + levels[1], 1.);
    levels
}

#[track_caller]
fn expect_drawn_cube_progress(stage: &Stage, progress: f64, visible: [bool; 2]) {
    let levels = drawn_cube_levels(stage, visible);
    near(levels[0], 1. - progress);
    near(levels[1], progress);
}

#[track_caller]
fn expect_drawn_cube_flat(stage: &Stage, side: usize, flat: [[f64; 2]; 4]) {
    let (corners, level) = draws(stage)[side].unwrap();
    assert_corners_near(corners, flat, "drawn endpoint must be flat");
    near(level, 0.75);
}

#[test]
fn pure_drawn_cube_reduced_motion_snaps_both_ends_without_an_animation_wake() {
    for direction in ["right", "left"] {
        let mut stage = open(direction, false, false);  // two actual Rect fills
        render_drawn_cube(&mut stage, 0., None, true);
        let flat = draws(&stage)[0].unwrap().0;
        expect_drawn_cube_progress(&stage, 0., [true, false]);
        expect_drawn_cube_wake(&stage, false);
        // Keep live drags responsive; only the automatic settle is suppressed.
        for (time, progress, visible) in [
            (1., 0.4, [true; 2]), (2., 1., [false, true]),
            (3., 0.6, [true; 2]), (4., 0., [true, false]),
        ] {
            render_drawn_cube(&mut stage, time, Some(progress), true);
            expect_drawn_cube_progress(&stage, progress, visible);
            expect_drawn_cube_wake(&stage, false);
            if progress == 0. || progress == 1. {
                expect_drawn_cube_flat(&stage, progress as usize, flat);
            }
        }
    }
}

#[test]
fn pure_drawn_cube_reduce_motion_toggle_cancels_settle_and_cannot_resume_it() {
    for direction in ["right", "left"] {
        let mut stage = open(direction, false, false);
        render_drawn_cube(&mut stage, 0., None, false);
        let flat = draws(&stage)[0].unwrap().0;
        expect_drawn_cube_progress(&stage, 0., [true, false]);
        expect_drawn_cube_wake(&stage, false);
        render_drawn_cube(&mut stage, 1., Some(0.4), false);
        expect_drawn_cube_progress(&stage, 0.4, [true; 2]);
        expect_drawn_cube_wake(&stage, false);
        render_drawn_cube(&mut stage, 2., Some(1.), false);
        expect_drawn_cube_progress(&stage, 0.4, [true; 2]);
        expect_drawn_cube_wake(&stage, true);
        render_drawn_cube(&mut stage, 2.05, None, false);
        let incoming = drawn_cube_levels(&stage, [true; 2])[1];
        assert!(incoming > 0.4 && incoming < 1., "the ordinary release genuinely interpolates");
        expect_drawn_cube_wake(&stage, true);

        // Cancel without changing progress; turn motion back on *before* the
        // original 250ms deadline, never restoring that discarded animation.
        for (time, reduced) in [(2.1, true), (2.15, false), (2.21, false), (2.26, false)] {
            render_drawn_cube(&mut stage, time, None, reduced);
            expect_drawn_cube_progress(&stage, 1., [false, true]);
            expect_drawn_cube_flat(&stage, 1, flat);
            expect_drawn_cube_wake(&stage, false);
        }
        // A genuinely new reverse release under normal motion still animates.
        render_drawn_cube(&mut stage, 3., Some(0.6), false);
        expect_drawn_cube_progress(&stage, 0.6, [true; 2]);
        expect_drawn_cube_wake(&stage, false);
        render_drawn_cube(&mut stage, 4., Some(0.), false);
        expect_drawn_cube_progress(&stage, 0.6, [true; 2]);
        expect_drawn_cube_wake(&stage, true);
        render_drawn_cube(&mut stage, 4.1, None, false);
        let incoming = drawn_cube_levels(&stage, [true; 2])[1];
        assert!(incoming > 0. && incoming < 0.6, "a new reverse release must interpolate");
        expect_drawn_cube_wake(&stage, true);
        render_drawn_cube(&mut stage, 4.26, None, false);
        expect_drawn_cube_progress(&stage, 0., [true, false]);
        expect_drawn_cube_flat(&stage, 0, flat);
        expect_drawn_cube_wake(&stage, false);
    }
}
