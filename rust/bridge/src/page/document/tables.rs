use crate::{LoomBridgeAnswer, bytes};
use loom_runtime::{
    binary::{BinaryPrefix, Constants, DecodeError, ReadLimits},
    document::{
        Document, HostCall, Program, VectorLimits, decode_body, with_facts,
    },
    model::{StringId, TableRange, Value},
    session::{Input, packet},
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

    fn keys(&mut self, keys: &'a [StringId]) {
        if let Some((previous, index)) = self.last_shape
            && std::ptr::eq(keys, previous)
        {
            self.word(index);
            return;
        }
        let next = self.shapes.len() as u32;
        let index = *self.shapes.entry(keys).or_insert(next);
        self.last_shape = Some((keys, index));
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
                self.keys(keys);
                for &v in values {
                    self.value(constants, v);
                }
            }
            Value::Spans(_) => unreachable!(),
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

}

pub(crate) fn edited(input: &[u8], limits: ReadLimits, vectors: VectorLimits, edits: &[u8]) -> Read {
    let page = packet::unpacked(edits, usize::MAX, |edits| match edits {
        Input::List([Input::Text(title), metadata @ Input::Record(_)]) => Some(with_facts(input, limits, vectors, title, metadata)),
        _ => None,
    });
    match page.flatten() {
        Some(Ok(page)) => Read { offset: 0, failed: false, output: bytes(|| Some(page)) },
        Some(Err(error)) => failure(error),
        None => INVALID,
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
                + 4 * doc.tree.nodes.len()
                + 8 * doc.slots.len(),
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
    out.words([doc.root.0, doc.tree.nodes.len() as u32]);
    out.word(doc.handlers.len() as u32);
    for handler in &doc.handlers {
        out.words([handler.name.0, handler.parameters.into(), handler.action.0]);
    }
    out.word(doc.sources.len() as u32);
    for source in &doc.sources {
        out.word(source.slot.0);
        out.call(&doc.program, &source.call);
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
    fn a_page_is_written_with_every_record_and_the_longest_text_of_its_metadata() {
        let text = |text: &str| [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
        let long = "x".repeat(1 << 20);
        let rows = (0..256).flat_map(|row: i64| [&[7, 1, 0, 0, 0][..], &text("id"), &[3], &row.to_le_bytes()].concat());
        let edits = [
            &b"LPI1\x06\x02\0\0\0\x05"[..], &text("News"), &[7, 2, 0, 0, 0], &text("long"), &[5], &text(&long),
            &text("rows"), &[6, 0, 1, 0, 0], &rows.collect::<Vec<_>>(),
        ].concat();
        let page = b"LOOM\x01\0\x01\x01a\0\0\0\0\x01\x05\0\0\0\0";
        let write = |edits: &[u8]| super::edited(page, DecodeProfile::Standard.into(), VectorLimits::APP, edits);
        let answer = write(&edits);
        assert!(!answer.failed);
        let bytes = crate::find::<Vec<u8>>(answer.output.id).unwrap();
        let read = loom_runtime::document::decode(&bytes, DecodeProfile::Standard).unwrap();
        let constants = &read.constants;
        let fields = |value| {
            let Value::Record(record) = value else { panic!("{value:?}") };
            let (keys, values) = constants.record(record).unwrap();
            (keys.iter().map(|&key| constants.string(key).unwrap()).collect::<Vec<_>>(), values)
        };
        assert_eq!(constants.string(read.title), Some("News"));
        let (keys, values) = fields(read.meta.unwrap());
        assert_eq!(keys, ["long", "rows"]);
        assert!(matches!(values[0], Value::String(id) if constants.string(id) == Some(&long)));
        let Value::List(rows) = values[1] else { panic!("{:?}", values[1]) };
        for (row, &record) in constants.list(rows).unwrap().iter().enumerate() {
            assert_eq!(fields(record), (vec!["id"], &[Value::Int(row as i64)][..]));
        }
        assert_eq!(rows.count, 256);
        assert!(crate::free(answer.output.id));
        assert!(write(&edits[..edits.len() - 1]).failed);
        assert!(write(b"LPI1\0").failed);
    }

    #[test]
    fn header_returns_original_utf8_ranges_without_reading_the_body() {
        let plain = b"LOOM\x02\0\x02\x01a\x03a.b\0\x01\0\x02\x01\x01";
        failure(read(plain), plain.len(), "unexpected end");
        failure(read(&plain[..12]), 10, "string past end");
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
    fn a_page_says_its_root_the_number_of_its_nodes_and_what_they_set() {
        let mut input = b"LOOM\x01\0\x01\0\0\0\0\0\x03".to_vec();
        for _ in 0..2 {
            input.extend([5, 0, 1, 10, 0, 3, 5, 0]);
        }
        input.extend([0, 7, 0, 2, 0, 1, 2]);
        let table = result(read(&input));
        assert_eq!(&table[..8], &[1, 8, 0, 0, 0, 0, 2, 3]);
        assert_eq!(&table[8..], &[0, 0, 0, 0, 0, 0, 0, 0, 0, 1 | 1 << 5, 0, 1 << 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, u32::MAX, 8, 10, 11]);
    }

    #[test]
    fn a_negative_vector_budget_refuses_the_first_vector_and_only_a_vector() {
        let old = b"LOOM\x05\0\x01\0\0\0\0\0\0\x01\x05\0\0\0\0\0\0\x07\0";
        let page = b"LOOM\x06\0\x01\x01a\x01\x01\0\0\x01\0\0\0\0\0\x01\x05\0\0\0\0\0\0\x07\0";
        let svg = "<svg width='1' height='1' viewBox='0 0 1 1'/>";
        let square = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let mut picture = vec![0];
        for value in [1f32, 1., 0., 0., 1., 1.] {
            picture.extend(value.to_le_bytes());
        }
        picture.extend([0; 10]);
        for (prefix, image) in [(&page[..], &square), (&old[..], &picture)] {
            let empty = [prefix, &[0]].concat();
            let single = [prefix, &[1], image].concat();
            let two = [prefix, &[2], image, image].concat();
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
}
