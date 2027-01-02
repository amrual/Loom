use super::{super::super::wheel_press, *};
use std::cell::Cell;

const LIST: &str = r#"ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100)"#;
const STILL: &str = r#"Rect().frame(width: 100, height: 100)"#;

fn press(x: f32, y: f32) {
    window::input(|host| (host.mouse)(1, x, y, 2, 1, 0));
}

fn release(x: f32, y: f32) {
    window::input(|host| (host.mouse)(2, x, y, 2, 1, 0));
}

fn pressed(x: f32, y: f32) -> bool {
    press(x, y);
    let scrolls = wheel_press::scrolls_at(x, y);
    release(x, y);
    scrolls
}

#[test]
fn a_pressed_wheel_scrolls_a_page_only_where_it_scrolls() {
    let source = format!("ZStack(alignment: .topLeading) {{ {LIST} }}.frame(width: 200, height: 200, alignment: .topLeading)");
    let answers = Cell::new([false; 3]);
    film(&source, [200., 200.], |index, _| {
        if index == 1 {
            answers.set([pressed(25., 50.), pressed(150., 50.), pressed(25., 150.)]);
        }
        index < 2
    });
    assert_eq!(answers.get(), [true, false, false]);
}

#[test]
fn a_pressed_wheel_scrolls_a_list_of_rows_and_not_a_plain_page() {
    let rows = r#"ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Rect().frame(width: 200, height: 400).id("rest") } }.frame(width: 200, height: 200)"#;
    for (source, wanted) in [(rows, true), (r#"Rect().frame(width: 200, height: 200)"#, false)] {
        let answer = Cell::new(None);
        film(source, [200., 200.], |index, _| {
            if index == 1 {
                answer.set(Some(pressed(100., 100.)));
            }
            index < 2
        });
        assert_eq!(answer.get(), Some(wanted), "{source}");
    }
}

#[test]
fn a_pressed_wheel_asks_the_page_inside_under_the_pointer() {
    let media = r#"Media("one").frame(width: 100, height: 100)"#;
    let within = format!("ScrollView {{ {media}\nRect().frame(width: 100, height: 400) }}.frame(width: 100, height: 100)");
    for (window, child, wanted) in [(media, LIST, true), (media, STILL, false), (within.as_str(), STILL, true)] {
        let (heard, answer) = (Heard::default(), Cell::new(None));
        film(window, [100., 100.], |index, page| {
            match index {
                0 => _ = put_inside(page, "one", child, &heard, "child"),
                2 => answer.set(Some(pressed(25., 50.))),
                _ => (),
            }
            index < 3
        });
        assert_eq!(answer.get(), Some(wanted), "{window} {child}");
    }
}

#[cfg(feature = "desktop-tools")]
#[test]
fn a_pressed_wheel_scrolls_nothing_while_a_menu_is_shown_and_the_press_that_closes_it() {
    let menu = MenuPage { bytes: loom_tools::runner::menus::chrome().unwrap().into(), environment: Rc::new(|_| loom_tools::runner::menus::environment(&[])) };
    let source = format!("ZStack(alignment: .topLeading) {{ {LIST} }}.frame(width: 400, height: 300, alignment: .topLeading)");
    let mut answers = Vec::new();
    film_with(&source, [400., 300.], Some(menu), |index, page| {
        match index {
            1 => {
                answers.push(pressed(25., 50.));
                assert_eq!(page.open_menu(Rc::new(Rows(vec![4], vec![])), Some(Anchor { id: "none", x: 300., y: 200. }), true), Ok(true));
            }
            3 => {
                answers.push(wheel_press::scrolls_at(25., 50.));
                press(25., 50.);
                assert!(!page.has_popup(), "the press closes the menu");
                answers.push(wheel_press::scrolls_at(25., 50.));
                release(25., 50.);
                answers.push(pressed(25., 50.));
            }
            _ => (),
        }
        index < 4
    });
    assert_eq!(answers, [true, false, false, true]);
}
