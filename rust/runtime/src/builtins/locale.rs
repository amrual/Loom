use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, Error, Result, Values};
use std::borrow::Cow;

pub(super) fn record(
    constants: &Constants<'_>,
    arena: &mut Arena,
    fields: &[(&str, Value)],
) -> Result<Value> {
    let sorted = fields.windows(2).all(|w| w[0].0 < w[1].0);
    let values: Vec<_> = fields.iter().map(|&(_, value)| value).collect();
    if sorted
        && let Some(shape) =
            arena.shared_shape(constants, fields.iter().map(|&(name, _)| Ok(name)))?
    {
        return arena.shaped(shape, &values);
    }
    let mut keys = Vec::with_capacity(fields.len());
    for &(name, _) in fields {
        let String(id) = arena.push_text(name)? else {
            return Err(Error::InvalidReference);
        };
        keys.push(id);
    }
    if sorted {
        arena.record_ordered(constants, &keys, &values)
    } else {
        arena.record(constants, &keys, &values)
    }
}
pub(super) const EPOCH: f64 = 978_307_200.0;
const FIRST: f64 = -62_135_596_800.0;
const LAST: f64 = 253_402_300_799.999;
const OFFSETS: [i64; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];

fn days(year: i64) -> i64 {
    let y = year - 1;
    (year - 1970) * 365 + y / 4 - y / 100 + y / 400 - 477
}
fn julian_days(year: i64) -> i64 {
    (year - 1) * 365 + (year - 1).div_euclid(4) - 719_164
}
fn julian_shape(year: i64) -> i64 {
    if year % 4 == 0 { 4 } else { 1 }
}
pub(super) fn julian_day(year: i64, month: i64, day: i64) -> i64 {
    julian_days(year) + month_days(julian_shape(year), month as usize) + day - 1
}
fn month_days(year: i64, month: usize) -> i64 {
    OFFSETS[month - 1]
        + i64::from(month > 2 && year % 4 == 0 && (year % 100 != 0 || year % 400 == 0))
}
fn parse(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if !(20..=29).contains(&b.len()) || [b[4], b[7], b[10], b[13], b[16]] != *b"--T::" {
        return None;
    }
    fn digits(b: &[u8]) -> Option<i64> {
        b.iter().try_fold(0i64, |n, &d| {
            d.is_ascii_digit().then(|| n * 10 + i64::from(d - b'0'))
        })
    }
    let (Some(y), Some(m), Some(day), Some(h), Some(min), Some(sec)) = (
        digits(&b[0..4]),
        digits(&b[5..7]),
        digits(&b[8..10]),
        digits(&b[11..13]),
        digits(&b[14..16]),
        digits(&b[17..19]),
    ) else {
        return None;
    };
    if h >= 24 || min >= 60 || sec >= 60 {
        return None;
    }
    let mut zone = &b[19..];
    let mut fraction = 0.0;
    if zone[0] == b'.' {
        let count = zone[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=3).contains(&count) {
            return None;
        }
        fraction =
            digits(&zone[1..=count]).unwrap_or_default() as f64 / [10.0, 100.0, 1000.0][count - 1];
        zone = &zone[count + 1..];
    }
    let offset = if zone == b"Z" {
        0
    } else {
        if zone.len() != 6 || !matches!(zone[0], b'+' | b'-') || zone[3] != b':' {
            return None;
        }
        let (Some(h), Some(m)) = (digits(&zone[1..3]), digits(&zone[4..6])) else {
            return None;
        };
        if h >= 24 || m >= 60 {
            return None;
        }
        (h * 3600 + m * 60) * if zone[0] == b'-' { -1 } else { 1 }
    };
    let seconds = (midnight(y, m, day)? + h * 3600 + min * 60 + sec) as f64;
    let value = ((seconds - EPOCH) + (fraction - offset as f64)) + EPOCH;
    (FIRST..=LAST).contains(&value).then_some(value)
}

pub(super) fn calendar_date(day: i64) -> ([i64; 3], i64) {
    let start = |year: i64| {
        if year > 1582 {
            days(year)
        } else {
            julian_days(year)
        }
    };
    let mut year = 1970 + (day as f64 / 365.2425).floor() as i64;
    if day < start(year) {
        year -= 1;
    } else if day >= start(year + 1) {
        year += 1;
    }
    let ordinal = day - start(year) + 1;
    let (shape, date) = if day < -141_427 {
        (julian_shape(year), ordinal)
    } else {
        (year, day - days(year) + 1)
    };
    let month = (1..=12)
        .rev()
        .find(|&m| month_days(shape, m) < date)
        .unwrap_or(1);
    ([year, month as i64, date - month_days(shape, month)], ordinal)
}

pub(crate) fn date_parts(
    c: &Constants<'_>,
    arena: &mut Arena,
    seconds: f64,
    offset: i32,
    include_ordinal: bool,
) -> Result<Value> {
    let local = (seconds - EPOCH).floor() + EPOCH + f64::from(offset);
    if !(-62_135_769_600.0..=LAST + 86_400.0).contains(&local) {
        return Err(Error::Unsupported("Foundation historical calendar"));
    }
    let day = (local / 86400.0).floor() as i64;
    let second = local as i64 - day * 86400;
    let ([year, month, date], ordinal) = calendar_date(day);
    let fields = [
        ("year", Int(year)),
        ("month", Int(month)),
        ("day", Int(date)),
        ("weekday", Int((day + 4).rem_euclid(7) + 1)),
        ("hour", Int(second / 3600)),
        ("minute", Int(second / 60 % 60)),
        ("second", Int(second % 60)),
        ("tzOffset", Int(i64::from(offset))),
        ("dayOfYear", Int(ordinal)),
    ];
    record(c, arena, &fields[..8 + usize::from(include_ordinal)])
}

pub(super) fn locale_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._@=".contains(&b))
}

fn valid_time(hour: i64, minute: i64) -> bool {
    (0..24).contains(&hour) && (0..60).contains(&minute)
}

fn date_pattern(len: usize) -> bool {
    (1..=64).contains(&len)
}

fn valid_date(n: f64) -> bool {
    n.abs() <= 253_402_300_799.0
}

fn valid_duration(n: f64) -> bool {
    n >= 0.0 && valid_date(n)
}

fn template(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b"GyYuUQqMLwWdDFgEecabBhHKkjJmsSAzZOvVXx ',-./:".contains(&b))
}
fn style(s: &str) -> bool {
    matches!(
        s,
        "short"
            | "medium"
            | "long"
            | "full"
            | "time"
            | "dateTime"
            | "shortDateTime"
            | "longDateTime"
            | "mediumDateTime"
            | "dateTimeSeconds"
    )
}
fn date_option(v: Values<'_>, option: Value) -> Result<bool> {
    Ok(match option {
        Null => true,
        String(id) => {
            let name = v.string(id)?;
            style(name) || template(name)
        }
        Record(id) => {
            let (keys, fields) = v.record(id)?;
            if keys.len() > 3 {
                return Ok(false);
            }
            let mut specified = false;
            for (&key, &field) in keys.iter().zip(fields) {
                match (v.string(key)?, field) {
                    ("pattern" | "style" | "calendar", Null) => (),
                    ("calendar", String(id)) if v.string(id)? == "gregorian" => (),
                    ("pattern", String(id))
                        if !specified && (1..=64).contains(&v.string(id)?.len()) =>
                    {
                        specified = true
                    }
                    ("style", String(id)) if !specified && style(v.string(id)?) => specified = true,
                    _ => return Ok(false),
                }
            }
            true
        }
        _ => false,
    })
}

pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = |i: usize| args.get(i).copied().unwrap_or(Null);
    let num = |i| v.double(a(i));
    let integer = |i| v.integer(a(i));
    let string = |i| -> Result<Option<&str>> {
        Ok(if let String(id) = a(i) {
            Some(v.string(id)?)
        } else {
            None
        })
    };
    let locale = |i| -> Result<bool> {
        if a(i) == Null {
            return Ok(true);
        }
        Ok(string(i)?.is_some_and(locale_name))
    };
    let zone = |i| -> Result<bool> {
        if a(i) == Null {
            return Ok(true);
        }
        Ok(string(i)?.is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-/_".contains(&b))
        }))
    };
    let date = |i| num(i).is_some_and(valid_date);
    let currency = |i, upper| -> Result<bool> {
        Ok(string(i)?.is_some_and(|s| {
            s.len() == 3
                && s.bytes().all(|b| {
                    if upper {
                        b.is_ascii_uppercase()
                    } else {
                        b.is_ascii_alphabetic()
                    }
                })
        }))
    };
    let system = match op {
        55 => num(0).is_some_and(f64::is_finite),
        56 => num(0).is_some_and(f64::is_finite) && currency(1, true)?,
        57 => date(0) && date_option(v, a(1))? && locale(2)? && zone(3)?,
        58 => date(0) && date(1),
        59 => num(0).is_some_and(|n| n.is_finite() && n >= 0.0),
        60 => num(0).is_some_and(valid_duration),
        65 => {
            let Some(source) = string(0)? else {
                return Ok(Null);
            };
            return match parse(source) {
                Some(seconds) => record(constants, arena, &[("seconds", Double(seconds))]),
                None => Ok(Null),
            };
        }
        66 | 67 => {
            let Record(id) = a(0) else { return Ok(Null) };
            let valid = v.record(id)?.0.len() == 1
                && matches!(v.lookup(a(0), "seconds")?, Int(_) | Double(_))
                && v.double(v.lookup(a(0), "seconds")?)
                    .is_some_and(|n| (FIRST..=LAST).contains(&n))
                && zone(1)?;
            let utc =
                a(1) == Null || matches!(string(1)?, Some("UTC" | "GMT" | "Etc/UTC" | "Etc/GMT"));
            if valid && utc && op == 67 {
                let seconds = v.double(v.lookup(a(0), "seconds")?).unwrap();
                let start = (((seconds - EPOCH).floor() + EPOCH) / 86400.0).floor() * 86400.0;
                let end = start + 86400.0;
                if start >= -12_212_553_600.0 {
                    if end > LAST {
                        return Ok(Null);
                    }
                    let lo = record(constants, arena, &[("seconds", Double(start))])?;
                    let hi = record(constants, arena, &[("seconds", Double(end))])?;
                    return arena.list(&[lo, hi]);
                }
            }
            valid
        }
        81 => {
            if date(0) && matches!(string(1)?, Some("UTC" | "GMT" | "Etc/UTC" | "Etc/GMT")) {
                return date_parts(constants, arena, num(0).unwrap(), 0, true);
            }
            date(0) && zone(1)?
        }
        82 => {
            integer(0).zip(integer(1)).is_some_and(|(hour, minute)| valid_time(hour, minute))
                && locale(2)?
        }
        83 => locale(0)?,
        84 => string(0)?.is_some_and(template) && locale(1)?,
        85 => {
            num(0).is_some_and(f64::is_finite)
                && (a(1) == Null || integer(1).is_some())
                && locale(2)?
        }
        86 => currency(0, false)? && locale(1)?,
        87 => {
            let raw = match a(0) {
                Int(i) => Cow::Owned(i.to_string()),
                Double(d) if d.fract() == 0.0 && d.abs() < 9_007_199_254_740_992.0 => {
                    Cow::Owned((d as i64).to_string())
                }
                String(id) => Cow::Borrowed(v.string(id)?),
                _ => return Ok(Null),
            };
            let digits = raw.strip_prefix(['+', '-']).unwrap_or(&raw);
            if digits.is_empty() || digits.len() > 80 || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return Ok(Null);
            }
            let Some(dec) = integer(1).filter(|n| (0..=30).contains(n)) else {
                return Ok(Null);
            };
            let max = if a(2) == Null {
                dec
            } else {
                let Some(n) = integer(2) else { return Ok(Null) };
                n.clamp(0, dec)
            };
            let min = if a(3) == Null {
                0
            } else {
                let Some(n) = integer(3) else { return Ok(Null) };
                n.clamp(0, max)
            };
            let dec_sep = string(4)?;
            let group = string(5)?;
            if (a(4) != Null && dec_sep.is_none_or(|s| s.len() > 8))
                || (a(5) != Null && group.is_none_or(|s| s.len() > 8))
            {
                return Ok(Null);
            }
            let digits = digits.trim_start_matches('0');
            let negative = raw.starts_with('-') && !digits.is_empty();
            let digits = if digits.is_empty() { "0" } else { digits };
            let cut = digits.len().saturating_sub(dec as usize);
            let whole = if cut == 0 { "0" } else { &digits[..cut] };
            let mut fraction = "0".repeat((dec as usize).saturating_sub(digits.len()));
            fraction.push_str(&digits[cut..]);
            fraction.truncate(max as usize);
            while fraction.len() > min as usize && fraction.ends_with('0') {
                fraction.pop();
            }
            if (dec_sep.is_none() && !fraction.is_empty()) || (group.is_none() && whole.len() > 3) {
                true
            } else {
                let mut made = std::string::String::new();
                if negative {
                    made.push('-')
                }
                for (i, b) in whole.bytes().enumerate() {
                    if i != 0 && (whole.len() - i) % 3 == 0 {
                        made.push_str(group.unwrap_or_default())
                    }
                    made.push(b as char)
                }
                if !fraction.is_empty() {
                    made.push_str(dec_sep.unwrap_or_default());
                    made.push_str(&fraction)
                }
                return arena.string(made);
            }
        }
        102 => {
            let n = match a(0) {
                Int(i) => i,
                Double(d) if d.fract() == 0.0 && d.abs() < 9.2e18 => d as i64,
                _ => return Ok(Null),
            };
            if !locale(1)? {
                return Ok(Null);
            }
            if n.unsigned_abs() < 1000 {
                return arena.string(n.to_string());
            }
            let mut n = n;
            for suffix in ["K", "M", "B", "T"] {
                let scaled = (n / 100) as f64 / 10.0;
                if scaled.abs() >= 1000.0 {
                    n = scaled as i64;
                    continue;
                }
                if scaled.fract() != 0.0 {
                    return Err(Error::Unsupported("locale formatter"));
                }
                return arena.string(format!("{}{suffix}", scaled as i64));
            }
            return Ok(Null);
        }
        103 => {
            date(0)
                && string(1)?.is_some_and(|s| date_pattern(s.len()))
                && locale(2)?
                && zone(3)?
                && (a(4) == Null || matches!(string(4)?, Some("current" | "locale")))
        }
        _ => return Err(Error::Builtin(op)),
    };
    if system {
        Err(Error::Unsupported("locale formatter"))
    } else {
        Ok(Null)
    }
}

pub(crate) fn midnight(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (start, shape) = match [year, month, day] {
        date if date >= [1582, 10, 15] => (days(year), year),
        date if date <= [1582, 10, 4] => (julian_days(year), julian_shape(year)),
        _ => return None,
    };
    let before = month_days(shape, month as usize);
    (day <= month_days(shape, month as usize + 1) - before).then(|| (start + before + day - 1) * 86400)
}

pub(super) fn day_start(v: Values<'_>, args: &[Value], facts: &[Value]) -> Result<Value> {
    let [y, m, d] = args else {
        return Ok(Null);
    };
    let (Some(year @ 1..=9999), Some(month @ 1..=12), Some(day @ 1..=31)) =
        (v.integer(*y), v.integer(*m), v.integer(*d))
    else {
        return Ok(Null);
    };
    let month = month as usize;
    let start = month_days(year, month);
    if year > 1582 && day > month_days(year, month + 1) - start {
        return Ok(Null);
    }
    match facts {
        [Int(before), Int(after)]
            if year > 1582 && before == after && before.unsigned_abs() <= 86400 =>
        {
            Ok(Int((days(year) + start + day - 1) * 86400 - before))
        }
        [Int(observed), Double(seconds)] if seconds.is_finite() && seconds.abs() < 1e12 => {
            Ok(if day == *observed {
                Int(*seconds as i64)
            } else {
                Null
            })
        }
        [Null] => Ok(Null),
        [] => Err(Error::Unsupported("local day boundaries")),
        _ => Err(Error::InvalidReference),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_size_rejects_non_finite_bytes() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        for size in [f64::INFINITY, f64::NAN] {
            assert_eq!(crate::builtin_table::call(&constants, &mut arena, 59, &[Double(size)]), Ok(Null));
        }
    }

    fn jdn_reference(seconds: f64, offset: i32) -> [i64; 9] {
        let local = (seconds - EPOCH).floor() + EPOCH + f64::from(offset);
        let unix_day = (local / 86_400.0).floor() as i64;
        let tod = local as i64 - unix_day * 86_400;
        let jdn = unix_day + 2_440_588;
        let (year, month, day) = if jdn < 2_299_161 {
            let b = jdn + 1524;
            let c = ((b as f64 - 122.1) / 365.25).floor() as i64;
            let d = (365.25 * c as f64).floor() as i64;
            let e = ((b - d) as f64 / 30.6001).floor() as i64;
            let day = b - d - (30.6001 * e as f64).floor() as i64;
            let month = if e < 14 { e - 1 } else { e - 13 };
            let year = if month > 2 { c - 4716 } else { c - 4715 };
            (year, month, day)
        } else {
            let alpha = ((jdn as f64 - 1_867_216.25) / 36_524.25).floor() as i64;
            let a = jdn + 1 + alpha - alpha.div_euclid(4);
            let b = a + 1524;
            let c = ((b as f64 - 122.1) / 365.25).floor() as i64;
            let d = (365.25 * c as f64).floor() as i64;
            let e = ((b - d) as f64 / 30.6001).floor() as i64;
            let day = b - d - (30.6001 * e as f64).floor() as i64;
            let month = if e < 14 { e - 1 } else { e - 13 };
            let year = if month > 2 { c - 4716 } else { c - 4715 };
            (year, month, day)
        };
        let is_leap = if year <= 1582 {
            year % 4 == 0
        } else {
            year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
        };
        let month_lengths = [
            31,
            if is_leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let mut ordinal: i64 = month_lengths[..(month - 1) as usize].iter().sum::<i64>() + day;
        if year == 1582 && (month > 10 || (month == 10 && day >= 15)) {
            ordinal -= 10;
        }
        let weekday = (unix_day + 4).rem_euclid(7) + 1;
        [
            year,
            month,
            day,
            weekday,
            tod / 3600,
            tod / 60 % 60,
            tod % 60,
            i64::from(offset),
            ordinal,
        ]
    }

    fn read_fields(
        c: &Constants<'_>,
        arena: &Arena,
        value: Value,
        include_ordinal: bool,
    ) -> Vec<i64> {
        let values = Values { constants: c, arena };
        let Value::Record(range) = value else {
            panic!("expected record, got {value:?}");
        };
        let (keys, vals) = values.record(range).unwrap();
        let names = if include_ordinal {
            &[
                "year",
                "month",
                "day",
                "weekday",
                "hour",
                "minute",
                "second",
                "tzOffset",
                "dayOfYear",
            ][..]
        } else {
            &["year", "month", "day", "weekday", "hour", "minute", "second", "tzOffset"][..]
        };
        assert_eq!(keys.len(), names.len());
        names
            .iter()
            .map(|&name| {
                keys.iter()
                    .zip(vals.iter())
                    .find_map(|(&key, &val)| {
                        (values.string(key).ok() == Some(name)).then_some(val)
                    })
                    .and_then(|v| values.integer(v))
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn days_around_the_calendar_reform_and_edges_match_the_calendar() {
        let constants = Constants::default();
        let mut days = Vec::new();
        days.extend(-141_800..=-140_600);
        days.extend(-800..=800);
        days.extend(46_000..=48_000);
        let edges = [
            -62_135_596_800.0,
            -12_219_292_801.0,
            -12_219_292_800.0,
            -12_212_553_601.0,
            -12_212_553_600.0,
            -0.5,
            -1e-7,
            0.0,
            253_402_300_799.0,
        ];
        for offset in [0, 50_400, -43_200] {
            let mut arena = Arena::default();
            for &day in &days {
                for seconds in [day as f64 * 86_400.0 - 1.0, day as f64 * 86_400.0 + 43_199.75] {
                    let result = date_parts(&constants, &mut arena, seconds, offset, true).unwrap();
                    let actual = read_fields(&constants, &arena, result, true);
                    assert_eq!(actual, jdn_reference(seconds, offset), "{seconds} offset {offset}");
                }
            }
            for &seconds in &edges {
                let result = date_parts(&constants, &mut arena, seconds, offset, true).unwrap();
                let actual = read_fields(&constants, &arena, result, true);
                assert_eq!(actual, jdn_reference(seconds, offset), "edge {seconds} offset {offset}");
            }
        }
        let mut arena = Arena::default();
        let before_val = date_parts(&constants, &mut arena, -12_219_292_801.0, 0, true).unwrap();
        let before = read_fields(&constants, &arena, before_val, true);
        assert_eq!(before, [1582, 10, 4, 5, 23, 59, 59, 0, 277]);
        let after_val = date_parts(&constants, &mut arena, -12_219_292_800.0, 0, true).unwrap();
        let after = read_fields(&constants, &arena, after_val, true);
        assert_eq!(after, [1582, 10, 15, 6, 0, 0, 0, 0, 278]);
    }

    #[test]
    fn random_dates_across_offsets_and_time_date_parts_match_the_calendar() {
        let constants = Constants::default();
        let mut bits: u64 = 1;
        let mut random = |low: f64, high: f64| {
            bits = bits
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            low + ((bits ^ (bits >> 29)) >> 11) as f64 / 9_007_199_254_740_992.0 * (high - low)
        };
        let ranges = [
            (-12_220_000_000.0, 253_402_300_799.0),
            (-3_000_000_000.0, 4_000_000_000.0),
            (1_600_000_000.0, 1_900_000_000.0),
        ];
        for offset_hours in -12..=14 {
            let offset = offset_hours * 3600;
            let mut arena = Arena::default();
            for &(low, high) in &ranges {
                for _ in 0..24 {
                    let seconds = random(low, high);
                    let result = date_parts(&constants, &mut arena, seconds, offset, true).unwrap();
                    let actual = read_fields(&constants, &arena, result, true);
                    assert_eq!(actual, jdn_reference(seconds, offset), "{seconds} offset {offset}");
                }
            }
        }
        for offset in [0, 3600, -18_000, 19_800] {
            let mut arena = Arena::default();
            for step in -4_000..=4_000 {
                let seconds = step as f64 * 86_399.25 * 47.0;
                let result = date_parts(&constants, &mut arena, seconds, offset, false).unwrap();
                let actual = read_fields(&constants, &arena, result, false);
                assert_eq!(actual, &jdn_reference(seconds, offset)[..8], "{seconds} offset {offset}");
            }
        }
    }
}
