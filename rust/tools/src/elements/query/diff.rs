use super::{numbers, rgba};
use loom_compiler::{Record, Value, language::Fields};
use loom_strings::canonical;
use std::{borrow::Cow, collections::HashMap};

fn object<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Record(Record::from_pairs(
        pairs.into_iter().map(|(key, value)| (key.into(), value)),
    ))
}

fn keyed(rows: &[Value]) -> impl Iterator<Item = (Cow<'_, str>, usize, &Value)> {
    let mut counts = HashMap::with_capacity(rows.len());
    rows.iter().enumerate().map(move |(i, row)| {
        let key = if let Some(id) = row.string("id") {
            Cow::Borrowed(id)
        } else {
            let name = row.string("kind").unwrap_or_default();
            Cow::Owned(match row.string("path") {
                Some(p) => format!("{name}{p}"),
                None => format!("{name}@{i}"),
            })
        };
        let identity = match &key {
            Cow::Borrowed(id) => canonical(id),
            Cow::Owned(path) => Cow::Owned(canonical(path).into_owned()),
        };
        let seen = counts.entry(identity).or_insert(0usize);
        *seen += 1;
        (key, *seen - 1, row)
    })
}

fn label(key: &str, occurrence: usize) -> Value {
    if occurrence == 0 {
        Value::string(key)
    } else {
        Value::string(&format!("{key}[{occurrence}]"))
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => loom_strings::equal(a, b),
        (Value::Int(a), Value::Double(b)) | (Value::Double(b), Value::Int(a)) => *a as f64 == *b,
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        }
        (Value::Record(a), Value::Record(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.iter()
                        .any(|(other, item)| loom_strings::equal(key, other) && same(value, item))
                })
        }
        _ => a == b,
    }
}

fn change(old: &Value, new: &Value, points: f64, color: i64) -> Record {
    let mut delta = Record::empty();
    let a = old.field("frame");
    let b = new.field("frame");
    if let Some((x, y)) = numbers(a).zip(numbers(b)) {
        for (key, start) in [("moved", 0), ("resized", 2)] {
            let range = start..start + 2;
            if range.clone().any(|j| (x[j] - y[j]).abs() > points) {
                delta.set(
                    key,
                    Value::list(
                        [a, b]
                            .map(|v| Value::list(v.as_list().unwrap()[range.clone()].to_vec()))
                            .into(),
                    ),
                )
            }
        }
    }
    let pair = |a: &Value, b: &Value| Value::list(vec![a.clone(), b.clone()]);
    for key in ["kind", "visible", "text", "label", "role"] {
        let (a, b) = (old.field(key), new.field(key));
        if !same(a, b) {
            delta.set(key, pair(a, b))
        }
    }
    let (a, b) = (old.field("style"), new.field("style"));
    let mut colors = Record::empty();
    fn keys(v: &Value) -> impl Iterator<Item = &str> {
        v.as_record()
            .into_iter()
            .flat_map(|r| r.iter().map(|(k, _)| k.as_ref()))
    }
    for k in keys(a).chain(keys(b).filter(|k| !a.contains(k))) {
        let (x, y) = (a.field(k), b.field(k));
        if k.ends_with("From") || same(x, y) {
            continue;
        }
        if matches!(k, "foreground" | "background" | "tint" | "borderColor") {
            let read = |color: &Value| color.as_str().and_then(rgba);
            if let Some((x, y)) = read(x).zip(read(y))
                && x.into_iter()
                    .zip(y)
                    .all(|(l, r)| i64::from(l.abs_diff(r)) <= color)
            {
                continue;
            }
            colors.set(k, pair(x, y))
        } else {
            delta.set(k, pair(x, y))
        }
    }
    if colors.len() > 0 {
        delta.set("recolored", Value::Record(colors))
    }
    delta
}

pub fn compare(before: &[Value], after: &[Value], points: f64, color: i64, limit: usize) -> Value {
    let old = keyed(before).collect::<Vec<_>>();
    let mut positions = HashMap::with_capacity(old.len());
    let mut matched = vec![false; old.len()];
    for (index, (key, occurrence, _)) in old.iter().enumerate() {
        positions.insert((canonical(key), *occurrence), index);
    }
    let mut result = vec![];
    let mut add = |v| {
        if result.len() < limit {
            result.push(v)
        } else if let Some(Value::Record(last)) = result.last_mut() {
            last.set("more", Value::Bool(true))
        }
    };
    let frame = |row: &Value| {
        if row.contains("frame") {
            row.field("frame").clone()
        } else {
            Value::list(vec![])
        }
    };
    for (key, occurrence, row) in keyed(after) {
        let Some(&index) = positions.get(&(canonical(&key), occurrence)) else {
            add(object([
                ("element", label(&key, occurrence)),
                ("added", frame(row)),
            ]));
            continue;
        };
        matched[index] = true;
        let mut diff = change(&before[index], row, points, color);
        if diff.len() > 0 {
            diff.set("element", label(&key, occurrence));
            add(Value::Record(diff))
        }
    }
    for ((key, occurrence, row), found) in old.into_iter().zip(matched) {
        if !found {
            add(object([
                ("element", label(&key, occurrence)),
                ("removed", frame(row)),
            ]))
        }
    }
    if [before, after].iter().any(|rows| {
        rows.last()
            .is_some_and(|r| matches!(r.field("more"), Value::Bool(true)))
    }) {
        add(object([("incomplete", Value::Bool(true))]))
    }
    Value::list(result)
}

#[cfg(test)]
mod equality_tests {
    use super::*;

    #[test]
    fn tree_values_compare_like_foundation_json_values() {
        assert!(same(&Value::string("é"), &Value::string("e\u{301}")));
        assert!(same(&Value::Int(1), &Value::Double(1.0)));
        assert!(!same(&Value::Bool(true), &Value::Int(1)));
        assert!(!same(&Value::Bool(true), &Value::string("1")));
        let a = Value::list(vec![Value::string("é"), Value::Int(1)]);
        let b = Value::list(vec![Value::string("e\u{301}"), Value::Double(1.0)]);
        assert!(same(&a, &b));
        let a = Value::Record(Record::from_pairs([("é".into(), a)]));
        let b = Value::Record(Record::from_pairs([("e\u{301}".into(), b)]));
        assert!(same(&a, &b));
    }
}
