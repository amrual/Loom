use crate::{Error, bits::Bits, track::cores};

#[derive(Clone)]
pub(crate) struct Alac {
    pub(crate) rate: u32,
    pub(crate) channels: usize,
    pub(crate) frame_length: usize,
    depth: u32,
    multiplier: u64,
    history: u64,
    rice_limit: u32,
    planes: Vec<Vec<i32>>,
    residuals: Vec<i32>,
    low: Vec<i32>,
}

impl Alac {
    const MIN_PACKETS_PER_JOB: usize = 8;

    pub(crate) fn new(cookie: &[u8]) -> Result<Self, Error> {
        let header = cookie.first_chunk::<24>().ok_or(Error::BadFormat)?;
        let frame_length =
            u32::from_be_bytes(header[..4].try_into().map_err(|_| Error::BadFormat)?) as usize;
        let depth = u32::from(header[5]);
        let channels = usize::from(header[9]);
        let rice_limit = u32::from(header[8]);
        if header[4] != 0
            || !(1..=16384).contains(&frame_length)
            || !matches!(depth, 16 | 20 | 24 | 32)
            || !(1..=2).contains(&channels)
            || rice_limit > 16
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            rate: u32::from_be_bytes(header[20..].try_into().map_err(|_| Error::BadFormat)?),
            channels,
            frame_length,
            depth,
            multiplier: header[6].into(),
            history: header[7].into(),
            rice_limit,
            planes: vec![vec![0; frame_length]; channels],
            residuals: vec![0; frame_length],
            low: vec![0; frame_length * channels],
        })
    }

    pub(crate) fn decode(&mut self, packet: &[u8], output: &mut [Vec<f32>]) -> Result<(), Error> {
        let frames = self.packet(packet)?;
        for (dest, plane) in output.iter_mut().zip(&self.planes) {
            dest.try_reserve(frames).map_err(|_| Error::LimitExceeded)?;
            dest.extend(plane[..frames].iter().map(|&v| self.sound(v)));
        }
        Ok(())
    }

    fn sound(&self, sample: i32) -> f32 {
        (sample << (32 - self.depth)) as f32 / 2_147_483_648.0
    }

    fn part(&mut self, packets: &[&[u8]], output: &mut [&mut [f32]]) -> Option<()> {
        for (index, packet) in packets.iter().enumerate() {
            let frames = self.packet(packet).ok()?;
            self.place(frames, index * self.frame_length, output)?;
        }
        Some(())
    }

    fn place(&self, frames: usize, first: usize, output: &mut [&mut [f32]]) -> Option<()> {
        for (dest, plane) in output.iter_mut().zip(&self.planes) {
            let dest = dest.get_mut(first..)?;
            let count = dest.len().min(self.frame_length);
            for (to, &from) in dest.iter_mut().zip(plane.get(..frames)?.get(..count)?) {
                *to = self.sound(from);
            }
        }
        Some(())
    }

    pub(crate) fn plan(&mut self, packets: &[&[u8]], end: usize, longest: usize) -> Option<usize> {
        let needed = end.div_ceil(self.frame_length).min(packets.len());
        let (last, before) = packets[..needed].split_last()?;
        let length = self.packet(last).ok()?;
        let whole = before.len().checked_mul(self.frame_length)?;
        let frames = end.min(whole.checked_add(length)?);
        if frames > longest || frames < end && needed < packets.len() {
            return None;
        }
        let bytes: usize = packets[..needed].iter().map(|p| p.len()).sum();
        (frames.checked_mul(self.channels)? / 256 <= bytes).then_some(frames)
    }

    pub(crate) fn fill(&self, packets: &[&[u8]], samples: &mut [f32]) -> Option<()> {
        let frames = samples.len() / self.channels;
        let needed = frames.div_ceil(self.frame_length);
        let before = packets.get(..needed.checked_sub(1)?)?;
        let whole = before.len() * self.frame_length;
        let share = before
            .len()
            .div_ceil(cores())
            .max(Self::MIN_PACKETS_PER_JOB);
        let mut parts: Vec<_> = before.chunks(share).map(|own| (own, Vec::new())).collect();
        let mut ends = Vec::new();
        for plane in samples.chunks_exact_mut(frames) {
            let (plane, end) = plane.split_at_mut_checked(whole)?;
            ends.push(end);
            for (part, own) in parts
                .iter_mut()
                .zip(plane.chunks_mut(share * self.frame_length))
            {
                part.1.push(own);
            }
        }
        self.place(frames - whole, 0, &mut ends)?;
        let mut parts = parts.into_iter();
        let (packets, mut own) = parts.next().unwrap_or_default();
        if parts.as_slice().is_empty() {
            return self.clone().part(packets, &mut own);
        }
        std::thread::scope(|scope| {
            let others: Vec<_> = parts
                .map(|(packets, mut own)| {
                    let mut decoder = self.clone();
                    let read = move || decoder.part(packets, &mut own);
                    std::thread::Builder::new().spawn_scoped(scope, read)
                })
                .collect();
            self.clone().part(packets, &mut own)?;
            others
                .into_iter()
                .try_for_each(|other| other.ok()?.join().ok()?)
        })
    }

    fn packet(&mut self, packet: &[u8]) -> Result<usize, Error> {
        let mut bits = Bits::new(packet)?;
        let mut channel = 0;
        let mut frames = None;
        loop {
            let element = bits.read(3);
            bits.require(0)?;
            match element {
                0 | 1 => {
                    let count = element as usize + 1;
                    if channel + count > self.channels {
                        return Err(Error::BadFormat);
                    }
                    let decoded = self.element(&mut bits, channel, count)?;
                    if frames.is_some_and(|n| n != decoded) {
                        return Err(Error::BadFormat);
                    }
                    frames = Some(decoded);
                    channel += count;
                }
                4 => {
                    bits.skip(4);
                    let align = bits.read(1) != 0;
                    let mut bytes = bits.read(8) as usize;
                    if bytes == 255 {
                        bytes += bits.read(8) as usize;
                    }
                    if align {
                        bits.skip(bits.position.wrapping_neg() & 7);
                    }
                    bits.skip(bytes * 8);
                }
                6 => {
                    let mut bytes = bits.read(4) as usize;
                    if bytes == 15 {
                        bytes = 14 + bits.read(8) as usize;
                    }
                    bits.skip(bytes * 8);
                }
                7 => {
                    let n = frames.ok_or(Error::BadFormat)?;
                    if channel != self.channels {
                        return Err(Error::BadFormat);
                    }
                    return Ok(n);
                }
                _ => return Err(Error::BadFormat),
            }
        }
    }

    fn element(
        &mut self,
        bits: &mut Bits<'_>,
        channel: usize,
        count: usize,
    ) -> Result<usize, Error> {
        bits.skip(4);
        if bits.read(12) != 0 {
            return Err(Error::BadFormat);
        }
        let partial = bits.read(1) != 0;
        let shift = bits.read(2) as u32 * 8;
        let raw = bits.read(1) != 0;
        let frames = if partial {
            bits.read(32) as usize
        } else {
            self.frame_length
        };
        let width = if raw {
            self.depth
        } else {
            (self.depth + count as u32 - 1)
                .checked_sub(shift)
                .ok_or(Error::BadFormat)?
        };
        if !(1..=self.frame_length).contains(&frames) || shift >= 24 || !(1..=32).contains(&width) {
            return Err(Error::BadFormat);
        }
        if raw {
            bits.require(frames * count * width as usize)?;
            for frame in 0..frames {
                for plane in &mut self.planes[channel..channel + count] {
                    plane[frame] = bits.signed(width);
                }
            }
            return Ok(frames);
        }
        let mix_shift = bits.read(8) as u32;
        let mix_weight = bits.signed(8);
        if mix_shift >= 32 {
            return Err(Error::BadFormat);
        }
        let mut predictors = [Predictor::EMPTY, Predictor::EMPTY];
        for predictor in &mut predictors[..count] {
            *predictor = Predictor::read(bits);
        }
        if shift > 0 {
            let total = frames * count;
            bits.require(total * shift as usize)?;
            let pos = bits.position;
            let byte_pos = pos >> 3;
            let bit_off = (pos & 7) as u32;
            match shift {
                8 if bit_off == 0 => {
                    for (low, &b) in self.low[..total]
                        .iter_mut()
                        .zip(&bits.bytes[byte_pos..byte_pos + total])
                    {
                        *low = i32::from(b);
                    }
                }
                8 => {
                    let rem = 8 - bit_off;
                    for (low, pair) in self.low[..total]
                        .iter_mut()
                        .zip(bits.bytes[byte_pos..byte_pos + total + 1].windows(2))
                    {
                        *low = i32::from((((u16::from(pair[0]) << 8) | u16::from(pair[1])) >> rem) & 0xff);
                    }
                }
                16 if bit_off == 0 => {
                    for (low, pair) in self.low[..total]
                        .iter_mut()
                        .zip(bits.bytes[byte_pos..byte_pos + total * 2].as_chunks::<2>().0)
                    {
                        *low = i32::from(u16::from_be_bytes(*pair));
                    }
                }
                _ => {
                    for low in &mut self.low[..total] {
                        *low = bits.read(shift) as i32;
                    }
                }
            }
            bits.position = pos + total * shift as usize;
        }
        for (index, predictor) in predictors[..count].iter().enumerate() {
            residuals(
                bits,
                &mut self.residuals[..frames],
                width,
                self.multiplier * predictor.scale / 4,
                self.history,
                self.rice_limit,
            )?;
            predictor.restore(
                &mut self.residuals[..frames],
                &mut self.planes[channel + index][..frames],
                width,
            );
        }
        if count == 2 && mix_weight != 0 {
            let (left, right) = self.planes.split_at_mut(channel + 1);
            for (a, b) in left[channel][..frames]
                .iter_mut()
                .zip(&mut right[0][..frames])
            {
                let sum = a
                    .wrapping_add(*b)
                    .wrapping_sub(mix_weight.wrapping_mul(*b) >> mix_shift);
                (*a, *b) = (sum, sum.wrapping_sub(*b));
            }
        }
        if shift > 0 {
            if count == 2 {
                let (left, right) = self.planes.split_at_mut(channel + 1);
                for ((a, b), pair) in left[channel][..frames]
                    .iter_mut()
                    .zip(&mut right[0][..frames])
                    .zip(self.low[..frames * 2].as_chunks::<2>().0)
                {
                    *a = (*a << shift) | pair[0];
                    *b = (*b << shift) | pair[1];
                }
            } else {
                for (sample, low) in self.planes[channel][..frames]
                    .iter_mut()
                    .zip(&self.low[..frames])
                {
                    *sample = (*sample << shift) | low;
                }
            }
        }
        Ok(frames)
    }
}

#[cold]
#[inline(never)]
fn load_window_tail(bytes: &[u8], start: usize, shift: u32) -> u64 {
    let available = bytes.get(start..).unwrap_or_default();
    let mut padded = [0u8; 8];
    padded[..available.len()].copy_from_slice(available);
    u64::from_be_bytes(padded) << shift
}

#[inline(always)]
fn load_window(bytes: &[u8], pos: usize) -> u64 {
    let start = pos >> 3;
    let shift = (pos & 7) as u32;
    if start + 8 <= bytes.len() {
        let mut word = [0u8; 8];
        word.copy_from_slice(&bytes[start..start + 8]);
        u64::from_be_bytes(word) << shift
    } else {
        load_window_tail(bytes, start, shift)
    }
}

#[inline(always)]
fn rice_from_window(window: u64, order: u32, scale: u64, width: u32) -> (u64, u32) {
    let ones = window.leading_ones();
    if ones >= 9 {
        ((window << 9) >> (64 - width), 9 + width)
    } else {
        let tail = (window << (ones + 1)).checked_shr(64 - order).unwrap_or(0);
        let consumed = ones + if tail < 2 { order.max(1) } else { order + 1 };
        (u64::from(ones) * scale + tail.saturating_sub(1), consumed)
    }
}

#[inline(always)]
fn rice_sample(window: u64, order: u32, width: u32) -> (u64, u32) {
    let ones = window.leading_ones();
    if ones >= 9 {
        ((window << 9) >> (64 - width), 9 + width)
    } else {
        let tail = (window << (ones + 1)) >> (64 - order);
        let consumed = ones + order + u32::from(tail >= 2);
        let base = (u64::from(ones) << order) - u64::from(ones);
        (base + tail.saturating_sub(1), consumed)
    }
}

fn residuals(
    bits: &mut Bits<'_>,
    output: &mut [i32],
    width: u32,
    multiplier: u64,
    mut history: u64,
    limit: u32,
) -> Result<(), Error> {
    let bytes = bits.bytes;
    let end = bytes.len() * 8;
    let mut pos = bits.position;
    let max_bits = (9 + width).max(9 + limit).max(25);
    let mut window = load_window(bytes, pos);
    let mut valid = 64 - (pos & 7) as u32;
    let mut index = 0;
    let mut was_zero = 0;
    while index < output.len() {
        if pos > end {
            bits.position = pos;
            return Err(Error::Truncated);
        }
        if valid < max_bits {
            window = load_window(bytes, pos);
            valid = 64 - (pos & 7) as u32;
        }
        let order = ((history >> 9) + 3).ilog2().min(limit);
        let (value, consumed) = if order > 0 {
            rice_sample(window, order, width)
        } else {
            rice_from_window(window, 0, 0, width)
        };
        window <<= consumed;
        valid -= consumed;
        pos = pos.saturating_add(consumed as usize);
        let folded = value + was_zero;
        output[index] = (folded >> 1) as i32 ^ -(folded as i32 & 1);
        index += 1;
        history = if value > 65535 {
            65535
        } else {
            multiplier * folded + history - ((multiplier * history) >> 9)
        };
        was_zero = 0;
        if history < 128 && index < output.len() {
            if valid < max_bits {
                window = load_window(bytes, pos);
                valid = 64 - (pos & 7) as u32;
            }
            let rorder = history.leading_zeros() - 56 + ((history + 16) >> 6) as u32;
            let rscale = ((1 << rorder) - 1) & ((1 << limit) - 1);
            let (run, consumed) = rice_from_window(window, rorder, rscale, 16);
            window <<= consumed;
            valid -= consumed;
            pos = pos.saturating_add(consumed as usize);
            let run = run as usize;
            if run > output.len() - index {
                bits.position = pos;
                return Err(Error::BadFormat);
            }
            if run > 0 {
                output[index..index + run].fill(0);
                index += run;
            }
            was_zero = u64::from(run < 65535);
            history = 0;
        }
    }
    bits.position = pos;
    bits.require(0)
}

#[derive(Clone, Copy)]
struct Predictor {
    mode: u64,
    shift: u32,
    scale: u64,
    count: usize,
    taps: [i32; 31],
}

impl Predictor {
    const EMPTY: Self = Self {
        mode: 0,
        shift: 0,
        scale: 0,
        count: 0,
        taps: [0; 31],
    };
    fn read(bits: &mut Bits<'_>) -> Self {
        let mode = bits.read(4);
        let shift = bits.read(4) as u32;
        let scale = bits.read(3);
        let count = bits.read(5) as usize;
        let mut taps = [0; 31];
        for tap in &mut taps[..count] {
            *tap = bits.signed(16);
        }
        Self {
            mode,
            shift,
            scale,
            count,
            taps,
        }
    }
    fn sum(values: &mut [i32], spare: u32) {
        for i in 1..values.len() {
            values[i] = (values[i].wrapping_add(values[i - 1]) << spare) >> spare;
        }
    }
    fn restore(self, residuals: &mut [i32], output: &mut [i32], width: u32) {
        let spare = 32 - width;
        if self.mode != 0 {
            Self::sum(residuals, spare);
        }
        let count = self.count;
        if count == 0 || count == 31 {
            output.copy_from_slice(residuals);
            if count == 31 {
                Self::sum(output, spare);
            }
            return;
        }
        output[0] = residuals[0];
        for i in 1..(count + 1).min(output.len()) {
            output[i] = (residuals[i].wrapping_add(output[i - 1]) << spare) >> spare;
        }
        match count {
            4 if width <= 25 => self.follow::<4>(residuals, output, spare),
            5 if width <= 25 => self.follow::<5>(residuals, output, spare),
            6 if width <= 25 => self.follow::<6>(residuals, output, spare),
            8 if width <= 25 => self.follow::<8>(residuals, output, spare),
            _ => self.apply(residuals, output, spare),
        }
    }
    fn follow<const N: usize>(&self, residuals: &[i32], output: &mut [i32], spare: u32) {
        let len = output.len().min(residuals.len());
        if len <= N + 1 {
            return;
        }
        let mut taps: [i32; N] = std::array::from_fn(|k| self.taps[N - 1 - k]);
        let shift = self.shift;
        let half = (1i32 << shift) / 2;
        let mask = (1i32 << shift) - 1;
        let mut base = output[0];
        let mut hist: [i32; N] = std::array::from_fn(|k| output[k + 1]);
        for (&error, out) in residuals[N + 1..len].iter().zip(&mut output[N + 1..len]) {
            let deltas: [i32; N] = std::array::from_fn(|k| hist[k].wrapping_sub(base));
            let sum = (0..N).fold(half, |acc, k| acc.wrapping_add(taps[k].wrapping_mul(deltas[k])));
            let value = (error.wrapping_add(base).wrapping_add(sum >> shift) << spare) >> spare;
            *out = value;
            base = hist[0];
            for k in 0..N - 1 {
                hist[k] = hist[k + 1];
            }
            hist[N - 1] = value;
            let sign = error >> 31;
            let round = sign & mask;
            let mut left = error.wrapping_abs();
            for k in 0..N {
                if left <= 0 {
                    break;
                }
                let d = deltas[k];
                let turned = (d ^ sign) - sign;
                let step = i32::from(turned > 0) - i32::from(turned < 0);
                taps[k] = i32::from((taps[k] + step) as i16);
                left -= (k as i32 + 1) * ((d.abs() + round) >> shift);
            }
        }
    }
    fn apply(mut self, residuals: &[i32], output: &mut [i32], spare: u32) {
        let count = self.count;
        let taps = &mut self.taps[..count];
        taps.reverse();
        let shift = self.shift;
        let half = (1i32 << shift) / 2;
        let len = output.len().min(residuals.len());
        for i in count + 1..len {
            let (before, after) = output.split_at_mut(i);
            let base = before[i - count - 1];
            let recent = &before[i - count..];
            let mut sum = half;
            for (&tap, &sample) in taps.iter().zip(recent) {
                sum = sum.wrapping_add(tap.wrapping_mul(sample.wrapping_sub(base)));
            }
            let mut error = residuals[i];
            let value = (error.wrapping_add(base).wrapping_add(sum >> shift) << spare) >> spare;
            after[0] = value;
            let sign = error.signum();
            if sign == 0 {
                continue;
            }
            for (k, (tap, &sample)) in taps.iter_mut().zip(recent).enumerate() {
                let delta = base.wrapping_sub(sample);
                let step = delta.signum() * sign;
                *tap = i32::from(tap.wrapping_sub(step) as i16);
                error = error.wrapping_sub(
                    ((k + 1) as i32).wrapping_mul(step.wrapping_mul(delta) >> shift),
                );
                if error.wrapping_mul(sign) <= 0 {
                    break;
                }
            }
        }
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

    fn plain(predictor: &mut Predictor, residuals: &[i32], output: &mut [i32], spare: u32) {
        let count = predictor.count;
        output[0] = residuals[0];
        for i in 1..=count {
            output[i] = (residuals[i].wrapping_add(output[i - 1]) << spare) >> spare;
        }
        for i in count + 1..output.len() {
            let base = output[i - count - 1];
            let mut sum = (1i32 << predictor.shift) / 2;
            for (k, tap) in predictor.taps[..count].iter().enumerate() {
                sum = sum.wrapping_add(tap.wrapping_mul(output[i - 1 - k].wrapping_sub(base)));
            }
            let mut error = residuals[i];
            let value = error
                .wrapping_add(base)
                .wrapping_add(sum >> predictor.shift);
            output[i] = (value << spare) >> spare;
            let sign = error.signum();
            for k in (0..count).rev() {
                if sign == 0 {
                    break;
                }
                let delta = base.wrapping_sub(output[i - 1 - k]);
                let step = delta.signum() * sign;
                predictor.taps[k] = i32::from(predictor.taps[k].wrapping_sub(step) as i16);
                let size = step.wrapping_mul(delta) >> predictor.shift;
                error = error.wrapping_sub(((count - k) as i32).wrapping_mul(size));
                if error.wrapping_mul(sign) <= 0 {
                    break;
                }
            }
        }
    }

    #[test]
    fn every_order_predicts_like_the_plain_loop() {
        let mut seed = 3;
        for round in 0..1200 {
            let count = 1 + round % 30;
            let width = [16, 17, 25, 32][round / 30 % 4];
            let small = next(&mut seed) as u32 % 28;
            let mut residuals: Vec<_> = (0..300)
                .map(|_| ((next(&mut seed) << 1) as i32) >> (32 - width).max(small))
                .collect();
            let mut taps = [0; 31];
            for tap in &mut taps[..count] {
                *tap = next(&mut seed) as i32 >> 19;
            }
            let shift = next(&mut seed) as u32 % 16;
            if round % 3 == 0 {
                for at in (count + 2..300).step_by(count + 5) {
                    residuals[at] = i32::MIN >> (32 - width);
                    residuals[at - 1] = 0;
                }
            }
            let predictor = || Predictor {
                mode: 0,
                shift,
                scale: 0,
                count,
                taps,
            };
            let (mut quick, mut slow) = (vec![0; 300], vec![0; 300]);
            plain(&mut predictor(), &residuals, &mut slow, 32 - width);
            predictor().restore(&mut residuals, &mut quick, width);
            assert_eq!(quick, slow, "{count} taps, width {width}, shift {shift}");
        }
    }

    #[test]
    fn the_largest_difference_moves_a_tap_like_any_other() {
        let mut residuals = [0, 0, i32::MIN, -1, 0, 0, 0, 0];
        let predictor = || Predictor {
            mode: 0,
            shift: 0,
            scale: 0,
            count: 1,
            taps: [0; 31],
        };
        let (mut quick, mut slow) = ([0; 8], [0; 8]);
        let mut used = predictor();
        plain(&mut used, &residuals, &mut slow, 0);
        assert_ne!(used.taps[0], 0);
        predictor().restore(&mut residuals, &mut quick, 32);
        assert_eq!(quick, slow);
    }

    fn packet(frames: usize, seed: &mut u64) -> Vec<u8> {
        let mut bits = Vec::new();
        let mut put = |value: u64, count: u32| {
            bits.extend((0..count).rev().map(|bit| (value >> bit & 1) as u8));
        };
        put(1, 3);
        put(0, 16);
        put(1, 1);
        put(0, 2);
        put(1, 1);
        put(frames as u64, 32);
        for _ in 0..frames * 2 {
            put(next(seed), 16);
        }
        put(7, 3);
        let byte = |bits: &[u8]| {
            bits.iter()
                .enumerate()
                .fold(0, |sum, (i, b)| sum | b << (7 - i))
        };
        bits.chunks(8).map(byte).collect()
    }

    fn split(
        alac: &mut Alac,
        packets: &[&[u8]],
        end: usize,
        longest: usize,
    ) -> Option<(usize, Vec<f32>)> {
        let frames = alac.plan(packets, end, longest)?;
        let mut samples = vec![7.0; frames * alac.channels];
        alac.fill(packets, &mut samples)?;
        Some((frames, samples))
    }

    #[test]
    fn packets_read_at_once_give_what_one_pass_gives() {
        let mut seed = 5;
        let mut cookie = [0; 24];
        cookie[2] = 1;
        (cookie[5], cookie[8], cookie[9]) = (16, 14, 2);
        let mut alac = Alac::new(&cookie).unwrap();
        let size = |at: usize, short: usize| if at == short { 100 } else { 256 };
        for (count, short, end, whole) in [
            (60, 60, 60 * 256, true),
            (60, 60, 60 * 256 - 90, true),
            (60, 59, 60 * 256, true),
            (60, 59, usize::MAX, true),
            (60, 60, 41 * 256 + 3, true),
            (60, 59, 1, true),
            (60, 30, 60 * 256, false),
            (60, 40, 41 * 256, false),
            (1, 1, 256, true),
            (1, 0, usize::MAX, true),
            (2, 1, 300, true),
            (9, 9, 9 * 256, true),
            (10, 9, usize::MAX, true),
        ] {
            let packets: Vec<_> = (0..count)
                .map(|at| packet(size(at, short), &mut seed))
                .collect();
            let packets: Vec<_> = packets.iter().map(Vec::as_slice).collect();
            let mut planes = vec![Vec::new(); 2];
            let mut reader = alac.clone();
            for packet in &packets {
                reader.decode(packet, &mut planes).unwrap();
            }
            let frames = planes[0].len().min(end);
            let expected = [&planes[0][..frames], &planes[1][..frames]].concat();
            let found = split(&mut alac, &packets, end, 1 << 20);
            assert_eq!(found.is_some(), whole, "{count} {short} {end}");
            assert!(found.is_none_or(|found| found == (frames, expected)));
            assert_eq!(split(&mut alac, &packets, end, frames - 1), None);
            let mut damaged = packets.clone();
            damaged[0] = &packets[0][..90];
            assert_eq!(split(&mut alac, &damaged, end, 1 << 20), None);
        }
    }
}
