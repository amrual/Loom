use super::scenario::{Scenario, Scenarios};
use loom_compiler::{Record, Value, json, language::Fields};
use std::collections::BTreeMap;
use std::path::Path;

fn record(fields: &BTreeMap<String, Value>) -> Value {
    Value::Record(Record::from_pairs(
        fields.iter().map(|(k, v)| (k.as_str().into(), v.clone())),
    ))
}

fn export(s: &Scenario) -> Value {
    let mut fields = Record::empty();
    fields.set("state", record(&s.state));
    fields.set("update", record(&s.update));
    fields.set("libraries", record(&s.libraries));
    fields.set("strings", record(&s.strings));
    fields.set("actions", Value::list(s.actions.clone()));
    for (name, value) in [("theme", &s.theme), ("direction", &s.direction)] {
        if let Some(v) = value {
            fields.set(name, Value::string(v))
        }
    }
    for (name, value) in [("width", s.width), ("height", s.height)] {
        if let Some(v) = value {
            fields.set(name, Value::Double(v))
        }
    }
    Value::Record(fields)
}

fn parse(source: &str) -> Result<Scenarios, String> {
    #[cfg(feature = "language-server")]
    return Scenarios::loom(source);
    #[cfg(not(feature = "language-server"))]
    {
        use loom_compiler::fixture::expression::{Constant, compute, evaluate};
        Scenarios::parse(source, |expr| evaluate(expr, &Constant, compute))
    }
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let mut text = String::new();
    if let Some(base) = request.field("base").as_record() {
        let mut s = Scenario::default();
        s.apply(base)?;
        let has = |key: &str, name: &str| {
            request.field(key).as_list().is_some_and(|list| {
                list.iter()
                    .any(|v| v.as_str().is_some_and(|s| loom_strings::equal(s, name)))
            })
        };
        s.validate_names(|name| has("slots", name), |name| has("functions", name))?;
        return Ok(text);
    }
    let all = if let Some(screen) = request.string("screen") {
        let read = |file: &Path| super::files::bytes(file, 2 << 20, false);
        let Some(all) = Scenarios::load_if_present(Path::new(screen), read, parse)? else {
            return Ok("null".into());
        };
        if request.field("librariesOnly").is_truthy() {
            json::write_value(&record(&all.resolve("default")?.libraries), &mut text);
            return Ok(text);
        }
        all
    } else if let Some(path) = request.string("desktopFile") {
        let file = Path::new(path);
        if file.extension().is_some_and(|ext| ext == "loom") {
            let source = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
            parse(source.trim_start_matches('\u{feff}'))?
        } else {
            let bytes = super::files::bytes(file, 64 << 20, true)?;
            let input = json::read(&bytes, 2_000_000, 48, false)
                .ok_or_else(|| format!("{path}: expected a JSON object"))?;
            if let Some(base) = input.field("scenarios").as_record().and_then(|scenarios| scenarios.get("default"))
                && base.as_record().is_none()
            {
                return Err(format!("default scenario in {} must be an object", file.file_name().unwrap_or_default().to_string_lossy()));
            }
            Scenarios::from_value(input)?
        }
    } else if let Some(source) = request.string("source") {
        parse(source)?
    } else {
        Scenarios::from_value(request.field("input").clone())?
    };
    text.push('[');
    for name in all.names() {
        if text.len() > 1 {
            text.push(',')
        }
        let mut item = Record::empty();
        item.set("name", Value::string(name));
        item.set("scenario", export(all.resolve(name)?));
        json::write_value(&Value::Record(item), &mut text);
        if text.len() > 128 << 20 {
            return Err("scenario data exceeds its size limit".into());
        }
    }
    text.push(']');
    Ok(text)
}

#[test]
fn a_malformed_desktop_default_fails_before_any_scenario_is_selected() {
    let file = std::env::temp_dir().join(format!("loom-{}.mock.json", std::process::id()));
    std::fs::write(&file, r#"{"scenarios":{"default":null,"dark":{"theme":"dark"}}}"#).unwrap();
    let mut request = Record::empty();
    request.set("desktopFile", Value::string(file.to_str().unwrap()));
    let result = call(&Value::Record(request));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(result.unwrap_err(), format!("default scenario in loom-{}.mock.json must be an object", std::process::id()));
}
