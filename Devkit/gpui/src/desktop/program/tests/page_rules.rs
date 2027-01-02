use super::{super::input::HELD, *};
use gpui::{ScrollDelta, ScrollEvent};

fn run(source: &str, size: [f32; 2], steps: &[&dyn Fn(&Page)]) -> Vec<String> {
    let mut next = 0;
    let (heard, _) = film(source, size, |_, page| {
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        page.wait(1. / 60.);
        step(page);
        true
    });
    assert_eq!(next, steps.len());
    heard
}

fn right_click(page: &Page, x: f32, y: f32) {
    let (button, position, modifiers) = (MouseButton::Right, at(x, y), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
}

fn first_row(page: &Page) -> [f32; 2] {
    let (menu, [x, y]) = page.levels().swap_remove(0);
    let frame = menu.element_frame("menu.0").expect("no row");
    [(x + frame.x + frame.width / 2.) as f32, (y + frame.y + frame.height / 2.) as f32]
}

#[test]
fn a_right_press_opens_the_menu_of_the_deepest_view_that_may_have_one() {
    let source = r#"
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                Rect().frame(width: 100, height: 20)
                Rect().frame(width: 100, height: 20).onMenu { emit("inner", x, y, rootX, rootY) }
            }.onMenu { emit("outer") }
            Rect().frame(width: 100, height: 20).disabled(true).onMenu { emit("off") }
            VStack(spacing: 0) { Rect().frame(width: 100, height: 20).onMenu { emit("busy") } }.busy(true)
        }.frame(width: 100, height: 80)
    "#;
    let heard = run(source, [100., 80.], &[
        &|page| right_click(page, 5., 5.),
        &|page| right_click(page, 5., 30.),
        &|page| right_click(page, 5., 50.),
        &|page| right_click(page, 5., 70.),
    ]);
    assert_eq!(heard, ["outer", "inner Double(5.0) Double(10.0) Double(5.0) Double(30.0)"]);
}

#[test]
fn a_press_judged_by_the_window_counts_only_where_its_view_still_is() {
    let source = r#"
        state off = false
        state lowered = false
        on turn() { off = !off }
        on lower() { lowered = true }
        VStack(spacing: 0) {
            if lowered { Rect().frame(width: 100, height: 30) }
            Rect().frame(width: 100, height: 30).onTap { emit("tap") }.disabled(off).windowPointerPress()
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let heard = run(source, [100., 100.], &[
        &|page| hold(page, 50., 15.),
        &|page| let_go(page, 50., 15.),
        &|page| hold(page, 50., 15.),
        &|page| let_go(page, 50., 80.),
        &|page| hold(page, 50., 15.),
        &|page| assert!(page.handle("turn", &[])),
        &|page| let_go(page, 50., 15.),
        &|page| click(page, 50., 15.),
        &|page| assert!(page.handle("turn", &[])),
        &|page| hold(page, 50., 15.),
        &|page| assert!(page.handle("lower", &[])),
        &|page| let_go(page, 50., 15.),
    ]);
    assert_eq!(heard, ["tap"]);
}

const PRESSED: &str = r#"on mark() { emit("mark") } Rect().fillWidth().fillHeight().tapOnPress().onPress { emit("pressed", pressed) }"#;

#[test]
fn a_press_that_opens_nothing_stays_with_its_view_until_the_release() {
    let source = format!(r#"{PRESSED}.onTap {{ emit("run") }}"#);
    let heard = run(&source, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| mouse_at(page, 200., 200., true),
        &|page| assert!(!page.has_popup() && page.handle("mark", &[])),
        &|page| let_go(page, 200., 200.),
    ]);
    assert_eq!(heard, ["pressed Bool(true)", "run", "mark", "pressed Bool(false)"]);
}

#[test]
fn a_press_ends_in_the_page_when_the_menu_it_opens_comes() {
    let source = format!(r#"{PRESSED}.onTap {{ emit("menu") }}"#);
    let heard = run(&source, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| assert!(page.has_popup() && page.handle("mark", &[])),
        &|page| let_go(page, 250., 250.),
    ]);
    assert_eq!(heard, ["pressed Bool(true)", "menu", "pressed Bool(false)", "mark"]);
}

#[test]
fn a_press_that_is_taken_away_picks_no_row_of_the_menu_it_opened() {
    let source = r#"Rect().fillWidth().fillHeight().tapOnPress().onTap { emit("menu") }"#;
    let heard = run(source, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| {
            let [x, y] = first_row(page);
            mouse_at(page, x, y, true);
        },
        &|page| page.pointer(4, [0.; 2], 0, 0, 0),
        &|page| {
            let [x, y] = first_row(page);
            let_go(page, x, y);
        },
        &|page| assert!(page.has_popup()),
    ]);
    assert_eq!(heard.iter().filter(|line| line.starts_with("picked")).count(), 0, "{heard:?}");
}

#[test]
fn a_view_drawn_over_an_inner_page_in_a_scroll_view_takes_the_press_where_it_is_now() {
    let source = r#"
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ZStack(alignment: .topLeading) {
                    Media("one").frame(width: 100, height: 60)
                    Rect().frame(width: 20, height: 30).onTap { emit("label") }
                }
                Rect().frame(width: 100, height: 100)
            }
        }.frame(width: 100, height: 60)
    "#;
    let heard = Heard::default();
    let mut next = 0;
    let (outer, _) = film(source, [100., 60.], |_, page| {
        page.wait(1. / 60.);
        match next {
            0 => _ = put_inside(page, "one", r#"Rect().fillWidth().fillHeight().onTap { emit("inner") }"#, &heard, "one"),
            1 => click(page, 5., 20.),
            2 => click(page, 40., 20.),
            3 => page.input(PlatformInput::Scroll(ScrollEvent { position: at(40., 40.), delta: ScrollDelta::Pixels(at(0., -15.)), ..Default::default() })),
            4 => {}
            5 => click(page, 5., 12.),
            6 => click(page, 5., 20.),
            _ => return false,
        }
        next += 1;
        true
    });
    assert_eq!((outer, heard.take()), (vec!["label".to_owned(), "label".to_owned()], vec!["one inner".to_owned(), "one inner".to_owned()]));
}
