use super::{Output, host::{self, Asker}, input::{integer, list, number, packet, text}, interaction::{accessibility_action, dispatch, tests::install_field_host}, motion_tests::compiled, queries::query};
use loom_runtime::{
    access::{Allowed, ToldRole::{self, *}},
    host::Effect,
    model::Frame,
    session::Input::{self, Bool, Double, Int, List, Null, Record, Text as Words},
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[path = "field_editing_tests.rs"]
mod field_editing_tests;
#[path = "page_input_tests.rs"]
mod page_input_tests;
#[path = "field_access_tests.rs"]
mod field_access_tests;

static GERMAN: AtomicBool = AtomicBool::new(false);

const PRESS: i64 = 0;
const MENU: i64 = 1;
const MORE: i64 = 2;
const LESS: i64 = 3;
const FOCUS: i64 = 4;
const EDIT: i64 = 5;
const REVEAL: i64 = 6;
const NAMED: i64 = 7;
const RIGHT_TO_LEFT: i64 = 2;
const SPOKEN: i64 = 8;
const SECRET: i64 = 1 << 15;

fn put(out: &mut Vec<u8>, value: &Input<'_>) {
    match *value {
        Null => out.push(0),
        Bool(on) => out.push(1 + u8::from(on)),
        Int(n) => out.extend([&[3][..], &n.to_le_bytes()].concat()),
        Double(n) => out.extend([&[4][..], &n.to_le_bytes()].concat()),
        Words(text) => out.extend([&[5][..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat()),
        List(items) => {
            out.extend([&[6][..], &(items.len() as u32).to_le_bytes()].concat());
            items.iter().for_each(|item| put(out, item));
        }
        _ => out.extend([7, 0, 0, 0, 0]),
    }
}

fn sent(values: &[Input<'_>]) -> Vec<u8> {
    let mut out = b"LPI1".to_vec();
    put(&mut out, &List(values));
    out
}

fn letters(question: &[u8]) -> i64 {
    let text = question.get(21..).and_then(|rest| rest.strip_prefix(&[0, 0, 5])).and_then(|rest| rest.first_chunk());
    text.map_or(1, |&length| u32::from_le_bytes(length).into())
}

fn rules(question: &[u8]) -> Vec<u8> {
    let [x, y, _, height] = [0, 8, 16, 24].map(|at| f64::from_le_bytes(question[at..at + 8].try_into().unwrap()));
    let place = [x + 72., y + (height - 16.) / 2., 40., 16.].map(Double);
    sent(&[List(&[&[Words("rules"), Words("https://example.com/rules")][..], &place].concat())])
}

extern "C" fn native(_: u64, kind: u32, request: u64, _: usize) {
    let question = crate::find::<Vec<u8>>(request).unwrap();
    let reply = match kind {
        host::TEXT => sent(&[Int(8 * letters(&question)), Int(16)]),
        host::PICTURE | host::CONTROL | host::HOSTED_CONTROL => sent(&[Int(40), Int(16)]),
        host::HOSTED_LINKS => rules(&question),
        host::TRANSLATION if GERMAN.load(Relaxed) && **question == *b"VoiceOver.Common.Loading" => "Lädt".into(),
        _ => return,
    };
    assert!(host::answer(request, Some(&reply)));
}

struct Row {
    revision: u64,
    identity: i64,
    part: u32,
    role: u32,
    rights: i64,
    enabled: bool,
    on: Option<bool>,
    selected: Option<bool>,
    frame: Frame,
    range: Vec<f64>,
    label: String,
    value: String,
    help: String,
    names: Vec<String>,
    link: Option<String>,
    focused: bool,
}

impl Row {
    fn read(revision: u64, row: &[Input<'_>]) -> Option<Self> {
        let state = |value| if let Bool(on) = value { Some(on) } else { None };
        let word = |value| Some(text(value)?.to_owned());
        let numbers = |values: &[Input<'_>]| values.iter().map(|&value| number(value)).collect::<Option<Vec<_>>>();
        let [x, y, width, height] = numbers(&row[7..11])?[..] else { return None };
        let names = list(row[15])?.iter().map(|&name| list(name).map_or_else(|| word(name), |pair| word(pair[1])));
        Some(Self {
            revision,
            identity: integer(row[0])?,
            part: integer(row[1])?,
            role: integer(row[2])?,
            rights: integer(row[3])?,
            enabled: state(row[4])?,
            on: state(row[5]),
            selected: state(row[6]),
            frame: Frame { x, y, width, height },
            range: numbers(list(row[11])?)?,
            label: word(row[12])?,
            value: word(row[13])?,
            help: word(row[14])?,
            names: names.collect::<Option<_>>()?,
            link: row.get(16).filter(|_| row.len() == 17).and_then(|&link| word(link)),
            focused: row.len() == 17 && state(row[16]) == Some(true),
        })
    }

    fn has(&self, right: Allowed) -> bool {
        Allowed(self.rights as u32).has(right)
    }

    fn allowed(&self) -> Allowed {
        Allowed(self.rights as u32 & 0x1fe0)
    }
}

struct Reader {
    id: u64,
    size: [f64; 2],
    now: f64,
    flags: i64,
    sensitive: bool,
    slots: Vec<String>,
    events: Vec<String>,
}

impl Reader {
    fn open(source: &str) -> Self {
        Self::with(source, [300., 200.], SPOKEN)
    }

    fn with(source: &str, size: [f64; 2], flags: i64) -> Self {
        Self::opened(source, size, flags, &[])
    }

    fn opened(source: &str, size: [f64; 2], flags: i64, mode: &[Input<'_>]) -> Self {
        install_field_host();
        let document = compiled(source);
        let slots = document.state.iter().map(|slot| slot.name.to_string()).collect();
        let mut reader = Self { id: 0, size, now: 0., flags, sensitive: false, slots, events: Vec::new() };
        let config = sent(&[&[List(&reader.surface()), List(&[]), List(&[]), Record(&[]), Null][..], mode].concat());
        let page = super::open_hosted(Some(&document.encoded().unwrap()), 2, Some(&config), Asker::new(1, native));
        assert_eq!(page.state, crate::DONE);
        reader.id = page.id;
        reader
    }

    fn surface(&self) -> [Input<'static>; 8] {
        [Double(self.size[0]), Double(self.size[1]), Double(self.now), Int(1), Int(1), Int(self.flags), Null, Int(1)]
    }

    fn area(&self) -> [f64; 4] {
        [0., 0., self.size[0], self.size[1]]
    }

    fn rows(&self) -> Vec<Row> {
        let [x, y, width, height] = self.area();
        let answer = super::accessibility_in(self.id, self.sensitive, Frame { x, y, width, height }, &[]);
        assert_eq!(answer.state, crate::DONE);
        let tree = crate::find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        let revision = u64::from_le_bytes(tree[..8].try_into().unwrap());
        let end = 12 + u32::from_le_bytes(tree[8..12].try_into().unwrap()) as usize;
        packet(&tree[12..end], |root| list(root)?.iter().map(|&row| Row::read(revision, list(row)?)).collect()).unwrap()
    }

    fn row(&self, label: &str) -> Row {
        self.rows().into_iter().find(|row| row.label == label).unwrap_or_else(|| panic!("no {label}"))
    }

    fn all<T>(&self, part: impl Fn(Row) -> T) -> Vec<T> {
        self.rows().into_iter().map(part).collect()
    }

    fn labels(&self) -> Vec<String> {
        self.all(|row| row.label)
    }

    fn values(&self) -> Vec<String> {
        self.all(|row| row.value)
    }

    fn names(&self) -> Vec<Vec<String>> {
        self.all(|row| row.names)
    }

    fn on(&self) -> Vec<Option<bool>> {
        self.all(|row| row.on)
    }

    fn focused(&self) -> Vec<String> {
        self.rows().into_iter().filter(|row| row.focused).map(|row| row.label).collect()
    }

    fn edits(&self) -> bool {
        crate::with_page_snapshot(self.id, |shown| shown.layout.focused_field().is_some()).unwrap()
    }

    fn check_roles(&self, roles: &[ToldRole]) {
        assert_eq!(self.all(|row| row.role), roles.iter().map(|&role| role as u32).collect::<Vec<_>>());
    }

    fn perform(&mut self, row: &Row, action: i64, value: Option<f64>) -> bool {
        if action != NAMED {
            return self.send(row, action, value, Words(""));
        }
        let offers: Vec<_> = row.names.iter().map(|name| Words(name)).collect();
        self.send(row, action, value, List(&offers))
    }

    fn write(&mut self, row: &Row, given: &str) -> bool {
        self.send(row, EDIT, None, Words(given))
    }

    fn send(&mut self, row: &Row, action: i64, value: Option<f64>, given: Input<'_>) -> bool {
        let [x, y, width, height] = self.area().map(Double);
        let data = sent(&[Int(row.identity), Bool(self.sensitive), Int(action), value.map_or(Null, Double), given, x, y, width, height, Double(self.now)]);
        let answer = accessibility_action(self.id, row.revision, row.part, 14, Some(&data));
        let done = answer.state == crate::DONE;
        if done {
            assert!(crate::free(answer.id));
            self.hear();
        }
        done
    }

    fn act(&mut self, label: &str, action: i64) -> bool {
        self.perform(&self.row(label), action, None)
    }

    fn give(&mut self, label: &str, action: i64, value: f64) -> bool {
        self.perform(&self.row(label), action, Some(value))
    }

    fn ask(&mut self, command: &[Input<'_>]) {
        let answer = super::step(self.id, Some(&[&b"LPS1"[..], &sent(command)].concat()), Output::Advance);
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
        self.hear();
    }

    fn input(&mut self, events: &[Input<'_>]) {
        let answer = dispatch(self.id, Some(&sent(&[List(&self.surface()), List(&[]), List(&[Int(0); 3]), List(events)])));
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
        self.hear();
    }

    fn set(&mut self, name: &str, value: Input<'_>) {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap() as i64;
        self.now += 1.;
        self.ask(&[Words("send"), Double(self.now), List(&[Int(0), Int(slot), value]), Bool(false)]);
        self.draw();
    }

    fn draw(&mut self) {
        self.ask(&[Words("render"), List(&self.surface()), List(&[])]);
    }

    fn hear(&mut self) {
        let heard: Vec<_> = crate::with_page_snapshot(self.id, |shown| {
            let values = shown.session.values();
            shown.session.effects().iter().filter_map(|effect| match effect {
                Effect::Emit { name, args, .. } => {
                    let args = args.iter().map(|&arg| values.text(arg).unwrap());
                    Some([values.string(*name).unwrap().to_owned()].into_iter().chain(args).collect::<Vec<_>>().join(" "))
                }
                _ => None,
            }).collect()
        }).unwrap();
        self.events.extend(heard);
    }

    fn state(&self, name: &str) -> String {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap();
        crate::with_page_snapshot(self.id, |shown| shown.session.values().text(shown.session.state()[slot]).unwrap()).unwrap()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        crate::free(self.id);
    }
}

#[test]
fn a_row_reads_its_texts_and_hides_decoration() {
    let mut page = Reader::open(r#"
        state on = true
        VStack {
            HStack { Text("Wi-Fi"); Text("Home"); Text("›") }.onTap { emit("open") }
            HStack { Text("Sound"); Toggle(isOn: $on) }.onTap { on = !on }
            Text("hidden").accessibility(role: "none")
            Image("trash").onTap { emit("delete") }.accessibilityLabel("Delete")
        }
    "#);
    assert_eq!(page.labels(), ["Wi-Fi", "Sound", "Delete"]);
    page.check_roles(&[Button, Toggle, Button]);
    assert_eq!(page.rows()[0].value, "Home");
    assert_eq!(page.rows()[1].on, Some(true));
    assert!(page.act("Wi-Fi", PRESS) && page.act("Sound", PRESS));
    assert_eq!(page.events, ["open"]);
    assert_eq!(page.rows()[1].on, Some(false));
}

#[test]
fn a_given_value_is_read_in_words_only() {
    let page = Reader::open(r#"
        state on = true
        VStack {
            Toggle("Wi-Fi", isOn: $on).accessibilityValue(false)
            Toggle("Wi-Fi", isOn: $on).accessibilityValue("Quiet")
            Image("box").checkmark("check").selected(true).accessibility("Agree", value: false)
            HStack { Text("Language"); Text("English") }.onTap { }.accessibilityValue("German ›")
            HStack { Text("Language"); Text("English") }.onTap { }.accessibilityValue(" ")
            Chart(type: .bars, series: [["id": "a", "name": "Joined", "values": [1, 2]]], title: "Members").accessibilityValue("rising")
        }
    "#);
    assert_eq!(page.labels(), ["Wi-Fi", "Wi-Fi", "Agree", "Language", "Language", "Members"]);
    assert_eq!(page.values(), ["", "Quiet", "", "German", "", "rising"]);
    assert_eq!(page.on(), [Some(true), Some(true), Some(true), None, None, None]);
}

#[test]
fn a_part_offers_the_menu_around_it() {
    let mut page = Reader::open(r#"
        state off = false
        state name = ""
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                Text("Song").frame(height: 20)
                Button { Text("Play") }.frame(height: 20).onTap { emit("play") }.onMenu { emit("own") }.disabled(off)
                Segments(titles: ["A", "B"], selected: 0).frame(width: 100, height: 20)
                TextField("Name", text: $name).frame(height: 20)
            }.frame(width: 200, height: 100).onMenu { emit("row", x, y) }
            Text("Outside")
        }
    "#);
    let offering = |page: &Reader| page.rows().into_iter().filter(|row| row.has(Allowed::MENU)).map(|row| row.label).collect::<Vec<_>>();
    assert_eq!(offering(&page), ["Song", "Play", "A", "B"]);
    for label in offering(&page) {
        assert!(page.act(&label, MENU), "{label}");
    }
    assert_eq!(page.events, ["row 100 50", "own", "row 76.5 60", "row 123.5 60"]);
    page.set("off", Bool(true));
    assert_eq!(offering(&page), ["Song", "A", "B"]);
}

#[test]
fn an_empty_menu_is_not_offered_and_still_hides_the_menu_around_it() {
    let page = Reader::open(r#"
        VStack(spacing: 0) {
            Button { Text("Chats") }.frame(height: 20).onTap { emit("chats") }.onMenu {}
            Button { Text("Calls") }.frame(height: 20).onTap { emit("calls") }
        }.onMenu { emit("around") }
    "#);
    assert_eq!(page.all(|row| (row.has(Allowed::MENU), row.label)), [(false, "Chats".to_owned()), (true, "Calls".to_owned())]);
}

#[test]
fn an_empty_tap_shield_does_not_offer_a_press() {
    let mut page = Reader::open(r#"
        VStack {
            HStack { Text("2 selected") }.accessibility("Count", role: "staticText").onTap { }
            HStack { Text("Restricted") }.onTap { }.onMenu { emit("menu") }
            HStack { Text("Open") }.onTap { emit("open") }
            HStack { Text("Explain") }.onTap { }.onAccessibilityPress { emit("explain") }
        }
    "#);
    assert!(!page.row("Count").has(Allowed::PRESS));
    assert!(!page.row("Restricted").has(Allowed::PRESS));
    assert!(page.row("Restricted").has(Allowed::MENU));
    assert!(page.act("Open", PRESS) && page.act("Explain", PRESS));
    assert_eq!(page.events, ["open", "explain"]);
}

#[test]
fn each_row_offers_and_opens_only_its_own_menu() {
    let mut page = Reader::open(r#"
        VStack(spacing: 0) {
            Button { Text("Tap") }.frame(height: 20).onTap { emit("tap") }
            Button { Text("Menu") }.frame(height: 20).onMenu { emit("menu", 1) }
            Button { Text("Both") }.frame(height: 20).onTap { emit("both") }.onMenu { emit("menu", 2) }
            Button { Text("Off") }.frame(height: 20).onTap { emit("off") }.onMenu { emit("menu", 3) }.disabled(true)
            HStack(spacing: 0) {
                Button { Text("Inner") }.frame(width: 50, height: 20).onTap { emit("inner") }.onMenu { emit("menu", 5) }
                Button { Text("Plain") }.frame(width: 50, height: 20).onTap { emit("plain") }
            }.onMenu { emit("menu", 4) }
        }
    "#);
    let rights = page.all(|row| (row.label.clone(), row.has(Allowed::PRESS), row.has(Allowed::MENU)));
    let expected = [("Tap", true, false), ("Menu", true, true), ("Both", true, true), ("Off", false, false), ("Inner", true, true), ("Plain", true, true)];
    assert_eq!(rights, expected.map(|(label, press, menu)| (label.to_owned(), press, menu)));
    for (label, _, menu) in expected {
        assert_eq!(page.act(label, MENU), menu, "{label}");
    }
    assert_eq!(page.events, ["menu 1", "menu 2", "menu 5", "menu 4"]);
}

#[test]
fn a_key_entry_is_described_by_its_given_value() {
    let page = Reader::open(r#"
        state name = "Ann"
        VStack {
            KeyEntry(text: name, selection: [0, 0]).accessibility("Phone", value: "typed")
            KeyEntry(text: name, selection: [0, 0]).accessibility("Phone", value: "", help: "Type it")
        }
    "#);
    assert_eq!(page.all(|row| [row.label, row.value, row.help]), [["Phone", "Ann", "typed"], ["Phone", "Ann", "Type it"]]);
}

#[test]
fn secret_inputs_are_marked() {
    let mut page = Reader::open(r#"
        state code = "12"
        VStack {
            CodeField(count: 4).secretField("secret").accessibilityLabel("Secret code")
            CodeField(count: 4, code: $code).accessibilityLabel("Open code")
            TextField("Password", text: $code).secure()
            TextField("Name", text: $code)
        }
    "#);
    let secret = |page: &Reader| page.all(|row| (row.label, row.value, row.help, row.rights & SECRET != 0))[..5].to_vec();
    let quiet = ["Secret code", "Digit 1 of 4", "Digit 2 of 4", "Digit 3 of 4", "Digit 4 of 4"].map(|label| (label.to_owned(), String::new(), String::new(), true));
    let told = |page: &Reader| page.all(|row| format!("{:?}{:?}", (row.identity, row.part, row.role, row.rights, row.enabled, row.on, row.frame), (row.range, row.label, row.value, row.help, row.names, row.link)));
    for sensitive in [false, true] {
        page.sensitive = sensitive;
        let answers = ["", "12", "1234"].map(|typed| {
            query(page.id, &[Words("secretField"), Words("secret"), Words(typed)]).unwrap();
            let kept = query(page.id, &[Words("secretField"), Words("secret")]).unwrap();
            assert_eq!(kept, [&(typed.len() as u32).to_le_bytes()[..], typed.as_bytes()].concat());
            assert_eq!(secret(&page), quiet, "{sensitive} {}", typed.len());
            assert_eq!(page.values()[5..10], ["12", "1", "2", "", ""]);
            told(&page)
        });
        assert_eq!(answers[0], answers[1], "{sensitive}");
        assert_eq!(answers[0], answers[2], "{sensitive}");
    }
    page.sensitive = true;
    let marked = page.all(|row| row.rights & SECRET != 0);
    assert_eq!(marked, [vec![true; 5], vec![false; 5], vec![true, false]].concat());
    let named = |name| page.row(name).identity;
    let owners = page.all(|row| row.identity);
    assert_eq!(owners[..5], [named("Secret code"); 5]);
    assert_eq!(owners[5..10], [named("Open code"); 5]);
    assert_eq!(page.labels()[10..], ["Password", "Name"]);
}

#[test]
fn a_switch_is_named_by_its_title() {
    let page = Reader::open(r#"
        state on = true
        VStack {
            Toggle("Sounds", isOn: $on)
            Toggle("Sounds", isOn: $on).accessibilityLabel("Chat sounds")
            Text("Alerts").accessibility(role: "switch", value: "0")
        }
    "#);
    assert_eq!(page.labels(), ["Sounds", "Chat sounds", "Alerts"]);
    page.check_roles(&[Toggle; 3]);
    assert_eq!(page.on(), [Some(true), Some(true), Some(false)]);
}

#[test]
fn plain_labels_and_formatted_links() {
    let page = Reader::open(r#"
        VStack {
            Text("  [Hello](url) 👋  ")
            Text("   ")
            Text("[Rules](https://example.com/rules)").markdown()
            Text(spans: [["text": "Help", "link": "https://example.com/help"]])
        }
    "#);
    assert_eq!(page.labels(), ["[Hello](url) 👋", "Rules", "Help"]);
    page.check_roles(&[Text, Link, Link]);
    let links = page.all(|row| row.link);
    assert_eq!(links.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, Some("https://example.com/rules"), Some("https://example.com/help")]);
}

#[test]
fn texts_are_read_without_the_space_around_them() {
    let page = Reader::open(&r#"
        VStack {
            Text("  Zürich<nbsp>")
            Text("<wide>Привет 👋 ")
            Text("[Terms](https://telegram.org/tos) ", markdown: true)
            HStack { Text(" Chat <em>"); Text(" 12 › ") }.onTap { emit("open") }
            Text(" <em> ")
        }
    "#.replace("<nbsp>", "\u{a0}").replace("<wide>", "\u{3000}").replace("<em>", "\u{2003}"));
    assert_eq!(page.labels(), ["Zürich", "Привет 👋", "Terms", "Chat"]);
    page.check_roles(&[Text, Text, Link, Button]);
    let links = page.all(|row| row.link);
    assert_eq!(links.iter().map(Option::as_deref).collect::<Vec<_>>(), [None, None, Some("https://telegram.org/tos"), None]);
    assert_eq!(page.rows()[3].value, "12");
}

#[test]
fn a_row_reads_only_the_selected_page() {
    let mut page = Reader::open(r#"
        state page = 0
        HStack {
            Text("Alerts")
            Pager(selection: $page) {
                for name, i in ["Home", "Work"] key name {
                    Group {
                        VStack {
                            Text(name).accessibilityHelp("Edit \(name)")
                            Toggle(value: i == 1)
                        }
                    }.accessibility(role: "sensitive")
                }
            }
        }.onTap { emit("edit") }
    "#);
    assert_eq!(page.rows()[0].value, "");
    page.sensitive = true;
    for (at, name, help) in [(0, "Home", "Edit Home"), (1, "Work", "Edit Work")] {
        page.set("page", Int(at));
        let row = &page.rows()[0];
        assert_eq!((row.value.as_str(), row.help.as_str(), row.on), (name, help, Some(at == 1)));
    }
}

#[test]
fn a_text_on_another_page_does_not_hide_the_label_of_the_pager() {
    let mut page = Reader::open(r#"
        state page = 0
        Pager(selection: $page) {
            Image("photo")
            Text("Caption")
        }.accessibilityLabel("Photo")
    "#);
    assert_eq!(page.labels(), ["Photo"]);
    page.set("page", Int(1));
    assert_eq!(page.labels(), ["Caption"]);
}

#[test]
fn steps_of_a_slider_add_up_before_the_page_is_read_again() {
    let mut page = Reader::open(r#"
        state volume = 0
        Slider(value: $volume, min: 0, max: 2, step: 1).accessibilityLabel("Volume")
            .onChange { emit("changed", volume) }
    "#);
    let row = page.row("Volume");
    for direction in [MORE, MORE, MORE, LESS] {
        page.perform(&row, direction, None);
    }
    assert_eq!(page.events, ["changed 1", "changed 2", "changed 1"]);
}

#[test]
fn a_slider_can_reach_and_leave_a_maximum_between_steps() {
    let mut page = Reader::open(r#"
        state volume = 90
        Slider(value: $volume, min: 0, max: 100, step: 30).accessibilityLabel("Volume")
            .onChange { emit("changed", volume) }
    "#);
    for direction in [MORE, MORE, LESS] {
        page.act("Volume", direction);
    }
    page.give("Volume", EDIT, 100.);
    assert_eq!(page.events, ["changed 100", "changed 70", "changed 100"]);
}

#[test]
fn writing_back_the_volume_after_a_precise_wheel_does_not_snap_it_to_a_step() {
    let mut page = Reader::open(r#"
        state volume = 0.74
        Slider(value: $volume, step: 0.1, vertical: true).accessibilityLabel("Volume")
            .onChange { emit("changed", volume) }
    "#);
    for level in [0.74, 0.76, 0., 1.] {
        page.set("volume", Double(level));
        let row = page.row("Volume");
        assert_eq!(row.range[0], level);
        for _ in 0..2 {
            page.perform(&row, EDIT, Some(row.range[0]));
            assert!(page.events.is_empty(), "{:?}", page.events);
        }
    }
    assert!(page.give("Volume", EDIT, 0.53));
    assert_eq!(page.events, ["changed 0.5"]);
}

#[test]
fn a_slider_without_a_step_moves_by_a_twentieth_of_its_range() {
    let mut page = Reader::open(r#"
        state volume = 40
        VStack {
            Slider(value: $volume, min: 0, max: 100).accessibilityLabel("Volume")
            Slider(0, min: -100, max: 100).accessibilityLabel("Balance").onChange { emit("balance", newValue) }
        }
    "#);
    for (direction, value) in [(MORE, 45.), (LESS, 40.), (LESS, 35.)] {
        assert!(page.act("Volume", direction));
        assert_eq!(page.row("Volume").range[0], value);
    }
    assert!(page.act("Balance", MORE) && page.act("Balance", LESS));
    assert_eq!(page.events, ["balance 10", "balance -10"]);
}

#[test]
fn a_slider_offers_adjustment_but_not_an_unhandled_press() {
    let mut page = Reader::open(r#"
        state size = 0
        VStack {
            Slider(0, min: 0, max: 1).accessibilityLabel("Volume").onChange { emit("volume", newValue) }
            StepSlider(value: size, steps: ["S", "M", "L"]).accessibilityLabel("Size").onChange { size = newValue }
            Slider(0).accessibilityLabel("Reset").onChange { emit("change") }.onAccessibilityPress { emit("reset") }
            Slider(0).accessibilityLabel("Track").onChange { emit("change") }.onTap { emit("track") }
        }
    "#);
    for label in ["Volume", "Size"] {
        let row = page.row(label);
        assert!(row.has(Allowed::ADJUST) && row.has(Allowed::EDIT), "{label}");
        assert!(!row.has(Allowed::PRESS), "{label}");
    }
    assert!(page.give("Volume", EDIT, 0.5) && page.act("Size", MORE));
    assert_eq!(page.row("Size").value, "M");
    assert!(page.act("Reset", PRESS) && page.act("Track", PRESS));
    assert_eq!(page.events, ["volume 0.5", "reset", "track"]);
}

#[test]
fn a_step_slider_that_cannot_change_only_reads_its_step() {
    let page = Reader::open(r#"StepSlider(value: 1, steps: ["S", "M", "L"]).accessibilityLabel("Size")"#);
    let row = &page.rows()[0];
    assert_eq!((row.label.as_str(), row.value.as_str()), ("Size", "M"));
    assert_eq!(row.allowed(), Allowed::REVEAL);
}

#[test]
fn a_disabled_link_refuses_a_press() {
    let mut page = Reader::open(r#"
        state off = false
        VStack {
            Text("[Rules](https://example.com/rules)").markdown().disabled(off)
        }.onLink { emit("open", url) }
    "#);
    let link = page.row("Rules");
    assert_eq!(link.role, Link as u32);
    assert!(link.has(Allowed::PRESS));
    page.set("off", Bool(true));
    let disabled = page.row("Rules");
    assert_eq!(disabled.role, Link as u32);
    assert!(!disabled.enabled && !disabled.has(Allowed::PRESS));
    assert!(!page.perform(&link, PRESS, None) && !page.perform(&disabled, PRESS, None));
    assert!(page.events.is_empty());
    page.set("off", Bool(false));
    assert!(!page.perform(&disabled, PRESS, None));
    assert!(page.act("Rules", PRESS));
    assert_eq!(page.events, ["open https://example.com/rules"]);
}

#[test]
fn disabled_and_removed_views_refuse_actions() {
    let mut page = Reader::open(r#"
        state shown = true
        VStack {
            Button { Text("Off") }.onTap { emit("off") }.disabled(true)
            if shown { Button { Text("Gone") }.onTap { emit("gone") } }
            Button { Text("Hide") }.onTap { shown = false }
        }
    "#);
    let gone = page.row("Gone");
    assert!(page.act("Hide", PRESS));
    assert!(!page.perform(&gone, PRESS, None));
    assert!(!page.rows()[0].enabled);
    assert!(page.events.is_empty());
}

#[test]
fn named_actions_and_adjustable_views() {
    let mut page = Reader::open(r#"
        state size = 5
        VStack {
            Rect().frame(width: 30, height: 30).accessibility("Brush", value: "\(size)")
                .accessibilityAdjustable(increment: { size = size + 1 }, decrement: { size = size - 1 })
            Text("Song").accessibilityAction(["Previous", "Next"]) { emit("step", action) }
        }
    "#);
    assert!(page.act("Brush", MORE));
    assert_eq!(page.rows()[0].value, "6");
    assert_eq!(page.rows()[1].names, ["Previous", "Next"]);
    assert!(page.give("Song", NAMED, 1.) && !page.give("Song", NAMED, 9.));
    assert_eq!(page.events, ["step 1"]);
}

#[test]
fn movable_rows_offer_the_moves_that_stay_in_their_range() {
    let mut page = Reader::open(r#"
        state rows = ["Fixed", "One", "Two", "Three"]
        VStack(spacing: 0) {
            for row in rows key row { Text(row).moveDisabled(row == "Fixed") }.onMove { emit("move", from, to) }
        }
    "#);
    let offered: [&[&str]; 4] = [&[], &["Move Down"], &["Move Up", "Move Down"], &["Move Up"]];
    assert_eq!(page.names(), offered);
    let two = page.row("Two");
    assert!(page.give("Two", NAMED, 1.));
    assert!(!page.give("Two", NAMED, 1.) && !page.perform(&two, NAMED, Some(1.)));
    assert_eq!(page.events, ["move 2 3"]);
    assert!(page.give("Three", NAMED, 0.));
    assert_eq!(page.events, ["move 2 3", "move 2 1"]);
    assert_eq!(page.labels(), ["Fixed", "Three", "One", "Two"]);
    assert_eq!(page.names(), offered);
}

#[test]
fn a_disabled_row_offers_its_moves_too() {
    let mut page = Reader::open(r#"
        state rows = ["One", "Two"]
        VStack(spacing: 0) {
            for row in rows key row { Text(row).disabled(row == "One") }.onMove { emit("move", from, to) }
        }
    "#);
    assert_eq!(page.names(), [["Move Down"], ["Move Up"]]);
    assert!(page.give("One", NAMED, 0.));
    assert_eq!(page.events, ["move 0 1"]);
}

const FOLDERS: &str = r#"
    state off = false
    VStack {
        Segments(titles: ["All", "Personal", "Work", "Channels", "Bots", "Unread"], selected: 0, fit: true).disabled(off).onChange { emit("tab", newValue) }.onTap { emit("tap") }
    }.frame(width: 200).accessibility("Folders", role: "tabGroup")
"#;

#[test]
fn a_tab_group_reads_its_tabs_and_picks_one_outside_the_strip() {
    let mut page = Reader::open(FOLDERS);
    let rows = page.rows();
    assert_eq!(page.labels(), ["Folders", "All", "Personal", "Work", "Channels", "Bots", "Unread"]);
    page.check_roles(&[TabGroup, RadioButton, RadioButton, RadioButton, RadioButton, RadioButton, RadioButton]);
    assert_eq!(rows[0].value, "");
    let (strip, last) = (rows[0].frame, rows[6].frame);
    assert!(last.width == 0. || last.x >= strip.x + strip.width, "{last:?} is in {strip:?}");
    assert!(page.act("Unread", PRESS));
    assert_eq!(page.events, ["tab 5", "tap"]);
    assert!(page.act("All", PRESS));
    assert_eq!(page.events, ["tab 5", "tap", "tap"]);
    page.set("off", Bool(true));
    assert!(!page.act("Unread", PRESS));
    assert_eq!(page.events, ["tab 5", "tap", "tap"]);
}

#[test]
fn a_reader_scrolls_the_strip_to_the_tab() {
    for flags in [SPOKEN, SPOKEN | RIGHT_TO_LEFT] {
        let mut page = Reader::with(FOLDERS, [300., 200.], flags);
        let strip = page.rows()[0].frame;
        for label in ["Unread", "All"] {
            assert!(page.act(label, REVEAL));
            page.draw();
            let tab = page.row(label).frame;
            assert!(tab.width > 0. && tab.x >= strip.x - 0.5 && tab.x + tab.width <= strip.x + strip.width + 0.5, "{label} {flags} {tab:?} {strip:?}");
            assert!(tab.y >= strip.y - 0.5 && tab.y + tab.height <= strip.y + strip.height + 0.5, "{label} {flags} {tab:?} {strip:?}");
        }
    }
}

#[test]
fn named_segments_are_a_radio_group_with_the_selected_title() {
    let mut page = Reader::open(r#"
        state tab = 1
        Segments(titles: ["A", "B", "C"], binding: $tab).frame(width: 300, height: 40).accessibilityLabel("Tabs")
    "#);
    page.check_roles(&[RadioGroup, RadioButton, RadioButton, RadioButton]);
    assert_eq!(page.labels(), ["Tabs", "A", "B", "C"]);
    assert_eq!(page.rows()[0].value, "B");
    let mut parts = page.all(|row| row.part);
    parts.sort();
    assert_eq!(parts, [0, 1, 2, 3]);
    assert!(!page.act("Tabs", PRESS));
    assert_eq!(page.state("tab"), "1");
    assert!(page.act("C", PRESS));
    assert_eq!(page.on(), [None, Some(false), Some(false), Some(true)]);
    assert_eq!(page.rows()[0].value, "C");
}

#[test]
fn a_menu_on_a_segment_opens_for_that_segment() {
    let mut page = Reader::with(r#"
        VStack(spacing: 0) {
            Segments(titles: ["All", "Missed", "Outgoing"], selected: 0).frame(width: 300, height: 100)
                .onMenu { emit("calls", segment, x, y, rootX, rootY) }
            Segments(titles: ["Day", "Auto", "Night"], selected: 0).frame(width: 300, height: 100).layoutDirection(.leftToRight)
                .onMenu { emit("theme", segment, x, y, rootX, rootY) }
        }
    "#, [300., 200.], SPOKEN | RIGHT_TO_LEFT);
    for label in page.labels() {
        if page.row(&label).has(Allowed::MENU) {
            assert!(page.act(&label, MENU));
        }
    }
    assert_eq!(page.events, [
        "calls 0 248 50 248 50", "calls 1 150 50 150 50", "calls 2 52 50 52 50",
        "theme 0 52 50 52 150", "theme 1 150 50 150 150", "theme 2 248 50 248 150",
    ]);
}

#[test]
fn a_menu_on_another_view_reports_its_middle_and_no_segment() {
    let mut page = Reader::open(r#"
        VStack(spacing: 0) {
            Rect().frame(width: 300, height: 120)
            Rect().frame(width: 300, height: 80).accessibility("Photo", role: "button").onMenu { emit("menu", segment, x, y, rootX, rootY) }
        }
    "#);
    assert!(page.act("Photo", MENU));
    assert_eq!(page.events, ["menu -1 150 40 150 160"]);
}

#[test]
fn a_reader_scrolls_to_the_view() {
    let mut page = Reader::open(r#"
        ScrollView { VStack { Rect().frame(width: 10, height: 500); Text("Row").frame(width: 80, height: 40); Rect().frame(width: 10, height: 500) } }
    "#);
    assert!(page.act("Row", REVEAL));
    let frame = page.row("Row").frame;
    assert_eq!((frame.width, frame.height), (80., 40.));
    assert!(frame.x >= 0. && frame.y >= 0. && frame.x + frame.width <= 300. && frame.y + frame.height <= 200.);
}

#[test]
fn a_reader_keeps_the_view_inside_the_content_insets() {
    let mut page = Reader::open(r#"
        ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \(i)").frame(width: 80, height: i == 15 ? 120 : 40) } } }.contentInsets(top: 60, bottom: 50).fillWidth().fillHeight()
    "#);
    let top = |page: &Reader, label| page.row(label).frame.y;
    let bottom = |page: &Reader, label| { let frame = page.row(label).frame; frame.y + frame.height };
    assert!(page.act("Row 10", REVEAL));
    assert_eq!(bottom(&page, "Row 10"), 150.);
    assert!(page.act("Row 9", REVEAL));
    assert_eq!(bottom(&page, "Row 10"), 150.);
    for label in ["Row 3", "Row 15", "Row 0"] {
        assert!(page.act(label, REVEAL));
        assert_eq!(top(&page, label), 60., "{label}");
    }
    assert!(page.act("Row 19", REVEAL));
    assert_eq!(bottom(&page, "Row 19"), 150.);
}

#[test]
fn a_reader_moves_a_scaled_scroll_view_by_its_own_points() {
    let mut page = Reader::open(r#"
        ZStack { ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \(i)").frame(width: 80, height: 20) } } }.contentInsets(bottom: 50).frame(width: 100, height: 100).scale(2) }.fillWidth().fillHeight()
    "#);
    assert!(page.act("Row 10", REVEAL));
    let frame = page.row("Row 10").frame;
    assert!((frame.y + frame.height - 100.).abs() <= 0.01, "{frame:?}");
}

#[test]
fn a_reader_uses_the_whole_view_when_the_content_insets_leave_no_room() {
    let mut page = Reader::open(r#"
        ScrollView { VStack(spacing: 0) { for i in range(20) { Text("Row \(i)").frame(width: 80, height: 40) } } }.contentInsets(top: 220).fillWidth().fillHeight()
    "#);
    assert!(page.act("Row 0", REVEAL));
    let frame = page.row("Row 0").frame;
    assert_eq!(frame.y + frame.height, 200.);
}

#[test]
fn busy_controls_report_only_available_actions() {
    let mut page = Reader::open(r#"
        state waiting = true
        state tab = 0
        VStack {
            VStack {
                Button("Send").onTap { emit("sent") }.accessibilityAction("Later") { emit("later") }
                Segments(titles: ["Day", "Night"], binding: $tab)
            }.busy(waiting)
            Button("Stop").onTap { waiting = false }
        }
    "#);
    assert_eq!(page.labels(), ["Send", "Day", "Night", "Stop"]);
    for row in &page.rows()[..3] {
        assert!(!row.enabled && row.names.is_empty(), "{}", row.label);
        assert_eq!(row.allowed(), Allowed::default(), "{}", row.label);
    }
    assert!(!page.act("Send", PRESS));
    assert!(page.events.is_empty());
    assert!(page.act("Stop", PRESS));
    let ready = page.rows();
    assert_eq!(ready[0].names, ["Later"]);
    assert!(ready[..3].iter().all(|row| row.enabled && row.has(Allowed::PRESS)));
    assert!(page.act("Send", PRESS));
    assert_eq!(page.events, ["sent"]);
}

#[test]
fn a_static_text_reads_its_value_after_its_label() {
    let page = Reader::open(r#"
        VStack {
            HStack { Text("Total"); Text("$5") }.accessibility(role: "staticText")
            Text("$7").accessibility("Balance", role: "staticTextValue")
            Text("$9").accessibility(role: "staticTextValue")
            Text("Plain")
        }
    "#);
    assert_eq!(page.labels(), ["Total, $5", "Balance, $7", "$9", "Plain"]);
    page.check_roles(&[Text; 4]);
}

#[test]
fn controls_with_the_same_name_are_read_with_the_text_before_them() {
    let page = Reader::open(r#"
        VStack {
            Text("SOUND")
            Text("Edit").onTap { emit("sound") }
            Text("Photos")
            Text("Edit").onTap { emit("photos") }
            Text("Finish")
            Text("Done").onTap { emit("done") }
        }
    "#);
    assert_eq!(page.labels(), ["SOUND", "Sound, Edit", "Photos", "Photos, Edit", "Finish", "Done"]);
}

#[test]
fn hiding_the_heading_updates_only_the_button_it_named() {
    let mut page = Reader::with(r#"
        state hasHeading = true
        VStack {
            Text("FILES").hidden(!hasHeading)
            Button { Text("Open") }
            Button { Text("Open") }
            Text("Preview").hidden(!hasHeading)
            Button { Text("Close") }
        }
    "#, [160., 180.], SPOKEN);
    let buttons = |page: &Reader| page.rows().into_iter().filter(|row| row.role == Button as u32).map(|row| row.label).collect::<Vec<_>>();
    assert_eq!(buttons(&page), ["Files, Open", "Open", "Close"]);
    page.set("hasHeading", Bool(false));
    assert_eq!(buttons(&page), ["Open", "Open", "Close"]);
}

#[test]
fn a_tappable_image_stays_reachable_in_a_container_with_a_label() {
    let page = Reader::open(r#"
        VStack {
            HStack { VStack { Image("trash").frame(width: 20, height: 20).onTap { emit("delete") } } }.accessibilityLabel("Toolbar")
            HStack { Image("trash").frame(width: 20, height: 20) }.accessibilityLabel("Logo")
        }
    "#);
    page.check_roles(&[Button, Group]);
    assert_eq!(page.rows()[1].label, "Logo");
    assert!(page.rows()[0].has(Allowed::PRESS));
}

#[test]
fn an_adjustable_view_of_any_kind_is_a_slider() {
    let page = Reader::open(r#"
        VStack {
            Progress(0.5).accessibilityLabel("Level").accessibilityAdjustable(increment: { emit("up") }, decrement: { emit("down") })
            Progress(0.5).accessibilityLabel("Loading")
        }
    "#);
    page.check_roles(&[Slider, Progress]);
}

#[test]
fn an_adjustable_text_is_a_slider_and_a_view_with_only_a_label_is_read() {
    let page = Reader::open(r#"
        VStack {
            Text("Speed").accessibility("Speed", value: "50%").accessibilityAdjustable(increment: { emit("up") }, decrement: { emit("down") })
            Rect().frame(width: 40, height: 8).accessibilityLabel("Progress").accessibilityValue("Step 2 of 4")
            VStack { Text("Anna") }.accessibilityLabel("Contact")
            VStack { TimePicker(time: ["hours": 9, "minutes": 30]) }.accessibilityLabel("Alarm")
        }
    "#);
    let rows = page.rows();
    assert_eq!(rows[..3].iter().map(|row| row.role).collect::<Vec<_>>(), [Slider as u32, Group as u32, Text as u32]);
    assert_eq!(page.labels()[..3], ["Speed", "Progress", "Anna"]);
    assert_eq!(page.values()[..2], ["50%", "Step 2 of 4"]);
    assert!(rows[0].has(Allowed::ADJUST) && rows.len() > 3);
    assert!(rows.iter().all(|row| row.label != "Alarm" && row.label != "Contact"));
}

#[test]
fn a_sensitive_text_stays_out_of_the_row_around_it() {
    let page = Reader::open(r#"
        VStack {
            HStack { Text("Code"); Text("1234").accessibility(role: "sensitive") }.onTap { emit("copy") }
            HStack { Text("Phone"); VStack { Text("5678") }.accessibility(role: "sensitive") }.onTap { emit("call") }
        }
    "#);
    assert_eq!(page.labels(), ["Code", "Phone"]);
    assert_eq!(page.values(), ["", ""]);
}

#[test]
fn the_reader_reports_tabs_as_selected_instead_of_checked() {
    let mut page = Reader::open(r#"
        state page = 0
        HStack {
            ZStack { Text("All") }.accessibility("All", role: "tab", value: page == 0).onTap { page = 0 }
            ZStack { Text("News") }.accessibility("News", role: "tab", value: page == 1).onTap { page = 1 }
        }
    "#);
    assert_eq!(page.labels(), ["All", "News"]);
    assert_eq!(page.all(|row| row.role), [18, 18]);
    assert_eq!(page.on(), [None, None]);
    assert_eq!(page.all(|row| row.selected), [Some(true), Some(false)]);
    assert!(page.act("News", PRESS));
    assert_eq!(page.all(|row| row.selected), [Some(false), Some(true)]);
}

#[test]
fn a_text_with_a_state_role_reports_its_state() {
    let page = Reader::open(r#"
        VStack {
            Text("Day").accessibility(role: "radioButton", value: true)
            Text("Night").accessibility(role: "radio", value: 0)
            Text("Sound").onTap { }.accessibility("Mute", role: "checkBox", value: 1)
            Text("Speed").accessibility(value: "Fast")
        }
    "#);
    assert_eq!(page.labels(), ["Day", "Night", "Mute", "Speed, Fast"]);
    page.check_roles(&[RadioButton, RadioButton, CheckBox, Text]);
    assert_eq!(page.on(), [Some(true), Some(false), Some(true), None]);
    assert_eq!(page.values(), ["", "", "", ""]);
}

#[test]
fn an_action_that_took_the_place_of_another_does_not_run_for_it() {
    let mut page = Reader::open(r#"
        state names = ["Read", "Delete"]
        Text("Message").accessibilityAction(names) { emit("message", names[action]); names = ["Delete"] }
    "#);
    let row = page.row("Message");
    assert!(page.perform(&row, NAMED, Some(0.)) && !page.perform(&row, NAMED, Some(0.)));
    assert_eq!(page.events, ["message Read"]);
    assert!(page.give("Message", NAMED, 0.));
    assert_eq!(page.events, ["message Read", "message Delete"]);
}

#[test]
fn an_action_without_a_name_is_not_offered() {
    let mut page = Reader::open(r#"
        VStack {
            Text("Message").accessibilityAction(["Reply", "", "Delete"]) { emit("message", action) }
            Text("Date").accessibilityAction("") { emit("date") }
        }
    "#);
    assert_eq!(page.names(), [vec!["Reply", "Delete"], vec![]]);
    let row = page.row("Message");
    let done = [0., 1., 2.].map(|index| page.perform(&row, NAMED, Some(index)));
    assert_eq!(done, [true, true, false]);
    assert_eq!(page.events, ["message 0", "message 2"]);
}

#[test]
fn a_pager_does_not_offer_or_edit_an_inactive_field() {
    let mut page = Reader::open(r#"
        state page = 0
        state name = "Ann"
        Pager(selection: $page) {
            VStack { TextField("First", text: $name) }
            VStack { TextField("Second") }
        }
    "#);
    assert_eq!(page.labels(), ["First"]);
    let first = page.row("First");
    page.set("page", Int(1));
    assert_eq!(page.labels(), ["Second"]);
    assert!(!page.perform(&first, FOCUS, None) && !page.edits());
    assert!(page.act("Second", FOCUS) && page.edits());
    assert!(!page.write(&first, "Bob"));
    assert_eq!(page.focused(), ["Second"]);
    page.set("page", Int(0));
    assert_eq!(page.rows()[0].value, "Ann");
}

#[test]
fn controls_report_and_take_values() {
    let mut page = Reader::open(r#"
        state volume = 40
        state name = "Ann"
        state secret = "pass"
        VStack {
            Slider(value: $volume, min: 0, max: 100, step: 10).accessibilityLabel("Volume")
            TextField("Name", text: $name)
            TextField("Password", text: $secret).secure()
        }
    "#);
    assert!(page.act("Volume", MORE));
    assert_eq!(page.rows()[0].range[0], 50.);
    assert!(page.give("Volume", EDIT, 500.));
    assert_eq!(page.rows()[0].range[0], 100.);
    assert!(page.write(&page.row("Name"), "Bob"));
    let rows = page.rows();
    assert_eq!(rows[1].value, "Bob");
    assert!(rows[1].focused);
    assert_eq!((rows[2].role, rows[2].value.as_str()), (Secret as u32, ""));
    assert!(!rows[2].has(Allowed::EDIT) && !page.write(&rows[2], "open"));
    assert_eq!(page.state("secret"), "pass");
}

#[test]
fn a_strip_names_its_moves_earlier_and_later_before_its_other_actions() {
    let mut page = Reader::open(r#"
        HStack(spacing: 0) {
            for chip in ["One", "Two"] key chip {
                Text(chip).frame(width: 100, height: 40).accessibilityAction("Open") { emit("open", chip) }
            }.onMove { emit("move", from, to) }
        }
    "#);
    let moves = [["Move Later", "Open"], ["Move Earlier", "Open"]];
    assert_eq!(page.names(), moves);
    assert!(page.give("Two", NAMED, 1.) && page.give("Two", NAMED, 0.));
    assert_eq!(page.events, ["open Two", "move 1 0"]);
    assert_eq!(page.labels(), ["Two", "One"]);
    page.input(&[List(&[Int(0), Int(100), Int(100), Int(1)])]);
    assert_eq!(page.names(), [["Open"], ["Open"]]);
    page.input(&[List(&[Int(1), Int(100), Int(100), Null, Bool(false)])]);
    assert_eq!(page.names(), moves);
}

#[test]
fn a_move_stops_at_a_fixed_row_that_is_not_built_yet() {
    let mut page = Reader::open(r#"
        state fixed = -1
        ScrollView {
            List(spacing: 0) {
                for row in range(100) key row { Text("\(row)").frame(width: 300, height: 40).moveDisabled(row == fixed) }.onMove { emit("move", from, to) }
            }
        }
    "#);
    let built = page.rows().len();
    assert!(built < 100);
    page.set("fixed", Int(built as i64));
    let last = (built - 1).to_string();
    page.give(&last, NAMED, 1.);
    assert!(page.events.is_empty());
    assert!(page.give(&last, NAMED, 0.));
    assert_eq!(page.events, [format!("move {} {}", built - 1, built - 2)]);
}

#[test]
fn disabled_and_removed_segments_refuse_a_menu() {
    let mut page = Reader::open(r#"
        state titles = ["All", "Missed"]
        state off = false
        Segments(titles: titles, selected: 0).disabled(off).onMenu { emit("menu", segment) }
    "#);
    let rows = page.rows();
    page.set("titles", List(&[Words("All")]));
    let done = rows.into_iter().map(|row| {
        let revision = page.rows()[0].revision;
        page.perform(&Row { revision, ..row }, MENU, None)
    }).collect::<Vec<_>>();
    assert_eq!(done, [true, false]);
    assert_eq!(page.events, ["menu 0"]);
    page.set("off", Bool(true));
    assert_eq!(page.all(|row| row.allowed()), [Allowed::REVEAL]);
    assert!(!page.act("All", MENU));
    assert_eq!(page.events, ["menu 0"]);
}

#[test]
fn tab_keeps_the_field_inside_the_content_insets() {
    let mut page = Reader::open(r#"
        ScrollView { VStack(spacing: 0) { TextField("First").frame(height: 40); Rect().frame(width: 10, height: 300); TextField("Last").frame(height: 40); Rect().frame(width: 10, height: 300) } }.contentInsets(bottom: 50).fillWidth().fillHeight()
    "#);
    for _ in 0..2 {
        page.input(&[List(&[Int(5), Bool(true)]), List(&[Int(19)])]);
    }
    assert_eq!(page.focused(), ["Last"]);
    let frame = page.row("Last").frame;
    assert_eq!(frame.y + frame.height, 142.);
}

#[test]
fn a_reader_shows_a_link_inside_the_content_insets() {
    let mut page = Reader::open(r#"
        ScrollView { VStack(spacing: 0) { Text(spans: [["text": "Read the "], ["text": "rules", "link": "https://example.com/rules"]]).frame(width: 300, height: 200); Rect().frame(width: 10, height: 500) } }.contentInsets(top: 130).fillWidth().fillHeight()
    "#);
    assert_eq!(page.row("rules").frame, Frame::default());
    assert!(page.act("rules", REVEAL));
    let link = page.row("rules").frame;
    assert!((link.y + link.height - 200.).abs() < 0.01, "{link:?}");
}

#[test]
fn a_reader_shows_a_hosted_link_below_the_fold_of_a_caption() {
    let mut page = Reader::open(r#"
        ScrollView { VStack(spacing: 0) {
            Text(spans: [["host": "caption", "gen": 1, "text": "Read the rules"]]).frame(width: 300, height: 600)
            Text("End").frame(width: 300, height: 60)
        } }.fillWidth().fillHeight()
    "#);
    assert_eq!(page.row("rules").frame, Frame::default());
    for _ in 0..2 {
        assert!(page.act("rules", REVEAL));
        let link = page.row("rules").frame;
        assert_eq!(link.height, 16., "{link:?}");
        assert!(link.y >= 0. && link.y + link.height <= 200.);
    }
    assert!(page.act("End", REVEAL));
    assert_eq!(page.row("rules").frame, Frame::default());
    assert!(page.act("rules", REVEAL));
    assert_eq!(page.row("rules").frame.height, 16.);
}

#[test]
fn a_secret_field_keeps_its_text() {
    let mut page = Reader::with(r#"VStack { TextField("Password").secretField("password").frame(width: 200, height: 40) }"#, [200., 100.], SPOKEN);
    assert_eq!(query(page.id, &[Words("secretField"), Words("password"), Words("hunter")]).unwrap(), [1]);
    page.sensitive = true;
    assert!(page.act("Password", FOCUS) && page.edits());
    let rows = page.rows();
    assert_eq!((rows[0].role, rows[0].value.as_str(), rows[0].focused), (Secret as u32, "", true));
    assert!(query(page.id, &[Words("secretField"), Words("password")]).unwrap().ends_with(b"hunter"));
}

#[test]
fn a_busy_control_is_read_as_loading() {
    let mut page = Reader::opened(r#"
        state waiting = true
        state on = true
        state level = 0.5
        state name = "Ann"
        VStack {
            VStack {
                Button("Send").onTap { }.busy(waiting)
                HStack { Text("Members") }.onTap { }.accessibility(label: "Members", value: "3")
                Toggle(isOn: $on).accessibilityLabel("Sound")
                Slider(value: $level).accessibilityLabel("Volume")
                Slider(value: $level).accessibility("Level", value: "half").busy(waiting)
                TextField("Name", text: $name).onTap { }
                Text("Plain")
            }.busy(waiting)
            Button("Stop").onTap { waiting = false }
        }
    "#, [300., 200.], SPOKEN, &[Bool(false), Words("translations")]);
    let said = |page: &Reader| page.all(|row| format!("{}: {}", row.label, row.value));
    assert_eq!(said(&page), ["Send: Loading", "Members: 3, Loading", "Sound: ", "Volume: ", "Level: half, Loading", "Name: Ann", "Plain: ", "Stop: "]);
    GERMAN.store(true, Relaxed);
    assert_eq!(said(&page)[..2], ["Send: Lädt", "Members: 3, Lädt"]);
    assert!(page.act("Stop", PRESS));
    assert_eq!(said(&page), ["Send: ", "Members: 3", "Sound: ", "Volume: ", "Level: half", "Name: Ann", "Plain: ", "Stop: "]);
}

#[test]
fn sensitive_labels_and_values_follow_the_reader_even_inside_a_control() {
    let mut page = Reader::open(r#"
        state on = true
        VStack {
            HStack { Text("Code"); Text("amber leaf").accessibility(role: "sensitive") }.onTap { emit("copy") }
            Toggle(isOn: $on) { Text("river stone").accessibility(role: "sensitive") }
        }
    "#);
    assert_eq!(page.labels(), ["Code", ""]);
    assert_eq!(page.values(), ["", ""]);
    page.sensitive = true;
    assert_eq!(page.labels(), ["Code", "river stone"]);
    assert_eq!(page.values(), ["amber leaf", ""]);
}

#[test]
fn focus_does_not_expose_a_sensitive_button() {
    let mut page = Reader::open(r#"
        HStack {
            Text("Phrase")
            HStack { Button { Text("amber leaf") }.onTap { emit("copy") }.id("copy") }.accessibility(role: "sensitive")
        }.onTap { emit("open") }
    "#);
    for _ in 0..2 {
        page.input(&[List(&[Int(5), Bool(true)]), List(&[Int(19)])]);
    }
    assert_eq!(page.labels(), ["Phrase"]);
    assert_eq!(page.values(), [""]);
    page.sensitive = true;
    assert_eq!(page.focused(), ["amber leaf"]);
    let button = loom_runtime::identity::InstanceId(page.row("amber leaf").identity as u64);
    let id = crate::with_page_snapshot(page.id, |shown| {
        let index = shown.layout.mounted_instance(button).unwrap();
        shown.layout.id(shown.session, shown.layout.element(index as usize).unwrap())
    }).unwrap();
    assert_eq!(id, "copy");
    assert_eq!(page.labels(), ["Phrase", "amber leaf"]);
    assert_eq!(page.values(), ["amber leaf", ""]);
}

#[test]
fn a_reader_can_tell_the_two_ends_of_a_time_range_apart() {
    let mut page = Reader::open(r#"
        state both = true
        state start = ["hours": 9, "minutes": 5]
        state end = ["hours": 9, "minutes": 5]
        HStack {
            TimePicker(time: start).frame(width: 115, height: 30).accessibility("From").onChange { start = newValue }
            if both {
                TimePicker(time: end).frame(width: 115, height: 30).accessibility("To").onChange { end = newValue }
            }
        }
    "#);
    let fields = |page: &Reader| page.rows().into_iter().filter(|row| row.role == Slider as u32).map(|row| row.label).collect::<Vec<_>>();
    for _ in 0..2 {
        assert_eq!(fields(&page), ["From, Hours", "From, Minutes", "To, Hours", "To, Minutes"]);
        assert!(page.act("To, Minutes", MORE));
    }
    assert_eq!(page.row("To, Minutes").value, "7");
    assert_eq!(page.row("From, Minutes").value, "5");
    page.set("both", Bool(false));
    assert_eq!(fields(&page), ["Hours", "Minutes"]);
    page.set("both", Bool(true));
    assert_eq!(page.row("To, Minutes").value, "7");
}

#[test]
fn a_reader_focuses_either_part_of_a_time_picker() {
    let mut page = Reader::with(r#"TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 200, height: 40)"#, [200., 60.], SPOKEN);
    for part in [2, 1, 2] {
        let field = page.rows().into_iter().find(|row| row.part == part).unwrap();
        assert!(page.perform(&field, FOCUS, None));
        page.draw();
        assert_eq!(page.rows().iter().find(|row| row.focused).map(|row| row.part), Some(part));
    }
}

#[test]
fn a_scroll_bar_takes_back_the_value_it_tells_without_moving() {
    let axes = [
        r#"ScrollView { VStack(spacing: 0) { for i in range(150) { Text("Row \(i)").frame(width: 80, height: 70) } } }.fillWidth().fillHeight()"#,
        r#"ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(150) { Text("Row \(i)").frame(width: 70, height: 40) } } }.fillWidth().fillHeight()"#,
    ];
    for source in axes {
        let mut reader = Reader::with(source, [320., 480.], SPOKEN);
        let bar = |reader: &Reader| reader.rows().into_iter().find(|row| row.part == u32::MAX).unwrap();
        let offset = |reader: &Reader| crate::with_page_snapshot(reader.id, |shown| {
            let node = shown.access.iter().find_map(|node| node.scroll_bar(shown.layout)).unwrap();
            node.value
        }).unwrap();
        for percent in [0., 100., 5., 33., 0.] {
            let row = bar(&reader);
            assert!(reader.perform(&row, EDIT, Some(percent)));
            reader.now += 5.;
                reader.draw();
            for step in [2, 2, 3] {
                let row = bar(&reader);
                assert!(reader.perform(&row, step, None));
                reader.now += 5.;
                reader.draw();
                let before = offset(&reader);
                let row = bar(&reader);
                assert!(reader.perform(&row, EDIT, Some(row.range[0])));
                reader.now += 5.;
                reader.draw();
                assert!((offset(&reader) - before).abs() < 0.01, "{percent} {step}: {before} {}", offset(&reader));
            }
        }
        for (near, told, end) in [(99.8, 99., 100.), (0.2, 1., 0.)] {
            let row = bar(&reader);
            assert!(reader.perform(&row, EDIT, Some(near)));
            reader.now += 5.;
            reader.draw();
            assert_eq!(bar(&reader).range[0], told);
            let row = bar(&reader);
            assert!(reader.perform(&row, EDIT, Some(end)));
            reader.now += 5.;
            reader.draw();
            assert_eq!(bar(&reader).range[0], end);
        }
    }
}

#[test]
fn a_still_page_shows_its_view_but_keeps_no_size_and_does_nothing() {
    let source = "meta widthState = \"wide\"\nstate wide = 0\nstate n = 1\nText(\"\\(n) \\(wide)\").onTap { n = 2 }";
    let after_a_press = |mode: &[Input<'_>]| {
        let mut reader = Reader::opened(source, [300., 200.], SPOKEN, mode);
        reader.draw();
        let before = reader.labels();
        reader.act(&before[0], PRESS);
        reader.draw();
        [before, reader.labels()].concat()
    };
    assert_eq!(after_a_press(&[]), ["1 300", "2 300"]);
    assert_eq!(after_a_press(&[Words("still")]), ["1 0", "1 0"]);
}

const SERIES: &str = r#"series: [["id": "a", "name": "Joined", "values": [1, 2]], ["id": "b", "name": "Left", "values": [2, 1]]]"#;
const STACK: &str = r#"VStack { Text("One"); Text("Two") }"#;
const SWITCH_ROW: &str = r#"HStack { Text("Wi-Fi"); Text("Home network"); Toggle(value: true) }.onTap { }"#;

fn heard_page(view: &str) -> Reader {
    let source = format!("state on = true\nstate v = 0.5\nstate pick = 1\nstate name = \"Ann\"\nVStack {{ {view}.id(\"view\") }}");
    Reader::with(&source, [400., 400.], SPOKEN)
}

fn first_heard(view: &str) -> Row {
    let mut rows = heard_page(view).rows().into_iter();
    let is_segments = view.starts_with("Segments");
    rows.find(|row| !is_segments || row.role == RadioGroup as u32).unwrap_or_else(|| panic!("{view}"))
}

fn heard_words(row: &Row) -> String {
    if row.label == row.value { return row.label.clone(); }
    [&*row.label, &*row.value].into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(", ")
}

#[test]
fn a_view_is_told_in_these_words_on_the_desktop() {
    let chart = format!(r#"Chart(type: .bars, {SERIES}, title: "Members")"#);
    let preview = format!("ChartPreview(type: .line, {SERIES}, range: [0.25, 0.75])");
    let legend = format!("ChartLegend({SERIES})");
    let steps = r#"StepSlider(value: 1, steps: ["S", "M"])"#;
    let details = r#"HStack { Text("Language"); Text("English") }.onTap { }"#;
    let toggle = r#"Toggle("Wi-Fi", isOn: $on)"#;
    let stars = "\u{2605}\u{2605}\u{2605}";
    let range = "S \u{2013} M";
    let empty = r#".accessibilityValue("")"#;
    let known: Vec<(String, String, Option<f64>, Option<bool>)> = [
        (steps.to_owned(), format!("{range}, M"), None, None),
        (format!("{steps}{empty}"), format!("{range}, M"), None, None),
        (format!(r#"{steps}.accessibilityValue("medium")"#), format!("{range}, medium"), None, None),
    ].into_iter().chain([
        (details, "", "Language, English", None, None),
        (details, empty, "Language, English", None, None),
        (details, r#".accessibilityValue(" ")"#, "Language", None, None),
        (details, r#".accessibilityValue("German ›")"#, "Language, German", None, None),
        (details, r#".accessibilityLabel("App language")"#, "App language", None, None),
        (r#"HStack { Text("Language"); Text("English"); Text("›") }.onTap { }"#, "", "Language, English", None, None),
        (SWITCH_ROW, "", "Wi-Fi, Home network", None, Some(true)),
        (SWITCH_ROW, empty, "Wi-Fi, Home network", None, Some(true)),
        (SWITCH_ROW, ".accessibilityValue(false)", "Wi-Fi, Home network", None, Some(false)),
        (SWITCH_ROW, r#".accessibilityValue("Quiet")"#, "Wi-Fi, Quiet", None, Some(true)),
        (SWITCH_ROW, r#".accessibilityValue("0")"#, "Wi-Fi, Home network", None, Some(false)),
        (SWITCH_ROW, ".accessibilitySelected(false)", "Wi-Fi, Home network", None, Some(true)),
        (details, r#".accessibility(role: "radioButton", value: "0")"#, "Language, English", None, Some(false)),
        (details, r#".accessibility(role: "radioButton", value: "1")"#, "Language, English", None, Some(true)),
        (details, r#".accessibility(role: "checkBox", value: "rare", selected: false)"#, "Language, rare", None, Some(false)),
        (details, r#".accessibilityValue("0")"#, "Language, 0", None, None),
        (r#"Text("Emoji").accessibility(role: "radioButton", value: "0")"#, "", "Emoji", None, Some(false)),
        (r#"Text("Alerts").accessibility(role: "switch", value: "0")"#, "", "Alerts", None, Some(false)),
        (r#"Text("Cap").accessibility(role: "checkBox", value: "rare", selected: false)"#, "", "Cap, rare", None, Some(false)),
        (toggle, empty, "Wi-Fi", None, Some(true)),
        (toggle, ".accessibilityValue(false)", "Wi-Fi", None, Some(true)),
        (toggle, r#".accessibilityValue("Quiet")"#, "Wi-Fi, Quiet", None, Some(true)),
        (r#"Slider(value: $v).accessibilityLabel("Volume")"#, empty, "Volume", Some(0.5), None),
        (r#"Progress(0.25).accessibility("Upload", value: "a quarter")"#, "", "Upload, a quarter", None, None),
        (&chart, "", "Members, bars, 2 series", None, None),
        (&chart, empty, "Members, bars, 2 series", None, None),
        (&chart, r#".accessibilityValue("rising")"#, "Members, rising", None, None),
        (&preview, empty, "Chart range, 25%\u{2013}75%", None, None),
        (&legend, empty, "Chart series, Joined, Left", None, None),
        (r#"Segments(titles: ["A", "B"], selected: 1).accessibilityLabel("Tabs")"#, "", "Tabs, B", None, None),
        (r#"Text("Hello")"#, empty, "Hello", None, None),
        (r#"Text("Hello").accessibility("Unread", value: "5 messages")"#, "", "Unread, 5 messages", None, None),
    ].map(|(view, more, words, number, on)| (format!("{view}{more}"), words.to_owned(), number, on))).chain([
        (format!(r#"Text("{stars}").accessibility(role: "staticTextValue", value: 3)"#), "3".to_owned(), None, None),
        (format!(r#"Text("{stars}").accessibility(role: "staticTextValue", value: "")"#), stars.to_owned(), None, None),
    ]).collect();
    assert_eq!(known.len(), 37);
    for (view, words, number, on) in known {
        let row = first_heard(&view);
        let is_ranged = (view.starts_with("Slider") || view.starts_with("Progress")) && row.value.is_empty();
        let heard = (heard_words(&row), row.range.first().copied().filter(|_| is_ranged), row.on, &*row.help);
        assert_eq!(heard, (words, number, on, ""), "{view}");
    }
}

#[test]
fn the_desktop_tells_presses_boxes_and_rows_as_a_platform_needs() {
    for view in [r#"Text("Hello").onTap { }"#, r#"Image("cat").onTap { }.accessibilityLabel("Cat")"#] {
        assert_eq!(first_heard(view).role, Button as u32, "{view}");
    }
    for role in ["tabGroup", "groupWithChildren", "buttonWithChildren"] {
        let words = ["", r#", value: "given""#].map(|value| heard_words(&first_heard(&format!(r#"{STACK}.accessibility(role: "{role}"{value})"#))));
        assert_eq!(words, ["", "given"], "{role}");
    }
    let row = heard_page(SWITCH_ROW).rows().into_iter().next().unwrap();
    assert_eq!([&*row.label, &*row.value], ["Wi-Fi", "Home network"]);
}
