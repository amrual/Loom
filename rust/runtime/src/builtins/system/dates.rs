use super::{Look, Question, System, keep, words::texts};
use crate::session::Input::{self, Bool, Double, Int, Null, Text};
use crate::values::{Error, Result};
use std::sync::Arc;

pub(super) const DAY: i64 = 86_400;
const FIRST: i64 = -12_212_553_600;
const LAST: i64 = 253_402_300_799;
const NEAR: i64 = 946_684_800;
const SPAN: i64 = 50 * 31_556_952;
const MONTHS: [i64; 2] = [-7_305, 36_525];
const REFERENCE: f64 = 978_307_200.0;
const CHECKS: [f64; 5] = [981_173_106.789, 1_733_011_199.0, 1_341_792_000.0, 1_341_793_800.0, -86_399.5];
const UTC: Input<'static> = Text("UTC");

pub(super) type Offsets = Arc<[(i64, i64)]>;
pub(super) type Names = Arc<[String]>;
pub(super) type Months = Arc<[[i64; 4]]>;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Year,
    Month,
    Date,
    Weekday,
    Hour,
    HalfHour,
    ShiftedHour,
    ShiftedHalfHour,
    Minute,
    Second,
    Fraction,
    DayOfYear,
    Quarter,
    Half,
    Period,
    Era,
}

enum Piece {
    Literal(String),
    Number(Part, usize),
    Name(Part, Names),
    Zone(String),
}

pub(super) struct Pattern {
    pieces: Vec<Piece>,
    digits: Names,
    months: Option<Months>,
    clock: [bool; 2],
}

pub(super) fn civil(day: i64) -> [i64; 3] {
    let shifted = day + 719_468;
    let era = shifted.div_euclid(146_097);
    let rest = shifted.rem_euclid(146_097);
    let year = (rest - rest / 1_460 + rest / 36_524 - rest / 146_096) / 365;
    let ordinal = rest - (365 * year + year / 4 - year / 100);
    let month = (5 * ordinal + 2) / 153;
    let date = ordinal - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    [year + era * 400 + i64::from(month <= 2), month, date]
}

pub(super) fn day_of([year, month, date]: [i64; 3]) -> i64 {
    let year = year - i64::from(month <= 2);
    let ordinal = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + date - 1;
    let rest = year.rem_euclid(400);
    year.div_euclid(400) * 146_097 + rest * 365 + rest / 4 - rest / 100 + ordinal - 719_468
}

fn month_length(year: i64, month: i64) -> i64 {
    let next = if month == 12 { [year + 1, 1, 1] } else { [year, month + 1, 1] };
    day_of(next) - day_of([year, month, 1])
}

fn fields(source: &str) -> Vec<(bool, String)> {
    let mut found: Vec<(bool, String)> = Vec::new();
    let mut quoted = false;
    let mut chars = source.chars().peekable();
    let literal = |found: &mut Vec<(bool, String)>, c| match found.last_mut() {
        Some((false, text)) => text.push(c),
        _ => found.push((false, String::from(c))),
    };
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.next_if_eq(&'\'').is_some() {
                literal(&mut found, '\'');
            } else {
                quoted = !quoted;
            }
        } else if quoted || !c.is_ascii_alphabetic() {
            literal(&mut found, c);
        } else {
            let mut field = String::from(c);
            while chars.next_if_eq(&c).is_some() {
                field.push(c);
            }
            found.push((true, field));
        }
    }
    found
}

fn part(field: &str, regular: bool) -> Option<(Part, bool)> {
    let width = field.len();
    Some(match field.as_bytes()[0] {
        b'y' => (Part::Year, false),
        b'u' if regular => (Part::Year, false),
        b'M' | b'L' => (Part::Month, width > 2),
        b'd' => (Part::Date, false),
        b'E' => (Part::Weekday, true),
        b'c' | b'e' if width > 2 => (Part::Weekday, true),
        b'H' => (Part::Hour, false),
        b'h' => (Part::HalfHour, false),
        b'k' => (Part::ShiftedHour, false),
        b'K' => (Part::ShiftedHalfHour, false),
        b'm' => (Part::Minute, false),
        b's' => (Part::Second, false),
        b'S' => (Part::Fraction, false),
        b'D' if regular => (Part::DayOfYear, false),
        b'Q' | b'q' if regular => (Part::Quarter, width > 2),
        b'a' => (Part::Half, true),
        b'b' | b'B' => (Part::Period, true),
        b'G' => (Part::Era, true),
        _ => return None,
    })
}

fn is_zone(field: &str) -> bool {
    matches!(field.as_bytes()[0], b'z' | b'Z' | b'v' | b'V' | b'O' | b'X' | b'x')
}

impl System<'_> {
    pub(super) fn zone(self, zone: Input<'_>) -> Result<Option<i64>> {
        match zone {
            Null => Ok(Some(self.facts[4])),
            Text(name) => keep(|kept| &mut kept.zones, name, || {
                self.ask(Question::Place, &[Bool(false), zone], |reply| match *reply {
                    [Int(zone)] => Some(Some(zone)),
                    [Null] => Some(None),
                    _ => None,
                })
            }),
            _ => Ok(Some(self.facts[5])),
        }
    }

    fn offsets(self, id: i64, zone: Input<'_>, at: i64) -> Result<Offsets> {
        let span = (at - NEAR).div_euclid(SPAN);
        let from = NEAR + span * SPAN;
        keep(|kept| &mut kept.offsets, &(id, span), || {
            self.ask(Question::Offsets, &[zone, Int(from), Int(from + SPAN)], |reply| {
                let (pairs, []) = reply.as_chunks::<2>() else { return None };
                let pairs = pairs.iter().map(|pair| if let [Int(at), Int(offset)] = *pair { Some((at, offset)) } else { None });
                pairs.collect::<Option<Offsets>>().filter(|pairs| pairs.first().is_some_and(|first| first.0 == from))
            })
        })
    }

    fn segment(self, seconds: f64, zone: Input<'_>) -> Result<Option<(i64, i64)>> {
        if matches!(zone, Text("UTC")) {
            return Ok((seconds.abs() < 1e15).then_some((i64::MIN, 0)));
        }
        let Some(id) = self.zone(zone)?.filter(|_| seconds.abs() < 1e15) else { return Ok(None) };
        let at = seconds.floor() as i64;
        let table = self.offsets(id, zone, at)?;
        Ok(table.partition_point(|entry| entry.0 <= at).checked_sub(1).map(|index| table[index]))
    }

    pub(super) fn offset(self, seconds: f64, zone: Input<'_>) -> Result<Option<i64>> {
        Ok(self.segment(seconds, zone)?.map(|segment| segment.1))
    }

    pub(super) fn day_start(self, midnight: i64, zone: Input<'_>) -> Result<Option<i64>> {
        if !(FIRST + DAY..LAST).contains(&midnight) {
            return Ok(None);
        }
        let mut offsets = [0; 2];
        for (offset, at) in offsets.iter_mut().zip([midnight - DAY, midnight + DAY]) {
            let Some((_, found)) = self.segment(at as f64, zone)? else { return Ok(None) };
            *offset = found;
        }
        if offsets[0] == offsets[1] {
            return Ok(Some(midnight - offsets[0]));
        }
        let mut first = None;
        for offset in offsets {
            let start = midnight - offset;
            if self.offset(start as f64, zone)? == Some(offset) {
                first = Some(first.map_or(start, |first: i64| first.min(start)));
            }
        }
        if first.is_some() {
            return Ok(first);
        }
        let Some((change, offset)) = self.segment((midnight + DAY) as f64, zone)? else { return Ok(None) };
        let is_same_day = change > midnight - DAY && (change + offset).div_euclid(DAY) * DAY == midnight;
        Ok(is_same_day.then_some(change))
    }

    pub(super) fn day(self, seconds: f64, zone: Input<'_>) -> Result<Option<[f64; 2]>> {
        let Some((_, offset)) = self.segment(seconds, zone)? else { return Ok(None) };
        let midnight = (seconds.floor() as i64 + offset).div_euclid(DAY) * DAY;
        let ends = [self.day_start(midnight, zone)?, self.day_start(midnight + DAY, zone)?];
        Ok(if let [Some(start), Some(end)] = ends { Some([start as f64, end as f64]) } else { None })
    }

    pub(super) fn iso(self, seconds: f64, zone: Input<'_>) -> Result<Option<String>> {
        let Some((_, offset)) = self.segment(seconds, zone)? else { return Ok(None) };
        let seconds = seconds - REFERENCE + REFERENCE;
        let local = seconds.floor() as i64 + offset;
        if offset % 60 != 0 || !(FIRST..=LAST).contains(&local) {
            return Ok(None);
        }
        let ([year, month, date], second) = (civil(local.div_euclid(DAY)), local.rem_euclid(DAY));
        let clock = [second / 3_600, second / 60 % 60, second % 60].map(|part| format!("{part:02}")).join(":");
        let fraction = if seconds.fract() == 0. {
            String::new()
        } else {
            format!(".{:03}", ((seconds * 1e3).floor() as i64).rem_euclid(1_000))
        };
        let away = offset.abs();
        let place = match offset {
            0 => "Z".to_owned(),
            _ => format!("{}{:02}:{:02}", if offset < 0 { '-' } else { '+' }, away / 3_600, away / 60 % 60),
        };
        Ok(Some(format!("{year:04}-{month:02}-{date:02}T{clock}{fraction}{place}")))
    }

    pub(super) fn since(self, date: f64, reference: f64) -> Result<Option<(usize, i64)>> {
        let (Some((_, first)), Some((_, last))) = (self.segment(reference, Null)?, self.segment(date, Null)?)
        else {
            return Ok(None);
        };
        let [from, to] = [(reference, first), (date, last)].map(|(at, offset)| at.floor() as i64 + offset);
        if from.min(to) < FIRST || from.max(to) > LAST {
            return Ok(None);
        }
        let elapsed = date - reference;
        let ([year, month, day], clock) = (civil(from.div_euclid(DAY)), from.rem_euclid(DAY) as f64 + reference - reference.floor());
        let reaches = |months: i64, days: i64| -> Result<Option<bool>> {
            let total = year * 12 + month - 1 + months;
            let (year, month) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            let local = (day_of([year, month, day.min(month_length(year, month))]) + days) as f64 * DAY as f64 + clock;
            let Some((_, near)) = self.segment(local - first as f64, Null)? else { return Ok(None) };
            let at = local - near as f64;
            Ok(Some(if elapsed < 0. { at >= date } else { at <= date }))
        };
        let goal = civil(to.div_euclid(DAY));
        let settle = |mut count: i64, months: i64| -> Result<Option<i64>> {
            let step = if elapsed < 0. { 1 } else { -1 };
            count -= step;
            while count != 0 && count.signum() == -step {
                let (months, days) = if months > 0 { (count * months, 0) } else { (0, count) };
                match reaches(months, days)? {
                    Some(true) => return Ok(Some(count)),
                    Some(false) => count += step,
                    None => return Ok(None),
                }
            }
            Ok(Some(0))
        };
        let apart = (goal[0] - year) * 12 + goal[1] - month;
        let Some(months) = settle(apart, 1)? else { return Ok(None) };
        let found = if months.abs() >= 12 {
            (0, months / 12)
        } else if months != 0 {
            (1, months)
        } else {
            let Some(days) = settle(to.div_euclid(DAY) - from.div_euclid(DAY), 0)? else { return Ok(None) };
            let seconds = elapsed as i64;
            if days.abs() >= 7 {
                (2, days / 7)
            } else if days != 0 {
                (3, days)
            } else if seconds.abs() >= 3_600 {
                (4, seconds / 3_600)
            } else if seconds.abs() >= 60 {
                (5, seconds / 60)
            } else {
                (6, seconds)
            }
        };
        Ok(Some(found))
    }

    fn names(self, place: i64, calendar: i64, field: &str, locale: Input<'_>, at: &[f64]) -> Result<Option<Names>> {
        keep(|kept| &mut kept.names, &format!("{place}|{calendar}|{field}"), || {
            let arguments: Vec<_> =
                [Text(field), locale, Int(calendar)].into_iter().chain(at.iter().copied().map(Double)).collect();
            self.ask(Question::Fields, &arguments, |reply| match *reply {
                [Null] => Some(None),
                _ => Some(Some(texts(reply)?.into_iter().map(str::to_owned).collect::<Names>())),
            })
        })
        .map(|names| names.filter(|names| names.len() == at.len()))
    }

    fn months(self, place: i64, calendar: i64, locale: Input<'_>) -> Result<Option<Months>> {
        keep(|kept| &mut kept.months, &(place, calendar), || {
            self.ask(Question::Months, &[Int(calendar), locale, Int(MONTHS[0]), Int(MONTHS[1])], |reply| {
                let (rows, []) = reply.as_chunks::<4>() else { return Some(None) };
                let rows = rows.iter().map(|row| match *row {
                    [Int(day), Int(era), Int(year), Int(month)] => Some([day, era, year, month]),
                    _ => None,
                });
                Some(rows.collect::<Option<Months>>().filter(|rows| rows.len() > 1))
            })
        })
    }

    fn compile(self, look: &Look<'_>, place: i64, locale: Input<'_>) -> Result<Option<Pattern>> {
        let [date, time] = look.styles;
        let arguments = [look.pattern.map_or(Null, Text), Int(date), Int(time), Int(look.calendar), locale];
        let read = |reply: &[Input<'_>]| match *reply {
            [Text(source), Bool(regular)] => Some(Some((source.to_owned(), regular))),
            _ => Some(None),
        };
        let Some((source, regular)) = self.ask(Question::Pattern, &arguments, read)? else { return Ok(None) };
        let calendar = look.calendar;
        let months = if regular { None } else { self.months(place, calendar, locale)? };
        if !regular && months.is_none() {
            return Ok(None);
        }
        let seconds: Vec<_> = (0..10).map(f64::from).collect();
        let Some(digits) = self.names(place, calendar, "s", locale, &seconds)? else { return Ok(None) };
        let fields = fields(&source);
        let clock = ['m', 's'].map(|unit| fields.iter().any(|(is_field, text)| *is_field && text.starts_with(unit)));
        let mut pieces = Vec::with_capacity(fields.len());
        for (is_field, text) in fields {
            if !is_field {
                pieces.push(Piece::Literal(text));
                continue;
            }
            if is_zone(&text) {
                pieces.push(Piece::Zone(text));
                continue;
            }
            let Some((part, is_named)) = part(&text, regular) else { return Ok(None) };
            if !is_named {
                pieces.push(Piece::Number(part, text.len()));
                continue;
            }
            let noon = |day: i64| (day * DAY + DAY / 2) as f64;
            let at: Vec<f64> = match (part, &months) {
                (Part::Month, None) => (1..=12).map(|month| noon(day_of([2001, month, 15]))).collect(),
                (Part::Month, Some(table)) => {
                    let first = |month| table.iter().find(|row| row[3] == month).map(|row| noon(row[0] + 14));
                    (1..=13).map_while(first).collect()
                }
                (Part::Weekday, _) => (0..7).map(|day| noon(11_329 + day)).collect(),
                (Part::Quarter, _) => (0..4).map(|quarter| noon(day_of([2001, quarter * 3 + 1, 15]))).collect(),
                (Part::Half, _) => vec![3_600., 46_800.],
                (Part::Period, _) => {
                    (0..24).map(|hour| f64::from(hour) * 3_600. + 1_800.).chain([0., 43_200.]).collect()
                }
                (_, None) => vec![noon(0)],
                (_, Some(table)) => {
                    let mut eras: Vec<[i64; 2]> = Vec::new();
                    for row in table.iter() {
                        if eras.iter().all(|era| era[0] != row[1]) {
                            eras.push([row[1], row[0]]);
                        }
                    }
                    if eras.iter().enumerate().any(|(i, era)| era[0] != eras[0][0] + i as i64) {
                        return Ok(None);
                    }
                    eras.iter().map(|era| noon(era[1] + 14)).collect()
                }
            };
            let field = if part == Part::Period { format!("mm'|'{text}") } else { text };
            let Some(mut names) = self.names(place, calendar, &field, locale, &at)? else { return Ok(None) };
            if part == Part::Period {
                names = names.iter().map(|name| name.split_once('|').map_or("", |name| name.1).to_owned()).collect();
            }
            pieces.push(Piece::Name(part, names));
        }
        let pattern = Pattern { pieces, digits, months, clock };
        let arguments: Vec<_> =
            [Text(&source), locale, Int(calendar)].into_iter().chain(CHECKS.map(Double)).collect();
        let mut own = Vec::new();
        for seconds in CHECKS {
            own.push(self.compose(&pattern, seconds, place, locale, UTC)?);
        }
        let same = self.ask(Question::Fields, &arguments, |reply| {
            Some(reply.len() == own.len() && reply.iter().zip(&own).all(|(text, own)| {
                matches!((text, own), (Text(text), Some(own)) if text == own)
            }))
        })?;
        Ok(same.then_some(pattern))
    }

    fn compose(
        self,
        pattern: &Pattern,
        seconds: f64,
        place: i64,
        locale: Input<'_>,
        zone: Input<'_>,
    ) -> Result<Option<String>> {
        let Some((segment, offset)) = self.segment(seconds, zone)? else { return Ok(None) };
        let exact = seconds - REFERENCE + REFERENCE;
        let local = exact.floor() as i64 + offset;
        if !(FIRST..=LAST).contains(&local) {
            return Ok(None);
        }
        let (day, second) = (local.div_euclid(DAY), local.rem_euclid(DAY));
        let ([year, month, date], era) = match &pattern.months {
            None => (civil(day), 0),
            Some(table) => {
                let at = table.partition_point(|row| row[0] <= day);
                if at == 0 || at == table.len() {
                    return Ok(None);
                }
                let [start, era, year, month] = table[at - 1];
                ([year, month, day - start + 1], era - table[0][1])
            }
        };
        let hour = second / 3_600;
        let number = |part| match part {
            Part::Year => year,
            Part::Month => month,
            Part::Date => date,
            Part::Weekday => (day + 4).rem_euclid(7) + 1,
            Part::Hour => hour,
            Part::HalfHour => (hour + 11) % 12 + 1,
            Part::ShiftedHour => if hour == 0 { 24 } else { hour },
            Part::ShiftedHalfHour => hour % 12,
            Part::Minute => second / 60 % 60,
            Part::Second => second % 60,
            Part::Fraction => ((exact * 1e3).floor() as i64).rem_euclid(1_000),
            Part::DayOfYear => day - day_of([year, 1, 1]) + 1,
            Part::Quarter => (month - 1) / 3 + 1,
            Part::Half => hour / 12 + 1,
            Part::Era => era + 1,
            Part::Period => {
                let whole = (!pattern.clock[0] || second / 60 % 60 == 0) && (!pattern.clock[1] || second % 60 == 0);
                1 + if whole && hour % 12 == 0 { 24 + hour / 12 } else { hour }
            }
        };
        let mut out = String::with_capacity(32);
        for piece in &pattern.pieces {
            match piece {
                Piece::Literal(text) => out.push_str(text),
                Piece::Name(part, names) => {
                    let Some(name) = names.get(number(*part) as usize - 1) else { return Ok(None) };
                    out.push_str(name);
                }
                &Piece::Number(part, width) => {
                    let value = number(part);
                    let text = match part {
                        Part::Year if width == 2 => format!("{:02}", value % 100),
                        Part::Fraction => format!("{value:03}{:0<1$}", "", width.saturating_sub(3))[..width].to_owned(),
                        _ => format!("{value:0width$}"),
                    };
                    for digit in text.bytes() {
                        let Some(digit) = digit.checked_sub(b'0').and_then(|digit| pattern.digits.get(usize::from(digit)))
                        else {
                            return Ok(None);
                        };
                        out.push_str(digit);
                    }
                }
                Piece::Zone(field) => {
                    let key = format!("{field}|{place}|{:?}|{segment}|{}", self.zone(zone)?, civil(day)[0]);
                    let name = keep(|kept| &mut kept.texts, &key, || {
                        let look = Look { pattern: Some(field), styles: [0, 0], calendar: 0 };
                        self.asked_date(seconds, look, locale, zone)
                    })?;
                    let Some(name) = name else { return Ok(None) };
                    out.push_str(&name);
                }
            }
        }
        Ok(Some(out))
    }

    pub(super) fn date(self, seconds: f64, look: Look<'_>, locale: Input<'_>, zone: Input<'_>) -> Result<Option<String>> {
        let Some(place) = self.place(locale)? else { return Ok(None) };
        let [date, time] = look.styles;
        let key = format!("{place}|{date}{time}{}|{}", look.calendar, look.pattern.unwrap_or_default());
        let learn = || self.compile(&look, place, locale).map(|pattern| pattern.map(Arc::new));
        if let Some(pattern) = keep(|kept| &mut kept.patterns, &key, learn).unwrap_or(None)
            && let Some(text) = self.compose(&pattern, seconds, place, locale, zone)?
        {
            return Ok(Some(text));
        }
        let key = format!("{key}|{:?}|{:?}", seconds.to_bits(), self.zone(zone)?);
        keep(|kept| &mut kept.texts, &key, || self.asked_date(seconds, look, locale, zone))
    }

    pub(super) fn clock(self, seconds: f64, includes_date: bool) -> Result<Option<String>> {
        const TIME: Look<'static> = Look { pattern: None, styles: [0, 1], calendar: 0 };
        const FULL: Look<'static> = Look { pattern: None, styles: [2, 1], calendar: 0 };
        let (clock, here) = (Int(0), Bool(true));
        if !includes_date {
            return self.date(seconds, TIME, clock, here);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |now| now.as_secs_f64());
        let day = |at: f64| Ok::<_, Error>((at.floor() as i64 + self.offset(at, here)?.unwrap_or(0)).div_euclid(DAY));
        let today = day(now)?;
        let near = keep(|kept| &mut kept.near, &self.facts[3], || {
            let mut noons = Vec::new();
            for distance in [-2, -1, 0, 1, 2, -40, 40] {
                let noon = ((today + distance) * DAY + DAY / 2) as f64;
                noons.push(noon - self.offset(noon, here)?.unwrap_or(0) as f64);
            }
            let mut arguments: Vec<_> = noons.iter().copied().map(Double).collect();
            arguments.insert(1, here);
            let full = self.ask(Question::Clock, &arguments, |reply| {
                Some(texts(reply).map(|texts| texts.into_iter().map(str::to_owned).collect::<Vec<_>>()))
            })?;
            let Some(full) = full.filter(|full| full.len() == noons.len()) else { return Ok(None) };
            let mut near = Vec::new();
            for (i, (text, at)) in full.iter().zip(noons).enumerate() {
                if self.date(at, FULL, clock, here)?.as_deref() == Some(text) {
                    near.push(None);
                    continue;
                }
                let time = self.date(at, TIME, clock, here)?.unwrap_or_default();
                let Some((before, after)) = text.split_once(&time).filter(|_| i < 5 && !time.is_empty()) else {
                    return Ok(None);
                };
                near.push(Some([before.to_owned(), after.to_owned()]));
            }
            Ok(Some(Arc::from(near)))
        })
        .unwrap_or(None);
        let Some(near) = near else {
            let key = format!("clock|{:?}|{today}|{}", self.facts, seconds.to_bits());
            return keep(|kept| &mut kept.texts, &key, || self.text(Question::Clock, &[Double(seconds), here]));
        };
        let distance = usize::try_from(day(seconds)? - today + 2).ok().filter(|&distance| distance < 5);
        match distance.and_then(|distance| near[distance].as_ref()) {
            Some([before, after]) => {
                Ok(self.date(seconds, TIME, clock, here)?.map(|time| [before, &*time, after].concat()))
            }
            None => self.date(seconds, FULL, clock, here),
        }
    }
}
