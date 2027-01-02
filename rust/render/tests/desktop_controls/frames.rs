use crate::{desktop_input::Screen, pointer::surface};
use loom_runtime::{model::Value, session::Input};

fn milliseconds(screen: &mut Screen, times: &[f64]) -> Vec<f64> {
    let read = |time: &f64| {
        screen.frame_at(*time);
        match screen.value("ms") {
            Value::Int(ms) => ms as f64,
            Value::Double(ms) => ms,
            other => panic!("{other:?}"),
        }
    };
    times.iter().map(read).collect()
}

#[test]
fn a_frame_source_follows_the_frames_and_wakes_the_window_only_while_it_runs() {
    let mut screen = Screen::open(
        r#"import time
state on = true
state ms = 0 from time.frame(0, 0, on)
Text("\(ms)").fillWidth().fillHeight().onTap { on = !on }"#,
        surface(200., 100.),
    );
    let sleeps = |screen: &Screen| {
        let (immediate, due) = screen.page.motion_schedule();
        !immediate && due.is_infinite()
    };
    assert_eq!(milliseconds(&mut screen, &[0., 0.1, 0.2, 0.25]), [0., 100., 200., 250.]);
    assert!(!sleeps(&screen));
    screen.click(50., 50.);
    assert_eq!(milliseconds(&mut screen, &[0.3, 0.4]), [300., 300.]);
    assert!(sleeps(&screen));
    screen.click(50., 50.);
    assert_eq!(milliseconds(&mut screen, &[5., 5.1]), [300., 400.]);
}

#[test]
fn a_loop_outside_the_page_asks_for_no_frames() {
    for (x, wakes) in [(500, false), (100, true)] {
        let mut screen = Screen::open(
            &format!(
                r##"ZStack {{ Rect().fill("#008844").frame(width: 8, height: 8).offset(x: {x}).keyframes(opacity: [1, 0.2], duration: 1, repeat: true) }}.fillWidth().fillHeight()"##
            ),
            surface(200., 100.),
        );
        for time in [1., 1.02, 2.] {
            screen.frame_at(time);
            let shown = screen.page.snapshot().unwrap();
            assert_eq!(shown.display.drawing().unwrap().next_wake().is_some(), wakes, "{x} at {time}");
        }
    }
}

#[test]
fn a_tab_in_the_same_frame_as_a_click_marks_one_row() {
    let mut screen = Screen::open(
        r#"state items = []
state active = -1
VStack(spacing: 0) {
    Rect().frame(height: 20).fillWidth().focusable(false).onTap { active = 7 }
    ScrollView {
        List {
            for it in items key it.id {
                HStack {
                    TextField("Name").id("field\(it.id)").onFocus { if focused { active = it.id } }
                    Text("Editing").id("mark\(it.id)").hidden(active != it.id)
                }.frame(height: 30)
            }
        }
    }.frame(height: 100)
}"#,
        surface(200., 120.),
    );
    let ids: Vec<_> = (0..200).map(|id| [("id", Input::Int(id))]).collect();
    let rows: Vec<_> = ids.iter().map(|row| Input::Record(row)).collect();
    screen.set("items", Input::List(&rows));
    screen.frame();
    screen.click(100., 10.);
    assert_eq!(screen.value("active"), Value::Int(7));
    screen.tab();
    screen.frame();
    assert_eq!(screen.value("active"), Value::Int(0));
    let first = screen.element("mark0");
    let shown = screen.page.snapshot().unwrap();
    let marks: Vec<_> = shown.access.iter().filter(|node| node.label == "Editing").map(|node| node.element).collect();
    assert_eq!(marks, [first]);
}
