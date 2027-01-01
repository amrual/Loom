use super::{super::{door::lead_to_page, window}, Call, Embedded, Input, Own, input::Reader, Page, Program, RUNNING, View, hooks, panels, system::System};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static INVITED: RefCell<HashMap<u32, Page>> = RefCell::default();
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
        let own = self.with(|page| page.revision().ok()).flatten().unwrap_or_default();
        self.0.inner.borrow().iter().fold(own, |sum, held| sum.wrapping_add(held.page.stirred()))
    }

    pub(super) fn is_stirred(&self) -> bool {
        self.0.is_guest && !self.0.inner.borrow().is_empty() && self.0.gathered.get() != Some(self.stirred())
    }

    pub(super) fn gather(&self) {
        if !self.0.is_guest || self.0.gathered.get() == Some(self.stirred()) {
            return;
        }
        if !self.0.inner.borrow().is_empty() || !loom_bridge::inner_slots(self.0.id).is_empty() {
            let answer = loom_bridge::ask_children(self.0.id).unwrap_or_default();
            self.seat_children(Reader(&answer));
            self.render();
        }
        self.0.gathered.set(Some(self.stirred()));
    }

    fn seat_children(&self, mut children: Reader<'_>) {
        let mut left = self.0.inner.take();
        let mut held = Vec::new();
        while let (Some(slot), Some(id), Some(passes_through)) = (children.text(), children.whole(), children.flag()) {
            let id = id as u64;
            let old = left.iter().position(|old| old.page.0.id == id).map(|at| left.swap_remove(at).page);
            let size = self.0.view.get().size.map(|side| side as f32);
            if let Some(page) = old.or_else(|| Self::seat(id, size, true)) {
                held.push(Embedded { slot, passes_through, closes_with_slot: false, page });
            }
        }
        self.0.inner.replace(held);
        left.iter().flat_map(|held| held.page.tree()).for_each(|page| page.silence());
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
