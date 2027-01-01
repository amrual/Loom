use super::{access, carry, drops, field, frame, group, held_keys, media, place, pointer, program, shader, stage, surface, window, wm};
use gpui::{AnyWindowHandle, App, DisplayId, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    mem::take,
};

#[derive(Default)]
struct Kept {
    access: access::Kept,
    drops: drops::Kept,
    field: field::Kept,
    frame: frame::Kept,
    group: group::Kept,
    held_keys: held_keys::Kept,
    place: place::Kept,
    pixels: media::PixelCache,
    pointer: pointer::Pointer,
    program: Option<program::Page>,
    shader: shader::Store,
    stage: stage::Stage,
    surface: surface::Kept,
    window: window::Kept,
}

impl Kept {
    fn swap(&mut self) {
        access::swap(&mut self.access);
        drops::swap(&mut self.drops);
        field::swap(&mut self.field);
        frame::swap(&mut self.frame);
        group::swap(&mut self.group);
        held_keys::swap(&mut self.held_keys);
        place::swap(&mut self.place);
        media::swap(&mut self.pixels);
        pointer::swap(&mut self.pointer);
        program::swap(&mut self.program);
        shader::swap(&mut self.shader);
        stage::swap(&mut self.stage);
        surface::swap(&mut self.surface);
        window::swap(&mut self.window);
    }
}

#[derive(Default)]
pub struct Showing(Vec<u32>);

impl Showing {
    pub fn show(&mut self) {
        if !self.is_here() {
            self.0.push(current());
        }
    }

    pub fn is_here(&self) -> bool {
        self.0.contains(&current())
    }

    pub fn sweep(&mut self) -> bool {
        let (here, was_here) = (current(), self.is_here());
        self.0.retain(|&pane| pane != here);
        if !self.0.is_empty() {
            self.forget_closed();
        }
        was_here || !self.0.is_empty()
    }

    fn forget_closed(&mut self) {
        OPEN.with_borrow(|open| self.0.retain(|id| open.iter().any(|pane| pane.id == *id)));
    }
}

struct Pane {
    id: u32,
    window: AnyWindowHandle,
    can_stay_on_top: bool,
    active: bool,
    visible: bool,
    undrawn: bool,
    shielded: bool,
}

pub struct Asked {
    pub id: u32,
    pub title: String,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy)]
struct Hooks {
    shown: extern "C" fn(u32),
    closed: extern "C" fn(u32),
}

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static MAY_CLOSE: Cell<Option<extern "C" fn(u32) -> bool>> = const { Cell::new(None) };
    static CURRENT: Cell<u32> = const { Cell::new(0) };
    static FRONT: Cell<u32> = const { Cell::new(0) };
    static OPEN: RefCell<Vec<Pane>> = const { RefCell::new(Vec::new()) };
    static KEPT: RefCell<HashMap<u32, Kept>> = RefCell::default();
    static ASKED: RefCell<Vec<Asked>> = const { RefCell::new(Vec::new()) };
    static OPENING: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static CLOSING: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

pub fn current() -> u32 {
    CURRENT.get()
}

pub fn is_open(id: u32) -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == id))
}

#[cfg(target_os = "linux")]
pub fn is_front(id: u32) -> bool {
    FRONT.get() == id
}

pub fn front_id() -> u32 {
    FRONT.get()
}

pub fn is_opening() -> bool {
    !(OPENING.with_borrow(Vec::is_empty) && ASKED.with_borrow(Vec::is_empty))
}

pub(super) fn shares_redraw() -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id != CURRENT.get())) || is_opening()
}

pub fn has_others(id: u32) -> bool {
    is_opening() || OPEN.with_borrow(|open| open.iter().any(|pane| pane.id != id && !place::floats(pane.id)))
}

pub fn free() -> u32 {
    OPEN.with_borrow(|open| open.iter().map(|pane| pane.id + 1).max().unwrap_or(0))
}

pub fn handle(id: u32) -> Option<AnyWindowHandle> {
    OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == id).map(|pane| pane.window))
}

pub fn windows() -> Vec<AnyWindowHandle> {
    OPEN.with_borrow(|open| open.iter().map(|pane| pane.window).collect())
}

fn supports_on_top(handle: RawWindowHandle) -> bool {
    matches!(handle, RawWindowHandle::Win32(_) | RawWindowHandle::Xcb(_))
}

#[ffi_export]
pub fn loom_host_can_stay_on_top() -> bool {
    OPEN.with_borrow(|open| open.first().is_some_and(|pane| pane.can_stay_on_top))
}

pub fn opened(id: u32, window: &Window) {
    #[cfg(target_os = "windows")]
    super::window_handle::opened(id, window);
    super::shield::cover();
    OPENING.with_borrow_mut(|opening| opening.retain(|opening| *opening != id));
    let can_stay_on_top = HasWindowHandle::window_handle(window).is_ok_and(|handle| supports_on_top(handle.as_raw()));
    let pane = Pane { id, window: window.window_handle(), can_stay_on_top, active: false, visible: true, undrawn: false, shielded: false };
    let first = OPEN.with_borrow_mut(|open| {
        open.push(pane);
        open.len() == 1
    });
    if first {
        FRONT.set(id);
        if CURRENT.replace(id) != id {
            shown(id);
        }
    } else {
        select(id);
    }
    program::enter(id);
}

pub fn closed(id: u32) {
    super::stay::closed(id);
    carry::closed(id);
    wm::closed(id);
    #[cfg(target_os = "windows")]
    super::window_handle::closed(id);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    super::window_icon::closed(id);
    let (shielded, next) = OPEN.with_borrow_mut(|open| {
        let Some(at) = open.iter().position(|pane| pane.id == id) else { return (false, None) };
        let shielded = open.remove(at).shielded;
        (shielded, open.iter().find(|pane| pane.id == FRONT.get()).or(open.last()).map(|pane| pane.id))
    });
    if let Some(next) = next && FRONT.get() == id {
        FRONT.set(next);
    }
    #[cfg(target_os = "windows")]
    {
        if CURRENT.get() == id {
            window::ACTIVE.set(false);
        }
        foreground_changed();
        window::tell_presence();
    }
    match next {
        Some(next) if CURRENT.get() == id => select(next),
        Some(_) => {}
        None if !is_opening() => return program::leave(),
        None => Kept::default().swap(),
    }
    drop(KEPT.with_borrow_mut(|kept| kept.remove(&id)));
    if shielded {
        window::shield_unless_asked(OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == CURRENT.get() && pane.shielded)));
        window::loom_host_signal();
    }
    gone(id);
}

pub fn failed(id: u32) {
    OPENING.with_borrow_mut(|opening| opening.retain(|opening| *opening != id));
    CLOSING.with_borrow_mut(|closing| closing.retain(|closing| *closing != id));
    if !is_open(id) {
        super::stay::closed(id);
        wm::closed(id);
        gone(id);
    }
    surface::recycle_unused();
}

fn gone(id: u32) {
    program::uninvite(id);
    place::closed(id);
    if let Some(hooks) = HOOKS.get() {
        (hooks.closed)(id);
    }
}

fn shown(id: u32) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.shown)(id);
    }
}

fn select(id: u32) {
    let old = CURRENT.get();
    if old == id || !is_open(id) {
        return;
    }
    let mut kept = KEPT.with_borrow_mut(|kept| kept.remove(&id)).unwrap_or_default();
    kept.swap();
    KEPT.with_borrow_mut(|all| all.insert(old, kept));
    CURRENT.set(id);
    shown(id);
}

pub fn enter(window: &Window) {
    let handle = window.window_handle();
    let id = OPEN.with_borrow(|open| match open.as_slice() {
        [] | [_] => None,
        open => open.iter().find(|pane| pane.window == handle).map(|pane| pane.id),
    });
    if let Some(id) = id {
        select(id);
    }
}

pub fn enter_front() {
    select(FRONT.get());
}

pub fn front<T>(cx: &mut App, read: impl FnOnce(&mut Window) -> T) -> Option<T> {
    let front = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == FRONT.get()).map(|pane| pane.window))?;
    front.update(cx, |_, window, _| read(window)).ok()
}

pub fn front_display(cx: &mut App) -> Option<DisplayId> {
    let front = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == FRONT.get()).map(|pane| pane.window))?;
    front.update(cx, |_, window, cx| window.display(cx).map(|display| display.id())).ok().flatten()
}

pub fn report(window: &Window) -> bool {
    let (handle, visible) = (window.window_handle(), window.is_visible());
    #[cfg(target_os = "windows")]
    let native = super::window_handle::handle(window).is_some();
    #[cfg(not(target_os = "windows"))]
    let native = false;
    #[cfg(target_os = "windows")]
    if native {
        foreground_changed();
    }
    OPEN.with_borrow_mut(|open| {
        let Some(pane) = open.iter_mut().find(|pane| pane.window == handle) else {
            return window.is_window_active() && visible;
        };
        pane.visible = visible && !pane.undrawn;
        if !native {
            pane.active = window.is_window_active();
            if pane.active {
                FRONT.set(pane.id);
            }
        }
        pane.active && visible
    })
}

#[cfg(target_os = "windows")]
pub(super) fn foreground_changed() -> bool {
    use super::window_handle::{foreground, loom_window_handle};

    let front = foreground();
    if let Some(id) = front {
        FRONT.set(id);
    }
    let mut changed = false;
    OPEN.with_borrow_mut(|open| {
        for pane in open.iter_mut().filter(|pane| loom_window_handle(pane.id) != 0) {
            let active = front == Some(pane.id);
            if std::mem::replace(&mut pane.active, active) == active {
                continue;
            }
            changed = true;
            if pane.id == current() {
                window::ACTIVE.set(active);
            } else {
                KEPT.with_borrow_mut(|kept| {
                    if let Some(kept) = kept.get_mut(&pane.id) {
                        kept.window.active = active;
                    }
                });
            }
        }
    });
    changed
}

pub fn presence() -> (bool, bool) {
    OPEN.with_borrow(|open| (open.iter().any(|pane| pane.active), open.iter().any(|pane| pane.visible)))
}

pub fn a_viewer_has_the_keys() -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.active && wm::is_bare(pane.id)))
}

pub fn drawn(window: &Window, drawn: bool) -> bool {
    let handle = window.window_handle();
    OPEN.with_borrow_mut(|open| open.iter_mut().find(|pane| pane.window == handle).is_some_and(|pane| std::mem::replace(&mut pane.undrawn, !drawn) == drawn))
}

#[ffi_export]
pub fn loom_window_hidden(id: u32) -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == id && !pane.visible))
}

#[ffi_export]
pub fn loom_app_active() -> bool {
    presence().0
}

pub fn may_close(id: u32) -> bool {
    MAY_CLOSE.get().is_none_or(|ask| ask(id))
}

pub fn each_open(cx: &mut App, mut change: impl FnMut(u32, &mut Window)) {
    let open = OPEN.with_borrow(|open| open.iter().map(|pane| (pane.id, pane.window)).collect::<Vec<_>>());
    for (id, handle) in open {
        let _ = handle.update(cx, |_, window, _| change(id, window));
    }
}

pub fn refresh_all(cx: &mut App) {
    each_open(cx, |_, window| window.refresh());
}

pub fn shield(wanted: bool) -> bool {
    OPEN.with_borrow_mut(|open| {
        if let Some(pane) = open.iter_mut().find(|pane| pane.id == CURRENT.get()) {
            pane.shielded = wanted;
        }
        wanted || open.iter().any(|pane| pane.shielded)
    })
}

pub(super) fn is_shielded() -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == CURRENT.get() && pane.shielded))
}

pub fn share_requests() {
    KEPT.with_borrow_mut(|kept| kept.values_mut().for_each(|kept| window::share(&mut kept.window)));
}

#[ffi_export]
pub fn loom_host_asks() -> bool {
    let current = CURRENT.get();
    OPEN.with_borrow(|open| {
        open.iter().any(|pane| if pane.id == current { window::asks() } else { KEPT.with_borrow(|kept| kept.get(&pane.id).is_some_and(|kept| kept.window.waits())) })
    })
}

pub fn settle_others(cx: &mut App) {
    let waiting = KEPT.with_borrow(|kept| kept.iter().filter(|(_, kept)| kept.window.waits()).map(|(id, _)| *id).collect::<Vec<_>>());
    for id in waiting {
        let Some(handle) = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == id).map(|pane| pane.window)) else { continue };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| window::settle(window, cx));
        });
    }
}

pub fn asked() -> Vec<Asked> {
    let (withdrawn, asked) = CLOSING.with_borrow_mut(|closing| {
        let (withdrawn, asked): (Vec<_>, Vec<_>) = ASKED.with_borrow_mut(take).into_iter().partition(|asked| closing.contains(&asked.id));
        closing.retain(|id| withdrawn.iter().all(|asked| asked.id != *id));
        (withdrawn, asked)
    });
    withdrawn.iter().for_each(|asked| gone(asked.id));
    OPENING.with_borrow_mut(|opening| opening.extend(asked.iter().map(|asked| asked.id)));
    if !withdrawn.is_empty() {
        surface::recycle_unused();
    }
    asked
}

#[cfg(feature = "capture")]
pub fn drop_asked() {
    ASKED.take();
}

pub fn close_asked(cx: &mut App) {
    for id in CLOSING.with_borrow_mut(take) {
        let handle = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == id).map(|pane| pane.window));
        if let Some(handle) = handle {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        } else if OPENING.with_borrow(|opening| opening.contains(&id)) {
            CLOSING.with_borrow_mut(|closing| closing.push(id));
        }
    }
}

#[ffi_export]
pub fn loom_host_on_window(shown: extern "C" fn(u32), closed: extern "C" fn(u32)) {
    HOOKS.set(Some(Hooks { shown, closed }));
}

#[ffi_export]
pub fn loom_host_on_close(ask: extern "C" fn(u32) -> bool) {
    MAY_CLOSE.set(Some(ask));
}

#[ffi_export]
pub fn loom_host_open_window(id: u32, title: char_p::Ref<'_>, width: f32, height: f32, floats: bool, borderless: bool, page: u64) {
    if page != 0 && !program::invite(id, page, [width, height]) {
        return failed(id);
    }
    if id == 0 && page != 0 { return; }
    if floats { place::make_floating(id); }
    if borderless { wm::make_borderless(id); }
    ASKED.with_borrow_mut(|asked| asked.push(Asked { id, title: title.to_str().to_owned(), width, height }));
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_close_window(id: u32) {
    CLOSING.with_borrow_mut(|closing| closing.push(id));
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_select_window(id: u32) -> u32 {
    let old = CURRENT.get();
    select(id);
    old
}

#[ffi_export]
pub fn loom_host_redraw_window(id: u32, track: stage::navigation::LoomPageTrack, reason: u32) -> bool {
    if track.clock != 0 {
        return CURRENT.get() == id && stage::navigation::offer(track);
    }
    if CURRENT.get() == id && window::requested(reason, true) { return true; }
    redraw_window(id);
    true
}

pub(super) fn redraw_window(id: u32) {
    if CURRENT.get() == id {
        window::redraw_alone();
    } else if is_open(id) {
        KEPT.with_borrow_mut(|kept| kept.entry(id).or_default().window.redraw_alone());
    }
}

#[ffi_export]
pub fn loom_show_damage(on: bool) {
    if stage::SHOWS_DAMAGE.replace(on) != on {
        let open: Vec<_> = OPEN.with_borrow(|open| open.iter().map(|pane| pane.id).collect());
        for id in open {
            redraw_window(id);
        }
        window::loom_host_signal();
    }
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::{super::{pinch, text, touch}, *};
    use loom_bridge::{Input, Point};
    use gpui::{
        AppContext, Bounds, InputHandler, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseMoveEvent, PlatformInput, RequestFrameOptions, TestAppContext,
        VisualTestContext, point, px, size,
    };

    #[test]
    fn only_native_windows_with_stacking_support_offer_pin() {
        use raw_window_handle::{WaylandWindowHandle, Win32WindowHandle, XcbWindowHandle};
        use std::{num::{NonZeroIsize, NonZeroU32}, ptr::NonNull};
        assert!(supports_on_top(Win32WindowHandle::new(NonZeroIsize::MIN).into()));
        assert!(supports_on_top(XcbWindowHandle::new(NonZeroU32::MIN).into()));
        assert!(!supports_on_top(WaylandWindowHandle::new(NonNull::dangling()).into()));
    }

    #[derive(Debug, PartialEq)]
    enum Got {
        Frame(u32, f32),
        Move(u32, f32),
        Key(u32),
        Text(u32, u32),
        Up(u32),
        Shown(u32),
        Closed(u32),
    }

    thread_local! {
        static GOT: RefCell<Vec<Got>> = RefCell::default();
        static ASKS: Cell<Option<u32>> = const { Cell::new(None) };
        static STEPS: Cell<bool> = const { Cell::new(false) };
        static PAINT: RefCell<Option<Box<dyn Fn(u32)>>> = const { RefCell::new(None) };
    }

    fn got(value: Got) {
        GOT.with_borrow_mut(|got| got.push(value));
    }

    extern "C" fn frame(width: f32, _: f32, _: f32, _: f64) {
        got(Got::Frame(current(), width));
        PAINT.with_borrow(|paint| paint.iter().for_each(|paint| paint(current())));
        if STEPS.get() {
            window::loom_host_redraw();
            window::loom_host_drawing();
        }
    }
    extern "C" fn mouse(_: u32, x: f32, _: f32, _: u32, _: u32, _: u32) {
        got(Got::Move(current(), x));
        if let Some(id) = ASKS.take() {
            let old = loom_host_select_window(id);
            window::loom_host_redraw();
            loom_host_select_window(old);
        }
    }
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {
        got(Got::Key(current()));
    }
    extern "C" fn edited(_: u32, session: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32, _: u32) {
        got(Got::Text(current(), session));
    }
    extern "C" fn released(_: char_p::Raw, _: u32) {
        got(Got::Up(current()));
    }
    extern "C" fn place(_: u32, _: u32, _: u32) -> field::LoomHostRect {
        field::LoomHostRect::default()
    }
    extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
        u32::MAX
    }
    extern "C" fn shown(id: u32) {
        got(Got::Shown(id));
    }
    extern "C" fn closed(id: u32) {
        got(Got::Closed(id));
    }

    fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn two_panes(second_id: u32, test: impl FnOnce(&mut TestAppContext, AnyWindowHandle, AnyWindowHandle)) {
        panes_in(|| TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build(), second_id, test);
    }

    fn panes_in(context: fn() -> TestAppContext, second_id: u32, test: impl FnOnce(&mut TestAppContext, AnyWindowHandle, AnyWindowHandle)) {
        let _guard = media::tests::exclusive();
        surface::recycle();
        window::install_hooks(frame, mouse, scroll, key);
        field::loom_host_text_input(edited, place, index);
        loom_host_on_window(shown, closed);
        let mut cx = context();
        let first = cx.open_window(size(px(480.), px(320.)), window::screen_view).into();
        let second = cx.open_window(size(px(300.), px(200.)), move |window, cx| window::pane_view(second_id, window, cx)).into();
        draw(&mut cx, first);
        draw(&mut cx, second);
        GOT.take();
        test(&mut cx, first, second);
        drop(cx);
        HOOKS.set(None);
        PAINT.take();
        GOT.take();
        media::reset();
        assert_eq!(surface::live(), 0);
        assert!(windows().is_empty() && KEPT.with_borrow(HashMap::is_empty));
    }

    fn two(test: impl FnOnce(&mut TestAppContext, AnyWindowHandle, AnyWindowHandle)) {
        two_panes(1, test);
    }

    fn moves(cx: &mut TestAppContext, window: AnyWindowHandle, x: f32) {
        let event = MouseMoveEvent { position: point(px(x), px(10.)), pressed_button: None, modifiers: Default::default() };
        cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(event), cx)).unwrap();
    }

    fn types(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse("w->w").unwrap(), cx);
        })
        .unwrap();
    }

    #[test]
    fn one_window_is_scaled_and_the_other_is_not() {
        use super::super::place as scales;
        two(|cx, first, second| {
            scales::loom_host_scale_window(1, 1.25);
            scales::loom_host_scale_window(1, f32::NAN);
            for (id, window) in [(0, first), (1, second)] {
                cx.update_window(window, |_, window, cx| scales::scale(id, window, cx)).unwrap();
            }
            draw(cx, first);
            draw(cx, second);
            let widths = GOT.take().into_iter().filter(|got| matches!(got, Got::Frame(..))).collect::<Vec<_>>();
            assert!(widths.contains(&Got::Frame(0, 480.)) && widths.contains(&Got::Frame(1, 240.)), "{widths:?}");
            for (window, id, x) in [(first, 0, 100.), (second, 1, 80.)] {
                VisualTestContext::from_window(window, cx).simulate_mouse_move(point(px(100.), px(10.)), None, Default::default());
                assert!(GOT.take().contains(&Got::Move(id, x)), "window {id}");
            }
            scales::loom_host_scale_window(1, 1.);
        });
    }

    #[test]
    fn a_window_is_scaled_once_for_each_screen_and_keeps_its_size() {
        use super::super::place as screens;
        thread_local! { static TOLD: RefCell<Vec<(u32, f32, f32)>> = RefCell::default(); }
        extern "C" fn told(id: u32, area: screens::LoomWindowPlace) {
            TOLD.with_borrow_mut(|told| told.push((id, area.width, area.height)));
            screens::loom_host_scale_window(id, 1.5);
        }
        let (left, right) = (DisplayId::new(1), DisplayId::new(2));
        screens::loom_host_on_work_area(told);
        two(|cx, first, second| {
            assert_eq!(TOLD.take(), [(0, 1920., 1080.), (1, 1920., 1080.)]);
            draw(cx, first);
            draw(cx, second);
            assert_eq!(GOT.take().iter().filter(|got| matches!(got, Got::Frame(..))).collect::<Vec<_>>(), [&Got::Frame(0, 320.), &Got::Frame(1, 200.)]);
            cx.platform().simulate_display_added(right, None);
            cx.platform().window(second).unwrap().simulate_scale_factor_change(2.);
            for (x, screen, times) in [(1500., left, 0), (1760., left, 0), (1780., right, 1), (1775., right, 0), (1760., left, 1)] {
                let frame = Bounds::new(point(px(x), px(40.)), size(px(300.), px(200.)));
                cx.update_window(second, |_, window, _| window.set_bounds(frame, Some(screen))).unwrap();
                cx.run_until_parked();
                cx.update_window(second, |_, window, cx| screens::scale(1, window, cx)).unwrap();
                cx.run_until_parked();
                assert_eq!(TOLD.take(), vec![(1, 1920., 1080.); times], "at {x}");
                assert_eq!(cx.update_window(second, |_, window, _| window.bounds()).unwrap(), frame);
            }
            cx.platform().simulate_display_removed(left);
            assert!(TOLD.take().is_empty());
        });
        screens::forget();
        [0, 1].into_iter().for_each(|id| screens::loom_host_scale_window(id, 1.));
    }

    #[test]
    fn scaled_windows_stand_where_the_app_puts_them() {
        use super::super::place as screens;
        thread_local! { static CORNERS: RefCell<HashMap<u32, [f32; 2]>> = RefCell::default(); }
        extern "C" fn moved(x: f32, y: f32) {
            CORNERS.with_borrow_mut(|corners| corners.insert(current(), [x, y]));
        }
        let at = |x: f32, y: f32, width: f32, height: f32| Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        let screen = |id: u64, x: f32| screens::Screen { id: DisplayId::new(id), frame: at(x, 0., 1920., 1080.), work: at(x, 40., 1920., 1040.), offset: point(px(-x), px(0.)) };
        let asked = |x: f32, y: f32| screens::LoomWindowPlace { state: 0, x, y, width: 200., height: 100. };
        screens::loom_host_on_corner(moved);
        screens::SCREENS.set(vec![screen(1, 0.), screen(2, 1920.)]);
        two(|cx, first, _| {
            cx.platform().simulate_display_added(DisplayId::new(2), None);
            [0, 7, 8].into_iter().for_each(|id| screens::loom_host_scale_window(id, 1.5));
            cx.update_window(first, |_, window, cx| screens::scale(0, window, cx)).unwrap();
            for (id, place) in [(0, asked(560., 360.)), (7, asked(1520., 500.))] {
                screens::loom_host_reframe_window(id, place);
            }
            for id in [7, 8] {
                loom_host_open_window(id, c"Chat".into(), 400., 900., id == 7, false, 0);
            }
            cx.update(|cx| {
                screens::move_asked(cx);
                window::open_asked(cx);
            });
            cx.run_until_parked();
            for (id, frame) in [(0, at(360., 260., 300., 150.)), (7, at(-120., 470., 300., 150.)), (8, at(660., 0., 600., 1080.))] {
                let window = handle(id).unwrap();
                draw(cx, window);
                assert_eq!(cx.update_window(window, |_, window, _| window.bounds()).unwrap(), frame);
            }
            let corners = CORNERS.take();
            assert_eq!((corners[&0], corners[&7]), ([560., 360.], [1520., 500.]));
            cx.update_window(first, |_, window, _| window.set_bounds(at(180., 260., 300., 150.), None)).unwrap();
            cx.run_until_parked();
            cx.platform().window(first).unwrap().simulate_move_to_display(DisplayId::new(2));
            cx.run_until_parked();
            assert_eq!(CORNERS.take()[&0], [2360., 360.]);
        });
        screens::forget();
    }

    #[test]
    fn events_and_frames_belong_to_their_window() {
        two(|cx, first, second| {
            moves(cx, first, 7.);
            moves(cx, second, 9.);
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Move(0, 7.), Got::Shown(1), Got::Move(1, 9.)]);
            draw(cx, first);
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Frame(0, 480.)]);
            assert_eq!(surface::snapshot().width, 480.);
            draw(cx, second);
            assert_eq!(GOT.take(), [Got::Shown(1), Got::Frame(1, 300.)]);
            assert_eq!(surface::snapshot().width, 300.);
        });
    }

    #[test]
    fn only_an_open_window_out_of_sight_is_hidden() {
        two(|cx, first, _| {
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false; 3]);
            OPEN.with_borrow_mut(|open| open[1].visible = false);
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false, true, false]);
            cx.update_window(first, |_, window, _| report(window)).unwrap();
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false, true, false]);
        });
    }

    #[test]
    fn every_window_waits_for_its_own_frames() {
        two(|cx, first, second| {
            let ask = |cx: &mut TestAppContext, id, window| {
                loom_host_select_window(id);
                window::loom_host_redraw();
                cx.update_window(window, |_, window, cx| window::settle(window, cx)).unwrap();
            };
            ask(cx, 0, first);
            ask(cx, 1, second);
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            let third = cx.open_window(size(px(300.), px(200.)), window::screen_view).into();
            draw(cx, third);
            ask(cx, 1, third);
            cx.advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
            assert_eq!([0, 1].map(|id| loom_window_hidden(id)), [true; 2]);
            for window in [first, third] {
                cx.platform().window(window).unwrap().simulate_scheduled_frame();
            }
            cx.run_until_parked();
            assert_eq!([0, 1].map(|id| loom_window_hidden(id)), [false; 2]);
        });
    }

    #[test]
    fn a_photo_does_not_shrink_under_a_window_that_still_shows_it() {
        use media::tests::{Photo, is_reading, kept, leave, paint_scaled, wait_until};
        two(|cx, _, second| {
            let photo = Photo::new("two-windows", 800, 600);
            let id = photo.open();
            loom_host_select_window(0);
            wait_until(|| paint_scaled(id, 100., 1.));
            assert_eq!(kept(id), Some((100, 75)));
            loom_host_select_window(1);
            assert!(paint_scaled(id, 350., 2.));
            wait_until(|| kept(id) == Some((800, 600)));
            loom_host_select_window(0);
            assert!(paint_scaled(id, 100., 1.));
            leave();
            assert!(!is_reading(id));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            loom_host_select_window(0);
            leave();
            assert!(is_reading(id));
            wait_until(|| !is_reading(id));
            assert_eq!(kept(id), Some((100, 75)));
            media::reset();
        });
    }

    const BLUE: u32 = 0x0000ffff;
    const GREEN: u32 = 0x00ff00ff;
    const RED: u32 = 0xff0000ff;

    fn picture() -> u32 {
        media::image_from(&[255u8; 4], 1)
    }

    fn image(id: u32, tint: u32, side: f32) {
        media::loom_image_paint(id, 0., 0., 0., side, side, 0., 0., side, side, 0., 0., 0., 0., tint, 1., 1., None);
    }

    fn pattern(id: u32) {
        media::loom_pattern_paint(id, 1, false, 0., 0., 20., 20., 0., 0., 4., 4., 1, 0., 0., 0., 0., 1.);
    }

    fn blur(id: u32, sigma: f32) {
        media::loom_image_blur(id, 0., 0., 0., 40., 40., 0., 0., 40., 40., 0., 0., 40., 40., 0., 0., 0., 0., sigma, 0, 1.);
    }

    fn tints(id: u32) -> Vec<u32> {
        media::tests::prepared(id).into_iter().map(|(tint, _)| tint).collect()
    }

    fn paints(paint: impl Fn(u32) + 'static) {
        PAINT.set(Some(Box::new(paint)));
    }

    fn close(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
    }

    #[test]
    fn a_frame_of_one_window_keeps_the_pictures_of_the_other() {
        two(|cx, first, second| {
            let ids = [picture(), picture()];
            let mut held = || {
                [first, second].into_iter().for_each(|window| draw(cx, window));
                ids.map(media::tests::prepared)
            };
            paints(move |pane| image(ids[pane as usize], RED, 20.));
            let pictures = held();
            assert_eq!(pictures.each_ref().map(Vec::len), [1, 1]);
            assert_eq!([held(), held()], [pictures.clone(), pictures.clone()]);
            paints(move |pane| assert_ne!(media::loom_image_keep(ids[pane as usize], RED), 0));
            assert_eq!([held(), held()], [pictures.clone(), pictures]);
        });
    }

    #[test]
    fn a_frame_of_one_window_keeps_the_background_of_the_other() {
        for second_id in [1, 64] {
            two_panes(second_id, |cx, first, second| {
                let id = picture();
                let mut texture = || {
                    [first, second].into_iter().for_each(|window| draw(cx, window));
                    media::texture_id(id)
                };
                paints(move |pane| if pane == 0 { pattern(id) });
                let shown = texture();
                assert!(shown.is_some());
                assert_eq!([texture(), texture()], [shown, shown]);
                paints(|_| {});
                assert_eq!(texture(), None);
            });
        }
    }

    #[test]
    fn a_frame_of_one_window_keeps_the_blurred_pictures_of_the_other() {
        two(|cx, first, second| {
            let id = picture();
            paints(move |_| blur(id, 5.));
            draw(cx, first);
            let kept = media::tests::blurred(id);
            assert_eq!(kept.len(), 1);
            for step in 0..9u8 {
                paints(move |_| blur(id, 6. + f32::from(step)));
                draw(cx, second);
                let blurred = media::tests::blurred(id);
                assert!(blurred.contains(&kept[0]) && blurred.len() <= 3, "{step}");
            }
            close(cx, second);
            paints(move |_| blur(id, 5.));
            draw(cx, first);
            assert_eq!(media::tests::blurred(id), kept);
        });
    }

    #[test]
    fn a_frame_of_one_window_keeps_the_strips_of_a_3d_picture_in_the_other() {
        two(|cx, first, second| {
            let id = media::loom_image_create();
            let push = move || assert!(media::strips::push(id, 10, 150, &[255; 10 * 150 * 4]));
            paints(move |_| {
                push();
                image(id, 0, 20.);
            });
            [second, first].into_iter().for_each(|window| draw(cx, window));
            let strips = media::tests::strips(id);
            assert_eq!(strips.len(), 3);
            paints(move |pane| if pane == 1 { image(id, 0, 20.) });
            for window in [first, first, second, first, first] {
                draw(cx, window);
                assert_eq!(media::tests::strips(id), strips);
            }
            close(cx, second);
            draw(cx, first);
            assert!(media::tests::strips(id).is_empty());
            push();
            draw(cx, first);
            assert!(media::tests::strips(id).is_empty());
        });
    }

    #[test]
    fn the_pictures_of_a_closed_window_go_with_the_next_frame() {
        for second_id in [1, 64] {
            two_panes(second_id, |cx, first, second| {
                let [sharp, tiled] = [picture(), picture()];
                paints(move |pane| {
                    if pane == second_id {
                        image(sharp, RED, 20.);
                        pattern(tiled);
                    }
                });
                [second, first].into_iter().for_each(|window| draw(cx, window));
                assert!(tints(sharp) == [RED] && media::texture_id(tiled).is_some());
                close(cx, second);
                draw(cx, first);
                assert!(tints(sharp).is_empty() && media::texture_id(tiled).is_none());
            });
        }
    }

    #[test]
    fn a_window_that_no_longer_draws_holds_only_its_last_frame() {
        two(|cx, first, second| {
            let [shared, alone] = [picture(), picture()];
            paints(move |_| image(shared, RED, 20.));
            draw(cx, second);
            for step in 1..=40 {
                paints(move |_| [shared, alone].into_iter().for_each(|id| image(id, step << 8 | 0xff, 20.)));
                draw(cx, first);
                assert!(tints(shared).contains(&RED) && tints(shared).len() <= 3 && tints(alone).len() <= 2, "{step}");
            }
            paints(|_| {});
            [first, first].into_iter().for_each(|window| draw(cx, window));
            assert_eq!([shared, alone].map(tints), [vec![RED], vec![]]);
            [second, first].into_iter().for_each(|window| draw(cx, window));
            assert!(tints(shared).is_empty());
        });
    }

    #[test]
    fn a_picture_that_leaves_one_window_stays_in_the_other() {
        two(|cx, first, second| {
            let id = picture();
            paints(move |pane| [RED, [GREEN, BLUE][pane as usize]].into_iter().for_each(|tint| image(id, tint, 20.)));
            [first, second].into_iter().for_each(|window| draw(cx, window));
            let held = media::tests::prepared(id);
            assert_eq!(tints(id), [BLUE, GREEN, RED]);
            paints(move |pane| if pane == 0 { image(id, RED, 20.) });
            [second, first, second, first].into_iter().for_each(|window| draw(cx, window));
            assert_eq!(media::tests::prepared(id), held[2..]);
        });
    }

    #[test]
    fn two_windows_share_the_limit_of_copies() {
        two(|cx, first, second| {
            let id = picture();
            paints(move |pane| (1..=20).for_each(|tint| image(id, (tint + pane * 20) << 8 | 0xff, 20.)));
            for window in [first, second, first, second] {
                draw(cx, window);
                assert!((1..=crate::budget::PREPARED_COPY_CAP).contains(&tints(id).len()));
            }
        });
    }

    #[test]
    fn a_photo_that_left_both_windows_shrinks() {
        use media::tests::{Photo, is_reading, kept, leave, paint_scaled, wait_until};
        two(|_, _, _| {
            let photo = Photo::new("left-both-windows", 800, 600);
            let id = photo.open();
            wait_until(|| paint_scaled(id, 100., 1.));
            for (width, scale) in [(350., 2.), (100., 1.)] {
                for pane in [1, 0] {
                    loom_host_select_window(pane);
                    assert!(paint_scaled(id, width, scale));
                }
                wait_until(|| kept(id) == Some((800, 600)));
            }
            leave();
            assert!(!is_reading(id));
            loom_host_select_window(1);
            leave();
            assert!(is_reading(id));
            wait_until(|| kept(id) == Some((100, 75)));
        });
    }

    #[test]
    fn a_photo_that_grows_in_one_window_is_not_read_early_because_the_other_draws() {
        use media::tests::{Photo, is_reading, kept, wait_until};
        two(|cx, first, second| {
            let photo = Photo::new("grows-beside", 1600, 1200);
            let id = photo.open();
            let shows = |width| paints(move |pane| if pane == 1 { image(id, 0, width) });
            shows(100.);
            wait_until(|| {
                draw(cx, second);
                kept(id).is_some()
            });
            for (width, reads) in [(100., false), (105., false), (105., true)] {
                shows(width);
                draw(cx, second);
                assert_eq!(is_reading(id), reads, "{width}");
                [first, first].into_iter().for_each(|window| draw(cx, window));
            }
            wait_until(|| !is_reading(id));
        });
    }

    #[test]
    fn text_goes_to_the_field_of_its_window() {
        two(|cx, first, second| {
            loom_host_select_window(0);
            field::loom_host_field(4, false, c"abc".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 1., 16.);
            cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
            draw(cx, first);
            draw(cx, second);
            assert!(!field::active());
            GOT.take();
            types(cx, second);
            types(cx, first);
            let texts = GOT.take().into_iter().filter(|got| matches!(got, Got::Text(..))).collect::<Vec<_>>();
            assert_eq!(texts, [Got::Text(1, 0), Got::Text(0, 4)]);
            assert!(field::active());
        });
    }

    #[test]
    fn a_held_key_is_released_in_its_window() {
        two(|cx, first, second| {
            held_keys::loom_host_on_key_up(released);
            let keystroke = Keystroke::parse("w->w").unwrap();
            let down = KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false };
            let up = KeyUpEvent { keystroke };
            let mut send = |window: AnyWindowHandle, event| cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
            send(first, PlatformInput::KeyDown(down));
            GOT.take();
            send(second, PlatformInput::KeyUp(up.clone()));
            assert_eq!(GOT.take(), [Got::Shown(1)]);
            send(first, PlatformInput::KeyUp(up));
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Up(0)]);
        });
    }

    #[test]
    fn a_field_is_asked_in_its_window_after_another_one_drew() {
        two(|cx, first, second| {
            loom_host_select_window(0);
            field::loom_host_field(4, false, c"abc".into(), false, 1, 2, 0, 1, 0., 0., 1., 16.);
            cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
            let asks: [fn(&mut field::Session, &mut Window, &mut App) -> bool; 7] = [
                |field, window, cx| field.accepts_text_input(window, cx),
                |field, window, cx| field.selected_text_range(false, window, cx).is_some_and(|found| found.range == (1..2)),
                |field, window, cx| field.marked_text_range(window, cx) == Some(0..1),
                |field, window, cx| field.text_for_range(0..2, &mut None, window, cx).as_deref() == Some("ab"),
                |field, window, cx| field.text_length_utf16(window, cx) == Some(3),
                |field, window, cx| field.bounds_for_range(0..1, window, cx).is_none() && current() == 0,
                |field, window, cx| field.character_index_for_point(point(px(1.), px(1.)), window, cx).is_none() && current() == 0,
            ];
            for (index, ask) in asks.into_iter().enumerate() {
                draw(cx, second);
                assert_eq!(current(), 1);
                assert!(cx.update_window(first, |_, window, cx| ask(&mut field::Session(4), window, cx)).unwrap(), "{index}");
            }
        });
    }

    thread_local! {
        static TOLD: RefCell<Vec<(u64, Vec<u8>)>> = RefCell::default();
        static HELD: RefCell<Vec<(u64, &'static str, u64)>> = RefCell::default();
        static ASKED: Cell<usize> = const { Cell::new(0) };
        static VIEWS: RefCell<Vec<(u64, Vec<u8>)>> = RefCell::default();
        static PLANES: RefCell<Vec<(u64, Vec<u8>)>> = RefCell::default();
        static SPOKEN: RefCell<Vec<(&'static str, u64, &'static str)>> = RefCell::default();
        static NOTICE: Cell<Option<&'static str>> = const { Cell::new(None) };
        static ABOUT: RefCell<Vec<Vec<u8>>> = RefCell::default();
        static PHRASE: RefCell<Vec<(u64, u64, Option<&'static str>)>> = RefCell::default();
    }

    extern "C" fn answers(host: u64, kind: u32, request: u64, length: usize) {
        if kind == 32 {
            let mut bytes = vec![0; length];
            assert!(loom_bridge::loom_bridge_read(request, bytes.as_mut_ptr(), length));
            TOLD.with_borrow_mut(|told| told.push((host, bytes)));
        } else if kind == 33 && length > 0 {
            let mut about = vec![0; length];
            assert!(loom_bridge::loom_bridge_read(request, about.as_mut_ptr(), length));
            for (slot, id, label) in SPOKEN.with_borrow(Clone::clone) {
                if about[0] == 1 && about[34..] == *slot.as_bytes() {
                    let [x, y, w, h] = [2, 10, 18, 26].map(|at| f64::from_le_bytes(about[at..at + 8].try_into().unwrap()) as f32);
                    let node = access::LoomAccessNode { x, y, w, h, role: 1, flags: loom_bridge::Allowed::PRESS.0, value: 0., low: 0., high: 0., jump: 0. };
                    access::loom_access_node(id, 0, node, std::ffi::CString::new(label).unwrap().as_c_str().into(), c"".into(), c"".into());
                }
            }
            if about == [3] && let Some(notice) = NOTICE.get() {
                loom_bridge::loom_page_answer(request, notice.as_ptr(), notice.len());
            }
            ABOUT.with_borrow_mut(|told| told.push(about));
        } else if kind == 33 {
            ASKED.set(ASKED.get() + 1);
            let held = HELD.with_borrow(|held| held.iter().filter(|(at, ..)| *at == host).map(|&(_, slot, page)| {
                [&(slot.len() as u32).to_le_bytes(), slot.as_bytes(), &page.to_le_bytes(), &[0]].concat()
            }).collect::<Vec<_>>());
            let views = VIEWS.with_borrow(|views| views.iter().find(|(at, _)| *at == host).map(|(_, views)| views.clone()));
            let has_views = [views.is_some().into()];
            let planes = PLANES.with_borrow(|planes| planes.iter().find(|(at, _)| *at == host).map(|(_, planes)| planes.clone())).unwrap_or_else(|| 0_u32.to_le_bytes().into());
            let reply = [&(held.len() as u32).to_le_bytes(), &*held.concat(), &has_views, &*planes, &*views.unwrap_or_default()].concat();
            loom_bridge::loom_page_answer(request, reply.as_ptr(), reply.len());
        } else if kind == 29 {
            let Some((page, text)) = PHRASE.with_borrow(|phrase| phrase.iter().find(|(at, ..)| *at == host).map(|&(_, page, text)| (page, text))) else { return };
            let reply = [text.unwrap_or_default().as_bytes(), &[text.is_some().into()], &page.to_le_bytes()].concat();
            loom_bridge::loom_page_answer(request, reply.as_ptr(), reply.len());
        } else if kind == 19 {
            let reply = [b"LPI1\x06\x03\0\0\0\x01\x05".to_vec(), (LINK.len() as u32).to_le_bytes().to_vec(), LINK.into(), vec![0]].concat();
            loom_bridge::loom_page_answer(request, reply.as_ptr(), reply.len());
        } else if matches!(kind, 0 | 1 | 6 | 10 | 27) {
            let reply = [b"LPI1\x06\x02\0\0\0".to_vec(), [40_i64, 16].map(|side| [vec![3], side.to_le_bytes().to_vec()].concat()).concat()].concat();
            loom_bridge::loom_page_answer(request, reply.as_ptr(), reply.len());
        }
    }

    fn page_of(host: u64, document: &str) -> u64 {
        page_with(host, document, &[])
    }

    fn page_with(host: u64, document: &str, rest: &[Vec<u8>]) -> u64 {
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let list = |items: &[Vec<u8>]| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let bytes = loom_compiler::compile(document, &options).unwrap().document.encoded().unwrap();
        let surface = list(&[int(200), int(100), int(0), int(1), int(1), int(4096 | 512), vec![0], int(1)]);
        let config = [b"LPI1".to_vec(), list(&[&[surface, list(&[]), list(&[]), vec![7, 0, 0, 0, 0], vec![0]], rest].concat())].concat();
        let page = loom_bridge::loom_page_open_hosted(bytes.as_ptr(), bytes.len(), 2, config.as_ptr(), config.len(), host, Some(answers)).answer;
        assert_eq!((page.state, page.reason), (0, 0));
        page.id
    }

    fn open_pages(cx: &mut TestAppContext, pages: &[(u32, u64)]) {
        for &(id, page) in pages {
            loom_host_open_window(id, c"Page".into(), 200., 100., false, false, page);
        }
        cx.update(window::open_asked);
        cx.run_until_parked();
        for &(id, _) in pages {
            draw(cx, handle(id).unwrap());
        }
        TOLD.take();
        GOT.take();
    }

    fn click(cx: &mut TestAppContext, window: AnyWindowHandle) {
        click_at(cx, window, 50.);
    }

    fn click_at(cx: &mut TestAppContext, window: AnyWindowHandle, y: f32) {
        VisualTestContext::from_window(window, cx).simulate_click(point(px(100.), px(y)), Default::default());
        cx.run_until_parked();
        draw(cx, window);
    }

    fn taps(page: u64) -> Option<String> {
        loom_bridge::with_page_snapshot(page, |page| format!("{:?}", page.session.state()[0]))
    }

    const LINK: &str = "https://example.org/a?b=1";

    const SECRET: &str = r#"TextField("Password").secure(true).secretField("password").frame(width: 90, height: 30).fillWidth().fillHeight()"#;
    const TAPS: &str = "state taps = 0\nRect().fillWidth().fillHeight().onTap { taps = taps + 1; emit(\"tapped\", taps) }";

    #[test]
    fn a_page_for_the_first_window_waits_for_it_and_opens_no_other() {
        let asked = || super::ASKED.with_borrow(|asked| asked.iter().map(|asked| asked.id).collect::<Vec<_>>());
        let page = page_of(7, TAPS);
        loom_host_open_window(0, c"Page".into(), 200., 100., false, false, page);
        assert!(asked().is_empty());
        assert!(loom_bridge::seat_page(page).is_none(), "the page waits for the window");
        program::enter(0);
        assert!(loom_bridge::seat_page(page).is_none(), "the first window holds the page");
        program::leave();
        assert!(loom_bridge::seat_page(page).is_some(), "the page is free when the window goes");
        loom_bridge::unseat_page(page);
        loom_host_open_window(0, c"Empty".into(), 200., 100., false, false, 0);
        assert_eq!(asked(), [0]);
        super::ASKED.take();
    }

    #[test]
    fn a_window_with_a_page_keeps_its_input_and_the_host_keeps_the_rest() {
        two(|cx, first, _| {
            let pages = [page_of(7, TAPS), page_of(8, TAPS)];
            open_pages(cx, &[(7, pages[0]), (8, pages[1])]);
            let fresh = taps(pages[1]);
            for (at, other, host) in [(0, 1, 7), (1, 0, 8)] {
                let before = pages.map(taps);
                click(cx, handle(host).unwrap());
                let told = TOLD.take();
                assert!(told.iter().all(|(to, _)| *to == u64::from(host)), "window {host}");
                assert_eq!(told.iter().filter(|(_, told)| told.windows(6).any(|part| part == b"tapped")).count(), 1);
                assert_ne!(taps(pages[at]), before[at]);
                assert_eq!(taps(pages[other]), before[other]);
                assert!(GOT.take().iter().all(|got| matches!(got, Got::Shown(_))), "the host is not asked about window {host}");
            }
            assert_ne!(taps(pages[1]), fresh);
            let before = pages.map(taps);
            moves(cx, first, 7.);
            types(cx, first);
            draw(cx, first);
            let got = GOT.take();
            assert!(got.contains(&Got::Move(0, 7.)) && got.contains(&Got::Frame(0, 480.)), "{got:?}");
            assert!(TOLD.take().is_empty());
            assert_eq!(pages.map(taps), before);
            assert!(pages.into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    const OUTER: &str = "state spare = 0\nMedia(\"inner\").frame(width: 200, height: 100)";

    fn stir(page: u64) {
        thread_local! { static NEXT: Cell<i64> = const { Cell::new(1) }; }
        NEXT.set(NEXT.get() + 1);
        let change = [Input::Int(loom_bridge::commands::SET), Input::Int(0), Input::Int(NEXT.get())];
        assert!(loom_bridge::command_page(page, &[Input::Text("send"), Input::Double(0.), Input::List(&change), Input::Bool(false)]).is_some());
    }

    #[test]
    fn a_page_of_a_window_holds_the_pages_its_host_names() {
        two(|cx, _, _| {
            let [outer, inner, alone] = [page_of(7, OUTER), page_of(8, TAPS), page_of(9, TAPS)];
            HELD.set(vec![(7, "inner", inner)]);
            open_pages(cx, &[(7, outer), (9, alone)]);
            assert!(loom_bridge::seat_page(inner).is_none(), "a held page stands in no other window");
            let before = taps(inner);
            click(cx, handle(7).unwrap());
            let told = TOLD.take();
            assert!(!told.is_empty() && told.iter().all(|(to, _)| *to == 8), "its own host hears about it");
            assert_ne!(taps(inner), before);
            draw(cx, handle(7).unwrap());
            ASKED.set(0);
            for _ in 0..3 {
                draw(cx, handle(7).unwrap());
            }
            assert_eq!(ASKED.get(), 0, "a repaint asks nothing");
            click(cx, handle(9).unwrap());
            stir(alone);
            draw(cx, handle(9).unwrap());
            assert_eq!(ASKED.get(), 0, "a window without host views is never asked");
            HELD.take();
            stir(outer);
            draw(cx, handle(7).unwrap());
            assert!(ASKED.get() > 0);
            assert!(loom_bridge::seat_page(inner).is_some(), "a page that its host takes back is free");
            assert!([outer, inner, alone].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    fn told_hosts() -> Vec<u64> {
        let mut hosts = TOLD.take().iter().filter(|(_, told)| told.windows(6).any(|part| part == b"tapped")).map(|(host, _)| *host).collect::<Vec<_>>();
        hosts.dedup();
        hosts
    }

    fn views(value: i64) -> Vec<u8> {
        let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
        let change = [b"\x06\x03\0\0\0".to_vec(), int(loom_bridge::commands::SET), int(0), int(value)].concat();
        [b"LPI1\x06\x04\0\0\0\x05\x04\0\0\0send\0".to_vec(), change, vec![1]].concat()
    }

    #[test]
    fn a_page_renders_again_only_when_its_host_changed_the_views() {
        two(|cx, _, _| {
            let [outer, inner] = [page_of(7, OUTER), page_of(8, TAPS)];
            HELD.set(vec![(7, "inner", inner)]);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            let frame = |cx: &mut TestAppContext| {
                draw(cx, window);
                ASKED.set(0);
                super::super::program::RENDERS.take();
                stir(inner);
                draw(cx, window);
                draw(cx, window);
                (ASKED.get(), super::super::program::RENDERS.take()[&outer])
            };
            let unchanged = frame(cx);
            assert!(unchanged.0 > 0);
            VIEWS.set(vec![(7, views(1005))]);
            let spare = taps(outer);
            let changed = frame(cx);
            assert_eq!((changed, taps(outer) != spare), ((unchanged.0, unchanged.1 + 1), true), "changed views are drawn once more");
            assert_eq!(frame(cx), unchanged, "the same views are not");
            VIEWS.set(vec![(7, views(1006))]);
            stir(outer);
            ASKED.set(0);
            super::super::program::RENDERS.take();
            draw(cx, window);
            assert!(super::super::program::RENDERS.take()[&outer] > ASKED.get(), "changed views are drawn in the same frame");
            VIEWS.take();
            HELD.take();
            assert!([outer, inner].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    fn stir_host(page: u64) {
        assert!(loom_bridge::command_page(page, &[Input::Text("mediaChanged"), Input::List(&[]), Input::Bool(true)]).is_some());
    }

    #[test]
    fn a_host_that_moved_its_views_is_asked_once_and_a_playing_view_never() {
        two(|cx, _, _| {
            let outer = page_of(7, OUTER);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            let frames = |cx: &mut TestAppContext, count: usize| {
                ASKED.set(0);
                super::super::program::RENDERS.take();
                let before = loom_bridge::with_page_snapshot(outer, |page| page.session.revision());
                (0..count).for_each(|_| draw(cx, window));
                let is_same = before == loom_bridge::with_page_snapshot(outer, |page| page.session.revision());
                (ASKED.get(), super::super::program::RENDERS.take()[&outer], is_same)
            };
            draw(cx, window);
            assert_eq!(frames(cx, 60), (0, 60, true), "a window without views");
            stir(outer);
            assert_eq!(frames(cx, 1).0, 0, "an ordinary change asks nothing");
            VIEWS.set(vec![(7, views(1005))]);
            stir_host(outer);
            assert_eq!(frames(cx, 1), (1, 2, false), "the first view is seen and drawn in the same frame");
            assert_eq!(frames(cx, 60), (0, 60, true), "a video in a view");
            stir_host(outer);
            stir_host(outer);
            assert_eq!(frames(cx, 3), (1, 3, true), "the same views build nothing");
            VIEWS.set(vec![(7, views(1006))]);
            stir_host(outer);
            assert_eq!(frames(cx, 3), (1, 4, false), "moved views build the page once");
            VIEWS.take();
            stir_host(outer);
            assert_eq!(frames(cx, 3).0, 1, "the last view has gone");
            stir(outer);
            assert_eq!(frames(cx, 1).0, 0);
            assert!(loom_bridge::loom_bridge_free(outer));
        });
    }

    #[test]
    fn a_host_with_views_and_no_pages_is_asked_when_its_page_changes() {
        two(|cx, _, _| {
            let outer = page_of(7, OUTER);
            VIEWS.set(vec![(7, views(1005))]);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            draw(cx, window);
            ASKED.set(0);
            draw(cx, window);
            assert_eq!(ASKED.get(), 0);
            stir(outer);
            draw(cx, window);
            assert!(ASKED.get() > 0);
            VIEWS.take();
            assert!(loom_bridge::loom_bridge_free(outer));
        });
    }

    #[test]
    fn a_host_with_views_follows_a_scroll_of_its_page() {
        const ROWS: &str = "ScrollView { VStack(spacing: 0) { Media(\"view\").frame(width: 200, height: 60)\nRect().frame(width: 200, height: 900) } }.frame(width: 200, height: 100)";
        two(|cx, _, _| {
            let page = page_of(7, ROWS);
            VIEWS.set(vec![(7, vec![])]);
            open_pages(cx, &[(7, page)]);
            let window = handle(7).unwrap();
            draw(cx, window);
            ASKED.set(0);
            let event = gpui::ScrollWheelEvent { position: point(px(100.), px(50.)), delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-10.))), ..Default::default() };
            VisualTestContext::from_window(window, cx).simulate_event(event);
            draw(cx, window);
            assert!(ASKED.get() > 0);
            draw(cx, window);
            ASKED.set(0);
            draw(cx, window);
            assert_eq!(ASKED.get(), 0, "a page at rest asks nothing");
            VIEWS.take();
            assert!(loom_bridge::loom_bridge_free(page));
        });
    }

    #[test]
    fn a_screen_reader_hears_the_views_of_the_host_in_their_place_and_acts_only_on_what_it_heard() {
        const PAGE: &str = r#"state spare = 0
            VStack(spacing: 0) {
                Text("Above")
                Media("view").frame(width: 200, height: 10)
                Text("Between")
                Media("waits").frame(width: 200, height: 10).busy(true)
                VStack { Media("guarded").frame(width: 200, height: 10) }.preventsCapture()
                if spare > 900 { Media("late").frame(width: 200, height: 10) }
                Media("plain").frame(width: 10, height: 10)
                Text("Below")
            }"#;
        two(|cx, _, _| {
            let page = page_of(7, PAGE);
            VIEWS.set(vec![(7, vec![])]);
            SPOKEN.set(vec![("view", 1 << 40, "First"), ("view", 1 << 41, "Second"), ("waits", 1 << 42, "Waits"), ("guarded", 1 << 43, "Guarded"), ("late", 1 << 44, "Late")]);
            open_pages(cx, &[(7, page)]);
            let window = handle(7).unwrap();
            let hear = |cx: &mut TestAppContext| {
                draw(cx, window);
                cx.update_window(window, |_, window, _| {
                    enter(window);
                    ABOUT.take();
                    let told = program::tests::spoken_in_window();
                    told.into_iter().map(|(_, _, label)| label).filter(|label| !label.is_empty()).collect::<Vec<_>>()
                }).unwrap()
            };
            let act = |cx: &mut TestAppContext, id, action, text| {
                cx.update_window(window, |_, window, _| {
                    enter(window);
                    ABOUT.take();
                    program::tests::act_in_window(id, 0, action, text);
                    ABOUT.take()
                }).unwrap()
            };
            assert_eq!(hear(cx), ["Above", "First", "Second", "Between", "Waits", "Below"], "in the order of the page, nothing protected");
            let told = act(cx, 1 << 41, 0, "word");
            assert_eq!(told, [[&[2][..], &(1_u64 << 41).to_le_bytes(), &[0; 8], &f64::NAN.to_le_bytes(), b"word"].concat()]);
            assert!(act(cx, 1 << 42, 0, "").is_empty(), "a view that waits takes nothing");
            assert!(act(cx, 1 << 43, 0, "").is_empty() && act(cx, 1 << 44, 0, "").is_empty(), "nor does one that was not heard");
            SPOKEN.set(vec![("view", 1 << 40, "First")]);
            assert_eq!(act(cx, 1 << 41, 0, "").len(), 1, "until the next reading");
            assert_eq!(hear(cx), ["Above", "First", "Between", "Below"]);
            assert!(act(cx, 1 << 41, 0, "").is_empty(), "the view is gone");
            VIEWS.take();
            stir(page);
            assert_eq!(hear(cx), ["Above", "Between", "Below"], "a host without views is not asked");
            assert!(ABOUT.take().is_empty() && act(cx, 1 << 40, 0, "").is_empty());
            SPOKEN.take();
            assert!(loom_bridge::loom_bridge_free(page));
        });
    }

    #[test]
    fn a_held_page_holds_pages_of_its_own_host() {
        two(|cx, _, _| {
            let [outer, middle, inner] = [page_of(7, OUTER), page_of(8, OUTER), page_of(9, TAPS)];
            HELD.set(vec![(7, "inner", middle), (8, "inner", inner)]);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            click(cx, window);
            assert_eq!(told_hosts(), [9]);
            HELD.set(vec![(7, "inner", middle)]);
            stir(middle);
            draw(cx, window);
            assert!(loom_bridge::seat_page(inner).is_some(), "the middle host took its page back");
            loom_bridge::unseat_page(inner);
            HELD.set(vec![(7, "inner", middle), (8, "inner", inner)]);
            stir(middle);
            draw(cx, window);
            draw(cx, window);
            click(cx, window);
            assert_eq!(told_hosts(), [9]);
            HELD.take();
            stir(outer);
            draw(cx, window);
            assert!([middle, inner].into_iter().all(|page| loom_bridge::seat_page(page).is_some()), "both are free");
            assert!([outer, middle, inner].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    const PAIR: &str = "state spare = 0\nVStack(spacing: 0) { Media(\"high\").frame(width: 200, height: 50)\nMedia(\"low\").frame(width: 200, height: 50) }";

    #[test]
    fn two_held_pages_change_their_slots_in_one_frame() {
        two(|cx, _, _| {
            let [outer, one, other] = [page_of(7, PAIR), page_of(8, TAPS), page_of(9, TAPS)];
            HELD.set(vec![(7, "high", one), (7, "low", other)]);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            let clicks = |cx: &mut TestAppContext, expected: [&[u64]; 2]| {
                for (y, expected) in [25., 75.].into_iter().zip(expected) {
                    click_at(cx, window, y);
                    assert_eq!(told_hosts(), expected, "{y}");
                }
            };
            clicks(cx, [&[8], &[9]]);
            let state = [one, other].map(taps);
            HELD.set(vec![(7, "low", one), (7, "high", other)]);
            stir(outer);
            draw(cx, window);
            assert_eq!([one, other].map(taps), state);
            clicks(cx, [&[9], &[8]]);
            HELD.set(vec![(7, "high", one)]);
            stir(outer);
            draw(cx, window);
            clicks(cx, [&[8], &[]]);
            assert!(loom_bridge::seat_page(other).is_some());
            HELD.take();
            assert!([outer, one, other].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    fn entry(slot: &str, kind: u8, body: &[&[u8]]) -> Vec<u8> {
        [&(slot.len() as u32).to_le_bytes(), slot.as_bytes(), &[kind], &body.concat()].concat()
    }

    fn lifted(slot: &str, page: u64) -> Vec<u8> {
        entry(slot, 0, &[&page.to_le_bytes()])
    }

    fn raised(slot: &str, page: u64) -> Vec<u8> {
        entry(slot, 1, &[&page.to_le_bytes()])
    }

    fn scrolled(slot: &str, page: u64, scroll: u64) -> Vec<u8> {
        entry(slot, 2, &[&page.to_le_bytes(), &scroll.to_le_bytes()])
    }

    fn presented(slot: &str, page: u64, root: u64, origin: [f64; 2], is_foreground: bool) -> Vec<u8> {
        entry(slot, 3, &[&page.to_le_bytes(), &root.to_le_bytes(), &origin.map(f64::to_le_bytes).concat(), &[is_foreground.into()]])
    }

    fn planes(entries: &[Vec<u8>]) -> Vec<u8> {
        [(entries.len() as u32).to_le_bytes().to_vec(), entries.concat()].concat()
    }

    fn named(page: u64, name: &str) -> u64 {
        let answer = loom_bridge::ask_page(page, &[Input::Text("lentRow"), Input::Text(name)]).unwrap();
        u64::from_le_bytes(answer[..8].try_into().unwrap())
    }

    fn pictured(planted: impl FnOnce() -> (u64, Vec<(&'static str, u64)>, Vec<u8>, Vec<u64>), test: impl FnOnce(&dyn Fn(u32, u32) -> [u8; 3]) + 'static) {
        panes_in(window::capture_context, 1, |cx, _, _| {
            let (outer, held, entries, mut pages) = planted();
            HELD.set(held.iter().map(|&(slot, page)| (7, slot, page)).collect());
            PLANES.set(vec![(7, entries)]);
            open_pages(cx, &[(7, outer)]);
            let window = handle(7).unwrap();
            for _ in 0..3 {
                draw(cx, window);
            }
            let image = cx.update_window(window, |_, window, _| window.render_to_image().unwrap()).unwrap();
            let width = image.size().width.0 as u32;
            let (scale, bytes) = (width / 200, image.into_bytes());
            test(&|x, y| {
                let [blue, green, red, _] = bytes.as_chunks::<4>().0[(y * scale * width + x * scale) as usize];
                [red, green, blue]
            });
            HELD.take();
            PLANES.take();
            pages.push(outer);
            assert!(pages.into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    const RED_DOT: [u8; 3] = [255, 0, 0];
    const GREEN_DOT: [u8; 3] = [0, 255, 0];
    const BLUE_DOT: [u8; 3] = [0, 0, 255];
    const YELLOW_DOT: [u8; 3] = [255, 255, 0];
    const MAGENTA_DOT: [u8; 3] = [255, 0, 255];
    const WHITE_DOT: [u8; 3] = [255, 255, 255];
    const LAYERED: &str = r##"ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 100, height: 100).belowNatives()
        Rect().fill("#00ff00").frame(width: 80, height: 40)
        Rect().fill("#0000ff").frame(width: 20, height: 20).aboveNatives()
    }.frame(width: 100, height: 100)"##;
    const VIEW: &str = r##"Rect().fill("#ffff00").frame(width: 60, height: 60)"##;

    fn stack(slots: &str) -> String {
        format!("ZStack(alignment: .topLeading) {{ {slots} }}.frame(width: 200, height: 100, alignment: .topLeading)")
    }

    const OVER_VIEW: &str = r#"Media("page").frame(width: 100, height: 100)
        Media("view").frame(width: 60, height: 60)
        Media("page.lifted").frame(width: 100, height: 100)
        Media("page.raised").frame(width: 100, height: 100)"#;

    #[test]
    fn a_lifted_element_lies_above_the_view_and_the_view_above_the_page() {
        pictured(|| {
            let [outer, page, view] = [page_of(7, &stack(OVER_VIEW)), page_of(8, LAYERED), page_of(9, VIEW)];
            let entries = planes(&[lifted("page.lifted", page), raised("page.raised", page)]);
            (outer, vec![("page", page), ("view", view)], entries, vec![page, view])
        }, |pixel| {
            assert_eq!(pixel(40, 30), GREEN_DOT, "lifted over the view");
            assert_eq!(pixel(50, 50), YELLOW_DOT, "the view over the page");
            assert_eq!(pixel(10, 10), BLUE_DOT, "the raised part is not under the view");
            assert_eq!(pixel(80, 80), RED_DOT, "the page");
        });
    }

    #[test]
    fn a_page_names_the_parts_of_its_view_and_of_its_scroll_views() {
        two(|_, _, _| {
            let [plain, scrolls] = [page_of(8, VIEW), page_of(9, SCROLLS)];
            let [one, two] = ["one", "two"].map(|name| named(scrolls, name));
            let part = |page, scroll: Option<u64>| {
                let scroll = scroll.map_or(Input::Null, |id| Input::Int(id as i64));
                loom_bridge::ask_page(page, &[Input::Text("raisedPart"), scroll]).unwrap()[0]
            };
            assert_eq!((part(plain, None), part(scrolls, None)), (0, 2), "a view of its own only over natives");
            assert_eq!(part(scrolls, Some(one)), 0, "a scroll view the page was not asked to raise");
            let over = [two, one].into_iter().flat_map(|id| [Input::Int(0), Input::Int(id as i64)]).collect::<Vec<_>>();
            assert!(loom_bridge::ask_page(scrolls, &[Input::Text("raiseInScrolls"), Input::List(&over), Input::List(&[])]).is_some());
            assert_eq!((part(scrolls, Some(two)), part(scrolls, Some(one))), (3, 4));
            assert!([plain, scrolls].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    const SCROLLS: &str = r##"ZStack(alignment: .topLeading) {
        ScrollView { Rect().fill("#00ff00").frame(width: 30, height: 30).aboveNatives() }.frame(width: 50, height: 100).id("one")
        ScrollView { Rect().fill("#0000ff").frame(width: 30, height: 30).aboveNatives() }.frame(width: 50, height: 100).margin(leading: 50).id("two")
    }.frame(width: 100, height: 100, alignment: .topLeading)"##;

    #[test]
    fn each_scroll_host_of_a_page_has_its_own_part() {
        pictured(|| {
            let slots = r#"Media("page").frame(width: 100, height: 100)
                Media("page.two").frame(width: 100, height: 100)
                Media("view").frame(width: 100, height: 100)
                Media("page.one").frame(width: 100, height: 100)"#;
            let [outer, page, view] = [page_of(7, &stack(slots)), page_of(8, SCROLLS), page_of(9, r##"Rect().fill("#ffff00").frame(width: 100, height: 100)"##)];
            let [one, two] = ["one", "two"].map(|name| named(page, name));
            let list = |ids: &[u64]| ids.iter().flat_map(|&id| [Input::Int(0), Input::Int(id as i64)]).collect::<Vec<_>>();
            let over = list(&[one, two]);
            assert!(loom_bridge::ask_page(page, &[Input::Text("hostedPlanes"), Input::Int(1), Input::List(&[]), Input::List(&[])]).is_some());
            assert_eq!(loom_bridge::ask_page(page, &[Input::Text("raiseInScrolls"), Input::List(&over), Input::List(&[])]).unwrap(), [1]);
            let entries = planes(&[scrolled("page.two", page, two), scrolled("page.one", page, one)]);
            (outer, vec![("page", page), ("view", view)], entries, vec![page, view])
        }, |pixel| {
            assert_eq!(pixel(10, 10), GREEN_DOT, "the first scroll view is drawn in the slot over the view");
            assert_eq!(pixel(60, 10), YELLOW_DOT, "the second stays under the view");
        });
    }

    const CARD: &str = r##"ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff00ff").frame(width: 40, height: 40)
            Rect().fill("#00ff00").frame(width: 10, height: 10).aboveNatives()
        }.id("card")
    }.frame(width: 100, height: 100, alignment: .topLeading)"##;
    const SHOWN: &str = r#"Media("view.presented").frame(width: 100, height: 100)
        Media("view").frame(width: 30, height: 30)
        Media("view.foreground").frame(width: 100, height: 100)"#;

    #[test]
    fn a_presented_element_stands_at_its_origin_behind_the_view_and_in_front_of_it() {
        pictured(|| {
            let [outer, source, view] = [page_of(7, &stack(SHOWN)), page_of(8, CARD), page_of(9, VIEW)];
            let card = named(source, "card");
            let entries = planes(&[presented("view.foreground", source, card, [20., 10.], true), presented("view.presented", source, card, [20., 10.], false)]);
            (outer, vec![("view", view)], entries, vec![source, view])
        }, |pixel| {
            assert_eq!(pixel(25, 15), GREEN_DOT, "the foreground part in front");
            assert_eq!(pixel(25, 25), YELLOW_DOT, "the rest behind the view");
            assert_eq!(pixel(55, 45), MAGENTA_DOT, "behind, past the view, at its origin");
            assert_eq!(pixel(65, 45), WHITE_DOT, "nothing past its size");
        });
    }

    #[test]
    fn a_presented_element_that_prevents_capture_is_not_in_the_picture_of_an_unshielded_window() {
        for (card, is_protected) in [(".id(\"card\")", false), (".preventsCapture().id(\"card\")", true)] {
            pictured(move || {
                let slots = r#"Media("card.presented").frame(width: 100, height: 100)"#;
                let [outer, source] = [page_of(7, &stack(slots)), page_of(8, &CARD.replace(".id(\"card\")", card))];
                let entries = planes(&[presented("card.presented", source, named(source, "card"), [0., 0.], false)]);
                (outer, Vec::new(), entries, vec![source])
            }, move |pixel| assert_eq!(pixel(25, 25) == MAGENTA_DOT, !is_protected, "{is_protected}"));
        }
    }

    #[test]
    fn the_part_over_natives_has_a_slot_of_its_own_above_the_view() {
        pictured(|| {
            let slots = r#"Media("page").frame(width: 100, height: 100)
                Media("page.lifted").frame(width: 100, height: 100)
                Media("view").frame(width: 60, height: 60)
                Media("page.raised").frame(width: 100, height: 100)"#;
            let [outer, page, view] = [page_of(7, &stack(slots)), page_of(8, LAYERED), page_of(9, VIEW)];
            let entries = planes(&[lifted("page.lifted", page), raised("page.raised", page)]);
            (outer, vec![("page", page), ("view", view)], entries, vec![page, view])
        }, |pixel| {
            assert_eq!(pixel(10, 10), BLUE_DOT, "the raised part over the view");
            assert_eq!(pixel(40, 30), YELLOW_DOT, "the lifted part under it");
        });
    }

    #[test]
    fn a_blink_and_dust_reach_the_renderer() {
        pictured(|| {
            let slots = r#"Media("caret").frame(width: 20, height: 40)
                Media("words").frame(width: 100, height: 40).margin(leading: 40)"#;
            let outer = page_of(7, &stack(slots));
            let numbers = |values: &[f64]| values.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<_>>();
            let red = 0xff0000ff_u32.to_le_bytes();
            let blink = entry("caret", 4, &[&red, &numbers(&[0., 1e9])]);
            let word = [numbers(&[0., 0., 100., 40., 6000.]), 7_u64.to_le_bytes().to_vec(), numbers(&[-100., 1e9])].concat();
            let dust = entry("words", 5, &[&numbers(&[100., 40.]), &red, &numbers(&[1.]), &[1], &1_u32.to_le_bytes(), &word]);
            (outer, Vec::new(), planes(&[blink, dust]), Vec::new())
        }, |pixel| {
            assert_eq!(pixel(10, 20), RED_DOT, "the blink");
            let specks = (40..140).flat_map(|x| (0..40).map(move |y| (x, y))).filter(|&(x, y)| pixel(x, y) != WHITE_DOT).count();
            assert!(specks > 20, "{specks}");
        });
    }

    #[test]
    fn an_answer_with_a_count_or_a_length_past_its_end_is_refused_whole() {
        two(|cx, _, _| {
            let [outer, inner] = [page_of(7, OUTER), page_of(8, TAPS)];
            HELD.set(vec![(7, "inner", inner)]);
            let cut = |bytes: &[u8]| bytes[..bytes.len() - 1].to_vec();
            let word = entry("w", 5, &[&[0; 16], &[0; 4], &[0; 8], &[1], &u32::MAX.to_le_bytes()]);
            let broken = [
                u32::MAX.to_le_bytes().to_vec(),
                [1_u32.to_le_bytes().to_vec(), u32::MAX.to_le_bytes().to_vec()].concat(),
                cut(&planes(&[lifted("slot", inner)])),
                planes(&[word]),
                planes(&[entry("slot", 6, &[])]),
            ];
            for (index, entries) in broken.into_iter().enumerate() {
                PLANES.set(vec![(7, entries)]);
                open_pages(cx, &[(7, outer)]);
                assert!(loom_bridge::seat_page(inner).is_some(), "{index}");
                loom_bridge::unseat_page(inner);
                close(cx, handle(7).unwrap());
            }
            PLANES.take();
            open_pages(cx, &[(7, outer)]);
            assert!(loom_bridge::seat_page(inner).is_none(), "a whole answer is taken");
            HELD.take();
            close(cx, handle(7).unwrap());
            assert!([outer, inner].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    #[test]
    fn a_page_closed_while_it_is_held_leaves_its_window() {
        for is_forgotten in [true, false] {
            two(|cx, _, _| {
                let [outer, one, other] = [page_of(7, PAIR), page_of(8, TAPS), page_of(9, TAPS)];
                HELD.set(vec![(7, "high", one), (7, "low", other)]);
                open_pages(cx, &[(7, outer)]);
                let window = handle(7).unwrap();
                assert!(loom_bridge::loom_bridge_free(one));
                if is_forgotten {
                    HELD.set(vec![(7, "low", other)]);
                }
                for (y, expected) in [(25., &[][..]), (75., &[9])] {
                    click_at(cx, window, y);
                    assert_eq!(told_hosts(), expected, "{y} {is_forgotten}");
                }
                loom_host_select_window(7);
                assert_eq!(is_shielded(), !is_forgotten, "a page nobody can read is taken for a secret one");
                loom_host_select_window(0);
                HELD.take();
                close(cx, window);
                assert!([outer, other].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
            });
        }
    }

    #[test]
    fn a_secret_field_of_a_held_page_shields_its_window() {
        two(|cx, _, _| {
            let [outer, inner] = [page_of(7, OUTER), page_of(8, SECRET)];
            HELD.set(vec![(7, "inner", inner)]);
            open_pages(cx, &[(7, outer)]);
            loom_host_select_window(7);
            assert!(!is_shielded());
            click(cx, handle(7).unwrap());
            loom_host_select_window(7);
            assert!(is_shielded());
            loom_host_select_window(0);
            assert!(shield(false), "a picture of the app stays covered");
            HELD.take();
            let window = handle(7).unwrap();
            close(cx, window);
            assert!([outer, inner].into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    #[test]
    fn a_page_of_a_window_scrolls_itself_and_its_host_hears_nothing_of_it() {
        const ROWS: &str = "import scroll\nstate taps = 0\nScroll { VStack(spacing: 0) {\n\
            Rect().frame(width: 200, height: 300).onTap { scroll.to(\"low\", \"top\", false) }\n\
            Rect().frame(width: 200, height: 300).id(\"low\").onTap { taps = taps + 1 }\n} }";
        two(|cx, _, _| {
            let page = page_of(7, ROWS);
            open_pages(cx, &[(7, page)]);
            let before = taps(page);
            click(cx, handle(7).unwrap());
            assert_eq!(taps(page), before);
            assert!(TOLD.take().iter().all(|(_, told)| !told.windows(7).any(|part| part == b"scroll.")));
            click(cx, handle(7).unwrap());
            assert_ne!(taps(page), before, "the second row stands under the pointer");
            assert!(loom_bridge::loom_bridge_free(page));
        });
    }

    const GAME: &str = "state off = false\nstate shown = true\nstate taps = 0\non key(k) { emit(\"key\", k) }\nVStack(spacing: 0) { if shown {\n\
        Rect().frame(width: 200, height: 60).onLook { emit(\"look\", dx, dy, locked) }.onTap { emit(\"tap\") }.onRotate { emit(\"turn\", degrees, x, y) }.onScroll { emit(\"wheel\", dy) }.disabled(off) }\n\
        Rect().frame(width: 200, height: 40).onTap { emit(\"other\") }.onRotate { emit(\"elsewhere\") } }";

    fn change(page: u64, slot: i64, value: bool) {
        let change = [Input::Int(loom_bridge::commands::SET), Input::Int(slot), Input::Bool(value)];
        assert!(loom_bridge::command_page(page, &[Input::Text("send"), Input::Double(0.), Input::List(&change), Input::Bool(false)]).is_some());
        loom_bridge::tell_page_host(page);
    }

    fn emitted(names: &[&'static str]) -> Vec<&'static str> {
        TOLD.take().iter().filter_map(|(_, told)| names.iter().copied().find(|name| {
            let named = [&(name.len() as u32).to_le_bytes(), name.as_bytes()].concat();
            told.windows(named.len()).any(|part| part == named)
        })).collect()
    }

    fn looks() -> Vec<[f64; 3]> {
        let named = [&4_u32.to_le_bytes()[..], b"look"].concat();
        TOLD.take().iter().filter_map(|(_, told)| {
            let at = told.windows(named.len()).position(|part| part == named)? + named.len();
            let rest = &told[at..];
            let found = (0..rest.len().min(16)).find(|&at| rest[at] == 4 && rest.get(at + 9) == Some(&4))?;
            let number = |at: usize| f64::from_le_bytes(rest[at..at + 8].try_into().unwrap());
            Some([number(found + 1), number(found + 10), f64::from(rest[found + 18] == 2)])
        }).collect()
    }

    fn lock_over(cx: &mut TestAppContext, source: &str, hosted: bool) -> (Vec<u64>, AnyWindowHandle) {
        use super::super::pointer_lock::{host_capture, trial};
        loom_bridge::set_pointer_capture(host_capture());
        trial::IS_LOCKED.set(false);
        trial::IS_REFUSED.set(false);
        trial::LOCKS.set(0);
        trial::MOVES.take();
        NOTICE.set(Some("Press Esc to exit"));
        let pages = if hosted { vec![page_of(7, OUTER), page_of(8, source)] } else { vec![page_of(7, source)] };
        HELD.set(if hosted { vec![(7, "inner", pages[1])] } else { Vec::new() });
        open_pages(cx, &[(7, pages[0])]);
        let window = handle(7).unwrap();
        perform(cx, window, || window::ACTIVE.set(true));
        (pages, window)
    }

    fn perform(cx: &mut TestAppContext, window: AnyWindowHandle, work: impl FnOnce()) {
        cx.update_window(window, |_, _, _| {
            loom_host_select_window(7);
            work();
            loom_host_select_window(0);
        }).unwrap();
    }

    fn close_all(cx: &mut TestAppContext, window: AnyWindowHandle, pages: &[u64]) {
        HELD.take();
        NOTICE.take();
        close(cx, window);
        assert!(!trial::IS_LOCKED.get(), "a closed window holds no pointer");
        assert!(pages.iter().all(|&page| loom_bridge::loom_bridge_free(page)));
    }

    use super::super::pointer_lock::trial;

    fn press_key(cx: &mut TestAppContext, window: AnyWindowHandle, key: &'static str) {
        cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)).unwrap();
        cx.run_until_parked();
    }

    #[test]
    fn a_game_in_a_window_that_shows_no_notice_never_takes_the_pointer() {
        use super::super::pointer_lock::{host_capture, trial};
        const GAME: &str = "state taps = 0\nRect().fillWidth().fillHeight().onLook { emit(\"look\", dx, dy, locked) }.onTap { taps = taps + 1; emit(\"tapped\") }";
        for hosted in [false, true] {
            two(|cx, _, _| {
                loom_bridge::set_pointer_capture(host_capture());
                let pages = if hosted { vec![page_of(7, OUTER), page_of(8, GAME)] } else { vec![page_of(7, GAME)] };
                HELD.set(if hosted { vec![(7, "inner", pages[1])] } else { Vec::new() });
                open_pages(cx, &[(7, pages[0])]);
                let window = handle(7).unwrap();
                cx.update_window(window, |_, _, _| {
                    loom_host_select_window(7);
                    window::ACTIVE.set(true);
                    loom_host_select_window(0);
                }).unwrap();
                click(cx, window);
                let told = TOLD.take();
                assert_eq!(trial::LOCKS.get(), 0, "{hosted}");
                assert!(!told.iter().any(|(_, told)| told.windows(4).any(|part| part == b"look")));
                assert!(told.iter().any(|(_, told)| told.windows(6).any(|part| part == b"tapped")), "the click is an ordinary one");
                HELD.take();
                close(cx, window);
                assert!(pages.iter().all(|&page| loom_bridge::loom_bridge_free(page)));
            });
        }
    }

    #[test]
    fn a_click_on_a_game_of_a_page_locks_the_pointer_and_escape_frees_it() {
        for hosted in [false, true] {
            two(|cx, _, _| {
                let (pages, window) = lock_over(cx, GAME, hosted);
                click_at(cx, window, 30.);
                assert!(trial::IS_LOCKED.get(), "{hosted}");
                assert_eq!(looks(), [[0., 0., 1.]], "the click itself does not reach the game");
                trial::MOVES.set(vec![(30., -8.), (10., 2.)]);
                draw(cx, window);
                let scale = cx.update_window(window, |_, window, _| f64::from(window.scale_factor())).unwrap();
                assert_eq!(looks(), [[40. / scale, -6. / scale, 1.]]);
                draw(cx, window);
                assert!(TOLD.take().is_empty(), "a pointer at rest tells nothing");
                click_at(cx, window, 80.);
                assert_eq!(emitted(&["tap", "other"]), ["tap"], "clicks land where the lock began");
                trial::MOVES.set(vec![(4., 6.)]);
                press_key(cx, window, "escape");
                assert!(!trial::IS_LOCKED.get());
                let told = TOLD.with_borrow(Clone::clone);
                assert_eq!(looks(), [[4. / scale, 6. / scale, 0.]]);
                TOLD.set(told);
                assert_eq!(emitted(&["key", "look"]), ["look", "key"], "escape goes on to the game once");
                click_at(cx, window, 80.);
                assert_eq!(emitted(&["tap", "other"]), ["other"]);
                assert_eq!(trial::LOCKS.get(), 1);
                close_all(cx, window, &pages);
            });
        }
    }

    fn type_letter(cx: &mut TestAppContext, window: AnyWindowHandle, letter: &str) {
        cx.update_window(window, |_, window, cx| {
            enter(window);
            field::replay(0, letter, None, window, cx);
        }).unwrap();
        draw(cx, window);
    }

    const WORD: &str = "qz7-canary";

    fn supply(page: u64, host: u64, text: Option<&'static str>) {
        PHRASE.with_borrow_mut(|phrase| {
            phrase.retain(|(at, ..)| *at != host);
            phrase.push((host, page, text));
        });
        assert!(loom_bridge::command_page(page, &[Input::Text("mediaChanged"), Input::Null]).is_some());
    }

    fn has_word(bytes: &[u8]) -> bool {
        bytes.windows(WORD.len()).any(|part| part == WORD.as_bytes())
    }

    #[test]
    fn a_secret_text_of_the_host_is_shown_shielded_and_let_go() {
        use text::private::*;
        super::super::stage::runtime_render::answer_pages();
        const PHRASE_PAGE: &str = "state spare = 0\nVStack { Text(\"\").secretText(\"word\")\nText(\"Write it down\") }";
        for hosted in [false, true] {
            two(|cx, _, _| {
                text::tests::install_bundled();
                let draws = [[&b"\x05\x0a\0\0\0"[..], b"drawsTexts"].concat()];
                let (pages, at) = if hosted { (vec![page_of(7, OUTER), page_with(8, PHRASE_PAGE, &draws)], 1) } else { (vec![page_with(7, PHRASE_PAGE, &draws)], 0) };
                let (page, host) = (pages[at], 7 + at as u64);
                HELD.set(if hosted { vec![(7, "inner", page)] } else { Vec::new() });
                open_pages(cx, &[(7, pages[0])]);
                let window = handle(7).unwrap();
                let shielded = || {
                    loom_host_select_window(7);
                    let is_shielded = is_shielded();
                    loom_host_select_window(0);
                    is_shielded
                };
                assert!(!shielded());
                let plain = loom_text_private_block(page, 0);
                assert_eq!(plain, 0);
                supply(page, host, Some(WORD));
                draw(cx, window);
                let first = loom_text_private_block(page, 0);
                assert!(first != 0 && text::loom_text_ascent(first) > 0., "{hosted} {first}");
                assert!(shielded(), "no picture of a window that shows it");
                assert!(!has_word(&TOLD.take().into_iter().flat_map(|(_, told)| told).collect::<Vec<_>>()));
                let told = loom_bridge::with_page_snapshot(page, |page| format!("{:?} {:?}", page.session.state(), page.session.effects())).unwrap();
                assert!(!has_word(told.as_bytes()));
                assert_eq!(loom_bridge::selected_text(page), None);
                supply(page, host, Some("other"));
                draw(cx, window);
                let second = loom_text_private_block(page, 0);
                assert!(second != 0 && second != first);
                assert_eq!(text::loom_text_ascent(first), 0., "the old word is gone before the next frame");
                supply(page, host, None);
                draw(cx, window);
                assert_eq!((loom_text_private_block(page, 0), text::loom_text_ascent(second)), (0, 0.), "the host took it back");
                draw(cx, window);
                assert!(!shielded());
                PHRASE.take();
                HELD.take();
                close(cx, window);
                loom_text_private_forget(page);
                assert!(pages.iter().all(|&page| loom_bridge::loom_bridge_free(page)));
            });
        }
    }

    #[test]
    fn a_secret_field_hands_its_value_to_its_host_and_to_nobody_else() {
        const FIELD: &str = "state sent = 0\nVStack(spacing: 0) { TextField(\"Password\").secure(true).secretField(\"pin\").id(\"pin\").frame(width: 200, height: 50).onTap { sent = sent + 1; emit(\"sent\") }\n\
            TextField(\"Name\").id(\"name\").frame(width: 200, height: 50) }";
        for hosted in [false, true] {
            two(|cx, _, _| {
                let pages = if hosted { vec![page_of(7, OUTER), page_of(8, FIELD)] } else { vec![page_of(7, FIELD)] };
                let page = *pages.last().unwrap();
                HELD.set(if hosted { vec![(7, "inner", page)] } else { Vec::new() });
                open_pages(cx, &[(7, pages[0])]);
                let window = handle(7).unwrap();
                cx.update_window(window, |_, _, _| {
                    loom_host_select_window(7);
                    window::ACTIVE.set(true);
                    loom_host_select_window(0);
                }).unwrap();
                click_at(cx, window, 25.);
                draw(cx, window);
                for key in ["q", "z", "7"] {
                    type_letter(cx, window, key);
                }
                let value = b"\x03\0\0\0qz7";
                let holds = |told: &[u8]| told.windows(value.len()).any(|part| part == value);
                assert!(TOLD.take().iter().all(|(_, told)| !holds(told)), "typing tells nothing");
                let before = taps(page);
                press_key(cx, window, "enter");
                let told = TOLD.take();
                let kept = loom_bridge::with_page(page, |page| (page.secret_text("pin").map(|text| text.len()), page.types_secret()));
                assert!(!told.is_empty() && kept == Some((Some(3), true)), "{kept:?} {told:?}");
                let handed = told.iter().filter(|(_, told)| holds(told)).map(|(host, told)| (*host, told.ends_with(b"\x03\0\0\0pin\x03\0\0\0qz7"))).collect::<Vec<_>>();
                assert_eq!(handed, [(if hosted { 8 } else { 7 }, true)], "once, by name, to its own host");
                let sent = told.iter().position(|(_, told)| told.windows(4).any(|part| part == b"sent"));
                let handed = told.iter().position(|(_, told)| holds(told));
                assert!(handed < sent, "the host has the value before the action of the field");
                assert_ne!(taps(page), before);
                let seen = loom_bridge::with_page_snapshot(page, |page| format!("{:?} {:?}", page.session.state(), page.session.effects())).unwrap();
                assert!(!seen.contains("qz7"));
                press_key(cx, window, "cmd-c");
                press_key(cx, window, "ctrl-c");
                assert!(cx.update(|cx| cx.read_clipboard(gpui::ClipboardKind::Standard)).and_then(|item| item.text()).is_none_or(|text| !text.contains("qz7")));
                click_at(cx, window, 75.);
                type_letter(cx, window, "a");
                TOLD.take();
                press_key(cx, window, "enter");
                assert!(TOLD.take().iter().all(|(_, told)| !told.ends_with(b"\x01\0\0\0a")), "an open field hands nothing over");
                HELD.take();
                close(cx, window);
                assert!(pages.iter().all(|&page| loom_bridge::loom_bridge_free(page)));
            });
        }
    }

    #[test]
    fn each_refused_condition_leaves_the_pointer_free() {
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, true);
            let game = pages[1];
            let held = |cx: &mut TestAppContext, modifiers: gpui::Modifiers| {
                VisualTestContext::from_window(window, cx).simulate_click(point(px(100.), px(30.)), modifiers);
                cx.run_until_parked();
                draw(cx, window);
                let is_locked = trial::IS_LOCKED.get();
                assert_eq!(looks().is_empty(), !is_locked);
                is_locked
            };
            for modifiers in [gpui::Modifiers::control(), gpui::Modifiers::alt(), gpui::Modifiers::command()] {
                assert!(!held(cx, modifiers), "{modifiers:?}");
            }
            click_at(cx, window, 80.);
            assert!(!trial::IS_LOCKED.get(), "a click beside the game");
            perform(cx, window, || window::ACTIVE.set(false));
            assert!(!held(cx, Default::default()), "an app behind others");
            perform(cx, window, || window::ACTIVE.set(true));
            change(game, 0, true);
            draw(cx, window);
            assert!(!held(cx, Default::default()), "a disabled view");
            change(game, 0, false);
            draw(cx, window);
            for (notice, why) in [(None, "a silent host"), (Some(""), "an empty notice")] {
                NOTICE.set(notice);
                assert!(!held(cx, Default::default()), "{why}");
            }
            NOTICE.set(Some("Press Esc to exit"));
            trial::IS_REFUSED.set(true);
            assert!(!held(cx, Default::default()), "a system that refuses");
            trial::IS_REFUSED.set(false);
            assert_eq!(trial::LOCKS.get(), 0);
            assert!(held(cx, gpui::Modifiers::shift()), "the same click locks when nothing refuses it");
            click_at(cx, window, 30.);
            assert!(trial::IS_LOCKED.get());
            assert_eq!(trial::LOCKS.get(), 1, "a held lock is not begun again");
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn the_notice_is_drawn_with_the_first_frame_of_a_lock_and_escape_needs_no_answer() {
        const SILENT: &str = "Rect().frame(width: 200, height: 100).onLook { emit(\"look\", dx, dy, locked) }";
        for hosted in [false, true] {
            two(|cx, _, _| {
                let (pages, window) = lock_over(cx, SILENT, hosted);
                let tip = |cx: &mut TestAppContext| cx.update_window(window, |_, window, _| {
                    enter(window);
                    stage::runtime_render::shown_tip()
                }).unwrap();
                assert_eq!(tip(cx), None);
                VisualTestContext::from_window(window, cx).simulate_mouse_down(point(px(100.), px(30.)), MouseButton::Left, Default::default());
                assert!(trial::IS_LOCKED.get());
                draw(cx, window);
                assert_eq!(tip(cx), Some(pages[0]), "{hosted}");
                HELD.take();
                NOTICE.take();
                press_key(cx, window, "escape");
                assert!(!trial::IS_LOCKED.get());
                draw(cx, window);
                assert_eq!(tip(cx), None);
                close_all(cx, window, &pages);
            });
        }
    }

    #[test]
    fn a_window_too_narrow_for_the_notice_gives_no_lock() {
        const SILENT: &str = "Rect().frame(width: 30, height: 100).onLook { emit(\"look\", dx, dy, locked) }";
        for (width, locks) in [(40., false), (60., true)] {
            two(|cx, _, _| {
                let (spare, _) = lock_over(cx, SILENT, false);
                let page = page_of(9, SILENT);
                loom_host_open_window(9, c"Narrow".into(), width, 100., false, false, page);
                cx.update(window::open_asked);
                cx.run_until_parked();
                let window = handle(9).unwrap();
                cx.update_window(window, |_, window, _| {
                    enter(window);
                    window::ACTIVE.set(true);
                }).unwrap();
                draw(cx, window);
                VisualTestContext::from_window(window, cx).simulate_click(point(px(20.), px(50.)), Default::default());
                cx.run_until_parked();
                assert_eq!(trial::LOCKS.get(), usize::from(locks), "{width}");
                close(cx, window);
                assert!(loom_bridge::loom_bridge_free(page));
                close_all(cx, handle(7).unwrap(), &spare);
            });
        }
    }

    #[test]
    fn a_right_click_a_shortcut_and_a_lost_lock_free_the_pointer() {
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, true);
            for (index, free) in [
                |cx: &mut TestAppContext, window| {
                    let mut cx = VisualTestContext::from_window(window, cx);
                    cx.simulate_mouse_down(point(px(100.), px(80.)), MouseButton::Right, Default::default());
                    cx.simulate_mouse_up(point(px(100.), px(80.)), MouseButton::Right, Default::default());
                },
                |cx: &mut TestAppContext, window| press_key(cx, window, "cmd-left"),
                |cx: &mut TestAppContext, window| {
                    trial::IS_LOCKED.set(false);
                    draw(cx, window);
                },
            ].into_iter().enumerate() {
                click_at(cx, window, 30.);
                assert_eq!(looks(), [[0., 0., 1.]], "{index}");
                free(cx, window);
                assert!(!trial::IS_LOCKED.get(), "{index}");
                assert_eq!(looks(), [[0., 0., 0.]], "{index}");
            }
            click_at(cx, window, 30.);
            trial::IS_LOCKED.set(false);
            TOLD.take();
            click_at(cx, window, 80.);
            assert_eq!(emitted(&["look", "other"]), ["look", "other"], "input after a lost lock goes where it points");
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn a_lock_ends_with_its_view_its_page_and_its_slot() {
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, true);
            let [outer, game] = pages[..] else { unreachable!() };
            click_at(cx, window, 30.);
            assert_eq!(looks().len(), 1);
            change(game, 0, true);
            draw(cx, window);
            assert!(!trial::IS_LOCKED.get(), "a disabled view");
            assert_eq!(looks(), [[0., 0., 0.]]);
            change(game, 0, false);
            draw(cx, window);
            click_at(cx, window, 30.);
            assert_eq!(looks().len(), 1);
            change(game, 1, false);
            draw(cx, window);
            assert!(!trial::IS_LOCKED.get(), "a view that is gone");
            assert!(looks().is_empty());
            change(game, 1, true);
            draw(cx, window);
            click_at(cx, window, 30.);
            assert!(trial::IS_LOCKED.get());
            HELD.take();
            stir(outer);
            draw(cx, window);
            assert!(!trial::IS_LOCKED.get(), "a page its host takes back");
            close_all(cx, window, &pages);
        });
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, true);
            click_at(cx, window, 30.);
            assert!(trial::IS_LOCKED.get());
            assert!(loom_bridge::loom_bridge_free(pages[1]));
            assert!(!trial::IS_LOCKED.get(), "a closed page");
            HELD.take();
            draw(cx, window);
            close_all(cx, window, &pages[..1]);
        });
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, false);
            click_at(cx, window, 30.);
            TOLD.take();
            close(cx, window);
            assert!(!trial::IS_LOCKED.get(), "a closed window");
            assert_eq!(looks(), [[0., 0., 0.]]);
            assert!(loom_bridge::loom_bridge_free(pages[0]));
        });
    }

    #[test]
    fn a_control_above_the_game_takes_the_click() {
        const COVERED: &str = "ZStack(alignment: .topLeading) { Rect().frame(width: 200, height: 100).onLook { emit(\"look\", dx, dy, locked) }\n\
            Rect().frame(width: 200, height: 40).onTap { emit(\"button\") } }";
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, COVERED, true);
            click_at(cx, window, 20.);
            assert_eq!(emitted(&["button", "look"]), ["button"]);
            assert!(!trial::IS_LOCKED.get());
            click_at(cx, window, 80.);
            assert!(trial::IS_LOCKED.get());
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn an_editor_that_opens_ends_the_lock() {
        const TYPED: &str = "state off = false\nVStack(spacing: 0) { Rect().frame(width: 200, height: 60).onLook { emit(\"look\", dx, dy, locked) }\n\
            TextField(\"Name\").id(\"name\").frame(width: 200, height: 40) }";
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, TYPED, true);
            click_at(cx, window, 80.);
            click_at(cx, window, 30.);
            assert!(trial::IS_LOCKED.get(), "the press on the game ends the typing first");
            draw(cx, window);
            assert!(trial::IS_LOCKED.get());
            TOLD.take();
            press_key(cx, window, "tab");
            draw(cx, window);
            assert!(!trial::IS_LOCKED.get(), "an editor");
            assert_eq!(looks(), [[0., 0., 0.]]);
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn a_wheel_and_a_turn_stay_with_the_game() {
        const SCROLLS: &str = "ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 60).onLook { emit(\"look\", dx, dy, locked) }.onScroll { emit(\"wheel\", dy) }\n\
            Rect().frame(width: 200, height: 900) } }.frame(width: 200, height: 100)";
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, SCROLLS, true);
            let wheel = |cx: &mut TestAppContext| {
                let event = gpui::ScrollWheelEvent { position: point(px(100.), px(90.)), delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-10.))), ..Default::default() };
                VisualTestContext::from_window(window, cx).simulate_event(event);
                draw(cx, window);
            };
            let places = || loom_bridge::scroll_places(pages[1], Point { x: 100., y: 90. });
            let start = places();
            wheel(cx);
            assert!(places() != start, "a free wheel scrolls the page");
            click_at(cx, window, 30.);
            TOLD.take();
            let before = places();
            wheel(cx);
            assert_eq!(emitted(&["wheel"]), ["wheel"]);
            assert!(places() == before, "the page under the pointer stands still");
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn a_lock_of_a_scaled_window_counts_in_points_of_its_page() {
        two(|cx, _, _| {
            let (pages, window) = lock_over(cx, GAME, true);
            click_at(cx, window, 30.);
            TOLD.take();
            let scale = cx.update_window(window, |_, window, _| f64::from(window.scale_factor())).unwrap();
            trial::MOVES.set(vec![(20., -6.)]);
            press_key(cx, window, "escape");
            assert_eq!(looks(), [[20. / scale, -6. / scale, 0.]]);
            close_all(cx, window, &pages);
        });
    }

    #[test]
    fn a_page_of_a_window_is_closed_once_and_by_its_host() {
        two(|cx, first, _| {
            let [stays, goes] = [page_of(7, TAPS), page_of(8, TAPS)];
            open_pages(cx, &[(7, stays), (8, goes)]);
            loom_host_open_window(9, c"Again".into(), 200., 100., false, false, stays);
            assert_eq!(GOT.take(), [Got::Closed(9)], "a page stands in one window");
            let window = handle(7).unwrap();
            close(cx, window);
            assert!(taps(stays).is_some(), "the window leaves the page to its host");
            open_pages(cx, &[(9, stays)]);
            click(cx, handle(9).unwrap());
            assert!(!TOLD.take().is_empty());
            assert!(loom_bridge::loom_bridge_free(goes) && taps(goes).is_none());
            click(cx, handle(8).unwrap());
            assert!(TOLD.take().is_empty());
            for id in [8, 9] {
                let window = handle(id).unwrap();
                close(cx, window);
            }
            assert!(loom_bridge::loom_bridge_free(stays) && !loom_bridge::loom_bridge_free(stays));
            loom_host_open_window(7, c"Late".into(), 200., 100., false, false, stays);
            assert!(GOT.take().contains(&Got::Closed(7)), "a closed page opens no window");
            moves(cx, first, 7.);
            assert!(GOT.take().contains(&Got::Move(0, 7.)));
        });
    }

    #[test]
    fn a_secret_field_shields_its_window_while_another_one_draws() {
        two(|cx, first, _| {
            let pages = [page_of(7, SECRET), page_of(8, TAPS)];
            open_pages(cx, &[(7, pages[0]), (8, pages[1])]);
            let window = handle(7).unwrap();
            click(cx, window);
            for window in [first, handle(8).unwrap(), handle(7).unwrap(), first] {
                draw(cx, window);
                let shown = current();
                for (id, is_secret) in [(7, true), (8, false), (0, false)] {
                    loom_host_select_window(id);
                    assert_eq!(is_shielded(), is_secret, "window {id} after {shown}");
                }
                loom_host_select_window(0);
                assert!(shield(false), "a picture of the app stays covered");
            }
            let window = handle(7).unwrap();
            close(cx, window);
            loom_host_select_window(0);
            assert!(!shield(false));
            assert!(pages.into_iter().all(|page| loom_bridge::loom_bridge_free(page)));
        });
    }

    #[test]
    fn a_drop_a_pinch_and_a_held_finger_reach_the_window_under_them() {
        use gpui::{ExternalContentKinds, FileDropEvent, LongPressEvent, PinchEvent, TouchPhase};
        thread_local! { static HEARD: RefCell<Vec<String>> = RefCell::default(); }
        fn heard(what: &str) {
            HEARD.with_borrow_mut(|heard| heard.push(what.to_owned()));
        }
        extern "C" fn path(_: char_p::Raw) { heard("file") }
        extern "C" fn change(_: u32, _: f32, _: f32) { heard("drag") }
        extern "C" fn carry(_: bool, _: char_p::Raw, _: bool, _: char_p::Raw, _: usize) { heard("content") }
        extern "C" fn pinch(_: bool, _: u32, _: f32, _: f32, _: f32) { heard("pinch") }
        extern "C" fn finger(_: u32, _: f32, _: f32) -> touch::LoomHostFingerTarget { heard("finger"); Default::default() }

        drops::loom_host_on_drop(path, change);
        drops::loom_host_on_drop_content(carry);
        pinch::loom_host_on_pinch(pinch);
        touch::loom_host_on_finger(finger);
        two(|cx, first, _| {
            let page = page_of(7, r#"Rect().fillWidth().fillHeight().onDrop { emit("dropped", files, text) }"#);
            open_pages(cx, &[(7, page)]);
            let position = point(px(50.), px(50.));
            let file = || gpui::ExternalPaths(vec!["/tmp/dropped.png".into()].into());
            let text = || gpui::ClipboardItem::new_string("a dropped word".to_owned());
            let drops = [
                ("file", "dropped.png", [FileDropEvent::Entered { position, paths: file() }, FileDropEvent::Submit { position }]),
                ("content", "a dropped word", [FileDropEvent::ContentEntered { position, kinds: ExternalContentKinds { text: true, image: false } }, FileDropEvent::ContentSubmit { position, item: text() }]),
            ];
            let others = [
                ("pinch", PlatformInput::Pinch(PinchEvent { position, delta: 0.5, phase: TouchPhase::Started, ..Default::default() })),
                ("finger", PlatformInput::LongPress(LongPressEvent { position, phase: TouchPhase::Started, ..Default::default() })),
            ];
            for (window, other, is_page) in [(handle(7).unwrap(), 0, true), (first, 7, false)] {
                let send = |cx: &mut TestAppContext, event| {
                    loom_host_select_window(other);
                    cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
                };
                for (kind, name, events) in &drops {
                    for event in events {
                        send(cx, PlatformInput::FileDrop(event.clone()));
                    }
                    let told = TOLD.take();
                    let is_told = told.iter().any(|(_, told)| told.windows(name.len()).any(|part| part == name.as_bytes()));
                    let heard = HEARD.take();
                    assert_eq!((is_told, heard.iter().any(|heard| heard == kind), heard.is_empty()), (is_page, !is_page, is_page), "{kind}: {heard:?}");
                }
                for (kind, event) in &others {
                    send(cx, event.clone());
                    assert_eq!(HEARD.take().iter().any(|heard| heard == kind), !is_page, "{kind}");
                }
            }
            assert!(loom_bridge::loom_bridge_free(page));
        });
        drops::drop_no_more();
        pinch::forget();
    }

    #[test]
    fn a_link_of_a_page_goes_to_its_host_and_opens_nothing_itself() {
        two(|cx, _, _| {
            let page = page_of(7, &format!(r#"VStack {{ Text(spans: [["text": "go there", "link": "{LINK}"]]) }}.fillWidth().fillHeight()"#));
            open_pages(cx, &[(7, page)]);
            click(cx, handle(7).unwrap());
            let told = TOLD.take();
            let ends: Vec<_> = told.iter().filter(|(_, told)| told.ends_with(LINK.as_bytes())).collect();
            assert_eq!(ends.len(), 1, "{told:?}");
            assert_eq!(ends[0].0, 7);
            assert_eq!(cx.platform().opened_url(), None);
            assert!(loom_bridge::loom_bridge_free(page));
        });
    }

    #[test]
    fn a_closing_window_leaves_its_page_and_tells_its_host_what_it_did() {
        use loom_runtime::session::Input;
        let what = [Input::Int(loom_bridge::commands::HANDLE), Input::Text("leave"), Input::List(&[])];
        let command = [Input::Text("send"), Input::Double(1.), Input::List(&what), Input::Bool(false)];
        for is_last in [false, true] {
            two(|cx, first, second| {
                let page = page_of(7, r#"state left = 0
                    on leave { left = left + 1; emit("tapped", left) }
                    Rect().fillWidth().fillHeight()"#);
                open_pages(cx, &[(7, page)]);
                let window = handle(7).unwrap();
                if is_last {
                    close(cx, first);
                    close(cx, second);
                }
                TOLD.take();
                assert!(loom_bridge::command_page(page, &command).is_some());
                assert!(TOLD.with_borrow(Vec::is_empty));
                close(cx, window);
                assert_eq!(windows().is_empty(), is_last);
                let told = TOLD.take();
                assert_eq!(told.iter().filter(|(_, told)| told.windows(6).any(|part| part == b"tapped")).count(), 1);
                assert!(!crate::desktop::door::lead_to_page(false), "the hooks are the host's again");
                assert!(loom_bridge::seat_page(page).is_some(), "the page is free for another window");
                assert!(loom_bridge::loom_bridge_free(page));
            });
        }
    }

    #[test]
    fn a_window_closed_before_it_opens_is_reported_and_stays_closed() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100., false, false, 0);
            loom_host_close_window(7);
            cx.update(|cx| {
                window::change_windows(cx);
            });
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Closed(7)]);
            assert_eq!(windows().len(), 2);
        });
    }

    #[test]
    fn a_window_that_opens_in_the_turn_the_last_one_closes_takes_its_place() {
        for opens_first in [false, true] {
            two(|cx, _, second| {
                cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::LastWindowClosed));
                cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
                cx.run_until_parked();
                window::loom_host_title(c"Old".into());
                GOT.take();
                if opens_first {
                    loom_host_open_window(7, c"Next".into(), 200., 100., false, false, 0);
                }
                loom_host_close_window(0);
                if !opens_first {
                    loom_host_open_window(7, c"Next".into(), 200., 100., false, false, 0);
                }
                cx.update(window::change_windows);
                cx.run_until_parked();
                assert_eq!(GOT.take()[..2], [Got::Closed(0), Got::Shown(7)]);
                assert_eq!((windows().len(), current(), is_open(7)), (1, 7, true));
                assert!(!window::is_title_asked());
            });
        }
    }

    #[test]
    fn a_window_asked_for_while_the_last_one_closes_is_opened_first() {
        extern "C" fn ask(_: u32) -> bool {
            loom_host_open_window(7, c"Next".into(), 200., 100., false, false, 0);
            true
        }
        two(|cx, first, second| {
            cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::LastWindowClosed));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            loom_host_on_close(ask);
            assert!(VisualTestContext::from_window(first, cx).simulate_close());
            MAY_CLOSE.set(None);
            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(is_open(7) && !is_open(0));
        });
    }

    fn between_windows(test: impl FnOnce(&mut TestAppContext, u32)) {
        two(|cx, first, second| {
            let kept = window::retain_probe_text();
            loom_host_open_window(7, c"Next".into(), 200., 100., false, false, 0);
            for window in [first, second] {
                cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
                cx.run_until_parked();
            }
            assert_eq!((surface::live(), text::count()), (0, 1));
            test(cx, kept);
            assert_eq!((surface::live(), text::count()), (0, 0));
        });
    }

    #[test]
    fn a_window_that_opens_while_the_last_one_closes_still_has_its_texts() {
        between_windows(|cx, kept| {
            assert_eq!(asked().len(), 1);
            let next: AnyWindowHandle = cx.open_window(size(px(200.), px(100.)), |window, cx| window::pane_view(7, window, cx)).into();
            cx.run_until_parked();
            assert!(text::block(kept).is_some());
            cx.update_window(next, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
        });
    }

    #[test]
    fn texts_go_when_the_window_they_wait_for_never_opens() {
        between_windows(|_, _| {
            assert_eq!(asked().len(), 1);
            assert_eq!(text::count(), 1);
            failed(7);
        });
        between_windows(|_, _| {
            loom_host_close_window(7);
            assert!(asked().is_empty());
        });
    }

    #[test]
    fn a_text_that_the_app_takes_back_between_two_windows_is_gone() {
        between_windows(|_, kept| {
            text::loom_text_free(kept);
            assert!(text::block(kept).is_none());
            failed(7);
        });
    }

    #[test]
    fn a_protected_window_that_closes_keeps_a_request_that_waits() {
        two(|cx, _, second| {
            loom_host_select_window(1);
            assert!(shield(true));
            loom_host_select_window(0);
            window::loom_host_shield(true);
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            assert!(window::is_shield_asked());
            cx.run_until_parked();
        });
    }

    #[test]
    fn a_window_closed_while_it_opens_closes_once_it_is_open() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100., false, false, 0);
            asked();
            loom_host_close_window(7);
            cx.update(close_asked);
            assert!(GOT.take().is_empty());
            let late: AnyWindowHandle = cx.open_window(size(px(200.), px(100.)), |window, cx| window::pane_view(7, window, cx)).into();
            assert!(is_open(7));
            cx.update(close_asked);
            cx.run_until_parked();
            assert!(GOT.take().contains(&Got::Closed(7)));
            assert!(!is_open(7) && !windows().contains(&late));
        });
    }

    #[test]
    fn a_window_closed_right_after_it_was_asked_for_leaves_nothing() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100., false, false, 0);
            cx.update(window::open_asked);
            loom_host_close_window(7);
            cx.update(close_asked);
            cx.run_until_parked();
            assert_eq!(GOT.take().iter().filter(|got| **got == Got::Closed(7)).count(), 1);
            assert_eq!(windows().len(), 2);
            assert!(OPENING.with_borrow(Vec::is_empty) && CLOSING.with_borrow(Vec::is_empty));
        });
    }

    #[test]
    fn the_app_stays_active_while_the_front_moves_between_its_windows() {
        thread_local! { static SEEN: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) }; }
        extern "C" fn seen(active: bool, _: bool) {
            SEEN.with_borrow_mut(|seen| seen.push(active));
        }
        two(|cx, first, second| {
            cx.update_window(first, |_, window, _| window.activate_window()).unwrap();
            cx.run_until_parked();
            window::loom_host_presence(seen);
            for (front, id) in [(second, 1), (first, 0)] {
                cx.update_window(front, |_, window, _| window.activate_window()).unwrap();
                cx.run_until_parked();
                let heard = SEEN.take();
                assert!(!heard.is_empty() && heard.iter().all(|active| *active), "{heard:?}");
                assert_eq!(current(), id);
            }
            VisualTestContext::from_window(first, cx).deactivate_window();
            assert_eq!(SEEN.take().last(), Some(&false));
            assert!(!loom_app_active());
        });
    }

    #[test]
    fn a_resting_tooltip_disappears_when_the_app_loses_focus() {
        two(|cx, first, second| {
            text::tests::install_bundled();
            let page = window::tests::open_page("4c4f4f4d0600020004626c75720101010000000000011100030a0003500b00033c57000800030800000000070000", 1., false, false);
            let draw_tip = || {
                stage::begin(stage::rect(0., 0., 200., 100.), 1.);
                stage::runtime_render::queue_tooltip(page, "Chats", [20., 10.], [200., 100.], [0xffffffff, 0x112233ff, 0x445566ff]);
                stage::end().len()
            };
            for front in [first, second] {
                cx.update_window(front, |_, window, _| window.activate_window()).unwrap();
                cx.run_until_parked();
                assert!(loom_app_active());
                assert!(draw_tip() > 0);
            }
            VisualTestContext::from_window(second, cx).deactivate_window();
            assert!(!loom_app_active());
            let left = draw_tip();
            assert!(loom_bridge::loom_bridge_free(page));
            assert_eq!(left, 0);
        });
    }

    #[test]
    fn glass_looks_active_under_a_viewer_and_not_under_an_ordinary_window() {
        for is_viewer in [false, true] {
            if is_viewer {
                wm::make_borderless(1);
            }
            two(|cx, first, second| {
                let shown = std::rc::Rc::new(Cell::new(None));
                let seen = shown.clone();
                PAINT.replace(Some(Box::new(move |id| {
                    if id == 0 {
                        seen.set(Some(window::glass_looks_active(Some(window::is_key_window()))));
                    }
                })));
                let looks_active = |cx: &mut TestAppContext| {
                    cx.run_until_parked();
                    let frame = RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() };
                    cx.platform().window(first).unwrap().simulate_frame_request(frame);
                    shown.take()
                };
                cx.update_window(first, |_, window, _| window.activate_window()).unwrap();
                assert_eq!(looks_active(cx), Some(true));
                cx.update_window(second, |_, window, _| window.activate_window()).unwrap();
                assert_eq!(looks_active(cx), Some(is_viewer));
                VisualTestContext::from_window(second, cx).deactivate_window();
                assert_eq!(looks_active(cx), is_viewer.then_some(false));
            });
        }
    }

    #[test]
    fn a_new_window_opens_on_the_screen_of_the_front_window() {
        two(|cx, first, second| {
            let screens = [DisplayId::new(1), DisplayId::new(2)];
            cx.platform().simulate_display_added(screens[1], None);
            cx.platform().window(second).unwrap().simulate_move_to_display(screens[1]);
            for (front, screen) in [(second, screens[1]), (first, screens[0])] {
                cx.update_window(front, |_, window, _| window.activate_window()).unwrap();
                cx.run_until_parked();
                loom_host_open_window(7, c"Late".into(), 200., 100., false, false, 0);
                cx.update(window::open_asked);
                cx.run_until_parked();
                let late = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == 7).map(|pane| pane.window)).unwrap();
                let shown = cx.update_window(late, |_, window, cx| window.display(cx).map(|shown| shown.id())).unwrap();
                assert_eq!(shown, Some(screen));
                loom_host_close_window(7);
                cx.update(close_asked);
                cx.run_until_parked();
            }
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_front_window_names_the_main_screen() {
        use super::super::monitors::{self, Area};
        two(|cx, first, second| {
            let screens = [DisplayId::new(1), DisplayId::new(2)];
            cx.platform().simulate_display_added(screens[1], None);
            let screen = Area::from(cx.update_window(first, |_, window, cx| window.display(cx).unwrap().bounds()).unwrap());
            let named = || std::mem::take(&mut *monitors::FRONT.lock().unwrap());
            for (front, other) in [(first, second), (second, first)] {
                cx.update_window(front, |_, window, _| window.activate_window()).unwrap();
                cx.run_until_parked();
                assert_eq!(*monitors::FRONT.lock().unwrap(), screen);
                named();
                for to in [screens[1], screens[0]] {
                    for (moved, expected) in [(other, Area::default()), (front, screen)] {
                        cx.platform().window(moved).unwrap().simulate_move_to_display(to);
                        cx.run_until_parked();
                        assert_eq!(named(), expected);
                    }
                }
            }
        });
    }

    #[test]
    fn a_window_that_fails_to_open_is_reported() {
        two(|_, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100., false, false, 0);
            asked();
            loom_host_close_window(7);
            failed(7);
            assert_eq!(GOT.take(), [Got::Closed(7)]);
            assert!(OPENING.with_borrow(Vec::is_empty) && CLOSING.with_borrow(Vec::is_empty));
        });
    }

    #[test]
    fn a_request_for_another_window_is_settled_there() {
        two(|cx, first, second| {
            ASKS.set(Some(1));
            moves(cx, first, 7.);
            cx.run_until_parked();
            assert!(KEPT.with_borrow(|kept| kept.values().all(|kept| !kept.window.waits())));
            assert_eq!(current(), 1);
            cx.update_window(second, |_, window, cx| window.run_next_frame_callbacks(cx)).unwrap();
            assert!(GOT.take().contains(&Got::Frame(1, 300.)));
        });
    }

    #[test]
    fn a_request_made_outside_an_event_is_noticed_in_any_open_window() {
        two(|cx, first, _| {
            cx.run_until_parked();
            cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
            assert!(!loom_host_asks());
            for id in [0, 1] {
                let old = loom_host_select_window(id);
                window::loom_host_redraw();
                loom_host_select_window(old);
                assert!(loom_host_asks());
                cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
                cx.run_until_parked();
            }
            assert!(!loom_host_asks());
        });
    }

    #[test]
    fn a_change_before_the_drawing_reaches_the_other_window() {
        two(|cx, first, second| {
            STEPS.set(true);
            draw(cx, second);
            STEPS.set(false);
            GOT.take();
            cx.update_window(first, |_, window, cx| window.run_next_frame_callbacks(cx)).unwrap();
            assert!(GOT.take().contains(&Got::Frame(0, 480.)));
        });
    }

    #[test]
    fn closing_a_window_leaves_the_other_as_it_was() {
        two(|cx, first, second| {
            moves(cx, second, 9.);
            GOT.take();
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Closed(1)]);
            assert_eq!((surface::live(), current(), is_open(1)), (1, 0, false));
            assert_eq!(surface::snapshot().width, 480.);
            draw(cx, first);
            assert_eq!(GOT.take(), [Got::Frame(0, 480.)]);
        });
    }

    #[test]
    fn the_first_window_can_close_before_the_second() {
        two(|cx, first, second| {
            moves(cx, first, 9.);
            GOT.take();
            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Shown(1), Got::Closed(0)]);
            draw(cx, second);
            assert_eq!(GOT.take(), [Got::Frame(1, 300.)]);
        });
    }

    #[test]
    fn one_protected_window_shields_the_program_until_it_closes() {
        two(|cx, _, second| {
            loom_host_select_window(1);
            assert!(shield(true));
            loom_host_select_window(0);
            assert!(shield(false));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!shield(false));
        });
    }

    #[test]
    fn a_protected_window_that_closes_leaves_the_shield_to_the_other() {
        two(|cx, _, second| {
            loom_host_select_window(1);
            assert!(shield(true));
            loom_host_select_window(0);
            assert!(shield(true));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(OPEN.with_borrow(|open| open.iter().any(|pane| pane.shielded)));
        });
    }

    #[test]
    fn a_window_and_a_pop_up_opened_under_the_shield_raise_it_again() {
        use crate::desktop::shield::tests::is_raised_again;
        two(|cx, _, _| {
            assert!(!is_raised_again(|| cx.update(window::open_asked)));
            for (id, floats) in [(7, false), (8, true)] {
                loom_host_open_window(id, c"Late".into(), 200., 100., floats, false, 0);
                place::loom_host_place_window(id, place::LoomWindowPlace { state: 0, x: 10., y: 10., width: 200., height: 100. });
                assert!(is_raised_again(|| {
                    cx.update(window::open_asked);
                    cx.run_until_parked();
                }));
            }
            assert_eq!(windows().len(), 4);
        });
    }

    #[test]
    fn a_window_redrawn_alone_leaves_the_others() {
        two(|_, _, _| {
            let waiting = || KEPT.with_borrow(|kept| kept.values().any(|kept| kept.window.waits()));
            for (front, other) in [(0, 1), (1, 0)] {
                loom_host_select_window(front);
                redraw_window(front);
                redraw_window(99);
                share_requests();
                assert!(!waiting());
                redraw_window(other);
                assert!(waiting());
                KEPT.take();
                window::loom_host_redraw();
                loom_host_select_window(other);
                loom_host_select_window(front);
                share_requests();
                assert!(waiting());
                window::swap(&mut window::Kept::default());
                KEPT.take();
            }
        });
    }

    #[test]
    fn a_window_asks_before_it_closes() {
        extern "C" fn ask(id: u32) -> bool {
            id != 1
        }
        two(|cx, first, second| {
            assert!(may_close(1));
            loom_host_on_close(ask);
            for (window, closes) in [(first, true), (second, false)] {
                assert_eq!(VisualTestContext::from_window(window, cx).simulate_close(), closes);
            }
            MAY_CLOSE.set(None);
        });
    }

    #[test]
    fn one_accessible_window_stays_active_while_both_draw() {
        #[cfg(target_os = "windows")]
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[cfg(target_os = "windows")]
        static CHANGES: AtomicUsize = AtomicUsize::new(0);

        #[cfg(target_os = "windows")]
        extern "C" fn on_change(_: bool) {
            CHANGES.fetch_add(1, Ordering::SeqCst);
        }

        two(|cx, first, second| {
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            {
                CHANGES.store(0, Ordering::SeqCst);
                super::super::assistive::loom_assistive_observe(on_change);
            }
            let first_view = VisualTestContext::from_window(first, cx);
            first_view.simulate_accessibility_activation();

            draw(cx, first);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            draw(cx, first);
            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
        });
        assert!(!access::is_active());
    }

    #[test]
    fn closing_the_only_accessible_window_clears_activity_while_another_stays_open() {
        #[cfg(target_os = "windows")]
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[cfg(target_os = "windows")]
        static CHANGES: AtomicUsize = AtomicUsize::new(0);

        #[cfg(target_os = "windows")]
        extern "C" fn on_change(_: bool) {
            CHANGES.fetch_add(1, Ordering::SeqCst);
        }

        two(|cx, first, second| {
            #[cfg(target_os = "windows")]
            {
                CHANGES.store(0, Ordering::SeqCst);
                super::super::assistive::loom_assistive_observe(on_change);
            }
            let first_view = VisualTestContext::from_window(first, cx);
            first_view.simulate_accessibility_activation();

            draw(cx, first);
            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 2);

            draw(cx, second);
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
        });
        assert!(!access::is_active());
    }
}
