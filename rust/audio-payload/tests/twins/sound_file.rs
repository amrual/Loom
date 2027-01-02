use crate::samples::{
    CLICKS, CLICKS_VALUES, DEEP_LOSSLESS, INTENSITY_LAYER3, JOINT_LOSSLESS, LONG_LOSSLESS,
    LOW_LAYER3, NOISE, NOISE_VALUES, RAW_LOSSLESS, STEREO_LOSSLESS, SWEEP, SWEEP_VALUES,
};
use crate::sound_builder::{
    Bits, Channel, Core, Lossless, Movie, aac, core_audio, lossless, lossless_packet, packet,
    setup, setup_with, stream,
};
use crate::support::{
    decode, decode_with, frames, limits, number, reject, reject_with, shape, step, xorshift,
};
use loom_audio_payload::{Error, Limits, Payload, decode_file};
use std::f64::consts::PI;

fn source(count: i64, channels: i64, is_deep: bool, seed: u32) -> Vec<Vec<f32>> {
    let mut state = seed;
    let mut planes = vec![Vec::new(); channels as usize];
    for frame in 0..count {
        for channel in 0..channels {
            step(&mut state);
            let value = (((frame * (37 + channel * 8)) % 2048 - 1024).abs() - 512) * 24
                + i64::from(state >> 28)
                - 8;
            planes[channel as usize].push(if is_deep {
                (value << 8 | i64::from(state >> 8 & 255)) as f32 / 8_388_608.0
            } else {
                value as f32 / 32768.0
            });
        }
    }
    planes
}

#[track_caller]
fn assert_close_to(values: &[f32], expected: &[f32], accuracy: f32) {
    assert_eq!(values.len(), expected.len());
    let worst = values
        .iter()
        .zip(expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst <= accuracy, "worst {worst}");
}

#[track_caller]
fn assert_close(values: &[f32], expected: &[f32]) {
    assert_close_to(values, expected, 2e-6);
}

fn tone(lines: &[(usize, f64)], count: usize) -> Vec<f32> {
    let block = |index: usize| {
        let window = (PI / 2048.0 * (index as f64 + 0.5)).sin();
        window
            * lines.iter().fold(0.0, |sum, (line, value)| {
                sum + value * (PI / 1024.0 * (index as f64 + 512.5) * (*line as f64 + 0.5)).cos()
            })
    };
    let head: Vec<f64> = (0..1024).map(block).collect();
    let tail: Vec<f64> = (1024..2048).map(block).collect();
    (0..count)
        .flat_map(|frame| (0..1024).map(move |i| (frame, i)))
        .map(|(frame, i)| (head[i] + if frame > 0 { tail[i] } else { 0.0 }) as f32)
        .collect()
}

fn sound_with(channels: i64, tables: &[u8], packets: &[Vec<u8>]) -> Result<Payload, Error> {
    let file = aac(tables, packets, packets.len() as i64 * 1024, channels);
    let payload = decode_file(&file, Limits::PLUGIN)?;
    assert_eq!(payload.validate(Limits::PLUGIN), Ok(()));
    Ok(payload)
}

fn sound(channels: i64, packets: &[Vec<u8>]) -> Payload {
    sound_with(channels, &setup(channels), packets).unwrap()
}

fn mono(body: impl FnOnce(&mut Bits)) -> Vec<u8> {
    packet(|bits| {
        bits.write(0, 7);
        body(bits);
    })
}

fn lined(lines: &[(usize, i64)]) -> Vec<u8> {
    mono(|bits| {
        bits.channel(Channel {
            lines: lines.to_vec(),
            ..Channel::default()
        });
    })
}

fn twice(packet: Vec<u8>) -> [Vec<u8>; 2] {
    [packet.clone(), packet]
}

#[test]
fn apple_lossless_returns_the_exact_source() {
    let long = decode(LONG_LOSSLESS);
    assert_eq!(shape(&long), [22050, 1, 4300]);
    assert_eq!(long.samples, source(4300, 1, false, 1)[0]);
    let stereo = decode(STEREO_LOSSLESS);
    assert_eq!(shape(&stereo), [44100, 2, 600]);
    assert_eq!(stereo.samples, source(600, 2, false, 2).concat());
    let deep = decode(DEEP_LOSSLESS);
    assert_eq!(shape(&deep), [48000, 2, 300]);
    assert_eq!(deep.samples, source(300, 2, true, 3).concat());
    let joint = decode(JOINT_LOSSLESS);
    let mut state = 9u32;
    for frame in 0..2600i64 {
        step(&mut state);
        let is_quiet = frame % 1500 < 900;
        let left = if is_quiet {
            0
        } else {
            ((frame * 29 % 512 - 256).abs() - 128) * 40
        };
        let right = if is_quiet {
            0
        } else {
            left + i64::from(state >> 30)
        };
        assert_eq!(
            [joint.channel(0), joint.channel(1)].map(|c| c[frame as usize]),
            [left, right].map(|v| v as f32 / 32768.0)
        );
    }
    let mut state = 5u32;
    let raw: Vec<f32> = (0..200)
        .map(|_| {
            step(&mut state);
            ((state >> 16) as i64 - 32768) as f32 / 32768.0
        })
        .collect();
    assert_eq!(decode(RAW_LOSSLESS).samples, raw);
}

#[test]
fn rare_lossless_packets_are_read() {
    let one = |residuals: &[i64], form: Lossless| {
        let packets = [lossless_packet(&[residuals], form)];
        let count = residuals.len() as i64;
        lossless(16, &packets, count, 4, 1)
    };
    let values =
        |file: Vec<u8>| -> Vec<f32> { decode(&file).samples.iter().map(|v| v * 32768.0).collect() };
    let residuals = [50, -30, 20, -45];
    for (mode, count) in [(15, 0), (0, 31)] {
        let form = Lossless {
            mode,
            weights: &vec![0; count],
            ..Lossless::default()
        };
        assert_eq!(values(one(&residuals, form)), [50.0, 20.0, 40.0, -5.0]);
    }
    let weighted = Lossless {
        weights: &[16, 0],
        ..Lossless::default()
    };
    assert_eq!(
        values(one(&[50, 30, 20, 45], weighted)),
        [50.0, 80.0, 100.0, 145.0]
    );
    assert_eq!(
        values(one(&[90, -60, 40], Lossless::default())),
        [90.0, -60.0, 40.0]
    );
    let paired = |mix| {
        let form = Lossless {
            width: 17,
            mix,
            ..Lossless::default()
        };
        let planes: [&[i64]; 2] = [&[100, 200, -300, 400], &[40, -80, 60, 20]];
        values(lossless(16, &[lossless_packet(&planes, form)], 4, 4, 2))
    };
    assert_eq!(
        paired((2, 1)),
        [130.0, 140.0, -255.0, 415.0, 90.0, 220.0, -315.0, 395.0]
    );
    assert_eq!(paired((1, -1))[..4], [160.0, 80.0, -210.0, 430.0]);
    let residuals: &[i64] = &[90, -60, 40];
    let packets = [lossless_packet(&[residuals], Lossless::default())];
    let narrow = lossless(16, &packets, 3, 4, 2);
    assert!(decode_file(&narrow, Limits::PLUGIN).is_err());
}

fn restored(residuals: &[i64], start: &[i64], shift: i64, width: i64) -> Vec<i64> {
    let mut weights = start.to_vec();
    let mut values: Vec<i64> = Vec::new();
    for (frame, &residual) in residuals.iter().enumerate() {
        let recent: Vec<i64> = values
            .iter()
            .rev()
            .take(weights.len() + 1)
            .copied()
            .collect();
        let sign = residual.signum();
        let mut error = residual;
        let mut sum = residual + values.last().copied().unwrap_or(0);
        if frame > weights.len() {
            let base = recent[weights.len()];
            let total = (0..weights.len()).fold(1i64 << (shift - 1), |sum, i| {
                sum + weights[i] * (recent[i] - base)
            });
            sum = residual + base + (i64::from(total as i32) >> shift);
            for index in (0..weights.len()).rev() {
                if error * sign <= 0 {
                    continue;
                }
                let difference = base - recent[index];
                let change = difference.signum() * sign;
                weights[index] -= change;
                error -= (weights.len() - index) as i64 * ((change * difference) >> shift);
            }
        }
        values.push((sum << (64 - width)) >> (64 - width));
    }
    values
}

#[test]
fn lossless_prediction_follows_the_plain_formula() {
    let mut state = 77u32;
    let mut random = |size: i64| {
        step(&mut state);
        i64::from(state >> 8) % (2 * size + 1) - size
    };
    for (depth, size) in [(16, 900), (24, 20_000), (32, 20_000)] {
        for count in [1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 30] {
            for shift in [5, 9] {
                let weights: Vec<i64> = (0..count).map(|_| random(30)).collect();
                let residuals: Vec<i64> = (0..400)
                    .map(|i| random(if i % 4 == 3 { 6 } else { size }))
                    .collect();
                let form = Lossless {
                    width: depth as usize,
                    shift,
                    weights: &weights,
                    ..Lossless::default()
                };
                let packets = [lossless_packet(&[&residuals], form)];
                let expected: Vec<f32> = restored(&residuals, &weights, shift, depth)
                    .iter()
                    .map(|v| *v as f32 / (1i64 << (depth - 1)) as f32)
                    .collect();
                let file = lossless(depth, &packets, 400, 400, 1);
                assert_eq!(decode(&file).samples, expected, "{depth} {count} {shift}");
            }
        }
    }
}

#[test]
fn encoded_sounds_match_the_reference_decoder() {
    for (data, values, rate, channels, count) in [
        (CLICKS, CLICKS_VALUES, 44100, 2, 4410),
        (NOISE, NOISE_VALUES, 32000, 2, 4800),
        (SWEEP, SWEEP_VALUES, 22050, 1, 6144),
    ] {
        let payload = decode(data);
        assert_eq!(shape(&payload), [rate, channels, count]);
        let (channels, count) = (channels as usize, count as usize);
        let found: Vec<f32> = (0..12)
            .map(|i| payload.samples[i % channels * count + i * (count / 13) + 7])
            .collect();
        assert_close(&found, values);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn every_bit_of_layer3_sounds_stays_the_same_on_linux() {
    for (name, data, expected) in [
        (
            "joint",
            crate::samples::JOINT_LAYER3,
            0x744e_5003_0520_0e26u64,
        ),
        ("low", LOW_LAYER3, 0xe127_2018_1499_8a18),
        ("intensity", INTENSITY_LAYER3, 0xf5c1_bba5_0730_ef5e),
        ("mixed", crate::samples::MIXED_LAYER3, 0xe541_edd6_a90a_8858),
    ] {
        let hash = decode(data)
            .samples
            .iter()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, v| {
                (hash ^ u64::from(v.to_bits())).wrapping_mul(0x100_0000_01b3)
            });
        assert_eq!(hash, expected, "{name}");
    }
}

#[test]
fn lines_and_pulses_follow_the_formula_of_the_standard() {
    let plain = lined(&[(8, 1), (20, -1)]);
    let payload = sound(1, &[plain.clone(), plain.clone(), plain]);
    assert_close(&payload.samples, &tone(&[(8, 1.0), (20, -1.0)], 3));
    let quiet = mono(|bits| {
        bits.channel(Channel {
            gain: 192,
            lines: vec![(36, 1)],
            ..Channel::default()
        });
    });
    assert_close(&sound(1, &twice(quiet)).samples, &tone(&[(36, 0.25)], 2));
    let pulsed = mono(|bits| {
        bits.channel(Channel {
            gain: 188,
            lines: vec![(8, 1)],
            pulses: vec![(0, 3), (5, 2)],
            ..Channel::default()
        });
    });
    let lines = [
        (8, 4f64.powf(4.0 / 3.0) / 8.0),
        (13, -(2f64.powf(4.0 / 3.0)) / 8.0),
    ];
    assert_close(&sound(1, &twice(pulsed)).samples, &tone(&lines, 2));
    let halves = [vec![(0, 3)], vec![(0, 3), (5, 2)]].map(|pulses| {
        let half = mono(|bits| {
            bits.channel(Channel {
                gain: 188,
                lines: vec![(8, 1)],
                pulses,
                sections: vec![(1, 3), (0, 7)],
                factors: vec![(0, 3)],
                ..Channel::default()
            });
        });
        sound(1, &twice(half)).samples
    });
    assert_eq!(halves[0], halves[1]);
}

fn book_packet(gain: i64, book: i64, codes: &[(i64, usize)]) -> Vec<u8> {
    mono(|bits| {
        bits.channel(Channel {
            gain,
            sections: vec![(0, 2), (book, 1), (0, 7)],
            codes: codes.to_vec(),
            factors: vec![(0, 1)],
            ..Channel::default()
        });
    })
}

#[test]
fn every_codebook_gives_the_lines_of_the_standard() {
    type Case<'a> = (i64, &'a [(i64, usize)], &'a [(usize, f64)]);
    let cases: [Case; 13] = [
        (1, &[(16, 5)], &[(8, 1.0)]),
        (2, &[(2, 4)], &[(8, 1.0)]),
        (2, &[(6, 5)], &[(8, -1.0)]),
        (3, &[(24, 5), (1, 2)], &[(8, 1.0), (9, -1.0)]),
        (4, &[(1, 4), (5, 3)], &[(9, -1.0), (10, 1.0), (11, -1.0)]),
        (5, &[(8, 4), (10, 4)], &[(8, -1.0), (11, 1.0)]),
        (6, &[(5, 4), (2, 4)], &[(8, 1.0), (9, 1.0), (11, -1.0)]),
        (
            7,
            &[(12, 4), (2, 2), (5, 3), (1, 1)],
            &[(8, -1.0), (9, 1.0), (11, -1.0)],
        ),
        (
            8,
            &[(2, 4), (1, 2), (3, 4), (0, 1)],
            &[(8, 2.0), (9, -1.0), (10, 1.0)],
        ),
        (9, &[(52, 6), (3, 2), (0, 1)], &[(8, -2.0), (9, -1.0)]),
        (
            10,
            &[(1, 4), (2, 2), (8, 5), (1, 1)],
            &[(8, -1.0), (9, 2.0), (11, -1.0)],
        ),
        (
            11,
            &[
                (4, 5),
                (1, 2),
                (0, 1),
                (5, 4),
                (6, 3),
                (36, 6),
                (5, 5),
                (1, 1),
            ],
            &[(8, 21.0), (9, -100.0), (10, -1.0)],
        ),
        (
            11,
            &[(4, 5), (2, 2), (510, 9), (4095, 12), (0, 1), (0, 4), (0, 4)],
            &[(8, -8191.0), (9, 16.0)],
        ),
    ];
    for (book, codes, lines) in cases {
        let gain = if book == 11 { 132 } else { 192 };
        let scale = 2f64.powf(f64::from(gain - 200) / 4.0);
        let payload = sound(1, &twice(book_packet(i64::from(gain), book, codes)));
        let scaled: Vec<(usize, f64)> = lines
            .iter()
            .map(|(line, v)| (*line, v.signum() * v.abs().powf(4.0 / 3.0) * scale))
            .collect();
        assert_close_to(&payload.samples, &tone(&scaled, 2), 6e-6);
    }
}

#[test]
fn noise_shaping_filters_the_lines_in_both_directions() {
    let first = (PI / 2.0 / 3.5).sin();
    let second = (-PI / 4.5).sin();
    let weights = [first + second * first, second];
    for is_reversed in [false, true] {
        let filter = [
            (1, 2),
            (0, 1),
            (47, 6),
            (2, 5),
            (i64::from(is_reversed), 1),
            (0, 1),
            (1, 3),
            (6, 3),
        ];
        let filtered = mono(|bits| {
            bits.channel(Channel {
                gain: 188,
                lines: vec![(8, 1), (20, -1), (28, 1)],
                filters: filter.to_vec(),
                ..Channel::default()
            });
        });
        let mut lines = [0.0f64; 40];
        lines[8] = 0.125;
        lines[20] = -0.125;
        lines[28] = 0.125;
        let mut order: Vec<usize> = (8..40).collect();
        if is_reversed {
            order.reverse();
        }
        for line in order {
            for (index, weight) in weights.iter().enumerate() {
                let last = if is_reversed {
                    line + index + 1
                } else {
                    line - index - 1
                };
                if (8..40).contains(&last) {
                    lines[line] -= weight * lines[last];
                }
            }
        }
        let lines: Vec<(usize, f64)> = lines.into_iter().enumerate().collect();
        assert_close(&sound(1, &twice(filtered)).samples, &tone(&lines, 2));
    }
}

#[test]
fn windows_of_all_lengths_join_without_gaps() {
    let sine = |size: i64, index: i64| {
        if index < 0 {
            0.0
        } else if index < size {
            (PI / (2 * size) as f64 * (index as f64 + 0.5)).sin()
        } else {
            1.0
        }
    };
    let wave = |size: i64, index: i64, line: f64| {
        (PI / size as f64 * (index as f64 + (size + 1) as f64 / 2.0) * (line + 0.5)).cos()
    };
    let sequences = [0, 1, 2, 3, 0];
    let mut expected = vec![0.0f64; 6 * 1024];
    for (frame, &sequence) in sequences.iter().enumerate() {
        for index in 0..2048i64 {
            if sequence != 2 {
                let rise = if sequence == 3 {
                    sine(128, index - 448)
                } else {
                    sine(1024, index)
                };
                let fall = if sequence == 1 {
                    sine(128, 1599 - index)
                } else {
                    sine(1024, 2047 - index)
                };
                let window = if index < 1024 { rise } else { fall };
                expected[frame * 1024 + index as usize] += 0.25 * window * wave(1024, index, 8.0);
            } else {
                let place = frame * 1024 + 448 + (index / 256 * 128 + index % 256) as usize;
                expected[place] += 2.0
                    * sine(128, (index % 256).min(255 - index % 256))
                    * wave(128, index % 256, 4.0);
            }
        }
    }
    let packets: Vec<Vec<u8>> = sequences
        .iter()
        .map(|&sequence| {
            mono(|bits| {
                let is_short = sequence == 2;
                bits.put(&[
                    (192, 8),
                    (0, 1),
                    (sequence, 2),
                    (0, 1),
                    if is_short { (2, 4) } else { (3, 6) },
                    if is_short { (127, 7) } else { (0, 1) },
                    (1, 4),
                    if is_short { (2, 3) } else { (3, 5) },
                ]);
                bits.write(0, if is_short { 2 } else { 3 });
                bits.write(0, 3);
                for index in 0..if is_short { 16 } else { 3 } {
                    if if is_short { index > 7 } else { index == 2 } {
                        bits.write(16, 5);
                    } else {
                        bits.write(0, 1);
                    }
                }
            })
        })
        .collect();
    let expected: Vec<f32> = expected[..5120].iter().map(|v| *v as f32).collect();
    assert_close(&sound(1, &packets).samples, &expected);
}

#[test]
fn loud_samples_are_cut_at_four() {
    let loud = mono(|bits| {
        bits.channel(Channel {
            gain: 212,
            lines: vec![(8, 1), (20, -1)],
            ..Channel::default()
        });
    });
    let samples = sound(1, &twice(loud)).samples;
    assert_eq!(samples.iter().copied().fold(f32::MIN, f32::max), 4.0);
    assert_eq!(samples.iter().copied().fold(f32::MAX, f32::min), -4.0);
    let expected: Vec<f32> = tone(&[(8, 8.0), (20, -8.0)], 2)
        .iter()
        .map(|v| v.clamp(-4.0, 4.0))
        .collect();
    assert_close_to(&samples, &expected, 1e-5);
}

#[test]
fn short_windows_follow_the_formula_of_the_standard() {
    let short = mono(|bits| {
        bits.put(&[
            (188, 8),
            (0, 1),
            (2, 2),
            (1, 1),
            (3, 4),
            (127, 7),
            (1, 4),
            (3, 3),
            (0, 3),
            (0, 3),
        ]);
        for index in 0..24 {
            if (8..16).contains(&index) {
                bits.write(16, 5);
            } else {
                bits.write(0, 1);
            }
        }
    });
    let bessel = |value: f64| {
        let (mut term, mut sum) = (1.0, 1.0);
        for index in 1..=60 {
            term *= (value / 2.0 / f64::from(index)).powf(2.0);
            sum += term;
        }
        sum
    };
    let weights: Vec<f64> = (0..=128)
        .map(|i| bessel(PI * 6.0 * (1.0 - (f64::from(i) / 64.0 - 1.0).powf(2.0)).sqrt()))
        .collect();
    let total: f64 = weights.iter().sum();
    let kaiser: Vec<f64> = (0..128)
        .map(|i| (weights[..=i].iter().sum::<f64>() / total).sqrt())
        .collect();
    let sine: Vec<f64> = (0..128)
        .map(|i| (PI / 256.0 * (f64::from(i) + 0.5)).sin())
        .collect();
    let mut expected = vec![0.0f64; 4 * 1024];
    for block in 0..24 {
        let start = block / 8 * 1024 + 448 + block % 8 * 128;
        let rise = if block == 0 { &sine } else { &kaiser };
        for index in 0..256 {
            let window = if index < 128 {
                rise[index]
            } else {
                kaiser[255 - index]
            };
            expected[start + index] += window * (PI / 128.0 * (index as f64 + 64.5) * 4.5).cos();
        }
    }
    let expected: Vec<f32> = expected[..3072].iter().map(|v| *v as f32).collect();
    let payload = sound(1, &[short.clone(), short.clone(), short]);
    assert_close(&payload.samples, &expected);
}

fn masks(bits: &mut Bits, masked: &[usize]) {
    for band in 0..10 {
        bits.write(i64::from(masked.contains(&band)), 1);
    }
}

fn shared(lines: &[(usize, i64)]) -> Channel {
    Channel {
        gain: 192,
        lines: lines.to_vec(),
        is_shared: true,
        ..Channel::default()
    }
}

fn pair(mode: i64, masked: &[usize], left: &[(usize, i64)], right: Channel) -> Vec<u8> {
    packet(|bits| {
        bits.put(&[(1, 3), (0, 4), (1, 1)]);
        bits.window();
        bits.write(mode, 2);
        if mode == 1 {
            masks(bits, masked);
        }
        bits.channel(shared(left));
        bits.channel(right);
    })
}

#[test]
fn stereo_tools_combine_the_channels() {
    let check = |packet: Vec<u8>, left: &[(usize, f64)], right: &[(usize, f64)]| {
        let expected = [tone(left, 2), tone(right, 2)].concat();
        assert_close(&sound(2, &twice(packet)).samples, &expected);
    };
    check(
        pair(0, &[], &[(8, 1)], shared(&[(8, 1)])),
        &[(8, 0.25)],
        &[(8, 0.25)],
    );
    check(
        pair(1, &[2], &[(8, 1), (20, 1)], shared(&[(8, 1), (20, -1)])),
        &[(8, 0.5), (20, 0.25)],
        &[(20, -0.25)],
    );
    check(
        pair(2, &[], &[(8, 1)], shared(&[(20, 1)])),
        &[(8, 0.25), (20, 0.25)],
        &[(8, 0.25), (20, -0.25)],
    );
    let louder = 2f64.powf(0.25) / 4.0;
    for (book, mode, sign) in [
        (15, 0, 1.0),
        (14, 0, -1.0),
        (15, 1, -1.0),
        (14, 1, 1.0),
        (15, 2, 1.0),
    ] {
        let right = Channel {
            sections: vec![(0, 2), (book, 1), (0, 7)],
            factors: vec![(4, 3)],
            ..shared(&[])
        };
        check(
            pair(mode, &[2], &[(8, 1)], right),
            &[(8, 0.25)],
            &[(8, sign * louder)],
        );
    }
}

#[test]
fn noise_is_shared_only_where_the_pair_says_so() {
    let noise = |masked: &[usize]| {
        let noisy = packet(|bits| {
            bits.put(&[(1, 3), (0, 4), (1, 1)]);
            bits.window();
            bits.write(1, 2);
            masks(bits, masked);
            for level in [256 - 30, 256 - 26] {
                bits.channel(Channel {
                    gain: 180,
                    sections: vec![(0, 2), (13, 1), (0, 7)],
                    factors: vec![(level, 9)],
                    ..shared(&[])
                });
            }
        });
        sound(2, &twice(noisy))
    };
    let together = noise(&[2]);
    let separate = noise(&[]);
    let loudest = together
        .channel(0)
        .iter()
        .map(|v| v.abs())
        .fold(0.0, f32::max);
    assert!(loudest > 1e-6);
    let doubled: Vec<f32> = together.channel(0).iter().map(|v| v * 2.0).collect();
    assert_close_to(together.channel(1), &doubled, 1e-9);
    let apart = separate
        .channel(1)
        .iter()
        .zip(separate.channel(0))
        .map(|(r, l)| (r - l * 2.0).abs())
        .fold(0.0, f32::max);
    assert!(apart > 1e-6);
}

#[test]
fn channels_are_found_by_their_tags() {
    let tables = setup_with(2, 4, 0, |bits| {
        bits.write(0, 3);
        bits.put(&[
            (0, 4),
            (1, 2),
            (4, 4),
            (2, 4),
            (0, 4),
            (0, 4),
            (0, 2),
            (0, 3),
            (0, 4),
            (1, 1),
            (3, 4),
            (1, 1),
            (2, 4),
            (1, 1),
            (5, 3),
            (0, 1),
            (5, 4),
            (0, 1),
            (9, 4),
            (0, 1),
            (1, 8),
            (77, 8),
        ]);
    });
    let tagged = |order: &[(i64, usize)]| {
        packet(|bits| {
            for (tag, line) in order {
                bits.write(0, 3);
                bits.write(*tag, 4);
                bits.channel(Channel {
                    gain: 192,
                    lines: vec![(*line, 1)],
                    ..Channel::default()
                });
            }
        })
    };
    let packets = [tagged(&[(5, 8), (9, 20)]), tagged(&[(9, 20), (5, 8)])];
    let payload = sound_with(2, &tables, &packets).unwrap();
    let expected = [tone(&[(8, 0.25)], 2), tone(&[(20, 0.25)], 2)].concat();
    assert_close(&payload.samples, &expected);
    for order in [[(5, 8), (5, 20)], [(5, 8), (7, 20)]] {
        assert!(sound_with(2, &tables, &[tagged(&order)]).is_err());
    }
}

#[test]
fn every_container_cuts_the_silence_of_the_encoder() {
    let packets: Vec<Vec<u8>> = (0..4).map(|i| lined(&[(i * 4, 1)])).collect();
    let tables = setup(1);
    let all = decode(&stream(&packets, 1)).samples;
    assert_eq!(all.len(), 4096);
    let movie = || Movie::new(&tables, &packets);
    let samples = |file: Movie| decode(&file.build()).samples;
    assert_eq!(samples(movie()), all);
    let chunked = Movie {
        chunks: Some(vec![1, 1, 2]),
        ..movie()
    };
    assert_eq!(samples(chunked), all);
    let skipped = Core {
        cookie: Some(crate::sound_builder::descriptor(&tables)),
        skipped: 1024,
        ..Core::new("aac ", &packets, 2500)
    };
    assert_eq!(decode(&skipped.build()).samples, all[1024..3524]);
    for (edit, end) in [((1024, 50), 3229), ((1024, 0), 4096), ((1024, 69), 4096)] {
        let edited = Movie {
            edit: Some(edit),
            ..movie()
        };
        assert_eq!(samples(edited), all[1024..end]);
    }
    for (length, end) in [
        (0, 4096),
        (3070, 4094),
        (3071, 4095),
        (3072, 4096),
        (3073, 4096),
    ] {
        for ticks in [1, 2] {
            let edited = Movie {
                edit: Some((1024, length * ticks)),
                movie_scale: 44100 * ticks,
                ..movie()
            };
            let kept = samples(edited);
            assert_eq!(kept.len(), end - 1024, "{ticks} ticks per frame");
            assert_eq!(kept, all[1024..end]);
        }
    }
    let gapped = Movie {
        gaps: Some(" 00000000 00000840 000001CA 00000000000005F6 00000000 00000000"),
        ..movie()
    };
    assert_eq!(samples(gapped), all[2112..3638]);
    let tagged = [&stream(&packets, 1)[..], b"TAG", &[0; 125]].concat();
    assert_eq!(decode(&tagged).samples, all);
}

fn pcm_file(flags: i64, depth: i64, samples: &[u8], channels: i64, is_open: bool) -> Vec<u8> {
    let fields = [flags, channels * depth / 8, 1, channels, depth];
    let description = [
        number(8000.0f64.to_bits() as i64, 8),
        b"lpcm".to_vec(),
        fields.iter().flat_map(|v| number(*v, 4)).collect(),
    ]
    .concat();
    let data = [number(0, 4), samples.to_vec()].concat();
    let mut file = core_audio(&[("desc", description), ("data", data)]);
    if is_open {
        let end = file.len() - samples.len();
        file[end - 12..end - 4].fill(255);
    }
    file
}

#[test]
fn core_audio_samples_keep_their_values() {
    let plain = |flags, depth, samples: &[u8]| pcm_file(flags, depth, samples, 1, false);
    let values = |file: Vec<u8>| decode(&file).samples;
    assert_eq!(values(plain(0, 8, &[128, 0, 64])), [-1.0, 0.0, 0.5]);
    let stereo = pcm_file(0, 16, &[128, 0, 64, 0], 2, false);
    assert_eq!(decode(&stereo).channel(1), [0.5]);
    let open = pcm_file(2, 16, &[0, 128, 0, 64], 1, true);
    assert_eq!(values(open), [-1.0, 0.5]);
    assert_eq!(values(plain(2, 24, &[0, 0, 128, 0, 0, 64])), [-1.0, 0.5]);
    assert_eq!(values(plain(0, 32, &[64, 0, 0, 0])), [0.5]);
    assert_eq!(
        values(plain(1, 32, &(-1.5f32).to_bits().to_be_bytes())),
        [-1.5]
    );
    assert_eq!(
        values(plain(3, 64, &0.25f64.to_bits().to_le_bytes())),
        [0.25]
    );
    let nan = plain(1, 32, &f32::NAN.to_bits().to_be_bytes());
    reject(&nan, Error::BadSamples);
    reject(&plain(1, 16, &[0, 0]), Error::BadFormat);
    reject(&plain(0, 16, &[1, 2, 3]), Error::BadFormat);
    let long = plain(0, 16, &vec![0; 8000 * 2 * 61]);
    reject(&long, Error::LimitExceeded);
}

#[test]
fn other_kinds_of_sound_are_refused() {
    let one = lined(&[(8, 1)]);
    let file_at = |tables: &[u8], channels, rate, packet: &[u8]| {
        let packets = twice(packet.to_vec());
        Core {
            cookie: Some(crate::sound_builder::descriptor(tables)),
            rate,
            channels,
            ..Core::new("aac ", &packets, 2048)
        }
        .build()
    };
    let file = |tables: &[u8]| file_at(tables, 1, 44100.0, &one);
    decode(&file(&setup(1)));
    let refuse = |file: Vec<u8>| reject(&file, Error::BadFormat);
    for kind in [1, 4, 5, 29] {
        refuse(file(&setup_with(kind, 4, 1, |bits| bits.write(0, 3))));
    }
    refuse(file(&setup_with(2, 4, 1, |bits| bits.write(4, 3))));
    refuse(file_at(&setup(3), 3, 44100.0, &one));
    refuse(file_at(
        &setup_with(2, 0, 1, |bits| bits.write(0, 3)),
        1,
        96000.0,
        &one,
    ));
    refuse(file_at(&setup(1), 1, 48000.0, &one));
    let widened = packet(|bits| {
        bits.write(0, 7);
        bits.channel(Channel {
            lines: vec![(8, 1)],
            ..Channel::default()
        });
        bits.put(&[(6, 3), (1, 4), (13, 4), (0, 4)]);
    });
    refuse(file_at(&setup(1), 1, 44100.0, &widened));
    let packets = [one.clone()];
    refuse(stream(&packets, 3));
    refuse(Core::new("ulaw", &packets, 1024).build());
    reject(&[&b"OggS"[..], &[0; 60]].concat(), Error::BadMagic);
}

#[test]
fn limits_stop_long_and_repeated_sounds() {
    let one = lined(&[(8, 1)]);
    let tables = setup(1);
    let many = vec![one.clone(); 400];
    let long = Movie::new(&tables, &many).build();
    assert_eq!(decode(&long).frames, 400 * 1024);
    reject_with(&long, Error::LimitExceeded, Limits::UNTRUSTED);
    for budget in [
        limits(long.len() - 1, 60.0, 24 << 20),
        limits(long.len(), 60.0, 400 * 4096 + 12),
    ] {
        reject_with(&long, Error::LimitExceeded, budget);
    }
    assert!(decode_file(&long, limits(long.len(), 60.0, 400 * 4096 + 16)).is_ok());
    let edited = |packets: &[Vec<u8>], edit| {
        Movie {
            edit: Some(edit),
            ..Movie::new(&tables, packets)
        }
        .build()
    };
    let broken = vec![0; 4];
    let last = [one.clone(), one.clone(), broken.clone()];
    assert_eq!(decode(&edited(&last, (1024, 5))).frames, 221);
    let middle = [one.clone(), broken, one.clone()];
    assert!(decode_file(&edited(&middle, (1024, 5)), Limits::PLUGIN).is_err());
    reject_with(
        &edited(&many, (400_000, 5)),
        Error::LimitExceeded,
        Limits::UNTRUSTED,
    );
    let heavy = [[one, vec![0; 4000]].concat()];
    decode(&Movie::new(&tables, &heavy).build());
    let repeated = Movie {
        copies: 3,
        ..Movie::new(&tables, &heavy)
    };
    reject(&repeated.build(), Error::BadFormat);
}

fn changed(file: &[u8], name: &[u8], offset: isize, value: i64) -> Vec<u8> {
    let found = file
        .windows(name.len())
        .position(|part| part == name)
        .unwrap();
    let start = (found + name.len()).checked_add_signed(offset).unwrap();
    [&file[..start], &number(value, 4), &file[start + 4..]].concat()
}

#[test]
fn every_count_in_a_movie_is_checked() {
    let packets = vec![lined(&[(8, 1)]); 4];
    let tables = setup(1);
    let all = 0xffff_ffff;
    let plain = Movie::new(&tables, &packets).build();
    let edited = Movie {
        edit: Some((1024, 50)),
        ..Movie::new(&tables, &packets)
    }
    .build();
    use Error::{BadFormat as Bad, LimitExceeded as Limit, Truncated as Short};
    for (name, offset, value, error) in [
        ("moov", -8, all, Short),
        ("moov", -8, 7, Short),
        ("stsd", 4, 0, Bad),
        ("stts", 4, 2, Short),
        ("stts", 4, all, Short),
        ("stts", 12, 0, Bad),
        ("stsz", 4, all, Short),
        ("stsz", 4, 3, Bad),
        ("stsz", 8, 0, Bad),
        ("stsz", 8, 5, Short),
        ("stsz", 8, all, Bad),
        ("stsz", 12, plain.len() as i64, Short),
        ("stsz", 12, 0, Bad),
        ("stsc", 4, 0, Bad),
        ("stsc", 4, all, Bad),
        ("stsc", 8, 2, Bad),
        ("stsc", 12, 0, Short),
        ("stsc", 16, 2, Bad),
        ("stco", 4, 0, Bad),
        ("stco", 4, all, Bad),
        ("stco", 8, all, Short),
        ("mdhd", 12, 0, Bad),
    ] {
        reject(&changed(&plain, name.as_bytes(), offset, value), error);
    }
    for (name, offset, value) in [
        ("elst", 4, 2),
        ("elst", 4, all),
        ("elst", 12, 0x7fff_ffff),
        ("mvhd", 12, 0),
        ("mdhd", 12, 1),
    ] {
        reject(&changed(&edited, name.as_bytes(), offset, value), Bad);
    }
    let endless_times = changed(&changed(&plain, b"stts", 8, all), b"stts", 12, all);
    reject(&endless_times, Limit);
    let length = |file: Vec<u8>| decode(&file).frames;
    assert_eq!(length(changed(&plain, b"stts", 12, 1)), 4);
    assert_eq!(length(changed(&plain, b"stts", 12, all)), 4096);
    assert_eq!(length(changed(&edited, b"elst", 8, all)), 3072);
    assert_eq!(length(changed(&edited, b"elst", 12, all)), 4096);
    let gapped = |gaps: &str| {
        Movie {
            gaps: Some(gaps),
            ..Movie::new(&tables, &packets)
        }
        .build()
    };
    reject(
        &gapped(" 00000000 7FFFFFFF 00000000 0000000000001000"),
        Limit,
    );
    let endless = " 00000000 00000400 00000000 FFFFFFFFFFFFFFFF";
    assert_eq!(length(gapped(endless)), 4096);
    reject(&changed(&gapped(endless), b"udta", -4, 0x6d76_6578), Bad);
    reject(&[&plain[..], &number(8, 4), b"moof"].concat(), Bad);
    for (start, size) in [
        ("-0001000", "0000000000000001"),
        ("-0000001", "0000000000001000"),
        ("+0000400", "0000000000000400"),
        ("00000400", "-000000000000400"),
        ("00000400", "+000000000000400"),
    ] {
        let gaps = format!(" 00000000 {start} 00000000 {size}");
        assert_eq!(length(gapped(&gaps)), 4096, "{gaps}");
    }
}

#[test]
fn every_count_in_other_files_is_checked() {
    let one = lined(&[(8, 1)]);
    let packets = vec![one.clone(); 4];
    let all = 0xffff_ffff;
    let file = aac(&setup(1), &packets, 4096, 1);
    use Error::{BadFormat as Bad, LimitExceeded as Limit, Truncated as Short};
    for (name, offset, value, error) in [
        ("pakt", 0, 1, Short),
        ("pakt", 4, all, Short),
        ("pakt", 8, 1, Bad),
        ("pakt", 12, 5, Short),
        ("pakt", 12, all, Short),
        ("pakt", 20, 0, Bad),
        ("pakt", 24, 0x7fff_ffff, Limit),
        ("pakt", 24, all, Bad),
        ("pakt", 32, 3 << 24, Bad),
        ("pakt", 32, all, Short),
        ("data", 4, all, Short),
    ] {
        reject(&changed(&file, name.as_bytes(), offset, value), error);
    }
    assert_eq!(decode(&changed(&file, b"pakt", 20, 1)).frames, 1);
    let padded = changed(&file, b"pakt", 16, 0x7fff_fffe);
    assert_eq!(decode(&padded).frames, 4096);
    let plain = stream(&packets, 1);
    let length = one.len() + 7;
    let resized = |length: usize| {
        let size = [(length >> 3 & 255) as u8, ((length & 7) << 5) as u8 | 31];
        [&plain[..4], &size, &plain[6..]].concat()
    };
    assert_eq!(resized(length), plain);
    reject(&resized(7), Bad);
    reject(&resized(2000), Short);
    for (offset, value) in [(4, 0), (4, 16385), (4, all), (24, 0), (24, all)] {
        let file = changed(DEEP_LOSSLESS, b"\0\0\0$alac", offset, value);
        reject(&file, Bad);
    }
}

#[test]
fn damaged_files_end_quickly_on_a_small_stack() {
    let tables = setup(1);
    let pulsed = mono(|bits| {
        bits.channel(Channel {
            lines: vec![(8, 1)],
            pulses: vec![(0, 3)],
            ..Channel::default()
        });
    });
    let packets = twice(pulsed);
    let movie = Movie {
        gaps: Some(" 00000000 00000840 000001CA 00000000000005F6"),
        ..Movie::new(&tables, &packets)
    }
    .build();
    let files = [
        STEREO_LOSSLESS.to_vec(),
        DEEP_LOSSLESS.to_vec(),
        RAW_LOSSLESS.to_vec(),
        CLICKS.to_vec(),
        NOISE.to_vec(),
        SWEEP.to_vec(),
        LOW_LAYER3.to_vec(),
        INTENSITY_LAYER3.to_vec(),
        movie,
    ];
    let (done, wait) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .stack_size(512 << 10)
        .spawn(move || {
            let mut state = 88_172_645_463_325_252;
            let mut next = |count: usize| (xorshift(&mut state) % count as u64) as usize;
            for file in files {
                for length in (0..file.len()).step_by((file.len() / 60).max(1)) {
                    let _ = decode_file(&file[..length], Limits::PLUGIN);
                }
                for _ in 0..200 {
                    let mut data = file.clone();
                    for _ in 0..=next(4) {
                        let end = if next(2) == 0 {
                            data.len().min(700)
                        } else {
                            data.len()
                        };
                        let place = next(end);
                        data[place] = next(256) as u8;
                    }
                    if let Ok(payload) = decode_file(&data, Limits::PLUGIN) {
                        assert_eq!(payload.validate(Limits::PLUGIN), Ok(()));
                        assert!(frames(&payload) > 0);
                    }
                }
            }
            done.send(()).unwrap();
        })
        .unwrap();
    let limit = std::time::Duration::from_secs(60);
    assert!(wait.recv_timeout(limit).is_ok(), "not done in a minute");
    thread.join().unwrap();
}

#[test]
fn aac_filters_cover_high_orders_and_short_windows() {
    let made = |is_short: bool, order: usize, is_reversed: bool| {
        packet(|bits| {
            bits.put(&[(0, 3), (0, 4), (188, 8), (0, 1)]);
            bits.put(&[(if is_short { 2 } else { 0 }, 2), (0, 1)]);
            if is_short {
                bits.put(&[(3, 4), (127, 7), (1, 4), (3, 3), (0, 3)]);
            } else {
                bits.put(&[(10, 6), (0, 1), (1, 4), (10, 5), (0, 10)]);
            }
            bits.put(&[(0, 1), (1, 1)]);
            let taps = |bits: &mut Bits| {
                for index in 0..order {
                    bits.write(if index % 2 == 0 { 1 } else { 15 }, 4);
                }
            };
            if is_short {
                for window in 0..8 {
                    if window == 0 {
                        bits.put(&[(1, 1), (1, 1), (2, 4), (order as i64, 3)]);
                        bits.put(&[(i64::from(is_reversed), 1), (0, 1)]);
                        taps(bits);
                    } else {
                        bits.write(0, 1);
                    }
                }
            } else {
                bits.put(&[(1, 2), (1, 1), (47, 6), (order as i64, 5)]);
                bits.put(&[(i64::from(is_reversed), 1), (0, 1)]);
                taps(bits);
            }
            bits.write(0, 1);
            for index in 0..if is_short { 24 } else { 10 } {
                if index == 2 {
                    bits.write(16, 5);
                } else {
                    bits.write(0, 1);
                }
            }
        })
    };
    for is_reversed in [false, true] {
        let long = [1, 4, 8, 12].map(|order| (false, order));
        let short = [1, 4, 7].map(|order| (true, order));
        for (is_short, order) in long.into_iter().chain(short) {
            let packets = twice(made(is_short, order, is_reversed));
            let payload = decode(&aac(&setup(1), &packets, 2048, 1));
            assert_eq!(payload.frames, 2048);
        }
    }
}

fn marked(object: i64, core: i64, extension: &[(i64, usize)]) -> Vec<u8> {
    setup_with(object, 4, 1, |bits| {
        bits.put(extension);
        bits.put(&[(core, 5), (0, 3)]);
    })
}

#[test]
fn marked_high_efficiency_sound_gives_its_core_at_the_core_rate() {
    let packets = twice(lined(&[(8, 1)]));
    let file = |tables: &[u8]| aac(tables, &packets, 2048, 1);
    let asked = Limits {
        high_efficiency_core: true,
        ..Limits::PLUGIN
    };
    let decode = |file: &[u8]| decode_with(file, asked);
    let reject = |file: &[u8], error| reject_with(file, error, asked);
    let plain = decode(&file(&setup(1)));
    assert_eq!(shape(&plain), [44100, 1, 2048]);
    let later = setup_with(2, 4, 1, |bits| {
        bits.put(&[(0, 3), (0x2b7, 11), (5, 5), (1, 1), (3, 4)]);
        bits.put(&[(0x548, 11), (1, 1)]);
    });
    assert_eq!(decode(&file(&later)), plain);
    let carried = twice(packet(|bits| {
        bits.write(0, 7);
        bits.channel(Channel {
            lines: vec![(8, 1)],
            ..Channel::default()
        });
        bits.put(&[(6, 3), (1, 4), (13, 4), (0, 4), (7, 3)]);
    }));
    let unmarked = aac(&setup(1), &carried, 2048, 1);
    assert_eq!(decode(&unmarked), plain);
    for limits in [Limits::STANDARD, Limits::PLUGIN, Limits::UNTRUSTED] {
        reject_with(&unmarked, Error::BadFormat, limits);
    }
    for limits in [Limits::STANDARD, Limits::PLUGIN, Limits::UNTRUSTED] {
        reject_with(&file(&later), Error::BadFormat, limits);
        for object in [5, 29] {
            let first = marked(object, 2, &[(3, 4)]);
            reject_with(&file(&first), Error::BadFormat, limits);
        }
    }
    for object in [5, 29] {
        assert_eq!(decode(&file(&marked(object, 2, &[(3, 4)]))), plain);
        let written = marked(object, 2, &[(15, 4), (88200, 24)]);
        assert_eq!(decode(&file(&written)), plain);
        for core in [0, 1, 5, 29] {
            let damaged = marked(object, core, &[(3, 4)]);
            reject(&file(&damaged), Error::BadFormat);
        }
        let cut = marked(object, 2, &[(15, 4), (88200, 24)]);
        reject(&file(&cut[..3]), Error::BadFormat);
    }
}

#[test]
fn core_audio_samples_of_up_to_eight_channels_need_the_callers_limits() {
    let file = |channels: i64| {
        let frame: Vec<u8> = (0..channels).map(|channel| channel as u8).collect();
        pcm_file(0, 8, &frame.repeat(2), channels, false)
    };
    let wide = Limits {
        max_channels: 64,
        ..Limits::PLUGIN
    };
    for channels in 1..=8 {
        let payload = decode_with(&file(channels), wide);
        assert_eq!(shape(&payload), [8000, channels, 2]);
        for channel in 0..channels {
            assert_eq!(payload.channel(channel), [channel as f32 / 128.0; 2]);
        }
    }
    reject_with(&file(9), Error::BadFormat, wide);
    reject_with(&file(0), Error::BadFormat, wide);
    let eight = Limits {
        max_channels: 8,
        ..Limits::PLUGIN
    };
    let seven = Limits {
        max_channels: 7,
        ..Limits::PLUGIN
    };
    assert_eq!(decode_with(&file(8), eight).channels, 8);
    reject_with(&file(8), Error::BadFormat, seven);
    decode(&file(2));
    reject(&file(3), Error::BadFormat);
    let mut damaged = file(6);
    let at = damaged.windows(4).position(|name| name == b"lpcm").unwrap();
    damaged[at + 11] = 5;
    reject_with(&damaged, Error::BadFormat, wide);
}
