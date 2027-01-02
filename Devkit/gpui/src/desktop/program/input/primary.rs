use super::{Page, Typing, field, window};
use std::rc::Rc;
use loom_bridge::{ElementKind, Input, Point, commands::typing, with_page};

const TAKES_TEXT: [ElementKind; 5] =
    [ElementKind::TextField, ElementKind::SearchField, ElementKind::TokenField, ElementKind::CodeField, ElementKind::KeyEntry];

impl Page {
    /// What is selected and may be offered to other programs: never the text of a private field.
    pub(super) fn selected_now(&self) -> Option<String> {
        self.selected_in_field().or_else(|| loom_bridge::selected_text(self.0.id)).filter(|text| !text.is_empty())
    }

    fn selected_in_field(&self) -> Option<String> {
        let hands = &self.0.hands;
        let editor = hands.editor().filter(|editor| editor.typing == Typing::Text)?;
        let is_private = with_page(self.0.id, |page| page.types_private() || page.focused_identity().is_none_or(|field| field.0 as i64 != editor.field || page.keeps_private(field.0)));
        if is_private != Some(false) {
            return None;
        }
        let [start, end] = hands.selected.get().map(|unit| unit as usize);
        let units = hands.shown.borrow().encode_utf16().skip(start).take(end.checked_sub(start)?).collect::<Vec<_>>();
        String::from_utf16(&units).ok().filter(|text| !text.is_empty())
    }

    pub(super) fn offer_selection(&self, before: Option<String>, is_made_again: bool) {
        let Some(text) = self.selected_now().filter(|text| is_made_again || before.as_ref() != Some(text)) else { return };
        if let Some(text) = field::sanitized_c_box(&text) {
            window::loom_host_select(text.as_ref());
        }
    }

    pub(super) fn paste_selection_within(&self, at: [f64; 2]) {
        let Some((page, spot)) = self.pasting_at(at) else { return };
        if !Rc::ptr_eq(&page.0, &self.0) {
            self.tree().iter().filter(|other| !page.tree().iter().any(|held| held.0.id == other.0.id)).for_each(Self::rest_own);
            if !self.0.is_inner && let Some(typist) = self.hand_keys().0 {
                typist.publish();
            }
        }
        page.paste_selection_at(spot);
    }

    fn pasting_at(&self, at: [f64; 2]) -> Option<(Self, [f64; 2])> {
        let Some((page, spot)) = self.inner_under(at) else { return self.pasted_field(at).map(|_| (self.clone(), at)) };
        let found = page.pasting_at(spot)?;
        self.0.holder.borrow_mut().type_in(page.0.id, |slot| self.held_in(slot));
        Some(found)
    }

    fn pasted_field(&self, at: [f64; 2]) -> Option<u64> {
        let [x, y] = at;
        let scale = self.0.view.get().scale;
        let field = with_page(self.0.id, |page| {
            let spot = Point { x, y };
            if page.declines_focus_at(spot).unwrap_or(true) || page.search_press(spot, scale).ok().flatten().is_some_and(|(_, clears)| clears) {
                return None;
            }
            TAKES_TEXT.iter().find_map(|&kind| page.field_at(kind as u8, spot).ok()?)
        });
        field.flatten()
    }

    pub(super) fn paste_selection_at(&self, at: [f64; 2]) {
        let Some(field) = self.pasted_field(at) else { return };
        self.edit(&[Input::Int(typing::UNMARK)]);
        self.focus(Input::Null, at, 0, false);
        if self.0.hands.editor().is_some_and(|editor| editor.field == field as i64) {
            window::loom_host_paste(true);
        }
    }
}
