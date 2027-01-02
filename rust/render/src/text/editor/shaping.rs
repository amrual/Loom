use super::source::Font;
use crate::text::line_fit::Reading;
use loom_runtime::{controls::tooltip::starts_right_to_left, display::contains_right_to_left};
use loom_strings::{characters, is_emoji};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Letter {
    pub start: usize,
    pub length: usize,
    pub advance: f64,
    pub color: bool,
}

pub struct Host {
    pub letters: fn(&str, &Font, f64) -> Vec<Letter>,
    pub breaks: fn(&str) -> Vec<isize>,
    pub readings: fn(&str) -> Vec<Reading>,
}

pub static HOST: OnceLock<Host> = OnceLock::new();

pub fn letters(text: &str, font: &Font, kern: f64) -> Vec<Letter> {
    match HOST.get() {
        Some(host) if !font.face.is_empty() => (host.letters)(text, font, kern),
        _ => estimated(text, font, kern),
    }
}

fn estimated(text: &str, font: &Font, kern: f64) -> Vec<Letter> {
    let bytes = text.as_bytes();
    if text.is_ascii()
        && bytes
            .iter()
            .all(|&b| (0x20..=0x7e).contains(&b) || b == b'\t' || b == b'\n')
    {
        let mut letters = Vec::with_capacity(bytes.len());
        let mono = font.size * 0.62 + kern;
        let space = font.size * 0.28 + kern;
        let upper = font.size * 0.68 + kern;
        let narrow = font.size * 0.29 + kern;
        let plain = font.size * 0.56 + kern;
        for (start, &b) in bytes.iter().enumerate() {
            let advance = if b == b'\n' {
                kern
            } else if font.monospaced {
                mono
            } else if b == b' ' || b == b'\t' {
                space
            } else if b.is_ascii_uppercase() {
                upper
            } else if matches!(
                b,
                b'i' | b'j' | b'l' | b't' | b'.' | b',' | b':' | b';' | b'\'' | b'|' | b'!'
            ) {
                narrow
            } else {
                plain
            };
            letters.push(Letter {
                start,
                length: 1,
                advance,
                color: false,
            });
        }
        return letters;
    }
    let mut start = 0;
    characters(text)
        .map(|character| {
            let length = character.encode_utf16().count();
            let letter = Letter {
                start,
                length,
                advance: advance(character, font) + kern,
                color: is_emoji(character),
            };
            start += length;
            letter
        })
        .collect()
}

fn advance(character: &str, font: &Font) -> f64 {
    let Some(first) = character.chars().next() else {
        return 0.;
    };
    if newline(first) {
        return 0.;
    }
    if !first.is_ascii() {
        if character.chars().all(ignorable) {
            return 0.;
        }
        if presents_emoji(first) || wide(first) {
            return font.size;
        }
    }
    font.size
        * if font.monospaced {
            0.62
        } else if first.is_whitespace() {
            0.28
        } else if first.is_uppercase() {
            0.68
        } else if character.len() == 1 && "ijlt.,:;'|!".contains(first) {
            0.29
        } else {
            0.56
        }
}

pub(super) fn newline(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn presents_emoji(c: char) -> bool {
    is_emoji(c.encode_utf8(&mut [0; 4]))
}

fn ignorable(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

fn wide(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ff60}' | '\u{20000}'..='\u{3fffd}')
}

fn turned(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

pub fn readings(text: &str) -> Vec<Reading> {
    if !contains_right_to_left(text) {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut end = 0;
    for line in text.split_inclusive(newline) {
        let paragraph = isize::from(starts_right_to_left(line));
        for character in characters(line) {
            end += character.encode_utf16().count() as isize;
            let first = character.chars().next().unwrap_or_default();
            let level = if turned(first) {
                1
            } else if first.is_whitespace() {
                paragraph
            } else {
                paragraph * 2
            };
            parts.push(Reading {
                end,
                level,
                paragraph,
            });
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::readings;

    #[test]
    fn readings_are_estimated_from_the_letters_and_the_start_of_each_line() {
        let found = |text: &str| -> Vec<_> {
            readings(text).iter().map(|part| (part.end, part.level, part.paragraph)).collect()
        };
        assert_eq!(found("ab 12\n"), []);
        assert_eq!(
            found("a \u{5d0}\u{1f469}\u{200d}\u{1f467} \u{5d1}"),
            [(1, 0, 0), (2, 0, 0), (3, 1, 0), (8, 0, 0), (9, 0, 0), (10, 1, 0)]
        );
        assert_eq!(
            found("\u{5d0} 1\nb"),
            [(1, 1, 1), (2, 1, 1), (3, 2, 1), (4, 1, 1), (5, 0, 0)]
        );
    }
}
