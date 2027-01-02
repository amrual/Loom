//! The editor: one document, one selection and the steps that undo takes back. Undo keeps the blocks a step
//! replaced, in a `History` of the runtime.

use std::rc::Rc;

use loom_runtime::controls::history::{History, Phase};

use crate::answer::{Kept, Told, keep};
use crate::clipboard::ClipMedia;
use crate::compose::Composition;
use crate::repair::Mend;
use crate::{
    Alignment, Block, BlockId, ButtonAlignment, Color, Document, GroupKind, Marker, MediaKind, Movement, Numbers,
    Style, TableAction, TableSelection, Target, Vertical,
};

const STEPS: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Select {
        anchor: usize,
        head: usize,
    },
    InsertText(String),
    InsertNewline,
    Return {
        leaving_block: bool,
    },
    DeleteBackward,
    DeleteForward,
    Restyle(Vec<Target>),
    TypeAs(u32),
    SetParagraphStyle(Style),
    SetList(Option<Marker>),
    ToggleChecklist(BlockId),
    Indent,
    Outdent,
    ToggleCollapsed(BlockId),
    Quote,
    PullQuote,
    CodeBlock,
    SetCodeLanguage(String),
    InsertMedia {
        kind: MediaKind,
        media_id: String,
    },
    InsertGroup {
        kind: GroupKind,
        media_ids: Vec<String>,
    },
    AddToGroup {
        block: BlockId,
        media_ids: Vec<String>,
    },
    SetGroupKind {
        block: BlockId,
        kind: GroupKind,
    },
    GroupFromMedia {
        block: BlockId,
        kind: GroupKind,
        adding: Vec<String>,
    },
    SelectTile {
        block: BlockId,
        tile: usize,
    },
    RemoveTile {
        block: BlockId,
        tile: usize,
    },
    ReplaceMedia {
        block: BlockId,
        tile: Option<usize>,
        media_id: String,
    },
    SetMediaSpoiler {
        block: BlockId,
        tile: Option<usize>,
        spoiler: bool,
    },
    RemoveMedia(BlockId),
    InsertButtonRow(u32),
    AppendButton {
        row: BlockId,
        button: u32,
    },
    AlignButtons {
        row: BlockId,
        alignment: ButtonAlignment,
    },
    DeleteButtonRow(BlockId),
    InsertAtom {
        number: Option<u32>,
        replacing: Option<usize>,
    },
    InsertInlineButton(u32),
    ReplaceAtom {
        at: usize,
        number: Option<u32>,
    },
    Move {
        movement: Movement,
        extending: bool,
    },
    DeleteTo {
        movement: Movement,
        forward: bool,
    },
    Tab {
        backwards: bool,
    },
    Vertical(Vertical),
    /// To the start or the end of the caret's line.
    LineKey {
        forward: bool,
        extending: bool,
        starts: Vec<usize>,
    },
    SelectWord {
        at: usize,
    },
    SelectParagraph {
        at: usize,
    },
    SelectAll,
    Mark {
        text: String,
        selected: (usize, usize),
    },
    Unmark,
    CancelMarked,
    InsertTable {
        rows: usize,
        columns: usize,
    },
    InsertRow {
        above: bool,
    },
    InsertColumn {
        left: bool,
    },
    DeleteRows,
    DeleteColumns,
    SetColumnAlignment(Alignment),
    SetCellBackground(Option<Color>),
    ToggleTableBordered,
    ToggleTableCompact,
    /// Whole rows or columns of a table, both ends counted.
    SelectTable {
        table: BlockId,
        columns: bool,
        first: usize,
        last: usize,
    },
    TableMenu(TableAction),
    /// Removes what a copy took.
    Cut(ClipMedia),
    /// Blocks of a copy, with the ids of their media that the app still has.
    Paste {
        blocks: Vec<Block>,
        present_media: Vec<String>,
    },
    PasteText(String),
    Open(Document),
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Joins {
    Nothing,
    Typing,
    Deleting,
}

pub(crate) struct Before {
    blocks: Vec<Block>,
    anchor: usize,
    head: usize,
}

impl Before {
    pub(crate) fn new(blocks: Vec<Block>, anchor: usize, head: usize) -> Self {
        Self { blocks, anchor, head }
    }
}

struct Change {
    _numbers: Rc<Vec<u32>>,
    kept_before: usize,
    kept_after: usize,
    blocks: Vec<Block>,
    anchor: usize,
    head: usize,
}

pub struct Editor {
    pub(crate) numbers: Numbers,
    pub(crate) document: Document,
    pub(crate) anchor: usize,
    pub(crate) head: usize,
    history: History<Change>,
    pub(crate) pending: Option<Before>,
    pub(crate) run: Option<(Joins, usize)>,
    pub(crate) marked: Option<Composition>,
    pub(crate) composing_as: Option<u32>,
    pub(crate) original: Option<Before>,
    pub(crate) continues_composition: bool,
    made: u64,
    pub(crate) typed_as: Option<u32>,
    pub(crate) tile: Option<(BlockId, usize)>,
    pub(crate) table_selection: Option<TableSelection>,
    pub(crate) told: Told,
    pub(crate) kept: Kept,
}

fn change(before: Before, after: &[Block], kept: &mut Kept) -> Change {
    let old = before.blocks;
    let kept_before = old.iter().zip(after).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(after.len()) - kept_before;
    let kept_after = old.iter().rev().zip(after.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let mut blocks = old;
    blocks.truncate(blocks.len() - kept_after);
    blocks.drain(..kept_before);
    let _numbers = keep(kept, &blocks);
    Change { _numbers, kept_before, kept_after, blocks, anchor: before.anchor, head: before.head }
}

impl Editor {
    pub fn new(numbers: Numbers, document: Document) -> Self {
        let made = 0;
        let mut editor = Self {
            numbers,
            document,
            anchor: 0,
            head: 0,
            history: History::new(STEPS),
            pending: None,
            run: None,
            made,
            typed_as: None,
            tile: None,
            marked: None,
            composing_as: None,
            original: None,
            continues_composition: false,
            table_selection: None,
            told: Told::default(),
            kept: Kept::new(),
        };
        editor.mend();
        editor
    }

    pub fn numbers_mut(&mut self) -> &mut Numbers {
        &mut self.numbers
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.anchor, self.head)
    }

    pub fn table_selection(&self) -> Option<&TableSelection> {
        self.table_selection.as_ref()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo(true, self.pending.is_some())
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo(self.pending.is_none())
    }

    pub fn execute(&mut self, command: Command) {
        let composes = matches!(command, Command::InsertText(_) | Command::Mark { .. } | Command::CancelMarked);
        // The view hands Return during a composition to the input method, which answers with a new line.
        let command = match command {
            Command::Return { leaving_block: false } if self.marked.is_some() => Command::InsertNewline,
            command => command,
        };
        let only_copies = matches!(command, Command::Cut(_)) && !self.has_selection();
        if !composes && !only_copies && !matches!(command, Command::TypeAs(_)) {
            self.marked = None;
        }
        match command {
            Command::Select { anchor, head } => {
                let end = self.document.size();
                (self.anchor, self.head) = (anchor.min(end), head.min(end));
                self.typed_as = None;
                self.table_selection = None;
            }
            Command::InsertText(text) => self.insert_composed(&text),
            Command::InsertNewline => self.insert_newline(),
            Command::Return { leaving_block } => self.insert_return(leaving_block),
            Command::DeleteBackward => self.delete_backward(),
            Command::DeleteForward => self.delete_forward(),
            Command::Restyle(targets) => self.restyle(targets),
            Command::TypeAs(number) => self.type_as(number),
            Command::SetParagraphStyle(style) => self.set_style(style),
            Command::SetList(marker) => self.set_list(marker),
            Command::ToggleChecklist(id) => self.toggle_checklist(id),
            Command::Indent => self.change_indent(true),
            Command::Outdent => self.change_indent(false),
            Command::ToggleCollapsed(id) => self.toggle_collapsed(id),
            Command::Quote => self.wrap_in_quote(),
            Command::PullQuote => self.make_pull_quote(),
            Command::CodeBlock => self.make_code_block(),
            Command::SetCodeLanguage(language) => self.set_code_language(&language),
            Command::InsertMedia { kind, media_id } => self.insert_media(kind, media_id),
            Command::InsertGroup { kind, media_ids } => self.insert_group(kind, media_ids),
            Command::AddToGroup { block, media_ids } => self.add_to_group(&block, media_ids),
            Command::SetGroupKind { block, kind } => self.set_group_kind(&block, kind),
            Command::GroupFromMedia { block, kind, adding } => self.group_from_media(&block, kind, adding),
            Command::SelectTile { block, tile } => self.select_tile(block, tile),
            Command::RemoveTile { block, tile } => self.remove_tile(&block, tile),
            Command::ReplaceMedia { block, tile, media_id } => self.replace_media(&block, tile, media_id),
            Command::SetMediaSpoiler { block, tile, spoiler } => self.set_media_spoiler(&block, tile, spoiler),
            Command::RemoveMedia(block) => self.remove_media(&block),
            Command::InsertButtonRow(button) => self.insert_button_row(button),
            Command::AppendButton { row, button } => self.append_button(&row, button),
            Command::AlignButtons { row, alignment } => self.align_buttons(&row, alignment),
            Command::DeleteButtonRow(row) => self.delete_button_row(&row),
            Command::InsertAtom { number, replacing } => self.insert_atom(number, replacing),
            Command::InsertInlineButton(number) => self.insert_inline_button(number),
            Command::ReplaceAtom { at, number } => self.replace_atom(at, number),
            Command::Move { movement, extending } => self.move_caret(movement, extending),
            Command::DeleteTo { movement, forward } => self.delete_to(movement, forward),
            Command::Tab { backwards } => self.move_to_cell(!backwards),
            Command::Vertical(key) => self.move_vertically(key),
            Command::LineKey { forward, extending, starts } => self.move_along_line(forward, extending, &starts),
            Command::SelectWord { at } => self.select_word(at),
            Command::SelectParagraph { at } => self.select_paragraph(at),
            Command::SelectAll => self.select_all(),
            Command::Mark { text, selected } => self.mark(&text, selected),
            Command::Unmark => {}
            Command::CancelMarked => self.cancel_composition(),
            Command::InsertTable { rows, columns } => self.insert_table(rows, columns),
            Command::InsertRow { above } => self.insert_table_row(above),
            Command::InsertColumn { left } => self.insert_table_column(left),
            Command::DeleteRows => self.delete_table_selection(false),
            Command::DeleteColumns => self.delete_table_selection(true),
            Command::SetColumnAlignment(alignment) => self.set_column_alignment(alignment),
            Command::SetCellBackground(color) => self.set_cell_background(color),
            Command::ToggleTableBordered => self.toggle_table_bordered(),
            Command::ToggleTableCompact => self.toggle_table_compact(),
            Command::SelectTable { table, columns, first, last } => self.select_table(table, columns, first, last),
            Command::TableMenu(action) => self.table_menu(action),
            Command::Cut(media) => self.cut(media),
            Command::Paste { blocks, present_media } => self.paste(blocks, &present_media),
            Command::PasteText(text) => self.paste_text(&text),
            Command::Open(document) => self.open(document),
            Command::Undo => self.step(Phase::Undoing),
            Command::Redo => self.step(Phase::Redoing),
        }
    }

    pub(crate) fn new_id(&mut self) -> BlockId {
        self.made += 1;
        BlockId(format!("new{}", self.made))
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub(crate) fn from(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub(crate) fn to(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub(crate) fn place(&mut self, position: usize) {
        (self.anchor, self.head) = (position, position);
    }

    pub(crate) fn set_caret(&mut self, position: usize) {
        self.place(position);
        self.typed_as = None;
        self.table_selection = None;
    }

    pub(crate) fn editing(&mut self, joins: Joins, replacing_selection: bool, body: impl FnOnce(&mut Self)) {
        let caret = self.head;
        let continues = joins != Joins::Nothing && self.anchor == caret && self.run == Some((joins, caret));
        let original = self.original.take();
        if !continues && !self.continues_composition {
            self.close();
            let current = || Before::new(self.document.blocks.clone(), self.anchor, self.head);
            self.pending = Some(original.unwrap_or_else(current));
        } else {
            self.original = original;
        }
        if replacing_selection && self.has_selection() {
            self.replace_selection("");
        }
        body(self);
        self.run = (joins != Joins::Nothing && self.anchor == self.head).then_some((joins, self.head));
    }

    pub(crate) fn waiting_blocks(&self) -> impl Iterator<Item = &[Block]> {
        let pending = self.pending.as_ref().map(|before| before.blocks.as_slice());
        pending.into_iter().chain(self.marked.as_ref().map(|marked| marked.before()))
    }

    pub(crate) fn forget_steps(&mut self) {
        self.history.clear();
        (self.pending, self.run, self.marked, self.typed_as) = (None, None, None, None);
        (self.tile, self.table_selection) = (None, None);
    }

    fn mend(&mut self) {
        self.made = self.document.highest_made_id().max(self.made);
        Mend::new(&mut self.made, self.numbers.empty.paragraph).document(&mut self.document.blocks);
    }

    /// Fits the editor to a document it was just given.
    pub(crate) fn restart(&mut self) {
        self.mend();
        let size = self.document.size();
        (self.anchor, self.head) = (self.anchor.min(size), self.head.min(size));
    }

    fn close(&mut self) {
        if let Some(before) = self.pending.take() {
            self.history.add(None, change(before, &self.document.blocks, &mut self.kept));
        }
    }

    fn step(&mut self, phase: Phase) {
        let possible = match phase {
            Phase::Redoing => self.can_redo(),
            _ => self.can_undo(),
        };
        if !possible {
            return;
        }
        self.close();
        self.run = None;
        let Self { history, document, anchor, head, kept, .. } = self;
        history.apply(
            phase,
            true,
            |_| {},
            |history, step| {
                let mut change = step.value;
                let end = document.blocks.len() - change.kept_after;
                let blocks = std::mem::take(&mut change.blocks);
                let replaced: Vec<Block> = document.blocks.splice(change.kept_before..end, blocks).collect();
                let _numbers = keep(kept, &replaced);
                let back = Change { _numbers, blocks: replaced, anchor: *anchor, head: *head, ..change };
                let size = document.size();
                (*anchor, *head) = (change.anchor.min(size), change.head.min(size));
                history.add(None, back);
            },
        );
    }
}
