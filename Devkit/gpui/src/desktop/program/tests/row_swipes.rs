use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};

const OPTIONS: &str = r#"leading: [["id": "read", "title": "Read"]], trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive", "color": .red]]"#;

fn turn(page: &Page, x: f32, dx: f32, touch_phase: TouchPhase) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, 25.), delta: ScrollDelta::Pixels(at(dx, 0.)), touch_phase, ..Default::default() }));
}

fn swiped<'a>(moved: &'a dyn Fn(&Page), lifted: &'a dyn Fn(&Page), rest: &[&'a dyn Fn(&Page)]) -> Vec<&'a dyn Fn(&Page)> {
    let mut steps = vec![moved; 10];
    steps.push(lifted);
    steps.extend_from_slice(rest);
    steps
}

fn down(page: &Page, x: f32) {
    page.input(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at(x, 25.), modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
}

fn up(page: &Page, x: f32) {
    page.input(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at(x, 25.), modifiers: Modifiers::default(), click_count: 1 }));
}

fn run(outer: &str, child: &str, steps: &[&dyn Fn(&Page)]) -> (Vec<String>, Vec<String>) {
    let heard = Heard::default();
    let mut next = 0;
    let (events, _) = film(outer, [300., 200.], |index, page| {
        page.wait(1.);
        if index == 0 {
            put_inside(page, "screen:child", child, &heard, "child");
            return true;
        }
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        step(page);
        true
    });
    assert_eq!(next, steps.len());
    (events, heard.take())
}

#[test]
#[ignore = "the led page does not do this yet"]
fn closing_an_open_row_over_an_inner_page_presses_the_inner_page_only_beside_the_row() {
    let outer = format!(r#"
        ZStack(alignment: .topLeading) {{
            Rect().fillWidth().fillHeight().onPress {{ emit("behind") }}.onTap {{ emit("tap") }}
            HStack(spacing: 0) {{ Rect().frame(width: 200, height: 50); Media("screen:child").frame(width: 100, height: 50) }}
            Rect().frame(width: 180, height: 50).onPress {{ emit("press", pressed) }}.reveal({OPTIONS}) {{ }}
        }}.fillWidth().fillHeight()
    "#);
    for (x, wanted) in [(150., vec![]), (210., vec![]), (270., vec!["child child"])] {
        let heard = run(&outer, r#"Rect().fillWidth().fillHeight().onTap { emit("child") }"#, &swiped(&|page| turn(page, 150., -8., TouchPhase::Moved), &|page| turn(page, 150., 0., TouchPhase::Ended), &[
            &|page| page.wait(1.),
            &|page| {
                down(page, x);
                up(page, x);
            },
            &|page| page.wait(1.),
        ]));
        assert_eq!(heard, (vec![], wanted.into_iter().map(str::to_owned).collect()), "x = {x}");
    }
}

#[test]
#[ignore = "the led page does not do this yet"]
fn a_swipe_drag_of_an_inner_page_is_cancelled_only_once() {
    let (_, heard) = run(r#"Media("screen:child").fillWidth().fillHeight()"#, r#"Rect().fillWidth().fillHeight().onSwipeDrag(leading: true) { emit("drag", phase, translation) }"#, &[
        &|page| turn(page, 150., 60., TouchPhase::Moved),
        &|page| {
            page.cancel_rolling();
            page.cancel_rolling();
        },
        &|page| turn(page, 150., 30., TouchPhase::Moved),
        &|page| turn(page, 150., 0., TouchPhase::Ended),
        &|page| page.wait(1.),
    ]);
    let phases: Vec<_> = heard.iter().map(|event| event.split('"').nth(1).unwrap()).collect();
    assert_eq!(phases, ["began", "changed", "cancelled", "began", "changed", "ended"], "{heard:?}");
}

#[test]
#[ignore = "the led page does not do this yet"]
fn a_button_pressed_in_an_inner_page_that_went_away_does_not_run() {
    let outer = "state gone = false\nMedia(\"screen:child\").frame(width: 300, height: 200).hidden(gone)";
    let list = format!(r#"ScrollView {{ List(spacing: 0) {{ for row in range(20) key row {{
        Rect().frame(height: 50).fillWidth().reveal({OPTIONS}) {{ emit("swipe", row, action) }}
    }} }} }}"#);
    for gone in [false, true] {
        let (_, heard) = run(outer, &list, &swiped(&|page| turn(page, 150., -10., TouchPhase::Moved), &|page| turn(page, 150., 0., TouchPhase::Ended), &[
            &|page| page.wait(1.),
            &|page| down(page, 270.),
            &|page| _ = page.set("gone", Input::Bool(gone)),
            &|page| up(page, 270.),
            &|page| page.wait(1.),
        ]));
        let wanted = if gone { vec![] } else { vec![r#"child swipe Int(0) Text("archive")"#] };
        assert_eq!(heard, wanted, "gone = {gone}");
    }
}
