use super::{stage::*, *};
use loom_compiler::{Value, json, libraries::Library};
use loom_runtime::host::{Kind, Reply};

const INBOX: &str = r#"{"name": "inbox", "summary": "Messages the host supplies.", "functions": [
    {"name": "messages.recent", "parameters": ["count"], "optional": 1, "kind": "source", "summary": "Recent text messages."},
    {"name": "messages.search", "parameters": ["location", "query", "limit"], "optional": 1, "kind": "async", "summary": "Search messages."}
]}"#;

const FINDER: &str = r#"{"name": "finder", "summary": "The look of a message.", "functions": [
    {"name": "avatarColor", "parameters": ["id"], "kind": "pure", "summary": "The color of a sender."},
    {"name": "initials", "parameters": ["name", "kind"], "kind": "pure", "summary": "The letters of a sender."},
    {"name": "time", "parameters": ["timestamp"], "kind": "pure", "summary": "The time of a message."},
    {"name": "open", "parameters": ["id", "thread"], "optional": 1, "kind": "action", "summary": "Open a message."}
]}"#;

const COLORS: &[Reply<'static>] = &[
    Reply { arguments: &[Input::Text("peer:0:9")], value: Input::Text("#657fa7") },
    Reply { arguments: &[Input::Text("peer:0:12")], value: Input::Text("#657fa7") },
];

const INITIALS: &[Reply<'static>] = &[
    Reply { arguments: &[Input::Text("Avery Chen"), Input::Text("user")], value: Input::Text("AC") },
    Reply { arguments: &[Input::Text("Sam Patel"), Input::Text("user")], value: Input::Text("SP") },
];

fn literal(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return format!("{text:?}");
    }
    if let Some(items) = value.as_list() {
        return format!("[{}]", items.iter().map(literal).collect::<Vec<_>>().join(", "));
    }
    let fields = value.as_record().unwrap().iter();
    format!("[{}]", fields.map(|(name, field)| format!("{name:?}: {}", literal(field))).collect::<Vec<_>>().join(", "))
}

fn filled() -> Stage {
    let mock = include_str!("../../../../Tests/Fixtures/demos/message-finder.mock.json");
    let mock = json::read(mock.as_bytes(), 1 << 20, 16, false).unwrap();
    let state = mock.as_record().unwrap().get("state").unwrap();
    let messages = literal(state.as_record().unwrap().get("messages").unwrap());
    let source = include_str!("../../../../Tests/Fixtures/gallery/game-message-finder/page.loom");
    let source = source.replacen("state messages = []", &format!("state messages = {messages}"), 1);
    let mut libraries = Libraries::standard();
    for library in [INBOX, FINDER] {
        libraries.declare(Library::from_json(library).unwrap());
    }
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let page = loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap();
    let bindings = [
        binding("inbox.messages.recent", Kind::Source, &[]),
        binding("inbox.messages.search", Kind::Async, &[]),
        binding("time.sleep", Kind::Async, &[]),
        binding("finder.avatarColor", Kind::Pure, COLORS),
        binding("finder.initials", Kind::Pure, INITIALS),
        binding("finder.time", Kind::Pure, &[]),
        binding("finder.open", Kind::Action, &[]),
    ];
    Stage::start(&page, Trust::App, [400., 600.], None, Words, &bindings)
}

fn search(page: &mut Stage, query: &str) {
    page.set("query", Input::Text(query));
    page.handle("find", &[Input::Text(query)]);
}

fn until(page: &mut Stage, done: impl Fn(&Stage) -> bool) {
    for _ in 0..900 {
        if done(page) {
            return;
        }
        page.tick(1. / 120.);
    }
    assert!(done(page), "nothing in 900 steps");
}

fn phase(page: &mut Stage, name: &str) {
    until(page, |page| page.state("phase") == Is::text(name));
}

fn shows(page: &Stage, id: &str) -> bool {
    page.page.named_instance(id).is_some()
}

#[test]
fn a_whole_text_comes_before_a_start_a_part_and_a_sender() {
    let mut page = filled();
    for (query, id) in [
        ("  KICKOFF  ", 2),
        ("day and night themes", 9),
        ("pIeChArT", 1),
        ("SAMPATEL", 2),
        ("sAm PaTeL", 1),
        ("picchart", 1),
        ("cinnamn", 37),
        ("nothing-matches-this", -1),
        ("", -1),
    ] {
        search(&mut page, query);
        assert_eq!(page.state("wanted"), Is::Int(id), "{query}");
    }
}

#[test]
fn a_search_keeps_the_first_of_the_best_hits_and_forgives_one_letter() {
    let row = |fields| Input::Record(fields);
    let rows = [
        row(&[("text", Input::Text("Status")), ("author", Input::Record(&[("title", Input::Text("Design"))]))]),
        row(&[("text", Input::Text("New design"))]),
        row(&[("text", Input::Text("Design notes"))]),
        row(&[("text", Input::Text("Design brief"))]),
        row(&[("text", Input::Text("Design"))]),
        row(&[("text", Input::Text("Design"))]),
        row(&[("text", Input::Text("cafe\u{301}s"))]),
    ];
    let mut page = filled();
    for (count, expected) in [(6, 4), (4, 2), (2, 1), (1, 0), (0, -1)] {
        page.set("messages", Input::List(&rows[..count]));
        search(&mut page, "design");
        assert_eq!(page.state("wanted"), Is::Int(expected));
        search(&mut page, "");
    }
    page.set("messages", Input::List(&rows));
    search(&mut page, "caf\u{1f469}\u{200d}\u{1f4bb}s");
    assert_eq!(page.state("wanted"), Is::Int(6));
}

#[test]
fn the_finder_walks_picks_returns_shows_drops_and_takes_the_latest_search() {
    let mut page = filled();
    assert_eq!(page.state("phase"), Is::text("idle"));
    until(&mut page, |page| page.state("settled") == Is::Bool(true));
    assert_eq!(page.usage().bodies, 41);
    search(&mut page, "kickoff");
    assert_eq!(page.state("phase"), Is::text("walk"));
    assert!(!shows(&page, "finder.placard"));
    phase(&mut page, "pick");
    assert!(shows(&page, "finder.lift"));
    phase(&mut page, "return");
    assert!(!shows(&page, "finder.note.2") && shows(&page, "finder.placard"));
    phase(&mut page, "show");
    assert_eq!(page.state("held"), Is::Int(2));

    search(&mut page, "PieChart");
    assert_eq!(page.state("phase"), Is::text("drop-walk"));
    search(&mut page, "coffee");
    phase(&mut page, "drop");
    phase(&mut page, "walk");
    assert!(shows(&page, "finder.note.2"));
    assert_eq!(page.state("target"), Is::Int(13));
    phase(&mut page, "show");
    assert_eq!(page.state("held"), Is::Int(13));

    search(&mut page, "no-message-123");
    phase(&mut page, "miss");
    assert!(shows(&page, "finder.question"));
    page.handle("key", &[Input::Text("escape")]);
    assert_eq!((page.state("phase"), page.state("query")), (Is::text("idle"), Is::text("")));
    assert!(!shows(&page, "finder.question"));
}

#[test]
fn the_returning_finder_advances_eight_steps_at_120_hz() {
    let mut page = filled();
    search(&mut page, "found it!");
    phase(&mut page, "return");
    assert!(shows(&page, "finder.placard"));
    let began = page.scene(|scene| scene.frame_time().unwrap());
    for step in 1..=8 {
        page.tick(1. / 120.);
        let elapsed = page.scene(|scene| scene.frame_time().unwrap()) - began;
        assert!((elapsed - step as f64 / 120.).abs() <= 0.000001, "{step}: {elapsed}");
    }
}
