use crate::{check::Environment, files};
use loom_runtime::environment::{Environment as Host, Translations};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn telegram(repo: &Path) -> HashMap<String, String> {
    let path = repo.join("Telegram-Mac/en.lproj/Localizable.strings");
    load(&path).unwrap_or_default()
}
pub fn load(path: &Path) -> Result<HashMap<String, String>, String> {
    let bytes = files::bytes(path, 16 << 20, false)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    decode(&bytes).map_err(|line| format!("{}:{line}: invalid strings", path.display()))
}

pub(crate) fn load_nearby(screen: &Path, env: &mut Environment) -> Result<(), String> {
    if let Some(path) = nearby(screen, env) {
        env.strings = load(&path)?;
    }
    Ok(())
}

pub(super) fn nearby(screen: &Path, env: &Environment) -> Option<PathBuf> {
    if env.trust != loom_compiler::Trust::App || !env.strings.is_empty() {
        return None;
    }
    super::nearby(screen, "Localizable.strings")
}

pub(super) fn translated<'a>(
    host: Host<'a>,
    counted: Option<&Arc<HashMap<String, String>>>,
    shared: &Arc<Translations>,
) -> Host<'a> {
    let host = host.with_translations(shared.clone());
    let Some(own) = counted.cloned() else {
        return host;
    };
    let table = shared.clone();
    host.with_translation_lookup(|_| None)
        .with_translation_formatting(move |values, key, args| {
            let count = args.first().and_then(|&count| values.integer(count));
            let find = |key: &str| own.get(key).map(String::as_str).or_else(|| table.get(key));
            let template = template(key, count, find)?;
            let args = args.iter().map(|&arg| values.text(arg).ok());
            loom_strings::fill(template, &args.collect::<Option<Vec<_>>>()?)
        })
}

fn template<'t>(
    key: &str,
    count: Option<i64>,
    find: impl Fn(&str) -> Option<&'t str>,
) -> Option<&'t str> {
    let Some(count) = count else {
        return find(key);
    };
    let form = |base: &str, is_one| find(&format!("{base}{}", if is_one { "_one" } else { "_other" }));
    let total = |base: &str| find(&format!("{base}_countable"));
    match key.strip_suffix("_other") {
        Some(base) => form(base, count.unsigned_abs() == 1)
            .or_else(|| find(key))
            .or_else(|| total(base)),
        None => find(key)
            .or_else(|| form(key, count == 1))
            .or_else(|| total(key)),
    }
}

fn decode(bytes: &[u8]) -> Result<HashMap<String, String>, usize> {
    let line = |before: &str| before.matches('\n').count() + 1;
    let mut text = String::new();
    let source = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 0xff;
        let (units, rest) = bytes[2..].as_chunks::<2>();
        for letter in char::decode_utf16(units.iter().map(|&b| {
            if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }
        })) {
            text.push(letter.map_err(|_| line(&text))?);
        }
        if !rest.is_empty() {
            return Err(line(&text));
        }
        &text
    } else {
        std::str::from_utf8(bytes)
            .map_err(|e| line(&String::from_utf8_lossy(&bytes[..e.valid_up_to()])))?
            .trim_start_matches('\u{feff}')
    };
    let mut rest = source;
    table(&mut rest).ok_or_else(|| line(&source[..source.len() - rest.len()]))
}

fn table(rest: &mut &str) -> Option<HashMap<String, String>> {
    let mut strings = HashMap::new();
    skip_space(rest);
    let braced = rest.starts_with('{');
    if braced {
        *rest = &rest[1..];
    }
    loop {
        skip_space(rest);
        if braced && let Some(after) = rest.strip_prefix('}') {
            *rest = after;
            skip_space(rest);
            return rest.is_empty().then_some(strings);
        }
        if rest.is_empty() {
            return (!braced).then_some(strings);
        }
        let (key, value, after) = entry(rest)?;
        *rest = after;
        strings.insert(key, value);
    }
}

fn entry(mut rest: &str) -> Option<(String, String, &str)> {
    let key = word(&mut rest)?;
    skip_space(&mut rest);
    let value = if let Some(after) = rest.strip_prefix('=') {
        rest = after;
        skip_space(&mut rest);
        let value = word(&mut rest)?;
        skip_space(&mut rest);
        value
    } else {
        key.clone()
    };
    Some((key, value, rest.strip_prefix(';')?))
}

fn skip_space(source: &mut &str) {
    loop {
        *source = source.trim_start();
        if source.starts_with("//") {
            *source = source.split_once(['\n', '\r']).map_or("", |(_, rest)| rest);
        } else if let Some(comment) = source.strip_prefix("/*") {
            *source = comment.split_once("*/").map_or("", |(_, rest)| rest);
        } else {
            return;
        }
    }
}

fn word(source: &mut &str) -> Option<String> {
    if let Some(quote @ ('"' | '\'')) = source.chars().next() {
        return quoted(source, quote);
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "_$/:.-".contains(c);
    let end = source.find(|c| !plain(c)).unwrap_or(source.len());
    let (word, rest) = source.split_at(end);
    *source = rest;
    (!word.is_empty()).then(|| word.to_owned())
}

fn hex_unit(text: &mut &str) -> u16 {
    let digits = text.bytes().take(4).take_while(u8::is_ascii_hexdigit);
    let (digits, rest) = text.split_at(digits.count());
    *text = rest;
    u16::from_str_radix(digits, 16).unwrap_or(0)
}

fn quoted(source: &mut &str, quote: char) -> Option<String> {
    let mut text = source.strip_prefix(quote)?;
    let mut output = String::new();
    loop {
        let i = text.find([quote, '\\'])?;
        output.push_str(&text[..i]);
        let closes = text[i..].starts_with(quote);
        text = &text[i + 1..];
        if closes {
            *source = text;
            return Some(output);
        }
        let c = text.chars().next()?;
        text = &text[c.len_utf8()..];
        output.push(match c {
            '0'..='7' => octal(c.to_digit(8)?, &mut text),
            'a' => '\u{7}',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'U' => {
                let first = hex_unit(&mut text);
                if let Some(c) = char::from_u32(u32::from(first)) {
                    c
                } else {
                    text = text.strip_prefix("\\U")?;
                    char::decode_utf16([first, hex_unit(&mut text)])
                        .next()?
                        .ok()?
                }
            }
            _ => c,
        });
    }
}

const NEXTSTEP_HIGH: &str = "\u{a0}ÀÁÂÃÄÅÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖÙÚÛÜÝÞµ×÷©¡¢£⁄¥ƒ§¤’“«‹›ﬁﬂ®–†‡·¦¶•‚„”»…‰¬¿¹ˋ´ˆ˜¯˘˙¨²˚¸³˝˛ˇ—±¼½¾àáâãäåçèéêëìÆíªîïðñŁØŒºòóôõöæùúûıüýłøœßþÿ";

fn octal(first: u32, text: &mut &str) -> char {
    let mut byte = first as u8;
    for _ in 0..2 {
        let Some(digit) = text.chars().next().and_then(|c| c.to_digit(8)) else {
            break;
        };
        byte = byte.wrapping_mul(8).wrapping_add(digit as u8);
        *text = &text[1..];
    }
    match byte.checked_sub(0x80) {
        None => char::from(byte),
        Some(high) => NEXTSTEP_HIGH.chars().nth(high.into()).unwrap_or('\0'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_chooses_the_plural_form_unless_the_key_has_its_own_sentence() {
        let strings = HashMap::from([
            ("Files_one", "%d file"),
            ("Files_other", "%d files"),
            ("Only_other", "%d items"),
            ("Count_countable", "%d total"),
            ("Boosts", "Give boosts?"),
            ("Boosts_one", "%d boost"),
            ("Votes", "Votes: %d"),
            ("Votes_countable", "%d votes"),
        ]);
        for (key, count, expected) in [
            ("Files_other", Some(1), Some("%d file")),
            ("Files_other", Some(-1), Some("%d file")),
            ("Files_other", Some(0), Some("%d files")),
            ("Files", Some(1), Some("%d file")),
            ("Files", Some(-1), Some("%d files")),
            ("Files", Some(2), Some("%d files")),
            ("Files_other", None, Some("%d files")),
            ("Only_other", Some(1), Some("%d items")),
            ("Count_other", Some(1), Some("%d total")),
            ("Count", Some(3), Some("%d total")),
            ("Boosts", Some(1), Some("Give boosts?")),
            ("Votes", Some(3), Some("Votes: %d")),
            ("Missing_other", Some(1), None),
        ] {
            let found = template(key, count, |key| strings.get(key).copied());
            assert_eq!(found, expected, "{key} {count:?}");
        }
    }

    #[test]
    fn octal_escapes_are_decoded_as_nextstep_bytes_in_keys_and_values() {
        let source = r#""\101" = "\60\061\7x\18\1012\200\341\375\376\501\8";"#;
        let strings = decode(source.as_bytes()).unwrap();
        assert_eq!(strings["A"], "01\u{7}x\u{1}8A2\u{a0}Æÿ\0A8");
    }

    #[test]
    fn openstep_control_escapes_are_decoded_in_keys_and_values() {
        let source = r#""a\b" = "\a\b\f\v\n\r\t";"#;
        let strings = decode(source.as_bytes()).unwrap();
        assert_eq!(strings["a\u{8}"], "\u{7}\u{8}\u{c}\u{b}\n\r\t");
    }

    #[test]
    fn escaped_utf16_pairs_in_keys_and_values_keep_the_table_readable() {
        let source = r#""key\UD800\UDC00" = "a\UD83D\UDE03\UDBFF\UDFFFz"; "ok" = "known";"#;
        let strings = decode(source.as_bytes()).unwrap();
        assert_eq!(strings["key\u{10000}"], "a😃\u{10ffff}z");
        assert_eq!(strings["ok"], "known");
    }

    #[test]
    fn invalid_utf16_escapes_still_refuse_the_table() {
        for value in [
            r"\UD800",
            r"\UDC00",
            r"\UDC00\UD800",
            r"\UD800\U0041",
            r"\UD800\UDE0",
            r"\UD800\UZZZZ",
        ] {
            assert!(decode(format!(r#""key" = "{value}";"#).as_bytes()).is_err());
        }
    }

    #[test]
    fn utf16_escapes_take_up_to_four_hex_digits_in_keys_and_values() {
        let source = r#""k\U41" = "\U41 \U4\Uabc\U00e9x\U00411\Uz\U+41\U";"#;
        let strings = decode(source.as_bytes()).unwrap();
        assert_eq!(strings["kA"], "A \u{4}\u{abc}éxA1\0z\0+41\0");
    }

    #[test]
    fn accepts_both_orders_and_escaped_strings() {
        let text = "/* ignored */ \"a\" = \"ok\";\n// title\n\"a\" = \"Привет\\n\\\"🙂\\\"\";";
        for bytes in [
            text.as_bytes().to_owned(),
            format!("\u{feff}{text}")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect(),
            format!("\u{feff}{text}")
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect(),
        ] {
            assert_eq!(decode(&bytes).unwrap()["a"], "Привет\n\"🙂\"")
        }
        assert!(decode(&[0xfe, 0xff, 0x20]).is_err());
    }

    #[test]
    fn keys_without_quotes_and_comments_between_words_keep_the_table() {
        let text = r#"/* header comment */
"Demo.Title" = "Catalog \"Heading\"\nLine 2";
SimpleKey = "Plain \U0041";
"path" /* where */ = // here
    images/photo-1.png ;
'single "quoted"' = 'it\'s';
Shorthand;
"#;
        let expected = [
            ("Demo.Title", "Catalog \"Heading\"\nLine 2"),
            ("SimpleKey", "Plain A"),
            ("path", "images/photo-1.png"),
            ("single \"quoted\"", "it's"),
            ("Shorthand", "Shorthand"),
        ]
        .map(|(key, value)| (key.into(), value.into()));
        assert_eq!(decode(text.as_bytes()).unwrap(), expected.into());
        assert_eq!(decode(b"Name = value; /* unfinished").unwrap()["Name"], "value");
        assert!(decode(b"Name = value; Next = /* unfinished").is_err());
        for broken in ["a = ;", "= \"1\";", "a b;", "a = \"1\"", "'a = 1;"] {
            assert!(decode(broken.as_bytes()).is_err(), "{broken}");
        }
    }

    #[test]
    fn a_table_is_read_in_every_encoding_and_not_from_a_broken_file() {
        let dir = std::env::temp_dir().join(format!("loom-strings-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("Localizable.strings");
        let text = r#"/* top */
"a" = "Привет, \"%1$@\"\n"; // tail"#;
        let text = format!("{text}\r\n\"b\"=\"\";");
        let utf16 = format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let expected =
            [("a", "Привет, \"%1$@\"\n"), ("b", "")].map(|(key, value)| (key.into(), value.into()));
        let expected = HashMap::from(expected);
        for bytes in [text.as_bytes(), &utf16] {
            std::fs::write(&file, bytes).unwrap();
            assert_eq!(load(&file).unwrap(), expected);
        }
        std::fs::write(&file, "\"a\" = \"1\";\n\"b\" = ").unwrap();
        let error = load(&file).unwrap_err();
        assert!(
            error.ends_with("Localizable.strings:2: invalid strings"),
            "{error}"
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn spaces_inside_quotes_and_marks_at_the_start_of_a_word_are_kept() {
        let lines = ["  // Section", "  \"Greeting\" = \" Привет \";  ", "\t\"Empty\" = \"\";\t"];
        for ending in ["\n", "\r\n"] {
            let expected = [("Greeting", " Привет "), ("Empty", "")].map(|(key, value)| (key.into(), value.into()));
            assert_eq!(decode(lines.join(ending).as_bytes()).unwrap(), expected.into());
        }
        let text = "\"Marks\" = \"\u{301}\u{200d}a\";\n\"\u{94d}Key\" = \"b\u{600}\";\n\u{a0}\"Spaces\" = \"c\";\u{3000}\n";
        let expected = [("Marks", "\u{301}\u{200d}a"), ("\u{94d}Key", "b\u{600}"), ("Spaces", "c")].map(|(key, value)| (key.into(), value.into()));
        assert_eq!(decode(text.as_bytes()).unwrap(), expected.into());
    }

    #[test]
    fn a_broken_table_names_the_line_where_the_broken_entry_starts() {
        for broken in [
            r#""Save" = "Save"
"Cancel" = "Cancel";"#,
            r#""Greeting" = "say "hi" now";
"Cancel" = "Cancel";"#,
            r#""Open" = "Open;
"Cancel" = "Cancel";"#,
            r#""Last" = "Last""#,
        ] {
            let text = format!("/* Main\n   page */\n\"Hello\" = \"Привет\";\n\n{broken}");
            for text in [text.replace('\n', "\r\n"), text] {
                let utf16 = format!("\u{feff}{text}");
                let utf16: Vec<u8> = utf16.encode_utf16().flat_map(u16::to_be_bytes).collect();
                assert_eq!(decode(text.as_bytes()), Err(5), "{text}");
                assert_eq!(decode(&utf16), Err(5), "{text}");
            }
        }
        assert_eq!(decode(b"{\n  a = b;\n"), Err(3));
        assert_eq!(decode(b"{ a = b; }\n{}"), Err(2));
        assert_eq!(decode(b"a = b;\nc = \"\xcf\xf0\";"), Err(2));
        assert_eq!(decode(&[0xfe, 0xff, 0, b'\n', 0xd8, 0]), Err(2));
        assert_eq!(decode(&[0xfe, 0xff, 0, b'\n', 0]), Err(2));
    }

    #[test]
    fn a_table_in_braces_is_read_like_a_bare_one() {
        let text = "/* c */ { a = b; \"c\"; } // t";
        let expected = [("a", "b"), ("c", "c")].map(|(key, value)| (key.into(), value.into()));
        assert_eq!(decode(text.as_bytes()).unwrap(), expected.into());
        assert!(decode(b"{}").unwrap().is_empty());
        for broken in [
            "{a=b;",
            "{a=b;} x",
            "{a=b;}{c=d;}",
            "{a=b;};",
            "{a=b}",
            "{;}",
        ] {
            assert!(decode(broken.as_bytes()).is_err(), "{broken}");
        }
    }
}
