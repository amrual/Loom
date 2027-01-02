use super::*;

#[test]
fn select_word_paragraph_and_all_in_text_and_cells() {
    let mut grid = table(["Alpha", "Beta"]);
    grid.id = BlockId("t".into());
    let Kind::Table(contents) = &mut grid.kind else { panic!() };
    contents.rows[0].id = BlockId("r0".into());
    let blocks = vec![paragraph("h", "Hello world"), grid];
    for (action, expected) in [
        (Command::SelectWord { at: 3 }, (1, 6)),
        (Command::SelectWord { at: 18 }, (17, 22)),
        (Command::SelectParagraph { at: 5 }, (1, 12)),
        (Command::SelectAll, (1, 30)),
    ] {
        let mut view = editor(blocks.clone(), 0, 0);
        view.execute(action);
        assert_eq!(view.selection(), expected);
    }
    let mut empty = editor(vec![], 0, 0);
    empty.execute(Command::SelectAll);
    assert_eq!(empty.selection().0, empty.selection().1);
    let mut view = editor(vec![paragraph("p", "Hi"), media("img", MediaKind::Image, "x", "")], 5, 5);
    for action in [Command::SelectWord { at: 5 }, Command::SelectParagraph { at: 5 }] {
        view.execute(action);
        assert_eq!(view.selection(), (5, 5));
    }
}

#[test]
fn steps_across_paragraphs_and_both_sides_of_a_caption() {
    let mut view = editor(vec![paragraph("a", "Alpha"), paragraph("b", "Beta")], 6, 6);
    assert_eq!(move_by(&mut view, Movement::Right), 8);
    assert_eq!(move_by(&mut view, Movement::Left), 6);

    let picture = media("img", MediaKind::Image, "x", "Cap");
    for (start, movement, expected) in
        [(6, Movement::Right, 8), (8, Movement::Right, 10), (10, Movement::Left, 8), (13, Movement::Right, 13)]
    {
        let mut view = editor(vec![paragraph("a", "Above"), picture.clone()], start, start);
        assert_eq!(move_by(&mut view, movement), expected);
    }
    let mut view = editor(vec![picture, paragraph("p", "After")], 1, 1);
    assert_eq!(move_by(&mut view, Movement::Left), 0);
}

#[test]
fn grapheme_backspace_and_undo_restore_the_exact_utf16_caret() {
    for text in ["😀", "👩🏽‍🚀", "🇦🇪", "e\u{301}", "1️⃣"] {
        let mut view = editor(vec![paragraph("a", "Alpha"), paragraph("b", "Beta")], 2, 2);
        view.execute(Command::InsertText(text.into()));
        view.execute(Command::DeleteBackward);
        assert_state(&view, "'Alpha' 'Beta'", 2);
        view.execute(Command::Undo);
        assert_state(&view, &format!("'A{text}lpha' 'Beta'"), 2 + text.encode_utf16().count());
    }
}

#[test]
fn typing_shifts_the_next_span_and_undo_redo_follow_the_caret() {
    for (first, second) in [("p0", "p1"), ("a", "b")] {
        let mut view = editor(vec![paragraph(first, "Alpha"), paragraph(second, "Beta")], 6, 6);
        let before = view.document().regions()[1].start;
        view.execute(Command::InsertText("!".into()));
        assert_state(&view, "'Alpha!' 'Beta'", 7);
        assert_eq!(view.document().regions()[1].start, before + 1);
        view.execute(Command::Undo);
        assert_state(&view, "'Alpha' 'Beta'", 6);
        view.execute(Command::Redo);
        assert_state(&view, "'Alpha!' 'Beta'", 7);
    }
}

#[test]
fn replacing_across_paragraphs_keeps_the_first_id_and_undo_restores_both_endpoints() {
    let pair = vec![paragraph("p0", "Alpha"), paragraph("p1", "Beta")];
    for (three, head, typed, expected) in [
        (true, 10, "", "'Alta' 'Gamma'"),
        (true, 16, "", "'Almma'"),
        (false, 10, "X", "'AlXta'"),
        (false, 10, "", "'Alta'"),
        (false, 13, "", "'Al'"),
    ] {
        let mut blocks = pair.clone();
        if three {
            blocks.push(paragraph("p2", "Gamma"));
        }
        let mut view = editor(blocks.clone(), 3, head);
        view.execute(if typed.is_empty() { Command::DeleteBackward } else { Command::InsertText(typed.into()) });
        assert_state(&view, expected, 3 + typed.len());
        assert_eq!(view.document().blocks[0].id.0, "p0");
        view.execute(Command::Undo);
        assert_eq!(view.document().blocks, blocks);
        assert_eq!(view.selection(), (3, head));
    }
}

#[test]
fn replacing_a_whole_quote_by_typing_then_pasting_keeps_the_text() {
    let quoted = block("q", Kind::Quote { children: vec![paragraph("p", "Hello")], collapsed: false });
    let mut view = editor(vec![quoted], 0, 0);
    view.execute(Command::SelectAll);
    view.execute(Command::InsertText("apple".into()));
    view.execute(Command::SelectAll);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "apple");
    view.execute(Command::Paste { blocks: vec![paragraph("x", "pear")], present_media: vec![] });
    view.execute(Command::SelectAll);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "pear");
}
