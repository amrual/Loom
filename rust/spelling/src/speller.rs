use crate::{
    Checker, Dictionary, Listed, News, Queue, Script, Surroundings, SystemChecker, Word, WordList,
    choice_utf16, choose, finished, in_turn, keep_word, learned_words, may_change_utf16,
    read_dictionary, text::is_space, typed_at, widened, words,
};
use std::{
    array,
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    mem,
    ops::Range,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

const MOST_ANSWERS: usize = 16_384;
const MOST_CORRECTIONS: usize = 8;
const LONGEST_SEARCH: Duration = Duration::from_secs(4);

pub struct Speller {
    source: Source,
    system: Option<Arc<dyn SystemChecker>>,
    began: Instant,
    state: Mutex<State>,
}

enum Source {
    Given(Script, Arc<Dictionary>),
    Files(Surroundings),
}

#[derive(Default)]
struct State {
    scripts: [Loaded; Script::COUNT],
    names: Vec<String>,
    learned: WordList,
    ignored: WordList,
    answers: Answers,
    queue: Queue,
    is_asking: bool,
    is_promised: bool,
    jobs: VecDeque<Job>,
    revision: usize,
}

#[derive(Default)]
enum Loaded {
    #[default]
    No,
    Loading,
    Ready(Vec<Arc<Dictionary>>),
}

enum Job {
    Load(Script),
    Ask,
    Learn(String, Script),
}

pub struct Turn {
    pub range: Range<usize>,
    pub caret: usize,
    pub most: usize,
    pub longest: Duration,
}

impl Turn {
    pub fn whole(text: &[u16]) -> Self {
        Self {
            range: 0..text.len(),
            caret: usize::MAX,
            most: usize::MAX,
            longest: Duration::MAX,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub checked: Range<usize>,
    pub typed: Option<Range<usize>>,
    pub misspellings: Vec<Range<usize>>,
    pub jobs: usize,
    pub is_waiting: bool,
    pub is_busy: bool,
    pub revision: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub revision: usize,
    pub jobs: usize,
    pub faults: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub mistakes: Vec<String>,
    pub dictionaries: Vec<String>,
}

impl Speller {
    pub fn new(surroundings: Surroundings, system: Option<Arc<dyn SystemChecker>>) -> Self {
        let mut learned = WordList::default();
        for word in learned_words(&surroundings.learned_words()) {
            learned.insert(&units(&word));
        }
        Self::with(Source::Files(surroundings), system, learned)
    }

    pub fn of(script: Script, dictionary: Dictionary) -> Self {
        Self::with(
            Source::Given(script, Arc::new(dictionary)),
            None,
            WordList::default(),
        )
    }

    fn with(source: Source, system: Option<Arc<dyn SystemChecker>>, learned: WordList) -> Self {
        Self {
            source,
            system,
            began: Instant::now(),
            state: Mutex::new(State {
                learned,
                ..State::default()
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn check(&self, text: &[u16], turn: &Turn) -> Check {
        let check = self.look(text, turn);
        self.state().is_promised |= check.is_waiting;
        check
    }

    fn look(&self, text: &[u16], turn: &Turn) -> Check {
        let mut state = self.state();
        let state = &mut *state;
        let serves = self.system.is_some();
        let range = widened(text, turn.range.clone(), turn.most);
        let words = words(text, range.clone());
        let typed = typed_at(&words, turn.caret);
        let mut known = HashMap::with_capacity(words.len().min(2048));
        let mut misspellings = Vec::new();
        let listed = Listed {
            ignored: &state.ignored,
            learned: &state.learned,
        };
        let scripts = &state.scripts;
        let mut checkers: [Vec<Lazy<'_>>; Script::COUNT] = array::from_fn(|script| {
            scripts[script]
                .dictionaries()
                .iter()
                .map(|dictionary| (&**dictionary, None))
                .collect()
        });
        let is_served = |script: Script| serves && scripts[script as usize].is_empty();
        let end = in_turn(
            &words,
            typed,
            turn.range.start,
            range.end,
            turn.longest,
            |word| {
                let uses_dot = || {
                    let dictionaries = scripts[word.script as usize].dictionaries();
                    dictionaries
                        .iter()
                        .any(|dictionary| dictionary.uses_middle_dot())
                };
                word.misspellings(
                    &mut misspellings,
                    is_served(word.script),
                    uses_dot,
                    |piece| {
                        if is_served(piece.script) {
                            if listed.contains(&piece.letters) {
                                return true;
                            }
                            let key = answer_key(&piece.letters);
                            if state.answers.needs(&key) {
                                state.queue.check(
                                    String::from_utf16_lossy(&piece.letters),
                                    piece.script,
                                );
                            }
                            return !state.answers.wrong.contains(key.as_ref());
                        }
                        let checkers = &mut checkers[piece.script as usize];
                        checkers.is_empty()
                            || accepts(&piece.letters, checkers, &mut known)
                            || listed.contains(&piece.letters)
                    },
                );
            },
        );
        let before = state.jobs.len();
        for (at, word) in words.iter().enumerate() {
            let script = &mut state.scripts[word.script as usize];
            if Some(at) != typed && word.range.start < end && matches!(script, Loaded::No) {
                *script = Loaded::Loading;
                state.jobs.push_back(Job::Load(word.script));
            }
        }
        if state.queue.is_waiting() && !mem::replace(&mut state.is_asking, true) {
            state.jobs.push_back(Job::Ask);
        }
        Check {
            checked: range.start..end,
            typed: typed.map(|at| words[at].range.clone()),
            misspellings,
            jobs: state.jobs.len() - before,
            is_waiting: !state.jobs.is_empty() && !state.is_promised,
            is_busy: !state.jobs.is_empty() || state.is_promised,
            revision: state.revision,
        }
    }

    pub fn settled(&self, text: &[u16], turn: &Turn) -> (Check, Vec<String>) {
        self.state().is_promised = false;
        let (mut check, mut faults) = (self.look(text, turn), Vec::new());
        for _ in 0..4 {
            if self.state().jobs.is_empty() {
                break;
            }
            let revision = check.revision;
            faults.extend(self.finish());
            check = self.look(text, turn);
            if check.revision == revision {
                break;
            }
        }
        (check, faults)
    }

    pub fn finish(&self) -> Vec<String> {
        let mut faults = Vec::new();
        while !self.state().jobs.is_empty() {
            faults.extend(self.work(true).faults);
        }
        faults
    }

    pub fn news(&self) -> (usize, bool) {
        let state = self.state();
        (state.revision, !state.jobs.is_empty() || state.is_promised)
    }

    pub fn run(&self) -> Vec<String> {
        let _promise = Promise(self);
        let mut faults = Vec::new();
        loop {
            faults.extend(self.finish());
            let mut state = self.state();
            if state.jobs.is_empty() {
                state.is_promised = false;
                return faults;
            }
        }
    }

    pub fn work(&self, waits: bool) -> Work {
        let job = self.state().jobs.pop_front();
        match job {
            None => self.state().done(0, Vec::new()),
            Some(Job::Load(script)) => self.load(script),
            Some(Job::Ask) => self.ask(waits),
            Some(Job::Learn(word, script)) => self.learn(&word, script),
        }
    }

    fn load(&self, script: Script) -> Work {
        let (mut found, mut names, mut broken) = (Vec::new(), Vec::new(), Vec::new());
        match &self.source {
            Source::Given(own, dictionary) => {
                found.extend((*own == script).then(|| dictionary.clone()))
            }
            Source::Files(surroundings) => {
                let files = surroundings.dictionaries();
                let preferred = self
                    .system
                    .as_ref()
                    .map(|system| system.preferred())
                    .unwrap_or_default();
                for file in choose(&files, script, &surroundings.languages(&preferred)) {
                    match read_dictionary(file) {
                        Ok(Some(dictionary)) => {
                            found.push(Arc::new(dictionary));
                            names.extend(
                                file.file_name()
                                    .map(|name| name.to_string_lossy().into_owned()),
                            );
                        }
                        _ => broken.push(file.display().to_string()),
                    }
                }
            }
        }
        let mut state = self.state();
        state.revision += usize::from(!found.is_empty() || self.system.is_some());
        state.names.append(&mut names);
        state.scripts[script as usize] = Loaded::Ready(found);
        let faults = (!broken.is_empty())
            .then(|| format!("cannot read the dictionary {}", broken.join(", ")));
        state.done(0, faults.into_iter().collect())
    }

    fn ask(&self, waits: bool) -> Work {
        if waits {
            thread::sleep(Queue::PAUSE);
        }
        let questions = self.state().queue.questions(self.began.elapsed());
        let news = match (questions, &self.system, &self.source) {
            (Err(news), ..) => vec![news],
            (Ok(Some(questions)), Some(system), Source::Files(surroundings)) => {
                let answer = questions.ask(&**system, surroundings);
                self.state().queue.answered(answer, self.began.elapsed())
            }
            _ => Vec::new(),
        };
        let mut state = self.state();
        let checked = state.queue.checked();
        for news in news.into_iter().chain(checked) {
            state.revision += usize::from(state.answers.take(news));
        }
        state.is_asking = state.queue.is_waiting();
        if !state.is_asking {
            return state.done(0, Vec::new());
        }
        state.jobs.push_back(Job::Ask);
        state.done(1, Vec::new())
    }

    fn learn(&self, word: &str, script: Script) -> Work {
        let language = self.languages(script).into_iter().next();
        let is_kept = match (&self.system, language) {
            (Some(system), Some(language)) => system.learn(&language, word),
            _ => false,
        };
        let faults = if is_kept {
            Vec::new()
        } else {
            self.keep_in_file(word)
        };
        self.state().done(0, faults)
    }

    fn keep_in_file(&self, word: &str) -> Vec<String> {
        let Source::Files(surroundings) = &self.source else {
            return Vec::new();
        };
        let kept = keep_word(word, &surroundings.learned_words());
        kept.err()
            .map(|error| format!("cannot keep the word: {error}"))
            .into_iter()
            .collect()
    }

    fn languages(&self, script: Script) -> Vec<String> {
        self.state()
            .queue
            .languages()
            .map(|languages| languages.chosen(script))
            .unwrap_or_default()
    }

    pub fn ignore(&self, word: &[u16]) -> Work {
        let mut state = self.state();
        let is_new = state.ignored.insert(&plain(word).0);
        state.revision += usize::from(is_new);
        state.done(0, Vec::new())
    }

    pub fn learn_word(&self, word: &[u16]) -> Work {
        let (letters, script) = plain(word);
        let mut state = self.state();
        if !state.learned.insert(&letters) {
            return state.done(0, Vec::new());
        }
        state.revision += 1;
        let word = String::from_utf16_lossy(&letters);
        let served = script
            .filter(|&script| self.system.is_some() && state.scripts[script as usize].is_empty());
        if let Some(script) = served {
            state.jobs.push_back(Job::Learn(word, script));
            return state.done(1, Vec::new());
        }
        drop(state);
        let faults = self.keep_in_file(&word);
        self.state().done(0, faults)
    }

    pub fn corrections(&self, text: &[u16], limit: usize) -> (Vec<Vec<u16>>, Option<Vec<u16>>) {
        match finished(text) {
            Some(found) => self.suggestions(&text[found.word.range], limit, found.starts_sentence),
            None if text.last().copied().is_some_and(is_space) => (Vec::new(), None),
            None => self.suggestions(text, limit, false),
        }
    }

    pub fn suggestions(
        &self,
        word: &[u16],
        limit: usize,
        starts_sentence: bool,
    ) -> (Vec<Vec<u16>>, Option<Vec<u16>>) {
        let Some(word) = words(word, 0..word.len())
            .into_iter()
            .next()
            .filter(|_| limit > 0)
        else {
            return (Vec::new(), None);
        };
        let found = self.found(&word, limit);
        let meant = may_change_utf16(&word.letters, starts_sentence).then(|| {
            choice_utf16(
                &word.letters,
                &found.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            )
        });
        (found, meant.flatten())
    }

    fn found(&self, word: &Word, limit: usize) -> Vec<Vec<u16>> {
        let dictionaries = match &self.state().scripts[word.script as usize] {
            Loaded::Ready(found) => found.clone(),
            _ => return Vec::new(),
        };
        if let (true, Some(system)) = (dictionaries.is_empty(), &self.system) {
            return self.system_suggestions(system.clone(), word, limit);
        }
        merged(
            dictionaries
                .iter()
                .map(|dictionary| dictionary.suggestions_utf16(&word.letters, limit))
                .collect(),
            limit,
        )
    }

    fn system_suggestions(
        &self,
        system: Arc<dyn SystemChecker>,
        word: &Word,
        limit: usize,
    ) -> Vec<Vec<u16>> {
        let (languages, text) = (
            self.languages(word.script),
            String::from_utf16_lossy(&word.letters),
        );
        let (found, answer) = mpsc::channel();
        thread::spawn(move || {
            let lists = languages
                .iter()
                .map(|language| system.suggestions(language, &text, limit));
            let _ = found.send(
                lists
                    .map(|list| list.iter().map(|word| units(word)).collect())
                    .collect(),
            );
        });
        merged(
            answer.recv_timeout(LONGEST_SEARCH).unwrap_or_default(),
            limit,
        )
    }
}

struct Promise<'a>(&'a Speller);

impl Drop for Promise<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            let mut state = self.0.state();
            (state.is_promised, state.is_asking) = (false, false);
        }
    }
}

pub fn report(
    text: &str,
    surroundings: Surroundings,
    system: Option<Arc<dyn SystemChecker>>,
) -> Result<Report, String> {
    let text = units(text);
    let found = words(&text, 0..text.len());
    if found.is_empty() {
        return Ok(Report {
            mistakes: Vec::new(),
            dictionaries: Vec::new(),
        });
    }
    let folders = surroundings.folders();
    let speller = Speller::new(surroundings, system);
    let (mut faults, mut wrong) = (Vec::new(), Vec::new());
    loop {
        let check = speller.check(&text, &Turn::whole(&text));
        let mut jobs = check.jobs;
        if jobs == 0 {
            wrong.extend(check.misspellings);
            break;
        }
        while jobs > 0 {
            let work = speller.work(false);
            jobs += work.jobs;
            jobs -= 1;
            faults.extend(work.faults);
        }
        if speller.state().queue.has_failed() {
            break;
        }
    }
    if !faults.is_empty() {
        return Err(faults.join(", "));
    }
    if speller.state().queue.has_failed() {
        return Err("the spell checker of the system does not answer".into());
    }
    let mut dictionaries = mem::take(&mut speller.state().names);
    let mut seen = HashSet::new();
    for word in found.iter().filter(|word| seen.insert(word.script)) {
        if speller.state().scripts[word.script as usize].is_empty() {
            dictionaries.extend(speller.languages(word.script));
        }
    }
    if dictionaries.is_empty() {
        let folders: Vec<_> = folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect();
        let places = if folders.is_empty() {
            String::new()
        } else {
            format!(" in {}", folders.join(", "))
        };
        let system = speller
            .system
            .as_ref()
            .map_or("", |_| ", and the system has no spell checker for it");
        return Err(format!("no dictionary for this text{places}{system}"));
    }
    let mistakes = wrong.into_iter().map(|range| {
        let word = String::from_utf16_lossy(&text[range.clone()]);
        let guesses = speller.suggestions(&text[range], MOST_CORRECTIONS, false).0;
        let guesses: Vec<_> = guesses
            .iter()
            .map(|guess| String::from_utf16_lossy(guess))
            .collect();
        if guesses.is_empty() {
            word
        } else {
            format!("{word}: {}", guesses.join(", "))
        }
    });
    Ok(Report {
        mistakes: mistakes.collect(),
        dictionaries,
    })
}

impl State {
    fn done(&self, jobs: usize, faults: Vec<String>) -> Work {
        Work {
            revision: self.revision,
            jobs,
            faults,
        }
    }
}

impl Loaded {
    fn dictionaries(&self) -> &[Arc<Dictionary>] {
        if let Self::Ready(found) = self {
            found
        } else {
            &[]
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::Ready(found) if found.is_empty())
    }
}

fn answer_key(word: &[u16]) -> Cow<'_, [u16]> {
    if word.iter().all(|&unit| {
        unit < 0x300 || char::from_u32(unit.into()).is_some_and(loom_strings::stands_alone)
    }) {
        return Cow::Borrowed(word);
    }
    Cow::Owned(answer_units(&String::from_utf16_lossy(word)))
}

fn answer_units(word: &str) -> Vec<u16> {
    units(&loom_strings::canonical(word))
}

#[derive(Default)]
struct Answers {
    right: HashSet<Vec<u16>>,
    older: HashSet<Vec<u16>>,
    asked: HashSet<Vec<u16>>,
    wrong: HashSet<Vec<u16>>,
}

impl Answers {
    fn needs(&mut self, word: &[u16]) -> bool {
        if self.right.contains(word) || self.wrong.contains(word) {
            return false;
        }
        if self.older.contains(word) {
            self.keep(word.to_vec());
            return false;
        }
        self.asked.insert(word.to_vec())
    }

    fn take(&mut self, news: News) -> bool {
        match news {
            News::Checked { right, wrong } => {
                for word in right.iter().map(|word| answer_units(word)) {
                    self.asked.remove(&word);
                    self.keep(word);
                }
                let known = self.wrong.len();
                for word in wrong.iter().map(|word| answer_units(word)) {
                    self.asked.remove(&word);
                    if self.wrong.len() < MOST_ANSWERS {
                        self.wrong.insert(word);
                    }
                }
                self.wrong.len() > known
            }
            News::Failed(words) => {
                for word in words {
                    self.asked.remove(&answer_units(&word));
                }
                false
            }
            News::Changed => {
                *self = Self::default();
                true
            }
        }
    }

    fn keep(&mut self, word: Vec<u16>) {
        if self.right.len() >= MOST_ANSWERS {
            self.older = mem::take(&mut self.right);
        }
        self.right.insert(word);
    }
}

type Lazy<'a> = (&'a Dictionary, Option<Checker<'a>>);

fn accepts<'a>(
    word: &'a [u16],
    checkers: &mut [Lazy<'_>],
    known: &mut HashMap<&'a [u16], bool>,
) -> bool {
    if let Some(&answer) = known.get(word) {
        return answer;
    }
    let answer = checkers.iter_mut().any(|(dictionary, checker)| {
        checker
            .get_or_insert_with(|| dictionary.checker())
            .accepts(word)
    });
    known.insert(word, answer);
    answer
}

fn merged(lists: Vec<Vec<Vec<u16>>>, limit: usize) -> Vec<Vec<u16>> {
    let mut result: Vec<String> = Vec::new();
    for place in 0..lists.iter().map(Vec::len).max().unwrap_or(0) {
        for word in lists.iter().filter_map(|list| list.get(place)) {
            let word = String::from_utf16_lossy(word);
            if result.len() < limit && !result.iter().any(|known| loom_strings::equal(known, &word))
            {
                result.push(word);
            }
        }
    }
    result.iter().map(|word| units(word)).collect()
}

fn plain(word: &[u16]) -> (Vec<u16>, Option<Script>) {
    match words(word, 0..word.len()).into_iter().next() {
        Some(found) => (found.letters, Some(found.script)),
        None => (word.to_vec(), None),
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(words: &[String]) -> News {
        News::Checked {
            right: words.to_vec(),
            wrong: Vec::new(),
        }
    }

    #[test]
    fn answers_have_a_limit() {
        let mut answers = Answers::default();
        let words = |start: &str| {
            (0..MOST_ANSWERS)
                .map(|number| format!("{start}r{number}"))
                .collect::<Vec<_>>()
        };
        assert!(!answers.take(all(&words(""))));
        assert!(!answers.needs(&units("r0")));
        assert!(!answers.take(all(&words("a"))));
        assert!(!answers.needs(&units("r5")));
        answers.take(all(&words("b")));
        assert!(answers.needs(&units("r7")));
        assert!(!answers.needs(&units("r7")));
        assert!(!answers.needs(&units("br7")));
        assert!(answers.take(News::Checked {
            right: Vec::new(),
            wrong: words("")
        }));
        assert!(!answers.take(News::Checked {
            right: Vec::new(),
            wrong: vec!["more".into()]
        }));
        assert!(!answers.wrong.contains(&units("more")));
        assert_eq!(answers.wrong.len(), MOST_ANSWERS);
    }

    #[test]
    fn a_failed_word_is_asked_again_and_a_change_forgets_every_answer() {
        let (mut answers, word) = (Answers::default(), units("wrold"));
        assert!(answers.needs(&word) && !answers.needs(&word));
        assert!(!answers.take(News::Failed(vec!["wrold".into()])));
        assert!(answers.needs(&word));
        let wrong = || News::Checked {
            right: Vec::new(),
            wrong: vec!["wrold".into()],
        };
        assert!(answers.take(wrong()) && !answers.take(wrong()) && !answers.needs(&word));
        assert!(answers.take(News::Changed));
        assert!(answers.wrong.is_empty() && answers.needs(&word));
    }

    #[test]
    fn guesses_of_several_lists_take_turns_without_repeats() {
        let list = |words: &[&str]| words.iter().map(|word| units(word)).collect::<Vec<_>>();
        let lists = vec![list(&["a", "b", "c"]), list(&["b", "d"]), Vec::new()];
        assert_eq!(merged(lists.clone(), 3), list(&["a", "b", "d"]));
        assert_eq!(merged(lists, 0), list(&[]));
        let accents = vec![list(&["caf\u{e9}"]), list(&["cafe\u{301}"])];
        assert_eq!(merged(accents, 8), list(&["caf\u{e9}"]));
    }
}
