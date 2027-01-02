#![forbid(unsafe_code)]

use loom_compiler::{Options, Trust as CompileTrust, compile, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    host::{Binding, Effect, Kind},
    model::{SlotId, Trust, Value},
    session::{Event, Input, Session},
};

const MIDNIGHT: f64 = 1_766_620_800.0;

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: CompileTrust::Untrusted,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(&format!("import time\n{source}"), &options).unwrap().document.encoded().unwrap()
}

struct Host<'a> {
    session: Session<'a>,
    now: f64,
    wall: f64,
    armed: Option<(f64, f64)>,
    has_wall_timers: bool,
    slot: usize,
    seen: Vec<Value>,
}

impl<'a> Host<'a> {
    fn open(bytes: &'a [u8], wall: f64) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let slot = document.sources.first().map_or(0, |source| source.slot.0 as usize);
        let mut session = Session::open_with_host(document, Trust::App, &[], &[]).unwrap();
        session.suspend_sources();
        session.forget_clocks();
        let mut host = Self { session, now: 500.0, wall, armed: None, has_wall_timers: true, slot, seen: Vec::new() };
        host.start();
        host
    }

    fn start(&mut self) {
        self.session.set_clock(self.now, Some(self.wall)).unwrap();
        self.session.activate_sources().unwrap();
        self.note();
    }

    fn value(&self) -> Value {
        self.session.state()[self.slot]
    }

    fn rest(&self) -> Option<f64> {
        self.session.next_deadline().map(|due| due - self.now)
    }

    fn note(&mut self) {
        if self.seen.last() != Some(&self.value()) {
            self.seen.push(self.value());
        }
        self.armed = match (self.session.next_deadline(), self.armed) {
            (Some(due), Some(armed)) if armed.0 == due => Some(armed),
            (Some(due), _) => Some((due, self.wall + (due - self.now).max(0.0))),
            (None, _) => None,
        };
    }

    fn send(&mut self, events: Vec<Event<'_>>) {
        self.session.set_wall(self.now, Some(self.wall));
        self.session.step_at(self.now, events, false, false, false).unwrap();
        self.note();
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.send(vec![Event::Set(SlotId(slot), value)]);
    }

    fn handle(&mut self, name: &str) {
        self.send(vec![Event::Handler(name, &[])]);
    }

    fn pass(&mut self, seconds: f64) {
        self.now += seconds;
        self.wall += seconds;
    }

    fn poll(&mut self, seconds: f64) {
        self.pass(seconds);
        if self.session.next_deadline().is_some_and(|due| due <= self.now) {
            self.send(Vec::new());
        }
    }

    fn work(&mut self, seconds: f64) {
        let end = self.now + seconds;
        while let Some((due, wall_due)) = self.armed {
            let (rest, wall_rest) = (due - self.now, wall_due - self.wall);
            let by_wall = self.has_wall_timers && wall_rest < rest;
            let rest = if by_wall { wall_rest } else { rest }.max(0.0);
            if self.now + rest > end {
                break;
            }
            self.pass(rest);
            if by_wall {
                self.armed = Some((due, f64::INFINITY));
            } else {
                self.now = self.now.max(due);
            }
            self.send(Vec::new());
        }
        self.pass(end - self.now);
    }

    fn jump(&mut self, wall: f64) {
        self.wall = wall;
        self.work(0.0);
    }

    fn text(&self, slot: usize) -> String {
        self.session.values().text(self.session.state()[slot]).unwrap()
    }
}

#[test]
fn a_tick_keeps_its_pace_and_skips_what_was_missed() {
    let bytes = compiled("state t = -1 from time.tick(40)\nText(\"\\(t)\")");
    let mut host = Host::open(&bytes, MIDNIGHT);
    assert_eq!(host.value(), Value::Int(0));
    assert!(host.session.effects().is_empty(), "the host starts nothing for a tick");
    for _ in 0..48 {
        host.poll(1.0 / 60.0);
    }
    assert_eq!(host.value(), Value::Int(20));
    host.poll(10.0);
    assert_eq!(host.value(), Value::Int(21));
    host.poll(0.04);
    assert_eq!(host.value(), Value::Int(22));
    host.session.suspend_sources();
    assert_eq!(host.rest(), None);
}

#[test]
fn a_missed_interval_rings_once_and_keeps_its_beat() {
    let bytes = compiled("state ticks = 0\non start() { every(0.4) { ticks += 1 } }\nText(\"\\(ticks)\")");
    let mut host = Host::open(&bytes, MIDNIGHT);
    host.handle("start");
    host.poll(0.4);
    assert_eq!(host.value(), Value::Int(1));
    host.poll(2.1);
    assert_eq!(host.value(), Value::Int(2));
    assert!((host.rest().unwrap() - 0.3).abs() < 1e-9, "{:?}", host.rest());
}

#[test]
fn a_tick_that_stops_itself_beats_once() {
    let bytes = compiled(
        "state on = true\nstate t = 0 from time.tick(100, 0, 0, on)\non change(name) { if t == 1 { on = false } }\nText(\"\\(t)\")",
    );
    let mut host = Host::open(&bytes, MIDNIGHT);
    host.poll(0.1);
    assert_eq!((host.value(), host.rest()), (Value::Int(1), None));
    host.poll(0.1);
    host.send(Vec::new());
    assert_eq!(host.value(), Value::Int(1));
}

#[test]
fn an_aligned_clock_beats_at_multiples_of_the_wall_time() {
    let bytes = compiled("state now = 0 from time.now(1000)\nText(\"\\(now)\")");
    let mut host = Host::open(&bytes, 1000.25);
    for _ in 0..10 {
        host.poll(0.25);
    }
    assert_eq!(host.seen, [1000.25, 1001.0, 1002.0].map(Value::Double));
    assert!((host.rest().unwrap() - 0.25).abs() < 0.001);
    host.session.suspend_sources();
    assert_eq!(host.rest(), None);
}

#[test]
fn a_tick_counts_to_its_limit_and_stops() {
    let bytes = compiled("state t = -1 from time.tick(10, 3)\nText(\"\\(t)\")");
    let mut host = Host::open(&bytes, MIDNIGHT);
    assert!((host.rest().unwrap() - 0.033).abs() < 1e-5, "33 ms is the shortest interval");
    host.work(1.0);
    assert_eq!(host.seen, [0, 1, 2, 3].map(Value::Int));
    assert_eq!(host.rest(), None);
}

#[test]
fn a_very_long_interval_waits_as_long_as_a_timer_can() {
    for (call, longest) in [("time.tick(100000000000000)", 9e9), ("time.now(100000000000000)", 9e9 - MIDNIGHT)] {
        let bytes = compiled(&format!("state t = 0 from {call}\nText(\"\\(t)\")"));
        let host = Host::open(&bytes, MIDNIGHT);
        assert!((host.rest().unwrap() - longest).abs() < 0.001, "{call}");
    }
    let bytes = compiled("state t = 0 from time.tick(1 / 0)\nText(\"\\(t)\")");
    assert!((Host::open(&bytes, MIDNIGHT).rest().unwrap() - 1.0).abs() < 1e-5);
}

enum Step {
    Work(&'static str),
    Jump(&'static str),
    Notice,
}
use Step::{Jump, Notice, Work};

fn seconds(time: &str) -> f64 {
    time.split(':').fold(0.0, |sum, part| sum * 60.0 + part.parse::<f64>().unwrap()) + MIDNIGHT
}

fn time(value: Value) -> String {
    let Value::Double(value) = value else { panic!("{value:?}") };
    let seconds = (value - MIDNIGHT).round() as i64;
    assert!((value - MIDNIGHT - seconds as f64).abs() < 0.001, "{value}");
    assert!(seconds % 60 != 0 || value - MIDNIGHT >= seconds as f64, "a minute is never shown too early: {value}");
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

fn run(host: &mut Host<'_>, steps: &[Step]) {
    for step in steps {
        match step {
            Work(until) => host.work(seconds(until) - host.wall),
            Jump(to) => host.jump(seconds(to)),
            Notice => host.send(vec![Event::WallChanged]),
        }
    }
}

const MINUTES: &str = "state on = true\nstate last = false\nstate now = 0 from time.now(60000, on)\non change(name) { if last { on = false } }\nText(\"\\(now)\")";

#[test]
fn minutes_beat_on_the_minute_after_sleep_and_when_the_clock_is_set() {
    let days: [(&str, &[bool], &[Step], &[&str]); 9] = [
        ("awake", &[true, false], &[Work("12:03:30")], &["12:01:00", "12:02:00", "12:03:00"]),
        (
            "sleep",
            &[true],
            &[Work("12:01:30"), Jump("12:11:50"), Work("12:13:10")],
            &["12:01:00", "12:11:50", "12:12:00", "12:13:00"],
        ),
        (
            "sleep, the host reports it",
            &[false],
            &[Work("12:01:30"), Jump("12:11:50"), Notice, Work("12:13:10")],
            &["12:01:00", "12:11:50", "12:12:00", "12:13:00"],
        ),
        (
            "sleep, nobody reports it",
            &[false],
            &[Work("12:01:30"), Jump("12:11:50"), Work("12:14:10")],
            &["12:01:00", "12:12:20", "12:13:00", "12:14:00"],
        ),
        (
            "sleep within a minute",
            &[true],
            &[Work("12:01:10"), Jump("12:01:40"), Work("12:03:10")],
            &["12:01:00", "12:02:00", "12:03:00"],
        ),
        (
            "set forward",
            &[true],
            &[Work("12:00:30"), Jump("15:20:15"), Work("15:22:10")],
            &["15:20:15", "15:21:00", "15:22:00"],
        ),
        (
            "set back an hour",
            &[true, false],
            &[Work("12:00:30"), Jump("11:00:25"), Work("11:03:10")],
            &["11:00:55", "11:01:00", "11:02:00", "11:03:00"],
        ),
        (
            "set back within a minute",
            &[true, false],
            &[Work("12:00:50"), Jump("12:00:20"), Work("12:02:10")],
            &["12:01:00", "12:02:00"],
        ),
        (
            "set back within a minute, the host reports it",
            &[true, false],
            &[Work("12:00:50"), Jump("12:00:20"), Notice, Work("12:02:10")],
            &["12:00:20", "12:01:00", "12:02:00"],
        ),
    ];
    let bytes = compiled(MINUTES);
    for (name, wall_timers, steps, beats) in days {
        for &has_wall_timers in wall_timers {
            let mut host = Host::open(&bytes, seconds("12:00:10"));
            host.has_wall_timers = has_wall_timers;
            run(&mut host, steps);
            let seen: Vec<_> = host.seen[1..].iter().copied().map(time).collect();
            assert_eq!(seen, beats, "{name}, wall timers: {has_wall_timers}");
        }
    }
    let mut on_the_minute = Host::open(&bytes, seconds("12:00:00"));
    run(&mut on_the_minute, &[Work("12:01:59")]);
    assert_eq!(on_the_minute.seen[1..].iter().copied().map(time).collect::<Vec<_>>(), ["12:01:00"]);
}

#[test]
fn a_stopped_clock_stays_silent() {
    let bytes = compiled(MINUTES);
    for stops_inside in [false, true] {
        let mut host = Host::open(&bytes, seconds("12:00:10"));
        if stops_inside {
            host.set(1, Input::Bool(true));
            run(&mut host, &[Work("12:05:00")]);
        } else {
            run(&mut host, &[Work("12:01:30")]);
            host.set(0, Input::Bool(false));
        }
        let shown = host.value();
        assert_eq!(host.rest(), None, "{stops_inside}");
        run(&mut host, &[Notice, Work("12:07:00"), Jump("12:30:00")]);
        host.send(Vec::new());
        assert_eq!(host.value(), shown, "{stops_inside}");
        assert_eq!(time(shown), if stops_inside { "12:01:00" } else { "12:01:30" });
    }
}

#[test]
fn a_clock_goes_on_with_its_restart_value_and_starts_again_without() {
    let bytes = compiled("state run = 0\nstate on = true\nstate t = 0 from time.tick(33, 0, run, on)\nText(\"\\(t)\")");
    let mut host = Host::open(&bytes, MIDNIGHT);
    host.work(0.1);
    assert_eq!(host.value(), Value::Int(3));
    host.set(1, Input::Bool(false));
    assert_eq!((host.value(), host.rest()), (Value::Int(3), None), "a paused tick has no timer");
    host.work(1.0);
    host.set(1, Input::Bool(true));
    assert_eq!(host.value(), Value::Int(3), "resuming continues from the current count");
    assert!((host.rest().unwrap() - 0.033).abs() < 1e-5);
    host.work(0.034);
    assert_eq!(host.value(), Value::Int(4));
    host.session.suspend_sources();
    host.work(1.0);
    host.start();
    assert_eq!(host.value(), Value::Int(4), "a page that comes back goes on");
    assert!((host.rest().unwrap() - 0.033).abs() < 1e-5);
    host.set(0, Input::Int(1));
    assert_eq!(host.value(), Value::Int(0), "a new restart value starts again from 0");
    host.work(0.034);
    assert_eq!(host.value(), Value::Int(1));
    host.session.suspend_sources();
    host.session.forget_clocks();
    host.start();
    assert_eq!(host.value(), Value::Int(0), "a page that was stopped starts again");
    host.send(vec![Event::Set(SlotId(1), Input::Bool(false)), Event::Set(SlotId(0), Input::Int(2))]);
    assert_eq!((host.value(), host.rest()), (Value::Int(0), None));
}

#[test]
fn a_tick_at_the_largest_count_stops() {
    let bytes = compiled(
        "state on = true\nstate t = 0 from time.tick(33, 0, 0, on)\non most() { t = parseInt(\"9223372036854775807\"); on = false }\non almost() { t = parseInt(\"9223372036854775806\"); on = false }\non resume() { on = true }\nText(\"\\(t)\")",
    );
    let mut host = Host::open(&bytes, MIDNIGHT);
    for (name, waits) in [("most", false), ("almost", true)] {
        host.handle(name);
        host.handle("resume");
        assert_eq!(host.rest().is_some(), waits, "{name}");
        host.work(0.2);
        assert_eq!((host.value(), host.rest()), (Value::Int(i64::MAX), None), "{name}");
    }
}

const SLEEPS: &str = r#"
state out = ""
on fast(ms) { let ok = await time.sleep(ms); out = "ok:" + str(ok) }
on slow() { try { let _ = await(timeout: 0.03) time.sleep(5000) } catch err { out = err } }
on both() { let all = await all(time.sleep(20), time.sleep(50)); out = str(all.count) }
on first() { let one = await race(time.sleep(20), time.sleep(50)); out = str(one) }
on stop() { time.cancelAwaits() }
Text(out)
"#;

#[test]
fn a_sleep_ends_on_the_clock_of_the_page() {
    let bytes = compiled(SLEEPS);
    let mut host = Host::open(&bytes, MIDNIGHT);
    let mut ends = |name: &str, args: &[Input<'_>], seconds: f64, out: &str| {
        host.set(0, Input::Text(""));
        host.send(vec![Event::Handler(name, args)]);
        assert!(host.session.effects().is_empty(), "the host waits for nothing");
        assert!(host.session.sleeping_calls() > 0);
        host.work(seconds - 0.001);
        assert_eq!(host.text(0), "", "{name}: too early");
        host.work(0.002);
        assert_eq!(host.text(0), out, "{name}");
        assert_eq!((host.session.sleeping_calls(), host.rest()), (0, None), "{name}");
    };
    ends("fast", &[Input::Int(25)], 0.025, "ok:true");
    ends("slow", &[], 0.03, "timeout");
    ends("both", &[], 0.05, "2");
    ends("first", &[], 0.02, "true");
    for ms in [Input::Int(0), Input::Int(-5), Input::Double(f64::NAN)] {
        host.set(0, Input::Text(""));
        host.send(vec![Event::Handler("fast", &[ms])]);
        assert_eq!((host.text(0).as_str(), host.rest()), ("", Some(0.0)), "the answer comes in a turn of its own");
        host.send(Vec::new());
        assert_eq!(host.text(0), "ok:true");
    }
    host.set(0, Input::Text(""));
    host.send(vec![Event::Handler("fast", &[Input::Int(20)])]);
    host.handle("stop");
    assert_eq!((host.session.sleeping_calls(), host.rest()), (0, None));
    host.send(vec![Event::Handler("fast", &[Input::Double(1e12)])]);
    let id = host.session.pending_awaits().next().unwrap().0;
    host.session.waive_timeout(id);
    assert_eq!(host.rest(), Some(3600.0), "an hour is the longest sleep");
}

#[test]
fn a_body_of_the_host_wins_over_the_clock_of_the_page() {
    let source = "state t = 0 from time.tick(40)\nstate out = \"\"\non go() { out = str(await time.sleep(5)) }\nText(\"\\(t)\")";
    let bytes = compiled(source);
    let binding = |name, kind| Binding { name, kind, access: Trust::Untrusted, min_arguments: 0, max_arguments: 4, replies: &[] };
    let bindings = [binding("time.tick", Kind::Source), binding("time.sleep", Kind::Async)];
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open_with_host(document, Trust::App, &[], &bindings).unwrap();
    let [Effect::Subscribe { generation, .. }] = session.effects() else { panic!("{:?}", session.effects()) };
    let generation = *generation;
    assert_eq!(session.next_deadline(), None);
    session.step(&[Event::Source { slot: SlotId(0), generation, value: Input::Double(0.5) }]).unwrap();
    assert_eq!(session.state()[0], Value::Double(0.5));
    session.step(&[Event::Handler("go", &[])]).unwrap();
    assert!(matches!(session.effects(), [Effect::Await { request: 1, branch: 0, .. }]));
    assert_eq!(session.sleeping_calls(), 0);
}

#[test]
fn a_clock_that_nothing_needs_wakes_nobody() {
    for (call, runs) in [
        ("time.now(1000, open)", false),
        ("time.tick(1000, 0, 0, open)", false),
        ("time.now(1000, true)", true),
        ("time.tick(1000, 0, 0, true)", true),
        ("time.tick(1000, running: open)", true),
    ] {
        let bytes = compiled(&format!(
            "state open = false\nstate clock = 0 from {call}\non show(value) {{ open = value }}\nText(\"\\(clock)\")"
        ));
        let mut host = Host::open(&bytes, MIDNIGHT);
        assert_eq!(host.rest().is_some(), runs, "{call}");
        if !runs {
            for shown in [true, false] {
                host.send(vec![Event::Handler("show", &[Input::Bool(shown)])]);
                assert_eq!(host.rest().is_some(), shown, "{call}");
            }
        }
    }
}
