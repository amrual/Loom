use loom_asset_values::document::{DOUBLE, INT, LIST, Limits, NO, NULL, RECORD, STRING, YES, read};
use loom_asset_values::{Limits as Known, Value, decode, json};
use std::fmt::Write;

const LIMITS: Limits = Limits { nodes: 1_000_000, depth: 48, unique_keys: false, is_strict: false };
const UNIQUE: Limits = Limits { unique_keys: true, ..LIMITS };
const STRICT: Limits = Limits { is_strict: true, ..LIMITS };

struct Packet<'a> {
    bytes: &'a [u8],
    shapes: Vec<Vec<&'a str>>,
}

impl<'a> Packet<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let mut packet = Packet { bytes, shapes: Vec::new() };
        let length = packet.count();
        let (values, shapes) = packet.bytes.split_at(length);
        packet.bytes = shapes;
        for _ in 0..packet.count() {
            let shape = (0..packet.count()).map(|_| packet.text()).collect();
            packet.shapes.push(shape);
        }
        assert!(packet.bytes.is_empty());
        packet.bytes = values;
        packet
    }

    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (first, rest) = self.bytes.split_first_chunk().unwrap();
        self.bytes = rest;
        *first
    }

    fn count(&mut self) -> usize {
        u32::from_le_bytes(self.take()) as usize
    }

    fn text(&mut self) -> &'a str {
        let count = self.count();
        let (text, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        str::from_utf8(text).unwrap()
    }

    fn value(&mut self, text: &mut String) {
        let [tag] = self.take();
        match tag {
            NULL => text.push_str("null"),
            NO => text.push_str("false"),
            YES => text.push_str("true"),
            INT => write!(text, "{}", i64::from_le_bytes(self.take())).unwrap(),
            DOUBLE => write!(text, "{:?}", f64::from_le_bytes(self.take())).unwrap(),
            STRING => write!(text, "{:?}", self.text()).unwrap(),
            LIST => {
                text.push('[');
                for index in 0..self.count() {
                    text.push_str(if index == 0 { "" } else { "," });
                    self.value(text);
                }
                text.push(']');
            }
            RECORD => {
                let shape = self.count();
                text.push('{');
                for index in 0..self.shapes[shape].len() {
                    text.push_str(if index == 0 { "" } else { "," });
                    write!(text, "{:?}:", self.shapes[shape][index]).unwrap();
                    self.value(text);
                }
                text.push('}');
            }
            _ => panic!("{tag}"),
        }
    }
}

fn spelled(text: &str, limits: Limits) -> Option<(String, usize)> {
    let bytes = read(text.as_bytes(), limits)?;
    let mut packet = Packet::new(&bytes);
    let mut spelling = String::new();
    packet.value(&mut spelling);
    assert!(packet.bytes.is_empty(), "{text}");
    Some((spelling, packet.shapes.len()))
}

fn check(text: &str, expected: impl Into<Option<&'static str>>) {
    let spelling = spelled(text, LIMITS).map(|(spelling, _)| spelling);
    assert_eq!(spelling.as_deref(), expected.into(), "{text}");
}

#[test]
fn every_kind_of_value_comes_back() {
    check(" [null, true,false ,\"\", \"abc\"] ", "[null,true,false,\"\",\"abc\"]");
    check("[0,-1,1.5,-0.0,2.50e1,1e3]", "[0,-1,1.5,0,25,1000]");
    check("\u{FEFF}{\"b\":1,\"a\":{\"b\":2}}", "{\"a\":{\"b\":2},\"b\":1}");
    check("[[],{},[{}],]", "[[],{},[{}]]");
    for number in [1 << 59, i64::MAX, i64::MIN] {
        assert_eq!(spelled(&number.to_string(), LIMITS), Some((number.to_string(), 0)));
    }
}

#[test]
fn whole_numbers_in_any_form_are_integers_while_they_fit() {
    for (text, expected) in [
        ("-0", "0"),
        ("42.000", "42"),
        ("-0.0e-5", "0"),
        ("1.0002e4", "10002"),
        ("9223372036854775807.0", "9223372036854775807"),
        ("-9.223372036854775808e18", "-9223372036854775808"),
        ("18446744073709551610e-1", "1844674407370955161"),
        ("-9223372036854775809", "-9.223372036854776e18"),
        ("9223372036854775808", "9.223372036854776e18"),
        ("18446744073709551616", "1.8446744073709552e19"),
        ("10e-3", "0.01"),
        ("1e-9", "1e-9"),
    ] {
        check(text, expected);
    }
}

#[test]
fn escapes_become_characters_in_keys_and_in_text() {
    check(r#"["\n\u00e9","x","\ud83d\ude00z"]"#, "[\"\\né\",\"x\",\"😀z\"]");
    check(r#"{"\u0062":"\\","a":1}"#, "{\"a\":1,\"b\":\"\\\\\"}");
    check(r#"[{"\t":1},{"\t":"\"q\""}]"#, "[{\"\\t\":1},{\"\\t\":\"\\\"q\\\"\"}]");
}

#[test]
fn damaged_documents_are_refused() {
    let damaged = [
        "",
        " ",
        "[",
        "[1",
        "[1 2]",
        "[,]",
        "{\"a\"}",
        "{\"a\":}",
        "{\"a\":1",
        "{a:1}",
        "{,}",
        "1 1",
        "\"",
        "\"\\x\"",
        "\"\\ud800\"",
        "\"\n\"",
        "01",
        "1.",
        "+1",
        "nul",
        "1e400",
        "-",
        "000",
        "-01",
        "01.2",
        "0.",
        "1.e2",
        "1.2e",
        "1e-",
        "-.5",
        "9223372036854775807e",
        "9223372036854775807.",
        "[0,,]",
        "[0]{}",
        "[\"]",
        "\"\\u12\"",
        "\"\\uDC00\"",
        "\"\\uD83D\\u0023\"",
        "\"\\uD83D\\n\"",
        "{\"a\":1 \"b\":2}",
    ];
    for text in damaged {
        check(text, None);
    }
    assert_eq!(read(b"\"\xFF\"", LIMITS), None);
}

#[test]
fn strict_refuses_trailing_commas_and_keeps_fractions() {
    for (text, strictly, loosely) in
        [("[1,]", None, "[1]"), ("{\"a\":1,}", None, "{\"a\":1}"), ("[1.0,1e2]", Some("[1.0,100.0]"), "[1,100]")]
    {
        assert_eq!(spelled(text, STRICT).map(|(text, _)| text).as_deref(), strictly);
        check(text, loosely);
    }
}

#[test]
fn values_and_depth_have_limits() {
    let reads = |text: &str, nodes, depth| spelled(text, Limits { nodes, depth, ..LIMITS }).is_some();
    assert!(reads("[1,{\"a\":2}]", 4, 2));
    assert!(!reads("[1,{\"a\":2}]", 3, 2));
    assert!(!reads("[1,{\"a\":2}]", 4, 1));
    for (depth, is_read) in [(48, true), (49, false)] {
        let text = "[".repeat(depth) + &"]".repeat(depth);
        assert_eq!(reads(&text, 100, 48), is_read);
    }
    assert!(reads("1", 1, 1) && reads("1", 2_000_000, 48));
    for (nodes, depth) in [(0, 1), (1, 0), (2_000_001, 1), (1, 49), (usize::MAX, 1), (1, usize::MAX)] {
        assert!(!reads("1", nodes, depth), "{nodes} {depth}");
    }
}

#[test]
fn the_deepest_document_fits_a_small_stack() {
    let nested = |levels: usize, parts: &[(&str, &str)]| {
        let used: Vec<_> = (0..levels).map(|level| parts[level % parts.len()]).collect();
        used.iter().map(|part| part.0).chain(["0"]).chain(used.iter().rev().map(|part| part.1)).collect::<String>()
    };
    let (list, record) = (("[1,", "]"), ("{\"a\":1,\"b\":", "}"));
    let reader = std::thread::Builder::new().stack_size(512 << 10).spawn(move || {
        for parts in [&[list][..], &[record], &[list, record]] {
            for limits in [LIMITS, STRICT] {
                let is_read = [48, 49, 100_000].map(|levels| read(nested(levels, parts).as_bytes(), limits).is_some());
                assert_eq!(is_read, [true, false, false]);
            }
        }
    });
    reader.unwrap().join().unwrap();
}

#[test]
fn a_row_with_other_keys_than_the_rows_above_keeps_its_own() {
    let start = r#"{"id":1,"tag":"a"},{"tag":"b","id":2}"#;
    let shown = r#"{"id":1,"tag":"a"},{"id":2,"tag":"b"}"#;
    for (row, expected, is_unique) in [
        (r#"{"tag":null,"\u0069d":3}"#, r#"{"id":3,"tag":null}"#, true),
        (r#"{"tag":"c"}"#, r#"{"tag":"c"}"#, true),
        (r#"{"id":4,"info":{"tag":true}}"#, r#"{"id":4,"info":{"tag":true}}"#, true),
        (r#"{"id":5,"tag":"d","other":[]}"#, r#"{"id":5,"other":[],"tag":"d"}"#, true),
        ("{}", "{}", true),
        ("null", "null", true),
        (r#"{"id":null,"\u0069d":3,"tag":4}"#, r#"{"id":null,"tag":4}"#, false),
        (r#"{"id":null,"new":4,"id":5}"#, r#"{"id":null,"new":4}"#, false),
        (r#"{"id":null,"new":4,"new":5}"#, r#"{"id":null,"new":4}"#, false),
        (r#"{"id":null,"tag":4,"id":5}"#, r#"{"id":null,"tag":4}"#, false),
    ] {
        let text = format!("[{start},{row}]");
        let expected = format!("[{shown},{expected}]");
        assert_eq!(spelled(&text, LIMITS).unwrap().0, expected);
        assert_eq!(spelled(&text, UNIQUE).map(|(text, _)| text), is_unique.then_some(expected));
    }
    for width in [1, 12, 13, 15, 16, 17, 63, 64, 65, 90] {
        let fields: Vec<_> = (0..width).map(|key| format!("\"k{}\":{key}", 100 + key)).collect();
        let row = format!("{{{}}}", fields.join(","));
        let backwards = format!("{{{}}}", fields.iter().rev().cloned().collect::<Vec<_>>().join(","));
        assert_eq!(spelled(&format!("[{row},{row},{backwards}]"), UNIQUE).unwrap().0, format!("[{row},{row},{row}]"));
        let repeated = format!("[{row},{row},{{{},{}]", fields[width - 1], &row[1..]);
        assert!(read(repeated.as_bytes(), UNIQUE).is_none() && read(repeated.as_bytes(), LIMITS).is_some());
    }
}

#[test]
fn a_repeated_key_keeps_its_first_value_and_spelling_or_is_refused() {
    for (row, expected) in [
        (r#"{"a":1,"b":{"a":2},"\u0061":3,"b":4,"c":5}"#, r#"{"a":1,"b":{"a":2},"c":5}"#),
        ("{\"\u{e9}\":1,\"\u{e9}[\":2,\"e\u{301}\":3}", "{\"\u{e9}\":1,\"\u{e9}[\":2}"),
        ("{\"e\u{301}\":[1],\"\u{e9}\":2}", "{\"e\u{301}\":[1]}"),
    ] {
        for count in 1..4 {
            let text = format!("[{}]", vec![row; count].join(","));
            let whole = format!("[{}]", vec![expected; count].join(",")).replace("e\u{301}", "e\\u{301}");
            assert_eq!(spelled(&text, LIMITS).unwrap().0, whole);
            assert!(read(text.as_bytes(), UNIQUE).is_none() && read(text.as_bytes(), STRICT).is_none());
        }
        assert!(read(expected.as_bytes(), UNIQUE).is_some() && read(expected.as_bytes(), STRICT).is_some());
    }
    let wide: String = (0..70).map(|key| format!("\"k{key}\":{key},")).collect();
    for (last, is_repeated) in [("k7", true), ("k69", true), ("z", false)] {
        let text = format!("{{{wide}\"{last}\":null}}");
        assert_eq!(spelled(&text, LIMITS).unwrap().0.contains("null"), !is_repeated);
        assert_eq!(read(text.as_bytes(), UNIQUE).is_none(), is_repeated);
    }
}

#[test]
fn records_with_the_same_keys_share_one_shape() {
    let record = |keys: std::ops::Range<usize>| {
        let members: Vec<_> = keys.map(|key| format!("\"{key:05}\":{key}")).collect();
        format!("{{{}}}", members.join(","))
    };
    let shapes = |rows: Vec<String>| {
        let text = format!("[{}]", rows.join(","));
        let (spelling, shapes) = spelled(&text, UNIQUE).unwrap();
        assert_eq!(spelling, text);
        shapes
    };
    assert_eq!(shapes(vec![record(0..64); 9]), 1);
    assert_eq!(shapes(vec![record(0..65); 9]), 9);
    assert_eq!(shapes(vec![record(0..64), record(0..90), record(0..64)]), 2);
    let siblings = |count| (0..count).flat_map(|key| [record(key..key + 1), record(key..key + 1)]).collect();
    assert_eq!(shapes(siblings(16)), 16);
    assert_eq!(shapes(siblings(18)), 20);
    let chains = |count| (0..count).flat_map(|first| vec![record(first * 100..first * 100 + 64); 2]).collect();
    assert_eq!(shapes(chains(15)), 15);
    assert_eq!(shapes(chains(16)), 17);
}

struct Random(u64);

impl Random {
    fn next(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    fn value(&mut self, depth: usize, text: &mut String) {
        const SCALARS: [&str; 9] =
            ["null", "true", "false", "0", "-17", "0.25", "\"\"", r#""a\n\"\u00e9""#, "\"Кофе\""];
        const KEYS: [&str; 12] =
            ["id", r"\u0069d", "name", "é", "e\u{301}", "é[", "e", "", "a10", "a2", "Tag", r"line\n"];
        match if depth == 0 { 0 } else { self.next(4) } {
            0 | 1 => text.push_str(SCALARS[self.next(SCALARS.len())]),
            2 => {
                text.push('[');
                for index in 0..self.next(6) {
                    text.push_str(if index == 0 { "" } else { " , " });
                    self.value(depth - 1, text);
                }
                text.push(']');
            }
            _ => {
                text.push('{');
                for index in 0..self.next(7) {
                    text.push_str(if index == 0 { "" } else { "," });
                    write!(text, "\"{}\" : ", KEYS[self.next(KEYS.len())]).unwrap();
                    self.value(depth - 1, text);
                }
                text.push('}');
            }
        }
    }
}

fn known(value: Value, text: &mut String) {
    match value {
        Value::Null => text.push_str("null"),
        Value::Bool(flag) => write!(text, "{flag}").unwrap(),
        Value::Int(number) => write!(text, "{number}").unwrap(),
        Value::Double(number) => write!(text, "{number:?}").unwrap(),
        Value::String(string) => write!(text, "{string:?}").unwrap(),
        Value::List(items) => {
            text.push('[');
            for (index, (_, item)) in items.enumerate() {
                text.push_str(if index == 0 { "" } else { "," });
                known(item, text);
            }
            text.push(']');
        }
        Value::Record(items) => {
            text.push('{');
            for (index, (key, item)) in items.enumerate() {
                write!(text, "{}{key:?}:", if index == 0 { "" } else { "," }).unwrap();
                known(item, text);
            }
            text.push('}');
        }
    }
}

#[test]
fn both_readers_of_the_crate_agree_on_random_documents() {
    let mut random = Random(0xD0C5);
    let mut refused = 0;
    for _ in 0..20_000 {
        let mut text = String::new();
        random.value(5, &mut text);
        for unique_keys in [false, true] {
            let ours = spelled(&text, Limits { unique_keys, nodes: 8192, depth: 24, is_strict: false });
            let theirs = json(text.as_bytes(), Known::JSON, false, unique_keys).map(|payload| {
                let mut spelling = String::new();
                known(decode(&payload, Known::JSON).unwrap().root(), &mut spelling);
                spelling
            });
            refused += usize::from(theirs.is_none());
            assert_eq!(ours.map(|(spelling, _)| spelling), theirs, "{text}");
        }
    }
    assert!((1_000..19_000).contains(&refused), "{refused}");
}

#[test]
fn a_cut_document_is_refused() {
    let text = r#"[{"id":1,"tag":"a\u00e9"},{"tag":[true,-1.5e3],"id":null},{"id":{"\n":0.5}}]"#;
    assert!(read(text.as_bytes(), STRICT).is_some());
    for count in 0..text.len() {
        assert_eq!(read(&text.as_bytes()[..count], LIMITS), None, "{count}");
    }
}

#[test]
fn numbers_at_the_edges_are_rounded_like_the_standard_library_does() {
    let edges = "-0.0 0e5 9007199254740991.0 9007199254740992.0 9007199254740993.0 9007199254740993e22 1e22 1e23 123e-22 123e-23 0.1 \
        1.7976931348623157e308 5e-324 1e-400 0.000000000000000001 0.0000000000000000001 123456789012345.67 9999999999999999999.9 \
        18446744073709551616.5 1.25e-3 -1.0E+3";
    let mut random = Random(13);
    let mut tokens: Vec<_> = edges.split_whitespace().map(String::from).collect();
    for _ in 0..2000 {
        let mut long = || (random.next(1 << 31) as u64) << 33 >> random.next(64) | random.next(1 << 31) as u64;
        let (whole, part) = (long(), long());
        tokens.push(format!("-{whole}.{part}"));
        tokens.push(format!("{whole}e{}", random.next(81) as i64 - 40));
        tokens.push(format!("{}.{}E+{}", whole % 1000, part % 100_000, random.next(31)));
    }
    for token in tokens {
        let expected = token.parse::<f64>().unwrap();
        assert_eq!(spelled(&token, STRICT).unwrap().0, format!("{expected:?}"), "{token}");
    }
    for count in [1, 63, 64, 65, 200, 60_000] {
        let text = format!("[{}]", vec!["0.5"; count].join(","));
        assert_eq!(spelled(&text, STRICT).unwrap().0, text);
    }
}

#[test]
fn short_numbers_are_read_like_the_standard_library_does() {
    let mut random = Random(7);
    let mut next = |limit: usize| random.next(limit);
    for _ in 0..200_000 {
        let (whole, part) = (next(1 << 31) >> next(31), next(1 << 31) >> next(31));
        let zeros = "0".repeat(next(12));
        let sign = ["", "-"][next(2)];
        let end = [String::new(), format!("e{}", next(60) as i64 - 30)];
        let text = format!("{sign}{whole}.{zeros}{part}{}", end[next(2)]);
        let packet = read(text.as_bytes(), STRICT).unwrap();
        let bits = text.parse::<f64>().unwrap().to_le_bytes();
        assert_eq!(packet, [&[9, 0, 0, 0, DOUBLE], &bits[..], &[0; 4]].concat(), "{text}");
    }
}

#[test]
fn swift_json_escapes_and_numeric_forms() {
    let text = concat!("\u{feff}", r#"[{"label":"Café \ud83d\udce8\n","id":9223372036854775807,"scaled":1.50e2,"fraction":0.125,"states":[true,null,false]}]"#);
    assert!(text.len() <= 1024);
    let limits = Limits { nodes: 32, depth: 24, ..UNIQUE };
    assert_eq!(
        spelled(text, limits).unwrap().0,
        r#"[{"fraction":0.125,"id":9223372036854775807,"label":"Café 📨\n","scaled":150,"states":[true,null,false]}]"#
    );
}

#[test]
fn swift_json_records_keep_their_own_keys() {
    let mut rows = Vec::new();
    let mut expected = Vec::new();
    for row in 0..600 {
        let key = format!("k{}", row % 41);
        let names = ["id", "tag", "info", &key, "état", "note"];
        let mut fields = Vec::new();
        let mut input = Vec::new();
        for slot in 0..names.len() {
            if (row * 7) >> slot & 1 != 0 {
                continue;
            }
            let name = names[(slot + row / 3) % names.len()];
            let spelling = if name == "info" && row % 2 == 0 { r"\u0069nfo" } else { name };
            if slot == 2 {
                let nested = format!(r#"{{"id":{row},"tag":null}}"#);
                input.push(format!(r#""{spelling}" : {nested}"#));
                fields.push(format!(r#""{name}":{nested}"#));
            } else {
                let number = row * 10 + slot;
                input.push(format!(r#""{spelling}":{number}"#));
                fields.push(format!(r#""{name}":{number}"#));
            }
        }
        fields.sort();
        rows.push(format!("{{{}}}", input.join(", ")));
        expected.push(format!("{{{}}}", fields.join(",")));
    }
    let text = format!("[{}]", rows.join(",\n"));
    let answer = format!("[{}]", expected.join(","));
    for (bytes, nodes, unique_keys) in [(65_536, 8_192, false), (1 << 20, 1 << 14, true)] {
        assert!(text.len() <= bytes);
        let limits = Limits { nodes, depth: 24, unique_keys, is_strict: false };
        assert_eq!(spelled(&text, limits).unwrap().0, answer);
    }
}

#[test]
fn swift_json_partial_match_preserves_unicode_spelling_and_nested_values() {
    let text = r#"[{"id":1,"\u00e9":0},{"id":2,"\u00e9":0},{"id":3,"e\u0301":{"n":1,"m":2},"extraTag":true}]"#;
    assert!(text.len() <= 512);
    let bytes = read(text.as_bytes(), Limits { nodes: 32, depth: 24, ..UNIQUE }).unwrap();
    let mut packet = Packet::new(&bytes);
    assert!(packet.shapes.iter().any(|keys| keys.contains(&"e\u{301}")));
    let mut value = String::new();
    packet.value(&mut value);
    assert_eq!(value, r#"[{"id":1,"é":0},{"id":2,"é":0},{"extraTag":true,"id":3,"e\u{301}":{"m":2,"n":1}}]"#);
}
