use super::canonical::Forms;
use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, Error, Result, STRING_BYTES, Values};
use loom_wire_bytes::json::{Number, NumberMode, Scanner, ValueStart};
use std::collections::BTreeMap;

fn digest(source: &[u8], uuid: bool) -> std::string::String {
    let mut digest = loom_wire_bytes::sha256::digest(source);
    let len = if uuid {
        digest[6] = (digest[6] & 15) | 128;
        digest[8] = (digest[8] & 63) | 128;
        16
    } else {
        32
    };
    let hex = b"0123456789abcdef";
    let mut out = std::string::String::with_capacity(if uuid { 36 } else { 64 });
    for (i, b) in digest[..len].iter().copied().enumerate() {
        if uuid && matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(hex[(b >> 4) as usize] as char);
        out.push(hex[(b & 15) as usize] as char);
    }
    out
}
fn base64(bytes: &[u8]) -> std::string::String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = std::string::String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let a = part[0];
        let b = part.get(1).copied().unwrap_or(0);
        let c = part.get(2).copied().unwrap_or(0);
        out.push(alphabet[(a >> 2) as usize] as char);
        out.push(alphabet[((a & 3) << 4 | b >> 4) as usize] as char);
        out.push(if part.len() > 1 {
            alphabet[((b & 15) << 2 | c >> 6) as usize] as char
        } else {
            '='
        });
        out.push(if part.len() > 2 {
            alphabet[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn read(
    scanner: &mut Scanner<'_>,
    c: &Constants<'_>,
    arena: &mut Arena,
    left: &mut usize,
    depth: usize,
    forms: &Forms,
) -> Result<Option<Value>> {
    if *left == 0 {
        return Ok(None);
    }
    *left -= 1;
    let Some(token) = scanner.read_value_start(depth != 0, NumberMode::ExactIntegers, false) else {
        return Ok(None);
    };
    Ok(Some(match token {
        ValueStart::Null => Null,
        ValueStart::Bool(b) => Bool(b),
        ValueStart::Number(Number::Int(i)) => Int(i),
        ValueStart::Number(Number::Double(f)) => Double(f),
        ValueStart::String(s) => arena.push_text(&s)?,
        ValueStart::Array => {
            let mut items = Vec::new();
            if !scanner.take(b']') {
                loop {
                    let Some(v) = read(scanner, c, arena, left, depth - 1, forms)? else {
                        return Ok(None);
                    };
                    items.push(v);
                    match scanner.take_container_end(b']', true) {
                        Some(true) => break,
                        Some(false) => (),
                        None => return Ok(None),
                    }
                }
            }
            arena.list(&items)?
        }
        ValueStart::Object => {
            let mut fields = BTreeMap::new();
            if !scanner.take(b'}') {
                loop {
                    let Some(name) = scanner.read_string(false) else {
                        return Ok(None);
                    };
                    if !scanner.take_member_separator() {
                        return Ok(None);
                    }
                    let Some(value) = read(scanner, c, arena, left, depth - 1, forms)? else {
                        return Ok(None);
                    };
                    if name.is_ascii() {
                        fields.entry(name).or_insert((None, value));
                    } else {
                        let key = forms.spelling(&name);
                        if key == name {
                            fields.entry(name).or_insert((None, value));
                        } else {
                            fields
                                .entry(key.into_owned().into())
                                .or_insert((Some(name), value));
                        }
                    }
                    match scanner.take_container_end(b'}', true) {
                        Some(true) => break,
                        Some(false) => (),
                        None => return Ok(None),
                    }
                }
            }
            let (mut keys, mut values) = (
                Vec::with_capacity(fields.len()),
                Vec::with_capacity(fields.len()),
            );
            for (name, (original, value)) in fields {
                let String(id) = arena.push_text(&original.unwrap_or(name))? else {
                    return Err(Error::InvalidReference);
                };
                keys.push(id);
                values.push(value);
            }
            arena.record_ordered(c, &keys, &values)?
        }
    }))
}

fn matches(
    v: Values<'_>,
    value: Value,
    s: Values<'_>,
    schema: Value,
    depth: i32,
    forms: &Forms,
) -> Result<bool> {
    if depth < 0 {
        return Ok(false);
    }
    if let String(id) = schema {
        return Ok(match (s.string(id)?, value) {
            ("any" | "value", _)
            | ("int" | "double" | "number", Int(_))
            | ("double" | "number", Double(_))
            | ("string", String(_))
            | ("bool", Bool(_))
            | ("record", Record(_)) => true,
            ("date", Record(r)) if v.record(r)?.0.len() == 1 => {
                let secs = v.lookup(value, "seconds")?;
                matches!(secs, Int(_) | Double(_))
                    && v.double(secs)
                        .is_some_and(|d| (-62_135_596_800.0..=253_402_300_799.999).contains(&d))
            }
            _ => false,
        });
    }
    let List(parts) = schema else {
        return Ok(false);
    };
    let [String(kind), member] = s.list(parts)? else {
        return Ok(false);
    };
    Ok(match s.string(*kind)? {
        "optional" => value == Null || matches(v, value, s, *member, depth - 1, forms)?,
        "list" | "dictionary" => {
            let items = match (s.string(*kind)?, value) {
                ("list", List(r)) => v.list(r)?,
                ("dictionary", Record(r)) => v.record(r)?.1,
                _ => return Ok(false),
            };
            for &item in items {
                if !matches(v, item, s, *member, depth - 1, forms)? {
                    return Ok(false);
                }
            }
            true
        }
        "record" => {
            let (Record(def), Record(actual)) = (*member, value) else {
                return Ok(false);
            };
            let (keys, types) = s.record(def)?;
            let (names, values) = v.record(actual)?;
            let mut order: Option<Vec<usize>> = None;
            let mut has_non_ascii = false;
            for &key in keys {
                if !s.string(key)?.is_ascii() {
                    has_non_ascii = true;
                    break;
                }
            }
            if has_non_ascii {
                let mut spelled = Vec::with_capacity(keys.len());
                for &key in keys {
                    spelled.push(forms.spelling(s.string(key)?));
                }
                if spelled.windows(2).any(|pair| pair[0] > pair[1]) {
                    let mut indices: Vec<usize> = (0..keys.len()).collect();
                    indices.sort_by(|&a, &b| spelled[a].cmp(&spelled[b]));
                    order = Some(indices);
                }
            }
            let mut i = 0;
            for step in 0..keys.len() {
                let at = order.as_ref().map_or(step, |order| order[step]);
                let key = forms.spelling(s.string(keys[at])?);
                let schema = types[at];
                let next = names
                    .get(i)
                    .map(|&name| v.string(name).map(|s| forms.spelling(s)))
                    .transpose()?;
                if next.as_deref() == Some(key.as_ref()) {
                    if !matches(v, values[i], s, schema, depth - 1, forms)? {
                        return Ok(false);
                    }
                    i += 1;
                } else if next.is_some_and(|name| name < key)
                    || !matches!(schema,List(r) if matches!(s.list(r)?.first(),Some(String(id)) if s.string(*id)?=="optional"))
                {
                    return Ok(false);
                }
            }
            i == names.len()
        }
        "enum" => {
            if !matches!(*member, Record(_)) {
                return Ok(false);
            }
            if let String(id) = value {
                let List(r) = s.lookup(*member, "bare")? else {
                    return Ok(false);
                };
                let name = v.string(id)?;
                for &v in s.list(r)? {
                    if let String(k) = v {
                        if forms.same(s.string(k)?, name) {
                            return Ok(true);
                        }
                    }
                }
                return Ok(false);
            }
            let Record(r) = value else { return Ok(false) };
            if v.record(r)?.0.len() != 3 {
                return Ok(false);
            }
            let (String(name), String(want), String(tag)) = (
                v.lookup(value, "$enum")?,
                s.lookup(*member, "name")?,
                v.lookup(value, "$case")?,
            ) else {
                return Ok(false);
            };
            if !forms.same(v.string(name)?, s.string(want)?)
                || !v
                    .record(r)?
                    .0
                    .iter()
                    .any(|&k| v.string(k) == Ok("$payload"))
            {
                return Ok(false);
            }
            let Record(payloads) = s.lookup(*member, "payloads")? else {
                return Ok(false);
            };
            let (names, schemas) = s.record(payloads)?;
            let tag = forms.spelling(v.string(tag)?);
            let mut schema = Null;
            for (&name, &candidate) in names.iter().zip(schemas) {
                if forms.spelling(s.string(name)?) == tag {
                    schema = candidate;
                    break;
                }
            }
            matches(v, v.lookup(value, "$payload")?, s, schema, depth - 1, forms)?
        }
        _ => false,
    })
}

pub(super) fn call(c: &Constants<'_>, arena: &mut Arena, op: u8, args: &[Value]) -> Result<Value> {
    let forms = arena.forms.clone();
    with_forms(
        c,
        arena,
        op,
        args,
        forms.as_deref().unwrap_or(&Forms::default()),
    )
}

pub(super) fn with_forms(
    c: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
    forms: &Forms,
) -> Result<Value> {
    let Some(String(id)) = args.first() else {
        return Ok(Null);
    };
    let v = Values {
        constants: c,
        arena,
    };
    let source = v.string(*id)?;
    let limit = match op {
        53 => STRING_BYTES / 4 * 3,
        62 | 64 => 65536,
        _ => STRING_BYTES,
    };
    if source.len() > limit {
        return Ok(Null);
    }
    match op {
        51 | 52 => arena.string(digest(source.as_bytes(), op == 52)),
        53 => arena.string(base64(source.as_bytes())),
        54 => match loom_wire_bytes::decode_base64(source.as_bytes())
            .and_then(|b| std::string::String::from_utf8(b).ok())
        {
            Some(s) => arena.string(s),
            None => Ok(Null),
        },
        62 | 64 => {
            let mut staging = Arena::default();
            let mut scanner = Scanner::from_text(source, true);
            scanner.skip_whitespace();
            let Some(value) = read(&mut scanner, c, &mut staging, &mut 8192, 24, forms)? else {
                return Ok(Null);
            };
            scanner.skip_whitespace();
            if !scanner.is_at_end() {
                return Ok(Null);
            }
            let from = Values {
                constants: c,
                arena: &staging,
            };
            if op == 64
                && !matches(
                    from,
                    value,
                    v,
                    args.get(1).copied().unwrap_or(Null),
                    24,
                    forms,
                )?
            {
                return Ok(Null);
            }
            from.transfer(value, arena, 0)
        }
        _ => Err(Error::Builtin(op)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepts(input: &str, schema: &str, depth: i32) -> bool {
        let constants = Constants::default();
        let decode = |arena: &mut Arena, source: &str| {
            let text = arena.string(source.to_owned()).unwrap();
            call(&constants, arena, 62, &[text]).unwrap()
        };
        let mut data = Arena::default();
        let mut types = Arena::default();
        let value = decode(&mut data, input);
        let ty = decode(&mut types, schema);
        assert!(value != Null || input == "null");
        assert_ne!(ty, Null);
        matches(
            Values { constants: &constants, arena: &data },
            value,
            Values { constants: &constants, arena: &types },
            ty,
            depth,
            &Forms::default(),
        )
        .unwrap()
    }

    #[test]
    fn json_schema_matching() {
        let optional = r#"["optional","int"]"#;
        let record = r#"["record",{"id":"int","note":["optional","int"]}]"#;
        let status = r#"["enum",{"name":"Status","bare":["open"],"payloads":{"closed":"string"}}]"#;
        for (input, schema, expected) in [
            ("5", r#""int""#, true),
            ("5", r#""double""#, true),
            ("5.5", r#""number""#, true),
            ("5.5", r#""int""#, false),
            (r#"{"seconds":1710498030}"#, r#""date""#, true),
            (r#"{"seconds":"bad"}"#, r#""date""#, false),
            ("null", optional, true),
            ("1", optional, true),
            (r#""x""#, optional, false),
            (r#"{"id":1}"#, record, true),
            (r#"{"id":1,"note":2}"#, record, true),
            (r#"{"id":1,"unknown":2}"#, record, false),
            (r#""open""#, status, true),
            (r#""other""#, status, false),
            (r#"{"$enum":"Status","$case":"closed","$payload":"done"}"#, status, true),
            (r#"{"$enum":"Status","$case":"closed","$payload":1}"#, status, false),
        ] {
            assert_eq!(accepts(input, schema, 24), expected, "{input} against {schema}");
        }
    }

    #[test]
    fn json_record_validation_checks_keys_types_and_depth() {
        let schema = r#"["record",{"id":"int","title":"string"}]"#;
        let row = r#"{"id":3,"title":"Item"}"#;
        assert!(accepts(row, schema, 1));
        assert!(!accepts(row, schema, 0));
        assert!(!accepts(r#"{"id":3,"title":true}"#, schema, 24));
        assert!(accepts(r#"{"title":"Item","id":3}"#, schema, 24));
        assert!(!accepts(r#"{"id":3,"label":"Item"}"#, schema, 24));
    }

    #[test]
    fn json_record_validation_handles_host_canonical_key_order() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let key_e = match arena.push_text("e\u{301}").unwrap() {
            Value::String(id) => id,
            _ => panic!(),
        };
        let key_m = match arena.push_text("m").unwrap() {
            Value::String(id) => id,
            _ => panic!(),
        };
        let int_ty = arena.push_text("int").unwrap();
        let record_tag = arena.push_text("record").unwrap();
        let def = arena.record(&constants, &[key_e, key_m], &[int_ty, int_ty]).unwrap();
        let schema = arena.list(&[record_tag, def]).unwrap();
        let json = arena.push_text(r#"{"e\u0301":1,"m":2}"#).unwrap();
        let forms = Forms::new([("e\u{301}".to_owned(), "host-e".to_owned())]).unwrap();
        let decoded = with_forms(&constants, &mut arena, 64, &[json, schema], &forms).unwrap();
        assert_ne!(decoded, Null);
        let optional_tag = arena.push_text("optional").unwrap();
        let opt_int = arena.list(&[optional_tag, int_ty]).unwrap();
        let opt_def = arena.record(&constants, &[key_e, key_m], &[opt_int, int_ty]).unwrap();
        let opt_schema = arena.list(&[record_tag, opt_def]).unwrap();
        let only_m = arena.push_text(r#"{"m":2}"#).unwrap();
        assert_ne!(with_forms(&constants, &mut arena, 64, &[only_m, opt_schema], &forms).unwrap(), Null);
        assert_ne!(with_forms(&constants, &mut arena, 64, &[json, opt_schema], &forms).unwrap(), Null);
        let bad_type = arena.push_text(r#"{"e\u0301":"x","m":2}"#).unwrap();
        assert_eq!(with_forms(&constants, &mut arena, 64, &[bad_type, schema], &forms).unwrap(), Null);
        let extra = arena.push_text(r#"{"e\u0301":1,"m":2,"z":3}"#).unwrap();
        assert_eq!(with_forms(&constants, &mut arena, 64, &[extra, schema], &forms).unwrap(), Null);
        let missing = arena.push_text(r#"{"m":2}"#).unwrap();
        assert_eq!(with_forms(&constants, &mut arena, 64, &[missing, schema], &forms).unwrap(), Null);
    }

    #[test]
    fn json_limits() {
        let c = Constants::default();
        let mut arena = Arena::default();
        for (source, valid) in [
            (format!("[{}0]", "0,".repeat(8190)), true),
            (format!("[{}0]", "0,".repeat(8191)), false),
            (format!("{}0", " ".repeat(65535)), true),
            (format!("{}0", " ".repeat(65536)), false),
            (format!("{}0{}", "[".repeat(24), "]".repeat(24)), true),
            (format!("{}0{}", "[".repeat(25), "]".repeat(25)), false),
        ] {
            let input = arena.string(source).unwrap();
            let value = call(&c, &mut arena, 62, &[input]).unwrap();
            assert_eq!(value != Null, valid);
            if valid {
                assert_ne!(
                    super::super::call(&c, &mut arena, 63, &[value]).unwrap(),
                    Null
                );
            }
        }
    }
}
