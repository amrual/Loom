use crate::page::*;
use loom_compiler::{Instr, NodeKind, PropKey, PropValue, Value};
use loom_runtime::{
    environment::Environment,
    host::{Kind, PureHost},
    model::{self, Trust},
    session::{Input, OpenError, Session},
    values::{Error, Result, Values},
};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

fn row(id: i64, fields: &[(&str, Value)]) -> Value {
    let id = [("id".into(), id.into())];
    Value::Record(loom_compiler::Record::from_pairs(id.into_iter().chain(fields.iter().map(|(key, value)| ((*key).into(), value.clone())))))
}

#[test]
fn fixed_keeps_the_digits_of_integers_beyond_double_precision() {
    let mut page = Page::new("state n = 0\nstate digits = 0\nText(fixed(n, digits))");
    for integer in [i64::MIN, -9_007_199_254_740_993, 9_007_199_254_740_993, i64::MAX] {
        for (digits, suffix) in [(-1, ""), (0, ""), (2, ".00"), (11, ".0000000000")] {
            page.set("n", integer);
            page.set("digits", digits);
            assert_eq!(page.texts(), [format!("{integer}{suffix}")], "{digits}");
        }
    }
    page.set("n", 1.75);
    page.set("digits", 1);
    assert_eq!(page.texts(), ["1.8"]);
}

#[test]
fn a_component_sees_the_locals_of_its_caller_but_not_its_parameters() {
    let mut page = Page::new(
        r#"state title = "state"
component Caption() { Text(title) }
component SectionLabel(title) {
    VStack {
        Text(title)
        Caption()
        VStack {
            let title = title + "/local"
            Text(title)
            Caption()
        }
    }
}
VStack { SectionLabel(title: title + "/parameter") }"#,
    );
    assert_eq!(page.texts(), ["state/parameter", "state", "state/parameter/local", "state/parameter/local"]);
    page.set("title", "changed");
    assert_eq!(page.texts(), ["changed/parameter", "changed", "changed/parameter/local", "changed/parameter/local"]);
}

#[test]
fn inlined_records_and_lists_respect_shadowing_and_the_locals_of_the_caller() {
    let mut page = Page::new(
        r#"state value = 3
func pair(record) = record.left + record.right
func headValue(items) = items[0]
component Sample(record, items) {
    VStack {
        Text(str(pair(record)))
        Text(str(headValue(items)))
        VStack {
            let record = ["left": value, "right": 10]
            let items = [value + 1]
            Text(str(pair(record)))
            Text(str(headValue(items)))
            Text(str(pair(outer)))
        }
    }
}
VStack {
    let outer = ["left": value, "right": 100]
    Sample(record: ["left": 1, "right": value], items: [value * 2])
}"#,
    );
    assert_eq!(page.texts(), ["4", "6", "13", "4", "103"]);
    page.set("value", 5);
    assert_eq!(page.texts(), ["6", "10", "15", "6", "105"]);
}

#[test]
fn an_interpolation_declares_only_the_environment_it_reads() {
    let mut page = Page::new(r#"Text("\(env.rtl ? 1 : 0)/\(env.reduceMotion ? 1 : 0)/\(env.rtl ? 1 : 0)")"#);
    assert_eq!(["env.rtl", "env.reduceMotion", "env.reduceTransparency"].map(|name| page.has_slot(name)), [true, true, false]);
    assert_eq!(page.texts(), ["0/0/0"]);
    page.set("env.rtl", true);
    assert_eq!(page.texts(), ["1/0/1"]);
}

#[test]
fn shared_and_recursive_calls_keep_their_values_with_and_without_a_source_map() {
    let source = "state input = 3
func seed(x) = x * 2
func coarse(x) = seed(x) + seed(x)
func fine(x) = coarse(x) + coarse(x)
func tree(n) = n <= 0 ? 1 : tree(n - 1) + tree(n - 1)
VStack { Text(str(fine(input))); Text(str(coarse(input))); Text(str(tree(input))) }";
    for document in [compile(source), mapped(source)] {
        let mut page = Page::of(&document);
        assert_eq!(page.texts(), ["24", "12", "8"]);
        page.set("input", 4);
        assert_eq!(page.texts(), ["32", "16", "16"]);
    }
}

#[test]
fn a_let_of_a_view_is_evaluated_once_and_shared() {
    let document = compile(
        r#"state m = 2
state pick = 0
VStack {
    let lead = m * 100 + 7
    let twice = lead * 2
    for c in range(3) key c {
        let k = lead + c
        Text("\(k)/\(twice)").background(k == pick ? .accent : .clear)
    }
}"#,
    );
    let mut page = Page::of(&document);
    assert_eq!(page.texts(), ["207/414", "208/414", "209/414"]);
    assert_eq!(page.kinds(NodeKind::Bind).len(), 4);
    assert_eq!(document.exprs.iter().filter(|expr| expr.code.contains(&Instr::Push(100.into()))).count(), 1);
    let before = page.session.evaluations();
    page.set("pick", 208);
    assert!(page.session.evaluations() - before <= 3);
    page.set("m", 3);
    assert_eq!(page.texts(), ["307/614", "308/614", "309/614"]);
}

#[test]
fn the_lets_of_a_pure_function_live_in_its_frame() {
    let document = compile(
        r#"state n = 3
func spread(x: int, k: int) -> [int] {
    let a = x * 2
    let b = a + k
    let a2 = b - 1
    return map(range(x), i => i + a + b + a2)
}
func fact(x: int) -> int {
    let below = x - 1
    let rest = x <= 1 ? 1 : fact(below)
    return x * rest
}
VStack { Text("\(spread(n, 10))|\(fact(n + 2))") }"#,
    );
    for frame in [5, 3] {
        assert!(document.exprs.iter().any(|expr| expr.code.first() == Some(&Instr::Frame(frame))));
    }
    let mut page = Page::of(&document);
    assert_eq!(page.texts(), ["[37, 38, 39]|120"]);
    page.set("n", 1);
    assert_eq!(page.texts(), ["[25]|6"]);
}

#[test]
fn a_constant_let_folds_away() {
    let document = compile(
        r#"state x = 1
component Cell(w) {
    let half = w / 2
    let label = "w\(half)"
    Text(label).frame(width: half)
}
VStack { Cell(w: 40).id("cell") }"#,
    );
    assert!(document.nodes.iter().all(|node| node.kind != NodeKind::Bind));
    let page = Page::of(&document);
    assert_eq!(page.texts(), ["w20"]);
    assert_eq!(page.kinds(NodeKind::Text), [page.find("cell").unwrap()]);
}

#[test]
fn a_modifier_of_a_component_lands_below_its_lets() {
    let page = Page::new(
        r#"state n = 3
component Badge(v) {
    let s = v * 2
    Text("\(s)")
}
VStack { Badge(v: n).id("badge") }"#,
    );
    let badge = page.find("badge").unwrap();
    assert_eq!(page.kinds(NodeKind::Text), [badge]);
    assert_eq!(page.texts(), ["6"]);
    let parent = page.session.instances()[badge].parent.unwrap() as usize;
    assert_eq!(page.kinds(NodeKind::Bind), [parent]);
}

#[test]
fn the_lets_of_rows_follow_reordered_items() {
    let mut page = Page::new(
        r#"state items = [["id": 1, "n": 10], ["id": 2, "n": 20]]
VStack {
    for it in items key it.id {
        let doubled = it.n * 2
        Text("\(it.id):\(doubled)")
    }
}"#,
    );
    assert_eq!(page.texts(), ["1:20", "2:40"]);
    page.set("items", list([(2, 21), (1, 10), (3, 5)].map(|(id, n)| row(id, &[("n", n.into())]))));
    assert_eq!(page.texts(), ["2:42", "1:20", "3:10"]);
}

#[test]
fn nested_rows_see_a_change_of_their_outer_item() {
    let mut page = Page::new(
        r#"state items = [["id": 1, "x": "a"]]
VStack {
    for it in items key it.id {
        for b in range(2) key b { Text("\(it.x)\(b)") }
    }
}"#,
    );
    assert_eq!(page.texts(), ["a0", "a1"]);
    page.set("items", list([row(1, &[("x", "z".into())])]));
    assert_eq!(page.texts(), ["z0", "z1"]);
}

#[test]
fn a_let_lives_inside_its_branch() {
    let mut page = Page::new(
        r#"state on = false
state v = 4
VStack {
    if on {
        let sq = v * v
        Text("sq \(sq)")
    } else {
        Text("off")
    }
}"#,
    );
    assert_eq!(page.texts(), ["off"]);
    page.set("on", true);
    assert_eq!(page.texts(), ["sq 16"]);
    page.set("v", 5);
    assert_eq!(page.texts(), ["sq 25"]);
}

#[test]
fn actions_keep_their_own_locals() {
    let mut page = Page::new(
        r#"state total = 0
state log = ""
on add(a, b) {
    let s = a + b
    var t = s * 10
    if s > 2 {
        let bonus = 1
        t += bonus
    }
    t = t + 1
    total = t
}
VStack {
    Text("go").id("go").onTap {
        var n = 2
        n *= 3
        if n > 5 { let w = "big"; log = w + str(n) } else { log = "small" }
        emit("add", n, 1)
    }
}"#,
    );
    page.tap("go");
    assert_eq!(page.value("log"), "big6".into());
    assert_eq!(page.value("total"), 72.into());
}

#[test]
fn a_top_level_let_is_state() {
    let document = compile("let count = 3\nText(\"\\(count)\")");
    assert_eq!(document.state.iter().map(|slot| &*slot.name).collect::<Vec<_>>(), ["count"]);
}

#[test]
fn functions_are_compiled_once_and_called() {
    let document = compile(
        r#"state y = 2026
state m = 1
state names = ["Jan", "Feb", "Mar"]
func leap(y) = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
func days(y, m) = [31, leap(y) ? 29 : 28, 31][m]
func label(m) { return names[m] + "!" }
func fact(n) = n <= 1 ? 1 : n * fact(n - 1)
VStack {
    Text("\(label(m)) \(days(y, m))")
    Text("\(fact(5)) \(days(2024, 1))")
}"#,
    );
    assert!(document.exprs.iter().flat_map(|expr| &expr.code).any(|instruction| matches!(instruction, Instr::Apply(..))));
    let mut page = Page::of(&document);
    assert_eq!(page.texts(), ["Feb! 28", "120 29"]);
    page.set("y", 2028);
    assert_eq!(page.texts(), ["Feb! 29", "120 29"]);
    page.set("names", list(["a", "b", "c"]));
    assert_eq!(page.texts(), ["b! 29", "120 29"]);
}

#[test]
fn constant_calls_and_lambdas_fold_when_compiled() {
    let document = compile("func sq(x) = x * x\nstate area = sq(12)\nText(\"\\(sq(3))\").frame(width: sq(4))");
    assert_eq!(document.state[0].initial, 144.into());
    assert!(!document.nodes.iter().flat_map(|node| &node.props).any(|prop| matches!(prop.value, PropValue::Expr(_))));
    let document = compile("state squares = map(range(5), x => x * x)\nText(str(sum(range(4), x => x * 2)))");
    assert_eq!(document.state[0].initial, list([0, 1, 4, 9, 16]));
    assert_eq!(document.nodes[0].prop(PropKey::Text), Some(&PropValue::Constant("12".into())));
}

#[test]
fn functions_that_call_each_other_and_read_state_are_not_folded() {
    let mut page = Page::new(
        r#"state base = 7
func even(n) = n > 0 ? odd(n - 1) : base
func odd(n) = n > 0 ? even(n - 1) : 100
VStack {
    Text("\(even(1))")
    Text("\(odd(1))")
}"#,
    );
    assert_eq!(page.texts(), ["100", "7"]);
    page.set("base", 9);
    assert_eq!(page.texts(), ["100", "9"]);
}

#[test]
fn runaway_calls_and_lambdas_stop_at_the_limits() {
    for (source, shown) in [
        (
            r#"state n = 1000000
state s = "abcdefgh"
func forever(n) = forever(n + 1)
func grow(s, n) = n == 0 ? s : grow(s + s, n - 1)
func wide(n) = n == 0 ? 1 : wide(n - 1) + wide(n - 1)
VStack {
    Text("[\(forever(n))]")
    Text("[\(count(grow(s, 31)))]")
    Text("[\(wide(30))]")
    Text("[\(count(grow(s, 3)))]")
}"#,
            ["[]", "[0]", "", "[64]"],
        ),
        (
            r#"state n = 100000
VStack {
    Text("[\(count(map(range(n), x => range(n))))]")
    Text("[\(reduce(range(64), "ab", (acc, x) => acc + acc))]")
    Text("[\(sum(range(n), x => sum(range(n), y => 1)))]")
    Text("[\(sum(range(100), x => x))]")
}"#,
            ["", "[]", "", "[4950]"],
        ),
    ] {
        let start = Instant::now();
        assert_eq!(Page::trusted(source).texts(), shown);
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(texts(source), shown);
    }
}

#[test]
fn a_call_without_its_function_is_refused_and_one_without_arguments_is_empty() {
    let mut document = compile("state x = 1\nText(str(x + 1))");
    document.exprs.truncate(1);
    document.exprs[0] = loom_compiler::Expr::new(vec![Instr::Slot(0), Instr::Apply(0, 1)]);
    assert_eq!(Page::of(&document).texts(), [""]);
    document.exprs[0] = loom_compiler::Expr::new(vec![Instr::Apply(7, 0)]);
    let refused = document.encoded().is_err_and(|_| true)
        || matches!(Session::open_restricted(&document.encoded().unwrap(), Trust::Untrusted, &[], &[]), Err(OpenError::Decode(_)));
    assert!(refused);
}

#[test]
fn lambdas_work_on_lists_and_records() {
    let mut page = Page::new(
        r#"state lines = [["name": "b", "price": 2, "q": 3], ["name": "a", "price": 5, "q": 0], ["name": "c", "price": 1.5, "q": 2]]
state limit = 1
VStack {
    Text(str(sum(lines, l => l.price * l.q)))
    Text(join(map(filter(lines, l => l.q > limit), l => l.name), ","))
    Text(join(map(sortBy(lines, l => l.price), "name"), ""))
    Text("\(any(lines, l => l.q == 0)) \(all(lines, l => l.price > 1)) \(count(lines, l => l.q > 0))")
    Text("\(first(lines, l => l.price > 1.8).name) \(findIndex(lines, l => l.name == "c")) \(findIndex(lines, l => false))")
    Text("\(minBy(lines, l => l.price).name) \(maxBy(lines, l => l.price).name)")
    Text(str(reduce(lines, 100, (acc, l) => acc - l.q)))
    Text(join(map(lines, (l, i) => "\(i)\(l.name)"), " "))
    Text(join(lines.map(l => l.q * 2), "+"))
    Text(str(map([1, 2, 3], x => x * 10)))
    Text(join(map(keys(["x": 1, "y": 2]), k => upper(k)), ""))
    Text(join(map(["x": 1, "y": 2], e => "\(e.key)=\(e.value)"), ","))
}"#,
    );
    let shown = ["9", "b,c", "cba", "true true 2", "b 2 -1", "c a", "95", "0b 1a 2c", "6+0+4", "[10, 20, 30]", "XY", "x=1,y=2"];
    assert_eq!(page.texts(), shown);
    page.set("limit", 2);
    assert_eq!(page.texts()[1], "b");
}

#[test]
fn integer_literals_keep_their_digits_beyond_double_precision() {
    let source = r#"let sticker = 5368324170671202286
VStack {
    Text("\(sticker)")
    Text(sticker == 5368324170671202287 ? "same" : "different")
    Text(str(9000000000000001))
    Text(str(9_000_000_000_000_001))
}"#;
    assert_eq!(texts(source), ["5368324170671202286", "different", "9000000000000001", "9000000000000001"]);
    let smallest = r#"Text(formatUnits(-9223372036854775808, 0, 0, 0, ".", ",") ?? "nil")"#;
    assert_eq!(texts(smallest), ["-9,223,372,036,854,775,808"]);
}

#[test]
fn the_smallest_integer_literal_keeps_its_boundary_and_its_operators() {
    let least = i64::MIN as f64;
    let cases: [(&str, Value); 15] = [
        ("-9223372036854775808", i64::MIN.into()),
        ("- 0009223372036854775808", i64::MIN.into()),
        ("-9_223_372_036_854_775_808", i64::MIN.into()),
        ("-9223372036854775807", (i64::MIN + 1).into()),
        ("-9223372036854775809", least.into()),
        ("9223372036854775807", i64::MAX.into()),
        ("9223372036854775808", (-least).into()),
        ("9223372036854775809", (-least).into()),
        ("-9223372036854775808.0", least.into()),
        ("-9223372036854775808.5", least.into()),
        ("--9223372036854775808", (-least).into()),
        ("---9223372036854775808", least.into()),
        ("0 - 9223372036854775808", least.into()),
        ("-1 - -9223372036854775808", i64::MAX.into()),
        ("-(9223372036854775808)", least.into()),
    ];
    for (expression, expected) in cases {
        let value = Page::new(&format!("state value = {expression}\nText(\"\")")).value("value");
        assert_eq!(std::mem::discriminant(&value), std::mem::discriminant(&expected), "{expression}");
        assert_eq!(value, expected, "{expression}");
    }
    refusal("Text(str(-9223372036854775808e0))");
}

#[test]
fn the_least_and_the_greatest_ignore_items_without_a_key() {
    let source = r#"state empty = [["id": 1], ["id": 2]]
state mixed = [["id": 1], ["id": 2, "readAt": 5], ["id": 3, "readAt": 2]]
VStack {
    Text("\(maxBy(empty, m => m.readAt)?.id ?? "none") \(minBy(empty, m => m.readAt)?.id ?? "none")")
    Text("\(maxBy(mixed, m => m.readAt)?.id ?? "none") \(minBy(mixed, m => m.readAt)?.id ?? "none")")
}"#;
    assert_eq!(texts(source), ["none none", "2 3"]);
}

#[test]
fn lambdas_over_typed_dictionaries_receive_their_entries() {
    let source = r#"type Ticket { label: string, votes: int }
state tickets: [string: Ticket] = ["a": ["label": "Review", "votes": 1], "b": ["label": "Ship", "votes": 4]]
VStack {
    Text(join(map(tickets, e => "\(e.key)=\(e.value.label)"), ","))
    Text(join(map(filter(tickets, e => e.value.votes > 2), e => e.value.label), ","))
    Text(first(tickets, e => e.value.votes == 4).key)
    Text(maxBy(tickets, e => e.value.votes).value.label)
    Text(tickets["a"].label)
}"#;
    assert_eq!(texts(source), ["a=Review,b=Ship", "Ship", "b", "Ship", "Review"]);
    for source in [
        "type Ticket { label: string }\nstate tickets: [string: Ticket] = [:]\nText(tickets[\"a\"].title)",
        "type Ticket { label: string }\nstate tickets: [Ticket] = []\nText(join(map(tickets, t => t.title), \",\"))",
    ] {
        assert_eq!(refusal(source), "unknown field title on Ticket");
    }
}

#[test]
fn collection_functions_over_typed_records_return_lists() {
    let source = r#"type Votes { yes: int, no: int, blank: int? }
state votes: Votes = ["yes": 3, "no": 5]
func ranking(answers: record) -> [record] = sortBy(answers, e => -e.value)
func chosen(answers: Votes) -> [record] = filter(answers, e => e.value > 3)
VStack {
    let ranked = sortBy(votes, e => -e.value)
    Text("\(ranked.count) \(ranked[0].key) \(ranked.first.value)")
    Text(join(map(ranking(votes), e => e.key), ","))
    Text(join(map(chosen(votes), e => e.key), ","))
}"#;
    assert_eq!(texts(source), ["2 no 5", "no,yes", "no"]);
    let wrong = "type Votes { yes: int }\nstate polls: [Votes] = [[\"yes\": 1]]\nText(sortBy(polls, p => p.yes)[0].no)";
    assert_eq!(refusal(wrong), "unknown field no on Votes");
}

#[test]
fn a_spread_of_a_typed_record_keeps_the_fields_it_adds() {
    let source = r#"type Message { id: int, text: string }
state messages: [Message] = [["id": 1, "text": "Hi"], ["id": 2, "text": "Yo"]]
state selected = 2
VStack {
    for message in slice(messages, 0, 2) key message.id {
        let row = [...message, "selected": message.id == selected]
        Text(row.text + (row.selected ? " on" : " off"))
    }
    Text(mergeRecord(messages[0], ["draft": "later"]).draft)
}"#;
    assert_eq!(texts(source), ["Hi off", "Yo on", "later"]);
    let wrong = r#"type Message { id: int, text: string }
state message: Message = ["id": 1, "text": "Hi"]
VStack {
    let edited = [...message, "text": "Hello"]
    Text(edited.body)
}"#;
    assert!(refusal(wrong).contains("unknown field body on Message"));
}

#[test]
fn lambdas_capture_the_locals_of_their_row_and_follow_them() {
    let mut page = Page::new(
        r#"state groups = [["id": 1, "min": 2], ["id": 2, "min": 5]]
state values = [1, 3, 6, 9]
VStack {
    for g in groups key g.id {
        let over = filter(values, v => v >= g.min)
        Text("\(g.id): \(join(over, ","))")
    }
}"#,
    );
    assert_eq!(page.texts(), ["1: 3,6,9", "2: 6,9"]);
    page.set("groups", list([(1, 7), (2, 5)].map(|(id, min)| row(id, &[("min", min.into())]))));
    assert_eq!(page.texts(), ["1: 9", "2: 6,9"]);
    page.set("values", list([5, 8]));
    assert_eq!(page.texts(), ["1: 8", "2: 5,8"]);
}

#[test]
fn an_item_is_assigned_by_its_index_or_its_key() {
    let mut page = Page::new(
        r#"state cells = ["", "", ""]
state counts = ["a": 1]
Text("go").id("go").onTap { cells[1] = "X"; cells[9] = "Y"; counts["b"] = 2; counts["a"] = counts["a"] + 1 }"#,
    );
    page.tap("go");
    assert_eq!(page.value("cells"), list(["", "X", ""]));
    assert_eq!(page.value("counts"), record([("a", 2.into()), ("b", 2.into())]));
}

#[test]
fn text_and_math_functions_answer_in_a_page() {
    let source = r#"state s = "héllo world"
state seed = 7
state wide = 4194304
VStack {
    Text(substring(s, 1, 5) + "|" + substring(s, 6) + "|" + s.substring(20))
    Text(padStart(str(7), 3, "0") + " " + padEnd("ab", 5, "-.") + "|" + padStart("long", 2))
    Text("\(fixed(sin(0), 1)) \(fixed(cos(0), 1)) \(pow(2, 10)) \(pow(2, 0.5) > 1.41) \(sqrt(16)) \(sqrt(-1) == nil) \(fixed(atan2(1, 1) * 4, 4))")
    Text("\(random(seed) == random(seed)) \(random(seed) != random(seed + 1)) \(random(seed) >= 0 && random(seed) < 1) \(all(range(200), i => random(i, 6) >= 0 && random(i, 6) < 6))")
    Text(str(count(padStart("x", wide))))
}"#;
    let limit = loom_compiler::vm::STRING_LIMIT.to_string();
    assert_eq!(texts(source), ["éllo|world|", "007 ab-.-|long", "0.0 1.0 1024 true 4 true 3.1416", "true true true true", &limit]);
}

#[test]
fn a_page_without_lets_keeps_the_first_format() {
    let document = compile("state x = 1\nVStack { Text(\"\\(x)\").onTap { x += 1 } }");
    assert!(document.nodes.iter().all(|node| node.kind != NodeKind::Bind));
    assert_eq!(document.encoded().unwrap()[4], 4);
}

struct Slow(AtomicUsize);

impl PureHost for Slow {
    fn reply(&self, _: &str, _: Values<'_>, arguments: &[model::Value]) -> Result<Option<Input<'_>>> {
        self.0.fetch_add(1, Relaxed);
        std::thread::sleep(Duration::from_millis(50));
        Ok(arguments.first().map(|&value| match value {
            model::Value::Int(n) => Input::Int(n),
            _ => Input::Null,
        }))
    }
}

#[test]
fn the_time_limit_stops_a_page() {
    let libraries = declared(&[
        r#"{"name":"probe","summary":"Slow calls","functions":[{"name":"slow","parameters":["value"],"kind":"pure","access":"public","summary":"Wait, then return the value"}]}"#,
    ]);
    let source = "import probe
state steps = range(4000)
VStack { for i in range(150) { Text(\"\\(probe.slow(i)) \\(count(filter(steps, x => x > i)))\") } }";
    let bytes = compiled(source, &libraries).unwrap().document.encoded().unwrap();
    let host = Slow(AtomicUsize::new(0));
    let slow = binding("probe.slow", Kind::Pure, Trust::Untrusted, [1, 1]);
    let opened = Session::open_restricted_with_environment(&bytes, Trust::User, &[], &[slow], Environment::default().with_pure_host(&host));
    assert!(matches!(opened, Err(OpenError::Runtime(Error::Limit("evaluation time")))));
    assert!(host.0.load(Relaxed) < 150);
}

#[test]
fn interpolation_formats_arithmetic_branches_collections_and_nil() {
    let page = Page::new(r##"state n = 5
state list = [3, 1, 2]
Text("\(n * 2 + 1) \(n > 3 ? "big" : "small") \(plural(n, "# file", "# files")) \(sort(list)) \(fixed(1 / 3.0, 2)) \(list.count) \(nil ?? "d") \(compact(12345))")"##);
    assert_eq!(page.texts(), ["11 big 5 files [1, 2, 3] 0.33 3 d 12.3K"]);
}

#[test]
fn long_constant_and_dynamic_lists_keep_their_last_item() {
    let constants = (0..1000).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let dynamic = ["n"; 300].join(", ");
    let mut page = Page::new(&format!(r#"state n = 7
state a = [{constants}]
Text("\(count(a)) \(count([{dynamic}])) \(a[999]) \([{dynamic}][299])")"#));
    assert_eq!(page.texts(), ["1000 300 999 7"]);
    page.set("n", 8);
    assert_eq!(page.texts(), ["1000 300 999 8"]);
}

#[test]
fn localization_reorders_arguments_and_preserves_literal_markers() {
    let page = Page::new(r#"Text(l10n("%2$@ — last used %1$@", "today", "1 TON"))"#);
    assert_eq!(page.texts(), ["1 TON — last used today"]);
    for (format, values, expected) in [
        ("%1$@ and %2$d of %1$@", vec!["a", "3"], "a and 3 of a"),
        ("%d of %@", vec!["3", "all"], "3 of all"),
        ("{1}, {0} and %@", vec!["x", "y"], "y, x and x"),
        ("%@ / %@", vec!["%@", "b"], "%@ / b"),
        ("50%% of %@ and 5% left", vec!["it"], "50% of it and 5% left"),
        ("%1$dm %2$@ %3$@ {5} %", vec!["5", "x"], "5m x %3$@ {5} %"),
        ("Ünïcode 👍🏽 %1$@", vec!["ok"], "Ünïcode 👍🏽 ok"),
    ] {
        let values = values.into_iter().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(loom_runtime::format::fill(format, &values).as_deref(), Some(expected), "{format}");
    }
}
