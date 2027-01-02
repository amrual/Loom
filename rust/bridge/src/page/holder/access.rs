use super::{Held, Holder, Inner, Keys, Stand, inner_slots};
use crate::page::program::SpokenItem;
use loom_runtime::{access::{Allowed, Told, ToldRole}, model::Frame};

impl Holder {
    pub fn give_keys(&mut self, page: u64, inner: impl Fn(&str) -> Option<Held>) -> bool {
        if page == self.page {
            self.keys = Keys::Own;
            return true;
        }
        let slot = inner_slots(self.page).into_iter().find(|slot| inner(&slot.name).is_some_and(|held| held.page == page));
        if let Some(slot) = slot {
            self.keys = Keys::Inner(Inner { page, media: slot.media });
            return true;
        }
        false
    }
}

impl Stand {
    fn placed(&self, frame: Frame) -> Frame {
        let [x, y, width, height] = self.out([frame.x, frame.y, frame.width, frame.height]);
        if width > 0. && height > 0. { Frame { x, y, width, height } } else { Frame::default() }
    }
}

fn wait(told: &mut Told, loading: &str) {
    let takes_text = matches!(told.role, ToldRole::Field | ToldRole::Area | ToldRole::Search | ToldRole::Secret);
    let is_interactive = [Allowed::PRESS, Allowed::ADJUST, Allowed::FOCUS, Allowed::EDIT].iter().any(|&action| told.allowed.has(action));
    let tells = told.range.is_none() || told.part == 0 && !told.value.is_empty();
    if told.is_enabled && told.on.is_none() && tells && !takes_text && is_interactive {
        told.value = if told.value.is_empty() { loading.to_owned() } else { format!("{}, {loading}", told.value) };
    }
    told.is_enabled = false;
    told.allowed = Allowed::default();
    told.actions.clear();
}

pub fn place_spoken(items: &mut [SpokenItem], stand: Stand, waits: Option<&str>) {
    for item in items {
        item.told.frame = stand.placed(item.told.frame);
        item.told.allowed = Allowed(item.told.allowed.0 & !Allowed::MENU.0);
        if let Some(loading) = waits {
            wait(&mut item.told, loading);
            item.text = None;
        }
        for line in item.text.iter_mut().flat_map(|text| &mut text.lines) {
            let Some(spoken) = line else { continue };
            let whole = stand.place.bounds(spoken.frame);
            let shown = stand.placed(spoken.frame);
            if shown == Frame::default() {
                *line = None;
                continue;
            }
            let stretch = if spoken.frame.width > 0. { whole.width / spoken.frame.width } else { 1. };
            for character in &mut spoken.characters {
                character.x = whole.x + character.x * stretch - shown.x;
                character.width *= stretch;
            }
            spoken.frame = shown;
        }
    }
}
