#![forbid(unsafe_code)]

use loom_compiler::{
    BinaryOp::{self, Add, And, Coalesce, Eq, Gt, Or, Sub},
    Builtin,
    EachOp::{self, Count, Filter, Find, FindIndex, Map, Reduce, SortBy},
    Expr,
    Instr::{self, *},
    Options, PropKey, Record, UnaryOp, Value,
    libraries::{Libraries, Library},
    vm::{STACK_LIMIT, STEP_LIMIT},
};
use loom_runtime::{
    binary::DecodeProfile,
    document::{Instruction, decode},
    environment::Environment,
    host::{Binding, PureHost},
    layout::tree::Kind,
    model::{self, ExprId, SlotId, Trust},
    session::{Event, Input, Session, expression::Expressions},
    values::{Result as HostResult, Values},
};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const STEPS: usize = STEP_LIMIT as usize;
const OPERATORS: [BinaryOp; 3] = [And, Or, Coalesce];

#[derive(Default)]
struct Host(AtomicUsize);

impl PureHost for Host {
    fn reply(&self, _: &str, values: Values<'_>, arguments: &[model::Value]) -> HostResult<Option<Input<'_>>> {
        self.0.fetch_add(1, Relaxed);
        Ok(Some(match arguments.first().map(|&value| read(values, value)) {
            Some(Value::Int(n)) => Input::Int(n),
            _ => Input::Null,
        }))
    }
}

fn input(value: &Value) -> Input<'static> {
    match value {
        Value::Bool(b) => Input::Bool(*b),
        Value::Int(n) => Input::Int(*n),
        Value::Double(d) => Input::Double(*d),
        Value::String(text) => Input::Text(Box::leak(text.to_string().into_boxed_str())),
        Value::List(items) => Input::List(Box::leak(items.iter().map(input).collect())),
        Value::Record(record) => Input::Record(Box::leak(
            record.iter().map(|(key, value)| (&*Box::leak(key.to_string().into_boxed_str()), input(value))).collect(),
        )),
        _ => Input::Null,
    }
}

fn read(values: Values<'_>, value: model::Value) -> Value {
    match value {
        model::Value::Null => Value::Null,
        model::Value::Bool(b) => Value::Bool(b),
        model::Value::Int(n) => Value::Int(n),
        model::Value::Double(d) => Value::Double(d),
        model::Value::String(id) => values.string(id).unwrap().into(),
        model::Value::List(range) => list(values.list(range).unwrap().iter().map(|&value| read(values, value))),
        model::Value::Record(id) => {
            let (keys, items) = values.record(id).unwrap();
            let pairs = keys.iter().zip(items);
            Value::Record(Record::from_pairs(pairs.map(|(&key, &value)| (values.string(key).unwrap().into(), read(values, value)))))
        }
        other => panic!("{other:?}"),
    }
}

fn list(items: impl IntoIterator<Item = Value>) -> Value {
    Value::list(items.into_iter().collect())
}

fn ints(items: &[i64]) -> Value {
    list(items.iter().map(|&n| Value::Int(n)))
}

fn record(pairs: &[(&str, Value)]) -> Value {
    Value::Record(Record::from_pairs(pairs.iter().map(|(key, value)| ((*key).into(), value.clone()))))
}

fn push(value: impl Into<Value>) -> Instr {
    Push(value.into())
}

fn field(name: &str) -> Instr {
    Field(name.into())
}

struct Program(Option<Vec<u8>>);

impl Program {
    fn new(exprs: &[Expr]) -> Self {
        Self(Expr::encoded_program(exprs).ok())
    }

    fn inputs(&self, index: usize, slots: &[Input<'_>], locals: &[Input<'_>], host: &Host) -> Option<(Value, usize)> {
        let environment = Environment::default().with_table().with_pure_host(host);
        Expressions::decode(self.0.as_deref()?, &[])
            .ok()?
            .evaluate(ExprId(index as u32), slots, locals, environment, false, |values, value, work| (read(values, value), work))
            .ok()
    }

    fn run(&self, index: usize, slots: &[Value], locals: &[Value]) -> Option<(Value, usize)> {
        let [slots, locals] = [slots, locals].map(|values| values.iter().map(input).collect::<Vec<_>>());
        self.inputs(index, &slots, &locals, &Host::default())
    }
}

fn eval(code: &[Instr], slots: &[Value], locals: &[Value], program: &[Vec<Instr>]) -> Option<(Value, usize)> {
    let exprs: Vec<_> = program.iter().cloned().chain([code.to_vec()]).map(Expr::new).collect();
    Program::new(&exprs).run(program.len(), slots, locals)
}

fn value(code: &[Instr], slots: &[Value], locals: &[Value], program: &[Vec<Instr>]) -> Value {
    eval(code, slots, locals, program).unwrap_or_default().0
}

fn run(code: &[Instr], program: &[Vec<Instr>]) -> Value {
    value(code, &[5.into()], &[1.into()], program)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Double(a), Value::Double(b)) => a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
        (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b)),
        (Value::Record(a), Value::Record(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|((x, a), (y, b))| x == y && same(a, b))
        }
        _ => a == b,
    }
}

fn long(text: &str) -> Value {
    text.repeat(64).as_str().into()
}

#[test]
fn an_unbalanced_stack_gives_null() {
    assert_eq!(run(&[Binary(Add)], &[]), Value::Null);
    assert_eq!(run(&[Index, Index, Index], &[]), Value::Null);
    assert_eq!(run(&[Call(Builtin::Count, 200)], &[]), Value::Int(0));
    assert_eq!(run(&[MakeList(60_000)], &[]), Value::Null);
    assert_eq!(run(&[Concat(60_000)], &[]), Value::Null);
    assert!(matches!(run(&[MakeRecord(["a", "b", "c"].map(Into::into).into())], &[]), Value::Record(_)));
    assert_eq!(run(&[Instr::Host(0, 250)], &[]), Value::Null);
    assert_eq!(run(&[field("x"), JumpIfFalse(0)], &[]), Value::Null);
}

#[test]
fn a_record_literal_keeps_the_last_value_of_a_repeated_key() {
    for count in [0, 1, 2, 8, 9, 40] {
        let ordered: Vec<String> = (0..count).map(|n| format!("key{}", 100 + n)).collect();
        let reversed: Vec<String> = ordered.iter().rev().cloned().collect();
        let repeated = [&["z".to_string(), "a".into(), "z".into()], &reversed[..], &ordered[..], &["a".into()]].concat();
        for keys in [ordered, reversed, repeated] {
            let values = keys.iter().zip(0..).map(|(key, n)| (key.as_str(), Value::Int(n)));
            let mut expected = std::collections::BTreeMap::new();
            expected.extend(values);
            let pairs: Vec<_> = expected.into_iter().collect();
            let mut code: Vec<Instr> = (0..=keys.len() as i64).map(|n| push(n - 1)).collect();
            code.extend([MakeRecord(keys.iter().map(|key| key.as_str().into()).collect()), MakeList(2)]);
            assert_eq!(run(&code, &[]), list([Value::Int(-1), record(&pairs)]), "{keys:?}");
        }
    }
}

#[test]
fn operands_out_of_range_give_null() {
    for code in [
        vec![Local(-1)],
        vec![Local(i32::MIN)],
        vec![Local(i32::MAX)],
        vec![Slot(-1)],
        vec![Slot(i32::MAX)],
        vec![Local(-1), field("x")],
        vec![Local(-7), push(3), Index],
        vec![push(1), Jump(-5)],
        vec![push(1), Jump(i32::MAX)],
        vec![Apply(-1, 3)],
        vec![Apply(i32::MAX, 0)],
        vec![Push(ints(&[1])), Each(Map, -1, 0)],
    ] {
        assert_eq!(run(&code, &[]), Value::Null, "{code:?}");
    }
    let host = Host::default();
    let call = |function| Program::new(&[Expr::new(vec![Instr::Host(function, 0)])]).inputs(0, &[], &[], &host);
    assert_eq!(call(-1), None);
    assert_eq!(host.0.load(Relaxed), 0);
    assert_eq!(call(0).unwrap().0, Value::Null);
    assert_eq!(host.0.load(Relaxed), 1);
}

#[test]
fn missing_slots_are_null_and_cost_the_same() {
    let body = [vec![Slot(2), Local(0), MakeList(2)]];
    let code = [Slot(0), Apply(0, 1)];
    let expected = list([Value::Null, 5.into()]);
    let missing = eval(&code, &[5.into()], &[], &body).unwrap();
    assert_eq!(missing.0, expected);
    assert!(missing.1 > 0);
    assert_eq!(eval(&code, &[5.into(), Value::Null, Value::Null], &[], &body), Some(missing));
    assert_eq!(eval(&[Slot(4096)], &[], &[], &[]), None);
}

#[test]
fn stores_stay_inside_their_frame() {
    assert_eq!(run(&[Frame(1), push(9), Store(200), Local(0)], &[]), Value::Null);
    assert_eq!(run(&[Frame(2), push(9), Store(1), Local(1)], &[]), Value::Int(9));
    let callee = vec![Frame(1), push(3), Store(255), push(4), Store(0), Local(0), Local(100), Binary(Add)];
    run(&[Apply(0, 0)], &[callee]);
    assert_eq!(run(&[Apply(0, 0)], &[vec![Apply(0, 255)]]), Value::Null);
}

#[test]
fn fields_read_inside_a_collection_respect_scope_and_the_work_limit() {
    let rows = [
        record(&[("count", 7.into())]),
        record(&[("other", 9.into())]),
        ints(&[1, 2]),
        "x".repeat(65).as_str().into(),
        Value::Null,
        record(&[("a", 4.into()), ("count", 3.into())]),
    ];
    let check = |op: EachOp, local, expected: Value, work| {
        let mut code = vec![Slot(0)];
        if op == Reduce {
            code.push(Push(record(&[("count", 22.into())])));
        }
        code.push(Each(op, 0, 1));
        let locals = [record(&[("count", 11.into())])];
        let result = eval(&code, &[list(rows.clone())], &locals, &[vec![Local(local), field("count")]]);
        assert_eq!(result, Some((expected, work)), "{op:?} {local}");
    };
    check(Map, 1, list([7.into(), Value::Null, 2.into(), 65.into(), Value::Null, 3.into()]), 16);
    check(Filter, 1, list([0, 2, 3, 5].map(|i| rows[i].clone())), 16);
    check(Find, 1, rows[0].clone(), 4);
    check(Map, 0, ints(&[11; 6]), 14);
    check(Reduce, 2, 3.into(), 17);
    check(Reduce, 1, Value::Null, 15);

    let limit = (STEPS - 2) / 2;
    for count in [limit, limit + 1] {
        let rows = list(vec![record(&[("id", 5.into())]); count]);
        let (result, work) = eval(&[Slot(0), Each(Map, 0, 0)], &[rows], &[], &[vec![Local(0), field("id")]]).unwrap();
        assert_eq!(work, 2 + 2 * count);
        assert_eq!(result, if count == limit { ints(&vec![5; limit]) } else { Value::Null });
    }
}

#[test]
fn mapped_fields_charge_the_values_they_return_and_sorting_is_stable() {
    let (text, numbers) = (long("é"), ints(&[1, 2, 3]));
    let captured = record(&[("a", 1.into()), ("b", 2.into())]);
    let rows = [
        record(&[("id", 2.into()), ("value", text.clone())]),
        record(&[("id", 1.into())]),
        record(&[("value", numbers.clone()), ("id", 2.into())]),
        record(&[("id", 1.into()), ("value", captured.clone())]),
    ];
    let check = |op, items: &[Value], name, expected: Value, work| {
        let result = eval(&[Slot(0), Each(op, 0, 1)], &[list(items.to_vec())], &[captured.clone()], &[vec![Local(1), field(name)]]);
        assert_eq!(result, Some((expected, work)));
    };
    check(Map, &[], "value", list([]), 2);
    check(Map, &rows, "value", list([text, Value::Null, numbers, captured.clone()]), 19);
    check(SortBy, &rows, "id", list([1, 3, 0, 2].map(|i| rows[i].clone())), 10);
    let large = record(&[("value", ints(&vec![0; 50_000]))]);
    check(Map, &[large.clone(), large, rows[0].clone()], "value", Value::Null, 100_006);
}

#[test]
fn compared_fields_keep_captures_and_the_cost_of_each_item() {
    let text = long("x");
    let rows = list([0.into(), 7.into(), 2.into(), text.clone()].map(|id| record(&[("id", id)])));
    let check = |right, expected: [bool; 4], work| {
        let body = [vec![Local(1), field("id"), right, Binary(Eq)]];
        let result = eval(&[Slot(0), Each(Map, 0, 1)], &[rows.clone(), text.clone()], &[7.into()], &body);
        assert_eq!(result, Some((list(expected.map(Value::Bool)), work)));
    };
    check(push(2), [false, false, true, false], 12);
    check(Slot(1), [false, false, false, true], 20);
    check(Local(0), [false, true, false, false], 12);
    check(Local(2), [true, false, true, false], 12);
    check(Local(1), [false; 4], 12);

    let inner = vec![Local(2), field("id"), Local(0), Binary(Eq)];
    let outer = vec![Slot(0), Each(FindIndex, 0, 2)];
    let code = [Push(ints(&[7, 2, 4])), Each(Map, 1, 0)];
    assert_eq!(value(&code, &[rows], &[], &[inner, outer]), ints(&[1, 2, -1]));
}

#[test]
fn a_collection_keeps_item_index_and_accumulator_apart() {
    let text = long("x");
    let items = list([0.into(), 7.into(), 2.into(), text.clone()]);
    let check = |op, right, expected: Value, work| {
        let body = [vec![Local(1), right, Binary(Eq)]];
        let result = eval(&[Slot(0), Each(op, 0, 1)], &[items.clone(), text.clone()], &[7.into()], &body);
        assert_eq!(result, Some((expected, work)), "{op:?}");
    };
    check(Filter, Local(0), ints(&[7]), 12);
    check(Filter, Slot(1), list([text.clone()]), 20);
    check(FindIndex, push(2), 2.into(), 8);
    check(Filter, Local(2), ints(&[0, 2]), 12);
    check(Count, Local(1), 4.into(), 14);

    let code = [Push(ints(&[3, 5, 7])), push(11), Each(Reduce, 0, 1)];
    for (local, expected) in [(0, 5), (1, -6)] {
        assert_eq!(value(&code, &[], &[2.into()], &[vec![Local(2), Local(local), Binary(Sub)]]), Value::Int(expected));
    }
}

#[test]
fn the_stack_and_recursion_stay_bounded() {
    assert_eq!(run(&vec![push(1); STACK_LIMIT + 10], &[]), Value::Null);
    run(&[Apply(0, 0)], &[vec![Apply(0, 0), Apply(0, 0)]]);
    assert_eq!(run(&[Jump(0)], &[]), Value::Null);
}

#[test]
fn random_bytecode_never_leaves_the_stack() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) % limit
    };
    let mut code = |least: u64, most: u64| -> Vec<Instr> {
        (0..least + below(most - least + 1))
            .map(|_| {
                let n = below(13) as i32 - 4;
                match below(19) {
                    18 => ShortCircuit([And, Or, Coalesce, Add][below(4) as usize], n),
                    0 => push(i64::from(n)),
                    1 => Slot(n),
                    2 => Local(n),
                    3 => field(["a", "b"][below(2) as usize]),
                    4 => Index,
                    5 => Unary(UnaryOp::Neg),
                    6 => Binary(Add),
                    7 => Jump(n),
                    8 => JumpIfFalse(n),
                    9 => Call(Builtin::Count, below(256) as u8),
                    10 => Concat(below(301) as u16),
                    11 => MakeList(below(301) as u16),
                    12 => MakeRecord(["a", "b"].map(Into::into).into()),
                    13 => Instr::Host(n, below(256) as u8),
                    14 => Apply(n, below(256) as u8),
                    15 => Each(Map, n, below(256) as u8),
                    16 => Frame(below(256) as u8),
                    _ => Store(below(256) as u8),
                }
            })
            .collect()
    };
    let locals = [1.into(), record(&[("a", 2.into())]), ints(&[3])];
    let mut ran = 0;
    for _ in 0..4000 {
        let program = [code(0, 12), code(0, 12), code(0, 12)];
        let code = code(1, 16);
        ran += usize::from(eval(&code, &[5.into()], &locals, &program).is_some());
        eval(&code, &[], &[], &program);
    }
    assert!(ran > 0);
}

#[test]
fn integer_powers_are_exact() {
    let double = Value::Double(9_223_372_036_854_775_808.);
    for (base, exponent, expected) in [
        (10, 18, 1_000_000_000_000_000_000.into()),
        (3, 39, 4_052_555_153_018_976_267.into()),
        (-3, 39, (-4_052_555_153_018_976_267).into()),
        (2, 62, (1 << 62).into()),
        (-2, 63, i64::MIN.into()),
        (2, 63, double),
        (i64::MIN, 1, i64::MIN.into()),
        (0, 0, 1.into()),
        (1, i64::MAX, 1.into()),
        (-1, i64::MAX, (-1).into()),
        (0, i64::MAX, 0.into()),
        (2, -1, 0.5.into()),
        (0, -1, Value::Null),
    ] {
        let code = [Slot(0), Slot(1), Call(Builtin::Pow, 2)];
        assert_eq!(value(&code, &[base.into(), exponent.into()], &[], &[]), expected, "{base} {exponent}");
    }
}

#[test]
fn negating_the_smallest_integer_gives_a_double() {
    let double = Value::Double(9_223_372_036_854_775_808.);
    let negate = Unary(UnaryOp::Neg);
    for code in [vec![Slot(0), negate.clone()], vec![Slot(0), negate.clone(), Call(Builtin::Floor, 1)]] {
        for (input, expected) in [
            (i64::MIN, double.clone()),
            (i64::MIN + 1, i64::MAX.into()),
            (i64::MAX, (-i64::MAX).into()),
            (-1, 1.into()),
            (0, 0.into()),
        ] {
            assert_eq!(value(&code, &[input.into()], &[], &[]), expected, "{input}");
        }
    }
    assert_eq!(value(&[push(i64::MIN), negate], &[], &[], &[]), double);
}

#[test]
fn rounding_keeps_integers_exact() {
    let large = (1 << 53) + 1;
    for (function, half) in [(Builtin::Round, -2), (Builtin::Floor, -2), (Builtin::Ceil, -1)] {
        let code = [Slot(0), Call(function, 1)];
        for n in [i64::MIN, -large, large, i64::MAX] {
            assert_eq!(value(&code, &[n.into()], &[], &[]), Value::Int(n), "{function:?} {n}");
        }
        assert_eq!(value(&code, &[(-1.5).into()], &[], &[]), Value::Int(half), "{function:?}");
    }
}

#[test]
fn sorting_keeps_stable_integer_ranks_and_mixed_keys() {
    let large = 1_i64 << 53;
    let ranks = [i64::MIN, large + 1, -1, 0, i64::MAX, large, 1, large + 1];
    for count in [0, 1, 63, 64, 65, 513_usize] {
        for change in [Some(0), Some(count / 2), count.checked_sub(1), Some(count)] {
            let rank = |i: usize| if Some(i) == change { large } else { ranks[i % ranks.len()] };
            let rows: Vec<_> = (0..count)
                .map(|i| {
                    let key = if Some(i) == change { Value::Double(large as f64) } else { rank(i).into() };
                    record(&[("rank", key), ("id", (i as i64).into())])
                })
                .collect();
            let mut order: Vec<_> = (0..count).collect();
            order.sort_by_key(|&i| rank(i));
            let result = eval(&[Slot(0), Each(SortBy, 0, 0)], &[list(rows.clone())], &[], &[vec![Local(0), field("rank")]]);
            assert_eq!(result, Some((list(order.into_iter().map(|i| rows[i].clone())), 2 + 2 * count)), "{count} {change:?}");
        }
    }
}

#[test]
fn sorting_by_a_field_respects_locals_text_costs_and_the_work_limit() {
    let sort = [Slot(0), Each(SortBy, 0, 1)];
    let key = [vec![Local(1), field("count")]];
    let (long, short, counted) = (long("a"), Value::from("ab"), record(&[("count", 2.into())]));
    let rows = [long.clone(), short.clone(), counted.clone(), "x".into()];
    let sorted = list(["x".into(), short.clone(), counted, long.clone()]);
    assert_eq!(eval(&sort, &[list(rows.clone())], &[3.into()], &key), Some((sorted, 12)));
    let captured = [vec![Local(0), field("count")]];
    assert_eq!(value(&sort, &[list(rows.clone())], &[short], &captured), list(rows));
    let many = list(vec![long; STEPS / 4]);
    assert_eq!(eval(&sort, &[many], &[], &key), Some((Value::Null, STEPS + 2)));
}

#[test]
fn sorting_by_computed_and_text_keys_keeps_the_rows() {
    let rows = [(1, 1, "é"), (2, 4, "a"), (3, 4, "e\u{301}")]
        .map(|(id, rank, name)| record(&[("id", id.into()), ("rank", rank.into()), ("name", name.into())]));
    for (key, order) in [
        (vec![Local(0), field("rank"), Unary(UnaryOp::Neg)], [1, 2, 0]),
        (vec![Local(1), Unary(UnaryOp::Neg)], [2, 1, 0]),
        (vec![Local(0), field("name")], [1, 0, 2]),
    ] {
        let result = value(&[Slot(0), Each(SortBy, 0, 0)], &[list(rows.clone())], &[], &[key]);
        assert_eq!(result, list(order.map(|i: usize| rows[i].clone())));
    }
}

fn sides() -> Vec<Value> {
    vec![
        Value::Null,
        false.into(),
        true.into(),
        0.into(),
        1.into(),
        (-4).into(),
        0.0.into(),
        (-0.0).into(),
        2.5.into(),
        f64::NAN.into(),
        "".into(),
        "s".into(),
        list([]),
        ints(&[1]),
        record(&[]),
        record(&[("a", 1.into())]),
    ]
}

fn eager(code: &[Instr]) -> Vec<Instr> {
    let mut code = code.to_vec();
    while let Some(at) = code.iter().rposition(|i| matches!(i, ShortCircuit(..))) {
        let ShortCircuit(op, target) = code[at] else { unreachable!() };
        let end = target as usize;
        let mut out = Vec::new();
        for (i, instruction) in code.iter().enumerate().filter(|&(i, _)| i != at) {
            let inside = i > at && i < end;
            let moved = |to: i32| {
                let place = to as usize;
                to - i32::from(place > at && (place < end || place == end && inside))
            };
            out.push(match instruction {
                Jump(to) => Jump(moved(*to)),
                JumpIfFalse(to) => JumpIfFalse(moved(*to)),
                ShortCircuit(op, to) => ShortCircuit(*op, moved(*to)),
                other => other.clone(),
            });
            if i == end - 1 {
                out.push(Binary(op));
            }
        }
        code = out;
    }
    code
}

fn short_circuits<'a>(exprs: impl IntoIterator<Item = &'a Expr>) -> usize {
    exprs.into_iter().flat_map(|expr| &expr.code).filter(|i| matches!(i, ShortCircuit(..))).count()
}

fn compiled(source: &str) -> loom_compiler::Document {
    compiled_with(source, &Libraries::standard())
}

fn compiled_with(source: &str, libraries: &Libraries) -> loom_compiler::Document {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document
}

#[test]
fn only_a_computed_right_side_short_circuits() {
    let document = compiled(
        r#"state a = false
state b = ["x": 1]
state c = nil
Text(a && b)
Text(a || b.x)
Text(c ?? 1)
Text(a && count(b) > 0)
Text(a || upper(c) == "X")
Text(c ?? b.x + 1)
Text(c ?? [])"#,
    );
    for code in [
        vec![Slot(0), Slot(1), Binary(And)],
        vec![Slot(0), Slot(1), field("x"), Binary(Or)],
        vec![Slot(2), push(1), Binary(Coalesce)],
        vec![Slot(0), ShortCircuit(And, 6), Slot(1), Call(Builtin::Count, 1), push(0), Binary(Gt)],
        vec![Slot(0), ShortCircuit(Or, 6), Slot(2), Call(Builtin::Upper, 1), push("X"), Binary(Eq)],
        vec![Slot(2), ShortCircuit(Coalesce, 6), Slot(1), field("x"), push(1), Binary(Add)],
        vec![Slot(2), MakeList(0), Binary(Coalesce)],
    ] {
        assert!(document.exprs.iter().any(|expr| expr.code == code), "{code:?}");
    }
    for expr in &document.exprs {
        for (at, instruction) in expr.code.iter().enumerate() {
            if let ShortCircuit(_, target) = instruction {
                assert!((at + 2..=expr.code.len()).contains(&(*target as usize)));
            }
        }
    }
}

#[test]
fn a_decided_left_side_leaves_the_right_side_alone() {
    for op in OPERATORS {
        let program = Program::new(&[Expr::new(vec![Local(0), ShortCircuit(op, 5), Local(1), push(1), Instr::Host(0, 2)])]);
        for left in sides() {
            let decided = match op {
                And => !left.is_truthy(),
                Or => left.is_truthy(),
                _ => !left.is_null(),
            };
            let host = Host::default();
            let (result, _) = program.inputs(0, &[], &[input(&left), Input::Int(7)], &host).unwrap();
            assert!(same(&result, if decided { &left } else { &Value::Int(7) }), "{op:?} {left:?}");
            assert_eq!(host.0.load(Relaxed), usize::from(!decided), "{op:?} {left:?}");
        }
    }
}

#[test]
fn results_and_types_match_the_eager_operators() {
    let mut compared = 0;
    for op in OPERATORS {
        let expected = Program::new(&[Expr::new(vec![Local(0), Local(1), Binary(op)])]);
        for right in [
            vec![Local(1)],
            vec![Local(1), MakeList(1), push(0), Index],
            vec![
                Local(1),
                Unary(UnaryOp::Not),
                Unary(UnaryOp::Not),
                JumpIfFalse(8),
                Local(1),
                Jump(9),
                Local(1),
            ],
        ] {
            let mut code = vec![Local(0), ShortCircuit(op, 2 + right.len() as i32)];
            code.extend(right);
            let lazy = Program::new(&[Expr::new(code)]);
            for left in sides() {
                for right in sides() {
                    let locals = [left.clone(), right];
                    let [lazy, expected] = [&lazy, &expected].map(|program| program.run(0, &[], &locals).unwrap().0);
                    assert!(same(&lazy, &expected), "{op:?} {locals:?}: {lazy:?} {expected:?}");
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 3 * 3 * 16 * 16);
}

const EXPRESSIONS: [&str; 18] = [
    r#"a && b"#,
    r#"a && count(list) > 1"#,
    r#"a || upper(s) == "S""#,
    r#"t ?? upper(s)"#,
    r#"t ?? (a ? n : s)"#,
    r#"a && b && n > 1 && count(list) > 0"#,
    r#"a || b || n > 1 || count(list) > 0"#,
    r#"a && (b || n * 2 > 3) && t ?? s"#,
    r#"(a || b) && (n > 0 || count(list) > 2) ? "y" : "n""#,
    r#"(a ? b && n > 0 : t ?? count(list)) || s"#,
    r#"!(a && n % 2 == 0) || rec.inner.value > 1 && b"#,
    r#"rec.missing ?? rec.inner.value + n"#,
    r#"list.count > 0 && list.first > 0 && list.last ?? 0 > 1"#,
    r#""\(a && n > 1) \(b || s.count > 2) \(t ?? count(list) + 1)""#,
    r#"map(list, x => x > 1 && x % 2 == 0 || x == n)"#,
    r#"any(list, x => a && x > n) || all(list, x => x ?? 0 > -1)"#,
    r#"pick(n) && pick(n + 1) || pick(n - 1) ?? n"#,
    r#"count(filter(list, x => b || x > n)) > 0 && t ?? "none""#,
];

fn states() -> impl Iterator<Item = Vec<(&'static str, Value)>> {
    let picks = [
        Value::Null,
        false.into(),
        true.into(),
        0.into(),
        2.into(),
        2.5.into(),
        "".into(),
        "s".into(),
        list([]),
        ints(&[3, -1]),
    ];
    (0..40).map(move |k: usize| {
        let (n, pick) = (k as i64, |i: usize| picks[i % picks.len()].clone());
        vec![
            ("a", pick(k)),
            ("b", pick(k / 2 + 3)),
            ("n", if k % 5 == 4 { 1.5.into() } else { (n % 7 - 2).into() }),
            ("s", "s".repeat(k % 4).as_str().into()),
            ("t", if k.is_multiple_of(3) { Value::Null } else { pick(k + 5) }),
            ("list", list((0..n % 4).map(|i| (i * (n % 3) - 1).into()))),
            ("rec", if k % 6 == 5 { Value::Null } else { record(&[("inner", record(&[("value", (n % 3).into())]))]) }),
        ]
    })
}

#[test]
fn compiled_expressions_match_the_eager_program() {
    let texts: Vec<_> = EXPRESSIONS.iter().enumerate().map(|(i, text)| format!("Text({text}).id(\"e{i}\")")).collect();
    let document = compiled(&format!(
        "state a = false\nstate b = true\nstate n = 1\nstate s = \"\"\nstate t = nil\nstate list = []\n\
         state rec = [\"inner\": [\"value\": 1]]\nfunc pick(x) = x % 3 == 0 ? nil : x % 3 == 1 && x > 0\nVStack {{\n{}\n}}",
        texts.join("\n")
    ));
    let exprs: Vec<_> = document.exprs.iter().map(|expr| Expr::new(eager(&expr.code))).collect();
    assert!(short_circuits(&document.exprs) > 20);
    assert_eq!(short_circuits(&exprs), 0);
    let [lazy, eager] = [&document.exprs, &exprs].map(|exprs| Program::new(exprs));
    for state in states() {
        let slots: Vec<_> = document
            .state
            .iter()
            .map(|slot| state.iter().find(|(name, _)| *name == &*slot.name).map_or(slot.initial.clone(), |(_, value)| value.clone()))
            .collect();
        for index in 0..exprs.len() {
            for locals in [vec![], vec![2.into(), 1.into()], vec![Value::Null, "x".into()]] {
                let [lazy, eager] = [&lazy, &eager].map(|program| program.run(index, &slots, &locals).unwrap());
                assert!(same(&lazy.0, &eager.0), "{index} {state:?}: {lazy:?} {eager:?}");
                assert!(lazy.1 <= eager.1, "{index} {state:?}");
            }
        }
    }
}

#[test]
fn the_kernel_suite_matches_its_eager_program() {
    let document = compiled(include_str!("fixtures/kernel.loom"));
    let bytes = document.encoded().unwrap();
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    session.step(&[Event::Clock(0.)]).unwrap();
    let slots: Vec<_> = session.state().iter().map(|&value| read(session.values(), value)).collect();
    let exprs: Vec<_> = document.exprs.iter().map(|expr| Expr::new(eager(&expr.code))).collect();
    assert!(short_circuits(&document.exprs) > 0);
    let [lazy, eager] = [&document.exprs, &exprs].map(|exprs| Program::new(exprs));
    for index in 0..exprs.len() {
        for locals in [
            [2.into(), 3.into()],
            [0.5.into(), (-1.25).into()],
            [i64::MAX.into(), 2.into()],
            [Value::Null, true.into()],
            ["4".into(), 0.into()],
            [f64::NAN.into(), 1.into()],
            [ints(&[1]), record(&[("k", 1.into())])],
            [(-3).into(), 7.5.into()],
            [(1. / 60.).into(), 400.into()],
        ] {
            let [lazy, eager] = [&lazy, &eager].map(|program| program.run(index, &slots, &locals).unwrap().0);
            assert!(same(&lazy, &eager), "{index} {locals:?}: {lazy:?} {eager:?}");
        }
    }
}

fn texts(session: &Session<'_>) -> Vec<String> {
    let shown = session.instances().iter().filter(|instance| instance.kind == Kind::Text as u8);
    shown
        .map(|instance| {
            let properties = instance.properties.slice(session.properties()).unwrap();
            let text = properties.iter().rev().find(|p| p.key == PropKey::Text as u16 && p.action.is_none());
            text.map(|p| session.values().text(p.value).unwrap()).unwrap_or_default()
        })
        .collect()
}

fn opened<'a>(bytes: &'a [u8], state: &[(SlotId, Value)]) -> Session<'a> {
    let initial: Vec<_> = state.iter().map(|(slot, value)| (*slot, input(value))).collect();
    let mut session = Session::open_with_state(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App, &initial).unwrap();
    session.step(&[Event::Clock(0.)]).unwrap();
    session
}

fn slot(document: &loom_compiler::Document, name: &str) -> SlotId {
    SlotId(document.state.iter().position(|slot| &*slot.name == name).unwrap() as u32)
}

#[test]
fn a_page_follows_the_left_side_when_it_flips() {
    let document = compiled(
        r#"state gate = false
state value = 1
state fallback = nil
state names = ["x", "y"]
func label(x) = "v\(x)"
VStack(spacing: 1) {
    for i in range(120) {
        Text(gate && label(value + i) != "" ? label(value + i) : "off")
        Text(gate || label(value) == "v")
        Text(fallback ?? label(value * 2))
        Text(gate && (value > 2 || count(names) > value) && names[i % 2] ?? "-")
        Text(gate && value * 2 + i > 5 ? "big" : "small")
        Text(fallback ?? (value > 2 ? "hi" : "lo"))
    }
}"#,
    );
    let bytes = document.encoded().unwrap();
    let mut page = opened(&bytes, &[]);
    let mut state: Vec<(SlotId, Value)> = Vec::new();
    for round in 0..3 {
        for (name, value) in [
            ("value", 2.into()),
            ("gate", true.into()),
            ("value", 3.into()),
            ("value", 4.into()),
            ("gate", false.into()),
            ("value", 5.into()),
            ("fallback", "f".into()),
            ("value", 6.into()),
            ("gate", true.into()),
            ("fallback", Value::Null),
            ("names", list(["p".into()])),
            ("value", 1.into()),
            ("gate", Value::Null),
            ("value", 0.into()),
            ("gate", 2.into()),
        ] {
            let slot = slot(&document, name);
            page.step(&[Event::Set(slot, input(&value))]).unwrap();
            state.retain(|(known, _)| *known != slot);
            state.push((slot, value));
            let shown = texts(&page);
            assert_eq!(shown.len(), 720);
            assert_eq!(shown, texts(&opened(&bytes, &state)), "{round} {name}");
        }
    }
}

#[test]
fn a_page_from_before_short_circuits_shows_the_same() {
    let old = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let document = compiled(include_str!("../../../Tests/Fixtures/format/format.v9.loom"));
    let instructions = decode(old, DecodeProfile::Bundled).unwrap().program.instructions;
    assert!(!instructions.is_empty());
    assert!(!instructions.iter().any(|i| matches!(i, Instruction::ShortCircuit(..))));
    assert!(short_circuits(&document.exprs) >= 3);
    let new = document.encoded().unwrap();
    for total in [0.into(), 1.into(), 2.into(), 3.into(), 4.into(), 2.5.into(), Value::Null, "x".into()] {
        for title in [Value::Null, "".into(), "T".into(), false.into()] {
            for names in [list([]), list(["a".into()]), list(["b".into(), "a".into()])] {
                let state = [("total", &total), ("title", &title), ("names", &names)].map(|(name, value)| (slot(&document, name), value.clone()));
                let shown = texts(&opened(&new, &state));
                assert!(!shown.is_empty());
                assert_eq!(texts(&opened(old, &state)), shown, "{state:?}");
            }
        }
    }
}

#[test]
fn a_compiled_right_side_is_not_evaluated_by_a_page() {
    let mut libraries = Libraries::standard();
    libraries.declare(
        Library::from_json(
            r#"{"name":"probe","summary":"Counts calls","functions":[{"name":"cost","parameters":["x"],"kind":"pure","access":"public","summary":"Cost"}]}"#,
        )
        .unwrap(),
    );
    let document = compiled_with(
        r#"import probe
state gate = false
state open = true
state known = 1
state tick = 0
func costly(x) = probe.cost(x) > 0
VStack {
    for i in range(300) {
        Text("\(gate && probe.cost(i + tick) > 0) \(open || probe.cost(i) > 0) \(known ?? probe.cost(i))")
        Text("\(gate && costly(i + tick)) \(open || costly(i)) \(known ?? costly(i))")
    }
}"#,
        &libraries,
    );
    let bytes = document.encoded().unwrap();
    let binding = Binding {
        name: "probe.cost",
        kind: loom_runtime::host::Kind::Pure,
        access: Trust::Untrusted,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[],
    };
    let host = Host::default();
    let mut page = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).unwrap(),
        Trust::App,
        &[],
        &[binding],
        Environment::default().with_pure_host(&host),
    )
    .unwrap();
    page.step(&[Event::Clock(0.)]).unwrap();
    for tick in 1..=24 {
        page.step(&[Event::Set(slot(&document, "tick"), Input::Int(tick))]).unwrap();
    }
    assert_eq!(texts(&page).len(), 600);
    assert_eq!(host.0.load(Relaxed), 0);
    page.step(&[Event::Set(slot(&document, "gate"), Input::Bool(true))]).unwrap();
    assert_eq!(host.0.load(Relaxed), 600);
}
