use super::{
    Point,
    characters::{Characters, WordMap},
    clipboard::{Clipboard, ClipboardCall, Command, Permissions},
    field::{EditKind, FieldError, TextEdit},
};
use crate::model::{ActionId, Frame};
use std::ffi::CStr;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default)]
pub struct FieldActions {
    pub plain: bool,
    pub line_limit: i64,
    pub secure: bool,
    pub secret: bool,
    pub tap: Option<ActionId>,
    pub remove: Option<ActionId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Pass,
    Handled,
    Newline,
    Remove(ActionId),
    SubmitSecret,
    Submit(ActionId),
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldCommand {
    #[default]
    Other,
    Cancel,
    DeleteBackward,
    Submit,
}

impl FieldCommand {
    pub fn named(selector: &str) -> Self {
        match selector {
            "cancelOperation:" => Self::Cancel,
            "deleteBackward:" => Self::DeleteBackward,
            "insertNewline:" => Self::Submit,
            _ => Self::Other,
        }
    }
}

impl FieldActions {
    pub fn takes_lines(self) -> bool {
        self.plain && self.line_limit >= 2 && !self.secure
    }
    pub fn step(self, selector: &str, breaks_line: bool, empty: impl FnOnce() -> bool) -> Step {
        match FieldCommand::named(selector) {
            FieldCommand::DeleteBackward => match self.remove {
                Some(id) if empty() => Step::Remove(id),
                _ => Step::Pass,
            },
            FieldCommand::Submit if breaks_line && self.takes_lines() => Step::Newline,
            FieldCommand::Submit if self.secret => Step::SubmitSecret,
            FieldCommand::Submit => self.tap.map_or(Step::Handled, Step::Submit),
            _ => Step::Pass,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Unit {
    Selection,
    Character,
    Word,
    Line,
    Paragraph,
}

impl Unit {
    pub(super) fn erased_by(selector: &str) -> Option<(Self, bool)> {
        Some(match selector {
            "delete:" => (Self::Selection, false),
            "deleteBackward:" | "deleteBackwardByDecomposingPreviousCharacter:" => (Self::Character, true),
            "deleteForward:" => (Self::Character, false),
            "deleteWordBackward:" => (Self::Word, true),
            "deleteWordForward:" => (Self::Word, false),
            "deleteToBeginningOfLine:" => (Self::Line, true),
            "deleteToEndOfLine:" => (Self::Line, false),
            "deleteToBeginningOfParagraph:" => (Self::Paragraph, true),
            "deleteToEndOfParagraph:" => (Self::Paragraph, false),
            _ => return None,
        })
    }
}

pub static FIELD_KEYS: &[(&CStr, &CStr)] = &[
    (c"moveUp:", c"up"),
    (c"moveDown:", c"down"),
    (c"insertTab:", c"tab"),
    (c"insertBacktab:", c"tab"),
    (c"scrollPageUp:", c"pageUp"),
    (c"pageUp:", c"pageUp"),
    (c"scrollPageDown:", c"pageDown"),
    (c"pageDown:", c"pageDown"),
    (c"cancelOperation:", c"escape"),
];

#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionKind {
    #[default]
    None,
    Character,
    Vertical,
    Word,
    Line,
    Paragraph,
    ParagraphStep,
    ParagraphForward,
    Document,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    pub kind: MotionKind,
    pub forward: bool,
    pub visual: bool,
    pub page: bool,
    pub extending: bool,
}

impl Motion {
    pub fn selector(selector: &str) -> Option<Self> {
        let base = selector.strip_suffix(':')?;
        let name = base.strip_suffix("AndModifySelection").unwrap_or(base);
        let unit = match name {
            "pageUp" | "pageDown" => name,
            _ => name.strip_prefix("move").filter(|s| !s.starts_with("page"))?,
        };
        Self::new(unit, name != base)
    }

    fn command(selector: &str) -> Option<Self> {
        Self::selector(selector.strip_prefix("move").filter(|s| s.starts_with("page")).unwrap_or(selector))
    }

    pub(super) fn line_command(selector: &str, marked: bool) -> Option<Self> {
        if let Some((Unit::Line, backward)) = Unit::erased_by(selector) {
            return (!marked || !backward).then_some(Self { kind: MotionKind::Line, forward: !backward, ..Self::default() });
        }
        Self::command(selector).filter(|m| matches!(m.kind, MotionKind::Line | MotionKind::Vertical))
    }

    fn new(unit: &str, extending: bool) -> Option<Self> {
        let (kind, forward, visual) = match unit {
            "Left" | "Right" => (MotionKind::Character, unit == "Right", true),
            "Backward" | "Forward" => (MotionKind::Character, unit == "Forward", false),
            "Up" | "Down" | "pageUp" | "pageDown" => (MotionKind::Vertical, unit.ends_with("Down"), false),
            "WordLeft" | "WordRight" => (MotionKind::Word, unit == "WordRight", true),
            "WordBackward" | "WordForward" => (MotionKind::Word, unit == "WordForward", false),
            "ToLeftEndOfLine" | "ToRightEndOfLine" => (MotionKind::Line, unit == "ToRightEndOfLine", true),
            "ToBeginningOfLine" | "ToEndOfLine" => (MotionKind::Line, unit == "ToEndOfLine", false),
            "ToBeginningOfParagraph" | "ToEndOfParagraph" => (MotionKind::Paragraph, unit == "ToEndOfParagraph", false),
            "ParagraphBackward" | "ToNextParagraph" => (MotionKind::ParagraphStep, unit == "ToNextParagraph", false),
            "ParagraphForward" => (MotionKind::ParagraphForward, true, false),
            "ToBeginningOfDocument" | "ToEndOfDocument" => (MotionKind::Document, unit == "ToEndOfDocument", false),
            _ => return None,
        };
        Some(Self { kind, forward, visual, page: unit.starts_with("page"), extending })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Direction {
    pub origin: usize,
    pub forward: bool,
    pub collapse: bool,
}

pub fn direction(anchor: usize, head: usize, positive: bool, rtl: bool, extending: bool) -> Direction {
    let forward = positive != rtl;
    let collapse = !extending && anchor != head;
    let origin = if !collapse { head } else if forward { anchor.max(head) } else { anchor.min(head) };
    Direction { origin, forward, collapse }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Caret {
    pub index: usize,
    pub upstream: bool,
}

#[derive(Clone, Copy)]
pub struct PageMetrics {
    pub used_height: f64,
    pub visible_height: f64,
    pub line_height: f64,
}

pub trait TextGeometry {
    fn right_to_left(&self, at: usize) -> bool;
    fn visual_step(&self, from: Caret, right: bool) -> Option<Caret>;
    fn across_lines(&self, _from: Caret, _right: bool, _text: &str) -> Option<Caret> {
        None
    }
    fn line(&self, at: Caret) -> Range<usize>;
    fn caret(&self, at: Caret) -> Frame;
    fn closest(&self, point: Point) -> Caret;
    fn metrics(&self) -> PageMetrics;
}

#[derive(Default)]
pub struct Editing {
    pub windows: bool,
    pub mac: bool,
    pub field: bool,
    pub secure: bool,
    pub clipboard: Clipboard,
    words: WordMap,
    pub upstream: Option<usize>,
    pub goal: Option<Point>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Pass,
    Handled,
    Clipboard(ClipboardCall),
}

pub struct Context<'a, C, G> {
    pub rules: &'a C,
    pub geometry: &'a G,
    pub permissions: Permissions,
    pub session: u64,
    pub revision: u64,
}

fn capitalized(text: &str) -> String {
    let mut starts = true;
    text.chars().fold(String::new(), |mut out, c| {
        if starts { out.extend(c.to_uppercase()) } else { out.extend(c.to_lowercase()) }
        starts = if c.is_numeric() { starts } else { !c.is_alphabetic() && !matches!(c, '\'' | '\u{2019}') };
        out
    })
}

fn paragraph(text: &str, at: usize) -> (usize, usize, usize) {
    let mut start = 0;
    let mut index = 0;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let end = index;
        index += ch.len_utf16();
        if matches!(ch, '\n' | '\r' | '\u{2029}') {
            if ch == '\r' && chars.next_if_eq(&'\n').is_some() {
                index += 1;
            }
            if index > at {
                return (start, end.max(at), index);
            }
            start = index;
        }
    }
    (start, index, index)
}

fn lines_per_page(metrics: PageMetrics) -> i64 {
    let lines = (metrics.visible_height / super::swift_max(1., metrics.line_height)).floor();
    if lines.is_finite() && lines < i64::MAX as f64 {
        (lines as i64).max(2) - 1
    } else {
        1
    }
}

pub fn line_end(limit: usize, trailing: usize, length: usize) -> Caret {
    Caret { index: limit.saturating_sub(trailing), upstream: trailing == 0 && limit < length }
}

pub fn vertical_goal(
    caret: Frame,
    goal: Option<Point>,
    down: bool,
    page: bool,
    metrics: PageMetrics,
) -> (Point, bool) {
    let inset = if caret.height > 0. { (caret.height * 0.5).min(1.) } else { 1. };
    let next = if down { caret.y + caret.height + inset } else { caret.y - inset };
    let mut point = Point { x: goal.map_or(caret.x, |p| p.x), y: next };
    let inside = (0. ..metrics.used_height).contains(&next);
    if page && inside {
        let distance = lines_per_page(metrics) as f64 * metrics.line_height;
        let start = goal
            .filter(|p| p.y >= caret.y && p.y < caret.y + caret.height)
            .map_or(caret.y + caret.height * 0.5, |p| p.y);
        point.y = if down {
            (metrics.used_height - inset).min(next.max(start + distance))
        } else {
            0_f64.max(next.min(start - distance))
        };
    }
    (point, inside)
}

impl Editing {
    pub fn click_range(
        &mut self,
        edit: &TextEdit,
        rules: &impl Characters,
        offset: usize,
        clicks: i64,
    ) -> Result<Range<usize>, FieldError> {
        if clicks < 2 {
            return Ok(offset..offset);
        }
        if clicks == 2 && !self.secure {
            self.words.update_dictionary(rules, edit.text())?;
            return Ok(self.words.dictionary_word(offset));
        }
        if self.secure || !edit.multiline {
            return Ok(0..edit.length());
        }
        let (start, _, end) = paragraph(edit.text(), offset);
        Ok(start..end)
    }

    pub(super) fn set_caret(&mut self, caret: Caret) {
        self.upstream = caret.upstream.then_some(caret.index);
        self.goal = None;
    }

    pub fn reset_selection(&mut self) {
        self.set_caret(Caret::default());
    }

    pub fn caret(&self, edit: &TextEdit) -> Caret {
        Caret {
            index: edit.caret(),
            upstream: self.upstream == Some(edit.caret()),
        }
    }

    fn vertical(
        &mut self,
        edit: &TextEdit,
        geometry: &impl TextGeometry,
        origin: usize,
        down: bool,
        page: bool,
    ) -> Caret {
        if self.field && origin != edit.caret() {
            self.goal = None;
        }
        let caret = geometry.caret(Caret {
            index: origin,
            upstream: self.upstream == Some(origin) && edit.caret() == origin,
        });
        let (point, inside) = vertical_goal(caret, self.goal, down, page, geometry.metrics());
        self.goal = (!self.field || inside || self.windows && !page).then_some(point);
        geometry.closest(point)
    }

    fn target(
        &mut self,
        edit: &TextEdit,
        rules: &impl Characters,
        geometry: &impl TextGeometry,
        motion: Motion,
    ) -> Result<Caret, FieldError> {
        let caret = self.caret(edit);
        let at = caret.index;
        let secure_word = self.secure && motion.kind == MotionKind::Word;
        let rtl = motion.visual && !secure_word && geometry.right_to_left(at);
        let Direction { origin, forward, collapse } = direction(edit.anchor(), at, motion.forward, rtl, motion.extending);
        let index = match motion.kind {
            MotionKind::Vertical => return Ok(self.vertical(edit, geometry, origin, forward, motion.page)),
            MotionKind::Character if collapse => origin,
            MotionKind::Character => {
                if motion.visual
                    && let Some(step) = geometry
                        .visual_step(caret, motion.forward)
                        .or_else(|| geometry.across_lines(caret, motion.forward, edit.text()))
                    && edit.grapheme_boundary(rules, step.index, false)? == step.index
                {
                    return Ok(step);
                } else if forward {
                    edit.after(rules, at)?
                } else {
                    edit.before(rules, at)?
                }
            }
            MotionKind::Word if secure_word => if forward { edit.length() } else { 0 },
            MotionKind::Word => {
                self.words.update_dictionary(rules, edit.text())?;
                self.words.dictionary_step(edit, at, forward, self.windows)
            }
            MotionKind::Line => {
                let line = if self.field && collapse {
                    geometry.line(Caret { index: origin, upstream: caret.upstream && at == origin })
                } else {
                    geometry.line(caret)
                };
                if !forward {
                    line.start
                } else if line.is_empty() || line.end > edit.length() {
                    line.end
                } else {
                    let prefix = &edit.text()[..edit.byte(line.end)];
                    let trailing = if line.len() >= 2 && prefix.ends_with("\r\n") {
                        2
                    } else {
                        usize::from(prefix.ends_with(super::field_label::LINE_BREAKS))
                    };
                    return Ok(line_end(line.end, trailing, edit.length()));
                }
            }
            MotionKind::Paragraph => {
                let (start, end, _) = paragraph(edit.text(), at);
                if forward { end } else { start }
            }
            MotionKind::ParagraphStep if forward => paragraph(edit.text(), at).2,
            MotionKind::ParagraphStep => paragraph(edit.text(), at.saturating_sub(1)).0,
            MotionKind::ParagraphForward => {
                let (_, end, next) = paragraph(edit.text(), at);
                if end > at { end } else { paragraph(edit.text(), next).1 }
            }
            MotionKind::Document => if forward { edit.length() } else { 0 },
            MotionKind::None => return Err(FieldError::InvalidRange),
        };
        Ok(Caret { index, upstream: false })
    }

    pub fn moved(
        &mut self,
        edit: &mut TextEdit,
        rules: &impl Characters,
        geometry: &impl TextGeometry,
        motion: Motion,
    ) -> Result<(), FieldError> {
        let next = self.target(edit, rules, geometry, motion)?;
        let anchor = if motion.extending { edit.anchor() } else { next.index };
        edit.select(anchor, next.index);
        self.upstream = next.upstream.then_some(edit.caret());
        if motion.kind != MotionKind::Vertical {
            self.goal = None;
        }
        Ok(())
    }

    pub fn erased(
        &mut self,
        edit: &TextEdit,
        rules: &impl Characters,
        geometry: &impl TextGeometry,
        selector: &str,
    ) -> Result<Option<Range<usize>>, FieldError> {
        let Some((unit, backward)) = Unit::erased_by(selector) else {
            return Ok(None);
        };
        let (at, secure) = (edit.caret(), self.secure);
        if !edit.selection().is_empty() || unit == Unit::Selection {
            return Ok(Some(edit.selection()));
        }
        let mut to = |name| {
            let motion = Motion::new(name, false).ok_or(FieldError::InvalidRange)?;
            self.target(edit, rules, geometry, motion)
        };
        let edge = match (unit, backward) {
            (Unit::Selection, _) => at,
            (Unit::Character, true) if secure => edit.before(rules, at)?,
            (Unit::Character, true) => edit.erased_before(rules, at)?,
            (Unit::Character, false) => to("Forward")?.index,
            (Unit::Word, true) => to("WordBackward")?.index,
            (Unit::Word, false) => to("WordForward")?.index,
            (Unit::Line, true) => to("ToBeginningOfLine")?.index,
            (Unit::Line, false) => to("ToEndOfLine")?.index,
            (Unit::Paragraph, true) => to("ToBeginningOfParagraph")?.index,
            (Unit::Paragraph, false) => to("ToEndOfParagraph")?.index,
        };
        let edge = if unit == Unit::Word && !self.mac && !secure {
            self.words.deletion_edge(at, edge)
        } else {
            edge
        };
        Ok(Some(at.min(edge)..at.max(edge)))
    }

    pub fn perform<C: Characters, G: TextGeometry>(
        &mut self,
        edit: &mut TextEdit,
        ctx: &Context<'_, C, G>,
        selector: &str,
    ) -> Result<Answer, FieldError> {
        let rules = ctx.rules;
        let permissions = ctx.permissions;
        if let Some(motion) = Motion::command(selector) {
            edit.unmark(rules)?;
            self.moved(edit, rules, ctx.geometry, motion)?;
            return Ok(Answer::Handled);
        }
        match selector {
            "selectAll:" => {
                edit.unmark(rules)?;
                edit.select(0, edit.length());
            }
            "copy:" | "cut:" | "paste:" | "pasteAsPlainText:" => {
                let command = match selector {
                    "copy:" => Command::Copy,
                    "cut:" => {
                        if !permissions.editable {
                            return Ok(Answer::Pass);
                        }
                        let was_marked = edit.marked().is_some();
                        edit.unmark(rules)?;
                        if edit.selection().is_empty() && was_marked {
                            return Ok(Answer::Handled);
                        }
                        Command::Cut
                    }
                    _ => Command::Paste,
                };
                let call = self.clipboard.request(
                    command,
                    rules,
                    edit,
                    permissions,
                    ctx.session,
                    ctx.revision,
                )?;
                return Ok(call.map_or(Answer::Pass, Answer::Clipboard));
            }
            "uppercaseWord:" | "lowercaseWord:" | "capitalizeWord:" => {
                if !permissions.editable || !permissions.exports {
                    return Ok(Answer::Pass);
                }
                edit.unmark(rules)?;
                let mut words = WordMap::default();
                words.update(rules, edit.text())?;
                let range = if edit.selection().is_empty() { words.word_at(edit.caret()) } else { edit.selection() };
                let old = &edit.text()[edit.byte(range.start)..edit.byte(range.end)];
                if old.is_empty() {
                    return Ok(Answer::Pass);
                }
                let new = match selector {
                    "uppercaseWord:" => old.to_uppercase(),
                    "lowercaseWord:" => old.to_lowercase(),
                    _ => capitalized(old),
                };
                if new == old {
                    return Ok(Answer::Handled);
                }
                let end = range.start + new.encode_utf16().count();
                edit.end_group();
                if !edit.replace_range(rules, Some(range.clone()), &new, EditKind::Other)? {
                    return Ok(Answer::Handled);
                }
                edit.select(range.start, end);
                edit.redo_this_selection();
            }
            "undo:" | "redo:" => {
                if !permissions.editable {
                    return Ok(Answer::Pass);
                }
                if !self.field {
                    edit.unmark(rules)?;
                }
                edit.end_group();
                match selector {
                    "undo:" if edit.revertible() => edit.undo(),
                    "redo:" if edit.can_redo() => edit.redo(),
                    _ => return Ok(Answer::Pass),
                }
            }
            "insertNewline:"
            | "insertLineBreak:"
            | "insertParagraphSeparator:"
            | "insertNewlineIgnoringFieldEditor:"
            | "insertTab:"
            | "insertTabIgnoringFieldEditor:" => {
                if !permissions.editable {
                    return Ok(Answer::Pass);
                }
                let tab = matches!(selector, "insertTab:" | "insertTabIgnoringFieldEditor:");
                edit.replace(rules, if tab { "\t" } else { "\n" }, EditKind::Typing)?;
            }
            _ => {
                let Some((unit, backward)) = Unit::erased_by(selector) else {
                    return Ok(Answer::Pass);
                };
                let (kind, unused) = match unit {
                    Unit::Selection => (EditKind::Other, Answer::Pass),
                    _ => (EditKind::Deleting, Answer::Handled),
                };
                if !permissions.editable {
                    return Ok(unused);
                }
                let was_marked = edit.marked().is_some();
                if self.field && was_marked && backward {
                    if !self.secure && edit.preedit_replaces_selection() {
                        edit.undo();
                    } else {
                        edit.cancel();
                    }
                    self.reset_selection();
                    return Ok(Answer::Handled);
                }
                edit.unmark(rules)?;
                let selected = !edit.selection().is_empty();
                if !selected && unit == Unit::Selection {
                    return Ok(if was_marked { Answer::Handled } else { unused });
                }
                let range = self.erased(edit, rules, ctx.geometry, selector)?.unwrap_or_default();
                if range.is_empty() {
                    return Ok(Answer::Handled);
                }
                edit.replace_range(rules, Some(range), "", kind)?;
            }
        }
        self.reset_selection();
        Ok(Answer::Handled)
    }
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
