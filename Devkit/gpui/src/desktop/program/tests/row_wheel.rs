use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use std::cell::OnceCell;

const ROWS: &str = r#"ScrollView { VStack(spacing: 0) { for i in range(10) { Media("r\(i)").frame(width: 400, height: 200) } } }.fillWidth().fillHeight()"#;

type Step<'a> = &'a dyn Fn(&Page, &OnceCell<Page>);

fn run(row: &str, steps: &[Step<'_>]) {
    let (row_page, heard) = (OnceCell::new(), Heard::default());
    let mut next = 0;
    film(ROWS, [400., 300.], |index, page| {
        page.wait(1. / 60.);
        if index == 0 {
            assert!(row_page.set(put_inside(page, "r0", row, &heard, "row")).is_ok());
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page, &row_page);
        true
    });
    assert_eq!(next, steps.len());
}

fn wheel(page: &Page, dx: f32, dy: f32) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(at(dx, dy)), ..Default::default() }));
}

fn lift(page: &Page) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(Point::default()), touch_phase: TouchPhase::Ended, ..Default::default() }));
}

fn offset(page: &Page) -> [f64; 2] {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x: 100., y: 100. }).first().copied().unwrap_or_default()
}

#[test]
fn every_wheel_and_glide_step_over_a_row_moves_the_outer_page() {
    let scrolls: Vec<Box<dyn Fn(&Page, &OnceCell<Page>)>> = (0..10).map(|step| {
        Box::new(move |page: &Page, _: &OnceCell<Page>| {
            assert_eq!(offset(page)[1], f64::from(step * 6));
            wheel(page, 0., -6.);
        }) as Box<_>
    }).collect();
    let mut steps: Vec<Step<'_>> = scrolls.iter().map(|step| step.as_ref()).collect();
    let glide = |page: &Page, _: &OnceCell<Page>| {
        assert_eq!(offset(page)[1], 60.);
        assert!(page.glide([100., 100.], [0., -6.]));
    };
    steps.extend([&glide as Step<'_>, &|page, _| assert_eq!(offset(page)[1], 66.)]);
    run(r#"Text("row")"#, &steps);
}

#[test]
fn a_strip_in_a_row_keeps_the_gesture_until_the_fingers_lift() {
    let strip = "ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(20) { Rect().frame(width: 100, height: 100) } } }.fillWidth().fillHeight().stripWheel()";
    run(strip, &[
        &|page, _| wheel(page, -20., 0.),
        &|page, _| wheel(page, 0., -20.),
        &|page, row| {
            assert_eq!((offset(row.get().unwrap())[0], offset(page)[1]), (20., 0.));
            lift(page);
        },
        &|page, _| wheel(page, 0., -20.),
        &|page, row| assert_eq!((offset(row.get().unwrap())[0], offset(page)[1]), (20., 20.)),
        &|page, _| wheel(page, -20., -2.),
        &|page, row| assert_eq!((offset(row.get().unwrap())[0], offset(page)[1]), (20., 22.)),
    ]);
}

#[test]
fn the_outer_page_stretches_back_and_glides_under_its_rows() {
    let glide = |page: &Page, _: &OnceCell<Page>| assert!(page.glide([100., 100.], [0., -30.]));
    let mut steps: Vec<Step<'_>> = vec![
        &|page, _| wheel(page, 0., 20.),
        &|page, _| {
            assert!(offset(page)[1] < 0.);
            lift(page);
        },
    ];
    steps.extend((0..100).map(|_| &(|_: &Page, _: &OnceCell<Page>| ()) as Step<'_>));
    steps.push(&|page, _| {
        assert_eq!(offset(page)[1], 0.);
        wheel(page, 0., -20.);
    });
    steps.push(&|page, _| lift(page));
    steps.extend((0..10).map(|_| &glide as Step<'_>));
    steps.push(&|page, _| assert_eq!(offset(page)[1], 320.));
    run(r#"Text("row")"#, &steps);
}
