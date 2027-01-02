mod common;

use common::Dice;
use loom_code_editor::{CodeBuffer, CodeEditor, EditorAnswer, Syntax};
use loom_compiler::{Record, Value};
use std::collections::HashMap;

#[derive(Default)]
struct Page {
    editor: CodeEditor,
    states: HashMap<&'static str, Value>,
    told: Vec<(&'static str, Vec<Value>)>,
    host: Vec<u16>,
    parts: usize,
}

fn record(fields: &[(&str, Value)]) -> Value {
    Value::Record(Record::from_pairs(
        fields.iter().map(|(name, value)| ((*name).into(), value.clone())).collect::<Vec<_>>(),
    ))
}

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.as_record().and_then(|record| record.get(name)).unwrap_or(&Value::Null)
}

fn word(value: &str) -> Value {
    Value::string(value)
}

fn item(label: &str) -> Value {
    record(&[
        ("label", word(label)),
        ("detail", word("")),
        ("kind", word("view")),
        ("summary", word("")),
        ("doc", Value::Null),
    ])
}

fn change(at: i64, removed: i64, inserted: &str) -> Vec<Value> {
    vec![Value::Int(at), Value::Int(removed), word(inserted), Value::Bool(true)]
}

impl Page {
    fn new(text: &str, at: usize, language: &str) -> Self {
        let mut page = Self::default();
        page.send("resized", &[Value::Double(900.), Value::Double(300.), Value::Double(7.5)]);
        page.edit("focus", &[("focused", Value::Bool(true))]);
        page.open(text, at, language);
        page
    }

    fn open(&mut self, text: &str, at: usize, language: &str) {
        self.send("opened", &[word(text), Value::Bool(true), word(language)]);
        self.select(at, at);
    }

    fn send(&mut self, name: &str, values: &[Value]) {
        let mut answer = EditorAnswer::default();
        assert!(self.editor.receive(name, values, &mut answer), "{name}");
        self.states.extend(answer.states);
        self.told = answer.events;
        if name == "opened" && values[1] == Value::Bool(true) {
            self.host = self.text().encode_utf16().collect();
        }
        self.parts = 0;
        let mut told = self.told.iter().find(|(name, _)| *name == "changed").map(|(_, values)| values.clone());
        while let Some(values) = told.take() {
            let [start, removed] = [0, 1].map(|index| values[index].as_int().unwrap() as usize);
            self.host.splice(start..start + removed, values[2].as_str().unwrap().encode_utf16());
            self.parts += 1;
            if values[3] == Value::Bool(false) {
                let mut answer = EditorAnswer::default();
                assert!(self.editor.receive("rest", &[], &mut answer) && answer.states.is_empty());
                assert_eq!(answer.events.len(), 1);
                told = answer.events.pop().map(|(_, values)| values);
            }
        }
        assert!(self.told.iter().filter(|(name, _)| *name == "changed").count() <= 1);
        if self.host.len() <= 1 << 20 && self.states.contains_key("text") {
            assert_eq!(String::from_utf16(&self.host).unwrap(), self.text());
        }
    }

    fn edit(&mut self, kind: &str, fields: &[(&str, Value)]) {
        self.send("edit", &[record(&[&[("kind", word(kind))], fields].concat())]);
    }

    fn compose(&mut self, text: &str, replacing: Option<std::ops::Range<usize>>, selected: Option<std::ops::Range<usize>>) {
        let mut answer = EditorAnswer::default();
        self.editor.compose(text, replacing, selected, &mut answer);
        self.states.extend(answer.states);
        self.told = answer.events;
        self.host = self.text().encode_utf16().collect();
    }

    fn select(&mut self, start: usize, end: usize) {
        self.edit("select", &[("start", Value::Int(start as i64)), ("end", Value::Int(end as i64))]);
    }

    fn insert(&mut self, text: &str) {
        self.edit("insert", &[("text", word(text))]);
    }

    fn pointer(&mut self, kind: &str, column: f64, clicks: i64) {
        let place =
            [("x", Value::Double(6. + column * 7.5)), ("y", Value::Double(12.)), ("clicks", Value::Int(clicks))];
        self.edit(kind, &place);
    }

    fn press(&mut self, name: &str, held: &[&str]) {
        self.send("key", &[word(name), Value::list(held.iter().map(|name| word(name)).collect())]);
    }

    fn shortcut(&mut self, code: i64, held: &[&str], has_owner: bool) {
        let held = held.iter().map(|name| word(name)).collect();
        self.send("owned", &[Value::Bool(has_owner)]);
        self.send("pressed", &[Value::Int(code), Value::list(held)]);
    }

    fn complete(&mut self, start: i64, length: i64, labels: &[&str]) {
        let items = Value::list(labels.iter().map(|label| item(label)).collect());
        self.send(
            "completed",
            &[Value::Int(start + length), Value::Bool(false), Value::Int(start), Value::Int(length), items],
        );
    }

    fn answer(&mut self) {
        while let Some((name, values)) =
            self.told.iter().find(|(name, _)| matches!(*name, "complete" | "sign")).cloned()
        {
            match name {
                "complete" => self.complete(values[0].as_int().unwrap(), 0, &[]),
                _ => self.send("signed", &[values[0].clone(), Value::Null, Value::Double(0.)]),
            }
        }
    }

    fn told(&self, name: &str) -> Option<&[Value]> {
        self.told.iter().find(|(told, _)| *told == name).map(|(_, values)| &values[..])
    }

    fn names(&self) -> Vec<&'static str> {
        self.told.iter().map(|(name, _)| *name).collect()
    }

    fn list(&self, name: &str) -> &[Value] {
        self.states[name].as_list().unwrap()
    }

    fn texts(&self, name: &str, part: &str) -> Vec<&str> {
        self.list(name).iter().filter_map(|value| field(value, part).as_str()).collect()
    }

    fn selection(&self) -> [i64; 2] {
        [0, 1].map(|end| self.list("selection")[end].as_int().unwrap())
    }

    fn text(&self) -> &str {
        self.states["text"].as_str().unwrap()
    }
}

#[test]
fn typing_changes_the_text_and_tells_it() {
    let mut page = Page::new("Text(\"a\")", 9, "plain");
    for (at, letter, text) in [(9, "\n", "Text(\"a\")\n"), (10, ".", "Text(\"a\")\n."), (11, "b", "Text(\"a\")\n.b")] {
        page.insert(letter);
        assert_eq!(page.told("changed"), Some(&change(at, 0, letter)[..]));
        assert_eq!(page.text(), text);
    }
    page.answer();
    assert_eq!(page.selection(), [12, 12]);
    assert_eq!(page.texts("numbers", "text"), ["1", "2"]);
}

#[test]
fn a_read_only_editor_selects_but_keeps_its_text() {
    let mut page = Page::new("one two", 0, "loom");
    page.send("allowed", &[Value::Bool(false)]);
    assert_eq!(page.states["editable"], Value::Bool(false));
    for send in [
        |page: &mut Page| page.insert("x"),
        |page: &mut Page| page.press("delete", &[]),
        |page: &mut Page| page.edit("command", &[("name", word("cut"))]),
        |page: &mut Page| page.send("imported", &[word("ui")]),
        |page: &mut Page| page.send("inserted", &[word("y"), Value::Bool(true)]),
        |page: &mut Page| page.edit("command", &[("name", word("selectAll"))]),
    ] {
        send(&mut page);
        assert_eq!(page.told("changed"), None);
    }
    assert_eq!(page.text(), "one two");
    assert_eq!(page.selection(), [0, 7]);
}

#[test]
fn command_backspace_only_removes_text_before_the_caret() {
    let mut page = Page::new("    Text()", 0, "loom");
    page.press("delete", &["cmd"]);
    assert_eq!(page.text(), "    Text()");
    assert_eq!(page.told("changed"), None);
    page.select(1, 1);
    page.press("delete", &["cmd"]);
    assert_eq!(page.text(), "   Text()");
    page.answer();
    assert_eq!(page.selection(), [0, 0]);
    page.press("home", &[]);
    assert_eq!(page.selection(), [3, 3]);
}

#[test]
fn up_and_down_keep_their_column() {
    let mut page = Page::new("abcdef\nab\nabcdef", 5, "loom");
    for (name, held, selection) in
        [("down", &[][..], [9, 9]), ("down", &[], [15, 15]), ("up", &["shift"], [9, 15]), ("home", &["ctrl"], [0, 0])]
    {
        page.press(name, held);
        assert_eq!(page.selection(), selection, "{name}");
    }
}

#[test]
fn a_click_places_the_caret_and_a_drag_extends_by_words() {
    let mut page = Page::new("one two three", 0, "loom");
    for (kind, column, clicks, selection) in
        [("click", 5., 1, [5, 5]), ("click", 5., 2, [4, 7]), ("drag", 9., 2, [4, 13])]
    {
        page.pointer(kind, column, clicks);
        assert_eq!(page.selection(), selection, "{kind} {clicks}");
    }
}

#[test]
fn shift_arrow_moves_the_dragged_end_of_a_word_selection() {
    let mut page = Page::new("one two three", 0, "loom");
    page.pointer("click", 5., 2);
    page.pointer("drag", 1., 2);
    assert_eq!(page.selection(), [0, 7]);
    page.press("right", &["shift"]);
    assert_eq!(page.selection(), [1, 7]);
    page.pointer("click", 5., 2);
    page.pointer("drag", 9., 2);
    page.press("left", &["shift"]);
    assert_eq!(page.selection(), [4, 12]);
}

#[test]
fn a_completion_is_asked_shown_moved_and_chosen_once() {
    let mut page = Page::new("VSta", 4, "loom");
    page.insert("c");
    assert_eq!(page.told, [("changed", change(4, 0, "c")), ("complete", vec![Value::Int(5), Value::Bool(false)])]);
    page.complete(0, 5, &["VStack", "VStacks"]);
    assert_eq!(page.texts("completions", "label"), ["VStack", "VStacks"]);
    page.press("down", &[]);
    page.press("down", &[]);
    assert_eq!(page.states["selected"], Value::Int(1));
    page.press("return", &[]);
    assert_eq!(page.told, [("choose", vec![Value::Int(1), Value::Int(0), Value::Int(5)])]);
    page.send("chosen", &[Value::Int(0), Value::Int(5), word("VStacks {\n    |\n}"), Value::Bool(false)]);
    assert_eq!(page.text(), "VStacks {\n    |\n}");
    assert!(page.list("completions").is_empty());
    assert_eq!(page.names(), ["changed", "sign"]);
}

#[test]
fn a_late_or_finished_completion_is_not_shown() {
    let mut page = Page::new("VSta", 4, "loom");
    page.insert("c");
    page.select(2, 2);
    page.complete(0, 5, &["VStack"]);
    assert!(page.list("completions").is_empty());
    page.select(5, 5);
    page.complete(0, 5, &["VStac"]);
    assert!(page.list("completions").is_empty());
    page.complete(0, 5, &["VStack"]);
    assert_eq!(page.texts("completions", "label"), ["VStack"]);
    page.press("escape", &[]);
    assert!(page.list("completions").is_empty());
    assert_eq!(page.text(), "VStac");
}

#[test]
fn a_short_editor_scrolls_to_the_selected_completion() {
    let mut page = Page::new("V", 1, "loom");
    page.send("resized", &[Value::Double(600.), Value::Double(128.), Value::Double(7.5)]);
    page.complete(0, 1, &["Va", "Vb", "Vc", "Vd", "Ve"]);
    assert_eq!(field(&page.states["completionFrame"], "h"), &Value::Double(88.));
    page.press("down", &[]);
    assert_eq!(page.told("scroll"), None);
    page.press("down", &[]);
    assert_eq!(page.states["selected"], Value::Int(2));
    assert_eq!(page.told("scroll"), Some(&[word("completions"), Value::Double(40.)][..]));
}

#[test]
fn a_new_list_of_completions_starts_at_its_top() {
    let mut page = Page::new("V", 1, "loom");
    let labels: Vec<_> = (0..20).map(|index| format!("V{index}")).collect();
    let labels: Vec<_> = labels.iter().map(String::as_str).collect();
    page.complete(0, 1, &labels);
    for _ in 0..9 {
        page.press("down", &[]);
    }
    assert_eq!(page.told, [("scroll", vec![word("completions"), Value::Double(160.)])]);
    page.complete(0, 1, &labels);
    assert_eq!(page.told, []);
    page.press("escape", &[]);
    page.complete(0, 1, &labels);
    assert_eq!(page.told, [("scroll", vec![word("completions"), Value::Double(0.)])]);
}

#[test]
fn undo_falls_back_to_the_owner_once_the_text_has_nothing_to_undo() {
    let mut page = Page::new("a", 1, "plain");
    page.insert("b");
    page.shortcut(6, &["cmd"], true);
    assert_eq!((page.text(), page.names()), ("a", vec!["changed"]));
    page.shortcut(6, &["cmd"], true);
    assert_eq!(page.names(), ["undo"]);
    page.shortcut(6, &["cmd", "shift"], true);
    assert_eq!((page.text(), page.names()), ("ab", vec!["changed"]));
    page.shortcut(6, &["cmd", "shift"], true);
    assert_eq!(page.names(), ["redo"]);
    page.shortcut(6, &["cmd", "shift"], false);
    assert_eq!(page.names(), [""; 0]);
}

#[test]
fn comment_shortcuts_leave_json_and_its_undo_history_alone() {
    let source = "{\n  \"a\": 1\n}";
    let mut page = Page::new(source, 0, "json");
    page.select(4, 7);
    let selection = page.selection();
    for key in ["cmd", "ctrl"] {
        page.shortcut(44, &[key], false);
        assert_eq!(page.text(), source);
        assert_eq!(page.selection(), selection);
    }
    page.shortcut(6, &["cmd"], true);
    assert_eq!(page.names(), ["undo"]);
}

#[test]
fn a_shortcut_the_editor_does_not_know_passes_on() {
    let mut page = Page::new("a", 0, "loom");
    page.shortcut(1, &["cmd"], false);
    assert_eq!(page.names(), ["save"]);
    page.shortcut(44, &["ctrl"], false);
    assert_eq!(page.text(), "// a");
    for (code, held) in [(1, &["cmd", "shift"][..]), (1, &["cmd", "ctrl"]), (1, &[]), (0, &["cmd"])] {
        page.shortcut(code, held, false);
        assert_eq!(page.names(), ["pass"], "{code} {held:?}");
    }
}

#[test]
fn the_padding_above_the_first_line_does_not_activate_its_diagnostic() {
    let mut page = Page::new("one\ntwo", 7, "loom");
    let problem = record(&[("line", Value::Int(1)), ("column", Value::Int(1)), ("message", word("Unknown name"))]);
    page.send("diagnosed", &[Value::list(vec![problem])]);
    page.send("gutter", &[Value::Double(7.5)]);
    assert_eq!((page.selection(), page.names()), ([7, 7], vec![]));
    page.send("gutter", &[Value::Double(8.)]);
    assert_eq!((page.selection(), page.names()), ([0, 0], vec!["focus"]));
}

#[test]
fn a_diagnostic_shows_until_the_next_edit_and_its_line_can_be_clicked() {
    let mut page = Page::new("one\ntwo", 0, "loom");
    let problem = record(&[
        ("line", Value::Int(2)),
        ("column", Value::Int(1)),
        ("message", word("Unknown name")),
        ("isError", Value::Bool(true)),
    ]);
    page.send("diagnosed", &[Value::list(vec![problem])]);
    assert_eq!(page.texts("notes", "text"), ["⊗ Unknown name"]);
    assert_eq!(page.list("waves").len(), 1);
    page.send("gutter", &[Value::Double(12.)]);
    assert_eq!((page.selection(), page.names()), ([0, 0], vec![]));
    page.send("gutter", &[Value::Double(30.)]);
    assert_eq!((page.selection(), page.told.clone()), ([4, 4], vec![("focus", vec![word("code")])]));
    page.insert("x");
    page.answer();
    assert!(page.list("notes").is_empty() && page.list("waves").is_empty());
}

#[test]
fn only_rows_near_the_viewport_are_drawn_and_a_caret_move_scrolls_first() {
    let text = (1..=2000).map(|line| format!("line{line}")).collect::<Vec<_>>().join("\n");
    let mut page = Page::new(&text, 0, "loom");
    assert!(page.list("rows").len() < 60);
    page.press("end", &["ctrl"]);
    let end = 2000. * 19. + 16. - 300.;
    assert_eq!(page.told, [("scroll", vec![word("scroll"), Value::Double(end)])]);
    assert_eq!(page.texts("numbers", "text").last(), Some(&"2000"));
    assert!(page.list("rows").len() < 60);
    page.send("scrolled", &[Value::Double(end)]);
    assert_eq!(page.names(), [""; 0]);
    page.send("scrolled", &[Value::Double(19_000.)]);
    assert!(page.texts("numbers", "text").contains(&"1000"));
    page.send("revealed", &[Value::Int(1), Value::Int(1)]);
    assert_eq!(page.told, [("scroll", vec![word("scroll"), Value::Double(0.)])]);
}

#[test]
fn the_offset_a_shorter_page_passes_does_not_close_a_popup() {
    let text = "a\n".repeat(200);
    let mut page = Page::new(&text, 400, "plain");
    page.send("scrolled", &[Value::Double(201. * 19. + 16. - 300.)]);
    page.edit("select", &[("start", Value::Int(0)), ("end", Value::Int(400))]);
    page.insert("b");
    assert_eq!(page.told[0], ("scroll", vec![word("scroll"), Value::Double(0.)]));
    let page_shows = |page: &mut Page, offset| {
        page.complete(0, 1, &["bold"]);
        page.send("scrolled", &[Value::Double(offset)]);
        page.list("completions").len()
    };
    assert_eq!(page_shows(&mut page, 0.), 1);
    assert_eq!(page_shows(&mut page, 5.), 0);
}

#[test]
fn documentation_stays_over_its_name_and_hides_on_an_edit() {
    let mut page = Page::new("VStack {}", 9, "loom");
    let hover = |column: f64| [Value::Bool(true), Value::Double(6. + column * 7.5), Value::Double(12.)];
    page.send("hover", &hover(2.4));
    assert_eq!(page.told, [("hovered", vec![Value::Int(2)])]);
    let doc = record(&[
        ("name", word("VStack")),
        ("kind", word("view")),
        ("signature", word("VStack(spacing)")),
        ("summary", word("A column")),
    ]);
    page.send("documented", &[Value::Int(0), Value::Int(6), doc.clone()]);
    assert_eq!(page.list("help").len(), 5);
    page.send("hover", &hover(5.4));
    assert_eq!((page.list("help").len(), page.names()), (5, vec![]));
    page.send("hover", &hover(7.4));
    assert_eq!(page.list("help").len(), 0);
    assert_eq!(page.told, [("hovered", vec![Value::Null]), ("hovered", vec![Value::Int(7)])]);
    page.send("documented", &[Value::Int(0), Value::Int(6), doc]);
    page.insert(" ");
    assert!(page.list("help").is_empty());
}

#[test]
fn the_help_of_a_call_is_as_wide_as_its_text_and_as_high_as_its_blocks() {
    let mut page = Page::new("Text(", 5, "loom");
    let help = record(&[
        ("name", word("Text")),
        ("signature", word("Text(text)")),
        ("parameters", Value::list(Vec::new())),
        ("active", Value::Int(0)),
        ("summary", word("A line")),
    ]);
    page.send("signed", &[Value::Int(4), help.clone(), Value::Double(300.)]);
    assert!(!page.states.contains_key("help") || page.list("help").is_empty());
    page.send("signed", &[Value::Int(5), help, Value::Double(300.)]);
    assert_eq!(page.list("help").len(), 2);
    page.send("measured", &[Value::Double(50.)]);
    assert_eq!(["w", "h"].map(|side| field(&page.states["helpFrame"], side).clone()), [336., 50.].map(Value::Double));
    page.send("signed", &[Value::Int(5), Value::Null, Value::Double(0.)]);
    assert!(page.list("help").is_empty());
}

#[test]
fn a_hint_keeps_its_width_when_the_whole_text_is_replaced() {
    let mut page = Page::new("Text(", 5, "loom");
    let help =
        record(&[("name", word("Text")), ("signature", word("Text(text)")), ("parameters", Value::list(vec![]))]);
    page.send("signed", &[Value::Int(5), help, Value::Double(306.5)]);
    page.send("measured", &[Value::Double(59.)]);
    let width = |page: &Page| field(&page.states["helpFrame"], "w").as_double();
    assert_eq!(width(&page), Some(342.5));
    page.edit("set", &[("text", word("new"))]);
    assert_eq!((page.text(), width(&page)), ("new", Some(342.5)));
}

#[test]
fn find_counts_matches_that_select_a_whole_emoji() {
    for (text, query) in [("👍🏽 👋🏽", "🏽"), ("👩‍💻 👩‍🚀", "👩")] {
        let mut page = Page::new(text, 0, "loom");
        page.shortcut(3, &["cmd"], false);
        page.send("query", &[word(query)]);
        assert_eq!((page.selection(), page.states["found"].as_str()), ([0, 1], Some("1 of 2")));
        page.send("find", &[word("next")]);
        assert_eq!((page.selection(), page.states["found"].as_str()), ([2, 3], Some("2 of 2")));
        page.send("find", &[word("previous")]);
        assert_eq!(page.states["found"].as_str(), Some("1 of 2"));
    }
}

#[test]
fn find_moves_between_matches_and_closes_on_escape() {
    let mut page = Page::new("Row row\nrow", 0, "loom");
    page.shortcut(3, &["cmd"], false);
    assert_eq!(
        (&page.states["finding"], page.told.clone()),
        (&Value::Bool(true), vec![("focus", vec![word("find.query")])])
    );
    page.send("query", &[word("row")]);
    assert_eq!((page.selection(), page.states["found"].as_str()), ([0, 3], Some("1 of 3")));
    page.send("find", &[word("next")]);
    assert_eq!(page.selection(), [4, 7]);
    page.send("findKey", &[word("return"), Value::list(vec![word("shift")])]);
    page.send("find", &[word("previous")]);
    assert_eq!((page.selection(), page.states["found"].as_str()), ([8, 11], Some("3 of 3")));
    page.send("query", &[word("none")]);
    assert_eq!(page.states["found"].as_str(), Some("No matches"));
    page.send("findKey", &[word("escape"), Value::list(Vec::new())]);
    assert_eq!(
        (&page.states["finding"], page.told.clone()),
        (&Value::Bool(false), vec![("focus", vec![word("code")])])
    );
}

#[test]
fn a_text_that_comes_in_parts_opens_with_its_last_part() {
    let mut page = Page::new("old", 3, "plain");
    for part in ["let a", " = 1\r", "\nlet é"] {
        page.send("opened", &[word(part), Value::Bool(false), word("loom")]);
        assert_eq!((page.text(), page.names()), ("old", vec![]));
    }
    page.send("opened", &[word(" = 2"), Value::Bool(true), word("loom")]);
    assert_eq!(page.text(), "let a = 1\r\nlet é = 2");
    page.open("new", 3, "plain");
    assert_eq!(page.text(), "new");
}

#[test]
fn new_text_forgets_undo_and_diagnostics() {
    let mut page = Page::new("a", 1, "loom");
    page.insert("b");
    let problem = record(&[
        ("line", Value::Int(1)),
        ("column", Value::Int(1)),
        ("message", word("Bad")),
        ("isError", Value::Bool(true)),
    ]);
    page.send("diagnosed", &[Value::list(vec![problem])]);
    page.open("c", 0, "json");
    page.shortcut(6, &["cmd"], false);
    assert_eq!((page.text(), page.names()), ("c", vec![]));
    assert!(page.list("notes").is_empty());
}

#[test]
fn an_insertion_with_its_import_can_leave_fewer_rows() {
    let mut page = Page::new("one\ntwo\nthree", 0, "loom");
    page.select(0, 13);
    page.send("imported", &[word("ui")]);
    assert_eq!(page.names(), ["changed"]);
    page.send("inserted", &[word("Text(\"|\")"), Value::Bool(true)]);
    assert_eq!(page.names(), ["changed", "sign"]);
    page.answer();
    assert_eq!(page.text(), "import ui\nText(\"|\")");
    assert_eq!(page.texts("numbers", "text"), ["1", "2"]);
}

#[test]
fn a_page_that_grows_is_tall_enough_before_it_scrolls() {
    let mut page = Page::new(&["a"; 30].join("\n"), 59, "loom");
    page.send("imported", &[word("ui")]);
    assert_eq!(page.told("scroll"), Some(&[word("scroll"), Value::Double(305.)][..]));
    assert_eq!(page.states["contentHeight"], Value::Double(605.));
}

#[test]
fn a_long_insertion_comes_and_is_told_in_parts_and_is_one_step_of_undo() {
    let mut page = Page::new("abc", 1, "plain");
    let part = format!("{}\n", "👍".repeat(40)).repeat(1 << 13);
    page.send("inserted", &[word(&part), Value::Bool(false)]);
    assert_eq!((page.text(), page.names()), ("abc", vec![]));
    page.send("inserted", &[word(&part), Value::Bool(true)]);
    let whole = format!("a{part}{part}bc");
    assert!(page.parts == 2 && String::from_utf16(&page.host).unwrap() == whole);
    page.shortcut(6, &["cmd"], false);
    assert_eq!((page.text(), page.parts), ("abc", 1));
    page.shortcut(6, &["cmd", "shift"], false);
    assert!(page.parts == 2 && String::from_utf16(&page.host).unwrap() == whole);
}

#[test]
fn an_event_of_another_page_is_not_taken() {
    let mut answer = EditorAnswer::default();
    assert!(!CodeEditor::default().receive("dismiss", &[], &mut answer));
    assert!(answer.states.is_empty() && answer.events.is_empty());
}

#[test]
fn a_place_in_characters_is_the_same_place_in_units() {
    let words = [
        "a", "e\u{301}", "\u{301}", "👍", "🏽", "\u{200D}", "🇫", "🇷", "\u{FE0F}", " ", "\n", "\r", "\r\n", "क",
        "\u{94D}", "word",
    ];
    let mut dice = Dice(11);
    for _ in 0..200 {
        let text: String = (0..dice.range(0, 30)).map(|_| *dice.pick(&words)).collect();
        let buffer = CodeBuffer::new(&text, Syntax::Plain);
        let mut offset = 0;
        for (index, letter) in loom_strings::characters(&text).enumerate() {
            assert_eq!(buffer.offset_of_character(index), offset, "{text:?} {index}");
            offset += letter.encode_utf16().count();
        }
        let count = loom_strings::characters(&text).count();
        assert_eq!([count, count + 5].map(|end| buffer.offset_of_character(end)), [offset; 2], "{text:?}");
    }
}

fn entry(fields: &[(&str, Value)]) -> Value {
    let plain = [("name", word("feed.load")), ("kind", word("pure")), ("signature", word("feed.load()")), ("summary", word("Loads rows"))];
    record(&[&plain[..], fields].concat())
}

fn parameter(name: &str, summary: Value) -> Value {
    record(&[("name", word(name)), ("type", word("int")), ("summary", summary)])
}

fn lines(blocks: &[Value]) -> Vec<String> {
    let line = |block: &Value| Some(field(block, "spans").as_list()?.iter().filter_map(|span| field(span, "text").as_str()).collect());
    blocks.iter().filter_map(line).collect()
}

fn documented(fields: &[(&str, Value)]) -> Vec<Value> {
    let mut page = Page::new("load", 0, "loom");
    page.send("documented", &[Value::Int(0), Value::Int(4), entry(fields)]);
    let blocks = page.list("help");
    blocks[..blocks.len() - 1].to_vec()
}

#[test]
fn a_documentation_shows_only_the_sections_it_has() {
    let title = ["feed.load", "feed.load()"];
    let sections = |fields: &[(&str, Value)]| lines(&documented(fields)).split_off(2);
    assert_eq!(lines(&documented(&[]))[..2], title);
    assert_eq!(sections(&[("detail", word("")), ("example", word(""))]), ["Loads rows"]);
    assert_eq!(sections(&[("detail", word("Long")), ("example", word("load()"))]), ["Long", "Example", "load()"]);
    let parameters = Value::list(vec![parameter("id", word("Row id")), parameter("limit", Value::Null)]);
    assert_eq!(sections(&[("parameters", parameters)]), ["Loads rows", "Parameters", "• id: int — Row id\n• limit: int"]);
    assert_eq!(sections(&[("returns", word("Row")), ("shape", word("{ id }"))]), ["Loads rows", "Returns", "Row\n{ id }"]);
    assert_eq!(sections(&[("shape", word("{ id }"))]), ["Loads rows", "Returns", "{ id }"]);
}

#[test]
fn trust_is_coloured_by_the_permission_and_then_by_the_access() {
    let badge = |access: &str, permission: &str| {
        let blocks = documented(&[("access", word(access)), ("permission", word(permission))]);
        let badge = field(&blocks[1], "badges").as_list().unwrap()[1].clone();
        ["text", "color"].map(|name| field(&badge, name).as_str().unwrap().to_string())
    };
    assert_eq!(badge("app", "contacts"), ["contacts · app", "#007AFF"]);
    assert_eq!(badge("user", "chats.read"), ["chats.read · user", "#007AFF"]);
    assert_eq!(badge("app", ""), ["app", "#FF3B30"]);
    assert_eq!(badge("user", ""), ["user", "#FF9500"]);
    assert_eq!(badge("public", ""), ["public", "#34C759"]);
    let blocks = documented(&[("category", word("Feed"))]);
    assert_eq!(field(&blocks[1], "badges").as_list().unwrap().len(), 1);
    assert_eq!(field(&field(&blocks[1], "category").as_list().unwrap()[0], "text"), &word("Feed"));
}

#[test]
fn the_help_of_a_call_marks_the_parameter_at_the_caret() {
    let spans = |active: i64| {
        let parameters = Value::list(vec![parameter("id", Value::Null), parameter("limit", Value::Null)]);
        let help = [("name", word("load")), ("parameters", parameters), ("active", Value::Int(active)), ("returns", word("Row"))];
        let mut page = Page::new("load(", 5, "loom");
        page.send("signed", &[Value::Int(5), record(&help), Value::Double(0.)]);
        let blocks = page.list("help").to_vec();
        assert_eq!(lines(&blocks), ["load(id: int, limit: int) -> Row"]);
        let spans = field(&blocks[0], "spans").as_list().unwrap().iter().filter(|span| field(span, "underline") == &Value::Bool(true));
        spans.map(|span| field(span, "text").as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(spans(1), ["limit: int"]);
    assert!(spans(4).is_empty());
}

#[test]
fn the_title_of_a_row_marks_what_was_typed() {
    let row = record(&[("label", word("load")), ("kind", word("pure")), ("doc", entry(&[("returns", word("Row"))]))]);
    let mut page = Page::new("LO", 2, "loom");
    page.send("completed", &[Value::Int(2), Value::Bool(false), Value::Int(0), Value::Int(2), Value::list(vec![row])]);
    let rows = page.list("completions").to_vec();
    let title: Vec<_> = field(&rows[0], "title").as_list().unwrap().iter().map(|span| ["text", "weight"].map(|name| field(span, name).as_str().unwrap())).collect();
    assert_eq!(title, [["lo", "semibold"], ["ad", "regular"], ["() -> Row", "regular"]]);
}

#[test]
fn a_draft_is_replaced_until_its_word_is_final_and_undone_at_once() {
    let mut page = Page::new("let a = 1", 4, "plain");
    page.compose("に", None, Some(1..1));
    page.compose("にほ", None, Some(2..2));
    assert_eq!((page.text(), page.editor.typing()), ("let にほa = 1".into(), (6..6, Some(4..6))));
    page.compose("日本", None, Some(0..2));
    assert_eq!((page.text(), page.editor.typing()), ("let 日本a = 1".into(), (4..6, Some(4..6))));
    page.compose("日本", None, None);
    assert_eq!((page.text(), page.editor.typing()), ("let 日本a = 1".into(), (6..6, None)));
    page.shortcut(6, &["cmd"], false);
    assert_eq!(page.text(), "let a = 1");
    page.shortcut(6, &["cmd", "shift"], false);
    assert_eq!(page.text(), "let 日本a = 1");
}

#[test]
fn a_draft_takes_the_place_of_a_selection_or_a_range_and_an_empty_one_removes_it() {
    let mut page = Page::new("name = e", 0, "plain");
    page.select(0, 4);
    page.compose("´", None, Some(1..1));
    assert_eq!(page.text(), "´ = e");
    page.compose("", None, Some(0..0));
    assert_eq!((page.text(), page.editor.typing()), (" = e".into(), (0..0, None)));
    page.compose("é", Some(3..4), None);
    assert_eq!((page.text(), page.editor.typing()), (" = é".into(), (4..4, None)));
    page.compose("x", None, Some(1..1));
    page.press("left", &[]);
    assert_eq!((page.text(), page.editor.typing()), (" = éx".into(), (4..4, None)));
}

#[test]
fn committing_a_draft_keeps_the_literal_text_of_the_input_method() {
    let mut page = Page::new("Text", 4, "loom");
    page.compose("（", None, Some(1..1));
    page.compose("(", None, None);
    assert_eq!((page.text(), page.editor.typing()), ("Text(".into(), (5..5, None)));
    page.shortcut(6, &["cmd"], false);
    assert_eq!(page.text(), "Text");
    page.shortcut(6, &["cmd", "shift"], false);
    assert_eq!(page.text(), "Text(");
}

#[test]
fn a_mac_finds_the_letters_and_the_place_of_a_draft() {
    let mut page = Page::new("a\n🎈b", 3, "plain");
    page.compose("漢", None, Some(1..1));
    assert_eq!(page.editor.part(0..90), Some((0..6, "a\n🎈漢b".into())));
    assert_eq!(page.editor.part(3..4), Some((2..4, "🎈".into())));
    assert_eq!(page.editor.part(7..8), None);
    let (units, place) = page.editor.frame(0..6);
    assert_eq!((units, place.min_x(), place.min_y()), (0..1, 6., 8.));
    assert_eq!(page.editor.frame(4..5).1.min_y(), 27.);
    assert_eq!(page.editor.unit_at(6., 9.), 0);
}

#[test]
fn the_undo_of_a_menu_works_while_there_is_something_to_undo() {
    let mut page = Page::new("a", 1, "plain");
    assert!(!page.editor.turns_back(true));
    page.insert("b");
    assert!(page.editor.turns_back(true) && !page.editor.turns_back(false));
    let mut answer = EditorAnswer::default();
    page.editor.turn_back(true, &mut answer);
    assert!(!page.editor.turns_back(true) && page.editor.turns_back(false));
    page.send("owned", &[Value::Bool(true)]);
    page.editor.turn_back(true, &mut answer);
    assert_eq!(answer.events.last().map(|(name, _)| *name), Some("undo"));
}

#[test]
fn a_documentation_shows_the_color_the_picture_and_the_source_of_its_name() {
    let mut page = Page::new("Image(\"star\").color(.accent).fill(\"#FF0000\")", 0, "loom");
    let theme = |color: &str| record(&[("accent", Value::list([color == "day", false, color != "day", true].map(|on| Value::Double(on.into())).to_vec()))]);
    page.send("worn", &[Value::Bool(true), theme("night"), theme("day"), theme("night")]);
    page.send("drawable", &[Value::list(vec![word("star")])]);
    let mut shown = |start: i64, length: i64, kind: &str, name: &str| {
        let doc = record(&[("name", word(name)), ("kind", word(kind)), ("snippet", word("let a = 1"))]);
        page.send("documented", &[Value::Int(start), Value::Int(length), doc]);
        let blocks = page.list("help");
        assert_eq!(lines(blocks)[blocks.len() - 4..][..2], ["Definition", "let a = 1"], "{:?}", lines(blocks));
        let preview = blocks.iter().find(|block| field(block, "kind") == &word("preview")).cloned().unwrap();
        (lines(&[preview.clone()]).remove(0), ["color", "symbol"].map(|name| field(&preview, name).as_str().unwrap().to_string()))
    };
    assert_eq!(shown(21, 6, "token", "accent"), (".accent\nDay #FF0000  ·  Night #0000FF".into(), ["#0000FF".into(), "".into()]));
    assert_eq!(shown(34, 9, "string", "text"), ("#FF0000\nLiteral color".into(), ["#FF0000".into(), "".into()]));
    assert_eq!(shown(6, 6, "string", "text"), ("star\n14 × 14 pt".into(), ["".into(), "star".into()]));
}

#[test]
fn a_problem_explains_itself_and_other_places_ask_the_host() {
    let mut page = Page::new("Text(a)\n", 0, "plain");
    let problem = [("line", Value::Int(1)), ("column", Value::Int(6)), ("message", word("unknown name")), ("isError", Value::Bool(true))];
    page.send("diagnosed", &[Value::list(vec![record(&problem)])]);
    page.send("looked", &[Value::Int(5)]);
    assert_eq!(lines(page.list("help")), ["Compile Error", "Line 1, Column 6", "unknown name"]);
    page.send("looked", &[Value::Int(0)]);
    assert_eq!(page.told("explain"), Some(&[Value::Int(0)][..]));
}

#[test]
fn a_held_key_marks_a_name_and_a_click_selects_its_declaration() {
    let mut page = Page::new("state a = 1\nText(a)", 0, "loom");
    page.send("aimed", &[Value::Double(46. + 7.5 * 5.5), Value::Double(30.)]);
    assert_eq!(page.told("aim"), Some(&[Value::Int(17)][..]));
    page.send("aimed", &[Value::Double(700.), Value::Double(30.)]);
    assert_eq!(page.told("aim"), Some(&[Value::Null][..]));
    let fills = page.list("fills").len();
    page.send("linked", &[Value::Int(17), Value::Int(1)]);
    assert_eq!((page.list("fills").len(), &page.states["linked"]), (fills + 1, &Value::Bool(true)));
    page.send("jumped", &[Value::Int(6), Value::Int(1)]);
    assert_eq!((page.editor.typing().0, &page.states["linked"]), (6..7, &Value::Bool(false)));
}

#[test]
fn a_known_picture_stands_after_its_line_and_an_unknown_one_is_asked_once() {
    let mut page = Page::default();
    page.send("resized", &[Value::Double(900.), Value::Double(300.), Value::Double(7.5)]);
    page.send("opened", &[word("Image(\"star\")\nImage(\"nothing\")"), Value::Bool(true), word("loom")]);
    assert_eq!(page.told("pictures"), Some(&[Value::list(vec![word("star"), word("nothing")])][..]));
    assert!(page.list("pictures").is_empty());
    page.send("drawable", &[Value::list(vec![word("star")])]);
    let names: Vec<_> = page.list("pictures").iter().map(|picture| field(picture, "name").clone()).collect();
    assert_eq!((names, page.told("pictures")), (vec![word("star")], None));
}

#[test]
fn the_keys_of_a_mac_keep_their_meaning_in_code() {
    let mut page = Page::new("one two\n    three four\nfive", 14, "plain");
    let mut perform = |name: &str| {
        let mut answer = EditorAnswer::default();
        assert!(page.editor.perform(name, &mut answer), "{name}");
        page.editor.typing().0
    };
    assert_eq!(perform("moveUp:"), 6..6);
    assert_eq!(perform("moveDown:"), 14..14);
    assert_eq!(perform("moveWordRight:"), 17..17);
    assert_eq!(perform("moveWordLeftAndModifySelection:"), 12..17);
    assert_eq!(perform("moveToEndOfParagraph:"), 22..22);
    assert_eq!(perform("moveToBeginningOfDocument:"), 0..0);
    perform("deleteToEndOfParagraph:");
    perform("moveToEndOfDocument:");
    perform("deleteWordBackward:");
    assert_eq!(page.editor.part(0..90).unwrap().1, "\n    three four\n");
    assert!(!page.editor.perform("complete:", &mut EditorAnswer::default()));
}

#[test]
fn lists_in_a_small_editor_leave_the_line_under_the_caret_free() {
    let mut page = Page::default();
    page.send("resized", &[Value::Double(588.), Value::Double(399.), Value::Double(7.5)]);
    page.send("opened", &[word(&format!("{}V", "\n".repeat(11))), Value::Bool(true), word("loom")]);
    let row = |name: &str| record(&[("label", word(name)), ("kind", word("view")), ("doc", record(&[("name", word(name))]))]);
    let names: Vec<_> = (0..9).map(|index| row(&format!("V{index}"))).collect();
    let list = |page: &mut Page, width: f64, height: f64| {
        page.send("resized", &[Value::Double(width), Value::Double(height), Value::Double(7.5)]);
        page.select(12, 12);
        page.send("completed", &[Value::Int(12), Value::Bool(false), Value::Int(11), Value::Int(1), Value::list(names.clone())]);
    };
    list(&mut page, 588., 399.);
    let side = |page: &Page, name: &str| field(&page.states["completionFrame"], name).as_double().unwrap();
    let (y, h) = (side(&page, "y"), side(&page, "h"));
    let line = 8. + 11. * 19.;
    assert!(y + h <= line || y >= line + 19., "{y} {h}");
    assert_eq!((h, side(&page, "w"), side(&page, "list")), (208., 588., 318.));
    list(&mut page, 500., 399.);
    assert_eq!((side(&page, "w"), side(&page, "list")), (450., 450.));
    list(&mut page, 1200., 900.);
    assert_eq!((side(&page, "h"), side(&page, "w"), side(&page, "list")), (288., 811., 450.));
}

#[test]
fn the_next_match_is_found_while_the_search_field_has_the_keyboard() {
    let mut page = Page::new("one two one two one", 0, "plain");
    page.shortcut(5, &["cmd"], false);
    assert_eq!(page.names(), ["pass"]);
    page.shortcut(3, &["cmd"], false);
    page.send("query", &[word("one")]);
    page.edit("focus", &[("focused", Value::Bool(false))]);
    for (held, found) in [(&["cmd"][..], "2 of 3"), (&["cmd"], "3 of 3"), (&["cmd", "shift"], "2 of 3")] {
        page.shortcut(5, held, false);
        assert_eq!(page.states["found"].as_str(), Some(found));
    }
    page.shortcut(44, &["cmd"], false);
    assert_eq!((page.names(), page.text()), (vec!["pass"], "one two one two one"));
}

#[test]
fn a_json_text_completes_without_asking_the_host() {
    let keys = ["title", "theme", "id"].map(|label| record(&[("label", word(label)), ("insert", word(&format!("{label}!"))), ("kind", word("field"))]));
    let mut page = Page::new("{}", 1, "json");
    page.send("known", &[Value::list(Vec::new()), Value::list(keys.to_vec())]);
    page.insert("\"t");
    assert_eq!(page.told("complete"), None);
    assert_eq!(page.list("completions").len(), 2);
    page.press("down", &[]);
    page.press("return", &[]);
    assert_eq!(page.text(), "{\"theme!}");
    assert!(page.told("choose").is_none() && page.told("sign").is_none() && page.list("completions").is_empty());
    page.select(0, 0);
    page.insert("a");
    assert!(page.told("complete").is_none() && page.list("completions").is_empty());
}

#[test]
fn the_lines_that_differ_from_the_applied_text_are_marked_after_every_edit() {
    let mut page = Page::new("one\ntwo\nthree", 7, "plain");
    let marks = |page: &Page| page.list("fills").iter().filter(|fill| field(fill, "w") == &Value::Double(3.)).count();
    page.send("marked", &[word("one\ntwo\n"), Value::Bool(false)]);
    page.send("marked", &[word("three"), Value::Bool(true)]);
    assert_eq!(marks(&page), 0);
    page.insert("!");
    assert_eq!(marks(&page), 1);
    page.insert("\nmore");
    assert_eq!(marks(&page), 2);
    page.open("one\ntwo\nthree", 0, "plain");
    assert_eq!(marks(&page), 0);
    page.insert("x");
    page.send("marked", &[Value::list(Vec::new())]);
    assert_eq!(marks(&page), 0);
    page.insert("y");
    assert_eq!(marks(&page), 0);
}

#[test]
fn redo_of_a_line_edit_keeps_the_end_of_the_selection_that_moves() {
    for (text, at, key) in [("abc\ndef", 7, "up"), ("abc\r\ndef", 8, "up"), ("👍e\u{301}\ndef", 8, "up"), ("abc\ndef", 0, "down")] {
        for is_comment in [false, true] {
            let mut page = Page::new(text, at, "loom");
            page.press(key, &["shift", "cmd"]);
            if is_comment {
                page.shortcut(44, &["cmd"], false);
            } else {
                page.press("tab", &[]);
            }
            let done = (page.text().to_string(), page.editor.typing());
            page.press("left", &["shift"]);
            let direct = page.selection();
            page.shortcut(6, &["cmd"], false);
            assert_eq!(page.text(), text);
            page.shortcut(6, &["cmd", "shift"], false);
            assert_eq!((page.text().to_string(), page.editor.typing()), done);
            page.press("left", &["shift"]);
            assert_eq!(page.selection(), direct, "{text:?} {key} {is_comment}");
        }
    }
}

#[test]
fn a_comment_that_changes_nothing_leaves_the_history() {
    for blank in ["", " ", "\n\n", "\r\n\r\n"] {
        let mut page = Page::new(blank, 0, "loom");
        page.insert("e\u{301}👍");
        page.shortcut(6, &["cmd"], false);
        page.edit("command", &[("name", word("selectAll"))]);
        page.shortcut(44, &["cmd"], false);
        assert_eq!(page.text(), blank);
        page.shortcut(6, &["cmd", "shift"], false);
        assert_eq!(page.text(), format!("e\u{301}👍{blank}"));
        page.shortcut(6, &["cmd"], false);
        assert_eq!(page.text(), blank);
    }
}

#[test]
fn a_selection_closes_the_suggestions() {
    for (before, characters) in [("", 0), ("\n", 1), ("\r\n", 1), ("👍 e\u{301} ", 4)] {
        let text = format!("{before}VSta");
        let at = text.encode_utf16().count();
        for is_whole in [false, true] {
            let mut page = Page::new(&text, at, "loom");
            page.insert("c");
            page.complete(at as i64 - 4, 5, &["VStack", "VStacks"]);
            assert!(!page.list("completions").is_empty());
            if is_whole {
                page.edit("command", &[("name", word("selectAll"))]);
            } else {
                page.select(characters + 3, characters + 5);
            }
            assert!(page.list("completions").is_empty());
            page.press("return", &[]);
            assert!(!page.names().contains(&"choose"), "{:?}", page.told);
            page.shortcut(6, &["cmd"], false);
            assert_eq!(page.text(), format!("{text}c"));
        }
    }
}

#[test]
fn a_text_over_a_draft_takes_the_whole_range_it_names() {
    for (text, at, from, to, result) in [
        ("abc", 3, 2, 4, "ab日"),
        ("ab\nc", 4, 3, 5, "ab\n日"),
        ("ab\r\nc", 5, 4, 6, "ab\r\n日"),
        ("a👍", 3, 1, 4, "a日"),
        ("e\u{301}", 2, 0, 3, "日"),
        ("", 0, 0, 1, "日"),
        ("abc", 1, 1, 3, "a日c"),
    ] {
        let mut page = Page::new(text, at, "plain");
        page.compose("に", None, Some(1..1));
        page.compose("日", Some(from..to), None);
        assert_eq!(page.text(), result);
        page.shortcut(6, &["cmd"], false);
        assert_eq!(page.text(), text);
        page.shortcut(6, &["cmd", "shift"], false);
        assert_eq!(page.text(), result);
        page.shortcut(6, &["cmd"], false);
        page.select(at, at);
        page.compose("に", None, Some(1..1));
        page.compose("日", Some(from..to), Some(1..1));
        assert_eq!(page.text(), result);
        page.compose("日", None, None);
        assert_eq!(page.text(), result);
        page.shortcut(6, &["cmd"], false);
        assert_eq!(page.text(), text);
    }
}

#[test]
fn a_draft_given_up_keeps_what_can_be_redone() {
    for (text, typed) in [("a", "b"), ("", "é👍"), ("a\r\n", "b"), ("a\n", "e\u{301}")] {
        let at = text.encode_utf16().count();
        for selected in [Some(0..0), None] {
            let mut page = Page::new(text, at, "plain");
            page.insert(typed);
            page.shortcut(6, &["cmd"], false);
            page.compose("に", None, Some(1..1));
            page.compose("にほ", None, Some(2..2));
            page.compose("", None, selected);
            assert_eq!(page.text(), text);
            page.shortcut(6, &["cmd", "shift"], false);
            assert_eq!(page.text(), format!("{text}{typed}"));
            page.shortcut(6, &["cmd"], false);
            page.compose("に", None, Some(1..1));
            page.compose("日", None, None);
            page.shortcut(6, &["cmd", "shift"], false);
            assert_eq!(page.text(), format!("{text}日"));
        }
    }
}

#[test]
fn a_read_only_editor_has_no_suggestions() {
    for before in ["", "\n", "\r\n", "👍 e\u{301} "] {
        let text = format!("{before}VSta");
        let at = text.encode_utf16().count();
        let mut page = Page::new(&text, at, "loom");
        page.insert("c");
        page.complete(at as i64 - 4, 5, &["VStack", "VStacks"]);
        page.send("allowed", &[Value::Bool(false)]);
        assert!(page.list("completions").is_empty());
        page.press("return", &[]);
        assert!(!page.names().contains(&"choose"), "{:?}", page.told);
        page.complete(at as i64 - 4, 5, &["VStack", "VStacks"]);
        assert!(page.list("completions").is_empty());
        assert_eq!(page.text(), format!("{text}c"));
        page.send("allowed", &[Value::Bool(true)]);
        page.complete(at as i64 - 4, 5, &["VStack", "VStacks"]);
        assert!(!page.list("completions").is_empty());
    }
}

#[test]
fn a_text_for_a_named_range_is_written_as_it_is() {
    for text in ["", "x", "x\n", "x\r\n", "👍e\u{301}"] {
        let at = text.encode_utf16().count();
        for typed in ["(", "{", "[", "\""] {
            let mut page = Page::new(text, at, "loom");
            page.compose(typed, Some(at..at), None);
            assert_eq!(page.text(), format!("{text}{typed}"));
            page.shortcut(6, &["cmd"], false);
            assert_eq!(page.text(), text);
            page.shortcut(6, &["cmd", "shift"], false);
            assert_eq!(page.text(), format!("{text}{typed}"));
        }
    }
    let mut page = Page::new("x", 1, "loom");
    page.insert("(");
    assert_eq!(page.text(), "x()");
}

#[test]
fn backspace_keeps_a_closing_character_that_carries_a_mark() {
    for end in ["", "\n", "\r\n"] {
        for (mark, rest) in [("\u{301}", ")\u{301}"), ("\u{1F3FD}", ")\u{1F3FD}"), ("\u{200D}", ")\u{200D}"), ("", "")] {
            let text = format!("(){mark}{end}");
            let mut page = Page::new(&text, 1, "loom");
            page.press("delete", &[]);
            assert_eq!(page.text(), format!("{rest}{end}"), "{text:?}");
            page.shortcut(6, &["cmd"], false);
            assert_eq!(page.text(), text);
            page.shortcut(6, &["cmd", "shift"], false);
            assert_eq!(page.text(), format!("{rest}{end}"));
        }
    }
}
