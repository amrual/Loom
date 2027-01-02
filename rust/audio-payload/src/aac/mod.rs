mod books;
mod channel;
mod parallel;
mod tables;
use self::channel::{Channel, Windows};
use crate::{Container, Error, Limits, Payload, Sound, bits::Bits, transform::Transform};
use std::{f64::consts::PI, sync::LazyLock};

const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Config {
    pub rate: u32,
    index: usize,
    pub channels: usize,
    layout: Vec<(usize, bool)>,
    high_efficiency_core: bool,
}
fn layout(bits: &mut Bits<'_>) -> Result<Vec<(usize, bool)>, Error> {
    bits.skip(10);
    let speakers = bits.read(4) + bits.read(4) + bits.read(4);
    let effects = bits.read(2);
    let notes = bits.read(3);
    let coupled = bits.read(4);
    for n in [4, 4, 3] {
        if bits.read(1) != 0 {
            bits.skip(n);
        }
    }
    if effects != 0 || coupled != 0 {
        return Err(Error::BadFormat);
    }
    let mut result = Vec::with_capacity(speakers as usize);
    for _ in 0..speakers {
        let pair = bits.read(1) != 0;
        result.push((bits.read(4) as usize, pair));
    }
    bits.skip(notes as usize * 4);
    bits.skip((8 - bits.position % 8) % 8);
    let length = bits.read(8) as usize;
    bits.skip(length * 8);
    bits.require(0)?;
    Ok(result)
}
impl Config {
    pub(crate) fn from_bits(
        bits: &mut Bits<'_>,
        high_efficiency_core: bool,
    ) -> Result<Self, Error> {
        fn kind(bits: &mut Bits<'_>) -> u64 {
            match bits.read(5) {
                31 => 32 + bits.read(6),
                other => other,
            }
        }
        let object = kind(bits);
        let mut index = bits.read(4) as usize;
        let rate = if index == 15 {
            let r = bits.read(24) as u32;
            index = [
                92017, 75132, 55426, 46009, 37566, 27713, 23004, 18783, 13856, 11502, 9391,
            ]
            .iter()
            .position(|&n| r >= n)
            .unwrap_or(11);
            r
        } else {
            *RATES.get(index).ok_or(Error::BadFormat)?
        };
        let mut channels = bits.read(4) as usize;
        let core = if high_efficiency_core && matches!(object, 5 | 29) {
            if bits.read(4) == 15 {
                bits.skip(24);
            }
            kind(bits)
        } else {
            object
        };
        if core != 2 || bits.read(1) != 0 {
            return Err(Error::BadFormat);
        }
        if bits.read(1) != 0 {
            bits.skip(14);
        }
        bits.skip(1);
        let mut elements = Vec::new();
        if channels == 0 {
            elements = layout(bits)?;
            channels = elements.iter().map(|e| 1 + usize::from(e.1)).sum();
        }
        if bits.require(0).is_err() || !(1..=2).contains(&channels) {
            return Err(Error::BadFormat);
        }
        if !high_efficiency_core
            && bits.require(17).is_ok()
            && bits.read(11) == 0x2b7
            && kind(bits) == 5
            && bits.read(1) != 0
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            rate,
            index,
            channels,
            layout: elements,
            high_efficiency_core,
        })
    }
    pub(crate) fn descriptor(data: &[u8], high_efficiency_core: bool) -> Result<Self, Error> {
        fn enter(bits: &mut Bits<'_>, tag: u64) -> Result<usize, Error> {
            if bits.read(8) != tag {
                return Err(Error::BadFormat);
            }
            let mut length = 0;
            for _ in 0..4 {
                let byte = bits.read(8) as usize;
                length = (length << 7) | (byte & 127);
                if byte < 128 {
                    break;
                }
            }
            bits.require(length * 8)?;
            Ok(length)
        }
        let mut bits = Bits::new(data)?;
        enter(&mut bits, 3)?;
        bits.skip(16);
        let dependency = bits.read(1) != 0;
        let address = bits.read(1) != 0;
        let clock = bits.read(1) != 0;
        bits.skip(5);
        if dependency {
            bits.skip(16);
        }
        if address {
            let n = bits.read(8) as usize;
            bits.skip(n * 8);
        }
        if clock {
            bits.skip(16);
        }
        enter(&mut bits, 4)?;
        if !matches!(bits.read(8), 0x40 | 0x67) {
            return Err(Error::BadFormat);
        }
        bits.skip(96);
        let n = enter(&mut bits, 5)?;
        let start = bits.position / 8;
        let setup = data.get(start..start + n).ok_or(Error::Truncated)?;
        Self::from_bits(&mut Bits::new(setup)?, high_efficiency_core)
    }
}

fn shapes(size: usize, alpha: f64) -> [Vec<f32>; 2] {
    let sine = (0..size)
        .map(|i| (PI / (2 * size) as f64 * (i as f64 + 0.5)).sin() as f32)
        .collect();
    let weights: Vec<f64> = (0..=size)
        .map(|i| {
            let offset = 2.0 * i as f64 / size as f64 - 1.0;
            let value = PI * alpha * (1.0 - offset * offset).sqrt();
            let (mut term, mut sum, mut index) = (1.0, 1.0, 1.0);
            while term > sum * 1e-17 {
                let r = value / 2.0 / index;
                term *= r * r;
                sum += term;
                index += 1.0;
            }
            sum
        })
        .collect();
    let total: f64 = weights.iter().copied().sum();
    let mut sum = 0.0;
    let kaiser = weights[..size]
        .iter()
        .map(|w| {
            sum += w;
            (sum / total).sqrt() as f32
        })
        .collect();
    [sine, kaiser]
}
static LONG: LazyLock<[Vec<f32>; 2]> = LazyLock::new(|| shapes(1024, 4.0));
static SHORT: LazyLock<[Vec<f32>; 2]> = LazyLock::new(|| shapes(128, 6.0));
static QUARTER: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (-1023..=1023)
        .map(|i| 2.0f64.powf(i as f64 / 4.0) as f32)
        .collect()
});
fn power(i: i32) -> f32 {
    QUARTER[(1023 + i) as usize]
}

const SEED: u32 = 0x1f2e3d4c;

pub(crate) struct Aac {
    config: Config,
    channels: Vec<Channel>,
    masks: [bool; 128],
    spectrum: Vec<[f32; 1024]>,
    overlaps: Vec<[f32; 2048]>,
    long: Transform,
    short: Transform,
    block: Box<[f32; 2048]>,
    noise: u32,
    steps: u32,
}
impl Aac {
    pub(crate) fn new(config: Config) -> Result<Self, Error> {
        let n = config.channels;
        Ok(Self {
            config,
            channels: (0..n).map(|_| Channel::default()).collect(),
            masks: [false; 128],
            spectrum: vec![[0.0; 1024]; n],
            overlaps: vec![[0.0; 2048]; n],
            long: Transform::new(1024, 1024.0 * 32768.0).ok_or(Error::BadFormat)?,
            short: Transform::new(128, 128.0 * 32768.0).ok_or(Error::BadFormat)?,
            block: Box::new([0.0; 2048]),
            noise: SEED,
            steps: 0,
        })
    }
    pub(crate) fn decode(&mut self, packet: &[u8], planes: &mut [Vec<f32>]) -> Result<(), Error> {
        self.read(packet)?;
        for (index, plane) in planes.iter_mut().enumerate() {
            let start = plane.len();
            plane.try_reserve(1024).map_err(|_| Error::LimitExceeded)?;
            plane.resize(start + 1024, 0.0);
            self.render(index, &mut plane[start..])?;
        }
        Ok(())
    }

    fn read(&mut self, packet: &[u8]) -> Result<(), Error> {
        let mut bits = Bits::new(packet)?;
        let mut filled = 0u8;
        loop {
            let element = bits.read(3);
            bits.require(0)?;
            match element {
                0 | 1 => {
                    let pair = element == 1;
                    let tag = bits.read(4) as usize;
                    let first = if self.config.layout.is_empty() {
                        filled.count_ones() as usize
                    } else {
                        let pos = self
                            .config
                            .layout
                            .iter()
                            .position(|&e| e == (tag, pair))
                            .ok_or(Error::BadFormat)?;
                        self.config.layout[..pos]
                            .iter()
                            .map(|e| 1 + usize::from(e.1))
                            .sum()
                    };
                    for index in first..=first + usize::from(pair) {
                        if index >= self.channels.len() || filled & (1 << index) != 0 {
                            return Err(Error::BadFormat);
                        }
                        filled |= 1 << index;
                    }
                    let shared = if pair && bits.read(1) != 0 {
                        Some(Windows::read(&mut bits, self.config.index)?)
                    } else {
                        None
                    };
                    let mode = if let Some(w) = &shared {
                        let mode = bits.read(2);
                        if mode == 3 {
                            return Err(Error::BadFormat);
                        }
                        for mask in &mut self.masks[..w.layout().len()] {
                            *mask = mode == 2 || (mode == 1 && bits.read(1) != 0);
                        }
                        mode
                    } else {
                        0
                    };
                    self.channels[first].read(
                        &mut bits,
                        self.config.index,
                        shared.as_ref(),
                        &mut self.spectrum[first],
                    )?;
                    if pair {
                        self.channels[first + 1].read(
                            &mut bits,
                            self.config.index,
                            shared.as_ref(),
                            &mut self.spectrum[first + 1],
                        )?;
                    }
                    if mode > 0 {
                        let (left, right) = self.spectrum.split_at_mut(first + 1);
                        let (left, right) = (&mut left[first], &mut right[0]);
                        for (i, band) in self.channels[first].windows.layout().iter().enumerate() {
                            if self.masks[i]
                                && self.channels[first].books[i] < 13
                                && self.channels[first + 1].books[i] < 13
                            {
                                for range in band.ranges() {
                                    for (mid, side) in
                                        left[range.clone()].iter_mut().zip(&mut right[range])
                                    {
                                        (*mid, *side) = (*mid + *side, *mid - *side);
                                    }
                                }
                            }
                        }
                    }
                    self.fill_noise(first, None);
                    if pair {
                        self.fill_noise(first + 1, (mode > 0).then_some(first));
                    }
                    if shared.is_some() {
                        let (left, right) = self.spectrum.split_at_mut(first + 1);
                        let (left, right) = (&left[first], &mut right[0]);
                        for (i, band) in self.channels[first].windows.layout().iter().enumerate() {
                            let book = self.channels[first + 1].books[i];
                            if book >= 14 {
                                let minus = (book == 14) != (mode == 1 && self.masks[i]);
                                let scale = power(-self.channels[first + 1].factors[i])
                                    * if minus { -1.0 } else { 1.0 };
                                for range in band.ranges() {
                                    for (a, b) in left[range.clone()].iter().zip(&mut right[range])
                                    {
                                        *b = *a * scale;
                                    }
                                }
                            }
                        }
                    }
                }
                4 => {
                    bits.skip(4);
                    let aligned = bits.read(1) != 0;
                    let mut n = bits.read(8);
                    if n == 255 {
                        n += bits.read(8);
                    }
                    if aligned {
                        bits.skip((8 - bits.position % 8) % 8);
                    }
                    bits.skip(n as usize * 8);
                }
                5 => {
                    if layout(&mut bits)? != self.config.layout {
                        return Err(Error::BadFormat);
                    }
                }
                6 => {
                    let mut n = bits.read(4);
                    if n == 15 {
                        n = n - 1 + bits.read(8);
                    }
                    let is_band_copy = n > 0 && matches!(bits.window() >> 60, 13 | 14);
                    if is_band_copy && !self.config.high_efficiency_core {
                        return Err(Error::BadFormat);
                    }
                    bits.skip(n as usize * 8);
                }
                7 => {
                    if filled.count_ones() as usize != self.channels.len() {
                        return Err(Error::BadFormat);
                    }
                    return Ok(());
                }
                _ => return Err(Error::BadFormat),
            }
        }
    }
    fn fill_noise(&mut self, index: usize, leader: Option<usize>) {
        for (i, band) in self.channels[index].windows.layout().iter().enumerate() {
            if self.channels[index].books[i] != 13 {
                continue;
            }
            let factor = self.channels[index].factors[i];
            for range in band.ranges() {
                if let Some(j) =
                    leader.filter(|&j| self.masks[i] && self.channels[j].books[i] == 13)
                {
                    let scale = power(factor - self.channels[j].factors[i]);
                    for line in range {
                        self.spectrum[index][line] = self.spectrum[j][line] * scale;
                    }
                } else {
                    let mut sum = 0.0;
                    self.steps = self.steps.wrapping_add(range.len() as u32);
                    for x in &mut self.spectrum[index][range.clone()] {
                        self.noise = self.noise.wrapping_mul(1664525).wrapping_add(1013904223);
                        *x = (self.noise as i32) as f32;
                        sum += *x * *x;
                    }
                    let scale = power(factor) / sum.sqrt();
                    for x in &mut self.spectrum[index][range] {
                        *x *= scale;
                    }
                }
            }
        }
    }
    fn render(&mut self, index: usize, output: &mut [f32]) -> Result<(), Error> {
        let c = &mut self.channels[index];
        let spectrum = &mut self.spectrum[index];
        c.shape_noise(self.config.index, spectrum);
        let shape = c.windows.shape;
        let previous = c.previous_shape;
        let overlap = &mut self.overlaps[index];
        if c.windows.sequence == 2 {
            let short = &*SHORT;
            for w in 0..8 {
                self.short
                    .inverse(&spectrum[w * 128..], &mut self.block[..])
                    .ok_or(Error::BadFormat)?;
                let rise = &short[if w == 0 { previous } else { shape }];
                let offset = 448 + w * 128;
                for i in 0..128 {
                    overlap[offset + i] += self.block[i] * rise[i];
                    overlap[offset + 128 + i] += self.block[128 + i] * short[shape][127 - i];
                }
            }
        } else {
            self.long
                .inverse(spectrum, &mut self.block[..])
                .ok_or(Error::BadFormat)?;
            if c.windows.sequence == 0 {
                let windows = &*LONG;
                for (((sample, old), value), gain) in output
                    .iter_mut()
                    .zip(&overlap[..1024])
                    .zip(&self.block[..1024])
                    .zip(&windows[previous])
                {
                    *sample = old + value * gain;
                }
                for ((tail, value), gain) in overlap[..1024]
                    .iter_mut()
                    .zip(&self.block[1024..])
                    .zip(windows[shape].iter().rev())
                {
                    *tail = value * gain;
                }
                c.previous_shape = shape;
                return Ok(());
            }
            let (quiet, rise) = if c.windows.sequence == 3 {
                (448, &SHORT[previous])
            } else {
                (0, &LONG[previous])
            };
            let (flat, fall) = if c.windows.sequence == 1 {
                (448, &SHORT[shape])
            } else {
                (0, &LONG[shape])
            };
            for ((sample, block), w) in overlap[quiet..quiet + rise.len()]
                .iter_mut()
                .zip(&self.block[quiet..quiet + rise.len()])
                .zip(rise)
            {
                *sample += block * w;
            }
            for i in quiet + rise.len()..1024 {
                overlap[i] += self.block[i];
            }
            overlap[1024..1024 + flat].copy_from_slice(&self.block[1024..1024 + flat]);
            let start = 1024 + flat;
            for ((sample, block), w) in overlap[start..start + fall.len()]
                .iter_mut()
                .zip(&self.block[start..start + fall.len()])
                .zip(fall.iter().rev())
            {
                *sample = block * w;
            }
        }
        output.copy_from_slice(&overlap[..1024]);
        overlap.copy_within(1024.., 0);
        overlap[1024..].fill(0.0);
        c.previous_shape = shape;
        Ok(())
    }
}

pub fn decode_adts(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    open(input, limits)?.payload(input)
}

pub(crate) fn open(input: &[u8], limits: Limits) -> Result<Sound, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let mut data = crate::after_id3(input);
    if Container::sniff(data) != Some(Container::Aac) {
        return Err(Error::BadMagic);
    }
    let mut config = None;
    let mut packets = Vec::new();
    while !data.is_empty() {
        if data.len() == 128 && data.starts_with(b"TAG") {
            break;
        }
        let mut bits = Bits::new(data)?;
        bits.require(56)?;
        if bits.read(12) != 0xfff {
            return Err(Error::BadFormat);
        }
        bits.skip(3);
        let header = if bits.read(1) == 1 { 7 } else { 9 };
        if bits.read(2) != 1 {
            return Err(Error::BadFormat);
        }
        let index = bits.read(4) as usize;
        bits.skip(1);
        let channels = bits.read(3) as usize;
        if !(1..=2).contains(&channels) {
            return Err(Error::BadFormat);
        }
        let found = Config {
            index,
            rate: *RATES.get(index).ok_or(Error::BadFormat)?,
            channels,
            layout: Vec::new(),
            high_efficiency_core: limits.high_efficiency_core,
        };
        bits.skip(4);
        let length = bits.read(13) as usize;
        bits.skip(11);
        if config.as_ref().is_some_and(|old| old != &found) || bits.read(2) != 0 || length <= header
        {
            return Err(Error::BadFormat);
        }
        let (packet, rest) = data.split_at_checked(length).ok_or(Error::Truncated)?;
        packets.try_reserve(1).map_err(|_| Error::LimitExceeded)?;
        packets.push(&packet[header..]);
        config = Some(found);
        data = rest;
    }
    let config = config.ok_or(Error::BadFormat)?;
    crate::track::Codec::Aac(config).open(input, packets, 0, usize::MAX, limits)
}
