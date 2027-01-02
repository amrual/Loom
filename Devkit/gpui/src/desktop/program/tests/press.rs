use super::*;

#[test]
fn a_filter_in_an_inner_page_leaves_the_keys_with_the_field() {
    let source = r#"
        state query = ""
        VStack(spacing: 0) {
            TextField("Search", text: $query).fillWidth().frame(height: 40).id("search").onChange { emit("typed", newValue) }
            Media("filters").fillWidth().frame(height: 40)
        }
    "#;
    let mut inner = None;
    let told = Heard::default();
    let (heard, _) = film(source, [200., 80.], |index, page| {
        match index {
            0 => inner = Some(put_inside(page, "filters", r#"Rect().fillWidth().fillHeight().takesFocus(false).onTap { emit("filter") }"#, &told, "filters")),
            1 => {
                click(page, 100., 20.);
                click(page, 100., 60.);
            }
            2 => press(page, "a"),
            _ => return false,
        }
        true
    });
    assert_eq!(*told.borrow(), ["filters filter"]);
    assert_eq!(heard, [r#"typed Text("a")"#]);
}

fn lost_release(page: &Page, index: u32, hovers: bool, from: [f32; 2], again: [f32; 2]) -> bool {
    match index {
        1 => hold(page, from[0], from[1]),
        2 => mouse_at(page, from[0] + 20., from[1], true),
        3 if hovers => mouse_at(page, from[0], from[1], false),
        4 => hold(page, again[0], again[1]),
        5 => mouse_at(page, again[0] + 20., again[1], true),
        6 => let_go(page, again[0] + 20., again[1]),
        0 | 3 => (),
        _ => return false,
    }
    true
}

const LOST: &str = r#"Rect().frame(width: 200, height: 100).onDrag { emit("drag", dx, ended, began) }"#;

#[test]
fn a_drag_that_lost_its_release_ends_before_the_next_press() {
    let told = ["drag 20 false true", "drag 20 true false", "drag 20 false true", "drag 20 true false"];
    for hovers in [false, true] {
        let (heard, _) = film(LOST, [200., 100.], |index, page| lost_release(page, index, hovers, [100., 50.], [100., 50.]));
        assert_eq!(super::hosted_page::words(heard), told, "{hovers}");
    }
}

#[test]
fn a_drag_of_an_inner_page_that_lost_its_release_ends_before_a_press_anywhere() {
    let window = format!(r#"VStack(spacing: 0) {{ Media("child").frame(width: 200, height: 100); {LOST} }}"#);
    for (hovers, again, inner, outer) in [(false, 50., 4, 0), (false, 150., 2, 2), (true, 50., 4, 0), (true, 150., 2, 2)] {
        let told = Heard::default();
        let (heard, _) = film(&window, [200., 200.], |index, page| {
            if index == 0 {
                put_inside(page, "child", LOST, &told, "child");
            }
            lost_release(page, index, hovers, [100., 50.], [100., again])
        });
        let all = ["drag 20 false true", "drag 20 true false"];
        let words = super::hosted_page::words;
        assert_eq!(words(told.take()), all.iter().cycle().take(inner).map(|drag| format!("child {drag}")).collect::<Vec<_>>(), "{hovers} {again}");
        assert_eq!(words(heard), all.into_iter().cycle().take(outer).collect::<Vec<_>>(), "{hovers} {again}");
    }
}

#[test]
fn only_the_background_of_a_page_moves_its_window() {
    let source = r#"VStack(spacing: 0) { Rect().frame(width: 400, height: 50); Text("Tap").frame(width: 400, height: 50).onTap { emit("tap") }; Scroll { Rect().frame(width: 100, height: 900) }.frame(width: 400, height: 100) }.frame(width: 400, height: 600)"#;
    let mut ground = Vec::new();
    film(source, [400., 600.], |index, page| {
        if index == 1 {
            ground = [225., 275., 350.].map(|y| page.is_background([200., y])).to_vec();
        }
        index < 2
    });
    assert_eq!(ground, [true, false, false]);
}

#[test]
fn a_control_in_an_inner_page_that_takes_no_focus_leaves_the_keys_with_the_field() {
    let picker = r#"TimePicker(time: ["hours": 9, "minutes": 5]).fillWidth().fillHeight().onChange { emit("time", newValue.hours) }"#;
    let tokens = r#"
        state people = [["id": 1, "title": "Ann"]]
        state query = ""
        VStack(spacing: 0, alignment: .leading) {
            TokenField("Find", text: $query, tokens: people).fillWidth()
                .onRemove { emit("removed", id) }.onChange { emit("queried", newValue) }
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    for (control, spot, keys, kept, own) in [
        (picker, 125., &["7"][..], &[][..], &["inner time Int(7)"][..]),
        (tokens, 20., &["backspace", "7"], &[], &["inner removed Int(1)", r#"inner queried Text("7")"#]),
        (tokens, 45., &["7"], &["inner removed Int(1)"], &["inner removed Int(1)"]),
    ] {
        for (modifier, is_kept) in [(".takesFocus(false)", true), ("", false)] {
            let source = format!(r#"
                state query = ""
                VStack(spacing: 0) {{
                    TextField("Search", text: $query).fillWidth().frame(height: 40).onChange {{ emit("typed", newValue) }}
                    Media("inner").fillWidth().frame(height: 40){modifier}
                }}
            "#);
            let told = Heard::default();
            let (heard, _) = film(&source, [200., 80.], |index, page| {
                match index {
                    0 => _ = put_inside(page, "inner", control, &told, "inner"),
                    1 => click(page, 100., 20.),
                    2 => click(page, spot, 60.),
                    3 => keys.iter().for_each(|key| press(page, key)),
                    _ => return false,
                }
                true
            });
            let (outer, inner): (&[&str], &[&str]) = if is_kept { (&[r#"typed Text("7")"#], kept) } else { (&[], own) };
            assert_eq!((heard, told.take()), (outer.iter().map(|line| line.to_string()).collect(), inner.iter().map(|line| line.to_string()).collect()), "{spot} {modifier} {control}");
        }
    }
}
