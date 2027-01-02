//! The caret keys, words, and what the menu may offer. Where lines break is the layout's to know, so the
//! start and the end of a line are a `Select`, and the keys up and down come with what the layout says.

use loom_text_tools::{WordPart, composed_sequence};

use crate::editor::Joins;
use crate::tree::{Stack, Text};
use crate::{Editor, Field, Kind, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    Left,
    Right,
    WordLeft,
    WordRight,
    ParagraphBackward,
    ParagraphForward,
    DocumentStart,
    DocumentEnd,
}

/// What the layout says about the key up or down: where the caret would go, whether it is on the first or
/// the last line of its block, and whether nothing is further that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vertical {
    pub down: bool,
    pub place: usize,
    pub first_line: bool,
    pub last_line: bool,
    pub at_edge: bool,
    pub extending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Copy,
    Undo,
    Redo,
    SelectAll,
    ButtonRow,
    InlineButton,
}

/// The words of a text in UTF-16 units, by the rules of the editor of one field.
fn words(text: &str) -> Vec<(usize, usize)> {
    let parts: Vec<WordPart> = loom_strings::characters(text)
        .map(|part| {
            let first = part.chars().next();
            let letter = first.is_some_and(char::is_alphabetic);
            WordPart::classified(part, letter, first.is_some_and(char::is_numeric))
        })
        .collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for (index, one) in parts.iter().enumerate() {
        let end = at + loom_strings::utf16_count(one.text);
        let before = index.checked_sub(1).map(|index| parts[index]);
        if one.is_word(before, parts.get(index + 1).copied()) {
            match found.last_mut() {
                Some(word) if word.1 == at => word.1 = end,
                _ => found.push((at, end)),
            }
        }
        at = end;
    }
    found
}

impl Editor {
    /// The letters of a text; a code language is not kept in runs.
    pub(crate) fn text_of(&self, region: &Text) -> String {
        let Some(block) = self.document.block(&region.id) else { return String::new() };
        if let (Kind::Code { language, .. }, Field::Language) = (&block.kind, region.field) {
            return language.clone().unwrap_or_default();
        }
        block.runs(region.field).into_iter().flatten().map(|run| run.text.as_str()).collect()
    }

    fn next(&self, position: usize) -> usize {
        let after = |editor: &Self| editor.adjacent(position, true, false).unwrap_or(position);
        if let Some((region, local)) = self.document.text(position) {
            if local < region.length {
                let letters: Vec<u16> = self.text_of(&region).encode_utf16().collect();
                return region.start + composed_sequence(&letters, local).end;
            }
            return after(self);
        }
        if self.document.is_media_gap(position) {
            return self.document.top(position).map_or(position, |(_, node, block)| block.text_start(node));
        }
        if let Some((stack, index, at)) = self.document.pill(position) {
            let size = self.document.stack(&stack).0[index].node_size();
            return if at + 3 < size { position + 1 } else { after(self) };
        }
        (position + 1).min(self.document.size())
    }

    fn word_boundary(&self, mut position: usize, forward: bool) -> usize {
        loop {
            let Some((region, local)) = self.document.text(position) else {
                return match (self.document.is_media_gap(position), forward) {
                    (true, true) => self.next(position),
                    (true, false) => self.previous(position),
                    (false, _) => self.snap(position, forward),
                };
            };
            let words = words(&self.text_of(&region));
            let inside = if forward {
                words.iter().map(|word| word.1).find(|end| *end > local)
            } else {
                words.iter().map(|word| word.0).rfind(|start| *start < local)
            };
            if let Some(inside) = inside {
                return region.start + inside;
            }
            let edge = if forward { region.start + region.length } else { region.start };
            let beyond = if forward { self.next(edge) } else { self.previous(edge) };
            if beyond == edge || self.document.is_media_gap(beyond) {
                return beyond;
            }
            position = beyond;
        }
    }

    /// The line of a text, between line breaks, that holds `local`: its start, its end before the break and
    /// the start of the next one.
    fn line(&self, region: &Text, local: usize) -> (usize, usize, usize) {
        let text: Vec<u16> = self.text_of(region).encode_utf16().collect();
        Self::line_in(&text, local)
    }

    fn line_in(text: &[u16], local: usize) -> (usize, usize, usize) {
        let breaks = |&at: &usize| matches!(text[at], 10 | 0x2029) || text[at] == 13 && text.get(at + 1) != Some(&10);
        let local = local.min(text.len());
        let start = (0..local).rfind(breaks).map_or(0, |at| at + 1);
        match (local..text.len()).find(breaks) {
            Some(at) if text[at] == 13 => (start, at + 1, at + 1),
            Some(at) => (start, at, at + 1),
            None => (start, text.len(), text.len()),
        }
    }

    fn target(&self, movement: Movement) -> usize {
        let first = || self.snap(0, true);
        let last = || self.snap(self.document.size(), false);
        match movement {
            Movement::Left => self.previous(self.head),
            Movement::Right => self.next(self.head),
            Movement::WordLeft => self.word_boundary(self.head, false),
            Movement::WordRight => self.word_boundary(self.head, true),
            Movement::DocumentStart => first(),
            Movement::DocumentEnd => last(),
            Movement::ParagraphBackward => {
                let region = self.document.all_texts().into_iter().rfind(|text| text.start < self.head);
                region.map_or_else(first, |text| text.start + self.line(&text, self.head - text.start - 1).0)
            }
            Movement::ParagraphForward => {
                if let Some((region, local)) = self.document.text(self.head)
                    && let (_, end, next) = self.line(&region, local)
                    && next > end
                {
                    return region.start + next;
                }
                let region = self.document.all_texts().into_iter().find(|text| text.start > self.head);
                region.map_or_else(last, |text| text.start)
            }
        }
    }

    pub(crate) fn move_caret(&mut self, movement: Movement, extending: bool) {
        let collapses = !extending && self.has_selection();
        let target = match movement {
            Movement::Left if collapses => self.from(),
            Movement::Right if collapses => self.to(),
            movement => self.target(movement),
        };
        self.reach(target, extending);
    }

    fn reach(&mut self, target: usize, extending: bool) {
        if extending {
            self.head = target;
            self.typed_as = None;
            self.table_selection = None;
        } else {
            self.set_caret(target);
        }
    }

    /// The keys to the start and the end of a line. `starts` are where the lines of the caret's text start, as the
    /// layout broke them: a line ends one place before the next one starts, at its space or its new line.
    pub(crate) fn move_along_line(&mut self, forward: bool, extending: bool, starts: &[usize]) {
        let target = if let Some((region, local)) = self.document.text(self.head) {
            let offset = if forward {
                starts.iter().find(|start| **start > local).map_or(region.length, |start| start - 1)
            } else {
                starts.iter().rev().find(|start| **start <= local).copied().unwrap_or(0)
            };
            match offset < region.length {
                true => region.start + self.letter(&region, offset).0,
                false => region.start + region.length,
            }
        } else if self.before_media() {
            if forward { self.next(self.head) } else { self.previous(self.head) }
        } else {
            self.snap(self.head, forward)
        };
        self.reach(target, extending);
    }

    /// Whether the caret is in the place before a photo or a collage.
    fn before_media(&self) -> bool {
        self.document
            .node_starts()
            .any(|(node, block)| node == self.head && matches!(block.kind, Kind::Media(_) | Kind::Group(_)))
    }

    /// Deletes up to where the movement goes, but not past the line.
    pub(crate) fn delete_to(&mut self, movement: Movement, forward: bool) {
        let plain = |editor: &mut Self| if forward { editor.delete_forward() } else { editor.delete_backward() };
        let Some((region, local)) = self.document.text(self.head).filter(|_| !self.has_selection()) else {
            return plain(self);
        };
        let text: Vec<u16> = self.text_of(&region).encode_utf16().collect();
        let (start, mut end, _) = Self::line_in(&text, local);
        if end > start && text.get(end) == Some(&10) && text[end - 1] == 13 {
            end -= 1;
        }
        let edge = self.target(movement).clamp(region.start + start, region.start + end);
        if edge == self.head {
            return plain(self);
        }
        let letter = composed_sequence(&text, local);
        let head = if letter.start < local && local < letter.end {
            if edge < self.head { letter.end } else { letter.start }
        } else {
            local
        };
        let head = region.start + head.clamp(start, end);
        if edge == head {
            return plain(self);
        }
        let (from, to) = (head.min(edge), head.max(edge));
        self.editing(Joins::Deleting, false, |editor| editor.replace_text(from, to, true, ""));
    }

    /// The keys Tab and Shift-Tab: the next or the previous cell of a table.
    pub(crate) fn move_to_cell(&mut self, forward: bool) {
        let Some((index, node, block)) = self.document.top(self.head) else { return };
        let Kind::Table(table) = &block.kind else { return };
        let holds = |row: usize, column: usize| {
            let Some(start) = self.document.cell_start(node, table, row, column) else { return false };
            let mut texts = Vec::new();
            for (at, block) in crate::tree::starts(&table.rows[row].cells[column].blocks, start - 1) {
                block.texts(at, &mut texts);
            }
            texts.iter().any(|text| (text.start..=text.start + text.length).contains(&self.head))
        };
        let cells = table.rows.iter().enumerate();
        let mut cells = cells.flat_map(|(row, cells)| (0..cells.cells.len()).map(move |column| (row, column)));
        let Some((row, column)) = cells.find(|(row, column)| holds(*row, *column)) else { return };
        let target = if forward {
            match cells.next() {
                Some((row, column)) => self.document.cell_start(node, table, row, column),
                None => self.after_table(index),
            }
        } else {
            let previous = column.checked_sub(1).map(|column| (row, column)).or_else(|| {
                (0..row)
                    .rev()
                    .find_map(|row| table.rows[row].cells.len().checked_sub(1).map(|column| (row, column)))
            });
            previous.and_then(|(row, column)| self.document.cell_start(node, table, row, column))
        };
        if let Some(target) = target {
            self.set_caret(target);
        }
    }

    /// Where the key down from a paragraph goes into the block below, when that block is a table or media.
    fn entry_below(&self, index: usize) -> Option<usize> {
        let (node, next) = self.document.node_starts().nth(index)?;
        match &next.kind {
            Kind::Table(table) => self.document.cell_start(node, table, 0, 0),
            Kind::Media(_) | Kind::Group(_) => Some(next.text_start(node)),
            _ => None,
        }
    }

    pub(crate) fn move_vertically(&mut self, key: Vertical) {
        if key.extending {
            return self.reach(key.place.min(self.document.size()), true);
        }
        if !self.has_selection() {
            let spot = self.document.resolve(self.head);
            let kind = spot.as_ref().map(|spot| (spot.index, &self.document.at(spot).kind));
            if let Some((index, Kind::Media(_) | Kind::Group(_))) = kind
                && !key.down
                && key.first_line
            {
                if index == 0 {
                    return self.editing(Joins::Nothing, false, |editor| editor.insert_body(&Stack::new(), 0, ""));
                }
                let node = self.document.starts_of(&[], index).map_or(0, |(node, _)| node);
                let caret = self.previous(node);
                return self.set_caret(caret);
            }
            let edge = if key.down { self.document.blocks.last() } else { self.document.blocks.first() };
            let trapped = edge.is_some_and(|block| match &block.kind {
                Kind::Paragraph(paragraph) => paragraph.style != Style::Body || paragraph.list.is_some(),
                _ => true,
            });
            if trapped && key.at_edge {
                let index = if key.down { self.document.blocks.len() } else { 0 };
                return self.editing(Joins::Nothing, false, |editor| editor.insert_body(&Stack::new(), index, ""));
            }
            if let Some((index, Kind::Paragraph(_))) = kind
                && key.down
                && key.last_line
                && let Some(entry) = self.entry_below(index + 1)
            {
                return self.set_caret(entry);
            }
        }
        self.set_caret(key.place.min(self.document.size()));
    }

    pub(crate) fn select_word(&mut self, at: usize) {
        let Some((region, local)) = self.document.text(at.min(self.document.size())) else { return };
        let word = words(&self.text_of(&region)).into_iter().find(|word| local >= word.0 && local <= word.1);
        if let Some((from, to)) = word {
            (self.anchor, self.head) = (region.start + from, region.start + to);
            self.table_selection = None;
        }
    }

    pub(crate) fn select_paragraph(&mut self, at: usize) {
        if let Some((region, _)) = self.document.text(at.min(self.document.size())) {
            (self.anchor, self.head) = (region.start, region.start + region.length);
            self.table_selection = None;
        }
    }

    pub(crate) fn select_all(&mut self) {
        let first = self.document.node_starts().next().map_or_else(|| self.snap(0, true), |(node, _)| node);
        (self.anchor, self.head) = (first, self.snap(self.document.size(), false));
        self.table_selection = None;
    }

    pub fn allows(&self, offer: Offer) -> bool {
        let inline = || {
            let Some((region, from)) = self.document.text(self.from()) else { return false };
            let to = if self.has_selection() { self.to() - region.start } else { from };
            !self.is_code(&region) && to <= region.length && region.field != Field::Language
        };
        match offer {
            Offer::Copy => self.has_selection(),
            Offer::Undo => self.can_undo(),
            Offer::Redo => self.can_redo(),
            Offer::SelectAll => self.document.size() > 0,
            Offer::ButtonRow => {
                !self.document.inside_table(self.head)
                    && !self.document.inside_quote(self.head)
                    && self
                        .document
                        .active(self.head)
                        .is_some_and(|spot| matches!(self.document.at(&spot).kind, Kind::Paragraph(_)))
            }
            Offer::InlineButton => inline(),
        }
    }
}
