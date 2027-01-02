use super::{queries::query, stage::Stage};
use loom_runtime::{
    model::Value,
    session::Input::{Double, Int, Text},
};

const SHIFT: i64 = 1 << 17;

pub(super) fn source(count: usize, code: &str, locked: bool) -> String {
    let body = include_str!("../../../../Tests/Fixtures/bound-code.loom")
        .replace("count: 4", &format!("count: {count}"))
        .replace("width: 204", &format!("width: {}", count * 48 + 12));
    format!("state code = \"{code}\"\nstate locked = {locked}\n{body}")
}

fn field(count: usize, code: &str, locked: bool) -> Stage {
    let mut page = Stage::open(&source(count, code, locked));
    page.size = [400., 100.];
    page.on_mac = cfg!(target_os = "macos");
    page.draw(0., &[]);
    page
}

impl Stage {
    fn digit_key(&self, code: i64, letter: &str, flags: i64) {
        let (taken, _) = self.sent(&[Int(11), Int(code), Text(letter), Int(flags)]);
        if taken & 1 == 0 && !letter.is_empty() && letter.bytes().all(|b| b.is_ascii_digit()) {
            self.typed_text(letter);
        }
    }

    fn outlined(&mut self) -> Option<usize> {
        self.draw(self.time + 1., &[]);
        self.code().outlined
    }

    fn digit_state(&self) -> Vec<u8> {
        if self.on_mac {
            let data = query(self.id, &[Text("codeField"), Int(self.identity("code") as i64)]).unwrap();
            let mut reply = super::stage::Reply(&data);
            return (0..reply.count()).map(|_| reply.byte()).collect();
        }
        query(self.id, &[Text("codeCells"), Text("code"), Double(self.time + 1.)]).unwrap()
    }

    fn code_log(&self, slot: &str) -> Vec<String> {
        let index = self.slots.iter().position(|name| name == slot).unwrap();
        self.page(|live| {
            let session = live.page.session();
            let values = session.values();
            let Value::List(range) = session.state()[index] else {
                panic!("missing {slot}")
            };
            values
                .list(range)
                .unwrap()
                .iter()
                .map(|&entry| {
                    let item = if slot == "edits" {
                        values.lookup(entry, "kind").unwrap()
                    } else {
                        entry
                    };
                    values.text(item).unwrap()
                })
                .collect()
        })
    }
}

#[test]
fn a_bound_code_puts_one_decimal_digit_in_each_cell() {
    let page = field(5, "十2345", false);
    assert_eq!(page.digit_state(), [2, 3, 4, 5, 255]);
    page.sent(&[Int(16), Text("code"), Int(0)]);
    page.digit_key(36, "\r", 0);
    assert!(page.code_log("submits").is_empty());
    page.click_cell(4);
    page.digit_key(22, "6", 0);
    assert_eq!(page.value("code"), "23456");
    assert_eq!(page.code_log("submits"), ["23456"]);
}

#[test]
fn typing_moves_the_outline_and_submits_only_on_the_last_digit() {
    let mut page = field(4, "", false);
    assert_eq!(page.sent(&[Int(16), Text("code"), Int(0)]).0 & 1, 1);
    page.digit_key(18, "1", 0);
    assert_eq!(page.outlined(), Some(1));
    page.digit_key(19, "2", 0);
    page.digit_key(20, "3", 0);
    assert!(page.code_log("submits").is_empty());
    page.digit_key(21, "4", 0);
    assert_eq!(page.outlined(), Some(3));
    assert_eq!(page.value("code"), "1234");
    assert_eq!(page.code_log("edits"), ["type"; 4]);
    assert_eq!(page.code_log("submits"), ["1234"]);
    page.click_cell(1);
    page.digit_key(26, "7", 0);
    assert_eq!(page.outlined(), Some(2));
    assert_eq!(page.value("code"), "1734");
    assert_eq!(page.code_log("submits"), ["1234"]);
}

#[test]
fn the_last_cell_moves_to_the_first_empty_cell() {
    let mut page = field(4, "", false);
    page.click_cell(3);
    page.digit_key(25, "9", 0);
    assert_eq!(page.outlined(), Some(0));
    assert!(page.code_log("submits").is_empty());
}

#[test]
fn delete_clears_and_moves_left() {
    let mut page = field(4, "123", false);
    page.click_cell(2);
    page.digit_key(51, "", 0);
    assert_eq!(page.outlined(), Some(1));
    assert_eq!(page.value("code"), "12");
    assert_eq!(page.code_log("edits"), ["delete"]);
    page.click_cell(0);
    page.digit_key(51, "", 0);
    page.digit_key(51, "", 0);
    assert_eq!(page.outlined(), Some(0));
    assert_eq!(page.value("code"), "2");
}

#[test]
fn tab_and_arrows_wrap_and_tab_from_the_last_full_cell_submits() {
    let mut page = field(3, "12", false);
    page.click_cell(0);
    for (key, cell) in [(123, 2), (124, 0), (48, 1)] {
        page.digit_key(key, "", 0);
        assert_eq!(page.outlined(), Some(cell));
    }
    assert!(page.code_log("submits").is_empty());
    page.click_cell(2);
    page.digit_key(20, "3", 0);
    assert_eq!(page.code_log("submits"), ["123"]);
    page.click_cell(2);
    page.digit_key(48, "", 0);
    assert_eq!(page.outlined(), Some(0));
    assert_eq!(page.code_log("submits"), ["123", "123"]);
    for (start, end) in [(2, 1), (0, 2)] {
        page.click_cell(start);
        page.digit_key(48, "\t", SHIFT);
        assert_eq!(page.outlined(), Some(end));
        assert_eq!(page.code_log("submits"), ["123", "123"]);
    }
}

#[test]
fn shift_tab_moves_left_without_submitting() {
    let mut page = field(4, "1234", false);
    page.click_cell(3);
    for cell in [2, 1, 0, 3] {
        page.digit_key(48, "", SHIFT);
        assert_eq!(page.outlined(), Some(cell));
    }
    assert!(page.code_log("submits").is_empty());
}

#[test]
fn a_locked_code_ignores_keys() {
    let mut page = field(5, "", true);
    page.sent(&[Int(16), Text("code"), Int(0)]);
    page.digit_key(23, "5", 0);
    page.digit_key(36, "", 0);
    page.draw(0., &[]);
    assert_eq!(page.value("code"), "");
    assert!(page.code_log("submits").is_empty());
}

#[test]
fn paste_fills_and_submits_once() {
    let mut page = field(5, "", false);
    page.click_cell(0);
    page.sent(&[Int(13), Text("123")]);
    assert_eq!(page.digit_state(), [255; 5]);
    page.sent(&[Int(13), Text("54321")]);
    assert_eq!(page.outlined(), Some(4));
    assert_eq!(page.value("code"), "54321");
    assert_eq!(page.code_log("edits"), ["paste"]);
    assert_eq!(page.code_log("submits"), ["54321"]);
}

#[test]
fn the_binding_clears_and_fills_the_cells() {
    let mut page = field(4, "1234", false);
    assert_eq!(page.sent(&[Int(16), Text("code"), Int(0)]).0 & 1, 1);
    assert_eq!(page.outlined(), Some(3));
    page.set("code", Text(""));
    assert_eq!(page.outlined(), Some(0));
    assert_eq!(page.digit_state(), [255; 4]);
    page.set("code", Text("98"));
    assert_eq!(page.outlined(), Some(2));
    assert_eq!(page.digit_state(), [9, 8, 255, 255]);
    assert!(page.code_log("edits").is_empty());
}
