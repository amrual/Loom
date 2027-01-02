use super::{key_entry::*, *};
use crate::mac_display::Shown;
use loom_motion::{CodeDigitMotion, CodeDigitPose};

const EMPTY: u8 = u8::MAX;

fn source(field: &str) -> String {
    format!(r#"state log = ""
state code = ""
state locked = false
state busy = false
state shown = true
state fails = false
state shuts = 0
VStack {{
    if shown {{ VStack {{ CodeField(count: 4{field}.disabled(locked).id("code")
        .onChange {{ log = log + newValue.kind + " "; if fails {{ code = "" }}; if shuts == 2 {{ locked = true }}; if shuts == 3 {{ busy = true }}; if shuts == 4 {{ shown = false }} }}.onTap {{ log = log + "submit " }} }}.busy(busy) }}
}}"#)
}

const BOUND: &str = ", code: $code)";
const SECRET: &str = ").secretField(\"pin\")";
const LOOSE: &str = ")";

struct Field {
    page: Page,
    editor: Vec<u8>,
    id: i64,
}

impl Field {
    fn open(field: &str, flags: i64) -> Self {
        Self::of(Page::open(&source(field), flags))
    }
    fn of(page: Page) -> Self {
        let editor = page.focus("code");
        let id = i64::from_le_bytes(page.ask(&[string("editing")]).unwrap()[12..20].try_into().unwrap());
        Self { page, editor, id }
    }
    fn send(&self, event: &[Vec<u8>]) -> Vec<u8> { self.page.send(Some(&self.editor), event).unwrap() }
    fn type_digits(&self, digits: &str) {
        for digit in digits.chars() { self.send(&[int(12), string(&digit.to_string())]); }
    }
    fn press(&self, code: i64) -> Vec<u8> { self.send(&[int(11), int(code), vec![0], int(0)]) }
    fn state(&self) -> Option<(Vec<u8>, Option<u8>, bool)> {
        let state = self.page.ask(&[string("codeField"), int(self.id)])?;
        assert_eq!((&state[..4], state.len()), (&4u32.to_le_bytes()[..], 9));
        let shakes = crate::with_page_snapshot(self.page.0, |s| {
            let at = s.session.instances().iter().position(|item| item.identity.0 as i64 == self.id)?;
            Some(!s.display.drawing()?.code_field(at as u32)?.shakes.is_empty())
        });
        Some((state[4..8].to_vec(), Some(state[8]).filter(|&cell| cell != EMPTY), shakes.flatten().unwrap()))
    }
    fn render(&self, time: f64, width: i64) {
        let surface = list(&[int(width), int(480), real(time), int(1), int(1), int(LAYERS), vec![0], int(1)]);
        let command = [b"LPS1".to_vec(), packed(&[string("render"), surface, list(&[])])].concat();
        let answer = loom_page_advance(self.page.0, command.as_ptr(), command.len());
        assert_eq!(answer.state, DONE);
        assert!(loom_bridge_free(answer.id));
    }
    fn draw(&self, time: f64, scale: f64) -> Vec<Shown> {
        self.render(time, 300);
        crate::mac_display::shown(self.page.0, scale, self.at())
    }
    fn at(&self) -> u32 {
        crate::with_page_snapshot(self.page.0, |s| s.session.instances().iter().position(|item| item.identity.0 as i64 == self.id)).flatten().unwrap() as u32
    }
    fn frames(&self, mut now: f64) -> Vec<f64> {
        let mut asked = Vec::new();
        while asked.len() < 100 {
            let answer = crate::page::motion(self.page.0);
            let reply = crate::find::<Vec<u8>>(answer.id).unwrap().to_vec();
            assert!(loom_bridge_free(answer.id));
            let due = f64::from_le_bytes(reply[1..9].try_into().unwrap());
            if reply[0] & 1 == 0 && due == f64::INFINITY { break; }
            now = if reply[0] & 1 != 0 { now + 1. / 60. } else { due.max(now) };
            asked.push(now);
            self.render(now, 300);
        }
        asked
    }
    fn token(&self, name: &str) -> [u8; 4] {
        bytes(crate::with_page_snapshot(self.page.0, |s| s.layout.theme.token(name)).unwrap())
    }
    fn cells(&self) -> Vec<u8> { self.state().unwrap().0 }
    fn focused(&self) -> Option<u8> { self.state().unwrap().1 }
    fn secret(&self) -> Option<String> {
        let text = self.page.ask(&[string("secretField"), string("pin")])?;
        Some(String::from_utf8(text[4..].to_vec()).unwrap())
    }
    fn select(&self, cell: i64) { self.send(&[int(18), int(cell), int(cell + 1)]); }
}

fn bytes(color: [f64; 4]) -> [u8; 4] { color.map(|part| (part * 255.).round() as u8) }

fn digits(cells: &[Shown]) -> Vec<String> {
    cells.iter().map(|cell| cell.parts[0].parts.iter().map(|pose| pose.parts[0].text.as_str()).collect()).collect()
}

fn track(shown: &Shown, path: f64, time: f64) -> Option<f64> {
    let at = shown.rows.iter().position(|row| row[..2] == [7., path])?;
    let [_, _, count, start, duration, ..] = shown.rows[at];
    let keys = &shown.rows[at + 1..=at + count as usize];
    assert_eq!((keys[0][1], keys.last().unwrap()[1]), (0., 1.));
    let part = ((time - start) / duration).clamp(0., 1.);
    let pair = keys.windows(2).find(|pair| pair[1][1] >= part).unwrap();
    Some(pair[0][2] + (pair[1][2] - pair[0][2]) * (part - pair[0][1]) / (pair[1][1] - pair[0][1]))
}

fn near(shown: &Shown, time: f64, wanted: CodeDigitPose) {
    let [opacity, scale, rise] = [0., 1., 6.].map(|path| track(shown, path, time));
    let wrong = [opacity.unwrap() - wanted.opacity, scale.unwrap() - wanted.scale, (rise.unwrap_or(0.) - wanted.rise) / 5.];
    assert!(wrong.iter().all(|wrong| wrong.abs() < 0.01), "{time} {wrong:?}");
}

const BLANK: [u8; 4] = [EMPTY; 4];

#[cfg(target_os = "macos")]
#[test]
fn digits_fill_the_cells_and_the_last_one_submits() {
    for field in [BOUND, SECRET] {
        let field = Field::open(field, LAYERS);
        assert_eq!(field.state(), Some((BLANK.to_vec(), Some(0), false)));
        field.type_digits("12");
        assert_eq!(field.state(), Some((vec![1, 2, EMPTY, EMPTY], Some(2), false)));
        field.press(51);
        assert_eq!((field.cells(), field.focused()), (vec![1, 2, EMPTY, EMPTY], Some(1)));
        field.select(3);
        field.type_digits("4");
        assert_eq!((field.cells(), field.focused()), (vec![1, 2, EMPTY, 4], Some(2)));
        field.type_digits("3");
        field.select(3);
        field.type_digits("5");
        assert_eq!(field.cells(), [1, 2, 3, 5]);
        assert_eq!(field.page.log(), "type type type type type ");
    }
}

fn sent(answer: &[u8]) -> Vec<String> {
    let found = answer.windows(4).filter(|part| part.iter().all(u8::is_ascii_digit));
    found.map(|part| String::from_utf8(part.to_vec()).unwrap()).collect()
}

#[cfg(target_os = "macos")]
#[test]
fn a_finished_code_is_handed_to_the_host_once_and_a_secret_enters_no_state() {
    for (kind, is_secret) in [(BOUND, false), (SECRET, true)] {
        let field = Field::open(kind, LAYERS);
        field.type_digits("123");
        assert_eq!(sent(&field.send(&[int(12), string("4")])), ["1234"]);
        for (text, codes) in [("12", vec![]), ("12345", vec![]), ("9876", vec!["9876"])] {
            assert_eq!(sent(&field.send(&[int(13), string(text)])), codes);
        }
        assert_eq!(sent(&field.press(36)), ["9876"]);
        assert_eq!(field.page.log(), "type type type type paste ");
        let state = crate::with_page_snapshot(field.page.0, |s| {
            s.session.state().iter().filter_map(|&value| s.session.values().text(value).ok()).collect::<Vec<_>>().join("|")
        }).unwrap();
        assert_eq!(["1234", "9876"].map(|code| state.contains(code)), [false, !is_secret]);
    }
    let desktop = Page::open(&source(SECRET), FRAMES);
    let editor = desktop.focus("code");
    desktop.paste(&editor, "1234").unwrap();
    assert_eq!(desktop.log(), "paste submit ");
}

#[cfg(target_os = "macos")]
#[test]
fn a_finished_code_is_sent_even_when_its_change_shuts_the_field() {
    for kind in [BOUND, SECRET] {
        for slot in [2, 3, 4] {
            for pastes in [false, true] {
                let field = Field::open(kind, LAYERS);
                field.type_digits(if pastes { "" } else { "123" });
                field.page.set(6, int(slot));
                let event = if pastes { [int(13), string("1234")] } else { [int(12), string("4")] };
                assert_eq!(sent(&field.send(&event)), ["1234"], "{kind} {slot} {pastes}");
            }
        }
    }
}

#[test]
fn only_a_page_drawn_by_the_mac_tells_its_cells() {
    for (flags, tells) in [(FRAMES, false), (LAYERS, IS_MAC)] {
        let field = Field::open(BOUND, flags);
        assert_eq!(field.state().is_some(), tells);
        field.type_digits("1");
        field.select(3);
        assert_eq!(field.page.ask(&[string("forgetCode"), int(field.id)]).unwrap(), [u8::from(tells)]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_paste_needs_one_digit_for_every_cell() {
    let field = Field::open(BOUND, LAYERS);
    for text in ["", "12", "12345", "abcd"] {
        field.send(&[int(13), string(text)]);
        assert_eq!((field.cells(), field.page.log()), (BLANK.to_vec(), String::new()), "{text}");
    }
    for slot in [2, 3] {
        field.page.set(slot, flag(true));
        field.send(&[int(13), string("1234")]);
        assert_eq!(field.cells(), BLANK);
        field.page.set(slot, flag(false));
    }
    field.send(&[int(13), string("1234")]);
    assert_eq!((field.cells(), field.focused(), field.page.log()), (vec![1, 2, 3, 4], Some(3), "paste ".to_owned()));
}

#[cfg(target_os = "macos")]
#[test]
fn a_wrong_code_that_the_page_clears_is_gone() {
    let field = Field::open(BOUND, LAYERS);
    field.type_digits("123");
    field.page.set(5, flag(true));
    field.type_digits("4");
    assert_eq!((field.cells(), field.focused()), (BLANK.to_vec(), Some(0)));
    field.page.set(5, flag(false));
    field.type_digits("12");
    field.page.set(1, string(""));
    assert_eq!((field.cells(), field.focused()), (BLANK.to_vec(), Some(0)));
}

#[cfg(target_os = "macos")]
#[test]
fn a_wrong_secret_that_the_host_clears_is_gone() {
    for has_focus in [true, false] {
        let field = Field::open(SECRET, LAYERS);
        field.type_digits("1234");
        if !has_focus { field.send(&[int(16), int(-1)]); }
        assert_eq!(field.secret().as_deref(), Some("1234"));
        assert_eq!(field.page.ask(&[string("secretField"), string("pin"), string("")]).unwrap(), [1]);
        assert_eq!((field.secret().as_deref(), field.cells(), field.focused()), (Some(""), BLANK.to_vec(), has_focus.then_some(0)));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_locked_or_busy_field_keeps_its_digits_and_takes_none() {
    for (kind, secret) in [(BOUND, None), (SECRET, Some("12"))] {
        let field = Field::open(kind, LAYERS);
        field.type_digits("12");
        for slot in [2, 3] {
            field.page.set(slot, flag(true));
            field.type_digits("3");
            assert_eq!((field.cells(), field.focused()), (vec![1, 2, EMPTY, EMPTY], Some(2)));
            assert_eq!(field.secret().as_deref(), secret);
            field.page.set(slot, flag(false));
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_field_that_loses_the_focus_keeps_its_digits_but_takes_no_more() {
    for kind in [BOUND, SECRET] {
        let field = Field::open(kind, LAYERS);
        field.type_digits("12");
        field.send(&[int(16), int(-1)]);
        assert_eq!((field.cells(), field.focused()), (vec![1, 2, EMPTY, EMPTY], None));
        assert_eq!(field.page.send(Some(&field.editor), &[int(12), string("3")]), None);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_removed_or_forgotten_secret_is_gone_when_the_field_comes_back() {
    let field = Field::open(SECRET, LAYERS);
    field.type_digits("12");
    assert_eq!(field.page.ask(&[string("forgetCode"), int(field.id)]).unwrap(), [1]);
    assert_eq!((field.secret().as_deref(), field.cells()), (Some(""), BLANK.to_vec()));
    assert_eq!(field.focused(), Some(0));
    field.type_digits("34");
    field.page.set(4, flag(false));
    assert_eq!((field.secret(), field.state()), (None, None));
    assert_eq!(field.page.send(Some(&field.editor), &[int(12), string("5")]), None);
    field.page.set(4, flag(true));
    assert_eq!(field.secret().as_deref(), Some(""));
}

#[cfg(target_os = "macos")]
#[test]
fn a_hidden_secret_is_gone_when_the_field_is_shown_again() {
    for has_focus in [true, false] {
        let page = Page::open("state hidden = false\nVStack { CodeField(count: 4).secretField(\"pin\").id(\"code\").hidden(hidden) }", LAYERS);
        let field = Field::of(page);
        field.type_digits("12");
        if !has_focus { field.send(&[int(16), int(-1)]); }
        field.render(1., 300);
        assert_eq!(field.secret().as_deref(), Some("12"));
        field.page.set(0, flag(true));
        field.render(2., 300);
        field.page.set(0, flag(false));
        field.render(3., 300);
        assert_eq!((field.secret().as_deref(), field.cells()), (Some(""), BLANK.to_vec()), "{has_focus}");
    }
}

#[test]
fn a_closed_page_tells_no_code() {
    let field = Field::open(SECRET, LAYERS);
    field.type_digits("1234");
    let id = field.page.0;
    let Field { page, editor, id: field } = field;
    drop(page);
    let ask = |question: &[Vec<u8>]| {
        let input = packed(question);
        loom_page_observe(id, input.as_ptr(), input.len()).state
    };
    assert_ne!(ask(&[string("secretField"), string("pin")]), DONE);
    assert_ne!(ask(&[string("codeField"), int(field)]), DONE);
    let input = packed(&[list(&[]), list(&[]), list(&[int(0), int(0), int(0), flag(true), editor]), list(&[list(&[int(12), string("5")])])]);
    assert_ne!(loom_page_input(id, input.as_ptr(), input.len()).state, DONE);
}

#[cfg(target_os = "macos")]
#[test]
fn a_field_without_a_code_of_its_own_forgets_its_digits_with_the_next_update_of_the_host() {
    let field = Field::open(LOOSE, LAYERS);
    field.type_digits("123");
    assert_eq!(sent(&field.send(&[int(12), string("4")])), ["1234"]);
    assert_eq!(field.cells(), [1, 2, 3, 4]);
    field.render(1., 300);
    assert_eq!((field.cells(), field.focused()), (BLANK.to_vec(), Some(0)));
    let quiet = Field::of(Page::open(r#"VStack { CodeField(count: 4).id("code") }"#, LAYERS));
    quiet.render(1., 300);
    quiet.type_digits("12");
    for time in [1., 1.1, 1.3] { quiet.render(time, 300); }
    assert_eq!((quiet.cells(), quiet.focused()), (vec![1, 2, EMPTY, EMPTY], Some(2)));
    quiet.render(1.4, 320);
    assert_eq!((quiet.cells(), quiet.focused()), (BLANK.to_vec(), Some(0)));
    field.type_digits("5");
    field.page.set(4, flag(false));
    field.page.set(4, flag(true));
    let editor = field.page.focus("code");
    let id = i64::from_le_bytes(field.page.ask(&[string("editing")]).unwrap()[12..20].try_into().unwrap());
    assert_eq!(Field { page: field.page, editor, id }.cells(), BLANK);
}

#[cfg(target_os = "macos")]
#[test]
fn a_refused_key_and_an_unfinished_code_shake_a_cell_but_only_the_key_beeps() {
    let field = Field::open(BOUND, LAYERS);
    field.type_digits("1");
    let answer = field.send(&[int(11), string(""), vec![0], int(0)]);
    assert_eq!((answer[4] & 64, field.state().unwrap().2), (64, true));
    let field = Field::open(BOUND, LAYERS);
    field.type_digits("1");
    field.select(3);
    let answer = field.press(36);
    assert_eq!((answer[4] & 64, field.state()), (0, Some((vec![1, EMPTY, EMPTY, EMPTY], Some(1), true))));
    assert_eq!(field.page.log(), "type ");
}

#[cfg(target_os = "macos")]
#[test]
fn tab_from_the_last_cell_submits_a_full_code_even_while_busy() {
    let field = Field::open(BOUND, LAYERS);
    field.send(&[int(13), string("1234")]);
    field.page.set(3, flag(true));
    assert_eq!(sent(&field.press(48)), ["1234"]);
    assert_eq!((field.cells(), field.focused()), (vec![1, 2, 3, 4], Some(0)));
}

#[cfg(target_os = "macos")]
#[test]
fn a_frame_brings_the_cells_the_digits_and_the_outline_of_a_code() {
    for kind in [BOUND, SECRET] {
        let field = Field::open(kind, LAYERS);
        field.type_digits("12");
        field.draw(1., 2.);
        for (slot, ink, outline) in [(0, "text", [0., 0., 1., 0.]), (2, "secondary", [0.; 4])] {
            if slot > 0 { field.page.set(slot, flag(true)); }
            let mut cells = field.draw(1.5, 2.);
            assert_eq!(cells.pop().unwrap().kind, 13);
            let [x, y, ..] = cells[0].frame;
            for (at, group) in cells.iter().enumerate() {
                assert_eq!((group.kind, group.args, group.rows.len()), (6, [1., 0., 0., 1., 0., 0.], 0));
                let cell = &group.parts[0];
                assert_eq!((cell.kind, cell.frame), (4, [x + 48. * at as f64, y, 40., 40.]));
                assert_eq!((bytes(cell.color), cell.args[0]), (field.token("surface"), outline[at]));
            }
            if slot == 0 { assert_eq!(bytes(cells[2].parts[0].args[1..5].try_into().unwrap()), field.token("accent")); }
            assert_eq!(digits(&cells), ["1", "2", "", ""]);
            let pose = &cells[1].parts[0].parts[0];
            assert_eq!((pose.kind, pose.color[3], pose.args, pose.rows.len()), (6, 1., [1., 0., 0., 1., 0., 0.], 0));
            assert_eq!(pose.frame[..2], [x + 68., y + 15.]);
            let digit = &pose.parts[0];
            assert_eq!((digit.kind, digit.frame), (9, [x + 48., y + 7., 40., 16.]));
            assert_eq!((bytes(digit.color), digit.args[..2].to_vec()), (field.token(ink), vec![24., 0.23]));
            for (scale, smooth) in [(1., true), (2., false)] {
                let label = &field.draw(1.5, scale)[1].parts[0].parts[0].parts[0].label;
                assert!(!label.is_empty());
                assert_eq!(label.windows(3).any(|part| part == [145, 0, 2]), smooth);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_typed_digit_rises_and_grows_and_a_deleted_one_shrinks_away() {
    let field = Field::open(SECRET, LAYERS);
    let layers = crate::mac_display::kept(field.page.0, 1.3, field.at());
    let draw = |time| {
        field.render(time, 300);
        layers()
    };
    assert_eq!(digits(&draw(0.9)[..4]), [""; 4]);
    field.type_digits("7");
    let pose = |time| draw(time).swap_remove(0).parts.remove(0).parts.remove(0);
    let entry = pose(1.);
    let corner = draw(1.)[0].frame;
    assert!(entry.frame[0] - corner[0] == 20. && (entry.frame[1] - corner[1] - 7. - (8. * 1.3_f64).floor() / 1.3).abs() < 1e-9);
    assert_eq!((entry.args, entry.color[3]), ([1., 0., 0., 1., 0., 0.], 1.));
    for elapsed in [0., 0.03, 0.05, 0.1, 0.15, 0.2] { near(&entry, 1. + elapsed, CodeDigitMotion::entering(elapsed)); }
    assert_eq!(pose(1.1).rows, entry.rows);
    assert!(pose(1.3).rows.is_empty());
    field.page.ask(&[string("secretField"), string("pin"), string("")]).unwrap();
    let exit = pose(2.);
    for elapsed in [0., 0.05, 0.1, 0.2] { near(&exit, 2. + elapsed, CodeDigitMotion::leaving(elapsed, 1.)); }
    assert_eq!((exit.args, exit.color[3]), ([0.01, 0., 0., 0.01, 0., 0.], 0.));
    assert_eq!(digits(&draw(2.1)[..4]), ["7", "", "", ""]);
    assert_eq!(digits(&draw(2.3)[..4]), [""; 4]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_digit_changed_in_the_middle_of_its_move_goes_on_from_what_is_shown() {
    let field = Field::open(BOUND, LAYERS);
    field.type_digits("7");
    let first = field.draw(1., 2.).swap_remove(0).parts.remove(0).parts.remove(0);
    field.draw(1.05, 2.);
    field.press(51);
    field.type_digits("8");
    let shown = field.draw(1.06, 2.).swap_remove(0).parts.remove(0).parts;
    assert_eq!(shown.iter().map(|pose| pose.parts[0].text.as_str()).collect::<Vec<_>>(), ["7", "8"]);
    near(&shown[0], 1.06, CodeDigitMotion::entering(0.06));
    for path in [0., 1., 6.] {
        let [before, after] = [&first, &shown[0]].map(|shown| track(shown, path, 1.06).unwrap());
        assert!((before - after).abs() < if path == 6. { 0.03 } else { 0.01 }, "{path} {before} {after}");
    }
    assert!((track(&shown[0], 6., 1.12).unwrap() - CodeDigitMotion::entering(0.12).rise).abs() < 0.05);
    assert_eq!([0., 1.].map(|path| track(&shown[0], path, 1.3).unwrap()), [0., 0.01]);
    near(&shown[1], 1.06, CodeDigitMotion::entering(0.));
    field.type_digits("9");
    let kept = field.draw(1.1, 2.).swap_remove(0).parts.remove(0).parts;
    assert_eq!([&kept[0].rows, &kept[1].rows], [&shown[0].rows, &shown[1].rows]);
}

#[cfg(target_os = "macos")]
#[test]
fn the_page_is_asked_for_no_frame_between_the_start_and_the_end_of_a_move() {
    let field = Field::open(BOUND, LAYERS);
    field.render(0.05, 300);
    assert_eq!(field.frames(0.05), []);
    let only = |start: f64, length: f64| {
        field.render(start, 300);
        let asked = field.frames(start);
        assert!(asked.len() == 1 && (asked[0] - start - length).abs() < 1e-6, "{length} {asked:?}");
        assert!(field.draw(asked[0], 2.)[..4].iter().all(|cell| cell.rows.is_empty() && cell.parts[0].parts.iter().all(|pose| pose.rows.is_empty())));
    };
    field.send(&[int(11), string(""), vec![0], int(0)]);
    only(0.1, 0.32);
    field.type_digits("1");
    only(2., 0.2);
    field.press(51);
    field.press(51);
    only(3., 0.2);
    assert_eq!(digits(&field.draw(3.2, 2.)[..4]), [""; 4]);
}

#[cfg(target_os = "macos")]
#[test]
fn only_the_refused_cell_shakes_with_its_digit() {
    let field = Field::open(BOUND, LAYERS);
    field.type_digits("12");
    let rest: Vec<_> = field.draw(0.1, 2.).iter().map(|cell| cell.frame).collect();
    field.select(1);
    field.send(&[int(11), string(""), vec![0], int(0)]);
    let cells = field.draw(0.1, 2.);
    assert_eq!(cells.iter().map(|cell| cell.frame).collect::<Vec<_>>(), rest);
    for (at, cell) in cells[..4].iter().enumerate() {
        for (elapsed, shift) in [(0., -3.), (0.02, 0.), (0.03, 1.5), (0.04, 3.), (0.08, -3.), (0.28, 3.), (0.32, -3.)] {
            let shown = track(cell, 5., 0.1 + elapsed);
            assert!(if at == 1 { (shown.unwrap() - shift).abs() < 1e-6 } else { shown.is_none() }, "{at} {elapsed} {shown:?}");
        }
        assert_eq!(cell.parts[0].parts.len(), usize::from(at < 2));
    }
    assert_eq!(field.draw(0.3, 2.)[1].rows, cells[1].rows);
    assert!(field.draw(0.45, 2.)[1].rows.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_direct_page_tells_the_host_how_to_guard_what_is_typed() {
    let direct = |source: &str| {
        let page = Page::open(source, LAYERS);
        let surface = list(&[int(300), int(480), real(0.), int(1), int(1), int(LAYERS | 1 << 25), vec![0], int(1)]);
        let command = [b"LPS1".to_vec(), packed(&[string("render"), surface, list(&[])])].concat();
        let answer = loom_page_advance(page.0, command.as_ptr(), command.len());
        assert_eq!(answer.state, DONE);
        assert!(loom_bridge_free(answer.id));
        page
    };
    let words = |field: &str, id: &str| {
        let page = direct(&format!("state text = \"ab\"\nVStack {{ {field} }}"));
        page.focus(id);
        let reply = page.ask(&[string("editing")]).unwrap();
        let length = u32::from_le_bytes(reply[20..24].try_into().unwrap()) as usize;
        let words = reply[24 + length..].chunks_exact(4).take(2).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect::<Vec<_>>();
        (length, words[0])
    };
    let field = |look: &str| words(&format!("TextField(\"Field\", text: $text){look}.id(\"field\")"), "field");
    assert_eq!(field(""), (2, 0));
    assert_eq!(field(".secure()"), (0, 7));
    assert_eq!(field(".secure(false)"), (2, 0));
    assert_eq!(field(".contentType(\"username\")"), (2, 8));
    assert_eq!(words("TextField(\"Field\").secretField(\"pin\").id(\"field\")", "field"), (0, 1));
    assert_eq!(words("TextField(\"Field\").secure().secretField(\"pin\").id(\"field\")", "field"), (0, 7));
    assert_eq!(words("CodeField(count: 4).id(\"code\")", "code"), (0, 4));
    assert_eq!(words("CodeField(count: 4).secretField(\"pin\").id(\"code\")", "code"), (0, 5));

    let page = direct(&source(SECRET));
    let editor = page.focus("code");
    for digit in ["1", "2"] { page.send(Some(&editor), &[int(12), string(digit)]).unwrap(); }
    let reply = page.ask(&[string("editing")]).unwrap();
    let words: Vec<u32> = reply[20..48].chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
    assert_eq!(words, [0, 5, 2, 2, u32::MAX, u32::MAX, 0]);
    assert_eq!(reply.len(), 48 + 32 + 4);
}
