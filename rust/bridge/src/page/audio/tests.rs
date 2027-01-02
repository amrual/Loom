use super::*;
use crate::page::{
    Output, answer, find,
    host::{Asker, FUNCTION},
    library, motion_tests, open_hosted, perform, queries,
};
use crate::sounds::{self, Speaker, tests as desk};
use loom_audio_payload::Payload;
use loom_render::scene_pictures::ScenePictures;
use loom_runtime::{model::SlotId, session::Event};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

const APP: u32 = 2;
const USER: u32 = 1;
const UNTRUSTED: u32 = 0;

#[derive(Default)]
struct Program {
    is_silent: bool,
    unanswered: usize,
    scope: Option<String>,
    files: HashMap<String, Vec<u8>>,
    is_slow: bool,
    questions: usize,
    asked: Vec<String>,
    tickets: Vec<(String, u64)>,
    followed: HashMap<u64, (bool, Option<String>)>,
}

impl Program {
    fn view(&self) -> (bool, Option<String>) {
        (!self.is_silent, self.scope.clone())
    }
}

thread_local! {
    static PROGRAM: RefCell<Program> = RefCell::default();
}

fn program<R>(work: impl FnOnce(&mut Program) -> R) -> R {
    PROGRAM.with_borrow_mut(work)
}

fn pack(value: Input<'_>) -> Vec<u8> {
    let mut w = Writer(b"LPI1".to_vec());
    library::input(&mut w, value).unwrap();
    w.0
}

extern "C" fn program_answers(_: u64, kind: u32, request: u64, length: usize) {
    if kind != FUNCTION {
        return crate::page::host::tests::native(17, kind, request, length);
    }
    let question = find::<Vec<u8>>(request).unwrap();
    let length = u32::from_le_bytes(question[..4].try_into().unwrap()) as usize;
    assert_eq!(&question[4..4 + length], b"audio.source");
    let args = [b"LPI1\x06", &question[4 + length..]].concat();
    let wanted = packet(&args, |args| match list(args)? {
        &[Input::Int(session)] => {
            follow(session as u64);
            Some(None)
        }
        &[Input::Int(_), Input::Text(name), Input::Int(ticket)] => {
            Some(Some((name.to_owned(), ticket as u64)))
        }
        _ => None,
    });
    let bytes = program(|program| {
        program.questions += 1;
        let (name, ticket) = wanted.unwrap()?;
        program.asked.push(name.clone());
        if program.is_slow {
            program.tickets.push((name, ticket));
            return None;
        }
        let file = program.files.get(&name).cloned();
        Some((ticket, file.unwrap_or_default()))
    });
    if let Some((ticket, bytes)) = bytes {
        assert!(sounds::deliver(ticket, &bytes));
    }
    let reply = program(|program| {
        if program.unanswered > 0 {
            program.unanswered -= 1;
            return pack(Input::Null);
        }
        let scope = program.scope.as_deref().map_or(Input::Null, Input::Text);
        pack(Input::List(&[Input::Bool(!program.is_silent), scope]))
    });
    assert!(crate::page::host::answer(request, Some(&reply)));
}

fn follow(session: u64) {
    program(|program| program.followed.insert(session, program.view()));
}

fn tell_changes() {
    let changes = program(|program| {
        let now = program.view();
        let followed = program.followed.iter_mut();
        let changed = followed.filter(|(_, known)| **known != now);
        let told = changed.map(|(&session, known)| {
            known.clone_from(&now);
            session
        });
        (told.collect::<Vec<_>>(), now.0)
    });
    for session in changes.0 {
        sounds::watch(session, true, changes.1, true);
    }
}

fn file(frames: usize, level: f32) -> Vec<u8> {
    payload(vec![level; frames])
}

fn tone(hertz: f64) -> Vec<u8> {
    let turn = hertz * std::f64::consts::TAU / 48_000.;
    payload(
        (0..48_000)
            .map(|at| (f64::from(at) * turn).sin() as f32 / 2.)
            .collect(),
    )
}

fn payload(samples: Vec<f32>) -> Vec<u8> {
    Payload {
        rate: 48_000,
        channels: 1,
        frames: samples.len() as _,
        samples,
    }
    .encode()
    .unwrap()
}

struct Screen {
    page: u64,
    speaker: Arc<Speaker>,
    scenes: RefCell<ScenePictures>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        assert!(crate::free(self.page));
    }
}

impl Screen {
    fn show(source: &str) -> Self {
        Self::open(source, APP)
    }

    fn open(source: &str, trust: u32) -> Self {
        Self::open_with(source, trust, 0)
    }

    fn open_with(source: &str, trust: u32, flags: i64) -> Self {
        let speaker = desk::own().unwrap_or_else(desk::offline);
        let numbers = |numbers: &[f64]| {
            numbers
                .iter()
                .copied()
                .map(Input::Double)
                .collect::<Vec<_>>()
        };
        let settings = [
            numbers(&[200., 100., 0., 1., 2.]),
            vec![Input::Int(flags), Input::Null, Input::Int(1)],
        ]
        .concat();
        let queries = ["audio.duration", "audio.playing", "audio.voices"].map(|name| {
            let most = i64::from(name != "audio.voices");
            [
                Input::Text(name),
                Input::Int(0),
                Input::Int(0),
                Input::Int(most),
                Input::Int(most),
            ]
        });
        let actions = [
            "play",
            "playAt",
            "playOn",
            "start",
            "stop",
            "set",
            "stopAll",
            "pause",
            "resume",
            "preload",
            "music",
            "stopMusic",
            "volume",
        ];
        let actions = actions.map(|name| format!("audio.{name}"));
        let actions = actions.each_ref().map(|name| {
            [
                Input::Text(name),
                Input::Int(1),
                Input::Int(0),
                Input::Int(0),
                Input::Int(5),
            ]
        });
        let bindings: Vec<_> = queries
            .iter()
            .chain(&actions)
            .map(|bound| Input::List(bound))
            .collect();
        let color = numbers(&[0.1, 0.2, 0.3, 1.]);
        let colors = [Input::List(&color)];
        let backdrop = [
            vec![Input::Int(0), Input::Int(3)],
            numbers(&[0., 50., 0., 0.]),
            vec![Input::List(&colors)],
        ]
        .concat();
        let config = pack(Input::List(&[
            Input::List(&settings),
            Input::List(&bindings),
            Input::List(&[]),
            Input::Record(&[]),
            Input::List(&backdrop),
        ]));
        let document = motion_tests::test_document(source);
        let opened = open_hosted(
            Some(&document),
            trust,
            Some(&config),
            Asker::new(1, program_answers),
        );
        assert_eq!(opened.state, crate::DONE);
        let screen = Self {
            page: opened.id,
            speaker,
            scenes: RefCell::default(),
        };
        screen.frame(0.);
        screen
    }

    fn work<R>(&self, work: impl FnOnce(&mut LivePage) -> R) -> R {
        let mut result = None;
        let reply = answer(self.page, |guard, _| {
            result = Some(work(guard.as_mut()?));
            Some(crate::LoomBridgeAnswer::empty(crate::DONE))
        });
        assert_eq!(reply.state, crate::DONE);
        result.unwrap()
    }

    fn step(&self, now: f64, events: &[Event<'_>]) {
        tell_changes();
        self.work(|live| {
            live.surface.now = now;
            perform(live, live.surface, events, &[], Output::Advance).unwrap();
            let snapshot = live.page.snapshot().unwrap();
            self.scenes
                .borrow_mut()
                .prepare_frame(&snapshot, 1., true)
                .unwrap();
        });
    }

    fn frame(&self, now: f64) {
        self.step(now, &[]);
    }

    fn set(&self, slot: u32, value: Input<'_>) {
        let now = self.work(|live| live.surface.now);
        self.step(now, &[Event::Set(SlotId(slot), value)]);
    }

    fn call(&self, name: &str) {
        let now = self.work(|live| live.surface.now);
        self.step(now, &[Event::Handler(name, &[])]);
    }

    fn wheel(&self, [x, y]: [f64; 2], dy: f64) {
        let now = self.work(|live| live.surface.now);
        let [x, y] = [Input::Double(x), Input::Double(y)];
        let surface = [
            Input::Int(200),
            Input::Int(100),
            Input::Double(now),
            Input::Int(1),
            Input::Int(2),
            Input::Int(0),
            Input::Null,
            Input::Int(1),
        ];
        let turn = [
            Input::Int(3),
            x,
            y,
            Input::Int(0),
            Input::Double(dy),
            Input::Int(0),
            Input::Int(0),
            Input::Bool(true),
            Input::Int(0),
            Input::Bool(false),
        ];
        let lists = [
            Input::List(&surface),
            Input::List(&[]),
            Input::List(&[x, y, Input::Int(0)]),
            Input::List(&[Input::List(&turn)]),
        ];
        let packet = pack(Input::List(&lists));
        let reply = crate::page::interaction::dispatch(self.page, Some(&packet));
        assert_eq!(reply.state, crate::DONE);
        assert!(crate::free(reply.id));
    }

    fn click(&self, x: f64, y: f64) {
        let now = self.work(|live| live.surface.now);
        let [x, y] = [x, y].map(Input::Double);
        let surface = [Input::Int(200), Input::Int(100), Input::Double(now), Input::Int(1), Input::Int(2), Input::Int(0), Input::Null, Input::Int(1)];
        for touch in [
            &[Input::Int(0), x, y, Input::Int(1)][..],
            &[Input::Int(1), x, y, Input::Null, Input::Bool(false)],
        ] {
            let packet = pack(Input::List(&[
                Input::List(&surface),
                Input::List(&[]),
                Input::List(&[x, y, Input::Int(0)]),
                Input::List(&[Input::List(touch)]),
            ]));
            let reply = crate::page::interaction::dispatch(self.page, Some(&packet));
            assert_eq!(reply.state, crate::DONE);
            assert!(crate::free(reply.id));
        }
    }

    fn room(&self) -> u64 {
        self.work(|live| live.library.sound().unwrap().room().1)
    }

    fn session<R>(&self, work: impl FnOnce(&mut loom_audio_mixer::Session<'_>) -> R) -> R {
        self.speaker.with(self.room(), work)
    }

    fn voices(&self) -> usize {
        self.session(|session| session.active_voices())
    }

    fn is_playing(&self, key: &str) -> bool {
        self.session(|session| session.is_playing(key))
    }

    fn song(&self) -> String {
        self.session(|session| session.song().to_owned())
    }

    fn settings(&self) -> Settings {
        self.session(|session| session.settings())
    }

    fn levels(&self) -> [f32; 2] {
        desk::render(&self.speaker, 0.05);
        desk::render(&self.speaker, 0.1)
    }

    fn turns(&self) -> f32 {
        let [left, right] = self.levels();
        right / left
    }

    fn place(&self, name: &str) -> Option<Place> {
        self.work(|live| {
            let snapshot = live.page.snapshot().unwrap();
            let turn = Turn {
                seat: live.library.sound().unwrap(),
                snapshot: &snapshot,
                source: OnceCell::new(),
            };
            turn.place(turn.named(name).unwrap())
        })
    }

    fn ear(&self) -> [f32; 2] {
        self.work(|live| {
            let snapshot = live.page.snapshot().unwrap();
            let turn = Turn {
                seat: live.library.sound().unwrap(),
                snapshot: &snapshot,
                source: OnceCell::new(),
            };
            match live.audio.listener.and_then(|index| turn.place(index)) {
                Some(Place::Flat(at)) => at,
                _ => live.audio.ear,
            }
        })
    }

    fn deliver(&self, name: &str, bytes: &[u8]) {
        let found = program(|program| {
            let at = program
                .tickets
                .iter()
                .position(|(asked, _)| asked == name)
                .unwrap();
            program.tickets.remove(at).1
        });
        assert!(sounds::deliver(found, bytes));
    }

    fn watch(&self, is_visible: bool) -> bool {
        self.speaker.watch(
            self.room(),
            false,
            program(|program| !program.is_silent),
            is_visible,
        )
    }
}

fn flat(place: Option<Place>) -> [f32; 2] {
    match place {
        Some(Place::Flat(at)) => at,
        place => panic!("{place:?}"),
    }
}

#[test]
fn a_handler_plays_a_sound() {
    let screen = Screen::show(
        r#"
import audio
on hit() { audio.play("builtin:blip") }
Rect().frame(width: 200, height: 100)
"#,
    );
    assert_eq!(screen.voices(), 0);
    assert_eq!(program(|program| program.questions), 0);
    screen.call("hit");
    assert_eq!(screen.voices(), 1);
    assert!(desk::render(&screen.speaker, 0.05)[0] > 0.01);
    assert!(program(|program| program.asked.is_empty()));
    assert_eq!(screen.work(|live| live.page.session().effects().len()), 0);
}

#[test]
fn a_loop_follows_its_state() {
    let screen = Screen::show(
        r#"
state on = false
Rect().frame(width: 200, height: 100).sound("builtin:engine", loop: true, playing: on, fade: 0)
"#,
    );
    for on in [true, false, true] {
        screen.set(0, Input::Bool(on));
        assert_eq!(screen.voices(), usize::from(on));
        assert_eq!(screen.levels()[0] > 0.01, on);
    }
}

#[test]
fn a_loop_that_becomes_an_effect_stops() {
    let screen = Screen::show(
        r#"
state repeats = true
Rect().frame(width: 200, height: 100).sound("builtin:blip", loop: repeats, trigger: repeats, fade: 0)
"#,
    );
    assert_eq!(screen.voices(), 1);
    screen.set(0, Input::Bool(false));
    assert_eq!(screen.voices(), 1);
    desk::render(&screen.speaker, 1.);
    assert_eq!(screen.voices(), 0);
}

#[test]
fn every_new_row_plays_its_sound_and_a_moved_row_keeps_it() {
    let rows = |sound: &str| {
        format!(
            "state shown = []\nVStack {{ for row in shown key row {{ Rect().frame(width: 10, height: 10).sound({sound}) }} }}"
        )
    };
    let show = |screen: &Screen, rows: &[i64]| {
        let rows: Vec<_> = rows.iter().copied().map(Input::Int).collect();
        screen.set(0, Input::List(&rows));
    };
    let screen = Screen::show(&rows(r#""builtin:blip""#));
    for step in 0..10 {
        show(&screen, &[step * 2]);
        show(&screen, &[step * 2 + 1]);
        assert_eq!(screen.voices(), 2);
        assert!(screen.levels()[0] > 0.01);
        desk::render(&screen.speaker, 0.5);
        assert_eq!(screen.voices(), 0);
        show(&screen, &[step * 2 + 1]);
        assert_eq!(screen.voices(), 0);
    }
    let screen = Screen::show(&rows(r#""builtin:hum", loop: true, fade: 0"#));
    show(&screen, &[1, 2]);
    let targets = || screen.session(|session| session.targets().collect::<Vec<_>>());
    let before = targets();
    for order in [[2, 1], [1, 2], [2, 1]] {
        show(&screen, &order);
        assert_eq!(targets(), before);
    }
    show(&screen, &[3]);
    assert_eq!(screen.voices(), 1);
    assert!(!before.contains(&targets()[0]));
}

#[test]
fn a_shown_sound_follows_its_trigger() {
    let screen = Screen::show(
        r#"
state hits = 0
state on = true
VStack { Rect().frame(width: 20, height: 20).sound("builtin:blip", trigger: hits, playing: on, spatial: false) }
"#,
    );
    assert_eq!(screen.voices(), 0);
    for (hits, plays) in [(1, true), (1, false), (2, true)] {
        screen.set(0, Input::Int(hits));
        assert_eq!(screen.voices(), usize::from(plays));
        desk::render(&screen.speaker, 0.5);
    }
    screen.set(1, Input::Bool(false));
    screen.set(0, Input::Int(3));
    screen.set(1, Input::Bool(true));
    assert_eq!(screen.voices(), 0);
}

#[test]
fn a_view_is_heard_where_it_is_seen() {
    let screen = Screen::show(
        r#"
ZStack { Rect().frame(width: 20, height: 20).id("horn").sound("builtin:hum", loop: true).offset(x: 40, y: 10) }.frame(width: 200, height: 100)
"#,
    );
    assert_eq!(flat(screen.place("horn")), [140., 60.]);
    assert_eq!(screen.settings().range, 200.);
    assert_eq!(screen.ear(), [100., 50.]);
    let turned = Screen::show(
        r#"
ZStack {
    ZStack { Rect().frame(width: 20, height: 20).id("horn").offset(x: 40) }.frame(width: 100, height: 100).rotation(90)
}.frame(width: 200, height: 100).sound("builtin:hum", loop: true)
"#,
    );
    let [x, y] = flat(turned.place("horn"));
    assert!((x - 100.).abs() < 0.01 && (y - 90.).abs() < 0.01, "{x} {y}");
}

#[test]
fn a_scrolled_view_is_heard_where_it_is_seen() {
    let screen = Screen::show(
        r#"
import scroll
on down() { scroll.toOffset("list", 250) }
ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 300); Rect().frame(width: 50, height: 50).id("horn") } }
    .id("list").frame(width: 200, height: 100).audio(volume: 1)
"#,
    );
    let [_, before] = flat(screen.place("horn"));
    assert_eq!(before, 325.);
    screen.call("down");
    for frame in 1..80 {
        screen.frame(f64::from(frame) / 60.);
    }
    let [_, after] = flat(screen.place("horn"));
    assert_eq!(after, 75.);
}

#[test]
fn a_row_that_a_wheel_brings_is_heard_where_it_is_seen() {
    let screen = Screen::show(
        r#"
ScrollView { List { for i in range(0, 60) key i {
    if i == 31 { Rect().frame(width: 40, height: 40).id("row").sound("builtin:hum", loop: true) }
    else { Rect().frame(width: 40, height: 40) }
} } }.frame(width: 200, height: 100)
"#,
    );
    let row = |screen: &Screen| {
        screen.work(|live| {
            let at = live.page.named_instance("row")?;
            let snapshot = live.page.snapshot().unwrap();
            Some(snapshot.session.instances().get(at as usize)?.identity.0)
        })
    };
    assert_eq!((row(&screen), screen.voices()), (None, 0));
    screen.wheel([100., 50.], -1200.);
    for frame in 1..4 {
        screen.frame(f64::from(frame) / 10.);
    }
    assert_eq!(flat(screen.place("row")), [100., 60.]);
    assert_eq!(screen.voices(), 1);
    let target = screen.session(|session| session.targets().next());
    assert_eq!(target, row(&screen));
    let at = |y: f64| {
        let source = r#"
ZStack(alignment: .top) { Rect().frame(width: 40, height: 40).offset(y: TOP).sound("builtin:hum", loop: true) }
    .frame(width: 200, height: 100, alignment: .top)
"#;
        Screen::show(&source.replace("TOP", &(y - 20.).to_string())).levels()
    };
    let [left, right] = screen.levels();
    drop(screen);
    let is_heard_at = |y: f64| {
        let [other_left, other_right] = at(y);
        (left - other_left).abs() < 0.001 && (right - other_right).abs() < 0.001
    };
    assert!(
        left > 0.01 && is_heard_at(60.),
        "{left} {right} {:?}",
        [20., 60., 100.].map(at)
    );
    assert!(!is_heard_at(20.) && !is_heard_at(100.));
}

#[test]
fn a_sound_follows_its_body() {
    let screen = Screen::show(
        r#"
Physics(gravity: [0, 0], bounds: false) {
    Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.dynamic, velocity: [320, 0]).sound("builtin:engine", loop: true).id("horn")
}.frame(width: 200, height: 100)
"#,
    );
    assert_eq!(flat(screen.place("horn")), [20., 50.]);
    assert!((screen.turns() - 0.2).abs() < 0.01);
    for frame in 1..=30 {
        screen.frame(f64::from(frame) / 60.);
    }
    let [x, _] = flat(screen.place("horn"));
    assert!((x - 180.).abs() < 3., "{x}");
    let turns = 1. / screen.turns();
    assert!((turns - (1. - (x - 100.) / 100.)).abs() < 0.01, "{turns}");
}

#[test]
fn a_body_can_be_the_ear() {
    let screen = Screen::show(
        r#"
state ear = "ear"
Physics(gravity: [0, 0], bounds: false) {
    Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.static).sound("builtin:engine", loop: true)
    Circle().frame(width: 20, height: 20).offset(x: 20, y: 40).body(.kinematic, velocity: [60, 0]).id("ear")
}.frame(width: 200, height: 100).audio(listener: ear)
"#,
    );
    assert!((screen.ear()[0] - 30.).abs() < 0.01);
    let near = screen.turns();
    for frame in 1..=30 {
        screen.frame(f64::from(frame) / 60.);
    }
    assert!((screen.ear()[0] - 60.).abs() < 2.);
    assert!(screen.turns() < near);
    screen.set(0, Input::Text(""));
    assert_eq!(screen.ear(), [100., 50.]);
}

#[test]
fn a_body_in_a_moved_and_scaled_view_is_heard_where_it_is_seen() {
    let screen = Screen::show(
        r#"
VStack {
    Physics(gravity: [0, 0], bounds: false) {
        Circle().frame(width: 20, height: 20).offset(x: 10, y: 10).body(.static).sound("builtin:engine", loop: true).id("horn")
    }.frame(width: 100, height: 100)
}.frame(width: 100, height: 100).offset(x: 40).scale(0.5)
"#,
    );
    let [x, y] = flat(screen.place("horn"));
    assert!((x - 125.).abs() < 0.01 && (y - 35.).abs() < 0.01, "{x} {y}");
}

#[test]
fn a_body_is_heard_where_its_camera_shows_it() {
    for zoom in [1., 2.] {
        let screen = Screen::show(&format!(
            r#"
import p2d
VStack {{ Physics(bounds: false, camera: .fixed(at: [600, 50], zoom: {zoom})) {{
    Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static).id("bell")
    Rectangle().frame(width: 10, height: 10).offset(x: 615, y: 65).id("lamp")
    ZStack {{ Rectangle().frame(width: 10, height: 10).offset(x: 5, y: 0).id("deep") }}.frame(width: 10, height: 10)
}}.frame(width: 200, height: 100).id("world").audio(volume: 1) }}
"#
        ));
        let at = |name| flat(screen.place(name));
        let world = at("world");
        let from = |x: f32, y: f32| [world[0] + x * zoom, world[1] + y * zoom];
        for (name, seen) in [
            ("bell", from(0., 0.)),
            ("lamp", from(20., 20.)),
            ("deep", from(-590., -45.)),
        ] {
            let heard = at(name);
            let distance = (heard[0] - seen[0]).hypot(heard[1] - seen[1]);
            assert!(distance <= 0.6, "{name} {zoom} {heard:?} {seen:?}");
        }
    }
}

#[test]
fn a_paused_world_pauses_the_sound() {
    for world in ["Physics(paused: still)", "Scene3D(paused: still)"] {
        let screen = Screen::show(&format!(
            r#"
state still = false
VStack {{
    {world} {{ }}.frame(width: 100, height: 50)
    Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true)
}}
"#
        ));
        for still in [false, true, false] {
            screen.set(0, Input::Bool(still));
            assert_eq!(screen.levels()[0] == 0., still, "{world}");
        }
    }
    let screen = Screen::show(
        r#"
state held = false
Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true).audio(paused: held)
"#,
    );
    for held in [true, false] {
        screen.set(0, Input::Bool(held));
        assert_eq!(screen.levels()[0] == 0., held);
    }
}

#[test]
fn a_node_of_a_scene_is_heard_by_the_camera() {
    let screen = Screen::show(
        r#"
state x = 3
state ear = ""
Scene3D(camera: .perspective(position: [0, 0, 10], target: [0, 0, 0])) {
    Mesh(.box).position([x, 0, 0]).sound("builtin:engine", loop: true).id("horn")
    Mesh(.box).position([6, 0, 0]).id("hero")
}.frame(width: 200, height: 100).audio(listener: ear)
"#,
    );
    let expect = |x: f32, ear: [f32; 3]| {
        let offset = [x - ear[0], -ear[1], -ear[2]];
        let distance = offset.iter().map(|side| side * side).sum::<f32>().sqrt();
        let angle = (offset[0] / distance + 1.) * std::f32::consts::FRAC_PI_4;
        let turns = screen.turns();
        assert!((turns - angle.tan()).abs() < 0.02, "{x} {ear:?} {turns}");
    };
    assert_eq!(screen.place("horn"), Some(Place::Space([3., 0., 0.])));
    assert_eq!(screen.settings().range, 0.);
    expect(3., [0., 0., 10.]);
    screen.set(0, Input::Int(-4));
    assert_eq!(screen.place("horn"), Some(Place::Space([-4., 0., 0.])));
    expect(-4., [0., 0., 10.]);
    screen.set(1, Input::Text("hero"));
    screen.set(0, Input::Int(9));
    let [left, right] = screen.levels();
    assert!(right > left * 20., "{left} {right}");
}

#[test]
fn a_node_of_a_scene_is_silent_from_its_range_on() {
    for (own, page) in [
        (", range: 5", ""),
        (", range: 5", ".audio(range: 80)"),
        ("", ".audio(range: 5)"),
    ] {
        let screen = Screen::show(&format!(
            r#"
state far = 2
Scene3D(camera: .perspective(position: [0, 0, 10], target: [0, 0, 0])) {{
    Mesh(.box).position([0, 0, 10 - far]).sound("builtin:engine", loop: true{own})
}}.frame(width: 200, height: 100){page}
"#
        ));
        assert!(screen.levels()[0] > 0.01);
        screen.set(0, Input::Int(6));
        assert_eq!(screen.levels(), [0.; 2], "{own} {page}");
        screen.set(0, Input::Int(2));
        assert!(screen.levels()[0] > 0.01);
    }
}

#[test]
fn only_the_first_scene_is_heard() {
    let screen = Screen::show(
        r##"
VStack(spacing: 0) {
    Scene3D(background: "#000000") { Mesh(.box) }.frame(width: 200, height: 50)
    Scene3D(paused: true) { Mesh(.box).position([3, 0, 0]).sound("builtin:engine", loop: true).id("horn") }.frame(width: 200, height: 50)
}
"##,
    );
    assert!(screen.levels()[0] > 0.);
    assert_ne!(screen.place("horn"), Some(Place::Space([3., 0., 0.])));
}

#[test]
fn a_silent_page_has_no_session() {
    let screen = Screen::show(r#"Rect().frame(width: 200, height: 100).id("quiet")"#);
    assert_eq!(screen.work(|live| live.audio.has_sound), Some(false));
    assert!(screen.work(|live| live.library.sound().unwrap().heard(|_| ()).is_none()));
}

#[test]
fn every_sound_stops_when_its_page_is_replaced_or_closed() {
    let source = r#"
import audio
on all() {
    audio.play("builtin:engine")
    audio.start("hum", "builtin:hum")
    audio.music("builtin:music1")
}
Rect().frame(width: 200, height: 100).sound("builtin:engine", loop: true)
"#;
    for is_replaced in [false, true] {
        let screen = Screen::show(source);
        screen.call("all");
        assert!(screen.levels()[0] > 0.01);
        assert!(screen.is_playing("hum"));
        let speaker = screen.speaker.clone();
        let next = is_replaced.then(|| Screen::show("Rect().frame(width: 20, height: 20)"));
        drop(screen);
        desk::render(&speaker, 0.2);
        assert_eq!(desk::render(&speaker, 0.5), [0.; 2]);
        drop(next);
    }
}

#[test]
fn a_tap_plays_a_sound() {
    let screen = Screen::show(
        r#"
import audio
Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:blip") }
"#,
    );
    assert_eq!(desk::render(&screen.speaker, 0.1), [0.; 2]);
    screen.click(50., 50.);
    screen.frame(0.1);
    let loudest = desk::listen(&screen.speaker, 0.3).into_iter().fold(0., f32::max);
    assert!(loudest > 0.1, "{loudest}");
}

#[test]
fn a_page_that_closes_is_silent() {
    let screen =
        Screen::show(r#"Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true)"#);
    let speaker = screen.speaker.clone();
    assert!(screen.levels()[0] > 0.01);
    drop(screen);
    desk::render(&speaker, 0.2);
    assert_eq!(desk::render(&speaker, 0.1), [0.; 2]);
}

#[test]
fn the_program_decides_whether_a_page_is_heard() {
    program(|program| program.is_silent = true);
    let screen = Screen::show(
        r#"
import audio
on hit() { audio.play("builtin:coin") }
on song() { audio.music("builtin:music1") }
on quieter() { audio.volume("effects", 0.5) }
Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true)
"#,
    );
    screen.call("hit");
    screen.call("quieter");
    assert_eq!(
        (screen.voices(), screen.settings().volumes.effects),
        (0, 0.5)
    );
    program(|program| program.is_silent = false);
    screen.frame(0.1);
    assert_eq!(screen.voices(), 1);
    let questions = program(|program| program.questions);
    screen.frame(0.2);
    assert_eq!(program(|program| program.questions), questions);
    screen.call("song");
    desk::settle(&screen.speaker);
    assert_eq!(screen.song(), "builtin:music1");
    assert!(screen.watch(true));
    program(|program| program.is_silent = true);
    assert!(screen.watch(true));
    desk::render(&screen.speaker, 0.2);
    assert!(!screen.watch(true));
    assert_eq!((screen.voices(), screen.song()), (0, String::new()));
    screen.frame(0.3);
    assert_eq!(screen.voices(), 0);
    program(|program| program.is_silent = false);
    screen.frame(0.4);
    assert_eq!((screen.voices(), screen.song()), (1, String::new()));
}

#[test]
fn a_page_that_came_before_its_sounds_plays_them_when_they_are_given() {
    for trust in [APP, USER] {
        program(|program| *program = Program::default());
        let screen = Screen::open(
            r#"
VStack {
    Rect().frame(width: 20, height: 20).sound("tone", loop: true)
    Rect().frame(width: 20, height: 20).sound("builtin:hum", loop: true)
}.audio(music: "theme", crossfade: 0)
"#,
            trust,
        );
        assert_eq!((screen.voices(), screen.song()), (1, String::new()));
        screen.frame(0.1);
        assert_eq!(screen.voices(), 1);
        program(|program| {
            program.scope = Some("shop".into());
            for name in ["tone", "theme"] {
                program.files.insert(name.into(), file(4_800, 0.5));
            }
        });
        screen.frame(0.2);
        assert_eq!((screen.voices(), screen.song()), (2, "theme".into()));
        let questions = program(|program| program.questions);
        screen.frame(0.3);
        assert_eq!(program(|program| program.questions), questions);
        assert_eq!(screen.voices(), 2);
    }
}

#[test]
fn a_late_source_leaves_the_choice_of_a_handler() {
    for (action, song, voices) in [
        ("audio.stopMusic(0)", "", 2),
        (r#"audio.music("builtin:hum", 0)"#, "builtin:hum", 2),
        ("audio.stopAll()", "theme", 0),
        (r#"audio.stop("tone", 0)"#, "theme", 1),
        (r#"audio.stop("builtin:hum", 0)"#, "theme", 1),
    ] {
        for is_same_frame in [false, true] {
            program(|program| *program = Program::default());
            let screen = Screen::show(&format!(
                r#"
import audio
state track = "theme"
on act() {{ {action} }}
on again() {{ audio.music("theme", 0) }}
VStack {{
    Rect().frame(width: 20, height: 20).sound("tone", loop: true)
    Rect().frame(width: 20, height: 20).sound("builtin:hum", loop: true)
}}.audio(music: track, crossfade: 0)
"#
            ));
            let give = || {
                program(|program| {
                    program.scope = Some("shop".into());
                    for name in ["tone", "theme", "other"] {
                        program.files.insert(name.into(), file(4_800, 0.5));
                    }
                });
            };
            if is_same_frame {
                give();
                screen.step(0.1, &[Event::Handler("act", &[])]);
            } else {
                screen.call("act");
                let chosen = if song == "theme" { "" } else { song };
                assert_eq!(screen.song(), chosen);
                give();
            }
            for now in [0.2, 0.3] {
                screen.frame(now);
                desk::render(&screen.speaker, 0.1);
                assert_eq!(
                    (screen.voices(), screen.song().as_str()),
                    (voices, song),
                    "{action}"
                );
            }
            screen.call("again");
            assert_eq!(screen.song(), "theme");
            screen.set(0, Input::Text("other"));
            assert_eq!(screen.song(), "other");
        }
    }
}

#[test]
fn a_question_about_a_length_leaves_what_waits_for_the_source() {
    for asked in ["other", "tone", "theme"] {
        program(|program| *program = Program::default());
        let screen = Screen::show(&format!(
            r#"
import audio
state length = -1.0
on ask() {{ length = audio.duration("{asked}") ?? -1 }}
Rect().frame(width: 20, height: 20).sound("tone", loop: true).audio(music: "theme", crossfade: 0)
"#
        ));
        assert_eq!((screen.voices(), screen.song()), (0, String::new()));
        program(|program| {
            program.scope = Some("shop".into());
            for name in ["tone", "theme", "other"] {
                program.files.insert(name.into(), file(4_800, 0.5));
            }
        });
        screen.step(0.1, &[Event::Handler("ask", &[])]);
        for now in [0.2, 0.3] {
            screen.frame(now);
            assert_eq!(
                (screen.voices(), screen.song()),
                (1, "theme".into()),
                "{asked}"
            );
        }
    }
}

#[test]
fn a_declaration_that_joins_the_choice_of_a_handler_waits_for_the_source() {
    program(|program| *program = Program::default());
    let screen = Screen::show(
        r#"
import audio
state track = "theme"
on act() { audio.music("other", 0) }
Rect().frame(width: 20, height: 20).audio(music: track, crossfade: 0)
"#,
    );
    screen.call("act");
    screen.set(0, Input::Text("other"));
    assert_eq!(screen.song(), "");
    program(|program| {
        program.scope = Some("shop".into());
        program.files.insert("other".into(), file(4_800, 0.5));
    });
    screen.frame(0.2);
    assert_eq!(screen.song(), "other");
}

#[test]
fn a_source_without_rights_is_not_tried_in_every_frame() {
    program(|program| *program = Program::default());
    let screen = Screen::open(
        r#"Rect().frame(width: 20, height: 20).sound("tone", loop: true)"#,
        UNTRUSTED,
    );
    program(|program| program.scope = Some("shop".into()));
    screen.frame(0.1);
    let questions = program(|program| program.questions);
    for now in [0.2, 0.3] {
        screen.frame(now);
        assert_eq!(program(|program| program.questions), questions);
    }
    assert_eq!(
        (screen.voices(), program(|program| program.asked.len())),
        (0, 0)
    );
}

fn questions() -> (usize, usize) {
    program(|program| (program.questions, program.asked.len()))
}

const RESTLESS: &str = r#"
state frame = 0
state name = "tone"
VStack {
    Rect().frame(width: 20 + frame % 2, height: 20).sound(name, loop: true)
}.audio(music: "theme", crossfade: 0)
"#;

fn play_many_frames(screen: &Screen) {
    for frame in 1..=300 {
        screen.set(0, Input::Int(frame));
        screen.frame(frame as f64 / 60.);
        desk::settle(&screen.speaker);
    }
}

fn give(scope: Option<&str>, names: &[&str]) {
    program(|program| {
        program.scope = scope.map(str::to_owned);
        program.files = names
            .iter()
            .map(|&name| (name.to_owned(), file(4_800, 0.5)))
            .collect();
    });
}

#[test]
fn a_page_without_a_source_asks_nothing_until_one_is_given() {
    for (trust, files) in [(APP, 2), (USER, 0)] {
        program(|program| *program = Program::default());
        let screen = Screen::open(RESTLESS, trust);
        let asked = questions();
        assert_eq!(asked.1, files);
        play_many_frames(&screen);
        assert_eq!(questions(), asked);
        assert_eq!((screen.voices(), screen.song()), (0, String::new()));
        give(Some("shop"), &["tone", "theme"]);
        screen.frame(6.);
        assert_eq!((screen.voices(), screen.song()), (1, "theme".into()));
        let asked = questions();
        assert_eq!(asked.1, files + 2);
        play_many_frames(&screen);
        assert_eq!(questions(), asked);
    }
}

#[test]
fn a_source_without_the_sound_is_asked_once_until_it_or_the_name_changes() {
    for trust in [APP, USER] {
        program(|program| *program = Program::default());
        give(Some("shop"), &["other"]);
        let screen = Screen::open(RESTLESS, trust);
        let is_same = |names: &[&str]| program(|program| program.asked == names);
        assert!(is_same(&["theme", "tone"]));
        let asked = questions();
        play_many_frames(&screen);
        assert_eq!(questions(), asked);
        assert_eq!((screen.voices(), screen.song()), (0, String::new()));
        screen.set(1, Input::Text("other"));
        assert!(is_same(&["theme", "tone", "other"]));
        assert_eq!(screen.voices(), 1);
        screen.set(1, Input::Text("tone"));
        assert_eq!((screen.voices(), questions().1), (0, 3));
        give(Some("market"), &["tone", "theme"]);
        screen.frame(6.);
        assert_eq!((screen.voices(), screen.song()), (1, "theme".into()));
        assert!(is_same(&["theme", "tone", "other", "theme", "tone"]));
        let asked = questions();
        play_many_frames(&screen);
        assert_eq!(questions(), asked);
    }
}

#[test]
fn a_silenced_page_asks_nothing_until_it_may_be_heard() {
    for (name, scope) in [("tone", None), ("tone", Some("shop")), ("builtin:engine", None)] {
        program(|program| *program = Program::default());
        give(scope, &["tone"]);
        program(|program| program.is_silent = true);
        let screen = Screen::show(&RESTLESS.replace("tone", name));
        let asked = questions();
        assert_eq!(asked.1, 0);
        play_many_frames(&screen);
        assert_eq!((screen.voices(), questions()), (0, asked));
        for is_silent in [false, true, false] {
            program(|program| program.is_silent = is_silent);
            screen.frame(6.);
            desk::render(&screen.speaker, 0.2);
            let asked = questions();
            play_many_frames(&screen);
            assert_eq!(questions(), asked, "{name} {scope:?}");
            assert_eq!(screen.voices(), usize::from(!is_silent), "{name} {scope:?}");
            assert_eq!(screen.levels()[0] == 0., is_silent, "{name} {scope:?}");
        }
        assert_eq!(questions().1, usize::from(name == "tone"), "{name} {scope:?}");
    }
}

#[test]
fn a_view_as_wide_as_a_sound_is_long_asks_once() {
    let source = r#"
import audio
state frame = 0
VStack { Rect().frame(width: 20 + frame % 2 + (audio.duration("tone") ?? 0) * 100, height: 20) }
"#;
    let width = |screen: &Screen| {
        screen.work(|live| {
            let snapshot = live.page.snapshot().unwrap();
            let nodes = &snapshot.layout.layout.tree.nodes;
            nodes
                .iter()
                .map(|node| node.frame.width)
                .fold(200., f64::min)
        })
    };
    for trust in [APP, USER] {
        for (is_silent, scope, has_file, asked) in [
            (false, Some("shop"), false, (2, 1)),
            (false, Some("shop"), true, (2, 1)),
            (true, Some("shop"), true, (1, 0)),
            (
                false,
                None,
                false,
                if trust == APP { (2, 1) } else { (1, 0) },
            ),
        ] {
            program(|program| *program = Program::default());
            give(scope, if has_file { &["tone"] } else { &[] });
            program(|program| program.is_silent = is_silent);
            let screen = Screen::open(source, trust);
            assert_eq!(questions(), asked);
            play_many_frames(&screen);
            assert_eq!(questions(), asked);
            let is_known = has_file && !is_silent;
            assert_eq!(width(&screen), if is_known { 30. } else { 20. });
            program(|program| program.is_silent = false);
            give(Some("market"), &["tone"]);
            screen.set(0, Input::Int(2));
            assert_eq!(width(&screen), 30.);
            let asked = (asked.0 + 2, asked.1 + 1);
            assert_eq!(questions(), asked);
            play_many_frames(&screen);
            assert_eq!(questions(), asked);
        }
        program(|program| {
            *program = Program::default();
            program.is_slow = true;
        });
        give(Some("shop"), &[]);
        let screen = Screen::open(source, trust);
        play_many_frames(&screen);
        assert_eq!((questions(), width(&screen)), ((2, 1), 20.));
        screen.deliver("tone", &file(4_800, 0.5));
        screen.set(0, Input::Int(2));
        assert_eq!((questions(), width(&screen)), ((2, 1), 30.));
    }
}

#[test]
fn a_page_that_asks_before_the_program_knows_it_asks_again() {
    let source = r#"
import audio
state frame = 0
Rect().frame(width: 20 + frame % 2 + (audio.duration("tone") ?? 0) * 100, height: 20).sound("builtin:engine", loop: true)
"#;
    for unanswered in [1, usize::MAX] {
        program(|program| *program = Program::default());
        give(Some("shop"), &["tone"]);
        program(|program| program.unanswered = unanswered);
        let screen = Screen::open(source, USER);
        play_many_frames(&screen);
        let (asked, files) = questions();
        assert_eq!(files, usize::from(unanswered == 1));
        assert!(asked < 5, "{asked}");
        assert_eq!(screen.voices(), files);
        play_many_frames(&screen);
        assert_eq!(questions(), (asked, files));
    }
}

#[test]
fn a_volume_that_changes_in_every_frame_asks_nothing() {
    let screen = Screen::show(
        r#"
import audio
state frame = 0
on start() { audio.start("k", "builtin:hum") }
on turn() { frame += 1; audio.set("k", 0.5 + frame % 2 * 0.1); audio.volume("effects", 0.5) }
Rect().frame(width: 20 + frame % 2, height: 20)
"#,
    );
    screen.call("start");
    assert_eq!(screen.voices(), 1);
    let before = questions();
    for _ in 0..300 {
        screen.call("turn");
    }
    assert_eq!(questions(), before);
}

#[test]
fn the_length_of_a_sound_that_is_not_there_is_not_asked_in_every_frame() {
    for sound in ["", ".sound(\"tone\", loop: true)"] {
        program(|program| *program = Program::default());
        give(Some("shop"), &[]);
        let screen = Screen::show(&format!(
            r#"
import audio
state frame = 0
VStack {{
    Rect().frame(width: 20 + frame % 2, height: 20){sound}
    Rect().frame(width: 30 + (audio.duration("tone") ?? 0) * 100, height: 20)
}}
"#
        ));
        let before = questions();
        assert_eq!(before.1, 1);
        play_many_frames(&screen);
        assert_eq!(questions(), before);
    }
}

#[test]
fn the_length_of_a_missing_sound_is_not_asked_for_even_when_the_page_wants_it_in_every_frame() {
    give(Some("shop"), &[]);
    let screen = Screen::show(
        r#"
import audio
state frame = 0
state long = 0.0
on ask() { frame += 1; long = audio.duration("tone") ?? -1 }
Rect().frame(width: 20 + frame % 2, height: 20).sound("tone", loop: true)
"#,
    );
    let long = || {
        screen.call("ask");
        screen.work(|live| {
            let session = live.page.session();
            session.values().double(session.state()[1]).unwrap()
        })
    };
    let before = questions();
    for _ in 0..300 {
        assert_eq!(long(), -1.);
    }
    assert_eq!(questions(), before);
    give(Some("market"), &["tone"]);
    assert_eq!(long(), 0.1);
}

#[test]
fn an_answer_of_the_old_source_never_reaches_the_new_one() {
    let source = r#"
import audio
on start() { audio.start("k", "tone") }
on song() { audio.music("tone", 0) }
on hit() { audio.play("tone") }
Rect().frame(width: 20, height: 20).audio(volume: 1)
"#;
    for old in [vec![], file(4_800, 0.), file(144_000, 0.)] {
        for action in ["start", "song", "hit"] {
            for is_called_again in [false, true] {
                program(|program| {
                    *program = Program::default();
                    program.is_slow = true;
                });
                give(Some("shop"), &[]);
                let screen = Screen::show(source);
                screen.call(action);
                let (_, first) = program(|program| program.tickets.pop().unwrap());
                program(|program| {
                    program.scope = Some("market".into());
                    program.files.clear();
                });
                screen.frame(0.1);
                assert_eq!(questions().1, 2);
                if is_called_again && action != "hit" {
                    screen.call(action);
                }
                assert_eq!(questions().1, 2);
                assert!(!sounds::deliver(first, &old));
                desk::settle(&screen.speaker);
                assert_eq!(screen.levels(), [0.; 2]);
                screen.deliver("tone", &file(48_000, 0.5));
                desk::settle(&screen.speaker);
                assert!(screen.levels()[0] > 0.3, "{action}");
            }
        }
    }
}

#[test]
fn a_file_that_is_still_read_never_reaches_a_new_source() {
    program(|program| {
        *program = Program::default();
        program.is_slow = true;
    });
    give(Some("shop"), &[]);
    let screen = Screen::show(r#"Rect().frame(width: 20, height: 20).sound("tone", loop: true)"#);
    screen.deliver("tone", &file(2_880_000, 0.));
    program(|program| program.scope = Some("market".into()));
    screen.frame(0.1);
    desk::settle(&screen.speaker);
    let new = program(|program| program.tickets.len());
    if new == 1 {
        assert_eq!(screen.voices(), 0);
        screen.deliver("tone", &file(48_000, 0.5));
        assert!(screen.levels()[0] > 0.3);
    } else {
        assert_eq!(screen.voices(), 1);
    }
}

#[test]
fn a_camera_that_follows_a_node_is_the_ear_of_its_scene() {
    let screen = Screen::show(
        r#"
Scene3D(camera: .follow("hero", offset: [0, 9, 0])) {
    Mesh(.box).position([2, 1, 0]).id("horn").sound("builtin:engine", loop: true)
    Mesh(.box).id("hero")
}.frame(width: 100, height: 100)
"#,
    );
    assert_eq!(screen.place("horn"), Some(Place::Space([2., 1., 0.])));
    let ear = screen.work(|live| live.page.session().scene_listener());
    let axes = [[0., 9., 0.], [0., -1., 0.], [0., 0., -1.]];
    assert_eq!(ear, Some((axes, false)));
}

#[test]
fn a_sound_moves_with_its_body_in_a_scene() {
    let screen = Screen::show(
        r#"
Scene3D(camera: .perspective(position: [0, 0, 10], target: [0, 0, 0]), gravity: [0, -10, 0]) {
    Mesh(.box).position([0, 3, 0]).body3d(.dynamic).id("horn").sound("builtin:engine", loop: true)
}.frame(width: 100, height: 100)
"#,
    );
    assert_eq!(screen.place("horn"), Some(Place::Space([0., 3., 0.])));
    for frame in 1..=30 {
        screen.frame(f64::from(frame) / 60.);
    }
    let Some(Place::Space([_, height, _])) = screen.place("horn") else {
        panic!("{:?}", screen.place("horn"));
    };
    assert!((1.6..2.).contains(&height), "{height}");
}

#[test]
fn a_missing_or_damaged_file_is_asked_for_once_in_every_scope() {
    for scope in ["app", "shop"] {
        for bytes in [None, Some(vec![1; 3]), Some(vec![1; 500 << 10])] {
            program(|program| {
                *program = Program::default();
                program.scope = Some(scope.into());
                program
                    .files
                    .extend(bytes.map(|bytes| ("tone".into(), bytes)));
            });
            let screen =
                Screen::show(r#"Rect().frame(width: 20, height: 20).sound("tone", loop: true)"#);
            for now in [0.1, 0.2, 0.3] {
                desk::settle(&screen.speaker);
                screen.frame(now);
                assert_eq!(program(|program| program.asked.len()), 1, "{scope}");
            }
        }
    }
}

#[test]
fn a_page_nobody_sees_is_paused() {
    let screen =
        Screen::show(r#"Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true)"#);
    for is_visible in [true, false, true] {
        assert!(screen.watch(is_visible));
        assert_eq!(screen.levels()[0] > 0., is_visible);
    }
}

#[test]
fn a_file_may_arrive_later() {
    let screen = Screen::show(
        r#"
import audio
on start() { audio.start("key", "ding") }
on gone() { audio.play("gone") }
on late() { audio.play("late") }
Rect().frame(width: 20, height: 20).audio(volume: 1)
"#,
    );
    program(|program| program.is_slow = true);
    screen.call("start");
    assert_eq!(screen.voices(), 0);
    screen.deliver("ding", &file(800, 0.5));
    assert!(screen.is_playing("key"));
    screen.call("gone");
    screen.deliver("gone", &[]);
    screen.call("gone");
    assert_eq!(program(|program| program.asked.clone()), ["ding", "gone"]);
    screen.call("late");
    let ticket = program(|program| program.tickets.pop().unwrap().1);
    drop(screen);
    assert!(!sounds::deliver(ticket, &file(1, 0.)));
}

#[test]
fn the_newest_start_of_a_key_wins_and_a_stopped_one_stays_silent() {
    let screen = Screen::show(
        r#"
import audio
on big() { audio.start("k", "big") }
on small() { audio.start("k", "small") }
on stop() { audio.stop("k", 0) }
on stopAll() { audio.stopAll() }
on set() { audio.set("k", 0.25, 1.5) }
Rect().frame(width: 20, height: 20).audio(volume: 1)
"#,
    );
    program(|program| program.is_slow = true);
    for stop in ["stop", "stopAll"] {
        screen.call("small");
        screen.call(stop);
    }
    screen.deliver("small", &file(4_800, 0.4));
    assert_eq!(screen.voices(), 0);
    screen.call("big");
    screen.call("small");
    let level = screen.levels()[0];
    assert!(level > 0.1);
    screen.deliver("big", &file(144_000, 0.1));
    desk::settle(&screen.speaker);
    assert_eq!((screen.voices(), screen.levels()[0]), (1, level));
    screen.call("set");
    assert!((screen.levels()[0] / level - 0.25).abs() < 0.01);
    screen.call("stop");
    assert_eq!(screen.voices(), 0);
}

#[test]
fn only_late_effects_expire_while_a_file_loads() {
    let screen = Screen::show(
        r#"
import audio
on early() { audio.playAt("big", [100, 50], 0.25); audio.playOn("hero", "big", 0.25) }
on hit() { audio.playAt("big", [100, 50], 0.75); audio.playOn("hero", "big", 0.75) }
on engine() { audio.start("engine", "big") }
on stop() { audio.stop("engine", 0) }
VStack { Rect().frame(width: 20, height: 20).id("hero") }.frame(width: 200, height: 100)
"#,
    );
    program(|program| program.is_slow = true);
    screen.call("early");
    screen.call("engine");
    desk::render(&screen.speaker, 0.5);
    screen.call("hit");
    assert_eq!(program(|program| program.asked.len()), 1);
    screen.deliver("big", &file(144_000, 0.1));
    desk::settle(&screen.speaker);
    assert_eq!(screen.voices(), 3);
    assert!(screen.is_playing("engine"));
    screen.call("stop");
    assert_eq!(screen.voices(), 2);
    for level in screen.levels() {
        assert!((level - 0.15).abs() < 0.002, "{level}");
    }
}

#[test]
fn a_loop_that_finishes_loading_uses_its_latest_volume_and_pitch() {
    for (page, volume, pitch) in [
        (
            r#"
state v = 1.0
on set() { v = 0.2 }
on back() { v = 1.0 }
Rect().frame(width: 20, height: 20).sound("tone", loop: true, volume: v, pitch: 2 - v, spatial: false)
"#,
            0.2,
            1.8,
        ),
        (
            r#"
import audio
on start() { audio.start("k", "tone", 1, 1) }
on set() { audio.set("k", 0.3, 1.5) }
on back() { audio.set("k", 1, 1) }
Rect().frame(width: 20, height: 20)
"#,
            0.3,
            1.5,
        ),
    ] {
        program(|program| {
            *program = Program::default();
            program.is_slow = true;
        });
        let screen = Screen::show(page);
        screen.call("start");
        screen.call("set");
        screen.deliver("tone", &tone(500.));
        let heard = || {
            desk::render(&screen.speaker, 0.2);
            let samples = desk::listen(&screen.speaker, 0.5);
            [500., 500. * pitch].map(|hertz| loudness(&samples, hertz))
        };
        let [usual, pitched] = heard();
        screen.call("back");
        let [full, rest] = heard();
        assert!(full > 0.1 && rest < full / 100., "{full} {rest}");
        assert!(usual < full / 100., "{usual} {full}");
        assert!(
            (pitched - full * volume).abs() < full / 100.,
            "{pitched} {full}"
        );
        assert_eq!((screen.voices(), questions().1), (1, 1));
    }
}

#[test]
fn a_page_that_is_silenced_stops_its_music_and_the_one_that_loads() {
    for is_told in [false, true] {
        program(|program| *program = Program::default());
        give(None, &["small"]);
        let screen = Screen::show(
            r#"
import audio
on small() { audio.music("small", 0) }
on big() { audio.music("big", 0) }
Rect().frame(width: 20, height: 20)
"#,
        );
        screen.call("small");
        assert!(screen.levels()[0] > 0.1);
        program(|program| program.is_slow = true);
        screen.call("big");
        assert_eq!(screen.song(), "small");
        let (_, ticket) = program(|program| program.tickets.pop().unwrap());
        program(|program| program.is_silent = true);
        if is_told {
            screen.frame(0.1);
        } else {
            screen.watch(true);
        }
        assert_eq!(screen.song(), "");
        assert_eq!(sounds::deliver(ticket, &file(144_000, 0.5)), !is_told);
        desk::settle(&screen.speaker);
        desk::render(&screen.speaker, 0.2);
        assert_eq!((screen.song(), screen.levels()), (String::new(), [0.; 2]));
    }
}

#[test]
fn a_loop_whose_view_goes_away_fades_for_its_own_time() {
    let screen = Screen::show(
        r#"
state show = true
VStack { if show { Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true, spatial: false, fade: 2) } }
"#,
    );
    assert_eq!(screen.voices(), 1);
    screen.set(0, Input::Bool(false));
    desk::render(&screen.speaker, 1.7);
    assert!(screen.levels()[0] > 0.);
    desk::render(&screen.speaker, 0.3);
    assert_eq!(screen.levels(), [0.; 2]);
}

#[test]
fn a_page_changes_its_settings_with_and_without_a_sound() {
    for emitter in [
        "",
        r#".sound("builtin:coin", trigger: hits, spatial: false)"#,
    ] {
        let screen = Screen::show(&format!(
            r#"
state shown = true
state hits = 0
VStack {{
    if shown {{ Rect().frame(width: 20, height: 20).audio(volume: 0.25) }}
    Rect().frame(width: 20, height: 20){emitter}
}}
"#
        ));
        let plays = usize::from(!emitter.is_empty());
        assert_eq!(
            (screen.settings().volumes.master, screen.voices()),
            (0.25, 0)
        );
        screen.set(1, Input::Int(1));
        assert_eq!(
            (screen.settings().volumes.master, screen.voices()),
            (0.25, plays)
        );
        screen.set(0, Input::Bool(false));
        assert_eq!(
            (screen.settings().volumes.master, screen.voices()),
            (1., plays)
        );
    }
}

#[test]
fn declared_music_yields_to_a_handler_until_it_changes() {
    program(|program| {
        for name in ["one", "two", "three"] {
            program.files.insert(name.into(), file(4_800, 0.25));
        }
    });
    for (action, song) in [
        (r#"audio.music("two", 0)"#, "two"),
        ("audio.stopMusic(0)", ""),
    ] {
        let screen = Screen::show(&format!(
            r#"
import audio
state track = "one"
state level = 1.0
state held = false
on act() {{ {action} }}
Rect().frame(width: 20, height: 20).audio(music: track, musicVolume: level, crossfade: 0, paused: held)
"#
        ));
        assert_eq!(screen.song(), "one");
        screen.call("act");
        assert_eq!(screen.song(), song);
        screen.set(1, Input::Double(0.5));
        assert_eq!(
            (screen.settings().volumes.music, screen.song().as_str()),
            (0.5, song)
        );
        for held in [true, false] {
            screen.set(2, Input::Bool(held));
            assert_eq!(screen.song(), song);
        }
        screen.set(0, Input::Text("three"));
        assert_eq!(screen.song(), "three");
    }
}

fn loudness(samples: &[f32], hertz: f64) -> f64 {
    let turn = hertz * std::f64::consts::TAU / 48_000.;
    let left = samples.iter().step_by(2).map(|&sample| f64::from(sample));
    let [sines, cosines] = left
        .enumerate()
        .fold([0.; 2], |[sines, cosines], (at, sample)| {
            let (sine, cosine) = (at as f64 * turn).sin_cos();
            [sines + sample * sine, cosines + sample * cosine]
        });
    sines.hypot(cosines) * 4. / samples.len() as f64
}

#[test]
fn a_playing_loop_follows_the_pitch_of_the_page() {
    program(|program| program.files.insert("tone".into(), tone(500.)));
    let screen = Screen::show(
        r#"
state pitch = 1.0
on higher() { pitch = 2 }
Rect().frame(width: 200, height: 100).sound("tone", loop: true, pitch: pitch, spatial: false)
"#,
    );
    let heard = || {
        desk::render(&screen.speaker, 0.1);
        let samples = desk::listen(&screen.speaker, 0.5);
        [500., 1000.].map(|hertz| loudness(&samples, hertz))
    };
    let [low, high] = heard();
    assert!(low > 0.1 && high < low / 100., "{low} {high}");
    let asked = questions();
    screen.call("higher");
    assert_eq!((screen.voices(), questions()), (1, asked));
    let [low_after, high_after] = heard();
    assert!((high_after - low).abs() < low / 100., "{high_after} {low}");
    assert!(low_after < low / 100., "{low_after} {low}");
    assert_eq!((screen.voices(), questions()), (1, asked));
}

#[test]
fn a_page_fades_from_one_track_to_the_next() {
    program(|program| {
        program.files.insert("one".into(), tone(500.));
        program.files.insert("two".into(), tone(1250.));
    });
    let screen = Screen::show(
        r#"
state track = "one"
on next() { track = "two" }
Rect().frame(width: 20, height: 20).audio(music: track, crossfade: 0.5)
"#,
    );
    let settle = || desk::settle(&screen.speaker);
    let heard = |wait: f64| {
        desk::render(&screen.speaker, wait);
        let samples = desk::listen(&screen.speaker, 0.1);
        [500., 1250.].map(|hertz| loudness(&samples, hertz))
    };
    settle();
    let [full, other] = heard(0.6);
    assert!(full > 0.1 && other < full / 100., "{full} {other}");
    screen.call("next");
    settle();
    assert_eq!(screen.song(), "two");
    let [first, second] = heard(0.2);
    for level in [first, second] {
        assert!(
            level > full / 5. && level < full * 0.9,
            "{first} {second} {full}"
        );
    }
    let [first, second] = heard(0.4);
    assert!(first < full / 100., "{first} {full}");
    assert!((second - full).abs() < full / 100., "{second} {full}");
}

#[test]
fn a_page_is_heard_as_loud_as_its_volumes_say() {
    program(|program| program.files.insert("tone".into(), tone(500.)));
    let screen = Screen::show(
        r#"
import audio
state own = 1.0
on half() { own = 0.5 }
on whole() { own = 1 }
on master() { audio.volume("master", 0.5) }
on effects() { audio.volume("effects", 0.5) }
Rect().frame(width: 200, height: 100).sound("tone", loop: true, volume: own, spatial: false).audio(volume: 0.8, effectsVolume: 0.5)
"#,
    );
    let alone = 0.5 / 2_f32.sqrt() * 0.8 * 0.5;
    let heard = |share: f32| {
        desk::render(&screen.speaker, 0.2);
        for level in screen.levels() {
            assert!(
                (level - alone * share).abs() < alone / 100.,
                "{level} {share}"
            );
        }
    };
    heard(1.);
    for (handler, share) in [
        ("half", 0.5),
        ("master", 0.25),
        ("effects", 0.125),
        ("whole", 0.25),
    ] {
        screen.call(handler);
        heard(share);
    }
    assert_eq!(screen.voices(), 1);
}

#[test]
fn a_page_is_heard_from_the_side_where_its_view_is() {
    program(|program| program.files.insert("tone".into(), tone(500.)));
    let screen = Screen::show(
        r#"
state x = 0.0
ZStack { Rect().frame(width: 20, height: 20).sound("tone", loop: true).offset(x: x) }.frame(width: 200, height: 100)
"#,
    );
    let full = 0.5 / 2_f32.sqrt();
    for (x, sides) in [
        (0., [1.; 2]),
        (50., [0.5, 1.]),
        (-50., [1., 0.5]),
        (0., [1.; 2]),
    ] {
        screen.set(0, Input::Double(x));
        desk::render(&screen.speaker, 0.2);
        let near = 1. - x.abs() as f32 / 200.;
        let gain = near * near * (3. - 2. * near);
        let wanted = sides.map(|side| side * gain * full);
        let heard = screen.levels();
        for (heard, wanted) in heard.into_iter().zip(wanted) {
            assert!((heard - wanted).abs() < full / 100., "{x} {heard} {wanted}");
        }
    }
    assert_eq!(screen.voices(), 1);
}

#[test]
fn a_song_loops_unless_the_page_says_a_false_value() {
    let ways = [
        ("", true),
        (", true", true),
        (", 1", true),
        (", 0.5", true),
        (", \"no\"", true),
        (", [0]", true),
        (", false", false),
        (", nil", false),
        (", 0", false),
        (", 0.0", false),
        (", \"\"", false),
        (", []", false),
    ];
    for (argument, loops) in ways {
        program(|program| *program = Program::default());
        give(None, &["tone"]);
        let screen = Screen::show(&format!(
            r#"
import audio
on song() {{ audio.music("tone", 0, 1{argument}) }}
Rect().frame(width: 20, height: 20)
"#
        ));
        screen.call("song");
        assert_eq!(screen.song(), "tone", "{argument}");
        desk::render(&screen.speaker, 0.5);
        assert_eq!(screen.song() == "tone", loops, "{argument}");
        assert_eq!(screen.levels()[0] > 0.1, loops, "{argument}");
    }
}

#[test]
fn a_changed_loop_reaches_the_playing_song() {
    program(|program| program.files.insert("song".into(), file(4_800, 0.25)));
    let screen = Screen::show(
        r#"
state looping = true
Rect().frame(width: 20, height: 20).audio(music: "song", loopMusic: looping, crossfade: 0)
"#,
    );
    desk::render(&screen.speaker, 0.5);
    assert_eq!(screen.song(), "song");
    screen.set(0, Input::Bool(false));
    desk::render(&screen.speaker, 0.5);
    assert_eq!(screen.song(), "");
}

fn config(modifier: &str, trust: Trust) -> Config {
    let screen = Screen::show(&format!(
        "state bad = \"nan\"\nstate gone = null\nstate five = 5\nRect().frame(width: 20, height: 20){modifier}.id(\"at\")"
    ));
    screen.work(|live| {
        let snapshot = live.page.snapshot().unwrap();
        let turn = Turn {
            seat: live.library.sound().unwrap(),
            snapshot: &snapshot,
            source: OnceCell::new(),
        };
        Config::read(
            turn.fields(turn.property(turn.named("at").unwrap(), AUDIO)),
            trust,
        )
    })
}

fn volumes(config: &Config) -> [f32; 3] {
    [
        config.volumes.master,
        config.volumes.music,
        config.volumes.effects,
    ]
}

#[test]
fn a_page_without_settings_has_the_usual_ones() {
    let usual = config("", Trust::App);
    assert_eq!(
        (volumes(&usual), usual.voices, usual.range, usual.rolloff),
        ([1.; 3], 32, None, 1.)
    );
    assert_eq!(
        (usual.is_binaural, usual.is_paused, usual.listener.as_str()),
        (false, false, "")
    );
    assert_eq!(
        (usual.music, usual.loops_music, usual.crossfade),
        (None, true, 1.)
    );
    let rights = [Trust::Untrusted, Trust::User, Trust::App].map(Rights::of);
    assert_eq!(rights.each_ref().map(|rights| rights.voices), [4, 16, 32]);
    assert_eq!(rights.each_ref().map(|rights| rights.volume), [0.5, 1., 1.]);
    assert_eq!(
        rights.each_ref().map(|rights| rights.emitters),
        [8, 64, 256]
    );
    assert_eq!(
        rights.each_ref().map(|rights| rights.has_music),
        [false, true, true]
    );
}

#[test]
fn every_setting_is_read() {
    let read = config(
        r#".audio(volume: 0.5, musicVolume: 0.25, effectsVolume: 0, voices: 12, range: 500, rolloff: 1.5, spatial: "hrtf", paused: true, listener: "hero", music: "builtin:music1", loopMusic: false, crossfade: 2.5)"#,
        Trust::App,
    );
    assert_eq!(
        (volumes(&read), read.voices, read.range, read.rolloff),
        ([0.5, 0.25, 0.], 12, Some(500.), 1.5)
    );
    assert_eq!(
        (read.is_binaural, read.is_paused, read.listener.as_str()),
        (true, true, "hero")
    );
    assert_eq!(
        (read.music.as_deref(), read.loops_music, read.crossfade),
        (Some("builtin:music1"), false, 2.5)
    );
    let settings = read.settings(
        Volumes {
            master: 0.5,
            effects: 1.,
            music: 0.5,
        },
        500.,
        Trust::App,
    );
    assert_eq!(
        settings.volumes,
        Volumes {
            master: 0.25,
            effects: 0.,
            music: 0.125
        }
    );
}

#[test]
fn a_song_is_declared_even_when_its_name_is_not_text() {
    let song = |modifier: &str| {
        let read = config(modifier, Trust::App);
        (read.music, read.loops_music)
    };
    assert_eq!(song(".audio(volume: 1)"), (None, true));
    for name in ["\"\"", "gone", "five"] {
        let modifier = format!(".audio(music: {name})");
        assert_eq!(song(&modifier), (Some(String::new()), true), "{name}");
    }
    for (value, loops) in [("gone", false), ("five - 5", false), ("five", true)] {
        let modifier = format!(".audio(loopMusic: {value})");
        assert_eq!(song(&modifier), (None, loops), "{value}");
    }
    let read = config(".audio(spatial: \"panning\", listener: five)", Trust::App);
    assert_eq!((read.is_binaural, read.listener.as_str()), (false, ""));
}

#[test]
fn numbers_outside_their_limits_are_clamped() {
    let high = config(
        ".audio(volume: 7, musicVolume: 1.01, effectsVolume: pow(10, 30), voices: pow(10, 30), range: pow(10, 30), rolloff: 9, crossfade: 31)",
        Trust::App,
    );
    assert_eq!(
        (volumes(&high), high.voices, high.range),
        ([1.; 3], 32, Some(1e30))
    );
    assert_eq!((high.rolloff, high.crossfade), (8., 30.));
    let low = config(
        ".audio(volume: -1, musicVolume: -0.01, effectsVolume: -pow(10, 30), voices: -4, range: -500, rolloff: -2, crossfade: -1)",
        Trust::App,
    );
    assert_eq!(
        (volumes(&low), low.voices, low.range),
        ([0.; 3], 1, Some(0.))
    );
    assert_eq!((low.rolloff, low.crossfade), (0., 0.));
    let voices = [
        ("2.9", Trust::App),
        ("0", Trust::App),
        ("9", Trust::Untrusted),
        ("3", Trust::Untrusted),
        ("40", Trust::User),
    ];
    let read =
        voices.map(|(voices, trust)| config(&format!(".audio(voices: {voices})"), trust).voices);
    assert_eq!(read, [2, 1, 4, 3, 16]);
}

#[test]
fn settings_that_are_not_numbers_are_the_usual_ones() {
    let read = config(
        ".audio(volume: bad, musicVolume: bad, effectsVolume: bad, voices: bad, range: bad, rolloff: bad, crossfade: bad)",
        Trust::App,
    );
    assert_eq!(
        (volumes(&read), read.voices, read.range),
        ([1.; 3], 32, None)
    );
    assert_eq!((read.rolloff, read.crossfade), (1., 1.));
    assert_eq!(config(".audio(volume: 1)", Trust::App).music, None);
    assert_eq!(
        config(".audio(music: \"\")", Trust::App).music.as_deref(),
        Some("")
    );
}

#[test]
fn a_handler_scales_the_declared_volumes() {
    let screen = Screen::show(
        r#"
import audio
state to = 4.0
on master() { audio.volume("master", 0.5) }
on music() { audio.volume("music", to) }
on effects() { audio.volume("effects", -4) }
on other() { audio.volume("ambience", 0.1) }
Rect().frame(width: 20, height: 20).audio(volume: 0.5, musicVolume: 0.25, effectsVolume: 0.75)
"#,
    );
    let volumes = || {
        let Volumes {
            master,
            effects,
            music,
        } = screen.settings().volumes;
        [master, music, effects]
    };
    assert_eq!(volumes(), [0.5, 0.25, 0.75]);
    for (handler, expected) in [
        ("master", [0.25, 0.25, 0.75]),
        ("music", [0.25, 0.25, 0.75]),
        ("effects", [0.25, 0.25, 0.]),
        ("other", [0.25, 0.25, 0.]),
    ] {
        screen.call(handler);
        assert_eq!(volumes(), expected, "{handler}");
    }
}

#[test]
fn an_untrusted_page_plays_only_the_known_sounds_quietly() {
    program(|program| program.files.insert("ding".into(), file(4_800, 0.5)));
    let source = r#"
import audio
on file() { audio.start("file", "ding") }
on known() { audio.start("known", "builtin:engine") }
on song() { audio.music("builtin:coin") }
Rect().frame(width: 20, height: 20).audio(volume: 1)
"#;
    let screen = Screen::open(source, UNTRUSTED);
    for handler in ["file", "known", "song"] {
        screen.call(handler);
    }
    assert_eq!(
        (
            screen.is_playing("file"),
            screen.is_playing("known"),
            screen.song()
        ),
        (false, true, String::new())
    );
    assert_eq!(
        (screen.settings().volumes.master, screen.settings().voices),
        (0.5, 4)
    );
    assert!(program(|program| program.asked.is_empty()));
    let screen = Screen::open(source, USER);
    screen.call("file");
    assert!(!screen.is_playing("file"));
    program(|program| program.scope = Some("plugin".into()));
    let screen = Screen::open(source, USER);
    screen.call("file");
    assert!(screen.is_playing("file"));
}

#[test]
fn names_that_can_never_be_files_are_not_asked_for() {
    let screen = Screen::show(
        r#"
import audio
state name = ""
on hit() { audio.play(name) }
Rect().frame(width: 20, height: 20)
"#,
    );
    let long = "x".repeat(201);
    for name in ["", "/etc/passwd", "a/b", r"a\b", ".hidden", &long] {
        screen.set(0, Input::Text(name));
        screen.call("hit");
    }
    assert!(program(|program| program.asked.is_empty()));
    screen.set(0, Input::Text(&long[1..]));
    screen.call("hit");
    assert_eq!(program(|program| program.asked.len()), 1);
}

#[test]
fn a_search_reads_what_plays_in_rows_that_were_never_built() {
    let screen = Screen::show(
        r#"
import audio
on song() { audio.start("hum", "builtin:hum") }
ScrollView { List { for i in range(0, 100) key i { if i == 97 { Text(audio.playing("hum") ? "loud" : "quiet") } else { Text("row") } } } }
"#,
    );
    let list = screen.work(|live| {
        let snapshot = live.page.snapshot().unwrap();
        let mut instances = snapshot.session.instances().iter();
        let list = instances.find(|at| snapshot.session.lazy_rows(at.identity).is_some());
        i64::from(list.unwrap().node.0)
    });
    let ask = |request: &[Input<'_>]| queries::query(screen.page, request).unwrap();
    let count = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap());
    let found = |word: &str| {
        let open = [
            Input::Text("findOpen"),
            Input::Int(list),
            Input::Text(word),
            Input::Int(1),
            Input::Bool(true),
        ];
        let id = i64::from(count(&ask(&open)[..4]));
        loop {
            let told = ask(&[Input::Text("findRows"), Input::Int(id), Input::Int(100)]);
            if count(&told[1..5]) == 100 {
                return count(&told[5..9]);
            }
        }
    };
    assert_eq!([found("quiet"), found("loud")], [1, 0]);
    screen.call("song");
    assert_eq!([found("quiet"), found("loud")], [0, 1]);
}

#[test]
fn a_page_reads_how_long_a_sound_is_and_what_plays() {
    let screen = Screen::show(
        r#"
import audio
state name = ""
state long = 0.0
state plays = false
state count = 0
on ask() { long = audio.duration(name) ?? -1; plays = audio.playing("k"); count = audio.voices() }
on start() { audio.start("k", "chime") }
Rect().frame(width: 20, height: 20)
"#,
    );
    let answers = || {
        screen.call("ask");
        screen.work(|live| {
            let session = live.page.session();
            let &[_, long, plays, count] = session.state() else {
                panic!()
            };
            (
                session.values().double(long).unwrap(),
                plays == Value::Bool(true),
                session.values().double(count).unwrap(),
            )
        })
    };
    program(|program| {
        program.files.insert("chime".into(), file(48_000, 0.5));
        program.files.insert("long".into(), file(4_800_000, 0.5));
    });
    let asked = || program(|program| program.asked.len());
    screen.set(0, Input::Text("chime"));
    assert_eq!((answers(), asked()), ((1., false, 0.), 1));
    assert_eq!((answers(), asked()), ((1., false, 0.), 1));
    screen.call("start");
    assert_eq!((answers(), asked()), ((1., true, 1.), 1));
    screen.set(0, Input::Text("late"));
    program(|program| program.is_slow = true);
    for _ in 0..3 {
        assert_eq!((answers().0, asked()), (-1., 2));
    }
    screen.deliver("late", &file(24_000, 0.5));
    assert_eq!((answers().0, asked()), (0.5, 2));
    screen.set(0, Input::Text("builtin:coin"));
    let coin = loom_audio_mixer::synth::make("coin").unwrap();
    let seconds = (coin.frames() as f64 / f64::from(coin.rate()) * 1000.).round() / 1000.;
    assert_eq!((answers().0, asked()), (seconds, 2));
}

#[test]
fn a_page_preloads_at_most_thirty_two_sounds() {
    let names = (0..40)
        .map(|at| format!("\"n{at}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let screen = Screen::show(&format!(
        r#"
import audio
on load() {{ audio.preload([{names}]) }}
Rect().frame(width: 20, height: 20)
"#
    ));
    program(|program| program.is_slow = true);
    screen.call("load");
    assert_eq!(program(|program| program.asked.len()), 32);
    assert_eq!(screen.voices(), 0);
}

#[test]
fn a_document_never_reaches_the_question_of_the_page() {
    let screen = Screen::show("Rect().frame(width: 20, height: 20).sound(\"builtin:coin\")");
    let before = program(|program| program.questions);
    screen.work(|live| {
        assert!(live.library.sound().unwrap().perform(
            "audio.source",
            &[],
            live.page.session().values()
        ))
    });
    screen.frame(0.1);
    assert_eq!(program(|program| program.questions), before);
}

#[test]
fn a_page_learns_the_length_of_a_long_file_when_it_is_read() {
    let screen = Screen::show(
        r#"
import audio
state name = ""
state long = 0.0
on ask() { long = audio.duration(name) ?? -1 }
Rect().frame(width: 20, height: 20)
"#,
    );
    program(|program| {
        program.files.insert("short".into(), file(48_000, 0.5));
        program.files.insert("long".into(), file(120_000, 0.5));
    });
    let seconds = |name| {
        screen.set(0, Input::Text(name));
        screen.call("ask");
        screen.work(|live| {
            let session = live.page.session();
            session.values().double(session.state()[1]).unwrap()
        })
    };
    assert_eq!(seconds("short"), 1.);
    seconds("long");
    desk::settle(&screen.speaker);
    assert_eq!(seconds("long"), 2.5);
    assert_eq!(program(|program| program.asked.len()), 2);
}

#[test]
fn the_card_is_called_once_when_a_sound_needs_it() {
    let speaker = desk::online();
    let screen = Screen::show(
        r#"
import audio
on start() { audio.start("k", "builtin:hum") }
on pause() { audio.pause() }
on resume() { audio.resume() }
Rect().frame(width: 20, height: 20)
"#,
    );
    let calls = |action| {
        program(|program| program.questions = 0);
        screen.call(action);
        program(|program| program.questions)
    };
    assert_eq!(calls("start"), 2);
    assert_eq!(calls("pause"), 0);
    assert_eq!(calls("resume"), 0);
    assert_eq!(calls("pause"), 0);
    desk::rest(&speaker);
    assert_eq!(calls("resume"), 1);
    assert_eq!(calls("resume"), 0);
}

#[test]
fn direct_mac_page_plays_and_follows_audio_without_requesting_frames() {
    use crate::mac_display::slide_tests::accept;
    let source = r##"
import audio
import scroll
on go() { scroll.toOffset("strip", 200) }
on hit() { audio.play("builtin:coin") }
ScrollView(.horizontal) {
    HStack(spacing: 0) {
        Rect().fill("#224466").frame(width: 200, height: 100)
        Rect().fill("#3388ff").frame(width: 50, height: 100).id("horn").sound("builtin:hum", loop: true)
        Rect().fill("#224466").frame(width: 200, height: 100)
    }
}.id("strip").frame(width: 200, height: 100).audio(range: 200)
"##;
    let screen = Screen::open_with(source, APP, 16 | (1 << 25));
    screen.work(|live| live.display_link = true);
    let display = std::cell::Cell::new(0);
    let show = |now| crate::border::loom_ca_present(&display, screen.page, 2., false, 0, Some(accept), now, std::ptr::null(), 0);
    assert_eq!(show(0.), 1);
    assert_eq!(show(0.), 0);
    assert_eq!(screen.work(|live| live.page.host_motion_schedule()), (false, f64::INFINITY));
    assert_eq!(screen.voices(), 1);
    assert_eq!(flat(screen.place("horn")), [225., 50.]);
    assert!(screen.turns() > 1.5);
    screen.call("go");
    assert_eq!(show(0.) & 4, 4);
    for frame in 1..80 {
        let _ = show(f64::from(frame) / 60.);
    }
    assert_eq!(show(0.), 0);
    assert_eq!(flat(screen.place("horn")), [25., 50.]);
    let after = screen.turns();
    assert!(after < 0.7, "{after}");
    screen.call("hit");
    assert_eq!(screen.voices(), 2);
    let speaker = screen.speaker.clone();
    drop(screen);
    assert!(crate::free(display.get()));
    desk::render(&speaker, 0.2);
    assert_eq!(desk::render(&speaker, 0.1), [0.; 2]);
}
