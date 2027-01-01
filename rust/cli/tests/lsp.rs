#![forbid(unsafe_code)]

use loom_tools::{
    Record, Value, json,
    protocol::{Fields, encode, object},
};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(60);

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn read_frame(output: &mut impl BufRead) -> String {
    let mut header = String::new();
    let mut lines = output.by_ref().take(4096 + 4);
    while !header.ends_with("\r\n\r\n") {
        assert_ne!(
            lines.read_line(&mut header).unwrap(),
            0,
            "invalid LSP header"
        );
    }
    let size = header
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("Content-Length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .expect("missing Content-Length");
    assert!(size <= 8 << 20);
    let mut body = vec![0; size];
    output.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

struct Program {
    child: Child,
    reader: Option<thread::JoinHandle<()>>,
    replies: Receiver<String>,
    pending: Vec<Value>,
    id: i64,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Program {
    fn launch(args: &[&str], cwd: &Path) -> Self {
        let binary = env::var_os("LOOM_LSP_TEST_BINARY")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_loomc").into());
        let executable = fs::canonicalize(&binary).unwrap_or_else(|e| panic!("{binary:?}: {e}"));
        let mut child = Command::new(executable)
            .arg("lsp")
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (send, replies) = mpsc::channel();
        let reader = thread::spawn(move || {
            while !output.fill_buf().unwrap().is_empty() {
                if send.send(read_frame(&mut output)).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            reader: Some(reader),
            replies,
            pending: vec![],
            id: 0,
        }
    }

    fn new() -> Self {
        Self::launch(&[], repository())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.child.stdin.as_mut().unwrap().write_all(bytes)
    }

    fn frame(&mut self, body: &str) {
        self.write(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
            .unwrap();
    }

    fn wait(&mut self, timeout: Duration, matches: impl Fn(&Value) -> bool) -> Option<Value> {
        let end = Instant::now() + timeout;
        if let Some(index) = self.pending.iter().position(&matches) {
            return Some(self.pending.remove(index));
        }
        loop {
            let body = self
                .replies
                .recv_timeout(end.checked_duration_since(Instant::now())?)
                .ok()?;
            let reply =
                json::read(body.as_bytes(), 200_000, 48, true).expect("invalid LSP response");
            assert!(reply.as_record().is_some());
            if matches(&reply) {
                return Some(reply);
            }
            self.pending.push(reply);
        }
    }

    fn send(&mut self, method: &str, params: Value, id: Option<i64>) {
        let mut message = Record::empty();
        message.set("jsonrpc", "2.0".into());
        message.set("method", method.into());
        message.set("params", params);
        if let Some(id) = id {
            message.set("id", id.into());
        }
        self.frame(&encode(&Value::Record(message)));
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.send(method, params, None);
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(method, params, Some(id));
        self.wait(TIMEOUT, |r| r.integer("id") == Some(id))
            .unwrap_or_else(|| panic!("no answer to {method} ({id})"))
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let reply = self.ask(method, params);
        assert!(reply.contains("result"), "{method}: {reply:?}");
        reply.field("result").clone()
    }

    fn start(&mut self) -> Value {
        let result = self.result(
            "initialize",
            object([
                ("processId", Value::Null),
                ("rootUri", Value::Null),
                ("capabilities", object([])),
            ]),
        );
        self.tell("initialized", object([]));
        assert!(result.as_record().is_some());
        result
    }

    fn open(&mut self, uri: &str, text: &str) {
        let doc = object([
            ("uri", uri.into()),
            ("languageId", "loom".into()),
            ("version", 1.into()),
            ("text", text.into()),
        ]);
        self.tell("textDocument/didOpen", object([("textDocument", doc)]));
    }

    fn change(&mut self, uri: &str, version: i64, bounds: [usize; 4], text: &str) {
        let doc = object([("uri", uri.into()), ("version", version.into())]);
        let [start_line, start_column, end_line, end_column] = bounds;
        let range = object([
            ("start", position(start_line, start_column)),
            ("end", position(end_line, end_column)),
        ]);
        let edit = object([("range", range), ("text", text.into())]);
        self.tell(
            "textDocument/didChange",
            object([
                ("textDocument", doc),
                ("contentChanges", Value::list(vec![edit])),
            ]),
        );
    }

    fn issues(&mut self, uri: &str, version: i64) -> Vec<Value> {
        let reply = self
            .wait(TIMEOUT, |r| {
                let params = r.field("params");
                r.string("method") == Some("textDocument/publishDiagnostics")
                    && params.string("uri") == Some(uri)
                    && params.integer("version") == Some(version)
            })
            .unwrap_or_else(|| panic!("no diagnostics for version {version} of {uri}"));
        let issues = reply.field("params").field("diagnostics");
        records(issues).to_vec()
    }

    fn error(&mut self) -> i64 {
        code(
            &self
                .wait(TIMEOUT, |r| r.contains("error"))
                .expect("expected an error"),
        )
    }

    fn end(mut self, expected: i32) {
        let end = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                self.reader.take().unwrap().join().unwrap();
                assert_eq!(status.code(), Some(expected));
                return;
            }
            assert!(Instant::now() < end, "loomc did not exit");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn stop(mut self) {
        self.result("shutdown", object([]));
        self.tell("exit", object([]));
        self.end(0);
    }
}

fn code(reply: &Value) -> i64 {
    reply.field("error").integer("code").unwrap()
}

fn records(v: &Value) -> &[Value] {
    let list = v.as_list().unwrap();
    assert!(list.iter().all(|v| v.as_record().is_some()));
    list
}

fn document(uri: &str) -> Value {
    object([("textDocument", object([("uri", uri.into())]))])
}

fn position(line: usize, character: usize) -> Value {
    object([
        ("line", (line as i64).into()),
        ("character", (character as i64).into()),
    ])
}

fn at(uri: &str, line: usize, character: usize) -> Value {
    object([
        ("textDocument", object([("uri", uri.into())])),
        ("position", position(line, character)),
        ("context", object([("includeDeclaration", true.into())])),
    ])
}

fn span(v: &Value) -> [i64; 4] {
    let range = v.field("range");
    let start = range.field("start");
    let end = range.field("end");
    [
        start.integer("line").unwrap(),
        start.integer("character").unwrap(),
        end.integer("line").unwrap(),
        end.integer("character").unwrap(),
    ]
}

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let parent = env::temp_dir();
        let mut id = 0;
        let root = loop {
            let path = parent.join(format!("loomc-lsp-{}-{id}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break Self(path.canonicalize().unwrap()),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => id += 1,
                Err(error) => panic!("{}: {error}", path.display()),
            }
        };
        for (file, text) in files {
            let path = root.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        root
    }

    fn uri(&self, path: &str) -> String {
        let file = self.0.join(path);
        let mut path = file.to_str().unwrap().to_owned();
        if cfg!(windows) {
            path = path.replace('\\', "/");
            let local = path.strip_prefix("//?/").unwrap_or(&path);
            path = match local.strip_prefix("UNC/") {
                Some(network) => format!("//{network}"),
                None if local.starts_with('/') => local.into(),
                None => format!("/{local}"),
            };
        }
        if cfg!(target_os = "macos")
            && let Some(alias) = path.strip_prefix("/private")
            && ["/tmp/", "/var/", "/etc/"]
                .iter()
                .any(|dir| alias.starts_with(dir))
        {
            path = alias.to_owned();
        }
        format!(
            "file://{}",
            loom_strings::percent_encoded(&path, "path").unwrap()
        )
    }

    fn contents(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut files = BTreeMap::new();
        visit(&self.0, &mut |path| {
            files.insert(
                path.to_owned(),
                path.is_file().then(|| fs::read(path).unwrap()),
            );
        });
        files
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn visit(folder: &Path, check: &mut impl FnMut(&Path)) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        check(&path);
        if entry.file_type().unwrap().is_dir() {
            visit(&path, check);
        }
    }
}

#[test]
fn a_session_with_every_request() {
    let main = "import parts from \"./parts.loom\"\r\n/* Привет 🙂 */ parts.Tile(text: \"a\")\r\nBadge(text: \"b\")\r\n";
    let root = Folder::new(&[
        ("Loom/parts.loom", "component Tile(text) { Text(text) }"),
        ("Loom/main.loom", main),
        (
            "Loom/two.loom",
            "import \"./parts.loom\"\nTile(text: \"b\")",
        ),
        (
            "outside.loom",
            "import \"./Loom/parts.loom\"\nTile(text: \"c\")",
        ),
        (
            "prelude.loom",
            "// the host\ncomponent Badge(text) { Text(text) }",
        ),
    ]);
    let before = root.contents();
    let mut program = Program::launch(&["--stdio", "--prelude", "prelude.loom"], &root.0);
    let init = program.start();
    assert_eq!(
        init.field("capabilities").string("positionEncoding"),
        Some("utf-16")
    );
    let uri: &str = &root.uri("Loom/main.loom");
    let parts = root.uri("Loom/parts.loom");
    program.open(uri, main);
    assert!(program.issues(uri, 1).is_empty());
    program.change(uri, 2, [3, 0, 3, 0], "/* Ж🙂 */ Txt(\"a\")");
    assert_eq!(span(&program.issues(uri, 2)[0]), [3, 10, 3, 13]);
    program.change(uri, 3, [3, 10, 3, 13], "Text");
    assert!(program.issues(uri, 3).is_empty());

    let definition = program.result("textDocument/definition", at(uri, 1, 23));
    assert_eq!(definition.string("uri"), Some(parts.as_str()));
    assert_eq!(span(&definition), [0, 10, 0, 14]);
    let module = program.result("textDocument/definition", at(uri, 0, 22));
    assert_eq!(module.string("uri"), Some(parts.as_str()));
    let badge = program.result("textDocument/definition", at(uri, 2, 2));
    assert_eq!(badge.string("uri"), Some(root.uri("prelude.loom").as_str()));
    assert_eq!(span(&badge), [1, 10, 1, 15]);
    let references = program.result("textDocument/references", at(uri, 1, 23));
    let mut paths: Vec<_> = records(&references)
        .iter()
        .map(|r| r.string("uri").unwrap().rsplit('/').next().unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, ["main.loom", "parts.loom", "two.loom"]);

    let hover = program.result("textDocument/hover", at(uri, 3, 11));
    assert_eq!(span(&hover), [3, 10, 3, 14]);
    program.change(uri, 4, [3, 18, 3, 19], ", ");
    let help = program.result("textDocument/signatureHelp", at(uri, 2, 6));
    assert!(
        records(help.field("signatures"))[0]
            .string("label")
            .unwrap()
            .contains("Badge")
    );
    program.change(uri, 5, [3, 0, 3, 99], "VSta");
    let list = program.result("textDocument/completion", at(uri, 3, 4));
    let item = records(list.field("items"))
        .iter()
        .find(|i| i.string("label") == Some("VStack"))
        .unwrap();
    assert_eq!(span(item.field("textEdit")), [3, 0, 3, 4]);
    assert!(
        program
            .result("completionItem/resolve", item.clone())
            .contains("documentation")
    );
    program.change(uri, 6, [3, 0, 3, 4], "component Own(a) {\nText(a)\n}");
    let symbols = program.result("textDocument/documentSymbol", document(uri));
    let names: Vec<_> = records(&symbols)
        .iter()
        .map(|s| s.string("name").unwrap())
        .collect();
    assert_eq!(names, ["parts", "Own"]);
    let options = object([("tabSize", 4.into()), ("insertSpaces", true.into())]);
    let edits = program.result(
        "textDocument/formatting",
        object([
            ("textDocument", object([("uri", uri.into())])),
            ("options", options),
        ]),
    );
    assert!(
        records(&edits)[0]
            .string("newText")
            .unwrap()
            .contains("\n    Text(a)\n}")
    );

    program.tell("textDocument/didClose", document(uri));
    assert_eq!(
        code(&program.ask("textDocument/hover", at(uri, 0, 0))),
        -32602
    );
    program.stop();
    assert_eq!(root.contents(), before);
}

#[test]
fn damaged_input_is_answered_and_the_next_message_still_works() {
    let mut program = Program::new();
    assert_eq!(code(&program.ask("textDocument/hover", object([]))), -32002);
    program.start();
    assert_eq!(code(&program.ask("initialize", object([]))), -32600);
    assert_eq!(code(&program.ask("loom/unknown", object([]))), -32601);
    for body in ["{", "[1, 2]", r#"{"id": 1e999}"#, &"[".repeat(100_000)] {
        program.frame(body);
        program.error();
    }
    program.write(b"Content-Length: 104857600\r\n\r\n").unwrap();
    assert_eq!(program.error(), -32600);
    let mut input = program.child.stdin.take().unwrap();
    let (done, written) = mpsc::channel();
    thread::spawn(move || {
        let chunk = vec![b'{'; 1 << 20];
        for _ in 0..100 {
            input.write_all(&chunk).unwrap();
        }
        let _ = done.send(input);
    });
    program.child.stdin = Some(
        written
            .recv_timeout(TIMEOUT)
            .expect("loomc did not drain the oversized message"),
    );
    assert_eq!(code(&program.ask("loom/unknown", object([]))), -32601);
    program.stop();
}

#[test]
fn a_wrong_header_ends_the_server_with_an_answer() {
    for header in [
        "Content-Length: -5\r\n\r\n",
        "Content-Length: 99999999999999999999\r\n\r\n",
        "Length: 5\r\n\r\n{}",
        &"x".repeat(10_000),
        "Content-Length: 1\r\n\r\n{\"id\": 1}\r\n\r\n",
    ] {
        let mut program = Program::new();
        program.start();
        if let Err(error) = program.write(header.as_bytes()) {
            assert!(
                header.len() > 4096 && error.kind() == ErrorKind::BrokenPipe,
                "{error}"
            );
        }
        assert_eq!(program.error(), -32700);
        program.end(1);
    }
    for rest in ["Content-Le", "Content-Length: 50\r\n\r\n{"] {
        let mut program = Program::new();
        program.start();
        program.write(rest.as_bytes()).unwrap();
        program.child.stdin.take();
        program.end(1);
    }
}

#[test]
fn large_documents_are_checked_or_refused() {
    let mut program = Program::new();
    program.start();
    let row = "Text(\"Привет 🙂\").padding(8)\n";
    let deep = 200_000;
    for (name, unit, count) in [
        ("rows", row, (2 << 20) / row.len()),
        ("open", "(", 2 << 20),
        ("views", "VStack {", 1 << 16),
        ("arrows", "a => ", deep / 2),
        ("words", "for a ", deep / 2),
        ("quotes", "\"\\(", deep),
    ] {
        let uri = &format!("untitled:{name}");
        program.open(uri, &unit.repeat(count));
        program.issues(uri, 1);
        program.result("textDocument/documentSymbol", document(uri));
        program.ask("textDocument/definition", at(uri, 0, 2));
        program.tell("textDocument/didClose", document(uri));
    }
    let uri = "untitled:huge";
    program.open(uri, &"a".repeat((4 << 20) + 1));
    let refused = program
        .wait(TIMEOUT, |r| r.field("params").string("uri") == Some(uri))
        .unwrap();
    assert_eq!(
        refused
            .field("params")
            .field("diagnostics")
            .as_list()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        code(&program.ask("textDocument/hover", at(uri, 0, 0))),
        -32602
    );
    program.stop();
}

#[test]
fn a_newer_edit_replaces_the_check_of_an_older_one() {
    let mut program = Program::new();
    program.start();
    let uri = "untitled:a";
    program.open(uri, &"Text(\"row\").padding(8)\n".repeat(4000));
    for version in 2..=60 {
        program.change(uri, version, [0; 4], " ");
    }
    assert!(program.issues(uri, 60).is_empty());
    let mut older = 0;
    while program
        .wait(Duration::from_millis(200), |r| r.contains("method"))
        .is_some()
    {
        older += 1;
    }
    assert!(older < 20, "{older} older messages");
    program.stop();
}

#[test]
fn a_colour_or_a_font_that_the_theme_of_the_engine_lacks_is_an_error_without_a_host() {
    let folder = Folder::new(&[("host/profile.json", r#"{"name":"Shop","libraries":[]}"#)]);
    let messages = |args: &[&str], uri: &str, text: &str| {
        let mut server = Program::launch(args, &folder.0);
        server.start();
        server.open(uri, text);
        let issues = server.issues(uri, 1);
        issues.iter().map(|issue| (span(issue), issue.string("message").unwrap().to_owned())).collect::<Vec<_>>()
    };
    let page = "Text(\"a\").color(.secondry).font(.hugeTitle)";
    for uri in [folder.uri("page.loom"), "untitled:page.loom".into()] {
        let found = messages(&[], &uri, page);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].0[..2], [0, 16]);
        assert!(found[0].1.starts_with("unknown colour token .secondry"), "{found:?}");
        assert!(found[1].1.starts_with("unknown font style .hugeTitle"), "{found:?}");
        assert!(messages(&[], &uri, "Text(\"a\").color(.secondary).font(.title)").is_empty());
        assert!(messages(&["--profile", "host"], &uri, page).is_empty());
    }
}

#[test]
fn a_profile_orders_the_libraries_and_names_the_strings_of_a_call() {
    let folder = Folder::new(&[(
        "host/shop.json",
        r#"{"name":"shop","summary":"","functions":[{"name":"shop.list","parameters":["filter"],"optional":0,"kind":"source","access":"app","summary":""}]}"#,
    )]);
    let choices = r#""stringChoices":{"shop.list":{"values":["open","sold"],"detail":"filter"}}"#;
    for (completion, first, strings) in [
        (format!(r#"{{"libraryOrder":["shop","text"],{choices}}}"#), ["shop", "text", "audio"], &["open", "sold"][..]),
        (format!("{{{choices}}}"), ["format", "text", "time"], &["open", "sold"]),
        (r#"{"libraryOrder":"shop"}"#.into(), ["format", "text", "time"], &[]),
        ("null".into(), ["format", "text", "time"], &[]),
    ] {
        let profile = format!(r#"{{"name":"Shop","libraries":["shop.json"],"tooling":{{"completion":{completion}}}}}"#);
        fs::write(folder.0.join("host/profile.json"), profile).unwrap();
        let mut server = Program::launch(&["--profile", "host"], &folder.0);
        server.start();
        let mut labels = |name: &str, text: &str, line: usize, character: usize| {
            let uri = folder.uri(name);
            server.open(&uri, text);
            let list = server.result("textDocument/completion", at(&uri, line, character));
            let label = |item: &Value| item.string("label").unwrap().to_owned();
            records(list.field("items")).iter().map(label).collect::<Vec<_>>()
        };
        assert_eq!(labels("import.loom", "import ", 0, 7)[..3], first, "{completion}");
        assert_eq!(labels("call.loom", "import shop\nlet rows = shop.list(\"", 1, 22), strings, "{completion}");
    }
}

#[test]
fn the_libraries_of_an_app_do_not_name_the_server() {
    for library in ["LoomCompiler", "LoomTools"] {
        let mut count = 0;
        visit(&repository().join("Sources").join(library), &mut |path| {
            if path.extension().is_some_and(|ext| ext == "swift") {
                count += 1;
                let text = fs::read_to_string(path).unwrap();
                assert!(
                    !text.contains("LanguageServer") && !text.contains("LoomDocumentNames"),
                    "{}",
                    path.display()
                );
            }
        });
        assert!(count > 10, "{library}: {count} files");
    }
}
