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

fn screens(root: &str) -> String {
    use loom_compiler::{Record, Value, json};
    let screens = files::screens(std::path::Path::new(root), true);
    let mut text = String::new();
    let names = screens.iter().filter(|(_, path)| {
        path.strip_prefix(root).is_ok_and(|relative| relative.components().count() == 6)
    }).map(|(id, path)| (id.as_str().into(), Value::string(&path.to_string_lossy())));
    json::write_value(&Value::Record(Record::from_pairs(names)), &mut text);
    text
}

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

fn mock_bind(request: &loom_compiler::Value) -> Result<String, String> {
    use loom_compiler::{Record, Value, json, language::Fields};
    let live = request.field("live").is_truthy();
    let scripts = request.field("scripts").as_record().ok_or("missing scripts")?;
    let compiled = scripts
        .iter()
        .map(|(name, script)| (name.clone(), deliveries::bind_script(script, live)));
    let mut text = String::new();
    json::write_value(&Value::Record(Record::from_pairs(compiled)), &mut text);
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
        if kind == 6 {
            let (header, body) = input.split_first_chunk()?;
            let transfer = crate::find::<Mutex<demo::Transfer>>(u64::from_le_bytes(*header))?;
            let (path, bytes) = body.split_at_checked(body.iter().position(|b| *b == 0)?)?;
            return transfer.lock().ok()?.next(std::str::from_utf8(path).ok()?, &bytes[1..]);
        }
        #[cfg(feature = "page-tests")]
        if kind == 4 {
            return live::input(input);
        }
        if kind == 2 {
            return manifest::standard();
        }
        let result = if kind == 3 {
            fixtures::plan(input)?
        } else if kind == 7 {
            fixtures::on_page(input)?
        } else if kind == 1 {
            use loom_compiler::language::Fields;
            let request = loom_compiler::json::read(input, 2_000_032, 12, true)?;
            if request.string("operation") == Some("readBytes") {
                return Some(read_bytes_reply(&request));
            }
            match request.string("operation")? {
                "toolSpecs" => Ok(tool_catalog::bind(&request)),
                #[cfg(feature = "page-tests")]
                "live" => live::call(&request),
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
                        if request.string("operation") == Some("screens") {
                            return Some(Ok(screens(request.string("root")?)));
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
                        if request.string("operation") == Some("mockBind") {
                            return Some(mock_bind(&request));
                        }
                        #[cfg(feature = "page-tests")]
                        if let Some(result) = profiles::call(&request) {
                            return Some(result);
                        }
                        #[cfg(feature = "page-tests")]
                        if let Some(result) = runs::call(&request, &questions) {
                            return Some(result);
                        }
                        #[cfg(feature = "language-server")]
                        return Some(hosted::call(&request));
                        #[cfg(not(feature = "language-server"))]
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

#[cfg(feature = "language-server")]
mod hosted {
    use super::runs::{environment, field};
    use loom_compiler::{Trust, Value, command};
    use loom_tools::protocol::{Fields, encode, object};
    use std::path::Path;

    fn words(request: &Value, key: &str) -> Result<Vec<String>, String> {
        request
            .field(key)
            .as_list()
            .ok_or_else(|| format!("missing {key}"))?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(String::from)
                    .ok_or_else(|| format!("invalid {key}"))
            })
            .collect()
    }

    pub(super) fn call(request: &Value) -> Result<String, String> {
        let directory = || field(request, "directory").map(Path::new);
        match field(request, "operation")? {
            "arguments" => {
                use loom_tools::arguments::Arguments;
                let args = words(request, "arguments")?;
                let command = field(request, "command")?;
                let program = field(request, "program")?;
                let (parsed, _) = Arguments::for_host(command, &args, program, false)?;
                let list =
                    |items: Vec<&str>| Value::list(items.into_iter().map(Value::string).collect());
                let trust = match parsed.trust()? {
                    Trust::Untrusted => 0,
                    Trust::User => 1,
                    Trust::App => 2,
                };
                let values = loom_compiler::Record::from_pairs(
                    parsed
                        .values
                        .into_iter()
                        .map(|(key, value)| (key.into(), Value::string(value))),
                );
                Ok(encode(&object([
                    ("positionals", list(parsed.words)),
                    ("trust", Value::Int(trust)),
                    ("values", Value::Record(values)),
                    ("libraries", list(parsed.libraries)),
                ])))
            }
            "compile" => {
                let args = words(request, "arguments")?;
                let (input, options) = args.split_first().ok_or("missing input")?;
                let env = environment(request)?;
                let profile =
                    command::host_profile(env.libraries, env.prelude, env.modules.into_iter());
                let out = command::compile_document(
                    &profile,
                    directory()?,
                    input,
                    options,
                    std::iter::empty(),
                    loom_tools::driver::validate_bundled,
                )
                .map_err(|e| e.to_string())?;
                Ok(encode(&object([
                    ("exitCode", Value::Int(out.status.into())),
                    ("stdout", Value::string(&out.stdout)),
                    ("stderr", Value::string(&out.stderr)),
                ])))
            }
            "usage" => Ok(loom_tools::arguments::help(
                field(request, "command")?,
                &words(request, "flags")?,
                request.field("developer").is_truthy(),
            )),
            "launch" => Ok(loom_tools::arguments::launch(
                &words(request, "arguments")?,
                directory()?,
                field(request, "command")?,
                &words(request, "flags")?,
            ).unwrap_or_else(|| "null".to_owned())),
            _ => Err("unknown tool operation".into()),
        }
    }

    #[test]
    fn arguments_return_the_checked_trust_level() {
        use loom_compiler::json;
        let parse = |args: &[&str]| {
            let request = object([
                ("operation", Value::string("arguments")),
                ("command", Value::string("tree")),
                ("program", Value::string("loom")),
                ("arguments", Value::list(args.iter().map(|s| Value::string(s)).collect())),
            ]);
            call(&request).map(|reply| json::read(reply.as_bytes(), 32, 4, true).unwrap())
        };
        assert_eq!(parse(&["card"]).unwrap().integer("trust"), Some(2));
        for (level, name) in ["untrusted", "user", "app"].into_iter().enumerate() {
            let reply = parse(&["card", "--trust", name]).unwrap();
            assert_eq!(reply.integer("trust"), Some(level as i64));
        }
        assert_eq!(
            parse(&["card", "--trust", "unknown"]).unwrap_err(),
            "--trust takes untrusted, user or app"
        );
    }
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
