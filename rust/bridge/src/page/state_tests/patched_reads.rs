use super::{ask, commands, host, int, list, motion_tests::test_document, num, open_hosted, text};
use crate::page::{frame::Writer, queries, with_page_snapshot};
use loom_runtime::{layout::tree::Kind, session::Input};
use std::collections::BTreeMap;

type Record = BTreeMap<&'static str, Vec<u8>>;

const SOURCE: &str = r#"
component Badge(name, size = 20) {
    let half = size / 2
    ZStack {
        Circle().fill(half > 8 ? "accent" : "text")
        Text(name)
    }
}
component Tags(tags, title) {
    HStack {
        for tag, i in tags {
            let label = title + tag
            Text("\(i) \(label)")
            Badge(name: tag)
        }
    }
}
component Player(m, out, width = 10) {
    let step = m.progress * width
    let shown = max(0, min(step, 50))
    HStack {
        Text(m.playing ? "pause" : "play")
        Text("\(shown)").opacity(out ? 1 : 0.5)
        if shown > 20 { Text("late \(m.peak)") }
        Badge(name: m.sender)
    }
}
component Bubble(m) {
    VStack {
        if m.head { Text(m.sender) }
        if m.kind == "voice" { Player(m: m, out: m.out) }
        else if m.kind == "file" { Text("\(m.progress * 2) of \(m.peak)") }
        else { Tags(tags: m.tags, title: m.title) }
        Text(join(map(m.tags, t => t + m.title), ","))
        Text(m[key] == nil ? "none" : str(m[key]))
        Badge(name: m.sender, size: m.peak)
    }.background(chosen == m.id ? "accent" : "text")
}
state rows = []
state chosen = 0
state shift = 0
state key = "title"
VStack {
    let far = shift * 2
    let near = far > 10 ? "near" : "far"
    Text("\(near)")
    BODY
    Badge(name: near, size: far)
}
"#;

const FIELDS: [&str; 9] = ["title", "sender", "kind", "head", "out", "progress", "playing", "peak", "tags"];

fn record(fields: &Record) -> Vec<u8> {
    let mut bytes = vec![7];
    bytes.extend((fields.len() as u32).to_le_bytes());
    for (name, value) in fields {
        bytes.extend(&text(name)[1..]);
        bytes.extend(value);
    }
    bytes
}

struct Screen {
    page: u64,
    since: Input<'static>,
    evaluations: u64,
    ids: Vec<u64>,
    tree: Vec<(u32, Vec<u8>)>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        crate::free(self.page);
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
    bytes.split_off(..N).unwrap().try_into().unwrap()
}

impl Screen {
    fn open(doc: &[u8], trust: u32, rows: &[Record], state: &[Vec<u8>]) -> Self {
        extern "C" fn noop(_: u64, _: u32, _: u64, _: usize) {}
        let rows = list(&rows.iter().map(record).collect::<Vec<_>>());
        let mut initial = vec![list(&[int(0), rows])];
        initial.extend(state.iter().enumerate().map(|(i, v)| list(&[int(i + 1), v.clone()])));
        let config = commands(&[list(&initial), record(&Record::new()), vec![0], vec![2], text("rawInputs")]);
        let opened = open_hosted(Some(doc), trust, Some(&config), host::Asker::new(0, noop));
        assert_eq!(opened.state, crate::DONE);
        let mut screen = Self { page: opened.id, since: Input::Null, evaluations: 0, ids: vec![], tree: vec![] };
        screen.flush();
        let lists = with_page_snapshot(screen.page, |s| {
            s.session
                .instances()
                .iter()
                .filter_map(|item| {
                    let (count, _) = s.session.lazy_rows(item.identity)?;
                    Some((item.node.0 as usize, item.identity.0 as usize, count as usize))
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
        for (node, id, count) in lists {
            for end in 1..=count {
                let window = list(&[int(node), list(&(0..end).map(int).collect::<Vec<_>>())]);
                ask(screen.page, &[text("projectChanges"), list(&[window]), int(id)]).unwrap();
                screen.flush();
            }
        }
        screen
    }

    fn patch(&self, id: usize, at: usize, fields: &Record) {
        let change = list(&[int(2), int(id), record(fields), int(at)]);
        let event = list(&[int(7), int(0), vec![0], vec![0], list(&[change])]);
        ask(self.page, &[text("send"), int(1), event]).unwrap();
    }

    fn flush(&mut self) {
        let packet = queries::query(self.page, &[Input::Text("elements"), self.since]).unwrap();
        self.evaluations = u64::from_le_bytes(packet[..8].try_into().unwrap());
        let mut data = &packet[16..];
        let revision = i64::from_le_bytes(take(&mut data));
        if data.is_empty() {
            assert!(matches!(self.since, Input::Int(known) if known == revision));
            return;
        }
        self.since = Input::Int(revision);
        let structural = take::<1>(&mut data) == [1];
        let count = u32::from_le_bytes(take(&mut data)) as usize;
        let mut origins = Vec::with_capacity(count);
        let mut ids = Vec::with_capacity(count);
        with_page_snapshot(self.page, |snapshot| {
            let session = snapshot.session;
            assert_eq!(session.instances().len(), count);
            for item in session.instances() {
                let id = u64::from_le_bytes(take(&mut data));
                assert_eq!(id, item.identity.0);
                ids.push(id);
                let _rows = take::<4>(&mut data);
                let [flags] = take(&mut data);
                origins.push(if flags & 16 != 0 { u64::from_le_bytes(take(&mut data)) } else { id });
                if flags & 1 != 0 {
                    let mut key = Writer(Vec::new());
                    key.value(session.values(), item.row_key.unwrap(), 0).unwrap();
                    data = data.strip_prefix(key.0.as_slice()).unwrap();
                }
            }
        })
        .unwrap();
        if !structural {
            assert_eq!(origins, self.ids);
        }
        let old: BTreeMap<_, _> = self.ids.drain(..).zip(self.tree.drain(..)).collect();
        let mut shared = Vec::<Vec<u8>>::new();
        with_page_snapshot(self.page, |s| {
            for (i, origin) in origins.into_iter().enumerate() {
                let parent = u32::from_le_bytes(take(&mut data));
                let node = u32::from_le_bytes(take(&mut data));
                let body = if node == u32::MAX {
                    old[&origin].1.clone()
                } else {
                    let _frame = take::<38>(&mut data);
                    let size = u32::from_le_bytes(take(&mut data)) as usize;
                    let mut payload = data.split_off(..size).unwrap();
                    let locals = s.session.instance_locals(i as u32).unwrap();
                    assert_eq!(u32::from_le_bytes(take(&mut payload)) as usize, locals.len());
                    let mut expanded = Writer(Vec::new());
                    expanded.count(locals.len()).unwrap();
                    for &local in locals {
                        let start = expanded.0.len();
                        expanded.value(s.session.values(), local, 0).unwrap();
                        let value = &expanded.0[start..];
                        if payload[0] == 255 {
                            payload = &payload[1..];
                            let at = u32::from_le_bytes(take(&mut payload)) as usize;
                            assert_eq!(shared[at], value);
                        } else {
                            payload = payload.strip_prefix(value).unwrap();
                            if matches!(value[0], 6 | 7) {
                                shared.push(value.to_vec());
                            }
                        }
                    }
                    expanded.0.extend_from_slice(payload);
                    expanded.0
                };
                self.tree.push((parent, body));
            }
        })
        .unwrap();
        assert!(data.is_empty());
        self.ids = ids;
    }

    fn check_rows(&self, lazy: bool) {
        with_page_snapshot(self.page, |s| {
            let lists: Vec<_> =
                s.session.instances().iter().filter_map(|item| s.session.lazy_rows(item.identity)).collect();
            if lazy {
                assert_eq!(lists, [(4, 0..4)]);
            } else {
                assert!(lists.is_empty());
            }
        })
        .unwrap();
    }

    fn texts(&self) -> Vec<String> {
        with_page_snapshot(self.page, |s| {
            s.session
                .instances()
                .iter()
                .enumerate()
                .filter(|(_, item)| item.kind == Kind::Text as u8)
                .map(|(i, _)| {
                    let mut properties = Vec::new();
                    host::append_inspected(s.session, i as u32, &mut properties).unwrap();
                    assert!(self.tree[i].1.ends_with(&properties));
                    s.layout.content(s.session, i as u32).unwrap().0
                })
                .collect()
        })
        .unwrap()
    }
}

#[test]
fn patches_reach_values_behind_many_locals() {
    let mut source =
        String::from("state rows = []\nVStack { for row in rows key row.id { VStack {\nlet v0 = row.size\n");
    for i in 1..90 {
        source.push_str(&format!("let v{i} = v{} + 1\n", i - 1));
    }
    source.push_str(
        r#"Text("\(v3)")
        Text("\(v70)")
        Text("\(v89) \(row.title)")
    } } }"#,
    );
    let row = Record::from([("id", int(1)), ("size", int(0)), ("title", text("a"))]);
    let mut screen = Screen::open(&test_document(&source), 2, &[row], &[]);
    assert_eq!(screen.texts(), ["3", "70", "89 a"]);
    screen.patch(1, 0, &Record::from([("size", int(10))]));
    screen.flush();
    assert_eq!(screen.texts(), ["13", "80", "99 a"]);
    screen.patch(1, 0, &Record::from([("title", text("b"))]));
    screen.flush();
    assert_eq!(screen.texts(), ["13", "80", "99 b"]);
}

struct SplitMix(u64);

impl SplitMix {
    fn pick(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }

    fn value(&mut self, field: &str) -> Vec<u8> {
        match field {
            "title" => text(["one", "two", "three"][self.pick(3)]),
            "sender" => text(["Ann", "Bob"][self.pick(2)]),
            "kind" => text(["voice", "file", "text"][self.pick(3)]),
            "head" | "out" | "playing" => vec![if self.pick(2) == 0 { 2 } else { 1 }],
            "progress" if self.pick(2) == 0 => int(self.pick(5)),
            "progress" => num(self.pick(50) as f64 / 10.),
            "peak" => int(self.pick(40)),
            "tags" => {
                list(&(0..self.pick(3)).map(|_| text(["x", "y", "z"][self.pick(3)])).collect::<Vec<_>>())
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn random_patches_match_a_fresh_runtime() {
    let bodies = [
        "for m in rows key m.id { Bubble(m: m) Text(near) }",
        "ScrollView { List { for m in rows key m.id { Bubble(m: m) Text(near) } } }",
    ];
    for (seed, body) in bodies.into_iter().enumerate() {
        let doc = test_document(&SOURCE.replace("BODY", body));
        for trust in [2, 0] {
            let mut rng = SplitMix(seed as u64 + 11);
            let mut rows: Vec<_> = (0..4)
                .map(|id| {
                    let mut row = Record::from([("id", int(id))]);
                    for field in FIELDS {
                        row.insert(field, rng.value(field));
                    }
                    row
                })
                .collect();
            let mut state = [int(0), int(0), text("title")];
            let mut screen = Screen::open(&doc, trust, &rows, &state);
            for step in 0..120 {
                for _ in 0..=rng.pick(3) {
                    let at = rng.pick(rows.len());
                    let mut fields = Record::new();
                    for _ in 0..=rng.pick(3) {
                        let field = FIELDS[rng.pick(FIELDS.len())];
                        fields.insert(field, rng.value(field));
                    }
                    rows[at].extend(fields.clone());
                    screen.patch(at, at, &fields);
                }
                match rng.pick(6) {
                    0 => state[0] = int(rng.pick(4)),
                    1 => state[1] = int(rng.pick(12)),
                    2 => state[2] = text(FIELDS[rng.pick(FIELDS.len())]),
                    _ => {}
                }
                for slot in [3, 2, 1] {
                    let set = list(&[int(0), int(slot), state[slot - 1].clone()]);
                    ask(screen.page, &[text("send"), int(1), set]).unwrap();
                }
                screen.flush();
                let fresh = Screen::open(&doc, trust, &rows, &state);
                screen.check_rows(seed == 1);
                fresh.check_rows(seed == 1);
                assert_eq!(screen.tree, fresh.tree, "list {seed}, trust {trust}, step {step}");
            }
        }
    }
}

#[test]
fn screens_of_one_document_match_fresh_screens_after_each_patch() {
    let fields = (0..80).map(|i| format!("Text(str(m.f{i}))\n")).collect::<String>();
    let source = SOURCE
        .replace("if m.head {", &format!("{fields}if m.head {{"))
        .replace("BODY", "for m in rows key m.id { Bubble(m: m) Bubble(m: m) Text(near) }");
    let row = |id| {
        Record::from([
            ("id", int(id)),
            ("title", text("one")),
            ("sender", text("Ann")),
            ("kind", text("file")),
            ("head", vec![2]),
            ("out", vec![1]),
            ("progress", int(1)),
            ("playing", vec![1]),
            ("peak", int(3)),
            ("tags", list(&[])),
        ])
    };
    let patches = [
        Record::from([("title", text("two"))]),
        Record::from([("peak", int(30)), ("f70", int(5))]),
        Record::from([("kind", text("voice")), ("progress", int(4))]),
        Record::from([("f2", int(1))]),
        Record::from([("tags", list(&[text("x")]))]),
    ];
    for trust in [2, 0] {
        let doc = test_document(&source);
        for (n, fields) in patches.iter().enumerate() {
            let mut rows = [row(1), row(2)];
            let mut screen = Screen::open(&doc, trust, &rows, &[]);
            let next = &patches[(n + 1) % patches.len()];
            for (step, change) in [fields, next].into_iter().enumerate() {
                screen.patch(2, 1, change);
                screen.flush();
                rows[1].extend(change.clone());
                let fresh = Screen::open(&doc, trust, &rows, &[]);
                assert_eq!(screen.tree, fresh.tree, "trust {trust}, patch {n}, step {step}");
            }
        }
    }
}

mod field_readers;
