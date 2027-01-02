use crate::{
    INDEXES, VALUES, character_length,
    characters::grapheme_extend,
    combining_class, decompose,
    search_data::{special, width, word_start},
};
use std::sync::LazyLock;

const CUTOFF: usize = 0x510;
const EXTRA_START: u32 = 0x1e00;
const EXTRA_END: u32 = 0x2300;
const TABLE_LEN: usize = CUTOFF + (EXTRA_END - EXTRA_START) as usize;

const fn base_index(scalar: u32) -> Option<usize> {
    match scalar {
        0..0x510 => Some(scalar as usize),
        0x1e00..0x2300 => Some(CUTOFF + (scalar - EXTRA_START) as usize),
        _ => None,
    }
}

static BASES: [u16; TABLE_LEN] = {
    let mut bases = [0; TABLE_LEN];
    let mut i = 0;
    while i < INDEXES.len() {
        let [a, b, c, d, low, high, _] = INDEXES[i];
        let first = u32::from_le_bytes(VALUES[u16::from_le_bytes([low, high]) as usize]);
        if first < CUTOFF as u32 {
            let index = base_index(u32::from_le_bytes([a, b, c, d])).expect("extend the search base ranges");
            bases[index] = first as u16;
        }
        i += 1;
    }
    bases
};

fn search_base(c: char) -> char {
    match base_index(c as u32).map(|i| BASES[i]) {
        None | Some(0) => c,
        Some(base) => char::from_u32(u32::from(base)).unwrap(),
    }
}

static SINGLE_FOLD: LazyLock<[u16; TABLE_LEN]> = LazyLock::new(|| {
    let mut table = [0u16; TABLE_LEN];
    for scalar in (0x80..CUTOFF as u32).chain(EXTRA_START..EXTRA_END) {
        let Some(c) = char::from_u32(scalar) else { continue };
        let Some(index) = base_index(scalar) else { continue };
        let base = search_base(c);
        if base.is_ascii() {
            table[index] = u16::from(base.to_ascii_lowercase() as u8);
            continue;
        }
        if let Some(mapped) = special(base) {
            let mut chars = mapped.chars();
            if let (Some(first), None) = (chars.next(), chars.next())
                && (first as usize) < CUTOFF
            {
                table[index] = first as u16;
            }
            continue;
        }
        let mut lower = base.to_lowercase();
        let first = lower.next().unwrap();
        if (first as usize) < CUTOFF && lower.len() == 0 {
            table[index] = first as u16;
        }
    }
    table
});

static WORD_STARTERS_BELOW_CUTOFF: LazyLock<[bool; CUTOFF]> = LazyLock::new(|| {
    let mut flags = [false; CUTOFF];
    for (scalar, slot) in flags.iter_mut().enumerate() {
        if let Some(c) = char::from_u32(scalar as u32) {
            *slot = word_start(c);
        }
    }
    flags
});

fn foundation_class(c: char) -> u8 {
    if matches!(
        c as u32,
        0x897
            | 0x1acf..=0x1add
            | 0x1ae0..=0x1aeb
            | 0x10d69..=0x10d6d
            | 0x10efa..=0x10efb
            | 0x113ce..=0x113d0
            | 0x1612f
            | 0x1e5ee..=0x1e5ef
            | 0x1e6e3
            | 0x1e6e6
            | 0x1e6ee..=0x1e6ef
            | 0x1e6f5
    ) {
        0
    } else {
        combining_class(c)
    }
}

#[inline(always)]
fn cannot_extend_before(next_lead: u8) -> bool {
    matches!(next_lead, 0..=0xcb | 0xd0..=0xd1)
}

#[inline]
fn skip_extending(input: &str, mut index: usize) -> usize {
    let bytes = input.as_bytes();
    while index < bytes.len() && !cannot_extend_before(bytes[index]) {
        let mut chars = input[index..].chars();
        let Some(c) = chars.next() else { break };
        if !grapheme_extend(c) {
            break;
        }
        index += c.len_utf8();
    }
    index
}

pub fn search_fold(input: &str) -> String {
    if input.is_ascii() {
        return input.to_ascii_lowercase();
    }
    let bytes = input.as_bytes();
    let fold_table = &*SINGLE_FOLD;
    let mut output = String::with_capacity(input.len());
    let mut cluster = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let b0 = bytes[index];
        if b0 < 0x80 {
            if b0 == 0 {
                output.push('\0');
                index += 1;
                continue;
            }
            let start = index;
            index += 1;
            while index < bytes.len() && matches!(bytes[index], 1..=0x7f) {
                index += 1;
            }
            let out_start = output.len();
            output.push_str(&input[start..index]);
            output[out_start..].make_ascii_lowercase();
            if index < bytes.len() && !cannot_extend_before(bytes[index]) {
                index = skip_extending(input, index);
            }
            continue;
        }
        if b0 < 0xd5 {
            let b1 = bytes[index + 1];
            let scalar = (u32::from(b0 & 0x1f) << 6) | u32::from(b1 & 0x3f);
            if (scalar as usize) < CUTOFF {
                let mapped = fold_table[scalar as usize];
                if mapped != 0 {
                    output.push(char::from_u32(u32::from(mapped)).unwrap());
                    index += 2;
                    if index < bytes.len() && !cannot_extend_before(bytes[index]) {
                        index = skip_extending(input, index);
                    }
                    continue;
                }
            }
        }
        let mut chars = input[index..].chars();
        let raw = chars.next().unwrap();
        index += raw.len_utf8();
        let c = if raw >= '\u{ff01}' { width(raw) } else { raw };
        if let Some(slot) = base_index(c as u32) {
            let mapped = fold_table[slot];
            if mapped != 0 {
                output.push(char::from_u32(u32::from(mapped)).unwrap());
                if index < bytes.len() && !cannot_extend_before(bytes[index]) {
                    index = skip_extending(input, index);
                }
                continue;
            }
        }
        let base = search_base(c);
        if base.is_ascii() {
            output.push(base.to_ascii_lowercase());
            if index < bytes.len() && !cannot_extend_before(bytes[index]) {
                index = skip_extending(input, index);
            }
            continue;
        }
        if let Some(value) = special(base) {
            cluster.extend(value.chars());
        } else {
            let mut lower = base.to_lowercase();
            let first = lower.next().unwrap();
            if first < '\u{510}' && lower.len() == 0 {
                output.push(first);
                if index < bytes.len() && !cannot_extend_before(bytes[index]) {
                    index = skip_extending(input, index);
                }
                continue;
            }
            cluster.push(first);
            cluster.extend(lower);
        }
        let mut unchanged = cluster.as_slice() == [raw] && raw == c && base == c;
        let keep = cluster.last().is_some_and(|&v| v >= '\u{510}');
        while index < bytes.len() && !cannot_extend_before(bytes[index]) {
            let Some(mark) = input[index..].chars().next() else { break };
            if !grapheme_extend(mark) {
                break;
            }
            index += mark.len_utf8();
            if keep && (!unchanged || mark >= '\u{510}') {
                decompose(mark, foundation_class(mark), |v, _| cluster.extend(char::from_u32(v)));
            }
            unchanged = false;
        }
        if cluster.len() > 1 {
            let start = cluster.iter().rposition(|&v| !grapheme_extend(v)).unwrap_or(0);
            cluster[start..].sort_by_key(|&v| foundation_class(v));
        }
        output.extend(cluster.drain(..));
    }
    output
}

pub fn search_words(text: &str) -> Vec<String> {
    if text.is_ascii() {
        return text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
    }
    let folded = search_fold(text);
    if folded.is_ascii() {
        return folded
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let bytes = folded.as_bytes();
    let starters = &*WORD_STARTERS_BELOW_CUTOFF;
    let mut words = Vec::new();
    let mut start = 0;
    let mut offset = 0;
    while offset < bytes.len() {
        let b0 = bytes[offset];
        if b0 < 0x80 && (offset + 1 == bytes.len() || cannot_extend_before(bytes[offset + 1])) {
            if !b0.is_ascii_alphanumeric() {
                if start < offset {
                    words.push(folded[start..offset].to_owned());
                }
                offset += 1;
                start = offset;
            } else {
                offset += 1;
                while offset < bytes.len()
                    && bytes[offset].is_ascii_alphanumeric()
                    && (offset + 1 == bytes.len() || cannot_extend_before(bytes[offset + 1]))
                {
                    offset += 1;
                }
            }
            continue;
        }
        if matches!(b0, 0xc2..=0xcb | 0xce..=0xd1)
            && (offset + 2 == bytes.len() || cannot_extend_before(bytes[offset + 2]))
        {
            let scalar = ((usize::from(b0 & 0x1f)) << 6) | usize::from(bytes[offset + 1] & 0x3f);
            if !starters[scalar] {
                if start < offset {
                    words.push(folded[start..offset].to_owned());
                }
                start = offset + 2;
            }
            offset += 2;
            continue;
        }
        let len = character_length(&folded[offset..]);
        let g = &folded[offset..offset + len];
        if !g.starts_with(word_start) {
            if start < offset {
                words.push(folded[start..offset].to_owned());
            }
            start = offset + len;
        }
        offset += len;
    }
    if start < offset {
        words.push(folded[start..].to_owned());
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_bases_match_the_first_canonical_scalar_below_the_cutoff() {
        for &[a, b, c, d, ..] in INDEXES {
            let c = char::from_u32(u32::from_le_bytes([a, b, c, d])).unwrap();
            let mut first = None;
            decompose(c, foundation_class(c), |v, _| {
                first.get_or_insert(v);
            });
            let expected = first.filter(|&v| v < 0x510).and_then(char::from_u32).unwrap_or(c);
            assert_eq!(search_base(c), expected, "{c:?}");
        }
        assert_eq!(search_fold("Й\u{301} ᾈ Ḟ ≠ 각"), "и α f = 각");
    }

    #[test]
    fn lead_byte_extend_filter_never_skips_grapheme_extend_scalars() {
        for code in 0..=0x10ffffu32 {
            let Some(c) = char::from_u32(code) else { continue };
            let mut utf8 = [0u8; 4];
            let encoded = c.encode_utf8(&mut utf8);
            if cannot_extend_before(encoded.as_bytes()[0]) {
                assert!(!grapheme_extend(c), "U+{code:04X}");
            }
        }
    }

    #[test]
    fn ascii_words_and_mixed_names_follow_the_same_search_rules() {
        assert_eq!(search_words("@Dev_Team-42\r\nRust"), ["dev", "team", "42", "rust"]);
        assert!(search_words(" \r\n._#\0").is_empty());
        assert_eq!(search_words("Андрей Pe\u{301}trov Ａ\u{301}ＢＣ"), ["андреи", "petrov", "abc"]);
        assert_eq!(search_fold("Z\u{301}\u{308}É\0\u{301}A"), "ze\0\u{301}a");
        assert_eq!(search_fold("A\u{fe0f}\u{20e3}中\u{301}"), "a中");
    }

    #[test]
    fn foundation_search_does_not_apply_general_compatibility_decomposition() {
        assert_eq!(search_fold("ẞ ① ㍿ ﬁ Σςσ İ ı"), "ss ① ㍿ fi σσσ i ı");
        assert_eq!(search_words("ÉMILE (Zoë) ﾃｽﾄ ＡＢＣ"), ["emile", "zoe", "テスト", "abc"]);
        assert_eq!(search_words("㍿ #team_news-2026"), ["team", "news", "2026"]);
    }

    #[test]
    fn foundation_preserves_order_around_new_unicode_marks() {
        let text = "\u{2460}\u{a8e7}\u{1612f}\u{afc}\u{1bf2}";
        assert_eq!(search_fold(text), text);
        assert_eq!(search_words(text), [text]);
        assert_eq!(search_fold("ẞ\u{10d6a}\u{e01e2}\u{111bb}\u{11f36}a"), "ss\u{10d6a}\u{e01e2}\u{111bb}\u{11f36}a");
    }

    #[test]
    fn marks_depend_on_the_base_and_the_position_in_the_cluster() {
        assert_eq!(search_fold("e\u{301} АНДРЕЙ Ёлкин"), "e андреи елкин");
        assert_eq!(search_fold("हिन्दी ก้ カ\u{3099} ｶﾞ"), "हिन्दी ก้ カ\u{3099} カﾞ");
        assert_eq!(search_fold("א\u{362} इ\u{1dd5}\u{20d8}"), "א इ\u{20d8}\u{1dd5}");
    }
}
