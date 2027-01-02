use super::{Aac, Config, SEED};
use crate::track::{clip, cores};

const FRAMES: usize = 1024;

fn noise_after(steps: u32) -> u32 {
    let (mut noise, mut gain, mut offset) = (SEED, 1_664_525u32, 1_013_904_223u32);
    for bit in 0..32 {
        if steps >> bit & 1 != 0 {
            noise = noise.wrapping_mul(gain).wrapping_add(offset);
        }
        offset = offset.wrapping_mul(gain.wrapping_add(1));
        gain = gain.wrapping_mul(gain);
    }
    noise
}

struct Part<'a> {
    packets: &'a [&'a [u8]],
    hidden: usize,
    output: Vec<&'a mut [f32]>,
}

impl Part<'_> {
    fn steps(&self, config: &Config) -> Option<u32> {
        let mut reader = Aac::new(config.clone()).ok()?;
        let (_, before) = self.packets.split_last()?;
        before
            .iter()
            .try_for_each(|packet| reader.read(packet).ok())?;
        Some(reader.steps)
    }

    fn fill(mut self, config: &Config, steps: u32) -> Option<()> {
        let mut reader = Aac::new(config.clone()).ok()?;
        reader.noise = noise_after(steps);
        let mut sound = [0.0; FRAMES];
        for (index, packet) in self.packets.iter().enumerate() {
            reader.read(packet).ok()?;
            let hidden = self.hidden.saturating_sub(index * FRAMES).min(FRAMES);
            let place = (index * FRAMES).saturating_sub(self.hidden);
            for (channel, plane) in self.output.iter_mut().enumerate() {
                reader.render(channel, &mut sound).ok()?;
                let plane = plane.get_mut(place..)?;
                let count = plane.len().min(FRAMES - hidden);
                let plane = &mut plane[..count];
                plane.copy_from_slice(&sound[hidden..hidden + count]);
                clip(plane).ok()?;
            }
        }
        Some(())
    }
}

fn at_once<T: Send>(jobs: Vec<impl FnOnce() -> Option<T> + Send>) -> Option<Vec<T>> {
    std::thread::scope(|scope| {
        let mut jobs = jobs.into_iter();
        let first = jobs.next();
        let others: Vec<_> = jobs
            .map(|job| std::thread::Builder::new().spawn_scoped(scope, job))
            .collect();
        let first = first.map(|job| job());
        let others = others.into_iter().map(|other| other.ok()?.join().ok()?);
        first.into_iter().chain(others).collect()
    })
}

impl Config {
    pub(crate) fn plan(
        &self,
        packets: &[&[u8]],
        skipped: usize,
        end: usize,
        longest: usize,
    ) -> Option<usize> {
        let needed = end.div_ceil(FRAMES).min(packets.len());
        let packets = &packets[..needed];
        let frames = end.min(needed * FRAMES).checked_sub(skipped)?;
        let count = frames.checked_mul(self.channels)?;
        let bytes: usize = packets.iter().map(|packet| packet.len()).sum();
        let is_fit = frames > 0 && skipped.max(frames) <= longest && count / 256 <= bytes;
        is_fit.then_some(frames)
    }

    pub(crate) fn fill(
        &self,
        packets: &[&[u8]],
        skipped: usize,
        samples: &mut [f32],
    ) -> Option<()> {
        let frames = samples.len() / self.channels;
        let needed = skipped.checked_add(frames)?.div_ceil(FRAMES);
        let packets = packets.get(..needed)?;
        let share = needed.div_ceil(cores()).max(8);
        let mut parts: Vec<_> = (0..needed)
            .step_by(share)
            .map(|start| {
                let first = start.saturating_sub(1);
                Part {
                    packets: &packets[first..needed.min(start + share)],
                    hidden: skipped.max(start * FRAMES) - first * FRAMES,
                    output: Vec::new(),
                }
            })
            .collect();
        for mut plane in samples.chunks_exact_mut(frames) {
            for (index, part) in parts.iter_mut().enumerate() {
                let end = ((index + 1) * share * FRAMES).saturating_sub(skipped);
                let start = (index * share * FRAMES).saturating_sub(skipped);
                let (own, rest) = plane.split_at_mut((end - start).min(plane.len()));
                part.output.push(own);
                plane = rest;
            }
        }
        let (_, before) = parts.split_last()?;
        let steps = at_once(before.iter().map(|part| || part.steps(self)).collect())?;
        let mut total = 0u32;
        let jobs = parts.into_iter().enumerate().map(|(index, part)| {
            let start = total;
            total = total.wrapping_add(steps.get(index).copied().unwrap_or(0));
            move || part.fill(self, start)
        });
        at_once(jobs.collect())?;
        Some(())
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

    fn split(
        config: &Config,
        packets: &[&[u8]],
        skipped: usize,
        end: usize,
        longest: usize,
    ) -> Option<(usize, Vec<f32>)> {
        let frames = config.plan(packets, skipped, end, longest)?;
        let mut samples = vec![7.0; frames * config.channels];
        config.fill(packets, skipped, &mut samples)?;
        Some((frames, samples))
    }

    fn packet(channels: usize, seed: &mut u64) -> Vec<u8> {
        let mut bits = Vec::new();
        let mut put = |value: u64, count: u32| {
            bits.extend((0..count).rev().map(|bit| (value >> bit & 1) as u8));
        };
        put(channels as u64 - 1, 3);
        put(0, if channels == 2 { 5 } else { 4 });
        for _ in 0..channels {
            let bands = 1 + next(seed) % 30;
            put(100, 8);
            put(0, 3);
            put(next(seed), 1);
            put(bands, 6);
            put(0, 1);
            let noise = next(seed) % 4 != 0;
            put(if noise { 13 } else { 0 }, 4);
            put(bands, 5);
            if noise {
                put(260 + next(seed) % 20, 9);
                put(0, bands as u32 - 1);
            }
            put(0, 3);
        }
        put(7, 3);
        let byte = |bits: &[u8]| {
            bits.iter()
                .enumerate()
                .fold(0, |sum, (i, b)| sum | b << (7 - i))
        };
        bits.chunks(8).map(byte).collect()
    }

    #[test]
    fn packets_read_at_once_give_what_one_pass_gives() {
        let mut seed = 9;
        for channels in [1, 2] {
            let config = Config {
                rate: 44100,
                index: 4,
                channels,
                layout: Vec::new(),
                high_efficiency_core: false,
            };
            let packets: Vec<_> = (0..70).map(|_| packet(channels, &mut seed)).collect();
            let packets: Vec<_> = packets.iter().map(Vec::as_slice).collect();
            let mut planes = vec![Vec::new(); channels];
            let mut reader = Aac::new(config.clone()).unwrap();
            for packet in &packets {
                reader.decode(packet, &mut planes).unwrap();
            }
            assert!(reader.steps > 1000);
            assert_eq!(noise_after(reader.steps), reader.noise);
            for (skipped, end) in [
                (0, usize::MAX),
                (1024, 70 * 1024),
                (2112, 69 * 1024 + 5),
                (20 * 1024 + 7, 50 * 1024),
                (69 * 1024 + 1, 70 * 1024),
            ] {
                let end_frame = planes[0].len().min(end);
                let expected: Vec<_> = planes.iter().flat_map(|p| &p[skipped..end_frame]).collect();
                let (frames, samples) = split(&config, &packets, skipped, end, 1 << 20).unwrap();
                assert_eq!(frames, end_frame - skipped);
                assert!(samples.iter().eq(expected), "{channels} {skipped} {end}");
                assert_eq!(split(&config, &packets, skipped, end, frames - 1), None);
            }
            for place in [0, 17, 18, 40, 69] {
                let mut damaged = packets.clone();
                damaged[place] = &packets[place][..1];
                assert_eq!(split(&config, &damaged, 0, usize::MAX, 1 << 20), None);
            }
        }
    }
}
