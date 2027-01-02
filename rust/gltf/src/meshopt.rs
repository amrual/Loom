fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = data.split_at_checked(n)?;
    *data = rest;
    Some(head)
}
fn byte(data: &mut &[u8]) -> Option<u8> {
    let (&v, rest) = data.split_first()?;
    *data = rest;
    Some(v)
}
#[inline(always)]
fn number(data: &mut &[u8]) -> Option<u32> {
    let b = byte(data)?;
    if b < 128 {
        return Some(u32::from(b));
    }
    number_long(b, data)
}

#[cold]
fn number_long(first: u8, data: &mut &[u8]) -> Option<u32> {
    let mut result = u32::from(first & 127);
    for shift in [7, 14, 21, 28] {
        let b = byte(data)?;
        result |= u32::from(b & 127) << shift;
        if b < 128 {
            return Some(result);
        }
    }
    None
}
fn signed(n: u32) -> u32 {
    (n >> 1) ^ (n & 1).wrapping_neg()
}

#[derive(Default)]
struct Ring<T: Default + Copy> {
    values: [T; 16],
    count: usize,
}
impl<T: Default + Copy> Ring<T> {
    #[inline(always)]
    fn push(&mut self, v: T) {
        self.values[self.count & 15] = v;
        self.count += 1
    }
    #[inline(always)]
    fn get(&self, back: u8) -> Option<T> {
        let i = self.count.checked_sub(1 + back as usize)?;
        Some(self.values[i & 15])
    }
}
#[derive(Default)]
struct Triangles {
    edges: Ring<(u32, u32)>,
    vertices: Ring<u32>,
    next: u32,
    last: u32,
}
impl Triangles {
    #[inline(always)]
    fn corner(&mut self, kind: u8, data: &mut &[u8]) -> Option<u32> {
        match kind {
            0 => {
                let v = self.next;
                self.next = self.next.wrapping_add(1);
                Some(v)
            }
            15 => {
                self.last = self.last.wrapping_add(signed(number(data)?));
                Some(self.last)
            }
            _ => self.vertices.get(kind - 1),
        }
    }
    #[inline(always)]
    fn triangle(&mut self, code: u8, table: &[u8; 16], data: &mut &[u8]) -> Option<[u32; 3]> {
        if code < 240 {
            let (a, b) = self.edges.get(code >> 4)?;
            let kind = code & 15;
            let c = match kind {
                0 | 15 => self.corner(kind, data)?,
                13 | 14 => {
                    self.last = if kind == 13 {
                        self.last.wrapping_sub(1)
                    } else {
                        self.last.wrapping_add(1)
                    };
                    self.last
                }
                _ => self.vertices.get(kind)?,
            };
            if kind == 0 || kind >= 13 {
                self.vertices.push(c)
            }
            self.edges.push((c, b));
            self.edges.push((a, c));
            return Some([a, b, c]);
        }
        let pair = if code < 254 {
            table[(code & 15) as usize]
        } else {
            let b = byte(data)?;
            if b == 0 {
                self.next = 0
            }
            b
        };
        let a = self.corner(if code == 255 { 15 } else { 0 }, data)?;
        let b = self.corner(pair >> 4, data)?;
        let c = self.corner(pair & 15, data)?;
        self.edges.push((b, a));
        self.edges.push((c, b));
        self.edges.push((a, c));
        self.vertices.push(a);
        if matches!(pair >> 4, 0 | 15) {
            self.vertices.push(b)
        }
        if matches!(pair & 15, 0 | 15) {
            self.vertices.push(c)
        }
        Some([a, b, c])
    }
}
pub(super) fn decode(
    input: &[u8],
    mode: &str,
    filter: &str,
    count: usize,
    stride: usize,
) -> Option<Vec<u8>> {
    if mode == "ATTRIBUTES" {
        let group = (8192 / stride & !15).min(256);
        let min = 25 + count.div_ceil(group) * (stride / 4);
        let max = 321usize.checked_add((26 * stride).checked_mul(count.div_ceil(16))?)?;
        if !(min..=max).contains(&input.len()) {
            return None;
        }
        let mut out = attributes(input, count, stride, group)?;
        apply(&mut out, stride, filter);
        return Some(out);
    }
    let (&header, body) = input.split_first()?;
    let mut out = Vec::new();
    if mode == "TRIANGLES" {
        let n = count / 3;
        if header != 0xe1 || !(n + 16..=n.checked_mul(17)?.checked_add(16)?).contains(&body.len()) {
            return None;
        }
        let (body, table) = body.split_at(body.len() - 16);
        if table[14..] != [0, 0] || table.iter().any(|b| b >> 4 == 15 || b & 15 == 15) {
            return None;
        }
        let table: &[u8; 16] = table.try_into().ok()?;
        let (codes, mut data) = body.split_at_checked(n)?;
        let len = count.checked_mul(stride)?;
        out.try_reserve_exact(len).ok()?;
        let mut state = Triangles::default();
        match stride {
            2 => {
                out.resize(len, 0);
                for (&code, dst) in codes.iter().zip(out.as_chunks_mut::<6>().0) {
                    let [a, b, c] = state.triangle(code, table, &mut data)?;
                    let [a, b, c] = [
                        (a as u16).to_le_bytes(),
                        (b as u16).to_le_bytes(),
                        (c as u16).to_le_bytes(),
                    ];
                    *dst = [a[0], a[1], b[0], b[1], c[0], c[1]];
                }
            }
            4 => {
                out.resize(len, 0);
                for (&code, dst) in codes.iter().zip(out.as_chunks_mut::<12>().0) {
                    let [a, b, c] = state.triangle(code, table, &mut data)?;
                    let [a, b, c] = [a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes()];
                    *dst = [
                        a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3],
                    ];
                }
            }
            _ => {
                for &code in codes {
                    for index in state.triangle(code, table, &mut data)? {
                        out.extend_from_slice(&index.to_le_bytes()[..stride]);
                    }
                }
            }
        }
        if !data.is_empty() {
            return None;
        }
    } else {
        if header != 0xd1
            || !(count + 4..=count.checked_mul(5)?.checked_add(4)?).contains(&body.len())
        {
            return None;
        }
        let mut data = &body[..body.len() - 4];
        let mut bases = [0u32; 2];
        let len = count.checked_mul(stride)?;
        out.try_reserve_exact(len).ok()?;
        match stride {
            2 => {
                out.resize(len, 0);
                for dst in out.as_chunks_mut::<2>().0 {
                    let v = number(&mut data)?;
                    let base = &mut bases[(v & 1) as usize];
                    *base = base.wrapping_add(signed(v >> 1));
                    *dst = (*base as u16).to_le_bytes();
                }
            }
            4 => {
                out.resize(len, 0);
                for dst in out.as_chunks_mut::<4>().0 {
                    let v = number(&mut data)?;
                    let base = &mut bases[(v & 1) as usize];
                    *base = base.wrapping_add(signed(v >> 1));
                    *dst = base.to_le_bytes();
                }
            }
            _ => {
                for _ in 0..count {
                    let v = number(&mut data)?;
                    let base = &mut bases[(v & 1) as usize];
                    *base = base.wrapping_add(signed(v >> 1));
                    out.extend_from_slice(&base.to_le_bytes()[..stride]);
                }
            }
        }
        if !data.is_empty() {
            return None;
        }
    }
    Some(out)
}

#[inline(always)]
fn unpack_group_1(packed: &[u8; 2], data: &mut &[u8], group: &mut [u8; 16]) -> Option<()> {
    let [b0, b1] = *packed;
    if (b0 | b1) == 0 {
        *group = [0; 16];
        return Some(());
    }
    let esc_count = (b0.count_ones() + b1.count_ones()) as usize;
    let mut esc = take(data, esc_count)?.iter().copied();
    let (lo, hi) = group.split_at_mut(8);
    for (dst, byte) in [(lo, b0), (hi, b1)] {
        if byte == 0 {
            dst.fill(0);
        } else {
            for (j, slot) in dst.iter_mut().enumerate() {
                *slot = if (byte >> j) & 1 != 0 {
                    esc.next().unwrap_or(0)
                } else {
                    0
                };
            }
        }
    }
    Some(())
}

#[inline(always)]
fn unpack_group_2(packed: &[u8; 4], data: &mut &[u8], group: &mut [u8; 16]) -> Option<()> {
    let word = u32::from_le_bytes(*packed);
    let esc_mask = word & (word >> 1) & 0x5555_5555;
    if esc_mask == 0 {
        for (dst, &b) in group.as_chunks_mut::<4>().0.iter_mut().zip(packed) {
            *dst = [b >> 6, (b >> 4) & 3, (b >> 2) & 3, b & 3];
        }
        return Some(());
    }
    let mut esc = take(data, esc_mask.count_ones() as usize)?.iter().copied();
    for (dst, &b) in group.as_chunks_mut::<4>().0.iter_mut().zip(packed) {
        let codes = [b >> 6, (b >> 4) & 3, (b >> 2) & 3, b & 3];
        *dst = codes.map(|c| if c == 3 { esc.next().unwrap_or(0) } else { c });
    }
    Some(())
}

#[inline(always)]
fn unpack_group_4(packed: &[u8; 8], data: &mut &[u8], group: &mut [u8; 16]) -> Option<()> {
    let word = u64::from_le_bytes(*packed);
    let t = word & (word >> 1);
    let esc_mask = t & (t >> 2) & 0x1111_1111_1111_1111;
    if esc_mask == 0 {
        for (dst, &b) in group.as_chunks_mut::<2>().0.iter_mut().zip(packed) {
            *dst = [b >> 4, b & 15];
        }
        return Some(());
    }
    let mut esc = take(data, esc_mask.count_ones() as usize)?.iter().copied();
    for (dst, &b) in group.as_chunks_mut::<2>().0.iter_mut().zip(packed) {
        let hi = b >> 4;
        let lo = b & 15;
        *dst = [
            if hi == 15 { esc.next().unwrap_or(0) } else { hi },
            if lo == 15 { esc.next().unwrap_or(0) } else { lo },
        ];
    }
    Some(())
}

fn plane(data: &mut &[u8], out: &mut [u8; 256], n: usize, kind: u8) -> Option<()> {
    let sizes = match kind {
        0 => [0, 1, 2, 4],
        1 => [1, 2, 4, 8],
        2 => {
            out[..n].fill(0);
            return Some(());
        }
        3 => {
            out[..n].copy_from_slice(take(data, n)?);
            return Some(());
        }
        _ => [0, 2, 4, 8],
    };
    let groups = n.div_ceil(16);
    let header = take(data, groups.div_ceil(4))?;
    let out_groups = &mut out.as_chunks_mut::<16>().0[..groups];
    for (i, group) in out_groups.iter_mut().enumerate() {
        let bits = sizes[((header[i >> 2] >> ((i & 3) * 2)) & 3) as usize];
        match bits {
            0 => *group = [0; 16],
            1 => {
                let packed = take(data, 2)?.first_chunk::<2>()?;
                unpack_group_1(packed, data, group)?;
            }
            2 => {
                let packed = take(data, 4)?.first_chunk::<4>()?;
                unpack_group_2(packed, data, group)?;
            }
            4 => {
                let packed = take(data, 8)?.first_chunk::<8>()?;
                unpack_group_4(packed, data, group)?;
            }
            _ => {
                let packed = take(data, 16)?;
                group.copy_from_slice(packed);
            }
        }
    }
    Some(())
}
#[inline(always)]
fn scatter_channel(
    chunk: &mut [u8],
    stride: usize,
    off: usize,
    p0: &[u8],
    p1: &[u8],
    p2: &[u8],
    p3: &[u8],
    mode: u8,
    mut prev: u32,
) -> Option<u32> {
    let n = chunk.len() / stride;
    let p0 = p0.get(..n)?;
    let p1 = p1.get(..n)?;
    let p2 = p2.get(..n)?;
    let p3 = p3.get(..n)?;
    if off + 4 > stride {
        return None;
    }
    let rows = chunk.chunks_exact_mut(stride);
    match mode {
        0 => {
            for (i, row) in rows.enumerate() {
                let delta = u32::from_le_bytes([p0[i], p1[i], p2[i], p3[i]]);
                let change = ((delta >> 1) & 0x7f7f_7f7f) ^ ((delta & 0x0101_0101) * 255);
                prev = ((prev & 0x7f7f_7f7f) + (change & 0x7f7f_7f7f))
                    ^ ((prev ^ change) & 0x8080_8080);
                row[off..off + 4].copy_from_slice(&prev.to_le_bytes());
            }
        }
        1 => {
            for (i, row) in rows.enumerate() {
                let delta = u32::from_le_bytes([p0[i], p1[i], p2[i], p3[i]]);
                let change = ((delta >> 1) & 0x7fff_7fff) ^ ((delta & 0x0001_0001) * 65535);
                prev = ((prev & 0x7fff_7fff) + (change & 0x7fff_7fff))
                    ^ ((prev ^ change) & 0x8000_8000);
                row[off..off + 4].copy_from_slice(&prev.to_le_bytes());
            }
        }
        _ => {
            let rot = u32::from(mode >> 4);
            for (i, row) in rows.enumerate() {
                let delta = u32::from_le_bytes([p0[i], p1[i], p2[i], p3[i]]);
                prev ^= delta.rotate_right(rot);
                row[off..off + 4].copy_from_slice(&prev.to_le_bytes());
            }
        }
    }
    Some(prev)
}

fn attributes(input: &[u8], count: usize, stride: usize, group: usize) -> Option<Vec<u8>> {
    let controls = match input.first()? {
        0xa0 => false,
        0xa1 => true,
        _ => return None,
    };
    let channels = stride / 4;
    let tail_size = if controls { stride + channels } else { stride };
    let end = input
        .len()
        .checked_sub(tail_size.max(if controls { 24 } else { 32 }))?;
    let mut data = input.get(1..end)?;
    let (last, modes) = input[input.len() - tail_size..].split_at(stride);
    if modes.iter().any(|m| *m >= 2 && m & 15 != 2) {
        return None;
    }
    let mut previous = [0u32; 64];
    for (v, b) in previous.iter_mut().zip(last.as_chunks::<4>().0) {
        *v = u32::from_le_bytes(*b)
    }
    let mut planes = [[0u8; 256]; 4];
    let mut out = Vec::new();
    let len = count.checked_mul(stride)?;
    out.try_reserve_exact(len).ok()?;
    out.resize(len, 0);
    for chunk in out.chunks_mut(group * stride) {
        let n = chunk.len() / stride;
        let kinds = take(&mut data, if controls { channels } else { 0 })?;
        for channel in 0..channels {
            let mode = modes.get(channel).copied().unwrap_or(0);
            let kind_byte = if controls { kinds[channel] } else { 0 };
            let prev = previous[channel];
            let off = channel * 4;
            if controls && kind_byte == 0xaa {
                let bytes = prev.to_le_bytes();
                for row in chunk.chunks_exact_mut(stride) {
                    row[off..off + 4].copy_from_slice(&bytes);
                }
                continue;
            }
            if controls && kind_byte == 0xff {
                let raw = take(&mut data, n * 4)?;
                let (p0, rest) = raw.split_at(n);
                let (p1, rest) = rest.split_at(n);
                let (p2, p3) = rest.split_at(n);
                previous[channel] =
                    scatter_channel(chunk, stride, off, p0, p1, p2, p3, mode, prev)?;
                continue;
            }
            for (i, p) in planes.iter_mut().enumerate() {
                let kind = if controls {
                    (kind_byte >> (i * 2)) & 3
                } else {
                    4
                };
                plane(&mut data, p, n, kind)?
            }
            let [p0, p1, p2, p3] = &planes;
            previous[channel] = scatter_channel(chunk, stride, off, p0, p1, p2, p3, mode, prev)?;
        }
    }
    data.is_empty().then_some(out)
}
fn nearest(x: f32) -> i32 {
    (x + 12_582_912.0 - 12_582_912.0) as i32
}
const COLOR8_SCALE: [f32; 8] = [
    255.0 / 1.0,
    255.0 / 3.0,
    255.0 / 7.0,
    255.0 / 15.0,
    255.0 / 31.0,
    255.0 / 63.0,
    255.0 / 127.0,
    255.0 / 255.0,
];

const COLOR16_SCALE: [f32; 16] = [
    65535.0 / 1.0,
    65535.0 / 3.0,
    65535.0 / 7.0,
    65535.0 / 15.0,
    65535.0 / 31.0,
    65535.0 / 63.0,
    65535.0 / 127.0,
    65535.0 / 255.0,
    65535.0 / 511.0,
    65535.0 / 1023.0,
    65535.0 / 2047.0,
    65535.0 / 4095.0,
    65535.0 / 8191.0,
    65535.0 / 16383.0,
    65535.0 / 32767.0,
    65535.0 / 65535.0,
];

#[inline(always)]
fn filter_octahedral([a, b, c, d]: [i32; 4], max_signed: f32) -> [i32; 4] {
    let mut x = a as f32;
    let mut y = b as f32;
    let z = c as f32 - x.abs() - y.abs();
    let fold = z.min(0.0);
    x += if x < 0.0 { -fold } else { fold };
    y += if y < 0.0 { -fold } else { fold };
    let length = (y * y + z * z + x * x).sqrt();
    let scale = if length > 0.0 { max_signed / length } else { 0.0 };
    [nearest(x * scale), nearest(y * scale), nearest(z * scale), d]
}

#[inline(always)]
fn filter_quaternion([a, b, c, d]: [i32; 4], base: f32) -> [i32; 4] {
    let one = (d | 3) as f32;
    let [x, y, z] = [a as f32, b as f32, c as f32];
    let scale = base / one;
    let w = (2.0 * one * one - (y * y + z * z + x * x)).max(0.0).sqrt();
    let [rx, ry, rz, rw] = [
        nearest(x * scale),
        nearest(y * scale),
        nearest(z * scale),
        nearest(w * scale),
    ];
    match (d + 1) & 3 {
        1 => [rw, rx, ry, rz],
        2 => [rz, rw, rx, ry],
        3 => [ry, rz, rw, rx],
        _ => [rx, ry, rz, rw],
    }
}

#[inline(always)]
fn filter_color8(row: &[u8; 4]) -> [u8; 4] {
    let alpha = row[3];
    if alpha == 0 {
        return [0; 4];
    }
    let luma = i32::from(row[0]);
    let b = i32::from(row[1] as i8);
    let c = i32::from(row[2] as i8);
    if alpha >= 128 {
        let opacity = alpha & 127;
        return [
            (luma + b - c).clamp(0, 255) as u8,
            (luma + c).clamp(0, 255) as u8,
            (luma - b - c).clamp(0, 255) as u8,
            (opacity << 1) | (opacity & 1),
        ];
    }
    let idx = (7 - alpha.leading_zeros()) as usize;
    let ones = (1u32 << (idx + 1)) - 1;
    let opacity = u32::from(alpha) & (ones >> 1);
    let scale = COLOR8_SCALE[idx];
    [
        nearest(((luma + b - c) as f32 * scale).clamp(0.0, 255.0)) as u8,
        nearest(((luma + c) as f32 * scale).clamp(0.0, 255.0)) as u8,
        nearest(((luma - b - c) as f32 * scale).clamp(0.0, 255.0)) as u8,
        nearest((((opacity << 1) | (opacity & 1)) as f32 * scale).clamp(0.0, 255.0)) as u8,
    ]
}

#[inline(always)]
fn filter_color16([a, b, c, d]: [i32; 4]) -> [i32; 4] {
    let alpha = d & 65535;
    if alpha == 0 {
        return [0; 4];
    }
    let luma = a & 65535;
    if alpha >= 32768 {
        let opacity = alpha & 32767;
        return [
            (luma + b - c).clamp(0, 65535),
            (luma + c).clamp(0, 65535),
            (luma - b - c).clamp(0, 65535),
            (opacity << 1) | (opacity & 1),
        ];
    }
    let idx = (15 - (alpha as u16).leading_zeros()) as usize;
    let ones = ((1u32 << (idx + 1)) - 1) as i32;
    let opacity = alpha & (ones >> 1);
    let scale = COLOR16_SCALE[idx];
    [
        nearest(((luma + b - c) as f32 * scale).clamp(0.0, 65535.0)),
        nearest(((luma + c) as f32 * scale).clamp(0.0, 65535.0)),
        nearest(((luma - b - c) as f32 * scale).clamp(0.0, 65535.0)),
        nearest((((opacity << 1) | (opacity & 1)) as f32 * scale).clamp(0.0, 65535.0)),
    ]
}

#[inline(always)]
fn read_i8x4(row: &[u8; 4]) -> [i32; 4] {
    [
        i32::from(row[0] as i8),
        i32::from(row[1] as i8),
        i32::from(row[2] as i8),
        i32::from(row[3] as i8),
    ]
}

#[inline(always)]
fn read_i16x4(row: &[u8; 8]) -> [i32; 4] {
    [
        i32::from(i16::from_le_bytes([row[0], row[1]])),
        i32::from(i16::from_le_bytes([row[2], row[3]])),
        i32::from(i16::from_le_bytes([row[4], row[5]])),
        i32::from(i16::from_le_bytes([row[6], row[7]])),
    ]
}

#[inline(always)]
fn write_i16x4(row: &mut [u8; 8], p: [i32; 4]) {
    let a = (p[0] as i16).to_le_bytes();
    let b = (p[1] as i16).to_le_bytes();
    let c = (p[2] as i16).to_le_bytes();
    let d = (p[3] as i16).to_le_bytes();
    *row = [a[0], a[1], b[0], b[1], c[0], c[1], d[0], d[1]];
}

fn apply(out: &mut [u8], stride: usize, filter: &str) {
    match filter {
        "NONE" => {}
        "EXPONENTIAL" => {
            for bytes in out.as_chunks_mut::<4>().0 {
                let word = i32::from_le_bytes(*bytes);
                let exponent = word >> 24;
                let mantissa = (word << 8) >> 8;
                let power = if exponent >= -126 {
                    ((exponent + 127) as u32) << 23
                } else {
                    1u32 << (149 + exponent)
                };
                *bytes = (f32::from_bits(power) * mantissa as f32).to_le_bytes()
            }
        }
        "OCTAHEDRAL" if stride == 4 => {
            for row in out.as_chunks_mut::<4>().0 {
                let p = filter_octahedral(read_i8x4(row), 127.0);
                *row = [p[0] as u8, p[1] as u8, p[2] as u8, p[3] as u8];
            }
        }
        "OCTAHEDRAL" => {
            for row in out.as_chunks_mut::<8>().0 {
                write_i16x4(row, filter_octahedral(read_i16x4(row), 32767.0));
            }
        }
        "QUATERNION" => {
            let base = (32767.0 * 0.5f64.sqrt()) as f32;
            for row in out.as_chunks_mut::<8>().0 {
                write_i16x4(row, filter_quaternion(read_i16x4(row), base));
            }
        }
        _ if stride == 4 => {
            for row in out.as_chunks_mut::<4>().0 {
                *row = filter_color8(row);
            }
        }
        _ => {
            for row in out.as_chunks_mut::<8>().0 {
                write_i16x4(row, filter_color16(read_i16x4(row)));
            }
        }
    }
}
