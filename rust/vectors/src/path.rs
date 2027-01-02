use crate::geometry::Point;
use crate::number::{most, read_long, read_short};
use std::f64::consts::PI;

pub const MOVE: u8 = 0;
pub const LINE: u8 = 1;
pub const QUAD: u8 = 2;
pub const CUBIC: u8 = 3;
pub const CLOSE: u8 = 4;

pub const MAX_BYTES: usize = 64 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub verbs: Vec<u8>,
    pub points: Vec<Point>,
}

impl Path {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() > MAX_BYTES {
            return None;
        }
        let room = data.len() / 4;
        let mut path = Self { verbs: Vec::with_capacity(room), points: Vec::with_capacity(room) };
        read(data, [0.0, 0.0], usize::MAX, &mut path).map(|()| path)
    }
}

pub trait PathSink {
    const IS_RUNTIME: bool;
    const MAX_NUMBER_BYTES: usize = crate::number::LONGEST_NUMBER;
    fn coordinate_count(&self) -> usize;
    fn move_to(&mut self, to: Point);
    fn line_to(&mut self, to: Point);
    fn quad_to(&mut self, control: Point, to: Point);
    fn cubic_to(&mut self, first: Point, second: Point, to: Point);
    fn continue_arc(&mut self);
    fn close(&mut self);
}

impl PathSink for Path {
    const IS_RUNTIME: bool = true;

    fn coordinate_count(&self) -> usize {
        self.points.len() * 2
    }

    fn move_to(&mut self, to: Point) {
        self.verbs.push(MOVE);
        self.points.push(to);
    }

    fn line_to(&mut self, to: Point) {
        self.verbs.push(LINE);
        self.points.push(to);
    }

    fn quad_to(&mut self, control: Point, to: Point) {
        self.verbs.push(QUAD);
        self.points.extend_from_slice(&[control, to]);
    }

    fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.verbs.push(CUBIC);
        self.points.extend_from_slice(&[first, second, to]);
    }

    fn continue_arc(&mut self) {}

    fn close(&mut self) {
        self.verbs.push(CLOSE);
    }
}

const BLOCK: usize = 64;

struct Reader<'a, Sink> {
    bytes: &'a [u8],
    sink: &'a mut Sink,
    at: usize,
    block: usize,
    starts: u64,
    next_starts: u64,
}

impl<'a, Sink: PathSink> Reader<'a, Sink> {
    fn new(bytes: &'a [u8], sink: &'a mut Sink) -> Self {
        let mut reader = Self {
            bytes,
            sink,
            at: 0,
            block: 0,
            starts: Self::starts_of(bytes, 0),
            next_starts: Self::starts_of(bytes, BLOCK),
        };
        reader.next();
        reader
    }

    fn starts_of(bytes: &[u8], block: usize) -> u64 {
        if block >= bytes.len() {
            return 0;
        }
        let mut text = [b' '; BLOCK + 1];
        let first = block.saturating_sub(1);
        let known = &bytes[first..bytes.len().min(block + BLOCK)];
        text[first + 1 - block..][..known.len()].copy_from_slice(known);
        let mut starts = [0; BLOCK];
        for index in 0..BLOCK {
            let (last, byte) = (text[index], text[index + 1]);
            let goes_on = is_digit_or_dot(byte) & (is_digit_or_dot(last) | (last == b'-') | (last == b'+'));
            let is_space = (byte == b' ') | (byte == b',') | (byte == b'\t') | (byte == b'\n') | (byte == b'\r');
            starts[index] = u8::from(!(goes_on | is_space | (Sink::IS_RUNTIME && byte == 0x0c)));
        }
        let mut bits = 0;
        for (index, eight) in starts.as_chunks::<8>().0.iter().enumerate() {
            bits |= (u64::from_le_bytes(*eight).wrapping_mul(0x0102_0408_1020_4080) >> 56) << (index * 8);
        }
        bits
    }

    #[inline(always)]
    fn next(&mut self) {
        while self.starts == 0 {
            self.block += BLOCK;
            if self.block >= self.bytes.len() {
                self.at = self.bytes.len();
                return;
            }
            self.starts = self.next_starts;
            self.next_starts = Self::starts_of(self.bytes, self.block + BLOCK);
        }
        self.at = self.block + self.starts.trailing_zeros() as usize;
        self.starts &= self.starts - 1;
    }

    fn go_on_at(&mut self, end: usize) {
        while self.at < end {
            self.next();
        }
        if self.at > end && is_digit_or_dot(self.bytes[end]) {
            if self.at < self.bytes.len() {
                self.starts |= 1 << (self.at - self.block);
            }
            self.at = end;
        }
    }

    #[cold]
    #[inline(never)]
    fn long_number(&mut self) -> Option<f64> {
        let (value, end) = read_long(self.bytes, self.at, Sink::MAX_NUMBER_BYTES)?;
        self.go_on_at(end);
        (!Sink::IS_RUNTIME || value.abs() <= 1e9).then_some(value)
    }

    #[inline(always)]
    fn numbers<const COUNT: usize>(&mut self) -> Option<[f64; COUNT]> {
        let mut values = [0.0; COUNT];
        for value in &mut values {
            let rest = self.bytes.get(self.at..)?;
            let digit = rest.first()?.wrapping_sub(b'0');
            if digit < 10 && !matches!(rest.get(1), Some(b'0'..=b'9' | b'.' | b'e' | b'E')) {
                *value = f64::from(digit);
                self.next();
                continue;
            }
            let short = rest.first_chunk().and_then(read_short);
            *value = match short {
                Some((value, _)) => {
                    self.next();
                    value
                }
                None => self.long_number()?,
            };
        }
        Some(values)
    }

    fn flag(&mut self) -> Option<bool> {
        let flag = self.bytes.get(self.at).filter(|flag| matches!(flag, b'0' | b'1'))?;
        self.go_on_at(self.at + 1);
        Some(*flag == b'1')
    }
}

fn is_digit_or_dot(byte: u8) -> bool {
    (byte.wrapping_sub(b'0') <= 9) | (byte == b'.')
}

fn reflected(control: Option<Point>, point: Point) -> Point {
    control.map_or(point, |control| [2.0 * point[0] - control[0], 2.0 * point[1] - control[1]])
}

pub fn read<Sink: PathSink>(data: &[u8], origin: Point, max_coordinates: usize, sink: &mut Sink) -> Option<()> {
    let first_coordinate = sink.coordinate_count();
    let mut reader = Reader::new(data, sink);
    let mut command = 0;
    let mut point = origin;
    let mut start = None;
    let mut cubic_control = None;
    let mut quad_control = None;
    let mut is_closed = false;
    loop {
        let Some(&next) = data.get(reader.at) else {
            return (!Sink::IS_RUNTIME || start.is_some()).then_some(());
        };
        if !Sink::IS_RUNTIME && reader.sink.coordinate_count() - first_coordinate >= max_coordinates {
            return None;
        }
        if matches!(next | 0x20, b'm' | b'l' | b'h' | b'v' | b'c' | b's' | b'q' | b't' | b'a' | b'z') {
            command = next;
            reader.next();
        } else if command == 0 || command | 0x20 == b'z' {
            return None;
        }
        let is_relative = command >= b'a';
        let kind = command & !0x20;
        let base = if is_relative { point } else { [if Sink::IS_RUNTIME { -0.0 } else { 0.0 }; 2] };
        let to = |x: f64, y: f64| [base[0] + x, base[1] + y];
        if kind == b'M' {
            let [x, y] = reader.numbers()?;
            point = to(x, y);
            reader.sink.move_to(point);
            start = Some(point);
            is_closed = false;
            cubic_control = None;
            quad_control = None;
            command = if is_relative { b'l' } else { b'L' };
            continue;
        }
        let Some(start) = start else {
            if !Sink::IS_RUNTIME && kind == b'Z' {
                continue;
            }
            return None;
        };
        if is_closed && kind != b'Z' {
            reader.sink.move_to(point);
            is_closed = false;
        }
        let (mut next_cubic, mut next_quad) = (None, None);
        match kind {
            b'L' => {
                let [x, y] = reader.numbers()?;
                point = to(x, y);
                reader.sink.line_to(point);
            }
            b'H' => {
                let [x] = reader.numbers()?;
                point[0] = base[0] + x;
                reader.sink.line_to(point);
            }
            b'V' => {
                let [y] = reader.numbers()?;
                point[1] = base[1] + y;
                reader.sink.line_to(point);
            }
            b'C' => {
                let [a, b, c, d, e, f] = reader.numbers()?;
                (next_cubic, point) = (Some(to(c, d)), to(e, f));
                reader.sink.cubic_to(to(a, b), to(c, d), point);
            }
            b'S' => {
                let [a, b, c, d] = reader.numbers()?;
                let first = reflected(cubic_control, point);
                (next_cubic, point) = (Some(to(a, b)), to(c, d));
                reader.sink.cubic_to(first, to(a, b), point);
            }
            b'Q' => {
                let [a, b, c, d] = reader.numbers()?;
                (next_quad, point) = (Some(to(a, b)), to(c, d));
                reader.sink.quad_to(to(a, b), point);
            }
            b'T' => {
                let [x, y] = reader.numbers()?;
                let control = reflected(quad_control, point);
                (next_quad, point) = (Some(control), to(x, y));
                reader.sink.quad_to(control, point);
            }
            b'A' => {
                let [rx, ry, rotation] = reader.numbers()?;
                let (is_large, is_sweep) = (reader.flag()?, reader.flag()?);
                let [x, y] = reader.numbers()?;
                let end = to(x, y);
                arc(point, [rx, ry], rotation, is_large, is_sweep, end, |segment| match segment {
                    ArcSegment::Line(to) => reader.sink.line_to(to),
                    ArcSegment::Cubic { first, second, to, continues } => {
                        reader.sink.cubic_to(first, second, to);
                        if continues {
                            reader.sink.continue_arc();
                        }
                    }
                });
                if Sink::IS_RUNTIME || point != end {
                    point = end;
                }
            }
            _ => {
                reader.sink.close();
                point = start;
                is_closed = Sink::IS_RUNTIME;
            }
        }
        cubic_control = next_cubic;
        quad_control = next_quad;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArcSegment {
    Line(Point),
    Cubic { first: Point, second: Point, to: Point, continues: bool },
}

pub fn arc(
    start: Point,
    radii: [f64; 2],
    rotation: f64,
    is_large: bool,
    is_sweep: bool,
    end: Point,
    mut emit: impl FnMut(ArcSegment),
) {
    if start == end {
        return;
    }
    let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
    if !(rx > 0.0 && ry > 0.0) {
        return emit(ArcSegment::Line(end));
    }
    let (sin_phi, cos_phi) = (rotation * PI / 180.0).sin_cos();
    let (dx, dy) = ((start[0] - end[0]) / 2.0, (start[1] - end[1]) / 2.0);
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
        let value = if scaled { 0.0 } else { most(0.0, (1.0 - lambda) / lambda).sqrt() };
        (value, true)
    } else {
        let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let value = if denominator > 0.0 { most(0.0, numerator / denominator).sqrt() } else { 0.0 };
        (value, false)
    };
    if is_large == is_sweep {
        coefficient = -coefficient;
    }
    let (cx1, cy1) = if safe_center {
        ((coefficient * (y1 / ry)) * rx, -(coefficient * (x1 / rx)) * ry)
    } else {
        (coefficient * rx * y1 / ry, -coefficient * ry * x1 / rx)
    };
    let cx = cos_phi * cx1 - sin_phi * cy1 + (start[0] + end[0]) / 2.0;
    let cy = sin_phi * cx1 + cos_phi * cy1 + (start[1] + end[1]) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let (ux, uy) = ((x1 - cx1) / rx, (y1 - cy1) / ry);
    let (vx, vy) = ((-x1 - cx1) / rx, (-y1 - cy1) / ry);
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !is_sweep && delta > 0.0 {
        delta -= 2.0 * PI;
    }
    if is_sweep && delta < 0.0 {
        delta += 2.0 * PI;
    }
    if !delta.is_finite() {
        return emit(ArcSegment::Line(end));
    }
    let segments = most(1, (delta.abs() / (PI / 2.0)).ceil() as usize);
    let step = delta / segments as f64;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    let map =
        |px: f64, py: f64| [cx + rx * cos_phi * px - ry * sin_phi * py, cy + rx * sin_phi * px + ry * cos_phi * py];
    let mut a = theta;
    let (mut sa, mut ca) = a.sin_cos();
    for index in 0..segments {
        let b = a + step;
        let (sb, cb) = b.sin_cos();
        let first = map(ca - t * sa, sa + t * ca);
        let second = map(cb + t * sb, sb - t * cb);
        let continues = index + 1 < segments;
        let to = if continues { map(cb, sb) } else { end };
        emit(ArcSegment::Cubic { first, second, to, continues });
        a = b;
        (sa, ca) = (sb, cb);
    }
}
