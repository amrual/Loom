use loom_spelling::{Listed, WordList, in_turn, typed_at, widened, words};
use std::time::Duration;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn ignored_words_are_exact_and_learned_words_also_start_with_a_capital() {
    let (ignored, learned) = (
        units("loomy"),
        [units("мошина"), units("Name"), units("cafe\u{301}"), units("istanbul")],
    );
    let listed = Listed {
        ignored: &WordList::new(vec![&ignored]),
        learned: &WordList::new(learned.iter().map(Vec::as_slice).collect()),
    };
    for word in ["loomy", "мошина", "Мошина", "Name", "café", "Café", "istanbul", "İstanbul", "Istanbul"] {
        assert!(listed.contains(&units(word)), "{word}");
    }
    for word in ["Loomy", "МОШИНА", "МОшина", "name", "NAME", "cafe", "CAFÉ", ""] {
        assert!(!listed.contains(&units(word)), "{word}");
    }
    let empty = Listed {
        ignored: &WordList::new(Vec::new()),
        learned: &WordList::new(Vec::new()),
    };
    assert!(!empty.contains(&units("Loomy")));
}

#[test]
fn korean_words_keep_their_source_ranges_and_match_their_learned_spelling() {
    let syllables = units("한글");
    let jamo = units("\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}");
    let ignored = WordList::new(vec![&syllables]);
    let learned = WordList::new(vec![&jamo]);
    for spelling in [&jamo, &syllables, &units("하\u{11ab}글")] {
        let tokens = words(spelling, 0..spelling.len());
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].range, 0..spelling.len());
        assert!(ignored.contains(&tokens[0].letters));
        assert!(learned.contains(&tokens[0].letters));
    }
    assert!(!learned.contains(&units("한굴")));
}

#[test]
fn word_list_and_listed_normalize_decomposed_queries() {
    let composed_latin = units("café");
    let decomposed_latin = units("cafe\u{301}");
    let capitalized_decomposed = units("Cafe\u{301}");
    let syllables = units("한글");
    let jamo = units("\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}");
    let mixed = units("하\u{11ab}글");

    let mut list = WordList::new(vec![&decomposed_latin]);
    assert!(list.contains(&composed_latin));
    assert!(list.contains(&decomposed_latin));
    assert!(!list.insert(&decomposed_latin));

    let ignored = WordList::new(vec![&syllables]);
    let learned = WordList::new(vec![&composed_latin, &jamo]);
    let listed = Listed {
        ignored: &ignored,
        learned: &learned,
    };
    for word in [
        &decomposed_latin,
        &capitalized_decomposed,
        &jamo,
        &mixed,
        &syllables,
    ] {
        assert!(listed.contains(word));
    }
    assert!(!list.contains(&units("cafe")));
    assert!(!listed.contains(&units("한굴")));
    assert!(!listed.contains(&units("Cafe")));
}

#[test]
fn a_turn_is_widened_to_words_and_cut_after_a_word() {
    let text = units("one two-three, @four five");
    assert_eq!(widened(&text, 6..6, usize::MAX), 4..14);
    assert_eq!(widened(&text, 0..text.len(), usize::MAX), 0..25);
    assert_eq!(widened(&text, 0..25, 5), 0..14);
    assert_eq!(widened(&text, 0..25, 3), 0..3);
    let found = words(&text, 0..text.len());
    assert_eq!(typed_at(&found, 3), Some(0));
    assert_eq!(typed_at(&found, 4), Some(1));
    assert_eq!(typed_at(&found, 19), None);
    let mut checked = Vec::new();
    assert_eq!(in_turn(&found, Some(0), 0, 25, Duration::MAX, |word| checked.push(word.range.clone())), 25);
    assert_eq!(checked, [4..13, 21..25]);
    let slow = |_: &_| std::thread::sleep(Duration::from_millis(1));
    assert_eq!(in_turn(&found, None, 0, 25, Duration::ZERO, slow), 3);
    assert_eq!(in_turn(&found, None, 3, 25, Duration::ZERO, slow), found[1].range.end);
    assert_eq!(in_turn(&found[2..], None, 0, 25, Duration::ZERO, slow), 25);
}

#[test]
fn a_served_word_asks_its_parts_before_itself_and_keeps_a_dotted_word_apart() {
    let asked = |text: &str, right: &[&str]| {
        let letters = units(text);
        let found = words(&letters, 0..letters.len());
        let (mut asked, mut wrong) = (Vec::new(), Vec::new());
        for word in &found {
            word.misspellings(
                &mut wrong,
                true,
                || false,
                |piece| {
                    let piece = String::from_utf16_lossy(&piece.letters);
                    let accepts = right.contains(&piece.as_str());
                    asked.push(piece);
                    accepts
                },
            );
        }
        (asked.join(" "), wrong)
    };
    assert_eq!(asked("wrold-wide", &["wide"]), ("wrold wide wrold-wide".into(), std::iter::once(0..5).collect()));
    assert_eq!(asked("wrold-wide", &["wide", "wrold-wide"]), ("wrold wide wrold-wide".into(), vec![]));
    assert_eq!(asked("well-known", &["well", "known"]), ("well known well-known".into(), std::iter::once(0..10).collect()));
    assert_eq!(asked("pel·licula", &[]).1, [0..3, 4..10]);
    assert_eq!(asked("pel·licula", &["pel·licula"]).1, []);
}
