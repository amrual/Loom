#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    docs::quote,
    lsp::{
        frames::{self, Frames, Item},
        navigation,
        server::{self, Server},
        text::{Position, Text},
    },
    protocol::Fields,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const PARTS: &str = "component Tile(text) { Text(text) }\nlet caption = \"Inbox\"";
const ONE: &str = "import parts from \"./parts.loom\"\nparts.Tile(text: parts.caption)";
const TWO: &str = "import \"./parts.loom\"\nTile(text: \"b\")";

fn append(frames: &mut Frames, bytes: &[u8]) -> Vec<Item> {
    let mut items = Vec::new();
    frames.append(bytes, |item| items.push(item));
    items
}

fn exchange(server: &mut Server, messages: &[String]) -> Vec<Value> {
    let mut stream = Vec::new();
    for message in messages {
        frames::write(&mut stream, message.as_bytes()).unwrap();
    }
    let mut replies = Vec::new();
    Frames::default().append(&stream, |item| {
        if let Ok(value) = server::parse(&item)
            && let Some(reply) = server.handle(Ok(value), false)
        {
            replies.push(reply)
        }
    });
    replies
}

fn open(uri: &str, text: &str) -> String {
    format!(
        r#"{{"method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"text":{},"version":1}}}}}}"#,
        quote(uri),
        quote(text)
    )
}

fn ask(id: i64, method: &str, uri: &str, line: i64, character: i64) -> String {
    format!(
        r#"{{"id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}},"context":{{"includeDeclaration":true}}}}}}"#,
        quote(uri)
    )
}

fn span(v: &Value) -> [i64; 4] {
    let a = v.field("start");
    let b = v.field("end");
    [
        a.integer("line").unwrap(),
        a.integer("character").unwrap(),
        b.integer("line").unwrap(),
        b.integer("character").unwrap(),
    ]
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "loom-lsp-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let loom = dir.join("Loom");
        fs::create_dir_all(&loom).unwrap();
        for (path, source) in files {
            fs::create_dir_all(loom.join(path).parent().unwrap()).unwrap();
            fs::write(loom.join(path), source).unwrap();
        }
        Self(loom.canonicalize().unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

fn spellings(uri: &str) -> Vec<String> {
    let tail = uri.strip_prefix("file://").expect("a file:// URI");
    vec![
        uri.into(),
        format!("file:{tail}"),
        format!("FiLe:{tail}"),
        format!("file://{}", tail.replacen(':', "%3A", 1)),
        format!("file://localhost{tail}"),
        format!("FILE://{tail}"),
        format!("file://LOCALHOST{tail}"),
        format!("fIlE://LocalHost{tail}"),
    ]
}

#[test]
fn server_matches_recorded_swift_answers() {
    use loom_tools::{json, lsp::launch::Launch, protocol::object};
    use std::{
        io::{self, Read},
        sync::mpsc,
        thread,
        time::Duration,
    };

    let folder = Folder::new("recording", &[
        ("../prelude.loom", "component Badge(text, tint = .red) { Text(text) }"),
        ("../notes.json", r#"{"name": "notes", "summary": "Notes.", "functions": [{"name": "notes.add", "parameters": ["text"], "parameterDetails": [{"name": "text", "type": "string", "nullable": false}], "optional": 0, "kind": "action", "access": "app", "summary": "Adds a note."}]}"#),
        ("parts.loom", "component Tile(text: string) { Text(text) }\nlet caption = \"🙂\""),
    ]);
    let root = folder.0.parent().unwrap();
    let args = [
        "--prelude".to_owned(),
        root.join("prelude.loom").to_str().unwrap().to_owned(),
        "--library".to_owned(),
        root.join("notes.json").to_str().unwrap().to_owned(),
    ];
    let bytes = include_bytes!("../../../Tests/Fixtures/language-server.json.zst");
    let recording = loom_wire_bytes::decode_zstandard(bytes, 14_096_404).unwrap();
    let recording = str::from_utf8(&recording)
        .unwrap()
        .replace("$ROOT", &navigation::uri(root));
    let expected = json::read(recording.as_bytes(), recording.len(), 48, true).unwrap();
    let mut answers = expected.as_list().unwrap().iter();
    assert_eq!(answers.len(), 1913);

    let (input, mut requests) = io::pipe().unwrap();
    let (mut output, writer) = io::pipe().unwrap();
    let server = thread::spawn(move || Launch::new(&args).serve(input, writer));
    let (sender, replies) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut frames = Frames::default();
        let mut buffer = [0; 8192];
        loop {
            let count = output.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            frames.append(&buffer[..count], |item| sender.send(item).unwrap());
        }
    });
    let mut send = |body: &str| frames::write(&mut requests, body.as_bytes()).unwrap();
    let receive = || {
        let item = replies.recv_timeout(Duration::from_secs(60)).unwrap();
        server::parse(&item).unwrap()
    };
    let reply = || loop {
        let value = receive();
        if value.contains("id") {
            break value;
        }
    };
    let mut id = 1;
    send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    assert_eq!(&reply(), answers.next().unwrap());
    let texts = [
        "import notes\r\nimport text\r\nstate name: string = \"é🙂\"\r\nText(name).padding(8).onTap { notes.add(name) }\r\nText(str(text.measure(name)))\r\nBadge(text: name)\r\n",
        "import parts from \"./parts.loom\"\ntype Song { title: string }\nenum Tab { all, unread }\nstate song: Song = [\"title\": \"a\"]\nstate tab: Tab = .all\nparts.Tile(text: song.title)\nif tab == .unread { Text(parts.caption) }",
        "Physics { Rect().body(.dynamic, friction: 1) }\nText(\"a\").onTap { let clock = after(1) { }\n clock.can",
        "Text(\"a",
    ];
    let parts = navigation::uri(&folder.0.join("parts.loom"));
    let at = |c| object([("line", Value::Int(0)), ("character", Value::Int(c))]);
    let text_parameter = object([
        ("uri", Value::string(&parts)),
        ("range", object([("start", at(15)), ("end", at(19))])),
    ]);
    for (number, text) in texts.iter().enumerate() {
        let uri = navigation::uri(&folder.0.join(format!("{number}.loom")));
        send(&open(&uri, text));
        loop {
            let message = receive();
            let params = message.field("params");
            if message.string("method") == Some("textDocument/publishDiagnostics")
                && params.string("uri") == Some(&uri)
                && params.integer("version") == Some(1)
            {
                let issues = object([("issues", params.field("diagnostics").clone())]);
                assert_eq!(&issues, answers.next().unwrap());
                break;
            }
        }
        for (line, row) in text.split(['\r', '\n']).enumerate() {
            for character in 0..=row.encode_utf16().count() {
                for method in ["completion", "hover", "signatureHelp", "definition"] {
                    id += 1;
                    send(&ask(id, method, &uri, line as i64, character as i64));
                    let recorded = answers.next().unwrap();
                    if matches!(id, 1237 | 1241 | 1245 | 1249 | 1253) {
                        assert_eq!((number, method, line), (1, "definition", 5));
                        let answer = |result| {
                            object([
                                ("jsonrpc", Value::string("2.0")),
                                ("id", Value::Int(id)),
                                ("result", result),
                            ])
                        };
                        assert_eq!(recorded, &answer(Value::Null));
                        assert_eq!(reply(), answer(text_parameter.clone()), "{id}");
                    } else {
                        assert_eq!(&reply(), recorded, "{id}: {method} at {line}:{character}");
                    }
                }
            }
        }
        send(&format!(
            r#"{{"method":"textDocument/didClose","params":{{"textDocument":{{"uri":{}}}}}}}"#,
            quote(&uri)
        ));
    }
    assert!(answers.next().is_none());
    id += 1;
    send(&format!(r#"{{"id":{id},"method":"shutdown"}}"#));
    let shutdown = reply();
    assert_eq!(shutdown.integer("id"), Some(id));
    assert!(shutdown.contains("result"));
    send(r#"{"method":"exit"}"#);
    assert_eq!(server.join().unwrap(), 0);
    reader.join().unwrap();
}

#[test]
fn messages_are_cut_from_the_stream_wherever_it_is_split() {
    let mut first = Vec::new();
    let emoji = r#"{"id":1,"method":"ё🙂"}"#;
    frames::write(&mut first, emoji.as_bytes()).unwrap();
    let mut second = Vec::new();
    frames::write(&mut second, br#"{"id":2}"#).unwrap();
    let stream = [first, second.clone()].concat();
    let expected = append(&mut Frames::default(), &stream);
    assert_eq!(expected.len(), 2);
    for cut in 0..=stream.len() {
        let mut frames = Frames::default();
        let mut got = append(&mut frames, &stream[..cut]);
        got.extend(append(&mut frames, &stream[cut..]));
        assert_eq!(got, expected, "{cut}")
    }
    let mut large = Frames::default();
    assert_eq!(
        append(&mut large, b"Content-Length: 9000000\r\n\r\n"),
        [Item::TooLarge(9_000_000)]
    );
    assert_eq!(append(&mut large, &vec![65; 8_999_999]), []);
    assert_eq!(
        append(&mut large, &[b"A".as_slice(), &second].concat()),
        expected[1..]
    );
    for header in [
        "Content-Length: -1\r\n\r\n",
        "Content-Length: x\r\n\r\n",
        "Other: 1\r\n\r\n",
        &"a".repeat(5000),
    ] {
        let mut frames = Frames::default();
        assert_eq!(append(&mut frames, header.as_bytes()), [Item::Broken]);
        assert!(append(&mut frames, &second).is_empty());
    }
}

#[test]
fn a_split_terminator_does_not_count_toward_the_header_limit() {
    let prefix = "Content-Length: 2\r\nX-Padding: ";
    for size in frames::HEADER_LIMIT - 2..=frames::HEADER_LIMIT {
        let mut bytes = prefix.as_bytes().to_vec();
        bytes.resize(size, b'x');
        bytes.extend_from_slice(b"\r\n\r\n{}");
        for cut in size + 1..size + 4 {
            let mut frames = Frames::default();
            assert!(append(&mut frames, &bytes[..cut]).is_empty());
            assert_eq!(
                append(&mut frames, &bytes[cut..]),
                [Item::Message(b"{}".to_vec())]
            );
        }
    }
    let mut frames = Frames::default();
    assert_eq!(
        append(&mut frames, &vec![b'x'; frames::HEADER_LIMIT + 1]),
        [Item::Broken]
    );
}

fn check_positions(edited: &Text) {
    let rebuilt = Text::new(edited.as_str().into());
    assert_eq!(edited.units(), rebuilt.units());
    for unit in 0..=rebuilt.units() {
        let position = rebuilt.position(unit);
        assert_eq!(edited.position(unit), position);
        assert_eq!(edited.offset(position), rebuilt.offset(position));
    }
}

#[test]
fn edits_as_ranges_give_the_same_text_as_the_whole_text() {
    let mut state = 2861u64;
    let mut next = |limit: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize % limit
    };
    let pieces = [
        "a",
        "é",
        "e\u{301}",
        "🙂",
        "\n",
        "\r\n",
        "\r",
        "👩‍👧",
        "\"",
        " ",
        "Text",
    ];
    let mut content = Text::new(String::new());
    let mut expected = Vec::new();
    for _ in 0..3000 {
        let start = next(expected.len() + 1);
        let end = expected.len().min(start + next(4));
        let from = content.position(start);
        let to = content.position(end);
        let first = content.offset(from);
        let last = content.offset(to);
        let new = (0..next(3))
            .map(|_| pieces[next(pieces.len())])
            .collect::<String>();
        if first > last {
            continue;
        }
        expected.splice(first..last, new.encode_utf16());
        expected = String::from_utf16_lossy(&expected).encode_utf16().collect();
        assert!(content.replace(from, to, &new));
        assert_eq!(
            content.as_str().encode_utf16().collect::<Vec<_>>(),
            expected
        );
        assert_eq!(content.units(), expected.len());
        check_positions(&content);
        if expected.len() > 60 {
            content = Text::new(String::new());
            expected.clear()
        }
    }
    let content = Text::new("ab\ncd".into());
    assert_eq!(
        content.offset(Position {
            line: 0,
            character: 99
        }),
        2
    );
    assert_eq!(
        content.offset(Position {
            line: 9,
            character: 0
        }),
        5
    );
}

#[test]
fn ranged_edits_use_utf16_from_either_end_of_a_line() {
    for ending in ["", "\n", "\r\n", "\r"] {
        for line in ["plain", "🙂aé👩‍👧b🙂", "e\u{301}👋"] {
            let prefix = "🦀\r\n";
            let source = format!("{prefix}{line}{ending}");
            let original = Text::new(source.clone());
            let pos = |character| Position { line: 1, character };
            let start = prefix.encode_utf16().count();
            let len = line.encode_utf16().count();
            for a in 0..=len + 1 {
                for b in a..=len + 1 {
                    let mut expected = source.encode_utf16().collect::<Vec<_>>();
                    expected.splice(start + a.min(len)..start + b.min(len), "é".encode_utf16());
                    let mut edited = original.clone();
                    assert!(edited.replace(pos(a), pos(b), "é"));
                    assert_eq!(edited.as_str(), String::from_utf16_lossy(&expected));
                    check_positions(&edited);
                }
            }
        }
    }
}

#[test]
fn replacements_shift_following_lines_in_bytes_and_utf16_independently() {
    let pos = |line, character| Position { line, character };
    for (old, new) in [
        ("alpha", "omega"),
        ("🙂", "éé"),
        ("é", "ab"),
        ("ab", "🙂"),
        ("a\r\nb", "abcd"),
        ("abcd", "a\nbc"),
    ] {
        let mut edited = Text::new(format!("{old}\r\n🙂target\nlast"));
        let end = edited.position(old.encode_utf16().count());
        assert!(edited.replace(pos(0, 0), end, new));
        check_positions(&edited);

        // A second edit also checks the byte index of the following line.
        let next = new.lines().count();
        assert!(edited.replace(pos(next, 2), pos(next, 8), "done"));
        assert_eq!(edited.as_str(), format!("{new}\r\n🙂done\nlast"));
        check_positions(&edited);
    }
}

#[test]
fn inserting_and_joining_lines_keeps_the_surrounding_positions() {
    for text in ["α🙂\na\r\n\n👩‍👧", "\r🙂\nα\r\nb\r", "a\nb\nc\n"] {
        let original = Text::new(text.into());
        for start in 0..=original.units() {
            for end in start..=original.units() {
                for new in ["", "🙂", "\r", "\n", "\r\n", "a\r\nb\nc", "\n\n"] {
                    let mut edited = original.clone();
                    assert!(edited.replace(original.position(start), original.position(end), new));
                    check_positions(&edited);
                }
            }
        }
    }
}

#[test]
fn edits_that_form_crlf_at_either_edge_keep_the_next_line_editable() {
    for (before, after, replacement, line) in [
        ("a\r", "b", "\n", 2),
        ("a", "\nb", "\r", 2),
        ("a\r", "\nb", "", 2),
        ("a\r", "\nb", "\n🙂\r", 3),
        ("a", "b", "\r🙂\r\n", 3),
    ] {
        let mut text = Text::new(format!("{before}x{after}\r\nlast line"));
        let start = before.encode_utf16().count();
        let from = text.position(start);
        let to = text.position(start + 1);
        assert!(text.replace(from, to, replacement));
        check_positions(&text);
        let pos = |character| Position { line, character };
        assert!(text.replace(pos(0), pos(4), "next"));
        assert_eq!(
            text.as_str(),
            format!("{before}{replacement}{after}\r\nnext line")
        );
        check_positions(&text);
    }
}

#[test]
fn diagnostic_ranges_survive_edits_to_unicode_and_line_endings() {
    let mut server = Server::default();
    let source = concat!(
        "VStack {\r\n",
        "    Text(\"🌲e\u{301}\")\r\n",
        "    Text(\"🌲e\u{301}\\q\")\r\n",
        "    Text(\"\\q\")\n}",
    );
    exchange(
        &mut server,
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open("untitled:page", source),
        ],
    );
    let check = |server: &mut Server| {
        let report = server.work().unwrap();
        let issues = report
            .field("params")
            .field("diagnostics")
            .as_list()
            .unwrap();
        assert_eq!(issues.len(), 2);
        assert_eq!(span(issues[0].field("range")), [2, 14, 2, 15]);
        assert_eq!(span(issues[1].field("range")), [3, 10, 3, 11]);
    };
    check(&mut server);
    for (version, start, line, end, text) in [
        (2, 10, 1, 12, "Z"),
        (3, 15, 2, 0, "\r"),
        (4, 15, 2, 0, "\n"),
    ] {
        let change = format!(
            r#"{{"method":"textDocument/didChange","params":{{
                "textDocument":{{"uri":"untitled:page","version":{version}}},
                "contentChanges":[{{"range":{{
                    "start":{{"line":1,"character":{start}}},
                    "end":{{"line":{line},"character":{end}}}
                }},"text":{}}}]
            }}}}"#,
            quote(text)
        );
        exchange(&mut server, &[change]);
        check(&mut server);
    }
}

#[test]
fn every_accepted_local_uri_spelling_decodes_to_the_same_path() {
    let folder = Folder::new("spellings", &[]);
    let name = "Пример File # %.loom";
    let expected = folder.0.join(name);
    for uri in spellings(&navigation::uri(&folder.0.join(name))) {
        assert_eq!(navigation::file(&uri), Some(expected.clone()), "{uri}");
    }
}

#[test]
fn remote_malformed_and_nonlocal_uris_stay_refused() {
    for uri in [
        "file://example.com/one.loom",
        "FILE://EXAMPLE.COM/C:/one.loom",
        "file://LocalHost.evil.com/C:/one.loom",
        "file://localhost:8080/C:/one.loom",
        "file://127.0.0.1/one.loom",
        "https://localhost/one.loom",
        "untitled:one.loom",
        "file:///C:/one.loom?a=b",
        "FILE:///C:/one.loom#фрагмент",
        "file:///C:/one.loom%zz",
        "file:///C:/one.loom%2",
        "file:///C%zz:/one.loom",
        "file:one.loom",
        "file:localhost/one.loom",
        "file:/one.loom?query",
        "file:/one.loom#fragment",
        "file:/one%zz.loom",
        "file://",
        "file:",
        "FILE",
        "",
        "файл:///C:/one.loom",
        "FILE://сервер/C:/one.loom",
        "file://🙂/one.loom",
    ] {
        assert_eq!(navigation::file(uri), None, "{uri}");
    }
}

#[test]
fn definitions_and_references_match_for_every_local_uri_spelling() {
    for (one, style) in [
        ("one.loom", "ascii"),
        ("one file.loom", "spaces"),
        ("Документ # %.loom", "cyrillic"),
    ] {
        let folder = Folder::new(
            style,
            &[("parts.loom", PARTS), (one, ONE), ("two.loom", TWO)],
        );
        let parts = navigation::uri(&folder.0.join("parts.loom"));
        let two = navigation::uri(&folder.0.join("two.loom"));
        for uri in spellings(&navigation::uri(&folder.0.join(one))) {
            let mut server = Server::default();
            let replies = exchange(
                &mut server,
                &[
                    r#"{"id":1,"method":"initialize","params":{}}"#.into(),
                    open(&uri, ONE),
                    ask(3, "definition", &uri, 1, 8),
                    ask(4, "references", &uri, 1, 8),
                    r#"{"id":5,"method":"shutdown"}"#.into(),
                    r#"{"method":"exit"}"#.into(),
                ],
            );
            assert_eq!(server.exit, Some(0), "{uri}");
            assert_eq!(replies.len(), 4, "{uri}");
            let place = replies[1].field("result");
            assert_eq!(place.string("uri"), Some(parts.as_str()), "{uri}");
            assert_eq!(span(place.field("range")), [0, 10, 0, 14], "{uri}");
            let refs = replies[2].field("result").as_list().unwrap();
            assert_eq!(refs.len(), 3, "{uri}");
            let uris: Vec<_> = refs.iter().filter_map(|v| v.string("uri")).collect();
            assert_eq!(uris, [parts.as_str(), uri.as_str(), two.as_str()], "{uri}");
        }
    }
}

#[test]
fn definition_uses_an_edited_module_opened_without_an_authority() {
    let folder = Folder::new("edited", &[("parts.loom", PARTS), ("one.loom", ONE)]);
    let uri = navigation::uri(&folder.0.join("one.loom"));
    let parts = navigation::uri(&folder.0.join("parts.loom")).replacen("file://", "file:", 1);
    let replies = exchange(
        &mut Server::default(),
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open(&uri, ONE),
            open(&parts, &format!("\n{PARTS}")),
            ask(2, "definition", &uri, 1, 8),
        ],
    );
    let place = replies[1].field("result");
    assert_eq!(place.string("uri"), Some(parts.as_str()));
    assert_eq!(span(place.field("range")), [1, 10, 1, 14]);
}

#[test]
fn a_remote_uri_still_gets_null_navigation_without_any_host_access() {
    let uri = "file://example.com/Loom/one.loom";
    let mut server = Server::default();
    let replies = exchange(
        &mut server,
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open(uri, ONE),
            ask(3, "definition", uri, 1, 8),
            ask(4, "references", uri, 1, 8),
            r#"{"id":5,"method":"shutdown"}"#.into(),
            r#"{"method":"exit"}"#.into(),
        ],
    );
    assert_eq!(server.exit, Some(0));
    assert_eq!(replies.len(), 4);
    assert_eq!(replies[1].field("result"), &Value::Null);
    assert_eq!(replies[2].field("result"), &Value::Null);
}

#[test]
fn lsp_completion_and_hover_handle_foreach_locals_unicode_and_enum_all_cases() {
    let uri = "untitled:parity.loom";
    let source = concat!(
        "type Café { title: string }\n",
        "enum Tab { all, unread }\n",
        "component Rows(items: [Cafe\u{301}]) {\n",
        "    ForEach item in items {\n",
        "        Text(item.title)\n",
        "    }\n",
        "}\n",
        "VStack {\n",
        "    let local: [Café] = []\n",
        "    ForEach row in local {\n",
        "        Text(row.title)\n",
        "    }\n",
        "    Text(Tab.allCases)\n",
        "}\n",
    );
    let mut server = Server::default();
    let replies = exchange(
        &mut server,
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open(uri, source),
            ask(2, "completion", uri, 4, 18),
            ask(3, "hover", uri, 4, 19),
            ask(4, "completion", uri, 10, 17),
            ask(5, "hover", uri, 10, 18),
            ask(6, "completion", uri, 12, 13),
            ask(7, "hover", uri, 12, 15),
            r#"{"id":8,"method":"shutdown"}"#.into(),
            r#"{"method":"exit"}"#.into(),
        ],
    );
    assert_eq!(server.exit, Some(0));
    fn labels(reply: &Value) -> Vec<&str> {
        reply
            .field("result")
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .map(|item| item.string("label").unwrap())
            .collect()
    }
    fn hover(reply: &Value) -> &str {
        reply
            .field("result")
            .field("contents")
            .string("value")
            .unwrap_or_default()
    }
    assert_eq!(labels(&replies[1]), ["title"]);
    assert!(hover(&replies[2]).contains("title: string"), "{}", hover(&replies[2]));
    assert_eq!(labels(&replies[3]), ["title"]);
    assert!(hover(&replies[4]).contains("title: string"), "{}", hover(&replies[4]));
    assert_eq!(labels(&replies[5]), ["all", "unread", "allCases"]);
    assert!(
        hover(&replies[6]).contains("Tab.allCases: [Tab]"),
        "{}",
        hover(&replies[6])
    );
}

fn published(server: &mut Server, uri: &str) -> Vec<String> {
    let mut last = Vec::new();
    while server.has_work() {
        let Some(message) = server.work() else {
            continue;
        };
        let params = message.field("params");
        if params.string("uri") == Some(uri) {
            last = params
                .field("diagnostics")
                .as_list()
                .unwrap()
                .iter()
                .map(|issue| issue.string("message").unwrap().to_owned())
                .collect();
        }
    }
    last
}

#[test]
fn a_page_beside_a_prelude_gets_the_errors_that_check_reports() {
    let folder = Folder::new(
        "nearby-prelude",
        &[
            ("prelude.loom", "component Badge() { Text(\"Welcome\") }\n"),
            ("screens/page.loom", "Badge()\n"),
        ],
    );
    let page = navigation::uri(&folder.0.join("screens/page.loom"));
    let prelude = navigation::uri(&folder.0.join("prelude.loom"));
    let mut server = Server::new(Default::default(), Default::default());
    exchange(&mut server, &[r#"{"id":1,"method":"initialize"}"#.into()]);
    exchange(&mut server, &[open(&page, "Badge()\n")]);
    assert_eq!(published(&mut server, &page), Vec::<String>::new());
    exchange(
        &mut server,
        &[open(&prelude, "component Label() { Text(\"Welcome\") }\n")],
    );
    let unknown = published(&mut server, &page);
    assert!(unknown.iter().any(|m| m.contains("Badge")), "{unknown:?}");
}

const BADGE: &str = "component Badge() { Text(\"A\") }\n";
const CHIP: &str = "component Chip() { Text(\"B\") }\n";

fn labels(server: &mut Server, uri: &str) -> Vec<String> {
    let replies = exchange(server, &[ask(7, "completion", uri, 0, 3)]);
    let items = replies[0].field("result").field("items").as_list().unwrap();
    items
        .iter()
        .map(|item| item.string("label").unwrap().to_owned())
        .collect()
}

fn offers(server: &mut Server, uri: &str, name: &str) -> bool {
    labels(server, uri).iter().any(|label| label == name)
}

fn places(server: &mut Server, method: &str, uri: &str, character: i64) -> Vec<String> {
    let replies = exchange(server, &[ask(8, method, uri, 0, character)]);
    let result = replies[0].field("result");
    let all = result.as_list().unwrap_or(std::slice::from_ref(result));
    all.iter()
        .filter_map(|place| place.string("uri"))
        .map(str::to_owned)
        .collect()
}

fn started(environment: loom_tools::check::Environment, host: server::Host) -> Server {
    let mut server = Server::new(environment, host);
    exchange(&mut server, &[r#"{"id":1,"method":"initialize"}"#.into()]);
    server
}

#[test]
fn each_folder_gets_the_names_of_its_own_nearby_prelude() {
    let folder = Folder::new(
        "two-preludes",
        &[
            ("a/prelude.loom", BADGE),
            ("a/page.loom", "Badge()\n"),
            ("a/near/prelude.loom", BADGE),
            ("a/near/page.loom", "Badge()\n"),
            ("b/prelude.loom", CHIP),
            ("b/page.loom", "Chip()\n"),
        ],
    );
    let uri = |path: &str| navigation::uri(&folder.0.join(path));
    let (a, b) = (uri("a/page.loom"), uri("b/page.loom"));
    let prelude = uri("a/prelude.loom");
    let mut server = started(Default::default(), Default::default());
    exchange(&mut server, &[open(&a, "Badge()\n"), open(&b, "Chip()\n")]);
    assert!(offers(&mut server, &a, "Badge"));
    assert!(offers(&mut server, &b, "Chip"));
    assert!(offers(&mut server, &a, "Badge") && !offers(&mut server, &a, "Chip"));
    assert!(!offers(&mut server, &b, "Badge"));
    let hover = exchange(&mut server, &[ask(2, "hover", &a, 0, 2)]);
    let contents = hover[0].field("result").field("contents");
    assert!(
        contents
            .string("value")
            .is_some_and(|v| v.contains("Badge"))
    );
    let defined = places(&mut server, "definition", &a, 2);
    assert_eq!(defined, std::slice::from_ref(&prelude));
    let found = places(&mut server, "references", &a, 2);
    assert_eq!(found, [prelude.clone(), a.clone()]);
    exchange(&mut server, &[open(&prelude, BADGE)]);
    let found = places(&mut server, "references", &prelude, 12);
    assert_eq!(found, [prelude.clone(), a.clone()]);
}

#[test]
fn a_new_prelude_is_visible_before_its_first_save_and_disappears_on_close() {
    let folder = Folder::new("new-prelude", &[("page.loom", "Badge()\n")]);
    let page = navigation::uri(&folder.0.join("page.loom"));
    let prelude = navigation::uri(&folder.0.join("prelude.loom"));
    let mut server = started(Default::default(), Default::default());
    exchange(&mut server, &[open(&page, "Badge()\n")]);
    let before = published(&mut server, &page);
    assert!(before.iter().any(|m| m.contains("Badge")), "{before:?}");
    exchange(&mut server, &[open(&prelude, BADGE)]);
    assert!(published(&mut server, &page).is_empty());
    assert!(offers(&mut server, &page, "Badge"));
    assert_eq!(
        places(&mut server, "definition", &page, 2),
        std::slice::from_ref(&prelude)
    );
    assert_eq!(
        places(&mut server, "references", &page, 2),
        [prelude.clone(), page.clone()]
    );
    for (version, text, visible) in [(2, CHIP, false), (3, BADGE, true)] {
        let change = format!(
            r#"{{"method":"textDocument/didChange","params":{{
                "textDocument":{{"uri":{},"version":{version}}},
                "contentChanges":[{{"text":{}}}]
            }}}}"#,
            quote(&prelude),
            quote(text)
        );
        exchange(&mut server, &[change]);
        assert_eq!(offers(&mut server, &page, "Badge"), visible);
        assert_eq!(published(&mut server, &page).is_empty(), visible);
    }
    let close = format!(
        r#"{{"method":"textDocument/didClose","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        quote(&prelude)
    );
    exchange(&mut server, &[close]);
    assert_eq!(published(&mut server, &page), before);
    assert!(!offers(&mut server, &page, "Badge"));
}

#[test]
fn a_new_prelude_and_a_saved_one_follow_the_same_folder_order() {
    let folder = Folder::new(
        "new-prelude-order",
        &[("prelude.loom", CHIP), ("screens/page.loom", "Badge()\n")],
    );
    let page = navigation::uri(&folder.0.join("screens/page.loom"));
    let near = navigation::uri(&folder.0.join("screens/prelude.loom"));
    let mut server = started(Default::default(), Default::default());
    exchange(&mut server, &[open(&near, BADGE), open(&page, "Badge()\n")]);
    assert_eq!(places(&mut server, "definition", &page, 2), [near]);
    fs::create_dir_all(folder.0.join("assets/prelude")).unwrap();
    let nested = folder.0.join("assets/prelude/prelude.loom");
    fs::write(&nested, BADGE).unwrap();
    assert_eq!(
        places(&mut server, "definition", &page, 2),
        [navigation::uri(&nested)]
    );
}

#[cfg(unix)]
#[test]
fn a_new_prelude_in_linked_assets_keeps_its_editor_uri() {
    let folder = Folder::new("linked-prelude", &[("page.loom", "Badge()\n")]);
    let shared = folder.0.join("shared");
    fs::create_dir(&shared).unwrap();
    std::os::unix::fs::symlink(shared, folder.0.join("assets")).unwrap();
    let page = navigation::uri(&folder.0.join("page.loom"));
    let prelude = navigation::uri(&folder.0.join("assets/prelude.loom"));
    let mut server = started(Default::default(), Default::default());
    exchange(
        &mut server,
        &[open(&prelude, BADGE), open(&page, "Badge()\n")],
    );
    assert_eq!(
        places(&mut server, "definition", &page, 2),
        std::slice::from_ref(&prelude)
    );
    let other = folder.0.join("other");
    fs::create_dir(&other).unwrap();
    fs::remove_file(folder.0.join("assets")).unwrap();
    std::os::unix::fs::symlink(other, folder.0.join("assets")).unwrap();
    let watched = format!(
        r#"{{"method":"workspace/didChangeWatchedFiles","params":{{"changes":[{{"uri":{},"type":2}}]}}}}"#,
        quote(&prelude)
    );
    exchange(&mut server, &[watched]);
    assert_eq!(places(&mut server, "definition", &page, 2), [prelude]);
}

#[cfg(unix)]
#[test]
fn an_edit_through_a_moved_link_stops_shadowing_the_old_prelude() {
    let folder = Folder::new(
        "moved-prelude",
        &[("old/prelude.loom", CHIP), ("old/page.loom", "Badge()\n")],
    );
    let link = folder.0.join("assets");
    std::os::unix::fs::symlink(folder.0.join("old"), &link).unwrap();
    let old_page = navigation::uri(&folder.0.join("old/page.loom"));
    let prelude = navigation::uri(&link.join("prelude.loom"));
    let mut server = started(Default::default(), Default::default());
    exchange(
        &mut server,
        &[open(&prelude, BADGE), open(&old_page, "Badge()\n")],
    );
    assert!(offers(&mut server, &old_page, "Badge"));
    fs::remove_file(&link).unwrap();
    fs::create_dir(folder.0.join("new")).unwrap();
    std::os::unix::fs::symlink(folder.0.join("new"), &link).unwrap();
    let change = format!(
        r#"{{"method":"textDocument/didChange","params":{{
            "textDocument":{{"uri":{},"version":2}},
            "contentChanges":[{{"text":{}}}]
        }}}}"#,
        quote(&prelude),
        quote(BADGE)
    );
    exchange(&mut server, &[change]);
    assert!(!offers(&mut server, &old_page, "Badge"));
}

#[test]
fn the_nearby_prelude_is_read_again_after_a_change_a_close_and_a_removal() {
    let folder = Folder::new(
        "changed-prelude",
        &[
            ("prelude.loom", BADGE),
            ("badge.loom", "Badge()\n"),
            ("chip.loom", "Chip()\n"),
        ],
    );
    let uri = |path: &str| navigation::uri(&folder.0.join(path));
    let (badge, chip) = (uri("badge.loom"), uri("chip.loom"));
    let prelude = uri("prelude.loom");
    let watched = format!(
        r#"{{"method":"workspace/didChangeWatchedFiles","params":{{"changes":[{{"uri":{},"type":2}}]}}}}"#,
        quote(&prelude)
    );
    let mut server = started(Default::default(), Default::default());
    exchange(
        &mut server,
        &[open(&badge, "Badge()\n"), open(&chip, "Chip()\n")],
    );
    assert!(offers(&mut server, &badge, "Badge"));
    fs::write(folder.0.join("prelude.loom"), CHIP).unwrap();
    assert!(offers(&mut server, &badge, "Badge"));
    exchange(&mut server, std::slice::from_ref(&watched));
    assert!(offers(&mut server, &chip, "Chip") && !offers(&mut server, &badge, "Badge"));
    exchange(&mut server, &[open(&prelude, BADGE)]);
    assert!(offers(&mut server, &badge, "Badge") && !offers(&mut server, &chip, "Chip"));
    let close = format!(
        r#"{{"method":"textDocument/didClose","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        quote(&prelude)
    );
    exchange(&mut server, &[close]);
    assert!(offers(&mut server, &chip, "Chip") && !offers(&mut server, &badge, "Badge"));
    fs::remove_file(folder.0.join("prelude.loom")).unwrap();
    exchange(&mut server, &[watched]);
    assert!(!offers(&mut server, &chip, "Chip"));
}

#[test]
fn a_broken_nearby_prelude_keeps_the_syntax_errors_of_the_page() {
    let folder = Folder::new(
        "broken-prelude",
        &[("prelude.loom", "component Badge( {\n"), ("page.loom", "")],
    );
    let page = navigation::uri(&folder.0.join("page.loom"));
    let prelude = navigation::uri(&folder.0.join("prelude.loom"));
    let mut server = started(Default::default(), Default::default());
    exchange(&mut server, &[open(&page, "Text(\"a\"\n")]);
    let mut counts = std::collections::BTreeMap::new();
    while server.has_work() {
        if let Some(message) = server.work() {
            let params = message.field("params");
            let issues = params.field("diagnostics").as_list().unwrap().len();
            counts.insert(params.string("uri").unwrap().to_owned(), issues);
        }
    }
    assert_eq!(counts.get(&prelude), Some(&1), "{counts:?}");
    assert_eq!(counts.get(&page), Some(&1), "{counts:?}");
}

#[test]
fn user_trust_and_a_supplied_prelude_ignore_the_nearby_file() {
    let folder = Folder::new("ignored-prelude", &[("prelude.loom", BADGE)]);
    let page = navigation::uri(&folder.0.join("page.loom"));
    let user = loom_tools::check::Environment {
        trust: loom_compiler::Trust::User,
        ..Default::default()
    };
    let mut server = started(user, Default::default());
    exchange(&mut server, &[open(&page, "Badge()\n")]);
    assert!(!offers(&mut server, &page, "Badge"));
    let host = server::Host {
        prelude: Some(CHIP.into()),
        ..Default::default()
    };
    let mut server = started(Default::default(), host);
    exchange(&mut server, &[open(&page, "Badge()\n")]);
    assert!(!offers(&mut server, &page, "Badge"));
}
