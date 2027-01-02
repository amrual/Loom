mod dates;
mod figures;
mod words;

use super::{
    color::cube_root_inputs, format_batch::FormatBatch, format_host::file_size, locale::midnight,
    locale_integer::LocaleInteger,
};
use crate::{
    environment::Query,
    host::LibraryCall,
    model::Value,
    session::Input::{self, Bool, Double, Int, Null, Text},
    values::{Error, Result, Values},
};
use dates::{Calendar, Names, Offsets, Pattern};
use figures::Figures;
use std::{
    borrow::{Borrow, Cow},
    collections::HashMap,
    hash::Hash,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, atomic::{AtomicU64, Ordering}},
};
use words::{Lengths, Sizes, Spans};

const DECIMAL: i64 = 1;
const CURRENCY: i64 = 2;
const PERCENT: i64 = 3;
const TEMPLATE: i64 = 5;
const MOST_KEPT: usize = 4096;
const MOST_ASKED: usize = 240;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Question {
    Number,
    Date,
    Clock,
    Template,
    Relative,
    Size,
    Duration,
    Separators,
    Name,
    Offsets,
    ZoneName = 13,
    Months,
    Figures,
    Place,
    Pattern,
    Fields,
}

type Near = Arc<[Option<[String; 2]>]>;

#[derive(Default)]
struct Kept {
    places: HashMap<String, Option<i64>>,
    zones: HashMap<String, Option<i64>>,
    texts: HashMap<String, Option<String>>,
    lists: HashMap<String, Vec<Option<String>>>,
    figures: HashMap<(i64, i64, i64, String), Option<Arc<Figures>>>,
    sizes: HashMap<(i64, usize), Option<Arc<Sizes>>>,
    lengths: HashMap<(i64, bool), Option<Arc<Lengths>>>,
    spans: HashMap<i64, Option<Arc<Spans>>>,
    patterns: HashMap<String, Option<Arc<Pattern>>>,
    names: HashMap<String, Option<Names>>,
    calendars: HashMap<(i64, i64, i64), Option<Arc<Calendar>>>,
    offsets: HashMap<(i64, i64), Offsets>,
    near: HashMap<i64, Option<Near>>,
}

fn kept() -> MutexGuard<'static, Kept> {
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Default::default);
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

fn keep<K, Q, T>(part: impl Fn(&mut Kept) -> &mut HashMap<K, T>, key: &Q, make: impl FnOnce() -> Result<T>) -> Result<T>
where
    K: Borrow<Q> + Hash + Eq,
    Q: ToOwned<Owned = K> + Hash + Eq + ?Sized,
    T: Clone,
{
    if let Some(found) = part(&mut kept()).get(key) {
        return Ok(found.clone());
    }
    let made = make()?;
    let mut kept = kept();
    let part = part(&mut kept);
    if part.len() >= MOST_KEPT {
        part.clear();
    }
    part.insert(key.to_owned(), made.clone());
    Ok(made)
}

fn words(text: &Option<String>) -> Input<'_> {
    text.as_deref().map_or(Null, Text)
}

#[derive(Clone, Copy)]
struct Look<'a> {
    pattern: Option<&'a str>,
    styles: [i64; 2],
    calendar: i64,
}

fn skeleton(source: &str) -> Cow<'_, str> {
    if source.contains('w') { Cow::Borrowed(source) } else { Cow::Owned(source.replace('Y', "y")) }
}

fn styles(name: &str) -> Option<[i64; 2]> {
    Some(match name {
        "short" => [1, 0],
        "medium" => [2, 0],
        "long" => [3, 0],
        "full" => [4, 0],
        "time" => [0, 1],
        "dateTime" => [2, 1],
        "shortDateTime" => [1, 1],
        "longDateTime" => [3, 1],
        "mediumDateTime" | "dateTimeSeconds" => [2, 2],
        _ => return None,
    })
}

static SYSTEM_REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct SystemFacts(Mutex<Option<(u64, [i64; 6])>>);

impl SystemFacts {
    fn held(&self) -> MutexGuard<'_, Option<(u64, [i64; 6])>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn forget(&self) {
        *self.held() = None;
    }

    pub fn forget_all() {
        SYSTEM_REVISION.fetch_add(1, Ordering::Release);
    }
}

fn read_facts(facts: &[Input<'_>]) -> Option<[i64; 6]> {
    facts.iter().map(|&fact| integer(fact)).collect::<Option<Vec<_>>>()?.try_into().ok()
}

pub trait SystemHost {
    fn ask(&self, question: u8, arguments: &[Input<'_>], read: &mut dyn FnMut(&[Input<'_>])) -> Result<()>;

    fn facts(&self) -> Option<&SystemFacts> {
        None
    }
}

#[derive(Clone, Copy)]
struct System<'a> {
    host: &'a dyn SystemHost,
    facts: [i64; 6],
}

fn integer<T: TryFrom<i64>>(value: Input<'_>) -> Option<T> {
    if let Int(n) = value { n.try_into().ok() } else { None }
}

impl<'a> System<'a> {
    fn new(host: &'a dyn SystemHost) -> Result<Self> {
        let revision = SYSTEM_REVISION.load(Ordering::Acquire);
        let cell = host.facts();
        if let Some((seen, facts)) = cell.and_then(|facts| *facts.held())
            && seen == revision
        {
            return Ok(Self { host, facts });
        }
        let facts = Self { host, facts: [0; 6] }.ask(Question::Place, &[], read_facts)?;
        if let Some(cell) = cell {
            *cell.held() = Some((revision, facts));
        }
        Ok(Self { host, facts })
    }
}

impl System<'_> {
    fn ask<R>(
        self,
        question: Question,
        arguments: &[Input<'_>],
        read: impl FnOnce(&[Input<'_>]) -> Option<R>,
    ) -> Result<R> {
        let (mut read, mut answer) = (Some(read), None);
        self.host.ask(question as u8, arguments, &mut |reply| answer = read.take().and_then(|read| read(reply)))?;
        answer.ok_or(Error::InvalidReference)
    }

    fn text(self, question: Question, arguments: &[Input<'_>]) -> Result<Option<String>> {
        self.ask(question, arguments, |reply| match *reply {
            [Text(text)] => Some(Some(text.to_owned())),
            [] | [Null] => Some(None),
            _ => None,
        })
    }

    fn key(self, question: Question, arguments: &[Input<'_>]) -> String {
        format!("{}|{:?}|{arguments:?}", question as u8, self.facts)
    }

    fn kept_text(self, question: Question, arguments: &[Input<'_>]) -> Result<Option<String>> {
        keep(|kept| &mut kept.texts, &self.key(question, arguments), || self.text(question, arguments))
    }

    fn list(self, question: Question, arguments: &[Input<'_>]) -> Result<Vec<Option<String>>> {
        keep(
            |kept| &mut kept.lists,
            &self.key(question, arguments),
            || {
                self.ask(question, arguments, |reply| {
                    let text = |&text: &Input<'_>| match text {
                        Text(text) => Some(Some(text.to_owned())),
                        Null => Some(None),
                        _ => None,
                    };
                    reply.iter().map(text).collect()
                })
            },
        )
    }

    fn place(self, locale: Input<'_>) -> Result<Option<i64>> {
        Ok(Some(match locale {
            Text(name) => {
                return keep(
                    |kept| &mut kept.places,
                    name,
                    || {
                        self.ask(Question::Place, &[locale], |reply| match *reply {
                            [Int(place)] => Some(Some(place)),
                            [Null] => Some(None),
                            _ => None,
                        })
                    },
                );
            }
            Null => self.facts[0],
            Bool(counts_numbers) => self.facts[1 + usize::from(counts_numbers)],
            _ => self.facts[3],
        }))
    }

    fn figures(
        self,
        style: i64,
        place: i64,
        locale: Input<'_>,
        code: Input<'_>,
        digits: Input<'_>,
    ) -> Option<Arc<Figures>> {
        let shift = if style == PERCENT { 2 } else { 0 };
        let code_key = if let Text(code) = code { code.to_owned() } else { String::new() };
        keep(
            |kept| &mut kept.figures,
            &(place, style, integer(digits).unwrap_or(-1), code_key),
            || {
                let arguments: Vec<_> =
                    [Int(style), locale, code, digits].into_iter().chain(Figures::samples(shift)).collect();
                self.ask(Question::Figures, &arguments, |reply| Some(Figures::read(shift, reply).map(Arc::new)))
            },
        )
        .unwrap_or(None)
    }

    fn plain(self, place: i64, locale: Input<'_>) -> Option<Arc<Figures>> {
        self.figures(DECIMAL, place, locale, Null, Null)
    }

    fn number(
        self,
        style: i64,
        value: Input<'_>,
        locale: Input<'_>,
        code: Input<'_>,
        digits: Input<'_>,
    ) -> Result<Option<String>> {
        let Some(place) = self.place(locale)? else { return Ok(None) };
        if let Some(text) = self.figures(style, place, locale, code, digits).and_then(|figures| figures.text(value)) {
            return Ok(Some(text));
        }
        self.kept_text(Question::Number, &[value, Int(style), locale, code, digits])
    }

    fn lengths(self, is_full: bool) -> Option<(Arc<Figures>, Arc<Lengths>)> {
        let figures = self.plain(self.facts[0], Null)?;
        let lengths = keep(
            |kept| &mut kept.lengths,
            &(self.facts[0], is_full),
            || {
                let arguments: Vec<_> =
                    [Null, Bool(is_full), Null].into_iter().chain(Lengths::samples(is_full)).collect();
                self.ask(Question::Duration, &arguments, |reply| {
                    Some(Lengths::read(is_full, reply, &figures).map(Arc::new))
                })
            },
        );
        Some((figures, lengths.ok()??))
    }

    fn duration(self, seconds: f64, is_full: bool) -> Result<Option<String>> {
        if let Some((figures, lengths)) = self.lengths(is_full)
            && let Some(text) = lengths.text(seconds, &figures)
        {
            return Ok(Some(text));
        }
        self.kept_text(Question::Duration, &[Double(seconds), Bool(is_full)])
    }

    fn sizes(self, exponent: usize) -> Option<(Arc<Figures>, Arc<Sizes>)> {
        let figures = self.figures(DECIMAL, self.facts[0], Null, Null, Int(1))?;
        let sizes = keep(
            |kept| &mut kept.sizes,
            &(self.facts[0], exponent),
            || {
                let arguments: Vec<_> =
                    [Null, Int(exponent as i64), Null, Null].into_iter().chain(Sizes::samples()).collect();
                self.ask(Question::Size, &arguments, |reply| Some(Sizes::read(reply, &figures).map(Arc::new)))
            },
        );
        Some((figures, sizes.ok()??))
    }

    fn size(self, bytes: Input<'_>, count: f64, exponent: usize) -> Result<Option<String>> {
        if let Some((figures, sizes)) = self.sizes(exponent)
            && let Some(text) = sizes.text(count, &figures)
        {
            return Ok(Some(text));
        }
        self.kept_text(Question::Size, &[Double(count), Int(exponent as i64), Null, bytes])
    }

    fn spans(self) -> Option<(Arc<Figures>, Arc<Spans>)> {
        let figures = self.plain(self.facts[0], Null)?;
        let spans = keep(
            |kept| &mut kept.spans,
            &self.facts[0],
            || {
                let mut texts = Vec::new();
                for samples in Spans::samples().chunks(MOST_ASKED) {
                    let arguments = [&[Null; 4], samples].concat();
                    self.ask(Question::Relative, &arguments, |reply| {
                        texts.extend(words::texts(reply).unwrap_or_default().into_iter().map(str::to_owned));
                        Some(())
                    })?;
                }
                Ok(Spans::read(&texts, &figures).map(Arc::new))
            },
        );
        Some((figures, spans.ok()??))
    }

    fn relative(self, date: f64, reference: f64) -> Result<Option<String>> {
        if let Some((figures, spans)) = self.spans()
            && let Some((unit, number)) = self.since(date, reference)?
            && let Some(text) = spans.text(unit, number, &figures)
        {
            return Ok(Some(text));
        }
        self.kept_text(Question::Relative, &[Double(date), Double(reference)])
    }

    fn template(self, source: &str, locale: Input<'_>) -> Result<Option<String>> {
        self.kept_text(Question::Template, &[Text(&skeleton(source)), locale])
    }

    fn asked_date(self, seconds: f64, look: Look<'_>, locale: Input<'_>, zone: Input<'_>) -> Result<Option<String>> {
        let ask = |pattern: Option<&str>| {
            let [date, time] = look.styles;
            let arguments =
                [Double(seconds), pattern.map_or(Null, Text), Int(date), Int(time), Int(look.calendar), locale, zone];
            self.ask(Question::Date, &arguments, |reply| match *reply {
                [Null] => Some((None, false)),
                [Text(text)] => Some((Some(text.to_owned()), false)),
                [Text(text), Bool(moved)] => Some((Some(text.to_owned()), moved)),
                _ => None,
            })
        };
        let (text, moved) = ask(look.pattern)?;
        let Some(pattern) = look.pattern.filter(|pattern| moved && pattern.contains(['z', 'v', 'V'])) else {
            return Ok(text);
        };
        if look.styles[0] == TEMPLATE {
            let Some(pattern) = self.template(pattern, locale)? else {
                return Ok(None);
            };
            return self.asked_date(seconds, Look { pattern: Some(&pattern), styles: [0, 0], ..look }, locale, zone);
        }
        let named = replacing(pattern, |field| {
            zone_field(field)?;
            self.zone_name(field, seconds, self.place(locale).ok()??, locale, zone).ok()?
        });
        Ok(ask(Some(&named))?.0)
    }

    fn row(self, values: Values<'_>, query: &Query<'_>, batch: &mut FormatBatch) -> Result<()> {
        let argument = |i: usize| query.arguments.get(i).copied().unwrap_or(Value::Null);
        let name = |i: usize| match argument(i) {
            Value::String(id) => values.string(id).ok(),
            _ => None,
        };
        let number = |i: usize| values.double(argument(i)).ok_or(Error::InvalidReference);
        let locale = |i: usize| name(i).map_or(Null, |name| Text(if is_plain(name) { name } else { "und" }));
        let zone = |i: usize| name(i).map_or(Null, Text);
        let fraction_digits = || values.integer(argument(1)).map_or(Null, |digits| Int(digits.clamp(0, 12)));
        let instant = || {
            let seconds = values.lookup(argument(0), "seconds")?;
            values.double(seconds).ok_or(Error::InvalidReference)
        };
        let exact = || Ok(if let Value::Int(number) = argument(0) { Int(number) } else { Double(number(0)?) });
        let text = match query.opcode {
            55 => self.number(DECIMAL, exact()?, Null, Null, fraction_digits())?,
            56 => self.number(CURRENCY, exact()?, Null, zone(1), Null)?,
            85 => self.number(PERCENT, Double(number(0)?), locale(2), Null, fraction_digits())?,
            57 => {
                let mut look = Look { pattern: None, styles: [2, 0], calendar: 0 };
                let made;
                match argument(1) {
                    Value::Null => {}
                    Value::String(id) => {
                        let source = values.string(id)?;
                        if let Some(styles) = styles(source) {
                            look.styles = styles;
                        } else {
                            made = skeleton(source);
                            look = Look { pattern: Some(&made), styles: [TEMPLATE, 0], ..look };
                        }
                    }
                    option => {
                        let field = |name: &str| match values.lookup(option, name) {
                            Ok(Value::String(id)) => values.string(id).ok(),
                            _ => None,
                        };
                        look.pattern = field("pattern");
                        look.styles = field("style").and_then(styles).unwrap_or(look.styles);
                        look.calendar = i64::from(field("calendar").is_some());
                    }
                }
                self.date(number(0)?, look, locale(2), zone(3))?
            }
            58 => self.relative(number(0)?, number(1)?)?,
            59 => {
                let (count, exponent) = file_size(number(0)?);
                let Some(label) = self.size(exact()?, count, exponent)? else {
                    return batch.push(&[Null]);
                };
                return batch.push(&[Double(count), Int(exponent as i64), Text(&label)]);
            }
            60 => self.duration(number(0)?, name(1) == Some("full"))?,
            66 => self.iso(instant()?, Text(name(1).unwrap_or("UTC")))?,
            67 => {
                let Some([start, end]) = self.day(instant()?, Text(name(1).unwrap_or("UTC")))? else {
                    return batch.push(&[Null]);
                };
                return batch.push(&[Double(start), Double(end)]);
            }
            81 => return batch.push(&[self.offset(number(0)?, zone(1))?.map_or(Null, Int)]),
            82 => {
                let look = Look { pattern: None, styles: [0, 1], calendar: 0 };
                self.date(number(0)? * 3600. + number(1)? * 60., look, locale(2), Text("UTC"))?
            }
            83 => self.template("j", locale(0))?,
            84 => self.template(name(0).ok_or(Error::InvalidReference)?, locale(1))?,
            86 => {
                let code = name(0).ok_or(Error::InvalidReference)?.to_ascii_uppercase();
                let named = |locale| self.list(Question::Name, &[Int(0), Text(&code), locale]);
                let own = named(locale(1))?;
                let Some(own) = own.first() else {
                    return batch.push(&[Null]);
                };
                return batch.push(&[words(own), words(named(Text("en"))?.first().unwrap_or(&None))]);
            }
            87 | 102 => {
                let locale = if query.opcode == 87 { Null } else { locale(1) };
                let marks = self.list(Question::Separators, &[locale])?;
                let [short, decimal, grouping] = &marks[..] else {
                    return batch.push(&[Null]);
                };
                return if query.opcode == 87 {
                    batch.push(&[words(decimal), words(grouping)])
                } else {
                    batch.push(&[words(short)])
                };
            }
            103 => {
                let calendar = if name(4) == Some("current") { 2 } else { 0 };
                self.date(number(0)?, Look { pattern: name(1), styles: [0, 0], calendar }, locale(2), zone(3))?
            }
            _ => return Err(Error::Unsupported("missing native formatter")),
        };
        batch.push(&[words(&text)])
    }

    fn library(self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        let values = call.values();
        let first = args.first().copied().unwrap_or(Value::Null);
        let seconds = values.double(first).filter(|seconds| seconds.abs() < 1e12);
        match name {
            "format.time" | "format.dateTime" => {
                let seconds = seconds.ok_or(Error::InvalidReference)?;
                let text = self.clock(seconds, name == "format.dateTime")?;
                call.finish(name, args, &[words(&text)])
            }
            "format.number" => {
                let number = LocaleInteger::library_number(values, first).ok_or(Error::InvalidReference)?;
                let text = self.number(DECIMAL, Int(number), Bool(true), Null, Null)?;
                call.finish(name, args, &[Int(number), words(&text)])
            }
            "format.languageName" | "format.regionName" | "format.scriptName" => {
                let kind = if name == "format.languageName" {
                    1
                } else if name == "format.regionName" {
                    2
                } else {
                    3
                };
                let given = match args.get(1) {
                    Some(&given @ Value::String(_)) => Some(values.text(given)?),
                    _ => None,
                };
                let locale = given.as_deref().map_or(Bool(false), Text);
                let text = self.kept_text(Question::Name, &[Int(kind), Text(&values.text(first)?), locale])?;
                call.finish(name, args, &[words(&text)])
            }
            "time.tzOffset" | "time.dateParts" => {
                let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok();
                let seconds = seconds.or_else(|| Some(now()?.as_secs_f64())).unwrap_or(0.);
                let offset = self.offset(seconds, Bool(true))?.ok_or(Error::InvalidReference)?;
                call.finish(name, args, &[Int(offset)])
            }
            "time.dayStart" => {
                let fields: Vec<_> = args.iter().filter_map(|&field| values.integer(field)).collect();
                let &[year, month, day] = &fields[..] else {
                    return Err(Error::InvalidReference);
                };
                if let Some(midnight) = midnight(year, month, day)
                    && let Some(start) = self.day_start(midnight, Bool(true))?
                {
                    return call.finish(name, args, &[Int(day), Double(start as f64)]);
                }
                call.finish(name, args, &[Null])
            }
            _ => Ok(()),
        }
    }
}

pub fn system_fields(
    host: &dyn SystemHost,
    values: Values<'_>,
    query: &Query<'_>,
    batch: &mut FormatBatch,
) -> Result<()> {
    if query.opcode == 75 {
        let [l, m, s] = cube_root_inputs(values, query.arguments.first().copied().unwrap_or(Value::Null))?;
        return batch.push(&[l, m, s, l.cbrt(), m.cbrt(), s.cbrt()].map(Double));
    }
    System::new(host)?.row(values, query, batch)
}

pub fn system_library(host: &dyn SystemHost, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
    System::new(host)?.library(name, args, call)
}

fn is_plain(name: &str) -> bool {
    if cfg!(target_vendor = "apple") {
        return true;
    }
    let plain = |tag: &str| tag.len() <= 8 && !tag.contains(['=', '.', '@']);
    let (base, keyword) = name.split_once('@').map_or((name, None), |(s, k)| (s, Some(k)));
    let (name_part, encoding) = base.split_once('.').map_or((base, None), |(s, e)| (s, Some(e)));
    let mut tags = name_part.split(['-', '_']);
    if tags.next().is_none_or(|s| s.len() < 2 || !plain(s)) || !tags.all(plain) {
        return false;
    }
    if let Some(encoding) = encoding {
        let mut parts = encoding.split('-');
        if encoding.contains('_') || parts.clone().count() > 2 || !parts.all(|s| !s.is_empty() && plain(s)) {
            return false;
        }
    }
    keyword.is_none_or(|keyword| {
        let mut pair = keyword.split('=');
        pair.clone().count() == 2 && pair.all(|s| !s.is_empty() && !s.contains(['@', '.']))
    })
}

fn zone_field(field: &str) -> Option<i64> {
    Some(match field {
        "z" | "zz" | "zzz" => 1,
        "v" => 2,
        "vvvv" => 3,
        "V" => 4,
        "VV" => 5,
        "VVV" => 6,
        "VVVV" => 7,
        _ if field.starts_with('z') => 8,
        _ => return None,
    })
}

fn replacing(source: &str, mut replace: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut literal = String::new();
    let mut quoted = false;
    let flush = |out: &mut String, literal: &mut String| {
        let quotes = !literal.bytes().all(|b| b == b'\'');
        if quotes {
            out.push('\'');
        }
        out.push_str(literal);
        if quotes {
            out.push('\'');
        }
        literal.clear();
    };
    let mut iter = source.char_indices().peekable();
    while let Some((start, c)) = iter.next() {
        if c == '\'' {
            if iter.next_if(|&(_, v)| v == '\'').is_some() {
                literal.push_str("''");
            } else {
                quoted = !quoted;
            }
        } else if quoted || !c.is_ascii_alphabetic() {
            literal.push(c);
        } else {
            while iter.next_if(|&(_, v)| v == c).is_some() {}
            let end = iter.peek().map_or(source.len(), |&(i, _)| i);
            let field = &source[start..end];
            if let Some(text) = replace(field) {
                literal.push_str(&text.replace('\'', "''"));
            } else {
                flush(&mut out, &mut literal);
                out.push_str(field);
            }
        }
    }
    flush(&mut out, &mut literal);
    out
}

#[cfg(test)]
mod tests {
    use super::{dates::DAY, *};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    type Say<'a> = &'a mut dyn FnMut(&[Input<'_>]);

    impl<F: Fn(u8, &[Input<'_>], Say<'_>)> SystemHost for F {
        fn ask(&self, question: u8, arguments: &[Input<'_>], read: Say<'_>) -> Result<()> {
            self(question, arguments, read);
            Ok(())
        }
    }

    fn system(host: &dyn SystemHost) -> System<'_> {
        System::new(host).unwrap()
    }

    fn places(first: i64, arguments: &[Input<'_>], say: Say<'_>) {
        if arguments.is_empty() {
            say(&[0, 1, 2, 3, 4, 5].map(|place| Int(first + place)));
        } else {
            say(&[Int(first + 5 + arguments.len() as i64)]);
        }
    }

    fn say_all(texts: Vec<String>, say: Say<'_>) {
        say(&texts.iter().map(|text| Text(text)).collect::<Vec<_>>());
    }

    fn amount(value: Input<'_>, most: usize) -> String {
        let value = match value {
            Int(n) => n as f64,
            Double(n) => n,
            _ => panic!(),
        };
        let text = format!("{:.most$}", value.abs());
        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let mut out = String::from(if value.is_sign_negative() { "-" } else { "" });
        for (i, digit) in whole.chars().enumerate() {
            let rest = whole.len() - i;
            if i > 0 && (rest == 3 || rest > 3 && (rest - 3).is_multiple_of(2)) {
                out.push('.');
            }
            out.push(digit);
        }
        let fraction = fraction.trim_end_matches('0');
        if fraction.is_empty() { out } else { out + "," + fraction }
    }

    fn numbers(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
        if let (15, [_, _, _, digits, samples @ ..]) = (question, arguments) {
            let most = integer(*digits).unwrap_or(3);
            say_all(samples.iter().map(|&value| amount(value, most)).collect(), say);
        }
    }

    #[test]
    fn numbers_are_written_with_one_question_for_a_language() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            if question == 16 {
                return places(2000, arguments, say);
            }
            ASKED.fetch_add(1, Relaxed);
            numbers(question, arguments, say);
        }
        let text = |value| system(&host).number(DECIMAL, value, Null, Null, Null).unwrap().unwrap();
        for number in (-500..500).chain([12_345, 123_456, 1_234_567, -98_765_432]) {
            assert_eq!(text(Int(number)), amount(Int(number), 3));
            let part = number as f64 * 1.37;
            assert_eq!(text(Double(part)), amount(Double(part), 3), "{part}");
        }
        assert_eq!(text(Int(1_234_567)), "12.34.567");
        assert_eq!(text(Int(i64::MAX)), "92.23.37.20.36.85.47.75.807");
        assert_eq!(text(Int(i64::MIN)), "-92.23.37.20.36.85.47.75.808");
        assert_eq!(text(Double(1e18)), "10.00.00.00.00.00.00.00.000");
        assert_eq!(ASKED.load(Relaxed), 1);
    }

    #[test]
    fn halves_go_to_the_even_digit_of_the_shortest_decimal() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2010, arguments, say),
                (15, [_, _, _, _, samples @ ..]) => {
                    let text = |&value: &Input<'_>| {
                        let (value, text) = match value {
                            Int(n) => (n as f64, n.unsigned_abs().to_string()),
                            Double(n) => (n, n.abs().to_string()),
                            _ => panic!(),
                        };
                        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
                        let hundredths: i128 =
                            format!("{whole}{:0<2}", &fraction[..fraction.len().min(2)]).parse().unwrap();
                        let rest = fraction.get(2..).unwrap_or("").trim_end_matches('0');
                        let up = rest > "5" || rest == "5" && hundredths % 2 == 1;
                        let shown = hundredths + i128::from(up);
                        let sign = if value.is_sign_negative() { "(" } else { "" };
                        format!("{sign}{}.{:02} F", shown / 100, shown % 100)
                    };
                    say_all(samples.iter().map(text).collect(), say);
                }
                _ => panic!("{question}"),
            }
        }
        for (value, expected) in [
            (1.005, "1.00 F"),
            (1e15 + 0.25, "1000000000000000.20 F"),
            (1e15 + 0.75, "1000000000000000.80 F"),
            (1.015, "1.02 F"),
            (2.675, "2.68 F"),
            (0.125, "0.12 F"),
            (-9.995, "(10.00 F"),
            (0.004, "0.00 F"),
        ] {
            let text = system(&host).number(CURRENCY, Double(value), Null, Text("FFF"), Null).unwrap().unwrap();
            assert_eq!(text, expected);
        }
    }

    #[test]
    fn a_language_that_writes_numbers_in_its_own_way_is_asked_once_for_each() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2020, arguments, say),
                (15, [_, _, _, _, samples @ ..]) => say_all(vec!["one".into(); samples.len()], say),
                (0, [Int(number), ..]) => {
                    ASKED.fetch_add(1, Relaxed);
                    say(&[Text(&format!("<{number}>"))]);
                }
                _ => panic!("{question}"),
            }
        }
        for _ in 0..3 {
            for number in 0..5 {
                let text = system(&host).number(DECIMAL, Int(number), Null, Null, Null).unwrap().unwrap();
                assert_eq!(text, format!("<{number}>"));
            }
        }
        assert_eq!(ASKED.load(Relaxed), 5);
    }

    fn label(count: f64, exponent: i64) -> String {
        let unit = if exponent > 0 {
            "MB"
        } else if count.round() == 1. {
            "byte"
        } else {
            "bytes"
        };
        format!("{} {unit}", amount(Double(count), 1))
    }

    #[test]
    fn a_file_size_asks_once_for_the_words_of_its_unit() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2030, arguments, say),
                (5, [Null, Int(exponent), Null, Null, counts @ ..]) => {
                    ASKED.fetch_add(1, Relaxed);
                    let count = |count: &Input<'_>| if let Double(count) = *count { count } else { panic!() };
                    say_all(counts.iter().map(|size| label(count(size), *exponent)).collect(), say);
                }
                _ => numbers(question, arguments, say),
            }
        }
        for bytes in (0..1200).chain((0..400).map(|step| 1_000_000 + step * 2_487_653)) {
            let (count, exponent) = file_size(bytes as f64);
            if exponent == 1 {
                continue;
            }
            let text = system(&host).size(Int(bytes), count, exponent).unwrap().unwrap();
            assert_eq!(text, label(count, exponent as i64), "{bytes}");
        }
        assert_eq!(ASKED.load(Relaxed), 2);
    }

    #[test]
    fn a_file_size_that_depends_on_every_byte_is_asked_for_each_count() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2040, arguments, say),
                (5, [Double(_), _, Null, Int(bytes)]) => say(&[Text(&bytes.to_string())]),
                (5, _) => say(&[Null]),
                _ => numbers(question, arguments, say),
            }
        }
        for bytes in [1_234, 1_200, i64::MAX, 1_234] {
            let (count, exponent) = file_size(bytes as f64);
            assert_eq!(system(&host).size(Int(bytes), count, exponent).unwrap().unwrap(), bytes.to_string());
        }
    }

    fn spoken(seconds: i64, joiner: &str) -> String {
        let lengths = [(86_400, "d"), (3_600, "h"), (60, "min"), (1, "s")];
        let parts = |mut rest: i64| {
            let mut parts = Vec::new();
            for (length, unit) in lengths {
                if rest >= length {
                    parts.push((length, format!("{} {unit}", rest / length)));
                    rest %= length;
                }
            }
            parts
        };
        let smallest = parts(seconds).iter().take(2).last().map_or(1, |part| part.0);
        let shown: Vec<_> =
            parts((seconds + smallest / 2) / smallest * smallest).into_iter().map(|part| part.1).collect();
        if shown.is_empty() { "0 s".into() } else { shown.join(joiner) }
    }

    #[test]
    fn a_duration_is_joined_from_the_pieces_of_its_language() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2050, arguments, say),
                (6, [Null, Bool(false), Null, samples @ ..]) => {
                    ASKED.fetch_add(1, Relaxed);
                    let seconds = |sample: &Input<'_>| if let Double(n) = *sample { n as i64 } else { panic!() };
                    let texts =
                        samples.iter().map(|sample| spoken(seconds(sample), " und ").replace("1157 d", "1.157 d"));
                    say_all(texts.collect(), say);
                }
                _ => numbers(question, arguments, say),
            }
        }
        for seconds in (0..86_370).chain([86_399, 86_400, 90_061, 129_599, 259_205, 8_000_000]) {
            assert_eq!(
                system(&host).duration(seconds as f64 + 0.9, false).unwrap().unwrap(),
                spoken(seconds, " und "),
                "{seconds}"
            );
        }
        assert_eq!(ASKED.load(Relaxed), 1);
    }

    #[test]
    fn a_language_that_changes_its_words_is_asked_for_the_whole_duration() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            let text = |seconds: f64| {
                let text = spoken(seconds as i64, " + ");
                if text.contains('+') { text.to_uppercase() } else { text }
            };
            match (question, arguments) {
                (16, _) => places(2060, arguments, say),
                (6, [Double(seconds), Bool(false)]) => say(&[Text(&text(*seconds))]),
                (6, [_, _, _, samples @ ..]) => {
                    say_all(
                        samples.iter().map(|sample| if let Double(n) = *sample { text(n) } else { panic!() }).collect(),
                        say,
                    );
                }
                _ => numbers(question, arguments, say),
            }
        }
        assert_eq!(system(&host).duration(75., false).unwrap().unwrap(), "1 MIN + 15 S");
        assert_eq!(system(&host).duration(60., false).unwrap().unwrap(), "1 min");
    }

    const CHANGES: [(i64, i64); 7] = [
        (1_600_000_000, 3_600),
        (day(2021, 3, 28) - 3_600, 7_200),
        (day(2021, 10, 31) - 7_200, 3_600),
        (day(2022, 3, 27) + 3_600, 7_200),
        (day(2022, 10, 30) - 3_600, 3_600),
        (day(2023, 12, 30) - 3_600, 90_000),
        (day(2024, 6, 1), 86_400),
    ];

    const fn day(year: i64, month: i64, date: i64) -> i64 {
        let shifted = if month > 2 { month - 3 } else { month + 9 };
        let year = if month > 2 { year } else { year - 1 };
        (year * 365 + year / 4 - year / 100 + year / 400 + (153 * shifted + 2) / 5 + date - 1 - 719_468) * DAY
    }

    fn offsets(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
        let (9, [zone, Int(from), Int(to)]) = (question, arguments) else {
            return numbers(question, arguments, say);
        };
        let changes = CHANGES.iter().filter(|change| matches!(zone, Null | Bool(_)) && (from..to).contains(&&change.0));
        let first = [Int(*from), Int(if matches!(zone, Null | Bool(_)) { 3_600 } else { 0 })];
        say(&first.into_iter().chain(changes.flat_map(|&(at, offset)| [Int(at), Int(offset)])).collect::<Vec<_>>());
    }

    #[test]
    fn a_day_starts_where_the_clock_first_shows_it() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            if question == 16 {
                return places(2070, arguments, say);
            }
            ASKED.fetch_add(1, Relaxed);
            offsets(question, arguments, say);
        }
        for (date, expected) in [
            ((2021, 3, 27), Some(day(2021, 3, 27) - 3_600)),
            ((2021, 3, 28), Some(day(2021, 3, 28) - 3_600)),
            ((2021, 3, 29), Some(day(2021, 3, 29) - 7_200)),
            ((2021, 10, 31), Some(day(2021, 10, 31) - 3_600)),
            ((2021, 11, 1), Some(day(2021, 11, 1) - 3_600)),
            ((2022, 3, 27), Some(day(2022, 3, 27) - 3_600)),
            ((2022, 3, 28), Some(day(2022, 3, 28) - 7_200)),
            ((2022, 10, 30), Some(day(2022, 10, 30) - 7_200)),
            ((2022, 10, 31), Some(day(2022, 10, 31) - 3_600)),
            ((2023, 12, 30), None),
            ((2023, 12, 31), Some(day(2023, 12, 30) - 3_600)),
        ] {
            let midnight = day(date.0, date.1, date.2);
            assert_eq!(system(&host).day_start(midnight, Bool(true)).unwrap(), expected, "{date:?}");
        }
        assert_eq!(ASKED.load(Relaxed), 1);
        let ends = system(&host).day((day(2022, 3, 27) + 40_000) as f64, Null).unwrap().unwrap();
        assert_eq!(ends[1] - ends[0], 82_800.);
        let iso = |seconds, zone| system(&host).iso(seconds, zone).unwrap().unwrap();
        assert_eq!(iso(day(2022, 3, 27) as f64 + 7_200., Null), "2022-03-27T04:00:00+02:00");
        assert_eq!(iso(day(2022, 3, 27) as f64 + 7_200.25, Text("Zulu")), "2022-03-27T02:00:00.250Z");
    }

    #[test]
    fn iso_and_day_ranges_use_the_historical_offset_even_when_a_day_is_missing() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2210, arguments, say),
                (9, [Text("Paris"), Int(start), ..]) => say(&[Int(*start), Int(561)]),
                (9, [Null, Int(start), ..]) => say(&[Int(*start), Int(-36_000), Int(1_325_239_200), Int(50_400)]),
                _ => panic!("unexpected question {question}"),
            }
        }
        let system = system(&host);
        let iso = |at, zone| system.iso(at, zone).unwrap().unwrap();
        assert_eq!(iso(-2_208_988_800.33, Text("Paris")), "1900-01-01T00:09:20.670+00:09:21");
        assert_eq!(iso(-62_135_596_800., Text("UTC")), "0001-01-03T00:00:00Z");
        assert_eq!(iso(-12_219_292_801., Text("UTC")), "1582-10-04T23:59:59Z");
        assert_eq!(iso(-12_219_292_800., Text("UTC")), "1582-10-15T00:00:00Z");
        assert_eq!(midnight(1582, 10, 5), None);
        assert_eq!(midnight(1582, 10, 4), Some(-12_219_292_800 - DAY));
        assert_eq!(midnight(1500, 2, 29), midnight(1500, 3, 1).map(|d| d - DAY));
        assert_eq!(midnight(1700, 2, 29), None);
        assert_eq!(system.day_start(day(2011, 12, 30), Null).unwrap(), None);
        assert_eq!(system.day(1_325_196_000., Null).unwrap(), Some([1_325_152_800., 1_325_239_200.]));
    }

    #[test]
    fn the_time_between_two_dates_is_counted_in_its_largest_unit() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            if question == 16 { places(2080, arguments, say) } else { offsets(question, arguments, say) }
        }
        let at = |year, month, date, seconds| (day(year, month, date) + seconds) as f64;
        let before = at(2022, 3, 26, 5_400);
        let early = at(2022, 3, 27, 2_700);
        assert_eq!(system(&host).since(early, before).unwrap(), None);
        for (date, reference, expected) in [
            (at(2021, 6, 1, 0), at(2021, 6, 1, 0), (6, 0)),
            (at(2021, 6, 1, 59), at(2021, 6, 1, 0), (6, 59)),
            (at(2021, 6, 1, 0), at(2021, 6, 1, 3_599), (5, -59)),
            (at(2021, 6, 1, 86_399), at(2021, 6, 1, 0), (4, 23)),
            (at(2021, 6, 2, 0), at(2021, 6, 1, 0), (3, 1)),
            (at(2021, 6, 1, 1), at(2021, 6, 8, 0), (3, -6)),
            (at(2021, 6, 1, 0), at(2021, 6, 8, 0), (2, -1)),
            (at(2021, 3, 28, 36_000), at(2021, 3, 27, 39_600), (3, 1)),
            (at(2021, 2, 28, 43_200), at(2021, 1, 31, 43_200), (1, 1)),
            (at(2021, 2, 27, 43_200), at(2021, 1, 31, 43_200), (2, 3)),
            (at(2020, 2, 29, 43_200), at(2021, 2, 28, 43_200), (1, -11)),
            (at(2021, 2, 28, 43_200), at(2020, 2, 29, 43_200), (0, 1)),
            (at(2010, 1, 1, 43_200), at(2021, 2, 28, 43_200), (0, -11)),
            (-1.5, -86_400.5, (4, 23)),
        ] {
            assert_eq!(system(&host).since(date, reference).unwrap(), Some(expected), "{date} {reference}");
        }
    }

    fn calendar(question: u8, arguments: &[Input<'_>], is_regular: bool, say: Say<'_>) {
        let shown = |pattern: &str, seconds: f64| {
            let local = seconds.floor() as i64;
            let [year, month, date] = dates::civil(local.div_euclid(DAY));
            let year = if is_regular { year } else { year + 543 };
            let clock = local.rem_euclid(DAY);
            match pattern {
                "s" => (clock % 60).to_string(),
                "MMM" => format!("m{month}"),
                "d MMM ''y, HH:mm" => format!("{date} m{month} '{year}, {:02}:{:02}", clock / 3_600, clock / 60 % 60),
                _ => panic!("{pattern}"),
            }
        };
        match (question, arguments) {
            (17, [Text(pattern), ..]) => say(&[Text(pattern)]),
            (18, [Text(pattern), _, _, seconds @ ..]) => {
                say_all(
                    seconds.iter().map(|at| if let Double(at) = *at { shown(pattern, at) } else { panic!() }).collect(),
                    say,
                );
            }
            (14, [_, _, Int(from), Int(to)]) => {
                let rules = [Int(2), Int(4), Bool(false), Bool(false)];
                if is_regular {
                    return say(&rules);
                }
                let days = (*from..*to).filter(|&day| dates::civil(day)[2] == 1);
                let row = |day| {
                    let [year, month, _] = dates::civil(day);
                    [Int(day), Int(0), Int(year + 543), Int(month), Int(year), Bool(false), Null]
                };
                say(&rules.into_iter().chain(days.flat_map(row)).collect::<Vec<_>>());
            }
            _ => offsets(question, arguments, say),
        }
    }

    #[test]
    fn dates_are_put_together_without_a_question_for_each() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn regular(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            if question == 16 {
                return places(2090, arguments, say);
            }
            ASKED.fetch_add(1, Relaxed);
            calendar(question, arguments, true, say);
        }
        fn other(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            if question == 16 { places(2100, arguments, say) } else { calendar(question, arguments, false, say) }
        }
        let look = Look { pattern: Some("d MMM ''y, HH:mm"), styles: [0, 0], calendar: 0 };
        let text = |host, seconds: i64| system(host).date(seconds as f64, look, Null, Null).unwrap().unwrap();
        assert_eq!(text(&regular, day(2022, 3, 27)), "27 m3 '2022, 01:00");
        let asked = ASKED.load(Relaxed);
        for hour in 0..2_000 {
            text(&regular, day(2022, 1, 1) + hour * 3_600);
        }
        assert_eq!(ASKED.load(Relaxed), asked);
        assert_eq!(text(&regular, day(2022, 3, 27) + 3_600), "27 m3 '2022, 03:00");
        assert_eq!(text(&other, day(2022, 3, 27) + 3_600), "27 m3 '2565, 03:00");
        assert_eq!(text(&other, day(2021, 12, 31) + 82_800), "1 m1 '2565, 00:00");
    }

    #[test]
    fn a_style_keeps_the_numerals_of_its_calendar() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn numerals(at: f64, field: Input<'_>) -> String {
            let (day, clock) = ((at as i64).div_euclid(DAY), (at as i64).rem_euclid(DAY));
            let [year, month, date] = dates::civil(day);
            match field {
                Text("d") => format!("<{date}>"),
                Text("y") => format!("<{}>", year + 543),
                _ => format!("<{date}> m{month} '<{}>, {:02}:{:02}", year + 543, clock / 3_600, clock / 60 % 60),
            }
        }
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            ASKED.fetch_add(1, Relaxed);
            match (question, arguments) {
                (16, _) => places(2140, arguments, say),
                (17, _) => say(&[Text("d MMM ''y, HH:mm")]),
                (1, [Double(at), field, Int(2), ..]) => say(&[Text(&numerals(*at, *field))]),
                _ => calendar(question, arguments, false, say),
            }
        }
        let look = Look { pattern: None, styles: [2, 1], calendar: 0 };
        let system = system(&host);
        let text = |at: i64| system.date(at as f64, look, Null, Text("UTC")).unwrap().unwrap();
        assert_eq!(text(day(2022, 3, 27)), "<27> m3 '<2565>, 00:00");
        let asked = ASKED.load(Relaxed);
        for hour in 0..9_000 {
            let at = day(2021, 12, 25) + hour * 3_600;
            assert_eq!(text(at), numerals(at as f64, Null));
        }
        assert_eq!(ASKED.load(Relaxed), asked);
    }

    #[test]
    fn a_named_pattern_keeps_the_digits_of_the_language() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2170, arguments, say),
                (17, _) => say(&[Text("d MMM ''y, HH:mm")]),
                (1, [Double(at), Text(_), Int(2), ..]) => say(&[Text(&format!("<{at}>"))]),
                _ => calendar(question, arguments, false, say),
            }
        }
        let look = Look { pattern: Some("d MMM ''y, HH:mm"), styles: [2, 0], calendar: 0 };
        let text = system(&host).date(day(2022, 3, 27) as f64, look, Null, Text("UTC")).unwrap().unwrap();
        assert_eq!(text, "27 m3 '2565, 00:00");
    }

    #[test]
    fn a_style_that_the_page_cannot_write_is_asked_for_each_date() {
        fn host<const ORDINARY: bool>(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2160 + i64::from(ORDINARY), arguments, say),
                (17, _) => say(&[Text("d MMM ''y, HH:mm")]),
                (1, [Double(at), _, Int(2), ..]) => say(&[Text(&format!("<{at}>"))]),
                _ => calendar(question, arguments, ORDINARY, say),
            }
        }
        let look = Look { pattern: None, styles: [2, 1], calendar: 0 };
        for at in [day(2022, 3, 27), day(2022, 3, 28)] {
            for system in [system(&host::<false>), system(&host::<true>)] {
                assert_eq!(system.date(at as f64, look, Null, Text("UTC")).unwrap().unwrap(), format!("<{at}>"));
            }
        }
    }

    #[test]
    fn the_first_year_of_an_era_is_written_by_the_system() {
        fn imperial(day: i64) -> [i64; 2] {
            let date = dates::civil(day);
            match date[0] {
                year @ ..1989 => [0, year - 1925],
                year if date < [2019, 5, 1] => [1, year - 1988],
                year => [2, year - 2018],
            }
        }
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            let shown = |at: f64| {
                let day = (at as i64).div_euclid(DAY);
                let year = imperial(day)[1];
                let year = if year == 1 { "元".to_owned() } else { year.to_string() };
                format!("{year}年{}月{}日", dates::civil(day)[1], dates::civil(day)[2])
            };
            match (question, arguments) {
                (16, _) => places(2150, arguments, say),
                (1, [Double(at), ..]) => say(&[Text(&shown(*at))]),
                (18, [Text("y年M月d日"), _, _, seconds @ ..]) => {
                    let text = |at: &Input<'_>| if let Double(at) = *at { shown(at) } else { panic!() };
                    say_all(seconds.iter().map(text).collect(), say);
                }
                (18, [Text("M"), _, _, seconds @ ..]) => {
                    let month = |at: &Input<'_>| if let Double(at) = *at { dates::civil(at as i64 / DAY)[1] } else { 0 };
                    say_all(seconds.iter().map(|at| month(at).to_string()).collect(), say);
                }
                (14, [_, _, Int(from), Int(to)]) => {
                    let row = |day| {
                        let [era, year] = imperial(day);
                        let [civil, month, _] = dates::civil(day);
                        [Int(day), Int(era), Int(year), Int(month), Int(civil), Bool(false), Null]
                    };
                    let days = (*from..*to).filter(|&day| dates::civil(day)[2] == 1);
                    let rules = [Int(1), Int(1), Bool(false), Bool(false)];
                    say(&rules.into_iter().chain(days.flat_map(row)).collect::<Vec<_>>());
                }
                _ => calendar(question, arguments, false, say),
            }
        }
        let look = Look { pattern: Some("y年M月d日"), styles: [0, 0], calendar: 0 };
        let text = |at: i64| system(&host).date(at as f64, look, Null, Text("UTC")).unwrap().unwrap();
        assert_eq!(text(day(2019, 4, 30)), "31年4月30日");
        assert_eq!(text(day(2019, 5, 1)), "元年5月1日");
        assert_eq!(text(day(2019, 12, 31)), "元年12月31日");
        assert_eq!(text(day(2020, 1, 1)), "2年1月1日");
    }

    #[test]
    fn a_page_asks_for_its_facts_once_until_its_environment_changes() {
        struct Page(SystemFacts, AtomicUsize);
        impl SystemHost for Page {
            fn ask(&self, question: u8, arguments: &[Input<'_>], read: Say<'_>) -> Result<()> {
                assert_eq!(question, 16);
                self.1.fetch_add(1, Relaxed);
                places(2110, arguments, read);
                Ok(())
            }

            fn facts(&self) -> Option<&SystemFacts> {
                Some(&self.0)
            }
        }
        let page = Page(SystemFacts::default(), AtomicUsize::new(0));
        assert_eq!(system(&page).facts[0], 2110);
        assert_eq!(system(&page).facts[5], 2115);
        assert_eq!(page.1.load(Relaxed), 1);
        page.0.forget();
        assert_eq!(system(&page).facts[0], 2110);
        assert_eq!(page.1.load(Relaxed), 2);
    }

    #[test]
    fn a_page_reads_only_the_tables_that_its_functions_need() {
        static ASKED: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            assert!(arguments.len() < 256, "{question}");
            if question == 16 {
                return places(2130, arguments, say);
            }
            ASKED.lock().unwrap().push(question);
            match (question, arguments) {
                (4, [_, _, _, _, samples @ ..]) => {
                    let texts = samples.as_chunks::<2>().0.iter().map(|pair| match *pair {
                        [Int(unit), Int(count)] => format!("{count} of {unit}").replacen('-', "before ", 1),
                        _ => panic!(),
                    });
                    say_all(texts.collect(), say);
                }
                _ => offsets(question, arguments, say),
            }
        }
        let asks = |run: &dyn Fn(System<'_>)| {
            run(system(&host));
            std::mem::take(&mut *ASKED.lock().unwrap())
        };
        assert_eq!(asks(&|system| _ = system.number(DECIMAL, Int(5), Null, Null, Null)), [15]);
        assert_eq!(asks(&|system| _ = system.number(DECIMAL, Int(6), Null, Null, Null)), []);
        assert_eq!(asks(&|system| _ = system.day_start(day(2021, 6, 1), Bool(true))), [9]);
        let later = |system: System<'_>| _ = system.relative(1.7e9, 1.6e9);
        assert_eq!(asks(&later), [4, 4, 4, 9]);
        assert_eq!(asks(&later), []);
        let at = (day(2021, 6, 1) + 43_200) as f64;
        let autumn = (day(2022, 10, 30) - 36_000) as f64;
        assert_eq!(system(&host).relative(autumn + 86_400., autumn).unwrap().unwrap(), "24 of 4");
        for (distance, expected) in
            [(45 * DAY, "1 of 1"), (-3 * DAY, "before 3 of 3"), (-7_200, "before 2 of 4"), (9, "9 of 6")]
        {
            assert_eq!(system(&host).relative(at + distance as f64, at).unwrap().unwrap(), expected);
        }
    }

    #[test]
    fn invalid_zone_names_never_reach_the_host() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            assert_eq!(question, 16);
            assert!(arguments.is_empty());
            places(2180, arguments, say);
        }
        let system = system(&host);
        for name in ["America/New York", "GMT+05:30", "A.B", "Å", &"a".repeat(65)] {
            assert_eq!(system.zone(Text(name)).unwrap(), None);
        }
    }

    #[test]
    fn a_zone_the_formatter_does_not_know_is_named_by_the_system() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2120, arguments, say),
                (1, [_, Text(pattern), ..]) => say(&[Text(pattern), Bool(true)]),
                (3, [Text("Hmmz"), Text("en")]) => say(&[Text("HH:mm z")]),
                (13, [Int(1), Text("z"), Text("en"), Text("US/Eastern"), samples @ ..]) => {
                    say(&vec![Text("EST"); samples.len()])
                }
                (9, _) => offsets(question, arguments, say),
                _ => {}
            }
        }
        let shown = |pattern, style| {
            let look = Look { pattern: Some(pattern), styles: [style, 0], calendar: 0 };
            system(&host).asked_date(5., look, Text("en"), Text("US/Eastern")).unwrap().unwrap()
        };
        assert_eq!(shown("HH:mm z", 0), "HH':'mm' EST'");
        assert_eq!(shown("HH:mm", 0), "HH:mm");
        assert_eq!(shown("Hmmz", TEMPLATE), "HH':'mm' EST'");
        assert_eq!(shown("Hmm", TEMPLATE), "Hmm");
    }

    #[test]
    fn out_of_range_timestamps_do_not_overflow_or_fake_a_zone_name() {
        fn host(question: u8, arguments: &[Input<'_>], say: Say<'_>) {
            match (question, arguments) {
                (16, _) => places(2220, arguments, say),
                (1, [_, Text(pattern), ..]) => say(&[Text(pattern), Bool(true)]),
                (13, [Int(1), Text("z"), Text("en"), Text("US/Eastern"), samples @ ..]) => {
                    say(&vec![Text("EST"); samples.len()])
                }
                (9, _) => offsets(question, arguments, say),
                _ => say(&[Null]),
            }
        }
        let look = Look { pattern: Some("HH:mm z"), styles: [0, 0], calendar: 0 };
        let sys = system(&host);
        assert_eq!(sys.date(5., look, Text("en"), Text("US/Eastern")).unwrap().as_deref(), Some("HH':'mm' EST'"));
        for seconds in [f64::NEG_INFINITY, -1e20, -1e15, f64::NAN, 1e15, 1e20, f64::INFINITY] {
            assert_eq!(sys.zone_name("z", seconds, 2220, Text("en"), Text("US/Eastern")).unwrap(), None, "{seconds}");
            assert_eq!(sys.zone_name("z", seconds, 2220, Text("en"), Text("UTC")).unwrap(), None, "{seconds}");
            assert_eq!(
                sys.date(seconds, look, Text("en"), Text("US/Eastern")).unwrap().as_deref(),
                Some("HH':'mm' 'z"),
                "{seconds}"
            );
        }
    }

    #[test]
    fn a_pattern_keeps_its_quoted_text_and_its_other_fields() {
        let named = |field: &str| (field.len() < 5 && field.starts_with('z')).then(|| format!("<{field}>"));
        for (pattern, expected) in [
            ("HH:mm z", "HH':'mm' <z>'"),
            ("z", "'<z>'"),
            ("'z' z", "'z <z>'"),
            ("'at'z'o'", "'at<z>o'"),
            ("z''z", "'<z>''<z>'"),
            ("'o''clock' zzzz", "'o''clock <zzzz>'"),
            ("vv O", "vv' 'O"),
            ("d MMM", "d' 'MMM"),
            ("z 'open", "'<z> open'"),
            ("''yy z", "''yy' <z>'"),
            ("HH''mm", "HH''mm"),
            ("HH''''", "HH''''"),
            ("z\u{301}h", "'<z>\u{301}'h"),
            ("'\u{301}'h", "'\u{301}'h"),
            ("HH 'z' zzzzz", "HH' z 'zzzzz"),
        ] {
            assert_eq!(replacing(pattern, named), expected, "{pattern}");
        }
        assert_eq!(replacing("h z", |field| (field == "z").then(|| "o'clock".to_owned())), "h' o''clock'");
    }

    #[test]
    fn only_the_fields_that_name_a_zone_are_asked_for() {
        for (field, code) in [
            ("z", Some(1)),
            ("zz", Some(1)),
            ("zzz", Some(1)),
            ("v", Some(2)),
            ("vvvv", Some(3)),
            ("V", Some(4)),
            ("VV", Some(5)),
            ("VVV", Some(6)),
            ("VVVV", Some(7)),
            ("zzzz", Some(8)),
            ("y", None),
            ("Z", None),
            ("vv", None),
        ] {
            assert_eq!(zone_field(field), code, "{field}");
        }
    }

    #[test]
    #[cfg(not(target_vendor = "apple"))]
    fn a_language_of_a_wrong_shape_is_not_given_to_the_system() {
        for name in [
            "en_US",
            "zh-Hans_CN",
            "sr_Latn_RS",
            "es-419",
            "en_US_POSIX",
            "en-US-u-hc-h23",
            "en-US-u-nu-latn",
            "ru_RU.UTF-8",
            "ar@numbers=arab",
            "de_DE@calendar=buddhist",
        ] {
            assert!(is_plain(name), "{name}");
        }
        for name in ["en@numbers=", "en..utf", "abcdefghijkl", "x-abcdefghijklmnop", "=u-a=", "und_u_nu@x=a=b"] {
            assert!(!is_plain(name), "{name}");
        }
        assert!(super::super::locale::locale_name("en_US.UTF-8"));
        assert!(!super::super::locale::locale_name("en US"));
    }
}
