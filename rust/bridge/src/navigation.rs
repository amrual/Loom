use crate::scroll::ControlRect;
use loom_motion::pages::{PageMetrics, SwipePhase, SwipeTracker};
#[repr(C)]
pub struct Route {
    keep: f64,
    inset: f64,
    full: bool,
}
impl From<Route> for PageMetrics {
    fn from(r: Route) -> Self {
        Self {
            keep_left: r.keep,
            inset_left: r.inset,
            full_slide: r.full,
            ..Self::default()
        }
    }
}

fn optional(n: f64) -> Option<f64> {
    (!n.is_nan()).then_some(n)
}

use loom_motion::pages::{Direction, Scroll};

#[repr(C)]
#[derive(Default)]
pub struct Request {
    pub(crate) keep: f64,
    pub(crate) style: u8,
    pub(crate) attached: bool,
    pub(crate) swiping: bool,
    pub(crate) leaves: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct Transition {
    pub displayed: u64,
    pub motion: u8,
    pub animated: bool,
    pub aborts_swipe: bool,
    pub removes_previous: bool,
}

impl Request {
    pub fn transition(self, displayed: u64) -> Transition {
        use loom_motion::stack::Style;
        let style = if self.attached { Style::from(self.style) } else { Style::None };
        Transition {
            displayed,
            motion: style as u8,
            animated: style != Style::None,
            aborts_swipe: self.attached && (style == Style::None || (style == Style::Push && self.swiping)),
            removes_previous: self.leaves || self.keep > 0.,
        }
    }
}

pub fn target(
    close: bool,
    empty: bool,
    index: isize,
    specified: bool,
    depth: isize,
    locked: bool,
    at_root: bool,
) -> isize {
    let valid = depth > 1 && specified;
    let root = if close {
        depth > 1 && !locked
    } else if empty {
        !at_root
    } else {
        valid && index < 0 && !at_root
    };
    if root {
        -2
    } else if valid && index >= 0 && index < depth {
        index
    } else {
        -1
    }
}

#[repr(C)]
#[derive(Default)]
pub struct KeyRoute {
    pub(crate) consumes: bool,
    pub(crate) forwards: bool,
    pub(crate) pops: bool,
}

pub fn key_route(locked: bool, covered: bool, depth: isize) -> KeyRoute {
    KeyRoute {
        consumes: locked,
        forwards: !locked && covered,
        pops: depth > 1,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct PageFrame {
    pub(crate) rect: ControlRect,
    pub(crate) offset: f64,
    keep: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) host: f64,
    pub(crate) inset: f64,
    pub(crate) overflow: f64,
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
    pub(crate) requested: f64,
    pub(crate) reserve: f64,
    pub(crate) bar: f64,
    pub(crate) behind: bool,
    pub(crate) absorbs: bool,
    pub(crate) full: bool,
    pub(crate) resize: bool,
    pub(crate) show: bool,
    pub(crate) swipe: bool,
    pub(crate) update: bool,
    pub(crate) tied: bool,
}

impl Layout {
    pub fn frame(self) -> PageFrame {
        let inset = if self.behind {
            0.
        } else {
            self.inset + if self.absorbs { self.overflow } else { 0. }
        };
        let offset = if self.behind {
            self.inset + self.overflow
        } else if self.absorbs {
            0.
        } else {
            self.overflow
        };
        let split = self.show || self.resize;
        let keep = if split && self.width != self.requested {
            self.requested
        } else {
            0.
        };
        let x = if self.swipe && self.full {
            -self.host
        } else {
            keep
        };
        let reserve = if (split || self.update)
            && (if self.resize { self.width } else { self.host }) != self.requested
        {
            self.reserve
        } else {
            0.
        };
        let y = inset + self.top;
        let rect = if self.tied {
            ControlRect {
                x: 0.,
                y: self.inset + self.bar,
                width: self.width,
                height: self.height - self.inset - self.bar,
            }
        } else {
            ControlRect {
                x: x + self.left,
                y: y + reserve,
                width: (self.width - keep - self.left - self.right).max(0.),
                height: (self.height - y - self.bottom - if self.resize { 0. } else { reserve })
                    .max(0.),
            }
        };
        PageFrame { rect, offset, keep }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Columns {
    pub(crate) leading: f64,
    pub(crate) trailing: f64,
    pub(crate) header_x: f64,
    pub(crate) width: f64,
}

pub fn columns(
    width: f64,
    leading: f64,
    trailing: f64,
    stake: f64,
    rtl: bool,
    own: f64,
    host: f64,
    reserved: bool,
    hosted: bool,
) -> Columns {
    let keep = if width == stake { 0. } else { stake };
    let left = if !rtl || reserved || !hosted {
        leading
    } else {
        (leading - (host - trailing).max(0.)).max(0.)
    };
    let right = if rtl {
        trailing
    } else if reserved {
        own
    } else if hosted {
        0.
    } else {
        trailing
    };
    Columns {
        leading: left,
        trailing: right,
        header_x: leading + if rtl { 0. } else { keep },
        width: (width - keep - leading - trailing).max(0.),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SwipeUpdate {
    distance: f64,
    velocity: f64,
    time: f64,
    finger: f64,
    phase: u8,
    back: bool,
    moved: bool,
    starts: bool,
}

impl SwipeUpdate {
    fn of(tracker: SwipeTracker, time: f64) -> Self {
        Self {
            distance: tracker.distance,
            velocity: tracker.velocity,
            time,
            phase: write_phase(tracker.phase),
            back: tracker.direction == Direction::Back,
            moved: tracker.moved(),
            ..Self::default()
        }
    }

    fn tracker(self) -> SwipeTracker {
        let mut tracker = SwipeTracker::new(if self.back { 1. } else { -1. }, self.time);
        tracker.phase = read_phase(self.phase);
        tracker.velocity = self.velocity;
        tracker.distance = self.distance;
        tracker
    }
}

pub fn advance(
    swipe: SwipeUpdate,
    event: u64,
    x: f64,
    y: f64,
    time: f64,
    inverted: bool,
    rtl: bool,
    width: f64,
    flings: bool,
) -> SwipeUpdate {
    let input = Scroll {
        phase: loom_motion::Phase(event),
        x,
        y,
        time,
    };
    if swipe.phase == 0 {
        let finger = SwipeTracker::finger_delta(x, inverted, rtl);
        return SwipeUpdate {
            finger,
            starts: SwipeTracker::begin(input, inverted, rtl).is_some(),
            ..SwipeUpdate::of(SwipeTracker::new(finger, time), time)
        };
    }
    let next = swipe.tracker().advanced(
        (event != u64::MAX).then_some(input),
        inverted,
        rtl,
        width,
        flings,
    );
    next.map_or_else(SwipeUpdate::default, |tracker| {
        let answer = SwipeUpdate::of(tracker, time);
        if answer.phase <= 2 { answer } else { SwipeUpdate { time: swipe.time, ..answer } }
    })
}

#[cfg(test)]
mod motion_tests;

use loom_motion::pages;

#[repr(C)]
#[derive(Default)]
pub struct Header {
    reserved: f64,
    bottom: f64,
    top: f64,
    overflow: f64,
    returns: bool,
}
pub fn header(reserved: f64, bottom: f64, height: f64, real: f64, returns: bool) -> Header {
    let mut rows = pages::HeaderRows::default();
    rows.add(reserved, bottom);
    let top = rows.add(height, real);
    Header {
        reserved: reserved + height,
        bottom: top + real,
        top,
        overflow: rows.overflow(),
        returns,
    }
}

pub(crate) fn read_phase(phase: u8) -> SwipePhase {
    match phase {
        1 => SwipePhase::Began,
        2 => SwipePhase::Changed,
        3 => SwipePhase::Committed,
        _ => SwipePhase::Cancelled,
    }
}

pub(crate) fn write_phase(phase: SwipePhase) -> u8 {
    match phase {
        SwipePhase::Began => 1,
        SwipePhase::Changed => 2,
        SwipePhase::Committed => 3,
        SwipePhase::Cancelled => 4,
    }
}

#[cfg(test)]
mod swipe_update_tests {
    use super::*;
    use loom_motion::Phase;

    fn event(swipe: SwipeUpdate, phase: Phase, delta: f64, time: f64) -> SwipeUpdate {
        advance(swipe, phase.0, delta, 0., time, true, false, 0., false)
    }

    fn start(delta: f64, time: f64) -> SwipeUpdate {
        event(SwipeUpdate::default(), Phase::BEGAN, delta, time)
    }

    #[test]
    fn the_first_move_starts_at_zero_and_later_moves_accumulate_toward_the_direction() {
        let back = start(4., 0.);
        assert!(back.back);
        assert!(!back.moved);
        let back = event(back, Phase::CHANGED, 4., 0.01);
        assert!(back.moved);
        assert_eq!(back.phase, 2);
        assert_eq!(back.distance, 0.);
        let back = event(event(back, Phase::CHANGED, 30., 0.02), Phase::CHANGED, -10., 0.03);
        assert_eq!(back.distance, 20.);
        let forward = start(-4., 0.);
        assert!(!forward.back);
        let forward = event(event(forward, Phase::CHANGED, -4., 0.01), Phase::CHANGED, -30., 0.02);
        assert_eq!(forward.distance, 30.);
    }

    #[test]
    fn a_fresh_event_reads_the_finger_and_says_whether_it_starts_a_swipe() {
        let fresh = |phase: Phase, x, y, rtl| {
            advance(SwipeUpdate::default(), phase.0, x, y, 3., true, rtl, 0., false)
        };
        assert!(fresh(Phase::BEGAN, 5., 0., false).starts);
        assert!(!fresh(Phase::BEGAN, 5., 1., false).starts);
        assert!(!fresh(Phase::CHANGED, 5., 0., false).starts);
        assert_eq!(fresh(Phase::BEGAN, 5., 1., true).finger, -5.);
        let still = fresh(Phase::BEGAN, 0., 0., false);
        assert!(!still.starts && !still.back && !still.moved);
        assert_eq!((still.phase, still.time), (1, 3.));
    }

    #[test]
    fn gallery_swipes_start_at_zero_and_keep_the_last_velocity_at_release() {
        for (delta, velocity) in [(-40., -1875.), (40., 1875.)] {
            let began = start(delta, 0.);
            assert!(began.starts);
            assert_eq!((began.back, began.distance, began.velocity), (delta > 0., 0., 0.));
            let first = event(began, Phase::CHANGED, delta, 0.02);
            assert_eq!(first.distance, 0.);
            let second = event(first, Phase::CHANGED, delta, 0.04);
            let third = event(second, Phase::CHANGED, delta, 0.06);
            let last = event(third, Phase::CHANGED, delta, 0.08);
            assert!((last.velocity - velocity).abs() < 1e-9);
            let released = advance(last, Phase::ENDED.0, 0., 0., 0.09, true, false, 1000., true);
            assert_eq!((released.phase, released.distance, released.time), (3, 120., 0.08));
            assert_eq!(released.velocity, last.velocity);
        }
    }

    #[test]
    fn a_finished_swipe_keeps_its_travel_and_the_time_of_its_last_move() {
        let moved = event(event(start(5., 0.), Phase::CHANGED, 5., 0.01), Phase::CHANGED, 140., 0.02);
        let ended = advance(moved, Phase::ENDED.0, 0., 0., 0.03, true, false, 400., true);
        assert_eq!((ended.phase, ended.distance, ended.time), (3, 140., 0.02));
        let aborted = advance(ended, u64::MAX, 0., 0., 0., true, false, 0., false);
        assert_eq!((aborted.phase, aborted.distance, aborted.time), (4, 140., 0.02));
        let after = event(aborted, Phase::CHANGED, 60., 0.04);
        assert_eq!((after.phase, after.distance, after.time), (4, 140., 0.02));
    }
}

pub fn navigate(back: bool, phase: u8, previous: u8, answer: bool) -> u8 {
    const MOVING: u8 = 1;
    const COVERED: u8 = 2;
    const CLAIMED: u8 = 3;
    const ANNOUNCE: u8 = 4;
    const AVAILABLE: u8 = 5;
    const BEGIN: u8 = 6;
    const TRACK: u8 = 7;
    const UNLOCK: u8 = 8;
    const RETURN: u8 = 9;
    const OPEN: u8 = 10;
    const ABORT: u8 = 11;
    const SETTLE: u8 = 12;
    use SwipePhase::*;
    if !back {
        return 0;
    }
    match (read_phase(phase), previous, answer) {
        (Began, 0, _) => MOVING,
        (_, 0, _) => ANNOUNCE,
        (Began, MOVING, false) => COVERED,
        (Began, COVERED, false) => CLAIMED,
        (Began, CLAIMED, false) => ANNOUNCE,
        (Began, ANNOUNCE, _) => AVAILABLE,
        (Began, AVAILABLE, true) => BEGIN,
        (Changed, ANNOUNCE, _) => TRACK,
        (Committed, ANNOUNCE, _) => UNLOCK,
        (Committed, UNLOCK, _) => COVERED,
        (Committed, COVERED, false) => RETURN,
        (Committed, COVERED | RETURN, _) => OPEN,
        (Committed, OPEN, true) => ABORT,
        (Cancelled, ANNOUNCE, _) => SETTLE,
        _ => 0,
    }
}

#[test]
fn swipe_queries_observe_the_stage_after_callbacks() {
    let steps = |phase, positive: &[u8]| {
        let mut seen = vec![];
        let mut step = 0;
        loop {
            step = navigate(true, phase, step, positive.contains(&step));
            if step == 0 {
                break;
            }
            seen.push(step);
            assert!(seen.len() < 8);
        }
        seen
    };
    assert_eq!(navigate(false, 1, 0, false), 0);
    assert_eq!(steps(1, &[1]), [1]);
    assert_eq!(steps(1, &[3]), [1, 2, 3]);
    assert_eq!(steps(1, &[5]), [1, 2, 3, 4, 5, 6]);
    assert_eq!(steps(2, &[]), [4, 7]);
    assert_eq!(steps(3, &[2, 10]), [4, 8, 2, 10, 11]);
    assert_eq!(steps(3, &[]), [4, 8, 2, 9, 10]);
    assert_eq!(steps(4, &[]), [4, 12]);
}

#[test]
fn a_locked_route_consumes_and_an_index_below_the_depth_is_a_screen() {
    let locked = key_route(true, true, 2);
    assert!(locked.consumes);
    assert!(!locked.forwards);
    assert_eq!(target(false, false, 1, true, 3, false, false), 1);
}
