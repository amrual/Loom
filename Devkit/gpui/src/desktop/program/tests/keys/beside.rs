use super::*;
use gpui::{ScrollDelta, ScrollEvent};

#[test]
fn a_click_on_the_padding_of_a_search_field_takes_the_keys_there() {
    let bare = r#"SearchField("Search", text: $query, chrome: false).padding(10).frame(width: 200, height: 50).onChange { emit("query", newValue) }"#;
    let around = r#"VStack(spacing: 0) { SearchField("Search", text: $query).frame(width: 160, height: 30).onChange { emit("query", newValue) } }.padding(10)"#;
    for (search, points) in [(bare, [[5., 65.], [195., 65.], [100., 43.]]), (around, [[25., 45.], [100., 45.], [100., 85.]])] {
        let source = format!(
            r#"
            state query = ""
            state name = ""
            VStack(spacing: 0) {{
                TextField("Name", text: $name).id("name").frame(width: 200, height: 40).onChange {{ emit("name", newValue) }}
                {search}
            }}
        "#
        );
        for at in points {
            let heard = run_sized(&source, 90., &[
                &|page, _| page.focus_field("name", false),
                &|page, _| click(page, at[0], at[1]),
                &|page, _| press(page, "a"),
            ]);
            assert_eq!(heard, ["query a"], "{search} {at:?}");
        }
    }
}

#[test]
fn a_second_press_that_is_held_begins_unrepeated() {
    let source = r#"
        on key(name, modifiers, repeated) { emit("got", name, repeated) }
        Rect().fill(.red).frame(width: 200, height: 40)
    "#;
    let held = |page: &Page, name: &'static str| page.key(name, 32);
    let heard = run(source, &[
        &|page, _| press(page, "right"),
        &|page, _| held(page, "right"),
        &|page, _| key_up(page, "right"),
        &|page, _| press(page, "right"),
        &|page, _| held(page, "right"),
        &|page, _| press(page, "left"),
    ]);
    assert_eq!(heard, ["got right false", "got right true", "got right false", "got right true", "got left false"]);
}

fn scrolled(page: &Page) -> f64 {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x: 100., y: 100. }).first().map_or(0., |place| place[1])
}

fn notches(page: &Page, lines: f32) {
    let delta = ScrollDelta::Lines(gpui::point(0., lines));
    page.input(PlatformInput::Scroll(ScrollEvent { position: at(100., 100.), delta, ..Default::default() }));
}

#[test]
fn a_search_field_of_a_row_keeps_its_text_while_the_row_is_away() {
    let source = r#"
        state query = ""
        ScrollView {
            List(spacing: 0) {
                for i in range(60) key i {
                    if i == 0 { SearchField("Search", text: $query).id("find").frame(width: 200, height: 40).onChange { emit("query", newValue) } }
                    else { TextField("Other").frame(width: 200, height: 40) }
                }
            }
        }.frame(width: 200, height: 200)
    "#;
    let heard = run(source, &[
        &|page, _| click(page, 190., 20.),
        &|page, _| ["a", "b"].into_iter().for_each(|key| press(page, key)),
        &|page, _| click(page, 100., 100.),
        &|page, _| notches(page, -100.),
        &|page, _| page.wait(1.),
        &|_, _| {},
        &|page, _| assert!(scrolled(page) > 2000.),
        &|page, _| notches(page, 100.),
        &|page, _| page.wait(1.),
        &|_, _| {},
        &|page, _| assert_eq!(scrolled(page), 0.),
        &|page, _| click(page, 150., 20.),
        &|page, _| press(page, "c"),
    ]);
    assert_eq!(heard, ["query a", "query ab", "query abc"]);
}

#[test]
fn a_handler_that_selects_its_own_field_keeps_the_selection_after_the_passed_key() {
    let source = r#"
        state first = ""
        on fieldKey(name, id) { if name == "left" { ui.focus(id, true) }; ui.pass() }
        TextField("First", text: $first).id("first").frame(width: 200, height: 30).onChange { emit("first", newValue) }
    "#;
    let heard = run(source, &[
        &|page, _| page.focus_field("first", false),
        &|page, _| ["a", "b"].into_iter().for_each(|key| press(page, key)),
        &|page, _| press(page, "left"),
        &|page, _| press(page, "z"),
    ]);
    assert_eq!(heard, ["first a", "first ab", "first z"]);
}

#[test]
fn a_tab_in_a_field_is_offered_to_the_key_handler_which_can_pass_it() {
    for (pass, moved) in [("ui.pass()", "last x"), ("emit(\"kept\")", "first x")] {
        let source = format!(
            r#"
            state first = ""
            state last = ""
            on key(name) {{ emit("key", name); if name == "tab" {{ {pass} }} else {{ ui.pass() }} }}
            VStack(spacing: 0) {{
                TextField("First", text: $first).id("first").frame(width: 200, height: 30).onChange {{ emit("first", newValue) }}
                TextField("Last", text: $last).id("last").frame(width: 200, height: 30).onChange {{ emit("last", newValue) }}
            }}
        "#
        );
        let heard = run(&source, &[
            &|page, _| page.focus_field("first", false),
            &|page, _| press(page, "tab"),
            &|page, _| press(page, "x"),
        ]);
        assert_eq!(heard.first().map(String::as_str), Some("key tab"), "{pass} {heard:?}");
        assert_eq!(heard.last().map(String::as_str), Some(moved), "{pass} {heard:?}");
    }
}

#[test]
fn a_focus_of_the_outer_page_takes_the_keys_from_an_inner_field() {
    let source = r#"
        state text = ""
        on show() { ui.focus("search") }
        VStack(spacing: 0) {
            Media("one").frame(width: 200, height: 50)
            TextField("Search", text: $text).id("search").frame(width: 200, height: 30).onChange { emit("search", newValue) }
        }
    "#;
    let inner = "state text = \"\"\nTextField(\"Inner\", text: $text).frame(width: 200, height: 40).onFocus { emit(\"focused\", focused) }.onChange { emit(\"inner\", newValue) }";
    let heard = run_sized(source, 80., &[
        &|page, heard| embed(page, "one", inner, heard, ""),
        &|page, _| click(page, 100., 25.),
        &|page, _| press(page, "a"),
        &|page, _| assert!(page.handle("show", &[])),
        &|_, _| {},
        &|page, _| press(page, "b"),
    ]);
    assert_eq!(heard, ["focused true", "inner a", "focused false", "search b"]);
}
