use super::words::texts;
use crate::session::Input::{self, Double, Int};

pub(super) struct Figures {
    digits: [String; 10],
    separator: String,
    groups: [usize; 2],
    grouped: usize,
    point: String,
    signs: [[String; 2]; 2],
    least: usize,
    most: usize,
    shift: usize,
}

const CHECKS: [f64; 20] = [
    0.0,
    -0.0,
    0.125,
    0.285,
    1.005,
    2.675,
    -0.001,
    0.0625,
    0.5,
    1.5,
    -2.5,
    99.995,
    999.9999,
    1234.5678,
    98_765.4321,
    -123_456.789,
    12_345_678.9,
    1e-7,
    987_654_321_012.25,
    0.045,
];
const WHOLE: [i64; 5] = [12, 1234, -98_765, 7_654_321, 1 << 53];

fn pieces(text: &str) -> (&str, Vec<(&str, &str)>) {
    let ends: Vec<_> =
        text.char_indices().filter(|c| c.1.is_numeric()).map(|(at, c)| (at, at + c.len_utf8())).collect();
    let next = |i: usize| ends.get(i + 1).map_or(text.len(), |digit| digit.0);
    let digits = ends.iter().enumerate().map(|(i, &(from, to))| (&text[from..to], &text[to..next(i)])).collect();
    (&text[..ends.first().map_or(text.len(), |digit| digit.0)], digits)
}

fn round(digits: &mut Vec<u8>, point: &mut i64, most: usize) {
    let keep = *point + most as i64;
    if keep < 0 {
        digits.clear();
    } else if (keep as usize) < digits.len() {
        let keep = keep as usize;
        let up = digits[keep] > 5
            || digits[keep] == 5
                && (digits[keep + 1..].iter().any(|&digit| digit > 0) || keep > 0 && digits[keep - 1] % 2 == 1);
        digits.truncate(keep);
        if up {
            while digits.last() == Some(&9) {
                digits.pop();
            }
            if let Some(last) = digits.last_mut() {
                *last += 1;
            } else {
                digits.push(1);
                *point += 1;
            }
        }
    }
    while digits.last() == Some(&0) {
        digits.pop();
    }
}

impl Figures {
    pub(super) fn samples(shift: usize) -> Vec<Input<'static>> {
        let scale = 10f64.powi(shift as i32);
        [1_234_567_890., 5. / scale, -5. / scale, 5.25 / scale, 1e3 / scale, 1e4 / scale, 1e5 / scale, 5.123_456_789_012_345 / scale]
            .into_iter()
            .chain(CHECKS)
            .map(Double)
            .chain(WHOLE.map(Int))
            .collect()
    }

    pub(super) fn read(shift: usize, reply: &[Input<'_>]) -> Option<Self> {
        let texts = texts(reply)?;
        let samples = Self::samples(shift);
        if texts.len() != samples.len() {
            return None;
        }
        let count = 10 + shift;
        let (_, long) = pieces(texts[0]);
        let marks: Vec<_> = (0..count - 1).filter(|&i| long.get(i).is_some_and(|digit| !digit.1.is_empty())).collect();
        let groups = match marks[..] {
            [.., second, first] => [count - 1 - first, first - second],
            [first] => [count - 1 - first; 2],
            [] => [0; 2],
        };
        let sign = |text| {
            let (before, digits) = pieces(text);
            Some([before.to_owned(), digits.last()?.1.to_owned()])
        };
        let (_, fraction) = pieces(texts[3]);
        let format = Self {
            digits: (0..10)
                .map(|digit| Some(long.get((digit + 9) % 10)?.0.to_owned()))
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()?,
            separator: marks.first().map_or_else(String::new, |&mark| long[mark].1.to_owned()),
            groups,
            grouped: (4..7)
                .find(|&count| pieces(texts[count]).1.iter().take(count - 1).any(|digit| !digit.1.is_empty()))
                .unwrap_or(7),
            point: if fraction.len() > 1 { fraction[0].1.to_owned() } else { String::new() },
            signs: [sign(texts[1])?, sign(texts[2])?],
            least: pieces(texts[1]).1.len() - 1,
            most: pieces(texts[7]).1.len().checked_sub(1)?,
            shift,
        };
        let same = samples.iter().zip(texts).all(|(&sample, text)| format.text(sample).as_deref() == Some(text));
        same.then_some(format)
    }

    pub(super) fn text(&self, value: Input<'_>) -> Option<String> {
        let (negative, mut digits, mut point) = match value {
            Int(n) if n.unsigned_abs() <= 1 << 53 => {
                let digits = n.unsigned_abs().to_string().into_bytes();
                let point = digits.len() as i64;
                (n < 0, digits, point)
            }
            Double(n) if n.abs() < 1e15 => {
                let text = format!("{:e}", n.abs());
                let (digits, power) = text.split_once('e')?;
                (n.is_sign_negative(), digits.replace('.', "").into_bytes(), power.parse::<i64>().ok()? + 1)
            }
            _ => return None,
        };
        digits.iter_mut().for_each(|digit| *digit -= b'0');
        point += self.shift as i64;
        round(&mut digits, &mut point, self.most);
        if digits.is_empty() {
            point = 0;
        }
        let digit = |at: i64| {
            let digit = usize::try_from(at).ok().and_then(|at| digits.get(at));
            self.digits[usize::from(digit.copied().unwrap_or(0))].as_str()
        };
        let [before, after] = &self.signs[usize::from(negative)];
        let mut out = before.clone();
        let whole = point.max(1);
        for at in 0..whole {
            out.push_str(if point > 0 { digit(at) } else { &self.digits[0] });
            let rest = (whole - 1 - at) as usize;
            if rest > 0
                && self.groups[0] > 0
                && whole as usize >= self.grouped
                && rest >= self.groups[0]
                && (rest - self.groups[0]).is_multiple_of(self.groups[1])
            {
                out.push_str(&self.separator);
            }
        }
        let fraction = (digits.len() as i64 - point).max(self.least as i64);
        if fraction > 0 {
            out.push_str(&self.point);
            (point..point + fraction).for_each(|at| out.push_str(digit(at)));
        }
        out.push_str(after);
        Some(out)
    }
}
