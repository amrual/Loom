use std::borrow::Cow;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use loom_strings::canonical;
use loom_wire_bytes::{decode_base64, sha256::digest};

use crate::builtins::fill;
use crate::vm::{COLLECTION_LIMIT, STRING_LIMIT, admitted, compare, equal};
use crate::{Builtin, Record, Value, date, json, limits, number, text};
use loom_regex as regex;

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

struct ByNumber<'a>(&'a Value);

impl PartialEq for ByNumber<'_> {
    fn eq(&self, other: &Self) -> bool {
        equal(self.0, other.0)
    }
}

impl Eq for ByNumber<'_> {}

impl Hash for ByNumber<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match exact_integer(self.0) {
            Some(integer) => Value::Int(integer).hash(state),
            None => hash_canonical(self.0, state),
        }
    }
}

struct BySharedShape<'a>(&'a Value);

impl PartialEq for BySharedShape<'_> {
    fn eq(&self, other: &Self) -> bool {
        equal(self.0, other.0)
    }
}

impl Eq for BySharedShape<'_> {}

impl Hash for BySharedShape<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        if let Value::Record(record) = self.0 {
            record.values().iter().for_each(|item| hash_canonical(item, state));
        } else {
            ByNumber(self.0).hash(state);
        }
    }
}

fn unique_by<'a, K: Eq + Hash>(items: &'a [Value], key: impl Fn(&'a Value) -> K) -> Value {
    let mut seen = HashSet::new();
    Value::list(items.iter().filter(|&item| seen.insert(key(item))).cloned().collect())
}

fn hash_canonical<H: Hasher>(value: &Value, state: &mut H) {
    match value {
        Value::String(text) => canonical(text).hash(state),
        Value::List(items) => {
            std::mem::discriminant(value).hash(state);
            items.len().hash(state);
            items.iter().for_each(|item| hash_canonical(item, state));
        }
        Value::Record(record) => {
            std::mem::discriminant(value).hash(state);
            record.len().hash(state);
            for (key, item) in record.iter() {
                canonical(key).hash(state);
                hash_canonical(item, state);
            }
        }
        value => value.hash(state),
    }
}

fn exact_integer(v: &Value) -> Option<i64> {
    match v {
        Value::Int(n) => Some(*n),
        Value::Double(d) => loom_numbers::exact(*d),
        _ => None,
    }
}

fn integer_bits(f: Builtin, args: &[Value]) -> Value {
    use Builtin::*;
    let [first, second] = args else { return Value::Null };
    let (Some(a), Some(b)) = (exact_integer(first), exact_integer(second)) else { return Value::Null };
    Value::Int(match f {
        BitAnd => a & b,
        BitOr => a | b,
        BitXor => a ^ b,
        ShiftLeft | ShiftRight => {
            let count = b.unsigned_abs().min(64) as u32;
            if (f == ShiftLeft) == (b >= 0) { a.checked_shl(count).unwrap_or(0) } else { a >> count.min(63) }
        }
        WrapMul => a.wrapping_mul(b),
        Hash32 => {
            let mut x = (a as u32).wrapping_mul(73_856_093) ^ (b as u32).wrapping_mul(19_349_663);
            x ^= x >> 13;
            x = x.wrapping_mul(0x5bd1_e995);
            i64::from(x ^ (x >> 15))
        }
        _ => return Value::Null,
    })
}

pub fn call(f: Builtin, args: &[Value]) -> Value {
    use Builtin::*;
    let null = Value::Null;
    let first = args.first().unwrap_or(&null);
    let second = args.get(1).unwrap_or(&null);
    match f {
        BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | WrapMul | Hash32 => integer_bits(f, args),
        Log => {
            let Some(n) = first.as_double().filter(|v| *v > 0.0) else { return Value::Null };
            if args.len() <= 1 {
                return Value::Double(n.ln());
            }
            let result = match second.as_double() {
                Some(2.0) => n.log2(),
                Some(10.0) => n.log10(),
                Some(base) if base > 0.0 && base != 1.0 => n.ln() / base.ln(),
                _ => return Value::Null,
            };
            if result.is_finite() { Value::Double(result) } else { Value::Null }
        }
        JsonParse => first.as_str().and_then(json::parse).unwrap_or_default(),
        JsonEncode => json::encode(first).map(|s| Value::string(&s)).unwrap_or_default(),
        JsonDecode => {
            let Some(value) = first.as_str().and_then(json::parse) else { return Value::Null };
            if json::matches(&value, second, json::DEPTH_LIMIT as isize) { value } else { Value::Null }
        }
        DateParse => first.as_str().map(date::parse).unwrap_or_default(),
        DateFormat | DateDayRange => {
            let Some(seconds) = date::instant(first) else { return Value::Null };
            if !second.is_null() {
                return Value::Null;
            }
            if f == DateFormat { date::format_utc(seconds) } else { date::day_range_utc(seconds) }
        }
        Unique => {
            let Some(items) = first.as_list() else { return Value::Null };
            if crate::vm::consumed(first) > limits::VALUE_NODES {
                return Value::Null;
            }
            let same_shape = if let Some(Value::Record(first)) = items.first() {
                items.iter().all(|item| matches!(item, Value::Record(record) if std::rc::Rc::ptr_eq(first.shape(), record.shape())))
            } else {
                false
            };
            if same_shape { unique_by(items, BySharedShape) } else { unique_by(items, ByNumber) }
        }
        Zip => {
            let (Some(left), Some(right)) = (first.as_list(), second.as_list()) else { return Value::Null };
            if left.len() > COLLECTION_LIMIT || right.len() > COLLECTION_LIMIT {
                return Value::Null;
            }
            admitted(Value::list(
                left.iter().zip(right).map(|(a, b)| Value::list(vec![a.clone(), b.clone()])).collect(),
            ))
        }
        Chunk => {
            let Some(items) = first.as_list() else { return Value::Null };
            let Some(size) = second.as_int().filter(|&s| s > 0) else { return Value::Null };
            if items.len() > COLLECTION_LIMIT {
                return Value::Null;
            }
            let size = size as u64;
            let step = size.min(COLLECTION_LIMIT as u64) as usize;
            let chunks = (0..items.len())
                .step_by(step)
                .map(|start| {
                    let length = (size as usize).min(items.len() - start);
                    Value::list(items[start..start + length].to_vec())
                })
                .collect();
            admitted(Value::list(chunks))
        }
        Split => split(first, second),
        Replace => replace(args, first, second),
        StartsWith | EndsWith => {
            let (Some(text), Some(part)) = (first.as_str(), second.as_str()) else { return Value::Null };
            Value::Bool(if f == StartsWith { has_prefix(text, part) } else { has_suffix(text, part) })
        }
        Format => {
            let Some(template) = first.as_str() else { return Value::Null };
            let values: Vec<String> = args[1..].iter().map(Value::text).collect();
            fill(template, &values).map(|s| Value::string(&s)).unwrap_or_default()
        }
        Clamp => {
            if args.len() != 3 {
                return Value::Null;
            }
            let (Some(low), Some(high), Some(bounds)) =
                (compare(first, second), compare(first, &args[2]), compare(second, &args[2]))
            else {
                return Value::Null;
            };
            if bounds.is_gt() {
                return Value::Null;
            }
            if low.is_lt() {
                second.clone()
            } else if high.is_gt() {
                args[2].clone()
            } else {
                first.clone()
            }
        }
        RegexMatches => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            regex::matches(text, pattern).map(Value::Bool).unwrap_or_default()
        }
        RegexExtract => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            let group = if args.len() > 2 { args[2].as_int().unwrap_or(0) } else { 0 };
            regex::extract(text, pattern, group).map(Value::string).unwrap_or_default()
        }
        RegexFindAll => {
            let (Some(text), Some(pattern)) = (first.as_str(), second.as_str()) else { return Value::Null };
            let limit = if args.len() > 2 { args[2].as_int().unwrap_or(32) } else { 32 };
            let group = if args.len() > 3 { args[3].as_int().unwrap_or(0) } else { 0 };
            regex::find_all(text, pattern, limit, group)
                .map(|items| Value::list(items.iter().map(|s| Value::string(s)).collect()))
                .unwrap_or_default()
        }
        ParseInt => match first {
            Value::Int(n) => Value::Int(*n),
            Value::Double(d) => loom_numbers::exact(d.trunc()).map(Value::Int).unwrap_or_default(),
            Value::String(s) => {
                numeric_text(s, 32).and_then(|t| t.parse::<i64>().ok()).map(Value::Int).unwrap_or_default()
            }
            _ => Value::Null,
        },
        ParseDouble => match first {
            Value::Int(n) => Value::Double(*n as f64),
            Value::Double(d) if d.is_finite() => Value::Double(*d),
            Value::String(s) => numeric_text(s, 64)
                .and_then(number::parse_double)
                .filter(|d| d.is_finite())
                .map(Value::Double)
                .unwrap_or_default(),
            _ => Value::Null,
        },
        IndexOf => {
            let start = if args.len() > 2 { args[2].as_int().unwrap_or(0).max(0) } else { 0 } as usize;
            match first {
                Value::List(items) => Value::Int(
                    items.iter().enumerate().skip(start).find(|(_, v)| equal(v, second)).map_or(-1, |(i, _)| i as i64),
                ),
                Value::String(text) => {
                    let Some(part) = second.as_str() else { return Value::Null };
                    if text.len() > STRING_LIMIT || part.len() > STRING_LIMIT {
                        return Value::Null;
                    }
                    Value::Int(character_index(part, text, start))
                }
                _ => Value::Null,
            }
        }
        RemoveAt => {
            let Value::List(items) = first else { return first.clone() };
            match second.as_int() {
                Some(i) if i >= 0 && (i as usize) < items.len() => {
                    let mut items = items.to_vec();
                    items.remove(i as usize);
                    Value::list(items)
                }
                _ => first.clone(),
            }
        }
        MoveAt => {
            let Value::List(items) = first else { return first.clone() };
            let len = items.len() as i64;
            match (second.as_int(), args.get(2).and_then(Value::as_int)) {
                (Some(from), Some(to)) if (0..len).contains(&from) && (0..len).contains(&to) && from != to => {
                    let mut items = items.to_vec();
                    let (from, to) = (from as usize, to as usize);
                    if from < to {
                        items[from..=to].rotate_left(1);
                    } else {
                        items[to..=from].rotate_right(1);
                    }
                    Value::list(items)
                }
                _ => first.clone(),
            }
        }
        MergeRecord => merge_record(args, first, second),
        Sha256 | Uuid => {
            let Some(text) = first.as_str().filter(|t| t.len() <= STRING_LIMIT) else { return Value::Null };
            let mut digest = digest(text.as_bytes());
            if f == Sha256 {
                return Value::string(&hexadecimal(&digest));
            }
            digest[6] = (digest[6] & 0x0f) | 0x80;
            digest[8] = (digest[8] & 0x3f) | 0x80;
            Value::string(&formatted_uuid(&digest))
        }
        Base64 => {
            let Some(text) = first.as_str().filter(|t| t.len() <= (STRING_LIMIT / 4) * 3) else { return Value::Null };
            Value::string(&base64_encode(text.as_bytes()))
        }
        Base64Decode => {
            let Some(text) = first.as_str().filter(|t| t.len() <= STRING_LIMIT) else { return Value::Null };
            decode_base64(text.as_bytes())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .map(|s| Value::string(&s))
                .unwrap_or_default()
        }
        L10nPlural => {
            let (Some(key), Some(count)) = (first.as_str(), second.as_int()) else { return Value::Null };
            let mut values = vec![Value::Int(count).text()];
            values.extend(args[2..].iter().map(Value::text));
            fill(key, &values).map(|s| Value::string(&s)).unwrap_or_default()
        }
        _ => Value::Null,
    }
}

fn split(first: &Value, second: &Value) -> Value {
    let (Some(text), Some(separator)) = (first.as_str(), second.as_str()) else { return Value::Null };
    if separator.is_empty() || text.len() > STRING_LIMIT || separator.len() > STRING_LIMIT {
        return Value::Null;
    }
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(separator) {
        if parts.len() >= COLLECTION_LIMIT - 1 {
            return Value::Null;
        }
        parts.push(Value::string(&rest[..at]));
        rest = &rest[at + separator.len()..];
    }
    if parts.is_empty() {
        return Value::list(vec![first.clone()]);
    }
    parts.push(Value::string(rest));
    Value::list(parts)
}

fn replace(args: &[Value], first: &Value, second: &Value) -> Value {
    let (Some(text), Some(needle)) = (first.as_str(), second.as_str()) else { return Value::Null };
    let Some(replacement) = (args.len() == 3).then(|| args[2].as_str()).flatten() else { return Value::Null };
    if text.len() > STRING_LIMIT || needle.len() > STRING_LIMIT || replacement.len() > STRING_LIMIT {
        return Value::Null;
    }
    if needle.is_empty() || !text.contains(needle) {
        return first.clone();
    }
    text::scratch(|out| {
        let mut rest = text;
        while let Some(at) = rest.find(needle) {
            if out.len() + at + replacement.len() > STRING_LIMIT {
                return Value::Null;
            }
            out.push_str(&rest[..at]);
            out.push_str(replacement);
            rest = &rest[at + needle.len()..];
        }
        if out.len() + rest.len() > STRING_LIMIT {
            return Value::Null;
        }
        out.push_str(rest);
        Value::string(out)
    })
}

fn boundaries(text: &str) -> Vec<usize> {
    text::clusters(text).into_iter().map(|(start, _)| start as usize).chain([text.len()]).collect()
}

pub(crate) fn has_part(text: &str, part: &str) -> bool {
    let found = text::find(text, part);
    if let Some(at) = found
        && text::surely_splits(text, at)
        && text::surely_splits(text, at + part.len())
    {
        return true;
    }
    let (text, part) = (canonical(text), canonical(part));
    if found.is_none() && matches!((&text, &part), (Cow::Borrowed(_), Cow::Borrowed(_))) {
        return false;
    }
    text.contains(&*part) && character_index(&part, &text, 0) >= 0
}

fn has_prefix(text: &str, part: &str) -> bool {
    let (text, part) = (&*canonical(text), &*canonical(part));
    text.starts_with(part) && boundaries(text).contains(&part.len())
}

fn has_suffix(text: &str, part: &str) -> bool {
    let (text, part) = (&*canonical(text), &*canonical(part));
    text.ends_with(part) && (part.is_empty() || boundaries(text).contains(&(text.len() - part.len())))
}

fn numeric_text(text: &str, limit: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    if let (Some(first), Some(last)) = (bytes.first(), bytes.last())
        && (33..=126).contains(first)
        && (33..=126).contains(last)
    {
        return (bytes.len() <= limit).then_some(text);
    }
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}');
    (!trimmed.is_empty() && trimmed.len() <= limit).then_some(trimmed)
}

fn character_index(part: &str, text: &str, start: usize) -> i64 {
    let independent = |b: u8| b < 128 && b != b'\r';
    if part.bytes().all(independent) && text.bytes().all(independent) {
        if start > text.len() {
            return -1;
        }
        return pattern_index(part.as_bytes(), &text.as_bytes()[start..], start);
    }
    let (text, part) = (&*canonical(text), &*canonical(part));
    let clusters: Vec<&str> = text::clusters(text).into_iter().map(|(s, e)| &text[s as usize..e as usize]).collect();
    if start > clusters.len() {
        return -1;
    }
    let needle: Vec<&str> = text::clusters(part).into_iter().map(|(s, e)| &part[s as usize..e as usize]).collect();
    pattern_index(&needle, &clusters[start..], start)
}

fn pattern_index<T: PartialEq>(needle: &[T], text: &[T], start: usize) -> i64 {
    if needle.is_empty() {
        return start as i64;
    }
    let mut failure = vec![0; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[i] != needle[k] {
            k = failure[k - 1];
        }
        if needle[i] == needle[k] {
            k += 1;
        }
        failure[i] = k;
    }
    let mut matched = 0;
    for (offset, element) in text.iter().enumerate() {
        while matched > 0 && *element != needle[matched] {
            matched = failure[matched - 1];
        }
        if *element == needle[matched] {
            matched += 1;
        }
        if matched == needle.len() {
            return (start + offset + 1 - needle.len()) as i64;
        }
    }
    -1
}

fn merge_record(args: &[Value], first: &Value, second: &Value) -> Value {
    const FIELD_LIMIT: usize = 256;
    if args.len() == 2
        && let (Value::Record(base), Value::Record(patch)) = (first, second)
        && base.len() <= FIELD_LIMIT
    {
        if std::rc::Rc::ptr_eq(base.shape(), patch.shape()) {
            return admitted(second.clone());
        }
        if patch.len() <= base.len() {
            let indices: Vec<usize> = patch.shape().keys().iter().map_while(|key| base.shape().index_of(key)).collect();
            if indices.len() == patch.len() {
                let mut values = base.values().to_vec();
                for (index, replacement) in indices.into_iter().zip(patch.values()) {
                    values[index] = replacement.clone();
                }
                return admitted(Value::Record(Record::new(base.shape().clone(), values)));
            }
        }
    }
    let mut merged: Vec<(std::rc::Rc<str>, Value)> = Vec::new();
    for arg in args {
        match arg {
            Value::Null => continue,
            Value::Record(r) => {
                for (k, v) in r.iter() {
                    if let Some(entry) = merged.iter_mut().find(|(key, _)| loom_strings::equal(key, k)) {
                        entry.1 = v.clone();
                    } else {
                        if merged.len() >= FIELD_LIMIT {
                            return Value::Null;
                        }
                        merged.push((k.clone(), v.clone()));
                    }
                }
            }
            _ => return Value::Null,
        }
    }
    admitted(Value::Record(Record::from_pairs(merged)))
}

fn hexadecimal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn formatted_uuid(digest: &[u8]) -> String {
    let mut out = String::with_capacity(36);
    for (index, byte) in digest[..16].iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(HEX_DIGITS[usize::from(byte >> 4)] as char);
        out.push(HEX_DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let bits = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[(bits >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn base64_decode(source: &str) -> Option<Vec<u8>> {
    let count = source.len();
    if !count.is_multiple_of(4) {
        return None;
    }
    let mut output = Vec::with_capacity(count / 4 * 3);
    let (mut bits, mut position, mut padding) = (0u32, 0usize, 0);
    for byte in source.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a') + 26,
            b'0'..=b'9' => u32::from(byte - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                if position + 2 < count {
                    return None;
                }
                padding += 1;
                0
            }
            _ => return None,
        };
        if padding != 0 && byte != b'=' {
            return None;
        }
        bits = (bits << 6) | digit;
        position += 1;
        if position.is_multiple_of(4) {
            output.push((bits >> 16) as u8);
            if padding < 2 {
                output.push((bits >> 8) as u8);
            }
            if padding == 0 {
                output.push(bits as u8);
            }
            bits = 0;
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: Builtin, args: &[Value]) -> Value {
        crate::builtins::call(f, args)
    }

    fn s(text: &str) -> Value {
        Value::string(text)
    }

    #[test]
    fn hashes_and_encodings() {
        assert_eq!(
            run(Builtin::Sha256, &[s("abc")]),
            s("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(run(Builtin::Uuid, &[s("abc")]), s("ba7816bf-8f01-8fea-8141-40de5dae2223"));
        assert_eq!(run(Builtin::Base64, &[s("hello!?")]), s("aGVsbG8hPw=="));
        assert_eq!(run(Builtin::Base64Decode, &[s("aGVsbG8hPw==")]), s("hello!?"));
        assert_eq!(run(Builtin::Base64Decode, &[s("aGVsb=8h")]), Value::Null);
    }

    #[test]
    fn regular_expressions() {
        assert_eq!(run(Builtin::RegexMatches, &[s("abc123"), s("^[a-z]+\\d+$")]), Value::Bool(true));
        assert_eq!(run(Builtin::RegexMatches, &[s("abc"), s("a{2}")]), Value::Bool(false));
        assert_eq!(run(Builtin::RegexMatches, &[s("aaa"), s("a{2}")]), Value::Bool(true));
        assert_eq!(run(Builtin::RegexMatches, &[s("abc"), s("a{2,1}")]), Value::Null);
        assert_eq!(run(Builtin::RegexExtract, &[s("key=value; k2=v2"), s("(\\w+)=(\\w+)"), Value::Int(2)]), s("value"));
        let all = run(Builtin::RegexFindAll, &[s("a1 b22 c333"), s("\\d+")]);
        assert_eq!(all, Value::list(vec![s("1"), s("22"), s("333")]));
        assert_eq!(run(Builtin::RegexFindAll, &[s("aaa"), s("a*")]), Value::list(vec![s("aaa"), s("")]));
    }

    #[test]
    fn text_and_lists() {
        assert_eq!(run(Builtin::Split, &[s("a,b,,c"), s(",")]), Value::list(vec![s("a"), s("b"), s(""), s("c")]));
        assert_eq!(run(Builtin::Replace, &[s("a-b-c"), s("-"), s("+")]), s("a+b+c"));
        assert_eq!(run(Builtin::StartsWith, &[s("e\u{301}x"), s("e")]), Value::Bool(false));
        assert_eq!(run(Builtin::IndexOf, &[s("hello"), s("l")]), Value::Int(2));
        assert_eq!(run(Builtin::ParseInt, &[s(" 42 ")]), Value::Int(42));
        assert_eq!(run(Builtin::ParseDouble, &[s("1e3")]), Value::Double(1000.0));
        assert_eq!(
            run(Builtin::Unique, &[Value::list(vec![Value::Int(1), Value::Double(1.0), Value::Int(2)])]),
            Value::list(vec![Value::Int(1), Value::Int(2)])
        );
        assert_eq!(run(Builtin::Clamp, &[Value::Int(9), Value::Int(0), Value::Int(5)]), Value::Int(5));
        assert_eq!(run(Builtin::Format, &[s("{0} and %@"), s("a"), s("b")]), s("a and a"));
    }

    fn unique_hash(value: &Value) -> u64 {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        ByNumber(value).hash(&mut state);
        state.finish()
    }

    #[test]
    fn unique_hash_includes_record_keys_and_structure() {
        let records = (0..1000)
            .map(|index| Value::Record(Record::from_pairs([(format!("key{index}").into(), Value::Int(0))])))
            .collect::<Vec<_>>();
        let hashes = records.iter().map(unique_hash).collect::<HashSet<_>>();
        assert_eq!(hashes.len(), records.len());
        let nested = Value::list(vec![Value::list(vec![Value::Int(1)]), Value::list(vec![Value::Int(2)])]);
        let flat = Value::list(vec![Value::Int(1), Value::Int(2)]);
        assert_ne!(unique_hash(&nested), unique_hash(&flat));
        assert_eq!(run(Builtin::Unique, &[Value::list(records.clone())]), Value::list(records));
    }

    #[test]
    fn unique_preserves_shared_shape_order_and_nested_keys() {
        let wrap = |key: &str| Value::Record(Record::from_pairs([("outer".into(), Value::Record(Record::from_pairs([(key.into(), Value::Int(1))])))]));
        let a = wrap("a");
        let b = wrap("b");
        assert_eq!(
            run(Builtin::Unique, &[Value::list(vec![a.clone(), b.clone(), a.clone()])]),
            Value::list(vec![a, b])
        );
    }

    #[test]
    fn unique_hash_preserves_canonical_record_equality() {
        let a = Value::Record(Record::from_pairs([("é".into(), Value::list(vec![s("é")]))]));
        let b = Value::Record(Record::from_pairs([("e\u{301}".into(), Value::list(vec![s("e\u{301}")]))]));
        assert!(equal(&a, &b));
        assert_eq!(unique_hash(&a), unique_hash(&b));
        assert_eq!(run(Builtin::Unique, &[Value::list(vec![a.clone(), b])]), Value::list(vec![a]));
        assert_eq!(unique_hash(&Value::Int(1)), unique_hash(&Value::Double(1.0)));
        assert_eq!(unique_hash(&Value::Double(-0.0)), unique_hash(&Value::Double(0.0)));
    }

    #[test]
    fn base64_refuses_left_over_bits() {
        assert_eq!(run(Builtin::Base64Decode, &[s("QQ==")]), s("A"));
        for text in ["QR==", "QUJ=", "QQ=", "Q===", "QQ==QQ==", "Q-=="] {
            assert_eq!(run(Builtin::Base64Decode, &[s(text)]), Value::Null, "{text}");
        }
    }

    #[test]
    fn json_round_trip() {
        let value = run(Builtin::JsonParse, &[s(r#"{"b":[1,2.5,"x/y"],"a":null}"#)]);
        assert_eq!(run(Builtin::JsonEncode, &[value]), s(r#"{"a":null,"b":[1,2.5,"x\/y"]}"#));
    }
}
