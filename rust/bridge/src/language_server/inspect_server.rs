use super::inspector::{self, Reply, Server};
use loom_compiler::{Record, Value, json, language::Fields};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

struct Pending {
    next_id: u64,
    replies: HashMap<u64, Reply>,
}

struct InspectorHost {
    server: Mutex<Option<Server>>,
    stop: Arc<AtomicBool>,
    pending: Mutex<Pending>,
}

impl InspectorHost {
    fn new() -> Self {
        Self {
            server: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            pending: Mutex::new(Pending {
                next_id: 1,
                replies: HashMap::new(),
            }),
        }
    }

    fn stop_server(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let server = self.server.lock().unwrap_or_else(PoisonError::into_inner).take();
        drop(server);
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replies
            .clear();
    }
}

impl Drop for InspectorHost {
    fn drop(&mut self) {
        self.stop_server();
    }
}

fn encode(value: &Value) -> String {
    let mut out = String::new();
    json::write_value(value, &mut out);
    out
}

fn encode_error(error: &inspector::Error) -> String {
    let mut out = Record::empty();
    out.set("ok", Value::Bool(false));
    out.set("code", Value::string(&error.code));
    out.set("message", Value::string(&error.message));
    encode(&Value::Record(out))
}

fn host(request: &Value) -> Result<Arc<InspectorHost>, String> {
    let id = request
        .integer("handle")
        .and_then(|n| u64::try_from(n).ok())
        .ok_or("missing inspector handle")?;
    crate::find::<InspectorHost>(id).ok_or_else(|| "unknown inspector handle".into())
}

pub(super) fn open() -> crate::LoomBridgeAnswer {
    crate::keep(|_| 0, || Some(InspectorHost::new()))
}

pub(super) fn reply(handle_id: u64, body: &[u8]) -> Option<Vec<u8>> {
    let host = crate::find::<InspectorHost>(handle_id)?;
    let (request_bytes, payload) = body.split_first_chunk::<8>()?;
    let request_id = u64::from_le_bytes(*request_bytes);
    let reply = host
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replies
        .remove(&request_id);
    if let Some(reply) = reply {
        reply.send(payload);
    }
    Some(Vec::new())
}

pub(super) fn call(request: &Value) -> Result<String, String> {
    match request.string("action").ok_or("missing inspector action")? {
        "generateToken" => Ok(inspector::generate_token()),
        #[cfg(test)]
        "matchesToken" => {
            let sent = request.string("sent").unwrap_or("");
            let expected = request.string("expected").unwrap_or("");
            Ok(if inspector::matches_token(sent, expected) { "true" } else { "false" }.into())
        }
        #[cfg(test)]
        "parse" => {
            let data = request.string("data").unwrap_or("");
            let token = request.string("token").unwrap_or("");
            let input_allowed = request.field("inputAllowed").is_truthy();
            match inspector::Request::parse(data.as_bytes(), token, input_allowed) {
                Ok(parsed) => {
                    let mut out = Record::empty();
                    out.set("ok", Value::Bool(true));
                    out.set("cmd", Value::string(parsed.command.name()));
                    out.set("args", Value::Record(parsed.args));
                    Ok(encode(&Value::Record(out)))
                }
                Err(error) => Ok(encode_error(&error)),
            }
        }
        "start" => {
            let host = host(request)?;
            let socket = request.string("socket").ok_or("missing socket")?;
            let info = request.string("info").ok_or("missing info")?;
            let token = request.string("token").map(str::to_owned);
            let mut guard = host.server.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = guard.as_ref() {
                let mut out = Record::empty();
                out.set("ok", Value::Bool(true));
                out.set("socket", Value::string(&existing.socket));
                out.set("token", Value::string(&existing.token));
                return Ok(encode(&Value::Record(out)));
            }
            host.stop.store(false, Ordering::SeqCst);
            match Server::start(socket, Path::new(info), token, true) {
                Ok(server) => {
                    let mut out = Record::empty();
                    out.set("ok", Value::Bool(true));
                    out.set("socket", Value::string(&server.socket));
                    out.set("token", Value::string(&server.token));
                    *guard = Some(server);
                    Ok(encode(&Value::Record(out)))
                }
                Err(error) => Ok(encode_error(&error)),
            }
        }
        "next" => {
            let host = host(request)?;
            let guard = host.server.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(server) = guard.as_ref() else {
                return Ok("{}".into());
            };
            let Some(incoming) = server.next(&host.stop) else {
                return Ok("{}".into());
            };
            let (parsed, reply) = incoming.into_parts();
            let cmd = parsed.command.name();
            let needs_input = parsed.command.needs_input();
            let mut pending = host.pending.lock().unwrap_or_else(PoisonError::into_inner);
            let request_id = pending.next_id;
            pending.next_id = pending.next_id.wrapping_add(1).max(1);
            pending.replies.insert(request_id, reply);
            drop(pending);
            drop(guard);
            let mut out = Record::empty();
            out.set("id", Value::Int(request_id as i64));
            out.set("cmd", Value::string(cmd));
            out.set("needsInput", Value::Bool(needs_input));
            out.set("args", Value::Record(parsed.args));
            Ok(encode(&Value::Record(out)))
        }
        "stop" => {
            let host = host(request)?;
            host.stop_server();
            Ok("true".into())
        }
        _ => Err("unknown inspector action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[cfg(unix)]
    fn connect(address: &str) -> std::os::unix::net::UnixStream {
        std::os::unix::net::UnixStream::connect(address).unwrap()
    }

    #[cfg(not(unix))]
    fn connect(address: &str) -> std::net::TcpStream {
        std::net::TcpStream::connect(address).unwrap()
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("loom-insp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ask(pairs: &[(&str, Value)]) -> Result<String, String> {
        let mut record = Record::empty();
        for (k, v) in pairs {
            record.set(k, v.clone());
        }
        call(&Value::Record(record))
    }

    fn ask_json(pairs: &[(&str, Value)]) -> Value {
        let text = ask(pairs).unwrap();
        json::read(text.as_bytes(), 65_536, 52, true).unwrap()
    }

    fn raw_reply(handle: u64, request_id: u64, payload: &[u8]) {
        let mut packet = Vec::with_capacity(16 + payload.len());
        packet.extend_from_slice(&handle.to_le_bytes());
        packet.extend_from_slice(&request_id.to_le_bytes());
        packet.extend_from_slice(payload);
        let answer = super::super::request(6, &packet);
        assert_eq!(answer.state, 0);
        assert!(crate::free(answer.id));
    }

    #[test]
    fn token_generation_and_matching() {
        let t1 = ask(&[("action", Value::string("generateToken"))]).unwrap();
        let t2 = ask(&[("action", Value::string("generateToken"))]).unwrap();
        assert_eq!(t1.len(), 64);
        assert!(t1.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(t1, t2);
        assert_eq!(
            ask(&[
                ("action", Value::string("matchesToken")),
                ("sent", Value::string(&t1)),
                ("expected", Value::string(&t1)),
            ])
            .unwrap(),
            "true"
        );
        assert_eq!(
            ask(&[
                ("action", Value::string("matchesToken")),
                ("sent", Value::string(&t1)),
                ("expected", Value::string(&t2)),
            ])
            .unwrap(),
            "false"
        );
        assert_eq!(
            ask(&[
                ("action", Value::string("matchesToken")),
                ("sent", Value::string("")),
                ("expected", Value::string("")),
            ])
            .unwrap(),
            "false"
        );
    }

    #[test]
    fn parse_validates_token_command_and_input_permission() {
        let ok = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string(r#"{"cmd":"ping","token":"secret","limit":7}"#)),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(false)),
        ]);
        assert_eq!(ok.field("ok"), &Value::Bool(true));
        assert_eq!(ok.string("cmd"), Some("ping"));
        assert_eq!(ok.field("args").integer("limit"), Some(7));
        assert!(!ok.field("args").contains("token"));
        assert!(!ok.field("args").contains("cmd"));

        let unauth = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string(r#"{"cmd":"ping","token":"wrong"}"#)),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(true)),
        ]);
        assert_eq!(unauth.field("ok"), &Value::Bool(false));
        assert_eq!(unauth.string("code"), Some("unauthorized"));

        let blocked = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string(r#"{"cmd":"click","token":"secret","point":[1,2]}"#)),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(false)),
        ]);
        assert_eq!(blocked.field("ok"), &Value::Bool(false));
        assert_eq!(blocked.string("code"), Some("input_disabled"));

        let allowed = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string(r#"{"cmd":"click","token":"secret","point":[1,2]}"#)),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(true)),
        ]);
        assert_eq!(allowed.field("ok"), &Value::Bool(true));
        assert_eq!(allowed.string("cmd"), Some("click"));

        let unknown = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string(r#"{"cmd":"nope","token":"secret"}"#)),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(true)),
        ]);
        assert_eq!(unknown.field("ok"), &Value::Bool(false));
        assert_eq!(unknown.string("code"), Some("unknown_command"));

        let malformed = ask_json(&[
            ("action", Value::string("parse")),
            ("data", Value::string("not-json")),
            ("token", Value::string("secret")),
            ("inputAllowed", Value::Bool(true)),
        ]);
        assert_eq!(malformed.field("ok"), &Value::Bool(false));
        assert_eq!(malformed.string("code"), Some("malformed"));
    }

    #[test]
    fn loopback_roundtrip_auth_rejection_and_large_binary_reply() {
        let dir = temp_dir("roundtrip");
        let sock = dir.join("s.sock");
        let info = dir.join("info.json");
        let opened = super::super::request(5, br#"{"action":"inspectorOpen"}"#);
        assert_eq!(opened.state, 0);
        let handle = opened.id;

        let started = ask_json(&[
            ("action", Value::string("start")),
            ("handle", Value::Int(handle as i64)),
            ("socket", Value::string(&sock.to_string_lossy())),
            ("info", Value::string(&info.to_string_lossy())),
            ("token", Value::string("tok123")),
        ]);
        assert_eq!(started.field("ok"), &Value::Bool(true));
        let address = started.string("socket").unwrap().to_string();
        assert!(info.exists());

        let addr_large = address.clone();
        let large_client = std::thread::spawn(move || {
            let mut stream = connect(&addr_large);
            stream
                .write_all(b"{\"cmd\":\"shot\",\"token\":\"tok123\",\"window\":1}\n")
                .unwrap();
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf).unwrap();
            buf
        });

        let incoming = ask_json(&[
            ("action", Value::string("next")),
            ("handle", Value::Int(handle as i64)),
        ]);
        let req_id = incoming.integer("id").unwrap() as u64;
        assert_eq!(incoming.string("cmd"), Some("shot"));
        assert_eq!(incoming.field("needsInput"), &Value::Bool(false));
        assert_eq!(incoming.field("args").integer("window"), Some(1));

        let mut big = Vec::with_capacity(2_621_440 + 32);
        big.extend_from_slice(b"{\"ok\":true,\"png\":\"");
        big.resize(big.len() + 2_621_440, b'A');
        big.extend_from_slice(b"\"}\n");
        raw_reply(handle, req_id, &big);

        let received = large_client.join().unwrap();
        assert_eq!(received.len(), big.len());
        assert_eq!(received, big);

        let mut unauth_stream = connect(&address);
        unauth_stream
            .write_all(b"{\"cmd\":\"ping\",\"token\":\"bad\"}\n")
            .unwrap();
        let rejecter = std::thread::spawn(move || {
            ask(&[
                ("action", Value::string("next")),
                ("handle", Value::Int(handle as i64)),
            ])
            .unwrap()
        });
        let mut unauth_reply = String::new();
        unauth_stream.read_to_string(&mut unauth_reply).unwrap();
        assert!(unauth_reply.contains("\"error\":\"unauthorized\""));

        assert_eq!(
            ask(&[
                ("action", Value::string("stop")),
                ("handle", Value::Int(handle as i64)),
            ])
            .unwrap(),
            "true"
        );
        let _ = rejecter.join().unwrap();
        assert!(!info.exists());
        assert!(crate::free(handle));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stop_and_drop_unblock_waiting_next_without_hang() {
        let dir = temp_dir("shutdown");
        let sock = dir.join("s.sock");
        let info = dir.join("info.json");
        let opened = super::super::request(5, br#"{"action":"inspectorOpen"}"#);
        let handle = opened.id;

        let started = ask_json(&[
            ("action", Value::string("start")),
            ("handle", Value::Int(handle as i64)),
            ("socket", Value::string(&sock.to_string_lossy())),
            ("info", Value::string(&info.to_string_lossy())),
        ]);
        assert_eq!(started.field("ok"), &Value::Bool(true));

        let waiter = std::thread::spawn(move || {
            ask(&[
                ("action", Value::string("next")),
                ("handle", Value::Int(handle as i64)),
            ])
            .unwrap()
        });
        std::thread::sleep(std::time::Duration::from_millis(20));

        assert_eq!(
            ask(&[
                ("action", Value::string("stop")),
                ("handle", Value::Int(handle as i64)),
            ])
            .unwrap(),
            "true"
        );
        let text = waiter.join().unwrap();
        let ended = json::read(text.as_bytes(), 65_536, 52, true).unwrap();
        assert!(ended.integer("id").is_none());
        assert!(!info.exists());
        assert!(crate::free(handle));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn free_drops_running_server_and_cleans_up_files() {
        let dir = temp_dir("drop");
        let sock = dir.join("s.sock");
        let info = dir.join("info.json");
        let opened = super::super::request(5, br#"{"action":"inspectorOpen"}"#);
        let handle = opened.id;

        let started = ask_json(&[
            ("action", Value::string("start")),
            ("handle", Value::Int(handle as i64)),
            ("socket", Value::string(&sock.to_string_lossy())),
            ("info", Value::string(&info.to_string_lossy())),
        ]);
        assert_eq!(started.field("ok"), &Value::Bool(true));
        assert!(info.exists());

        assert!(crate::free(handle));
        assert!(!info.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejected_socket_path_leaves_existing_files_alone() {
        let dir = temp_dir("badpath");
        let sock = dir.join("test.sock");
        let info = dir.join("info.json");
        std::fs::write(&sock, [1u8, 2, 3]).unwrap();
        std::fs::write(&info, [1u8, 2, 3]).unwrap();
        let opened = super::super::request(5, br#"{"action":"inspectorOpen"}"#);
        let handle = opened.id;

        for suffix in ["\0suffix".to_string(), "a".repeat(120)] {
            let bad = format!("{}{}", sock.to_string_lossy(), suffix);
            let started = ask_json(&[
                ("action", Value::string("start")),
                ("handle", Value::Int(handle as i64)),
                ("socket", Value::string(&bad)),
                ("info", Value::string(&info.to_string_lossy())),
            ]);
            assert_eq!(started.field("ok"), &Value::Bool(false));
            assert_eq!(started.string("code"), Some("path_too_long"));
            assert_eq!(std::fs::read(&sock).unwrap(), [1u8, 2, 3]);
            assert_eq!(std::fs::read(&info).unwrap(), [1u8, 2, 3]);
        }
        assert!(crate::free(handle));
        assert_eq!(std::fs::read(&sock).unwrap(), [1u8, 2, 3]);
        assert_eq!(std::fs::read(&info).unwrap(), [1u8, 2, 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
