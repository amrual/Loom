use std::collections::HashSet;
use std::f64::consts::PI;

use crate::numbers::{self, POWERS};
use crate::vector::Verb;

const KAPPA: f64 = 0.552_284_749_830_793_6;

pub(crate) struct PathSink {
    pub points: Vec<f32>,
    pub verbs: Vec<u8>,
    pub joins: Option<HashSet<usize>>,
}

impl PathSink {
    #[inline]
    fn push<const N: usize>(&mut self, verb: Verb, points: [f64; N]) {
        self.verbs.push(verb as u8);
        self.points.extend_from_slice(&points.map(|v| v as f32));
    }

    pub fn move_to(&mut self, x: f64, y: f64) {
        self.push(Verb::Move, [x, y]);
    }

    pub fn line_to(&mut self, x: f64, y: f64) {
        self.push(Verb::Line, [x, y]);
    }

    fn cubic_to(&mut self, points: [f64; 6]) {
        self.push(Verb::Cubic, points);
    }

    pub fn close(&mut self) {
        self.push(Verb::Close, []);
    }

    fn mark_join(&mut self) {
        if let Some(joins) = &mut self.joins {
            joins.insert(self.verbs.len().wrapping_sub(1));
        }
    }

    pub fn ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64) {
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        self.move_to(cx + rx, cy);
        self.cubic_to([cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry]);
        self.cubic_to([cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy]);
        self.cubic_to([cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry]);
        self.cubic_to([cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy]);
        self.mark_join();
        self.close();
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) {
        if !(rx > 0.0 && ry > 0.0) {
            self.move_to(x, y);
            self.line_to(x + w, y);
            self.line_to(x + w, y + h);
            self.line_to(x, y + h);
            self.close();
            return;
        }
        let (kx, ky) = (rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));
        self.move_to(x + rx, y);
        self.line_to(x + w - rx, y);
        self.cubic_to([x + w - kx, y, x + w, y + ky, x + w, y + ry]);
        self.line_to(x + w, y + h - ry);
        self.cubic_to([x + w, y + h - ky, x + w - kx, y + h, x + w - rx, y + h]);
        self.line_to(x + rx, y + h);
        self.cubic_to([x + kx, y + h, x, y + h - ky, x, y + h - ry]);
        self.line_to(x, y + ry);
        self.cubic_to([x, y + ky, x + kx, y, x + rx, y]);
        self.mark_join();
        self.close();
    }

    pub fn parse(&mut self, bytes: &[u8], maximum: i64) -> bool {
        Parser { bytes, at: 0 }.parse(maximum, self)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

type Point = (f64, f64);

const SEPARATORS: u64 = 1 << b' ' | 1 << b',' | 1 << b'\t' | 1 << b'\n' | 1 << b'\r';

fn is_command(byte: u8) -> bool {
    const LETTERS: u32 = {
        let letters = b"mlhvcsqtaz";
        let (mut set, mut k) = (0, 0);
        while k < letters.len() {
            set |= 1 << (letters[k] - b'a');
            k += 1;
        }
        set
    };
    let letter = (byte | 0x20).wrapping_sub(b'a');
    letter < 26 && LETTERS >> letter & 1 != 0
}

impl Parser<'_> {
    #[inline(always)]
    fn byte(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    #[inline(always)]
    fn skip_separators(&mut self) {
        loop {
            let byte = self.byte(self.at);
            if byte > b',' || SEPARATORS >> byte & 1 == 0 {
                return;
            }
            self.at += 1;
        }
    }

    #[inline(always)]
    fn digits(&self, at: &mut usize, significand: &mut u64) {
        loop {
            let digit = self.byte(*at).wrapping_sub(b'0');
            if digit > 9 {
                return;
            }
            *significand = significand.wrapping_mul(10).wrapping_add(u64::from(digit));
            *at += 1;
        }
    }

    #[inline(always)]
    fn number(&mut self) -> Option<f64> {
        let sign = self.byte(self.at);
        let mut at = self.at + usize::from(sign == b'-' || sign == b'+');
        let mut significand = 0u64;
        let integer = at;
        self.digits(&mut at, &mut significand);
        let mut count = at - integer;
        let mut fraction = 0;
        if self.byte(at) == b'.' {
            at += 1;
            let first = at;
            self.digits(&mut at, &mut significand);
            fraction = at - first;
            count += fraction;
        }
        let value = if count.wrapping_sub(1) < 15 && self.byte(at) | 0x20 != b'e' {
            let value = significand as i64 as f64 / POWERS[fraction & 31];
            f64::from_bits(value.to_bits() | u64::from(sign == b'-') << 63)
        } else {
            let mut next = self.at;
            let value = numbers::read(self.bytes, &mut next, self.bytes.len())?;
            at = next;
            value
        };
        self.at = at;
        self.skip_separators();
        Some(value)
    }

    fn flag(&mut self) -> Option<bool> {
        let byte = self.byte(self.at);
        if byte != b'0' && byte != b'1' {
            return None;
        }
        self.at += 1;
        self.skip_separators();
        Some(byte == b'1')
    }

    #[inline(always)]
    fn pair(&mut self, base: Point) -> Option<Point> {
        let x = self.number()?;
        let y = self.number()?;
        Some((base.0 + x, base.1 + y))
    }

    #[inline(always)]
    fn repeats(&self, sink: &PathSink, full: usize) -> bool {
        self.at < self.bytes.len() && sink.points.len() < full && !is_command(self.byte(self.at))
    }

    fn parse(mut self, maximum: i64, sink: &mut PathSink) -> bool {
        let room = usize::try_from(maximum).unwrap_or(0);
        let full = sink.points.len().saturating_add(room);
        let mut command = 0u8;
        let mut point = (0.0, 0.0);
        let mut start: Option<Point> = None;
        let mut cubic: Option<Point> = None;
        let mut quad: Option<Point> = None;
        self.skip_separators();
        loop {
            if self.at == self.bytes.len() {
                return true;
            }
            if sink.points.len() >= full {
                return false;
            }
            let byte = self.bytes[self.at];
            if is_command(byte) {
                command = byte;
                self.at += 1;
                self.skip_separators();
            } else if command == 0 || command | 0x20 == b'z' {
                return false;
            }
            let relative = command >= b'a';
            let kind = command & !0x20;
            let base = |point: Point| if relative { point } else { (0.0, 0.0) };
            if kind == b'M' {
                let Some(p) = self.pair(base(point)) else {
                    return false;
                };
                sink.move_to(p.0, p.1);
                (point, start, cubic, quad) = (p, Some(p), None, None);
                command = if relative { b'l' } else { b'L' };
                continue;
            }
            let Some(begin) = start else {
                if kind == b'Z' {
                    continue;
                }
                return false;
            };
            let reflected = |point: Point, control: Option<Point>| {
                control.map_or(point, |c: Point| (2.0 * point.0 - c.0, 2.0 * point.1 - c.1))
            };
            match kind {
                b'L' => {
                    loop {
                        let Some(p) = self.pair(base(point)) else {
                            return false;
                        };
                        sink.line_to(p.0, p.1);
                        point = p;
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    (cubic, quad) = (None, None);
                }
                b'H' => {
                    loop {
                        let Some(x) = self.number() else { return false };
                        point.0 = base(point).0 + x;
                        sink.line_to(point.0, point.1);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    (cubic, quad) = (None, None);
                }
                b'V' => {
                    loop {
                        let Some(y) = self.number() else { return false };
                        point.1 = base(point).1 + y;
                        sink.line_to(point.0, point.1);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    (cubic, quad) = (None, None);
                }
                b'C' => {
                    loop {
                        let from = base(point);
                        let (Some(c1), Some(c2), Some(p)) =
                            (self.pair(from), self.pair(from), self.pair(from))
                        else {
                            return false;
                        };
                        sink.cubic_to([c1.0, c1.1, c2.0, c2.1, p.0, p.1]);
                        point = p;
                        cubic = Some(c2);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    quad = None;
                }
                b'S' => {
                    loop {
                        let c1 = reflected(point, cubic);
                        let from = base(point);
                        let (Some(c2), Some(p)) = (self.pair(from), self.pair(from)) else {
                            return false;
                        };
                        sink.cubic_to([c1.0, c1.1, c2.0, c2.1, p.0, p.1]);
                        point = p;
                        cubic = Some(c2);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    quad = None;
                }
                b'Q' => {
                    loop {
                        let from = base(point);
                        let (Some(c), Some(p)) = (self.pair(from), self.pair(from)) else {
                            return false;
                        };
                        sink.push(Verb::Quad, [c.0, c.1, p.0, p.1]);
                        point = p;
                        quad = Some(c);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    cubic = None;
                }
                b'T' => {
                    loop {
                        let c = reflected(point, quad);
                        let Some(p) = self.pair(base(point)) else {
                            return false;
                        };
                        sink.push(Verb::Quad, [c.0, c.1, p.0, p.1]);
                        point = p;
                        quad = Some(c);
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    cubic = None;
                }
                b'A' => {
                    loop {
                        let (Some(rx), Some(ry), Some(rotation)) =
                            (self.number(), self.number(), self.number())
                        else {
                            return false;
                        };
                        let (Some(large), Some(sweep)) = (self.flag(), self.flag()) else {
                            return false;
                        };
                        let Some(p) = self.pair(base(point)) else {
                            return false;
                        };
                        arc(sink, point, (rx, ry), rotation, large, sweep, p);
                        if point != p {
                            point = p;
                        }
                        if !self.repeats(sink, full) {
                            break;
                        }
                    }
                    (cubic, quad) = (None, None);
                }
                b'Z' => {
                    sink.close();
                    point = begin;
                    (cubic, quad) = (None, None);
                }
                _ => return false,
            }
        }
    }
}

fn arc(
    sink: &mut PathSink,
    start: Point,
    radii: Point,
    rotation: f64,
    large: bool,
    sweep: bool,
    end: Point,
) {
    if start.0 == end.0 && start.1 == end.1 {
        return;
    }
    let (mut rx, mut ry) = (radii.0.abs(), radii.1.abs());
    if !(rx > 0.0 && ry > 0.0) {
        sink.line_to(end.0, end.1);
        return;
    }
    let phi = rotation * PI / 180.0;
    let (cos_phi, sin_phi) = (phi.cos(), phi.sin());
    let (dx, dy) = ((start.0 - end.0) / 2.0, (start.1 - end.1) / 2.0);
    let x1 = cos_phi * dx + sin_phi * dy;
    let y1 = -sin_phi * dx + cos_phi * dy;
    let (rx2, ry2) = (rx * rx, ry * ry);
    let lambda = (x1 * x1) / rx2 + (y1 * y1) / ry2;
    let scaled = lambda > 1.0;
    if scaled {
        let k = lambda.sqrt();
        rx *= k;
        ry *= k;
    }
    let (rx2, ry2) = (rx * rx, ry * ry);
    let rx2_ry2 = rx2 * ry2;
    let (mut coefficient, safe_center) = if rx2.is_finite()
        && ry2.is_finite()
        && rx2 > 0.0
        && ry2 > 0.0
        && lambda.is_finite()
        && lambda > 0.0
        && (!rx2_ry2.is_finite() || rx2_ry2 < f64::MIN_POSITIVE)
    {
        let value = if scaled {
            0.0
        } else {
            crate::geometry::max(0.0, (1.0 - lambda) / lambda).sqrt()
        };
        (value, true)
    } else {
        let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let value = if denominator > 0.0 {
            crate::geometry::max(0.0, numerator / denominator).sqrt()
        } else {
            0.0
        };
        (value, false)
    };
    if large == sweep {
        coefficient = -coefficient;
    }
    let (cx1, cy1) = if safe_center {
        (
            (coefficient * (y1 / ry)) * rx,
            -(coefficient * (x1 / rx)) * ry,
        )
    } else {
        (coefficient * rx * y1 / ry, -coefficient * ry * x1 / rx)
    };
    let cx = cos_phi * cx1 - sin_phi * cy1 + (start.0 + end.0) / 2.0;
    let cy = sin_phi * cx1 + cos_phi * cy1 + (start.1 + end.1) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let (ux, uy) = ((x1 - cx1) / rx, (y1 - cy1) / ry);
    let (vx, vy) = ((-x1 - cx1) / rx, (-y1 - cy1) / ry);
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= 2.0 * PI;
    }
    if sweep && delta < 0.0 {
        delta += 2.0 * PI;
    }
    if !delta.is_finite() {
        sink.line_to(end.0, end.1);
        return;
    }
    let segments = ((delta.abs() / (PI / 2.0)).ceil() as usize).max(1);
    let step = delta / segments as f64;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    let map = |px: f64, py: f64| {
        (
            cx + rx * cos_phi * px - ry * sin_phi * py,
            cy + rx * sin_phi * px + ry * cos_phi * py,
        )
    };
    let mut a = theta;
    let (mut ca, mut sa) = (a.cos(), a.sin());
    for index in 0..segments {
        let b = a + step;
        let (cb, sb) = (b.cos(), b.sin());
        let c1 = map(ca - t * sa, sa + t * ca);
        let c2 = map(cb + t * sb, sb - t * cb);
        let continues = index + 1 < segments;
        let target = if continues { map(cb, sb) } else { end };
        sink.cubic_to([c1.0, c1.1, c2.0, c2.1, target.0, target.1]);
        if continues {
            sink.mark_join();
        }
        a = b;
        (ca, sa) = (cb, sb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(state: &mut u64, below: u64) -> usize {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        (*state % below) as usize
    }

    #[test]
    fn inline_numbers_agree_with_the_scanner() {
        const PIECES: [&str; 24] = [
            "0",
            "1",
            "2",
            "3",
            "5",
            "7",
            "9",
            "12",
            "345",
            "6789012",
            "9007199254740993",
            ".",
            ".",
            "-",
            "+",
            "e",
            "E",
            " ",
            ",",
            "\t",
            "x",
            "\0",
            "00000000000",
            "99999999",
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..1_000_000 {
            let mut text = String::new();
            for _ in 0..1 + random(&mut state, 8) {
                text.push_str(PIECES[random(&mut state, PIECES.len() as u64)]);
            }
            let bytes = text.as_bytes();
            let mut parser = Parser { bytes, at: 0 };
            let mut scanner = numbers::Scanner::new(&text);
            loop {
                let expected = scanner.number_here();
                let found = parser.number();
                assert_eq!(
                    found.map(f64::to_bits),
                    expected.map(f64::to_bits),
                    "{text:?}"
                );
                if expected.is_none() {
                    break;
                }
                while bytes
                    .get(scanner.at)
                    .is_some_and(|&b| numbers::is_space(b) || b == b',')
                {
                    scanner.at += 1;
                }
                assert_eq!(parser.at, scanner.at, "{text:?}");
            }
        }
    }

    #[test]
    fn arcs_preserve_geometry_when_fourth_power_of_radii_overflows_or_underflows() {
        let trace = |start, radii, rotation, large, sweep, end| {
            let mut sink = PathSink {
                points: Vec::new(),
                verbs: Vec::new(),
                joins: None,
            };
            arc(
                &mut sink, start, radii, rotation, large, sweep, end,
            );
            (sink.verbs, sink.points)
        };
        let cubic = Verb::Cubic as u8;
        for r in [1e80_f64, -1e80, 1e120, 1e-80, 1e-85, 1e-100, 1e-154] {
            let abs_r = r.abs();
            for sweep in [true, false] {
                let (small_verbs, small_points) =
                    trace((0.0, 0.0), (r, r), 0.0, false, sweep, (abs_r, 0.0));
                assert_eq!(
                    small_verbs,
                    vec![cubic],
                    "small arc r={r:e} sweep={sweep}"
                );
                if abs_r >= 1.0 {
                    assert!(
                        if sweep {
                            small_points[1] < 0.0
                        } else {
                            small_points[1] > 0.0
                        },
                        "small arc side r={r:e} sweep={sweep}: {small_points:?}"
                    );
                }
                let (large_verbs, large_points) =
                    trace((0.0, 0.0), (r, r), 0.0, true, sweep, (abs_r, 0.0));
                assert_eq!(
                    large_verbs,
                    vec![cubic; 4],
                    "large arc r={r:e} sweep={sweep}"
                );
                if abs_r >= 1.0 {
                    assert!(
                        if sweep {
                            large_points[1] < 0.0
                        } else {
                            large_points[1] > 0.0
                        },
                        "large arc side r={r:e} sweep={sweep}: {large_points:?}"
                    );
                }
                let (scaled_verbs, scaled_points) =
                    trace((0.0, 0.0), (r, r), 0.0, false, sweep, (4.0 * abs_r, 0.0));
                assert_eq!(
                    scaled_verbs,
                    vec![cubic; 2],
                    "scaled small arc r={r:e} sweep={sweep}"
                );
                if abs_r >= 1.0 {
                    assert!(
                        if sweep {
                            scaled_points[1] < 0.0
                        } else {
                            scaled_points[1] > 0.0
                        },
                        "scaled small arc side r={r:e} sweep={sweep}: {scaled_points:?}"
                    );
                }
                let (scaled_large_verbs, scaled_large_points) =
                    trace((0.0, 0.0), (r, r), 0.0, true, sweep, (4.0 * abs_r, 0.0));
                assert_eq!(
                    scaled_large_verbs,
                    vec![cubic; 2],
                    "scaled large arc r={r:e} sweep={sweep}"
                );
                if abs_r >= 1.0 {
                    assert!(
                        if sweep {
                            scaled_large_points[1] < 0.0
                        } else {
                            scaled_large_points[1] > 0.0
                        },
                        "scaled large arc side r={r:e} sweep={sweep}: {scaled_large_points:?}"
                    );
                }
            }
        }
        let (flat_verbs, flat_points) =
            trace((0.0, 0.0), (1e120, 1e120), 0.0, false, true, (2.0, 0.0));
        assert_eq!(flat_verbs, vec![cubic]);
        assert!(flat_points[1].abs() < 1e-3, "flat arc y: {flat_points:?}");
        assert_eq!((flat_points[4], flat_points[5]), (2.0, 0.0));
        let (flat_cw_verbs, flat_cw_points) =
            trace((0.0, 0.0), (1e120, 1e120), 0.0, false, false, (2.0, 0.0));
        assert_eq!(flat_cw_verbs, vec![cubic]);
        assert!(
            flat_cw_points[1].abs() < 1e-3,
            "flat cw arc y: {flat_cw_points:?}"
        );
        let (inf_verbs, inf_points) = trace(
            (0.0, 0.0),
            (f64::INFINITY, 10.0),
            0.0,
            false,
            true,
            (10.0, 0.0),
        );
        assert_eq!(inf_verbs, vec![Verb::Line as u8]);
        assert_eq!(inf_points, vec![10.0, 0.0]);
    }
}
