use loom_compiler::{Record, Value};
use loom_mockups::{IMAGE_PREFIX, Mockup, MockupFolder, Presentation, changed_names, image_bytes, image_handled, image_path, image_stamp, is_valid_name};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("mockups")).unwrap();
    dir
}

fn record(pairs: &[(&str, Value)]) -> Record {
    let mut meta = Record::empty();
    for (key, value) in pairs {
        meta.set(key, value.clone());
    }
    meta
}

#[test]
fn valid_names_follow_the_swift_rules() {
    assert!(is_valid_name("chat-list_2.v1"));
    assert!(is_valid_name("漢字"));
    assert!(is_valid_name("e\u{301}"));
    assert!(!is_valid_name(""));
    assert!(!is_valid_name(".hidden"));
    // A dot followed by a combining mark is one character in Swift, so the name is not hidden there.
    assert!(is_valid_name(".\u{301}a"));
    assert!(!is_valid_name("a b"));
    assert!(!is_valid_name("a/b"));
    assert!(!is_valid_name("\u{2028}"));
    assert!(is_valid_name(&"a".repeat(128)));
    assert!(!is_valid_name(&"a".repeat(129)));
}

#[test]
fn presentation_flag_wins_then_meta() {
    let modal = record(&[("presentation", Value::String("Modal".into()))]);
    let push = record(&[("presentation", Value::String("push".into()))]);
    assert_eq!(Presentation::resolve(Some("MODAL"), &push), Presentation::Modal);
    assert_eq!(Presentation::resolve(Some("push"), &modal), Presentation::Modal);
    assert_eq!(Presentation::resolve(Some("page"), &modal), Presentation::Page);
    assert_eq!(Presentation::resolve(None, &modal), Presentation::Modal);
    assert_eq!(Presentation::resolve(None, &push), Presentation::Page);
    assert_eq!(Presentation::resolve(None, &Record::empty()), Presentation::Page);
    assert_eq!(Presentation::Modal.screen_presentation(), "modal");
    assert_eq!(Presentation::Page.screen_presentation(), "push");
    assert_eq!(Presentation::Page.raw_value(), "page");
}

#[test]
fn changed_names_names_the_mockup_or_all_of_them() {
    let at = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
    let old: HashMap<String, _> = [("a.loom", at(1)), ("b.loom", at(1)), ("b.json", at(1))].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut new = old.clone();
    new.insert("b.json".into(), at(2));
    assert_eq!(changed_names(&old, &new), ["b".to_string()].into_iter().collect());
    let mut new = old.clone();
    new.insert("image.png".into(), at(2));
    assert_eq!(changed_names(&old, &new), ["a".to_string(), "b".to_string()].into_iter().collect());
    assert!(changed_names(&old, &old).is_empty());
}

#[test]
fn list_and_mockup_follow_the_folder() {
    let root = scratch("list");
    let folder = MockupFolder::checkout(&root);
    let dir = folder.directory().to_path_buf();
    fs::write(dir.join("zeta.loom"), "Text(\"z\")").unwrap();
    fs::write(dir.join("Alpha.loom"), "Text(\"a\")").unwrap();
    fs::write(dir.join("Alpha.json"), "{\"name\": \"x\"}").unwrap();
    fs::write(dir.join(".hidden.loom"), "").unwrap();
    fs::write(dir.join("bad name.loom"), "").unwrap();
    fs::write(dir.join("loose.json"), "{}").unwrap();
    let names: Vec<String> = folder.list().into_iter().map(|m| m.name).collect();
    assert_eq!(names, ["Alpha", "zeta"]);
    assert_eq!(folder.mockup("Alpha"), Some(Mockup { name: "Alpha".into(), source: dir.join("Alpha.loom"), data: Some(dir.join("Alpha.json")) }));
    assert_eq!(folder.mockup("zeta").unwrap().data, None);
    assert_eq!(folder.mockup("missing"), None);
    assert_eq!(folder.mockup(".hidden"), None);
    let state = folder.state("Alpha").unwrap();
    assert_eq!(state.get("name"), Some(&Value::String("x".into())));
    assert!(folder.state("zeta").unwrap().get("name").is_none());
    // The bridge answers the same sentence Swift used to throw before its state check; the mockup
    // path relies on it, so the exact text is part of the contract.
    assert_eq!(
        folder.state("missing").unwrap_err().to_string(),
        "No mockup named missing."
    );
    fs::write(dir.join("Broken.loom"), "").unwrap();
    fs::write(dir.join("Broken.json"), "[1]").unwrap();
    assert_eq!(folder.state("Broken").unwrap_err().to_string(), "Broken.json must be a JSON object.");
}

#[test]
fn directories_are_neither_mockup_sources_nor_data_files() {
    let root = scratch("directories");
    let folder = MockupFolder::checkout(&root);
    let dir = folder.directory();
    fs::create_dir(dir.join("Gallery.loom")).unwrap();
    fs::write(dir.join("Page.loom"), "Text(\"Page\")").unwrap();
    fs::create_dir(dir.join("Page.json")).unwrap();
    assert_eq!(folder.list(), [Mockup { name: "Page".into(), source: dir.join("Page.loom"), data: None }]);
    assert_eq!(folder.mockup("Gallery"), None);
    assert_eq!(folder.state("Page").unwrap(), Record::empty());
}

#[test]
fn a_folder_offers_the_same_names_as_swift() {
    let root = scratch("names");
    let folder = MockupFolder::checkout(&root);
    let long = "a".repeat(128);
    let too_long = "a".repeat(129);
    let offered = ["Gamma", long.as_str(), "x-1_2.v1", "e\u{301}", "漢字"];
    let refused = ["Beta.LOOM", too_long.as_str(), "👩\u{200d}👩\u{200d}👧", "bad name"];
    for name in offered.iter().chain(&refused) {
        fs::write(folder.directory().join(format!("{name}.loom")), "").unwrap();
    }
    fs::rename(folder.directory().join("Beta.LOOM.loom"), folder.directory().join("Beta.LOOM")).unwrap();
    let names: Vec<String> = folder.list().into_iter().map(|m| m.name).collect();
    assert_eq!(names, offered);
    for name in offered {
        assert_eq!(folder.mockup(name).unwrap().source, folder.directory().join(format!("{name}.loom")));
    }
    let beta = folder.directory().join("Beta.loom");
    assert_eq!(folder.mockup("Beta").map(|mockup| mockup.source), beta.exists().then_some(beta));
    for name in refused.iter().chain(&["Missing", "Beta.LOOM.loom", "Gamma.loom", ""]) {
        assert_eq!(folder.mockup(name), None, "{name}");
    }
    assert!(is_valid_name("a."));
    assert!(is_valid_name("Ⅷ"));
    assert_eq!(Presentation::resolve(Some("modal "), &Record::empty()), Presentation::Page);
    let accented = record(&[("presentation", Value::String("modal\u{301}".into()))]);
    assert_eq!(Presentation::resolve(None, &accented), Presentation::Page);
}

#[test]
fn image_names_are_owned_by_the_mockup_prefix() {
    let root = scratch("images");
    let folder = MockupFolder::checkout(&root);
    let bytes = [0x89u8, 0x50, 0x4e, 0x47, 1, 2, 3, 254, 255];
    fs::write(folder.directory().join("pic.png"), bytes).unwrap();
    assert_eq!(IMAGE_PREFIX, "mockup:");
    assert_eq!(image_path(&folder, "mockup:pic.png"), Some(folder.directory().join("pic.png")));
    assert_eq!(image_path(&folder, "mockup:missing.png"), None);
    assert_eq!(image_path(&folder, "mockup:../pic.png"), None);
    assert_eq!(image_path(&folder, "pic.png"), None);
    assert_eq!(image_bytes(&folder, "mockup:pic.png").unwrap().as_slice(), bytes);
    assert_eq!(image_bytes(&folder, "mockup:missing.png"), None);
    assert_eq!(image_bytes(&folder, "mockup:../pic.png"), None);
    assert_eq!(image_bytes(&folder, "pic.png"), None);
    assert!(image_stamp(&folder, "mockup:pic.png").unwrap().ends_with(&format!(":{}", bytes.len())));
    assert_eq!(image_stamp(&folder, "mockup:missing.png"), None);
    assert_eq!(image_stamp(&folder, "pic.png"), None);
    assert!(image_handled("mockup:anything", None));
    assert!(!image_handled("photo", None));
    let fallback: &dyn Fn(&str) -> bool = &|name: &str| name == "photo";
    assert!(image_handled("photo", Some(fallback)));
}

#[test]
fn packed_image_bytes_are_a_decodable_png_of_the_written_pixels() {
    let root = scratch("image-round-trip");
    let folder = MockupFolder::checkout(&root);
    let pixels = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, //
        100, 200, 250, 255, 5, 5, 5, 255, 250, 250, 250, 255,
    ];
    let png = loom_wire_bytes::encode_png_rows(3, 2, 0, &pixels, true).unwrap();
    fs::write(folder.directory().join("sample.png"), &png).unwrap();

    let decoded =
        loom_wire_bytes::decode_png(&image_bytes(&folder, "mockup:sample.png").unwrap()).unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 2));
    assert_eq!(decoded.pixels, pixels);
}

#[test]
fn watch_reports_a_changed_mockup_and_stops_on_drop() {
    use std::sync::mpsc::channel;
    let root = scratch("watch");
    let folder = MockupFolder::checkout(&root);
    fs::write(folder.directory().join("Alpha.loom"), "a").unwrap();
    let (sender, receiver) = channel();
    let watch = folder.watch(Duration::from_millis(20), move |names| {
        let _ = sender.send(names);
    });
    std::thread::sleep(Duration::from_millis(60));
    fs::write(folder.directory().join("Alpha.json"), "{}").unwrap();
    let names = receiver.recv_timeout(Duration::from_secs(5)).expect("a change");
    assert_eq!(names, ["Alpha".to_string()].into_iter().collect());
    drop(watch);
}

#[test]
fn source_follows_the_folder() {
    let root = scratch("source");
    let folder = MockupFolder::checkout(&root);
    let dir = folder.directory().to_path_buf();
    fs::write(dir.join("hello.loom"), "Text(\"Hello\")").unwrap();
    fs::write(dir.join("broken.loom"), "Text(\"unterminated \"").unwrap();
    assert_eq!(folder.source("hello").unwrap(), "Text(\"Hello\")");
    assert_eq!(folder.source("broken").unwrap(), "Text(\"unterminated \"");
    assert!(format!("{}", folder.source("missing").unwrap_err()).contains("No mockup named missing"));
    fs::create_dir(dir.join("Gallery.loom")).unwrap();
    assert!(format!("{}", folder.source("Gallery").unwrap_err()).contains("No mockup named Gallery"));
}

#[test]
fn folder_preserves_root_and_leading_parent_components() {
    use std::path::Path;
    for (input, expected) in [
        ("../../mockups", "../../mockups"),
        ("../../../a/b", "../../../a/b"),
        ("a/../b", "b"),
        ("a/../../b", "../b"),
        ("a/../../../b", "../../b"),
        ("/..", "/"),
        ("/../..", "/"),
        ("/a/../../mockups", "/mockups"),
        ("/a/../../../b", "/b"),
        ("/a/./b/../c", "/a/c"),
    ] {
        assert_eq!(MockupFolder::new(input).directory(), Path::new(expected), "{input}");
    }
    assert_eq!(MockupFolder::checkout("../..").directory(), Path::new("../../mockups"));
}
