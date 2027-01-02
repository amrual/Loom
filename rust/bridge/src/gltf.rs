#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes};
use loom_gltf::{Error, Options, encoded_payload};
use loom_model_payload::{Limits, decode_with_signed_limits};

const PAYLOAD: u8 = 0;
const NOT_GLTF: u8 = 1;
const MALFORMED: u8 = 2;
const LIMIT_EXCEEDED: u8 = 3;
const UNSUPPORTED: u8 = 4;

const LIMIT_NUMBERS: usize = 16;

fn limits(numbers: &[u64; LIMIT_NUMBERS]) -> Option<Limits> {
    let size = |index: usize| usize::try_from(numbers[index]).unwrap_or(usize::MAX);
    Some(Limits {
        file_bytes: size(0),
        meshes: size(1),
        materials: size(2),
        textures: size(3),
        vertices: size(4),
        triangles: size(5),
        texture_dimension: size(6),
        texture_bytes: size(7),
        payload_bytes: size(8),
        joints: size(9),
        clips: size(10),
        keys_per_track: size(11),
        total_keys: size(12),
        events: size(13),
        name_bytes: size(14),
        duration: f32::from_bits(u32::try_from(numbers[15]).ok()?),
    })
}

fn options(numbers: &[u64]) -> Option<Options> {
    let (depth, words) = numbers.split_last()?;
    let mut options = Options::from(limits(words.try_into().ok()?)?);
    options.depth = (*depth).min(128) as usize;
    Some(options)
}

fn tagged(mut answer: Vec<u8>, tag: u8) -> Vec<u8> {
    answer.reserve_exact(1);
    answer.push(tag);
    answer
}

fn answer(model: &[u8], numbers: &[u64]) -> Option<Vec<u8>> {
    Some(match encoded_payload(model, options(numbers)?, None) {
        Ok(payload) => tagged(payload, PAYLOAD),
        Err(Error::NotGltf) => vec![NOT_GLTF],
        Err(Error::Malformed(text)) => tagged(text.into_bytes(), MALFORMED),
        Err(Error::LimitExceeded(text)) => tagged(text.into_bytes(), LIMIT_EXCEEDED),
        Err(Error::Unsupported(text)) => tagged(text.into_bytes(), UNSUPPORTED),
    })
}

fn summarized(payload: &[u8], numbers: &[u64]) -> Option<Vec<u8>> {
    if let ([], [preset]) = (payload, numbers) {
        let limits = match preset {
            0 => Limits::STANDARD,
            1 => Limits::PLUGIN,
            2 => Limits::UNTRUSTED,
            _ => return None,
        };
        let mut bytes = Vec::with_capacity(LIMIT_NUMBERS * 4);
        for n in [
            limits.file_bytes, limits.meshes, limits.materials, limits.textures,
            limits.vertices, limits.triangles, limits.texture_dimension, limits.texture_bytes,
            limits.payload_bytes, limits.joints, limits.clips, limits.keys_per_track,
            limits.total_keys, limits.events, limits.name_bytes,
        ] {
            bytes.extend(u32::try_from(n).ok()?.to_le_bytes());
        }
        bytes.extend(limits.duration.to_le_bytes());
        return Some(bytes);
    }
    let numbers: &[u64; LIMIT_NUMBERS] = numbers.try_into().ok()?;
    let limits = limits(numbers)?;
    let summary = match decode_with_signed_limits(payload, limits.into()) {
        Ok(model) => model.summary(),
        Err(error) => {
            let reason: u32 = match error {
                loom_model_payload::Error::Malformed => 1,
                loom_model_payload::Error::LimitExceeded => 2,
                loom_model_payload::Error::Empty => 3,
            };
            return Some(reason.to_le_bytes().to_vec());
        }
    };
    let counts = [
        summary.clips,
        summary.meshes,
        summary.vertices,
        summary.triangles,
    ];
    let mut words = vec![0];
    for count in counts {
        words.push(u32::try_from(count).ok()?);
    }
    words.extend(summary.lower.map(f32::to_bits));
    words.extend(summary.upper.map(f32::to_bits));
    Some(words.into_iter().flat_map(u32::to_le_bytes).collect())
}

pub(crate) fn summary(payload: Option<&[u8]>, numbers: Option<&[u64]>) -> LoomBridgeAnswer {
    bytes(|| summarized(payload?, numbers?))
}

pub(crate) fn read(model: Option<&[u8]>, numbers: Option<&[u64]>) -> LoomBridgeAnswer {
    bytes(|| answer(model?, numbers?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit_numbers() -> Vec<u64> {
        let mut numbers = vec![1 << 20; LIMIT_NUMBERS];
        numbers[15] = u64::from(3600f32.to_bits());
        numbers
    }

    fn triangle() -> Vec<u8> {
        let one = 1.0f32.to_bits();
        let words = [
            0x334d4754,
            1,
            0,
            0,
            1,
            3,
            1,
            0,
            u32::MAX,
            0,
            0,
            0,
            one,
            0,
            0,
            0,
            one,
            0,
            0,
            1,
            2,
        ];
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    fn refused(payload: &[u8], numbers: &[u64]) -> u32 {
        let answer = summarized(payload, numbers).unwrap();
        u32::from_le_bytes(answer.try_into().unwrap())
    }

    #[test]
    fn a_summary_names_each_refusal_of_a_payload() {
        let bytes = triangle();
        let numbers = limit_numbers();
        for length in 0..bytes.len() {
            assert_eq!(refused(&bytes[..length], &numbers), 1, "{length}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(refused(&longer, &numbers), 1);
        let mut small = numbers.clone();
        small[4] = 2;
        assert_eq!(refused(&bytes, &small), 2);
        small = numbers.clone();
        small[8] = bytes.len() as u64 - 1;
        assert_eq!(refused(&bytes, &small), 2);
        let mut empty = bytes[..20].to_vec();
        empty[16] = 0;
        assert_eq!(refused(&empty, &numbers), 3);
        assert!(summarized(&bytes, &numbers[..15]).is_none());
        let mut bad = numbers.clone();
        bad[15] = u64::MAX;
        assert!(summarized(&bytes, &bad).is_none());
        assert_eq!(summary(None, Some(&numbers)).id, 0);
        assert_eq!(summary(Some(&bytes), None).id, 0);
    }

    #[test]
    fn a_summary_lists_its_counts_and_bounds_after_a_zero() {
        let words = [
            0,
            0,
            1,
            3,
            1,
            0,
            0,
            0,
            1.0f32.to_bits(),
            1.0f32.to_bits(),
            0,
        ];
        let expected: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(summarized(&triangle(), &limit_numbers()), Some(expected));
    }

    #[test]
    fn every_number_of_the_request_is_the_limit_of_its_place() {
        let mut request: Vec<u64> = (1..=17).collect();
        request[15] = u64::from(16f32.to_bits());
        let options = options(&request).unwrap();
        let l = options.limits;
        let limits = [
            l.file_bytes,
            l.meshes,
            l.materials,
            l.textures,
            l.vertices,
            l.triangles,
            l.texture_dimension,
            l.texture_bytes,
            l.payload_bytes,
            l.joints,
            l.clips,
            l.keys_per_track,
            l.total_keys,
            l.events,
            l.name_bytes,
        ];
        assert_eq!(limits.to_vec(), (1..=15).collect::<Vec<_>>());
        assert_eq!(l.duration, 16.0);
        assert_eq!(options.depth, 17);
    }

    #[test]
    fn each_trust_keeps_its_import_limits() {
        for (limits, expected) in [
            (Limits::STANDARD, [16 << 20, 48, 32768, 65536, 65536, 64, 128, 64, 49152, 256, 64, 64 << 20, 128 << 20, 64 << 20, 64 << 20, 128 << 20]),
            (Limits::PLUGIN, [4 << 20, 48, 2048, 4096, 4096, 64, 32, 64, 24576, 256, 64, 8 << 20, 8 << 20, 4 << 20, 64 << 20, 16 << 20]),
            (Limits::UNTRUSTED, [2 << 20, 48, 1024, 1024, 1024, 64, 16, 16, 3072, 256, 64, 4 << 20, 4 << 20, 2 << 20, 64 << 20, 8 << 20]),
        ] {
            let options = Options::from(limits);
            let actual = [
                options.json_bytes, options.depth, options.nodes, options.accessors,
                options.views, options.buffers, options.images, options.animations,
                options.channels, options.node_depth, options.morph_targets, options.morph_bytes,
                options.buffer_bytes, options.image_bytes, options.source_pixels, options.components,
            ];
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn a_short_request_is_refused() {
        let mut request = limit_numbers();
        assert!(answer(b"{}", &request).is_none());
        request.extend([48, 0]);
        assert!(answer(b"{}", &request).is_none());
    }

    #[test]
    fn what_is_not_gltf_says_so() {
        let mut request = limit_numbers();
        request.push(48);
        assert_eq!(answer(b"x", &request), Some(vec![NOT_GLTF]));
    }

    #[test]
    fn no_external_resource_can_start_a_second_request() {
        let mut request = limit_numbers();
        request.push(48);
        for uri in ["a.bin", "a%20b.bin", "a b.bin", "../outside"] {
            let model = format!(r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":4,"uri":"{uri}"}}]}}"#);
            assert_eq!(answer(model.as_bytes(), &request).unwrap().last(), Some(&UNSUPPORTED));
        }
    }
}
