use super::{super::{field, window}, Input, Page, input::{COMMAND, CONTROL, OPTION, PLATFORM, documented}, running};
use field::{Edit, REPEATED_TEXT};
use std::{cell::{Cell, RefCell}, rc::Rc};

const LIMIT: f64 = 2.;

pub(super) enum Typed {
    Key { name: &'static str, modifiers: u32 },
    Text { text: String, is_repeated: bool, physical: u32, session: u32 },
    Up { name: String, physical: u32 },
}

impl Drop for Typed {
    fn drop(&mut self) {
        if let Self::Text { text, .. } | Self::Up { name: text, .. } = self {
            wipe(text);
        }
    }
}

fn wipe(text: &mut String) -> Vec<u8> {
    let mut bytes = std::mem::take(text).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
    bytes
}

impl Typed {
    fn lets_go_of_its_field(mut self) -> Self {
        if let Self::Text { session, .. } = &mut self {
            *session = 0;
        }
        self
    }

    fn is_return(&self) -> bool {
        matches!(self, Self::Key { name: "enter", .. })
    }
}

#[derive(Default)]
pub(super) struct Waiting {
    typed: RefCell<Vec<(Typed, bool)>>,
    until: Cell<Option<f64>>,
    is_told: Cell<bool>,
}

impl Waiting {
    pub(super) fn follow(&self, waits: bool, has_opened: bool, now: f64) {
        if waits && !self.is_told.get() {
            self.until.set(Some(now + LIMIT));
        } else if !waits {
            self.end(has_opened);
        }
        self.is_told.set(waits);
    }

    fn end(&self, has_opened: bool) {
        if self.until.take().is_some() && !has_opened {
            self.typed.borrow_mut().retain(|(typed, _)| !typed.is_return());
        }
    }

    fn expire(&self, now: f64) {
        if self.until.get().is_some_and(|until| until <= now) {
            self.end(false);
        }
    }

    fn holds(&self) -> bool {
        self.until.get().is_some()
    }

    fn has_typed(&self) -> bool {
        !self.typed.borrow().is_empty()
    }

    pub(super) fn due(&self) -> f64 {
        self.until.get().unwrap_or(if self.has_typed() { f64::NEG_INFINITY } else { f64::INFINITY })
    }
}

impl Page {
    fn keeps(&self, typed: &Typed) -> bool {
        let waiting = &self.0.host.waiting;
        waiting.holds() && match typed {
            Typed::Key { name, modifiers } => *name == "enter" || modifiers & (CONTROL | OPTION | PLATFORM | COMMAND) == 0 && *name != "escape",
            Typed::Text { .. } => field::may_move_text() && self.host_moves_text(),
            Typed::Up { .. } => waiting.has_typed(),
        }
    }

    pub(super) fn hear(&self, typed: Typed) {
        self.learn();
        self.release_typing();
        if self.keeps(&typed) {
            self.0.host.waiting.typed.borrow_mut().push((typed.lets_go_of_its_field(), self.types_secret()));
        } else {
            self.deliver(&typed);
        }
    }

    pub(super) fn release_typing(&self) {
        let waiting = &self.0.host.waiting;
        waiting.expire(self.0.view.get().now);
        if waiting.holds() || !waiting.has_typed() {
            return;
        }
        for (typed, is_secret) in waiting.typed.take() {
            if running().is_none_or(|page| !Rc::ptr_eq(&page.0, &self.0)) {
                return;
            }
            if let Some(typist) = self.hand_keys().0 {
                typist.publish();
            }
            if is_secret && (!self.types_secret() || self.is_covered()) {
                continue;
            }
            self.hear(typed);
        }
        window::loom_host_redraw();
    }

    fn deliver(&self, typed: &Typed) {
        match typed {
            Typed::Key { name: "space", modifiers } if modifiers & (CONTROL | OPTION | PLATFORM | COMMAND) == 0 && field::active() => {
                self.deliver_text(" ", false, 0, 0);
            }
            Typed::Key { name, modifiers } => self.key(name, *modifiers),
            Typed::Text { text, is_repeated, physical, session } => self.deliver_text(text, *is_repeated, *physical, *session),
            Typed::Up { name, physical } => {
                let name = name.to_lowercase();
                self.host_hears_release(&name, *physical);
                for page in self.tree() {
                    page.release_key(Input::Text(documented(&name)));
                }
            }
        }
    }

    fn deliver_text(&self, text: &str, is_repeated: bool, physical: u32, session: u32) {
        self.type_text(Edit { kind: if is_repeated { REPEATED_TEXT } else { 0 }, range: None, text, selected: None, physical, session });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(waiting: &Waiting) -> Vec<&'static str> {
        waiting.typed.borrow().iter().map(|(typed, _)| if let Typed::Key { name, .. } = typed { *name } else { "" }).collect()
    }

    fn waits_at(now: f64) -> Waiting {
        let waiting = Waiting::default();
        waiting.follow(true, false, now);
        waiting.typed.replace(["left", "enter", "right"].map(|name| (Typed::Key { name, modifiers: 0 }, false)).into());
        waiting
    }

    #[test]
    fn a_wait_ends_by_the_clock_and_begins_again_only_when_it_is_told_anew() {
        let waiting = waits_at(10.);
        waiting.follow(true, false, 11.5);
        waiting.expire(11.9);
        assert!(waiting.holds() && waiting.due() == 12.);
        waiting.expire(12.);
        assert_eq!((waiting.holds(), names(&waiting)), (false, vec!["left", "right"]));
        assert_eq!(waiting.due(), f64::NEG_INFINITY);
        waiting.follow(true, false, 12.1);
        assert!(!waiting.holds());
        waiting.follow(false, false, 12.2);
        waiting.follow(true, false, 12.3);
        assert!(waiting.holds());
    }

    #[test]
    fn a_return_that_waited_is_kept_only_when_the_thing_opened() {
        for (has_opened, left) in [(true, vec!["left", "enter", "right"]), (false, vec!["left", "right"])] {
            let waiting = waits_at(1.);
            waiting.follow(false, has_opened, 1.1);
            assert_eq!((waiting.holds(), names(&waiting)), (false, left));
        }
    }

    #[test]
    fn a_text_that_is_let_go_is_overwritten() {
        let mut text = String::from("secret");
        assert_eq!(wipe(&mut text), [0; 6]);
        assert!(text.is_empty());
    }
}
