use super::*;
const TWO: [(u32, u16); 64] = [
    (0x50505050, 0x8001),
    (0x40404040, 0x8001),
    (0x54545454, 0x8001),
    (0x54505040, 0x8001),
    (0x50404000, 0x8001),
    (0x55545450, 0x8001),
    (0x55545040, 0x8001),
    (0x54504000, 0x8001),
    (0x50400000, 0x8001),
    (0x55555450, 0x8001),
    (0x55544000, 0x8001),
    (0x54400000, 0x8001),
    (0x55555440, 0x8001),
    (0x55550000, 0x8001),
    (0x55555500, 0x8001),
    (0x55000000, 0x8001),
    (0x55150100, 0x8001),
    (0x00004054, 0x0005),
    (0x15010000, 0x0101),
    (0x00405054, 0x0005),
    (0x00004050, 0x0005),
    (0x15050100, 0x0101),
    (0x05010000, 0x0101),
    (0x40505054, 0x8001),
    (0x00404050, 0x0005),
    (0x05010100, 0x0101),
    (0x14141414, 0x0005),
    (0x05141450, 0x0005),
    (0x01155440, 0x0101),
    (0x00555500, 0x0101),
    (0x15014054, 0x0005),
    (0x05414150, 0x0005),
    (0x44444444, 0x8001),
    (0x55005500, 0x8001),
    (0x11441144, 0x0041),
    (0x05055050, 0x0101),
    (0x05500550, 0x0005),
    (0x11114444, 0x0101),
    (0x41144114, 0x8001),
    (0x44111144, 0x8001),
    (0x15055054, 0x0005),
    (0x01055040, 0x0101),
    (0x05041050, 0x0005),
    (0x05455150, 0x0005),
    (0x14414114, 0x0005),
    (0x50050550, 0x8001),
    (0x41411414, 0x8001),
    (0x00141400, 0x0041),
    (0x00041504, 0x0041),
    (0x00105410, 0x0005),
    (0x10541000, 0x0041),
    (0x04150400, 0x0101),
    (0x50410514, 0x8001),
    (0x41051450, 0x8001),
    (0x05415014, 0x0005),
    (0x14054150, 0x0005),
    (0x41050514, 0x8001),
    (0x41505014, 0x8001),
    (0x40011554, 0x8001),
    (0x54150140, 0x8001),
    (0x50505500, 0x8001),
    (0x00555050, 0x0005),
    (0x15151010, 0x0005),
    (0x54540404, 0x8001),
];
fn widened(lanes: u64, width: usize) -> u64 {
    lanes << (8 - width) | lanes >> (2 * width - 8) & LANES
}
fn bc7(src: &[u8]) -> Option<Block> {
    let bits = u128::from_le_bytes(*src.first_chunk()?);
    Some(match src[0].trailing_zeros() {
        0 => bc7_block::<0>(bits),
        1 => bc7_block::<1>(bits),
        2 => bc7_block::<2>(bits),
        3 => bc7_block::<3>(bits),
        4 => bc7_block::<4>(bits),
        5 => bc7_block::<5>(bits),
        6 => bc7_block::<6>(bits),
        7 => bc7_block::<7>(bits),
        _ => return None,
    })
}
#[inline(always)]
fn bc7_pack(lanes: u64) -> u32 {
    let lanes = lanes & LANES;
    let joined = lanes | (lanes >> 8);
    (joined as u32 & 0x0000_ffff) | ((joined >> 16) as u32 & 0xffff_0000)
}

#[inline(always)]
fn bc7_mix(a: u64, b: u64, weight: u64) -> u32 {
    bc7_pack(
        a.wrapping_mul(64 - weight)
            .wrapping_add(b.wrapping_mul(weight))
            .wrapping_add(0x0020_0020_0020_0020)
            >> 6,
    )
}

#[inline(always)]
fn bc7_fill<const C: usize>([a, b]: [u64; 2]) -> [u32; C] {
    let mut out = [0u32; C];
    match C {
        4 => {
            out[..4].copy_from_slice(&[
                bc7_pack(a),
                bc7_mix(a, b, 21),
                bc7_mix(a, b, 43),
                bc7_pack(b),
            ]);
        }
        8 => {
            out[..8].copy_from_slice(&[
                bc7_pack(a),
                bc7_mix(a, b, 9),
                bc7_mix(a, b, 18),
                bc7_mix(a, b, 27),
                bc7_mix(a, b, 37),
                bc7_mix(a, b, 46),
                bc7_mix(a, b, 55),
                bc7_pack(b),
            ]);
        }
        _ => {
            out[..16].copy_from_slice(&[
                bc7_pack(a),
                bc7_mix(a, b, 4),
                bc7_mix(a, b, 9),
                bc7_mix(a, b, 13),
                bc7_mix(a, b, 17),
                bc7_mix(a, b, 21),
                bc7_mix(a, b, 26),
                bc7_mix(a, b, 30),
                bc7_mix(a, b, 34),
                bc7_mix(a, b, 38),
                bc7_mix(a, b, 43),
                bc7_mix(a, b, 47),
                bc7_mix(a, b, 51),
                bc7_mix(a, b, 55),
                bc7_mix(a, b, 60),
                bc7_pack(b),
            ]);
        }
    }
    out
}

#[inline(always)]
fn bc7_paint<const S: usize, const W: usize, const C: usize>(
    ends: &[[u64; 2]],
    mut groups: u32,
    mut indices: u128,
) -> Block {
    let palettes: [[u32; C]; S] = std::array::from_fn(|s| bc7_fill::<C>(ends[s]));
    let mask = C - 1;
    let mut block = [[0; 4]; 16];
    let mut lo = indices as u64;
    for pixel in &mut block[..8] {
        let set = match S {
            1 => 0,
            2 => (groups & 1) as usize,
            _ => (groups & 3).min(2) as usize,
        };
        *pixel = palettes[set][lo as usize & mask].to_le_bytes();
        lo >>= W;
        groups >>= 2;
    }
    indices >>= 8 * W;
    let mut hi = indices as u64;
    for pixel in &mut block[8..] {
        let set = match S {
            1 => 0,
            2 => (groups & 1) as usize,
            _ => (groups & 3).min(2) as usize,
        };
        *pixel = palettes[set][hi as usize & mask].to_le_bytes();
        hi >>= W;
        groups >>= 2;
    }
    block
}

#[inline(always)]
fn bc7_paint_dual<const CW: usize, const CC: usize, const AW: usize, const AC: usize>(
    color: [u64; 2],
    opacity: [u64; 2],
    mut color_bits: u128,
    mut alpha_bits: u128,
) -> Block {
    let c_pal = bc7_fill::<CC>(color);
    let a_pal = bc7_fill::<AC>(opacity);
    let mut block = [[0; 4]; 16];
    let mut clo = color_bits as u64;
    let mut alo = alpha_bits as u64;
    for pixel in &mut block[..8] {
        *pixel = (c_pal[clo as usize & (CC - 1)] | a_pal[alo as usize & (AC - 1)]).to_le_bytes();
        clo >>= CW;
        alo >>= AW;
    }
    color_bits >>= 8 * CW;
    alpha_bits >>= 8 * AW;
    let mut chi = color_bits as u64;
    let mut ahi = alpha_bits as u64;
    for pixel in &mut block[8..] {
        *pixel = (c_pal[chi as usize & (CC - 1)] | a_pal[ahi as usize & (AC - 1)]).to_le_bytes();
        chi >>= CW;
        ahi >>= AW;
    }
    block
}

fn bc7_block<const MODE: usize>(bits: u128) -> Block {
    let (sets, partition, rgb, alpha, pbits, primary, secondary) = [
        (3, 4, 4, 0, 2, 3, 0),
        (2, 6, 6, 0, 1, 3, 0),
        (3, 6, 5, 0, 0, 2, 0),
        (2, 6, 7, 0, 2, 2, 0),
        (1, 0, 5, 6, 0, 2, 3),
        (1, 0, 7, 8, 0, 2, 2),
        (1, 0, 7, 7, 2, 4, 0),
        (2, 6, 5, 5, 2, 2, 0),
    ][MODE];
    let mut at = MODE + 1;
    let mut take = |n: usize| {
        let v = (bits >> at) as u64 & ((1 << n) - 1);
        at += n;
        v
    };
    let id = take(partition) as usize;
    let (groups, anchors) = match sets {
        2 => TWO[id],
        3 => THREE[id],
        _ => (0, 1),
    };
    let rotation = if secondary == 0 { 0 } else { take(2) as usize };
    let swap = MODE == 4 && take(1) != 0;
    let count = sets * 2;
    let mut ends = [[0; 2]; 4];
    let used = &mut ends.as_flattened_mut()[..count];
    for channel in 0..3 {
        let values = take(count * rgb);
        for (i, end) in used.iter_mut().enumerate() {
            *end |= (values >> (i * rgb) & ((1 << rgb) - 1)) << (16 * channel)
        }
    }
    let opacities = take(count * alpha);
    let low = take([0, sets, count][pbits]);
    let extra = usize::from(pbits != 0);
    for (i, end) in used.iter_mut().enumerate() {
        let bit = low >> if pbits == 1 { i / 2 } else { i } & 1;
        let color = widened(*end << extra | bit * 0x0001_0001_0001, rgb + extra);
        let opacity = if alpha == 0 {
            255
        } else {
            let value = opacities >> (i * alpha) & ((1 << alpha) - 1);
            widened(value << extra | bit, alpha + extra)
        };
        *end = color | opacity << 48
    }
    let indices = spaced(bits >> at, u32::from(anchors), primary);
    if secondary == 0 {
        return match MODE {
            0 => bc7_paint::<3, 3, 8>(&ends, groups, indices),
            1 => bc7_paint::<2, 3, 8>(&ends, groups, indices),
            2 => bc7_paint::<3, 2, 4>(&ends, groups, indices),
            6 => bc7_paint::<1, 4, 16>(&ends, groups, indices),
            _ => bc7_paint::<2, 2, 4>(&ends, groups, indices),
        };
    }
    let others = spaced(bits >> (at + 16 * primary - 1), 1, secondary);
    let lane = 16 * if rotation == 0 { 3 } else { rotation - 1 };
    let ends = ends[0].map(|end| {
        let turned = (end >> 48 ^ end >> lane) & 255;
        end ^ turned << 48 ^ turned << lane
    });
    let [color, opacity] =
        [!(255 << lane), 255 << lane].map(|kept: u64| ends.map(|end| end & kept));
    if MODE == 4 {
        if swap {
            bc7_paint_dual::<3, 8, 2, 4>(color, opacity, others, indices)
        } else {
            bc7_paint_dual::<2, 4, 3, 8>(color, opacity, indices, others)
        }
    } else {
        bc7_paint_dual::<2, 4, 2, 4>(color, opacity, indices, others)
    }
}
fn ramp(src: &[u8]) -> Option<[u8; 16]> {
    let bits = u64::from_le_bytes(*src.first_chunk()?) >> 16;
    let [a, b] = [src[0], src[1]].map(u16::from);
    let mut palette = [a as u8, b as u8, 0, 0, 0, 0, 0, 255];
    if a > b {
        for (t, value) in (1..).zip(&mut palette[2..]) {
            *value = (((7 - t) * a + t * b) / 7) as u8
        }
    } else {
        for (t, value) in (1..).zip(&mut palette[2..6]) {
            *value = (((5 - t) * a + t * b) / 5) as u8
        }
    }
    Some(std::array::from_fn(|i| {
        palette[(bits >> (3 * i) & 7) as usize]
    }))
}
fn rgb565(v: u16) -> [u8; 4] {
    let [r, g, b] = [(v >> 11) as u8, ((v >> 5) & 63) as u8, (v & 31) as u8];
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255]
}
fn block(src: &[u8], format: u8) -> Option<Block> {
    match format {
        7 => bc7(src),
        4 | 5 => {
            let red = ramp(src)?;
            let green = if format == 5 {
                ramp(&src[8..])?
            } else {
                [0; 16]
            };
            Some(std::array::from_fn(|i| [red[i], green[i], 0, 255]))
        }
        _ => {
            let colors = if format == 1 { src } else { &src[8..] };
            let a = u16::from_le_bytes(*colors.first_chunk()?);
            let b = u16::from_le_bytes(*colors[2..].first_chunk()?);
            let ends = [rgb565(a), rgb565(b)];
            let [x, y] = ends.map(|end| end.map(u16::from));
            let mixed =
                |x: [u16; 4], y: [u16; 4]| std::array::from_fn(|i| ((2 * x[i] + y[i]) / 3) as u8);
            let palette: [[u8; 4]; 4] = if format == 1 && a <= b {
                let middle = std::array::from_fn(|i| ((x[i] + y[i]) / 2) as u8);
                [ends[0], ends[1], middle, [0; 4]]
            } else {
                [ends[0], ends[1], mixed(x, y), mixed(y, x)]
            };
            let indices = word(colors, 4)?;
            let mut pixels: Block = std::array::from_fn(|i| palette[indices >> (2 * i) & 3]);
            if format == 2 {
                let bits = u64::from_le_bytes(*src.first_chunk()?);
                for (i, pixel) in pixels.iter_mut().enumerate() {
                    pixel[3] = (bits >> (4 * i) & 15) as u8 * 17
                }
            } else if format == 3 {
                for (pixel, opacity) in pixels.iter_mut().zip(ramp(src)?) {
                    pixel[3] = opacity
                }
            }
            Some(pixels)
        }
    }
}
pub(super) fn decode(src: &[u8], options: Options, alpha: bool) -> Option<Image> {
    let get = |i| word(src, i);
    if src.len() < 128
        || get(4)? != 124
        || get(76)? != 32
        || get(80)? & 4 == 0
        || get(112)? & 0x20fe00 != 0
        || get(8)? & 0x800000 != 0
        || get(24)? > 1
    {
        return None;
    }
    let w = get(16)?;
    let h = get(12)?;
    let levels = get(28)?.max(1);
    if !(1..=16384).contains(&w)
        || !(1..=16384).contains(&h)
        || levels > w.max(h).ilog2() as usize + 1
    {
        return None;
    }
    let mut cursor = 128;
    let mut opaque = false;
    let format = match &src[84..88] {
        b"DXT1" => 1,
        b"DXT3" => 2,
        b"DXT5" => 3,
        b"ATI1" | b"BC4U" => 4,
        b"ATI2" | b"BC5U" => 5,
        b"DX10" => {
            if get(132)? != 3 || get(136)? & 4 != 0 || get(140)? != 1 {
                return None;
            }
            opaque = match get(144)? & 7 {
                0 | 1 => false,
                3 => true,
                _ => return None,
            };
            cursor += 20;
            match get(128)? {
                71 | 72 => 1,
                74 | 75 => 2,
                77 | 78 => 3,
                80 => 4,
                83 => 5,
                98 | 99 => 7,
                _ => return None,
            }
        }
        _ => return None,
    };
    let size = if matches!(format, 1 | 4) { 8 } else { 16 };
    let mut choice = (w, h, cursor);
    let max = options.limits.texture_dimension;
    for level in 0..levels {
        let (x, y) = ((w >> level).max(1), (h >> level).max(1));
        if x.max(y) >= max {
            choice = (x, y, cursor)
        }
        cursor += x.div_ceil(4) * y.div_ceil(4) * size;
        if cursor > src.len() {
            return None;
        }
    }
    let (w, h, start) = choice;
    if w * h > options.source_pixels {
        return None;
    }
    let mut data = src[start..].chunks_exact(size);
    blocks(w, h, max, alpha && !opaque, false, || {
        block(data.next()?, format)
    })
}

const THREE: [(u32, u16); 64] = [
    (0xaa685050, 0x8009),
    (0x6a5a5040, 0x0109),
    (0x5a5a4200, 0x8101),
    (0x5450a0a8, 0x8009),
    (0xa5a50000, 0x8101),
    (0xa0a05050, 0x8009),
    (0x5555a0a0, 0x8009),
    (0x5a5a5050, 0x8101),
    (0xaa550000, 0x8101),
    (0xaa555500, 0x8101),
    (0xaaaa5500, 0x8041),
    (0x90909090, 0x8041),
    (0x94949494, 0x8041),
    (0xa4a4a4a4, 0x8021),
    (0xa9a59450, 0x8009),
    (0x2a0a4250, 0x0109),
    (0xa5945040, 0x8009),
    (0x0a425054, 0x0109),
    (0xa5a5a500, 0x8101),
    (0x55a0a0a0, 0x8009),
    (0xa8a85454, 0x8009),
    (0x6a6a4040, 0x0109),
    (0xa4a45000, 0x8041),
    (0x1a1a0500, 0x0501),
    (0x0050a4a4, 0x0029),
    (0xaaa59090, 0x8101),
    (0x14696914, 0x0141),
    (0x69691400, 0x0441),
    (0xa08585a0, 0x8101),
    (0xaa821414, 0x8021),
    (0x50a4a450, 0x8401),
    (0x6a5a0200, 0x8101),
    (0xa9a58000, 0x8101),
    (0x5090a0a8, 0x8009),
    (0xa8a09050, 0x8009),
    (0x24242424, 0x0421),
    (0x00aa5500, 0x0441),
    (0x24924924, 0x0501),
    (0x24499224, 0x0301),
    (0x50a50a50, 0x8401),
    (0x500aa550, 0x8041),
    (0xaaaa4444, 0x8009),
    (0x66660000, 0x8101),
    (0xa5a0a5a0, 0x8021),
    (0x50a050a0, 0x8009),
    (0x69286928, 0x8041),
    (0x44aaaa44, 0x8041),
    (0x66666600, 0x8101),
    (0xaa444444, 0x8009),
    (0x54a854a8, 0x8009),
    (0x95809580, 0x8021),
    (0x96969600, 0x8021),
    (0xa85454a8, 0x8021),
    (0x80959580, 0x8101),
    (0xaa141414, 0x8021),
    (0x96960000, 0x8401),
    (0xaaaa1414, 0x8021),
    (0xa05050a0, 0x8401),
    (0xa0a5a5a0, 0x8101),
    (0x96000000, 0xa001),
    (0x40804080, 0x8009),
    (0xa9a8a9a8, 0x9001),
    (0xaaaaaa44, 0x8009),
    (0x2a4a5254, 0x0109),
];

#[cfg(test)]
mod tests {
    use super::bc7;

    #[test]
    fn all_bc7_modes_keep_the_reference_pixels() {
        let digests = [
            0x2f02_6b88_5241_9ddb,
            0x5a39_2ee1_5722_c8b7,
            0x25eb_9982_40d2_ac4a,
            0x4138_bc49_ecef_0b6c,
            0xc625_4261_b085_2a32,
            0xe92c_70ad_e92a_722d,
            0x39bf_9982_afe3_8785,
            0x59f3_502d_9d41_2173,
        ];
        for (mode, expected) in digests.into_iter().enumerate() {
            let mut noise = 88_172_645_463_325_252u64;
            let mut digest = 0xcbf2_9ce4_8422_2325u64;
            for _ in 0..512 {
                let mut bytes = [0; 16];
                for b in &mut bytes {
                    noise ^= noise << 13;
                    noise ^= noise >> 7;
                    noise ^= noise << 17;
                    *b = (noise >> 24) as u8;
                }
                bytes[0] = (bytes[0] & !((2u16 << mode) - 1) as u8) | (1 << mode);
                for pixel in bc7(&bytes).unwrap() {
                    digest = (digest ^ u64::from(u32::from_le_bytes(pixel)))
                        .wrapping_mul(0x100_0000_01b3);
                }
            }
            assert_eq!(digest, expected, "mode {mode}");
        }
    }

    #[test]
    fn four_bit_bc7_weights_interpolate_every_channel() {
        let mut bits = (1u128 << 6) | (1u128 << 64);
        for channel in 0..4 {
            bits |= 127u128 << (14 + channel * 14);
        }
        for i in 1..16 {
            bits |= (i as u128) << (64 + i * 4);
        }
        let weights = [
            0u16, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64,
        ];
        let pixels = bc7(&bits.to_le_bytes()).unwrap();
        assert_eq!(
            pixels,
            weights.map(|weight| [((weight * 255 + 32) >> 6) as u8; 4])
        );
    }

    #[test]
    fn incomplete_bc7_blocks_and_missing_modes_are_refused() {
        for size in 0..16 {
            assert!(bc7(&[1; 16][..size]).is_none());
        }
        assert!(bc7(&[0; 16]).is_none());
    }
}
