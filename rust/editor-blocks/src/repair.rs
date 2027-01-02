//! What the app hands over is made whole before the editor relies on it: the editor's code trusts that each
//! tile of a group has its spoiler flag, that each row of a table fills its columns and that ids differ.

use std::collections::HashSet;

use crate::runs::join;
use crate::{Alignment, Block, BlockId, Cell, Kind, Paragraph, Run, Table, VerticalAlignment};

const MOST_IN_A_GROUP: usize = 10;
const DEEPEST_QUOTE: usize = 16;
const DEEPEST_LIST: u32 = 8;

/// The ids already taken, and the count the new ones go on from.
pub(crate) struct Mend<'a> {
    taken: HashSet<BlockId>,
    made: &'a mut u64,
    /// The number of an empty paragraph.
    number: u32,
}

impl<'a> Mend<'a> {
    pub(crate) fn new(made: &'a mut u64, number: u32) -> Self {
        Self { taken: HashSet::new(), made, number }
    }

    fn fresh(&mut self) -> BlockId {
        loop {
            *self.made += 1;
            let id = BlockId(format!("new{}", self.made));
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }

    fn claim(&mut self, id: &mut BlockId) {
        if !self.taken.insert(id.clone()) {
            *id = self.fresh();
        }
    }

    fn paragraph(&mut self) -> Block {
        let runs = join([Run { text: String::new(), number: self.number }]);
        Block { id: self.fresh(), kind: Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }) }
    }

    pub(crate) fn document(&mut self, blocks: &mut Vec<Block>) {
        self.blocks(blocks, 0);
        if blocks.is_empty() {
            blocks.push(self.paragraph());
        }
    }

    fn blocks(&mut self, blocks: &mut Vec<Block>, depth: usize) {
        for mut block in std::mem::take(blocks) {
            match block.kind {
                // A quote in too many quotes gives its blocks to the one around it.
                Kind::Quote { children, .. } | Kind::Details { children, .. } if depth >= DEEPEST_QUOTE => {
                    let mut children = children;
                    self.blocks(&mut children, depth);
                    blocks.append(&mut children);
                }
                _ => {
                    self.claim(&mut block.id);
                    self.block(&mut block, depth);
                    blocks.push(block);
                }
            }
        }
    }

    fn block(&mut self, block: &mut Block, depth: usize) {
        match &mut block.kind {
            Kind::Paragraph(paragraph) => {
                if let Some(list) = &mut paragraph.list {
                    list.level = list.level.min(DEEPEST_LIST);
                }
            }
            Kind::Code { language, .. } => {
                if language.as_deref() == Some("") {
                    *language = None;
                }
            }
            Kind::Quote { children, .. } => {
                children.retain(|block| !matches!(block.kind, Kind::Media(_) | Kind::Group(_)));
                self.blocks(children, depth + 1);
                if depth + 1 >= DEEPEST_QUOTE {
                    children.retain(|block| !matches!(block.kind, Kind::Media(_) | Kind::Group(_)));
                }
                if children.is_empty() {
                    children.push(self.paragraph());
                }
            }
            Kind::Details { children, .. } => self.blocks(children, depth + 1),
            Kind::Group(group) => {
                group.media_ids.truncate(MOST_IN_A_GROUP);
                group.spoilers.resize(group.media_ids.len(), false);
                if group.media_ids.is_empty() {
                    let runs = std::mem::take(&mut group.caption);
                    block.kind = Kind::Paragraph(Paragraph { runs, ..Paragraph::default() });
                }
            }
            Kind::Table(table) => {
                if table.column_widths.is_empty() {
                    let widest = table.rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
                    table.column_widths = vec![120.; widest];
                }
                if table.column_widths.is_empty() || table.rows.is_empty() {
                    block.kind = Kind::Paragraph(Paragraph::default());
                } else {
                    self.table(table);
                }
            }
            _ => {}
        }
    }

    /// Every place of the grid is covered by one cell, and every cell holds paragraphs.
    fn table(&mut self, table: &mut Table) {
        let (rows, columns) = (table.rows.len(), table.column_widths.len());
        let mut covered = vec![false; rows * columns];
        for (at, row) in table.rows.iter_mut().enumerate() {
            self.claim(&mut row.id);
            let mut column = 0;
            let mut cells = Vec::new();
            for mut cell in std::mem::take(&mut row.cells) {
                while column < columns && covered[at * columns + column] {
                    column += 1;
                }
                if column >= columns {
                    break;
                }
                let free = (column..columns).take_while(|across| !covered[at * columns + across]).count();
                cell.column_span = (cell.column_span.max(1) as usize).min(free) as u32;
                cell.row_span = (cell.row_span.max(1) as usize).min(rows - at) as u32;
                for down in at..at + cell.row_span as usize {
                    for across in column..column + cell.column_span as usize {
                        covered[down * columns + across] = true;
                    }
                }
                column += cell.column_span as usize;
                self.cell(&mut cell);
                cells.push(cell);
            }
            for column in 0..columns {
                if !covered[at * columns + column] {
                    covered[at * columns + column] = true;
                    let mut cell = Cell {
                        id: self.fresh(),
                        blocks: Vec::new(),
                        background: None,
                        alignment: Alignment::Center,
                        vertical_alignment: VerticalAlignment::Top,
                        header: false,
                        column_span: 1,
                        row_span: 1,
                    };
                    cell.blocks.push(self.paragraph());
                    cells.push(cell);
                }
            }
            row.cells = cells;
        }
    }

    fn cell(&mut self, cell: &mut Cell) {
        self.claim(&mut cell.id);
        cell.blocks.retain(|block| matches!(block.kind, Kind::Paragraph(_)));
        self.blocks(&mut cell.blocks, 0);
        if cell.blocks.is_empty() {
            cell.blocks.push(self.paragraph());
        }
    }
}
