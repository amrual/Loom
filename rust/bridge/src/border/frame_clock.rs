mod menu_panel;
mod navigation;
mod stack;

use super::{Number, guard, lend, lend_mut, lend_written};
use loom_animation_clock::{
    self as clock, display, FramePacer, RatePreference,
};
use loom_motion::{Rect, modal};

impl Number for FramePacer {}
impl Number for display::Window {}
impl Number for display::Link {}

#[repr(C)]
#[derive(Default)]
struct RateChoice {
    minimum: f32,
    maximum: f32,
    preferred: f32,
    valid: bool,
}

impl From<Option<RatePreference>> for RateChoice {
    fn from(choice: Option<RatePreference>) -> Self {
        choice.map_or_else(Self::default, |r| Self { minimum: r.minimum, maximum: r.maximum, preferred: r.preferred, valid: true })
    }
}

#[repr(C)]
#[derive(Default)]
struct Schedule {
    choice: RateChoice,
    timer: f64,
    divisor: i64,
    native_rate: f32,
    pace: bool,
    shared: f64,
}

control_calls! {
    fn loom_pacer_step(state:*mut FramePacer, timestamp:f64, period:f64, end:f64, work:f64, native_period:f64, resume:bool) -> bool = false,
        lend_written(state, 1, |states| {
            let Some([pacer]) = states else { return false };
            if resume {
                if pacer.divisor == 0 {
                    *pacer = FramePacer::default();
                } else {
                    pacer.resume(timestamp);
                }
                return false;
            }
            pacer.frame(timestamp, clock::clamped_frame_period(period), end, work, native_period)
        });
    fn loom_clock_schedule(screen:f32, cap:f32, threshold:f32, automatic:bool, rate:f64, capped:bool, divisor:i64, fast:bool,
                           intervals:*const f64, count:usize, low_power:bool, scroll:bool) -> Schedule = Schedule::default(), {
        let top = clock::top_rate(cap, screen);
        let fixed = if automatic { None } else { clock::RateMode::Fixed(rate).divisor(f64::from(top)) };
        let (limit, shared) = lend(intervals, count, |values| {
            let intervals = values.unwrap_or_default();
            (clock::FrameClockRegistry::rate_limit(intervals.iter().copied()), display::rate(intervals, f64::from(screen)))
        });
        let native = scroll && fast && !low_power;
        let requested = clock::FrameClockRegistry::request(fast, limit, screen);
        let divisor = clock::divisor(screen, threshold, fixed, capped, if native { 1 } else { divisor });
        let rate = clock::paced_rate(divisor, top, requested);
        Schedule {
            choice: RatePreference::resolve(fast, rate, limit, screen, low_power).into(),
            timer: clock::desired_timer_rate(fast, screen, limit, rate),
            divisor: if rate.is_some() { divisor } else { 1 },
            native_rate: top,
            pace: clock::should_pace(automatic && !native, screen, threshold, requested, top),
            shared,
        }
    };
    fn loom_clock_window(state:*mut display::Window, links:*mut display::Link, count:usize, time:f64, refresh:f64, drawn:bool)
        -> display::Frame = display::Frame::default(),
        lend_written(state, 1, |states| lend_written(links, count, |links| match (states, links) {
            (Some([window]), Some(links)) => window.look(links, time, refresh, drawn),
            _ => display::Frame::default(),
        }));
}

control_calls! {
    fn loom_clock_bezier(a:f64, b:f64, c:f64, d:f64, progress:f64) -> f64 = 0., clock::bezier(a, b, c, d, progress);
}

use loom_motion::{Point, Size, modal::{Corners, Landing, ModalMorphFrame, ModalMorphPlayer, ModalMorphStyle, PlayerConfig}};
use std::sync::Mutex;

#[repr(C)]
struct Style {
    radius: f64,
    control_radius: f64,
    border: f64,
    alpha: f64,
    shadow: f64,
    corners: u8,
    has_control: bool,
}

impl From<Style> for ModalMorphStyle {
    fn from(s: Style) -> Self {
        Self {
            corner_radius: s.radius,
            control_corner_radius: s.control_radius,
            control_corners: Corners::mask(s.corners),
            border_width: s.border,
            background_alpha: Some(s.alpha),
            has_control: s.has_control,
            shadow_opacity: s.shadow,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    fraction: f64,
    rect: Rect,
    radius: f64,
    radii: [f64; 4],
    shadow: f64,
    border: f64,
    background: f64,
    dim: f64,
    control_size: Size,
    control_opacity: f64,
    position: Point,
    content: Size,
    scale: f64,
    opacity: f64,
    offset: Point,
    landed: bool,
    valid: bool,
}

impl From<ModalMorphFrame> for Frame {
    fn from(f: ModalMorphFrame) -> Self {
        let r = f.radii;
        Self {
            fraction: f.fraction,
            rect: f.rect,
            radius: f.radius,
            radii: [r.bottom_left, r.bottom_right, r.top_right, r.top_left],
            shadow: f.shadow_opacity,
            border: f.border_width,
            background: f.background_opacity,
            dim: f.dim_opacity,
            control_size: f.control_size,
            control_opacity: f.control_opacity,
            position: f.content_position,
            content: f.content_size,
            scale: f.content_scale,
            opacity: f.content_opacity,
            offset: f.landing_offset.unwrap_or_default(),
            landed: f.landing_offset.is_some(),
            valid: true,
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Ending {
    restore: bool,
    show: bool,
    remove: bool,
    outdated: bool,
}

impl From<Option<modal::Finish>> for Ending {
    fn from(finish: Option<modal::Finish>) -> Self {
        finish.map_or_else(Self::default, |f| Self { restore: true, show: f.shows_modal, remove: f.removes_bubble, outdated: false })
    }
}

#[repr(C)]
#[derive(Default)]
struct Track {
    duration: f64,
    count: usize,
    generation: u64,
}

impl Track {
    fn write(track: modal::Track<impl Iterator<Item = ModalMorphFrame>>, frames: *mut Frame, capacity: usize) -> Self {
        lend_mut(frames, capacity, |out| out.into_iter().flatten().zip(track.frames).for_each(|(out, frame)| *out = frame.into()));
        Self { duration: track.duration, count: track.count, generation: track.generation }
    }
}

#[repr(C)]
struct Start {
    answer: crate::LoomBridgeAnswer,
    track: Track,
}

#[repr(C)]
struct LandingPlace {
    frame: Rect,
    viewport: Rect,
    origin: Point,
    unit: Point,
    live: bool,
}

impl From<LandingPlace> for Option<Landing> {
    fn from(l: LandingPlace) -> Self {
        l.live.then(|| Landing { origin: l.origin, unit: l.unit, ..Landing::new(l.frame, l.viewport) })
    }
}

impl Number for Frame {}

#[repr(C)]
#[derive(Default)]
struct Tick {
    frame: Frame,
    finish: Ending,
    completed: bool,
}

fn player<T: Default>(id: u64, sample: impl FnOnce(&mut ModalMorphPlayer) -> T) -> T {
    crate::with(id, |p: &Mutex<ModalMorphPlayer>| {
        sample(&mut p.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }).unwrap_or_default()
}

control_calls! {
    fn loom_modal_player(style:Style, control:Rect, modal:Rect, opening:bool, start:Rect, starting:bool, size:Size, anchor:Point, landing:LandingPlace, reduced:bool, keyframes:bool, scale:f64, frames:*mut Frame, capacity:usize) -> Start = Start { answer: crate::FAILED_ANSWER, track: Track::default() }, {
        let config = PlayerConfig { opening, control, modal, starting: starting.then_some(start), size, anchor, style: style.into(), landing: landing.into(), reduced, keyframes };
        let mut track = Track::default();
        let answer = crate::keep(|_| 0, || {
            let mut player = ModalMorphPlayer::new(config)?;
            track = player.track(scale, capacity).map(|first| Track::write(first, frames, capacity))?;
            Some(Mutex::new(player))
        });
        Start { answer, track }
    };
    fn loom_modal_redirect(id:u64, modal:Rect, size:Size, now:f64, scale:f64, shadow:f64, frames:*mut Frame, capacity:usize) -> Track = Track::default(), player(id, |p| {
        p.set_shadow_opacity(shadow);
        p.retarget(modal, size, now, scale, capacity).map(|next| Track::write(next, frames, capacity)).unwrap_or_default()
    });
    fn loom_modal_advance(id:u64, now:f64, shadow:f64) -> Tick = Tick::default(), player(id, |p| {
        p.set_shadow_opacity(shadow);
        let Some(tick) = p.advance(now) else { return Tick::default() };
        Tick { frame: tick.frame.into(), finish: tick.finish.into(), completed: tick.completed }
    });
    fn loom_modal_end(id:u64, generation:u64, cancelled:bool) -> Ending = Ending::default(), player(id, |p| {
        if cancelled {
            return p.cancel().into();
        }
        let (stop, finish) = p.end(generation);
        Ending { outdated: stop == modal::Stop::Outdated, ..finish.into() }
    });
}


#[cfg(test)]
mod modal_policy;

#[cfg(test)]
#[test]
fn display_schedule_agrees_with_the_rate_policy() {
    use clock::{FrameClockRegistry, RateMode};
    for screen in [48., 60., 80., 90., 120., 144.] {
        for mode in [RateMode::Auto, RateMode::Native, RateMode::Fixed(40.), RateMode::Fixed(1e-320)] {
            let rate = match mode {
                RateMode::Auto => 0.,
                RateMode::Native => 120.,
                RateMode::Fixed(hz) => hz,
            };
            for flags in 0..16 {
                let (fast, low, scroll, capped) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, flags & 8 != 0);
                for intervals in [&[][..], &[0.], &[1. / 30., 1. / 90.]] {
                    let plan = loom_clock_schedule(screen, 120., 80., mode == RateMode::Auto, rate, capped, 3, fast,
                                                   intervals.as_ptr(), intervals.len(), low, scroll);
                    let top = clock::top_rate(120., screen);
                    let fixed = mode.divisor(f64::from(top));
                    let limit = FrameClockRegistry::rate_limit(intervals.iter().copied());
                    let requested = FrameClockRegistry::request(fast, limit, screen);
                    let native = scroll && fast && !low;
                    let divisor = clock::divisor(screen, 80., fixed, capped, if native { 1 } else { 3 });
                    let pace = clock::paced_rate(divisor, top, requested);
                    let choice = RatePreference::resolve(fast, pace, limit, screen, low);
                    assert_eq!(plan.native_rate, top);
                    assert_eq!(plan.shared, clock::display::rate(intervals, f64::from(screen)));
                    assert_eq!(plan.divisor, if pace.is_some() { divisor } else { 1 });
                    assert_eq!(plan.pace, clock::should_pace(fixed.is_none() && !native, screen, 80., requested, top));
                    assert_eq!(plan.timer, clock::desired_timer_rate(fast, screen, limit, pace));
                    assert_eq!(plan.choice.valid, choice.is_some());
                    if let Some(r) = choice {
                        assert_eq!((plan.choice.minimum, plan.choice.maximum, plan.choice.preferred), (r.minimum, r.maximum, r.preferred));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn fast_frames_use_the_native_choice() {
    for rate in [48., 60., 80., 120., 144.] {
        for low in [false, true] {
            let choice = loom_clock_schedule(rate, rate, rate, true, 0., false, 1, true, [].as_ptr(), 0, low, false).choice;
            let expected = RatePreference::fast(rate, low);
            assert_eq!(choice.valid, expected.is_some());
            if let Some(fast) = expected {
                assert_eq!([choice.minimum, choice.maximum, choice.preferred], [fast.minimum, fast.maximum, fast.preferred]);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn the_link_resumes_with_the_clock_history() {
    let mut pacer = FramePacer::default();
    pacer.divisor = 0;
    pacer.recovery_delay = 0.;
    assert!(!loom_pacer_step(&mut pacer, 1., 0., 0., 0., 0., true));
    assert_eq!(pacer, FramePacer::default());
    for pause in [0.1, 1., 1.01] {
        let mut active = pacer;
        loom_pacer_step(&mut active, 1., 0.01, 1.02, 0.02, 0.01, false);
        let mut expected = active;
        expected.resume(1. + pause);
        assert!(!loom_pacer_step(&mut active, 1. + pause, 0., 0., 0., 0., true));
        assert_eq!(active, expected);
    }
}

#[cfg(test)]
#[test]
fn the_pacer_clamps_the_period_of_a_link() {
    for delta in [f64::NAN, f64::NEG_INFINITY, -1., 0., 1e-4, 1. / 480., 0.004, 1. / 60., 0.1, 0.2, 3., f64::INFINITY] {
        let (mut raw, mut clamped) = (FramePacer::default(), FramePacer::default());
        let period = clock::clamped_frame_period(delta);
        for frame in 0..200 {
            let start = 1. + f64::from(frame) / 120.;
            let work = f64::from(frame % 7) * 0.002;
            let steps = [(&mut raw, delta), (&mut clamped, period)].map(|(pacer, period)| loom_pacer_step(pacer, start, period, start + work, work, 1. / 120., false));
            assert_eq!(steps[0], steps[1], "{delta}, {frame}");
            let states = [&raw, &clamped].map(|pacer| format!("{pacer:?}"));
            assert_eq!(states[0], states[1], "{delta}, {frame}");
        }
    }
}

#[cfg(test)]
#[test]
fn a_window_without_links_answers_through_the_border() {
    let mut window = display::Window { rate: 0, ..display::Window::default() };
    let mut links: [display::Link; 0] = [];
    let frame = loom_clock_window(&mut window, links.as_mut_ptr(), 0, 0., 0., false);
    assert_eq!((window.rate, frame.wait, frame.grace), (60, 0., 0.02));
}
