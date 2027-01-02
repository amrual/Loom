use super::{drawn_press_tests::{place, pointer}, interaction::tests::{install_field_host, type_field}, stage::Stage};
use loom_runtime::{
    controls::{
        Point,
        caret_places::{CaretPlaces, Letter},
        drops::DropKinds,
        keyboard::{COMMAND, SHIFT},
        typing::{Found, InputTarget, Press, Row, Rows, Typed},
    },
    model::Frame,
};
use std::{collections::BTreeSet, ops::Range};

const CONTROL_KEY: u32 = 18;
const SINGLE: &str = "";
const LINES: &str = ".lineLimit(4)";
const NOTE: &str = "one two three";

fn open(body: &str, note: &str) -> Stage {
    install_field_host();
    let mut stage = Stage::ready_raw(&format!("state note = \"{note}\"\nstate other = \"abc def\"\nVStack {{ {body} }}"));
    stage.size = [300., 400.];
    stage.draw(0., &[]);
    stage
}

fn focus(stage: &Stage, name: &str) {
    type_field(stage.id, Typed::Find(InputTarget::Name(name), Found::Caret));
}

fn select(stage: &mut Stage, range: Range<usize>) {
    type_field(stage.id, Typed::Select([range.start, range.end]));
    stage.draw(0., &[]);
}

fn note_field(options: &str, text: &str, selected: Range<usize>) -> Stage {
    let mut stage = open(&format!("TextField(\"Note\", text: $note){options}.id(\"note\").fillWidth()"), text);
    focus(&stage, "note");
    select(&mut stage, selected);
    stage
}

fn two_fields(other: &str, selected: Range<usize>) -> Stage {
    let mut stage = open(&format!("TextField(\"Note\", text: $note).id(\"note\").fillWidth()\nTextField(\"Other\", text: $other){other}.id(\"other\").fillWidth()"), NOTE);
    focus(&stage, "note");
    select(&mut stage, selected);
    stage
}

fn middle(stage: &Stage, name: &str) -> f64 {
    let frame = place(stage, name);
    frame.y + frame.height / 2.
}

fn at(stage: &Stage, name: &str, offset: usize) -> [f64; 2] {
    [offset as f64 * 10., middle(stage, name)]
}

fn hold(stage: &Stage, offset: usize) -> bool {
    let y = middle(stage, "note");
    stage.page(|live| {
        let edit = live.page.field_edit().unwrap();
        let (selected, length) = (edit.selection(), edit.length());
        let letters = [Letter { start: selected.start, end: selected.end, leading: selected.start as f64 * 10., trailing: selected.end as f64 * 10., rtl: false }];
        let row = Row { units: 0..length, height: 400., places: CaretPlaces::new(&letters, false, false), ..Row::default() };
        let rows = Rows { rows: vec![row], area: Frame { x: 0., y: 0., width: 300., height: 400. } };
        let press = Press { point: Point { x: offset as f64 * 10., y }, clicks: 1, extends: false };
        live.page.typing().unwrap().hold_selection(press, offset, &rows)
    })
}

fn moved(stage: &Stage, to: [f64; 2], modifiers: u32) {
    pointer(stage, 6, to, &[loom_runtime::session::Input::Double(3.)], modifiers);
}

fn up(stage: &mut Stage, to: [f64; 2], modifiers: u32) {
    use loom_runtime::session::Input::{Bool, Null};
    pointer(stage, 1, to, &[Null, Bool(false)], modifiers);
    stage.draw(0., &[]);
}

fn down(stage: &mut Stage, [x, y]: [f64; 2], clicks: i64, extends: bool) {
    use loom_runtime::session::Input::{Bool, Double, Int, Null};
    stage.events([x, y], &[&[Int(16), Null, Double(x), Double(y), Int(clicks), Bool(extends)]]);
    stage.draw(0., &[]);
}

fn lift(stage: &Stage, start: usize, to: [f64; 2], modifiers: u32) {
    assert!(hold(stage, start));
    moved(stage, to, modifiers);
}

fn drag(stage: &mut Stage, start: usize, to: [f64; 2], modifiers: u32) {
    lift(stage, start, to, modifiers);
    stage.draw(0., &[]);
    up(stage, to, modifiers);
}

fn cross(stage: &mut Stage, to: [f64; 2], offset: usize) {
    lift(stage, 5, to, 0);
    stage.draw(0., &[]);
    stage.page(|live| {
        let surface = live.surface;
        let point = Point { x: to[0], y: to[1] };
        let rules = super::interaction::field_rules(None);
        live.page.drop_field(point, 0, &rules, super::interaction::SYSTEM, surface, &mut live.metrics, |_, _| Some(offset)).unwrap();
    });
    type_field(stage.id, Typed::Drop { point: Point { x: to[0], y: to[1] }, offset: None, flags: 0 });
    stage.draw(0., &[]);
}

fn key(stage: &mut Stage, code: u16, letter: Option<&str>, flags: u32) -> u8 {
    let reply = type_field(stage.id, Typed::Key { code, letter, flags });
    stage.draw(0., &[]);
    reply
}

fn undo(stage: &mut Stage) {
    key(stage, 6, Some("z"), COMMAND);
}

fn edit<T>(stage: &Stage, read: impl FnOnce(&loom_runtime::controls::field::TextEdit) -> T) -> T {
    stage.page(|live| read(live.page.field_edit().unwrap()))
}

fn typed(stage: &Stage) -> (String, Range<usize>) {
    edit(stage, |edit| (edit.text().to_owned(), edit.selection()))
}

fn selected(stage: &Stage) -> String {
    edit(stage, |edit| edit.selected().to_owned())
}

fn steps(stage: &Stage) -> usize {
    edit(stage, |edit| edit.undo_depth())
}

fn shown(stage: &Stage, name: &str) -> String {
    let at = stage.instance(name);
    stage.page(|live| {
        let view = live.page.snapshot().unwrap();
        view.layout.content(view.session, at).unwrap().0.to_string()
    })
}

fn is_typing_in(stage: &Stage, name: &str) -> bool {
    let wanted = stage.identity(name);
    stage.page(|live| live.page.focused_identity().is_some_and(|field| field.0 == wanted))
}

fn dropped_text(stage: &mut Stage, text: &str, [x, y]: [f64; 2]) -> bool {
    use loom_runtime::session::Input::{Double, Int, Text};
    let taken = stage.events([x, y], &[&[Int(13), Text(text), Double(x), Double(y)]]).0 & 1 != 0;
    stage.draw(0., &[]);
    taken
}

#[test]
fn the_apps_own_drag_drops_on_its_view_and_scrolls_a_list_while_it_rests() {
    use loom_runtime::session::Input::{Double, Int, List, Text};
    let mut stage = open(r#"ScrollView { VStack(spacing: 0) { for i in range(20) key i { Rect().frame(height: 40).dropKinds("app").onDrop { note = text } } } }
        .frame(height: 100).id("list")"#, NOTE);
    let list = place(&stage, "list");
    let (x, y) = (list.x + 20., list.y + 95.);
    let carried = |phase| [Text("drop"), Text(phase), Double(x), Double(y), Int(i64::from(DropKinds::APP.bits())), List(&[]), Text("token"), Text("")];
    stage.ask(&carried("over"));
    for time in [0.4, 0.5, 0.6] {
        stage.draw(time, &[]);
    }
    assert!(stage.offset("list") > 0.);
    stage.ask(&carried("land"));
    assert_eq!(stage.value("note"), "token");
}

#[test]
fn selected_text_moves_within_its_field_as_one_undo_step() {
    for options in [SINGLE, LINES] {
        let mut stage = note_field(options, NOTE, 0..4);
        let end = at(&stage, "note", 8);
        lift(&stage, 1, end, 0);
        stage.draw(0., &[]);
        assert_eq!(typed(&stage), (NOTE.to_owned(), 0..4), "{options}");
        up(&mut stage, end, 0);
        assert_eq!(shown(&stage, "note"), "two one three", "{options}");
        assert_eq!((selected(&stage).as_str(), steps(&stage)), ("one ", 1), "{options}");
        undo(&mut stage);
        assert_eq!((shown(&stage, "note").as_str(), typed(&stage).1), (NOTE, 0..4), "{options}");
    }
}

#[test]
fn control_copies_the_text() {
    let mut stage = note_field(SINGLE, NOTE, 0..4);
    let end = at(&stage, "note", 8);
    lift(&stage, 1, end, CONTROL_KEY);
    moved(&stage, end, 0);
    up(&mut stage, end, CONTROL_KEY);
    assert_eq!((shown(&stage, "note").as_str(), typed(&stage).1), ("one two one three", 8..12));
}

#[test]
fn a_click_inside_the_selection_still_sets_the_caret() {
    let mut stage = note_field(SINGLE, NOTE, 0..7);
    let [x, y] = at(&stage, "note", 5);
    lift(&stage, 5, [x + 2., y], 0);
    assert_eq!(typed(&stage).1, 0..7);
    up(&mut stage, [x + 2., y], 0);
    assert_eq!(typed(&stage), (NOTE.to_owned(), 5..5));
    select(&mut stage, 0..7);
    down(&mut stage, [x, y], 2, false);
    assert_eq!(selected(&stage), "two");
    up(&mut stage, [x, y], 0);
    select(&mut stage, 0..3);
    down(&mut stage, [x, y], 1, true);
    assert_eq!(typed(&stage).1, 0..5);
}

#[test]
fn a_drag_outside_the_selection_still_selects() {
    let mut stage = note_field(SINGLE, NOTE, 0..4);
    let (start, end) = (at(&stage, "note", 5), at(&stage, "note", 9));
    down(&mut stage, start, 1, false);
    moved(&stage, end, 0);
    stage.draw(0., &[]);
    up(&mut stage, end, 0);
    assert_eq!(typed(&stage), (NOTE.to_owned(), 5..9));
}

#[test]
fn a_drop_on_the_text_itself_or_outside_of_a_field_changes_nothing() {
    let mut stage = note_field(SINGLE, NOTE, 0..7);
    for end in [at(&stage, "note", 5), [150., 390.]] {
        lift(&stage, 1, end, 0);
        up(&mut stage, end, 0);
        assert_eq!((typed(&stage), steps(&stage)), ((NOTE.to_owned(), 0..7), 0), "{end:?}");
    }
}

#[test]
fn a_drop_at_the_edge_of_the_text_itself_leaves_no_undo_step() {
    for edge in [4, 8] {
        let mut stage = note_field(SINGLE, NOTE, 4..8);
        type_field(stage.id, Typed::Text("x"));
        stage.draw(0., &[]);
        undo(&mut stage);
        assert_eq!((shown(&stage, "note").as_str(), typed(&stage).1), (NOTE, 4..8), "{edge}");
        let end = at(&stage, "note", edge);
        lift(&stage, 6, end, 0);
        up(&mut stage, end, 0);
        assert_eq!((shown(&stage, "note").as_str(), typed(&stage).1, steps(&stage)), (NOTE, 4..8, 0), "{edge}");
        key(&mut stage, 6, Some("z"), COMMAND | SHIFT);
        assert_eq!(shown(&stage, "note"), "one xthree", "{edge}");
    }
}

#[test]
fn escape_and_a_change_by_the_program_cancel_the_drag() {
    let mut stage = note_field(SINGLE, NOTE, 0..4);
    let (start, end) = (at(&stage, "note", 1), at(&stage, "note", 8));
    lift(&stage, 1, end, 0);
    assert_ne!(key(&mut stage, 53, None, 0) & 1, 0);
    moved(&stage, start, 0);
    up(&mut stage, end, 0);
    assert_eq!(typed(&stage), (NOTE.to_owned(), 0..4));
    assert!(is_typing_in(&stage, "note"));
    lift(&stage, 1, end, 0);
    stage.set("note", loom_runtime::session::Input::Text("four five six"));
    stage.draw(0., &[]);
    up(&mut stage, end, 0);
    assert_eq!(shown(&stage, "note"), "four five six");
}

#[test]
fn another_field_gets_a_copy_and_the_focus_and_a_limit_cuts_its_end() {
    for (other, landed, is_undone) in [(".lineLimit(3)", "abc two def", true), (".limit(9)", "abc two d", false)] {
        let mut stage = two_fields(other, 4..8);
        let end = at(&stage, "other", 4);
        cross(&mut stage, end, 4);
        assert_eq!(shown(&stage, "note"), NOTE, "{other}");
        assert_eq!(shown(&stage, "other"), landed, "{other}");
        assert!(is_typing_in(&stage, "other"), "{other}");
        assert_eq!(selected(&stage), "two ", "{other}");
        if is_undone {
            undo(&mut stage);
            assert_eq!(shown(&stage, "other"), "abc def");
        }
    }
}

#[test]
fn secure_and_disabled_fields_neither_give_nor_take() {
    for options in [".secure()", ".disabled(true)", ".allow(\"[a-c]\")"] {
        let mut stage = two_fields(options, 4..8);
        let end = [at(&stage, "note", 5)[0], middle(&stage, "other")];
        cross(&mut stage, end, 5);
        assert_eq!(stage.value("other"), "abc def", "{options}");
        assert!(is_typing_in(&stage, "note"), "{options}");
        assert_eq!(typed(&stage).1, 4..8, "{options}");
    }
    let mut stage = note_field(".secure()", NOTE, 0..4);
    let (start, end) = (at(&stage, "note", 1), at(&stage, "note", 8));
    assert!(!hold(&stage, 1));
    down(&mut stage, start, 1, false);
    moved(&stage, end, 0);
    stage.draw(0., &[]);
    up(&mut stage, end, 0);
    assert_eq!((stage.value("note").as_str(), typed(&stage).1), (NOTE, 1..8));
}

#[test]
fn the_caret_of_a_drop_stays_between_letters_in_both_directions() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let text = format!("ab {family} שלום עולם end");
    let mut whole = BTreeSet::from([0]);
    loom_strings::characters(&text).fold(0, |at, character| {
        let next = at + character.encode_utf16().count();
        whole.insert(next);
        next
    });
    for options in [SINGLE, LINES] {
        let mut stage = note_field(options, &text, 0..2);
        let field = place(&stage, "note");
        let y = middle(&stage, "note");
        let kept = typed(&stage).0;
        let mut seen = BTreeSet::new();
        let mut x = field.x + 1.;
        while x < field.x + field.width {
            drag(&mut stage, 1, [x, y], 0);
            let now = typed(&stage).0;
            if now != kept {
                seen.insert(now[..now.find("ab").unwrap()].encode_utf16().count() + 2);
                undo(&mut stage);
            }
            select(&mut stage, 0..2);
            x += 2.;
        }
        assert!(seen.is_subset(&whole), "{:?}", seen.difference(&whole).collect::<Vec<_>>());
        assert!(seen.len() > 12, "{seen:?}");
        drag(&mut stage, 1, [field.x + field.width - 1., y], 0);
        assert_eq!(typed(&stage).0, format!(" {family} שלום עולם endab"), "{options}");
    }
}

#[test]
fn external_text_drops_into_fields_as_one_undo_step() {
    for (body, dropped, expected, chosen) in [
        (r#"TextField("Note", text: $note).id("note").fillWidth()"#, "big ", "one big two three", "big "),
        (r#"TextField("Note", text: $note).lineLimit(4).id("note").fillWidth()"#, "a\nb ", "one a\nb two three", "a\nb "),
        (r#"SearchField("Find", text: $note).id("note").fillWidth()"#, "a\nb ", "one a b two three", "a b "),
    ] {
        let mut stage = open(body, NOTE);
        let spot = at(&stage, "note", 4);
        assert!(!dropped_text(&mut stage, "", spot), "{body}");
        assert!(dropped_text(&mut stage, dropped, spot), "{body}");
        assert_eq!(shown(&stage, "note"), expected, "{body}");
        assert_eq!((selected(&stage).as_str(), steps(&stage)), (chosen, 1), "{body}");
        undo(&mut stage);
        assert_eq!(shown(&stage, "note"), NOTE, "{body}");
    }
    let mut people = open(r#"TokenField("To", text: $note, tokens: []).id("note").fillWidth()"#, NOTE);
    let spot = at(&people, "note", 4);
    assert!(dropped_text(&mut people, "big ", spot));
    assert_eq!(shown(&people, "note"), "one big two three");
    assert_eq!(typed(&people).1, 4..8);
    undo(&mut people);
    assert_eq!(shown(&people, "note"), NOTE);
    for options in [".secure()", ".disabled(true)", ".allow(\"[a-c]\")"] {
        let mut stage = open(&format!("TextField(\"Other\", text: $other){options}.id(\"other\").fillWidth()"), NOTE);
        let spot = [40., middle(&stage, "other")];
        assert!(!dropped_text(&mut stage, "xyz", spot), "{options}");
        assert_eq!(stage.value("other"), "abc def", "{options}");
    }
}
