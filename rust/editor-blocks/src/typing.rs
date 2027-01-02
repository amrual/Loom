//! Typing and replacing: `applyReplace` and its relatives of `DocumentEditor+Editing.swift`.

use crate::editor::Joins;
use crate::positions::length;
use crate::runs::{join, number_at, replace, slice};
use crate::tree::{Stack, Text};
use crate::{Block, BlockId, Editor, Field, Kind, Paragraph, Run};

impl Editor {
    pub(crate) fn insert_text(&mut self, text: &str) {
        if !text.is_empty() || self.has_selection() {
            self.commit(text);
        }
    }

    pub(crate) fn commit(&mut self, text: &str) {
        self.tile = None;
        self.table_selection = None;
        let joins = if text == "\n" { Joins::Nothing } else { Joins::Typing };
        let mut in_leaf = false;
        if self.has_selection() {
            match self.document.text(self.from()) {
                Some((region, _)) if off_top_level(region.field) && self.to() <= region.start + region.length => {
                    in_leaf = true;
                }
                _ => return self.editing(joins, false, |editor| editor.replace_selection(text)),
            }
        } else if self.in_top_paragraph(self.head) {
        } else if let Some(index) = self.paragraph_insertion_index() {
            return self.editing(Joins::Nothing, false, |editor| {
                editor.insert_body(&Stack::new(), index, text);
            });
        } else {
            if !self.document.inside_table(self.head) && !self.document.inside_quote(self.head) {
                let caret = self.snapped_into_container(self.head);
                self.place(caret);
            }
            in_leaf = self.document.text(self.head).is_some_and(|(region, _)| off_top_level(region.field))
                || self.document.inside_table(self.head);
        }
        self.editing(joins, false, |editor| {
            editor.replace_text(editor.from(), editor.to(), in_leaf, text);
            editor.typed_as = None;
        });
    }

    fn in_top_paragraph(&self, position: usize) -> bool {
        self.document.top(position).is_some_and(|(_, start, block)| {
            matches!(block.kind, Kind::Paragraph(_)) && position <= start + block.text_length()
        })
    }

    pub(crate) fn paragraph_insertion_index(&self) -> Option<usize> {
        if self.document.is_media_gap(self.head) {
            return self.document.top(self.head).map(|(index, ..)| index);
        }
        let (stack, index, _) = self.document.button_row(self.head)?;
        stack.is_empty().then_some(index + 1)
    }

    pub(crate) fn replace_text(&mut self, from: usize, to: usize, in_leaf: bool, text: &str) {
        if in_leaf {
            self.replace_leaf(from, to, text);
        } else {
            self.replace_blocks_text(from, to, text);
        }
    }

    fn clamp(&self, position: usize) -> usize {
        position.min(self.document.size())
    }

    fn empty_text(&self, id: &BlockId, field: Field) -> u32 {
        let empty = self.numbers.empty;
        match self.document.block(id).map(|block| &block.kind) {
            _ if field == Field::Author => empty.author,
            _ if field == Field::Language => empty.code,
            Some(Kind::Code { .. }) => empty.code,
            Some(Kind::PullQuote { .. }) => empty.quote,
            Some(Kind::Media(_) | Kind::Group(_)) => empty.caption,
            _ => empty.paragraph,
        }
    }

    pub(crate) fn typing(&self, region: &Text, local: usize) -> u32 {
        let block = self.document.block(&region.id);
        let code = self.is_code(region);
        let composing = self.composing_as.or_else(|| self.marked.as_ref().map(|marked| marked.number));
        if let (Some(number), false) = (composing.or(self.typed_as), code) {
            return number;
        }
        let runs = block.and_then(|block| block.runs(region.field)).filter(|_| !code);
        let Some(runs) = runs else { return self.empty_text(&region.id, region.field) };
        self.numbers
            .typing(local, length(runs), |at| number_at(runs, at))
            .unwrap_or_else(|| self.empty_text(&region.id, region.field))
    }

    fn typing_at(&self, position: usize) -> u32 {
        match self.document.text(self.clamp(position)) {
            Some((region, local)) => self.typing(&region, local),
            None => self.numbers.empty.paragraph,
        }
    }

    pub(crate) fn edit_text(&mut self, id: &BlockId, field: Field, from: usize, to: usize, text: &str, number: u32) {
        let Some((stack, index)) = self.document.place_of(id) else { return };
        let block = &mut self.document.stack_mut(&stack)[index];
        if let Some(runs) = block.runs_mut(field) {
            replace(runs, from, to, text, number);
            if runs.is_empty() && matches!(block.kind, Kind::Code { .. }) {
                let empty = Run { text: String::new(), number: self.numbers.empty.code };
                if let Kind::Code { runs, .. } = &mut block.kind {
                    runs.push(empty);
                }
            }
        } else if let (Kind::Code { language, .. }, Field::Language) = (&mut block.kind, field) {
            let run = Run { text: language.take().unwrap_or_default(), number };
            let mut runs = vec![run];
            replace(&mut runs, from, to, text, number);
            *language = runs.pop().map(|run| run.text);
        }
    }

    pub(crate) fn replace_blocks_text(&mut self, from: usize, to: usize, text: &str) {
        let (low, high) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        let (Some(start), Some(end)) = (self.document.active(low), self.document.active(high)) else { return };
        if start.stack != end.stack {
            return;
        }
        let added = loom_strings::utf16_count(text);
        let first = self.document.at(&start).clone();
        let last = self.document.at(&end).clone();
        let inserted_at = first.text_start(start.start) + start.local;
        if start.index != end.index
            && let (Kind::Paragraph(upper), Kind::Paragraph(lower)) = (&first.kind, &last.kind)
        {
            let prefix = slice(&upper.runs, 0, start.local);
            let caret = start.start + length(&prefix) + added;
            let typed = (!text.is_empty()).then(|| Run { text: text.into(), number: self.typing_at(inserted_at) });
            let suffix = slice(&lower.runs, end.local, length(&lower.runs));
            let merged = Paragraph { runs: join(prefix.into_iter().chain(typed).chain(suffix)), ..upper.clone() };
            let block = Block { id: first.id.clone(), kind: Kind::Paragraph(merged) };
            self.document.stack_mut(&start.stack).splice(start.index..=end.index, [block]);
            self.place(caret);
            return;
        }
        let number = self.typing_at(inserted_at);
        self.clear_language_if_covered(&start.stack, start.index, start.start, low, high);
        if start.index == end.index {
            self.edit_text(&first.id, Field::Text, start.local, end.local, text, number);
        } else {
            self.clear_language_if_covered(&end.stack, end.index, end.start, low, high);
            self.edit_text(&first.id, Field::Text, start.local, first.text_length(), text, number);
            self.edit_text(&last.id, Field::Text, 0, end.local, "", number);
            if end.index > start.index + 1 {
                self.document.stack_mut(&start.stack).drain(start.index + 1..end.index);
            }
        }
        self.place_in(&start.stack, start.index, start.local + added);
    }

    fn clear_language_if_covered(&mut self, stack: &Stack, index: usize, node: usize, low: usize, high: usize) {
        let block = &self.document.stack(stack).0[index];
        let covered = low <= node && high >= block.text_start(node) + block.text_length();
        if let Kind::Code { language, .. } = &mut self.document.stack_mut(stack)[index].kind
            && covered
        {
            *language = None;
        }
    }

    pub(crate) fn covered_blocks(&self, from: usize, to: usize) -> Vec<BlockId> {
        if from == to {
            return Vec::new();
        }
        let covered = |start: usize, block: &Block| match &block.kind {
            Kind::Media(_) | Kind::Group(_) => from <= start && to >= block.text_start(start) + block.text_length(),
            Kind::Table(_) => {
                let mut texts = Vec::new();
                block.texts(start, &mut texts);
                texts.last().is_some_and(|last| from <= start && to >= last.start + last.length)
            }
            Kind::Buttons { .. } => from <= start && to >= start + block.node_size() - 2,
            _ => false,
        };
        self.document
            .node_starts()
            .filter(|(start, block)| covered(*start, block))
            .map(|(_, block)| block.id.clone())
            .collect()
    }

    fn selection_letter_edge(&self, position: usize, upper: bool) -> usize {
        let Some((region, local)) = self.document.text(position) else { return position };
        if local == 0 || local >= region.length {
            return position;
        }
        let (start, end) = self.letter(&region, local);
        if local <= start || local >= end {
            return position;
        }
        region.start + if upper { end } else { start }
    }

    pub(crate) fn selection_grapheme_range(&self) -> (usize, usize) {
        let (low, high) = (self.from(), self.to());
        if low == high {
            return (low, high);
        }
        (self.selection_letter_edge(low, false), self.selection_letter_edge(high, true))
    }

    pub(crate) fn delete_selection(&mut self) {
        let (low, high) = self.selection_grapheme_range();
        self.replace_selection_in(low, high, "");
    }

    pub(crate) fn replace_selection(&mut self, text: &str) {
        self.replace_selection_in(self.from(), self.to(), text);
    }

    pub(crate) fn replace_selection_in(&mut self, low: usize, high: usize, text: &str) {
        let covered = self.covered_blocks(self.from(), self.to());
        self.replace_range(low, high, if covered.is_empty() { text } else { "" });
        if covered.is_empty() {
            return;
        }
        self.document.blocks.retain(|block| !covered.contains(&block.id));
        if self.document.blocks.is_empty() {
            let body = self.body_paragraph("");
            self.document.blocks.push(body);
        }
        let caret = self.clamp(low);
        self.place(caret);
        let spot = self.snap(caret, true);
        if !text.is_empty() {
            self.replace_range(spot, spot, text);
        }
    }

    fn replace_range(&mut self, from: usize, to: usize, text: &str) {
        let (low, high) = (from.min(to), from.max(to));
        let first = self.document.text(self.clamp(low));
        let last = self.document.text(self.clamp(high));
        let off_top = match (&first, &last) {
            (Some((first, _)), Some((last, _))) if off_top_level(first.field) || off_top_level(last.field) => {
                Some(first.start == last.start)
            }
            _ => None,
        };
        match off_top {
            Some(true) => return self.replace_leaf(from, to, text),
            Some(false) => {}
            None => {
                let together = || {
                    let stacks = (self.document.owning_stack(from), self.document.owning_stack(to));
                    matches!(stacks, (Some(a), Some(b)) if a == b)
                };
                if (self.editable_at_top(from) && self.editable_at_top(to)) || together() {
                    return self.replace_blocks_text(from, to, text);
                }
            }
        }
        self.clear_regions(from, to, text);
    }

    fn editable_at_top(&self, position: usize) -> bool {
        !self.document.inside_table(position)
            && !self.document.inside_quote(position)
            && !self.document.resolve(position).is_some_and(|spot| {
                matches!(self.document.at(&spot).kind, Kind::Table(_) | Kind::Quote { .. } | Kind::Buttons { .. })
            })
    }

    fn sanitized(text: &str, field: Field) -> String {
        let newline = |c: char| matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if field == Field::Language { text.replace(newline, " ") } else { text.into() }
    }

    pub(crate) fn replace_leaf(&mut self, from: usize, to: usize, text: &str) {
        let low = self.clamp(from.min(to));
        let Some((region, local)) = self.document.text(low) else { return };
        let high = (self.clamp(from.max(to)) - region.start).min(region.length);
        if high < local {
            return;
        }
        let text = Self::sanitized(text, region.field);
        let number = self.typing(&region, local);
        self.edit_text(&region.id, region.field, local, high, &text, number);
        self.place(region.start + local + loom_strings::utf16_count(&text));
    }

    fn clear_regions(&mut self, from: usize, to: usize, text: &str) {
        let (low, high) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if low >= high {
            return;
        }
        let touched: Vec<(Text, usize, usize)> = self
            .document
            .all_texts()
            .into_iter()
            .filter_map(|region| {
                let lower = region.start.max(low);
                let upper = (region.start + region.length).min(high);
                (lower < upper).then(|| (region.clone(), lower - region.start, upper - region.start))
            })
            .collect();
        let anchor =
            self.document.text(low).or_else(|| touched.first().map(|(region, local, _)| (region.clone(), *local)));
        let text = anchor.as_ref().map_or_else(|| text.into(), |(region, _)| Self::sanitized(text, region.field));
        let number = match &anchor {
            Some((region, local)) => self.typing(region, *local),
            None => self.numbers.empty.paragraph,
        };
        let is_anchor = |region: &Text| {
            anchor.as_ref().is_some_and(|(found, _)| found.id == region.id && found.field == region.field)
        };
        for (region, lower, upper) in &touched {
            let inserted = if is_anchor(region) { text.as_str() } else { "" };
            self.edit_text(&region.id, region.field, *lower, *upper, inserted, number);
        }
        if let Some((region, local)) = &anchor
            && !text.is_empty()
            && !touched.iter().any(|(one, ..)| is_anchor(one))
        {
            self.edit_text(&region.id, region.field, *local, *local, &text, number);
        }
        let caret = anchor.map_or(low, |(region, local)| region.start + local + loom_strings::utf16_count(&text));
        self.place(caret);
    }

    pub(crate) fn body_paragraph(&mut self, text: &str) -> Block {
        let runs = join([Run { text: text.into(), number: self.numbers.empty.paragraph }]);
        Block { id: self.new_id(), kind: Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }) }
    }

    pub(crate) fn insert_body(&mut self, stack: &Stack, index: usize, text: &str) {
        if index > self.document.stack(stack).0.len() {
            return;
        }
        let paragraph = self.body_paragraph(text);
        self.document.stack_mut(stack).insert(index, paragraph);
        self.place_in(stack, index, loom_strings::utf16_count(text));
    }

    pub(crate) fn place_in(&mut self, stack: &Stack, index: usize, offset: usize) {
        if let Some((_, text)) = self.document.starts_of(stack, index) {
            self.place(text + offset);
        }
    }
}

fn off_top_level(field: Field) -> bool {
    matches!(field, Field::Author | Field::Language)
}
