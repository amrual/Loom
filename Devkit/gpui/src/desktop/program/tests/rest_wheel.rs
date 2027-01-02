use super::*;

const ROOM: &str = r#"
    on windowInput(kind, dx, dy, phase) { emit("window", kind, phase) }
    ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()
"#;
const HANDLED: &str = r#"Rect().fillWidth().fillHeight().onScroll { emit("view", phase) }"#;

fn swept(ends: bool, source: &str, size: [f32; 2], by: [f64; 2]) -> Vec<String> {
    let heard = watched(source, size, |index, page, _| {
        window::end_scroll_at_rest(ends);
        page.wait(1. / 60.);
        match index {
            0 | 1 => {}
            2..=5 => page.wheel_by([100., 50.], by),
            6..=8 => page.wait(0.5),
            _ => return false,
        }
        true
    });
    heard.iter().map(|event| event.replace("Double(", "").replace("Text(\"", "").replace("Int(", "").replace(['"', ')'], "").trim().to_string()).collect()
}

#[test]
fn the_window_hears_the_end_of_a_scroll_once_where_a_rest_ends_it() {
    for (ends, count) in [(true, 1), (false, 0)] {
        let heard = swept(ends, ROOM, [200., 100.], [0., -20.]);
        assert_eq!(heard.iter().filter(|event| event.ends_with("ended")).count(), count, "{heard:?}");
    }
}

#[test]
fn a_view_that_reads_the_wheel_hears_the_end_of_a_scroll_where_a_rest_ends_it() {
    for (ends, count) in [(true, 1), (false, 0)] {
        let heard = swept(ends, HANDLED, [200., 100.], [0., -20.]);
        assert_eq!(heard.iter().filter(|event| event.ends_with("ended")).count(), count, "{heard:?}");
    }
}

#[test]
fn a_page_in_a_row_that_scrolls_away_under_its_own_scroll_hears_the_end() {
    let window = "state pushed = false\nScrollView { VStack(spacing: 0) { if pushed { Rect().frame(width: 200, height: 500) }; for i in range(10) { Media(\"r\\(i)\").frame(width: 200, height: 100) } } }.fillWidth().fillHeight()";
    let row = "Rect().fillWidth().fillHeight().onScroll { emit(\"row\", phase) }";
    let inner = Heard::default();
    watched(window, [200., 100.], |index, page, _| {
        page.wait(1. / 60.);
        match index {
            0 => _ = put_inside(page, "r0", row, &inner, "row"),
            1 | 2 => {}
            3 | 4 => page.wheel_by([100., 50.], [0., -20.]),
            5 => assert!(page.set("pushed", Input::Bool(true))),
            6..=8 => {}
            _ => return false,
        }
        true
    });
    let heard = inner.take();
    assert!(heard.iter().any(|event| event.contains("ended") || event.contains("cancelled")), "{heard:?}");
}

fn told(heard: Vec<String>) -> Vec<String> {
    heard.iter().map(|event| event.replace("Double(", "").replace("Bool(", "").replace("Text(\"", "").replace("Int(", "").replace(['"', ')'], "")).collect()
}

#[test]
fn a_view_that_reads_the_wheel_hears_every_step_once_with_its_glide() {
    let source = r#"Rect().fillWidth().fillHeight().onScroll { emit("view", phase, momentumPhase, dy) }"#;
    let heard = watched(source, [200., 80.], |index, page, _| {
        page.wait(1. / 60.);
        let turn = |dy: f32, touch_phase| page.input(PlatformInput::Scroll(gpui::ScrollEvent { position: at(100., 40.), delta: gpui::ScrollDelta::Pixels(at(0., dy)), touch_phase, ..Default::default() }));
        match index {
            0 => {}
            1 | 2 => turn(-20., gpui::TouchPhase::Moved),
            3 => turn(0., gpui::TouchPhase::Ended),
            4 | 5 => _ = page.glide([100., 40.], [0., -5.]),
            6 => _ = page.glide([100., 40.], [0., 0.]),
            7 => page.scroll([100., 40.], [0., -40.], false, 0),
            _ => return false,
        }
        true
    });
    assert_eq!(told(heard), ["view began  -20.0", "view changed  -20.0", "view ended  0.0", "view  began -5.0", "view  changed -5.0", "view  ended 0.0", "view   -1.0"]);
}

#[test]
fn a_view_hears_a_new_scroll_after_a_list_whose_scroll_never_ended() {
    let source = r#"VStack(spacing: 0) { ScrollView { Rect().frame(height: 900) }.frame(height: 40); Rect().frame(height: 40).fillWidth().onScroll { emit("view", phase) } }"#;
    let heard = watched(source, [200., 80.], |index, page, _| {
        window::end_scroll_at_rest(true);
        page.wait(1. / 60.);
        match index {
            0 => {}
            1 => page.wheel_by([100., 20.], [0., -20.]),
            2 => page.wait(1.),
            3 => page.wheel_by([100., 60.], [0., -20.]),
            _ => return false,
        }
        true
    });
    assert_eq!(told(heard), ["view began"]);
}

#[test]
fn a_notch_passes_on_to_the_window_at_the_end_of_the_list_of_an_inner_page() {
    let source = r#"ScrollView { VStack { Media("child").frame(width: 200, height: 60); Rect().frame(width: 200, height: 300).onTap { emit("below") } } }"#;
    let child = r#"ScrollView { Rect().frame(width: 200, height: 200).onTap { emit("card") } }"#;
    let inner = Heard::default();
    let window = watched(source, [200., 200.], |index, page, _| {
        page.wait(1. / 60.);
        match index {
            0 => _ = put_inside(page, "child", child, &inner, "child"),
            1 => {}
            2 | 4 | 6 => page.scroll([50., 30.], [0., -100.], false, 0),
            3 | 5 | 7 => {
                page.wait(2.);
                click(page, 50., 30.);
            }
            _ => return false,
        }
        true
    });
    let heard = inner.take();
    assert!(heard.len() == 2 && heard.iter().all(|event| event.ends_with("card")), "{heard:?}");
    assert!(window.len() == 1 && window[0].ends_with("below"), "{window:?}");
}
