//! What `PortableEditorTests` of the app's Swift editor asks of a document, asked of this one.

use loom_editor_blocks::*;

const ONE_LINE: [usize; 1] = [0];

fn paragraph(id: &str, text: &str, list: Option<List>) -> Block {
    let runs = vec![Run { text: text.into(), number: 0 }];
    Block { id: BlockId(id.into()), kind: Kind::Paragraph(Paragraph { runs, list, ..Paragraph::default() }) }
}

fn document(text: &str) -> Document {
    Document { blocks: vec![paragraph("p", text, None)], direction: Direction::Auto }
}

fn editor(text: &str) -> Editor {
    Editor::new(Numbers::default(), document(text))
}

fn paragraphs(editor: &Editor) -> Vec<&Paragraph> {
    let blocks = editor.document().blocks.iter();
    blocks
        .filter_map(|block| if let Kind::Paragraph(paragraph) = &block.kind { Some(paragraph) } else { None })
        .collect()
}

fn texts(editor: &Editor) -> Vec<String> {
    paragraphs(editor).iter().map(|paragraph| paragraph.runs.iter().map(|run| run.text.as_str()).collect()).collect()
}

/// The selected part of a document of one paragraph, whose text starts at 1.
fn selected(editor: &Editor) -> String {
    let (anchor, head) = editor.selection();
    let units: Vec<u16> = texts(editor).concat().encode_utf16().collect();
    String::from_utf16(&units[anchor.min(head) - 1..anchor.max(head) - 1]).expect("whole characters")
}

fn line_key(forward: bool, extending: bool) -> Command {
    Command::LineKey { forward, extending, starts: ONE_LINE.into() }
}

fn go(movement: Movement) -> Command {
    Command::Move { movement, extending: false }
}

#[test]
fn home_and_end_go_along_the_line_and_select_it() {
    let mut editor = editor("ABCD");
    editor.execute(go(Movement::DocumentEnd));
    editor.execute(line_key(false, false));
    editor.execute(Command::InsertText("X".into()));
    editor.execute(go(Movement::Left));
    editor.execute(line_key(true, false));
    editor.execute(Command::InsertText("Y".into()));
    assert_eq!(texts(&editor), ["XABCDY"]);
    assert_eq!(editor.selection(), (7, 7));

    editor.execute(Command::Open(document("ABCD")));
    editor.execute(go(Movement::DocumentEnd));
    editor.execute(line_key(false, true));
    assert_eq!(selected(&editor), "ABCD");
    editor.execute(Command::InsertText("X".into()));
    editor.execute(go(Movement::DocumentStart));
    editor.execute(line_key(true, true));
    assert_eq!(selected(&editor), "X");
    editor.execute(Command::InsertText("Y".into()));
    assert_eq!(texts(&editor), ["Y"]);
}

#[test]
fn keys_move_delete_and_split_a_list_item() {
    let list = Some(List { marker: Marker::Bullet, level: 0, checked: None });
    let blocks = vec![paragraph("p", "ab", list)];
    let mut editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    editor.execute(Command::Select { anchor: 2, head: 2 });
    editor.execute(go(Movement::Right));
    assert_eq!(editor.selection(), (3, 3));
    editor.execute(Command::DeleteBackward);
    editor.execute(Command::Return { leaving_block: false });
    assert_eq!(texts(&editor), ["a", ""]);
    let markers: Vec<_> = paragraphs(&editor).iter().map(|item| item.list.map(|list| list.marker)).collect();
    assert_eq!(markers, [Some(Marker::Bullet), Some(Marker::Bullet)]);
}

#[test]
fn a_shorter_document_pulls_the_selection_back() {
    for id in ["p", "q"] {
        let mut editor = editor("A long line of text");
        editor.execute(Command::Select { anchor: 3, head: 16 });
        assert_eq!(editor.selection(), (3, 16));
        editor.execute(Command::Open(Document { blocks: vec![paragraph(id, "ab", None)], direction: Direction::Auto }));
        assert_eq!(editor.document().size(), 4);
        assert_eq!(editor.selection(), (3, 4));
    }
}

#[test]
fn a_replaced_picture_keeps_its_block_and_undo_brings_the_old_one_back() {
    let pictures = |editor: &Editor| -> Vec<(BlockId, String)> {
        let blocks = editor.document().blocks.iter();
        blocks
            .filter_map(|block| match &block.kind {
                Kind::Media(media) => Some((block.id.clone(), media.media_id.clone())),
                _ => None,
            })
            .collect()
    };
    let mut editor = editor("Text");
    editor.execute(Command::InsertMedia { kind: MediaKind::Image, media_id: "old".into() });
    let [(block, _)] = &pictures(&editor)[..] else { panic!("one picture") };
    let replace = Command::ReplaceMedia { block: block.clone(), tile: None, media_id: "new".into() };
    editor.execute(replace);
    assert_eq!(pictures(&editor), [(block.clone(), "new".into())]);
    editor.execute(Command::Undo);
    assert_eq!(pictures(&editor), [(block.clone(), "old".into())]);
}

/// What bold, italic and code look like the app knows: here each is the next number.
#[test]
fn three_formats_reach_the_selected_run_and_three_undos_take_them_back() {
    let runs = |editor: &Editor| -> Vec<(String, u32)> {
        paragraphs(editor)[0].runs.iter().map(|run| (run.text.clone(), run.number)).collect()
    };
    let mut editor = editor("Bold words");
    editor.execute(Command::Select { anchor: 1, head: 5 });
    for number in 1..=3 {
        let targets = editor.selection_targets();
        assert_eq!(targets.iter().map(|target| target.number).collect::<Vec<_>>(), [number - 1]);
        editor.execute(Command::Restyle(targets.into_iter().map(|target| Target { number, ..target }).collect()));
        assert_eq!(runs(&editor), [("Bold".into(), number), (" words".into(), 0)]);
    }
    for _ in 0..3 {
        editor.execute(Command::Undo);
    }
    assert_eq!(runs(&editor), [("Bold words".into(), 0)]);
}

#[test]
fn deleting_an_accent_keeps_the_letter_and_undo_brings_it_back() {
    let mut editor = editor("caf\u{e9} e\u{301}t");
    editor.execute(Command::Select { anchor: 7, head: 8 });
    editor.execute(Command::InsertText(String::new()));
    assert_eq!(texts(&editor), ["caf\u{e9} et"]);
    editor.execute(Command::Undo);
    assert_eq!(texts(&editor), ["caf\u{e9} e\u{301}t"]);
}
