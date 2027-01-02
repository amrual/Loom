use super::{super::{stage::runtime_render, window}, Input, Page, input::Reader, running};
use loom_bridge::{Point, capture_hint, command_page, pointer_lock, tell_page_host};

const ACTIVATE: i64 = 3;
const ON_LOOK: i64 = 247;
const PRIMARY_DOWN: i64 = 0;
const BARRED: u32 = super::input::CONTROL | super::input::OPTION | super::input::PLATFORM;
const ANY_WINDOW: Input<'static> = Input::Int(0);
const NO_FEED: [Input<'static>; 4] = [Input::Bool(false), Input::Int(0), Input::Int(0), Input::Bool(false)];

#[derive(Clone, Copy)]
struct Look {
    id: i64,
    page: u64,
    target: loom_bridge::InstanceId,
    place: [f64; 2],
}

pub(super) struct Lock {
    look: Look,
    notice: String,
    began: f64,
}

impl Look {
    fn ask(&self, name: &str, rest: &[Input<'_>]) -> Option<Vec<u8>> {
        pointer_lock(&[&[Input::Text(name), Input::Int(self.id), ANY_WINDOW], rest].concat()).filter(|answer| answer[0] != 0)
    }

    fn report(&self, look: &mut Reader<'_>) {
        let (Some([dx, dy]), Some(is_locked)) = (look.pair(), look.flag()) else { return };
        let look = [Input::Double(dx), Input::Double(dy), Input::Bool(is_locked)];
        let event = [Input::Int(ACTIVATE), Input::Null, Input::Int(ON_LOOK), Input::List(&look), Input::Int(self.target.0 as i64)];
        command_page(self.page, &[Input::Text("send"), Input::Null, Input::List(&event), Input::Bool(false)]);
        tell_page_host(self.page);
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(answer) = self.look.ask("release", &[&[Input::Int(0)], &NO_FEED[..]].concat()) && answer[0] & 2 != 0 {
            self.look.report(&mut Reader(&answer[1..]));
        }
    }
}

impl Page {
    pub(super) fn starts_look(&self, at: [f64; 2], modifiers: u32) -> bool {
        if !self.0.is_guest {
            return false;
        }
        let Some(root) = running() else { return false };
        let view = self.0.view.get();
        let is_inside = (0..2).all(|side| (0. ..view.size[side]).contains(&at[side]));
        let has_modal = root.tree().iter().any(|page| page.has_popup() || page.shows_menu());
        if self.with(|page| page.has_look_handlers().ok()).flatten() != Some(true) {
            return false;
        }
        let notice = self.notice();
        let question = [
            Input::Text("canBegin"), Input::Bool(true), Input::Null, Input::Int(PRIMARY_DOWN), Input::Text(&notice), Input::Null,
            Input::Bool(modifiers & BARRED != 0), Input::Bool(true), Input::Bool(true), Input::Bool(window::loom_host_active()),
            Input::Bool(has_modal), Input::Bool(true), Input::Bool(true), Input::Bool(is_inside),
        ];
        if pointer_lock(&question).is_none_or(|answer| answer != [1]) {
            return false;
        }
        let [x, y] = at;
        let Some(target) = self.with(|page| page.look_target_at(Point { x, y }).ok()?).flatten() else { return false };
        if !root.draw_notice(&notice, 0.) {
            return false;
        }
        root.cancel_rolling();
        let begin = [
            Input::Text("begin"), Input::Int(self.0.id as i64), ANY_WINDOW, Input::Double(x), Input::Double(y), Input::Double(view.now),
            Input::Double(view.scale), Input::Bool(true), Input::Bool(false),
        ];
        let answer = pointer_lock(&begin).unwrap_or_default();
        let mut answer = Reader(&answer);
        let (Some(true), Some(id)) = (answer.flag(), answer.whole()) else { return false };
        let look = Look { id, page: self.0.id, target: target.target, place: at };
        root.0.look.replace(Some(Lock { look, notice, began: root.0.view.get().now }));
        look.report(&mut answer);
        self.changed();
        true
    }

    fn held_look(&self) -> Option<Look> {
        self.0.look.borrow().as_ref().map(|lock| lock.look)
    }

    pub(super) fn is_looking(&self) -> bool {
        self.0.look.borrow().is_some()
    }

    fn may_look(&self) -> bool {
        const AIMS: u8 = 2;
        let Some(Look { page: id, target, .. }) = self.held_look() else { return false };
        let pages = self.tree();
        let holds = |page: &Self| (page.0.id == self.0.id || page.0.hands.stand.get().is_some()) && page.with(|page| page.look_target_status(target).ok()).flatten() == Some(AIMS);
        pages.iter().any(|page| page.0.id == id && holds(page))
            && !pages.iter().any(|page| page.has_popup() || page.shows_menu() || page.0.hands.editor().is_some())
    }

    pub(super) fn end_look(&self) {
        let Some(lock) = self.0.look.take() else { return };
        let page = self.tree().into_iter().find(|page| page.0.id == lock.look.page);
        drop(lock);
        page.unwrap_or_else(|| self.clone()).changed();
    }

    fn draw_notice(&self, notice: &str, elapsed: f64) -> bool {
        let width = self.0.view.get().size[0];
        if !capture_hint::can_show(Some(notice), width) {
            return false;
        }
        let opacity = capture_hint::opacity(elapsed.max(1. / 60.));
        let colors = self.read(|page| {
            let theme = &page.layout.theme;
            [("background", opacity), ("text", 0.86 * opacity)].map(|(name, opacity)| loom_render::runtime::packed(theme.token(name), opacity))
        });
        colors.is_some_and(|colors| runtime_render::queue_notice(self.0.id, notice, width, colors))
    }

    pub(super) fn show_notice(&self) -> f64 {
        let now = self.0.view.get().now;
        let shown = self.0.look.borrow().as_ref().map(|lock| (now - lock.began).max(0.)).filter(|&elapsed| capture_hint::is_visible(elapsed));
        let Some(elapsed) = shown else { return f64::INFINITY };
        if self.0.look.borrow().as_ref().is_some_and(|lock| self.draw_notice(&lock.notice, elapsed)) {
            return now + capture_hint::next_frame_delay(elapsed);
        }
        self.end_look();
        f64::INFINITY
    }

    pub(super) fn keep_look(&self) {
        if self.is_looking() && !self.may_look() {
            self.end_look();
        }
    }

    pub(super) fn step_look(&self) {
        const LOOKS: u8 = 2;
        const ENDED: u8 = 4;
        self.keep_look();
        let Some(look) = self.held_look() else { return };
        let scale = Input::Double(self.0.view.get().scale);
        let answer = look.ask("frame", &[&[scale, Input::Bool(true)], &NO_FEED[..]].concat()).unwrap_or_else(|| vec![ENDED]);
        if answer[0] & LOOKS != 0 {
            look.report(&mut Reader(&answer[1..]));
            self.tree().iter().filter(|page| page.0.id == look.page).for_each(Self::changed);
        }
        if answer[0] & ENDED != 0 {
            self.end_look();
        }
    }

    pub(super) fn lead_pointer(&self, kind: u32, at: [f64; 2], button: u32) -> Option<[f64; 2]> {
        const LANDS: u8 = 2;
        const MOVED: u8 = 4;
        const RELEASED: u8 = 8;
        self.keep_look();
        let Some(look) = self.held_look().filter(|_| kind != 4) else { return Some(at) };
        if kind > 2 {
            return None;
        }
        let [x, y] = at.map(Input::Double);
        let phase = [Input::Int(kind.into()), Input::Bool(button == 1), Input::Bool(false), Input::Bool(true), x, y];
        let answer = look.ask("isLocked", &[]).and_then(|_| look.ask("route", &[&phase, &NO_FEED[..]].concat()));
        let Some(answer) = answer else {
            self.end_look();
            return Some(at);
        };
        let (flags, mut rest) = (answer[0], Reader(&answer[1..]));
        let lands = if flags & LANDS != 0 { rest.pair() } else { None };
        if flags & RELEASED != 0 {
            look.report(&mut rest);
            self.end_look();
        }
        if flags & MOVED != 0 {
            window::loom_host_redraw();
        }
        lands
    }

    pub(super) fn begun_look(&self, at: [f64; 2]) {
        let [x, y] = at.map(Input::Double);
        if let Some(look) = self.held_look() {
            pointer_lock(&[Input::Text("start"), Input::Int(look.id), x, y]);
            self.pointer(4, at, 0, 0, 0);
        }
    }

    pub(super) fn key_passes_look(&self, name: &str, modifiers: u32) -> bool {
        const FORWARDS: u8 = 2;
        const RELEASED: u8 = 4;
        self.keep_look();
        let Some(look) = self.held_look() else { return true };
        let answer = look.ask("takesKey", &[&[Input::Text(name), Input::Int(modifiers.into())], &NO_FEED[..]].concat());
        let Some(answer) = answer else { return true };
        if answer[0] & RELEASED != 0 {
            look.report(&mut Reader(&answer[1..]));
        }
        self.end_look();
        answer[0] & FORWARDS != 0
    }

    pub(super) fn looked_over(&self) -> Option<(Self, [f64; 2])> {
        self.keep_look();
        let Look { page: id, place, .. } = self.held_look()?;
        self.tree().into_iter().find(|page| page.0.id == id).map(|page| (page, place))
    }

    pub(super) fn has_wheel_handler(&self, [x, y]: [f64; 2]) -> bool {
        self.with(|page| page.wheel_handler(Point { x, y }, None).ok().flatten()).flatten().is_some()
    }
}
