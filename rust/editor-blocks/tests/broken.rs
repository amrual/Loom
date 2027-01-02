//! A document the app gives may be broken, and a command may name what is not there: nothing panics.

use loom_editor_blocks::*;
use std::collections::HashSet;

struct Dice(u64);

impl Dice {
    fn below(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % below
    }

    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }

    /// A place or a count, now and then far past anything.
    fn place(&mut self) -> usize {
        match self.below(12) {
            0 => usize::MAX,
            1 => 1_000_000,
            _ => self.below(90),
        }
    }

    /// Ids from a small pool, so that they collide.
    fn id(&mut self) -> BlockId {
        match self.below(8) {
            0 => BlockId("new18446744073709551615".into()),
            number => BlockId(format!("{}{number}", ["a", "new"][self.below(2)])),
        }
    }

    fn runs(&mut self) -> Vec<Run> {
        let texts = ["", "ab", "👍 x", "one two\n"];
        (0..self.below(3)).map(|_| Run { text: texts[self.below(4)].into(), number: self.below(4) as u32 }).collect()
    }

    fn media_ids(&mut self) -> Vec<String> {
        (0..self.below(14)).map(|at| format!("m{at}")).collect()
    }

    fn block(&mut self, depth: usize) -> Block {
        let children = |dice: &mut Dice| {
            (0..if depth < 3 { dice.below(3) } else { 0 }).map(|_| dice.block(depth + 1)).collect::<Vec<_>>()
        };
        let list = self.yes().then(|| List { marker: Marker::Checklist, level: self.below(40) as u32, checked: None });
        let kind = match self.below(10) {
            0 => Kind::Code { language: self.yes().then(String::new), runs: self.runs() },
            1 => Kind::PullQuote { runs: self.runs(), author: self.runs() },
            2 => Kind::Quote { children: children(self), collapsed: self.yes() },
            3 => Kind::Details { title: self.runs(), children: children(self), expanded: self.yes() },
            4 => {
                let widths = vec![120.; self.below(4)];
                let rows = (0..self.below(4))
                    .map(|_| Row {
                        id: self.id(),
                        height: None,
                        cells: (0..self.below(5))
                            .map(|_| Cell {
                                id: self.id(),
                                blocks: children(self),
                                background: None,
                                alignment: Alignment::Center,
                                vertical_alignment: VerticalAlignment::Top,
                                header: self.yes(),
                                column_span: self.below(5) as u32,
                                row_span: self.below(5) as u32,
                            })
                            .collect(),
                    })
                    .collect();
                Kind::Table(Table { column_widths: widths, rows, compact: false, bordered: true })
            }
            5 => Kind::Buttons { buttons: vec![0; self.below(3)], alignment: ButtonAlignment::Justify },
            6 => Kind::Media(Media {
                kind: MediaKind::Image,
                media_id: "m".into(),
                display_width: Some(f64::NAN),
                height: None,
                caption: self.runs(),
                spoiler: self.yes(),
            }),
            7 => {
                let media_ids = self.media_ids();
                let spoilers = vec![true; self.below(14)];
                Kind::Group(Group { kind: GroupKind::Collage, media_ids, caption: self.runs(), spoilers })
            }
            _ => Kind::Paragraph(Paragraph { list, runs: self.runs(), ..Paragraph::default() }),
        };
        Block { id: self.id(), kind }
    }

    fn blocks(&mut self) -> Vec<Block> {
        (0..self.below(6)).map(|_| self.block(0)).collect()
    }

    fn target(&mut self, editor: &Editor) -> Target {
        let mut targets = editor.selection_targets();
        let real = (!targets.is_empty()).then(|| targets.swap_remove(self.below(targets.len())));
        let mut target = real.unwrap_or_else(|| Target {
            id: self.id(),
            field: [Field::Text, Field::Language, Field::Author, Field::Title][self.below(4)],
            from: 0,
            to: 0,
            number: 1,
            shown_bold: false,
            shown_italic: false,
        });
        (target.from, target.to) = (self.place(), self.place());
        target
    }

    fn command(&mut self, editor: &mut Editor) -> Command {
        let existing: Vec<BlockId> = editor.document().blocks.iter().map(|block| block.id.clone()).collect();
        let block = match self.yes() && !existing.is_empty() {
            true => existing[self.below(existing.len())].clone(),
            false => self.id(),
        };
        let movement = [
            Movement::Left,
            Movement::Right,
            Movement::WordLeft,
            Movement::WordRight,
            Movement::ParagraphBackward,
            Movement::ParagraphForward,
            Movement::DocumentStart,
            Movement::DocumentEnd,
        ][self.below(8)];
        let media = [ClipMedia::Allowed, ClipMedia::Withheld][self.below(2)];
        let number = self.below(5) as u32;
        let tile = self.yes().then(|| self.place());
        match self.below(73) {
            0..=7 => Command::Select { anchor: self.place(), head: self.place() },
            8 => Command::InsertText(["z", "", "\n"][self.below(3)].into()),
            9 => Command::InsertNewline,
            10 => Command::Return { leaving_block: self.yes() },
            11 => Command::DeleteBackward,
            12 => Command::DeleteForward,
            13 => Command::Restyle(vec![self.target(editor)]),
            14 => Command::TypeAs(number),
            15 => Command::SetParagraphStyle(Style::Heading2),
            16 => Command::SetList(self.yes().then_some(Marker::Ordered)),
            17 => Command::ToggleChecklist(block),
            18 => Command::Indent,
            19 => Command::Outdent,
            20 => Command::ToggleCollapsed(block),
            21 => Command::Quote,
            22 => Command::PullQuote,
            23 => Command::CodeBlock,
            24 => Command::SetCodeLanguage(["", " rs ", "a\nb"][self.below(3)].into()),
            25 => Command::InsertMedia { kind: MediaKind::Video, media_id: "v".into() },
            26 => Command::InsertGroup { kind: GroupKind::Slideshow, media_ids: self.media_ids() },
            27 => Command::AddToGroup { block, media_ids: self.media_ids() },
            28 => Command::SetGroupKind { block, kind: GroupKind::Collage },
            29 => Command::GroupFromMedia { block, kind: GroupKind::Collage, adding: self.media_ids() },
            30 => Command::SelectTile { block, tile: self.place() },
            31 => Command::RemoveTile { block, tile: self.place() },
            32 => Command::ReplaceMedia { block, tile, media_id: "r".into() },
            33 => Command::SetMediaSpoiler { block, tile, spoiler: self.yes() },
            34 => Command::RemoveMedia(block),
            35 => Command::InsertButtonRow(number),
            36 => Command::AppendButton { row: block, button: number },
            37 => Command::AlignButtons { row: block, alignment: ButtonAlignment::Left },
            38 => Command::DeleteButtonRow(block),
            39 => Command::InsertAtom { number: self.yes().then_some(number), replacing: tile },
            40 => Command::InsertInlineButton(number),
            41 => Command::ReplaceAtom { at: self.place(), number: self.yes().then_some(number) },
            42 => Command::Move { movement, extending: self.yes() },
            43 => Command::DeleteTo { movement, forward: self.yes() },
            44 => Command::Tab { backwards: self.yes() },
            45 => Command::Vertical(Vertical {
                down: self.yes(),
                place: self.place(),
                first_line: self.yes(),
                last_line: self.yes(),
                at_edge: self.yes(),
                extending: self.yes(),
            }),
            46 => Command::SelectWord { at: self.place() },
            47 => Command::SelectParagraph { at: self.place() },
            48 => Command::SelectAll,
            49 => Command::Mark {
                text: ["", "に", "にほ"][self.below(3)].into(),
                selected: (self.place(), self.place()),
            },
            50 => Command::Unmark,
            51 => Command::CancelMarked,
            52 => Command::InsertTable { rows: self.place(), columns: self.below(4) },
            53 => Command::InsertRow { above: self.yes() },
            54 => Command::InsertColumn { left: self.yes() },
            55 => Command::DeleteRows,
            56 => Command::DeleteColumns,
            57 => Command::SetColumnAlignment(Alignment::Right),
            58 => Command::SetCellBackground(None),
            59 => Command::ToggleTableBordered,
            60 => Command::ToggleTableCompact,
            61 => Command::SelectTable { table: block, columns: self.yes(), first: self.place(), last: self.place() },
            62 => Command::TableMenu(TableAction::DeleteRows),
            63 => Command::Cut(media),
            64 => match editor.copy(media) {
                Some(clip) => Command::Paste { blocks: clip.blocks, present_media: self.media_ids() },
                None => Command::Paste { blocks: self.blocks(), present_media: self.media_ids() },
            },
            65 => Command::Paste { blocks: self.blocks(), present_media: self.media_ids() },
            66 => Command::PasteText(["", "a", "a\r\nb\u{2028}c"][self.below(3)].into()),
            67 => Command::Open(Document { blocks: self.blocks(), direction: Direction::Auto }),
            68 | 69 => Command::Undo,
            70 => Command::LineKey {
                forward: self.yes(),
                extending: self.yes(),
                starts: (0..self.below(4)).map(|_| self.place()).collect(),
            },
            _ => Command::Redo,
        }
    }
}

fn ids(blocks: &[Block], into: &mut Vec<BlockId>) {
    for block in blocks {
        into.push(block.id.clone());
        match &block.kind {
            Kind::Quote { children, .. } | Kind::Details { children, .. } => ids(children, into),
            Kind::Table(table) => {
                for row in &table.rows {
                    into.push(row.id.clone());
                    for cell in &row.cells {
                        into.push(cell.id.clone());
                        ids(&cell.blocks, into);
                    }
                }
            }
            _ => {}
        }
    }
}

#[test]
fn no_command_panics_on_a_broken_document() {
    for round in 0..3000 {
        let mut dice = Dice(round);
        let document = Document { blocks: dice.blocks(), direction: Direction::Auto };
        let mut editor = Editor::new(Numbers::default(), document);
        let mut done = Vec::new();
        for _ in 0..40 {
            let command = dice.command(&mut editor);
            done.push(format!("{command:?}"));
            let run = std::panic::AssertUnwindSafe(|| {
                editor.execute(command);
                editor.answer();
            });
            let caught = std::panic::catch_unwind(run);
            assert!(caught.is_ok(), "round {round}: {}", done.last().unwrap());
            let mut all = Vec::new();
            ids(&editor.document().blocks, &mut all);
            let different: HashSet<&BlockId> = all.iter().collect();
            assert_eq!(different.len(), all.len(), "round {round}: ids differ after {}", done.last().unwrap());
        }
    }
}

#[test]
fn a_group_with_too_few_flags_and_a_short_row_are_made_whole_when_opened() {
    let group = Group {
        kind: GroupKind::Collage,
        media_ids: (0..12).map(|at| at.to_string()).collect(),
        caption: Vec::new(),
        spoilers: Vec::new(),
    };
    let cell = Cell {
        id: BlockId("c".into()),
        blocks: Vec::new(),
        background: None,
        alignment: Alignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        header: false,
        column_span: 0,
        row_span: 9,
    };
    let row = Row { id: BlockId("c".into()), height: None, cells: vec![cell] };
    let table = Table { column_widths: vec![100., 100.], rows: vec![row], compact: false, bordered: true };
    let blocks = vec![
        Block { id: BlockId("g".into()), kind: Kind::Group(group) },
        Block { id: BlockId("g".into()), kind: Kind::Table(table) },
    ];
    let editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    let blocks = &editor.document().blocks;
    let Kind::Group(group) = &blocks[0].kind else { panic!("a group") };
    assert_eq!((group.media_ids.len(), group.spoilers.len()), (10, 10));
    let Kind::Table(table) = &blocks[1].kind else { panic!("a table") };
    let cells = &table.rows[0].cells;
    assert_eq!((cells.len(), cells[0].column_span, cells[0].row_span), (2, 1, 1));
    assert!(cells.iter().all(|cell| cell.blocks.len() == 1));
    let mut all = Vec::new();
    ids(blocks, &mut all);
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
}

#[test]
fn flattened_blocks_inside_a_quote_drop_media_and_groups() {
    let make_media = |id: &str| Block {
        id: BlockId(id.into()),
        kind: Kind::Media(Media {
            kind: MediaKind::Image,
            media_id: id.into(),
            display_width: None,
            height: None,
            caption: Vec::new(),
            spoiler: false,
        }),
    };
    let make_group = |id: &str| Block {
        id: BlockId(id.into()),
        kind: Kind::Group(Group {
            kind: GroupKind::Collage,
            media_ids: vec![id.into()],
            caption: Vec::new(),
            spoilers: Vec::new(),
        }),
    };
    let make_paragraph = |id: &str, text: &str| Block {
        id: BlockId(id.into()),
        kind: Kind::Paragraph(Paragraph {
            runs: vec![Run { text: text.into(), number: 0 }],
            ..Paragraph::default()
        }),
    };
    let wrap_in_quotes = |mut inner: Block, count: usize| {
        for depth in (0..count).rev() {
            inner = Block {
                id: BlockId(format!("q{depth}")),
                kind: Kind::Quote { children: vec![inner], collapsed: false },
            };
        }
        inner
    };
    fn deepest(root: &Block, steps: usize) -> &[Block] {
        let mut current = root;
        for _ in 0..steps {
            let Kind::Quote { children, .. } = &current.kind else { panic!("expected quote") };
            current = &children[0];
        }
        let Kind::Quote { children, .. } = &current.kind else { panic!("expected quote") };
        children
    }

    let details_with_media = Block {
        id: BlockId("d16".into()),
        kind: Kind::Details { title: Vec::new(), children: vec![make_media("m1")], expanded: true },
    };
    let quote_with_group = Block {
        id: BlockId("q16".into()),
        kind: Kind::Quote {
            children: vec![make_group("g1"), make_paragraph("p1", "kept")],
            collapsed: false,
        },
    };
    let details_under_details = Block {
        id: BlockId("dd15".into()),
        kind: Kind::Details {
            title: Vec::new(),
            children: vec![Block {
                id: BlockId("dd16".into()),
                kind: Kind::Details { title: Vec::new(), children: vec![make_media("m2")], expanded: true },
            }],
            expanded: true,
        },
    };
    let mut wrapped_details = details_under_details;
    for depth in (0..15).rev() {
        wrapped_details = Block {
            id: BlockId(format!("dq{depth}")),
            kind: Kind::Quote { children: vec![wrapped_details], collapsed: false },
        };
    }

    let doc_blocks = vec![
        wrap_in_quotes(details_with_media, 16),
        wrap_in_quotes(quote_with_group, 16),
        wrapped_details,
    ];
    let editor = Editor::new(Numbers::default(), Document { blocks: doc_blocks, direction: Direction::Auto });
    let repaired = &editor.document().blocks;

    let first_children = deepest(&repaired[0], 15);
    assert_eq!(first_children.len(), 1);
    assert!(matches!(first_children[0].kind, Kind::Paragraph(_)));

    let second_children = deepest(&repaired[1], 15);
    assert_eq!(second_children.len(), 1);
    assert!(matches!(&second_children[0].kind, Kind::Paragraph(p) if p.runs[0].text == "kept"));

    let third_children = deepest(&repaired[2], 14);
    let Kind::Details { children: outer_details_children, .. } = &third_children[0].kind else {
        panic!("expected details")
    };
    assert_eq!(outer_details_children.len(), 1);
    assert!(matches!(outer_details_children[0].kind, Kind::Media(_)));
}
