#![forbid(unsafe_code)]

use loom_tools::{check::Environment, repair::Change};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

const FADE: &str = "// é 🙂 日本\nVStack {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n";
struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let path = parent.join(format!(
            "loom-fix-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    #[cfg(unix)]
    fn named(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            for alias in ["/tmp", "/var", "/etc"] {
                if let Ok(rest) = self.0.strip_prefix(format!("/private{alias}")) {
                    return PathBuf::from(alias).join(rest);
                }
            }
        }
        self.0.clone()
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&self.0)
            .env_remove("LOOM_DEVELOPER_CLI")
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
        (output.status.success(), text)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn keyframes_are_repaired_and_every_other_byte_stays() {
    let dir = Folder::new();
    let env = Environment::default();
    for source in [
        FADE.to_owned(),
        FADE.replace('\n', "\r\n"),
        format!("\u{feff}{FADE}"),
    ] {
        let file = dir.write("screen.loom", &source);
        assert!(
            env.check(&file)
                .unwrap()
                .text(false, false)
                .contains("--fix can repair 1, 0 need a person")
        );
        let dry = env.run(&file, true, true).unwrap();
        let dry_text = dry.text(true, true);
        assert!(
            dry_text.contains("--fix would repair 1 findings in 1 files")
                && dry_text.contains("+        .opacity(0).keyframes")
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
        let report = env.run(&file, true, false).unwrap();
        assert!(report.ok());
        let text = report.text(true, false);
        assert!(
            text.contains("Repaired 1 findings in 1 files")
                && text.contains("0 errors, 0 warnings")
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            source.replace(".keyframes", ".opacity(0).keyframes")
        );
        let before = fs::metadata(&file).unwrap().modified().unwrap();
        assert!(
            env.run(&file, true, false)
                .unwrap()
                .text(true, false)
                .contains("Repaired 0 findings")
        );
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    }
}
#[test]
fn errors_stop_the_repairs_of_their_file_only() {
    let dir = Folder::new();
    let env = Environment::default();
    let bad = format!("{FADE}Text(missing)\n");
    let broken = dir.write("a.loom", &bad);
    let other = dir.write("b.loom", FADE);
    let mocked = dir.write("c.loom", FADE);
    dir.write("c.mock.json", r#"{"state":{"missing":1}}"#);
    assert!(!env.run(&dir.0, true, false).unwrap().ok());
    assert_eq!(fs::read_to_string(broken).unwrap(), bad);
    assert_eq!(
        fs::read_to_string(other).unwrap(),
        FADE.replace(".keyframes", ".opacity(0).keyframes")
    );
    assert_eq!(fs::read_to_string(mocked).unwrap(), FADE);
}
#[test]
fn a_broken_sidecar_stops_only_its_own_screen_in_a_folder() {
    let env = Environment::default();
    for (name, contents) in [
        ("chat.test.loom", "bad test"),
        ("chat.mock.loom", "bad scenario"),
        ("chat.mock.json", r#"{"state":{"missing":1}}"#),
    ] {
        let dir = Folder::new();
        let chat = dir.write("chat.loom", FADE);
        let menu = dir.write("chat.menu.loom", FADE);
        dir.write(name, contents);
        let dry = env.run(&dir.0, true, true).unwrap().text(true, true);
        assert!(dry.contains("+++ b/chat.menu.loom"), "{dry}");
        assert!(!dry.contains("+++ b/chat.loom"), "{dry}");
        assert_eq!(fs::read_to_string(&menu).unwrap(), FADE);
        assert!(!env.run(&dir.0, true, false).unwrap().ok());
        assert_eq!(fs::read_to_string(chat).unwrap(), FADE);
        assert_eq!(
            fs::read_to_string(menu).unwrap(),
            FADE.replace(".keyframes", ".opacity(0).keyframes")
        );
    }
}
#[test]
fn a_sidecar_without_its_screen_does_not_block_a_neighbor() {
    let dir = Folder::new();
    let chat = dir.write("chat.loom", FADE);
    dir.write("other.test.loom", "bad test");
    let report = Environment::default().run(&dir.0, true, false).unwrap();
    assert!(!report.ok());
    assert_eq!(
        fs::read_to_string(chat).unwrap(),
        FADE.replace(".keyframes", ".opacity(0).keyframes")
    );
}
#[test]
fn certain_repairs_are_written() {
    let dir = Folder::new();
    let state = "state items = [[\"id\": 1, \"size\": 2]]\nstate open = false\n";
    for (source, expected) in [
        (
            r#"HStack { Text("a").keyframes(opacity: [1, 0], duration: 0.2); Text("b").keyframes(opacity: [1, 0], scale: [1, 0.5], duration: 0.2) }
"#,
            r#"HStack { Text("a").opacity(0).keyframes(opacity: [1, 0], duration: 0.2); Text("b").opacity(0).scale(0.5).keyframes(opacity: [1, 0], scale: [1, 0.5], duration: 0.2) }
"#,
        ),
        (
            r#"ScrollView {
    List {
        for row in items key row.id {
            Text("\(row.size / sum(items, x => x.size))")
            Text(str(sum(items, x => x.size)))
        }
    }
}
"#,
            r#"ScrollView {
    List {
        let sharedSum = sum(items, x => x.size)
        for row in items key row.id {
            Text("\(row.size / sharedSum)")
            Text(str(sharedSum))
        }
    }
}
"#,
        ),
        (
            r#"func total() = sum(items, x => x.size)
ScrollView {
    List {
        for row in items key row.id {
            let items = [row]
            Text(str(total())).id("\(count(items))")
        }
    }
}
"#,
            r#"func total() = sum(items, x => x.size)
ScrollView {
    List {
        let sharedTotal = total()
        for row in items key row.id {
            let items = [row]
            Text(str(sharedTotal)).id("\(count(items))")
        }
    }
}
"#,
        ),
        (
            r#"func own() = any(items, x => x.id == 1) ? 1 : 0
func rest() {
    let first = filter(items, x => x.id == own()) + filter(items, x => x.id != own())
    return map(first, x => x.id)
}
VStack {
    let mine = find(items, x => x.id == own())
    Text(str(count(rest())) + str(mine.id))
}
"#,
            r#"func own() = any(items, x => x.id == 1) ? 1 : 0
func rest() {
    let sharedOwn = own()
    let first = filter(items, x => x.id == sharedOwn) + filter(items, x => x.id != sharedOwn)
    return map(first, x => x.id)
}
VStack {
    let sharedOwn2 = own()
    let mine = find(items, x => x.id == sharedOwn2)
    Text(str(count(rest())) + str(mine.id))
}
"#,
        ),
        (
            r#"func shown() = filter(items, x => x.id != 0)
ScrollView { List {
    for row, i in shown() key row.id {
        Text(row.id)
        if i < count(shown()) - 1 { Divider() }
    }
} }
"#,
            r#"func shown() = filter(items, x => x.id != 0)
ScrollView { List {
    let sharedShown = shown()
    for row, i in sharedShown key row.id {
        Text(row.id)
        if i < count(sharedShown) - 1 { Divider() }
    }
} }
"#,
        ),
        (
            r#"import time
state now = 0 from time.tick(1)
Text("a")
"#,
            r#"import time
Text("a")
"#,
        ),
    ] {
        let file = dir.write("screen.loom", &format!("{state}{source}"));
        let report = Environment::default().run(&file, true, false).unwrap();
        let text = report.text(true, false);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("{state}{expected}"),
            "{text}"
        );
        assert!(text.contains("0 errors, 0 warnings"), "{text}");
    }
}

#[test]
fn findings_without_a_certain_repair_are_only_shown() {
    let dir = Folder::new();
    let state = "import time\nstate items = [[\"id\": 1, \"size\": 2]]\nstate on = false\n";
    for source in [
        r#"VStack { Text("a").opacity(0.5).keyframes(opacity: [1, 0], duration: 0.2) }"#,
        r#"VStack { Text("a").keyframes(opacity: on ? [1, 0] : [], duration: 0.2) }"#,
        r#"component Ghost(t) { Text(t).keyframes(opacity: [1, 0], duration: 0.2) }
VStack { Ghost(t: "a") }"#,
        r#"ScrollView { List { for row in items key row.id { Text(str(count(items, x => x.size == row.id))) } } }"#,
        r#"ScrollView { List { for row in items key row.id {
let all = items
Text(str(sum(all, x => x.size))) } } }"#,
        r#"func own(id) = any(items, x => x.id == id) ? id : 0
VStack {
    let rows = map([1, 2], n => count(filter(items, x => x.id == own(n))))
    Text(str(rows[0]))
}"#,
        r#"func own() = any(items, x => x.id == 1) ? 1 : 0
func rest() = filter(items, x => x.id == own())
VStack { Text(str(count(rest()))) }"#,
        r#"state now = 0 from time.tick(1)
Text("a").id("now")"#,
    ] {
        let source = format!("{state}{source}");
        let file = dir.write("screen.loom", &source);
        let report = Environment::default().run(&file, true, false).unwrap();
        let text = report.text(true, false);
        assert!(text.contains("0 errors, 1 warnings"), "{source}\n{text}");
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
    }
}
#[test]
fn json_names_what_was_repaired() {
    use loom_tools::{Value, json, protocol::Fields};
    let dir = Folder::new();
    let file = dir.write("screen.loom", FADE);
    let out = Environment::default()
        .run(&file, true, false)
        .unwrap()
        .json();
    let v = json::read(out.as_bytes(), 4096, 24, true).unwrap();
    let repaired = v.field("repaired").as_list().unwrap();
    assert_eq!(repaired.len(), 1);
    assert_eq!(repaired[0].integer("line"), Some(4));
    assert!(v.string("diff").unwrap().contains(".opacity(0)"));
    assert_eq!(v.field("ok"), &Value::Bool(true));
}
#[test]
fn stale_or_outside_changes_are_rejected() {
    let dir = Folder::new();
    let file = dir.write("outside.loom", FADE);
    let inside = Folder::new();
    let change = Change::new(&file, FADE.to_string(), "replaced".into());
    assert!(
        change
            .write(&inside.0)
            .unwrap_err()
            .contains("leads out of")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    fs::write(&file, "new text").unwrap();
    assert_eq!(
        change.write(&dir.0).unwrap_err(),
        "it changed during the check"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "new text");
}
#[test]
fn a_read_only_directory_blocks_the_repair_even_if_the_os_allows_renames() {
    let dir = Folder::new();
    let file = dir.write("outside.loom", FADE);
    let original = fs::metadata(&dir.0).unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&dir.0, permissions).unwrap();
    let report = Environment::default().run(&file, true, false);
    fs::set_permissions(&dir.0, original).unwrap();
    let report = report.unwrap();
    assert!(!report.ok());
    assert!(report.text(true, false).contains("read-only"));
    assert_eq!(fs::read_to_string(file).unwrap(), FADE);
}

#[cfg(unix)]
#[test]
fn links_out_of_the_folder_and_read_only_folders_refuse_changes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Folder::new();
    let file = dir.write("outside.loom", FADE);
    let project = dir.0.join("project");
    fs::create_dir(&project).unwrap();
    symlink(&file, project.join("link.loom")).unwrap();
    let report = Environment::default().run(&project, true, false).unwrap();
    assert!(!report.ok());
    assert!(report.text(true, false).contains("leads out of"));
    assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(dir.0.join("probe"), "").is_err() {
        assert!(!Environment::default().run(&file, true, false).unwrap().ok());
        assert_eq!(fs::read_to_string(&file).unwrap(), FADE);
    }
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn cost_json_orders_screen_paths_by_punctuation_case_and_number() {
    let dir = Folder::new();
    let names = [
        "pane_aux",
        "pane-detail",
        "pane.detail",
        "pane2",
        "pane10",
        "PaneAlpha",
        "paneBeta",
    ];
    for name in names.iter().rev() {
        dir.write(&format!("{name}.loom"), "Text(1)");
    }
    let output = Environment::default().check(&dir.0).unwrap().json();
    let positions = names.map(|name| output.find(&format!("{name}.loom\"")).unwrap());
    assert!(positions.windows(2).all(|p| p[0] < p[1]), "{output}");
}

#[test]
fn screen_cost_attributes_expanded_layers_to_the_prelude() {
    let dir = Folder::new();
    let env = Environment {
        prelude: Some(
            loom_compiler::Prelude::parse("component Card() {\n    Rect().opacity(0.5)\n}")
                .unwrap(),
        ),
        ..Environment::default()
    };
    let file = dir.write("screen.loom", "Card()");
    let report = env.check(&file).unwrap().json();
    assert!(
        report.contains(r#""column":5,"file":"prelude""#),
        "{report}"
    );
    assert!(report.contains(r#""line":2"#), "{report}");
}

#[test]
fn check_reports_missing_localized_text_inside_interpolations() {
    let dir = Folder::new();
    let mut env = Environment::default();
    env.strings.insert("known".into(), "Known".into());
    let file = dir.write(
        "screen.loom",
        r#"VStack {
    Text(l10n("known"))
    Text("Total \(l10nPlural("count", 2))")
    Text(tr("missing"))
}"#,
    );
    let report = env.check(&file).unwrap().json();
    for (line, key) in [(3, "count_other"), (4, "missing")] {
        assert!(
            report.contains(&format!(
                r#""line":{line},"message":"unknown localization key {key}""#
            )),
            "{report}"
        );
    }
    assert!(!report.contains("unknown localization key known"));
}

#[test]
fn standalone_mock_check_resolves_local_svg_asset() {
    let dir = Folder::new();
    dir.write(
        "icon.svg",
        "<svg viewBox='0 0 4 4'><path d='M0 0L4 4' stroke='currentColor'/></svg>",
    );
    dir.write("screen.loom", "VStack {\n    Svg(\"icon.svg\")\n}\n");
    let mock = dir.write("screen.mock.json", "{}");
    let report = Environment::default().check(&mock).unwrap();
    assert!(report.ok(), "{}", report.text(false, false));
}

#[test]
fn foreign_keyframes_warning_is_not_repairable_and_leaves_screen_untouched() {
    let dir = Folder::new();
    let module_source = "component Badge() {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n";
    let screen_source = "import \"./badge.loom\"\nVStack {\n    Badge()\n}\n";
    let badge = dir.write("badge.loom", module_source);
    let screen = dir.write("screen.loom", screen_source);
    let env = Environment::default();
    let checked = env.check(&screen).unwrap();
    let json = checked.json();
    assert!(checked.ok(), "{json}");
    assert!(json.contains("badge.loom"), "{json}");
    assert!(!json.contains("\"repairable\":true"), "{json}");
    let repaired = env.run(&screen, true, false).unwrap();
    assert!(repaired.ok(), "{}", repaired.text(true, false));
    assert!(repaired.text(true, false).contains("Repaired 0 findings"));
    assert_eq!(fs::read_to_string(&screen).unwrap(), screen_source);
    assert_eq!(fs::read_to_string(&badge).unwrap(), module_source);

    let prelude_source = "component FadeBadge() {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n";
    let prelude_screen_source = "VStack {\n    FadeBadge()\n}\n";
    let prelude_screen = dir.write("prelude_screen.loom", prelude_screen_source);
    let prelude_env = Environment {
        prelude: Some(loom_compiler::Prelude::parse(prelude_source).unwrap()),
        ..Environment::default()
    };
    let prelude_checked = prelude_env.check(&prelude_screen).unwrap();
    let prelude_json = prelude_checked.json();
    assert!(prelude_checked.ok(), "{prelude_json}");
    assert!(!prelude_json.contains("\"repairable\":true"), "{prelude_json}");
    let prelude_repaired = prelude_env.run(&prelude_screen, true, false).unwrap();
    assert!(prelude_repaired.ok(), "{}", prelude_repaired.text(true, false));
    assert!(prelude_repaired.text(true, false).contains("Repaired 0 findings"));
    assert_eq!(
        fs::read_to_string(&prelude_screen).unwrap(),
        prelude_screen_source
    );
}

#[cfg(unix)]
#[test]
fn check_reports_the_requested_directory_path() {
    use loom_tools::{json, protocol::Fields};
    use std::{os::unix::fs::symlink, process::Command};

    let project = Folder::new();
    project.write("status.loom", FADE);
    let workspace = Folder::new();
    let linked = workspace.0.join("project");
    symlink(&project.0, &linked).unwrap();
    let file = workspace.named().join("project/status.loom");

    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .args(["check", "--json"])
        .arg(linked.join("status.loom"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let report = json::read(&output.stdout, 4096, 24, true).unwrap();
    let issues = report.field("issues").as_list().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].string("file"), file.to_str());
}

#[test]
fn check_named_screen_reads_sidecar_files_only() {
    let dir = Folder::new();
    dir.write("page.loom", "Text(\"Page\")\n");
    let sidecars = ["page.test.loom", "page.mock.loom", "page.mock.json"];
    for name in sidecars {
        fs::create_dir(dir.0.join(name)).unwrap();
    }
    let (ok, text) = dir.run(&["check", "page.loom"]);
    assert!(ok, "{text}");
    for name in sidecars {
        fs::remove_dir(dir.0.join(name)).unwrap();
    }

    dir.write("page.test.loom", r#"test "broken" { typo() }"#);
    let (ok, text) = dir.run(&["check", "page.loom"]);
    assert!(!ok && text.contains("page.test.loom"), "{text}");
    dir.write("page.test.loom", r#"test "valid" { advance(0) }"#);
    let (ok, text) = dir.run(&["check", "page.loom"]);
    assert!(ok, "{text}");
}

#[test]
fn test_named_screen_reports_a_missing_test_when_the_sidecar_is_a_directory() {
    let dir = Folder::new();
    dir.write("page.loom", "Text(\"Page\")\n");
    let path = dir.0.join("page.test.loom");
    fs::create_dir(&path).unwrap();

    let (ok, text) = dir.run(&["test", "page.loom"]);
    assert!(
        !ok && text.contains("missing test file:") && text.contains("page.test.loom"),
        "{text}"
    );
    let (ok, text) = dir.run(&["test", "."]);
    assert!(!ok && text.contains("no .test.loom files"), "{text}");

    fs::remove_dir(&path).unwrap();
    dir.write("page.test.loom", r#"test "valid" { advance(0) }"#);
    for target in ["page.loom", "."] {
        let (ok, text) = dir.run(&["test", target]);
        assert!(
            ok && text.contains("1 passed, 0 failed"),
            "{target}: {text}"
        );
    }
}

#[cfg(unix)]
#[test]
fn directory_walks_ignore_directory_links_but_keep_file_links() {
    use std::os::unix::fs::symlink;

    let dir = Folder::new();
    let assets = Folder::new();
    dir.write("page.loom", "Text(\"Page\")\n");
    assets.write("only-in-target.loom", "Text(unknownName)\n");
    symlink(&assets.0, dir.0.join("folder.loom")).unwrap();
    symlink(&assets.0, dir.0.join("page.test.loom")).unwrap();

    let (ok, text) = dir.run(&["check", "."]);
    assert!(ok, "{text}");
    let (ok, text) = dir.run(&["check", "folder.loom"]);
    assert!(!ok && text.contains("only-in-target.loom"), "{text}");
    let (ok, text) = dir.run(&["test", "."]);
    assert!(!ok && text.contains("no .test.loom files"), "{text}");

    fs::remove_file(dir.0.join("page.test.loom")).unwrap();
    let valid_test = assets.write("valid-source", r#"test "linked" { advance(0) }"#);
    symlink(valid_test, dir.0.join("page.test.loom")).unwrap();
    for target in ["page.loom", "."] {
        let (ok, text) = dir.run(&["test", target]);
        assert!(
            ok && text.contains("1 passed, 0 failed"),
            "{target}: {text}"
        );
    }
    symlink(
        assets.0.join("only-in-target.loom"),
        dir.0.join("file-link.loom"),
    )
    .unwrap();
    symlink("absent", dir.0.join("broken-link.loom")).unwrap();
    let (ok, text) = dir.run(&["check", "."]);
    assert!(
        !ok && text.contains("file-link.loom") && text.contains("broken-link.loom"),
        "{text}"
    );
}

#[test]
fn check_and_test_use_the_mock_file_when_the_other_format_is_a_directory() {
    let formats = [
        ("page.mock.json", r#"{"state":{"title":"Mock"}}"#),
        (
            "page.mock.loom",
            r#"scenario "default" { state(title: "Mock") }"#,
        ),
    ];
    for (index, (file, mock)) in formats.iter().enumerate() {
        let dir = Folder::new();
        dir.write(
            "page.loom",
            "state title = \"Default\"\nText(title).id(\"label\")\n",
        );
        dir.write(
            "page.test.loom",
            r#"test "reads chosen mock" { expect(element("label").text == "Mock") }"#,
        );
        let (other, other_mock) = formats[1 - index];
        dir.write(file, mock);
        fs::create_dir(dir.0.join(other)).unwrap();

        for target in ["page.loom", "."] {
            let (ok, text) = dir.run(&["check", target]);
            assert!(ok, "check {file} {target}: {text}");
            let (ok, text) = dir.run(&["test", target]);
            assert!(
                ok && text.contains("1 passed, 0 failed"),
                "test {file} {target}: {text}"
            );
        }

        fs::remove_dir(dir.0.join(other)).unwrap();
        dir.write(other, other_mock);
        for command in ["check", "test"] {
            let (ok, text) = dir.run(&[command, "page.loom"]);
            assert!(
                !ok && text.contains("use one mock file for page.loom"),
                "{command}: {text}"
            );
        }
    }
}

#[test]
fn test_uses_the_default_scenario_when_mock_paths_are_directories() {
    let dir = Folder::new();
    dir.write("page.loom", "Text(\"Default\").id(\"label\")\n");
    dir.write(
        "page.test.loom",
        r#"test "default" { expect(element("label").text == "Default") }"#,
    );
    for name in ["page.mock.json", "page.mock.loom"] {
        fs::create_dir(dir.0.join(name)).unwrap();
    }
    let (ok, text) = dir.run(&["test", "page.loom"]);
    assert!(ok && text.contains("1 passed, 0 failed"), "{text}");
}

#[test]
fn a_directory_does_not_hide_the_position_of_an_invalid_mock() {
    let dir = Folder::new();
    dir.write("page.loom", "state title = \"Default\"\nText(title)\n");
    dir.write("page.test.loom", r#"test "runs" { expect(true) }"#);
    dir.write(
        "page.mock.json",
        "{\n  \"state\": {\"title\": \"Mock\"}\n  \"libraries\": {}\n}",
    );
    fs::create_dir(dir.0.join("page.mock.loom")).unwrap();

    for command in ["check", "test"] {
        let (ok, text) = dir.run(&[command, "page.loom"]);
        assert!(
            !ok && text.contains("page.mock.json:3:3") && text.contains("Invalid JSON"),
            "{command}: {text}"
        );
    }
}

#[cfg(unix)]
#[test]
fn mock_file_links_are_read_and_mock_directory_links_are_ignored() {
    use std::os::unix::fs::symlink;

    let dir = Folder::new();
    let linked = Folder::new();
    let mock = linked.write("fixture", r#"{"state":{"title":"Linked"}}"#);
    dir.write(
        "page.loom",
        "state title = \"Default\"\nText(title).id(\"label\")\n",
    );
    dir.write(
        "page.test.loom",
        r#"test "reads linked mock" { expect(element("label").text == "Linked") }"#,
    );
    symlink(mock, dir.0.join("page.mock.json")).unwrap();
    symlink(&linked.0, dir.0.join("page.mock.loom")).unwrap();

    let (ok, text) = dir.run(&["check", "page.loom"]);
    assert!(ok, "{text}");
    let (ok, text) = dir.run(&["test", "page.loom"]);
    assert!(ok && text.contains("1 passed, 0 failed"), "{text}");
}

#[cfg(target_os = "macos")]
#[test]
fn check_distinguishes_named_files_from_folder_and_repository_walks() {
    use loom_tools::{json, protocol::Fields};
    use std::process::Command;

    let root = Folder::new();
    let dir = root.0.join("packages/Café/Sources/App/Loom");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("status.loom");
    fs::write(&file, FADE).unwrap();
    fs::write(
        file.with_extension("mock.json"),
        r#"{"scenarios":{"empty":2}}"#,
    )
    .unwrap();
    let physical = file.canonicalize().unwrap();
    let named = root.named().join("packages/Cafe\u{301}/Sources/App/Loom/status.loom");
    for (args, expected) in [
        (vec![physical.to_str().unwrap()], &named),
        (vec!["packages/Café/Sources/App/Loom/status.loom"], &named),
        (vec!["packages/Café/Sources/App/Loom"], &physical),
        (
            vec!["status", "--repo", root.0.to_str().unwrap()],
            &physical,
        ),
        (vec!["--repo", root.0.to_str().unwrap()], &physical),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&root.0)
            .args(["check", "--json"])
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let report = json::read(&output.stdout, 4096, 24, true).unwrap();
        let issues = report.field("issues").as_list().unwrap();
        let mock = expected.with_extension("mock.json");
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].string("file"), expected.to_str(), "{args:?}");
        assert_eq!(issues[1].string("file"), mock.to_str(), "{args:?}");
        let message = format!("{}: scenarios must be named objects", mock.display());
        assert_eq!(
            issues[1].string("message"),
            Some(message.as_str()),
            "{args:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn checking_a_link_uses_its_own_tests_and_preserves_the_link() {
    use std::{os::unix::fs::symlink, process::ExitCode};
    let dir = Folder::new();
    let target = dir.write("status.loom", FADE);
    let link = dir.0.join("preview.loom");
    symlink("status.loom", &link).unwrap();
    let check = ["check".into(), link.display().to_string(), "--fix".into()];
    dir.write("status.test.loom", r#"test "valid" { advance(0) }"#);
    dir.write("preview.test.loom", r#"test "broken" { typo() }"#);
    assert_eq!(loom_tools::run(&check), ExitCode::FAILURE);
    assert_eq!(fs::read_to_string(&target).unwrap(), FADE);
    dir.write("preview.test.loom", r#"test "valid" { advance(0) }"#);
    assert_eq!(loom_tools::run(&check), ExitCode::SUCCESS);
    assert_eq!(fs::read_link(link).unwrap(), PathBuf::from("status.loom"));
    assert_eq!(
        fs::read_to_string(target).unwrap(),
        FADE.replace(".keyframes", ".opacity(0).keyframes")
    );
}

#[cfg(unix)]
#[test]
fn fixing_a_link_keeps_the_requested_folder_as_the_write_boundary() {
    use std::{os::unix::fs::symlink, process::ExitCode};
    let inside = Folder::new();
    let outside = Folder::new();
    let target = outside.write("status.loom", FADE);
    let link = inside.0.join("preview.loom");
    symlink(&target, &link).unwrap();
    let check = ["check".into(), link.display().to_string(), "--fix".into()];
    assert_eq!(loom_tools::run(&check), ExitCode::FAILURE);
    assert_eq!(fs::read_link(link).unwrap(), target);
    assert_eq!(fs::read_to_string(target).unwrap(), FADE);
}
