use crate::{LoomBridgeAnswer, bytes};
use loom_runtime::{
    binary::{BinaryPrefix, Constants, DecodeError, ReadLimits},
    document::{
        ActionOp, Continuation, Document, HostCall, Instruction, Program, TimerTarget,
        VectorLimits, decode_body,
    },
    model::{PropertyValue, StringId, TableRange, Value},
};
use std::collections::HashMap;

#[repr(C)]
pub(crate) struct Read {
    offset: usize,
    failed: bool,
    output: LoomBridgeAnswer,
}

pub(crate) const INVALID: Read = Read {
    offset: 0,
    failed: true,
    output: crate::FAILED_ANSWER,
};

fn failure(error: DecodeError) -> Read {
    Read {
        offset: error.offset,
        failed: true,
        output: bytes(|| Some(error.message.into_bytes())),
    }
}

#[derive(Default)]
struct Tables<'a> {
    words: Vec<u8>,
    shapes: HashMap<&'a [StringId], u32>,
    last_shape: Option<(&'a [StringId], u32)>,
    literals: HashMap<&'a [StringId], u32>,
}

impl<'a> Tables<'a> {
    fn finish(self) -> Read {
        Read {
            offset: 0,
            failed: false,
            output: bytes(|| Some(self.words)),
        }
    }

    fn word(&mut self, n: u32) {
        self.words.extend_from_slice(&n.to_le_bytes());
    }

    fn words<const N: usize>(&mut self, items: [u32; N]) {
        for item in items {
            self.word(item);
        }
    }

    fn text(&mut self, input: &[u8], s: &str) {
        let start = s.as_ptr() as usize - input.as_ptr() as usize;
        self.words([start as u32, s.len() as u32]);
    }

    fn keys(&mut self, keys: &'a [StringId], literal: bool) {
        if !literal
            && let Some((previous, index)) = self.last_shape
            && std::ptr::eq(keys, previous)
        {
            self.word(index);
            return;
        }
        let table = if literal {
            &mut self.literals
        } else {
            &mut self.shapes
        };
        let next = table.len() as u32;
        let index = *table.entry(keys).or_insert(next);
        if !literal {
            self.last_shape = Some((keys, index));
        }
        self.word(index);
        if index != next {
            return;
        }
        self.word(keys.len() as u32);
        for key in keys {
            self.word(key.0);
        }
    }

    fn value(&mut self, constants: &'a Constants<'_>, value: Value) {
        match value {
            Value::Null => self.word(0),
            Value::Bool(b) => self.word(1 + u32::from(b)),
            Value::Int(n) => {
                self.word(3);
                self.words.extend_from_slice(&n.to_le_bytes());
            }
            Value::Double(x) => {
                self.word(4);
                self.words.extend_from_slice(&x.to_le_bytes());
            }
            Value::String(s) => self.words([5, s.0]),
            Value::List(range) => {
                self.words([6, range.count]);
                for &v in constants.list(range).unwrap() {
                    self.value(constants, v);
                }
            }
            Value::Record(id) => {
                let (keys, values) = constants.record(id).unwrap();
                self.word(7);
                self.keys(keys, false);
                for &v in values {
                    self.value(constants, v);
                }
            }
            Value::Spans(_) => unreachable!(),
        }
    }

    fn instruction(&mut self, doc: &'a Document<'_>, instruction: &Instruction) {
        use Instruction::*;
        match *instruction {
            Push(value) => {
                self.word(0);
                self.value(&doc.constants, value);
            }
            Slot(s) => self.words([1, s.0]),
            Local(n) => self.words([2, n.into()]),
            Field(s) => self.words([3, s.0]),
            Index => self.word(4),
            Unary(op) => self.words([5, op.into()]),
            Binary(op) => self.words([6, op.into()]),
            Jump(n) => self.words([7, n]),
            JumpIfFalse(n) => self.words([8, n]),
            Call(f, n) => self.words([9, f.into(), n.into()]),
            Concat(n) => self.words([10, n]),
            List(n) => self.words([11, n]),
            Record(range) => {
                self.word(12);
                self.keys(range.slice(&doc.program.literal_keys).unwrap(), true);
            }
            Host(f, n) => self.words([13, f, n.into()]),
            Apply(f, n) => self.words([14, f.0, n.into()]),
            Each(op, f, base) => self.words([15, op.into(), f.0, base.into()]),
            Frame(n) => self.words([16, n.into()]),
            Store(n) => self.words([17, n.into()]),
            ShortCircuit(op, n) => self.words([18, op.into(), n]),
        }
    }

    /// A text that is not part of the input: its length, then four bytes to a word.
    fn packed(&mut self, text: &str) {
        self.word(text.len() as u32);
        for chunk in text.as_bytes().chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            self.word(u32::from_le_bytes(word));
        }
    }

    fn list<const N: usize>(&mut self, items: &[[u32; N]]) {
        self.word(items.len() as u32);
        for &item in items {
            self.words(item);
        }
    }

    fn lists(&mut self, doc: &Document<'_>, program: [usize; 3]) {
        use super::host_lists::*;
        self.words([flags(doc), doc.program.expressions.len() as u32, doc.program.actions.len() as u32]);
        self.list(exclusive(doc).as_chunks::<1>().0);
        self.list(&opening(doc));
        self.word(plan(doc).unwrap_or(u32::MAX));
        self.words(program.map(|at| at as u32));
    }

    fn known(&mut self, text: Option<&str>) {
        self.word(text.is_some().into());
        self.packed(text.unwrap_or_default());
    }

    fn names(&mut self, doc: &Document<'_>) {
        use super::host_lists::*;
        let text = |id| doc.constants.string(StringId(id));
        let packed = |out: &mut Self, names: Vec<u32>| {
            out.word(names.len() as u32);
            for id in names {
                out.packed(text(id).unwrap_or_default());
            }
        };
        for names in [images(doc), screens(doc), ids(doc), roles(doc)] {
            packed(self, names);
        }
        let events = events(doc);
        self.word(events.len() as u32);
        for [name, count] in events {
            self.packed(text(name).unwrap_or_default());
            self.word(count);
        }
        for calls in [calls(doc), source_calls(doc)] {
            self.word(calls.len() as u32);
            for (function, text) in calls {
                self.word(function);
                self.known(text.as_deref());
            }
        }
        packed(self, fields(doc));
        let events = sole_events(doc);
        self.word(events.len() as u32);
        for event in events {
            self.known(text(event));
        }
    }

    fn arguments(&mut self, p: &Program, range: TableRange) {
        self.word(range.count);
        for id in range.slice(&p.arguments).unwrap() {
            self.word(id.0);
        }
    }

    fn call(&mut self, p: &Program, call: &HostCall) {
        self.word(call.function);
        self.arguments(p, call.arguments);
    }

    fn continuation(&mut self, c: Continuation) {
        self.words([
            c.timeout.map_or(u32::MAX, |v| v.0),
            c.result_local.map_or(u32::MAX, u32::from),
            c.resume.map_or(u32::MAX, |v| v.0),
            c.error_local.map_or(u32::MAX, u32::from),
            c.on_error.map_or(u32::MAX, |v| v.0),
        ]);
    }

    fn operations(&mut self, p: &Program, range: TableRange) {
        use ActionOp::*;
        self.word(range.count);
        for op in range.slice(&p.operations).unwrap() {
            match *op {
                Set(s, e) => self.words([0, s.0, e.0]),
                Append(s, e) => self.words([1, s.0, e.0]),
                Remove(s, e) => self.words([2, s.0, e.0]),
                Toggle(s) => self.words([3, s.0]),
                Emit(name, args) => {
                    self.words([4, name.0]);
                    self.arguments(p, args);
                }
                SetField(s, i, name, e) => self.words([5, s.0, i.0, name.0, e.0]),
                Animate(duration, ops) => {
                    self.words([6, duration]);
                    self.operations(p, ops);
                }
                If(e, yes, no) => {
                    self.words([7, e.0]);
                    self.operations(p, yes);
                    self.operations(p, no);
                }
                Host(ref call) => {
                    self.word(8);
                    self.call(p, call);
                }
                Bind(e) => self.words([9, e.0]),
                SetLocal(i, e) => self.words([10, i.into(), e.0]),
                SetIndex(s, i, e) => self.words([11, s.0, i.0, e.0]),
                Timer(kind, delay, key, target, ops) => {
                    self.words([12, kind.into(), key.map_or(u32::MAX, |v| v.0), delay.0]);
                    match target {
                        TimerTarget::Discard => self.word(0),
                        TimerTarget::Bind => self.word(1),
                        TimerTarget::Local(i) => self.words([2, i.into()]),
                        TimerTarget::State(s) => self.words([3, s.0]),
                    }
                    self.operations(p, ops);
                }
                CancelTimer(e) => self.words([13, e.0]),
                AwaitHost(ref call, c) => {
                    self.word(14);
                    self.call(p, call);
                    self.continuation(c);
                }
                Jump(a) => self.words([15, a.0]),
                AwaitGroup(race, branches, c) => {
                    self.words([16, race.into(), branches.count]);
                    for call in branches.slice(&p.branches).unwrap() {
                        self.call(p, call);
                    }
                    self.continuation(c);
                }
            }
        }
    }

    fn nodes(&mut self, doc: &'a Document<'_>) {
        let tree = &doc.tree;
        self.word(tree.nodes.len() as u32);
        let mut owners = vec![0; tree.properties.len()];
        for (index, node) in tree.nodes.iter().enumerate() {
            self.word(u32::from(node.kind) | (u32::from(node.locals) << 8));
            let props = node.properties;
            if props.count == 0 {
                self.word(0);
            } else if owners[props.start as usize] != 0 {
                self.word(owners[props.start as usize]);
            } else {
                owners[props.start as usize] = 1 << 31 | index as u32;
                self.word(props.count);
                for prop in props.slice(&tree.properties).unwrap() {
                    let key = u32::from(prop.key);
                    match prop.value {
                        PropertyValue::Constant(v) => {
                            self.word(key);
                            self.value(&doc.constants, v);
                        }
                        PropertyValue::Expression(id) => self.words([key | (1 << 16), id.0]),
                        PropertyValue::Binding(id) => self.words([key | (2 << 16), id.0]),
                        PropertyValue::Action(id) => self.words([key | (3 << 16), id.0]),
                    }
                }
            }
            let children = node.children.slice(&tree.children).unwrap();
            let count = node.children.count;
            if let Some(first) = children.first()
                && count <= u32::from(u16::MAX)
                && children
                    .iter()
                    .enumerate()
                    .all(|(i, id)| id.0 == first.0 + i as u32)
            {
                self.words([count | (1 << 31), first.0]);
            } else {
                self.word(count);
                for id in children {
                    self.word(id.0);
                }
            }
        }
        self.word(doc.root.0);
    }
}

pub(crate) fn validate(input: &[u8], limits: ReadLimits, mut vectors: VectorLimits, names: bool) -> Read {
    let prefix = match BinaryPrefix::read(input, limits) {
        Ok(prefix) => prefix,
        Err(error) => return failure(error),
    };
    let mut negative_budget = false;
    for limit in [&mut vectors.max_nodes, &mut vectors.max_points] {
        if isize::try_from(*limit).is_err() {
            negative_budget = true;
            *limit = input.len();
        }
    }
    let (doc, places) = match decode_body(prefix, vectors, negative_budget) {
        Ok(result) => result,
        Err(error) => return failure(error),
    };
    if names {
        let mut out = Tables::default();
        out.names(&doc);
        return out.finish();
    }
    let constants = &doc.constants;
    let mut out = Tables {
        words: Vec::with_capacity(
            64 + 8 * constants.string_count()
                + 13 * doc.tree.nodes.len()
                + doc.slots.len()
                + 8 * doc.program.instructions.len()
                + 8 * doc.tree.properties.len(),
        ),
        ..Tables::default()
    };
    out.word(constants.string_count() as u32);
    for index in 0..constants.string_count() {
        out.text(input, constants.string(StringId(index as u32)).unwrap());
    }
    out.words([doc.title.0, doc.slots.len() as u32]);
    for slot in &doc.slots {
        out.word(slot.name.0);
        out.value(constants, slot.initial);
    }
    out.word(doc.functions.len() as u32);
    for id in &doc.functions {
        out.word(id.0);
    }
    let p = &doc.program;
    out.word(p.expressions.len() as u32);
    for expression in &p.expressions {
        out.word(expression.count);
        for instruction in expression.slice(&p.instructions).unwrap() {
            out.instruction(&doc, instruction);
        }
    }
    out.word(p.actions.len() as u32);
    for action in &p.actions {
        out.word(action.exclusive.into());
        out.operations(p, action.ops);
    }
    out.nodes(&doc);
    out.word(doc.handlers.len() as u32);
    for handler in &doc.handlers {
        out.words([handler.name.0, handler.parameters.into(), handler.action.0]);
    }
    out.word(doc.sources.len() as u32);
    for source in &doc.sources {
        out.word(source.slot.0);
        out.call(p, &source.call);
    }
    out.value(constants, doc.meta.unwrap_or(Value::Null));
    out.words([places.vectors as u32, doc.vectors().len() as u32]);
    for facts in super::node_facts::nodes(&doc) {
        out.word(facts);
    }
    for secret in super::node_facts::secrets(&doc) {
        out.word(secret.into());
    }
    // The functions that the program calls, and how, for the check of an untrusted document.
    match loom_runtime::document::function_uses(&doc) {
        Some(uses) => {
            out.word(uses.len() as u32);
            for (function, kind) in uses {
                out.words([function, kind.into()]);
            }
        }
        None => out.word(u32::MAX),
    }
    out.words(tail(&doc));
    // What older engines of add-ons don't have: each with its version.
    let features = loom_page_rules::engine_features(&doc);
    out.word(features.len() as u32);
    for feature in &features {
        out.packed(feature.version);
        out.packed(&feature.name);
    }
    out.lists(&doc, [places.tables, places.expressions.start, places.expressions.end]);
    out.finish()
}

/// The kinds that the nodes have, one bit each in two words, and then the properties that they set.
pub(super) fn tail(doc: &Document<'_>) -> [u32; 2 + PROPERTY_WORDS] {
    let mut words = [0; 2 + PROPERTY_WORDS];
    let kinds = doc.tree.nodes.iter().fold(0u64, |kinds, node| kinds | 1 << node.kind);
    (words[0], words[1]) = (kinds as u32, (kinds >> 32) as u32);
    for property in &doc.tree.properties {
        if let Some(word) = words[2..].get_mut(usize::from(property.key) / 32) {
            *word |= 1 << (property.key % 32);
        }
    }
    words
}

/// Words that hold one bit for each property key.
const PROPERTY_WORDS: usize = 16;

#[cfg(test)]
mod tests {
    use super::*;
    use loom_runtime::binary::DecodeProfile;

    fn read(input: &[u8]) -> Read {
        validate(input, DecodeProfile::Standard.into(), VectorLimits::APP, false)
    }

    fn result(answer: Read) -> Vec<u32> {
        assert!(!answer.failed, "failed at {}", answer.offset);
        let mut words = vec![0; answer.output.length / 4];
        let bytes = crate::find::<Vec<u8>>(answer.output.id).unwrap();
        assert_eq!(bytes.len(), words.len() * 4);
        assert!(crate::read_numbers(&bytes, &mut words));
        assert!(crate::free(answer.output.id));
        words
    }

    fn failure(answer: Read, offset: usize, message: &str) {
        assert!(answer.failed);
        assert_eq!(answer.offset, offset);
        let bytes = crate::find::<Vec<u8>>(answer.output.id).unwrap();
        assert_eq!(bytes.as_slice(), message.as_bytes());
        assert!(crate::free(answer.output.id));
    }

    #[test]
    fn header_returns_original_utf8_ranges_without_reading_the_body() {
        let header = b"LOOM\x02\0\x02\x05\xef\xbb\xbf\xc3\xa9\x03a.b\0\x01\0\x02\x01\x01";
        let state = loom_runtime::binary::read_state_table(header, DecodeProfile::Standard).unwrap();
        assert_eq!(state.constants.string(state.title), Some("\u{e9}"));
        assert_eq!(state.slots.len(), 1);
        assert_eq!(state.constants.string(state.slots[0].name), Some("\u{e9}"));
        assert_eq!(state.functions.len(), 1);
        assert_eq!(state.constants.string(state.functions[0]), Some("a.b"));
        failure(read(header), header.len(), "unexpected end");
        failure(read(&header[..15]), 14, "string past end");
        failure(read(b"LOOM\x01\0\x01\x01\xff"), 8, "bad utf8");
    }

    #[test]
    fn host_counts_match_the_compiled_page_and_bundled_notice() {
        let source = r#"state n = 1 VStack { Text("\(n + 1)").onTap { n += 2 } Text("\(n * 3)") }"#;
        let compiled = crate::page::motion_tests::compiled(source);
        assert_eq!(compiled.actions.len(), 1);
        let bytes = compiled.encoded().unwrap();
        let (_, notice) = crate::page::LAYOUT_PLANS.iter().find(|(name, _)| *name == "Notice").unwrap();
        for (input, expressions, actions) in [
            (bytes.as_slice(), compiled.exprs.len(), 1),
            (*notice, 1, 0),
        ] {
            let document = loom_runtime::document::decode(input, DecodeProfile::Bundled).unwrap();
            let mut tables = Tables::default();
            tables.lists(&document, [0; 3]);
            let words = result(tables.finish());
            assert_eq!(words[1..3], [expressions as u32, actions]);
        }
    }

    #[test]
    fn names_are_answered_without_the_tables_of_the_page() {
        let source = "import events\non go() { events.send(\"seen\", 1) }\nImage(\"icon.more\").id(\"more\").onTap { emit(\"menu\", 1) }";
        let bytes = crate::page::motion_tests::compiled(source).encoded().unwrap();
        let words = result(validate(&bytes, DecodeProfile::Bundled.into(), VectorLimits::APP, true));
        let mut expected = Tables::default();
        for names in [&["icon.more"][..], &["icon.more"], &["more"], &[]] {
            expected.word(names.len() as u32);
            names.iter().for_each(|name| expected.packed(name));
        }
        expected.word(1);
        expected.packed("menu");
        expected.words([1, 1, 0]);
        expected.known(Some("seen"));
        expected.words([0, 0, 2]);
        expected.known(Some("menu"));
        expected.known(None);
        let expected: Vec<u32> = expected.words.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
        assert_eq!(words, expected);
    }

    #[test]
    fn a_repeated_property_list_refers_to_the_first_node_even_at_index_zero() {
        let mut input = b"LOOM\x01\0\x01\0\0\0\0\0\x03".to_vec();
        for _ in 0..2 {
            input.extend([5, 0, 1, 10, 0, 3, 5, 0]);
        }
        input.extend([0, 7, 0, 2, 0, 1, 2]);
        let table = result(read(&input));
        assert_eq!(&table[..9], &[1, 8, 0, 0, 0, 0, 0, 0, 3]);
        assert_eq!(&table[9..16], &[5, 1, 10, 3, 0xffff_fffd, u32::MAX, 0]);
        assert_eq!(&table[16..19], &[5, 1 << 31, 0]);
        assert_eq!(&table[19..], &[7 << 8, 0, 1 << 31 | 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1 | 1 << 5, 0, 1 << 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, u32::MAX, 8, 10, 11]);
        input.swap(33, 34);
        assert_eq!(
            &result(read(&input))[19..],
            &[7 << 8, 0, 2, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1 | 1 << 5, 0, 1 << 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, u32::MAX, 8, 10, 11]
        );
    }

    #[test]
    fn a_negative_vector_budget_refuses_the_first_vector_and_only_a_vector() {
        let mut empty = b"LOOM\x05\0\x01\0\0\0\0\0\0\x01\x05\0\0\0\0\0\0\x07\0".to_vec();
        let mut picture = vec![0];
        for value in [1f32, 1., 0., 0., 1., 1.] {
            picture.extend(value.to_le_bytes());
        }
        picture.extend([0; 10]);
        let single = [&empty[..], &[1], &picture].concat();
        let two = [&empty[..], &[2], &picture, &picture].concat();
        empty.push(0);
        for input in [&empty, &single, &two] {
            result(read(input));
        }
        let negative = -1isize as usize;
        for vectors in [
            VectorLimits { max_nodes: negative, ..VectorLimits::APP },
            VectorLimits { max_points: negative, ..VectorLimits::APP },
        ] {
            let read = |input: &[u8]| validate(input, DecodeProfile::Standard.into(), vectors, false);
            result(read(&empty));
            for input in [&single, &two] {
                failure(read(input), single.len(), "vectors over limit");
            }
        }
    }
}
