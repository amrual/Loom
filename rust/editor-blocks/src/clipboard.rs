//! Copy, cut and paste. The crate gives and takes blocks and plain text; reading and writing the clipboard,
//! and making new numbers for what is pasted, is the app's.

use crate::editor::Joins;
use crate::positions::length;
use crate::repair::Mend;
use crate::runs::{join, slice};
use crate::tables::{Map, TableSelection};
use crate::tree::{Stack, starts};
use crate::{Block, Editor, Field, Group, Kind, Media, Paragraph, Run, Table};

/// Whether pictures and other media may go to the clipboard. Only the app knows whether the chat is secret or
/// protects its content, so it has to say it at each copy and cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipMedia {
    #[default]
    Withheld,
    Allowed,
}

/// What goes to the clipboard: the plain text and, for another editor, the blocks. The selected part of a
/// caption whose media stays behind is a paragraph of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub text: String,
    pub blocks: Vec<Block>,
}

fn string(runs: &[Run]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// The text of pasted blocks, for a place that takes no blocks. A button's label is the app's, so a button
/// row gives none.
fn plain_text(blocks: &[Block]) -> String {
    let one = |block: &Block| match &block.kind {
        Kind::Paragraph(paragraph) => string(&paragraph.runs),
        Kind::Code { runs, .. } | Kind::PullQuote { runs, .. } => string(runs),
        Kind::Quote { children, .. } => plain_text(children),
        Kind::Table(table) => {
            let cell = |blocks: &[Block]| {
                let paragraphs = blocks.iter().filter_map(|block| match &block.kind {
                    Kind::Paragraph(paragraph) => Some(string(&paragraph.runs)),
                    _ => None,
                });
                paragraphs.collect::<Vec<_>>().join(" ")
            };
            let rows = table
                .rows
                .iter()
                .map(|row| row.cells.iter().map(|one| cell(&one.blocks)).collect::<Vec<_>>().join("\t"));
            rows.collect::<Vec<_>>().join("\n")
        }
        Kind::Media(media) => string(&media.caption),
        Kind::Group(group) => string(&group.caption),
        _ => String::new(),
    };
    blocks.iter().map(one).collect::<Vec<_>>().join("\n")
}

/// A media block the app no longer has is left out and its caption stays as text; a group keeps what is left.
fn still_there(block: Block, present: &[String]) -> Option<Block> {
    let has = |id: &String| present.contains(id);
    let (caption, kind) = match block.kind {
        Kind::Media(media) if !has(&media.media_id) => (media.caption, None),
        Kind::Group(mut group) => {
            let mut spoilers = group.spoilers.iter();
            let kept = group.media_ids.iter().map(|id| (spoilers.next() == Some(&true), has(id)));
            let kept: Vec<(bool, bool)> = kept.collect();
            group.spoilers = kept.iter().filter(|(_, there)| *there).map(|(spoiler, _)| *spoiler).collect();
            group.media_ids.retain(|id| has(id));
            match group.media_ids.is_empty() {
                true => (group.caption, None),
                false => (Vec::new(), Some(Kind::Group(group))),
            }
        }
        kind => (Vec::new(), Some(kind)),
    };
    let text = || (!caption.is_empty()).then(|| Kind::Paragraph(Paragraph { runs: caption, ..Paragraph::default() }));
    Some(Block { kind: kind.or_else(text)?, id: block.id })
}

fn media_ids(blocks: &[Block], found: &mut Vec<String>) {
    for block in blocks {
        match &block.kind {
            Kind::Media(media) => found.push(media.media_id.clone()),
            Kind::Group(group) => found.extend(group.media_ids.iter().cloned()),
            Kind::Quote { children, .. } | Kind::Details { children, .. } => media_ids(children, found),
            _ => {}
        }
    }
}

/// The media of the blocks that lie whole between two places.
fn covered_media(blocks: &[Block], base: usize, low: usize, high: usize, found: &mut Vec<String>) {
    for (node, block) in starts(blocks, base) {
        if low <= node && high >= block.text_start(node) + block.text_length() {
            media_ids(std::slice::from_ref(block), found);
        } else if let Kind::Quote { children, .. } | Kind::Details { children, .. } = &block.kind {
            covered_media(children, node, low, high, found);
        }
    }
}

/// Quotes taken off: their blocks in their place.
fn unquoted(blocks: &[Block]) -> Vec<Block> {
    blocks
        .iter()
        .flat_map(|block| match &block.kind {
            Kind::Quote { children, .. } => unquoted(children),
            _ => vec![block.clone()],
        })
        .collect()
}

fn selection_range(
    table: &Table,
    selection: &TableSelection,
) -> Option<(std::ops::RangeInclusive<usize>, std::ops::RangeInclusive<usize>)> {
    if table.rows.is_empty() || table.column_widths.is_empty() {
        return None;
    }
    if selection.columns {
        let last = selection.last.min(table.column_widths.len() - 1);
        (selection.first <= last).then_some((0..=table.rows.len() - 1, selection.first..=last))
    } else {
        let last = selection.last.min(table.rows.len() - 1);
        Some((selection.first.min(last)..=last, 0..=table.column_widths.len() - 1))
    }
}

impl Editor {
    /// What a copy puts on the clipboard; `None` leaves the clipboard as it is.
    pub fn copy(&mut self, media: ClipMedia) -> Option<Clip> {
        let (low, high) = self.selection_grapheme_range();
        let blocks = self.selected_fragment(low, high, media);
        if blocks.is_empty() && !self.has_selection() {
            return None;
        }
        let cells = if blocks.is_empty() { None } else { self.selected_cells_text() };
        let text = cells.unwrap_or_else(|| match self.has_selection() {
            true => self.text_between(&self.document.blocks, 0, low, high),
            false => plain_text(&blocks),
        });
        Some(Clip { text, blocks })
    }

    fn selected_fragment(&mut self, low: usize, high: usize, media: ClipMedia) -> Vec<Block> {
        if let Some(table) = self.selected_table() {
            return vec![table];
        }
        let in_author = self
            .document
            .text(low)
            .is_some_and(|(region, _)| region.field == Field::Author && high <= region.start + region.length);
        if low >= high || in_author {
            return Vec::new();
        }
        let blocks = self.document.blocks.clone();
        self.sliced(&blocks, 0, low, high, media)
    }

    /// The part of a stack between two places, as blocks of their own.
    fn sliced(&mut self, blocks: &[Block], base: usize, low: usize, high: usize, media: ClipMedia) -> Vec<Block> {
        let mut found = Vec::new();
        let (selected_low, selected_high) = (self.from(), self.to());
        for (node, block) in starts(blocks, base) {
            let start = block.text_start(node);
            let (lower, upper) = (low.max(start), high.min(start + block.text_length()));
            let covers_empty = block.text_length() == 0 && low <= start && start < high;
            let cut = |runs: &[Run]| slice(runs, lower.saturating_sub(start), upper.saturating_sub(start));
            // A media block goes when the selection covers all of it, or is the block itself.
            let whole = selected_low <= node && selected_high >= start + block.text_length();
            let chosen = selected_low == node && selected_high <= start;
            match &block.kind {
                Kind::Media(_) | Kind::Group(_) if media == ClipMedia::Allowed && (whole || chosen) => {
                    let mut taken = block.clone();
                    self.renew(&mut taken);
                    found.push(taken);
                }
                Kind::Media(Media { caption, .. }) | Kind::Group(Group { caption, .. }) if lower < upper => {
                    let kind = Kind::Paragraph(Paragraph { runs: cut(caption), ..Paragraph::default() });
                    found.push(Block { id: self.new_id(), kind });
                }
                Kind::Paragraph(paragraph) if lower < upper || covers_empty => {
                    let kind = Kind::Paragraph(Paragraph { runs: cut(&paragraph.runs), ..paragraph.clone() });
                    found.push(Block { id: self.new_id(), kind });
                }
                Kind::Table(_) => {
                    let mut texts = Vec::new();
                    block.texts(node, &mut texts);
                    if texts.iter().any(|text| text.start.max(low) < (text.start + text.length).min(high)) {
                        found.push(block.clone());
                    }
                }
                Kind::Code { language, runs } if lower < upper => {
                    let run = Run { text: string(&cut(runs)), number: self.numbers.empty.code };
                    let kind = Kind::Code { language: language.clone(), runs: vec![run] };
                    found.push(Block { id: self.new_id(), kind });
                }
                Kind::PullQuote { runs, author } => {
                    let written = node + length(runs) + 2;
                    let author =
                        slice(author, low.saturating_sub(written), high.saturating_sub(written).min(length(author)));
                    let shown = length(runs) > 0 || block.node_size() > 2;
                    let author = if shown { author } else { Vec::new() };
                    if lower < upper || covers_empty {
                        let runs = slice(runs, low.saturating_sub(node), high.saturating_sub(node).min(length(runs)));
                        found.push(Block { id: self.new_id(), kind: Kind::PullQuote { runs, author } });
                    } else if !author.is_empty() {
                        let kind = Kind::Paragraph(Paragraph { runs: author, ..Paragraph::default() });
                        found.push(Block { id: self.new_id(), kind });
                    }
                }
                Kind::Quote { collapsed: true, .. }
                    if selected_low <= node && selected_high >= node + block.node_size() =>
                {
                    let mut quote = block.clone();
                    self.renew(&mut quote);
                    found.push(quote);
                }
                Kind::Quote { children, collapsed: false } => {
                    let children = self.sliced(children, node, low, high, media);
                    if !children.is_empty() {
                        let kind = Kind::Quote { children, collapsed: false };
                        found.push(Block { id: self.new_id(), kind });
                    }
                }
                Kind::Buttons { .. } if selected_low <= node && selected_high >= node + block.node_size() - 2 => {
                    let mut row = block.clone();
                    self.renew(&mut row);
                    found.push(row);
                }
                _ => {}
            }
        }
        found
    }

    /// The rows or columns that are selected, as a table of their own.
    fn selected_table(&mut self) -> Option<Block> {
        let selection = self.table_selection.clone()?;
        let (index, ..) = self.active_table()?;
        let block = &self.document.blocks[index];
        let Kind::Table(table) = &block.kind else { return None };
        if block.id != selection.table {
            return None;
        }
        let (rows, columns) = selection_range(table, &selection)?;
        let clipped = Map::new(table).clip_rows(rows.clone(), columns.clone());
        let mut selected = table.clone();
        selected.column_widths = table.column_widths[columns].to_vec();
        selected.rows = table.rows[rows]
            .iter()
            .zip(clipped)
            .map(|(row, cells)| {
                let mut row = row.clone();
                row.cells = cells
                    .into_iter()
                    .map(|clipped| {
                        let mut cell = table.rows[clipped.source.0].cells[clipped.source.1].clone();
                        cell.row_span = clipped.row_span;
                        cell.column_span = clipped.column_span;
                        cell
                    })
                    .collect();
                row
            })
            .collect();
        let mut table = Block { id: block.id.clone(), kind: Kind::Table(selected) };
        self.renew(&mut table);
        Some(table)
    }

    fn selected_cells_text(&self) -> Option<String> {
        let selection = self.table_selection.as_ref()?;
        let (index, ..) = self.active_table()?;
        let block = &self.document.blocks[index];
        let Kind::Table(table) = &block.kind else { return None };
        if block.id != selection.table {
            return None;
        }
        let (rows, columns) = selection_range(table, selection)?;
        let clipped = Map::new(table).clip_rows(rows, columns);
        let rows = clipped.into_iter().map(|row| {
            let texts = row.into_iter().map(|clipped| {
                let cell = &table.rows[clipped.source.0].cells[clipped.source.1];
                let paragraphs = cell.blocks.iter().filter_map(|block| match &block.kind {
                    Kind::Paragraph(paragraph) => Some(string(&paragraph.runs)),
                    _ => None,
                });
                paragraphs.collect::<Vec<_>>().join("\n")
            });
            texts.collect::<Vec<_>>().join("\t")
        });
        Some(rows.collect::<Vec<_>>().join("\n"))
    }

    /// The plain text between two places: cells of a row are apart by tabs.
    fn text_between(&self, blocks: &[Block], base: usize, low: usize, high: usize) -> String {
        let pieces = |node: usize, block: &Block, empty_counts: bool| {
            let mut texts = Vec::new();
            block.texts(node, &mut texts);
            let found = texts.into_iter().filter_map(|text| {
                let (lower, upper) = (text.start.max(low), (text.start + text.length).min(high));
                if lower < upper {
                    let units: Vec<u16> = self.text_of(&text).encode_utf16().collect();
                    return Some(String::from_utf16_lossy(&units[lower - text.start..upper - text.start]));
                }
                (empty_counts && text.length == 0 && low <= text.start && text.start <= high).then(String::new)
            });
            found.collect::<Vec<_>>()
        };
        let mut found = Vec::new();
        for (node, block) in starts(blocks, base) {
            if node > high || low >= node + block.node_size() {
                continue;
            }
            match &block.kind {
                Kind::Table(table) => found.push(self.table_text(node, table, &pieces)),
                Kind::Quote { children, collapsed: false } => {
                    found.push(self.text_between(children, node, low, high));
                }
                kind => {
                    let texts = pieces(node, block, false);
                    if !texts.is_empty() || matches!(kind, Kind::Paragraph(_)) {
                        found.push(texts.join("\n"));
                    }
                }
            }
        }
        found.join("\n")
    }

    fn table_text(&self, node: usize, table: &Table, pieces: &dyn Fn(usize, &Block, bool) -> Vec<String>) -> String {
        let mut rows = Vec::new();
        for (row, cells) in table.rows.iter().enumerate() {
            let mut found = Vec::new();
            for (column, cell) in cells.cells.iter().enumerate() {
                let Some(start) = self.document.cell_start(node, table, row, column) else { continue };
                let texts: Vec<String> =
                    starts(&cell.blocks, start - 1).flat_map(|(at, block)| pieces(at, block, true)).collect();
                if !texts.is_empty() {
                    found.push(texts.join("\n"));
                }
            }
            if !found.is_empty() {
                rows.push(found.join("\t"));
            }
        }
        rows.join("\n")
    }

    /// New ids for a block and all in it, and what the Swift boxes would not hold taken out.
    fn renew(&mut self, block: &mut Block) {
        block.id = self.new_id();
        let held = |block: &Block| !matches!(block.kind, Kind::Media(_) | Kind::Group(_) | Kind::Details { .. });
        match &mut block.kind {
            Kind::Quote { children, .. } => {
                children.retain(held);
                children.iter_mut().for_each(|child| self.renew(child));
            }
            Kind::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        cell.id = self.new_id();
                        cell.blocks.retain(|block| matches!(block.kind, Kind::Paragraph(_)));
                        cell.blocks.iter_mut().for_each(|child| self.renew(child));
                    }
                    row.id = self.new_id();
                }
            }
            _ => {}
        }
    }

    /// A cut takes the selection away only when every picture that would go with it is on the clipboard: what
    /// the copy of the same selection holds. Else the document stays.
    pub(crate) fn cut(&mut self, media: ClipMedia) {
        if !self.has_selection() {
            return;
        }
        let (low, high) = self.selection_grapheme_range();
        if self.cut_keeps_media(low, high, media) {
            self.editing(Joins::Nothing, false, |editor| editor.replace_selection_in(low, high, ""));
        }
    }

    /// A delete removes only blocks that the selection covers whole, at any depth of quotes.
    fn cut_keeps_media(&mut self, low: usize, high: usize, media: ClipMedia) -> bool {
        let mut carried = Vec::new();
        media_ids(&self.selected_fragment(low, high, media), &mut carried);
        let (low, high) = (self.from(), self.to());
        let mut removed = Vec::new();
        covered_media(&self.document.blocks, 0, low, high, &mut removed);
        removed.iter().all(|id| carried.contains(id))
    }

    /// Plain text from the clipboard: several lines are several paragraphs.
    pub(crate) fn paste_text(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n");
        let lines: Vec<&str> = text.split(is_newline).collect();
        if lines.len() == 1 {
            return self.editing(Joins::Nothing, false, |editor| editor.replace_selection(lines[0]));
        }
        let blocks = lines.iter().map(|line| self.body_paragraph(line)).collect();
        self.paste(blocks, &[]);
    }

    /// Blocks from the clipboard. Their ids are new; the app has given their runs the numbers they take here.
    pub(crate) fn paste(&mut self, blocks: Vec<Block>, present_media: &[String]) {
        let kept = blocks.into_iter().filter(|block| !matches!(block.kind, Kind::Details { .. }));
        let mut blocks: Vec<Block> = kept.collect();
        let mut made = 0;
        if !blocks.is_empty() {
            Mend::new(&mut made, self.numbers.empty.paragraph).document(&mut blocks);
        }
        let mut blocks: Vec<Block> = blocks.into_iter().filter_map(|block| still_there(block, present_media)).collect();
        blocks.iter_mut().for_each(|block| self.renew(block));
        let flat = unquoted(&blocks);
        if self.document.blocks.is_empty() || flat.is_empty() {
            return;
        }
        self.editing(Joins::Nothing, true, |editor| {
            if let [Block { kind: Kind::Table(pasted), .. }] = blocks.as_slice()
                && editor.merge_table(pasted)
            {
                return;
            }
            editor.splice(&blocks, flat);
        });
    }

    /// Rows or columns pasted into a table of the same width or height go beside the cell at the caret.
    fn merge_table(&mut self, pasted: &Table) -> bool {
        let Some((index, row, column)) = self.active_table() else { return false };
        let Kind::Table(mut table) = self.document.blocks[index].kind.clone() else { return false };
        let (rows, columns) = (table.rows.len(), table.column_widths.len());
        let mut owners = vec![None; rows * columns];
        let mut anchors = Vec::new();
        for (r, cells) in table.rows.iter().enumerate() {
            let mut c = 0;
            for (i, cell) in cells.cells.iter().enumerate() {
                while c < columns && owners[r * columns + c].is_some() {
                    c += 1;
                }
                if c >= columns {
                    continue;
                }
                let column_span = (cell.column_span.max(1) as usize).min(columns - c);
                let row_span = (cell.row_span.max(1) as usize).min(rows - r);
                for down in r..r + row_span {
                    for across in c..c + column_span {
                        owners[down * columns + across] = Some(anchors.len());
                    }
                }
                anchors.push((r, c, column_span, row_span, i));
                c += column_span;
            }
        }
        let Some(&(_, anchor_col, col_span, row_span, _)) =
            anchors.iter().find(|&&(r, _, _, _, i)| r == row && i == column)
        else {
            return false;
        };
        let caret = if pasted.column_widths.len() == columns && !pasted.rows.is_empty() {
            let at = (row + row_span).min(rows);
            if anchors.iter().any(|&(r, _, _, span, _)| r < at && at < r + span) {
                return false;
            }
            table.rows.splice(at..at, pasted.rows.iter().cloned());
            (at, anchor_col)
        } else if pasted.rows.len() == rows && !pasted.column_widths.is_empty() {
            let at = (anchor_col + col_span).min(columns);
            if anchors.iter().any(|&(_, c, span, _, _)| c < at && at < c + span) {
                return false;
            }
            table.column_widths.splice(at..at, pasted.column_widths.iter().copied());
            for (r, (held, added)) in table.rows.iter_mut().zip(&pasted.rows).enumerate() {
                let insert_at = anchors
                    .iter()
                    .filter(|&&(ar, ac, _, _, _)| ar == r && ac < at)
                    .count()
                    .min(held.cells.len());
                held.cells.splice(insert_at..insert_at, added.cells.iter().cloned());
            }
            let caret_column = anchors.iter().filter(|&&(ar, ac, _, _, _)| ar == row && ac < at).count();
            (row, caret_column)
        } else {
            return false;
        };
        self.document.blocks[index].kind = Kind::Table(table);
        self.caret_to_cell(index, caret.0, caret.1);
        true
    }

    /// Puts pasted blocks into the paragraph at the caret, joining its two halves to the outer ones. Where
    /// blocks can't go, their text does.
    fn splice(&mut self, blocks: &[Block], flat: Vec<Block>) {
        let quoted = self.document.inside_quote(self.head);
        let fits = |block: &Block| matches!(block.kind, Kind::Paragraph(_) | Kind::Code { .. });
        let spot = self.document.active(self.head).filter(|spot| {
            let place = if quoted { flat.iter().all(fits) } else { spot.stack.is_empty() };
            place && matches!(self.document.at(spot).kind, Kind::Paragraph(_))
        });
        let Some(spot) = spot else {
            let mut text = plain_text(blocks);
            let keeps = self.document.text(self.head).is_some_and(|(region, _)| {
                region.field == Field::Text
                    && self
                        .document
                        .block(&region.id)
                        .is_some_and(|block| matches!(block.kind, Kind::Code { .. } | Kind::PullQuote { .. }))
            });
            if !keeps {
                text = text.replace(['\n', '\t'], " ");
            }
            self.place(self.head);
            return self.replace_selection(&text);
        };
        let target = self.document.at(&spot).clone();
        let Kind::Paragraph(paragraph) = &target.kind else { return };
        let lower_id = self.new_id();
        let mut prefix = slice(&paragraph.runs, 0, spot.local);
        let suffix = slice(&paragraph.runs, spot.local, length(&paragraph.runs));
        let upper = |runs: Vec<Run>| Block {
            id: target.id.clone(),
            kind: Kind::Paragraph(Paragraph { runs: join(runs), ..paragraph.clone() }),
        };
        let lower = |runs: Vec<Run>| Block {
            id: lower_id.clone(),
            kind: Kind::Paragraph(Paragraph { runs: join(runs), ..paragraph.clone() }),
        };
        let mut spliced = if quoted { flat } else { blocks.to_vec() };
        let single = spliced.len() == 1;
        if let Some(Kind::Paragraph(first)) = spliced.first().map(|block| &block.kind) {
            if single || !prefix.is_empty() {
                prefix.extend(first.runs.iter().cloned());
                spliced[0] = upper(prefix);
            }
        } else if !prefix.is_empty() {
            spliced.insert(0, upper(prefix));
        }
        let mut caret = 0;
        let count = spliced.len();
        match spliced.last_mut() {
            Some(Block { kind: Kind::Paragraph(last), .. }) => {
                caret = length(&last.runs);
                if !suffix.is_empty() {
                    let runs = join(last.runs.iter().cloned().chain(suffix));
                    if single {
                        last.runs = runs;
                    } else {
                        spliced[count - 1] = lower(runs);
                    }
                }
            }
            _ => {
                if blocks.len() == 1 || !suffix.is_empty() {
                    spliced.push(lower(suffix));
                }
            }
        }
        let last = spot.index + spliced.len() - 1;
        self.document.stack_mut(&spot.stack).splice(spot.index..=spot.index, spliced);
        self.place_in(&Stack::from(spot.stack.clone()), last, caret);
    }
}
