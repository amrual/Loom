use crate::samples::{
    INTENSITY_LAYER3, INTENSITY_LAYER3_VALUES, JOINT_LAYER3, JOINT_LAYER3_VALUES, LOW_LAYER3,
    LOW_LAYER3_VALUES, MIXED_LAYER3, MIXED_LAYER3_VALUES,
};
use crate::sound_builder::Bits;
use crate::support::{
    assert_near, decode, frames, limits, number, reject, reject_with, shape, xorshift,
};
use loom_audio_payload::{Error, Limits};

#[derive(Clone, Copy)]
struct Frame {
    version: u8,
    layer: u8,
    bit_rate: u8,
    rate: u8,
    is_padded: bool,
    mode: u8,
    length: usize,
}

const PLAIN: Frame = Frame {
    version: 3,
    layer: 1,
    bit_rate: 9,
    rate: 0,
    is_padded: false,
    mode: 3,
    length: 417,
};

impl Frame {
    fn with(self, note: &[u8]) -> Vec<u8> {
        let second = 0xe1 | self.version << 3 | self.layer << 1;
        let third = self.bit_rate << 4 | self.rate << 2 | if self.is_padded { 2 } else { 0 };
        let head = [255, second, third, self.mode << 6];
        let side = if self.mode == 3 { 17 } else { 32 };
        let mut body = [&head[..], &vec![0; side], note].concat();
        body.resize(self.length + usize::from(self.is_padded), 0);
        body
    }

    fn bytes(self) -> Vec<u8> {
        self.with(&[])
    }
}

fn frame() -> Vec<u8> {
    PLAIN.bytes()
}

fn note(name: &str, values: &[u8], zeros: usize) -> Vec<u8> {
    [name.as_bytes(), values, &vec![0; zeros]].concat()
}

fn info(count: i64, start: i64, end: i64) -> Vec<u8> {
    [
        note("Info", &[number(1, 4), number(count, 4)].concat(), 0),
        note("LAME3.100", &[], 12),
        number(start << 12 | end, 3),
    ]
    .concat()
}

#[test]
fn encoded_sounds_match_the_reference_decoder() {
    for (data, values, rate, channels, length) in [
        (JOINT_LAYER3, JOINT_LAYER3_VALUES, 44100, 2, 4410),
        (LOW_LAYER3, LOW_LAYER3_VALUES, 8000, 1, 900),
        (INTENSITY_LAYER3, INTENSITY_LAYER3_VALUES, 22050, 2, 4032),
        (MIXED_LAYER3, MIXED_LAYER3_VALUES, 44100, 1, 5760),
    ] {
        let payload = decode(data);
        assert_eq!(shape(&payload), [rate, channels, length]);
        for (index, value) in values.iter().enumerate() {
            let place =
                index % channels as usize * length as usize + index * (length as usize / 13) + 7;
            assert_near(payload.samples[place], *value, 4e-6);
        }
    }
}

#[test]
fn an_encoded_tone_starts_on_the_same_sample() {
    let samples = decode(LOW_LAYER3).samples;
    for (index, sample) in samples[..860].iter().enumerate().skip(40) {
        assert_near(*sample, 0.4 * (index as f32 * 0.3).sin(), 0.05);
    }
}

#[test]
fn notes_around_the_frames_are_skipped() {
    let sound = frame().repeat(4);
    let page = vec![7; 300];
    let size = [0, 0, 2, 44];
    let first = [
        note("ID3", &[&[3, 0, 0][..], &size].concat(), 0),
        page.clone(),
    ]
    .concat();
    let footer = [&[4, 0, 16][..], &size].concat();
    let second = [
        note("ID3", &footer, 0),
        page.clone(),
        note("3DI", &footer, 0),
    ]
    .concat();
    let tag = note("TAG", &[], 125);
    let ape = note("APETAGEX", &[208, 7, 0, 0, 76, 1, 0, 0], 16);
    let last = [page.clone(), ape].concat();
    for parts in [
        vec![&sound],
        vec![&first, &sound],
        vec![&second, &sound],
        vec![&first, &second, &sound],
        vec![&sound, &tag],
        vec![&sound, &last, &tag],
        vec![&vec![0; 3], &sound],
        vec![&first, &vec![0, 0, 1, 2, 3], &sound],
    ] {
        let file: Vec<u8> = parts.into_iter().flatten().copied().collect();
        assert_eq!(decode(&file).frames, 4 * 1152);
    }
    let joined = |parts: &[&[u8]]| decode(&parts.concat()).frames;
    assert_eq!(joined(&[&sound, &page, &sound]), 8 * 1152);
    assert_eq!(joined(&[&sound, &page]), 4 * 1152);
    assert_eq!(joined(&[&sound, &frame()[..100]]), 5 * 1152);
    let endless = note("ID3", &[3, 0, 0, 127, 127, 127, 127], 0);
    reject(&[&endless[..], &sound].concat(), Error::Truncated);
    reject(&[&[1, 2, 3][..], &sound].concat(), Error::BadMagic);
    reject(&first, Error::BadFormat);
    for count in 1..=3 {
        let short = frame().repeat(count);
        let lyrics = note("LYRICSBEGIN", &[], 700);
        assert_eq!(joined(&[&short, &lyrics, &tag]), count as i64 * 1152);
    }
    assert_eq!(joined(&[&frame(), &frame(), &page, &sound]), 6 * 1152);
}

#[test]
fn a_frame_after_a_gap_has_no_old_bytes() {
    let mut side = Bits::default();
    side.put(&[
        (200, 9),
        (0, 9),
        (400, 12),
        (50, 9),
        (200, 8),
        (0, 4),
        (0, 1),
        (1, 5),
        (1, 5),
        (1, 5),
        (15, 4),
        (7, 3),
        (0, 3),
        (0, 59),
    ]);
    let empty = frame();
    let full = [&empty[..21], &[0x55; 396]].concat();
    let needy = [&empty[..4], &side.bytes, &[0; 396]].concat();
    let is_silent = |parts: &[&[u8]]| decode(&parts.concat()).samples.iter().all(|v| *v == 0.0);
    assert!(!is_silent(&[&full, &needy, &empty, &empty]));
    assert!(is_silent(&[
        &full,
        &[1, 2, 3, 4, 5],
        &needy,
        &empty,
        &empty
    ]));
    assert!(is_silent(&[&needy, &empty, &empty, &empty]));
    let half = |kept: i64| {
        let mut side = Bits::default();
        side.put(&[
            (100, 9),
            (0, 5),
            (kept, 4),
            (800, 12),
            (0, 47),
            (400, 12),
            (50, 9),
            (200, 8),
            (0, 4),
            (0, 1),
            (1, 5),
            (1, 5),
            (1, 5),
            (15, 4),
            (7, 3),
            (0, 3),
        ]);
        [&empty[..4], &side.bytes, &[0x55; 396]].concat()
    };
    assert!(!is_silent(&[&half(0), &empty, &empty, &empty]));
    for kept in [1, 8, 15] {
        assert!(is_silent(&[&half(kept), &empty, &empty, &empty]));
    }
}

#[test]
fn the_search_for_a_free_bit_rate_is_short() {
    let free = Frame {
        bit_rate: 0,
        length: 333,
        ..PLAIN
    };
    let sound = free.bytes().repeat(5);
    let file = |count: u32| {
        let mut bytes = vec![1u8; 46_000];
        for index in 0..count {
            let text = format!("{index:b}");
            let place = usize::from_str_radix(&text, 3).unwrap_or(0) * 4;
            bytes[place..place + 4].copy_from_slice(&[255, 251, 0, 0]);
        }
        [bytes, sound.clone()].concat()
    };
    assert_eq!(decode(&file(100)).frames, 5 * 1152);
    reject(&file(512), Error::BadFormat);
}

#[test]
fn the_silence_of_the_encoder_is_cut() {
    let sound = frame().repeat(4);
    let after = |note: Vec<u8>| [PLAIN.with(&note), sound.clone()].concat();
    let length = |note: Vec<u8>| decode(&after(note)).frames;
    assert_eq!(length(info(4, 576, 1000)), 4 * 1152 - 576 - 1000);
    assert_eq!(length(info(4, 0, 0)), 4 * 1152 - 529);
    assert_eq!(length(info(2, 576, 1000)), 2 * 1152 - 576 - 1000);
    let xing = note("Xing", &[number(1, 4), number(4, 4)].concat(), 0);
    assert_eq!(length(xing), 4 * 1152);
    let vbri = [note("", &[], 15), note("VBRI", &[], 0)].concat();
    assert_eq!(length(vbri), 4 * 1152);
    assert_eq!(length(info(0, 576, 1000)), 4 * 1152 - 576 - 529);
    reject(&after(info(1, 576, 4095)), Error::BadFormat);
    reject_with(
        &after(info(0xffff_ffff, 4095, 0)),
        Error::LimitExceeded,
        limits(1 << 20, 0.1, 1 << 20),
    );
}

#[test]
fn protected_layer3_frames_keep_the_encoder_trim_with_or_without_a_shifted_tag() {
    let sound = frame().repeat(4);
    for tag in [b"Info", b"Xing"] {
        let mut note = info(4, 576, 1000);
        note[..4].copy_from_slice(tag);
        for shift in [0, 2] {
            let mut first = PLAIN.with(&note);
            first.copy_within(4..PLAIN.length - shift, 4 + shift);
            first[1] &= !1;
            first[4..6].copy_from_slice(&[0xd0, 0xbf]);
            let file = [first, sound.clone()].concat();
            assert_eq!(decode(&file).frames, 4 * 1152 - 576 - 1000);
        }
    }
}

#[test]
fn exact_length_lame_tag_keeps_encoder_delay_and_padding() {
    let sound = frame().repeat(4);
    let compact = Frame {
        bit_rate: 4,
        mode: 0,
        length: 182,
        ..PLAIN
    };
    let head = [255, 0xfa, compact.bit_rate << 4, 0];
    for tag in [b"Info", b"Xing"] {
        for encoder in ["LAME3.100", "Lavf60.00", "Lavc60.00"] {
            let body = [
                &head[..],
                &[0xd0, 0xbf],
                &[0; 32],
                &tag[..],
                &number(0x0f, 4),
                &number(4, 4),
                &number(0, 4),
                &[0; 100],
                &number(0, 4),
                encoder.as_bytes(),
                &[0; 12],
                &number((576 << 12) | 1000, 3),
            ]
            .concat();
            assert_eq!(body.len(), compact.length);
            let file = [body, sound.clone()].concat();
            assert_eq!(decode(&file).frames, 4 * 1152 - 576 - 1000, "{tag:?} {encoder}");
        }
    }
}

#[test]
fn any_bit_rate_and_channel_count_may_follow() {
    let free: Vec<u8> = (0..5)
        .flat_map(|i| {
            Frame {
                bit_rate: 0,
                is_padded: i % 3 == 1,
                length: 333,
                ..PLAIN
            }
            .bytes()
        })
        .collect();
    assert_eq!(decode(&free).frames, 5 * 1152);
    let sizes: Vec<u8> = [(1, 104), (9, 417), (14, 1044), (5, 208)]
        .into_iter()
        .flat_map(|(bit_rate, length)| {
            Frame {
                bit_rate,
                length,
                ..PLAIN
            }
            .bytes()
        })
        .collect();
    assert_eq!(decode(&sizes).frames, 4 * 1152);
    let moded = |mode| Frame { mode, ..PLAIN }.bytes();
    let switched = decode(&[frame(), frame(), moded(0), moded(1), frame()].concat());
    assert_eq!((switched.channels, switched.frames), (2, 5 * 1152));
    for (version, rate, expected, length) in [
        (3, 1, 48000, 384),
        (3, 2, 32000, 576),
        (2, 0, 22050, 261),
        (2, 2, 16000, 360),
        (0, 0, 11025, 522),
        (0, 1, 12000, 480),
        (0, 2, 8000, 720),
    ] {
        let one = Frame {
            version,
            rate,
            length,
            ..PLAIN
        };
        let payload = decode(&one.bytes().repeat(4));
        let count = if version == 3 { 4608 } else { 2304 };
        assert_eq!((payload.rate, payload.frames), (expected, count));
    }
}

#[test]
fn bytes_of_a_missing_frame_are_silence() {
    let file = INTENSITY_LAYER3;
    let all = decode(file);
    let rest = decode(&file[131..]);
    assert_eq!(rest.frames, all.frames - 576);
    for channel in 0..2 {
        let end = &all.channel(channel)[frames(&all) - 2 * 576..];
        let other = &rest.channel(channel)[frames(&rest) - 2 * 576..];
        assert_eq!(rest.samples[channel as usize * frames(&rest)], 0.0);
        for (value, expected) in other.iter().zip(end) {
            assert_near(*value, *expected, 1e-6);
        }
    }
}

#[test]
fn other_sounds_and_long_sounds_are_refused() {
    for layer in [2, 3] {
        let other = Frame { layer, ..PLAIN }.bytes();
        reject(&other.repeat(4), Error::BadMagic);
    }
    let old = Frame {
        version: 1,
        ..PLAIN
    }
    .bytes();
    reject(&old.repeat(2), Error::BadMagic);
    let second = Frame { layer: 2, ..PLAIN }.bytes().repeat(4);
    let tag = note("ID3", &[4, 0, 0, 0, 0, 0, 0], 0);
    reject(&[tag, second].concat(), Error::BadFormat);
    reject(&frame()[..400], Error::BadFormat);
    let long = Frame {
        version: 0,
        rate: 2,
        length: 720,
        ..PLAIN
    }
    .bytes()
    .repeat(120);
    assert_eq!(decode(&long).frames, 120 * 576);
    reject_with(&long, Error::LimitExceeded, Limits::UNTRUSTED);
    reject_with(
        &long,
        Error::LimitExceeded,
        limits(long.len(), 60.0, 120 * 2304 + 12),
    );
    assert!(
        loom_audio_payload::decode_file(&long, limits(long.len(), 60.0, 120 * 2304 + 16)).is_ok()
    );
    let fast = Limits {
        min_sample_rate: 11025,
        ..limits(long.len(), 60.0, 24 << 20)
    };
    reject_with(&long, Error::BadFormat, fast);
}

#[test]
fn frames_with_any_fields_are_decoded() {
    let mut state = 88_172_645_463_325_252;
    for (version, length) in [(0, 522), (2, 261), (3, 417)] {
        for mode in 0..16u8 {
            for _ in 0..3 {
                let mut file = Vec::new();
                for _ in 0..4 {
                    let head = Frame {
                        version,
                        length,
                        ..PLAIN
                    }
                    .bytes();
                    file.extend(&head[..3]);
                    file.push(mode << 4);
                    file.extend((4..length).map(|_| ((xorshift(&mut state) >> 11) % 256) as u8));
                }
                let payload = decode(&file);
                assert_eq!(payload.frames, if version == 3 { 4608 } else { 2304 });
                assert_eq!(payload.validate(Limits::PLUGIN), Ok(()));
            }
        }
    }
}
