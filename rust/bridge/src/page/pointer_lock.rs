use super::{LoomBridgeAnswer, bytes, frame, input::{integer, list, number, packet}};
use loom_runtime::{
    controls::{
        Point,
        pointer_lock::{
            BeginLock, Capture, CapturedPointerAction, EventKind, GestureCaptureAction,
            GestureProbes, Look, Phase, PointerLock, can_begin_lock, captured_pointer_action,
            gesture_capture_action, resolved_capture_hint, should_release_on_monitor, shown_hint,
        },
    },
    session::Input,
};
use std::sync::{
    Mutex, OnceLock, PoisonError,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy)]
pub struct PointerCaptureHost {
    pub lock: fn() -> bool,
    pub is_locked: fn() -> bool,
    pub take_move: fn() -> (f64, f64),
    pub unlock: fn(),
}

static HOST_CAPTURE: OnceLock<PointerCaptureHost> = OnceLock::new();

pub fn set_pointer_capture(host: PointerCaptureHost) {
    let _ = HOST_CAPTURE.set(host);
}

enum BridgeCapture {
    System(PointerCaptureHost),
    External {
        locked: bool,
        pending: (f64, f64),
        unlocked: bool,
    },
}

impl BridgeCapture {
    fn feed(&mut self, dx: f64, dy: f64, locked: bool) {
        if let Self::External { locked: current, pending, .. } = self {
            *current = locked;
            *pending = (dx, dy);
        }
    }

    fn take_unlocked(&mut self) -> bool {
        match self {
            Self::System(_) => false,
            Self::External { unlocked, .. } => std::mem::replace(unlocked, false),
        }
    }
}

impl Capture for BridgeCapture {
    fn lock(&mut self) -> bool {
        match self {
            Self::System(host) => (host.lock)(),
            Self::External { locked, .. } => *locked,
        }
    }

    fn is_locked(&self) -> bool {
        match self {
            Self::System(host) => (host.is_locked)(),
            Self::External { locked, .. } => *locked,
        }
    }

    fn take_move(&mut self) -> (f64, f64) {
        match self {
            Self::System(host) => (host.take_move)(),
            Self::External { pending, .. } => std::mem::take(pending),
        }
    }

    fn unlock(&mut self) {
        match self {
            Self::System(host) => (host.unlock)(),
            Self::External { locked, unlocked, .. } => {
                *locked = false;
                *unlocked = true;
            }
        }
    }
}

struct HeldLock {
    id: u64,
    page: u64,
    window: u64,
    target: Option<loom_runtime::identity::InstanceId>,
    lock: PointerLock<BridgeCapture>,
}

static ACTIVE: Mutex<Option<HeldLock>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn active() -> std::sync::MutexGuard<'static, Option<HeldLock>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn release_page(page: u64) {
    if page == 0 {
        return;
    }
    let mut guard = active();
    if guard.as_ref().is_some_and(|held| held.page == page) {
        guard.take();
    }
}

fn event_kind(value: Input<'_>) -> Option<EventKind> {
    Some(match integer::<u8>(value)? {
        0 => EventKind::PrimaryDown,
        1 => EventKind::PrimaryDragged,
        3 => EventKind::SecondaryDown,
        4 => EventKind::SecondaryDragged,
        7 => EventKind::OtherDragged,
        9 => EventKind::Moved,
        12 => EventKind::Scroll,
        13 => EventKind::Magnify,
        14 => EventKind::SmartMagnify,
        15 => EventKind::Rotate,
        16 => EventKind::Swipe,
        17 => EventKind::KeyDown,
        18 => EventKind::KeyUp,
        2 | 5 | 6 | 8 | 10 | 11 | 19..=21 => EventKind::Other,
        _ => return None,
    })
}

fn optional_text<'a>(value: Input<'a>) -> Option<Option<&'a str>> {
    match value {
        Input::Null => Some(None),
        Input::Text(text) => Some(Some(text)),
        _ => None,
    }
}

fn optional_number(value: Input<'_>) -> Option<Option<f64>> {
    match value {
        Input::Null => Some(None),
        value => Some(Some(number(value)?)),
    }
}

fn write_look(w: &mut frame::Writer, look: Look) -> Option<()> {
    w.floats(&[look.dx, look.dy])?;
    w.byte(u8::from(look.locked))
}

fn matches_held(held: &HeldLock, id: u64, window: u64) -> bool {
    (id == 0 || held.id == id) && (window == 0 || held.window == window)
}

pub(super) fn gesture(
    page: &mut loom_runtime::page::Page<'_>,
    kind: Input<'_>,
    point: Point,
    delivering: bool,
    w: &mut frame::Writer,
) -> Option<()> {
    use loom_runtime::controls::batch::Pinch;
    let kind = event_kind(kind)?;
    let scroll = kind == EventKind::Scroll && page.wheel_handler(point, None).ok()?.is_some();
    let swipe = kind == EventKind::Scroll && !scroll && page.swipe_target(point, false, None).ok()?.is_some();
    let magnify = kind == EventKind::Magnify && (delivering || page.pinch_handler(Pinch::Magnify, point, None).ok()?.is_some());
    let rotate = kind == EventKind::Rotate && (delivering || page.pinch_handler(Pinch::Rotate, point, None).ok()?.is_some());
    let action = gesture_capture_action(kind, &GestureProbes {
        contains_point: true,
        has_scroll_handlers: true,
        has_scroll_handler_at_point: &|| scroll,
        has_swipe_at_point: &|| swipe,
        has_pinch_handlers: true,
        has_magnify_at_point: &|| magnify,
        has_rotate_at_point: &|| rotate,
    });
    let code = match action {
        GestureCaptureAction::Scroll | GestureCaptureAction::Swipe => 3,
        GestureCaptureAction::Magnify => 4,
        GestureCaptureAction::Rotate => 5,
        GestureCaptureAction::None => return w.byte(6),
    };
    w.byte(code)?;
    w.floats(&[point.x, point.y])
}

pub(super) fn look_state(
    page: &mut loom_runtime::page::Page<'_>,
    owner: u64,
    args: &[Input<'_>],
    w: &mut frame::Writer,
) -> Option<()> {
    let &[Input::Int(id), kind, dx, dy, Input::Bool(visible), x, y, width, height] = args else { return None };
    let matches = |held: &HeldLock| held.id == id as u64 && held.page == owner;
    let (target, point) = {
        let guard = active();
        let held = guard.as_ref().filter(|held| matches(held))?;
        (held.target?, held.lock.place())
    };
    let status = page.look_target_status(target).ok()?;
    let (x, y) = (number(x)?, number(y)?);
    let valid = visible && status == 2
        && (x..x + number(width)?).contains(&point.x)
        && (y..y + number(height)?).contains(&point.y);
    let mut guard = active();
    let held = guard.as_mut().filter(|held| matches(held))?;
    if !matches!(kind, Input::Null) {
        match captured_pointer_action(event_kind(kind)?, || valid) {
            CapturedPointerAction::Ignore => return w.byte(0),
            CapturedPointerAction::ForwardGesture => {
                drop(guard);
                return gesture(page, kind, point, true, w);
            }
            CapturedPointerAction::Accumulate => {
                held.lock.capture.feed(number(dx)?, number(dy)?, true);
                held.lock.route(Phase::Moved, false, false, true, point);
                return w.byte(2);
            }
            CapturedPointerAction::Release => {}
        }
    }
    let step = held.lock.frame(1., valid);
    if step.ended { guard.take(); }
    w.byte(u8::from(step.ended))?;
    if let Some(look) = step.look.filter(|_| status != 0) {
        w.u64(target.0)?;
        write_look(w, look)?;
    }
    Some(())
}

fn dispatch(args: &[Input<'_>]) -> Option<Vec<u8>> {
    let mut w = frame::Writer(Vec::new());
    match *args {
        [
            Input::Text("canBegin"),
            Input::Bool(look_handlers),
            already_locked,
            kind,
            screen_hint,
            fallback_hint,
            Input::Bool(has_disallowed_modifier),
            Input::Bool(same_window),
            Input::Bool(is_key_window),
            Input::Bool(app_active),
            Input::Bool(has_modal),
            Input::Bool(playback_active),
            Input::Bool(visible),
            Input::Bool(contains_point),
        ] => {
            let already_locked = match already_locked {
                Input::Null => active().is_some(),
                Input::Bool(value) => value,
                _ => return None,
            };
            let has_capture_hint =
                resolved_capture_hint(optional_text(screen_hint)?, optional_text(fallback_hint)?)
                    .is_some();
            let app_active_probe = || app_active;
            let has_modal_probe = || has_modal;
            let visible_probe = || visible;
            let contains_point_probe = || contains_point;
            let ok = can_begin_lock(&BeginLock {
                look_handlers,
                already_locked,
                kind: event_kind(kind)?,
                has_capture_hint,
                has_disallowed_modifier,
                same_window,
                is_key_window,
                app_active: &app_active_probe,
                has_modal: &has_modal_probe,
                playback_active,
                visible: &visible_probe,
                contains_point: &contains_point_probe,
            });
            w.byte(u8::from(ok))?;
        }
        [
            Input::Text("begin"),
            page,
            window,
            x,
            y,
            time,
            scale,
            Input::Bool(system),
            Input::Bool(locked),
            ref extra @ ..
        ] => {
            let target = match *extra {
                [] => None,
                [Input::Int(target)] if !system && target != 0 => Some(loom_runtime::identity::InstanceId(target as u64)),
                _ => return None,
            };
            let page: u64 = integer(page)?;
            let window: u64 = integer(window)?;
            let place = Point { x: number(x)?, y: number(y)? };
            let time = number(time)?;
            let scale = number(scale)?;
            let capture = if system {
                let Some(&host) = HOST_CAPTURE.get() else {
                    w.byte(0)?;
                    return Some(w.0);
                };
                BridgeCapture::System(host)
            } else {
                BridgeCapture::External { locked, pending: (0., 0.), unlocked: false }
            };
            let mut guard = active();
            guard.take();
            match PointerLock::begin(capture, place, time, scale) {
                Ok((lock, look)) => {
                    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    *guard = Some(HeldLock { id, page, window, target, lock });
                    w.byte(1)?;
                    w.put(&id.to_le_bytes())?;
                    write_look(&mut w, look)?;
                }
                Err(_) => {
                    w.byte(0)?;
                }
            }
        }
        [Input::Text("holds"), page, Input::Bool(release)] => {
            let page: u64 = integer(page)?;
            let mut guard = active();
            let held = guard
                .as_mut()
                .filter(|held| (page == 0 || held.page == page) && held.lock.is_held() && held.lock.capture.is_locked());
            w.byte(u8::from(held.is_some()))?;
            if let Some(held) = held.filter(|_| release) {
                held.lock.capture.unlock();
            }
        }
        [Input::Text("isLocked"), id, window] => {
            let id: u64 = integer(id)?;
            let window: u64 = integer(window)?;
            let guard = active();
            let locked = guard
                .as_ref()
                .is_some_and(|held| matches_held(held, id, window) && held.lock.is_held() && held.lock.capture.is_locked());
            w.byte(u8::from(locked))?;
        }
        [
            Input::Text("frame"),
            id,
            window,
            scale,
            Input::Bool(valid),
            Input::Bool(has_ext),
            dx,
            dy,
            Input::Bool(ext_locked),
        ] => {
            let id: u64 = integer(id)?;
            let window: u64 = integer(window)?;
            let scale = number(scale)?;
            let (dx, dy) = (number(dx)?, number(dy)?);
            let mut guard = active();
            let Some(held) = guard.as_mut().filter(|held| matches_held(held, id, window)) else {
                w.byte(0)?;
                return Some(w.0);
            };
            if has_ext {
                held.lock.capture.feed(dx, dy, ext_locked);
            }
            let step = held.lock.frame(scale, valid);
            let unlock = held.lock.capture.take_unlocked();
            if step.ended {
                guard.take();
            }
            let flags = 1
                | (u8::from(step.look.is_some()) << 1)
                | (u8::from(step.ended) << 2)
                | (u8::from(unlock) << 3);
            w.byte(flags)?;
            if let Some(look) = step.look {
                write_look(&mut w, look)?;
            }
        }
        [
            Input::Text("route"),
            id,
            window,
            phase,
            Input::Bool(secondary),
            Input::Bool(has_control),
            Input::Bool(same_window),
            x,
            y,
            Input::Bool(has_ext),
            dx,
            dy,
            Input::Bool(ext_locked),
        ] => {
            let id: u64 = integer(id)?;
            let window: u64 = integer(window)?;
            let phase = match integer::<u8>(phase)? {
                0 => Phase::Moved,
                1 => Phase::Down,
                2 => Phase::Up,
                _ => return None,
            };
            let place = Point { x: number(x)?, y: number(y)? };
            let (dx, dy) = (number(dx)?, number(dy)?);
            let mut guard = active();
            let Some(held) = guard.as_mut().filter(|held| matches_held(held, id, window)) else {
                w.byte(0)?;
                return Some(w.0);
            };
            if has_ext {
                held.lock.capture.feed(dx, dy, ext_locked);
            }
            let routed = held.lock.route(phase, secondary, has_control, same_window, place);
            let unlock = held.lock.capture.take_unlocked();
            if routed.released.is_some() || !held.lock.is_held() {
                guard.take();
            }
            let flags = 1
                | (u8::from(routed.point.is_some()) << 1)
                | (u8::from(routed.redraw) << 2)
                | (u8::from(routed.released.is_some()) << 3)
                | (u8::from(unlock) << 4);
            w.byte(flags)?;
            if let Some(point) = routed.point {
                w.floats(&[point.x, point.y])?;
            }
            if let Some(look) = routed.released {
                write_look(&mut w, look)?;
            }
        }
        [Input::Text("start"), id, x, y] => {
            let id: u64 = integer(id)?;
            let place = Point { x: number(x)?, y: number(y)? };
            let mut guard = active();
            if let Some(held) = guard.as_mut().filter(|held| id == 0 || held.id == id) {
                held.lock.start(place);
            }
            w.byte(1)?;
        }
        [
            Input::Text("takesKey"),
            id,
            window,
            Input::Text(name),
            modifiers,
            Input::Bool(has_ext),
            dx,
            dy,
            Input::Bool(ext_locked),
        ] => {
            let id: u64 = integer(id)?;
            let window: u64 = integer(window)?;
            let modifiers: u32 = integer(modifiers)?;
            let (dx, dy) = (number(dx)?, number(dy)?);
            let mut guard = active();
            let Some(held) = guard.as_mut().filter(|held| matches_held(held, id, window)) else {
                w.byte(0)?;
                return Some(w.0);
            };
            if has_ext {
                held.lock.capture.feed(dx, dy, ext_locked);
            }
            let outcome = held.lock.takes_key(name, modifiers);
            let unlock = held.lock.capture.take_unlocked();
            if outcome.is_some() {
                guard.take();
            }
            match outcome {
                None => {
                    w.byte(0)?;
                }
                Some(outcome) => {
                    let flags = 1
                        | (u8::from(outcome.forward) << 1)
                        | (u8::from(outcome.released.is_some()) << 2)
                        | (u8::from(unlock) << 3);
                    w.byte(flags)?;
                    if let Some(look) = outcome.released {
                        write_look(&mut w, look)?;
                    }
                }
            }
        }
        [
            Input::Text("release"),
            id,
            window,
            page,
            Input::Bool(has_ext),
            dx,
            dy,
            Input::Bool(ext_locked),
        ] => {
            let id: u64 = integer(id)?;
            let window: u64 = integer(window)?;
            let page: u64 = integer(page)?;
            let (dx, dy) = (number(dx)?, number(dy)?);
            let mut guard = active();
            let matched = guard.as_ref().is_some_and(|held| {
                if id != 0 {
                    held.id == id
                } else if window != 0 {
                    held.window == window
                } else if page != 0 {
                    held.page == page
                } else {
                    true
                }
            });
            if !matched {
                w.byte(0)?;
                return Some(w.0);
            }
            let mut held = guard.take()?;
            if has_ext {
                held.lock.capture.feed(dx, dy, ext_locked);
            }
            let look = held.lock.release();
            let unlock = held.lock.capture.take_unlocked();
            let flags = 1 | (u8::from(look.is_some()) << 1) | (u8::from(unlock) << 2);
            w.byte(flags)?;
            if let Some(look) = look {
                write_look(&mut w, look)?;
            }
            w.put(&held.id.to_le_bytes())?;
        }
        [
            Input::Text("monitor"),
            kind,
            key_code,
            Input::Bool(has_command),
            Input::Bool(has_control),
            Input::Bool(same_window),
        ] => {
            let code: u16 = match key_code {
                Input::Text("escape") => loom_runtime::controls::pointer_lock::ESCAPE_KEY_CODE,
                Input::Text(_) => 0,
                _ => integer(key_code)?,
            };
            let release = should_release_on_monitor(
                event_kind(kind)?,
                || code,
                has_command,
                has_control,
                same_window,
            );
            w.byte(u8::from(release))?;
        }
        [Input::Text("action"), kind, Input::Bool(has_valid_target)] => {
            let code = match captured_pointer_action(event_kind(kind)?, || has_valid_target) {
                CapturedPointerAction::Ignore => 0,
                CapturedPointerAction::Release => 1,
                CapturedPointerAction::Accumulate => 2,
                CapturedPointerAction::ForwardGesture => 3,
            };
            w.byte(code)?;
        }
        [
            Input::Text("gesture"),
            kind,
            Input::Bool(contains_point),
            Input::Bool(has_scroll_handlers),
            Input::Bool(has_scroll_handler_at_point),
            Input::Bool(has_swipe_at_point),
            Input::Bool(has_pinch_handlers),
            Input::Bool(has_magnify_at_point),
            Input::Bool(has_rotate_at_point),
        ] => {
            let scroll_probe = || has_scroll_handler_at_point;
            let swipe_probe = || has_swipe_at_point;
            let magnify_probe = || has_magnify_at_point;
            let rotate_probe = || has_rotate_at_point;
            let code = match gesture_capture_action(
                event_kind(kind)?,
                &GestureProbes {
                    contains_point,
                    has_scroll_handlers,
                    has_scroll_handler_at_point: &scroll_probe,
                    has_swipe_at_point: &swipe_probe,
                    has_pinch_handlers,
                    has_magnify_at_point: &magnify_probe,
                    has_rotate_at_point: &rotate_probe,
                },
            ) {
                GestureCaptureAction::None => 0,
                GestureCaptureAction::Scroll => 1,
                GestureCaptureAction::Swipe => 2,
                GestureCaptureAction::Magnify => 3,
                GestureCaptureAction::Rotate => 4,
            };
            w.byte(code)?;
        }
        [Input::Text("hint"), id, screen_hint, fallback_hint, start, time] => {
            let id: u64 = integer(id)?;
            let screen_hint = optional_text(screen_hint)?;
            let fallback_hint = optional_text(fallback_hint)?;
            let start = optional_number(start)?;
            let time = number(time)?;
            let guard = active();
            let shown = if let Some(held) = guard.as_ref().filter(|held| id != 0 && held.id == id) {
                held.lock.shown_hint(screen_hint, fallback_hint, time)
            } else {
                shown_hint(start, screen_hint, fallback_hint, time)
            };
            match shown {
                None => w.byte(0)?,
                Some((text, elapsed)) => {
                    w.byte(1)?;
                    w.string(text)?;
                    w.floats(&[elapsed])?;
                }
            }
        }
        [Input::Text("canShowHint"), text, width] => {
            let ok = optional_text(text)?.is_some_and(|s| !s.is_empty()) && number(width)? > 40.0;
            w.byte(u8::from(ok))?;
        }
        [Input::Text("hintLayout"), tw, th, width, top] => {
            let (text_w, text_h) = (number(tw)?.ceil(), number(th)?.ceil());
            let (width, top) = (number(width)?, number(top)?);
            let (size_w, size_h) = ((width - 16.0).min(text_w + 24.0), text_h + 10.0);
            let (fx, fy) = (((width - size_w) / 2.0).floor(), top + 10.0);
            let (lx, ly) = (((size_w - text_w) / 2.0).floor(), ((size_h - text_h) / 2.0).floor());
            w.floats(&[fx, fy, size_w, size_h, lx, ly, text_w, text_h])?;
        }
        _ => return None,
    }
    Some(w.0)
}

pub fn pointer_lock(question: &[Input<'_>]) -> Option<Vec<u8>> {
    dispatch(question)
}

pub(super) fn request(data: &[u8]) -> Option<LoomBridgeAnswer> {
    let is_pointer_lock = packet(data, |root| {
        Some(matches!(list(root)?, [Input::Text("pointerLock"), ..]))
    })
    .unwrap_or(false);
    if !is_pointer_lock {
        return None;
    }
    Some(bytes(|| {
        packet(data, |root| dispatch(list(root)?.get(1..)?))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    static TEST_GUARD: StdMutex<()> = StdMutex::new(());

    fn send(args: &[Input<'_>]) -> Vec<u8> {
        dispatch(args).expect("pointer lock dispatch failed")
    }

    fn clear_active() {
        active().take();
    }

    fn read_u64(bytes: &[u8]) -> u64 {
        u64::from_le_bytes(bytes[..8].try_into().unwrap())
    }

    fn read_f64(bytes: &[u8]) -> f64 {
        f64::from_le_bytes(bytes[..8].try_into().unwrap())
    }

    #[test]
    fn host_event_kinds_select_pointer_capture_and_release() {
        use Input::{Bool, Int, Null, Text};
        for kind in 0..=21 {
            let begin = send(&[
                Text("canBegin"), Bool(true), Bool(false), Int(kind), Text("Exit"), Null,
                Bool(false), Bool(true), Bool(true), Bool(true), Bool(false), Bool(true), Bool(true), Bool(true),
            ]);
            assert_eq!(begin, [u8::from(kind == 0)]);
            let monitor = send(&[Text("monitor"), Int(kind), Int(53), Bool(false), Bool(true), Bool(true)]);
            assert_eq!(monitor, [u8::from(matches!(kind, 0 | 3 | 17))]);
            let captured = send(&[Text("action"), Int(kind), Bool(true)]);
            assert_eq!(captured, [match kind {
                1 | 4 | 7 | 9 => 2,
                12 | 13 | 15 | 16 => 3,
                _ => 0,
            }]);
        }
        assert!(dispatch(&[Text("action"), Int(22), Bool(true)]).is_none());
    }

    #[test]
    fn captured_page_owns_target_motion_and_gesture_origin_until_release() {
        use super::super::{queries::query, stage::Stage};
        use Input::{Bool, Int, Null, Text};
        let _guard = TEST_GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        let stage = Stage::ready_raw(r#"Rect().frame(width: 200, height: 200).onLook { emit("look", dx) }.onScroll { emit("wheel", dy) }"#);
        let target = read_u64(&query(stage.id, &[Text("lookTarget"), Int(80), Int(60)]).unwrap());
        let start = send(&[
            Text("begin"), Int(stage.id as i64), Int(0), Int(80), Int(60), Int(0), Int(1),
            Bool(false), Bool(true), Int(target as i64),
        ]);
        let id = read_u64(&start[1..]);
        let step = |kind, x, y, width| query(stage.id, &[
            Text("lookState"), Int(id as i64), kind, Int(x), Int(y), Bool(true),
            Int(0), Int(0), Int(width), Int(200),
        ]);
        assert_eq!(step(Int(9), 6, 2, 200).unwrap(), [2]);
        assert_eq!(step(Int(1), 4, -3, 200).unwrap(), [2]);
        let wheel = step(Int(12), 0, 0, 200).unwrap();
        assert_eq!(wheel[0], 3);
        assert_eq!([read_f64(&wheel[1..]), read_f64(&wheel[9..])], [80., 60.]);
        let frame = step(Null, 0, 0, 200).unwrap();
        assert_eq!(frame[0], 0);
        assert_eq!(read_u64(&frame[1..]), target);
        assert_eq!([read_f64(&frame[9..]), read_f64(&frame[17..])], [10., -1.]);
        assert_eq!(frame[25], 1);
        assert_eq!(step(Null, 0, 0, 200).unwrap(), [0]);
        let ended = step(Null, 0, 0, 80).unwrap();
        assert_eq!(ended[0], 1);
        assert_eq!(ended[25], 0);
        assert!(step(Null, 0, 0, 200).is_none());
    }

    #[test]
    fn closing_locked_page_releases_capture() {
        let _guard = TEST_GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        clear_active();
        let reply = send(&[
            Input::Text("begin"),
            Input::Int(42),
            Input::Int(7),
            Input::Double(50.),
            Input::Double(50.),
            Input::Double(1.),
            Input::Double(2.),
            Input::Bool(false),
            Input::Bool(true),
        ]);
        assert_eq!(reply[0], 1);
        let id = read_u64(&reply[1..9]);
        assert_eq!(send(&[Input::Text("isLocked"), Input::Int(id as i64), Input::Int(7)]), vec![1]);
        release_page(42);
        assert_eq!(send(&[Input::Text("isLocked"), Input::Int(id as i64), Input::Int(7)]), vec![0]);
    }

    #[test]
    fn a_page_lets_go_of_its_own_lock_and_the_next_frame_reports_it() {
        let _guard = TEST_GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        clear_active();
        let reply = send(&[
            Input::Text("begin"),
            Input::Int(42),
            Input::Int(7),
            Input::Double(50.),
            Input::Double(50.),
            Input::Double(1.),
            Input::Double(2.),
            Input::Bool(false),
            Input::Bool(true),
        ]);
        let id = read_u64(&reply[1..9]);
        let holds = |page: i64, release: bool| send(&[Input::Text("holds"), Input::Int(page), Input::Bool(release)]);
        assert_eq!(holds(41, true), vec![0]);
        assert_eq!(holds(42, false), vec![1]);
        assert_eq!(holds(0, true), vec![1]);
        assert_eq!(holds(42, false), vec![0]);
        let ended = send(&[
            Input::Text("frame"),
            Input::Int(id as i64),
            Input::Int(7),
            Input::Double(2.),
            Input::Bool(true),
            Input::Bool(false),
            Input::Double(0.),
            Input::Double(0.),
            Input::Bool(false),
        ]);
        assert_eq!(ended[0] & 7, 1 | 2 | 4);
        assert_eq!(ended[ended.len() - 1], 0);
    }

    #[test]
    fn another_window_keeps_the_lock_and_closing_its_window_ends_it() {
        let _guard = TEST_GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        clear_active();
        let reply = send(&[
            Input::Text("begin"),
            Input::Int(10),
            Input::Int(7),
            Input::Double(50.),
            Input::Double(50.),
            Input::Double(1.),
            Input::Double(2.),
            Input::Bool(false),
            Input::Bool(true),
        ]);
        let id = read_u64(&reply[1..9]);
        assert_eq!(
            send(&[
                Input::Text("takesKey"),
                Input::Int(0),
                Input::Int(8),
                Input::Text("escape"),
                Input::Int(0),
                Input::Bool(true),
                Input::Double(0.),
                Input::Double(0.),
                Input::Bool(true),
            ]),
            vec![0]
        );
        assert_eq!(
            send(&[
                Input::Text("release"),
                Input::Int(0),
                Input::Int(8),
                Input::Int(0),
                Input::Bool(true),
                Input::Double(0.),
                Input::Double(0.),
                Input::Bool(true),
            ]),
            vec![0]
        );
        assert_eq!(send(&[Input::Text("isLocked"), Input::Int(id as i64), Input::Int(7)]), vec![1]);
        let released = send(&[
            Input::Text("release"),
            Input::Int(0),
            Input::Int(7),
            Input::Int(0),
            Input::Bool(true),
            Input::Double(20.),
            Input::Double(-6.),
            Input::Bool(true),
        ]);
        assert_eq!(released[0], 1 | 2 | 4);
        assert_eq!(read_f64(&released[1..9]), 10.);
        assert_eq!(read_f64(&released[9..17]), -3.);
        assert_eq!(released[17], 0);
        assert_eq!(read_u64(&released[18..26]), id);
    }

    #[test]
    fn two_screens_with_different_scale_keep_locked_screen_scale() {
        let _guard = TEST_GUARD.lock().unwrap_or_else(PoisonError::into_inner);
        clear_active();
        let reply = send(&[
            Input::Text("begin"),
            Input::Int(11),
            Input::Int(7),
            Input::Double(50.),
            Input::Double(50.),
            Input::Double(1.),
            Input::Double(2.),
            Input::Bool(false),
            Input::Bool(true),
        ]);
        let id = read_u64(&reply[1..9]);
        assert_eq!(
            send(&[
                Input::Text("frame"),
                Input::Int(0),
                Input::Int(8),
                Input::Double(1.),
                Input::Bool(true),
                Input::Bool(true),
                Input::Double(0.),
                Input::Double(0.),
                Input::Bool(true),
            ]),
            vec![0]
        );
        let moved = send(&[
            Input::Text("route"),
            Input::Int(id as i64),
            Input::Int(7),
            Input::Int(0),
            Input::Bool(false),
            Input::Bool(false),
            Input::Bool(true),
            Input::Double(100.),
            Input::Double(100.),
            Input::Bool(true),
            Input::Double(20.),
            Input::Double(-6.),
            Input::Bool(true),
        ]);
        assert_eq!(moved[0], 1 | 4);
        let out = send(&[
            Input::Text("takesKey"),
            Input::Int(id as i64),
            Input::Int(7),
            Input::Text("escape"),
            Input::Int(0),
            Input::Bool(true),
            Input::Double(0.),
            Input::Double(0.),
            Input::Bool(true),
        ]);
        assert_eq!(out[0], 1 | 2 | 4 | 8);
        assert_eq!(read_f64(&out[1..9]), 10.);
        assert_eq!(read_f64(&out[9..17]), -3.);
        assert_eq!(out[17], 0);
    }

    #[test]
    fn capture_hint_layout_centers_clamps_and_checks_minimum_width() {
        assert_eq!(send(&[Input::Text("canShowHint"), Input::Null, Input::Double(200.0)]), vec![0]);
        assert_eq!(send(&[Input::Text("canShowHint"), Input::Text(""), Input::Double(200.0)]), vec![0]);
        assert_eq!(send(&[Input::Text("canShowHint"), Input::Text("Press Esc"), Input::Double(40.0)]), vec![0]);
        assert_eq!(send(&[Input::Text("canShowHint"), Input::Text("Press Esc"), Input::Double(41.0)]), vec![1]);
        let centered = send(&[
            Input::Text("hintLayout"), Input::Double(99.2), Input::Double(14.1), Input::Double(301.0), Input::Double(40.0),
        ]);
        let values: Vec<f64> = centered.chunks_exact(8).map(read_f64).collect();
        assert_eq!(values, vec![88.0, 50.0, 124.0, 25.0, 12.0, 5.0, 100.0, 15.0]);
        let narrow = send(&[
            Input::Text("hintLayout"), Input::Double(100.0), Input::Double(15.0), Input::Double(60.0), Input::Double(0.0),
        ]);
        let narrow_values: Vec<f64> = narrow.chunks_exact(8).map(read_f64).collect();
        assert_eq!(narrow_values, vec![8.0, 10.0, 44.0, 25.0, -28.0, 5.0, 100.0, 15.0]);
    }
}
