//! Rows, columns and cells of a table, and the selection of whole rows or columns, as `DocumentEditor+Tables`
//! and `TableBlock+Editing` of the Swift editor have them. A table edit applies at the caret, and to a selection
//! of rows or columns when there is one.

use std::ops::Range;

use crate::editor::Joins;
use crate::positions::length;
use crate::runs::slice;
use crate::tree::Stack;
use crate::{Alignment, Block, BlockId, Cell, Color, Editor, Kind, Paragraph, Row, Table, VerticalAlignment};

/// Whole rows or whole columns of one table, both ends counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableSelection {
    pub table: BlockId,
    pub columns: bool,
    pub first: usize,
    pub last: usize,
}

/// The commands of the table's own menu. Each needs a selection of rows or columns and drops it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAction {
    AddRowAbove,
    AddRowBelow,
    DeleteRows,
    AddColumnLeft,
    AddColumnRight,
    DeleteColumns,
    Align(Alignment),
    ToggleBordered,
    ToggleCompact,
}

const NEW_COLUMN: f64 = 100.;
const MOST_ROWS: usize = 200;
const MOST_COLUMNS: usize = 50;
const DEFAULT_COLUMN: f64 = 120.;
const MIN_COLUMN_WIDTH: f64 = 110.;
const REVEAL_MARGIN: f64 = 16.;

pub struct TableColumns {
    edges: Vec<f64>,
    width: f64,
    max_scroll_x: f64,
    scroll_x: f64,
}

impl Table {
    pub fn layout_columns(&self, width: f64, scroll_x: f64) -> TableColumns {
        let width = width.max(1.);
        let border = if self.bordered { 1. } else { 0. };
        let count = self.column_widths.len();
        let available = (width - border * (count + 1) as f64).max(count as f64);
        let total = self.column_widths.iter().sum::<f64>();
        let mut edges = Vec::with_capacity(count + 1);
        let mut x = border;
        edges.push(x);
        for &weight in &self.column_widths {
            let column = if total > 0. { weight * (available / total) } else { available / count as f64 };
            x += column.max(MIN_COLUMN_WIDTH) + border;
            edges.push(x);
        }
        let max_scroll_x = (x - width).max(0.);
        TableColumns { edges, width, max_scroll_x, scroll_x: scroll_x.max(0.).min(max_scroll_x) }
    }
}

impl TableColumns {
    pub fn scroll_x(&self) -> f64 {
        self.scroll_x
    }

    pub fn column_range(&self, column: usize) -> Option<Range<f64>> {
        let &[left, right, ..] = self.edges.get(column..)? else { return None };
        let border = self.edges[0];
        Some(left - self.scroll_x..right - border - self.scroll_x)
    }

    pub fn column_at(&self, x: f64) -> Option<usize> {
        let (&border, ends) = self.edges.split_first()?;
        let last = ends.len().checked_sub(1)?;
        let hit = ends.partition_point(|end| end - border / 2. <= x + self.scroll_x);
        Some(hit.min(last))
    }

    pub fn wheel(&mut self, delta_x: f64, delta_y: f64) -> bool {
        if self.max_scroll_x > 0. && delta_x.abs() > delta_y.abs() {
            self.scroll_x = (self.scroll_x - delta_x).clamp(0., self.max_scroll_x);
            return true;
        }
        false
    }

    pub fn reveal(&mut self, column: usize) -> bool {
        let Some(&[left, right, ..]) = self.edges.get(column..) else { return false };
        let target = if left - REVEAL_MARGIN < self.scroll_x {
            left - REVEAL_MARGIN
        } else if right + REVEAL_MARGIN > self.scroll_x + self.width {
            right + REVEAL_MARGIN - self.width
        } else {
            return false;
        };
        let before = self.scroll_x;
        self.scroll_x = target.clamp(0., self.max_scroll_x);
        self.scroll_x != before
    }
}

struct Anchor {
    row: usize,
    column: usize,
    column_span: usize,
    row_span: usize,
    /// Where the cell is declared: its row and its index in that row.
    at: (usize, usize),
}

#[derive(Clone, Copy)]
pub(crate) struct ClippedCell {
    pub(crate) source: (usize, usize),
    pub(crate) row_span: u32,
    pub(crate) column_span: u32,
}

/// Which cell covers each slot of a table whose cells may span rows and columns.
pub(crate) struct Map {
    rows: usize,
    columns: usize,
    anchors: Vec<Anchor>,
    owners: Vec<Option<usize>>,
}

impl Map {
    pub(crate) fn new(table: &Table) -> Self {
        let (rows, columns) = (table.rows.len(), table.column_widths.len());
        let mut owners = vec![None; rows * columns];
        let mut anchors: Vec<Anchor> = Vec::new();
        for (row, cells) in table.rows.iter().enumerate() {
            let mut column = 0;
            for (index, cell) in cells.cells.iter().enumerate() {
                while column < columns && owners[row * columns + column].is_some() {
                    column += 1;
                }
                if column >= columns {
                    continue;
                }
                let column_span = (cell.column_span.max(1) as usize).min(columns - column);
                let row_span = (cell.row_span.max(1) as usize).min(rows - row);
                for down in row..row + row_span {
                    for across in column..column + column_span {
                        owners[down * columns + across] = Some(anchors.len());
                    }
                }
                anchors.push(Anchor { row, column, column_span, row_span, at: (row, index) });
                column += column_span;
            }
        }
        Self { rows, columns, anchors, owners }
    }

    fn anchor(&self, row: usize, column: usize) -> Option<&Anchor> {
        if row >= self.rows || column >= self.columns {
            return None;
        }
        self.owners[row * self.columns + column].map(|index| &self.anchors[index])
    }

    /// The index in `row` of a cell that starts at `column`.
    fn declaration(&self, row: usize, column: usize) -> usize {
        self.anchors.iter().filter(|anchor| anchor.row == row && anchor.column < column).count()
    }

    fn column_of(&self, row: usize, index: usize) -> usize {
        self.anchors.iter().find(|anchor| anchor.at == (row, index)).map_or(index, |anchor| anchor.column)
    }

    fn covering(&self, mut wanted: impl FnMut(&Anchor) -> bool) -> impl Iterator<Item = &Anchor> {
        self.anchors.iter().filter(move |anchor| wanted(anchor))
    }

    pub(crate) fn clip_rows(
        &self,
        rows: std::ops::RangeInclusive<usize>,
        columns: std::ops::RangeInclusive<usize>,
    ) -> Vec<Vec<ClippedCell>> {
        let (&first_row, &last_row) = (rows.start(), rows.end());
        let (&first_col, &last_col) = (columns.start(), columns.end());
        let mut clipped: Vec<Vec<(usize, ClippedCell)>> = vec![Vec::new(); last_row - first_row + 1];
        for anchor in &self.anchors {
            let row_start = anchor.row.max(first_row);
            let row_end = (anchor.row + anchor.row_span).min(last_row + 1);
            let col_start = anchor.column.max(first_col);
            let col_end = (anchor.column + anchor.column_span).min(last_col + 1);
            if row_start < row_end && col_start < col_end {
                clipped[row_start - first_row].push((
                    col_start,
                    ClippedCell {
                        source: anchor.at,
                        row_span: (row_end - row_start) as u32,
                        column_span: (col_end - col_start) as u32,
                    },
                ));
            }
        }
        clipped
            .into_iter()
            .map(|mut row| {
                row.sort_unstable_by_key(|(column, _)| *column);
                row.into_iter().map(|(_, cell)| cell).collect()
            })
            .collect()
    }
}

fn cell_at(table: &Table, row: usize, visual: usize) -> (usize, usize) {
    let row = row.min(table.rows.len().saturating_sub(1));
    let column = visual.min(table.column_widths.len().saturating_sub(1));
    Map::new(table).anchor(row, column).map_or((row, column), |anchor| anchor.at)
}

fn header(row: &Row) -> bool {
    !row.cells.is_empty() && row.cells.iter().all(|cell| cell.header)
}

impl Editor {
    fn empty_cell(&mut self, header: bool) -> Cell {
        let id = self.new_id();
        let paragraph = Block { id: self.new_id(), kind: Kind::Paragraph(Paragraph::default()) };
        Cell {
            id,
            blocks: vec![paragraph],
            background: None,
            alignment: Alignment::Center,
            vertical_alignment: VerticalAlignment::Top,
            header,
            column_span: 1,
            row_span: 1,
        }
    }

    fn insert_row(&mut self, table: &mut Table, at: usize) {
        let map = Map::new(table);
        let at = at.min(table.rows.len());
        for anchor in map.covering(|anchor| anchor.row < at && at < anchor.row + anchor.row_span) {
            table.rows[anchor.at.0].cells[anchor.at.1].row_span += 1;
        }
        let mut cells = Vec::new();
        for column in 0..map.columns {
            if at >= map.rows || map.anchor(at, column).is_some_and(|anchor| anchor.row == at) {
                cells.push(self.empty_cell(false));
            }
        }
        table.rows.insert(at, Row { id: self.new_id(), height: None, cells });
    }

    fn insert_column(&mut self, table: &mut Table, at: usize, width: f64) {
        let map = Map::new(table);
        let at = at.min(table.column_widths.len());
        table.column_widths.insert(at, width);
        for anchor in map.covering(|anchor| anchor.column < at && at < anchor.column + anchor.column_span) {
            table.rows[anchor.at.0].cells[anchor.at.1].column_span += 1;
        }
        for row in 0..table.rows.len() {
            if at >= map.columns || map.anchor(row, at).is_some_and(|anchor| anchor.column == at) {
                let cell = self.empty_cell(header(&table.rows[row]));
                let index = map.declaration(row, at).min(table.rows[row].cells.len());
                table.rows[row].cells.insert(index, cell);
            }
        }
    }

    /// The top-level table the caret is in, with the row and column of its cell.
    pub(crate) fn active_table(&self) -> Option<(usize, usize, usize)> {
        let (index, start, block) = self.document.top(self.head)?;
        let Kind::Table(table) = &block.kind else { return None };
        for (row, cells) in table.rows.iter().enumerate() {
            for column in 0..cells.cells.len() {
                if self.document.cell_contains(start, table, row, column, self.head) {
                    return Some((index, row, column));
                }
            }
        }
        None
    }

    fn table_at(&self, index: usize) -> Option<&Table> {
        match &self.document.blocks.get(index)?.kind {
            Kind::Table(table) => Some(table),
            _ => None,
        }
    }

    fn structural(&self, columns: bool) -> Option<(usize, usize)> {
        let selection = self.table_selection.as_ref().filter(|selection| selection.columns == columns)?;
        Some((selection.first, selection.last))
    }

    pub(crate) fn caret_to_cell(&mut self, index: usize, row: usize, column: usize) {
        let Some((start, _)) = self.document.starts_of(&Stack::new(), index) else { return };
        let Some(table) = self.table_at(index) else { return };
        let row = row.min(table.rows.len().saturating_sub(1));
        let column = column.min(table.column_widths.len().saturating_sub(1));
        // A row under or beside spanning cells declares fewer cells than the table has columns.
        let column = column.min(table.rows.get(row).map_or(0, |row| row.cells.len().saturating_sub(1)));
        let position = self.document.cell_start(start, table, row, column);
        self.place(position.unwrap_or_else(|| self.head.min(self.document.size())));
    }

    /// One undo step that changes the table at the caret and puts the caret into the cell the change names.
    fn edit_table(&mut self, edit: impl FnOnce(&mut Self, &mut Table, &mut (usize, usize))) {
        let Some((index, row, column)) = self.active_table() else { return };
        self.editing(Joins::Nothing, false, |editor| {
            let Some(mut table) = editor.table_at(index).cloned() else { return };
            let mut caret = (row, column);
            edit(editor, &mut table, &mut caret);
            editor.document.blocks[index].kind = Kind::Table(table);
            editor.caret_to_cell(index, caret.0, caret.1);
        });
    }

    pub(crate) fn insert_table_row(&mut self, above: bool) {
        self.edit_table(|editor, table, caret| {
            let visual = Map::new(table).column_of(caret.0, caret.1);
            let (first, last) = editor.structural(false).unwrap_or((caret.0, caret.0));
            let row = if above { first.max(1) } else { last + 1 };
            editor.insert_row(table, row);
            *caret = cell_at(table, row, visual);
        });
    }

    pub(crate) fn insert_table_column(&mut self, left: bool) {
        self.edit_table(|editor, table, caret| {
            let (first, last) = editor.structural(true).unwrap_or_else(|| {
                let column = Map::new(table).column_of(caret.0, caret.1);
                (column, column)
            });
            let visual = if left { first } else { last + 1 };
            let width = match table.column_widths.len() {
                0 => DEFAULT_COLUMN,
                count => table.column_widths.iter().sum::<f64>() / count as f64,
            };
            editor.insert_column(table, visual, width);
            *caret = cell_at(table, caret.0, visual);
        });
    }

    pub(crate) fn delete_table_selection(&mut self, columns: bool) {
        let Some((index, row, column)) = self.active_table() else { return };
        let Some(table) = self.table_at(index) else { return };
        let selection = self.structural(columns);
        let visual = Map::new(table).column_of(row, column);
        let (first, last) = selection.unwrap_or_else(|| {
            let current = if columns { visual } else { row };
            (current, current)
        });
        let count = if columns { table.column_widths.len() } else { table.rows.len() };
        let drops_table = first == 0 && last + 1 >= count;
        if columns && drops_table && selection.is_none() {
            return;
        }
        let mut table = table.clone();
        self.editing(Joins::Nothing, false, |editor| {
            if drops_table {
                editor.delete_table(index);
                return;
            }
            if columns {
                for column in (first..=last.min(count - 1)).rev() {
                    if table.column_widths.len() > 1 {
                        remove_column(&mut table, column);
                    }
                }
            } else {
                for row in (first..=last.min(count - 1)).rev() {
                    if table.rows.len() > 1 {
                        remove_row(&mut table, row);
                    }
                }
                if let Some(top) = table.rows.first_mut()
                    && !header(top)
                {
                    top.cells.iter_mut().for_each(|cell| cell.header = true);
                }
            }
            let target = if columns { cell_at(&table, row, first) } else { cell_at(&table, first, visual) };
            editor.document.blocks[index].kind = Kind::Table(table);
            editor.caret_to_cell(index, target.0, target.1);
        });
        self.table_selection = None;
    }

    fn delete_table(&mut self, index: usize) {
        self.document.blocks.remove(index);
        if self.document.blocks.is_empty() {
            let body = self.body_paragraph("");
            self.document.blocks.push(body);
        }
        let next = index.min(self.document.blocks.len() - 1);
        if let Some((_, target)) = self.document.starts_of(&Stack::new(), next) {
            let caret = self.snap(target, true);
            self.place(caret);
        }
    }

    pub(crate) fn toggle_table_bordered(&mut self) {
        self.edit_table(|_, table, _| table.bordered = !table.bordered);
    }

    pub(crate) fn toggle_table_compact(&mut self) {
        self.edit_table(|_, table, _| table.compact = !table.compact);
    }

    /// The rows and columns between the two ends of the selection, when both are in cells of the table.
    fn selected_cells(&self) -> Option<((usize, usize), (usize, usize))> {
        let (_, start, block) = self.document.top(self.head)?;
        let Kind::Table(table) = &block.kind else { return None };
        let cell_of = |position| {
            table.rows.iter().enumerate().find_map(|(row, cells)| {
                (0..cells.cells.len())
                    .find(|&column| self.document.cell_contains(start, table, row, column, position))
                    .map(|column| (row, column))
            })
        };
        let (from, to) = (cell_of(self.from())?, cell_of(self.to())?);
        Some((from, to))
    }

    pub(crate) fn set_column_alignment(&mut self, alignment: Alignment) {
        let selected = self.selected_cells();
        self.edit_table(|editor, table, caret| {
            let map = Map::new(table);
            let (first, last) = if let Some(columns) = editor.structural(true) {
                columns
            } else if let Some((from, to)) = selected {
                let (a, b) = (map.column_of(from.0, from.1), map.column_of(to.0, to.1));
                (a.min(b), a.max(b))
            } else {
                let column = map.column_of(caret.0, caret.1);
                (column, column)
            };
            for anchor in &map.anchors {
                if anchor.column <= last && anchor.column + anchor.column_span > first {
                    table.rows[anchor.at.0].cells[anchor.at.1].alignment = alignment;
                }
            }
        });
    }

    pub(crate) fn set_cell_background(&mut self, color: Option<Color>) {
        let selected = self.selected_cells();
        self.edit_table(|editor, table, caret| {
            let map = Map::new(table);
            let all = (0, usize::MAX);
            let (rows, columns) = match (editor.structural(false), editor.structural(true)) {
                (Some(rows), _) => (rows, all),
                (None, Some(columns)) => (all, columns),
                (None, None) => {
                    let (from, to) = selected.unwrap_or((*caret, *caret));
                    let (a, b) = (map.column_of(from.0, from.1), map.column_of(to.0, to.1));
                    ((from.0.min(to.0), from.0.max(to.0)), (a.min(b), a.max(b)))
                }
            };
            for anchor in &map.anchors {
                if (rows.0..=rows.1).contains(&anchor.row)
                    && anchor.column <= columns.1
                    && anchor.column + anchor.column_span > columns.0
                {
                    table.rows[anchor.at.0].cells[anchor.at.1].background = color;
                }
            }
        });
    }

    pub(crate) fn insert_table(&mut self, rows: usize, columns: usize) {
        let paragraph_at = |editor: &Self| {
            let spot = editor.document.resolve(editor.head)?;
            matches!(editor.document.at(&spot).kind, Kind::Paragraph(_)).then_some((spot.index, spot.local))
        };
        if self.document.blocks.is_empty() || self.document.inside_table(self.head) || paragraph_at(self).is_none() {
            return;
        }
        self.editing(Joins::Nothing, true, |editor| {
            let Some((index, offset)) = paragraph_at(editor) else { return };
            let (rows, columns) = (rows.clamp(1, MOST_ROWS), columns.clamp(1, MOST_COLUMNS));
            let id = editor.new_id();
            let rows = (0..rows)
                .map(|row| {
                    let cells = (0..columns).map(|_| editor.empty_cell(row == 0)).collect();
                    Row { id: editor.new_id(), height: None, cells }
                })
                .collect();
            let table = Table { column_widths: vec![NEW_COLUMN; columns], rows, compact: true, bordered: true };
            let table = Block { id, kind: Kind::Table(table) };
            let at = editor.insert_between(index, offset, table);
            editor.caret_to_cell(at, 0, 0);
        });
    }

    /// Puts a block at `offset` of the top-level paragraph at `index`: in its middle the paragraph is split.
    fn insert_between(&mut self, index: usize, offset: usize, block: Block) -> usize {
        if let Kind::Paragraph(paragraph) = &self.document.blocks[index].kind
            && offset > 0
            && offset < length(&paragraph.runs)
        {
            let paragraph = paragraph.clone();
            let upper = Paragraph { runs: slice(&paragraph.runs, 0, offset), ..paragraph.clone() };
            let lower = Paragraph { runs: slice(&paragraph.runs, offset, length(&paragraph.runs)), ..paragraph };
            let lower = Block { id: self.new_id(), kind: Kind::Paragraph(lower) };
            self.document.blocks[index].kind = Kind::Paragraph(upper);
            self.document.blocks.splice(index + 1..index + 1, [block, lower]);
            return index + 1;
        }
        let at = if offset == 0 { index } else { index + 1 };
        self.document.blocks.insert(at, block);
        at
    }

    pub(crate) fn select_table(&mut self, table: BlockId, columns: bool, first: usize, last: usize) {
        let Some(index) = self.document.blocks.iter().position(|block| block.id == table) else { return };
        let cell = |first: usize| if columns { (0, first) } else { (first, 0) };
        let Some((start, _)) = self.document.starts_of(&Stack::new(), index) else { return };
        let Some(model) = self.table_at(index) else { return };
        let count = if columns { model.column_widths.len() } else { model.rows.len() };
        let Some(most) = count.checked_sub(1) else { return };
        let (first, last) = (first.min(most), last.min(most));
        let (row, column) = if columns {
            let map = Map::new(model);
            map.anchor(0, first).map_or((0, first), |anchor| anchor.at)
        } else {
            cell(first)
        };
        let Some(position) = self.document.cell_start(start, model, row, column) else { return };
        self.set_caret(position);
        if self.active_table().is_none() {
            return;
        }
        self.table_selection = Some(TableSelection { table, columns, first, last: last.max(first) });
    }

    pub(crate) fn table_menu(&mut self, action: TableAction) {
        let active = self.active_table().map(|(index, ..)| &self.document.blocks[index].id);
        if self.table_selection.as_ref().map(|selection| &selection.table) != active || active.is_none() {
            return;
        }
        match action {
            TableAction::AddRowAbove => self.insert_table_row(true),
            TableAction::AddRowBelow => self.insert_table_row(false),
            TableAction::DeleteRows => self.delete_table_selection(false),
            TableAction::AddColumnLeft => self.insert_table_column(true),
            TableAction::AddColumnRight => self.insert_table_column(false),
            TableAction::DeleteColumns => self.delete_table_selection(true),
            TableAction::Align(alignment) => self.set_column_alignment(alignment),
            TableAction::ToggleBordered => self.toggle_table_bordered(),
            TableAction::ToggleCompact => self.toggle_table_compact(),
        }
        self.table_selection = None;
    }
}

/// Takes a column away: a cell that spans it gets narrower, a cell that only stands in it goes.
fn remove_column(table: &mut Table, column: usize) {
    let map = Map::new(table);
    table.column_widths.remove(column);
    let mut gone = Vec::new();
    for anchor in map.covering(|anchor| (anchor.column..anchor.column + anchor.column_span).contains(&column)) {
        if anchor.column_span > 1 {
            table.rows[anchor.at.0].cells[anchor.at.1].column_span -= 1;
        } else {
            gone.push(anchor.at);
        }
    }
    gone.sort_unstable();
    for (row, index) in gone.into_iter().rev() {
        table.rows[row].cells.remove(index);
    }
}

fn remove_row(table: &mut Table, row: usize) {
    let map = Map::new(table);
    let mut moved = Vec::new();
    for anchor in map.covering(|anchor| (anchor.row..anchor.row + anchor.row_span).contains(&row)) {
        if anchor.row < row {
            table.rows[anchor.at.0].cells[anchor.at.1].row_span = (anchor.row_span - 1) as u32;
        } else if anchor.row_span > 1 {
            moved.push((anchor.column, anchor.at.1, (anchor.row_span - 1) as u32));
        }
    }
    let removed = table.rows.remove(row);
    if !moved.is_empty() {
        let mut removed: Vec<Option<Cell>> = removed.cells.into_iter().map(Some).collect();
        let mut existing: Vec<Option<Cell>> =
            std::mem::take(&mut table.rows[row].cells).into_iter().map(Some).collect();
        let mut cells = Vec::new();
        for anchor in map.anchors.iter().filter(|anchor| anchor.row == row + 1) {
            if let Some(cell) = existing.get_mut(anchor.at.1).and_then(Option::take) {
                cells.push((anchor.column, cell));
            }
        }
        for (column, index, span) in moved {
            if let Some(mut cell) = removed.get_mut(index).and_then(Option::take) {
                cell.row_span = span;
                cells.push((column, cell));
            }
        }
        cells.sort_unstable_by_key(|(column, _)| *column);
        table.rows[row].cells = cells.into_iter().map(|(_, cell)| cell).collect();
    }
}
