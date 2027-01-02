#![forbid(unsafe_code)]

mod browser;
pub(crate) mod screens;
pub(crate) mod documentation;
pub(crate) mod editor;

use crate::{LoomBridgeAnswer, bytes};
use loom_compiler::{Record, Value, json, service};
use loom_runtime::session::{Input, packet};

type Ask<'a> = &'a dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>;

fn fixture_value(input: Input<'_>, depth: usize, remaining: &mut usize) -> Option<Value> {
    *remaining = remaining.checked_sub(1)?;
    Some(match input {
        Input::Null => Value::Null,
        Input::Bool(b) => Value::Bool(b),
        Input::Int(i) => Value::Int(i),
        Input::Double(d) if d.is_finite() => Value::Double(d),
        Input::Text(s) => {
            *remaining = remaining.checked_sub(s.len())?;
            Value::string(s)
        }
        Input::List(items) => {
            let depth = depth.checked_sub(1)?;
            Value::list(
                items
                    .iter()
                    .map(|&item| fixture_value(item, depth, remaining))
                    .collect::<Option<_>>()?,
            )
        }
        Input::Record(fields) => {
            let depth = depth.checked_sub(1)?;
            let pairs = fields.iter().map(|&(key, item)| {
                *remaining = remaining.checked_sub(key.len())?;
                Some((key.into(), fixture_value(item, depth, remaining)?))
            });
            let record = Record::from_pairs(pairs.collect::<Option<Vec<_>>>()?);
            if record.len() != fields.len() {
                return None;
            }
            Value::Record(record)
        }
        Input::Rows(_) | Input::Double(_) => return None,
    })
}

fn fixture_reply(data: &[u8]) -> Option<Value> {
    const MAX_OVERHEAD: usize = size_of::<u32>() + size_of::<u64>();
    if data.len() > 4 + json::BYTE_LIMIT + MAX_OVERHEAD * json::NODE_LIMIT {
        return None;
    }
    let mut remaining = json::BYTE_LIMIT;
    packet::unpacked(data, json::NODE_LIMIT, |input| {
        fixture_value(input, json::DEPTH_LIMIT, &mut remaining)
    })?
}

pub(crate) fn request(input: &[u8], ask: Ask<'_>) -> LoomBridgeAnswer {
    if let Some(input) = input.strip_prefix(&[0]) {
        return bytes(|| editor::query(input, ask));
    }
    if !input.contains(&b'\n')
        && let Some(value) = json::read(input, 16, 2, true)
        && let Some(config) = value.as_record()
    {
        match config.get("operation").and_then(Value::as_str) {
            Some("build") => return bytes(|| screens::build(config, ask)),
            Some("completionIndex") => return editor::index(ask),
            Some("editorColors") => {
                return crate::code_editor::chrome(config.get("dark") == Some(&Value::Bool(true)));
            }
            Some("valueText") => {
                return ask(3, Vec::new()).map_or(crate::REFUSED_ANSWER, |value| crate::code_editor::literal(&value));
            }
            Some("scaling") => return crate::vectors::scaling(ask(3, Vec::new())),
            Some("drawing") => return crate::svg::compile(config.get("limits"), ask(3, Vec::new())),
            Some(
                name @ ("builtinModule" | "digest" | "preludeSections" | "preludeNames"),
            ) => {
                return bytes(|| {
                    screens::source(name, str::from_utf8(&ask(3, Vec::new())?).ok()?)
                });
            }
            Some("demoModel") => return bytes(|| Some(loom_render::scene_pictures::demo_model(false))),
            Some("demoRobot") => {
                let binary = config.get("binary") == Some(&Value::Bool(true));
                return bytes(|| Some(loom_gltf::robot(binary)));
            }
            Some("documentIndex") => return documentation::index(config, ask),
            Some("documentQuery") => return documentation::query(config, ask),
            _ => {}
        }
    }
    let validate = |kind, bytes: Vec<u8>| {
        if kind == 4 {
            loom_runtime::document::decode(&bytes, loom_runtime::binary::DecodeProfile::Standard).ok()?;
            Some(Vec::new())
        } else {
            ask(kind, bytes)
        }
    };
    let ask: Ask<'_> = &validate;
    #[cfg(feature = "language-server")]
    {
        let host = service::FixtureHost {
            reply: fixture_reply,
            compute: loom_tools::runner::values::compute,
        };
        bytes(|| service::request_with_fixture_host(input, ask, host))
    }
    #[cfg(not(feature = "language-server"))]
    bytes(|| service::request_with_fixture_reply(input, ask, fixture_reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "language-server")]
    #[test]
    fn fixture_values_and_expectation_messages_use_the_same_formats() {
        let run = |operation: &str, source: &str| {
            let source = json::encode(&Value::string(source)).unwrap();
            let input = format!(r#"{{"operation":"{operation}","source":{source}}}"#);
            let reply = result(request(input.as_bytes(), &|_, _| panic!("unexpected host call")));
            let json = json::read(&reply, 16, 8, true).unwrap();
            let record = json.as_record().unwrap();
            record.get("text").and_then(Value::as_str).unwrap().to_owned()
        };
        let date = r#"formatDatePattern(0, "yyyy-MM-dd HH:mm", "en_US", "UTC")"#;
        assert_eq!(run("evaluate", date), r#""1970-01-01 00:00""#);
        let percent = r#"formatPercent(0.5, 0, "en_US")"#;
        assert_eq!(run("evaluate", percent), r#""50%""#);
        assert_eq!(run("evaluate", r#"dateParts(0, "UTC").year"#), "1970");
        let message = run("failure", &format!(r#"{date} == "later""#));
        assert!(
            message.ends_with(r#" is "1970-01-01 00:00", expected "later""#),
            "{message}"
        );
    }

    #[test]
    fn a_page_test_names_keys_like_the_page() {
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        for (source, symbols, names) in [
            (
                r#"keyLabel("Search (⌘K)")"#,
                r#""Search (⌘K)""#,
                if cfg!(target_os = "android") {
                    r#""Search""#
                } else {
                    r#""Search (Ctrl+K)""#
                },
            ),
            (
                r#""Search (" + keyLabel("⌥⌘J") + ")""#,
                r#""Search (⌥⌘J)""#,
                r#""Search (Ctrl+Alt+J)""#,
            ),
            (r#"keyLabel("Search")"#, r#""Search""#, r#""Search""#),
            ("keyLabel(1)", "null", "null"),
        ] {
            let source = json::encode(&Value::string(source)).unwrap();
            for operation in ["evaluate", "constant"] {
                let input = format!(r#"{{"operation":"{operation}","source":{source}}}"#);
                let reply =
                    result(request(input.as_bytes(), &|_, _| panic!("unexpected host call")));
                let json = json::read(&reply, 16, 8, true).unwrap();
                let text = json
                    .as_record()
                    .unwrap()
                    .get("text")
                    .and_then(Value::as_str);
                assert_eq!(
                    text,
                    Some(if apple { symbols } else { names }),
                    "{operation} {source}"
                );
            }
        }
    }

    #[test]
    fn fixture_round_trip_preserves_the_host_number_kinds() {
        let input = br#"{"operation":"evaluate","source":"measure([4, 4.0, -0.0])","functions":["measure"]}"#;
        let bytes = loom_compiler::service::request_with_fixture_reply(
            input,
            &|kind, data| {
                assert_eq!(kind, 3);
                assert_eq!(data, br#"["measure",[4,4.0,-0.0]]"#);
                let mut answer = b"LPI1\x07\x01\0\0\0\x01\0\0\0x\x06\x03\0\0\0\x03".to_vec();
                answer.extend(i64::MAX.to_le_bytes());
                answer.push(4);
                answer.extend(4.0_f64.to_le_bytes());
                answer.push(4);
                answer.extend((-0.0_f64).to_le_bytes());
                Some(answer)
            },
            fixture_reply,
        )
        .unwrap();
        let reply = json::read(&bytes, 16, 8, true).unwrap();
        let text = reply
            .as_record()
            .unwrap()
            .get("text")
            .and_then(Value::as_str);
        assert_eq!(text, Some(r#"{"x":[9223372036854775807,4.0,-0.0]}"#));
        let legacy = loom_compiler::service::request_with_fixture_reply(
            input,
            &|_, _| Some(b"[4]".to_vec()),
            fixture_reply,
        )
        .unwrap();
        let reply = json::read(&legacy, 16, 8, true).unwrap();
        assert_eq!(
            reply
                .as_record()
                .unwrap()
                .get("text")
                .and_then(Value::as_str),
            Some("[4]")
        );
    }

    #[test]
    fn fixture_packets_require_one_complete_bounded_value() {
        let mut number = b"LPI1\x04".to_vec();
        number.extend(f64::INFINITY.to_le_bytes());
        assert!(fixture_reply(&number).is_none());
        assert!(fixture_reply(b"LPI1\x03\x01").is_none());
        assert!(fixture_reply(b"LPI1\0\0").is_none());
        assert!(fixture_reply(b"LPI1\x05\x01\0\0\0\xff").is_none());
        assert!(fixture_reply(b"LPI1\x07\x02\0\0\0\x01\0\0\0x\0\x01\0\0\0x\0").is_none());
        let nested = |n| [b"LPI1".to_vec(), b"\x06\x01\0\0\0".repeat(n), vec![0]].concat();
        assert!(fixture_reply(&nested(json::DEPTH_LIMIT)).is_some());
        assert!(fixture_reply(&nested(json::DEPTH_LIMIT + 1)).is_none());
        let list = |n: usize| {
            [
                b"LPI1\x06".to_vec(),
                (n as u32).to_le_bytes().to_vec(),
                vec![0; n],
            ]
            .concat()
        };
        assert!(fixture_reply(&list(json::NODE_LIMIT - 1)).is_some());
        assert!(fixture_reply(&list(json::NODE_LIMIT)).is_none());
        let text = |n: usize| {
            [
                b"LPI1\x05".to_vec(),
                (n as u32).to_le_bytes().to_vec(),
                vec![b'a'; n],
            ]
            .concat()
        };
        assert!(fixture_reply(&text(json::BYTE_LIMIT - 1)).is_some());
        assert!(fixture_reply(&text(json::BYTE_LIMIT)).is_none());
    }

    fn result(answer: LoomBridgeAnswer) -> Vec<u8> {
        let data = crate::find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        (*data).clone()
    }

    #[test]
    fn build_operation_routes_through_compiler_request() {
        let missing = result(request(br#"{"operation":"build"}"#, &|_, _| None));
        let line = missing.split(|&b| b == b'\n').next().unwrap();
        let reply = json::read(line, 16, 4, true).unwrap();
        assert_eq!(
            reply.as_record().unwrap().get("error").and_then(Value::as_str),
            Some("missing build identity")
        );
    }

    #[test]
    fn kept_indexes_answer_named_requests_until_they_are_freed_once() {
        let index = |previous: u64| {
            let documents = b"LPI1\x07\x01\0\0\0\x08\0\0\0sections\x06\0\0\0\0";
            let input = format!(r#"{{"operation":"documentIndex","documents":{previous}}}"#);
            request(input.as_bytes(), &|kind, _| (kind == 3).then(|| documents.to_vec()))
        };
        let question = b"LPI1\x06\x07\0\0\0\0\0\0\x03\0\0\0\0\0\0\0\0\0\0\x06\0\0\0\0";
        let query = |id: u64| {
            let input = format!(r#"{{"operation":"documentQuery","documents":{id}}}"#);
            result(request(input.as_bytes(), &|_, _| Some(question.to_vec())))
        };
        let first = index(0);
        let second = index(first.id);
        assert_eq!((first.state, second.state), (crate::DONE, crate::DONE));
        assert!(crate::free(first.id) && !crate::free(first.id));
        assert!(query(first.id).is_empty());
        assert_eq!(query(second.id), [0; 4]);
        assert!(crate::free(second.id) && !crate::free(second.id));

        let config = br#"{"name":"Loom","trust":2,"keys":[],"libraries":[]}"#;
        let named = br#"{"operation":"completionIndex"}"#;
        let editor = request(named, &|_, _| Some(config.to_vec()));
        assert_eq!(editor.state, crate::DONE);
        assert!(crate::free(editor.id) && !crate::free(editor.id));
        assert_eq!(request(named, &|_, _| None), crate::REFUSED_ANSWER);
    }

    #[test]
    fn the_editor_asks_for_its_colors_and_the_text_of_a_value_by_name() {
        for (dark, canvas) in [(false, 0xF4F4F4), (true, 0x101820)] {
            let input = format!(r#"{{"operation":"editorColors","dark":{dark}}}"#);
            let reply = result(request(input.as_bytes(), &|_, _| panic!("unexpected host call")));
            let colors = json::read(&reply, 512, 4, true).unwrap();
            let color = colors.as_record().and_then(|colors| colors.get("groupedBackground"));
            let color = color.and_then(Value::as_record).unwrap();
            assert_eq!(color.get("hex"), Some(&Value::Int(canvas)));
        }
        let text = br#"{"operation":"valueText"}"#;
        let list = b"LPI1\x06\x02\0\0\0\x05\x05\0\0\0alpha\x03\x02\0\0\0\0\0\0\0";
        let answer = |packet: &[u8]| request(text, &|kind, _| (kind == 3).then(|| packet.to_vec()));
        assert_eq!(result(answer(list)), br#"["alpha", 2]"#);
        assert_ne!(answer(b"broken").state, crate::DONE);
        assert_eq!(request(text, &|_, _| None), crate::REFUSED_ANSWER);
    }

    #[test]
    fn the_sample_models_are_asked_for_by_name() {
        let run = |input: &str| result(request(input.as_bytes(), &|_, _| panic!("unexpected host call")));
        let model = loom_render::scene_pictures::demo_model(false);
        assert_eq!(run(r#"{"operation":"demoModel"}"#), model);
        assert_eq!(run(r#"{"operation":"demoRobot","binary":true}"#), loom_gltf::robot(true));
        assert_eq!(run(r#"{"operation":"demoRobot"}"#), loom_gltf::robot(false));
    }

    #[test]
    fn a_drawing_and_the_parts_of_a_prelude_are_asked_for_by_name() {
        let run = |input: &str, source: &[u8]| {
            request(input.as_bytes(), &|kind, _| (kind == 3).then(|| source.to_vec()))
        };
        let limits = |numbers: &str| format!(r#"{{"operation":"drawing","limits":[{numbers}]}}"#);
        let drawn = result(run(&limits("9, 9, 9, 9, 9, 9, 9, 99, 9"), b"<svg viewBox='0 0 9 9'/>"));
        assert_eq!(drawn[0], 0);
        assert_eq!(result(run(&limits("9, 9, 9, 9, 9, 9, 9, 9, 9"), b"<svg viewBox='0 0 9 9'/>"))[0], 1);
        for numbers in ["9, 9, 9, 9, 9, 9, 9, 99", "-1, 9, 9, 9, 9, 9, 9, 99, 9"] {
            assert_ne!(run(&limits(numbers), b"<svg/>").state, crate::DONE);
        }

        let scaling = |source: &[u8]| run(r#"{"operation":"scaling"}"#, source);
        assert_eq!(result(scaling(b"<svg/>")), [0]);
        assert_eq!(result(scaling(br#"<svg data-loom-scaling="raster"/>"#)), [1]);
        for source in [&br#"<svg data-loom-scaling="other"/>"#[..], b"\xff"] {
            assert_ne!(scaling(source).state, crate::DONE);
        }

        let ask = |name: &str, text: &str| {
            let reply = result(run(&format!(r#"{{"operation":"{name}"}}"#), text.as_bytes()));
            String::from_utf8_lossy(&reply).replace(|c: char| c.is_control(), " ")
        };
        let base = "let inset = 8\ncomponent Card() { Text(inset) }";
        assert_eq!(ask("digest", "abc"), "e71fa2190541574b");
        assert_eq!(ask("preludeSections", base), "");
        assert!(ask("preludeSections", &format!("{base}\n//@family chat\nlet a = 1")).contains("chat"));
        assert!(ask("preludeNames", base).contains("Card"));
        assert!(ask("builtinModule", "loom:vec2").starts_with("func add("));
        assert_ne!(run(r#"{"operation":"builtinModule"}"#, b"loom:unknown").state, crate::DONE);
        for name in ["builtinModule", "digest", "preludeSections", "preludeNames"] {
            let named = format!(r#"{{"operation":"{name}"}}"#);
            assert_ne!(run(&named, b"\xff").state, crate::DONE, "{name}");
        }
    }
}
