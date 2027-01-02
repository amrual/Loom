use super::*;

fn insert(asset: &str) -> Command {
    Command::InsertMedia { kind: MediaKind::Image, media_id: asset.into() }
}

fn above_image(below: &str) -> Editor {
    let mut view = editor(vec![paragraph("p0", "Above"), paragraph("p1", below)], 6, 6);
    view.execute(insert("k"));
    view
}

#[test]
fn inserting_an_image_at_the_end_or_inside_a_paragraph() {
    let mut end = editor(vec![paragraph("p0", "Alpha")], 6, 6);
    end.execute(insert("k1"));
    assert_state(&end, "'Alpha' media('')", 10);
    end.execute(Command::Undo);
    assert_eq!(end.document().blocks, [paragraph("p0", "Alpha")]);

    let mut middle = editor(vec![paragraph("p0", "Alpha")], 3, 3);
    middle.execute(insert("k2"));
    assert_state(&middle, "'Al' media('') 'pha'", 7);
}

#[test]
fn typing_and_enter_at_the_gap_before_an_image() {
    let mut view = above_image("Below");
    let original = view.document().blocks.clone();
    view.execute(Command::Select { anchor: 8, head: 8 });
    view.execute(Command::InsertText("Hi".into()));
    assert_state(&view, "'Above' 'Hi' media('') 'Below'", 10);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, original);
    view.execute(Command::Select { anchor: 8, head: 8 });
    view.execute(Command::InsertNewline);
    assert_state(&view, "'Above' '' media('') 'Below'", 8);

    let mut first = editor(vec![paragraph("p0", "Below")], 1, 1);
    first.execute(insert("k0"));
    first.execute(Command::Select { anchor: 1, head: 1 });
    first.execute(Command::InsertText("Top".into()));
    assert_state(&first, "'Top' media('') 'Below'", 4);
}

#[test]
fn backspace_at_the_gap_caption_and_next_paragraph() {
    for at in [8, 10] {
        let mut view = above_image("Below");
        let original = view.document().blocks.clone();
        view.execute(Command::Select { anchor: at, head: at });
        view.execute(Command::DeleteBackward);
        assert_eq!(pictures(view.document()), 0);
        view.execute(Command::Undo);
        assert_eq!(view.document().blocks, original);
    }
    for (below, expected) in [("Below", "'Above' media('') 'Below'"), ("", "'Above' media('')")] {
        let mut view = above_image(below);
        view.execute(Command::Select { anchor: 13, head: 13 });
        view.execute(Command::DeleteBackward);
        assert_state(&view, expected, 10);
    }
    let mut first = editor(vec![paragraph("p0", ""), paragraph("p1", "Below")], 1, 1);
    first.execute(Command::DeleteBackward);
    assert_eq!(shape(&first.document().blocks), "'Below'");

    let mut first = editor(vec![paragraph("p0", ""), paragraph("p1", "tail")], 3, 3);
    first.execute(insert("k"));
    first.execute(Command::Select { anchor: 1, head: 1 });
    first.execute(Command::DeleteBackward);
    assert_state(&first, "media('') 'tail'", 1);
}

#[test]
fn removing_an_image_leaves_the_file_and_no_paragraph() {
    let file = media("b", MediaKind::File, "file", "");
    let mut view = editor(vec![media("a", MediaKind::Image, "image", ""), file.clone()], 1, 1);
    view.execute(Command::RemoveMedia(BlockId("a".into())));
    assert_eq!(view.document().blocks, [file]);
    assert_eq!(view.selection(), (3, 3));
}

#[test]
fn removing_one_of_two_tiles_leaves_only_the_group() {
    let group = Group {
        kind: GroupKind::Collage,
        media_ids: vec!["a".into(), "b".into()],
        caption: vec![],
        spoilers: vec![false, false],
    };
    let mut view = editor(vec![block("g", Kind::Group(group))], 1, 1);
    view.execute(Command::RemoveTile { block: BlockId("g".into()), tile: 0 });
    let [Block { kind: Kind::Group(group), .. }] = &view.document().blocks[..] else { panic!() };
    assert_eq!(group.media_ids, ["b"]);
}
