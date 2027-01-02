use crate::{
    Error, Limits, Payload, Sound,
    sound::{Reader, place},
    track::cores,
};
use std::ops::Range;

use crate::bits::Bits;

fn metadata(input: &[u8]) -> Result<(&[u8; 34], &[u8]), Error> {
    let mut input = crate::after_id3(input)
        .strip_prefix(b"fLaC")
        .ok_or(Error::BadMagic)?;
    let mut stream = None;
    loop {
        let (head, rest) = input.split_first_chunk::<4>().ok_or(Error::Truncated)?;
        let kind = head[0] & 127;
        if kind == 127 || (kind == 0) != stream.is_none() {
            return Err(Error::BadFormat);
        }
        let size = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        let (body, rest) = rest.split_at_checked(size).ok_or(Error::Truncated)?;
        if kind == 0 {
            stream = Some(body);
        }
        if head[0] & 128 != 0 {
            return Ok((
                stream
                    .ok_or(Error::BadFormat)?
                    .try_into()
                    .map_err(|_| Error::BadFormat)?,
                rest,
            ));
        }
        input = rest;
    }
}

const RATES: [u32; 11] = [
    88200, 176400, 192000, 8000, 16000, 22050, 24000, 32000, 44100, 48000, 96000,
];
const DEPTHS: [u32; 8] = [0, 8, 12, 0, 16, 20, 24, 32];

fn header_crc(bytes: &[u8]) -> u8 {
    let mut value = 0u8;
    for byte in bytes {
        value ^= byte;
        for _ in 0..8 {
            value = (value << 1) ^ if value & 128 != 0 { 7 } else { 0 };
        }
    }
    value
}

const FRAME_CRC: [[u16; 256]; 8] = {
    let mut table = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut value = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            value = (value << 1) ^ if value & 0x8000 != 0 { 0x8005 } else { 0 };
            bit += 1;
        }
        table[0][i] = value;
        i += 1;
    }
    let mut stage = 1;
    while stage < 8 {
        let mut i = 0;
        while i < 256 {
            let old = table[stage - 1][i];
            table[stage][i] = (old << 8) ^ table[0][(old >> 8) as usize];
            i += 1;
        }
        stage += 1;
    }
    table
};

#[derive(Clone, Copy)]
struct Header {
    number: u64,
    by_sample: bool,
    count: usize,
    layout: usize,
}

impl Header {
    fn parse(
        bits: &mut Bits<'_>,
        rate: u32,
        channels: usize,
        depth: u32,
        max_block: usize,
    ) -> Result<Self, Error> {
        bits.require(48)?;
        if bits.read(15) != 0x7ffc {
            return Err(Error::BadFormat);
        }
        let by_sample = bits.read(1) != 0;
        let size = bits.read(4);
        let speed = bits.read(4) as usize;
        let layout = bits.read(4) as usize;
        let width = bits.read(3) as usize;
        if bits.read(1) != 0 {
            return Err(Error::BadFormat);
        }
        let first = bits.read(8) as u8;
        if first & 0xc0 == 0x80 || first == 255 {
            return Err(Error::BadFormat);
        }
        let more = first.leading_ones().saturating_sub(1);
        let mut number = u64::from(if more == 0 {
            first
        } else {
            first & (63 >> more)
        });
        for _ in 0..more {
            if bits.read(2) != 2 {
                return Err(Error::BadFormat);
            }
            number = number << 6 | bits.read(6);
        }
        let count = match size {
            0 => return Err(Error::BadFormat),
            1 => 192,
            2..=5 => 144 << size,
            6 => bits.read(8) as usize + 1,
            7 => bits.read(16) as usize + 1,
            _ => 1 << size,
        };
        let found = match speed {
            0 => rate,
            12 => bits.read(8) as u32 * 1000,
            13 => bits.read(16) as u32,
            14 => bits.read(16) as u32 * 10,
            15 => return Err(Error::BadFormat),
            _ => RATES[speed - 1],
        };
        bits.require(8)?;
        let crc = header_crc(&bits.bytes[..bits.position / 8]);
        if u64::from(crc) != bits.read(8)
            || found != rate
            || (width != 0 && DEPTHS[width] != depth)
            || (if layout < 8 { layout + 1 } else { 2 }) != channels
            || layout > 10
            || count > max_block
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            number,
            by_sample,
            count,
            layout,
        })
    }

    fn follows(&self, previous: &Self) -> bool {
        self.number
            .checked_sub(previous.number)
            .is_some_and(|step| step == previous.count as u64 || (step == 1 && !previous.by_sample))
    }
}

fn residuals(bits: &mut Bits<'_>, output: &mut [i32], order: usize) -> Result<(), Error> {
    let method = bits.read(2) as u32;
    let parts = 1usize << bits.read(4);
    let length = output.len() / parts;
    if method > 1 || output.len() % parts != 0 || length < order {
        return Err(Error::BadFormat);
    }
    let width = 4 + method;
    let escape = (1 << width) - 1;
    let mut start = order;
    for part in 1..=parts {
        let end = part * length;
        let parameter = bits.read(width) as u32;
        if parameter == escape {
            let width = bits.read(5) as u32;
            bits.require((end - start) * width as usize)?;
            for sample in &mut output[start..end] {
                *sample = bits.signed(width);
            }
        } else {
            let mut overflow = false;
            let mask = (1u64 << parameter) - 1;
            let mut samples = &mut output[start..end];
            while !samples.is_empty() {
                let mut word = bits.window();
                let mut left = 56u32;
                if bits.require(56).is_ok() {
                    while !samples.is_empty() {
                        let leading = word.leading_zeros();
                        let consumed = leading + 1 + parameter;
                        if consumed > left {
                            break;
                        }
                        let remainder = (word >> (64 - consumed)) & mask;
                        let folded = (u64::from(leading) << parameter) | remainder;
                        overflow |= folded > u64::from(u32::MAX);
                        samples[0] = (folded >> 1) as i32 ^ -(folded as i32 & 1);
                        word <<= consumed;
                        left -= consumed;
                        samples = &mut samples[1..];
                    }
                }
                if left < 56 {
                    bits.skip((56 - left) as usize);
                } else {
                    let zeros = bits.zeros()? as u64;
                    let folded = (zeros << parameter) | bits.read(parameter);
                    overflow |= zeros > u64::from(u32::MAX >> parameter);
                    samples[0] = (folded >> 1) as i32 ^ -(folded as i32 & 1);
                    samples = &mut samples[1..];
                }
            }
            if overflow {
                return Err(Error::BadFormat);
            }
            bits.require(0)?;
        }
        start = end;
    }
    Ok(())
}

fn restore_fixed(output: &mut [i32], order: usize) {
    match order {
        1 => {
            let mut level = output[0];
            for sample in &mut output[1..] {
                level = level.wrapping_add(*sample);
                *sample = level;
            }
        }
        2 => {
            let mut level = output[1];
            let mut first = output[1].wrapping_sub(output[0]);
            for sample in &mut output[2..] {
                first = first.wrapping_add(*sample);
                level = level.wrapping_add(first);
                *sample = level;
            }
        }
        3 => {
            let mut level = output[2];
            let mut first = output[2].wrapping_sub(output[1]);
            let mut second = output[2]
                .wrapping_sub(output[1])
                .wrapping_sub(output[1].wrapping_sub(output[0]));
            for sample in &mut output[3..] {
                second = second.wrapping_add(*sample);
                first = first.wrapping_add(second);
                level = level.wrapping_add(first);
                *sample = level;
            }
        }
        4 => {
            let mut level = output[3];
            let mut first = output[3].wrapping_sub(output[2]);
            let mut second = output[3]
                .wrapping_sub(output[2])
                .wrapping_sub(output[2].wrapping_sub(output[1]));
            let mut third = output[3]
                .wrapping_sub(output[2])
                .wrapping_sub(output[2].wrapping_sub(output[1]))
                .wrapping_sub(
                    output[2]
                        .wrapping_sub(output[1])
                        .wrapping_sub(output[1].wrapping_sub(output[0])),
                );
            for sample in &mut output[4..] {
                third = third.wrapping_add(*sample);
                second = second.wrapping_add(third);
                first = first.wrapping_add(second);
                level = level.wrapping_add(first);
                *sample = level;
            }
        }
        _ => {}
    }
}

fn predict(output: &mut [i32], taps: &[i32], shift: u32, narrow: bool) {
    match taps.len() {
        1 => predict_block::<1>(output, taps, shift, narrow),
        2..=4 => predict_block::<4>(output, taps, shift, narrow),
        5..=8 => predict_eight(output, taps, shift, narrow),
        9..=12 => predict_block::<12>(output, taps, shift, narrow),
        13..=16 => predict_block::<16>(output, taps, shift, narrow),
        _ => predict_block::<32>(output, taps, shift, narrow),
    }
}

fn predict_eight(output: &mut [i32], taps: &[i32], shift: u32, narrow: bool) {
    let mut history = [0i32; 8];
    let mut weights = [0i32; 8];
    let (initial, remaining) = output.split_at_mut(taps.len());
    history[8 - taps.len()..].copy_from_slice(initial);
    weights[8 - taps.len()..].copy_from_slice(taps);
    let weights = weights.map(i64::from);
    let (blocks, tail) = remaining.as_chunks_mut::<8>();
    for block in blocks {
        for i in 0..8 {
            let product = |k: usize| i64::from(history[(i + k) & 7]) * weights[k];
            let sum = (0..8).map(product).sum::<i64>();
            let prediction = if narrow {
                (sum as i32) >> shift
            } else {
                (sum >> shift) as i32
            };
            history[i] = block[i].wrapping_add(prediction);
        }
        *block = history;
    }
    for x in tail {
        let sum = history
            .iter()
            .zip(weights)
            .map(|(&v, w)| i64::from(v) * w)
            .sum::<i64>();
        *x = x.wrapping_add(if narrow {
            (sum as i32) >> shift
        } else {
            (sum >> shift) as i32
        });
        history.copy_within(1.., 0);
        history[7] = *x;
    }
}

fn predict_block<const N: usize>(output: &mut [i32], taps: &[i32], shift: u32, narrow: bool) {
    let order = taps.len();
    if order == 1 {
        let w = taps[0];
        if narrow {
            let mut prev = output[0];
            for sample in &mut output[1..] {
                prev = sample.wrapping_add(prev.wrapping_mul(w) >> shift);
                *sample = prev;
            }
        } else {
            let w = i64::from(w);
            let mut prev = output[0];
            for sample in &mut output[1..] {
                prev = sample.wrapping_add(((i64::from(prev) * w) >> shift) as i32);
                *sample = prev;
            }
        }
        return;
    }
    let mut weights = [0i32; N];
    weights[N - order..].copy_from_slice(taps);
    let mut pos = order;
    if narrow {
        while pos < N && pos < output.len() {
            let mut sum = 0i32;
            for k in 0..order {
                sum = sum.wrapping_add(output[pos - order + k].wrapping_mul(taps[k]));
            }
            output[pos] = output[pos].wrapping_add(sum >> shift);
            pos += 1;
        }
        while pos < output.len() {
            let Some(past) = output[pos - N..pos].first_chunk::<N>() else {
                break;
            };
            let (mut s0, mut s1, mut s2, mut s3) = (0i32, 0i32, 0i32, 0i32);
            for (p, w) in past.as_chunks::<4>().0.iter().zip(weights.as_chunks::<4>().0) {
                s0 = s0.wrapping_add(p[0].wrapping_mul(w[0]));
                s1 = s1.wrapping_add(p[1].wrapping_mul(w[1]));
                s2 = s2.wrapping_add(p[2].wrapping_mul(w[2]));
                s3 = s3.wrapping_add(p[3].wrapping_mul(w[3]));
            }
            let sum = s0.wrapping_add(s1).wrapping_add(s2.wrapping_add(s3));
            output[pos] = output[pos].wrapping_add(sum >> shift);
            pos += 1;
        }
    } else {
        let weights = weights.map(i64::from);
        while pos < N && pos < output.len() {
            let mut sum = 0i64;
            for k in 0..order {
                sum = sum.wrapping_add(i64::from(output[pos - order + k]) * i64::from(taps[k]));
            }
            output[pos] = output[pos].wrapping_add((sum >> shift) as i32);
            pos += 1;
        }
        while pos < output.len() {
            let Some(past) = output[pos - N..pos].first_chunk::<N>() else {
                break;
            };
            let (mut s0, mut s1, mut s2, mut s3) = (0i64, 0i64, 0i64, 0i64);
            for (p, w) in past.as_chunks::<4>().0.iter().zip(weights.as_chunks::<4>().0) {
                s0 = s0.wrapping_add(i64::from(p[0]) * w[0]);
                s1 = s1.wrapping_add(i64::from(p[1]) * w[1]);
                s2 = s2.wrapping_add(i64::from(p[2]) * w[2]);
                s3 = s3.wrapping_add(i64::from(p[3]) * w[3]);
            }
            let sum = s0.wrapping_add(s1).wrapping_add(s2.wrapping_add(s3));
            output[pos] = output[pos].wrapping_add((sum >> shift) as i32);
            pos += 1;
        }
    }
}

fn channel(bits: &mut Bits<'_>, output: &mut [i32], full_depth: u32) -> Result<(), Error> {
    if bits.read(1) != 0 {
        return Err(Error::BadFormat);
    }
    let kind = bits.read(6) as usize;
    let wasted = if bits.read(1) == 1 {
        bits.zeros()? + 1
    } else {
        0
    };
    if wasted >= full_depth as usize {
        return Err(Error::BadFormat);
    }
    let depth = full_depth - wasted as u32;
    match kind {
        0 => output.fill(bits.signed(depth)),
        1 => {
            bits.require(output.len() * depth as usize)?;
            if bits.position % 8 == 0 && matches!(depth, 8 | 16 | 24) {
                let start = bits.position / 8;
                let byte_count = output.len() * depth as usize / 8;
                let bytes = &bits.bytes[start..start + byte_count];
                match depth {
                    8 => {
                        for (sample, &word) in output.iter_mut().zip(bytes) {
                            *sample = i32::from(word as i8);
                        }
                    }
                    16 => {
                        for (sample, &word) in output.iter_mut().zip(bytes.as_chunks::<2>().0) {
                            *sample = i32::from(i16::from_be_bytes(word));
                        }
                    }
                    _ => {
                        for (sample, &[a, b, c]) in output.iter_mut().zip(bytes.as_chunks::<3>().0)
                        {
                            *sample = i32::from_be_bytes([a, b, c, 0]) >> 8;
                        }
                    }
                }
                bits.skip(byte_count * 8);
            } else {
                for sample in output.iter_mut() {
                    *sample = bits.signed(depth);
                }
            }
        }
        8..=12 | 32..=63 => {
            let order = if kind < 32 { kind - 8 } else { kind - 31 };
            if order > output.len() {
                return Err(Error::BadFormat);
            }
            for sample in &mut output[..order] {
                *sample = bits.signed(depth);
            }
            let mut taps = [0i32; 32];
            if kind < 32 {
                residuals(bits, output, order)?;
                restore_fixed(output, order);
            } else {
                let precision = bits.read(4) as u32 + 1;
                let shift = bits.signed(5);
                if precision == 16 || shift < 0 {
                    return Err(Error::BadFormat);
                }
                for tap in taps[..order].iter_mut().rev() {
                    *tap = bits.signed(precision);
                }
                let narrow = depth + precision + order.ilog2() <= 32;
                let shift = shift as u32;
                residuals(bits, output, order)?;
                predict(output, &taps[..order], shift, narrow);
            }
        }
        _ => return Err(Error::BadFormat),
    }
    bits.require(0)?;
    if wasted > 0 {
        for sample in output {
            *sample <<= wasted;
        }
    }
    Ok(())
}

fn is_tail(bytes: &[u8]) -> bool {
    bytes.starts_with(b"APETAGEX")
        || bytes.len() == 128 && bytes.starts_with(b"TAG")
        || bytes.iter().all(|b| *b == 0)
}

struct Part {
    first: Header,
    last: Header,
    left: usize,
}

struct Stream {
    rate: u32,
    channels: usize,
    depth: u32,
    block: usize,
    total: usize,
}

impl Stream {
    fn scratch(&self) -> Vec<Vec<i32>> {
        vec![vec![0; self.block]; self.channels]
    }

    fn frame<'a>(
        &self,
        audio: &'a [u8],
        previous: Option<&Header>,
        room: usize,
        scratch: &mut [Vec<i32>],
    ) -> Result<(Header, &'a [u8]), Error> {
        let mut bits = Bits::new(audio)?;
        let head = Header::parse(&mut bits, self.rate, self.channels, self.depth, self.block)?;
        if previous.is_some_and(|previous| !head.follows(previous)) {
            return Err(Error::BadFormat);
        }
        if head.count > room {
            return Err(Error::LimitExceeded);
        }
        for (index, buf) in scratch.iter_mut().enumerate() {
            let side = if head.layout == 9 {
                index == 0
            } else {
                head.layout >= 8 && index == 1
            };
            channel(
                &mut bits,
                &mut buf[..head.count],
                self.depth + u32::from(side),
            )?;
        }
        let end = bits.position.div_ceil(8);
        let (frame, rest) = audio.split_at_checked(end).ok_or(Error::Truncated)?;
        let (expected, rest) = rest.split_first_chunk::<2>().ok_or(Error::Truncated)?;
        if frame_crc(frame) != u16::from_be_bytes(*expected) {
            return Err(Error::BadFormat);
        }
        if head.layout >= 8 {
            let (first, second) = scratch.split_at_mut(1);
            for (a, b) in first[0][..head.count].iter_mut().zip(&mut second[0]) {
                match head.layout {
                    8 => *b = a.wrapping_sub(*b),
                    9 => *a = a.wrapping_add(*b),
                    _ => {
                        let sum = (*a << 1) | (*b & 1);
                        (*a, *b) = (sum.wrapping_add(*b) >> 1, sum.wrapping_sub(*b) >> 1);
                    }
                }
            }
        }
        Ok((head, rest))
    }

    fn sound(&self, sample: i32) -> f32 {
        (sample << (32 - self.depth)) as f32 / 2_147_483_648.0
    }

    fn position(&self, head: &Header) -> Option<usize> {
        let number = usize::try_from(head.number).ok()?;
        if head.by_sample {
            Some(number)
        } else {
            number.checked_mul(self.block)
        }
    }

    fn starts(&self, audio: &[u8]) -> Vec<(usize, usize)> {
        let length = (audio.len() / cores()).max(PART);
        let mut starts = vec![(0, 0)];
        for from in (length..audio.len().saturating_sub(length / 2)).step_by(length) {
            let after = starts.last().map_or(0, |last| last.1);
            let found = (from..from + length / 2).find_map(|offset| {
                let bytes = audio.get(offset..)?;
                if !matches!(bytes, [255, 248 | 249, ..]) {
                    return None;
                }
                let mut bits = Bits::new(bytes).ok()?;
                let head =
                    Header::parse(&mut bits, self.rate, self.channels, self.depth, self.block);
                let place = self.position(&head.ok()?)?;
                (place > after && place < self.total).then_some((offset, place))
            });
            starts.extend(found);
        }
        starts
    }

    fn part(&self, mut audio: &[u8], planes: &mut [&mut [f32]]) -> Option<Part> {
        let count = planes[0].len();
        let mut scratch = self.scratch();
        let mut part: Option<Part> = None;
        let mut done = 0;
        while done < count {
            let last = part.as_ref().map(|part| &part.last);
            let (head, rest) = self.frame(audio, last, count - done, &mut scratch).ok()?;
            for (plane, decoded) in planes.iter_mut().zip(&scratch) {
                for (to, &from) in plane[done..done + head.count].iter_mut().zip(decoded) {
                    *to = self.sound(from);
                }
            }
            done += head.count;
            audio = rest;
            part = Some(Part {
                first: part.map_or(head, |part| part.first),
                last: head,
                left: rest.len(),
            });
        }
        part
    }

    fn is_likely(&self, audio: &[u8]) -> bool {
        let count = self.total.saturating_mul(self.channels);
        (1..=audio.len().saturating_mul(4)).contains(&count)
    }

    fn fill(&self, audio: &[u8], samples: &mut [f32]) -> Option<()> {
        let starts = self.starts(audio);
        let mut planes: Vec<_> = samples.chunks_exact_mut(self.total).collect();
        let mut parts = Vec::new();
        for (offset, place) in starts.into_iter().rev() {
            let tail: Vec<_> = planes
                .iter_mut()
                .map(|plane| std::mem::take(plane).split_at_mut(place))
                .collect();
            let (rest, own): (Vec<_>, Vec<_>) = tail.into_iter().unzip();
            planes = rest;
            parts.push((&audio[offset..], own));
        }
        let first = parts.pop();
        std::thread::scope(|scope| {
            let others: Vec<_> = parts
                .into_iter()
                .map(|(audio, mut own)| {
                    let read = move || self.part(audio, &mut own);
                    (
                        audio.len(),
                        std::thread::Builder::new().spawn_scoped(scope, read),
                    )
                })
                .collect();
            let (audio, mut own) = first?;
            let mut before = self.part(audio, &mut own)?;
            for (length, other) in others.into_iter().rev() {
                let next = other.ok()?.join().ok()??;
                if before.left != length || !next.first.follows(&before.last) {
                    return None;
                }
                before = next;
            }
            Some(())
        })
    }

    fn whole(&self, mut audio: &[u8], longest: usize) -> Result<Vec<f32>, Error> {
        let capacity = self
            .total
            .min(audio.len().saturating_mul(8) / self.channels)
            .min(1 << 20);
        let mut planes = crate::track::planes(self.channels, capacity)?;
        let mut scratch = self.scratch();
        let mut last: Option<Header> = None;
        while if self.total > 0 {
            planes[0].len() < self.total
        } else {
            !is_tail(audio)
        } {
            let room = longest - planes[0].len();
            let (head, rest) = self.frame(audio, last.as_ref(), room, &mut scratch)?;
            for (plane, decoded) in planes.iter_mut().zip(&scratch) {
                plane
                    .try_reserve(head.count)
                    .map_err(|_| Error::LimitExceeded)?;
                plane.extend(
                    decoded[..head.count]
                        .iter()
                        .map(|&sample| self.sound(sample)),
                );
            }
            audio = rest;
            last = Some(head);
        }
        let frames = planes[0].len();
        if frames == 0 || self.total != 0 && frames != self.total {
            return Err(Error::BadFormat);
        }
        let mut planes = planes.into_iter();
        let mut samples = planes.next().ok_or(Error::BadFormat)?;
        samples
            .try_reserve_exact(
                frames
                    .checked_mul(self.channels - 1)
                    .ok_or(Error::LimitExceeded)?,
            )
            .map_err(|_| Error::LimitExceeded)?;
        for plane in planes {
            samples.extend(plane);
        }
        Ok(samples)
    }
}

const PART: usize = 64 << 10;

fn frame_crc(frame: &[u8]) -> u16 {
    let (blocks, tail) = frame.as_chunks::<8>();
    let mut checksum = 0u16;
    for &[a, b, c, d, e, f, g, h] in blocks {
        let [high, low] = checksum.to_be_bytes();
        checksum = FRAME_CRC[7][usize::from(a ^ high)]
            ^ FRAME_CRC[6][usize::from(b ^ low)]
            ^ FRAME_CRC[5][usize::from(c)]
            ^ FRAME_CRC[4][usize::from(d)]
            ^ FRAME_CRC[3][usize::from(e)]
            ^ FRAME_CRC[2][usize::from(f)]
            ^ FRAME_CRC[1][usize::from(g)]
            ^ FRAME_CRC[0][usize::from(h)];
    }
    for byte in tail {
        checksum = (checksum << 8) ^ FRAME_CRC[0][((checksum >> 8) as u8 ^ byte) as usize];
    }
    checksum
}

pub fn decode_flac(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    open(input, limits)?.payload(input)
}

pub(crate) fn open(input: &[u8], limits: Limits) -> Result<Sound, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let (info, audio) = metadata(input)?;
    let block = u16::from_be_bytes([info[2], info[3]]) as usize;
    let format = u64::from_be_bytes(info[10..18].try_into().map_err(|_| Error::BadFormat)?);
    let rate = (format >> 44) as u32;
    let channels = ((format >> 41) & 7) as usize + 1;
    let depth = ((format >> 36) & 31) as u32 + 1;
    let total = (format & 0xf_ffff_ffff) as usize;
    if block < 16
        || !(4..=24).contains(&depth)
        || channels as i64 > limits.max_channels
        || i64::from(rate) < limits.min_sample_rate
        || i64::from(rate) > limits.max_sample_rate
    {
        return Err(Error::BadFormat);
    }
    let max_frames = limits.max_frames(i64::from(rate));
    let budget = limits.max_payload_bytes.saturating_sub(16).max(0) / 4 / channels as i64;
    let longest = max_frames.min(budget) as usize;
    if total > longest {
        return Err(Error::LimitExceeded);
    }
    let stream = Stream {
        rate,
        channels,
        depth,
        block,
        total,
    };
    let track = Track {
        audio: place(input, audio)?,
        longest,
        stream,
    };
    if track.stream.is_likely(audio) {
        Ok(Sound::new(rate.into(), channels, total, track))
    } else {
        track.whole(input).map(Sound::ready)
    }
}

struct Track {
    audio: Range<usize>,
    longest: usize,
    stream: Stream,
}

impl Reader for Track {
    fn fill(&self, input: &[u8], samples: &mut [f32]) -> Option<()> {
        self.stream.fill(input.get(self.audio.clone())?, samples)
    }

    fn whole(&self, input: &[u8]) -> Result<Payload, Error> {
        let audio = input.get(self.audio.clone()).ok_or(Error::BadFormat)?;
        let samples = self.stream.whole(audio, self.longest)?;
        Ok(Payload {
            rate: self.stream.rate.into(),
            channels: self.stream.channels as i64,
            frames: (samples.len() / self.stream.channels) as i64,
            samples,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *seed >> 33
    }

    fn file(frames: usize, seed: &mut u64) -> (Vec<u8>, Vec<usize>) {
        let mut bytes = Vec::new();
        let mut starts = Vec::new();
        for number in 0..frames {
            let start = bytes.len();
            starts.push(start);
            bytes.extend([0xff, 0xf8, 0xc9, 0x18]);
            bytes.extend([0xc0 | (number >> 6) as u8, 0x80 | (number & 63) as u8]);
            bytes.push(header_crc(&bytes[start..]));
            for _ in 0..2 {
                bytes.push(2);
                for _ in 0..4096 {
                    bytes.extend((next(seed) as u16).to_be_bytes());
                }
            }
            let checksum = frame_crc(&bytes[start..]);
            bytes.extend(checksum.to_be_bytes());
        }
        (bytes, starts)
    }

    fn split(stream: &Stream, audio: &[u8]) -> Option<Vec<f32>> {
        let mut samples = vec![7.0; stream.total * stream.channels];
        stream.fill(audio, &mut samples).map(|()| samples)
    }

    #[test]
    fn parts_read_at_once_give_what_one_pass_gives() {
        let mut seed = 7;
        let (bytes, starts) = file(40, &mut seed);
        let stream = Stream {
            rate: 44100,
            channels: 2,
            depth: 16,
            block: 4096,
            total: 40 * 4096,
        };
        assert_eq!(
            split(&stream, &bytes),
            stream.whole(&bytes, stream.total).ok()
        );
        assert!(split(&stream, &bytes).is_some());
        for round in 0..120 {
            let mut bytes = bytes.clone();
            let at = next(&mut seed) as usize % (bytes.len() - 9000);
            let start = starts[1 + next(&mut seed) as usize % 38];
            match round % 4 {
                0 => bytes[at] ^= 1 << (at % 8),
                1 => bytes.truncate(at),
                2 => drop(bytes.drain(start..start + at % 9000)),
                _ => drop(bytes.splice(start..start, vec![0; 1 + at % 90])),
            }
            if let Some(samples) = split(&stream, &bytes) {
                assert_eq!(Ok(samples), stream.whole(&bytes, stream.total));
            }
        }
    }

    #[test]
    fn padded_prediction_preserves_every_order_and_accumulator_width() {
        for order in 1..=32 {
            let taps = (0..order)
                .map(|k| {
                    if k % 2 == 0 {
                        8191 - k as i32
                    } else {
                        -16384 + k as i32
                    }
                })
                .collect::<Vec<_>>();
            for narrow in [false, true] {
                for shift in [0, 1, 9, 15] {
                    for count in [
                        order,
                        order + 1,
                        order + 7,
                        order + 8,
                        order + 15,
                        order + 257,
                    ] {
                        let mut expected = (0..count)
                            .map(|k| (k as i32).wrapping_mul(-180077523).wrapping_add(i32::MAX))
                            .collect::<Vec<_>>();
                        let mut actual = expected.clone();
                        for i in order..count {
                            let sum = expected[i - order..i]
                                .iter()
                                .zip(&taps)
                                .map(|(&x, &w)| i64::from(x) * i64::from(w))
                                .sum::<i64>();
                            let prediction = if narrow {
                                (sum as i32) >> shift
                            } else {
                                (sum >> shift) as i32
                            };
                            expected[i] = expected[i].wrapping_add(prediction);
                        }
                        predict(&mut actual, &taps, shift, narrow);
                        assert_eq!(actual, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn direct_prediction_matches_reference_at_window_edges() {
        for (order, window) in [(1usize, 1usize), (2, 4), (3, 4), (4, 4), (9, 12), (12, 12), (13, 16), (16, 16), (17, 32), (32, 32)] {
            let taps = (0..order)
                .map(|k| if k % 2 == 0 { 16383 - k as i32 * 97 } else { -16384 + k as i32 * 83 })
                .collect::<Vec<_>>();
            for narrow in [false, true] {
                for count in [order, window.saturating_sub(1).max(order), window, window + 1, window + 4] {
                    let mut expected = (0..count)
                        .map(|k| if k % 3 == 0 { i32::MIN } else if k % 3 == 1 { i32::MAX } else { (k as i32).wrapping_mul(-1234567) })
                        .collect::<Vec<_>>();
                    let mut actual = expected.clone();
                    for i in order..count {
                        let sum = expected[i - order..i]
                            .iter()
                            .zip(&taps)
                            .map(|(&x, &w)| i64::from(x) * i64::from(w))
                            .sum::<i64>();
                        let prediction = if narrow {
                            (sum as i32) >> 12
                        } else {
                            (sum >> 12) as i32
                        };
                        expected[i] = expected[i].wrapping_add(prediction);
                    }
                    predict(&mut actual, &taps, 12, narrow);
                    assert_eq!(actual, expected);
                }
            }
        }
    }

    #[test]
    fn rice_partitions_cross_word_boundaries() {
        for parameter in 0..31 {
            for padding in 0..8 {
                let mut encoded = "0".repeat(padding);
                encoded.push_str(&format!("010000{parameter:05b}"));
                let mut expected = Vec::new();
                for quotient in [0u64, 1, 2, 3, 7, 31, 55, 56, 64, 77, 0, 0, 1] {
                    let remainder = (quotient * 17 + 9) & ((1 << parameter) - 1);
                    let value = (quotient << parameter) | remainder;
                    if value > u64::from(u32::MAX) {
                        continue;
                    }
                    encoded.push_str(&"0".repeat(quotient as usize));
                    encoded.push('1');
                    if parameter != 0 {
                        encoded.push_str(&format!("{remainder:0parameter$b}"));
                    }
                    expected.push((value >> 1) as i32 ^ -(value as i32 & 1));
                }
                let end = encoded.len();
                encoded.push_str(&"0".repeat((8 - end % 8) % 8));
                let bytes: Vec<_> = encoded
                    .as_bytes()
                    .chunks_exact(8)
                    .map(|byte| byte.iter().fold(0u8, |v, b| (v << 1) | (b - b'0')))
                    .collect();
                let mut output = vec![0; expected.len()];
                let mut bits = Bits::new(&bytes).unwrap();
                bits.skip(padding);
                residuals(&mut bits, &mut output, 0).unwrap();
                assert_eq!(bits.position, end);
                assert_eq!(output, expected);
                let mut short = Bits::new(&bytes[..bytes.len() - 1]).unwrap();
                short.skip(padding);
                assert_eq!(residuals(&mut short, &mut output, 0), Err(Error::Truncated));
            }
        }
    }
}
