use super::*;
const TRACK: Edges = Edges {
    furthest: 1000.,
    length: 400.,
    bounces_at_start: true,
    bounces_at_end: true,
};
fn pulled(mut offset: f64, delta: f64, times: usize, track: Edges) -> (Stretch, f64) {
    let mut s = Stretch::default();
    for _ in 0..times {
        offset = s.pull(offset, delta, track, 1.);
    }
    (s, offset)
}
#[test]
fn edge_gives_like_rubber_band() {
    let mut band = RubberBand::new(TRACK.geometry(), 0.);
    band.points_per_pixel = 1.;
    for _ in 0..30 {
        band.add_delta(20., 0.);
    }
    assert_eq!(band.position(), -40.);
    assert_eq!(pulled(0., 20., 30, TRACK).1, -40.);
    assert_eq!(pulled(1000., -20., 6, TRACK).1, 1026.);
}
#[test]
fn small_pulls_add_up() {
    assert_eq!(pulled(0., 2., 1, TRACK).1, 0.);
    assert!(pulled(0., 2., 20, TRACK).1 < -1.);
}
#[test]
fn pull_back_leaves_edge() {
    let (mut s, mut offset) = pulled(0., 20., 6, TRACK);
    assert_eq!(offset, -8.);
    for _ in 0..9 {
        offset = s.pull(offset, -20., TRACK, 1.);
    }
    assert!(offset > 30.);
    assert!(!stretches(TRACK, offset));
}
#[test]
fn one_stiff_edge() {
    let stiff = Edges {
        bounces_at_start: false,
        ..TRACK
    };
    assert_eq!(pulled(0., 20., 6, stiff).1, 0.);
    assert!(pulled(1000., -20., 6, stiff).1 > 1020.);
    assert_eq!(
        [-5., 500., 1005.].map(|x| held(stiff, x)),
        [0., 500., 1005.]
    );
    assert_eq!(
        [-5., 0., 1000., 1005.].map(|x| stretches(stiff, x)),
        [true, false, false, true]
    );
}
#[test]
fn stretched_edge_returns_until_pulled() {
    let (mut s, x) = pulled(0., 50., 20, TRACK);
    assert!(s.settling.is_none());
    s.settle(x, 0., TRACK, 1., 5.);
    assert!(s.settling.is_some());
    let later = s.settled_offset(5.1).unwrap();
    assert!(later > x && later < 0.);
    let x = s.pull(later, 20., TRACK, 1.);
    assert!(s.settling.is_none());
    assert!(x < later);
    s.settle(x, 0., TRACK, 1., 6.);
    assert_eq!(s.settled_offset(8.), Some(0.));
    assert!(s.settling.is_none());
    assert_eq!(s.settled_offset(8.), None);
}
#[test]
fn momentum_overshoots_and_returns() {
    let mut s = Stretch::default();
    s.settle(1000., 3000., TRACK, 1., 0.);
    let offsets = (1..=120)
        .filter_map(|i| s.settled_offset(i as f64 / 60.))
        .collect::<Vec<_>>();
    let peak = offsets.iter().copied().fold(0., f64::max);
    assert!((peak - (1000. + 0.31 * 3000. / 12.5 * (-1f64).exp())).abs() <= 1.5);
    assert_eq!(offsets.last(), Some(&1000.));
    assert!(s.settling.is_none());
}
#[test]
fn stretched_edge_follows_content_growth() {
    let longer = Edges {
        furthest: 1300.,
        ..TRACK
    };
    for (x, v, moved) in [
        (1040., 0., 300.),
        (1010., 2000., 300.),
        (-40., 0., 0.),
        (-10., -2000., 0.),
    ] {
        let mut s = Stretch::default();
        s.settle(x, v, TRACK, 1., 0.);
        s.follow(TRACK, 0.);
        assert!(s.settling.is_some());
        let mut same = s.clone();
        s.follow(longer, if x > 0. { x - 1000. } else { x });
        assert!(
            (s.settled_offset(0.05).unwrap() - (same.settled_offset(0.05).unwrap() + moved)).abs()
                <= 1.
        );
        assert_eq!(
            s.settled_offset(3.),
            Some(if x > 500. { 1300. } else { 0. })
        );
    }
    let mut s = Stretch::default();
    s.settle(1000., 2000., TRACK, 1., 0.);
    s.follow(longer, 0.);
    assert!(s.settling.is_none());
}
#[test]
fn edges_and_overscroll() {
    let elastic = edges(250., 100., true, true, false, true);
    assert!(elastic.bounces_at_start && elastic.bounces_at_end);
    let stiff = edges(250., 100., true, true, false, false);
    assert!(!stiff.bounces_at_start && !stiff.bounces_at_end);
    let strip = edges(300., 200., false, false, false, true);
    assert!(!strip.bounces_at_start && !strip.bounces_at_end);
    assert_eq!(
        [-7., 0., 250., 262.].map(|v| overscroll(v, 250.)),
        [-7., 0., 0., 12.]
    );
}
#[derive(Default)]
struct Surface {
    stretch: Stretch,
    time: f64,
}
impl Surface {
    fn send(&mut self, dx: f64, p: u64, x: f64) -> f64 {
        self.time += 1. / 60.;
        self.stretch.offset(
            Tick {
                phase: EventPhase(p),
                timestamp: 10. + self.time,
                now: 10. + self.time,
                delta: dx,
            },
            x,
            edges(400., 300., true, true, false, true),
            2.,
        )
    }
}
#[test]
fn inside_follows_fingers() {
    let mut s = Surface::default();
    for (d, p, x, next) in [
        (-30., 1, 0., 30.),
        (-45., 4, 30., 75.),
        (20., 4, 75., 55.),
        (0., 8, 55., 55.),
    ] {
        assert_eq!(s.send(d, p, x), next);
    }
    assert!(s.stretch.settling.is_none());
}
#[test]
fn past_edge_stretches_less_and_settles() {
    let mut s = Surface::default();
    let mut x = 0.;
    let steps: [f64; 21] = std::array::from_fn(|i| {
        let previous = x;
        x = s.send(150., if i == 0 { 1 } else { 4 }, x);
        previous - x
    });
    assert!(x < -20. && x > -300.);
    assert!(steps[2] > steps[20]);
    assert_eq!(s.send(0., 8, x), x);
    let end = s.stretch.settling.unwrap().finish();
    let half = s.stretch.settled_offset((10. + s.time + end) / 2.).unwrap();
    assert!(half > x && half <= 0.);
    assert_eq!(s.stretch.settled_offset(end), Some(0.));
    assert!(s.stretch.settling.is_none());
}
#[test]
fn fling_ignores_remaining_momentum_until_new_touch() {
    let mut s = Surface::default();
    assert_eq!(s.send(-40., 1, 330.), 370.);
    assert_eq!(s.send(-20., 0, 370.), 390.);
    assert_eq!(s.send(-20., 0, 390.), 390.);
    let plan = s.stretch.settling.unwrap();
    assert!(
        (0..)
            .map(|i| 10. + s.time + i as f64 / 120.)
            .take_while(|t| *t <= plan.finish())
            .any(|t| plan.offset(t) > 400.)
    );
    assert_eq!(plan.rest(), 400.);
    assert_eq!(s.send(-20., 0, 396.), 396.);
    assert_eq!(s.send(0., 32, 404.), 404.);
    assert!(s.stretch.settling.is_none());
    assert_eq!(s.send(0., 16, 404.), 404.);
    assert!(s.stretch.settling.is_some());
}
#[test]
fn stiff_edge_holds_offset() {
    let mut s = Stretch::default();
    for (i, (delta, phase, x)) in [(50., 1, 20.), (50., 4, 0.), (0., 8, 0.), (30., 0, 0.)]
        .into_iter()
        .enumerate()
    {
        let now = 10. + (i + 1) as f64 / 60.;
        assert_eq!(
            s.offset(
                Tick {
                    delta,
                    phase: EventPhase(phase),
                    timestamp: now,
                    now
                },
                x,
                edges(400., 300., false, true, false, true),
                2.
            ),
            0.
        );
    }
    assert!(s.settling.is_none());
}

struct Router {
    strip: Strip,
    route: StripWheel,
    released: Vec<u64>,
    token: u64,
}
impl Router {
    fn new(horizontal_only: bool) -> Self {
        Self {
            strip: Strip {
                furthest: 880.,
                rendered: true,
                horizontal_only,
                ..Default::default()
            },
            route: StripWheel::default(),
            released: vec![],
            token: 0,
        }
    }
    fn send(&mut self, x: f64, y: f64, p: u64, m: u64, hit: bool, precise: bool) -> bool {
        self.token += 1;
        let event = WheelEvent {
            token: self.token,
            phase: EventPhase(p),
            momentum: EventPhase(m),
            delta: Point { x, y },
            shift: false,
        };
        self.route.route(
            event,
            precise,
            &mut self.released,
            || hit.then_some(InstanceId(4)),
            |_| Some(self.strip),
        ).map(|(id, _)| id) == Some(InstanceId(4))
    }
}
#[test]
fn unphased_wheels_decided_event_by_event() {
    let mut r = Router::new(true);
    assert!(r.send(-5., 4., 0, 0, true, true));
    assert!(!r.send(4., -4., 0, 0, true, true));
    assert!(!r.send(0., -4., 0, 0, true, true));
    r.strip.horizontal_only = false;
    assert!(r.send(0., -4., 0, 0, true, true));
    assert!(!r.send(4., 0., 0, 0, false, true));
    assert!(r.route.buffered().is_empty());
}
#[test]
fn passing_strip_stops_taking_plain_wheels_at_edge() {
    let mut r = Router::new(true);
    r.strip.passes_wheel = true;
    assert!(!r.send(0., -2., 0, 0, true, true));
    assert!(r.send(0., -2., 0, 0, true, false));
    assert_eq!(
        wheel_distance(Point { x: 0., y: -2. }, false, Some(r.strip)),
        24.
    );
    assert!(!r.send(0., 2., 0, 0, true, false));
    r.strip.offset = r.strip.furthest;
    assert!(!r.send(0., -2., 0, 0, true, false));
    assert!(r.send(0., 2., 0, 0, true, false));
    assert!(!r.send(0., 2., 0, 0, true, true));
    assert!(!Router::new(true).send(0., -2., 0, 0, true, false));
}
#[test]
fn rtl_starts_on_right() {
    let mut s = Router::new(true).strip;
    s.rtl = true;
    s.passes_wheel = true;
    s.offset = s.leading(0.);
    assert_eq!(s.offset, 880.);
    assert_eq!(s.passing_distance(-3.), Some(-3.));
    assert_eq!(s.passing_distance(3.), None);
}
#[test]
fn wheel_moves_in_both_directions() {
    for rtl in [false, true] {
        let mut s = Router::new(false).strip;
        s.rtl = rtl;
        s.offset = s.leading(0.);
        let end = s.furthest;
        let mut turn = |y, x, precise| {
            let d = wheel_distance(Point { x, y }, precise, Some(s));
            s.offset = (s.offset + d).clamp(0., end);
            s.leading(s.offset)
        };
        for (dy, next) in [
            (2., 0.),
            (-2., 24.),
            (-1000., end),
            (-2., end),
            (2., end - 24.),
        ] {
            assert_eq!(turn(dy, 0., false), next);
        }
        let sideways = if rtl { -5. } else { 5. };
        assert_eq!(turn(0., sideways, true), end - 29.);
        assert_eq!(turn(sideways, 0., true), end - 34.);
    }
}
#[test]
fn first_moving_event_latches_through_momentum() {
    let mut r = Router::new(true);
    assert!(r.send(0., 0., 1, 0, true, true));
    assert_eq!(r.route.buffered().len(), 1);
    assert!(r.send(9., 2., 4, 0, false, true));
    assert!(r.route.buffered().is_empty());
    for (y, p, m) in [(40., 4, 0), (0., 8, 0), (8., 0, 4), (0., 0, 8)] {
        assert!(r.send(0., y, p, m, false, true));
    }
    assert!(!r.send(0., 8., 0, 4, true, true));
    assert!(r.send(8., 0., 0, 4, true, true));
    assert!(r.released.is_empty());
}
#[test]
fn vertical_gesture_returns_held_events_in_order() {
    let mut r = Router::new(true);
    assert!(r.send(0., 0., 32, 0, true, true));
    assert!(r.send(0., 0., 1, 0, true, true));
    assert!(!r.send(3., 3., 4, 0, true, true));
    assert_eq!(r.released, [1, 2]);
    assert!(r.route.buffered().is_empty());
    assert!(!r.send(30., 0., 4, 0, true, true));
    assert!(!r.send(30., 0., 0, 4, true, true));
    assert_eq!(r.released.len(), 2);
    assert!(r.send(30., 0., 1, 0, true, true));
    assert!(r.released.is_empty());
}
#[test]
fn resting_touch_restarts_and_begin_continues() {
    let mut r = Router::new(true);
    for (phase, n) in [(1, 1), (1, 2), (32, 1)] {
        r.send(0., 0., phase, 0, true, true);
        assert_eq!(r.route.buffered().len(), n);
    }
    r.strip.horizontal_only = false;
    r.send(0., 0., 1, 0, true, true);
    assert!(r.route.buffered().is_empty());
    r.strip.horizontal_only = true;
    r.send(0., 0., 32, 0, true, true);
    r.send(0., 0., 16, 0, true, true);
    assert!(r.route.buffered().is_empty());
    assert!(!r.send(0., 5., 0, 4, true, true));
    r.send(0., 0., 32, 0, true, true);
    assert!(!r.send(0., 5., 0, 0, true, true));
    assert!(r.route.buffered().is_empty() && r.released.is_empty());
}
#[test]
fn the_mac_strip_gestures_stay_with_what_their_first_move_chose() {
    // (x, y, phase, momentum, reaches the strip), as `StripWheelTests` of the Mac sent them.
    let gestures: [&[(f64, f64, u64, u64, bool)]; 3] = [
        &[(0., -10., 1, 0, false), (-20., -10., 4, 0, false), (-20., 0., 0, 4, false), (0., 0., 8, 0, false),
          (0., 0., 0, 8, false), (-30., 0., 1, 0, true), (-30., 0., 4, 0, true)],
        &[(0., 0., 1, 0, true), (-30., 0., 4, 0, true), (0., 0., 8, 0, true), (0., 0., 0, 8, true),
          (0., 0., 1, 0, true), (0., -20., 4, 0, false)],
        &[(0., 0., 1, 0, true), (-20., 0., 4, 0, true)],
    ];
    for (gesture, events) in gestures.into_iter().enumerate() {
        let mut r = Router::new(true);
        for (at, &(x, y, phase, momentum, strip)) in events.iter().enumerate() {
            assert_eq!(r.send(x, y, phase, momentum, true, true), strip, "gesture {gesture}, event {at}");
        }
        assert!(r.route.buffered().is_empty(), "gesture {gesture}");
    }
}

#[test]
fn plain_strip_takes_whole_gesture() {
    let mut r = Router::new(false);
    assert!(r.send(0., 30., 1, 0, true, true));
    assert!(r.send(0., 0., 4, 0, false, true));
    assert!(r.send(0., 30., 4, 0, false, true));
    assert!(r.route.buffered().is_empty());
}
#[test]
fn gesture_that_started_beside_strip_never_reaches_it() {
    let mut r = Router::new(true);
    assert!(!r.send(9., 0., 1, 0, false, true));
    assert!(!r.send(9., 0., 4, 0, true, true));
    assert!(!r.send(9., 0., 0, 4, true, true));
}
#[test]
fn gone_or_fitting_strip_left_alone() {
    let mut r = Router::new(true);
    assert!(r.send(9., 0., 1, 0, true, true));
    r.strip.rendered = false;
    assert!(!r.send(9., 0., 4, 0, false, true));
    r.strip.rendered = true;
    assert!(r.send(9., 0., 4, 0, false, true));
    r.strip.furthest = 0.;
    assert!(!r.send(9., 0., 4, 0, false, true));
    assert!(
        r.route.route(
            WheelEvent {
                phase: EventPhase::CHANGED,
                ..Default::default()
            },
            true,
            &mut r.released,
            || None,
            |_| None
        ).is_none()
    );
}
