use super::*;
use std::ops::{Add, Mul, Shl, Shr, Sub};

const ZIG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
fn half(bytes: &[u8]) -> Option<usize> {
    Some(u16::from_be_bytes(*bytes.first_chunk()?) as usize)
}
fn marker(data: &[u8], cursor: &mut usize) -> Option<u8> {
    while let Some(&[a, b]) = data.get(*cursor..)?.first_chunk() {
        *cursor += 1;
        if a == 255 && b != 0 && b != 255 {
            *cursor += 1;
            return Some(b);
        }
    }
    None
}
struct Code<'a> {
    quick: Vec<u16>,
    limits: [usize; 17],
    offsets: [isize; 17],
    symbols: &'a [u8],
}
impl<'a> Code<'a> {
    fn new(counts: &[u8], symbols: &'a [u8]) -> Option<Self> {
        if symbols.len() > 256 {
            return None;
        }
        let mut out = Self {
            quick: vec![0; 512],
            limits: [0; 17],
            offsets: [0; 17],
            symbols,
        };
        let mut code = 0;
        let mut index = 0;
        for (i, &c) in counts.iter().enumerate() {
            let n = i + 1;
            let count = c as usize;
            if code + count > 1 << n {
                return None;
            }
            out.offsets[n] = index as isize - code as isize;
            if n <= 9 {
                for j in 0..count {
                    let start = (code + j) << (9 - n);
                    out.quick[start..start + (1 << (9 - n))]
                        .fill((n as u16) << 8 | u16::from(symbols[index + j]))
                }
            }
            code += count;
            index += count;
            out.limits[n] = code << (16 - n);
            code <<= 1
        }
        Some(out)
    }
}
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    buffer: u64,
    available: usize,
    padding: usize,
}
impl<'a> Reader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buffer: 0,
            available: 0,
            padding: 0,
        }
    }
    #[inline]
    fn fill(&mut self) {
        if let Some(bytes) = self.data.get(self.pos..).and_then(|d| d.first_chunk()) {
            let word = u64::from_be_bytes(*bytes);
            let full = (!word).wrapping_sub(0x0101_0101_0101_0101) & word & 0x8080_8080_8080_8080;
            if full == 0 {
                let count = (63 - self.available) / 8;
                self.pos += count;
                self.available += count * 8;
                self.buffer = self.buffer << (count * 8) | word >> 8 >> (56 - count * 8);
                return;
            }
        }
        self.fill_slowly()
    }
    #[cold]
    fn fill_slowly(&mut self) {
        while self.available <= 48 {
            let byte = match self.data.get(self.pos..) {
                Some([255, 0, ..]) => {
                    self.pos += 2;
                    255
                }
                Some([b, ..]) if *b != 255 => {
                    self.pos += 1;
                    *b
                }
                _ => {
                    self.padding += 8;
                    0
                }
            };
            self.buffer = self.buffer << 8 | u64::from(byte);
            self.available += 8;
        }
    }
    #[inline]
    fn bits(&mut self, n: usize) -> usize {
        if self.available < n {
            self.fill()
        }
        self.available -= n;
        self.buffer as usize >> self.available & ((1 << n) - 1)
    }
    #[inline]
    fn signed(&mut self, n: usize) -> i32 {
        let v = self.bits(n) as i32;
        let below = (v - (1 << n >> 1)) >> 31;
        v + (below & (1 - (1 << n)))
    }
    #[inline]
    fn symbol(&mut self, table: &Code<'_>) -> Option<usize> {
        if self.available < 32 {
            self.fill()
        }
        let v = (self.buffer >> (self.available - 16)) as u16 as usize;
        let entry = table.quick[v >> 7] as usize;
        if entry != 0 {
            self.available -= entry >> 8;
            return Some(entry & 255);
        }
        self.long_symbol(table, v)
    }
    #[inline(never)]
    fn long_symbol(&mut self, table: &Code<'_>, v: usize) -> Option<usize> {
        for n in 10..=16 {
            if v < table.limits[n] {
                self.available -= n;
                let index = table.offsets[n] + (v >> (16 - n)) as isize;
                return Some(*table.symbols.get(index as usize)? as usize);
            }
        }
        None
    }
    fn dc(&mut self, code: &Code<'_>, last: &mut i16) -> Option<i16> {
        let size = self.symbol(code)?;
        if size > 15 {
            return None;
        }
        *last = last.wrapping_add(self.signed(size) as i16);
        Some(*last)
    }
    #[inline]
    fn ac_baseline(&mut self, code: &Code<'_>, values: &mut [i16; 64]) -> Option<()> {
        let quick = code.quick.as_slice();
        let mut i = 1usize;
        let mut buf = self.buffer;
        let mut avail = self.available;
        while i <= 63 {
            if avail < 32 {
                self.buffer = buf;
                self.available = avail;
                self.fill();
                buf = self.buffer;
                avail = self.available;
            }
            let v = (buf >> (avail - 16)) as u16 as usize;
            let entry = quick[v >> 7] as usize;
            if entry != 0 {
                let len = entry >> 8;
                let symbol = entry & 255;
                let run = symbol >> 4;
                let size = symbol & 15;
                i += run;
                if size == 0 {
                    avail -= len;
                    if run < 15 {
                        break;
                    }
                    i += 1;
                    continue;
                }
                if i > 63 {
                    self.buffer = buf;
                    self.available = avail - len;
                    return None;
                }
                avail -= len + size;
                let bits = ((buf >> avail) & ((1u64 << size) - 1)) as i32;
                let below = (bits - (1 << size >> 1)) >> 31;
                values[ZIG[i]] = (bits + (below & (1 - (1 << size)))) as i16;
                i += 1;
            } else {
                self.buffer = buf;
                self.available = avail;
                let symbol = self.long_symbol(code, v)?;
                buf = self.buffer;
                avail = self.available;
                let run = symbol >> 4;
                let size = symbol & 15;
                i += run;
                if size == 0 {
                    if run < 15 {
                        break;
                    }
                } else {
                    if i > 63 {
                        self.buffer = buf;
                        self.available = avail;
                        return None;
                    }
                    if avail < size {
                        self.buffer = buf;
                        self.available = avail;
                        self.fill();
                        buf = self.buffer;
                        avail = self.available;
                    }
                    avail -= size;
                    let bits = ((buf >> avail) & ((1u64 << size) - 1)) as i32;
                    let below = (bits - (1 << size >> 1)) >> 31;
                    values[ZIG[i]] = (bits + (below & (1 - (1 << size)))) as i16;
                }
                i += 1;
            }
        }
        self.buffer = buf;
        self.available = avail;
        Some(())
    }
    fn ac(
        &mut self,
        code: &Code<'_>,
        scan: Scan,
        eob: &mut usize,
        values: &mut [i16; 64],
    ) -> Option<()> {
        if scan.first == 0 && scan.last == 63 && scan.low == 0 && scan.high == 0 && *eob == 0 {
            return self.ac_baseline(code, values);
        }
        self.ac_generic(code, scan, eob, values)
    }
    fn ac_generic(
        &mut self,
        code: &Code<'_>,
        scan: Scan,
        eob: &mut usize,
        values: &mut [i16; 64],
    ) -> Option<()> {
        if *eob > 0 {
            *eob -= 1;
            return Some(());
        }
        let mut i = scan.first.max(1);
        while i <= scan.last {
            let symbol = self.symbol(code)?;
            let run = symbol >> 4;
            let size = symbol & 15;
            i += run;
            if size == 0 {
                if run < 15 {
                    if scan.first > 0 {
                        *eob = (1 << run) + self.bits(run) - 1
                    }
                    break;
                }
            } else {
                if i > scan.last {
                    return None;
                }
                values[ZIG[i & 63] & 63] = (self.signed(size) << scan.low) as i16;
            }
            i += 1
        }
        Some(())
    }
    fn refine(
        &mut self,
        code: &Code<'_>,
        scan: Scan,
        eob: &mut usize,
        values: &mut [i16; 64],
    ) -> Option<()> {
        let mut i = scan.first.max(1);
        let step = 1i16 << scan.low;
        let refine = |r: &mut Self, v: &mut i16| {
            if *v != 0 && r.bits(1) == 1 && *v & step == 0 {
                *v = v.wrapping_add(if *v > 0 { step } else { -step })
            }
        };
        if *eob == 0 {
            while i <= scan.last {
                let symbol = self.symbol(code)?;
                let mut run = symbol >> 4;
                let size = symbol & 15;
                if size == 0 && run < 15 {
                    if scan.first > 0 {
                        *eob = (1 << run) + self.bits(run)
                    }
                    break;
                }
                let new = match size {
                    0 => 0,
                    1 => {
                        if self.bits(1) != 0 {
                            step
                        } else {
                            -step
                        }
                    }
                    _ => return None,
                };
                while i <= scan.last {
                    let v = &mut values[ZIG[i]];
                    i += 1;
                    if *v != 0 {
                        refine(self, v)
                    } else if run == 0 {
                        *v = new;
                        break;
                    } else {
                        run -= 1
                    }
                }
            }
        }
        if *eob > 0 {
            for z in &ZIG[i..=scan.last] {
                refine(self, &mut values[z & 63]);
            }
            *eob -= 1
        }
        Some(())
    }
}
#[derive(Copy, Clone)]
struct Scan {
    first: usize,
    last: usize,
    high: u8,
    low: u8,
}
#[derive(Copy, Clone)]
struct Table {
    wide: [i64; 64],
    quick: [i16; 64],
}
struct Plane {
    name: u8,
    h: usize,
    v: usize,
    table_id: usize,
    table: Option<Table>,
    w: usize,
    height: usize,
    cols: usize,
    rows: usize,
    precision: [u8; 64],
    coeff: Vec<[i16; 64]>,
    samples: Vec<u8>,
}
const QUICK_ROOM: u32 = 5900;
fn turn<T>([a, b, c, d, e, f, g, h]: [T; 8], shift: u32) -> [T; 8]
where
    T: Copy + From<i16> + From<bool>,
    T: Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
    T: Shl<u32, Output = T> + Shr<u32, Output = T>,
{
    let k = |v: i16| T::from(v);
    let round = T::from(true) << (shift - 1);
    let x = (a + e) * k(8192) + round;
    let y = (a - e) * k(8192) + round;
    let z = c * k(4433) - g * k(10704);
    let w = c * k(10703) + g * k(4433);
    let p = b * k(2260) - d * k(6436) + f * k(9633) - h * k(11363);
    let q = b * k(6437) - d * k(11362) + f * k(2261) + h * k(9633);
    let r = b * k(9633) - d * k(2259) - f * k(11362) - h * k(6436);
    let s = b * k(11363) + d * k(9633) + f * k(6437) + h * k(2260);
    [
        x + w + s,
        y + z + r,
        y - z + q,
        x - w + p,
        x - w - p,
        y - z - q,
        y + z - r,
        x + w - s,
    ]
    .map(|v| v >> shift)
}
fn turn_quickly(v: &[i16; 64], shift: u32) -> [i16; 64] {
    let mut out = [0; 64];
    for i in 0..8 {
        let column = std::array::from_fn(|k| i32::from(v[k * 8 + i]));
        let turned = turn(column, shift);
        for k in 0..8 {
            out[k * 8 + i] = turned[k] as i16
        }
    }
    out
}
#[inline(never)]
fn mix(v: &[i16; 64]) -> [i16; 64] {
    let mut out = [0; 64];
    let (top, low) = v.split_at(32);
    for ((pair, &a), &b) in out.as_chunks_mut::<2>().0.iter_mut().zip(top).zip(low) {
        *pair = [a, b]
    }
    out
}
fn flip(v: &[i16; 64]) -> [i16; 64] {
    mix(&mix(&mix(v)))
}
fn quick_block(values: &[i16; 64], table: &[i16; 64]) -> Option<[u8; 64]> {
    let mut scaled = [0; 64];
    let mut sum = 0u32;
    let mut any = 0;
    for i in 0..64 {
        let value = i32::from(values[i]) * i32::from(table[i]);
        any |= value.unsigned_abs();
        sum = sum.wrapping_add(value.unsigned_abs());
        scaled[i] = value as i16
    }
    if any.max(sum) > QUICK_ROOM {
        return None;
    }
    let columns = turn_quickly(&scaled, 11);
    let rows = flip(&turn_quickly(&flip(&columns), 18));
    let mut out = [0; 64];
    for (pixel, v) in out.iter_mut().zip(rows) {
        *pixel = (128 + v).clamp(0, 255) as u8
    }
    Some(out)
}
impl Plane {
    fn draw(&mut self, values: &[i16; 64], block: usize) -> Option<()> {
        let table = self.table.as_ref()?;
        let q = &table.wide;
        let start = (block / self.cols) * 64 * self.cols + block % self.cols * 8;
        let stride = self.cols * 8;
        let clip = |v: i64| (128 + v).clamp(0, 255) as u8;
        let rows = if values[1..].iter().fold(0, |any, &n| any | n) == 0 {
            [clip((i64::from(values[0]) * q[0] + 4) >> 3); 64]
        } else if let Some(rows) = quick_block(values, &table.quick) {
            rows
        } else {
            let cols: [_; 8] = std::array::from_fn(|x| {
                turn(
                    std::array::from_fn(|y| i64::from(values[y * 8 + x]) * q[y * 8 + x]),
                    11,
                )
            });
            let rows: [_; 8] = std::array::from_fn(|y| turn(cols.map(|col| col[y]), 18));
            std::array::from_fn(|i| clip(rows[i / 8][i % 8]))
        };
        let lines = self.samples[start..].chunks_mut(stride);
        for (line, row) in lines.zip(rows.as_chunks::<8>().0) {
            line[..8].copy_from_slice(row)
        }
        Some(())
    }
    fn line<'a>(
        &'a self,
        y: usize,
        across: usize,
        down: usize,
        sums: &mut Vec<u16>,
        out: &'a mut [u8],
    ) -> &'a [u8] {
        let stride = self.cols * 8;
        let row = |y: usize| &self.samples[y * stride..][..stride];
        let near = row(y / down);
        let smooth = across == 2 && down <= 2 && self.w > 2;
        if !smooth && (across > 1 || down != 2) {
            if across == 1 {
                return near;
            }
            for (pixels, &v) in out.chunks_mut(across).zip(near) {
                pixels.fill(v)
            }
            return out;
        }
        let near = &near[..self.w];
        sums.clear();
        sums.push(0);
        if down == 2 {
            let other = if y % 2 == 0 {
                (y / 2).saturating_sub(1)
            } else {
                (y / 2 + 1).min(self.height - 1)
            };
            let sum = |(&n, &o): (&u8, &u8)| 3 * u16::from(n) + u16::from(o);
            sums.extend(near.iter().zip(row(other)).map(sum))
        } else {
            sums.extend(near.iter().map(|&n| u16::from(n)))
        }
        sums[0] = sums[1];
        sums.push(sums[self.w]);
        if !smooth {
            let round = 1 + (y % 2) as u16;
            for (pixel, &v) in out.iter_mut().zip(&sums[1..]) {
                *pixel = ((v + round) >> 2) as u8
            }
            return out;
        }
        let (left, right, shift) = if down == 1 { (1, 2, 2) } else { (8, 7, 4) };
        let sides = sums.iter().zip(&sums[2..]);
        let pairs = out.as_chunks_mut::<2>().0.iter_mut();
        for ((pair, &v), (&before, &after)) in pairs.zip(&sums[1..]).zip(sides) {
            *pair = [
                ((3 * v + before + left) >> shift) as u8,
                ((3 * v + after + right) >> shift) as u8,
            ]
        }
        out
    }
}
fn colors(level: &[u8; 8], blue: &[u8; 8], red: &[u8; 8]) -> [[u8; 4]; 8] {
    let share = |v: i16, k: i16| i32::from(v) * i32::from(k);
    let rounded = |v: i32| ((v + 32768) >> 16) as i16;
    let clip = |v: i16| v.clamp(0, 255) as u16;
    let mut low = [0; 8];
    let mut high = [0; 8];
    for i in 0..8 {
        let v = i16::from(level[i]);
        let b = i16::from(blue[i]) - 128;
        let r = i16::from(red[i]) - 128;
        let green = v - r + rounded(share(r, 18734) - share(b, 22554));
        low[i] = clip(v + r + rounded(share(r, 26345))) | clip(green) << 8;
        high[i] = clip(v + 2 * b - rounded(share(b, 14942) - 1)) | 255 << 8;
    }
    let mut out = [[0; 4]; 8];
    for i in 0..8 {
        out[i] = (u32::from(low[i]) | u32::from(high[i]) << 16).to_le_bytes()
    }
    out
}
struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
    w: usize,
    h: usize,
    mh: usize,
    mv: usize,
    progressive: bool,
    planes: Vec<Plane>,
    interval: usize,
    tables: [Option<Table>; 4],
    codes: [[Option<Code<'a>>; 4]; 2],
    jfif: bool,
    adobe: Option<u8>,
}
impl<'a> Decoder<'a> {
    fn frame(&mut self, body: &[u8], limit: usize) -> Option<()> {
        if !self.planes.is_empty() || body.len() < 6 || body[0] != 8 {
            return None;
        }
        self.h = half(&body[1..])?;
        self.w = half(&body[3..])?;
        let count = body[5] as usize;
        if !(1..=16384).contains(&self.w)
            || !(1..=16384).contains(&self.h)
            || self.w * self.h > limit
            || !matches!(count, 1 | 3)
            || body.len() != 6 + 3 * count
        {
            return None;
        }
        for d in body[6..].chunks_exact(3) {
            let h = (d[1] >> 4) as usize;
            let v = (d[1] & 15) as usize;
            if !(1..=4).contains(&h)
                || !(1..=4).contains(&v)
                || d[2] >= 4
                || self.planes.iter().any(|p| p.name == d[0])
            {
                return None;
            }
            self.mh = self.mh.max(h);
            self.mv = self.mv.max(v);
            self.planes.push(Plane {
                name: d[0],
                h,
                v,
                table_id: d[2] as usize,
                table: None,
                w: 0,
                height: 0,
                cols: 0,
                rows: 0,
                precision: [255; 64],
                coeff: Vec::new(),
                samples: Vec::new(),
            });
        }
        let mut work = 0;
        for p in &mut self.planes {
            if self.mh % p.h != 0 || self.mv % p.v != 0 {
                return None;
            }
            p.w = (self.w * p.h).div_ceil(self.mh);
            p.height = (self.h * p.v).div_ceil(self.mv);
            p.cols = self.w.div_ceil(self.mh * 8) * p.h;
            p.rows = self.h.div_ceil(self.mv * 8) * p.v;
            work += p.w.div_ceil(8) * p.height.div_ceil(8)
        }
        if work > self.data.len().saturating_mul(8) {
            return None;
        }
        for p in &mut self.planes {
            if self.progressive {
                p.coeff.resize(p.cols * p.rows, [0; 64])
            } else {
                p.samples.resize(p.cols * p.rows * 64, 128)
            }
        }
        Some(())
    }
    fn scan(&mut self, body: &[u8]) -> Option<()> {
        let n = *body.first()? as usize;
        if n == 0 || n > self.planes.len() || body.len() != 4 + n * 2 {
            return None;
        }
        let tail = &body[1 + 2 * n..];
        let scan = if self.progressive {
            let first = tail[0] as usize;
            let last = tail[1] as usize;
            let high = tail[2] >> 4;
            let low = tail[2] & 15;
            if (first == 0 && last != 0)
                || (first != 0 && (n != 1 || last < first || last > 63))
                || low > 13
                || high != 0 && high != low + 1
            {
                return None;
            }
            Scan {
                first,
                last,
                high,
                low,
            }
        } else {
            Scan {
                first: 0,
                last: 63,
                high: 0,
                low: 0,
            }
        };
        let mut ids = Vec::with_capacity(n);
        for pair in body[1..1 + 2 * n].chunks_exact(2) {
            let i = self.planes.iter().position(|p| p.name == pair[0])?;
            let dc = (pair[1] >> 4) as usize;
            let ac = (pair[1] & 15) as usize;
            if dc >= 4 || ac >= 4 || ids.iter().any(|&(k, _, _)| k == i) {
                return None;
            }
            let p = &mut self.planes[i];
            if p.table.is_none() {
                p.table = Some(self.tables[p.table_id]?)
            }
            for v in &mut p.precision[scan.first..=scan.last] {
                if *v != if scan.high == 0 { 255 } else { scan.high } {
                    return None;
                }
                *v = scan.low
            }
            ids.push((i, dc, ac));
        }
        let p = &self.planes[ids[0].0];
        let cols = if n > 1 {
            self.w.div_ceil(self.mh * 8)
        } else {
            p.w.div_ceil(8)
        };
        let rows = if n > 1 {
            self.h.div_ceil(self.mv * 8)
        } else {
            p.height.div_ceil(8)
        };
        let mut reader = Reader::new(self.data, self.pos);
        let mut end = 0;
        let mut predictors = [0; 3];
        let mut restart = 0;
        let mut scratch = [0; 64];
        for unit in 0..cols * rows {
            if self.interval != 0 && unit > 0 && unit % self.interval == 0 {
                if marker(self.data, &mut reader.pos)? != 0xd0 + restart {
                    return None;
                }
                restart = (restart + 1) % 8;
                reader = Reader::new(self.data, reader.pos);
                end = 0;
                predictors.fill(0)
            }
            for &(k, dc, ac) in &ids {
                let p = &mut self.planes[k];
                let (h, v) = if n > 1 { (p.h, p.v) } else { (1, 1) };
                for y in 0..v {
                    for x in 0..h {
                        let block = (unit / cols * v + y) * p.cols + unit % cols * h + x;
                        let values = if self.progressive {
                            &mut p.coeff[block]
                        } else {
                            scratch = [0; 64];
                            &mut scratch
                        };
                        if scan.first == 0 {
                            if scan.high == 0 {
                                values[0] = reader
                                    .dc(self.codes[0][dc].as_ref()?, &mut predictors[k])?
                                    << scan.low
                            } else if reader.bits(1) == 1 {
                                values[0] |= 1 << scan.low
                            }
                        }
                        if scan.last != 0 {
                            let code = self.codes[1][ac].as_ref()?;
                            if scan.high == 0 {
                                reader.ac(code, scan, &mut end, values)?
                            } else {
                                reader.refine(code, scan, &mut end, values)?
                            }
                        }
                        if reader.available < reader.padding {
                            return None;
                        }
                        if !self.progressive {
                            p.draw(&scratch, block)?
                        }
                    }
                }
            }
        }
        self.pos = reader.pos;
        Some(())
    }
}
pub(super) fn decode(data: &[u8], options: Options) -> Option<Image> {
    let mut d = Decoder {
        data,
        pos: 2,
        w: 0,
        h: 0,
        mh: 1,
        mv: 1,
        progressive: false,
        planes: Vec::new(),
        interval: 0,
        tables: [None; 4],
        codes: Default::default(),
        jfif: false,
        adobe: None,
    };
    while let Some(tag) = marker(data, &mut d.pos) {
        if tag == 0xd9 {
            break;
        }
        if tag == 1 || (0xd0..=0xd7).contains(&tag) {
            continue;
        }
        let n = half(&data[d.pos..])?;
        let mut body = data.get(d.pos + 2..d.pos + n)?;
        d.pos += n;
        match tag {
            0xc0..=0xc2 => {
                d.progressive = tag == 0xc2;
                d.frame(body, options.source_pixels)?
            }
            0xc4 => {
                while let Some((&key, rest)) = body.split_first() {
                    let (counts, rest) = rest.split_at_checked(16)?;
                    let len = counts.iter().map(|&v| v as usize).sum();
                    let (symbols, tail) = rest.split_at_checked(len)?;
                    *d.codes
                        .get_mut((key >> 4) as usize)?
                        .get_mut((key & 15) as usize)? = Some(Code::new(counts, symbols)?);
                    body = tail;
                }
            }
            0xdb => {
                while let Some((&key, rest)) = body.split_first() {
                    let size = 1 + (key >> 4) as usize;
                    if size > 2 {
                        return None;
                    }
                    let (bytes, tail) = rest.split_at_checked(64 * size)?;
                    let mut wide = [0; 64];
                    for (entry, i) in bytes.chunks_exact(size).zip(ZIG) {
                        wide[i] = if size == 1 {
                            i64::from(entry[0])
                        } else {
                            half(entry)? as i64
                        }
                    }
                    let quick = wide.map(|v| v.min(32767) as i16);
                    *d.tables.get_mut((key & 15) as usize)? = Some(Table { wide, quick });
                    body = tail
                }
            }
            0xda => d.scan(body)?,
            0xdd if n == 4 => d.interval = half(body)?,
            0xe0 => d.jfif |= body.starts_with(b"JFIF\0"),
            0xee if body.len() >= 12 && body.starts_with(b"Adobe") => d.adobe = Some(body[11]),
            0xe1..=0xef | 0xfe => {}
            _ => return None,
        }
    }
    if d.planes.is_empty() || d.planes.iter().any(|p| p.precision[0] == 255) {
        return None;
    }
    if d.progressive {
        for p in &mut d.planes {
            p.samples.resize(p.cols * p.rows * 64, 0);
            for (i, values) in std::mem::take(&mut p.coeff).iter().enumerate() {
                p.draw(values, i)?
            }
        }
    }
    let rgb = !d.jfif
        && d.adobe
            .map_or_else(|| d.planes.iter().map(|p| p.name).eq(*b"RGB"), |v| v == 0);
    let mut sums = Vec::new();
    let mut lines = vec![vec![0; d.w.next_multiple_of(8)]; d.planes.len()];
    Some(Image::render(
        d.w,
        d.h,
        options.limits.texture_dimension,
        |y, row| {
            let mut read = d.planes.iter().zip(&mut lines).map(|(plane, out)| {
                let (across, down) = (d.mh / plane.h, d.mv / plane.v);
                plane.line(y, across, down, &mut sums, out)
            });
            let level = read.next().unwrap_or_default();
            let blue = read.next().unwrap_or(level);
            let red = read.next().unwrap_or(level);
            let pixels = row.as_chunks_mut::<4>().0;
            if d.planes.len() == 1 || rgb {
                for (((p, &r), &g), &b) in pixels.iter_mut().zip(level).zip(blue).zip(red) {
                    *p = [r, g, b, 255]
                }
                return;
            }
            let lines = level.as_chunks::<8>().0.iter();
            let lines = lines.zip(blue.as_chunks().0).zip(red.as_chunks().0);
            for (pixels, ((level, blue), red)) in pixels.chunks_mut(8).zip(lines) {
                pixels.copy_from_slice(&colors(level, blue, red)[..pixels.len()])
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURES: &[(&[u8], usize, usize, u32)] = &[
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/gray.jpg"),
            30,
            30,
            0x5918d56d,
        ),
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/half-color.jpg"),
            27,
            11,
            0x0076513a,
        ),
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/progressive.jpg"),
            33,
            15,
            0x705ee076,
        ),
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/restarts.jpg"),
            27,
            11,
            0x8165c12d,
        ),
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/progressive-restarts.jpg"),
            32,
            16,
            0xa2073186,
        ),
        (
            include_bytes!("../../../../Tests/Fixtures/gltf/jpeg/plain-r-g-b.jpg"),
            12,
            16,
            0xbbe8fda8,
        ),
    ];

    fn marker(data: &[u8], code: u8) -> usize {
        data.windows(2).position(|b| b == [0xff, code]).unwrap()
    }

    #[test]
    fn jpeg_reference_pixels_and_bounds() {
        for &(data, width, height, expected) in FIXTURES {
            let mut options = Options::from(loom_model_payload::Limits::UNTRUSTED);
            options.source_pixels = width * height;
            options.limits.texture_dimension = width.max(height);
            let image = decode(data, options).unwrap();
            assert_eq!((image.width, image.height), (width, height));
            assert_eq!(loom_wire_bytes::crc32(&image.pixels), expected);
            for limit in [1, 3, 7, 32, 64] {
                options.limits.texture_dimension = limit;
                let fitted = Image::render(width, height, limit, |y, row| {
                    row.copy_from_slice(&image.pixels[y * width * 4..(y + 1) * width * 4]);
                });
                let texture = super::super::decode(data, options, true).unwrap();
                assert_eq!(
                    (texture.width, texture.height),
                    (fitted.width, fitted.height)
                );
                assert_eq!(texture.pixels, fitted.pixels);
            }
            for n in 0..marker(data, 0xda) + 12 {
                assert!(decode(&data[..n], options).is_none());
            }
            let without_end = decode(&data[..data.len() - 2], options).unwrap();
            assert_eq!(image.pixels, without_end.pixels);
            options.source_pixels -= 1;
            assert!(decode(data, options).is_none());
            options.limits.texture_dimension = 1;
            assert!(decode(data, options).is_none());
        }
    }

    #[test]
    fn repeated_scans_and_unsupported_frames_are_refused() {
        let options = Options::from(loom_model_payload::Limits::UNTRUSTED);
        let gray = FIXTURES[0].0;
        let mut repeated = gray[..gray.len() - 2].to_vec();
        repeated.extend_from_slice(&gray[marker(gray, 0xda)..]);
        assert!(decode(&repeated, options).is_none());
        let mut large = gray.to_vec();
        let frame = marker(gray, 0xc0);
        large[frame + 5..frame + 9].copy_from_slice(&[0x20, 0, 0x20, 0]);
        assert!(decode(&large, options).is_none());
        let rgb = FIXTURES[1].0;
        let frame = marker(rgb, 0xc0);
        for (offset, byte) in [
            (1, 0xc3),
            (1, 0xc9),
            (4, 12),
            (9, 4),
            (11, 0),
            (11, 0x51),
            (11, 0x32),
        ] {
            let mut data = rgb.to_vec();
            data[frame + offset] = byte;
            assert!(
                decode(&data, options).is_none(),
                "offset {offset}, value {byte}"
            );
        }
    }

    fn wide(v: [i64; 8], shift: usize) -> [i64; 8] {
        let shared = (v[2] + v[6]) * 4433;
        let mix = (v[7] + v[3] + v[5] + v[1]) * 9633;
        let (even2, even3) = (shared - v[6] * 15137, shared + v[2] * 6270);
        let (even0, even1) = ((v[0] + v[4]) << 13, (v[0] - v[4]) << 13);
        let (z1, z2) = ((v[7] + v[1]) * -7373, (v[5] + v[3]) * -20995);
        let z3 = (v[7] + v[3]) * -16069 + mix;
        let z4 = (v[5] + v[1]) * -3196 + mix;
        let even = [even0 + even3, even1 + even2, even1 - even2, even0 - even3];
        let odd = [
            v[1] * 12299 + z1 + z4,
            v[3] * 25172 + z2 + z3,
            v[5] * 16819 + z2 + z4,
            v[7] * 2446 + z1 + z3,
        ];
        std::array::from_fn(|i| {
            let sum = if i < 4 {
                even[i] + odd[i]
            } else {
                even[7 - i] - odd[7 - i]
            };
            (sum + (1 << (shift - 1))) >> shift
        })
    }

    #[test]
    fn blocks_of_every_loudness_match_the_wide_transform() {
        let mut state = 88_172_645_463_325_252u64;
        let mut random = |loudest: i64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % (2 * loudest as u64 + 1)) as i64 - loudest
        };
        for loudest in [
            0,
            1,
            40,
            64,
            300,
            900,
            5_900,
            5_901,
            16_000,
            32_767,
            40_000,
            2_000_000,
            32_767 * 65_535,
        ] {
            for filled in [1, 2, 6, 64] {
                let step = (loudest as u64).div_ceil(32_767).max(1) as i64;
                let mut values = [0i16; 64];
                for index in 0..filled {
                    let place = if filled == 2 && index == 1 { 63 } else { index };
                    let value = if index == 0 {
                        -loudest
                    } else {
                        random(loudest)
                    };
                    values[place] = (value / step) as i16;
                }
                let mut plane = Plane {
                    name: 0,
                    h: 1,
                    v: 1,
                    table_id: 0,
                    table: Some(Table {
                        wide: [step; 64],
                        quick: [step.min(32_767) as i16; 64],
                    }),
                    w: 24,
                    height: 24,
                    cols: 3,
                    rows: 3,
                    precision: [255; 64],
                    coeff: Vec::new(),
                    samples: vec![7; 24 * 24],
                };
                plane.draw(&values, 4).unwrap();
                let full = values.map(|v| i64::from(v) * step);
                let columns: [_; 8] =
                    std::array::from_fn(|x| wide(std::array::from_fn(|y| full[y * 8 + x]), 11));
                let rows: [_; 8] =
                    std::array::from_fn(|y| wide(std::array::from_fn(|x| columns[x][y]), 18));
                for y in 0..24 {
                    for x in 0..24 {
                        let expected = if y / 8 == 1 && x / 8 == 1 {
                            (rows[y - 8][x - 8] + 128).clamp(0, 255)
                        } else {
                            7
                        };
                        assert_eq!(
                            i64::from(plane.samples[y * 24 + x]),
                            expected,
                            "{loudest} {filled} at {x}, {y}"
                        );
                    }
                }
            }
        }
    }

    fn single_sample(plane: &Plane, x: usize, y: usize, across: usize, down: usize) -> i32 {
        let (ix, iy) = (x / across, y / down);
        let toward = |odd: bool, i: usize, count: usize| {
            if odd {
                (i + 1).min(count - 1)
            } else {
                i.saturating_sub(1)
            }
        };
        let at = |x: usize, y: usize| i32::from(plane.samples[y * plane.cols * 8 + x]);
        let value = |x: usize| {
            if down == 2 {
                3 * at(x, iy) + at(x, toward(y % 2 == 1, iy, plane.height))
            } else {
                at(x, iy)
            }
        };
        if across == 2 && down <= 2 && plane.w > 2 {
            let odd = x % 2;
            let v = 3 * value(ix) + value(toward(odd == 1, ix, plane.w));
            if down == 1 {
                (v + 1 + odd as i32) >> 2
            } else {
                (v + 8 - odd as i32) >> 4
            }
        } else if across == 1 && down == 2 {
            (value(ix) + 1 + (y % 2) as i32) >> 2
        } else {
            at(ix, iy)
        }
    }

    #[test]
    fn whole_lines_match_single_samples() {
        let mut state = 7u32;
        let mut random = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            match state >> 28 {
                0..=3 => 0,
                4..=7 => 255,
                _ => (state >> 16) as u8,
            }
        };
        for (across, down) in (1..=4).flat_map(|a| (1..=4).map(move |d| (a, d))) {
            for (width, height) in [
                (1usize, 1usize),
                (2, 5),
                (3, 2),
                (5, 4),
                (7, 9),
                (16, 3),
                (45, 11),
            ] {
                let (w, rows) = (width.div_ceil(across), height.div_ceil(down));
                let (cols, high) = (width.div_ceil(across * 8), height.div_ceil(down * 8));
                let plane = Plane {
                    name: 0,
                    h: 1,
                    v: 1,
                    table_id: 0,
                    table: None,
                    w,
                    height: rows,
                    cols,
                    rows: high,
                    precision: [0; 64],
                    coeff: Vec::new(),
                    samples: (0..cols * high * 64).map(|_| random()).collect(),
                };
                let mut sums = Vec::new();
                let mut out = vec![0; width.next_multiple_of(8)];
                for y in 0..height {
                    let line = plane.line(y, across, down, &mut sums, &mut out);
                    assert!(line.len() >= width.next_multiple_of(8));
                    for (x, &v) in line[..width].iter().enumerate() {
                        let expected = single_sample(&plane, x, y, across, down);
                        assert_eq!(i32::from(v), expected, "{across} {down} at {x}, {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn eight_colors_match_the_plain_sum() {
        let rounded = |v: i32| (v + 32768) >> 16;
        for level in [0, 1, 77, 128, 200, 254, 255] {
            for blue in 0..=255u8 {
                let reds: Vec<u8> = (0..=255).collect();
                for red in reds.as_chunks::<8>().0 {
                    let pixels = colors(&[level; 8], &[blue; 8], red);
                    for (pixel, &red) in pixels.iter().zip(red) {
                        let v = i32::from(level);
                        let (b, r) = (i32::from(blue) - 128, i32::from(red) - 128);
                        let plain = [
                            v + r + rounded(r * 26345),
                            v - r + rounded(r * 18734 - b * 22554),
                            v + 2 * b - rounded(b * 14942 - 1),
                            255,
                        ];
                        assert_eq!(pixel.map(i32::from), plain.map(|v| v.clamp(0, 255)));
                    }
                }
            }
        }
    }

    #[test]
    fn bits_are_the_same_near_stuffed_bytes_and_ends() {
        for (length, dense) in (0..40).flat_map(|n| [(n, 2), (n, 5), (n, 90)]) {
            let mut data = Vec::new();
            for i in 0..length {
                if i * 7 % dense == dense - 1 {
                    data.extend([255, 0])
                } else {
                    data.push((i * 37 + 11) as u8)
                }
            }
            data.extend([255, 0xd9, 1, 2, 3, 4, 5, 6, 7, 8]);
            let end = data.len() - 10;
            let mut plain = Vec::new();
            let mut i = 0;
            while i < end {
                plain.extend((0..8).rev().map(|n| data[i] >> n & 1));
                i += 1 + usize::from(data[i] == 255)
            }
            let mut reader = Reader::new(&data, 0);
            let mut used = 0;
            for n in (1..=15).cycle().take(60) {
                let bit = |i: usize| usize::from(plain.get(i).copied().unwrap_or(0));
                let expected = (used..used + n).fold(0, |v, i| v << 1 | bit(i));
                assert_eq!(reader.bits(n), expected);
                used += n;
                assert_eq!(reader.available < reader.padding, used > plain.len());
                assert!(reader.pos <= end)
            }
        }
    }

    #[test]
    fn baseline_ac_matches_generic_ac_across_all_branches() {
        let mut counts = [0u8; 16];
        counts[0] = 1;
        counts[1] = 1;
        counts[2] = 1;
        counts[3] = 1;
        counts[10] = 3;
        counts[11] = 2;
        let symbols: [u8; 9] = [0x00, 0x01, 0xF0, 0x14, 0x0B, 0xF0, 0x00, 0x2F, 0xF9];
        let code = Code::new(&counts, &symbols).unwrap();
        let scan = Scan {
            first: 0,
            last: 63,
            high: 0,
            low: 0,
        };
        let push_bits = |seq: &[(u32, usize)]| {
            let mut out = Vec::new();
            let mut acc = 0u64;
            let mut n = 0usize;
            for &(val, bits) in seq {
                acc = (acc << bits) | u64::from(val);
                n += bits;
                while n >= 8 {
                    n -= 8;
                    let byte = (acc >> n) as u8;
                    out.push(byte);
                    if byte == 255 {
                        out.push(0);
                    }
                }
            }
            if n > 0 {
                let byte = (acc << (8 - n)) as u8;
                out.push(byte);
                if byte == 255 {
                    out.push(0);
                }
            }
            out
        };
        let long_coeff = 0b1111_0000_000u32;
        let long_zrl = 0b1111_0000_001u32;
        let long_eob = 0b1111_0000_010u32;
        let long_size15 = 0b1111_0000_0110u32;
        let long_over = 0b1111_0000_0111u32;
        let mut cases = vec![
            push_bits(&[(0b110, 3), (0b10, 2), (0b1, 1), (0b1110, 4), (0b0101, 4), (0b0, 1)]),
            push_bits(&[(long_zrl, 11), (long_coeff, 11), (0x3AA, 11), (long_eob, 11)]),
            push_bits(&[(long_size15, 12), (0x5A5A, 15), (0b0, 1)]),
            push_bits(&[(0b110, 3), (0b110, 3), (0b110, 3), (long_over, 12), (0x123, 9)]),
            push_bits(&[(0b110, 3), (0b110, 3), (0b110, 3), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4), (0b1110, 4), (0b0101, 4)]),
            push_bits(&[(0xFFFF, 16)]),
            vec![0xFF; 16],
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..300 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let len = (state % 40) as usize;
            let mut data = Vec::with_capacity(len + 4);
            for _ in 0..len {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let b = (state >> 24) as u8;
                data.push(b);
                if b == 255 {
                    data.push(0);
                }
            }
            cases.push(data);
        }
        let check = |data: &[u8], start_bits: usize| {
            let mut fast = Reader::new(data, 0);
            let mut slow = Reader::new(data, 0);
            if start_bits > 0 {
                let _ = fast.bits(start_bits);
                let _ = slow.bits(start_bits);
            }
            let (mut vf, mut vs) = ([0i16; 64], [0i16; 64]);
            let (mut ef, mut es) = (0usize, 0usize);
            let rf = fast.ac(&code, scan, &mut ef, &mut vf);
            let rs = slow.ac_generic(&code, scan, &mut es, &mut vs);
            assert_eq!(rf, rs);
            assert_eq!(vf, vs);
            assert_eq!(ef, es);
            assert_eq!(fast.pos, slow.pos);
            assert_eq!(fast.buffer, slow.buffer);
            assert_eq!(fast.available, slow.available);
            assert_eq!(fast.padding, slow.padding);
            (rf.is_some(), vf)
        };
        assert_eq!(check(&cases[0], 0).0, true);
        let (ok, vals) = check(&cases[1], 0);
        assert!(ok && vals[ZIG[17]] != 0);
        let (ok, vals) = check(&cases[2], 0);
        assert!(ok && vals[ZIG[3]] != 0);
        assert!(!check(&cases[3], 0).0);
        assert!(!check(&cases[4], 0).0);
        assert!(!check(&cases[5], 0).0);
        for data in &cases {
            for start_bits in [0usize, 1, 7] {
                let _ = check(data, start_bits);
            }
        }
    }
}
