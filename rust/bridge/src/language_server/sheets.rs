use super::scenario;
use loom_compiler::{Record, Value, json, language::Fields};
#[cfg(feature = "language-server")]
use loom_tools::preview as expansion;
#[cfg(not(feature = "language-server"))]
#[path = "../../../tools/src/preview/expansion.rs"]
#[allow(dead_code)]
mod expansion;
#[cfg(not(feature = "language-server"))]
use crate::code_editor::swift;

fn candidates(request: &Value) -> Result<Value, String> {
    let variants = request
        .field("variants")
        .as_list()
        .ok_or("missing variants")?;
    let skins = request
        .field("skins")
        .as_list()
        .ok_or("missing skins")?
        .iter()
        .map(|skin| skin.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("invalid skin")?;
    let scenarios = request
        .contains("scenarios")
        .then(|| {
            let mut record = Record::empty();
            record.set("scenarios", request.field("scenarios").clone());
            scenario::Scenarios::from_value(Value::Record(record))
        })
        .transpose()?;
    let tiles = expansion::expanded(variants, "", scenarios.as_ref(), &skins, |_, _| {
        Ok(String::new())
    })?;
    Ok(Value::list(
        tiles
            .into_iter()
            .map(|(index, tile)| {
                let mut result = Record::empty();
                result.set("row", Value::Int(index as i64));
                result.set("label", Value::string(&tile.label));
                result.set("skin", Value::string(&tile.skin));
                result.set(
                    "theme",
                    Value::string(tile.scenario.theme.as_deref().unwrap_or_default()),
                );
                result.set("scale", Value::Double(tile.scale));
                if let Some(width) = tile.scenario.width {
                    result.set("width", Value::Double(width));
                }
                if let Some(height) = tile.scenario.height {
                    result.set("height", Value::Double(height));
                }
                Value::Record(result)
            })
            .collect(),
    ))
}

fn rect_value(rect: loom_code_editor::preview::Rect) -> Value {
    Value::list(vec![
        Value::Double(rect.x),
        Value::Double(rect.y),
        Value::Double(rect.width),
        Value::Double(rect.height),
    ])
}

fn tile_pairs(request: &Value) -> Result<Vec<(i64, i64)>, String> {
    request
        .field("tiles")
        .as_list()
        .ok_or("missing tiles")?
        .iter()
        .map(|entry| {
            let pair = entry.as_list().ok_or("invalid tile")?;
            if pair.len() != 2 {
                return Err("invalid tile".into());
            }
            let w = pair[0].as_int().ok_or("invalid tile width")?;
            let h = pair[1].as_int().ok_or("invalid tile height")?;
            Ok((w, h))
        })
        .collect()
}

fn layout(request: &Value) -> Result<Value, String> {
    use loom_code_editor::sheet::{SheetCell, SheetGrid};
    let mut cells: Vec<SheetCell> = tile_pairs(request)?
        .into_iter()
        .map(|(width, height)| SheetCell {
            width,
            height,
            ..SheetCell::default()
        })
        .collect();
    let grid = SheetGrid::layout(&mut cells).ok_or("Empty sheet")?;
    let mut result = Record::empty();
    result.set("width", Value::Int(grid.width));
    result.set("height", Value::Int(grid.height));
    result.set(
        "cells",
        Value::list(
            cells
                .into_iter()
                .map(|cell| {
                    let mut entry = Record::empty();
                    entry.set("label", rect_value(cell.label));
                    entry.set("picture", rect_value(cell.picture));
                    Value::Record(entry)
                })
                .collect(),
        ),
    );
    let labels = match request.field("labels").as_list() {
        Some(items) => items
            .iter()
            .map(|item| {
                let label = item.string("label").ok_or("missing label")?.to_owned();
                let width = item
                    .field("width")
                    .as_finite_double()
                    .ok_or("invalid width")?;
                let height = item
                    .field("height")
                    .as_finite_double()
                    .ok_or("invalid height")?;
                let scale = item
                    .field("scale")
                    .as_finite_double()
                    .ok_or("invalid scale")?;
                let candidate = expansion::Candidate {
                    source: String::new(),
                    skin: String::new(),
                    scenario: scenario::Scenario::default(),
                    label,
                    scale,
                };
                Ok(Value::string(&expansion::tile_label(
                    &candidate, width, height,
                )))
            })
            .collect::<Result<Vec<_>, String>>()?,
        None => Vec::new(),
    };
    result.set("labels", Value::list(labels));
    Ok(Value::Record(result))
}

fn fits(request: &Value) -> Result<Value, String> {
    use loom_code_editor::{preview::Size, sheet::SheetGrid};
    let width = request
        .field("width")
        .as_finite_double()
        .ok_or("invalid width")?;
    let height = request
        .field("height")
        .as_finite_double()
        .ok_or("invalid height")?;
    let scale = request
        .field("scale")
        .as_finite_double()
        .ok_or("invalid scale")?;
    let used = tile_pairs(request)?
        .into_iter()
        .fold(0i64, |acc, (w, h)| acc.saturating_add(w.saturating_mul(h)));
    Ok(Value::Bool(SheetGrid::fits(
        Size::new(width, height),
        scale,
        used,
    )))
}

fn reports(request: &Value) -> Result<Value, String> {
    let tiles = request.field("tiles").as_list().ok_or("missing tiles")?;
    let Some(first) = tiles.first() else {
        return Ok(Value::list(Vec::new()));
    };
    let base = first
        .field("rows")
        .as_list()
        .ok_or("missing rows")?;
    let entries = tiles
        .iter()
        .enumerate()
        .map(|(index, tile)| {
            let label = tile.string("label").ok_or("missing label")?;
            let rows = tile.field("rows").as_list().ok_or("missing rows")?;
            let changes = if index == 0 {
                Value::list(Vec::new())
            } else {
                super::elements_query::diff::compare(base, rows, 0.0, 0, 25)
            };
            let mut item = Record::empty();
            item.set("label", Value::string(label));
            item.set("changes", changes);
            Ok(Value::Record(item))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::list(entries))
}

fn compare(request: &Value) -> Result<Value, String> {
    use std::collections::HashMap;
    let prior_issues = request
        .field("priorIssues")
        .as_list()
        .ok_or("missing priorIssues")?;
    let issues = request.field("issues").as_list().ok_or("missing issues")?;
    let prior_rows = request
        .field("priorRows")
        .as_list()
        .ok_or("missing priorRows")?;
    let rows = request.field("rows").as_list().ok_or("missing rows")?;
    let milliseconds = request
        .field("milliseconds")
        .as_finite_double()
        .ok_or("invalid milliseconds")?;
    let limit = match request.field("limit") {
        Value::Double(n) => *n,
        Value::Int(n) => *n as f64,
        Value::String(s) if s.as_ref() == "inf" => f64::INFINITY,
        Value::String(s) if s.as_ref() == "-inf" => f64::NEG_INFINITY,
        Value::String(s) if s.as_ref() == "nan" => f64::NAN,
        _ => 500.0,
    };
    let key = |row: &Value| {
        format!(
            "{}/{}",
            row.string("rule").unwrap_or_default(),
            row.string("element").unwrap_or_default()
        )
    };
    let mut remaining: HashMap<String, usize> = HashMap::new();
    for issue in prior_issues {
        *remaining.entry(key(issue)).or_insert(0) += 1;
    }
    let mut new_findings = Vec::new();
    for issue in issues {
        let name = key(issue);
        match remaining.get_mut(&name) {
            Some(count) if *count > 0 => *count -= 1,
            _ => new_findings.push(issue.clone()),
        }
    }
    let truncated = rows
        .last()
        .is_some_and(|row| row.contains("more") && !matches!(row.field("more"), Value::Null));
    let passed = new_findings.is_empty() && milliseconds <= limit && !truncated;
    let mut result = Record::empty();
    result.set("passed", Value::Bool(passed));
    result.set(
        "newFindings",
        Value::list(new_findings.into_iter().take(30).collect()),
    );
    result.set("firstFrameMs", Value::Double(milliseconds));
    if limit.is_finite() {
        result.set("limitMs", Value::Double(limit));
    }
    result.set(
        "changes",
        super::elements_query::diff::compare(prior_rows, rows, 0.0, 0, 80),
    );
    Ok(Value::Record(result))
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let value = match request.string("action") {
        Some("layout") => layout(request)?,
        Some("fits") => fits(request)?,
        Some("reports") => reports(request)?,
        Some("compare") => compare(request)?,
        Some(_) => return Err("unknown sheet action".into()),
        None => candidates(request)?,
    };
    let mut text = String::new();
    json::write_value(&value, &mut text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(tiles: &[(i64, i64)]) -> Value {
        Value::list(
            tiles
                .iter()
                .map(|&(w, h)| Value::list(vec![Value::Int(w), Value::Int(h)]))
                .collect(),
        )
    }

    fn call_json(fields: &[(&str, Value)]) -> Result<Value, String> {
        let mut rec = Record::empty();
        for (k, v) in fields {
            rec.set(k, v.clone());
        }
        let text = call(&Value::Record(rec))?;
        Ok(json::parse(&text).unwrap())
    }

    #[test]
    fn sheet_layout_computes_dimensions_and_cell_rects() {
        assert!(call_json(&[
            ("action", Value::string("layout")),
            ("tiles", pairs(&[])),
        ])
        .is_err());
        let small = call_json(&[
            ("action", Value::string("layout")),
            ("tiles", pairs(&[(50, 40)])),
        ])
        .unwrap();
        assert_eq!(small.integer("width"), Some(322));
        assert_eq!(small.integer("height"), Some(102));
        let cells = small.field("cells").as_list().unwrap();
        assert_eq!(cells.len(), 1);
        let nums = |v: &Value| -> Vec<f64> {
            v.as_list()
                .unwrap()
                .iter()
                .map(|n| n.as_finite_double().unwrap())
                .collect()
        };
        assert_eq!(nums(cells[0].field("label")), vec![16.0, 71.0, 290.0, 18.0]);
        assert_eq!(
            nums(cells[0].field("picture")),
            vec![136.0, 22.0, 50.0, 40.0]
        );
        let four = call_json(&[
            ("action", Value::string("layout")),
            ("tiles", pairs(&[(400, 300); 4])),
        ])
        .unwrap();
        assert_eq!(four.integer("width"), Some(2 * 416 + 16));
        assert_eq!(four.integer("height"), Some(2 * 350 + 12));
    }

    #[test]
    fn sheet_layout_formats_tile_labels() {
        let mut label_spec = Record::empty();
        label_spec.set("label", Value::string("Card · builtin · light"));
        label_spec.set("width", Value::Double(360.0));
        label_spec.set("height", Value::Double(640.0));
        label_spec.set("scale", Value::Double(2.0));
        let out = call_json(&[
            ("action", Value::string("layout")),
            ("tiles", pairs(&[(720, 1280)])),
            ("labels", Value::list(vec![Value::Record(label_spec)])),
        ])
        .unwrap();
        let labels = out.field("labels").as_list().unwrap();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].as_str(), Some("Card · builtin · light · 360×640 @2.0x"));
    }

    #[test]
    fn sheet_fits_checks_pixel_budget_after_earlier_tiles() {
        let half = (4000, 2000);
        let check = |w: f64, h: f64, scale: f64, tiles: &[(i64, i64)]| {
            call_json(&[
                ("action", Value::string("fits")),
                ("width", Value::Double(w)),
                ("height", Value::Double(h)),
                ("scale", Value::Double(scale)),
                ("tiles", pairs(tiles)),
            ])
            .unwrap()
        };
        assert_eq!(check(2000.0, 1000.0, 2.0, &[half]), Value::Bool(true));
        assert_eq!(check(2001.0, 1000.0, 2.0, &[half]), Value::Bool(false));
        assert_eq!(check(1.0, 1.0, 1.0, &[half, half]), Value::Bool(false));
        assert_eq!(check(0.0, 10.0, 1.0, &[]), Value::Bool(false));
    }

    #[test]
    fn sheet_reports_compare_against_first_tile_and_cap_changes() {
        let row = |id: &str, text: &str| {
            let mut rec = Record::empty();
            rec.set("id", Value::string(id));
            rec.set("kind", Value::string("text"));
            rec.set("text", Value::string(text));
            Value::Record(rec)
        };
        let tile = |label: &str, rows: Vec<Value>| {
            let mut rec = Record::empty();
            rec.set("label", Value::string(label));
            rec.set("rows", Value::list(rows));
            Value::Record(rec)
        };
        let out = call_json(&[
            ("action", Value::string("reports")),
            (
                "tiles",
                Value::list(vec![
                    tile("A", vec![row("t", "Hello")]),
                    tile("B", vec![row("t", "World")]),
                ]),
            ),
        ])
        .unwrap();
        let list = out.as_list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].string("label"), Some("A"));
        assert!(list[0].field("changes").as_list().unwrap().is_empty());
        assert_eq!(list[1].string("label"), Some("B"));
        assert_eq!(list[1].field("changes").as_list().unwrap().len(), 1);
    }

    #[test]
    fn sheet_compare_fails_only_on_new_faults_or_over_limit_or_truncated_rows() {
        let issue = |rule: &str, element: &str| {
            let mut rec = Record::empty();
            rec.set("rule", Value::string(rule));
            rec.set("element", Value::string(element));
            Value::Record(rec)
        };
        let fault = issue("truncation", "title");
        let same = call_json(&[
            ("action", Value::string("compare")),
            ("priorIssues", Value::list(vec![fault.clone()])),
            ("issues", Value::list(vec![fault.clone()])),
            ("priorRows", Value::list(Vec::new())),
            ("rows", Value::list(Vec::new())),
            ("milliseconds", Value::Double(12.0)),
            ("limit", Value::string("inf")),
        ])
        .unwrap();
        assert_eq!(same.field("passed"), &Value::Bool(true));
        assert!(same.field("newFindings").as_list().unwrap().is_empty());

        let worse = call_json(&[
            ("action", Value::string("compare")),
            ("priorIssues", Value::list(Vec::new())),
            ("issues", Value::list(vec![fault])),
            ("priorRows", Value::list(Vec::new())),
            ("rows", Value::list(Vec::new())),
            ("milliseconds", Value::Double(12.0)),
            ("limit", Value::Double(500.0)),
        ])
        .unwrap();
        assert_eq!(worse.field("passed"), &Value::Bool(false));
        assert_eq!(worse.field("newFindings").as_list().unwrap().len(), 1);
        assert_eq!(worse.field("limitMs").as_finite_double(), Some(500.0));

        let slow = call_json(&[
            ("action", Value::string("compare")),
            ("priorIssues", Value::list(Vec::new())),
            ("issues", Value::list(Vec::new())),
            ("priorRows", Value::list(Vec::new())),
            ("rows", Value::list(Vec::new())),
            ("milliseconds", Value::Double(12.0)),
            ("limit", Value::Double(-1.0)),
        ])
        .unwrap();
        assert_eq!(slow.field("passed"), &Value::Bool(false));

        let mut more = Record::empty();
        more.set("more", Value::Bool(true));
        let truncated = call_json(&[
            ("action", Value::string("compare")),
            ("priorIssues", Value::list(Vec::new())),
            ("issues", Value::list(Vec::new())),
            ("priorRows", Value::list(Vec::new())),
            ("rows", Value::list(vec![Value::Record(more)])),
            ("milliseconds", Value::Double(1.0)),
            ("limit", Value::Double(500.0)),
        ])
        .unwrap();
        assert_eq!(truncated.field("passed"), &Value::Bool(false));
    }
}
