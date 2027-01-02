const WRONG: u32 = 0x8000_0000;
static DECODE_TABLES: [[u32; 256]; 4] = decode_tables();

const fn decode_tables() -> [[u32; 256]; 4] {
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut tables = [[WRONG; 256]; 4];
    let mut value = 0;
    while value < letters.len() {
        let index = letters[value] as usize;
        let bits = value as u32;
        tables[0][index] = bits << 2;
        tables[1][index] = (bits >> 4) | ((bits & 0x0F) << 12);
        tables[2][index] = ((bits >> 2) << 8) | ((bits & 0x03) << 22);
        tables[3][index] = bits << 16;
        value += 1;
    }
    tables
}

#[inline(always)]
fn unpack_word(group: [u8; 4]) -> u32 {
    DECODE_TABLES[0][usize::from(group[0])]
        | DECODE_TABLES[1][usize::from(group[1])]
        | DECODE_TABLES[2][usize::from(group[2])]
        | DECODE_TABLES[3][usize::from(group[3])]
}

/// Standard base64 (RFC 4648) with padding.
pub fn encode(source: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(source.len().div_ceil(3) * 4);
    let mut chunks = source.chunks_exact(3);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        output.push(LETTERS[((n >> 18) & 63) as usize] as char);
        output.push(LETTERS[((n >> 12) & 63) as usize] as char);
        output.push(LETTERS[((n >> 6) & 63) as usize] as char);
        output.push(LETTERS[(n & 63) as usize] as char);
    }
    let rest = chunks.remainder();
    match rest.len() {
        0 => {}
        1 => {
            let n = u32::from(rest[0]);
            output.push(LETTERS[(n >> 2) as usize] as char);
            output.push(LETTERS[((n & 3) << 4) as usize] as char);
            output.push('=');
            output.push('=');
        }
        _ => {
            let n = (u32::from(rest[0]) << 8) | u32::from(rest[1]);
            output.push(LETTERS[(n >> 10) as usize] as char);
            output.push(LETTERS[((n >> 4) & 63) as usize] as char);
            output.push(LETTERS[((n & 15) << 2) as usize] as char);
            output.push('=');
        }
    }
    output
}

pub fn decode(source: &[u8]) -> Option<Vec<u8>> {
    let (groups, []) = source.as_chunks::<4>() else {
        return None;
    };
    let mut output = vec![0; groups.len() * 3];
    let size = decode_into(groups, &mut output)?;
    output.truncate(size);
    Some(output)
}

pub fn decode_into(groups: &[[u8; 4]], output: &mut [u8]) -> Option<usize> {
    if output.len() != groups.len() * 3 {
        return None;
    }
    let Some((last, whole)) = groups.split_last() else {
        return Some(0);
    };
    let mut seen = 0;
    let (group_quads, group_tail) = whole.as_chunks::<4>();
    let (out_blocks, out_tail) = output[..whole.len() * 3].as_chunks_mut::<12>();
    for (block_groups, block_out) in group_quads.iter().zip(out_blocks) {
        let g0 = unpack_word(block_groups[0]);
        let g1 = unpack_word(block_groups[1]);
        let g2 = unpack_word(block_groups[2]);
        let g3 = unpack_word(block_groups[3]);
        seen |= g0 | g1 | g2 | g3;
        block_out[0..4].copy_from_slice(&(g0 | (g1 << 24)).to_le_bytes());
        block_out[4..8].copy_from_slice(&((g1 >> 8) | (g2 << 16)).to_le_bytes());
        block_out[8..12].copy_from_slice(&((g2 >> 16) | (g3 << 8)).to_le_bytes());
    }
    for (group, bytes) in group_tail.iter().zip(out_tail.as_chunks_mut::<3>().0) {
        let word = unpack_word(*group);
        seen |= word;
        let raw = word.to_le_bytes();
        *bytes = [raw[0], raw[1], raw[2]];
    }
    let (letters, padding) = match *last {
        [a, b, b'=', b'='] => ([a, b, b'A', b'A'], 2),
        [a, b, c, b'='] => ([a, b, c, b'A'], 1),
        letters => (letters, 0),
    };
    let word = unpack_word(letters);
    let raw = word.to_le_bytes();
    let unpacked = [raw[0], raw[1], raw[2]];
    if (seen | word) & WRONG != 0 || unpacked[3 - padding..].iter().any(|byte| *byte != 0) {
        return None;
    }
    output[whole.len() * 3..].copy_from_slice(&unpacked);
    Some(output.len() - padding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_into_covers_quad_blocks_tails_padding_and_invalid_lanes() {
        let mut wrong_len = [0u8; 2];
        assert_eq!(decode_into(&[*b"AAAA"], &mut wrong_len), None);
        assert_eq!(decode_into(&[], &mut []), Some(0));

        for len in 0..=32 {
            let source: Vec<u8> = (0..len).map(|i| (i * 37 + 19) as u8).collect();
            let encoded = encode(&source);
            let (groups, tail) = encoded.as_bytes().as_chunks::<4>();
            assert!(tail.is_empty());
            let mut out = vec![0xA5; groups.len() * 3];
            assert_eq!(decode_into(groups, &mut out), Some(source.len()));
            assert_eq!(&out[..source.len()], source.as_slice());
        }

        let base = encode(&(0..24u8).map(|i| i * 3 + 1).collect::<Vec<_>>()).into_bytes();
        for pos in 0..base.len() {
            for bad in [b'!', b'=', b' ', 0x80, 0xFF] {
                let mut mutated = base.clone();
                mutated[pos] = bad;
                let (groups, []) = mutated.as_chunks::<4>() else {
                    unreachable!()
                };
                let mut out = vec![0; groups.len() * 3];
                assert_eq!(decode_into(groups, &mut out), None, "pos {pos} bad {bad}");
            }
        }

        let mut pad_mid = base.clone();
        pad_mid.splice(base.len() - 4.., *b"AA=A");
        let mut pad2_bad = base.clone();
        pad2_bad.splice(base.len() - 4.., *b"AB==");
        let mut pad1_nz = base.clone();
        pad1_nz.splice(base.len() - 4.., *b"AAB=");
        for bad in [pad_mid, pad2_bad, pad1_nz] {
            let (groups, tail) = bad.as_chunks::<4>();
            assert!(tail.is_empty());
            let mut out = vec![0; groups.len() * 3];
            assert_eq!(decode_into(groups, &mut out), None);
        }

        let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for byte in 0u8..=255 {
            let expected = letters.iter().position(|&c| c == byte).map(|v| v as u32);
            for lane in 0..4 {
                let mut group = [b'A'; 4];
                group[lane] = byte;
                let word = unpack_word(group);
                match expected {
                    Some(v) => {
                        assert_eq!(word & WRONG, 0);
                        let raw = word.to_le_bytes();
                        let shifted = v << (18 - 6 * lane);
                        assert_eq!(
                            [raw[0], raw[1], raw[2]],
                            [(shifted >> 16) as u8, (shifted >> 8) as u8, shifted as u8]
                        );
                    }
                    None => assert_eq!(word & WRONG, WRONG),
                }
            }
        }
    }
}
