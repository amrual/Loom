use super::budget::{Budget, evaluate};
use loom_compiler::{Record, Value, json, language::Fields};
use std::collections::BTreeMap;

fn fields(value: &Value) -> Result<Vec<(&str, f64)>, String> {
    value
        .as_record()
        .ok_or("missing budget metrics")?
        .iter()
        .map(|(key, v)| Ok((key.as_ref(), v.as_finite_double().ok_or("invalid metric")?)))
        .collect()
}

fn numbers(values: BTreeMap<String, f64>) -> Value {
    Value::Record(Record::from_pairs(
        values
            .into_iter()
            .map(|(k, v)| (k.as_str().into(), Value::Double(v))),
    ))
}

fn load_budget(kind: &str, request: &Value) -> Result<Budget, String> {
    if let Some(file) = request.string("file") {
        let sidecar = std::path::Path::new(file).with_extension("budget.json");
        let name = sidecar.file_name().unwrap_or_default().to_string_lossy();
        let bytes = sidecar
            .exists()
            .then(|| super::files::bytes(&sidecar, 4096, false))
            .transpose()
            .map_err(|_| format!("Expected a numeric budget object in {name}"))?;
        return Budget::parse(kind, &name, bytes.as_deref());
    }
    Budget::parse(
        kind,
        request.string("name").unwrap_or_default(),
        request.string("text").map(str::as_bytes),
    )
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let kind = request.string("kind").unwrap_or("screen");
    let mut result = Record::empty();
    if let Some(samples) = request.field("samples").as_list() {
        let samples = samples.iter().map(fields).collect::<Result<Vec<_>, _>>()?;
        let limits = if request.contains("limits") {
            fields(request.field("limits"))?
                .into_iter()
                .map(|(name, n)| (name.to_owned(), n))
                .collect()
        } else {
            load_budget(kind, request)?.limits
        };
        let (measured, over) = evaluate(&limits, &samples);
        result.set("passed", Value::Bool(over.is_empty()));
        result.set(
            "regressions",
            Value::list(over.iter().map(|s| Value::string(s)).collect()),
        );
        result.set("samples", Value::Int(samples.len() as i64));
        result.set("measured", numbers(measured));
        result.set("kind", Value::string(kind));
        result.set("limits", numbers(limits));
    } else {
        let budget = load_budget(kind, request)?;
        result.set("limits", numbers(budget.limits));
        result.set("costLimits", numbers(budget.costs));
        if let Some(name) = budget.source {
            result.set("costSource", Value::string(&name))
        }
    }
    let mut text = String::new();
    json::write_value(&Value::Record(result), &mut text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_folder() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "loom-budget-bridge-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(pairs: &[(&str, Value)]) -> Result<Value, String> {
        let mut rec = Record::empty();
        for (key, value) in pairs {
            rec.set(key, value.clone());
        }
        let text = call(&Value::Record(rec))?;
        Ok(json::parse(&text).unwrap())
    }

    fn map(value: &Value) -> BTreeMap<String, f64> {
        value
            .as_record()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_finite_double().unwrap()))
            .collect()
    }

    fn list(value: &Value) -> Vec<String> {
        value
            .as_list()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn default_and_compact_budgets_use_presentation() {
        let screen = request(&[("kind", Value::string("screen"))]).unwrap();
        let expected_screen = BTreeMap::from([
            ("memoryMB".into(), 32.0),
            ("cpuMs".into(), 200.0),
            ("firstFrameMs".into(), 100.0),
            ("prepareMs".into(), 50.0),
            ("frameMs".into(), 33.34),
            ("hitches".into(), 1.0),
        ]);
        assert_eq!(map(screen.field("limits")), expected_screen);
        let expected_compact = BTreeMap::from([
            ("memoryMB".into(), 12.0),
            ("cpuMs".into(), 80.0),
            ("firstFrameMs".into(), 50.0),
            ("prepareMs".into(), 25.0),
            ("frameMs".into(), 33.34),
            ("hitches".into(), 1.0),
        ]);
        for kind in ["modal", "popover", "sheet"] {
            let compact = request(&[("kind", Value::string(kind))]).unwrap();
            assert_eq!(map(compact.field("limits")), expected_compact);
        }
        let custom = request(&[("kind", Value::string("custom"))]).unwrap();
        assert_eq!(map(custom.field("limits")), expected_screen);
    }

    #[test]
    fn sidecar_overrides_only_named_limits() {
        let dir = temp_folder();
        let file = dir.join("example.loom");
        std::fs::write(
            dir.join("example.budget.json"),
            r#"{"cpuMs":40.5,"hitches":2,"memoryMB":0}"#,
        )
        .unwrap();
        let reply = request(&[
            ("kind", Value::string("sheet")),
            ("file", Value::string(&file.to_string_lossy())),
        ])
        .unwrap();
        assert_eq!(
            map(reply.field("limits")),
            BTreeMap::from([
                ("memoryMB".into(), 0.0),
                ("cpuMs".into(), 40.5),
                ("firstFrameMs".into(), 50.0),
                ("prepareMs".into(), 25.0),
                ("frameMs".into(), 33.34),
                ("hitches".into(), 2.0),
            ])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cost_sidecar_is_optional_and_strict() {
        let dir = temp_folder();
        let file = dir.join("example.loom");
        let sidecar = dir.join("example.budget.json");
        std::fs::write(
            &sidecar,
            r#"{"cpuMs":40.5,"cost":{"views":10,"layers":4.5,"workPerFrame":8}}"#,
        )
        .unwrap();
        let reply = request(&[
            ("kind", Value::string("screen")),
            ("file", Value::string(&file.to_string_lossy())),
        ])
        .unwrap();
        assert_eq!(
            map(reply.field("costLimits")),
            BTreeMap::from([
                ("views".into(), 10.0),
                ("layers".into(), 4.5),
                ("workPerFrame".into(), 8.0),
            ])
        );
        assert_eq!(reply.string("costSource"), Some("example.budget.json"));
        std::fs::write(&sidecar, r#"{"cost":{"unknown":1}}"#).unwrap();
        assert!(request(&[
            ("kind", Value::string("screen")),
            ("file", Value::string(&file.to_string_lossy())),
        ])
        .is_err());
        std::fs::write(&sidecar, r#"{"cpuMs":10}"#).unwrap();
        let plain = request(&[
            ("kind", Value::string("screen")),
            ("file", Value::string(&file.to_string_lossy())),
        ])
        .unwrap();
        assert_eq!(plain.string("costSource"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_and_oversized_sidecars_are_rejected() {
        let dir = temp_folder();
        let file = dir.join("example.loom");
        let sidecar = dir.join("example.budget.json");
        let oversized = format!("{}{{}}", " ".repeat(4096));
        let invalid = [
            "",
            r#"{"cpuMs":1,"cpuMs":2}"#,
            r#"{"cost":{"views":1,"views":2}}"#,
            r#"{"unknown":1}"#,
            r#"{"memoryMB":-1}"#,
            r#"{"hitches":0.5}"#,
            r#"{"frameMs":1e309}"#,
            r#"{"cpuMs":"12"}"#,
            r#"{"cpuMs":true}"#,
            r#"{"cost":{"blurs":false}}"#,
            r#"{"cost":true}"#,
            "[]",
            "{",
            oversized.as_str(),
        ];
        for text in invalid {
            std::fs::write(&sidecar, text).unwrap();
            assert!(
                request(&[
                    ("kind", Value::string("screen")),
                    ("file", Value::string(&file.to_string_lossy())),
                ])
                .is_err(),
                "{text}"
            );
        }
        std::fs::remove_file(&sidecar).unwrap();
        std::fs::create_dir(&sidecar).unwrap();
        assert!(request(&[
            ("kind", Value::string("screen")),
            ("file", Value::string(&file.to_string_lossy())),
        ])
        .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_preserves_upper_median_threshold_and_unavailable_metrics() {
        let limits = numbers(BTreeMap::from([
            ("cpuMs".into(), 10.0),
            ("frameMs".into(), 5.0),
            ("hitches".into(), 1.0),
            ("memoryMB".into(), 32.0),
        ]));
        let sample = |pairs: &[(&str, f64)]| {
            numbers(pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect())
        };
        let samples = Value::list(vec![
            sample(&[("cpuMs", 1.0), ("frameMs", 1.0), ("hitches", 0.0)]),
            sample(&[("cpuMs", 9.0), ("frameMs", 2.0), ("hitches", 1.0)]),
            sample(&[("cpuMs", 10.0), ("frameMs", 7.0), ("hitches", 2.0)]),
            sample(&[("cpuMs", 30.0), ("frameMs", 9.0)]),
        ]);
        let report = request(&[
            ("kind", Value::string("screen")),
            ("limits", limits.clone()),
            ("samples", samples),
        ])
        .unwrap();
        assert_eq!(report.string("kind"), Some("screen"));
        assert_eq!(report.integer("samples"), Some(4));
        assert_eq!(
            map(report.field("measured")),
            BTreeMap::from([
                ("cpuMs".into(), 10.0),
                ("frameMs".into(), 7.0),
                ("hitches".into(), 1.0),
            ])
        );
        assert_eq!(
            list(report.field("regressions")),
            vec!["frameMs 7.000 > 5.000", "memoryMB unavailable"]
        );
        assert_eq!(report.field("passed"), &Value::Bool(false));
        let exact = request(&[
            ("kind", Value::string("screen")),
            ("limits", limits.clone()),
            ("samples", Value::list(vec![limits.clone()])),
        ])
        .unwrap();
        assert_eq!(exact.field("passed"), &Value::Bool(true));
        assert!(list(exact.field("regressions")).is_empty());
        let empty = request(&[
            ("kind", Value::string("screen")),
            ("limits", limits),
            ("samples", Value::list(Vec::new())),
        ])
        .unwrap();
        assert_eq!(
            list(empty.field("regressions")),
            vec![
                "cpuMs unavailable",
                "frameMs unavailable",
                "hitches unavailable",
                "memoryMB unavailable",
            ]
        );
    }
}
