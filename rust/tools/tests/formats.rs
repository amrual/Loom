use std::{fs, path::Path, process::Command};

fn shown(folder: &Path, page: &str, test: &str, settings: &[(&str, &str)]) -> String {
    let path = folder.join("page.loom");
    fs::write(&path, page).unwrap();
    fs::write(path.with_extension("test.loom"), test).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
    for name in ["LOOM_LOCALE", "LOOM_CLOCK_LOCALE", "LOOM_TIMEZONE", "TZFILE", "TZ"] {
        command.env_remove(name);
    }
    let output = command
        .arg("test")
        .arg(&path)
        .envs(settings.iter().copied())
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("loom-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

const PAGE: &str = r#"import format
import time
VStack {
    Text(formatNumber(1234567.5, 2)).id("number")
    Text(formatDate(1710498030, "dateTime")).id("date")
    Text(formatDate(1710498030, "d MMM yyyy HH:mm", "en", "GMT+5")).id("zoned")
    Text(str(dateParts(1710498030).hour)).id("hour")
    Text(dateFormat(["seconds": 1710498030], "GMT+3")).id("fixed")
    Text(str(symbolAvailable("star")) + formatNumber(5)).id("mixed")
    Text(format.number(7654321)).id("library")
    Text(format.dateTime(1710498030)).id("clock")
    Text(str(time.tzOffset(1710498030))).id("offset")
    Text(str(time.dayStart(2024, 3, 15))).id("day")
}
"#;

#[test]
fn numbers_and_dates_follow_the_named_language_and_zones() {
    let folder = folder("formats");
    let test = |date: &str, clock: &str| {
        format!(
            r#"test "document" {{
    expect(element("number").text == "1,234,567.5")
    expect(element("date").text == "{date}")
    expect(element("zoned").text == "Mar 15, 2024 at 15:20")
    expect(element("hour").text == "13")
    expect(element("fixed").text == "2024-03-15T13:20:30+03:00")
    expect(element("mixed").text == "false5")
}}
test "library" {{
    expect(element("library").text == "7,654,321")
    expect(element("clock").text == "{clock}")
    expect(element("offset").text == "-7200")
    expect(element("day").text == "1710468000")
}}
test "expression" {{
    expect(formatNumber(1234.5, 1) == "1,234.5")
    expect(formatDate(1710498030, "HH:mm") == "13:20")
}}
test "old calendar" {{
    expect(formatDate(-62016235200, "dMMMM", "en_US", "UTC") == "October 15")
    expect(dateParts(-12219292801, "UTC").day == 4)
    expect(dateParts(-12219292800, "UTC").day == 15)
    expect(dateParts(-12219292800, "UTC").dayOfYear == 278)
}}
"#
        )
    };
    for (document, clock, date, time) in [
        (
            "en_US",
            "en_GB",
            "Mar 15, 2024 at 1:20\u{202f}PM",
            "15 Mar 2024 at 08:20",
        ),
        (
            "en-GB",
            "en_US",
            "15 Mar 2024 at 13:20",
            "Mar 15, 2024 at 8:20\u{202f}AM",
        ),
    ] {
        let settings = [
            ("LOOM_LOCALE", document),
            ("LOOM_CLOCK_LOCALE", clock),
            ("LOOM_TIMEZONE", "GMT+3"),
            ("TZ", "GMT-2"),
        ];
        let output = shown(&folder, PAGE, &test(date, time), &settings);
        assert_eq!(output.trim(), "4 passed, 0 failed");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn large_integers_keep_every_digit_and_respect_the_limit() {
    let folder = folder("large-integers");
    let page = r#"import format
VStack {
    Text(format.number(9007199254740993)).id("odd")
    Text(format.number(-9007199254740993)).id("negative")
    Text(format.number(999999999999999999)).id("large")
    Text(format.number(9007199254740992)).id("power53")
    Text(format.number(576460752303423488)).id("power59")
    Text(format.number(-576460752303423488)).id("negative-power59")
    Text(format.number(1000000000000000000) ?? "nil").id("limit")
    Text(format.number(-1000000000000000000) ?? "nil").id("negative-limit")
    Text(format.number(9223372036854775807) ?? "nil").id("max-int")
    Text(format.number(-9223372036854775808) ?? "nil").id("min-int")
    Text(format.number(1234)).id("small")
    Text(format.number(1234.0)).id("small-double")
}
"#;
    let test = r#"test "numbers" {
    expect(element("odd").text == "9,007,199,254,740,993")
    expect(element("negative").text == "-9,007,199,254,740,993")
    expect(element("large").text == "999,999,999,999,999,999")
    expect(element("power53").text == "9,007,199,254,740,992")
    expect(element("power59").text == "576,460,752,303,423,488")
    expect(element("negative-power59").text == "-576,460,752,303,423,488")
    expect(element("limit").text == "nil")
    expect(element("negative-limit").text == "nil")
    expect(element("max-int").text == "nil")
    expect(element("min-int").text == "nil")
    expect(element("small").text == "1,234")
    expect(element("small").text == element("small-double").text)
}
"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "en_US")]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[test]
fn runtime_dates_match_foundation_at_millisecond_boundaries() {
    let folder = folder("date-boundaries");
    let page = r#"state times = [0.0005, -0.0015, 0.00000001, 16847999.9995, 1710498030]
VStack {
    Text(dateFormat(["seconds": times[0]])).id("after")
    Text(dateFormat(["seconds": times[1]])).id("before")
    Text(dateFormat(["seconds": times[2]])).id("epoch")
    Text(dateFormat(["seconds": times[3]], "UTC")).id("midnight")
    Text(formatDatePattern(times[3], "dd MMMM yyyy", "en", "UTC", "current")).id("day")
    Text(dateFormat(["seconds": times[4]], "GMT+3")).id("zoned")
}
"#;
    let test = r#"test "dates" {
    expect(element("after").text == "1970-01-01T00:00:00.000Z")
    expect(element("before").text == "1969-12-31T23:59:59.998Z")
    expect(element("epoch").text == "1970-01-01T00:00:00Z")
    expect(element("midnight").text == "1970-07-15T00:00:00.000Z")
    expect(element("day").text == "15 July 1970")
    expect(element("zoned").text == "2024-03-15T13:20:30+03:00")
}
"#;
    let output = shown(&folder, page, test, &[]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[test]
fn library_dates_follow_a_non_english_clock_locale() {
    let folder = folder("library-non-english");
    let page = r#"import format
VStack {
    Text(format.time(1710498030)).id("time")
    Text(format.dateTime(1710498030)).id("date")
}
"#;
    let test = r#"test "library" {
    expect(element("time").text == "10:20")
    expect(element("date").text == "15.03.2024, 10:20")
}
"#;
    let output = shown(
        &folder,
        page,
        test,
        &[("LOOM_CLOCK_LOCALE", "de_DE"), ("TZ", "UTC")],
    );
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[cfg(windows)]
#[test]
fn a_page_shows_the_time_of_the_computer() {
    let directory = loom_tools::windows_system_directory().unwrap();
    assert!(directory.is_absolute());
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let local =
        format!(r"[DateTimeOffset]::FromUnixTimeSeconds({now}).ToLocalTime().ToString('HH\:mm')");
    let answer = Command::new(directory.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &local])
        .output()
        .unwrap();
    assert!(answer.status.success());
    let shown_time = String::from_utf8(answer.stdout).unwrap();
    let shown_time = shown_time.trim();

    let folder = folder("computer");
    let page = format!(
        "import format\nVStack {{ Text(format.time({now})).id(\"library\"); Text(formatDate({now}, \"HH:mm\")).id(\"builtin\") }}\n"
    );
    let test = format!(
        r#"test "computer" {{
    expect(element("library").text == "{shown_time}")
    expect(element("builtin").text == "{shown_time}")
}}
"#
    );
    let output = shown(&folder, &page, &test, &[("LOOM_CLOCK_LOCALE", "en_GB")]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed");
}

#[test]
fn languages_countries_scripts_and_currencies_have_their_english_names() {
    let folder = folder("names");
    let page = r#"import format
VStack {
    Text(format.languageName("de") + ", " + format.regionName("lc")).id("system")
    Text(format.regionName("LC", "en_GB") + ", " + format.scriptName("Cyrl", "en")).id("named")
    Text(str(format.regionName("XX1") == nil)).id("unknown")
}
"#;
    let test = r#"test "names" {
    expect(element("system").text == "German, St. Lucia")
    expect(element("named").text == "St Lucia, Cyrillic")
    expect(element("unknown").text == "true")
    expect(currencyName("rub") == "Russian Ruble" && currencyName("RUB", "en_GB") == "Russian Rouble")
    expect(currencyName("ton") == "TON" && currencyName("US") == nil)
}
"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "en_US")]);
    assert_eq!(output.trim(), "1 passed, 0 failed");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn date_templates_follow_the_requested_script_region_and_clock() {
    let dir = folder("date-regions");
    let test = r#"test "calendar" {
    expect(datePattern("yMd", "en") == "M/d/y")
    expect(datePattern("yMd", "en_CA") == "y-MM-dd")
    expect(datePattern("yMd", "zh-hans") == "y/M/d")
    expect(datePattern("yMd", "zh-hans-raw") == "M/d/y")
    expect(formatDatePattern(0, datePattern("dMMMMyyyy", "zh-hans"), "zh-hans-raw", "UTC", "current") == "1970年1月1日")
    expect(formatDatePattern(0, "e", "zh-hans-raw", "UTC", "current") == "4")
    expect(formatDate(1699963200, "medium", "fr", "UTC") == "14 nov. 2023")
}
test "clock" {
    expect(datePattern("Hm", "ko_KR") == "HH:mm")
    expect(datePattern("Hms", "ko_KR") == "H시 m분 s초")
    expect(datePattern("HHmmss", "ko_KR") == "HH:mm:ss")
    expect(datePattern("jj", "ko_KR") == "aaaa h시")
    expect(datePattern("jjm", "ko_KR") == "a h:mm")
    expect(shortTime(9, 5, "zh_CN") == "09:05")
    expect(shortTime(13, 5, "ko_KR") == "오후 1:05")
    expect(shortTime(13, 5, "en_CA") == "1:05 PM")
}"#;
    let output = shown(&dir, "Text(\"date\")", test, &[]);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(output.trim(), "2 passed, 0 failed");
}

#[test]
fn file_sizes_and_relative_dates_follow_named_locales() {
    let folder = folder("locale-file-relative");
    for (locale, bytes, size, one_byte, past, future, one_past) in [
        ("ru_RU", "1500", "1,5 кБ", "1 байт", "2 часа назад", "через 2 часа", "1 час назад"),
        ("de_DE", "2500000", "2,5 MB", "1\u{a0}Byte", "vor 2 Stunden", "in 2 Stunden", "vor 1 Stunde"),
        ("fr_FR", "1500000", "1,5\u{202f}Mo", "1\u{a0}octet", "il y a 2 heures", "dans 2 heures", "il y a 1 heure"),
        ("ja_JP", "1500", "1.5 kB", "1バイト", "2 時間前", "2 時間後", "1 時間前"),
    ] {
        let page = format!(
            r#"import format
VStack {{
    Text(formatFileSize({bytes})).id("size")
    Text(formatFileSize(1)).id("oneByte")
    Text(relativeDate(1699992800, 1700000000)).id("past")
    Text(relativeDate(1700007200, 1700000000)).id("future")
    Text(relativeDate(1699996400, 1700000000)).id("onePast")
}}
"#
        );
        let test = format!(
            r#"test "locale" {{
    expect(element("size").text == "{size}")
    expect(element("oneByte").text == "{one_byte}")
    expect(element("past").text == "{past}")
    expect(element("future").text == "{future}")
    expect(element("onePast").text == "{one_past}")
}}
"#
        );
        let output = shown(&folder, &page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn file_sizes_and_relative_dates_refuse_an_unknown_locale() {
    let folder = folder("locale-file-relative-refused");
    let page = r#"import format
VStack {
    Text(formatFileSize(1500)).id("size")
    Text(relativeDate(1699992800, 1700000000)).id("relative")
}
"#;
    let test = r#"test "locale" {
    expect(element("size").text == "1.5 kB")
    expect(element("relative").text == "2 hours ago")
}
"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "de_CH")]);
    assert!(output.starts_with("0 passed, 1 failed"), "{output}");
    assert!(output.contains("Unsupported(\"locale formatter\")"), "{output}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_clock_of_the_library_follows_the_language_of_the_system() {
    let folder = folder("language-clock");
    let page = r#"import format
Text(format.time(1710498030)).id("time")
Text(format.dateTime(1710498030)).id("date")
"#;
    for (system, date) in [
        ("de_DE.UTF-8", "15.03.2024, 10:20"),
        ("ru_RU.UTF-8", "15 марта 2024\u{202f}г., 10:20"),
    ] {
        let test = format!(
            r#"test "clock" {{
    expect(element("time").text == "10:20")
    expect(element("date").text == "{date}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LC_ALL", system), ("TZ", "UTC")]);
        assert_eq!(output.trim(), "1 passed, 0 failed");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_language_without_rules_is_refused_and_a_script_still_answers() {
    let folder = folder("refused-formats");
    let settings = [("LOOM_LOCALE", "de_CH"), ("LOOM_TIMEZONE", "UTC")];
    let page = "Text(formatNumber(1234.5)).id(\"number\")\n";
    let test = "test \"number\" { expect(element(\"number\").text == \"1.234,5\") }\n";
    let output = shown(&folder, page, test, &settings);
    assert!(output.starts_with("0 passed, 1 failed"), "{output}");
    assert!(
        output.contains("Unsupported(\"locale formatter\")"),
        "{output}"
    );
    fs::write(
        folder.join("page.mock.json"),
        r#"{"libraries":{"format.number":"scripted"}}"#,
    )
    .unwrap();
    let page = "import format\nText(format.number(5)).id(\"number\")\n";
    let test = "test \"number\" { expect(element(\"number\").text == \"scripted\") }\n";
    let output = shown(&folder, page, test, &settings);
    assert_eq!(output.trim(), "1 passed, 0 failed");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn compact_numbers_match_telegram_counters() {
    let folder = folder("compact-counters");
    let cases = [
        (-1_000_000_i64, "-1M"), (-15_300, "-15.3K"), (-1234, "-1.2K"), (-999, "-999"),
        (-12, "-12"), (0, "0"), (999, "999"), (1000, "1K"), (1049, "1K"), (1099, "1K"),
        (1100, "1.1K"), (1234, "1.2K"), (9999, "9.9K"), (10_000, "10K"), (15_300, "15.3K"),
        (99_999, "99.9K"), (100_000, "100K"), (999_999, "999.9K"), (1_000_000, "1M"),
        (1_250_000, "1.2M"), (123_456_789, "123.4M"), (1_000_000_000, "1B"),
        (4_200_000_000_000, "4.2T"), (999_999_999_999_999, "999.9T"),
    ];
    let numbers = cases.map(|(value, _)| value.to_string()).join(", ");
    let page = format!(r#"state counters = []
        on run {{ counters = map([{numbers}], n => formatCompactNumber(n)) }}
        Text("")"#);
    for (locale, decimal) in [("en_US", "."), ("de_DE", ",")] {
        let expected = cases.map(|(_, text)| text.replace('.', decimal));
        let test = format!(r#"test "counters" {{ handle("run"); expect(counters == {expected:?}) }}"#);
        let output = shown(&folder, &page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    let page = r#"state values = []
        on run { values = [formatCompactNumber(1234, "de_DE"), formatCompactNumber(1250.0),
            formatCompactNumber(1000000000000000), formatCompactNumber(-1000000000000000),
            formatCompactNumber(1.5), formatCompactNumber("12")] }
        Text("")"#;
    let test = r#"test "inputs" { handle("run"); expect(values == ["1,2K", "1.2K", nil, nil, nil, nil]) }"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "en_US")]);
    assert_eq!(output.trim(), "1 passed, 0 failed");
    let error = shown(&folder, "Text(str(formatCompactNumber()))", test, &[]);
    assert!(error.contains("formatCompactNumber takes an integer"), "{error}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn compact_numbers_and_percents_follow_non_english_locales() {
    let folder = folder("locale-numbers");
    let page = r#"import format
VStack {
    Text(formatCompactNumber(1234)).id("compact")
    Text(formatPercent(0.5)).id("percent")
    Text(formatCompactNumber(1234, "fr")).id("explicitCompact")
    Text(formatPercent(0.5, 0, "fr")).id("explicitPercent")
}
"#;
    for (locale, compact, percent) in [
        ("ru_RU", "1,2K", "50\u{a0}%"),
        ("fr_FR", "1,2K", "50\u{a0}%"),
        ("hu_HU", "1,2K", "50%"),
        ("ja_JP", "1.2K", "50%"),
        ("ko_KR", "1.2K", "50%"),
        ("zh_CN", "1.2K", "50%"),
    ] {
        let explicit_percent = "50\u{a0}%";
        let test = format!(
            r#"test "numbers" {{
    expect(element("compact").text == "{compact}")
    expect(element("percent").text == "{percent}")
    expect(element("explicitCompact").text == "1,2K")
    expect(element("explicitPercent").text == "{explicit_percent}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn durations_follow_non_english_locales() {
    let folder = folder("locale-durations");
    let page = r#"import format
VStack {
    Text(formatDuration(65, "full")).id("full")
    Text(formatDuration(3690)).id("short")
}
"#;
    for (locale, full, short) in [
        ("ru_RU", "1 минута 5 секунд", "1 ч 2 мин"),
        ("de_DE", "1 Minute, 5 Sekunden", "1h 2min"),
        ("fr_FR", "1 minute et 5\u{a0}secondes", "1h 2min"),
        ("ja_JP", "1 分 5 秒", "1時間2分"),
        ("es_ES", "1 minuto y 5 segundos", "1 h 2 min"),
    ] {
        let test = format!(
            r#"test "duration" {{
    expect(element("full").text == "{full}")
    expect(element("short").text == "{short}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn colors_have_the_roots_of_their_lightness_and_hue() {
    let folder = folder("roots");
    let page = r#"state color = [1, 0.5, 0.25]
state other = nil
func lch(color) = oklch(color)
func near(a, b) = abs(a - b) < 0.0001
Text(str(lch(color)[0])).id("light")
"#;
    let test = r#"test "color" {
    expect(near(lch(color)[0], 0.7341) && near(lch(color)[1], 0.1731) && near(lch(color)[2], 0.7841))
    expect(element("light").text == str(lch(color)[0]))
    set(color: [1, 1, 1])
    expect(near(lch(color)[0], 1) && near(lch(color)[1], 0))
    set(color: [0, 0, 0])
    expect(lch(color)[0] == 0 && lch(color)[1] == 0)
}
test "no color" {
    expect(lch(other) == nil && lch("red") == nil && lch([1, 2]) == nil && lch([1, 2, "a"]) == nil)
}
"#;
    let output = shown(&folder, page, test, &[("LC_ALL", "C")]);
    fs::remove_dir_all(folder).unwrap();
    assert!(output.contains("2 passed, 0 failed"), "{output}");
}

#[test]
fn right_to_left_numbers_keep_their_digits_and_direction_marks() {
    let folder = folder("locale-rtl-numbers");
    let page = r#"import format
VStack {
    Text(formatNumber(-1234.5)).id("number")
    Text(formatPercent(-0.12)).id("percent")
    Text(formatUnits(12345, 1)).id("units")
}
"#;
    for (locale, number, percent, units) in [
        ("ar_EG", "\u{61c}-١٬٢٣٤٫٥", "\u{61c}-١٢٪\u{61c}", "1٬234٫5"),
        ("fa-IR", "\u{200e}−۱٬۲۳۴٫۵", "\u{200e}−۱۲٪", "1٬234٫5"),
        ("he_IL.UTF-8", "\u{200e}-1,234.5", "\u{200e}-12%", "1,234.5"),
        (
            "ar",
            "\u{200e}-1,234.5",
            "\u{200e}-12\u{200e}%\u{200e}",
            "1,234.5",
        ),
    ] {
        let test = format!(
            r#"test "numbers" {{
    expect(element("number").text == "{number}")
    expect(element("percent").text == "{percent}")
    expect(element("units").text == "{units}")
}}
"#
        );
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn file_size_rounding_changes_the_unit_and_keeps_local_plurals() {
    let folder = folder("size-thresholds");
    for (locale, sizes, expected) in [
        ("en_US", "0,1,512,512.5,999.96,999949,999960,999999,999960000,999960000000000,1000000000000000000,12340000000000000000",
         &["0 bytes", "1 byte", "512 bytes", "512.5 bytes", "1 kB", "999.9 kB", "1 MB", "1 MB", "1 GB", "1 PB", "1,000 PB", "12,340 PB"][..]),
        ("ru_RU", "2,102,512,1500,3400000000", &["2 байта", "102 байта", "512 байт", "1,5 кБ", "3,4 ГБ"]),
        ("de_DE", "2500000", &["2,5 MB"]),
        ("fr_FR", "1500000", &["1,5\u{202f}Mo"]),
    ] {
        let page = format!(r#"state out = []
            on run {{ out = map([{sizes}], n => formatFileSize(n)) }}
            Text("")"#);
        let test = format!(r#"test "sizes" {{ handle("run"); expect(out == [{}]) }}"#,
            expected.iter().map(|s| format!(r#""{s}""#)).collect::<Vec<_>>().join(", "));
        let output = shown(&folder, &page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn relative_dates_use_calendar_boundaries_in_both_directions() {
    let folder = folder("relative-boundaries");
    for (locale, cases) in [
        ("en_US", &[
            (0, "in 0 seconds", "in 0 seconds"), (1, "1 second ago", "in 1 second"),
            (119, "1 minute ago", "in 1 minute"), (3600, "1 hour ago", "in 1 hour"),
            (7199, "1 hour ago", "in 1 hour"), (86400, "1 day ago", "in 1 day"),
            (172799, "1 day ago", "in 1 day"), (604800, "1 week ago", "in 1 week"),
            (2592000, "4 weeks ago", "in 1 month"), (31536000, "1 year ago", "in 11 months"),
        ][..]),
        ("ru_RU", &[(7200, "2 часа назад", "через 2 часа")]),
        ("de_DE", &[(259200, "vor 3 Tagen", "in 3 Tagen")]),
    ] {
        let offsets = cases.iter().flat_map(|&(n, _, _)| [-n, n]).collect::<Vec<_>>();
        let expected = cases.iter().flat_map(|&(_, past, future)| [past, future]).collect::<Vec<_>>();
        let page = format!(r#"state out = []
            on run {{ out = map({offsets:?}, n => relativeDate(1700000000 + n, 1700000000)) }}
            Text("")"#);
        let test = format!(r#"test "dates" {{ handle("run"); expect(out == {expected:?}) }}"#);
        let output = shown(&folder, &page, &test, &[("LOOM_LOCALE", locale), ("LOOM_TIMEZONE", "UTC")]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn date_parts_and_iso_round_trips_use_local_time() {
    let folder = folder("iso-parts");
    let page = r#"state parts = nil
        state local = nil
        state iso = []
        state days = []
        on run {
            parts = dateParts(1710498030)
            local = dateParts(1710498030, "America/New_York")
            let date = dateParse("2024-03-15T10:20:30Z")
            iso = [dateFormat(date), dateFormat(dateParse("2024-03-15T10:20:30.25Z")),
                dateFormat(date, "Asia/Tokyo"), dateFormat(dateParse("2024-03-15T10:20:30.5Z"), "America/New_York"),
                dateFormat(date, "No/SuchZone"), dateParse("2024-02-30T00:00:00Z")]
            days = [dateDayRange(date, "UTC"), dateParts(1704067199, "UTC").dayOfYear,
                dateParts(1704067200, "UTC").year, dateParts(nil), dateParts(1, "No/SuchZone")]
        }
        Text("")"#;
    for (zone, hour, offset) in [("UTC", 10, 0), ("Asia/Tokyo", 19, 32400)] {
        let test = format!(r#"test "dates" {{
            handle("run")
            expect(parts.year == 2024 && parts.month == 3 && parts.day == 15 && parts.weekday == 6 && parts.dayOfYear == 75)
            expect(parts.hour == {hour} && parts.minute == 20 && parts.second == 30 && parts.tzOffset == {offset})
            expect(local.hour == 6 && local.tzOffset == -14400)
            expect(iso == ["2024-03-15T10:20:30Z", "2024-03-15T10:20:30.250Z", "2024-03-15T19:20:30+09:00", "2024-03-15T06:20:30.500-04:00", nil, nil])
            expect(days == [[["seconds": 1710460800.0], ["seconds": 1710547200.0]], 365, 2024, nil, nil])
        }}"#);
        let output = shown(&folder, page, &test, &[("LOOM_TIMEZONE", zone)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{zone}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn unit_amounts_keep_integer_precision_and_local_separators() {
    let folder = folder("unit-amounts");
    let page = r#"state out = []
        on run { out = map([parseInt("1234567890123456789"), 1234567890, 1234567890000], n => formatUnits(n, 9, 2)) }
        Text("")"#;
    for (locale, expected) in [
        ("en_US", ["1,234,567,890.12", "1.23", "1,234.56"]),
        ("de", ["1.234.567.890,12", "1,23", "1.234,56"]),
    ] {
        let test = format!(r#"test "units" {{ handle("run"); expect(out == {expected:?}) }}"#);
        let output = shown(&folder, page, &test, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn fixed_zone_offsets_stop_before_fifteen_hours() {
    let folder = folder("fixed-offsets");
    let page = r#"state clocks = []
        state rejected = []
        on run {
            clocks = map(["GMT+0300", "GMT-0330", "GMT+1400", "GMT-1400", "GMT+1459"],
                zone => formatDatePattern(1704067200, "HH:mm", "en_US", zone))
            rejected = map(["GMT+1500", "GMT-1500", "GMT+1800", "GMT-1800"],
                zone => [formatDatePattern(0, "HH:mm", "en_US", zone), formatDate(0, "medium", "en_US", zone),
                    dateFormat(["seconds": 0], zone), dateParts(0, zone)])
        }
        Text("")"#;
    let test = r#"test "offsets" {
        handle("run")
        expect(clocks == ["03:00", "20:30", "14:00", "10:00", "14:59"])
        expect(rejected == [[nil, nil, nil, nil], [nil, nil, nil, nil], [nil, nil, nil, nil], [nil, nil, nil, nil]])
    }"#;
    let output = shown(&folder, page, test, &[]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed", "{output}");
}

#[test]
fn named_zones_keep_fractional_offsets_dates_and_summer_time() {
    let folder = folder("named-offsets");
    for (zone, clock, offset) in [
        ("Asia/Kolkata", "05:30", "+05:30"), ("Asia/Kathmandu", "05:45", "+05:45"),
        ("Asia/Samarkand", "05:00", "+05:00"), ("Asia/Ho_Chi_Minh", "07:00", "+07:00"),
        ("Australia/Melbourne", "11:00", "+11:00"), ("Europe/Kyiv", "02:00", "+02:00"),
        ("America/Detroit", "19:00", "-05:00"), ("America/Argentina/Buenos_Aires", "21:00", "-03:00"),
    ] {
        let (day, medium) = if offset.starts_with('-') { ("2023-12-31", "Dec 31, 2023") } else { ("2024-01-01", "Jan 1, 2024") };
        let page = format!(r#"state out = []
            on run {{
                let t = 1704067200
                let z = "{zone}"
                out = [formatDatePattern(t, "HH:mm"), formatDatePattern(t, "HH:mm", "en_US", z),
                    formatDate(t, "Hmm", "en_GB", z), formatDate(t, ["pattern": "yyyy-MM-dd"], "en_US", z),
                    formatDate(t, "medium", "en_US", z), dateFormat(["seconds": t], z)]
            }}
            Text("")"#);
        let test = format!(r#"test "zone" {{
            handle("run")
            expect(out == ["{clock}", "{clock}", "{clock}", "{day}", "{medium}", "{day}T{clock}:00{offset}"])
        }}"#);
        let output = shown(&folder, &page, &test, &[("LOOM_TIMEZONE", zone), ("LOOM_LOCALE", "en_US")]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{zone}: {output}");
    }
    let test = r#"test "summer time" {
        expect(formatDatePattern(1704067200, "HH:mm", "en_US", "America/New_York") == "19:00")
        expect(formatDatePattern(1719792000, "HH:mm", "en_US", "America/New_York") == "20:00")
        expect(formatDatePattern(1719792000, "HH:mm", "en_US", "America/Detroit") == "20:00")
    }"#;
    let output = shown(&folder, "Rect()", test, &[]);
    assert_eq!(output.trim(), "1 passed, 0 failed", "{output}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn number_and_currency_keep_odd_integers_above_two_to_the_53rd() {
    let folder = folder("odd-integer");
    let page = r#"state n = 0
        state out = []
        on run { n = 9007199254740993; out = [formatNumber(n), formatCurrency(n, "USD")] }
        Text("")"#;
    let test = r#"test "integer" {
        handle("run")
        expect(out == ["9,007,199,254,740,993", "$9,007,199,254,740,993.00"])
    }"#;
    let output = shown(&folder, page, test, &[("LOOM_LOCALE", "en_US")]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed", "{output}");
}

#[test]
fn instant_shape_and_day_lengths_follow_the_local_clock() {
    let folder = folder("local-days");
    let page = r#"state dates = []
        state lengths = []
        func hours(span) = (span[1].seconds - span[0].seconds) / 3600
        on run {
            dates = map([["seconds": 100], ["seconds": 100.5], ["seconds": "100"], ["seconds": 100, "extra": 1],
                ["seconds": -62135596801.0], ["seconds": 253402300800.999]], d => dateFormat(d))
            lengths = [hours(dateDayRange(["seconds": 1710072000], "America/New_York")), hours(dateDayRange(["seconds": 1730635200], "America/New_York")), hours(dateDayRange(["seconds": 1710498030], "UTC"))]
        }
        Text("")"#;
    let test = r#"test "dates" {
        handle("run")
        expect(dates == ["1970-01-01T00:01:40Z", "1970-01-01T00:01:40.500Z", nil, nil, nil, nil])
        expect(lengths == [23.0, 25.0, 24.0])
    }"#;
    let output = shown(&folder, page, test, &[("LOOM_TIMEZONE", "UTC")]);
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(output.trim(), "1 passed, 0 failed", "{output}");
}

#[test]
fn decimal_precision_is_bounded_and_currency_codes_are_checked() {
    let folder = folder("decimal-arguments");
    let page = r#"state rounded = []
        state values = []
        state money = []
        on run {
            rounded = map([0, 2, -5], n => formatNumber(1234.5678, n))
            values = [formatNumber(1234567), formatNumber(1234.5678), formatNumber(0.12345678901234, 20),
                formatNumber(0 / 0), formatNumber(1 / 0), formatNumber("123"), formatNumber("abc")]
            money = map(["usd", "US", "USDD", "123"], code => formatCurrency(10, code))
        }
        Text("")"#;
    let test = r#"test "decimals" {
        handle("run")
        expect(rounded == ["1,235", "1,234.57", "1,235"])
        expect(values == ["1,234,567", "1,234.568", "0.123456789012", nil, nil, "123", nil])
        expect(money == [nil, nil, nil, nil] && formatCurrency(10) == nil)
    }"#;
    for (locale, scenario) in [("en_US", test), ("de_DE", r#"test "decimal comma" { expect(formatNumber(-42.5, 1) == "-42,5") }"#)] {
        let output = shown(&folder, page, scenario, &[("LOOM_LOCALE", locale)]);
        assert_eq!(output.trim(), "1 passed, 0 failed", "{locale}: {output}");
    }
    fs::remove_dir_all(folder).unwrap();
}
