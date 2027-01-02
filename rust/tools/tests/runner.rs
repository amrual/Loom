#![forbid(unsafe_code)]

use loom_tools::{check::Environment, json, protocol::Fields, runner};
use std::{fs, process::Command};

mod support;

fn cli_tests(folder: &std::path::Path, args: &[&str]) -> loom_tools::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .current_dir(folder)
        .args(["test", "--json"])
        .args(args)
        .output()
        .unwrap();
    json::read(&output.stdout, 8192, 24, true).unwrap()
}

#[cfg(unix)]
#[test]
fn cli_tests_keep_the_screen_and_fixture_beside_the_supplied_name() {
    use std::os::unix::fs::symlink;

    let dir = support::Folder::new();
    let pages = dir.join("packages/App/Sources/App/Loom");
    fs::create_dir_all(&pages).unwrap();
    symlink(&pages, dir.join("link")).unwrap();
    let empty = cli_tests(&dir, &["link"]);
    let error = empty.string("error").unwrap();
    assert!(error.ends_with("/link"), "{error}");
    fs::write(pages.join("page.loom"), r#"Text("Page").id("title")"#).unwrap();
    fs::write(
        pages.join("page.test.loom"),
        r#"test "page" { expect(element("title").text == "Page") }"#,
    )
    .unwrap();
    symlink("page.loom", pages.join("preview.loom")).unwrap();
    let missing = cli_tests(&dir, &["link/preview.loom"]);
    let error = missing.string("error").unwrap();
    assert!(error.ends_with("/link/preview.test.loom"), "{error}");
    fs::write(
        pages.join("preview.test.loom"),
        r#"test "preview" { expect(true) }"#,
    )
    .unwrap();
    for args in [
        &["link/preview.loom"][..],
        &["link/missing/../preview.loom"],
        &["preview", "--repo", "."],
    ] {
        let report = cli_tests(&dir, args);
        let tests = report.field("tests").as_list().unwrap();
        assert_eq!(tests[0].string("name"), Some("preview"), "{args:?}");
        let file = std::path::Path::new(tests[0].string("file").unwrap());
        assert!(file.is_absolute(), "{args:?}: {file:?}");
        assert_eq!(
            file.canonicalize().unwrap(),
            pages.join("preview.test.loom").canonicalize().unwrap()
        );
    }
    fs::write(pages.join("other.loom"), r#"Text("Other").id("title")"#).unwrap();
    symlink("page.test.loom", pages.join("other.test.loom")).unwrap();
    let report = cli_tests(&dir, &["link/other.test.loom"]);
    let tests = report.field("tests").as_list().unwrap();
    let file = tests[0].string("file").unwrap();
    assert!(file.ends_with("/link/other.test.loom"), "{file}");
    assert!(tests[0].string("error").unwrap().contains("Other"));
}

#[test]
fn cli_tests_report_named_files_and_directory_entries_separately() {
    let dir = support::Folder::new();
    let pages = dir.join("Café");
    fs::create_dir(&pages).unwrap();
    fs::write(pages.join("page.loom"), r#"Text("Page")"#).unwrap();
    let test = pages.join("page.test.loom");
    fs::write(&test, r#"test "page" { expect(true) }"#).unwrap();
    let physical = test.canonicalize().unwrap();
    let physical = if cfg!(windows) {
        std::path::PathBuf::from(physical.to_str().unwrap().strip_prefix(r"\\?\").unwrap())
    } else {
        physical
    };
    let named = if cfg!(target_os = "macos") {
        let path = dir
            .canonicalize()
            .unwrap()
            .join("Cafe\u{301}/page.test.loom");
        let text = path.to_str().unwrap();
        std::path::PathBuf::from(text.strip_prefix("/private").unwrap_or(text))
    } else {
        test.clone()
    };
    for (input, expected) in [
        ("Café/page.loom", &named),
        ("Café/page.test.loom", &named),
        ("Café", &physical),
    ] {
        let report = cli_tests(&dir, &[input]);
        let tests = report.field("tests").as_list().unwrap();
        assert_eq!(tests[0].string("file"), expected.to_str(), "{input}");
    }
    fs::write(pages.join("page.loom"), "import \"./badge.loom\"\nBadge()").unwrap();
    fs::write(pages.join("badge.loom"), "component Badge() { Text(+) }").unwrap();
    let report = cli_tests(&dir, &["Café"]);
    let tests = report.field("tests").as_list().unwrap();
    let module = if cfg!(target_os = "macos") {
        named
    } else {
        physical
    };
    assert_eq!(
        tests[0].string("file"),
        module.with_file_name("badge.loom").to_str()
    );
}

#[test]
fn runner_isolates_cases_and_preserves_failed_command_locations() {
    let dir = std::env::temp_dir().join(format!("loom-run-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("counter.loom");
    fs::write(
        &path,
        r#"state count = 1
on add(n) { count = count + n }
Text(count).id("title").onTap { count = count + 1 }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "handler" {
    handle("add", args: [2])
    expect(count == 3)
    expect(element("title").text == "3")
}
test "tap" { tap("title") expect(count == 2) }
test "setup" { scenario("large") expect(count == 10) }
test "comparison" { expect(count == 4) }
test "query" { expect(!element("absent").exists) }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"large":{"state":{"count":10}}}}"#,
    )
    .unwrap();
    let env = Environment::default();
    let report = runner::run(&dir, &env, None, None).unwrap();
    assert_eq!(
        report.summary(),
        format!(
            "4 passed, 1 failed\n{}:8 comparison: expectation failed: count == 4: count is 1, expected 4",
            path.with_extension("test.loom").display()
        )
    );
    assert!(report.json().contains(r#""scenario":"large""#));
    assert_eq!(
        runner::run(&path, &env, Some("TAP"), None)
            .unwrap()
            .summary(),
        "1 passed, 0 failed"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn runner_reads_binary_sprite_sheets_alongside_svg_files() {
    let dir = std::env::temp_dir().join(format!("loom-run-assets-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let page = dir.join("main.loom");
    let sheet = dir.join("hero.aseprite");
    fs::write(
        &sheet,
        include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite"),
    )
    .unwrap();
    fs::write(
        dir.join("badge.svg"),
        r#"<svg viewBox="0 0 4 4"><path d="M0 0L4 4" stroke="currentColor"/></svg>"#,
    )
    .unwrap();
    fs::write(
        &page,
        r#"title "Art"
spritesheet hero(aseprite: "hero.aseprite")
VStack { Sprite("hero").id("sheet"); Svg("badge.svg").id("badge") }"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "assets" { expect(element("sheet").exists && element("badge").exists) }"#,
    )
    .unwrap();
    let run = || {
        runner::run(&page, &Environment::default(), None, None)
            .unwrap()
            .summary()
    };
    let valid = run();
    fs::remove_file(sheet).unwrap();
    let missing = run();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(valid, "1 passed, 0 failed");
    assert!(missing.contains("main.loom:2:13 "), "{missing}");
    assert!(missing.contains("spritesheet aseprite:"), "{missing}");
}

#[test]
fn cli_test_filter_matches_case_and_canonical_equivalence() {
    let dir = std::env::temp_dir().join(format!("loom-test-filter-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("receipts.loom");
    let fixture = dir.join("receipts.test.loom");
    fs::write(&page, r#"Text("Receipts")"#).unwrap();
    let names = [
        "Café receipt",
        "Straße receipt",
        "Oﬃce receipt",
        "Zu\u{308}rich receipt",
    ];
    let source: String = names
        .iter()
        .map(|name| format!("test \"{name}\" {{ expect(true) }}\n"))
        .collect();
    fs::write(&fixture, source).unwrap();

    for (filter, wanted) in [
        ("RECEIPT", &names[..]),
        ("", &names[..]),
        ("CAFÉ", &names[0..1]),
        ("CAFE\u{301}", &names[0..1]),
        ("STRASSE", &names[1..2]),
        ("OFFICE", &names[2..3]),
        ("ZÜRICH", &names[3..4]),
        ("CAFE", &names[..0]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg("test")
            .arg(&fixture)
            .args(["--filter", filter, "--json"])
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            output.status.success(),
            !wanted.is_empty(),
            "{filter:?}: {stdout}"
        );
        let report = json::parse(&stdout).unwrap();
        let selected: Vec<_> = report
            .field("tests")
            .as_list()
            .unwrap_or_default()
            .iter()
            .map(|test| test.string("name").unwrap())
            .collect();
        assert_eq!(selected, wanted, "{filter:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn actions_match_equivalent_handler_names_and_swipe_options() {
    let dir = std::env::temp_dir().join(format!("loom-action-names-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("row.loom");
    fs::write(
        &path,
        r#"state total = 1
state picked = ""
on Kick(n) { total = total - n }
HStack { Text(total).id("title") }.id("row")
    .reveal(leading: [["id": "café", "title": "Archive"]]) { picked = action }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "handler" { handle("Kick", args: [1]) expect(total == 0) }
test "option" { swipe("title", "café") expect(picked == "café") }
test "case" { handle("kick") }
test "accent" { swipe("row", "cafe") }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let summary = report.summary();
    assert!(summary.starts_with("2 passed, 2 failed\n"), "{summary}");
    assert!(summary.contains("case: unknown handler kick"), "{summary}");
    assert!(
        summary.contains(r#"accent: #row has no swipe action "cafe"; its actions: café"#),
        "{summary}"
    );
}

#[test]
fn expectations_match_equivalent_text_without_coercing_arguments() {
    let dir = std::env::temp_dir().join(format!("loom-expect-text-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("chat.loom");
    fs::write(
        &path,
        r#"import text
state rtl = false
on send(message) {
    rtl = text.rightToLeft(message)
    emit("envoyé", message, ["body": [message]], 42)
}
Text(str(rtl))
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "sent" {
    handle("send", args: ["café"])
    expectCall("text.rightToLeft", args: ["café"])
    expectCall("text.rightToLeft", args: ["cafe"], count: 0)
    expectEvent("envoyé", args: ["café", ["body": ["café"]], 42])
    expectEvent("envoyé", args: ["Café", ["body": ["café"]], 42], count: 0)
    expectEvent("envoyé", args: ["café", ["body": ["café"]], 42.0], count: 0)
    expectEvent("envoyé", args: ["café"], count: 0)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn cli_expect_call_counts_native_and_mocked_pure_functions() {
    let dir = std::env::temp_dir().join(format!("loom-expect-call-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let fixture = dir.join("receipt.test.loom");
    fs::write(
        dir.join("receipt.loom"),
        r#"import format
import text
import time
state expected = "42"
state shown = ""
state rtl = nil
state timestamp = nil
on show() {
    shown = format.number(42)
    rtl = text.rightToLeft("abc")
    timestamp = time.media()
}
Text(shown)
"#,
    )
    .unwrap();
    fs::write(
        dir.join("receipt.mock.json"),
        r#"{"scenarios":{"mocked":{"state":{"expected":"mock"},"libraries":{"format.number":"mock"}}}}"#,
    )
    .unwrap();
    fs::write(
        &fixture,
        r#"test "presence" {
    handle("show")
    expect(shown == expected && rtl == false && timestamp != nil)
    expectCall("format.number", args: [42], count: 1)
    expectCall("text.rightToLeft", args: ["abc"], count: 1)
    expectCall("time.media", args: [], count: 1)
}
test "absence" {
    handle("show")
    expectCall("format.number", args: [42], count: 0)
}
test "idle" {
    expectCall("format.number", args: [42], count: 0)
}
"#,
    )
    .unwrap();

    for scenario in ["default", "mocked"] {
        for (filter, code, error) in [
            ("presence", 0, None),
            ("absence", 1, Some("expectCall format.number: expected 0, got 1")),
            ("idle", 0, None),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
                .arg("test")
                .arg(&fixture)
                .args(["--scenario", scenario, "--filter", filter, "--json"])
                .env("LOOM_LOCALE", "en_US")
                .output()
                .unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert_eq!(
                output.status.code(),
                Some(code),
                "{scenario}/{filter}: {stdout}"
            );
            let report = json::parse(&stdout).unwrap();
            let [test] = report.field("tests").as_list().unwrap() else {
                panic!("{scenario}/{filter}: {stdout}");
            };
            assert_eq!(test.string("name"), Some(filter));
            assert_eq!(test.string("error"), error);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn set_applies_named_values_in_order() {
    let dir = std::env::temp_dir().join(format!("loom-set-order-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"import time
state first = 0
state second = 0
state current = 0 from time.now(first + second, true)
Text("\(current)")
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "set values" {
    set(second: 2, first: 1)
    expect(current == 3)
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.mock.json"),
        r#"{"libraries":{"time.now":{"sequence":[0,1,3]}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn set_defers_element_changes_until_the_last_value() {
    let dir = std::env::temp_dir().join(format!("loom-set-change-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"state first = 0
state second = 0
Text("\(first + second)").onChange(of: [first, second]) { emit("changed") }
"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "set values" {
    set(second: 2, first: 1)
    expectEvent("changed", count: 1)
    set(first: 3)
    expectEvent("changed", count: 2)
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn computed_translation_keys_use_scenario_strings_before_the_catalog() {
    let dir = std::env::temp_dir().join(format!("loom-test-strings-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("sidebar.loom");
    fs::write(
        &path,
        r#"state item = "New"
Text(l10n("Sidebar." + item)).id("title")"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"custom":{"strings":{"Sidebar.New":"Start"}}}}"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "override" {
    scenario("custom")
    expect(element("title").text == "Start")
    expect(element("title").text == l10n("Sidebar." + item))
    set(item: "More")
    expect(element("title").text == "Show more")
    expect(tr("Sidebar.More") == "Show more")
    expect(l10n("Sidebar.Missing") == "Sidebar.Missing")
    expect(l10nPlural("items", 2) == "2 items")
}
test "original" { expect(element("title").text == "New chat") }"#,
    )
    .unwrap();
    let mut env = Environment::default();
    env.strings.insert("Sidebar.New".into(), "New chat".into());
    env.strings.insert("items_other".into(), "%d items".into());
    env.strings
        .insert("Sidebar.More".into(), "Show more".into());
    let report = runner::run(&dir, &env, None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed");
}

#[test]
fn fixture_only_calls_keep_local_and_imported_functions_without_exposing_handlers() {
    let dir = std::env::temp_dir().join(format!("loom-test-functions-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("math.loom"), "func product(a,b) = a*b").unwrap();
    fs::write(
        dir.join("test.loom"),
        r#"import "./math.loom"
state amount = 2
func tally(a,b) = amount + a + b
func name() = "user"
func clear() { amount = 0 }
on changeAmount(x) { amount = x }
Text(amount)"#,
    )
    .unwrap();
    fs::write(
        dir.join("test.test.loom"),
        r#"test "document" {
        expect(tally(1,2) == 5)
        handle("changeAmount",args:[8])
        expect(call("tally",[1,2]) == 11)
        expect(product(3,4) == 12)
        expect(name() == "user")
    }
    test "action" { expect(clear() == nil) }
    test "arity" { expect(tally(1) == 3) }
    "#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("1 passed, 2 failed"), "{report}");
    assert!(report.contains("tally takes 2 arguments, the test passes 1"));
    assert!(report.contains("clear is an action function"));
}

#[test]
fn document_calls_match_equivalent_names_and_keep_the_function_kind() {
    let dir = std::env::temp_dir().join(format!("loom-function-names-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("math.loom"), "func Kilo(n) = n * 1000").unwrap();
    fs::write(
        dir.join("main.loom"),
        "import \"./math.loom\"\nstate n = 1\nfunc café(x) = x + n\nfunc ändern() { n = 2 }\nText(n)",
    )
    .unwrap();
    fs::write(
        dir.join("main.test.loom"),
        "test \"local\" { expect(cafe\u{301}(2) == 3) expect(call(\"cafe\u{301}\", [2]) == 3) }
         test \"imported\" { expect(Kilo(2) == 2000) expect(call(\"Kilo\", [2]) == 2000) }
         test \"distinct\" { expect(call(\"cafe\", [2]) == 3) }
         test \"action\" { expect(call(\"a\u{308}ndern\") == nil) }",
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("2 passed, 2 failed"), "{report}");
    assert!(
        report.contains("unknown function cafe in a test"),
        "{report}"
    );
    assert!(
        report.contains("a\u{308}ndern is an action function"),
        "{report}"
    );
}

#[test]
fn built_in_functions_of_an_expression_check_the_number_of_their_arguments() {
    let dir = std::env::temp_dir().join(format!("loom-counts-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        "func size() = imageSize(\"symbol:bolt:15\")\nText(\"page\")",
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "right" {
    expect(imageSize("symbol:bolt:15") == size())
    expect((imageSize("symbol:bolt:15") ?? [16])[0] == 16)
    expect(upper("a") == "A" && join([1, 2]) == "1, 2" && join([1, 2], "-") == "1-2")
    expect(slice([1, 2, 3], 1) == [2, 3] && clamp(5, 0, 3) == 3)
}
test "none" { expect(upper() == nil) }
test "too many" { expect(imageSize("a", "b") == nil) }
test "too few" { expect(clamp(5, 0) == nil) }
test "words" { expect(oklch(0.7, 0.1, 200) == nil) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.starts_with("1 passed, 4 failed"), "{report}");
    for message in [
        "7:22: upper takes one argument",
        "imageSize takes one image name",
        "9:25: clamp takes three arguments",
        "10:23: oklch takes an sRGB colour [r, g, b]",
    ] {
        assert!(report.contains(message), "{message}: {report}");
    }
}

#[test]
fn geometry_and_visibility_follow_the_clamped_scroll_position() {
    let dir = std::env::temp_dir().join(format!("loom-test-scroll-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("page.loom"),
        r#"meta width = 300
meta height = 200
Scroll {
    VStack(spacing: 0) {
        Rect().width(80).height(120).id("one")
        Rect().width(120).height(200).id("two")
        Rect().width(80).height(120).id("three")
    }
}.id("scroll")"#,
    )
    .unwrap();
    fs::write(
        dir.join("page.test.loom"),
        r#"test "scroll" {
    expect(element("one").frame.x == 20)
    expect(!element("three").visible)
    scroll(150)
    expect(element("three").frame.y == 170)
    expect(!element("one").visible)
    scroll(id: "scroll", to: 2000)
    expect(element("scroll").scrollOffset == 240)
    scroll(-1000)
    expect(element("scroll").scrollOffset == 0)
}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "1 passed, 0 failed");
}

#[test]
fn a_scroll_past_an_edge_does_not_shorten_the_next_one_back() {
    let dir = support::Folder::new();
    for (name, axis, size, start, end) in [
        ("rows", "", "width(80).height(1500)", 0, 1300),
        ("columns", ".horizontal", "width(1500).height(60)", 0, 1200),
        ("bottom", "anchor: .bottom", "width(80).height(1500)", 1300, 1300),
    ] {
        let path = dir.join(format!("{name}.loom"));
        fs::write(
            &path,
            format!("meta width = 300\nmeta height = 200\nScroll({axis}) {{ Rect().{size} }}.id(\"scroller\")"),
        )
        .unwrap();
        fs::write(
            path.with_extension("test.loom"),
            format!(
                r#"test "edges" {{
    expect(element("scroller").scrollOffset == {start})
    scroll(to: 0, id: "scroller")
    scroll(-60, id: "scroller")
    scroll(75, id: "scroller")
    expect(element("scroller").scrollOffset == 75)
    scroll(to: 5000, id: "scroller")
    scroll(60, id: "scroller")
    scroll(-75, id: "scroller")
    expect(element("scroller").scrollOffset == {end} - 75)
}}"#
            ),
        )
        .unwrap();
        let report = runner::run(&path, &Environment::default(), None, None)
            .unwrap()
            .summary();
        assert_eq!(report, "1 passed, 0 failed", "{name}");
    }
}

#[test]
fn a_tap_on_a_text_field_submits_the_draft_set_before_it() {
    let dir = support::Folder::new();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"state draft = ""
state sent: [string] = []
TextField("Message", text: $draft).id("composer").onTap { sent = sent + [draft]; draft = "" }"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "submit" {
    set(draft: "Hello")
    tap("composer")
    expect(sent == ["Hello"] && draft == "")
}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None)
        .unwrap()
        .summary();
    assert_eq!(report, "1 passed, 0 failed");
}

#[test]
fn manual_scroll_stops_an_animated_scroll_request() {
    let dir = std::env::temp_dir().join(format!("loom-interrupt-scroll-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import scroll
meta width = 300
meta height = 200
on fly() { scroll.toOffset("rows", 100, true) }
Scroll { Rect().width(80).height(800) }.id("rows")"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "manual scroll interrupts a moving flight" {
    handle("fly")
    advance(30)
    expect(element("rows").scrollOffset > 0)
    expect(element("rows").scrollOffset < 100)
    scroll(id: "rows", to: 40)
    advance(1000)
    expect(element("rows").scrollOffset == 40)
}
test "scrolling to the current position stops the flight" {
    handle("fly")
    expect(element("rows").scrollOffset == 0)
    scroll(id: "rows", to: 0)
    advance(1000)
    expect(element("rows").scrollOffset == 0)
}
test "an uninterrupted flight reaches its target" {
    handle("fly")
    advance(1000)
    expect(element("rows").scrollOffset == 100)
}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
}

#[test]
fn keyboard_traverses_and_activates_buttons_before_page_handlers() {
    let dir = std::env::temp_dir().join(format!("loom-controls-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("pick.loom");
    fs::write(
        &path,
        r#"state chosen = ""
state last = ""
state opacity = 1
on key(name, modifiers, repeated) { last = name }
VStack {
    Button("One") { chosen = "one" }.id("one")
    Button("Two") { chosen = "two" }.id("two")
}.opacity(opacity)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "button" { focus("one") key("space") expect(chosen == "one") }
test "next" { focus("one") key("tab") key("return") expect(chosen == "two") }
test "previous" { focus("two") key("shift+tab") key("space") expect(chosen == "one") }
test "navigation" { key("left") expect(last == "left") key("pageDown") expect(last == "pageDown") }
test "escape" { focus("one") key("escape") key("space") expect(chosen == "") }
test "a faded button gives Space back to the page" {
    key("tab")
    set(opacity: 0)
    key("space")
    expect(last == "space")
    set(opacity: 1)
    key("space")
    expect(chosen == "")
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "6 passed, 0 failed", "{}", report.json());
}

#[test]
fn focus_callbacks_are_limited_to_supported_fields() {
    let dir = std::env::temp_dir().join(format!("loom-focus-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("focus.loom");
    fs::write(
        &path,
        r#"state name = ""
state focus_events = 0
state activated = 0
VStack {
    Button("Activate") { activated = activated + 1 }.id("button").onFocus { focus_events = focus_events + 100 }
    TextField("Name", text: $name).id("field").onFocus { if focused { focus_events = focus_events + 1 } else { focus_events = focus_events + 10 } }
}

"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "direct button focus is not a field callback" { focus("button") expect(focus_events == 0) }
test "tab to a button skips the callback without losing activation" { key("tab") expect(focus_events == 0) key("return") expect(activated == 1) }
test "tab focus reaches field" { focus("button") key("tab") expect(focus_events == 1) }
test "field focus loss retains its callback payload" { focus("field") focus("button") expect(focus_events == 11) }
test "button remains activatable" { focus("button") key("space") expect(activated == 1) }
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "5 passed, 0 failed");
}

#[test]
fn theme_components_source_has_the_standard_light_colour() {
    let dir = std::env::temp_dir().join(format!("loom-theme-components-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("theme.loom");
    fs::write(
        &path,
        r#"import theme
state accent = [] from theme.components(.accent)
Text(accent.count).id("accent")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "theme source" { expect(element("accent").text == "4") }"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report, "1 passed, 0 failed");
}

#[test]
fn unmocked_media_clock_is_monotonic_and_a_scenario_can_replace_it() {
    let dir = std::env::temp_dir().join(format!("loom-media-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("clock.loom");
    fs::write(
        &path,
        r#"import time
state instant = -1.0
state prior = -1.0
on read() { prior = instant instant = time.media() }
Text(instant)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "clock" { handle("read") handle("read") expect(prior >= 0 && instant >= prior) }
test "mock" { scenario("fixed") advance(1000) handle("read") expect(instant == 7) }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"fixed":{"libraries":{"time.media":7}}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn motion_curves_have_values_and_a_scenario_can_replace_them() {
    let dir = std::env::temp_dir().join(format!("loom-motion-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let window = dir.join("window.loom");
    fs::write(
        &window,
        include_str!("../../../Tests/Fixtures/window-transition.loom"),
    )
    .unwrap();
    fs::write(
        window.with_extension("test.loom"),
        r#"test "opening" {
    expect("\(samples(source, frame).count) \(fixed(samples(source, frame).duration, 6))" == "72 0.583333")
    expect(fixed(samples(source, frame).rows[10].cx, 6) == "121.409627")
    expect(fixed(samples(source, frame).rows[10].w, 6) == "273.639149")
    expect(fixed(samples(source, frame).rows[10].h, 6) == "338.066621")
    expect(fixed(samples(source, frame).rows[10].o, 6) == "0.514587")
    expect(fixed(reveal(samples(source, frame).rows, 0.5).scale[40], 6) == "1.027242")
}
test "closing" {
    set(opening: false)
    expect("\(samples(frame, source).count) \(fixed(samples(frame, source).duration, 6))" == "55 0.441667")
    expect(fixed(samples(frame, source).rows[10].w, 6) == "191.112108")
    expect(fixed(reveal(samples(frame, source).rows, 0.5).scale[60], 6) == "1.024586")
}
"#,
    )
    .unwrap();
    let ease = dir.join("ease.loom");
    fs::write(
        &ease,
        "import motion\nText(fixed(motion.ease(0.25, \"easeInOut\"), 6)).id(\"ease\")",
    )
    .unwrap();
    fs::write(
        ease.with_extension("test.loom"),
        r#"test "own" { expect(element("ease").text == "0.129162") }
test "mock" { scenario("half") expect(element("ease").text == "0.500000") }
"#,
    )
    .unwrap();
    fs::write(
        ease.with_extension("mock.json"),
        r#"{"scenarios":{"half":{"libraries":{"motion.ease":0.5}}}}"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed", "{}", report.json());
}

#[test]
fn a_page_gets_the_colors_of_its_theme_unless_a_scenario_gives_others() {
    let dir = std::env::temp_dir().join(format!("loom-theme-colors-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("inks.loom");
    fs::write(
        &path,
        r##"import theme
state chosen = "#219949"
state one = nil from theme.components(chosen)
state many = nil from theme.components([.text, .background, "#0088ff|#30a1f5", "accent@0.5", "clear", "no such color", 5])
state none = 1 from theme.components([])
state crowd = 1 from theme.components(map(range(0, 65), i => "#000000"))
Text("page")
"##,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r##"test "light" {
    expect(state("one") == [33 / 255, 153 / 255, 73 / 255, 1.0])
    expect(state("many")[0] == [0.0, 0.0, 0.0, 1.0])
    expect(state("many")[1] == [1.0, 1.0, 1.0, 1.0])
    expect(state("many")[2] == [0.0, 136 / 255, 1.0, 1.0])
    expect(state("many")[3] == [36 / 255, 129 / 255, 204 / 255, 0.5])
    expect(state("many")[4] == [0.0, 0.0, 0.0, 0.0])
    expect(state("many")[5] == nil)
    expect(state("many")[6] == nil)
    expect(count(state("many")) == 7)
    expect(state("none") == [])
    expect(state("crowd") == nil)
    set(chosen: "#ffffff")
    expect(state("one") == [1.0, 1.0, 1.0, 1.0])
}
test "dark" {
    scenario("dark")
    expect(state("many")[0] == [1.0, 1.0, 1.0, 1.0])
    expect(state("many")[2] == [48 / 255, 161 / 255, 245 / 255, 1.0])
}
test "scripted" {
    scenario("scripted")
    expect(state("one") == [0, 1, 0, 1])
}
test "silent" {
    scenario("silent")
    expect(state("one") == nil)
}
"##,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"dark":{"theme":"dark"},"scripted":{"libraries":{"theme.components":{"value":[0,1,0,1]}}},"silent":{"libraries":{"theme.components":{"byArgument":{}}}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typing_extends_the_shown_text_and_opacity_hides_descendants() {
    let dir = std::env::temp_dir().join(format!("loom-field-opacity-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"state title = "Ada"
state alpha = 0
VStack {
    TextField("Name", text: $title).id("name")
    VStack { Text(title).id("preview") }.opacity(alpha)
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "append and reveal" {
    type("name", "Again")
    expect(title == "AdaAgain")
    expect(!element("preview").visible)
    set(alpha: 1)
    expect(element("preview").visible)
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn element_text_follows_spans_and_duplicate_ids_across_state_changes() {
    let dir = std::env::temp_dir().join(format!("loom-lookup-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("lookup.loom");
    fs::write(
        &path,
        r#"state first = true
VStack {
    Text("empty").frame(width: 0, height: 0).id("same")
    Text("numeric").id(42)
    if first { Text(spans: [["text":"First"]]).id("same") }
    HStack { Text(spans: [["text":"Sec"], ["text":"ond"]]) }.id("same")
    Text("Outside")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "lookup" {
    expect(element("").exists)
    expect(element("42").text == "numeric")
    expect(element("same").text == "First")
    set(first: false)
    expect(element("same").text == "Second")
}
"#,
    )
    .unwrap();
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn advance_delivers_timer_driven_mock_replies_before_later_timers() {
    let dir = std::env::temp_dir().join(format!("loom-timer-mock-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("timeline.loom");
    fs::write(
        &page,
        r#"import haptic
state trace = ""
state pending = nil
on start() {
    pending = after(0.03) { trace += "X" }
    after(0.01) { trace += "A"; haptic.tap("levelChange") }
}
on ack() {
    trace += "B"
    pending.cancel()
    after(0.005) { trace += "C"; haptic.tap("selection") }
}
on finish() { trace += "D" }
Text(trace)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"haptic.tap":{"byArgument":{
            "levelChange":{"reply":{"handler":"ack","delayMs":10}},
            "selection":{"reply":{"handler":"finish","delayMs":4}}
        }}}}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "one advance" {
    handle("start")
    advance(35)
    expect(trace == "ABCD")
}
test "split advances" {
    handle("start")
    advance(10)
    expect(trace == "A")
    advance(9)
    expect(trace == "A")
    advance(1)
    expect(trace == "AB")
    advance(5)
    expect(trace == "ABC")
    advance(4)
    expect(trace == "ABCD")
    advance(6)
    expect(trace == "ABCD")
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed");
}

#[test]
fn advance_delivers_tied_timers_and_mock_replies_in_scheduling_order() {
    let dir = std::env::temp_dir().join(format!("loom-clock-order-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("ordering.loom");
    fs::write(
        &page,
        r#"import haptic
import time
state trace = ""
state handle = nil
on mockFirst() {
    haptic.tap("same")
    after(0.01) { trace += "T" }
}
on timerFirst() {
    after(0.01) { trace += "T" }
    haptic.tap("pair")
}
on interleaved() {
    after(0.01) { trace += "A" }
    haptic.tap("same")
    after(0.01) { trace += "B" }
}
on repeating() {
    every(0.01) { trace += "T" }
    haptic.tap("repeat")
}
on cancel() {
    haptic.tap("cancel")
    handle = after(0.01) { trace += "T" }
}
on immediate() {
    after(0.01) { trace += "A"; haptic.tap("zero") }
    after(0.01) { trace += "B" }
}
on timerThenTimeout() {
    after(0.01) { trace += "T" }
    try {
        await(timeout: 0.01) time.sleep(50)
    } catch err {
        trace += "X"
    }
}
on waitThenTimer() {
    handle = after(0.01) { trace += "T" }
}
on waitFirst(timeout, delay) {
    try {
        await(timeout: timeout) time.sleep(delay)
        trace += "R"
    } catch err {
        trace += "X"
    }
}
on ack() { trace += "M" }
on first() { trace += "1" }
on second() { trace += "2" }
on stop() { handle.cancel(); trace += "M" }
Text(trace)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"haptic.tap":{"byArgument":{
            "same":{"reply":{"handler":"ack","delayMs":10}},
            "pair":{"replies":[{"handler":"first","delayMs":10},{"handler":"second","delayMs":10}]},
            "repeat":{"reply":{"handler":"ack","delayMs":20}},
            "cancel":{"reply":{"handler":"stop","delayMs":10}},
            "zero":{"reply":{"handler":"ack","delayMs":0}}
        }}}}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "mock registered first" { handle("mockFirst") advance(10) expect(trace == "MT") }
test "timer before two mock replies" { handle("timerFirst") advance(10) expect(trace == "T12") }
test "mock between timers" { handle("interleaved") advance(10) expect(trace == "AMB") }
test "repeat requeues after mock" { handle("repeating") advance(20) expect(trace == "TMT") }
test "mock cancels same-deadline timer" { handle("cancel") advance(10) expect(trace == "M") }
test "zero delay follows already queued timer" { handle("immediate") advance(10) expect(trace == "ABM") }
test "timer before await timeout" {
    handle("timerThenTimeout")
    advance(10)
    expect(trace == "TX")
}
test "timeout before equal timer and reply" {
    handle("waitFirst", args: [0.01, 10])
    handle("waitThenTimer")
    advance(10)
    expect(trace == "XT")
}
test "sleep reply before equal timer" {
    handle("waitFirst", args: [0.05, 10])
    handle("waitThenTimer")
    advance(10)
    expect(trace == "RT")
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "9 passed, 0 failed", "{}", report.json());
}

#[test]
fn advance_counts_all_timer_firings_at_a_shared_deadline() {
    let dir = std::env::temp_dir().join(format!("loom-timer-budget-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("paired.loom");
    fs::write(
        &path,
        r#"state ticks = 0
on start() {
    every(0.125) { ticks += 1 }
    every(0.125) { ticks += 1 }
}
Text(ticks)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "exact" { handle("start") advance(625000) expect(ticks == 10000) }
test "over" { handle("start") advance(625125) expect(ticks == 10002) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(report.summary().starts_with("1 passed, 1 failed\n"), "{}", report.summary());
    assert!(
        report.summary().contains("over: mock delivery limit exceeded: more than 10000 replies and timer firings in one advance"),
        "{}",
        report.summary()
    );
}

#[test]
fn a_repeated_timer_fires_on_the_millisecond_it_is_due() {
    let dir = std::env::temp_dir().join(format!("loom-repeated-timer-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ticks.loom");
    let page = "state ticks = 0\non start() { every(0.01) { ticks += 1 } }\nText(ticks)\n";
    fs::write(&path, page).unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "at once" { handle("start") advance(60) expect(ticks == 6) }
test "in steps" { handle("start") advance(50) expect(ticks == 5) advance(9.5) expect(ticks == 5) advance(0.5) expect(ticks == 6) }
test "long" { handle("start") advance(40000) expect(ticks == 4000) }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_exact_millisecond_timer_reaches_the_delivery_limit_on_time() {
    let dir = std::env::temp_dir().join(format!("loom-timer-millisecond-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("ticks.loom");
    fs::write(
        &page,
        r#"state ticks = 0
on start() { every(0.01) { ticks += 1 } }
on fractional() { after(0.0105) { ticks += 1 } }
Text(ticks)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "at the limit" { handle("start") advance(100000) expect(ticks == 10000) }
test "beyond the limit" { handle("start") advance(100010) expect(ticks == 10001) }
test "fractional delay" {
    handle("fractional")
    advance(10.49)
    expect(ticks == 0)
    advance(0.01)
    expect(ticks == 1)
}
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let summary = report.summary();
    assert!(summary.starts_with("2 passed, 1 failed\n"), "{summary}");
    assert!(
        summary.contains("beyond the limit: mock delivery limit exceeded"),
        "{summary}"
    );
}

#[test]
fn a_local_inside_a_throttle_does_not_replace_a_later_local() {
    let dir = support::Folder::new();
    let page = dir.join("save.loom");
    fs::write(
        &page,
        r#"state saved = 0
state shown = ""
on save(id) {
    throttle("save", 1) {
        let copy = id * 10
        saved = copy
    }
    let label = "Item \(id)"
    shown = label
}
on handle(id) {
    let timer = throttle("save", 1) {
        let copy = id * 10
        saved = copy
    }
    let label = "Item \(id)"
    shown = timer == nil ? "nil" : label
}
Text(shown)
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "discarded" { handle("save", args: [3]) expect(saved == 30) expect(shown == "Item 3") }
test "kept" { handle("handle", args: [4]) expect(saved == 40) expect(shown == "Item 4") }
test "throttled" { handle("save", args: [3]) handle("save", args: [5]) expect(saved == 30) expect(shown == "Item 5") }
"#,
    )
    .unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed");
}

#[test]
fn a_function_that_cannot_run_in_an_expression_says_why() {
    let dir = std::env::temp_dir().join(format!("loom-function-error-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cells.loom");
    fs::write(
        &path,
        "func cells(n) = map(range(0, n), y => map(range(0, n), x => x * y))\nText(\"page\")\n",
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"cells\" { expect(cells(3000) == nil) }\n",
    )
    .unwrap();
    let summary = runner::run(&path, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(summary.starts_with("0 passed, 1 failed"), "{summary}");
    assert!(
        summary.ends_with("cells could not run in this test: Limit(\"instruction limit\")"),
        "{summary}"
    );
}

#[test]
fn unicode_text_digits_and_number_run_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-unicode-digits-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("digits.loom");
    fs::write(
        &path,
        r#"import text
state a = ""
state b = ""
state c = 0
on compute(x, y) {
    a = text.digits(x)
    b = text.digits(y)
    c = text.number(x)
}
Text(a)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "unicode digits" {
    handle("compute", args: ["۵۰", "Цена: 1,234 ₽"])
    expect(a == "50")
    expect(b == "1234")
    expect(c == 50)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn text_right_to_left_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-rtl-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rtl.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(label).id("label").disabled(text.rightToLeft(label))
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"direction\" {\n\
            set(label: \"שלום עולם\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"12 עוד\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"Show more\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{200F}more\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{200E}\u{05D0}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{2067}\u{05D0}\u{2069} more\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{10D00}\u{10D01}\")\n\
            expect(element(\"label\").disabled)\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_glyph_count_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-glyph-count-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("glyph.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(label).id("label").disabled(text.glyphCount(label) == 1)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"skin tones\" {\n\
            set(label: \"\u{1F44D}\u{1F3FB}\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{270C}\u{1F3FB}\")\n\
            expect(element(\"label\").disabled)\n\
            set(label: \"\u{2764}\u{1F3FB}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"\u{1F9D1}\u{1F3FB}\u{200D}\u{1F91D}\u{1F3FB}\u{200D}\u{1F9D1}\")\n\
            expect(!element(\"label\").disabled)\n\
            set(label: \"a\u{1F3FB}\")\n\
            expect(!element(\"label\").disabled)\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_without_emoji_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-without-emoji-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("emoji.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(text.withoutEmoji(label)).id("label")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"without emoji\" {\n\
            set(label: \"Hello 123 #tag *star*\")\n\
            expect(element(\"label\").text == \"Hello 123 #tag *star*\")\n\
            set(label: \"Hi 😀🚀 world\")\n\
            expect(element(\"label\").text == \"Hi  world\")\n\
            set(label: \"A❤️B👨‍👩‍👧‍👦C🇺🇸D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"1️⃣2#️⃣3©️4©5\")\n\
            expect(element(\"label\").text == \"234©5\")\n\
            set(label: \"Привет 🌍\")\n\
            expect(element(\"label\").text == \"Привет \")\n\
            set(label: \"A\u{261D}\u{1F3FD}B\u{270C}\u{1F3FB}C\u{270D}\u{1F3FF}D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"1\u{1F3FD}\")\n\
            expect(element(\"label\").text == \"1\u{1F3FD}\")\n\
            set(label: \"A\u{303D}\u{FE0F}B\u{1FAEB}C\u{1FAF9}\u{1F3FD}D\")\n\
            expect(element(\"label\").text == \"ABCD\")\n\
            set(label: \"A\u{303D}B\")\n\
            expect(element(\"label\").text == \"A\u{303D}B\")\n\
            set(label: \"A\u{1F9D4}\u{200D}\u{2642}B\u{1F469}\u{1F3FD}\u{200D}\u{2695}C\")\n\
            expect(element(\"label\").text == \"ABC\")\n\
            set(label: \"A\u{2642}B\u{2764}C\")\n\
            expect(element(\"label\").text == \"A\u{2642}B\u{2764}C\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_find_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-find-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("find.loom");
    fs::write(
        &path,
        r#"import text
state source = ""
state needle = ""
Text(text.find(source, needle) ?? -1).id("offset")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"find\" {\n\
            set(source: \"a\\n\\n\\nb\", needle: \"\\n\\n\\n\")\n\
            expect(element(\"offset\").text == \"1\")\n\
            set(source: \"Привет мир\", needle: \"мир\")\n\
            expect(element(\"offset\").text == \"7\")\n\
            set(source: \"😀x\", needle: \"x\")\n\
            expect(element(\"offset\").text == \"2\")\n\
            set(source: \"a\r\nb\", needle: \"\\n\")\n\
            expect(element(\"offset\").text == \"-1\")\n\
            set(source: \"a\r\nb\", needle: \"\r\n\")\n\
            expect(element(\"offset\").text == \"1\")\n\
            set(source: \"caf\u{00E9}\", needle: \"e\u{0301}\")\n\
            expect(element(\"offset\").text == \"3\")\n\
            set(source: \"abc\", needle: \"\")\n\
            expect(element(\"offset\").text == \"-1\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_trim_characters_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-trim-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trim.loom");
    fs::write(
        &path,
        r#"import text
state label = ""
Text(text.trimCharacters(label) ?? "").id("label")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"trim\" {\n\
            set(label: \"x \u{301}\")\n\
            expect(element(\"label\").text == \"x\")\n\
            set(label: \"\u{2028}a\u{2028}\")\n\
            expect(element(\"label\").text == \"a\")\n\
            set(label: \"a\u{2028}b\")\n\
            expect(element(\"label\").text == \"a\\nb\")\n\
            set(label: \"x \u{301}\u{302}\")\n\
            expect(element(\"label\").text == \"x\")\n\
            set(label: \"  \u{301}  \")\n\
            expect(element(\"label\").text == \"\u{301}\")\n\
            set(label: \"\u{3000}日本\u{3000}\")\n\
            expect(element(\"label\").text == \"日本\")\n\
            set(label: \"a\u{200B}\")\n\
            expect(element(\"label\").text == \"a\")\n\
            set(label: \"\u{FEFF}a\")\n\
            expect(element(\"label\").text == \"\u{FEFF}a\")\n\
            set(label: \"🇺🇸 \u{301}\")\n\
            expect(element(\"label\").text == \"🇺🇸\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn text_replacing_runs_natively_without_mocks() {
    let dir = std::env::temp_dir().join(format!("loom-replacing-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("replacing.loom");
    fs::write(
        &path,
        r#"import text
state source = ""
state needle = ""
state replacement = ""
Text(text.replacing(source, needle, replacement) ?? "").id("result")
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        "test \"replacing\" {\n\
            set(source: \"caf\u{00E9}\", needle: \"e\u{0301}\", replacement: \"e\")\n\
            expect(element(\"result\").text == \"cafe\")\n\
            set(source: \"Привет мир\", needle: \"мир\", replacement: \"всем\")\n\
            expect(element(\"result\").text == \"Привет всем\")\n\
            set(source: \"a\r\nb\", needle: \"\\n\", replacement: \" \")\n\
            expect(element(\"result\").text == \"a\r\nb\")\n\
            set(source: \"a\r\nb\", needle: \"\r\n\", replacement: \" \")\n\
            expect(element(\"result\").text == \"a b\")\n\
            set(source: \"👨‍👩‍👧 👨\", needle: \"👨\", replacement: \"M\")\n\
            expect(element(\"result\").text == \"👨‍👩‍👧 M\")\n\
            set(source: \"🇺🇸🇺🇸\", needle: \"🇸🇺\", replacement: \"X\")\n\
            expect(element(\"result\").text == \"🇺🇸🇺🇸\")\n\
            set(source: \"ééé\", needle: \"e\u{0301}e\u{0301}\", replacement: \"x\")\n\
            expect(element(\"result\").text == \"xé\")\n\
            set(source: \"aaa\", needle: \"aa\", replacement: \"ba\")\n\
            expect(element(\"result\").text == \"baa\")\n\
            set(source: \"abc\", needle: \"\", replacement: \"x\")\n\
            expect(element(\"result\").text == \"abc\")\n\
        }\n",
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    let json = report.json();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(summary, "1 passed, 0 failed", "{json}");
}

#[test]
fn lines_and_clusters_of_a_text_agree_with_its_size() {
    let dir = std::env::temp_dir().join(format!("loom-rows-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
state words = "one two three four"
func lines(source, width) = text.lines(source, 13, width)
func agrees(source, width) {
    let size = text.measure(source, 13, width)
    let rows = lines(source, width)
    let parts = text.clusters(source, 13, width)
    let joined = map(range(count(rows)), i => sum(map(filter(parts, c => c.line == i), c => c.width)))
    return count(rows) == size[2] && max(map(rows, l => l.width)) == size[0] && str(joined) == str(map(rows, l => l.width))
}
func row(source, width, i) {
    let l = lines(source, width)[i]
    return "\(l.index) \(l.length) \(l.width) \(l.baseline) \(str(l.ink)) [\(l.text)]"
}
func cluster(source, font, width, limit, i) {
    let c = text.clusters(source, font, width, limit)[i]
    return "\(c.index) \(c.length) \(c.line) \(c.x) \(c.width) \(c.top) \(c.baseline) \(c.size) \(c.glyphIndex) \(c.truncation) [\(c.text)]"
}
func written(source, width, limit) = join(map(text.clusters(source, 13, width, limit), c => c.text), "|")
func emoji(source) = map(text.clusters(source), c => c.font == "ColorEmoji")
Text(words)
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "agree" {
    expect(agrees(words, nil) && agrees(words, 60) && agrees(words, 7))
    expect(agrees("a\n\nb  \n", 14) && agrees("é👩‍👧 мир", 21))
    expect(agrees([["text": "one "], ["text": "two", "size": 20]], 30))
}
test "lines" {
    expect(count(lines(words, 60)) == 3)
    expect(row(words, 60, 0) == "0 8 56 16 [0, -16, 49, 16] [one two ]")
    expect(row(words, 60, 2) == "16 2 14 16 [0, -16, 14, 16] [ur]")
    expect(row(" 👍a\nb", nil, 0) == "0 5 21 16 [7, -16, 14, 16] [ 👍a\n]")
    expect(row(" 👍a\nb", nil, 1) == "5 1 7 16 [0, -16, 7, 16] [b]")
    expect(lines(" \n", nil)[0].ink == nil)
    expect(str(lines("", nil)) == "[]" && str(lines(nil, nil)) == "[]" && str(lines([], nil)) == "[]")
    expect(count(lines(padStart("", 16384, "a"), nil)) == 1)
    expect(lines(padStart("", 16385, "a"), nil) == nil)
}
test "clusters" {
    expect(written("a👩‍👧 b\nc", nil, nil) == "a|👩‍👧| |b|\n|c")
    expect(cluster("a👍b\nc", 15, nil, nil, 2) == "3 1 0 14 7 0 16 15 2 false [b]")
    expect(cluster("a👍b\nc", 15, nil, nil, 4) == "5 1 1 0 7 16 32 15 0 false [c]")
    expect(cluster([["text": "ab"], ["text": "c", "size": 20]], ["size": 11], nil, nil, 1) == "1 1 0 7 7 0 16 11 1 false [b]")
    expect(cluster([["text": "ab"], ["text": "c", "size": 20]], ["size": 11], nil, nil, 2) == "2 1 0 14 7 0 16 20 2 false [c]")
    expect(written(words, 60, 2) == "o|n|e| |t|w|o| |t|h|r|e|e| |f|…")
    expect(cluster(words, 13, 60, 2, 15) == "-1 0 1 49 7 16 32 13 7 true […]")
    expect(written(words, 60, 3) == written(words, 60, nil))
    expect(written("ab\ncd", nil, 1) == "a|b|…")
    expect(str(emoji("a👍")) == "[false, true]")
    expect(written("", nil, nil) == "")
}
test "script" { scenario("own") expect(str(lines("a", nil)) == "[7]") }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"own":{"libraries":{"text.lines":[7]}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "4 passed, 0 failed", "{}", report.json());
}

#[test]
fn a_text_is_measured_with_the_letters_it_is_laid_out_with() {
    let dir = std::env::temp_dir().join(format!("loom-measured-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
meta width = 400
state words = "one two three four"
func full(source, font) = text.measure(source, font)
func measured(source, width, limit) = text.measure(source, 13, width, limit)
func shown(source, width, limit) = str(measured(source, width, limit))
func sized(source, width, limit) = str(text.size(source, 13, width, limit))
func drawn(source) = str(text.drawingSize(source, 13))
VStack(alignment: .leading) {
    Text(words).id("free")
    Text(words).frame(width: 60).id("narrow")
    Text(words).lineLimit(2).frame(width: 60).id("cut")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "laid out" {
    expect(shown(words, nil, nil) == "[126, 16, 1]")
    expect(element("free").frame.width == measured(words, nil, nil)[0])
    expect(element("free").frame.height == measured(words, nil, nil)[1])
    expect(shown(words, 60, nil) == "[56, 48, 3]")
    expect(element("narrow").frame.height == measured(words, 60, nil)[1])
    expect(shown(words, 60, 2) == "[56, 32, 2]")
    expect(element("cut").frame.height == measured(words, 60, 2)[1])
}
test "edges" {
    expect(shown("abcd", 0, 0) == "[28, 16, 1]")
    expect(shown("abcd", -5, -1) == "[28, 16, 1]")
    expect(shown("abcd", "wide", "all") == "[28, 16, 1]")
    expect(shown("a\nb", nil, 0) == "[7, 32, 2]")
    expect(shown("", 60, 1) == "[0, 0, 0]")
    expect(shown(nil, 60, 1) == "[0, 0, 0]")
    expect(shown([], 60, 1) == "[0, 0, 0]")
    expect(shown([["text": ""]], 60, 1) == "[0, 0, 0]")
    expect(shown([["text": "ab"], ["text": "cd", "size": 20]], nil, nil) == "[28, 16, 1]")
    expect(shown(12, nil, nil) == "[14, 16, 1]")
    expect(shown("abcd", 4.5, nil) == "[5, 64, 4]")
    expect(sized("abcd", 4.5, nil) == "[4.5, 64, 4]")
    expect(drawn("ab ") == "[21, 16]")
    expect(drawn("") == "[0, 0]")
    expect(full("a **bold** b", ["size": 13, "markdown": "bold"])[0] == 56)
}
test "script" { scenario("wide") expect(shown("a", nil, nil) == "[90, 20, 1]") }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"wide":{"libraries":{"text.measure":[90,20,1]}}}}"#,
    )
    .unwrap();
    let missing = dir.join("missing.loom");
    fs::write(
        &missing,
        r#"import format
import text
Text(str(text.measure("a")[0]))
Text(format.languageName("de", "fr") ?? "")
"#,
    )
    .unwrap();
    fs::write(
        missing.with_extension("test.loom"),
        r#"test "stops" { expect(true) }"#,
    )
    .unwrap();
    let env = Environment::default();
    let report = runner::run(&path, &env, None, None).unwrap();
    let stopped = runner::run(&missing, &env, None, None).unwrap().summary();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
    assert!(stopped.starts_with("0 passed, 1 failed"), "{stopped}");
    assert!(
        stopped.contains(r#"Unsupported("Foundation formatter")"#),
        "{stopped}"
    );
}

#[test]
fn an_action_runs_once_when_its_list_exchanges_rows() {
    let dir = std::env::temp_dir().join(format!("loom-once-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("list.loom");
    fs::write(
        &path,
        r#"import scroll
meta width = 200
meta height = 200
state answers = 0
state moves = 0
state at = 0
state tall = 20
state box = nil
on go(y) {
    emit("went", y)
    scroll.reveal("rows")
    scroll.toOffset("rows", y, false)
}
on answered() { answers += 1 }
on grow() {
    tall = 40
    emit("grew")
    scroll.reveal("rows")
}
ScrollView(offset: $at) {
    List(spacing: 0) {
        for i in range(200) key i { Rect().width(80).height(20).id("row-" + i) }
    }
}.frame(width: 200, height: 200).id("rows").onChange { moves += 1; emit("moved", str(newValue)) }
Rect().width(80).height(tall).geometry($box).onChange { if box.height == 40 { emit("resized") } }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "once" {
    handle("go", args: [1000])
    expect(element("row-50").visible)
    expect(!element("row-0").exists)
    expectEvent("went", count: 1)
    expectCall("scroll.toOffset", count: 1)
    expectCall("scroll.reveal", count: 1)
    expect(answers == 1)
    expectEvent("moved", args: ["1000"], count: 1)
    expect(moves == 1)
}
test "during layout" {
    handle("grow")
    expectEvent("grew", count: 1)
    expectCall("scroll.reveal", count: 1)
    expect(answers == 1)
    expectEvent("resized", count: 1)
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"libraries":{"scroll.reveal":{"sequence":[{"reply":{"handler":"answered"}}]}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "2 passed, 0 failed", "{}", report.json());
}

#[test]
fn the_handler_after_a_flight_or_an_effect_runs_after_the_one_that_started_it() {
    let dir = std::env::temp_dir().join(format!("loom-landed-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("flight.loom");
    fs::write(
        &path,
        r#"import effects
state n = 0
state log = []
func say(what) { log = log + [what] }
on fly() { effects.fly("x", [0, 0, 9, 9], "target", ["then": "landed"]) n += 1 say("fly") }
on far() { effects.fly(7, nil, "nowhere", ["then": "landed"]) say("far") }
on both() {
    effects.play("x", "target", ["then": "landed"])
    effects.play("y", "target", ["then": "waits"])
    say("both")
}
on silent() {
    effects.fly("x", nil, "target")
    effects.fly("x", nil, "target", ["then": ""])
    effects.fly("x", nil, "target", ["then": "missing"])
    effects.fly("x", nil, 5, ["then": "landed"])
    effects.play(7, "target", ["then": "landed"])
    effects.play("x", 5, ["then": "landed"])
    say("silent")
}
on chain() { effects.play("x", "target", ["then": "fly"]) say("chain") }
on late() { after(1) { effects.play("x", "target", ["then": "landed"]) say("late") } }
on mixed() {
    effects.fly("x", nil, "target", ["then": "landed"])
    effects.play("x", "target", ["then": "fly"])
    say("mixed")
}
on landed(value) { say("landed " + n + (value == nil ? "" : "!")) }
on waits() { say("waits") }
Text("page").id("target").onTap { effects.fly("x", nil, "target", ["then": "landed"]) n = 5 }
    .onAppear { effects.play("x", "target", ["then": "waits"]) }
    .onChange(of: n) { if n == 50 { effects.play("x", "target", ["then": "fly"]) } }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "opening" {
    expect(log == [])
    expect(log == ["waits"])
}
test "after the handler" {
    handle("fly")
    expect(log == ["fly", "waits", "landed 1"])
    expectCall("effects.fly", count: 1)
    advance(5000)
    expect(count(log) == 3)
}
test "a place that is not there" { handle("far") expect(log == ["far", "waits", "landed 0"]) }
test "in order" { handle("both") expect(log == ["both", "waits", "landed 0", "waits"]) }
test "no handler" { handle("silent") expect(log == ["silent", "waits"]) }
test "one step for each command" {
    handle("chain")
    expect(log == ["chain", "waits", "fly"])
    expect(log == ["chain", "waits", "fly", "landed 1"])
}
test "after a timer" {
    handle("late")
    advance(1000)
    expect(log == ["waits", "late", "landed 0"])
}
test "a tap" { tap("target") expect(log == ["waits", "landed 5"]) }
test "a new state" {
    set(n: 50)
    expect(log == ["waits", "fly"])
    expect(log == ["waits", "fly", "landed 51"])
}
test "an answer of the scenario" {
    scenario("scripted")
    handle("mixed")
    expect(log == ["mixed", "waits", "fly", "waits"])
}
test "a table without this name" {
    scenario("table")
    handle("both")
    expect(log == ["both"])
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"scripted":{"libraries":{"effects.fly":{"sequence":[{"reply":{"handler":"waits"}},{"value":null}]}}},"table":{"libraries":{"effects.play":{"byArgument":{"z":{"value":null}}}}}}}"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "11 passed, 0 failed", "{}", report.json());
}

#[test]
fn load_more_fires_during_layout_and_scroll_respecting_guards() {
    let dir = std::env::temp_dir().join(format!("loom-load-more-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let short = dir.join("short.loom");
    fs::write(
        &short,
        r#"import scroll
meta width = 300
meta height = 200
state items = [1, 2]
state more = true
state loading = false
state note = ""
state loads = 0
state lastId = ""
on loadMore(id) {
    loads += 1
    lastId = id
    emit("asked", id)
    scroll.reveal(id)
}
ScrollView {
    List(spacing: 0) {
        for i in items key i { Rect().width(80).height(40).id("row-" + i) }
    }
}.frame(width: 300, height: 200).loadMore(hasMore: more, loading: loading, token: count(items))
"#,
    )
    .unwrap();
    fs::write(
        short.with_extension("mock.json"),
        r#"{
            "libraries": {
                "scroll.reveal": {"value": null}
            },
            "scenarios": {
                "loading": {"state": {"loading": true}},
                "done": {"state": {"more": false}}
            }
        }"#,
    )
    .unwrap();
    fs::write(
        short.with_extension("test.loom"),
        r#"test "short list fires on open, skips unchanged token or loading, and re-arms on new token" {
    expect(loads == 1)
    expect(lastId == "list")
    expectEvent("asked", args: ["list"], count: 1)
    expectCall("scroll.reveal", args: ["list"], count: 1)
    set(note: "unrelated")
    expect(loads == 1)
    expectCall("scroll.reveal", count: 1)
    set(loading: true, items: [1, 2, 3])
    expect(loads == 1)
    expectCall("scroll.reveal", count: 1)
    set(loading: false)
    expect(loads == 2)
    expectCall("scroll.reveal", count: 2)
    set(items: [1, 2, 3, 4])
    expect(loads == 3)
    expectCall("scroll.reveal", count: 3)
    set(more: false, items: [1, 2, 3, 4, 5])
    expect(loads == 3)
    expectCall("scroll.reveal", count: 3)
}
test "does not fire when loading is true on open" {
    scenario("loading")
    expect(loads == 0)
    expectEvent("asked", count: 0)
    expectCall("scroll.reveal", count: 0)
    set(note: "still loading")
    expect(loads == 0)
}
test "does not fire when hasMore is false on open" {
    scenario("done")
    expect(loads == 0)
    expectEvent("asked", count: 0)
    expectCall("scroll.reveal", count: 0)
    set(items: [1, 2, 3])
    expect(loads == 0)
}
"#,
    )
    .unwrap();

    let long = dir.join("long.loom");
    fs::write(
        &long,
        r#"meta width = 300
meta height = 200
state items = range(10)
state loads = 0
state lastId = ""
on loadMore(id) {
    loads += 1
    lastId = id
    emit("asked", id)
}
ScrollView {
    VStack(spacing: 0) {
        for i in items key i { Rect().width(80).height(100).id("row-" + i) }
    }
}.frame(width: 300, height: 200).id("scroller").loadMore(id: "feed", threshold: 100, hasMore: true, loading: false, token: count(items))
"#,
    )
    .unwrap();
    fs::write(
        long.with_extension("test.loom"),
        r#"test "long list waits until scroll enters threshold and emits custom id" {
    expect(loads == 0)
    expectEvent("asked", count: 0)
    scroll(id: "scroller", to: 650)
    expect(loads == 0)
    expectEvent("asked", count: 0)
    scroll(id: "scroller", to: 710)
    expect(loads == 1)
    expect(lastId == "feed")
    expectEvent("asked", args: ["feed"], count: 1)
    scroll(id: "scroller", to: 750)
    expect(loads == 1)
}
"#,
    )
    .unwrap();

    let env = Environment::default();
    let short_report = runner::run(&short, &env, None, None).unwrap();
    let long_report = runner::run(&long, &env, None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(
        short_report.summary(),
        "3 passed, 0 failed",
        "{}",
        short_report.json()
    );
    assert_eq!(
        long_report.summary(),
        "1 passed, 0 failed",
        "{}",
        long_report.json()
    );
}

#[test]
fn fields_of_several_lines_grow_with_their_text() {
    let dir = std::env::temp_dir().join(format!("loom-field-lines-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.loom");
    fs::write(
        &path,
        r#"import text
meta width = 400
state words = ""
state none = ""
func inner(id) = id == "padded" ? 84 : 80
func high(source, width, limit) = max(28, text.measure(source, 13, width, limit)[1] + 12)
VStack(alignment: .leading) {
    TextField("Name", text: $words).frame(width: 100).id("single")
    TextField("Name", text: $words).lineLimit(3).frame(width: 100).id("three")
    TextField("Name", text: $words).lineLimit(3).padding(h: 12).frame(width: 100).id("padded")
    TextField("Name", text: $words).lineLimit(9).frame(width: 100, minHeight: 40, maxHeight: 60).id("held")
    TextField("one\ntwo\nthree", text: $none).lineLimit(9).frame(width: 100).id("hint")
    TextField("one two three four five", text: $words).lineLimit(9).placeholderLines(0).frame(width: 100).id("wraps")
    TextField("one two three four five", text: $words).placeholderLines(2).frame(width: 100).id("cut")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "empty" {
    expect(element("single").frame.height == 28)
    expect(element("three").frame.height == 28)
    expect(element("held").frame.height == 40)
    expect(element("hint").frame.height == 60)
    expect(element("wraps").frame.height == high("one two three four five", inner("wraps"), 0))
    expect(element("wraps").frame.height == 60)
    expect(element("cut").frame.height == 44)
}
test "line breaks" {
    set(words: "a\nb")
    expect(element("single").frame.height == 28)
    expect(element("three").frame.height == 44)
    expect(element("held").frame.height == 44)
    set(words: "a\nb\n")
    expect(element("three").frame.height == 60)
    set(words: "a\nb\nc\nd\ne")
    expect(element("three").frame.height == 60)
    expect(element("held").frame.height == 60)
    expect(element("wraps").frame.height == 92)
    expect(element("cut").frame.height == 44)
    set(words: "")
    expect(element("three").frame.height == 28)
    expect(element("held").frame.height == 40)
    expect(element("wraps").frame.height == 60)
}
test "long lines" {
    set(words: "one two three four")
    expect(element("three").frame.height == high(words, inner("three"), 3))
    expect(element("three").frame.height == 44)
    expect(element("padded").frame.height == high(words, inner("padded"), 3))
    set(words: "one two three four one two three four one two three four")
    expect(element("three").frame.height == high(words, inner("three"), 3))
    expect(element("three").frame.height == 60)
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "3 passed, 0 failed", "{}", report.json());
}

#[test]
fn sticky_rows_and_mixed_headers_keep_pinned_bounds_and_visibility() {
    let dir = std::env::temp_dir().join(format!("loom-sticky-bounds-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let path = dir.join("sticky.loom");
    fs::write(
        &path,
        r#"state tab = 0
state rows = [["id": 0, "tabs": true]] + map(range(40), i => ["id": i + 1, "tabs": false])

VStack(spacing: 0) {
    Text("Header").frame(height: 80).fillWidth().id("header")
    ScrollView {
        VStack(spacing: 0, alignment: .leading) {
            Text("Intro").frame(height: 120).fillWidth().id("intro")
            List(spacing: 0) {
                for r in rows key r.id {
                    if r.tabs {
                        HStack(spacing: 0) {
                            Text("Tab 0").frame(height: 40).fillWidth().onTap { tab = 0 }.id("tab-0")
                            Text("Tab 1").frame(height: 40).fillWidth().onTap { tab = 1 }.id("tab-1")
                        }.fillWidth().sticky().id("tabs")
                        Text("Section note").frame(height: 36).fillWidth().id("note")
                    } else {
                        Text("Row \(tab) \(r.id)").frame(height: 40).fillWidth().id("row-\(r.id)")
                    }
                }
            }
        }
    }.grow().id("scroll")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "sticky header pins at scroll top and non-sticky sibling scrolls away" {
    expect(element("tabs").visible && element("tabs").frame.y == 200)
    expect(element("note").visible && element("note").frame.y == 240)
    scroll(400, id: "scroll")
    expect(element("tabs").visible && element("tabs").frame.y == element("scroll").frame.y)
    expect(element("tab-1").visible && element("tab-1").frame.y == element("scroll").frame.y)
    expect(!element("note").visible)
    expect(!element("intro").visible)
    tap("tab-1")
    expect(element("tabs").frame.y == element("scroll").frame.y && contains(element("row-12").text, "Row 1 12"))
}
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed", "{}", report.json());
}

#[test]
fn type_select_focus_tap_and_menu_share_hidden_and_secret_code_guards() {
    let dir = std::env::temp_dir().join(format!("loom-command-guards-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let path = dir.join("guards.loom");
    fs::write(
        &path,
        r#"state text = ""
state code = ""
state choice = 0
state locked = true
VStack {
    TextField("Hidden", text: $text).hidden(true).id("hidden-field")
    VStack {
        TextField("Fade", text: $text).id("fade-field")
        TextField("Dup", text: $text).id("dup-field")
        TextField("Dup2", text: $text).id("dup-field")
        Button("Fade") {}.id("fade-btn").onMenu {}
        Button("Dup") {}.id("dup-btn").onMenu {}
        Button("Dup2") {}.id("dup-btn").onMenu {}
        Segments(titles: ["A", "B"], binding: $choice).id("fade-seg")
    }.opacity(0).id("ghost")
    VStack {
        TextField("Anon", text: $text).id("anon-field")
        Button("Anon") {}.id("anon-btn")
    }.opacity(0)
    Button("Hidden") {}.hidden(true).id("hidden-btn")
    Segments(titles: ["A", "B"], binding: $choice).hidden(true).id("hidden-seg")
    Segments(titles: ["A", "B"], binding: $choice).id("live-seg")
    CodeField(count: 4, code: $code).id("plain-code")
    CodeField(count: 4).secretField("").id("empty-secret-code")
    CodeField(count: 4).secretField("auth.code").id("secret-code")
    CodeField(count: 4).secretField("auth.pin").disabled(locked).id("disabled-secret-code")
}
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "type hidden self" { type("hidden-field", "a") }
test "type hidden named ancestor" { type("fade-field", "a") }
test "type hidden anonymous ancestor" { type("anon-field", "a") }
test "type hidden duplicate" { type("dup-field", "a") }
test "type plain code field" { type("plain-code", "1") expect(code == "1") }
test "type non input control" { type("live-seg", "1") }
test "type empty secret code field" { type("empty-secret-code", "1") }
test "type secret code field reaches enter" { type("secret-code", "1") }
test "type disabled secret code field" { type("disabled-secret-code", "1") }
test "select hidden self" { select("hidden-seg", 1) }
test "select hidden named ancestor" { select("fade-seg", 1) }
test "select non segments checked first" { select("hidden-field", 0) }
test "select live segments" { select("live-seg", 1) expect(choice == 1) }
test "focus hidden self" { focus("hidden-btn") }
test "focus hidden named ancestor" { focus("fade-btn") }
test "focus hidden anonymous ancestor" { focus("anon-btn") }
test "tap hidden duplicate" { tap("dup-btn") }
test "menu hidden omits duplicates" { menu("dup-btn") }
"#,
    )
    .unwrap();
    let report = runner::run(&path, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    fs::remove_dir_all(dir).unwrap();
    assert!(summary.starts_with("2 passed, 16 failed"), "{summary}");
    for expected in [
        "type hidden self: cannot type into #hidden-field: it is hidden or fully transparent",
        "type hidden named ancestor: cannot type into #fade-field: #ghost around it is hidden or fully transparent",
        "type hidden anonymous ancestor: cannot type into #anon-field: a view around it is hidden or fully transparent",
        "type hidden duplicate: cannot type into #dup-field: #ghost around it is hidden or fully transparent; 2 elements have id dup-field and the first one with a size is used, so give each one its own id",
        "type non input control: cannot type into #live-seg: it is not a TextField or SearchField",
        "type empty secret code field: cannot type into #empty-secret-code: it has no text: $binding or onChange, or its secret field is not on screen",
        "type secret code field reaches enter: cannot type into #secret-code: it has no text: $binding or onChange, or its secret field is not on screen",
        "type disabled secret code field: cannot type into #disabled-secret-code: it is disabled",
        "select hidden self: cannot select in #hidden-seg: it is hidden or fully transparent",
        "select hidden named ancestor: cannot select in #fade-seg: #ghost around it is hidden or fully transparent",
        "select non segments checked first: cannot select in #hidden-field: it is not a Segments control",
        "focus hidden self: cannot focus #hidden-btn: it is hidden or fully transparent",
        "focus hidden named ancestor: cannot focus #fade-btn: #ghost around it is hidden or fully transparent",
        "focus hidden anonymous ancestor: cannot focus #anon-btn: a view around it is hidden or fully transparent",
        "tap hidden duplicate: cannot tap #dup-btn: #ghost around it is hidden or fully transparent; 2 elements have id dup-btn and the first one with a size is used, so give each one its own id",
    ] {
        assert!(summary.contains(expected), "missing {expected:?} in:\n{summary}");
    }
    let menu_line = summary
        .lines()
        .find(|line| line.contains("menu hidden omits duplicates:"))
        .unwrap_or("");
    assert!(
        menu_line.ends_with("menu hidden omits duplicates: cannot open the menu of #dup-btn: #ghost around it is hidden or fully transparent"),
        "unexpected menu line: {menu_line:?} in:\n{summary}"
    );
}

#[test]
fn cli_check_rejects_trailing_tokens_in_mock_expectations() {
    let dir = std::env::temp_dir().join(format!("loom-mock-expect-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let page = dir.join("card.loom");
    fs::write(&page, "state count = 0\nText(count)\n").unwrap();
    let check = |mock: &str| {
        fs::write(page.with_extension("mock.json"), mock).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg("check")
            .arg(&page)
            .arg("--json")
            .output()
            .unwrap();
        let report = json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
        (output.status.code(), report)
    };
    let (bad_status, bad) = check(r#"{"actions":[{"expect":"true)"}]}"#);
    let (good_status, good) = check(r#"{"actions":[{"expect":"(count == 0)"}]}"#);
    fs::remove_dir_all(dir).unwrap();

    assert_eq!(bad_status, Some(1));
    assert_eq!(bad.field("ok"), &loom_tools::Value::Bool(false));
    let issues = bad.field("issues").as_list().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].string("message"),
        Some("default: 1:5: unexpected token after test expression")
    );
    assert_eq!(good_status, Some(0));
    assert_eq!(good.field("ok"), &loom_tools::Value::Bool(true));
    assert_eq!(good.integer("checked"), Some(2));
}

#[test]
fn scenario_handle_actions_accept_valid_forms_and_reject_invalid_objects() {
    let dir = std::env::temp_dir().join(format!("loom-handle-action-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let page = dir.join("saved.loom");
    fs::write(
        &page,
        r#"state count = 0
on saved(n) { count = count + (n ?? 1) }
Text(count).id("count")
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"scenarios":{
            "valid":{"actions":[{"handle":"saved"},{"handle":{"name":"saved"}},{"handle":{"name":"saved","args":[2]}}]},
            "unknown_key":{"actions":[{"handle":{"name":"saved","arg":[1]}}]},
            "missing_name":{"actions":[{"handle":{"args":[1]}}]}
        }}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("test.loom"),
        r#"test "valid" { scenario("valid") expect(count == 4) }
test "unknown key" { scenario("unknown_key") expect(count == 0) }
test "missing name" { scenario("missing_name") expect(count == 0) }
"#,
    )
    .unwrap();
    let summary = runner::run(&page, &Environment::default(), None, None)
        .unwrap()
        .summary();
    fs::remove_dir_all(dir).unwrap();
    let expected =
        r#"scenario action handle has the wrong form; write {"handle": "name"} or {"handle": {"name": "name", "args": […]}}"#;
    assert!(summary.starts_with("1 passed, 2 failed\n"), "{summary}");
    assert!(summary.contains(&format!("unknown key: {expected}")), "{summary}");
    assert!(summary.contains(&format!("missing name: {expected}")), "{summary}");
}

#[test]
fn document_menus_ignore_busy_but_not_disabled() {
    let dir = std::env::temp_dir().join(format!("loom-busy-menu-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let env = Environment::default();
    let mut reports = Vec::new();
    for (name, body, command, succeeds) in [
        (
            "busy",
            r#"Button("Tap") {}.id("btn").busy(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "busy_parent",
            r#"VStack { Button("Tap") {}.id("btn").onMenu { calls += 1 } }.busy(true)"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "ordinary",
            r#"Button("Tap") {}.id("btn").onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            true,
        ),
        (
            "disabled",
            r#"Button("Tap") {}.id("btn").disabled(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            false,
        ),
        (
            "busy_disabled",
            r#"Button("Tap") {}.id("btn").busy(true).disabled(true).onMenu { calls += 1 }"#,
            r#"menu("btn") expect(calls == 1)"#,
            false,
        ),
        (
            "busy_tap",
            r#"Button("Tap") { calls += 1 }.id("btn").busy(true)"#,
            r#"tap("btn") expect(calls == 0)"#,
            true,
        ),
    ] {
        let path = dir.join(format!("{name}.loom"));
        fs::write(&path, format!("state calls = 0\nVStack {{ {body} }}\n")).unwrap();
        fs::write(
            path.with_extension("test.loom"),
            format!("test \"{name}\" {{ {command} }}\n"),
        )
        .unwrap();
        let report = runner::run(&path, &env, None, None).unwrap();
        reports.push((name, succeeds, report.summary()));
    }
    fs::remove_dir_all(dir).unwrap();
    for (name, succeeds, summary) in reports {
        if succeeds {
            assert_eq!(summary, "1 passed, 0 failed", "{name}");
        } else {
            assert!(
                summary.starts_with("0 passed, 1 failed\n")
                    && summary.contains("neither it nor a view around it has .onMenu"),
                "{name}: {summary}"
            );
        }
    }
}

#[test]
fn a_page_learns_its_size_before_its_first_layout() {
    let dir = support::Folder::new();
    let page = dir.join("page.loom");
    fs::write(
        &page,
        r#"import shop
meta widthState = "w"
meta heightState = "h"
state w = 0
state h = 0
state stock = 0 from shop.stock()
state rows = [] from shop.rows(w)
state widths = 0
state heights = 0
state found = nil
VStack {
    Text("\(w)x\(h)").id("size")
    for row in rows key row { Text(row).id(row) }
    if w > 500 { Text("wide").id("wide") }
    Text("end").id("end")
}
.onAppear { emit("shown", w, h) }
.onChange(of: w) { widths += 1 found = stock }
.onChange(of: h) { heights += 1 }
"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("libraries.json"),
        r#"{"name":"shop","summary":"Shop","functions":[
{"name":"shop.stock","parameters":[],"optional":0,"kind":"source","access":"app","summary":"Stock"},
{"name":"shop.rows","parameters":["width"],"optional":0,"kind":"source","access":"app","summary":"Rows"}]}"#,
    )
    .unwrap();
    fs::write(
        page.with_extension("mock.json"),
        r#"{"libraries":{"shop.stock":5,"shop.rows":{"byArgument":{"0":["zero"],"400":["a","b"],"800":["a","b","c"]}}},"scenarios":{
"wide":{"width":800,"height":500},"given":{"width":800,"height":500,"state":{"w":300,"h":200}},
"same":{"width":800,"height":500,"state":{"w":800,"h":500}},"part":{"width":400.6,"height":300.4}}}"#,
    )
    .unwrap();
    let cases = [
        ("default", 400, 700, 1),
        ("wide", 800, 500, 1),
        ("given", 800, 500, 1),
        ("same", 800, 500, 0),
        ("part", 400, 300, 1),
    ];
    let tests = cases.map(|(name, w, h, changes)| {
        let last = if w == 800 { "wide" } else { "b" };
        let found = if changes == 0 { "nil" } else { "5" };
        format!(
            r#"test "{name}" {{
    scenario("{name}")
    expect(element("size").text == "{w}x{h}")
    expect(widths == {changes} && heights == {changes} && found == {found})
    expectEvent("shown", args: [{w}, {h}])
    expect(element("wide").exists == ({w} > 500))
    expect(element("b").frame.y > element("a").frame.y)
    expect(element("end").frame.y > element("{last}").frame.y)
    expectCall("shop.rows", args: [{w}])
}}
"#
        )
    });
    fs::write(page.with_extension("test.loom"), tests.concat()).unwrap();
    let report = runner::run(&page, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "5 passed, 0 failed", "{}", report.json());
    let args = [page.to_str().unwrap(), "--size", "800x300", "--json"].map(str::to_owned);
    let report = json::parse(&runner::drive::command(&args).unwrap()).unwrap();
    let rows = report.field("elements").as_list().unwrap();
    assert_eq!(rows[0].string("text"), Some("800x300"));
}

fn document_cases(files: &[(&str, &str)]) -> support::Folder {
    let dir = support::Folder::new();
    for (name, source) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    dir
}

#[test]
fn desktop_strings_reach_nested_screens_and_respect_mock_overrides() {
    use std::process::ExitCode;
    let dir = document_cases(&[
        (
            "inbox/title.loom",
            r#"Text(l10n("Title.inbox")).id("title")"#,
        ),
        (
            "inbox/title.test.loom",
            r#"test "inbox" { expect(element("title").text == "Входящие") }"#,
        ),
        (
            "archive/title.loom",
            r#"Text(l10n("Title.archive")).id("title")"#,
        ),
        (
            "archive/title.mock.json",
            r#"{"strings":{"Title.archive":"Old chats"}}"#,
        ),
        (
            "archive/title.test.loom",
            r#"test "archive" { expect(element("title").text == "Old chats") }"#,
        ),
    ]);
    let catalog = dir.join("en.strings");
    let text = "\u{feff}\"Title.inbox\" = \"Входящие\";\n\"Title.archive\" = \"Archive\";\n";
    fs::write(
        &catalog,
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let mut args = vec!["test".to_owned(), dir.to_str().unwrap().to_owned()];
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 2);
    assert_eq!(report.failed(), 1);
    assert!(report.summary().contains("inbox"));
    fs::write(dir.join("Localizable.strings"), "Missing = value;").unwrap();
    args.extend(["--strings".to_owned(), catalog.to_str().unwrap().to_owned()]);
    assert_eq!(loom_tools::run(&args), ExitCode::SUCCESS);
    fs::copy(&catalog, dir.join("Localizable.strings")).unwrap();
    assert_eq!(loom_tools::run(&args[..2]), ExitCode::SUCCESS);
    args.truncate(2);
    args.extend(["--trust".to_owned(), "user".to_owned()]);
    assert_eq!(loom_tools::run(&args), ExitCode::FAILURE);
}

#[test]
fn desktop_embedded_text_and_open_events_use_the_supplied_catalog() {
    let dir = document_cases(&[
        (
            "part.loom",
            r#"export component Part() { Text(l10n("Part")).id("part") }"#,
        ),
        ("details.loom", r#"Text(l10n("Details")).id("details")"#),
        (
            "list.loom",
            r#"import "./part.loom"
VStack {
    Part()
    Button(l10n("Open")) { emit("open", "details", ["n": 1]) }.id("open")
}"#,
        ),
        (
            "list.test.loom",
            r#"test "opens the details" {
    expect(element("part").text == "First" && element("open").text == "Show")
    tap("open")
    expectEvent("open", args: ["details", ["n": 1]])
    expect(!element("details").exists && element("part").text == "First")
}"#,
        ),
        (
            "en.strings",
            r#""Part" = "First"; "Open" = "Show"; "Details" = "More";"#,
        ),
    ]);
    let args = [
        "test",
        dir.to_str().unwrap(),
        "--strings",
        dir.join("en.strings").to_str().unwrap(),
    ]
    .map(str::to_owned);
    assert_eq!(loom_tools::run(&args), std::process::ExitCode::SUCCESS);
}

#[test]
fn desktop_test_options_reject_conflicts_and_duplicate_paths() {
    use std::process::ExitCode;
    let dir = document_cases(&[
        ("sample.loom", r#"Text("Sample")"#),
        ("sample.test.loom", r#"test "one" { expect(true) }"#),
    ]);
    let command = ["test".to_owned(), dir.to_str().unwrap().to_owned()];
    assert_eq!(loom_tools::run(&command), ExitCode::SUCCESS);
    for flags in [
        &["--shot", "out.png"][..],
        &["--fixture"],
        &["--element", "caption"],
        &["--bench", "scene"],
        &["other.loom"],
        &["--filter", "one", "--filter", "two"],
    ] {
        let mut args = command.to_vec();
        args.extend(flags.iter().map(|s| s.to_string()));
        assert_eq!(loom_tools::run(&args), ExitCode::FAILURE, "{flags:?}");
    }
}

#[test]
fn desktop_headless_commands_reject_unrelated_options() {
    use loom_tools::runner::{Fonts, budget, contracts, drive, profile, run};
    let dir = document_cases(&[("card.loom", r#"Text("Title").id("title")"#)]);
    let path = dir.join("card.loom");
    let screen = path.to_str().unwrap();
    let args = |flag: &str, value: &str| [screen, flag, value].map(str::to_owned);
    let fonts = Fonts::Fixed;
    assert!(drive::tree(&[], fonts).is_err());
    assert!(drive::validate(&[], fonts).is_err());
    assert!(run::command(&[], fonts).is_err());
    assert!(profile::command(&[]).is_err());
    assert!(budget::command(&[], fonts).is_err());
    assert!(drive::record(&[], fonts).is_err());
    assert!(drive::tree(&args("--validate", "true"), fonts).is_err());
    assert!(drive::validate(&args("--tokens", "500"), fonts).is_err());
    assert!(drive::validate(&args("--journal", "out"), fonts).is_err());
    assert!(run::command(&args("--width", "320"), fonts).is_err());
    assert!(profile::command(&args("--width", "320")).is_err());
    assert!(profile::command(&args("--budget", "true")).is_err());
    assert!(budget::command(&args("--width", "320"), fonts).is_err());
    assert!(drive::record(&args("--validate", "true"), fonts).is_err());
    assert!(drive::record(&args("--step", "bad"), fonts).is_err());
    assert!(
        contracts::command(
            &args("--scenario", "dark"),
            loom_tools::runner::Fonts::Fixed
        )
        .is_err()
    );
}

#[test]
fn desktop_send_and_busy_state_are_isolated() {
    let dir = document_cases(&[
        (
            "compose.loom",
            r#"state text = ""
state sending = false
state saving = false
VStack(spacing: 8) {
    TextField("Message", text: $text).onTap { emit("send", text) }.id("input")
    Button("Send") { emit("send", text) }.disabled(text == "").busy(sending).id("send")
}.busy(saving)"#,
        ),
        (
            "compose.test.loom",
            r#"test "send disables when empty" {
    set(text: "")
    expect(element("send").disabled)
    tap("send")
    expectEvent("send", count: 0)
    type("input", "Hello")
    expect(state("text") == "Hello")
    focus("send")
    key("return")
    expectEvent("send", args: ["Hello"])
}
test "a busy button or parent blocks the action" {
    set(text: "Ready", sending: true)
    tap("send")
    expectEvent("send", count: 0)
    set(sending: false, saving: true)
    tap("send")
    expectEvent("send", count: 0)
    set(saving: false)
    tap("send")
    expectEvent("send", args: ["Ready"])
}
test "separate state" {
    expect(state("text") == "")
    expectEvent("send", count: 0)
    set(text: "new")
    tap("send")
    expectEvent("send", args: ["new"])
}"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "3 passed, 0 failed");
    for name in ["compose.loom", "compose.test.loom"] {
        let file = dir.join(name);
        assert_eq!(
            runner::run(&file, &env, None, None).unwrap().summary(),
            summary
        );
    }
    assert_eq!(
        runner::run(&dir, &env, Some("send"), None)
            .unwrap()
            .summary(),
        "1 passed, 0 failed"
    );
}

#[test]
fn desktop_timers_and_mock_replies_share_the_virtual_clock() {
    let dir = document_cases(&[
        (
            "timed.loom",
            r#"import haptic
state ticks = 0
state status = "idle"
on ready(label) { status = status + label }
on search() { debounce("search", 0.5) { status = status + " search" } }
on start() {
    haptic.tap("levelChange")
    after(0.2) { status = status + " timer" }
    every(0.1) { ticks += 1 }
}
Text(status)"#,
        ),
        (
            "timed.mock.json",
            r#"{"libraries":{"haptic.tap":{"replies":[{"handler":"ready","args":[" late"],"delayMs":480}, {"handler":"ready","args":[" first"],"delayMs":200}]}}}"#,
        ),
        (
            "timed.test.loom",
            r#"test "timers" {
    handle("start")
    expectCall("haptic.tap", args: ["levelChange"], count: 1)
    expect(ticks == 0)
    advance(199)
    expect(ticks == 1 && status == "idle")
    advance(1)
    expect(ticks == 2 && status == "idle first timer")
    advance(800)
    expect(ticks == 10 && status == "idle first timer late")
}
test "a second search waits again" { handle("search"); advance(400); handle("search"); advance(499); expect(status == "idle"); advance(1); expect(status == "idle search") }"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "2 passed, 0 failed");
}

#[test]
fn desktop_both_mock_formats_select_the_requested_scenario() {
    let dir = document_cases(&[
        (
            "first.loom",
            r#"state title = "base"
Text(title).fillWidth().id("caption")"#,
        ),
        (
            "first.mock.json",
            r#"{"width":330,"scenarios":{"offline":{"state":{"title":"offline"},"direction":"rtl","theme":"dark"}}}"#,
        ),
        (
            "first.test.loom",
            r#"test "direct" { scenario("offline"); expect(title == "offline" && element("caption").frame.width == 330) }
test "from cli" { expect(title == "offline") }"#,
        ),
        (
            "second.loom",
            r#"state value = 1
Text("item").fillWidth().id("item")"#,
        ),
        (
            "second.mock.loom",
            r#"scenario "offline" { state(value: 3) }"#,
        ),
        (
            "second.test.loom",
            r#"test "other mock" { fixture("offline"); expect(value == 3 && element("item").frame.width == 400) }"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, Some("offline"))
        .unwrap()
        .summary();
    assert_eq!(summary, "3 passed, 0 failed");
    assert_eq!(
        runner::run(&dir, &env, Some("absent"), None)
            .err()
            .as_deref(),
        Some("no tests matched absent")
    );
}

#[test]
fn desktop_nested_screens_use_their_own_libraries_and_mocks() {
    let dir = support::Folder::new();
    for name in ["inbox", "archive"] {
        let folder = dir.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("chat.libraries.json"), format!(r#"{{"name":"fixture","summary":"Test","functions":[
    {{"name":"fixture.{name}","parameters":[],"optional":0,"kind":"source","access":"public","summary":"Label"}}
]}}"#)).unwrap();
        fs::write(
            folder.join("chat.loom"),
            format!(
                r#"import fixture
state label = "Loading" from fixture.{name}()
Text(label).id("label")"#
            ),
        )
        .unwrap();
        fs::write(folder.join("chat.mock.json"), format!(r#"{{"scenarios":{{"offline":{{"libraries":{{"fixture.{name}":{{"value":"{name}","publish":[{{"value":"Ready","delayMs":10}}]}}}}}}}}}}"#)).unwrap();
        fs::write(
            folder.join("chat.test.loom"),
            format!(
                r#"test "loads the label" {{
    expect(element("label").text == "{name}")
    expectCall("fixture.{name}")
    advance(10)
    expect(label == "Ready")
}}"#
            ),
        )
        .unwrap();
    }
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, Some("offline"))
        .unwrap()
        .summary();
    assert_eq!(summary, "2 passed, 0 failed");
}

#[test]
fn desktop_a_fixture_can_call_a_viewless_module() {
    let dir = document_cases(&[
        ("math.loom", r#"func twice(n) = n * 2"#),
        (
            "math.test.loom",
            r#"test "module" { expect(twice(4) == 8) }"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn desktop_nested_screens_receive_the_explicit_prelude() {
    let dir = document_cases(&[
        (
            "host prelude.loom",
            r#"component FixtureTitle(text) { Text(text).id("title") }"#,
        ),
        (
            "nested screens/profile.loom",
            r#"FixtureTitle(text: "Profile")"#,
        ),
        (
            "nested screens/profile.test.loom",
            r#"test "title" { expect(element("title").text == "Profile") }"#,
        ),
    ]);
    let args = [
        "test",
        dir.to_str().unwrap(),
        "--prelude",
        dir.join("host prelude.loom").to_str().unwrap(),
    ]
    .map(str::to_owned);
    assert_eq!(loom_tools::run(&args), std::process::ExitCode::SUCCESS);
}

#[test]
fn desktop_segments_fit_long_titles_and_respect_explicit_widths() {
    let dir = document_cases(&[
        (
            "page.loom",
            r#"state t = 0
VStack(alignment: .leading, spacing: 8) {
    Segments(titles: ["All", "Missed", "Channels"], selected: t).id("long")
    Segments(titles: ["A", "B"], selected: t).id("short")
    Segments(titles: ["All", "Missed", "Channels"], selected: t).fillWidth().id("fill")
    Segments(titles: ["All", "Missed", "Channels"], selected: t).frame(width: 150).id("fixed")
    Segments(titles: ["Themes & Wallpapers", "Zones & Account", "Localization"], selected: t, compact: true).id("wide")
}"#,
        ),
        (
            "page.test.loom",
            r#"test "widths" {
    expect(element("long").frame.width > 210 && element("long").frame.width < 400)
    expect(element("short").frame.width == 142)
    expect(element("fill").frame.width == 400)
    expect(element("fixed").frame.width == 150)
    expect(element("wide").frame.width == 400)
}"#,
        ),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed");
}

#[test]
fn desktop_lookup_skips_unchosen_alternatives() {
    let dir = document_cases(&[
        (
            "page.loom",
            r#"state picked = ""
ViewThatFits {
    HStack(spacing: 0) {
        Button("Wide") { picked = "wide" }.frame(width: 300, height: 40).id("tile")
        Rect().frame(width: 300, height: 40).id("only-wide")
    }
    VStack(spacing: 0) {
        Button("Narrow") { picked = "narrow" }.frame(width: 200, height: 40).id("tile")
    }
}"#,
        ),
        (
            "page.test.loom",
            r#"test "the narrow alternative is the only one" {
    expect(!element("only-wide").exists)
    expect(element("tile").frame.width == 200)
    tap("tile")
    expect(state("picked") == "narrow")
}"#,
        ),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed");
}

#[test]
fn desktop_menus_and_segments_receive_input() {
    let dir = document_cases(&[
        (
            "actions.loom",
            r#"state selected = 0
state opened = false
VStack {
    Segments(titles: ["One", "Two"], binding: $selected).id("tabs")
    Text("menu").onMenu { opened = true }.id("other")
}"#,
        ),
        (
            "actions.test.loom",
            r#"test "other actions" {
    select("tabs", 1)
    expect(selected == 1)
    menu("other", x: 2, y: 4)
    expect(opened)
}"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn desktop_scaled_and_pinned_rows_keep_layout_coordinates() {
    let dir = document_cases(&[
        (
            "links.loom",
            r#"ScrollView {
    List(spacing: 0) {
        for i in range(0, 60) key i {
            ZStack { Text("Link").frame(width: 100, height: 40).scale(0.5).id("link-\(i)") }
                .fillWidth().frame(height: 40).sticky(i == 0).id("row-\(i)")
        }
    }
}.fillWidth().fillHeight().id("scroll")"#,
        ),
        (
            "links.test.loom",
            r#"test "a scaled row keeps its frame" {
    expect(element("link-2").frame.width == 100 && element("link-2").frame.height == 40)
    scroll(40, id: "scroll")
    expect(element("link-2").visible && element("link-2").frame.y == element("scroll").frame.y + 40)
    expect(element("row-0").visible && element("row-0").frame.y == element("scroll").frame.y)
}"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn desktop_lazy_rows_scroll_swipe_and_move() {
    let dir = document_cases(&[
        (
            "rows.loom",
            r#"import scroll
state items = []
state archived = 0
on jump() { scroll.to("list", "bottom", false) }
ScrollView {
    List {
        for it in items key it {
            Text("Row \(it)").frame(height: 30).fillWidth().id("row-\(it)")
                .reveal(leading: [["id": "archive", "title": "Archive"]]) { archived = it }
        }.onMove { emit("moved", from, to) }
    }
}.id("list").grow()"#,
        ),
        (
            "rows.test.loom",
            r#"test "row 280 of 300 exists only near the end" {
    expect(element("row-1").exists && !element("row-280").exists)
    scroll(100000, id: "list")
    expect(element("row-300").visible && element("row-280").exists && !element("row-1").exists)
    scroll(to: 0, id: "list")
    expect(element("row-1").visible && !element("row-280").exists)
}
test "scroll actions finish without advancing timers" {
    handle("jump")
    expectCall("scroll.to", args: ["list", "bottom", false])
    expect(element("row-300").visible)
}
test "gestures" {
    swipe("row-1", "archive")
    expect(archived == 1)
    move("row-2", to: 0)
    expectEvent("moved", args: [1, 0])
}"#,
        ),
    ]);
    let items = (1..=300).collect::<Vec<_>>();
    fs::write(
        dir.join("rows.mock.json"),
        format!(r#"{{"state":{{"items":{items:?}}}}}"#),
    )
    .unwrap();
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "3 passed, 0 failed");
}

#[test]
fn desktop_disabled_rows_explain_but_controls_do_not_act() {
    let dir = document_cases(&[
        (
            "rows.loom",
            r#"state on = false
VStack {
    HStack { Text("Row") }.onTap { emit("why") }.disabled(true).id("row")
    Button("Button") { emit("pressed") }.disabled(true).id("button")
    Toggle(isOn: $on).disabled(true).id("switch")
    Text("Plain").disabled(true).id("plain")
}"#,
        ),
        (
            "rows.test.loom",
            r#"test "taps" {
    tap("row")
    expectEvent("why", count: 1)
    tap("button")
    expectEvent("pressed", count: 0)
    tap("switch")
    expect(!on)
    tap("plain")
    expectEvent("why", count: 1)
}"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "1 passed, 0 failed");
}

#[test]
fn desktop_host_actions_are_only_recorded() {
    let dir = document_cases(&[
        (
            "chat.loom",
            r#"import ui
state text = ""
state menus = 0
state focuses = 0
state closed = false
state chosen = ""
on menu() { ui.menu("picked", [["id": "copy", "title": "Copy"]], "", ["open": "menuOpened"]) }
on menuOpened() { menus += 1 }
on ask() { ui.confirm("confirmed", "Delete", "Delete this chat?") }
on search() { ui.focus("field") }
on key(name) { if name == "escape" { closed = true } else { ui.pass() } }
VStack {
    TextField("Search", text: $text).onFocus { if focused { focuses += 1 } }.id("field")
    Text("One").onTap { chosen = "one" }.focusable().id("one")
    Text("Two").onTap { chosen = "two" }.focusable().id("two")
}"#,
        ),
        (
            "chat.test.loom",
            r#"test "a menu opens when the test says so" {
    handle("menu")
    expectCall("ui.menu")
    expect(menus == 0)
    handle("menuOpened")
    expect(menus == 1)
}
test "a question does not take the keys" {
    handle("ask")
    expectCall("ui.confirm", args: ["confirmed", "Delete", "Delete this chat?"])
    key("escape")
    expect(closed)
}
test "a call for focus is recorded, a focus step moves it" {
    handle("search")
    expectCall("ui.focus", args: ["field"])
    expect(focuses == 0)
    focus("field")
    expect(focuses == 1)
}
test "a key the screen passes on still works" {
    focus("one")
    key("tab")
    expectCall("ui.pass")
    key("return")
    expect(chosen == "two")
}"#,
        ),
        (
            "chat.libraries.json",
            r#"{"name":"ui","summary":"Dialogs","functions":[{"name":"ui.menu","parameters":["event","items","hover","options"],"optional":2,"kind":"action","access":"user","summary":"Menu"},
{"name":"ui.confirm","parameters":["event","title","text"],"optional":0,"kind":"action","access":"user","summary":"Question"},
{"name":"ui.focus","parameters":["id"],"optional":0,"kind":"action","access":"user","summary":"Focus"},
{"name":"ui.pass","parameters":[],"optional":0,"kind":"action","access":"user","summary":"Pass"}]}"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    assert_eq!(summary, "4 passed, 0 failed");
}

#[test]
fn desktop_a_compile_error_does_not_hide_later_failures() {
    let dir = document_cases(&[
        ("bad.loom", r#"VStack {"#),
        ("bad.test.loom", r#"test "compile" { expect(true) }"#),
        (
            "good.loom",
            r#"state n = 7
Button("Offscreen") { n = 1 }.offset(y: 900).id("button")"#,
        ),
        (
            "good.test.loom",
            r#"test "wrong" {
    expect(n == 8)
}
test "unsupported" { wobble("button") }
test "missing" { tap("absent") }
test "outside" { tap("button") }
test "valid" { expect(n == 7) }"#,
        ),
    ]);
    let env = Environment::default();
    let summary = runner::run(&dir, &env, None, None).unwrap().summary();
    for part in [
        "1 passed, 5 failed",
        "bad.test.loom did not run, the screen does not compile",
        "good.test.loom:2 wrong: expectation failed: n == 8: n is 7, expected 8",
        "unknown test command wobble",
        "cannot tap #absent: no element has this id",
        "cannot tap #button:",
        "scroll to it",
    ] {
        assert!(summary.contains(part), "{part}: {summary}");
    }
}

#[test]
fn a_syntax_or_compile_error_is_reported_with_its_line_and_column() {
    let dir = document_cases(&[
        ("broken.loom", "Text(\"a\")\nText(nope)"),
        ("broken.test.loom", r#"test "one" { expect(true) }"#),
        ("typo.loom", r#"Text("a")"#),
        ("typo.test.loom", "test \"one\" {\n    expect(1 ==)\n}"),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    for part in [
        "broken.loom:2:6 broken.test.loom did not run, the screen does not compile: unknown name nope",
        "typo.test.loom:2:16 typo.test.loom: expected an expression",
    ] {
        assert!(summary.contains(part), "{part}: {summary}");
    }
    assert!(report.json().contains("\"column\":16"), "{}", report.json());
}

#[test]
fn a_broken_mock_points_at_the_mock_instead_of_the_test() {
    let dir = document_cases(&[
        ("reset.loom", "state phone = \"\"\nText(phone)"),
        ("reset.test.loom", r#"test "phone" { expect(true) }"#),
        ("reset.mock.json", "{\n  \"state\": {\"phone\": \"123\"}\n  \"libraries\": {}\n}"),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    let summary = report.summary();
    assert!(summary.contains("reset.mock.json:3:3 reset.test.loom: Invalid JSON"), "{summary}");
    let data = json::parse(&report.json()).unwrap();
    let test = &data.field("tests").as_list().unwrap()[0];
    assert!(test.string("file").unwrap().ends_with("reset.mock.json"));
    assert_eq!(test.integer("line"), Some(3));
    assert_eq!(test.integer("column"), Some(3));
}

#[test]
fn desktop_profile_counts_evaluations_and_scroll_on_the_forty_row_feed() {
    let dir = document_cases(&[(
        "feed.loom",
        r#"state count = 0
VStack(spacing: 8) {
    Text("Count: \(count)").id("counter")
    ScrollView {
        VStack(spacing: 4) {
            for i in range(0, 40) key i {
                Text("Item \(i)").frame(height: 36).fillWidth().id("row-\(i)")
            }
        }
    }.fillWidth().fillHeight().id("feed")
}"#,
    )]);
    let file = dir.join("feed.loom");
    let args = [file.to_str().unwrap(), "--top", "5", "--json"].map(str::to_owned);
    let output = runner::profile::command(&args).unwrap();
    let report = json::parse(&output).unwrap();
    assert_eq!(report.string("scenario"), Some("default"));
    assert_eq!(
        report.field("updateSlots").as_list().unwrap(),
        &[loom_tools::Value::string("count")]
    );
    let phases = report.field("phases").as_list().unwrap();
    assert_eq!(phases.len(), 3);
    let summary = runner::profile::command(&args[..3]).unwrap();
    for (phase, name) in phases.iter().zip(["open", "update", "scroll"]) {
        assert_eq!(phase.string("name"), Some(name));
        assert!(summary.contains(name), "{summary}");
    }
    assert!(phases[0].integer("evaluations").unwrap() > 0);
    assert!(phases[0].integer("layers").unwrap() > 0);
    assert!(phases[2].field("scrollDistance").as_double().unwrap() > 0.);
    assert_eq!(report.field("functions").as_list().unwrap().len(), 3);
}

#[test]
fn desktop_profile_counts_only_the_active_elements_and_leaves() {
    let dir = document_cases(&[(
        "counts.loom",
        r#"state hidden = false
VStack {
    if hidden {
        HStack { Text("Unused") }
    } else {
        HStack { Text("A") Text("B") }
        HStack { Text("C") Text("D") }
        HStack { Text("E") Text("F") }
        HStack { Text("G") }
    }
}"#,
    )]);
    let file = dir.join("counts.loom");
    let args = [file.to_str().unwrap(), "--top", "5"].map(str::to_owned);
    let summary = runner::profile::command(&args).unwrap();
    let mut lines = summary.lines();
    for (phase, counts) in [
        ("open", "12 elements (7 flat)"),
        ("update", "3 elements (1 flat)"),
        ("scroll", "3 elements (1 flat)"),
    ] {
        let line = lines.next().unwrap();
        assert!(line.starts_with(phase) && line.contains(counts), "{line}");
    }
}

#[test]
fn desktop_recipes_run_through_the_headless_commands() {
    use loom_tools::{
        Value,
        runner::{Fonts, budget, drive, profile, run},
    };
    let dir = support::Folder::new();
    let recipes = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Sources/LoomCompiler/Docs/recipes");
    for (name, scenario) in [
        ("chat", "reply"),
        ("media", "selecting"),
        ("profile", "edit"),
    ] {
        let path = recipes.join(format!("{name}.recipe.loom"));
        let screen = path.to_str().unwrap().to_owned();
        let base = std::slice::from_ref(&screen);
        let fonts = Fonts::Fixed;
        assert!(!drive::tree(base, fonts).unwrap().is_empty());
        let texts = drive::query(&[screen.clone(), "kind=text".into()], fonts).unwrap();
        assert!(json::parse(&texts).unwrap().integer("count") > Some(0), "{name}");
        let validation = json::parse(&drive::validate(base, fonts).unwrap()).unwrap();
        for issue in validation.as_list().unwrap() {
            assert!(matches!(issue.string("theme"), Some("light" | "dark")));
        }
        let args = [screen.clone(), "--scenario".into(), scenario.into()];
        let output = dir.join(format!("{name}.json"));
        let mut journal = args.to_vec();
        journal.extend(["--journal".into(), output.to_str().unwrap().to_owned()]);
        run::command(&journal, fonts).unwrap();
        let log = json::parse(&fs::read_to_string(output).unwrap()).unwrap();
        assert_eq!(log.integer("version"), Some(1));
        assert!(!log.field("entries").as_list().unwrap().is_empty());
        for words in [base, &args[..]] {
            let capture = json::parse(&drive::record(words, fonts).unwrap()).unwrap();
            let frames = capture.integer("frames").unwrap();
            if words.len() == 1 {
                assert_eq!(frames, 1, "{name}");
            } else {
                assert!(frames >= 3, "{name}");
                assert!(!capture.field("tree").as_list().unwrap().is_empty());
            }
            assert_eq!(capture.field("complete"), &Value::Bool(true), "{name}");
            if words.len() == 1 || name == "profile" {
                assert_eq!(
                    capture.field("geometryMatched"),
                    &Value::Bool(true),
                    "{name}"
                );
                assert_eq!(capture.field("matched"), &Value::Bool(true), "{name}");
            }
        }
        let summary = profile::command(base).unwrap();
        for phase in ["open", "update", "scroll"] {
            assert!(
                summary
                    .lines()
                    .any(|line| line.starts_with(phase) && line.contains(" elements (")),
                "{summary}"
            );
        }
        let (text, _) = budget::command(&[screen, "--json".into()], fonts).unwrap();
        assert!(
            json::parse(&text)
                .unwrap()
                .field("measured")
                .as_record()
                .is_some()
        );
    }
}

#[test]
fn editor_panels_open_with_their_initial_bindings() {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Tests/Fixtures/editor");
    for (panel, binding, value) in [
        ("previewBar", "themes", r#"["Day", "Night"]"#),
        ("statusBar", "statusSummary", r#""Ready""#),
        ("bottomHeader", "selected", r#""state""#),
        ("diagnosticsList", "items", "[]"),
        ("testsList", "running", "false"),
        ("tabsBar", "activeIndex", "-1"),
        ("paletteList", "selectedIndex", "0"),
    ] {
        let screen = fs::read_to_string(fixtures.join(format!("{panel}.loom"))).unwrap();
        let test = format!(r#"test "initial" {{ expect(state("{binding}") == {value}) }}"#);
        let dir = document_cases(&[("panel.loom", &screen), ("panel.test.loom", &test)]);
        let report =
            runner::run(&dir.join("panel.loom"), &Environment::default(), None, None).unwrap();
        assert_eq!(
            report.summary(),
            "1 passed, 0 failed",
            "{panel}: {}",
            report.json()
        );
    }
}

#[test]
fn desktop_filters_before_loading_each_catalog() {
    let dir = document_cases(&[
        ("bad/page.loom", "Spacer()"),
        ("bad/page.test.loom", "test \"old\" { expect(true) }\ntest \"lost\" { expect(true) }"),
        ("bad/Localizable.strings", "\"Open\" = \"Open\";\n\n\"Save\" = \"Save\"\n\"Cancel\" = \"Cancel\";"),
        ("good/page.loom", "Spacer()"),
        ("good/page.test.loom", r#"test "inbox" { expect(true) }"#),
    ]);
    let run = |filter| runner::run(&dir, &Environment::default(), filter, None).unwrap().summary();
    assert_eq!(run(Some("inbox")), "1 passed, 0 failed");
    let all = run(None);
    assert!(all.starts_with("1 passed, 2 failed"), "{all}");
    for name in ["old", "lost"] {
        assert!(all.contains(&format!(" {name}: ")), "{all}");
    }
    assert_eq!(all.matches("Localizable.strings:3: invalid strings").count(), 2, "{all}");
}

#[test]
fn desktop_discovers_the_prelude_and_strings_for_each_app_screen() {
    let dir = document_cases(&[
        ("assets/prelude/prelude.loom", r#"component Banner() { Text(l10n("Greeting")).id("banner") }"#),
        ("assets/Localizable.strings", r#""Greeting" = "Welcome";"#),
        ("nested/prelude.loom", r#"component Banner() { Text("wrong") }"#),
        ("nested/page.loom", "Banner()"),
        ("nested/page.test.loom", r#"test "banner" { expect(element("banner").text == "Welcome") }"#),
    ]);
    let page = dir.join("nested/page.loom");
    let args = [page.to_str().unwrap().to_owned()];
    let env = Environment::default();
    assert_eq!(runner::run(&dir, &env, None, None).unwrap().summary(), "1 passed, 0 failed");
    let fonts = runner::Fonts::Fixed;
    assert!(runner::drive::tree(&args, fonts).unwrap().contains("Welcome"));
    assert!(runner::drive::record(&args, fonts).unwrap().contains("Welcome"));
    runner::drive::validate(&args, fonts).unwrap();
    runner::profile::command(&args).unwrap();
    runner::budget::command(&args, fonts).unwrap();
    let mut run = args.to_vec();
    run.extend(["--journal".into(), dir.join("out.json").to_str().unwrap().into()]);
    runner::run::command(&run, fonts).unwrap();
    let mut user = args.to_vec();
    user.extend(["--trust".into(), "user".into()]);
    assert!(runner::drive::tree(&user, fonts).unwrap_err().contains("Banner"));
}

#[test]
fn desktop_record_accepts_an_explicit_prelude_before_nearby_files() {
    let dir = document_cases(&[
        ("page.loom", "Banner()"),
        ("prelude.loom", "broken"),
        ("explicit.loom", r#"component Banner() { Text("chosen") }"#),
    ]);
    let page = dir.join("page.loom");
    let prelude = dir.join("explicit.loom");
    let args = [page.to_str().unwrap(), "--prelude", prelude.to_str().unwrap()].map(str::to_owned);
    let response = runner::drive::record(&args, runner::Fonts::Fixed).unwrap();
    assert!(response.contains("chosen"), "{response}");
}

#[test]
fn desktop_tree_reads_the_library_beside_the_page() {
    let dir = document_cases(&[
        ("page.loom", "import shop\nText(shop.price(1))"),
        ("page.libraries.json", r#"{"name":"shop","summary":"Test shop library","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"app","summary":"Returns formatted price"}]}"#),
        ("page.mock.json", r#"{"libraries":{"shop.price":"42 USD"}}"#),
    ]);
    let args = [dir.join("page.loom").to_str().unwrap().to_owned()];
    assert!(runner::drive::tree(&args, runner::Fonts::Fixed).unwrap().contains("42 USD"));
}

#[test]
fn desktop_tree_rejects_nonpositive_token_counts() {
    let dir = document_cases(&[("page.loom", "Spacer()")]);
    let page = dir.join("page.loom");
    for value in ["0", "-1"] {
        let args = [page.to_str().unwrap(), "--tokens", value].map(str::to_owned);
        let error = runner::drive::tree(&args, runner::Fonts::Fixed).unwrap_err();
        assert_eq!(error, "--tokens needs a positive integer");
    }
}

#[test]
fn desktop_missing_screen_replaces_a_stale_journal_with_an_error() {
    let dir = document_cases(&[("journal.json", "stale"), ("host.loom", "component Badge() { Spacer() }")]);
    let page = dir.join("missing.loom");
    let journal = dir.join("journal.json");
    let host = dir.join("host.loom");
    let run = |path: &std::path::Path| {
        let args = [
            page.to_str().unwrap(), "--journal", path.to_str().unwrap(),
            "--prelude", host.to_str().unwrap(),
        ].map(str::to_owned);
        runner::run::command(&args, runner::Fonts::Fixed).unwrap_err()
    };
    let error = run(&journal);
    assert!(error.contains("screen or path not found"));
    let data = json::parse(&fs::read_to_string(journal).unwrap()).unwrap();
    let entries = data.field("entries").as_list().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].string("kind"), Some("error"));
    assert_eq!(entries[0].string("name"), Some(error.as_str()));
    assert!(run(&host).contains("overwrite"));
    assert_eq!(fs::read_to_string(host).unwrap(), "component Badge() { Spacer() }");
}

#[test]
fn developer_tree_checks_the_updated_screen_and_reports_failed_expectations() {
    let dir = document_cases(&[
        (
            "page.loom",
            r#"state title = "Ready"; Text(title).id("title")"#,
        ),
        (
            "page.mock.json",
            r#"{"scenarios":{
            "good":{"actions":[{"set":{"title":"Updated"}},{"expect":"element(\"title\").text == \"Updated\" && state(\"title\") == \"Updated\""},{"expect":true}]},
            "bad":{"actions":[{"expect":"element(\"title\").text == \"Missing\""}]},
            "false":{"actions":[{"expect":false}]}
        }}"#,
        ),
    ]);
    let file = dir.join("page.loom");
    let tree = |key, value| {
        let args = [file.to_str().unwrap(), key, value, "--json"].map(str::to_owned);
        runner::drive::tree(&args, runner::Fonts::Fixed)
    };
    let answer = json::parse(&tree("--scenario", "good").unwrap()).unwrap();
    let title = &answer.field("elements").as_list().unwrap()[0];
    assert_eq!(title.string("id"), Some("title"));
    assert_eq!(title.string("text"), Some("Updated"));
    assert!(
        tree("--scenario", "bad")
            .unwrap_err()
            .contains(r#"element("title").text is "Ready", expected "Missing""#)
    );
    assert!(
        tree("--scenario", "false")
            .unwrap_err()
            .contains("expectation failed")
    );
    assert_eq!(
        tree("--tokens", "1.5").unwrap_err(),
        "--tokens takes an integer"
    );
}

#[test]
fn developer_tree_lists_rows_in_order_after_a_scenario_move() {
    let dir = document_cases(&[
        (
            "rows.loom",
            r#"state items = [1, 2, 3, 4]
on move(from, to) {
    let rest = slice(items, 0, from) + slice(items, from + 1, count(items))
    items = slice(rest, 0, to) + [items[from]] + slice(rest, to, count(rest))
}
ScrollView {
    List {
        for it in items key it {
            Text(str(it)).padding(12).fillWidth().moveDisabled(it == 4).id("row-\(it)")
        }.onMove { emit("move", from, to) }
    }
}.grow()"#,
        ),
        (
            "rows.mock.json",
            r#"{"scenarios":{"moved":{"actions":[{"move":["row-2",2]},{"key":"down"},{"expect":true}]}}}"#,
        ),
    ]);
    let file = dir.join("rows.loom");
    let args = [file.to_str().unwrap(), "--scenario", "moved", "--json"].map(str::to_owned);
    let tree = runner::drive::tree(&args, runner::Fonts::Fixed).unwrap();
    let answer = json::parse(&tree).unwrap();
    let ids: Vec<_> = answer
        .field("elements")
        .as_list()
        .unwrap()
        .iter()
        .filter_map(|row| row.string("id"))
        .filter(|id| id.starts_with("row-"))
        .collect();
    assert_eq!(ids, ["row-1", "row-3", "row-2", "row-4"]);
}

#[test]
fn a_tap_with_only_x_fails_once() {
    let dir = document_cases(&[
        ("status.loom", r#"Text("Ready").onTap { emit("tapped") }.id("title")"#),
        ("status.test.loom", r#"test "half a point" { tap("title", x: 3) }"#),
    ]);
    let report = runner::run(&dir.join("status.loom"), &Environment::default(), None, None).unwrap();
    assert_eq!(report.failed(), 1);
    assert!(report.summary().contains("x and y together"));
}

#[test]
fn developer_fixtures_count_haptics_and_reject_partial_points() {
    let dir = document_cases(&[
        (
            "buzz.loom",
            r#"import haptic
state level = 0
Button("Up") { level += 1; haptic.tap("levelChange") }.id("up")
Button("Quiet") { level = 0 }.id("quiet")"#,
        ),
        (
            "buzz.test.loom",
            r#"test "taps" {
    tap("up")
    expectCall("haptic.tap", args: ["levelChange"], count: 1)
    tap("quiet")
    expectCall("haptic.tap", count: 1)
    tap("up")
    expectCall("haptic.tap", args: ["levelChange"], count: 2)
}
test "silent" { tap("quiet"); expectCall("haptic.tap", count: 1) }
test "point" { tap("up", x: 3) }"#,
        ),
    ]);
    let summary = runner::run(&dir.join("buzz.loom"), &Environment::default(), None, None)
        .unwrap()
        .summary();
    assert!(summary.starts_with("1 passed, 2 failed"), "{summary}");
    assert!(
        summary.contains("silent: expectCall haptic.tap: expected 1, got 0"),
        "{summary}"
    );
    assert!(
        summary.contains("point: tap takes x and y together"),
        "{summary}"
    );
}

#[test]
fn developer_explicit_library_takes_precedence_over_the_companion() {
    use std::process::ExitCode;
    let dir = document_cases(&[
        (
            "page.loom",
            "import fixture\nButton(\"Go\") { fixture.send() }.id(\"go\")",
        ),
        (
            "page.test.loom",
            r#"test "go" { tap("go"); expectCall("fixture.send") }"#,
        ),
        (
            "page.libraries.json",
            r#"{"name":"fixture","summary":"Fixture","functions":[{"name":"fixture.send","parameters":[],"optional":0,"kind":"action","access":"public","summary":"Send"}]}"#,
        ),
        (
            "other.json",
            r#"{"name":"fixture","summary":"Other","functions":[]}"#,
        ),
    ]);
    let file = dir.join("page.loom");
    let args = ["test", file.to_str().unwrap()].map(str::to_owned);
    assert_eq!(loom_tools::run(&args), ExitCode::SUCCESS);
    for (manifest, expected) in [
        ("page.libraries.json", ExitCode::SUCCESS),
        ("other.json", ExitCode::FAILURE),
    ] {
        let mut args = args.to_vec();
        args.extend(["--library", dir.join(manifest).to_str().unwrap()].map(str::to_owned));
        assert_eq!(loom_tools::run(&args), expected, "{manifest}");
    }
}

#[test]
fn developer_test_uses_both_manifests_at_each_trust_level() {
    use std::process::ExitCode;
    let dir = document_cases(&[
        (
            "page.loom",
            "import host\nimport stats\nButton(\"Send\") { host.send(); stats.record() }.id(\"send\")",
        ),
        (
            "page.test.loom",
            r#"test "calls" { fixture("default"); tap("send"); expectCall("host.send"); expectCall("stats.record") }"#,
        ),
        (
            "host.json",
            r#"{"name":"host","summary":"Host","functions":[{"name":"host.send","parameters":[],"optional":0,"kind":"action","access":"public","summary":"Send"}]}"#,
        ),
        (
            "stats.json",
            r#"{"name":"stats","summary":"Stats","functions":[{"name":"stats.record","parameters":[],"optional":0,"kind":"action","access":"user","summary":"Record"}]}"#,
        ),
    ]);
    for (trust, expected) in [
        ("untrusted", ExitCode::FAILURE),
        ("user", ExitCode::SUCCESS),
        ("app", ExitCode::SUCCESS),
    ] {
        let args = [
            "test",
            dir.join("page.loom").to_str().unwrap(),
            "--library",
            dir.join("host.json").to_str().unwrap(),
            "--library",
            dir.join("stats.json").to_str().unwrap(),
            "--trust",
            trust,
        ]
        .map(str::to_owned);
        assert_eq!(loom_tools::run(&args), expected, "{trust}");
    }
}

#[test]
fn developer_run_applies_the_host_profile_and_trust() {
    let dir = document_cases(&[
        (
            "profile/profile.json",
            r#"{"name":"Sample","prelude":"badge.loom","libraries":["host.json"]}"#,
        ),
        (
            "profile/badge.loom",
            "component Badge() { Rect().frame(width: 8, height: 8) }",
        ),
        (
            "profile/host.json",
            r#"{"name":"host","summary":"Host","functions":[{"name":"host.secret","parameters":[],"optional":0,"kind":"action","access":"app","summary":"Secret"}]}"#,
        ),
        ("badge.loom", "Badge()"),
        ("closed.loom", "import host\nRect().onTap { host.secret() }"),
    ]);
    for (name, allowed) in [("badge.loom", true), ("closed.loom", false)] {
        let args = [
            dir.join(name).to_str().unwrap(),
            "--profile",
            dir.join("profile").to_str().unwrap(),
            "--trust",
            "user",
        ]
        .map(str::to_owned);
        let mut run = args.to_vec();
        run.extend(["--journal", dir.join("badge.json").to_str().unwrap()].map(str::to_owned));
        let result = runner::run::command(&run, runner::Fonts::Fixed);
        assert_eq!(result.is_ok(), allowed, "{name}: {result:?}");
    }
}

#[test]
fn a_test_file_names_its_screen_and_filters_its_tests() {
    let dir = support::Folder::new();
    let file = dir.join("chat.test.loom");
    fs::write(dir.join("chat.loom"), r#"Text(env.rtl ? "right" : "left").id("a")"#).unwrap();
    fs::write(dir.join("chat.mock.json"), r#"{"direction":"rtl"}"#).unwrap();
    fs::write(&file, "").unwrap();
    let run = |filter| runner::run(&file, &Environment::default(), filter, None);
    let empty = run(None).unwrap().summary();
    assert!(empty.starts_with("0 passed, 1 failed") && empty.ends_with("expected at least one test"), "{empty}");
    fs::write(
        &file,
        "test \"Send Message\" { expect(element(\"a\").text == \"right\") }\ntest \"Scroll List\" { expect(true) }",
    )
    .unwrap();
    for (filter, passed) in [(None, 2), (Some(""), 2), (Some("send"), 1)] {
        assert_eq!(run(filter).unwrap().summary(), format!("{passed} passed, 0 failed"), "{filter:?}");
    }
    assert_eq!(run(Some("missing")).err().as_deref(), Some("no tests matched missing"));
}

#[test]
fn a_timer_is_reported_only_when_its_block_never_runs() {
    use loom_compiler::{Options, Trust, compile, libraries::Libraries};
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: true, pixels: false,
    };
    let dir = support::Folder::new();
    let path = dir.join("timer.loom");
    fs::write(path.with_extension("test.loom"), "test \"runs\" { handle(\"go\") advance(1100000) expect(n == 1) }\n").unwrap();
    let delays = [
        "2", "+2", "2.", ".5", "0.2", "1e3", "1E3", "2e-1", "0x2", "+0x2", "0x1p1", "0x1.8", " 2 ", "2 ", " 2", "\u{a0}2", "", " ", ".", "+", "e3",
        "+-2", "--2", "1_0", "1,5", "2s", "2f", "0x", "0xg", "0x 2", "\u{968}", "inf", "+inf", "infinity", "nan", "NaN", "snan", "nan(1)", "nan()",
    ];
    let mut timers: Vec<(String, bool)> = delays
        .iter()
        .map(|text| (format!("after(\"{text}\")"), matches!(text.trim_start_matches('+'), "2" | "2." | ".5" | "0.2" | "1e3" | "1E3" | "2e-1" | "0x2" | "0x1p1" | "0x1.8")))
        .collect();
    timers.extend([
        ("var k = 1\n    k = \"a\"\n    debounce(k, 0.3)".to_owned(), true),
        ("var k = 1\n    k = \"a\"\n    let j = k\n    debounce(j, 0.3)".to_owned(), true),
        ("debounce(1, 0.3)".to_owned(), false),
        ("let k = 1\n    debounce(k, 0.3)".to_owned(), false),
    ]);
    for (timer, expected) in timers {
        let page = format!("state n: int = 0\non go() {{\n    {timer} {{ n += 1 }}\n}}\nText(str(n))\n");
        fs::write(&path, &page).unwrap();
        let runs = runner::run(&path, &Environment::default(), None, None).unwrap().failed() == 0;
        let found = compile(&page, &options).unwrap().warnings;
        assert_eq!((runs, found.is_empty()), (expected, expected), "{timer}: {found:?}");
    }
}

#[test]
fn a_collapsing_header_tracks_scroll_and_content_size() {
    let dir = document_cases(&[
        ("header.loom", r#"
        state y = 0
        state g = ["width": 0, "height": 0]
        state rows = map(range(60), i => ["id": i + 1])
        func p(v) = clamp(v / 140, 0, 1)
        VStack(spacing: 0) {
            VStack(spacing: 6) {
                Circle().fill(.accent).frame(width: 96 - 64 * p(y), height: 96 - 64 * p(y)).id("avatar")
                Text("Alex Morgan").opacity(1 - p(y))
            }.frame(height: 200 - 144 * p(y)).fillWidth().id("header")
            ScrollView(offset: $y) {
                List { for r in rows key r.id { Text("Row \(r.id)").padding(h: 16, v: 12).fillWidth().id("r-\(r.id)") } }
            }.grow().geometry($g).id("scroll")
            Text("w \(g.width) h \(g.height) y \(y)").id("info")
        }
        "#),
        ("header.test.loom", r#"
        test "header follows the real scroll offset" {
            expect(element("header").frame.height == 200 && element("avatar").frame.width == 96)
            scroll(70, id: "scroll")
            expect(state("y") == 70)
            expect(element("header").frame.height == 128 && element("avatar").frame.width == 64)
            scroll(500, id: "scroll")
            expect(element("header").frame.height == 56 && element("avatar").frame.width == 32)
        }
        test "geometry publishes the scroll size" {
            expect(state("g").width > 0 && state("g").contentHeight > 1000)
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 2, "{}", report.summary());
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

#[test]
fn a_chat_jumps_to_new_rows_and_unbuilt_history() {
    let dir = document_cases(&[
        ("chat.loom", r#"
        import scroll
        state rows = map(range(300), i => ["id": i + 1])
        state g = ["fromBottom": 0]
        state unread = 0
        ZStack(alignment: .bottomTrailing) {
            VStack(spacing: 0) {
                ScrollView(anchor: .bottom) {
                    List { for r in rows key r.id { Text("Row \(r.id)").frame(height: 30).fillWidth().id("r-\(r.id)") } }
                }.grow().geometry($g).id("s")
                Button("add") {
                    rows.append(["id": count(rows) + 1])
                    if g.fromBottom > 40 { unread += 1 } else { scroll.to("s", "bottom") }
                }.id("add")
            }
            if g.fromBottom > 40 {
                Button("Jump \(unread)") { unread = 0; scroll.to("s", "bottom") }.padding(12).id("jump")
            }
        }
        on go() { scroll.to("r-5", "top", false) }
        "#),
        ("chat.test.loom", r#"
        test "opens at the bottom, no jump button" {
            expect(element("r-300").visible && !element("r-1").exists)
            expect(!element("jump").exists)
        }
        test "scrolled up shows the jump button; jump returns to the bottom" {
            scroll(-3000, id: "s")
            expect(element("jump").exists && !element("r-300").visible)
            tap("add")
            expect(element("jump").text == "Jump 1" || state("unread") == 1)
            tap("jump")
            expect(state("unread") == 0)
            advance(1000)
            expect(element("r-301").visible && !element("jump").exists)
        }
        test "scroll.to a row far above realises it" {
            handle("go")
            expect(element("r-5").visible)
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 3, "{}", report.summary());
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

#[test]
fn a_lazy_grid_sizes_its_columns_from_geometry() {
    let dir = document_cases(&[
        ("grid.loom", r#"
        state items = map(range(300), i => ["id": i + 1])
        state size = ["width": 0, "height": 0]
        func columns(w) = w >= 800 ? 5 : (w >= 500 ? 4 : 3)
        ScrollView {
            LazyGrid(columns: columns(size.width), spacing: 2, rowSpacing: 2) {
                for it in items key it.id { Rect().fill(.accent).frame(width: "100%").aspect(1).id("tile-\(it.id)") }
            }.fillWidth().id("grid")
        }.geometry($size).id("s")
        "#),
        ("grid.test.loom", r#"
        test "three columns at 400 pt, lazy" {
            expect(element("tile-3").frame.y == element("tile-1").frame.y && element("tile-4").frame.y > element("tile-1").frame.y)
            expect(!element("tile-300").exists)
            expect(element("tile-1").frame.width == element("tile-1").frame.height)
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 1, "{}", report.summary());
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

#[test]
fn a_menu_reads_root_and_local_points_without_shadowing_state() {
    let dir = document_cases(&[
        ("menu.loom", r#"
        state menu = ["open": false, "x": 0, "y": 0, "id": ""]
        state x = 7
        ZStack(alignment: .topLeading) {
            VStack(spacing: 8) {
                for i in range(5) {
                    Text("Message \(i)").padding(12).fillWidth().background(.card)
                        .onMenu { menu = ["open": true, "x": rootX, "y": rootY, "id": "m\(i)", "lx": x, "ly": y] }.id("m\(i)")
                }
                Text("other").onMenu { x = x + 1 }.id("other")
            }.padding(16)
            if menu.open {
                Rect().fill(.clear).onTap { menu = ["open": false, "x": 0, "y": 0, "id": ""] }.id("scrim")
                VStack(spacing: 0) {
                    Button("Reply") { menu.open = false }.id("reply")
                    Button("Copy") { menu.open = false }.id("copy")
                }.padding(6).background(.surface).cornerRadius(8).shadow().offset(x: menu.x, y: menu.y).id("popup")
            }
        }
        "#),
        ("menu.test.loom", r#"
        test "the menu opens at the pointer" {
            menu("m2", x: 30, y: 10)
            expect(state("menu").open && state("menu").id == "m2")
            expect(state("menu").ly == 10 && state("menu").lx == 7)
            expect(state("menu").x == element("m2").frame.x + 30 && state("menu").y == element("m2").frame.y + 10)
        }
        test "an onMenu that uses a state named x keeps the state" {
            menu("other")
            expect(state("x") == 8)
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 2, "{}", report.summary());
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

#[test]
fn a_viewer_handles_navigation_modifiers_and_escape() {
    let dir = document_cases(&[
        ("viewer.loom", r#"
        state open = true
        state index = 3
        state last = ""
        VStack {
            if open {
                Text("Photo \(index)").font(.title).id("photo")
            } else {
                Text("Grid").id("grid")
            }
            Text(last).id("last")
        }
        on key(name, mods) {
            last = name + (count(mods) > 0 ? "+" + mods[0] : "")
            if name == "left" { index = max(0, index - 1) }
            else if name == "right" { index = min(9, index + 1) }
            else if name == "escape" { open = false }
            else if name == "end" { index = 9 }
        }
        "#),
        ("viewer.test.loom", r#"
        test "arrows step and Escape closes" {
            key("right")
            key("right")
            expect(state("index") == 5)
            key("left")
            expect(state("index") == 4 && element("photo").text == "Photo 4")
            key("shift+left")
            expect(state("last") == "left+shift")
            key("end")
            expect(state("index") == 9)
            key("escape")
            expect(!state("open") && element("grid").exists)
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 1, "{}", report.summary());
    assert_eq!(report.failed(), 0, "{}", report.summary());
}

const FUNCTION_PAGE: &str = r#"
    import time
    state unit = "bot"
    state peers = [["name": "Ann", "online": true], ["name": "Bo", "online": false], ["name": "Cy", "online": true]]
    let suffix = "s"
    func unitFor(n) = n == 1 ? unit : unit + suffix
    func statusText(info) = info.kind == "bot" ? "\(info.count) \(unitFor(info.count))" : "\(info.count) members"
    func onlineNames(limit) {
        let names = map(filter(peers, p => p.online), p => upper(p.name))
        return join(slice(names, 0, limit), ", ")
    }
    func clamp(x, lo, hi) = "document clamp"
    func half(n: int) -> double = n / 2.0
    func pair(a, b) = [a, b, ["sum": a + b]]
    func unused() = 42
    func applyLabel(value, formatLabel: fn) = formatLabel(value)
    func reset() { unit = "bot" }
    async func load() { await time.sleep(10) }
    on rename(name) { unit = name }
    VStack {
        Text(statusText(["kind": "bot", "count": 2])).id("status")
        Text(onlineNames(5)).id("online")
    }
"#;

#[test]
fn document_functions_accept_literals_state_and_scenario_expectations() {
    let dir = document_cases(&[
        ("c.loom", FUNCTION_PAGE),
        ("c.mock.json", r#"{"scenarios": {"renamed": {"actions": [{"set": {"unit": "user"}}, {"expect": "statusText([\"kind\": \"bot\", \"count\": 2]) == \"2 users\""}]}}}"#),
        ("c.test.loom", r#"
        test "record argument" {
            expect(statusText(["kind": "bot", "count": 3]) == "3 bots")
            expect(statusText(["kind": "bot", "count": 1]) == "1 bot")
            expect(statusText(["kind": "group", "count": 7]) == "7 members")
        }
        test "reads state and lets" {
            set(unit: "user")
            expect(unitFor(2) == "users")
            handle("rename", args: ["admin"])
            expect(unitFor(1) == "admin" && unitFor(4) == "admins")
        }
        test "lambdas and locals" {
            expect(onlineNames(5) == "ANN, CY")
            expect(onlineNames(1) == "ANN")
            set(peers: [])
            expect(onlineNames(5) == "")
        }
        test "document beats a newer built-in" {
            expect(clamp(5, 0, 3) == "document clamp")
        }
        test "numbers lists and records" {
            expect(half(3) == 1.5)
            expect(pair(1, 2) == [1, 2, ["sum": 3]])
            expect(pair(1, 2)[2].sum == 3)
            expect(unused() == 42)
        }
        test "explicit call" {
            expect(call("statusText", [["kind": "bot", "count": 3]]) == "3 bots")
            expect(call("unused") == 42)
            expect(call("clamp", [1, 2, 3]) == "document clamp")
        }
        test "arguments from state" {
            set(unit: unitFor(5))
            expect(state("unit") == "bots")
            expect(statusText(["kind": "bot", "count": count(state("peers"))]) == "3 botss")
        }
        test "renamed" {
            scenario("renamed")
            expect(unitFor(2) == "users")
        }
        "#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "8 passed, 0 failed");
}

#[test]
fn function_failures_report_values_and_reject_invalid_calls() {
    let dir = document_cases(&[
        ("c.loom", FUNCTION_PAGE),
        ("c.test.loom", r#"
        test "wrong" {
            expect(statusText(["kind": "bot", "count": 3]) == "3 bot")
        }
        test "arity" { expect(unitFor(1, 2) == "") }
        test "handler" { expect(rename("x") == nil) }
        test "action" { expect(reset() == nil) }
        test "async" { expect(load() == nil) }
        test "higher order" { expect(applyLabel(1, 2) == nil) }
        test "library" { expect(time.now() == nil) }
        test "unknown" { expect(shownCount() == 3) }
        test "call form" { expect(call(1) == nil) }
        test "call list" { expect(call("unitFor", 1) == nil) }
        "#),
    ]);
    let report = cli_tests(&dir, &["c.loom"]);
    let cases = report.field("tests").as_list().unwrap();
    let error = |name| cases.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error").unwrap();
    assert_eq!(error("wrong"), r#"expectation failed: statusText(["kind": "bot", "count": 3]) == "3 bot": statusText(["kind": "bot", "count": 3]) is "3 bots", expected "3 bot""#);
    assert_eq!(error("arity"), "unitFor takes 1 argument, the test passes 2");
    for (name, reason) in [
        ("handler", r#"rename is an on handler, and a test expression calls only pure functions; run it with handle("rename", args: […])"#),
        ("action", "reset is an action function"),
        ("async", "load is an async func"),
        ("higher order", "applyLabel takes a function argument"),
        ("library", "time.now is a library function"),
        ("unknown", "unknown function shownCount in a test: the document has no func shownCount."),
        ("call form", "call takes a function name and a list of arguments"),
        ("call list", r#"the arguments of call("unitFor", …) must be a list"#),
    ] {
        assert!(error(name).starts_with(reason), "{name}: {}", error(name));
    }
}

#[test]
fn a_module_fixture_can_call_local_functions_and_report_a_mismatch() {
    let dir = document_cases(&[
        ("m.loom", "func double(n) = n * 2\nfunc label(n) = \"x\" + str(double(n))\n"),
        ("m.test.loom", r#"test "module" { expect(label(2) == "x4") }
test "fails" { expect(double(1) == 3) }"#),
    ]);
    let report = runner::run(&dir.join("m.test.loom"), &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 2);
    assert_eq!(report.failed(), 1);
    assert!(report.summary().contains("fails: expectation failed: double(1) == 3"), "{}", report.summary());
}

const MOVABLE_ROWS: &str = r#"
    state items = [["id": 1, "t": "A", "missed": true], ["id": 2, "t": "B", "missed": false], ["id": 3, "t": "C", "missed": true], ["id": 4, "t": "D", "missed": false]]
    state moves = []
    func moved(l, from, to) {
        let rest = slice(l, 0, from) + slice(l, from + 1, count(l))
        return slice(rest, 0, to) + [l[from]] + slice(rest, to, count(rest))
    }
    func visible(l, q) = l
    on move(from, to) { items = moved(items, from, to); moves.append([from, to]) }
    ScrollView {
        List {
            for it in items key it.id {
                Text(it.t).padding(12).fillWidth().moveDisabled(it.id == 4).id("row-\(it.id)")
            }.onMove { emit("move", from, to) }
        }
    }.grow()
"#;

#[test]
fn moving_a_row_uses_its_final_index_and_explains_unavailable_moves() {
    let dir = document_cases(&[
        ("r.loom", MOVABLE_ROWS),
        ("r.test.loom", r#"
        test "down" {
            move("row-1", to: 2)
            expect(state("items")[2].id == 1 && state("items")[0].id == 2 && state("items")[1].id == 3)
            expect(state("moves")[0] == [0, 2])
            expect(element("row-1").frame.y > element("row-3").frame.y)
        }
        test "up" {
            move("row-3", to: 0)
            expect(state("items")[0].id == 3)
        }
        test "out of range" { move("row-1", to: 9) }
        test "fixed" { move("row-4", to: 0) }
        test "no loop" { move("nothing", to: 0) }
        test "form" { move("row-1") }
        "#),
    ]);
    let report = cli_tests(&dir, &["r.loom"]);
    let cases = report.field("tests").as_list().unwrap();
    let error = |name| cases.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error");
    assert_eq!(error("down"), None);
    assert_eq!(error("up"), None);
    assert_eq!(error("out of range"), Some("cannot move #row-1: index 9 is outside 0…2, where its row can move"));
    assert_eq!(error("fixed"), Some("cannot move #row-4: its row cannot move (.moveDisabled)"));
    assert!(error("no loop").unwrap().starts_with("cannot move #nothing: no element has this id"));
    assert_eq!(error("form"), Some(r#"move takes a row id and its new index: move("row-id", to: 2)"#));
}

#[test]
fn test_expressions_describe_supported_syntax_and_commands() {
    let dir = document_cases(&[
        ("r.loom", MOVABLE_ROWS),
        ("r.test.loom", r#"test "document function" {
    expect(count(visible(state("items"), "cat")) == 2)
}
test "unknown" {
    expect(shownCount() == 3)
}
test "each op" {
    expect(count(filter(state("items"), "missed")) == 2)
}
test "lambda" {
    expect(count(where(state("items"), x => x.missed, true)) == 2)
}
test "where" {
    expect(count(where(state("items"), "missed", true)) == 2)
}
test "drag" { drag("row-1") }
"#),
    ]);
    let report = cli_tests(&dir, &["r.loom"]);
    let cases = report.field("tests").as_list().unwrap();
    let error = |name| cases.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error");
    assert_eq!(error("document function"), Some(r#"expectation failed: count(visible(state("items"), "cat")) == 2: count(visible(state("items"), "cat")) is 4, expected 2"#));
    assert!(error("unknown").unwrap().starts_with("unknown function shownCount in a test: the document has no func shownCount. A test expression holds literals"));
    assert!(error("each op").unwrap().starts_with(r#"8:18: filter takes a lambda (x => …), which a test expression cannot hold; count matching records with count(where(list, "field", value))"#));
    assert!(error("lambda").unwrap().starts_with("11:40: a test expression cannot hold a lambda"));
    assert_eq!(error("where"), None);
    assert!(cases.iter().filter_map(|t| t.string("error")).all(|e| !e.contains("positional arguments")));
    assert_eq!(error("drag"), Some("unknown test command drag; commands: scenario, set, tap, select, menu, type, focus, key, scroll, swipe, move, handle, advance, expect, expectEvent, expectCall"));
}

#[test]
fn a_watched_status_restarts_its_timer_when_the_flags_change() {
    let dir = document_cases(&[
        ("tip.loom", r#"state weak = false
state battery = false
state statusTick = 0
state job = nil
state created = 0
func statusFlagsKey(w, b) = (w ? "w" : "") + (b ? "b" : "")
func shownKind(w, b, t) = w && b ? (t % 2 == 0 ? "weak" : "battery") : (w ? "weak" : (b ? "battery" : ""))
VStack {
    if shownKind(weak, battery, statusTick) != "" {
        Text(shownKind(weak, battery, statusTick)).onAppear { created += 1 }.id("tip")
    }
}.onChange(of: statusFlagsKey(weak, battery)) {
    statusTick = 0
    job.cancel()
    job = every(4) { statusTick += 1 }
}"#),
        ("tip.test.loom", r#"test "restarts the alternation when the set changes" {
    set(weak: true)
    expect(element("tip").text == "weak")
    set(battery: true)
    expect(statusTick == 0)
    advance(4000)
    expect(element("tip").text == "battery")
    advance(4000)
    expect(element("tip").text == "weak")
    advance(4000)
    expect(statusTick == 3)
    set(weak: false)
    expect(statusTick == 0)
    expect(element("tip").text == "battery")
    advance(4000)
    expect(statusTick == 1)
}"#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!(report.summary(), "1 passed, 0 failed");
}

#[test]
fn developer_send_tracks_disable_focus_and_filter() {
    let dir = document_cases(&[
        ("send.loom", r#"state message = ""
VStack {
    TextField(text: $message).id("input")
    Button("Send") { emit("send", message) }.disabled(message == "").id("send")
}"#),
        ("send.test.loom", r#"test "disabled send" {
    set(message: ""); expect(element("send").disabled)
    tap("send"); expectEvent("send", count: 0)
    type("input", "hello"); expect(state("message") == "hello")
    expect(element("send").visible && element("send").frame.width > 0)
    tap("send"); expectEvent("send", args: ["hello"], count: 1)
    focus("send"); key("return"); expectEvent("send", count: 2)
    set(message: ""); expect(element("send").disabled)
    key("return"); key("enter"); key("space"); expectEvent("send", count: 2)
    set(message: "again"); key("space"); expectEvent("send", count: 3)
}
test "failure" { expect(element("missing").exists) }"#),
    ]);
    for (filter, failed) in [(None, 1), (Some("disabled"), 0)] {
        let result = runner::run(&dir.join("send.test.loom"), &Environment::default(), filter, None).unwrap();
        assert_eq!((result.0.len(), result.failed()), (1 + failed, failed), "{}", result.summary());
        assert!(result.summary().contains("failure:") || failed == 0);
    }
}

#[test]
fn developer_timers_and_failed_expectations_report_values() {
    let dir = document_cases(&[
        ("timed.loom", r#"state toast = false
state query = ""
state result = ""
state ticks = 0
VStack {
    Button("Show") { toast = true; after(1.5) { toast = false } }.id("show")
    TextField("Query", text: $query).onChange { debounce("query", 0.5) { result = query } }.accessibilityLabel("Query").id("query")
    Button("Tick") { every(0.1) { ticks += 1 } }.id("tick")
    if toast { Text("Copied").id("toast") }
    Text("one").id("twice")
    Text("two").frame(width: 0, height: 0).id("twice")
    Spacer()
}"#),
        ("timed.test.loom", r#"test "after" { tap("show"); advance(1400); expect(element("toast").exists); advance(200); expect(!element("toast").exists) }
test "debounce" { type("query", "a"); advance(300); type("query", "b"); advance(300); expect(result == ""); advance(300); expect(result == "ab") }
test "every" { tap("tick"); advance(1000); expect(ticks == 10) }
test "sized match" { expect(element("twice").text == "one" && element("twice").frame.width > 0) }
test "compare" { expect(element("twice").text == "two") }
test "conjunct" { expect(ticks == 0 && !element("twice").exists) }
test "missing" { expect(element("zzz").frame.width == 1) }"#),
    ]);
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    assert_eq!((report.0.len(), report.failed()), (7, 3), "{}", report.summary());
    let data = json::parse(&report.json()).unwrap();
    let tests = data.field("tests").as_list().unwrap();
    let error = |name| tests.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error").unwrap();
    assert_eq!(error("compare"), r#"expectation failed: element("twice").text == "two": element("twice").text is "one", expected "two""#);
    assert_eq!(error("conjunct"), r#"expectation failed: !element("twice").exists: element("twice").exists is true"#);
    assert!(error("missing").starts_with(r#"no element has id zzz, so element("zzz").frame has no value"#));
}

#[test]
fn developer_fixtures_scroll_to_pinned_headers_and_along_strips() {
    for (screen, steps) in [
        (r#"state rows = map(range(60), i => ["id": i + 1, "header": i % 10 == 0])
ScrollView {
    List(spacing: 0) {
        for r in rows key r.id {
            if r.header { Text("Header \(r.id)").padding(8).fillWidth().background(.accent).sticky().id("h-\(r.id)") }
            else { Text("Row \(r.id)").padding(12).fillWidth().background(.card).id("r-\(r.id)") }
        }
    }
}.id("list")"#, r#"scroll(600, id: "list"); expect(element("h-11").visible && element("h-11").frame.y == 0)"#),
        (r#"ScrollView(.horizontal) { Rect().frame(width: 1500, height: 60) }.id("strip")"#,
         r#"scroll(60); expect(element("strip").scrollOffset == 60)"#),
    ] {
        let dir = document_cases(&[("page.loom", screen), ("page.test.loom", &format!(r#"test "scroll" {{ {steps} }}"#))]);
        let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
        assert_eq!(report.summary(), "1 passed, 0 failed");
    }
}

#[test]
fn developer_reports_the_broken_screen_beside_a_mock() {
    let dir = document_cases(&[
        ("a.screen.loom", "state status = 1\n\nVStack {\n    Progress(Double(status) / 3.0)\n}\n"),
        ("a.screen.mock.json", r#"{"scenarios":{"dark":{"theme":"dark"}}}"#),
        ("a.screen.test.loom", r#"test "t" { expect(true) }"#),
    ]);
    let report = runner::run(&dir.join("a.screen.loom"), &Environment::default(), None, None).unwrap();
    assert_eq!(report.0.len(), 1);
    let data = json::parse(&report.json()).unwrap();
    let test = &data.field("tests").as_list().unwrap()[0];
    assert!(test.string("file").unwrap().ends_with("a.screen.loom"));
    assert_eq!(test.integer("line"), Some(4));
    assert_eq!(test.string("name"), Some("a.screen.test.loom did not run, the screen does not compile"));
    assert!(test.string("error").unwrap().starts_with("unknown function Double. Numbers need no casts"));
}

#[test]
fn developer_swipe_resolves_both_row_and_child_ids() {
    let dir = document_cases(&[
        ("rows.loom", r#"state items = [["id": 1, "title": "One"], ["id": 2, "title": "Two"], ["id": 3, "title": "Three"]]
state archived = []
ScrollView {
    List {
        for item in items key item.id {
            HStack { Text(item.title).id("title-\(item.id)"); Spacer() }.padding(12).fillWidth().id("row-\(item.id)")
                .reveal(leading: [["id": "archive", "title": "Archive"]], trailing: [["id": "delete", "title": "Delete", "color": .red]]) {
                    if action == "delete" { items = filter(items, i => i.id != item.id) }
                    if action == "archive" { archived.append(item.id) }
                }
        }
    }
}.frame(height: 300)"#),
        ("rows.test.loom", r#"test "delete" { swipe("row-2", "delete"); expect(count(state("items")) == 2 && !element("row-2").exists && element("row-3").exists) }
test "archive from a child id" { swipe("title-1", "archive"); expect(state("archived") == [1] && count(state("items")) == 3) }
test "unknown option" { swipe("row-1", "pin") }
test "no reveal" { swipe("nothing", "delete") }"#),
    ]);
    let report = runner::run(&dir.join("rows.loom"), &Environment::default(), None, None).unwrap();
    let data = json::parse(&report.json()).unwrap();
    let tests = data.field("tests").as_list().unwrap();
    let error = |name| tests.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error");
    assert_eq!(error("delete"), None);
    assert_eq!(error("archive from a child id"), None);
    assert_eq!(error("unknown option"), Some(r#"#row-1 has no swipe action "pin"; its actions: archive, delete"#));
    assert!(error("no reveal").unwrap().starts_with("cannot swipe #nothing: no element has this id."));
}

#[test]
fn developer_explains_why_tap_type_and_focus_cannot_act() {
    let dir = document_cases(&[
        ("far.loom", r#"state name = ""
state on = false
VStack(spacing: 0) {
    Text("label").id("label")
    Text("ghost").opacity(0).onTap { on = true }.id("ghost")
    TextField("Name", text: $name).disabled(true).id("locked")
    ScrollView {
        VStack { Rect().frame(height: 150); Button("Inside") { on = true }.id("inside") }
    }.frame(height: 100).id("list")
    Rect().frame(height: 600)
    Button("Far") { on = true }.id("far")
}"#),
        ("far.mock.json", r#"{"width":300,"height":300}"#),
        ("far.test.loom", r#"test "missing" { tap("nope") }
test "far" { tap("far") }
test "clipped" { tap("inside") }
test "label" { tap("label") }
test "ghost" { tap("ghost") }
test "type label" { type("label", "x") }
test "type locked" { type("locked", "x") }
test "focus far" { focus("far") }"#),
    ]);
    let report = runner::run(&dir.join("far.loom"), &Environment::default(), None, None).unwrap();
    let data = json::parse(&report.json()).unwrap();
    let tests = data.field("tests").as_list().unwrap();
    let error = |name| tests.iter().find(|t| t.string("name") == Some(name)).unwrap().string("error").unwrap();
    for (name, prefix) in [
        ("missing", "cannot tap #nope: no element has this id."),
        ("far", "cannot tap #far: it is outside the 300×300 viewport"),
        ("clipped", "cannot tap #inside: it is clipped by #list"),
        ("label", "cannot tap #label: it does not respond to taps"),
        ("focus far", "cannot focus #far: it is outside the 300×300 viewport"),
    ] {
        assert!(error(name).starts_with(prefix), "{}", error(name));
    }
    assert_eq!(error("ghost"), "cannot tap #ghost: it is hidden or fully transparent");
    assert_eq!(error("type label"), "cannot type into #label: it is not a TextField or SearchField");
    assert_eq!(error("type locked"), "cannot type into #locked: it is disabled");
}

#[test]
fn tap_coordinates_follow_the_point_and_respect_state_names_at_each_trust_level() {
    use loom_compiler::Trust;
    let dir = document_cases(&[
        ("anchor.loom", r#"
        state menu = ["open": false, "x": 0, "y": 0]
        state g = ["width": 0, "height": 0]
        ZStack(alignment: .topLeading) {
            VStack(alignment: .leading, spacing: 0) {
                Text("Header").frame(height: 40)
                HStack(spacing: 0) {
                    Spacer().frame(width: 30)
                    Text("Sound").frame(width: 100, height: 30).onTap { menu = ["open": true, "x": rootX - x, "y": rootY - y + 30, "px": x, "py": y] }.geometry($g).id("sound")
                }
                Spacer()
            }
            if menu.open { Text("Menu").offset(x: menu.x, y: menu.y).id("menu") }
        }.frame(width: 300, height: 300)
        "#),
        ("anchor.test.loom", r#"
        test "centre" {
            tap("sound")
            expect(state("menu").x == 30 && state("menu").y == 70)
            expect(state("menu").px == 50 && state("menu").py == 15)
            expect(state("g").rootX == 30 && state("g").rootY == 40 && state("g").width == 100)
            expect(element("menu").exists)
        }
        test "point" {
            tap("sound", x: 10, y: 4)
            expect(state("menu").px == 10 && state("menu").py == 4 && state("menu").x == 30)
        }
        "#),
        ("shadow.loom", r#"
        state taps = 0
        state x = 5
        Text("Plain").frame(width: 60, height: 30).onTap { taps += x + rootY }.id("plain")
        "#),
        ("shadow.test.loom", r#"
        test "slot x keeps its meaning" {
            tap("plain")
            expect(state("taps") - 5 == element("plain").frame.y + element("plain").frame.height / 2)
        }
        "#),
    ]);
    for trust in [Trust::App, Trust::User, Trust::Untrusted] {
        let env = Environment { trust, ..Environment::default() };
        let report = runner::run(&dir, &env, None, None).unwrap();
        assert_eq!(report.summary(), "3 passed, 0 failed");
    }
}
