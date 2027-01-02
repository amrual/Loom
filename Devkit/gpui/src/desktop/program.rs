mod access;
mod drops;
mod gestures;
mod guest;
mod input;
mod look;
mod menu;
mod picture;
mod popup;
mod system;
mod waiting;
#[cfg(feature = "capture")]
mod steps;
#[cfg(all(test, feature = "capture"))]
pub(super) mod tests;

use super::{text::private, field, media::named_pictures::set_own, pinch, stage, window};
use loom_bridge::{CallKind, Held, Holder, Opening, PageCall, Point, Pointer, Slot, Step, View, commands::{self, typing}, Sign, Theme};
pub use super::place::LoomWindowPlace as Place;
pub use loom_bridge::{open_sounds, Environment, FunctionKind, Input, NamedBinding, Snapshot, Trust};
pub use loom_render::text::{NamedPicture, PictureSource, TextStyles};
pub use super::spelling::spell;
pub use system::{System, system};
pub use popup::{Anchor, MenuAnswer, MenuPage, MenuRows};
pub use loom_bridge::menu_levels::Row as MenuRow;
pub use stage::runtime_render::OwnModels;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    rc::Rc,
};

const ROUNDS: usize = 8;
const MOST_CALLS: usize = 4096;
const SHORTEST: f64 = 0.001;
const UNSEEN_STEP: f64 = 1. / 60.;
const TOGGLED: u32 = 2;

fn full_screen(args: &[Input<'_>]) -> Option<u32> {
    match args {
        [] => Some(TOGGLED),
        [Input::Bool(wanted), ..] => Some(u32::from(*wanted)),
        _ => None,
    }
}

fn dragged<'a>(args: &'a [Input<'a>]) -> impl Iterator<Item = &'a str> {
    let paths = args.iter().flat_map(|arg| if let Input::List(paths) = arg { paths } else { std::slice::from_ref(arg) });
    let paths = paths.filter_map(|path| if let Input::Text(path) = path { Some(*path) } else { None });
    paths.filter(|path| std::path::Path::new(path).exists())
}

pub struct Document<'a> {
    pub bytes: &'a [u8],
    pub trust: Trust,
    pub is_dark: bool,
    pub is_right_to_left: bool,
    pub is_fixture: bool,
    pub background: Option<&'a str>,
    pub glass: Option<Glass>,
    pub state: &'a [(&'a str, Input<'a>)],
    pub functions: &'a [NamedBinding<'a, 'static>],
    pub environment: Environment<'static>,
    pub pictures: PictureSource,
    pub models: OwnModels,
    pub sounds: Option<u64>,
    pub fonts: Option<TextStyles>,
    pub menu: Option<MenuPage>,
    pub checks_words: bool,
}

pub struct Within<'a> {
    pub bytes: &'a [u8],
    pub trust: Trust,
    pub state: &'a [(&'a str, Input<'a>)],
    pub functions: &'a [NamedBinding<'a, 'static>],
    pub environment: Environment<'static>,
    pub passes_through: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glass {
    Gpui,
    Flat,
}

#[derive(Clone, Copy)]
struct Panels {
    are_kept: bool,
    are_blurred: bool,
}

impl Panels {
    fn drawn(self, system_reduces: bool) -> [bool; 2] {
        let reduces = system_reduces || super::glass::loom_renderer_is_software() && !self.are_kept;
        [reduces, self.are_blurred && !reduces]
    }
}

fn panels(chosen: Option<Glass>) -> Panels {
    let named = std::env::var("LOOM_GLASS").ok().and_then(|name| match &*name {
        "gpui" => Some(Glass::Gpui),
        "flat" => Some(Glass::Flat),
        _ => None,
    });
    let wanted = chosen.or(named);
    let are_kept = wanted.map_or_else(|| std::env::var("GPUI_RENDERER").is_ok_and(|name| name == "wgpu"), |glass| glass == Glass::Gpui);
    Panels { are_kept, are_blurred: wanted != Some(Glass::Flat) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Call(CallKind);

impl Call {
    pub fn kind(&self) -> FunctionKind {
        match self.0 {
            CallKind::Source { .. } => FunctionKind::Source,
            CallKind::Async { .. } => FunctionKind::Async,
            _ => FunctionKind::Action,
        }
    }
}

pub enum Note<'a> {
    Copied(&'a str),
    Field { session: u32, text: Option<&'a str>, selection: [u32; 2], marked: Option<[u32; 2]>, undo: u32, caret: [f64; 4] },
}

pub trait Program {
    fn opened(&mut self, _page: &Page) {}
    fn moved(&mut self, _page: &Page, _place: Place) {}
    fn darkened(&mut self, _page: &Page, _is_dark: bool) {}
    fn note(&mut self, _note: Note<'_>) {}
    fn menu(&mut self, _page: &Page, _answer: MenuAnswer<'_>) {}
    fn drawn(&mut self, _page: &Page) {}
    fn event(&mut self, page: &Page, name: &str, args: &[Input<'_>]);
    fn call(&mut self, page: &Page, call: Call, name: &str, args: &[Input<'_>]);
}

type Work = Box<dyn FnOnce(&Page)>;

struct Timer {
    at: f64,
    order: u64,
    work: Work,
}

#[derive(Clone, Copy, PartialEq)]
enum Asks {
    Pointer,
    Wheel,
    Drag,
}

struct Embedded {
    slot: String,
    passes_through: bool,
    asks: bool,
    closes_with_slot: bool,
    is_read_by_host: bool,
    page: Page,
}

struct Running {
    id: u64,
    slots: Vec<String>,
    background: Option<String>,
    panels: Panels,
    view: Cell<View>,
    ahead: Cell<f64>,
    is_told: Cell<bool>,
    is_changed: Cell<bool>,
    is_secret: Cell<bool>,
    forbids: Cell<bool>,
    system: Cell<System>,
    motion_sources: RefCell<BTreeMap<u32, u64>>,
    beeps: RefCell<BTreeSet<String>>,
    orders: Cell<u64>,
    timers: RefCell<Vec<Timer>>,
    calls: RefCell<VecDeque<PageCall>>,
    answers: RefCell<VecDeque<MenuAnswer<'static>>>,
    program: RefCell<Box<dyn Program>>,
    hands: input::Hands,
    look: RefCell<Option<look::Lock>>,
    inner: RefCell<Vec<Embedded>>,
    gathered: Cell<Option<u64>>,
    has_views: Cell<bool>,
    holds_secrets: Cell<bool>,
    host: guest::Host,
    stirs: Cell<u64>,
    is_shielded: Cell<bool>,
    planes: RefCell<guest::Planes>,
    holder: RefCell<Holder>,
    described: RefCell<access::Described>,
    menu: Option<MenuPage>,
    popup: RefCell<Option<popup::Popup>>,
    is_inner: bool,
    is_guest: bool,
    number: u64,
}

struct Own {
    background: Option<String>,
    panels: Panels,
    menu: Option<MenuPage>,
    program: Box<dyn Program>,
    is_inner: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.look.take());
        if self.is_guest {
            loom_bridge::tell_page_host(self.id);
            loom_bridge::unseat_page(self.id);
            if private::holds(self.id) {
                private::loom_text_private_forget(self.id);
                loom_bridge::with_page(self.id, |page| page.invalidate_host_resources());
            }
        } else {
            loom_bridge::loom_bridge_free(self.id);
        }
    }
}

thread_local! {
    static RUNNING: RefCell<Option<Page>> = const { RefCell::new(None) };
}

fn running() -> Option<Page> {
    RUNNING.with_borrow(Clone::clone)
}

#[cfg(feature = "capture")]
pub(super) fn wait_led(seconds: f64) {
    if let Some(page) = running().filter(Page::is_led) {
        page.wait(seconds);
    }
}

pub(super) fn checks_window() -> bool {
    running().is_some_and(|page| loom_bridge::with_page(page.0.id, |page| page.checks_window()) == Some(true))
}

fn beep() {
    #[cfg(all(test, feature = "capture"))]
    BEEPS.set(BEEPS.get() + 1);
    #[cfg(all(not(test), target_os = "linux"))]
    super::sound_theme::play_notification_sound("", "bell");
    #[cfg(all(not(test), target_os = "windows"))]
    super::sounds::loom_sound_beep();
}

#[cfg(all(test, feature = "capture"))]
thread_local! {
    pub(super) static RENDERS: RefCell<BTreeMap<u64, usize>> = const { RefCell::new(BTreeMap::new()) };
    pub(super) static BEEPS: Cell<usize> = const { Cell::new(0) };
}

struct Shown;

impl Drop for Shown {
    fn drop(&mut self) {
        RUNNING.take();
        system::forget();
        set_own(None);
        field::reset();
        drops::forget();
        window::forget_scrolls();
        pinch::forget();
        super::touch::forget();
    }
}

#[cfg(feature = "capture")]
pub use steps::Mouse;
pub(super) use guest::{enter, invite, leave, swap, uninvite};
#[cfg(all(test, feature = "capture"))]
pub(super) use input::{index, rect};
pub(super) use picture::held_picture;
pub use loom_strings::characters;

#[derive(Clone)]
pub struct Page(Rc<Running>);

impl Page {
    fn start(document: Document<'_>, size: [f32; 2], scale: f32, is_capturing: bool, program: Box<dyn Program>) -> Result<Self, String> {
        let Document { bytes, trust, is_dark, is_right_to_left, is_fixture, background, glass, state, functions, environment, pictures, models, sounds, fonts, menu, checks_words } = document;
        if checks_words {
            system::open_speller();
        }
        super::text::ensure_system();
        stage::runtime_render::answer_pages();
        set_own(Some(pictures));
        stage::runtime_render::set_own_models(models);
        let panels = panels(glass);
        let [reduces_transparency, blurs] = panels.drawn(false);
        let view = View {
            size: size.map(f64::from), scale: scale.into(), now: 0., is_dark, is_right_to_left, is_fixture, is_capturing,
            is_active: true, is_key: true, reduces_transparency, blurs, is_spoken: false, reduces_motion: false, forbids_selection: false,
        };
        let fonts = fonts.map(|fonts| stage::runtime_render::page_styles(&fonts)).unwrap_or_default();
        let sounds = (!is_capturing).then_some(sounds);
        let own = Own { background: background.map(str::to_owned), panels, menu, program, is_inner: false };
        Self::begin(Opening { bytes, trust, state, functions, environment, view, sounds, fonts: &fonts }, own)
    }

    fn begin(opening: Opening<'_>, own: Own) -> Result<Self, String> {
        let view = opening.view;
        let page = Self::new(loom_bridge::open_page(opening)?, view, own, false);
        page.with(|page| page.set_keeps_tooltip(true));
        page.with(|page| page.set_heeds_focus_calls(true));
        page.tick();
        page.command(&[Input::Text("projectChanges"), Input::List(&[])]);
        page.command(&[Input::Text("resume")]);
        Ok(page)
    }

    fn new((id, slots): (u64, Vec<String>), view: View, Own { background, panels, menu, program, is_inner }: Own, is_guest: bool) -> Self {
        Self(Rc::new(Running {
            id,
            slots,
            background,
            panels,
            view: Cell::new(view),
            ahead: Cell::new(0.),
            is_told: Cell::new(false),
            is_changed: Cell::new(false),
            is_secret: Cell::new(false),
            forbids: Cell::new(false),
            system: Cell::new(System { is_dark: view.is_dark, ..System::default() }),
            motion_sources: RefCell::default(),
            beeps: RefCell::default(),
            orders: Cell::new(0),
            timers: RefCell::default(),
            calls: RefCell::default(),
            answers: RefCell::default(),
            program: RefCell::new(program),
            hands: input::Hands::new(!is_inner),
            look: RefCell::default(),
            inner: RefCell::default(),
            gathered: Cell::default(),
            has_views: Cell::default(),
            holds_secrets: Cell::default(),
            host: guest::Host::default(),
            stirs: Cell::default(),
            is_shielded: Cell::new(is_guest),
            planes: RefCell::default(),
            holder: RefCell::new(Holder::new(id)),
            described: RefCell::default(),
            menu,
            popup: RefCell::default(),
            is_inner,
            is_guest,
            number: access::number(is_inner),
        }))
    }

    pub fn embed(&self, slot: &str, document: Within<'_>, program: impl Program + 'static) -> Result<Self, String> {
        let Within { bytes, trust, state, functions, environment, passes_through } = document;
        let view = self.0.view.get();
        let sounds = (!view.is_capturing).then_some(None);
        let own = Own { background: None, panels: self.0.panels, menu: None, program: Box::new(program), is_inner: true };
        let page = Self::begin(Opening { bytes, trust, state, functions, environment, view, sounds, fonts: &[] }, own)?;
        let replaced = self.0.inner.borrow().iter().find(|held| held.slot == slot).map(|held| held.page.clone());
        if let Some(replaced) = replaced {
            replaced.leave_the_window();
        }
        let mut inner = self.0.inner.borrow_mut();
        inner.retain(|held| held.slot != slot);
        inner.push(Embedded { slot: slot.to_owned(), passes_through, asks: false, closes_with_slot: false, is_read_by_host: false, page: page.clone() });
        window::loom_host_redraw();
        Ok(page)
    }

    fn held(&self, handle: u64) -> Option<Self> {
        if handle == self.0.id {
            return Some(self.clone());
        }
        self.0.inner.borrow().iter().find(|held| held.page.0.id == handle).map(|held| held.page.clone())
    }

    fn held_in(&self, slot: &str) -> Option<Held> {
        let inner = self.0.inner.borrow();
        inner.iter().find(|held| held.slot == slot).map(|held| Held { page: held.page.0.id, passes_through: held.passes_through, asks: held.asks })
    }

    fn is_read_by_host(&self, slot: &str) -> bool {
        self.0.inner.borrow().iter().any(|held| held.slot == slot && held.is_read_by_host)
    }

    fn held_at(&self, slot: &str, at: Point) -> Option<Held> {
        let held = self.held_in(slot)?;
        let passes_through = held.passes_through && !self.held(held.page)?.takes_within(at);
        Some(Held { passes_through, ..held })
    }

    fn ask_views(&self, at: Point, event: Asks) {
        if self.0.inner.borrow().is_empty() {
            return;
        }
        let heard = self.0.holder.borrow().heard();
        let heard = loom_bridge::ask_hits(self.0.id, at, heard, |slot, at| {
            let held = self.held_in(slot)?;
            if held.passes_through && let Some(page) = self.held(held.page) {
                page.ask_views(at, event);
            }
            match event {
                Asks::Pointer => self.held_at(slot, at),
                Asks::Wheel => Some(held),
                Asks::Drag => Some(Held { passes_through: false, ..held }),
            }
        }, |held| event == Asks::Pointer || event == Asks::Wheel && !held.passes_through);
        self.0.holder.borrow_mut().hear(heard);
    }

    fn forget_heard(&self) {
        if !self.0.is_inner {
            self.tree().iter().for_each(|page| page.0.holder.borrow_mut().hear(Vec::new()));
        }
    }

    fn rests_at(&self, step: &Step) -> bool {
        let at = step.at.map(|at| [at.x, at.y]);
        self.held(step.page).is_some_and(|page| page.0.hands.pointer.get() == at)
    }

    fn takes_within(&self, at: Point) -> bool {
        !self.0.inner.borrow().is_empty() && self.0.holder.borrow().takes(at, |slot, at| self.held_at(slot, at))
    }

    fn tree(&self) -> Vec<Self> {
        let mut pages = vec![self.clone()];
        for held in self.0.inner.borrow().iter() {
            pages.extend(held.page.tree());
        }
        pages
    }

    fn pointed(&self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self.clone()), |page| page.0.holder.borrow().under().and_then(|handle| page.held(handle)))
    }

    fn cursor_kind(&self) -> u32 {
        if let Some(menu) = self.menu_under() {
            return menu.0.hands.cursor().unwrap_or(0);
        }
        if self.has_popup() {
            return 0;
        }
        let left = self.0.host.cursor.get().filter(|_| self.0.hands.pointer.get().is_none());
        self.pointed().skip(1).filter_map(|page| page.0.hands.cursor()).last().or(left).or(self.0.hands.cursor()).unwrap_or(0)
    }

    fn is_alone(&self) -> bool {
        self.0.inner.borrow().is_empty() && self.0.holder.borrow().has_own_keys()
    }

    fn typist(&self) -> Option<Self> {
        if self.is_alone() {
            return Some(self.clone());
        }
        let next = self.0.holder.borrow_mut().keys(|slot| self.held_in(slot))?;
        if next == self.0.id { Some(self.clone()) } else { self.held(next)?.typist() }
    }

    fn place_inner(&self) {
        for Embedded { page, .. } in self.0.inner.borrow().iter() {
            let stand = self.0.holder.borrow().stand(page.0.id, |slot| self.held_in(slot));
            page.0.hands.stand.set(stand.map(|stand| stand.within(self.0.hands.stand.get())));
            page.place_inner();
        }
    }

    fn render_inner(&self) -> Vec<(String, Self)> {
        if self.0.inner.borrow().is_empty() {
            return Vec::new();
        }
        let view = self.0.view.get();
        let mut shown = Vec::new();
        let slots = loom_bridge::inner_slots(self.0.id);
        for slot in &slots {
            let Some(page) = self.held_in(&slot.name).and_then(|held| self.held(held.page)) else { continue };
            let forbids_selection = view.forbids_selection || page.0.forbids.get();
            page.0.view.set(View { size: slot.size, now: page.0.view.get().now, forbids_selection, ..view });
            if page.0.is_guest {
                page.look_as_told();
            }
            page.run_timers(view.now);
            page.move_clock(view.now);
            page.render();
            page.gather();
            shown.extend(page.render_inner());
            let name = if self.0.is_inner { format!("\u{1f}{}:{}", self.0.id, slot.name) } else { slot.name.clone() };
            shown.push((name, page));
        }
        let settles = self.0.holder.borrow().settles();
        if let Some(at) = settles {
            self.ask_views(at, Asks::Pointer);
        }
        let under = self.0.holder.borrow().under();
        let mut steps = self.0.holder.borrow_mut().settle(|slot, at| self.held_at(slot, at));
        let stays = under == self.0.holder.borrow().under();
        let is_covered = self.has_popup() || self.shows_menu();
        steps.retain(|step| step.pointer != Pointer::Move { held: false } || !is_covered && !(stays && self.rests_at(step)));
        self.give_steps(steps, 0, 0);
        let mut told = Vec::new();
        self.leave_lost_drag(&mut told);
        told.iter().for_each(Self::changed);
        self.close_left(&slots);
        self.end_unseen_scrolls(&shown);
        shown
    }

    fn end_unseen_scrolls(&self, shown: &[(String, Self)]) {
        let is_unseen = |held: &&Embedded| !shown.iter().any(|(_, page)| page.0.id == held.page.0.id);
        let unseen: Vec<_> = self.0.inner.borrow().iter().filter(is_unseen).flat_map(|held| held.page.tree()).collect();
        unseen.iter().for_each(Self::end_sweep);
    }

    fn close_left(&self, slots: &[Slot]) {
        let has_left = |held: &mut Embedded| {
            if let Some(slot) = slots.iter().find(|slot| slot.name == held.slot) {
                held.closes_with_slot = !slot.is_in_list;
                return false;
            }
            held.closes_with_slot && !loom_bridge::holds_slot(self.0.id, &held.slot)
        };
        let left: Vec<_> = self.0.inner.borrow_mut().extract_if(.., has_left).collect();
        left.iter().for_each(|held| held.page.leave_the_window());
    }

    fn command(&self, command: &[Input<'_>]) -> bool {
        let is_done = loom_bridge::command_page(self.0.id, command).is_some();
        self.collect();
        is_done
    }

    fn ask(&self, question: &[Input<'_>]) -> Option<Vec<u8>> {
        loom_bridge::ask_page(self.0.id, question)
    }

    fn collect(&self) {
        self.0.calls.borrow_mut().extend(loom_bridge::page_calls(self.0.id));
    }

    fn send(&self, event: &[Input<'_>]) -> bool {
        self.command(&[Input::Text("send"), Input::Double(self.0.view.get().now), Input::List(event), Input::Bool(false)])
    }

    fn tick(&self) {
        self.send(&[Input::Int(commands::TICK), Input::Int(0)]);
    }

    fn change(&self, event: &[Input<'_>]) -> bool {
        let is_done = self.send(event);
        self.changed();
        is_done
    }

    fn changed(&self) {
        self.0.is_changed.set(true);
        window::loom_host_redraw();
        window::loom_host_signal();
        self.tell();
    }

    fn note(&self, note: Note<'_>) {
        if let Ok(mut program) = self.0.program.try_borrow_mut() {
            program.note(note);
        }
    }

    fn tell(&self) {
        if self.0.is_told.replace(true) {
            return;
        }
        if self.0.is_guest {
            loom_bridge::tell_page_host(self.0.id);
        }
        for _ in 0..MOST_CALLS {
            let answer = self.0.answers.borrow_mut().pop_front();
            if let Some(answer) = answer {
                self.0.program.borrow_mut().menu(self, answer);
                continue;
            }
            let next = self.0.calls.borrow_mut().pop_front();
            let Some(call) = next else { break };
            let mut program = self.0.program.borrow_mut();
            call.with(|args| match call.kind {
                CallKind::Event if self.takes(&call.name, args) => (),
                CallKind::Event => program.event(self, &call.name, args),
                CallKind::Source { slot, generation } if call.name == "motion.reduced" && (self.0.is_guest || !self.0.view.get().is_capturing) => {
                    self.0.motion_sources.borrow_mut().insert(slot, generation);
                    self.answer(Call(call.kind), Ok(Input::Bool(self.0.system.get().reduces_motion)));
                }
                kind => program.call(self, Call(kind), &call.name, args),
            });
        }
        self.0.is_told.set(false);
    }

    fn takes(&self, event: &str, args: &[Input<'_>]) -> bool {
        if self.read(|page| page.session.trust()) != Some(Trust::App) {
            return false;
        }
        match event {
            "fullScreen" => {
                let wanted = full_screen(args);
                if let Some(wanted) = wanted
                    && !self.0.view.get().is_capturing
                {
                    super::place::loom_host_full_screen(wanted);
                }
                wanted.is_some()
            }
            "dragFiles" => {
                let files = dragged(args).filter_map(field::sanitized_c_box);
                files.fold(false, |is_dragged, file| super::drag_out::loom_host_drag_file(file.as_ref()) || is_dragged)
            }
            _ => false,
        }
    }

    pub fn answer(&self, call: Call, value: Result<Input<'_>, Input<'_>>) -> bool {
        match (call.0, value) {
            (CallKind::Source { slot, generation }, Ok(value)) => {
                self.change(&[Input::Int(commands::SOURCE), Input::Int(slot.into()), Input::Int(generation as i64), value])
            }
            (CallKind::Async { request, branch }, value) => {
                let is_success = value.is_ok();
                let value = value.unwrap_or_else(|reason| reason);
                self.change(&[Input::Int(commands::ANSWER), Input::Int(request as i64), Input::Int(branch.into()), Input::Bool(is_success), value])
            }
            _ => false,
        }
    }

    pub fn set(&self, slot: &str, value: Input<'_>) -> bool {
        let Some(at) = self.0.slots.iter().position(|name| name == slot) else { return false };
        self.change(&[Input::Int(commands::SET), Input::Int(at as i64), value])
    }

    pub fn handle(&self, name: &str, args: &[Input<'_>]) -> bool {
        self.read(|page| page.session.has_handler(name)) == Some(true) && self.change(&[Input::Int(commands::HANDLE), Input::Text(name), Input::List(args)])
    }

    pub fn after(&self, seconds: f64, work: impl FnOnce(&Page) + 'static) {
        let order = self.0.orders.get();
        self.0.orders.set(order + 1);
        let at = self.0.view.get().now + if seconds > SHORTEST { seconds } else { SHORTEST };
        self.0.timers.borrow_mut().push(Timer { at, order, work: Box::new(work) });
        window::loom_host_wake(at - self.0.view.get().now);
        window::loom_host_signal();
    }

    #[cfg(feature = "capture")]
    pub fn input(&self, input: gpui::PlatformInput) {
        window::queue_input(input);
    }

    #[cfg(feature = "capture")]
    pub fn wait(&self, seconds: f64) {
        self.0.ahead.set(self.0.ahead.get() + seconds.max(0.));
        window::loom_host_redraw();
    }

    pub fn forbid_selection(&self, is_forbidden: bool) {
        self.0.forbids.set(is_forbidden);
        let view = self.0.view.get();
        self.0.view.set(View { forbids_selection: is_forbidden || self.0.is_inner && view.forbids_selection, ..view });
        if is_forbidden {
            self.0.hands.copied.take();
            loom_bridge::with_page(self.0.id, |page| page.close_edit_menu());
            if self.0.is_inner && let Some(host) = running() && host.0.hands.copied.borrow().as_ref().is_some_and(|copied| copied.0 == self.0.id) {
                host.0.hands.copied.take();
                loom_bridge::with_page(host.0.id, |page| page.close_edit_menu());
                host.changed();
            }
        }
        self.render();
        self.changed();
    }

    pub fn theme(&self) -> Option<Theme> {
        let is_dark = self.0.view.get().is_dark;
        self.read(|page| page.session.theme(is_dark))
    }

    pub fn read<T>(&self, work: impl FnOnce(Snapshot<'_, 'static>) -> T) -> Option<T> {
        loom_bridge::with_page_snapshot(self.0.id, work)
    }

    pub fn with<T>(&self, work: impl FnOnce(&mut loom_bridge::Page<'static>) -> T) -> Option<T> {
        loom_bridge::with_page(self.0.id, work)
    }

    pub fn focus_field(&self, id: &str, selects_all: bool) {
        self.type_row(&[Input::Int(typing::FOCUS), Input::Text(id), Input::Int(selects_all.into())]);
    }

    pub fn end_typing(&self) {
        self.type_row(&[Input::Int(typing::FOCUS), Input::Null]);
    }

    pub fn shake(&self, id: &str, is_whole: bool, is_silent: bool) {
        loom_bridge::with_page(self.0.id, |page| page.point_out(id, Sign::Shake { whole: is_whole, start: None }));
        if is_silent {
            self.0.beeps.borrow_mut().remove(id);
        } else {
            self.0.beeps.borrow_mut().insert(id.to_owned());
        }
        self.changed();
    }

    fn move_clock(&self, now: f64) {
        let view = self.0.view.get();
        self.0.view.set(View { now: now.max(view.now), ..view });
    }

    fn catch_up(&self) {
        if !self.0.view.get().is_capturing {
            self.move_clock(window::now());
        }
    }

    fn run_timers(&self, now: f64) {
        loop {
            let work = {
                let mut timers = self.0.timers.borrow_mut();
                let soonest = (0..timers.len()).min_by(|&a, &b| {
                    let [a, b] = [a, b].map(|at| &timers[at]);
                    a.at.total_cmp(&b.at).then(a.order.cmp(&b.order))
                });
                let Some(at) = soonest.filter(|&at| timers[at].at <= now) else { break };
                timers.swap_remove(at)
            };
            self.move_clock(work.at);
            (work.work)(self);
        }
    }

    fn keep_time(&self, now: f64, drawn: Option<&[(String, Self)]>) -> f64 {
        let is_drawn = |page: &Self| drawn.is_some_and(|drawn| {
            Rc::ptr_eq(&page.0, &self.0) || drawn.iter().any(|(_, shown)| Rc::ptr_eq(&page.0, &shown.0))
        });
        let mut soonest = f64::INFINITY;
        for page in self.tree() {
            if is_drawn(&page) || page.read(|page| page.session.keeps_timers()) != Some(true) {
                continue;
            }
            page.move_clock(now);
            if page.deadline() <= now {
                page.tick();
                page.tell();
            }
            soonest = soonest.min(page.deadline());
        }
        soonest
    }

    fn render(&self) {
        #[cfg(all(test, feature = "capture"))]
        RENDERS.with_borrow_mut(|renders| *renders.entry(self.0.id).or_insert(0) += 1);
        for _ in 0..ROUNDS {
            self.0.is_changed.set(false);
            let now = self.0.view.get().now;
            if self.deadline() <= now {
                self.tick();
            }
            self.0.view.get().with(|settings| self.command(&[Input::Text("render"), settings, Input::List(&[])]));
            self.tell();
            self.load_more();
            if !self.0.is_changed.get() {
                break;
            }
        }
    }

    fn deadline(&self) -> f64 {
        self.read(|page| page.session.next_deadline()).flatten().unwrap_or(f64::INFINITY)
    }

    fn tip_due(&self) -> f64 {
        self.with(|page| page.tooltip_due()).flatten().unwrap_or(f64::INFINITY)
    }

    fn load_more(&self) {
        let Some(wanted) = self.ask(&[Input::Text("loadMore")]) else { return };
        let mut wanted = input::Reader(&wanted);
        while let Some(id) = wanted.text() {
            self.change(&[Input::Int(commands::HANDLE), Input::Text("loadMore"), Input::List(&[Input::Text(&id)])]);
        }
    }

    fn background(&self) -> Option<[f64; 4]> {
        self.read(|page| {
            let theme = &page.layout.theme;
            let chosen = self.0.background.as_deref().or_else(|| page.session.meta_text("background"));
            let color = chosen.filter(|&name| name != "clear").and_then(|name| theme.resolve_color(name));
            let base = theme.token("background");
            let [red, green, blue, opacity] = color.unwrap_or(base);
            let opacity = (opacity * 255.).round() / 255.;
            let over = |part: f64, under: f64| under + (part - under) * opacity;
            [over(red, base[0]), over(green, base[1]), over(blue, base[2]), base[3]]
        })
    }

    fn holds_secret(&self) -> bool {
        private::holds(self.0.id) || self.with(|page| page.holds_secret_input()).unwrap_or(true)
    }

    fn frame(&self, size: [f32; 2], scale: f32, time: f64) {
        if self.0.is_guest {
            self.look_as_told();
            self.0.view.set(View { is_capturing: window::is_capturing(), ..self.0.view.get() });
        }
        let view = self.0.view.get();
        let is_active = view.is_capturing || window::loom_host_active();
        let is_key = window::is_key_window();
        let [reduces_transparency, blurs] = self.0.panels.drawn(self.0.system.get().reduces_transparency);
        let [width, height] = size.map(f64::from);
        self.0.view.set(View { size: [width, height], scale: scale.into(), is_active, is_key, reduces_transparency, blurs, is_spoken: view.is_spoken || super::access::loom_access_active(), ..view });
        self.resize_menu(size);
        if !is_key || view.size != [width, height] {
            self.close_menu();
        }
        if view.is_key && !is_key && self.shows_menu() {
            loom_bridge::with_page(self.0.id, |page| page.close_edit_menu());
        }
        let now = if view.is_capturing { 0. } else { time } + self.0.ahead.get();
        self.run_timers(now);
        self.move_clock(now);
        if !self.0.is_inner {
            self.hand_on_press();
        }
        self.run_menu();
        self.release_typing();
        self.step_look();
        self.render();
        self.gather();
        let inner = self.render_inner();
        if self.0.hands.is_uncovered.take() && !self.has_popup() {
            self.hover_again();
        }
        let typist = self.hand_keys().0;
        self.keep_look();
        let pointed = self.pointed().collect::<Vec<_>>();
        pointed.iter().for_each(Self::follow);
        if let Some(page) = typist.filter(|page| !pointed.iter().any(|followed| Rc::ptr_eq(&page.0, &followed.0))) {
            page.follow();
        }
        for (_, page) in inner.iter().filter(|(_, page)| !page.0.hands.types.get() && !pointed.iter().any(|followed| Rc::ptr_eq(&page.0, &followed.0))) {
            page.roll_frame();
        }
        self.drop_unseen_pinches(&inner);
        self.tree().iter().flat_map(|page| page.0.beeps.take()).for_each(|_| beep());
        pointed.iter().rev().for_each(Self::quiet_tooltip);
        self.check_spelling();
        if let Ok(mut program) = self.0.program.try_borrow_mut() {
            program.drawn(self);
        }
        let moves = inner.iter().map(|(_, page)| page).chain([self]).fold(false, |moves, page| page.keep_private_text() || moves);
        let is_secret = |page: &Self| {
            page.0.is_shielded.get() || page.holds_secret() || page.read(|page| page.display.drawing().is_none_or(|drawing| drawing.guarded)).unwrap_or(true)
        };
        self.0.is_secret.set(is_secret(self) || inner.iter().any(|(_, page)| is_secret(page)));
        window::loom_host_shield(self.0.is_secret.get());
        if (view.is_capturing || window::is_capturing()) && self.0.is_secret.get() {
            return;
        }
        let Some(background) = self.background() else { return };
        let background = loom_render::runtime::packed(background, 1.);
        let now = self.0.view.get().now;
        if super::drag_out::holds_text() && !self.tree().iter().any(|page| page.with(|page| page.offered_drag().is_some()) == Some(true)) {
            super::drag_out::loom_host_drag_text(c"".into());
        }
        window::loom_host_page_begin_at(now, false, false, 0, true, false);
        let menu = self.menu_under();
        let hands = &menu.as_ref().or(pointed.last()).unwrap_or(self).0.hands;
        let is_held = hands.is_pressed.get();
        if self.0.host.holds_cursor.replace(is_held) && !is_held {
            stage::loom_cursor(u32::MAX, true);
        }
        stage::loom_cursor(self.cursor_kind(), is_held);
        self.name_children(&inner);
        window::loom_host_page_place(
            self.0.id, size[0], size[1], scale, 0., 0., 1., 1., false, background, c"".into(), 0., 0., 0, 0, 0,
        );
        let within = inner.iter().flat_map(|(_, page)| {
            page.0.timers.borrow().iter().map(|timer| timer.at).chain([page.deadline(), page.hold(), page.tip_due()]).collect::<Vec<_>>()
        });
        let soonest = self.0.timers.borrow().iter().map(|timer| timer.at).chain(within).fold(self.deadline().min(self.hold()).min(self.tip_due()).min(self.show_popup()).min(self.describe()).min(self.show_notice()).min(self.0.host.waiting.due()), f64::min);
        let soonest = soonest.min(self.keep_time(now, Some(&inner)));
        if !view.is_capturing {
            window::loom_host_wake((soonest - now).max(0.));
        }
        if moves || self.is_stirred() || self.0.is_changed.get() || inner.iter().any(|(_, page)| page.0.is_changed.get()) {
            window::loom_host_redraw();
        }
    }
}

pub(super) fn keep_time_unseen() {
    let Some(page) = running().filter(|page| !page.0.view.get().is_capturing) else { return };
    let now = window::now();
    let next = page.keep_time(now, None);
    if next.is_finite() {
        window::loom_host_wake((next - now).max(UNSEEN_STEP));
    }
}

extern "C" fn frame(width: f32, height: f32, scale: f32, time: f64) {
    if let Some(page) = running() {
        page.frame([width, height], scale, time);
    }
}

extern "C" fn moved(place: Place) {
    if let Some(page) = running()
        && let Ok(mut program) = page.0.program.try_borrow_mut()
    {
        program.moved(&page, place);
    }
}

pub fn stand(place: Place) {
    super::place::loom_host_place_window(super::stay::MAIN, place);
}

pub fn keep_larger([least_width, least_height]: [f32; 2]) {
    super::wm::loom_host_limit_window(super::stay::MAIN, super::wm::LoomHostLimits { least_width, least_height, ..Default::default() });
}

fn show(page: &Page) {
    RUNNING.set(Some(page.clone()));
    page.tell();
    page.0.is_told.set(true);
    page.0.program.borrow_mut().opened(page);
    page.0.is_told.set(false);
    page.tell();
}

pub(super) fn hooks() -> window::Hooks {
    window::Hooks { frame, input: Some(input::hooks()) }
}

pub fn open(document: Document<'_>, title: &str, size: [f32; 2], place_file: Option<(PathBuf, bool)>, program: impl Program + 'static) -> Result<(), String> {
    let _shown = Shown;
    let page = Page::start(document, size, 1., false, Box::new(program))?;
    system::listen();
    page.follow_system(system::system());
    show(&page);
    super::place::loom_host_on_place(moved);
    if window::run(title.to_owned(), size, place_file, Some(hooks())) { Ok(()) } else { Err("the window did not open".into()) }
}

#[cfg(feature = "capture")]
pub fn picture(
    document: Document<'_>,
    size: [f32; 2],
    scale: f32,
    program: impl Program + 'static,
    mut step: impl FnMut(u32, &Page) -> bool,
) -> Result<image::RgbaImage, String> {
    let _shown = Shown;
    let page = Page::start(document, size, scale, true, Box::new(program))?;
    show(&page);
    let image = window::capture(size, scale, hooks(), |index| step(index, running().as_ref().unwrap_or(&page)));
    image.map_err(|error| format!("{error:#}"))?.ok_or("the picture is empty".into())
}

#[cfg(feature = "capture")]
pub(super) fn cover() -> gpui::Result<Option<[u8; 4]>> {
    let Some(page) = running() else { return Ok(None) };
    if !page.0.is_secret.get() && !page.tree().iter().any(Page::holds_secret) { return Ok(None); }
    let background = page.background().ok_or_else(|| std::io::Error::other("the page is closed"))?;
    let [red, green, blue, _] = background.map(|part| (part * 255.).round() as u8);
    Ok(Some([red, green, blue, 255]))
}
