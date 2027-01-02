use super::{
    formats::Standing,
    frame::Writer,
    host::{Asker, BUILTIN, FUNCTION},
    input::{integer, list, number, packet, text},
};
use loom_render::page_font::{self, PageFont};
use loom_runtime::{
    access::TextLink,
    model::Frame,
    environment::{Answer, FactHost, FormatBatch, Query, asks_letters},
    host::{LibraryCall, LibraryHost, TextQueries},
    layout::{box_model::Size, engine::TextAnswer, page::{ShownText, TextItem, TextPress, TextSpot}},
    model::{Trust, Value},
    session::{EvaluatedProperty, Input, Session},
    values::{Error, Result, Values},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::{Arc, Mutex, OnceLock, RwLock},
};

static LETTERS: OnceLock<TextQueries> = OnceLock::new();
static TEXTS: OnceLock<(PageTexts, PageTitles)> = OnceLock::new();
static SPOTS: OnceLock<PageSpots> = OnceLock::new();
static ARRIVED: RwLock<ArrivedLetters> = RwLock::new(ArrivedLetters {
    letters: VecDeque::new(),
    count: 0,
    dropped: 0,
});
const MOST_ARRIVED: usize = 1024;
const MOST_MEASURED: usize = 4096;
const MOST_PARTS: usize = 8;

thread_local! {
    static ASKING: RefCell<Option<Asking>> = const { RefCell::new(None) };
}

struct Asking {
    fonts: Arc<PageFonts>,
    measured: Option<Arc<Mutex<MeasuredLetters>>>,
}

pub(super) struct Question(Option<Asking>);

impl Drop for Question {
    fn drop(&mut self) {
        ASKING.set(self.0.take());
    }
}

#[derive(Clone, Default)]
pub struct PageStyle {
    pub size: f64,
    pub weight: f64,
    pub family: String,
    pub has_fixed_digits: bool,
    pub features: String,
    pub is_own: bool,
}

#[derive(Default)]
struct OwnFonts {
    base: Option<PageStyle>,
    weights: HashMap<String, PageStyle>,
}

#[derive(Default)]
pub struct PageFonts {
    plain: HashMap<String, PageStyle>,
    own: HashMap<String, OwnFonts>,
    families: [Vec<String>; 2],
    provider: bool,
}

impl PageFonts {
    fn read(fonts: Input<'_>) -> Option<Self> {
        if matches!(fonts, Input::Null) {
            return Some(Self::default());
        }
        let names = |input| {
            list(input)?
                .iter()
                .map(|&name| text(name).map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        };
        let (plain, own, families, variants) = match *list(fonts)? {
            [plain, own, variants] => (plain, own, Default::default(), Some(variants)),
            [plain, own, of_page, of_app] => (plain, own, [names(of_page)?, names(of_app)?], None),
            _ => return None,
        };
        let provider = variants.is_some();
        let styles = |fonts, is_own| {
            let read = |font: &[Input<'_>]| {
                let &[
                    name,
                    size,
                    weight,
                    family,
                    Input::Bool(has_fixed_digits),
                    features,
                ] = font
                else {
                    return None;
                };
                let (size, weight) = (number(size)?, number(weight)?);
                let style = PageStyle {
                    size,
                    weight,
                    family: text(family)?.to_owned(),
                    has_fixed_digits,
                    features: text(features)?.to_owned(),
                    is_own: is_own && !provider,
                };
                Some((text(name)?.to_owned(), style))
            };
            let fonts = list(fonts)?
                .chunks(6)
                .map(read)
                .collect::<Option<Vec<_>>>()?;
            Some(
                fonts
                    .into_iter()
                    .filter(|(_, font)| font.size >= 1. && font.weight >= 1.),
            )
        };
        let mut page = Self {
            plain: styles(plain, false)?.collect(),
            families,
            provider,
            ..Self::default()
        };
        for (name, font) in styles(own, true)? {
            if !provider && name.contains('.') {
                page.add_variant(&name, font.clone());
            }
            page.own.entry(name).or_default().base = Some(font);
        }
        if let Some(variants) = variants {
            for (name, font) in styles(variants, false)? {
                page.add_variant(&name, font);
            }
        }
        Some(page)
    }

    fn add_variant(&mut self, name: &str, font: PageStyle) {
        if let Some((style, weight)) = name.rsplit_once('.') {
            self.own
                .entry(style.to_owned())
                .or_default()
                .weights
                .insert(weight.to_owned(), font);
        }
    }

    fn own(&self, font: &PageFont<'_>) -> Option<&PageStyle> {
        let fonts = self.own.get(font.style?)?;
        let fits = |own: &&PageStyle| font.size.is_none_or(|size| size == own.size);
        let varied = font
            .weight
            .and_then(|weight| fonts.weights.get(weight))
            .filter(fits);
        varied.or_else(|| fonts.base.as_ref().filter(fits))
    }

    pub(crate) fn base(&self, style: &str) -> Option<&PageStyle> {
        self.plain.get(style).or_else(|| self.plain.get("body"))
    }

    fn plain(&self, font: &PageFont<'_>) -> Option<PageStyle> {
        if self.plain.is_empty() || (self.provider && font.style.is_none()) {
            return None;
        }
        let plain = self.base(font.style.unwrap_or("body"));
        if self.provider && plain.is_none() {
            return None;
        }
        let (size, weight) = plain.map_or((13., 400.), |plain| (plain.size, plain.weight));
        Some(PageStyle {
            size: font.size.unwrap_or(size),
            weight: font.weight.map_or(weight, |name| {
                page_font::weight(name).unwrap_or(400.).into()
            }),
            family: plain
                .filter(|_| font.style.is_some())
                .map_or_else(String::new, |plain| plain.family.clone()),
            ..PageStyle::default()
        })
    }

    pub fn style(&self, font: &PageFont<'_>, has_features: bool) -> Option<Cow<'_, PageStyle>> {
        let is_free = !has_features
            && !font.digits
            && font.monospaced != Some(true)
            && matches!(font.design, None | Some("default"));
        match self.own(font).filter(|_| self.provider || is_free) {
            Some(own) => Some(Cow::Borrowed(own)),
            None => self.plain(font).map(Cow::Owned),
        }
    }

    pub fn has_plain(&self, style: &str) -> Option<bool> {
        if self.provider && !self.plain.contains_key("body") && !self.plain.contains_key(style) {
            return None;
        }
        (!self.plain.is_empty()).then(|| self.plain.contains_key(style))
    }

    pub fn family(&self, weight: f64, is_app: bool) -> Option<&str> {
        let step = ((weight / 100.) as usize).clamp(1, 9) - 1;
        self.families[usize::from(is_app)].get(step).map(String::as_str)
    }
}

pub fn set_text_queries(queries: TextQueries) {
    let _ = LETTERS.set(queries);
}

pub struct PageText {
    pub size: Size,
    pub broke: Option<bool>,
    pub baseline: f64,
}

pub type PageTexts = fn(&super::Hosted, u32, f64, &Session<'_>) -> Option<PageText>;

pub type PageTitles = fn(&str, f32, Option<&str>, Option<&str>) -> Option<PageText>;

pub fn set_page_texts(texts: PageTexts, titles: PageTitles) {
    let _ = TEXTS.set((texts, titles));
}

pub struct PageLetter {
    pub bytes: Range<usize>,
    pub left: f64,
    pub right: f64,
    pub backwards: bool,
}

pub struct PageLine {
    pub bytes: Range<usize>,
    pub left: f64,
    pub width: f64,
    pub end_x: f64,
    pub middle: f64,
    pub y: f64,
    pub height: f64,
    pub letters: Vec<PageLetter>,
}

pub struct PageLetters {
    pub text: String,
    pub headers: Vec<Frame>,
    pub top: f64,
    pub height: f64,
    pub lines: Vec<PageLine>,
}

pub struct PointedLink {
    pub title: String,
    pub bytes: Range<usize>,
    pub frame: Frame,
}

pub struct PagePoint {
    pub text: String,
    pub is_on_letters: bool,
    pub is_inside: bool,
    pub touches_spoiler: bool,
    pub press: Option<TextPress>,
    pub link: Option<PointedLink>,
}

pub struct PageSpots {
    pub letters: fn(&super::Hosted, TextSpot, &Session<'_>) -> Option<PageLetters>,
    pub shown: fn(&super::Hosted, TextSpot, &Session<'_>) -> Option<ShownText>,
    pub point: fn(&super::Hosted, TextSpot, &Session<'_>) -> Option<PagePoint>,
    pub press: fn(&super::Hosted, TextSpot, &Session<'_>) -> Option<TextPress>,
    pub links: fn(&super::Hosted, TextSpot, &Session<'_>, &[TextLink]) -> Option<Vec<Option<Frame>>>,
    pub field: fn(TextItem<'_>, f64, &Session<'_>, &[EvaluatedProperty]) -> Option<TextAnswer>,
    pub field_baseline: fn(&Session<'_>, u32, f64) -> Option<f64>,
}

pub fn set_page_spots(spots: PageSpots) {
    let _ = SPOTS.set(spots);
}

pub(super) fn page_spots() -> Option<&'static PageSpots> {
    SPOTS.get()
}

pub(super) fn page_texts() -> Option<PageTexts> {
    TEXTS.get().map(|hooks| hooks.0)
}

pub(super) fn page_titles() -> Option<PageTitles> {
    TEXTS.get().map(|hooks| hooks.1)
}

pub(super) struct ArrivedLetters {
    letters: VecDeque<(u64, Vec<u64>)>,
    count: u64,
    dropped: u64,
}

impl ArrivedLetters {
    pub(super) fn since(&self, seen: u64) -> bool {
        self.count != seen
    }

    pub(super) fn affects(&self, seen: u64, text: &str) -> bool {
        if seen < self.dropped {
            return true;
        }
        let mut recent = [0; MOST_PARTS];
        loom_render::text::characters(text).enumerate().any(|(index, letter)| {
            recent.rotate_left(1);
            recent[MOST_PARTS - 1] = letter_key(letter);
            self.letters.iter().rev().take_while(|(number, _)| *number > seen)
                .any(|(_, parts)| parts.len() <= index + 1 && recent.ends_with(parts))
        })
    }

    fn add(&mut self, letter: &str) {
        let parts = loom_render::text::characters(letter).take(MOST_PARTS).map(letter_key).collect::<Vec<_>>();
        self.letters.retain(|(_, known)| *known != parts);
        self.count += 1;
        self.letters.push_back((self.count, parts));
        if self.letters.len() > MOST_ARRIVED
            && let Some((number, _)) = self.letters.pop_front()
        {
            self.dropped = number;
        }
    }
}

fn letter_key(letter: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    letter.hash(&mut hasher);
    hasher.finish()
}

pub fn letters_arrived(letters: &[String]) {
    if let Ok(mut arrived) = ARRIVED.write() {
        letters.iter().for_each(|letter| arrived.add(letter));
    }
}

fn arrived_count() -> u64 {
    ARRIVED.read().map_or(0, |arrived| arrived.count)
}

#[derive(Default)]
struct MeasuredLetters {
    letters: HashSet<u64>,
    has_more: bool,
    seen: u64,
}

impl MeasuredLetters {
    fn add(&mut self, letter: &str) {
        let key = letter_key(letter);
        if self.letters.len() < MOST_MEASURED {
            self.letters.insert(key);
        } else if !self.letters.contains(&key) {
            self.has_more = true;
        }
    }

    fn takes(&mut self, arrived: &ArrivedLetters) -> bool {
        let seen = std::mem::replace(&mut self.seen, arrived.count);
        if arrived.count == seen {
            return false;
        }
        let has_missed = seen < arrived.dropped && !self.letters.is_empty();
        let mut new = arrived.letters.iter().rev().take_while(|(number, _)| *number > seen);
        self.has_more || has_missed || new.any(|(_, parts)| parts.iter().all(|part| self.letters.contains(part)))
    }
}

pub fn letters_measured(text: &str) {
    if text.is_ascii() {
        return;
    }
    ASKING.with_borrow(|asking| {
        if let Some(measured) = asking.as_ref().and_then(|asking| asking.measured.as_ref())
            && let Ok(mut measured) = measured.lock()
        {
            for letter in loom_render::text::characters(text).filter(|letter| !letter.is_ascii()) {
                measured.add(letter);
            }
        }
    });
}

pub fn page_fonts<T>(read: impl FnOnce(&PageFonts) -> T) -> Option<T> {
    ASKING.with_borrow(|asking| asking.as_ref().map(|asking| read(&asking.fonts)))
}

pub(super) const FORMAT_OPS: &[u8] = &[
    55, 56, 57, 58, 59, 60, 66, 67, 75, 81, 82, 83, 84, 85, 86, 87, 102, 103, 106,
];

const HOSTED_OPS: &[u8] = &[
    13, 55, 56, 57, 58, 59, 60, 61, 66, 67, 75, 81, 82, 83, 84, 85, 86, 87, 102, 103, 106, 107,
];

pub(super) struct Replies<'a> {
    named: &'a [Input<'a>],
    formats: Option<&'a [Input<'a>]>,
}

impl<'a> Replies<'a> {
    pub(super) fn read(fields: &[Input<'a>]) -> Option<Self> {
        match fields {
            [] => Some(Self {
                named: &[],
                formats: None,
            }),
            &[named] => Some(Self {
                named: list(named)?,
                formats: None,
            }),
            &[named, formats] => Some(Self {
                named: list(named)?,
                formats: Some(list(formats)?),
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Pending {
    bytes: usize,
    keys: BTreeSet<Vec<u8>>,
}

const KEPT_TRANSLATIONS: usize = 1024;

#[derive(Default)]
pub(super) struct Library {
    leased: Mutex<std::collections::HashSet<u64>>,
    formatter: bool,
    answers: std::sync::RwLock<HashMap<Vec<u8>, Vec<u8>>>,
    pending: Option<Mutex<Pending>>,
    asker: Option<Asker>,
    lookup: bool,
    row: std::sync::Arc<std::sync::atomic::AtomicU8>,
    facts: loom_runtime::environment::SystemFacts,
    pub(super) fonts: RwLock<Arc<PageFonts>>,
    measured: Arc<Mutex<MeasuredLetters>>,
    sound: Option<std::sync::Arc<super::audio::Seat>>,
    draws_texts: bool,
    has_own_pictures: bool,
    only_rules: bool,
}

pub(super) fn input(w: &mut Writer, v: Input<'_>) -> Option<()> {
    match v {
        Input::Null => w.byte(0),
        Input::Bool(b) => w.byte(if b { 2 } else { 1 }),
        Input::Int(i) => {
            w.byte(3)?;
            w.put(&i.to_le_bytes())
        }
        Input::Double(d) => {
            w.byte(4)?;
            w.floats(&[d])
        }
        Input::Text(t) => {
            w.byte(5)?;
            w.string(t)
        }
        Input::List(items) => {
            w.byte(6)?;
            w.count(items.len())?;
            for &item in items {
                input(w, item)?;
            }
            Some(())
        }
        Input::Rows(rows) => {
            w.byte(6)?;
            w.count(rows.count())?;
            w.put(rows.bytes())
        }
        Input::Record(fields) => {
            w.byte(7)?;
            w.count(fields.len())?;
            for &(name, value) in fields {
                w.string(name)?;
                input(w, value)?;
            }
            Some(())
        }
    }
}

const ASKED: u8 = 1;
const REFUSED: u8 = 2;

fn note<T>(row: &std::sync::atomic::AtomicU8, answer: Option<T>) -> Option<T> {
    let facts = if answer.is_some() { ASKED } else { ASKED | REFUSED };
    row.fetch_or(facts, std::sync::atomic::Ordering::Relaxed);
    answer
}

impl Library {
    pub(super) fn begin_row(&self) {
        self.row.store(0, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn row_asked(&self) -> (bool, bool) {
        let facts = self.row.load(std::sync::atomic::Ordering::Relaxed);
        (facts & ASKED != 0, facts & REFUSED != 0)
    }

    pub(super) fn environment(
        self: &std::sync::Arc<Self>,
    ) -> loom_runtime::environment::Environment<'static> {
        self.onto(loom_runtime::environment::Environment::default().with_table())
    }

    /// `environment` with what the page's host answers: translations, formats and the locale.
    pub(super) fn onto<'a>(
        self: &std::sync::Arc<Self>,
        environment: loom_runtime::environment::Environment<'a>,
    ) -> loom_runtime::environment::Environment<'a> {
        self.forget_translations();
        let environment = environment.with_library_host(self.clone());
        if let Some(asker) = self.asker {
            let environment = environment.with_owned_fact_host(HOSTED_OPS, self.clone());
            if self.lookup {
                let (library, formats) = (self.clone(), self.row.clone());
                environment
                    .with_translation_lookup(move |key| library.translated(asker, key))
                    .with_translation_formatting(move |values, key, args| {
                        let mut request = Writer(Vec::new());
                        request.string(key)?;
                        request.count(args.len())?;
                        for &arg in args {
                            request.value(values, arg, 0)?;
                        }
                        note(&formats, asker.ask_with(super::host::FORMATTED, &mut request.0, |reply| {
                            String::from_utf8(reply.to_vec()).ok()
                        }))
                    })
            } else {
                environment
            }
        } else if self.formatter {
            environment.with_owned_fact_host(FORMAT_OPS, self.clone())
        } else {
            environment
        }
    }

    pub(super) fn hosted(asker: Asker, lookup: bool) -> Self {
        Self {
            asker: Some(asker),
            lookup,
            measured: Arc::new(Mutex::new(MeasuredLetters { seen: arrived_count(), ..Default::default() })),
            ..Default::default()
        }
    }

    fn translated(&self, asker: Asker, key: &str) -> Option<String> {
        let known = if self.only_rules { None } else { self.answers.read().ok()?.get(key.as_bytes()).cloned() };
        let text = known.or_else(|| {
            let text = asker.ask_with(super::host::TRANSLATION, &mut key.as_bytes().to_vec(), |reply| Some(reply.to_vec()))?;
            if self.only_rules { return Some(text); }
            let mut answers = self.answers.write().ok()?;
            if answers.len() == KEPT_TRANSLATIONS { answers.clear(); }
            answers.insert(key.into(), text.clone());
            Some(text)
        });
        note(&self.row, text.and_then(|text| String::from_utf8(text).ok()))
    }

    pub(super) fn forget_system(&self) {
        self.facts.forget();
        self.forget_translations();
    }

    pub(super) fn forget_translations(&self) {
        if self.asker.is_some() && let Ok(mut answers) = self.answers.write() { answers.clear(); }
    }

    pub(super) fn new_letters(&self) -> Option<(bool, u64, std::sync::RwLockReadGuard<'static, ArrivedLetters>)> {
        let (arrived, mut measured) = (ARRIVED.read().ok()?, self.measured.lock().ok()?);
        let seen = measured.seen;
        Some((measured.takes(&arrived), seen, arrived))
    }

    pub(super) fn set_fonts(&self, fonts: Input<'_>) -> Option<()> {
        *self.fonts.write().ok()? = Arc::new(PageFonts::read(fonts)?);
        Some(())
    }

    pub(super) fn with_sound(self, trust: Trust) -> Self {
        let sound = self
            .asker
            .map(|asker| std::sync::Arc::new(super::audio::Seat::new(asker, trust)));
        Self { sound, ..self }
    }

    pub(super) fn with_sound_files(self, trust: Trust, files: Option<u64>) -> Self {
        let seat = self.asker.map(|asker| super::audio::Seat::new(asker, trust).with_files(files));
        Self { sound: seat.map(std::sync::Arc::new), ..self }
    }

    /// Nobody tells a page of rules that the language changed, so it asks for every translation.
    pub(super) fn with_only_rules(self, only_rules: bool) -> Self {
        Self { only_rules, ..self }
    }

    pub(super) fn with_drawn_texts(self, draws_texts: bool) -> Self {
        Self { draws_texts, ..self }
    }

    pub(super) fn with_own_pictures(self) -> Self {
        Self { has_own_pictures: true, ..self }
    }

    pub(super) fn has_own_pictures(&self) -> bool {
        self.has_own_pictures
    }

    pub(super) fn draws_texts(&self) -> bool {
        self.draws_texts
    }

    pub(super) fn with_sound_of(self, page: &Self) -> Self {
        let sound = page.sound.clone();
        Self { sound, ..self }
    }

    pub(super) fn sound(&self) -> Option<&super::audio::Seat> {
        self.sound.as_deref()
    }

    pub(super) fn lend_fonts(&self) -> Question {
        self.question(None)
    }

    fn question(&self, measured: Option<Arc<Mutex<MeasuredLetters>>>) -> Question {
        let fonts = self
            .fonts
            .read()
            .map(|fonts| fonts.clone())
            .unwrap_or_default();
        Question(ASKING.replace(Some(Asking { fonts, measured })))
    }

    fn ask(
        &self,
        kind: u32,
        head: impl FnOnce(&mut Writer) -> Option<()>,
        args: &[Value],
        call: &mut LibraryCall<'_, '_>,
    ) -> Result<()> {
        let Some(asker) = self.asker else {
            return Ok(());
        };
        let mut request = Writer(Vec::new());
        head(&mut request)
            .and_then(|()| request.count(args.len()))
            .and_then(|()| {
                args.iter()
                    .try_for_each(|&arg| request.value(call.values(), arg, 0))
            })
            .ok_or(Error::Limit("host request"))?;
        let answer = asker.ask_with(kind, &mut request.0, |answer| {
            Some(packet(answer, |input| Some(call.answer(input))))
        });
        match if kind == FUNCTION { note(&self.row, answer) } else { answer } {
            Some(Some(res)) => res,
            Some(None) => Err(Error::InvalidReference),
            None => Ok(()),
        }
    }

    pub(super) fn new(rows: Replies<'_>, discover: bool) -> Option<Self> {
        let mut host = Self {
            pending: discover.then(Default::default),
            formatter: rows.formats.is_some(),
            ..Default::default()
        };
        let mut budget: usize = 16 << 20;
        for (is_format, &row) in rows
            .named
            .iter()
            .map(|r| (false, r))
            .chain(rows.formats.unwrap_or_default().iter().map(|r| (true, r)))
        {
            let &[name, args, answer] = list(row)? else {
                return None;
            };
            let mut key = Writer(vec![u8::from(is_format)]);
            if is_format {
                let opcode = integer(name)?;
                if !FORMAT_OPS.contains(&opcode) {
                    return None;
                }
                let fields = list(answer)?;
                let mut batch = FormatBatch::default();
                batch.push(fields).ok()?;
                key.byte(opcode)?;
            } else {
                key.string(text(name)?)?;
            }
            let args = list(args)?;
            key.count(args.len())?;
            for &arg in args {
                input(&mut key, arg)?;
            }
            let mut value = Writer(b"LPI1".to_vec());
            input(&mut value, answer)?;
            budget = budget.checked_sub(key.0.len() + value.0.len() + 64)?;
            if host
                .answers
                .get_mut()
                .ok()?
                .insert(key.0, value.0)
                .is_some()
            {
                return None;
            }
        }
        Some(host)
    }

    pub(super) fn replace(&self, rows: Replies<'_>) -> Option<bool> {
        if rows.formats.is_some() && !self.formatter {
            return None;
        }
        if rows.named.is_empty() && rows.formats.unwrap_or_default().is_empty() {
            return Some(false);
        }
        let updates = Self::new(rows, false)?.answers.into_inner().ok()?;
        let mut answers = self.answers.write().ok()?;
        let bytes = answers
            .iter()
            .filter(|(k, _)| !updates.contains_key(*k))
            .chain(updates.iter())
            .try_fold(0usize, |used, (k, v)| {
                used.checked_add(k.len() + v.len() + 64)
            })?;
        if bytes > 16 << 20 {
            return None;
        }
        let corrects = updates
            .iter()
            .any(|(k, v)| k.first() == Some(&0) && answers.get(k).is_some_and(|old| old != v));
        answers.extend(updates);
        Some(corrects)
    }

    fn record(pending: &Mutex<Pending>, key: Vec<u8>) -> Result<()> {
        let limit = || Error::Limit("host library batch");
        let mut pending = pending.lock().map_err(|_| Error::PageFault)?;
        if !pending.keys.contains(&key) {
            let bytes = pending
                .bytes
                .checked_add(key.len() + 64)
                .ok_or_else(limit)?;
            if bytes > 16 << 20 {
                return Err(limit());
            }
            pending.bytes = bytes;
            pending.keys.insert(key);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn requests(&self) -> Option<Option<Vec<u8>>> {
        let Some(pending) = &self.pending else {
            return Some(None);
        };
        let pending = pending.lock().ok()?;
        if pending.keys.is_empty() {
            return Some(None);
        }
        let tag = pending.keys.first()?.first()?;
        let group = pending.keys.iter().take_while(|k| k.first() == Some(tag));
        let mut w = Writer(if *tag == 0 { b"LPQ1" } else { b"LPB1" }.to_vec());
        w.count(group.clone().count())?;
        for key in group {
            w.put(&key[1..])?;
        }
        Some(Some(w.0))
    }
}

impl Library {
    pub(super) fn released_rows(&self, session: Option<&loom_runtime::session::Session<'_>>) -> Option<Vec<u64>> {
        let mut held = self.leased.lock().ok()?;
        let Some(session) = session else {
            held.clear();
            return Some(Vec::new());
        };
        let nodes = session.leased_lists();
        if nodes.is_empty() { return Some(held.drain().collect()); }
        let live: std::collections::HashSet<_> = session.instances().iter().filter(|i| i.kind == 19 && nodes.contains(&i.node.0)).map(|i| i.identity.0).collect();
        let gone = held.difference(&live).copied().collect();
        held.retain(|id| live.contains(id));
        Some(gone)
    }
}

impl LibraryHost for Library {
    fn allows_missing_actions(&self) -> bool { self.asker.is_some() }

    fn prepare_row(&self, node: u32, row: u64, key: Value, item: Value, values: Values<'_>) -> Result<()> {
        let Some(asker) = self.asker else { return Err(Error::InvalidReference) };
        if self.leased.lock().map_err(|_| Error::PageFault)?.contains(&row) { return Ok(()) }
        let mut w = Writer(Vec::new());
        w.u32(node).and_then(|_| w.put(&row.to_le_bytes())).and_then(|_| w.value(values, key, 0)).and_then(|_| w.value(values, item, 0)).ok_or(Error::Limit("host row"))?;
        if asker.ask_with(super::host::ROW_PREPARE, &mut w.0, |reply| (reply == [1]).then_some(())).is_none() { return Err(Error::InvalidReference) }
        self.leased.lock().map_err(|_| Error::PageFault)?.insert(row);
        Ok(())
    }

    fn perform(&self, name: &str, args: &[Value], values: Values<'_>) -> bool {
        self.sound
            .as_ref()
            .is_some_and(|seat| seat.perform(name, args, values))
    }

    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if let Some(seat) = self.sound.as_ref().filter(|_| name.starts_with("audio.")) {
            note(&self.row, Some(()));
            return seat.answer(name, args, call);
        }
        if self.asker.is_some() {
            if asks_letters(name) && let Some(&queries) = LETTERS.get() {
                let _question = self.question(Some(self.measured.clone()));
                return call.answer_letters(name, args, queries);
            }
            return self.ask(FUNCTION, |w| w.string(name), args, call);
        }
        let limit = || Error::Limit("host library batch");
        let mut key = Writer(vec![0]);
        key.string(name).ok_or_else(limit)?;
        key.count(args.len()).ok_or_else(limit)?;
        for &arg in args {
            key.value(call.values(), arg, 0).ok_or_else(limit)?;
        }
        if let Some(answer) = self
            .answers
            .read()
            .map_err(|_| Error::PageFault)?
            .get(&key.0)
        {
            return packet(answer, |input| Some(call.answer(input)))
                .ok_or(Error::InvalidReference)?;
        }
        if let Some(pending) = &self.pending {
            Self::record(pending, key.0)?;
            call.answer(Input::Null)?;
        }
        Ok(())
    }

    fn standard(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        match self.asker {
            Some(asker) if self.lookup => {
                loom_runtime::environment::system_library(&Standing(asker, &self.facts), name, args, call)
            }
            _ => Ok(()),
        }
    }

    fn builtin(&self, opcode: u8, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if self.lookup && uses_locale_fields(opcode) {
            return Ok(());
        }
        if self.lookup && opcode == super::host::SYMBOL_AVAILABLE {
            let available = match (self.asker, args) {
                (Some(asker), [Value::String(name)]) => asker.draws_symbol(call.values().string(*name)?),
                _ => false,
            };
            return call.answer(Input::Bool(available));
        }
        if self.lookup && opcode == super::host::IMAGE_SIZE {
            if let (Some(asker), [Value::String(name)]) = (self.asker, args)
                && let Some(size) = asker.image_dimensions(call.values().string(*name)?)
            {
                let sides = size.map(|n| {
                    if n.fract() == 0.0 { Input::Int(n as i64) } else { Input::Double(n) }
                });
                return call.answer(Input::List(&sides));
            }
            return call.answer(Input::Null);
        }
        self.ask(BUILTIN, |w| w.byte(opcode), args, call)
    }
}

fn uses_locale_fields(opcode: u8) -> bool {
    matches!(opcode, 55..=60 | 66 | 67 | 75 | 81..=87 | 102 | 103)
}

impl FactHost for Library {
    fn formats(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Option<FormatBatch>> {
        if self.lookup && let Some(asker) = self.asker {
            let mut batch = FormatBatch::default();
            let host = Standing(asker, &self.facts);
            for query in queries {
                loom_runtime::environment::system_fields(&host, values, query, &mut batch)?;
            }
            return Ok(Some(batch));
        }
        let answers = self.answers.read().map_err(|_| Error::PageFault)?;
        let limit = || Error::Limit("formatter query");
        let mut batch = FormatBatch::default();
        let mut missing = false;
        for query in queries {
            let mut key = Writer(vec![1, query.opcode]);
            key.count(query.arguments.len()).ok_or_else(limit)?;
            for &arg in query.arguments {
                key.value(values, arg, 0).ok_or_else(limit)?;
            }
            if let Some(reply) = answers.get(&key.0) {
                packet(reply, |value| Some(batch.push(list(value)?)))
                    .ok_or(Error::InvalidReference)??;
            } else {
                if let Some(pending) = &self.pending {
                    Self::record(pending, key.0)?;
                }
                missing = true;
            }
        }
        if missing {
            return Err(Error::Unsupported("missing native formatter"));
        }
        Ok(Some(batch))
    }

    fn resolve(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
        Err(Error::InvalidReference)
    }
}

#[test]
fn accepts_native_cube_roots_for_oklch() {
    let rgb = Input::List(&[Input::Int(0); 3]);
    let row = [
        Input::Int(75),
        Input::List(&[rgb]),
        Input::List(&[Input::Double(0.0); 6]),
    ];
    let replies = Replies {
        named: &[],
        formats: Some(&[Input::List(&row)]),
    };
    assert!(Library::new(replies, false).is_some());
}
