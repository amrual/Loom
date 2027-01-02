use super::{MORE, Reader, SPOKEN};
use crate::page::{
    Output,
    interaction::{SYSTEM, dispatch},
    stage::packet,
    step, with_page_snapshot,
};
use loom_runtime::{
    controls::{
        input_keys::{System, digit},
        keyboard::{COMMAND, SHIFT},
    },
    model::Value,
    session::Input::{self, Bool, Double, Int, List, Null, Record, Text},
};

pub(super) fn edit(page: &Reader, event: &[Input<'_>]) -> u8 {
    let at = [Int(0), Int(0), Int(0), Bool(true)];
    let data = packet(b"LPI1", &[List(&page.surface()), List(&[]), List(&at), List(&[List(event)])]);
    let reply = dispatch(page.id, Some(&data));
    assert_eq!(reply.state, crate::DONE, "{event:?}");
    let flags = crate::find::<Vec<u8>>(reply.id).unwrap()[4];
    assert!(crate::free(reply.id));
    flags
}

pub(super) fn focus(page: &mut Reader, id: &str) {
    assert_ne!(edit(page, &[Int(16), Text(id), Int(0)]) & 1, 0);
    assert!(!page.focused().is_empty(), "{id} has no focused part");
}

pub(super) fn key(page: &Reader, code: u16, letter: &str, flags: u32) -> u8 {
    edit(page, &[Int(11), Int(code.into()), Text(letter), Int(flags.into())])
}

fn amount_entry() -> String {
    include_str!("../../../../Tests/Fixtures/key-entry-amount.loom")
        .replace("__text__", "12.5")
        .replace("__selection__", "[4, 4]")
        .replace("__locked__", "false")
}

#[test]
fn amount_entry_delivers_insertions_and_editing_commands_in_order() {
    let mut page = Reader::open(&amount_entry());
    focus(&mut page, "entry");
    for (code, letter) in [(18, "1"), (47, "."), (43, ",")] {
        if key(&page, code, letter, 0) & 1 == 0 {
            edit(&page, &[Int(12), Text(letter)]);
        }
    }
    for (code, letter, flags) in [
        (51, "\u{7F}", 0),
        (117, "\u{F728}", 0),
        (123, "\u{F702}", 0),
        (124, "\u{F703}", 0),
        (123, "\u{F702}", SHIFT),
        (115, "\u{F729}", 0),
        (119, "\u{F72B}", 0),
        (119, "\u{F72B}", SHIFT),
        (126, "\u{F700}", 0),
        (125, "\u{F701}", 0),
        (123, "\u{F702}", COMMAND),
        (124, "\u{F703}", COMMAND),
    ] {
        key(&page, code, letter, flags);
    }
    let edits = with_page_snapshot(page.id, |s| {
        let values = s.session.values();
        let Value::List(range) = s.session.state()[3] else { panic!() };
        values
            .list(range)
            .unwrap()
            .iter()
            .filter_map(|&edit| {
                let Value::Record(record) = edit else { panic!() };
                let (names, fields) = values.record(record).unwrap();
                let get = |key| fields[names.iter().position(|&name| values.string(name).unwrap() == key).unwrap()];
                match values.text(get("kind")).unwrap().as_str() {
                    "focus" => None,
                    "insert" => Some(format!("insert:{}", values.text(get("text")).unwrap())),
                    "command" => Some(
                        values.text(get("name")).unwrap() + if get("shift") == Value::Bool(true) { "+shift" } else { "" },
                    ),
                    other => panic!("unexpected edit {other}"),
                }
            })
            .collect::<Vec<_>>()
    })
    .unwrap();
    assert_eq!(
        edits,
        [
            "insert:1",
            "insert:.",
            "insert:,",
            "deleteBackward",
            "deleteForward",
            "left",
            "right",
            "left+shift",
            "home",
            "end",
            "end+shift",
            "home",
            "end",
            "home",
            "end",
        ]
    );
}

fn picker(hours: i64, minutes: i64, seconds: Option<i64>) -> Reader {
    let seconds = seconds.map_or("nil".to_owned(), |s| s.to_string());
    let time = format!(r#"["hours": {hours}, "minutes": {minutes}, "seconds": {seconds}]"#);
    let source = include_str!("../../../../Tests/Fixtures/time-picker-editing.loom")
        .replace("__time__", &time)
        .replace("__accessibility__", "")
        .replace("__keep__", "time = newValue; ");
    let mut page = Reader::with(&source, [300., 100.], SPOKEN);
    focus(&mut page, "t");
    page
}

impl Reader {
    fn time_key(&self, code: u16) {
        let handled = key(self, code, "", 0);
        if SYSTEM != System::Mac
            && let Some(n) = digit(code)
        {
            edit(self, &[Int(12), Text(&n.to_string())]);
        } else if code != 51 {
            assert_ne!(handled & 1, 0, "code {code}");
        }
    }

    fn part(&self, index: u32) {
        assert_eq!(
            self.rows().iter().find(|row| row.focused).map(|row| row.part),
            Some(index + 1)
        );
    }

    fn seen_time(&self, h: i64, m: i64, s: Option<i64>) {
        with_page_snapshot(self.id, |page| {
            let values = page.session.values();
            let Value::Record(record) = page.session.state()[2] else {
                panic!("no time change")
            };
            let (names, fields) = values.record(record).unwrap();
            assert_eq!(fields.len(), 3);
            for (name, expected) in [
                ("hours", Value::Int(h)),
                ("minutes", Value::Int(m)),
                ("seconds", s.map_or(Value::Null, Value::Int)),
            ] {
                let at = names.iter().position(|&key| values.string(key).unwrap() == name).unwrap();
                assert_eq!(fields[at], expected, "{name}");
            }
        })
        .unwrap();
    }

    fn replace_time(&mut self, hours: i64, minutes: i64) {
        let time = [("hours", Int(hours)), ("minutes", Int(minutes)), ("seconds", Null)];
        let event = [Int(0), Int(0), Record(&time)];
        self.now += 1.;
        let data = packet(b"LPS1LPI1", &[Text("send"), Double(self.now), List(&event), Bool(false)]);
        let answer = step(self.id, Some(&data), Output::Advance);
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
        self.draw();
    }
}

#[test]
fn tab_and_arrows_cycle_through_hours_minutes_and_seconds() {
    let mut page = picker(1, 2, Some(3));
    for (code, part) in [(48, 1), (124, 2), (48, 0), (123, 2), (123, 1)] {
        page.time_key(code);
        page.part(part);
    }
    page.time_key(21);
    page.draw();
    page.seen_time(1, 4, Some(3));
    for part in [0, 2, 1] {
        key(&page, 48, "\t", SHIFT);
        page.part(part);
    }
}

#[test]
fn shift_tab_moves_to_the_previous_time_field_without_a_letter() {
    let page = picker(9, 5, Some(7));
    page.time_key(123);
    for part in [1, 0, 2] {
        key(&page, 48, "", SHIFT);
        page.part(part);
    }
}

#[test]
fn arrows_wrap_between_hours_and_minutes_without_seconds() {
    let page = picker(9, 5, None);
    page.time_key(123);
    page.part(1);
    page.time_key(124);
    page.part(0);
}

#[test]
fn a_time_digit_appends_only_to_the_users_own_entry() {
    let mut page = picker(9, 5, None);
    page.time_key(19);
    page.draw();
    page.replace_time(7, 30);
    page.time_key(18);
    page.draw();
    page.seen_time(1, 30, None);
    page.part(0);
    page.replace_time(1, 45);
    page.time_key(22);
    page.draw();
    page.seen_time(16, 45, None);
    page.part(1);
}

#[test]
fn removing_seconds_starts_fresh_in_minutes() {
    let mut page = picker(9, 5, Some(0));
    page.time_key(123);
    page.time_key(19);
    page.draw();
    page.replace_time(9, 5);
    page.time_key(20);
    page.draw();
    page.seen_time(9, 3, None);
    page.part(1);
}

#[test]
fn only_typed_digits_start_a_pair() {
    let mut page = picker(9, 5, None);
    page.time_key(51);
    page.time_key(18);
    page.draw();
    assert!(page.values().contains(&"01:05".to_owned()));
    let hours = page.rows().into_iter().find(|row| row.part == 1).unwrap();
    assert!(page.perform(&hours, MORE, None));
    page.draw();
    page.time_key(20);
    page.draw();
    page.seen_time(3, 5, None);
    page.part(0);
}

#[test]
fn keypad_digits_append_and_advance_past_seconds() {
    let mut page = picker(1, 2, Some(3));
    page.time_key(48);
    page.time_key(48);
    page.part(2);
    page.time_key(87);
    page.time_key(92);
    page.draw();
    page.seen_time(1, 2, Some(59));
    page.part(0);
    page.time_key(82);
    page.time_key(91);
    page.draw();
    page.seen_time(8, 2, Some(59));
    page.part(1);
}
