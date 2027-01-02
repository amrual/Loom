use loom_strings::{canonical, characters, is_emoji};
use loom_text_tools::{Kind, WordPart, kind, without_spaces};
use std::ops::Range;

pub fn holds(start: isize, length: isize, limit: isize) -> bool {
    start >= 0 && start <= limit && length >= 0 && length <= limit - start
}

pub fn copy(text: &str, range: Range<usize>, utf16: bool) -> Option<&str> {
    if !utf16 {
        return text.get(range);
    }
    let mut low = None;
    let mut units = 0;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), '\0')))
    {
        if units == range.start {
            low = Some(i);
        }
        if units == range.end {
            return text.get(low?..i);
        }
        if units > range.end {
            break;
        }
        units += c.len_utf16();
    }
    None
}

pub fn paragraph(text: &str, offset: usize, utf16: bool) -> Range<usize> {
    let size = |c: char| if utf16 { c.len_utf16() } else { c.len_utf8() };
    let mut start = 0;
    let mut end = 0;
    for c in text.chars() {
        if matches!(c, '\n' | '\u{2029}') {
            if offset < end { return start..end; }
            start = end + size(c);
            if offset < start { return start..start; }
        }
        end += size(c);
    }
    if offset >= end { end..end } else { start..end }
}

pub fn dictionary_word(text: &str, at: usize, utf16: bool, words: impl Fn(&str) -> Vec<usize>) -> Option<Range<usize>> {
    let run = word(text, at, utf16)?;
    let Some(shown) = copy(text, run.clone(), utf16).filter(|shown| without_spaces(shown)) else { return Some(run) };
    let mut cuts = words(shown).into_iter().peekable();
    let (mut found, mut end, mut units) = (run.clone(), run.start, 0);
    for letter in characters(shown) {
        while cuts.next_if(|&cut| cut < units).is_some() {}
        if cuts.next_if_eq(&units).is_some() {
            if end > at {
                found.end = end;
                break;
            }
            found.start = end;
        }
        let length = letter.encode_utf16().count();
        units += length;
        end += if utf16 { length } else { letter.len() };
    }
    Some(found)
}

fn word(text: &str, at: usize, utf16: bool) -> Option<Range<usize>> {
    fn classify(s: &str, first: char) -> WordPart<'_> {
        WordPart::classified(s, first.is_alphabetic(), first.is_numeric())
    }

    let mut parts = characters(text).peekable();
    let mut previous = None;
    let mut start = 0;
    let mut end = 0;
    let mut inside = false;
    while let Some(text) = parts.next() {
        let mut scalars = text.chars();
        let mut c = scalars.next()?;
        let part = classify(text, c);
        let cluster = end;
        if text.len() > 1 && !c.is_alphanumeric() && is_emoji(text) {
            if inside {
                return Some(start..end);
            }
            end += if utf16 { text.encode_utf16().count() } else { text.len() };
            if at < end {
                return Some(cluster..end);
            }
            start = end;
            previous = Some(part);
            continue;
        }
        loop {
            let next = if utf16 {
                end + c.len_utf16()
            } else {
                cluster + part.text.len()
            };
            let special = c == '\u{fffd}'
                || c.is_alphanumeric()
                || !c.is_ascii() && kind(c) == Kind::Word;
            if special
                || end == cluster
                    && part.is_word(
                        previous,
                        parts
                            .peek()
                            .and_then(|s| Some(classify(s, s.chars().next()?))),
                    )
            {
                if !utf16 && start == end {
                    start = cluster;
                }
                inside |= at < next;
            } else {
                if inside {
                    return Some(start..end);
                }
                let alone = end == cluster && !scalars.clone().any(char::is_alphanumeric);
                let whole = if alone {
                    cluster + if utf16 { text.encode_utf16().count() } else { text.len() }
                } else {
                    next
                };
                if at < whole {
                    return Some(end..whole);
                }
                start = whole;
                if alone {
                    end = whole;
                    break;
                }
            }
            end = next;
            let Some(next) = scalars.next() else { break };
            c = next;
        }
        previous = Some(part);
    }
    if inside {
        Some(start..end)
    } else if utf16 {
        None
    } else {
        Some(end..end)
    }
}

fn fold(cluster: &str, out: &mut String) {
    if let [byte] = cluster.as_bytes() {
        out.push(byte.to_ascii_lowercase() as char);
        return;
    }
    let start = out.len();
    for c in canonical(cluster).chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ς' => out.push('σ'),
            'µ' => out.push('μ'),
            'և' | '\u{fb00}'..='\u{fb06}' | '\u{fb13}'..='\u{fb17}' => {
                out.extend(c.to_uppercase().flat_map(char::to_lowercase));
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    if let std::borrow::Cow::Owned(normalized) = canonical(&out[start..]) {
        out.truncate(start);
        out.push_str(&normalized);
    }
}

pub fn matches(text: &str, query: &str, mut emit: impl FnMut(Range<usize>)) {
    if query.is_empty() || text.is_empty() {
        return;
    }
    if text.is_ascii() && query.is_ascii() {
        for (at, found) in text
            .to_ascii_lowercase()
            .match_indices(&query.to_ascii_lowercase())
        {
            emit(at..at + found.len());
        }
        return;
    }
    let mut needle = String::new();
    for cluster in characters(query) {
        fold(cluster, &mut needle);
    }
    if needle.is_empty() {
        return;
    }
    let mut source = String::with_capacity(text.len());
    let mut boundaries = vec![(0, 0)];
    let mut units = 0;
    for cluster in characters(text) {
        units += cluster.encode_utf16().count();
        fold(cluster, &mut source);
        boundaries.push((source.len(), units));
    }
    let (mut start, mut base) = (0, 0);
    let mut hits = source.match_indices(&needle);
    while let Some((offset, _)) = hits.next() {
        let from = base + offset;
        let to = from + needle.len();
        while boundaries[start].0 < from {
            start += 1;
        }
        let mut end = start;
        while boundaries[end].0 < to {
            end += 1;
        }
        if boundaries[start].0 == from && boundaries[end].0 == to {
            emit(boundaries[start].1..boundaries[end].1);
            start = end;
        } else {
            start += usize::from(boundaries[start].0 == from);
            base = boundaries[start].0;
            hits = source[base..].match_indices(&needle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triple_click_stops_at_a_paragraph_separator() {
        for utf16 in [false, true] {
            let size = |text: &str| if utf16 { text.encode_utf16().count() } else { text.len() };
            for (before, after) in [("one", "two"), ("אבג", "דה"), ("𠮷", "x")] {
                let text = format!("{before}\u{2029}{after}");
                let first = size(before);
                let second = first + size("\u{2029}");
                assert_eq!(paragraph(&text, 0, utf16), 0..first);
                assert_eq!(paragraph(&text, second, utf16), second..size(&text));
                assert_eq!(paragraph(&text, size(&text), utf16), size(&text)..size(&text));
            }
            for text in ["one\u{2028}two", "one two"] {
                assert_eq!(paragraph(text, 0, utf16), 0..size(text), "{text}");
            }
            let edges = "\u{2029}a\u{2029}";
            let a = size("\u{2029}");
            assert_eq!(paragraph(edges, a, utf16), a..a + 1);
        }
    }

    #[test]
    fn a_double_click_keeps_words_separate_from_symbols_outside_the_basic_plane() {
        for utf16 in [false, true] {
            let size = |text: &str| if utf16 { text.encode_utf16().count() } else { text.len() };
            for symbol in ["𝄞", "🀰", "𝄞𝄞"] {
                let text = format!("one{symbol}two");
                let end = 3 + size(symbol);
                assert_eq!(word(&text, 0, utf16), Some(0..3), "{text}");
                assert_eq!(word(&text, end, utf16), Some(end..size(&text)), "{text}");
                let clicked = copy(&text, word(&text, 3, utf16).unwrap(), utf16).unwrap();
                assert!(clicked.starts_with('𝄞') || clicked == symbol, "{clicked}");
                assert!(!clicked.contains(['e', 't']), "{clicked}");
            }
            for text in ["one𠮷two", "one𝐀two", "one𝟏two"] {
                assert_eq!(word(text, 0, utf16), Some(0..size(text)), "{text}");
            }
        }
    }

    #[test]
    fn a_marked_delimiter_is_taken_once_and_leaves_the_next_word() {
        for utf16 in [false, true] {
            let size = |text: &str| if utf16 { text.encode_utf16().count() } else { text.len() };
            for mark in ["!\u{301}", ".\u{301}\u{302}", " \u{301}"] {
                let text = format!("foo{mark}bar");
                let end = 3 + size(mark);
                assert_eq!(word(&text, 0, utf16), Some(0..3), "{text}");
                assert_eq!(word(&text, 3, utf16), Some(3..end), "{text}");
                assert_eq!(word(&text, end, utf16), Some(end..size(&text)), "{text}");
                let leading = format!("{mark}bar");
                assert_eq!(word(&leading, size(mark), utf16), Some(size(mark)..size(&leading)), "{leading}");
            }
            assert_eq!(word("foo! bar", 3, utf16), Some(3..4));
            assert_eq!(word("e\u{301}t bar", 0, utf16), Some(0..size("e\u{301}t")));
        }
        for (text, before, taken) in [
            ("\u{600}123 x", "\u{600}", "123"),
            ("\u{6dd}\u{661}\u{662}", "\u{6dd}", "\u{661}\u{662}"),
            ("a\u{600}bc d", "a\u{600}", "bc"),
        ] {
            let at = before.encode_utf16().count();
            let end = at + taken.encode_utf16().count();
            for click in at..end {
                assert_eq!(word(text, click, true), Some(at..end), "{text}");
            }
        }
    }

    #[test]
    fn a_double_click_keeps_words_separate_from_adjacent_emoji() {
        for (before, emoji, after) in [
            ("Спасибо", "👍🏽", "тебе"),
            ("Thanks", "👨‍👩‍👧‍👦", "everyone"),
            ("אבג", "🇮🇱", "123"),
            ("ok", "❤️", "yes"),
        ] {
            let text = format!("{before}{emoji}{after}");
            for utf16 in [false, true] {
                let size = |text: &str| if utf16 { text.encode_utf16().count() } else { text.len() };
                let start = size(before);
                let end = start + size(emoji);
                for (at, expected) in [
                    (0, 0..start),
                    (start, start..end),
                    (end - 1, start..end),
                    (end, end..size(&text)),
                ] {
                    assert_eq!(
                        dictionary_word(&text, at, utf16, |_| vec![]),
                        Some(expected),
                        "{text} at {at}, UTF-16: {utf16}",
                    );
                }
            }
        }
    }

    #[test]
    fn double_click_stops_at_joiners_and_copies_whole_characters_on_desktop() {
        for (text, left, right, units_left, units_right) in [
            ("work👨‍💻home", "work", "home", 0..4, 9..13),
            ("می\u{200c}روم", "می\u{200c}", "روم", 0..2, 3..6),
            ("abc❤️def", "abc", "def", 0..3, 5..8),
        ] {
            let selected = |at| copy(text, word(text, at, false).unwrap(), false).unwrap();
            assert_eq!(selected(0), left);
            assert_eq!(selected(text.len() - 1), right);
            assert_eq!(word(text, 0, true), Some(units_left));
            assert_eq!(
                word(text, text.encode_utf16().count() - 1, true),
                Some(units_right)
            );
        }
    }

    #[test]
    fn a_word_of_a_text_without_spaces_ends_where_the_dictionary_cuts() {
        let words = |run: &str| match run {
            "我们明天去北京" => vec![0, 2, 4, 5, 7],
            "𠮷中文" => vec![0, 2, 4],
            "don't今天" => vec![0, 5, 7],
            "天\u{e33}好" => vec![0, 1, 3],
            other => panic!("{other}"),
        };
        for (text, wanted) in [
            ("(我们明天去北京)", vec!["(", "我们", "我们", "明天", "明天", "去", "北京", "北京", ")"]),
            ("𠮷中文 word", vec!["𠮷", "中文", "中文", " ", "word", "word", "word", "word"]),
            ("don't今天", vec!["don't", "don't", "don't", "don't", "don't", "今天", "今天"]),
            ("天\u{e33}好", vec!["天\u{e33}好"; 3]),
        ] {
            let mut unit = 0;
            for ((byte, letter), word) in text.char_indices().zip(wanted) {
                for (at, utf16) in [(byte, false), (unit, true)] {
                    let range = dictionary_word(text, at, utf16, words).unwrap();
                    assert_eq!(copy(text, range, utf16), Some(word), "{text} {at}");
                }
                unit += letter.len_utf16();
            }
        }
    }

    #[test]
    fn selections_keep_the_encoding_of_the_caller() {
        let text = "(l’e\u{301}té)\n🙂";
        for i in 1..7 {
            assert_eq!(word(text, i, true), Some(1..7));
        }
        assert_eq!(word("one,two", 3, false), Some(3..4));
        assert_eq!(word("1,234.5", 1, false), Some(0..7));
        assert_eq!(word(" x🙂y\u{fffd} ", 3, false), Some(2..6));
        assert_eq!(word(" x🙂y\u{fffd} ", 6, false), Some(6..10));
        assert_eq!(paragraph(text, 8, true), 9..9);
        assert_eq!(copy(text, 9..11, true), Some("🙂"));
        assert_eq!(copy(text, 9..10, true), None);
        assert_eq!(copy(text, 2..usize::MAX, false), None);
        assert!(!holds(isize::MAX, isize::MAX, isize::MAX));
    }

    #[test]
    fn find_keeps_whole_case_expansions_and_their_original_positions() {
        for (text, query, wanted) in [
            ("😀 Oﬃce oFFice", "office", vec![3..7, 8..14]),
            ("ofﬁce office", "oﬃce", vec![0..5, 6..12]),
            ("մն ﬓ", "մն", vec![0..2, 3..4]),
            ("և", "ԵՒ", vec![0..1]),
            ("sß", "ss", vec![1..2]),
            ("ﬃ", "fi", vec![]),
            ("ﬃ", "ff", vec![]),
            ("ı İ i", "I", vec![4..5]),
            ("µg", "μg", vec![0..2]),
            ("Μαΐου / ΜΑΪ́ΟΥ", "Μαΐου", vec![0..5, 8..15]),
        ] {
            let mut found = Vec::new();
            matches(text, query, |range| found.push(range));
            assert_eq!(found, wanted, "{text} / {query}");
        }
    }

    #[test]
    fn search_emits_original_nonoverlapping_utf16_ranges() {
        for (text, query, wanted) in [
            ("😀AaA", "aa", vec![2..4]),
            ("aaAA", "Aa", vec![0..2, 2..4]),
            ("E\u{301}té é", "É", vec![0..2, 3..4, 5..6]),
            ("Straße", "STRASSE", vec![0..6]),
            ("test", "", vec![]),
        ] {
            let mut results = vec![];
            matches(text, query, |r| results.push(r));
            assert_eq!(results, wanted);
        }
    }

    #[test]
    fn a_double_click_never_takes_a_part_of_a_keycap() {
        for (text, at, utf16, utf8) in [
            ("a1️⃣ b", 1, 0..4, 0..8),
            ("a 1️⃣", 2, 2..5, 2..9),
            ("1️⃣,2️⃣", 0, 0..3, 0..7),
        ] {
            assert_eq!(word(text, at, true), Some(utf16), "{text}");
            assert_eq!(word(text, at, false), Some(utf8), "{text}");
        }
    }

    #[test]
    fn find_counts_utf16_units_inside_one_segment_and_never_overlaps() {
        for (text, query, wanted) in [
            ("😀AaA", "", vec![]),
            ("😀AaA", "aa", vec![2..4]),
            ("aaAA", "aa", vec![0..2, 2..4]),
        ] {
            let mut found = Vec::new();
            matches(text, query, |range| found.push(range));
            assert_eq!(found, wanted, "{text} / {query}");
        }
    }
}
