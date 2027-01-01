mod samples;

use loom_spelling::{
    Dictionary, Report, Script, Speller, Surroundings, SystemChecker, Turn, keep_word, report,
};
use samples::{dictionary, english, russian};
use std::{
    collections::HashMap,
    env, fs,
    ops::Range,
    path::PathBuf,
    process,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn settle(speller: &Speller, mut jobs: usize) -> usize {
    let mut revision = speller.work(false).revision;
    while jobs > 0 {
        let work = speller.work(false);
        assert_eq!(work.faults, [""; 0]);
        jobs += work.jobs;
        jobs -= 1;
        revision = work.revision;
    }
    revision
}

fn ranges(speller: &Speller, given: &str) -> Vec<Range<usize>> {
    let letters = units(given);
    loop {
        let check = speller.check(&letters, &Turn::whole(&letters));
        if check.jobs == 0 {
            return check.misspellings;
        }
        settle(speller, check.jobs);
    }
}

fn marked(speller: &Speller, given: &str) -> Vec<String> {
    let letters = units(given);
    ranges(speller, given)
        .into_iter()
        .map(|range| text(&letters[range]))
        .collect()
}

fn guesses(speller: &Speller, word: &str, limit: usize) -> Vec<String> {
    speller
        .suggestions(&units(word), limit, false)
        .0
        .iter()
        .map(|word| text(word))
        .collect()
}

fn correction(speller: &Speller, word: &str, starts_sentence: bool) -> Option<String> {
    speller
        .suggestions(&units(word), 8, starts_sentence)
        .1
        .map(|word| text(&word))
}

fn latin(affixes: &str, words: &str) -> Speller {
    Speller::of(Script::Latin, dictionary(affixes, words))
}

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static LAST: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "loom-speller-{}-{}",
            process::id(),
            LAST.fetch_add(1, SeqCst)
        );
        let folder = env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        for (name, text) in files {
            fs::write(folder.join(name), text).unwrap();
        }
        Self(folder)
    }

    fn surroundings(&self, language: &str) -> Surroundings {
        let path = self.0.to_str().unwrap();
        let folders =
            ["DICPATH", "XDG_DATA_HOME", "XDG_DATA_DIRS", "LOCALAPPDATA"].map(|name| (name, path));
        Surroundings::new(folders.into_iter().chain([("LANG", language)]), path)
    }

    fn learned(&self) -> PathBuf {
        self.surroundings("").learned_words()
    }

    fn speller(&self) -> Speller {
        Speller::new(self.surroundings("en_US.UTF-8"), None)
    }

    fn served(&self, system: &Arc<Fake>) -> Speller {
        Speller::new(self.surroundings(""), Some(system.clone()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Fake {
    preferred: Vec<&'static str>,
    supported: Mutex<Vec<&'static str>>,
    right: Mutex<HashMap<&'static str, Vec<&'static str>>>,
    guesses: HashMap<&'static str, Vec<&'static str>>,
    fails: AtomicBool,
    keeps: AtomicBool,
    checks: Mutex<Vec<(String, Vec<String>)>>,
    learned: Mutex<Vec<String>>,
}

fn fake() -> Fake {
    Fake {
        preferred: vec!["en-US", "ru", "uk"],
        supported: Mutex::new(vec!["en-CA", "en-US", "ru-MO", "ru-RU", "uk-UA"]),
        right: Mutex::new(HashMap::from([
            ("en-US", vec!["hello", "world", "well", "the", "HELLO"]),
            ("ru-RU", vec!["привет", "мир"]),
            ("uk-UA", vec!["привіт", "мир"]),
        ])),
        guesses: HashMap::new(),
        fails: AtomicBool::new(false),
        keeps: AtomicBool::new(true),
        checks: Mutex::default(),
        learned: Mutex::default(),
    }
}

impl Fake {
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.checks.lock().unwrap())
            .into_iter()
            .flat_map(|(_, words)| words)
            .collect()
    }
}

impl SystemChecker for Fake {
    fn preferred(&self) -> Vec<String> {
        self.preferred.iter().map(|name| name.to_string()).collect()
    }

    fn supported(&self) -> Vec<String> {
        self.supported
            .lock()
            .unwrap()
            .iter()
            .map(|name| name.to_string())
            .collect()
    }

    fn mistakes(&self, languages: &[String], words: &[String]) -> Option<Vec<bool>> {
        self.checks
            .lock()
            .unwrap()
            .push((languages.join(" "), words.to_vec()));
        let right = self.right.lock().unwrap();
        let knows = |language: &String, word: &str| {
            right
                .get(language.as_str())
                .is_some_and(|words| words.contains(&word))
        };
        let wrong = words
            .iter()
            .map(|word| !languages.iter().any(|language| knows(language, word)));
        (!self.fails.load(SeqCst)).then(|| wrong.collect())
    }

    fn suggestions(&self, language: &str, _: &str, limit: usize) -> Vec<String> {
        self.guesses
            .get(language)
            .into_iter()
            .flatten()
            .take(limit)
            .map(|word| word.to_string())
            .collect()
    }

    fn learn(&self, language: &str, word: &str) -> bool {
        self.learned
            .lock()
            .unwrap()
            .push(format!("{language} {word}"));
        self.keeps.load(SeqCst)
    }
}

#[test]
fn greek_capitals_use_final_sigma_only_at_the_end_of_a_word() {
    let speller = Speller::of(
        Script::Greek,
        dictionary("SET UTF-8\n", "2\nκόσμος\nσχολείο\n"),
    );
    assert_eq!(
        marked(&speller, "ΚΌΣΜΟΣ ΣΧΟΛΕΊΟ Κόσμος κόσμος κόσμοσ"),
        ["κόσμοσ"]
    );
}

#[test]
fn accents_do_not_turn_a_single_letter_or_initials_into_mistakes() {
    let speller = latin("SET UTF-8\n", "1\nParis\n");
    assert_eq!(marked(&speller, "à Paris ÉTS"), [""; 0]);
    assert_eq!(marked(&speller, "a\u{300} Paris E\u{301}TS"), [""; 0]);
    assert_eq!(ranges(&speller, "a\u{300} Paris E\u{301}ts"), [9..13]);
}

#[test]
fn marks_cover_only_the_wrong_part() {
    let (english, russian) = (
        Speller::of(Script::Latin, english()),
        Speller::of(Script::Cyrillic, russian()),
    );
    assert_eq!(marked(&english, "hello wrold, привет мошина"), ["wrold"]);
    assert_eq!(marked(&russian, "hello wrold, привет мошина"), ["мошина"]);
    assert_eq!(marked(&russian, "машина-лапма"), ["лапма"]);
    for space in ["\u{85}", "\u{1680}", "\u{202F}", "\u{205F}"] {
        let line = format!("@durvo{space}wrold машина-лапма");
        assert_eq!(
            (ranges(&english, &line), ranges(&russian, &line)),
            (vec![7..12], vec![20..25])
        );
    }
    assert_eq!(marked(&english, "hello world"), [""; 0]);
    assert_eq!(marked(&english, "γεια σου hello"), [""; 0]);
}

#[test]
fn signs_inside_catalan_and_hebrew_words_are_no_mistakes() {
    let catalan = latin(
        "SET UTF-8\nTRY ií·\n",
        "5\npel·lícula\npel\nlel·la\ncol·locar-los\nlos\n",
    );
    let french = latin(
        "SET UTF-8\nTRY esn\nBREAK 2\nBREAK -\nBREAK ·\n",
        "3\nactuel\nle\nprofessionnel\n",
    );
    let words = dictionary("SET UTF-8\n", "4\nמנכ\"ל\nג'ירפה\nהגדרות\nשלום\n");
    let hebrew = Speller::of(Script::Hebrew, words);
    let (many, parts) = (["מנכ\"ל"; 30].join("\""), ["מנכ"; 30]);
    let table: [(&Speller, &str, &[&str], Option<&str>); 16] = [
        (
            &catalan,
            "pel·lícula PEL·LÍCULA pel·lícula-pel col·locar-los SQL·LLM",
            &[],
            None,
        ),
        (&catalan, "pel·licula", &["pel·licula"], Some("pel·lícula")),
        (&catalan, "pel·lícula-pelk", &["pelk"], Some("pel")),
        (&catalan, "pelkl·lel·la", &["pelkl·lel·la"], None),
        (
            &catalan,
            "pel·licula-pelk",
            &["pel·licula", "pelk"],
            Some("pel·lícula"),
        ),
        (
            &french,
            "actuel·le·s professionnel·le actuel·le-actuel",
            &[],
            None,
        ),
        (
            &french,
            "professionel·le·s",
            &["professionel"],
            Some("professionnel"),
        ),
        (&french, "acteul·le·s", &["acteul"], Some("actuel")),
        (&french, "x-actuel·le·s", &["x-actuel"], Some("actuel")),
        (
            &french,
            "actuel·lookng CANCEL·LAT",
            &["lookng", "CANCEL"],
            None,
        ),
        (
            &hebrew,
            "מנכ\"ל מנכ״ל ג׳ירפה ב\"הגדרות\" ב\"מנכ״ל\" ב׳שלום-הגדרות מנכ\"ל-שלום מנכ\"ל2 א\"ב",
            &[],
            None,
        ),
        (&hebrew, "מנכ״ל-הגדררות", &["הגדררות"], Some("הגדרות")),
        (&hebrew, "WhatsAppב\"הגדרות\" abcב\"הגדרות\"", &[], None),
        (&hebrew, &many, &parts, None),
        (
            &hebrew,
            "הגדררות\"שלום2\" abcב\"הגדררות\"",
            &["הגדררות", "הגדררות"],
            Some("הגדרות"),
        ),
        (&hebrew, "מנכ\"ק", &["מנכ"], None),
    ];
    for (speller, line, wrong, first) in table {
        assert_eq!(marked(speller, line), wrong, "{line}");
        let found = wrong
            .first()
            .and_then(|word| guesses(speller, word, 8).into_iter().next());
        assert_eq!(found.as_deref(), first, "{line}");
    }
}

#[test]
fn joined_ranges_survive_learning_and_ignoring() {
    let speller = latin("SET UTF-8\nTRY ·\n", "1\npel\n");
    let line = "👍🏽 pel·licula-pelk";
    assert_eq!(ranges(&speller, line), [5..15, 16..20]);
    speller.learn_word(&units("pel·licula"));
    assert_eq!(marked(&speller, line), ["pelk"]);
    speller.ignore(&units("pelk"));
    assert_eq!(marked(&speller, line), [""; 0]);
}

#[test]
fn invisible_and_unbreakable_hyphens_and_loose_marks_are_no_mistakes() {
    let (english, russian) = (
        Speller::of(Script::Latin, english()),
        Speller::of(Script::Cyrillic, russian()),
    );
    assert_eq!(
        marked(&english, "hel\u{AD}lo кто\u{2011}то по\u{2011}русски"),
        [""; 0]
    );
    assert_eq!(
        marked(&russian, "hel\u{AD}lo кто\u{2011}то по\u{2011}русски"),
        [""; 0]
    );
    assert_eq!(marked(&english, "hello caf\u{65}\u{301}"), [""; 0]);
    assert_eq!(
        marked(&russian, "машина\u{2011}лап\u{AD}ма"),
        ["лап\u{AD}ма"]
    );
    assert_eq!(guesses(&russian, "лап\u{AD}ма", 8)[0], "лампа");
}

#[test]
fn a_cyrillic_fallback_uses_the_cyrillic_dictionary_of_the_language() {
    let folder = Folder::new(&[
        ("uz.aff", "SET UTF-8\n"),
        ("uz.dic", "1\nsalom\n"),
        ("uz_Cyrl_UZ.aff", "SET UTF-8\n"),
        ("uz_Cyrl_UZ.dic", "1\nсалом\n"),
    ]);
    let speller = folder.speller();
    assert_eq!(marked(&speller, "салом саолм"), ["саолм"]);
}

#[test]
fn nothing_is_marked_until_the_dictionary_is_there() {
    let speller = Speller::of(Script::Latin, english());
    let (line, word) = (units("wrold and wrold"), units("wrold"));
    let first = speller.check(&line, &Turn::whole(&line));
    assert_eq!((first.jobs, first.misspellings), (1, vec![]));
    let second = speller.check(&word, &Turn::whole(&word));
    assert_eq!((second.jobs, second.misspellings), (0, vec![]));
    assert_eq!(guesses(&speller, "wrold", 8), [""; 0]);
    assert_eq!(speller.work(true).revision, 1);
    assert_eq!(speller.work(true).revision, 1);
    assert_eq!(
        speller.check(&word, &Turn::whole(&word)).misspellings,
        [0..5]
    );
    assert_eq!(guesses(&speller, "wrold", 8)[0], "world");
}

#[test]
fn only_the_work_opens_a_dictionary() {
    let folder = Folder::new(&[
        ("en_US.aff", "SET UTF-8\n"),
        ("en_US.dic", "1\nhello\n"),
        ("ru_RU.aff", "SET UTF-8\n"),
        ("ru_RU.dic", "1\nпривет\n"),
    ]);
    let speller = Speller::new(folder.surroundings("en_US.UTF-8"), None);
    let line = units("wrold првиет");
    let look = || speller.check(&line, &Turn::whole(&line));
    assert_eq!((look().jobs, look().misspellings), (2, vec![]));
    speller.ignore(&units("wordl"));
    speller.learn_word(&units("слово"));
    assert_eq!(guesses(&speller, "helo", 8), [""; 0]);
    assert_eq!(look().misspellings, []);
    std::thread::scope(|scope| scope.spawn(|| speller.finish()).join().unwrap());
    assert_eq!(look().misspellings, [0..5, 6..12]);
}

#[test]
fn suggestions_of_several_dictionaries_take_turns() {
    let folder = Folder::new(&[
        ("de_DE.aff", "SET UTF-8\nTRY abcdt\n"),
        ("de_DE.dic", "2\ncat\nbat\n"),
        ("en_US.aff", "SET UTF-8\nTRY rh\n"),
        ("en_US.dic", "2\nrat\nhat\n"),
    ]);
    let speller = Speller::new(folder.surroundings("de_DE.UTF-8"), None);
    assert_eq!(ranges(&speller, "cat rat zat"), [8..11]);
    assert_eq!(guesses(&speller, "zat", 8), ["bat", "rat", "cat", "hat"]);
    assert_eq!(guesses(&speller, "zat", 1), ["bat"]);
    assert_eq!(guesses(&speller, "zat", 0), [""; 0]);
}

#[test]
fn ignored_and_learned_words() {
    let folder = Folder::new(&[
        ("ru_RU.aff", "SET UTF-8\n"),
        ("ru_RU.dic", "1\nпривет\n"),
        ("en_US.aff", "SET UTF-8\n"),
        ("en_US.dic", "1\nhello\n"),
    ]);
    keep_word("телега", &folder.learned()).unwrap();
    let speller = Speller::new(folder.surroundings("ru_RU.UTF-8"), None);
    assert_eq!(marked(&speller, "loomy мошина Телега"), ["loomy", "мошина"]);
    let revision = speller.work(false).revision;
    assert_eq!(speller.ignore(&units("loomy")).revision, revision + 1);
    assert_eq!(speller.ignore(&units("loomy")).revision, revision + 1);
    assert_eq!(marked(&speller, "loomy мошина"), ["мошина"]);
    assert_eq!(
        speller.learn_word(&units("мо\u{AD}шина")).revision,
        revision + 2
    );
    assert_eq!(speller.learn_word(&units("мошина")).revision, revision + 2);
    assert_eq!(marked(&speller, "loomy мошина Мошина"), [""; 0]);
    assert_eq!(
        fs::read_to_string(folder.learned()).unwrap(),
        "телега\nмошина\n"
    );
}

#[test]
fn a_part_of_a_text_is_read_as_in_the_whole() {
    let (speller, letters) = (
        Speller::of(Script::Latin, english()),
        units("one two-three, @four five"),
    );
    let checked = |letters: &[u16], range| {
        speller
            .check(
                letters,
                &Turn {
                    range,
                    ..Turn::whole(letters)
                },
            )
            .checked
    };
    assert_eq!(checked(&letters, 6..6), 4..14);
    assert_eq!(checked(&letters, 3..4), 0..14);
    assert_eq!(checked(&letters, 90..99), 21..25);
    assert_eq!(checked(&[0x61; 10_000], 5_000..5_000), 4_743..5_257);
    assert_eq!(
        speller
            .check(
                &letters,
                &Turn {
                    caret: 5,
                    ..Turn::whole(&letters)
                }
            )
            .typed,
        Some(4..13)
    );
}

#[test]
fn a_long_text_checked_in_turns_has_the_marks_of_the_whole() {
    let folder = Folder::new(&[
        ("en_US.aff", "SET UTF-8\n"),
        ("en_US.dic", "1\nhello\n"),
        ("ru_RU.aff", "SET UTF-8\n"),
        ("ru_RU.dic", "2\nпривет\nмашина\n"),
    ]);
    let speller = Speller::new(folder.surroundings("ru_RU.UTF-8"), None);
    let long = "hello wrold машина-лапма привет мошина ".repeat(400);
    let (whole, letters) = (ranges(&speller, &long), units(&long));
    let (mut turns, mut at) = (Vec::<Range<usize>>::new(), 0);
    while at < letters.len() {
        let turn = Turn {
            range: at..letters.len(),
            longest: Duration::ZERO,
            ..Turn::whole(&letters)
        };
        let found = speller.check(&letters, &turn);
        turns.retain(|mark| mark.end <= found.checked.start || found.checked.end <= mark.start);
        turns.extend(found.misspellings);
        at = found.checked.end;
    }
    assert_eq!(whole.len(), 1_200);
    assert_eq!(whole, turns);
    speller.learn_word(&units("wrold"));
    assert_eq!(ranges(&speller, &long).len(), 800);
}

#[test]
fn words_are_right_until_the_system_says_otherwise() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    let line = units("hello wrold wrold");
    let check = || speller.check(&line, &Turn::whole(&line));
    let first = check();
    assert_eq!((first.jobs, first.misspellings), (1, vec![]));
    assert_eq!(settle(&speller, 1), 1);
    let second = check();
    assert_eq!((second.jobs, second.misspellings), (1, vec![]));
    assert_eq!(check().jobs, 0);
    assert_eq!(settle(&speller, 1), 2);
    assert_eq!(system.asked(), ["hello", "wrold"]);
    let last = check();
    assert_eq!((last.jobs, last.misspellings), (0, vec![6..11, 12..17]));
    assert_eq!(system.asked(), [""; 0]);
}

#[test]
fn the_system_checks_each_arabic_name_once_across_spellings_of_the_hamza() {
    let folder = Folder::new(&[]);
    let mut system = fake();
    system.preferred = vec!["ar-EG"];
    system.supported = Mutex::new(vec!["ar-EG"]);
    system.right = Mutex::new(HashMap::from([("ar-EG", vec!["أحمد", "ا\u{654}حمد"])]));
    let system = Arc::new(system);
    let speller = folder.served(&system);
    let line = "أحمد ا\u{654}حمد احمد";
    assert_eq!(marked(&speller, line), ["احمد"]);
    assert_eq!(system.asked(), ["أحمد", "احمد"]);
    assert_eq!(ranges(&speller, "ا\u{654}حمد أحممد"), [6..11]);
    assert_eq!(system.asked(), ["أحممد"]);
    assert_eq!(ranges(&speller, "ا\u{654}حممد"), [0..6]);
    assert!(system.asked().is_empty());
}

#[test]
fn right_words_announce_nothing() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    assert_eq!(marked(&speller, "hello"), [""; 0]);
    assert_eq!(speller.work(false).revision, 1);
    assert_eq!(marked(&speller, "wrold"), ["wrold"]);
    assert_eq!(speller.work(false).revision, 2);
}

#[test]
fn a_waiting_check_finishes_joined_words_on_first_use() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    system.right.lock().unwrap().insert("en-US", vec!["pel", "pel·lícula", "well"]);
    let speller = folder.served(&system);
    let line = units("pel·licula pel·lícula-well");
    let (check, faults) = speller.settled(&line, &Turn::whole(&line));
    assert!(faults.is_empty());
    assert_eq!(check.misspellings, [4..10]);
    assert!(!check.is_waiting);
    assert_eq!(check.jobs, 0);
}

#[test]
fn a_word_with_a_sign_is_asked_whole_when_its_piece_is_wrong() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    system
        .right
        .lock()
        .unwrap()
        .insert("en-US", vec!["pel", "pel·lícula"]);
    let speller = folder.served(&system);
    assert_eq!(ranges(&speller, "pel·lícula pel·licula"), [15..21]);
    assert_eq!(
        system.asked(),
        ["pel", "lícula", "licula", "pel·lícula", "pel·licula"]
    );
}

#[test]
fn a_whole_text_is_asked_at_once_in_the_languages_of_its_words() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    let line = "hello 👩‍👩‍👧 wrold привет превет привіт @wrold #wrold wrold.com НАТО HELLO WORLDD";
    assert_eq!(marked(&speller, line), ["wrold", "превет", "WORLDD"]);
    let checks = system.checks.lock().unwrap();
    let languages: Vec<_> = checks
        .iter()
        .map(|(languages, _)| languages.as_str())
        .collect();
    assert_eq!(languages, ["en-US", "ru-RU uk-UA"]);
    assert!(
        !checks
            .iter()
            .flat_map(|(_, words)| words)
            .any(|word| word.contains(['@', '#', '.']))
    );
}

#[test]
fn ranges_are_those_of_the_text_with_emoji_and_two_languages() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    system.right.lock().unwrap().insert("en-US", vec!["café"]);
    let speller = folder.served(&system);
    let line = "👍🏽 wrold привет 🇺🇦мошина @wrold #wrold https://wrold.com cafe\u{301}";
    assert_eq!(marked(&speller, line), ["wrold", "мошина"]);
    assert_eq!(ranges(&speller, line)[0], 5..10);
    assert_eq!(system.asked(), ["wrold", "café", "привет", "мошина"]);
}

#[test]
fn words_touching_an_emoji_keep_their_marks_in_both_presentations() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    assert_eq!(ranges(&speller, "❤wrold hello"), [1..6]);
    assert_eq!(ranges(&speller, "❤️wrold hello"), [2..7]);
    assert_eq!(ranges(&speller, "❤\u{fe0e}мошина привет"), [2..8]);
    assert_eq!(ranges(&speller, "❤️мошина привет"), [2..8]);
}

#[test]
fn the_information_emoji_separates_words_even_though_its_base_is_a_letter() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    assert_eq!(ranges(&speller, "ℹ️wrold hello"), [2..7]);
    assert_eq!(ranges(&speller, "wroldℹ️мошина"), [0..5, 7..13]);
    assert_eq!(ranges(&speller, "helloℹ️привет"), []);
}

#[test]
fn the_number_sign_keycap_is_not_a_hashtag() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    assert_eq!(ranges(&speller, "#️⃣wrold"), [3..8]);
    assert_eq!(ranges(&speller, "#\u{20e3}мошина"), [2..8]);
    assert_eq!(ranges(&speller, "#wrold #️⃣#wrold #️⃣@wrold"), []);
}

#[test]
fn only_the_wrong_part_of_a_word_with_a_hyphen_is_marked_at_once() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    system
        .right
        .lock()
        .unwrap()
        .insert("en-US", vec!["hello", "well", "a-hello"]);
    assert_eq!(marked(&speller, "a hello"), [""; 0]);
    let revision = speller.work(false).revision;
    system.asked();
    assert_eq!(ranges(&speller, "well-knwon a-hello"), [5..10]);
    assert_eq!(system.asked(), ["well", "knwon", "well-knwon", "a-hello"]);
    assert_eq!(speller.work(false).revision, revision + 1);
}

#[test]
fn answers_wait_for_a_quiet_moment() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    let ask = |word: &str| speller.check(&units(word), &Turn::whole(&units(word))).jobs;
    let load = ask("wrold");
    settle(&speller, load);
    assert_eq!(ask("wrold"), 1);
    let many: String = (0..700)
        .map(|number| format!("{} ", letters(number)))
        .collect();
    assert_eq!(ask(&many), 0);
    for _ in 0..2 {
        let work = speller.work(false);
        assert_eq!((work.revision, work.jobs), (1, 1));
    }
    let work = speller.work(false);
    assert_eq!((work.revision, work.jobs), (2, 0));
    assert_eq!(marked(&speller, &many).len(), 700);
    let sizes: Vec<_> = system
        .checks
        .lock()
        .unwrap()
        .iter()
        .map(|(_, words)| words.len())
        .collect();
    assert_eq!(sizes, [256, 256, 189]);
}

fn letters(mut number: usize) -> String {
    let mut word = String::from("wr");
    loop {
        word.push(char::from(b'a' + (number % 26) as u8));
        number /= 26;
        if number == 0 {
            return word;
        }
    }
}

#[test]
fn a_missing_language_is_never_marked() {
    let system = Fake {
        preferred: vec!["de-DE", "en-US", "ru"],
        ..fake()
    };
    let (folder, system) = (Folder::new(&[]), Arc::new(system));
    let speller = folder.served(&system);
    assert_eq!(
        marked(&speller, "Entschuldigung wrold превет γεια"),
        ["превет"]
    );
    let checks = system.checks.lock().unwrap();
    assert_eq!(
        checks
            .iter()
            .map(|(languages, _)| languages.as_str())
            .collect::<Vec<_>>(),
        ["ru-RU"]
    );
}

#[test]
fn a_failure_marks_nothing_and_is_not_repeated_at_once() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    system.fails.store(true, SeqCst);
    let word = units("wrold");
    let load = speller.check(&word, &Turn::whole(&word)).jobs;
    settle(&speller, load);
    for _ in 0..3 {
        let check = speller.check(&word, &Turn::whole(&word));
        assert_eq!((check.jobs, check.misspellings), (1, vec![]));
        assert_eq!(settle(&speller, 1), 1);
    }
    assert_eq!(system.asked(), ["wrold"]);
}

#[test]
fn a_checker_that_hangs_stops_nothing() {
    struct Hung(Mutex<()>, AtomicUsize);
    impl SystemChecker for Hung {
        fn preferred(&self) -> Vec<String> {
            vec!["en-US".into()]
        }
        fn supported(&self) -> Vec<String> {
            self.preferred()
        }
        fn mistakes(&self, _: &[String], words: &[String]) -> Option<Vec<bool>> {
            self.1.fetch_add(1, SeqCst);
            drop(self.0.lock());
            Some(words.iter().map(|word| word != "hello").collect())
        }
        fn suggestions(&self, _: &str, _: &str, _: usize) -> Vec<String> {
            Vec::new()
        }
        fn learn(&self, _: &str, _: &str) -> bool {
            false
        }
    }
    let (folder, system) = (
        Folder::new(&[]),
        Arc::new(Hung(Mutex::new(()), AtomicUsize::new(0))),
    );
    let speller = Speller::new(folder.surroundings(""), Some(system.clone()));
    let line = units("wrold teh");
    let ask = || speller.check(&line, &Turn::whole(&line));
    let load = ask().jobs;
    settle(&speller, load);
    std::thread::scope(|scope| {
        let held = system.0.lock().unwrap();
        assert_eq!(ask().jobs, 1);
        let work = scope.spawn(|| speller.work(true));
        while system.1.load(SeqCst) == 0 {
            std::thread::yield_now();
        }
        for _ in 0..50 {
            let check = ask();
            assert_eq!((check.jobs, check.misspellings), (0, vec![]));
        }
        let more = units("knwon hello");
        assert_eq!(speller.check(&more, &Turn::whole(&more)).jobs, 0);
        drop(held);
        let work = work.join().unwrap();
        assert_eq!((work.revision, work.jobs), (1, 1));
    });
    assert_eq!(settle(&speller, 1), 2);
    assert_eq!(ask().misspellings, [0..5, 6..9]);
    assert_eq!(system.1.load(SeqCst), 2);
}

#[test]
fn a_speller_whose_work_fails_does_not_stay_busy() {
    struct Broken;
    impl SystemChecker for Broken {
        fn preferred(&self) -> Vec<String> {
            panic!("the checker is broken")
        }
        fn supported(&self) -> Vec<String> {
            Vec::new()
        }
        fn mistakes(&self, _: &[String], _: &[String]) -> Option<Vec<bool>> {
            None
        }
        fn suggestions(&self, _: &str, _: &str, _: usize) -> Vec<String> {
            Vec::new()
        }
        fn learn(&self, _: &str, _: &str) -> bool {
            false
        }
    }
    let folder = Folder::new(&[]);
    let speller = Speller::new(folder.surroundings(""), Some(Arc::new(Broken)));
    let line = units("wrold");
    assert!(speller.check(&line, &Turn::whole(&line)).is_waiting);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| speller.run())).is_err());
    assert_eq!(speller.news(), (0, false));
}

#[test]
fn guesses_of_the_system_take_turns_and_do_not_come_too_late() {
    let system = Fake {
        guesses: HashMap::from([
            ("ru-RU", vec!["привет", "приветы"]),
            ("uk-UA", vec!["привіт", "привет"]),
        ]),
        ..fake()
    };
    let (folder, system) = (Folder::new(&[]), Arc::new(system));
    let speller = folder.served(&system);
    assert_eq!(marked(&speller, "превет"), ["превет"]);
    assert_eq!(
        guesses(&speller, "пре\u{AD}вет", 3),
        ["привет", "привіт", "приветы"]
    );
    assert_eq!(guesses(&speller, "превет", 0), [""; 0]);

    struct Slow;
    impl SystemChecker for Slow {
        fn preferred(&self) -> Vec<String> {
            vec!["en-US".into()]
        }
        fn supported(&self) -> Vec<String> {
            self.preferred()
        }
        fn mistakes(&self, _: &[String], words: &[String]) -> Option<Vec<bool>> {
            Some(vec![true; words.len()])
        }
        fn suggestions(&self, _: &str, _: &str, _: usize) -> Vec<String> {
            std::thread::sleep(Duration::from_secs(20));
            vec!["world".into()]
        }
        fn learn(&self, _: &str, _: &str) -> bool {
            false
        }
    }
    let speller = Speller::new(folder.surroundings(""), Some(Arc::new(Slow)));
    assert_eq!(marked(&speller, "wrold"), ["wrold"]);
    let began = std::time::Instant::now();
    assert_eq!(guesses(&speller, "wrold", 8), [""; 0]);
    assert!((4..15).contains(&began.elapsed().as_secs()));
}

#[test]
fn a_script_with_a_dictionary_never_reaches_the_system() {
    let folder = Folder::new(&[("en_US.aff", "SET UTF-8\n"), ("en_US.dic", "1\nloomish\n")]);
    let system = Arc::new(fake());
    let speller = folder.served(&system);
    assert_eq!(
        marked(&speller, "hello loomish превет привет"),
        ["hello", "превет"]
    );
    assert_eq!(system.asked(), ["превет", "привет"]);
}

#[test]
fn a_learned_word_goes_to_the_first_language_or_to_the_file() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    keep_word("known", &folder.learned()).unwrap();
    let speller = folder.served(&system);
    assert_eq!(
        marked(&speller, "hello wrold loomish gpuish превет known"),
        ["wrold", "loomish", "gpuish", "превет"]
    );
    assert_eq!(
        system.asked(),
        ["hello", "wrold", "loomish", "gpuish", "превет"]
    );
    let learn = |word: &str| {
        let jobs = speller.learn_word(&units(word)).jobs;
        settle(&speller, jobs)
    };
    let revision = speller.ignore(&units("wrold")).revision;
    assert_eq!(
        (learn("лу\u{AD}миш"), learn("лумиш")),
        (revision + 1, revision + 1)
    );
    learn("loomish");
    assert_eq!(fs::read_to_string(folder.learned()).unwrap(), "known\n");
    system.keeps.store(false, SeqCst);
    learn("gpuish");
    assert_eq!(
        fs::read_to_string(folder.learned()).unwrap(),
        "known\ngpuish\n"
    );
    assert_eq!(
        *system.learned.lock().unwrap(),
        ["ru-RU лумиш", "en-US loomish", "en-US gpuish"]
    );
    assert_eq!(
        marked(&speller, "hello wrold loomish gpuish превет"),
        ["превет"]
    );
}

#[test]
fn a_word_is_corrected_by_the_dictionary_and_by_the_system() {
    let (folder, system) = (
        Folder::new(&[]),
        Arc::new(Fake {
            guesses: HashMap::from([("en-US", vec!["world"])]),
            ..fake()
        }),
    );
    for speller in [
        Speller::of(Script::Latin, english()),
        folder.served(&system),
    ] {
        assert_eq!(marked(&speller, "wrold"), ["wrold"]);
        assert_eq!(
            correction(&speller, "wrold", false).as_deref(),
            Some("world")
        );
        assert_eq!(
            correction(&speller, "Wrold", true).as_deref(),
            Some("World")
        );
        assert_eq!(correction(&speller, "Wrold", false), None);
        assert_eq!(correction(&speller, "", false), None);
    }
}

#[test]
fn a_report_lists_the_mistakes_with_their_corrections() {
    let folder = Folder::new(&[
        (
            "en_US.aff",
            "SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n",
        ),
        ("en_US.dic", "2\nhello\nworld/S\n"),
        ("ru_RU.aff", "SET UTF-8\nTRY аеи\n"),
        ("ru_RU.dic", "1\nпривет\n"),
    ]);
    let told = |line: &str| report(line, folder.surroundings("en_US.UTF-8"), None);
    let found = told("Hello wrolds, првиет qqqqqq").unwrap();
    let mistakes = ["wrolds: worlds, world", "првиет: привет", "qqqqqq"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        found,
        Report {
            mistakes,
            dictionaries: vec!["en_US".into(), "ru_RU".into()]
        }
    );
    assert_eq!(told("Hello worlds, привет").unwrap().mistakes, [""; 0]);
    assert_eq!(told("12:30 👍").unwrap().mistakes, [""; 0]);
    let missing = told("γεια σου").unwrap_err();
    assert!(
        missing.starts_with("no dictionary for this text in ") && !missing.contains("system"),
        "{missing}"
    );
}

#[test]
fn a_broken_dictionary_is_an_error() {
    let folder = Folder::new(&[("en_US.aff", "SET KLINGON\n"), ("en_US.dic", "1\nhello\n")]);
    let file = folder.0.join("en_US");
    let told = report("hello", folder.surroundings("en_US.UTF-8"), None).unwrap_err();
    assert_eq!(
        told,
        format!("cannot read the dictionary {}", file.display())
    );
    let speller = folder.speller();
    assert_eq!(
        speller
            .check(&units("hello"), &Turn::whole(&units("hello")))
            .jobs,
        1
    );
    assert_eq!(speller.work(true).faults, [told]);
}

#[test]
fn a_report_uses_the_system() {
    let folder = Folder::new(&[]);
    let system = Arc::new(Fake {
        guesses: HashMap::from([("en-US", vec!["world", "word"])]),
        ..fake()
    });
    let told = |line: &str| {
        report(
            line,
            folder.surroundings("en_US.UTF-8"),
            Some(system.clone()),
        )
    };
    let found = told("hello wrold превет").unwrap();
    assert_eq!(found.mistakes, ["wrold: world, word", "превет"]);
    assert_eq!(found.dictionaries, ["en-US", "ru-RU", "uk-UA"]);
    assert_eq!(told("hello").unwrap().mistakes, [""; 0]);
    assert!(
        told("γεια")
            .unwrap_err()
            .ends_with(", and the system has no spell checker for it")
    );
    system.fails.store(true, SeqCst);
    assert!(told("hello").unwrap_err().contains("does not answer"));
}

#[test]
fn learned_words_stay_for_the_next_program() {
    let folder = Folder::new(&[("en_US.aff", "SET UTF-8\n"), ("en_US.dic", "1\nhello\n")]);
    let (file, old) = (folder.learned(), "\u{FEFF}loomish\r\ngpui\r\n".as_bytes());
    let old = [old, &[0xFF, 0x0A], b"wayland"].concat();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, &old).unwrap();
    let speller = folder.speller();
    assert_eq!(marked(&speller, "a hello"), [""; 0]);
    assert_eq!(
        ranges(&speller, "hello loomish gpui wayland vulkan"),
        [27..33]
    );
    for word in ["vulkan", "metal"] {
        assert_eq!(speller.learn_word(&units(word)).faults, [""; 0]);
    }
    assert_eq!(
        fs::read(&file).unwrap(),
        [&old[..], b"\nvulkan\nmetal\n"].concat()
    );
    assert_eq!(ranges(&folder.speller(), "vulkan metal wrold"), [13..18]);
}

#[test]
fn a_speller_is_used_from_several_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Speller>();
    shared::<Dictionary>();
}

#[test]
fn a_check_that_waits_ends_with_every_answer_and_also_when_the_system_fails() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    let line = units("hello wrold привет превет");
    let first = speller.check(&line, &Turn::whole(&line));
    assert!(first.is_waiting && first.misspellings.is_empty());
    let (check, faults) = speller.settled(&line, &Turn::whole(&line));
    assert_eq!((check.misspellings, faults), (vec![6..11, 19..25], vec![]));
    assert_eq!(
        speller.check(&line, &Turn::whole(&line)).revision,
        check.revision
    );
    assert!(!check.is_waiting);

    system.fails.store(true, SeqCst);
    let new = units("knwon");
    let revisions = [(); 3].map(|()| speller.settled(&new, &Turn::whole(&new)).0.revision);
    assert_eq!(revisions, [check.revision; 3]);
    assert_eq!(
        system
            .asked()
            .iter()
            .filter(|words| words.contains("knwon"))
            .count(),
        1
    );
}

#[test]
fn a_typed_word_is_asked_about_once_and_only_when_it_is_left() {
    let (folder, system) = (Folder::new(&[]), Arc::new(fake()));
    let speller = folder.served(&system);
    marked(&speller, "hello");
    system.asked();
    for (line, asked, marks) in [
        ("hello wrold", &[][..], 0),
        ("hello wrold ", &["wrold"], 1),
        ("hello wrold t", &[], 1),
        ("hello wrold teh", &[], 1),
        ("hello wrold teh ", &["teh"], 2),
    ] {
        let letters = units(line);
        let turn = Turn {
            caret: letters.len(),
            ..Turn::whole(&letters)
        };
        let (check, _) = speller.settled(&letters, &turn);
        assert_eq!(
            (system.asked(), check.misspellings.len()),
            (asked.iter().map(|word| word.to_string()).collect(), marks),
            "{line}"
        );
    }
}

#[test]
fn waiting_work_is_told_once_until_somebody_begins_it() {
    let speller = latin("SET UTF-8\n", "1\nhello\n");
    let (first, second) = (units("hello wrold"), units("привет"));
    let waits = |line: &[u16]| speller.check(line, &Turn::whole(line)).is_waiting;
    assert_eq!(
        [waits(&first), waits(&first), waits(&second)],
        [true, false, false]
    );
    assert_eq!(
        speller.settled(&first, &Turn::whole(&first)).0.misspellings,
        [6..11]
    );
    assert_eq!([waits(&first), waits(&second)], [false, false]);
    let third = units("γεια");
    assert_eq!([waits(&third), waits(&third)], [true, false]);
}

#[test]
fn dots_follow_any_dictionary_of_the_same_script() {
    let line = "pel·lícula xpel·licula2 pel·licula-pelk";
    let plain = [
        ("es_ES.aff", "SET UTF-8\n"),
        ("es_ES.dic", "1\npel\n"),
        ("he_IL.aff", "SET UTF-8\nTRY ·\n"),
        ("he_IL.dic", "1\npel·lícula\n"),
    ];
    let catalan = [
        ("en_US.aff", "SET UTF-8\nTRY ·\n"),
        ("en_US.dic", "1\npel·lícula\n"),
    ];
    let alone = Folder::new(&plain);
    let speller = Speller::new(alone.surroundings("es_ES.UTF-8"), None);
    assert_eq!(ranges(&speller, line), [4..10, 11..15, 28..34, 35..39]);
    let both = Folder::new(&[plain, [catalan[0], catalan[1], plain[2], plain[3]]].concat());
    let speller = Speller::new(both.surroundings("es_ES.UTF-8"), None);
    assert_eq!(ranges(&speller, line), [11..22, 24..34, 35..39]);
}

#[test]
fn listed_served_and_typed_words_of_a_part_of_a_text() {
    let folder = Folder::new(&[
        ("en_US.aff", "SET UTF-8\n"),
        ("en_US.dic", "2\nhello\nthe\n"),
    ]);
    let system = Arc::new(Fake {
        right: Mutex::new(HashMap::from([("ru-RU", vec!["мри"])])),
        ..fake()
    });
    let line = units("Teh loomy wrold, привет мри hello ");
    let given = || Speller::new(folder.surroundings("en_US.UTF-8"), Some(system.clone()));
    let loaded = || {
        let speller = given();
        let jobs = speller.check(&line, &Turn::whole(&line)).jobs;
        (0..jobs).for_each(|_| drop(speller.work(false)));
        speller
    };
    let speller = loaded();
    let whole = || Turn::whole(&line);
    let typed = speller.check(
        &line,
        &Turn {
            caret: 20,
            ..whole()
        },
    );
    assert_eq!((typed.typed, typed.misspellings.len()), (Some(17..23), 3));
    settle(&speller, typed.jobs);
    assert_eq!(system.asked(), ["мри"]);

    let speller = loaded();
    let found = speller.check(&line, &whole());
    assert_eq!(found.misspellings, [0..3, 4..9, 10..15]);
    settle(&speller, found.jobs);
    assert_eq!(system.asked(), ["привет", "мри"]);
    speller.ignore(&units("loomy"));
    speller.learn_word(&units("teh"));
    assert_eq!(ranges(&speller, &text(&line)), [10..15, 17..23]);

    let speller = Speller::of(Script::Latin, dictionary("SET UTF-8\n", "2\nhello\nthe\n"));
    assert_eq!(ranges(&speller, &text(&line)), [0..3, 4..9, 10..15]);
    speller.learn_word(&units("loomy"));
    assert_eq!(ranges(&speller, &text(&line)), [0..3, 10..15]);
    speller.ignore(&units("Teh"));
    let part = speller.check(
        &line,
        &Turn {
            range: 11..11,
            ..whole()
        },
    );
    assert_eq!((part.checked, part.misspellings), (10..16, vec![10..15]));
    let cut = speller.check(&line, &Turn { most: 5, ..whole() });
    assert_eq!(cut.checked, 0..9);
    let one = speller
        .check(
            &line,
            &Turn {
                longest: Duration::ZERO,
                ..whole()
            },
        )
        .checked;
    assert!(one == (0..3) || one == (0..line.len()));
}
