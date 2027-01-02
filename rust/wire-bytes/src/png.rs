use crate::{
    adler32, crc32,
    deflate::{BLOCK, deflate},
};

fn chunk(output: &mut Vec<u8>, kind: &[u8; 4], bytes: &[u8]) -> Option<()> {
    output.extend(u32::try_from(bytes.len()).ok()?.to_be_bytes());
    let start = output.len();
    output.extend(kind);
    output.extend(bytes);
    output.extend(crc32(&output[start..]).to_be_bytes());
    Some(())
}

pub fn encode(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    let stride = (width as usize).checked_mul(4)?;
    if stride.checked_mul(height as usize)? != bgra.len() {
        return None;
    }
    encode_rows(width, height, stride, bgra, false)
}

const STRAIGHT_RECIP: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut alpha = 0usize;
    while alpha < 256 {
        let divisor = if alpha == 0 { 1 } else { alpha as u32 };
        table[alpha] = (1u32 << 24).div_ceil(divisor);
        alpha += 1;
    }
    table
};

#[inline]
fn straight_channel(value: u8, bias: u32, recip: u64) -> u8 {
    let numerator = u64::from(u32::from(value) * 255 + bias);
    ((numerator * recip) >> 24).min(255) as u8
}

#[inline]
fn convert_bgra_row(src: &[u8], dst: &mut [u8]) {
    for (&[b, g, r, a], out) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0)
    {
        *out = if a == 255 {
            [r, g, b, 255]
        } else {
            let bias = u32::from(a / 2);
            let recip = u64::from(STRAIGHT_RECIP[usize::from(a)]);
            [
                straight_channel(r, bias, recip),
                straight_channel(g, bias, recip),
                straight_channel(b, bias, recip),
                a,
            ]
        };
    }
}

/// The straight RGBA pixels of an 8-bit, truecolor-with-alpha, non-interlaced PNG.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let estimate = i16::from(left) + i16::from(up) - i16::from(corner);
    let left_distance = (estimate - i16::from(left)).abs();
    let up_distance = (estimate - i16::from(up)).abs();
    let corner_distance = (estimate - i16::from(corner)).abs();
    if left_distance <= up_distance && left_distance <= corner_distance {
        left
    } else if up_distance <= corner_distance {
        up
    } else {
        corner
    }
}

fn unfilter(width: u32, height: u32, raw: &[u8]) -> Option<Decoded> {
    let stride = (width as usize).checked_mul(4)?;
    if stride == 0 || stride > i32::MAX as usize || height == 0 || height > i32::MAX as u32 {
        return None;
    }
    let row = stride.checked_add(1)?;
    if raw.len() != row.checked_mul(height as usize)? {
        return None;
    }
    let mut pixels = vec![0u8; stride.checked_mul(height as usize)?];
    for y in 0..height as usize {
        let filter = raw[y * row];
        if filter > 4 {
            return None;
        }
        let previous = if y == 0 {
            None
        } else {
            Some(pixels[(y - 1) * stride..y * stride].to_vec())
        };
        let source = &raw[y * row + 1..][..stride];
        for (i, &byte) in source.iter().enumerate() {
            let left = if i >= 4 { pixels[y * stride + i - 4] } else { 0 };
            let up = previous.as_ref().map_or(0, |row| row[i]);
            let corner = if i >= 4 { previous.as_ref().map_or(0, |row| row[i - 4]) } else { 0 };
            let pixel = match filter {
                0 => byte,
                1 => byte.wrapping_add(left),
                2 => byte.wrapping_add(up),
                3 => byte.wrapping_add(u8::try_from((u16::from(left) + u16::from(up)) / 2).ok()?),
                4 => byte.wrapping_add(paeth(left, up, corner)),
                _ => return None,
            };
            pixels[y * stride + i] = pixel;
        }
    }
    Some(Decoded { width, height, pixels })
}

/// The straight RGBA pixels of a PNG, when it is 8-bit, truecolor-with-alpha and non-interlaced.
pub fn decode(data: &[u8]) -> Option<Decoded> {
    if data.len() < 8 || data[..8] != *b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut cursor = 8usize;
    let (mut width, mut height) = (0u32, 0u32);
    let mut seen_header = false;
    let mut compressed = Vec::new();
    while cursor.checked_add(8)? <= data.len() {
        let length =
            usize::try_from(u32::from_be_bytes(data[cursor..cursor + 4].try_into().ok()?)).ok()?;
        let start = cursor.checked_add(8)?;
        let end = start.checked_add(length)?;
        if end.checked_add(4)? > data.len() {
            return None;
        }
        let kind = &data[cursor + 4..cursor + 8];
        if crc32(&data[cursor + 4..end]) != u32::from_be_bytes(data[end..end + 4].try_into().ok()?) {
            return None;
        }
        match kind {
            b"IHDR" if !seen_header && length == 13 => {
                seen_header = true;
                let header = &data[start..end];
                width = u32::from_be_bytes(header[..4].try_into().ok()?);
                height = u32::from_be_bytes(header[4..8].try_into().ok()?);
                if header[8..] != [8, 6, 0, 0, 0] {
                    return None;
                }
            }
            b"IDAT" => compressed.extend_from_slice(&data[start..end]),
            b"IEND" if seen_header => {
                let expected = (width as usize)
                    .checked_mul(4)?
                    .checked_add(1)?
                    .checked_mul(height as usize)?;
                return unfilter(width, height, &crate::inflate_zlib(&compressed, expected)?);
            }
            _ => {}
        }
        cursor = end.checked_add(4)?;
    }
    None
}

pub fn encode_rows(
    width: u32,
    height: u32,
    stride: usize,
    pixels: &[u8],
    rgba: bool,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return None;
    }
    let width_bytes = (width as usize).checked_mul(4)?;
    let stride = if rgba { width_bytes } else { stride };
    let required = stride
        .checked_mul(height as usize - 1)?
        .checked_add(width_bytes)?;
    if stride < width_bytes || pixels.len() < required || (rgba && pixels.len() != required) {
        return None;
    }
    let raw_size = width_bytes.checked_add(1)?.checked_mul(height as usize)?;
    let mut raw = Vec::new();
    raw.try_reserve_exact(raw_size).ok()?;
    if rgba {
        for row in pixels[..required].chunks(stride) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
    } else {
        raw.resize(raw_size, 0);
        for (row, out_row) in pixels[..required]
            .chunks(stride)
            .zip(raw.chunks_exact_mut(width_bytes + 1))
        {
            convert_bgra_row(&row[..width_bytes], &mut out_row[1..]);
        }
    }

    let blocks = raw.len().div_ceil(BLOCK);
    let size = raw
        .len()
        .checked_add(blocks.checked_mul(5)?)?
        .checked_add(6)?;
    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    header[8..].copy_from_slice(&[8, 6, 0, 0, 0]);
    let mut output = Vec::new();
    output.try_reserve_exact(size.checked_add(57)?).ok()?;
    output.extend(b"\x89PNG\r\n\x1a\n");
    chunk(&mut output, b"IHDR", &header)?;
    output.extend([0; 4]);
    let start = output.len();
    output.extend(b"IDAT");
    output.extend([0x78, 0x01]);
    deflate(&raw, &mut output);
    output.extend(adler32(&raw).to_be_bytes());
    let size = u32::try_from(output.len() - start - 4).ok()?;
    output[start - 4..start].copy_from_slice(&size.to_be_bytes());
    output.extend(crc32(&output[start..]).to_be_bytes());
    chunk(&mut output, b"IEND", &[])?;
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_accept_padded_rows_and_straight_rgba_stays_straight() {
        let padded = [8, 64, 72, 128, 1, 2, 3, 4, 128, 9, 0, 255];
        let rgba = [143, 128, 16, 128, 0, 9, 128, 255];
        let tight = [8, 64, 72, 128, 128, 9, 0, 255];
        let png = encode(1, 2, &tight).unwrap();
        assert_eq!(encode_rows(1, 2, 8, &padded, false).unwrap(), png);
        assert_eq!(encode_rows(1, 2, 0, &rgba, true).unwrap(), png);
        assert!(encode_rows(1, 2, 8, &padded[..11], false).is_none());
        assert!(encode_rows(1, 2, 3, &padded, false).is_none());
        assert!(encode_rows(1, 2, usize::MAX, &padded, false).is_none());
        assert!(encode_rows(1, 2, 0, &padded, true).is_none());
        assert!(encode(1, 2, &padded).is_none());
    }

    #[test]
    fn bgra_unpremultiply_matches_division_for_every_byte_pair() {
        let mut bgra = Vec::with_capacity(256 * 4);
        let mut expected = Vec::with_capacity(256 * 4);
        for alpha in 0..=255u8 {
            bgra.clear();
            expected.clear();
            let divisor = u32::from(alpha).max(1);
            for value in 0..=255u8 {
                let g = value.wrapping_mul(37);
                let r = value.wrapping_mul(113);
                bgra.extend_from_slice(&[value, g, r, alpha]);
                let straight = |channel: u8| {
                    ((u32::from(channel) * 255 + divisor / 2) / divisor).min(255) as u8
                };
                expected.extend_from_slice(&[straight(r), straight(g), straight(value), alpha]);
            }
            let mut out = vec![0u8; 256 * 4];
            convert_bgra_row(&bgra, &mut out);
            assert_eq!(out, expected, "alpha {alpha}");
            let png = encode(256, 1, &bgra).unwrap();
            let raw = crate::inflate_zlib(&png[41..png.len() - 16], 256 * 4 + 1).unwrap();
            assert_eq!(raw[0], 0);
            assert_eq!(&raw[1..], expected.as_slice(), "encoded alpha {alpha}");
        }
    }

    #[test]
    fn decode_returns_the_pixels_the_encoder_wrote() {
        let (width, height) = (7u32, 5u32);
        let pixels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8, (y * 40) as u8, (x ^ y) as u8, 255u8]))
            .collect();
        let encoded = encode_rows(width, height, (width as usize) * 4, &pixels, true).unwrap();
        let decoded = decode(&encoded).unwrap();
        assert_eq!(decoded.width, width);
        assert_eq!(decoded.height, height);
        assert_eq!(decoded.pixels, pixels);
    }

    #[test]
    fn decode_rejects_unknown_shapes_and_lies() {
        assert!(decode(&[]).is_none());
        assert!(decode(b"not a png").is_none());
        let png = encode(1, 1, &[255, 0, 0, 255]).unwrap();
        assert!(decode(&png[..png.len() - 1]).is_none());
        let mut corrupt = encode(1, 1, &[255, 0, 0, 255]).unwrap();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xFF;
        assert!(decode(&corrupt).is_none());
        assert!(decode(&encode(1, 1, &[255, 0, 0, 255]).unwrap()).is_some());
    }

    #[test]
    fn a_page_takes_a_small_part_of_its_pixels() {
        let ink = |x: u32, y: u32| {
            if y % 40 == 39 || (x * y).is_multiple_of(97) && x < 200 {
                32
            } else {
                240
            }
        };
        let rows =
            (0..700).map(|y| (0..400).flat_map(move |x| [ink(x, y), ink(x, y), ink(x, y), 255]));
        let png = encode(400, 700, &rows.clone().flatten().collect::<Vec<_>>()).unwrap();
        assert!(png.len() < 60_000, "{}", png.len());
        let raw = crate::inflate_zlib(&png[41..png.len() - 16], 700 * 1601).unwrap();
        assert!(
            raw.into_iter()
                .eq(rows.flat_map(|row| [0].into_iter().chain(row)))
        );
    }
}
