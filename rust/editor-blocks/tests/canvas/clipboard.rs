use super::*;

fn swift(text: &str) -> Block {
    block("c", Kind::Code { language: Some("swift".into()), runs: run(text) })
}

#[test]
fn code_language_cut_and_paste_keep_the_body_and_export_code_as_rich_text() {
    let mut view = editor(vec![swift("let x = 1"), paragraph("p", "ab")], 3, 5);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "wi");
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_eq!(clip.text, "wi");
    assert_eq!(shape(&view.document().blocks), "code:sft:'let x = 1' 'ab'");
    view.execute(Command::Select { anchor: 2, head: 5 });
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_eq!(clip.text, "sft");
    assert!(matches!(view.document().blocks[0].kind, Kind::Code { language: None, .. }));
    assert_eq!(shape(&view.document().blocks), "code::'let x = 1' 'ab'");
    view.execute(Command::Select { anchor: 2, head: 2 });
    view.execute(Command::PasteText(clip.text));
    assert_eq!(shape(&view.document().blocks), "code:sft:'let x = 1' 'ab'");
    view.execute(Command::Select { anchor: 2, head: 5 });
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    view.execute(Command::Select { anchor: 20, head: 20 });
    view.execute(Command::PasteText(clip.text));
    assert_eq!(shape(&view.document().blocks), "code:sft:'let x = 1' 'asftb'");
    view.execute(Command::Select { anchor: 7, head: 10 });
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "let");
    assert!(!clip.blocks.is_empty());
}

#[test]
fn code_language_disappears_when_covered_and_survives_partial_edits() {
    let code = swift("let x = 1");
    let before = paragraph("p", "before");
    for (blocks, index, typed) in [
        (vec![code.clone()], 0, None),
        (vec![code.clone()], 0, Some("z")),
        (vec![before.clone(), code.clone()], 1, None),
        (vec![code.clone(), paragraph("p", "after")], 0, None),
        (vec![before.clone(), code.clone()], 1, Some("Z")),
    ] {
        let mut view = editor(blocks, 0, 0);
        view.execute(Command::SelectAll);
        view.execute(typed.map_or(Command::DeleteBackward, |text| Command::InsertText(text.into())));
        assert!(matches!(view.document().blocks[index].kind, Kind::Code { language: None, .. }));
    }
    let mut view = editor(vec![paragraph("p1", "before"), code, paragraph("p2", "after")], 7, 29);
    view.execute(Command::DeleteBackward);
    assert!(!view.document().blocks.iter().any(|block| matches!(block.kind, Kind::Code { .. })));

    for (action, suffix) in
        [(Command::DeleteBackward, ""), (Command::InsertText("Z".into()), "Z"), (Command::PasteText("P".into()), "P")]
    {
        let mut view = editor(vec![swift("abcd")], 4, 11);
        view.execute(action.clone());
        assert_eq!(shape(&view.document().blocks), format!("code:sw{suffix}:'cd'"));
        assert_eq!(view.selection().0, view.selection().1);

        let mut view = editor(vec![swift("abc"), paragraph("p", "after")], 5, 17);
        view.execute(action.clone());
        assert_eq!(shape(&view.document().blocks), format!("code:swi{suffix}:'' 'ter'"));

        let mut view = editor(vec![before.clone(), swift("let x")], 4, 13);
        view.execute(action);
        assert_eq!(shape(&view.document().blocks), format!("'bef{suffix}' code:ft:'let x'"));
    }
    let mut view = editor(vec![before, swift("let x")], 4, 20);
    view.execute(Command::DeleteBackward);
    assert_eq!(shape(&view.document().blocks), "'bef' code:swift:' x'");
}

#[test]
fn rich_slices_preserve_bold_utf16_subranges() {
    for (prefix, bold, suffix, end, expected) in [
        ("ab", "CD", "", 4, vec![Run { text: "b".into(), number: 0 }, Run { text: "C".into(), number: 1 }]),
        ("a", "e\u{301}👋🏽", "b", 8, vec![Run { text: "e\u{301}👋🏽".into(), number: 1 }]),
    ] {
        let mut runs = run(prefix);
        runs.push(Run { text: bold.into(), number: 1 });
        runs.extend(run(suffix));
        let p = block("p", Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }));
        let mut view = editor(vec![p], 2, end);
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        let Kind::Paragraph(p) = &clip.blocks[0].kind else { panic!() };
        assert_eq!(p.runs, expected);
        assert_eq!(clip.text, if end == 4 { "bC" } else { "e\u{301}👋🏽" });
    }
}

#[test]
fn rich_copy_paste_keeps_the_bold_run() {
    let runs = vec![
        Run { text: "x".into(), number: 0 },
        Run { text: "BOLD".into(), number: 1 },
        Run { text: "y".into(), number: 0 },
    ];
    let p = block("p", Kind::Paragraph(Paragraph { runs: runs.clone(), ..Paragraph::default() }));
    let mut view = editor(vec![p], 2, 6);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "BOLD");
    assert!(!clip.blocks.is_empty());
    view.execute(Command::Select { anchor: 7, head: 7 });
    view.execute(Command::Paste { blocks: clip.blocks, present_media: vec![] });
    let mut expected = runs;
    expected.push(expected[1].clone());
    assert_eq!(paragraph_at(&view, 0).runs, expected);
}

#[test]
fn rich_paste_merges_boundaries_and_plain_lines_make_paragraphs() {
    let mut view = editor(vec![paragraph("p", "HelloWorld")], 6, 6);
    let blocks = vec![paragraph("a", "A"), paragraph("b", "B")];
    view.execute(Command::Paste { blocks, present_media: vec![] });
    assert_eq!(shape(&view.document().blocks), "'HelloA' 'BWorld'");
    let mut view = editor(vec![paragraph("p", "")], 1, 1);
    view.execute(Command::PasteText("one\ntwo\nthree".into()));
    assert_eq!(shape(&view.document().blocks), "'one' 'two' 'three'");
}

#[test]
fn rich_copy_and_paste_into_empty_text_preserve_the_heading() {
    let heading = Paragraph { runs: run("Title"), style: Style::Heading1, ..Paragraph::default() };
    let mut source = editor(vec![block("p1", Kind::Paragraph(heading.clone())), paragraph("p2", "body")], 1, 12);
    let clip = source.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(shape(&clip.blocks), "'Title' 'body'");
    assert_eq!(clip.blocks[0].kind, Kind::Paragraph(heading.clone()));
    let mut dest = editor(vec![paragraph("p", "")], 1, 1);
    let blocks = vec![block("h", Kind::Paragraph(heading)), paragraph("b", "body")];
    dest.execute(Command::Paste { blocks, present_media: vec![] });
    assert_eq!(shape(&dest.document().blocks), "'Title' 'body'");
    assert_eq!(paragraph_at(&dest, 0).style, Style::Heading1);
}

fn authored() -> Block {
    let runs = vec![Run { text: "Quoted ".into(), number: 0 }, Run { text: "words".into(), number: 1 }];
    let author = vec![Run { text: "Ada ".into(), number: 0 }, Run { text: "Lovelace".into(), number: 2 }];
    block("q", Kind::PullQuote { runs, author })
}

#[test]
fn quote_slices_separate_body_author_and_plain_text() {
    for (anchor, head, body, author, plain) in [
        (27, 1, "Quoted words", "Ada Lovelace", "Quoted words\nAda Lovelace"),
        (1, 13, "Quoted words", "", "Quoted words"),
        (8, 11, "wor", "", "wor"),
        (8, 22, "words", "Ada Lov", "words\nAda Lov"),
        (1, 15, "Quoted words", "", "Quoted words"),
    ] {
        let mut view = editor(vec![authored()], anchor, head);
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(shape(&clip.blocks), format!("pull('{body}','{author}')"));
        assert_eq!(clip.text, plain);
    }
}

#[test]
fn quote_copy_preserves_raw_newlines_and_leaves_the_clipboard_at_a_caret() {
    let mut view = editor(vec![authored()], 13, 18);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "Ada");
    let quote = block("q", Kind::PullQuote { runs: run("one\r\ntwo\n"), author: run("\nAda\tLovelace") });
    let mut view = editor(vec![quote], 0, 0);
    view.execute(Command::SelectAll);
    assert_eq!(view.copy(ClipMedia::Withheld).unwrap().text, "one\r\ntwo\n\n\nAda\tLovelace");
    view.execute(Command::Select { anchor: 1, head: 1 });
    assert_eq!(view.copy(ClipMedia::Withheld), None);
}

#[test]
fn quote_author_alone_copies_as_plain_text_and_pastes_back_after_cut() {
    for (anchor, head, expected) in [(15, 27, "Ada Lovelace"), (19, 22, "Lov")] {
        let mut source = editor(vec![authored()], 0, 0);
        source.execute(Command::SelectAll);
        assert!(!source.copy(ClipMedia::Withheld).unwrap().blocks.is_empty());
        source.execute(Command::Select { anchor, head });
        let clip = source.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(clip.text, expected);
        assert!(clip.blocks.is_empty());
        let mut dest = editor(vec![paragraph("p", "")], 1, 1);
        dest.execute(Command::PasteText(clip.text));
        assert_eq!(shape(&dest.document().blocks), format!("'{expected}'"));
    }
    let mut view = editor(vec![authored()], 15, 27);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_eq!(clip.text, "Ada Lovelace");
    assert!(clip.blocks.is_empty());
    assert_eq!(shape(&view.document().blocks), "pull('Quoted words','')");
    view.execute(Command::Select { anchor: 15, head: 15 });
    view.execute(Command::PasteText(clip.text));
    assert_eq!(shape(&view.document().blocks), "pull('Quoted words','Ada Lovelace')");
}

#[test]
fn quote_copy_handles_empty_parts_utf16_nesting_and_cross_block_paste() {
    for (body, author, expected) in [("", "Ada", Some("Ada")), ("Quote", "", Some("Quote")), ("", "", None)] {
        let quote = block("q", Kind::PullQuote { runs: run(body), author: run(author) });
        let mut view = editor(vec![quote], 0, 0);
        view.execute(Command::SelectAll);
        let clip = view.copy(ClipMedia::Withheld);
        assert_eq!(clip.as_ref().is_some_and(|clip| !clip.blocks.is_empty()), expected.is_some());
        if let Some(text) = expected {
            assert_eq!(clip.unwrap().text, text);
        }
    }
    let quote = block("q", Kind::PullQuote { runs: run("Q𝄞"), author: run("A𝄞B") });
    let mut view = editor(vec![quote], 1, 9);
    assert_eq!(shape(&view.copy(ClipMedia::Withheld).unwrap().blocks), "pull('Q𝄞','A𝄞')");
    let outer = block("outer", Kind::Quote { children: vec![authored()], collapsed: false });
    let mut nested = editor(vec![paragraph("before", "Before"), outer, paragraph("after", "After")], 10, 36);
    let clip = nested.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(shape(&clip.blocks), "quote(pull('Quoted words','Ada Lovelace'))");
    let mut cross = editor(vec![authored(), paragraph("p", "After")], 19, 31);
    let clip = cross.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(shape(&clip.blocks), "'Lovelace' 'Af'");
    let Kind::Paragraph(first) = &clip.blocks[0].kind else { panic!() };
    assert_eq!(first.runs, [Run { text: "Lovelace".into(), number: 2 }]);
    let mut dest = editor(vec![paragraph("destination", "")], 1, 1);
    dest.execute(Command::Paste { blocks: clip.blocks, present_media: vec![] });
    assert_eq!(shape(&dest.document().blocks), "'Lovelace' 'Af'");
}

#[test]
fn cut_can_take_caption_text() {
    let image = |caption| {
        Kind::Media(Media {
            kind: MediaKind::Image,
            media_id: "one".into(),
            display_width: None,
            height: None,
            caption: run(caption),
            spoiler: false,
        })
    };
    let mut view = editor(vec![paragraph("a", "Above"), block("m", image("Caption"))], 10, 13);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_eq!(clip.text, "Cap");
    assert_eq!(shape(&view.document().blocks), "'Above' media('tion')");
}

#[test]
fn cut_and_paste_inside_code_and_pull_quotes_keep_lines_and_tabs() {
    let text = "if ready:\n\tprint(42)\nprint(17)";
    let code = block("c", Kind::Code { language: None, runs: vec![Run { text: String::new(), number: 0 }] });
    let nested = block("q", Kind::Quote { children: vec![code.clone()], collapsed: false });
    let pull = block("pq", Kind::PullQuote { runs: vec![], author: vec![] });
    for one in [code, nested, pull] {
        let mut view = editor(vec![one], 0, 0);
        let start = view.document().regions().last().unwrap().start;
        view.execute(Command::Select { anchor: start, head: start });
        view.execute(Command::PasteText(text.replace('\n', "\r\n")));
        for step in 0..2 {
            let head = view.selection().1;
            assert_eq!(head, start + text.len());
            view.execute(Command::Select { anchor: start, head });
            let clip = view.copy(ClipMedia::Withheld).unwrap();
            assert_eq!(clip.text, text);
            if step == 0 {
                view.execute(Command::Cut(ClipMedia::Withheld));
                view.execute(Command::Paste { blocks: clip.blocks, present_media: vec![] });
            }
        }
    }
}

#[test]
fn copied_and_cut_text_keeps_the_breaks_between_blocks() {
    let quote =
        block("q", Kind::Quote { children: vec![paragraph("c", "three"), paragraph("d", "four")], collapsed: false });
    let blocks = vec![paragraph("a", "one"), paragraph("e", ""), paragraph("b", "two"), quote, paragraph("f", "five")];
    for (from, to, expected) in [(0, 5, "one\n\ntwo\nthree\nfour\nfive"), (0, 1, "one\n"), (2, 3, "two\nthree")] {
        for cut in [false, true] {
            let mut view = editor(blocks.clone(), 0, 0);
            let regions = view.document().regions();
            view.execute(Command::Select { anchor: regions[from].start, head: regions[to].start + regions[to].length });
            let clip = view.copy(ClipMedia::Withheld).unwrap();
            if cut {
                view.execute(Command::Cut(ClipMedia::Withheld));
            }
            assert_eq!(clip.text, expected);
        }
    }
}

#[test]
fn copy_cut_and_paste_keep_a_partial_combining_letter_whole() {
    let source = "xe\u{301}z";
    for selection in [(1, 3), (3, 1)] {
        let mut view = editor(vec![paragraph("p", source)], selection.0, selection.1);
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(clip.text, "xe\u{301}");
        assert_eq!(shape(&clip.blocks), "'xe\u{301}'");
        assert_eq!(view.selection(), selection);

        view.execute(Command::Cut(ClipMedia::Withheld));
        assert_state(&view, "'z'", 1);
        view.execute(Command::Undo);
        assert_eq!(shape(&view.document().blocks), "'xe\u{301}z'");
        assert_eq!(view.selection(), selection);
        view.execute(Command::Redo);
        assert_state(&view, "'z'", 1);
        view.execute(Command::PasteText(clip.text));
        assert_state(&view, "'xe\u{301}z'", 4);
    }
}

#[test]
fn a_clip_never_splits_a_surrogate_pair_or_joined_emoji() {
    for symbol in ["👍", "👩\u{200d}💻", "🇺🇳"] {
        let source = format!("a{symbol}b");
        let mut view = editor(vec![paragraph("p", &source)], 2, 3);
        let clip = view.copy(ClipMedia::Withheld).unwrap();
        assert_eq!(clip.text, symbol);
        assert_eq!(shape(&clip.blocks), format!("'{symbol}'"));
        view.execute(Command::Cut(ClipMedia::Withheld));
        assert_state(&view, "'ab'", 2);
    }
}

#[test]
fn a_clip_keeps_each_style_of_a_letter_that_crosses_text_runs() {
    let runs = vec![
        Run { text: "a".into(), number: 0 },
        Run { text: "e".into(), number: 1 },
        Run { text: "\u{301}".into(), number: 2 },
        Run { text: "z".into(), number: 3 },
    ];
    let paragraph = block("p", Kind::Paragraph(Paragraph { runs: runs.clone(), ..Paragraph::default() }));
    let mut view = editor(vec![paragraph], 3, 4);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "e\u{301}");
    let Kind::Paragraph(copied) = &clip.blocks[0].kind else { panic!("expected a paragraph") };
    assert_eq!(copied.runs, runs[1..3]);
    view.execute(Command::Cut(ClipMedia::Withheld));
    let Kind::Paragraph(left) = &view.document().blocks[0].kind else { panic!("expected a paragraph") };
    assert_eq!(left.runs, vec![runs[0].clone(), runs[3].clone()]);
}

#[test]
fn expanding_a_partial_caption_clip_does_not_promote_it_to_a_picture() {
    let picture = block(
        "image",
        Kind::Media(Media {
            kind: MediaKind::Image,
            media_id: "one".into(),
            display_width: None,
            height: None,
            caption: run("xe\u{301}"),
            spoiler: false,
        }),
    );
    for permission in [ClipMedia::Allowed, ClipMedia::Withheld] {
        let mut view = editor(vec![paragraph("p", "above"), picture.clone()], 1, 1);
        let caption = view.document().regions().last().unwrap().start;
        view.execute(Command::Select { anchor: 1, head: caption + 2 });
        let clip = view.copy(permission).unwrap();
        assert_eq!(clip.text, "above\nxe\u{301}");
        assert_eq!(shape(&clip.blocks), "'above' 'xe\u{301}'");
        view.execute(Command::Cut(permission));
        assert_eq!(shape(&view.document().blocks), "'' media('')");
        assert!(matches!(&view.document().blocks[1].kind, Kind::Media(media) if media.media_id == "one"));
    }
}

#[test]
fn a_clip_across_paragraphs_keeps_the_text_on_both_sides_of_the_break() {
    let blocks = vec![paragraph("p", "xe\u{301}"), paragraph("q", "o\u{301}z")];
    let mut view = editor(blocks, 3, 7);
    let clip = view.copy(ClipMedia::Withheld).unwrap();
    assert_eq!(clip.text, "e\u{301}\no\u{301}");
    assert_eq!(shape(&clip.blocks), "'e\u{301}' 'o\u{301}'");
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_state(&view, "'xz'", 2);
}

#[test]
fn a_caret_inside_a_grapheme_does_not_copy_or_cut_it() {
    let mut view = editor(vec![paragraph("p", "xe\u{301}z")], 3, 3);
    assert!(view.copy(ClipMedia::Withheld).is_none());
    view.execute(Command::Cut(ClipMedia::Withheld));
    assert_state(&view, "'xe\u{301}z'", 3);
    assert!(!view.can_undo());
}
