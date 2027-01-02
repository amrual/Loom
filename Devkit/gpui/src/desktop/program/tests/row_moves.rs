use super::*;
use std::cell::{Cell, RefCell};

const FIELD_ROWS: &str = r#"
    state draft = ""
    VStack(spacing: 0) {
        TextField("Name", text: $draft).frame(width: 200, height: 40).id("name")
        for n in [0, 1, 2, 3] key n {
            Rect().frame(width: 200, height: 40).disabled(n == 3).onTap { emit("tap") }.onMenu { emit("menu") }
        }.onMove(hold: HOLD) { emit("move", from, to, draft) }
        Spacer()
    }
"#;

fn down(page: &Page, x: f32, y: f32, click_count: usize) {
    page.input(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at(x, y), modifiers: Modifiers::default(), click_count, first_mouse: false }));
}

fn drag(page: &Page, x: f32, y: f32) {
    page.input(PlatformInput::MouseMove(MouseMoveEvent { position: at(x, y), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));
}

fn up(page: &Page, x: f32, y: f32) {
    page.input(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at(x, y), modifiers: Modifiers::default(), click_count: 1 }));
}

fn type_into_the_first_field(page: &Page) {
    click(page, 20., 20.);
    page.commit("Ada");
    press(page, "end");
    press(page, "shift-left");
    press(page, "shift-left");
}

fn shown() -> Option<String> {
    typed_field().map(|(text, _)| text)
}

fn run(source: &str, child: Option<&str>, steps: &[&dyn Fn(&Page)]) -> (Vec<String>, Vec<String>) {
    let heard = Heard::default();
    let mut next = 0;
    let (events, _) = film(source, [200., 200.], |index, page| {
        page.wait(1. / 60.);
        if index == 0 {
            if let Some(child) = child {
                put_inside(page, "screen:child", child, &heard, "child");
            }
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
fn a_press_on_a_movable_row_that_lifts_nothing_keeps_the_field_and_its_selection() {
    for (hold, y, dy) in [(false, 60., 0.), (true, 60., 0.), (false, 60., 1.), (false, 180., 0.)] {
        let text = Cell::new(None);
        run(&FIELD_ROWS.replace("HOLD", &hold.to_string()), None, &[
            &|page| type_into_the_first_field(page),
            &|page| {
                down(page, 100., y, 1);
                if hold {
                    page.wait(0.1);
                }
                if dy != 0. {
                    drag(page, 100., y + dy);
                }
                up(page, 100., y + dy);
            },
            &|page| page.type_character("x"),
            &|_| text.set(Some(shown())),
        ]);
        assert_eq!(text.take(), Some(Some("Ax".to_owned())), "hold {hold}, {y}, {dy}");
    }
}

#[test]
#[ignore = "the led page does not do this yet"]
fn dragging_another_row_ends_the_editing_and_keeps_the_text() {
    for hold in [false, true] {
        let text = Cell::new(None);
        let (heard, _) = run(&FIELD_ROWS.replace("HOLD", &hold.to_string()), None, &[
            &|page| {
                click(page, 20., 20.);
                page.commit("Ada");
                page.compose("に", None);
            },
            &|page| down(page, 100., 60., 1),
            &|page| {
                if hold {
                    page.wait(1.);
                } else {
                    drag(page, 100., 140.);
                }
            },
            &|page| drag(page, 100., 140.),
            &|page| up(page, 100., 140.),
            &|page| page.wait(1.),
            &|_| text.set(Some(shown())),
        ]);
        assert_eq!(heard, [r#"move Int(0) Int(2) Text("Adaに")"#], "hold {hold}");
        assert_eq!(text.take(), Some(None), "hold {hold}");
    }
}

#[test]
fn a_field_inside_a_movable_row_owns_its_clicks_and_selection_drags() {
    let source = r#"
        state draft = "Ada Lovelace"
        VStack(spacing: 0) {
            for n in [0, 1] key n {
                HStack { TextField("Name", text: $draft).frame(width: 180, height: 40) }
            }.onMove { emit("move") }
            Spacer()
        }
    "#;
    let texts = RefCell::new(Vec::new());
    let (heard, _) = run(source, None, &[
        &|page| click(page, 24., 20.),
        &|page| {
            down(page, 24., 20., 1);
            drag(page, 130., 65.);
            up(page, 130., 65.);
        },
        &|page| {
            down(page, 24., 20., 2);
            up(page, 24., 20.);
        },
        &|page| page.type_character("x"),
        &|_| texts.borrow_mut().push(shown()),
    ]);
    assert_eq!(heard, Vec::<String>::new());
    assert_eq!(texts.take(), [Some("x Lovelace".to_owned())]);
}

#[test]
#[ignore = "the led page does not do this yet"]
fn a_field_of_an_inner_page_keeps_editing_until_the_row_lifts() {
    let child = r#"
        state rows = ["a", "b", "c", "d"]
        state fixed = "Ada"
        VStack(spacing: 0) {
            TextField("Name", text: $fixed).frame(width: 200, height: 40)
            for row in rows key row {
                Rect().frame(width: 200, height: 40).id(row).onTap { emit("tap", row) }
            }.onMove(hold: true) { emit("move", from, to, fixed) }
            Spacer()
        }
    "#;
    let texts = RefCell::new(Vec::new());
    let (_, heard) = run(r#"Media("screen:child").frame(width: 200, height: 200)"#, Some(child), &[
        &|page| {
            click(page, 100., 20.);
            press(page, "end");
        },
        &|page| click(page, 100., 60.),
        &|_| texts.borrow_mut().push(shown()),
        &|page| click(page, 100., 20.),
        &|page| {
            press(page, "end");
            page.compose("に", None);
        },
        &|page| down(page, 100., 60., 1),
        &|_| texts.borrow_mut().push(shown()),
        &|page| page.wait(1.),
        &|_| texts.borrow_mut().push(shown()),
        &|page| drag(page, 100., 140.),
        &|page| up(page, 100., 140.),
        &|page| page.wait(1.),
    ]);
    assert_eq!(texts.take(), [Some("Ada".to_owned()), Some("Adaに".to_owned()), None]);
    assert_eq!(heard, [r#"child tap Text("a")"#, r#"child move Int(0) Int(2) Text("Adaに")"#]);
}

#[test]
fn a_drag_inside_a_held_chip_keeps_the_drag_when_the_hold_is_due() {
    let source = r#"
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) { for chip in ["a", "b"] key chip { Rect().frame(width: 50, height: 40).id(chip).onDrag { emit("drag", ended) } }.onMove(hold: true) { emit("move", from, to) } }
            Spacer()
        }
    "#;
    let (heard, _) = run(source, None, &[
        &|page| down(page, 25., 20., 1),
        &|page| drag(page, 35., 20.),
        &|page| page.wait(1.),
        &|page| up(page, 35., 20.),
        &|page| down(page, 25., 20., 1),
        &|page| page.wait(0.4),
        &|page| drag(page, 40., 20.),
        &|page| drag(page, 75., 20.),
        &|page| up(page, 75., 20.),
        &|page| page.wait(1.),
    ]);
    assert_eq!(heard, ["drag Bool(false)", "drag Bool(true)", "move Int(0) Int(1)"]);
}

#[test]
fn a_row_of_an_inner_page_moves_and_cancels() {
    let child = r#"VStack(spacing: 0) {
        for row in ["a", "b", "c", "d"] key row { Rect().frame(width: 200, height: 40).id(row).onTap { emit("tap", row) } }.onMove { emit("move", from, to) }
        Spacer()
    }"#;
    let (_, heard) = run(r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Media("screen:child").frame(width: 200, height: 160) }"#, Some(child), &[
        &|page| down(page, 100., 60., 1),
        &|page| drag(page, 100., 100.),
        &|page| press(page, "escape"),
        &|page| up(page, 100., 100.),
        &|page| page.wait(1.),
        &|page| down(page, 100., 60., 1),
        &|page| drag(page, 100., 100.),
        &|page| up(page, 100., 100.),
        &|page| page.wait(1.),
    ]);
    assert_eq!(heard, ["child move Int(0) Int(1)"]);
}
