mod access;
mod drops;
mod places;
mod wheel;

pub use access::place_spoken;
pub use wheel::{Offer, Roll, keeps_wheel, scroll_places};

use super::{PageHandle, pointer};
use loom_runtime::{controls::Point, display::Affine, identity::InstanceId, layout::tree::NIL, model::Frame, page::Page};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Move { held: bool },
    Press,
    Release,
    RightPress,
    RightDrag,
    RightRelease,
    Leave,
    Cancel,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub page: u64,
    pub pointer: Pointer,
    pub at: Option<Point>,
}

pub struct Slot {
    pub media: InstanceId,
    pub name: String,
    pub size: [f64; 2],
    pub is_in_list: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub page: u64,
    pub passes_through: bool,
    pub asks: bool,
}

const HIT: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    page: u64,
    at: Point,
    takes: bool,
}

fn under(page: u64, at: Point) -> Option<(Vec<(String, InstanceId, bool, Point)>, bool)> {
    with(page, |page| {
        let targets = pointer::targets(page, at, None, &[])?;
        if targets.bar.is_some() { return None; }
        if page.lies_on_open_row(at, None).unwrap_or(false) { return Some((Vec::new(), true)); }
        let mut under = Vec::new();
        let is_whole = pointer::inner_at(page, targets.children, |name, slot, local| {
            under.push((name.to_owned(), slot.id, slot.blocks, local));
            Some(None)
        }).is_some();
        Some((under, is_whole))
    })
}

fn lets(held: Held, at: Point) -> Option<bool> {
    Some(!held.passes_through || pointer::takes_pointer(held.page, at.x, at.y, 0)?)
}

pub fn ask_hits(page: u64, at: Point, mut heard: Vec<Heard>, inner: impl Fn(&str, Point) -> Option<Held>, stops: impl Fn(Held) -> bool) -> Vec<Heard> {
    for (name, _, blocks, local) in under(page, at).map(|(under, _)| under).unwrap_or_default() {
        if let Some(held) = inner(&name, local) && lets(held, local) == Some(true) {
            let known = heard.iter().find(|told| told.page == held.page && told.at == local).map(|told| told.takes);
            let takes = !held.asks || known.unwrap_or_else(|| {
                let told = [&[HIT][..], &local.x.to_le_bytes(), &local.y.to_le_bytes(), name.as_bytes()].concat();
                let takes = crate::ask_children(page, told).as_deref() == Some(&[1]);
                heard.push(Heard { page: held.page, at: local, takes });
                takes
            });
            if takes && stops(held) { break; }
        }
        if blocks { break; }
    }
    heard
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ground {
    Taken,
    Free,
    Inner(u64, Point),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Inner {
    page: u64,
    media: InstanceId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Outer,
    Inner(Inner),
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Keys {
    Own,
    Inner(Inner),
    Nobody,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    place: Affine,
    clip: Frame,
}

impl Stand {
    pub fn within(self, outer: Option<Self>) -> Self {
        let Some(outer) = outer else { return self };
        Self { place: self.place.then(outer.place), clip: shared(outer.place.bounds(self.clip), outer.clip) }
    }

    pub fn out(&self, [x, y, width, height]: [f64; 4]) -> [f64; 4] {
        let shown = shared(self.place.bounds(Frame { x, y, width, height }), self.clip);
        [shown.x, shown.y, shown.width, shown.height]
    }

    pub fn into_page(&self, at: [f64; 2]) -> Option<[f64; 2]> {
        Some(self.place.inverse()?.applied(at))
    }
}

fn shared(frame: Frame, clip: Frame) -> Frame {
    let [x, y] = [frame.x.max(clip.x).min(clip.x + clip.width), frame.y.max(clip.y).min(clip.y + clip.height)];
    let right = (frame.x + frame.width).min(clip.x + clip.width).max(x);
    let bottom = (frame.y + frame.height).min(clip.y + clip.height).max(y);
    Frame { x, y, width: right - x, height: bottom - y }
}

pub struct Holder {
    page: u64,
    at: Point,
    rests: bool,
    under: Option<Inner>,
    press: Option<Press>,
    began: Point,
    right: Option<Press>,
    keys: Keys,
    keys_to: Option<u64>,
    reaches_field: bool,
    gesture: wheel::Gesture,
    drag: drops::Drag,
    heard: Vec<Heard>,
}

fn with<T>(page: u64, work: impl FnOnce(&mut Page<'static>) -> Option<T>) -> Option<T> {
    let handle = crate::find::<PageHandle>(page)?;
    let mut guard = handle.try_lock().ok()?;
    work(&mut guard.as_mut()?.page)
}

fn focused(page: u64) -> bool {
    with(page, |page| page.focused_identity()).is_some()
}

pub fn declines_press(page: u64, at: Point) -> bool {
    with(page, |page| Some(page.session().declines_focus())) == Some(true)
        && super::program::ask_page(page, &[crate::Input::Text("fieldTakesPress"), crate::Input::Double(at.x), crate::Input::Double(at.y)]).is_none_or(|field| field.is_empty())
}

pub fn inner_slots(page: u64) -> Vec<Slot> {
    with(page, |page| {
        let view = page.snapshot().ok()?;
        let paint = loom_render::page_paint::PagePaint::new(view.session);
        Some(paint.presented_media(view.layout, view.display).filter_map(Result::ok).filter_map(|(layer, media)| {
            let (frame, _) = loom_render::page_paint::PagePaint::media_geometry(view.layout, &layer).ok()?;
            let media_id = view.layout.identity(layer.element);
            let tree = &view.layout.layout.tree;
            let above = |&e: &u32| Some(tree.n(e).parent).filter(|&e| e != NIL);
            let is_in_list = std::iter::successors(Some(layer.element), above).any(|e| tree.is_lazy(e));
            Some(Slot { media: media_id, name: media.source.into_owned(), size: [frame.width, frame.height], is_in_list })
        }).collect())
    }).unwrap_or_default()
}

pub fn holds_slot(page: u64, name: &str) -> bool {
    with(page, |page| {
        let session = page.snapshot().ok()?.session;
        let paint = loom_render::page_paint::PagePaint::new(session);
        Some((0..session.instances().len() as u32).any(|at| matches!(paint.media_of(at), Ok(Some(media)) if media.source == name)))
    }).unwrap_or(true)
}

impl Holder {
    pub fn new(page: u64) -> Self {
        Self { page, at: Point::default(), rests: false, under: None, press: None, began: Point::default(), right: None, keys: Keys::Own, keys_to: None, reaches_field: false, gesture: Default::default(), drag: Default::default(), heard: Vec::new() }
    }

    pub fn under(&self) -> Option<u64> {
        self.under.map(|inner| inner.page)
    }

    pub fn keys(&mut self, inner: impl Fn(&str) -> Option<Held>) -> Option<u64> {
        if focused(self.page) {
            return Some(self.page);
        }
        match self.keys {
            Keys::Inner(held) if self.is_shown(held, &inner) => Some(held.page),
            Keys::Inner(_) | Keys::Nobody => {
                self.keys = Keys::Nobody;
                None
            }
            Keys::Own => {
                let mut typing = inner_slots(self.page).into_iter().filter_map(|slot| inner(&slot.name)).filter(|held| focused(held.page));
                match (typing.next(), typing.next()) {
                    (Some(_), Some(_)) => None,
                    (Some(held), None) => Some(held.page),
                    _ => Some(self.under.map_or(self.page, |held| held.page)),
                }
            }
        }
    }

    pub fn has_own_keys(&self) -> bool {
        self.keys == Keys::Own
    }

    pub fn keys_to(&self) -> Option<u64> {
        self.keys_to
    }

    pub fn reach_field(&mut self, reaches: bool) {
        self.reaches_field = reaches;
    }

    pub fn holds_right(&self) -> bool {
        self.right.is_some()
    }

    pub fn pass_right(&mut self) {
        self.right = self.right.and(Some(Press::Outer));
    }

    pub fn presses_inner(&self) -> bool {
        matches!(self.press, Some(Press::Inner(_))) || matches!(self.right, Some(Press::Inner(_)))
    }

    pub fn takes(&self, at: Point, inner: impl Fn(&str, Point) -> Option<Held>) -> bool {
        self.choose(at, &inner).is_some()
    }

    pub fn ground(&self, at: Point, holds_views: bool, inner: impl Fn(&str, Point) -> Option<Held>) -> Ground {
        let mut is_over_view = false;
        let found = self.pick(at, |name, local| {
            let held = inner(name, local);
            is_over_view |= holds_views && held.is_none();
            held
        });
        match found {
            Some(Some((next, local))) => Ground::Inner(next.page, local),
            Some(None) if !is_over_view && with(self.page, |page| page.is_window_background(at).ok()) == Some(true) => Ground::Free,
            _ => Ground::Taken,
        }
    }

    pub fn stand(&self, page: u64, inner: impl Fn(&str) -> Option<Held>) -> Option<Stand> {
        let slot = inner_slots(self.page).into_iter().find(|slot| inner(&slot.name).is_some_and(|held| held.page == page))?;
        with(self.page, |outer| {
            let place = outer.element_place(slot.media).ok()??;
            let view = outer.snapshot().ok()?;
            let at = view.layout.mounted_instance(slot.media)?;
            let corner = pointer::inside(view.layout, view.layout.element(at as usize)?, Point::default());
            let clip = outer.visible_frame(at, None, Some(0.)).ok()?.unwrap_or_default();
            Some(Stand { place: Affine::moved(-corner.x, -corner.y).then(place), clip })
        })
    }

    pub fn holds(&self) -> bool {
        let is_inner = |press| matches!(press, Some(Press::Inner(_)));
        self.under.is_some() || is_inner(self.press) || is_inner(self.right) || matches!(self.keys, Keys::Inner(_))
    }

    pub fn pointer(&mut self, pointer: Pointer, at: Point, inner: impl Fn(&str, Point) -> Option<Held>) -> Vec<Step> {
        self.at = at;
        self.rests = !matches!(pointer, Pointer::Leave | Pointer::Cancel | Pointer::Lost);
        self.keys_to = None;
        let mut steps = Vec::new();
        match pointer {
            Pointer::Move { held: false } => {
                self.press = None;
                if self.right.is_some() {
                    self.right = self.to_press(self.right, Pointer::RightRelease, at, &inner, &mut steps).and(None);
                }
                let target = self.choose(at, &inner);
                if target.is_some() && target == self.under {
                    steps.push(self.step(None, pointer, at));
                }
                self.enter(target, at, &mut steps);
                steps.push(self.step(self.under, pointer, at));
            }
            Pointer::Move { held: true } => self.press = self.to_press(self.press, pointer, at, &inner, &mut steps),
            Pointer::RightDrag => self.right = self.to_press(self.right, pointer, at, &inner, &mut steps),
            Pointer::Press | Pointer::RightPress => {
                self.enter(self.choose(at, &inner), at, &mut steps);
                let press = Some(self.under.map_or(Press::Outer, Press::Inner));
                if pointer == Pointer::Press {
                    (self.press, self.began) = (press, at);
                } else {
                    self.right = press;
                }
                let step = self.step(self.under, pointer, at);
                let is_slot_declined = pointer == Pointer::Press && self.under.is_some_and(|held| with(self.page, |page| page.declines_focus_for_identity(held.media).ok()) == Some(true));
                if !is_slot_declined {
                    self.take_keys_by(step);
                }
                steps.push(step);
            }
            Pointer::Release | Pointer::RightRelease => {
                if pointer == Pointer::Release {
                    self.to_press(self.press, pointer, at, &inner, &mut steps);
                    self.press = None;
                } else {
                    self.to_press(self.right, pointer, at, &inner, &mut steps);
                    self.right = None;
                }
                let target = self.choose(at, &inner);
                if target != self.under {
                    self.enter(target, at, &mut steps);
                    steps.push(self.step(target, Pointer::Move { held: false }, at));
                }
            }
            Pointer::Leave => {
                self.cover(None);
                if let Some(old) = self.under.take() {
                    steps.push(Step { page: old.page, pointer, at: None });
                }
                steps.push(Step { page: self.page, pointer, at: None });
            }
            Pointer::Cancel | Pointer::Lost => {
                self.to_press(self.press, pointer, at, &inner, &mut steps);
                if matches!(self.right, Some(Press::Inner(_))) {
                    self.to_press(self.right, pointer, at, &inner, &mut steps);
                }
                (self.press, self.right) = (None, None);
            }
        }
        steps
    }

    pub fn hand_on(&mut self, from: u64) -> Vec<Step> {
        self.keys_to = None;
        let mut steps = Vec::new();
        let Some(Press::Inner(held)) = self.press else { return steps };
        if held.page != from {
            return steps;
        }
        let (began, at) = (self.began, self.at);
        self.reaches_field = false;
        steps.push(Step { page: held.page, pointer: Pointer::Cancel, at: Some(Point::default()) });
        self.enter(None, began, &mut steps);
        self.press = Some(Press::Outer);
        steps.push(self.step(None, Pointer::Move { held: false }, began));
        let press = self.step(None, Pointer::Press, began);
        self.take_keys_by(press);
        steps.push(press);
        if at != began {
            steps.push(self.step(None, Pointer::Move { held: true }, at));
        }
        steps
    }

    fn take_keys_by(&mut self, step: Step) {
        let declines = |at| (!self.reaches_field && declines_press(step.page, at)) || with(step.page, |page| page.declines_focus_at(at).ok()) == Some(true);
        if !step.at.is_some_and(declines) {
            self.keys = self.under.map_or(Keys::Own, Keys::Inner);
            self.keys_to = Some(step.page);
        }
    }

    pub fn settle(&mut self, inner: impl Fn(&str, Point) -> Option<Held>) -> Vec<Step> {
        let mut steps = Vec::new();
        if !self.holds() && !self.rests {
            return steps;
        }
        let shown = |name: &str| inner(name, Point::default());
        for right in [false, true] {
            let press = if right { self.right } else { self.press };
            if let Some(Press::Inner(held)) = press && !self.is_shown(held, &shown) {
                *(if right { &mut self.right } else { &mut self.press }) = Some(Press::Gone);
                steps.push(Step { page: held.page, pointer: Pointer::Lost, at: Some(Point::default()) });
            }
        }
        if matches!(self.keys, Keys::Inner(held) if !self.is_shown(held, &shown)) {
            self.keys = Keys::Nobody;
        }
        let is_gone = self.under.is_some_and(|held| !self.is_shown(held, &shown));
        if is_gone || self.rests && self.press.is_none() && self.right.is_none() {
            let at = self.at;
            self.enter(self.choose(at, &inner), at, &mut steps);
            steps.push(self.step(self.under, Pointer::Move { held: false }, at));
        }
        steps
    }

    fn choose(&self, at: Point, inner: &impl Fn(&str, Point) -> Option<Held>) -> Option<Inner> {
        self.pick(at, inner)?.map(|(held, _)| held)
    }

    fn pick(&self, at: Point, mut inner: impl FnMut(&str, Point) -> Option<Held>) -> Option<Option<(Inner, Point)>> {
        let (under, is_whole) = under(self.page, at)?;
        for (name, media, blocks, local) in under {
            if let Some(held) = inner(&name, local)
                && lets(held, local)?
                && (!held.asks || self.heard.iter().any(|told| told.page == held.page && told.at == local && told.takes))
            {
                return Some(Some((Inner { page: held.page, media }, local)));
            }
            if blocks { return None; }
        }
        is_whole.then_some(None)
    }

    pub fn heard(&self) -> Vec<Heard> {
        self.heard.clone()
    }

    pub fn hear(&mut self, heard: Vec<Heard>) {
        self.heard = heard;
    }

    pub fn at(&self) -> Point {
        self.at
    }

    pub fn settles(&self) -> Option<Point> {
        (self.rests && self.press.is_none() && self.right.is_none()).then_some(self.at)
    }

    fn enter(&mut self, target: Option<Inner>, at: Point, steps: &mut Vec<Step>) {
        self.cover(target);
        if self.under == target {
            return;
        }
        if let Some(old) = self.under {
            steps.push(Step { page: old.page, pointer: Pointer::Leave, at: self.local(old, at) });
        }
        if target.is_some() {
            steps.push(self.step(None, Pointer::Move { held: false }, at));
        }
        self.under = target;
    }

    fn cover(&self, target: Option<Inner>) {
        with(self.page, |page| {
            page.cover_hover(target.map(|held| held.media));
            Some(())
        });
    }

    fn step(&self, target: Option<Inner>, pointer: Pointer, at: Point) -> Step {
        match target.and_then(|held| Some((held, self.local(held, at)?))) {
            Some((held, at)) => Step { page: held.page, pointer, at: Some(at) },
            None => Step { page: self.page, pointer, at: Some(at) },
        }
    }

    fn to_press(
        &self, press: Option<Press>, pointer: Pointer, at: Point, inner: &impl Fn(&str, Point) -> Option<Held>, steps: &mut Vec<Step>,
    ) -> Option<Press> {
        match press {
            Some(Press::Gone) => (),
            Some(Press::Inner(held)) => {
                match self.local(held, at).filter(|_| self.is_shown(held, &|name| inner(name, Point::default()))) {
                    Some(local) => steps.push(Step { page: held.page, pointer, at: Some(local) }),
                    None => {
                        steps.push(Step { page: held.page, pointer: Pointer::Lost, at: Some(Point::default()) });
                        return Some(Press::Gone);
                    }
                }
            }
            Some(Press::Outer) | None => steps.push(Step { page: self.page, pointer, at: Some(at) }),
        }
        press
    }

    fn is_shown(&self, held: Inner, inner: &impl Fn(&str) -> Option<Held>) -> bool {
        inner_slots(self.page).iter().any(|slot| slot.media == held.media && inner(&slot.name).is_some_and(|inner| inner.page == held.page))
    }

    fn local(&self, held: Inner, at: Point) -> Option<Point> {
        with(self.page, |page| {
            let point = page.element_point(held.media, at).ok()??;
            let view = page.snapshot().ok()?;
            let element = view.layout.element(view.layout.mounted_instance(held.media)? as usize)?;
            Some(pointer::inside(view.layout, element, point))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{super::state_tests::PointerPage, *};

    struct Window {
        page: PointerPage,
        holder: Holder,
        inner: Vec<(&'static str, bool, PointerPage)>,
    }

    type Told = (&'static str, Pointer, Option<[f64; 2]>);

    const HOVER: Pointer = Pointer::Move { held: false };
    const DRAG: Pointer = Pointer::Move { held: true };
    const EMBEDDED: &str = r#"VStack(spacing: 0) {
        Rect().frame(width: 200, height: 40)
        Media("child").padding(10).frame(width: 200, height: 160)
    }.fillWidth().fillHeight()"#;

    fn page(source: &str) -> PointerPage {
        PointerPage::at_size(source, 0, [200, 200], 1., 0)
    }

    fn held(inner: &[(&str, bool, PointerPage)], name: &str) -> Option<Held> {
        inner.iter().find(|held| held.0 == name).map(|held| Held { page: held.2.0, passes_through: held.1, asks: false })
    }

    fn told(page: &'static str, pointer: Pointer, x: f64, y: f64) -> Told {
        (page, pointer, Some([x, y]))
    }

    impl Window {
        fn with(source: &str, inner: Vec<(&'static str, bool, PointerPage)>) -> Self {
            let page = page(source);
            Self { holder: Holder::new(page.0), page, inner }
        }

        fn open(source: &str) -> Self {
            Self::with(source, vec![("child", false, page("Rect()"))])
        }

        fn send(&mut self, pointer: Pointer, x: f64, y: f64) -> Vec<Told> {
            let inner = &self.inner;
            let steps = self.holder.pointer(pointer, Point { x, y }, |name, _| held(inner, name));
            self.named(steps)
        }

        fn named(&self, steps: Vec<Step>) -> Vec<Told> {
            let name = |page| if page == self.page.0 { "outer" } else { self.inner.iter().find(|held| held.2.0 == page).unwrap().0 };
            steps.into_iter().map(|step| (name(step.page), step.pointer, step.at.map(|at| [at.x, at.y]))).collect()
        }

        fn lands(&mut self, x: f64, y: f64) -> (&'static str, [f64; 2]) {
            let (page, _, at) = *self.send(Pointer::Press, x, y).last().unwrap();
            self.send(Pointer::Cancel, x, y);
            (page, at.unwrap())
        }
    }

    fn lands(source: &str, x: f64, y: f64) -> Option<[f64; 2]> {
        let (page, at) = Window::open(source).lands(x, y);
        (page == "child").then_some(at)
    }

    #[test]
    fn a_pointer_crosses_an_inner_page_in_the_order_of_swift() {
        let mut window = Window::open(EMBEDDED);
        assert_eq!(window.send(HOVER, 10., 20.), [told("outer", HOVER, 10., 20.)]);
        assert_eq!(window.send(HOVER, 20., 60.), [told("outer", HOVER, 20., 60.), told("child", HOVER, 10., 10.)]);
        assert_eq!(window.send(HOVER, 20., 61.), [told("outer", HOVER, 20., 61.), told("child", HOVER, 10., 11.)]);
        assert_eq!(window.send(HOVER, 30., 25.), [told("child", Pointer::Leave, 20., -25.), told("outer", HOVER, 30., 25.)]);
        assert_eq!(window.send(HOVER, 40., 70.), [told("outer", HOVER, 40., 70.), told("child", HOVER, 30., 20.)]);
        assert_eq!(window.send(Pointer::Leave, 40., 70.), [("child", Pointer::Leave, None), ("outer", Pointer::Leave, None)]);
    }

    #[test]
    fn an_inner_page_takes_what_falls_on_it_and_not_on_something_above_it() {
        assert_eq!(lands(EMBEDDED, 30., 60.), Some([20., 10.]));
        assert_eq!(lands(EMBEDDED, 30., 20.), None);
        let handle = r#"ZStack(alignment: .topLeading) {
            Media("child").frame(width: 200, height: 200)
            Rect().frame(width: 8, height: 200).onDrag { emit("resize") }
            Rect().frame(width: 8, height: 200).margin(leading: 100).onDrag { emit("off") }.disabled()
        }"#;
        assert_eq!(lands(handle, 4., 100.), None);
        assert_eq!(lands(handle, 104., 100.), Some([104., 100.]));
        assert_eq!(lands(r#"Media("other").frame(width: 200, height: 200)"#, 10., 10.), None);
    }

    #[test]
    fn an_inner_page_is_hit_where_it_is_drawn() {
        let moved = r#"Media("child").frame(width: 100, height: 100).offset(x: 20, y: 30).frame(width: 200, height: 200, alignment: .topLeading)"#;
        assert_eq!(lands(moved, 25., 35.), Some([5., 5.]));
        assert_eq!(lands(moved, 10., 10.), None);
        let scaled = r#"ZStack { Media("child").frame(width: 100, height: 100).scale(2) }.frame(width: 200, height: 200)"#;
        assert_eq!(lands(scaled, 20., 40.), Some([10., 20.]));
        let clipped = r#"VStack(spacing: 0) {
            VStack(spacing: 0) { Media("child").frame(width: 200, height: 200) }.frame(width: 200, height: 50, alignment: .top).clip()
            Spacer()
        }.frame(width: 200, height: 200)"#;
        assert_eq!(lands(clipped, 10., 40.), Some([10., 40.]));
        assert_eq!(lands(clipped, 10., 60.), None);
    }

    const STACKED: &str = r#"
        state order = ["back", "front"]
        ZStack {
            Rect().onTap { emit("outer") }.frame(width: 200, height: 200)
            for name in order key name { Media(name).frame(width: 200, height: 200) }
        }.frame(width: 200, height: 200)
    "#;

    fn stacked() -> Window {
        let front = r#"ZStack { Rect().frame(width: 100, height: 200).onTap { emit("front") } }.frame(width: 200, height: 200, alignment: .leading)"#;
        let back = r#"ZStack { Rect().frame(width: 200, height: 100).onTap { emit("back") } }.frame(width: 200, height: 200, alignment: .top)"#;
        Window::with(STACKED, vec![("front", true, page(front)), ("back", true, page(back))])
    }

    #[test]
    fn the_inner_page_drawn_on_top_is_asked_first_and_what_it_refuses_goes_below() {
        let mut window = stacked();
        assert_eq!(window.lands(50., 50.), ("front", [50., 50.]));
        assert_eq!(window.lands(150., 50.), ("back", [150., 50.]));
        assert_eq!(window.lands(150., 150.), ("outer", [150., 150.]));
        let mut window = stacked();
        assert_eq!(window.send(HOVER, 150., 50.), [told("outer", HOVER, 150., 50.), told("back", HOVER, 150., 50.)]);
        window.inner[0].1 = false;
        assert_eq!(window.lands(150., 150.), ("front", [150., 150.]));
    }

    fn put_front_below(page: u64) {
        use super::super::{commands, program::command_page};
        use loom_runtime::session::Input::{Bool, Double, Int, List, Text};
        let order = [Text("front"), Text("back")];
        let set = [Int(commands::SET), Int(0), List(&order)];
        command_page(page, &[Text("send"), Double(0.), List(&set), Bool(false)]).unwrap();
        let surface = [Int(200), Int(200), Double(0.), Int(1), Int(1), Int(0), Int(0), Int(0)];
        command_page(page, &[Text("render"), List(&surface), List(&[])]).unwrap();
    }

    #[test]
    fn a_new_drawn_order_counts_at_the_next_event() {
        let mut window = stacked();
        assert_eq!(window.lands(50., 50.).0, "front");
        put_front_below(window.page.0);
        assert_eq!(window.lands(50., 50.).0, "back");
    }

    #[test]
    fn a_press_taken_by_the_page_below_stays_with_it() {
        let mut window = stacked();
        assert_eq!(window.send(Pointer::Press, 150., 50.), [told("outer", HOVER, 150., 50.), told("back", Pointer::Press, 150., 50.)]);
        assert_eq!(window.send(DRAG, 50., 150.), [told("back", DRAG, 50., 150.)]);
        assert_eq!(window.send(Pointer::Release, 50., 150.), [
            told("back", Pointer::Release, 50., 150.), told("back", Pointer::Leave, 50., 150.),
            told("outer", HOVER, 50., 150.), told("front", HOVER, 50., 150.),
        ]);
    }

    #[test]
    fn a_press_stays_with_the_page_it_began_on() {
        let mut window = Window::open(EMBEDDED);
        assert_eq!(window.send(Pointer::Press, 40., 100.), [told("outer", HOVER, 40., 100.), told("child", Pointer::Press, 30., 50.)]);
        assert_eq!(window.send(DRAG, 40., 20.), [told("child", DRAG, 30., -30.)]);
        assert_eq!(window.send(Pointer::Release, 40., 20.), [
            told("child", Pointer::Release, 30., -30.), told("child", Pointer::Leave, 30., -30.), told("outer", HOVER, 40., 20.),
        ]);
        assert_eq!(window.send(Pointer::Press, 40., 20.), [told("outer", Pointer::Press, 40., 20.)]);
        assert_eq!(window.send(DRAG, 40., 100.), [told("outer", DRAG, 40., 100.)]);
        assert_eq!(window.send(Pointer::Release, 40., 100.), [
            told("outer", Pointer::Release, 40., 100.), told("outer", HOVER, 40., 100.), told("child", HOVER, 30., 50.),
        ]);
    }

    impl Window {
        fn keys(&mut self) -> Option<&'static str> {
            let inner = &self.inner;
            let page = self.holder.keys(|name| held(inner, name))?;
            Some(if page == self.page.0 { "outer" } else { self.inner.iter().find(|held| held.2.0 == page).unwrap().0 })
        }

        fn gone(&mut self) -> Vec<Told> {
            let steps = self.holder.settle(|_, _| None);
            self.named(steps)
        }
    }

    #[test]
    fn the_keys_go_to_the_page_pressed_and_to_nobody_once_it_is_taken_away() {
        let mut window = Window::open(EMBEDDED);
        window.send(HOVER, 40., 20.);
        assert_eq!(window.keys(), Some("outer"));
        window.send(HOVER, 40., 100.);
        assert_eq!(window.keys(), Some("child"));
        window.send(Pointer::Press, 40., 100.);
        window.send(Pointer::Release, 40., 100.);
        window.send(HOVER, 40., 20.);
        assert_eq!(window.keys(), Some("child"));
        window.send(Pointer::Press, 40., 20.);
        window.send(Pointer::Release, 40., 20.);
        assert_eq!(window.keys(), Some("outer"));
        window.send(Pointer::Press, 40., 100.);
        window.send(Pointer::Release, 40., 100.);
        window.gone();
        window.send(HOVER, 40., 20.);
        assert_eq!(window.keys(), None);
        window.send(Pointer::Press, 40., 20.);
        assert_eq!(window.keys(), Some("outer"));
    }

    #[test]
    fn a_press_on_a_place_that_declines_focus_leaves_the_keys_where_they_are() {
        let mut window = Window::with(EMBEDDED, vec![("child", false, page("meta acceptsFocus = false\nRect()"))]);
        window.send(HOVER, 40., 20.);
        window.send(Pointer::Press, 40., 100.);
        assert_eq!(window.holder.keys_to(), None);
        window.send(Pointer::Release, 40., 100.);
        window.send(HOVER, 40., 20.);
        assert_eq!(window.keys(), Some("outer"));
    }

    #[test]
    fn a_right_press_is_held_apart_from_the_left_one() {
        let mut window = Window::open(EMBEDDED);
        window.send(Pointer::Press, 40., 20.);
        assert_eq!(window.send(Pointer::RightPress, 40., 100.), [told("outer", HOVER, 40., 100.), told("child", Pointer::RightPress, 30., 50.)]);
        assert_eq!(window.keys(), Some("child"));
        assert_eq!(window.send(DRAG, 40., 100.), [told("outer", DRAG, 40., 100.)]);
        assert_eq!(window.send(Pointer::RightDrag, 40., 20.), [told("child", Pointer::RightDrag, 30., -30.)]);
        assert_eq!(window.send(Pointer::RightRelease, 40., 20.), [
            told("child", Pointer::RightRelease, 30., -30.), told("child", Pointer::Leave, 30., -30.), told("outer", HOVER, 40., 20.),
        ]);
        assert_eq!(window.send(DRAG, 40., 100.), [told("outer", DRAG, 40., 100.)]);
        window.send(Pointer::Cancel, 40., 100.);
        window.send(Pointer::RightPress, 40., 100.);
        assert_eq!(window.gone(), [told("child", Pointer::Lost, 0., 0.), told("child", Pointer::Leave, 30., 50.), told("outer", HOVER, 40., 100.)]);
        assert_eq!(window.send(Pointer::RightRelease, 40., 20.), []);
    }

    #[test]
    fn a_right_press_passed_back_is_followed_by_the_page_that_holds() {
        let mut window = Window::open(EMBEDDED);
        window.send(Pointer::RightPress, 40., 100.);
        window.holder.pass_right();
        assert_eq!(window.send(Pointer::RightDrag, 40., 20.), [told("outer", Pointer::RightDrag, 40., 20.)]);
        assert_eq!(window.send(Pointer::RightRelease, 40., 100.), [told("outer", Pointer::RightRelease, 40., 100.)]);
        window.holder.pass_right();
        assert!(!window.holder.holds_right());
    }

    #[test]
    fn a_place_of_an_inner_page_is_told_in_the_points_of_the_page_that_holds_it() {
        let told_out = |source: &str, frame| {
            let window = Window::open(source);
            let stand = window.holder.stand(window.inner[0].2.0, |name| held(&window.inner, name)).unwrap();
            (stand.out(frame), stand)
        };
        assert_eq!(told_out(EMBEDDED, [1., 2., 3., 4.]).0, [11., 52., 3., 4.]);
        let (out, stand) = told_out(r#"ZStack { Media("child").frame(width: 100, height: 100).scale(2) }.frame(width: 200, height: 200)"#, [10., 20., 5., 6.]);
        assert_eq!(out, [20., 40., 10., 12.]);
        assert_eq!(stand.into_page([20., 40.]), Some([10., 20.]));
        let clipped = r#"VStack(spacing: 0) {
            VStack(spacing: 0) { Media("child").frame(width: 200, height: 200) }.frame(width: 200, height: 50, alignment: .top).clip()
            Spacer()
        }.frame(width: 200, height: 200)"#;
        assert_eq!(told_out(clipped, [10., 40., 20., 30.]).0, [10., 40., 20., 10.]);
    }

    #[test]
    fn an_inner_page_that_passes_through_still_takes_what_its_own_inner_page_takes() {
        let window = Window::with(r#"Media("child").frame(width: 200, height: 200)"#, vec![("child", true, page(r#"VStack(spacing: 0) {
            Media("deeper").frame(width: 200, height: 100)
            Spacer()
        }.frame(width: 200, height: 200)"#))]);
        let deeper = vec![("deeper", false, page("Rect()"))];
        let middle = Holder::new(window.inner[0].2.0);
        let holds = |at| middle.takes(at, |name, _| held(&deeper, name));
        assert!(holds(Point { x: 10., y: 10. }));
        assert!(!holds(Point { x: 10., y: 150. }));
    }

    #[test]
    fn a_press_ends_when_its_inner_page_is_taken_away() {
        let mut window = Window::open(EMBEDDED);
        window.send(Pointer::Press, 40., 100.);
        assert_eq!(window.gone(), [
            told("child", Pointer::Lost, 0., 0.), told("child", Pointer::Leave, 30., 50.), told("outer", HOVER, 40., 100.),
        ]);
        assert_eq!(window.send(DRAG, 40., 20.), []);
        assert_eq!(window.send(Pointer::Release, 40., 20.), []);
        assert_eq!(window.send(HOVER, 40., 20.), [told("outer", HOVER, 40., 20.)]);
    }

    #[test]
    fn a_held_press_goes_to_the_page_around_once() {
        let mut window = Window::open(EMBEDDED);
        window.send(Pointer::Press, 40., 100.);
        window.send(DRAG, 40., 20.);
        let child = window.inner[0].2.0;
        let steps = window.holder.hand_on(child);
        assert_eq!(window.named(steps), [
            told("child", Pointer::Cancel, 0., 0.), told("child", Pointer::Leave, 30., 50.),
            told("outer", HOVER, 40., 100.), told("outer", Pointer::Press, 40., 100.), told("outer", DRAG, 40., 20.),
        ]);
        assert_eq!(window.holder.keys_to(), Some(window.page.0));
        assert_eq!(window.holder.hand_on(child), []);
        assert_eq!(window.send(DRAG, 40., 110.), [told("outer", DRAG, 40., 110.)]);
        assert_eq!(window.send(Pointer::Release, 40., 20.), [told("outer", Pointer::Release, 40., 20.)]);
    }

    #[test]
    fn only_the_page_that_holds_a_press_can_hand_it_on() {
        let mut window = Window::open(EMBEDDED);
        let (outer, child) = (window.page.0, window.inner[0].2.0);
        assert_eq!(window.holder.hand_on(child), []);
        window.send(Pointer::Press, 40., 100.);
        assert_eq!(window.holder.hand_on(outer), []);
        assert_eq!(window.holder.hand_on(child + 1000), []);
        assert_eq!(window.send(DRAG, 40., 20.), [told("child", DRAG, 30., -30.)]);
        window.send(Pointer::Release, 40., 20.);
        assert_eq!(window.holder.hand_on(child), []);
        window.send(Pointer::Press, 40., 20.);
        assert_eq!(window.holder.hand_on(child), []);
    }

    fn slide(source: &str, flags: i64, times: &[f64]) -> Window {
        use super::super::{commands, program::command_page};
        use loom_runtime::session::Input::{Bool, Double, Int, List, Text};
        let window = Window::open(&format!("state moved = false\n{source}"));
        let render = |now| {
            let surface = [Int(200), Int(200), Double(now), Int(1), Int(1), Int(flags), Int(0), Int(0)];
            command_page(window.page.0, &[Text("render"), List(&surface), List(&[])]).unwrap();
        };
        render(0.);
        let set = [Int(commands::SET), Int(0), Bool(true)];
        command_page(window.page.0, &[Text("send"), Double(1.), List(&set), Bool(false)]).unwrap();
        times.iter().for_each(|&now| render(now));
        window
    }

    #[test]
    fn a_pointer_in_the_middle_of_an_animated_offset_is_answered_where_the_view_is_drawn() {
        const DRAWS_FRAMES: i64 = 4096;
        let child = r#"Media("child").frame(width: 50, height: 50)"#;
        let moves = r#".offset(x: moved ? 100 : 0).animation(duration: 1, curve: "linear")"#;
        let within = |view: &str| format!(r#"ZStack(alignment: .topLeading) {{ {view} }}.frame(width: 200, height: 200, alignment: .topLeading)"#);
        let itself = within(&format!("{child}{moves}"));
        let above = within(&format!("ZStack {{ {child} }}.frame(width: 50, height: 50){moves}"));
        for source in [&itself, &above] {
            for flags in [0, DRAWS_FRAMES] {
                for (times, left) in [(&[1.][..], 0.), (&[1., 1.5], 50.), (&[1., 1.25, 1.75], 75.), (&[1., 1.5, 2.1], 100.)] {
                    let mut window = slide(source, flags, times);
                    assert_eq!(window.lands(left + 25., 10.), ("child", [25., 10.]), "{source} {flags} {times:?}");
                    for x in [left - 5., left + 55.] {
                        assert_eq!(window.lands(x, 10.).0, "outer", "{source} {flags} {times:?}");
                    }
                }
            }
        }
    }
}
