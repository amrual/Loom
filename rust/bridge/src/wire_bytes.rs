#![forbid(unsafe_code)]

use loom_wire_bytes::{
    decode_base64_into, decode_zstandard_into, inflate_raw_into, inflate_zlib_into,
};

pub(crate) fn unpack_into(kind: u32, input: &[u8], output: &mut [u8]) -> bool {
    let unpacked = match kind {
        0 => inflate_raw_into(input, output),
        1 => inflate_zlib_into(input, output),
        2 => decode_zstandard_into(input, output),
        3 | 4 => {
            let (groups, rest) = input.as_chunks::<4>();
            if !rest.is_empty() {
                return false;
            }
            if kind == 3 {
                return decode_base64_into(groups, output).is_some();
            }
            let Some((padding, bytes)) = output.split_last_mut() else { return false };
            let Some(count) = decode_base64_into(groups, bytes) else { return false };
            *padding = (bytes.len() - count) as u8;
            return true;
        }
        _ => None,
    };
    unpacked.is_some()
}

pub(crate) fn write_digest(output: &mut [u8], digest: impl FnOnce() -> [u8; 32]) -> bool {
    if output.len() != loom_wire_bytes::sha256::DIGEST_LENGTH {
        return false;
    }
    output.copy_from_slice(&digest());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_wire_bytes::ROOM;

    const STORED: [u8; 8] = [1, 3, 0, 0xFC, 0xFF, b'a', b'b', b'c'];

    #[test]
    fn a_buffer_has_the_room_that_the_header_names() {
        let mut header = include_str!("../include/loom_wire_bytes.h").lines();
        let named = format!("#define LOOM_WIRE_BYTES_ROOM {ROOM}");
        assert!(header.any(|line| line == named));
        let mut buffer = [7; ROOM + 4];
        for length in 0..=buffer.len() {
            let is_whole = unpack_into(0, &STORED, &mut buffer[..length]);
            assert_eq!(is_whole, length == ROOM + 3, "{length}");
            for kind in 1..5 {
                assert!(!unpack_into(kind, &STORED, &mut buffer[..length]));
            }
        }
        assert_eq!(buffer[..3], *b"abc");
    }

    #[test]
    fn the_last_byte_counts_only_verified_padding() {
        for (input, padding) in [(b"YWJj", 0), (b"YWI=", 1), (b"YQ==", 2)] {
            let mut output = [9; 4];
            assert!(unpack_into(4, input, &mut output));
            assert_eq!(output[3], padding);
            assert_eq!(&output[..3 - padding as usize], &b"abc"[..3 - padding as usize]);
        }
        assert!(!unpack_into(4, b"AB==", &mut [0; 4]));
        assert!(!unpack_into(4, b"AAAA", &mut [0; 3]));
        assert!(!unpack_into(4, b"", &mut []));
    }

    #[test]
    fn base64_fills_three_bytes_per_group_including_padding() {
        let mut output = [0; 7];
        for length in 5..=7 {
            assert_eq!(
                unpack_into(3, b"YWJjZA==", &mut output[..length]),
                length == 6
            );
        }
        assert_eq!(&output[..6], b"abcd\0\0");
        for text in [
            b"YWJjZA=".as_slice(),
            b"YWJjZB==",
            b"YWJjZA==A",
            b"YW=jZA==",
        ] {
            assert!(!unpack_into(3, text, &mut output[..6]));
        }
    }
}
