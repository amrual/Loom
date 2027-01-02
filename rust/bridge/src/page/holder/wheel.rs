use super::{Held, Holder, Inner, Pointer, Step, pointer, with};
use loom_runtime::{controls::Point, layout::tree::NIL};

const REST: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Roll {
    Notch,
    Finger,
    Momentum,
    Lift,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    pub page: u64,
    pub at: Point,
}

#[derive(Default)]
pub(super) struct Gesture {
    last: Option<(Point, f64)>,
    offered: Vec<Inner>,
    latched: Option<Inner>,
    took_last: Option<Option<Inner>>,
    outer_took: bool,
    stays_outer: bool,
    touches: bool,
}

pub fn scroll_places(page: u64, at: Point) -> Vec<[f64; 2]> {
    with(page, |page| {
        let container = page.wheel_targets(at, 0., 0., None).ok()?.targets[0]?;
        let view = page.snapshot().ok()?;
        let tree = &view.layout.layout.tree;
        let container = view.layout.element(container as usize)?;
        let above = std::iter::successors(Some(container), |&e| Some(tree.n(e).parent).filter(|&e| e != NIL));
        Some(above.map(|e| { let offset = tree.offset(e); [offset.x, offset.y] }).collect())
    }).unwrap_or_default()
}

pub fn keeps_wheel(page: u64, at: Point, horizontal: bool) -> bool {
    with(page, |page| page.wheel_hit(Some(at), horizontal, false, None).ok()?).is_some()
}

impl Holder {
    pub fn roll(&mut self, roll: Roll, at: Point, by: [f64; 2], now: f64, inner: impl Fn(&str) -> Option<Held>) -> Vec<Offer> {
        if matches!(roll, Roll::Notch | Roll::Finger) {
            self.at = at;
        }
        let goes_on = match roll {
            Roll::Notch => false,
            Roll::Finger => self.gesture.last.is_some_and(|(point, time)| self.gesture.touches || now - time <= REST && (point == at || self.gesture.latched.is_some())),
            Roll::Momentum | Roll::Lift => true,
        };
        if !goes_on {
            self.gesture = Gesture { touches: self.gesture.touches, ..Default::default() };
        }
        let outer = Offer { page: self.page, at };
        match roll {
            Roll::Momentum => match self.gesture.took_last {
                Some(Some(held)) => self.offer(held, at, &inner).into_iter().collect(),
                _ => vec![outer],
            },
            Roll::Lift => {
                let held = self.gesture.took_last.flatten().or(self.gesture.latched);
                let untaken = if self.gesture.took_last.is_none() { &self.gesture.offered[..] } else { &[] };
                let asked = held.as_ref().map_or(untaken, std::slice::from_ref);
                let mut offers: Vec<_> = asked.iter().filter_map(|&held| self.offer(held, at, &inner)).collect();
                if held.is_none() || self.gesture.outer_took || offers.is_empty() {
                    offers.push(outer);
                }
                self.gesture.last = None;
                offers
            }
            Roll::Notch | Roll::Finger => {
                self.gesture.last = Some((at, now));
                let mut chain = if self.gesture.stays_outer { Vec::new() } else { self.wheel_slots(at, by, &inner) };
                let mut is_caught = false;
                if let Some(latched) = self.gesture.latched {
                    match chain.iter().position(|&held| held == latched) {
                        Some(place) => drop(chain.drain(..place)),
                        None if self.is_shown(latched, &inner) => (chain, is_caught) = (vec![latched], true),
                        None => self.gesture.latched = None,
                    }
                }
                let offers = chain.iter().filter_map(|&held| self.offer(held, at, &inner)).chain((!is_caught).then_some(outer)).collect();
                self.gesture.offered = chain;
                offers
            }
        }
    }

    pub fn took(&mut self, page: u64) {
        let held = self.gesture.offered.iter().find(|held| held.page == page).copied();
        match held {
            Some(_) => self.gesture.latched = held,
            None => {
                self.gesture.outer_took = true;
                self.gesture.stays_outer |= self.gesture.latched.is_none();
            }
        }
        self.gesture.took_last = Some(held);
    }

    pub fn rolled(&mut self, gave_outer: bool, inner: impl Fn(&str, Point) -> Option<Held>) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.press.is_some() || self.right.is_some() {
            return steps;
        }
        let (at, old) = (self.at, self.under);
        let target = self.choose(at, &inner);
        self.enter(target, at, &mut steps);
        if target != old {
            steps.push(self.step(target, Pointer::Move { held: false }, at));
        } else if target.is_some() && gave_outer {
            steps.push(self.step(None, Pointer::Move { held: false }, at));
        }
        steps
    }

    pub fn notched(&self, now: f64) -> Option<u64> {
        let (_, time) = self.gesture.last?;
        self.gesture.took_last.flatten().filter(|_| now - time <= REST).map(|held| held.page)
    }

    pub fn sweeping(&self) -> Option<u64> {
        let (at, _) = self.gesture.last?;
        self.gesture.latched.filter(|_| at == self.at).map(|held| held.page)
    }

    pub fn rolled_at(&self) -> Option<Point> {
        self.gesture.last.map(|(at, _)| at)
    }

    pub fn touch_rolling(&mut self, touches: bool) {
        self.gesture.touches = touches;
    }

    pub fn stop_rolling(&mut self) {
        self.gesture = Gesture::default();
    }

    pub(super) fn offer(&self, held: Inner, at: Point, inner: &impl Fn(&str) -> Option<Held>) -> Option<Offer> {
        if !self.is_shown(held, inner) {
            return None;
        }
        Some(Offer { page: held.page, at: self.local(held, at)? })
    }

    fn wheel_slots(&self, at: Point, by: [f64; 2], inner: &impl Fn(&str) -> Option<Held>) -> Vec<Inner> {
        let Some((handler, swallower)) = with(self.page, |page| {
            let targets = page.wheel_targets(at, by[0], by[1], None).ok()?.targets;
            let items = page.snapshot().ok()?.session.instances();
            Some((targets[1].and_then(|at| items.get(at as usize)).map(|item| item.identity), targets[2]))
        }) else { return Vec::new() };
        let mut found: Vec<Inner> = Vec::new();
        loop {
            let unasked = |name: &str| inner(name).filter(|held| found.iter().all(|asked| asked.page != held.page));
            let Some(held) = self.choose(at, &|name: &str, _| unasked(name)) else { break };
            let hears = with(self.page, |page| {
                let targets = pointer::targets(page, at, handler, &[])?;
                let slot = targets.children.iter().find(|slot| slot.id == held.media)?;
                let items = page.snapshot().ok()?.session.instances();
                let mut above = std::iter::successors(Some(slot.hit.instance), |&at| items.get(at as usize)?.parent);
                Some(slot.wheel && swallower.is_none_or(|swallower| above.any(|at| at == swallower)))
            });
            if hears != Some(true) { break }
            let passes_through = super::inner_slots(self.page).iter().find(|slot| slot.media == held.media)
                .and_then(|slot| inner(&slot.name)).is_some_and(|held| held.passes_through);
            found.push(held);
            if !passes_through { break }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::{super::super::state_tests::PointerPage, super::Pointer, *};

    const DOWN: [f64; 2] = [0., -10.];
    const ACROSS: [f64; 2] = [-10., 0.];
    const STACK: &str = r#"ZStack {
        Media("lower").frame(width: 200, height: 200)
        Media("upper").frame(width: 200, height: 200)
    }"#;

    struct Window {
        page: PointerPage,
        holder: Holder,
        inner: Vec<(&'static str, bool, PointerPage)>,
    }

    fn page(source: &str) -> PointerPage {
        PointerPage::at_size(source, 0, [200, 200], 1., 0)
    }

    fn held(inner: &[(&str, bool, PointerPage)], name: &str) -> Option<Held> {
        inner.iter().find(|held| held.0 == name).map(|held| Held { page: held.2.0, passes_through: held.1, asks: false })
    }

    impl Window {
        fn open(source: &str, upper_passes_through: bool) -> Self {
            let outer = page(source);
            let inner = vec![("lower", false, page("Rect()")), ("upper", upper_passes_through, page("Rect().onTap {}"))];
            Self { holder: Holder::new(outer.0), page: outer, inner }
        }

        fn name(&self, page: u64) -> &'static str {
            if page == self.page.0 { "outer" } else { self.inner.iter().find(|held| held.2.0 == page).unwrap().0 }
        }

        fn id(&self, name: &str) -> u64 {
            held(&self.inner, name).map_or(self.page.0, |held| held.page)
        }

        fn roll(&mut self, roll: Roll, x: f64, by: [f64; 2], now: f64) -> Vec<&'static str> {
            let inner = &self.inner;
            let offers = self.holder.roll(roll, Point { x, y: 50. }, by, now, |name| held(inner, name));
            offers.into_iter().map(|offer| self.name(offer.page)).collect()
        }

        fn takes(&mut self, name: &str) {
            let page = self.id(name);
            self.holder.took(page);
        }

        fn rolled(&mut self, gave_outer: bool) -> Vec<(&'static str, Pointer)> {
            let inner = &self.inner;
            let steps = self.holder.rolled(gave_outer, |name, _| held(inner, name));
            steps.into_iter().map(|step| (self.name(step.page), step.pointer)).collect()
        }
    }

    #[test]
    fn a_wheel_is_offered_from_the_front_down_and_last_to_the_outer_page() {
        assert_eq!(Window::open(STACK, true).roll(Roll::Finger, 50., DOWN, 1.), ["upper", "lower", "outer"]);
        assert_eq!(Window::open(STACK, false).roll(Roll::Finger, 50., DOWN, 1.), ["upper", "outer"]);
    }

    #[test]
    fn an_inner_page_gets_the_wheel_at_its_own_point() {
        let source = r#"VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40)
            Media("lower").padding(10).frame(width: 200, height: 160)
        }"#;
        let mut window = Window::open(source, false);
        let inner = &window.inner;
        let offers = window.holder.roll(Roll::Notch, Point { x: 30., y: 60. }, DOWN, 1., |name| held(inner, name));
        assert_eq!(offers[0].at, Point { x: 20., y: 10. });
        assert_eq!(offers[1].at, Point { x: 30., y: 60. });
    }

    #[test]
    fn a_page_that_took_a_gesture_is_asked_first_until_it_ends() {
        for (roll, x, now, first) in [
            (Roll::Finger, 50., 1.25, "lower"), (Roll::Finger, 50., 1.3, "upper"), (Roll::Finger, 60., 1.1, "lower"), (Roll::Notch, 50., 1.1, "upper"),
        ] {
            let mut window = Window::open(STACK, true);
            window.roll(Roll::Finger, 50., DOWN, 1.);
            window.takes("lower");
            assert_eq!(window.roll(roll, x, DOWN, now)[0], first, "{roll:?} {x} {now}");
        }
        let mut window = Window::open(STACK, true);
        window.roll(Roll::Finger, 50., DOWN, 1.);
        window.takes("lower");
        window.roll(Roll::Finger, 50., DOWN, 1.1);
        window.takes("outer");
        assert_eq!(window.roll(Roll::Finger, 50., DOWN, 1.2), ["lower", "outer"]);
    }

    #[test]
    fn momentum_and_a_lift_go_to_the_page_that_took_the_wheel_wherever_the_pointer_is() {
        let mut window = Window::open(STACK, true);
        window.roll(Roll::Finger, 50., DOWN, 1.);
        window.takes("lower");
        assert_eq!(window.roll(Roll::Lift, 50., [0.; 2], 1.1), ["lower"]);
        assert_eq!(window.roll(Roll::Momentum, 250., DOWN, 5.), ["lower"]);
        window.roll(Roll::Finger, 50., DOWN, 6.);
        window.takes("outer");
        assert_eq!(window.roll(Roll::Lift, 50., [0.; 2], 6.1), ["outer"]);
        assert_eq!(window.roll(Roll::Momentum, 50., DOWN, 6.2), ["outer"]);
        window.holder.stop_rolling();
        assert_eq!(window.roll(Roll::Momentum, 50., DOWN, 6.3), ["outer"]);
    }

    #[test]
    fn a_page_taken_away_during_a_gesture_gets_nothing_more() {
        let mut window = Window::open(STACK, true);
        window.roll(Roll::Finger, 50., DOWN, 1.);
        window.takes("lower");
        window.inner.retain(|held| held.0 != "lower");
        assert_eq!(window.roll(Roll::Momentum, 50., DOWN, 1.1), Vec::<&str>::new());
        assert_eq!(window.roll(Roll::Lift, 50., [0.; 2], 1.1), ["outer"]);
        assert_eq!(window.roll(Roll::Finger, 50., DOWN, 1.2), ["upper", "outer"]);
    }

    #[test]
    fn a_gesture_of_the_outer_page_stays_with_it() {
        for by in [ACROSS, DOWN] {
            let mut window = Window::open(STACK, true);
            window.roll(Roll::Finger, 50., by, 1.);
            window.takes("outer");
            assert_eq!(window.roll(Roll::Finger, 50., by, 1.1), ["outer"], "{by:?}");
            assert_eq!(window.roll(Roll::Finger, 50., by, 1.5), ["upper", "lower", "outer"], "{by:?}");
            window.takes("outer");
            assert_eq!(window.roll(Roll::Finger, 60., by, 1.6), ["upper", "lower", "outer"], "{by:?}");
        }
    }

    #[test]
    fn a_finger_on_the_glass_keeps_its_gesture_through_a_pause_and_a_move() {
        let mut window = Window::open(STACK, true);
        window.roll(Roll::Finger, 50., DOWN, 1.);
        window.takes("outer");
        window.holder.touch_rolling(true);
        assert_eq!(window.roll(Roll::Finger, 60., DOWN, 5.), ["outer"]);
        window.roll(Roll::Lift, 60., [0.; 2], 5.1);
        assert_eq!(window.roll(Roll::Finger, 60., DOWN, 5.2), ["upper", "lower", "outer"]);
    }

    #[test]
    fn a_view_in_front_that_scrolls_or_swallows_the_wheel_keeps_it_from_an_inner_page() {
        for (front, heard) in [
            (r#"ScrollView { Rect().fill("none").frame(width: 200, height: 900) }"#, false),
            (r#"Rect().fill("none").swallowsScroll()"#, false),
            (r#"Rect().fill("none")"#, true),
        ] {
            let source = format!(r#"ZStack {{
                Media("lower").frame(width: 200, height: 200)
                {front}
            }}"#);
            let offers = Window::open(&source, false).roll(Roll::Finger, 50., DOWN, 1.);
            assert_eq!(offers.len() == 2, heard, "{front} {offers:?}");
        }
    }

    #[test]
    fn the_pointer_is_over_the_inner_page_again_after_a_wheel() {
        let mut window = Window::open(STACK, false);
        window.roll(Roll::Finger, 50., DOWN, 1.);
        assert_eq!(window.rolled(true), [("outer", Pointer::Move { held: false }), ("upper", Pointer::Move { held: false })]);
        assert_eq!(window.rolled(true), [("outer", Pointer::Move { held: false })]);
        assert_eq!(window.rolled(false), []);
        window.inner[1].0 = "gone";
        window.roll(Roll::Finger, 50., DOWN, 1.1);
        assert_eq!(window.rolled(true), [("gone", Pointer::Leave), ("outer", Pointer::Move { held: false }), ("lower", Pointer::Move { held: false })]);
    }
}
