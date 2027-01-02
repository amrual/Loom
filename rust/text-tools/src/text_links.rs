use crate::links::{has_complete_tail, links};
use crate::unicode::{is_combining, is_general_mark, is_word, is_word_scalar};
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub struct LinkKinds {
    pub mentions: bool,
    pub hashtags: bool,
    pub commands: bool,
    pub has_dots_in_mentions: bool,
}

struct Found {
    is_taken: Vec<bool>,
    links: Vec<Range<usize>>,
}

impl Found {
    fn is_free(&self, link: &Range<usize>) -> bool {
        self.is_taken.get(link.clone()).is_some_and(|places| !places.contains(&true))
    }

    fn add(&mut self, link: Range<usize>) {
        if self.is_free(&link) {
            self.is_taken[link.clone()].fill(true);
            self.links.push(link);
        }
    }
}

pub fn text_links(text: &str, system: Option<Vec<Range<usize>>>, kinds: LinkKinds) -> Vec<Range<usize>> {
    let mut place = Units::new(text);
    let wallets: Vec<_> = wallet_links(text).into_iter().map(|link| place.range(link)).collect();
    let (units, length) = if system.is_some() && wallets.is_empty() {
        (Vec::new(), loom_strings::utf16_count(text))
    } else {
        let units: Vec<u16> = if text.is_ascii() {
            text.bytes().map(u16::from).collect()
        } else {
            text.encode_utf16().collect()
        };
        let length = units.len();
        (units, length)
    };
    let mut found = Found { is_taken: vec![false; length], links: Vec::new() };
    system.unwrap_or_else(|| links(&units)).into_iter().for_each(|link| found.add(link));
    let is_whole = |link: &&Range<usize>| found.is_free(link) && has_complete_tail(&units, (*link).clone());
    let mut whole = wallets.iter().filter(is_whole).collect::<Vec<_>>().into_iter().peekable();
    let mut place = Units::new(text);
    for domain in ton_domains(text).map(|domain| place.range(domain)) {
        while whole.next_if(|link| link.end < domain.end).is_some() {}
        if whole.peek().is_none_or(|link| link.start > domain.start) {
            found.add(domain);
        }
    }
    wallets.into_iter().for_each(|link| found.add(link));
    let bytes = text.as_bytes();
    if kinds.mentions && bytes.contains(&b'@')
        || kinds.hashtags && bytes.contains(&b'#')
        || kinds.commands && bytes.contains(&b'/')
    {
        let mut place = Units::new(text);
        each_tag(text, kinds, |tag| found.add(place.range(tag)));
    }
    found.links
}

pub fn may_hold_links(text: &[u8], kinds: LinkKinds) -> bool {
    let (mut digits, mut slashes, mut is_after_dot, mut last) = (0, 0, false, 0);
    let (mut has_at, mut in_www, mut www) = (false, false, 0u8);
    for &byte in text {
        if byte > b'@' {
            if last == b'.' && is_after_dot {
                return true;
            }
            www = if byte | 32 == b'w' { (www + 1).min(3) } else { 0 };
            is_after_dot = false;
            last = byte;
            continue;
        }
        if kinds.mentions && byte == b'@' || kinds.hashtags && byte == b'#' {
            return true;
        }
        if byte == b'@' {
            has_at = true;
        }
        if byte.is_ascii_digit() {
            if (has_at || in_www) && last == b'.' && is_after_dot {
                return true;
            }
            digits += 1;
            if digits >= 6 {
                return true;
            }
            slashes = 0;
            is_after_dot = false;
        } else if byte <= b' ' {
            if byte == b' ' {
                digits = 0;
            }
            has_at = false;
            in_www = false;
        }
        match byte {
            b':' => slashes = 1,
            b'/' if kinds.commands || slashes == 2 => return true,
            b'/' => slashes = if slashes == 1 { 2 } else { 0 },
            b'.' => {
                is_after_dot = is_after_dot || !matches!(last, 0 | b' ' | b'.');
                in_www |= www == 3;
            }
            _ if byte != b' ' && last == b'.' && is_after_dot => return true,
            _ => is_after_dot = false,
        }
        www = 0;
        last = byte;
    }
    false
}

struct Units<'a> {
    text: &'a str,
    byte: usize,
    count: usize,
}

impl<'a> Units<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, byte: 0, count: 0 }
    }

    fn at(&mut self, byte: usize) -> usize {
        self.count += self.text[self.byte..byte].encode_utf16().count();
        self.byte = byte;
        self.count
    }

    fn range(&mut self, bytes: Range<usize>) -> Range<usize> {
        self.at(bytes.start)..self.at(bytes.end)
    }
}

fn is_word_boundary(text: &str, at: usize) -> bool {
    let next = text[at..].chars().next();
    let before = text[..at].chars().rev().find(|&letter| !is_combining(letter));
    !next.is_some_and(is_combining) && next.is_some_and(is_word_scalar) != before.is_some_and(is_word_scalar)
}

fn wallet_links(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for (mark, sign) in text.match_indices("://?") {
        let Some(start) = mark.checked_sub(2).filter(|&start| found.last().is_none_or(|link| link.end <= start)) else {
            continue;
        };
        let is_scheme = matches!(text.as_bytes()[start..mark], [b't' | b'T', b'g' | b'G' | b'c' | b'C']);
        if !is_scheme || !is_word_boundary(text, start) {
            continue;
        }
        let query = text[mark + sign.len()..].split(char::is_whitespace).next().unwrap_or_default();
        let query = query.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '"', '\'', '>']);
        if !query.is_empty() {
            found.push(start..mark + sign.len() + query.len());
        }
    }
    found
}

fn ton_domains(text: &str) -> impl Iterator<Item = Range<usize>> {
    let bytes = text.as_bytes();
    let is_inside = |&byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-');
    let mut from = 0;
    std::iter::from_fn(move || {
        while from < bytes.len() {
            let (dot, _) = text[from..].match_indices('.').find(|&(i, _)| {
                bytes[from + i..].get(..4).is_some_and(|suffix| suffix.eq_ignore_ascii_case(b".ton"))
            })?;
            let dot = from + dot;
            let start = dot - bytes[from..dot].iter().rev().take_while(|byte| is_inside(byte)).count();
            let end = dot + 4 + bytes[dot + 4..].iter().take_while(|byte| is_inside(byte)).count();
            from = end;
            let zone = (start + 5..=end)
                .rev()
                .find(|&at| bytes[at - 4..at].eq_ignore_ascii_case(b".ton") && is_word_boundary(text, at));
            let domain =
                zone.and_then(|zone| (start..zone - 4).find(|&at| is_word_boundary(text, at)).map(|at| at..zone));
            if domain.is_some() {
                return domain;
            }
        }
        None
    })
}

fn is_word_part(letter: char) -> bool {
    letter != '\u{20e3}' && (is_word(letter) || is_word_scalar(letter))
}

fn command_length(name: &str) -> Option<usize> {
    let ascii = |text: &str| text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
    let command = ascii(name);
    let bot = name[command..].strip_prefix('@').map(ascii);
    let end = command + bot.map_or(0, |bot| bot + 1);
    let is_whole = !name[end..].starts_with(|c| matches!(c, '/' | '<' | '>') || is_word_part(c));
    (is_whole && (1..=64).contains(&command) && bot.is_none_or(|bot| (3..=32).contains(&bot))).then_some(end)
}

fn ends_with_drive(text: &str) -> bool {
    let mut letters = text.chars().rev();
    letters.next() == Some(':')
        && letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        && !letters.next().is_some_and(is_word_part)
}

fn each_tag(text: &str, kinds: LinkKinds, mut found: impl FnMut(Range<usize>)) {
    let (mut at, mut last, mut is_path) = (0, ' ', false);
    while let Some(letter) = text[at..].chars().next() {
        let name = &text[at + letter.len_utf8()..];
        let is_apart = last == '\0' || last.is_whitespace();
        is_path = !is_apart && is_path
            || letter == '/' && is_word_part(last)
            || matches!(letter, '.' | '~') && last != '.' && !is_word_part(last) && !(letter == '.' && name.starts_with(".."));
        let may_start = letter == '/' && kinds.commands && !is_apart && !is_path;
        let command = (may_start && !matches!(last, '/' | '<' | '>') && !ends_with_drive(&text[..at]))
            .then(|| command_length(name))
            .flatten();
        let end = match letter {
            '@' if kinds.mentions => {
                name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || kinds.has_dots_in_mentions && c == '.'))
            }
            '#' if kinds.hashtags && name.starts_with(is_general_mark) => Some(0),
            '#' if kinds.hashtags => name.find(|c| c != '_' && !is_word(c)),
            '/' if kinds.commands && is_apart => name.find(|c| !matches!(c, '@' | '_') && !is_word(c)),
            '/' if command.is_some() => command,
            _ => {
                if is_apart || letter == '\u{20e3}' || !is_combining(letter) {
                    last = letter;
                }
                at += letter.len_utf8();
                continue;
            }
        };
        let (start, count) = (at, end.unwrap_or(name.len()));
        at += 1 + count;
        let closing = text[at..].chars().next().filter(|_| letter == '/' && command.is_none());
        if count > 0 && closing != Some('/') && !(letter == '@' && name.starts_with(|c: char| c.is_ascii_digit())) {
            found(start..at);
        }
        at += closing.map_or(0, char::len_utf8);
        last = closing.or(text[..at].chars().next_back()).unwrap_or(letter);
        is_path |= closing == Some('/');
    }
}
