use super::{Held, Holder, Inner, Keys, Offer, Press, inner_slots};
use loom_runtime::controls::Point;

impl Holder {
    pub fn pressed(&self) -> Option<u64> {
        match self.press {
            Some(Press::Inner(held)) => Some(held.page),
            _ => None,
        }
    }

    pub fn type_in(&mut self, page: u64, inner: impl Fn(&str) -> Option<Held>) {
        if let Some(slot) = inner_slots(self.page).into_iter().find(|slot| inner(&slot.name).is_some_and(|held| held.page == page)) {
            self.keys = Keys::Inner(Inner { page, media: slot.media });
        }
    }

    pub fn point_at(&self, at: Point, inner: impl Fn(&str, Point) -> Option<Held>) -> Option<Offer> {
        let held = self.choose(at, &inner)?;
        Some(Offer { page: held.page, at: self.local(held, at)? })
    }

    pub fn point_in(&self, page: u64, at: Point, inner: impl Fn(&str) -> Option<Held>) -> Option<Offer> {
        let slot = inner_slots(self.page).into_iter().find(|slot| inner(&slot.name).is_some_and(|held| held.page == page))?;
        self.offer(Inner { page, media: slot.media }, at, &inner)
    }
}
