mod draw;
mod read;

use crate::buffer::{CodeBuffer, Move};
use crate::geometry::{Point, Rect, Size};
use crate::highlight::{CodeTokenPages, Kind};
use crate::layout::CodeLayout;
use crate::marks::{CodeDiagnosticMarks, CodeJsonCompletion, CodeLineChanges, Diagnostic};
use crate::matches::CodeMatches;
use crate::popup::{CompletionItem, CompletionList, EditorPopupLayout};
use crate::range::NsRange;
use crate::text::{character_at, is_newline, string};
use crate::typing::Syntax;
use loom_compiler::Value;
use read::{field, flag, items, number, place, text, whole};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

const GUTTER: f64 = 40.;
const INSET: Size = Size { width: 6., height: 8. };
const ORIGIN: Point = Point { x: GUTTER + INSET.width, y: INSET.height };
const OVERSCAN: usize = 24;
const PART_UNITS: usize = 1 << 20;
const MAXIMUM_COMPLETIONS: usize = 300;

#[derive(Default)]
pub struct EditorAnswer {
    pub states: Vec<(&'static str, Value)>,
    pub events: Vec<(&'static str, Vec<Value>)>,
}

impl EditorAnswer {
    fn set(&mut self, name: &'static str, value: Value) {
        match self.states.iter_mut().find(|(known, _)| *known == name) {
            Some((_, kept)) => *kept = value,
            None => self.states.push((name, value)),
        }
    }

    fn tell(&mut self, name: &'static str, values: Vec<Value>) {
        self.events.push((name, values));
    }
}

struct Popup {
    list: CompletionList,
    selected: i64,
}

struct Help {
    offset: usize,
    signature: Option<f64>,
}

pub struct CodeEditor {
    arriving: String,
    leaving: Range<usize>,
    buffer: CodeBuffer,
    layout: CodeLayout,
    highlighted: CodeTokenPages,
    libraries: HashSet<String>,
    diagnostics: Vec<Diagnostic>,
    marks: CodeDiagnosticMarks,
    brackets: Option<(usize, usize)>,
    popup: Option<Popup>,
    help: Option<Help>,
    help_height: f64,
    hovered: Option<NsRange>,
    awaits_hover: bool,
    query: String,
    matches: Option<CodeMatches>,
    goal: Option<f64>,
    drag: Option<(NsRange, usize)>,
    drawn: Range<usize>,
    is_behind: bool,
    size: Size,
    offset: f64,
    shown_offset: f64,
    page_offset: f64,
    passing: Option<f64>,
    list_offset: f64,
    lists: bool,
    caret: (f64, f64, bool),
    caret_moves: i64,
    changed_lines: BTreeSet<usize>,
    /// The text in use, when the host wants the lines marked that differ from it.
    applied: Option<String>,
    json_items: Vec<CompletionItem>,
    colors: HashMap<String, String>,
    is_dark: bool,
    is_editable: bool,
    is_focused: bool,
    link: Option<NsRange>,
    pictures: HashMap<String, bool>,
    themes: [HashMap<String, String>; 2],
    has_owner: bool,
}

impl Default for CodeEditor {
    fn default() -> Self {
        let buffer = CodeBuffer::default();
        Self {
            arriving: String::new(),
            leaving: 0..0,
            layout: CodeLayout::new(&buffer, 0., 7.5),
            highlighted: CodeTokenPages::new(buffer.units(), buffer.syntax, HashSet::new()),
            buffer,
            libraries: HashSet::new(),
            diagnostics: Vec::new(),
            marks: CodeDiagnosticMarks::default(),
            brackets: None,
            popup: None,
            help: None,
            help_height: 0.,
            hovered: None,
            awaits_hover: false,
            query: String::new(),
            matches: None,
            goal: None,
            drag: None,
            drawn: 0..0,
            is_behind: false,
            size: Size::ZERO,
            offset: 0.,
            shown_offset: 0.,
            page_offset: 0.,
            passing: None,
            list_offset: 0.,
            lists: false,
            caret: (0., 0., false),
            caret_moves: 0,
            changed_lines: BTreeSet::new(),
            applied: None,
            json_items: Vec::new(),
            colors: HashMap::new(),
            is_dark: false,
            is_editable: true,
            is_focused: false,
            link: None,
            pictures: HashMap::new(),
            themes: Default::default(),
            has_owner: false,
        }
    }
}

impl CodeEditor {
    pub fn receive(&mut self, name: &str, values: &[Value], page: &mut EditorAnswer) -> bool {
        let is_known = self.take(name, values, page);
        self.follow(page);
        is_known
    }

    /// Draws what changed and tells the host where the page has to scroll.
    fn follow(&mut self, page: &mut EditorAnswer) {
        if std::mem::take(&mut self.is_behind) {
            self.draw(page);
        }
        if self.offset != self.page_offset {
            let end = self.last_offset();
            self.passing = (self.page_offset > end && self.offset != end).then_some(end);
            self.page_offset = self.offset;
            page.set("contentHeight", Value::Double(self.content_height()));
            page.events.insert(0, ("scroll", vec![Value::string("scroll"), Value::Double(self.offset)]));
        }
    }

    fn take(&mut self, name: &str, values: &[Value], page: &mut EditorAnswer) -> bool {
        let value = |index: usize| values.get(index);
        let passing = self.passing.take();
        match name {
            "opened" => {
                if let Some(whole) = self.arrived(value(0), value(1)) {
                    self.open(&whole, text(value(2)), page);
                }
            }
            "resized" => self.resize(Size::new(number(value(0)), number(value(1))), number(value(2)), page),
            "worn" => {
                self.is_dark = flag(value(0));
                self.colors = read::colors(value(1));
                self.themes = [read::colors(value(2)), read::colors(value(3))];
                self.publish(page);
            }
            "known" => {
                self.json_items = items(value(1)).iter().filter_map(read::item).collect();
                let libraries = items(value(0)).iter().map(|name| text(Some(name)).into()).collect();
                if libraries != self.libraries {
                    self.libraries = libraries;
                    self.highlight();
                    self.publish(page);
                }
            }
            "allowed" => {
                self.is_editable = flag(value(0));
                if !self.is_editable {
                    self.popup = None;
                }
                self.publish(page);
            }
            "marked" => {
                if value(0).is_some_and(|value| value.as_str().is_some()) {
                    let Some(whole) = self.arrived(value(0), value(1)) else { return true };
                    self.applied = Some(whole);
                } else {
                    self.applied = None;
                }
                self.mark_changes();
                self.publish(page);
            }
            "diagnosed" => {
                let diagnostics: Vec<_> = items(value(0)).iter().map(read::diagnostic).collect();
                if diagnostics != self.diagnostics {
                    self.marks = CodeDiagnosticMarks::new(&diagnostics, &self.buffer.text());
                    self.diagnostics = diagnostics;
                    self.publish(page);
                }
            }
            "revealed" => self.reveal(whole(value(0)), whole(value(1)), page),
            "inserted" => {
                if let Some(whole) = self.arrived(value(0), value(1)) {
                    self.edit(Then::Help, page, |buffer| buffer.insert_snippet(&whole, None));
                }
            }
            "imported" => self.edit(Then::Nothing, page, |buffer| buffer.import_library(text(value(0)))),
            "rest" => self.tell_change(self.leaving.clone(), 0, page),
            "left" => self.hide_popups(page),
            "pressed" => self.shortcut(whole(value(0)), items(value(1)), page),
            "owned" => self.has_owner = flag(value(0)),
            "completed" => {
                let found = items(value(4)).iter().filter_map(read::item).collect();
                self.completed(place(value(0)), flag(value(1)), self.range(value(2), value(3)), found, page)
            }
            "chosen" => {
                let range = self.range(value(0), value(1));
                self.edit(Then::Nothing, page, |buffer| buffer.insert_snippet(text(value(2)), Some(range)));
                if flag(value(3)) { self.complete(true, page) } else { self.refresh_help(page) }
            }
            "documented" => {
                if self.popup.is_none()
                    && self.buffer.syntax == Syntax::Loom
                    && let Some(doc) = value(2)
                {
                    let range = self.range(value(0), value(1));
                    let blocks = self.documentation(range, &read::doc(doc), text(field(Some(doc), "snippet")));
                    self.show_help(range, blocks, page);
                }
            }
            "looked" => {
                let offset = place(value(0));
                let marks = self.marks.marks().iter();
                match marks.clone().find(|mark| (mark.range.location..mark.range.max()).contains(&offset)) {
                    Some(mark) => self.show_help(mark.range, draw::problem_blocks(self.is_dark, mark), page),
                    None => page.tell("explain", vec![Value::Int(offset as i64)]),
                }
            }
            "aimed" => {
                let y = number(value(1)) + self.offset - INSET.height;
                let at = Point { x: number(value(0)) - GUTTER - INSET.width, y };
                let offset = self.layout.character_at(at).filter(|_| self.buffer.syntax == Syntax::Loom);
                page.tell("aim", vec![offset.map_or(Value::Null, |offset| Value::Int(offset as i64))]);
            }
            "linked" => {
                let range = self.range(value(0), value(1));
                let link = Some(range).filter(|range| range.length > 0);
                if link != self.link {
                    self.link = link;
                    self.publish(page);
                }
            }
            "jumped" => {
                self.hide_popups(page);
                self.link = None;
                self.buffer.select(self.range(value(0), value(1)));
                self.moved(None, page);
            }
            "drawable" => {
                self.pictures.extend(items(value(0)).iter().map(|name| (text(Some(name)).into(), true)));
                self.publish(page);
            }
            "signed" => self.signed(place(value(0)), value(1), number(value(2)), page),
            "key" => self.key(text(value(0)), &Keys::new(items(values.last())), page),
            "edit" => self.entry(values.first(), page),
            "gutter" => {
                let row = ((number(value(0)) - INSET.height) / CodeLayout::ROW_HEIGHT).floor() as i64;
                let line = usize::try_from(row).ok().and_then(|row| self.layout.rows().get(row)).map(|row| row.line);
                if let Some(line) = line.filter(|line| self.marks.lines().contains_key(line)) {
                    self.reveal(line as i64, 1, page);
                    page.tell("focus", vec![Value::string("code")]);
                }
            }
            "hover" => self.hover(flag(value(0)), Point { x: number(value(1)), y: number(value(2)) }, page),
            "pick" => self.pick(whole(value(0)), page),
            "scrolled" => {
                let offset = number(value(0));
                if passing != Some(offset) {
                    (self.offset, self.page_offset) = (offset, offset);
                    self.scrolled(page);
                }
            }
            "listed" => self.list_offset = number(value(0)),
            "measured" => {
                self.help_height = number(value(0));
                self.place_help(page);
            }
            "query" => {
                self.query = text(value(0)).into();
                self.find_matches();
                self.find(true, self.buffer.selection().location, page);
            }
            "find" | "findKey" => self.find_command(text(value(0)), Keys::new(items(values.last())).shift, page),
            _ => return false,
        }
        true
    }

    fn show_help(&mut self, range: NsRange, blocks: Value, page: &mut EditorAnswer) {
        self.hovered = Some(range);
        self.help = Some(Help { offset: range.location, signature: None });
        page.set("help", blocks);
        self.publish(page);
    }

    fn range(&self, location: Option<&Value>, length: Option<&Value>) -> NsRange {
        let start = place(location).min(self.buffer.length());
        NsRange::new(start, place(length).min(self.buffer.length() - start))
    }

    fn open(&mut self, text: &str, language: &str, page: &mut EditorAnswer) {
        self.buffer.syntax = match language {
            "loom" => Syntax::Loom,
            "json" => Syntax::Json,
            _ => Syntax::Plain,
        };
        self.buffer.reset(text);
        self.mark_changes();
        self.forget_diagnostics();
        self.goal = None;
        page.set("text", Value::string(text));
        self.hide_popups(page);
        self.relayout();
        self.highlight();
        self.publish(page);
        self.scroll_to(0., page);
    }

    fn resize(&mut self, size: Size, advance: f64, page: &mut EditorAnswer) {
        let is_wider = self.size.width != size.width || self.layout.advance != advance;
        self.size = size;
        self.layout.advance = advance;
        self.hide_popups(page);
        if is_wider {
            self.relayout();
        }
        self.publish(page);
    }

    fn relayout(&mut self) {
        self.layout = CodeLayout::new(&self.buffer, self.size.width - GUTTER - INSET.width * 2., self.layout.advance);
    }

    fn mark_changes(&mut self) {
        self.changed_lines = match &self.applied {
            Some(applied) => CodeLineChanges::lines(applied, &self.buffer.text()),
            None => BTreeSet::new(),
        };
    }

    fn forget_diagnostics(&mut self) {
        self.diagnostics.clear();
        self.marks = CodeDiagnosticMarks::default();
    }

    fn highlight(&mut self) {
        if self.matches.is_some() {
            self.find_matches();
        }
        self.highlighted = CodeTokenPages::new(self.buffer.units(), self.buffer.syntax, self.libraries.clone());
        self.match_brackets();
    }

    fn match_brackets(&mut self) {
        self.brackets = self.buffer.matching_brackets(|offset| {
            matches!(
                self.highlighted.kind_at(offset),
                Some(Kind::String | Kind::Key | Kind::Comment | Kind::Interpolation)
            )
        });
    }

    fn reveal(&mut self, line: i64, column: i64, page: &mut EditorAnswer) {
        let number = |place: i64| place.clamp(0, u32::MAX.into()) as u32;
        let range = loom_compiler::diagnostic_ranges(&self.buffer.text(), [(number(line), number(column))]).remove(0);
        self.hide_popups(page);
        self.buffer.select(NsRange::new(range.start.min(self.buffer.length()), 0));
        self.moved(None, page);
    }

    fn moved(&mut self, goal: Option<f64>, page: &mut EditorAnswer) {
        self.goal = goal;
        self.match_brackets();
        let head = self.buffer.head();
        let selects = self.buffer.selection().length != 0;
        self.popup.take_if(|popup| selects || !(popup.list.range.location..=popup.list.range.max() + 1).contains(&head));
        self.reveal_caret(page);
    }

    fn edit(&mut self, then: Then, page: &mut EditorAnswer, change: impl FnOnce(&mut CodeBuffer)) {
        if !self.is_editable {
            return;
        }
        change(&mut self.buffer);
        self.is_behind = false;
        let edit = self.buffer.take_change();
        self.goal = None;
        self.hide_hover(page);
        if let Some(edit) = edit {
            self.mark_changes();
            self.forget_diagnostics();
            self.layout.replace(edit, &self.buffer);
            self.highlighted.replace(NsRange::new(edit.location, edit.removed), edit.inserted, self.buffer.units());
            if let Some(matches) = &mut self.matches {
                matches.replace(edit, &self.buffer);
            }
        }
        self.match_brackets();
        if then == Then::Nothing || self.caret_offset().is_some() {
            self.reveal_caret(page);
        }
        if let Some(edit) = edit {
            if self.buffer.length() <= PART_UNITS {
                page.set("text", Value::string(&self.buffer.text()));
            }
            self.tell_change(edit.location..edit.location + edit.inserted, edit.removed, page);
        }
        match then {
            Then::Nothing => {}
            Then::Help => self.refresh_help(page),
            Then::Complete => self.complete(false, page),
        }
    }

    /// Takes text of an input method: a draft while a part of it is selected, the final text otherwise.
    pub fn compose(
        &mut self,
        text: &str,
        replacing: Option<Range<usize>>,
        selected: Option<Range<usize>>,
        page: &mut EditorAnswer,
    ) {
        let range = |units: Range<usize>| NsRange::new(units.start, units.end.max(units.start) - units.start);
        let then = if selected.is_some() { Then::Nothing } else { Then::Complete };
        self.hide_popups(page);
        self.edit(then, page, |buffer| buffer.compose(text, replacing.map(range), selected.map(range)));
        self.follow(page);
    }

    pub fn keep_draft(&mut self, page: &mut EditorAnswer) {
        self.buffer.keep_draft();
        self.publish(page);
        self.follow(page);
    }

    /// The selection and the draft, from the start of the text.
    pub fn typing(&self) -> (Range<usize>, Option<Range<usize>>) {
        let units = |range: NsRange| range.location..range.max();
        (units(self.buffer.selection()), self.buffer.draft().map(units))
    }

    pub fn turn_back(&mut self, is_undo: bool, page: &mut EditorAnswer) {
        if is_undo { self.undo(page) } else { self.redo(page) }
        self.follow(page);
    }

    /// What a Mac calls the keys that a person may bind anew. False for a name that means nothing here.
    pub fn perform(&mut self, selector: &str, page: &mut EditorAnswer) -> bool {
        let base = selector.trim_end_matches(':');
        let (name, shift) = base.strip_suffix("AndModifySelection").map_or((base, false), |name| (name, true));
        let (key, far, word) = match name {
            "moveUp" => ("up", false, false),
            "moveDown" => ("down", false, false),
            "moveLeft" | "moveBackward" => ("left", false, false),
            "moveRight" | "moveForward" => ("right", false, false),
            "moveWordLeft" | "moveWordBackward" => ("left", false, true),
            "moveWordRight" | "moveWordForward" => ("right", false, true),
            "moveToBeginningOfLine" | "moveToLeftEndOfLine" | "moveToBeginningOfParagraph" | "moveParagraphBackward" => ("left", true, false),
            "moveToEndOfLine" | "moveToRightEndOfLine" | "moveToEndOfParagraph" | "moveParagraphForward" => ("right", true, false),
            "moveToBeginningOfDocument" | "scrollToBeginningOfDocument" => ("up", true, false),
            "moveToEndOfDocument" | "scrollToEndOfDocument" => ("down", true, false),
            "pageUp" | "scrollPageUp" => ("pageUp", false, false),
            "pageDown" | "scrollPageDown" => ("pageDown", false, false),
            "deleteBackward" | "deleteBackwardByDecomposingPreviousCharacter" => ("delete", false, false),
            "deleteForward" => ("forwardDelete", false, false),
            "deleteWordBackward" => ("delete", false, true),
            "deleteWordForward" => ("forwardDelete", false, true),
            "deleteToBeginningOfLine" | "deleteToBeginningOfParagraph" => ("delete", true, false),
            "deleteToEndOfLine" | "deleteToEndOfParagraph" => ("forwardDelete", true, false),
            _ => return false,
        };
        self.key(key, &Keys { command: far, option: word, shift, ..Keys::default() }, page);
        self.follow(page);
        true
    }

    pub fn turns_back(&self, is_undo: bool) -> bool {
        self.is_editable && (self.has_owner || if is_undo { self.buffer.can_undo() } else { self.buffer.can_redo() })
    }

    /// The text of a range and the part of the range that is there, without halves of characters.
    pub fn part(&self, range: Range<usize>) -> Option<(Range<usize>, String)> {
        let whole = |offset: usize| offset - usize::from(self.buffer.splits_pair(offset));
        let (start, end) = (range.start, range.end.min(self.buffer.length()));
        let units = (start <= end).then(|| whole(start)..whole(end))?;
        Some((units.clone(), string(&self.buffer.units()[units])))
    }

    /// The first line of a range, in points from the corner of the text field.
    pub fn frame(&self, range: Range<usize>) -> (Range<usize>, Rect) {
        let start = range.start.min(self.buffer.length());
        let line = self.buffer.lines().line(start);
        let caret = self.layout.caret(start, line);
        let end = range.end.clamp(start, self.buffer.content_of_line(start).end.max(start));
        let last = self.layout.caret(end, line);
        let width = if last.min_y() == caret.min_y() { last.min_x() - caret.min_x() } else { 0. };
        let place = Rect::new(caret.min_x() + INSET.width, caret.min_y() + INSET.height, width, CodeLayout::ROW_HEIGHT);
        (start..end, place)
    }

    pub fn unit_at(&self, x: f64, y: f64) -> usize {
        self.layout.offset_at(Point { x: x - INSET.width, y: y - INSET.height })
    }

    fn arrived(&mut self, part: Option<&Value>, is_last: Option<&Value>) -> Option<String> {
        self.arriving.push_str(text(part));
        flag(is_last).then(|| std::mem::take(&mut self.arriving))
    }

    fn tell_change(&mut self, inserted: Range<usize>, removed: usize, page: &mut EditorAnswer) {
        let units = self.buffer.units();
        let mut end = inserted.end.min(inserted.start + PART_UNITS);
        if self.buffer.splits_pair(end) {
            end -= 1;
        }
        let part = Value::string(&string(&units[inserted.start..end]));
        let place = Value::Int(inserted.start as i64);
        let is_last = Value::Bool(end == inserted.end);
        page.tell("changed", vec![place, Value::Int(removed as i64), part, is_last]);
        self.leaving = end..inserted.end;
    }

    fn undo(&mut self, page: &mut EditorAnswer) {
        if !self.buffer.can_undo() && self.has_owner {
            return page.tell("undo", Vec::new());
        }
        self.hide_popups(page);
        self.edit(Then::Nothing, page, CodeBuffer::undo);
    }

    fn redo(&mut self, page: &mut EditorAnswer) {
        if !self.buffer.can_redo() && self.has_owner {
            return page.tell("redo", Vec::new());
        }
        self.hide_popups(page);
        self.edit(Then::Nothing, page, CodeBuffer::redo);
    }

    fn entry(&mut self, record: Option<&Value>, page: &mut EditorAnswer) {
        let value = |name: &str| field(record, name);
        self.buffer.keep_draft();
        match text(value("kind")) {
            "insert" => self.edit(Then::Complete, page, |buffer| buffer.type_text(text(value("text")))),
            "paste" => {
                self.hide_popups(page);
                self.edit(Then::Nothing, page, |buffer| buffer.insert(text(value("text")), None));
            }
            "set" => {
                let all = NsRange::new(0, self.buffer.length());
                self.edit(Then::Nothing, page, |buffer| buffer.insert(text(value("text")), Some(all)));
            }
            "select" => {
                let start = self.buffer.offset_of_character(place(value("start")));
                let end = self.buffer.offset_of_character(place(value("end"))).max(start);
                self.buffer.select(NsRange::new(start, end - start));
                self.moved(None, page);
            }
            "command" => self.command(text(value("name")), flag(value("shift")), page),
            "click" => {
                let offset = self.offset_at(record);
                self.hide_popups(page);
                self.drag = None;
                if flag(value("shift")) {
                    self.buffer.move_head(offset, true);
                } else {
                    let clicks = value("clicks").map_or(1, |clicks| place(Some(clicks)));
                    let unit = self.buffer.unit(clicks, offset);
                    self.buffer.select(unit);
                    self.drag = (clicks > 1).then_some((self.buffer.selection(), clicks));
                }
                self.moved(None, page);
            }
            "drag" => {
                let offset = self.offset_at(record);
                match self.drag {
                    Some((start, clicks)) => {
                        let unit = self.buffer.unit(clicks, offset);
                        if unit.location < start.location {
                            self.buffer.move_head(start.max(), false);
                            self.buffer.move_head(unit.location, true);
                        } else {
                            self.buffer.select(NsRange::new(start.location, start.max().max(unit.max()) - start.location));
                        }
                    }
                    None => self.buffer.move_head(offset, true),
                }
                self.moved(None, page);
            }
            "focus" => {
                self.is_focused = flag(value("focused"));
                page.tell("focused", vec![Value::Bool(self.is_focused)]);
                if !self.is_focused {
                    self.hide_popups(page);
                }
                self.publish(page);
            }
            _ => {}
        }
    }

    fn offset_at(&self, record: Option<&Value>) -> usize {
        self.layout.offset_at(Point {
            x: number(field(record, "x")) - INSET.width,
            y: number(field(record, "y")) - INSET.height,
        })
    }

    fn command(&mut self, name: &str, is_extending: bool, page: &mut EditorAnswer) {
        let option = Keys { option: true, ..Keys::default() };
        match name {
            "selectAll" => {
                self.buffer.select(NsRange::new(0, self.buffer.length()));
                self.moved(None, page);
            }
            "cut" => {
                self.hide_popups(page);
                self.edit(Then::Nothing, page, |buffer| buffer.insert("", None));
            }
            "deleteBackward" => self.key("delete", &Keys::default(), page),
            "deleteForward" => self.key("forwardDelete", &Keys::default(), page),
            "deleteToStart" => self.key("delete", &option, page),
            "deleteToEnd" => self.key("forwardDelete", &option, page),
            _ => self.key(name, &Keys { shift: is_extending, ..Keys::default() }, page),
        }
    }

    fn key(&mut self, name: &str, keys: &Keys, page: &mut EditorAnswer) {
        self.buffer.keep_draft();
        if let Some(popup) = &mut self.popup {
            match name {
                "up" | "down" => {
                    popup.selected =
                        popup.list.row(popup.selected, if name == "up" { -1 } else { 1 }).unwrap_or(0) as i64;
                    self.publish(page);
                    return self.reveal_completion(page);
                }
                "return" | "tab" => {
                    let selected = popup.selected;
                    return self.pick(selected, page);
                }
                "escape" => {
                    self.popup = None;
                    return self.publish(page);
                }
                "delete" => {}
                _ => self.popup = None,
            }
        }
        let is_far = keys.command;
        let is_word = !is_far && (keys.control || keys.option);
        let near = |step, word, line| {
            if is_far {
                line
            } else if is_word {
                word
            } else {
                step
            }
        };
        let movement = match name {
            "escape" if self.help.is_some() => {
                self.hide_popups(page);
                return self.publish(page);
            }
            "return" => return self.edit(Then::Nothing, page, CodeBuffer::newline),
            "tab" if !keys.shift && self.is_editable => return self.edit(Then::Nothing, page, CodeBuffer::indent),
            "delete" => {
                let then = if self.popup.is_some() { Then::Complete } else { Then::Help };
                return self
                    .edit(then, page, |buffer| buffer.delete(near(Move::Left, Move::WordLeft, Move::LineStart)));
            }
            "forwardDelete" => {
                return self.edit(Then::Nothing, page, |buffer| {
                    buffer.delete(near(Move::Right, Move::WordRight, Move::LineEnd))
                });
            }
            "up" | "down" if !is_far => return self.step(if name == "up" { -1 } else { 1 }, keys.shift, page),
            "pageUp" | "pageDown" => {
                let rows = ((self.size.height / CodeLayout::ROW_HEIGHT) as i64 - 1).max(1);
                return self.step(if name == "pageUp" { -rows } else { rows }, keys.shift, page);
            }
            "up" => Move::Start,
            "down" => Move::End,
            "left" => near(Move::Left, Move::WordLeft, Move::LineStart),
            "right" => near(Move::Right, Move::WordRight, Move::LineEnd),
            "home" => near(Move::LineStart, Move::Start, Move::Start),
            "end" => near(Move::LineEnd, Move::End, Move::End),
            _ => return page.tell("pass", Vec::new()),
        };
        self.buffer.move_caret(movement, keys.shift);
        self.moved(None, page);
    }

    fn step(&mut self, rows: i64, is_extending: bool, page: &mut EditorAnswer) {
        let caret = self.caret_frame();
        let x = self.goal.unwrap_or(caret.min_x());
        let row = (caret.min_y() / CodeLayout::ROW_HEIGHT) as i64 + rows;
        match usize::try_from(row) {
            Err(_) => self.buffer.move_caret(Move::Start, is_extending),
            Ok(row) if row >= self.layout.rows().len() => self.buffer.move_caret(Move::End, is_extending),
            Ok(row) => self.buffer.move_head(self.layout.offset_in_row(row, x), is_extending),
        }
        self.moved(Some(x), page);
    }

    fn shortcut(&mut self, code: i64, held: &[Value], page: &mut EditorAnswer) {
        let keys = Keys::new(held);
        let is_searching = self.matches.is_some();
        let is_next = code == 5 && is_searching;
        // The search field keeps the shortcuts for its own text, except the ones that go to a match.
        let is_elsewhere = is_searching && !self.is_focused && !is_next;
        if keys.command == keys.control || keys.option || is_elsewhere || keys.shift && code != 6 && !is_next {
            return page.tell("pass", Vec::new());
        }
        match code {
            1 => page.tell("save", Vec::new()),
            5 if is_next => self.find_command("next", keys.shift, page),
            3 => self.open_find(page),
            44 if self.buffer.syntax == Syntax::Json => {}
            44 => {
                self.hide_popups(page);
                self.edit(Then::Nothing, page, CodeBuffer::toggle_comment);
            }
            49 => self.complete(true, page),
            6 if !keys.shift => self.undo(page),
            6 | 16 => self.redo(page),
            _ => page.tell("pass", Vec::new()),
        }
    }

    fn open_find(&mut self, page: &mut EditorAnswer) {
        self.hide_popups(page);
        let selected = self.buffer.selected_text();
        if !selected.is_empty() && !loom_strings::characters(&selected).any(is_newline) {
            page.set("query", Value::string(&selected));
            self.query = selected;
        }
        self.find_matches();
        page.set("finding", Value::Bool(true));
        self.publish(page);
        page.tell("focus", vec![Value::string("find.query")]);
    }

    fn find_command(&mut self, name: &str, is_backward: bool, page: &mut EditorAnswer) {
        let selection = self.buffer.selection();
        match name {
            "next" | "return" => {
                self.find(!is_backward, if is_backward { selection.location } else { selection.max() }, page)
            }
            "previous" => self.find(false, selection.location, page),
            "close" | "escape" => {
                self.matches = None;
                page.set("finding", Value::Bool(false));
                self.publish(page);
                page.tell("focus", vec![Value::string("code")]);
            }
            _ => page.tell("pass", Vec::new()),
        }
    }

    fn find_matches(&mut self) {
        self.matches = Some(CodeMatches::search(&self.query, &self.buffer, true));
    }

    fn find(&mut self, is_forward: bool, offset: usize, page: &mut EditorAnswer) {
        let ranges = self.matches.as_ref().map_or(&[][..], CodeMatches::ranges);
        let found = if is_forward {
            ranges.iter().find(|range| range.location >= offset).or(ranges.first())
        } else {
            ranges.iter().rfind(|range| range.location < offset).or(ranges.last())
        };
        match found.copied() {
            Some(range) => {
                self.buffer.select(range);
                self.moved(None, page);
            }
            None => self.publish(page),
        }
    }

    fn caret_frame(&self) -> Rect {
        let head = self.buffer.head();
        self.layout.caret(head, self.buffer.lines().line(head))
    }

    fn caret_offset(&self) -> Option<f64> {
        let caret = self.caret_frame();
        let bottom = caret.max_y() + INSET.height * 2.;
        if caret.min_y() < self.offset {
            Some(caret.min_y())
        } else {
            (bottom > self.offset + self.size.height).then(|| bottom - self.size.height)
        }
    }

    fn reveal_caret(&mut self, page: &mut EditorAnswer) {
        self.publish(page);
        if let Some(offset) = self.caret_offset() {
            self.scroll_to(offset, page);
        }
    }

    fn content_height(&self) -> f64 {
        self.size.height.max(self.layout.height() + INSET.height * 2.)
    }

    fn last_offset(&self) -> f64 {
        self.content_height() - self.size.height
    }

    fn scroll_to(&mut self, offset: f64, page: &mut EditorAnswer) {
        if self.size.height <= 0. {
            return;
        }
        self.offset = offset.clamp(0., self.last_offset());
        if !self.draws_visible_rows() {
            self.publish(page);
        }
    }

    fn publish(&mut self, page: &mut EditorAnswer) {
        let rows = self.visible_rows();
        self.drawn = rows.start.saturating_sub(OVERSCAN)..(rows.end + OVERSCAN).min(self.layout.rows().len());
        self.is_behind = true;
        let caret = self.caret_frame().offset_by(ORIGIN.x, ORIGIN.y);
        let shown = (caret.x, caret.y, self.is_focused && self.is_editable && self.buffer.selection().length == 0);
        if shown != self.caret {
            self.caret = shown;
            self.caret_moves += 1;
        }
        self.offset = self.offset.min(self.last_offset());
        self.scrolled(page);
    }

    fn scrolled(&mut self, page: &mut EditorAnswer) {
        if self.offset == self.shown_offset {
            return;
        }
        self.shown_offset = self.offset;
        let had_popup = self.popup.is_some() || self.help.is_some();
        self.hide_popups(page);
        if had_popup || !self.draws_visible_rows() {
            self.publish(page);
        }
    }

    fn visible_rows(&self) -> Range<usize> {
        let count = self.layout.rows().len();
        let first = (((self.offset - INSET.height) / CodeLayout::ROW_HEIGHT).max(0.) as usize).min(count);
        first..(((self.offset + self.size.height) / CodeLayout::ROW_HEIGHT).ceil() as usize).max(first).min(count)
    }

    fn draws_visible_rows(&self) -> bool {
        let rows = self.visible_rows();
        rows.is_empty() || self.drawn.start <= rows.start && rows.end <= self.drawn.end
    }

    fn hide_hover(&mut self, page: &mut EditorAnswer) {
        self.hovered = None;
        if std::mem::take(&mut self.awaits_hover) {
            page.tell("hovered", vec![Value::Null]);
        }
        if self.help.as_ref().is_some_and(|help| help.signature.is_none()) {
            self.hide_help(page);
        }
    }

    fn hide_help(&mut self, page: &mut EditorAnswer) {
        if self.help.take().is_some() {
            page.set("help", Value::list(Vec::new()));
        }
    }

    fn hide_popups(&mut self, page: &mut EditorAnswer) {
        self.popup = None;
        self.hide_hover(page);
        self.hide_help(page);
    }

    fn can_complete(&self) -> bool {
        self.buffer.syntax != Syntax::Loom
            || self.buffer.head().checked_sub(1).and_then(|at| character_at(self.buffer.units(), at)).is_some_and(
                |letter| {
                    matches!(letter, '.' | '$' | '"' | '_')
                        || letter.is_alphanumeric()
                        || loom_compiler::is_mark(letter)
                },
            )
    }

    fn complete(&mut self, is_forced: bool, page: &mut EditorAnswer) {
        self.popup = None;
        if !self.is_editable || self.buffer.selection().length != 0 {
            self.publish(page);
        } else if is_forced || self.can_complete() {
            let head = self.buffer.head();
            match self.buffer.syntax {
                Syntax::Loom => page.tell("complete", vec![Value::Int(head as i64), Value::Bool(is_forced)]),
                Syntax::Json => {
                    let (range, mut found) =
                        CodeJsonCompletion::complete(&self.buffer.text(), head as i64, &self.json_items, |item| &item.label);
                    found.truncate(MAXIMUM_COMPLETIONS);
                    self.completed(head, is_forced, range, found, page);
                }
                Syntax::Plain => self.refresh_help(page),
            }
        } else {
            self.refresh_help(page);
        }
    }

    fn completed(&mut self, head: usize, is_forced: bool, range: NsRange, items: Vec<CompletionItem>, page: &mut EditorAnswer) {
        if !self.is_editable || head != self.buffer.head() || self.buffer.selection().length != 0 {
            return;
        }
        let units = self.buffer.units();
        let partial = string(&units[range.location..range.max()]);
        let before = |count: usize| range.location.checked_sub(count).and_then(|at| character_at(units, at));
        let is_trigger = match before(1) {
            Some('.') => !before(2).is_some_and(char::is_numeric),
            Some('$') => true,
            Some('"') => crate::is_in_string(units, head),
            _ => false,
        };
        let is_done = matches!(&items[..], [item] if loom_strings::equal(&item.label, &partial));
        if items.is_empty() || is_done || !is_forced && partial.is_empty() && !is_trigger {
            return self.refresh_help(page);
        }
        self.hide_hover(page);
        self.hide_help(page);
        self.popup = Some(Popup { list: CompletionList::new(items, range, &partial), selected: 0 });
        if !self.lists {
            self.scroll_list(0., page);
        }
        self.publish(page);
    }

    fn pick(&mut self, index: i64, page: &mut EditorAnswer) {
        let Some(popup) = self.popup.take_if(|popup| popup.list.item(index).is_some()) else { return };
        let prefix = popup.list.range;
        if self.buffer.selection().length != 0 || self.buffer.head() != prefix.max() {
            return self.publish(page);
        }
        if self.buffer.syntax == Syntax::Json {
            let insert = popup.list.item(index).map(|item| item.insert.clone()).unwrap_or_default();
            self.edit(Then::Nothing, page, |buffer| buffer.insert_snippet(&insert, Some(prefix)));
            return self.refresh_help(page);
        }
        page.tell("choose", [index, prefix.location as i64, prefix.length as i64].map(Value::Int).to_vec());
    }

    fn reveal_completion(&mut self, page: &mut EditorAnswer) {
        let Some(popup) = &self.popup else { return };
        let top = popup.selected as f64 * CompletionList::ROW_HEIGHT;
        let height = self.completion_size(&popup.list).0.height - 8.;
        self.scroll_list(top.min(self.list_offset.max(top + CompletionList::ROW_HEIGHT - height)), page);
    }

    fn scroll_list(&mut self, offset: f64, page: &mut EditorAnswer) {
        if offset != self.list_offset {
            self.list_offset = offset;
            page.tell("scroll", vec![Value::string("completions"), Value::Double(offset)]);
        }
    }

    fn refresh_help(&mut self, page: &mut EditorAnswer) {
        if self.buffer.syntax == Syntax::Loom && self.popup.is_none() && self.buffer.selection().length == 0 {
            return page.tell("sign", vec![Value::Int(self.buffer.head() as i64)]);
        }
        self.hide_signature(page);
        self.publish(page);
    }

    fn hide_signature(&mut self, page: &mut EditorAnswer) {
        if self.help.as_ref().is_some_and(|help| help.signature.is_some()) {
            self.hide_help(page);
        }
    }

    fn signed(&mut self, head: usize, help: Option<&Value>, measured: f64, page: &mut EditorAnswer) {
        if head != self.buffer.head() {
            return;
        }
        match help.filter(|help| **help != Value::Null) {
            Some(help) => {
                self.help = Some(Help { offset: head, signature: Some(EditorPopupLayout::signature_width(measured)) });
                page.set("help", draw::signature_blocks(self.is_dark, help));
            }
            None => self.hide_signature(page),
        }
        self.publish(page);
    }

    fn hover(&mut self, is_inside: bool, point: Point, page: &mut EditorAnswer) {
        let place = Point { x: point.x - INSET.width, y: point.y - INSET.height };
        let offset = if is_inside { self.layout.character_at(place) } else { None };
        if let (Some(offset), Some(range)) = (offset, self.hovered)
            && (range.location..range.max()).contains(&offset)
        {
            return;
        }
        let was_shown = self.hovered.is_some();
        self.hide_hover(page);
        if was_shown {
            self.publish(page);
        }
        if let Some(offset) = offset
            && self.popup.is_none()
            && (self.buffer.syntax == Syntax::Loom || !self.marks.marks().is_empty())
        {
            self.awaits_hover = true;
            page.tell("hovered", vec![Value::Int(offset as i64)]);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    Help,
    Complete,
}

#[derive(Default)]
struct Keys {
    command: bool,
    control: bool,
    option: bool,
    shift: bool,
}

impl Keys {
    fn new(names: &[Value]) -> Self {
        let has = |name: &str| names.iter().any(|value| text(Some(value)) == name);
        Self { command: has("cmd"), control: has("ctrl"), option: has("option"), shift: has("shift") }
    }
}

#[test]
fn editor_appearance_selects_matching_chrome_palettes() {
    let mut editor = CodeEditor::default();
    let [light, dark] = [false, true].map(|dark| {
        assert!(editor.receive("worn", &[Value::Bool(dark)], &mut EditorAnswer::default()));
        assert_eq!(editor.is_dark, dark);
        crate::palette::chrome_colors(editor.is_dark)
    });
    assert!(light.keys().eq(dark.keys()));
    assert_eq!(light["editorBg"].hex, 0xFFFFFF);
    let names = ["editorBg", "gutter", "groupedBackground", "currentLine", "bracketFill", "bracketBorder", "red", "orange"];
    assert_eq!(
        names.map(|name| dark[name].hex),
        [0x18222D, 0x141D27, 0x101820, 0x2EA6FF, 0x2EA6FF, 0x52B8FF, 0xEF5B5B, 0xFFB020]
    );
}
