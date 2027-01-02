use super::{door::{Door, Doors}, panes, window::settle};
use gpui::{
    App, Bounds, Div, FocusHandle, InputHandler, InteractiveElement, Pixels, Point, Stateful, UTF16Selection, Window, bounds,
    point, px, size,
};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    ops::Range,
};

const NONE: u32 = u32::MAX;
pub(super) const REPEATED_TEXT: u32 = 9;
const MAX_IDLE_FIELD_TEXT: usize = 4096;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomHostRect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) found: bool,
}

pub(super) struct Edit<'a> {
    pub(super) kind: u32,
    pub(super) range: Option<Range<usize>>,
    pub(super) text: &'a str,
    pub(super) selected: Option<Range<usize>>,
    pub(super) physical: u32,
    pub(super) session: u32,
}

#[derive(Clone, Copy)]
enum Edits {
    Host(extern "C" fn(u32, u32, u32, u32, char_p::Raw, u32, u32, u32)),
    Program(fn(Edit<'_>)),
}

impl Edits {
    fn give(self, edit: Edit<'_>) {
        let (physical, session) = (edit.physical, edit.session);
        let host = match self {
            Self::Program(give) => return give(edit),
            Self::Host(host) => host,
        };
        let ((start, end), (from, to)) = (ends(edit.range), ends(edit.selected));
        if edit.text.is_empty() {
            host(edit.kind, session, start, end, char_p::Ref::from(c"").into(), from, to, physical);
        } else if let Some(text) = sanitized_c_box(edit.text) {
            host(edit.kind, session, start, end, text.as_ref().into(), from, to, physical);
        }
    }
}

#[derive(Clone, Copy)]
struct Hooks {
    edit: Edits,
    rect: extern "C" fn(u32, u32, u32) -> LoomHostRect,
    index: extern "C" fn(u32, f32, f32) -> u32,
}

#[derive(Default, PartialEq)]
struct Field {
    session: u32,
    offered: bool,
    text: String,
    secure: bool,
    anchor: usize,
    caret: usize,
    marked: Option<Range<usize>>,
    rect: Bounds<Pixels>,
}

impl Field {
    fn sync_from(&mut self, other: &Self) -> bool {
        let text_changed = self.text != other.text;
        if text_changed {
            self.text.clone_from(&other.text);
        }
        if other.text.is_empty() && self.text.capacity() > MAX_IDLE_FIELD_TEXT {
            self.text.shrink_to_fit();
        }
        self.session = other.session;
        self.offered = other.offered;
        self.secure = other.secure;
        self.anchor = other.anchor;
        self.caret = other.caret;
        self.marked.clone_from(&other.marked);
        self.rect = other.rect;
        text_changed
    }
}

enum Attend {
    None,
    Session {
        active: bool,
        root: Option<FocusHandle>,
    },
    TextChanged(FocusHandle),
    SelectionChanged(FocusHandle),
}

#[derive(Default)]
struct Native {
    root: Option<FocusHandle>,
    focus: Option<FocusHandle>,
    seen: Field,
    installed: u32,
    placed: Bounds<Pixels>,
}

thread_local! {
    static HOOKS: Door<Hooks> = const { Door::new() };
    static FIELD: RefCell<Field> = RefCell::default();
    static HOST: RefCell<Field> = RefCell::default();
    static HOST_BEGAN: Cell<bool> = const { Cell::new(false) };
    static NATIVE: RefCell<Native> = RefCell::default();
}

#[derive(Default)]
pub struct Kept {
    field: Field,
    host: Field,
    native: Native,
}

pub(super) const OWN: u32 = 1 << 31;

pub(super) fn is_of_host(session: u32) -> bool {
    session != 0 && session & OWN == 0
}

pub(super) fn host_writes() -> bool {
    active() && FIELD.with_borrow(|f| is_of_host(f.session))
}

pub(super) fn is_offered() -> bool {
    FIELD.with_borrow(|f| f.offered)
}

pub(super) fn host_began() -> bool {
    HOST_BEGAN.take()
}

pub(super) fn leave_to_host() {
    FIELD.with_borrow_mut(|f| {
        if !is_of_host(f.session) {
            HOST.with_borrow(|host| f.sync_from(host));
        }
    });
}

pub(super) fn forget_host() {
    HOST.take();
    HOST_BEGAN.set(false);
}

pub fn swap(kept: &mut Kept) {
    HOST.with_borrow_mut(|f| std::mem::swap(f, &mut kept.host));
    FIELD.with_borrow_mut(|f| std::mem::swap(f, &mut kept.field));
    NATIVE.with_borrow_mut(|n| std::mem::swap(n, &mut kept.native));
}

pub fn range(start: u32, end: u32) -> Option<Range<usize>> {
    (start != NONE && start <= end).then_some(start as usize..end as usize)
}

pub(super) fn ends(range: Option<Range<usize>>) -> (u32, u32) {
    let unit = |v: usize| u32::try_from(v).unwrap_or(NONE - 1).min(NONE - 1);
    range.map_or((NONE, NONE), |r| (unit(r.start), unit(r.end)))
}

pub(super) fn sanitized_text(text: &str) -> Cow<'_, str> {
    if text.as_bytes().contains(&0) {
        Cow::Owned(text.replace('\0', ""))
    } else {
        Cow::Borrowed(text)
    }
}

pub(super) fn sanitized_c_box(text: &str) -> Option<char_p::Box> {
    let clean = sanitized_text(text);
    std::ffi::CString::new(clean.as_bytes()).ok().map(char_p::Box::from)
}

fn edit(kind: u32, session: u32, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
    let Some(hooks) = HOOKS.get().filter(|_| session != 0) else { return };
    hooks.edit.give(Edit { kind, range, text, selected, physical: 0, session });
}

pub fn slice(text: &str, range: Range<usize>) -> (Range<usize>, String) {
    if range.start >= range.end {
        let mut at = 0;
        for c in text.chars() {
            let next = at + c.len_utf16();
            if range.start < next {
                return (at..at, String::new());
            }
            at = next;
        }
        return (at..at, String::new());
    }
    let (mut at, mut from, mut to) = (0, None, 0);
    let mut out = String::new();
    for (byte_at, c) in text.char_indices() {
        let next = at + c.len_utf16();
        if next > range.start && at < range.end {
            if from.is_none() {
                out.reserve((range.end - range.start).min(text.len() - byte_at));
            }
            from.get_or_insert(at);
            to = next;
            out.push(c);
        }
        at = next;
        if at >= range.end {
            break;
        }
    }
    let from = from.unwrap_or(range.start.min(at));
    (from..to.max(from), out)
}

pub fn start(root: &FocusHandle) {
    NATIVE.with_borrow_mut(|n| *n = Native { root: Some(root.clone()), ..Default::default() });
}

pub fn reset() {
    FIELD.with_borrow_mut(|f| *f = Field::default());
    NATIVE.with_borrow_mut(|n| *n = Native::default());
}

pub fn track(div: Div) -> Stateful<Div> {
    let div = div.id("field");
    match NATIVE.with_borrow(|n| n.focus.clone().or_else(|| n.root.clone())) {
        Some(focus) => div.track_focus(&focus),
        None => div,
    }
}

pub fn paste(text: &str) {
    edit(4, FIELD.with_borrow(|f| f.session), None, text, None);
}

pub fn type_without_field(text: &str, is_held: bool, physical: u32) {
    without_session(if is_held { REPEATED_TEXT } else { 0 }, text, physical);
}

pub fn paste_keyboard(text: &str, is_plain: bool) {
    if !active() {
        without_session(4, text, is_plain.into());
    } else if !text.is_empty() {
        paste(text);
    }
}

fn without_session(kind: u32, text: &str, physical: u32) {
    if let Some(hooks) = HOOKS.get() {
        hooks.edit.give(Edit { kind, range: None, text, selected: None, physical, session: 0 });
    }
}

pub fn attend(window: &mut Window, cx: &mut App) {
    let action = FIELD.with_borrow(|now| {
        NATIVE.with_borrow_mut(|n| {
            let session_changed = n.seen.session != now.session;
            let selection_changed = (n.seen.anchor, n.seen.caret, &n.seen.marked)
                != (now.anchor, now.caret, &now.marked);
            let text_changed = n.seen.sync_from(now);
            if session_changed {
                Attend::Session {
                    active: now.session != 0,
                    root: n.root.clone(),
                }
            } else if let Some(focus) = &n.focus {
                if text_changed {
                    Attend::TextChanged(focus.clone())
                } else if selection_changed {
                    Attend::SelectionChanged(focus.clone())
                } else {
                    Attend::None
                }
            } else {
                Attend::None
            }
        })
    });
    match action {
        Attend::None => {}
        Attend::Session { active, root } => {
            let focus = active.then(|| cx.focus_handle());
            NATIVE.with_borrow_mut(|n| n.focus = focus.clone());
            if let Some(target) = focus.or(root) {
                window.focus(&target, cx);
            }
            window.refresh();
        }
        Attend::TextChanged(focus) => window.notify_text_input_changed(&focus),
        Attend::SelectionChanged(focus) => window.notify_text_selection_changed(&focus),
    }
}

pub(super) fn is_secure() -> bool {
    FIELD.with_borrow(|f| f.session != 0 && f.secure)
}

pub(super) fn may_move_text() -> bool {
    FIELD.with_borrow(|f| f.session == 0 || !f.secure && f.marked.is_none())
}

pub(super) fn marked_again(range: &Range<usize>, text: &str) -> Option<Range<usize>> {
    FIELD.with_borrow(|f| {
        let mut units = f.text.encode_utf16().skip(range.start);
        let is_same = text.encode_utf16().eq(units.by_ref().take(range.len())) && range.end <= f.text.encode_utf16().count();
        let [from, to] = [f.anchor, f.caret].map(|end| end.saturating_sub(range.start));
        is_same.then(|| from.min(to)..from.max(to))
    })
}

pub(super) fn composes() -> bool {
    FIELD.with_borrow(|f| f.marked.is_some())
}

pub fn active() -> bool {
    FIELD.with_borrow(|f| f.session != 0 && !f.offered)
}

#[cfg(all(test, feature = "capture"))]
pub(super) fn published() -> Option<(u32, bool, String, Option<Range<usize>>, [f32; 4])> {
    FIELD.with_borrow(|f| {
        let rect = [f.rect.origin.x, f.rect.origin.y, f.rect.size.width, f.rect.size.height].map(f32::from);
        (f.session != 0).then(|| (f.session, f.secure, f.text.clone(), f.marked.clone(), rect))
    })
}

#[cfg(any(target_os = "android", test))]
pub(super) fn hit(at: Point<Pixels>, window: &mut Window) -> bool {
    if !takes_keys() {
        return false;
    }
    let session = FIELD.with_borrow(|f| Session(f.session));
    session
        .place(None, window)
        .is_some_and(|rect| rect.contains(&at))
}

pub fn takes_keys() -> bool {
    active() && FIELD.with_borrow(|f| NATIVE.with_borrow(|n| f.session == n.installed))
}

pub fn moved() -> bool {
    FIELD.with_borrow(|f| NATIVE.with_borrow(|n| f.session != n.seen.session || f.session != 0 && f.rect != n.placed))
}

pub fn install(window: &mut Window, cx: &mut App) {
    let (session, rect) = FIELD.with_borrow(|f| (f.session, f.rect));
    let Some(focus) = NATIVE.with_borrow(|n| n.focus.clone().filter(|_| session != 0 && n.seen.session == session)) else { return };
    window.handle_input(&focus, Session(session), cx);
    if NATIVE.with_borrow_mut(|n| {
        n.installed = session;
        std::mem::replace(&mut n.placed, rect)
    }) != rect {
        window.invalidate_character_coordinates();
    }
}

pub fn replay(kind: u32, text: &str, selected: Option<Range<usize>>, window: &mut Window, cx: &mut App) {
    let mut session = Session(FIELD.with_borrow(|f| f.session));
    match kind {
        0 => session.replace_text_in_range(None, text, window, cx),
        1 => session.replace_and_mark_text_in_range(None, text, selected, window, cx),
        _ => session.unmark_text(window, cx),
    }
}

pub(super) struct Session(pub(super) u32);

impl Session {
    fn read<T>(&self, f: impl FnOnce(&Field) -> T) -> Option<T> {
        FIELD.with_borrow(|field| (field.session == self.0).then(|| f(field)))
    }

    fn place(&self, range: Option<Range<usize>>, window: &mut Window) -> Option<Bounds<Pixels>> {
        panes::enter(window);
        let (start, end) = ends(range);
        let rect = (HOOKS.get()?.rect)(self.0, start, end);
        rect.found.then(|| bounds(point(px(rect.x), px(rect.y)), size(px(rect.w), px(rect.h))))
    }

    fn apply(&self, kind: u32, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, window: &mut Window, cx: &mut App) {
        panes::enter(window);
        super::window::stop_fling(true);
        if self.read(|_| ()).is_none() {
            return;
        }
        edit(kind, self.0, range, text, selected);
        FIELD.with_borrow(|now| {
            if now.session == self.0 {
                NATIVE.with_borrow_mut(|n| {
                    if n.seen.session == self.0 {
                        let _ = n.seen.sync_from(now);
                    }
                });
            }
        });
        settle(window, cx);
    }
}

impl InputHandler for Session {
    fn selected_text_range(&mut self, _: bool, window: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        panes::enter(window);
        self.read(|f| UTF16Selection { range: f.anchor.min(f.caret)..f.anchor.max(f.caret), reversed: f.caret < f.anchor })
    }

    fn marked_text_range(&mut self, window: &mut Window, _: &mut App) -> Option<Range<usize>> {
        panes::enter(window);
        self.read(|f| f.marked.clone()).flatten()
    }

    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, window: &mut Window, _: &mut App) -> Option<String> {
        panes::enter(window);
        let (found, text) = self.read(|f| (!f.secure).then(|| slice(&f.text, range))).flatten()?;
        *adjusted = Some(found);
        Some(text)
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut App) {
        super::idle::received();
        self.apply(0, range, text, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        super::idle::received();
        self.apply(1, range, text, selected, window, cx);
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.apply(2, None, "", None, window, cx);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, window: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        self.place(Some(range), window)
    }

    fn element_bounds(&mut self, window: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        self.place(None, window)
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, window: &mut Window, _: &mut App) -> Option<usize> {
        panes::enter(window);
        let index = (HOOKS.get()?.index)(self.0, at.x.into(), at.y.into());
        (index != NONE).then_some(index as usize)
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.apply(3, Some(range), "", None, window, cx);
    }

    fn text_length_utf16(&mut self, window: &mut Window, _: &mut App) -> Option<usize> {
        panes::enter(window);
        self.read(|f| (!f.secure).then(|| f.text.encode_utf16().count())).flatten()
    }

    fn accepts_text_input(&mut self, window: &mut Window, _: &mut App) -> bool {
        panes::enter(window);
        self.read(|f| !f.secure && !(f.offered && window.last_input_was_touch())).unwrap_or(false)
    }

    fn prefers_ime_for_printable_keys(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.accepts_text_input(window, cx)
    }
}

pub fn loom_host_text_input(
    edit: extern "C" fn(u32, u32, u32, u32, char_p::Raw, u32, u32, u32),
    rect: extern "C" fn(u32, u32, u32) -> LoomHostRect,
    index: extern "C" fn(u32, f32, f32) -> u32,
) {
    HOOKS.set(Some(Hooks { edit: Edits::Host(edit), rect, index }));
}

pub(super) fn edit_with(
    edit: fn(Edit<'_>),
    rect: extern "C" fn(u32, u32, u32) -> LoomHostRect,
    index: extern "C" fn(u32, f32, f32) -> u32,
) {
    HOOKS.set(Some(Hooks { edit: Edits::Program(edit), rect, index }));
}

#[ffi_export]
pub fn loom_host_field(
    session: u32,
    offered: bool,
    text: char_p::Ref<'_>,
    secure: bool,
    anchor: u32,
    caret: u32,
    marked_start: u32,
    marked_end: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let shown = (session, offered, text, secure, [anchor, caret, marked_start, marked_end], [x, y, w, h]);
    if !super::door::leads_to_page() {
        return FIELD.with_borrow_mut(|f| publish(f, shown));
    }
    let before = HOST.with_borrow_mut(|f| {
        let before = if f.offered { 0 } else { f.session };
        publish(f, shown);
        before
    });
    if session != 0 && !offered && session != before {
        HOST_BEGAN.set(true);
    }
    FIELD.with_borrow_mut(|f| {
        if f.session & OWN == 0 {
            HOST.with_borrow(|host| f.sync_from(host));
        }
    });
}

pub(super) fn show_own(session: u32, text: char_p::Ref<'_>, secure: bool, places: [u32; 4], frame: [f32; 4]) {
    FIELD.with_borrow_mut(|f| publish(f, (session | OWN, false, text, secure, places, frame)));
}

type Published<'a> = (u32, bool, char_p::Ref<'a>, bool, [u32; 4], [f32; 4]);

fn publish(f: &mut Field, (session, offered, text, secure, [anchor, caret, marked_start, marked_end], [x, y, w, h]): Published<'_>) {
    if offered {
        *f = Field { session, offered, ..Default::default() };
        return;
    }
    let rect = bounds(point(px(x), px(y)), size(px(w), px(h)));
    let marked = range(marked_start, marked_end);
    let text = text.to_str();
    if f.text != text {
        f.text.clear();
        f.text.push_str(text);
    }
    if text.is_empty() && f.text.capacity() > MAX_IDLE_FIELD_TEXT {
        f.text.shrink_to_fit();
    }
    f.session = session;
    f.offered = false;
    f.secure = secure;
    f.anchor = anchor as usize;
    f.caret = caret as usize;
    f.marked = marked;
    f.rect = rect;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "capture")]
    #[test]
    fn paste_without_text_does_not_send_a_composition_cancel() {
        use gpui::{ClipboardItem, Image, TestAppContext};

        thread_local! {
            static EDITS: Cell<u32> = const { Cell::new(0) };
            static KIND: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
        }
        extern "C" fn edited(kind: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32, physical: u32) {
            KIND.set(Some((kind, physical)));
            EDITS.set(EDITS.get() + 1);
        }
        extern "C" fn rect(_: u32, _: u32, _: u32) -> LoomHostRect {
            LoomHostRect { x: 0., y: 0., w: 1., h: 16., found: true }
        }
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 { NONE }

        let _guard = super::super::media::tests::exclusive();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        loom_host_text_input(edited, rect, index);
        loom_host_field(1, false, c"aにほんb".into(), false, 2, 2, 1, 4, 0., 0., 1., 16.);
        let window = cx.open_window(size(px(420.), px(560.)), super::super::window::screen_view);
        cx.run_until_parked();
        let paste = if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" };
        cx.simulate_keystrokes(window.into(), paste);
        cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, ClipboardItem::new_image(&Image::empty())));
        cx.simulate_keystrokes(window.into(), paste);
        assert_eq!(EDITS.get(), 0);
        cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, ClipboardItem::new_string("日本".into())));
        cx.simulate_keystrokes(window.into(), paste);
        assert_eq!(EDITS.get(), 1);
        assert_eq!(KIND.get(), Some((4, 0)));
        loom_host_field(0, false, c"".into(), false, 0, 0, NONE, NONE, 0., 0., 1., 16.);
        cx.simulate_keystrokes(window.into(), paste);
        assert_eq!(EDITS.get(), 2);
        #[cfg(not(target_os = "macos"))]
        {
            cx.simulate_keystrokes(window.into(), "ctrl-shift-v");
            assert_eq!(EDITS.get(), 3);
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn only_a_primary_tap_checks_the_field_for_the_keyboard() {
        use super::super::{media, window};
        use gpui::TouchPhase::{Cancelled, Ended, Moved, Started};
        use gpui::{
            PlatformInput, PlatformWindow, TestAppContext, TouchEvent, TouchId, VisualTestContext,
        };

        thread_local! {
            static SCROLLS: Cell<usize> = const { Cell::new(0) };
            static QUERIES: Cell<usize> = const { Cell::new(0) };
            static BUTTONS: RefCell<Vec<(u32, u32)>> = RefCell::default();
        }
        extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
        extern "C" fn mouse(kind: u32, _: f32, _: f32, button: u32, _: u32, _: u32) {
            BUTTONS.with_borrow_mut(|buttons| buttons.push((kind, button)));
        }
        extern "C" fn scroll(_: f32, _: f32, _: f32, dy: f32, _: bool, _: u32) {
            if dy != 0. {
                SCROLLS.set(SCROLLS.get() + 1);
            }
        }
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        extern "C" fn edited(_: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32, _: u32) {}
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
            NONE
        }
        extern "C" fn rect(session: u32, start: u32, end: u32) -> LoomHostRect {
            if (session, start, end) != (9, NONE, NONE) {
                return LoomHostRect::default();
            }
            QUERIES.set(QUERIES.get() + 1);
            LoomHostRect {
                x: 32.,
                y: 792.,
                w: 340.,
                h: 48.,
                found: true,
            }
        }

        let _guard = media::tests::exclusive();
        window::forget();
        reset();
        window::install_hooks(frame, mouse, scroll, key);
        loom_host_text_input(edited, rect, index);
        let focus = |secure| {
            loom_host_field(
                9,
                false,
                c"1234".into(),
                secure,
                3,
                1,
                NONE,
                NONE,
                60.,
                800.,
                1.,
                16.,
            );
        };
        focus(false);
        let mut cx = TestAppContext::builder()
            .with_text_system(gpui_platform::current_text_system())
            .build();
        let handle = cx
            .open_window(size(px(413.), px(866.)), window::screen_view)
            .into();
        let mut visual = VisualTestContext::from_window(handle, &cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
        let callbacks = visual.platform_window().callbacks();
        let touch = |phase, y| {
            let event = TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(210.), px(y)),
                ..Default::default()
            };
            callbacks.dispatch_input(PlatformInput::Touch(event));
        };
        let check = |queries, requests| {
            assert_eq!(QUERIES.take(), queries, "field lookups");
            assert_eq!(
                window::KEYBOARD_REQUESTS.take(),
                requests,
                "keyboard requests"
            );
        };
        touch(Started, 500.);
        touch(Moved, 730.);
        check(0, 0);
        touch(Ended, 812.);
        check(0, 0);
        assert!(SCROLLS.get() > 0);
        assert!(BUTTONS.take().is_empty());
        touch(Started, 500.);
        touch(Ended, 812.);
        check(0, 0);
        touch(Started, 812.);
        touch(Cancelled, 812.);
        check(0, 0);
        #[cfg(not(target_os = "macos"))]
        {
            touch(Started, 812.);
            cx.advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            touch(Ended, 812.);
            assert_eq!(BUTTONS.take(), [(1, 1), (2, 1)]);
            check(0, 0);
        }
        for secure in [false, true] {
            focus(secure);
            for _ in 0..2 {
                touch(Started, 812.);
                check(0, 0);
                touch(Ended, 812.);
                assert_eq!(BUTTONS.take(), [(1, 0), (2, 0)]);
                check(1, 1);
            }
        }
        touch(Started, 500.);
        touch(Ended, 500.);
        check(1, 0);
        callbacks.dispatch_input(PlatformInput::MouseUp(gpui::MouseUpEvent {
            position: point(px(210.), px(812.)),
            ..Default::default()
        }));
        check(0, 0);
        visual.update(|window, _| {
            assert!(!hit(point(px(210.), px(500.)), window));
            assert!(hit(point(px(210.), px(812.)), window));
            loom_host_field(9, true, c"".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 0., 0.);
            assert!(!hit(point(px(210.), px(812.)), window));
        });
        check(2, 0);
        touch(Started, 812.);
        touch(Ended, 812.);
        check(0, 0);
        reset();
        window::forget();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_tap_finds_the_field_and_opens_the_keyboard() {
        use gpui::{AppContext, TestAppContext};

        extern "C" fn edited(_: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32, _: u32) {}
        extern "C" fn rect(_: u32, _: u32, _: u32) -> LoomHostRect {
            LoomHostRect { x: 0., y: 0., w: 1., h: 16., found: true }
        }
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 { NONE }

        let _guard = super::super::media::tests::exclusive();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        loom_host_text_input(edited, rect, index);
        reset();
        let window = cx.open_window(size(px(420.), px(560.)), super::super::window::screen_view);
        cx.run_until_parked();
        loom_host_field(9, false, c"".into(), false, 0, 0, NONE, NONE, 0., 0., 200., 24.);
        let field = cx.update_window(window.into(), |_, window, cx| Session(9).element_bounds(window, cx)).unwrap();
        assert_eq!(field, Some(bounds(point(px(0.), px(0.)), size(px(1.), px(16.)))), "a tap finds the field and opens the keyboard");
        reset();
    }

    #[cfg(all(feature = "capture", target_os = "linux"))]
    #[test]
    fn a_selection_leaves_the_clipboard_alone_and_a_middle_click_pastes_it() {
        use super::super::window;
        use gpui::{AppContext, ClipboardItem, MouseButton, MouseDownEvent, PlatformInput, TestAppContext};

        thread_local! {
            static PASTES: RefCell<Vec<u32>> = RefCell::default();
        }
        extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
        extern "C" fn mouse(kind: u32, _: f32, _: f32, button: u32, _: u32, _: u32) {
            match (kind, button) {
                (1, 0) => window::loom_host_select(c"picked".into()),
                (1, 2) => window::loom_host_paste(true),
                _ => {}
            }
        }
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        extern "C" fn edited(kind: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32, _: u32) {
            PASTES.with_borrow_mut(|pastes| pastes.push(kind));
        }
        extern "C" fn rect(_: u32, _: u32, _: u32) -> LoomHostRect {
            LoomHostRect { x: 0., y: 0., w: 1., h: 16., found: true }
        }
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 { NONE }

        window::install_hooks(frame, mouse, scroll, key);
        loom_host_text_input(edited, rect, index);
        loom_host_field(1, false, c"a".into(), false, 1, 1, NONE, NONE, 0., 0., 1., 16.);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), window::screen_view);
        cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, ClipboardItem::new_string("copied".into())));
        for button in [MouseButton::Left, MouseButton::Middle] {
            let event = MouseDownEvent { button, position: gpui::point(px(5.), px(5.)), modifiers: Default::default(), click_count: 1, first_mouse: false };
            cx.update_window(handle.into(), |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(event), cx)).unwrap();
        }
        assert_eq!(PASTES.take(), [4]);
        let middle = MouseDownEvent { button: MouseButton::Middle, position: gpui::point(px(5.), px(5.)), modifiers: Default::default(), click_count: 1, first_mouse: false };
        window::follow_primary_paste(false);
        cx.update_window(handle.into(), |_, window, cx| window.dispatch_event(PlatformInput::MouseDown(middle), cx)).unwrap();
        window::follow_primary_paste(true);
        assert_eq!(PASTES.take(), [0u32; 0], "the desktop has middle click paste switched off");
        assert_eq!(cx.update(|cx| cx.read_clipboard(gpui::ClipboardKind::Primary)).and_then(|item| item.text()).as_deref(), Some("picked"));
        assert_eq!(cx.update(|cx| cx.read_clipboard(gpui::ClipboardKind::Standard)).and_then(|item| item.text()).as_deref(), Some("copied"));
        reset();
    }

    #[test]
    fn slices_by_utf16_units_without_splitting_characters() {
        let text = "a😀e\u{301}日";
        assert_eq!(slice(text, 0..1), (0..1, "a".into()));
        assert_eq!(slice(text, 2..3), (1..3, "😀".into()));
        assert_eq!(slice(text, 1..4), (1..4, "😀e".into()));
        assert_eq!(slice(text, 5..99), (5..6, "日".into()));
        assert_eq!(slice(text, 99..100), (6..6, String::new()));
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn empty_ranges_stay_empty_and_align_to_character_boundaries() {
        let text = "a😀e\u{301}日";
        assert_eq!(slice(text, 0..0), (0..0, String::new()));
        assert_eq!(slice(text, 1..1), (1..1, String::new()));
        assert_eq!(slice(text, 2..2), (1..1, String::new()));
        assert_eq!(slice(text, 3..3), (3..3, String::new()));
        assert_eq!(slice(text, 2..1), (1..1, String::new()));
        assert_eq!(slice(text, 6..6), (6..6, String::new()));
        assert_eq!(slice(text, 99..99), (6..6, String::new()));
    }

    #[test]
    fn ranges_round_trip_through_the_c_interface() {
        assert_eq!(ends(None), (NONE, NONE));
        assert_eq!(range(NONE, NONE), None);
        assert_eq!(range(3, 2), None);
        assert_eq!(range(2, 5), Some(2..5));
        assert_eq!(ends(Some(2..5)), (2, 5));
        assert_eq!(ends(Some(0..usize::MAX)), (0, NONE - 1));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn unchanged_redraws_reuse_seen_text_and_clearing_shrinks_oversized_buffers() {
        use gpui::{AppContext, TestAppContext};
        use std::ffi::CString;

        let _guard = super::super::media::tests::exclusive();
        reset();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(420.), px(560.)), super::super::window::screen_view);
        let draft = CString::new("Draft line with UTF-8 content. ".repeat(200)).unwrap();
        assert!(draft.as_bytes().len() > MAX_IDLE_FIELD_TEXT);
        loom_host_field(1, false, draft.as_c_str().into(), false, 10, 10, NONE, NONE, 0., 0., 200., 24.);
        cx.update_window(handle.into(), |_, window, cx| attend(window, cx)).unwrap();

        let (field_ptr, field_cap) = FIELD.with_borrow(|f| (f.text.as_ptr(), f.text.capacity()));
        let (seen_ptr, seen_cap) = NATIVE.with_borrow(|n| (n.seen.text.as_ptr(), n.seen.text.capacity()));
        assert!(field_cap > MAX_IDLE_FIELD_TEXT && seen_cap > MAX_IDLE_FIELD_TEXT);

        for caret in [10_u32, 24, 24, 40] {
            loom_host_field(1, false, draft.as_c_str().into(), false, 8, caret, 8, caret, 0., 0., 200., 24.);
            cx.update_window(handle.into(), |_, window, cx| attend(window, cx)).unwrap();
            assert_eq!(FIELD.with_borrow(|f| f.text.as_ptr()), field_ptr);
            assert_eq!(NATIVE.with_borrow(|n| n.seen.text.as_ptr()), seen_ptr);
            assert_eq!(NATIVE.with_borrow(|n| (n.seen.anchor, n.seen.caret, n.seen.marked.clone())), (8, caret as usize, Some(8..caret as usize)));
        }

        loom_host_field(1, false, c"short reply".into(), false, 5, 5, NONE, NONE, 0., 0., 200., 24.);
        cx.update_window(handle.into(), |_, window, cx| attend(window, cx)).unwrap();
        assert_eq!(FIELD.with_borrow(|f| f.text.as_ptr()), field_ptr);
        assert_eq!(NATIVE.with_borrow(|n| n.seen.text.as_ptr()), seen_ptr);
        assert!(NATIVE.with_borrow(|n| n.seen.text == "short reply"));

        loom_host_field(1, false, c"".into(), false, 0, 0, NONE, NONE, 0., 0., 200., 24.);
        cx.update_window(handle.into(), |_, window, cx| attend(window, cx)).unwrap();
        assert!(FIELD.with_borrow(|f| f.text.capacity()) <= MAX_IDLE_FIELD_TEXT);
        assert!(NATIVE.with_borrow(|n| n.seen.text.capacity()) <= MAX_IDLE_FIELD_TEXT);

        loom_host_field(0, false, c"".into(), false, 0, 0, NONE, NONE, 0., 0., 0., 0.);
        cx.update_window(handle.into(), |_, window, cx| attend(window, cx)).unwrap();
        assert!(NATIVE.with_borrow(|n| n.focus.is_none()));
        drop(cx);
        super::super::surface::recycle();
    }

    #[test]
    fn sanitized_text_borrows_clean_input_and_strips_nul_bytes() {
        assert!(matches!(sanitized_text("hello"), Cow::Borrowed("hello")));
        let stripped = sanitized_text("a\0b\0c");
        assert!(matches!(stripped, Cow::Owned(_)));
        assert_eq!(stripped.as_ref(), "abc");
        assert_eq!(sanitized_c_box("plain").unwrap().as_ref().to_str(), "plain");
        assert_eq!(sanitized_c_box("a\0b").unwrap().as_ref().to_str(), "ab");
        let (_, empty) = slice("abcdef", 10..20);
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);
    }
}
