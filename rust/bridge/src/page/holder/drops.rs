use super::{Held, Holder, Inner, Offer};
use loom_runtime::controls::Point;
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Drag {
    offered: Vec<Inner>,
    taker: Option<Option<Inner>>,
}

impl Holder {
    pub fn drag(&mut self, at: Point, inner: impl Fn(&str) -> Option<Held>) -> Vec<Offer> {
        let mut found: Vec<Inner> = Vec::new();
        loop {
            let unasked = |name: &str| inner(name).filter(|held| found.iter().all(|asked| asked.page != held.page));
            let is_covering = Cell::new(false);
            let Some(held) = self.choose(at, &|name, _| {
                let held = unasked(name)?;
                is_covering.set(!held.passes_through);
                Some(Held { passes_through: false, ..held })
            }) else { break };
            found.push(held);
            if is_covering.get() { break; }
        }
        let offers = found.iter().filter_map(|&held| self.offer(held, at, &inner)).chain([Offer { page: self.page, at }]).collect();
        self.drag.offered = found;
        offers
    }

    pub fn drag_taken(&mut self, page: Option<u64>) -> Option<u64> {
        let old = self.drag.taker;
        let taker = match page {
            Some(page) => Some(self.drag.offered.iter().find(|held| held.page == page).copied()),
            None => old.filter(|taker| taker.is_none_or(|held| self.drag.offered.contains(&held))),
        };
        self.drag.taker = taker;
        old.filter(|&old| taker != Some(old)).map(|old| old.map_or(self.page, |held| held.page))
    }

    pub fn drag_lost(&mut self, inner: impl Fn(&str) -> Option<Held>) -> Option<u64> {
        let held = self.drag.taker??;
        if self.is_shown(held, &inner) {
            return None;
        }
        self.drag.taker = None;
        Some(held.page)
    }

    pub fn drag_ended(&mut self) -> Option<u64> {
        self.drag.taker.take()?.map(|held| held.page)
    }

    pub fn drop_offers(&mut self, at: Point, inner: impl Fn(&str) -> Option<Held>) -> Vec<Offer> {
        let taker = self.drag.taker.take().flatten();
        taker.and_then(|held| self.offer(held, at, &inner)).into_iter().chain([Offer { page: self.page, at }]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::super::state_tests::PointerPage, *};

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
        fn open(source: &str) -> Self {
            let outer = page(source);
            let inner = vec![("lower", false, page("Rect()")), ("upper", true, page("Rect()"))];
            Self { holder: Holder::new(outer.0), page: outer, inner }
        }

        fn name(&self, page: u64) -> &'static str {
            if page == self.page.0 { "outer" } else { self.inner.iter().find(|held| held.2.0 == page).unwrap().0 }
        }

        fn id(&self, name: &str) -> u64 {
            held(&self.inner, name).map_or(self.page.0, |held| held.page)
        }

        fn drag(&mut self, x: f64) -> Vec<&'static str> {
            let inner = &self.inner;
            let offers = self.holder.drag(Point { x, y: 50. }, |name| held(inner, name));
            offers.into_iter().map(|offer| self.name(offer.page)).collect()
        }

        fn taken(&mut self, name: Option<&str>) -> Option<&'static str> {
            let page = name.map(|name| self.id(name));
            let left = self.holder.drag_taken(page);
            left.map(|page| self.name(page))
        }

        fn lands(&mut self, x: f64) -> Vec<&'static str> {
            let inner = &self.inner;
            let offers = self.holder.drop_offers(Point { x, y: 50. }, |name| held(inner, name));
            offers.into_iter().map(|offer| self.name(offer.page)).collect()
        }

        fn lost(&mut self) -> bool {
            let inner = &self.inner;
            self.holder.drag_lost(|name| held(inner, name)).is_some()
        }
    }

    const STACK: &str = r#"ZStack {
        Media("lower").frame(width: 100, height: 200)
        Media("upper").frame(width: 100, height: 200)
    }.frame(width: 200, height: 200, alignment: .leading)"#;

    #[test]
    fn a_drag_is_offered_from_the_front_down_and_last_to_the_outer_page() {
        let mut window = Window::open(STACK);
        assert_eq!(window.drag(50.), ["upper", "lower", "outer"]);
        assert_eq!(window.drag(150.), ["outer"]);
    }

    #[test]
    fn a_drag_that_another_page_takes_leaves_the_one_that_had_it() {
        let mut window = Window::open(STACK);
        window.drag(150.);
        assert_eq!(window.taken(Some("outer")), None);
        window.drag(50.);
        assert_eq!(window.taken(Some("upper")), Some("outer"));
        window.drag(50.);
        assert_eq!(window.taken(Some("upper")), None);
        window.drag(50.);
        assert_eq!(window.taken(Some("lower")), Some("upper"));
        window.drag(150.);
        assert_eq!(window.taken(None), Some("lower"));
        window.drag(150.);
        assert_eq!(window.taken(None), None);
    }

    #[test]
    fn a_drag_nobody_takes_stays_with_the_page_still_under_it() {
        for name in ["lower", "outer"] {
            let mut window = Window::open(STACK);
            window.drag(50.);
            window.taken(Some(name));
            window.drag(50.);
            assert_eq!(window.taken(None), None, "{name}");
            assert_eq!(window.holder.drag_ended(), (name != "outer").then(|| window.id(name)), "{name}");
        }
    }

    #[test]
    fn a_drop_goes_to_the_page_that_has_the_drag_and_then_to_the_outer_one() {
        let mut window = Window::open(STACK);
        window.drag(50.);
        window.taken(Some("lower"));
        assert_eq!(window.lands(50.), ["lower", "outer"]);
        assert_eq!(window.lands(50.), ["outer"]);
    }

    #[test]
    fn an_inner_page_taken_away_in_mid_drag_has_it_no_more() {
        let mut window = Window::open(STACK);
        window.drag(50.);
        window.taken(Some("lower"));
        assert!(!window.lost());
        window.inner.retain(|held| held.0 != "lower");
        assert!(window.lost());
        assert!(!window.lost());
        assert_eq!(window.holder.drag_ended(), None);
    }

    #[test]
    fn a_view_of_the_outer_page_in_front_keeps_a_drag() {
        let source = r#"ZStack {
            Media("lower").frame(width: 200, height: 200)
            Rect().frame(width: 200, height: 200).onTap {}
        }"#;
        assert_eq!(Window::open(source).drag(50.), ["outer"]);
    }
}
