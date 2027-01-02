use super::{super::window, Input, Page, running, input::{COMMAND, CONTROL, Reader, SHIFT, documented, point}};
use loom_bridge::{ElementKind, Point, Size, UnicodeMenuText, commands::{control, typing}, edit_menu::{EditChoice, EditCommand, EditMenus, EditOffer}, with_page};

const FIELDS: [ElementKind; 5] =
    [ElementKind::TextField, ElementKind::SearchField, ElementKind::TokenField, ElementKind::CodeField, ElementKind::TimePicker];

const MOVED: u32 = 0;
const PRESSED: u32 = 1;
const RELEASED: u32 = 2;

fn spot([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

impl Page {
    pub(super) fn shows_menu(&self) -> bool {
        self.menus(|menus| menus.open().is_some()) == Some(true)
    }

    fn menus<T>(&self, work: impl FnOnce(&mut EditMenus) -> T) -> Option<T> {
        with_page(self.0.id, |page| work(page.edit_menus()))
    }

    fn field_under(&self, at: [f64; 2]) -> Option<i64> {
        let found = with_page(self.0.id, |page| {
            let field = FIELDS.iter().find_map(|&kind| page.field_at(kind as u8, spot(at)).ok()?)?;
            let mut is_uncovered = false;
            let _ = page.visit_uncovered_hits(spot(at), |_| true, |hit, session, _| {
                is_uncovered |= session.instances().get(hit.instance as usize).is_some_and(|node| node.identity.0 == field);
                Some(())
            });
            let (_, menu) = page.menu_hits(spot(at), None).ok()?;
            let owner = menu.and_then(|hit| Some(page.snapshot().ok()?.session.instances().get(hit.instance as usize)?.identity.0));
            (is_uncovered && owner != Some(field)).then_some(field as i64)
        });
        found?
    }

    fn is_selected(&self, field: i64, at: [f64; 2]) -> bool {
        let [x, y] = point(at);
        let [start, end] = self.0.hands.selected.get();
        let is_edited = self.0.hands.editor().is_some_and(|editor| editor.field == field);
        let index = || Reader(&self.editor(&[x, y, Input::Null])?).count();
        let letters = || Reader(&self.editor(&[Input::Int(start.into()), Input::Int(end.into())])?).frame();
        let covers = || letters().is_some_and(|[left, top, width, height]| (left..left + width).contains(&at[0]) && (top..top + height).contains(&at[1]));
        is_edited && (index().is_some_and(|index| (start..end).contains(&index)) || start < end && covers())
    }

    pub(super) fn press_menu(&self, at: [f64; 2], modifiers: u32) -> bool {
        self.0.hands.pointer.set(Some(at));
        if let Some(field) = self.field_under(at) {
            if !self.is_selected(field, at) {
                self.focus(Input::Null, at, 0, false);
                if self.0.hands.editor().is_none_or(|editor| editor.field != field) {
                    self.type_row(&[Input::Int(typing::FOCUS), Input::Int(field), Input::Int(0)]);
                }
            }
            self.open_edits(at);
            return true;
        }
        let [x, y] = point(at);
        if self.touch(at, modifiers, &[Input::Int(control::DRAG_BEGIN), x, y, Input::Bool(true)]) {
            return true;
        }
        if let Some((is_link, copied)) = self.copy_menu(at) {
            let offer = with_page(self.0.id, |page| page.copy_offer(is_link));
            let is_offered = offer.is_some();
            if let Some(offer) = offer {
                self.show_menu(at, offer, Some(copied));
            }
            return is_offered;
        }
        let has_menu = with_page(self.0.id, |page| page.menu_hits(spot(at), None).ok()?.1).flatten().is_some();
        self.touch(at, modifiers, &[Input::Int(control::CONTEXT_MENU), x, y]) || has_menu
    }

    fn copy_menu(&self, at: [f64; 2]) -> Option<(bool, (Vec<u64>, String))> {
        let [x, y] = point(at);
        let answer = self.ask(&[Input::Text("textMenuAt"), x, y])?;
        let mut answer = Reader(&answer);
        let instance = answer.count()?;
        let (is_link, target) = (answer.flag()?, answer.text()?);
        for _ in 0..2 {
            for _ in 0..answer.count()? {
                answer.count()?;
            }
        }
        answer.flag()?;
        let copied = answer.text()?;
        let identity = with_page(self.0.id, |page| Some(page.snapshot().ok()?.session.instances().get(instance as usize)?.identity.0))??;
        let mut made_of = loom_bridge::selected_identities(self.0.id);
        made_of.push(identity);
        Some((is_link, (made_of, if is_link { target } else { copied })))
    }

    pub(super) fn open_menu_at_caret(&self) {
        let caret = self.0.hands.caret.get();
        if self.0.hands.editor().is_some() {
            return self.open_edits([caret[0], caret[1] + caret[3]]);
        }
        if let Some(at) = self.focused_middle() {
            let [x, y] = point(at);
            self.touch(at, 0, &[Input::Int(control::CONTEXT_MENU), x, y]);
        }
    }

    pub(super) fn focused_middle(&self) -> Option<[f64; 2]> {
        let middle = with_page(self.0.id, |page| {
            let focused = page.focused_identity()?;
            let instance = page.snapshot().ok()?.session.instances().iter().position(|instance| instance.identity == focused)?;
            let frame = page.visible_frame(instance as u32, None, Some(0.)).ok()??;
            let (drawn, whole) = (page.drawn_frame(instance as u32).ok()?, page.inspected_frame_in(instance as u32, None).ok()?);
            let middle = |start: f64, length: f64| start + length / 2.;
            Some([
                middle(frame.x, frame.width) + middle(drawn.x, drawn.width) - middle(whole.x, whole.width),
                middle(frame.y, frame.height) + middle(drawn.y, drawn.height) - middle(whole.y, whole.height),
            ])
        });
        middle.flatten()
    }

    fn open_edits(&self, at: [f64; 2]) {
        if let Some(offer) = with_page(self.0.id, |page| page.field_offer(None, None).ok()).flatten() {
            self.show_menu(at, offer, None);
        }
    }

    fn show_menu(&self, at: [f64; 2], offer: EditOffer, copied: Option<(Vec<u64>, String)>) {
        let Some((host, shown_at)) = self.menu_host(at) else { return };
        let is_of_field = copied.is_none();
        host.0.hands.copied.replace(copied.map(|(made_of, text)| (self.0.id, made_of, text)));
        if !window::open_edit_menu(host.0.id, spot(shown_at), offer) {
            return;
        }
        if self.0.is_inner && is_of_field && let Some((tokens, field)) = with_page(self.0.id, |page| (page.menu_tokens(), page.menu_field(None))) {
            host.menus(|menus| {
                menus.wear(tokens);
                menus.bind(Some(self.0.id), field);
            });
        }
        host.changed();
    }

    fn menu_host(&self, at: [f64; 2]) -> Option<(Self, [f64; 2])> {
        if !self.0.is_inner {
            return Some((self.clone(), at));
        }
        let host = running().filter(|host| host.tree().iter().any(|page| page.0.id == self.0.id))?;
        host.place_inner();
        let [x, y, ..] = self.0.hands.stand.get()?.out([at[0], at[1], 0., 0.]);
        Some((host, [x, y]))
    }

    pub(super) fn close_edits(&self) {
        with_page(self.0.id, |page| page.close_edit_menu());
        self.changed();
    }

    pub(super) fn point_at_menu(&self, kind: u32, at: [f64; 2]) {
        let choice = self.menus(|menus| match kind {
            MOVED => {
                menus.point_at(spot(at));
                None
            }
            PRESSED => {
                menus.point_at(spot(at));
                menus.press(spot(at));
                None
            }
            RELEASED => menus.release(spot(at)),
            _ => None,
        });
        self.changed();
        self.choose(choice.flatten());
    }

    pub(super) fn press_menu_key(&self, name: &str) {
        let choice = self.menus(|menus| menus.key(&UnicodeMenuText, documented(name)));
        self.changed();
        self.choose(choice.and_then(Result::ok).flatten());
    }

    pub(super) fn type_in_menu(&self, text: &str) {
        let now = self.0.view.get().now;
        self.menus(|menus| menus.type_text(&UnicodeMenuText, text, now));
        self.changed();
    }

    pub(super) fn resize_menu(&self, [width, height]: [f32; 2]) {
        self.menus(|menus| menus.resize(Size { width: width.into(), height: height.into() }));
    }

    pub(super) fn choose_row(&self, row: usize) {
        let choice = self.menus(|menus| menus.choose(row));
        self.changed();
        self.choose(choice.flatten());
    }

    fn choose(&self, choice: Option<EditChoice>) {
        const EDITS: u32 = CONTROL | COMMAND;
        let Some(EditChoice { command, .. }) = choice else { return };
        if matches!(command, EditCommand::Copy | EditCommand::CopyLink) && let Some((source, made_of, text)) = self.0.hands.copied.take() {
            if with_page(source, |page| made_of.iter().all(|&identity| !page.keeps_private(identity))) == Some(true) {
                self.copy(&text);
            }
            return;
        }
        match command {
            EditCommand::Undo => self.key("z", EDITS),
            EditCommand::Redo => self.key("z", EDITS | SHIFT),
            EditCommand::Cut => self.key("x", EDITS),
            EditCommand::Copy => self.key("c", EDITS),
            EditCommand::SelectAll => self.key("a", EDITS),
            EditCommand::Delete => self.key("delete", 0),
            EditCommand::Paste => window::loom_host_paste(false),
            _ => (),
        }
    }
}
