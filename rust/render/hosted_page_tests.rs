use super::test_page::{self, flag, int, list, num, text};
use super::{DesktopMeasurer, media::tests::exclusive};
use crate::desktop::window;
use loom_compiler::{Value, json};
use loom_render::text::{TextHost, TextItem};
use std::cell::{Cell, RefCell};

const BACKGROUND: u32 = 0xefef_f3ff;
const SIZE: [f64; 2] = [200., 200.];
const RESTING: i64 = 4096 | 16;
const HELD: i64 = RESTING | 262144;
const SHARP: i64 = RESTING | 64;
const RIGHT_TO_LEFT: i64 = 2;
const REDUCED_MOTION: i64 = 4;

#[path = "hosted_editing_tests.rs"]
mod editing;
#[path = "hosted_image_tests.rs"]
mod images;
#[path = "hosted_letters_tests.rs"]
mod letters;
#[path = "hosted_list_tests.rs"]
mod lists;
#[path = "hosted_look_tests.rs"]
mod looks;
#[path = "hosted_motion_tests.rs"]
mod motion;
#[path = "hosted_particle_tests.rs"]
mod particles;
#[path = "hosted_picture_tests.rs"]
mod pictures;
#[path = "hosted_pointer_tests.rs"]
mod pointer;
#[path = "hosted_row_tests.rs"]
mod rows;
#[path = "hosted_shader_tests.rs"]
mod shaders;
#[path = "hosted_still_tests.rs"]
mod stills;
#[path = "hosted_text_tests.rs"]
mod texts;
#[path = "hosted_time_tests.rs"]
mod time;
#[path = "hosted_transition_tests.rs"]
mod transitions;

fn way(path: &[Option<i64>]) -> Vec<u8> {
    list(&path.iter().map(|part| part.map_or(vec![0], int)).collect::<Vec<_>>())
}

fn read(answer: loom_bridge::LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!((answer.state, answer.reason), (0, 0));
    let bytes = loom_bridge::find::<Vec<u8>>(answer.id).unwrap().to_vec();
    loom_bridge::loom_bridge_free(answer.id);
    bytes
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(count);
        self.0 = rest;
        head
    }

    fn byte(&mut self) -> u8 {
        self.take(1)[0]
    }

    fn count(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }

    fn whole(&mut self) -> i64 {
        i64::from_le_bytes(self.take(8).try_into().unwrap())
    }

    fn number(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().unwrap())
    }

    fn text(&mut self) -> String {
        let count = self.count();
        String::from_utf8(self.take(count).to_vec()).unwrap()
    }

    fn value(&mut self) -> String {
        match self.byte() {
            0 => "null".into(),
            1 => "false".into(),
            2 => "true".into(),
            3 => self.whole().to_string(),
            4 => self.number().to_string(),
            5 => self.text(),
            6 => self.values().concat(),
            7 => {
                let mut fields = (0..self.count()).map(|_| format!("{}={}", self.text(), self.value())).collect::<Vec<_>>();
                fields.sort();
                fields.join(" ")
            }
            tag => panic!("value {tag}"),
        }
    }

    fn values(&mut self) -> Vec<String> {
        (0..self.count()).map(|_| self.value()).collect()
    }
}

extern "C" fn answer(_: u64, kind: u32, request: u64, length: usize) {
    const TEXT: [u32; 2] = [0, 22];
    const PICTURE: u32 = 1;
    const FUNCTION: u32 = 2;
    const FIELD: u32 = 6;
    let reply = |value: Vec<u8>| {
        let packet = [b"LPI1".to_vec(), value].concat();
        assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
    };
    match kind {
        PICTURE => return reply(list(&[num(24.), num(24.)])),
        FUNCTION => return reply(int(ROOM.get())),
        FIELD => (),
        kind if TEXT.contains(&kind) => (),
        _ => return,
    }
    let mut question = vec![0; length];
    assert!(loom_bridge::loom_bridge_read(request, question.as_mut_ptr(), length));
    if kind == FIELD {
        let room = Reader(&question).number();
        let height = match room {
            90. => 72.,
            98. => 57.,
            300. => 108.,
            _ => 42.,
        };
        return reply(list(&[num(room), num(height)]));
    }
    let mut question = Reader(&question);
    question.take(23);
    let width = match question.value().trim_end() {
        "Press me" => 55.,
        "Send" => 30.,
        "Above" => 37.,
        "Ab" if cfg!(windows) => 17.,
        "Two" => 25.,
        digits if digits.bytes().all(|byte| byte.is_ascii_digit()) => 8. * digits.len() as f64,
        text => MEASURER.with_borrow_mut(|host| host.text(TextItem { text, line_limit: 0, instance: 0 }, 0.).size.width),
    };
    reply(list(&[num(width), num(16.)]));
}

thread_local! {
    static ROOM: Cell<i64> = const { Cell::new(0) };
    static MEASURER: RefCell<DesktopMeasurer> = RefCell::new(DesktopMeasurer::new(1.));
    static SHOWN: RefCell<Option<Show>> = const { RefCell::new(None) };
}

struct Page {
    id: u64,
    size: [f64; 2],
    scale: f64,
    flags: i64,
    now: f64,
    next: f64,
    slides: Vec<Vec<u8>>,
    left: Option<i64>,
    slots: Vec<String>,
    calls: Vec<String>,
    heard: Vec<String>,
    changed: Vec<usize>,
    wake: f64,
    around: Option<(Box<Page>, &'static str)>,
    wheel: lists::Rolling,
    drawn: Option<Box<dyn Fn(&Page) + Send>>,
}

impl Page {
    fn open(source: &str, size: [f64; 2]) -> Self {
        Self::start(source, size, &[])
    }

    fn start(source: &str, size: [f64; 2], values: &[(&str, Vec<u8>)]) -> Self {
        Self::hosted(source, size, values, vec![0], answer)
    }

    fn hosted(source: &str, size: [f64; 2], values: &[(&str, Vec<u8>)], fonts: Vec<u8>, app: extern "C" fn(u64, u32, u64, usize)) -> Self {
        Self::shown(size, test_page::open(source, values, fonts, app))
    }

    fn shown(size: [f64; 2], (id, slots): (u64, Vec<String>)) -> Self {
        let mut page = Self {
            id,
            size,
            scale: 1.,
            flags: HELD,
            now: 0.,
            next: 0.5,
            slides: Vec::new(),
            left: None,
            slots,
            calls: Vec::new(),
            heard: Vec::new(),
            changed: Vec::new(),
            wake: f64::INFINITY,
            around: None,
            wheel: Default::default(),
            drawn: None,
        };
        page.send(&[int(2), int(0)]);
        page.request(&[text("projectChanges"), list(&[])]);
        page.request(&[text("resume")]);
        page
    }

    fn surface(&self) -> Vec<u8> {
        let field = list(&[num(8.), flag(false), flag(true)]);
        list(&[
            num(self.size[0]), num(self.size[1]), num(self.now), num(1.), num(self.scale), int(self.flags), vec![0], int(1),
            vec![0], vec![0], list(&[]), field, vec![0],
        ])
    }

    fn request(&mut self, command: &[Vec<u8>]) {
        let packet = [b"LPS1LPI1".to_vec(), list(command)].concat();
        let reply = read(loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()));
        self.take(&reply);
    }

    fn send(&mut self, event: &[Vec<u8>]) {
        self.request(&[text("send"), num(self.now), list(event), flag(false)]);
    }

    fn take(&mut self, reply: &[u8]) {
        let mut reader = Reader(reply);
        reader.count();
        self.wake = reader.number();
        self.changed = (0..reader.count()).map(|_| reader.count()).collect();
        for _ in 0..reader.count() {
            match reader.byte() & 127 {
                2 => assert!(!reader.text().is_empty() && reader.values().len() < 9),
                3 => {
                    let call = [vec![reader.text()], reader.values()].concat().join(" ");
                    self.heard.push(call.clone());
                    self.calls.push(call);
                }
                kind => panic!("effect {kind}"),
            }
        }
    }

    fn slot(&self, name: &str) -> i64 {
        self.slots.iter().position(|slot| slot == name).unwrap() as i64
    }

    fn value(&self, name: &str) -> Vec<u8> {
        let packet = [b"LPS1LPI1".to_vec(), list(&[text("read"), int(self.slot(name))])].concat();
        read(loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()))
    }

    fn set(&mut self, name: &str, value: Vec<u8>) {
        let slot = self.slot(name);
        self.send(&[int(0), int(slot), value]);
    }

    fn observe(&mut self, command: &[Vec<u8>]) -> Vec<u8> {
        let packet = [b"LPI1".to_vec(), list(command)].concat();
        read(loom_bridge::loom_page_observe(self.id, packet.as_ptr(), packet.len()))
    }

    fn tick(&mut self) {
        let clock = [&b"LPI0"[..], &self.now.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(self.id, clock.as_ptr(), clock.len()).state, 0);
    }

    fn point(&mut self, [x, y]: [f64; 2], event: &[Vec<u8>]) {
        self.input(&[num(x), num(y), int(0), flag(true)], &[list(event)]);
    }

    fn input(&mut self, place: &[Vec<u8>], events: &[Vec<u8>]) {
        self.reply(place, events);
    }

    fn reply(&mut self, place: &[Vec<u8>], events: &[Vec<u8>]) -> Vec<u8> {
        let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), list(place), list(events)])].concat();
        let reply = read(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
        assert!(reply.starts_with(b"LPU1"));
        let (body, end) = reply.split_at(reply.len() - 4);
        let end = u32::from_le_bytes(end.try_into().unwrap()) as usize;
        if end < body.len() {
            self.take(&body[end..]);
        }
        reply
    }

    fn down(&mut self, at: [f64; 2]) {
        self.point(at, &[int(0), num(at[0]), num(at[1]), int(1)]);
    }

    fn up(&mut self, at: [f64; 2]) {
        self.point(at, &[int(1), num(at[0]), num(at[1]), vec![0], flag(false), int(1)]);
    }

    fn hover(&mut self, at: [f64; 2]) {
        self.point(at, &[int(2), num(at[0]), num(at[1]), vec![0], flag(false)]);
    }

    fn click(&mut self, at: [f64; 2]) {
        self.down(at);
        self.up(at);
    }

    fn frame(&mut self, now: f64) {
        self.now = now;
        if self.wake <= now {
            self.send(&[int(2), int(0)]);
        }
        self.request(&[text("render"), self.surface(), list(&[])]);
        self.settle_wheel();
        let wanted = self.observe(&[text("loadMore")]);
        let mut wanted = Reader(&wanted);
        while !wanted.0.is_empty() {
            let id = wanted.text();
            self.send(&[int(1), text("loadMore"), list(&[text(&id)])]);
        }
    }

    fn whole(&self) -> &Page {
        self.around.as_ref().map_or(self, |(around, _)| around)
    }

    fn show(&mut self) {
        let now = self.next;
        self.frame(now);
        self.follow_pointer();
        let slides = std::mem::take(&mut self.slides);
        if !slides.is_empty() {
            assert_eq!(self.observe(&[text("slideRows"), list(&slides)]), [1]);
            self.tick();
        }
        window::loom_host_page_begin_at(now, false, false, 0, true, self.drawn.is_some());
        if let Some((around, name)) = &mut self.around {
            around.frame(now);
            let name = std::ffi::CString::new(format!("\u{1f}{}:{name}", around.id)).unwrap();
            assert!(window::loom_host_page_child(name.as_c_str().into(), self.id, BACKGROUND, false));
        }
        let whole = self.whole();
        let [width, height] = whole.size.map(|side| side as f32);
        assert!(window::loom_host_page_place(whole.id, width, height, whole.scale as f32, 0., 0., 1., 1., false, BACKGROUND, c"".into(), 0., 0., 0, 0, 0).success);
        if let Some(drawn) = &self.drawn {
            drawn(self);
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        loom_bridge::loom_bridge_free(self.id);
    }
}

type Step = Box<dyn Fn(&mut Page)>;

struct Show {
    page: Page,
    steps: Vec<Step>,
    calls: Vec<Vec<String>>,
}

fn play(page: Page, steps: Vec<Step>) -> (Vec<Vec<String>>, Vec<u8>) {
    let (_, calls, picture) = film(page, steps);
    (calls, picture)
}

fn film(page: Page, steps: Vec<Step>) -> (Page, Vec<Vec<String>>, Vec<u8>) {
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {
        SHOWN.with_borrow_mut(|shown| {
            shown.as_mut().unwrap().page.show();
        });
    }
    extern "C" fn step(index: u32) -> f64 {
        SHOWN.with_borrow_mut(|shown| {
            let shown = shown.as_mut().unwrap();
            shown.calls.push(std::mem::take(&mut shown.page.calls));
            let Some(step) = shown.steps.get(index as usize) else { return -1. };
            step(&mut shown.page);
            0.
        })
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    let whole = page.whole();
    let ([width, height], scale) = (whole.size.map(|side| side as f32), whole.scale as f32);
    SHOWN.set(Some(Show { page, steps, calls: Vec::new() }));
    let file = std::env::temp_dir().join(format!("loom-hosted-page-{}.png", std::process::id()));
    let path = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
    window::install_hooks(frame, mouse, scroll, key);
    assert!(window::loom_host_capture(path.as_c_str().into(), width, height, scale, frame, step));
    let picture = std::fs::read(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let Show { page, calls, .. } = SHOWN.take().unwrap();
    (page, calls, picture)
}

fn pixels(picture: &[u8]) -> image::RgbaImage {
    image::load_from_memory(picture).unwrap().to_rgba8()
}

fn apart(picture: &[u8], other: &[u8]) -> Vec<u8> {
    let [picture, other] = [picture, other].map(pixels);
    assert_eq!(picture.dimensions(), other.dimensions());
    picture.iter().zip(other.iter()).map(|(a, b)| a.abs_diff(*b)).collect()
}

fn frames(name: &str) -> Vec<Vec<u8>> {
    const FRAMES: &[u8] = include_bytes!("../../Devkit/desktop/Tests/LoomDesktopTests/CheckScreens/RustHostedPage.json.zst");
    static TEXT: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| loom_wire_bytes::decode_zstandard(FRAMES, 32_972_922).unwrap());
    let text = std::str::from_utf8(&TEXT).unwrap();
    let from = text.find(&format!("\"{name}\":[")).unwrap();
    let case = &text[from..];
    let pictures = case[..case.find(']').unwrap()].split("\"picture\":\"").skip(1);
    pictures.map(|picture| loom_wire_bytes::decode_base64(picture[..picture.find('"').unwrap()].as_bytes()).unwrap()).collect()
}

struct Recorded {
    calls: Vec<Vec<String>>,
    picture: Vec<u8>,
}

fn recorded(name: &str) -> Vec<Recorded> {
    const CALLS: &str = include_str!("../../Devkit/desktop/Tests/LoomDesktopTests/CheckScreens/RustPageCalls.json");
    let Some(Value::Record(cases)) = json::read(CALLS.as_bytes(), usize::MAX, 9, true) else { panic!() };
    let words = |value: &Value| match value {
        Value::String(text) => text.to_string(),
        value => panic!("{value:?}"),
    };
    let items = |value: &Value| match value {
        Value::List(items) => items.clone(),
        value => panic!("{value:?}"),
    };
    let runs = items(cases.get(&format!("RustPageCallsTests.{name}")).unwrap());
    let run = |value: &Value| {
        let Value::Record(run) = value else { panic!("{value:?}") };
        Recorded {
            calls: items(run.get("calls").unwrap()).iter().map(|calls| items(calls).iter().map(words).collect()).collect(),
            picture: loom_wire_bytes::decode_base64(words(run.get("picture").unwrap()).as_bytes()).unwrap(),
        }
    };
    runs.iter().map(run).collect()
}

fn same(name: &str, picture: &[u8], expected: &[u8], letters: [u32; 4]) {
    let [shown, known] = [picture, expected].map(pixels);
    assert_eq!(shown.dimensions(), known.dimensions(), "{name}");
    let [x, y, width, height] = letters;
    let allowed = if cfg!(target_os = "linux") { 1 } else { 255 };
    let changed = shown.enumerate_pixels().zip(known.pixels()).filter(|((at_x, at_y, shown), known)| {
        let is_letter = (x..x + width).contains(at_x) && (y..y + height).contains(at_y);
        let most = shown.0.iter().zip(known.0).map(|(a, b)| a.abs_diff(b)).max().unwrap();
        most > if is_letter { allowed } else { 0 }
    });
    assert_eq!(changed.count(), 0, "pixels of {name}");
}

fn act(act: impl Fn(&mut Page) + 'static) -> Step {
    Box::new(move |page| {
        act(page);
        page.next += 0.5;
    })
}

fn rest() -> Step {
    act(|_| ())
}

fn set(name: &'static str, value: Vec<u8>) -> Step {
    act(move |page| page.set(name, value.clone()))
}

fn click(x: f64, y: f64) -> Step {
    act(move |page| page.click([x, y]))
}

fn compare(name: &str, source: &str, expected: &[&[&str]], steps: Vec<Step>) {
    let _guard = exclusive();
    follow(name, Page::open(source, SIZE), expected, steps, [0; 4]);
}

fn compare_letters(name: &str, source: &str, expected: &[&[&str]], steps: Vec<Step>, letters: [u32; 4], still: &str) {
    let _guard = exclusive();
    let picture = follow(name, Page::open(source, SIZE), expected, steps, letters);
    assert!(picture == play(Page::open(still, SIZE), vec![]).1, "{name} is not {still}");
}

fn follow(name: &str, page: Page, expected: &[&[&str]], mut steps: Vec<Step>, letters: [u32; 4]) -> Vec<u8> {
    steps.extend([rest(), rest()]);
    let (calls, picture) = play(page, steps);
    let known = &recorded(name)[0];
    assert_eq!(calls, [expected, &[&[], &[]]].concat());
    assert_eq!(calls, known.calls);
    same(name, &picture, &known.picture, letters);
    picture
}

#[test]
fn a_list_asks_the_host_for_more_once_per_token() {
    let page = r#"
        on loadMore(id) { emit("more", id) }
        ScrollView { Rect().frame(height: 20).loadMore(id: "items", hasMore: true, loading: false, token: 0) }
    "#;
    compare("testRustAsksTheHostForMoreOncePerListToken", page, &[&["more items"]], vec![]);
}

#[test]
fn a_page_without_bodies_keeps_the_clock_of_its_physics() {
    let page = r#"
        state ticks = 0
        on tick(dt) { ticks += 1; if ticks == 1 { emit("clock", "start") } }
        ZStack { Physics(gravity: [0, 0]) { Spacer() }.frame(width: 1, height: 1); Text(str(ticks)) }
    "#;
    let still = r#"ZStack { Text("3") }"#;
    compare_letters("testRustKeepsThePhysicsClockOfAPageWithoutBodies", page, &[&[], &["clock start"]], vec![rest()], [96, 92, 8, 16], still);
}

#[test]
fn a_page_draws_the_time_of_its_frames() {
    let page = "import time\nstate ms = 0 from time.frame()\nText(str(ms))";
    let still = r#"Text("500")"#;
    compare_letters("testRustDrawsUpdatesFromAFrameSource", page, &[&[]], vec![], [0, 92, 24, 16], still);
}

#[test]
fn a_page_tells_of_every_view_that_comes_and_goes() {
    let page = r#"
        state open = false
        state rows = ["a", "b"]
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40, height: 20).onAppear { emit("in", "top") }
            for row in rows key row { Rect().fill(.blue).frame(width: 60, height: 20).onAppear { emit("in", row) }.onDisappear { emit("out", row) } }
            if open { VStack { Rect().fill(.green).frame(width: 80, height: 20).onAppear { emit("in", "inner") } }.onAppear { emit("in", "panel") }.onDisappear { emit("out", "panel") } }
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let expected: &[&[&str]] = &[&["in top", "in a", "in b"], &[], &["in panel", "in inner"], &["out a", "in c"], &["out c", "out b", "out panel"]];
    compare("testAPageDrawnByRustTellsOfEveryViewThatComesAndGoes", page, expected, vec![
        rest(),
        set("open", flag(true)),
        set("rows", list(&[text("c"), text("b")])),
        act(|page| {
            page.set("rows", list(&[]));
            page.set("open", flag(false));
        }),
    ]);
}

#[test]
fn a_page_tells_of_every_change_once_and_in_order() {
    let page = r#"
        state count = 0
        state double = 0
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40 + count * 10, height: 20).onTap { count += 1 }.onChange(of: count) { emit("count", oldValue, newValue); double = newValue * 2 }
            Text("\(double)").frame(height: 20).onChange(of: double) { emit("double", oldValue, newValue) }
            Rect().fill(.blue).frame(width: 40, height: 20).onTap { count = 0; emit("cleared") }
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let expected: &[&[&str]] = &[
        &[],
        &["count 0 1", "double 0 2"],
        &["count 1 3", "double 2 6"],
        &["cleared", "count 3 0", "double 6 0"],
        &["cleared"],
        &["count 0 7", "double 0 14"],
    ];
    let (add, clear) = ([10., 10.], [10., 50.]);
    let still = r#"
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 110, height: 20)
            Text("14").frame(height: 20)
            Rect().fill(.blue).frame(width: 40, height: 20)
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let steps = vec![
        act(move |page| page.click(add)),
        act(move |page| {
            page.click(add);
            page.click(add);
        }),
        act(move |page| page.click(clear)),
        act(move |page| {
            page.click(add);
            page.click(clear);
        }),
        set("count", int(7)),
    ];
    compare_letters("testAPageDrawnByRustTellsOfEveryChangeOnceAndInOrder", page, expected, steps, [0, 22, 16, 16], still);
}

#[test]
fn a_page_in_a_part_of_another_page_tells_the_same() {
    let page = r#"
        state count = 0
        state box = null
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40 + count * 10, height: 20).onTap { count += 1 }.onChange(of: count) { emit("count", newValue) }.geometry($box).onChange { emit("wide", newValue.width) }
            if count > 0 { Rect().fill(.blue).frame(width: 60, height: 20).onAppear { emit("in") }.onDisappear { emit("out") } }
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let _guard = exclusive();
    let whole = r#"VStack { Text("Above"); Media("screen:part").frame(width: 160, height: 120) }"#;
    let mut page = Page::open(page, [160., 120.]);
    page.around = Some((Page::open(whole, SIZE).into(), "screen:part"));
    let expected: &[&[&str]] = &[&["wide 40"], &["count 1", "in", "wide 50"], &["count 0", "out", "wide 40"]];
    follow("testAPageInAPartOfAnotherPageTellsTheSame", page, expected, vec![click(10., 10.), set("count", int(0))], [81, 28, 37, 16]);
}

#[test]
fn an_action_that_waits_wakes_the_window_for_its_time() {
    let page = r#"ZStack { Rect().fill(.red).frame(width: 40, height: 20).onAppear { after(0.02) { emit("later") } } }"#;
    let mut page = Page::open(page, SIZE);
    let seen = [0., 1., 2., 3.].map(|frame| {
        page.frame(frame / 60.);
        (std::mem::take(&mut page.calls), ((page.wake - page.now) * 1000.).round())
    });
    assert_eq!(seen, [(vec![], 20.), (vec![], 3.), (vec!["later".to_string()], f64::INFINITY), (vec![], f64::INFINITY)]);
}

#[test]
fn a_page_tells_where_a_view_lies() {
    let page = r#"
        state wide = 40
        state box = null
        state shown = true
        VStack(alignment: .leading, spacing: 0) {
            if shown { Rect().fill(.blue).frame(width: 20, height: 30) }
            Rect().fill(.red).frame(width: wide, height: 20).onTap { wide += 15 }.geometry($box).onChange { emit("box", newValue.width, newValue.rootY) }
            Text("\(box?.width ?? 0)")
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let still = r#"
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 55, height: 20)
            Text("55")
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let steps = vec![click(10., 40.), set("shown", flag(false)), set("shown", flag(false))];
    let expected: &[&[&str]] = &[&["box 40 30"], &["box 55 30"], &["box 55 0"], &[]];
    compare_letters("testAPageDrawnByRustTellsWhereAViewLies", page, expected, steps, [0, 20, 16, 16], still);
}

#[test]
fn a_press_ends_on_a_view_that_becomes_busy() {
    let page = r#"
        state waits = false
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40, height: 20).onTap { emit("sent") }.busy(waits)
            Button { Rect().fill(.blue).frame(width: 40, height: 20) }.onTap { emit("pressed") }.busy(waits)
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let (send, press) = ([10., 10.], [10., 30.]);
    let both = move |page: &mut Page| {
        page.click(send);
        page.click(press);
    };
    compare("testAPressOnAViewThatBecomesBusyEndsOnAPageDrawnByRust", page, &[&[], &["sent", "pressed"], &[], &[], &[], &["sent", "pressed"]], vec![
        act(both),
        act(move |page| {
            page.down(press);
            page.set("waits", flag(true));
        }),
        act(move |page| page.up(press)),
        act(move |page| {
            both(page);
            page.set("waits", flag(false));
        }),
        act(both),
    ]);
}

#[test]
fn a_view_that_becomes_busy_under_the_pointer_looks_and_acts_as_recorded() {
    let page = r##"
        state waits = false
        VStack(alignment: .leading, spacing: 0) {
            Text("Send").frame(width: 100, height: 40).background("#dddddd").pressColor(.red).onTap { emit("sent") }.busy(waits)
            Button { Rect().fill(.blue).frame(width: 100, height: 40) }.onTap { emit("pressed") }.busy(waits)
            Spacer()
        }.fillWidth().fillHeight()
    "##;
    let _guard = exclusive();
    let name = "testAViewThatBecomesBusyUnderThePointerLooksAndActsTheSame";
    let known = recorded(name);
    let mut runs = known.iter();
    let mut film = |x, y| {
        let at = [x, y];
        let steps = || {
            let (press, lift) = (|| act(move |page| page.down(at)), || act(move |page| page.up(at)));
            vec![
                act(move |page| page.hover(at)), press(), rest(), set("waits", flag(true)), rest(), lift(), rest(),
                press(), lift(), set("waits", flag(false)), rest(), press(), lift(), rest(),
            ]
        };
        (0..=steps().len()).map(|count| {
            let known = runs.next().unwrap();
            let (calls, picture) = play(Page::open(page, SIZE), steps().into_iter().take(count).collect());
            assert_eq!(calls, known.calls, "after step {count}");
            same(&format!("{name} {y} {count}"), &picture, &known.picture, [0, 12, 30, 16]);
            assert_eq!(calls.concat().len(), usize::from(count >= 13), "after step {count}");
            picture
        }).collect::<Vec<_>>()
    };
    film(50., 20.);
    let button = film(50., 60.);
    assert_ne!(button[3], button[1]);
    assert_eq!(button[5], button[1]);
    assert!(runs.next().is_none());
}
