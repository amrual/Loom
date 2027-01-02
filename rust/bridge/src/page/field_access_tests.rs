use super::{Button, Field, PRESS, Reader, Row, SPOKEN, field_editing_tests::{edit, focus, key}};
use crate::page::{Output, motion_tests::rect, stage::packet, step};
use loom_runtime::{model::{Frame, Value}, session::Input::{Bool, Double, Int, List, Record, Text}};

#[test]
fn custom_field_labels_follow_the_title_and_stay_when_search_takes_focus() {
    let mut page = Reader::with(r#"state query = ""
        state title = "Search members"
        VStack {
            SearchField("Search", text: $query).accessibilityLabel(title).id("search")
            TokenField("Add", text: $query, tokens: []).accessibilityLabel("Recipients").id("tokens")
            SearchField("Find", text: $query).id("plain")
        }"#, [320., 160.], SPOKEN);
    assert_eq!(page.labels(), ["Search members", "Recipients", "Find"]);
    page.set("title", Text("Search chats"));
    assert_eq!(page.labels()[0], "Search chats");
    focus(&mut page, "search");
    assert_eq!(page.focused(), ["Search chats"]);
    assert_eq!(page.labels()[0], "Search chats");
}

fn people(page: &Reader) -> Vec<Row> {
    page.rows().into_iter().filter(|r| r.role == Button as u32).collect()
}

fn chosen(page: &Reader) -> Vec<usize> {
    people(page).iter().enumerate().filter_map(|(i, r)| (r.selected == Some(true)).then_some(i + 1)).collect()
}

#[test]
fn people_keep_their_accessibility_parts_when_renamed_and_reordered() {
    let mut page = Reader::with(r#"state shown = true
        state toks = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"]]
        VStack(spacing: 0, alignment: .leading) { if shown { TokenField("Find", tokens: toks).id("t").frame(width: 340) }; Spacer() }"#,
        [400., 200.], SPOKEN);
    let names = people(&page);
    assert_eq!(names.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Alice", "Bob"]);
    assert!(names.iter().all(|r| r.selected == Some(false)));
    assert!(page.rows().iter().any(|r| r.role == Field as u32));
    assert!(page.perform(&names[1], PRESS, None));
    page.draw();
    assert_eq!(chosen(&page), [2]);
    assert!(page.edits());
    let rows = [
        Record(&[("id", Int(2)), ("title", Text("Robert"))]),
        Record(&[("id", Int(1)), ("title", Text("Alice"))]),
    ];
    let event = [Int(0), Int(1), List(&rows)];
    let data = packet(b"LPS1LPI1", &[Text("send"), Double(1.), List(&event), Bool(false)]);
    let answer = step(page.id, Some(&data), Output::Advance);
    assert_eq!(answer.state, crate::DONE);
    assert!(crate::free(answer.id));
    page.draw();
    let reordered = people(&page);
    assert_eq!(reordered.iter().map(|r| r.part).collect::<Vec<_>>(), [names[1].part, names[0].part]);
    assert_eq!(reordered[0].label, "Robert");
    page.set("shown", Bool(false));
    assert!(!page.rows().iter().any(|r| r.role == Field as u32));
    assert!(people(&page).is_empty());
}

#[test]
fn scrolling_tokens_clips_people_and_the_editor_to_the_field() {
    let many = (1..=14).map(|i| format!(r#"["id": {i}, "title": "Person number {i}"]"#)).collect::<Vec<_>>().join(", ");
    let mut page = Reader::with(&format!(r#"state toks = [{many}]
        VStack(spacing: 0, alignment: .leading) {{ TokenField("Find", tokens: toks).id("t").frame(width: 340); Spacer() }}"#),
        [400., 200.], SPOKEN);
    let field = rect(page.id, "t");
    let first = people(&page)[0].frame;
    let visible = |r: Frame| r.width > 0. && r.height > 0.;
    let editor = |page: &Reader| page.rows().into_iter().find(|r| r.role == Field as u32).unwrap().frame;
    let wheel = |page: &mut Reader, dy| {
        page.input(&[List(&[Int(3), Double(field.x + 20.), Double(field.y + 20.), Int(0), Int(dy), Int(0), Int(0), Bool(true), Int(0), Bool(true)])]);
    };
    assert_eq!(field.height, 108.);
    assert!(people(&page).iter().filter(|r| visible(r.frame)).count() < 14);
    assert_eq!(people(&page)[0].label, "Person number 1");
    assert!(!visible(editor(&page)));
    wheel(&mut page, -400);
    assert!(!people(&page).iter().any(|r| r.label == "Person number 1" && visible(r.frame)));
    assert!(visible(editor(&page)));
    assert!(editor(&page).y + editor(&page).height <= field.y + field.height);
    wheel(&mut page, 400);
    assert_eq!(people(&page)[0].frame, first);
    assert!(!visible(editor(&page)));
}

fn token_editor() -> Reader {
    let mut page = Reader::with(include_str!("../../../../Tests/Fixtures/token-people.loom"), [400., 200.], SPOKEN);
    focus(&mut page, "t");
    page
}

#[test]
fn delete_and_arrows_choose_and_remove_people_without_replacing_the_query() {
    let mut page = token_editor();
    key(&page, 51, "\u{7f}", 0);
    assert_eq!(chosen(&page), [3]);
    key(&page, 36, "\r", 0);
    assert_eq!(chosen(&page), [3]);
    key(&page, 123, "\u{f702}", 0);
    assert_eq!(chosen(&page), [2]);
    for _ in 0..2 { key(&page, 124, "\u{f703}", 0); }
    assert!(chosen(&page).is_empty());
    for _ in 0..2 { key(&page, 51, "\u{7f}", 0); }
    page.draw();
    crate::with_page_snapshot(page.id, |s| assert_eq!(s.session.state()[3], Value::Int(3))).unwrap();
    edit(&page, &[Int(12), Text("abc")]);
    page.draw();
    key(&page, 36, "\r", 0);
    assert_eq!(page.state("q"), "abc");
    edit(&page, &[Int(11), Text(""), Text("selectAll:"), Int(0)]);
    key(&page, 51, "\u{7f}", 0);
    page.draw();
    assert_eq!(page.state("q"), "");
    crate::with_page_snapshot(page.id, |s| assert!(matches!(s.session.state()[1], Value::String(_)))).unwrap();
    assert!(chosen(&page).is_empty());
}

#[test]
fn a_newline_preserves_the_selected_query_and_paste_replaces_it_on_one_line() {
    let mut page = token_editor();
    edit(&page, &[Int(12), Text("hello world")]);
    page.draw();
    edit(&page, &[Int(11), Text(""), Text("moveToBeginningOfDocument:"), Int(0)]);
    for _ in 0..5 {
        edit(&page, &[Int(11), Text(""), Text("moveRightAndModifySelection:"), Int(0)]);
    }
    edit(&page, &[Int(12), Text("\n")]);
    page.draw();
    assert_eq!(page.state("q"), "hello world");
    assert_ne!(edit(&page, &[Int(13), Text("a\nb")]) & 1, 0);
    page.draw();
    assert_eq!(page.state("q"), "a b world");
    crate::with_page_snapshot(page.id, |s| assert!(matches!(s.session.state()[1], Value::String(_)))).unwrap();
}

#[test]
fn typing_updates_the_query_and_replacing_it_moves_the_caret_without_echoing() {
    let mut page = token_editor();
    edit(&page, &[Int(12), Text("hello")]);
    page.draw();
    assert_eq!(page.state("q"), "hello");
    assert_eq!(page.state("seen"), "hello");
    page.set("q", Text("abc"));
    assert_eq!(page.state("q"), "abc");
    crate::with_page_snapshot(page.id, |s| {
        assert_eq!(s.layout.focused_field().unwrap().1.edit.selection(), 3..3);
    }).unwrap();
    assert_eq!(page.state("seen"), "hello");
}
