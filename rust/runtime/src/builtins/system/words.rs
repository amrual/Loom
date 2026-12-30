use super::figures::Figures;
use crate::session::Input::{self, Double, Int, Text};

const IS_APPLE: bool = cfg!(target_vendor = "apple");
const COUNTS: usize = 50;
const SIZE_CHECKS: [f64; 8] = [37., 71., 91., 345.6, 512.25, 999., 45.35, 18.5];
const LENGTHS: [i64; 4] = [86_400, 3_600, 60, 1];
const PAIRS: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
const SHORT_CHECKS: [i64; 15] =
    [45, 3_629, 3_630, 3_661, 3_689, 7_199, 45_296, 86_399, 86_400, 90_061, 129_599, 172_805, 2_700_000, 6_140_000, 100_000_000];
const FULL_CHECKS: [i64; 7] = [3_599, 3_605, 7_322, 86_399, 255_655, 327_600, 4_445_767];
const UNITS: [usize; 7] = [COUNTS, 12, 6, 7, 24, 30, 30];

struct Affix {
    before: String,
    after: String,
    counts: bool,
}

impl Affix {
    fn new(text: &str, number: &str) -> Self {
        text.split_once(number).map_or_else(
            || Self { before: text.to_owned(), after: String::new(), counts: false },
            |(before, after)| Self { before: before.to_owned(), after: after.to_owned(), counts: true },
        )
    }

    fn text(&self, number: &str) -> String {
        if self.counts { [&self.before, number, &self.after].concat() } else { self.before.clone() }
    }
}

fn count(index: usize) -> i64 {
    index as i64 + if index < 30 { 0 } else { 70 }
}

fn index(count: i64) -> usize {
    let (count, tail) = (count as usize, count as usize % 100);
    if count < 30 {
        count
    } else if tail < 20 {
        30 + tail
    } else {
        20 + tail % 10
    }
}

fn affixes(texts: &[impl AsRef<str>], from: usize, figures: &Figures) -> Option<Vec<Affix>> {
    texts.iter().enumerate().map(|(i, text)| Some(Affix::new(text.as_ref(), &figures.text(Int(count(from + i)))?))).collect()
}

fn counted(affixes: &[Affix], from: usize, number: i64, figures: &Figures) -> Option<String> {
    let at = index(number);
    let affix = affixes.get(at.checked_sub(from)?)?;
    (affix.counts || count(at) == number).then(|| Some(affix.text(&figures.text(Int(number))?)))?
}

pub(super) fn texts<'a>(reply: &[Input<'a>]) -> Option<Vec<&'a str>> {
    reply.iter().map(|&text| if let Text(text) = text { Some(text) } else { None }).collect()
}

pub(super) struct Sizes(Vec<Affix>);

impl Sizes {
    fn counts() -> impl Iterator<Item = f64> {
        let tenths = (0..if IS_APPLE { 30 } else { 0 }).filter(|tenth| tenth % 10 > 0);
        (0..COUNTS).map(|i| count(i) as f64).chain(tenths.map(|tenth| f64::from(tenth) / 10.))
    }

    pub(super) fn samples() -> impl Iterator<Item = Input<'static>> {
        Self::counts().chain(SIZE_CHECKS).map(Double)
    }

    pub(super) fn read(reply: &[Input<'_>], figures: &Figures) -> Option<Self> {
        let texts = texts(reply)?;
        let labels = Self::counts()
            .zip(&texts)
            .map(|(count, text)| Some(Affix::new(text, &figures.text(Double(count))?)).filter(|affix| affix.counts || count < 30.));
        let sizes = Self(labels.collect::<Option<_>>()?);
        let checks = texts.get(sizes.0.len()..)?;
        let same = SIZE_CHECKS.iter().zip(checks).all(|(&count, text)| sizes.text(count, figures).as_deref() == Some(text));
        (checks.len() == SIZE_CHECKS.len() && same).then_some(sizes)
    }

    pub(super) fn text(&self, size: f64, figures: &Figures) -> Option<String> {
        if !(0. ..1e9).contains(&size) {
            return None;
        }
        let tenths = (size * 10.).round_ties_even() as i64;
        let at = if IS_APPLE && tenths % 10 > 0 {
            COUNTS + ((tenths / 10).min(2) * 9 + tenths % 10 - 1) as usize
        } else {
            index((size.round() as i64).min(999))
        };
        let affix = self.0.get(at)?;
        (affix.counts || at < 30 && size == at as f64).then(|| Some(affix.text(&figures.text(Double(size))?)))?
    }
}

pub(super) struct Lengths {
    units: [Vec<Affix>; 4],
    joins: Vec<String>,
    between: [String; 2],
    is_full: bool,
}

impl Lengths {
    fn counts(is_full: bool) -> [std::ops::Range<usize>; 4] {
        let hours = if is_full { 1..COUNTS } else { 1..24 };
        [if is_full { 0..0 } else { 1..COUNTS }, hours, 1..30, 0..30]
    }

    fn pairs(is_full: bool) -> &'static [[usize; 2]] {
        &PAIRS[if is_full { 3 } else { 0 }..]
    }

    fn checks(is_full: bool) -> &'static [i64] {
        if is_full { &FULL_CHECKS } else { &SHORT_CHECKS }
    }

    pub(super) fn samples(is_full: bool) -> Vec<Input<'static>> {
        let counts = Self::counts(is_full).into_iter().zip(LENGTHS);
        counts
            .flat_map(|(range, length)| range.map(move |i| count(i) * length))
            .chain(Self::pairs(is_full).iter().map(|&[a, b]| LENGTHS[a] + LENGTHS[b]))
            .chain([3_661])
            .chain(Self::checks(is_full).iter().copied())
            .map(|seconds| Double(seconds as f64))
            .collect()
    }

    pub(super) fn read(is_full: bool, reply: &[Input<'_>], figures: &Figures) -> Option<Self> {
        let texts = texts(reply)?;
        if texts.len() != Self::samples(is_full).len() {
            return None;
        }
        let mut rest = &texts[..];
        let mut units = Vec::new();
        for range in Self::counts(is_full) {
            let own;
            (own, rest) = rest.split_at(range.len());
            units.push(affixes(own, range.start, figures)?);
        }
        let mut lengths =
            Self { units: units.try_into().ok()?, joins: Vec::new(), between: Default::default(), is_full };
        for &[a, b] in Self::pairs(is_full) {
            let (first, last) = (lengths.part(a, 1, figures)?, lengths.part(b, 1, figures)?);
            lengths.joins.push(rest[0].strip_prefix(&*first)?.strip_suffix(&*last)?.to_owned());
            rest = &rest[1..];
        }
        if is_full {
            let part = |unit| lengths.part(unit, 1, figures);
            let inner = rest[0].strip_prefix(&*part(1)?)?.strip_suffix(&*part(3)?)?;
            let (first, last) = inner.split_once(&*part(2)?)?;
            lengths.between = [first.to_owned(), last.to_owned()];
        }
        let checks = Self::checks(is_full).iter().zip(&rest[1..]);
        let mut checks = checks.map(|(&seconds, text)| lengths.text(seconds as f64, figures).as_deref() == Some(text));
        checks.all(|same| same).then_some(lengths)
    }

    fn part(&self, unit: usize, number: i64, figures: &Figures) -> Option<String> {
        counted(&self.units[unit], usize::from(unit < 3), number, figures)
    }

    pub(super) fn text(&self, seconds: f64, figures: &Figures) -> Option<String> {
        if !(0. ..1e14).contains(&seconds) {
            return None;
        }
        let split = |mut rest: i64| {
            let mut parts = Vec::with_capacity(4);
            for (unit, length) in LENGTHS.into_iter().enumerate().skip(usize::from(self.is_full)) {
                if rest >= length {
                    parts.push((unit, rest / length));
                    rest %= length;
                }
            }
            parts
        };
        let total = seconds as i64;
        let mut parts = split(total);
        if !self.is_full {
            let smallest = parts.iter().take(2).last().map_or(1, |part| LENGTHS[part.0]);
            parts = split((total + smallest / 2) / smallest * smallest);
        }
        let part = |(unit, number): (usize, i64)| self.part(unit, number, figures);
        Some(match parts[..] {
            [] => part((3, 0))?,
            [one] => part(one)?,
            [a, b] => {
                let pair = Self::pairs(self.is_full).iter().position(|&pair| pair == [a.0, b.0])?;
                [&*part(a)?, &self.joins[pair], &part(b)?].concat()
            }
            [a, b, c] => [&*part(a)?, &self.between[0], &part(b)?, &self.between[1], &part(c)?].concat(),
            _ => return None,
        })
    }
}

pub(super) struct Spans(Vec<Vec<Affix>>);

impl Spans {
    fn first(unit: usize) -> usize {
        usize::from(unit < 6)
    }

    pub(super) fn samples() -> Vec<Input<'static>> {
        [1, -1]
            .into_iter()
            .flat_map(|sign| {
                UNITS.iter().enumerate().flat_map(move |(unit, &counts)| {
                    (Self::first(unit)..counts).flat_map(move |i| [Int(unit as i64), Int(sign * count(i))])
                })
            })
            .collect()
    }

    pub(super) fn read(texts: &[String], figures: &Figures) -> Option<Self> {
        if texts.len() * 2 != Self::samples().len() {
            return None;
        }
        let mut rest = texts;
        let mut spans = Vec::new();
        for unit in (0..7).chain(0..7) {
            let own;
            (own, rest) = rest.split_at(UNITS[unit] - Self::first(unit));
            spans.push(affixes(own, Self::first(unit), figures)?);
        }
        Some(Self(spans))
    }

    pub(super) fn text(&self, unit: usize, number: i64, figures: &Figures) -> Option<String> {
        let past = usize::from(number < 0) * 7;
        counted(&self.0[unit + past], Self::first(unit), number.abs(), figures)
    }
}
