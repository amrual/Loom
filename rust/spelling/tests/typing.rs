use loom_spelling::{QuoteMarks, Script, Substitution, dashes, quotes};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

struct Marks([Vec<u16>; 4]);

impl Marks {
    fn new(marks: &str) -> Self {
        let mut marks = marks.chars().map(|mark| units(&mark.to_string()));
        Self([(); 4].map(|_| marks.next().unwrap()))
    }

    fn marks(&self) -> QuoteMarks<'_> {
        let [open, close, inner_open, inner_close] = &self.0;
        QuoteMarks { open, close, inner_open, inner_close }
    }
}

fn changed(letters: &[u16], language: &str, quote: bool, dash: bool) -> Vec<(usize, usize, Vec<u16>)> {
    let (english, russian, german, hebrew) = (Marks::new("“”‘’"), Marks::new("«»„“"), Marks::new("„“‚‘"), Marks::new("”“’‘"));
    let french = Marks::new("«»«»");
    let marks = |script: Option<Script>| match (script, language) {
        (Some(Script::Latin) | None, "fr") => french.marks(),
        (Some(Script::Cyrillic), _) | (None, "ru") => russian.marks(),
        (Some(Script::Hebrew), _) => hebrew.marks(),
        (Some(Script::Latin) | None, "de") => german.marks(),
        _ => english.marks(),
    };
    let mut found: Vec<Substitution> = if quote { quotes(letters, marks) } else { Vec::new() };
    if dash {
        found.extend(dashes(letters));
    }
    found.iter().map(|change| (change.location, change.length, change.replacement.to_vec())).collect()
}

fn applied(text: &str, language: &str, quote: bool, dash: bool) -> String {
    let mut letters = units(text);
    let mut found = changed(&letters, language, quote, dash);
    found.sort_by_key(|change| std::cmp::Reverse(change.0));
    for (location, length, replacement) in found {
        letters.splice(location..location + length, replacement);
    }
    String::from_utf16(&letters).unwrap()
}

#[test]
fn a_quoted_punctuation_mark_keeps_its_closing_quote() {
    for mark in ["¿", "¡", "（"] {
        for (straight, open, close) in [('"', '“', '”'), ('\'', '‘', '’')] {
            let expected = format!("Type {open}{mark}{close}");
            for first in [straight, open] {
                assert_eq!(applied(&format!("Type {first}{mark}{straight}"), "en", true, false), expected);
            }
        }
    }
}

#[test]
fn quotes_open_and_close() {
    for (text, wanted) in [
        ("\"Yes,\" they said (\"now\").", "“Yes,” they said (“now”)."),
        ("\"The word 'yes' is short\"", "“The word ‘yes’ is short”"),
        ("It's the dogs' dinner, don't", "It’s the dogs’ dinner, don’t"),
        ("\"She said \"hi\" to me\"", "“She said “hi” to me”"),
        ("\"rock 'n roll\" and \"jazz\"", "“rock ‘n roll” and “jazz”"),
        ("\"one\"\n\"two\"", "“one”\n“two”"),
        ("👍 \"👍\"", "👍 “👍”"),
        ("\"", "“"),
        ("a\"", "a”"),
        ("", ""),
        ("no marks", "no marks"),
    ] {
        assert_eq!(applied(text, "en", true, false), wanted, "{text}");
    }
}

#[test]
fn quotes_follow_the_script_of_the_text() {
    assert_eq!(applied("Он сказал \"да\"", "en", true, false), "Он сказал «да»");
    assert_eq!(applied("«Фильм \"Дом\"»", "ru", true, false), "«Фильм „Дом“»");
    assert_eq!(applied("\"Фильм \"Дом\" и 'Лес'\", \"да\"", "ru", true, false), "«Фильм „Дом“ и „Лес“», «да»");
    assert_eq!(applied("Sie sagt \"ja 'nein' ja\"", "de", true, false), "Sie sagt „ja ‚nein‘ ja“");
    assert_eq!(applied("She says \"yes\"", "ru", true, false), "She says “yes”");
}

#[test]
fn quotes_around_a_foreign_name_close_in_the_opening_style() {
    assert_eq!(applied("Чат \"Telegram\"", "en", true, false), "Чат «Telegram»");
    assert_eq!(applied("Чат «Telegram\"", "en", true, false), "Чат «Telegram»");
    assert_eq!(applied("Say \"привет\"", "en", true, false), "Say “привет”");
    assert_eq!(applied("«Мой \"Telegram\"»", "ru", true, false), "«Мой „Telegram“»");
}

#[test]
fn the_quote_after_a_russian_inner_close_still_closes_the_outer_pair() {
    let typed = "Он сказал «Нажми „OK“\"";
    let selected = "Он сказал \"Нажми \"OK\"\"";
    let wanted = "Он сказал «Нажми „OK“»";
    assert_eq!(applied(selected, "en", true, false), wanted);
    assert_eq!(applied(typed, "en", true, false), wanted);
}

#[test]
fn quotes_open_after_spanish_and_full_width_marks_and_a_slash() {
    for (text, wanted) in [
        ("¿\"Qué\" dices?", "¿“Qué” dices?"),
        ("¡\"Hola\"!", "¡“Hola”!"),
        ("¿'Qué' dices?", "¿‘Qué’ dices?"),
        ("他说：\"你好\"", "他说：“你好”"),
        ("（\"你好\"）", "（“你好”）"),
        ("\"他说：'你好'\"", "“他说：‘你好’”"),
        ("yes/\"no\"", "yes/“no”"),
        ("\"one\"/\"two\"", "“one”/“two”"),
    ] {
        assert_eq!(applied(text, "en", true, false), wanted, "{text}");
    }
}

#[test]
fn french_quotes_close_after_the_nonbreaking_space_inside_the_pair() {
    for space in ['\u{a0}', '\u{202f}'] {
        assert_eq!(applied(&format!("«{space}\""), "fr", true, false), format!("«{space}«"));
        assert_eq!(applied(&format!("«{space} {space}\""), "fr", true, false), format!("«{space} {space}«"));
        let nested = format!("«{space}\"Oui\" dit-il.{space}\"");
        assert_eq!(applied(&nested, "fr", true, false), format!("«{space}«Oui» dit-il.{space}»"));
        let wanted = format!("Il dit «{space}Bonjour !{space}»");
        for start in ['«', '"'] {
            let text = format!("Il dit {start}{space}Bonjour !{space}\"");
            assert_eq!(applied(&text, "fr", true, false), wanted);
        }
        assert_eq!(applied(&format!("Il dit{space}\""), "fr", true, false), format!("Il dit{space}«"));
    }
    assert_eq!(applied("«\u{a0}Oui\u{202f}\"", "fr", true, false), "«\u{a0}Oui\u{202f}»");
    assert_eq!(applied("«\u{a0}Il dit \"oui\"\u{a0}\"", "fr", true, false), "«\u{a0}Il dit «oui»\u{a0}»");
}

#[test]
fn a_full_width_colon_or_a_slash_at_the_end_stays_inside_the_quotes() {
    assert_eq!(applied("\"注意：\"", "en", true, false), "“注意：”");
    assert_eq!(applied("\"docs/\" and 'src/'", "en", true, false), "“docs/” and ‘src/’");
}

#[test]
fn measures_and_hebrew_abbreviations_stay() {
    for text in ["It is 6'2\" tall", "a 27\" screen", "צה\"ל", "abc צה\"ל def"] {
        assert_eq!(applied(text, "en", true, false), text);
    }
    assert_eq!(applied("\"since 1999\"", "en", true, false), "“since 1999”");
}

#[test]
fn measurement_marks_stay_straight_after_localized_digits() {
    for text in ["٦'٢\" tall", "۲۷\" screen", "２７\" screen", "𝟮𝟳\" screen"] {
        assert_eq!(applied(text, "en", true, false), text);
    }
    assert_eq!(applied("\"since ۱۹۹۹\"", "en", true, false), "“since ۱۹۹۹”");
}

#[test]
fn places_count_utf16_units_after_emoji_and_composed_letters() {
    let letters = units("👍🏽 e\u{301} \"x\"");
    let found = changed(&letters, "en", true, false);
    assert_eq!(found, [(8, 1, units("“")), (10, 1, units("”"))]);
    let dash = units("👍--👍");
    assert_eq!(changed(&dash, "en", false, true), [(2, 2, units("—"))]);
}

#[test]
fn two_hyphens_become_a_dash() {
    assert_eq!(applied("wait--what", "en", false, true), "wait—what");
    assert_eq!(applied("wait -- what", "en", false, true), "wait — what");
    assert_eq!(applied("שלום--abc", "en", false, true), "שלום—abc");
    for text in ["git log --oneline", "--help", "-- \nBob", "a --> b", "<!-- a", "a --- b", "-----", "a -", "one\n-- two", "a--", "", "--"] {
        assert_eq!(applied(text, "en", false, true), text, "{text}");
    }
}

#[test]
fn line_breaks_protect_leading_hyphens_and_reset_quote_nesting() {
    for line_break in ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
        let text = format!("«Да{line_break}-- \"Нет\" -- да");
        let wanted = format!("«Да{line_break}-- «Нет» — да");
        assert_eq!(applied(&text, "ru", true, true), wanted, "{line_break:?}");
    }
}

#[test]
fn both_kinds_are_found_in_one_pass_quotes_first() {
    let letters = units("\"a\" -- \"b\"");
    let found = changed(&letters, "en", true, true);
    assert_eq!(found.iter().map(|change| change.0).collect::<Vec<_>>(), [0, 2, 7, 9, 4]);
}
