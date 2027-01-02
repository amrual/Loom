use super::*;
use crate::{DONE, REFUSED, free};
use std::{fs, path::PathBuf};

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn root(name: &str) -> Root {
    let name = format!("prelude-border-{}-{name}", std::process::id());
    Root(std::env::temp_dir().join(name))
}

fn request(root: &Root, more: &str) -> String {
    let own = json::printed(&Value::string(root.0.to_str().unwrap()));
    format!(r#"{{"abi":"abi-1","v":3,"trust":2,"sensitive":false,"own":{{"path":{own},"abi":"abi-1"}}{more}}}"#)
}

fn taken(answer: LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!(answer.state, DONE);
    let bytes = with(answer.id, |bytes: &Vec<u8>| bytes.clone()).unwrap();
    assert!(free(answer.id));
    bytes
}

fn is_refused(answer: LoomBridgeAnswer) -> bool {
    (answer.id, answer.state) == (0, REFUSED)
}

#[test]
fn a_cache_opens_only_with_a_key_of_the_right_length() {
    let root = root("keys");
    let request = request(&root, "");
    for length in [0, 1, 31, 33, 64] {
        let opening = open(0, request.as_bytes(), &vec![7; length], &[]);
        assert!(
            is_refused(opening.cache) && is_refused(opening.table),
            "{length}"
        );
    }
    assert!(is_refused(
        open(0, request.as_bytes(), &[7; 32], &[0; 32]).cache
    ));
    let bundled =
        br#"{"abi":"","v":3,"trust":2,"sensitive":false,"bundled":{"path":"/pages","abi":"bundled 1"}}"#;
    assert!(is_refused(open(0, bundled, &[], &[0; 31]).cache));
    for (request, own_key, bundled_key) in [
        (request.as_bytes(), &[7; 32][..], &[][..]),
        (bundled, &[], &[0; 32]),
        (br#"{"abi":"","v":3,"trust":2,"sensitive":true}"#, &[], &[]),
    ] {
        let opening = open(0, request, own_key, bundled_key);
        assert_eq!(opening.cache.state, DONE);
        assert!(is_refused(opening.table));
        assert!(free(opening.cache.id));
    }
}

fn is_done(answer: LoomBridgeAnswer) -> bool {
    (answer.id, answer.state) == (0, DONE)
}

fn read(cache: u64, id: &str, key: &str) -> LoomBridgeAnswer {
    let request = format!(
        r#"{{"read":{},"key":{}}}"#,
        json::printed(&Value::string(id)),
        json::printed(&Value::string(key))
    );
    store(cache, request.as_bytes(), &[])
}

#[test]
fn a_question_about_a_screen_names_its_copy_or_the_key_to_compile_it_under() {
    let root = root("find");
    let cache = open(0, request(&root, "").as_bytes(), &[7; 32], &[])
        .cache
        .id;
    let ask = |more: &str, texts: &str| {
        let request = format!(
            r#"{{"find":"a","folder":"","prelude":"p","source":7,"keepsSensitive":false{more}}}"#
        );
        store(cache, request.as_bytes(), texts.as_bytes())
    };
    let told = |more: &str, texts: &str| String::from_utf8(taken(ask(more, texts))).unwrap();
    let nothing = told(r#","compares":false"#, "Text(1)");
    let key = nothing.strip_prefix(r#"["","",""#).unwrap();
    let key = key.strip_suffix(r#""]"#).unwrap();
    assert_eq!(key.len(), 64);
    assert_eq!(
        told(r#","compares":true"#, "Text(1)"),
        r#"["changes","",""]"#
    );
    let texts = "Text(1)let a = 1let a = 2";
    assert_eq!(
        told(r#","compares":true,"base":9"#, texts),
        r#"["served","",""]"#
    );
    assert_eq!(
        told(r#","compares":true"#, "Text(1)"),
        r#"["served","",""]"#
    );
    let stored = format!(r#"{{"id":"a","modules":{{}},"entry":["memory","","{key}"]}}"#);
    assert!(is_done(store(cache, stored.as_bytes(), b"compiled")));
    assert_eq!(
        told(r#","compares":false"#, "Text(1)"),
        format!(r#"["file","","{key}"]"#)
    );
    for (more, texts) in [
        ("", "Text(1)"),
        (r#","compares":false"#, "Text("),
        (r#","compares":true,"base":19"#, texts),
        (r#","compares":true,"base":-1"#, texts),
    ] {
        assert!(is_refused(ask(more, texts)), "{more}");
    }
    assert!(free(cache));
}

#[test]
fn a_copy_crosses_the_border_and_a_broken_one_is_removed() {
    let root = root("copies");
    let cache = open(0, request(&root, "").as_bytes(), &[7; 32], &[])
        .cache
        .id;
    let memory = br#"{"id":"a","modules":{"row.loom":"h"},"entry":["memory","","k"]}"#;
    let document = [0, 255, 10, 34];
    assert!(is_done(store(cache, memory, &document)));
    assert_eq!(taken(read(cache, "a", "k")), document);
    for broken in [
        "",
        "{}",
        r#"{"id":"a","entry":["memory","","k"]}"#,
        r#"{"id":"a","modules":{},"entry":[]}"#,
    ] {
        assert!(is_refused(store(cache, broken.as_bytes(), &document)));
    }
    assert!(root.0.join("k.loomc").exists());
    assert!(is_refused(store(cache, br#"{"broken":"k"}"#, &[])));
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    assert!(is_refused(read(cache, "a", "k")));
    assert!(free(cache));
    assert!(is_refused(read(cache, "a", "k")));
    assert!(is_refused(store(cache, memory, &document)));
}

#[test]
fn a_settled_table_is_restored_when_the_cache_opens_again() {
    let root = root("tables");
    let cache = open(0, request(&root, "").as_bytes(), &[7; 32], &[])
        .cache
        .id;
    for key in ["k", "stashed", "gone"] {
        let copy = format!(r#"{{"id":"a","modules":{{}},"entry":["memory","","{key}"]}}"#);
        assert!(is_done(store(cache, copy.as_bytes(), b"compiled")));
    }
    let table = |more: &str| {
        format!(
            r#"{{"prelude":"p","components":"/skins/a","entries":{{"a":["file","s","k"],"b":["memory","","stashed"]}},"ineligible":["c"],"skin":true{more}}}"#
        )
    };
    assert!(is_done(store(cache, table("").as_bytes(), &[])));
    assert!(root.0.join("gone.loomc").exists());
    assert!(is_done(store(cache, table(r#","older":[["gone"]]"#).as_bytes(), &[])));
    assert!(root.0.join("gone.loomc").exists());
    assert!(is_done(store(cache, table(r#","older":[]"#).as_bytes(), &[])));
    assert!(!root.0.join("gone.loomc").exists());
    assert!(root.0.join("k.loomc").exists() && root.0.join("stashed.loomc").exists());
    for broken in ["{}", r#"{"prelude":"p"}"#] {
        assert!(is_refused(store(cache, broken.as_bytes(), &[])));
    }

    let index = r#","index":{"prelude":"p","components":"/skins/a","stale":false}"#;
    let opening = open(cache, request(&root, index).as_bytes(), &[7; 32], &[]);
    let expected = r#"{"entries":{"a":["file","s","k"]},"ineligible":["c"]}"#;
    assert_eq!(String::from_utf8(taken(opening.table)).unwrap(), expected);
    let other = request(&root, &index.replace("\"p\"", "\"q\""));
    let missing = open(0, other.as_bytes(), &[7; 32], &[]);
    assert!(is_refused(missing.table));
    for id in [cache, opening.cache.id, missing.cache.id] {
        assert!(free(id));
    }
}

#[test]
fn a_prefix_request_reads_only_header_functions_and_reports_errors() {
    let header = [76u8, 79, 79, 77, 2, 0, 2, 1, 97, 3, 97, 46, 98, 0, 1, 0, 2, 1, 1];
    let ok = taken(store(0, br#"{"prefix":true}"#, &header));
    assert_eq!(String::from_utf8(ok).unwrap(), r#"{"functions":["a.b"]}"#);
    let bad = taken(store(0, br#"{"prefix":true}"#, &header[..12]));
    assert_eq!(String::from_utf8(bad).unwrap(), r#"{"error":"string past end","offset":10}"#);
}

#[test]
fn a_worker_uses_its_own_plan_and_rejects_an_unsolicited_copy() {
    let worker = open(0, br#"{"worker":true}"#, &[], &[]).cache;
    let other = open(0, br#"{"worker":true}"#, &[], &[]).cache;
    let setup = br#"{"abi":"test","v":3,"trust":1,"sensitive":true}"#;
    assert!(is_done(open(worker.id, setup, &[], &[]).cache));
    assert!(is_done(open(other.id, setup, &[], &[]).cache));
    let ask = |request: &str, data: &[u8]| store(worker.id, request.as_bytes(), data);
    let begin = r#"{"op":"begin","path":"/skin","key":"p"}"#;
    let list = r#"{"op":"list","pass":1,"names":["home"],"open":[],"limit":-1}"#;
    let compiled = r#"{"op":"compiled","pass":1,"item":0,"id":"home","served":"v"}"#;
    let source = r#"{"op":"find","pass":1,"item":0,"id":"home","served":"v","folder":"","prelude":"p","source":7,"compares":false,"keepsSensitive":false}"#;
    let read = |cache, key: &str| {
        let request = format!(r#"{{"op":"read","id":"home","key":"{key}"}}"#);
        store(cache, request.as_bytes(), &[])
    };
    assert!(is_refused(ask(compiled, b"outside")));
    taken(ask(begin, &[]));
    assert_eq!(taken(ask(list, &[])), br#"{"full":true,"workers":0}"#);
    assert_eq!(taken(ask(r#"{"op":"batch","pass":1,"limit":0}"#, &[])), br#"{"index":1}"#);
    assert_eq!(taken(ask(r#"{"op":"next","pass":1}"#, &[])), br#"{"index":0}"#);
    assert!(is_refused(ask(r#"{"op":"next","pass":1}"#, &[])));
    assert_eq!(taken(ask(r#"{"op":"batch","pass":1,"limit":1}"#, &[])), br#"{"index":0}"#);
    assert!(is_refused(ask(compiled, b"outside")));
    assert_eq!(taken(ask(source, b"Text(1)")), br#"{"compile":true}"#);
    taken(ask(compiled, b"local"));
    assert!(is_refused(ask(compiled, b"outside")));
    let selected = record(&taken(store(worker.id, b"\x01home", b"v"))).unwrap();
    let key = text(&selected, "key").unwrap();
    assert_eq!(taken(read(worker.id, key)), b"local");
    assert!(is_refused(read(other.id, key)));
    assert!(is_refused(read(worker.id, "different")));
    let changed = || record(&taken(store(worker.id, b"\x01home", b"v2"))).unwrap();
    assert_eq!(flag(&changed(), "refresh"), Some(true));
    assert_eq!(flag(&changed(), "refresh"), Some(false));
    assert!(free(other.id));
    assert!(free(worker.id));
}
