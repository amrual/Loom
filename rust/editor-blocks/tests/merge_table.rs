use loom_editor_blocks::*;

fn cell(id: &str, text: &str, column_span: u32, row_span: u32) -> Cell {
    let paragraph = Block {
        id: BlockId(format!("{id}p")),
        kind: Kind::Paragraph(Paragraph {
            runs: vec![Run { text: text.into(), number: 0 }],
            ..Paragraph::default()
        }),
    };
    Cell {
        id: BlockId(id.into()),
        blocks: vec![paragraph],
        background: None,
        alignment: Alignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        header: false,
        column_span,
        row_span,
    }
}

fn row(id: &str, cells: Vec<Cell>) -> Row {
    Row { id: BlockId(id.into()), height: None, cells }
}

fn table_block(id: &str, column_widths: Vec<f64>, rows: Vec<Row>) -> Block {
    Block {
        id: BlockId(id.into()),
        kind: Kind::Table(Table { column_widths, rows, compact: false, bordered: true }),
    }
}

fn row_texts(table: &Table) -> Vec<Vec<String>> {
    table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    cell.blocks
                        .iter()
                        .filter_map(|block| match &block.kind {
                            Kind::Paragraph(paragraph) => {
                                Some(paragraph.runs.iter().map(|run| run.text.as_str()).collect::<String>())
                            }
                            _ => None,
                        })
                        .collect::<String>()
                })
                .collect()
        })
        .collect()
}

fn table_of(editor: &Editor) -> &Table {
    match &editor.document().blocks[0].kind {
        Kind::Table(table) => table,
        _ => panic!("expected table"),
    }
}

fn caret_in(blocks: &[Block], row_index: usize, cell_index: usize) -> usize {
    let doc = Document { blocks: blocks.to_vec(), direction: Direction::Auto };
    let Kind::Table(table) = &doc.blocks[0].kind else { panic!("expected table") };
    let paragraph = &table.rows[row_index].cells[cell_index].blocks[0].id;
    doc.position(paragraph, Field::Text, 0).expect("cell start")
}

fn make_editor(blocks: Vec<Block>, row_index: usize, cell_index: usize) -> Editor {
    let caret = caret_in(&blocks, row_index, cell_index);
    let mut editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    editor.execute(Command::Select { anchor: caret, head: caret });
    editor
}

#[test]
fn pasting_a_column_after_a_cell_following_a_column_span_uses_visual_columns() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![
            row("r0", vec![cell("a", "a", 2, 1), cell("b", "b", 1, 1)]),
            row("r1", vec![cell("c", "c", 1, 1), cell("d", "d", 1, 1), cell("e", "e", 1, 1)]),
        ],
    );
    let pasted = table_block(
        "p",
        vec![50.],
        vec![
            row("pr0", vec![cell("x", "x", 1, 1)]),
            row("pr1", vec![cell("y", "y", 1, 1)]),
        ],
    );
    let mut editor = make_editor(vec![target], 0, 1);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.column_widths, vec![100., 110., 120., 50.]);
    assert_eq!(row_texts(table), vec![vec!["a", "b", "x"], vec!["c", "d", "e", "y"]]);
    assert_eq!(editor.selection().0, caret_in(&editor.document().blocks, 0, 2));
}

#[test]
fn pasting_a_column_from_a_row_shortened_by_a_row_span_aligns_both_rows() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![
            row("r0", vec![cell("a", "a", 1, 2), cell("b", "b", 1, 1), cell("c", "c", 1, 1)]),
            row("r1", vec![cell("d", "d", 1, 1), cell("e", "e", 1, 1)]),
        ],
    );
    let pasted = table_block(
        "p",
        vec![50.],
        vec![
            row("pr0", vec![cell("x", "x", 1, 1)]),
            row("pr1", vec![cell("y", "y", 1, 1)]),
        ],
    );
    let mut editor = make_editor(vec![target], 1, 0);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.column_widths, vec![100., 110., 50., 120.]);
    assert_eq!(row_texts(table), vec![vec!["a", "b", "x", "c"], vec!["d", "y", "e"]]);
    assert_eq!(editor.selection().0, caret_in(&editor.document().blocks, 1, 1));
}

#[test]
fn pasting_a_column_from_a_column_spanning_cell_inserts_after_the_span() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![
            row("r0", vec![cell("a", "a", 2, 1), cell("b", "b", 1, 1)]),
            row("r1", vec![cell("c", "c", 1, 1), cell("d", "d", 1, 1), cell("e", "e", 1, 1)]),
        ],
    );
    let pasted = table_block(
        "p",
        vec![50.],
        vec![
            row("pr0", vec![cell("x", "x", 1, 1)]),
            row("pr1", vec![cell("y", "y", 1, 1)]),
        ],
    );
    let mut editor = make_editor(vec![target], 0, 0);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.column_widths, vec![100., 110., 50., 120.]);
    assert_eq!(row_texts(table), vec![vec!["a", "x", "b"], vec!["c", "d", "y", "e"]]);
    assert_eq!(editor.selection().0, caret_in(&editor.document().blocks, 0, 1));
}

#[test]
fn pasting_a_column_from_a_row_spanning_cell_shifts_the_shortened_row() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![
            row("r0", vec![cell("a", "a", 1, 2), cell("b", "b", 1, 1), cell("c", "c", 1, 1)]),
            row("r1", vec![cell("d", "d", 1, 1), cell("e", "e", 1, 1)]),
        ],
    );
    let pasted = table_block(
        "p",
        vec![50.],
        vec![
            row("pr0", vec![cell("x", "x", 1, 1)]),
            row("pr1", vec![cell("y", "y", 1, 1)]),
        ],
    );
    let mut editor = make_editor(vec![target], 0, 0);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.column_widths, vec![100., 50., 110., 120.]);
    assert_eq!(row_texts(table), vec![vec!["a", "x", "b", "c"], vec!["y", "d", "e"]]);
    assert_eq!(editor.selection().0, caret_in(&editor.document().blocks, 0, 1));
}

#[test]
fn pasting_a_column_across_another_rows_column_span_does_not_corrupt_the_grid() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![
            row("r0", vec![cell("a", "a", 2, 1), cell("b", "b", 1, 1)]),
            row("r1", vec![cell("c", "c", 1, 1), cell("d", "d", 1, 1), cell("e", "e", 1, 1)]),
        ],
    );
    let pasted = table_block(
        "p",
        vec![50.],
        vec![
            row("pr0", vec![cell("x", "x", 1, 1)]),
            row("pr1", vec![cell("y", "y", 1, 1)]),
        ],
    );
    let mut editor = make_editor(vec![target], 1, 0);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.column_widths, vec![100., 110., 120.]);
    assert_eq!(table.rows[0].cells.len(), 2);
    assert_eq!(table.rows[1].cells.len(), 3);
}

#[test]
fn pasting_a_row_across_a_row_span_does_not_corrupt_the_grid() {
    let target = table_block(
        "t",
        vec![100., 110.],
        vec![
            row("r0", vec![cell("a", "a", 1, 2), cell("b", "b", 1, 1)]),
            row("r1", vec![cell("c", "c", 1, 1)]),
        ],
    );
    let pasted = table_block("p", vec![100., 110.], vec![row("pr0", vec![cell("x", "x", 1, 1), cell("y", "y", 1, 1)])]);
    let mut editor = make_editor(vec![target], 0, 1);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0].cells.len(), 2);
    assert_eq!(table.rows[1].cells.len(), 1);
}

#[test]
fn pasting_a_row_after_a_cell_following_a_column_span_places_caret_in_same_visual_column() {
    let target = table_block(
        "t",
        vec![100., 110., 120.],
        vec![row("r0", vec![cell("a", "a", 2, 1), cell("b", "b", 1, 1)])],
    );
    let pasted = table_block(
        "p",
        vec![100., 110., 120.],
        vec![row("pr0", vec![cell("x", "x", 1, 1), cell("y", "y", 1, 1), cell("z", "z", 1, 1)])],
    );
    let mut editor = make_editor(vec![target], 0, 1);
    editor.execute(Command::Paste { blocks: vec![pasted], present_media: Vec::new() });
    let table = table_of(&editor);
    assert_eq!(row_texts(table), vec![vec!["a", "b"], vec!["x", "y", "z"]]);
    assert_eq!(editor.selection().0, caret_in(&editor.document().blocks, 1, 2));
}
