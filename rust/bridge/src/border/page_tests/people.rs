use super::{key_entry::*, *};
use crate::mac_display::Shown;

extern "C" fn wide(_: u64, kind: u32, request: u64, _: usize) {
    let size = match kind {
        0 | 1 | 10 => [int(40), int(16)],
        6 | 27 => [int(300), int(60)],
        _ => return,
    };
    let reply = packed(&size);
    let _ = loom_page_answer(request, reply.as_ptr(), reply.len());
}

extern "C" fn plain(_: u64, kind: u32, request: u64, _: usize) {
    if !matches!(kind, 0 | 1 | 10) { return }
    let reply = packed(&[int(40), int(16)]);
    let _ = loom_page_answer(request, reply.as_ptr(), reply.len());
}

extern "C" fn iconed(_: u64, kind: u32, request: u64, _: usize) {
    let size = match kind {
        0 | 1 | 10 => [40, 16],
        3 | 13 => [13, 13],
        _ => return,
    };
    let reply = packed(&size.map(int));
    let _ = loom_page_answer(request, reply.as_ptr(), reply.len());
}

const NAMES: [&str; 20] = ["Alice", "Bob", "Carol", "Dan", "Eve", "Fay", "Gus", "Hal", "Ida", "Jon", "Kim", "Lou", "Mia", "Ned", "Oto", "Pia", "Quin", "Rae", "Sol", "Tom"];

fn people(ids: &[usize]) -> String {
    let items: Vec<_> = ids.iter().map(|&id| format!(r#"["id": {id}, "title": "{}"]"#, NAMES[id - 1])).collect();
    if items.is_empty() { "[]".to_owned() } else { format!("[{}]", items.join(", ")) }
}

fn source(width: &str) -> String {
    let many: Vec<usize> = (1..=14).collect();
    let more: Vec<usize> = (1..=20).collect();
    let renamed = r#"[["id": 3, "title": "Carol"], ["id": 1, "title": "Alicia"], ["id": 2, "title": "Bob"]]"#;
    let lists = [
        people(&[1, 2, 3]), people(&[1, 2, 3, 4]), people(&[1, 3]), renamed.to_owned(), people(&[]), people(&many), people(&more),
    ];
    let pick = lists[..lists.len() - 1].iter().enumerate().fold(String::new(), |all, (step, list)| all + &format!("step == {step} ? {list} : "));
    format!(r#"state log = ""
state step = 0
state failed = []
state locked = false
state q = ""
VStack(spacing: 0) {{
    TokenField("Find", text: $q, tokens: {pick}{last}, failed: failed){width}.id("t")
        .onChange {{ log = log + "change:" + newValue + " " }}.onRemove {{ log = log + "remove:\(id) " }}.disabled(locked)
    Spacer()
}}"#, last = lists[lists.len() - 1])
}

const STEP: i64 = 1;
const FAILED: i64 = 2;
const LOCKED: i64 = 3;
const TEXT: i64 = 4;

const REDUCED: i64 = 4;

#[derive(Debug, PartialEq)]
struct Person {
    id: i64,
    title: String,
    frame: [f64; 4],
    chosen: bool,
    failed: bool,
}

#[derive(Debug)]
struct State {
    enabled: bool,
    focused: bool,
    hint: bool,
    scrolls: bool,
    shakes: u32,
    editor: [f64; 4],
    visible: [f64; 4],
    content: f64,
    text: String,
    people: Vec<Person>,
}

struct Field {
    page: Page,
    editor: Option<Vec<u8>>,
    flags: i64,
    id: i64,
    at: u32,
}

impl Field {
    fn open() -> Self { Self::of(&source(""), LAYERS, plain) }

    fn of(source: &str, flags: i64, measure: extern "C" fn(u64, u32, u64, usize)) -> Self {
        let page = Page::measured(source, flags, measure, &[flag(false), string("rawInputs")]);
        let (at, id) = crate::with_page_snapshot(page.0, |s| {
            let at = s.session.instances().iter().position(|item| item.kind == loom_runtime::layout::tree::Kind::TokenField as u8)?;
            Some((at as u32, s.session.instances()[at].identity.0 as i64))
        }).flatten().unwrap();
        let field = Self { page, editor: None, flags, id, at };
        field.render(0.1);
        field
    }

    fn focus(&mut self) {
        self.editor = Some(self.page.focus("t"));
    }

    fn advance(&self, command: &[Vec<u8>]) -> Vec<u8> {
        let command = [b"LPS1".to_vec(), packed(command)].concat();
        read(loom_page_advance(self.page.0, command.as_ptr(), command.len()))
    }

    fn render(&self, time: f64) {
        let surface = list(&[int(300), int(480), real(time), int(1), int(1), int(self.flags), vec![0], int(1)]);
        self.advance(&[string("render"), surface, list(&[])]);
    }

    fn set(&self, slot: i64, value: Vec<u8>, time: f64) {
        self.advance(&[string("send"), real(time), list(&[int(0), int(slot), value]), flag(false)]);
        self.render(time);
    }

    fn show(&self, step: i64, time: f64) {
        self.set(STEP, int(step), time);
    }

    fn fail(&self, ids: &[i64], time: f64) {
        self.set(FAILED, list(&ids.iter().map(|&id| int(id)).collect::<Vec<_>>()), time);
    }

    fn draw(&self) -> Vec<Shown> {
        crate::mac_display::shown(self.page.0, 1., self.at)
    }

    fn outer(&self) -> Shown { self.draw().swap_remove(0) }

    fn container(&self) -> Shown { self.outer().parts.swap_remove(0) }

    fn scrolled(&self) -> f64 {
        let outer = self.outer();
        outer.frame[1] - outer.parts[0].frame[1]
    }

    fn chips(&self) -> Vec<Chip> {
        let origin = self.outer().frame;
        self.container().parts.into_iter().filter_map(|pose| {
            let shake = pose.parts.first()?;
            let plate = shake.parts.first()?;
            let [title, clear] = plate.parts.as_slice() else { return None };
            let frame = [plate.frame[0] - origin[0], plate.frame[1] - origin[1], plate.frame[2], plate.frame[3]];
            Some(Chip { frame, title: title.clone(), clear: clear.clone(), plate: plate.clone(), shake: shake.clone(), pose })
        }).collect()
    }

    fn chip(&self, title: &str) -> Chip {
        self.chips().into_iter().find(|chip| chip.title.text == title).unwrap()
    }

    fn hint(&self) -> Shown {
        self.container().parts.into_iter().find(|part| part.parts.len() == 1 && part.parts[0].parts.len() == 1 && part.parts[0].parts[0].kind == 9).unwrap()
    }

    fn knob(&self) -> Option<Shown> {
        self.outer().parts.into_iter().nth(1)
    }

    fn token(&self, name: &str) -> [f64; 4] {
        crate::with_page_snapshot(self.page.0, |s| s.layout.theme.token(name)).unwrap()
    }

    fn state(&self) -> State {
        let reply = self.page.ask(&[string("tokenField"), int(self.id)]).unwrap();
        let mut rest = reply.as_slice();
        let mut take = |length: usize| {
            let (head, tail) = rest.split_at(length);
            rest = tail;
            head.to_vec()
        };
        let number = |bytes: Vec<u8>| f64::from_le_bytes(bytes.try_into().unwrap());
        let count = |bytes: Vec<u8>| u32::from_le_bytes(bytes.try_into().unwrap());
        let flags = take(1)[0];
        let shakes = count(take(4));
        let editor = [(); 4].map(|()| number(take(8)));
        let visible = [(); 4].map(|()| number(take(8)));
        let content = number(take(8));
        let length = count(take(4)) as usize;
        let text = String::from_utf8(take(length)).unwrap();
        let people = (0..count(take(4))).map(|_| {
            let id = i64::from_le_bytes(take(8).try_into().unwrap());
            let length = count(take(4)) as usize;
            let title = String::from_utf8(take(length)).unwrap();
            let frame = [(); 4].map(|()| number(take(8)));
            let marks = take(1)[0];
            Person { id, title, frame, chosen: marks & 1 != 0, failed: marks & 2 != 0 }
        }).collect();
        assert!(rest.is_empty());
        State {
            enabled: flags & 1 != 0,
            focused: flags & 2 != 0,
            hint: flags & 4 != 0,
            scrolls: flags & 8 != 0,
            shakes, editor, visible, content, text, people,
        }
    }

    fn chosen(&self) -> Vec<i64> {
        self.state().people.iter().filter(|person| person.chosen).map(|person| person.id).collect()
    }

    fn ids(&self) -> Vec<i64> {
        self.state().people.iter().map(|person| person.id).collect()
    }

    fn pointer(&self, event: &[Vec<u8>], x: f64, y: f64, time: f64) -> Vec<u8> {
        let origin = self.outer().frame;
        let (x, y) = (origin[0] + x, origin[1] + y);
        let mut parts = vec![event[0].clone(), real(x), real(y)];
        parts.extend_from_slice(&event[1..]);
        let reply = self.advance(&[string("pointer"), list(&parts), real(x), real(y), int(0), real(time), flag(false), real(3.), real(0.)]);
        self.render(time);
        reply
    }

    fn press(&self, x: f64, y: f64) -> Vec<u8> { self.pointer(&[int(0), int(1)], x, y, 0.1) }

    fn release(&self, x: f64, y: f64) { self.pointer(&[int(1), vec![0], flag(false)], x, y, 0.1); }

    fn click(&self, x: f64, y: f64) {
        self.press(x, y);
        self.release(x, y);
    }

    fn wheel(&self, x: f64, y: f64, by: f64) -> Vec<u8> {
        self.pointer(&[int(3), real(0.), real(by), int(0), int(0), flag(true), int(0), flag(false)], x, y, 0.1)
    }

    fn write(&self, text: &str) {
        self.advance(&[string("writeField"), list(&[int(self.page.0 as i64), int(self.id)]), string(text)]);
        self.render(0.1);
    }

    fn key(&self, code: i64) -> bool {
        let answer = self.page.send(self.editor.as_deref(), &[int(11), int(code), vec![0], int(0)]).unwrap();
        self.render(0.1);
        answer[4] & 1 != 0
    }

    fn select(&self, from: i64, to: i64) {
        self.page.send(self.editor.as_deref(), &[int(18), int(from), int(to)]).unwrap();
    }

    fn log(&self) -> String { self.page.log() }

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
            self.render(now);
        }
        asked
    }
}

#[derive(Clone)]
struct Chip {
    frame: [f64; 4],
    pose: Shown,
    shake: Shown,
    plate: Shown,
    title: Shown,
    clear: Shown,
}

const DELETE: i64 = 51;
const LEFT: i64 = 123;
const RIGHT: i64 = 124;
const RETURN: i64 = 36;

fn head(shown: &Shown, path: f64) -> Option<[f64; 7]> {
    shown.rows.iter().copied().find(|row| row[..2] == [7., path])
}

fn keys(shown: &Shown, path: f64) -> Vec<[f64; 7]> {
    let Some(at) = shown.rows.iter().position(|row| row[..2] == [7., path]) else { return Vec::new() };
    shown.rows[at + 1..=at + shown.rows[at][2] as usize].to_vec()
}

fn value(shown: &Shown, path: f64, time: f64) -> Option<f64> {
    let [_, _, _, start, duration, ..] = head(shown, path)?;
    let keys = keys(shown, path);
    let part = ((time - start) / duration).clamp(0., 1.);
    let pair = keys.windows(2).find(|pair| pair[1][1] >= part)?;
    Some(pair[0][2] + (pair[1][2] - pair[0][2]) * (part - pair[0][1]) / (pair[1][1] - pair[0][1]))
}

fn near(found: Option<f64>, wanted: f64) {
    let found = found.unwrap();
    let slack = if wanted.abs() > 1.05 { 0.05 } else { 0.01 };
    assert!((found - wanted).abs() < slack, "{found} is not {wanted}");
}

fn ease() -> loom_motion::Curve { loom_motion::Curve::named("easeOut", 0.2, 0.) }

fn spring() -> loom_motion::Curve { loom_motion::Curve::stiff(1., 420., 30., 0.) }

fn moves(shown: &Shown) -> bool {
    !shown.rows.is_empty() || shown.parts.iter().any(moves)
}

#[cfg(target_os = "macos")]
#[test]
fn an_empty_field_shows_the_placeholder_at_the_minimum_height() {
    let field = Field::open();
    field.show(4, 0.1);
    field.render(1.);
    let state = field.state();
    assert_eq!((state.enabled, state.focused, state.hint, state.scrolls), (true, false, true, false));
    assert_eq!((state.editor, state.visible), ([5., 7., 290., 16.], [5., 7., 290., 16.]));
    assert_eq!((state.content, state.text.as_str(), state.people.len()), (30., "", 0));
    assert_eq!(field.draw().iter().map(|node| node.kind).collect::<Vec<_>>(), [4, 13]);
    let outer = field.outer();
    assert_eq!((outer.kind, outer.flags, outer.radii, &outer.frame[2..]), (4, 2, [10.; 4], &[300., 30.][..]));
    assert_eq!(outer.color, field.token("card"));
    let container = field.container();
    assert_eq!((container.flags, container.radii, &container.frame[2..]), (3, [10.; 4], &[300., 30.][..]));
    assert_eq!(container.color, field.token("surface"));
    let hint = field.hint();
    let plate = &hint.parts[0];
    let label = &plate.parts[0];
    assert_eq!((hint.color[3], label.text.as_str(), label.color), (1., "Find", field.token("secondary")));
    assert_eq!([label.frame[0] - outer.frame[0], label.frame[1] - outer.frame[1]], [11., 7.]);
    assert_eq!((plate.color, label.args[0]), (field.token("surface"), 14.));
}

#[cfg(target_os = "macos")]
#[test]
fn chips_wrap_and_wear_their_colors_and_clear_icons() {
    let field = Field::open();
    let state = field.state();
    let frames: Vec<_> = state.people.iter().map(|person| person.frame).collect();
    assert_eq!(frames, [[5., 4., 74., 22.], [84., 4., 74., 22.], [163., 4., 74., 22.]]);
    assert_eq!((state.editor, state.content, state.hint), ([5., 33., 290., 16.], 56., false));
    assert_eq!(&field.outer().frame[2..], [300., 56.]);
    let chips = field.chips();
    assert_eq!(chips.iter().map(|chip| chip.frame).collect::<Vec<_>>(), frames);
    for (chip, name) in chips.iter().zip(NAMES) {
        assert_eq!((chip.plate.kind, chip.plate.flags, chip.plate.radii), (4, 2, [11.; 4]));
        assert_eq!(chip.plate.color, field.token("accent"));
        assert_eq!((chip.title.text.as_str(), chip.title.color, chip.title.args[0]), (name, field.token("accentText"), 14.));
        assert_eq!([chip.title.frame[0] - chip.plate.frame[0], chip.title.frame[1] - chip.plate.frame[1]], [9., 2.]);
        assert_eq!(chip.title.frame[2], 40.);
        let [disc, cross] = chip.clear.parts.as_slice() else { panic!("no drawn clear icon") };
        let [r, g, b, a] = field.token("accentText");
        assert_eq!((disc.kind, disc.color, disc.radii), (4, [r, g, b, a * 0.7], [5.5; 4]));
        assert_eq!([disc.frame[0] - chip.plate.frame[0], disc.frame[1] - chip.plate.frame[1]], [54., 6.]);
        assert_eq!((cross.kind, cross.flags, &cross.args[..3]), (20, 8 | 1 << 4, &[1.5, 0., 1.][..]));
        assert_eq!((chip.pose.color[3], moves(&chip.pose)), (1., false));
    }
    assert_eq!(field.hint().color[3], 0.);
    assert_eq!(field.knob().map(|knob| knob.kind), None);
    assert_eq!(field.draw().last().map(|node| node.kind), Some(13));
}

#[cfg(target_os = "macos")]
#[test]
fn a_themed_clear_icon_is_tinted() {
    let field = Field::of(&source(""), LAYERS, iconed);
    let chip = field.chip("Alice");
    let [image] = chip.clear.parts.as_slice() else { panic!("no icon") };
    let [r, g, b, a] = field.token("accentText");
    assert_eq!((image.kind, image.text.as_str(), image.flags, image.color), (45, "icon.searchClear", 3, [r, g, b, a * 0.7]));
    assert_eq!([image.frame[0] - chip.plate.frame[0], image.frame[2], image.frame[3]], [53., 13., 13.]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_field_without_chrome_draws_no_backgrounds() {
    let field = Field::of(&source("").replace("failed: failed)", "failed: failed, chrome: false)"), LAYERS, plain);
    let (outer, container) = (field.outer(), field.container());
    assert_eq!((outer.flags, outer.radii, container.flags, container.radii), (0, [0.; 4], 0, [0.; 4]));
    assert_eq!(field.hint().parts[0].flags, 0);
    assert_eq!(field.chip("Bob").plate.flags, 2);
}

#[cfg(target_os = "macos")]
#[test]
fn a_long_name_is_cut_to_the_field() {
    let field = Field::of(&source(".frame(width: 80)"), LAYERS, plain);
    let chip = field.chip("Alice");
    assert_eq!((chip.frame[2], chip.title.frame[2]), (70., 36.));
}

#[cfg(target_os = "macos")]
#[test]
fn the_height_stops_at_108_and_an_addition_scrolls_to_the_previous_end() {
    let field = Field::open();
    let layers = crate::mac_display::kept(field.page.0, field.at);
    let drawn = || {
        let outer = layers().swap_remove(0);
        let container = &outer.parts[0];
        let pose = container.parts.last().unwrap();
        let within = |part: &Shown, holder: &Shown| part.frame[1] + part.shift[1] - holder.frame[1] - holder.inner[1];
        within(pose, container) + within(container, &outer) - pose.frame[3] / 2.
    };
    let said = || field.state().people.last().unwrap().frame[1];
    field.show(5, 1.);
    let state = field.state();
    assert_eq!((&field.outer().frame[2..], state.content, state.scrolls), (&[300., 108.][..], 134., true));
    assert!(state.people.last().is_some_and(|person| person.frame[1] + person.frame[3] > 108.));
    assert_eq!((drawn(), field.scrolled()), (said(), 0.));
    field.show(6, 2.);
    assert_eq!((field.state().content, field.scrolled()), (186., 26.));
    assert_eq!(field.state().people[0].frame[1], 4. - 26.);
    assert_eq!(drawn(), said());
    field.show(0, 3.);
    assert_eq!((drawn(), field.scrolled()), (said(), 0.));
}

#[cfg(target_os = "macos")]
#[test]
fn a_new_chip_fades_and_pops_and_the_others_stay() {
    let field = Field::open();
    field.show(1, 5.);
    let fresh = field.chip("Dan");
    assert_eq!(fresh.frame, [5., 30., 74., 22.]);
    let fade = head(&fresh.pose, 0.).unwrap();
    assert_eq!((fade[3], fade[4]), (5., 0.2));
    for time in [5.05, 5.1, 5.2] {
        near(value(&fresh.pose, 0., time), ease().progress(time - 5.));
        near(value(&fresh.pose, 1., time), 0.6 + 0.4 * spring().progress(time - 5.));
        near(value(&fresh.clear, 0., time), ease().progress(time - 5.));
    }
    assert_eq!(head(&fresh.pose, 1.).unwrap()[4], spring().duration);
    assert!([5., 6.].iter().all(|&path| head(&fresh.pose, path).is_none()));
    for name in ["Alice", "Bob", "Carol"] {
        assert!(!moves(&field.chip(name).pose), "{name}");
    }
    assert_eq!([fresh.pose.args[0], fresh.pose.color[3]], [1., 1.]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_removed_chip_leaves_where_it_stood_and_the_next_one_slides() {
    let field = Field::open();
    field.show(2, 5.);
    assert_eq!(field.ids(), [1, 3]);
    let kept = field.chip("Carol");
    assert_eq!(kept.frame, [84., 4., 74., 22.]);
    for time in [5., 5.1, 5.3] {
        near(value(&kept.pose, 5., time), 79. * (1. - spring().progress(time - 5.)));
    }
    assert_eq!(head(&kept.pose, 6.), None);
    let gone = field.chip("Bob");
    assert_eq!((gone.frame, gone.pose.color[3], gone.pose.args[0]), ([84., 4., 74., 22.], 0., 0.6));
    let shrink = loom_motion::Curve::named("easeIn", 0.2, 0.);
    for time in [5.05, 5.15] {
        near(value(&gone.pose, 0., time), 1. - ease().progress(time - 5.));
        near(value(&gone.pose, 1., time), 1. - 0.4 * shrink.progress(time - 5.));
    }
    assert_eq!(head(&gone.clear, 0.), None);
    field.render(6.);
    assert!(field.chips().iter().all(|chip| chip.title.text != "Bob"));
    assert!(!moves(&field.chip("Carol").pose));
}

#[cfg(target_os = "macos")]
#[test]
fn the_height_and_the_placeholder_move_together() {
    let field = Field::open();
    field.show(4, 5.);
    for node in [field.outer(), field.container()] {
        assert_eq!((node.flags & 512, &node.frame[2..]), (512, &[300., 30.][..]));
        let rows = keys(&node, 19.);
        assert_eq!((rows[0][3], rows.last().unwrap()[3], rows[0][2]), (56., 30., 300.));
        assert_eq!(head(&node, 19.).unwrap()[3..5], [5., 0.2]);
    }
    let hint = field.hint();
    for time in [5.05, 5.1] {
        near(value(&hint, 0., time), ease().progress(time - 5.));
    }
    field.render(6.);
    assert_eq!((field.outer().flags & 512, moves(&field.outer())), (0, false));
}

#[cfg(target_os = "macos")]
#[test]
fn reduced_motion_eases_without_popping() {
    let field = Field::of(&source(""), REDUCED, plain);
    field.show(1, 5.);
    let fresh = field.chip("Dan");
    assert_eq!(head(&fresh.pose, 1.), None);
    near(value(&fresh.pose, 0., 5.1), ease().progress(0.1));
    field.show(2, 6.);
    let kept = field.chip("Carol");
    assert_eq!(head(&kept.pose, 5.).unwrap()[4], 0.2);
    near(value(&kept.pose, 5., 6.1), 79. * (1. - ease().progress(0.1)));
    let gone = field.chip("Bob");
    assert_eq!((head(&gone.pose, 1.), gone.pose.args[0]), (None, 1.));
    field.fail(&[1], 7.);
    assert!(head(&field.chip("Alice").shake, 5.).is_some());
}

#[cfg(target_os = "macos")]
#[test]
fn an_interrupted_slide_goes_on_from_what_is_shown() {
    let field = Field::open();
    field.show(2, 5.);
    let shown = 84. + value(&field.chip("Carol").pose, 5., 5.05).unwrap();
    field.show(0, 5.05);
    let kept = field.chip("Carol");
    assert_eq!(kept.frame[0], 163.);
    near(value(&kept.pose, 5., 5.05).map(|by| 163. + by), shown);
    near(value(&kept.pose, 5., 6.).map(|by| 163. + by), 163.);
    let back = field.chips().into_iter().filter(|chip| chip.title.text == "Bob").collect::<Vec<_>>();
    assert_eq!(back.iter().map(|chip| chip.pose.color[3]).collect::<Vec<_>>(), [0., 1.]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_new_width_moves_nothing() {
    let field = Field::of(&source(".frame(width: step == 1 ? 200 : 300)"), LAYERS, plain);
    field.show(1, 5.);
    assert!(!moves(&field.outer()));
}

#[cfg(target_os = "macos")]
#[test]
fn every_failed_chip_shakes_on_each_change_of_the_list() {
    let field = Field::open();
    assert_eq!(field.state().shakes, 0);
    field.fail(&[2], 5.);
    assert_eq!(field.state().shakes, 1);
    let failed = field.chip("Bob");
    assert_eq!(failed.plate.color, field.token("red"));
    assert_eq!(field.state().people.iter().map(|person| person.failed).collect::<Vec<_>>(), [false, true, false]);
    let shake = head(&failed.shake, 5.).unwrap();
    assert_eq!((shake[3], shake[4]), (5., 0.32));
    for (after, by) in [(0., -3.), (0.02, 0.), (0.04, 3.), (0.08, -3.), (0.12, 3.)] {
        near(value(&failed.shake, 5., 5. + after), by);
    }
    assert!(!moves(&field.chip("Alice").shake));
    field.render(6.);
    assert!(!moves(&field.chip("Bob").shake));
    field.fail(&[2], 7.);
    assert_eq!((field.state().shakes, moves(&field.chip("Bob").shake)), (1, false));
    field.fail(&[1, 2], 8.);
    assert_eq!(field.state().shakes, 2);
    for name in ["Alice", "Bob"] {
        assert_eq!(head(&field.chip(name).shake, 5.).unwrap()[3], 8., "{name}");
    }
    field.fail(&[], 9.);
    assert_eq!((field.state().shakes, field.chip("Bob").plate.color), (2, field.token("accent")));
}

#[cfg(target_os = "macos")]
#[test]
fn a_click_chooses_a_person_and_a_chosen_failed_one_is_a_lighter_red() {
    let field = Field::open();
    field.click(96., 15.);
    assert_eq!((field.chosen(), field.state().focused), (vec![2], true));
    let chosen = crate::with_page_snapshot(field.page.0, |s| s.layout.theme.resolve_color("accentSelect")).unwrap();
    assert_eq!(field.chip("Bob").plate.color, chosen.unwrap_or_else(|| field.token("accent")));
    field.fail(&[2], 1.);
    let [r, g, b, a] = field.token("red");
    assert_eq!(field.chip("Bob").plate.color, [(r + 0.1).min(1.), (g + 0.1).min(1.), (b + 0.1).min(1.), a]);
    assert_eq!(field.log(), "");
    assert!(field.page.send(None, &[int(11), int(DELETE), vec![0], int(0)]).unwrap()[4] & 1 != 0);
    assert_eq!(field.log(), "remove:2 ");
}

#[cfg(target_os = "macos")]
#[test]
fn the_clear_icon_removes_only_when_press_and_release_hit_it() {
    let field = Field::open();
    let clear = |index: f64| (5. + 79. * index + 60., 15.);
    assert_eq!(field.press(clear(0.).0, clear(0.).1)[21] & 32, 32);
    field.release(clear(1.).0, clear(1.).1);
    assert_eq!(field.log(), "");
    field.press(clear(0.).0, clear(0.).1);
    field.release(clear(0.).0, 45.);
    assert_eq!(field.log(), "");
    field.press(20., 15.);
    field.release(clear(0.).0, clear(0.).1);
    assert_eq!(field.log(), "");
    field.click(clear(1.).0, clear(1.).1);
    assert_eq!(field.log(), "remove:2 ");
}

#[cfg(target_os = "macos")]
#[test]
fn a_press_on_the_placeholder_focuses_and_a_blank_one_keeps_the_choice() {
    let field = Field::open();
    field.show(4, 1.);
    assert!(!field.state().focused);
    field.click(20., 15.);
    assert!(field.state().focused);
    let tapped = source("").trim_end().to_owned() + ".onTap { log = log + \"tap \" }.onDoubleTap { log = log + \"twice \" }";
    let field = Field::of(&tapped, LAYERS, plain);
    field.click(96., 15.);
    field.click(280., 45.);
    field.pointer(&[int(0), int(2)], 280., 45., 0.1);
    field.release(280., 45.);
    assert_eq!((field.chosen(), field.state().focused, field.log().as_str()), (vec![2], true, ""));
}

#[test]
fn a_page_that_edits_its_own_text_lets_go_of_the_person_on_a_press_in_the_text() {
    let field = Field::of(&source(""), FRAMES, wide);
    field.click(96., 15.);
    assert_eq!(field.chosen(), vec![2]);
    field.press(280., 15.);
    assert_eq!(field.chosen(), Vec::<i64>::new());
}

#[cfg(target_os = "macos")]
#[test]
fn delete_and_the_arrows_choose_and_remove() {
    let mut field = Field::open();
    field.focus();
    assert!(field.state().focused);
    assert!(!field.key(RIGHT));
    assert!(field.key(DELETE));
    assert_eq!(field.chosen(), [3]);
    assert!(field.key(LEFT));
    assert_eq!(field.chosen(), [2]);
    assert!(field.key(RIGHT));
    assert_eq!(field.chosen(), [3]);
    assert!(field.key(RIGHT));
    assert_eq!(field.chosen(), [0i64; 0]);
    assert!(field.key(DELETE));
    assert!(field.key(LEFT));
    assert!(field.key(DELETE));
    assert_eq!(field.log(), "remove:2 ");
    assert!(field.key(RETURN));
    assert_eq!(field.log(), "remove:2 ");
}

#[cfg(target_os = "macos")]
#[test]
fn text_comes_first_and_the_native_input_edits_it() {
    let mut field = Field::open();
    field.focus();
    field.write("abc");
    assert_eq!((field.state().text.as_str(), field.log().as_str()), ("abc", "change:abc "));
    assert!(field.key(RETURN));
    field.select(0, 3);
    assert!(!field.key(DELETE));
    assert!(!field.key(LEFT));
    assert_eq!((field.state().text.as_str(), field.chosen()), ("abc", vec![]));
    field.select(0, 0);
    assert!(field.key(LEFT));
    assert_eq!(field.chosen(), [3]);
    field.select(0, 2);
    assert!(!field.key(DELETE));
    assert_eq!((field.chosen(), field.log().as_str()), (vec![], "change:abc "));
    field.select(0, 0);
    assert!(field.key(LEFT));
    field.write("abcd");
    assert_eq!(field.chosen(), [0i64; 0]);
}

#[cfg(target_os = "macos")]
#[test]
fn delete_at_the_start_of_an_empty_field_is_reported() {
    let mut field = Field::open();
    field.show(4, 1.);
    field.focus();
    assert!(field.key(DELETE));
    assert_eq!(field.log(), "remove: ");
}

#[cfg(target_os = "macos")]
#[test]
fn typing_hides_the_placeholder_and_an_addition_clears_the_text() {
    let field = Field::open();
    field.show(4, 1.);
    field.write("Ca");
    assert_eq!((field.state().hint, field.state().text.as_str(), field.hint().color[3]), (false, "Ca", 0.));
    field.write("");
    assert_eq!((field.state().hint, field.hint().color[3]), (true, 1.));
    field.write("Al");
    field.show(0, 2.);
    assert_eq!((field.state().text.as_str(), field.log().as_str()), ("", "change:Ca change: change:Al change: "));
}

#[cfg(target_os = "macos")]
#[test]
fn an_unbound_field_keeps_and_clears_its_own_text() {
    let field = Field::of(&source("").replace("text: $q, ", ""), LAYERS, plain);
    field.write("Al");
    assert_eq!((field.state().text.as_str(), field.log().as_str()), ("Al", "change:Al "));
    field.show(1, 2.);
    assert_eq!((field.state().text.as_str(), field.log().as_str()), ("", "change:Al change: "));
}

#[cfg(target_os = "macos")]
#[test]
fn typing_shows_the_end_of_an_overflowing_field() {
    let field = Field::open();
    field.show(5, 1.);
    assert_eq!(field.scrolled(), 0.);
    field.write("a");
    assert_eq!(field.scrolled(), 26.);
}

#[cfg(target_os = "macos")]
#[test]
fn the_choice_follows_its_person_when_the_document_moves_and_renames() {
    let mut field = Field::open();
    field.focus();
    assert!(field.key(LEFT));
    assert!(field.key(LEFT));
    assert_eq!(field.chosen(), [2]);
    field.show(3, 1.);
    let state = field.state();
    assert_eq!(state.people.iter().map(|person| (person.id, person.title.as_str(), person.chosen)).collect::<Vec<_>>(),
        [(3, "Carol", false), (1, "Alicia", false), (2, "Bob", true)]);
    assert_eq!(field.chip("Alicia").frame, [84., 4., 74., 22.]);
    assert!(field.key(DELETE));
    assert_eq!(field.log(), "remove:2 ");
    field.show(0, 2.);
    assert!(field.key(LEFT));
    assert_eq!(field.chosen(), [3]);
    field.show(2, 3.);
    assert_eq!((field.ids(), field.chosen()), (vec![1, 3], vec![3]));
    field.show(0, 4.);
    assert_eq!((field.ids(), field.chosen()), (vec![1, 2, 3], vec![]));
}

#[cfg(target_os = "macos")]
#[test]
fn text_from_the_document_is_shown_and_the_left_arrow_moves_into_right_to_left_text() {
    let mut field = Field::open();
    field.set(TEXT, string("abc"), 1.);
    assert_eq!(field.state().text, "abc");
    field.focus();
    field.write("שלום");
    field.select(0, 0);
    assert!(!field.key(LEFT));
    assert!(field.key(DELETE));
    assert!(field.key(LEFT));
    assert_eq!(field.chosen(), [2]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_disabled_field_shows_no_choice_and_removes_nothing() {
    let mut field = Field::open();
    field.focus();
    assert!(field.key(LEFT));
    field.set(LOCKED, flag(true), 1.);
    assert_eq!((field.state().enabled, field.chosen()), (false, vec![]));
    assert_eq!(field.chip("Carol").plate.color, field.token("accent"));
    field.click(65., 15.);
    assert!(!field.state().focused);
    assert_eq!(field.page.send(field.editor.as_deref(), &[int(11), int(DELETE), vec![0], int(0)]), None);
    assert_eq!((field.log().as_str(), field.ids()), ("", vec![1, 2, 3]));
}

#[cfg(target_os = "macos")]
#[test]
fn the_wheel_scrolls_an_overflowing_field_and_flashes_the_knob() {
    let field = Field::open();
    field.show(5, 1.);
    field.wheel(20., 20., -400.);
    assert_eq!(field.scrolled(), 26.);
    let knob = field.knob().unwrap();
    assert_eq!((knob.color[3], head(&knob, 0.).unwrap()[4]), (0., 0.7));
    assert_eq!(keys(&knob, 0.).iter().map(|row| (row[1], row[2])).collect::<Vec<_>>(), [(0., 1.), (0.64, 1.), (1., 0.)]);
    let thumb = &knob.parts[0];
    assert_eq!((thumb.kind, thumb.flags, thumb.color, thumb.radii, thumb.frame[2]), (4, 3, [0., 0., 0., 0.5], [3.; 4], 6.));
    assert_eq!(thumb.frame[0] - field.outer().frame[0], 291.);
    let below = thumb.frame[1] - field.outer().frame[1];
    assert!(below >= 3. && below + thumb.frame[3] <= 105., "{below}");
    let state = field.state();
    assert_eq!((state.editor[1], state.people[0].frame[1]), (111. - 26., -22.));
    assert_eq!(state.visible, [state.editor[0], 85., state.editor[2], 16.]);
    field.render(2.);
    assert_eq!(field.knob().map(|knob| knob.kind), None);
    field.wheel(20., 20., 400.);
    assert_eq!(field.scrolled(), 0.);
    assert_eq!(field.state().visible, [0.; 4]);
}

#[cfg(target_os = "macos")]
#[test]
fn only_an_overflowing_enabled_field_moves_under_the_wheel() {
    let field = Field::open();
    field.wheel(20., 20., -400.);
    assert_eq!((field.state().scrolls, field.scrolled()), (false, 0.));
    field.show(5, 1.);
    field.wheel(20., 20., -10.);
    assert_eq!(field.scrolled(), 10.);
    field.wheel(20., 20., -400.);
    let reply = field.wheel(20., 20., -400.);
    assert_eq!((field.state().scrolls, field.scrolled(), reply[21] & 4), (true, 26., 4));
    field.set(LOCKED, flag(true), 2.);
    field.wheel(20., 20., 400.);
    assert_eq!(field.scrolled(), 26.);
}

#[cfg(target_os = "macos")]
#[test]
fn the_native_input_takes_and_leaves_the_focus_by_the_field_identity() {
    let field = Field::open();
    let send = |event: &[Vec<u8>]| field.page.send(None, event).unwrap()[4] & 1 != 0;
    send(&[int(16), int(field.id), int(0)]);
    assert!(field.state().focused);
    assert!(send(&[int(11), int(DELETE), vec![0], int(0)]));
    field.render(0.1);
    assert_eq!(field.chosen(), [3]);
    send(&[int(16), int(-1)]);
    field.render(0.1);
    assert!(!field.state().focused);
}

#[cfg(target_os = "macos")]
#[test]
fn a_settled_field_asks_for_no_frames() {
    let mut field = Field::open();
    assert_eq!(field.frames(0.1), [0f64; 0]);
    field.focus();
    field.render(0.1);
    assert_eq!(field.frames(0.1), [0f64; 0]);
    field.show(2, 5.);
    let asked = field.frames(5.);
    assert!(!asked.is_empty() && asked.len() < 8, "{asked:?}");
    assert!(asked.iter().all(|&time| time <= 5. + spring().duration + 0.05), "{asked:?}");
    field.fail(&[1], 8.);
    assert_eq!(field.frames(8.).len(), 1);
    assert!(!moves(&field.outer()));
}
