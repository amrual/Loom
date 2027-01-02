use loom_text_tools::{LinkKinds, may_hold_links, text_links};
use std::ops::Range;

const NONE: LinkKinds = LinkKinds { mentions: false, hashtags: false, commands: false, has_dots_in_mentions: false };
const TAGS: LinkKinds = LinkKinds { mentions: true, hashtags: true, commands: true, ..NONE };

fn found(text: &str, kinds: LinkKinds) -> Vec<Range<usize>> {
    if may_hold_links(text.as_bytes(), kinds) { text_links(text, None, kinds) } else { Vec::new() }
}

fn cut(text: &str, links: &[Range<usize>]) -> Vec<String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    links.iter().map(|link| String::from_utf16(&units[link.clone()]).unwrap()).collect()
}

fn check(kinds: LinkKinds, text: &str, expected: &[&str]) {
    assert_eq!(cut(text, &found(text, kinds)), expected, "{text}");
}

#[test]
fn the_links_are_those_that_swift_found() {
    for line in include_str!("text-links.txt").lines().skip(1) {
        let [kinds, expected, text] = line.splitn(3, '|').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let kinds: u8 = kinds.parse().unwrap();
        let has = |bit| kinds & bit != 0;
        let kinds = LinkKinds { mentions: has(1), hashtags: has(2), commands: has(4), has_dots_in_mentions: has(8) };
        let found: Vec<_> = found(text, kinds).iter().map(|link| format!("{}-{}", link.start, link.end)).collect();
        assert_eq!(found.join(" "), expected, "{text}");
    }
}

#[test]
fn ton_domains_start_and_end_at_the_edge_of_a_word() {
    check(NONE, "🌍 MyWallet.ToN, a.b-c.ton. --wallet.ton", &["MyWallet.ToN", "a.b-c.ton", "wallet.ton"]);
    check(NONE, "éab.ton яab.ton ab.tonя _ab.ton", &[]);
    check(NONE, "é-ab.ton x.tonx a.ton-b a.ton.tonx", &["-ab.ton", "a.ton", "a.ton"]);
    check(NONE, "\u{301}ab.ton e\u{301}ab.ton ab.ton\u{301}", &["ab.ton"]);
}

#[test]
fn domain_candidates_and_tags_keep_their_utf16_positions_after_skipped_text() {
    let text = "🚀 Привет. a.b.c.tonx next.TON.ton 🐝 t.ton! @alice #тест /go";
    for (kinds, extra) in [
        (NONE, &[][..]),
        (LinkKinds { mentions: true, ..NONE }, &["@alice"]),
        (LinkKinds { hashtags: true, ..NONE }, &["#тест"]),
        (LinkKinds { commands: true, ..NONE }, &["/go"]),
        (TAGS, &["@alice", "#тест", "/go"]),
    ] {
        let expected = [&["next.TON.ton", "t.ton"][..], extra].concat();
        assert_eq!(cut(text, &text_links(text, Some(Vec::new()), kinds)), expected);
    }
}

#[test]
fn a_ton_connect_link_keeps_the_domains_in_its_query() {
    let links =
        ["before.ton", "tc://?domain=Alice.ton&endpoint=localhost:8080", "tG://?domain=Bob.ToN&v=2", "after.ton"];
    let text = format!("🌍 {}", links.join(" "));
    let mut found = found(&text, NONE);
    found.sort_by_key(|link| link.start);
    assert_eq!(cut(&text, &found), links);
    check(NONE, "tc://?id=a)b", &["tc://?id=a)b"]);
    check(NONE, "tc://?id=abc after.ton", &["after.ton", "tc://?id=abc"]);
    check(NONE, "Wallet: tc://?domain=Alice?!) atc://?id tc://?)", &["tc://?domain=Alice"]);
    for separator in ["，", "。", "<", "\"", "«", ")(", "]["] {
        check(NONE, &format!("tc://?domain=Alice.ton{separator}other.ton"), &["Alice.ton", "other.ton"]);
    }
}

#[test]
fn addresses_come_before_the_names_and_tags_inside_them() {
    let text = "https://t.me/alice/#tag and @bob #swift /start and https://example.com/@carol";
    check(TAGS, text, &["https://t.me/alice/#tag", "https://example.com/@carol", "@bob", "#swift", "/start"]);
    check(
        TAGS,
        "john@example.com john#tag@example.com #swift",
        &["john@example.com", "john#tag@example.com", "#swift"],
    );
}

#[test]
fn names_tags_and_commands_end_with_their_letters() {
    let text = "😊 #𠮷野家 #東京𠮷! /𠮷 #cafe\u{301}😄 @alice𠮷";
    check(TAGS, text, &["#𠮷野家", "#東京𠮷", "/𠮷", "#cafe\u{301}", "@alice"]);
    check(TAGS, "Press #️⃣ or 5️⃣ #葛\u{e0100}城 #\u{301}a", &["#葛\u{e0100}城"]);
    check(TAGS, "@1kate @kate.x @a #a_b#c /go@bot_x a/b /", &["@kate", "@a", "#a_b", "#c", "/go@bot_x"]);
    check(LinkKinds { has_dots_in_mentions: true, ..TAGS }, "@kate.x, @kate", &["@kate.x", "@kate"]);
    check(LinkKinds { mentions: true, ..NONE }, "#tag /start @kate", &["@kate"]);
    check(LinkKinds { hashtags: true, ..NONE }, "#tag /start @kate", &["#tag"]);
    check(LinkKinds { commands: true, ..NONE }, "#tag /start @kate", &["/start"]);
}

#[test]
fn commands_start_after_each_line_break_in_a_bot_description() {
    for line_break in ["\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
        let text = format!("🤖 Help{line_break}/start@my_bot and a/path");
        check(TAGS, &text, &["/start@my_bot"]);
        check(NONE, &text, &[]);
    }
}

#[test]
fn commands_start_after_unicode_spaces_in_a_bot_description() {
    for space in ['\u{a0}', '\u{2003}', '\u{202f}', '\u{3000}'] {
        let text = format!("🤖 Help{space}/start@my_bot{space}/next");
        check(TAGS, &text, &["/start@my_bot", "/next"]);
        check(NONE, &text, &[]);
    }
    check(TAGS, "a/path a\u{200b}/path", &[]);
}

#[test]
fn a_path_is_not_a_command() {
    let commands = LinkKinds { commands: true, ..NONE };
    for text in ["/usr/bin", "see /etc/hosts now", "/usr/", "/start@my_bot/a", "//start"] {
        check(commands, text, &[]);
    }
    check(commands, "/usr/bin /start", &["/start"]);
    check(TAGS, "/etc/hosts @kate #tag", &["@kate", "#tag"]);
}

#[test]
fn commands_start_after_punctuation_and_emoji() {
    let commands = LinkKinds { commands: true, ..NONE };
    check(commands, "Help (/start)", &["/start"]);
    check(commands, "/start,/help", &["/start", "/help"]);
    check(commands, "/start@name)", &["/start@name"]);
    check(commands, "(/start@name)", &["/start@name"]);
    for before in ["(", "[", "«", "\"", "'", ",", ":", "Menu:", "Done.", "Wait...", "（", "👉", "👍🏽", "❤\u{fe0f}", "1\u{fe0f}\u{20e3}", "👨\u{200d}👩"] {
        check(commands, &format!("Help {before}/start@my_bot, /next"), &["/start@my_bot", "/next"]);
    }
    check(TAGS, "(/start#tag) (/go@1k, (/a@bob)", &["/start", "#tag", "/a@bob"]);
}

#[test]
fn an_ellipsis_before_a_command_is_not_a_relative_path() {
    check(TAGS, "Wait ...👉/start@my_bot", &["/start@my_bot"]);
    check(TAGS, "...(/help) .../next", &["/help", "/next"]);
    check(TAGS, "./run ../run ~/run ./src/(auth)/login", &[]);
}

#[test]
fn commands_after_punctuation_follow_the_rules_of_the_server() {
    let commands = LinkKinds { commands: true, ..NONE };
    for before in ["a", "é", "e\u{301}", "中", "7", "½", "_", "<", ">", "/", "a\u{200b}"] {
        check(commands, &format!("{before}/start"), &[]);
    }
    for after in ["日", "é", "\u{301}", "/", "<", ">", "@me", "@my_bot日"] {
        check(commands, &format!("(/start{after}"), &[]);
    }
    let name = "a".repeat(64);
    check(commands, &format!("(/{name})"), &[&format!("/{name}")]);
    check(commands, &format!("(/{name}a) (/a@{name})"), &[]);
    check(TAGS, "@kate/start #tag/start", &["@kate", "#tag"]);
}

#[test]
fn addresses_and_paths_hold_no_commands() {
    for text in ["https://t.me/start", "https://t.me/?/start", "t.me/(/start)"] {
        check(TAGS, text, &[text]);
    }
    for text in ["a/b", "./run", "../run", "(./run)", "~/bin", "C:/Users", "src/(auth)/login", "/usr/(a)/bin", "file:///etc"] {
        check(LinkKinds { commands: true, ..NONE }, text, &[]);
    }
}

#[test]
fn a_tag_takes_the_letters_and_numbers_of_every_script() {
    for letter in "ªµ²¼Ⅳ①٣नქ中한ﾝ𝒳𠮷".chars() {
        check(TAGS, &format!("#a{letter}b"), &[&format!("#a{letter}b")]);
    }
    for sign in "·×÷€‿→😀\u{200d}’".chars() {
        check(TAGS, &format!("#a{sign}b"), &["#a"]);
    }
}

#[test]
fn most_texts_end_at_the_first_look() {
    for text in ["", "one. Two, 3.5", "Wiki: a/b", "100 tons, 12345", "@kate #tag"] {
        assert!(!may_hold_links(text.as_bytes(), NONE), "{text}");
    }
    for text in ["http://localhost/x", "a.de", ":) tg://settings", "+7 900 1234567"] {
        assert!(may_hold_links(text.as_bytes(), NONE), "{text}");
    }
    for text in ["@kate", "#tag", "/start"] {
        assert!(may_hold_links(text.as_bytes(), TAGS), "{text}");
    }
}

#[test]
fn prefilter_keeps_numeric_email_and_www_domains() {
    for (text, expected) in [
        ("a@b.1", &["a@b.1"][..]),
        ("a@1.2", &["a@1.2"][..]),
        ("user@host.1234", &["user@host.1234"][..]),
        ("mailto:a@b.1", &["mailto:a@b.1"][..]),
        ("a@b.3g", &["a@b.3g"][..]),
        ("www.1.2", &["www.1.2"][..]),
        ("WWW.99.1", &["WWW.99.1"][..]),
        ("www.1.2com", &["www.1.2com"][..]),
    ] {
        assert_eq!(cut(text, &text_links(text, None, NONE)), expected, "text_links {text}");
        assert!(may_hold_links(text.as_bytes(), NONE), "may_hold_links {text}");
        check(NONE, text, expected);
    }
    for text in ["a.1", "one. Two, 3.5", "@kate 3.5", "www .1.2"] {
        assert!(!may_hold_links(text.as_bytes(), NONE), "{text}");
    }
}

#[test]
fn prefilter_keeps_repeated_dot_ton_domains() {
    for (text, expected) in [
        ("a..ton", &["a..ton"][..]),
        ("foo..ton", &["foo..ton"][..]),
        ("foo....ton", &["foo....ton"][..]),
        ("www..ToN", &["www..ToN"][..]),
        ("é..ToN", &["..ToN"][..]),
        ("1..ton", &["1..ton"][..]),
    ] {
        assert_eq!(cut(text, &text_links(text, None, NONE)), expected, "text_links {text}");
        assert!(may_hold_links(text.as_bytes(), NONE), "may_hold_links {text}");
        check(NONE, text, expected);
    }
    for text in ["..ton", ".ton", "a.. ", "a...", "a..1", "a. .b"] {
        assert!(!may_hold_links(text.as_bytes(), NONE), "{text}");
    }
}

#[test]
fn links_that_the_system_found_come_first_and_never_overlap() {
    let text = "+7 900 123-45-67 a.ton";
    assert_eq!(text_links(text, Some(vec![0..16]), NONE), [0..16, 17..22]);
    assert_eq!(text_links(text, Some(vec![0..20, 4..6, 30..31]), NONE), [0..20]);
    assert_eq!(text_links("tc://?a.ton b.de", Some(vec![0..3]), NONE), [0..3, 6..11]);
}

#[test]
fn system_ranges_use_utf16_offsets_before_tags_and_wallets() {
    let text = "🚀 ab.cd @name x.ton";
    let system = vec![3..8, 4..6, 20..21];
    assert_eq!(text_links(text, Some(system), TAGS), [3..8, 15..20, 9..14]);
    assert_eq!(text_links(text, Some(Vec::new()), TAGS), [15..20, 9..14]);
    assert_eq!(text_links("🚀 tc://?a.ton", Some(Vec::new()), NONE), [3..14]);
}

#[test]
fn hostile_texts_end() {
    let addresses = ["a.ton", "a.ton tc://?a ", "a.", "tc://?", "tc://?a)", "-.ton-", "x.tonx"];
    let others = ["\u{301}", ".ton\u{301}", "@a", "#", "/ /"];
    for part in addresses.into_iter().chain(others) {
        let text = part.repeat(100_000);
        let count = text.encode_utf16().count();
        assert!(found(&text, TAGS).iter().all(|link| link.start < link.end && link.end <= count), "{part}");
    }
}

#[test]
fn a_hebrew_prefix_with_a_hyphen_stays_out_of_a_link() {
    for (text, link) in [
        ("ראה ב-www.example.com", "www.example.com"),
        ("ראה וב-example.com", "example.com"),
        ("כתבו ל-t.me/durov", "t.me/durov"),
        ("ראה ב-президент.рф", "президент.рф"),
        ("ראה ב-example.com:8080/x", "example.com:8080/x"),
        ("ראה ב-my-site.com", "my-site.com"),
        ("ראה קו-19.co.il", "19.co.il"),
    ] {
        check(NONE, text, &[link]);
        for sign in [".", ",", ")", "?"] {
            check(NONE, &format!("{text}{sign}"), &[link]);
        }
    }
}

#[test]
fn other_hyphenated_addresses_stay_whole() {
    for link in [
        "ru-www.example.com",
        "на-www.example.com",
        "στο-www.example.com",
        "my-host.example.com",
        "דוגמה-אתר.com",
        "президент.рф",
        "https://ב.example",
        "ב-user@example.com",
        "example.co.il/דף-הבית",
    ] {
        check(NONE, &format!("see {link}"), &[link]);
    }
    check(NONE, "see ב-example", &[]);
}
