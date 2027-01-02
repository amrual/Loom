use crate::Error;
use std::ops::Range;
#[derive(Clone, Copy, Default)]
pub(super) struct Header {
    pub version: usize,
    index: usize,
    pub channels: usize,
    pub stereo: usize,
    bitrate: usize,
    padded: bool,
    pub crc: bool,
}
impl Header {
    pub fn new(data: &[u8], offset: usize) -> Option<Self> {
        let h = data.get(offset..)?.first_chunk::<4>()?;
        if h[0] != 255
            || h[1] & 0xe6 != 0xe2
            || h[1] & 0x18 == 8
            || h[2] >> 4 == 15
            || h[2] >> 2 & 3 == 3
        {
            return None;
        }
        let version = match h[1] & 0x18 {
            0x18 => 0,
            0x10 => 1,
            _ => 2,
        };
        let bitrate = if version == 0 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
        }[usize::from(h[2] >> 4)];
        Some(Self {
            version,
            index: usize::from((h[2] >> 2) & 3),
            channels: if h[3] >> 6 == 3 { 1 } else { 2 },
            stereo: if h[3] >> 6 == 1 {
                usize::from((h[3] >> 4) & 3)
            } else {
                0
            },
            bitrate,
            padded: h[2] & 2 != 0,
            crc: h[1] & 1 == 0,
        })
    }
    pub fn rate(self) -> u32 {
        [44100, 48000, 32000][self.index] >> self.version
    }
    pub fn place(self) -> usize {
        3 * self.version + self.index
    }
    pub fn granules(self) -> usize {
        if self.version == 0 { 2 } else { 1 }
    }
    pub fn side(self) -> usize {
        if self.version == 0 {
            if self.channels == 1 { 17 } else { 32 }
        } else if self.channels == 1 {
            9
        } else {
            17
        }
    }
    fn len(self) -> usize {
        (if self.version == 0 { 144000 } else { 72000 }) * self.bitrate / self.rate() as usize
            + usize::from(self.padded)
    }
    fn continues(self, other: Self) -> bool {
        self.version == other.version
            && self.index == other.index
            && (self.bitrate == 0) == (other.bitrate == 0)
    }
}
pub(super) struct File {
    pub header: Header,
    pub channels: usize,
    pub packets: Vec<Range<usize>>,
    pub skipped: usize,
    pub end: usize,
}
fn first(data: &[u8]) -> usize {
    data.iter().position(|&v| v != 0).unwrap_or(0)
}
pub(crate) fn starts(data: &[u8]) -> bool {
    let pos = first(data);
    data[pos..].starts_with(b"ID3") || Header::new(data, pos).is_some()
}
fn trim(data: &[u8]) -> Result<Range<usize>, Error> {
    let mut pos = first(data);
    let mut end = data.len();
    while end - pos >= 10 && data[pos..].starts_with(b"ID3") {
        let size = data[pos + 6..pos + 10]
            .iter()
            .fold(0usize, |a, &n| a << 7 | usize::from(n & 127));
        pos = pos
            .checked_add(size + if data[pos + 5] & 16 == 0 { 10 } else { 20 })
            .filter(|&p| p <= end)
            .ok_or(Error::Truncated)?;
    }
    if end - pos >= 128 && data[end - 128..].starts_with(b"TAG") {
        end -= 128;
    }
    if end - pos >= 32 && data[end - 32..].starts_with(b"APETAGEX") {
        let n = u32::from_le_bytes(
            data[end - 20..end - 16]
                .try_into()
                .map_err(|_| Error::Truncated)?,
        ) as usize
            + if data[end - 9] & 128 != 0 { 32 } else { 0 };
        if n <= end - pos {
            end -= n;
        }
    }
    Ok(pos..end)
}
fn length(data: &[u8], p: usize, first: Header, free: usize, end: usize) -> Option<usize> {
    if p >= end {
        return None;
    }
    let h = Header::new(data, p)?;
    if !h.continues(first) {
        return None;
    }
    if h.bitrate > 0 {
        Some(h.len())
    } else {
        (free > 0).then_some(free + usize::from(h.padded))
    }
}
fn follows(
    data: &[u8],
    start: usize,
    first: Header,
    free: usize,
    end: usize,
    count: usize,
) -> bool {
    let mut p = start;
    for _ in 0..count {
        let Some(n) = length(data, p, first, free, end) else {
            return false;
        };
        p += n;
        if p >= end {
            return p == end || start + n < end;
        }
    }
    length(data, p, first, free, end).is_some()
}
fn free_len(data: &[u8], p: usize, h: Header, end: usize, steps: &mut usize) -> usize {
    let nearest = p + 4 + h.side();
    for j in nearest..end.saturating_sub(4).min(p + 5760).min(nearest + *steps) {
        *steps -= 1;
        let Some(next) = Header::new(data, j).filter(|v| v.continues(h)) else {
            continue;
        };
        let n = j - p - usize::from(h.padded);
        let third = j + n + usize::from(next.padded);
        if third == end || third < end && Header::new(data, third).is_some_and(|v| v.continues(h)) {
            return n;
        }
    }
    0
}
impl File {
    pub fn new(data: &[u8]) -> Result<Self, Error> {
        let sound = trim(data)?;
        let mut p = sound.start;
        let mut head = None;
        let mut free = 0;
        let mut steps = 1 << 20;
        while p < sound.end.min(sound.start + 65536) && head.is_none() {
            if let Some(h) = Header::new(data, p) {
                free = if h.bitrate == 0 {
                    free_len(data, p, h, sound.end, &mut steps)
                } else {
                    0
                };
                if follows(data, p, h, free, sound.end, 3) {
                    head = Some(h);
                }
            }
            if head.is_none() {
                p += 1;
            }
        }
        if let Some(h) = Header::new(data, sound.start).filter(|h| {
            h.bitrate > 0 && h.len() <= sound.len() && head.is_none_or(|n| h.continues(n))
        }) {
            p = sound.start;
            head = Some(h);
        }
        let header = head.ok_or(Error::BadFormat)?;
        let mut channels = header.channels;
        let mut packets = Vec::new();
        while let Some(n) = length(data, p, header, free, sound.end) {
            packets.try_reserve(1).map_err(|_| Error::LimitExceeded)?;
            packets.push(p..(p + n).min(sound.end));
            channels = channels.max(Header::new(data, p).map_or(1, |h| h.channels));
            p += n;
            if p < sound.end && !Header::new(data, p).is_some_and(|h| h.continues(header)) {
                while p < sound.end
                    && !Header::new(data, p).is_some_and(|h| {
                        h.continues(header) && follows(data, p, h, free, sound.end, 1)
                    })
                {
                    p += 1;
                }
            }
        }
        let mut skipped = 0;
        let mut end = usize::MAX;
        let packet = data
            .get(packets.first().ok_or(Error::BadFormat)?.clone())
            .ok_or(Error::Truncated)?;
        let word = |offset: usize| {
            packet
                .get(offset..)
                .and_then(|s| s.first_chunk::<4>())
                .map_or(0, |v| u32::from_be_bytes(*v))
        };
        let is_xing = |at| matches!(word(at), 0x58696e67 | 0x496e666f);
        let mut offset = 4 + header.side();
        if header.crc && !is_xing(offset) {
            offset += 2;
        }
        if word(36) == 0x56425249 {
            packets.remove(0);
        } else if is_xing(offset) {
            let flags = word(offset + 4);
            let frames = word(offset + 8);
            offset += 8 + [4, 4, 100, 4]
                .iter()
                .enumerate()
                .filter(|(i, _)| flags & (1 << i) != 0)
                .map(|(_, n)| n)
                .sum::<usize>();
            if matches!(word(offset), 0x4c414d45 | 0x4c617666 | 0x4c617663)
                && let Some(&[a, b, c]) =
                    packet.get(offset + 21..).and_then(|s| s.first_chunk::<3>())
            {
                let gaps = u32::from_be_bytes([0, a, b, c]);
                skipped = (gaps >> 12) as usize + 529;
                if flags & 1 != 0 && frames > 0 {
                    end = (frames as usize * header.granules() * 576 + 529)
                        .saturating_sub((gaps & 0xfff) as usize);
                }
            }
            packets.remove(0);
        }
        Ok(Self {
            header,
            channels,
            packets,
            skipped,
            end,
        })
    }
}
