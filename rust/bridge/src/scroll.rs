use crate::{LoomBridgeAnswer, REFUSED_ANSWER, find, keep, with};
pub use loom_runtime::controls::native_scroll::{EditorScroll, EditorViewport};
use loom_runtime::controls::{
    paging::{self, Paging},
    Point,
    reveal::Item,
    scroll::Scroller,
    swipe_wheel::EventPhase,
};
use std::sync::{Arc, Mutex};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScrollBar {
    start: f64,
    track: f64,
    visible: f64,
    content: f64,
}

#[cfg(test)]
pub(super) fn test_bar(start: f64, track: f64, visible: f64, content: f64) -> ScrollBar {
    ScrollBar {
        start,
        track,
        visible,
        content,
    }
}

impl From<ScrollBar> for Scroller {
    fn from(b: ScrollBar) -> Self {
        Self {
            start: b.start,
            track: b.track,
            visible: b.visible,
            content: b.content,
        }
    }
}

use loom_motion::NavigationPlan;
use loom_runtime::{
    layout::request::{self, Anchor},
    model::Frame,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ControlRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<Frame> for ControlRect {
    fn from(r: Frame) -> Self {
        Self { x: r.x, y: r.y, width: r.width, height: r.height }
    }
}

impl From<ControlRect> for Frame {
    fn from(r: ControlRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_and_mirrored_scroll_are_relative_to_the_viewport() {
        use loom_runtime::layout::{box_model::Size, request::Seen, tree::Point};
        let view = Seen {
            viewport: Frame { x: 10., y: 20., width: 200., height: 300. },
            size: Size { width: 200., height: 300. },
            offset: Point { x: 10., y: 120. },
            insets: [0., 0.],
        };
        let row = Frame { x: 70., y: 270., width: 30., height: 40. };
        assert_eq!(request::row_offset(row, view, 8.), None);
        assert_eq!(request::row_offset(row, Seen { insets: [5., 20.], ..view }, 8.), Some(357.));
        let strip = Seen { offset: Point { x: 200., y: 20. }, ..view };
        assert_eq!(request::element_offset(row, strip, true, true, Anchor::Start, 5.), Some(85.));
        assert_eq!(request::element_offset(row, strip, true, false, Anchor::Start, 5.), Some(265.));
    }
}

#[cfg(test)]
#[repr(C)]
#[derive(Default)]
pub struct Pin {
    edge: bool,
    populated: bool,
}

#[cfg(test)]
pub fn pin(
    held: bool,
    bottom: bool,
    sticky: bool,
    rtl: bool,
    value: f64,
    limit: f64,
    height: f64,
    lead: f64,
    top: f64,
    end: f64,
    padding: f64,
) -> Pin {
    let edge = !held
        && if bottom {
            sticky
        } else if rtl {
            value >= limit - 0.5
        } else {
            value <= 0.5
        };
    Pin {
        edge,
        populated: height - lead > top + end + padding + 0.5,
    }
}

#[cfg(test)]
pub fn pin_target(
    value: f64,
    before: f64,
    after: f64,
    elastic: bool,
    rtl: bool,
    old: f64,
    new: f64,
) -> f64 {
    let next = value + if rtl { old - new } else { new - old };
    if elastic && (value < 0. || value > before + 0.5) {
        next
    } else {
        loom_motion::clamped(next, after)
    }
}

#[cfg(test)]
mod wheel_route_tests {
    use super::*;
    #[test]
    fn row_pins_follow_the_visible_edge_and_keep_overscroll() {
        assert!(pin(false, false, false, true, 199.5, 200., 40., 0., 0., 0., 0.).edge);
        assert_eq!(pin_target(199., 200., 200., false, true, 10., 1.), 200.);
        assert_eq!(pin_target(-8., 200., 200., true, false, 10., 1.), -17.);
        let mut flight =
            loom_motion::Flight::new(100., 199., 100., true, NavigationPlan::spring(1.), 0.);
        flight.follow(93., 202., None, 0.);
        assert_eq!(flight.to, 202.);
        flight.follow(93., 202., Some(41.), 0.);
        assert_eq!(flight.to, 41.);
    }
}

#[cfg(test)]
use loom_runtime::layout::page::PageLayout;

#[cfg(test)]
pub fn pin_survivor(positions: &[f64], grid: bool) -> isize {
    let mut valid = positions
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, y)| !y.is_nan());
    let choice = if grid || positions.len() == 1 {
        valid.next()
    } else {
        PageLayout::stable_row(&valid.collect::<Vec<_>>(), &mut Vec::new())
    };
    choice.map_or(-1, |(index, _)| index as isize)
}

pub(crate) fn crossed(times: &[f64], offsets: &[f64], origin: f64, kinks: &[f64]) -> Option<Vec<(f64, f64)>> {
    let count = times.len().min(offsets.len());
    if count > 1_048_576 || kinks.len() > 1_048_576 {
        return None;
    }
    let mut sorted = kinks
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .collect::<Vec<_>>();
    sorted.sort_by(f64::total_cmp);
    let mut samples = Vec::with_capacity(count);
    for i in 0..count {
        let track = origin + offsets[i];
        if i > 0 && !sorted.is_empty() {
            let prev = origin + offsets[i - 1];
            let low = sorted.partition_point(|&v| v <= prev.min(track));
            let high = sorted.partition_point(|&v| v < prev.max(track));
            if high > low {
                if high - low + samples.len() > 1_048_576 {
                    return None;
                }
                for at in low..high {
                    let kink = sorted[if prev < track {
                        at
                    } else {
                        low + (high - 1 - at)
                    }];
                    let p = (kink - prev) / (track - prev);
                    samples.push((
                        times[i - 1] + (times[i] - times[i - 1]) * p,
                        prev + (track - prev) * p,
                    ));
                }
            }
        }
        samples.push((times[i], track));
    }
    Some(samples)
}
#[cfg(test)]
mod anchor_tests {
    use super::*;
    #[test]
    fn offset_crossings_follow_backwards_and_forwards_in_order() {
        let (times, offsets): (Vec<_>, Vec<_>) = crossed(&[1., 2., 3.], &[10., 0., 10.], 5., &[7., 13., 7., 5., 15.]).unwrap().into_iter().unzip();
        assert_eq!(offsets, [15., 13., 7., 7., 5., 7., 7., 13., 15.]);
        assert_eq!(times, [1., 1.2, 1.8, 1.8, 2., 2.2, 2.2, 2.8, 3.]);
        assert_eq!(crossed(&[0., 1., 2.], &[-50., 50., 150.], 0., &[0., 100.]).unwrap(), [(0., -50.), (0.5, 0.), (1., 50.), (1.5, 100.), (2., 150.)]);
        assert_eq!(crossed(&[0., 1.], &[0., 10.], 90., &[100.]).unwrap(), [(0., 90.), (1., 100.)]);
        assert_eq!(crossed(&[0., 1., 2.], &[0., 10., 20.], 0., &[]).unwrap(), [(0., 0.), (1., 10.), (2., 20.)]);
    }
    #[test]
    fn order_preserves_the_earliest_surviving_anchor() {
        assert_eq!(pin_survivor(&[50., f64::NAN, 5., 8., 8.], false), 2);
        assert_eq!(pin_survivor(&[50., f64::NAN, 5., 8., 8.], true), 0);
        assert_eq!(pin_survivor(&[f64::NAN], false), -1);
    }
}

#[cfg(test)]
#[derive(Default, Copy, Clone)]
pub struct Slide {
    pub distance: f64,
    pub action: u8,
}
#[cfg(test)]
impl Slide {
    pub fn step(
        distance: f64,
        missing: bool,
        moved: bool,
        vertical: bool,
        bounce: f64,
        scale: f64,
    ) -> Self {
        let invalid = Self {
            action: 2,
            ..Self::default()
        };
        if missing || !distance.is_finite() {
            return invalid;
        }
        if distance.abs() <= 0.01 {
            return Self::default();
        }
        if moved || !vertical {
            return invalid;
        }
        let distance = if bounce == 0. {
            distance
        } else {
            align_bounce(distance, scale)
        };
        Self {
            distance,
            action: 1,
        }
    }
}
#[cfg(test)]
pub fn align_bounce(distance: f64, scale: f64) -> f64 {
    if scale > 0. && scale.is_finite() {
        (distance * scale).round() / scale
    } else {
        distance
    }
}
#[cfg(test)]
mod slide_tests {
    use super::*;
    #[test]
    fn the_page_only_slides_one_vertical_scroller() {
        assert_eq!(Slide::step(0.01, false, true, false, 0., 2.).action, 0);
        assert_eq!(Slide::step(0., true, false, true, 0., 2.).action, 2);
        assert_eq!(Slide::step(1., false, true, true, 0., 2.).action, 2);
        assert_eq!(Slide::step(1., false, false, false, 0., 2.).action, 2);
        let step = Slide::step(-1.25, false, false, true, -0.1, 2.);
        assert_eq!((step.action, step.distance), (1, -1.5));
    }
}

#[cfg(test)]
#[repr(C)]
#[derive(Default)]
pub struct LiveFlight {
    value: f64,
    pub(crate) remaining: f64,
    active: bool,
}
#[cfg(test)]
pub fn displayed(old: f64, residual: f64, start: f64, duration: f64, now: f64) -> LiveFlight {
    let remaining = NavigationPlan::remaining(Some(start + duration), now, 0.);
    let active = remaining > 0. && residual.is_finite();
    LiveFlight {
        value: if active { old - residual } else { old },
        remaining: remaining.max(0.),
        active,
    }
}
#[cfg(test)]
mod navigation_live {
    use super::*;
    #[test]
    fn the_next_jump_begins_at_the_visible_position() {
        let jump_displacement =
            |old, presented, target, viewport, limit, replacing, settled, scale| {
                let order = loom_runtime::layout::navigation::Order {
                    old,
                    presented,
                    target,
                    viewport,
                    limit,
                    ..Default::default()
                };
                order.displacement(replacing, settled, scale).0
            };
        let p = displayed(300., 25., 9., 2., 10.);
        assert!(p.active && p.value == 275. && p.remaining == 1.);
        assert_eq!(
            jump_displacement(300., p.value, 325., 200., 1200., true, 325., 2.),
            50.
        );
        assert_eq!(
            jump_displacement(300., p.value, 1125., 200., 1200., true, 1125., 2.),
            200.
        );
        assert_eq!(jump_displacement(300., 300., 700., 200., 700., false, 700., 2.), 400.);
        assert_eq!(jump_displacement(700., 700., 300., 200., 700., false, 300., 2.), -400.);
        let expired = displayed(300., 25., 9., 2., 11.);
        assert!(!expired.active && expired.value == 300. && expired.remaining == 0.);
    }
}

pub fn request(
    id: &str,
    kind: u8,
    anchor: &str,
    number: f64,
    animated: bool,
    duration: f64,
) -> Option<request::ScrollRequest> {
    use request::Aim;
    let value = if number.is_finite() { number } else { 0. };
    let aim = match kind {
        0 => Aim::Anchor(Anchor::named(anchor), value),
        1 => Aim::Reveal(value),
        2 if number.is_finite() => Aim::Offset(number),
        3 if number.is_finite() => Aim::By(number),
        4 => Aim::Centered(if value > 0. { value } else { 1. }),
        5 | 6 => Aim::Minimal {
            top: kind == 5,
            previous: value,
        },
        _ => return None,
    };
    let request = request::ScrollRequest { id: id.to_owned(), aim, animated, duration: None };
    Some(request.lasting(Some(duration)))
}
#[cfg(test)]
mod action_tests {
    use super::*;
    #[test]
    fn direct_actions_keep_the_same_defaults_as_document_effects() {
        let aim = |kind, value| request("entry", kind, "end", value, true, f64::NAN).map(|r| r.aim);
        assert_eq!(
            aim(0, f64::NAN),
            Some(request::Aim::Anchor(Anchor::End, 0.))
        );
        assert_eq!(aim(1, 10.), Some(request::Aim::Reveal(10.)));
        assert_eq!(aim(2, 25.), Some(request::Aim::Offset(25.)));
        for (seconds, animated, duration) in [
            (f64::NAN, true, None),
            (0.07, true, Some(0.07)),
            (60., true, Some(10.)),
            (0., false, Some(0.)),
        ] {
            let asked = request("entry", 2, "", 25., true, seconds).unwrap();
            assert_eq!((asked.animated, asked.duration), (animated, duration));
        }
        assert_eq!(aim(3, -5.), Some(request::Aim::By(-5.)));
        assert_eq!(aim(3, f64::INFINITY), None);
        assert_eq!(aim(4, 2.), Some(request::Aim::Centered(2.)));
        assert_eq!(
            aim(5, 12.),
            Some(request::Aim::Minimal {
                top: true,
                previous: 12.
            })
        );
        assert_eq!(
            aim(6, 5.),
            Some(request::Aim::Minimal {
                top: false,
                previous: 5.
            })
        );
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct PathFrame {
    time: f64,
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct PathRun {
    count: usize,
    scales: bool,
    fades: bool,
}

pub fn path_run(
    stops: &[f64],
    base: f64,
    times: &[f64],
    offsets: &[f64],
    origin: f64,
    out: &mut [PathFrame],
) -> Option<PathRun> {
    if times.len() != offsets.len() || times.len() < 2 {
        return None;
    }
    let path = loom_runtime::display::ScrollPath::from_samples(base, stops)?;
    let crossings: (Vec<f64>, Vec<f64>);
    let (times, offsets) = if origin == 0. && offsets.iter().all(|offset| *offset == offsets[0]) {
        (times, offsets)
    } else {
        let turns: Vec<f64> = stops.iter().step_by(5).copied().collect();
        crossings = crossed(times, offsets, origin, &turns)?.into_iter().unzip();
        (&crossings.0[..], &crossings.1[..])
    };
    if out.len() < times.len() {
        return None;
    }
    let mut count = 0;
    let (moves, scales, fades) = path.ride(offsets, |index, [x, y, scale, opacity]| {
        out[count] = PathFrame {
            time: times[index],
            x,
            y,
            scale,
            opacity,
        };
        count += 1;
    });
    Some(PathRun {
        count: if moves { count } else { 0 },
        scales,
        fades,
    })
}

#[test]
fn path_tracks_keep_plateau_edges_and_rebase_the_scale() {
    let stops = [0., 0., 1., 2., 1., 10., 20., 3., 3., 0.];
    let mut frames = [PathFrame::default(); 6];
    let times = [0., 1., 2., 3., 4., 5.];
    let path = path_run(&stops, 0., &times, &[0., 0., 0., 5., 10., 10.], 0., &mut frames).unwrap();
    assert!(path.fades && path.scales);
    assert_eq!(path.count, 5);
    assert_eq!(frames[1].time, 2.);
    assert_eq!(
        (frames[2].x, frames[2].y, frames[2].scale, frames[2].opacity),
        (10., 1., 1.25, 0.5)
    );
    assert_eq!(
        path_run(&stops, 0., &times, &[0.; 6], 0., &mut frames)
            .unwrap()
            .count,
        0
    );
    assert!(path_run(&stops[..9], 0., &times, &[5.; 6], 0., &mut frames).is_none());
    assert!(path_run(&[0.; 10], 0., &times, &[5.; 6], 0., &mut frames).is_none());
}

#[test]
fn a_scroll_path_keeps_only_the_edges_of_its_final_rest() {
    let stops = [0., 0., 0., 1., 1., 2., 0., 2., 1., 1.];
    let times = [0., 1., 2., 3., 4., 5.];
    let mut frames = [PathFrame::default(); 6];
    let run = path_run(&stops, 0., &times, &times, 0., &mut frames).unwrap();
    let shown: Vec<_> = frames[..run.count].iter().map(|frame| (frame.time, frame.y)).collect();
    assert_eq!(shown, [(0., 0.), (1., 1.), (2., 2.), (5., 2.)]);
}

#[test]
fn a_scroll_path_clamps_its_stops_relative_to_its_drawn_offset() {
    let stops = [0., 0., 20., 1., 1., 10., 0., 10., 1., 1.];
    let mut frames = [PathFrame::default(); 2];
    for (offset, y) in [(-5., 5.), (0., 5.), (4., 1.), (10., -5.), (50., -5.)] {
        let run = path_run(&stops, 5., &[0., 1.], &[offset; 2], 0., &mut frames).unwrap();
        assert_eq!(run.count, 2);
        assert_eq!(frames.map(|frame| frame.y), [y; 2]);
    }
    assert_eq!(path_run(&stops, 5., &[0., 1.], &[0.; 2], 5., &mut frames).unwrap().count, 0);
}

#[test]
fn a_path_turns_where_the_offset_crosses_a_stop_between_two_frames() {
    let stops = [0., 0., 0., 1., 1., 10., 0., 20., 1., 1.];
    let mut frames = [PathFrame::default(); 4];
    let path = path_run(&stops, 0., &[0., 1.], &[-10., 10.], 5., &mut frames).unwrap();
    let shown = |count: usize, frames: &[PathFrame]| frames[..count].iter().map(|frame| (frame.time, frame.y)).collect::<Vec<_>>();
    assert_eq!(shown(path.count, &frames), [(0., 0.), (0.25, 0.), (0.75, 20.), (1., 20.)]);
    let path = path_run(&stops, 0., &[0., 1.], &[10., -10.], 5., &mut frames).unwrap();
    assert_eq!(shown(path.count, &frames), [(0., 20.), (0.25, 20.), (0.75, 0.), (1., 0.)]);
    assert!(path_run(&stops, 0., &[0., 1.], &[-10., 10.], 5., &mut frames[..3]).is_none());
    assert_eq!(path_run(&stops, 0., &[0., 1.], &[5., 5.], 0., &mut frames[..2]).unwrap().count, 2);
}

fn motion_open<M: Send + Clone + Default + 'static>(id: u64) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let next = if id == 0 {
                M::default()
            } else {
                find::<Mutex<M>>(id)?.lock().ok()?.clone()
            };
            Some(Mutex::new(next))
        },
    )
}

fn motion_apply<M: Send + 'static, T>(id: u64, apply: impl FnOnce(&mut M) -> T) -> Option<T> {
    let object = find::<Mutex<M>>(id)?;
    let mut motion = object.lock().ok()?;
    Some(apply(&mut motion))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PagingFrame {
    pub selected: i64,
    count: i64,
    offset: f64,
    width: f64,
    disabled: bool,
    rtl: bool,
    sections: bool,
    has_velocity: bool,
    velocity: f64,
}

impl PagingFrame {
    fn logical(self, x: f64) -> f64 {
        if self.rtl { -x } else { x }
    }

    fn release(self, state: &mut Paging, speed: f64) -> i64 {
        if self.sections {
            state.selected_at_start = None;
            return paging::target(self.selected, self.offset, self.width, speed);
        }
        state.release_target(
            self.selected,
            self.count,
            self.disabled,
            self.offset,
            self.width,
            speed,
        )
    }
}

#[cfg(test)]
#[repr(C)]
pub struct PagingTravel {
    offset: f64,
    neighbor: i64,
}

#[repr(C)]
#[derive(Default)]
pub struct PagingStep {
    state: LoomBridgeAnswer,
    delta: f64,
    target: i64,
    kind: u8,
    consumed: bool,
    active: bool,
}

pub fn paging_handle(
    id: u64,
    copy: bool,
    phase: u64,
    momentum: u64,
    dx: f64,
    dy: f64,
    time: f64,
    inverted: bool,
    answer: u8,
    frame: PagingFrame,
) -> PagingStep {
    use paging::Step;
    if frame.has_velocity {
        return PagingStep {
            target: paging::target(frame.selected, frame.offset, frame.width, frame.logical(frame.velocity)),
            ..Default::default()
        };
    }
    let (state, handle_id) = if id == 0 || copy {
        let opened = motion_open::<Paging>(id);
        if opened.id == 0 {
            return PagingStep::default();
        }
        (opened, opened.id)
    } else {
        (LoomBridgeAnswer::default(), id)
    };
    motion_apply(handle_id, |paging: &mut Paging| {
        let (consumed, step) = paging.handle(
            EventPhase(phase),
            EventPhase(momentum),
            Point { x: dx, y: dy },
            time,
            inverted,
            |x| {
                if answer != 0 {
                    return Some(answer == 1);
                }
                if frame.sections && !paging::neighbor(frame.selected, frame.logical(x))
                    .is_some_and(|n| (0..frame.count).contains(&n))
                {
                    return Some(false);
                }
                None
            },
        );
        let mut target = frame.selected;
        let travel = |x| if frame.sections { frame.logical(x) } else { x };
        let (kind, delta) = match step {
            Step::None => (0, 0.),
            Step::Begin(x) => {
                paging.selected_at_start = Some(frame.selected);
                (1, travel(x))
            }
            Step::Track(x) => (2, travel(x)),
            Step::Cancel => {
                paging.selected_at_start = None;
                (3, 0.)
            }
            Step::Release(x) => {
                target = frame.release(paging, frame.logical(x));
                (4, x)
            }
            Step::Offer(x) => (5, travel(x)),
        };
        PagingStep {
            state,
            delta,
            target,
            kind,
            consumed,
            active: paging.is_paging(),
        }
    })
    .unwrap_or_else(|| {
        if state.id != 0 {
            crate::free(state.id);
        }
        PagingStep::default()
    })
}

#[cfg(test)]
pub fn paging_offset(
    current: f64,
    delta: f64,
    selected: i64,
    count: i64,
    width: f64,
) -> PagingTravel {
    let offset = paging::offset(current, delta, selected, count, width);
    let neighbor = paging::neighbor(selected, offset)
        .filter(|n| (0..count).contains(n))
        .unwrap_or(-1);
    PagingTravel { offset, neighbor }
}

#[test]
fn a_horizontal_paging_offer_waits_for_the_host_before_tracking() {
    let frame = PagingFrame::default();
    let began = paging_handle(0, false, EventPhase::BEGAN.0, 0, 0., 0., 1., false, 0, frame);
    let id = began.state.id;
    assert_ne!(id, 0);
    assert!(!motion_apply(id, |state: &mut Paging| state.is_paging()).unwrap());
    assert_eq!((began.consumed, began.kind), (false, 0));

    let first_move = |answer| {
        paging_handle(
            id,
            false,
            EventPhase::CHANGED.0,
            0,
            -20.,
            2.,
            1.02,
            false,
            answer,
            frame,
        )
    };
    let offer = first_move(0);
    assert_eq!(offer.state.id, 0);
    assert_eq!((offer.consumed, offer.kind, offer.delta), (false, 5, 20.));
    assert!(!offer.active);
    let begin = first_move(if offer.delta > 0. { 1 } else { 2 });
    assert_eq!((begin.consumed, begin.kind, begin.delta), (true, 1, 20.));
    assert!(begin.active);

    let track = paging_handle(
        id,
        false,
        EventPhase::CHANGED.0,
        0,
        -10.,
        0.,
        1.04,
        false,
        0,
        frame,
    );
    assert_eq!((track.consumed, track.kind, track.delta), (true, 2, 10.));
    let release = paging_handle(id, false, EventPhase::ENDED.0, 0, 0., 0., 1.06, false, 0, frame);
    assert_eq!((release.consumed, release.kind), (false, 4));
    assert!((release.delta - 750.).abs() < 1e-6);
    assert!(!release.active);

    for (momentum, time, consumed) in [
        (EventPhase::CHANGED, 1.08, true),
        (EventPhase::ENDED, 1.1, true),
        (EventPhase::CHANGED, 1.12, false),
    ] {
        let step = paging_handle(id, false, 0, momentum.0, 0., 0., time, false, 0, frame);
        assert_eq!((step.consumed, step.kind), (consumed, 0));
    }
    assert!(crate::free(id));
}

#[test]
fn a_vertical_gesture_passes_and_an_inverted_horizontal_gesture_can_cancel() {
    let frame = PagingFrame::default();
    let vertical = paging_handle(0, false, EventPhase::BEGAN.0, 0, 2., 15., 2., true, 0, frame);
    let id = vertical.state.id;
    assert_ne!(id, 0);
    assert_eq!((vertical.consumed, vertical.kind), (false, 0));
    assert!(!vertical.active);
    let ignored = paging_handle(id, false, EventPhase::CHANGED.0, 0, 30., 0., 2.02, true, 0, frame);
    assert_eq!((ignored.consumed, ignored.kind), (false, 0));

    let first_move =
        |answer| paging_handle(id, false, EventPhase::BEGAN.0, 0, 15., 1., 3., true, answer, frame);
    let offer = first_move(0);
    assert_eq!((offer.consumed, offer.kind, offer.delta), (false, 5, 15.));
    let begin = first_move(1);
    assert_eq!((begin.consumed, begin.kind, begin.delta), (true, 1, 15.));
    let cancel = paging_handle(id, false, EventPhase::CANCELLED.0, 0, 0., 0., 3.05, true, 0, frame);
    assert_eq!((cancel.consumed, cancel.kind), (true, 3));
    assert!(!cancel.active);
    assert!(crate::free(id));
}

#[test]
fn copied_paging_gestures_can_accept_the_same_move_independently() {
    let frame = PagingFrame::default();
    let began = paging_handle(0, false, EventPhase::BEGAN.0, 0, 0., 0., 1., true, 0, frame);
    let first = began.state.id;
    assert_ne!(first, 0);
    assert_eq!(began.kind, 0);
    let movement = |id, copy, x, answer| {
        paging_handle(id, copy, EventPhase::CHANGED.0, 0, x, 0., 1., true, answer, frame)
    };
    let begin = movement(first, true, 12., 1);
    let copied = begin.state.id;
    assert!(copied != 0 && copied != first);
    assert_eq!((begin.kind, begin.delta, begin.active), (1, 12., true));
    let declined = movement(first, false, 12., 2);
    assert_eq!(declined.state.id, 0);
    assert_eq!((declined.kind, declined.active), (0, false));
    let track = movement(copied, false, 3., 2);
    assert_eq!((track.kind, track.delta, track.active), (2, 3., true));
    assert!(crate::free(first));
    assert!(crate::free(copied));
}

#[test]
fn paging_horizontal_release_swallows_momentum_until_it_ends() {
    let frame = PagingFrame::default();
    let offer = paging_handle(0, false, EventPhase::BEGAN.0, 0, -12., 2., 1., false, 0, frame);
    let id = offer.state.id;
    assert_eq!((offer.kind, offer.delta), (5, 12.));
    let began = paging_handle(id, false, EventPhase::BEGAN.0, 0, -12., 2., 1., false, 1, frame);
    assert_eq!((began.kind, began.delta, began.consumed, began.active), (1, 12., true, true));
    let track = paging_handle(id, false, EventPhase::CHANGED.0, 0, -8., 0., 1.05, false, 0, frame);
    assert_eq!((track.kind, track.delta), (2, 8.));
    let release = paging_handle(id, false, EventPhase::ENDED.0, 0, 0., 0., 1.08, false, 0, frame);
    assert_eq!(release.kind, 4);
    assert!((release.delta - 250.).abs() <= 0.001);
    for (phase, dx, consumed) in [(EventPhase::CHANGED, -5., true), (EventPhase::ENDED, 0., true), (EventPhase::CHANGED, -5., false)] {
        assert_eq!(paging_handle(id, false, 0, phase.0, dx, 0., 0., false, 0, frame).consumed, consumed);
    }
    assert!(crate::free(id));
}

#[test]
fn paging_vertical_start_stays_with_scroll_and_inverted_input_flips_delta() {
    let frame = PagingFrame::default();
    let vertical = paging_handle(0, false, EventPhase::BEGAN.0, 0, 1., 9., 0., false, 0, frame);
    let id = vertical.state.id;
    assert!(!vertical.consumed);
    let changed = paging_handle(id, false, EventPhase::CHANGED.0, 0, 90., 0., 0., false, 0, frame);
    assert!(!changed.consumed && !changed.active);
    assert!(crate::free(id));

    let offer = paging_handle(0, false, EventPhase::BEGAN.0, 0, 12., 0., 0., true, 0, frame);
    let id = offer.state.id;
    assert_eq!((offer.kind, offer.delta), (5, 12.));
    let began = paging_handle(id, false, EventPhase::BEGAN.0, 0, 12., 0., 0., true, 1, frame);
    assert_eq!((began.kind, began.delta), (1, 12.));
    assert!(crate::free(id));
}

#[test]
fn paging_sections_skip_the_outer_edge_and_keep_physical_release_speed() {
    for rtl in [false, true] {
        let mut frame = PagingFrame {
            sections: true,
            count: 2,
            width: 200.,
            rtl,
            ..Default::default()
        };
        let dx = if rtl { 10. } else { -10. };
        let edge = paging_handle(0, false, EventPhase::BEGAN.0, 0, -dx, 0., 1., true, 0, frame);
        let id = edge.state.id;
        assert_ne!(id, 0);
        assert_eq!((edge.kind, edge.consumed), (0, false));
        let offer = paging_handle(id, false, EventPhase::BEGAN.0, 0, dx, 0., 2., true, 0, frame);
        assert_eq!((offer.kind, offer.delta), (5, -10.));
        let start = paging_handle(id, false, EventPhase::BEGAN.0, 0, dx, 0., 2., true, 1, frame);
        assert_eq!((start.kind, start.delta), (1, -10.));
        let drag = paging_handle(id, false, EventPhase::CHANGED.0, 0, dx, 0., 2.01, true, 0, frame);
        assert_eq!((drag.kind, drag.delta), (2, -10.));
        frame.offset = -20.;
        let end = paging_handle(id, false, EventPhase::ENDED.0, 0, 0., 0., 2.05, true, 0, frame);
        assert_eq!((end.kind, end.target, end.active), (4, 1, false));
        assert!((end.delta - dx * 40.).abs() < 1e-8);
        assert!(crate::free(id));
    }
}

#[test]
fn paging_section_projection_checks_strict_thresholds_without_opening_a_gesture() {
    for (offset, velocity, target) in [
        (10., 300., 0),
        (-70., -180., 1),
        (-71., -180., 2),
        (-71., 181., 1),
        (0., 300., 1),
    ] {
        let frame = PagingFrame {
            selected: 1,
            count: 3,
            offset,
            width: 200.,
            sections: true,
            has_velocity: true,
            velocity,
            ..Default::default()
        };
        let result = paging_handle(0, false, 0, 0, 0., 0., 0., false, 0, frame);
        assert_eq!((result.target, result.state.id), (target, 0));
    }
}

#[test]
fn paging_release_checks_the_selection_and_the_remaining_pages() {
    let release = |start, count, disabled| {
        let mut motion = Paging::default();
        if start >= 0 {
            assert_eq!(motion.record_offset(1., start, 0., -80.), start + 1);
        }
        let frame = PagingFrame {
            selected: 1,
            count,
            disabled,
            offset: -80.,
            width: 200.,
            rtl: false,
            ..Default::default()
        };
        let speed = motion.velocity(2.);
        let target = frame.release(&mut motion, speed);
        assert_eq!(frame.release(&mut motion, speed), 1);
        target
    };
    assert_eq!(release(1, 3, false), 2);
    assert_eq!(release(0, 3, false), 1);
    assert_eq!(release(-1, 3, false), 1);
    assert_eq!(release(1, 2, false), 1);
    assert_eq!(release(1, 3, true), 1);
}

#[test]
fn paging_travel_returns_the_neighbor_of_the_clamped_offset() {
    for (delta, offset, neighbor) in [
        (10., 10., 0),
        (-10., -10., 2),
        (0., 0., -1),
        (-250., -200., 2),
    ] {
        let travel = paging_offset(0., delta, 1, 3, 200.);
        assert_eq!((travel.offset, travel.neighbor), (offset, neighbor));
    }
    assert_eq!(paging_offset(0., 10., 0, 3, 200.).neighbor, -1);
    assert_eq!(paging_offset(0., -10., 2, 3, 200.).neighbor, -1);
}

#[test]
fn paging_release_uses_the_original_selection_and_the_direction_of_the_page() {
    for (selected, rtl, expected) in [(1, false, 0), (1, true, 2), (2, false, 2)] {
        let mut frame = PagingFrame {
            selected: 1,
            count: 3,
            width: 200.,
            rtl,
            ..Default::default()
        };
        let start = paging_handle(0, false, EventPhase::BEGAN.0, 0, -10., 0., 1., false, 1, frame);
        let id = start.state.id;
        assert_ne!(id, 0);
        assert!(start.active && start.consumed);
        frame.offset = if rtl { -10. } else { 10. };
        frame.selected = selected;
        let end = paging_handle(id, false, EventPhase::ENDED.0, 0, 0., 0., 1.02, false, 0, frame);
        assert_eq!((end.kind, end.active, end.target), (4, false, expected));
        assert!(crate::free(id));
    }
}

#[test]
fn paging_record_samples_logical_offsets_and_keeps_the_first_selection() {
    for (selected, expected) in [(1, 2), (0, 0)] {
        let mut motion = Paging::default();
        assert_eq!(motion.record_offset(1., 1, 0., -8.), 2);
        assert_eq!(motion.record_offset(1.01, selected, -8., -12.), selected + 1);
        let frame = PagingFrame {
            selected,
            count: 3,
            offset: -12.,
            width: 200.,
            disabled: false,
            rtl: true,
            ..Default::default()
        };
        let speed = motion.velocity(1.04);
        assert_eq!(frame.release(&mut motion, speed), expected);
    }
}

#[cfg(test)]
mod pin_tests {
    use super::*;

    #[test]
    fn a_scroll_at_its_edge_keeps_the_edge() {
        for (offset, edge) in [(0., true), (0.5, true), (0.6, false), (-3., true), (40., false)] {
            assert_eq!(pin(false, false, false, false, offset, 211., 311., 0., 0., 0., 0.).edge, edge, "{offset}");
            assert!(!pin(true, false, false, false, offset, 211., 311., 0., 0., 0., 0.).edge);
        }
    }

    #[test]
    fn a_chat_stays_at_the_bottom_only_with_content() {
        let chat = pin(false, true, true, false, 60., 211., 311., 0., 0., 0., 0.);
        assert!(chat.edge);
        assert!(chat.populated);
        assert!(!pin(true, true, true, false, 85., 211., 311., 0., 0., 0., 0.).edge);
        assert!(!pin(false, true, false, false, 85., 211., 311., 0., 0., 0., 0.).edge);
        let end = 311. - 100. - 0. - 0.5;
        let empty = pin(false, true, true, false, 85., 211., 311., 0., 100., end, 0.);
        assert!(!empty.populated);
        assert!(empty.edge);
        assert!(pin(false, true, true, false, 85., 211., 311., 0., 100., end - 0.1, 0.).populated);
        assert!(!pin(false, true, true, false, 85., 211., 311., 0.2, 100., end - 0.1, 0.).populated);
    }

    #[test]
    fn the_earliest_longest_run_survives_missing_rows_and_tied_positions() {
        let choices = [None, Some(0), Some(1), Some(2)];
        for length in 0..=7usize {
            for pattern in 0..1usize << (length * 2) {
                let values: Vec<Option<i32>> = (0..length).map(|at| choices[(pattern >> (at * 2)) & 3]).collect();
                let positions: Vec<f64> = values
                    .iter()
                    .map(|value| value.map_or(f64::NAN, |value| value as f64 * 0.5 - 1.))
                    .collect();
                let mut lengths = vec![0; length];
                for i in (0..length).rev() {
                    let Some(start) = values[i] else { continue };
                    lengths[i] = 1;
                    for j in i + 1..length {
                        if values[j].is_some_and(|next| start <= next) {
                            lengths[i] = lengths[i].max(lengths[j] + 1);
                        }
                    }
                }
                let best = lengths.iter().copied().max().filter(|&best| best > 0);
                let expected = best.map_or(-1, |best| lengths.iter().position(|&other| other == best).unwrap() as isize);
                assert_eq!(pin_survivor(&positions, false), expected, "{values:?}");
            }
        }
    }
}
