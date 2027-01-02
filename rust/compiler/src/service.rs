mod editor;
pub use editor::token_values;
mod fixtures;
mod composition;
use crate::{
    CompileError, Compiled, DocumentFunction, ModuleSource, Options, Prelude, Record, SourceMap, SourceSite,
    ThemeVocabulary, Trust, Value,
    codegen::{self, Capture},
    json,
    libraries::{Libraries, Library},
};
use std::{cell::RefCell, rc::Rc};

type Ask<'a> = &'a dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>;
type FixtureReply = fn(&[u8]) -> Option<Value>;

#[derive(Clone, Copy)]
pub struct FixtureHost {
    pub reply: FixtureReply,
    pub compute: fn(Vec<crate::Instr>) -> Result<Value, String>,
}

fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Record(Record::from_pairs(fields.into_iter().map(|(k, v)| (k.into(), v))))
}

fn list<T>(items: impl IntoIterator<Item = T>, encode: impl Fn(T) -> Value) -> Value {
    Value::list(items.into_iter().map(encode).collect())
}

fn optional(text: Option<&str>) -> Value {
    text.map_or(Value::Null, Value::string)
}

fn location(site: &SourceSite) -> Value {
    record([
        ("line", Value::Int(site.line.into())),
        ("column", Value::Int(site.column.into())),
        ("file", optional(site.file.as_deref())),
    ])
}

fn symbol(name: &str, kind: &str, site: &SourceSite, parent: Option<i32>) -> Value {
    record([
        ("name", name.into()),
        ("kind", kind.into()),
        ("site", location(site)),
        ("parent", Value::Int(parent.unwrap_or(-1).into())),
    ])
}

fn indexed<T>(items: &std::collections::BTreeMap<i32, T>, encode: impl Fn(&T) -> Value) -> Value {
    Value::list(items.iter().flat_map(|(&index, v)| [Value::Int(index.into()), encode(v)]).collect())
}

fn symbols(compiled: &Compiled) -> Value {
    let Some(data) = &compiled.symbols else { return Value::Null };
    let functions = compiled.document_functions.iter().map(|(name, f)| {
        let (index, arity) = match f {
            DocumentFunction::Pure { index, arity } => (*index, *arity),
            DocumentFunction::Action { asynchronous } => (-1, usize::from(*asynchronous)),
            DocumentFunction::HigherOrder => (-2, 0),
        };
        (Rc::from(name.as_str()), Value::list(vec![Value::Int(index.into()), Value::Int(arity as i64)]))
    });
    record([
        ("calls", list(&data.calls, |c| symbol(&c.name, "component", &c.site, c.parent))),
        (
            "exprs",
            indexed(&data.expressions, |e| {
                symbol(&e.name, if e.is_lambda { "lambda" } else { "function" }, &e.site, None)
            }),
        ),
        ("nodeSites", indexed(&data.node_sites, location)),
        ("nodeCalls", indexed(&data.node_calls, |&i| Value::Int(i.into()))),
        ("functions", Value::Record(Record::from_pairs(functions))),
    ])
}

fn diagnostic(e: &CompileError) -> Value {
    let mut fields = vec![
        ("message", Value::string(&e.message)),
        ("line", Value::Int(e.line.into())),
        ("column", Value::Int(e.column.into())),
        ("file", optional(e.file.as_deref())),
        ("strict", e.strict.into()),
        ("module", e.module_warnings().is_some().into()),
    ];
    if let Some(fix) = &e.fix {
        fields.push((
            "edits",
            list(&fix.0, |edit| {
                record([
                    ("offset", Value::Int(edit.offset as i64)),
                    ("old", Value::string(&edit.old)),
                    ("new", Value::string(&edit.new)),
                ])
            }),
        ));
    }
    if let Some(completion) = &e.completion {
        fields.push((
            "fields",
            list(&completion.fields, |(name, ty)| Value::list(vec![Value::string(name), Value::string(ty)])),
        ));
        fields.push(("isEnum", completion.is_enum.into()));
    }
    record(fields)
}

fn encode(value: &Value) -> Vec<u8> {
    let mut text = String::new();
    json::write_value(value, &mut text);
    text.into_bytes()
}

pub fn module(ask: Ask, path: &str, importer: Option<&str>) -> Result<(ModuleSource, Option<Vec<u8>>), String> {
    let input = record([("path", path.into()), ("importer", optional(importer))]);
    let failure = || format!("cannot resolve {path}");
    let mut bytes = ask(1, encode(&input)).ok_or_else(failure)?;
    let payload = bytes.iter().position(|&b| b == b'\n').map(|end| bytes.split_off(end + 1));
    let reply = json::read(&bytes, 8, 2, true).ok_or_else(failure)?;
    let fields = reply.as_record().ok_or_else(failure)?;
    let text = |name| fields.get(name).and_then(Value::as_str).map(str::to_owned);
    if let Some(message) = text("error") {
        return Err(message);
    }
    let source = ModuleSource { id: text("id").ok_or_else(failure)?, text: text("text").ok_or_else(failure)? };
    Ok((source, payload))
}

type Kept<T> = RefCell<Vec<(String, Rc<T>)>>;

thread_local! {
    static PRELUDES: Kept<Prelude> = const { RefCell::new(Vec::new()) };
    static LIBRARIES: Kept<Libraries> = const { RefCell::new(Vec::new()) };
}

fn kept<T>(
    cache: &'static std::thread::LocalKey<Kept<T>>,
    source: &str,
    limit: usize,
    parse: impl FnOnce(&str) -> Result<T, CompileError>,
) -> Result<Rc<T>, CompileError> {
    cache.with_borrow_mut(|cache| {
        if let Some(i) = cache.iter().position(|(text, _)| text == source) {
            let item = cache.remove(i);
            let found = item.1.clone();
            cache.push(item);
            return Ok(found);
        }
        let ready = Rc::new(parse(source)?);
        if source.len() <= 2 << 20 {
            if cache.len() == limit {
                cache.remove(0);
            }
            cache.push((source.to_owned(), ready.clone()));
        }
        Ok(ready)
    })
}

pub fn prelude(source: &str) -> Result<Rc<Prelude>, CompileError> {
    kept(&PRELUDES, source, 2, Prelude::parse)
}

fn attached_libraries(source: &str) -> Result<Rc<Libraries>, CompileError> {
    kept(&LIBRARIES, source, 4, |source| {
        let data = json::read(source.as_bytes(), 1 << 20, 16, true);
        libraries(Some(&data.ok_or_else(|| CompileError::new("invalid libraries", 1, 1))?))
    })
}

pub fn libraries(data: Option<&Value>) -> Result<Libraries, CompileError> {
    let Some(data) = data else { return Ok(Libraries::standard()) };
    let mut out = Libraries::default();
    for item in data.as_list().ok_or_else(|| CompileError::new("invalid libraries", 1, 1))? {
        out.declare(Library::from_value(item).map_err(|msg| CompileError::new(msg, 1, 1))?);
    }
    Ok(out)
}

#[derive(Default)]
struct Output {
    fields: Vec<(&'static str, Value)>,
    document: Vec<u8>,
    spent: usize,
}

impl Output {
    fn run(
        &mut self,
        request: &Record,
        attached: Option<(&str, &str)>,
        ask: Ask,
        host: FixtureHost,
    ) -> Result<(), CompileError> {
        let text = |name| request.get(name).and_then(Value::as_str);
        let flag = |name| matches!(request.get(name), Some(Value::Bool(true)));
        let input = || CompileError::new("invalid compiler request", 1, 1);
        let source = text("source").ok_or_else(input)?;
        let resolver = |path: &str, importer: Option<&str>| module(ask, path, importer).map(|(source, _)| source);
        let binary = |path: &str, importer: Option<&str>| {
            let (source, bytes) = module(ask, path, importer)?;
            Ok(bytes.unwrap_or_else(|| source.text.into_bytes()))
        };
        let resource = |path: &str| String::from_utf8(ask(2, path.as_bytes().to_owned())?).ok();
        let id = text("id");
        match text("operation").ok_or_else(input)? {
            op @ ("exports" | "endpoint" | "syntax" | "lex") => return self.editor(source, request, op),
            op @ ("fixtures" | "expression" | "failure" | "evaluate" | "constant") => {
                return self.fixture(source, request, op, ask, host);
            }
            "shader" => {
                let name = text("name").ok_or_else(input)?;
                let program = crate::shader::compile(source, name)
                    .map_err(|e| CompileError::new(e.message, e.loc.line, e.loc.column))?;
                let value = crate::shader::program_value(&program).map_err(|e| CompileError::new(e, 1, 1))?;
                self.document = encode(&value);
                return Ok(());
            }
            "parse" => {
                crate::parse(source)?;
                return Ok(());
            }
            "restore" | "edit" => {
                let result = if let Some(edit) = request.get("edit") {
                    let field = |key| edit.as_record()?.get(key)?.as_str();
                    if field("op").ok_or_else(input)? == "restore" {
                        crate::edit::restore(
                            source,
                            field("element").ok_or_else(input)?,
                            field("property"),
                            field("prior").ok_or_else(input)?,
                        )
                    } else {
                        crate::edit::apply(source, std::slice::from_ref(edit))
                    }
                } else {
                    crate::edit::restore(
                        source,
                        text("element").ok_or_else(input)?,
                        text("property"),
                        text("prior").ok_or_else(input)?,
                    )
                }
                .map_err(|error| {
                    let mut parts = error.splitn(3, ':');
                    if let (Some(line), Some(column), Some(message)) = (
                        parts.next().and_then(|v| v.parse().ok()),
                        parts.next().and_then(|v| v.parse().ok()),
                        parts.next(),
                    ) {
                        return CompileError::new(message.trim_start(), line, column);
                    }
                    CompileError::new(error, 1, 1)
                })?;
                self.fields.push(("text", Value::string(&result)));
                return Ok(());
            }
            "compose" => return self.compose(request, ask),
            "checkContract" => {
                let contract = request.get("contract").and_then(Value::as_record).ok_or_else(input)?;
                return composition::check(contract, prelude(source)?.as_ref(), &mut self.spent, ask);
            }
            "implementation" | "layout" => {
                let definition = text("definition").ok_or_else(input)?;
                let implementation = if text("operation") == Some("layout") {
                    crate::skin::layout(source, definition)?
                } else {
                    crate::skin::implementation(source, definition, text("base").ok_or_else(input)?)?
                };
                self.fields.push(("text", Value::string(&implementation)));
                return Ok(());
            }
            "bindings" | "probe" => {
                let (mut probe, names) = crate::probe_declarations(source)?;
                if text("operation") == Some("probe") {
                    let name = text("name").ok_or_else(input)?;
                    probe.push_str(&format!("{name}({source})"));
                    self.fields.push(("text", Value::string(&probe)));
                }
                self.fields.push(("bindings", list(names, |name| Value::string(&name))));
                return Ok(());
            }
            "index" => {
                let mut strings = Vec::new();
                let mut imports = Vec::new();
                crate::source_index::scan(
                    source,
                    |key, line| strings.push(record([("key", key.into()), ("line", Value::Int(line.into()))])),
                    |name| imports.push(name.into()),
                )?;
                self.fields.push(("strings", Value::list(strings)));
                self.fields.push(("imports", Value::list(imports)));
                return Ok(());
            }
            "prepare" => {
                let appended;
                let prepared = if let Some(definition) = text("append") {
                    appended = codegen::Bundle::appending(source, definition);
                    self.fields.push(("text", Value::string(&appended)));
                    prelude(&appended)?
                } else {
                    prelude(source)?
                };
                self.fields.push(("families", list(prepared.build_sections().skip(1), |(name, _)| name.into())));
                return Ok(());
            }
            "families" => {
                let prepared = prelude(source)?;
                let texts = request.get("texts").and_then(Value::as_list).ok_or_else(input)?;
                let used = prepared.families_referencing(texts.iter().filter_map(Value::as_str));
                self.fields.push(("sections", list(used, |(name, text)| Value::list(vec![name.into(), text.into()]))));
                return Ok(());
            }
            "similarName" => {
                let texts = request.get("texts").and_then(Value::as_list).ok_or_else(input)?;
                let limit = if source.chars().count() < 6 { 1 } else { 2 };
                let sorted = |name: &str| {
                    let mut letters = name.chars().collect::<Vec<_>>();
                    letters.sort_unstable();
                    letters
                };
                let letters = sorted(source);
                let near = texts.iter().filter_map(Value::as_str).any(|name| {
                    name != source && (codegen::edit_distance(name, source) <= limit || sorted(name) == letters)
                });
                self.fields.push(("result", near.into()));
                return Ok(());
            }
            "isModule" => {
                self.fields.push(("result", codegen::is_module(&crate::parse(source)?).into()));
                return Ok(());
            }
            "compile" => {}
            _ => return Err(input()),
        }
        let trust = match text("trust").ok_or_else(input)? {
            "untrusted" => Trust::Untrusted,
            "user" => Trust::User,
            "app" => Trust::App,
            _ => return Err(input()),
        };
        let (libraries, shared) = match attached {
            Some((list, shared)) => (attached_libraries(list)?, flag("prelude").then_some(shared)),
            None => (Rc::new(libraries(request.get("libraries"))?), text("prelude")),
        };
        let prelude = shared.map(prelude).transpose()?;
        let set = |name| {
            request
                .get(name)
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let theme = request.get("colors").map(|_| ThemeVocabulary { colors: set("colors"), fonts: set("fonts") });
        let options = Options {
            trust,
            libraries: &libraries,
            prelude: prelude.as_deref(),
            resolver: flag("modules").then_some(&resolver),
            source_id: id,
            lints: flag("lints"),
            pixels: false,
        };
        let mut map = SourceMap::new();
        let mut families = Vec::new();
        let capture = if flag("prune") {
            Capture::Families(&mut families)
        } else {
            Capture::Service(&mut map, &mut families, &mut self.spent)
        };
        let compiled = codegen::compile(
            source,
            &options,
            flag("checks"),
            theme.as_ref(),
            flag("resources").then_some(&resource),
            flag("modules").then_some(&binary),
            capture,
        );
        self.fields.push(("families", list(&families, |name| Value::string(name))));
        let compiled = compiled?;
        self.document =
            compiled.document.encoded().map_err(|_| CompileError::new("cannot encode the compiled document", 1, 1))?;
        self.fields.push(("symbols", symbols(&compiled)));
        self.fields.push(("warnings", list(&compiled.warnings, diagnostic)));
        self.fields
            .push(("map", indexed(&map, |r| Value::list(vec![Value::Int(r.start as i64), Value::Int(r.end as i64)]))));
        Ok(())
    }
}

pub fn request(input: &[u8], ask: Ask) -> Option<Vec<u8>> {
    request_with_fixture_reply(input, ask, |_| None)
}

pub fn request_with_fixture_reply(input: &[u8], ask: Ask, fixture_reply: FixtureReply) -> Option<Vec<u8>> {
    let compute = crate::fixture::expression::compute;
    request_with_fixture_host(input, ask, FixtureHost { reply: fixture_reply, compute })
}

pub fn request_with_fixture_host(input: &[u8], ask: Ask, host: FixtureHost) -> Option<Vec<u8>> {
    if !cfg!(debug_assertions) {
        return respond(input, ask, host);
    }
    std::thread::scope(|scope| {
        let (questions, queue) = std::sync::mpsc::sync_channel(0);
        let (answers, replies) = std::sync::mpsc::sync_channel(0);
        let worker = std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn_scoped(scope, move || {
                respond(
                    input,
                    &|kind, data| {
                        questions.send((kind, data)).ok()?;
                        replies.recv().ok()?
                    },
                    host,
                )
            })
            .ok()?;
        for (kind, data) in queue {
            answers.send(ask(kind, data)).ok()?;
        }
        worker.join().ok()?
    })
}

fn respond(input: &[u8], ask: Ask, host: FixtureHost) -> Option<Vec<u8>> {
    let (head, attached) = match input.iter().position(|&b| b == b'\n') {
        Some(end) => (&input[..end], Some(std::str::from_utf8(&input[end + 1..]).ok()?.split_once('\n')?)),
        None => (input, None),
    };
    let data = json::read(head, 1 << 20, 16, true)?;
    let mut out = Output::default();
    if let Err(e) = out.run(data.as_record()?, attached, ask, host) {
        if let Some(warnings) = e.module_warnings() {
            out.fields.push(("warnings", list(warnings.iter(), diagnostic)));
        }
        out.fields.push(("failure", diagnostic(&e)));
    }
    out.fields.push(("spent", Value::Int(out.spent as i64)));
    let mut response = encode(&record(out.fields));
    response.push(b'\n');
    response.extend(out.document);
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn run(input: &str, ask: Ask) -> (Record, Vec<u8>) {
        let bytes = request(input.as_bytes(), ask).unwrap();
        let n = bytes.iter().position(|&b| b == b'\n').unwrap();
        let result = json::read(&bytes[..n], 1 << 20, 16, true).unwrap();
        (result.as_record().unwrap().clone(), bytes[n + 1..].to_owned())
    }

    #[test]
    fn a_host_refusal_precedes_argument_checks_and_preserves_access_checks() {
        let input = r#"{"operation":"compile","trust":"app","libraries":[{"name":"host","functions":[{"kind":"action","name":"change","parameters":["value"],"access":"app","refusal":"blocked by host"}]}],"source":"import host\non go() { host.change() }\nText(\"x\")"}"#;
        let failure = |input: &str| {
            let (out, bytes) = run(input, &|_, _| None);
            assert!(bytes.is_empty());
            out.get("failure").unwrap().as_record().unwrap().get("message").unwrap().as_str().unwrap().to_owned()
        };
        assert_eq!(failure(input), "blocked by host");
        assert_eq!(failure(&input.replace("change()", "change(true)")), "blocked by host");
        assert!(failure(&input.replacen("\"app\"", "\"user\"", 1)).contains("needs app access"));
    }

    #[test]
    fn keeps_symbols_ranges_and_exact_library_access() {
        let input = r#"{"operation":"compile","trust":"app","id":"probe","libraries":[{"name":"host","functions":[{"kind":"pure","name":"title","access":"app"}]}],"source":"import host\nText(host.title())"}"#;
        let (out, bytes) = run(input, &|_, _| None);
        assert!(out.get("failure").is_none(), "{out:?}");
        assert!(!bytes.is_empty());
        assert!(!out.get("map").unwrap().as_list().unwrap().is_empty());
        assert!(out.get("symbols").unwrap().as_record().unwrap().get("nodeSites").is_some());
        assert!(out.get("spent").unwrap().as_int().unwrap() > 0);
        for trust in ["user", "untrusted", "unknown"] {
            let (out, bytes) =
                run(&input.replace("\"trust\":\"app\"", &format!("\"trust\":\"{trust}\"")), &|_, _| None);
            assert!(bytes.is_empty());
            assert!(out.get("failure").is_some());
        }
    }

    #[test]
    fn an_attached_list_and_prelude_compile_like_the_fields_and_are_read_once() {
        let list = r#"[{"name":"host","functions":[{"kind":"pure","name":"title","access":"app"}]}]"#;
        let prelude = "component Row(text) {\n    Text(text)\n}";
        let head = r#""operation":"compile","trust":"app","id":"probe","source":"import host\nRow(host.title())""#;
        let shared = json::encode(&Value::string(prelude)).unwrap();
        let fields = run(&format!(r#"{{{head},"libraries":{list},"prelude":{shared}}}"#), &|_, _| None);
        assert!(fields.0.get("failure").is_none() && !fields.1.is_empty(), "{:?}", fields.0);
        let attached = |flag: bool| run(&format!("{{{head},\"prelude\":{flag}}}\n{list}\n{prelude}"), &|_, _| None);
        assert_eq!(attached(true), fields);
        assert_eq!(attached(true), fields);
        assert!(attached(false).0.get("failure").is_some());

        let first = attached_libraries(list).unwrap();
        for i in 0..3 {
            attached_libraries(&list.replace("title", &format!("title{i}"))).unwrap();
        }
        assert!(Rc::ptr_eq(&first, &attached_libraries(list).unwrap()));
        for i in 0..4 {
            attached_libraries(&list.replace("title", &format!("title{i}"))).unwrap();
        }
        assert!(!Rc::ptr_eq(&first, &attached_libraries(list).unwrap()));
        assert!(attached_libraries("[").is_err());
    }

    #[test]
    fn resolves_modules_only_through_the_host() {
        let input = r#"{"operation":"compile","trust":"user","modules":true,"id":"main","source":"import \"./lib.loom\"\nHello()"}"#;
        let (out, bytes) = run(input, &|kind, question| {
            assert_eq!(kind, 1);
            let query = json::read(&question, 8, 2, true).unwrap();
            assert_eq!(query.as_record().unwrap().get("importer").unwrap().as_str(), Some("main"));
            Some(br#"{"id":"lib","text":"component Hello() { Text(\"ok\") }"}"#.to_vec())
        });
        assert!(out.get("failure").is_none(), "{out:?}");
        assert!(!bytes.is_empty());
        let (out, bytes) = run(input, &|_, _| Some(br#"{"error":"denied"}"#.to_vec()));
        assert!(bytes.is_empty());
        assert!(
            out.get("failure")
                .unwrap()
                .as_record()
                .unwrap()
                .get("message")
                .unwrap()
                .as_str()
                .unwrap()
                .contains("denied")
        );
    }

    #[test]
    fn spritesheets_use_the_binary_payload_from_the_module_host() {
        let input = r#"{"operation":"compile","trust":"user","modules":true,"id":"levels/main.loom","source":"spritesheet hero(aseprite: \"hero.ase\")\nSprite(\"hero\")"}"#;
        let (out, bytes) = run(input, &|kind, question| {
            assert_eq!(kind, 1);
            let query = json::read(&question, 8, 2, true).unwrap();
            let fields = query.as_record().unwrap();
            assert_eq!(fields.get("path").unwrap().as_str(), Some("hero.ase"));
            assert_eq!(fields.get("importer").unwrap().as_str(), Some("levels/main.loom"));
            let mut answer = b"{\"id\":\"levels/hero.ase\",\"text\":\"\"}\n".to_vec();
            answer.extend_from_slice(include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite"));
            Some(answer)
        });
        assert!(out.get("failure").is_none(), "{out:?}");
        assert!(!bytes.is_empty());
        let (out, bytes) = run(input, &|_, _| Some(br#"{"error":"denied"}"#.to_vec()));
        assert!(bytes.is_empty());
        let error = out.get("failure").unwrap().as_record().unwrap();
        assert_eq!(error.get("message").unwrap().as_str(), Some("spritesheet aseprite: denied"));
    }

    #[test]
    fn screen_build_keeps_exact_module_index_and_discards_debug_data() {
        let (out, bytes) =
            run(r#"{"operation":"compile","trust":"app","source":"Text(1)","prune":true}"#, &|_, _| None);
        assert!(!bytes.is_empty());
        assert!(matches!(out.get("symbols"), Some(Value::Null)));
        assert!(out.get("map").unwrap().as_list().unwrap().is_empty());
        let (out, _) = run(
            r#"{"operation":"index","source":"import host\nText(l10nPlural(\"items\", 1))\nText(host.tr(\"skip\"))"}"#,
            &|_, _| None,
        );
        let keys = out.get("strings").unwrap().as_list().unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].as_record().unwrap().get("key").unwrap().as_str(), Some("items_other"));
        assert_eq!(out.get("imports").unwrap().as_list().unwrap()[0].as_str(), Some("host"));
    }

    #[test]
    fn rejects_malformed_requests_and_reports_source_locations() {
        for malformed in ["", "{}", "[]", "{\"source\":null}"] {
            let reply = request(malformed.as_bytes(), &|_, _| None);
            assert!(reply.is_none_or(|bytes| bytes.ends_with(b"\n")));
        }
        let (out, bytes) = run(r#"{"operation":"compile","source":"state =","trust":"user"}"#, &|_, _| None);
        assert!(bytes.is_empty());
        assert_eq!(out.get("failure").unwrap().as_record().unwrap().get("line"), Some(&Value::Int(1)));
    }

    #[test]
    fn prelude_cache_refreshes_canonically_equivalent_captions() {
        let first = "Café/Cafe\u{301}";
        let second = "Cafe\u{301}/Café";
        assert_ne!(first, second);
        assert_eq!(first.len(), second.len());
        for caption in [first, first, second, second, first] {
            let prelude = format!("component Caption {{ Text(\"{caption}\") }}");
            let head = json::encode(&record([
                ("operation", "compile".into()),
                ("trust", "app".into()),
                ("source", "Caption()".into()),
                ("prelude", true.into()),
            ]))
            .unwrap();
            let packet = format!("{head}\n[]\n{prelude}");
            let reply = request(packet.as_bytes(), &|_, _| None).unwrap();
            let split = reply.iter().position(|&b| b == b'\n').unwrap();
            let doc_bytes = &reply[split + 1..];
            assert!(!doc_bytes.is_empty());
            let libraries = Libraries::default();
            let fresh = crate::compile(
                "Caption()",
                &Options {
                    trust: Trust::App,
                    prelude: Some(&Prelude::parse(&prelude).unwrap()),
                    libraries: &libraries,
                    resolver: None,
                    source_id: None,
                    lints: false,
                    pixels: false,
                },
            )
            .unwrap();
            assert_eq!(doc_bytes, fresh.document.encoded().unwrap().as_slice());
            assert!(
                doc_bytes
                    .windows(caption.len())
                    .any(|window| window == caption.as_bytes())
            );
        }
    }
}
