use crate::unicode;
use std::ops::Range;

const SCHEMES: [&[u8]; 4] = [b"http", b"https", b"ftp", b"tg"];
const ZONES: [u64; 113] = sorted([
    "ae", "ai", "ar", "at", "au", "be", "bg", "bid", "biz", "bo", "br", "bs", "ca", "cc", "ch", "cl", "club", "cm",
    "cn", "co", "com", "cx", "cz", "de", "dk", "edu", "ee", "es", "eu", "fi", "fm", "fr", "gdn", "gl", "google", "gov",
    "gr", "hk", "hn", "hr", "hu", "id", "ie", "il", "in", "info", "io", "ir", "is", "it", "jo", "jp", "kr", "la", "lc",
    "li", "link", "lk", "loan", "lt", "lu", "lv", "ly", "ma", "me", "ms", "mx", "my", "net", "nl", "no", "nz",
    "online", "org", "ph", "pk", "pl", "pn", "pt", "pw", "ro", "rs", "ru", "sa", "se", "sg", "si", "site", "sk", "so",
    "social", "st", "tech", "th", "tm", "tn", "to", "tr", "tt", "tv", "tw", "ua", "uk", "us", "uy", "va", "vip", "vn",
    "wang", "win", "xin", "xyz", "za",
]);
const ZONES_IN_ANY_CASE: [u64; 3] = sorted(["com", "net", "org"]);
const OTHER_ZONES: [&str; 11] =
    ["рф", "рус", "укр", "भारत", "ભારત", "ਭਾਰਤ", "ไทย", "امارات", "السعودية", "مليسيا", "مصر"];

const fn sorted<const N: usize>(names: [&str; N]) -> [u64; N] {
    let mut codes = [0; N];
    let mut count = 0;
    while count < N {
        let name = names[count].as_bytes();
        let (mut code, mut i) = (0, 0);
        while i < name.len() {
            code = code << 8 | name[i] as u64;
            i += 1;
        }
        let mut place = count;
        while place > 0 && codes[place - 1] > code {
            codes[place] = codes[place - 1];
            place -= 1;
        }
        codes[place] = code;
        count += 1;
    }
    codes
}

pub fn links(text: &[u16]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for word in words_with_a_mark(text) {
        if text[word.clone()].iter().any(|&unit| unit >= 0x80 || is(unit, LETTER | SIGN)) {
            scan(&text[..word.end], word.start, &mut |link| found.push(link));
        }
    }
    found
}

fn words_with_a_mark(text: &[u16]) -> impl Iterator<Item = Range<usize>> {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(mark) = next_mark(text, from) {
            let after = mark + 1;
            from = after + word_length(&text[after..]);
            if from > after {
                let start = text[..mark].iter().rposition(|&unit| is_break(unit)).map_or(0, |i| i + 1);
                return Some(start..from);
            }
        }
        None
    })
}

pub fn has_complete_tail(text: &[u16], range: Range<usize>) -> bool {
    if text.get(range.clone()).is_none_or(|link| link.iter().any(|&unit| is_break(unit))) {
        return false;
    }
    let closing = text[range.end..].iter().take_while(|&&unit| opening(unit).is_some()).count();
    let stop = tail_stop(&text[..range.end + closing], range.start, false);
    trimmed(text, range.start..stop, false) == range.end
}

fn next_mark(text: &[u16], from: usize) -> Option<usize> {
    let is_mark = |unit: u16| (unit == DOT) | (unit == COLON);
    let (chunks, rest) = text[from..].as_chunks::<32>();
    let plain =
        chunks.iter().take_while(|chunk| !chunk.iter().fold(false, |found, &unit| found | is_mark(unit))).count();
    let from = from + plain * 32;
    let rest = if plain < chunks.len() { &text[from..from + 32] } else { rest };
    rest.iter().position(|&unit| is_mark(unit)).map(|i| from + i)
}

#[inline]
fn scan(units: &[u16], word: usize, found: &mut impl FnMut(Range<usize>)) {
    let (mut cursor, mut free, mut name_end) = (word, word, word);
    while cursor < units.len() {
        if host(units, cursor, false).is_none() {
            cursor += 1;
            continue;
        }
        let atom = cursor..atom_end(units, cursor);
        let next = units.get(atom.end).copied();
        let link = if has_scheme_mark(units, atom.end) {
            let Some(link) = scheme_link(units, atom.clone()) else {
                free = tail_end(units, atom.end + 3, false);
                cursor = free;
                continue;
            };
            Some(link)
        } else if next == Some(COLON) && ends_with_mailto(&units[atom.clone()]) {
            let Some(link) = mailto_link(units, atom.end) else {
                let rest = &units[atom.end + 1..];
                let bracket = rest.iter().position(|&unit| opens(unit) || opening(unit).is_some());
                free = atom.end + 1 + bracket.unwrap_or(rest.len());
                cursor = free;
                continue;
            };
            Some(link)
        } else if next == Some(AT) {
            mail_link(units, atom.end, free)
        } else {
            let mut mail = None;
            if atom.end >= name_end && next.is_some_and(|unit| unit != HASH) {
                name_end = atom.end;
                while name_end < units.len() && is_mail_unit(units, name_end, free) {
                    name_end += 1;
                }
                if units.get(name_end) == Some(&AT) {
                    mail = mail_link(units, name_end, free);
                }
            }
            mail.or_else(|| host_link(units, atom.clone(), word))
        };
        if let Some(link) = link {
            free = link.end;
            found(link);
        }
        cursor = atom.end.max(free);
    }
}

fn scheme_link(units: &[u16], atom: Range<usize>) -> Option<Range<usize>> {
    let letters = units[atom.clone()].iter().rev().take_while(|&&unit| is_alphanumeric(unit));
    let start = atom.end - letters.count();
    let scheme = &units[start..atom.end];
    if !SCHEMES.iter().any(|name| name.len() == scheme.len() && same_letters(scheme, name)) {
        return None;
    }
    let host = atom.end + 3;
    let first = *units.get(host)?;
    if !(is_alphanumeric(first) || first == SQUARE || first >= 0x80) {
        return None;
    }
    let end = tail_end(units, host, false);
    (end > host).then_some(start..end)
}

fn mail_link(units: &[u16], sign: usize, limit: usize) -> Option<Range<usize>> {
    let mut start = sign;
    while start > limit && is_mail_unit(units, start - 1, limit) {
        start -= 1;
    }
    while start < sign && !is_mail_letter(units, start, false) && units[start] != UNDERSCORE {
        start += 1;
    }
    if start == sign {
        return None;
    }
    Some(start..mail_domain_end(units, sign)?)
}

fn ends_with_mailto(atom: &[u16]) -> bool {
    let Some(head) = atom.len().checked_sub(6) else { return false };
    (head == 0 || !is_alphanumeric(atom[head - 1])) && same_letters(&atom[head..], b"mailto")
}

fn mailto_link(units: &[u16], colon: usize) -> Option<Range<usize>> {
    let mut end = recipient_end(units, colon + 1)?;
    while units.get(end) == Some(&COMMA) {
        let Some(next) = recipient_end(units, end + 1) else { break };
        end = next;
    }
    if units.get(end) == Some(&QUESTION) {
        end = tail_end(units, end, true);
    }
    Some(colon - 6..end)
}

fn recipient_end(units: &[u16], start: usize) -> Option<usize> {
    let mut sign = start;
    while sign < units.len() && is_mail_unit(units, sign, start) {
        if units[sign] == HASH {
            return None;
        }
        sign += 1;
    }
    if sign == start || units.get(sign) != Some(&AT) {
        return None;
    }
    if !is_mail_letter(units, start, false) && units[start] != UNDERSCORE && units[start] != PERCENT {
        return None;
    }
    mail_domain_end(units, sign)
}

fn mail_domain_end(units: &[u16], sign: usize) -> Option<usize> {
    if units[sign - 1] == DOT || sign + 1 >= units.len() {
        return None;
    }
    host(units, sign + 1, false)?;
    domain(units, sign + 1..atom_end(units, sign + 1)).map(|domain| domain.end)
}

fn host_link(units: &[u16], atom: Range<usize>, word: usize) -> Option<Range<usize>> {
    if atom.start > word && units[atom.start - 1] == AT {
        return None;
    }
    let domain = domain(units, atom.clone())?;
    if !is_known(&units[domain.clone()]) {
        return None;
    }
    let mut end = domain.end;
    if end < atom.end {
        return Some(unprefixed(units, domain));
    }
    if units.get(end) == Some(&COLON) {
        let digits = run(&units[end + 1..], DIGIT);
        let port = end + 1 + digits;
        if (1..=5).contains(&digits) && (port == units.len() || host(units, port, false).is_none()) {
            end = port;
        }
    }
    if matches!(units.get(end), Some(&(HASH | SLASH | QUESTION))) {
        end = tail_end(units, end, false);
    }
    Some(unprefixed(units, domain.start..end))
}

fn unprefixed(units: &[u16], link: Range<usize>) -> Range<usize> {
    let prefix = run_of_hebrew(&units[link.clone()]);
    let next = link.start + prefix + 1;
    let prefixed = prefix > 0 && units.get(next - 1) == Some(&MINUS) && host(units, next, false).is_some() && run_of_hebrew(&units[next..link.end]) == 0;
    if prefixed { next..link.end } else { link }
}

fn run_of_hebrew(units: &[u16]) -> usize {
    units.iter().take_while(|&&unit| (0x0591..=0x05F4).contains(&unit) && unit != 0x05BE).count()
}

fn domain(units: &[u16], atom: Range<usize>) -> Option<Range<usize>> {
    let end = atom.end - units[atom.clone()].iter().rev().take_while(|&&unit| unit == MINUS).count();
    let mut start = atom.start;
    let (mut first, mut last, mut count) = (start, start, 0);
    loop {
        let label = units[start..end].iter().take_while(|&&unit| unit != DOT).count();
        let stop = start + label;
        if label > 0 {
            host(&units[..stop], start, false)?;
            if !is_host_end(units, start..stop) {
                return None;
            }
            if count == 0 {
                first = start;
            }
            last = stop;
            count += 1;
        } else {
            if count > 1 {
                break;
            }
            count = 0;
        }
        if stop >= end {
            break;
        }
        start = stop + 1;
    }
    (count > 1).then_some(first..last)
}

fn is_known(domain: &[u16]) -> bool {
    let zone = domain.iter().rposition(|&unit| unit == DOT).map_or(0, |dot| dot + 1);
    let name = &domain[zone..];
    if name.iter().all(|&unit| unit < 0x80) {
        if name.len() <= 8 {
            let code = name.iter().fold(0, |code, &unit| code << 8 | u64::from(unit));
            let lower = code | 0x2020_2020_2020_2020 >> (64 - 8 * name.len());
            if ZONES.binary_search(&code).is_ok() || ZONES_IN_ANY_CASE.contains(&lower) {
                return true;
            }
        }
    } else if OTHER_ZONES.iter().any(|zone| zone.encode_utf16().eq(name.iter().copied())) {
        return true;
    }
    zone > 4 && domain[3] == DOT && same_letters(&domain[..3], b"www")
}

fn tail_end(units: &[u16], start: usize, query: bool) -> usize {
    trimmed(units, start..tail_stop(units, start, query), true)
}

fn tail_stop(units: &[u16], start: usize, query: bool) -> usize {
    let mut open = Vec::new();
    for (i, &unit) in units.iter().enumerate().skip(start) {
        if !is(unit, BRACKET) {
            continue;
        }
        if query && (unit == COMMA || opens(unit)) {
            let letters = run(&units[i + 1..], ALPHANUMERIC);
            if letters > 0 && has_scheme_mark(units, i + 1 + letters) {
                return i;
            }
        }
        if let Some(opening) = opening(unit) {
            if open.pop() != Some(opening) {
                return i;
            }
        } else if opens(unit) {
            open.push(unit);
        }
    }
    units.len()
}

fn trimmed(units: &[u16], tail: Range<usize>, sentence_marks: bool) -> usize {
    let is_trailing = |unit| match unit {
        33 | 39 | 40 | 44 | 46 | 58 | 59 | 63 | 91 | 123 | 0x2019 | 0x2026 => true,
        0x05C3
        | 0x060C
        | 0x061B
        | 0x061F
        | 0x06D4
        | 0x0700
        | 0x0964
        | 0x0965
        | 0x0F0D..=0x0F0E
        | 0x104A..=0x104B
        | 0x1362..=0x1368
        | 0x166E
        | 0x17D4..=0x17D5
        | 0x1803
        | 0x1809
        | 0x2020..=0x2021
        | 0xA4FF => sentence_marks,
        _ => false,
    };
    tail.end - units[tail].iter().rev().take_while(|&&unit| is_trailing(unit)).count()
}

fn atom_end(units: &[u16], start: usize) -> usize {
    let mut end = start;
    let mut label = None;
    let mut follows_base = false;
    while end < units.len() {
        if label.is_none_or(|script| script == Script::Spaced) {
            let run = &units[end..end + run(&units[end..], HOST)];
            let last = run.iter().rposition(|&unit| unit == DOT);
            if units.get(end + run.len()).is_none_or(|&unit| unit < 0x80) {
                return end + run.len();
            }
            let tail = last.map_or(run, |dot| &run[dot + 1..]);
            if tail.iter().any(|&unit| is_letter(unit)) {
                label = Some(Script::Spaced);
            } else if last.is_some() {
                label = None;
            }
            follows_base = run.last().map_or(follows_base, |&unit| is_alphanumeric(unit));
            end += run.len();
        }
        let unit = units[end];
        if unit == DOT {
            label = None;
            follows_base = false;
            end += 1;
        } else if unit == MINUS || unit == UNDERSCORE {
            follows_base = false;
            end += 1;
        } else {
            let Some(letter) = host(units, end, follows_base) else { break };
            if letter.script.is_some() {
                if label.is_some() && label != letter.script {
                    break;
                }
                label = letter.script;
            }
            follows_base = true;
            end += letter.width;
        }
    }
    end
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Spaced,
    Unspaced,
    Supplementary,
}

struct Letter {
    script: Option<Script>,
    width: usize,
}

#[inline]
fn host(units: &[u16], index: usize, after_base: bool) -> Option<Letter> {
    let unit = units[index];
    if unit < 0x80 {
        let script = (!is_digit(unit)).then_some(Script::Spaced);
        return is_alphanumeric(unit).then_some(Letter { script, width: 1 });
    }
    other_host(units, index, after_base)
}

fn other_host(units: &[u16], index: usize, after_base: bool) -> Option<Letter> {
    let letter = char::decode_utf16(units[index..].iter().take(2).copied()).next()?.ok()?;
    let (value, width) = (u32::from(letter), letter.len_utf16());
    let common = match value {
        0x400..=0x481 | 0x48A..=0x52F => Some(Script::Spaced),
        0x3041..=0x3096 | 0x30A1..=0x30FA | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3 => Some(Script::Unspaced),
        _ => None,
    };
    if common.is_some() {
        return Some(Letter { script: common, width });
    }
    if unicode::is_mark(value) {
        return after_base.then_some(Letter { script: None, width });
    }
    let script = match value {
        _ if !letter.is_alphabetic() => {
            return unicode::is_digit(value).then_some(Letter { script: None, width });
        }
        0x10000.. => Script::Supplementary,
        0x2E80.. => Script::Unspaced,
        _ => Script::Spaced,
    };
    Some(Letter { script: Some(script), width })
}

fn is_host_end(units: &[u16], label: Range<usize>) -> bool {
    let last = label.end - 1;
    let is_pair =
        last > label.start && (0xDC00..0xE000).contains(&units[last]) && (0xD800..0xDC00).contains(&units[last - 1]);
    let lead = if is_pair { last - 1 } else { last };
    host(&units[..label.end], lead, lead > label.start).is_some()
}

fn is_mail_letter(units: &[u16], index: usize, after_base: bool) -> bool {
    units[index] < 0x2E80 && host(&units[..=index], index, after_base).is_some()
}

fn is_mail_unit(units: &[u16], index: usize, start: usize) -> bool {
    match units[index] {
        unit @ 0..0x80 => is(unit, MAIL),
        _ => {
            let after_base = index > start && is_mail_letter(units, index - 1, true);
            is_mail_letter(units, index, after_base)
        }
    }
}

const HASH: u16 = 35;
const PERCENT: u16 = 37;
const COMMA: u16 = 44;
const MINUS: u16 = 45;
const DOT: u16 = 46;
const SLASH: u16 = 47;
const COLON: u16 = 58;
const QUESTION: u16 = 63;
const AT: u16 = 64;
const SQUARE: u16 = 91;
const UNDERSCORE: u16 = 95;

fn has_scheme_mark(units: &[u16], index: usize) -> bool {
    units.len() > index + 2 && units[index..index + 3] == [COLON, SLASH, SLASH]
}

fn same_letters(units: &[u16], name: &[u8]) -> bool {
    units.iter().zip(name).all(|(&unit, &letter)| {
        let unit = if (65..=90).contains(&unit) { unit | 32 } else { unit };
        unit == u16::from(letter)
    })
}

const BREAK: u8 = 1;
const DIGIT: u8 = 2;
const LETTER: u8 = 4;
const ALPHANUMERIC: u8 = DIGIT | LETTER;
const LABEL: u8 = 8;
const HOST: u8 = ALPHANUMERIC | LABEL;
const NAME: u8 = 16;
const MAIL: u8 = ALPHANUMERIC | NAME;
const BRACKET: u8 = 32;
const SIGN: u8 = 64;
const ASCII: [u8; 128] = {
    let mut classes = [0; 128];
    let mut unit = 0;
    while unit < 128 {
        classes[unit] = match unit as u8 {
            0..=32 | b'"' | b'<' | b'>' | b'`' | 127 => BREAK,
            b'0'..=b'9' => DIGIT,
            b'a'..=b'z' | b'A'..=b'Z' => LETTER,
            b'-' | b'.' | b'_' => LABEL | NAME,
            b'#' | b'%' | b'&' | b'\'' | b'+' => NAME,
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' => BRACKET,
            b'@' => SIGN,
            _ => 0,
        };
        unit += 1;
    }
    classes
};

#[inline]
fn is(unit: u16, class: u8) -> bool {
    ASCII.get(usize::from(unit)).is_some_and(|found| found & class != 0)
}

#[inline]
fn run(units: &[u16], class: u8) -> usize {
    units.iter().take_while(|&&unit| is(unit, class)).count()
}

fn is_digit(unit: u16) -> bool {
    is(unit, DIGIT)
}

fn is_letter(unit: u16) -> bool {
    is(unit, LETTER)
}

fn is_alphanumeric(unit: u16) -> bool {
    is(unit, ALPHANUMERIC)
}

fn opens(unit: u16) -> bool {
    matches!(unit, 40 | 91 | 123)
}

fn opening(unit: u16) -> Option<u16> {
    match unit {
        41 => Some(40),
        93 => Some(91),
        125 => Some(123),
        _ => None,
    }
}

fn word_length(units: &[u16]) -> usize {
    units.iter().take_while(|&&unit| !is_break(unit)).count()
}

#[inline]
fn is_break(unit: u16) -> bool {
    if unit < 0x80 { is(unit, BREAK) } else { is_rare_break(unit) }
}

fn is_rare_break(unit: u16) -> bool {
    matches!(unit, 0x80..=0xA0 | 0xAB | 0xBB | 0x1680 | 0x2000..=0x200C | 0x200E | 0x200F | 0x201C..=0x201F
        | 0x2028..=0x202F | 0x2039 | 0x203A | 0x205F..=0x2064 | 0x2066..=0x2069 | 0x3000..=0x3020
        | 0xFE30..=0xFE4F | 0xFEFF..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_with_a_dot_a_colon_or_an_at_sign_inside_are_scanned() {
        let text = "Привет, see you at noon. The page is example.com/a, mail john@example.com or open tg:// and x: now (10:30)!";
        let units: Vec<u16> = text.encode_utf16().collect();
        let words = words_with_a_mark(&units).map(|word| String::from_utf16(&units[word]).unwrap());
        assert_eq!(words.collect::<Vec<_>>(), ["example.com/a,", "john@example.com", "tg://", "(10:30)!"]);
    }
}
