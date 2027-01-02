use super::*;

fn row(index: usize, cells: &[(&str, &str)]) -> Row {
    let cells = cells.iter().map(|(id, text)| cell_block(id, text, 1, 1)).collect();
    Row { id: BlockId(format!("r{index}")), height: None, cells }
}

fn grid_block(id: &str, width: f64, rows: Vec<Row>) -> Block {
    let column_widths = vec![width; rows[0].cells.len()];
    block(id, Kind::Table(Table { column_widths, rows, compact: false, bordered: true }))
}

fn sample(two_rows: bool) -> Block {
    let mut rows = vec![row(0, &[("a", "Alpha"), ("b", "Beta")])];
    if two_rows {
        rows.push(row(1, &[("c", "Gamma"), ("d", "Delta")]));
    }
    grid_block("t", 120., rows)
}

fn surrounded(table: Block) -> Editor {
    editor(vec![paragraph("top", "Top"), table, paragraph("bot", "Bot")], 0, 0)
}

fn at(view: &Editor, id: &str, offset: usize) -> usize {
    view.document().position(&BlockId(id.into()), Field::Text, offset).unwrap()
}

fn select(view: &mut Editor, id: &str, offset: usize) {
    let head = at(view, id, offset);
    view.execute(Command::Select { anchor: head, head });
}

#[test]
fn cell_typing_undo_grapheme_deletion_split_and_merge() {
    let mut view = editor(vec![sample(false)], 4, 4);
    select(&mut view, "ap", 5);
    view.execute(Command::InsertText("!".into()));
    assert_state(&view, "table('Alpha!'|'Beta')", 10);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, [sample(false)]);
    select(&mut view, "ap", 0);
    view.execute(Command::InsertText("🤝🏽".into()));
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Alpha'|'Beta')", 4);

    select(&mut view, "ap", 2);
    view.execute(Command::InsertNewline);
    assert_state(&view, "table('Al' 'pha'|'Beta')", 8);
    assert_eq!(view.document().size(), 23);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Alpha'|'Beta')", 6);

    select(&mut view, "ap", 2);
    view.execute(Command::InsertNewline);
    let regions = view.document().regions();
    assert_eq!(regions[0].id.0, "ap");
    view.execute(Command::Select { anchor: regions[0].start + 1, head: regions[1].start + 1 });
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Aha'|'Beta')", 5);

    let mut view = editor(vec![sample(false)], 5, 8);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Aa'|'Beta')", 5);
}

#[test]
fn cell_deletions_across_blocks_empty_cells_and_rows() {
    for reversed in [false, true] {
        let mut view = surrounded(sample(false));
        let start = at(&view, "bp", 2);
        let end = at(&view, "bot", 1);
        let (anchor, head) = if reversed { (end, start) } else { (start, end) };
        view.execute(Command::Select { anchor, head });
        view.execute(Command::DeleteBackward);
        assert_state(&view, "'Top' table('Alpha'|'Be') 'ot'", start);
    }

    for (second, offset, typed, expected) in
        [("", 0, "X", "table('X'|'')"), ("", 0, "", "table(''|'')"), ("Beta", 2, "X", "table('X'|'ta')")]
    {
        let grid = grid_block("t", 120., vec![row(0, &[("a", ""), ("b", second)])]);
        let mut view = editor(vec![grid], 4, 8 + offset);
        view.execute(if typed.is_empty() { Command::DeleteBackward } else { Command::InsertText(typed.into()) });
        assert_state(&view, expected, 4 + typed.len());
    }
    let mut view = editor(vec![sample(true)], 0, 0);
    view.execute(Command::Select { anchor: at(&view, "ap", 2), head: at(&view, "dp", 2) });
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Al'|''|''|'lta')", 6);
    assert_eq!(view.document().size(), 27);
}

#[test]
fn cell_backspace_steps_to_the_previous_cell_text_or_caption() {
    let mut view = editor(vec![sample(false)], 4, 4);
    view.execute(Command::DeleteBackward);
    assert_eq!(view.selection(), (4, 4));
    select(&mut view, "bp", 0);
    view.execute(Command::DeleteBackward);
    assert_state(&view, "table('Alpha'|'Beta')", 9);
    assert_eq!(view.document().size(), 21);

    let mut view = surrounded(sample(true));
    let size = view.document().size();
    for (from, to, offset) in [("cp", "bp", 4), ("ap", "top", 3), ("bot", "dp", 5)] {
        select(&mut view, from, 0);
        view.execute(Command::DeleteBackward);
        assert_eq!(view.document().size(), size);
        assert_eq!(view.selection().1, at(&view, to, offset));
        assert!(view.document().locate(view.selection().1).is_some());
    }
    view.execute(Command::InsertText("X".into()));
    assert_eq!(shape(&view.document().blocks), "'Top' table('Alpha'|'Beta'|'Gamma'|'DeltaX') 'Bot'");

    let mut view = editor(vec![media("img", MediaKind::Image, "x", "Cap"), sample(false)], 0, 0);
    select(&mut view, "ap", 0);
    view.execute(Command::DeleteBackward);
    assert_eq!(view.selection().1, at(&view, "img", 3));
}

#[test]
fn cell_tab_stops_at_the_last_cell_or_exits_to_the_next_block() {
    let mut view = editor(vec![sample(false)], 0, 0);
    for (from, backwards, expected) in [("ap", false, 13), ("bp", true, 4), ("bp", false, 14)] {
        select(&mut view, from, 1);
        view.execute(Command::Tab { backwards });
        assert_eq!(view.selection().1, expected);
    }
    let next_table = grid_block("t2", 140., vec![row(1, &[("c", "Gamma"), ("d", "Delta")])]);
    for (next, expected) in
        [(paragraph("after", "After"), 22), (media("img", MediaKind::Image, "x", ""), 22), (next_table, 25)]
    {
        let mut first = sample(false);
        if matches!(next.kind, Kind::Table(_)) {
            first.id = BlockId("t1".into());
        }
        let mut view = editor(vec![first, next], 14, 14);
        view.execute(Command::Tab { backwards: false });
        assert_eq!(view.selection().1, expected);
        let Kind::Table(grid) = &view.document().blocks[0].kind else { panic!() };
        assert_eq!(grid.rows.len(), 1);
    }
}

#[test]
fn cell_boundary_deletions_and_typing_at_document_edges() {
    for (anchor, head, expected) in [(2, 11, "'T' table('pha'|'Beta') 'Bot'"), (0, 31, "''"), (2, 28, "'Tot'")] {
        let mut view = surrounded(sample(false));
        view.execute(Command::Select { anchor, head });
        view.execute(Command::DeleteBackward);
        assert_eq!(shape(&view.document().blocks), expected);
    }
    let mut first = editor(vec![sample(false), paragraph("bot", "Bot")], 0, 0);
    first.execute(Command::InsertText("X".into()));
    assert_eq!(shape(&first.document().blocks), "table('XAlpha'|'Beta') 'Bot'");
    let mut last = editor(vec![paragraph("top", "Top"), sample(false)], 26, 26);
    last.execute(Command::InsertText("Y".into()));
    assert_eq!(shape(&last.document().blocks), "'Top' table('Alpha'|'YBeta')");
}

fn roster() -> Editor {
    let mut header = row(0, &[("a", "Name"), ("b", "Role")]);
    for cell in &mut header.cells {
        cell.header = true;
    }
    surrounded(grid_block("t", 120., vec![header, row(1, &[("c", "Ada"), ("d", "Eng")])]))
}

fn only_table(view: &Editor) -> &Table {
    let mut grids = view.document().blocks.iter().filter_map(|block| match &block.kind {
        Kind::Table(grid) => Some(grid),
        _ => None,
    });
    let grid = grids.next().unwrap();
    assert!(grids.next().is_none());
    grid
}

#[test]
fn row_and_column_commands_keep_header_caret_and_spans() {
    let mut view = roster();
    select(&mut view, "cp", 0);
    view.execute(Command::InsertRow { above: false });
    let grid = only_table(&view);
    assert_eq!(grid.rows.len(), 3);
    assert!(grid.rows[2].cells.iter().all(|cell| !cell.header));
    assert_eq!(view.selection().1, view.document().regions()[5].start);
    assert_eq!(view.document().size(), 56);
    view.execute(Command::Undo);
    assert_eq!(view.document(), roster().document());
    select(&mut view, "ap", 0);
    view.execute(Command::InsertRow { above: true });
    let grid = only_table(&view);
    assert_eq!(grid.rows.len(), 3);
    assert!(grid.rows[0].cells.iter().all(|cell| cell.header));
    assert!(grid.rows[1].cells.iter().all(|cell| !cell.header));

    for (id, size) in [("cp", 30), ("ap", 28)] {
        let mut view = roster();
        select(&mut view, id, 0);
        view.execute(Command::DeleteRows);
        let grid = only_table(&view);
        assert_eq!(grid.rows.len(), 1);
        assert!(grid.rows[0].cells.iter().all(|cell| cell.header));
        assert_eq!(view.document().size(), size);
    }
    for (id, left) in [("cp", false), ("dp", true)] {
        let mut view = roster();
        select(&mut view, id, 0);
        view.execute(Command::InsertColumn { left });
        assert_eq!(only_table(&view).column_widths.len(), 3);
        assert_eq!(view.selection().1, view.document().regions()[5].start);
        assert_eq!(view.document().size(), 54);
    }
    let mut view = roster();
    for id in ["cp", "dp"] {
        select(&mut view, id, 0);
        view.execute(Command::DeleteColumns);
        assert_eq!(only_table(&view).column_widths.len(), 1);
        assert_eq!(view.document().size(), 31);
    }
}

#[test]
fn inserting_a_table_splits_or_replaces_text_and_rejects_a_cell_or_media_gap() {
    let insert = Command::InsertTable { rows: 2, columns: 2 };
    let mut view = editor(vec![paragraph("p", "Hello")], 6, 6);
    view.execute(insert.clone());
    let grid = only_table(&view);
    assert_eq!((grid.rows.len(), grid.column_widths.len()), (2, 2));
    assert!(grid.compact && grid.bordered);
    assert!(grid.rows[0].cells.iter().all(|cell| cell.header));
    let caret = view.document().locate(view.selection().1).unwrap().0;
    assert_eq!(caret.id, &grid.rows[0].cells[0].blocks[0].id);
    assert_eq!(view.document().size(), 29);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, [paragraph("p", "Hello")]);

    for (anchor, head, expected) in [
        (1, 1, "table(''|''|''|'') 'Hello'"),
        (3, 3, "'He' table(''|''|''|'') 'llo'"),
        (3, 6, "'He' table(''|''|''|'')"),
    ] {
        let mut view = editor(vec![paragraph("p", "Hello")], anchor, head);
        view.execute(insert.clone());
        assert_eq!(shape(&view.document().blocks), expected);
    }
    let mut view = roster();
    select(&mut view, "ap", 0);
    view.execute(insert.clone());
    assert_eq!(view.document(), roster().document());
    assert!(!view.can_undo());
    let mut view = editor(vec![paragraph("p", "Hi"), media("img", MediaKind::Image, "x", "")], 5, 5);
    let before = view.document().clone();
    view.execute(insert);
    assert_eq!(view.document(), &before);
}

fn clipboard_grid(rows: &[&[&[&str]]]) -> Block {
    let rows = rows
        .iter()
        .enumerate()
        .map(|(r, cells)| {
            let cells = cells
                .iter()
                .enumerate()
                .map(|(c, paragraphs)| {
                    let id = format!("r{r}c{c}");
                    let mut cell = cell_block(&id, "", 1, 1);
                    cell.blocks =
                        paragraphs.iter().enumerate().map(|(p, text)| paragraph(&format!("{id}p{p}"), text)).collect();
                    cell
                })
                .collect();
            Row { id: BlockId(format!("r{r}")), height: None, cells }
        })
        .collect();
    grid_block("table", 120., rows)
}

fn digits() -> Block {
    clipboard_grid(&[&[&["111"], &["333"]], &[&["222"], &["444"]]])
}

#[test]
fn table_copy_respects_partial_cells_boundaries_and_utf16() {
    let mut view = editor(vec![digits()], 0, 0);
    for (anchor, head, expected) in [
        (4, 30, "111\t333\n222\t444"),
        (30, 4, "111\t333\n222\t444"),
        (5, 29, "11\t333\n222\t44"),
        (5, 13, "11\t33"),
        (12, 22, "33\n22"),
        (4, 11, "111"),
        (7, 14, "333"),
    ] {
        view.execute(Command::Select { anchor, head });
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(clip.text, expected);
        assert_eq!(view.document().blocks, [digits()]);
        assert_eq!(clip.blocks, [digits()]);
    }
    select(&mut view, "r0c0p0", 0);
    assert!(view.copy(ClipMedia::Withheld).is_none());
    let mut view = editor(vec![clipboard_grid(&[&[&["A𝄞B\r\nC\tD"], &["other"]]])], 5, 12);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "𝄞B\r\nC\t");
}

#[test]
fn table_copy_keeps_empty_cells_paragraphs_and_structural_separators() {
    let copy = |view: &mut Editor| view.copy(ClipMedia::Withheld).unwrap().text;
    let range = |columns, first, last| Command::SelectTable { table: BlockId("table".into()), columns, first, last };
    let grid = clipboard_grid(&[&[&[""], &["A"], &[]], &[&[], &[""], &[]], &[&["B"], &[], &[""]]]);
    let mut view = editor(vec![grid], 0, 0);
    view.execute(Command::SelectAll);
    assert_eq!(copy(&mut view), "\tA\t\n\t\t\nB\t\t");
    let mut view = editor(vec![clipboard_grid(&[&[&[""], &["A"], &[""]]])], 4, 13);
    assert_eq!(copy(&mut view), "\tA\t");

    let mut empty = editor(vec![clipboard_grid(&[&[&[""], &[""]], &[&[""], &[""]]])], 0, 0);
    empty.execute(Command::SelectAll);
    assert_eq!(copy(&mut empty), "\t\n\t");
    select(&mut empty, "r0c0p0", 0);
    empty.execute(range(false, 0, 1));
    assert_eq!(copy(&mut empty), "\t\n\t");

    let multi = clipboard_grid(&[&[&["first", "", "last"], &[""]], &[&["next"], &["right"]]]);
    let mut view = editor(vec![multi], 4, 4);
    view.execute(range(false, 0, 0));
    assert_eq!(copy(&mut view), "first\n\nlast\t");
    view.execute(range(true, 0, 0));
    assert_eq!(copy(&mut view), "first\n\nlast\nnext");
    view.execute(Command::Select { anchor: 6, head: at(&view, "r0c0p2", 2) });
    assert_eq!(copy(&mut view), "rst\n\nla");

    let mut view = editor(vec![digits()], 4, 4);
    for (selection, expected) in [
        (range(false, 1, 1), "222\t444"),
        (range(true, 1, 1), "333\n444"),
        (range(false, 0, 1), "111\t333\n222\t444"),
        (range(true, 0, 1), "111\t333\n222\t444"),
    ] {
        view.execute(selection);
        assert_eq!(copy(&mut view), expected);
    }
}

#[test]
fn table_copy_preserves_nesting_formatted_cells_and_authors() {
    let outer = |children| block("outer", Kind::Quote { children, collapsed: false });
    let around = |body| vec![paragraph("before", "before"), body, paragraph("after", "after")];
    let mut view = editor(around(outer(vec![digits()])), 14, 38);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "11\t333\n222\t44");
    let Kind::Quote { children, .. } = &clip.blocks[0].kind else { panic!() };
    let Kind::Table(grid) = &children[0].kind else { panic!() };
    assert_eq!((grid.rows.len(), grid.column_widths.len()), (2, 2));
    let mut view = editor(around(digits()), 0, 0);
    view.execute(Command::SelectAll);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "before\n111\t333\n222\t444\nafter");

    let runs = vec![Run { text: "a".into(), number: 0 }, Run { text: "BC".into(), number: 2 }];
    let mut cell = cell_block("c", "", 1, 1);
    cell.blocks = vec![block("p", Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }))];
    let grid = grid_block("t", 120., vec![Row { id: BlockId("r".into()), cells: vec![cell], height: None }]);
    let mut view = editor(vec![grid.clone()], 5, 6);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "B");
    assert_eq!(clip.blocks, [grid]);

    let quote = block("q", Kind::PullQuote { runs: run("Quote"), author: run("Ada") });
    let other = block("after", Kind::PullQuote { runs: run("Other"), author: run("Grace") });
    let mut view = editor(vec![outer(vec![quote.clone(), digits()]), other], 0, 0);
    view.execute(Command::SelectAll);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "Quote\nAda\n111\t333\n222\t444\nOther\nGrace");

    let mut view = editor(vec![digits(), quote], 0, 0);
    let author = view.document().position(&BlockId("q".into()), Field::Author, 2).unwrap();
    for (anchor, head) in [(21, author), (author, 21)] {
        view.execute(Command::Select { anchor, head });
        assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "22\t444\nQuote\nAd");
    }
}

#[test]
fn table_paste_leaves_the_caret_at_the_tail_or_table_boundary() {
    for (heading, caret, expected) in [
        (false, 1, "table(''|''|''|'') 'ab'"),
        (false, 3, "'ab' table(''|''|''|'') ''"),
        (true, 1, "'Title' table(''|''|''|'') 'ab'"),
        (true, 3, "'abTitle' table(''|''|''|'')"),
    ] {
        let mut view = editor(vec![paragraph("p", "ab")], caret, caret);
        let mut blocks = Vec::new();
        if heading {
            let title = Paragraph { style: Style::Heading1, runs: run("Title"), ..Paragraph::default() };
            blocks.push(block("h", Kind::Paragraph(title)));
        }
        let mut first = row(0, &[("a", ""), ("b", "")]);
        for cell in &mut first.cells {
            cell.header = true;
        }
        blocks.push(grid_block("t", 100., vec![first, row(1, &[("c", ""), ("d", "")])]));
        view.execute(Command::Paste { blocks, present_media: vec![] });
        let (last, _) = view.document().node_starts().last().unwrap();
        assert_state(&view, expected, last);
    }
}

#[test]
fn table_fragments_preserve_flags_when_cut_to_size_or_pasted() {
    let mut block = roster().document().blocks[1].clone();
    let Kind::Table(grid) = &mut block.kind else { panic!() };
    grid.rows.push(row(2, &[("e", "Lin"), ("f", "Ops")]));
    grid.compact = true;
    grid.bordered = false;
    let mut view = surrounded(block);
    select(&mut view, "cp", 0);
    view.execute(Command::DeleteRows);
    let grid = only_table(&view);
    assert_eq!((grid.rows.len(), grid.compact, grid.bordered), (2, true, false));
    for (columns, index, rows, width) in [(false, 1, 1, 2), (true, 0, 2, 1)] {
        view.execute(Command::SelectTable { table: BlockId("t".into()), columns, first: index, last: index });
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        let [Block { kind: Kind::Table(part), .. }] = &clip.blocks[..] else { panic!() };
        assert_eq!(
            (part.rows.len(), part.column_widths.len(), part.compact, part.bordered),
            (rows, width, true, false)
        );
    }
    let paste = |block| Command::Paste { blocks: vec![block], present_media: vec![] };
    select(&mut view, "ep", 0);
    view.execute(paste(grid_block("f", 120., vec![row(0, &[("fa", "P"), ("fb", "Q")])])));
    let grid = only_table(&view);
    assert_eq!((grid.rows.len(), grid.compact, grid.bordered), (3, true, false));

    let mut view = roster();
    let mut header = row(0, &[("ca", "H")]);
    header.cells[0].header = true;
    select(&mut view, "ap", 0);
    view.execute(paste(grid_block("f", 120., vec![header, row(1, &[("cb", "B")])])));
    assert_eq!(only_table(&view).column_widths.len(), 3);

    let mut view = roster();
    let mut fragment = grid_block("f", 120., vec![row(0, &[("fc", "X")])]);
    let Kind::Table(grid) = &mut fragment.kind else { panic!() };
    grid.rows[0].cells[0].header = true;
    grid.compact = true;
    grid.bordered = false;
    select(&mut view, "top", 3);
    view.execute(paste(fragment));
    let tables: Vec<_> = view.document().blocks.iter().filter(|b| matches!(b.kind, Kind::Table(_))).collect();
    assert_eq!(tables.len(), 2);
    let pasted = tables.iter().find(|b| b.id.0 != "t").unwrap();
    let Kind::Table(grid) = &pasted.kind else { panic!() };
    assert!(grid.compact && !grid.bordered);
}

#[test]
fn table_disappears_when_backspace_removes_all_rows_or_columns() {
    for (drop_column, columns, last) in [(false, true, 1), (false, false, 1), (true, true, 0)] {
        let mut view = roster();
        if drop_column {
            select(&mut view, "cp", 0);
            view.execute(Command::DeleteColumns);
        }
        select(&mut view, if drop_column { "bp" } else { "ap" }, 0);
        view.execute(Command::SelectTable { table: BlockId("t".into()), columns, first: 0, last });
        view.execute(Command::DeleteBackward);
        assert_eq!(shape(&view.document().blocks), "'Top' 'Bot'");
    }
}
