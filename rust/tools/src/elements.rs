use crate::{
    Value,
    arguments::Arguments,
    files, json,
    protocol::{Fields, encode, object},
};
use loom_runtime::number::parse_double;
use std::path::Path;

pub mod query;
pub use query::diff::compare;

fn read(path: &Path) -> Result<Value, String> {
    const EXPECTED: &str = "Expected an element tree";
    let bytes = files::bytes(path, 4 << 20, true)
        .map_err(|e| match path.is_file() {
            true => EXPECTED.into(),
            false => format!("{}: {e}", path.display()),
        })?;
    let value = json::read(&bytes, 200000, 32, false).ok_or(EXPECTED)?;
    let rows = if value.as_record().is_some() {
        value.field("elements").clone()
    } else {
        value
    };
    if rows
        .as_list()
        .is_none_or(|list| list.iter().any(|row| row.as_record().is_none()))
    {
        return Err(EXPECTED.into());
    }
    Ok(rows)
}

pub fn diff_files(before: &Path, after: &Path, points: &str, color: &str) -> Result<Value, String> {
    let points = parse_double(points)
        .filter(|n| n.is_finite() && *n >= 0.)
        .ok_or("--points takes a finite nonnegative number")?;
    let color = color
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 0)
        .ok_or("--color takes a nonnegative integer")?;
    let a = read(before)?;
    let b = read(after)?;
    Ok(compare(
        a.as_list().unwrap(),
        b.as_list().unwrap(),
        points,
        color,
        80,
    ))
}

pub fn command(args: &[String]) -> Result<String, String> {
    let parsed = Arguments::parse("diff", args, &["--repo", "--points", "--color"], &[])?;
    parsed.require("diff", 2..=2)?;
    let changes = diff_files(
        Path::new(parsed.words[0]),
        Path::new(parsed.words[1]),
        parsed.values.get("--points").copied().unwrap_or("0"),
        parsed.values.get("--color").copied().unwrap_or("0"),
    )?;
    Ok(if parsed.json {
        encode(&object([("changes", changes), ("ok", Value::Bool(true))]))
    } else {
        encode(&changes)
    })
}
