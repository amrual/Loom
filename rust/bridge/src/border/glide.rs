use super::{loom_glide_frame, loom_scroll_decision, loom_scroll_install, loom_wheel_distance};

#[test]
fn a_late_frame_target_steps_past_now_by_whole_periods() {
    assert!((loom_glide_frame(1.5, 1.2, 0.016) - 1.5).abs() <= 1e-9);
    assert!((loom_glide_frame(1.0, 1.05, 0.02) - 1.06).abs() <= 1e-9);
    assert!((loom_glide_frame(0.0, 0.01, 0.) - 1.0 / 60.).abs() <= 1e-9);
}

#[test]
fn a_coarse_wheel_counts_lines_and_a_sideways_move_is_no_distance() {
    assert_eq!(
        loom_wheel_distance(0., -2., true, false, 0., 0., false, false, false, false),
        2.
    );
    assert_eq!(
        loom_wheel_distance(0., -2., false, false, 0., 0., false, false, false, false),
        48.
    );
    assert_eq!(
        loom_wheel_distance(-7., 0., true, false, 0., 0., false, false, false, false),
        0.
    );
}

#[test]
fn an_instant_scroll_ends_the_running_one_and_only_a_move_with_time_left_flies() {
    use crate::page::{
        motion_tests::{packet, test_document},
        navigation::Order,
        open,
    };
    let bytes = test_document("ScrollView { Rect().frame(height: 2000) }");
    let page = open(Some(&bytes), 2, Some(&packet(None, None))).id;
    let order = Order {
        page,
        owner: 1,
        target: 12.,
        viewport: 100.,
        limit: 500.,
        animated: true,
        duration: 0.35,
        ..Default::default()
    };
    let decide = |order| loom_scroll_decision(order, [].as_ptr(), 0);
    for (animated, duration, cancels) in
        [(true, 0.35, false), (false, 0.35, true), (true, 0., true)]
    {
        let start = decide(order);
        assert!(loom_scroll_install(start.ticket, 0., 12., 500., 1., 0.).active);
        let next = decide(Order {
            animated,
            duration,
            ..order
        });
        assert_eq!(next.replaced == start.ticket, cancels);
        assert_eq!(next.join, !cancels);
        decide(Order {
            animated: false,
            ..order
        });
    }
    for (target, duration, flies) in [(12., 0.2, true), (0., 0.2, false), (12., 0., false)] {
        let start = decide(Order {
            target,
            duration,
            ..order
        });
        assert_eq!(
            loom_scroll_install(start.ticket, 0., target, 500., 1., 0.).active,
            flies
        );
    }
    assert!(crate::free(page));
}
