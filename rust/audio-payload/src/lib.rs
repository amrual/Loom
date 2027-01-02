#![forbid(unsafe_code)]

mod aac;
mod alac;
mod bits;
mod caf;
mod container;
mod flac;
mod interchange;
mod movie;
mod mp3;
mod pcmfile;
mod sound;
mod track;
mod transform;
mod vorbis;
mod wave;
pub use vorbis::decode_ogg;

pub use aac::decode_adts;
pub use caf::decode_caf;
pub use container::Container;
pub use flac::decode_flac;
pub use interchange::decode_interchange;
pub use movie::decode_movie;
pub use sound::Sound;
pub use wave::{decode_wave, open_wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    BadMagic,
    UnsupportedVersion,
    BadFormat,
    LimitExceeded,
    BadSamples,
    TrailingBytes,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_file_bytes: i64,
    pub max_seconds: f64,
    pub max_payload_bytes: i64,
    pub min_sample_rate: i64,
    pub max_sample_rate: i64,
    pub max_channels: i64,
    pub high_efficiency_core: bool,
}

impl Limits {
    pub const STANDARD: Self = Self {
        max_file_bytes: 32 << 20,
        max_seconds: 600.0,
        max_payload_bytes: 240 << 20,
        min_sample_rate: 8000,
        max_sample_rate: 48000,
        max_channels: 2,
        high_efficiency_core: false,
    };
    pub const PLUGIN: Self = Self {
        max_file_bytes: 2 << 20,
        max_seconds: 60.0,
        max_payload_bytes: 24 << 20,
        ..Self::STANDARD
    };
    pub const UNTRUSTED: Self = Self {
        max_file_bytes: 512 << 10,
        max_seconds: 8.0,
        max_payload_bytes: 4 << 20,
        ..Self::STANDARD
    };

    pub fn max_frames(self, rate: i64) -> i64 {
        ((self.max_seconds * rate as f64) as i64).max(0)
    }

    fn allows_format(&self, rate: i64, channels: usize) -> bool {
        rate > 0
            && rate >= self.min_sample_rate
            && rate <= self.max_sample_rate
            && channels > 0
            && i64::try_from(channels).is_ok_and(|c| c <= self.max_channels)
    }

    fn payload_size(&self, rate: i64, channels: usize, frames: usize) -> Result<usize, Error> {
        let max_frames = self.max_frames(rate);
        let length = frames
            .checked_mul(channels)
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_add(16))
            .ok_or(Error::LimitExceeded)?;
        if i64::try_from(frames).is_ok_and(|n| n <= max_frames)
            && i64::try_from(length).is_ok_and(|n| n <= self.max_payload_bytes)
        {
            Ok(length)
        } else {
            Err(Error::LimitExceeded)
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Payload {
    pub rate: i64,
    pub channels: i64,
    pub frames: i64,
    pub samples: Vec<f32>,
}

impl Payload {
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.rate as f64
    }

    pub fn channel(&self, index: i64) -> &[f32] {
        let Ok(frames) = usize::try_from(self.frames) else {
            return &[];
        };
        let Ok(channel) = usize::try_from(index) else {
            return &[];
        };
        if index >= self.channels || frames == 0 || channel >= self.samples.len() / frames {
            return &[];
        }
        let start = channel * frames;
        &self.samples[start..start + frames]
    }

    fn validate_layout(&self, limits: Limits) -> Result<(), Error> {
        let frames = usize::try_from(self.frames).map_err(|_| Error::BadFormat)?;
        let channels = usize::try_from(self.channels).map_err(|_| Error::BadFormat)?;
        if !limits.allows_format(self.rate, channels)
            || frames == 0
            || frames.checked_mul(channels) != Some(self.samples.len())
        {
            return Err(Error::BadFormat);
        }
        limits.payload_size(self.rate, channels, frames)?;
        Ok(())
    }

    pub fn validate(&self, limits: Limits) -> Result<(), Error> {
        self.validate_layout(limits)?;
        if self
            .samples
            .iter()
            .any(|x| x.to_bits() & 0x7fff_ffff > 4.0f32.to_bits())
        {
            return Err(Error::BadSamples);
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let count = self
            .samples
            .len()
            .checked_add(4)
            .ok_or(Error::LimitExceeded)?;
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| Error::LimitExceeded)?;
        words.extend([
            *b"TGA1",
            [1, 0, self.channels as u8, 0],
            (self.rate as u32).to_le_bytes(),
            (self.frames as u32).to_le_bytes(),
        ]);
        words.extend(self.samples.iter().map(|sample| sample.to_le_bytes()));
        Ok(words.into_flattened())
    }
}

#[derive(Debug)]
pub struct Pcm<'a> {
    rate: u32,
    channels: u8,
    frames: u32,
    samples: &'a [u8],
}

impl<'a> Pcm<'a> {
    pub fn parse(bytes: &'a [u8], limits: Limits) -> Result<Self, Error> {
        let header = bytes.first_chunk::<16>().ok_or(Error::Truncated)?;
        if &header[..4] != b"TGA1" {
            return Err(Error::BadMagic);
        }
        if header[4..6] != [1, 0] {
            return Err(Error::UnsupportedVersion);
        }
        let channels = header[6];
        let rate = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let frames = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
        if header[7] != 0 || frames == 0 || !limits.allows_format(rate.into(), channels.into()) {
            return Err(Error::BadFormat);
        }
        let size = limits.payload_size(rate.into(), channels.into(), frames as usize)?;
        match bytes.len().cmp(&size) {
            std::cmp::Ordering::Less => return Err(Error::Truncated),
            std::cmp::Ordering::Greater => return Err(Error::TrailingBytes),
            _ => {}
        }
        let samples = &bytes[16..];
        let peak = samples.as_chunks::<4>().0.iter().fold(0u32, |peak, b| {
            peak.max(u32::from_le_bytes(*b) & 0x7fff_ffff)
        });
        if peak > 4.0f32.to_bits() {
            return Err(Error::BadSamples);
        }
        Ok(Self {
            rate,
            channels,
            frames,
            samples,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn channels(&self) -> u8 {
        self.channels
    }
    pub fn frames(&self) -> u32 {
        self.frames
    }

    pub fn read(&self, channel: usize, first: usize, output: &mut [f32]) {
        let frames = self.frames as usize;
        if channel >= usize::from(self.channels) || first > frames || output.len() > frames - first
        {
            return;
        }
        let words = self.samples.as_chunks::<4>().0;
        let start = channel * frames + first;
        let Some(input) = words.get(start..).and_then(|w| w.get(..output.len())) else {
            return;
        };
        copy_words(input, output);
    }

    pub fn decode(&self) -> Result<Payload, Error> {
        let words = self.samples.as_chunks::<4>().0;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(words.len())
            .map_err(|_| Error::LimitExceeded)?;
        samples.extend(words.iter().map(|word| f32::from_le_bytes(*word)));
        Ok(Payload {
            rate: self.rate.into(),
            channels: self.channels.into(),
            frames: self.frames.into(),
            samples,
        })
    }
}

pub fn read_sample_bytes(bytes: &[u8], output: &mut [f32]) -> bool {
    let (words, tail) = bytes.as_chunks::<4>();
    if !tail.is_empty() || words.len() != output.len() {
        return false;
    }
    copy_words(words, output);
    true
}

fn copy_words(input: &[[u8; 4]], output: &mut [f32]) {
    for (sample, word) in output.iter_mut().zip(input) {
        let value = f32::from_le_bytes(*word);
        *sample = if value.is_finite() {
            value.clamp(-4.0, 4.0)
        } else {
            0.0
        };
    }
}

fn after_id3(input: &[u8]) -> &[u8] {
    let Some(head) = input.first_chunk::<10>().filter(|h| h.starts_with(b"ID3")) else {
        return input;
    };
    let size = head[6..10]
        .iter()
        .fold(0usize, |size, b| size << 7 | usize::from(b & 127));
    let overhead = if head[5] & 16 == 0 { 10 } else { 20 };
    input.get(size + overhead..).unwrap_or_default()
}

pub fn decode_file(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    open_file(input, limits)?.checked_payload(input, limits)
}

pub fn open_file(input: &[u8], limits: Limits) -> Result<Sound, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    let audio = after_id3(input);
    match Container::sniff(input) {
        Some(Container::Wav) => open_wave(input, limits),
        Some(Container::Caf) => caf::open(input, limits),
        Some(Container::M4a) => movie::open(input, limits),
        Some(Container::Aac) => aac::open(input, limits),
        None if audio.starts_with(b"fLaC") => flac::open(input, limits),
        None if audio.len() < input.len() && Container::sniff(audio) == Some(Container::Aac) => {
            aac::open(input, limits)
        }
        None if input.starts_with(b"FORM") => interchange::open(input, limits),
        None if input.starts_with(b"OggS") => vorbis::open_ogg(input, limits),
        None => mp3::open(input, limits),
    }
}

#[cfg(test)]
mod sample_tests {
    use super::{Error, Limits, Payload, Pcm};

    #[test]
    fn a_sample_window_must_fit_exactly_before_writing() {
        let data: Vec<_> = [-0.0f32, f32::NAN, 4.5]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let mut out = [7.; 3];
        for bad in [&data[..8], &data[..11]] {
            assert!(!super::read_sample_bytes(bad, &mut out));
            assert_eq!(out, [7.; 3]);
        }
        assert!(super::read_sample_bytes(&data, &mut out));
        assert_eq!(
            out.map(f32::to_bits),
            [(-0.0f32).to_bits(), 0, 4.0f32.to_bits()]
        );
    }

    #[test]
    fn duration_budgets_truncate_and_saturate_like_the_swift_limits() {
        for (seconds, frames) in [
            (0.0, 0),
            (-1.0, 0),
            (f64::NAN, 0),
            (0.51, 2),
            (f64::INFINITY, i64::MAX),
            (f64::MAX, i64::MAX),
        ] {
            let limits = Limits {
                max_seconds: seconds,
                ..Limits::STANDARD
            };
            assert_eq!(limits.max_frames(4), frames);
        }
    }

    #[test]
    fn validates_each_sample_at_every_position() {
        for n in [1, 2, 3, 4, 5, 8, 15, 16, 17, 40] {
            for position in 0..n {
                let mut payload = Payload {
                    rate: 48000,
                    channels: 1,
                    frames: n as i64,
                    samples: (0..n).map(|i| (i as f32 - 20.0) / 10.0).collect(),
                };
                for edge in [4.0, -4.0, -0.0, f32::from_bits(1)] {
                    payload.samples[position] = edge;
                    assert!(Pcm::parse(&payload.encode().unwrap(), Limits::STANDARD).is_ok());
                }
                let high = f32::from_bits(4.0f32.to_bits() + 1);
                for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, high, -high] {
                    payload.samples[position] = invalid;
                    assert_eq!(
                        Pcm::parse(&payload.encode().unwrap(), Limits::STANDARD).unwrap_err(),
                        Error::BadSamples
                    );
                }
            }
        }
    }

    #[test]
    fn clamps_partial_channel_reads_and_preserves_neighboring_samples() {
        let signal = |odd: [f32; 8]| {
            (0..80)
                .map(|i| {
                    if i % 3 == 0 {
                        odd[(i / 3) % 8]
                    } else {
                        i as f32 / 50.0
                    }
                })
                .collect::<Vec<_>>()
        };
        let samples = signal([
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            9.0,
            -9.0,
            4.0,
            -4.0,
            -0.0,
        ]);
        let expected = signal([0.0, 0.0, 0.0, 4.0, -4.0, 4.0, -4.0, -0.0]);
        let bytes: Vec<_> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        let pcm = Pcm {
            rate: 48000,
            channels: 2,
            frames: 40,
            samples: &bytes,
        };
        for ch in 0..2 {
            for frame in 0..40 {
                for count in 1..=40 - frame {
                    let offset = count % 4;
                    let mut output = vec![7.0; offset + count + frame % 3];
                    let mut wanted = output.clone();
                    let start = ch * 40 + frame;
                    wanted[offset..offset + count].copy_from_slice(&expected[start..start + count]);
                    pcm.read(ch, frame, &mut output[offset..offset + count]);
                    assert!(
                        output
                            .iter()
                            .zip(&wanted)
                            .all(|(a, b)| a.to_bits() == b.to_bits())
                    );
                }
            }
        }
    }
}
