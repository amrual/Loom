#[cfg(feature = "language-server")]
use loom_tools::repair::apply as edits;
#[cfg(not(feature = "language-server"))]
#[path = "../../../tools/src/repair/apply.rs"]
#[allow(dead_code)]
mod edits;

use edits::{Edit, Fix};
use loom_compiler::{Record, Value, json, language::Fields};

fn parse_fix(value: &Value) -> Option<Fix> {
    let entries = value.as_list()?;
    if entries.is_empty() {
        return None;
    }
    let items: Option<Vec<Edit>> = entries
        .iter()
        .map(|entry| {
            let parts = entry.as_list()?;
            if parts.len() != 3 {
                return None;
            }
            let offset = usize::try_from(parts[0].as_int()?).ok()?;
            let old = parts[1].as_str()?.to_owned();
            let new = parts[2].as_str()?.to_owned();
            Some(Edit { offset, old, new })
        })
        .collect();
    items.map(Fix)
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let source = request.string("source").ok_or("missing source")?;
    let issues = request.field("issues").as_list().ok_or("missing issues")?;
    if issues.iter().any(|issue| issue.field("error").is_truthy()) {
        return Ok("[]".into());
    }
    let repairable: Vec<(usize, Fix)> = issues
        .iter()
        .enumerate()
        .filter_map(|(index, issue)| parse_fix(issue.field("edits")).map(|fix| (index, fix)))
        .collect();
    if repairable.is_empty() {
        return Ok("[]".into());
    }
    let mut candidates = Vec::new();
    let singles = if repairable.len() > 1 {
        repairable.len()
    } else {
        0
    };
    for attempt in 0..=singles {
        let batch: &[(usize, Fix)] = if attempt == 0 {
            &repairable
        } else {
            &repairable[attempt - 1..attempt]
        };
        let refs: Vec<&Fix> = batch.iter().map(|(_, fix)| fix).collect();
        let (next, applied) = edits::apply(source, &refs);
        if next == source {
            continue;
        }
        let indices: Vec<Value> = batch
            .iter()
            .filter(|(_, fix)| applied.iter().any(|&index| &batch[index].1 == fix))
            .map(|(original, _)| Value::Int(*original as i64))
            .collect();
        let mut entry = Record::empty();
        entry.set("text", Value::string(&next));
        entry.set("applied", Value::list(indices));
        candidates.push(Value::Record(entry));
    }
    let mut text = String::new();
    json::write_value(&Value::list(candidates), &mut text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(error: bool, edits: &[(i64, &str, &str)]) -> Value {
        let mut rec = Record::empty();
        rec.set("error", Value::Bool(error));
        rec.set(
            "edits",
            Value::list(
                edits
                    .iter()
                    .map(|&(offset, old, new)| {
                        Value::list(vec![
                            Value::Int(offset),
                            Value::string(old),
                            Value::string(new),
                        ])
                    })
                    .collect(),
            ),
        );
        Value::Record(rec)
    }

    fn call_repair(source: &str, issues: Vec<Value>) -> Vec<Value> {
        let mut req = Record::empty();
        req.set("source", Value::string(source));
        req.set("issues", Value::list(issues));
        let raw = call(&Value::Record(req)).unwrap();
        json::parse(&raw).unwrap().as_list().unwrap().to_vec()
    }

    #[test]
    fn repair_only_applies_matching_non_overlapping_edits() {
        let candidates = call_repair(
            "ab keyframes cd",
            vec![
                issue(false, &[(3, "keyframes", "X.keyframes")]),
                issue(false, &[(3, "keyframes", "X.keyframes")]),
                issue(false, &[(0, "a", "X"), (5, "yfram", "Y")]),
                issue(false, &[(0, "zz", "X")]),
                issue(false, &[(40, "a", "X")]),
                issue(false, &[(0, "", "X")]),
            ],
        );
        assert_eq!(candidates[0].string("text"), Some("ab X.keyframes cd"));
        let applied: Vec<i64> = candidates[0]
            .field("applied")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(Value::as_int)
            .collect();
        assert_eq!(applied, vec![0, 1]);
    }

    #[test]
    fn repair_batches_all_then_singles_and_skips_when_error_present() {
        let good = issue(false, &[(0, "a", "x")]);
        let bad = issue(false, &[(1, "b", "y")]);
        let candidates = call_repair("ab", vec![good.clone(), bad.clone()]);
        assert_eq!(candidates.len(), 3);
        assert_eq!(candidates[0].string("text"), Some("xy"));
        assert_eq!(candidates[1].string("text"), Some("xb"));
        assert_eq!(candidates[2].string("text"), Some("ay"));
        let with_error = call_repair("ab", vec![good, issue(true, &[])]);
        assert!(with_error.is_empty());
    }

    #[test]
    fn repair_rejects_negative_and_invalid_utf16_offsets() {
        let candidates = call_repair(
            "é😀 z",
            vec![
                issue(false, &[(-1, "é", "e")]),
                issue(false, &[(0, "é", "e"), (2, "😀", "x")]),
                issue(false, &[(4, "z", "k")]),
            ],
        );
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].string("text"), Some("é😀 k"));
        let applied: Vec<i64> = candidates[0]
            .field("applied")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(Value::as_int)
            .collect();
        assert_eq!(applied, vec![2]);
    }

    #[test]
    fn repair_multi_round_skips_bad_fix_and_keeps_good_fix() {
        let good = issue(false, &[(0, "a", "x")]);
        let bad = issue(false, &[(1, "b", "y")]);
        let check = |text: &str| {
            let mut found = Vec::new();
            if text.contains('a') {
                found.push(good.clone());
            }
            if text.contains('y') {
                found.push(issue(true, &[]));
            } else {
                found.push(bad.clone());
            }
            found
        };
        let mut text = String::from("ab");
        let mut report = check(&text);
        let mut repaired = Vec::new();
        for _ in 0..20 {
            let candidates = call_repair(&text, report.clone());
            let mut advanced = false;
            for candidate in candidates {
                let next = candidate.string("text").unwrap().to_owned();
                let checked = check(&next);
                if checked.len() < report.len()
                    && !checked.iter().any(|item| item.field("error").is_truthy())
                {
                    for idx in candidate.field("applied").as_list().unwrap() {
                        repaired.push(report[idx.as_int().unwrap() as usize].clone());
                    }
                    text = next;
                    report = checked;
                    advanced = true;
                    break;
                }
            }
            if !advanced {
                break;
            }
        }
        assert_eq!(text, "xb");
        assert_eq!(repaired, vec![good]);
        assert_eq!(report, vec![bad]);
    }
}
