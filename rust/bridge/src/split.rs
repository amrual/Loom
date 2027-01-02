use crate::{LoomBridgeAnswer, find, keep, scroll::ControlRect};
use loom_motion::{
    Insets, Point, Rect, Size,
    split::{
        Accessory, Act, Ask, ColumnMinimums, Docked, Drag, Drawing, Host, Mode, Proportion,
        Request, Split, Tokens, TrailingHost,
    },
};
use loom_runtime::{
    document::Document,
    model::SlotId,
    session::{Event, Input},
};
use std::{
    sync::{LazyLock, Mutex},
    time::Instant,
};

#[repr(C)]
pub struct LoomSplitHost {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) now: f64,
    pub(crate) list_minimum: f64,
    pub(crate) content_minimum: f64,
    pub(crate) folds: bool,
    pub(crate) changes: bool,
    pub(crate) hides_list: bool,
    pub(crate) list_trails: bool,
    pub(crate) right_to_left: bool,
    pub(crate) resizes: bool,
    pub(crate) reduces_motion: bool,
    pub(crate) has_window: bool,
    pub(crate) is_shown: bool,
    pub(crate) awaits_layout: bool,
    pub(crate) has_owner: bool,
    pub(crate) dock_insets: LoomSplitInsets,
}

impl From<LoomSplitHost> for Host {
    fn from(host: LoomSplitHost) -> Self {
        let (list, content) = (host.list_minimum, host.content_minimum);
        Self {
            column_minimums: (list.is_finite() && content.is_finite() && list > 0. && content > 0.)
                .then_some(ColumnMinimums { list, content }),
            size: Size { width: host.width, height: host.height },
            now: host.now,
            folds: host.folds,
            changes: host.changes,
            hides_list: host.hides_list,
            list_trails: host.list_trails,
            right_to_left: host.right_to_left,
            resizes: host.resizes,
            reduces_motion: host.reduces_motion,
            has_window: host.has_window,
            is_shown: host.is_shown,
            awaits_layout: host.awaits_layout,
            has_owner: host.has_owner,
            dock_insets: host.dock_insets.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomSplitInsets {
    pub(crate) top: f64,
    pub(crate) leading: f64,
    pub(crate) bottom: f64,
    pub(crate) trailing: f64,
    pub(crate) is_live: bool,
}

impl From<LoomSplitInsets> for Insets {
    fn from(insets: LoomSplitInsets) -> Self {
        let LoomSplitInsets { top, leading, bottom, trailing, .. } = insets;
        Self { top, leading, bottom, trailing }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LoomSplitRequest {
    width: f64,
    content_minimum: f64,
    animated: bool,
    floats: bool,
    is_pop: bool,
}

impl LoomSplitRequest {
    fn of(self, pane: u64) -> Request {
        Request {
            pane: (pane != 0).then_some(pane),
            width: self.width,
            content_minimum: self.content_minimum,
            animated: self.animated,
            floats: self.floats,
            is_pop: self.is_pop,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LoomSplitDocked {
    is_covered: bool,
    has_current: bool,
    sees_current: bool,
}

impl From<LoomSplitDocked> for Docked {
    fn from(docked: LoomSplitDocked) -> Self {
        let LoomSplitDocked { is_covered, has_current, sees_current } = docked;
        Self { is_covered, has_current, sees_current }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LoomSplitAsk {
    pub(crate) frame: ControlRect,
    pub(crate) insets: LoomSplitInsets,
    pub(crate) request: LoomSplitRequest,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) collapsed_width: f64,
    pub(crate) mode: i64,
    pub(crate) index: usize,
    pub(crate) pane: u64,
    pub(crate) docked: LoomSplitDocked,
    pub(crate) kind: u32,
    pub(crate) phase: u8,
    pub(crate) animated: bool,
    pub(crate) is_on: bool,
    pub(crate) sizes: bool,
    pub(crate) is_accessory: bool,
    pub(crate) trails: bool,
}

impl From<LoomSplitAsk> for Ask {
    fn from(ask: LoomSplitAsk) -> Self {
        let LoomSplitAsk { frame, pane, .. } = ask;
        let proportion = Proportion { min: ask.min, max: ask.max };
        match ask.kind {
            1 => Self::Insert {
                pane,
                index: ask.index,
                proportion,
                frame: Rect::new(frame.x, frame.y, frame.width, frame.height),
            },
            2 => Self::Remove(pane),
            3 => Self::Pane {
                pane,
                proportion: ask.sizes.then_some(proportion),
                accessory: ask.is_accessory.then_some(Accessory {
                    pane,
                    trails: ask.trails,
                    collapsed_width: ask.collapsed_width,
                }),
            },
            4 => Self::Mode(mode(ask.mode)),
            5 => Self::Range(mode(ask.mode), proportion),
            6 => Self::Fold,
            7 => Self::Slide { animated: ask.animated, folds: ask.is_on },
            8 => Self::BeginSlide,
            9 => Self::Layout(ask.phase),
            10 => Self::Dock(TrailingHost {
                size: Size { width: frame.width, height: frame.height },
                top: frame.y,
                insets: ask.insets.into(),
                is_split: ask.is_on,
            }),
            11 => Self::Step,
            12 => {
                let grab = Point { x: frame.x, y: frame.y };
                let moved = Point { x: frame.width, y: frame.height };
                Self::Drag(Drag { begins: ask.animated, grab, moved }, ask.is_on)
            }
            13 => Self::Release,
            14 => Self::Request(ask.request.of(pane), ask.docked.into()),
            15 => Self::Resume(ask.docked.into()),
            _ => Self::Look,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomSplitAct {
    pub(crate) frame: ControlRect,
    pub(crate) leading: f64,
    pub(crate) trailing: f64,
    pub(crate) pane: u64,
    pub(crate) kind: u32,
    pub(crate) phase: u8,
    pub(crate) animated: bool,
    pub(crate) is_on: bool,
    pub(crate) leaves: bool,
    pub(crate) silent: bool,
    pub(crate) is_current: bool,
    pub(crate) empties: bool,
    pub(crate) docks: bool,
}

impl From<Act> for LoomSplitAct {
    fn from(act: Act) -> Self {
        let make = |kind| Self { kind, ..Self::default() };
        let pane = |kind, pane, animated| Self { kind, pane, animated, ..Self::default() };
        let place = |kind, pane, frame| Self { kind, pane, frame: rect(frame), ..Self::default() };
        match act {
            Act::Notice(phase) => Self { phase, ..make(1) },
            Act::Layout => make(2),
            Act::Forget(id) => pane(3, id, false),
            Act::BeginResize => make(4),
            Act::EndResize => make(5),
            Act::Own(id) => pane(6, id, false),
            Act::WillAppear(id, animated) => pane(7, id, animated),
            Act::DidAppear(id, animated) => pane(8, id, animated),
            Act::WillDisappear(id, animated) => pane(9, id, animated),
            Act::DidDisappear(id, animated) => pane(10, id, animated),
            Act::Remove(removal) => Self {
                leaves: removal.leaves,
                silent: removal.is_silent,
                is_current: removal.is_current,
                empties: removal.empties,
                ..pane(11, removal.pane, removal.animated)
            },
            Act::Raise(id) => pane(12, id, false),
            Act::Resume(id) => pane(13, id.unwrap_or(0), false),
            Act::Shift(id, frame) => place(14, id, frame),
            Act::Host { reserved, docks } => {
                Self { leading: reserved.unwrap_or(0.), is_on: reserved.is_some(), docks, ..make(15) }
            }
            Act::Slot { pane: id, leading, trailing, keeps_size } => {
                Self { leading, trailing, is_on: keeps_size, ..pane(16, id, false) }
            }
            Act::Overlay(id, is_on) => Self { is_on, ..pane(17, id, false) },
            Act::Dock(id) => pane(18, id, false),
            Act::Draw => make(19),
            Act::Hold(frame) => place(20, 0, frame),
            Act::Mount(id, frame) => place(21, id, frame),
            Act::Cursor => make(22),
            Act::Resize(leading) => Self { leading, ..make(23) },
            Act::Fold(is_on) => Self { is_on, ..make(24) },
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct LoomSplitPlan {
    pub(crate) handle: ControlRect,
    pub(crate) slot: ControlRect,
    pub(crate) backdrop: ControlRect,
    pub(crate) state: LoomBridgeAnswer,
    pub(crate) acts: LoomBridgeAnswer,
    pub(crate) available: f64,
    pub(crate) current: u64,
    pub(crate) docked: u64,
    pub(crate) mode: i64,
    pub(crate) is_automatic: bool,
    pub(crate) is_folding: bool,
    pub(crate) is_animating: bool,
    pub(crate) runs: bool,
    pub(crate) has_handle: bool,
    pub(crate) has_slot: bool,
    pub(crate) has_backdrop: bool,
    pub(crate) has_accessory: bool,
    pub(crate) cursor_both: bool,
    pub(crate) cursor_left: bool,
}

const MODES: [Mode; 5] = [Mode::None, Mode::Single, Mode::Dual, Mode::Triple, Mode::Minimized];

fn mode(number: i64) -> Mode {
    number.checked_add(1).and_then(|index| MODES.get(usize::try_from(index).ok()?)).copied().unwrap_or_default()
}

fn rect(frame: Rect) -> ControlRect {
    ControlRect { x: frame.origin.x, y: frame.origin.y, width: frame.size.width, height: frame.size.height }
}

#[derive(Default)]
struct Held {
    split: Split,
    page: u64,
    is_timed: bool,
    frame: Option<f64>,
}

fn hold<R: Default>(id: u64, work: impl FnOnce(&mut Held) -> R) -> R {
    let held = find::<Mutex<Held>>(id);
    held.and_then(|held| held.lock().ok().map(|mut held| work(&mut held))).unwrap_or_default()
}

pub fn with<R: Default>(id: u64, work: impl FnOnce(&mut Split) -> R) -> R {
    hold(id, |held| work(&mut held.split))
}

fn now() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

pub(crate) fn moves(id: u64) -> bool {
    hold(id, |held| held.split.runs() && !held.is_timed)
}

pub(crate) struct Shown {
    drawing: Option<Drawing>,
    has_stepped: bool,
}

pub(crate) fn show(id: u64, page: u64, frame: Option<f64>) -> Option<Shown> {
    hold(id, |held| {
        let comes = frame.is_some() && std::mem::replace(&mut held.frame, frame) != frame;
        let has_stepped = comes && !held.is_timed && (held.split.frame(now()) || held.split.act_count() > 0);
        if std::mem::replace(&mut held.page, page) != page {
            held.split.draw_again();
        }
        let drawing = held.split.take_drawing();
        (has_stepped || drawing.is_some()).then_some(Shown { drawing, has_stepped })
    })
}

pub(crate) fn view_slot(document: &Document<'_>) -> Option<SlotId> {
    let index = document.slots.iter().position(|slot| document.constants.string(slot.name) == Some("view"))?;
    u32::try_from(index).ok().map(SlotId)
}

fn numbers(frame: Rect) -> [Input<'static>; 4] {
    [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height].map(Input::Double)
}

impl Shown {
    pub(crate) fn tell<R>(&self, slot: Option<SlotId>, work: impl FnOnce(Vec<Event<'_>>) -> R) -> R {
        let step = self.has_stepped.then_some(Event::Handler("step", &[]));
        let (Some(drawing), Some(slot)) = (&self.drawing, slot) else {
            return work(step.into_iter().collect());
        };
        let names: Vec<_> = drawing.panes.iter().map(|drawn| format!("pane:{}", drawn.pane)).collect();
        let frames: Vec<_> = drawing.panes.iter().map(|drawn| numbers(drawn.frame)).collect();
        let panes: Vec<_> = (drawing.panes.iter().zip(&names).zip(&frames))
            .map(|((drawn, name), frame)| {
                let z = Input::Int(-i64::try_from(drawn.order).unwrap_or(0));
                [("slot", Input::Text(name)), ("z", z), ("frame", Input::List(frame))]
            })
            .collect();
        let panes: Vec<_> = panes.iter().map(|pane| Input::Record(pane)).collect();
        let (handle, dock) = (drawing.handle.map(numbers), drawing.dock.map(numbers));
        let backdrop = drawing.backdrop.map(|(x, alpha)| [("x", Input::Double(x)), ("alpha", Input::Double(alpha))]);
        let view = [
            ("panes", Input::List(&panes)),
            ("handle", handle.as_ref().map_or(Input::Null, |frame| Input::List(frame))),
            ("backdrop", backdrop.as_ref().map_or(Input::Null, |backdrop| Input::Record(backdrop))),
            ("trailing", dock.as_ref().map_or(Input::Null, |frame| Input::List(frame))),
            ("trailingCorner", Input::Double(drawing.dock_corner)),
            ("moves", Input::Bool(drawing.moves)),
        ];
        work([Event::Set(slot, Input::Record(&view))].into_iter().chain(step).collect())
    }
}

pub fn theme(names: Option<&[u8]>, sizes: Option<&[usize]>, values: Option<&[f64]>) -> Tokens {
    let mut tokens = Tokens::default();
    let mut rest = names.unwrap_or_default();
    for (&size, &value) in sizes.unwrap_or_default().iter().zip(values.unwrap_or_default()) {
        let Some((name, after)) = rest.split_at_checked(size) else {
            break;
        };
        rest = after;
        if let Ok(name) = str::from_utf8(name) {
            tokens.set(name, value);
        }
    }
    tokens
}

pub fn tell(
    id: u64,
    page: u64,
    host: LoomSplitHost,
    ask: LoomSplitAsk,
    panes: Option<&[LoomSplitInsets]>,
    tokens: Option<Tokens>,
) -> LoomSplitPlan {
    let panes: Vec<_> = panes.unwrap_or_default().iter().map(|&item| item.is_live.then(|| item.into())).collect();
    let (state, handle) = if id == 0 {
        let opened = keep(|_| 0, || Some(Mutex::new(Held::default())));
        if opened.id == 0 {
            return LoomSplitPlan::default();
        }
        (opened, opened.id)
    } else {
        (LoomBridgeAnswer::default(), id)
    };
    let mut plan = hold(handle, |held| {
        let mut host = Host::from(host);
        held.is_timed = host.now.is_finite();
        if !held.is_timed {
            host.now = now();
        }
        if let Some(tokens) = tokens {
            *held.split.tokens_mut() = tokens;
        }
        held.split.tell(host, ask.into(), &panes);
        plan(&mut held.split)
    });
    plan.state = state;
    crate::page::follow_split(page, handle);
    plan
}

fn encode_acts(split: &mut Split) -> LoomBridgeAnswer {
    let count = split.act_count();
    if count == 0 {
        return LoomBridgeAnswer::default();
    }
    let mut bytes = Vec::with_capacity(4 + count * 59);
    bytes.extend_from_slice(&(count as u32).to_le_bytes());
    for act in split.take_acts() {
        let act = LoomSplitAct::from(act);
        let flags = u8::from(act.animated)
            | u8::from(act.is_on) << 1
            | u8::from(act.leaves) << 2
            | u8::from(act.silent) << 3
            | u8::from(act.is_current) << 4
            | u8::from(act.empties) << 5
            | u8::from(act.docks) << 6;
        bytes.extend_from_slice(&[act.kind as u8, act.phase, flags]);
        bytes.extend_from_slice(&act.pane.to_le_bytes());
        for value in [act.frame.x, act.frame.y, act.frame.width, act.frame.height, act.leading, act.trailing] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    crate::bytes(|| Some(bytes))
}

fn plan(split: &mut Split) -> LoomSplitPlan {
    let (slot, backdrop) = (split.slot(), split.backdrop());
    let handle = rect(split.handle());
    let (cursor_both, cursor_left) = split.resize_cursor(split.resize_x(handle.x + handle.width / 2.));
    LoomSplitPlan {
        handle,
        slot: slot.map(rect).unwrap_or_default(),
        backdrop: backdrop.map(rect).unwrap_or_default(),
        state: LoomBridgeAnswer::default(),
        acts: encode_acts(split),
        available: split.available(),
        current: split.current().unwrap_or(0),
        docked: split.docked().unwrap_or(0),
        mode: split.mode() as i64 - 1,
        is_automatic: split.is_automatic(),
        is_folding: split.is_folding(),
        is_animating: split.is_animating(),
        runs: split.runs(),
        has_handle: split.mode().has_handle(),
        has_slot: slot.is_some(),
        has_backdrop: backdrop.is_some(),
        has_accessory: split.has_accessory(),
        cursor_both,
        cursor_left,
    }
}

#[cfg(test)]
pub(crate) fn decode_acts(answer: LoomBridgeAnswer) -> Vec<LoomSplitAct> {
    if answer.length == 0 {
        return Vec::new();
    }
    let bytes = find::<Vec<u8>>(answer.id).unwrap();
    assert!(crate::free(answer.id));
    let count = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    let mut acts = Vec::with_capacity(count);
    for chunk in bytes[4..].chunks_exact(59) {
        let flags = chunk[2];
        let f = |at: usize| f64::from_le_bytes(chunk[at..at + 8].try_into().unwrap());
        acts.push(LoomSplitAct {
            frame: ControlRect { x: f(11), y: f(19), width: f(27), height: f(35) },
            leading: f(43),
            trailing: f(51),
            pane: u64::from_le_bytes(chunk[3..11].try_into().unwrap()),
            kind: u32::from(chunk[0]),
            phase: chunk[1],
            animated: flags & 1 != 0,
            is_on: flags & 2 != 0,
            leaves: flags & 4 != 0,
            silent: flags & 8 != 0,
            is_current: flags & 16 != 0,
            empties: flags & 32 != 0,
            docks: flags & 64 != 0,
        });
    }
    assert_eq!(acts.len(), count);
    acts
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn tokens(id: u64) -> Tokens {
        with(id, |split| *split.tokens())
    }

    #[test]
    fn the_tokens_of_a_theme_arrive_in_one_call() {
        let names = b"navigationCornerRadiussplitHandleWidth";
        let initial = theme(Some(names), Some(&[22, 16]), Some(&[16., 12.]));
        let first = tell(0, 0, host(false), LoomSplitAsk::default(), None, Some(initial));
        let _ = decode_acts(first.acts);
        let id = first.state.id;
        assert_ne!(id, 0);
        assert_eq!(tokens(id).corner, 16.);
        let update = |tokens| decode_acts(tell(id, 0, host(false), LoomSplitAsk::default(), None, tokens).acts);
        update(None);
        assert_eq!(tokens(id), Tokens { corner: 16., handle_width: 12., ..Tokens::default() });
        update(Some(theme(Some(b"splitDim"), Some(&[8]), Some(&[50.]))));
        assert_eq!(tokens(id), Tokens { dim: 0.5, ..Tokens::default() }, "a new list replaces the old one");
        update(Some(theme(Some(b"\xffsplitDim"), Some(&[1, 8]), Some(&[1., 40.]))));
        assert_eq!(tokens(id), Tokens { dim: 0.4, ..Tokens::default() }, "a broken name is passed over");
        update(Some(theme(Some(b"splitDimsplitSlide"), Some(&[8, 99]), Some(&[30., 7.]))));
        assert_eq!(tokens(id), Tokens { dim: 0.3, ..Tokens::default() }, "a size past the end stops the list");
        update(Some(theme(Some(&[]), Some(&[]), Some(&[]))));
        assert_eq!(tokens(id), Tokens::default());
        assert_eq!(theme(Some(b"splitDim"), Some(&[8]), None), Tokens::default());
        assert_eq!(theme(None, None, None), Tokens::default());
    }

    pub(crate) fn host(list_trails: bool) -> LoomSplitHost {
        LoomSplitHost {
            width: 1000.,
            height: 300.,
            now: 0.,
            list_minimum: 0.,
            content_minimum: 0.,
            folds: false,
            changes: true,
            hides_list: false,
            list_trails,
            right_to_left: false,
            resizes: false,
            reduces_motion: false,
            has_window: true,
            is_shown: true,
            awaits_layout: false,
            has_owner: false,
            dock_insets: LoomSplitInsets::default(),
        }
    }

    pub(crate) fn slide_in(pane: u64, width: f64) -> LoomSplitAsk {
        LoomSplitAsk { kind: 14, pane, request: LoomSplitRequest { width, animated: true, ..Default::default() }, ..Default::default() }
    }

    const LIVE: LoomSplitInsets = LoomSplitInsets { top: 0., leading: 0., bottom: 0., trailing: 0., is_live: true };

    fn two_panes() -> u64 {
        let mut id = 0;
        for (pane, min) in [(1, 300.), (2, 0.)] {
            let index = usize::from(pane == 2);
            let ask = LoomSplitAsk { kind: 1, pane, index, min, max: min, ..Default::default() };
            let plan = tell(id, 0, host(false), ask, Some(&[LIVE; 2][..=index]), None);
            if plan.state.id != 0 {
                id = plan.state.id;
            }
            let _ = decode_acts(plan.acts);
        }
        id
    }

    #[test]
    fn the_plan_tells_the_cursor_of_its_handle() {
        let id = two_panes();
        let _ = tell(id, 0, host(false), LoomSplitAsk { kind: 4, mode: 1, ..Default::default() }, Some(&[LIVE; 2]), None);
        let ask = || LoomSplitAsk { kind: 9, ..Default::default() };
        let left = tell(id, 0, host(false), ask(), Some(&[LIVE; 2]), None);
        let _ = decode_acts(left.acts);
        assert_eq!((left.available, left.cursor_both, left.cursor_left), (700., true, true));
        let sized = |content_minimum| LoomSplitHost { list_minimum: 300., content_minimum, ..host(true) };
        let right = tell(id, 0, sized(1.), ask(), Some(&[LIVE; 2]), None);
        let _ = decode_acts(right.acts);
        let middle = right.handle.x + right.handle.width / 2.;
        for (content_minimum, cursor_both) in [(middle - 1., true), (middle, false)] {
            let right = tell(id, 0, sized(content_minimum), ask(), Some(&[LIVE; 2]), None);
            let _ = decode_acts(right.acts);
            assert_eq!((right.cursor_both, right.cursor_left), (cursor_both, false), "{content_minimum}");
        }
    }

    #[test]
    fn the_list_of_one_step_is_taken_whole_and_once() {
        let id = two_panes();
        assert_eq!(tell(id, 0, host(false), LoomSplitAsk::default(), Some(&[LIVE; 2]), None).acts.length, 0);
        let plan = tell(id, 0, host(false), LoomSplitAsk { kind: 9, ..Default::default() }, Some(&[LIVE; 2]), None);
        let kinds: Vec<_> = decode_acts(plan.acts).iter().map(|act| (act.kind, act.pane)).collect();
        assert_eq!(kinds, [(16, 1), (16, 2), (19, 0)], "slots, then the page");
        assert_eq!(tell(id, 0, host(false), LoomSplitAsk::default(), Some(&[LIVE; 2]), None).acts.length, 0);
    }

    #[test]
    fn a_lost_pane_gives_its_width_back_before_the_answer() {
        let id = two_panes();
        let fix = || LoomSplitAsk { kind: 3, pane: 1, is_accessory: true, ..Default::default() };
        let first = tell(id, 0, host(false), fix(), Some(&[LIVE; 2]), None);
        let _ = decode_acts(first.acts);
        assert!(first.has_accessory);
        let gone = LoomSplitInsets { is_live: false, ..LIVE };
        let second = tell(id, 0, host(false), LoomSplitAsk::default(), Some(&[gone, LIVE]), None);
        let _ = decode_acts(second.acts);
        assert!(!second.has_accessory);
    }
}
