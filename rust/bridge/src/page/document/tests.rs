use super::*;
use loom_compiler::{
    Action, ActionOp, BinaryOp, Builtin, Document as Source, Expr, Instr, Node, NodeKind, Options, Prop, PropValue, Trust, Value, compile,
    libraries::Libraries,
};
use std::collections::BTreeSet;

const ROWS: &str = r#"
state rows = [1, 2, 3]
state n = 1
List {
    for r in rows key r {
        Text("\(r)").sticky(true)
        HStack {
            Text("\(n)").contentTransition("numeric")
            Image("a").crossfade(0.2)
            VStack { Text("x") }.contentTransition("fade").opacity(0.5)
        }.zIndex(1).padding(4)
    }
}
"#;

const HANDLED: &str = r#"
state rows = [1, 2, 3]
state shown = 0
component Cell(title) {
    VStack {
        Text(title).tooltip("whole title")
        Rect().onAppear { shown = shown + 1 }
    }
}
VStack {
    List { for r in rows key r { Cell(title: "\(r)") } }
    List { for r in rows key r { Text("\(r)") } }
    List { for r in rows key r { if r > 1 { HStack { Text("\(r)").onDisappear { shown = shown - 1 } } } } }
}
"#;

fn compiled(source: &str) -> Source {
    let options = Options {
        trust: Trust::Untrusted,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).unwrap().document
}

fn node(kind: NodeKind, props: Vec<Prop>, children: &[i32]) -> Node {
    Node::new(kind, props, children.to_vec())
}

struct Answers {
    tooltips: BTreeSet<usize>,
}

fn counted(nodes: &[Node], root: i32) -> Vec<u32> {
    let mut document = compiled(HANDLED);
    document.nodes = nodes.to_vec();
    document.root = root;
    let bytes = document.encoded().unwrap();
    super::node_facts::nodes(&decode(&bytes, DecodeProfile::Bundled).unwrap())
}

fn using(nodes: &[Node], fact: u32) -> Vec<i32> {
    let flags = counted(nodes, 0);
    (0..flags.len()).filter(|&at| flags[at] & fact != 0).map(|at| at as i32).collect()
}

fn answers(nodes: &[Node], root: i32) -> Answers {
    let flags = counted(nodes, root);
    Answers {
        tooltips: (0..flags.len()).filter(|&at| flags[at] & super::node_facts::HOLDS_TOOLTIP != 0).collect(),
    }
}

fn holds(nodes: &[Node], start: usize, keys: &[PropKey]) -> bool {
    fn visit(nodes: &[Node], at: usize, keys: &[PropKey], seen: &mut BTreeSet<usize>) -> bool {
        at < nodes.len()
            && seen.insert(at)
            && (keys.iter().any(|&key| nodes[at].prop(key).is_some())
                || nodes[at]
                    .children
                    .iter()
                    .any(|&child| visit(nodes, child as usize, keys, seen)))
    }
    visit(nodes, start, keys, &mut BTreeSet::new())
}

#[test]
fn every_counted_modifier_has_the_answer_of_a_walk_over_the_nodes() {
    use super::node_facts::{ANIMATES, CUBE, MATCHES_GEOMETRY, TILTS, TIMED};
    use PropKey::*;
    let nodes = compiled(concat!(
        "state on = false\n",
        "VStack { Text(\"a\").animation(on) Text(\"b\").matchedGeometry(\"m\") Rect().cube() ",
        "Rect().pointerTransform() Text(\"c\") Image(\"d\").speed(2) }"
    ))
    .nodes;
    let rows = compiled(ROWS);
    let facts: [(u32, usize, &[PropKey]); 5] = [
        (ANIMATES, 2, &[Animation, ColorAnimation, Keyframes, MatchedGeometry]),
        (MATCHES_GEOMETRY, 1, &[MatchedGeometry]),
        (TIMED, 1, &[Speed, TimeOffset, BeginTime]),
        (CUBE, 1, &[Cube]),
        (TILTS, 1, &[PointerTransform]),
    ];
    for (fact, count, keys) in facts {
        let expected: Vec<i32> = (0..nodes.len() as i32)
            .filter(|&at| keys.iter().any(|&key| nodes[at as usize].prop(key).is_some()))
            .collect();
        let actual = using(&nodes, fact);
        assert_eq!(actual.len(), count, "{keys:?}");
        assert_eq!(actual, expected, "{keys:?}");
        assert!(using(&rows.nodes, fact).is_empty(), "{keys:?}");
    }
}

#[test]
fn a_document_says_which_properties_it_sets_and_which_text_has_its_own_font() {
    use super::node_facts::STYLED_TEXT;
    let marked = |source: &str| {
        let document = compiled(source);
        let bytes = document.encoded().unwrap();
        let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
        let words = super::tables::tail(&decoded);
        let set: BTreeSet<u16> = (0..(words.len() - 2) as u16 * 32)
            .filter(|&key| words[2 + usize::from(key / 32)] & 1 << (key % 32) != 0)
            .collect();
        let walked: BTreeSet<u16> =
            document.nodes.iter().flat_map(|node| node.props.iter().map(|prop| prop.key as u16)).collect();
        assert_eq!(set, walked, "{source}");
        super::node_facts::nodes(&decoded).iter().filter(|&&facts| facts & STYLED_TEXT != 0).count()
    };
    assert_eq!(marked(ROWS), 0);
    assert_eq!(marked("VStack { Text(\"a\") Image(\"b\").font(.title).onTap { } }"), 0);
    assert_eq!(marked("VStack { Text(\"a\").font(.title) Text(\"b\").fontWeight(.bold) Text(\"c\") }"), 2);
}

#[test]
fn a_pager_document_keeps_and_reports_only_its_own_wheel_guards() {
    use crate::page::{app_tests::{measure, sent}, host, motion_tests, open_with_facts};
    use loom_runtime::{model::Value as RuntimeValue, session::Input::{Bool, Int, List, Null, Record, Text}};
    use PropKey::{BlocksPaging, Id, SwallowsScroll};
    let keys = [BlocksPaging, SwallowsScroll];
    let surface = [Int(0), Int(0), Int(0), Int(1), Int(1), Int(0), Null, Int(0)];
    let config = [List(&surface), List(&[]), List(&[]), Record(&[]), Null, Bool(true), Text("drawsPins")];
    for (overlay, expected) in [
        ("Rect().frame(height: 40).fillWidth()", [false, false]),
        ("Rect().frame(height: 40).fillWidth().blocksPaging()", [true, false]),
        ("Rect().frame(height: 40).fillWidth().swallowsScroll()", [false, true]),
        (r#"Rect().frame(height: 40).fillWidth().blocksPaging().swallowsScroll().id("strip")"#, [true, true]),
    ] {
        let source = format!(r#"
            state page = 0
            ZStack(alignment: .top) {{
                Pager(selection: $page) {{
                    ScrollView {{ VStack(spacing: 0) {{ for i in range(30) {{ Text("a\(i)").frame(height: 40) }} }} }}.id("p0")
                    ScrollView {{ VStack(spacing: 0) {{ for i in range(30) {{ Text("b\(i)").frame(height: 40) }} }} }}.id("p1")
                }}.fillWidth().fillHeight().id("pager")
                {overlay}
            }}.fillWidth().fillHeight()
        "#);
        let document = motion_tests::compiled(&source);
        let bytes = document.encoded().unwrap();
        let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
        assert_eq!(keys.map(|key| document.nodes.iter().any(|node| node.prop(key).is_some())), expected, "{overlay}");
        let words = super::tables::tail(&decoded);
        assert_eq!(keys.map(|key| {
            let key = key as usize;
            words[2 + key / 32] & 1 << (key % 32) != 0
        }), expected, "{overlay}");
        let opened = open_with_facts(Some(&bytes), 2, Some(&sent("LPI1", &config)), host::Asker::new(1, measure));
        assert_eq!(opened.answer.state, crate::DONE, "{overlay}");
        assert!(crate::free(opened.answer.id));
        assert_eq!([opened.facts & (1 << 5) != 0, opened.facts & (1 << 6) != 0], expected, "{overlay}");
        assert_eq!(decoded.root.0 as i32, document.root);
        assert_eq!(decoded.tree.nodes.len(), document.nodes.len());
        for (original, restored) in document.nodes.iter().zip(&decoded.tree.nodes) {
            let props = restored.properties.slice(&decoded.tree.properties).unwrap();
            assert_eq!(restored.kind, original.kind as u8);
            assert_eq!(restored.locals, original.locals);
            assert_eq!(restored.children.slice(&decoded.tree.children).unwrap().iter().map(|id| id.0 as i32).collect::<Vec<_>>(), original.children);
            assert_eq!(props.iter().map(|prop| prop.key).collect::<Vec<_>>(), original.props.iter().map(|prop| prop.key as u16).collect::<Vec<_>>());
            for key in keys {
                let expected = original.prop(key).map(|prop| {
                    assert_eq!(*prop, PropValue::Constant(Value::Bool(true)));
                    PropertyValue::Constant(RuntimeValue::Bool(true))
                });
                assert_eq!(props.iter().find(|prop| prop.key == key as u16).map(|prop| prop.value), expected);
            }
        }
        if expected == [true, true] {
            for (name, flags) in [("strip", [true, true]), ("pager", [false, false])] {
                let node = decoded.tree.nodes.iter().find(|node| node.properties.slice(&decoded.tree.properties).unwrap().iter().any(|prop| {
                    prop.key == Id as u16 && matches!(prop.value, PropertyValue::Constant(RuntimeValue::String(id)) if decoded.constants.string(id) == Some(name))
                })).unwrap();
                let props = node.properties.slice(&decoded.tree.properties).unwrap();
                assert_eq!(keys.map(|key| props.iter().any(|prop| prop.key == key as u16)), flags, "{name}");
            }
        }
    }
}

#[test]
fn a_secure_field_marks_the_slot_it_writes() {
    let document = compiled(concat!(
        "state password = \"\"\nstate name = \"\"\nstate hidden = true\n",
        "VStack { TextField(\"\", text: $password).secure(hidden) TextField(\"\", text: $name).secure(false) }"
    ));
    let bytes = document.encoded().unwrap();
    let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
    assert_eq!(super::node_facts::secrets(&decoded), [true, false, false]);
}

#[test]
fn tooltip_answers_match_a_walk() {
    use PropKey::{OnAppear, Tooltip};
    let assert_walked = |nodes: &[Node], root: i32| {
        let found = answers(nodes, root);
        for at in 0..nodes.len() {
            assert_eq!(
                found.tooltips.contains(&at),
                holds(nodes, at, &[Tooltip]),
                "{at}"
            );
        }
        found
    };
    let source = compiled(HANDLED);
    let tooltips = assert_walked(&source.nodes, source.root).tooltips;
    assert!(tooltips.contains(&(source.root as usize)));
    assert!(tooltips.len() < source.nodes.len());
    let bytes = source.encoded().unwrap();
    let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let flags = super::node_facts::nodes(&decoded);
    let restored: BTreeSet<_> = (0..flags.len())
        .filter(|&at| flags[at] & super::node_facts::HOLDS_TOOLTIP != 0)
        .collect();
    assert_eq!(restored, tooltips);
    let rows = compiled(ROWS);
    assert!(answers(&rows.nodes, rows.root).tooltips.is_empty());
    let mut edited = source.nodes;
    for node in &mut edited {
        node.props
            .retain(|prop| ![OnAppear, Tooltip].contains(&prop.key));
    }
    let found = assert_walked(&edited, source.root);
    assert!(found.tooltips.is_empty());
}

#[test]
fn nodes_tell_which_fields_can_hide_their_text() {
    use super::node_facts::{HIDES_LOOSE_TEXT, HIDES_TEXT};
    let facts = |field: &str| {
        let bytes = compiled(&format!("state pin = \"\"\nstate shown = false\nVStack {{ if shown {{ {field} }} }}")).encoded().unwrap();
        let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
        let facts = super::node_facts::nodes(&decoded).iter().fold(0, |all, facts| all | facts);
        (facts & HIDES_TEXT != 0, facts & HIDES_LOOSE_TEXT != 0, super::node_facts::secrets(&decoded)[0])
    };
    for (field, expected) in [
        (r#"TextField("Pass", text: $pin)"#, (false, false, false)),
        (r#"TextField("Pass", text: $pin).secure(false)"#, (false, false, false)),
        (r#"TextField("Pass", text: $pin).secure()"#, (true, false, true)),
        (r#"TextField("Pass", text: $pin).secure(!shown)"#, (true, false, true)),
        (r#"TextField("Pass").secure(!shown)"#, (true, true, false)),
        (r#"TextField("Pass").secure().secretField("pin")"#, (true, false, false)),
        (r#"TextField("Pass").secure().secretField("")"#, (true, true, false)),
        (r#"TextField("Pass").secretField("pin")"#, (true, false, false)),
        (r#"CodeField(count: 4).secretField("pin")"#, (true, false, false)),
    ] {
        assert_eq!(facts(field), expected, "{field}");
    }
}

#[test]
fn nodes_tell_what_lists_and_scroll_areas_need_from_a_host() {
    use super::node_facts::{HOLDS_SCROLLS, LIVE_SCROLL_STYLE, ROW_KEY_IS_LOCAL, ROWS_SIZED};
    let flags = |source: &str| {
        let document = compiled(source);
        let bytes = document.encoded().unwrap();
        super::node_facts::nodes(&decode(&bytes, DecodeProfile::Bundled).unwrap())
            .into_iter()
            .zip(document.nodes.iter().map(|node| node.kind))
            .collect::<Vec<_>>()
    };
    let areas = flags("VStack { HStack { Text(\"a\") } Group { if true { ScrollView(.horizontal) { Text(\"b\") } } } }");
    for (facts, kind) in &areas {
        let holds = matches!(kind, NodeKind::Vstack | NodeKind::Group | NodeKind::Conditional);
        assert_eq!(facts & HOLDS_SCROLLS != 0, holds, "{kind:?}");
        assert_eq!(facts & LIVE_SCROLL_STYLE, 0);
    }
    let list = |source: &str| {
        flags(source)
            .into_iter()
            .find(|(_, kind)| *kind == NodeKind::ForEach)
            .map(|(facts, _)| facts & (ROWS_SIZED | ROW_KEY_IS_LOCAL))
    };
    let rows = r#"state rows = []
state prefix = "prefix"
ScrollView { List { for row in rows key row.k { Text(row.k).frame(height: row.h) } } }"#;
    assert_eq!(list(rows), Some(ROW_KEY_IS_LOCAL));
    assert_eq!(list(&rows.replace("key row.k", "key prefix + row.k")), Some(0));
    let items = "state items = [1]\nstate base = 2\non go { base = 3 }\n";
    assert_eq!(list(&format!("{items}VStack {{ for i in items key i {{ Text(i) }} }}")), Some(ROW_KEY_IS_LOCAL));
    assert_eq!(list(&format!("{items}VStack {{ for i in items key i + base {{ Text(i) }} }}")), Some(0));
    assert_eq!(
        list(&format!("{items}ScrollView {{ LazyVStack {{ for i in items key i {{ Text(i) }}.rowHeight(20) }} }}")),
        Some(ROWS_SIZED | ROW_KEY_IS_LOCAL)
    );
}

#[test]
fn every_node_above_a_field_says_that_it_holds_one() {
    use super::node_facts::HOLDS_FIELDS;
    let holding = |row: &str| {
        let source = format!("state value = \"\"\nstate day = 0\nVStack {{ Text(\"a\") List {{ for i in range(4) key i {{ if i == 3 {{ {row} }} else {{ Text(\"b\") }} }} }} }}");
        let document = compiled(&source);
        let facts = super::node_facts::nodes(&decode(&document.encoded().unwrap(), DecodeProfile::Bundled).unwrap());
        let kinds = document.nodes.iter().map(|node| node.kind);
        kinds.zip(facts).filter(|(_, facts)| facts & HOLDS_FIELDS != 0).map(|(kind, _)| kind).collect::<Vec<_>>()
    };
    assert_eq!(holding("Slider($day)"), []);
    for (field, kind) in [
        ("TextField(text: $value)", NodeKind::TextField),
        ("SearchField(text: $value)", NodeKind::SearchField),
        ("TimePicker($day)", NodeKind::TimePicker),
    ] {
        let found = holding(field);
        for above in [NodeKind::Vstack, NodeKind::List, NodeKind::ForEach, NodeKind::Conditional, kind] {
            assert!(found.contains(&above), "{field}: {above:?} is not in {found:?}");
        }
        assert!(!found.contains(&NodeKind::Text), "{field}");
    }
}

#[test]
fn a_node_outside_the_page_takes_no_child_from_it() {
    use super::node_facts::{HOLDS_FIELDS, HOLDS_SCROLLS, HOLDS_TOOLTIP};
    let tip = Prop { key: PropKey::Tooltip, value: PropValue::Constant(Value::string("tip")) };
    let nodes = [
        node(NodeKind::TextField, vec![tip], &[]),
        node(NodeKind::Scroll, vec![], &[0]),
        node(NodeKind::List, vec![], &[1]),
        node(NodeKind::Vstack, vec![], &[0, 1]),
    ];
    let flags = counted(&nodes, 2);
    let holding = |fact| (0..flags.len()).filter(|&at| flags[at] & fact != 0).collect::<Vec<_>>();
    assert_eq!(holding(HOLDS_TOOLTIP), [0, 1, 2]);
    assert_eq!(holding(HOLDS_FIELDS), [0, 1, 2]);
    assert_eq!(holding(HOLDS_SCROLLS), [2]);
}

#[test]
fn nodes_outside_the_page_hold_nothing_of_it() {
    let tip = Prop { key: PropKey::Tooltip, value: PropValue::Constant(Value::string("tip")) };
    let nodes = [
        node(NodeKind::Vstack, vec![tip], &[1]),
        node(NodeKind::Vstack, vec![], &[0]),
        node(NodeKind::Spacer, vec![], &[]),
    ];
    assert_eq!(answers(&nodes, 2).tooltips, BTreeSet::new());
}

#[test]
fn the_decoder_answers_which_kinds_the_nodes_of_a_document_have() {
    let document = compiled("VStack { Text(\"a\") if true { HStack { Rect() } } }");
    let bytes = document.encoded().unwrap();
    let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let words = super::tables::tail(&decoded);
    let kinds = u64::from(words[0]) | u64::from(words[1]) << 32;
    for node in &document.nodes {
        assert!(kinds & 1 << node.kind as u8 != 0, "{:?}", node.kind);
    }
    assert_eq!(kinds.count_ones(), document.nodes.iter().map(|node| node.kind as u8).collect::<BTreeSet<_>>().len() as u32);
}

#[test]
fn a_node_says_whether_its_node3d_names_a_model_file() {
    use super::node_facts::HOLDS_MODEL;
    let record = |pairs: &[(&str, &str)]| {
        Value::Record(loom_compiler::Record::from_pairs(
            pairs.iter().map(|&(key, value)| (key.into(), Value::string(value))),
        ))
    };
    let held = |value: PropValue, expression: Option<&[(&str, &str)]>| {
        let mut document = compiled("VStack { Rect() }");
        if let Some(pairs) = expression {
            let mut code: Vec<_> = pairs.iter().map(|&(_, value)| loom_compiler::Instr::Push(Value::string(value))).collect();
            code.push(loom_compiler::Instr::MakeRecord(pairs.iter().map(|&(key, _)| key.into()).collect()));
            document.exprs = vec![loom_compiler::Expr::new(code)];
        }
        document.nodes[1].props.push(Prop::new(PropKey::Node3d, value));
        let bytes = document.encoded().unwrap();
        let decoded = decode(&bytes, DecodeProfile::Bundled).unwrap();
        super::node_facts::nodes(&decoded).iter().any(|facts| facts & HOLDS_MODEL != 0)
    };
    assert!(held(PropValue::Constant(record(&[("kind", "model")])), None));
    assert!(!held(PropValue::Constant(record(&[("kind", "box"), ("asset", "a")])), None));
    assert!(!held(PropValue::Constant(Value::string("model")), None));
    assert!(held(PropValue::Expr(0), Some(&[("kind", "box"), ("asset", "a")])));
    assert!(!held(PropValue::Expr(0), Some(&[("kind", "model")])));
}

fn named(source: &str, list: fn(&loom_runtime::document::Document<'_>) -> Vec<u32>) -> Vec<String> {
    let bytes = compiled(source).encoded().unwrap();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let text = |&id: &u32| document.constants.string(loom_runtime::model::StringId(id)).unwrap().to_owned();
    list(&document).iter().map(text).collect()
}

#[test]
fn component_image_names_keep_first_use_order_and_skip_state() {
    let source = r#"
        state custom = "icon.dynamic"
        component Option(icon, title) { HStack { Image(icon) Text(title).fillWidth() } }
        VStack {
            Image("icon.logo").frame(width: 40, height: 40)
            Option(icon: "symbol:a:18:accent", title: "Reads chats")
            Option(icon: "symbol:b:18:accent", title: "Asks first")
            Option(icon: "symbol:a:18:accent", title: "Again")
            Image(custom)
        }
    "#;
    assert_eq!(named(source, super::host_lists::images), ["icon.logo", "symbol:a:18:accent", "symbol:b:18:accent"]);
}

#[test]
fn a_document_names_the_pictures_of_every_branch_once() {
    use super::host_lists::images;
    let source = r#"
state open = false
state icon = "dynamic"
VStack {
    Image("second")
    if open { Image("hidden") }
    Image(icon)
    Image("first").checkmark("tick")
    Image("second")
    Image("")
}
"#;
    let mut names = named(source, images);
    assert_eq!(names[0], "second");
    names.sort();
    assert_eq!(names, ["first", "hidden", "second", "tick"]);
    assert!(named("Text(\"image\")", images).is_empty());
}

#[test]
fn screens_are_found_in_expressions_record_keys_and_properties() {
    use super::host_lists::screens;
    let source = r#"
let routes = ["settings.rows": "rows", "other": "x"]
state on = false
state next = ""
VStack { Text("pay.sheet")
Text(routes[next] ?? "").onTap { next = "settings.main" } }
"#;
    let mut names = named(source, screens);
    names.sort();
    assert_eq!(names, ["pay.sheet", "settings.main", "settings.rows"]);
    let many: String = (0..80).map(|i| format!("Text(\"page.n{i}\")\n")).collect();
    assert_eq!(named(&format!("VStack {{\n{many}}}"), screens).len(), 64);
    assert!(named("VStack { Text(\"a..b\") Text(\".a\") Text(\"a b.c\") Text(\"x.default\") }", screens).is_empty());
}

#[test]
fn each_use_of_a_hidden_component_keeps_its_ids_in_the_contract() {
    use loom_runtime::model::{StringId, Value as WireValue};
    let ids = |body: &str, uses: &str, other: &str| {
        let source = format!("{other}component Row(name, shown = false) {{ {body} }}\nVStack {{ {uses} }}");
        let page = compiled(&source);
        let bytes = page.encoded().unwrap();
        let decoded = decode(&bytes, DecodeProfile::Standard).unwrap();
        assert!(page.meta.get("contractVersion").is_none());
        if let Some(WireValue::Record(meta)) = decoded.meta {
            let (keys, _) = decoded.constants.record(meta).unwrap();
            assert!(!keys.iter().any(|&key| decoded.constants.string(key) == Some("contractVersion")));
        }
        assert!(page.handlers.is_empty() && decoded.handlers.is_empty());
        assert!(page.actions.is_empty() && super::host_lists::events(&decoded).is_empty());
        assert_eq!(page.state.len(), decoded.slots.len());
        for (slot, read) in page.state.iter().zip(&decoded.slots) {
            assert_eq!(decoded.constants.string(read.name), Some(slot.name.as_ref()));
            assert!(slot.initial.as_list().is_some() && matches!(read.initial, WireValue::List(_)));
        }
        let mut ids: Vec<_> = super::host_lists::ids(&decoded).into_iter()
            .map(|id| decoded.constants.string(StringId(id)).unwrap().to_owned())
            .collect();
        ids.sort();
        let original: BTreeSet<_> = page.nodes.iter().filter_map(|node| match node.prop(PropKey::Id) {
            Some(PropValue::Constant(Value::String(id))) => Some(id.to_string()),
            _ => None,
        }).collect();
        assert_eq!(original.into_iter().collect::<Vec<_>>(), ids);
        ids
    };
    let direct = r#"if shown { Text(name).id(name) } else { Text(name) }"#;
    let rows = r#"Row("a") Row("b") Row("c")"#;
    assert_eq!(ids(direct, rows, ""), ["a", "b", "c"]);
    assert_eq!(ids(direct, r#"Row("a", shown: true) Row("b") Row("c", shown: true)"#, ""), ["a", "b", "c"]);
    let nested = r#"if shown { VStack { if name == "b" { Text("x") } else { Text(name).id("row-" + name) } } } else { Text(name) }"#;
    assert_eq!(ids(nested, rows, ""), ["row-a", "row-b", "row-c"]);
    let fixed = r#"if shown { Text(name).id("title") } else { Text(name) }"#;
    assert_eq!(ids(fixed, r#"Row("a") Row("b")"#, ""), ["title"]);
    let inner = r#"if shown { Mark(name) Mark("fixed") } else { Text(name) }"#;
    let mark = "component Mark(id, visible = false) { if visible { Text(id).id(id) } else { Text(id) } }\n";
    assert_eq!(ids(inner, r#"Row("a") Mark("b") Row("b") Row("c") Row("c")"#, mark), ["a", "b", "c", "fixed"]);
    assert_eq!(ids(inner, r#"Mark("a") Row("a") Row("b") Mark("d")"#, mark), ["a", "b", "d", "fixed"]);
    for body in [
        r#"let key = name + "!" if shown { Text(key).id(key) }"#,
        r#"if shown { let key = name + "!" Text(key).id(key) }"#,
        r#"let row = ["key": name + "!"] if shown { Text(name).id(row.key) }"#,
    ] {
        let stack = format!("VStack {{ {body} }}");
        let repeated = r#"for item in rows { Row(item) } Row("a") Row("b") for item in rows { Row(item) }"#;
        assert_eq!(ids(&stack, repeated, "state rows = [\"x\"]\n"), ["a!", "b!"]);
        assert_eq!(ids(&stack, r#"Row("a") Row("b") Row("c", shown: true) Row("b")"#, ""), ["a!", "b!", "c!"]);
        let outer = "component Outer(title, open = false) { VStack { if open { Row(title) Row(\"in-\" + title) } } }\n";
        assert_eq!(ids(&stack, r#"Outer("a") Outer("b") Outer("a", open: true)"#, outer), ["a!", "b!", "in-a!", "in-b!"]);
    }
    let joined = r#"let key = name + "!" if shown { VStack { slot part(key) } } else { Text(name) }"#;
    let slots = r#"Row("a") { slot part(key) { Text(key).id("s" + key) } } Row("b") { slot part(key) { Text(key).id("t" + key) } }"#;
    assert_eq!(ids(joined, slots, ""), ["sa!", "tb!"]);
}

#[test]
fn a_contract_is_told_the_events_ids_and_roles_of_a_page() {
    use super::host_lists::{events, ids, roles};
    let source = r#"
state on = false
VStack {
    Rect().id("border").onTap { emit("close") }
    if on { Rect().id("scrim").accessibilityRole("button").onTap { if on { emit("close", 1, 2) } else { emit("close") } } }
    Text("x").id("border").accessibilityRole("button")
}
"#;
    let sorted = |list| {
        let mut names = named(source, list);
        names.sort();
        names
    };
    assert_eq!(sorted(ids), ["border", "scrim"]);
    assert_eq!(sorted(roles), ["button"]);
    let bytes = compiled(source).encoded().unwrap();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut found: Vec<(&str, u32)> = events(&document)
        .iter()
        .map(|&[name, count]| (document.constants.string(loom_runtime::model::StringId(name)).unwrap(), count))
        .collect();
    found.sort_unstable();
    assert_eq!(found, [("close", 0), ("close", 2)]);
}

#[test]
fn the_program_of_a_page_runs_from_its_own_bytes() {
    use crate::page::{expression::evaluate, frame::Writer, host::Asker, library};
    use loom_runtime::session::Input::{self, List, Text};
    extern "C" fn ask(_: u64, _: u32, _: u64, _: usize) {}
    let source = r#"
state kind = "greeting"
func screen(name) = "business." + name
meta analytics = screen(kind)
meta width = 340
Text(kind).id("unused")
"#;
    let bytes = compiled(source).encoded().unwrap();
    let prefix = loom_runtime::binary::BinaryPrefix::read(&bytes, DecodeProfile::Bundled.into()).unwrap();
    let (document, places) = loom_runtime::document::decode_body(prefix, loom_runtime::document::VectorLimits::APP, false).unwrap();
    let opening = super::host_lists::opening(&document);
    let [[key, expression]] = opening[..] else { panic!("{opening:?}") };
    assert_eq!(document.constants.string(loom_runtime::model::StringId(key)), Some("analytics"));
    let program = [&bytes[..places.tables], &bytes[places.expressions]].concat();
    let packet = |value: Input<'_>| {
        let mut writer = Writer(b"LPI1".to_vec());
        library::input(&mut writer, value).unwrap();
        writer.0
    };
    for (state, expected) in [("greeting", "business.greeting"), ("away", "business.away")] {
        let input = packet(List(&[List(&[Text(state)]), List(&[])]));
        let answer = evaluate(Some(&program), expression, false, Some(&input), Asker::new(0, ask));
        let result = crate::find::<Vec<u8>>(answer.id).unwrap();
        assert_eq!(result[4..], packet(Text(expected))[4..]);
        assert!(crate::free(answer.id));
    }
    assert!(super::host_lists::plan(&document).is_none());
}

#[test]
fn a_plan_is_the_list_of_the_only_binding_of_a_stack() {
    use super::host_lists::plan;
    let found = |source: &str| {
        let bytes = compiled(source).encoded().unwrap();
        plan(&decode(&bytes, DecodeProfile::Bundled).unwrap())
    };
    assert!(found("state row = nil\nVStack { Spacer() }").is_none());
    assert!(found("state row = nil\nstate h = 5\nVStack { let size = row.h + h; Spacer().frame(height: size) }").is_none());
    let row = "let row = [\"n\": event]\n";
    assert!(found(&format!("state event = nil\nVStack {{\n{row}Text(\"\\(row.n)\") }}")).is_some());
    assert!(found("state event = nil\nVStack { Text(\"\\(event)\") }").is_none());
    assert!(found(&format!("state event = nil\nstate more = 1\nVStack {{\n{row}Text(\"\\(row.n) \\(more)\") }}")).is_none());
}

#[test]
fn nested_fields_and_single_event_actions_keep_document_order() {
    use super::host_lists::{fields, sole_events};
    let source = r#"
        state peer = [:]
        VStack {
            Text("\(peer.title) \(peer.photo.width)").onTap { emit("menu", 1) }
            Text("two").onTap { emit("open") emit("close") }
        }
    "#;
    assert_eq!(named(source, fields), ["title", "photo", "width"]);
    let bytes = compiled(source).encoded().unwrap();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let events = sole_events(&document);
    let event = |index| {
        let id = *events.get(usize::try_from(index).ok()?)?;
        document.constants.string(loom_runtime::model::StringId(id))
    };
    assert_eq!([-1, 0, 1, 2].map(event), [None, Some("menu"), None, None]);
}

#[test]
fn a_document_names_its_calls_fields_and_the_actions_that_only_send_an_event() {
    use super::host_lists::{calls, fields, sole_events, source_calls};
    let mut source = compiled("Text(\"a\")");
    let text = |value: &str| Instr::Push(Value::from(value));
    source.functions = vec!["network.get".into(), "socket.connect".into()];
    source.exprs = [
        vec![text("https://a.example")],
        vec![text("https://"), text("b.example"), Instr::Concat(2)],
        vec![text("c"), text("d"), Instr::Binary(BinaryOp::Add)],
        vec![text("e"), Instr::Call(Builtin::Upper, 1)],
        vec![Instr::Push(Value::Int(7))],
        vec![Instr::Push(Value::Null), Instr::Field("peerId".into()), Instr::Field("peerId".into())],
    ]
    .map(Expr::new)
    .into();
    let host = |argument| ActionOp::Host { function: 0, args: vec![argument] };
    let emit = |name: &str| ActionOp::Emit { name: name.into(), args: vec![] };
    let when = |then, otherwise| ActionOp::IfElse { cond: 4, then, otherwise };
    let action = |ops| Action { ops, overlap: Default::default() };
    source.actions = vec![
        action(vec![host(0), when(vec![host(1), ActionOp::Animate { duration: 1, curve: None, ops: vec![host(2)] }], vec![host(3), host(4)])]),
        action(vec![emit("menu")]),
        action(vec![when(vec![emit("menu")], vec![])]),
        action(vec![when(vec![emit("menu")], vec![emit("other")])]),
        action(vec![emit("menu"), emit("menu")]),
        action(vec![]),
    ];
    let bytes = source.encoded().unwrap();
    let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut found = calls(&document);
    found.sort();
    let known = |value: &str| (0, Some(value.to_string()));
    assert_eq!(found, [(0, None), (0, None), known("cd"), known("https://a.example"), known("https://b.example")]);
    assert!(source_calls(&document).is_empty());
    let name = |id: u32| document.constants.string(loom_runtime::model::StringId(id));
    assert_eq!(fields(&document).into_iter().map(name).collect::<Vec<_>>(), [Some("peerId")]);
    let menu = Some("menu");
    assert_eq!(sole_events(&document).into_iter().map(name).collect::<Vec<_>>(), [None, menu, menu, None, None, None]);
}

#[test]
fn a_page_that_names_a_function_twice_still_shows_the_addresses_it_calls() {
    use super::host_lists::{calls, source_calls};
    let mut source = compiled("Text(\"a\")");
    let text = |value: &str| Instr::Push(Value::from(value));
    source.functions = ["network.get", "network.get", "socket.connect", "text.size", "text.size"].map(Into::into).into();
    source.exprs = [
        vec![text("https://"), text("a.example"), Instr::Binary(BinaryOp::Add)],
        vec![text("wss://"), text("b.example"), Instr::Concat(2)],
    ]
    .map(Expr::new)
    .into();
    let host = |function| ActionOp::Host { function, args: vec![0] };
    source.actions = vec![Action { ops: vec![host(0), host(1)], overlap: Default::default() }];
    source.state = vec![loom_compiler::StateSlot { name: "room".into(), initial: Value::Null }];
    source.sources = [loom_compiler::Source { slot: 0, function: 2, args: vec![0, 1] }].into();
    let bytes = source.encoded().unwrap();
    let document = decode(&bytes, DecodeProfile::Standard).unwrap();
    let known = |function, value: &str| (function, Some(value.to_string()));
    assert_eq!(calls(&document), [known(0, "https://a.example"), known(1, "https://a.example")]);
    assert_eq!(source_calls(&document), [known(2, "wss://b.example")]);
}

#[test]
fn a_binary_prefix_stops_at_the_header_and_preserves_function_order() {
    let header = [76u8, 79, 79, 77, 2, 0, 2, 1, 97, 3, 97, 46, 98, 0, 1, 0, 2, 1, 1];
    let state = loom_runtime::binary::read_state_table(&header, DecodeProfile::Standard).unwrap();
    let names = |ids: &[loom_runtime::model::StringId]| -> Vec<&str> {
        ids.iter().map(|id| state.constants.string(*id).unwrap()).collect()
    };
    assert_eq!(state.constants.string(state.title), Some("a"));
    assert_eq!(state.slots.iter().map(|s| state.constants.string(s.name).unwrap()).collect::<Vec<_>>(), ["a"]);
    assert_eq!(names(&state.functions), ["a.b"]);
    assert_eq!(loom_runtime::binary::read_state_table(&header[..12], DecodeProfile::Standard).unwrap_err().offset, 10);
    for count in [0, 1, 17, 64] {
        let mut source = compiled("Spacer()");
        let functions: Vec<String> = (0..count).map(|i| format!("host.call{i}")).collect();
        source.functions = functions.iter().map(|s| s.as_str().into()).collect();
        let bytes = source.encoded().unwrap();
        let table = loom_runtime::binary::read_state_table(&bytes, DecodeProfile::Bundled).unwrap();
        let read: Vec<&str> = table.functions.iter().map(|id| table.constants.string(*id).unwrap()).collect();
        assert_eq!(read, functions);
    }
}

#[test]
fn keyed_list_rows_keep_their_reveal_actions_in_the_encoded_document() {
    let source = r#"state rows = [1, 2, 3]
state text = ""
state actions = [["id": "delete", "title": "Delete", "destructive": true]]
VStack(spacing: 0) {
    TextField("Search", text: $text).frame(height: 30).fillWidth().id("search")
    ScrollView {
        List(spacing: 0) {
            for r in rows key r {
                Rect().fill(.card).frame(height: 62).fillWidth()
                    .reveal(trailing: actions) { emit("reveal", action) }
            }
        }
    }.fillHeight()
}.fillWidth().fillHeight()"#;
    let bytes = crate::page::motion_tests::test_document(source);
    let doc = decode(&bytes, DecodeProfile::Standard).unwrap();
    assert!(doc.tree.nodes.iter().any(|node| {
        let props = node.properties.slice(&doc.tree.properties).unwrap();
        [PropKey::Reveal, PropKey::OnReveal].iter().all(|key| props.iter().any(|p| p.key == *key as u16))
    }));
}

#[test]
fn a_document_says_whether_an_action_of_it_waits() {
    use super::host_lists::{WAITS, flags};
    let site = || loom_compiler::AwaitSite { timeout: -1, waits: false, result_local: -1, resume: -1, catch_local: -1, on_error: -1 };
    let branch = || loom_compiler::AwaitBranch { function: 0, args: vec![] };
    let waits = |ops: Vec<ActionOp>, overlap| {
        let mut source = compiled("state on = false\nText(\"a\").onTap { on = true }");
        source.functions = vec!["network.get".into()];
        source.actions[0] = Action { ops, overlap };
        flags(&decode(&source.encoded().unwrap(), DecodeProfile::Bundled).unwrap()) & WAITS != 0
    };
    let together = loom_compiler::Overlap::Together;
    assert!(!waits(vec![ActionOp::Toggle { slot: 0 }], together));
    assert!(!waits(vec![], together));
    assert!(waits(vec![], loom_compiler::Overlap::Exclusive));
    assert!(waits(vec![ActionOp::AwaitHost { function: 0, args: vec![], site: site() }], together));
    assert!(waits(vec![ActionOp::IfElse { cond: 0, then: vec![], otherwise: vec![ActionOp::AwaitGroup { race: true, branches: vec![branch(), branch()], site: site() }] }], together));
}

#[test]
fn row_plans_read_changing_record_shapes_and_reduce_each_input() {
    use crate::page::{expression::evaluate, frame::Writer, host::Asker, library};
    use loom_runtime::session::Input::{self, Int, List, Null, Record, Text};
    extern "C" fn ask(_: u64, _: u32, _: u64, _: usize) {}
    let packet = |value: Input<'_>| {
        let mut writer = Writer(b"LPI1".to_vec());
        library::input(&mut writer, value).unwrap();
        writer.0
    };
    for (source, shapes) in [
        ("state row = nil\nVStack { let name = row.name; Text(str(name)) }", true),
        (r#"
            state metrics = nil
            func measure(m) = ["height": reduce(m.lines, m.inset * 2, (total, line) => total + line)]
            VStack {
                let result = measure(metrics)
                Spacer().frame(height: result.height)
            }
        "#, false),
    ] {
        let bytes = compiled(source).encoded().unwrap();
        let prefix = loom_runtime::binary::BinaryPrefix::read(&bytes, DecodeProfile::Bundled.into()).unwrap();
        let (document, places) = loom_runtime::document::decode_body(prefix, loom_runtime::document::VectorLimits::APP, false).unwrap();
        let expression = super::host_lists::plan(&document).unwrap();
        let program = [&bytes[..places.tables], &bytes[places.expressions]].concat();
        let check = |row: Input<'_>, expected: Input<'_>| {
            let input = packet(List(&[List(&[row]), List(&[])]));
            let answer = evaluate(Some(&program), expression, false, Some(&input), Asker::new(0, ask));
            let result = crate::find::<Vec<u8>>(answer.id).unwrap();
            assert_eq!(result[4..], packet(expected)[4..]);
            assert!(crate::free(answer.id));
        };
        if shapes {
            let p = Record(&[("name", Text("p")), ("id", Int(1))]);
            let q = Record(&[("name", Text("q")), ("title", Text("t")), ("id", Int(2))]);
            for _ in 0..3 {
                check(p, Text("p"));
                check(q, Text("q"));
                check(Record(&[("id", Int(3))]), Null);
                check(p, Text("p"));
            }
        } else {
            for n in [2, 7, 0, 2] {
                check(Record(&[("lines", List(&[Int(10), Int(15)])), ("inset", Int(n))]), Record(&[("height", Int(25 + n * 2))]));
            }
        }
    }
}

#[test]
fn decoded_documents_report_features_of_models_and_named_handlers() {
    let features = |source: &str| {
        let bytes = compiled(source).encoded().unwrap();
        let doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
        loom_page_rules::engine_features(&doc).into_iter().map(|f| (f.version, f.name)).collect::<Vec<_>>()
    };
    assert!(features(r#"VStack { Text("a") }"#).is_empty());
    let model = features(r##"Scene3D(background: "#000") { Model("dog.glb").materialColors(["hood": "#111111"]) }.frame(height: 100)"##);
    assert_eq!(model.last(), Some(&("1.9.0", "Model .materialColors".to_owned())));
    let composer = ("1.3.0", "on composerInput or on composerCommand".to_owned());
    for (name, expected) in [("turn", false), ("composerInput", true)] {
        let page = format!("state count = 0\non {name}() {{ count += 1 }}\nRect()");
        assert_eq!(features(&page).contains(&composer), expected);
    }
}
