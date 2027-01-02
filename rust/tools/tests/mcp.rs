#![forbid(unsafe_code)]
use loom_tools::{
    Value, json,
    mcp::{FRAME_LIMIT, Parameters, Server, client::*},
    protocol::{Fields, encode, object},
};
use std::{cell::RefCell, io::BufReader};
const INIT:&[u8]=br#"{"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"Claude Code"}},"id":1}"#;
fn call(method: &str, args: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":"call","method":"tools/call","params":{{"name":"loom_{method}","arguments":{args}}}}}"#
    )
}
#[test]
fn malformed_requests_do_not_reach_tools() {
    let mut server = Server::new(None, |_, _, _| panic!());
    let mut code = |data: &[u8]| {
        server
            .respond(data)
            .and_then(|v| v.field("error").integer("code"))
    };
    assert_eq!(code(b"{"), Some(-32700));
    assert_eq!(code(b"[]"), Some(-32600));
    for id in ["null", "false", "{}"] {
        assert_eq!(
            code(format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"ping"}}"#).as_bytes()),
            Some(-32600)
        )
    }
    assert_eq!(
        code(br#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}"#),
        Some(-32601)
    );
    assert_eq!(code(INIT), None);
    assert_eq!(code(INIT), Some(-32602));
    for (method, args) in [
        ("pair", "{}"),
        ("logs", r#"{"project":"p","since":true}"#),
        ("read_file", r#"{"path":1}"#),
        ("undo", r#"{"steps":false}"#),
        ("graph", r#"{"offset":1.5}"#),
    ] {
        assert_eq!(code(call(method, args).as_bytes()), Some(-32602))
    }
}
#[test]
fn stdio_frame_limits_and_notifications() {
    let ping = r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#;
    let mut input = vec![b' '; FRAME_LIMIT + 1];
    input.extend_from_slice(
        format!("\n{ping}\n{{\"jsonrpc\":\"2.0\",\"method\":\"ping\"}}\n{ping}").as_bytes(),
    );
    let mut output = Vec::new();
    Server::new(None, |_, _, _| panic!())
        .serve(BufReader::with_capacity(257, input.as_slice()), &mut output)
        .unwrap();
    let responses = output
        .split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|line| json::read(line, 32, 8, false).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0].field("error").integer("code"), Some(-32700));
    assert_eq!(responses[1].integer("id"), Some(2));
}
#[test]
fn lookup_edit_and_design_review_round_trip() {
    let seen = RefCell::new(Vec::new());
    let mut server = Server::new(None, |name, method, fields| {
        assert_eq!(name, "Claude Code");
        seen.borrow_mut().push((method.to_string(), fields.clone()));
        Ok(match method{
            "design_review"=>json::parse(r#"{"issues":[{"rule":"alignment"},{"rule":"bounce"}],"images":[{"base64":"a"},{"base64":"b"}]}"#).unwrap(),
            "screenshot"=>object([("base64",Value::string("abc"))]),
            _=>object([("passed",Value::Bool(true)),("canUndo",Value::Bool(true))])
        })
    });
    server.respond(INIT).unwrap();
    let list = server
        .respond(br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
        .unwrap();
    let tools = list.field("result").field("tools").as_list().unwrap();
    let tool = |name| {
        tools
            .iter()
            .find(|t| t.string("name") == Some(name))
            .unwrap()
    };
    assert!(
        tool("loom_docs")
            .string("description")
            .unwrap()
            .contains("pageInset")
    );
    let props = tool("loom_edit_screen")
        .field("inputSchema")
        .field("properties");
    assert_eq!(props.field("edits").string("type"), Some("array"));
    assert_eq!(props.field("dry_run").string("type"), Some("boolean"));
    assert_eq!(
        tool("loom_examples")
            .field("inputSchema")
            .field("properties")
            .field("limit")
            .integer("maximum"),
        Some(40)
    );
    for (method, args) in [
        (
            "edit_screen",
            r#"{"id":"main.tabbar","edits":[{"old":"a","new":"b"}],"request":"hide contacts","dry_run":false}"#,
        ),
        ("undo", r#"{"id":"main.tabbar","steps":2}"#),
        ("goto", r#"{"id":"components","version":0}"#),
        ("list_screens", "{}"),
        ("examples", r#"{"query":".counter()","limit":5}"#),
        ("component", r#"{"name":"EmptyState"}"#),
        ("api", r#"{"query":"open a chat"}"#),
        ("design_review", r#"{"id":"settings.main"}"#),
        ("screenshot", r#"{"project":"demo"}"#),
    ] {
        let response = server.respond(call(method, args).as_bytes()).unwrap();
        assert_eq!(
            seen.borrow().last().unwrap().0,
            method,
            "{}",
            encode(&response)
        );
        let content = response.field("result").field("content").as_list().unwrap();
        match method {
            "design_review" => {
                assert_eq!(content.len(), 3);
                let text = content[0].string("text").unwrap();
                assert!(
                    text.contains("alignment")
                        && text.contains("bounce")
                        && !text.contains("base64")
                );
                assert_eq!(content[2].string("mimeType"), Some("image/png"));
                assert_eq!(content[2].string("data"), Some("b"));
            }
            "screenshot" => assert_eq!(content[0].string("data"), Some("abc")),
            _ => assert_eq!(
                content[0].string("text"),
                Some(r#"{"canUndo":true,"passed":true}"#)
            ),
        }
    }
    let fields = seen.into_inner();
    assert_eq!(fields[0].1["edits"], r#"[{"new":"b","old":"a"}]"#);
    assert_eq!(fields[0].1["dry_run"], "false");
    assert_eq!(fields[1].1["steps"], "2");
    assert_eq!(fields[2].1["version"], "0");
}
struct Harness<'a> {
    calls: &'a RefCell<Vec<String>>,
    denied: Option<&'a str>,
}
impl Transport for Harness<'_> {
    fn exchange(&mut self, request: Request<'_>) -> Result<Value, Failure> {
        let mut calls = self.calls.borrow_mut();
        calls.push(request.method.into());
        let frame = request.frame("id").unwrap();
        let v = json::read(&frame, 32, 10, true).unwrap();
        assert_eq!(v.string("id"), Some("id"));
        if request.method == "pair" {
            assert_eq!(request.timeout_seconds(), 120);
            assert!(!v.contains("token"));
            if let Some(code) = self.denied {
                return Err(Failure::new(code, "Denied."));
            }
            return Ok(object([("token", Value::string(&("A".repeat(43) + "=")))]));
        }
        assert_eq!(request.timeout_seconds(), 60);
        assert_eq!(v.string("token").unwrap().len(), 44);
        if calls.len() == 4 {
            return Err(Failure::new("unauthorized", "Expired."));
        }
        reply(
            "id",
            br#"{"v":1,"id":"id","ok":true,"result":[{"project":"example"}]}"#,
        )
    }
}
#[test]
fn pairing_denial_and_session_renewal() {
    for denied in ["denied", "timeout", "cooldown"] {
        let calls = RefCell::new(vec![]);
        let mut client = Client::new(Harness {
            calls: &calls,
            denied: Some(denied),
        });
        for _ in 0..2 {
            assert!(
                client
                    .call("Example", "list_projects", &Parameters::new())
                    .unwrap_err()
                    .contains("loom dev pair")
            )
        }
        assert_eq!(calls.borrow().len(), 1);
    }
    let calls = RefCell::new(vec![]);
    let mut client = Client::new(Harness {
        calls: &calls,
        denied: None,
    });
    for _ in 0..3 {
        let result = client
            .call("Claude Code", "list_projects", &Parameters::new())
            .unwrap();
        assert_eq!(encode(&result), r#"[{"project":"example"}]"#)
    }
    assert_eq!(
        *calls.borrow(),
        [
            "pair",
            "list_projects",
            "list_projects",
            "list_projects",
            "pair",
            "list_projects"
        ]
    );
    assert!(reply("wrong", br#"{"v":1,"id":"id","ok":true,"result":1}"#).is_err());
}
#[test]
fn string_edits_are_rejected_as_invalid_argument_type() {
    let called = RefCell::new(false);
    let mut server = Server::new(None, |_, _, _| {
        *called.borrow_mut() = true;
        Ok(object([("ok", Value::Bool(true))]))
    });
    assert!(
        server
            .respond(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"test"}}}"#)
            .is_some()
    );
    for method in ["loom_edit_screen", "loom_ast"] {
        for edits in [
            r#""[]""#,
            r#""[{\"old\":\"a\",\"new\":\"b\"}]""#,
            r#""not-json""#,
            "123",
            r#"{"old":"a","new":"b"}"#,
            r#"[{"old":1}]"#,
        ] {
            let request = format!(
                r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"{method}","arguments":{{"id":"main.tabbar","edits":{edits}}}}}}}"#
            );
            let response = server.respond(request.as_bytes()).unwrap();
            let err = response.field("error");
            assert_eq!(err.integer("code"), Some(-32602), "{method} {edits}: {}", encode(&response));
            assert_eq!(err.string("message"), Some("Invalid argument type for edits."), "{method} {edits}");
            assert!(!*called.borrow(), "{method} {edits} reached handler");
        }
    }
    let valid = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"loom_edit_screen","arguments":{"id":"main.tabbar","edits":[{"old":"a","new":"b"}]}}}"#;
    let response = server.respond(valid.as_bytes()).unwrap();
    assert!(response.field("error").is_null(), "{}", encode(&response));
    assert!(*called.borrow());
}
