use crate::{
    language::{input, list, read, record},
    view::*,
};
use loom_compiler::{PropKey, Value};
use loom_runtime::{
    layout::tree::Kind,
    session::ListOp,
};

#[derive(Clone)]
enum Edit {
    Insert(usize, Value),
    Remove(Value, Option<usize>),
    Move(Value, usize, Option<usize>),
    Patch(Value, &'static str, Value, Option<usize>),
    Update(Value, Value, Option<usize>),
}

fn field(row: &Value, name: &str) -> Value {
    row.as_record().map_or(row.clone(), |fields| fields.get(name).cloned().unwrap_or_default())
}

fn changed(row: &Value, name: &str, value: Value) -> Value {
    let mut fields = row.as_record().unwrap().clone();
    fields.set(name, value);
    Value::Record(fields)
}

fn place(rows: &[Value], key: &Value, hint: Option<usize>) -> usize {
    let found = rows.iter().position(|row| field(row, "id") == *key).unwrap();
    assert!(hint.is_none_or(|hint| hint == found));
    found
}

fn applied(rows: &[Value], edits: &[Edit]) -> Vec<Value> {
    let mut rows = rows.to_vec();
    for edit in edits {
        match edit.clone() {
            Edit::Insert(at, row) => rows.insert(at, row),
            Edit::Remove(key, at) => drop(rows.remove(place(&rows, &key, at))),
            Edit::Move(key, to, from) => {
                let row = rows.remove(place(&rows, &key, from));
                rows.insert(to, row);
            }
            Edit::Patch(key, name, value, at) => {
                let at = place(&rows, &key, at);
                rows[at] = changed(&rows[at], name, value);
            }
            Edit::Update(key, row, at) => {
                let at = place(&rows, &key, at);
                rows[at] = row;
            }
        }
    }
    rows
}

fn send(view: &mut View, slot: &str, inside: Option<&str>, edits: &[Edit]) {
    let fields: Vec<_> = edits.iter().map(|edit| if let Edit::Patch(_, name, value, _) = edit { vec![(*name, input(value))] } else { vec![] }).collect();
    let ops = edits.iter().zip(&fields).map(|(edit, fields)| match edit {
        Edit::Insert(at, row) => ListOp::Insert { at: *at as i64, record: input(row) },
        Edit::Remove(key, at) => ListOp::Remove { key: input(key), at: *at },
        Edit::Move(key, to, from) => ListOp::Move { key: input(key), to: *to as i64, from: *from },
        Edit::Patch(key, _, _, at) => ListOp::Patch { key: input(key), fields, at: *at },
        Edit::Update(key, row, at) => ListOp::Update { key: input(key), record: input(row), at: *at },
    });
    view.edit_field(slot, inside, &ops.collect::<Vec<_>>());
}

type Shown = (u32, u8, [f64; 4], Vec<(u16, Option<Value>)>);

fn shown(view: &View) -> Vec<Shown> {
    let (session, values) = (view.session(), view.session().values());
    let instances = session.instances().iter().enumerate();
    instances
        .map(|(at, instance)| {
            let properties = instance.properties.slice(session.properties()).unwrap().iter();
            let properties = properties.map(|property| (property.key, property.action.is_none().then(|| read(values, property.value))));
            (instance.node.0, instance.kind, view.frame(view.element(at)), properties.collect())
        })
        .collect()
}

#[track_caller]
fn check_same(edited: &mut View, whole: &mut View, slot: &str) {
    assert_eq!(edited.value(slot), whole.value(slot));
    let [a, b] = [&*edited, whole].map(|view| view.first(Kind::Scroll));
    assert_eq!((edited.offset(a), edited.tree().content(a)), (whole.offset(b), whole.tree().content(b)));
    assert!(shown(edited) == shown(whole));
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    fn row(&mut self, id: usize, is_sticky: bool) -> Value {
        let badge = if self.below(5) < 2 { self.below(20).to_string() } else { String::new() };
        record([
            ("id", format!("k{id}").as_str().into()),
            ("title", format!("Row {id}").as_str().into()),
            ("badge", badge.as_str().into()),
            ("height", [36, 44, 60, 70, 92][self.below(5)].into()),
            ("sticky", (is_sticky && self.below(10) == 0).into()),
        ])
    }

    fn edits(&mut self, rows: &[Value], next: &mut usize, step: usize, is_sticky: bool) -> Vec<Edit> {
        let mut edits = Vec::new();
        let kind = self.below(6);
        for _ in 0..if kind == 4 { 7 } else { 1 } {
            let now = applied(rows, &edits);
            let at = self.below(now.len());
            let key = field(&now[at], "id");
            let hint = (self.below(4) > 0).then_some(at);
            match if kind == 4 { usize::from(edits.len() < 4) } else { kind } {
                0 => {
                    *next += 1;
                    edits.push(Edit::Insert(self.below(now.len() + 1), self.row(*next, is_sticky)));
                }
                1 => edits.push(Edit::Remove(key, hint)),
                2 => {
                    edits.push(Edit::Patch(key.clone(), "badge", if self.below(2) == 0 { "".into() } else { step.to_string().as_str().into() }, hint));
                    edits.push(Edit::Patch(key, "height", [44, 70, 96][self.below(3)].into(), hint));
                }
                3 => {
                    let to = self.below(now.len());
                    edits.push(Edit::Move(key.clone(), to, hint));
                    edits.push(Edit::Patch(key, "badge", step.to_string().as_str().into(), Some(to)));
                }
                _ => edits.push(Edit::Update(key, changed(&now[at], "title", format!("Edited {step}").as_str().into()), hint)),
            }
        }
        edits
    }
}

#[test]
fn an_edited_list_shows_the_rows_of_one_that_was_set_as_a_whole() {
    for (anchor, spacing) in [("", 0), ("", 4), (".anchor(.bottom)", 0)] {
        let source = format!(
            "state items = []
ScrollView {{ List(spacing: {spacing}) {{ for row in items key row.id {{
    HStack(spacing: 4) {{
        Text(row.title)
        if row.badge != \"\" {{ Text(row.badge) }}
    }}.frame(height: row.height).fillWidth().id(row.id).sticky(row.sticky)
}} }} }}{anchor}.fillHeight()"
        );
        let is_sticky = anchor.is_empty();
        let mut random = Random(0x1234_abcd ^ (spacing * 17 + anchor.len()) as u64);
        let mut rows: Vec<_> = (0..80).map(|id| random.row(id, is_sticky)).collect();
        let mut next = rows.len();
        let state = [("items", Value::list(rows.clone()))];
        let opening = Opening { size: [400., 600.], ..CHAT };
        let [mut edited, mut whole] = [0, 1].map(|_| View::new(&source, &state, opening));
        for step in 0..180 {
            if random.below(3) == 0 {
                let delta = random.below(600) as f64 - 250.;
                for view in [&mut edited, &mut whole] {
                    let scroll = view.first(Kind::Scroll);
                    let y = (view.offset(scroll)[1] + delta).clamp(0., view.furthest(scroll));
                    view.scroll(scroll, [0., y], false);
                }
            }
            let edits = random.edits(&rows, &mut next, step, is_sticky);
            rows = applied(&rows, &edits);
            send(&mut edited, "items", None, &edits);
            edited.layout();
            whole.change("items", Value::list(rows.clone()));
            assert_eq!(edited.tops(), whole.tops(), "{step} {anchor}");
            assert_eq!([edited.value("items"), whole.value("items")], [0, 1].map(|_| Value::list(rows.clone())));
            let sticky: Vec<_> = (0..rows.len()).filter(|&at| field(&rows[at], "sticky") == true.into()).collect();
            for view in [&mut edited, &mut whole] {
                let facts = view.facts();
                assert_eq!((&facts.sticky, &facts.sections), (&sticky, &sticky), "{step}");
            }
        }
    }
}

const ROWS: &str = "state rows = []
ScrollView { List(spacing: 0) { for row in rows key row.id { Text(row.title + \":\" + row.badge).frame(height: 44).fillWidth().id(row.id) } } }.fillHeight()";

fn titled(id: &str, title: &str, badge: &str) -> Value {
    record([("id", id.into()), ("title", title.into()), ("badge", badge.into())])
}

#[test]
fn edits_without_a_place_find_their_rows_in_a_long_list() {
    let rows: Vec<_> = (0..5_000).map(|id| titled(&format!("u{id}"), &format!("User {id}"), "")).collect();
    let mut view = View::new(ROWS, &[("rows", Value::list(rows.clone()))], CHAT);
    let edits = [
        Edit::Patch("u3456".into(), "badge", "9".into(), None),
        Edit::Remove("u1234".into(), None),
        Edit::Move("u4999".into(), 0, None),
        Edit::Insert(2_500, titled("uNew", "New", "1")),
        Edit::Update("u2".into(), titled("u2", "Changed 2", "8"), None),
        Edit::Remove("uNew".into(), None),
    ];
    send(&mut view, "rows", None, &edits);
    view.layout();
    let expected = applied(&rows, &edits);
    assert_eq!(expected.len(), 4_999);
    assert_eq!(view.value("rows"), Value::list(expected));
    assert_eq!(view.geometry().count(), 4_999);
    assert_eq!([view.property_of("u4999"), view.property_of("u2")], ["User 4999:", "Changed 2:8"]);
}

#[test]
fn edits_and_whole_lists_before_one_layout_are_taken_in_their_order() {
    let row = |id: &str, title: &str| titled(id, title, "");
    let mut view = View::new(ROWS, &[("rows", list([row("r0", "a"), row("r1", "b"), row("r2", "c")]))], CHAT);
    send(&mut view, "rows", None, &[Edit::Patch("r0".into(), "title", "a1".into(), Some(0))]);
    view.change("rows", list([row("r1", "b2"), row("r3", "d")]));
    assert_eq!(view.value("rows"), list([row("r1", "b2"), row("r3", "d")]));
    assert_eq!(view.tops().into_keys().collect::<Vec<_>>(), ["r1", "r3"]);
    view.set("rows", list([row("r1", "b3"), row("r3", "d")]));
    send(&mut view, "rows", None, &[Edit::Patch("r3".into(), "title", "d2".into(), Some(1))]);
    view.layout();
    assert_eq!([view.property_of("r1"), view.property_of("r3")], ["b3:", "d2:"]);
}

#[test]
fn rows_keep_their_identity_over_many_edits_side_by_side() {
    let source = "state rows = []
ScrollView { List(spacing: 0) { for row, i in rows key row { Text(\"\\(row):\\(i)\").frame(height: 44) } } }";
    let rows: Vec<Value> = (0..1_000).map(Value::Int).collect();
    let mut view = View::new(source, &[("rows", Value::list(rows.clone()))], Opening { size: [400., 600.], ..CHAT });
    let row = |view: &View, key: i64| {
        let session = view.session();
        let found = session.instances().iter().find(|row| row.row_key.is_some_and(|value| read(session.values(), value) == key.into())).unwrap();
        (found.identity, found.row_index)
    };
    let (first, sixth) = (row(&view, 0).0, row(&view, 5).0);
    let mut edits: Vec<_> = (0..100).map(|n| Edit::Insert(0, (-1 - n).into())).collect();
    edits.extend((0..100).map(|n| Edit::Insert(n as usize, (-101 - n).into())));
    edits.extend((0..100).rev().map(|n| Edit::Remove((-101 - n).into(), Some(n as usize))));
    edits.extend((0..100).rev().map(|n| Edit::Remove((-1 - n).into(), Some(0))));
    edits.extend([Edit::Remove(0.into(), Some(0)), Edit::Insert(1, 0.into()), Edit::Insert(2, (-201).into())]);
    send(&mut view, "rows", None, &edits);
    view.layout();
    let expected: Vec<_> = [1, 0, -201].into_iter().chain(2..1_000).map(Value::Int).collect();
    assert_eq!(view.value("rows"), Value::list(expected));
    assert_eq!((row(&view, 0), row(&view, 5)), ((first, Some(1)), (sixth, Some(6))));
    assert_eq!(view.geometry().offsets[6], 6. * 44.);
}

#[test]
fn a_row_that_leaves_and_returns_in_one_step_has_its_new_place() {
    let source = "state rows = []
state tapped = -1
ScrollView { List(spacing: 0) { for row, i in rows key row.id {
    Text(row.title + \"#\" + str(i)).frame(height: 40).fillWidth().id(row.id).onTap { tapped = i }
} } }.fillHeight()";
    let rows = [titled("a", "A", ""), titled("b", "B", ""), titled("c", "C", "")];
    let [mut edited, mut whole] = [0, 1].map(|_| View::new(source, &[("rows", list(rows.clone()))], CHAT));
    let edits = [Edit::Remove("c".into(), Some(2)), Edit::Insert(0, titled("c", "C2", ""))];
    send(&mut edited, "rows", None, &edits);
    edited.layout();
    whole.change("rows", Value::list(applied(&rows, &edits)));
    check_same(&mut edited, &mut whole, "rows");
    assert_eq!(["c", "a", "b"].map(|id| edited.property_of(id)), ["C2#0", "A#1", "B#2"]);
    edited.tap("c");
    assert_eq!(edited.value("tapped"), 0.into());
}

#[test]
fn a_patched_field_is_read_only_where_it_is_shown() {
    let source = "state rows = []
state tapped = \"\"
ScrollView { List(spacing: 0) { for row in rows key row.id {
    let muted = row.muted
    let dim = muted ? 0.5 : 1.0
    HStack(spacing: 4) {
        Text(row.title) Text(row.date) Text(row.preview) Text(row.sender) Text(row.badge) Text(row.extra1) Text(row.extra2) Text(row.extra3)
    }.opacity(dim).frame(height: 50).fillWidth().id(row.id).onTap { tapped = row.badge }
} } }.fillHeight()";
    let row = |id: i64| {
        let names = ["title", "date", "preview", "sender", "badge", "extra1", "extra2", "extra3"];
        let row = names.iter().fold(record([("id", format!("r{id}").as_str().into())]), |row, name| changed(&row, name, format!("{name} {id}").as_str().into()));
        changed(&row, "muted", false.into())
    };
    let mut view = View::new(source, &[("rows", list((0..20).map(row)))], CHAT);
    let before = view.session().evaluations();
    send(&mut view, "rows", None, &[Edit::Patch("r0".into(), "badge", "42".into(), Some(0))]);
    let after = view.session().evaluations();
    assert!(after - before <= 3, "{}", after - before);
    view.tap("r0");
    assert_eq!(view.value("tapped"), "42".into());
    let before = view.session().evaluations();
    send(&mut view, "rows", None, &[Edit::Patch("r0".into(), "muted", true.into(), Some(0))]);
    let after = view.session().evaluations();
    assert!(after - before <= 5, "{}", after - before);
    assert_eq!(view.value_of("r0", PropKey::Opacity), Some(0.5.into()));
}

#[test]
fn lists_inside_a_record_are_edited_one_by_one() {
    let source = "state rows = [\"head\": [], \"pinned\": [], \"rest\": []]
state selected = \"\"
component Row(row, active) {
    HStack(spacing: 4) {
        Text(row.title)
        if row.badge != \"\" { Text(row.badge) }
        Text(active ? \"*\" : row.next)
    }.frame(height: 70).fillWidth().id(row.id)
}
ScrollView { List(spacing: 0) {
    for row in rows.head key row.id { Text(row.title + \":\" + row.next).frame(height: 50).fillWidth().id(row.id) }
    if count(rows.pinned) > 0 {
        VStack(spacing: 0) { for row in rows.pinned key row.id { Row(row: row, active: row.id == selected) } }.fillWidth()
    }
    for row in rows.rest key row.id { Row(row: row, active: row.id == selected) }
} }.fillHeight()";
    let row = |id: &str, badge: &str, next: &str| changed(&titled(id, &format!("Chat {id}"), badge), "next", next.into());
    let rest = (0..40).map(|id| {
        let next = if id < 39 { format!("r{}", id + 1) } else { String::new() };
        row(&format!("r{id}"), &if id % 3 == 0 { id.to_string() } else { String::new() }, &next)
    });
    let mut parts = [("head", vec![row("h0", "", "p0")]), ("pinned", vec![row("p0", "1", "p1"), row("p1", "", "r0")]), ("rest", rest.collect())];
    fn packed(parts: &[(&str, Vec<Value>); 3]) -> Value {
        record(parts.clone().map(|(name, rows)| (name, Value::list(rows))))
    }
    let state = [("rows", packed(&parts)), ("selected", "p0".into())];
    let [mut edited, mut whole] = [0, 1].map(|_| View::new(source, &state, Opening { size: [400., 600.], ..CHAT }));
    let next = |id: &str, next: &str, at| Edit::Patch(id.into(), "next", next.into(), Some(at));
    let steps: [&[(usize, Vec<Edit>)]; 7] = [
        &[(1, vec![Edit::Patch("p0".into(), "badge", "9".into(), Some(0))])],
        &[(2, vec![Edit::Remove("r2".into(), Some(2)), next("r1", "r3", 1)])],
        &[(2, vec![Edit::Insert(2, row("r2", "5", "r3")), next("r1", "r2", 1)])],
        &[
            (1, vec![next("p1", "r4", 1)]),
            (2, vec![Edit::Move("r4".into(), 0, Some(4)), Edit::Patch("r4".into(), "badge", "77".into(), Some(0)), next("r4", "r0", 0), next("r3", "r5", 4)]),
        ],
        &[(1, vec![Edit::Remove("p1".into(), Some(1)), Edit::Remove("p0".into(), Some(0))])],
        &[(1, vec![Edit::Insert(0, row("p9", "3", "r4"))])],
        &[(0, vec![Edit::Remove("h0".into(), Some(0))])],
    ];
    for step in steps {
        for (part, edits) in step {
            parts[*part].1 = applied(&parts[*part].1, edits);
            send(&mut edited, "rows", Some(parts[*part].0), edits);
        }
        edited.layout();
        whole.change("rows", packed(&parts));
        check_same(&mut edited, &mut whole, "rows");
        assert_eq!(edited.value("rows"), packed(&parts));
    }
}

#[test]
fn edits_that_rename_rows_follow_a_whole_list_and_leave_the_other_list_alone() {
    let source = "state data = [\"rows\": [], \"other\": []]
ScrollView {
    List {
        for row in data.rows key row.id { Text(row.title).id(row.id) }
        for item in data.other key item.id { Text(item.title).id(item.id) }
    }
}";
    let row = |id: i64, title: &str| record([("id", id.into()), ("title", title.into())]);
    let packed = |rows: &[Value]| record([("rows", Value::list(rows.to_vec())), ("other", list([row(-1, "other")]))]);
    let rows: Vec<_> = (0..10_000).map(|id| row(id, "before")).collect();
    let mut view = View::new(source, &[], CHAT);
    view.set("data", packed(&rows));
    let mut edits: Vec<_> = (9_500..10_000).map(|id| Edit::Patch(id.into(), "title", "after".into(), None)).collect();
    edits.push(Edit::Patch(9_998.into(), "id", 10_001.into(), None));
    edits.push(Edit::Update(10_001.into(), row(10_001, "renamed"), None));
    let renamed = applied(&rows, &edits);
    send(&mut view, "data", Some("rows"), &edits);
    let moved = |hint| [Edit::Patch(9_500.into(), "id", 10_000.into(), None), Edit::Move(10_000.into(), 1, hint), Edit::Remove(9_999.into(), None)];
    send(&mut view, "data", Some("rows"), &moved(Some(0)));
    let expected = applied(&renamed, &moved(None));
    let twice = ["temporary", "after"].map(|title| Edit::Patch(10_000.into(), "title", title.into(), None));
    send(&mut view, "data", Some("rows"), &twice);
    view.layout();
    assert_eq!(view.value("data"), packed(&expected));
    assert_eq!((expected.len(), &expected[1], &expected[9_998]), (9_999, &row(10_000, "after"), &row(10_001, "renamed")));
    assert_eq!(view.geometry().count(), 9_999);
    assert_eq!(view.property_of("10000"), "after");
}

#[test]
fn heights_of_rows_that_were_never_built_follow_a_state_and_an_edit_of_one_step() {
    let source = "state compact = false
state rows = []
ScrollView {
    List(spacing: 0) {
        for row in rows key row.id { Rect().frame(height: (compact ? 20 : 40) + row.extra) }.rowHeight((compact ? 20 : 40) + row.extra)
    }
}";
    let row = |id: i64, extra: i64| record([("id", id.into()), ("extra", extra.into())]);
    let rows = [row(1, 1), row(2, 2), row(3, 3)];
    let structure = vec![Edit::Remove(1.into(), None), Edit::Insert(1, row(4, 7))];
    for (edits, heights) in [(structure, [22., 27., 23.]), (vec![Edit::Patch(2.into(), "extra", 8.into(), None)], [21., 28., 23.])] {
        let mut view = View::new(source, &[("rows", list(rows.clone()))], Opening { size: [320., 72.], ..CHAT });
        view.build([]);
        assert_eq!((view.geometry().heights.clone(), view.rows(0)), (vec![41., 42., 43.], vec![]));
        view.set("compact", true);
        send(&mut view, "rows", None, &edits);
        view.layout();
        assert_eq!(view.value("rows"), Value::list(applied(&rows, &edits)));
        assert_eq!((view.geometry().heights.clone(), view.rows(0)), (heights.to_vec(), vec![]));
        assert_eq!(view.geometry().offsets, [0., heights[0], heights[0] + heights[1]]);
    }
}

#[test]
fn ai_chat_traces_replay_one_list_update_per_timestamp() {
    use loom_compiler::Record;
    use loom_runtime::{layout::request::{Aim, ScrollRequest}, page::Scroll, session::Input};
    use std::{collections::HashSet, fs, path::Path};

    fn number(value: &Value) -> f64 {
        assert!(matches!(value, Value::Int(_) | Value::Double(_)));
        value.as_finite_double().unwrap()
    }

    fn integer(value: &Value) -> i64 {
        let n = number(value);
        assert_eq!(n.fract(), 0.);
        value.as_int().unwrap()
    }

    fn row(fields: &Record) -> Value {
        let key = fields.get("key").unwrap().as_str().unwrap();
        let height = number(fields.get("height").unwrap());
        record([("id", key.into()), ("height", height.into())])
    }

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Tests/Fixtures");
    let mut paths: Vec<_> = fs::read_dir(fixtures).unwrap().map(|file| file.unwrap().path()).filter(|path| {
        let name = path.file_name().unwrap().to_str().unwrap();
        name.starts_with("ai-chat-") && name.ends_with(".json")
    }).collect();
    paths.sort();
    assert!(paths.len() >= 16);
    let mut glitches = HashSet::new();
    let source = r#"state rows = []
ScrollView { List(spacing: 0) {
    for row in rows key row.id { Rect().frame(height: row.height).id(row.id) }
} }.anchor(.bottom).fillHeight().id("feed")"#;
    for path in paths {
        let trace = loom_compiler::json::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let trace = trace.as_record().unwrap();
        let get = |key| trace.get(key).unwrap();
        let name = get("name").as_str().unwrap();
        get("description").as_str().unwrap();
        assert_eq!(get("format").as_str(), Some("loom-list-trace/1"), "{name}");
        glitches.extend(get("glitches").as_list().unwrap().iter().map(|g| g.as_str().unwrap().to_owned()));
        let list = get("list").as_record().unwrap();
        assert_eq!(list.get("anchor").unwrap().as_str(), Some("bottom"), "{name}");
        list.get("initial_scroll").unwrap().as_str().unwrap();
        let size = ["width", "viewport_height"].map(|key| number(list.get(key).unwrap()));
        let mut rows: Vec<_> = get("initial").as_list().unwrap().iter().map(|v| row(v.as_record().unwrap())).collect();
        assert!(!rows.is_empty(), "{name}");
        let expectations = get("expect").as_list().unwrap();
        assert!(!expectations.is_empty(), "{name}");
        for expected in expectations {
            let fields = expected.as_record().unwrap();
            assert!(matches!(fields.get("mode").unwrap().as_str().unwrap(), "pinned_bottom" | "stable" | "reading_anchor"), "{name}");
            assert!(integer(fields.get("from_ms").unwrap()) < integer(fields.get("to_ms").unwrap()), "{name}");
            fields.get("key").filter(|v| !v.is_null()).map(|v| v.as_str().unwrap());
        }
        let mut view = View::new(source, &[("rows", Value::list(rows.clone()))], Opening { size, ..CHAT });
        let events = get("events").as_list().unwrap();
        let time = |event: &Value| integer(event.as_record().unwrap().get("t_ms").unwrap());
        let mut previous = -1;
        let mut updates = 0;
        let mut gestures = Vec::<std::vec::IntoIter<f64>>::new();
        let mut reading: Option<(i64, f64)> = None;
        let mut stable = std::collections::BTreeMap::<String, f64>::new();
        let mut left_bottom = false;
        let mut clock = 0.;
        let scroll = view.first(Kind::Scroll);
        let instance = view.page.scroll_instance(None).unwrap();
        let windows: Vec<_> = expectations.iter().map(|expected| {
            let fields = expected.as_record().unwrap();
            (integer(fields.get("from_ms").unwrap()), integer(fields.get("to_ms").unwrap()),
                fields.get("mode").unwrap().as_str().unwrap(), fields.get("key").and_then(Value::as_str))
        }).collect();
        let bottom = |view: &mut View, duration: f64| {
            let aim = Aim::Offset(view.furthest(scroll));
            view.page.request_scroll(ScrollRequest { id: "feed".into(), aim, animated: duration > 0., duration: Some(duration) });
            view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
        };
        let batches = events.chunk_by(|a, b| time(a) == time(b));
        for batch in batches.chain([&[][..]]) {
            let until = batch.first().map_or(clock + 500., |event| time(event) as f64);
            while clock + 1000. / 120. <= until + 1e-8 {
                clock += 1000. / 120.;
                let ms = clock as i64;
                view.surface.now = clock / 1000.;
                let scrolls: Vec<_> = gestures.iter_mut().filter_map(|g| Some(Scroll { instance, distance: g.next()? })).collect();
                gestures.retain(|g| g.len() > 0);
                view.page.step(&[], &scrolls, view.surface, &mut view.letters).unwrap();
                let y = view.offset(scroll)[1];
                let limit = view.furthest(scroll);
                if !scrolls.is_empty() { left_bottom = true }
                if y >= limit - 0.5 { left_bottom = false }
                if let Some((end, _)) = reading && ms >= end {
                    view.page.release_row("feed");
                    reading = None;
                    if windows.iter().any(|&(from, _, mode, _)| mode == "pinned_bottom" && (from - end).abs() <= 20) && y < limit - 0.5 {
                        bottom(&mut view, 0.2);
                    }
                }
                for &(from, to, mode, key) in &windows {
                    if ms < from || ms >= to { continue }
                    match mode {
                        "pinned_bottom" if !left_bottom && gestures.is_empty() => {
                            let goal = view.page.snapshot().unwrap().layout.scroll_goal(scroll).unwrap_or(y);
                            assert!(goal >= limit - 0.5, "{name} at {ms} bottom {goal} of {limit}");
                        }
                        "reading_anchor" => {
                            let key = key.unwrap();
                            let Some(row) = view.page.named_instance(key) else { continue };
                            let place = view.page.resting_frame_in(row, None).unwrap().y;
                            if let Some((_, held)) = reading && gestures.is_empty() && (-0.5..=limit + 0.5).contains(&(y + place - held)) {
                                assert!((place - held).abs() <= 0.500001, "{name} at {ms} {key} moved from {held} to {place}");
                            } else {
                                view.page.hold_row(Some(instance), Some(Input::Text(key)), place, false).unwrap();
                                reading = Some((to, place));
                            }
                        }
                        "stable" => {
                            let now = view.tops();
                            if gestures.is_empty() {
                                for (key, place) in &stable {
                                    if let Some(at) = now.get(key) {
                                        assert!((place - at).abs() <= 0.500001, "{name} at {ms} {key} moved from {place} to {at}");
                                    }
                                }
                            }
                            stable = now;
                        }
                        _ => {}
                    }
                }
            }
            if batch.is_empty() { break }
            let mut animated = false;
            let mut edits = Vec::new();
            for event in batch {
                let t = time(event);
                assert!(t >= previous, "{name} events out of order");
                previous = t;
                let event = event.as_record().unwrap();
                let optional = |key| event.get(key).filter(|v| !v.is_null());
                let text = |key| optional(key).map(|v| v.as_str().unwrap());
                for key in ["key", "at", "after", "before", "style", "path", "kind", "note"] {
                    text(key);
                }
                assert!(matches!(optional("anim"), None | Some(Value::Bool(_))));
                optional("duration_ms").map(integer);
                optional("dy").map(number);
                if let Some(height) = optional("height") {
                    assert!(number(height) >= 0., "{name}");
                }
                let added = optional("rows").map(|items| {
                    items.as_list().unwrap().iter().map(|v| row(v.as_record().unwrap())).collect::<Vec<_>>()
                });
                let heights = optional("heights").map(|v| v.as_record().unwrap());
                if let Some(values) = heights {
                    for (_, value) in values.iter() {
                        number(value);
                    }
                }
                let size = ["width", "viewport_height"].map(|key| optional(key).map(number));
                let key = || Value::string(text("key").unwrap());
                let top = text("at") == Some("top");
                let start = edits.len();
                match text("op").unwrap() {
                    "insert" => {
                        assert!(!rows.iter().any(|r| field(r, "id") == key()), "{name}");
                        let at = if let Some(after) = text("after") {
                            place(&rows, &after.into(), None) + 1
                        } else if let Some(before) = text("before") {
                            place(&rows, &before.into(), None)
                        } else if top { 0 } else { rows.len() };
                        edits.push(Edit::Insert(at, row(event)));
                    }
                    "insert_many" => {
                        let at = if top { 0 } else { rows.len() };
                        edits.extend(added.unwrap().into_iter().enumerate().map(|(i, row)| Edit::Insert(at + i, row)));
                    }
                    "remove" => edits.push(Edit::Remove(key(), None)),
                    "resize" | "reload" => edits.push(Edit::Patch(key(), "height", number(optional("height").unwrap()).into(), None)),
                    "viewport" => {
                        for (axis, value) in view.size.iter_mut().zip(size) {
                            if let Some(value) = value {
                                *axis = value;
                            }
                        }
                        if let Some(values) = heights {
                            for (id, value) in values.iter() {
                                edits.push(Edit::Patch(Value::string(id), "height", number(value).into(), None));
                            }
                        }
                    }
                    "scroll" => {
                        let frames = (optional("duration_ms").map_or(0., number) * 0.12).round().max(1.) as i32;
                        let total = -optional("dy").map_or(0., number);
                        let weights: Vec<_> = (0..frames).map(|k| if text("kind") == Some("fling") { 0.9_f64.powi(k) } else { 1. }).collect();
                        let sum = weights.iter().sum::<f64>();
                        gestures.push(weights.into_iter().map(|w| total * w / sum).collect::<Vec<_>>().into_iter());
                    }
                    "scroll_to_bottom" => {
                        let duration = if optional("anim") == Some(&Value::Bool(false)) { 0. } else { optional("duration_ms").map_or(350., number) / 1000. };
                        bottom(&mut view, duration);
                    }
                    other => panic!("{name} unknown op {other}"),
                }
                animated |= edits.len() > start && optional("anim") != Some(&Value::Bool(false));
                rows = applied(&rows, &edits[start..]);
            }
            let keys: HashSet<_> = rows.iter().map(|r| field(r, "id")).collect();
            assert_eq!(keys.len(), rows.len(), "{name} duplicate keys");
            if !edits.is_empty() {
                send(&mut view, "rows", None, &edits);
            }
            view.page.set_structural_animation(if animated { 0.2 } else { 0. });
            view.layout();
            assert_eq!(view.value("rows"), Value::list(rows.clone()), "{name} at {previous}");
            updates += 1;
        }
        assert_eq!(updates, events.iter().map(time).collect::<HashSet<_>>().len(), "{name}");
    }
    assert_eq!(glitches.len(), 18);
}

#[test]
fn list_ops_only_reevaluate_the_badge_and_muted_bindings() {
    let rows = list((0..20).map(|i| record([
        ("id", Value::string(&format!("r{i}"))),
        ("title", Value::string(&format!("Title {i}"))),
        ("date", Value::string(&format!("12:0{}", i % 10))),
        ("preview", Value::string(&format!("Preview {i}"))),
        ("sender", Value::string(&format!("Sender {i}"))),
        ("badge", "1".into()),
        ("muted", false.into()),
        ("extra1", "a".into()),
        ("extra2", "b".into()),
        ("extra3", "c".into()),
    ])));
    let source = include_str!("../../../../Tests/Fixtures/list-ops-local-field.loom");
    let opening = Opening { trust: loom_runtime::model::Trust::Untrusted, size: [400., 600.], ..CHAT };
    let mut view = View::new(source, &[("rows", rows)], opening);
    let patch = |view: &mut View, name, value| {
        let op = ListOp::Patch { key: loom_runtime::session::Input::Text("r0"), fields: &[(name, value)], at: Some(0) };
        assert!(view.page.with_session(|s| s.apply_list_ops(loom_runtime::model::SlotId(0), None, &[op])).unwrap());
    };
    let before = view.session().evaluations();
    patch(&mut view, "badge", loom_runtime::session::Input::Text("42"));
    assert!(view.session().evaluations() - before <= 3);
    view.tap("r0");
    assert_eq!(view.value("tapped"), "42".into());
    let before = view.session().evaluations();
    patch(&mut view, "muted", loom_runtime::session::Input::Bool(true));
    assert!(view.session().evaluations() - before <= 5);
    view.layout();
    assert_eq!(view.value_of("r0", PropKey::Opacity), Some(0.5.into()));
}

const LEASE_ROWS: &str = r#"state rows = []
state show = true
ScrollView {
    List(spacing: 0) {
        if show {
            for row in rows key row.k {
                Text(row.k).frame(height: row.h).fillWidth().id("m" + row.k)
            }.rowHeight(row.h)
        }
    }
}.fillHeight()"#;

fn leased_record(key: &str, height: i64) -> Value {
    record([("k", key.into()), ("h", height.into()), ("rev", 1.into())])
}

#[test]
fn a_lease_needs_a_trusted_list_and_a_key_local_to_its_row() {
    use loom_runtime::model::Trust;
    for trust in [Trust::Untrusted, Trust::App] {
        let mut view = View::new(LEASE_ROWS, &[], Opening { size: [240., 80.], trust, ..CHAT });
        let list = view.session().instances()[view.lists()[0]].node.0;
        let scroll = view.session().instances()[0].node.0;
        assert!(view.page.with_session(|s| s.lease_lists(vec![scroll])).is_err());
        let accepted = view.page.with_session(|s| s.lease_lists(vec![list])).is_ok();
        assert_eq!(accepted, trust == Trust::App);
        view.change("rows", list_rows(4));
        view.build(0..4);
        assert_eq!(view.frame(view.named("mr0"))[3], 40.);
        view.change("show", false);
        assert!(view.lists().is_empty());
        let show = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(1), loom_runtime::session::Input::Bool(true));
        view.page.with_session(|s| s.step(&[show])).unwrap();
        view.layout();
        assert_eq!(view.lists().len(), 1);
    }
    let source = format!("state prefix = \"prefix\"\n{}", LEASE_ROWS.replace("key row.k", "key prefix + row.k"));
    let mut view = View::new(&source, &[("rows", list_rows(1))], CHAT);
    let list = view.session().instances()[view.lists()[0]].identity;
    let found = view.page.with_session(|s| s.lazy_index_in(list, loom_runtime::session::Input::Text("prefixr0"), None)).unwrap();
    assert_eq!(found, Some(0));
}

fn list_rows(count: usize) -> Value {
    list((0..count).map(|index| leased_record(&format!("r{index}"), 40)))
}

#[test]
fn a_moved_or_reinserted_row_keeps_its_identity_until_its_key_changes() {
    let opening = Opening { size: [240., 80.], ..CHAT };
    let mut view = View::new(LEASE_ROWS, &[("rows", list_rows(12))], opening);
    let identity = |view: &View, id: &str| view.identity(view.named(id));
    let original = identity(&view, "mr0");
    send(&mut view, "rows", None, &[Edit::Move("r0".into(), 1, Some(0))]);
    view.layout();
    assert_eq!(identity(&view, "mr0"), original);
    send(&mut view, "rows", None, &[Edit::Remove("r0".into(), Some(1)), Edit::Insert(0, leased_record("r0", 40))]);
    view.layout();
    assert_eq!(identity(&view, "mr0"), original);
    let mut view = View::new(LEASE_ROWS, &[("rows", list_rows(30))], Opening { size: [240., 80.], ..CHAT });
    let first = identity(&view, "mr0");
    let stable = identity(&view, "mr1");
    send(&mut view, "rows", None, &[Edit::Patch("r0".into(), "k", "patched".into(), Some(0))]);
    view.layout();
    let patched = identity(&view, "mpatched");
    assert_ne!(patched, first);
    assert_eq!(identity(&view, "mr1"), stable);
    send(&mut view, "rows", None, &[
        Edit::Move("r1".into(), 0, Some(1)),
        Edit::Update("patched".into(), leased_record("updated", 40), Some(1)),
    ]);
    view.layout();
    assert_ne!(identity(&view, "mupdated"), patched);
    assert_eq!(identity(&view, "mr1"), stable);
}

#[test]
fn replacement_rows_have_heights_before_they_are_shown() {
    let items = list((0..600).map(|i| leased_record(&format!("r{i}"), if i % 2 == 0 { 40 } else { 86 })));
    let mut view = View::new(LEASE_ROWS, &[("rows", items)], Opening { size: [240., 80.], ..CHAT });
    assert_eq!(view.facts().heights[541], 86.);
    assert_eq!(view.geometry().offsets[541], 34060.);
    assert!(!view.rows(0).contains(&541));
}
