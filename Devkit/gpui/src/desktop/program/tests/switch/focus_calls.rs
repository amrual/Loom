use super::*;

const TWO: &str = r#"
    VStack(spacing: 0) {
        Media("one").frame(width: 200, height: 50)
        Media("two").frame(width: 200, height: 50)
    }
"#;
const CLOSING: &str = r#"
    state sheet = true
    VStack(spacing: 0) {
        Media("one").frame(width: 200, height: 50)
        if sheet { Media("two").frame(width: 200, height: 50) }
    }.frame(width: 200, height: 100, alignment: .top)
"#;
const FIELD: &str = r#"
    state text = ""
    TextField("Name", text: $text).id("field").frame(width: 200, height: 40).onChange { emit("typed", newValue) }
"#;
const SECRET: &str = r#"
    state text = ""
    TextField("Name", text: $text).secure().id("field").frame(width: 200, height: 40).onChange { emit("typed", newValue) }
"#;

fn focused_on_appear(field: &str) -> String {
    format!("on appear() {{ ui.focus(\"field\") }}\n{field}")
}

fn composing(field: &'static str, then: &[Step<'_>]) -> Vec<String> {
    let first: &[Step<'_>] = &[
        &move |page, heard| _ = embed(page, "one", field, heard, "one "),
        &|page, _| click(page, 20., 20.),
        &|page, _| presses(page, &["a"]),
    ];
    run(TWO, [200., 100.], &[first, then].concat())
}

#[test]
fn a_page_that_focuses_its_field_as_it_appears_takes_the_keys() {
    for first in [FIELD, SECRET] {
        for second in [FIELD, SECRET] {
            let sheet = focused_on_appear(second);
            let heard = composing(first, &[
                &|page, heard| _ = embed(page, "two", &sheet, heard, "two "),
                &|_, _| {},
                &|page, _| {
                    assert!(!edits(&page.0.inner.borrow()[0].page), "the former field is left");
                    presses(page, &["b"]);
                },
                &|page, _| presses(page, &["c"]),
            ]);
            assert_eq!(heard, ["one typed a", "two typed b", "two typed bc"]);
        }
    }
}

#[test]
fn the_last_focus_wins_and_a_field_that_stays_focused_takes_nothing_back() {
    let sheet = focused_on_appear(FIELD);
    let heard = composing(FIELD, &[
        &|page, heard| _ = embed(page, "two", &sheet, heard, "two "),
        &|_, _| {},
        &|page, _| presses(page, &["b"]),
        &|page, _| click(page, 20., 20.),
        &|page, _| presses(page, &["c"]),
        &|page, _| page.0.inner.borrow()[1].page.focus_field("field", false),
        &|page, _| presses(page, &["d"]),
        &|page, _| page.0.inner.borrow()[0].page.focus_field("field", false),
        &|page, _| presses(page, &["e"]),
    ]);
    assert_eq!(heard, ["one typed a", "two typed b", "one typed ac", "two typed bd", "one typed ace"]);
}

#[test]
fn a_press_made_after_a_focus_call_keeps_the_keys() {
    let sheet = focused_on_appear(FIELD);
    let heard = composing(FIELD, &[
        &|page, heard| _ = embed(page, "two", &sheet, heard, "two "),
        &|page, _| click(page, 20., 20.),
        &|page, _| presses(page, &["b"]),
    ]);
    assert_eq!(heard, ["one typed a", "one typed ab"]);
}

#[test]
fn a_page_that_is_not_shown_takes_no_keys_by_focusing_its_field() {
    let sheet = focused_on_appear(FIELD);
    let heard = composing(FIELD, &[
        &|page, heard| _ = embed(page, "nowhere", &sheet, heard, "two "),
        &|_, _| {},
        &|page, _| presses(page, &["b"]),
    ]);
    assert_eq!(heard, ["one typed a", "one typed ab"]);
}

#[test]
fn the_keys_of_a_page_that_focused_itself_go_nowhere_once_it_closes() {
    for (first, second) in [(FIELD, SECRET), (SECRET, FIELD)] {
        let sheet = focused_on_appear(second);
        let heard = run(CLOSING, [200., 100.], &[
            &|page, heard| _ = embed(page, "one", first, heard, "one "),
            &|page, _| click(page, 20., 20.),
            &|page, _| presses(page, &["a"]),
            &|page, heard| _ = embed(page, "two", &sheet, heard, "two "),
            &|_, _| {},
            &|page, _| presses(page, &["b"]),
            &|page, _| _ = page.set("sheet", Input::Bool(false)),
            &|_, _| {},
            &|page, _| presses(page, &["c"]),
        ]);
        assert_eq!(heard, ["one typed a", "two typed b"]);
    }
}

#[test]
fn a_press_on_the_field_of_a_page_opened_over_another_brings_the_keys() {
    let over = r#"
        ZStack(alignment: .bottom) {
            Media("one").frame(width: 200, height: 100)
            Media("two").frame(width: 200, height: 50)
        }
    "#;
    for second in [FIELD, SECRET] {
        let heard = run(over, [200., 100.], &[
            &|page, heard| _ = embed(page, "one", FIELD, heard, "one "),
            &|page, _| click(page, 20., 40.),
            &|page, _| presses(page, &["a"]),
            &|page, heard| _ = embed(page, "two", second, heard, "two "),
            &|page, _| click(page, 20., 75.),
            &|page, _| presses(page, &["b"]),
        ]);
        assert_eq!(heard, ["one typed a", "two typed b"]);
    }
}

#[test]
fn a_press_on_an_empty_place_leaves_the_field_its_page_focused_when_the_app_keeps_focus() {
    for second in [FIELD, SECRET] {
        let sheet = focused_on_appear(second);
        let heard = composing(FIELD, &[
            &|page, heard| _ = embed(page, "two", &sheet, heard, "two "),
            &|_, _| {},
            &|page, _| {
                super::super::super::guest::FIELD_KEEPS_FOCUS.set(true);
                click(page, 100., 52.);
                super::super::super::guest::FIELD_KEEPS_FOCUS.set(false);
            },
            &|page, _| presses(page, &["b"]),
        ]);
        assert_eq!(heard, ["one typed a", "two typed b"]);
    }
}
