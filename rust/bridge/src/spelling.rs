#![forbid(unsafe_code)]

use crate::{DONE, LoomBridgeAnswer, REFUSED_ANSWER, bytes, find, keep};
use loom_spelling::{Check, QuoteMarks, Script, Speller, Surroundings, SystemChecker, Turn};
use std::{
    ops::Range,
    sync::{Arc, OnceLock, Weak},
    thread,
};

const MOST_GUESSES: usize = 8;

pub(crate) fn look(speller: u64, text: &[u16], turn: &Turn) -> Option<(Vec<Range<usize>>, bool)> {
    let check = checked(&find::<Speller>(speller)?, text, turn);
    let mut wrong = check.misspellings;
    wrong.extend(check.typed);
    Some((wrong, check.is_busy))
}

pub(crate) fn checked(speller: &Arc<Speller>, text: &[u16], turn: &Turn) -> Check {
    let check = speller.check(text, turn);
    if check.is_waiting {
        let speller = speller.clone();
        thread::spawn(move || tell(speller.run()));
    }
    check
}

pub(crate) type Search = OnceLock<(Vec<Vec<u16>>, Vec<u16>)>;
pub(crate) type Asked = Option<(Vec<u16>, Arc<Search>)>;

struct Promise(Weak<Search>);

impl Drop for Promise {
    fn drop(&mut self) {
        if let Some(search) = self.0.upgrade() {
            let _ = search.set(Default::default());
        }
    }
}

pub(crate) fn search(speller: Option<Arc<Speller>>, word: Vec<u16>) -> Arc<Search> {
    let search = Arc::new(Search::new());
    let promise = Promise(Arc::downgrade(&search));
    let _ = thread::Builder::new().spawn(move || {
        let (Some(speller), Some(search)) = (speller, promise.0.upgrade()) else { return };
        let (found, meant) = speller.corrections(&word, MOST_GUESSES);
        let _ = search.set((found, meant.unwrap_or_default()));
    });
    search
}

pub(crate) const SEARCHING: u32 = 0;
pub(crate) const ANSWERED: u32 = 1;
pub(crate) const FALLEN: u32 = 2;

pub(crate) fn lines(search: &Search) -> Vec<u32> {
    let Some((found, meant)) = search.get() else { return vec![SEARCHING] };
    let units = [meant].into_iter().chain(found).flat_map(|line| line.iter().map(|&unit| u32::from(unit)).chain([0x0A]));
    [ANSWERED].into_iter().chain(units).collect()
}

pub(crate) fn guesses(asked: &mut Asked, speller: u64, word: &[u16]) -> Vec<u32> {
    match asked {
        Some((known, search)) if known == word => {
            let found = lines(search);
            if found[0] == ANSWERED {
                *asked = None;
            }
            return found;
        }
        Some((_, search)) if search.get().is_none() => {}
        _ => *asked = Some((word.to_vec(), search(find(speller), word.to_vec()))),
    }
    vec![SEARCHING]
}

pub(crate) fn accept(speller: u64, word: &[u16], keeps: bool) -> Option<usize> {
    let speller = find::<Speller>(speller)?;
    let work = if keeps { speller.learn_word(word) } else { speller.ignore(word) };
    tell(work.faults);
    if work.jobs > 0 {
        thread::spawn(move || tell(speller.run()));
    }
    Some(work.revision)
}

pub fn open_speller(system: Option<Arc<dyn SystemChecker>>) -> u64 {
    keep(|_| 0, || Some(Speller::new(Surroundings::current(), system))).id
}

#[cfg(test)]
pub(crate) fn given(affixes: &[u8], words: &[u8]) -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Speller::of(Script::Latin, loom_spelling::Dictionary::read(affixes, words)?)))
}

#[cfg(test)]
pub(crate) fn check(speller: u64, text: Option<&[u16]>, turn: &Turn, waits: bool) -> LoomBridgeAnswer {
    numbers(|| {
        let text = text.filter(|text| u32::try_from(text.len()).is_ok())?;
        let speller = find::<Speller>(speller)?;
        let found = inspect(&speller, text, turn, waits);
        let typed = found.typed.map_or([u32::MAX; 2], |typed| [typed.start as u32, typed.end as u32]);
        let mut out = vec![found.revision as u32, found.is_waiting.into(), found.checked.start as u32, found.checked.end as u32, typed[0], typed[1]];
        out.extend(found.misspellings.iter().flat_map(|range| [range.start as u32, range.end as u32]));
        Some(out)
    })
}

pub(crate) fn inspect(speller: &Speller, text: &[u16], turn: &Turn, waits: bool) -> Check {
    if !waits { return speller.check(text, turn) }
    let (found, faults) = speller.settled(text, turn);
    tell(faults);
    found
}

fn tell(faults: Vec<String>) {
    for fault in faults {
        eprintln!("LoomDesktop: {fault}");
    }
}

pub(crate) fn numbers(work: impl FnOnce() -> Option<Vec<u32>>) -> LoomBridgeAnswer {
    bytes(|| Some(work()?.into_iter().flat_map(u32::to_le_bytes).collect()))
}

pub(crate) fn substitutions(letters: Option<&[u16]>, shift: usize, quotes: bool, dashes: bool, marks: Option<&[u16]>) -> LoomBridgeAnswer {
    bytes_or_empty(|| {
        let letters = letters.filter(|letters| u32::try_from(letters.len()).is_ok())?;
        let table = quote_marks(marks?)?;
        let marks = |script: Option<Script>| match script {
            None => table.first().map_or(PLAIN_MARKS, |entry| entry.2),
            Some(script) => table
                .iter()
                .find(|entry| entry.0 == Some(script))
                .or_else(|| table.iter().rev().find(|entry| entry.1))
                .or(table.first())
                .map_or(PLAIN_MARKS, |entry| entry.2),
        };
        let mut found = if quotes { loom_spelling::quotes(letters, marks) } else { Vec::new() };
        if dashes {
            found.extend(loom_spelling::dashes(letters));
        }
        let mut out = Vec::new();
        for change in found.iter().filter(|change| change.location >= shift) {
            let head = [change.is_dash.into(), change.location as u32, change.length as u32, change.replacement.len() as u32];
            let units = change.replacement.iter().map(|&unit| u32::from(unit));
            out.extend(head.into_iter().chain(units).flat_map(u32::to_le_bytes));
        }
        Some(out)
    })
}

const PLAIN_MARKS: QuoteMarks<'static> = QuoteMarks { open: &[0x201C], close: &[0x201D], inner_open: &[0x2018], inner_close: &[0x2019] };

fn quote_marks(mut data: &[u16]) -> Option<Vec<(Option<Script>, bool, QuoteMarks<'_>)>> {
    let mut table = Vec::new();
    while !data.is_empty() {
        let mut next = || {
            let (&count, rest) = data.split_first()?;
            let (mark, rest) = rest.split_at_checked(count.into())?;
            data = rest;
            Some(mark)
        };
        let tag = String::from_utf16(next()?).ok()?;
        let script = Script::of_tag(&tag);
        let english = tag.eq_ignore_ascii_case("en");
        table.push((script, english, QuoteMarks { open: next()?, close: next()?, inner_open: next()?, inner_close: next()? }));
    }
    Some(table)
}

fn bytes_or_empty(work: impl FnOnce() -> Option<Vec<u8>>) -> LoomBridgeAnswer {
    let Some(data) = work() else {
        return REFUSED_ANSWER;
    };
    if data.is_empty() {
        return LoomBridgeAnswer {
            id: 0,
            length: 0,
            state: DONE,
            reason: 0,
        };
    }
    bytes(|| Some(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FAILED, REFUSED, free};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn take(answer: LoomBridgeAnswer) -> Vec<u32> {
        assert_eq!(answer.state, DONE);
        let kept = find::<Vec<u8>>(answer.id).unwrap();
        assert!(free(answer.id));
        kept.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect()
    }

    fn found(search: &Search) -> (Vec<Vec<u16>>, Vec<u16>) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while search.get().is_none() && std::time::Instant::now() < end {
            thread::yield_now();
        }
        search.get().expect("the search never answered").clone()
    }

    fn lines(speller: u64, word: &str) -> String {
        let (guesses, meant) = found(&search(find(speller), units(word)));
        let lines = [meant].into_iter().chain(guesses.into_iter().take(1));
        lines.map(|line| String::from_utf16_lossy(&line) + "\n").collect()
    }

    #[test]
    fn typing_the_last_quote_around_a_question_mark_closes_the_pair() {
        let letters = units("“¿\"");
        let answer = substitutions(Some(&letters), 2, true, false, Some(&[]));
        assert_eq!(take(answer), [0, 2, 1, 1, 0x201D]);
    }

    #[test]
    fn typing_substitutions_resolve_quote_marks_from_language_tags_and_script_fallbacks() {
        let encode = |entries: &[(&str, &str, &str, &str, &str)]| -> Vec<u16> {
            let mut out = Vec::new();
            for &(tag, open, close, inner_open, inner_close) in entries {
                for field in [tag, open, close, inner_open, inner_close] {
                    let units = units(field);
                    out.push(units.len() as u16);
                    out.extend(units);
                }
            }
            out
        };
        let apply = |text: &str, entries: &[(&str, &str, &str, &str, &str)]| -> String {
            let mut letters = units(text);
            let marks = encode(entries);
            let rows = take(substitutions(Some(&letters), 0, true, false, Some(&marks)));
            let mut changes = Vec::new();
            let mut at = 0;
            while at + 4 <= rows.len() {
                let len = rows[at + 3] as usize;
                let replacement: Vec<u16> = rows[at + 4..at + 4 + len].iter().map(|&u| u as u16).collect();
                changes.push((rows[at + 1] as usize, rows[at + 2] as usize, replacement));
                at += 4 + len;
            }
            changes.sort_by_key(|change| std::cmp::Reverse(change.0));
            for (loc, len, rep) in changes {
                letters.splice(loc..loc + len, rep);
            }
            String::from_utf16(&letters).unwrap()
        };
        let ru_de = [
            ("ru", "«", "»", "„", "“"),
            ("de", "„", "“", "‚", "‘"),
            ("en", "“", "”", "‘", "’"),
        ];
        assert_eq!(apply("Sie sagt \"ja\"", &ru_de), "Sie sagt „ja“");
        assert_eq!(apply("Он сказал \"да\"", &[("en", "“", "”", "‘", "’"), ("ru", "«", "»", "„", "“")]), "Он сказал «да»");
        assert_eq!(apply("She says \"yes\"", &[("ru", "«", "»", "„", "“"), ("en", "“", "”", "‘", "’")]), "She says “yes”");
        assert_eq!(apply("👍 \"👍\"", &ru_de), "👍 «👍»");
        assert_eq!(apply("தமிழ் \"a\"", &[("ru", "«", "»", "„", "“"), ("en", "“", "”", "‘", "’")]), "தமிழ் “a”");
        assert_eq!(substitutions(Some(&units("\"a\"")), 0, true, false, Some(&[2, 0x0065])).state, REFUSED);
    }

    #[test]
    fn a_search_of_a_speller_that_is_gone_answers_with_nothing() {
        assert_eq!(found(&search(None, units("wrold"))), Default::default());
    }

    #[test]
    fn guesses_are_asked_once_and_given_once() {
        let speller = given(b"SET UTF-8\nTRY aehlorstw\n", b"2\nhello\nworld\n").id;
        let mut asked = None;
        find::<Speller>(speller).unwrap().settled(&units("wrold"), &Turn::whole(&units("wrold")));
        let world: Vec<u32> = [ANSWERED].into_iter().chain("world\nworld\n".encode_utf16().map(u32::from)).collect();
        assert_eq!(guesses(&mut asked, speller, &units("wrold")), [SEARCHING]);
        found(&asked.as_ref().unwrap().1);
        assert_eq!(guesses(&mut asked, speller, &units("wrold")), world);
        assert!(asked.is_none());
        assert_eq!(guesses(&mut asked, speller, &units("wrold")), [SEARCHING]);
        found(&asked.as_ref().unwrap().1);
        assert_eq!(guesses(&mut asked, speller, &units("helo")), [SEARCHING]);
        assert_eq!(asked.take().map(|(word, _)| word), Some(units("helo")));
        asked = Some((units("wrold"), Arc::default()));
        assert_eq!(guesses(&mut asked, speller, &units("helo")), [SEARCHING]);
        assert_eq!(asked.map(|(word, _)| word), Some(units("wrold")));
        assert!(free(speller));
    }

    #[test]
    fn a_speller_loads_checks_suggests_and_accepts() {
        let opened = given(b"SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n", b"3\nhello\nworld/S\nthe\n");
        let (speller, text) = (opened.id, units("hello worlds wrold world-wrold \u{43F}\u{440}\u{438}\u{432}\u{435}\u{442}"));
        let none = u32::MAX;
        let whole = |waits| take(check(speller, Some(&text), &Turn::whole(&text), waits));
        assert_eq!(whole(false), [0, 1, 0, 37, none, none]);
        assert_eq!(whole(false), [0, 0, 0, 37, none, none]);
        assert_eq!(whole(true), [1, 0, 0, 37, none, none, 13, 18, 25, 30]);
        assert_eq!(whole(false), whole(true));
        let typing = Turn { caret: 14, ..Turn::whole(&text) };
        assert_eq!(take(check(speller, Some(&text), &typing, false)), [1, 0, 0, 37, 13, 18, 25, 30]);
        for (word, expected) in [("wrold", "world\nworld\n"), ("Wrold", "\nWorld\n"), ("One, Wrold ", "\nWorld\n"), ("One. Wrold ", "World\nWorld\n"), ("a wrold, ", "world\nworld\n"), ("the :wrold: ", "\n"), ("the @wrold ", "\n"), ("", "\n")] {
            assert_eq!(lines(speller, word), expected, "{word}");
        }
        assert_eq!(accept(speller, &units("wrold"), false), Some(2));
        assert_eq!(accept(speller, &units("wrold"), true), Some(3));
        assert_eq!(whole(false)[6..], [19, 30]);
        assert!(free(speller));
        assert_eq!(accept(speller, &text, true), None);
        assert_eq!(found(&search(find(speller), text.clone())), Default::default());
        assert_eq!(check(speller, Some(&text), &Turn::whole(&text), true).state, REFUSED);
        assert_ne!(opened.state, FAILED);
    }
}
