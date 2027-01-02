//! The places the caret can be at, and the nearest one to a place where it can't.

use crate::{Block, Editor, Kind, Style};
use loom_runtime::{
    controls::{Point, pointer::PressTravel},
    model::Frame,
};

#[derive(Clone, Copy)]
enum SpacingKind {
    Edge,
    Text,
    List,
    Paragraph,
    Framed,
    Buttons,
    Media,
}

impl Block {
    fn spacing_kind(&self) -> SpacingKind {
        match &self.kind {
            Kind::Paragraph(p) if p.list.is_some() => SpacingKind::List,
            Kind::Paragraph(p) if matches!(p.style, Style::Caption | Style::PullQuote) => SpacingKind::Paragraph,
            Kind::Paragraph(_) => SpacingKind::Text,
            Kind::Buttons { .. } => SpacingKind::Buttons,
            Kind::Media(_) | Kind::Group(_) => SpacingKind::Media,
            _ => SpacingKind::Framed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockPlacement {
    pub start: usize,
    pub frame: Frame,
    pub content_y: f64,
    content_height: f64,
}

impl BlockPlacement {
    pub fn stack(
        blocks: &[Block],
        base: usize,
        origin: Point,
        width: f64,
        spacing: &[[f64; 7]; 7],
        heights: impl ExactSizeIterator<Item = f64>,
    ) -> Option<impl Iterator<Item = Self>> {
        if heights.len() != blocks.len() {
            return None;
        }
        let mut y = origin.y;
        let mut previous = SpacingKind::Edge;
        let mut current = blocks.first().map_or(SpacingKind::Edge, Block::spacing_kind);
        let measured = crate::tree::starts(blocks, base).zip(heights).enumerate();
        Some(measured.map(move |(index, ((start, block), content_height))| {
            let next = blocks.get(index + 1).map_or(SpacingKind::Edge, Block::spacing_kind);
            let gaps = &spacing[current as usize];
            let before = gaps[previous as usize];
            let content_y = y + before;
            let height = if matches!(block.kind, Kind::Paragraph(_)) {
                content_height + before + gaps[next as usize]
            } else {
                y = content_y;
                content_height
            };
            let frame = Frame { x: origin.x, y, width, height };
            y += height;
            (previous, current) = (current, next);
            Self { start, frame, content_y, content_height }
        }))
    }

    pub fn caret(&self, stem: Frame) -> Frame {
        Frame { x: self.frame.x + stem.x, y: self.content_y + stem.y, width: 2., height: stem.height.max(20.) }
    }

    pub fn hit(placed: &[Self], point: Point, drag: Option<&mut PressTravel>) -> Option<(usize, Point)> {
        let (_, before_last) = placed.split_last()?;
        if let Some(press) = drag {
            press.move_to(point, 4.);
            if !press.is_drag {
                return None;
            }
        }
        let index = before_last.partition_point(|block| block.frame.y + block.frame.height <= point.y);
        let block = &placed[index];
        let y = (point.y - block.content_y).clamp(0., block.content_height.next_down().max(0.));
        Some((index, Point { x: point.x - block.frame.x, y }))
    }
}

impl Editor {
    fn renderable(&self, position: usize) -> bool {
        self.document.locate(position).is_some()
            || self.document.is_media_gap(position)
            || self.document.pill(position).is_some()
    }

    pub(crate) fn adjacent(&self, position: usize, forward: bool, snapping: bool) -> Option<usize> {
        let mut before: Option<usize> = None;
        let mut after: Option<usize> = None;
        let mut visit = |first: usize, last: usize| {
            if last < position {
                before = Some(before.map_or(last, |found| found.max(last)));
            } else if first > position {
                after = Some(after.map_or(first, |found| found.min(first)));
            } else if snapping {
                before = if position == last { Some(position) } else { before.max(Some(first)) };
                after =
                    if position == first { Some(position) } else { Some(after.map_or(last, |found| found.min(last))) };
            }
        };
        for text in self.document.all_texts() {
            visit(text.start, text.start + text.length);
        }
        for (start, block) in self.document.node_starts() {
            if matches!(block.kind, Kind::Media(_)) {
                visit(start, start);
            }
        }
        for (node, buttons) in self.document.button_rows() {
            let (start, end) = (node + 1, node + buttons.max(1));
            if snapping && (start..=end).contains(&position) {
                visit(position, position);
            } else {
                visit(start, end);
            }
        }
        let next = if forward { after } else { before };
        next.or_else(|| if snapping { before.or(after) } else { None })
    }

    pub(crate) fn snap(&self, position: usize, forward: bool) -> usize {
        let position = position.min(self.document.size());
        if self.renderable(position) {
            return position;
        }
        self.adjacent(position, forward, true).unwrap_or(position)
    }

    pub(crate) fn snapped_into_container(&self, position: usize) -> usize {
        let Some(spot) = self.document.resolve(position) else { return position };
        match &self.document.at(&spot).kind {
            Kind::Table(table) if !self.document.inside_table(position) => {
                let (row, column) = if position <= spot.start {
                    (0, 0)
                } else {
                    (table.rows.len().saturating_sub(1), table.column_widths.len().saturating_sub(1))
                };
                self.document.cell_start(spot.start, table, row, column).unwrap_or(position)
            }
            Kind::Quote { children, .. } if !self.document.inside_quote(position) => {
                let mut texts = Vec::new();
                if let Some(first) = children.first() {
                    first.texts(spot.start + 1, &mut texts);
                }
                texts.first().map_or(position, |text| text.start)
            }
            _ => position,
        }
    }
}

#[cfg(test)]
mod caret {
    use crate::*;

    fn paragraph(id: &str, text: &str) -> Block {
        let runs = if text.is_empty() { vec![] } else { vec![Run { text: text.into(), number: 0 }] };
        Block { id: BlockId(id.into()), kind: Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }) }
    }

    fn table() -> Block {
        let cells = [("c", "Ada"), ("d", "Lovelace")].map(|(id, text)| Cell {
            id: BlockId(id.into()),
            blocks: vec![paragraph(&format!("{id}p"), text)],
            background: None,
            alignment: Alignment::Center,
            vertical_alignment: VerticalAlignment::Top,
            header: false,
            column_span: 1,
            row_span: 1,
        });
        let rows = vec![Row { id: BlockId("r0".into()), height: None, cells: cells.into() }];
        let table = Table { column_widths: vec![120., 120.], rows, compact: false, bordered: true };
        Block { id: BlockId("t".into()), kind: Kind::Table(table) }
    }

    fn editor(blocks: Vec<Block>) -> Editor {
        Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto })
    }

    #[test]
    fn stepping_from_every_slot_around_a_table_lands_in_text() {
        let mut view = editor(vec![paragraph("a", "Hello"), table(), paragraph("b", "End")]);
        let size = view.document.size();
        for start in 0..=size {
            for delta in [-5, -2, -1, 0, 1, 2, 5, size as isize] {
                let at = view.snap(start, delta >= 0);
                view.execute(Command::Select { anchor: at, head: at });
                let movement = if delta < 0 { Movement::Left } else { Movement::Right };
                for _ in 0..delta.unsigned_abs() {
                    view.execute(Command::Move { movement, extending: false });
                }
                assert!(view.renderable(view.head), "{start} + {delta} reached {}", view.head);
                assert!(view.document.locate(view.head).is_some());
            }
        }
    }

    #[test]
    fn snapping_preserves_text_and_finds_both_ends() {
        for text in ["Hello", ""] {
            let view = editor(vec![paragraph("a", text)]);
            let first = view.snap(0, true);
            let last = view.snap(view.document.size(), false);
            assert_eq!((first, last), (1, 1 + text.len()));
            assert!(last < view.document.size());
            for at in first..=last {
                assert!(view.renderable(at));
                assert_eq!(view.snap(at, true), at);
                assert_eq!(view.snap(at, false), at);
            }
        }
    }

    #[test]
    fn the_end_is_in_the_last_cell_or_caption() {
        let image = Media {
            kind: MediaKind::Image,
            media_id: "x".into(),
            display_width: None,
            height: None,
            caption: vec![Run { text: "Capt".into(), number: 0 }],
            spoiler: false,
        };
        let picture = Block { id: BlockId("img".into()), kind: Kind::Media(image) };
        for (block, id) in [(table(), "dp"), (picture, "img")] {
            let view = editor(vec![paragraph("a", "Top"), block]);
            let end = view.snap(view.document.size(), false);
            let last = view.document.regions().pop().unwrap();
            assert!(view.renderable(end));
            assert!(end < view.document.size());
            assert_eq!(last.id.0, id);
            assert_eq!(end, last.start + last.length);
        }
    }

    #[test]
    fn word_steps_stop_at_word_and_block_boundaries() {
        for (blocks, steps) in [
            (vec![paragraph("a", "Hello World")], [(1, 6), (6, 12), (9, 7), (7, 1)]),
            (vec![paragraph("a", "Hello"), paragraph("b", "World")], [(3, 6), (6, 13), (10, 8), (8, 1)]),
        ] {
            let mut view = editor(blocks);
            for (at, expected) in steps {
                view.execute(Command::Select { anchor: at, head: at });
                let movement = if at < expected { Movement::WordRight } else { Movement::WordLeft };
                view.execute(Command::Move { movement, extending: false });
                assert_eq!(view.selection(), (expected, expected));
            }
        }
        let mut view = editor(vec![paragraph("a", "Hello World")]);
        view.execute(Command::SelectWord { at: 9 });
        assert_eq!(view.selection(), (7, 12));
    }

    #[test]
    fn word_steps_do_not_join_cells_or_stop_between_them() {
        let mut view = editor(vec![table()]);
        view.execute(Command::Select { anchor: 5, head: 5 });
        view.execute(Command::Move { movement: Movement::WordRight, extending: false });
        assert_eq!(view.selection(), (7, 7));

        let mut view = editor(vec![paragraph("a", "Hello"), table(), paragraph("b", "End word here")]);
        for at in 0..=view.document.size() {
            for movement in [Movement::WordRight, Movement::WordLeft] {
                view.execute(Command::Select { anchor: at, head: at });
                view.execute(Command::Move { movement, extending: false });
                assert!(view.renderable(view.head), "{movement:?} from {at}");
                assert!(view.document.locate(view.head).is_some());
            }
        }
    }
}
