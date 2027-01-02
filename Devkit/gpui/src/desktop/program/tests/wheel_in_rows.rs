use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use std::cell::{Cell, OnceCell};

const LIST: &str = r#"ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100)"#;
const MEDIA: &str = r#"Media("one").frame(width: 100, height: 100)"#;

fn scroll(page: &Page, x: f32, y: f32, dx: f32, dy: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(at(dx, dy)), ..Default::default() }));
}

fn lift(page: &Page, x: f32, y: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(Point::default()), touch_phase: TouchPhase::Ended, ..Default::default() }));
}

fn place(page: &Page, x: f64, y: f64) -> [f64; 2] {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x, y }).first().copied().unwrap_or_default()
}

fn words(events: Vec<String>) -> Vec<String> {
    events.iter().map(|event| event.replace("Double(", "").replace("Bool(", "").replace("Text(\"", "").replace("Int(", "").replace(['"', ')'], "").trim().to_string()).collect()
}

struct Over {
    window: Vec<String>,
    inner: Vec<String>,
    places: [[f64; 2]; 2],
}

fn over(window: &str, child: &str, turn: impl Fn(&Page)) -> Over {
    let (heard, places) = (Heard::default(), Cell::new([[0.; 2]; 2]));
    let inner = OnceCell::new();
    let (events, _) = film(window, [100., 100.], |index, page| {
        page.wait(1. / 60.);
        match index {
            0 => assert!(inner.set(put_inside(page, "one", child, &heard, "child")).is_ok()),
            1 => {}
            2 => turn(page),
            3 => places.set([place(page, 25., 50.), place(inner.get().unwrap(), 25., 50.)]),
            _ => return false,
        }
        true
    });
    Over { window: words(events), inner: words(heard.take()), places: places.get() }
}

#[test]
fn an_inner_page_gets_the_wheel_only_where_nothing_above_takes_it() {
    let cover = "Rect().frame(width: 100, height: 100)";
    for (window, events, reaches) in [
        (format!("ZStack {{ {MEDIA}\n{cover} }}"), &[][..], true),
        (format!("ZStack {{ {MEDIA}\n{cover}.onScroll {{ emit(\"wheel\") }} }}"), &["wheel"][..], false),
        (format!("ZStack {{ {MEDIA}\n{cover}.swallowsScroll() }}"), &[][..], false),
        (format!("ZStack {{ {MEDIA} }}.onScroll {{ emit(\"wheel\") }}"), &[][..], true),
        (format!("ZStack {{ {MEDIA} }}.swallowsScroll()"), &[][..], true),
        (format!("ZStack {{ {MEDIA}\n{cover} }}.swallowsScroll()"), &[][..], true),
        (format!("ZStack(alignment: .topLeading) {{ {MEDIA}\nZStack {{ {cover} }}.frame(width: 10, height: 10).swallowsScroll() }}"), &[][..], false),
        (format!("ZStack {{ {MEDIA}\n{LIST} }}"), &[][..], false),
        (format!("ZStack {{ {MEDIA}\nScrollView {{ {cover} }}.frame(width: 100, height: 100) }}"), &[][..], true),
        (format!("ScrollView {{ {MEDIA}\nRect().frame(width: 100, height: 400) }}.frame(width: 100, height: 100)"), &[][..], true),
    ] {
        let seen = over(&window, LIST, |page| scroll(page, 25., 50., 0., -20.));
        assert_eq!((seen.window == events, seen.places[1][1] > 0.), (true, reaches), "{window}: {:?}", seen.window);
    }
}

#[test]
fn a_list_or_a_strip_drawn_over_an_inner_page_scrolls() {
    let strip = "ScrollView(.horizontal) { Rect().frame(width: 400, height: 100) }.frame(width: 100, height: 100)";
    for (above, moved) in [(LIST, [0., 20.]), (strip, [20., 0.])] {
        let seen = over(&format!("ZStack {{ {MEDIA}\n{above} }}"), LIST, |page| page.scroll([25., 50.], [0., -20.], false, 0));
        assert_eq!(seen.places, [moved, [0., 0.]], "{above}");
    }
}

#[test]
fn a_swallowing_frame_stops_the_wheel_an_inner_page_does_not_use() {
    let window = format!("ZStack {{ {LIST}\nZStack {{ {MEDIA} }}.swallowsScroll() }}");
    let seen = over(&window, "Rect().frame(width: 100, height: 100)", |page| scroll(page, 25., 50., 0., -20.));
    assert_eq!((seen.window, seen.places[0]), (Vec::<String>::new(), [0., 0.]));
}

#[test]
fn an_inner_page_receives_the_keys_held_with_the_wheel() {
    let child = r#"Rect().frame(width: 100, height: 100).onScroll { emit("wheel", join(modifiers, "+")) }"#;
    let seen = over(MEDIA, child, |page| {
        let position = at(25., 50.);
        let delta = ScrollDelta::Pixels(at(0., -40.));
        page.input(PlatformInput::Scroll(ScrollEvent { position, delta, modifiers: Modifiers { control: true, ..Default::default() }, ..Default::default() }));
        page.input(PlatformInput::Scroll(ScrollEvent { position, delta, ..Default::default() }));
    });
    let held = if cfg!(target_os = "macos") { "child wheel ctrl" } else { "child wheel cmd+ctrl" };
    assert_eq!(seen.inner, [held, "child wheel"]);
    let notched = over(MEDIA, child, |page| {
        page.scroll([25., 50.], [0., -40.], false, 2);
        page.scroll([25., 50.], [0., -40.], false, 0);
    });
    assert_eq!(notched.inner, ["child wheel ctrl", "child wheel"]);
}

const ROWS: &str = r#"ScrollView { VStack(spacing: 0) { for i in range(10) { Media("r\(i)").frame(width: 400, height: 200) } } }.fillWidth().fillHeight()"#;

type Step<'a> = &'a dyn Fn(&Page, &Page);

fn rows(row: &str, steps: &[Step<'_>]) {
    let (inner, heard) = (OnceCell::new(), Heard::default());
    let mut next = 0;
    film(ROWS, [400., 300.], |index, page| {
        page.wait(1. / 60.);
        if index < 2 {
            if index == 0 {
                assert!(inner.set(put_inside(page, "r0", row, &heard, "row")).is_ok());
            }
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page, inner.get().unwrap());
        true
    });
    assert_eq!(next, steps.len());
}

#[test]
fn every_step_of_a_page_under_a_row_asks_for_a_frame() {
    let step: Step<'_> = &|page, _| {
        window::loom_host_drawing();
        assert!(!window::asks());
        page.scroll([100., 100.], [0., -6.], true, 0);
        assert!(window::asks());
    };
    let glide: Step<'_> = &|page, _| {
        window::loom_host_drawing();
        assert!(page.glide([100., 100.], [0., -6.]));
        assert!(window::asks());
    };
    let mut steps = vec![step; 10];
    steps.push(glide);
    steps.push(&|page, _| assert_eq!(place(page, 100., 100.)[1], 66.));
    rows(r#"Text("row")"#, &steps);
}

fn shared(source: &str, heard: &Heard, step: impl FnMut(u32, &Page) -> bool) {
    let _guard = exclusive();
    let libraries = Libraries::standard();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let environment = Environment::new(&[], &[]).unwrap();
    let pictures: PictureSource = Rc::new(|_| None);
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    picture(document, [200., 80.], 1., Told(heard.clone()), step).unwrap();
}

const HEARS: &str = "on windowInput(kind, dx, dy, phase, precise, over, momentum) { emit(\"window\", kind, phase, over) }\n";

fn one_list(window: &str, steps: &[(f64, &dyn Fn(&Page))]) -> Vec<String> {
    let heard = Heard::default();
    let child = format!("{HEARS}Rect().fillWidth().fillHeight().onScroll {{ emit(\"view\", phase) }}");
    let mut next = 0;
    let source = format!("{window}VStack(spacing: 0) {{ Media(\"one\").frame(width: 200, height: 40); Rect().frame(width: 200, height: 40) }}.frame(width: 200, height: 80)");
    shared(&source, &heard, |index, page| {
        if index < 2 {
            if index == 0 {
                put_inside(page, "one", &child, &heard, "child");
            }
            return true;
        }
        let Some((wait, step)) = steps.get(next) else { return false };
        next += 1;
        page.wait(*wait);
        step(page);
        true
    });
    words(heard.take())
}

#[test]
fn the_window_hears_a_step_of_a_scroll_before_the_page_inside() {
    let upper: &dyn Fn(&Page) = &|page| scroll(page, 100., 20., 0., -20.);
    let lower: &dyn Fn(&Page) = &|page| scroll(page, 100., 60., 0., -20.);
    let first: &dyn Fn(&Page) = &|page| mouse_at(page, 100., 20., false);
    let heard = one_list(HEARS, &[(0.02, first), (0.02, upper), (0.02, lower), (0.02, upper), (0.02, &|page| lift(page, 100., 20.))]);
    assert_eq!(heard, [
        "window scroll began true", "child window scroll began true", "child view began",
        "window scroll changed true", "child window scroll changed false", "child view changed",
        "window scroll changed true", "child window scroll changed true", "child view changed",
        "window scroll ended true", "child window scroll ended true", "child view ended",
    ]);
}

#[test]
fn a_silent_window_ends_the_scroll_of_the_page_inside_when_the_pointer_moves() {
    let lower: &dyn Fn(&Page) = &|page| scroll(page, 100., 60., 0., -20.);
    let heard = one_list("", &[
        (0.02, lower),
        (0.02, &|page| mouse_at(page, 120., 60., false)),
        (0.02, &|page| scroll(page, 120., 60., 0., -20.)),
    ]);
    assert_eq!(heard, ["child window scroll began false", "child window scroll ended false", "child window scroll began false"]);
}

const PAGER: &str = "state shown = 0\nPager(selection: $shown) { Rect(); Rect() }.fillWidth().fillHeight()";

fn swipe(page: &Page, x: f32, y: f32, dx: f32, touch_phase: TouchPhase) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(at(dx, 0.)), touch_phase, ..Default::default() }));
}

fn notch(page: &Page, y: f64, dy: f64) {
    page.scroll([100., y], [0., dy], false, 0);
}

#[test]
fn a_notch_during_a_page_swipe_in_a_row_does_not_rise() {
    rows(PAGER, &[
        &|page, _| swipe(page, 100., 100., 0., TouchPhase::Started),
        &|page, _| swipe(page, 100., 100., -30., TouchPhase::Moved),
        &|page, _| notch(page, 100., -20.),
        &|page, _| assert_eq!(place(page, 100., 100.)[1], 0.),
    ]);
}

#[test]
fn a_pager_in_a_row_keeps_its_gesture_until_the_fingers_lift() {
    rows(PAGER, &[
        &|page, _| swipe(page, 100., 100., 0., TouchPhase::Started),
        &|page, _| swipe(page, 100., 100., -30., TouchPhase::Moved),
        &|page, _| scroll(page, 100., 100., 0., -20.),
        &|page, _| {
            assert_eq!(place(page, 100., 100.)[1], 0.);
            lift(page, 100., 100.);
        },
        &|_, _| (),
        &|_, _| (),
        &|page, _| scroll(page, 100., 100., 0., -20.),
        &|page, _| assert_eq!(place(page, 100., 100.)[1], 20.),
    ]);
}

#[test]
fn a_pager_settles_when_the_fingers_lift() {
    let source = "state page = 0\nPager(selection: $page) { Rect(); Rect(); Rect() }.frame(width: 200, height: 200).onChange { emit(\"page\", newValue) }";
    for (dx, expected) in [(-30., &["page 1"][..]), (-3., &[][..]), (30., &[][..])] {
        let (events, _) = film(source, [200., 200.], |index, page| {
            page.wait(if index < 7 { 0.01 } else { 1. });
            match index {
                1 => swipe(page, 100., 100., 0., TouchPhase::Started),
                2..5 => swipe(page, 100., 100., dx / 3., TouchPhase::Moved),
                5 => lift(page, 100., 100.),
                6 => _ = page.glide([100., 100.], [f64::from(dx), 0.]),
                0 | 7..10 => {}
                _ => return false,
            }
            true
        });
        assert_eq!(words(events), expected, "{dx}");
    }
}

#[test]
fn a_rest_of_the_window_ends_the_scroll_for_the_window_and_the_view_inside_once() {
    let upper: &dyn Fn(&Page) = &|page| {
        window::end_scroll_at_rest(true);
        scroll(page, 100., 20., 0., -20.);
    };
    let lower: &dyn Fn(&Page) = &|page| {
        window::end_scroll_at_rest(true);
        scroll(page, 100., 60., 0., -20.);
    };
    let heard = one_list(HEARS, &[(0.02, lower), (0.15, upper), (0.15, upper), (0.7, &|_| ()), (0.02, &|_| ())]);
    let outer = heard.iter().filter(|line| !line.starts_with("child window")).collect::<Vec<_>>();
    assert_eq!(outer, [
        "window scroll began true", "window scroll changed true", "child view began", "window scroll changed true", "child view changed",
        "window scroll ended true", "child view ended",
    ]);
}

#[test]
fn a_sideways_swipe_over_a_row_is_left_for_the_way_back() {
    rows(r#"Text("row")"#, &[&|page, _| {
        assert!(!page.roll(loom_bridge::Roll::Finger, [100., 100.], [30., 0.], [1, 0], None, 0));
        assert_eq!(place(page, 100., 100.), [0., 0.]);
    }]);
}
