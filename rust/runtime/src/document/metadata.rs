use super::*;
use crate::{binary::ReadLimits, session::Input};

#[derive(Default)]
struct Writer {
    names: Vec<u8>,
    count: u32,
    value: Vec<u8>,
}

impl Writer {
    fn text(&mut self, text: &str) {
        put(&mut self.names, text.len() as u64);
        self.names.extend_from_slice(text.as_bytes());
        put(&mut self.value, self.count.into());
        self.count += 1;
    }

    fn value(&mut self, value: &Input<'_>) {
        match *value {
            Input::Null | Input::Rows(_) => self.value.push(0),
            Input::Bool(is_true) => self.value.push(1 + u8::from(is_true)),
            Input::Int(number) => {
                self.value.push(3);
                put(&mut self.value, (number << 1 ^ number >> 63) as u64);
            }
            Input::Double(number) => {
                self.value.push(4);
                self.value.extend_from_slice(&number.to_le_bytes());
            }
            Input::Text(text) => {
                self.value.push(5);
                self.text(text);
            }
            Input::List(items) => {
                self.value.push(6);
                put(&mut self.value, items.len() as u64);
                items.iter().for_each(|item| self.value(item));
            }
            Input::Record(fields) => {
                self.value.push(7);
                put(&mut self.value, fields.len() as u64);
                for (name, value) in fields {
                    self.text(name);
                    self.value(value);
                }
            }
        }
    }
}

fn put(out: &mut Vec<u8>, mut number: u64) {
    while number > 127 {
        out.push(number as u8 | 128);
        number >>= 7;
    }
    out.push(number as u8);
}

pub fn with_facts(bytes: &[u8], limits: ReadLimits, vectors: VectorLimits, title: &str, metadata: &Input<'_>) -> Result<Vec<u8>> {
    let prefix = BinaryPrefix::read(bytes, limits)?;
    let names = prefix.end();
    let (_, places) = decode_body(prefix, vectors, false)?;
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    let absent = |since| if version < since { &[0][..] } else { &[] };
    let mut at = Cursor { input: bytes, position: 6 };
    let mut writer = Writer { count: at.uint(u32::MAX)?, ..Writer::default() };
    let strings = &bytes[at.position..names];
    at.position = places.tables;
    at.uint(u32::MAX)?;
    writer.text(title);
    let title = std::mem::take(&mut writer.value);
    writer.value(metadata);
    let mut out = [b"LOOM".as_slice(), &version.max(4).to_le_bytes()].concat();
    put(&mut out, writer.count.into());
    for part in [
        strings, &writer.names, &bytes[names..places.tables], &title, &bytes[at.position..places.expressions.start], absent(2),
        &bytes[places.expressions.start..places.metadata.start], absent(3), absent(4), &writer.value, &bytes[places.metadata.end..],
    ] {
        out.extend_from_slice(part);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: Input<'_> = Input::Record(&[
        ("z", Input::List(&[Input::Int(-3), Input::Double(0.5), Input::Null])),
        ("own", Input::Record(&[("name", Input::Text("\u{e9}")), ("on", Input::Bool(true))])),
    ]);

    fn edited(bytes: &[u8]) -> Result<Vec<u8>> {
        with_facts(bytes, DecodeProfile::Bundled.into(), VectorLimits::APP, "News", &METADATA)
    }

    fn takes_both_and_keeps_everything_else(bytes: &[u8]) {
        let changed = edited(bytes).unwrap();
        let [before, after] = [bytes, &changed].map(|bytes| decode_with_trust(bytes, Trust::User).unwrap());
        assert_eq!(after.constants.string(after.title), Some("News"));
        let fields = |value| {
            let Value::Record(record) = value else { panic!("{value:?}") };
            let (keys, values) = after.constants.record(record).unwrap();
            (keys.iter().map(|&key| after.constants.string(key).unwrap()).collect::<Vec<_>>(), values)
        };
        let (keys, values) = fields(after.meta.unwrap());
        assert_eq!(keys, ["own", "z"]);
        let Value::List(items) = values[1] else { panic!("{values:?}") };
        assert_eq!(after.constants.list(items).unwrap(), [Value::Int(-3), Value::Double(0.5), Value::Null]);
        let (keys, values) = fields(values[0]);
        assert_eq!((keys, values[1]), (vec!["name", "on"], Value::Bool(true)));
        let Value::String(name) = values[0] else { panic!("{values:?}") };
        assert_eq!(after.constants.string(name), Some("\u{e9}"));
        let rest = |page: &Document<'_>| format!("{:?} {:?} {:?} {:?} {:?}", page.tree, page.program, page.handlers, page.slots, page.functions);
        assert_eq!(rest(&before), rest(&after));
        assert!(edited(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_page_takes_another_title_and_other_metadata_and_keeps_everything_else() {
        let hex = include_str!("../../tests/fixtures/nested-lists.txt").trim();
        takes_both_and_keeps_everything_else(&(0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect::<Vec<_>>());
    }

    #[test]
    fn a_page_of_a_version_without_metadata_takes_it_too() {
        for version in 1..=4 {
            let mut page = b"LOOM\0\0\x03\x01a\x01n\x03a.b\0\x01\x01\x03\x0a".to_vec();
            page[4] = version;
            page.extend_from_slice(if version > 1 { &[1, 2][..] } else { &[] });
            page.extend([1, 1, 1, 0, 0, 1, 3, 0, 1, 0, 1, 0, 0, 0]);
            page.extend_from_slice([&[][..], &[0], &[0, 0, 7, 0]][usize::from(version.saturating_sub(2))]);
            assert_eq!(decode(&page, DecodeProfile::Standard).unwrap().meta.is_some(), version == 4);
            takes_both_and_keeps_everything_else(&page);
        }
    }
}
