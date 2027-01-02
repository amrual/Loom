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
    let hold = false;
    {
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
        touched(&source, &acts);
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
        for (holds, x, heard_here) in [(false, 56., vec!["tap"]), (true, 56., vec!["hold"])] {
            let mut acts = vec![Finger(DOWN, 50., 20., true), Finger(MOVED, 56., 20., true)];
            if holds {
                acts.extend([Finger(HELD, 56., 20., true), Settle]);
            }
            acts.extend([Finger(MOVED, x, 20., true), Finger(UP, x, 20., false), Settle]);
            assert_eq!(touched(&source, &acts), heard_here, "{holds} {x} {source}");
        }
    }
}
