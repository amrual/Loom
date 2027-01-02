use super::{lists::known, *};

const SHIFT: i64 = 1 << 17;
const OPTION: i64 = 1 << 19;
const COMMAND: i64 = 1 << 20;

#[derive(Clone, Copy)]
enum Act {
    Click(f64, f64),
    Twice(f64, f64),
    ShiftClick(f64, f64),
    Drag([f64; 2], [f64; 2]),
    Type(&'static str),
    Paste(&'static str),
    Key(&'static str, i64),
    Wheel(f64, f64),
    Set(&'static str, &'static str),
    Call(&'static str),
    Cross(f64, f64),
    Rest,
}

use Act::*;

const fn key(name: &'static str) -> Act {
    Key(name, 0)
}

struct Field {
    place: Vec<u8>,
    is_secret: bool,
    frame: Option<[f64; 4]>,
}

fn host() -> [Vec<u8>; 4] {
    [num(0.), num(0.), int(0), flag(true)]
}

impl Page {
    fn field(&mut self) -> Option<Field> {
        const TIME: usize = 12;
        const ENTRY: usize = 44;
        const CODE: usize = 48;
        let answer = self.observe(&[text("editing")]);
        let mut answer = Reader(&answer);
        if answer.0.is_empty() {
            return None;
        }
        let (lease, size, field) = (answer.whole(), answer.count(), answer.whole());
        let place = list(&[int(self.id as i64), int(field), int(lease)]);
        let is_secret = [TIME, ENTRY, CODE].contains(&size);
        let frame = (is_secret && size > TIME).then(|| [0; 4].map(|_| answer.number()));
        Some(Field { place, is_secret, frame })
    }

    fn edit(&mut self, event: &[Vec<u8>]) -> u8 {
        let Some(field) = self.field() else { return 0 };
        let before = self.heard.len();
        let reply = self.reply(&[&host()[..], &[field.place]].concat(), &[list(event)]);
        let mut reply = Reader(&reply[4..]);
        let told = reply.byte();
        if told & 64 != 0 {
            self.heard.push("beep".into());
        }
        if told & 2 != 0 {
            let copied = format!("copied {}", reply.text());
            self.heard.insert(before, copied);
        }
        told
    }

    fn press_field(&mut self, [x, y]: [f64; 2], clicks: i64, is_shifted: bool) {
        let place = [num(x), num(y), int(if is_shifted { SHIFT | 1 } else { 0 }), flag(true)];
        self.input(&place, &[list(&[int(0), num(x), num(y), int(clicks)])]);
        self.input(&host(), &[list(&[int(16), vec![0], num(x), num(y), int(clicks), flag(is_shifted)])]);
    }

    fn lift(&mut self, [x, y]: [f64; 2], clicks: i64, is_shifted: bool) {
        let place = [num(x), num(y), int(if is_shifted { SHIFT | 1 } else { 0 }), flag(true)];
        self.input(&place, &[list(&[int(1), num(x), num(y), vec![0], flag(false), int(clicks)])]);
    }

    fn press_key(&mut self, name: &str, flags: i64) {
        let letter = if name.len() == 1 { text(name) } else { vec![0] };
        let takes_tab = self.field().is_some_and(|field| field.frame.is_some());
        if (name != "tab" || takes_tab) && self.edit(&[int(11), text(name), letter, int(flags)]) & 1 != 0 {
            return;
        }
        if name == "escape" && self.field().is_none() {
            self.input(&[num(0.), num(0.), int(0)], &[list(&[int(26), vec![0]])]);
        }
        if name == "tab" {
            self.input(&host(), &[list(&[int(5), flag(flags & SHIFT == 0)]), list(&[int(19)])]);
            self.input(&host(), &[list(&[int(15)])]);
        }
    }

    fn perform(&mut self, act: Act) {
        match act {
            Click(x, y) | Twice(x, y) | ShiftClick(x, y) => {
                let (clicks, is_shifted) = (1 + i64::from(matches!(act, Twice(..))), matches!(act, ShiftClick(..)));
                self.press_field([x, y], clicks, is_shifted);
                self.lift([x, y], clicks, is_shifted);
            }
            Drag(from, [x, y]) => {
                self.press_field(from, 1, false);
                self.input(&[num(x), num(y), int(SHIFT | 1), flag(true)], &[list(&[int(6), num(x), num(y), num(3.)])]);
                self.edit(&[int(21), num(x), num(y), flag(true)]);
                self.lift([x, y], 1, true);
            }
            Type(letters) => _ = self.edit(&[int(12), text(letters)]),
            Paste(letters) => _ = self.edit(&[int(13), text(letters)]),
            Key(name, flags) => self.press_key(name, flags),
            Wheel(y, dy) => self.act(lists::Act::Wheel { at: [150., y], by: [0., dy], precise: true }),
            Set(name, value) => self.set(name, text(value)),
            Call(name) => self.send(&[int(1), text(name), list(&[])]),
            Cross(x, y) => {
                self.perform(Click(x, y));
                self.press_key("escape", 0);
            }
            Rest => (),
        }
    }

    fn told(&mut self, name: &str, has_frame: bool) -> String {
        let calls = std::mem::take(&mut self.heard);
        let heard = calls.iter().map(|call| match call.split_once(' ') {
            None => format!(" {call}"),
            Some(("copied", _)) => format!(" {call}"),
            Some((name, values)) => format!(" {name}[{}]", values.replace("=null", "=")),
        });
        let heard = heard.collect::<String>();
        let note = if self.slots.iter().any(|slot| slot == "note") { self.value("note") } else { text("") };
        let (note, field) = (Reader(&note).value(), self.field());
        let is_secret = field.as_ref().is_some_and(|field| field.is_secret);
        let frame = field.as_ref().and_then(|field| field.frame).unwrap_or_default().map(|side| format!("{side:?}"));
        let [x, y, width, height] = frame;
        let frame = if has_frame {
            format!(" CGRect(origin: Foundation.CGPoint(x: {x}, y: {y}), size: Foundation.CGSize(width: {width}, height: {height}))")
        } else {
            String::new()
        };
        format!("{name}: {note} {} {is_secret}{frame}{heard}", field.is_some())
    }
}

fn compare(name: &str, source: &str, size: [f64; 2], acts: &'static [(&str, Act)], ends: &[usize], is_code: bool) {
    let _guard = exclusive();
    let known = known(name);
    assert_eq!(known.len(), ends.len());
    for (&end, known) in ends.iter().zip(&known) {
        let mut page = Page::start(source, size, &[]);
        (page.flags, page.next) = (SHARP, 0.);
        let log = std::rc::Rc::new(RefCell::new(Vec::new()));
        let steps = (0..end).map(|step| {
            let log = log.clone();
            Box::new(move |page: &mut Page| {
                if is_code && step > 0 {
                    log.borrow_mut().push(page.told(acts[step - 1].0, true));
                }
                let (name, act) = acts[step];
                let is_late = matches!(act, Set(..));
                if !is_late {
                    page.perform(act);
                }
                if is_code {
                    page.next += 0.05;
                } else {
                    log.borrow_mut().push(page.told(name, false));
                }
                if is_late {
                    page.perform(act);
                }
            }) as Step
        });
        let (mut page, _, picture) = film(page, steps.collect());
        if is_code {
            log.borrow_mut().push(page.told(acts[end - 1].0, true));
        }
        const EMPTY_SUBMIT: &str = " submit[]";
        let events = known.events.iter().map(|event| event.strip_suffix(EMPTY_SUBMIT).unwrap_or(event));
        assert_eq!(*log.borrow(), events.collect::<Vec<_>>(), "until {}", acts[end - 1].0);
        // A digit typed over one that is still coming in leaves from where it is shown since #8232.
        // The Swift recording has the old jump in this one still, so it is compared with a later one.
        let is_newer = name == "testACodeFieldTakesDigitsKeysAndPastesAsInSwift" && acts[end - 1].0 == "after";
        let recorded: &[u8] = if is_newer { include_bytes!("code_field_after.png") } else { &known.picture };
        stills::alike(acts[end - 1].0, &picture, recorded, is_code.into());
    }
}

#[test]
fn a_time_picker_takes_clicks_digits_tab_and_escape() {
    let source = r#"
        state time = ["hours": 9, "minutes": 5, "seconds": 7]
        state note = ""
        VStack(spacing: 0, alignment: .leading) {
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            TimePicker(time: time).frame(width: 120, height: 30).onChange { emit("time", newValue); time = newValue }.id("time")
            TimePicker(time: ["hours": 1, "minutes": 2]).frame(width: 120, height: 30).onChange { emit("kept", newValue) }.id("kept")
            TimePicker(time: time).disabled(true).frame(width: 120, height: 30).id("off")
        }
    "#;
    const ACTS: [(&str, Act); 29] = [
        ("beside the digits", Click(4., 45.)), ("nothing is chosen", Type("1")), ("minutes", Click(60., 45.)), ("3", Type("3")), ("38", Type("8")), ("letter", Type("x")),
        ("seconds", Type("4")), ("still", Click(4., 45.)), ("left", key("left")), ("right", key("right")), ("up", key("up")), ("tab out", key("tab")), ("kept", Type("2")),
        ("kept again", Type("3")), ("tab", key("tab")), ("tab back", Key("tab", SHIFT)), ("into the time", Key("tab", SHIFT)), ("hours", Type("2")), ("23", Type("9")),
        ("field", Click(4., 15.)), ("field text", Type("ab")), ("beside again", Click(4., 45.)), ("still the field", Type("c")), ("hours again", Click(29., 45.)),
        ("off", Click(29., 105.)), ("after off", Type("7")), ("chosen", Click(91., 45.)), ("escape", key("escape")), ("gone", Type("5")),
    ];
    compare("testATimePickerTakesClicksDigitsTabAndEscapeAsInSwift", source, [200., 120.], &ACTS, &[1, 3, 5, 9, 12, 14, 17, 19, 21, 23, 25, 29], false);
}

#[test]
fn a_time_picker_that_puts_another_one_above_itself_keeps_its_digits() {
    let source = r#"
        state time = ["hours": 1, "minutes": 5]
        VStack(spacing: 0, alignment: .leading) {
            if time.hours > 1 { TimePicker(time: ["hours": 1, "minutes": 2]).frame(width: 120, height: 30).onChange { emit("above", newValue) } }
            TimePicker(time: time).frame(width: 120, height: 30).onChange { emit("time", newValue); time = newValue }.id("time")
        }
    "#;
    const ACTS: [(&str, Act); 3] = [("hours", Click(48., 40.)), ("2", Type("2")), ("3", Type("3"))];
    compare("testATimePickerThatPutsAnotherOneAboveItselfKeepsItsDigits", source, [200., 80.], &ACTS, &[3], false);
}

#[test]
fn a_key_entry_tells_its_document_what_was_done() {
    let source = r#"
        state amount = "12.5"
        state note = ""
        VStack(spacing: 0, alignment: .leading) {
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            if amount == "12.57" { TextField("Late", text: $note).frame(width: 120, height: 30) }
            KeyEntry(text: amount, selection: [1, 3]).frame(width: 120, height: 30).id("entry")
                .onChange { emit("edit", newValue); if newValue.kind == "insert" { amount = amount + newValue.text } }.onTap { emit("submit", amount) }
            KeyEntry(text: "9", selection: [0, 1]).disabled(true).frame(width: 120, height: 30).onChange { emit("off", newValue) }.id("off")
            Text(amount)
        }
    "#;
    const ENTRY: Act = Click(20., 79.);
    const ACTS: [(&str, Act); 32] = [
        ("nothing", Type("1")), ("click", ENTRY), ("twice", Twice(20., 79.)), ("shift", ShiftClick(20., 79.)), ("drag", Drag([30., 79.], [55., 79.])),
        ("backspace", key("backspace")), ("to the start", Key("backspace", OPTION)), ("delete", key("delete")), ("left", Key("left", SHIFT)), ("far right", Key("right", OPTION)),
        ("up", key("up")), ("end", Key("end", SHIFT)), ("all", Key("a", COMMAND)), ("copy", Key("c", COMMAND)), ("cut", Key("x", COMMAND)), ("undo", Key("z", COMMAND)),
        ("7", Type("7")), ("8", Type("8")), ("paste", Paste("40 000")), ("enter", key("enter")), ("off", Click(20., 109.)), ("not off", Type("5")),
        ("back", ENTRY), ("tab", key("tab")), ("after tab", Type("ab")), ("shift tab", Key("tab", SHIFT)), ("there", Type("6")), ("note", Click(20., 49.)), ("text", Type("c")),
        ("again", ENTRY), ("escape", key("escape")), ("gone", Type("5")),
    ];
    compare("testAKeyEntryTellsItsDocumentTheSameAsInSwift", source, [200., 180.], &ACTS, &[2, 17, 18, 25, 32], false);
}

#[test]
fn a_code_field_takes_digits_keys_and_pastes() {
    let source = r#"
        state code = "12"
        state note = ""
        state locked = false
        VStack(spacing: 0, alignment: .leading) {
            CodeField(count: 4, code: $code).disabled(locked).frame(width: 220, height: 50).id("code")
                .onChange { emit("edit", newValue); if newValue.code == "9999" { code = "" }; if newValue.code == "7777" { locked = true } }.onTap { emit("submit", code) }
            TextField("Note", text: $note).frame(width: 120, height: 30).id("note")
            CodeField(count: 3).frame(width: 220, height: 50).id("own").onTap { emit("own", "") }
        }
    "#;
    const ACTS: [(&str, Act); 40] = [
        ("beside", Click(14., 35.)), ("nothing", Type("1")), ("second", Click(86., 35.)), ("back", key("backspace")), ("right", key("right")), ("right again", key("right")),
        ("7", Type("7")), ("letter", Type("x")), ("return", key("enter")), ("hole", Type("5")), ("last", Type("6")), ("right to the start", key("right")),
        ("left to the end", key("left")), ("tab", key("tab")), ("shift tab", Key("tab", SHIFT)), ("up", key("up")), ("all", Key("a", COMMAND)), ("delete", key("backspace")),
        ("note", Click(12., 75.)), ("text", Type("ab")), ("shift tab in", Key("tab", SHIFT)), ("short paste", Paste("12")), ("paste", Paste("code 3 4 5 6")), ("cleared", Paste("9999")),
        ("after", Type("8")), ("beside again", Click(14., 35.)), ("still", Type("1")), ("own", Click(158., 115.)), ("own digit", Type("4")), ("own return", key("enter")),
        ("own rest", Type("23")), ("own gone", key("escape")), ("gone", Type("5")), ("locks", Click(38., 35.)), ("locked", Paste("7777")), ("locked digit", Type("1")),
        ("locked key", key("backspace")), ("locked cell", Click(134., 35.)), ("locked tab", key("tab")), ("note again", Type("c")),
    ];
    const UNTIL: [usize; 16] = [3, 4, 8, 9, 11, 13, 16, 19, 23, 25, 29, 30, 32, 35, 38, 40];
    compare("testACodeFieldTakesDigitsKeysAndPastesAsInSwift", source, [240., 150.], &ACTS, &UNTIL, true);
}

#[test]
fn chosen_people_scroll_leave_and_clear_the_text() {
    let people = (1..=40).map(|id| format!(r#"["id": {id}, "title": ""]"#)).collect::<Vec<_>>().join(", ");
    let source = format!(
        r#"
        state people = [{people}]
        state note = ""
        on add() {{ people = people + [["id": 99, "title": "Added"]] }}
        VStack(spacing: 0) {{
            TokenField("Find", text: $note, tokens: people, chrome: false).onRemove {{ people = filter(people, p => p.id != id) }}.onChange {{ emit("typed", newValue) }}
            Spacer()
        }}
        "#
    );
    const ACTS: [(&str, Act); 5] = [("wheel", Wheel(60., -20.)), ("cross", Cross(28., 30.)), ("text", Set("note", "bob")), ("add", Call("add")), ("rest", Rest)];
    compare("testChosenPeopleScrollLeaveAndClearTheTextInRustAsInSwift", &source, [300., 200.], &ACTS, &[1, 2, 5], false);
}
