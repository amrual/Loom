use super::*;

pub(super) struct Reader<'a> {
    pub bytes: &'a [u8],
    bit: usize,
}
impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit: 0 }
    }
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.bytes.split_at_checked(len).ok_or_else(damaged)?;
        self.bytes = tail;
        Ok(head)
    }
    pub fn byte(&mut self) -> Result<usize> {
        Ok(self.take(1)?[0] as usize)
    }
    pub fn number(&mut self, size: usize) -> Result<u32> {
        let mut word = [0; 4];
        word.get_mut(..size)
            .ok_or_else(damaged)?
            .copy_from_slice(self.take(size)?);
        Ok(u32::from_le_bytes(word))
    }
    pub fn float(&mut self) -> Result<f32> {
        let value = f32::from_bits(self.number(4)?);
        value.is_finite().then_some(value).ok_or_else(damaged)
    }
    pub fn count(&mut self) -> Result<usize> {
        let mut value = 0u64;
        for shift in (0..35).step_by(7) {
            let next = self.byte()?;
            value |= ((next & 127) as u64) << shift;
            if next < 128 {
                return (value <= i32::MAX as u64)
                    .then_some(value as usize)
                    .ok_or_else(damaged);
            }
        }
        Err(damaged())
    }
    pub fn bits(&mut self, n: usize) -> Result<u32> {
        if n > 32 {
            return Err(damaged());
        }
        let last = self.bit + n;
        let word = if let Some(word) = self.bytes.first_chunk() {
            u64::from_le_bytes(*word)
        } else {
            let mut scratch = [0; 8];
            let len = last.div_ceil(8);
            scratch[..len].copy_from_slice(self.bytes.get(..len).ok_or_else(damaged)?);
            u64::from_le_bytes(scratch)
        };
        let value = word >> self.bit & ((1 << n) - 1);
        self.take(last / 8)?;
        self.bit = last % 8;
        Ok(value as u32)
    }
    pub fn align(&mut self) -> Result<()> {
        if self.bit != 0 {
            self.take(1)?;
            self.bit = 0
        }
        Ok(())
    }
    pub fn flags(&mut self) -> Result<Flags<'a>> {
        let share = 256 - self.byte()? as u32;
        Ok(Flags {
            coder: self.coder(4096)?,
            share,
        })
    }
    fn coder(&mut self, base: u32) -> Result<Coder<'a>> {
        let len = self.count()?;
        let data = self.take(len)?;
        let size = (data.last().ok_or_else(damaged)? >> 6) as usize + 1;
        let (bytes, word) = data.split_at(len.checked_sub(size).ok_or_else(damaged)?);
        let state = (Reader::new(word).number(size)? & ((1 << (size * 8 - 2)) - 1)) + base;
        if state >= base * 256 {
            return Err(damaged());
        }
        Ok(Coder { bytes, base, state })
    }
    pub fn symbols(&mut self, count: usize, components: usize) -> Result<Vec<u32>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut values = Vec::with_capacity(count);
        match self.byte()? {
            0 => {
                let table = Table::read(self, 12, count / components)?;
                let mut coder = self.coder(1 << 14)?;
                for _ in 0..count / components {
                    let size = coder.symbol(&table) as usize;
                    for _ in 0..components {
                        values.push(self.bits(size)?)
                    }
                }
                self.align()?;
            }
            1 => {
                let length = self.byte()?;
                if !(1..=18).contains(&length) {
                    return Err(damaged());
                }
                let precision = (3 * length / 2).clamp(12, 20);
                let table = Table::read(self, precision, count)?;
                let mut coder = self.coder(4 << precision)?;
                values.extend((0..count).map(|_| coder.symbol(&table)))
            }
            _ => return Err(damaged()),
        }
        Ok(values)
    }
    pub fn metadata(&mut self) -> Result<()> {
        for _ in 0..self.count()? {
            self.count()?;
            self.element(0)?;
        }
        self.element(0)
    }
    fn element(&mut self, depth: usize) -> Result<()> {
        if depth >= 32 {
            return Err(LimitExceeded("Draco metadata is nested too deeply".into()));
        }
        for _ in 0..self.count()? {
            let size = self.byte()?;
            self.take(size)?;
            let size = self.count()?;
            self.take(size)?;
        }
        for _ in 0..self.count()? {
            let size = self.byte()?;
            self.take(size)?;
            self.element(depth + 1)?;
        }
        Ok(())
    }
}
struct Coder<'a> {
    bytes: &'a [u8],
    base: u32,
    state: u32,
}
impl Coder<'_> {
    fn refill(&mut self) {
        if let Some((&last, rest)) = self.bytes.split_last() {
            self.bytes = rest;
            self.state = self.state << 8 | u32::from(last)
        }
    }
    #[inline]
    fn symbol(&mut self, table: &Table) -> u32 {
        while self.state < self.base && !self.bytes.is_empty() {
            self.refill()
        }
        let rest = self.state & ((1 << table.bits) - 1);
        let id = if table.direct {
            table.symbols[rest as usize]
        } else if !table.buckets.is_empty() {
            let bucket = (rest >> table.bucket_shift) as usize;
            let lo = table.buckets[bucket] as usize;
            let hi = table.buckets[bucket + 1] as usize;
            let slot = if lo == hi {
                lo
            } else if hi - lo <= 8 {
                let mut at = lo;
                while at < hi && table.entries[table.symbols[at + 1] as usize].1 <= rest {
                    at += 1;
                }
                at
            } else {
                lo + table.symbols[lo + 1..=hi]
                    .partition_point(|&i| table.entries[i as usize].1 <= rest)
            };
            table.symbols[slot]
        } else {
            let slot = table
                .symbols
                .partition_point(|&i| table.entries[i as usize].1 <= rest);
            table.symbols[slot - 1]
        };
        let (share, start) = table.entries[id as usize];
        self.state = (self.state >> table.bits) * share + (rest - start);
        id
    }
}
pub(super) struct Flags<'a> {
    coder: Coder<'a>,
    share: u32,
}
impl Flags<'_> {
    pub fn next(&mut self) -> bool {
        let c = &mut self.coder;
        if c.state < c.base {
            c.refill()
        }
        let whole = (c.state >> 8) * self.share;
        let rest = c.state & 255;
        if rest >= self.share {
            c.state -= whole + self.share;
            false
        } else {
            c.state = whole + rest;
            true
        }
    }
}
struct Table {
    bits: usize,
    entries: Vec<(u32, u32)>,
    direct: bool,
    symbols: Vec<u32>,
    bucket_shift: usize,
    buckets: Vec<u32>,
}
impl Table {
    fn read(r: &mut Reader<'_>, bits: usize, reads: usize) -> Result<Self> {
        let total = 1usize << bits;
        let count = r.count()?;
        if !(1..=1 << 18).contains(&count) {
            return Err(damaged());
        }
        let direct = reads >= total / 8;
        let bucket_bits = if !direct && reads >= 64 {
            bits.min(12).min(reads.ilog2() as usize)
        } else {
            0
        };
        let bucket_shift = bits - bucket_bits;
        let bucket_mask = (1usize << bucket_shift) - 1;
        let bucket_count = if bucket_bits > 0 { 1usize << bucket_bits } else { 0 };
        let mut buckets = if bucket_count > 0 {
            vec![0u32; bucket_count + 1]
        } else {
            Vec::new()
        };
        let mut entries = Vec::new();
        let mut symbols = Vec::new();
        let mut filled = 0;
        while entries.len() < count {
            let first = r.byte()?;
            if first & 3 == 3 {
                let end = entries.len() + (first >> 2) + 1;
                if end > count {
                    return Err(damaged());
                }
                entries.resize(end, (0, 0));
                continue;
            }
            let mut share = first >> 2;
            for j in 0..(first & 3) {
                share |= r.byte()? << (8 * j + 6)
            }
            if share > total - filled {
                return Err(damaged());
            }
            let id = entries.len() as u32;
            entries.push((share as u32, filled as u32));
            if direct {
                symbols.resize(symbols.len() + share, id)
            } else if share != 0 {
                if bucket_count > 0 {
                    let slot = symbols.len() as u32;
                    let first = (filled + bucket_mask) >> bucket_shift;
                    let last = ((filled + share + bucket_mask) >> bucket_shift).min(bucket_count);
                    if first < last {
                        buckets[first..last].fill(slot);
                    }
                }
                symbols.push(id)
            }
            filled += share;
        }
        if filled != total {
            return Err(damaged());
        }
        if bucket_count > 0 {
            buckets[bucket_count] = (symbols.len() - 1) as u32;
        }
        Ok(Self {
            bits,
            entries,
            direct,
            symbols,
            bucket_shift,
            buckets,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(out: &mut Vec<u8>, mut value: usize) {
        loop {
            let mut byte = (value & 127) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 128;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn encode_table(shares: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint(&mut out, shares.len());
        let mut i = 0;
        while i < shares.len() {
            if shares[i] == 0 {
                let mut run = 0;
                while i + run < shares.len() && shares[i + run] == 0 && run < 64 {
                    run += 1;
                }
                out.push(((run - 1) << 2 | 3) as u8);
                i += run;
                continue;
            }
            let s = shares[i] as usize;
            if s < 64 {
                out.push((s << 2) as u8);
            } else if s < (1 << 14) {
                out.push(((s & 63) << 2 | 1) as u8);
                out.push((s >> 6) as u8);
            } else {
                out.push(((s & 63) << 2 | 2) as u8);
                out.push((s >> 6) as u8);
                out.push((s >> 14) as u8);
            }
            i += 1;
        }
        out
    }

    fn lookup_symbol(table: &Table, rest: u32) -> u32 {
        let mut coder = Coder {
            bytes: &[],
            base: 1,
            state: rest,
        };
        coder.symbol(table)
    }

    fn reference_symbol(table: &Table, rest: u32) -> u32 {
        if table.direct {
            table.symbols[rest as usize]
        } else {
            let slot = table
                .symbols
                .partition_point(|&i| table.entries[i as usize].1 <= rest);
            table.symbols[slot - 1]
        }
    }

    #[test]
    fn bucket_lookup_matches_binary_search_across_distributions() {
        let mut clustered = vec![1u32; 20];
        clustered.push(0);
        clustered.push(0);
        clustered.push(4096 - 20);

        let aligned: Vec<u32> = (0..16)
            .flat_map(|i| if i % 3 == 0 { vec![0, 256] } else { vec![256] })
            .collect();

        let single = vec![4096u32];

        let mut uniform = vec![64u32; 64];
        uniform[0] += 1;
        uniform[1] -= 1;

        for (shares, bits, reads) in [
            (single, 12, 400),
            (clustered, 12, 400),
            (aligned, 12, 400),
            (uniform.clone(), 12, 400),
            (uniform.clone(), 12, 64),
            (uniform.clone(), 12, 16),
            (uniform, 12, 1024),
        ] {
            let bytes = encode_table(&shares);
            let mut reader = Reader::new(&bytes);
            let table = Table::read(&mut reader, bits, reads).unwrap();
            for rest in 0..(1u32 << bits) {
                assert_eq!(
                    lookup_symbol(&table, rest),
                    reference_symbol(&table, rest),
                    "bits={bits} reads={reads} rest={rest}"
                );
            }
        }

        let mut large = vec![1u32; 24];
        large.push((1 << 18) / 2);
        large.push((1 << 18) / 2 - 24);
        let bytes = encode_table(&large);
        let mut reader = Reader::new(&bytes);
        let table = Table::read(&mut reader, 18, 16_000).unwrap();
        assert!(!table.buckets.is_empty());
        let mut start = 0u32;
        for &share in &large {
            if share > 0 {
                for probe in [start, start + share / 2, start + share - 1] {
                    assert_eq!(
                        lookup_symbol(&table, probe),
                        reference_symbol(&table, probe),
                        "probe={probe}"
                    );
                }
                start += share;
            }
        }
    }
}
