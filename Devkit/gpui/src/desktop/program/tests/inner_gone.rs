use super::*;

type Step<'a> = &'a dyn Fn(&Page);

const HELD_AT: [f32; 2] = [15., 47.];
const WAYS: [&str; 2] = ["removed", "hidden"];
const AROUND: &str = r#"
    state gone = ""
    VStack(spacing: 0) {
        if gone != "removed" { Media("one").frame(width: 200, height: 100).hidden(gone == "hidden") }
    }.frame(width: 200, height: 100).onDoubleTap { emit("around") }
"#;
const SLIDER: &str = "Slider(0, min: 0, max: 100).frame(width: 200, height: 100)";

const CONTROLS: [&str; 8] = [
    "Slider(0, min: 0, max: 100).frame(width: 200, height: 100)",
    "Slider(0, min: 0, max: 100, knob: 16).frame(width: 200, height: 100)",
    "Slider(0, min: 0, max: 100, lineWidth: 3).linear([:]).frame(width: 200, height: 100)",
    r#"Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": false]).frame(width: 200, height: 100).onScrub { if phase == "move" { emit("move") } }"#,
    "Slider(50, min: 0, max: 100, vertical: true).frame(width: 30, height: 100)",
    r#"StepSlider(value: 0, steps: ["A", "B", "C"]).padding(h: 14, v: 12).frame(width: 200, height: 70)"#,
    r##"ColorPicker(color: "#2481cc").frame(width: 200, height: 100)"##,
    "ChartPreview(type: .line, series: series, x: days, range: [0.0, 0.4]).frame(width: 200, height: 100)",
];

fn control(view: &str) -> String {
    format!(r#"
        state days = [1704067200.0, 1704153600.0, 1704240000.0]
        state series = [["id": "a", "name": "A", "values": [1.0, 3.0, 2.0]]]
        VStack(spacing: 0, alignment: .leading) {{ HStack(spacing: 0) {{ {view}.onChange {{ emit("change") }} }} }}"#)
}

fn played(outer: &str, inner: &str, steps: &[Step<'_>]) -> Vec<String> {
    let heard = Heard::default();
    let (around, _) = film(outer, [200., 100.], |index, page| {
        if index == 0 {
            put_inside(page, "one", inner, &heard, "one");
            return true;
        }
        steps.get(index as usize - 1).inspect(|step| step(page)).is_some()
    });
    [around, heard.take()].concat()
}

fn change(page: &Page, gone: &'static str) {
    assert!(page.set("gone", Input::Text(gone)));
}

#[test]
fn a_drag_in_an_inner_page_that_went_away_changes_nothing() {
    for view in CONTROLS {
        let [start, end] = if view.contains("vertical") { [[15., 10.], [15., 12.]] } else { [HELD_AT, [185., 20.]] };
        let drag = |gone: &'static str, moves: bool| {
            played(AROUND, &control(view), &[
                &|page| hold(page, start[0], start[1]),
                &|page| change(page, gone),
                &|_| (),
                &|page| if moves {
                    mouse_at(page, end[0], end[1], true);
                    let_go(page, end[0], end[1]);
                },
                &|page| page.wait(1.),
                &|_| (),
            ])
        };
        assert_ne!(drag("", true), drag("", false), "{view}");
        for gone in WAYS {
            assert_eq!(drag(gone, true), drag(gone, false), "{gone} {view}");
        }
    }
}

#[test]
fn a_drag_in_an_inner_page_that_scrolled_away_goes_on() {
    for list in [
        r#"VStack(spacing: 0) { Media("one").frame(width: 200, height: 100); Rect().frame(width: 200, height: 8000) }"#,
        r#"List(spacing: 0) { for row in range(200) key row { if row == 0 { Media("one").frame(width: 200, height: 100) } else { Rect().frame(width: 200, height: 40) } } }"#,
    ] {
        let heard = played(&format!("ScrollView {{ {list} }}.frame(width: 200, height: 100)"), &control(SLIDER), &[
            &|page| hold(page, HELD_AT[0], HELD_AT[1]),
            &|page| page.wheel_by([15., 47.], [0., -4000.]),
            &|_| (),
            &|_| (),
            &|page| mouse_at(page, 185., 47., true),
            &|_| (),
        ]);
        assert_eq!(heard.last().map(String::as_str), Some("one change"), "{list} {heard:?}");
    }
}

#[test]
fn a_scrub_in_an_inner_page_that_went_away_reports_no_end() {
    let slider = r#"Slider(0, min: 0, max: 100, lineWidth: 3).linear(["live": false]).frame(width: 200, height: 100).onScrub { if phase == "end" { emit("end") } }"#;
    for gone in ["", "removed", "hidden"] {
        let heard = played(AROUND, &control(slider), &[
            &|page| hold(page, HELD_AT[0], HELD_AT[1]),
            &|page| change(page, gone),
            &|_| (),
            &|page| let_go(page, HELD_AT[0], HELD_AT[1]),
            &|_| (),
        ]);
        assert_eq!(heard.iter().filter(|event| *event == "one end").count(), usize::from(gone.is_empty()), "{gone} {heard:?}");
    }
}

#[test]
fn a_click_in_an_inner_page_that_went_away_does_nothing() {
    for (handler, clicks) in [("onTap", 1), ("onDoubleTap", 2)] {
        for gone in ["", "removed", "hidden"] {
            let view = format!("Rect().frame(width: 200, height: 100).{handler} {{ emit(\"click\") }}");
            let button = |page: &Page, is_down| {
                let (button, position, modifiers) = (MouseButton::Left, at(HELD_AT[0], HELD_AT[1]), Modifiers::default());
                page.input(if is_down {
                    PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse: false })
                } else {
                    PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: clicks })
                });
            };
            let heard = played(AROUND, &view, &[
                &|page| button(page, true),
                &|page| change(page, gone),
                &|_| (),
                &|page| button(page, false),
                &|_| (),
            ]);
            let expected: &[&str] = if gone.is_empty() { &["one click"] } else { &[] };
            assert_eq!(heard, expected, "{gone} {handler}");
        }
    }
}

#[test]
fn a_long_press_in_an_inner_page_that_went_away_does_not_run_when_it_comes_back() {
    for gone in ["", "removed", "hidden"] {
        let heard = played(AROUND, r#"Rect().frame(width: 200, height: 100).onLongPress { emit("hold") }"#, &[
            &|page| hold(page, HELD_AT[0], HELD_AT[1]),
            &|page| change(page, gone),
            &|_| (),
            &|page| change(page, ""),
            &|page| page.wait(1.),
            &|_| (),
        ]);
        let expected: &[&str] = if gone.is_empty() { &["one hold"] } else { &[] };
        assert_eq!(heard, expected, "{gone}");
    }
}
