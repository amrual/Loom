use super::*;

mod clipboard;
mod formatting;
mod media;
mod selection;
mod tables;

fn media(id: &str, kind: MediaKind, asset: &str, caption: &str) -> Block {
    block(
        id,
        Kind::Media(Media {
            kind,
            media_id: asset.into(),
            display_width: None,
            height: None,
            caption: run(caption),
            spoiler: false,
        }),
    )
}

fn paragraph_at(view: &Editor, index: usize) -> &Paragraph {
    let Kind::Paragraph(p) = &view.document().blocks[index].kind else { panic!("expected paragraph {index}") };
    p
}

#[test]
fn backspace_at_paragraph_boundaries_keeps_the_upper_id_and_undo_restores_the_heading() {
    let mut view = editor(vec![paragraph("a", "Alpha"), paragraph("b", "Beta")], 8, 8);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "'AlphaBeta'", 6);
    assert_eq!(view.document().blocks[0].id.0, "a");

    let mut first = editor(vec![paragraph("a", "Alpha")], 1, 1);
    first.execute(Command::DeleteBackward);
    assert_state(&first, "'Alpha'", 1);

    let heading = Paragraph { style: Style::Heading1, runs: run("Alpha"), ..Paragraph::default() };
    let original = vec![block("a", Kind::Paragraph(heading)), paragraph("b", "Beta")];
    let mut view = editor(original.clone(), 8, 8);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "'AlphaBeta'", 6);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, original);
}

#[test]
fn split_keeps_the_upper_id_and_moves_to_the_lower_text() {
    let mut view = editor(vec![paragraph("a", "Alpha"), paragraph("b", "Beta")], 3, 3);
    view.execute(Command::InsertNewline);
    assert_state(&view, "'Al' 'pha' 'Beta'", 5);
    assert_eq!(view.document().blocks[0].id.0, "a");
    assert_ne!(view.document().blocks[1].id.0, "a");

    let mut start = editor(vec![paragraph("a", "Alpha")], 1, 1);
    start.execute(Command::InsertNewline);
    assert_state(&start, "'' 'Alpha'", 3);
    assert_eq!(start.document().blocks[0].id.0, "a");

    let mut view = editor(vec![paragraph("a", "Alpha")], 3, 3);
    view.execute(Command::InsertNewline);
    assert_state(&view, "'Al' 'pha'", 5);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, [paragraph("a", "Alpha")]);

    let mut list = editor(vec![item("a", "Item", 0)], 5, 5);
    list.execute(Command::InsertNewline);
    assert_state(&list, "-0Item -0", 7);
    assert_eq!(paragraph_at(&list, 1).list.unwrap().marker, Marker::Bullet);
}

#[test]
fn indent_clamps_list_levels_and_never_lists_plain_text() {
    let original = vec![item("li", "Item", 0), paragraph("pl", "Plain")];
    let mut view = editor(original.clone(), 1, 1);
    for (id, indents, outdents, expected) in [
        ("li", 1, 0, Some(1)),
        ("li", 1, 0, Some(2)),
        ("li", 0, 1, Some(1)),
        ("li", 0, 2, Some(0)),
        ("li", 12, 0, Some(8)),
        ("pl", 1, 0, None),
        ("pl", 0, 1, None),
    ] {
        let id = BlockId(id.into());
        for i in 0..indents + outdents {
            let at = view.document().position(&id, Field::Text, 0).unwrap();
            view.execute(Command::Select { anchor: at, head: at });
            view.execute(if i < indents { Command::Indent } else { Command::Outdent });
        }
        let Kind::Paragraph(p) = &view.document().block(&id).unwrap().kind else { panic!() };
        assert_eq!(p.list.map(|list| list.level), expected);
    }
    let mut view = editor(original.clone(), 1, 1);
    view.execute(Command::Indent);
    assert_eq!(paragraph_at(&view, 0).list.unwrap().level, 1);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, original);
}

#[test]
fn indent_reaches_both_items_and_preserves_the_checkmark() {
    let mut view = editor(vec![item("a", "One", 0), item("b", "Two", 0)], 1, 9);
    view.execute(Command::Indent);
    assert_eq!(view.document().blocks, [item("a", "One", 1), item("b", "Two", 1)]);

    let list = List { marker: Marker::Checklist, level: 0, checked: Some(true) };
    let task = Paragraph { runs: run("Done"), list: Some(list), ..Paragraph::default() };
    let mut view = editor(vec![block("c", Kind::Paragraph(task))], 1, 1);
    view.execute(Command::Indent);
    assert_eq!(paragraph_at(&view, 0).list, Some(List { level: 1, ..list }));
    view.execute(Command::Outdent);
    assert_eq!(paragraph_at(&view, 0).list, Some(list));
}

#[test]
fn list_conversion_drops_blank_lines_and_places_the_caret_after_the_last_item() {
    let mut view = editor(vec![paragraph("a", "one\ntwo\n\nthree")], 1, 1);
    view.execute(Command::SelectAll);
    view.execute(Command::SetList(Some(Marker::Ordered)));
    assert_state(&view, "-0one -0two -0three", 16);
    for index in 0..3 {
        assert_eq!(paragraph_at(&view, index).list.unwrap().marker, Marker::Ordered);
    }
    let mut view = editor(vec![paragraph("a", "solo")], 1, 1);
    view.execute(Command::SetList(Some(Marker::Bullet)));
    assert_eq!(view.document().blocks, [item("a", "solo", 0)]);
}

#[test]
fn language_edits_preserve_the_caret_in_code() {
    for (from, to) in [(None, Some("javascript")), (Some("javascript"), None), (Some("swift"), Some("js"))] {
        let code = block("c", Kind::Code { language: from.map(String::from), runs: run("abcdef") });
        let next = paragraph("p", "Next");
        let mut view = editor(vec![code, next.clone()], 0, 0);
        let at = view.document().position(&BlockId("c".into()), Field::Text, 2).unwrap();
        view.execute(Command::Select { anchor: at, head: at });
        view.execute(Command::SetCodeLanguage(to.unwrap_or_default().into()));
        view.execute(Command::InsertText("X".into()));
        let expected = block("c", Kind::Code { language: to.map(String::from), runs: run("abXcdef") });
        assert_eq!(view.document().blocks, [expected, next]);
    }
}

#[test]
fn language_edits_shift_both_ends_of_a_cross_block_selection() {
    let code = block("c", Kind::Code { language: Some("js".into()), runs: run("a🙂bc") });
    let blocks = vec![code, paragraph("p", "Next")];
    for (anchor, head) in [(9, 16), (16, 9)] {
        let mut view = editor(blocks.clone(), anchor, head);
        view.execute(Command::SetCodeLanguage("  Swift🚀\n".into()));
        assert_eq!(view.selection(), (anchor + 5, head + 5));
        let copied = view.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(copied.text, "bc\nNe");
        assert_eq!(copied.text.lines().collect::<String>(), "bcNe");
        view.execute(Command::Undo);
        assert_eq!(view.document().blocks, blocks);
        assert_eq!(view.selection(), (anchor, head));
    }
}

#[test]
fn language_edits_snap_both_ends_to_whole_characters() {
    let code = block("c", Kind::Code { language: Some("swift".into()), runs: run("abc") });
    let mut view = editor(vec![code], 7, 3);
    view.execute(Command::SetCodeLanguage("🚀".into()));
    assert_eq!(view.selection(), (4, 2));
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "🚀");
    view.execute(Command::SetCodeLanguage(String::new()));
    assert_eq!(view.selection(), (2, 2));
}

#[test]
fn backspace_removes_the_chosen_button_then_the_empty_row() {
    let row = |id, buttons| block(id, Kind::Buttons { buttons, alignment: ButtonAlignment::Justify });
    let (a, b) = (u32::from('A'), u32::from('B'));
    let text = paragraph("p", "Hi");
    let mut view = editor(vec![text.clone(), row("r", vec![a, b])], 5, 5);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "'Hi' buttons2", 3);
    view.execute(Command::Select { anchor: 7, head: 7 });
    view.execute(Command::DeleteBackward);
    assert_eq!(view.document().blocks[1], row("r", vec![a]));
    view.execute(Command::DeleteBackward);
    assert_state(&view, "'Hi'", 3);

    let mut view = editor(vec![text.clone(), row("r1", vec![a]), row("r2", vec![b])], 6, 6);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "'Hi' buttons1", 3);
    view.execute(Command::DeleteBackward);
    assert_eq!(view.document().blocks, [paragraph("p", "H"), row("r2", vec![b])]);

    let mut view = editor(vec![text, row("r", vec![a])], 1, 1);
    view.execute(Command::SelectAll);
    view.execute(Command::DeleteBackward);
    assert!(!view.document().blocks.iter().any(|block| matches!(block.kind, Kind::Buttons { .. })));
}

#[test]
fn button_rows_split_a_paragraph_or_sit_at_either_end() {
    let mut view = editor(vec![paragraph("p", "HelloWorld")], 6, 6);
    view.execute(Command::InsertButtonRow(0));
    assert_eq!(shape(&view.document().blocks), "'Hello' buttons1 'World'");
    for (at, expected) in [(3, "'Hi' buttons1"), (1, "buttons1 'Hi'")] {
        let mut view = editor(vec![paragraph("p", "Hi")], at, at);
        view.execute(Command::InsertButtonRow(0));
        assert_eq!(shape(&view.document().blocks), expected);
        view.execute(Command::Undo);
        assert_eq!(view.document().blocks, [paragraph("p", "Hi")]);
    }
}
