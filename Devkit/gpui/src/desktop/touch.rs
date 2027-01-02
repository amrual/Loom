use super::{door::{Door, Doors}, frame, idle, panes, window};
use gpui::{App, DispatchPhase, LongPressEvent, Pixels, Point, TouchDragEvent, TouchPhase, Window};
use loom_render::runtime::{FingerDrag, FingerEvent, FingerStep, Point as At, Reach};
use safer_ffi::prelude::*;
use std::cell::Cell;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomHostFingerTarget {
    pub page: u64,
    pub x: f64,
    pub y: f64,
    pub in_scroll: bool,
}

type Hook = extern "C" fn(u32, f32, f32) -> LoomHostFingerTarget;

const DOWN: u32 = 0;
const HELD: u32 = 1;
const MOVED: u32 = 2;
const UP: u32 = 3;
const CANCELLED: u32 = 4;

thread_local! {
    pub(super) static DRAG: Cell<FingerDrag> = Cell::default();
    static HOOK: Door<Hook> = const { Door::new() };
}

fn follow(kind: u32, x: f32, y: f32, hit: Hook, mut send: impl FnMut(u32, f32, f32, u32, u32)) -> bool {
    let event = match kind {
        DOWN => FingerEvent::Down,
        HELD => FingerEvent::Held,
        MOVED => FingerEvent::Move,
        UP => FingerEvent::Up,
        CANCELLED => FingerEvent::Cancel,
        _ => return false,
    };
    let mut drag = DRAG.get();
    let mut steps = [None; 2];
    let mut slots = steps.iter_mut();
    drag.follow(
        event,
        At { x: x.into(), y: y.into() },
        |_| {
            let target = hit(kind, x, y);
            let point = At { x: target.x, y: target.y };
            loom_bridge::window_finger(target.page, point, target.in_scroll).unwrap_or(Reach::Scroll)
        },
        |step| *slots.next().unwrap() = Some(step),
    );
    DRAG.set(drag);
    for step in steps.into_iter().flatten() {
        match step {
            FingerStep::Press { point, lifts } => send(if lifts { 7 } else { 1 }, point.x as f32, point.y as f32, 0, 1),
            FingerStep::Move(p) => send(0, p.x as f32, p.y as f32, 1, 0),
            FingerStep::Menu(p) => {
                send(1, p.x as f32, p.y as f32, 1, 1);
                send(2, p.x as f32, p.y as f32, 1, 1);
            }
            FingerStep::Release(p) => {
                send(2, p.x as f32, p.y as f32, 0, 1);
                send(3, -1., -1., 0, 0);
            }
            FingerStep::Cancel => {
                send(4, -1., -1., 0, 0);
                send(3, -1., -1., 0, 0);
            }
        }
    }
    drag.claimed()
}

fn tell(start: u32, phase: TouchPhase, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    idle::received();
    panes::enter(window);
    let Some(hook) = HOOK.get() else { return };
    if phase == TouchPhase::Started {
        window::contact::finish();
        window::stop_fling(true);
    }
    let kind = match phase {
        TouchPhase::Started if frame::covers(position, window, cx) => return,
        TouchPhase::Started => start,
        TouchPhase::Moved => MOVED,
        TouchPhase::Ended => UP,
        TouchPhase::Cancelled => CANCELLED,
    };
    if follow(kind, position.x.into(), position.y.into(), hook, |kind, x, y, button, clicks| {
        window::input(|h| (h.mouse)(kind, x, y, button, clicks, 0));
    }) {
        window.prevent_default();
    }
    window::settle(window, cx);
}

pub fn listen(window: &mut Window) {
    window.on_mouse_event(|e: &TouchDragEvent, phase: DispatchPhase, window, cx| {
        if phase.bubble() {
            panes::enter(window);
            if window::contact::drag_sheet(e, window, cx) { return; }
            if !window::contact::flight::catch(e, window, cx) { tell(DOWN, e.phase, e.position, window, cx); }
        }
    });
    window.on_mouse_event(|e: &LongPressEvent, phase: DispatchPhase, window, cx| {
        if phase.bubble() {
            tell(HELD, e.phase, e.position, window, cx);
        }
    });
}

pub(super) fn forget() {
    HOOK.set(None);
}

#[ffi_export]
pub fn loom_host_on_finger(hit: extern "C" fn(u32, f32, f32) -> LoomHostFingerTarget) {
    HOOK.set(Some(hit));
}

#[cfg(feature = "capture")]
#[ffi_export]
pub fn loom_host_send_finger(
    kind: u32, x: f32, y: f32,
    hit: extern "C" fn(u32, f32, f32) -> LoomHostFingerTarget,
    mouse: extern "C" fn(u32, f32, f32, u32, u32, u32),
) -> bool {
    follow(kind, x, y, hit, |kind, x, y, button, clicks| mouse(kind, x, y, button, clicks, 0))
}
