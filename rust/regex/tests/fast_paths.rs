#![forbid(unsafe_code)]

use loom_regex::{Cache, Filter, evaluation_cost, extract, find_all};

#[test]
fn bounded_and_open_runs_keep_scalar_captures() {
    let input = "AЖα:Жb!";
    for (group, value) in [input, "AЖα", "Жb"].into_iter().enumerate() {
        assert_eq!(extract(input, r"^(\p{L}{2,3}):(\p{L}+)!$", group as i64), Some(value));
    }
    assert_eq!(find_all("Жαβ! foo! AЖ2 ab3", r"\p{L}+[0-9]", 32, 0), Some(vec!["AЖ2", "ab3"]));
    assert_eq!(find_all("aaaa! Жab1 xyz2", "[a-z]+[0-9]", 32, 0), Some(vec!["ab1", "xyz2"]));
}

#[test]
fn ascii_bitsets_and_long_patterns() {
    let cache = Cache::default();
    let url = r"https?://[A-Za-z0-9._~:/?#\[\]@!$&'()*+,;=%-]+";
    let plain = "plain chat message without links 42 ".repeat(30);
    assert_eq!(cache.matches(&plain, url), Some(false));
    assert_eq!(cache.matches(&format!("{plain}https://example.com/a?b=1#c"), url), Some(true));
    assert_eq!(cache.matches(&format!("{plain}http://t.me/loom"), url), Some(true));
    let long_pattern = format!("{}{}", "a?".repeat(36), "a".repeat(36));
    assert_eq!(cache.matches(&"a".repeat(36), &long_pattern), Some(true));
    assert_eq!(cache.matches(&"a".repeat(35), &long_pattern), Some(false));
}

#[test]
fn email_validation_matches_the_whole_address() {
    let cache = Cache::default();
    let pattern = r"^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.([A-Za-z]{2,})$";
    let matches = |text| cache.extract(text, pattern, 1).is_some_and(|suffix| suffix.len() <= 64);
    for valid in ["mail@example.com", "First.Last+tag@sub.example-domain.com", "A-Z0-9._%+-@example.io"] {
        assert!(matches(valid), "{valid}");
    }
    for invalid in ["", "example.com", "mail@", "@example.com", "x mail@example.com", "mail@example.com x", "mail@example.com,", "mail@example.com\n"] {
        assert!(!matches(invalid), "{invalid:?}");
    }
}

#[test]
fn email_groups_and_mention_limits() {
    let cache = Cache::default();
    let email = r"([A-Za-z0-9._%+-]+)@([A-Za-z0-9.-]+\.[A-Za-z]{2,})";
    let text = "contact support.team_01@telegram-loom.org for release notes";
    assert_eq!(cache.extract(text, email, 0), Some("support.team_01@telegram-loom.org"));
    assert_eq!(cache.extract(text, email, 1), Some("support.team_01"));
    assert_eq!(cache.extract(text, email, 2), Some("telegram-loom.org"));
    assert_eq!(cache.extract(text, email, 3), None);
    assert_eq!(cache.extract("no at sign anywhere in this string", email, 1), None);
    assert_eq!(cache.extract("@missing-local.org and local@nodot", email, 1), None);

    let mention = "@[A-Za-z0-9_]{3,8}";
    let mentions = "@ab @abc @abcdefgh @abcdefghi x@valid123 @ok_1";
    assert_eq!(
        cache.find_all(mentions, mention, 32, 0),
        Some(vec!["@abc", "@abcdefgh", "@abcdefgh", "@valid123", "@ok_1"])
    );
    assert_eq!(cache.find_all(mentions, mention, 2, 0), Some(vec!["@abc", "@abcdefgh"]));
    assert_eq!(cache.find_all(mentions, mention, 1, 0), Some(vec!["@abc"]));
    assert_eq!(cache.find_all("no mentions", mention, 8, 0), Some(vec![]));
}

#[test]
fn literal_prefix_alternatives_and_word_boundaries() {
    let cache = Cache::default();
    let tme = format!("{}t.me/telegram_dev and t.me/loom_1", "updates ".repeat(20));
    assert_eq!(cache.find_all(&tme, r"t\.me/[A-Za-z0-9_]+", 8, 0), Some(vec!["t.me/telegram_dev", "t.me/loom_1"]));
    let alt = "(alpha|beta|gamma|delta|epsilon)[0-9]{2,4}";
    assert_eq!(cache.matches(&"lorem ipsum ".repeat(25), alt), Some(false));
    assert_eq!(cache.matches("prefix gamma42 suffix", alt), Some(true));
    assert_eq!(cache.matches("prefix gamma4 suffix", alt), Some(false));
    let word = r"\b(telegram|loom|swift)\b";
    assert_eq!(cache.matches("telegraph looming swifter", word), Some(false));
    assert_eq!(cache.matches("telegraph loom! swifter", word), Some(true));
    assert_eq!(cache.matches("слово loom слово", word), Some(true));
    assert_eq!(cache.matches("аloomб", word), Some(true));
    assert_eq!(cache.matches("aloomb", r"\B(loom)\B"), Some(true));
    assert_eq!(cache.matches("loom", r"\B(loom)\B"), Some(false));
}

#[test]
fn version_numbers_and_whole_input_filters() {
    let cache = Cache::default();
    let semver = r"^[0-9]+\.[0-9]+\.[0-9]+$";
    assert_eq!(cache.matches("12.34.567", semver), Some(true));
    assert_eq!(cache.matches("12.34.567\n", semver), Some(false));
    assert_eq!(cache.matches("v12.34.567", semver), Some(false));
    assert_eq!(cache.matches("12.34.a", semver), Some(false));
    assert_eq!(cache.matches("", "^$"), Some(true));
    assert_eq!(cache.matches("a", "^$"), Some(false));
    let digits = Filter::new("[0-9]+").unwrap();
    assert!(digits.matches("123456") && digits.matches("") && !digits.matches("123a56") && !digits.matches("12\n34"));
}

#[test]
fn hashtags_and_counted_cyrillic_runs() {
    let cache = Cache::default();
    let tags = "Привет #телеграм и #loom_2026 🚀 #cafe\u{0301} #ok";
    assert_eq!(cache.find_all(tags, r"#[\p{L}\p{N}_]+", 16, 0), Some(vec!["#телеграм", "#loom_2026", "#cafe", "#ok"]));
    assert_eq!(
        cache.find_all(tags, r"#[\p{L}\p{M}\p{N}_]+", 16, 0),
        Some(vec!["#телеграм", "#loom_2026", "#cafe\u{0301}", "#ok"])
    );
    let cyr = "привет-123 тест-45 мир-9 я-99 длинноеслово-12";
    assert_eq!(
        cache.find_all(cyr, "[а-яА-Я]{3,8}-[0-9]{2,4}", 16, 0),
        Some(vec!["привет-123", "тест-45", "ноеслово-12"])
    );
    assert_eq!(cache.matches("😀a😀b", "😀[ab]"), Some(true));
}

#[test]
fn nullable_matches_and_work_limits() {
    let cache = Cache::default();
    assert_eq!(cache.matches("aaaa", "(a*)*"), Some(true));
    assert_eq!(cache.find_all("ab", "a*", 8, 0), Some(vec!["a", "", ""]));
    assert_eq!(cache.matches("aaab", "(a+)+b"), Some(true));
    assert_eq!(cache.matches(&"a".repeat(4097), "a"), None);
    assert_eq!(cache.matches(&"a".repeat(4096), "a"), Some(true));
    assert_eq!(cache.matches("abc", &"a".repeat(129)), None);
    assert_eq!(evaluation_cost(4097, "a"), 0);
    assert_eq!(evaluation_cost(4096, "a{64}"), 0);
    assert!(evaluation_cost(10, "a{1,3}") > 0);
}

#[test]
fn nullable_bridges_and_adversarial_inputs() {
    let cache = Cache::default();
    for (text, pattern) in [
        ("123", r"^\d+\.?\d+$"),
        ("aa", "a+b?a"),
        ("aa", "^a+b*a$"),
        ("hello", r"^\w+-?\w+$"),
        ("helloworld", r"^[a-z]+\s*[a-z]+$"),
    ] {
        assert_eq!(cache.matches(text, pattern), Some(true), "{pattern}");
    }
    assert_eq!(cache.extract("ab", "([a-z]+),?([a-z]+)", 1), Some("a"));
    assert_eq!(cache.extract("ab", "([a-z]+),?([a-z]+)", 2), Some("b"));
    assert_eq!(cache.extract("a", "(^)a", 1), Some(""));
    assert_eq!(cache.extract("a", "a($)", 1), Some(""));
    let long_a = "a".repeat(4096);
    for pattern in ["a+a+b", "a*a+b", "^a+a+b", "[a-z]+[0-9]", "a[a-z]+[0-9]"] {
        assert_eq!(cache.matches(&long_a, pattern), Some(false), "{pattern}");
    }
    assert_eq!(cache.matches(&"ab".repeat(2048), "ab[a-z]+[0-9]"), Some(false));
}

#[test]
fn repeated_unicode_captures_after_a_failed_run() {
    let repeated = "яя!яяя7";
    assert_eq!(extract(repeated, "(я+)[0-9]", 1), Some("яяя"));
    assert_eq!(extract(repeated, "(я{1,2})[0-9]", 1), Some("яя"));
    assert_eq!(extract(repeated, "(я?)[0-9]", 1), Some("я"));
    assert_eq!(extract("яяя", "^(я+)я$", 1), Some("яя"));
    assert_eq!(extract("яяя", "^(я+)b?я$", 1), Some("яя"));
}
