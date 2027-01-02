use super::super::locale::calendar_date;
use super::{Look, Question, System, keep, words::texts};
use crate::session::Input::{self, Bool, Double, Int, Null, Text};
use crate::values::{Error, Result};
use std::sync::Arc;

pub(super) const DAY: i64 = 86_400;
const FIRST: i64 = -62_135_769_600;
const LAST: i64 = 253_402_300_799;
const NEAR: i64 = 946_684_800;
const SPAN: i64 = 50 * 31_556_952;
const TABLE_DAYS: i64 = 120 * 365 + 30;
const TABLE_START: i64 = -7_305;
const REFERENCE: f64 = 978_307_200.0;
const CHECKS: [f64; 5] = [981_173_106.789, 1_733_011_199.0, 1_341_792_000.0, 1_341_793_800.0, -86_399.5];
const UTC: Input<'static> = Text("UTC");

pub(super) type Offsets = Arc<[(i64, i64)]>;
pub(super) type Names = Arc<[String]>;

struct Month {
    start: i64,
    era: i64,
    era_start: Option<i64>,
    year: i64,
    number: i64,
    month_index: usize,
    year_index: usize,
}

#[derive(Default)]
pub(super) struct Calendar {
    first: i64,
    minimum: i64,
    buddhist: bool,
    cyclic: bool,
    months: Vec<Month>,
    month_samples: Vec<i64>,
    years: Vec<(i64, i64)>,
}

impl Calendar {
    fn read(reply: &[Input<'_>]) -> Option<Self> {
        let [Int(first @ 1..=7), Int(minimum @ 1..=7), Bool(buddhist), Bool(cyclic), rest @ ..] = reply else {
            return None;
        };
        let mut table =
            Self { first: *first, minimum: *minimum, buddhist: *buddhist, cyclic: *cyclic, ..Self::default() };
        let mut slots = std::collections::HashMap::new();
        let mut ordinal = 0;
        let (rows, []) = rest.as_chunks::<7>() else { return None };
        for row in rows {
            let [Int(start), Int(era), Int(year), Int(number), Int(week_year), Bool(leap), change] = *row else {
                return None;
            };
            if table.years.last().is_none_or(|&(_, y)| y != week_year) {
                table.years.push((start, week_year));
                ordinal = 0;
            }
            ordinal += 1;
            let month_index = *slots.entry((number, leap, ordinal)).or_insert_with(|| {
                table.month_samples.push(start);
                table.month_samples.len() - 1
            });
            let era_start = match change {
                Int(day) => Some(day),
                Null => None,
                _ => return None,
            };
            table.months.push(Month {
                start,
                era,
                era_start,
                year,
                number,
                month_index,
                year_index: table.years.len() - 1,
            });
        }
        Some(table)
    }

    fn longest_month(&self) -> Option<std::ops::Range<i64>> {
        self.months.windows(2)
            .map(|pair| pair[0].start..pair[1].start)
            .filter(|month| matches!(month.end.checked_sub(month.start), Some(1..=32)))
            .max_by_key(|month| month.end - month.start)
    }

    fn weekday(&self, day: i64) -> i64 {
        (day + 5 - self.first).rem_euclid(7) + 1
    }

    fn first_week(&self, start: i64) -> i64 {
        let required = start + self.minimum - 1;
        required + 1 - self.weekday(required)
    }

    fn year_start(&self, day: i64) -> Option<(i64, i64, i64)> {
        if self.months.is_empty() {
            let year = civil(day)[0];
            return Some((year, day_of([year, 1, 1]), day_of([year + 1, 1, 1])));
        }
        let at = self.years.partition_point(|&(start, _)| start <= day);
        let &(start, year) = self.years.get(at.checked_sub(1)?)?;
        Some((year, start, self.years.get(at)?.0))
    }

    fn week(&self, day: i64) -> Option<(i64, i64)> {
        let (year, start, end) = self.year_start(day)?;
        let first = self.first_week(start);
        let (year, first) = if day < first {
            let (previous, start, _) = self.year_start(start - 1)?;
            (previous, self.first_week(start))
        } else if day >= self.first_week(end) {
            (year + 1, self.first_week(end))
        } else {
            (year, first)
        };
        Some((year, 1 + (day - first) / 7))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Year,
    ExtendedYear,
    YearName,
    MonthName,
    WeekYear,
    Week,
    MonthWeek,
    LocalWeekday,
    Occurrence,
    Millis,
    JulianDay,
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
    calendar: Arc<Calendar>,
    clock: [bool; 2],
}

impl Pattern {
    fn names_years(&self) -> bool {
        self.pieces.iter().any(|piece| matches!(piece, Piece::Literal(text) if text.contains('年')))
    }
}

pub(super) fn civil(day: i64) -> [i64; 3] {
    if day < -141_427 {
        return calendar_date(day).0;
    }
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
    if [year, month, date] < [1582, 10, 15] {
        return super::super::locale::julian_day(year, month, date);
    }
    let year = year - i64::from(month <= 2);
    let ordinal = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + date - 1;
    let rest = year.rem_euclid(400);
    year.div_euclid(400) * 146_097 + rest * 365 + rest / 4 - rest / 100 + ordinal - 719_468
}

fn month_length(year: i64, month: i64) -> i64 {
    if year == 1582 && month == 10 {
        return 31;
    }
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

fn part(field: &str, calendar: &Calendar) -> Option<(Part, bool)> {
    let regular = calendar.months.is_empty();
    let width = field.len();
    Some(match field.as_bytes()[0] {
        b'U' if calendar.cyclic => (Part::YearName, true),
        b'M' | b'L' | b'Q' | b'q' if !regular => (Part::MonthName, true),
        b'y' | b'U' => (Part::Year, false),
        b'u' | b'r' if regular => (Part::ExtendedYear, false),
        b'u' | b'r' => (Part::YearName, true),
        b'Y' => (Part::WeekYear, false),
        b'w' => (Part::Week, false),
        b'W' => (Part::MonthWeek, false),
        b'c' | b'e' if width <= 2 => (Part::LocalWeekday, false),
        b'F' => (Part::Occurrence, false),
        b'A' => (Part::Millis, false),
        b'g' => (Part::JulianDay, false),
        b'M' | b'L' => (Part::Month, width > 2),
        b'd' => (Part::Date, calendar.cyclic && width == 3),
        b'E' => (Part::Weekday, true),
        b'c' | b'e' if width > 2 => (Part::Weekday, true),
        b'H' => (Part::Hour, false),
        b'h' => (Part::HalfHour, false),
        b'k' => (Part::ShiftedHour, false),
        b'K' => (Part::ShiftedHalfHour, false),
        b'm' => (Part::Minute, false),
        b's' => (Part::Second, false),
        b'S' => (Part::Fraction, false),
        b'D' => (Part::DayOfYear, false),
        b'Q' | b'q' => (Part::Quarter, width > 2),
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
            Text(name) if name.len() > 64 => Ok(None),
            Text(name) => keep(
                |kept| &mut kept.zones,
                name,
                || {
                    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'/' | b'_')) {
                        return Ok(None);
                    }
                    self.ask(Question::Place, &[Bool(false), zone], |reply| match *reply {
                        [Int(zone)] => Some(Some(zone)),
                        [Null] => Some(None),
                        _ => None,
                    })
                },
            ),
            _ => Ok(Some(self.facts[5])),
        }
    }

    fn offsets(self, id: i64, zone: Input<'_>, at: i64) -> Result<Offsets> {
        let span = (at - NEAR).div_euclid(SPAN);
        let from = NEAR + span * SPAN;
        keep(
            |kept| &mut kept.offsets,
            &(id, span),
            || {
                self.ask(Question::Offsets, &[zone, Int(from), Int(from + SPAN)], |reply| {
                    let (pairs, []) = reply.as_chunks::<2>() else { return None };
                    let pairs = pairs
                        .iter()
                        .map(|pair| if let [Int(at), Int(offset)] = *pair { Some((at, offset)) } else { None });
                    pairs
                        .collect::<Option<Offsets>>()
                        .filter(|pairs| pairs.first().is_some_and(|first| first.0 == from))
                })
            },
        )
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
        let local = (seconds - REFERENCE).floor() as i64 + REFERENCE as i64 + offset;
        let midnight = local.div_euclid(DAY) * DAY;
        let Some(start) = self.day_start(midnight, zone)? else { return Ok(None) };
        let end = match self.day_start(midnight + DAY, zone)? {
            Some(end) => Some(end),
            None => self.day_start(midnight + 2 * DAY, zone)?,
        };
        Ok(end.map(|end| [start as f64, end as f64]))
    }

    pub(super) fn iso(self, seconds: f64, zone: Input<'_>) -> Result<Option<String>> {
        let Some((_, offset)) = self.segment(seconds, zone)? else { return Ok(None) };
        let seconds = seconds - REFERENCE + REFERENCE;
        let local = seconds.floor() as i64 + offset;
        let ([year, month, date], _) = calendar_date(local.div_euclid(DAY));
        let second = local.rem_euclid(DAY);
        let clock = [second / 3_600, second / 60 % 60, second % 60].map(|part| format!("{part:02}")).join(":");
        let fraction = if seconds.fract() == 0. {
            String::new()
        } else {
            format!(".{:03}", ((seconds * 1e3).floor() as i64).rem_euclid(1_000))
        };
        let away = offset.abs();
        let mut place = match offset {
            0 => "Z".to_owned(),
            _ => format!("{}{:02}:{:02}", if offset < 0 { '-' } else { '+' }, away / 3_600, away / 60 % 60),
        };
        if away % 60 != 0 {
            place.push_str(&format!(":{:02}", away % 60));
        }
        Ok(Some(format!("{year:04}-{month:02}-{date:02}T{clock}{fraction}{place}")))
    }

    pub(super) fn since(self, date: f64, reference: f64) -> Result<Option<(usize, i64)>> {
        let (Some((_, first)), Some((_, last))) = (self.segment(reference, Null)?, self.segment(date, Null)?) else {
            return Ok(None);
        };
        let [from, to] = [(reference, first), (date, last)].map(|(at, offset)| at.floor() as i64 + offset);
        if from.min(to) < FIRST || from.max(to) > LAST {
            return Ok(None);
        }
        let elapsed = date - reference;
        let ([year, month, day], clock) =
            (civil(from.div_euclid(DAY)), from.rem_euclid(DAY) as f64 + reference - reference.floor());
        let reaches = |months: i64, days: i64| -> Result<Option<bool>> {
            let total = year * 12 + month - 1 + months;
            let (year, month) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            let local = (day_of([year, month, day.min(month_length(year, month))]) + days) as f64 * DAY as f64 + clock;
            let Some((_, near)) = self.segment(local - first as f64, Null)? else { return Ok(None) };
            let at = local - near as f64;
            if near != first && self.offset(at, Null)? != Some(near) {
                return Ok(None);
            }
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
        keep(
            |kept| &mut kept.names,
            &format!("{place}|{calendar}|{field}|{:?}", at.first()),
            || {
                let arguments: Vec<_> =
                    [Text(field), locale, Int(calendar)].into_iter().chain(at.iter().copied().map(Double)).collect();
                self.ask(Question::Fields, &arguments, |reply| match *reply {
                    [Null] => Some(None),
                    _ => Some(Some(texts(reply)?.into_iter().map(str::to_owned).collect::<Names>())),
                })
            },
        )
        .map(|names| names.filter(|names| names.len() == at.len()))
    }

    pub(super) fn zone_name(
        self,
        field: &str,
        seconds: f64,
        place: i64,
        locale: Input<'_>,
        zone: Input<'_>,
    ) -> Result<Option<String>> {
        if !(seconds.abs() < 1e15) {
            return Ok(None);
        }
        if matches!(zone, Text("UTC")) {
            let samples: &[f64] = if field.starts_with('z') { &[0., -1.] } else { &[0.] };
            let index = usize::from(seconds < 0. && samples.len() == 2);
            return Ok(self.names(place, 0, field, locale, samples)?.and_then(|names| names.get(index).cloned()));
        }
        let Some(id) = self.zone(zone)? else { return Ok(None) };
        let at = seconds.floor() as i64;
        let offsets = self.offsets(id, zone, at)?;
        let start = offsets[0].0;
        let index = offsets.partition_point(|entry| entry.0 <= at) - 1;
        let first = civil(start.div_euclid(DAY))[0];
        let year = civil(at.div_euclid(DAY))[0];
        let year_start = |year| day_of([year, 1, 1]) * DAY;
        let key = format!("zone|{place}|{id}|{start}|{field}");
        let names = keep(
            |kept| &mut kept.names,
            &key,
            || {
                let years = (first + 1..=first + 51).map(year_start).take_while(|&s| s < start + SPAN);
                let samples: Vec<_> =
                    offsets.iter().map(|entry| entry.0).chain(years).map(|s| Double(s as f64)).collect();
                let mut names = Vec::with_capacity(samples.len());
                for chunk in samples.chunks(super::MOST_ASKED) {
                    let arguments =
                        [&[super::zone_field(field).map_or(Null, Int), Text(field), locale, zone], chunk].concat();
                    let valid = self.ask(Question::ZoneName, &arguments, |reply| {
                        let Some(texts) = texts(reply).filter(|texts| texts.len() == chunk.len()) else {
                            return Some(false);
                        };
                        names.extend(texts.into_iter().map(str::to_owned));
                        Some(true)
                    })?;
                    if !valid {
                        return Ok(None);
                    }
                }
                Ok(Some(Arc::from(names)))
            },
        )?;
        let index = if year > first && year_start(year) > offsets[index].0 {
            offsets.len() + (year - first - 1) as usize
        } else {
            index
        };
        Ok(names.and_then(|names| names.get(index).cloned()))
    }

    fn calendar(self, place: i64, calendar: i64, locale: Input<'_>, span: i64) -> Result<Option<Arc<Calendar>>> {
        keep(
            |kept| &mut kept.calendars,
            &(place, calendar, span),
            || {
                let from = TABLE_START + span * TABLE_DAYS;
                self.ask(
                    Question::Months,
                    &[Int(calendar), locale, Int(from - 800), Int(from + TABLE_DAYS + 800)],
                    |reply| Some(Calendar::read(reply).map(Arc::new)),
                )
            },
        )
    }

    fn compile(self, look: &Look<'_>, place: i64, locale: Input<'_>, span: i64) -> Result<Option<Pattern>> {
        let [date, time] = look.styles;
        let arguments = [look.pattern.map_or(Null, Text), Int(date), Int(time), Int(look.calendar), locale];
        let read = |reply: &[Input<'_>]| match *reply {
            [Text(source)] => Some(Some(source.to_owned())),
            _ => Some(None),
        };
        let Some(source) = self.ask(Question::Pattern, &arguments, read)? else { return Ok(None) };
        let calendar = look.calendar;
        let Some(rules) = self.calendar(place, calendar, locale, span)? else { return Ok(None) };
        let months = (!rules.months.is_empty()).then_some(&rules.months);
        let seconds: Vec<_> = (0..10).map(f64::from).collect();
        let Some(digits) = self.names(place, calendar, "s", locale, &seconds)? else { return Ok(None) };
        let fields = fields(&source);
        let clock = ['m', 's'].map(|unit| fields.iter().any(|(is_field, text)| *is_field && text.starts_with(unit)));
        let mut pieces = Vec::with_capacity(fields.len());
        let mut fields = fields.into_iter();
        let noon = |day: i64| (day * DAY + DAY / 2) as f64;
        while let Some((is_field, text)) = fields.next() {
            if !is_field {
                pieces.push(Piece::Literal(text));
                continue;
            }
            if is_zone(&text) {
                pieces.push(Piece::Zone(text));
                continue;
            }
            if text.starts_with('l') {
                continue;
            }
            let Some((part, is_named)) = part(&text, &rules) else {
                if let Some((false, literal)) = fields.next() {
                    pieces.push(Piece::Literal(literal));
                }
                break;
            };
            if !is_named {
                let width = if text == "cc" { 1 } else { text.len() };
                pieces.push(Piece::Number(part, width));
                continue;
            }
            let at: Vec<f64> = match (part, months) {
                (Part::Month, None) => (1..=12).map(|month| noon(day_of([2001, month, 15]))).collect(),
                (Part::MonthName, _) => rules.month_samples.iter().map(|&start| noon(start + 1)).collect(),
                (Part::Date, Some(_)) => {
                    let Some(days) = rules.longest_month() else { return Ok(None) };
                    days.map(noon).collect()
                }
                (Part::YearName, _) => rules.years.iter().map(|&(start, _)| noon(start + 1)).collect(),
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
                        if eras.iter().all(|era| era[0] != row.era) {
                            eras.push([row.era, row.start]);
                        }
                    }
                    if eras.iter().enumerate().any(|(i, era)| era[0] != eras[0][0] + i as i64) {
                        return Ok(None);
                    }
                    eras.iter().map(|era| noon(era[1])).collect()
                }
            };
            let field = if part == Part::Period { format!("mm'|'{text}") } else { text };
            let Some(mut names) = self.names(place, calendar, &field, locale, &at)? else { return Ok(None) };
            if part == Part::Period {
                names = names.iter().map(|name| name.split_once('|').map_or("", |name| name.1).to_owned()).collect();
            }
            pieces.push(Piece::Name(part, names));
        }
        let mut pattern = Pattern { pieces, digits, calendar: rules, clock };
        let checks = CHECKS.map(|at| at + (span * TABLE_DAYS * DAY) as f64);
        let arguments: Vec<_> = [Text(&source), locale, Int(calendar)].into_iter().chain(checks.map(Double)).collect();
        let mut own = Vec::new();
        for seconds in checks {
            own.push(self.compose(&pattern, seconds, place, locale, UTC)?);
        }
        let same = self.ask(Question::Fields, &arguments, |reply| {
            Some(
                reply.len() == own.len()
                    && reply
                        .iter()
                        .zip(&own)
                        .all(|(text, own)| matches!((text, own), (Text(text), Some(own)) if text == own)),
            )
        })?;
        if !same || !(1..=4).contains(&date) {
            return Ok(same.then_some(pattern));
        }
        let shown = self.asked_date(checks[0], *look, locale, UTC)?;
        if own[0] == shown {
            return Ok(Some(pattern));
        }
        let table = &pattern.calendar;
        if table.months.iter().any(|month| month.era_start.is_some()) {
            return Ok(None);
        }
        let Some(longest) = table.longest_month() else { return Ok(None) };
        for piece in &mut pattern.pieces {
            let (field, part, days): (_, _, Vec<_>) = match *piece {
                Piece::Number(Part::Date, width) => ("d".repeat(width), Part::Date, longest.clone().collect()),
                Piece::Number(Part::Year, width) => {
                    ("y".repeat(width), Part::YearName, table.years.iter().map(|year| year.0 + 1).collect())
                }
                _ => continue,
            };
            let numeral = Look { pattern: Some(&field), ..*look };
            let numerals = keep(
                |kept| &mut kept.names,
                &format!("numerals|{place}|{calendar}|{date}|{field}|{}", days[0]),
                || days.iter().map(|&day| self.asked_date(noon(day), numeral, locale, UTC)).collect(),
            )?;
            let Some(numerals) = numerals else { return Ok(None) };
            *piece = Piece::Name(part, numerals);
        }
        Ok((self.compose(&pattern, checks[0], place, locale, UTC)? == shown).then_some(pattern))
    }

    fn compose(
        self,
        pattern: &Pattern,
        seconds: f64,
        place: i64,
        locale: Input<'_>,
        zone: Input<'_>,
    ) -> Result<Option<String>> {
        let Some(offset) = self.offset(seconds, zone)? else { return Ok(None) };
        let exact = seconds - REFERENCE + REFERENCE;
        let local = exact.floor() as i64 + offset;
        if !(FIRST..=LAST).contains(&local) {
            return Ok(None);
        }
        let (day, second) = (local.div_euclid(DAY), local.rem_euclid(DAY));
        let calendar = &pattern.calendar;
        let month_row = match &calendar.months[..] {
            [] => None,
            table => {
                let at = table.partition_point(|row| row.start <= day);
                if at == 0 || at == table.len() {
                    return Ok(None);
                }
                Some(&table[at - 1])
            }
        };
        let ([year, month, date], era) = match month_row {
            Some(row) => {
                let era = row.era - calendar.months[0].era;
                if let Some(start) = row.era_start {
                    let changed = start > row.start && day >= start;
                    let year = if changed { 1 } else { row.year };
                    ([year, row.number, civil(day)[2]], era + i64::from(changed))
                } else {
                    ([row.year, row.number, day - row.start + 1], era)
                }
            }
            None => (civil(day), 0),
        };
        let hour = second / 3_600;
        let millis = ((exact * 1e3).floor() as i64).rem_euclid(1_000);
        let mut week = None;
        let mut number = |part| {
            Some(match part {
                Part::Year if year == 1 && pattern.names_years() => return None,
                Part::Year => year + if calendar.buddhist { 543 } else { 0 },
                Part::ExtendedYear => year,
                Part::YearName => month_row?.year_index as i64 + 1,
                Part::MonthName => month_row?.month_index as i64 + 1,
                Part::WeekYear | Part::Week => {
                    let (year, week) = (*week.get_or_insert_with(|| calendar.week(day)))?;
                    if part == Part::WeekYear { year } else { week }
                }
                Part::MonthWeek => (day - calendar.first_week(day - date + 1)).div_euclid(7) + 1,
                Part::LocalWeekday => calendar.weekday(day),
                Part::Occurrence => (date - 1) / 7 + 1,
                Part::Millis => second * 1_000 + millis,
                Part::JulianDay => day + 2_440_588,
                Part::Month => month,
                Part::Date => date,
                Part::Weekday => (day + 4).rem_euclid(7) + 1,
                Part::Hour => hour,
                Part::HalfHour => (hour + 11) % 12 + 1,
                Part::ShiftedHour => {
                    if hour == 0 {
                        24
                    } else {
                        hour
                    }
                }
                Part::ShiftedHalfHour => hour % 12,
                Part::Minute => second / 60 % 60,
                Part::Second => second % 60,
                Part::Fraction => millis,
                Part::DayOfYear => day - calendar.year_start(day)?.1 + 1,
                Part::Quarter => (month - 1) / 3 + 1,
                Part::Half => hour / 12 + 1,
                Part::Era => era + 1,
                Part::Period => {
                    let whole = (!pattern.clock[0] || second / 60 % 60 == 0) && (!pattern.clock[1] || second % 60 == 0);
                    1 + if whole && hour % 12 == 0 { 24 + hour / 12 } else { hour }
                }
            })
        };
        let mut out = String::with_capacity(32);
        for piece in &pattern.pieces {
            match piece {
                Piece::Literal(text) => out.push_str(text),
                Piece::Name(part, names) => {
                    let Some(name) = number(*part).and_then(|n| names.get(usize::try_from(n - 1).ok()?)) else {
                        return Ok(None);
                    };
                    out.push_str(name);
                }
                &Piece::Number(part, width) => {
                    let Some(value) = number(part) else { return Ok(None) };
                    let text = match part {
                        Part::Year | Part::WeekYear if width == 2 => format!("{:02}", value % 100),
                        Part::Fraction => format!("{value:03}{:0<1$}", "", width.saturating_sub(3))[..width].to_owned(),
                        _ => format!("{value:0width$}"),
                    };
                    for digit in text.bytes() {
                        let Some(digit) =
                            digit.checked_sub(b'0').and_then(|digit| pattern.digits.get(usize::from(digit)))
                        else {
                            return Ok(None);
                        };
                        out.push_str(digit);
                    }
                }
                Piece::Zone(field) => {
                    let Some(name) = self.zone_name(field, seconds, place, locale, zone)? else { return Ok(None) };
                    out.push_str(&name);
                }
            }
        }
        Ok(Some(out))
    }

    pub(super) fn date(
        self,
        seconds: f64,
        look: Look<'_>,
        locale: Input<'_>,
        zone: Input<'_>,
    ) -> Result<Option<String>> {
        let Some(place) = self.place(locale)? else { return Ok(None) };
        if !matches!(zone, Text("UTC")) && self.zone(zone)?.is_none() {
            return Ok(None);
        }
        let look = match look.pattern {
            Some(_) if look.styles[0] != super::TEMPLATE => Look { styles: [0, 0], ..look },
            _ => look,
        };
        let [date, time] = look.styles;
        let key = format!("{place}|{date}{time}{}|{}", look.calendar, look.pattern.unwrap_or_default());
        let pattern = |span| {
            let learn = || self.compile(&look, place, locale, span).map(|pattern| pattern.map(Arc::new));
            keep(|kept| &mut kept.patterns, &format!("{span}|{key}"), learn).unwrap_or(None)
        };
        if let Some(base) = pattern(0) {
            let span = if base.calendar.months.is_empty() {
                0
            } else {
                ((seconds.floor() as i64).div_euclid(DAY) - TABLE_START).div_euclid(TABLE_DAYS)
            };
            let selected = if span == 0 { Some(base) } else { pattern(span) };
            if let Some(pattern) = selected
                && let Some(text) = self.compose(&pattern, seconds, place, locale, zone)?
            {
                return Ok(Some(text));
            }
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
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |now| now.as_secs_f64());
        let day = |at: f64| Ok::<_, Error>((at.floor() as i64 + self.offset(at, here)?.unwrap_or(0)).div_euclid(DAY));
        let today = day(now)?;
        let near = keep(
            |kept| &mut kept.near,
            &self.facts[3],
            || {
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
            },
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_belong_to_the_year_containing_their_required_day() {
        for (first, minimum) in [(1, 1), (2, 4), (7, 1), (6, 7)] {
            let calendar = Calendar { first, minimum, ..Calendar::default() };
            for day in day_of([1999, 12, 20])..day_of([2400, 1, 10]) {
                let weekday = (day + 5 - first).rem_euclid(7);
                let anchor = day - weekday + (7 - minimum);
                let year = civil(anchor)[0];
                let week = (anchor - day_of([year, 1, 1])) / 7 + 1;
                assert_eq!(calendar.week(day), Some((year, week)), "{first} {minimum} {day}");
                assert_eq!(calendar.weekday(day), weekday + 1);
            }
        }
    }
}
