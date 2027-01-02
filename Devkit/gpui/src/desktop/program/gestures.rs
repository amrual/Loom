use super::{super::{pinch, touch, window}, Asks, Input, Page, Point, input::{LINE, PHASE_CANCELLED, PHASE_CHANGED, PHASE_ENDED, PHASE_NONE, point, touched}};
use loom_bridge::{Roll, commands::control};

const PHASES: [i64; 4] = [1, PHASE_CHANGED, PHASE_ENDED, PHASE_CANCELLED];
const BEGAN: i64 = 1;
const FINGER_DOWN: u32 = 0;

fn spot([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

impl Page {
    pub(super) fn inner_under(&self, at: [f64; 2]) -> Option<(Self, [f64; 2])> {
        self.forget_heard();
        self.ask_views(spot(at), Asks::Pointer);
        let offer = self.0.holder.borrow().point_at(spot(at), |slot, at| self.held_at(slot, at))?;
        Some((self.held(offer.page)?, [offer.at.x, offer.at.y]))
    }

    fn pressed_inner(&self) -> Option<Self> {
        let pressed = self.0.holder.borrow().pressed()?;
        self.held(pressed)
    }

    fn holds_pinch(&self, is_rotation: bool) -> bool {
        match self.pressed_inner() {
            Some(page) => page.holds_pinch(is_rotation),
            None => self.with(|page| page.holds_pinch(is_rotation).ok()).flatten() == Some(true),
        }
    }

    fn pinch(&self, is_rotation: bool, phase: i64, at: [f64; 2], amount: f64) {
        if self.has_popup() {
            return;
        }
        let kind = usize::from(is_rotation);
        let mut pinched = self.0.hands.pinched.get();
        if phase == BEGAN {
            let taker = if self.holds_pinch(is_rotation) { self.pressed_inner() } else { self.inner_under(at).map(|(page, _)| page) };
            pinched[kind] = taker.map(|page| page.0.id);
        }
        let held = pinched[kind];
        if phase != BEGAN && phase != PHASE_CHANGED {
            pinched[kind] = None;
        }
        self.0.hands.pinched.set(pinched);
        let inner = held.and_then(|held| {
            let offer = self.0.holder.borrow().point_in(held, spot(at), |slot| self.held_in(slot))?;
            Some((self.held(held)?, [offer.at.x, offer.at.y]))
        });
        if let Some((page, at)) = inner {
            return page.pinch(is_rotation, phase, at, amount);
        }
        let [x, y] = point(at);
        self.touch(at, 0, &[Input::Int(control::PINCH), x, y, Input::Bool(is_rotation), Input::Int(phase), Input::Double(amount)]);
    }

    pub(super) fn drop_unseen_pinches(&self, shown: &[(String, Self)]) {
        for held in self.0.hands.pinched.get().into_iter().flatten() {
            if !shown.iter().any(|(_, page)| page.0.id == held) && let Some(page) = self.held(held) {
                page.cancel_pinches();
            }
        }
    }

    fn cancel_pinches(&self) {
        for page in self.tree() {
            page.touch([0.; 2], 0, &[Input::Int(control::CANCEL_PINCHES)]);
        }
    }

    pub(super) fn leave_the_window(&self) {
        self.cancel_pinches();
        for page in self.tree() {
            page.touch([0.; 2], 0, &[Input::Int(control::CANCEL_SCROLL)]);
            page.silence();
        }
        self.release_held();
    }

    fn scrolls_here(&self, at: [f64; 2]) -> u8 {
        let [x, y] = point(at);
        self.ask(&[Input::Text("scrollsAt"), x, y]).and_then(|found| found.first().copied()).unwrap_or_default()
    }

    pub(super) fn scrolls(&self, at: [f64; 2], in_scroll: bool) -> bool {
        let found = self.scrolls_here(at);
        if found & 12 != 0 {
            return found & 8 != 0;
        }
        let scrolls = in_scroll || found & 1 != 0;
        self.inner_under(at).map_or(scrolls, |(page, local)| page.scrolls(local, scrolls))
    }

    fn finger_target(&self, at: [f64; 2], in_scroll: bool) -> touch::LoomHostFingerTarget {
        if self.has_popup() || self.shows_menu() {
            return Default::default();
        }
        if let Some((page, local)) = self.inner_under(at) {
            return page.finger_target(local, in_scroll || self.scrolls_here(at) & 2 != 0);
        }
        touch::LoomHostFingerTarget { page: self.0.id, x: at[0], y: at[1], in_scroll }
    }

    fn stop_wheel(&self) {
        for page in self.tree() {
            if page.0.hands.turns.replace(false) {
                page.touch([0.; 2], 0, &[Input::Int(control::WHEEL_RULES), Input::Bool(false)]);
            }
        }
    }

    fn overhears(&self) -> bool {
        !self.0.is_inner && !self.0.inner.borrow().is_empty() && !self.has_popup() && !self.shows_menu()
    }

    fn overhear(&self, at: [f64; 2], is_over: bool, modifiers: u32, rows: &dyn Fn(&Self, [f64; 2]) -> Vec<Vec<Input<'static>>>) {
        let at = if is_over { at } else { at.map(|side| -1. - side.abs()) };
        if self.read(|page| page.session.has_handler("windowInput")) == Some(true) {
            let heard = [Input::Int(control::OVERHEARD), Input::Bool(true)];
            let rows = rows(self, at);
            let rows = rows.iter().map(|row| Input::List(row)).chain([Input::List(&heard)]).collect::<Vec<_>>();
            self.give(at, super::input::flags(modifiers), None, &rows);
        }
        let slots = loom_bridge::inner_slots(self.0.id);
        let under = is_over.then(|| self.inner_under(at)).flatten();
        for slot in slots {
            let Some(page) = self.held_in(&slot.name).and_then(|held| self.held(held.page)) else { continue };
            match under.as_ref().filter(|(under, _)| under.0.id == page.0.id) {
                Some((_, local)) => page.overhear(*local, true, modifiers, rows),
                None => page.overhear(at, false, modifiers, rows),
            }
        }
    }

    pub(super) fn overhear_pointer(&self, kind: u32, at: [f64; 2], button: u32, clicks: u32, modifiers: u32) {
        let code = match (kind, button) {
            (0, 0) => control::HOVER,
            (1, 0) => control::PRESS,
            (1, 1) => control::CONTEXT_MENU,
            _ => return,
        };
        if !self.overhears() {
            return;
        }
        self.overhear(at, true, modifiers, &|_, at| {
            let [x, y] = point(at);
            let mut row = vec![Input::Int(code), x, y];
            match code {
                control::HOVER => row.extend([Input::Null, Input::Bool(false)]),
                control::PRESS => row.push(Input::Int(clicks.into())),
                _ => (),
            }
            vec![row]
        });
    }

    pub(super) fn overhear_wheel(&self, roll: Roll, at: [f64; 2], by: [f64; 2], phases: [i64; 2], modifiers: u32) {
        if !self.overhears() {
            return;
        }
        let is_precise = roll != Roll::Notch;
        let [dx, dy] = point(by.map(|side| if is_precise { side } else { side / LINE }));
        self.overhear(at, true, modifiers, &|_, at| {
            let [x, y] = point(at);
            let [phase, momentum] = phases.map(Input::Int);
            vec![
                vec![Input::Int(control::HOST_RESTS), Input::Bool(window::ends_scroll_at_rest())],
                vec![Input::Int(control::WHEEL), x, y, dx, dy, phase, momentum, Input::Bool(is_precise), Input::Int(0), Input::Bool(true)],
            ]
        });
    }
}

pub(super) extern "C" fn pinched(is_rotation: bool, phase: u32, x: f32, y: f32, amount: f32) {
    if let Some(page) = touched() {
        let (at, amount) = ([x.into(), y.into()], amount.into());
        let looked = page.looked_over();
        if looked.is_none() && page.host_takes_pinch(is_rotation, phase, at, amount) {
            return;
        }
        let phase = PHASES.get(phase as usize).copied().unwrap_or(PHASE_NONE);
        let (page, at) = looked.unwrap_or((page, at));
        page.pinch(is_rotation, phase, at, amount);
    }
}

extern "C" fn finger(kind: u32, x: f32, y: f32) -> touch::LoomHostFingerTarget {
    touched().map_or_else(Default::default, |page| {
        if kind == FINGER_DOWN {
            page.stop_wheel();
        }
        page.finger_target([x.into(), y.into()], false)
    })
}

pub(super) fn listen() {
    pinch::loom_host_on_pinch(pinched);
    touch::loom_host_on_finger(finger);
}
