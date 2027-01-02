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
