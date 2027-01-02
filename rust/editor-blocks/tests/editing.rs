//! The paths of the commands that no recorded case takes, with what the Swift code does on them.

use loom_editor_blocks::*;

mod canvas;

fn run(text: &str) -> Vec<Run> {
    match text {
        "" => Vec::new(),
        text => vec![Run { text: text.into(), number: 0 }],
    }
}

fn block(id: &str, kind: Kind) -> Block {
    Block { id: BlockId(id.into()), kind }
}

fn paragraph(id: &str, text: &str) -> Block {
    block(id, Kind::Paragraph(Paragraph { runs: run(text), ..Paragraph::default() }))
}

fn item(id: &str, text: &str, level: u32) -> Block {
    let list = Some(List { marker: Marker::Bullet, level, checked: None });
    block(id, Kind::Paragraph(Paragraph { runs: run(text), list, ..Paragraph::default() }))
}

fn quote(children: Vec<Block>) -> Block {
    block("quote", Kind::Quote { children, collapsed: false })
}

fn table(cells: [&str; 2]) -> Block {
    let cell = |id: &str, text: &str| Cell {
        id: BlockId(id.into()),
        blocks: vec![paragraph(&format!("{id}p"), text)],
        background: None,
        alignment: Alignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        header: false,
        column_span: 1,
        row_span: 1,
    };
    let row = Row { id: BlockId("row".into()), height: None, cells: vec![cell("a", cells[0]), cell("b", cells[1])] };
    let table = Table { column_widths: vec![120., 120.], rows: vec![row], compact: false, bordered: true };
    block("table", Kind::Table(table))
}

fn editor(blocks: Vec<Block>, anchor: usize, head: usize) -> Editor {
    let mut editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    editor.execute(Command::Select { anchor, head });
    editor
}

/// Each block as one word: its text, and what holds other blocks around theirs.
fn shape(blocks: &[Block]) -> String {
    let words = blocks.iter().map(|block| {
        let text = |runs: &[Run]| runs.iter().map(|run| run.text.replace('\n', "/")).collect::<String>();
        match &block.kind {
            Kind::Paragraph(paragraph) => match paragraph.list {
                Some(list) => format!("-{}{}", list.level, text(&paragraph.runs)),
                None => format!("'{}'", text(&paragraph.runs)),
            },
            Kind::Quote { children, .. } => format!("quote({})", shape(children)),
            Kind::Table(table) => {
                let cells = table.rows.iter().flat_map(|row| &row.cells).map(|cell| shape(&cell.blocks));
                format!("table({})", cells.collect::<Vec<_>>().join("|"))
            }
            Kind::Code { language, runs } => {
                format!("code:{}:'{}'", language.as_deref().unwrap_or(""), text(runs))
            }
            Kind::PullQuote { runs, author } => format!("pull('{}','{}')", text(runs), text(author)),
            Kind::Buttons { buttons, .. } => format!("buttons{}", buttons.len()),
            Kind::Media(media) => format!("media('{}')", text(&media.caption)),
            _ => "other".into(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

fn assert_state(editor: &Editor, blocks: &str, caret: usize) {
    assert_eq!(shape(&editor.document().blocks), blocks);
    assert_eq!(editor.selection(), (caret, caret), "{blocks}");
}

#[test]
fn typing_in_one_place_is_one_step_and_a_step_elsewhere_is_its_own() {
    let mut editor = editor(vec![paragraph("p", "ab"), paragraph("q", "")], 3, 3);
    for letter in ["c", "d"] {
        editor.execute(Command::InsertText(letter.into()));
    }
    editor.execute(Command::Select { anchor: 1, head: 1 });
    editor.execute(Command::InsertText("x".into()));
    assert_state(&editor, "'xabcd' ''", 2);
    editor.execute(Command::Undo);
    assert_state(&editor, "'abcd' ''", 1);
    assert!(editor.can_redo());
    editor.execute(Command::Undo);
    assert_state(&editor, "'ab' ''", 3);
    assert!(!editor.can_undo());
    editor.execute(Command::Redo);
    editor.execute(Command::Redo);
    assert_state(&editor, "'xabcd' ''", 2);
    assert!(!editor.can_redo());
    editor.execute(Command::InsertText("z".into()));
    editor.execute(Command::Undo);
    editor.execute(Command::InsertText("y".into()));
    assert!(!editor.can_redo());
}

#[test]
fn a_hundred_steps_are_kept() {
    let mut editor = editor(vec![paragraph("p", "")], 1, 1);
    for _ in 0..105 {
        editor.execute(Command::InsertText("\n".into()));
    }
    let mut steps = 0;
    while editor.can_undo() {
        editor.execute(Command::Undo);
        steps += 1;
    }
    assert_eq!((steps, shape(&editor.document().blocks)), (100, "'/////'".into()));
}

#[test]
fn a_selection_across_cells_clears_each_and_types_into_the_first() {
    // The texts of the cells start at 4 and 11.
    let mut editor = editor(vec![table(["one", "two"])], 5, 12);
    editor.execute(Command::InsertText("X".into()));
    assert_state(&editor, "table('oX'|'wo')", 6);
    editor.execute(Command::Undo);
    assert_eq!(editor.selection(), (5, 12));
    assert_eq!(shape(&editor.document().blocks), "table('one'|'two')");
}

#[test]
fn a_covered_table_goes_with_the_selection() {
    let mut editor = editor(vec![paragraph("p", "ab"), table(["c", "d"]), paragraph("q", "ef")], 2, 20);
    editor.execute(Command::InsertText("-".into()));
    assert_eq!(shape(&editor.document().blocks), "'a-f'");
}

#[test]
fn a_selection_from_text_into_a_quote_keeps_the_quote() {
    let mut editor = editor(vec![paragraph("p", "ab"), quote(vec![paragraph("c", "cd")])], 2, 7);
    editor.execute(Command::InsertText("-".into()));
    assert_state(&editor, "'a-' quote('d')", 3);
}

#[test]
fn a_whole_letter_is_deleted_either_way() {
    let mut editor = editor(vec![paragraph("p", "a👍e\u{301}")], 6, 6);
    editor.execute(Command::DeleteBackward);
    assert_state(&editor, "'a👍'", 4);
    editor.execute(Command::Select { anchor: 2, head: 2 });
    editor.execute(Command::DeleteForward);
    assert_state(&editor, "'a'", 2);
}

#[test]
fn delete_forward_inside_a_multi_unit_letter_deletes_only_that_letter() {
    let mut combining = editor(vec![paragraph("p", "e\u{301}ab")], 2, 2);
    combining.execute(Command::DeleteForward);
    assert_state(&combining, "'ab'", 1);

    let mut emoji = editor(vec![paragraph("p", "👍ab")], 2, 2);
    emoji.execute(Command::DeleteForward);
    assert_state(&emoji, "'ab'", 1);

    let mut zwj = editor(vec![paragraph("p", "👨\u{200d}👩\u{200d}👧ab")], 6, 6);
    zwj.execute(Command::DeleteForward);
    assert_state(&zwj, "'ab'", 1);

    let mut in_table = editor(vec![table(["e\u{301}ab", "z"])], 5, 5);
    in_table.execute(Command::DeleteForward);
    assert_state(&in_table, "table('ab'|'z')", 4);
}

#[test]
fn deleting_a_selection_with_one_edge_inside_a_combining_letter_removes_the_whole_letter() {
    let source = "xe\u{301}z";
    for (low, high, expected, caret) in [(1, 3, "'z'", 1), (3, 5, "'x'", 2)] {
        for selection in [(low, high), (high, low)] {
            for command in [Command::DeleteBackward, Command::DeleteForward] {
                let mut editor = editor(vec![paragraph("p", source)], selection.0, selection.1);
                editor.execute(command);
                assert_state(&editor, expected, caret);
                editor.execute(Command::Undo);
                assert_eq!(shape(&editor.document().blocks), "'xe\u{301}z'");
                assert_eq!(editor.selection(), selection);
                editor.execute(Command::Redo);
                assert_state(&editor, expected, caret);
            }
        }
    }
}

#[test]
fn deleting_a_selection_entirely_inside_a_multi_scalar_symbol_removes_it_once() {
    for symbol in ["👩\u{200d}💻", "🇺🇳", "👍🏽"] {
        let source = format!("a{symbol}b");
        let last_inside = 1 + symbol.encode_utf16().count();
        for command in [Command::DeleteBackward, Command::DeleteForward] {
            let mut editor = editor(vec![paragraph("p", &source)], 3, last_inside);
            assert_ne!(editor.selection().0, editor.selection().1);
            editor.execute(command);
            assert_state(&editor, "'ab'", 2);
        }
    }
}

#[test]
fn deleting_a_selection_that_splits_a_letter_across_runs_keeps_the_other_styles() {
    let runs = vec![
        Run { text: "x".into(), number: 0 },
        Run { text: "e".into(), number: 1 },
        Run { text: "\u{301}".into(), number: 2 },
        Run { text: "z".into(), number: 3 },
    ];
    let block = block("p", Kind::Paragraph(Paragraph { runs: runs.clone(), ..Paragraph::default() }));
    let mut editor = editor(vec![block], 3, 4);
    editor.execute(Command::DeleteForward);
    assert_state(&editor, "'xz'", 2);
    let Kind::Paragraph(paragraph) = &editor.document().blocks[0].kind else { panic!("expected a paragraph") };
    assert_eq!(paragraph.runs, vec![runs[0].clone(), runs[3].clone()]);
}

#[test]
fn deleting_a_selection_across_paragraphs_removes_both_partial_letters() {
    let blocks = vec![paragraph("p", "xe\u{301}"), paragraph("q", "o\u{301}z")];
    let mut editor = editor(blocks, 7, 3);
    editor.execute(Command::DeleteBackward);
    assert_state(&editor, "'xz'", 2);
    editor.execute(Command::Undo);
    assert_eq!(shape(&editor.document().blocks), "'xe\u{301}' 'o\u{301}z'");
    assert_eq!(editor.selection(), (7, 3));
}

#[test]
fn deleting_a_selection_across_table_cells_keeps_the_cells_separate() {
    let mut editor = editor(vec![table(["e\u{301}a", "o\u{301}b"])], 5, 12);
    editor.execute(Command::DeleteForward);
    assert_state(&editor, "table(''|'b')", 4);
    editor.execute(Command::Undo);
    assert_eq!(shape(&editor.document().blocks), "table('e\u{301}a'|'o\u{301}b')");
    assert_eq!(editor.selection(), (5, 12));
}

#[test]
fn deleting_a_selection_at_a_valid_edge_keeps_the_adjacent_letter() {
    for (low, high, expected, caret) in [(1, 2, "'e\u{301}z'", 1), (4, 5, "'xe\u{301}'", 4)] {
        let mut editor = editor(vec![paragraph("p", "xe\u{301}z")], low, high);
        editor.execute(Command::DeleteBackward);
        assert_state(&editor, expected, caret);
    }
}

#[test]
fn deleting_to_a_word_with_a_selection_uses_the_selection_edges() {
    let mut editor = editor(vec![paragraph("p", "xe\u{301}z next")], 3, 4);
    editor.execute(Command::DeleteTo { movement: Movement::WordRight, forward: true });
    assert_state(&editor, "'xz next'", 2);
}

#[test]
fn delete_forward_at_the_end_joins_the_next_paragraph() {
    let mut top = editor(vec![paragraph("p", "ab"), paragraph("q", "cd")], 3, 3);
    top.execute(Command::DeleteForward);
    assert_state(&top, "'abcd'", 3);
    let mut inside = editor(vec![quote(vec![paragraph("p", "ab"), paragraph("q", "cd")])], 4, 4);
    inside.execute(Command::DeleteForward);
    assert_state(&inside, "quote('abcd')", 4);
}

#[test]
fn delete_in_the_first_place_of_a_cell_stays_in_the_table_until_it_is_empty() {
    let mut full = editor(vec![paragraph("p", "a"), table(["", "b"])], 7, 7);
    full.execute(Command::DeleteBackward);
    assert_state(&full, "'a' table(''|'b')", 2);
    let mut empty = editor(vec![paragraph("p", "a"), table(["", ""]), paragraph("q", "z")], 7, 7);
    empty.execute(Command::DeleteBackward);
    assert_state(&empty, "'a' 'z'", 4);
}

#[test]
fn return_on_an_empty_list_item_goes_up_a_level_and_then_leaves_the_list() {
    let mut editor = editor(vec![item("p", "", 1)], 1, 1);
    let enter = Command::Return { leaving_block: false };
    editor.execute(enter.clone());
    assert_state(&editor, "-0", 1);
    editor.execute(enter.clone());
    assert_state(&editor, "''", 1);
    editor.execute(enter);
    assert_state(&editor, "'/'", 2);
}

#[test]
fn return_on_a_blank_last_line_leaves_a_quote_and_a_code_block() {
    let enter = Command::Return { leaving_block: false };
    let mut quoted = editor(vec![quote(vec![paragraph("p", "a"), paragraph("q", "")])], 5, 5);
    quoted.execute(enter.clone());
    assert_state(&quoted, "quote('a') ''", 6);
    let mut alone = editor(vec![quote(vec![paragraph("p", "")])], 2, 2);
    alone.execute(enter.clone());
    assert_state(&alone, "''", 1);
    let code = block("code", Kind::Code { language: None, runs: run("a\n") });
    let mut coded = editor(vec![code], 6, 6);
    coded.execute(enter);
    assert_state(&coded, "code::'a' ''", 8);
}

#[test]
fn return_with_shift_leaves_a_block_for_a_new_paragraph() {
    let leave = Command::Return { leaving_block: true };
    let mut pulled = editor(vec![block("pull", Kind::PullQuote { runs: run("a"), author: run("") })], 1, 1);
    pulled.execute(leave.clone());
    assert_state(&pulled, "pull('a','') ''", 6);
    let mut celled = editor(vec![table(["a", "b"]), paragraph("q", "c")], 4, 4);
    celled.execute(leave);
    assert_eq!(shape(&celled.document().blocks), "table('a'|'b') 'c'");
    assert_eq!(celled.selection(), (15, 15));
    assert!(!celled.can_undo());
}

#[test]
fn delete_at_the_start_of_an_empty_block_turns_it_into_a_paragraph() {
    let code = block("code", Kind::Code { language: None, runs: Vec::new() });
    let mut coded = editor(vec![code], 4, 4);
    coded.execute(Command::DeleteBackward);
    assert_state(&coded, "''", 1);
    coded.execute(Command::Undo);
    assert_state(&coded, "code::''", 4);
    let pull = block("pull", Kind::PullQuote { runs: Vec::new(), author: run("me") });
    let mut pulled = editor(vec![pull], 1, 1);
    pulled.execute(Command::DeleteBackward);
    assert_state(&pulled, "'' 'me'", 1);
    let mut quoted = editor(vec![quote(vec![paragraph("p", "a")])], 2, 2);
    quoted.execute(Command::DeleteBackward);
    assert_state(&quoted, "'a'", 1);
}

#[test]
fn delete_removes_one_button_and_then_the_row() {
    let row = block("row", Kind::Buttons { buttons: vec![0, 0], alignment: ButtonAlignment::Justify });
    let mut editor = editor(vec![paragraph("p", "a"), row], 5, 5);
    editor.execute(Command::DeleteBackward);
    assert_state(&editor, "'a' buttons1", 5);
    editor.execute(Command::DeleteBackward);
    assert_state(&editor, "'a'", 2);
}

#[test]
fn an_empty_paragraph_after_media_goes_and_the_caret_steps_into_the_caption() {
    let media = Media {
        kind: MediaKind::Image,
        media_id: "m".into(),
        display_width: None,
        height: None,
        caption: run("cap"),
        spoiler: false,
    };
    let mut editor = editor(vec![block("media", Kind::Media(media)), paragraph("p", "")], 9, 9);
    editor.execute(Command::DeleteBackward);
    assert_state(&editor, "media('cap')", 6);
}

#[test]
fn a_checklist_box_and_a_code_language_change_in_one_step() {
    let list = Some(List { marker: Marker::Checklist, level: 0, checked: Some(false) });
    let checked = Paragraph { runs: run("do"), list, ..Paragraph::default() };
    let code = Kind::Code { language: None, runs: run("x") };
    let mut editor = editor(vec![block("i", Kind::Paragraph(checked)), block("c", code)], 8, 8);
    editor.execute(Command::ToggleChecklist(BlockId("i".into())));
    let Kind::Paragraph(paragraph) = &editor.document().blocks[0].kind else { panic!("a paragraph") };
    assert_eq!(paragraph.list.and_then(|list| list.checked), Some(true));
    editor.execute(Command::SetCodeLanguage(" rs ".into()));
    assert_state(&editor, "-0do code:rs:'x'", 10);
    editor.execute(Command::Undo);
    assert_state(&editor, "-0do code::'x'", 8);
}

#[test]
fn a_selection_with_media_is_not_quoted() {
    let group =
        Group { kind: GroupKind::Collage, media_ids: vec!["m".into()], caption: run("c"), spoilers: vec![false] };
    let mut editor = editor(vec![paragraph("p", "a"), block("g", Kind::Group(group))], 1, 7);
    let before = editor.document().clone();
    editor.execute(Command::Quote);
    assert_eq!(editor.document(), &before);
    assert!(!editor.can_undo());
}

#[test]
fn a_button_row_is_appended_aligned_and_deleted() {
    let row = block("row", Kind::Buttons { buttons: vec![0], alignment: ButtonAlignment::Justify });
    let mut editor = editor(vec![paragraph("p", "a"), row], 1, 1);
    let id = BlockId("row".into());
    editor.execute(Command::AppendButton { row: id.clone(), button: 1 });
    assert_state(&editor, "'a' buttons2", 6);
    editor.execute(Command::AlignButtons { row: id.clone(), alignment: ButtonAlignment::Right });
    let Kind::Buttons { alignment, .. } = editor.document().blocks[1].kind else { panic!("a row") };
    assert_eq!(alignment, ButtonAlignment::Right);
    editor.execute(Command::DeleteButtonRow(id));
    assert_state(&editor, "'a'", 2);
}

#[test]
fn a_selected_tile_is_what_delete_takes() {
    let group = Group {
        kind: GroupKind::Collage,
        media_ids: vec!["m".into(), "n".into()],
        caption: run("c"),
        spoilers: vec![false, true],
    };
    let mut editor = editor(vec![block("g", Kind::Group(group))], 0, 0);
    let id = BlockId("g".into());
    editor.execute(Command::ReplaceMedia { block: id.clone(), tile: Some(1), media_id: "o".into() });
    editor.execute(Command::SelectTile { block: id, tile: 0 });
    editor.execute(Command::DeleteBackward);
    let Kind::Group(group) = &editor.document().blocks[0].kind else { panic!("a group") };
    assert_eq!((group.media_ids.as_slice(), group.spoilers.as_slice()), (&["o".to_string()][..], &[true][..]));
}

#[test]
fn an_indivisible_thing_is_replaced_or_deleted_in_its_place() {
    let mut editor = editor(vec![paragraph("p", "ab")], 2, 2);
    let atom = Attribute { indivisible: true, next: 0, without_link: 7, ..Attribute::default() };
    editor.numbers_mut().register(7, atom);
    editor.execute(Command::InsertAtom { number: Some(7), replacing: None });
    assert_eq!(editor.number_at(2), Some(7));
    editor.execute(Command::ReplaceAtom { at: 2, number: None });
    assert_state(&editor, "'ab'", 2);
    editor.execute(Command::ReplaceAtom { at: 1, number: None });
    assert_state(&editor, "'ab'", 2);
}

const MOVEMENTS: [Movement; 8] = [
    Movement::Left,
    Movement::Right,
    Movement::WordLeft,
    Movement::WordRight,
    Movement::ParagraphBackward,
    Movement::ParagraphForward,
    Movement::DocumentStart,
    Movement::DocumentEnd,
];

fn move_by(editor: &mut Editor, movement: Movement) -> usize {
    editor.execute(Command::Move { movement, extending: false });
    editor.selection().1
}

#[test]
fn paragraphs_are_the_lines_between_breaks() {
    let mut editor = editor(vec![paragraph("p", "ab\ncd"), paragraph("q", "ef")], 5, 5);
    assert_eq!(move_by(&mut editor, Movement::ParagraphBackward), 4);
    assert_eq!(move_by(&mut editor, Movement::ParagraphBackward), 1);
    assert_eq!(move_by(&mut editor, Movement::ParagraphForward), 4);
    assert_eq!(move_by(&mut editor, Movement::ParagraphForward), 8);
}

#[test]
fn a_word_is_deleted_no_further_than_the_line() {
    let mut editor = editor(vec![paragraph("p", "one two\nsix")], 8, 8);
    editor.execute(Command::DeleteTo { movement: Movement::WordLeft, forward: false });
    assert_state(&editor, "'one /six'", 5);
    editor.execute(Command::DeleteTo { movement: Movement::WordRight, forward: true });
    assert_state(&editor, "'one six'", 5);
    assert!(editor.allows(Offer::Undo) && !editor.allows(Offer::Copy));
}

#[test]
fn delete_to_word_from_inside_a_combining_letter_removes_the_whole_letter() {
    let source = "one e\u{301} two";
    for (movement, forward) in [(Movement::WordLeft, false), (Movement::WordRight, true)] {
        let mut editor = editor(vec![paragraph("p", source)], 6, 6);
        editor.execute(Command::DeleteTo { movement, forward });
        assert_state(&editor, "'one  two'", 5);
        editor.execute(Command::Undo);
        assert_state(&editor, "'one e\u{301} two'", 6);
        editor.execute(Command::Redo);
        assert_state(&editor, "'one  two'", 5);
    }
}

#[test]
fn delete_to_word_keeps_multi_scalar_symbols_whole_in_both_directions() {
    for symbol in ["👍", "👨\u{200d}👩\u{200d}👧", "🇺🇳"] {
        let source = format!("a{symbol}b");
        let end = 2 + symbol.encode_utf16().count();
        for caret in 3..end {
            let mut backward = editor(vec![paragraph("p", &source)], caret, caret);
            backward.execute(Command::DeleteTo { movement: Movement::WordLeft, forward: false });
            assert_state(&backward, "'b'", 1);

            let mut forward = editor(vec![paragraph("p", &source)], caret, caret);
            forward.execute(Command::DeleteTo { movement: Movement::WordRight, forward: true });
            assert_state(&forward, "'a'", 2);
        }
    }
}

#[test]
fn delete_to_word_across_style_runs_preserves_the_surrounding_runs() {
    let runs = vec![
        Run { text: "a ".into(), number: 0 },
        Run { text: "e".into(), number: 1 },
        Run { text: "\u{301}".into(), number: 2 },
        Run { text: " b".into(), number: 3 },
    ];
    for (movement, forward) in [(Movement::WordLeft, false), (Movement::WordRight, true)] {
        let paragraph = block("p", Kind::Paragraph(Paragraph { runs: runs.clone(), ..Paragraph::default() }));
        let mut editor = editor(vec![paragraph], 4, 4);
        editor.execute(Command::DeleteTo { movement, forward });
        assert_state(&editor, "'a  b'", 3);
        let Kind::Paragraph(paragraph) = &editor.document().blocks[0].kind else { panic!("expected a paragraph") };
        assert_eq!(paragraph.runs, vec![runs[0].clone(), runs[3].clone()]);
    }
}

#[test]
fn delete_to_word_keeps_a_cluster_at_an_already_valid_caret_boundary() {
    let mut backward = editor(vec![paragraph("p", "one e\u{301}")], 5, 5);
    backward.execute(Command::DeleteTo { movement: Movement::WordLeft, forward: false });
    assert_state(&backward, "'e\u{301}'", 1);

    let mut forward = editor(vec![paragraph("p", "e\u{301} two")], 3, 3);
    forward.execute(Command::DeleteTo { movement: Movement::WordRight, forward: true });
    assert_state(&forward, "'e\u{301}'", 3);
}

#[test]
fn delete_to_word_does_not_change_the_other_table_cell() {
    let mut left = editor(vec![table(["e\u{301} left", "right"])], 5, 5);
    left.execute(Command::DeleteTo { movement: Movement::WordLeft, forward: false });
    assert_state(&left, "table(' left'|'right')", 4);

    let mut right = editor(vec![table(["left", "right e\u{301}"])], 19, 19);
    right.execute(Command::DeleteTo { movement: Movement::WordRight, forward: true });
    assert_state(&right, "table('left'|'right ')", 18);
}

#[test]
fn delete_to_document_edge_preserves_the_line_separator() {
    for separator in ["\n", "\r\n", "\u{2029}"] {
        let source = format!("e\u{301} one{separator}two");
        let mut editor = editor(vec![paragraph("p", &source)], 2, 2);
        editor.execute(Command::DeleteTo { movement: Movement::DocumentEnd, forward: true });
        let Kind::Paragraph(paragraph) = &editor.document().blocks[0].kind else { panic!("expected a paragraph") };
        assert_eq!(paragraph.runs, run(&format!("{separator}two")));
        assert_eq!(editor.selection(), (1, 1));
    }
}

#[test]
fn a_cancelled_composition_leaves_the_document_as_it_was() {
    let mut editor = editor(vec![paragraph("p", "ab")], 2, 2);
    editor.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    assert_eq!(editor.marked(), Some((2, 1)));
    editor.execute(Command::CancelMarked);
    assert_eq!(editor.marked(), None);
    assert_state(&editor, "'ab'", 2);
}

#[test]
fn cancelling_a_composition_drops_only_its_own_pending_undo_step() {
    let mut fresh = editor(vec![paragraph("p", "ab")], 2, 2);
    fresh.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    assert!(fresh.can_undo());
    fresh.execute(Command::CancelMarked);
    assert_eq!(fresh.marked(), None);
    assert!(!fresh.can_undo());
    assert!(!fresh.can_redo());
    assert!(!fresh.answer().can_undo);
    fresh.execute(Command::Undo);
    assert!(!fresh.can_redo());
    assert_state(&fresh, "'ab'", 2);

    let mut emptied = editor(vec![paragraph("p", "ab")], 2, 2);
    emptied.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    emptied.execute(Command::Mark { text: "にほ".into(), selected: (2, 0) });
    emptied.execute(Command::Mark { text: String::new(), selected: (0, 0) });
    assert_eq!(emptied.marked(), None);
    assert!(!emptied.can_undo());
    assert!(!emptied.can_redo());
    assert_state(&emptied, "'ab'", 2);

    let mut continued = editor(vec![paragraph("p", "ab")], 3, 3);
    continued.execute(Command::InsertText("x".into()));
    continued.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    continued.execute(Command::CancelMarked);
    assert_state(&continued, "'abx'", 4);
    assert!(continued.can_undo());
    continued.execute(Command::Undo);
    assert_state(&continued, "'ab'", 3);
    assert!(!continued.can_undo());

    let mut separated = editor(vec![paragraph("p", "ab")], 3, 3);
    separated.execute(Command::InsertText("x".into()));
    separated.execute(Command::Select { anchor: 1, head: 1 });
    separated.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    separated.execute(Command::CancelMarked);
    assert_state(&separated, "'abx'", 1);
    assert!(separated.can_undo());
    separated.execute(Command::Undo);
    assert_state(&separated, "'ab'", 3);
    assert!(!separated.can_undo());
}

#[test]
fn up_and_down_add_a_paragraph_past_a_block_that_traps_the_caret() {
    let code = block("c", Kind::Code { language: None, runs: run("x") });
    let mut editor = editor(vec![code], 4, 4);
    let key = Vertical { down: true, place: 4, first_line: true, last_line: true, at_edge: true, extending: false };
    editor.execute(Command::Vertical(key));
    assert_state(&editor, "code::'x' ''", 8);
    editor.execute(Command::Vertical(Vertical { down: false, place: 4, ..key }));
    assert_state(&editor, "'' code::'x' ''", 1);
}

#[test]
fn copied_blocks_are_pasted_with_new_ids_and_split_the_paragraph() {
    let mut editor = editor(vec![paragraph("p", "ab"), paragraph("q", "cd")], 2, 6);
    let clip = editor.copy(ClipMedia::Withheld).expect("a selection");
    assert_eq!(clip.text, "b\nc");
    assert_eq!(shape(&clip.blocks), "'b' 'c'");
    editor.execute(Command::Select { anchor: 3, head: 3 });
    editor.execute(Command::Paste { blocks: clip.blocks, present_media: Vec::new() });
    assert_state(&editor, "'abb' 'c' 'cd'", 7);
    let ids: Vec<&str> = editor.document().blocks.iter().map(|block| block.id.0.as_str()).collect();
    assert!(ids[0] == "p" && ids[1].starts_with("new") && ids[2] == "q");
}

#[test]
fn plain_text_of_one_line_replaces_and_of_several_lines_makes_paragraphs() {
    let mut editor = editor(vec![paragraph("p", "ab")], 2, 2);
    editor.execute(Command::PasteText("x".into()));
    assert_state(&editor, "'axb'", 3);
    editor.execute(Command::PasteText("1\r\n2".into()));
    assert_state(&editor, "'ax1' '2b'", 7);
}

#[test]
fn rows_pasted_into_a_table_of_the_same_width_go_under_the_caret() {
    let mut editor = editor(vec![table(["a", "b"])], 0, 0);
    editor.execute(Command::SelectTable { table: BlockId("table".into()), columns: false, first: 0, last: 0 });
    let clip = editor.copy(ClipMedia::Withheld).expect("a row");
    assert_eq!(clip.text, "a\tb");
    editor.execute(Command::Paste { blocks: clip.blocks, present_media: Vec::new() });
    assert_eq!(shape(&editor.document().blocks), "table('a'|'b'|'a'|'b')");
}

#[test]
fn a_cut_takes_the_selection_in_a_step_of_its_own() {
    let mut editor = editor(vec![paragraph("p", "abc")], 2, 3);
    assert_eq!(editor.copy(ClipMedia::Withheld).map(|clip| clip.text), Some("b".into()));
    editor.execute(Command::Cut(ClipMedia::Withheld));
    assert_state(&editor, "'ac'", 2);
    editor.execute(Command::Undo);
    assert_eq!(editor.selection(), (2, 3));
}

/// A paragraph "ab", a picture with the caption "cap", a paragraph "cd": the texts start at 1, 7 and 13.
fn pictured() -> Vec<Block> {
    let media = Media {
        kind: MediaKind::Image,
        media_id: "photo".into(),
        display_width: None,
        height: None,
        caption: run("cap"),
        spoiler: true,
    };
    vec![paragraph("p", "ab"), block("m", Kind::Media(media)), paragraph("q", "cd")]
}

#[test]
fn media_leaves_the_editor_only_when_the_app_allows_it() {
    let mut editor = editor(pictured(), 2, 14);
    assert_eq!(ClipMedia::default(), ClipMedia::Withheld);
    let withheld = editor.copy(ClipMedia::default()).expect("a selection");
    assert_eq!((shape(&withheld.blocks), withheld.text.as_str()), ("'b' 'cap' 'c'".into(), "b\ncap\nc"));
    let before = editor.document().clone();
    editor.execute(Command::Cut(ClipMedia::Withheld));
    assert_eq!(editor.document(), &before);
    assert!(!editor.can_undo());
    let allowed = editor.copy(ClipMedia::Allowed).expect("a selection");
    assert_eq!((shape(&allowed.blocks), allowed.text), ("'b' media('cap') 'c'".into(), withheld.text));
    editor.execute(Command::Cut(ClipMedia::Allowed));
    assert_state(&editor, "'ad'", 2);
}

#[test]
fn a_cut_of_text_alone_needs_no_permission() {
    let mut editor = editor(pictured(), 1, 3);
    editor.execute(Command::Cut(ClipMedia::Withheld));
    assert_state(&editor, "'' media('cap') 'cd'", 1);
}

#[test]
fn a_pasted_picture_comes_back_while_the_app_has_it_and_else_its_caption() {
    let mut from = editor(pictured(), 2, 14);
    let clip = from.copy(ClipMedia::Allowed).expect("a selection");
    let present = vec!["photo".to_string()];
    let mut there = editor(vec![paragraph("x", "")], 1, 1);
    there.execute(Command::Paste { blocks: clip.blocks.clone(), present_media: present });
    assert_eq!(shape(&there.document().blocks), "'b' media('cap') 'c'");
    let Kind::Media(media) = &there.document().blocks[1].kind else { panic!("media") };
    assert!(media.spoiler && media.media_id == "photo");
    let mut gone = editor(vec![paragraph("x", "")], 1, 1);
    gone.execute(Command::Paste { blocks: clip.blocks, present_media: Vec::new() });
    assert_eq!(shape(&gone.document().blocks), "'b' 'cap' 'c'");
}

#[test]
fn a_group_keeps_the_pictures_that_are_still_there() {
    let group = Group {
        kind: GroupKind::Collage,
        media_ids: vec!["one".into(), "two".into(), "three".into()],
        caption: Vec::new(),
        spoilers: vec![false, true, true],
    };
    let mut editor = editor(vec![paragraph("p", "")], 1, 1);
    let blocks = vec![block("g", Kind::Group(group))];
    editor.execute(Command::Paste { blocks: blocks.clone(), present_media: vec!["one".into(), "three".into()] });
    let found = editor.document().blocks.iter().find_map(|block| match &block.kind {
        Kind::Group(group) => Some((group.media_ids.clone(), group.spoilers.clone())),
        _ => None,
    });
    assert_eq!(found, Some((vec!["one".to_string(), "three".to_string()], vec![false, true])));
    let before = editor.document().clone();
    editor.execute(Command::Paste { blocks, present_media: Vec::new() });
    assert_eq!(editor.document(), &before);
}

fn pictures(document: &Document) -> usize {
    document.blocks.iter().filter(|block| matches!(block.kind, Kind::Media(_) | Kind::Group(_))).count()
}

/// Key presses in any order at any place: nothing panics, the selection stays inside, and undo brings back
/// every document it came from.
#[test]
fn any_order_of_key_presses_stays_whole_and_undoes() {
    let code = block("code", Kind::Code { language: Some("rs".into()), runs: run("x\n") });
    let pull = block("pull", Kind::PullQuote { runs: run("say"), author: run("me") });
    let row = block("row", Kind::Buttons { buttons: vec![0, 0], alignment: ButtonAlignment::Justify });
    let media = Media {
        kind: MediaKind::Image,
        media_id: "m".into(),
        display_width: None,
        height: None,
        caption: run("cap"),
        spoiler: false,
    };
    let mut folded = quote(vec![paragraph("hidden", "h")]);
    folded.id = BlockId("folded".into());
    let Kind::Quote { collapsed, .. } = &mut folded.kind else { panic!("a quote") };
    *collapsed = true;
    let start = vec![
        paragraph("p", "a👍 b"),
        item("i", "one", 1),
        quote(vec![paragraph("c", "in"), paragraph("d", "")]),
        code,
        table(["a", ""]),
        pull,
        row,
        block("media", Kind::Media(media)),
        folded,
        paragraph("last", "end"),
    ];
    let mut seed = 1_u64;
    let mut next = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..500 {
        let mut editor = editor(start.clone(), 0, 0);
        let before = editor.document().clone();
        for _ in 0..40 {
            let size = editor.document().size();
            let anchor = next(size + 1);
            let head = if next(3) == 0 { next(size + 1) } else { anchor };
            let command = match next(45) {
                0 | 1 => Command::Select { anchor, head },
                2 => Command::InsertText("z".into()),
                3 => Command::InsertNewline,
                4 => Command::Return { leaving_block: next(2) == 0 },
                5 | 6 => Command::DeleteBackward,
                7 => Command::DeleteForward,
                8 => Command::SetParagraphStyle(Style::Heading1),
                9 => Command::SetList((next(2) == 0).then_some(Marker::Checklist)),
                10 => Command::ToggleChecklist(BlockId("i".into())),
                11 => Command::Indent,
                12 => Command::Outdent,
                13 => Command::ToggleCollapsed(BlockId(["quote", "folded"][next(2)].into())),
                14 => Command::Quote,
                15 => Command::PullQuote,
                16 => Command::CodeBlock,
                17 => Command::SetCodeLanguage(["", "swift"][next(2)].into()),
                18 => Command::Restyle(editor.selection_targets()),
                19 => Command::InsertMedia { kind: MediaKind::Image, media_id: "m".into() },
                20 => Command::InsertGroup { kind: GroupKind::Collage, media_ids: vec!["a".into(), "b".into()] },
                21 => Command::RemoveMedia(BlockId(["media", "new1"][next(2)].into())),
                22 => Command::InsertButtonRow(0),
                23 => Command::DeleteButtonRow(BlockId("row".into())),
                24 => Command::InsertAtom { number: Some(1), replacing: None },
                25 => Command::InsertInlineButton(1),
                26 => Command::ReplaceAtom { at: anchor, number: None },
                27 => Command::SelectTile { block: BlockId("new1".into()), tile: next(2) },
                28 => Command::Move { movement: MOVEMENTS[next(8)], extending: next(2) == 0 },
                29 => Command::DeleteTo { movement: MOVEMENTS[next(8)], forward: next(2) == 0 },
                30 => Command::Tab { backwards: next(2) == 0 },
                31 => Command::Vertical(Vertical {
                    down: next(2) == 0,
                    place: anchor,
                    first_line: next(2) == 0,
                    last_line: next(2) == 0,
                    at_edge: next(2) == 0,
                    extending: next(2) == 0,
                }),
                32 => Command::SelectWord { at: anchor },
                33 => Command::SelectAll,
                34 => Command::Mark { text: "にほ".into(), selected: (next(3), next(2)) },
                35 => Command::CancelMarked,
                36 => Command::Cut([ClipMedia::Allowed, ClipMedia::Withheld][next(2)]),
                37 => {
                    let copied = editor.copy(ClipMedia::Allowed).map(|clip| clip.blocks);
                    Command::Paste { blocks: copied.unwrap_or_default(), present_media: vec!["m".into()] }
                }
                38 => Command::PasteText("one\ntwo".into()),
                39 => Command::InsertTable { rows: 2, columns: 2 },
                40 => Command::DeleteRows,
                41 => Command::DeleteColumns,
                42 => Command::Undo,
                43 => Command::LineKey { forward: next(2) == 0, extending: next(2) == 0, starts: vec![0, next(9), 9] },
                _ => Command::Redo,
            };
            let shown = format!("{command:?}");
            let kept = (command == Command::Cut(ClipMedia::Withheld)).then(|| pictures(editor.document()));
            editor.execute(command);
            if let Some(kept) = kept {
                assert_eq!(pictures(editor.document()), kept, "round {round}: a withheld cut takes no media");
            }
            let shown = format!("{shown} -> {:?} {}", editor.selection(), editor.document().size());
            let (anchor, head) = editor.selection();
            assert!(anchor.max(head) <= editor.document().size(), "round {round}: {shown}");
        }
        while editor.can_undo() {
            editor.execute(Command::Undo);
        }
        assert_eq!(editor.document(), &before, "round {round}");
    }
}

/// A cell of two columns over two cells.
fn spanning() -> Block {
    let mut block = table(["over", ""]);
    let Kind::Table(table) = &mut block.kind else { unreachable!() };
    let mut top = table.rows[0].clone();
    top.id = BlockId("top".into());
    top.cells.truncate(1);
    top.cells[0].id = BlockId("wide".into());
    top.cells[0].column_span = 2;
    table.rows[0].cells[0].blocks = vec![paragraph("cp", "one")];
    table.rows[0].cells[1].blocks = vec![paragraph("dp", "two")];
    table.rows.insert(0, top);
    block
}

fn grid(editor: &Editor) -> Vec<Vec<(u32, u32)>> {
    let Kind::Table(table) = &editor.document().blocks[0].kind else { panic!("a table") };
    let spans = |row: &Row| row.cells.iter().map(|cell| (cell.column_span, cell.row_span)).collect();
    table.rows.iter().map(spans).collect()
}

fn select_columns(editor: &mut Editor, first: usize, last: usize) {
    let table = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table, columns: true, first, last });
}

#[test]
fn a_wide_table_scrolls_sideways_with_the_wheel() {
    let Kind::Table(mut table) = table(["Cell", "Cell"]).kind else { unreachable!() };
    table.column_widths = vec![200.; 6];
    let editor = editor(vec![block("table", Kind::Table(table))], 4, 4);
    let Kind::Table(table) = &editor.document().blocks[0].kind else { unreachable!() };
    let mut columns = table.layout_columns(368., 0.);
    assert!(columns.wheel(-30., 2.));
    assert_eq!(columns.scroll_x(), 30.);
    assert!(!columns.wheel(0., -30.));
    assert!(!columns.wheel(-30., 30.));
    assert_eq!(columns.scroll_x(), 30.);
    assert!(columns.wheel(-500., 0.));
    assert_eq!(columns.scroll_x(), 299.);
    assert!(columns.wheel(-5., 0.));
    assert_eq!(columns.scroll_x(), 299.);
    assert!(columns.wheel(500., 0.));
    assert_eq!(columns.scroll_x(), 0.);
}

#[test]
fn a_column_handle_selects_the_column_under_it_after_scrolling() {
    let mut editor = editor(vec![table(["left", "right"])], 4, 4);
    let Kind::Table(table) = &editor.document().blocks[0].kind else { unreachable!() };
    let mut columns = table.layout_columns(180., 0.);
    assert_eq!(columns.column_at(92.), Some(0));
    assert!(columns.wheel(-30., 2.));
    assert_eq!(columns.column_at(81.49), Some(0));
    assert_eq!(columns.column_at(81.5), Some(1));
    let column = columns.column_at(92.).unwrap();
    select_columns(&mut editor, column, column);
    editor.execute(Command::TableMenu(TableAction::DeleteColumns));
    assert_eq!(shape(&editor.document().blocks), "table('left')");
    editor.execute(Command::Undo);
    assert_eq!(shape(&editor.document().blocks), "table('left'|'right')");
}

#[test]
fn revealing_a_column_leaves_room_on_either_side_until_the_grid_edge() {
    let mut editor = editor(vec![paragraph("p", "")], 1, 1);
    editor.execute(Command::InsertTable { rows: 1, columns: 6 });
    let Kind::Table(table) = &editor.document().blocks[0].kind else { unreachable!() };
    let mut columns = table.layout_columns(368., 0.);
    assert!(!columns.reveal(1));
    assert!(columns.reveal(3));
    assert_eq!(columns.scroll_x(), 93.);
    assert!(!columns.reveal(3));
    assert!(columns.reveal(5));
    assert_eq!(columns.scroll_x(), 299.);
    assert!(columns.reveal(2));
    assert_eq!(columns.scroll_x(), 207.);
    assert!(!columns.reveal(usize::MAX));
    assert!(columns.reveal(0));
    assert_eq!(columns.scroll_x(), 0.);
}

#[test]
fn resizing_columns_keeps_their_proportions_and_clamps_the_scroll() {
    let Kind::Table(mut table) = table(["a", "b"]).kind else { unreachable!() };
    table.column_widths = vec![100., 300.];
    let narrow = table.layout_columns(403., 30.);
    assert_eq!(narrow.scroll_x(), 10.);
    assert_eq!(narrow.column_range(0), Some(-9.0..101.));
    assert_eq!(narrow.column_range(1), Some(102.0..402.));
    let mut wide = table.layout_columns(603., narrow.scroll_x());
    assert_eq!(wide.column_range(0), Some(1.0..151.));
    assert_eq!(wide.column_range(1), Some(152.0..602.));
    assert_eq!(wide.column_range(2), None);
    assert_eq!(wide.scroll_x(), 0.);
    assert!(!wide.wheel(-30., 2.));
    assert!(!wide.reveal(1));

    table.bordered = false;
    table.column_widths.fill(0.);
    let even = table.layout_columns(300., 0.);
    assert_eq!(even.column_range(0), Some(0.0..150.));
    assert_eq!(even.column_range(1), Some(150.0..300.));
    assert_eq!(even.column_at(150.), Some(1));
}

#[test]
fn the_column_under_the_pointer_accounts_for_the_stack_origin_and_scroll() {
    use loom_runtime::controls::Point;

    let blocks = [paragraph("lead", "Title"), table(["left", "right"]), table(["a", "b"])];
    let mut spacing = [[0.; 7]; 7];
    spacing[1][0] = 8.;
    spacing[1][4] = 16.;
    spacing[4][4] = 16.;
    let origin = Point { x: 16., y: 30. };
    let heights = [20., 70., 60.].into_iter();
    let placed: Vec<_> = BlockPlacement::stack(&blocks, 10, origin, 180., &spacing, heights).unwrap().collect();
    assert_eq!(placed[1].start, 18);
    assert_eq!(placed[1].frame.y, 74.);
    assert_eq!(placed[2].frame.y, 160.);
    let (index, local) = BlockPlacement::hit(&placed, Point { x: 108., y: 185. }, None).unwrap();
    assert_eq!(index, 2);
    let Kind::Table(table) = &blocks[index].kind else { unreachable!() };
    let mut columns = table.layout_columns(placed[index].frame.width, 0.);
    assert_eq!(columns.column_at(local.x), Some(0));
    assert!(columns.wheel(-30., 2.));
    assert_eq!(columns.column_at(local.x), Some(1));
}

#[test]
fn a_column_put_under_a_wide_cell_widens_it_and_goes_with_it() {
    let mut editor = editor(vec![spanning()], 0, 0);
    select_columns(&mut editor, 0, 0);
    editor.execute(Command::InsertColumn { left: false });
    assert_eq!(grid(&editor), [vec![(3, 1)], vec![(1, 1), (1, 1), (1, 1)]]);
    select_columns(&mut editor, 1, 1);
    editor.execute(Command::DeleteBackward);
    assert_eq!(grid(&editor), [vec![(2, 1)], vec![(1, 1), (1, 1)]]);
    assert_eq!(editor.table_selection(), None);
}

#[test]
fn every_row_selected_takes_the_table_and_leaves_a_paragraph() {
    let mut editor = editor(vec![spanning()], 0, 0);
    let table = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table, columns: false, first: 0, last: 1 });
    editor.execute(Command::DeleteForward);
    assert_eq!(shape(&editor.document().blocks), "''");
    editor.execute(Command::Undo);
    assert_eq!(grid(&editor).len(), 2);
}

fn row_spanning(span: u32) -> Block {
    let mut block = table(["tall", "top"]);
    let Kind::Table(table) = &mut block.kind else { unreachable!() };
    table.rows[0].cells[0].row_span = span;
    let extra = |id: &str, cells: Vec<Cell>| Row { id: BlockId(id.into()), height: None, cells };
    let template = table.rows[0].cells[1].clone();
    let cell = |id: &str, text: &str| {
        let mut cell = template.clone();
        cell.id = BlockId(id.into());
        cell.blocks = vec![paragraph(&format!("{id}p"), text)];
        cell
    };
    table.rows.push(extra("r1", vec![cell("c1", "mid")]));
    if span >= 3 {
        table.rows.push(extra("r2", vec![cell("c2", "end")]));
    } else {
        table.rows.push(extra("r2", vec![cell("c2a", "left"), cell("c2b", "right")]));
    }
    block
}

#[test]
fn deleting_rows_shrinks_and_moves_cells_that_span_them() {
    let mut top = editor(vec![row_spanning(2)], 0, 0);
    let table_id = top.document().blocks[0].id.clone();
    top.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 0, last: 0 });
    top.execute(Command::DeleteRows);
    assert_eq!(grid(&top), [vec![(1, 1), (1, 1)], vec![(1, 1), (1, 1)]]);
    assert_eq!(shape(&top.document().blocks), "table('tall'|'mid'|'left'|'right')");
    let Kind::Table(table) = &top.document().blocks[0].kind else { panic!("a table") };
    assert!(table.rows[0].cells.iter().all(|cell| cell.header));
    top.execute(Command::Undo);
    assert_eq!(grid(&top), [vec![(1, 2), (1, 1)], vec![(1, 1)], vec![(1, 1), (1, 1)]]);

    let mut middle = editor(vec![row_spanning(2)], 0, 0);
    middle.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 1, last: 1 });
    middle.execute(Command::DeleteRows);
    assert_eq!(grid(&middle), [vec![(1, 1), (1, 1)], vec![(1, 1), (1, 1)]]);
    assert_eq!(shape(&middle.document().blocks), "table('tall'|'top'|'left'|'right')");

    let mut many = editor(vec![row_spanning(3)], 0, 0);
    many.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 0, last: 1 });
    many.execute(Command::DeleteRows);
    assert_eq!(grid(&many), [vec![(1, 1), (1, 1)]]);
    assert_eq!(shape(&many.document().blocks), "table('tall'|'end')");
    let Kind::Table(table) = &many.document().blocks[0].kind else { panic!("a table") };
    assert!(table.rows[0].cells.iter().all(|cell| cell.header));

    let mut two = row_spanning(2);
    let Kind::Table(table) = &mut two.kind else { unreachable!() };
    table.rows.pop();
    let mut last = editor(vec![two], 0, 0);
    last.execute(Command::SelectTable { table: table_id, columns: false, first: 1, last: 1 });
    last.execute(Command::DeleteRows);
    assert_eq!(grid(&last), [vec![(1, 1), (1, 1)]]);
    assert_eq!(shape(&last.document().blocks), "table('tall'|'top')");
}

#[test]
fn tab_and_shift_tab_cross_rows_shortened_by_spans() {
    let mut tall = editor(vec![row_spanning(2), paragraph("after", "end")], 0, 0);
    tall.execute(Command::Move { movement: Movement::DocumentStart, extending: false });
    for mark in ["1", "2", "3", "4", "5", "6"] {
        tall.execute(Command::InsertText(mark.into()));
        tall.execute(Command::Tab { backwards: false });
    }
    assert_eq!(shape(&tall.document().blocks), "table('1tall'|'2top'|'3mid'|'4left'|'5right') '6end'");

    let mut back = editor(vec![row_spanning(2)], 0, 0);
    back.execute(Command::Move { movement: Movement::DocumentEnd, extending: false });
    for mark in ["1", "2", "3", "4", "5"] {
        back.execute(Command::InsertText(mark.into()));
        back.execute(Command::Tab { backwards: true });
    }
    assert_eq!(shape(&back.document().blocks), "table('5tall'|'4top'|'3mid'|'2left'|'right1')");

    let mut two = row_spanning(2);
    let Kind::Table(table) = &mut two.kind else { unreachable!() };
    table.rows.pop();
    let mut leaving = editor(vec![two, paragraph("after", "end")], 0, 0);
    leaving.execute(Command::Move { movement: Movement::DocumentStart, extending: false });
    for _ in 0..3 {
        leaving.execute(Command::Tab { backwards: false });
    }
    leaving.execute(Command::InsertText("x".into()));
    assert_eq!(shape(&leaving.document().blocks), "table('tall'|'top'|'mid') 'xend'");

    let mut wide = editor(vec![spanning(), paragraph("after", "end")], 0, 0);
    wide.execute(Command::Move { movement: Movement::DocumentStart, extending: false });
    for mark in ["1", "2", "3", "4"] {
        wide.execute(Command::InsertText(mark.into()));
        wide.execute(Command::Tab { backwards: false });
    }
    assert_eq!(shape(&wide.document().blocks), "table('1over'|'2one'|'3two') '4end'");

    let mut wide_back = editor(vec![spanning()], 0, 0);
    wide_back.execute(Command::Move { movement: Movement::DocumentEnd, extending: false });
    for mark in ["1", "2", "3"] {
        wide_back.execute(Command::InsertText(mark.into()));
        wide_back.execute(Command::Tab { backwards: true });
    }
    assert_eq!(shape(&wide_back.document().blocks), "table('3over'|'2one'|'two1')");

    let mut covered = row_spanning(2);
    let Kind::Table(table) = &mut covered.kind else { unreachable!() };
    table.rows[0].cells[1].row_span = 2;
    table.rows[1].cells.clear();
    let mut skip = editor(vec![covered.clone(), paragraph("after", "end")], 0, 0);
    skip.execute(Command::Move { movement: Movement::DocumentStart, extending: false });
    for mark in ["1", "2", "3", "4", "5"] {
        skip.execute(Command::InsertText(mark.into()));
        skip.execute(Command::Tab { backwards: false });
    }
    assert_eq!(shape(&skip.document().blocks), "table('1tall'|'2top'|'3left'|'4right') '5end'");

    let mut skip_back = editor(vec![covered], 0, 0);
    skip_back.execute(Command::Move { movement: Movement::DocumentEnd, extending: false });
    for mark in ["1", "2", "3", "4"] {
        skip_back.execute(Command::InsertText(mark.into()));
        skip_back.execute(Command::Tab { backwards: true });
    }
    assert_eq!(shape(&skip_back.document().blocks), "table('4tall'|'3top'|'2left'|'right1')");

    let mut trailing = row_spanning(2);
    let Kind::Table(table) = &mut trailing.kind else { unreachable!() };
    table.rows[0].cells[1].row_span = 2;
    table.rows[1].cells.clear();
    table.rows.pop();
    let mut exit_covered = editor(vec![trailing, paragraph("after", "end")], 0, 0);
    exit_covered.execute(Command::Move { movement: Movement::DocumentStart, extending: false });
    exit_covered.execute(Command::Tab { backwards: false });
    exit_covered.execute(Command::Tab { backwards: false });
    exit_covered.execute(Command::InsertText("x".into()));
    assert_eq!(shape(&exit_covered.document().blocks), "table('tall'|'top') 'xend'");
}

#[test]
fn a_colour_goes_to_the_selected_column_and_typing_drops_the_selection() {
    let mut editor = editor(vec![table(["a", "b"])], 0, 0);
    select_columns(&mut editor, 1, 1);
    let red = Color { red: 1., green: 0., blue: 0., alpha: 1. };
    editor.execute(Command::SetCellBackground(Some(red)));
    let Kind::Table(found) = &editor.document().blocks[0].kind else { panic!("a table") };
    assert_eq!(found.rows[0].cells.iter().map(|cell| cell.background).collect::<Vec<_>>(), [None, Some(red)]);
    assert!(editor.table_selection().is_some());
    editor.execute(Command::InsertText("x".into()));
    assert_eq!(editor.table_selection(), None);
    // The menu needs a selection.
    editor.execute(Command::TableMenu(TableAction::AddColumnRight));
    assert_eq!(grid(&editor), [vec![(1, 1), (1, 1)]]);
}

#[test]
fn alignment_and_background_follow_visual_columns_with_row_spans() {
    let mut editor = editor(vec![row_spanning(2)], 0, 0);
    let red = Color { red: 1., green: 0., blue: 0., alpha: 1. };
    let blue = Color { red: 0., green: 0., blue: 1., alpha: 1. };
    let alignments = |editor: &Editor| {
        let Kind::Table(table) = &editor.document().blocks[0].kind else { panic!("a table") };
        table.rows.iter().map(|row| row.cells.iter().map(|cell| cell.alignment).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let backgrounds = |editor: &Editor| {
        let Kind::Table(table) = &editor.document().blocks[0].kind else { panic!("a table") };
        table.rows.iter().map(|row| row.cells.iter().map(|cell| cell.background).collect::<Vec<_>>()).collect::<Vec<_>>()
    };

    select_columns(&mut editor, 0, 0);
    editor.execute(Command::SetColumnAlignment(Alignment::Right));
    assert_eq!(
        alignments(&editor),
        vec![
            vec![Alignment::Right, Alignment::Center],
            vec![Alignment::Center],
            vec![Alignment::Right, Alignment::Center],
        ]
    );
    editor.execute(Command::SetCellBackground(Some(red)));
    assert_eq!(
        backgrounds(&editor),
        vec![vec![Some(red), None], vec![None], vec![Some(red), None]]
    );

    select_columns(&mut editor, 1, 1);
    editor.execute(Command::SetColumnAlignment(Alignment::Left));
    assert_eq!(
        alignments(&editor),
        vec![
            vec![Alignment::Right, Alignment::Left],
            vec![Alignment::Left],
            vec![Alignment::Right, Alignment::Left],
        ]
    );
    editor.execute(Command::SetCellBackground(Some(blue)));
    assert_eq!(
        backgrounds(&editor),
        vec![vec![Some(red), Some(blue)], vec![Some(blue)], vec![Some(red), Some(blue)]]
    );

    let mut caret_editor = editor_at_row_span_cells();
    caret_editor.execute(Command::SetColumnAlignment(Alignment::Right));
    assert_eq!(
        alignments(&caret_editor),
        vec![
            vec![Alignment::Center, Alignment::Right],
            vec![Alignment::Right],
            vec![Alignment::Center, Alignment::Right],
        ]
    );

    let green = Color { red: 0., green: 1., blue: 0., alpha: 1. };
    let mut range_editor = editor_selecting_mid_to_right();
    range_editor.execute(Command::SetCellBackground(Some(green)));
    assert_eq!(
        backgrounds(&range_editor),
        vec![vec![None, None], vec![Some(green)], vec![None, Some(green)]]
    );
}

fn editor_at_row_span_cells() -> Editor {
    let mut editor = editor(vec![row_spanning(2)], 0, 0);
    let table_id = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table: table_id, columns: false, first: 1, last: 1 });
    let pos = editor.selection().1;
    editor.execute(Command::Select { anchor: pos, head: pos });
    editor
}

fn editor_selecting_mid_to_right() -> Editor {
    let mut editor = editor(vec![row_spanning(2)], 0, 0);
    let table_id = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 1, last: 1 });
    let mid = editor.selection().1;
    editor.execute(Command::SelectTable { table: table_id, columns: false, first: 2, last: 2 });
    editor.execute(Command::Tab { backwards: false });
    let right = editor.selection().1;
    editor.execute(Command::Select { anchor: mid, head: right });
    editor
}

#[test]
fn alignment_background_and_column_selection_follow_visual_columns_with_column_spans() {
    let mut block = table(["wide", "end"]);
    let Kind::Table(model) = &mut block.kind else { unreachable!() };
    model.column_widths = vec![120., 120., 120.];
    model.rows[0].cells[0].column_span = 2;
    let template = model.rows[0].cells[1].clone();
    let cell = |id: &str, text: &str| {
        let mut cell = template.clone();
        cell.id = BlockId(id.into());
        cell.blocks = vec![paragraph(&format!("{id}p"), text)];
        cell
    };
    model.rows.push(Row { id: BlockId("r1".into()), height: None, cells: vec![cell("c0", "0"), cell("c1", "1"), cell("c2", "2")] });

    let mut editor = editor(vec![block], 0, 0);
    let red = Color { red: 1., green: 0., blue: 0., alpha: 1. };
    let alignments = |editor: &Editor| {
        let Kind::Table(table) = &editor.document().blocks[0].kind else { panic!("a table") };
        table.rows.iter().map(|row| row.cells.iter().map(|cell| cell.alignment).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let backgrounds = |editor: &Editor| {
        let Kind::Table(table) = &editor.document().blocks[0].kind else { panic!("a table") };
        table.rows.iter().map(|row| row.cells.iter().map(|cell| cell.background).collect::<Vec<_>>()).collect::<Vec<_>>()
    };

    select_columns(&mut editor, 1, 1);
    editor.execute(Command::SetColumnAlignment(Alignment::Right));
    assert_eq!(
        alignments(&editor),
        vec![
            vec![Alignment::Right, Alignment::Center],
            vec![Alignment::Center, Alignment::Right, Alignment::Center],
        ]
    );
    editor.execute(Command::SetCellBackground(Some(red)));
    assert_eq!(
        backgrounds(&editor),
        vec![vec![Some(red), None], vec![None, Some(red), None]]
    );

    let table_id = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table: table_id, columns: true, first: 2, last: 2 });
    let pos = editor.selection().1;
    editor.execute(Command::Select { anchor: pos, head: pos });
    editor.execute(Command::SetColumnAlignment(Alignment::Left));
    assert_eq!(
        alignments(&editor),
        vec![
            vec![Alignment::Right, Alignment::Left],
            vec![Alignment::Center, Alignment::Right, Alignment::Left],
        ]
    );
}

#[test]
fn a_caret_key_and_select_all_drop_the_selected_column() {
    let mut editor = editor(vec![table(["a", "b"])], 0, 0);
    for command in [Command::Tab { backwards: false }, Command::SelectAll] {
        select_columns(&mut editor, 0, 0);
        editor.execute(command);
        assert_eq!(editor.table_selection(), None);
    }
}

fn copied_table_snapshot(clip: &Clip) -> (Vec<f64>, Vec<Vec<(u32, u32)>>, String) {
    assert_eq!(clip.blocks.len(), 1);
    let Kind::Table(table) = &clip.blocks[0].kind else { panic!("a table") };
    let spans = table
        .rows
        .iter()
        .map(|row| row.cells.iter().map(|cell| (cell.column_span, cell.row_span)).collect())
        .collect();
    (table.column_widths.clone(), spans, shape(&clip.blocks))
}

fn cell_block(id: &str, text: &str, column_span: u32, row_span: u32) -> Cell {
    Cell {
        id: BlockId(id.into()),
        blocks: vec![paragraph(&format!("{id}p"), text)],
        background: None,
        alignment: Alignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        header: false,
        column_span,
        row_span,
    }
}

#[test]
fn copying_selected_columns_and_rows_follows_visual_grid_with_row_spans() {
    let table_id = BlockId("table".into());

    let mut editor_col0 = editor(vec![row_spanning(2)], 0, 0);
    select_columns(&mut editor_col0, 0, 0);
    let col0 = editor_col0.copy(ClipMedia::Withheld).expect("col 0");
    assert_eq!(
        copied_table_snapshot(&col0),
        (vec![120.], vec![vec![(1, 2)], vec![], vec![(1, 1)]], "table('tall'|'left')".into())
    );
    assert_eq!(col0.text, "tall\n\nleft");

    let mut editor_col1 = editor(vec![row_spanning(2)], 0, 0);
    select_columns(&mut editor_col1, 1, 1);
    let col1 = editor_col1.copy(ClipMedia::Withheld).expect("col 1");
    assert_eq!(
        copied_table_snapshot(&col1),
        (vec![120.], vec![vec![(1, 1)], vec![(1, 1)], vec![(1, 1)]], "table('top'|'mid'|'right')".into())
    );
    assert_eq!(col1.text, "top\nmid\nright");

    let mut editor_row0 = editor(vec![row_spanning(2)], 0, 0);
    editor_row0.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 0, last: 0 });
    let row0 = editor_row0.copy(ClipMedia::Withheld).expect("row 0");
    assert_eq!(
        copied_table_snapshot(&row0),
        (vec![120., 120.], vec![vec![(1, 1), (1, 1)]], "table('tall'|'top')".into())
    );
    assert_eq!(row0.text, "tall\ttop");

    let mut editor_row1 = editor(vec![row_spanning(2)], 0, 0);
    editor_row1.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 1, last: 1 });
    let row1 = editor_row1.copy(ClipMedia::Withheld).expect("row 1");
    assert_eq!(
        copied_table_snapshot(&row1),
        (vec![120., 120.], vec![vec![(1, 1), (1, 1)]], "table('tall'|'mid')".into())
    );
    assert_eq!(row1.text, "tall\tmid");

    let mut editor_row2 = editor(vec![row_spanning(2)], 0, 0);
    editor_row2.execute(Command::SelectTable { table: table_id, columns: false, first: 2, last: 2 });
    let row2 = editor_row2.copy(ClipMedia::Withheld).expect("row 2");
    assert_eq!(
        copied_table_snapshot(&row2),
        (vec![120., 120.], vec![vec![(1, 1), (1, 1)]], "table('left'|'right')".into())
    );
    assert_eq!(row2.text, "left\tright");
}

#[test]
fn copying_selected_columns_and_rows_clips_column_spans_and_mixed_spans() {
    let table_id = BlockId("table".into());

    let mut col0_editor = editor(vec![spanning()], 0, 0);
    select_columns(&mut col0_editor, 0, 0);
    let col0 = col0_editor.copy(ClipMedia::Withheld).expect("col 0");
    assert_eq!(
        copied_table_snapshot(&col0),
        (vec![120.], vec![vec![(1, 1)], vec![(1, 1)]], "table('over'|'one')".into())
    );
    assert_eq!(col0.text, "over\none");

    let mut col1_editor = editor(vec![spanning()], 0, 0);
    select_columns(&mut col1_editor, 1, 1);
    let col1 = col1_editor.copy(ClipMedia::Withheld).expect("col 1");
    assert_eq!(
        copied_table_snapshot(&col1),
        (vec![120.], vec![vec![(1, 1)], vec![(1, 1)]], "table('over'|'two')".into())
    );
    assert_eq!(col1.text, "over\ntwo");

    let mut both_editor = editor(vec![spanning()], 0, 0);
    select_columns(&mut both_editor, 0, 1);
    let both = both_editor.copy(ClipMedia::Withheld).expect("cols 0..=1");
    assert_eq!(
        copied_table_snapshot(&both),
        (vec![120., 120.], vec![vec![(2, 1)], vec![(1, 1), (1, 1)]], "table('over'|'one'|'two')".into())
    );
    assert_eq!(both.text, "over\none\ttwo");

    let mixed = block(
        "table",
        Kind::Table(Table {
            column_widths: vec![100., 120., 140.],
            rows: vec![
                Row { id: BlockId("r0".into()), height: None, cells: vec![cell_block("big", "big", 2, 2), cell_block("r0c2", "r0c2", 1, 1)] },
                Row { id: BlockId("r1".into()), height: None, cells: vec![cell_block("r1c2", "r1c2", 1, 1)] },
                Row {
                    id: BlockId("r2".into()),
                    height: None,
                    cells: vec![cell_block("r2c0", "r2c0", 1, 1), cell_block("r2c1", "r2c1", 1, 1), cell_block("r2c2", "r2c2", 1, 1)],
                },
            ],
            compact: false,
            bordered: true,
        }),
    );

    let mut mixed_cols = editor(vec![mixed.clone()], 0, 0);
    select_columns(&mut mixed_cols, 1, 2);
    let cols12 = mixed_cols.copy(ClipMedia::Withheld).expect("cols 1..=2");
    assert_eq!(
        copied_table_snapshot(&cols12),
        (
            vec![120., 140.],
            vec![vec![(1, 2), (1, 1)], vec![(1, 1)], vec![(1, 1), (1, 1)]],
            "table('big'|'r0c2'|'r1c2'|'r2c1'|'r2c2')".into(),
        )
    );
    assert_eq!(cols12.text, "big\tr0c2\nr1c2\nr2c1\tr2c2");

    let mut mixed_col1 = editor(vec![mixed.clone()], 0, 0);
    select_columns(&mut mixed_col1, 1, 1);
    let mcol1 = mixed_col1.copy(ClipMedia::Withheld).expect("col 1");
    assert_eq!(
        copied_table_snapshot(&mcol1),
        (vec![120.], vec![vec![(1, 2)], vec![], vec![(1, 1)]], "table('big'|'r2c1')".into())
    );
    assert_eq!(mcol1.text, "big\n\nr2c1");

    let mut mixed_rows = editor(vec![mixed.clone()], 0, 0);
    mixed_rows.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 1, last: 2 });
    let rows12 = mixed_rows.copy(ClipMedia::Withheld).expect("rows 1..=2");
    assert_eq!(
        copied_table_snapshot(&rows12),
        (
            vec![100., 120., 140.],
            vec![vec![(2, 1), (1, 1)], vec![(1, 1), (1, 1), (1, 1)]],
            "table('big'|'r1c2'|'r2c0'|'r2c1'|'r2c2')".into(),
        )
    );
    assert_eq!(rows12.text, "big\tr1c2\nr2c0\tr2c1\tr2c2");

    let mut mixed_row0 = editor(vec![mixed], 0, 0);
    mixed_row0.execute(Command::SelectTable { table: table_id.clone(), columns: false, first: 0, last: 0 });
    let row0 = mixed_row0.copy(ClipMedia::Withheld).expect("row 0");
    assert_eq!(
        copied_table_snapshot(&row0),
        (vec![100., 120., 140.], vec![vec![(2, 1), (1, 1)]], "table('big'|'r0c2')".into())
    );
    assert_eq!(row0.text, "big\tr0c2");

    let center_span = block(
        "table",
        Kind::Table(Table {
            column_widths: vec![120., 120., 120.],
            rows: vec![
                Row {
                    id: BlockId("r0".into()),
                    height: None,
                    cells: vec![cell_block("a", "a", 1, 1), cell_block("b", "b", 1, 2), cell_block("c", "c", 1, 1)],
                },
                Row {
                    id: BlockId("r1".into()),
                    height: None,
                    cells: vec![cell_block("d", "d", 1, 1), cell_block("e", "e", 1, 1)],
                },
                Row {
                    id: BlockId("r2".into()),
                    height: None,
                    cells: vec![cell_block("f", "f", 1, 1), cell_block("g", "g", 1, 1), cell_block("h", "h", 1, 1)],
                },
            ],
            compact: false,
            bordered: true,
        }),
    );

    let mut center_editor = editor(vec![center_span], 0, 0);
    center_editor.execute(Command::SelectTable { table: table_id, columns: false, first: 1, last: 2 });
    let center_clip = center_editor.copy(ClipMedia::Withheld).expect("rows 1..=2 with center row_span");
    assert_eq!(
        copied_table_snapshot(&center_clip),
        (
            vec![120., 120., 120.],
            vec![vec![(1, 1), (1, 1), (1, 1)], vec![(1, 1), (1, 1), (1, 1)]],
            "table('d'|'b'|'e'|'f'|'g'|'h')".into(),
        )
    );
    assert_eq!(center_clip.text, "d\tb\te\nf\tg\th");
}

/// An app that draws what the answers say: the copy stays equal to the document, and a number reported free
/// is never seen again.
#[test]
fn a_copy_kept_from_the_answers_matches_and_no_freed_number_returns() {
    let mut seed = 7_u64;
    let mut next = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..300 {
        let mut editor = editor(vec![paragraph("p", "one two"), table(["a", "b"]), paragraph("q", "three")], 0, 0);
        let mut copy = std::collections::HashMap::new();
        let mut freed = std::collections::HashSet::new();
        let mut number = 1;
        for step in 0..60 {
            let size = editor.document().size();
            let anchor = next(size + 1);
            let head = if next(3) == 0 { next(size + 1) } else { anchor };
            let command = match next(14) {
                0..=2 => Command::Select { anchor, head },
                3 => Command::InsertText("z".into()),
                4 => Command::InsertNewline,
                5 => Command::DeleteBackward,
                6 => Command::Cut(ClipMedia::Allowed),
                7 => Command::InsertInlineButton(number),
                8 => Command::Restyle(
                    editor.selection_targets().into_iter().map(|target| Target { number, ..target }).collect(),
                ),
                9 => Command::InsertButtonRow(number),
                10 => Command::Mark { text: "m".into(), selected: (1, 0) },
                11 => Command::Redo,
                _ => Command::Undo,
            };
            if matches!(command, Command::InsertInlineButton(_) | Command::Restyle(_) | Command::InsertButtonRow(_)) {
                number += 1;
            }
            editor.execute(command);
            let answer = editor.answer();
            for block in answer.changed {
                copy.insert(block.id.clone(), block);
            }
            let drawn: Vec<Block> = answer.order.iter().map(|id| copy[id].clone()).collect();
            assert_eq!(drawn, editor.document().blocks, "round {round}, step {step}");
            freed.extend(answer.freed);
            let used = numbers(&drawn);
            assert!(used.iter().all(|number| !freed.contains(number)), "round {round}, step {step}");
        }
    }
}

fn numbers(blocks: &[Block]) -> Vec<u32> {
    let mut found = Vec::new();
    for block in blocks {
        match &block.kind {
            Kind::Paragraph(paragraph) => found.extend(paragraph.runs.iter().map(|run| run.number)),
            Kind::Buttons { buttons, .. } => found.extend(buttons),
            Kind::Quote { children, .. } => found.extend(numbers(children)),
            Kind::Table(table) => {
                let cells = table.rows.iter().flat_map(|row| &row.cells);
                cells.for_each(|cell| found.extend(numbers(&cell.blocks)));
            }
            _ => {}
        }
    }
    found
}

#[test]
fn a_number_is_free_once_no_step_of_undo_holds_it() {
    let mut editor = editor(vec![paragraph("p", "ab")], 1, 3);
    editor.answer();
    let restyled = editor.selection_targets().into_iter().map(|target| Target { number: 5, ..target }).collect();
    editor.execute(Command::Restyle(restyled));
    assert_eq!(editor.answer().freed, Vec::<u32>::new(), "undo still holds the old number");
    editor.execute(Command::Undo);
    assert_eq!(editor.answer().freed, Vec::<u32>::new(), "redo holds the new one");
    editor.execute(Command::Select { anchor: 1, head: 1 });
    editor.execute(Command::InsertText("c".into()));
    editor.execute(Command::InsertNewline);
    assert_eq!(editor.answer().freed, vec![5]);
}

#[test]
fn another_document_is_opened_without_the_steps_of_the_old_one() {
    let mut editor = editor(vec![paragraph("p", "a")], 2, 2);
    editor.execute(Command::InsertText("b".into()));
    let document = Document { blocks: vec![paragraph("new7", "x")], direction: Direction::Auto };
    editor.execute(Command::Open(document));
    assert!(!editor.can_undo() && !editor.can_redo());
    editor.execute(Command::Undo);
    let answer = editor.answer();
    assert_eq!((answer.order.len(), answer.changed.len()), (1, 1));
    editor.execute(Command::InsertNewline);
    assert_eq!(editor.document().blocks[1].id, BlockId("new8".into()));
}

fn media_ids(blocks: &[Block], found: &mut std::collections::BTreeSet<String>) {
    for block in blocks {
        match &block.kind {
            Kind::Media(media) => drop(found.insert(media.media_id.clone())),
            Kind::Group(group) => found.extend(group.media_ids.iter().cloned()),
            Kind::Quote { children, .. } | Kind::Details { children, .. } => media_ids(children, found),
            _ => {}
        }
    }
}

/// Any document of a few blocks, pictures with ids of their own among them, also inside quotes.
fn any_blocks(next: &mut dyn FnMut(usize) -> usize, depth: usize, made: &mut usize) -> Vec<Block> {
    let count = 1 + next(if depth == 0 { 5 } else { 2 });
    let mut blocks = Vec::new();
    for _ in 0..count {
        *made += 1;
        let id = format!("b{made}");
        let text = ["", "ab", "cap"][next(3)];
        let kind = match next(8) {
            0 => Kind::Media(Media {
                kind: MediaKind::Image,
                media_id: format!("m{made}"),
                display_width: None,
                height: None,
                caption: run(text),
                spoiler: false,
            }),
            1 => {
                let media_ids = vec![format!("m{made}a"), format!("m{made}b")];
                let spoilers = vec![false; 2];
                Kind::Group(Group { kind: GroupKind::Collage, media_ids, caption: run(text), spoilers })
            }
            2 if depth < 2 => Kind::Quote { children: any_blocks(next, depth + 1, made), collapsed: next(2) == 0 },
            3 if depth < 1 => {
                Kind::Details { title: run(text), children: any_blocks(next, depth + 1, made), expanded: true }
            }
            4 => Kind::Code { language: None, runs: run(text) },
            5 => Kind::PullQuote { runs: run(text), author: run(text) },
            6 => {
                let mut kind = table([text, "c"]).kind;
                let Kind::Table(found) = &mut kind else { panic!("a table") };
                for row in &mut found.rows {
                    row.id = BlockId(format!("{id}r"));
                    for cell in &mut row.cells {
                        cell.id.0 += &id;
                        cell.blocks[0].id.0 += &id;
                    }
                }
                kind
            }
            _ => paragraph(&id, text).kind,
        };
        blocks.push(block(&id, kind));
    }
    blocks
}

#[test]
fn a_cut_loses_no_picture_whatever_is_selected() {
    let mut seed = 7_u64;
    let mut next = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..600 {
        let blocks = any_blocks(&mut next, 0, &mut 0);
        let size = editor(blocks.clone(), 0, 0).document().size();
        for _ in 0..60 {
            let (anchor, head) = (next(size + 1), next(size + 1));
            for media in [ClipMedia::Allowed, ClipMedia::Withheld] {
                let mut editor = editor(blocks.clone(), anchor, head);
                let mut before = Default::default();
                media_ids(&editor.document().blocks, &mut before);
                let clip = editor.copy(media).map(|clip| clip.blocks).unwrap_or_default();
                editor.execute(Command::Cut(media));
                let mut left = Default::default();
                media_ids(&editor.document().blocks, &mut left);
                if media == ClipMedia::Allowed {
                    media_ids(&clip, &mut left);
                }
                assert_eq!(left, before, "round {round}: {media:?} {:?} of {}", (anchor, head), shape(&blocks));
            }
        }
    }
}

#[test]
fn a_cut_that_stops_inside_a_caption_keeps_the_picture() {
    let mut editor = editor(pictured(), 1, 9);
    let clip = editor.copy(ClipMedia::Allowed).expect("a selection");
    editor.execute(Command::Cut(ClipMedia::Allowed));
    assert_eq!(shape(&clip.blocks), "'ab' 'ca'");
    assert_eq!(shape(&editor.document().blocks), "'' media('p') 'cd'");
}

#[test]
fn a_selected_part_of_a_caption_comes_back_when_pasted() {
    // From the middle of the caption into the paragraph below, with and without permission.
    for media in [ClipMedia::Allowed, ClipMedia::Withheld] {
        let mut from = editor(pictured(), 8, 14);
        let clip = from.copy(media).expect("a selection");
        assert_eq!((shape(&clip.blocks), clip.text.as_str()), ("'ap' 'c'".into(), "ap\nc"));
        from.execute(Command::Cut(media));
        let mut there = editor(vec![paragraph("x", "")], 1, 1);
        there.execute(Command::Paste { blocks: clip.blocks, present_media: Vec::new() });
        assert_eq!(shape(&there.document().blocks), "'ap' 'c'");
    }
    // The whole picture without permission: its caption goes as text; with it, only inside the picture.
    let mut all = editor(pictured(), 1, 14);
    assert_eq!(shape(&all.copy(ClipMedia::Withheld).expect("a selection").blocks), "'ab' 'cap' 'c'");
    assert_eq!(shape(&all.copy(ClipMedia::Allowed).expect("a selection").blocks), "'ab' media('cap') 'c'");
}

#[test]
fn paragraph_back_stops_inside_a_multiline_list_item() {
    for separator in ["\n", "\r\n", "\u{2029}", "\r"] {
        let text = format!("one{separator}two");
        let end = 1 + text.encode_utf16().count();
        let mut editor = editor(vec![item("p", &text, 1)], end, end);
        editor.execute(Command::Move { movement: Movement::ParagraphBackward, extending: true });
        assert_eq!(editor.selection(), (end, end - 3), "{separator:?}");
        assert_eq!(move_by(&mut editor, Movement::ParagraphBackward), 1);
    }
}

fn col_spanning_for_ops() -> Block {
    let mut block = table(["wide", "end"]);
    let Kind::Table(model) = &mut block.kind else { unreachable!() };
    model.column_widths = vec![120., 120., 120.];
    model.rows[0].cells[0].column_span = 2;
    let template = model.rows[0].cells[1].clone();
    let cell = |id: &str, text: &str| {
        let mut cell = template.clone();
        cell.id = BlockId(id.into());
        cell.blocks = vec![paragraph(&format!("{id}p"), text)];
        cell
    };
    model.rows.push(Row {
        id: BlockId("r1".into()),
        height: None,
        cells: vec![cell("c0", "0"), cell("c1", "1"), cell("c2", "2")],
    });
    block
}

fn editor_at_cell(block: Block, columns: bool, first: usize) -> Editor {
    let mut editor = editor(vec![block], 0, 0);
    let table_id = editor.document().blocks[0].id.clone();
    editor.execute(Command::SelectTable { table: table_id, columns, first, last: first });
    let pos = editor.selection().1;
    editor.execute(Command::Select { anchor: pos, head: pos });
    editor
}

#[test]
fn insert_and_delete_column_at_caret_follow_visual_columns_with_spans() {
    let mut row_left = editor_at_cell(row_spanning(2), false, 1);
    row_left.execute(Command::InsertColumn { left: true });
    assert_eq!(
        shape(&row_left.document().blocks),
        "table('tall'|''|'top'|''|'mid'|'left'|''|'right')"
    );
    assert_eq!(grid(&row_left), [vec![(1, 2), (1, 1), (1, 1)], vec![(1, 1), (1, 1)], vec![(1, 1), (1, 1), (1, 1)]]);

    let mut row_del = editor_at_cell(row_spanning(2), false, 1);
    row_del.execute(Command::DeleteColumns);
    assert_eq!(shape(&row_del.document().blocks), "table('tall'|'left')");
    assert_eq!(grid(&row_del), [vec![(1, 2)], vec![], vec![(1, 1)]]);

    let mut col_left = editor_at_cell(col_spanning_for_ops(), true, 2);
    col_left.execute(Command::InsertColumn { left: true });
    assert_eq!(shape(&col_left.document().blocks), "table('wide'|''|'end'|'0'|'1'|''|'2')");
    assert_eq!(grid(&col_left), [vec![(2, 1), (1, 1), (1, 1)], vec![(1, 1), (1, 1), (1, 1), (1, 1)]]);

    let mut col_right = editor_at_cell(col_spanning_for_ops(), true, 2);
    col_right.execute(Command::InsertColumn { left: false });
    assert_eq!(shape(&col_right.document().blocks), "table('wide'|'end'|''|'0'|'1'|'2'|'')");
    assert_eq!(grid(&col_right), [vec![(2, 1), (1, 1), (1, 1)], vec![(1, 1), (1, 1), (1, 1), (1, 1)]]);

    let mut col_del = editor_at_cell(col_spanning_for_ops(), true, 2);
    col_del.execute(Command::DeleteColumns);
    assert_eq!(shape(&col_del.document().blocks), "table('wide'|'0'|'1')");
    assert_eq!(grid(&col_del), [vec![(2, 1)], vec![(1, 1), (1, 1)]]);
}

fn row_spanning_4col() -> Block {
    let mut block = table(["tall", "a"]);
    let Kind::Table(model) = &mut block.kind else { unreachable!() };
    model.column_widths = vec![120., 120., 120., 120.];
    model.rows[0].cells[0].row_span = 2;
    let template = model.rows[0].cells[1].clone();
    let cell = |id: &str, text: &str| {
        let mut cell = template.clone();
        cell.id = BlockId(id.into());
        cell.blocks = vec![paragraph(&format!("{id}p"), text)];
        cell
    };
    model.rows[0].cells.extend([cell("b", "b"), cell("c", "c")]);
    model.rows.push(Row {
        id: BlockId("r1".into()),
        height: None,
        cells: vec![cell("x", "x"), cell("y", "y"), cell("z", "z")],
    });
    block
}

#[test]
fn table_row_and_column_edits_place_caret_by_visual_column_with_spans() {
    let mut row_left = editor_at_cell(row_spanning(2), false, 1);
    row_left.execute(Command::InsertColumn { left: true });
    row_left.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&row_left.document().blocks), "table('tall'|''|'top'|'!'|'mid'|'left'|''|'right')");

    let mut col_left = editor_at_cell(col_spanning_for_ops(), true, 2);
    col_left.execute(Command::InsertColumn { left: true });
    col_left.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&col_left.document().blocks), "table('wide'|'!'|'end'|'0'|'1'|''|'2')");

    let mut wide_right = editor_at_cell(col_spanning_for_ops(), true, 0);
    wide_right.execute(Command::InsertColumn { left: false });
    wide_right.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&wide_right.document().blocks), "table('!wide'|'end'|'0'|''|'1'|'2')");

    let mut row_del_empty = editor_at_cell(row_spanning(2), false, 1);
    row_del_empty.execute(Command::DeleteColumns);
    row_del_empty.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&row_del_empty.document().blocks), "table('!tall'|'left')");

    let mut row_del_4 = editor_at_cell(row_spanning_4col(), false, 1);
    row_del_4.execute(Command::DeleteColumns);
    row_del_4.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&row_del_4.document().blocks), "table('tall'|'b'|'c'|'!y'|'z')");

    let mut ins_row = editor_at_cell(col_spanning_for_ops(), true, 2);
    ins_row.execute(Command::InsertRow { above: false });
    ins_row.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&ins_row.document().blocks), "table('wide'|'end'|''|''|'!'|'0'|'1'|'2')");

    let mut del_row = editor_at_cell(row_spanning(2), false, 1);
    del_row.execute(Command::DeleteRows);
    del_row.execute(Command::InsertText("!".into()));
    assert_eq!(shape(&del_row.document().blocks), "table('tall'|'top'|'left'|'!right')");
}
