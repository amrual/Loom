use crate::page::*;
use loom_compiler::{Record, Value};
use std::collections::HashMap;

struct Library {
    pages: HashMap<String, Page>,
}

impl Library {
    fn ask(&mut self, call: &str, arguments: &[Value]) -> Value {
        let page = self.pages.entry(call.to_owned()).or_insert_with(|| {
            let names = ["a", "b", "c", "d", "e", "f"][..call.matches('_').count()].to_vec();
            let filled = names.iter().fold(call.to_owned(), |filled, name| filled.replacen('_', name, 1));
            Page::new(&format!(
                "import format\nimport text\nimport motion\nimport time\nstate out = nil\non ask({}) {{ out = {filled} }}\nText(\"\")",
                names.join(", ")
            ))
        });
        page.handle("ask", arguments);
        page.value("out")
    }
}

fn library() -> Library {
    Library { pages: HashMap::new() }
}

const TB: f64 = 1_099_511_627_776.0;

#[test]
fn amounts_are_written_as_their_currency_wants() {
    let mut library = library();
    for (amount, code, shown) in [
        (0, "USD", "$0.00"),
        (1, "USD", "$0.01"),
        (100, "USD", "$1.00"),
        (-5, "USD", "-$0.05"),
        (123_456_789, "USD", "$1,234,567.89"),
        (-123_456_789, "USD", "-$1,234,567.89"),
        (i64::MIN, "USD", "-$92,233,720,368,547,758.08"),
        (123_456, "EUR", "1\u{A0}234,56 €"),
        (123_456, "eur", "1\u{A0}234,56 €"),
        (999, "GBP", "£9.99"),
        (123_456, "KES", "KES1,234.56"),
        (-123_456, "kes", "-KES1,234.56"),
        (123_456, "SOS", "S1,234.56"),
        (1_000_050, "RUB", "10\u{A0}000,50 ₽"),
        (1_000_050, "UAH", "10\u{A0}000,50₴"),
        (250_000, "INR", "₹2,500.00"),
        (10_099, "CNY", "¥100.99"),
        (12_345, "JPY", "¥12,345"),
        (-12_345, "KRW", "-₩12,345"),
        (123_456, "BRL", "R$ 1.234,56"),
        (123_456, "TRY", "1.234,56 TL"),
        (123_456, "CHF", "1'234.56 CHF"),
        (123_456, "IDR", "Rp1.234,56"),
        (5_000, "XTR", "5,000"),
        (1_000_000_005, "TON", "1.000000005"),
        (-5, "ton", "-0.000000005"),
        (1_234_567, "AED", "د.إ.\u{200F} 12,345.67"),
        (1_234_567, "kwd", "د.ك.\u{200F} 1,234.567"),
        (1_234_567, "VND", "1.234.567 ₫"),
        (123_456, "ZZZ", "$1,234.56"),
        (123_456, "", "$1,234.56"),
        (150_000, "BDT", "৳ 1,500.00"),
        (150_000, "BND", "$1.500,00"),
        (150_000, "BTN", "Nu. 1,500.00"),
        (150_000, "CVE", "$1,500.00"),
        (150_000, "KHR", "1,500.00៛"),
        (150_000, "LKR", "₨ 1,500.00"),
        (150_000, "MVR", "1,500.00 MVR"),
        (150_000, "MZN", "MT1,500.00"),
        (150_000, "TMT", "1\u{A0}500,00m"),
        (1_500, "XAF", "1,500F"),
    ] {
        assert_eq!(library.ask("format.currency(_, _)", &[amount.into(), code.into()]), shown.into(), "{amount} {code}");
    }
    for (amount, code, shown) in [
        (1_200, "USD", "$12"),
        (123_400, "KES", "KES1,234"),
        (1_230, "USD", "$12.3"),
        (1_234, "USD", "$12.34"),
        (-1_200, "USD", "-$12"),
        (0, "USD", "$0"),
        (123_400, "EUR", "1\u{A0}234 €"),
        (1_234_000, "kwd", "د.ك.\u{200F} 1,234"),
        (12_345, "JPY", "¥12,345"),
        (1_000_000_000, "TON", "1"),
    ] {
        assert_eq!(library.ask("format.currency(_, _, _)", &[amount.into(), code.into(), true.into()]), shown.into(), "{amount} {code}");
    }
    assert_eq!(library.ask("format.currency(_, _, _)", &[1_200.into(), "USD".into(), false.into()]), "$12.00".into());
    for (amount, shown) in [(Value::Double(100.5), "$1.00".into()), ("100".into(), "$1.00".into()), ("abc".into(), Value::Null)] {
        assert_eq!(library.ask("format.currency(_, _)", &[amount, "USD".into()]), shown);
    }
}

#[test]
fn sizes_lengths_of_time_and_percents_are_written_short() {
    let mut library = library();
    for (size, shown) in [
        (0.0, "0 B"),
        (-50.0, "0 B"),
        (1023.9, "1023 B"),
        (1024.0, "1 KB"),
        (1536.0, "1.5 KB"),
        (1024.0 * 1.05, "1.1 KB"),
        (1024.0 * 1023.99, "1024 KB"),
        (1_048_576.0, "1 MB"),
        (2.25 * 1_073_741_824.0, "2.3 GB"),
        (3.5 * TB, "3.5 TB"),
        (2048.0 * TB, "2048 TB"),
        (1e16 * TB, "10000000000000000 TB"),
    ] {
        assert_eq!(library.ask("format.bytes(_)", &[Value::Double(size)]), shown.into(), "{size}");
    }
    for huge in [1e31, 1e300, f64::MAX] {
        assert!(library.ask("format.bytes(_)", &[Value::Double(huge)]).text().ends_with(" TB"), "{huge}");
    }
    for (seconds, shown) in [
        (0.0, "0:00"),
        (-10.0, "0:00"),
        (9.0, "0:09"),
        (59.0, "0:59"),
        (65.0, "1:05"),
        (3599.0, "59:59"),
        (3600.0, "1:00:00"),
        (3723.0, "1:02:03"),
        (2e9, "277777:46:40"),
    ] {
        assert_eq!(library.ask("format.duration(_)", &[Value::Double(seconds)]), shown.into(), "{seconds}");
    }
    for (share, digits, shown) in [
        (0.0, 0, "0%"),
        (-0.0, 0, "-0%"),
        (0.256, 0, "26%"),
        (0.255, 0, "26%"),
        (0.245, 0, "24%"),
        (0.256, 1, "25.6%"),
        (0.256, 2, "25.60%"),
        (-0.12345, 3, "-12.345%"),
        (0.5, 9, "50.0000%"),
        (0.5, -3, "50%"),
    ] {
        assert_eq!(library.ask("format.percent(_, _)", &[Value::Double(share), digits.into()]), shown.into(), "{share} {digits}");
        if digits == 0 {
            assert_eq!(library.ask("format.percent(_)", &[Value::Double(share)]), shown.into(), "{share}");
        }
    }
    for call in ["format.bytes(_)", "format.duration(_)", "format.percent(_)"] {
        for no_number in [Value::Double(f64::NAN), Value::Double(f64::INFINITY), "x".into(), Value::Null] {
            assert_eq!(library.ask(call, std::slice::from_ref(&no_number)), Value::Null, "{call} {no_number:?}");
        }
    }
    for whole in [1024, 65] {
        for call in ["format.bytes(_)", "format.duration(_)"] {
            assert_eq!(library.ask(call, &[whole.into()]), library.ask(call, &[Value::Double(whole as f64)]));
        }
    }
}

#[test]
fn a_spring_that_starts_within_its_tolerance_has_settled() {
    let mut library = library();
    let call = "motion.springSettle(_, 0.2, 21, 0.84, _, _)";
    for (rate, limit) in [(120.0, 2.0), (100.0, 2.0), (60.0, 1.0), (30.0, 1.0), (120.0, 0.5)] {
        for distance in [0.0, 0.1, -0.1, 0.2] {
            assert_eq!(library.ask(call, &[distance, rate, limit].map(Value::Double)), Value::Double(0.0), "{distance} {rate} {limit}");
        }
        let Value::Double(moving) = library.ask(call, &[300.0, rate, limit].map(Value::Double)) else { panic!() };
        assert!(moving > 0.3, "{rate} {limit}");
    }
}

#[test]
fn digits_are_read_in_any_script_and_emoji_are_taken_out() {
    let mut library = library();
    for (text, digits, number) in [
        ("", "", Value::Null),
        ("abc", "", Value::Null),
        ("1,2a3 4-5", "12345", 12345.into()),
        ("1,234", "1234", 1234.into()),
        ("00042", "00042", 42.into()),
        ("12345678901234567899", "12345678901234567899", 123_456_789_012_345_678.into()),
        ("١٢٣45", "12345", 12345.into()),
        ("5\u{301}6", "6", 6.into()),
        ("5\u{301}78", "78", 78.into()),
        ("1\u{FE0F}\u{20E3}9", "9", 9.into()),
        ("²①Ⅻ", "", Value::Null),
        ("٥٠٠", "500", 500.into()),
        ("۵۰۰", "500", 500.into()),
        ("५००", "500", 500.into()),
        ("৫০০", "500", 500.into()),
        ("５００", "500", 500.into()),
        ("٥,۰0", "500", 500.into()),
    ] {
        assert_eq!(library.ask("text.digits(_)", &[text.into()]), digits.into(), "{text}");
        assert_eq!(library.ask("text.number(_)", &[text.into()]), number, "{text}");
    }
    assert_eq!(library.ask("text.digits(_)", &[Value::Null]), "".into());
    for (text, left) in [
        ("Hello 123 #tag *star*", "Hello 123 #tag *star*"),
        ("Hi 😀🚀 world", "Hi  world"),
        ("A❤️B👨‍👩‍👧‍👦C🇺🇸D", "ABCD"),
        ("1️⃣2#️⃣3©️4©5", "234©5"),
        ("Привет 🌍", "Привет "),
        ("A\u{261D}\u{1F3FD}B\u{270C}\u{1F3FB}C\u{270D}\u{1F3FF}D", "ABCD"),
        ("1\u{1F3FD}", "1\u{1F3FD}"),
        ("A\u{303D}\u{FE0F}B\u{1FAEB}C\u{1FAF9}\u{1F3FD}D", "ABCD"),
        ("A\u{303D}B", "A\u{303D}B"),
        ("A\u{1F9D4}\u{200D}\u{2642}B\u{1F469}\u{1F3FD}\u{200D}\u{2695}C", "ABC"),
        ("A\u{2642}B\u{2764}C", "A\u{2642}B\u{2764}C"),
    ] {
        assert_eq!(library.ask("text.withoutEmoji(_)", &[text.into()]), left.into(), "{text}");
    }
}

fn units(value: i64, places: usize, decimal: &str, grouping: &str) -> String {
    let (whole, rest) = (value.unsigned_abs() / 1_000_000_000, value.unsigned_abs() % 1_000_000_000);
    let full = format!("{rest:09}");
    let mut fraction = &full[..places];
    if whole == 0 && value != 0 && fraction.bytes().all(|digit| digit == b'0') {
        fraction = &full;
    }
    let fraction = fraction.trim_end_matches('0');
    let digits = whole.to_string();
    let groups: Vec<_> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap()).collect();
    let sign = if value < 0 { "-" } else { "" };
    let point = if fraction.is_empty() { "" } else { decimal };
    format!("{sign}{}{point}{fraction}", groups.join(grouping))
}

#[test]
fn units_move_the_decimal_point_exactly() {
    let mut library = library();
    let mut state = 5u64;
    let mut next = |bound: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) % bound) as i64
    };
    for _ in 0..400 {
        let magnitude = next(1 << 30) << next(32) | next(1000);
        let value = if next(2) == 0 { magnitude } else { -magnitude };
        let places = next(10) as usize;
        let head = &format!("{:09}", value.unsigned_abs() % 1_000_000_000)[..places];
        let dust = value.unsigned_abs() < 1_000_000_000 && value != 0 && head.bytes().all(|digit| digit == b'0');
        let shown = if dust { 9 } else { places as i64 };
        for number in [Value::Int(value), value.to_string().as_str().into()] {
            let answer = library.ask("formatUnits(_, 9, _, 0, \".\", \",\")", &[number, shown.into()]);
            assert_eq!(answer, units(value, places, ".", ",").as_str().into(), "{value} {places}");
        }
    }
    let marked = "formatUnits(_, _, _, _, \".\", \",\")";
    for (number, scale, most, least, shown) in [
        (1_234_567_890_123_456_789.into(), 9, 2, 0, "1,234,567,890.12"),
        (i64::MAX.into(), 9, 9, 0, "9,223,372,036.854775807"),
        ("123456789012345678901234567890".into(), 9, 3, 0, "123,456,789,012,345,678,901.234"),
        (1_500_000_000.into(), 9, 9, 2, "1.50"),
        (1_234_567_890.into(), 9, 2, 9, "1.23"),
        (1_500_000_000.into(), 9, 2, 9, "1.50"),
        (5.into(), 9, 3, 0, "0"),
        ((-5).into(), 9, 3, 0, "-0"),
        (5.into(), 0, 0, 0, "5"),
    ] {
        assert_eq!(library.ask(marked, &[number, scale.into(), most.into(), least.into()]), shown.into(), "{shown}");
    }
    assert_eq!(library.ask("formatUnits(_, 9, 9, 0, \",\", \" \")", &[1_500_000_000.into()]), "1,5".into());
    for (number, scale) in [("12a".into(), 2), ("".into(), 2), (Value::Null, 2), (1.into(), 31), (Value::Double(1.5), 2)] {
        assert_eq!(library.ask(marked, &[number, scale.into(), 2.into(), 0.into()]), Value::Null);
    }
    let digits = "0".repeat(79) + "7";
    for (sign, shown) in [("", "7"), ("+", "7"), ("-", "-7")] {
        assert_eq!(library.ask(marked, &[format!("{sign}{digits}").as_str().into(), 0.into(), 0.into(), 0.into()]), shown.into());
        assert_eq!(library.ask(marked, &[format!("{sign}0{digits}").as_str().into(), 0.into(), 0.into(), 0.into()]), Value::Null);
    }
    assert_eq!(library.ask("str(parseInt(_))", &["1234567890123456789".into()]), "1234567890123456789".into());
    assert_eq!(library.ask("parseInt(_) % 1000000000", &["1234567890123456789".into()]), 123_456_789.into());
}

#[test]
fn a_moment_has_its_parts_in_universal_time() {
    let mut library = library();
    let parts = library.ask("time.dateParts(_, true)", &[Value::Double(1_700_000_000.0)]);
    let shown = [("year", 2023), ("month", 11), ("day", 14), ("hour", 22), ("minute", 13), ("second", 20), ("weekday", 3), ("tzOffset", 0)];
    assert_eq!(parts, record(shown.map(|(name, value)| (name, value.into()))));
    for moment in [1e12, f64::NAN] {
        assert_eq!(library.ask("time.dateParts(_, true)", &[Value::Double(moment)]), Value::Null);
    }
}

fn mark(offset: i64, length: i64, fields: &[(&str, Value)]) -> Value {
    let place = [("offset", offset.into()), ("length", length.into())];
    Value::Record(Record::from_pairs(place.into_iter().chain(fields.iter().cloned()).map(|(name, value)| (name.into(), value))))
}

fn run(text: &str, fields: &[(&str, Value)]) -> Value {
    Value::Record(Record::from_pairs([("text", text.into())].into_iter().chain(fields.iter().cloned()).map(|(name, value)| (name.into(), value))))
}

#[test]
fn marks_cut_a_text_into_runs() {
    let mut library = library();
    let mut runs = |text: &str, marks: &[Value]| library.ask("textRuns(_, _)", &[text.into(), list(marks.iter().cloned())]);
    let yes = || Value::Bool(true);
    let ignored = [
        mark(0, 4, &[("color", "link".into())]),
        mark(2, 100, &[("color", "red".into())]),
        mark(-1, 3, &[("weight", "bold".into())]),
        mark(3, 0, &[("weight", "bold".into())]),
        "ignored".into(),
    ];
    let coloured = [("ab", "link"), ("cd", "red"), ("ef", "red")];
    assert_eq!(runs("abcdef", &ignored), list(coloured.map(|(text, color)| run(text, &[("color", color.into())]))));
    assert_eq!(runs("a😀b", &[mark(2, 2, &[("mono", yes())])]), list([run("a", &[]), run("😀b", &[("mono", yes())])]));
    assert_eq!(runs("", &[mark(0, 1, &[("weight", "bold".into())])]), list::<Value>([]));
    assert_eq!(runs("plain", &[]), list([run("plain", &[])]));
    let date = [("replacement", "📅".into()), ("link", "event".into())];
    let around = [mark(0, 1, &[("italic", yes())]), mark(1, 0, &date), mark(1, 1, &[("mono", yes())])];
    let expected = [run("a", &[("italic", yes())]), run("📅", &[("link", "event".into())]), run("b", &[("mono", yes())])];
    assert_eq!(runs("ab", &around), list(expected));
    assert_eq!(runs("", &[mark(0, 0, &[("replacement", "now".into())])]), list([run("now", &[])]));
    let conflicting = [
        mark(2, 2, &[("replacement", "later".into()), ("link", "wrong".into())]),
        mark(1, 2, &[("replacement", "X".into())]),
        mark(3, i64::MAX, &[("replacement", "".into())]),
        mark(0, 4, &[("underline", yes())]),
    ];
    assert_eq!(runs("abcde", &conflicting), list(["a", "X"].map(|text| run(text, &[("underline", yes())]))));
    let long = mark(0, 5, &[("replacement", "LONG".into()), ("link", "long".into())]);
    let short = mark(0, 3, &[("replacement", "S".into()), ("link", "short".into())]);
    assert_eq!(runs("abcdef", &[long.clone(), short.clone()]), list([run("LONG", &[("link", "long".into())]), run("f", &[])]));
    assert_eq!(runs("abcdef", &[short, long]), list([run("S", &[("link", "short".into())]), run("def", &[])]));
    let styled = [
        mark(9, 10, &[("weight", "bold".into())]),
        mark(14, 5, &[("italic", yes()), ("link", "w".into())]),
    ];
    let color = ("color", Value::from("text"));
    let base = Value::Record(Record::from_pairs([("color".into(), "text".into())]));
    let bold = ("weight", Value::from("bold"));
    let expected = [
        run("Hello 😀 ", std::slice::from_ref(&color)),
        run("bold ", &[color.clone(), bold.clone()]),
        run("world", &[color, bold, ("italic", yes()), ("link", "w".into())]),
    ];
    assert_eq!(library.ask("textRuns(_, _, _)", &["Hello 😀 bold world".into(), list(styled), base]), list(expected));
}

#[test]
fn a_text_with_too_many_marks_keeps_its_end_without_the_last_link() {
    let text = "a".repeat(511) + "D next";
    let mut marks: Vec<_> = (0..511).map(|at| mark(at, 1, &[("link", at.to_string().as_str().into())])).collect();
    marks.push(mark(511, 1, &[("replacement", "Today".into()), ("link", "date".into())]));
    marks.push(mark(511, 6, &[("italic", true.into())]));
    marks.push(mark(513, 4, &[("spoiler", true.into())]));
    let runs = library().ask("textRuns(_, _)", &[text.as_str().into(), list(marks)]);
    let runs = runs.as_list().unwrap();
    assert_eq!(runs.len(), 512);
    assert_eq!(runs[511], run("Today next", &[("italic", true.into()), ("spoiler", true.into())]));
    for (at, shown) in runs[..511].iter().enumerate() {
        assert_eq!(*shown, run("a", &[("link", at.to_string().as_str().into())]));
    }
}

#[test]
fn shown_words_keep_the_links_and_styles_of_the_letters_they_stand_for() {
    let quote = record([("id", "p".into()), ("code", true.into()), ("header", "Swift".into())]);
    let marks = [
        mark(11, 5, &[("mono", true.into()), ("quote", quote.clone())]),
        mark(6, 4, &[("replacement", "▶".into()), ("link", "seek:6".into())]),
        mark(3, 2, &[("replacement", "Dec 20".into()), ("link", "date:3".into())]),
        mark(4, 2, &[("italic", true.into())]),
        mark(3, 7, &[("weight", "bold".into())]),
    ];
    let bold = ("weight", Value::from("bold"));
    let italic = ("italic", Value::from(true));
    let expected = [
        run("😀 ", &[]),
        run("Dec 20", &[bold.clone(), ("link", "date:3".into()), italic.clone()]),
        run(" ", &[bold.clone(), italic]),
        run("▶", &[bold, ("link", "seek:6".into())]),
        run(" ", &[]),
        run("let x", &[("mono", true.into()), ("quote", quote)]),
    ];
    assert_eq!(library().ask("textRuns(_, _)", &["😀 @d 1:23 let x".into(), list(marks)]), list(expected));
}

#[test]
fn spring_functions_and_keyframe_samples_match_the_analytic_curves() {
    fn remaining(omega: f64, damping: f64, t: f64) -> f64 {
        if damping >= 1. {
            return (1. + omega * t) * (-omega * t).exp();
        }
        let turn = omega * (1. - damping * damping).sqrt();
        (-damping * omega * t).exp() * ((turn * t).cos() + damping * omega / turn * (turn * t).sin())
    }

    fn impulse(omega: f64, damping: f64, t: f64) -> f64 {
        let turn = omega * (1. - damping * damping).sqrt();
        let peak = (turn / (damping * omega)).atan() / turn;
        (-damping * omega * (t - peak)).exp() * (turn * t).sin() / (turn * peak).sin()
    }

    fn settled(omega: f64, damping: f64, distance: f64, tolerance: f64) -> f64 {
        let step = 1. / 120.;
        let mut time = 2.;
        while time > 0. && distance * remaining(omega, damping, time).abs() <= tolerance {
            time -= step;
        }
        (time + step).clamp(0., 2.)
    }

    let check = |actual: &Value, expected: f64| {
        let value = actual.as_double().unwrap();
        assert!((value - expected).abs() <= 1e-12, "{value} vs {expected}");
    };
    let mut library = library();
    for (omega, damping) in [(21., 0.84), (22.5, 0.74), (19., 0.76), (21., 1.), (23.56, 1.), (18., 0.62), (20., 0.45)] {
        for i in 0..=240 {
            let t = f64::from(i) / 120.;
            let args = [t, omega, damping].map(Value::Double);
            check(&library.ask("motion.springRemaining(_, _, _)", &args), remaining(omega, damping, t));
            if damping < 1. {
                check(&library.ask("motion.springImpulse(_, _, _)", &args), impulse(omega, damping, t));
            }
        }
        for (distance, tolerance) in [(0., 0.2), (1., 0.002), (520., 0.2), (37.5, 0.2)] {
            let args = [distance, tolerance, omega, damping].map(Value::Double);
            check(&library.ask("motion.springSettle(_, _, _, _)", &args), settled(omega, damping, distance, tolerance));
        }
    }
    let page = Page::new(r#"import motion
Rect().frame(width: 10, height: 10).keyframes(x: motion.springSamples(10, 20, 21, 0.84, 5, 0.4),
    y: [motion.springSettle(600, 0.2, 22.5, 0.74), motion.springImpulse(0.05, 20, 0.45), motion.springRemaining(0.1, 23.56, 1)], duration: 1).id("a")"#);
    let tracks = page.property(page.find("a").unwrap(), loom_compiler::PropKey::Keyframes).unwrap();
    let values = |key| tracks.as_record().unwrap().get(key).unwrap().as_list().unwrap();
    let x = values("x");
    assert_eq!(x.len(), 5);
    assert_eq!(x[4].as_double(), Some(20.));
    check(&x[2], 20. - 10. * remaining(21., 0.84, 0.2));
    let y = values("y");
    check(&y[0], settled(22.5, 0.74, 600., 0.2));
    check(&y[1], impulse(20., 0.45, 0.05));
    check(&y[2], remaining(23.56, 1., 0.1));
}
