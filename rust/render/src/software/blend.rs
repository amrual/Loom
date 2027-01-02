//! `Layer::Blend`: what the children drew is mixed into the picture with one
//! of the 19 modes. The formulas are those of the group shader of the window
//! (`blend.wgsl`, `mix.wgsl`), in the same order and in `f32`.

use super::{PaintError, Painter};
use crate::{
    geometry::Edges,
    list::Command,
    picture_layer::PictureLayer,
};
use loom_pixels::Area;
use std::sync::LazyLock;

type Rgb = [f32; 3];

const TINY: f32 = 1e-6;
const ENCODE_THRESHOLD: f32 = 0.003_130_8;
const ENCODE_SHIFT: u32 = 14;
const ENCODE_BASE: u32 = ENCODE_THRESHOLD.to_bits() >> ENCODE_SHIFT;
const ENCODE_TOP: u32 = 1.0_f32.to_bits() >> ENCODE_SHIFT;
const ENCODE_MARGIN: f32 = 0.001;

const UNIT: [f32; 256] = {
    let mut table = [0.; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.;
        i += 1;
    }
    table
};

static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| decode_value(UNIT[i]))
});

static STRAIGHT_LINEAR: LazyLock<Box<[f32]>> = LazyLock::new(|| {
    let mut table = Vec::with_capacity(255 * 256 / 2);
    for a in 1u8..=255 {
        let af = UNIT[usize::from(a)];
        for c in 0u8..a {
            table.push(decode_value((UNIT[usize::from(c)] / af).clamp(0., 1.)));
        }
    }
    table.into_boxed_slice()
});

static ENCODE_BYTE: LazyLock<Box<[u8]>> = LazyLock::new(|| {
    (ENCODE_BASE..=ENCODE_TOP)
        .map(|bucket| {
            let lo = f32::from_bits(bucket << ENCODE_SHIFT).clamp(ENCODE_THRESHOLD, 1.);
            let hi = f32::from_bits(((bucket + 1) << ENCODE_SHIFT) - 1).clamp(ENCODE_THRESHOLD, 1.);
            let a = encode_value(lo).clamp(0., 1.) * 255. + 0.5;
            let b = encode_value(hi).clamp(0., 1.) * 255. + 0.5;
            let ba = a as u8;
            let bb = b as u8;
            if ba == bb && ba > 0 && a.fract() >= ENCODE_MARGIN && b.fract() <= 1. - ENCODE_MARGIN {
                ba
            } else {
                0
            }
        })
        .collect()
});

fn each(f: impl Fn(usize) -> f32) -> Rgb {
    [f(0), f(1), f(2)]
}

fn luminance([blue, green, red]: Rgb) -> f32 {
    red * 0.3 + green * 0.59 + blue * 0.11
}

fn least(c: Rgb) -> f32 {
    c[0].min(c[1].min(c[2]))
}

fn most(c: Rgb) -> f32 {
    c[0].max(c[1].max(c[2]))
}

fn range(c: Rgb) -> f32 {
    most(c) - least(c)
}

fn with_luminance(c: Rgb, to: f32) -> Rgb {
    let shift = to - luminance(c);
    let mut out = c.map(|v| v + shift);
    let l = luminance(out);
    let (low, high) = (least(out), most(out));
    if low < 0. {
        out = out.map(|v| l + (v - l) * l / (l - low).max(TINY));
    }
    if high > 1. {
        out = out.map(|v| l + (v - l) * (1. - l) / (high - l).max(TINY));
    }
    out
}

fn with_saturation(c: Rgb, to: f32) -> Rgb {
    let low = least(c);
    c.map(|v| (v - low) * to / range(c).max(TINY))
}

fn hard(b: Rgb, s: Rgb) -> Rgb {
    each(|i| if s[i] <= 0.5 { 2. * b[i] * s[i] } else { 1. - 2. * (1. - b[i]) * (1. - s[i]) })
}

fn soft(b: Rgb, s: Rgb, image: bool) -> Rgb {
    each(|i| {
        let (b, s) = (b[i], s[i]);
        if !image {
            return (1. - 2. * s) * b * b + 2. * b * s;
        }
        let curve = if b <= 0.25 { ((16. * b - 12.) * b + 4.) * b } else { b.sqrt() };
        if s <= 0.5 { b - (1. - 2. * s) * b * (1. - b) } else { b + (2. * s - 1.) * (curve - b) }
    })
}

#[cfg(test)]
fn mixed(mode: u32, b: Rgb, s: Rgb, image: bool) -> Rgb {
    match mode {
        1 => each(|i| b[i] * s[i]),
        2 => each(|i| b[i] + s[i] - b[i] * s[i]),
        3 => hard(s, b),
        4 => each(|i| b[i].min(s[i])),
        5 => each(|i| b[i].max(s[i])),
        6 => each(|i| if b[i] <= 0. { 0. } else { (b[i] / (1. - s[i]).max(TINY)).min(1.) }),
        7 => each(|i| if b[i] >= 1. { 1. } else { 1. - (1. - b[i]) / s[i].max(TINY) }),
        8 => soft(b, s, image),
        9 => hard(b, s),
        10 => each(|i| (b[i] - s[i]).abs()),
        11 => each(|i| b[i] + s[i] - 2. * b[i] * s[i]),
        12 => with_luminance(with_saturation(s, range(b)), luminance(b)),
        13 => with_luminance(with_saturation(b, range(s)), luminance(b)),
        14 => with_luminance(s, luminance(b)),
        15 => with_luminance(b, luminance(s)),
        16 => each(|i| b[i] + s[i] - 1.),
        17 => each(|i| b[i] + s[i]),
        18 => each(|i| if image { (b[i] - s[i]).max(0.) } else { (s[i] - b[i]).max(0.) }),
        19 => each(|i| if image { b[i] / s[i].max(TINY) } else { s[i] / b[i].max(TINY) }),
        _ => s,
    }
}

fn decode_value(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn encode_value(v: f32) -> f32 {
    if v <= ENCODE_THRESHOLD { v * 12.92 } else { 1.055 * v.max(0.).powf(1. / 2.4) - 0.055 }
}

#[cfg(test)]
fn decode(c: Rgb) -> Rgb {
    c.map(decode_value)
}

fn encode(c: Rgb) -> Rgb {
    c.map(encode_value)
}

#[inline(always)]
fn decode_opaque(pixel: [u8; 4], table: &[f32; 256]) -> Rgb {
    [
        table[usize::from(pixel[0])],
        table[usize::from(pixel[1])],
        table[usize::from(pixel[2])],
    ]
}

#[inline(always)]
fn encode_level(value: f32, table: &[u8]) -> u8 {
    if value <= ENCODE_THRESHOLD {
        return level(value * 12.92);
    }
    if value >= 1. {
        return 255;
    }
    let idx = (value.to_bits() >> ENCODE_SHIFT).wrapping_sub(ENCODE_BASE) as usize;
    if let Some(&byte) = table.get(idx)
        && byte != 0
    {
        return byte;
    }
    level(1.055 * value.powf(1. / 2.4) - 0.055)
}

/// `over` of the shader: the premultiplied pixel `below` and the straight
/// colour `color` with its alpha, blended by `mode`.
#[cfg(test)]
fn over(mode: u32, image: bool, below: [f32; 4], color: [f32; 4], area: f32) -> [f32; 4] {
    over_with_top(mode, image, below, color, area, None)
}

#[cfg(test)]
fn over_with_top(
    mode: u32,
    image: bool,
    below: [f32; 4],
    color: [f32; 4],
    area: f32,
    top_decoded: Option<Rgb>,
) -> [f32; 4] {
    let ba = below[3];
    let mut base = [below[0], below[1], below[2]].map(|v| (v / ba.max(TINY)).clamp(0., 1.));
    let mut top = top_decoded
        .unwrap_or_else(|| [color[0], color[1], color[2]].map(|v| v.clamp(0., 1.)));
    let opaque = ba > 0.999;
    if image {
        base = decode(base);
        if top_decoded.is_none() {
            top = decode(top);
        }
    }
    let mut out = mixed(mode, base, top, image);
    if image {
        let low = if mode == 7 || mode == 16 { 0. } else { -1e6 };
        out = out.map(|v| v.clamp(low, 1.));
    }
    if mode == 16 && !image {
        out = each(|i| base[i] + color[3] * (top[i] - 1.));
    } else if mode == 17 && !image {
        out = each(|i| base[i] + color[3] * top[i]);
    } else if opaque {
        out = each(|i| base[i] + (out[i] - base[i]) * color[3]);
    }
    if image {
        out = encode(out.map(|v| v.clamp(0., 1.)));
        if !opaque {
            top = encode(top);
        }
    }
    out = out.map(|v| v.clamp(0., 1.));
    if opaque {
        return [out[0] * area, out[1] * area, out[2] * area, area];
    }
    let weight = color[3] * area;
    let rgb = each(|i| (top[i] * (1. - ba) + out[i] * ba) * weight);
    [rgb[0], rgb[1], rgb[2], weight]
}

/// `mix_frag`: the drawn pixel (premultiplied) mixed over `below`.
#[cfg(test)]
pub(super) fn mix(mode: u32, image: bool, below: [f32; 4], drawn: [f32; 4], opacity: f32) -> [f32; 4] {
    if drawn[3] <= 0. {
        return below;
    }
    let straight = [drawn[0] / drawn[3], drawn[1] / drawn[3], drawn[2] / drawn[3], drawn[3] * opacity];
    let top = over(mode, image, below, straight, 1.);
    std::array::from_fn(|i| top[i] + below[i] * (1. - top[3]))
}

fn level(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255. + 0.5) as u8
}

#[inline(always)]
fn div255(x: u32) -> u8 {
    let t = x + 128;
    ((t + (t >> 8)) >> 8) as u8
}

#[inline(always)]
fn mul255(a: u8, b: u8) -> u8 {
    div255(u32::from(a) * u32::from(b))
}

#[inline(always)]
fn hard_u8(b: u8, s: u8) -> u8 {
    if s <= 127 {
        div255(2 * u32::from(b) * u32::from(s))
    } else {
        255 - div255(2 * u32::from(255 - b) * u32::from(255 - s))
    }
}

#[inline(always)]
fn straight_unit(c: u8, a: u8) -> f32 {
    if c == 0 {
        0.
    } else if c >= a {
        1.
    } else {
        UNIT[usize::from(c)] / UNIT[usize::from(a)]
    }
}

#[inline(always)]
fn decode_straight(pixel: [u8; 4], linear_lut: &[f32; 256], straight_lut: &[f32]) -> Rgb {
    if pixel[3] == 255 {
        return decode_opaque(pixel, linear_lut);
    }
    if pixel[3] == 0 {
        return [0.; 3];
    }
    let a = pixel[3];
    let au = usize::from(a);
    let base = (au * (au - 1)) >> 1;
    [
        if pixel[0] == 0 {
            0.
        } else if pixel[0] >= a {
            1.
        } else {
            straight_lut[base + usize::from(pixel[0])]
        },
        if pixel[1] == 0 {
            0.
        } else if pixel[1] >= a {
            1.
        } else {
            straight_lut[base + usize::from(pixel[1])]
        },
        if pixel[2] == 0 {
            0.
        } else if pixel[2] >= a {
            1.
        } else {
            straight_lut[base + usize::from(pixel[2])]
        },
    ]
}

#[inline(always)]
fn mixed_const<const MODE: u32>(b: Rgb, s: Rgb, image: bool) -> Rgb {
    match MODE {
        1 => each(|i| b[i] * s[i]),
        2 => each(|i| b[i] + s[i] - b[i] * s[i]),
        3 => hard(s, b),
        4 => each(|i| b[i].min(s[i])),
        5 => each(|i| b[i].max(s[i])),
        6 => each(|i| if b[i] <= 0. { 0. } else { (b[i] / (1. - s[i]).max(TINY)).min(1.) }),
        7 => each(|i| if b[i] >= 1. { 1. } else { 1. - (1. - b[i]) / s[i].max(TINY) }),
        8 => soft(b, s, image),
        9 => hard(b, s),
        10 => each(|i| (b[i] - s[i]).abs()),
        11 => each(|i| b[i] + s[i] - 2. * b[i] * s[i]),
        12 => with_luminance(with_saturation(s, range(b)), luminance(b)),
        13 => with_luminance(with_saturation(b, range(s)), luminance(b)),
        14 => with_luminance(s, luminance(b)),
        15 => with_luminance(b, luminance(s)),
        16 => each(|i| b[i] + s[i] - 1.),
        17 => each(|i| b[i] + s[i]),
        18 => each(|i| if image { (b[i] - s[i]).max(0.) } else { (s[i] - b[i]).max(0.) }),
        19 => each(|i| if image { b[i] / s[i].max(TINY) } else { s[i] / b[i].max(TINY) }),
        _ => s,
    }
}

#[inline(always)]
fn mixed_srgb_channel<const MODE: u32>(b: u8, s: u8) -> u8 {
    match MODE {
        1 => mul255(b, s),
        2 => 255 - mul255(255 - b, 255 - s),
        3 => hard_u8(s, b),
        4 => b.min(s),
        5 => b.max(s),
        9 => hard_u8(b, s),
        10 => b.abs_diff(s),
        11 => div255(255 * (u32::from(b) + u32::from(s)) - 2 * u32::from(b) * u32::from(s)),
        16 => (u16::from(b) + u16::from(s)).saturating_sub(255) as u8,
        17 => b.saturating_add(s),
        18 => s.saturating_sub(b),
        _ => s,
    }
}

#[inline(always)]
fn blend_srgb_mode<const MODE: u32>(below: [u8; 4], drawn: [u8; 4]) -> [u8; 4] {
    let da = drawn[3];
    if da == 0 {
        return below;
    }
    let ba = below[3];
    if below == [0; 4] {
        return [drawn[0].min(da), drawn[1].min(da), drawn[2].min(da), da];
    }
    if ba == 255 && da == 255 && matches!(MODE, 0 | 1 | 2 | 3 | 4 | 5 | 9 | 10 | 11 | 16 | 17 | 18) {
        return [
            mixed_srgb_channel::<MODE>(below[0], drawn[0]),
            mixed_srgb_channel::<MODE>(below[1], drawn[1]),
            mixed_srgb_channel::<MODE>(below[2], drawn[2]),
            255,
        ];
    }
    let base = if ba == 255 {
        [UNIT[usize::from(below[0])], UNIT[usize::from(below[1])], UNIT[usize::from(below[2])]]
    } else {
        [straight_unit(below[0], ba), straight_unit(below[1], ba), straight_unit(below[2], ba)]
    };
    let top = if da == 255 {
        [UNIT[usize::from(drawn[0])], UNIT[usize::from(drawn[1])], UNIT[usize::from(drawn[2])]]
    } else {
        [straight_unit(drawn[0], da), straight_unit(drawn[1], da), straight_unit(drawn[2], da)]
    };
    let alpha = UNIT[usize::from(da)];
    if ba == 255 {
        let out = if MODE == 16 {
            each(|i| (base[i] + alpha * (top[i] - 1.)).clamp(0., 1.))
        } else if MODE == 17 {
            each(|i| (base[i] + alpha * top[i]).clamp(0., 1.))
        } else {
            let mixed = mixed_const::<MODE>(base, top, false);
            each(|i| (base[i] + (mixed[i] - base[i]) * alpha).clamp(0., 1.))
        };
        return [level(out[0]), level(out[1]), level(out[2]), 255];
    }
    let ba_f = UNIT[usize::from(ba)];
    let out = if MODE == 16 {
        each(|i| (base[i] + alpha * (top[i] - 1.)).clamp(0., 1.))
    } else if MODE == 17 {
        each(|i| (base[i] + alpha * top[i]).clamp(0., 1.))
    } else {
        mixed_const::<MODE>(base, top, false).map(|v| v.clamp(0., 1.))
    };
    let inv_alpha = 1. - alpha;
    let inv_ba = 1. - ba_f;
    let pixel = [
        level((top[0] * inv_ba + out[0] * ba_f) * alpha + UNIT[usize::from(below[0])] * inv_alpha),
        level((top[1] * inv_ba + out[1] * ba_f) * alpha + UNIT[usize::from(below[1])] * inv_alpha),
        level((top[2] * inv_ba + out[2] * ba_f) * alpha + UNIT[usize::from(below[2])] * inv_alpha),
        level(alpha + ba_f * inv_alpha),
    ];
    if pixel[3] == 0 { [0; 4] } else { pixel }
}

#[inline(always)]
fn blend_linear_mode<const MODE: u32>(
    below: [u8; 4],
    drawn: [u8; 4],
    linear_lut: &[f32; 256],
    encode_tbl: &[u8],
    straight_lut: &[f32],
) -> [u8; 4] {
    let da = drawn[3];
    if da == 0 {
        return below;
    }
    let ba = below[3];
    if ba == 255 {
        let base = decode_opaque(below, linear_lut);
        let top = decode_straight(drawn, linear_lut, straight_lut);
        let alpha = UNIT[usize::from(da)];
        let low = if MODE == 7 || MODE == 16 { 0. } else { -1e6 };
        let out = mixed_const::<MODE>(base, top, true).map(|v| v.clamp(low, 1.));
        let rgb = each(|i| base[i] + (out[i] - base[i]) * alpha)
            .map(|v| encode_level(v.clamp(0., 1.), encode_tbl));
        return [rgb[0], rgb[1], rgb[2], 255];
    }
    if below == [0; 4] {
        return [drawn[0].min(da), drawn[1].min(da), drawn[2].min(da), da];
    }
    let base = decode_straight(below, linear_lut, straight_lut);
    let mut top = decode_straight(drawn, linear_lut, straight_lut);
    let out = mixed_const::<MODE>(base, top, true)
        .map(|v| encode_value(v.clamp(0., 1.)).clamp(0., 1.));
    top = encode(top).map(|v| v.clamp(0., 1.));
    let ba_f = UNIT[usize::from(ba)];
    let weight = UNIT[usize::from(da)];
    let inv_weight = 1. - weight;
    let inv_ba = 1. - ba_f;
    let pixel = [
        level((top[0] * inv_ba + out[0] * ba_f) * weight + UNIT[usize::from(below[0])] * inv_weight),
        level((top[1] * inv_ba + out[1] * ba_f) * weight + UNIT[usize::from(below[1])] * inv_weight),
        level((top[2] * inv_ba + out[2] * ba_f) * weight + UNIT[usize::from(below[2])] * inv_weight),
        level(weight + ba_f * inv_weight),
    ];
    if pixel[3] == 0 { [0; 4] } else { pixel }
}

fn combine_blended(
    dst: &mut loom_pixels::Canvas,
    area: &Area,
    src: &loom_pixels::Canvas,
    mode: u32,
    linear: bool,
) {
    macro_rules! dispatch {
        ($linear:expr, $($m:literal),*) => {
            if $linear {
                let linear_lut = &*LINEAR;
                let encode_tbl = &*ENCODE_BYTE;
                let straight_lut = &*STRAIGHT_LINEAR;
                match mode {
                    $($m => dst.combine_pixels(area, src, |a, b| {
                        blend_linear_mode::<$m>(a, b, linear_lut, encode_tbl, straight_lut)
                    }),)*
                    _ => dst.combine_pixels(area, src, |a, b| {
                        blend_linear_mode::<0>(a, b, linear_lut, encode_tbl, straight_lut)
                    }),
                }
            } else {
                match mode {
                    $($m => dst.combine_pixels(area, src, blend_srgb_mode::<$m>),)*
                    _ => dst.combine_pixels(area, src, blend_srgb_mode::<0>),
                }
            }
        };
    }
    dispatch!(linear, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19);
}

#[cfg(test)]
fn blend_pixel(mode: u32, linear: bool, below: [u8; 4], drawn: [u8; 4]) -> [u8; 4] {
    if drawn[3] == 0 {
        return below;
    }
    if linear {
        let linear_lut = &*LINEAR;
        if below[3] == 255 {
            let base = decode_opaque(below, linear_lut);
            let alpha = f32::from(drawn[3]) / 255.;
            let top = if drawn[3] == 255 {
                decode_opaque(drawn, linear_lut)
            } else {
                decode([0, 1, 2].map(|i| ((f32::from(drawn[i]) / 255.) / alpha).clamp(0., 1.)))
            };
            let low = if mode == 7 || mode == 16 { 0. } else { -1e6 };
            let out = mixed(mode, base, top, true).map(|v| v.clamp(low, 1.));
            let encode_tbl = &*ENCODE_BYTE;
            let rgb = each(|i| base[i] + (out[i] - base[i]) * alpha)
                .map(|v| encode_level(v.clamp(0., 1.), encode_tbl));
            return [rgb[0], rgb[1], rgb[2], 255];
        }
        if drawn[3] == 255 {
            let read = |pixel: [u8; 4]| pixel.map(|channel| f32::from(channel) / 255.);
            let below_f = read(below);
            let straight = [0., 0., 0., 1.];
            let top = over_with_top(mode, true, below_f, straight, 1., Some(decode_opaque(drawn, linear_lut)));
            let pixel = std::array::from_fn::<f32, 4, _>(|i| top[i] + below_f[i] * (1. - top[3])).map(level);
            return if pixel[3] == 0 { [0; 4] } else { pixel };
        }
    }
    let read = |pixel: [u8; 4]| pixel.map(|channel| f32::from(channel) / 255.);
    let pixel = mix(mode, linear, read(below), read(drawn), 1.).map(level);
    if pixel[3] == 0 { [0; 4] } else { pixel }
}

impl Painter<'_> {
    /// `Layer::Blend`: the children are drawn on a clear layer and mixed into
    /// the picture, inside the clip.
    pub(super) fn blended(
        &self,
        image: &mut PictureLayer,
        mode: u32,
        linear: bool,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let area = image.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let part = clip.intersect(whole);
        if children.is_empty() || !part.positive() {
            return self.draw(image, children, Edges::default());
        }
        let Some((mut layer, _)) = self.isolated_bounded(image, children, 0)? else {
            return Ok(());
        };
        let used = layer.used();
        let cols_start = (part.left as i64).max(used.columns.start);
        let cols_end = (part.right as i64).min(used.columns.end);
        let rows_start = (part.top as i64).max(used.rows.start);
        let rows_end = (part.bottom as i64).min(used.rows.end);
        if cols_start >= cols_end || rows_start >= rows_end {
            return Ok(());
        }
        let replaced = Area {
            columns: cols_start..cols_end,
            rows: rows_start..rows_end,
        };
        combine_blended(image.ink().canvas_mut(), &replaced, layer.ink().canvas(), mode, linear);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, geometry::Affine};
    use loom_pixels::Image;

    #[test]
    fn combining_blended_pixels_matches_the_old_intermediate_image() {
        const W: usize = 65;
        const H: usize = 31;
        let frame = Frame { x: -7., y: 11., width: W as f64, height: H as f64 };
        let mut state = 0x97f13bade0360e88u64;
        let mut produce = || {
            (0..W * H).flat_map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                let bytes = state.to_le_bytes();
                let alpha = bytes[3];
                [0, 0, 0, alpha]
            }).collect::<Vec<_>>()
        };
        let mut under = produce();
        let mut above = produce();
        for (i, pixel) in under.chunks_exact_mut(4).chain(above.chunks_exact_mut(4)).enumerate() {
            pixel[0] = ((i * 13) % (usize::from(pixel[3]) + 1)) as u8;
            pixel[1] = ((i * 29) % (usize::from(pixel[3]) + 1)) as u8;
            pixel[2] = ((i * 41) % (usize::from(pixel[3]) + 1)) as u8;
        }
        let area = Area { columns: -5..51, rows: 13..39 };
        for mode in 1..=19 {
            for linear in [false, true] {
                let mut base = PictureLayer::covering(frame).unwrap();
                let mut source = base.empty();
                assert!(base.ink().canvas_mut().replace_bytes(&under));
                assert!(source.ink().canvas_mut().replace_bytes(&above));
                let mut before = under.clone();
                for y in area.rows.clone() {
                    for x in area.columns.clone() {
                        let at = ((y - 11) as usize * W + (x + 7) as usize) * 4;
                        let read = |bytes: &[u8]| -> [f32;4] { std::array::from_fn(|i| f32::from(bytes[i]) / 255.) };
                        let result = mix(mode, linear, read(&before[at..at + 4]), read(&above[at..at + 4]), 1.);
                        for i in 0..4 { before[at + i] = level(result[i]); }
                    }
                }
                let mut made = base.empty();
                made.draw_pixels(Image::new(&before, W, H, W * 4).unwrap(), frame, Affine::IDENTITY, true, None, None).unwrap();
                let mut expected = base.clone();
                expected.ink().canvas_mut().replace(&area, made.ink().canvas());
                combine_blended(base.ink().canvas_mut(), &area, source.ink().canvas(), mode, linear);
                assert_eq!(base.bgra(), expected.bgra(), "mode {mode}, linear {linear}");
            }
        }
    }

    #[test]
    fn linear_blend_lut_matches_reference_across_modes_and_edges() {
        let table = &*ENCODE_BYTE;
        for &v in &[
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            0.,
            -0.,
            f32::MIN_POSITIVE,
            1e-40,
            -1.,
            2.,
            ENCODE_THRESHOLD,
            ENCODE_THRESHOLD.next_down(),
            ENCODE_THRESHOLD.next_up(),
            1.0_f32.next_down(),
            1.,
            1.0_f32.next_up(),
        ] {
            assert_eq!(encode_level(v, table), level(encode_value(v)), "value {v}");
        }
        for i in 0..=4096 {
            let v = i as f32 / 4096.;
            assert_eq!(encode_level(v, table), level(encode_value(v)), "sample {v}");
        }
        let samples: [[u8; 4]; 8] = [
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [1, 128, 254, 255],
            [10, 80, 200, 255],
            [0, 0, 0, 0],
            [10, 40, 80, 128],
            [120, 60, 30, 200],
            [1, 0, 1, 1],
        ];
        for mode in 1..=19 {
            for &below in &samples {
                for &drawn in &samples {
                    let actual = blend_pixel(mode, true, below, drawn);
                    let expected = if drawn[3] == 0 {
                        below
                    } else {
                        let read = |p: [u8; 4]| p.map(|c| f32::from(c) / 255.);
                        let px = mix(mode, true, read(below), read(drawn), 1.).map(level);
                        if px[3] == 0 { [0; 4] } else { px }
                    };
                    assert_eq!(actual, expected, "mode {mode} below {below:?} drawn {drawn:?}");
                }
            }
        }
    }

    #[test]
    fn fast_blend_matches_reference_exhaustively() {
        for a in 1u8..=255 {
            for c in 0u8..=255 {
                let da = a;
                let drawn = [c, c, c, da];
                let expected_srgb = blend_pixel(1, false, [0, 0, 0, 0], drawn);
                let actual_srgb = blend_srgb_mode::<1>([0, 0, 0, 0], drawn);
                assert_eq!(actual_srgb, expected_srgb, "srgb ba=0 c={c} a={a}");
                let expected_lin = blend_pixel(1, true, [0, 0, 0, 0], drawn);
                let actual_lin = blend_linear_mode::<1>([0, 0, 0, 0], drawn, &LINEAR, &ENCODE_BYTE, &STRAIGHT_LINEAR);
                assert_eq!(actual_lin, expected_lin, "lin ba=0 c={c} a={a}");
            }
        }
        for b in 0u8..=255 {
            for s in 0u8..=255 {
                let below = [b, b, b, 255];
                let drawn = [s, s, s, 255];
                macro_rules! check {
                    ($($m:literal),*) => {
                        $(
                            assert_eq!(
                                blend_srgb_mode::<$m>(below, drawn),
                                blend_pixel($m, false, below, drawn),
                                "mode {} b={b} s={s}", $m
                            );
                        )*
                    };
                }
                check!(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19);
            }
        }
        for a in 1u8..=255 {
            for c in 0u8..=255 {
                let below = [25, 100, 200, 255];
                let drawn = [c, c / 2, c.min(a), a];
                let actual = blend_linear_mode::<1>(below, drawn, &LINEAR, &ENCODE_BYTE, &STRAIGHT_LINEAR);
                let expected = blend_pixel(1, true, below, drawn);
                assert_eq!(actual, expected, "lin semi c={c} a={a}");
            }
        }
        let dirty_below = [10, 80, 200, 0];
        for drawn in [[0, 0, 0, 0], [30, 60, 90, 128], [200, 100, 50, 128], [10, 80, 200, 255]] {
            assert_eq!(
                blend_srgb_mode::<1>(dirty_below, drawn),
                blend_pixel(1, false, dirty_below, drawn),
                "dirty below srgb drawn={drawn:?}"
            );
            assert_eq!(
                blend_linear_mode::<1>(dirty_below, drawn, &LINEAR, &ENCODE_BYTE, &STRAIGHT_LINEAR),
                blend_pixel(1, true, dirty_below, drawn),
                "dirty below lin drawn={drawn:?}"
            );
        }
    }
}
