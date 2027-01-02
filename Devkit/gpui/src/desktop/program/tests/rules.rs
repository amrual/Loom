use super::{super::input::HELD, *};
use gpui::{LongPressEvent, ScrollDelta, ScrollEvent, TouchDragEvent, TouchPhase};

fn run(source: &str, size: [f32; 2], steps: &[&dyn Fn(&Page)]) -> Vec<String> {
    let mut next = 0;
    let (heard, _) = film(source, size, |_, page| {
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        page.wait(1. / 60.);
        step(page);
        true
    });
    heard.iter().map(|event| event.replace("Double(", "").replace("Bool(", "").replace("Text(\"", "").replace("Int(", "").replace(['"', ')'], "")).collect()
}

fn middle(page: &Page, row: usize) -> [f32; 2] {
    let (menu, [x, y]) = page.levels().swap_remove(0);
    let frame = menu.element_frame(&format!("menu.{row}")).expect("no row");
    [(x + frame.x + frame.width / 2.) as f32, (y + frame.y + frame.height / 2.) as f32]
}

fn right_click(page: &Page, x: f32, y: f32) {
    let (button, position, modifiers) = (MouseButton::Right, at(x, y), Modifiers::default());
    page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
    page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
}

const PRESSED: &str = r#"Rect().fillWidth().fillHeight().tapOnPress().onTap { emit("menu") }"#;

#[test]
fn a_press_that_opened_the_menu_picks_the_row_it_was_dragged_to_at_once() {
    let heard = run(PRESSED, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| {
            let [x, y] = middle(page, 0);
            mouse_at(page, x, y, true);
            let_go(page, x, y);
        },
        &|page| assert!(!page.has_popup()),
    ]);
    assert_eq!(heard, ["menu", "picked 0 0"]);
}

#[test]
fn a_quick_click_that_opened_the_menu_leaves_it_open() {
    let heard = run(PRESSED, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| let_go(page, 21., 21.),
        &|page| assert!(page.has_popup()),
    ]);
    assert_eq!(heard, ["menu"]);
}

#[test]
fn a_row_that_covers_the_press_is_picked_only_after_the_pointer_left_it() {
    let source = r#"ZStack(alignment: .topLeading) { Rect().frame(width: 300, height: 300).id("end").tapOnPress().onTap { emit("anchored") } }"#;
    let covered = |page: &Page| {
        let [x, y] = middle(page, 0);
        mouse_at(page, x + 6., y, true);
        let_go(page, x + 6., y);
    };
    let pressed = Cell::new([0.; 2]);
    let heard = run(source, [300., 300.], &[
        &|page| hold(page, 20., 20.),
        &|page| {
            pressed.set(middle(page, 0));
            let_go(page, 20., 20.);
        },
        &|page| {
            page.close_menu();
        },
        &|page| {
            let [x, y] = pressed.get();
            hold(page, x, y);
        },
        &covered,
        &|page| {
            assert!(page.has_popup());
            page.close_menu();
        },
        &|page| {
            let [x, y] = pressed.get();
            hold(page, x + 51., y);
        },
        &|page| {
            let [x, y] = pressed.get();
            mouse_at(page, x + 49., y, true);
            let_go(page, x + 49., y);
        },
        &|page| assert!(page.has_popup()),
    ]);
    assert_eq!(heard, ["anchored", "closed", "anchored", "closed", "anchored"]);
}

#[test]
fn a_right_press_dragged_to_a_row_and_let_go_at_once_leaves_the_menu_open() {
    let source = r#"Rect().fillWidth().fillHeight().onMenu { emit("menu") }"#;
    let (button, modifiers) = (MouseButton::Right, Modifiers::default());
    let heard = run(source, [300., 300.], &[
        &|page| page.input(PlatformInput::MouseDown(MouseDownEvent { button, position: at(20., 20.), modifiers, click_count: 1, first_mouse: false })),
        &|page| {
            let [x, y] = middle(page, 0);
            page.input(PlatformInput::MouseMove(MouseMoveEvent { position: at(x, y), pressed_button: Some(button), modifiers }));
            page.input(PlatformInput::MouseUp(MouseUpEvent { button, position: at(x, y), modifiers, click_count: 1 }));
        },
        &|page| assert!(page.has_popup()),
    ]);
    assert_eq!(heard, ["menu"]);
}

#[test]
fn a_menu_opened_again_as_one_closes_keeps_the_page_below_from_hovering() {
    let source = r#"
        VStack(spacing: 0) {
            for row in range(3) key row {
                Rect().frame(width: 300, height: 100).onHover { emit("row", row, hovering) }.tapOnPress().onMenu { emit("menu") }
            }
        }
    "#;
    let heard = run(source, [300., 300.], &[
        &|page| mouse_at(page, 250., 20., false),
        &|page| right_click(page, 250., 20.),
        &|page| mouse_at(page, 20., 250., false),
        &|page| {
            page.close_menu();
            assert_eq!(page.open_menu(Rc::new(Rows(vec![4], vec![])), None, true), Ok(true));
        },
        &|_| (),
        &|page| assert!(page.has_popup()),
    ]);
    assert_eq!(heard, ["row 0 true", "menu", "closed"]);
}

#[test]
fn what_lies_under_the_pointer_is_hovered_when_the_menu_closes() {
    let source = r#"
        VStack(spacing: 0) {
            for row in range(3) key row {
                Rect().frame(width: 300, height: 100).onHover { emit("row", row, hovering) }.tapOnPress().onMenu { emit("menu") }
            }
        }
    "#;
    let heard = run(source, [300., 300.], &[
        &|page| mouse_at(page, 250., 20., false),
        &|page| right_click(page, 250., 20.),
        &|page| mouse_at(page, 20., 250., false),
        &|page| press(page, "escape"),
        &|_| (),
        &|_| (),
    ]);
    assert_eq!(heard, ["row 0 true", "menu", "closed", "row 0 false", "row 2 true"]);
}

#[test]
fn a_screen_reader_hears_the_selected_row_of_the_menu_as_focused() {
    let source = r#"Rect().frame(width: 40, height: 40).tapOnPress().onTap { emit("menu") }"#;
    let focused = || screen_access::told_for_test().into_iter().filter(|node| node.3 & screen_access::FOCUSED != 0).map(|node| (node.2[1], node.2[3])).collect::<Vec<_>>();
    run(source, [300., 300.], &[
        &|page| click(page, 20., 20.),
        &|page| {
            screen_access::set_active_for_test(true);
            page.describe();
            assert_eq!(focused(), []);
            press(page, "down");
        },
        &|page| {
            screen_access::set_active_for_test(true);
            page.describe();
            let (menu, corner) = page.levels().swap_remove(0);
            let frame = menu.element_frame("menu.0").unwrap();
            assert_eq!(focused(), [((corner[1] + frame.y) as f32, frame.height as f32)]);
            screen_access::set_active_for_test(false);
        },
    ]);
}

fn swipe(page: &Page, x: f32, y: f32, dx: f32, phase: TouchPhase) {
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(at(dx, 0.)), touch_phase: phase, ..Default::default() }));
}

const PAGES: &str = r#"
    state page = 0
    Pager(selection: $page) {
        Rect().onHover { emit("first", hovering) }
        Rect().onHover { emit("second", hovering) }
    }.frame(width: 200, height: 200).onChange { emit("turned", newValue) }
"#;

#[test]
fn a_touchpad_swipe_turns_a_pager_and_the_page_that_came_is_hovered_once() {
    let mut steps: Vec<&dyn Fn(&Page)> = vec![
        &|page| swipe(page, 100., 100., 0., TouchPhase::Started),
        &|page| swipe(page, 100., 100., -60., TouchPhase::Moved),
        &|page| swipe(page, 100., 100., -60., TouchPhase::Moved),
        &|page| swipe(page, 100., 100., 0., TouchPhase::Ended),
    ];
    steps.extend([&(|page: &Page| page.wait(0.2)) as &dyn Fn(&Page); 8]);
    let heard = run(PAGES, [200., 200.], &steps);
    assert_eq!(heard, ["first true", "first false", "second true", "turned 1"]);
}

#[test]
fn a_wheel_step_tells_the_view_that_left_the_resting_pointer_and_the_one_that_came() {
    let source = r#"
        ScrollView {
            VStack(spacing: 0) {
                Rect().fillWidth().frame(height: 40).onHover { emit("pad", hovering, x, y) }
                Rect().frame(width: 200, height: 400)
            }
        }.frame(width: 200, height: 200)
    "#;
    let heard = run(source, [200., 200.], &[
        &|page| mouse_at(page, 10., 20., false),
        &|page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(10., 20.), delta: ScrollDelta::Pixels(at(0., -60.)), ..Default::default() })),
        &|_| (),
    ]);
    assert_eq!(heard, ["pad true 10.0 20.0", "pad false 10.0 80.0"]);
}

fn finger(page: &Page, phase: TouchPhase, x: f32, y: f32) {
    page.input(PlatformInput::TouchDrag(TouchDragEvent { phase, start_position: at(x, y), position: at(x, y) }));
}

fn held(page: &Page, x: f32, y: f32) {
    page.input(PlatformInput::LongPress(LongPressEvent { position: at(x, y), phase: TouchPhase::Started, ..Default::default() }));
}

fn rows(hold: bool) -> String {
    format!(r#"
        ScrollView {{
            VStack(spacing: 0) {{
                for row in ["a", "b", "c"] key row {{ Rect().frame(width: 200, height: 40).onTap {{ emit("tap", row) }}.onMenu {{ emit("menu", row) }} }}.onMove(hold: {hold}) {{ emit("move", from, to) }}
                Rect().frame(width: 200, height: 400)
            }}
        }}.frame(width: 200, height: 200)
    "#)
}

#[test]
fn a_held_finger_lifts_a_row_that_waits_for_a_hold() {
    for hold in [true, false] {
        let heard = run(&rows(hold), [200., 200.], &[
            &|page| finger(page, TouchPhase::Started, 100., 10.),
            &|page| held(page, 100., 10.),
            &|page| finger(page, TouchPhase::Moved, 100., 60.),
            &|page| page.wait(0.5),
            &|page| finger(page, TouchPhase::Moved, 100., 95.),
            &|page| finger(page, TouchPhase::Ended, 100., 95.),
            &|page| page.wait(1.),
            &|_| (),
        ]);
        assert_eq!(heard, ["move 0 2"], "hold {hold}");
    }
}

#[test]
fn a_held_and_still_finger_opens_the_menu_of_a_row_that_waits_for_a_hold() {
    for hold in [true, false] {
        let heard = run(&rows(hold), [200., 200.], &[
            &|page| finger(page, TouchPhase::Started, 100., 10.),
            &|page| held(page, 100., 10.),
            &|page| finger(page, TouchPhase::Moved, 103., 10.),
            &|page| finger(page, TouchPhase::Ended, 103., 10.),
            &|page| page.wait(1.),
            &|_| (),
        ]);
        assert_eq!(heard, ["menu a"], "hold {hold}");
    }
}

#[test]
fn a_finger_that_held_a_dragged_view_and_moved_holds_and_then_drags() {
    let source = r#"ZStack(alignment: .topLeading) {
        Rect().frame(width: 200, height: 40).onTap { emit("tap") }.onLongPress { emit("hold") }.onMenu { emit("menu") }.onDrag { emit("drag", round(dx), ended) }
    }.frame(width: 200, height: 200)"#;
    let heard = run(source, [200., 200.], &[
        &|page| finger(page, TouchPhase::Started, 50., 20.),
        &|page| finger(page, TouchPhase::Moved, 56., 20.),
        &|page| held(page, 56., 20.),
        &|page| page.wait(1.),
        &|page| finger(page, TouchPhase::Moved, 90., 20.),
        &|page| finger(page, TouchPhase::Ended, 90., 20.),
        &|_| (),
    ]);
    assert_eq!(heard, ["hold", "drag 40 false", "drag 40 true"]);
}

#[test]
fn a_repeated_end_during_a_live_scroll_jumps_at_once() {
    let source = r#"
        on liveScroll(phase, y, id, t) { emit("live", phase, y) }
        ScrollView { Rect().frame(height: 720) }.id("feed").frame(width: 200, height: 200)
    "#;
    let heard = run(source, [200., 200.], &[
        &|page| page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta: ScrollDelta::Pixels(at(0., -20.)), ..Default::default() })),
        &|page| page.key("end", HELD),
        &|page| page.wait(0.1),
        &|page| page.wait(1.),
        &|_| (),
    ]);
    assert_eq!(heard, ["live began 0.0", "live changed 20.0", "live changed 520.0", "live ended 520.0"]);
}

#[test]
fn a_right_press_on_a_page_inside_clears_the_selection_of_the_page_below() {
    let source = r#"VStack(spacing: 0) { Text("Hello").selectable().frame(width: 200, height: 40); Media("one").frame(width: 200, height: 150) }.frame(width: 200, height: 190)"#;
    let child = r#"Rect().fillWidth().fillHeight().onMenu { emit("menu") }"#;
    let drag_over = |page: &Page| {
        hold(page, 2., 20.);
        mouse_at(page, 100., 20., true);
        mouse_at(page, 198., 20., true);
        let_go(page, 198., 20.);
    };
    let heard = Heard::default();
    let told = heard.clone();
    run(source, [200., 190.], &[
        &|page| _ = put_inside(page, "one", child, &told, "child"),
        &drag_over,
        &|page| assert!(loom_bridge::selected_text(page.0.id).is_some(), "nothing was selected"),
        &|page| right_click(page, 100., 100.),
        &|page| assert_eq!(loom_bridge::selected_text(page.0.id), None),
    ]);
    assert_eq!(heard.take(), ["child menu"]);
}

#[test]
fn a_right_press_on_selected_text_beside_a_page_inside_keeps_the_selection() {
    let source = r#"VStack(spacing: 0) { Text("Hello").selectable().frame(width: 200, height: 40); Media("one").frame(width: 200, height: 150) }.frame(width: 200, height: 190)"#;
    let heard = Heard::default();
    let told = heard.clone();
    run(source, [200., 190.], &[
        &|page| _ = put_inside(page, "one", r#"Rect().fillWidth().fillHeight()"#, &told, "child"),
        &|page| {
            hold(page, 2., 20.);
            mouse_at(page, 198., 20., true);
            let_go(page, 198., 20.);
        },
        &|page| right_click(page, 100., 20.),
        &|page| assert!(loom_bridge::selected_text(page.0.id).is_some()),
    ]);
}

#[test]
fn a_page_swipe_keeps_its_pager_when_a_packet_comes_late() {
    let source = r#"
        state page = 0
        ZStack {
            Pager(selection: $page) { Rect(); Rect().frame(width: 200, height: 200).blocksPaging() }.frame(width: 200, height: 200).onChange { emit("turned", newValue) }
        }
    "#;
    let pass = |page: &Page| _ = page.scroll([180., 100.], [-20., 0.], true, 0);
    let late = |page: &Page| {
        page.wait(0.045);
        pass(page);
    };
    let settled = |page: &Page| page.wait(1.);
    let back = |page: &Page| _ = page.scroll([100., 100.], [120., 0.], true, 0);
    let steps: [&dyn Fn(&Page); 11] = [&pass, &pass, &late, &pass, &pass, &pass, &settled, &settled, &back, &settled, &settled];
    assert_eq!(run(source, [200., 200.], &steps), ["turned 1"]);
}

#[test]
fn steps_without_phases_turn_a_pager_sideways_only() {
    let source = "state page = 0\nPager(selection: $page) { Rect(); Rect() }.frame(width: 200, height: 200).onChange { emit(\"turned\", newValue) }";
    for (by, expected) in [([-20., 0.], &["turned 1"][..]), ([0., -20.], &[][..])] {
        let pass = |page: &Page| _ = page.scroll([100., 100.], by, true, 0);
        let settled = |page: &Page| page.wait(1.);
        let steps: [&dyn Fn(&Page); 8] = [&pass, &pass, &pass, &pass, &pass, &pass, &settled, &settled];
        assert_eq!(run(source, [200., 200.], &steps), expected, "{by:?}");
    }
}

#[test]
fn steps_without_phases_turn_a_pager_of_a_page_inside() {
    let heard = Heard::default();
    let told = heard.clone();
    let pass = |page: &Page| _ = page.scroll([100., 100.], [-20., 0.], true, 0);
    let settled = |page: &Page| page.wait(1.);
    let embed = |page: &Page| _ = put_inside(page, "child", "state page = 0\nPager(selection: $page) { Rect(); Rect() }.fillWidth().fillHeight().onChange { emit(\"turned\", newValue) }", &told, "child");
    let steps: [&dyn Fn(&Page); 10] = [&embed, &settled, &pass, &pass, &pass, &pass, &pass, &pass, &settled, &settled];
    run(r#"Media("child").frame(width: 200, height: 200)"#, [200., 200.], &steps);
    assert_eq!(heard.take(), ["child turned Int(1)"]);
}

const ROWS: &str = "ScrollView { VStack(spacing: 0) { for row in range(25) key row { Rect().frame(width: 200, height: 40).onTap { emit(\"tap\", row) } } } }.fillWidth().fillHeight()";

fn scrolled(page: &Page, x: f64, y: f64) -> f64 {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x, y }).first().map_or(0., |place| place[1])
}

#[test]
fn a_selection_dragged_over_the_bar_leaves_it_alone_and_a_bar_drag_keeps_the_selection() {
    let source = format!("ScrollView {{ Text(\"{}\").selectable() }}.fillWidth().fillHeight()", "word ".repeat(400));
    let selected = std::cell::RefCell::new(None);
    let heard = run(&source, [200., 200.], &[
        &|page| hold(page, 20., 10.),
        &|page| mouse_at(page, 195., 60., true),
        &|page| {
            assert_eq!(scrolled(page, 100., 100.), 0.);
            let_go(page, 195., 60.);
        },
        &|page| {
            *selected.borrow_mut() = loom_bridge::selected_text(page.0.id);
            assert!(selected.borrow().is_some(), "nothing was selected");
        },
        &|page| hold(page, 195., 12.),
        &|page| mouse_at(page, 100., 60., true),
        &|page| let_go(page, 100., 60.),
        &|page| {
            assert!(scrolled(page, 100., 100.) > 0.);
            assert_eq!(loom_bridge::selected_text(page.0.id), *selected.borrow());
        },
    ]);
    assert_eq!(heard, [""; 0]);
}

#[test]
fn a_bar_of_a_page_inside_and_the_one_around_it_keep_their_drags() {
    let source = r#"HStack(spacing: 0) {
        Media("child").frame(width: 100, height: 200)
        ScrollView { Media("other").frame(width: 100, height: 1000) }.frame(width: 100, height: 200)
    }.frame(width: 200, height: 200)"#;
    let heard = Heard::default();
    let mut inside = None;
    let mut kept = 0.;
    let (outer, _) = film(source, [200., 200.], |index, page| {
        page.wait(1. / 60.);
        match (index, &inside) {
            (0, _) => {
                let child = put_inside(page, "child", &ROWS.replace("width: 200", "width: 100"), &heard, "child");
                inside = Some((child, put_inside(page, "other", "Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }", &heard, "other")));
            }
            (1, _) => {}
            (2, _) => hold(page, 95., 10.),
            (3, _) => mouse_at(page, 95., 90., true),
            (4, Some((child, _))) => {
                assert!(scrolled(child, 50., 100.) > 0.);
                mouse_at(page, 150., 90., true);
                kept = scrolled(child, 50., 100.);
                assert!(kept > 0.);
            }
            (5, _) => mouse_at(page, 150., 90., false),
            (6, Some((child, _))) => {
                mouse_at(page, 150., 150., true);
                assert_eq!(scrolled(child, 50., 100.), kept);
                let_go(page, 150., 150.);
            }
            (7, _) => hold(page, 195., 10.),
            (8, _) => mouse_at(page, 50., 90., true),
            (9, _) => let_go(page, 50., 90.),
            (10, Some((child, _))) => assert_eq!((scrolled(page, 150., 100.), scrolled(child, 50., 100.)), (400., kept)),
            _ => return false,
        }
        true
    });
    assert_eq!((outer, heard.take()), (Vec::new(), Vec::new()));
}

#[test]
fn a_bar_drag_in_a_page_inside_keeps_the_focus_of_a_field_around_it() {
    let source = r#"
        state note = ""
        VStack(spacing: 0) {
            TextField("Note", text: $note).frame(width: 200, height: 40).onFocus { emit("focus", focused) }
            Media("child").frame(width: 200, height: 160)
        }.frame(width: 200, height: 200)
    "#;
    let heard = Heard::default();
    let mut inside = None;
    let (outer, _) = film(source, [200., 200.], |index, page| {
        page.wait(1. / 60.);
        match (index, &inside) {
            (0, _) => inside = Some(put_inside(page, "child", ROWS, &heard, "child")),
            (1, _) => click(page, 100., 20.),
            (2, _) => hold(page, 195., 60.),
            (3, _) => mouse_at(page, 195., 120., true),
            (4, _) => let_go(page, 195., 120.),
            (5, Some(child)) => {
                let place = loom_bridge::scroll_places(child.0.id, loom_bridge::Point { x: 100., y: 80. })[0];
                assert!(place[1] > 0., "{place:?}");
            }
            _ => return false,
        }
        true
    });
    assert_eq!((outer, heard.take()), (vec!["focus Bool(true)".to_owned()], Vec::new()));
}

#[test]
fn a_press_on_the_bar_of_the_same_page_keeps_the_typing_of_its_field() {
    let source = format!(r#"
        state note = ""
        VStack(spacing: 0) {{
            TextField("Note", text: $note).frame(width: 200, height: 40).onFocus {{ emit("focus", focused) }}
            {ROWS}
        }}.frame(width: 200, height: 200)
    "#);
    let heard = run(&source, [200., 200.], &[
        &|page| click(page, 100., 20.),
        &|page| hold(page, 195., 60.),
        &|page| mouse_at(page, 195., 120., true),
        &|page| let_go(page, 195., 120.),
        &|page| assert!(scrolled(page, 100., 120.) > 0.),
    ]);
    assert_eq!(heard, ["focus true"]);
}
