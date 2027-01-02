pub(in crate::desktop) mod flight;

#[cfg(all(test, feature = "capture"))]
use super::Doors;
use super::{MOMENTUM, SHOWN, STAGING, NEXT, Shown, Why, frame_log, frame_time, input, page_size, stage, step};
use gpui::{App, MouseMoveEvent, Pixels, Point, Window};
use loom_render::presentation::Motion;
use std::{cell::Cell, rc::Rc, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source {
    Drag,
    Glide,
    Fling,
    Wheel,
}

#[derive(Clone, Copy)]
pub(super) struct Change {
    at: Point<Pixels>,
    dy: f32,
    source: Source,
    pending: bool,
    pictures: bool,
    last: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct Route {
    at: Point<Pixels>,
    started: f64,
    initial: Option<f64>,
}

pub(super) fn begin(at: Point<Pixels>, vertical: bool) {
    ROUTE.set(vertical.then(|| Route {
        at, started: super::staged_at(),
        initial: SHOWN.with_borrow(|shown| Some(shown.as_ref()?.scene.scroll_at(at)?[0])),
    }));
}

pub(super) fn forwarded() {
    if let Some(route) = ROUTE.get() {
        ROUTE.set(Some(Route { started: super::staged_at(), ..route }));
    }
}

fn follows(at: Point<Pixels>, band: &stage::ScrollBand) -> bool {
    ROUTE.get().is_some_and(|route| route.at == at && route.started != super::staged_at()
        && route.initial != Some(band.origin))
}

thread_local! {
    pub(super) static ACTING: Cell<Option<u64>> = const { Cell::new(None) };
    pub(super) static ROUTE: Cell<Option<Route>> = const { Cell::new(None) };
    pub(super) static REQUESTED: Cell<bool> = const { Cell::new(false) };
    pub(super) static HELD: Cell<Option<Change>> = const { Cell::new(None) };
}

pub(super) fn wheel_at(at: Point<Pixels>) -> bool {
    HELD.get().is_some_and(|change| change.source == Source::Wheel && change.at == at)
}

pub(super) fn flush_fling() {
    if HELD.get().is_some_and(|change| change.source == Source::Fling) { flush(); }
}

const ASYNC_PICTURE: u32 = 59;

pub(super) fn batchable(reason: u32) -> bool {
    const PAGE_FLUSH: u32 = 52;
    const REGISTERED_PICTURE: u32 = 64;
    const VIEW_RENDERED: u32 = 71;
    const ROW_MEMBERSHIP: u32 = 75;
    const RUNTIME_FLUSH: u32 = 107;
    const LAYER_BOUNDS: u32 = 110;
    matches!(
        reason,
        PAGE_FLUSH
            | ASYNC_PICTURE
            | REGISTERED_PICTURE
            | VIEW_RENDERED..=ROW_MEMBERSHIP
            | RUNTIME_FLUSH..=LAYER_BOUNDS
    )
}

pub(super) fn gather_without_cancel() -> bool {
    if flight::gather_picture() { return true; }
    let Some(change) = HELD.get() else { return false };
    HELD.set(Some(Change { pictures: true, ..change }));
    frame_log::count(frame_log::Work::Gathered);
    true
}

pub(in crate::desktop) fn gather(reason: u32) -> bool {
    const SCROLL_REPORT: u32 = 51;
    const WINDOW_INPUT: u32 = 272;
    if matches!(reason, SCROLL_REPORT | WINDOW_INPUT | 67 | 129..=133 | 139 | 140) && moving() {
        frame_log::count(frame_log::Work::Gathered);
        return true;
    }
    if reason == ASYNC_PICTURE && gather_without_cancel() { return true; }
    batchable(reason) && defer_until_refill()
}

pub(in crate::desktop) fn moving() -> bool {
    flight::FLIGHT.get().is_some() || HELD.get().is_some()
}

pub(super) fn defer_until_refill() -> bool {
    if !flight::gather() {
        let Some(change) = HELD.get() else { return false };
        HELD.set(Some(Change { pending: true, ..change }));
    }
    frame_log::count(frame_log::Work::Gathered);
    true
}

pub(super) fn flush() {
    let Some(Change { at, dy, source, pending, pictures, .. }) = HELD.take() else { return };
    if pending {
        super::PENDING.with_borrow_mut(|p| { p.updates = true; p.scroll_only = false; });
    } else if pictures {
        super::PENDING.with_borrow_mut(|p| {
            if !p.updates { p.scroll_only = true; }
            p.updates = true;
        });
    }
    if dy == 0. { return; }
    if matches!(source, Source::Glide | Source::Fling) {
        step(at.x.into(), at.y.into(), 0., dy);
    } else {
        input(|h| (h.scroll)(at.x.into(), at.y.into(), 0., dy, true, 0));
    }
}

pub(super) fn covered(window: &Window) -> bool {
    let Some(change) = HELD.get().filter(|h| h.dy != 0.) else { return false };
    let target = if NEXT.with_borrow(Option::is_some) { &NEXT } else { &SHOWN };
    if !target.with_borrow(|s| s.as_ref().is_some_and(|s| {
        eligible(s, window) && s.scene.scroll_sample(0).is_some() && s.scene.goes_on(change.at)
    })) { return false; }
    HELD.set(Some(Change { pending: false, ..change }));
    true
}

pub(super) fn resume(scene: &mut stage::Scene) -> bool {
    let Some(change) = HELD.get() else { return true };
    let target = if NEXT.with_borrow(Option::is_some) { &NEXT } else { &SHOWN };
    target.with_borrow(|s| scene.resume_hold(&s.as_ref()?.scene, change.at, f64::from(change.dy))).is_some()
}

pub(in crate::desktop) fn stationary(event: &MouseMoveEvent, window: &Window) -> bool {
    event.pressed_button.is_none() && event.modifiers == Default::default()
        && (HELD.get().is_some_and(|change| change.at == event.position) || flight::stationary(event.position))
        && NEXT.with_borrow(|next| SHOWN.with_borrow(|shown| {
            next.as_ref().or(shown.as_ref()).is_some_and(|s| eligible(s, window))
        }))
}

pub(in crate::desktop) fn drag_sheet(event: &gpui::TouchDragEvent, window: &mut Window, cx: &mut App) -> bool {
    if STAGING.get() { return false; }
    let queued = NEXT.with_borrow(Option::clone);
    let Some(mut shown) = queued.clone().or_else(|| SHOWN.with_borrow(Option::clone))
        .filter(|s| s.window == window.window_handle() && s.scene.handing_over() && s.paint == super::PaintState::Current && s.is_open())
    else { return false; };
    let time = frame_time(cx);
    let at = event.position;
    if shown.scene.drag_sheet(event.phase, f32::from(at.x).into(), f32::from(at.y).into(), time).is_none() { return false; }
    if queued.is_none() {
        let Some(scene) = stage::turn_parts(&shown.scene, time, cx, window) else { return false };
        shown.scene = scene;
    }
    frame_log::asked(Why::Scroll);
    #[cfg(feature = "redraw_log")]
    {
        super::redraw_log::ask("scroll_drag", 0, 0);
        super::redraw_log::begin_frame(time);
        super::redraw_log::set_way(super::redraw_log::Way::RustOnly);
    }
    cx.notify(shown.view);
    NEXT.set(Some(shown));
    window.prevent_default();
    true
}

pub(super) fn travel(event: &MouseMoveEvent, window: &Window, cx: &mut App) -> bool {
    if event.pressed_button.is_some() || event.modifiers != Default::default()
        || STAGING.get() || crate::desktop::pointer_lock::is_held() { return false; }
    #[cfg(feature = "desktop")]
    if let Some((handle, kind, changed)) = SHOWN.with_borrow(|s| {
        s.as_ref().filter(|s| eligible(s, window))?.scene.travel(event.position)
    }) {
        let leaving = ACTING.get().is_some_and(|previous| previous != handle);
        if changed || leaving {
            ACTING.set(changed.then_some(handle));
            return false;
        }
        NEXT.with_borrow_mut(|next| {
            if let Some(shown) = next {
                shown.scene.move_cursor(kind);
            } else if let Some(mut shown) = SHOWN.with_borrow(Option::clone) && shown.scene.move_cursor(kind) {
                frame_log::asked(Why::Cursor);
                cx.notify(shown.view);
                *next = Some(shown);
            }
        });
        return true;
    }
    false
}

fn eligible(shown: &Shown, window: &Window) -> bool {
    shown.takes_changes() && shown.window == window.window_handle()
        && shown.viewport == page_size(window) && shown.scale == window.scale_factor()
}

const REST: Duration = Duration::from_millis(120);

fn send_at_rest(window: &mut Window, cx: &mut App) {
    window.spawn(cx, async move |cx| {
        let mut wait = REST;
        loop {
            cx.background_executor().timer(wait).await;
            let Ok(Some(delay)) = cx.update(|window, cx| {
                super::panes::enter(window);
                let change = HELD.get().filter(|change| change.source == Source::Wheel)?;
                let rest = (change.last + REST).saturating_duration_since(cx.background_executor().now());
                if !rest.is_zero() { return Some(rest); }
                flush();
                super::settle(window, cx);
                None
            }) else { break };
            wait = delay;
        }
    }).detach();
}

enum Delivery {
    Rows(f64, Option<(f64, bool)>),
    Finish,
}

fn delivery(window: &Window) -> Option<Delivery> {
    if STAGING.get() || NEXT.with_borrow(Option::is_some) { return None; }
    let generation = match flight::FLIGHT.get() {
        Some(flight) => flight.generation,
        None => { HELD.get()?; 0 }
    };
    SHOWN.with_borrow(|s| {
        let shown = s.as_ref().filter(|s| eligible(s, window))?;
        if generation != 0 && shown.scene.scroll_sample(generation)?.finished { return Some(Delivery::Finish); }
        if let Some((time, distance)) = flight::FLIGHT.get().and_then(|f| f.placing) {
            return Some(Delivery::Rows(time, Some((distance, false))));
        }
        let interval = super::REFRESH.get().clamp(1. / 120., 1. / 30.);
        let due = |ahead| shown.scene.refill_at(generation, interval, ahead);
        let (time, ahead) = match due(false) {
            Some(time) => (time, false),
            None => (due(true)?, true),
        };
        let travel = shown.scene.refill_travel(generation, time, interval);
        Some(Delivery::Rows(time, travel.map(|distance| (distance, ahead))))
    })
}

pub(super) fn prepare(window: &mut Window, cx: &App) {
    if REQUESTED.get() || delivery(window).is_none() { return; }
    REQUESTED.set(true);
    window.spawn_with_priority(gpui::Priority::Low, cx, async move |cx| {
        let _ = cx.update(|window, cx| {
            super::panes::enter(window);
            REQUESTED.set(false);
            let Some(next) = delivery(window) else { return };
            let Delivery::Rows(time, travel) = next else {
                flight::presented();
                return super::settle(window, cx);
            };
            let held = HELD.get();
            #[cfg(feature = "desktop")]
            if super::PENDING.with_borrow(|p| p.redraw || p.redraw_alone || p.updates)
                || held.is_some_and(|change| change.pending) || flight::FLIGHT.get().is_some_and(|flight| flight.pending)
            {
                super::RUST_PAGE.with_borrow_mut(|page| page.cancel_refill());
            }
            if let Some(change) = held {
                HELD.set(Some(Change { dy: 0., pending: false, pictures: false, ..change }));
                if change.pending { super::PENDING.with_borrow_mut(|p| { p.updates = true; p.scroll_only = false; }); }
                if change.dy != 0. {
                    if matches!(change.source, Source::Glide | Source::Fling) {
                        step(change.at.x.into(), change.at.y.into(), 0., change.dy);
                    } else {
                        input(|h| (h.scroll)(change.at.x.into(), change.at.y.into(), 0., change.dy, true, 0));
                    }
                }
            }
            let place = |window: &mut Window, cx: &mut App| {
                super::loom_host_drawing();
                frame_log::asked(Why::Scroll);
                frame_log::count(frame_log::Work::Refill);
                #[cfg(feature = "redraw_log")]
                super::redraw_log::ask("refill", 0, 0);
                super::restage_at(window, cx, Some(time));
            };
            if let Some((distance, ahead)) = travel {
                let fill = loom_render::refill::Refill::new(distance);
                fill.run(|| {
                    if ahead && flight::defer_placement(time, distance) { return; }
                    place(window, cx);
                });
            } else {
                place(window, cx);
            }
            if let Some(held) = held
                && !NEXT.with_borrow(|next| SHOWN.with_borrow(|shown| {
                    next.as_ref().or(shown.as_ref()).is_some_and(|s| eligible(s, window) && s.scene.goes_on(held.at))
                }))
            {
                flush();
            }
        });
    }).detach();
}

pub(super) fn shift(at: Point<Pixels>, dx: f32, dy: f32, source: Source, window: &mut Window, cx: &mut App) -> bool {
    let previous = HELD.get();
    if dx != 0. || dy == 0. || previous.is_some_and(|h| h.at != at || h.source != source)
        || source == Source::Wheel && previous.is_none() && (STAGING.get() && !super::BATCHED.get() || NEXT.with_borrow(Option::is_some))
    {
        return false;
    }
    let time = frame_time(cx);
    let Some(mut shown) = NEXT.with_borrow(Option::clone).or_else(|| SHOWN.with_borrow(Option::clone)).filter(|s| eligible(s, window)) else { return false };
    if previous.is_some() && shown.scene.scroll_sample(0).is_some() {
        if shown.scene.shift_by(at, time, f64::from(dy)).is_none() {
            if let Some(held) = previous.filter(|_| REQUESTED.get()) {
                HELD.set(Some(Change { dy: held.dy + dy, last: cx.background_executor().now(), ..held }));
                return true;
            }
            return false;
        }
    } else {
        let band = shown.scene.strip(at, 0, |position| Motion::hold(time, position - f64::from(dy)));
        #[cfg(feature = "desktop")]
        let band = band.or_else(|| matches!(source, Source::Wheel | Source::Fling).then(|| shown.scene.start_wheel(at, time, f64::from(dy))).flatten());
        let Some(band) = band else { return false };
        if matches!(source, Source::Drag | Source::Glide) && !follows(at, &band) || shown.scene.hold(band, time).is_none() { return false; }
        if previous.is_some() { shown.scene.refilled(); }
        shown.steps = Some(Rc::new(stage::Steps::new(&shown.scene, shown.scale, cx)));
    }
    if source == Source::Wheel && previous.is_none() {
        send_at_rest(window, cx);
    }
    frame_log::asked(Why::Scroll);
    #[cfg(feature = "redraw_log")]
    {
        super::redraw_log::ask("scroll_drag", 0, 0);
        super::redraw_log::begin_frame(time);
        super::redraw_log::set_way(super::redraw_log::Way::RustOnly);
    }
    cx.notify(shown.view);
    HELD.set(Some(Change {
        at,
        dy: previous.map_or(dy, |p| p.dy + dy),
        source,
        pending: previous.is_some_and(|p| p.pending),
        pictures: previous.is_some_and(|p| p.pictures),
        last: cx.background_executor().now(),
    }));
    super::gather_queued();
    shown.scene.accept_inline();
    if shown.paint == super::PaintState::Changed { shown.paint = super::PaintState::Current; }
    NEXT.set(Some(shown));
    true
}

pub(in crate::desktop) fn finish() {
    flight::interrupt();
    if let Some(held) = HELD.get() {
        NEXT.with_borrow_mut(|next| { next.take_if(|s| s.scene.scroll_sample(0).is_some()); });
        flush();
        if held.source == Source::Glide {
            if let super::Momentum::Moves(last) = MOMENTUM.take() {
                MOMENTUM.set(super::Momentum::Dropped(last));
            }
            step(held.at.x.into(), held.at.y.into(), 0., 0.);
            frame_log::rested();
        }
        #[cfg(feature = "desktop")]
        super::release_pictures();
    }
}

#[cfg(all(test, feature = "capture"))]
pub(in crate::desktop) fn move_scene(scene: stage::Scene, at: Point<Pixels>) -> (gpui::TestAppContext, stage::Scene, stage::Scene, Vec<(stage::Scene, f64, Vec<u8>)>) {
    use super::{TEST_TIME, capture_context, forget, install_hooks, screen};
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px, size};
    extern "C" fn glided(_: f32, _: f32, _: f32, dy: f32) -> bool {
        scroll(0., 0., 0., dy, true, 0);
        dy != 0.
    }
    thread_local! { static MOVES: Cell<(usize, f32)> = const { Cell::new((0, 0.)) }; }
    thread_local! { static WHEEL_KIND: Cell<Option<bool>> = const { Cell::new(None) }; }
    thread_local! { static CALLS: Cell<usize> = const { Cell::new(0) }; }
    extern "C" fn called() { CALLS.set(CALLS.get() + 1); }
    extern "C" fn ignored() {}
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) { called(); }
    thread_local! { static PRESSES: Cell<usize> = const { Cell::new(0) }; }
    extern "C" fn mouse(kind: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {
        if kind == 1 || kind == 2 { PRESSES.set(PRESSES.get() + 1); }
        called();
    }
    extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, precise: bool, _: u32) {
        called();
        WHEEL_KIND.set(Some(precise));
        let (count, delta) = MOVES.get();
        MOVES.set((count + 1, delta + dy));
    }
    extern "C" fn key(_: u32, _: u32, _: u32) { called(); }
    forget();
    TEST_TIME.set(Some(0.));
    install_hooks(frame, mouse, scroll, key);
    crate::desktop::idle::observe(called);
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.platform().window(handle).unwrap().simulate_scale_factor_change(2.);
    let base = scene.clone();
    let shifted = cx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        SHOWN.with_borrow_mut(|s| s.as_mut().unwrap().scene = scene);
        MOVES.set((0, 0.));
        let original = SHOWN.with_borrow(Option::clone);
        CALLS.set(0);
        for delta in [ScrollDelta::Pixels(point(px(0.), px(-5.))), ScrollDelta::Pixels(point(px(0.), px(-10.)))] {
            frame_log::system::open(true);
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: at, delta, ..Default::default() }), cx);
            window.draw(cx).clear(cx);
            assert_eq!(CALLS.get(), 0, "covered wheel");
            let [line] = frame_log::system::lines().try_into().unwrap();
            let painted: usize = line.strip_prefix("[S] m=0 a=0 r=0 e=0 p=0 d=").unwrap().parse().unwrap();
            assert!(painted > 0, "{line}");
            frame_log::system::open(false);
        }
        assert_eq!(SHOWN.with_borrow(|s| s.as_ref()?.scene.indicator_offset()), Some(899.));
        flush();
        flush();
        assert_eq!(MOVES.get(), (1, -15.));
        assert_eq!(WHEEL_KIND.take(), Some(true));
        for dy in [-0.25, 0.25, -3., 3.] {
            SHOWN.set(original.clone());
            MOVES.set((0, 0.));
            WHEEL_KIND.set(None);
            let before = SHOWN.with_borrow(|s| s.as_ref()?.scene.indicator_offset());
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position: at, delta: ScrollDelta::Lines(point(0., dy)), ..Default::default()
            }), cx);
            super::wheel::flush();
            flush();
            assert_eq!(WHEEL_KIND.take(), Some(false), "line wheel must stay discrete");
            assert_eq!(MOVES.get(), (1, dy * 40.));
            assert_eq!(SHOWN.with_borrow(|s| s.as_ref()?.scene.indicator_offset()), before,
                "discrete wheel must not jump the retained strip");
        }
        SHOWN.set(original);
        MOVES.set((0, 0.));
        begin(at, true);
        assert!(!shift(at, 0., -5., Source::Drag, window, cx));
        ROUTE.set(Some(Route { at, started: -1., initial: Some(876.) }));
        CALLS.set(0);
        NEXT.set(SHOWN.with_borrow(Option::clone));
        STAGING.set(true);
        assert!(!shift(at, 0., -5., Source::Wheel, window, cx));
        for dy in [-5., -2.5] {
            let event = ScrollEvent {
                position: at, source: ScrollSource::Touch, touch_phase: TouchPhase::Moved,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default()
            };
            window.dispatch_event(PlatformInput::Scroll(event), cx);
            let hover = MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() };
            window.dispatch_event(PlatformInput::MouseMove(hover), cx);
            window.draw(cx).clear(cx);
            assert_eq!(CALLS.get(), 0, "covered drag and stationary hover");
        }
        assert!(STAGING.take());
        assert_eq!(MOVES.get(), (0, 0.));
        assert!(!shift(at, 0., -500., Source::Drag, window, cx));
        flush();
        flush();
        assert_eq!(MOVES.get(), (1, -7.5));
        SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.clone())
    }).unwrap();
    super::STEP.set(Some(glided));
    MOMENTUM.set(super::Momentum::lifted(false, 0.));
    MOVES.set((0, 0.));
    CALLS.set(0);
    let mut advance = |time: f64, dy: f32, touch_phase, source| {
        TEST_TIME.set(Some(time));
        cx.update_window(handle, |_, window, cx| {
            let event = ScrollEvent {
                position: at, source, touch_phase,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default()
            };
            window.dispatch_event(PlatformInput::Scroll(event), cx);
            window.draw(cx).clear(cx);
            SHOWN.with_borrow(|s| s.as_ref().unwrap().clone())
        }).unwrap()
    };
    let first = advance(0.01, -4., TouchPhase::Moved, ScrollSource::Touch);
    assert_eq!(CALLS.get(), 0, "first momentum frame");
    let last = advance(0.02, -3.5, TouchPhase::Moved, ScrollSource::Touch);
    assert_eq!(MOVES.get(), (0, 0.));
    assert_eq!(CALLS.get(), 0, "continuing momentum frame");
    assert!(Rc::ptr_eq(first.steps.as_ref().unwrap(), last.steps.as_ref().unwrap()));
    assert!(first.scene.shares_strip(&last.scene));
    advance(0.03, 0., TouchPhase::Ended, ScrollSource::Touch);
    assert_eq!(MOVES.get(), (2, -7.5));
    super::GLIDES_AFTER_LIFT.set(Some(false));
    MOMENTUM.set(super::Momentum::lifted(false, 0.04));
    MOVES.set((0, 0.));
    let one = advance(0.05, 2., TouchPhase::Moved, ScrollSource::default());
    let two = advance(0.06, 3., TouchPhase::Moved, ScrollSource::default());
    assert!(one.scene.shares_strip(&two.scene));
    assert_eq!(MOVES.get(), (0, 0.));
    advance(0.07, 0., TouchPhase::Moved, ScrollSource::default());
    assert_eq!(MOVES.get(), (2, 5.));
    super::GLIDES_AFTER_LIFT.set(None);
    thread_local! { static LIFTS: Cell<usize> = const { Cell::new(0) }; }
    extern "C" fn lifted(_: f64, _: f64, _: super::LoomScrollState) -> bool {
        LIFTS.set(LIFTS.get() + 1);
        false
    }
    super::LIFT.set(Some(lifted));
    let airborne = cx.update_window(handle, |_, window, cx| {
        use gpui::{TouchEvent, TouchId};
        use std::time::{Duration, Instant};
        let down = Instant::now() - Duration::from_millis(80);
        let touch = |window: &mut Window, cx: &mut App, phase, ms, y| {
            let mut raw = TouchEvent { id: TouchId(5), phase, position: at - point(px(0.), px(y)), timestamp: Some(down + Duration::from_millis(ms)), ..Default::default() };
            flight::observe(&mut raw);
            window.dispatch_event(PlatformInput::Touch(raw), cx);
        };
        TEST_TIME.set(Some(1.));
        touch(window, cx, TouchPhase::Started, 0, 0.);
        for i in 1..=5 {
            touch(window, cx, TouchPhase::Moved, i * 10, i as f32 * 6.);
        }
        SHOWN.with_borrow_mut(|s| s.as_mut().unwrap().scene = base.clone());
        ROUTE.set(Some(Route { at, started: -1., initial: Some(862.) }));
        MOVES.set((0, 0.));
        LIFTS.set(0);
        STAGING.set(true);
        touch(window, cx, TouchPhase::Ended, 51, 32.);
        assert!(STAGING.take());
        assert_eq!(MOVES.replace((0, 0.)), (1, -2.));
        assert_eq!(LIFTS.get(), 1);
        let flight = flight::FLIGHT.get().unwrap();
        CALLS.set(0);
        PRESSES.set(0);
        let staged = super::staged_at();
        let mut pictures = Vec::new();
        let counts = || (super::PAGE_LAYOUTS.get(), super::text::TEXT_PAINTS.get());
        let mut first = None;
        for elapsed in [1. / 120., 1. / 60., 0.075, 0.125] {
            TEST_TIME.set(Some(1. + elapsed));
            super::turn_scene(window, cx);
            let hover = MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() };
            window.dispatch_event(PlatformInput::MouseMove(hover), cx);
            window.draw(cx).clear(cx);
            let scene = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.clone());
            let location = scene.indicator_offset().unwrap();
            assert!((location - flight.position_at(1. + elapsed)).abs() < 0.001);
            assert_eq!(MOVES.get(), (0, 0.));
            assert_eq!(super::staged_at(), staged);
            assert_eq!(CALLS.get(), 0);
            let count = counts();
            assert_eq!(count, *first.get_or_insert(count), "page layouts and text paints at {elapsed}");
            let mut pixels = window.render_to_image().unwrap().into_bytes();
            for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
            pictures.push((scene, location, pixels));
        }
        let before = pictures.last().unwrap().1;
        assert!(!gather(62));
        assert!(!gather(63));
        assert!(gather(51));
        assert!(gather(72));
        assert!(gather(107));
        touch(window, cx, TouchPhase::Started, 60, 0.);
        assert!(STAGING.get() || super::PENDING.with_borrow(|p| p.redraw_alone));
        assert!(flight::FLIGHT.get().is_none());
        assert!(!gather(51));
        assert_eq!(MOVES.get(), (2, (886. - before) as f32));
        touch(window, cx, TouchPhase::Ended, 70, 0.);
        assert_eq!(LIFTS.get(), 2);
        assert_eq!(PRESSES.get(), 0);
        assert_eq!(SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.indicator_offset()), Some(before));
        extern "C" fn slow(x: f32, y: f32, dx: f32, dy: f32) -> bool {
            TEST_TIME.set(TEST_TIME.get().map(|time| time + 0.01));
            glided(x, y, dx, dy)
        }
        super::STEP.set(Some(slow));
        for (down, limited) in [(false, 0.), (true, base.scroll_limit().unwrap())] {
            SHOWN.with_borrow_mut(|s| s.as_mut().unwrap().scene = base.clone());
            ROUTE.set(Some(Route { at, started: -1., initial: Some(862.) }));
            TEST_TIME.set(Some(2.));
            let speed = if down { 60000. } else { -60000. };
            let (flight, scene, _) = flight::launch(at, speed, 0., 2., loom_render::presentation::FlingCurve::Android).unwrap();
            flight::present(flight, scene);
            let (start, target, end, impact) = flight.landing();
            assert_eq!(target, limited);
            assert!(impact * speed > 0. && impact.abs() < speed.abs());
            MOVES.set((0, 0.));
            TEST_TIME.set(Some(end));
            flight::restage(end);
            assert!(flight::FLIGHT.get().is_none());
            let (count, moved) = MOVES.replace((0, 0.));
            assert_eq!(count, 3);
            let past = -f64::from(moved) - (target - start);
            assert!((past - impact * 0.01).abs() < 0.011, "{past} {impact}");
        }
        super::STEP.set(Some(glided));
        pictures
    }).unwrap();
    cx.platform().window(handle).unwrap().simulate_system_layers(true);
    cx.update_window(handle, |_, window, cx| {
        super::SYSTEM_LAYERS.set(true);
        window.refresh();
        for (index, (scene, _, expected)) in airborne.iter().enumerate() {
            NEXT.set(Some(Shown { scene: scene.clone(), ..last.clone() }));
            cx.notify(last.view);
            window.draw(cx).clear(cx);
            let [frame] = window.rendered_scene().system_layers.as_slice() else { panic!("missing scrolling target on host frame {index}") };
            assert_eq!(frame.content.is_some(), index == 0);
            let mut pixels = window.render_to_image().unwrap().into_bytes();
            for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
            assert!(pixels == *expected, "host frame {index}");
        }
    }).unwrap();
    cx.platform().window(handle).unwrap().simulate_system_layers(false);
    cx.update_window(handle, |_, window, cx| {
        NEXT.set(SHOWN.with_borrow(Option::clone));
        cx.notify(last.view);
        window.draw(cx).clear(cx);
        assert!(window.rendered_scene().system_layers.is_empty());
        let mut pixels = window.render_to_image().unwrap().into_bytes();
        for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
        assert!(pixels == airborne.last().unwrap().2);
        let mut first = None;
        for (scene, _, expected) in &airborne {
            NEXT.set(Some(Shown { scene: scene.clone(), ..last.clone() }));
            cx.notify(last.view);
            window.draw(cx).clear(cx);
            let counts = (super::PAGE_LAYOUTS.get(), super::text::TEXT_PAINTS.get());
            assert_eq!(counts, *first.get_or_insert(counts));
            assert!(window.rendered_scene().system_layers.is_empty());
            let mut pixels = window.render_to_image().unwrap().into_bytes();
            for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
            assert!(pixels == *expected);
        }
    }).unwrap();
    crate::desktop::idle::observe(ignored);
    super::LIFT.set(None);
    super::STEP.set(None);
    TEST_TIME.set(None);
    forget();
    (cx, shifted, last.scene, airborne)
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn pointer_travel_across_a_hosted_page_only_reports_an_action() {
    use super::{capture_context, forget, install_hooks, screen, tests::page_config, TEST_TIME, loom_host_page_begin, loom_host_page_child, loom_host_page_place};
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, point, px, size};
    thread_local! {
        static PAGES: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static HEARD: Cell<usize> = const { Cell::new(0) };
        static ANSWERED: Cell<usize> = const { Cell::new(0) };
    }
    extern "C" fn called() { CALLS.set(CALLS.get() + 1); }
    extern "C" fn heard() { HEARD.set(HEARD.get() + 1); }
    extern "C" fn ignored() {}
    extern "C" fn mouse(kind: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {
        if kind == 6 { ANSWERED.set(ANSWERED.get() + 1); } else { called(); }
    }
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) { called(); }
    extern "C" fn key(_: u32, _: u32, _: u32) { called(); }
    extern "C" fn draw(_: f32, _: f32, scale: f32, _: f64) {
        called();
        let (root, child) = PAGES.get();
        loom_host_page_begin();
        loom_host_page_child(c"body".into(), child, 0, false);
        loom_host_page_child(c"empty".into(), 0, 0, false);
        loom_host_page_place(root, 200., 100., scale, 20., 10., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
    }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    crate::desktop::surface::recycle();
    TEST_TIME.set(Some(10.));
    let open = |source| {
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let doc = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let config = page_config(1., 0, &[]);
        let page = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
        assert_eq!(page.state, 0);
        let tick = [b"LPI0".as_slice(), &10_f64.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(page.id, tick.as_ptr(), tick.len()).state, 0);
        page.id
    };
    let root = open(r#"ZStack {
        Media("body").frame(width: 200, height: 100)
        Media("empty").frame(width: 200, height: 100)
    }"#);
    let child = open(r##"HStack(spacing: 0) {
        Rect().fill("#ffffff").frame(width: 80, height: 100).cursor("pointer")
        Rect().fill("#eeeeee").frame(width: 80, height: 100)
        Rect().fill("#eeeeee").frame(width: 40, height: 100).hoverColor(.red)
    }"##);
    PAGES.set((root, child));
    install_hooks(draw, mouse, scroll, key);
    crate::desktop::idle::observe(heard);
    let mut cx = capture_context();
    let window: AnyWindowHandle = cx.open_headless_window(size(px(240.), px(120.)), screen).unwrap().into();
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        CALLS.set(0);
        frame_log::system::open(true);
        for (before, (x, cursor)) in [(40., 1), (80., 1), (110., 0), (150., 0), (200., 0)].into_iter().enumerate() {
            let position = point(px(x), px(50.));
            let event = MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() };
            window.dispatch_event(PlatformInput::MouseMove(event), cx);
            assert_eq!(HEARD.get(), before + 1);
            if x == 200. {
                assert_eq!((CALLS.get(), ANSWERED.get()), (1, before));
                break;
            }
            if NEXT.with_borrow(Option::is_some) {
                window.draw(cx).clear(cx);
                assert_eq!(frame_log::system::lines(), ["[C] m=0 a=0 r=0 e=0 p=0 d=0"]);
            }
            assert_eq!((CALLS.get(), ANSWERED.get()), (0, before + 1), "travel to {x}");
            assert_eq!(SHOWN.with_borrow(|s| s.as_ref()?.scene.travel(position)), Some((child, cursor, false)));
        }
        let told = (CALLS.get(), ANSWERED.get());
        let held = MouseMoveEvent { position: point(px(110.), px(50.)), pressed_button: Some(gpui::MouseButton::Left), modifiers: Default::default() };
        window.dispatch_event(PlatformInput::MouseMove(held), cx);
        assert_eq!((CALLS.get(), ANSWERED.get()), (told.0 + 1, told.1));
    }).unwrap();
    frame_log::system::open(false);
    crate::desktop::idle::observe(ignored);
    assert!(loom_bridge::loom_bridge_free(root) && loom_bridge::loom_bridge_free(child));
    TEST_TIME.set(None);
    forget();
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_long_wheel_scroll_requests_each_new_strip_outside_dispatch_and_draw() {
    let plain = check_rows(Source::Wheel, false, false);
    let busy = rows_with_picture(Source::Wheel, true, false, false, true);
    assert_eq!(plain.len(), 5);
    assert_eq!(busy.len(), plain.len());
    for (i, (a, b)) in plain.iter().zip(busy).enumerate() {
        assert!(a == &b, "wheel changed sample {i}");
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_drag_and_its_fling_refill_outside_the_window_frame() {
    let reference = check_rows(Source::Drag, false, true);
    let refill = check_rows(Source::Drag, false, false);
    let echo = check_rows(Source::Drag, true, false);
    assert!(reference == refill);
    let busy = rows_with_picture(Source::Drag, true, false, false, true);
    assert!(busy == reference);
    let unchanged = rows_with_picture(Source::Drag, false, true, true, false);
    let replaced = rows_with_picture(Source::Drag, true, true, true, true);
    assert_eq!(unchanged.len(), 5);
    assert_eq!(replaced.len(), unchanged.len());
    for (i, (a, b)) in unchanged.iter().zip(replaced).enumerate() {
        assert!(a == &b, "retained picture differs at sample {i}");
        assert!(a != &reference[i], "sample {i} missing header picture");
    }
    assert_eq!(reference.len(), 5);
    assert_eq!(echo.len(), reference.len());
    for (i, (a, b)) in reference.iter().zip(echo).enumerate() {
        assert!(a == &b, "scroll report changed sample {i}");
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_trackpad_glide_moves_rows_without_host_calls_on_moving_frames() {
    check_rows(Source::Fling, false, false);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
fn check_rows(source: Source, echo: bool, full: bool) -> Vec<Vec<u8>> {
    rows_with_picture(source, echo, false, full, false)
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_page_with_an_empty_slot_keeps_its_child_bindings_through_refills() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Reserved);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Reserved);
    assert_eq!(actual.len(), 5);
    assert!(expected == actual);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_slot_that_shows_nothing_yet_lets_new_rows_enter_without_hosting_the_page_again() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Vacant);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Vacant);
    assert_eq!(actual.len(), 5);
    assert!(expected == actual);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn portraits_of_new_rows_enter_while_they_wait_and_when_they_arrive_without_hosting_the_page_again() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Portraits);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Portraits);
    assert_eq!(actual.len(), 5);
    assert!(expected == actual);
    let holds = |shot: &[u8], colors: [[u8; 4]; 2]| shot.chunks_exact(4).any(|pixel| colors.iter().any(|color| pixel == color));
    assert!(actual.iter().all(|shot| holds(shot, [[10, 20, 30, 255], [30, 20, 10, 255]])), "portraits that are there");
    assert!(actual.iter().all(|shot| holds(shot, [[7, 109, 66, 255], [66, 109, 7, 255]])), "placeholders of portraits that wait");
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn arriving_pictures_in_a_fling_do_not_cancel_the_refill() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Arriving);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Arriving);
    assert_eq!(actual.len(), 5);
    assert!(expected == actual);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[derive(Clone, Copy, PartialEq)]
enum RowBinding { Plain, Linked, Reserved, Vacant, Portraits, Arriving, Photo, Resized, Hosted, Mounted, Icon, Vector, Button, Ring, Sparks, Frames(bool), Cold, Bare, Beside(bool), Redraw { night: bool, refresh: bool } }

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_scroll_refill_leaves_a_future_display_link_asleep_until_due() {
    let linked = scroll_rows(Source::Wheel, false, false, false, false, RowBinding::Linked);
    assert!(linked == check_rows(Source::Wheel, false, false));
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn decoded_frames_enter_new_rows_without_hosting_the_page_again() {
    for dark in [false, true] {
        let run = |full| scroll_rows(Source::Drag, false, false, full, false, RowBinding::Frames(dark));
        let expected = run(true);
        let actual = run(false);
        assert_eq!(actual.len(), 5);
        assert!(expected == actual);
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn frames_that_are_not_decoded_yet_enter_new_rows_without_hosting_the_page_again() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Cold);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Cold);
    assert_eq!(actual.len(), 5);
    assert!(expected == actual);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn unrelated_frames_keep_the_covered_wheel_and_flight_off_the_page() {
    for source in [Source::Wheel, Source::Drag] {
        for night in [false, true] {
            let run = |refresh| scroll_rows(source, false, false, false, false, RowBinding::Redraw { night, refresh });
            let plain = run(false);
            let refreshed = run(true);
            assert_eq!(plain.len(), 6);
            assert!(plain == refreshed);
        }
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_page_with_repeated_media_places_rows_without_requesting_the_image_again() {
    for binding in [RowBinding::Photo, RowBinding::Icon] {
        let expected = scroll_rows(Source::Drag, false, false, true, false, binding);
        let actual = scroll_rows(Source::Drag, false, false, false, false, binding);
        assert_eq!(actual.len(), 5);
        assert!(expected == actual);
        assert!(actual.iter().all(|shot| shot.chunks_exact(4).any(|p| p == [10, 20, 30, 255] || p == [30, 20, 10, 255])));
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn vectors_buttons_progress_rings_and_particles_enter_a_child_list_in_the_refill() {
    for binding in [RowBinding::Vector, RowBinding::Button, RowBinding::Ring, RowBinding::Sparks] {
        let expected = scroll_rows(Source::Drag, false, false, true, false, binding);
        let actual = scroll_rows(Source::Drag, false, false, false, false, binding);
        assert_eq!(actual.len(), 5);
        assert!(expected == actual);
        assert!(actual.iter().any(|shot| shot.chunks_exact(4).any(|p| p == [7, 109, 66, 255] || p == [66, 109, 7, 255])));
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_list_without_a_scroll_bar_flies_like_one_with_a_bar() {
    for source in [Source::Drag, Source::Fling] {
        let [barred, bare] = [RowBinding::Plain, RowBinding::Bare].map(|binding| scroll_rows(source, false, false, false, false, binding));
        assert!(!bare.is_empty() && bare.len() == barred.len());
        for (bare, barred) in bare.iter().zip(&barred) {
            let width = bare.len() / 1600;
            for (bare, barred) in bare.chunks_exact(width).zip(barred.chunks_exact(width)) {
                assert!(bare[..width * 340 / 360] == barred[..width * 340 / 360]);
            }
        }
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_list_beside_another_list_that_shows_its_bar_flies() {
    for source in [Source::Drag, Source::Fling] {
        for bare in [false, true] {
            assert!(!scroll_rows(source, false, false, false, false, RowBinding::Beside(bare)).is_empty());
        }
    }
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_page_with_a_bound_child_can_place_the_row_containing_it() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Hosted);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Hosted);
    assert!(expected == actual);
    assert!(actual.iter().any(|shot| shot.chunks_exact(4).any(|p| p == [26, 43, 60, 255] || p == [60, 43, 26, 255])));
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_new_row_with_a_view_that_the_app_has_to_mount_hosts_the_page_once() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Mounted);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Mounted);
    assert!(expected == actual);
    assert!(actual.iter().any(|shot| shot.chunks_exact(4).any(|p| p == [26, 43, 60, 255] || p == [60, 43, 26, 255])));
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
#[test]
fn a_page_with_a_resized_picture_requests_the_new_size_on_entry() {
    let expected = scroll_rows(Source::Drag, false, false, true, false, RowBinding::Resized);
    let actual = scroll_rows(Source::Drag, false, false, false, false, RowBinding::Resized);
    assert!(expected == actual);
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
fn rows_with_picture(source: Source, echo: bool, picture: bool, full: bool, busy: bool) -> Vec<Vec<u8>> {
    scroll_rows(source, echo, picture, full, busy, RowBinding::Plain)
}

#[cfg(all(test, feature = "capture", feature = "desktop"))]
fn scroll_rows(source: Source, echo: bool, picture: bool, full: bool, busy: bool, binding: RowBinding) -> Vec<Vec<u8>> {
    use crate::desktop::media::{self, named_pictures::{HostPicture, RegisteredAsset, loom_host_page_image_source, loom_host_page_image_versions}};
    use safer_ffi::prelude::char_p;
    use gpui::{ScrollSource, TouchPhase};
    use super::{TEST_TIME, capture_context, forget, install_hooks, screen, loom_host_page_begin, loom_host_page_place};
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, ScrollDelta, ScrollEvent, point, px, size};
    thread_local! {
        static ROOT: Cell<u64> = const { Cell::new(0) };
        static PAGE: Cell<u64> = const { Cell::new(0) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static FULL: Cell<bool> = const { Cell::new(false) };
        static BUSY: Cell<bool> = const { Cell::new(false) };
        static CHILD: Cell<u64> = const { Cell::new(0) };
        static SIDE: Cell<u64> = const { Cell::new(0) };
        static BADGE: Cell<u32> = const { Cell::new(0) };
        static LOOKUPS: Cell<usize> = const { Cell::new(0) };
        static RESERVED: Cell<bool> = const { Cell::new(false) };
        static MOUNTS: Cell<bool> = const { Cell::new(false) };
        static PHOTO: Cell<u32> = const { Cell::new(0) };
        static INSET: Cell<f32> = const { Cell::new(0.) };
        static ECHO: Cell<bool> = const { Cell::new(false) };
        static SUM: Cell<f32> = const { Cell::new(0.) };
        static WHEELS: Cell<usize> = const { Cell::new(0) };
    }
    extern "C" fn version(_: char_p::Raw) -> RegisteredAsset { RegisteredAsset { version: 1, handle: 0 } }
    extern "C" fn answer(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32, _: u64) -> HostPicture {
        LOOKUPS.set(LOOKUPS.get() + 1);
        if BADGE.get() == 0 { return HostPicture { miss: 1, ..HostPicture::default() }; }
        HostPicture { id: BADGE.get(), registered: true, width: 24., height: 24., ..HostPicture::default() }
    }
    extern "C" fn portrait(_: char_p::Raw, _: char_p::Raw, width: f64, _: f64, scale: f64, _: u32, source: u64) -> HostPicture {
        if scale == 0. || width == 24. { return HostPicture { miss: 1, ..HostPicture::default() }; }
        let asked = HostPicture { source, is_hosted: true, ..HostPicture::default() };
        if width == 41. || width == 42. && TEST_TIME.get().unwrap() > 1.6 { return HostPicture { id: BADGE.get(), width: 24., height: 24., ..asked }; }
        HostPicture { has_tint: true, fallback_tint: 0x076d42ff, ..asked }
    }
    extern "C" fn called() { CALLS.set(CALLS.get() + 1); }
    extern "C" fn ignored() {}
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) { called(); }
    extern "C" fn key(_: u32, _: u32, _: u32) { called(); }
    fn packet(dy: f32, width: f64, height: f64, measure_buttons: bool) -> Vec<u8> {
        let list = |items: Vec<Vec<u8>>| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
        let number = |value: f64| [vec![4], value.to_le_bytes().to_vec()].concat();
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let settings = list(vec![number(width), number(height), number(TEST_TIME.get().unwrap()), number(1.), number(1.), int(16 | 4096), vec![0], int(0)]);
        let moves = if dy == 0. { Vec::new() } else {
            let scroll = loom_bridge::with_page_snapshot(PAGE.get(), |s| {
                (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
            }).flatten().unwrap();
            vec![list(vec![int(scroll as i64), number(-f64::from(dy))])]
        };
        let sizes = if measure_buttons {
            (1..=200).flat_map(|row| [16., 0.].map(|width| {
                list(vec![int(0), int(6 * row + 1), b"\x05\x02\0\0\0Go".to_vec(), int(1), number(width), number(width), number(16.), vec![2]])
            })).collect()
        } else if BADGE.get() != 0 && dy == 0. {
            vec![list(vec![int(1), b"\x05\x08\0\0\0reaction".to_vec(), number(24.), number(24.)])]
        } else { Vec::new() };
        [b"LPI1".to_vec(), list(vec![settings, list(sizes), list(vec![]), list(moves)])].concat()
    }
    extern "C" fn wheel(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) {
        called();
        let change = packet(dy, 360., 800., false);
        let answer = loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len());
        if answer.state == 0 {
            WHEELS.set(WHEELS.get() + 1);
            SUM.set(SUM.get() - dy);
            if BUSY.get() && flight::releasing() {
                super::redraw_from_host(51);
                super::panes::loom_host_redraw_window(super::panes::current(), Default::default(), 51);
                assert!(super::PENDING.with_borrow(|p| p.updates && !p.redraw && !p.redraw_alone));
            }
        }
    }
    extern "C" fn draw(w: f32, h: f32, scale: f32, _: f64) {
        called();
        loom_host_page_begin();
        let is_wanted = !MOUNTS.get() || loom_bridge::with_page_snapshot(PAGE.get(), |s| {
            loom_render::page_paint::PagePaint::new(s.session).presented_media(s.layout, s.display).flatten().any(|(_, slot)| slot.source == "card")
        }) == Some(true);
        if CHILD.get() != 0 && is_wanted {
            let slot = std::ffi::CString::new(format!("\u{1f}{}:card", PAGE.get())).unwrap();
            assert!(super::loom_host_page_child(slot.as_c_str().into(), CHILD.get(), 0, false));
        }
        super::loom_host_page_child(c"body".into(), PAGE.get(), 0, false);
        if RESERVED.get() {
            assert!(super::loom_host_page_child(c"reserved".into(), 0, 0, false));
        }
        loom_host_page_place(ROOT.get(), w, h, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
        if SIDE.get() != 0 {
            loom_host_page_place(SIDE.get(), 60., 90., scale, 220., 30., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
        }
        if PHOTO.get() != 0 {
            let (x, y, side) = (200. + INSET.get(), 3. + INSET.get(), 24. - 2. * INSET.get());
            media::loom_image_paint(PHOTO.get(), 0., x, y, side, side, x, y, side, side, 12., 12., 12., 12., 0, 1., 1., None);
        }
    }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    crate::desktop::surface::recycle();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    let source_text = r##"ScrollView { List {
        for i in range(200) key i {
            HStack(spacing: 0) {
                Rect().fill("#00ff00").frame(width: 40, height: 24)
                Rect().fill("#0000ff").frame(width: 40, height: 24)
                Rect().fill("#ff0000").frame(width: 40, height: 24)
            }.frame(width: 360, height: 72).background(i % 2 == 0 ? "#ffffff" : "#eeeeee")
        }
    } }.frame(width: 360, height: 800)"##;
    let photo = matches!(binding, RowBinding::Photo | RowBinding::Resized | RowBinding::Icon);
    let source_text = if photo {
        BADGE.set(media::loom_image_create());
        assert!(media::show_snapshot(BADGE.get(), 24, 24, [10, 20, 30, 255].repeat(24 * 24)));
        loom_host_page_image_versions(Some(version));
        loom_host_page_image_source(Some(answer));
        let width = if binding == RowBinding::Resized { "(i < 24 ? 24 : 20)" } else { "24" };
        let kind = if binding == RowBinding::Icon { "Image" } else { "Media" };
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40"##, &format!(r#"{kind}("reaction").frame(width: {width}"#))
    } else if binding == RowBinding::Vacant {
        loom_host_page_image_versions(Some(version));
        loom_host_page_image_source(Some(answer));
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##, r#"Media("slot.portrait").frame(width: 40, height: 24)"#)
    } else if binding == RowBinding::Portraits {
        BADGE.set(media::loom_image_create());
        assert!(media::show_snapshot(BADGE.get(), 24, 24, [10, 20, 30, 255].repeat(24 * 24)));
        loom_host_page_image_source(Some(portrait));
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##, r#"Media("portrait:\(i)").frame(width: 40 + i % 3, height: 24)"#)
    } else if let RowBinding::Frames(dark) = binding {
        let rows = source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##, &format!(r#"Media("frames:badge{full}{dark}:loop:rate=30:tint").frame(width: 40, height: 24)"#));
        if dark { rows.replace("#ffffff", "#101820").replace("#eeeeee", "#212933") } else { rows }
    } else if binding == RowBinding::Cold {
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##, r#"Media("frames:cold:loop:rate=30:tint").frame(width: 40, height: 24)"#)
    } else if binding == RowBinding::Vector {
        source_text.replace(r##"Rect().fill("#0000ff")"##,
            r##"Svg("""<svg width="40" height="24"><path d="M0 0 H20 V24 H0Z" fill="#076d42"/></svg>""")"##)
    } else if binding == RowBinding::Button {
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##,
            r##"Button("Go").frame(width: 40, height: 24).background("#076d42")"##)
    } else if binding == RowBinding::Ring {
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##,
            r##"if i == 22 { InfiniteProgress(nil, lineWidth: 4).color("#076d42").frame(width: 24, height: 24) }"##)
    } else if binding == RowBinding::Sparks {
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##,
            r##"if i == 22 { Particles(birthRate: 60, lifetime: 2, velocity: 0, scale: 4, color: "#076d42", colors: ["#076d42", "#076d42"]).frame(width: 24, height: 24) }"##)
    } else if matches!(binding, RowBinding::Hosted | RowBinding::Mounted) {
        source_text.replace(r##"Rect().fill("#0000ff").frame(width: 40, height: 24)"##, &format!(r#"if i == {} {{ Media("card").frame(width: 24, height: 24) }}"#, if binding == RowBinding::Mounted { 35 } else { 22 }))
    } else if matches!(binding, RowBinding::Bare | RowBinding::Beside(true)) {
        source_text.replace("} }.frame(width: 360, height: 800)", "} }.scrollIndicators(visible: false).frame(width: 360, height: 800)")
    } else if matches!(binding, RowBinding::Redraw { night: true, .. }) {
        source_text.replace("#ffffff", "#121921").replace("#eeeeee", "#192634")
    } else { source_text.to_owned() };
    let doc = loom_compiler::compile(&source_text, &options).unwrap().document.encoded().unwrap();
    TEST_TIME.set(Some(1.));
    let config = packet(0., 360., 800., binding == RowBinding::Button);
    let page = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
    assert_eq!(page.state, 0);
    assert_eq!(loom_bridge::loom_page_advance(page.id, config.as_ptr(), config.len()).state, 0);
    let body = loom_compiler::compile(r#"Media("body").frame(width: 360, height: 800)"#, &options).unwrap().document.encoded().unwrap();
    let root = loom_bridge::loom_page_open(body.as_ptr(), body.len(), 2, config.as_ptr(), config.len());
    assert_eq!(root.state, 0);
    assert_eq!(loom_bridge::loom_page_advance(root.id, config.as_ptr(), config.len()).state, 0);
    MOUNTS.set(binding == RowBinding::Mounted);
    if MOUNTS.get() { loom_host_page_image_source(Some(portrait)); }
    if matches!(binding, RowBinding::Hosted | RowBinding::Mounted) {
        let doc = loom_compiler::compile(r##"Rect().fill("#1a2b3c").frame(width: 24, height: 24)"##, &options).unwrap().document.encoded().unwrap();
        let config = packet(0., 24., 24., false);
        let child = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
        assert_eq!(child.state, 0);
        assert_eq!(loom_bridge::loom_page_advance(child.id, config.as_ptr(), config.len()).state, 0);
        CHILD.set(child.id);
    }
    if matches!(binding, RowBinding::Beside(_)) {
        let doc = loom_compiler::compile(r##"ScrollView { Rect().fill("#335577").frame(width: 60, height: 900) }.frame(width: 60, height: 90)"##, &options).unwrap().document.encoded().unwrap();
        let config = packet(0., 60., 90., false);
        let side = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
        assert_eq!(side.state, 0);
        assert_eq!(loom_bridge::loom_page_advance(side.id, config.as_ptr(), config.len()).state, 0);
        PAGE.set(side.id);
        let moved = packet(-40., 60., 90., false);
        assert_eq!(loom_bridge::loom_page_advance(side.id, moved.as_ptr(), moved.len()).state, 0);
        SIDE.set(side.id);
    }
    RESERVED.set(binding == RowBinding::Reserved);
    FULL.set(full);
    BUSY.set(busy);
    ECHO.set(echo);
    let arrived = [21, 40, 61, 255];
    if picture {
        PHOTO.set(media::loom_image_create());
        INSET.set(0.);
        if echo { assert!(media::show_snapshot(PHOTO.get(), 1, 1, vec![0; 4])); }
        else { assert!(media::show_snapshot(PHOTO.get(), 24, 24, arrived.repeat(24 * 24))); }
    }
    WHEELS.set(0);
    SUM.set(0.);
    let mut pictures = Vec::new();
    ROOT.set(root.id);
    PAGE.set(page.id);
    install_hooks(draw, mouse, wheel, key);
    crate::desktop::idle::observe(called);
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        if binding == RowBinding::Linked {
            super::loom_host_link(1.);
            super::settle(window, cx);
        }
    }).unwrap();
    if photo { assert!(LOOKUPS.take() > 0); }
    if matches!(binding, RowBinding::Frames(_)) {
        for _ in 0..2 {
            media::frame_pictures::answer_two_frames();
            cx.update_window(handle, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            }).unwrap();
        }
    }
    extern "C" fn glide(x: f32, y: f32, dx: f32, dy: f32) -> bool {
        if dy != 0. {
            wheel(x, y, dx, dy, true, 0);
            if FULL.get() { loom_host_page_begin(); }
            if ECHO.get() {
                super::redraw_from_host(51);
                super::redraw_alone();
            }
        }
        dy != 0.
    }
    extern "C" fn lift(_: f64, _: f64, _: super::LoomScrollState) -> bool {
        if BUSY.get() { super::redraw_from_host(51); }
        false
    }
    let at = point(px(160.), px(400.));
    let bare = matches!(binding, RowBinding::Bare | RowBinding::Beside(_));
    let dragging = source != Source::Wheel;
    let redraw = matches!(binding, RowBinding::Redraw { refresh: true, .. });
    let compare = matches!(binding, RowBinding::Redraw { .. });
    let trackpad = source == Source::Fling;
    if trackpad { super::GLIDES_AFTER_LIFT.set(Some(true)); }
    let frames: u32 = if dragging { 45 } else if compare { 125 } else { 1700 };
    if dragging {
        super::STEP.set(Some(glide));
        super::LIFT.set(Some(lift));
    }
    if !dragging {
        frame_log::system::open(true);
        frame_log::moving(frame_log::Work::Momentum);
    }
    for n in 1..=frames {
        if dragging { cx.advance_clock(Duration::from_millis(2)); }
        TEST_TIME.set(Some(1. + f64::from(n) / 120.));
        CALLS.set(0);
        cx.update_window(handle, |_, window, cx| {
            let mut event = ScrollEvent {
                position: at, delta: ScrollDelta::Pixels(point(px(0.), px(-8.))),
                ..Default::default()
            };
            if dragging {
                if n == 1 { event.touch_phase = TouchPhase::Started; }
                if !trackpad { event.source = ScrollSource::Touch; }
            }
            if !dragging && busy && n <= 100 {
                super::redraw_from_host(108);
                super::settle(window, cx);
            }
            let refresh = !dragging && redraw && n == 101;
            let before = WHEELS.get();
            if refresh { STAGING.set(true); }
            window.dispatch_event(PlatformInput::Scroll(event), cx);
            if refresh {
                super::restage(window, cx);
                assert_eq!(WHEELS.get(), before);
            }
            window.refresh();
            window.draw(cx).clear(cx);
            if !dragging && (matches!(n, 1 | 25 | 50 | 75 | 100) || compare && n == 101) {
                pictures.push(window.render_to_image().unwrap().into_bytes());
            }
            if dragging && n == 1 { return; }
            let offset = SHOWN.with_borrow(|s| { let scene = &s.as_ref()?.scene; if bare { Some(scene.scroll_at(at)?[0]) } else { scene.indicator_offset() } });
            assert_eq!(offset, Some(f64::from(n) * 8.), "event {n}, {} moves, sum {}, calls {}", WHEELS.get(), SUM.get(), CALLS.get());
            assert_eq!(CALLS.get(), usize::from(refresh), "synchronous calls on frame {n}");
        }).unwrap();
        cx.run_until_parked();
        if !dragging && n == 100 {
            use frame_log::{Work, total};
            assert_eq!(total(Work::Presented), 100);
            assert_eq!(total(Work::Frame), if busy { total(Work::Refill) } else { 0 });
            assert_eq!(total(Work::Staged), total(Work::Refill));
            assert_eq!(total(Work::Placed), total(Work::Refill));
            assert_eq!(total(Work::Gathered), if busy { 100 } else { 0 });
            assert_eq!(total(Work::Refill), 4);
            if binding == RowBinding::Linked {
                assert_eq!(super::LINKED.get(), Some(2. - super::EARLY));
                assert!(super::LINK_TASK.with_borrow(Option::is_some));
                assert_eq!(total(Work::Wake), 0);
                assert_eq!(total(Work::Pace), 0);
                continue;
            }
            frame_log::rested();
            frame_log::system::open(false);
        }
        if binding == RowBinding::Linked && n == 200 {
            assert_eq!(frame_log::total(frame_log::Work::Frame), 1);
            assert_eq!(super::LINKED.get(), None);
            assert!(super::LINK_TASK.with_borrow(Option::is_none));
            frame_log::rested();
            frame_log::system::open(false);
        }
    }
    if dragging {
        assert!(WHEELS.get() >= 2);
        frame_log::system::open(true);
        cx.update_window(handle, |_, window, cx| {
            if busy {
                let held = HELD.take();
                super::redraw_from_host(73);
                super::settle(window, cx);
                HELD.set(held);
                assert!(STAGING.get() && super::BATCHED.get());
            }
            super::scroll_event(&ScrollEvent { position: at, source: if trackpad { ScrollSource::default() } else { ScrollSource::Touch }, touch_phase: TouchPhase::Ended, delta: ScrollDelta::Pixels(Default::default()), ..Default::default() }, window, cx);
        }).unwrap();
        let motion = flight::FLIGHT.get().unwrap();
        let released = TEST_TIME.get().unwrap();
        let before = WHEELS.get();
        let unchanged = super::super::surface::snapshot().unchanged;
        let mut painted = 0;
        let mut split = 0;
        let mut outrun_steps = 0_u32;
        while flight::FLIGHT.get().is_some() {
            painted += 1;
            assert!(painted < 200);
            let time = released + f64::from(painted) / 90.;
            TEST_TIME.set(Some(time));
            CALLS.set(0);
            let counted = (matches!(binding, RowBinding::Frames(_)) && painted <= 100)
                .then(|| (frame_log::total(frame_log::Work::Refill), frame_log::total(frame_log::Work::Scene)));
            cx.update_window(handle, |_, window, cx| {
                if busy {
                    if picture {
                        let inset = if painted % 2 == 0 && painted % 25 != 0 { 2. } else { 0. };
                        let by = inset - INSET.replace(inset);
                        let bgra = if inset > 0. { [25, 5, 90, 255] } else { [61, 40, 21, 255] }.repeat(24 * 24);
                        assert!(media::push_rows(PHOTO.get(), 24, 24, 96, Some(bgra.as_slice().into()), true, by, by, -2. * by, -2. * by), "image {painted}");
                    }
                    for reason in [51, 52, 59, 64, 71, 72, if painted % 2 == 0 { 302 } else { 73 }, 74, 75, 107, 108, 109, 110] {
                        super::redraw_from_host(reason);
                        super::panes::loom_host_redraw_window(super::panes::current(), Default::default(), reason);
                    }
                    super::wake_from_host(1. / 60., 103);
                    super::settle(window, cx);
                } else if binding == RowBinding::Arriving {
                    super::redraw_from_host(ASYNC_PICTURE);
                    super::settle(window, cx);
                }
                if redraw && painted == 101 {
                    let before = WHEELS.get();
                    super::restage(window, cx);
                    assert_eq!(WHEELS.get(), before);
                } else {
                    super::turn_scene(window, cx);
                }
                if NEXT.with_borrow(Option::is_some) {
                    window.draw(cx).clear(cx);
                }
                if matches!(painted, 1 | 25 | 50 | 75 | 100) || compare && painted == 101 {
                    pictures.push(window.render_to_image().unwrap().into_bytes());
                }
                let expected = motion.position_at(time);
                let shown = SHOWN.with_borrow(|s| Some(s.as_ref()?.scene.scroll_at(at)?[0]));
                assert_eq!(shown, Some(expected), "fling frame {painted}");
                assert_eq!(CALLS.get(), usize::from(redraw && painted == 101), "synchronous calls on fling frame {painted}");
            }).unwrap();
            assert_eq!(CALLS.get(), usize::from(redraw && painted == 101), "calls before queued delivery on frame {painted}");
            cx.run_until_parked();
            if let Some((refills, scenes)) = counted {
                match (refills, frame_log::total(frame_log::Work::Refill)) {
                    (3, 4) => assert!(motion.speed_at(time) * 0.28 > 800., "the list outruns its view at {time}"),
                    (4, 4) => {
                        assert_eq!(frame_log::total(frame_log::Work::Scene), scenes, "no picture turns while none may start, at {time}");
                        outrun_steps += 1;
                    }
                    _ => {}
                }
            }
            if let Some(advanced) = flight::FLIGHT.get().filter(|f| f.placing.is_some()) {
                if busy { assert!(advanced.pending); }
                assert!(NEXT.with_borrow(Option::is_none));
                split += 1;
            }
            if bare && !trackpad && painted == 100 {
                assert!((7..=12).contains(&frame_log::total(frame_log::Work::Refill)));
            } else if !trackpad && painted == 100 {
                assert!(split > 0);
                use frame_log::{Work, total};
                assert_eq!(total(Work::Presented), 100);
                assert_eq!(total(Work::Refill), 7);
                const PICTURES: u32 = 18;
                const TURNS_WHILE_OUTRUN: u32 = 1;
                if matches!(binding, RowBinding::Frames(_)) { assert!(f64::from(outrun_steps) / 90. > 0.1, "{outrun_steps}"); }
                assert_eq!(total(Work::Frame), if full || busy { total(Work::Refill) } else { u32::from(binding == RowBinding::Mounted) });
                assert_eq!(total(Work::Staged), total(Work::Refill));
                assert_eq!(total(Work::Placed), total(Work::Refill));
                assert_eq!(total(Work::Scene), match binding { RowBinding::Ring => 26, RowBinding::Sparks => 21, RowBinding::Frames(_) => 274 - PICTURES * TURNS_WHILE_OUTRUN, _ => 14 });
                assert_eq!(total(Work::Redraw), if echo { 7 } else { 0 });
                assert_eq!(total(Work::Window), if echo { 7 } else { 0 });
                assert_eq!(total(Work::Replaced), if echo && picture { 100 } else { 0 });
                assert_eq!(total(Work::Gathered), if busy { 2702 } else if binding == RowBinding::Arriving { 100 } else { 0 });
                assert_eq!(total(Work::Queued), 0);
            }
        }
        if binding == RowBinding::Arriving {
            assert!(super::PENDING.with_borrow(|p| p.redraw_alone) || STAGING.get());
        }
        frame_log::system::open(false);
        if trackpad {
            assert!(painted > 10);
            assert!((1..painted as usize / 2).contains(&(WHEELS.get() - before)));
        } else {
            assert!(painted > 100);
            if binding == RowBinding::Plain && !busy && !full && !echo && !picture {
                assert_eq!(super::super::surface::snapshot().unchanged - unchanged, 2);
            }
            assert!((2..20).contains(&(WHEELS.get() - before)));
        }
        assert!((f64::from(SUM.get()) - motion.position_at(released + 5.)).abs() < 0.01);
        super::LIFT.set(None);
        super::STEP.set(None);
    } else {
        cx.advance_clock(Duration::from_millis(125));
        cx.run_until_parked();
        assert_eq!(SUM.get(), if compare { 1000. } else { 13600. });
        assert!((2..120).contains(&WHEELS.get()), "row requests {}", WHEELS.get());
    }
    crate::desktop::idle::observe(ignored);
    assert!(loom_bridge::loom_bridge_free(page.id) && loom_bridge::loom_bridge_free(root.id));
    if SIDE.get() != 0 { assert!(loom_bridge::loom_bridge_free(SIDE.take())); }
    if CHILD.get() != 0 { assert!(loom_bridge::loom_bridge_free(CHILD.take())); }
    if picture { media::loom_image_close(PHOTO.take()); }
    if photo || matches!(binding, RowBinding::Vacant | RowBinding::Portraits | RowBinding::Mounted) {
        loom_host_page_image_source(None);
        loom_host_page_image_versions(None);
    }
    if binding == RowBinding::Portraits { media::loom_image_close(BADGE.take()); }
    if photo {
        media::loom_image_close(BADGE.take());
        assert_eq!(LOOKUPS.take(), usize::from(binding == RowBinding::Resized));
    }
    TEST_TIME.set(None);
    forget();
    pictures
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn applying_a_held_drag_in_a_frame_does_not_ask_for_a_second_frame() {
    use super::{PENDING, capture_context, forget, install_hooks, loom_host_redraw, screen};
    use gpui::{AnyWindowHandle, AppContext, point, px, size};
    thread_local! { static CALLS: Cell<(usize, usize)> = const { Cell::new((0, 0)) }; }
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {
        CALLS.set((CALLS.get().0 + 1, CALLS.get().1));
    }
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {
        CALLS.set((CALLS.get().0, CALLS.get().1 + 1));
        loom_host_redraw();
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    forget();
    install_hooks(frame, mouse, scroll, key);
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        CALLS.set((0, 0));
        let change = Change { at: point(px(80.), px(80.)), dy: 5., source: Source::Drag, pending: false, pictures: false, last: cx.background_executor().now() };
        HELD.set(Some(change));
        super::restage(window, cx);
        assert_eq!(CALLS.get(), (1, 1));
        assert!(!PENDING.with_borrow(|p| p.redraw));
        assert!(!STAGING.get());
        HELD.set(Some(change));
        flush();
        assert!(PENDING.with_borrow(|p| p.redraw));
    }).unwrap();
    forget();
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn a_press_stops_the_held_glide_and_its_late_trackpad_steps() {
    use super::{TEST_TIME, capture_context, forget, install_hooks, screen};
    use gpui::{AnyWindowHandle, AppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, point, px, size};
    use std::cell::RefCell;
    thread_local! { static MOVES: RefCell<Vec<(bool, f32)>> = RefCell::default(); }
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) { MOVES.with_borrow_mut(|m| m.push((false, dy))); }
    extern "C" fn glide(_: f32, _: f32, _: f32, dy: f32) -> bool {
        MOVES.with_borrow_mut(|m| m.push((true, dy)));
        dy != 0.
    }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    install_hooks(frame, mouse, scroll, key);
    super::STEP.set(Some(glide));
    super::GLIDES_AFTER_LIFT.set(Some(false));
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        let position = point(px(80.), px(80.));
        let button = MouseButton::Left;
        let pixels = |dy| ScrollDelta::Pixels(point(px(0.), px(dy)));
        let event = |touch_phase, delta| PlatformInput::Scroll(ScrollEvent { position, touch_phase, delta, ..Default::default() });
        for (time, phase, delta, expected) in [
            (1.06, TouchPhase::Moved, pixels(4.), None),
            (1.06, TouchPhase::Started, pixels(-1.), Some((false, -1.))),
            (1.06, TouchPhase::Moved, ScrollDelta::Lines(point(0., 1.)), Some((false, 40.))),
            (1.27, TouchPhase::Moved, pixels(3.), Some((false, 3.))),
        ] {
            TEST_TIME.set(Some(1.05));
            MOMENTUM.set(super::Momentum::Moves(1.));
            HELD.set(Some(Change { at: position, dy: 5., source: Source::Glide, pending: false, pictures: false, last: cx.background_executor().now() }));
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count: 1, ..Default::default() }), cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, click_count: 1, ..Default::default() }), cx);
            assert_eq!(MOVES.take(), [(true, 5.), (true, 0.)]);
            TEST_TIME.set(Some(time));
            window.dispatch_event(event(phase, delta), cx);
            flush();
            super::wheel::flush();
            assert_eq!(MOVES.take(), expected.as_slice(), "trackpad input after a stopped glide at {time}");
        }
    }).unwrap();
    super::STEP.set(None);
    TEST_TIME.set(None);
    forget();
}

#[cfg(test)]
pub(super) fn hold(last: std::time::Instant) {
    HELD.set(Some(Change { at: Default::default(), dy: 0., source: Source::Drag, pending: false, pictures: false, last }));
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn rust_only_pace_and_clips_do_not_cancel_held_scroll_or_call_swift() {
    use super::{PENDING, capture_context, forget, screen};
    use gpui::{AnyWindowHandle, AppContext, point, px, size};
    forget();
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.update_window(handle, |_, window, cx| {
        let change = Change {
            at: point(px(80.), px(80.)),
            dy: 5.,
            source: Source::Drag,
            pending: false,
            pictures: false,
            last: cx.background_executor().now(),
        };
        HELD.set(Some(change));
        assert!(gather(51));
        assert!(gather(132));
        assert!(gather(67));
        assert!(gather(140));
        let after = HELD.get().unwrap();
        assert!(!after.pending);
        assert!(!after.pictures);
        assert!(gather(59));
        assert!(HELD.get().unwrap().pictures);
        assert!(gather_without_cancel());
        assert!(!HELD.get().unwrap().pending);
        assert!(gather(71));
        assert!(HELD.get().unwrap().pending);
        PENDING.with_borrow_mut(|p| p.pace_wait = false);
        super::pace_window(0.05, false);
        assert!(!PENDING.with_borrow(|p| p.pace_wait));
        super::pace_window(0.05, true);
        assert!(PENDING.with_borrow(|p| p.pace_wait));
        let _ = window;
    }).unwrap();
    forget();
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn scroll_report_and_window_input_keep_scroll_only_and_suppress_noise_during_scroll() {
    use super::{PENDING, capture_context, forget, screen};
    use gpui::{AnyWindowHandle, AppContext, point, px, size};
    forget();
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    cx.update_window(handle, |_, _, cx| {
        assert!(super::requested(51, true));
        assert!(PENDING.with_borrow(|p| p.updates && p.scroll_only && !p.redraw && !p.redraw_alone));
        assert!(super::requested(272, true));
        assert!(PENDING.with_borrow(|p| p.updates && p.scroll_only && !p.redraw && !p.redraw_alone));
        assert!(super::requested(71, true));
        assert!(PENDING.with_borrow(|p| p.updates && !p.scroll_only));
        PENDING.take();
        let change = Change {
            at: point(px(80.), px(80.)),
            dy: 5.,
            source: Source::Drag,
            pending: false,
            pictures: false,
            last: cx.background_executor().now(),
        };
        HELD.set(Some(change));
        assert!(gather(51));
        assert!(gather(272));
        assert!(gather(132));
        assert!(gather(67));
        assert!(gather(140));
        let after = HELD.get().unwrap();
        assert!(!after.pending && !after.pictures);
        assert!(gather(59));
        let after = HELD.get().unwrap();
        assert!(!after.pending && after.pictures);
        HELD.set(Some(Change { dy: 0., ..after }));
        flush();
        assert!(PENDING.with_borrow(|p| p.updates && p.scroll_only && !p.redraw && !p.redraw_alone));
    }).unwrap();
    forget();
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn flight_turn_miss_and_short_rust_page_wait_stay_on_rust_refill() {
    use super::{
        NEXT, PENDING, RUST_PAGE, STAGED_AT, TEST_TIME, capture_context, forget, install_hooks,
        loom_host_page_begin, loom_host_page_place, screen,
    };
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px, size};
    thread_local! {
        static PAGE: Cell<u64> = const { Cell::new(0) };
        static FRAMES: Cell<usize> = const { Cell::new(0) };
    }
    fn packet(dy: f32) -> Vec<u8> {
        let list = |items: Vec<Vec<u8>>| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
        let number = |value: f64| [vec![4], value.to_le_bytes().to_vec()].concat();
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let settings = list(vec![number(360.), number(800.), number(TEST_TIME.get().unwrap()), number(1.), number(1.), int(16 | 4096), vec![0], int(0)]);
        let moves = if dy == 0. { Vec::new() } else {
            let scroll = loom_bridge::with_page_snapshot(PAGE.get(), |s| {
                (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
            }).flatten().unwrap();
            vec![list(vec![int(scroll as i64), number(-f64::from(dy))])]
        };
        [b"LPI1".to_vec(), list(vec![settings, list(vec![]), list(vec![]), list(moves)])].concat()
    }
    extern "C" fn frame(w: f32, h: f32, scale: f32, _: f64) {
        FRAMES.set(FRAMES.get() + 1);
        loom_host_page_begin();
        loom_host_page_place(PAGE.get(), w, h, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) {
        let change = packet(dy);
        assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        super::redraw_from_host(51);
    }
    extern "C" fn glide(_: f32, _: f32, _: f32, dy: f32) -> bool {
        if dy != 0. {
            let change = packet(dy);
            assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        }
        true
    }
    extern "C" fn lift(_: f64, _: f64, _: super::LoomScrollState) -> bool { false }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    crate::desktop::surface::recycle();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r##"ScrollView { List {
        for i in range(200) key i {
            HStack(spacing: 0) {
                Rect().fill("#00ff00").frame(width: 40, height: 24)
                Rect().fill("#0000ff").frame(width: 40, height: 24)
            }.frame(width: 360, height: 72).background(i % 2 == 0 ? "#ffffff" : "#eeeeee")
        }
    } }.frame(width: 360, height: 800)"##;
    let doc = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    TEST_TIME.set(Some(1.));
    let config = packet(0.);
    let page = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
    assert_eq!(page.state, 0);
    assert_eq!(loom_bridge::loom_page_advance(page.id, config.as_ptr(), config.len()).state, 0);
    PAGE.set(page.id);
    FRAMES.set(0);
    install_hooks(frame, mouse, scroll, key);
    super::STEP.set(Some(glide));
    super::LIFT.set(Some(lift));
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    let at = point(px(180.), px(400.));
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(FRAMES.get() >= 1);
    }).unwrap();
    for (t, phase, dy) in [(1.01, TouchPhase::Started, -20.), (1.02, TouchPhase::Moved, -80.), (1.03, TouchPhase::Moved, -80.)] {
        cx.advance_clock(Duration::from_millis(10));
        TEST_TIME.set(Some(t));
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position: at,
                source: ScrollSource::Touch,
                touch_phase: phase,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            }), cx);
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
    }
    cx.advance_clock(Duration::from_millis(10));
    TEST_TIME.set(Some(1.04));
    cx.update_window(handle, |_, window, cx| {
        super::scroll_event(&ScrollEvent {
            position: at,
            source: ScrollSource::Touch,
            touch_phase: TouchPhase::Ended,
            delta: ScrollDelta::Pixels(Default::default()),
            ..Default::default()
        }, window, cx);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(flight::FLIGHT.get().is_some());
        assert!(flight::is_pure());
        FRAMES.set(0);
        TEST_TIME.set(Some(1.25));
        super::turn_scene(window, cx);
        assert_eq!(FRAMES.get(), 0, "mid-flight turn miss past prepared must refill in Rust");
        assert!(NEXT.with_borrow(Option::is_some));
        window.draw(cx).clear(cx);
        assert!(flight::FLIGHT.get().is_some());
        assert!(!flight::FLIGHT.get().unwrap().pending);
        loom_bridge::wake_for_every_frame(page.id);
        let covered = 1.26;
        TEST_TIME.set(Some(covered));
        STAGED_AT.set(covered);
        let _ = super::show_rust_page(page.id, |pages| {
            let surface = super::stage::runtime_render::Surface { width: 360., height: 800., scale: 1., effects: false };
            pages.begin();
            pages.draw(page.id, surface).map(|()| true)
        });
        let after = flight::FLIGHT.get().unwrap();
        assert!(!after.pending, "short wait during flight must not set flight.pending");
        assert!(!PENDING.with_borrow(|p| p.redraw || p.redraw_alone));
        RUST_PAGE.with_borrow_mut(|pages| pages.frame());
    }).unwrap();
    assert!(loom_bridge::loom_bridge_free(page.id));
    super::STEP.set(None);
    super::LIFT.set(None);
    TEST_TIME.set(None);
    forget();
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn mid_flight_refills_snap_to_device_pixels_and_replay_rows() {
    use super::{
        NEXT, TEST_TIME, capture_context, forget, install_hooks,
        loom_host_page_begin, loom_host_page_place, screen,
    };
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px, size};
    thread_local! {
        static PAGE: Cell<u64> = const { Cell::new(0) };
    }
    fn packet(dy: f32) -> Vec<u8> {
        let list = |items: Vec<Vec<u8>>| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
        let number = |value: f64| [vec![4], value.to_le_bytes().to_vec()].concat();
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let settings = list(vec![number(360.), number(800.), number(TEST_TIME.get().unwrap()), number(1.), number(1.), int(16 | 4096), vec![0], int(0)]);
        let moves = if dy == 0. { Vec::new() } else {
            let scroll = loom_bridge::with_page_snapshot(PAGE.get(), |s| {
                (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
            }).flatten().unwrap();
            vec![list(vec![int(scroll as i64), number(-f64::from(dy))])]
        };
        [b"LPI1".to_vec(), list(vec![settings, list(vec![]), list(vec![]), list(moves)])].concat()
    }
    extern "C" fn frame(w: f32, h: f32, scale: f32, _: f64) {
        loom_host_page_begin();
        loom_host_page_place(PAGE.get(), w, h, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) {
        let change = packet(dy);
        assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        super::redraw_from_host(51);
    }
    extern "C" fn glide(_: f32, _: f32, _: f32, dy: f32) -> bool {
        if dy != 0. {
            let change = packet(dy);
            assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        }
        true
    }
    extern "C" fn lift(_: f64, _: f64, _: super::LoomScrollState) -> bool { false }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    crate::desktop::surface::recycle();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r##"ScrollView { List {
        for i in range(200) key i {
            VStack(spacing: 0) {
                HStack(spacing: 4) {
                    Rect().fill("#2288ee").frame(width: 40, height: 40)
                    Rect().fill("#334455").frame(width: 120, height: 14)
                    Rect().fill("#44aa66").frame(width: 12, height: 12)
                    Rect().fill("#778899").frame(width: 48, height: 12)
                }.frame(height: 69).fillWidth()
                Rect().fill("#0000001a").frame(height: 1).fillWidth()
            }.frame(width: 360, height: 70).background(i % 2 == 0 ? "#ffffff" : "#eeeeee")
        }
    } }.frame(width: 360, height: 800)"##;
    let doc = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    TEST_TIME.set(Some(1.));
    let config = packet(0.);
    let page = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
    assert_eq!(page.state, 0);
    assert_eq!(loom_bridge::loom_page_advance(page.id, config.as_ptr(), config.len()).state, 0);
    PAGE.set(page.id);
    install_hooks(frame, mouse, scroll, key);
    super::STEP.set(Some(glide));
    super::LIFT.set(Some(lift));
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    let at = point(px(180.), px(400.));
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    }).unwrap();
    for (t, phase, dy) in [(1.01, TouchPhase::Started, -20.3), (1.02, TouchPhase::Moved, -80.4), (1.03, TouchPhase::Moved, -80.3)] {
        cx.advance_clock(Duration::from_millis(10));
        TEST_TIME.set(Some(t));
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position: at,
                source: ScrollSource::Touch,
                touch_phase: phase,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            }), cx);
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
    }
    cx.advance_clock(Duration::from_millis(10));
    TEST_TIME.set(Some(1.04));
    let mut replayed_max = 0usize;
    let mut trace_lines = Vec::new();
    cx.update_window(handle, |_, window, cx| {
        super::scroll_event(&ScrollEvent {
            position: at,
            source: ScrollSource::Touch,
            touch_phase: TouchPhase::Ended,
            delta: ScrollDelta::Pixels(Default::default()),
            ..Default::default()
        }, window, cx);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(flight::FLIGHT.get().is_some());
        frame_log::system::open(true);
        let mut positions = Vec::new();
        for t in [1.08, 1.12, 1.16, 1.22, 1.28, 1.36] {
            TEST_TIME.set(Some(t));
            super::turn_scene(window, cx);
            if NEXT.with_borrow(Option::is_some) {
                window.draw(cx).clear(cx);
            }
            let (turn, ks, cands) = loom_bridge::with_page_snapshot(page.id, |s| {
                s.display.drawing().map(|d| (d.turn(), d.kept_since(d.turn().saturating_sub(1)).len(), d.row_candidates(4).count()))
            }).flatten().unwrap_or((0, 0, 0));
            let kept = super::RUST_PAGE.with_borrow(|p| p.kept_picture(page.id, 0));
            positions.push((t, flight::FLIGHT.get().map(|f| f.landing().0), turn, ks, cands, kept));
        }
        trace_lines = frame_log::system::lines();
        frame_log::system::open(false);
        for line in &trace_lines {
            if let Some((_, rest)) = line.split_once(" e=")
                && let Some((num, _)) = rest.split_once(' ')
                && let Ok(n) = num.parse::<usize>()
            {
                replayed_max = replayed_max.max(n);
            }
        }
        assert!(replayed_max >= 30, "expected mid-flight refills to replay surviving rows, got max e={replayed_max}, pos={positions:?}, lines={trace_lines:?}");
    }).unwrap();
    assert!(loom_bridge::loom_bridge_free(page.id));
    super::STEP.set(None);
    super::LIFT.set(None);
    TEST_TIME.set(None);
    forget();
}

#[cfg(all(test, feature = "capture"))]
#[test]
fn prepared_strip_rows_with_inner_clips_pack_and_replay_across_flight_refills() {
    use super::{
        NEXT, TEST_TIME, capture_context, forget, install_hooks,
        loom_host_page_begin, loom_host_page_place, screen,
    };
    use gpui::{AnyWindowHandle, AppContext, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px, size};
    thread_local! {
        static PAGE: Cell<u64> = const { Cell::new(0) };
    }
    fn packet(dy: f32) -> Vec<u8> {
        let list = |items: Vec<Vec<u8>>| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
        let number = |value: f64| [vec![4], value.to_le_bytes().to_vec()].concat();
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let settings = list(vec![number(360.), number(800.), number(TEST_TIME.get().unwrap()), number(2.), number(1.), int(16 | 4096), vec![0], int(0)]);
        let moves = if dy == 0. { Vec::new() } else {
            let scroll = loom_bridge::with_page_snapshot(PAGE.get(), |s| {
                (0..s.session.instances().len()).find(|&i| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll))
            }).flatten().unwrap();
            vec![list(vec![int(scroll as i64), number(-f64::from(dy))])]
        };
        [b"LPI1".to_vec(), list(vec![settings, list(vec![]), list(vec![]), list(moves)])].concat()
    }
    extern "C" fn frame(w: f32, h: f32, scale: f32, _: f64) {
        loom_host_page_begin();
        loom_host_page_place(PAGE.get(), w, h, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) {
        let change = packet(dy);
        assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        super::redraw_from_host(51);
    }
    extern "C" fn glide(_: f32, _: f32, _: f32, dy: f32) -> bool {
        if dy != 0. {
            let change = packet(dy);
            assert_eq!(loom_bridge::loom_page_advance(PAGE.get(), change.as_ptr(), change.len()).state, 0);
        }
        true
    }
    extern "C" fn lift(_: f64, _: f64, _: super::LoomScrollState) -> bool { false }
    let _guard = crate::desktop::media::tests::exclusive();
    forget();
    crate::desktop::surface::recycle();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let source = r##"ScrollView { List {
        for i in range(200) key i {
            VStack(spacing: 0) {
                HStack(spacing: 6) {
                    ZStack {
                        Rect().fill("#2288ee").frame(width: 44, height: 44)
                    }.frame(width: 44, height: 44).clip()
                    VStack(spacing: 4) {
                        Rect().fill("#334455").frame(width: 140, height: 14)
                        Rect().fill("#778899").frame(width: 180, height: 12)
                    }.frame(width: 200, height: 44).clip()
                    Rect().fill("#44aa66").frame(width: 12, height: 12)
                }.frame(height: 69).fillWidth()
                Rect().fill("#0000001a").frame(height: 1).fillWidth()
            }.frame(width: 360, height: 70).background(i % 2 == 0 ? "#ffffff" : "#eeeeee")
        }
    } }.frame(width: 360, height: 800)"##;
    let doc = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    TEST_TIME.set(Some(1.));
    let config = packet(0.);
    let page = loom_bridge::loom_page_open(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len());
    assert_eq!(page.state, 0);
    assert_eq!(loom_bridge::loom_page_advance(page.id, config.as_ptr(), config.len()).state, 0);
    PAGE.set(page.id);
    install_hooks(frame, mouse, scroll, key);
    super::STEP.set(Some(glide));
    super::LIFT.set(Some(lift));
    let mut cx = capture_context();
    let handle: AnyWindowHandle = cx.open_headless_window(size(px(360.), px(800.)), screen).unwrap().into();
    let at = point(px(180.), px(400.));
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    }).unwrap();
    for (t, phase, dy) in [(1.01, TouchPhase::Started, -20.3), (1.02, TouchPhase::Moved, -80.4), (1.03, TouchPhase::Moved, -80.3)] {
        cx.advance_clock(Duration::from_millis(10));
        TEST_TIME.set(Some(t));
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position: at,
                source: ScrollSource::Touch,
                touch_phase: phase,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            }), cx);
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
    }
    cx.advance_clock(Duration::from_millis(10));
    TEST_TIME.set(Some(1.04));
    cx.update_window(handle, |_, window, cx| {
        super::scroll_event(&ScrollEvent {
            position: at,
            source: ScrollSource::Touch,
            touch_phase: TouchPhase::Ended,
            delta: ScrollDelta::Pixels(Default::default()),
            ..Default::default()
        }, window, cx);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(flight::FLIGHT.get().is_some());
        frame_log::system::open(true);
        let mut kept_max = 0usize;
        for t in [1.12, 1.20, 1.28, 1.36] {
            TEST_TIME.set(Some(t));
            super::turn_scene(window, cx);
            if NEXT.with_borrow(Option::is_some) {
                window.draw(cx).clear(cx);
            }
            if let Some((rows, _, _)) = super::RUST_PAGE.with_borrow(|p| p.kept_picture(page.id, 0)) {
                kept_max = kept_max.max(rows);
            }
        }
        let trace_lines = frame_log::system::lines();
        frame_log::system::open(false);
        let replayed_max = trace_lines.iter().filter_map(|line| {
            line.split_once(" e=")?.1.split_once(' ')?.0.parse::<usize>().ok()
        }).max().unwrap_or(0);
        assert!(kept_max >= 18, "expected prepared strip rows with inner clips to pack and keep, got kept_max={kept_max}, lines={trace_lines:?}");
        assert!(replayed_max >= 70, "expected surviving prepared rows to replay across large flight refills, got e={replayed_max}, kept_max={kept_max}, lines={trace_lines:?}");
    }).unwrap();
    assert!(loom_bridge::loom_bridge_free(page.id));
    super::STEP.set(None);
    super::LIFT.set(None);
    TEST_TIME.set(None);
    forget();
}
