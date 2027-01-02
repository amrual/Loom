use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use std::cell::OnceCell;

const ROWS: &str = r#"ScrollView { VStack(spacing: 0) { for i in range(10) { Media("r\(i)").frame(width: 400, height: 200) } } }.fillWidth().fillHeight()"#;

type Step<'a> = &'a dyn Fn(&Page, &OnceCell<Page>);

fn run(slot: &str, row: &str, steps: &[Step<'_>]) {
    let (row_page, heard) = (OnceCell::new(), Heard::default());
    let mut next = 0;
    film(ROWS, [400., 300.], |index, page| {
        page.wait(1. / 60.);
        if index == 0 {
            assert!(row_page.set(put_inside(page, slot, row, &heard, "row")).is_ok());
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page, &row_page);
        true
    });
    assert_eq!(next, steps.len());
}

fn finger(page: &Page, dy: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(at(0., dy)), ..Default::default() }));
}

fn begin(page: &Page, dy: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(at(0., dy)), touch_phase: TouchPhase::Started, ..Default::default() }));
}

fn lift(page: &Page) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(Point::default()), touch_phase: TouchPhase::Ended, ..Default::default() }));
}

fn notch(page: &Page, lines: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Lines(gpui::point(0., lines)), ..Default::default() }));
}

fn offset(page: &Page) -> f64 {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x: 100., y: 100. }).first().map_or(0., |place| place[1])
}

const LIST: &str = "ScrollView { Rect().frame(width: 400, height: 800) }.fillWidth().fillHeight()";

#[test]
fn a_list_in_a_row_keeps_a_notch_at_both_of_its_ends() {
    run("r0", LIST, &[
        &|page, _| notch(page, 1.),
        &|page, row| assert_eq!((offset(row.get().unwrap()), offset(page)), (0., 0.)),
        &|page, _| notch(page, -20.),
        &|page, row| assert_eq!((offset(row.get().unwrap()), offset(page)), (600., 0.)),
        &|page, _| notch(page, -1.),
        &|page, row| assert_eq!((offset(row.get().unwrap()), offset(page)), (600., 0.)),
    ]);
}

#[test]
fn a_list_in_a_row_stretches_under_a_finger_at_its_end() {
    run("r0", LIST, &[
        &|page, _| notch(page, -20.),
        &|page, _| finger(page, -20.),
        &|page, _| finger(page, -20.),
        &|page, row| {
            assert!(offset(row.get().unwrap()) > 600., "{}", offset(row.get().unwrap()));
            assert_eq!(offset(page), 0.);
            lift(page);
        },
        &|page, _| assert_eq!(offset(page), 0.),
    ]);
}

#[test]
fn a_gesture_of_the_page_stays_with_it_when_a_list_comes_under_the_pointer() {
    let swipe = |page: &Page, _: &OnceCell<Page>| finger(page, -20.);
    let mut steps: Vec<Step<'_>> = vec![&swipe; 8];
    let again = |page: &Page, _: &OnceCell<Page>| begin(page, -20.);
    steps.push(&|page, row| {
        assert_eq!((offset(page), offset(row.get().unwrap())), (160., 0.));
        lift(page);
    });
    steps.push(&again);
    steps.push(&|page, row| assert_eq!((offset(page), offset(row.get().unwrap())), (160., 20.)));
    run("r1", LIST, &steps);
}

#[test]
fn a_list_with_nothing_to_scroll_gives_a_notch_to_the_page() {
    run("r0", "ScrollView { Rect().frame(width: 400, height: 40) }.fillWidth().fillHeight()", &[
        &|page, _| notch(page, -1.),
        &|page, row| assert_eq!((offset(row.get().unwrap()), offset(page)), (0., 40.)),
    ]);
}

#[test]
fn a_pointer_moved_over_a_list_row_keeps_the_gesture_of_the_page() {
    let swipe = |page: &Page, _: &OnceCell<Page>| finger(page, -20.);
    let again = |page: &Page, _: &OnceCell<Page>| begin(page, -20.);
    let moved = |page: &Page, _: &OnceCell<Page>| mouse_at(page, 100., 100., false);
    let mut steps: Vec<Step<'_>> = vec![&swipe; 6];
    steps.push(&moved);
    steps.push(&swipe);
    steps.push(&|page, row| {
        assert_eq!((offset(page), offset(row.get().unwrap())), (140., 0.));
        lift(page);
    });
    steps.push(&again);
    steps.push(&|page, row| assert_eq!((offset(page), offset(row.get().unwrap())), (140., 20.)));
    run("r1", LIST, &steps);
}

fn mixed(first: &str, steps: &[&dyn Fn(&Page, &Page)]) {
    let source = format!("ScrollView {{ VStack(spacing: 0) {{ {first}.fillWidth().frame(height: 120); Rect().fillWidth().frame(height: 60); Media(\"list\").fillWidth().frame(height: 300); Rect().fillWidth().frame(height: 900) }} }}.fillWidth().fillHeight()");
    let (list, heard) = (OnceCell::new(), Heard::default());
    let mut next = 0;
    film(&source, [400., 300.], |index, page| {
        page.wait(1. / 60.);
        if index == 0 {
            if first.starts_with("Media") {
                put_inside(page, "text", r#"Text("row")"#, &heard, "text");
            }
            assert!(list.set(put_inside(page, "list", LIST, &heard, "list")).is_ok());
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page, list.get().unwrap());
        true
    });
    assert_eq!(next, steps.len());
}

#[test]
fn a_gesture_keeps_its_page_across_the_content_of_the_page_and_a_list() {
    for first in [r#"Media("text")"#, "Rect()"] {
        let swipe = |page: &Page, _: &Page| finger(page, -20.);
        let mut steps: Vec<&dyn Fn(&Page, &Page)> = vec![&swipe; 4];
        let diagonal = |page: &Page, _: &Page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(at(-9., -3.)), ..Default::default() }));
        steps.push(&diagonal);
        steps.push(&|page, _| assert_eq!(offset(page), 83.));
        steps.extend([&swipe as &dyn Fn(&Page, &Page); 11]);
        steps.push(&|page, list| {
            assert_eq!((offset(page), offset(list)), (303., 0.));
            lift(page);
        });
        steps.push(&|page, _| begin(page, -20.));
        steps.push(&|page, list| assert_eq!((offset(page), offset(list)), (303., 20.)));
        mixed(first, &steps);
    }
}

#[test]
fn a_pause_or_a_moved_pointer_lets_the_list_under_the_pointer_scroll() {
    for pauses in [true, false] {
        let swipe = |page: &Page, _: &Page| finger(page, -20.);
        let mut steps: Vec<&dyn Fn(&Page, &Page)> = vec![&swipe; 10];
        let rest = move |page: &Page, _: &Page| {
            assert_eq!(offset(page), 200.);
            if pauses {
                page.wait(0.4);
            } else {
                mouse_at(page, 100., 120., false);
            }
        };
        steps.push(&rest);
        let y = if pauses { 100. } else { 120. };
        let again = move |page: &Page, _: &Page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., y), delta: ScrollDelta::Pixels(at(0., -20.)), ..Default::default() }));
        steps.push(&again);
        steps.push(&|page, list| assert_eq!((offset(page), offset(list)), (200., 20.)));
        mixed("Media(\"text\")", &steps);
    }
}
