use super::stage::Stage;
use loom_runtime::{layout::tree::Kind, session::Input, span_storage::rich_markdown};

#[test]
fn plain_rich_markdown_preserves_utf16_ranges_and_text() {
    let mut page = Stage::open(
        r#"state label = ""
        Text(label).markdown(.rich).id("label")"#,
    );
    for text in [
        "",
        "Plain label",
        "Cafe\u{301} 👩🏽‍💻",
        "line one\n行二",
        "left\0right",
    ] {
        page.draw(0., &[("label", Input::Text(text))]);
        let at = page.instance("label");
        page.page(|live| {
            let s = live.page.snapshot().unwrap();
            let shown = s.layout.searched_text(s.session, at).unwrap().unwrap();
            assert_eq!(shown.text.as_bytes(), text.as_bytes());
            let rich = rich_markdown(&shown.text).unwrap();
            assert_eq!(rich.text.as_bytes(), text.as_bytes());
            if text.is_empty() {
                assert_eq!(rich.runs().len(), 0);
            } else {
                assert!(
                    rich.runs()
                        .eq([(0..text.encode_utf16().count() as u32, 0, None)])
                );
            }
        });
    }
}

#[test]
fn markdown_applies_inside_spans() {
    let mut page = Stage::open(
        r#"VStack { Text(spans: [["text": "Head\n"], ["text": "x **y** z", "size": 13]]).markdown("medium") }"#,
    );
    page.size = [400., 300.];
    page.draw(0., &[]);
    page.page(|live| {
        let s = live.page.snapshot().unwrap();
        let at = s
            .session
            .instances()
            .iter()
            .position(|item| Kind::from_code(item.kind) == Some(Kind::Text))
            .unwrap();
        let shown = s
            .layout
            .searched_text(s.session, at as u32)
            .unwrap()
            .unwrap();
        assert_eq!(shown.text, "Head\nx y z");
    });
}

#[test]
fn rich_markdown_and_adjacent_styled_spans_mark_spoilers() {
    let page = Stage::ready(
        r#"VStack {
        Text("code ||1234|| and \\|| a || lone").markdown(.rich).id("marked")
        Text(spans: [["text": "a "], ["text": "b", "spoiler": true], ["text": "c", "spoiler": true, "weight": "bold"]]).id("parts")
    }"#,
    );
    let text = |name| {
        let at = page.instance(name);
        page.page(|live| {
            let s = live.page.snapshot().unwrap();
            s.layout.searched_text(s.session, at).unwrap().unwrap()
        })
    };
    let marked = text("marked");
    assert_eq!(marked.text, "code 1234 and || a || lone");
    assert_eq!(marked.covered, [5..9]);
    let parts = text("parts");
    assert_eq!(parts.text, "a bc");
    assert_eq!(parts.covered, [2..4]);
}
