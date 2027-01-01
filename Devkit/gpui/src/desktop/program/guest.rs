use super::{super::{access, door::lead_to_page, field, text::private, window}, Call, Embedded, Input, Own, input::Reader, Page, Program, RUNNING, View, hooks, panels, system::System};
use loom_render::word_dust::HostedWord;
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static INVITED: RefCell<HashMap<u32, Page>> = RefCell::default();
}

const DESCRIBE: u8 = 1;
const ACT: u8 = 2;
const NOTICE: u8 = 3;

const LIFTED: u8 = 0;
const VIEW: u8 = 1;
const SCROLL: u8 = 2;
const PRESENTED: u8 = 3;
const BLINK: u8 = 4;
const DUST: u8 = 5;

#[derive(Default)]
pub(super) struct Planes {
    taken: f64,
    list: Vec<(String, Plane)>,
}

enum Plane {
    Lifted(u64),
    Raised(u64, Option<i64>),
    Presented { page: u64, root: i64, origin: [f64; 2], is_foreground: bool },
    Blink { color: u32, first: f64, interval: f64 },
    Dust { size: [f64; 2], color: u32, time: f64, is_frozen: bool, words: Vec<HostedWord> },
}

impl Plane {
    fn read(answer: &mut Reader<'_>) -> Option<Self> {
        Some(match answer.byte()? {
            LIFTED => Self::Lifted(answer.whole()? as u64),
            VIEW => Self::Raised(answer.whole()? as u64, None),
            SCROLL => Self::Raised(answer.whole()? as u64, Some(answer.whole()?)),
            PRESENTED => Self::Presented { page: answer.whole()? as u64, root: answer.whole()?, origin: answer.pair()?, is_foreground: answer.flag()? },
            BLINK => {
                let color = answer.count()?;
                let [first, interval] = answer.pair()?;
                Self::Blink { color, first, interval }
            }
            DUST => {
                let (size, color, time) = (answer.pair()?, answer.count()?, answer.number()?);
                let is_frozen = answer.flag()?;
                let count = answer.count()?;
                let word = |answer: &mut Reader<'_>| {
                    let ([x, y], [width, height], births) = (answer.pair()?, answer.pair()?, answer.number()?);
                    let (stream, [from, until]) = (answer.whole()? as u64, answer.pair()?);
                    Some(HostedWord { rect: [x, y, width, height], births, stream, from, until })
                };
                let words = (0..count).map(|_| word(answer)).collect::<Option<_>>()?;
                Self::Dust { size, color, time, is_frozen, words }
            }
            _ => return None,
        })
    }
}

struct Guest;

impl Program for Guest {
    fn event(&mut self, _: &Page, _: &str, _: &[Input<'_>]) {}

    fn call(&mut self, _: &Page, _: Call, _: &str, _: &[Input<'_>]) {}
}

pub fn swap(kept: &mut Option<Page>) {
    let is_guest = RUNNING.with_borrow_mut(|page| {
        std::mem::swap(page, kept);
        page.as_ref().is_some_and(|page| page.0.is_guest)
    });
    if lead_to_page(is_guest) != is_guest && is_guest {
        window::answer_with(hooks());
    }
}

pub fn invite(window: u32, id: u64, size: [f32; 2]) -> bool {
    let Some(page) = Page::seat(id, size, false) else { return false };
    drop(INVITED.with_borrow_mut(|invited| invited.insert(window, page)));
    true
}

pub fn uninvite(window: u32) {
    drop(INVITED.with_borrow_mut(|invited| invited.remove(&window)));
}

pub fn enter(window: u32) {
    let mut page = INVITED.with_borrow_mut(|invited| invited.remove(&window));
    if page.is_some() {
        swap(&mut page);
    }
}

pub fn leave() {
    if RUNNING.with_borrow(|page| page.as_ref().is_some_and(|page| page.0.is_guest)) {
        swap(&mut None);
    }
}

impl Page {
    fn seat(id: u64, size: [f32; 2], is_inner: bool) -> Option<Self> {
        let slots = loom_bridge::seat_page(id)?;
        let panels = panels(None);
        let [reduces_transparency, blurs] = panels.drawn(false);
        let view = View {
            size: size.map(f64::from), scale: 1., now: 0., is_dark: false, is_right_to_left: false, is_fixture: false, is_capturing: false,
            is_active: true, is_key: true, reduces_transparency, blurs, is_spoken: false, reduces_motion: false,
        };
        let own = Own { background: None, panels, menu: None, program: Box::new(Guest), is_inner };
        let page = Self::new((id, slots), view, own, true);
        page.look_as_told();
        page.with(|page| page.set_keeps_tooltip(true));
        Some(page)
    }

    fn stirred(&self) -> u64 {
        const SPREAD: u64 = 0x100_0000_01b3;
        let own = self.with(|page| page.revision().ok()).flatten().unwrap_or_default();
        self.0.inner.borrow().iter().fold(own, |sum, held| sum.wrapping_mul(SPREAD).wrapping_add(held.page.stirred()))
    }

    pub(super) fn is_stirred(&self) -> bool {
        let holds = || self.0.has_views.get() || !self.0.inner.borrow().is_empty();
        self.0.is_guest && (loom_bridge::stirs(self.0.id) != self.0.stirs.get() || holds() && self.0.gathered.get() != Some(self.stirred()))
    }

    pub(super) fn gather(&self) {
        let stirs = loom_bridge::stirs(self.0.id);
        let was_stirred = self.0.stirs.replace(stirs) != stirs;
        if !self.0.is_guest || !was_stirred && self.0.gathered.get() == Some(self.stirred()) {
            return;
        }
        if was_stirred || self.0.has_views.get() || !self.0.inner.borrow().is_empty() || !loom_bridge::inner_slots(self.0.id).is_empty() {
            let drawn = self.revision();
            if let Some(answer) = loom_bridge::ask_children(self.0.id, Vec::new()) {
                self.take_children(Reader(&answer));
            }
            if self.revision() != drawn {
                self.render();
            }
        }
        self.0.gathered.set(Some(self.stirred()));
    }

    pub(super) fn describe_view(&self, slot: &str, [x, y, width, height]: [f64; 4], waits: bool) -> Vec<(u64, u32)> {
        if !self.0.is_guest || !self.0.has_views.get() {
            return Vec::new();
        }
        let first = access::told();
        let area = [x, y, width, height].map(f64::to_le_bytes).concat();
        loom_bridge::ask_children(self.0.id, [&[DESCRIBE, waits.into()], &*area, slot.as_bytes()].concat());
        if waits { Vec::new() } else { access::told_after(first) }
    }

    pub(super) fn act_on_view(&self, id: u64, part: u32, action: u32, value: f64, text: &str) {
        loom_bridge::ask_children(self.0.id, [&[ACT][..], &id.to_le_bytes(), &part.to_le_bytes(), &action.to_le_bytes(), &value.to_le_bytes(), text.as_bytes()].concat());
    }

    pub(super) fn notice(&self) -> String {
        let told = loom_bridge::ask_children(self.0.id, vec![NOTICE]).filter(|_| self.0.is_guest);
        told.and_then(|text| String::from_utf8(text).ok()).unwrap_or_default()
    }

    fn revision(&self) -> Option<u64> {
        self.read(|page| page.session.revision())
    }

    fn take_children(&self, mut answer: Reader<'_>) -> Option<()> {
        let count = answer.count()?;
        let children = (0..count).map(|_| Some((answer.text()?, answer.whole()? as u64, answer.flag()?))).collect::<Option<Vec<_>>>()?;
        let has_views = answer.flag()?;
        let count = answer.count()?;
        let list = (0..count).map(|_| Some((answer.text()?, Plane::read(&mut answer)?))).collect::<Option<Vec<_>>>()?;
        self.0.has_views.set(has_views);
        *self.0.planes.borrow_mut() = Planes { taken: self.0.view.get().now, list };
        self.seat_children(children);
        if !answer.0.is_empty() {
            loom_bridge::take_packet(self.0.id, answer.0);
        }
        Some(())
    }

    pub(super) fn name_children(&self, inner: &[(String, Self)]) {
        let planes = self.0.planes.borrow();
        let since = self.0.view.get().now - planes.taken;
        for (slot, plane) in &planes.list {
            let Some(name) = field::sanitized_c_box(slot) else { continue };
            match plane {
                &Plane::Blink { color, first, interval } => window::loom_host_page_blink(name.as_ref(), color, first, interval),
                Plane::Dust { size: [width, height], color, time, is_frozen, words } => {
                    let time = if *is_frozen { *time } else { time + since };
                    for &HostedWord { rect: [x, y, w, h], births, stream, from, until } in words {
                        window::loom_host_page_dust(name.as_ref(), *width, *height, *color, time, x, y, w, h, births, stream, from, until, *is_frozen);
                    }
                }
                _ => {}
            }
        }
        for (name, page) in inner {
            let Some(name) = field::sanitized_c_box(name) else { continue };
            window::loom_host_page_child(name.as_ref(), page.0.id, 0, false);
            if name.to_str().starts_with('\u{1f}') {
                continue;
            }
            for (slot, plane) in &planes.list {
                let part = match *plane {
                    Plane::Lifted(owner) if owner == page.0.id => 1,
                    Plane::Raised(owner, scroll) if owner == page.0.id => {
                        let question = [Input::Text("raisedPart"), scroll.map_or(Input::Null, Input::Int)];
                        page.ask(&question).and_then(|answer| answer.first().copied()).unwrap_or_default()
                    }
                    _ => 0,
                };
                if let Some(name) = field::sanitized_c_box(&format!("\u{1e}{}:{part}:{slot}", page.0.id)).filter(|_| part != 0) {
                    window::loom_host_page_child(name.as_ref(), 0, 0, false);
                }
            }
        }
        let mut presented: Vec<_> = planes.list.iter().filter(|(_, plane)| matches!(plane, Plane::Presented { .. })).collect();
        presented.sort_by(|(one, _), (other, _)| other.cmp(one));
        for (slot, plane) in presented {
            let &Plane::Presented { page, root, origin: [x, y], is_foreground } = plane else { continue };
            let frame = loom_bridge::ask_page(page, &[Input::Text("rect"), Input::Int(root)]);
            let at = frame.and_then(|frame| Reader(&frame).pair());
            if let (Some(name), Some([left, top])) = (field::sanitized_c_box(slot), at) {
                window::loom_host_page_presented_scene(name.as_ref(), page, root as u64, x, y, left, top, is_foreground);
            }
        }
    }

    fn seat_children(&self, children: Vec<(String, u64, bool)>) {
        let mut left = self.0.inner.take();
        let mut held = Vec::new();
        for (slot, id, passes_through) in children {
            let old = left.iter().position(|old| old.page.0.id == id).map(|at| left.swap_remove(at).page);
            let size = self.0.view.get().size.map(|side| side as f32);
            if let Some(page) = old.or_else(|| Self::seat(id, size, true)) {
                held.push(Embedded { slot, passes_through, closes_with_slot: false, page });
            }
        }
        self.0.inner.replace(held);
        left.iter().flat_map(|held| held.page.tree()).for_each(|page| page.silence());
    }

    pub(super) fn keep_private_text(&self) -> bool {
        if !self.0.is_guest {
            return false;
        }
        let is_leaving = private::holds(self.0.id) && self.ask(&[Input::Text("leaving")]).is_some_and(|answer| answer.first() == Some(&1));
        private::loom_text_private_end_frame(self.0.id, self.0.view.get().now, !self.0.is_inner, is_leaving)
    }

    pub(super) fn look_as_told(&self) {
        let told = loom_bridge::with_page_surface(self.0.id, |surface| {
            (surface.right_to_left, System { is_dark: surface.dark, reduces_motion: surface.reduces_motion, reduces_transparency: surface.reduces_transparency })
        });
        let Some((is_right_to_left, system)) = told else { return };
        self.0.system.set(system);
        self.0.view.set(View { is_dark: system.is_dark, is_right_to_left, reduces_motion: system.reduces_motion, ..self.0.view.get() });
    }
}
