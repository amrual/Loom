use super::graph_edges::{
    Edges, Names, forward_value, from_runtime_document, match_screen, reverse_value,
    validate_window,
};
use loom_compiler::{Record, Value, json, language::Fields};
use loom_runtime::{binary::DecodeProfile, document};
use std::collections::BTreeSet;

fn strings(request: &Value, key: &str) -> Result<Vec<String>, String> {
    request
        .field(key)
        .as_list()
        .ok_or_else(|| format!("missing {key}"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("invalid {key}"))
        })
        .collect()
}

fn optional_strings(value: &Value, key: &str) -> Result<Names, String> {
    match value.field(key).as_list() {
        Some(list) => list
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("invalid {key}"))
            })
            .collect(),
        None => Ok(Names::new()),
    }
}

fn decode_edges(entry: &Value, contracts: &BTreeSet<String>) -> Result<Edges, String> {
    let encoded = entry.string("document").ok_or("missing document")?;
    let bytes = loom_wire_bytes::decode_base64(encoded.as_bytes()).ok_or("invalid document")?;
    let doc = document::decode(&bytes, DecodeProfile::Bundled).map_err(|e| format!("{e:?}"))?;
    let components = optional_strings(entry, "components")?;
    Ok(from_runtime_document(&doc, components, contracts))
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    let query = request.string("query").unwrap_or_default();
    let offset = request.integer("offset").unwrap_or(0);
    let limit = request.integer("limit").unwrap_or(40);
    let (offset, limit) = validate_window(query, offset, limit)?;
    let screens = strings(request, "screens")?;
    let value = if request.string("action") == Some("plan") {
        let batch = request.integer("batch").unwrap_or(32).max(0) as usize;
        let mut out = Record::empty();
        if let Some(screen) = match_screen(&screens, query) {
            out.set("forward", Value::string(screen));
            out.set("batch", Value::list(Vec::new()));
        } else {
            let mut ordered = screens;
            ordered.sort();
            out.set(
                "batch",
                Value::list(
                    ordered
                        .into_iter()
                        .skip(offset)
                        .take(batch)
                        .map(|name| Value::string(&name))
                        .collect(),
                ),
            );
        }
        Value::Record(out)
    } else {
        let contracts: BTreeSet<String> = optional_strings(request, "contracts")?;
        if request.contains("entry") {
            let entry = request.field("entry");
            let edges = decode_edges(entry, &contracts)?;
            let has_symbols = entry.field("symbols").is_truthy();
            forward_value(query, has_symbols, edges, offset, limit)
        } else {
            let raw_entries = request
                .field("entries")
                .as_list()
                .ok_or("missing entries")?;
            let mut decoded: Vec<(&str, Option<Edges>)> = Vec::with_capacity(raw_entries.len());
            for item in raw_entries {
                let id = item.string("id").ok_or("missing entry id")?;
                let edges = item
                    .contains("document")
                    .then(|| decode_edges(item, &contracts).ok())
                    .flatten();
                decoded.push((id, edges));
            }
            reverse_value(query, screens.len(), offset, limit, &decoded)
        }
    };
    let mut text = String::new();
    json::write_value(&value, &mut text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_compiler::{
        Options, Trust, compile_with_source_map,
        libraries::{Libraries, Library},
    };
    use std::collections::HashMap;

    fn compile_entry(source: &str, libraries: &Libraries) -> Option<Value> {
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let (compiled, _) = compile_with_source_map(source, &options, None, false).ok()?;
        let bytes = compiled.document.encoded().ok()?;
        let components: Vec<Value> = compiled
            .symbols
            .as_ref()
            .map(|symbols| symbols.calls.iter().map(|c| Value::string(&c.name)).collect())
            .unwrap_or_default();
        let has_symbols = !components.is_empty();
        let mut entry = Record::empty();
        entry.set(
            "document",
            Value::string(&loom_wire_bytes::encode_base64(&bytes)),
        );
        entry.set("components", Value::list(components));
        entry.set("symbols", Value::Bool(has_symbols));
        Some(Value::Record(entry))
    }

    fn slice(
        query: &str,
        screens: &[String],
        contracts: &[&str],
        offset: i64,
        limit: i64,
        batch: i64,
        compile: impl Fn(&str) -> Option<Value>,
    ) -> Result<Value, String> {
        let mut plan_req = Record::empty();
        plan_req.set("action", Value::string("plan"));
        plan_req.set("query", Value::string(query));
        plan_req.set(
            "screens",
            Value::list(screens.iter().map(|s| Value::string(s)).collect()),
        );
        plan_req.set("offset", Value::Int(offset));
        plan_req.set("limit", Value::Int(limit));
        plan_req.set("batch", Value::Int(batch));
        let plan = json::parse(&call(&Value::Record(plan_req))?).unwrap();
        let mut req = Record::empty();
        req.set("query", Value::string(query));
        req.set(
            "screens",
            Value::list(screens.iter().map(|s| Value::string(s)).collect()),
        );
        req.set(
            "contracts",
            Value::list(contracts.iter().map(|c| Value::string(c)).collect()),
        );
        req.set("offset", Value::Int(offset));
        req.set("limit", Value::Int(limit));
        if let Some(screen) = plan.string("forward") {
            req.set("entry", compile(screen).ok_or("Missing screen")?);
        } else {
            let items = plan
                .field("batch")
                .as_list()
                .unwrap()
                .iter()
                .map(|id| {
                    let name = id.as_str().unwrap();
                    let mut rec = Record::empty();
                    rec.set("id", Value::string(name));
                    if let Some(compiled) = compile(name) {
                        if let Some(map) = compiled.as_record() {
                            for (k, v) in map.iter() {
                                rec.set(k.as_ref(), v.clone());
                            }
                        }
                    }
                    Value::Record(rec)
                })
                .collect();
            req.set("entries", Value::list(items));
        }
        let text = call(&Value::Record(req))?;
        Ok(json::parse(&text).unwrap())
    }

    #[test]
    fn graph_pages_keep_screen_order_across_failures_and_limits() {
        let screens: Vec<String> = (100..240).map(|n| format!("screen{n}")).collect();
        let sources: HashMap<String, &str> = screens
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let source = if index % 7 == 0 {
                    "VStack { Text( }"
                } else if index % 3 == 0 {
                    "component Tag(label) { Text(label) }\nTag(label: \"a\")"
                } else {
                    "Text(\"b\")"
                };
                (id.clone(), source)
            })
            .collect();
        let libraries = Libraries::standard();
        let mut reversed = screens.clone();
        reversed.reverse();
        for limit in [1, 5, 200] {
            let mut offset = 0i64;
            let mut matches = Vec::new();
            let mut failures = 0i64;
            while (offset as usize) < screens.len() {
                let page = slice("Tag", &reversed, &[], offset, limit, 90, |id| {
                    compile_entry(sources[id], &libraries)
                })
                .unwrap();
                let users = page.field("users").as_list().unwrap();
                assert!(users.len() <= limit as usize);
                matches.extend(
                    users
                        .iter()
                        .map(|user| user.string("screen").unwrap().to_owned()),
                );
                failures += page.integer("errors").unwrap_or(0);
                let scanned = page.integer("scanned").unwrap();
                assert!((1..=90).contains(&scanned));
                offset += scanned;
                assert_eq!(
                    page.integer("next"),
                    ((offset as usize) < screens.len()).then_some(offset)
                );
            }
            assert_eq!(offset as usize, screens.len());
            assert_eq!(failures, 20);
            let expected: Vec<String> = screens
                .iter()
                .enumerate()
                .filter(|(i, _)| i % 7 != 0 && i % 3 == 0)
                .map(|(_, id)| id.clone())
                .collect();
            assert_eq!(matches, expected);
        }
        assert!(slice("Tag", &screens, &[], -1, 1, 1, |_| None).is_err());
        assert!(slice("", &screens, &[], 0, 1, 1, |_| None).is_err());
        assert!(slice("Tag", &screens, &[], 0, 0, 1, |_| None).is_err());
        let past = slice("Tag", &screens, &[], 500, 1, 1, |_| None).unwrap();
        assert_eq!(past.integer("scanned"), Some(0));
    }

    #[test]
    fn graph_sorts_forward_pages_and_matches_equivalent_function_names() {
        let libraries = Libraries::standard();
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let mut compiled = compile_with_source_map(
            "state z = 0\nstate a = 0\non last() { z = 1 }\non first() { a = 1 }\nText(\"Tea\")",
            &options,
            None,
            false,
        )
        .unwrap()
        .0;
        compiled.document.functions = vec!["shop.tea".into(), "shop.café".into()];
        let bytes = compiled.document.encoded().unwrap();
        let mut entry = Record::empty();
        entry.set(
            "document",
            Value::string(&loom_wire_bytes::encode_base64(&bytes)),
        );
        entry.set("components", Value::list(Vec::new()));
        entry.set("symbols", Value::Bool(false));
        let entry_val = Value::Record(entry);
        let screens = vec!["menu".to_owned()];
        let list = |page: &Value, key: &str| -> Vec<String> {
            page.field(key)
                .as_list()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        let first = slice("menu", &screens, &[], 0, 1, 1, |_| Some(entry_val.clone())).unwrap();
        assert_eq!(list(&first, "handlers"), vec!["first"]);
        assert_eq!(list(&first, "state"), vec!["a"]);
        assert_eq!(list(&first, "functions"), vec!["shop.café"]);
        assert_eq!(first.integer("next"), Some(1));
        let last = slice("menu", &screens, &[], 1, 1, 1, |_| Some(entry_val.clone())).unwrap();
        assert_eq!(list(&last, "functions"), vec!["shop.tea"]);
        assert_eq!(last.integer("next"), None);
        let reverse = slice(
            "shop.cafe\u{301}",
            &screens,
            &[],
            0,
            1,
            1,
            |_| Some(entry_val.clone()),
        )
        .unwrap();
        let users = reverse.field("users").as_list().unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(list(&users[0], "edges"), vec!["functions"]);
    }

    #[test]
    fn graph_extracts_contracts_sources_actions_writes_and_nested_ops() {
        let mut libraries = Libraries::standard();
        libraries.declare(
            Library::from_json(
                r#"{"name":"shop","functions":[{"name":"items","kind":"source"},{"name":"buy","kind":"action"},{"name":"sync","kind":"async"}]}"#,
            )
            .unwrap(),
        );
        let source = "\
import shop
state items = [] from shop.items()
state active = false
state count = 0
component Badge() { Text(\"ok\") }
on go() {
    if active {
        active = false
        shop.buy()
    } else {
        withAnimation { count = 1 }
        await shop.sync()
    }
}
Badge()";
        let screens = vec!["s".to_owned()];
        let page = slice("s", &screens, &["Badge"], 0, 20, 1, |_| {
            compile_entry(source, &libraries)
        })
        .unwrap();
        let list = |key: &str| -> Vec<String> {
            page.field(key)
                .as_list()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(page.field("symbols"), &Value::Bool(true));
        assert_eq!(list("contracts"), vec!["Badge"]);
        assert_eq!(list("components"), vec!["Badge"]);
        assert_eq!(list("sources"), vec!["shop.items"]);
        assert_eq!(list("actions"), vec!["shop.buy", "shop.sync"]);
        assert_eq!(list("writes"), vec!["active", "count"]);
        assert_eq!(list("libraries"), vec!["shop"]);
        assert_eq!(list("handlers"), vec!["go"]);
    }
}
