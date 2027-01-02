use super::{super::super::touch::{LoomHostFingerTarget, loom_host_send_finger}, *};

const DOWN: u32 = 0;
const HELD: u32 = 1;
const MOVED: u32 = 2;
const UP: u32 = 3;
const CANCELLED: u32 = 4;

thread_local! { static UNDER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }

extern "C" fn under(_: u32, x: f32, y: f32) -> LoomHostFingerTarget {
    LoomHostFingerTarget { page: UNDER.get(), x: x.into(), y: y.into(), in_scroll: false }
}

extern "C" fn pointer(kind: u32, x: f32, y: f32, button: u32, clicks: u32, modifiers: u32) {
    window::input(|host| (host.mouse)(kind, x, y, button, clicks, modifiers));
}

fn finger(page: &Page, kind: u32, x: f32, y: f32) -> bool {
    UNDER.set(page.0.id);
    loom_host_send_finger(kind, x, y, under, pointer)
}

#[derive(Clone, Copy)]
enum Act {
    Finger(u32, f32, f32, bool),
    Settle,
    Carries(bool),
}
use Act::{Carries, Finger, Settle};

fn touched(source: &str, acts: &[Act]) -> Vec<String> {
    film(source, [200., 200.], |index, page| {
        let Some(&act) = acts.get(index as usize) else { return (index as usize) < acts.len() + 2 };
        match act {
            Finger(kind, x, y, claims) => assert_eq!(finger(page, kind, x, y), claims, "{index} {source}"),
            Settle => page.wait(1.),
            Carries(carries) => assert_eq!(page.with(|page| page.is_reordering()), Some(carries), "{index}"),
        }
        true
    }).0
}

fn scrolling(rows: &str) -> String {
    format!(r#"ScrollView {{ VStack(spacing: 0) {{ {rows}; Rect().frame(width: 200, height: 400).id("rest") }} }}.frame(width: 200, height: 200)"#)
}

const ROWS: &str = r#"for row in ["a", "b", "c"] key row { Rect().frame(width: 200, height: 40).id(row).onTap { emit("tap", row) }.onMenu { emit("menu", row) } }"#;

#[test]
fn a_held_finger_moves_a_row_and_a_held_still_one_opens_its_menu() {
    for hold in [false, true] {
        let source = scrolling(&format!(r#"{ROWS}.onMove(hold: {hold}) {{ emit("move", from, to) }}"#));
        let heard = touched(&source, &[
            Finger(DOWN, 100., 10., false), Finger(HELD, 100., 10., true), Finger(MOVED, 100., 60., true), Settle,
            Finger(MOVED, 100., 95., true), Finger(UP, 100., 95., false), Settle, Settle,
            Finger(HELD, 100., 10., true), Finger(MOVED, 103., 10., true), Finger(UP, 103., 10., false), Settle,
        ]);
        assert_eq!(heard.len(), 2, "{hold} {heard:?}");
        assert_eq!(heard[0], "move Int(0) Int(2)", "{hold}");
        assert!(heard[1].starts_with("menu "), "{hold} {heard:?}");
    }
}

#[test]
fn a_cancelled_finger_puts_the_row_back() {
    let source = scrolling(r#"for row in ["a", "b", "c"] key row { Rect().frame(width: 200, height: 40).id(row).onTap { emit("tap") } }.onMove { emit("move", from, to) }"#);
    let heard = touched(&source, &[
        Finger(HELD, 100., 10., true), Finger(MOVED, 100., 60., true), Settle,
        Carries(true), Finger(CANCELLED, 100., 60., false), Settle, Settle, Carries(false),
    ]);
    assert_eq!(heard, [""; 0]);
}

#[test]
fn a_dragged_view_waits_for_the_hold_only_where_the_finger_has_another_use() {
    let drag = r#"Rect().frame(width: 200, height: 40).onDrag { emit("drag", str(round(dx)), ended) }"#;
    let cases = [
        (drag.to_owned(), true),
        (format!(r#"{drag}.onMenu {{ emit("menu") }}"#), false),
        (format!(r#"{drag}.onMenu {{ emit("menu") }}.onLongPress {{ emit("hold") }}"#), true),
        (scrolling(drag), false),
    ];
    for (view, at_once) in cases {
        let source = format!("ZStack(alignment: .topLeading) {{ {view} }}.frame(width: 200, height: 200)");
        let mut acts = vec![Finger(DOWN, 50., 20., at_once)];
        if !at_once {
            acts.push(Finger(HELD, 50., 20., true));
        }
        acts.extend([Finger(MOVED, 90., 20., true), Finger(UP, 90., 20., false)]);
        assert_eq!(touched(&source, &acts), [r#"drag Text("40") Bool(false)"#, r#"drag Text("40") Bool(true)"#], "{source}");
    }
}

const HELD_VIEW: &str = r#"Rect().frame(width: 200, height: 40).onTap { emit("tap") }.onLongPress { emit("hold") }.onDrag { emit("drag", str(round(dx)), ended) }"#;

#[test]
fn a_held_finger_runs_the_long_press_of_a_dragged_view_and_not_its_menu() {
    let on_view = format!(r#"ZStack(alignment: .topLeading) {{ {HELD_VIEW}.onMenu {{ emit("menu") }} }}.frame(width: 200, height: 200)"#);
    let around = format!(r#"ZStack(alignment: .topLeading) {{ {HELD_VIEW} }}.frame(width: 200, height: 200).onMenu {{ emit("menu") }}"#);
    let heard = touched(&on_view, &[
        Finger(DOWN, 50., 20., true), Finger(HELD, 50., 20., true), Settle, Finger(UP, 50., 20., false),
        Finger(DOWN, 50., 20., true), Finger(UP, 50., 20., false), Settle,
    ]);
    assert_eq!(heard, ["hold", "tap"]);
    for source in [on_view, around] {
        let dragged = vec!["hold", r#"drag Text("40") Bool(false)"#, r#"drag Text("40") Bool(true)"#];
        for (holds, x, heard_here) in [(false, 56., vec!["tap"]), (true, 56., vec!["hold"]), (true, 90., dragged)] {
            let mut acts = vec![Finger(DOWN, 50., 20., true), Finger(MOVED, 56., 20., true)];
            if holds {
                acts.extend([Finger(HELD, 56., 20., true), Settle]);
            }
            acts.extend([Finger(MOVED, x, 20., true), Finger(UP, x, 20., false), Settle]);
            assert_eq!(touched(&source, &acts), heard_here, "{holds} {x} {source}");
        }
    }
}

#[test]
fn a_slider_in_a_list_follows_a_finger_at_once() {
    let source = format!("state v = 0.0\n{}", scrolling(r#"Slider(value: $v, min: 0, max: 100).frame(width: 200, height: 20).onChange { v = newValue; emit("value", str(round(newValue / 25))) }"#));
    let mut heard = touched(&source, &[
        Finger(DOWN, 50., 10., true), Finger(MOVED, 150., 90., true), Finger(UP, 100., 90., false), Finger(MOVED, 20., 10., false),
        Finger(DOWN, 50., 100., false), Finger(HELD, 50., 100., false),
    ]);
    heard.dedup();
    assert_eq!(heard, [r#"value Text("1")"#, r#"value Text("3")"#, r#"value Text("2")"#]);
}

#[test]
fn a_seek_bar_hears_the_start_and_the_end_of_a_finger() {
    let source = r#"Slider(20.0, min: 0, max: 100, lineWidth: 4).frame(width: 200, height: 20).onScrub { emit("scrub", phase) }.onChange { emit("seek", str(round(newValue))) }"#;
    let heard = touched(source, &[Finger(DOWN, 50., 10., true), Finger(MOVED, 100., 10., true), Finger(UP, 100., 10., false)]);
    for phase in ["start", "end"] {
        assert_eq!(heard.iter().filter(|line| **line == format!(r#"scrub Text("{phase}")"#)).count(), 1, "{heard:?}");
    }
    assert_eq!(heard.iter().rev().find(|line| line.starts_with("seek")).map(String::as_str), Some(r#"seek Text("50")"#), "{heard:?}");
}

#[test]
fn controls_and_disabled_views_leave_the_finger_to_taps_and_scrolls() {
    let row = "Rect().frame(width: 200, height: 40)";
    for (state, view) in [
        ("", format!("{row}.onTap {{ }}")),
        ("", format!("{row}.onDrag {{ }}.disabled()")),
        ("", "Slider(0.5).frame(width: 200, height: 40)".into()),
        ("", "Toggle(true).frame(width: 200, height: 40).onChange { }".into()),
        ("state v = 0.5\n", "Slider(value: $v).frame(width: 200, height: 40).disabled()".into()),
        ("state v = 0.5\n", "Slider(value: $v).frame(width: 200, height: 40).disabled().onTap { }".into()),
        ("state t = \"\"\n", r#"VStack { TextField("Name", text: $t).frame(width: 200, height: 40) }.onDrag { }"#.into()),
        ("", format!("ZStack {{ {row}.onDrag {{ }}.yieldsToControls(); {row}.onTap {{ }} }}")),
        ("", format!("VStack {{ for i in [1, 2] key i {{ {row}.moveDisabled() }}.onMove {{ }} }}")),
    ] {
        let source = format!("{state}ZStack(alignment: .topLeading) {{ {view} }}.frame(width: 200, height: 200)");
        touched(&source, &[Finger(DOWN, 100., 20., false), Finger(HELD, 100., 20., false)]);
    }
}

#[test]
fn an_open_edit_menu_keeps_the_finger_from_a_slider() {
    let source = "state v = 0.0\nstate t = \"\"\nVStack(spacing: 0) { Slider(value: $v, min: 0, max: 100).onChange { v = newValue; emit(\"value\") }.frame(width: 200, height: 20); TextField(\"Name\", text: $t).frame(width: 200, height: 30); Spacer() }";
    let (heard, _) = film(source, [200., 200.], |index, page| {
        match index {
            0 => page.click([100., 35.], true),
            2 => {
                assert!(page.shows_menu() || page.has_popup());
                assert!(!finger(page, DOWN, 100., 10.));
            }
            3 => press(page, "escape"),
            5 => assert!(finger(page, DOWN, 100., 10.)),
            _ => (),
        }
        index < 6
    });
    assert!(!heard.is_empty());
}

#[test]
fn a_finger_asks_each_inner_page_at_its_own_place() {
    let window = r#"ZStack(alignment: .topLeading) {
        Media("slider").frame(width: 100, height: 20).margin(leading: 60, top: 10)
        Media("card").frame(width: 100, height: 40).margin(leading: 60, top: 40)
        Media("list").frame(width: 100, height: 60).margin(leading: 60, top: 100)
    }.frame(width: 200, height: 200, alignment: .topLeading)"#;
    let slider = r#"state v = 0.0
        Slider(value: $v, min: 0, max: 100).frame(width: 100, height: 20).onChange { v = newValue; emit("value", str(round(newValue / 10))) }"#;
    let card = r#"Rect().frame(width: 100, height: 40).onDrag { emit("drag", str(round(dx)), ended) }"#;
    let list = r#"ScrollView { VStack(spacing: 0) { Media("row").frame(width: 100, height: 40); Rect().frame(width: 100, height: 260) } }.fillWidth().fillHeight()"#;
    let heard = Heard::default();
    let (_, _) = film(window, [200., 200.], |index, page| {
        match index {
            0 => {
                _ = put_inside(page, "slider", slider, &heard, "slider");
                _ = put_inside(page, "card", card, &heard, "card");
                let held = put_inside(page, "list", list, &heard, "list");
                _ = put_inside(&held, "row", card, &heard, "row");
            }
            2 => assert!(!finger(page, DOWN, 30., 20.)),
            3 => assert!(finger(page, DOWN, 110., 20.)),
            4 => assert!(!finger(page, UP, 110., 20.)),
            5 => assert!(finger(page, DOWN, 80., 60.)),
            6 => assert!(finger(page, MOVED, 100., 60.)),
            7 => assert!(!finger(page, UP, 100., 60.)),
            8 => assert!(!finger(page, DOWN, 80., 120.)),
            9 => assert!(finger(page, HELD, 80., 120.)),
            10 => assert!(finger(page, MOVED, 100., 120.)),
            11 => assert!(!finger(page, UP, 100., 120.)),
            _ => (),
        }
        index < 13
    });
    assert_eq!(heard.take(), [
        r#"slider value Text("5")"#,
        r#"card drag Text("20") Bool(false)"#, r#"card drag Text("20") Bool(true)"#,
        r#"row drag Text("20") Bool(false)"#, r#"row drag Text("20") Bool(true)"#,
    ]);
}
