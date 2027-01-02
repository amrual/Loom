use super::*;

const FILLS: f64 = f64::MAX;

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(x, y, width, height)
}

fn insets(top: f64, leading: f64, bottom: f64, trailing: f64) -> Insets {
    Insets { top, leading, bottom, trailing }
}

struct Scene {
    split: Split,
    host: Host,
    insets: Vec<Option<Insets>>,
    names: u64,
}

impl Scene {
    fn new(width: f64) -> Self {
        let host = Host {
            size: Size { width, height: 600. },
            changes: true,
            has_window: true,
            is_shown: true,
            ..Host::default()
        };
        let mut scene = Self { split: Split::default(), host, insets: Vec::new(), names: 0 };
        scene.split.set_host(host);
        scene
    }

    fn dual(width: f64, list: f64) -> Self {
        let mut scene = Self::new(width);
        scene.split.set_range(Mode::Dual, Proportion { min: 650., max: 1250. });
        scene.split.set_mode(Mode::Dual);
        scene.add(list, list);
        scene.add(380., FILLS);
        scene.layout();
        scene.steps();
        scene
    }

    fn change(&mut self, change: impl FnOnce(&mut Host)) {
        change(&mut self.host);
        self.split.set_host(self.host);
    }

    fn add(&mut self, min: f64, max: f64) -> u64 {
        self.insets.push(Some(Insets::default()));
        self.insert(self.insets.len() - 1, min, max)
    }

    fn name(&mut self) -> u64 {
        self.names += 1;
        self.names
    }

    fn insert(&mut self, index: usize, min: f64, max: f64) -> u64 {
        let pane = self.name();
        self.split.insert(pane, index, Proportion { min, max }, Rect::ZERO);
        pane
    }

    fn rail(&mut self, width: f64, collapsed_width: f64, trails: bool) -> u64 {
        self.insets.insert(0, Some(Insets::default()));
        let pane = self.insert(0, width, width);
        self.accessory(Accessory { pane, trails, collapsed_width }, width);
        pane
    }

    fn accessory(&mut self, accessory: Accessory, width: f64) {
        let proportion = Some(Proportion { min: width, max: width });
        self.tell(Ask::Pane { pane: accessory.pane, proportion, accessory: Some(accessory) });
    }

    fn lose(&mut self, pane: u64) {
        let live: Vec<_> = self.split.panes.iter().map(|item| item.insets.filter(|_| item.id != pane)).collect();
        self.split.tell(self.host, Ask::Look, &live);
    }

    fn layout(&mut self) {
        self.split.set_host(self.host);
        self.split.follow_width();
        self.split.follow_panes();
        self.split.arrange(&self.insets);
    }

    fn steps(&mut self) -> Vec<Step> {
        std::iter::from_fn(|| self.split.next_step()).collect()
    }

    fn frame(&self, index: usize) -> Rect {
        self.split.place(index).frame
    }

    fn slot(&self) -> (f64, f64) {
        let place = self.split.place(self.insets.len() - 1);
        (place.leading, place.trailing)
    }

    fn after(&mut self, seconds: f64) -> Vec<Step> {
        self.change(|host| host.now += seconds);
        self.split.step();
        self.steps()
    }

    fn show(&mut self, pane: Option<u64>, animated: bool, docked: Docked) -> Vec<Step> {
        let request = Request { pane, width: 300., content_minimum: 380., animated, floats: false, is_pop: false };
        self.split.request(request, docked);
        self.steps()
    }

    fn dock(&mut self) -> Rect {
        let size = self.host.size;
        self.split.dock(TrailingHost { size, top: 0., insets: Insets::default(), is_split: true })
    }

    fn fold(&mut self, folds: bool, list: f64) {
        self.split.slide(true, true);
        self.change(|host| host.folds = folds);
        self.split.fold();
        let pane = self.split.panes[0].id;
        self.split.set_proportion(pane, Proportion { min: list, max: list });
        self.layout();
        self.split.begin_slide();
        self.steps();
    }

    fn drag(&mut self, begins: bool, x: f64) -> Dragged {
        self.split.drag(Drag { begins, grab: Point { x: 5., y: 100. }, moved: Point { x, y: 0. } }, true)
    }
}

const VISIBLE: Docked = Docked { is_covered: false, has_current: true, sees_current: true };

fn next(width: f64, from: Mode, change: impl FnOnce(&mut Scene)) -> (Mode, Option<bool>) {
    let mut scene = Scene::new(width);
    scene.split.set_range(Mode::Dual, Proportion { min: 650., max: 1250. });
    scene.split.set_mode(from);
    change(&mut scene);
    scene.split.set_host(scene.host);
    scene.split.next_mode()
}

fn triple(scene: &mut Scene) {
    scene.split.set_range(Mode::Triple, Proportion { min: 1250., max: FILLS });
}

#[test]
fn the_width_chooses_how_many_panes_are_shown() {
    assert_eq!(next(1000., Mode::Dual, triple).0, Mode::Dual);
    assert_eq!(next(1400., Mode::Dual, triple).0, Mode::Triple);
    assert_eq!(next(1400., Mode::Dual, |_| {}).0, Mode::Dual, "a third pane needs its own proportion");
    assert_eq!(next(650., Mode::Dual, |_| {}).0, Mode::Dual);
    assert_eq!(next(649., Mode::Dual, |_| {}).0, Mode::Minimized);
    assert_eq!(next(649., Mode::Dual, |scene| scene.host.hides_list = true).0, Mode::Single);
}

#[test]
fn resizing_then_hiding_the_list_clears_automatic_collapse() {
    let mut scene = Scene::new(1000.);
    scene.split.set_range(Mode::Dual, Proportion { min: 650., max: 1250. });
    triple(&mut scene);
    for (width, hidden, mode, automatic) in [
        (1000., false, Mode::Dual, false),
        (1400., false, Mode::Triple, false),
        (500., false, Mode::Minimized, true),
        (500., true, Mode::Single, false),
    ] {
        scene.host.size.width = width;
        scene.host.hides_list = hidden;
        scene.layout();
        assert_eq!((scene.split.mode(), scene.split.is_automatic()), (mode, automatic));
    }
}

#[test]
fn a_collapse_by_width_is_reported_once_and_undone_with_the_width() {
    assert_eq!(next(500., Mode::Dual, |_| {}).1, Some(true));
    assert_eq!(next(500., Mode::Minimized, |_| {}).1, None);
    assert_eq!(next(1000., Mode::Minimized, |_| {}).1, Some(false));
    assert_eq!(next(500., Mode::Dual, |scene| scene.host.hides_list = true).1, Some(false));
}

#[test]
fn a_forced_collapse_and_a_frozen_split_ignore_the_width() {
    assert_eq!(next(1000., Mode::Dual, |scene| scene.host.folds = true), (Mode::Minimized, None));
    assert_eq!(next(400., Mode::Dual, |scene| scene.host.changes = false).0, Mode::Dual);
    let cleared = |scene: &mut Scene| scene.split.set_range(Mode::Dual, Proportion::default());
    assert_eq!(next(400., Mode::Single, cleared).0, Mode::Single, "without a proportion the state stays");
    assert_eq!(next(400., Mode::Dual, cleared).0, Mode::Dual);
}

#[test]
fn the_mode_is_told_once_and_again_when_the_app_asks() {
    let mut scene = Scene::dual(1000., 300.);
    scene.host.size.width = 500.;
    scene.layout();
    assert_eq!((scene.split.mode(), scene.split.is_automatic()), (Mode::Minimized, true));
    assert_eq!(scene.steps(), [Step::Notice]);
    scene.layout();
    assert_eq!(scene.steps(), []);
    scene.host.size.width = 1000.;
    scene.layout();
    assert_eq!((scene.split.mode(), scene.split.is_automatic()), (Mode::Dual, false));
    scene.steps();
    for (folds, first) in [(false, vec![Step::Layout]), (true, vec![Step::Notice, Step::Layout])] {
        scene.change(|host| host.folds = folds);
        scene.split.fold();
        assert_eq!(scene.steps(), first);
        scene.layout();
        assert_eq!(scene.steps(), [Step::Notice], "a fold is told again once the panes have their new widths");
    }
    scene.change(|host| host.folds = false);
    scene.split.fold();
    scene.layout();
    assert_eq!(scene.steps(), [Step::Notice, Step::Layout], "an expansion is told once");
}

#[test]
fn the_rail_shrinks_with_the_list_and_takes_its_width_along() {
    let mut scene = Scene::new(1000.);
    scene.add(50., 50.);
    scene.add(300., 300.);
    scene.add(380., FILLS);
    assert!(!scene.split.has_accessory());
    let rail = scene.rail(90., 56., false);
    scene.insets[1] = None;
    scene.layout();
    assert!(scene.split.has_accessory());
    assert_eq!([false, true].map(|collapsed| scene.split.accessory_width(collapsed)), [90., 56.]);
    assert_eq!(scene.split.current_accessory_width(), 90.);
    scene.split.set_mode(Mode::Minimized);
    assert_eq!(scene.split.current_accessory_width(), 56.);
    scene.split.remove(rail);
    assert_eq!((scene.split.has_accessory(), scene.split.accessory_width(true)), (false, 0.));
}

#[test]
fn a_gone_pane_gives_its_width_back_before_the_mode_is_chosen() {
    let mut scene = Scene::new(700.);
    scene.split.set_range(Mode::Dual, Proportion { min: 650., max: 1250. });
    let rail = scene.rail(90., 56., true);
    scene.add(380., FILLS);
    scene.layout();
    assert_eq!((scene.split.mode(), scene.split.current_accessory_width()), (Mode::Minimized, 56.));
    scene.lose(rail);
    scene.insets[0] = None;
    assert_eq!((scene.split.has_accessory(), scene.split.current_accessory_width()), (false, 0.));
    assert_eq!(scene.split.folds_at(100.), None, "its side still counts, its width doesn't");
    assert_eq!(scene.split.folds_at(100.5), Some(false));
    assert_eq!(scene.split.draw().map(|drawing| drawing.panes.len()), Some(1));
    scene.layout();
    assert_eq!((scene.split.mode(), scene.slot()), (Mode::Dual, (0., 0.)));
}

#[test]
fn the_divider_belongs_to_the_first_pane_that_can_resize() {
    let mut scene = Scene::new(1000.);
    scene.split.set_mode(Mode::Dual);
    scene.layout();
    assert_eq!((scene.split.handle(), scene.split.has_content()), (Rect::ZERO, false), "a split without panes");
    scene.rail(70., 70., false);
    scene.layout();
    assert_eq!(scene.split.handle(), Rect::ZERO);
    scene.add(380., FILLS);
    scene.layout();
    assert_eq!(scene.split.handle(), Rect::ZERO, "the last pane takes what is left");
    scene.insets.extend([Some(Insets::default()); 2]);
    scene.insert(1, 50., 50.);
    scene.insert(2, 300., 300.);
    scene.insets[1] = None;
    scene.layout();
    assert_eq!(scene.split.handle(), rect(365., 0., 10., 600.));
}

#[test]
fn the_last_pane_fills_the_split_behind_the_others() {
    let mut scene = Scene::new(1000.);
    scene.split.set_mode(Mode::Dual);
    scene.rail(70., 70., false);
    scene.add(300., 300.);
    scene.add(380., FILLS);
    scene.insets[2] = Some(insets(10., 0., 5., 0.));
    scene.layout();
    let frames = [rect(0., 0., 70., 600.), rect(70., 0., 300., 600.), rect(0., 10., 1000., 585.)];
    assert_eq!([0, 1, 2].map(|index| scene.frame(index)), frames);
    assert_eq!(scene.split.handle(), rect(365., 0., 10., 600.));
    assert_eq!(scene.slot(), (370., 0.));
    assert_eq!((scene.split.columns.end, scene.split.columns.available), (1000., 630.));
    assert!(scene.split.can_show_trailing(250., 380.) && !scene.split.can_show_trailing(251., 380.));
}

#[test]
fn the_measures_of_the_content_stay_while_it_is_gone() {
    let mut scene = Scene::dual(1000., 300.);
    let chat = scene.split.panes[1].id;
    scene.lose(chat);
    assert!(!scene.split.has_content());
    scene.insets[1] = None;
    scene.host.size.width = 1400.;
    scene.layout();
    assert_eq!((scene.split.has_content(), scene.frame(1)), (false, rect(0., 0., 1000., 600.)));
    assert!(scene.split.can_show_trailing(320., 380.) && !scene.split.can_show_trailing(321., 380.));
}

#[test]
fn a_list_on_the_right_takes_its_width_from_the_end() {
    for (list_trails, right_to_left, height) in [(true, false, 600.), (false, true, 600.), (false, true, 300.)] {
        let mut scene = Scene::dual(1000., 300.);
        scene.change(|host| {
            host.size.height = height;
            host.list_trails = list_trails;
            host.right_to_left = right_to_left;
        });
        scene.layout();
        assert!(scene.split.list_on_right());
        assert_eq!(scene.frame(0), rect(700., 0., 300., height));
        assert_eq!(scene.split.handle().mid_x(), 700.);
        assert_eq!(scene.slot(), (0., 300.));
    }
    let mut scene = Scene::dual(1000., 300.);
    scene.change(|host| (host.list_trails, host.right_to_left) = (true, true));
    scene.layout();
    assert!(!scene.split.list_on_right());
    assert_eq!(scene.frame(0).min_x(), 0.);
}

#[test]
fn the_rail_sits_beside_the_list_and_keeps_its_insets() {
    let mut scene = Scene::dual(1000., 300.);
    let pane = scene.rail(90., 56., false);
    scene.insets[0] = Some(insets(8., 8., 8., 0.));
    scene.layout();
    assert_eq!(scene.frame(0), rect(8., 8., 82., 584.));
    assert_eq!(scene.frame(1).min_x(), 90.);
    assert!(!scene.split.place(0).has_slot && scene.split.place(1).has_slot);
    scene.accessory(Accessory { pane, trails: true, collapsed_width: 56. }, 90.);
    scene.layout();
    assert_eq!([scene.frame(0).min_x(), scene.frame(1).min_x()], [308., 0.]);
    scene.change(|host| host.list_trails = true);
    scene.layout();
    assert_eq!([scene.frame(0).min_x(), scene.frame(1).min_x()], [918., 610.]);
    scene.accessory(Accessory { pane, trails: false, collapsed_width: 56. }, 90.);
    scene.layout();
    assert_eq!([scene.frame(0).min_x(), scene.frame(1).min_x()], [618., 700.]);
    scene.change(|host| (host.list_trails, host.folds) = (false, true));
    let list = scene.split.panes[1].id;
    scene.split.set_proportion(list, Proportion { min: 90., max: 90. });
    scene.layout();
    assert_eq!(scene.frame(0), rect(8., 8., 48., 584.));
    assert_eq!(scene.slot().0, 146.);
}

#[test]
fn a_list_leaves_room_for_the_content_unless_it_is_collapsed() {
    let mut scene = Scene::dual(700., 500.);
    assert_eq!(scene.frame(0).width(), 350.);
    scene.split.tokens_mut().set("splitContentMinimum", 420.);
    scene.layout();
    assert_eq!(scene.frame(0).width(), 280.);
    let scene = Scene::dual(400., 90.);
    assert_eq!((scene.split.mode(), scene.frame(0).width()), (Mode::Minimized, 90.));
}

#[test]
fn without_a_divider_there_is_no_handle_and_a_gone_pane_takes_no_room() {
    let mut scene = Scene::new(1000.);
    for (min, max) in [(200., 200.), (300., 300.), (380., FILLS)] {
        scene.add(min, max);
    }
    scene.insets[0] = None;
    scene.layout();
    assert_eq!(scene.split.handle(), Rect::ZERO);
    assert_eq!(scene.frame(1).min_x(), 0.);
    assert_eq!(scene.slot(), (300., 0.));
    assert_eq!(scene.split.draw().map(|drawing| (drawing.panes.len(), drawing.handle)), Some((2, None)));
}

#[test]
fn a_skin_sets_every_measure_and_a_new_skin_starts_from_the_defaults() {
    let mut tokens = Tokens::default();
    let names = ["splitContentMinimum", "splitHandleWidth", "splitOverlayInset", "splitParallax", "other"];
    names.iter().for_each(|name| tokens.set(name, 16.));
    let more = ["navigationCornerRadius", "splitDim", "splitCollapseWidth", "splitSlide", "splitReplace"];
    more.iter().for_each(|name| tokens.set(name, 32.));
    let expected = Tokens {
        content_minimum: 16.,
        handle_width: 16.,
        overlay_inset: 16.,
        parallax: 0.16,
        corner: 32.,
        dim: 0.32,
        collapse_width: 32.,
        slide: 0.032,
        replace: 0.032,
    };
    assert_eq!(tokens, expected);
    let mut scene = Scene::dual(1000., 300.);
    *scene.split.tokens_mut() = tokens;
    scene.layout();
    assert_eq!(scene.split.handle().width(), 16.);
    *scene.split.tokens_mut() = Tokens::default();
    scene.layout();
    assert_eq!(scene.split.handle().width(), 10.);
}

#[test]
fn a_drag_starts_beyond_the_threshold_and_then_accepts_every_point() {
    let mut scene = Scene::dual(1000., 300.);
    assert!(!scene.split.release());
    assert_eq!(scene.drag(false, 40.), Dragged::default(), "a move without a press does nothing");
    let moves = [(true, 0., false), (false, 5., false), (false, -5.5, true), (false, 0., true)];
    for (begins, x, resizes) in moves {
        assert_eq!(scene.drag(begins, x), Dragged { is_held: true, resizes, x: 300. + x }, "{x}");
    }
    assert_eq!(scene.steps(), [Step::EndResize, Step::BeginResize, Step::BeginResize]);
    assert!(scene.split.release());
    assert_eq!(scene.steps(), [Step::EndResize]);
    assert!(!scene.drag(true, -200.).resizes, "the next press measures from its own point");
    let up = Drag { begins: false, grab: Point { x: 5., y: 100. }, moved: Point { x: -200., y: 6. } };
    assert!(scene.split.drag(up, true).resizes);
    assert_eq!(scene.split.drag(up, false), Dragged::default(), "an app that forbids it stops the drag");
}

#[test]
fn a_place_is_told_from_the_side_of_the_list() {
    let mut scene = Scene::dual(1000., 300.);
    assert_eq!(scene.split.resize_x(640.), 640.);
    scene.rail(90., 56., false);
    assert_eq!(scene.split.resize_x(640.), 640.);
    scene.change(|host| host.list_trails = true);
    assert_eq!(scene.split.resize_x(640.), 360.);
}

#[test]
fn opted_in_drags_tell_the_list_width_but_fold_at_the_pointer() {
    let minimums = Some(ColumnMinimums { list: 300., content: 380. });
    let resize = Act::Resize;
    for (width, limits, rail, collapsed, pointer, expected) in [
        (1000., None, false, false, 420.5, vec![resize(420.5)]),
        (1000., minimums, false, false, 420.5, vec![resize(421.)]),
        (650., minimums, false, false, 600., vec![resize(270.)]),
        (1000., minimums, true, false, 489.5, vec![resize(421.)]),
        (1000., minimums, true, false, 250., vec![resize(530.)]),
        (1000., minimums, true, false, 810., vec![resize(300.), Act::Fold(true)]),
        (1000., minimums, true, true, 800., vec![Act::Fold(false)]),
    ] {
        let mut scene = Scene::dual(width, 300.);
        if rail {
            scene.rail(90., 56., false);
        }
        scene.change(|host| {
            host.column_minimums = limits;
            host.right_to_left = rail;
            host.folds = collapsed;
        });
        scene.lay_out();
        let grab = Point { x: 5., y: 100. };
        scene.tell(Ask::Drag(Drag { begins: true, grab, ..Drag::default() }, true));
        let moved = Point { x: pointer - (scene.split.handle().min_x() + grab.x), y: -13. };
        let acts = scene.tell(Ask::Drag(Drag { moved, ..Drag::default() }, true));
        let resize_and_fold: Vec<_> =
            acts.into_iter().filter(|act| matches!(act, Act::Resize(_) | Act::Fold(_))).collect();
        assert_eq!(resize_and_fold, expected, "{width} {rail} {collapsed} {pointer}");
    }
}

#[test]
fn the_resize_cursor_keeps_its_direction_and_reserves_the_content_minimum() {
    for (trails, rtl) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut scene = Scene::dual(1000., 300.);
        scene.change(|host| {
            host.list_trails = trails;
            host.right_to_left = rtl;
        });
        let on_right = trails != rtl;
        let cursor = |scene: &Scene, logical_x| {
            let x = if on_right { 1000. - logical_x } else { logical_x };
            scene.split.resize_cursor(scene.split.resize_x(x))
        };
        assert_eq!(cursor(&scene, 620.), (true, !on_right));
        scene.change(|host| host.column_minimums = Some(ColumnMinimums { list: 300., content: 380. }));
        assert_eq!(cursor(&scene, 619.5), (true, !on_right));
        assert_eq!(cursor(&scene, 620.), (false, !on_right));
        assert_eq!(cursor(&scene, 620.5), (false, !on_right));
        scene.split.set_mode(Mode::Minimized);
        assert_eq!(cursor(&scene, 619.5), (true, on_right));
        scene.change(|host| host.folds = true);
        assert_eq!(cursor(&scene, 619.5), (false, on_right));
        scene.change(|host| host.column_minimums = None);
        assert_eq!(cursor(&scene, 620.), (true, on_right));
    }
}

fn folds_at(x: f64, mode: Mode, host: Host, rail: Option<(bool, f64, f64)>) -> Option<bool> {
    let mut scene = Scene::dual(1000., 300.);
    scene.change(|own| (own.list_trails, own.right_to_left) = (host.list_trails, host.right_to_left));
    scene.split.tokens_mut().collapse_width = 200.;
    if let Some((trails, width, collapsed)) = rail {
        scene.rail(width, collapsed, trails);
    }
    scene.split.set_mode(mode);
    scene.split.folds_at(x)
}

#[test]
fn the_list_folds_and_comes_back_at_the_same_point() {
    let (host, steady) = (Host::default(), Some((false, 70., 70.)));
    assert_eq!(folds_at(201., Mode::Dual, host, None), None);
    assert_eq!(folds_at(200., Mode::Dual, host, None), Some(true));
    assert_eq!(folds_at(200., Mode::Minimized, host, None), Some(false));
    assert_eq!(folds_at(199., Mode::Minimized, host, None), None);
    assert_eq!(folds_at(270., Mode::Dual, host, steady), Some(true));
    assert_eq!(folds_at(269., Mode::Minimized, host, steady), None);
    assert_eq!(folds_at(270., Mode::Minimized, host, steady), Some(false));
}

#[test]
fn other_sides_come_back_only_beyond_the_threshold_and_skip_the_rail() {
    let trails = Host { list_trails: true, ..Host::default() };
    let right_to_left = Host { right_to_left: true, ..Host::default() };
    for (host, rail) in [(trails, None), (right_to_left, None), (Host::default(), Some((true, 0., 0.)))] {
        assert_eq!(folds_at(200., Mode::Minimized, host, rail), None);
        assert_eq!(folds_at(200.5, Mode::Minimized, host, rail), Some(false));
    }
    let (host, shrinks) = (Host::default(), Some((false, 70., 40.)));
    assert_eq!(folds_at(270., Mode::Single, host, shrinks), Some(true));
    assert_eq!(folds_at(271., Mode::Triple, host, Some((false, 40., 70.))), None);
    assert_eq!(folds_at(270., Mode::Minimized, host, shrinks), None);
    assert_eq!(folds_at(271., Mode::Minimized, host, shrinks), Some(false));
}

#[test]
fn a_tween_runs_from_the_start_value_and_ends_once() {
    let tween =
        |duration| Tween { duration, start: 50., from: 100., to: 300., curve: TimingCurve::new([0., 0., 1., 1.]) };
    assert_eq!(tween(0.2).value(49.), (100., false));
    let (value, ends) = tween(0.2).value(50.1);
    assert!((value - 200.).abs() < 0.5 && !ends);
    assert_eq!(tween(0.2).value(51.), (300., true));
    assert_eq!(tween(0.).value(50.), (300., true), "a skin without motion arrives at once");
}

fn reference([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    let axis = |t: f64, a: f64, b: f64| 3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t;
    let (mut low, mut high) = (0., 1.);
    for _ in 0..60 {
        let middle = (low + high) / 2.;
        if axis(middle, x1, x2) < x { low = middle } else { high = middle }
    }
    axis(low, y1, y2)
}

#[test]
fn a_curve_follows_its_control_points() {
    for points in [[0., 0., 0.58, 1.], [0.25, 0.1, 0.25, 1.], [0.42, 0., 1., 1.], [0., 0., 1., 1.], [1., 0., 0., 1.]] {
        let curve = TimingCurve::new(points);
        assert_eq!([0., 1.].map(|x| curve.value(x)), [0., 1.]);
        for x in (1..20).map(|step| f64::from(step) / 20.) {
            assert!((curve.value(x) - reference(points, x)).abs() < 1e-4, "{points:?} at {x}");
        }
    }
}

#[test]
fn every_motion_has_its_own_curve() {
    let progress = |step: i32| f64::from(step) / 10.;
    let mut scene = Scene::dual(1400., 300.);
    let [first, second] = [(); 2].map(|()| scene.name());
    scene.show(Some(first), true, Docked::default());
    scene.layout();
    for step in 1..=10 {
        scene.after(0.02);
        let shown = 300. * reference([0., 0., 0.58, 1.], progress(step));
        assert!((scene.slot().1 - shown).abs() < 1e-6, "the side pane at {step}");
    }
    scene.show(Some(second), true, VISIBLE);
    scene.layout();
    scene.split.replace();
    for step in 1..=10 {
        scene.after(0.035);
        let left = 300. * (1. - reference([0.25, 0.1, 0.25, 1.], progress(step)));
        assert!((scene.split.shift(second, 300.) - left).abs() < 1e-6, "the replacement at {step}");
    }
    scene.show(None, false, VISIBLE);
    scene.layout();
    scene.fold(true, 90.);
    scene.after(0.);
    for step in 0..=10 {
        scene.after(if step == 0 { 0. } else { 0.02 });
        let seam = 300. - 210. * reference([0.42, 0., 0.58, 1.], progress(step));
        assert!((scene.slot().0 - seam).abs() < 0.51, "the fold at {step}");
    }
}

#[test]
fn a_fold_slides_both_ways_and_turns_where_it_stands() {
    for (list_trails, right_to_left) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut scene = Scene::dual(1000., 300.);
        scene.change(|host| (host.list_trails, host.right_to_left) = (list_trails, right_to_left));
        scene.layout();
        let on_right = scene.split.list_on_right();
        let seam = |scene: &Scene| {
            let (list, slot) = (scene.frame(0), scene.slot());
            let seam = if on_right { 1000. - list.min_x() } else { list.max_x() };
            assert_eq!(slot, if on_right { (0., seam) } else { (seam, 0.) }, "both edges of the content are right");
            seam
        };
        scene.fold(true, 90.);
        assert!(scene.split.is_folding() && scene.split.is_animating());
        let seams = [0., 9., 0.1].map(|seconds| {
            scene.after(seconds);
            seam(&scene)
        });
        assert_eq!(seams, [300., 300., 195.], "the first frame only draws where the slide starts");
        scene.fold(false, 301.);
        let seams = [0., 0., 0.1].map(|seconds| {
            scene.after(seconds);
            seam(&scene)
        });
        assert_eq!(seams, [195., 195., 248.]);
        assert_eq!(scene.after(0.2), [Step::Move, Step::Layout]);
        assert_eq!(seam(&scene), 301.);
        assert_eq!(scene.after(0.), [Step::Rest, Step::EndResize]);
    }
}

#[test]
fn the_end_of_a_fold_is_told_and_also_when_a_resize_ends_it() {
    let mut scene = Scene::dual(1000., 300.);
    scene.fold(true, 90.);
    for seconds in [0., 0., 0.1] {
        assert!(!scene.after(seconds).contains(&Step::Notice));
    }
    assert_eq!(scene.after(0.1), [Step::Move, Step::Notice, Step::Layout]);
    scene.fold(false, 300.);
    for seconds in [0., 0., 0.1] {
        scene.after(seconds);
    }
    scene.fold(true, 90.);
    scene.host.size.width = 900.;
    scene.layout();
    assert_eq!(scene.steps(), [Step::Notice, Step::Layout]);
    assert_eq!((scene.frame(0).width(), scene.split.is_animating()), (90., false));
}

#[test]
fn unchanged_folder_width_starts_no_slide_or_resize() {
    let mut scene = Scene::dual(1400., 300.);
    scene.change(|host| host.size.height = 300.);
    let folders = scene.rail(90., 90., false);
    scene.lay_out();
    let accessory = Accessory { pane: folders, trails: false, collapsed_width: 90. };
    let proportion = Some(Proportion { min: 90., max: 90. });
    let mut acts = scene.tell(Ask::Slide { animated: true, folds: false });
    acts.extend(scene.tell(Ask::Pane { pane: folders, proportion, accessory: Some(accessory) }));
    acts.extend(scene.lay_out());
    acts.extend(scene.tell(Ask::BeginSlide));
    assert!(!scene.split.is_animating());
    assert!(!scene.split.runs());
    assert!(!acts.iter().any(|act| matches!(act, Act::BeginResize | Act::EndResize)));
}

#[test]
fn a_slide_needs_a_shown_split_that_moves() {
    let still: [fn(&mut Host); 4] =
        [|host| host.is_shown = false, |host| host.resizes = true, |host| host.reduces_motion = true, |_| {}];
    for (index, still) in still.into_iter().enumerate() {
        let mut scene = Scene::dual(1000., 300.);
        scene.change(still);
        scene.split.slide(index < 3, false);
        assert!(!scene.split.is_animating());
    }
    let mut scene = Scene::dual(1000., 300.);
    scene.split.slide(true, false);
    scene.layout();
    scene.split.begin_slide();
    assert_eq!((scene.steps(), scene.split.is_animating()), (vec![Step::Layout], false), "nothing moved");
    let list = scene.split.panes[0].id;
    let starts = |scene: &mut Scene, width| {
        scene.split.slide(true, false);
        scene.split.set_proportion(list, Proportion { min: width, max: width });
        scene.layout();
        scene.split.begin_slide();
        scene.steps()
    };
    assert_eq!(starts(&mut scene, 400.), [Step::BeginResize, Step::Run]);
    scene.insets.insert(0, Some(Insets::default()));
    scene.insert(0, 50., 50.);
    scene.layout();
    assert!(!scene.split.is_animating(), "another pane ends the slide");
    scene.steps();
    starts(&mut scene, 300.);
    scene.drag(true, 0.);
    assert_eq!(scene.steps(), [], "a press leaves the slide its live resize");
    scene.layout();
    assert!(!scene.split.is_animating(), "the held divider takes the slide over");
}

#[test]
fn closing_nothing_is_ignored_and_a_running_replacement_queues() {
    let mut scene = Scene::dual(1400., 300.);
    assert_eq!(scene.show(None, true, Docked::default()), []);
    let [first, second, third] = [(); 3].map(|()| scene.name());
    assert_eq!(scene.show(Some(first), false, Docked::default()), [Step::Own(first), Step::Layout]);
    scene.layout();
    assert_eq!(scene.slot(), (300., 300.));
    let replaces = [Step::Own(second), Step::WillDisappear(first, true), Step::Layout];
    assert_eq!(scene.show(Some(second), true, VISIBLE), replaces);
    scene.layout();
    scene.split.replace();
    assert_eq!(scene.steps(), [Step::Raise(second), Step::Run]);
    for pane in [None, Some(second), Some(first), Some(third)] {
        assert_eq!(scene.show(pane, false, VISIBLE), []);
    }
    assert!(scene.split.dock.holds(first) && scene.split.dock.holds(second) && scene.split.dock.holds(third));
    let removal = Step::Remove { pane: first, leaves: false, animated: true };
    assert_eq!(scene.after(0.35), [removal, Step::Shift, Step::Resume]);
    let queued = scene.split.take_queued();
    assert_eq!(queued.and_then(|request| request.pane), Some(third), "the last request wins");
    assert!(!scene.split.dock.holds(first) && !scene.split.dock.holds(third));
}

#[test]
fn closing_behind_a_covered_owner_suspends_and_tells_the_pane_once() {
    let mut scene = Scene::dual(1400., 300.);
    let [pane, other] = [(); 2].map(|()| scene.name());
    scene.show(Some(pane), false, Docked::default());
    scene.layout();
    let covered = Docked { is_covered: true, ..VISIBLE };
    let leaves = [Step::WillDisappear(pane, false), Step::DidDisappear(pane, false), Step::Layout];
    assert_eq!(scene.show(None, false, covered), leaves);
    assert!(scene.split.trailing().is_suspended && scene.split.current() == Some(pane));
    scene.layout();
    assert_eq!(scene.slot(), (300., 0.));
    assert_eq!(scene.show(None, false, covered), [Step::Layout]);
    scene.split.mounted.push(pane);
    let returns = scene.show(Some(pane), true, VISIBLE);
    let appears = [Step::Own(pane), Step::WillAppear(pane, false), Step::DidAppear(pane, false), Step::Layout];
    assert_eq!(returns, appears);
    scene.layout();
    assert_eq!((scene.slot(), scene.split.is_animating()), ((300., 300.), false));
    scene.show(None, false, covered);
    assert_eq!(scene.show(Some(other), true, covered), [Step::Detach(pane), Step::Own(other), Step::Layout]);
    scene.dock();
    let closed = scene.show(None, false, covered);
    assert_eq!(
        closed,
        [Step::WillDisappear(other, true), Step::Layout],
        "a pane in the split itself is never suspended"
    );
}

#[test]
fn another_pane_replaces_the_current_one() {
    let mut scene = Scene::dual(1400., 300.);
    let [first, second] = [(); 2].map(|()| scene.name());
    scene.show(Some(first), false, Docked::default());
    scene.layout();
    assert_eq!(scene.show(Some(first), true, VISIBLE), [Step::Own(first), Step::Layout]);
    let removed = Step::Remove { pane: first, leaves: true, animated: false };
    let hidden = Docked { sees_current: false, ..VISIBLE };
    assert_eq!(scene.show(Some(second), true, hidden), [Step::Own(second), removed, Step::Layout]);
    let removed = Step::Remove { pane: second, leaves: true, animated: false };
    assert_eq!(scene.show(None, true, Docked::default()), [removed, Step::Layout]);
}

#[test]
fn reduced_motion_opens_and_closes_a_side_pane_without_a_frame() {
    let mut scene = Scene::dual(1400., 300.);
    scene.change(|host| host.reduces_motion = true);
    scene.ask_for(Some(9), true, Docked::default());
    scene.lay_out();
    assert_eq!(scene.slot(), (300., 300.));
    assert!(!scene.split.is_animating() && !scene.split.runs());
    scene.ask_for(None, true, VISIBLE);
    scene.lay_out();
    assert_eq!(scene.slot(), (300., 0.));
    assert!(!scene.split.is_animating() && !scene.split.runs());
}

#[test]
fn a_side_pane_moves_only_when_asked_in_a_shown_split_that_keeps_its_size() {
    let still: [fn(&mut Host); 3] =
        [|host| host.is_shown = false, |host| host.resizes = true, |host| host.has_window = false];
    for still in still {
        let mut scene = Scene::dual(1400., 300.);
        let pane = scene.name();
        scene.change(still);
        scene.show(Some(pane), true, Docked::default());
        scene.layout();
        assert_eq!((scene.slot(), scene.split.is_animating()), ((300., 300.), false));
    }
    let mut scene = Scene::dual(1400., 300.);
    let pane = scene.name();
    scene.show(Some(pane), false, Docked::default());
    scene.layout();
    scene.show(Some(pane), true, VISIBLE);
    scene.layout();
    scene.split.request(Request { pane: Some(pane), width: 400., ..Request::default() }, VISIBLE);
    scene.layout();
    assert_eq!((scene.slot(), scene.split.is_animating()), ((300., 400.), false), "a slide that moved nothing is over");
}

#[test]
fn a_hiding_pane_returns_or_makes_room() {
    let mut scene = Scene::dual(1400., 300.);
    let [first, second] = [(); 2].map(|()| scene.name());
    scene.show(Some(first), false, Docked::default());
    scene.layout();
    assert_eq!(scene.show(None, true, VISIBLE), [Step::WillDisappear(first, true), Step::Layout]);
    scene.layout();
    assert!(scene.split.is_animating() && scene.split.docked() == Some(first) && scene.split.current().is_none());
    assert_eq!(scene.steps(), [Step::Run]);
    assert_eq!(scene.show(None, true, VISIBLE), [Step::Layout], "a pane that is leaving goes on");
    assert_eq!(scene.split.docked(), Some(first));
    let returns = [Step::Own(first), Step::WillAppear(first, true), Step::DidAppear(first, true), Step::Layout];
    assert_eq!(scene.show(Some(first), true, Docked::default()), returns);
    scene.show(None, true, VISIBLE);
    let removed = Step::Remove { pane: first, leaves: false, animated: true };
    assert_eq!(scene.show(Some(second), true, Docked::default()), [Step::Own(second), removed, Step::Layout]);
}

#[test]
fn a_side_pane_comes_and_goes_in_a_slide() {
    for right_to_left in [false, true] {
        let mut scene = Scene::dual(1400., 300.);
        scene.change(|host| host.right_to_left = right_to_left);
        scene.layout();
        let edge = |scene: &Scene| if right_to_left { scene.slot().0 } else { scene.slot().1 };
        let pane = scene.name();
        scene.show(Some(pane), true, Docked::default());
        scene.layout();
        assert_eq!(
            (scene.steps(), edge(&scene)),
            (vec![Step::Run, Step::Remove { pane, leaves: true, animated: false }, Step::Shift], 0.)
        );
        scene.after(0.1);
        let half = edge(&scene);
        assert!(half > 150. && half < 300.);
        let slot = scene.dock();
        let shown = if right_to_left { slot.max_x() } else { 1400. - slot.min_x() };
        assert!((shown - half).abs() < 1e-9, "the pane follows its slide");
        assert_eq!(scene.after(0.1), [Step::Move, Step::Layout]);
        assert_eq!((edge(&scene), scene.dock().width()), (300., 300.));
        scene.show(None, true, VISIBLE);
        scene.layout();
        assert_eq!(scene.split.trailing().reserved, Some(if right_to_left { 600. } else { 300. }));
        scene.steps();
        let removed = Step::Remove { pane, leaves: false, animated: true };
        assert_eq!(scene.after(0.2), [Step::Move, Step::Layout, removed, Step::Shift]);
        assert_eq!((edge(&scene), scene.split.trailing().pane, scene.split.docked()), (0., None, None));
    }
}

#[test]
fn an_opening_panel_defers_its_slot_until_layout() {
    let mut scene = Scene::dual(1400., 300.);
    scene.change(|host| host.size.height = 300.);
    scene.lay_out();
    let pane = scene.name();
    let request = Request { pane: Some(pane), width: 320., content_minimum: 380., animated: true, ..Request::default() };
    scene.tell(Ask::Request(request, Docked::default()));
    let slot = |acts: &[Act]| acts.iter().find_map(|act| match act {
        Act::Slot { pane: 2, trailing, .. } => Some(*trailing),
        _ => None,
    });
    assert_eq!(slot(&scene.lay_out()), Some(0.));
    scene.host.awaits_layout = true;
    scene.host.now = 9.;
    let pending = scene.tell(Ask::Step);
    assert_eq!(slot(&pending), None);
    assert!(pending.contains(&Act::Layout));
    scene.host.awaits_layout = false;
    assert_eq!(slot(&scene.lay_out()), Some(320.));
}

#[test]
fn a_motion_waits_for_the_pending_layout() {
    for awaits in [false, true] {
        let mut scene = Scene::dual(1400., 300.);
        let pane = scene.name();
        scene.show(Some(pane), false, Docked::default());
        scene.layout();
        scene.steps();
        let request =
            Request { pane: Some(pane), width: 300., content_minimum: 900., animated: true, ..Request::default() };
        scene.split.request(request, VISIBLE);
        scene.layout();
        scene.steps();
        scene.change(|host| host.awaits_layout = awaits);
        let removed = [Step::Remove { pane, leaves: true, animated: false }, Step::Shift];
        let removed = if awaits { &removed[..0] } else { &removed };
        assert_eq!(scene.after(0.2), [&[Step::Move, Step::Layout], removed].concat());
        scene.host.size.width = 1600.;
        scene.layout();
        assert_eq!((scene.slot(), scene.steps()), ((300., 300.), vec![]), "a wider window keeps it");
    }
}

#[test]
fn a_replacement_enters_over_the_old_pane_and_a_return_uncovers_it() {
    for (right_to_left, sign) in [(false, 1.), (true, -1.)] {
        for (is_pop, new, old) in [(false, 300., -90.), (true, -90., 300.)] {
            let mut scene = Scene::dual(1400., 300.);
            scene.change(|host| host.right_to_left = right_to_left);
            let [first, second] = [(); 2].map(|()| scene.name());
            scene.show(Some(first), false, Docked::default());
            scene.layout();
            let request = Request {
                pane: Some(second),
                width: 300.,
                content_minimum: 380.,
                animated: true,
                floats: false,
                is_pop,
            };
            scene.split.request(request, VISIBLE);
            scene.layout();
            scene.steps();
            scene.split.replace();
            assert_eq!(scene.steps(), [Step::Raise(if is_pop { first } else { second }), Step::Run]);
            let shifts = |scene: &Scene| [second, first].map(|pane| scene.split.shift(pane, 300.) * sign);
            assert_eq!(shifts(&scene), [new, 0.]);
            assert_eq!(scene.after(0.175), [Step::Shift]);
            let [shown, leaving] = shifts(&scene);
            assert!((shown / new + leaving / old - 1.).abs() < 1e-9 && shown / new > 0. && shown / new < 0.5);
            scene.after(0.175);
            assert_eq!(shifts(&scene), [0., 0.]);
        }
    }
}

#[test]
fn a_pane_without_room_floats_over_a_dimmed_content() {
    for right_to_left in [false, true] {
        let mut scene = Scene::dual(900., 300.);
        scene.change(|host| host.right_to_left = right_to_left);
        let pane = scene.name();
        let request =
            Request { pane: Some(pane), width: 400., content_minimum: 380., floats: true, ..Request::default() };
        scene.split.request(request, Docked::default());
        scene.layout();
        assert_eq!(
            scene.slot(),
            if right_to_left { (0., 300.) } else { (300., 0.) },
            "a floating pane reserves nothing"
        );
        let trailing = scene.split.trailing();
        assert_eq!((trailing.pane, trailing.reserved, trailing.overlays), (Some(pane), None, true));
        assert_eq!(scene.dock(), rect(if right_to_left { 0. } else { 500. }, 0., 400., 600.));
        assert_eq!(scene.split.backdrop(), Some(rect(0., 0., 900., 600.)));
        assert_eq!(scene.split.draw().and_then(|drawing| drawing.backdrop), Some((0., 0.22)));
        scene.host.size.width = 700.;
        scene.layout();
        assert_eq!(scene.dock().width(), 344., "a strip of the content stays free");
        let mut narrow = Request { floats: false, ..request };
        narrow.content_minimum = 100.;
        scene.split.request(narrow, VISIBLE);
        scene.layout();
        assert_eq!((scene.split.trailing().pane, scene.split.backdrop()), (None, None), "no room and no floating");
        assert_eq!(scene.split.docked(), Some(pane), "it comes back with a wider window");
    }
}

#[test]
fn the_dim_reaches_far_over_the_edge_it_starts_from() {
    let mut scene = Scene::dual(900., 300.);
    scene.change(|host| host.list_trails = true);
    let pane = scene.name();
    let request = Request { pane: Some(pane), width: 400., content_minimum: 380., floats: true, ..Request::default() };
    scene.split.request(request, Docked::default());
    scene.layout();
    assert_eq!(scene.split.backdrop(), Some(rect(0., 0., 600., 600.)));
    assert_eq!(scene.split.draw().and_then(|drawing| drawing.backdrop), Some((600. - BACKDROP_COVER, 0.22)));
    scene.change(|host| host.right_to_left = true);
    scene.rail(70., 70., true);
    scene.layout();
    assert_eq!(scene.split.backdrop(), Some(rect(370., 0., 530., 600.)));
    assert_eq!(scene.split.draw().and_then(|drawing| drawing.backdrop), Some((370., 0.22)));
}

#[test]
fn a_pane_in_the_navigation_starts_under_its_bar() {
    let mut scene = Scene::dual(1400., 300.);
    let pane = scene.name();
    scene.show(Some(pane), false, Docked::default());
    scene.layout();
    let size = Size { width: 1100., height: 650. };
    let edges = insets(60., 4., 5., 6.);
    let frame = scene.split.dock(TrailingHost { size, top: 48., insets: edges, is_split: false });
    assert_eq!((frame, scene.split.slot()), (rect(804., 12., 290., 633.), None));
    let frame = scene.split.dock(TrailingHost { size, top: 48., insets: edges, is_split: true });
    assert_eq!((frame, scene.split.slot()), (rect(1104., 60., 290., 585.), Some(frame)));
    assert!(scene.split.undock() && !scene.split.undock());
}

#[test]
fn a_drawing_is_given_once_and_the_held_divider_stays_in_place() {
    let mut scene = Scene::dual(1000., 300.);
    let list = scene.split.panes[0].id;
    let drawing = scene.split.draw().expect("the first drawing");
    assert_eq!(drawing.handle, Some(rect(295., 0., 10., 600.)));
    let pane = |pane, order, width| DrawnPane { pane, order, frame: rect(0., 0., width, 600.) };
    assert_eq!(drawing.panes, [pane(1, 0, 300.), pane(2, 1, 1000.)]);
    assert_eq!((drawing.backdrop, drawing.dock, drawing.moves), (None, None, false));
    assert_eq!(scene.split.draw(), None, "nothing moved");
    scene.host.size.width = 1100.;
    scene.layout();
    let wider = Drawing { panes: vec![pane(1, 0, 300.), pane(2, 1, 1100.)], ..drawing };
    assert_eq!(scene.split.draw(), Some(wider), "a wider window moves only the last pane");
    scene.drag(true, 0.);
    scene.split.set_proportion(list, Proportion { min: 400., max: 400. });
    scene.layout();
    assert_eq!(scene.split.handle().mid_x(), 400.);
    assert_eq!(scene.split.draw().and_then(|drawing| drawing.handle), Some(rect(295., 0., 10., 600.)));
    scene.split.release();
    assert_eq!(scene.split.draw().and_then(|drawing| drawing.handle), Some(rect(395., 0., 10., 600.)));
    scene.split.tokens_mut().dim = 0.7;
    assert_eq!(scene.split.draw(), None, "a hidden dim has no opacity to compare");
    scene.add(50., 50.);
    let names = |drawing: Drawing| drawing.panes.iter().map(|drawn| drawn.pane).collect();
    assert_eq!(scene.split.draw().map(names), Some(vec![1, 2, 3]));
    scene.split.set_mode(Mode::Triple);
    assert_eq!(scene.split.draw().map(|drawing| drawing.handle), Some(None));
}

#[test]
fn a_divider_needs_an_area() {
    let changes: [fn(&mut Scene); 2] =
        [|scene| scene.split.tokens_mut().handle_width = 0., |scene| scene.host.size.height = 0.];
    for change in changes {
        let mut scene = Scene::dual(1000., 300.);
        assert!(scene.split.draw().is_some_and(|drawing| drawing.handle.is_some()));
        change(&mut scene);
        scene.layout();
        assert_eq!(scene.split.draw().map(|drawing| drawing.handle), Some(None));
    }
}

impl Scene {
    fn tell(&mut self, ask: Ask) -> Vec<Act> {
        self.split.tell(self.host, ask, &self.insets);
        self.split.take_acts().collect()
    }

    fn lay_out(&mut self) -> Vec<Act> {
        self.tell(Ask::Layout(0))
    }

    fn dock_in(&mut self, is_split: bool) -> Vec<Act> {
        let size = self.host.size;
        self.tell(Ask::Dock(TrailingHost { size, top: 0., insets: Insets::default(), is_split }))
    }

    fn frame_after(&mut self, seconds: f64) -> Vec<Act> {
        self.change(|host| host.now += seconds);
        assert!(self.split.frame(self.host.now));
        self.split.take_acts().collect()
    }

    fn ask_for(&mut self, pane: Option<u64>, animated: bool, docked: Docked) -> Vec<Act> {
        let request = Request { pane, width: 300., content_minimum: 380., animated, floats: false, is_pop: false };
        self.tell(Ask::Request(request, docked))
    }

    fn docked(pane: u64) -> Self {
        let mut scene = Self::dual(1400., 300.);
        scene.ask_for(Some(pane), false, Docked::default());
        scene.lay_out();
        scene
    }
}

fn without_drawing(acts: Vec<Act>) -> Vec<Act> {
    acts.into_iter().filter(|act| !matches!(act, Act::Draw | Act::Slot { .. })).collect()
}

fn unmount(pane: u64, change: impl FnOnce(&mut Removal)) -> Act {
    let mut removal = Removal { pane, ..Removal::default() };
    change(&mut removal);
    Act::Remove(removal)
}

fn at_rest(pane: u64) -> Act {
    Act::Shift(pane, rect(0., 0., 300., 600.))
}

#[test]
fn taking_part_of_a_batch_discards_the_rest_but_keeps_the_storage() {
    let mut scene = Scene::dual(1400., 300.);
    let request = Request { pane: Some(9), width: 300., content_minimum: 380., ..Request::default() };
    scene.split.tell(scene.host, Ask::Request(request, Docked::default()), &scene.insets);
    assert_eq!(scene.split.act_count(), 2);
    let capacity = scene.split.acts.capacity();
    assert_eq!(scene.split.take_acts().next(), Some(Act::Own(9)));
    assert_eq!(scene.split.act_count(), 0);
    assert_eq!(scene.split.acts.capacity(), capacity);
    assert!(scene.tell(Ask::Look).is_empty());
    assert_eq!(scene.ask_for(None, false, Docked::default()), [Act::Layout, Act::Forget(9)]);
}

#[test]
fn one_step_names_all_that_the_host_does_in_order() {
    let mut scene = Scene::dual(1400., 300.);
    assert_eq!(scene.ask_for(Some(9), false, Docked::default()), [Act::Own(9), Act::Layout]);
    let frame = rect(1100., 0., 300., 600.);
    let acts = scene.lay_out();
    assert_eq!(acts[2..], [Act::Overlay(9, false), Act::Draw, Act::Mount(9, frame), at_rest(9)]);
    let drawing = scene.split.take_drawing().expect("the page makes room before the pane comes");
    assert_eq!((drawing.dock, scene.split.take_drawing()), (Some(frame), None));
    scene.split.draw_again();
    assert_eq!(scene.split.take_drawing(), Some(drawing), "another page gets the last drawing");
    scene.change(|host| host.has_owner = true);
    let acts = without_drawing(scene.lay_out());
    assert_eq!(acts, [Act::Host { reserved: Some(300.), docks: true }, Act::Overlay(9, false), Act::Dock(9)]);
    assert_eq!(scene.dock_in(false), [Act::Draw, Act::Hold(frame), Act::Mount(9, frame), at_rest(9)]);
    assert_eq!(scene.split.take_drawing().map(|drawing| drawing.dock), Some(None), "it lies in the page of the owner");
    assert_eq!(scene.dock_in(true), [Act::Draw, Act::Mount(9, frame), at_rest(9)]);
    assert_eq!(scene.tell(Ask::Look), [], "nothing is told twice");
}

#[test]
fn a_new_mode_is_told_before_the_panes_are_laid_out() {
    let mut scene = Scene::dual(1000., 300.);
    scene.lay_out();
    scene.change(|host| host.size.width = 500.);
    assert_eq!(scene.lay_out(), [Act::Notice(1)]);
    assert_eq!(scene.split.take_drawing().map(|drawing| drawing.panes[1].frame.width()), Some(1000.));
    let slot = |pane, leading, keeps_size| Act::Slot { pane, leading, trailing: 0., keeps_size };
    assert_eq!(scene.tell(Ask::Layout(1)), [slot(1, 0., true), slot(2, 300., false), Act::Draw]);
    assert_eq!(scene.lay_out(), [slot(1, 0., true), slot(2, 300., true)]);
}

#[test]
fn a_slide_runs_on_the_frames_of_the_page_and_tells_only_the_content() {
    let mut scene = Scene::dual(1000., 300.);
    scene.lay_out();
    scene.split.take_drawing();
    assert!(!scene.split.frame(9.), "nothing moves");
    scene.tell(Ask::Slide { animated: true, folds: false });
    let list = scene.split.panes[0].id;
    let proportion = Some(Proportion { min: 400., max: 400. });
    scene.tell(Ask::Pane { pane: list, proportion, accessory: None });
    let slot = |leading| Act::Slot { pane: 2, leading, trailing: 0., keeps_size: true };
    assert_eq!(scene.lay_out()[1..], [slot(300.), Act::Draw]);
    assert_eq!(scene.tell(Ask::BeginSlide), [Act::BeginResize, Act::Draw]);
    assert!(scene.split.runs() && scene.split.take_drawing().is_some_and(|drawing| drawing.moves));
    let mut seams = Vec::new();
    for seconds in [0., 0.1, 0.05] {
        let acts = scene.frame_after(seconds);
        let Some(drawing) = scene.split.take_drawing() else { continue };
        seams.push(drawing.panes[0].frame.max_x());
        assert_eq!((acts, drawing.moves), (vec![slot(seams[seams.len() - 1])], true));
    }
    assert!(seams[0] > 300. && seams[0] < 400., "{seams:?}");
    assert_eq!(scene.frame_after(0.2), [slot(400.), Act::Layout]);
    scene.lay_out();
    assert_eq!(scene.frame_after(0.), [Act::EndResize]);
    assert!(!scene.split.runs() && scene.split.take_drawing().is_some_and(|drawing| !drawing.moves));
}

#[test]
fn a_pane_that_slides_in_comes_once_and_then_only_moves_with_the_page() {
    for has_owner in [false, true] {
        let mut scene = Scene::dual(1400., 300.);
        scene.change(|host| host.has_owner = has_owner);
        scene.ask_for(Some(9), true, Docked::default());
        scene.lay_out();
        assert!(scene.split.runs());
        let mut first = scene.frame_after(0.1);
        if has_owner {
            assert_eq!(first.last(), Some(&Act::Dock(9)));
            first.extend(scene.dock_in(false));
        }
        assert_eq!(first.iter().filter(|act| matches!(act, Act::Mount(9, _))).count(), 1);
        assert_eq!((first.contains(&at_rest(9)), first.contains(&Act::Draw)), (true, !has_owner));
        let acts = scene.frame_after(0.05);
        let shown = scene.slot().1;
        assert!(shown > 150. && shown < 300.);
        let slot = Act::Slot { pane: 2, leading: 300., trailing: shown, keeps_size: true };
        let held = [
            Act::Host { reserved: Some(shown), docks: true },
            slot.clone(),
            Act::Hold(rect(1400. - shown, 0., 300., 600.)),
        ];
        assert_eq!(acts, if has_owner { held.to_vec() } else { vec![slot] });
        let dock = scene.split.take_drawing().and_then(|drawing| drawing.dock);
        assert_eq!(dock, (!has_owner).then_some(rect(1400. - shown, 0., 300., 600.)));
    }
}

#[test]
fn a_pane_that_closes_during_a_resize_is_told_everything_once() {
    let mut scene = Scene::docked(9);
    scene.change(|host| host.resizes = true);
    let mut told = scene.tell(Ask::Drag(Drag { begins: true, ..Drag::default() }, true));
    told.extend(scene.ask_for(None, true, VISIBLE));
    let moved = Point { x: 40., y: 0. };
    told.extend(scene.tell(Ask::Drag(Drag { begins: false, moved, ..Drag::default() }, true)));
    told.extend(scene.lay_out());
    told.extend(scene.tell(Ask::Release));
    assert_eq!(scene.tell(Ask::Release), []);
    told.extend(scene.lay_out());
    let told = without_drawing(told);
    let expected = [
        Act::EndResize,
        Act::Cursor,
        Act::WillDisappear(9, true),
        Act::Layout,
        Act::BeginResize,
        Act::Cursor,
        Act::Resize(335.),
        unmount(9, |removal| removal.animated = true),
        Act::Forget(9),
        Act::EndResize,
    ];
    assert_eq!(told, expected);
}

#[test]
fn the_last_pane_that_leaves_takes_the_dock_with_it() {
    for (is_split, empties) in [(true, false), (false, true)] {
        let mut scene = Scene::dual(1400., 300.);
        scene.ask_for(Some(9), false, Docked::default());
        scene.lay_out();
        scene.dock_in(is_split);
        let acts = scene.ask_for(None, false, Docked { has_current: true, ..Docked::default() });
        assert_eq!(acts, [Act::WillDisappear(9, true), Act::Layout]);
        let acts = scene.lay_out();
        let gone = unmount(9, |removal| (removal.animated, removal.empties) = (true, empties));
        let index = acts.iter().position(|act| *act == gone).unwrap();
        let draws = scene.split.take_drawing().is_some_and(|drawing| drawing.dock.is_none());
        assert!(draws && acts.last() == Some(&Act::Forget(9)), "{is_split}");
        assert_eq!(acts.get(index + 1) == Some(&Act::Draw), is_split);
    }
}

#[test]
fn a_pane_without_room_leaves_and_comes_back_under_its_name() {
    let mut scene = Scene::docked(9);
    scene.change(|host| host.size.width = 900.);
    let gone = unmount(9, |removal| (removal.leaves, removal.is_current) = (true, true));
    assert_eq!(without_drawing(scene.lay_out()), [gone]);
    scene.change(|host| host.size.width = 1400.);
    let frame = rect(1100., 0., 300., 600.);
    assert_eq!(without_drawing(scene.lay_out()), [Act::Overlay(9, false), Act::Mount(9, frame), at_rest(9)]);
}

#[test]
fn a_pane_that_the_app_took_away_is_not_removed_again() {
    let mut scene = Scene::docked(9);
    assert_eq!(scene.ask_for(None, false, Docked::default()), [Act::Layout, Act::Forget(9)]);
    assert_eq!(without_drawing(scene.lay_out()), []);
}

#[test]
fn a_waiting_request_goes_on_when_the_replacement_ends() {
    let mut scene = Scene::docked(7);
    assert_eq!(scene.ask_for(Some(8), true, VISIBLE), [Act::Own(8), Act::WillDisappear(7, true), Act::Layout]);
    let acts = without_drawing(scene.lay_out());
    let shifts = [Act::Shift(7, rect(-0., 0., 300., 600.)), Act::Shift(8, rect(300., 0., 300., 600.))];
    assert_eq!(acts[2..], [shifts.as_slice(), &[Act::Raise(8)]].concat());
    assert!(scene.split.runs());
    assert_eq!(scene.ask_for(Some(9), true, VISIBLE), []);
    assert_eq!(scene.ask_for(Some(10), true, VISIBLE), [Act::Forget(9)], "a newer request takes the place");
    scene.change(|host| host.now += 9.);
    let gone = unmount(7, |removal| removal.animated = true);
    let acts = scene.tell(Ask::Step);
    assert_eq!(acts, [gone, at_rest(8), Act::Resume(Some(10)), Act::Forget(7)]);
    let acts = scene.tell(Ask::Resume(VISIBLE));
    assert_eq!(acts, [Act::Own(10), Act::WillDisappear(8, true), Act::Layout]);
}
