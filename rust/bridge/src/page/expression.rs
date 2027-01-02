use super::{LoomBridgeAnswer, bytes, frame::Writer, host::Asker, library::Library, list, packet};
use loom_runtime::{
    model::ExprId,
    session::{Input, expression::Expressions},
};
use std::sync::Arc;

pub(crate) fn evaluate(
    code: Option<&[u8]>,
    expr: u32,
    app: bool,
    input: Option<&[u8]>,
    asker: Asker,
) -> LoomBridgeAnswer {
    bytes(|| {
        packet(input?, |values| {
            let values = list(values)?;
            let names = values.iter().skip(2).map(|&name| super::input::text(name)).collect::<Option<Vec<_>>>()?;
            let call;
            let code = match code? {
                [] if names.len() == 1 => {
                    call = call_with_locals(list(*values.get(1)?)?.len())?;
                    &call
                }
                code => code,
            };
            run(&Expressions::decode(code, &names).ok()?, expr, app, values, asker)
        })
    })
}

fn call_with_locals(count: usize) -> Option<Vec<u8>> {
    use loom_compiler::{Expr, Instr};
    let count = u8::try_from(count).ok()?;
    let locals = (0..count.into()).map(Instr::Local);
    Expr::encoded_program(&[Expr::new(locals.chain([Instr::Host(0, count)]).collect())]).ok()
}

fn run(
    program: &Expressions<'_>,
    expr: u32,
    app: bool,
    input: &[Input<'_>],
    asker: Asker,
) -> Option<Vec<u8>> {
    let &[slots, locals, ..] = input else {
        return None;
    };
    let slots = list(slots)?;
    let locals = list(locals)?;
    let expr = ExprId(expr);
    if app
        && slots.len() <= loom_runtime::binary::LIMITS.states as usize
        && locals.len() <= 255
        && let Some(index) = program.direct_slot(expr)
        && let Some(&value @ Input::List(items)) = slots.get(index)
        && items.len() > loom_runtime::values::COLLECTION_LIMIT
    {
        let mut out = Writer(Vec::new());
        out.count(1)?;
        super::library::input(&mut out, value)?;
        return Some(out.0);
    }
    let environment = Arc::new(Library::hosted(asker, true)).environment();
    program
        .evaluate(expr, slots, locals, environment, app, |values, result, work| {
            let mut out = Writer(Vec::new());
            out.count(work)?;
            out.value(values, result, 0)?;
            Some(out.0)
        })
        .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        REFUSED_ANSWER, find, free,
        page::{
            host, library,
            motion_tests::{compiled, test_document},
        },
    };
    use loom_runtime::session::Input::{self, *};

    fn input(items: &[loom_runtime::session::Input<'_>]) -> Vec<u8> {
        let mut writer = Writer(b"LPI1".to_vec());
        library::input(&mut writer, List(items)).unwrap();
        writer.0
    }

    fn take(answer: LoomBridgeAnswer) -> Arc<Vec<u8>> {
        let result = find::<Vec<u8>>(answer.id).unwrap();
        assert!(free(answer.id));
        result
    }

    extern "C" fn ask(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::TRANSLATION {
            host::answer(request, Some(b"translated"));
        } else if kind == host::FUNCTION {
            let mut reply = Writer(b"LPI1".to_vec());
            library::input(&mut reply, Text("translated")).unwrap();
            host::answer(request, Some(&reply.0));
        }
    }

    fn picked<'a>(expr: &loom_compiler::Expr, slots: &[Input<'a>]) -> Vec<Input<'a>> {
        if expr.deps().is_empty() {
            return Vec::new();
        }
        slots
            .iter()
            .enumerate()
            .map(|(i, &v)| if expr.deps().contains(&i) { v } else { Null })
            .collect()
    }

    fn program(source: &str) -> Vec<u8> {
        loom_compiler::Expr::encoded_program(&compiled(source).exprs).unwrap()
    }

    #[test]
    fn an_expression_gets_only_the_slots_it_reads() {
        use loom_compiler::{BinaryOp::Add, EachOp::Map, Expr, Instr::*, Value};

        let mut exprs = [
            Expr::new(vec![
                Slot(2),
                JumpIfFalse(4),
                Slot(70),
                Jump(5),
                Apply(1, 0),
            ]),
            Expr::new(vec![Slot(130), Each(Map, 2, 0)]),
            Expr::new(vec![Slot(5), Local(0), Binary(Add)]),
            Expr::new(vec![Push(Value::Int(1))]),
        ];
        Expr::link_for_execution(&mut exprs);
        let slots: Vec<_> = (0..140)
            .map(|i| match i {
                130 => List(&[Int(1), Int(2)]),
                2 => Int(0),
                _ => Int(i),
            })
            .collect();
        let expected: Vec<_> = slots
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                if [2, 5, 70, 130].contains(&i) {
                    v
                } else {
                    Null
                }
            })
            .collect();
        assert_eq!(input(&picked(&exprs[0], &slots)), input(&expected));
        assert!(picked(&exprs[3], &slots).is_empty());
        let code = Expr::encoded_program(&exprs).unwrap();
        let run = |index, values: &[Input<'_>]| {
            let args = input(&[List(values), List(&[Int(3)])]);
            take(evaluate(
                Some(&code),
                index,
                false,
                Some(&args),
                Asker::new(0, ask),
            ))
        };
        for (i, expr) in exprs.iter().enumerate() {
            let full = run(i as u32, &slots);
            assert_ne!(full[4], 0);
            let mut subset = picked(expr, &slots);
            subset.resize(slots.len(), Null);
            let sparse = run(i as u32, &subset);
            assert_eq!(sparse[..4], full[..4]);
            assert_eq!(sparse[4..], full[4..]);
        }
    }

    #[test]
    fn an_expression_knows_the_slots_of_the_longest_chain_of_calls() {
        use loom_compiler::{
            BinaryOp::Add, CALL_DEPTH_LIMIT, Expr, Instr::*, Value, vm::TAIL_DEPTH_LIMIT,
        };

        let mut exprs: Vec<_> = (0..CALL_DEPTH_LIMIT + TAIL_DEPTH_LIMIT)
            .map(|i| {
                let mut code = vec![Apply(i as i32 + 1, 0)];
                if i < CALL_DEPTH_LIMIT {
                    code.extend([Push(Value::Int(1)), Binary(Add)]);
                }
                Expr::new(code)
            })
            .collect();
        exprs.push(Expr::new(vec![Slot(1)]));
        Expr::link_for_execution(&mut exprs);
        let slots = [Int(5), Int(7)];
        let subset = picked(&exprs[0], &slots);
        assert_eq!(input(&subset), input(&[Null, Int(7)]));
        let code = Expr::encoded_program(&exprs).unwrap();
        let expected = input(&[Int(7 + CALL_DEPTH_LIMIT as i64)]);
        for values in [&slots[..], &subset[..]] {
            let args = input(&[List(values), List(&[])]);
            let result = take(evaluate(
                Some(&code),
                0,
                false,
                Some(&args),
                Asker::new(0, ask),
            ));
            assert_eq!(&result[4..], &expected[9..]);
        }
    }

    #[test]
    fn evaluates_without_opening_a_page_and_reuses_the_program() {
        let source = program("state name = \"Ada\"\nText(text: name + \"!\")");
        let asker = Asker::new(0, ask);
        let prepared = Expressions::decode(&source, &[]).unwrap();
        for name in ["A", "B"] {
            let args = input(&[List(&[Text(name)]), List(&[])]);
            let bytes = take(evaluate(Some(&source), 0, false, Some(&args), asker));
            let again = packet(&args, |values| run(&prepared, 0, false, list(values)?, asker));
            assert_eq!(again.unwrap(), *bytes);
            let expected = input(&[Text(&format!("{name}!"))]);
            assert_eq!(&bytes[4..], &expected[9..]);
            assert!(u32::from_le_bytes(bytes[..4].try_into().unwrap()) > 0);
            assert_eq!(
                evaluate(Some(&source), u32::MAX, false, Some(&args), asker).state,
                REFUSED_ANSWER.state
            );
            assert_eq!(
                evaluate(
                    Some(&source),
                    0,
                    false,
                    Some(&args[..args.len() - 1]),
                    asker
                )
                .state,
                REFUSED_ANSWER.state
            );
        }
        assert_eq!(
            evaluate(
                Some(&source[..8]),
                0,
                false,
                Some(&input(&[List(&[]), List(&[])])),
                asker
            )
            .state,
            REFUSED_ANSWER.state
        );
    }

    #[test]
    fn an_app_can_read_its_whole_row_source_across_the_expression_limit() {
        let source = program("state rows = []\nText(text: rows)");
        let asker = Asker::new(0, ask);
        let rows = vec![Int(17); loom_runtime::values::COLLECTION_LIMIT + 1];
        let args = input(&[List(&[List(&rows)]), List(&[])]);
        assert_eq!(
            evaluate(Some(&source), 0, false, Some(&args), asker).state,
            REFUSED_ANSWER.state
        );
        let bytes = take(evaluate(Some(&source), 0, true, Some(&args), asker));
        assert_eq!(&bytes[4..], &input(&rows)[4..]);
    }

    #[test]
    fn without_a_program_the_only_named_function_gets_every_local() {
        use loom_compiler::{Expr, Instr::*};
        let asker = Asker::new(0, ask);
        let code = Expr::encoded_program(&[Expr::new(vec![Local(0), Local(1), Host(0, 2)])]).unwrap();
        let values = [List(&[]), List(&[Int(3), Text("a")]), Text("own.name")];
        let args = input(&values);
        let bytes = take(evaluate(Some(&[]), 0, false, Some(&args), asker));
        assert_eq!(bytes, take(evaluate(Some(&code), 0, false, Some(&args), asker)));
        assert_eq!(&bytes[4..], &input(&[Text("translated")])[9..]);
        for refused in [&values[..2], &[List(&[]), List(&[Null; 256]), values[2]]] {
            assert_eq!(evaluate(Some(&[]), 0, false, Some(&input(refused)), asker).state, REFUSED_ANSWER.state);
        }
        assert_eq!(evaluate(Some(&[]), 1, false, Some(&args), asker).state, REFUSED_ANSWER.state);
    }

    #[test]
    fn calls_only_the_numbered_host_bindings() {
        let text = "import format\nstate n = 2\nText(text: format.number(n))";
        let args = input(&[List(&[Int(3)]), List(&[])]);
        let named = test_document(text);
        let asker = Asker::new(0, ask);
        assert_eq!(
            evaluate(Some(&named), 0, false, Some(&args), asker).state,
            REFUSED_ANSWER.state
        );
        let source = program(text);
        extern "C" fn numbered(_: u64, kind: u32, request: u64, length: usize) {
            if kind == host::FUNCTION
                && host::with_fast_request(request, |bytes| {
                    bytes.get(4..17) == Some(b"expression.f0")
                }) == Some(true)
            {
                ask(0, kind, request, length);
            }
        }
        let bytes = take(evaluate(
            Some(&source),
            0,
            false,
            Some(&args),
            Asker::new(0, numbered),
        ));
        assert_eq!(&bytes[4..], &input(&[Text("translated")])[9..]);
    }

    #[test]
    fn a_standard_function_is_answered_without_the_host() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn count(_: u64, _: u32, _: u64, _: usize) {
            ASKED.fetch_add(1, Relaxed);
        }
        let source = program("import format\nstate n = 0\nText(text: format.bytes(n))");
        let args = input(&[List(&[Int(1536)]), List(&[]), Text("format.bytes")]);
        let bytes = take(evaluate(Some(&source), 0, false, Some(&args), Asker::new(0, count)));
        assert_eq!(&bytes[4..], &input(&[Text("1.5 KB")])[9..]);
        assert_eq!(ASKED.load(Relaxed), 0);
        let unnamed = input(&[List(&[Int(1536)]), List(&[])]);
        assert_eq!(
            evaluate(Some(&source), 0, false, Some(&unnamed), Asker::new(0, count)).state,
            REFUSED_ANSWER.state
        );
        assert_eq!(ASKED.load(Relaxed), 1);
    }

    #[test]
    fn standalone_amounts_use_the_same_locale_fields_as_pages() {
        extern "C" fn separators(_: u64, kind: u32, request: u64, _: usize) {
            let asked = |bytes: &[u8]| (bytes == [7, 1, 0, 0, 0, 0], bytes == [16, 0, 0, 0, 0]);
            if kind == host::LOCALE_FIELDS {
                match host::with_fast_request(request, asked) {
                    Some((true, _)) => host::answer(request, Some(&input(&[Text("."), Text(","), Text(" ")]))),
                    Some((_, true)) => host::answer(request, Some(&input(&[Int(1); 6]))),
                    _ => false,
                };
            }
        }
        let source = program("state n = 0\nText(text: formatUnits(n, 2))");
        let args = input(&[List(&[Int(123456)]), List(&[])]);
        let bytes = take(evaluate(
            Some(&source),
            0,
            false,
            Some(&args),
            Asker::new(0, separators),
        ));
        assert_eq!(&bytes[4..], &input(&[Text("1 234,56")])[9..]);
    }

    #[test]
    fn resolves_localization_with_the_host() {
        let source = program("state key = \"hello\"\nText(text: l10n(key))");
        let args = input(&[List(&[Text("world")]), List(&[])]);
        let bytes = take(evaluate(
            Some(&source),
            0,
            false,
            Some(&args),
            Asker::new(0, ask),
        ));
        assert_eq!(&bytes[4..], &input(&[Text("translated")])[9..]);
    }

    #[test]
    fn supplied_and_missing_slots_have_the_same_work() {
        let source = b"LOOM\n\0\0\0\x01\x01\x01\x02";
        let asker = Asker::new(0, ask);
        let read = |slots: &[Input<'_>]| {
            let args = input(&[List(slots), List(&[])]);
            take(evaluate(Some(source), 0, false, Some(&args), asker))
        };
        let missing = read(&[Int(1)]);
        assert_eq!(&missing[4..], &input(&[Null])[9..]);
        assert_eq!(missing, read(&[Int(1), Null, Null]));
        assert_eq!(
            &read(&[Int(1), Null, Int(17)])[4..],
            &input(&[Int(17)])[9..]
        );
    }

    #[test]
    fn standalone_program_enforces_reference_and_input_limits() {
        let args = input(&[List(&[]), List(&[])]);
        let asker = Asker::new(0, ask);
        let evaluate_one = |instruction: &[u8], args: &[u8]| {
            let mut source = b"LOOM\n\0\0\0\x01\x01".to_vec();
            source.extend_from_slice(instruction);
            evaluate(Some(&source), 0, false, Some(args), asker)
        };
        assert_eq!(
            &take(evaluate_one(b"\x01\xff\x1f", &args))[4..],
            &input(&[Null])[9..]
        );
        assert_eq!(
            &take(evaluate_one(b"\x0d\xff\x07\0", &args))[4..],
            &input(&[Text("translated")])[9..]
        );
        for bad in [
            &b"\x01\x80\x20"[..],
            b"\x0d\x80\x08\0",
            b"\x01\0\0",
            b"\x01",
            b"\x0e\x01\0",
        ] {
            assert_eq!(evaluate_one(bad, &args).state, REFUSED_ANSWER.state);
        }
        let slots = vec![Null; 4097];
        for args in [
            input(&[List(&slots), List(&[])]),
            input(&[List(&[]), List(&slots[..256])]),
        ] {
            assert_eq!(evaluate_one(b"\x01\0", &args).state, REFUSED_ANSWER.state);
        }
    }

    #[test]
    fn reused_field_reads_follow_shape_changes() {
        let source = b"LOOM\n\0\x01\x04name\0\x01\x02\x01\0\x03\0";
        let prepared = Expressions::decode(source, &[]).unwrap();
        let p = Record(&[("id", Int(1)), ("name", Text("p"))]);
        let q = Record(&[("id", Int(2)), ("name", Text("q")), ("title", Text("t"))]);
        let none = Record(&[("id", Int(3))]);
        for _ in 0..3 {
            for (record, expected) in [(p, Text("p")), (q, Text("q")), (none, Null), (p, Text("p"))]
            {
                let args = input(&[List(&[record]), List(&[])]);
                let result = packet(&args, |values| run(&prepared, 0, false, list(values)?, Asker::new(0, ask))).unwrap();
                assert_eq!(&result[4..], &input(&[expected])[9..]);
            }
        }
    }
}
