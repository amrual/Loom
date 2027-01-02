//! Delete backward and forward, return and leaving a block.

use loom_text_tools::composed_sequence;

use crate::editor::Joins;
use crate::positions::length;
use crate::runs::{join, slice, units};
use crate::tree::{Spot, Stack, Text};
use crate::{Block, Editor, Field, Kind, Paragraph, ParagraphFormat, Style};

impl Editor {
    pub(crate) fn previous(&self, position: usize) -> usize {
        if let Some((region, local)) = self.document.text(position) {
            if local > 0 {
                return region.start + self.letter(&region, local - 1).0;
            }
            return self.adjacent(position, false, false).unwrap_or(position);
        }
        if self.document.is_media_gap(position) {
            return self.adjacent(position, false, false).unwrap_or(0);
        }
        if let Some((.., at)) = self.document.pill(position) {
            if at > 0 {
                return position - 1;
            }
            return self.adjacent(position, false, false).unwrap_or(position);
        }
        position.saturating_sub(1)
    }

    pub(crate) fn letter(&self, region: &Text, local: usize) -> (usize, usize) {
        let letters: Vec<u16> = self.text_of(region).encode_utf16().collect();
        let range = composed_sequence(&letters, local);
        (range.start, range.end)
    }

    fn step_before(&mut self, position: usize) {
        let previous = self.previous(position);
        if previous != self.head {
            self.set_caret(previous);
        }
    }

    fn delete_text(&mut self, in_leaf: bool, range: Option<(usize, usize)>) {
        let (from, to) = range.unwrap_or((self.head.saturating_sub(1), self.head));
        self.editing(Joins::Deleting, false, |editor| editor.replace_text(from, to, in_leaf, ""));
    }

    pub(crate) fn remove_block(&mut self, stack: &Stack, index: usize) {
        self.document.stack_mut(stack).remove(index);
        if self.document.stack(stack).0.is_empty() {
            let body = self.body_paragraph("");
            self.document.stack_mut(stack).push(body);
        }
    }

    pub(crate) fn delete_media(&mut self, index: usize) {
        self.remove_block(&Stack::new(), index);
        let before = index.checked_sub(1).and_then(|previous| self.document.node_starts().nth(previous));
        let caret = match before {
            Some((start, block)) => block.text_start(start) + block.text_length(),
            None => self.document.node_starts().next().map_or(0, |(start, block)| block.text_start(start)),
        };
        self.place(caret);
    }

    fn selected_media(&self) -> Option<usize> {
        if !self.has_selection() {
            return None;
        }
        let (index, start, block) = self.document.top(self.from())?;
        let media = matches!(block.kind, Kind::Media(_) | Kind::Group(_));
        (media && start == self.from() && self.to() <= block.text_start(start)).then_some(index)
    }

    fn delete_pill(&mut self) -> bool {
        let pill = if !self.has_selection() {
            let found = self.document.pill(self.head);
            let on_edge = self.document.button_row(self.head).is_some_and(|(stack, index, start)| {
                let size = self.document.stack(&stack).0[index].node_size();
                self.head == start || self.head == start + size - 1
            });
            if found.is_none() && on_edge {
                let caret = self.snap(self.head, false);
                if caret != self.head {
                    self.set_caret(caret);
                }
                return true;
            }
            found
        } else {
            if self.from() < self.previous(self.to()) {
                return false;
            }
            let (from, to) = (self.from(), self.to());
            self.document.button_rows().into_iter().rev().find_map(|(node, buttons)| {
                let first = node + 1;
                let last = to.min(node + buttons.max(1));
                (last >= from.max(first)).then(|| {
                    let (stack, index, _) = self.document.button_row(node)?;
                    Some((stack, index, last - first))
                })?
            })
        };
        let Some((stack, index, at)) = pill else { return false };
        self.editing(Joins::Nothing, false, |editor| {
            let Kind::Buttons { buttons, .. } = &mut editor.document.stack_mut(&stack)[index].kind else { return };
            if buttons.len() <= 1 {
                let start = editor.document.starts_of(&stack, index).map_or(0, |(node, _)| node);
                editor.remove_block(&stack, index);
                let caret = editor.snap(start, false);
                editor.place(caret);
                return;
            }
            buttons.remove(at);
            let left = buttons.len();
            if let Some((node, _)) = editor.document.starts_of(&stack, index) {
                editor.place(node + 1 + at.min(left - 1));
            }
        });
        true
    }

    fn textually_empty_first_cell(&self) -> Option<usize> {
        let (index, start, block) = self.document.top(self.head)?;
        let Kind::Table(table) = &block.kind else { return None };
        let cell = table.rows.first()?.cells.first()?;
        let inside: usize = cell.blocks.iter().map(Block::node_size).sum();
        let in_first = self.head > start + 2 && self.head <= start + 2 + inside;
        let empty = table.rows.iter().flat_map(|row| &row.cells).flat_map(|cell| &cell.blocks);
        (in_first && empty.into_iter().all(|block| block.text_length() == 0)).then_some(index)
    }

    pub(crate) fn delete_backward(&mut self) {
        if self.document.blocks.is_empty() {
            return;
        }
        if let Some((group, tile)) = self.tile.clone() {
            return self.remove_tile(&group, tile);
        }
        if let Some(columns) = self.table_selection.as_ref().map(|selection| selection.columns) {
            return self.delete_table_selection(columns);
        }
        if let Some(index) = self.selected_media() {
            return self.editing(Joins::Nothing, false, |editor| editor.delete_media(index));
        }
        if self.delete_pill() {
            return;
        }
        if self.has_selection() {
            return self.editing(Joins::Deleting, false, |editor| editor.replace_selection(""));
        }
        let caret = self.document.text(self.head);
        if let Some((region, local)) = &caret {
            let (region, local) = (region.clone(), *local);
            if local > 0 {
                let (start, end) = self.letter(&region, local - 1);
                if end - start > 1 {
                    return self.delete_text(true, Some((region.start + start, region.start + end)));
                }
            }
            if region.field == Field::Language {
                if local > 0 {
                    return self.delete_text(true, None);
                }
                if let Some((stack, index)) = self.document.place_of(&region.id) {
                    if region.length == 0 && self.document.stack(&stack).0[index].text_length() == 0 {
                        self.editing(Joins::Nothing, false, |editor| {
                            editor.document.stack_mut(&stack)[index].kind = Kind::Paragraph(Paragraph::default());
                            editor.place_in(&stack, index, 0);
                        });
                    } else {
                        self.step_before(region.start);
                    }
                    return;
                }
            }
        }
        let in_table = self.document.inside_table(self.head);
        if in_table || self.document.inside_quote(self.head) {
            return self.delete_backward_inside(in_table);
        }
        if self.document.is_media_gap(self.head)
            && let Some((index, ..)) = self.document.top(self.head)
        {
            return self.editing(Joins::Nothing, false, |editor| editor.delete_media(index));
        }
        if let Some((region, local)) = &caret
            && region.field == Field::Author
        {
            if *local > 0 {
                self.delete_text(true, None);
            }
            return;
        }
        let Some(spot) = self.document.resolve(self.head) else { return };
        if spot.local > 0 {
            return self.delete_text(false, None);
        }
        self.delete_at_block_start(spot);
    }

    fn delete_backward_inside(&mut self, in_table: bool) {
        let Some(active) = self.document.active(self.head) else { return };
        if active.local > 0 {
            self.delete_text(in_table, None);
        } else if active.index > 0 {
            self.editing(Joins::Nothing, false, |editor| editor.merge(&active.stack, active.index - 1));
        } else if in_table {
            match self.textually_empty_first_cell() {
                Some(index) => self.editing(Joins::Nothing, false, |editor| {
                    editor.remove_block(&Stack::new(), index);
                    let next = index.min(editor.document.blocks.len() - 1);
                    editor.place_in(&Stack::new(), next, 0);
                    let caret = editor.snap(editor.head, true);
                    editor.place(caret);
                }),
                None => self.step_before(self.head),
            }
        } else if self.document.stack(&active.stack).0.len() == 1
            && matches!(self.document.at(&active).kind, Kind::Paragraph(_))
        {
            self.unwrap_quote();
        } else {
            self.step_before(self.head);
        }
    }

    fn delete_at_block_start(&mut self, spot: Spot) {
        let block = self.document.at(&spot).clone();
        if matches!(block.kind, Kind::Media(_) | Kind::Group(_)) {
            return self.editing(Joins::Nothing, false, |editor| editor.delete_media(spot.index));
        }
        let empty_paragraph = matches!(block.kind, Kind::Paragraph(_)) && block.text_length() == 0;
        if block.text_length() == 0 {
            match &block.kind {
                Kind::Code { .. } | Kind::PullQuote { .. } => return self.unblock(spot.index),
                Kind::Paragraph(Paragraph { list: Some(list), .. }) => {
                    return if list.level > 0 { self.change_indent(false) } else { self.set_list(None) };
                }
                _ => {}
            }
        }
        if spot.index == 0 {
            if empty_paragraph && self.document.blocks.len() > 1 {
                self.editing(Joins::Nothing, false, |editor| {
                    editor.remove_block(&Stack::new(), 0);
                    let caret = editor.snap(0, true);
                    editor.place(caret);
                });
            }
            return;
        }
        let Some((start, preceding)) = self.document.node_starts().nth(spot.index - 1) else { return };
        let end = preceding.text_start(start) + preceding.text_length();
        let media = matches!(preceding.kind, Kind::Media(_) | Kind::Group(_));
        let closed = matches!(preceding.kind, Kind::Table(_) | Kind::Buttons { .. });
        if media && empty_paragraph {
            let previous = self.previous(self.head);
            self.editing(Joins::Nothing, false, |editor| {
                editor.remove_block(&Stack::new(), spot.index);
                editor.place(previous.min(editor.document.size()));
            });
        } else if media || closed {
            self.step_before(self.head);
        } else {
            let head = self.head;
            self.editing(Joins::Nothing, false, |editor| editor.replace_blocks_text(end, head, ""));
        }
    }

    /// Turns an empty code block or pull quote back into paragraphs. Swift does it only when the caret is
    /// in the block's own text, not just before it.
    fn unblock(&mut self, index: usize) {
        let Some((_, start)) = self.document.starts_of(&[], index) else { return };
        let block = &self.document.blocks[index];
        if self.head < start || self.head > start + block.text_length() {
            return;
        }
        match block.kind {
            Kind::Code { .. } => self.code_to_paragraphs(index),
            _ => self.pull_quote_to_paragraphs(index),
        }
    }

    pub(crate) fn delete_forward(&mut self) {
        if let Some(columns) = self.table_selection.as_ref().map(|selection| selection.columns) {
            return self.delete_table_selection(columns);
        }
        if let Some(index) = self.selected_media()
            && matches!(self.document.blocks[index].kind, Kind::Media(_))
        {
            return self.editing(Joins::Nothing, false, |editor| editor.delete_media(index));
        }
        if self.document.blocks.is_empty() {
            return;
        }
        if self.has_selection() {
            return self.delete_backward();
        }
        let Some((region, local)) = self.document.text(self.head) else { return };
        let plain = self.document.block(&region.id).is_some_and(|block| {
            region.field == Field::Text && matches!(block.kind, Kind::Paragraph(_) | Kind::Code { .. })
        });
        if !plain {
            return;
        }
        if local < region.length {
            let (start, end) = self.letter(&region, local);
            let range = (region.start + start, region.start + end);
            return self.delete_text(self.document.inside_table(self.head), Some(range));
        }
        let paragraph = |block: Option<&Block>| block.is_some_and(|block| matches!(block.kind, Kind::Paragraph(_)));
        if self.document.inside_table(self.head) || self.document.inside_quote(self.head) {
            let Some(active) = self.document.active(self.head) else { return };
            let blocks = self.document.stack(&active.stack).0;
            if paragraph(blocks.get(active.index)) && paragraph(blocks.get(active.index + 1)) {
                self.editing(Joins::Nothing, false, |editor| editor.merge(&active.stack, active.index));
            }
            return;
        }
        let Some(spot) = self.document.resolve(self.head) else { return };
        if !paragraph(self.document.blocks.get(spot.index)) || !paragraph(self.document.blocks.get(spot.index + 1)) {
            return;
        }
        let Some((next, block)) = self.document.node_starts().nth(spot.index + 1) else { return };
        let (head, next) = (self.head, block.text_start(next));
        self.editing(Joins::Nothing, false, |editor| editor.replace_blocks_text(head, next, ""));
    }

    fn merge(&mut self, stack: &Stack, upper: usize) {
        let blocks = self.document.stack(stack).0;
        let (Some(first), Some(second)) = (blocks.get(upper), blocks.get(upper + 1)) else { return };
        let (Kind::Paragraph(one), Kind::Paragraph(two)) = (&first.kind, &second.kind) else { return };
        let (id, one, two) = (first.id.clone(), one.clone(), two.clone());
        let joint = length(&one.runs);
        let merged = Paragraph { runs: join(one.runs.into_iter().chain(two.runs)), ..one };
        let block = Block { id, kind: Kind::Paragraph(merged) };
        self.document.stack_mut(stack).splice(upper..=upper + 1, [block]);
        self.place_in(stack, upper, joint);
    }

    fn paragraph_break(&mut self, as_body: bool) {
        if self.document.blocks.is_empty() {
            return;
        }
        if !self.has_selection()
            && let Some((stack, index, _)) = self.document.button_row(self.head)
            && stack.is_empty()
        {
            return self.editing(Joins::Nothing, false, |editor| editor.insert_body(&stack, index + 1, ""));
        }
        self.editing(Joins::Nothing, true, |editor| {
            let Some(active) = editor.document.active(editor.head) else { return };
            let block = editor.document.at(&active);
            let Kind::Paragraph(paragraph) = &block.kind else { return };
            let (id, paragraph) = (block.id.clone(), paragraph.clone());
            let upper = Paragraph { runs: slice(&paragraph.runs, 0, active.local), ..paragraph.clone() };
            let mut lower =
                Paragraph { runs: slice(&paragraph.runs, active.local, length(&paragraph.runs)), ..paragraph };
            if as_body {
                (lower.style, lower.format, lower.list) = (Style::Body, ParagraphFormat::default(), None);
            }
            let lower = Block { id: editor.new_id(), kind: Kind::Paragraph(lower) };
            let upper = Block { id, kind: Kind::Paragraph(upper) };
            editor.document.stack_mut(&active.stack).splice(active.index..=active.index, [upper, lower]);
            editor.place_in(&active.stack, active.index + 1, 0);
        });
    }

    fn code_language_to_body(&mut self) -> bool {
        if self.has_selection() {
            return false;
        }
        let Some((region, _)) = self.document.text(self.head) else { return false };
        if region.field != Field::Language {
            return false;
        }
        let code = self.document.all_texts().into_iter().find(|t| t.id == region.id && t.field == Field::Text);
        if let Some(code) = code {
            self.set_caret(code.start);
        }
        true
    }

    fn list_item(&self) -> Option<(Spot, u32)> {
        let active = self.document.active(self.head)?;
        match &self.document.at(&active).kind {
            Kind::Paragraph(Paragraph { list: Some(list), .. }) => {
                let level = list.level;
                Some((active, level))
            }
            _ => None,
        }
    }

    pub(crate) fn insert_return(&mut self, leaving_block: bool) {
        if leaving_block {
            return self.leave_block();
        }
        if self.code_language_to_body() {
            return;
        }
        if let Some((item, level)) = self.list_item() {
            if self.document.at(&item).text_length() > 0 {
                self.paragraph_break(false);
            } else if level > 0 {
                self.change_indent(false);
            } else {
                self.set_list(None);
            }
        } else if !self.leave_code_or_pull_quote() && !self.leave_quote() {
            self.commit("\n");
        }
    }

    pub(crate) fn insert_newline(&mut self) {
        self.table_selection = None;
        if self.code_language_to_body() {
            return;
        }
        if !self.has_selection()
            && self.document.is_media_gap(self.head)
            && let Some((index, ..)) = self.document.top(self.head)
        {
            return self.editing(Joins::Nothing, false, |editor| editor.insert_body(&Stack::new(), index, ""));
        }
        if let Some((region, _)) = self.document.text(self.from())
            && self.to() <= region.start + region.length
            && region.field == Field::Text
            && self.document.block(&region.id).is_some_and(|block| matches!(block.kind, Kind::PullQuote { .. }))
        {
            if !self.leave_code_or_pull_quote() {
                self.commit("\n");
            }
            return;
        }
        let at_heading_end = !self.has_selection()
            && self.document.active(self.head).is_some_and(|active| match &self.document.at(&active).kind {
                Kind::Paragraph(paragraph) => {
                    !matches!(paragraph.style, Style::Body | Style::Caption | Style::PullQuote)
                        && paragraph.list.is_none()
                        && active.local >= length(&paragraph.runs)
                }
                _ => false,
            });
        self.paragraph_break(at_heading_end);
    }

    fn leave_block(&mut self) {
        self.table_selection = None;
        if self.document.inside_table(self.head)
            && let Some((index, _, block)) = self.document.top(self.head)
            && matches!(block.kind, Kind::Table(_))
        {
            match self.after_table(index) {
                Some(exit) => self.set_caret(exit),
                None => self.editing(Joins::Nothing, false, |editor| {
                    let end = editor.document.blocks.len();
                    editor.insert_body(&Stack::new(), end, "");
                }),
            }
            return;
        }
        if !self.has_selection() {
            let gap = self.document.is_media_gap(self.head);
            let spot = self.document.resolve(self.head);
            let index = match (gap, spot) {
                (true, _) => self.document.top(self.head).map(|(index, ..)| index),
                (false, Some(spot))
                    if matches!(
                        self.document.at(&spot).kind,
                        Kind::Media(_)
                            | Kind::Group(_)
                            | Kind::Code { .. }
                            | Kind::PullQuote { .. }
                            | Kind::Buttons { .. }
                    ) =>
                {
                    Some(spot.index + 1)
                }
                _ => None,
            };
            if let Some(index) = index {
                return self.editing(Joins::Nothing, false, |editor| editor.insert_body(&Stack::new(), index, ""));
            }
        }
        self.paragraph_break(true);
    }

    pub(crate) fn after_table(&self, index: usize) -> Option<usize> {
        let (start, block) = self.document.node_starts().nth(index + 1)?;
        match &block.kind {
            Kind::Table(table) => self.document.cell_start(start, table, 0, 0),
            Kind::Media(_) => Some(start),
            _ => Some(block.text_start(start)),
        }
    }

    fn leave_code_or_pull_quote(&mut self) -> bool {
        if self.has_selection() || self.document.inside_table(self.head) {
            return false;
        }
        let Some(spot) = self.document.resolve(self.head) else { return false };
        let block = self.document.at(&spot).clone();
        let (runs, code) = match &block.kind {
            Kind::Code { runs, .. } => (runs, true),
            Kind::PullQuote { runs, .. } => (runs, false),
            _ => return false,
        };
        if spot.local != block.text_length() {
            return false;
        }
        let size = length(runs);
        let no_author = matches!(&block.kind, Kind::PullQuote { author, .. } if author.is_empty());
        if size == 0 && (code || no_author) {
            self.unblock(spot.index);
        } else if size == 0 || units(runs).last() == Some(&10) {
            self.editing(Joins::Nothing, false, |editor| {
                if size > 0 {
                    editor.edit_text(&block.id, Field::Text, size - 1, size, "", 0);
                }
                editor.insert_body(&Stack::new(), spot.index + 1, "");
            });
        } else {
            return false;
        }
        true
    }

    fn leave_quote(&mut self) -> bool {
        if self.has_selection() || !self.document.inside_quote(self.head) {
            return false;
        }
        let Some(active) = self.document.active(self.head) else { return false };
        let child = self.document.at(&active).clone();
        let Some((parent, index)) = self.document.enclosing_quote(self.head) else { return false };
        let Kind::Quote { children, .. } = &self.document.stack(&parent).0[index].kind else { return false };
        let count = children.len();
        let size = child.text_length();
        if !matches!(child.kind, Kind::Paragraph(_))
            || active.local != size
            || children.last().is_none_or(|last| last.id != child.id)
        {
            return false;
        }
        let ends_blank = child.runs(Field::Text).is_some_and(|runs| units(runs).last() == Some(&10));
        if size > 0 && !ends_blank {
            return false;
        }
        let drops = size == 0 && count == 1;
        self.editing(Joins::Nothing, false, |editor| {
            if drops {
                editor.document.stack_mut(&parent).remove(index);
            } else if size == 0 {
                editor.document.stack_mut(&active.stack).pop();
            } else {
                editor.edit_text(&child.id, Field::Text, size - 1, size, "", 0);
            }
            editor.insert_body(&parent, if drops { index } else { index + 1 }, "");
        });
        true
    }
}
