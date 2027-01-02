use super::*;
use loom_asset_values::{Limits, Value, decode, json};
use loom_runtime::controls::keyboard::{COMMAND, CONTROL, SHIFT};
use std::cell::RefCell;

fn items<'a>(value: &Value<'a>) -> impl Iterator<Item = Value<'a>> {
    let Value::List(entries) = value else { panic!("{value:?}") };
    entries.clone().map(|(_, item)| item)
}

fn row<const N: usize>(value: Value) -> [Value; N] {
    items(&value).collect::<Vec<_>>().try_into().unwrap()
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Double(value) => *value,
        Value::Int(value) => *value as f64,
        _ => panic!("{value:?}"),
    }
}

fn string<'a>(value: &Value<'a>) -> &'a str {
    let Value::String(text) = value else { panic!("{value:?}") };
    text
}

fn wire(value: &Value) -> Vec<u8> {
    match value {
        Value::Null => vec![0],
        Value::Int(value) => int(*value),
        Value::Double(value) => [vec![4], value.to_le_bytes().to_vec()].concat(),
        Value::Bool(value) => vec![1 + u8::from(*value)],
        Value::String(text) => [vec![5], (text.len() as u32).to_le_bytes().to_vec(), text.as_bytes().to_vec()].concat(),
        Value::List(_) => list(&items(value).map(|item| wire(&item)).collect::<Vec<_>>()),
        _ => panic!(),
    }
}

struct Measurement {
    kind: u32,
    key: Vec<u8>,
    answer: Vec<u8>,
}

thread_local! {
    static MEASUREMENTS: RefCell<Vec<Measurement>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn measure(_: u64, kind: u32, request: u64, length: usize) {
    let mut query = vec![0; length];
    if !loom_bridge_read(request, query.as_mut_ptr(), length) { return }
    if kind == 3 && query.first() == Some(&13) {
        let answer = [b"LPI1".to_vec(), wire(&Value::String("Title"))].concat();
        loom_page_answer(request, answer.as_ptr(), answer.len());
        return;
    }
    MEASUREMENTS.with_borrow(|saved| {
        if let Some(reply) = saved.iter().find(|row| row.kind == kind && query.windows(row.key.len()).any(|part| part == row.key)) {
            loom_page_answer(request, reply.answer.as_ptr(), reply.answer.len());
        }
    });
}

fn open(source: &str, surface: Vec<u8>) -> u64 {
    let doc = crate::page::motion_tests::test_document(source);
    let config = packed(&[surface, list(&[]), list(&[]), vec![7, 0, 0, 0, 0], vec![0]]);
    let page = loom_page_open_hosted(doc.as_ptr(), doc.len(), 2, config.as_ptr(), config.len(), 1, Some(measure)).answer;
    assert_eq!(page.state, DONE);
    page.id
}

fn input(page: u64, surface: &[u8], flags: u32, event: &[Value]) -> Vec<u8> {
    let (x, y) = match event {
        [Value::String("set"), slot, text] => {
            let change = list(&[int(0), wire(slot), wire(text)]);
            let step = packed(&[surface.to_vec(), list(&[]), list(&[change]), list(&[])]);
            return frame(crate::page::step(page, Some(&step), crate::page::Output::Display));
        }
        [_, x, y, ..] => (wire(x), wire(y)),
        _ => (int(0), int(0)),
    };
    let context = list(&[x, y, int(flags.into())]);
    let row = list(&event.iter().map(wire).collect::<Vec<_>>());
    let input = packed(&[surface.to_vec(), list(&[]), context, list(&[row])]);
    read(loom_page_input(page, input.as_ptr(), input.len()))
}

fn integer(bytes: &mut &[u8]) -> usize {
    u32::from_le_bytes(bytes.split_off(..4).unwrap().try_into().unwrap()) as usize
}

fn text<'a>(bytes: &mut &'a [u8]) -> &'a str {
    let count = integer(bytes);
    str::from_utf8(bytes.split_off(..count).unwrap()).unwrap()
}

fn selection(bytes: &[u8]) -> Option<&[u8]> {
    let mut rest = bytes.strip_prefix(b"LPU1").unwrap().get(1..).unwrap();
    let changes = integer(&mut rest);
    rest[5 * changes..].strip_prefix(b"LPT1")
}

fn matches_swift(response: &[u8], copy: &[u8], expected: Value) -> bool {
    let state = selection(if response.starts_with(b"LPF1") { copy } else { response });
    let copied = selection(copy);
    if matches!(expected, Value::Null) { return state.is_none() && copied.is_none() }
    let (Some(mut state), Some(mut copied)) = (state, copied) else { return false };
    let [element, start, end, selected, rectangles, clipboard] = row(expected);
    if !text(&mut state).is_empty() || text(&mut copied) != string(&clipboard) { return false }
    for field in [element, start, end] {
        if integer(&mut state) as f64 != number(&field) { return false }
    }
    text(&mut state) == string(&selected) && integer(&mut state) == items(&rectangles).count()
        && items(&rectangles).all(|rect| row::<4>(rect).iter().all(|side| {
            let actual = f64::from_le_bytes(state.split_off(..8).unwrap().try_into().unwrap());
            (number(side) - actual).abs() <= 0.5
        }))
}

const COPY: [Value; 2] = [Value::Int(4), Value::String("c")];

#[test]
fn recorded_page_selection() {
    let data = json(include_bytes!("selection.json"), Limits::JSON, false, true).unwrap();
    let mut steps = 0;
    let mut differences = Vec::new();
    for case in items(&decode(&data, Limits::JSON).unwrap().root()) {
        let [name, source, width, height, measurements, actions] = row(case);
        MEASUREMENTS.set(items(&measurements).map(|measurement| {
            let [kind, key, answer] = row(measurement);
            let key = match key {
                Value::Int(instance) => (instance as u32).to_le_bytes().to_vec(),
                Value::String(text) => text.as_bytes().to_vec(),
                _ => panic!(),
            };
            assert!(!key.is_empty());
            Measurement { kind: number(&kind) as u32, key, answer: [b"LPI1".to_vec(), wire(&answer)].concat() }
        }).collect());
        let surface = |time| list(&[wire(&width), wire(&height), time, int(1), int(1), int(0), vec![0], int(0)]);
        let page = open(string(&source), surface(int(0)));
        for (index, action) in items(&actions).enumerate() {
            let [time, modifiers, event, expected] = row(action);
            let flags = items(&modifiers).fold(0, |flags, name| flags | match string(&name) {
                "shift" => SHIFT,
                "ctrl" => CONTROL,
                _ => panic!(),
            });
            let surface = surface(wire(&time));
            let response = input(page, &surface, flags, &items(&event).collect::<Vec<_>>());
            let copy = input(page, &surface, CONTROL, &COPY);
            if !matches_swift(&response, &copy, expected) {
                differences.push((string(&name), index));
            }
            steps += 1;
        }
        assert!(loom_bridge_free(page));
    }
    assert_eq!(steps, 123);
    assert!(differences.is_empty(), "{} of {steps} steps differed: {differences:?}", differences.len());
}

fn letters(text: &str, columns: usize) {
    let mut rows = Vec::new();
    let bytes: Vec<_> = text.char_indices().map(|(i, _)| i as i64).chain([text.len() as i64]).collect();
    for (index, start) in (0..bytes.len() - 1).step_by(columns).enumerate() {
        let end = (start + columns).min(bytes.len() - 1);
        let glyphs = (start..end).map(|offset| {
            let x = 8 * (offset - start) as i64;
            list(&[int(bytes[offset]), int(bytes[offset + 1]), int(x), int(x + 8), vec![1]])
        }).collect::<Vec<_>>();
        let width = (end - start) as i64 * 8;
        let y = index as i64 * 16;
        let mut line = [bytes[start], bytes[end], 0, width, y + 8, y + 12, 2, width].map(int).to_vec();
        line.push(list(&glyphs));
        rows.push(list(&line));
    }
    let height = rows.len() as i64 * 16;
    MEASUREMENTS.set(vec![
        Measurement { kind: 0, key: text.as_bytes().to_vec(), answer: packed(&[int(columns as i64 * 8), int(height)]) },
        Measurement { kind: 10, key: vec![0; 4], answer: packed(&[int(height), int(16), list(&rows)]) },
    ]);
}

fn surface(width: i64) -> Vec<u8> {
    list(&[width, 80, 0, 1, 1, 8, 1, 0].map(int))
}

fn double_click(source: &str, label: &str) -> u64 {
    letters(label, label.len());
    let page = open(source, surface(240));
    let down = [0, 9, 40, 2].map(Value::Int);
    assert!(selection(&input(page, &surface(240), 0, &down)).is_some());
    input(page, &surface(240), 0, &[Value::Int(1), Value::Int(9), Value::Int(40), Value::Null, Value::Bool(false)]);
    page
}

fn copied(page: u64, width: i64, flags: u32) -> Option<String> {
    let reply = input(page, &surface(width), flags, &COPY);
    Some(text(&mut selection(&reply)?).to_owned())
}

#[test]
fn dragging_page_text_copies_the_selected_emoji() {
    letters("a🙂b", 3);
    let page = open(r#"Text("a🙂b").selectable()"#, surface(100));
    let down = [0, 9, 40, 1].map(Value::Int);
    let drag = [6, 17, 40, 2].map(Value::Int);
    let up = [Value::Int(1), Value::Int(17), Value::Int(40), Value::Null, Value::Bool(false)];
    for (event, expected) in [(&down[..], ""), (&drag[..], "🙂"), (&up[..], "🙂")] {
        let reply = input(page, &surface(100), 0, event);
        let mut state = selection(&reply).unwrap();
        assert_eq!(text(&mut state), "");
        assert_eq!([integer(&mut state), integer(&mut state), integer(&mut state)], [0, 1, 1 + expected.encode_utf16().count()]);
        assert_eq!(text(&mut state), expected);
        assert_eq!(integer(&mut state), usize::from(!expected.is_empty()));
    }
    assert_eq!(copied(page, 100, CONTROL).as_deref(), Some("🙂"));
    assert!(loom_bridge_free(page));
}

#[test]
fn a_drag_across_wrapped_lines_keeps_each_highlight_on_its_own_line() {
    letters("abcdefghijklmnop", 4);
    let area = surface(32);
    let page = open(r#"Text("abcdefghijklmnop").selectable()"#, area.clone());
    input(page, &area, 0, &[0, 9, 32, 1].map(Value::Int));
    let drag = |x, y, start: usize, expected: &str, bands: &[[f64; 2]]| {
        let reply = input(page, &area, 0, &[6, x, y, 2].map(Value::Int));
        let mut state = selection(&reply).unwrap();
        assert_eq!(text(&mut state), "");
        assert_eq!([integer(&mut state), integer(&mut state), integer(&mut state)], [0, start, start + expected.len()]);
        assert_eq!(text(&mut state), expected);
        assert_eq!(integer(&mut state), bands.len());
        for (i, &[left, width]) in bands.iter().enumerate() {
            let [x, top, w, height] = std::array::from_fn(|_| f64::from_le_bytes(state.split_off(..8).unwrap().try_into().unwrap()));
            assert_eq!([x, w, height], [left, width, 18.]);
            assert!((top - (5.92 + 16. * (start / 4 + i) as f64)).abs() < 0.01, "{top}");
        }
        assert!(state.is_empty());
    };
    drag(17, 64, 5, "fghijklmn", &[[8., 24.], [0., 32.], [0., 16.]]);
    drag(9, 32, 5, "", &[]);
    for _ in 0..2 {
        drag(9, 16, 1, "bcde", &[[8., 24.], [0., 8.]]);
    }
    assert!(loom_bridge_free(page));
}

#[test]
fn copy_requires_a_shortcut() {
    let page = double_click(r#"Text("more about").selectable()"#, "more about");
    let hover = [Value::Int(2), Value::Int(10), Value::Int(40), Value::Null, Value::Bool(false)];
    for _ in 0..4 {
        assert!(selection(&input(page, &surface(240), 0, &hover)).is_some());
    }
    assert_eq!(copied(page, 240, COMMAND).as_deref(), Some("more"));
    assert_eq!(copied(page, 240, 0).as_deref(), Some(""));
    assert!(loom_bridge_free(page));
}

#[test]
fn linked_words_are_selected_together() {
    let page = double_click(r#"Text(spans: [["text": "more about wrapped links", "link": "a"]]).selectable()"#, "more about wrapped links");
    assert_eq!(copied(page, 240, CONTROL).as_deref(), Some("more about wrapped links"));
    assert!(loom_bridge_free(page));
}

#[test]
fn a_word_drag_out_of_a_link_selects_the_same_words_in_both_directions() {
    let text = "one two six";
    for way in ["selectable()", r#"selectable("page")"#] {
        let source = format!(r#"VStack(alignment: .leading, spacing: 0) {{ Text("one two six").{way}.frame(height: 20) Spacer() }}.fillWidth().fillHeight()"#);
        let page = Direct::open(&source, &[plain(text)]);
        MEASUREMENTS.with_borrow_mut(|rows| {
            let link = list(&[int(0), int(7), wire(&Value::String("route"))]);
            rows.iter_mut().find(|row| row.kind == 30).unwrap().answer = packed(&[vec![1], wire(&Value::String(text)), list(&[link]), list(&[])]);
        });
        for (start, end, expected) in [(41, 41, "one two"), (41, 9, "one two"), (73, 41, "two six"), (41, 73, "two six")] {
            page.press([start, 10], 2, 0);
            if start != end { page.pointer("pointer", [end, 10], 0, &[int(6), int(2)]); }
            page.release([end, 10]);
            assert_eq!(page.copy().as_deref(), Some(expected), "{way} {start} to {end}");
        }
        if way.contains("page") {
            assert_eq!(page.keys("<"), [true]);
            assert_eq!(page.copy().as_deref(), Some("two si"));
        }
    }
}

#[test]
fn a_new_width_moves_the_highlight_and_shift_hit() {
    let page = double_click(r#"Text("more about links").selectable().fillWidth().frame(height: 80)"#, "more about links");
    letters("more about links", 8);
    let hover = [Value::Int(2), Value::Int(9), Value::Int(48), Value::Null, Value::Bool(false)];
    let updated = input(page, &surface(64), 0, &hover);
    let mut state = selection(&updated).unwrap();
    text(&mut state);
    assert_eq!([integer(&mut state), integer(&mut state), integer(&mut state)], [0, 0, 4]);
    assert_eq!(text(&mut state), "more");
    assert_eq!(integer(&mut state), 1);
    let top = f64::from_le_bytes(state[8..16].try_into().unwrap());
    assert!((top - 21.92).abs() <= 0.5, "highlight at {top}");
    input(page, &surface(64), SHIFT, &[0, 17, 48, 1].map(Value::Int));
    assert_eq!(copied(page, 64, CONTROL).as_deref(), Some("more about"));
    assert!(loom_bridge_free(page));
}

#[test]
fn shift_clicking_inside_the_last_glyph_selects_through_the_end() {
    let expected = "alpha bravo gamma";
    let page = double_click(r#"Text("alpha bravo gamma").selectable()"#, expected);
    let response = input(page, &surface(240), SHIFT, &[0, 135, 40, 1].map(Value::Int));
    let mut state = selection(&response).unwrap();
    assert_eq!(text(&mut state), "");
    assert_eq!([integer(&mut state), integer(&mut state), integer(&mut state)], [0, 0, 17]);
    assert_eq!(text(&mut state), expected);
    assert_eq!(copied(page, 240, CONTROL).as_deref(), Some(expected));
    assert!(loom_bridge_free(page));
}

fn measured_at(instance: u32) {
    MEASUREMENTS.with_borrow_mut(|saved| saved[1].key = instance.to_le_bytes().to_vec());
}

#[test]
fn a_view_added_above_leaves_the_selection() {
    letters("more about", 10);
    measured_at(2);
    let page = open(r#"state above = false
        ZStack {
            if above { Rect().frame(width: 1, height: 1) }
            Text("more about").selectable().fillWidth().frame(height: 80).id("date")
            Text("more about").selectable()
            Rect().frame(width: 20, height: 20).onTap { }.preservesTextSelectionOnPress("date")
        }"#, surface(240));
    assert!(selection(&input(page, &surface(240), 0, &[0, 9, 40, 2].map(Value::Int))).is_some());
    for (above, instance) in [(true, 3), (false, 2)] {
        measured_at(instance);
        input(page, &surface(240), 0, &[Value::String("set"), Value::Int(0), Value::Bool(above)]);
        input(page, &surface(240), 0, &[0, 120, 40, if above { 1 } else { 2 }].map(Value::Int));
        let reply = input(page, &surface(240), CONTROL, &COPY);
        let mut state = selection(&reply).expect("the selection is gone");
        assert_eq!(text(&mut state), "more");
        assert_eq!([integer(&mut state), integer(&mut state), integer(&mut state)], [instance as usize, 0, 4]);
    }
    assert!(loom_bridge_free(page));
}

#[test]
fn profile_gift_in_a_container_uses_the_original_name() {
    letters("more about", 10);
    measured_at(1);
    let page = open(r#"state date = true
        ZStack {
            Text("more about").selectable().fillWidth().frame(height: 80).id(date ? "date" : "note")
            ZStack {
                Rect().frame(width: 20, height: 20).onTap { }.preservesTextSelectionOnPress("date")
            }.onPress { if pressed { date = !date } }
            for n in range(1) key n { Rect().frame(height: 2) }.onMove { }
        }"#, surface(240));
    input(page, &surface(240), 0, &[0, 9, 40, 2].map(Value::Int));
    assert_eq!(copied(page, 240, CONTROL).as_deref(), Some("more"));
    input(page, &surface(240), 0, &[0, 120, 40, 1].map(Value::Int));
    assert_eq!(copied(page, 240, CONTROL).as_deref(), Some("more"));
    assert!(loom_bridge_free(page));
}

#[test]
fn a_row_scrolled_away_keeps_its_selection() {
    letters("row 1", 5);
    let line = list(&[int(0), int(12), int(16), list(&[0, 8, 16, 24, 32, 40].map(int))]);
    MEASUREMENTS.with_borrow_mut(|saved| {
        saved[0].key = b"row".to_vec();
        saved[1] = Measurement { kind: 28, key: b"row 1".to_vec(), answer: packed(&[line]) };
    });
    let direct = list(&[240, 80, 0, 1, 1, 1 << 25, 1, 0].map(int));
    let page = open(r#"state gone = []
    ScrollView {
        List(spacing: 0) {
            for i in range(80) key i {
                Text("row \(i)").selectable().fillWidth().frame(height: 40).onDisappear { gone = gone + [i] }
            }
        }
    }.fillWidth().fillHeight()"#, direct.clone());
    let ask = |command: &[Vec<u8>]| crate::page::step(page, Some(&[b"LPS1LPI1".to_vec(), list(command)].concat()), crate::page::Output::Advance);
    let name = |text: &str| wire(&Value::String(text));
    let render = || assert_eq!(ask(&[name("render"), direct.clone(), list(&[])]).state, DONE);
    let send = |command, x, y, event: &[Vec<u8>]| {
        assert_eq!(ask(&[name(command), list(event), int(x), int(y), int(0), int(1), vec![2], int(3), int(0)]).state, DONE);
        render();
    };
    let wheel = |dy| send("pointer", 33, 60, &[int(3), int(33), int(60), int(0), int(dy), int(0), int(0), vec![2], int(0), vec![1]]);
    let copy = || {
        let reply = crate::page::observe(page, Some(&packed(&[name("selectionCopy")])));
        (reply.state == DONE).then(|| text(&mut &read(reply)[..]).to_owned())
    };
    let gone = |row| {
        let rows = read(ask(&[name("read"), int(0)]));
        rows.windows(9).any(|part| part == int(row))
    };
    render();
    send("pointerDown", 33, 60, &[int(0), int(33), int(60), int(2)]);
    send("pointer", 33, 60, &[int(1), int(33), int(60), vec![0], vec![1]]);
    for dy in [0, -1600, 1600] {
        wheel(dy);
        assert_eq!(copy().as_deref(), Some("1"), "after {dy}");
        assert_eq!([0, 1].map(gone), [dy != 0, false], "after {dy}");
    }
    send("pointerDown", 200, 60, &[int(0), int(200), int(60), int(1)]);
    send("pointer", 200, 60, &[int(1), int(200), int(60), vec![0], vec![1]]);
    wheel(-1600);
    assert_eq!(copy(), None);
    assert!(gone(1));
    assert!(loom_bridge_free(page));
}

#[test]
fn accessibility_replacement_clears_copy() {
    let page = double_click("state message = \"old\"\nText(message).selectable().accessibilityAction(\"Change\") { message = \"new\" }", "old");
    letters("new", 3);
    let snapshot = read(loom_page_accessibility(page));
    let revision = u64::from_le_bytes(snapshot[12..20].try_into().unwrap());
    let index = packed(&[int(0)]);
    frame(loom_page_accessibility_action(page, revision, 0, 3, index.as_ptr(), index.len()));
    assert_eq!(copied(page, 240, CONTROL), None);
    assert!(loom_bridge_free(page));
}

#[test]
fn a_new_translation_clears_copy() {
    let page = double_click(r#"Text(tr("Title")).selectable().frame(width: 240, height: 80)"#, "Title");
    let mut table = b"LPI1\x07\x01\0\0\0\x05\0\0\0Title".to_vec();
    table.extend(wire(&Value::String("New")));
    let translation = crate::page::translations(Some(&table));
    assert_eq!(translation.state, DONE);
    let size = list(&[int(0), int(0), wire(&Value::String("New")), int(0), int(240), int(24), int(16), vec![2]]);
    let refresh = packed(&[surface(240), list(&[size]), list(&[]), list(&[]), int(translation.id as i64)]);
    frame(crate::page::refresh_environment(page, Some(&refresh)));
    assert!(loom_bridge_free(translation.id));
    assert_eq!(copied(page, 240, CONTROL), None);
    assert!(loom_bridge_free(page));
}

#[test]
fn a_double_click_takes_one_word_of_a_text_without_spaces() {
    crate::page::interaction::tests::install_field_host();
    let shown = "我们明天去北京";
    let page = double_click(r#"Text("我们明天去北京").selectable()"#, shown);
    assert_eq!(copied(page, 240, CONTROL).as_deref(), Some("我们"));
    assert!(loom_bridge_free(page));
}

struct Shown<'a> {
    source: &'a str,
    text: &'a str,
    is_right_to_left: bool,
    covered: &'a [[i64; 2]],
}

const fn plain(text: &str) -> Shown<'_> {
    Shown { source: text, text, is_right_to_left: false, covered: &[] }
}

fn measured(texts: &[Shown<'_>]) {
    MEASUREMENTS.set(texts.iter().flat_map(|shown| {
        let count = shown.text.encode_utf16().count() as i64;
        let places: Vec<_> = (0..=count).map(|at| int(if shown.is_right_to_left { count - at } else { at } * 8)).collect();
        let row = list(&[int(0), int(2), int(16), list(&places)]);
        let covered: Vec<_> = shown.covered.iter().map(|range| list(&range.map(int))).collect();
        let answers = [
            (0, packed(&[int(count * 8), int(16)])),
            (28, packed(&[row])),
            (30, packed(&[vec![1], wire(&Value::String(shown.text)), list(&[]), list(&covered)])),
        ];
        answers.map(|(kind, answer)| Measurement { kind, key: shown.source.as_bytes().to_vec(), answer })
    }).collect());
}

struct Direct {
    page: u64,
    surface: Vec<u8>,
}

impl Direct {
    fn open(source: &str, texts: &[Shown<'_>]) -> Self {
        measured(texts);
        Self::start(source)
    }

    fn lines(text: &str, lines: [[i64; 2]; 3]) -> Self {
        let mut start = 0;
        let rows: Vec<_> = text.split_inclusive('\n').zip(lines).map(|(line, [x, y])| {
            let letters = line.trim_end().len() as i64;
            let places: Vec<_> = (0..=line.len() as i64).map(|at| int(x + at.min(letters) * 8)).collect();
            let row = list(&[int(start), int(y), int(16), list(&places)]);
            start += line.len() as i64;
            row
        }).collect();
        let answers = [(0, packed(&[int(200), int(72)])), (28, packed(&rows)), (30, packed(&[vec![1], wire(&Value::String(text)), list(&[]), list(&[])]))];
        MEASUREMENTS.set(answers.map(|(kind, answer)| Measurement { kind, key: text.as_bytes().to_vec(), answer }).into());
        Self::start(&format!(r#"VStack(alignment: .leading, spacing: 0) {{ Text({text:?}).selectable().frame(width: 200, height: 72) Spacer() }}.fillWidth().fillHeight()"#))
    }

    fn start(source: &str) -> Self {
        let surface = Self::surface(240, 1);
        let direct = Self { page: open(source, surface.clone()), surface };
        direct.render();
        direct
    }

    fn surface(width: i64, resources: i64) -> Vec<u8> {
        list(&[width, 80, 0, 1, 1, 1 << 25, 1, resources].map(int))
    }

    fn ask(&self, command: &[Vec<u8>]) -> crate::LoomBridgeAnswer {
        crate::page::step(self.page, Some(&[b"LPS1LPI1".to_vec(), list(command)].concat()), crate::page::Output::Advance)
    }

    fn render(&self) {
        assert_eq!(self.ask(&[wire(&Value::String("render")), self.surface.clone(), list(&[])]).state, DONE);
    }

    fn set(&self, slot: i64, value: Value) {
        let change = list(&[int(0), int(slot), wire(&value)]);
        assert_eq!(self.ask(&[wire(&Value::String("send")), int(0), change]).state, DONE);
        self.render();
    }

    fn pointer(&self, command: &str, [x, y]: [i64; 2], flags: u32, event: &[Vec<u8>]) {
        let event = [&[event[0].clone(), int(x), int(y)], &event[1..]].concat();
        let command = [wire(&Value::String(command)), list(&event), int(x), int(y), int(flags.into()), int(1), vec![2], int(3), int(0)];
        assert_eq!(self.ask(&command).state, DONE);
        self.render();
    }

    fn press(&self, at: [i64; 2], clicks: i64, flags: u32) {
        self.pointer("pointerDown", at, flags, &[int(0), int(clicks)]);
    }

    fn drag(&self, from: [i64; 2], to: [i64; 2]) {
        self.press(from, 1, 0);
        self.pointer("pointer", to, 0, &[int(6), int(2)]);
        self.release(to);
    }

    fn release(&self, at: [i64; 2]) {
        self.pointer("pointer", at, 0, &[int(1), vec![0], vec![1]]);
    }

    fn query(&self, question: &[Value]) -> Option<Vec<u8>> {
        let question: Vec<_> = question.iter().map(wire).collect();
        let reply = crate::page::observe(self.page, Some(&packed(&question)));
        (reply.state == DONE).then(|| read(reply))
    }

    fn keys(&self, names: &str) -> Vec<bool> {
        names.chars().map(|name| {
            let taken = self.query(&[Value::String("selectionKey"), Value::Bool(name == '>')]).is_some();
            self.render();
            taken
        }).collect()
    }

    fn copy(&self) -> Option<String> {
        self.query(&[Value::String("selectionCopy")]).map(|reply| text(&mut &reply[..]).to_owned())
    }

    fn pieces(&self) -> Vec<[usize; 4]> {
        let reply = self.query(&[Value::String("selectionCopy")]).unwrap_or_default();
        let mut rest = &reply[..];
        if rest.is_empty() { return Vec::new() }
        text(&mut rest);
        (0..integer(&mut rest)).map(|_| {
            let piece = [integer(&mut rest), integer(&mut rest), integer(&mut rest)];
            let breaks = rest.split_off_first().unwrap();
            [piece[0], piece[1], piece[2], usize::from(*breaks)]
        }).collect()
    }

    fn marks(&self) -> Vec<(u32, u32, usize)> {
        crate::with_page_snapshot(self.page, |s| {
            (0..s.session.instances().len()).filter_map(|at| {
                let element = s.layout.element(at)?;
                let mark = s.layout.marked_text(element)?;
                Some((mark.from, mark.to, s.layout.marked_rects(element).len()))
            }).collect()
        }).unwrap()
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        assert!(loom_bridge_free(self.page));
    }
}

const TWO: &str = r#"VStack(alignment: .leading, spacing: 0) {
    Text("one two").selectable("page").frame(height: 20)
    Text("between").frame(height: 20)
    Text("three four").selectable("page").frame(height: 20)
    Spacer()
}.fillWidth().fillHeight()"#;
const WORDS: [Shown<'static>; 3] = [plain("one two"), plain("between"), plain("three four")];

#[test]
fn a_drag_selects_over_the_texts_that_join_the_page() {
    let page = Direct::open(TWO, &WORDS);
    page.drag([33, 10], [41, 50]);
    assert_eq!(page.copy().as_deref(), Some("two\nthree"));
    assert_eq!(page.pieces().iter().map(|piece| [piece[1], piece[2], piece[3]]).collect::<Vec<_>>(), [[4, 3, 0], [0, 5, 1]]);
    assert_eq!(page.marks(), [(4, 7, 1), (0, 5, 1)]);
    page.drag([41, 50], [33, 10]);
    assert_eq!(page.copy().as_deref(), Some("two\nthree"));
    page.press([57, 50], 1, SHIFT);
    assert_eq!(page.copy().as_deref(), Some(" f"), "the end that was pressed first stays");
    page.release([57, 50]);
    page.press([200, 75], 1, 0);
    assert_eq!((page.copy(), page.marks()), (None, vec![]));
}

#[test]
fn a_page_drops_its_selection_when_another_part_of_the_window_takes_the_keys() {
    let page = Direct::open(TWO, &WORDS);
    let leaves = |place: Vec<u8>| {
        let context = list(&[int(0), int(0), int(0), vec![2]]);
        let input = packed(&[page.surface.clone(), list(&[]), context, list(&[list(&[int(16), place])])]);
        assert_eq!(loom_page_input(page.page, input.as_ptr(), input.len()).state, DONE);
        page.render();
    };
    for _ in 0..2 {
        page.drag([33, 10], [41, 50]);
        leaves(int(-1));
        assert_eq!((page.copy().as_deref(), page.marks().len()), (Some("two\nthree"), 2), "Escape keeps it");
        leaves(vec![0]);
        assert_eq!((page.copy(), page.marks()), (None, vec![]));
        assert!(page.query(&[Value::String("selectionMenu")]).is_none());
        assert_eq!(page.keys("<>"), [false; 2]);
    }
}

#[test]
fn shift_and_an_arrow_take_one_letter_across_the_texts() {
    let page = Direct::open(TWO, &WORDS);
    page.press([41, 10], 2, 0);
    page.release([41, 10]);
    assert_eq!(page.copy().as_deref(), Some("two"));
    assert_eq!(page.keys(">"), [true]);
    assert_eq!(page.copy().as_deref(), Some("two\nt"));
    assert_eq!(page.keys(">"), [true]);
    assert_eq!(page.copy().as_deref(), Some("two\nth"));
    page.keys("<<");
    assert_eq!((page.copy().as_deref(), page.marks()), (Some("two"), vec![(4, 7, 1)]));
    page.keys("<<<");
    assert_eq!(page.copy(), None);
    assert_eq!(page.keys("<<"), [true; 2]);
    assert_eq!(page.copy().as_deref(), Some("e "));
    assert_eq!(page.keys("<<<<<"), [true; 5]);
    assert_eq!(page.copy().as_deref(), Some("one "));
    page.drag([41, 50], [57, 50]);
    page.keys("<<<");
    assert_eq!(page.copy().as_deref(), Some("e"), "past the first letter the other side grows");
    page.keys("<<<<<<");
    assert_eq!(page.copy().as_deref(), Some("wo\nthree"));
    page.press([9, 10], 1, 0);
    page.release([9, 10]);
    assert_eq!(page.keys(">"), [false], "a click alone selects nothing to extend");
}

#[test]
fn an_arrow_follows_the_direction_of_the_line() {
    let shown = Shown { source: "שלום", text: "שלום", is_right_to_left: true, covered: &[] };
    let page = Direct::open(r#"VStack(alignment: .leading, spacing: 0) {
        Text("שלום").selectable("page").frame(height: 20)
        Text("after").selectable("page").frame(height: 20)
        Spacer()
    }.fillWidth().fillHeight()"#, &[shown, plain("after")]);
    page.drag([31, 10], [17, 10]);
    assert_eq!(page.copy().as_deref(), Some("של"));
    page.keys("<");
    assert_eq!(page.copy().as_deref(), Some("שלו"));
    page.keys(">>");
    assert_eq!(page.copy().as_deref(), Some("ש"));
    page.keys("<<<<");
    assert_eq!(page.copy().as_deref(), Some("שלום\na"));
}

#[test]
fn texts_that_do_not_join_the_page_keep_their_own_selection() {
    let page = Direct::open(&TWO.replace(r#"selectable("page")"#, "selectable()"), &WORDS);
    page.drag([33, 10], [41, 50]);
    assert_eq!(page.copy().as_deref(), Some("t"));
    assert_eq!(page.keys("><"), [false; 2]);
    assert_eq!(page.copy().as_deref(), Some("t"));
}

#[test]
fn letters_under_a_closed_spoiler_are_never_copied() {
    for way in ["page", ""] {
        let source = format!(r#"Text("a ||secret|| b").selectable({}).frame(height: 20)"#, if way.is_empty() { String::new() } else { format!("{way:?}") });
        let page = Direct::open(&source, &[Shown { source: "a ||secret|| b", text: "a secret b", is_right_to_left: false, covered: &[[2, 6]] }]);
        page.press([1, 10], 3, 0);
        page.release([1, 10]);
        assert_eq!(page.copy().as_deref(), Some("a  b"), "{way}");
        assert_eq!(page.pieces().iter().map(|piece| [piece[1], piece[2], piece[3]]).collect::<Vec<_>>(), [[0, 2, 0], [8, 2, 0]]);
        let node = crate::with_page_snapshot(page.page, |s| s.session.instances()[0].node.0).unwrap();
        let uncovered = list(&[list(&[list(&[int(node.into()), int(0), vec![0]]), int(0)])]);
        assert_eq!(crate::page::observe(page.page, Some(&packed(&[wire(&Value::String("uncover")), uncovered]))).state, DONE);
        page.render();
        assert_eq!(page.copy().as_deref(), Some("a secret b"), "{way}");
    }
}

#[test]
fn a_joined_selection_stays_while_its_letters_do() {
    let source = r#"state first = "one two"
        state last = "three four"
        VStack(alignment: .leading, spacing: 0) {
            Text(first).selectable("page").frame(height: 20)
            Text(last).selectable("page").frame(height: 20)
            Spacer()
        }.fillWidth().fillHeight()"#;
    let texts = [plain("one two"), plain("eleven two"), plain("three four"), plain("three fours"), plain("tomato")];
    let mut page = Direct::open(source, &texts);
    page.drag([33, 10], [41, 30]);
    assert_eq!(page.copy().as_deref(), Some("two\nthree"));
    page.set(0, Value::String("eleven two"));
    assert_eq!((page.copy().as_deref(), page.marks()), (Some("two\nthree"), vec![(7, 10, 1), (0, 5, 1)]));
    page.set(1, Value::String("three fours"));
    assert_eq!(page.copy().as_deref(), Some("two\nthree"));
    page.keys("><<");
    assert_eq!(page.copy().as_deref(), Some("two\nthre"));
    for (width, resources) in [(200, 1), (200, 2), (240, 3)] {
        page.surface = Direct::surface(width, resources);
        page.render();
        assert_eq!((page.copy().as_deref(), page.marks().len()), (Some("two\nthre"), 2), "{width} {resources}");
    }
    page.set(1, Value::String("tomato"));
    assert_eq!((page.copy(), page.marks()), (None, vec![]));
}

#[test]
fn a_protected_text_offers_nothing_to_copy() {
    for source in [
        TWO.replacen(r#"selectable("page")"#, "selectable(false)", 1),
        TWO.replacen(r#"selectable("page")"#, r#"selectable("never").onLink { emit("link", url) }"#, 1),
        TWO.replacen(r#"selectable("page")"#, r#"selectable("page").preventsCapture()"#, 1),
    ] {
        let page = Direct::open(&source, &WORDS);
        page.drag([1, 10], [49, 10]);
        page.press([41, 10], 2, 0);
        page.release([41, 10]);
        assert_eq!((page.copy(), page.marks()), (None, vec![]), "{source}");
        assert!(page.query(&[Value::String("selectionMenu")]).is_none());
        assert!(page.query(&[Value::String("textMenuAt"), Value::Double(41.), Value::Double(10.)]).is_none());
        assert_eq!(page.keys("<>"), [false; 2]);
        page.drag([41, 50], [1, 5]);
        page.keys("<<<<<<<<");
        assert_eq!(page.copy().as_deref(), Some("three"), "the selection of the next text doesn't reach it");
    }
}

#[test]
fn the_menu_of_a_joined_selection_takes_all_its_texts() {
    let page = Direct::open(TWO, &WORDS);
    page.drag([33, 10], [41, 50]);
    for (at, instance_start, length) in [([41., 10.], 4, 3), ([9., 50.], 0, 5)] {
        let reply = page.query(&[Value::String("textMenuAt"), Value::Double(at[0]), Value::Double(at[1])]).unwrap();
        let mut rest = &reply[4..];
        assert_eq!(rest.split_off_first(), Some(&0));
        assert_eq!(text(&mut rest), "");
        for _ in 0..2 { assert_eq!([integer(&mut rest), integer(&mut rest), integer(&mut rest)], [2, instance_start, length]); }
        assert_eq!(rest.split_off_first(), Some(&4));
        assert_eq!(text(&mut rest), "two\nthree");
    }
}

fn shift_drag(page: &Direct, from: [i64; 2], to: [i64; 2]) {
    page.press(from, 1, SHIFT);
    page.pointer("pointer", to, SHIFT, &[int(6), int(2)]);
    page.release(to);
}

#[test]
fn a_shift_click_after_selecting_a_word_stops_at_the_clicked_letter() {
    for way in ["selectable()", r#"selectable("page")"#] {
        let page = Direct::open(&TWO.replace(r#"selectable("page")"#, way), &WORDS);
        page.press([9, 10], 2, 0);
        page.pointer("pointer", [41, 10], 0, &[int(6), int(2)]);
        page.release([41, 10]);
        assert_eq!(page.copy().as_deref(), Some("one two"));
        page.press([9, 10], 2, 0);
        page.release([9, 10]);
        assert_eq!(page.copy().as_deref(), Some("one"));
        page.press([41, 10], 1, SHIFT);
        page.release([41, 10]);
        assert_eq!(page.copy().as_deref(), Some("one t"), "{way}");
    }
}

#[test]
fn a_shift_drag_extends_the_selection_it_started_from() {
    for (text, first, second) in [("one two", "one", "one two"), ("אב 12 גד", "אב", "אב 12 גד"), ("a🙂b cd e", "a🙂b", "a🙂b cd e")] {
        let source = format!(r#"VStack(alignment: .leading, spacing: 0) {{ Text("{text}").selectable().frame(height: 20) Spacer() }}.fillWidth().fillHeight()"#);
        let page = Direct::open(&source, &[plain(text)]);
        let width = i64::try_from(first.encode_utf16().count()).unwrap() * 8;
        page.drag([1, 10], [width + 1, 10]);
        assert_eq!(page.copy().as_deref(), Some(first), "{text}");
        shift_drag(&page, [width + 9, 10], [200, 70]);
        assert_eq!(page.copy().as_deref(), Some(second), "{text}");
    }
}

#[test]
fn a_shift_drag_keeps_the_first_selection_when_it_turns_back_past_its_start() {
    for (way, turned) in [("selectable()", "one two"), (r#"selectable("page")"#, "one ")] {
        let page = Direct::open(&TWO.replace(r#"selectable("page")"#, way), &WORDS);
        page.drag([33, 10], [56, 10]);
        assert_eq!(page.copy().as_deref(), Some("two"), "{way}");
        page.press([41, 10], 1, SHIFT);
        page.pointer("pointer", [56, 10], SHIFT, &[int(6), int(2)]);
        page.pointer("pointer", [1, 10], SHIFT, &[int(6), int(2)]);
        page.release([1, 10]);
        assert_eq!(page.copy().as_deref(), Some(turned), "{way}");
        page.pointer("pointer", [20, 10], 0, &[int(6), int(2)]);
        assert_eq!(page.copy().as_deref(), Some(turned), "{way}");
    }
}

#[test]
fn shift_clicking_show_more_does_not_select_the_text_beneath_it() {
    let page = Direct::open(r#"
        meta textInteractionOccluder = "more"
        state covered = true
        ZStack(alignment: .topLeading) {
            Text("one two six").selectable().frame(height: 20)
            if covered { Rect().frame(width: 32, height: 20).offset(x: 56).id("more").onTap {} }
        }.fillWidth().fillHeight()
    "#, &[plain("one two six")]);
    page.drag([1, 10], [25, 10]);
    assert_eq!(page.copy().as_deref(), Some("one"));
    for covered in [true, true, false] {
        page.set(0, Value::Bool(covered));
        page.press([87, 10], 1, SHIFT);
        page.release([87, 10]);
        assert_eq!(page.copy().as_deref(), Some(if covered { "one" } else { "one two six" }));
    }
}

#[test]
fn a_shift_click_still_extends_before_and_after_the_selection() {
    let page = Direct::open(r#"VStack(alignment: .leading, spacing: 0) { Text("one two six").selectable().frame(height: 20) Spacer() }.fillWidth().fillHeight()"#, &[plain("one two six")]);
    page.drag([33, 10], [56, 10]);
    for (at, copied) in [([1, 10], "one two"), ([87, 10], "one two six")] {
        page.press(at, 1, SHIFT);
        page.release(at);
        assert_eq!(page.copy().as_deref(), Some(copied));
    }
}

#[test]
fn double_clicking_the_last_letter_or_next_to_punctuation_selects_the_word() {
    for (text, rtl, x, expected) in [
        ("hello world", false, 39, "hello"),
        ("שלום עולם", true, 41, "שלום"),
        ("(hello", false, 9, "hello"),
        ("\"hello world", false, 9, "hello"),
        ("(hello.", false, 9, "hello"),
        ("(a", false, 9, "a"),
        ("(a)", false, 9, "a"),
        ("hello)", false, 1, "hello"),
    ] {
        let source = format!(r#"VStack(alignment: .leading, spacing: 0) {{
            Text({text:?}).selectable("page").frame(height: 20)
            Spacer()
        }}.fillWidth().fillHeight()"#);
        let page = Direct::open(&source, &[Shown { is_right_to_left: rtl, ..plain(text) }]);
        page.press([x, 10], 2, 0);
        page.release([x, 10]);
        assert_eq!(page.copy().as_deref(), Some(expected), "{text}");
    }
}

#[test]
fn a_drag_over_lines_with_their_own_offsets_selects_the_same_both_ways() {
    let page = Direct::lines("Alpha\nBravo\nGamma", [[16, 2], [8, 22], [24, 42]]);
    for [from, to] in [[[33, 10], [47, 50]], [[47, 50], [33, 10]]] {
        page.drag(from, to);
        assert_eq!(page.copy().as_deref(), Some("pha\nBravo\nGam"));
    }
}

#[test]
fn lines_that_overlap_meet_halfway_between_their_middles() {
    let page = Direct::lines("A\nLong second line\nLast", [[0, 4], [0, 8], [0, 44]]);
    for (at, word) in [([2, 13], "A"), ([2, 14], "Long"), ([2, 19], "Long"), ([2, 33], "Long"), ([2, 34], "Last")] {
        page.press(at, 2, 0);
        page.release(at);
        assert_eq!(page.copy().as_deref(), Some(word), "{at:?}");
    }
}

#[test]
fn a_press_beside_a_line_selects_nothing_and_a_drag_there_ends_at_the_line() {
    let page = Direct::lines("Alpha\nBravo\nGamma", [[16, 2], [8, 22], [24, 42]]);
    for at in [[15, 10], [57, 10], [7, 30], [49, 30], [23, 50], [65, 50]] {
        page.press(at, 2, 0);
        page.release(at);
        assert_eq!(page.copy(), None, "{at:?}");
    }
    for (to, copied) in [([190, 30], "Bravo"), ([190, 10], "pha"), ([1, 50], "Bravo\n")] {
        let from = if to[1] == 10 { [33, 10] } else { [9, 30] };
        page.drag(from, to);
        assert_eq!(page.copy().as_deref(), Some(copied), "{to:?}");
    }
}

#[test]
fn a_move_of_two_points_is_still_a_press() {
    let page = Direct::lines("Alpha\nBravo\nGamma", [[16, 2], [8, 22], [24, 42]]);
    for (to, copied) in [([37, 10], None), ([38, 10], Some("p")), ([33, 10], None), ([27, 10], Some("l"))] {
        page.drag([35, 10], to);
        assert_eq!(page.copy().as_deref(), copied, "{to:?}");
    }
}

#[test]
fn a_drag_after_a_double_click_takes_whole_words_over_lines() {
    let page = Direct::lines("one two\nthree four\nfive", [[16, 2], [8, 22], [24, 42]]);
    for (from, to, copied) in [
        ([50, 10], [20, 30], "two\nthree"),
        ([20, 30], [50, 10], "two\nthree"),
        ([18, 10], [190, 10], "one two"),
        ([26, 50], [60, 30], "four\nfive"),
    ] {
        page.press(from, 2, 0);
        page.pointer("pointer", to, 0, &[int(6), int(2)]);
        page.release(to);
        assert_eq!(page.copy().as_deref(), Some(copied), "{from:?} {to:?}");
    }
}
