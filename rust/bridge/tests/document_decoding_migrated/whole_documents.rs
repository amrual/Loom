use crate::{
    assert_failure, assert_round_trip, documents::*, failure, fixture::*, pages::compiled,
};
use loom_compiler::{
    Action, ActionOp, AwaitBranch, AwaitSite, BinaryOp, Builtin, Document, EachOp, Expr, Instr,
    NodeKind, Overlap, Prop, PropKey, PropValue, TimerKind, TimerTarget, Trust, UnaryOp, Value,
};
use loom_runtime::{
    binary::{BinaryPrefix, DecodeError, DecodeProfile, ReadLimits, read_state_table},
    document::{Document as Decoded, VectorLimits, decode, decode_body},
};

fn read_within(bytes: &[u8], limits: ReadLimits) -> Result<Decoded<'_>, DecodeError> {
    let prefix = BinaryPrefix::read(bytes, limits)?;
    decode_body(prefix, VectorLimits::APP, false).map(|(decoded, _)| decoded)
}

fn standard() -> ReadLimits {
    DecodeProfile::Standard.into()
}

fn assert_refused(bytes: &[u8], limits: ReadLimits, message: &str, offset: usize, context: &str) {
    let error = read_within(bytes, limits).unwrap_err();
    assert_eq!(
        (error.message.as_str(), error.offset),
        (message, offset),
        "{context}"
    );
}

#[test]
fn every_instruction_and_action_is_read_and_written_unchanged() {
    use ActionOp::*;
    let mut source = document(vec![spacer()], 0);
    source.state = vec![slot(
        "rows",
        Value::list(vec![record(&[("key", Value::Int(1))])]),
    )];
    source.functions = vec!["host.first".into(), "host.second".into()];
    source.exprs = vec![
        Expr::new(vec![
            Instr::Frame(3),
            Instr::Push(Value::Double(-2.5)),
            Instr::Store(2),
            Instr::Slot(0),
            Instr::Local(2),
            Instr::Field("key".into()),
            Instr::Index,
            Instr::Unary(UnaryOp::Neg),
            Instr::Binary(BinaryOp::Add),
            Instr::JumpIfFalse(12),
            Instr::ShortCircuit(BinaryOp::Coalesce, 12),
            Instr::Jump(12),
            Instr::Call(Builtin::Upper, 1),
            Instr::Concat(2),
            Instr::MakeList(3),
            Instr::MakeRecord(["x", "y", "x"].map(Into::into).into()),
            Instr::Host(0, 3),
            Instr::Apply(1, 2),
            Instr::Each(EachOp::Map, 1, 4),
        ]),
        Expr::new(vec![Instr::Local(1)]),
    ];
    let leaf = vec![Toggle { slot: 0 }];
    let timer = |kind, key, delay, target, ops: &[ActionOp]| Timer {
        kind,
        key,
        delay,
        target,
        ops: ops.to_vec(),
    };
    let branch = |function, args: &[i32]| AwaitBranch {
        function,
        args: args.to_vec(),
    };
    let site = |[timeout, result_local, resume, catch_local, on_error]: [i32; 5]| AwaitSite {
        timeout,
        waits: false,
        result_local,
        resume,
        catch_local,
        on_error,
    };
    let ops = vec![
        Set { slot: 0, expr: 1 },
        Append { slot: 0, expr: 1 },
        Remove { slot: 0, index: 1 },
        Emit {
            name: "event".into(),
            args: vec![1, 0],
        },
        SetField {
            slot: 0,
            index: 1,
            field: "key".into(),
            expr: 0,
        },
        Animate {
            duration: 420,
            curve: None,
            ops: leaf.clone(),
        },
        IfElse {
            cond: 0,
            then: Vec::new(),
            otherwise: leaf.clone(),
        },
        Host {
            function: 1,
            args: vec![0],
        },
        Bind { expr: 1 },
        SetLocal {
            index: 255,
            expr: 0,
        },
        SetIndex {
            slot: 0,
            index: 1,
            expr: 0,
        },
        timer(TimerKind::After, None, 0, TimerTarget::Discard, &leaf),
        timer(TimerKind::Every, None, 1, TimerTarget::Bind, &[]),
        timer(TimerKind::Debounce, Some(0), 1, TimerTarget::Local(5), &[]),
        timer(
            TimerKind::Throttle,
            Some(1),
            0,
            TimerTarget::State(0),
            &leaf,
        ),
        CancelTimer { expr: 1 },
        AwaitHost {
            function: 0,
            args: vec![1],
            site: site([-1, 3, 1, -1, -1]),
        },
        Jump { action: 1 },
        AwaitGroup {
            race: true,
            branches: vec![branch(0, &[0, 1]), branch(1, &[1])],
            site: site([1, 0, 1, 4, 0]),
        },
    ];
    source.actions = vec![
        Action {
            ops,
            overlap: Overlap::Exclusive,
        },
        Action {
            ops: leaf,
            overlap: Overlap::Together,
        },
    ];
    let bytes = assert_round_trip(&source);
    let prepared = read(&read_within(&bytes, standard()).unwrap());
    assert_same(&prepared, &source, "after its prefix");
    assert_eq!(prepared.encoded().unwrap(), bytes);
}

#[test]
fn a_header_is_enough_for_a_summary_and_errors_of_the_body_come_after_it() {
    let header = [
        76, 79, 79, 77, 2, 0, 2, 1, 97, 3, 97, 46, 98, 0, 1, 0, 2, 1, 1,
    ];
    let summary = read_state_table(&header, DecodeProfile::Standard).unwrap();
    let text = |id| summary.constants.string(id).unwrap();
    assert_eq!(text(summary.title), "a");
    let state: Vec<_> = summary.slots.iter().map(|slot| text(slot.name)).collect();
    let functions: Vec<_> = summary.functions.iter().map(|&name| text(name)).collect();
    assert_eq!((state, functions), (vec!["a"], vec!["a.b"]));

    assert!(BinaryPrefix::read(&header, standard()).is_ok());
    assert_failure(&header, "unexpected end", header.len(), "body");
    let Err(error) = BinaryPrefix::read(&header[..12], standard()) else {
        panic!("a cut table of texts")
    };
    assert_eq!(
        (error.message.as_str(), error.offset),
        ("string past end", 10)
    );
}

#[test]
fn a_tree_deeper_than_the_compact_heights_is_read_up_to_its_own_limit() {
    let mut nodes = vec![spacer()];
    nodes.extend((0..255).map(|child| parent(NodeKind::Vstack, [child])));
    let source = document(nodes, 255);
    let bytes = source.encoded().unwrap();
    let limits = |depth, strings| ReadLimits {
        depth,
        strings,
        ..standard()
    };
    let deepest = limits(255, standard().strings);
    assert_same(
        &read(&read_within(&bytes, deepest).unwrap()),
        &source,
        "255 levels",
    );
    let lower = limits(254, standard().strings);
    assert_refused(&bytes, lower, "tree too deep", 0, "254 levels");
    assert_refused(
        &bytes,
        limits(254, -1),
        "value 1 over limit -1",
        7,
        "negative string count",
    );
}

#[test]
fn a_document_follows_the_limits_that_its_reader_sets() {
    let mut source = document(vec![parent(NodeKind::Vstack, [1]), spacer()], 0);
    let tree = document(source.nodes.clone(), 0);
    source.state = vec![slot("x", Value::list(vec![Value::Bool(true)]))];
    source.exprs = vec![Expr::new(vec![Instr::Push(Value::Null)])];
    source.actions = vec![Action {
        ops: Vec::new(),
        overlap: Overlap::Together,
    }];
    let before_list = [
        &Fixture::tables(4, &["", "x"], None).bytes[..],
        &[0, 1, 1, 6],
    ]
    .concat();
    let before_expressions = [&before_list[..], &[1, 2, 0]].concat();
    let before_nodes = [&before_expressions[..], &[1, 1, 0, 0], &[1, 0]].concat();
    let bytes = [
        &before_nodes[..],
        &STACK_AND_SPACER,
        &NO_HANDLERS_SOURCES_OR_META,
    ]
    .concat();
    let refused = |field: &str, limits: ReadLimits, message: &str, offset: usize| {
        assert_refused(&bytes, limits, message, offset, field);
    };
    let reads = |bytes: &[u8], limits: ReadLimits, expected: &Document, field: &str| {
        assert_same(&read(&read_within(bytes, limits).unwrap()), expected, field);
    };
    type Change = fn(&mut ReadLimits, usize);
    let cases: [(&str, Change, usize, &str, usize); 6] = [
        (
            "document size",
            |limits, n| limits.bytes = n,
            bytes.len(),
            "too large",
            0,
        ),
        (
            "string count",
            |limits, n| limits.strings = n as i64,
            2,
            "value 2 over limit 1",
            header(4).len() + 1,
        ),
        (
            "state list count",
            |limits, n| limits.collection = n as i64,
            1,
            "value 1 over limit 0",
            before_list.len() + 1,
        ),
        (
            "state list element",
            |limits, n| limits.depth = n,
            2,
            "value too deep",
            before_list.len() + 1,
        ),
        (
            "expression count",
            |limits, n| limits.expressions = n as i64,
            1,
            "value 1 over limit 0",
            before_expressions.len() + 1,
        ),
        (
            "node count",
            |limits, n| limits.nodes = n as i64,
            2,
            "value 2 over limit 1",
            before_nodes.len() + 1,
        ),
    ];
    for (field, change, boundary, message, offset) in cases {
        let mut limits = standard();
        change(&mut limits, boundary);
        reads(&bytes, limits, &source, field);
        change(&mut limits, boundary - 1);
        refused(field, limits, message, offset);
    }

    let no_expressions = ReadLimits {
        expressions: 0,
        ..standard()
    };
    let action_count = [&before_expressions[..], &[0, 1]].concat();
    assert_refused(
        &action_count,
        no_expressions,
        "value 1 over limit 0",
        action_count.len(),
        "action count",
    );

    let mut shaped = source.clone();
    shaped.state = vec![slot("x", record(&[("x", Value::Int(5))]))];
    let shapes = |shapes| ReadLimits {
        shapes,
        ..standard()
    };
    let shaped_bytes = shaped.encoded().unwrap();
    assert_eq!(shaped_bytes[4], 6);
    reads(&shaped_bytes, shapes(1), &shaped, "one shape");
    let shape_count = [&Fixture::tables(6, &["", "x"], None).bytes[..], &[1]].concat();
    assert_refused(
        &shape_count,
        shapes(0),
        "value 1 over limit 0",
        shape_count.len(),
        "shape count",
    );
    let shape_keys = [&Fixture::tables(6, &[""], None).bytes[..], &[2, 1, 0, 1]].concat();
    let one_string = ReadLimits {
        strings: 1,
        ..standard()
    };
    assert_refused(
        &shape_keys,
        one_string,
        "bad shape",
        shape_keys.len(),
        "second shape key count",
    );

    let depth = |depth| ReadLimits {
        depth,
        ..standard()
    };
    let tree_bytes = [
        &Fixture::tables(1, &[""], None).bytes[..],
        &TITLE_AND_EMPTY_TABLES[1..],
        &STACK_AND_SPACER,
    ]
    .concat();
    reads(&tree_bytes, depth(1), &tree, "one level");
    assert_refused(
        &tree_bytes,
        depth(0),
        "tree too deep",
        1,
        "stack child depth",
    );
}

#[test]
fn expressions_with_the_same_code_differ_when_they_call_different_ones() {
    let linked = |source: &Document| {
        let bytes = source.encoded().unwrap();
        let mut found = read(&decode(&bytes, DecodeProfile::Bundled).unwrap());
        Expr::link(&mut found.exprs);
        found
    };
    let page = |index| {
        let mut source = document(
            vec![node(
                NodeKind::Text,
                vec![Prop::new(PropKey::Text, PropValue::Expr(0))],
            )],
            0,
        );
        source.state = vec![slot("a", Value::Int(1)), slot("b", Value::Int(2))];
        source.exprs = vec![
            Expr::new(vec![Instr::Apply(1, 0)]),
            Expr::new(vec![Instr::Slot(index)]),
        ];
        source
    };
    let (first, again, other) = (linked(&page(0)), linked(&page(0)), linked(&page(1)));
    assert_same(&first, &again, "the same page");
    assert_eq!(first.exprs[0].code, other.exprs[0].code);
    assert_ne!(first.exprs[0], other.exprs[0]);
    let nested = |tail: &str| {
        let source = format!(
            r#"
state a = "x"
func inner() -> string {{ a + "{tail}" }}
func outer() -> string {{ inner() }}
VStack {{ HStack {{ Text(outer()) }} }}
"#
        );
        linked(&compiled(&source, Trust::App))
    };
    assert_same(&nested("1"), &nested("1"), "the same functions");
    assert_ne!(nested("1").exprs, nested("2").exprs);
}

#[test]
fn a_record_of_an_old_file_keeps_its_keys_when_it_is_written_again() {
    let keys = ["\u{ac00}a", "\u{1100}\u{1161}"];
    let mut source = document(vec![spacer()], 0);
    let row = record(&[(keys[1], Value::Int(1)), (keys[0], Value::Int(2))]);
    source.state = vec![slot("row", row)];
    let old = [
        &Fixture::tables(4, &["", "row", keys[0], keys[1]], None).bytes[..],
        &[0, 1, 1, 7, 2, 2, 3, 4, 3, 3, 2, 0, 0, 0],
        &SPACER_ROOT,
        &NO_HANDLERS_SOURCES_OR_META,
    ]
    .concat();
    let found = read(&decode(&old, DecodeProfile::Standard).unwrap());
    assert_same(&found, &source, "version 4");
    let Value::Record(row) = &found.state[0].initial else {
        panic!()
    };
    let written: Vec<&str> = row.iter().map(|(key, _)| &**key).collect();
    assert_eq!(written, keys);
    let again = found.encoded().unwrap();
    assert_eq!(again[4], 6);
    assert_same(
        &read(&decode(&again, DecodeProfile::Standard).unwrap()),
        &source,
        "version 6",
    );
}

fn leaves(mut nodes: Vec<loom_compiler::Node>) -> Document {
    let root = nodes.len();
    nodes.push(parent(NodeKind::Vstack, 0..root));
    document(nodes, root)
}

#[test]
fn a_list_is_known_only_when_all_of_it_is_the_same() {
    let rect = |radius| {
        node(
            NodeKind::Rect,
            vec![
                int(PropKey::Width, 10),
                int(PropKey::Height, 20),
                int(PropKey::CornerRadius, radius),
            ],
        )
    };
    let source = leaves(
        (0..300)
            .map(|n| rect(if n == 200 { 3 } else { 2 }))
            .collect(),
    );
    let bytes = assert_round_trip(&source);
    let decoded = decode(&bytes, DecodeProfile::Standard).unwrap();
    assert_eq!(shared_lists(&decoded), 2);
}

#[test]
fn a_known_list_still_pays_for_the_values_inside_it() {
    let values = Value::list(vec![Value::Int(1); 15]);
    let leaf = node(NodeKind::Rect, vec![constant(PropKey::Width, values)]);
    let count = (1 << 20) / 16;
    let bytes = |count| leaves(vec![leaf.clone(); count]).encoded().unwrap();
    assert!(decode(&bytes(count - 1), DecodeProfile::Standard).is_ok());
    assert_eq!(failure(&bytes(count + 1)).0, "too many constant values");
}

const LAZY: &str = "state a = false\nstate b = 1\nText(\"\\(a && b > 0)\")";

#[test]
fn only_short_circuits_need_version_ten() {
    let plain = "state a = false\nstate b = 1\nText(\"\\(a && b) \\(a ?? 2)\")";
    let plain = compiled(plain, Trust::App).encoded().unwrap();
    assert!(u16::from_le_bytes([plain[4], plain[5]]) < 10);

    let lazy = compiled(LAZY, Trust::App);
    let mut bytes = lazy.encoded().unwrap();
    assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 10);
    let mut found = read(&decode(&bytes, DecodeProfile::Standard).unwrap());
    assert_eq!(found.encoded().unwrap(), bytes);
    Expr::link(&mut found.exprs);
    assert_same(&found, &lazy, "short circuit");
    bytes[4] = 9;
    assert_eq!(failure(&bytes).0, "bad instr");
}

#[test]
fn broken_short_circuits_are_refused() {
    let lazy = compiled(LAZY, Trust::App);
    let is_short = |op: &Instr| matches!(op, Instr::ShortCircuit(..));
    let index = lazy
        .exprs
        .iter()
        .position(|expression| expression.code.iter().any(is_short))
        .unwrap();
    for (op, target, message) in [
        (BinaryOp::And, 0, "bad jump target"),
        (BinaryOp::Or, 9, "bad jump target"),
        (BinaryOp::Add, 3, "bad short circuit"),
    ] {
        let mut broken = lazy.clone();
        broken.exprs[index] = Expr::new(vec![
            Instr::Slot(0),
            Instr::ShortCircuit(op, target),
            Instr::Slot(1),
        ]);
        assert_eq!(failure(&broken.encoded().unwrap()).0, message, "{op:?}");
    }
}

#[test]
fn a_table_of_shapes_with_a_wrong_number_is_refused() {
    let source = r#"
state items = [["b": 1, "a": 2]]
Text("\(items[0].a)")
"#;
    let valid = compiled(source, Trust::User).encoded().unwrap();
    assert!(read_within(&valid, standard()).is_ok());
    let table = BinaryPrefix::read(&valid, standard()).unwrap().end();
    assert_eq!(valid[table..table + 2], [1, 2]);
    let mut unsorted = valid.clone();
    unsorted.swap(table + 2, table + 3);
    let changed = |place: usize, byte| {
        let mut bytes = valid.clone();
        bytes[table + place] = byte;
        bytes
    };
    for (name, bytes) in [
        ("unsorted", unsorted),
        ("empty", changed(1, 0)),
        ("out of range", changed(2, 0x7f)),
        ("huge", changed(0, 0x7f)),
    ] {
        assert!(read_within(&bytes, standard()).is_err(), "{name}");
    }
}

#[test]
fn a_page_from_an_old_file_is_the_same_page_and_is_written_as_a_new_one() {
    let source = r#"meta presentation = "modal"
state items = [["id": 1, "name": "a"], ["id": 2, "name": "b"]]
VStack { for it in items key it.id { Text(it.name) } }"#;
    let page = compiled(source, Trust::User);
    let new = page.encoded().unwrap();
    assert_eq!(new[4], 6);
    let files: [(u8, &[u8]); 2] = [
        (4, include_bytes!("../fixtures/rows-4.loom")),
        (5, include_bytes!("../fixtures/rows-5.loom")),
    ];
    for (version, old) in files {
        assert_eq!(old[4], version);
        let found = read(&decode(old, DecodeProfile::Standard).unwrap());
        assert_same(&found, &page, &format!("version {version}"));
        let presentation = found.meta.iter().find(|(key, _)| ***key == *"presentation");
        assert_eq!(presentation.map(|(_, value)| value), Some(&Value::from("modal")));
        assert_eq!(found.encoded().unwrap(), new);
    }
    let simple = compiled("state a = 1\nText(\"\\(a)\")", Trust::User);
    let simple_new = simple.encoded().unwrap();
    let v1 = b"LOOM\x01\0\x02\0\x01a\0\x01\x01\x03\x02\x01\x02\x01\0\x0a\x01\0\x01\x03\0\x01\0\x01\0\0\0";
    assert_eq!(v1[4], 1);
    let found_v1 = read(&decode(v1, DecodeProfile::Standard).unwrap());
    assert_same(&found_v1, &simple, "version 1");
    assert_eq!(found_v1.encoded().unwrap(), simple_new);
}
