#![forbid(unsafe_code)]

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/scenario.rs"]
#[allow(dead_code)]
mod scenario;

#[cfg(feature = "language-server")]
use loom_tools::{demo, scenario};
#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/demo.rs"]
mod demo;

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/budget/limits.rs"]
mod budget;
mod budgets;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/agent/catalog.rs"]
mod tool_catalog;
#[cfg(feature = "language-server")]
use loom_tools::agent::catalog as tool_catalog;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/theme_export.rs"]
mod theme_export;
#[cfg(feature = "language-server")]
use loom_tools::theme_export;
mod themes;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/elements/query/mod.rs"]
mod elements_query;
#[cfg(feature = "language-server")]
use loom_tools::elements::query as elements_query;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/runner/deliveries.rs"]
mod deliveries;
mod scenarios;
#[cfg(feature = "page-tests")]
mod live;
mod mocks;
mod mockups;
mod manifest;
mod sheets;
mod repair;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/runner/graph/edges.rs"]
mod graph_edges;
#[cfg(feature = "language-server")]
use loom_tools::runner::graph::edges as graph_edges;
mod graph;
#[cfg(feature = "language-server")]
use loom_tools::budget;
#[cfg(feature = "language-server")]
use loom_tools::runner::deliveries;

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/find/matching.rs"]
mod matching;
#[cfg(feature = "language-server")]
use loom_tools::find as matching;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/recording.rs"]
mod recording;
#[cfg(feature = "language-server")]
use loom_tools::recording;
mod recordings;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code, unused_imports)]
#[path = "../../tools/src/inspector/mod.rs"]
mod inspector;
#[cfg(feature = "language-server")]
use loom_tools::inspector;
mod inspect_server;

#[cfg(all(test, feature = "page-tests"))]
#[path = "../../tools/tests/support/mod.rs"]
mod support;
#[cfg(feature = "page-tests")]
mod profiles;
#[cfg(feature = "page-tests")]
mod runs;

fn table(
    request: &loom_compiler::Value,
) -> Result<std::collections::HashMap<String, String>, String> {
    use loom_compiler::language::Fields;
    request
        .field("strings")
        .as_record()
        .ok_or("missing strings")?
        .iter()
        .map(|(k, v)| {
            Ok((
                k.to_string(),
                v.as_str().ok_or("invalid localized string")?.to_string(),
            ))
        })
        .collect()
}

fn matches(request: &loom_compiler::Value) -> Result<String, String> {
    use loom_compiler::{Value, json, language::Fields};
    let limit = request.integer("limit").unwrap_or(15).max(0) as usize;
    let query = request.string("query").ok_or("missing query")?;
    let strings = table(request)?;
    let rows = matching::matching(query, &strings, limit)
        .into_iter()
        .map(|(key, value)| Value::list(vec![Value::string(key), Value::string(value)]))
        .collect();
    let mut text = String::new();
    json::write_value(&Value::list(rows), &mut text);
    Ok(text)
}

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/runner/steps.rs"]
mod steps;
#[cfg(feature = "language-server")]
use loom_tools::runner::steps;
mod edits;
mod fixtures;

#[cfg(not(feature = "language-server"))]
#[path = "../../tools/src/runner/contract_rules.rs"]
mod contract_rules;
#[cfg(feature = "language-server")]
use loom_tools::runner::contract_rules;
mod contracts;

#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/files.rs"]
mod files;
#[cfg(feature = "language-server")]
use loom_tools::files;

fn inspect_query(request: &loom_compiler::Value) -> Result<String, String> {
    use loom_compiler::{Value, json, language::Fields};
    let rows = request.field("rows").as_list().ok_or("missing rows")?;
    let selector = request.string("selector").ok_or("missing selector")?;
    let tokens = request.integer("tokens").unwrap_or(2000);
    let answer = elements_query::find(rows, selector, tokens)?;
    let mut text = String::new();
    json::write_value(&Value::Record(answer), &mut text);
    Ok(text)
}

fn inspect_validate(request: &loom_compiler::Value) -> Result<String, String> {
    use loom_compiler::{Value, json, language::Fields};
    let rows = request.field("rows").as_list().ok_or("missing rows")?;
    let area = elements_query::numbers(request.field("safeArea")).ok_or("missing safeArea")?;
    let dark = request.field("dark").is_truthy();
    let spacing: Vec<i64> = match request.field("spacing").as_list() {
        Some(list) => list.iter().filter_map(Value::as_int).collect(),
        None => elements_query::DEFAULT_SPACING.to_vec(),
    };
    let issues = elements_query::validate(rows, area, dark, &spacing);
    let mut text = String::new();
    json::write_value(&Value::list(issues), &mut text);
    Ok(text)
}

pub(crate) fn request(kind: u64, input: &[u8]) -> crate::LoomBridgeAnswer {
    use loom_compiler::language::Fields;
    use std::sync::Mutex;
    if kind == 5 {
        let request = loom_compiler::json::read(input, 65_536, 8, true);
        if let Some(request) = request.as_ref().filter(|r| r.string("action") == Some("recordingOpen")) {
            return recordings::open(request);
        }
        if request.as_ref().is_some_and(|r| r.string("action") == Some("mockOpen")) {
            return mocks::open();
        }
        if request.as_ref().is_some_and(|r| r.string("action") == Some("inspectorOpen")) {
            return inspect_server::open();
        }
        #[cfg(feature = "page-tests")]
        if let Some(request) = request.as_ref().filter(|r| r.string("action") == Some("open")) {
            return live::open(request);
        }
        return crate::keep(|_| 0, || {
            let request = request?;
            demo::Transfer::open(
                request.string("folder")?,
                request.string("revision")?,
                request.field("reuse").is_truthy(),
            ).map(Mutex::new)
        });
    }
    crate::bytes(|| {
        if kind == 8 {
            let chord = loom_runtime::controls::keyboard::KeyChord::parse(std::str::from_utf8(input).ok()?)?;
            let mut bytes = Vec::with_capacity(14 + chord.key.len());
            bytes.extend(chord.code.to_le_bytes());
            bytes.extend(chord.modifiers.to_le_bytes());
            bytes.extend((chord.character as u32).to_le_bytes());
            bytes.extend((chord.key.len() as u32).to_le_bytes());
            bytes.extend(chord.key.as_bytes());
            return Some(bytes);
        }
        if kind == 6 {
            let (header, body) = input.split_first_chunk()?;
            let id = u64::from_le_bytes(*header);
            if let Some(reply) = inspect_server::reply(id, body) {
                return Some(reply);
            }
            let transfer = crate::find::<Mutex<demo::Transfer>>(id)?;
            let (path, bytes) = body.split_at_checked(body.iter().position(|b| *b == 0)?)?;
            return transfer.lock().ok()?.next(std::str::from_utf8(path).ok()?, &bytes[1..]);
        }
        #[cfg(feature = "page-tests")]
        if kind == 4 {
            return live::input(input);
        }
        if kind == 2 {
            return if input.is_empty() { manifest::standard() } else { manifest::invocation(input) };
        }
        let result = if kind == 3 {
            fixtures::plan(input)?
        } else if kind == 7 {
            fixtures::on_page(input)?
        } else if kind == 1 {
            use loom_compiler::language::Fields;
            let request = loom_compiler::json::read(input, 2_000_032, 52, true)?;
            if request.string("operation") == Some("readBytes") {
                return Some(read_bytes_reply(&request));
            }
            match request.string("operation")? {
                #[cfg(feature = "page-tests")]
                operation @ ("hostProfile" | "library") => match profiles::packed(&request, operation) {
                    Ok(bytes) => return Some(bytes),
                    Err(error) => Err(error),
                },
                "toolSpecs" => Ok(tool_catalog::bind(&request)),
                #[cfg(feature = "page-tests")]
                "live" => live::call(&request),
                "mock" => mocks::call(&request),
                "inspector" => inspect_server::call(&request),
                "mockup" => mockups::call(&request),
                "step" => fixtures::call(&request),
                "contracts" => contracts::call(&request),
                "query" => inspect_query(&request),
                "validate" => inspect_validate(&request),
                _ => return None,
            }
        } else {
            std::thread::scope(|scope| {
                // The runner's questions to the host's page are answered here, on the caller's thread.
                #[cfg(feature = "page-tests")]
                let (questions, asked) = std::sync::mpsc::channel::<runs::Question>();
                let worker = std::thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, move || {
                        use loom_compiler::language::Fields;
                        let request = loom_compiler::json::read(input, 2_000_032, 52, true)?;
                        if request.string("operation") == Some("demo") {
                            return Some(demo::request(&request).map(|value| {
                                let mut result = String::new();
                                loom_compiler::json::write_value(&value, &mut result);
                                result
                            }));
                        }
                        if request.string("operation") == Some("edits") {
                            return Some(edits::call(&request));
                        }
                        if request.string("operation") == Some("sheet") {
                            return Some(sheets::call(&request));
                        }
                        if request.string("operation") == Some("repair") {
                            return Some(repair::call(&request));
                        }
                        if request.string("operation") == Some("recording") {
                            return Some(recordings::call(&request));
                        }
                        if request.string("operation") == Some("budget") {
                            return Some(budgets::call(&request));
                        }
                        if request.string("operation") == Some("graph") {
                            return Some(graph::call(&request));
                        }
                        if request.string("operation") == Some("scenario") {
                            return Some(scenarios::call(&request));
                        }
                        if let Some(result) = themes::call(&request) {
                            return Some(result);
                        }
                        if request.string("operation") == Some("matches") {
                            return Some(matches(&request));
                        }
                        #[cfg(feature = "page-tests")]
                        if let Some(result) = profiles::call(&request) {
                            return Some(result);
                        }
                        #[cfg(feature = "page-tests")]
                        if let Some(result) = runs::call(&request, &questions) {
                            return Some(result);
                        }
                        None
                    })
                    .ok()?;
                // Ends when the runner has dropped its end of the channel.
                #[cfg(feature = "page-tests")]
                asked.into_iter().for_each(runs::Question::answer);
                worker.join().ok()?
            })?
        };
        let (status, body) = match result {
            Ok(body) => (0, body),
            Err(message) => (1, message),
        };
        let mut reply = Vec::with_capacity(body.len() + 1);
        reply.push(status);
        reply.extend_from_slice(body.as_bytes());
        Some(reply)
    })
}

fn read_bytes_reply(request: &loom_compiler::Value) -> Vec<u8> {
    use loom_compiler::language::Fields;
    let outcome = (|| -> Result<Vec<u8>, String> {
        let path = request.string("path").ok_or("missing path")?;
        let limit = request
            .integer("limit")
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("invalid limit")?;
        files::bytes(std::path::Path::new(path), limit, false)
    })();
    match outcome {
        Ok(bytes) => {
            let mut reply = Vec::with_capacity(bytes.len() + 1);
            reply.push(0);
            reply.extend_from_slice(&bytes);
            reply
        }
        Err(message) => {
            let mut reply = Vec::with_capacity(message.len() + 1);
            reply.push(1);
            reply.extend_from_slice(message.as_bytes());
            reply
        }
    }
}

#[test]
fn string_search_ranks_all_words_before_limiting_results() {
    use loom_compiler::{Record, Value};
    let mut request = Record::empty();
    let items = [
        ("Chat.Pin", "A"), ("Chat.PinRow", "B"), ("Pin.Chat", "C"),
        ("Chat", "Pin"), ("Room", "Chat Pin"), ("Chat.Title", "Other"),
        ("Café", "Écran"), ("Écran", "Cafe\u{301}"),
    ];
    request.set("strings", Value::Record(Record::from_pairs(items.map(|(k, v)| (k.into(), Value::string(v))))));
    for (query, limit, keys) in [
        ("CHAT.Pin", 9, &["Chat.Pin", "Chat.PinRow", "Pin.Chat", "Chat", "Room"][..]),
        ("chat pin", 2, &["Chat.Pin", "Pin.Chat"]),
        (" . ", 9, &[]),
        ("cafe\u{301}", 2, &["Café", "Écran"]),
    ] {
        request.set("query", Value::string(query));
        request.set("limit", Value::Int(limit));
        let found = matches(&Value::Record(request.clone())).unwrap();
        let rows = loom_compiler::json::parse(&found).unwrap();
        let actual = rows.as_list().unwrap().iter().map(|row| row.as_list().unwrap()[0].as_str().unwrap());
        assert_eq!(actual.collect::<Vec<_>>(), keys);
    }
}

#[test]
fn string_search_clamps_signed_host_limits() {
    use loom_compiler::{Record, Value};
    let mut request = Record::empty();
    request.set("query", Value::string("cHaT"));
    request.set("strings", Value::Record(Record::from_pairs([("CHAT".into(), Value::string("root"))])));
    for limit in [i64::MIN, -1, 0, i64::MAX] {
        request.set("limit", Value::Int(limit));
        let found = matches(&Value::Record(request.clone())).unwrap();
        assert_eq!(found, if limit <= 0 { "[]" } else { r#"[["CHAT","root"]]"# });
    }
}

#[cfg(test)]
mod read_bytes_tests {
    use super::*;
    use loom_compiler::{Record, Value};

    #[test]
    fn read_bytes_returns_raw_bytes_and_enforces_limits() {
        let dir = std::env::temp_dir().join(format!("loom-read-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.bin");
        let payload = [0xffu8, 0xfe, 0x61, 0x00];
        std::fs::write(&file, payload).unwrap();
        let empty = dir.join("empty.bin");
        std::fs::write(&empty, []).unwrap();

        let call = |path: &std::path::Path, limit: i64| {
            let mut rec = Record::empty();
            rec.set("path", Value::string(&path.to_string_lossy()));
            rec.set("limit", Value::Int(limit));
            read_bytes_reply(&Value::Record(rec))
        };

        let ok = call(&file, 16);
        assert_eq!(ok[0], 0);
        assert_eq!(&ok[1..], &payload);

        let too_big = call(&file, 2);
        assert_eq!(too_big[0], 1);
        assert_eq!(std::str::from_utf8(&too_big[1..]).unwrap(), "Invalid file size or type");

        let zero = call(&empty, 16);
        assert_eq!(zero[0], 1);

        let folder = call(&dir, 16);
        assert_eq!(folder[0], 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
