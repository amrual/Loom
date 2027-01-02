use super::{
    Point,
    caret::SyncedText,
    caret_places::{CaretPlaces, Letter},
    characters::{Characters, Clusters},
    clipboard::Permissions,
    editing::{Answer, Context, Editing, Motion, PageMetrics, TextGeometry},
    field::{EditKind, FieldEditor, FieldError, Grapheme, TextEdit},
    field_display::FieldSpot,
    field_spot::contains,
    text_drag::{Landing, TextDrag, dropped, flattened},
    field_drag::FieldDrag,
    input_keys::{System, editor_command, navigation},
    key_entry::Action,
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
    pickers::TimeValue,
    search,
};
use crate::{identity::InstanceId, model::Frame};
use std::{borrow::Cow, ops::Range};

pub use super::editing::Caret;

pub struct Segmented {
    pub clusters: fn(&str) -> Vec<usize>,
    pub words: fn(&str) -> Vec<usize>,
}

impl Characters for Segmented {
    fn dictionary_breaks(&self, text: &str) -> Cow<'_, [usize]> {
        Cow::Owned((self.words)(text))
    }

    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let mut at = 0;
        let mut found = Vec::new();
        for end in (self.clusters)(text) {
            if end == at {
                continue;
            }
            let cluster = text.get(at..end)?;
            let first = cluster.chars().next()?;
            found.push(Grapheme {
                bytes: cluster.len(),
                letter: first.is_alphabetic(),
                number: first.is_numeric(),
                decimal: crate::builtins::standard::decimal_digit(first).map(|d| d - b'0'),
                newline: matches!(
                    first,
                    '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
                ),
                whitespace: first.is_whitespace(),
            });
            at = end;
        }
        (at == text.len()).then_some(Cow::Owned(found))
    }
}

#[derive(Default)]
pub struct Row {
    pub units: Range<usize>,
    pub y: f64,
    pub height: f64,
    pub band: Option<[f64; 2]>,
    pub right_to_left: bool,
    pub places: CaretPlaces,
}

#[derive(Default)]
pub struct Rows {
    pub rows: Vec<Row>,
    pub area: Frame,
}

impl Rows {
    pub fn frame(&self, units: Range<usize>, upstream: bool) -> Frame {
        let covered = self.rows.iter().find_map(|row| {
            let (start, end) = (units.start.max(row.units.start), units.end.min(row.units.end));
            let across = (start < end).then(|| row.places.span(start..end))??;
            Some(Frame { x: across.start, y: row.y, width: across.end - across.start, height: row.height })
        });
        let laid = self.rows.last().map_or(0, |row| row.units.end);
        let found = covered.unwrap_or_else(|| self.place(Caret { index: units.start.min(laid), upstream }));
        let area = self.area;
        let across = [found.x, found.x + found.width].map(|x| x.max(area.x).min(area.x + area.width));
        let down = [found.y, found.y + found.height].map(|y| y.max(area.y).min(area.y + area.height));
        Frame { x: across[0], y: down[0], width: across[1] - across[0], height: down[1] - down[0] }
    }

    pub(crate) fn row(&self, at: Caret) -> Option<(usize, &Row)> {
        let found = if at.upstream {
            self.rows.iter().position(|r| r.units.end >= at.index)
        } else {
            self.rows.iter().rposition(|r| r.units.start <= at.index)
        };
        let i = found.unwrap_or_else(|| self.rows.len().saturating_sub(1));
        self.rows.get(i).map(|r| (i, r))
    }

    fn is_laid_for(&self, edit: &TextEdit, page: bool) -> bool {
        let Some(last) = self.rows.last() else { return false };
        if !edit.multiline {
            return last.units.end == edit.length();
        }
        let (from, to) = if page {
            (0, last.units.end)
        } else {
            let selection = edit.selection();
            let first = self.rows.partition_point(|row| row.units.end < selection.start);
            let after = self.rows.partition_point(|row| row.units.start <= selection.end);
            let from = first.checked_sub(2).map_or(0, |i| self.rows[i].units.end);
            let to = self.rows.get(after + 1).map_or(last.units.end, |row| row.units.start);
            (from, to)
        };
        let within = |end| from < end && end <= to;
        let mut gaps = self.rows.windows(2)
            .map(|pair| pair[0].units.end..pair[1].units.start)
            .filter(|gap| !gap.is_empty() && within(gap.end));
        let mut chars = edit.text().chars().peekable();
        let mut units = 0;
        while let Some(ch) = chars.next() {
            let start = units;
            units += ch.len_utf16();
            if super::field_label::LINE_BREAKS.contains(&ch) {
                if ch == '\r' && chars.next_if_eq(&'\n').is_some() {
                    units += 1;
                }
                if within(units) && !gaps.next().is_some_and(|gap| gap.end == units && (start..units).contains(&gap.start)) {
                    return false;
                }
            }
        }
        units == last.units.end && gaps.next().is_none()
    }

    fn rebroken(&self, rules: &impl Characters, edit: &TextEdit) -> Result<Self, FieldError> {
        let length = edit.length();
        let (tail, laid) = (length - edit.caret(), self.rows.last().map_or(0, |row| row.units.end));
        let wraps = self.rows.windows(2).filter(|pair| pair[0].units.end == pair[1].units.start).map(|pair| {
            let (start, after) = (pair[1].units.start, laid - pair[1].units.start);
            if after <= tail { length - after } else { start.min(edit.caret()) }
        });
        let (mut wraps, height) = (wraps.peekable(), self.rows.first().map_or(1., |row| row.height));
        let (mut rows, mut letters, mut start, mut at) = (Vec::new(), Vec::<Letter>::new(), 0, 0);
        let right_to_left = self.right_to_left(edit.caret().min(laid));
        let mut close = |units, letters: &mut Vec<Letter>, continued| {
            let (y, places) = (rows.len() as f64 * height, CaretPlaces::new(letters, false, continued));
            rows.push(Row { units, y, height, places, right_to_left, ..Row::default() });
            letters.clear();
        };
        for (text, cluster) in Clusters::new(rules, edit.text())? {
            let next = at + text.encode_utf16().count();
            if wraps.next_if(|&wrap| wrap <= at).is_some() && start < at && !cluster.newline {
                close(start..at, &mut letters, true);
                start = at;
            }
            if cluster.newline {
                close(start..at, &mut letters, false);
                start = next;
            } else {
                let leading = letters.len() as f64;
                letters.push(Letter { start: at, end: next, leading, trailing: leading + 1., rtl: false });
            }
            at = next;
        }
        close(start..at, &mut letters, false);
        Ok(Self { rows, area: self.area })
    }

    fn top(&self) -> f64 {
        self.rows.first().map_or(0., |row| row.y)
    }

    fn place(&self, at: Caret) -> Frame {
        let Some((_, row)) = self.row(at) else {
            return Frame { x: 0., y: 0., width: 1., height: 0. };
        };
        let x = row.places.place(at.index).map_or(0., |place| place.x);
        Frame { x, y: row.y, width: 1., height: row.height }
    }

    fn upstream(&self, row: usize, unit: usize) -> bool {
        row + 1 < self.rows.len() && self.rows[row].units.end == unit
    }

    pub fn caret_at(&self, point: Point) -> Option<usize> {
        let row = self.rows.iter().min_by(|a, b| {
            let a = (a.y + a.height / 2. - point.y).abs();
            let b = (b.y + b.height / 2. - point.y).abs();
            a.total_cmp(&b)
        })?;
        let places = row.places.places().iter();
        let nearest = places.min_by(|a, b| (a.x - point.x).abs().total_cmp(&(b.x - point.x).abs()));
        Some(nearest.map_or(row.units.start, |place| place.unit))
    }
}

impl TextGeometry for Rows {
    fn right_to_left(&self, at: usize) -> bool {
        self.row(Caret {
            index: at,
            upstream: false,
        })
        .is_some_and(|(_, r)| r.right_to_left)
    }

    fn visual_step(&self, from: Caret, right: bool) -> Option<Caret> {
        let (i, row) = self.row(from)?;
        let x = row.places.place(from.index)?.x;
        let next = row.places.stop(Some(from.index), x, right)?;
        Some(Caret {
            index: next.unit,
            upstream: self.upstream(i, next.unit),
        })
    }

    fn across_lines(&self, from: Caret, right: bool, text: &str) -> Option<Caret> {
        let two_way = |row: &Row| row.right_to_left || !row.places.places().windows(2).all(|pair| pair[0].unit < pair[1].unit);
        if self.rows.len() < 2 || !self.rows.iter().any(two_way) {
            return None;
        }
        let (i, row) = self.row(from)?;
        if !row.units.contains(&from.index) && row.units.end != from.index {
            return None;
        }
        let continues = |i: usize| {
            self.rows
                .get(i + 1)
                .is_some_and(|next| self.rows[i].units.end == next.units.start)
        };
        let mut at = i;
        let next = loop {
            let Some(next) = super::field_spot::adjacent_line(at, self.rows.len(), right, text, continues, |line| self.rows[line].right_to_left) else {
                return Some(from);
            };
            // A prefix on its own line holds no place for the caret.
            if !(self.rows[next].units.is_empty() && continues(next)) {
                break next;
            }
            at = next;
        };
        let row = &self.rows[next];
        let stops = row.places.stops();
        let entry = if right { stops.first() } else { stops.last() };
        let index = entry.map_or(row.units.start, |place| place.unit);
        Some(Caret {
            index,
            upstream: self.upstream(next, index),
        })
    }

    fn line(&self, at: Caret) -> Range<usize> {
        self.row(at).map_or(0..0, |(_, r)| r.units.clone())
    }

    fn caret(&self, at: Caret) -> Frame {
        let place = self.place(at);
        Frame { y: place.y - self.top(), ..place }
    }

    fn closest(&self, point: Point) -> Caret {
        if self.rows.is_empty() || point.y < 0. {
            return Caret::default();
        }
        let y = point.y + self.top();
        let Some((i, row)) = self.rows.iter().enumerate().find(|(_, r)| y < r.y + r.height) else {
            let index = self.rows.last().map_or(0, |r| r.units.end);
            return Caret { index, upstream: false };
        };
        let nearest = row
            .places
            .places()
            .iter()
            .min_by(|a, b| (a.x - point.x).abs().total_cmp(&(b.x - point.x).abs()));
        let index = nearest.map_or(row.units.start, |p| p.unit);
        Caret {
            index,
            upstream: self.upstream(i, index),
        }
    }

    fn metrics(&self) -> PageMetrics {
        PageMetrics {
            used_height: self.rows.last().map_or(0., |r| r.y + r.height - self.top()),
            visible_height: self.area.height,
            line_height: match self.rows.as_slice() {
                [first, second, ..] => second.y - first.y,
                rows => rows.first().map_or(0., |row| row.height),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub point: Point,
    pub clicks: i64,
    pub extends: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    Caret,
    All,
    EmptyCell,
}

#[derive(Clone, Copy, Debug)]
pub enum InputTarget<'a> {
    Name(&'a str),
    Within(&'a str),
    Mounted(crate::identity::InstanceId),
}

#[derive(Clone, Copy, Debug)]
pub enum Typed<'a> {
    Key {
        code: u16,
        letter: Option<&'a str>,
        flags: u32,
    },
    Text(&'a str),
    Paste(&'a str),
    Marked {
        text: &'a str,
        start: usize,
        end: usize,
    },
    Replace {
        range: [usize; 2],
        text: &'a str,
        marked: Option<[usize; 2]>,
    },
    Select([usize; 2]),
    SelectUpstream([usize; 2]),
    Unmark,
    Focus(Option<usize>, Option<Press>),
    Find(InputTarget<'a>, Found),
    Drag(Press),
    Caret { offset: usize, clicks: i64 },
    Reach(usize),
    Place { caret: Caret, extends: bool },
    Drop { point: Point, offset: Option<usize>, flags: u32 },
    Land { point: Point, offset: Option<usize>, text: &'a str },
    /// The cross or the spinner of a search that doesn't have the keyboard.
    CancelSearch(InstanceId),
}

impl Typed<'_> {
    pub fn hit(caret: Caret, clicks: i64, extends: bool) -> Self {
        if clicks > 1 {
            Self::Caret {
                offset: caret.index,
                clicks,
            }
        } else if extends && !caret.upstream {
            Self::Reach(caret.index)
        } else {
            Self::Place { caret, extends }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Report<'a> {
    Time(TimeValue),
    Entry(Action<'a>),
    Submit(String),
    Finished(String),
    Secret(String, String),
    Remove,
    Code(String, &'static str),
}

#[derive(Debug, PartialEq)]
pub enum Keeper {
    Slot(u32),
    Name(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome<'a> {
    pub handled: bool,
    pub copied: Option<String>,
    pub stored: Option<(Keeper, String)>,
    pub returned: bool,
    pub left: bool,
    pub refused: bool,
    pub reports: Vec<(usize, Report<'a>)>,
}

enum HeldText {
    Moving(Box<TextDrag>),
    Cancelled,
}

pub struct Typing {
    pub identity: InstanceId,
    pub editor: FieldEditor,
    pub drag: FieldDrag,
    pub(crate) secret: bool,
    pub is_search: bool,
    pub send_command: Option<bool>,
    held_text: Option<HeldText>,
    pub synced: SyncedText,
    editing: Editing,
    goal_is_rebroken: bool,
}

impl Typing {
    pub fn new(
        identity: InstanceId,
        text: &str,
        multiline: bool,
        limit: usize,
        system: System,
    ) -> Self {
        Self::field(identity, text, multiline, limit, system, false)
    }

    pub(crate) fn field(identity: InstanceId, text: &str, multiline: bool, limit: usize, system: System, secure: bool) -> Self {
        let mut editing = Editing::default();
        editing.secure = secure;
        editing.windows = system == System::Windows;
        editing.mac = system == System::Mac;
        editing.field = true;
        let mut editor = FieldEditor::new(text, multiline, limit, 1);
        if limit != 0 && text.len() > limit {
            editor.edit.follow_limit(limit, text, secure);
        }
        Self {
            identity,
            editor,
            drag: FieldDrag::default(),
            secret: secure,
            is_search: false,
            send_command: None,
            held_text: None,
            synced: SyncedText { text: if secure { String::new() } else { text.to_owned() } },
            goal_is_rebroken: false,
            editing,
        }
    }

    pub fn secure(&self) -> bool {
        self.editing.secure
    }

    pub fn follow(&mut self, rules: &impl Characters, text: &str) -> Result<(), FieldError> {
        if self.secure() {
            let typed = self.editor.edit.text();
            if typed != text && !(self.is_search && search::query(typed) == text) {
                self.editor.edit.reset(text);
                self.editing.reset_selection();
            }
        } else if self.is_search && self.editor.edit.marked().is_none()
            && (self.editor.edit.text() == text || search::query(self.editor.edit.text()) == text)
        {
            search::query(text).clone_into(&mut self.synced.text);
        } else if self.editor.edit.marked().is_none() && self.synced.receive(rules, &mut self.editor, text)? {
            self.editing.reset_selection();
            self.keep_side();
        }
        Ok(())
    }

    pub(crate) fn keep_side(&mut self) {
        self.editor.edit.upstream = self.editing.caret(&self.editor.edit).upstream;
    }

    pub(crate) fn tab_to(&mut self, identity: InstanceId, text: &str, multiline: bool, secure: bool) {
        self.editing.secure = secure;
        self.secret = secure;
        if self.identity != identity {
            self.identity = identity;
            self.editor = FieldEditor::new(text, multiline, 0, 1);
        } else if self.synced.text != text {
            self.editor.edit.reset(text);
        }
        self.drag = FieldDrag::default();
        self.held_text = None;
        if secure { self.synced.text.clear() } else { text.clone_into(&mut self.synced.text) }
        let edit = &mut self.editor.edit;
        edit.select(0, edit.length());
        self.editing.reset_selection();
        self.keep_side();
    }

    pub fn hold_selection(&mut self, press: Press, offset: usize, rows: &Rows) -> bool {
        let edit = &self.editor.edit;
        if press.clicks != 1 || press.extends || self.secret || edit.marked().is_some() || edit.selection().is_empty() {
            return false;
        }
        let Some((line, row)) = rows.rows.iter().enumerate().find(|(_, row)| (row.y..row.y + row.height).contains(&press.point.y)) else { return false };
        let selection = edit.selection();
        let units = selection.start.max(row.units.start)..selection.end.min(row.units.end);
        if units.is_empty() || !contains(rows.frame(units.clone(), false), press.point) || !row.places.covers(units, press.point.x) {
            return false;
        }
        let spot = FieldSpot { offset, line, at_glyph: true };
        self.held_text = Some(HeldText::Moving(Box::new(TextDrag::new(self.identity, spot, press.point, edit))));
        true
    }

    pub fn holds_text(&self) -> bool {
        self.held_text.is_some()
    }

    pub fn lift_text(&mut self, point: Point) -> bool {
        if let Some(HeldText::Moving(drag)) = &mut self.held_text {
            drag.lift(point);
        }
        self.holds_text()
    }

    pub fn active_drag(&self) -> Option<&TextDrag> {
        let HeldText::Moving(drag) = self.held_text.as_ref()? else { return None };
        drag.is_active().then_some(drag)
    }

    pub(crate) fn cancel_text_drag(&mut self) {
        self.drag.release();
        self.held_text = Some(HeldText::Cancelled);
    }

    pub(crate) fn cancel_active_drag(&mut self) -> bool {
        let active = self.active_drag().is_some();
        if matches!(self.held_text, Some(HeldText::Moving(_))) {
            self.cancel_text_drag();
        }
        active
    }

    pub(crate) fn take_drag(&mut self) -> Option<Box<TextDrag>> {
        self.drag.release();
        let HeldText::Moving(drag) = self.held_text.take()? else { return None };
        (!self.secret && drag.is_current(Some((self.identity, &self.editor.edit)))).then_some(drag)
    }

    pub(crate) fn land(&mut self, drag: &mut TextDrag, rules: &impl Characters, point: Point, offset: usize, flags: u32) -> Result<bool, FieldError> {
        if self.secret { return Ok(false) }
        drag.leave(point, flags);
        drag.aim(Landing { field: self.identity, spot: FieldSpot { offset, ..drag.pressed() } });
        if drag.landing().is_none() { return Ok(false) }
        let edit = &mut self.editor.edit;
        let Some(next) = dropped(edit, rules, drag.text(), offset, drag.moved(), self.is_search)? else { return Ok(false) };
        *edit = next;
        Ok(true)
    }

    pub fn release_press(&mut self) {
        self.held_text = None;
        self.drag.release();
    }

    pub fn apply<'t>(
        &mut self,
        rules: &impl Characters,
        rows: &Rows,
        system: System,
        input: Typed<'t>,
    ) -> Result<Outcome<'t>, FieldError> {
        let mut out = Outcome {
            handled: true,
            ..Outcome::default()
        };
        if self.holds_text() && !matches!(input, Typed::Drop { .. }) {
            if matches!(input, Typed::Key { code, .. } if navigation(code) == Some("escape")) {
                if self.cancel_active_drag() {
                    return Ok(out);
                }
            } else {
                self.release_press();
            }
        }
        let keeps_view = match input {
            Typed::Focus(..) | Typed::Find(..) | Typed::CancelSearch(_) | Typed::Drag(_) | Typed::Caret { .. } | Typed::Reach(_) | Typed::Place { .. } => true,
            Typed::Key { code, letter, flags } => matches!(editor_command(system, code, letter, flags), None | Some("copy:")),
            Typed::Text(_) | Typed::Paste(_) | Typed::Marked { .. } | Typed::Replace { .. } | Typed::Select(_) | Typed::SelectUpstream(_) | Typed::Unmark | Typed::Drop { .. } | Typed::Land { .. } => false,
        };
        if !keeps_view {
            self.drag.show_caret();
        }
        let (secure, secret) = (self.secure(), self.secret);
        let (selection, empty) = (self.editor.edit.selection(), self.editor.edit.text().is_empty());
        let accepts = |text: &str| text.is_empty() || !self.is_search || search::accepts(Some(text), selection.clone(), empty);
        let line = |text: &'t str| if self.is_search { flattened(text) } else { Cow::Borrowed(text) };
        let unit = |offset| if secure { self.editor.edit.utf16_for_character(rules, offset) } else { Ok(offset) };
        match input {
            Typed::Marked { .. } | Typed::Replace { marked: Some(_), .. } if secret => {}
            Typed::Text(text) | Typed::Paste(text) | Typed::Replace { text, marked: None, .. } if !accepts(text) => {}
            Typed::Text(text) | Typed::Paste(text) => {
                let text = line(text);
                let pasted = matches!(input, Typed::Paste(_));
                let edit = &mut self.editor.edit;
                if text.is_empty() {
                    edit.cancel();
                } else if pasted {
                    let text = edit.paste_text(rules, &text)?;
                    edit.replace(rules, &text, EditKind::Other)?;
                } else {
                    edit.replace(rules, &text, EditKind::Typing)?;
                }
                self.editing.reset_selection();
            }
            Typed::Marked { text, start, end } => {
                let edit = &mut self.editor.edit;
                if text.is_empty() && !secure && edit.preedit_replaces_selection() {
                    edit.undo();
                } else {
                    edit.mark(text, Some(start..end));
                }
                self.editing.reset_selection();
            }
            Typed::Replace { range: [from, to], text, marked } => {
                let range = Some(unit(from)?..unit(to)?);
                let line = line(text);
                let edit = &mut self.editor.edit;
                match marked {
                    Some(_) if text.is_empty() && !secure && edit.preedit_replaces_selection() && range == edit.marked() => edit.undo(),
                    Some([start, end]) => edit.mark_range(range, text, Some(start..end)),
                    None => {
                        edit.replace_range(rules, range, &line, EditKind::Typing)?;
                    }
                }
                self.editing.reset_selection();
            }
            Typed::Select([start, end]) | Typed::SelectUpstream([start, end]) => {
                self.editor.edit.select(unit(start)?, unit(end)?);
                self.editing.reset_selection();
                if matches!(input, Typed::SelectUpstream(_)) {
                    self.editing.set_caret(Caret { index: self.editor.edit.caret(), upstream: true });
                }
            }
            Typed::Unmark => self.editor.edit.unmark(rules)?,
            Typed::Focus(..) | Typed::Find(..) | Typed::CancelSearch(_) => {
                self.drag.release();
                self.editor.edit.unmark(rules)?;
            }
            Typed::Place { caret, extends } => {
                let index = unit(caret.index)?;
                let edit = &mut self.editor.edit;
                edit.select(if extends { edit.anchor() } else { index }, index);
                self.editing.set_caret(Caret { index, ..caret });
                self.drag.unit = None;
            }
            Typed::Caret { offset, clicks } => {
                let offset = unit(offset)?;
                let edit = &mut self.editor.edit;
                let range = self.editing.click_range(edit, rules, offset, clicks)?;
                edit.select(range.start, range.end);
                self.editing.reset_selection();
                self.drag.unit = (clicks > 1 && self.drag.is_held()).then_some((clicks, range));
            }
            Typed::Drop { point, offset, flags } => {
                if let Some(mut drag) = self.take_drag() {
                    if !drag.is_active() {
                        let at = drag.pressed().offset;
                        self.editor.edit.select(at, at);
                    } else if let Some(offset) = offset {
                        self.land(&mut drag, rules, point, offset, flags)?;
                    }
                    self.editing.reset_selection();
                }
            }
            Typed::Land { offset, text, .. } => {
                let edit = &mut self.editor.edit;
                let next = match offset.filter(|_| !secret) {
                    Some(offset) => dropped(edit, rules, text, offset, None, self.is_search)?,
                    None => None,
                };
                out.handled = next.is_some();
                if let Some(next) = next {
                    *edit = next;
                    self.editing.reset_selection();
                }
            }
            Typed::Drag(_) => {}
            Typed::Reach(offset) => {
                let offset = unit(offset)?;
                let edit = &mut self.editor.edit;
                if let Some((clicks, pressed)) = &self.drag.unit {
                    let target = self.editing.click_range(edit, rules, offset, *clicks)?;
                    let end = pressed.end.max(target.end);
                    if target.start < pressed.start {
                        edit.select(end, target.start);
                    } else {
                        edit.select(pressed.start, end);
                    }
                } else {
                    edit.select(edit.anchor(), offset);
                }
                self.editing.reset_selection();
            }
            Typed::Key {
                code,
                letter,
                flags,
            } => {
                let edit = &mut self.editor.edit;
                match navigation(code) {
                    Some("escape") if edit.marked().is_some() => {
                        if !secure && edit.preedit_replaces_text() {
                            edit.undo();
                        } else {
                            edit.cancel();
                        }
                        self.editing.reset_selection();
                        return Ok(out);
                    }
                    Some("escape") => {
                        out.left = true;
                        return Ok(out);
                    }
                    Some("return") => {
                        edit.unmark(rules)?;
                        let sends = match self.send_command {
                            Some(command) => submits_with(command, flags),
                            None => !edit.multiline || flags & (SHIFT | OPTION) == 0 || flags & COMMAND != 0,
                        };
                        if sends {
                            out.returned = true;
                        } else if edit.multiline {
                            edit.replace(rules, "\n", EditKind::Typing)?;
                        }
                        self.editing.reset_selection();
                        return Ok(out);
                    }
                    _ => {}
                }
                let selector = letter.filter(|name| code == u16::MAX && name.ends_with(':'));
                let Some(command) = selector.or_else(|| editor_command(system, code, letter, flags)) else {
                    out.handled = false;
                    return Ok(out);
                };
                let single = !edit.multiline && (secure || rows.rows.len() <= 1);
                if command == "insertTab:" {
                    out.handled = false;
                    return Ok(out);
                }
                if single && matches!(command, "moveUp:" | "moveDown:") {
                    edit.unmark(rules)?;
                    let to = if command == "moveUp:" {
                        0
                    } else {
                        edit.length()
                    };
                    edit.select(to, to);
                    self.editing.reset_selection();
                    return Ok(out);
                }
                if matches!(command, "copy:" | "cut:") {
                    edit.unmark(rules)?;
                    if !secret && flags & COMMAND != 0 && !edit.selection().is_empty() {
                        out.copied = Some(edit.selected().to_owned());
                        if command == "cut:" {
                            edit.replace(rules, "", EditKind::Other)?;
                            self.editing.reset_selection();
                        }
                    }
                    return Ok(out);
                }
                let motion = Motion::line_command(command, edit.marked().is_some());
                if !secure && motion.is_some() && edit.marked().is_some() {
                    edit.unmark(rules)?;
                }
                let hidden;
                let mut is_rebroken = false;
                let geometry = if secure {
                    let whole = std::iter::once(Ok(0..edit.length()));
                    let line = |row: &Row| Ok(edit.utf16_for_character(rules, row.units.start)?..edit.utf16_for_character(rules, row.units.end)?);
                    let lines: Result<Vec<Range<usize>>, FieldError> = if rows.rows.len() > 1 { rows.rows.iter().map(line).collect() } else { whole.collect() };
                    hidden = Rows {
                        rows: lines?.into_iter().map(|units| Row { units, ..Default::default() }).collect(),
                        ..Default::default()
                    };
                    &hidden
                } else if motion.is_none_or(|m| rows.is_laid_for(edit, m.page)) {
                    rows
                } else {
                    is_rebroken = true;
                    hidden = rows.rebroken(rules, edit)?;
                    &hidden
                };
                let context = Context {
                    rules,
                    geometry,
                    permissions: Permissions {
                        editable: true,
                        exports: !secret,
                        imports: true,
                    },
                    session: self.editor.session,
                    revision: 0,
                };
                if std::mem::replace(&mut self.goal_is_rebroken, is_rebroken) != is_rebroken {
                    self.editing.goal = None;
                }
                out.handled = self.editing.perform(edit, &context, command)? != Answer::Pass;
            }
        }
        Ok(out)
    }
}

pub(crate) fn submits_with(command: bool, flags: u32) -> bool {
    if command { flags & COMMAND != 0 } else { flags & (SHIFT | OPTION | CONTROL | COMMAND) == 0 }
}

#[cfg(test)]
mod tests {
    use super::{InstanceId, Point, Row, Rows, System, Typed, Typing, COMMAND, SHIFT};
    use crate::controls::input_keys::code;
    use crate::controls::characters::AsciiCharacters;
    use crate::controls::caret_places::{CaretPlaces, Letter};
    use crate::model::Frame;
    use std::ops::Range;

    #[test]
    fn a_triple_click_selects_the_whole_field_or_the_paragraph_with_its_line_break() {
        for system in [System::Linux, System::Windows] {
            for (text, multiline, offset, selected) in [
                ("one two, three", false, 5, "one two, three"),
                ("one two\nthree four\nfive six", true, 10, "three four\n"),
                ("one\r\ntwo\r\nthree", true, 8, "two\r\n"),
                ("one\ntwo three", true, 6, "two three"),
            ] {
                let mut field = Typing::new(InstanceId(1), text, multiline, 0, system);
                let mut apply = |input| field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                apply(Typed::Caret { offset, clicks: 3 });
                let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
                assert_eq!(apply(copy).copied.as_deref(), Some(selected));
            }
        }
    }

    #[test]
    fn up_and_down_go_by_line_in_a_field_that_wraps_without_taking_line_breaks() {
        let row = |units: Range<usize>, y| {
            let letters: Vec<_> = units.clone().enumerate()
                .map(|(i, start)| Letter { start, end: start + 1, leading: i as f64 * 10., trailing: (i + 1) as f64 * 10., rtl: false }).collect();
            Row { units, y, height: 16., places: CaretPlaces::new(&letters, false, false), ..Row::default() }
        };
        let wrapped = Rows { rows: vec![row(0..4, 0.), row(4..8, 16.)], area: Frame { x: 0., y: 0., width: 40., height: 32. } };
        for (rows, down, up) in [(&wrapped, 6, 2), (&Rows::default(), 8, 0)] {
            let mut field = Typing::new(InstanceId(1), "one two ", false, 0, System::Linux);
            let mut press = |name| {
                field.apply(&AsciiCharacters, rows, System::Linux, Typed::Key { code: u16::MAX, letter: Some(name), flags: 0 }).unwrap();
                field.editor.edit.caret()
            };
            press("moveToBeginningOfDocument:");
            press("moveRight:");
            press("moveRight:");
            assert_eq!(press("moveDown:"), down);
            assert_eq!(press("moveUp:"), up);
        }
    }

    #[test]
    fn keys_before_the_next_frame_go_by_the_lines_of_the_typed_text() {
        let line = |units: Range<usize>, y| Row { units, y, height: 16., ..Row::default() };
        let area = Frame { x: 0., y: 0., width: 40., height: 32. };
        let one = Rows { rows: vec![line(0..3, 0.)], area };
        let wrapped = Rows { rows: vec![line(0..4, 0.), line(4..8, 16.)], area };
        let run = |rows: &Rows, text: &str, caret, inputs: &[Typed<'static>]| {
            let mut field = Typing::new(InstanceId(1), text, true, 0, System::Windows);
            field.editor.edit.select(caret, caret);
            let mut carets = Vec::new();
            for &input in inputs {
                field.apply(&AsciiCharacters, rows, System::Windows, input).unwrap();
                carets.push(field.editor.edit.caret());
            }
            (field.editor.edit.text().to_owned(), carets)
        };
        let key = |name| Typed::Key { code: code(name).unwrap(), letter: Some(name), flags: 0 };
        let line_break = Typed::Key { code: code("enter").unwrap(), letter: None, flags: SHIFT };
        let (home, end, up, down) = (key("home"), key("end"), key("up"), key("down"));
        let typed = [Typed::Text("abc"), home, key("right"), key("delete"), end, line_break, Typed::Text("d"), up, down, end];
        assert_eq!(run(&Rows::default(), "", 0, &typed), ("ac\nd".to_owned(), vec![3, 0, 1, 1, 2, 3, 4, 1, 4, 4]));
        assert_eq!(run(&Rows::default(), "ab\ncd\nef", 1, &[down, down, up, up]).1, [4, 7, 4, 1]);
        let replace = [Typed::Select([1, 2]), line_break, home, Typed::Text("X")];
        assert_eq!(run(&one, "abc", 0, &replace), ("a\nXc".to_owned(), vec![2, 2, 2, 3]));
        let join = [Typed::Select([1, 2]), Typed::Text("b"), home];
        let split = Rows { rows: vec![line(0..1, 0.), line(2..3, 16.)], area };
        assert_eq!(run(&split, "a\nc", 0, &join), ("abc".to_owned(), vec![2, 2, 0]));
        let at_wrap = [Typed::Select([4, 5]), line_break, up];
        assert_eq!(run(&wrapped, "one two ", 0, &at_wrap).1, [5, 5, 0]);
        assert_eq!(run(&one, "one", 1, &[Typed::Text("XY"), end, home]), ("oXYne".to_owned(), vec![3, 5, 0]));
        assert_eq!(run(&one, "one", 3, &[key("backspace"), home, end]), ("on".to_owned(), vec![2, 0, 2]));
        assert_eq!(run(&wrapped, "one two ", 1, &[Typed::Text("X"), end, home]), ("oXne two ".to_owned(), vec![2, 5, 0]));
        assert_eq!(run(&wrapped, "one two ", 6, &[Typed::Text("X"), end, home]), ("one twXo ".to_owned(), vec![7, 9, 4]));
    }

    #[test]
    fn home_and_end_of_a_wrapped_field_land_on_the_edges_of_its_lines_in_utf16() {
        fn clusters(text: &str) -> Vec<usize> {
            loom_strings::characters(text).scan(0, |end, character| {
                *end += character.len();
                Some(*end)
            }).collect()
        }
        let rules = super::Segmented { clusters, words: clusters };
        let line = |units: Range<usize>| Row { units, height: 16., ..Row::default() };
        for (secure, pair, width, edge) in [(false, "éé", 24, 24), (true, "👩‍👧a", 12, 36)] {
            let text = pair.repeat(48);
            let rows = Rows { rows: (0..96 / width).map(|row| line(row * width..(row + 1) * width)).collect(), ..Rows::default() };
            let last = text.encode_utf16().count() - edge;
            let mut field = Typing::field(InstanceId(1), &text, true, 0, System::Linux, secure);
            for (start, name, landed) in [(0, "end", edge), (text.encode_utf16().count(), "home", last)] {
                field.editor.edit.select(start, start);
                field.apply(&rules, &rows, System::Linux, Typed::Key { code: code(name).unwrap(), letter: Some(name), flags: 0 }).unwrap();
                assert_eq!(field.editor.edit.caret(), landed, "{secure} {name}");
            }
        }
    }

    #[test]
    fn the_command_arrows_right_after_typing_go_to_the_ends_of_the_typed_line() {
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        let run = |rows: &Rows, text: &str, caret, inputs: &[Typed<'static>]| {
            let mut field = Typing::new(InstanceId(1), text, true, 0, System::Mac);
            field.editor.edit.select(caret, caret);
            let mut carets = Vec::new();
            for &input in inputs {
                field.apply(&rules, rows, System::Mac, input).unwrap();
                carets.push(field.editor.edit.caret());
            }
            carets
        };
        let key = |code| Typed::Key { code, letter: None, flags: COMMAND };
        let (left, right) = (key(123), key(124));
        let one = Rows { rows: vec![row(0..3, 0.)], ..Rows::default() };
        assert_eq!(run(&one, "one", 1, &[Typed::Text("XY"), right, right, left]), [3, 5, 5, 0]);
        assert_eq!(run(&one, "one", 1, &[Typed::Text("\u{1f642}"), right]), [3, 5]);
        assert_eq!(run(&Rows::default(), "one", 1, &[right, left]), [3, 0]);
        assert_eq!(run(&one, "one", 1, &[right, left]), [3, 0]);
        let two = Rows { rows: vec![row(0..2, 0.), row(3..5, 16.)], ..Rows::default() };
        assert_eq!(run(&two, "ab\ncd", 1, &[Typed::Text("XY"), right, left]), [3, 4, 0]);
        assert_eq!(run(&two, "ab\ncd", 4, &[Typed::Text("XY"), right, left]), [6, 7, 3]);
        let hebrew = Rows { rows: vec![rtl_row(0..3, false)], ..Rows::default() };
        assert_eq!(run(&hebrew, "\u{5d0}\u{5d1}\u{5d2}", 3, &[Typed::Text("\u{5d3}"), left, right]), [4, 4, 0]);
    }

    #[test]
    fn up_and_down_pressed_before_the_next_frame_keep_their_column_over_a_short_line() {
        let run = |rows: &Rows, text: &str, caret, inputs: &[Typed<'static>]| {
            let mut field = Typing::new(InstanceId(1), text, true, 0, System::Windows);
            field.editor.edit.select(caret, caret);
            let mut carets = Vec::new();
            for &input in inputs {
                field.apply(&AsciiCharacters, rows, System::Windows, input).unwrap();
                carets.push(field.editor.edit.caret());
            }
            carets
        };
        let key = |code| Typed::Key { code, letter: None, flags: 0 };
        let (up, down, left) = (key(126), key(125), key(123));
        let none = Rows::default();
        assert_eq!(run(&none, "abcd\nx\n1234", 11, &[up, up, down, down]), [6, 4, 6, 11]);
        assert_eq!(run(&none, "abcd\nx\n1234", 11, &[up, left, up]), [6, 5, 0]);
        assert_eq!(run(&none, "abcd\n\n1234", 10, &[up, up, up]), [5, 4, 0]);
        assert_eq!(run(&none, "ab\ncd", 1, &[up, down]), [0, 4]);
        let laid = Rows { rows: vec![row(0..4, 0.), row(5..6, 16.), row(7..11, 32.)], ..Rows::default() };
        assert_eq!(run(&laid, "abcd\nx\n1234", 11, &[up, up]), [6, 4]);
        assert_eq!(run(&laid, "abcd\nx\n1234", 11, &[up, Typed::Text("y"), up]), [6, 7, 2]);
    }

    #[test]
    fn an_arrow_right_after_a_replacement_does_not_stop_inside_a_character() {
        let whole = super::Segmented { clusters: |s| vec![s.len()], words: |_| vec![] };
        let each = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        let run = |rules: &super::Segmented, text: &'static str, inputs: &[Typed<'static>]| {
            let rows = Rows { rows: vec![row(0..2, 0.)], ..Rows::default() };
            let mut field = Typing::new(InstanceId(1), "ab", false, 0, System::Linux);
            let first = [Typed::Select([0, 2]), Typed::Paste(text)];
            for &input in first.iter().chain(inputs) {
                field.apply(rules, &rows, System::Linux, input).unwrap();
            }
            (field.editor.edit.anchor(), field.editor.edit.caret())
        };
        let key = |code, flags| Typed::Key { code, letter: None, flags };
        let (left, right, select_left) = (key(123, 0), key(124, 0), key(123, SHIFT));
        for text in ["e\u{301}", "\u{5d1}\u{5b0}"] {
            assert_eq!(run(&whole, text, &[left]), (0, 0));
            assert_eq!(run(&whole, text, &[left, left]), (0, 0));
            assert_eq!(run(&whole, text, &[left, right]), (2, 2));
            assert_eq!(run(&whole, text, &[select_left]), (2, 0));
        }
        assert_eq!(run(&each, "cd", &[left]), (1, 1));
    }

    #[test]
    fn measured_rows_keep_soft_wraps_and_match_hard_breaks_in_utf16() {
        let rows = Rows { rows: vec![row(0..2, 0.), row(2..3, 16.), row(5..6, 32.)], ..Rows::default() };
        let fits = |text| rows.is_laid_for(&super::TextEdit::new(text, 0, true), true);
        assert!(fits("🙂a\r\nb"));
        let with_return = Rows { rows: vec![row(0..4, 0.), row(5..6, 16.)], ..Rows::default() };
        assert!(with_return.is_laid_for(&super::TextEdit::new("🙂a\r\nb", 0, true), true));
        assert!(!fits("🙂\r\nab"));
        assert!(!fits("🙂a\n\nb"));
        assert!(!fits("🙂a\r\nbc"));
    }

    #[test]
    fn line_deletion_uses_the_text_restored_after_a_refused_composition() {
        let lines = Rows { rows: vec![row(0..1, 0.), row(2..3, 16.)], ..Rows::default() };
        let mut field = Typing::new(InstanceId(1), "1\n2", true, 0, System::Windows);
        field.editor.edit.allow = "[0-9]".to_owned();
        field.editor.edit.select(1, 1);
        let draft = Typed::Replace { range: [1, 2], text: "x", marked: Some([1, 1]) };
        let delete = Typed::Key { code: u16::MAX, letter: Some("deleteToEndOfLine:"), flags: 0 };
        for input in [draft, delete] {
            field.apply(&AsciiCharacters, &lines, System::Windows, input).unwrap();
        }
        assert_eq!(field.editor.edit.text(), "1\n2");
    }

    #[test]
    fn a_new_break_below_the_target_keeps_the_measured_rtl_line() {
        let lines = Rows {
            rows: vec![row(0..3, 0.), Row { y: 16., height: 16., ..rtl_row(4..7, false) }, row(8..11, 32.)],
            ..Rows::default()
        };
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        let mut field = Typing::new(InstanceId(1), "abc\nאבג\nxyz", true, 0, System::Windows);
        let down = Typed::Key { code: 125, letter: None, flags: 0 };
        for input in [Typed::Select([9, 10]), Typed::Text("\n"), Typed::Select([0, 0]), down] {
            field.apply(&rules, &lines, System::Windows, input).unwrap();
        }
        assert_eq!(field.editor.edit.caret(), 7);
    }

    #[test]
    fn holding_the_second_press_extends_the_selection_by_word_in_both_directions() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two three four", false, 0, system);
            field.drag.press(None, true, 1.);
            let mut apply = |input| field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
            apply(Typed::Caret { offset: 5, clicks: 2 });
            let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
            for (offset, selected) in [(5, "two"), (9, "two three"), (6, "two"), (1, "one two"), (17, "two three four")] {
                apply(Typed::Reach(offset));
                assert_eq!(apply(copy).copied.as_deref(), Some(selected));
            }
            field.drag.release();
            field.apply(&AsciiCharacters, &Rows::default(), system, Typed::Text("X")).unwrap();
            assert_eq!(field.editor.edit.text(), "one X");
        }
    }

    #[test]
    fn dragging_after_an_edit_selects_the_union_of_the_pressed_and_current_words() {
        for system in [System::Linux, System::Windows] {
            for (press, text, reach, expected) in [(3, "X", 4, (7, 0)), (1, "x y", 0, (0, 3))] {
                let mut field = Typing::new(InstanceId(1), "one two", false, 0, system);
                field.drag.press(None, true, 1.);
                for input in [Typed::Caret { offset: press, clicks: 2 }, Typed::Text(text), Typed::Reach(reach)] {
                    field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                }
                let edit = &field.editor.edit;
                assert_eq!((edit.anchor(), edit.caret()), expected);
            }
        }
    }

    #[test]
    fn holding_the_third_press_extends_the_selection_by_paragraph_in_both_directions() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two\nthree four\nfive six", true, 0, system);
            field.drag.press(None, true, 1.);
            let mut apply = |input| {
                field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap();
                (field.editor.edit.anchor(), field.editor.edit.caret())
            };
            assert_eq!(apply(Typed::Caret { offset: 10, clicks: 3 }), (8, 19));
            assert_eq!(apply(Typed::Reach(21)), (8, 27));
            assert_eq!(apply(Typed::Reach(2)), (19, 0));
            assert_eq!(apply(Typed::Reach(15)), (8, 19));
            field.drag.release();
            field.apply(&AsciiCharacters, &Rows::default(), system, Typed::Reach(15)).unwrap();
            assert_eq!(field.editor.edit.selection(), 8..15);
        }
    }

    #[test]
    fn a_double_click_copies_the_word_and_a_single_click_clears_it() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two, three", false, 0, system);
            let rows = Rows::default();
            let mut apply = |input| field.apply(&AsciiCharacters, &rows, system, input).unwrap();
            let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
            for (offset, expected) in [(2, "one"), (3, " "), (6, "two"), (7, ","), (9, "three")] {
                apply(Typed::Caret { offset, clicks: 2 });
                assert_eq!(apply(copy).copied.as_deref(), Some(expected));
                apply(Typed::Caret { offset, clicks: 1 });
                assert_eq!(apply(copy).copied, None);
            }
        }
    }

    #[test]
    fn copy_and_cut_during_composition_follow_the_swift_recording() {
        let swift = include_str!("../../tests/fixtures/composition-clipboard.txt");
        assert_eq!(swift.lines().filter(|line| !line.is_empty()).count(), 25);
        replay_composition(swift);
    }

    #[test]
    fn single_line_vertical_arrows_during_composition_follow_the_swift_recording() {
        let swift = include_str!("../../tests/fixtures/composition-arrows.txt");
        assert_eq!(swift.lines().filter(|line| !line.is_empty()).count(), 18);
        replay_composition(swift);
    }

    fn replay_composition(swift: &str) {
        use crate::controls::{field::tests::FixtureCharacters, keyboard::{CONTROL, SHIFT}};

        let rows = Rows::default();
        for system in [System::Linux, System::Windows, System::Mac] {
            let flags = if system == System::Mac { COMMAND } else { COMMAND | CONTROL };
            for sequence in swift.trim_end().split("\n\n") {
                let mut field = Typing::new(InstanceId(1), "", false, 0, system);
                for line in sequence.lines() {
                    let (step, expected) = line.split_once(" | ").unwrap();
                    let input = match step.split_whitespace().collect::<Vec<_>>().as_slice() {
                        ["mark", text, start, end] => Typed::Marked {
                            text,
                            start: start.parse().unwrap(),
                            end: end.parse().unwrap(),
                        },
                        ["unmark"] => Typed::Unmark,
                        ["up"] => Typed::Key { code: 126, letter: None, flags: 0 },
                        ["down"] => Typed::Key { code: 125, letter: None, flags: 0 },
                        ["copy"] => Typed::Key { code: 8, letter: Some("c"), flags },
                        ["cut"] => Typed::Key { code: 7, letter: Some("x"), flags },
                        ["type", text] => Typed::Text(text),
                        ["undo"] => Typed::Key { code: 6, letter: Some("z"), flags },
                        ["redo"] => Typed::Key { code: 6, letter: Some("z"), flags: flags | SHIFT },
                        _ => panic!("{step}"),
                    };
                    let result = field.apply(&FixtureCharacters, &rows, system, input).unwrap();
                    assert!(result.handled, "{system:?} {line}");
                    let edit = &field.editor.edit;
                    let copied = result.copied.as_deref().unwrap_or("-");
                    let text = if edit.text().is_empty() { "-" } else { edit.text() };
                    let mark = edit.marked().map_or_else(|| "-".into(), |r| format!("{r:?}"));
                    let actual = format!("{copied} | {text} | {}..{} | {mark} | {} | {}",
                        edit.anchor(), edit.caret(), edit.undo_depth(), edit.can_redo());
                    assert_eq!(actual, expected, "{system:?} {step}");
                }
            }
        }
    }

    #[test]
    fn on_a_mac_command_arrows_stop_at_the_ends_of_the_shown_line() {
        let system = System::Mac;
        let rows = Rows { rows: (0..4).map(|i| row(i * 5..i * 5 + 5, i as f64 * 15.)).collect(), ..Rows::default() };
        let mut field = Typing::new(InstanceId(1), &"abcd ".repeat(4), true, 0, system);
        field.apply(&AsciiCharacters, &rows, system, Typed::Caret { offset: 7, clicks: 1 }).unwrap();
        let key = |code| Typed::Key { code, letter: None, flags: COMMAND };
        for (code, caret) in [(124, 10), (124, 10), (123, 5)] {
            field.apply(&AsciiCharacters, &rows, system, key(code)).unwrap();
            assert_eq!(field.editor.edit.caret(), caret);
        }
        field.apply(&AsciiCharacters, &rows, system, Typed::Caret { offset: 8, clicks: 1 }).unwrap();
        field.apply(&AsciiCharacters, &rows, system, key(51)).unwrap();
        // Line 5..10 is erased from its start to the caret at 8.
        assert_eq!(field.editor.edit.text(), "abcd d abcd abcd ");
    }

    #[test]
    fn the_word_key_of_the_desktop_erases_across_a_line_break_only_on_a_mac() {
        use crate::controls::keyboard::CONTROL;
        for (system, erased, removed) in [(System::Mac, "two", "one"), (System::Linux, "onetwo", "onetwo"), (System::Windows, "onetwo", "onetwo")] {
            for (code, offset, expected) in [(51, 5, erased), (117, 3, removed)] {
                let mut field = Typing::new(InstanceId(1), "one\r\ntwo", true, 0, system);
                let rows = Rows::default();
                field.apply(&AsciiCharacters, &rows, system, Typed::Caret { offset, clicks: 1 }).unwrap();
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code, letter: None, flags: COMMAND | CONTROL }).unwrap();
                assert_eq!(field.editor.edit.text(), expected, "{system:?} {code}");
            }
        }
    }

    #[test]
    fn caret_at_uses_the_nearest_prepared_place() {
        let letters = [Letter { start: 0, end: 1, leading: 0., trailing: 10., rtl: false }];
        let row = |units, y, letters: &[Letter]| Row {
            units,
            y,
            band: None, height: 20.,
            right_to_left: false,
            places: CaretPlaces::new(letters, false, false),
        };
        let rows = Rows { rows: vec![row(0..1, 0., &letters), row(2..2, 20., &[])], area: Frame { x: 0., y: 0., width: 100., height: 40. } };
        assert_eq!(rows.caret_at(Point { x: 1., y: 10. }), Some(0));
        assert_eq!(rows.caret_at(Point { x: 9., y: 10. }), Some(1));
        assert_eq!([12., 25., 90.].map(|y| rows.caret_at(Point { x: 9., y })), [Some(1), Some(2), Some(2)]);
    }

    #[test]
    fn reaching_moves_the_end_of_the_selection_and_only_typing_brings_the_caret_back_into_sight() {
        use crate::controls::field_drag::FieldHold;
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "one two, three", false, 0, system);
            let held = FieldHold { view: Some([24., 0.]), pressed: Some(3.) };
            let key = |code, letter, flags| Typed::Key { code, letter, flags };
            let mut apply = |input| {
                field.drag.press(held.view, true, 3.);
                let copied = field.apply(&AsciiCharacters, &Rows::default(), system, input).unwrap().copied;
                let edit = &field.editor.edit;
                ((edit.anchor(), edit.caret()), copied, field.drag.hold(), field.drag.is_held())
            };
            assert_eq!(apply(Typed::Caret { offset: 4, clicks: 1 }), ((4, 4), None, held, true));
            for offset in [9, 14, 1, 4, 7] {
                assert_eq!(apply(Typed::Reach(offset)), ((4, offset), None, held, true));
            }
            assert_eq!(apply(key(8, Some("c"), COMMAND)), ((4, 7), Some("two".into()), held, true));
            assert_eq!(apply(Typed::Focus(None, None)), ((4, 7), None, held, false));
            let shown = FieldHold::default();
            assert_eq!(apply(Typed::Marked { text: "x", start: 1, end: 1 }).2, shown);
            assert_eq!(apply(Typed::Unmark).2, shown);
            assert_eq!(apply(Typed::Text("2")).2, shown);
            assert_eq!(apply(Typed::Paste("3")).2, shown);
            assert_eq!(apply(key(123, None, 0)).2, shown);
        }
    }

    fn row(units: Range<usize>, y: f64) -> Row {
        let letters: Vec<_> = units.clone().zip(0..).map(|(start, i)| {
            let leading = f64::from(i) * 10.;
            Letter { start, end: start + 1, leading, trailing: leading + 10., rtl: false }
        }).collect();
        Row { units, y, height: 16., band: None, right_to_left: false, places: CaretPlaces::new(&letters, false, false) }
    }

    fn rtl_row(units: Range<usize>, continued: bool) -> Row {
        let letters: Vec<_> = units
            .clone()
            .map(|start| {
                let leading = (units.end - start) as f64 * 10.;
                Letter {
                    start,
                    end: start + 1,
                    leading,
                    trailing: leading - 10.,
                    rtl: true,
                }
            })
            .collect();
        Row {
            units,
            right_to_left: true,
            places: CaretPlaces::new(&letters, true, continued),
            ..Row::default()
        }
    }

    #[test]
    fn arrows_cross_paragraphs_at_the_visual_edge() {
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        for (text, lines, next, back) in [
            (
                "abc\nאבג",
                vec![row(0..3, 0.), rtl_row(4..7, false)],
                124,
                123,
            ),
            (
                "אבג\nabc",
                vec![rtl_row(0..3, false), row(4..7, 16.)],
                123,
                124,
            ),
        ] {
            let rows = Rows {
                rows: lines,
                ..Rows::default()
            };
            for system in [System::Linux, System::Windows] {
                let mut field = Typing::new(InstanceId(1), text, true, 0, system);
                let start = Typed::Caret {
                    offset: 3,
                    clicks: 1,
                };
                field.apply(&rules, &rows, system, start).unwrap();
                let trace = [next, next, next, next, next, back, back, back, back].map(|code| {
                    let key = Typed::Key {
                        code,
                        letter: None,
                        flags: 0,
                    };
                    field.apply(&rules, &rows, system, key).unwrap();
                    field.editor.edit.caret()
                });
                assert_eq!(trace, [7, 6, 5, 4, 4, 5, 6, 7, 3]);
            }
        }
    }

    #[test]
    fn shift_right_enters_a_wrapped_rtl_paragraph_on_its_last_line() {
        let rules = super::Segmented { clusters: |s| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect(), words: |_| vec![] };
        let rows = Rows {
            rows: vec![row(0..3, 0.), rtl_row(4..7, true), rtl_row(7..10, false)],
            ..Rows::default()
        };
        let system = System::Linux;
        let mut field = Typing::new(InstanceId(1), "abc\nאבגדהו", true, 0, system);
        let start = Typed::Caret {
            offset: 3,
            clicks: 1,
        };
        field.apply(&rules, &rows, system, start).unwrap();
        let right = Typed::Key {
            code: 124,
            letter: None,
            flags: super::SHIFT,
        };
        for end in [10, 9, 8, 7, 6, 5, 4, 4] {
            field.apply(&rules, &rows, system, right).unwrap();
            assert_eq!(field.editor.edit.selection(), 3..end);
        }
    }

    #[test]
    fn the_caret_stays_at_the_end_of_a_wrapped_line_and_pages_go_by_whole_lines() {
        let key = |code| Typed::Key { code, letter: None, flags: 0 };
        let (up, down, home, end, left) = (key(116), key(121), key(115), key(119), key(123));
        let area = Frame { x: 0., y: 100., width: 60., height: 47. };
        let rows = (0..8).map(|i| row(i * 5..i * 5 + 5, 100. + i as f64 * 15.)).collect();
        let rows = Rows { rows, area };
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), &"abcd ".repeat(8), true, 0, system);
            field.apply(&AsciiCharacters, &rows, system, Typed::Caret { offset: 37, clicks: 1 }).unwrap();
            for (input, caret, place) in [
                (end, 40, [50., 205.]),
                (home, 35, [0., 205.]),
                (up, 25, [0., 175.]),
                (end, 30, [50., 175.]),
                (left, 29, [40., 175.]),
                (up, 19, [40., 145.]),
                (up, 9, [40., 115.]),
                (up, 4, [40., 100.]),
                (end, 5, [50., 100.]),
                (down, 15, [50., 130.]),
                (Typed::Text(""), 15, [0., 145.]),
            ] {
                field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                field.keep_side();
                let edit = &field.editor.edit;
                let Frame { x, y, .. } = rows.place(super::Caret { index: edit.caret(), upstream: edit.upstream });
                assert_eq!((edit.caret(), [x, y]), (caret, place), "{system:?} {input:?}");
            }
        }
    }

    #[test]
    fn windows_arrows_keep_the_column_after_hitting_a_document_edge() {
        let rows = Rows {
            rows: vec![row(0..6, 0.), row(7..8, 16.), row(9..15, 32.)],
            ..Rows::default()
        };
        let system = System::Windows;
        for (start, outward, inward, expected) in [
            (4, 126, 125, [0, 8, 13]),
            (13, 125, 126, [15, 8, 4]),
        ] {
            let mut field = Typing::new(InstanceId(1), "abcdef\nx\nabcdef", true, 0, system);
            field.apply(&AsciiCharacters, &rows, system, Typed::Select([start, start])).unwrap();
            for (code, expected) in [outward, inward, inward].into_iter().zip(expected) {
                let key = Typed::Key { code, letter: None, flags: 0 };
                field.apply(&AsciiCharacters, &rows, system, key).unwrap();
                assert_eq!(field.editor.edit.selection(), expected..expected, "start {start}, key {code}");
            }
        }
    }

    #[test]
    fn collapsing_a_vertical_selection_moves_from_the_column_of_its_near_edge() {
        let rows = Rows {
            rows: vec![row(0..6, 0.), row(7..8, 16.), row(9..15, 32.)],
            ..Rows::default()
        };
        for system in [System::Linux, System::Windows] {
            for (start, toward, away, far, expected) in
                [(5, 125, 126, 14, 1), (14, 126, 125, 5, 10)]
            {
                let mut field = Typing::new(InstanceId(1), "abcdef\nx\nabcdef", true, 0, system);
                let key = |code, flags| Typed::Key {
                    code,
                    letter: None,
                    flags,
                };
                let mut apply = |input| {
                    field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                    field.editor.edit.caret()
                };
                apply(Typed::Caret {
                    offset: start,
                    clicks: 1,
                });
                assert_eq!(apply(key(toward, 0)), 8);
                assert_eq!(apply(key(toward, super::SHIFT)), far);
                assert_eq!(apply(key(away, 0)), expected);
                apply(Typed::Text("!"));
                assert_eq!(field.editor.edit.text().find('!'), Some(expected));
            }
        }
    }

    #[test]
    fn the_place_of_text_is_its_line_inside_the_field() {
        let area = Frame { x: 5., y: 4., width: 30., height: 26. };
        let rows = Rows { rows: vec![row(0..5, 0.), row(6..8, 16.)], area };
        for (units, upstream, [x, y, width, height]) in [
            (1..3, false, [10., 4., 20., 12.]),
            (0..1, false, [5., 4., 5., 12.]),
            (3..8, false, [30., 4., 5., 12.]),
            (6..8, false, [5., 16., 15., 14.]),
            (7..7, false, [10., 16., 1., 14.]),
            (9..9, false, [20., 16., 1., 14.]),
            (2..2, true, [20., 4., 1., 12.]),
        ] {
            assert_eq!(rows.frame(units.clone(), upstream), Frame { x, y, width, height }, "{units:?}");
        }
    }

    #[test]
    fn an_input_method_replaces_selects_and_commits_ranges() {
        let mut field = Typing::new(InstanceId(1), "abc", false, 0, System::Linux);
        let rows = Rows::default();
        let undo = Typed::Key { code: 6, letter: Some("z"), flags: COMMAND };
        for (input, text, selection, marked) in [
            (Typed::Replace { range: [1, 2], text: "xy", marked: None }, "axyc", 3..3, None),
            (Typed::Replace { range: [1, 3], text: "nih", marked: Some([1, 3]) }, "anihc", 2..4, Some(1..4)),
            (Typed::Replace { range: [1, 4], text: "n", marked: Some([1, 1]) }, "anc", 2..2, Some(1..2)),
            (Typed::Focus(None, None), "anc", 2..2, None),
            (Typed::Select([0, 2]), "anc", 0..2, None),
            (undo, "axyc", 3..3, None),
        ] {
            field.apply(&AsciiCharacters, &rows, System::Linux, input).unwrap();
            let edit = &field.editor.edit;
            assert_eq!((edit.text(), edit.selection(), edit.marked()), (text, selection, marked), "{input:?}");
        }
    }

    #[test]
    fn a_drop_of_only_line_breaks_does_not_split_a_search_query() {
        for system in [System::Linux, System::Windows] {
            let mut field = Typing::new(InstanceId(1), "telegram", false, 0, system);
            field.is_search = true;
            let drop = |text| Typed::Land { point: Point::default(), offset: Some(4), text };
            for text in ["\n", "\r\n", "\n\n"] {
                let result = field.apply(&AsciiCharacters, &Rows::default(), system, drop(text)).unwrap();
                assert_eq!(field.editor.edit.text(), "telegram");
                assert!(!result.handled);
            }
            field.apply(&AsciiCharacters, &Rows::default(), system, drop("a\r\nb")).unwrap();
            assert_eq!(field.editor.edit.text(), "telea bgram");
        }
    }

    #[test]
    fn dragging_the_selection_moves_the_text_once_and_can_be_undone() {
        use super::Press;
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            for (selected, first, to, flags, expected) in [
                ([0, 5], 1, 10, 0, " betaalpha"),
                ([6, 10], 7, 0, 0, "betaalpha "),
                ([0, 5], 1, 8, 0, " bealphata"),
                ([5, 0], 1, 10, COMMAND, "alpha betaalpha"),
            ] {
                let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
                let start = Point { x: first as f64 * 10., y: 10. };
                let press = Press { point: start, clicks: 1, extends: false };
                let point = Point { x: to as f64 * 10., y: 10. };
                field.apply(&AsciiCharacters, &rows, system, Typed::Select(selected)).unwrap();
                assert!(field.hold_selection(press, first, &rows));
                assert!(field.lift_text(point));
                assert_eq!(field.editor.edit.text(), "alpha beta");
                field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(to), flags }).unwrap();
                assert_eq!(field.editor.edit.text(), expected);
                assert_eq!(field.editor.edit.undo_depth(), 1);
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code: 6, letter: Some("z"), flags: COMMAND }).unwrap();
                assert_eq!(field.editor.edit.text(), "alpha beta");
            }
        }
    }

    #[test]
    fn a_drop_into_another_field_respects_the_length_supplied_by_the_page() {
        let point = Point { x: 10., y: 40. };
        let press = super::Press { point: Point { x: 10., y: 10. }, clicks: 1, extends: false };
        let rows = Rows { rows: vec![row(0..10, 0.)], area: Frame { x: 0., y: 0., width: 130., height: 24. } };
        for system in [System::Linux, System::Windows] {
            let mut source = Typing::new(InstanceId(1), "Jo Example", false, 0, system);
            source.editor.edit.select(2, 0);
            assert!(source.hold_selection(press, 1, &rows) && source.lift_text(point));
            let mut drag = source.take_drag().unwrap();
            for (limit, expected) in [(4, "Joabcdef"), (8, "Joabcdef"), (10, "Joabcdefgh")] {
                let mut target = Typing::field(InstanceId(2), "abcdefgh", false, limit, system, false);
                assert!(target.land(&mut drag, &AsciiCharacters, point, 0, 0).unwrap());
                assert_eq!(target.editor.edit.text(), expected);
                assert_eq!(target.editor.edit.selected(), "Jo");
                target.editor.edit.undo();
                assert_eq!(target.editor.edit.text(), "abcdefgh");
                if limit <= 8 {
                    assert!(!target.land(&mut drag, &AsciiCharacters, point, 8, 0).unwrap());
                    assert_eq!(target.editor.edit.text(), "abcdefgh");
                }
            }
            assert_eq!(source.editor.edit.text(), "Jo Example");
        }
    }

    #[test]
    fn a_field_move_leaves_selection_gestures_and_secret_text_alone() {
        use super::Press;
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            let press = Press { point: Point { x: 12., y: 10. }, clicks: 1, extends: false };
            let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
            let select = Typed::Select([0, 5]);
            let mut secret = Typing::field(InstanceId(2), "alpha beta", false, 0, system, true);
            secret.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(!secret.hold_selection(press, 1, &rows));
            assert!(!field.hold_selection(press, 1, &rows));
            field.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(!field.hold_selection(Press { extends: true, ..press }, 1, &rows));
            assert!(!field.hold_selection(Press { clicks: 2, ..press }, 1, &rows));
            assert!(!field.hold_selection(Press { point: Point { x: 99., y: 10. }, ..press }, 10, &rows));
            assert!(field.hold_selection(press, 1, &rows));
            let point = Point { x: 13., y: 10. };
            assert!(field.lift_text(point));
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(2), flags: 0 }).unwrap();
            assert_eq!(field.editor.edit.selection(), 1..1);
            field.apply(&AsciiCharacters, &rows, system, select).unwrap();
            assert!(field.hold_selection(press, 1, &rows));
            assert!(field.lift_text(Point { x: 99., y: 10. }));
            let escape = Typed::Key { code: 53, letter: None, flags: 0 };
            assert!(!field.apply(&AsciiCharacters, &rows, system, escape).unwrap().left);
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(10), flags: 0 }).unwrap();
            assert!(!field.holds_text());
            assert_eq!(field.editor.edit.selected(), "alpha");
            assert_eq!(field.editor.edit.undo_depth(), 0);
        }
    }

    #[test]
    fn a_selection_dropped_on_itself_changes_nothing_and_leaves_no_undo_step() {
        use super::Press;
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            for to in [0, 3, 5] {
                let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
                let press = Press { point: Point { x: 10., y: 10. }, clicks: 1, extends: false };
                let point = Point { x: to as f64 * 10., y: 10. };
                field.apply(&AsciiCharacters, &rows, system, Typed::Select([0, 5])).unwrap();
                assert!(field.hold_selection(press, 1, &rows) && field.lift_text(point));
                field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(to), flags: 0 }).unwrap();
                let edit = &field.editor.edit;
                assert_eq!((edit.text(), edit.selection(), edit.undo_depth()), ("alpha beta", 0..5, 0), "{to}");
            }
        }
    }

    #[test]
    fn a_private_text_shown_in_clear_is_edited_by_its_letters_and_never_leaves_the_field() {
        use super::{OPTION, Press};
        for system in [System::Linux, System::Windows] {
            let area = Frame { x: 0., y: 0., width: 130., height: 24. };
            let rows = Rows { rows: vec![row(0..10, 0.)], area };
            let press = Press { point: Point { x: 12., y: 10. }, clicks: 1, extends: false };
            let point = Point { x: 99., y: 10. };
            let command = |code, letter| Typed::Key { code, letter: Some(letter), flags: COMMAND };
            let mut field = Typing::new(InstanceId(1), "alpha beta", false, 0, system);
            field.apply(&AsciiCharacters, &rows, system, Typed::Select([0, 5])).unwrap();
            assert!(field.hold_selection(press, 1, &rows) && field.lift_text(point));
            field.secret = true;
            field.apply(&AsciiCharacters, &rows, system, Typed::Drop { point, offset: Some(10), flags: 0 }).unwrap();
            assert!(!field.hold_selection(press, 1, &rows));
            for input in [command(8, "c"), command(7, "x"), Typed::Marked { text: "m", start: 1, end: 1 }, Typed::Replace { range: [0, 1], text: "m", marked: Some([1, 1]) }] {
                let out = field.apply(&AsciiCharacters, &rows, system, input).unwrap();
                assert_eq!((out.handled, out.copied), (true, None), "{input:?}");
            }
            assert_eq!((field.editor.edit.text(), field.editor.edit.selection(), field.editor.edit.marked()), ("alpha beta", 0..5, None));
            for (secure, caret) in [(false, 6), (true, 0)] {
                let mut field = Typing::field(InstanceId(1), "alpha beta", false, 0, system, secure);
                field.secret = true;
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code: 123, letter: None, flags: OPTION }).unwrap();
                assert_eq!(field.editor.edit.caret(), caret);
            }
            field.secret = false;
            assert_eq!(field.apply(&AsciiCharacters, &rows, system, command(8, "c")).unwrap().copied.as_deref(), Some("alpha"));
        }
    }

    #[test]
    fn a_text_from_the_host_forgets_the_goal_column() {
        let rows = Rows {
            rows: vec![row(0..2, 0.), row(3..4, 16.), row(5..9, 32.)],
            area: Frame { x: 0., y: 0., width: 100., height: 48. },
        };
        let down = Typed::Key { code: 125, letter: None, flags: 0 };
        for (told, caret) in [(None, 7), (Some("ab\nd\nefgh"), 6)] {
            let mut field = Typing::new(InstanceId(1), "ab\nc\nefgh", true, 0, System::Linux);
            field.editor.edit.select(2, 2);
            field.apply(&AsciiCharacters, &rows, System::Linux, down).unwrap();
            if let Some(text) = told {
                field.follow(&AsciiCharacters, text).unwrap();
                field.editor.edit.select(4, 4);
            }
            field.apply(&AsciiCharacters, &rows, System::Linux, down).unwrap();
            assert_eq!(field.editor.edit.caret(), caret, "{told:?}");
        }
    }

    #[test]
    fn home_and_end_follow_the_lines_of_a_wrapped_password() {
        for system in [System::Linux, System::Windows] {
            let rows = Rows { rows: vec![row(0..6, 0.), row(6..10, 16.)], area: Frame { x: 0., y: 0., width: 100., height: 32. } };
            let mut field = Typing::field(InstanceId(1), "alpha beta", false, 0, system, true);
            for (start, code, caret) in [(0, 119, 6), (10, 115, 6), (3, 115, 0), (8, 119, 10)] {
                field.apply(&AsciiCharacters, &rows, system, Typed::Select([start, start])).unwrap();
                field.apply(&AsciiCharacters, &rows, system, Typed::Key { code, letter: None, flags: 0 }).unwrap();
                assert_eq!(field.editor.edit.selection(), caret..caret, "{start} {code}");
            }
        }
    }

    #[test]
    fn cut_resets_saved_vertical_goal_column() {
        let mut field = Typing::new(InstanceId(1), "ab\nabcdef\nmnopqr", true, 0, System::Linux);
        field.editor.edit.select(8, 8);
        let before = Rows {
            rows: vec![row(0..2, 0.), row(3..9, 16.), row(10..16, 32.)],
            area: Frame { x: 0., y: 0., width: 100., height: 48. },
        };
        let up = Typed::Key { code: 126, letter: None, flags: crate::controls::keyboard::SHIFT };
        let cut = Typed::Key { code: 7, letter: Some("x"), flags: COMMAND };
        let down = Typed::Key { code: 125, letter: None, flags: 0 };
        field.apply(&AsciiCharacters, &before, System::Linux, up).unwrap();
        assert_eq!(field.editor.edit.selection(), 2..8);
        let out = field.apply(&AsciiCharacters, &before, System::Linux, cut).unwrap();
        assert_eq!(out.copied.as_deref(), Some("\nabcde"));
        assert_eq!(field.editor.edit.text(), "abf\nmnopqr");
        assert_eq!(field.editor.edit.selection(), 2..2);
        let after = Rows {
            rows: vec![row(0..3, 0.), row(4..10, 16.)],
            area: Frame { x: 0., y: 0., width: 100., height: 32. },
        };
        field.apply(&AsciiCharacters, &after, System::Linux, down).unwrap();
        assert_eq!(field.editor.edit.selection(), 6..6);
    }

}

#[cfg(test)]
#[path = "field_tail_tests.rs"]
mod tail_tests;
