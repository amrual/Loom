use crate::inflate::{LENGTHS, LONGEST_MATCH};

pub const BLOCK: usize = u16::MAX as usize;
const WINDOW: usize = 1 << 15;
const WORTH_COPYING: usize = 4;
const PATIENCE: usize = 64;
const PLACE_BITS: u32 = 14;

const SYMBOLS: [u16; 288] = symbol_table();
const LENGTH_TABLE: [u16; LONGEST_MATCH + 1] = length_table();
const REV5: [u8; 32] = rev5_table();

const fn reverse_bits(bits: usize, width: u32) -> u64 {
    (bits.reverse_bits() >> (usize::BITS - width)) as u64
}

const fn symbol_table() -> [u16; 288] {
    let mut table = [0u16; 288];
    let mut symbol = 0;
    while symbol < 288 {
        let (bits, width) = if symbol < 144 {
            (0x30 + symbol, 8)
        } else if symbol < 256 {
            (0x190 + symbol - 144, 9)
        } else if symbol < 280 {
            (symbol - 256, 7)
        } else {
            (0xC0 + symbol - 280, 8)
        };
        table[symbol] = ((reverse_bits(bits, width) as u16) << 4) | (width as u16);
        symbol += 1;
    }
    table
}

const fn length_table() -> [u16; LONGEST_MATCH + 1] {
    let mut table = [0u16; LONGEST_MATCH + 1];
    let mut place = 0;
    while place < LENGTHS.len() {
        let (base, extra) = LENGTHS[place];
        let end = if place + 1 < LENGTHS.len() {
            LENGTHS[place + 1].0 as usize
        } else {
            LONGEST_MATCH + 1
        };
        let mut length = base as usize;
        while length < end && length <= LONGEST_MATCH {
            table[length] = ((place as u16) << 11) | ((extra as u16) << 8) | ((length - base as usize) as u16);
            length += 1;
        }
        place += 1;
    }
    table
}

const fn rev5_table() -> [u8; 32] {
    let mut table = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        table[i] = reverse_bits(i, 5) as u8;
        i += 1;
    }
    table
}

#[derive(Clone, Copy, Default)]
struct Code {
    bits: u64,
    width: u32,
}

impl Code {
    #[inline(always)]
    fn number(bits: usize, width: u32) -> Self {
        let bits = bits as u64 & ((1 << width) - 1);
        Self { bits, width }
    }

    #[inline(always)]
    fn symbol(symbol: usize) -> Self {
        let entry = SYMBOLS[symbol];
        Self {
            bits: u64::from(entry >> 4),
            width: u32::from(entry & 0xf),
        }
    }

    #[inline(always)]
    fn copy(length: usize, distance: usize) -> Self {
        let packed = LENGTH_TABLE[length];
        let place = usize::from(packed >> 11);
        let extra = u32::from((packed >> 8) & 0x7);
        let length_bits = usize::from(packed & 0xff);
        let offset = distance - 1;
        let offset_extra = offset.max(2).ilog2() - 1;
        let dist_symbol = 2 * offset_extra as usize + (offset >> offset_extra);
        Self::symbol(257 + place)
            .then(Self::number(length_bits, extra))
            .then(Self {
                bits: u64::from(REV5[dist_symbol]),
                width: 5,
            })
            .then(Self::number(offset, offset_extra))
    }

    #[inline(always)]
    fn then(self, next: Self) -> Self {
        Self {
            bits: self.bits | next.bits << self.width,
            width: self.width + next.width,
        }
    }
}

struct Writer<'a> {
    output: &'a mut Vec<u8>,
    pending: Code,
}

impl Writer<'_> {
    #[inline(always)]
    fn put(&mut self, code: Code) {
        self.pending = self.pending.then(code);
        if self.pending.width >= 32 {
            self.output.extend_from_slice(&(self.pending.bits as u32).to_le_bytes());
            self.pending.bits >>= 32;
            self.pending.width -= 32;
        }
    }

    #[inline(always)]
    fn put_plain(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<3>();
        let mut bits = self.pending.bits;
        let mut width = self.pending.width;
        for chunk in chunks {
            for &byte in chunk {
                let entry = SYMBOLS[usize::from(byte)];
                bits |= u64::from(entry >> 4) << width;
                width += u32::from(entry & 0xf);
            }
            if width >= 32 {
                self.output.extend_from_slice(&(bits as u32).to_le_bytes());
                bits >>= 32;
                width -= 32;
            }
        }
        self.pending = Code { bits, width };
        for &byte in rest {
            self.put(Code::symbol(usize::from(byte)));
        }
    }

    fn align(&mut self) {
        let Code { bits, width } = std::mem::take(&mut self.pending);
        self.output
            .extend_from_slice(&bits.to_le_bytes()[..width.div_ceil(8) as usize]);
    }
}

#[inline(always)]
fn plain_width(bytes: &[u8]) -> usize {
    bytes.len() * 8 + bytes.iter().filter(|&&b| b >= 144).count()
}

#[inline(always)]
fn match_len(block: &[u8], earlier: usize, at: usize) -> usize {
    let limit = LONGEST_MATCH.min(block.len() - at);
    let (now_words, now_tail) = block[at..at + limit].as_chunks::<8>();
    let (then_words, then_tail) = block[earlier..earlier + limit].as_chunks::<8>();
    for (i, (a, b)) in now_words.iter().zip(then_words).enumerate() {
        let diff = u64::from_le_bytes(*a) ^ u64::from_le_bytes(*b);
        if diff != 0 {
            return i * 8 + (diff.trailing_zeros() / 8) as usize;
        }
    }
    let matched = now_words.len() * 8;
    matched + now_tail.iter().zip(then_tail).take_while(|(a, b)| a == b).count()
}

pub fn deflate(bytes: &[u8], output: &mut Vec<u8>) {
    let pending = Code::default();
    let mut writer = Writer { output, pending };
    let mut seen = vec![0; 1 << PLACE_BITS];
    let mut copies = Vec::new();
    for start in (0..bytes.len().max(1)).step_by(BLOCK) {
        let block = &bytes[..bytes.len().min(start + BLOCK)];
        let is_last = usize::from(block.len() == bytes.len());
        let (mut at, mut plain, mut width) = (start, start, 0);
        copies.clear();
        while let Some(word) = block.get(at..).and_then(|rest| rest.first_chunk::<4>()) {
            let key = u32::from_le_bytes(*word);
            let hash = key.wrapping_mul(0x9E37_79B1) >> (32 - PLACE_BITS);
            let earlier = std::mem::replace(&mut seen[hash as usize], at);
            let distance = at - earlier;
            let length = if (1..=WINDOW).contains(&distance) && block[earlier..earlier + 4] == *word {
                match_len(block, earlier, at)
            } else {
                0
            };
            if length < WORTH_COPYING {
                at += 1 + (at - plain) / PATIENCE;
                continue;
            }
            let copy = Code::copy(length, distance);
            width += plain_width(&block[plain..at]) + copy.width as usize;
            copies.push((plain..at, copy));
            at += length;
            plain = at;
        }
        width += plain_width(&block[plain..]);
        let size = block.len() - start;
        if width < 8 * size {
            writer.put(Code::number(is_last | 0b010, 3));
            for (plain, copy) in &copies {
                writer.put_plain(&block[plain.clone()]);
                writer.put(*copy);
            }
            writer.put_plain(&block[plain..]);
            writer.put(Code::symbol(256));
        } else {
            writer.put(Code::number(is_last, 3));
            writer.align();
            writer.output.extend_from_slice(&(size as u16).to_le_bytes());
            writer.output.extend_from_slice(&(!size as u16).to_le_bytes());
            writer.output.extend_from_slice(&block[start..]);
        }
    }
    writer.align();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inflate_raw;

    fn noise(count: usize) -> Vec<u8> {
        let mut state = 7u64;
        let next = |_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 56) as u8
        };
        (0..count).map(next).collect()
    }

    fn packed(bytes: &[u8]) -> usize {
        let mut output = vec![];
        deflate(bytes, &mut output);
        assert!(inflate_raw(&output, bytes.len()).unwrap() == bytes);
        output.len()
    }

    #[test]
    fn copies_of_every_length_and_distance_come_back() {
        let near = (1..15).flat_map(|power| [1 << power, (1 << power) + 1]);
        for distance in near.chain([1, WINDOW]) {
            let mut bytes = noise(distance);
            let mut output = vec![];
            let mut writer = Writer {
                output: &mut output,
                pending: Code::default(),
            };
            writer.put(Code::number(0b011, 3));
            writer.put_plain(&bytes);
            for length in 3..=LONGEST_MATCH {
                writer.put(Code::copy(length, distance));
                for _ in 0..length {
                    bytes.push(bytes[bytes.len() - distance]);
                }
            }
            writer.put(Code::symbol(256));
            writer.align();
            assert!(
                inflate_raw(&output, bytes.len()).unwrap() == bytes,
                "{distance}"
            );
        }
    }

    #[test]
    fn repeated_bytes_take_a_few_and_noise_is_stored() {
        for length in 0..=2 * LONGEST_MATCH {
            assert!(packed(&vec![9; length]) < 16, "{length}");
        }
        for count in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK] {
            let blocks = count.div_ceil(BLOCK).max(1);
            assert_eq!(packed(&noise(count)), count + 5 * blocks, "{count}");
        }
        let mixed = [vec![0; 2 * BLOCK], noise(2 * BLOCK), vec![0; 2 * BLOCK]].concat();
        assert!(packed(&mixed) < 2 * BLOCK + 3000);
    }

    #[test]
    fn tables_match_len_plain_width_and_put_plain_match_reference() {
        for symbol in 0..288 {
            let (raw, width) = match symbol {
                0..144 => (0x30 + symbol, 8),
                144..256 => (0x190 + symbol - 144, 9),
                256..280 => (symbol - 256, 7),
                _ => (0xC0 + symbol - 280, 8),
            };
            let code = Code::symbol(symbol);
            assert_eq!(code.width, width, "symbol {symbol}");
            assert_eq!(code.bits, reverse_bits(raw, width), "symbol {symbol}");
        }
        for length in 3..=LONGEST_MATCH {
            let place = LENGTHS.partition_point(|(base, _)| *base as usize <= length) - 1;
            let (base, extra) = LENGTHS[place];
            let packed = LENGTH_TABLE[length];
            assert_eq!(usize::from(packed >> 11), place, "length {length}");
            assert_eq!(u32::from((packed >> 8) & 0x7), extra, "length {length}");
            assert_eq!(usize::from(packed & 0xff), length - base as usize, "length {length}");
        }
        for i in 0..32 {
            assert_eq!(u64::from(REV5[i]), reverse_bits(i, 5), "rev5 {i}");
        }
        let edges = [0u8, 1, 142, 143, 144, 145, 254, 255];
        for len in 0..=edges.len() {
            let slice = &edges[..len];
            let expected: usize = slice.iter().map(|&b| Code::symbol(usize::from(b)).width as usize).sum();
            assert_eq!(plain_width(slice), expected, "len {len}");
        }
        for distance in [1usize, 2, 3, 4, 5, 7, 8, 9, 16] {
            for target in [0usize, 3, 4, 7, 8, 9, 15, 16, 17, LONGEST_MATCH - 1, LONGEST_MATCH, LONGEST_MATCH + 10] {
                let mut block = noise(distance + target + 20);
                let earlier = 0;
                let at = distance;
                for i in 0..target.min(block.len() - at) {
                    block[at + i] = block[earlier + i];
                }
                if at + target < block.len() {
                    block[at + target] = block[earlier + target].wrapping_add(1);
                }
                let expected = block[at..]
                    .iter()
                    .zip(&block[earlier..])
                    .take_while(|(a, b)| a == b)
                    .take(LONGEST_MATCH)
                    .count();
                assert_eq!(match_len(&block, earlier, at), expected, "d={distance} t={target}");
            }
        }
        let mut short_block = vec![42u8; 7];
        assert_eq!(match_len(&short_block, 0, 1), 6);
        short_block[6] = 99;
        assert_eq!(match_len(&short_block, 0, 1), 5);
        for init_width in 0..32u32 {
            let init_bits = (0x5a5a_5a5au64) & ((1u64 << init_width) - 1);
            let sample = [0u8, 143, 144, 255, 144, 1, 255, 143, 144, 0];
            for len in 0..=sample.len() {
                let mut fast_out = Vec::new();
                let mut ref_out = Vec::new();
                let mut fast_w = Writer {
                    output: &mut fast_out,
                    pending: Code { bits: init_bits, width: init_width },
                };
                let mut ref_w = Writer {
                    output: &mut ref_out,
                    pending: Code { bits: init_bits, width: init_width },
                };
                fast_w.put_plain(&sample[..len]);
                for &b in &sample[..len] {
                    ref_w.put(Code::symbol(usize::from(b)));
                }
                fast_w.align();
                ref_w.align();
                assert_eq!(fast_out, ref_out, "init_width={init_width} len={len}");
            }
        }
        let boundary = vec![0u8; BLOCK];
        let mut compressed = Vec::new();
        deflate(&boundary, &mut compressed);
        assert_eq!(inflate_raw(&compressed, boundary.len()).unwrap(), boundary);
        let max_dist = [noise(WINDOW), vec![7u8; 258]].concat();
        let mut dist_input = max_dist.clone();
        dist_input.extend_from_slice(&max_dist[..258]);
        let mut out = Vec::new();
        deflate(&dist_input, &mut out);
        assert_eq!(inflate_raw(&out, dist_input.len()).unwrap(), dist_input);
    }
}
