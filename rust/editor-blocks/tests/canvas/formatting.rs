use super::*;

#[test]
fn list_changes_reach_touched_paragraphs_and_undo_restores_membership() {
    let mut view = editor(vec![paragraph("a", "Alpha"), paragraph("b", "Beta")], 1, 9);
    view.execute(Command::SetList(Some(Marker::Bullet)));
    assert_eq!(view.document().blocks, [item("a", "Alpha", 0), item("b", "Beta", 0)]);

    let mut view = editor(vec![item("a", "Item", 0)], 2, 2);
    view.execute(Command::SetList(None));
    assert_eq!(paragraph_at(&view, 0).list, None);
    view.execute(Command::Undo);
    assert_eq!(view.document().blocks, [item("a", "Item", 0)]);
}

#[test]
fn checklist_conversion_toggle_and_undo_keep_the_right_checked_state() {
    let task = List { marker: Marker::Checklist, level: 0, checked: Some(false) };
    for switch in [false, true] {
        let mut view = editor(vec![paragraph("a", "task one")], 3, 3);
        view.execute(Command::SetList(Some(Marker::Checklist)));
        assert_eq!(paragraph_at(&view, 0).list, Some(task));
        if switch {
            view.execute(Command::SetList(Some(Marker::Bullet)));
            assert_eq!(view.document().blocks, [item("a", "task one", 0)]);
        } else {
            view.execute(Command::ToggleChecklist(BlockId("a".into())));
            assert_eq!(paragraph_at(&view, 0).list, Some(List { checked: Some(true), ..task }));
            view.execute(Command::Undo);
            assert_eq!(paragraph_at(&view, 0).list, Some(task));
        }
    }
}

#[test]
fn backspace_outdents_an_empty_bullet_or_leaves_the_list() {
    for (level, expected) in [(0, None), (1, Some(0))] {
        let mut view = editor(vec![item("l", "", level)], 1, 1);
        view.execute(Command::DeleteBackward);
        assert_eq!(paragraph_at(&view, 0).list.map(|list| list.level), expected);
    }
}

fn quoted(children: Vec<Block>) -> Block {
    block("q", Kind::Quote { children, collapsed: false })
}

#[test]
fn backspace_unwraps_a_lone_child_and_edits_a_second_child_in_place() {
    for text in ["", "hi"] {
        let mut view = editor(vec![quoted(vec![paragraph("qc", text)])], 2, 2);
        view.execute(Command::DeleteBackward);
        assert_eq!(paragraph_at(&view, 0).runs, run(text));
    }
    let children = vec![paragraph("q1", "ab"), paragraph("q2", "x")];
    let mut view = editor(vec![quoted(children)], 7, 7);
    view.execute(Command::DeleteBackward);
    assert_eq!(shape(&view.document().blocks), "quote('ab' '')");
}

#[test]
fn quote_stops_before_untouched_text_in_either_direction() {
    let pair = vec![paragraph("a", "One"), paragraph("b", "Two")];
    for (anchor, head) in [(1, 6), (6, 1)] {
        let mut view = editor(pair.clone(), anchor, head);
        view.execute(Command::Quote);
        assert_eq!(shape(&view.document().blocks), "quote('One') 'Two'");
        assert_eq!(view.document().blocks[1], pair[1]);
        view.execute(Command::Undo);
        assert_eq!(view.selection(), (anchor, head));
        assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text.lines().collect::<String>(), "One");
        view.execute(Command::Select { anchor: 1, head: 7 });
        view.execute(Command::Quote);
        assert_eq!(shape(&view.document().blocks), "quote('One' 'Two')");
    }
    let mut view = editor(pair.clone(), 6, 6);
    view.execute(Command::Quote);
    assert_eq!(shape(&view.document().blocks), "'One' quote('Two')");
    assert_eq!(view.document().blocks[0], pair[0]);
}

#[test]
fn quote_does_not_take_a_picture_or_group_even_at_its_caption() {
    let image = Kind::Media(Media {
        kind: MediaKind::Image,
        media_id: "one".into(),
        display_width: None,
        height: None,
        caption: run("Caption"),
        spoiler: false,
    });
    let group = Kind::Group(Group {
        kind: GroupKind::Collage,
        media_ids: vec!["one".into(), "two".into()],
        caption: run("Caption"),
        spoilers: vec![false, false],
    });
    for kind in [image, group] {
        let blocks = vec![paragraph("a", "Above"), block("m", kind), paragraph("z", "Below")];
        let mut view = editor(blocks.clone(), 0, 0);
        for (anchor, head) in [(10, 10), (1, 20), (20, 1)] {
            view.execute(Command::Select { anchor, head });
            view.execute(Command::Quote);
            assert_eq!(view.document().blocks, blocks);
            assert_eq!(view.selection(), (anchor, head));
            assert!(!view.can_undo());
        }
    }
}

#[test]
fn pull_quote_preserves_leading_empty_paragraphs() {
    for last in ["", "Content"] {
        let blocks = vec![paragraph("a", ""), paragraph("b", ""), paragraph("c", last), paragraph("d", "Next")];
        let mut view = editor(blocks, 1, 7 + last.len());
        view.execute(Command::PullQuote);
        assert_eq!(shape(&view.document().blocks), format!("pull('//{last}','') 'Next'"));
        let Kind::PullQuote { runs, .. } = &view.document().blocks[0].kind else { panic!() };
        assert_eq!(runs.iter().map(|run| run.text.as_str()).collect::<String>(), format!("\n\n{last}"));
        view.execute(Command::PullQuote);
        assert_eq!(shape(&view.document().blocks), format!("'' '' '{last}' 'Next'"));
    }
}

#[test]
fn pull_quote_keeps_the_underlined_author_in_reading_order() {
    let author = vec![Run { text: "Ada".into(), number: 1 }];
    let quote = block("q", Kind::PullQuote { runs: run("Hello"), author: author.clone() });
    for combine in [false, true] {
        let blocks = vec![quote.clone(), paragraph("p", "Next")];
        let mut view = editor(blocks.clone(), 1, if combine { 14 } else { 1 });
        view.execute(Command::PullQuote);
        if combine {
            assert_eq!(shape(&view.document().blocks), "pull('Hello/Ada/Next','')");
            let Kind::PullQuote { runs, .. } = &view.document().blocks[0].kind else { panic!() };
            assert_eq!(runs.iter().map(|run| run.text.as_str()).collect::<String>(), "Hello\nAda\nNext");
            view.execute(Command::PullQuote);
        }
        assert_eq!(shape(&view.document().blocks), "'Hello' 'Ada' 'Next'");
        assert_eq!(paragraph_at(&view, 1).runs, author);
        if !combine {
            view.execute(Command::Undo);
            assert_eq!(view.document().blocks, blocks);
        }
    }
}
