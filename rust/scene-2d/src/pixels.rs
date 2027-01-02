use crate::{CHUNK, Layout, contains};
use loom_game::{FLIP_DIAGONAL, FLIP_HORIZONTAL, FLIP_VERTICAL, Frame, TileLayer, Tilemap};
use std::collections::BTreeSet;

pub const MAX_IMAGE_SIDE: i64 = 16_384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

fn dimensions([w, h]: [i64; 2]) -> Option<(usize, usize)> {
    let valid = 1..=MAX_IMAGE_SIDE;
    (valid.contains(&w) && valid.contains(&h)).then_some((w as usize, h as usize))
}

fn texels_iter(start: i64, length: i64, count: usize) -> impl Iterator<Item = i64> {
    (0..count).map(move |i| start + (2 * i as i64 + 1) * length / (2 * count as i64))
}

fn texels(start: i64, length: i64, count: usize) -> Vec<i64> {
    texels_iter(start, length, count).collect()
}

impl Pixels {
    pub fn new(size: [i64; 2], bytes: Vec<u8>) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        (bytes.len() == width * height * 4).then_some(Self {
            width,
            height,
            bytes,
        })
    }
    pub fn copy(size: [i64; 2], bytes: &[u8]) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        if bytes.len() != width * height * 4 {
            return None;
        }
        Self::new(size, bytes.to_vec())
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    pub fn size(&self) -> [i64; 2] {
        [self.width as i64, self.height as i64]
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn valid(&self, r: Frame) -> bool {
        contains(r, self.width as i64, self.height as i64)
    }
    pub fn scaled(&self, part: Frame, size: [i64; 2], flip: bool) -> Option<Self> {
        if !self.valid(part) {
            return None;
        }
        let (width, height) = dimensions(size)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(width * height * 4).ok()?;
        bytes.resize(width * height * 4, 0);
        self.draw_sprite(part, size, flip, &mut bytes)?;
        Some(Self {
            width,
            height,
            bytes,
        })
    }

    pub fn draw_sprite(&self, part: Frame, size: [i64; 2], flip: bool, bytes: &mut [u8]) -> Option<()> {
        let (width, height) = dimensions(size)?;
        if !self.valid(part) || bytes.len() != width * height * 4 {
            return None;
        }
        let copy_rows = width as i64 == part.width && !flip;
        let columns = (!copy_rows).then(|| {
            let mut columns = texels(part.x, part.width, width);
            if flip {
                for column in &mut columns {
                    *column = part.x + part.width - 1 - (*column - part.x);
                }
            }
            columns
        });
        let pixels = bytes.as_chunks_mut::<4>().0;
        let source = self.bytes.as_chunks::<4>().0;
        let mut last = -1;
        for (y, line) in texels_iter(part.y, part.height, height).enumerate() {
            let start = y * width;
            if last == line {
                pixels.copy_within(start - width..start, start);
                continue;
            }
            let base = line as usize * self.width;
            let row = &mut pixels[start..start + width];
            if let Some(columns) = &columns {
                for (dest, &x) in row.iter_mut().zip(columns) {
                    *dest = source[base + x as usize];
                }
            } else {
                let from = base + part.x as usize;
                row.copy_from_slice(&source[from..from + width]);
            }
            last = line;
        }
        Some(())
    }
}

const LO_MASK: u64 = 0x0000_00ff_0000_00ff;
const HI_MASK: u64 = 0x0000_ffff_0000_ffff;
const ONES: u64 = 0x0000_0001_0000_0001;
const BIAS: u64 = 0x0000_80ff_0000_80ff;
const BIAS_255: u64 = 0x0000_0080_0000_0080;

#[inline(always)]
fn clamp_pair(q: u64) -> u64 {
    let over = (q >> 8) & ONES;
    (q | (over * 255)) & LO_MASK
}

#[inline(always)]
fn div_65025_pair(t: u64) -> u64 {
    let q0 = (t >> 16) & HI_MASK;
    let q1 = ((t + (q0 << 9) - q0) >> 16) & HI_MASK;
    let q2 = ((t + (q1 << 9) - q1) >> 16) & HI_MASK;
    clamp_pair(q2)
}

#[inline(always)]
fn div_255_pair(t: u64) -> u64 {
    let q = (t + ((t >> 8) & HI_MASK)) >> 8;
    clamp_pair(q)
}

#[inline(always)]
fn blend_pixel<const FULL_ALPHA: bool>(
    pixel: &mut [u8; 4],
    color: [u8; 4],
    alpha: u32,
    scale: u32,
) -> u32 {
    let sa = u32::from(color[3]);
    if sa == 0 {
        return 0;
    }
    if FULL_ALPHA && sa == 255 {
        *pixel = color;
        return 255;
    }
    let p = *pixel;
    let s_rb = u64::from(color[0]) | (u64::from(color[2]) << 32);
    let d_rb = u64::from(p[0]) | (u64::from(p[2]) << 32);
    let s_ga = u64::from(color[1]) | (u64::from(color[3]) << 32);
    let d_ga = u64::from(p[1]) | (u64::from(p[3]) << 32);
    let (rb, ga) = if FULL_ALPHA {
        let inv = u64::from(255 - sa);
        (
            div_255_pair(s_rb * 255 + d_rb * inv + BIAS_255),
            div_255_pair(s_ga * 255 + d_ga * inv + BIAS_255),
        )
    } else {
        let s64 = u64::from(scale);
        let b64 = u64::from(65025 - sa * alpha);
        (
            div_65025_pair(s_rb * s64 + d_rb * b64 + BIAS),
            div_65025_pair(s_ga * s64 + d_ga * b64 + BIAS),
        )
    };
    *pixel = [rb as u8, ga as u8, (rb >> 32) as u8, (ga >> 32) as u8];
    sa
}

#[inline(always)]
fn all_opaque(bytes: &[u8]) -> bool {
    let (quads, rest) = bytes.as_chunks::<16>();
    quads.iter().all(|q| (q[3] & q[7] & q[11] & q[15]) == 255)
        && rest.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

struct Sheet {
    x: Vec<i64>,
    y: Vec<i64>,
    image: Pixels,
    empty: bool,
    native: bool,
    native_y: bool,
    origin: [i64; 2],
}

impl Sheet {
    fn new(part: Frame, size: [i64; 2]) -> Option<Self> {
        let (width, height) = dimensions(size)?;
        dimensions([part.width, part.height])?;
        part.x.checked_add(part.width)?;
        part.y.checked_add(part.height)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(width * height * 4).ok()?;
        bytes.resize(width * height * 4, 0);
        Some(Self {
            x: texels(part.x, part.width, width),
            y: texels(part.y, part.height, height),
            image: Pixels {
                width,
                height,
                bytes,
            },
            empty: true,
            native: part.width == size[0],
            native_y: part.height == size[1],
            origin: [part.x, part.y],
        })
    }
    fn draw(&mut self, atlas: &Pixels, r: Frame, x: i64, y: i64, flags: u32, opacity: f32) {
        let alpha = (opacity * 255.0).round() as u8 as u32;
        if alpha == 0 || !atlas.valid(r) {
            return;
        }
        if alpha == 255 {
            self.draw_inner::<true>(atlas, r, x, y, flags, 255);
        } else {
            self.draw_inner::<false>(atlas, r, x, y, flags, alpha);
        }
    }
    fn draw_inner<const FULL_ALPHA: bool>(
        &mut self,
        atlas: &Pixels,
        r: Frame,
        x: i64,
        y: i64,
        flags: u32,
        alpha: u32,
    ) {
        let turned = flags & FLIP_DIAGONAL != 0;
        let mirror = flags & FLIP_HORIZONTAL != 0;
        let invert = flags & FLIP_VERTICAL != 0;
        let (w, h) = if turned {
            (r.height, r.width)
        } else {
            (r.width, r.height)
        };
        let left = x + (r.width - w) / 2;
        let top = y + (r.height - h) / 2;
        let cols = if self.native {
            let max_x = self.image.width as i64;
            left.saturating_sub(self.origin[0]).clamp(0, max_x) as usize
                ..left.saturating_add(w).saturating_sub(self.origin[0]).clamp(0, max_x) as usize
        } else {
            self.x.partition_point(|&u| u < left)..self.x.partition_point(|&u| u < left + w)
        };
        if cols.is_empty() {
            return;
        }
        let rows = if self.native_y {
            let max_y = self.image.height as i64;
            top.saturating_sub(self.origin[1]).clamp(0, max_y) as usize
                ..top.saturating_add(h).saturating_sub(self.origin[1]).clamp(0, max_y) as usize
        } else {
            self.y.partition_point(|&v| v < top)..self.y.partition_point(|&v| v < top + h)
        };
        let scale = alpha * 255;
        let atlas_width = atlas.width;
        let atlas_pixels = atlas.bytes.as_chunks::<4>().0;
        let col_count = cols.len();
        let x_start = if self.native {
            self.origin[0] + cols.start as i64 - left
        } else {
            0
        };
        let mut any_drawn = 0u32;
        for row in rows {
            let v = if self.native_y {
                self.origin[1] + row as i64 - top
            } else {
                self.y[row] - top
            };
            let v = if invert { h - 1 - v } else { v };
            let start = (row * self.image.width + cols.start) * 4;
            let out = &mut self.image.bytes[start..start + col_count * 4];
            if self.native && !turned {
                let row_y = (r.y + v) as usize * atlas_width + r.x as usize;
                let src_start = if mirror {
                    row_y + (w - 1 - x_start - (col_count as i64 - 1)) as usize
                } else {
                    row_y + x_start as usize
                };
                if !mirror && FULL_ALPHA {
                    let input = &atlas.bytes[src_start * 4..(src_start + col_count) * 4];
                    if all_opaque(input) {
                        out.copy_from_slice(input);
                        any_drawn |= 1;
                        continue;
                    }
                }
                let src_px = &atlas_pixels[src_start..src_start + col_count];
                let out_px = out.as_chunks_mut::<4>().0;
                if mirror {
                    for (pixel, &color) in out_px.iter_mut().zip(src_px.iter().rev()) {
                        any_drawn |= blend_pixel::<FULL_ALPHA>(pixel, color, alpha, scale);
                    }
                } else {
                    for (pixel, &color) in out_px.iter_mut().zip(src_px) {
                        any_drawn |= blend_pixel::<FULL_ALPHA>(pixel, color, alpha, scale);
                    }
                }
                continue;
            }
            let out_px = out.as_chunks_mut::<4>().0;
            if !turned {
                let row_base = (r.y + v) as usize * atlas_width + r.x as usize;
                for (&u, pixel) in self.x[cols.clone()].iter().zip(out_px) {
                    let u = u - left;
                    let dx = if mirror { w - 1 - u } else { u } as usize;
                    any_drawn |=
                        blend_pixel::<FULL_ALPHA>(pixel, atlas_pixels[row_base + dx], alpha, scale);
                }
            } else {
                let col_base = (r.x + v) as usize + r.y as usize * atlas_width;
                if self.native {
                    let mut idx = if mirror {
                        col_base + (w - 1 - x_start) as usize * atlas_width
                    } else {
                        col_base + x_start as usize * atlas_width
                    };
                    if mirror {
                        for pixel in out_px {
                            any_drawn |=
                                blend_pixel::<FULL_ALPHA>(pixel, atlas_pixels[idx], alpha, scale);
                            idx = idx.wrapping_sub(atlas_width);
                        }
                    } else {
                        for pixel in out_px {
                            any_drawn |=
                                blend_pixel::<FULL_ALPHA>(pixel, atlas_pixels[idx], alpha, scale);
                            idx += atlas_width;
                        }
                    }
                } else {
                    for (&u, pixel) in self.x[cols.clone()].iter().zip(out_px) {
                        let u = u - left;
                        let dy = if mirror { w - 1 - u } else { u } as usize;
                        any_drawn |= blend_pixel::<FULL_ALPHA>(
                            pixel,
                            atlas_pixels[col_base + dy * atlas_width],
                            alpha,
                            scale,
                        );
                    }
                }
            }
        }
        if any_drawn != 0 {
            self.empty = false;
        }
    }
}

pub(crate) fn overhang(map: &Tilemap) -> [i64; 2] {
    let side = map.tilesets.iter().map(|set| set.tile_width.max(set.tile_height)).max().unwrap_or(0);
    [map.tile_width, map.tile_height].map(|cell| {
        let cell = cell.max(1);
        (side.saturating_sub(cell).max(0).saturating_add(cell - 1) / cell).min(CHUNK)
    })
}

pub struct ChunkImage {
    sheet: Sheet,
    left: i64,
    top: i64,
}

fn chunk_size(map: &Tilemap) -> Option<[i64; 2]> {
    let size = [
        map.tile_width.checked_mul(CHUNK)?,
        map.tile_height.checked_mul(CHUNK)?,
    ];
    dimensions(size)?;
    Some(size)
}

impl ChunkImage {
    pub fn new(map: &Tilemap, index: usize, part: Frame, size: [i64; 2]) -> Option<Self> {
        chunk_size(map)?;
        dimensions(size)?;
        dimensions([part.width, part.height])?;
        let layout = Layout::new(map, [0.; 2], 1.)?;
        if index >= layout.columns() * layout.rows() {
            return None;
        }
        let size = if size[0] * size[1] >= 2 * part.width * part.height {
            [size[0].min(part.width), size[1].min(part.height)]
        } else {
            size
        };
        Some(Self {
            sheet: Sheet::new(part, size)?,
            left: (index % layout.columns()) as i64 * CHUNK,
            top: (index / layout.columns()) as i64 * CHUNK,
        })
    }

    pub fn layer<'a>(
        &mut self,
        map: &Tilemap,
        dimensions: [i64; 2],
        gids: &[u32],
        opacity: f32,
        atlas: impl Fn(usize) -> Option<&'a Pixels>,
    ) {
        let [w, h] = dimensions;
        let side = 1..=loom_game::MAX_SIDE as i64;
        if !side.contains(&w)
            || !side.contains(&h)
            || w * h != gids.len() as i64
            || gids.len() > loom_game::MAX_CELLS
        {
            return;
        }
        let (left, top) = (self.left, self.top);
        let [beside, around] = overhang(map);
        for y in (top - around).max(0)..(top + CHUNK + around).min(h) {
            for x in (left - beside).max(0)..(left + CHUNK + beside).min(w) {
                let gid = gids[(y * w + x) as usize];
                let Some((k, local)) = map.tileset(gid) else {
                    continue;
                };
                let Some(atlas) = atlas(k) else { continue };
                let r = map.tilesets[k].source_rect(local);
                if atlas.valid(r) {
                    self.sheet.draw(
                        atlas,
                        r,
                        (x - left) * map.tile_width,
                        (y - top + 1) * map.tile_height - r.height,
                        gid,
                        opacity,
                    );
                }
            }
        }
    }

    pub fn image(self) -> Option<Pixels> {
        (!self.sheet.empty).then_some(self.sheet.image)
    }
}

pub struct Picture<'a> {
    pub map: &'a Tilemap,
    pub draw: Option<&'a BTreeSet<String>>,
    pub atlases: &'a [Option<Pixels>],
}

impl Picture<'_> {
    pub fn chunk_size(&self) -> Option<[i64; 2]> {
        chunk_size(self.map)
    }
    pub fn shows(&self, layer: &TileLayer) -> bool {
        layer.visible
            && layer.has_valid_extent()
            && self.draw.is_none_or(|d| d.contains(&layer.name) || d.iter().any(|n| loom_strings::equal(n, &layer.name)))
    }
    pub fn drawn(&self, index: usize, part: Frame, size: [i64; 2]) -> Option<Pixels> {
        let m = self.map;
        let mut sheet = ChunkImage::new(m, index, part, size)?;
        for layer in &m.layers {
            if !self.shows(layer) {
                continue;
            }
            sheet.layer(
                m,
                [layer.width, layer.height],
                &layer.gids,
                layer.opacity,
                |k| self.atlases.get(k)?.as_ref(),
            );
        }
        sheet.image()
    }
    pub fn pixels(&self, index: usize, part: Frame, size: [i64; 2]) -> Option<Pixels> {
        let image = self.drawn(index, part, size)?;
        if image.size() == size {
            return Some(image);
        }
        image.scaled(
            Frame {
                x: 0,
                y: 0,
                width: image.width as i64,
                height: image.height as i64,
            },
            size,
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(pixel: [u8; 4], color: [u8; 4], alpha: u32) -> [u8; 4] {
        let below = 65025 - u32::from(color[3]) * alpha;
        if below == 65025 {
            return pixel;
        }
        if below == 0 {
            return color;
        }
        let mut out = pixel;
        for (to, &from) in out.iter_mut().zip(&color) {
            *to = ((u32::from(from) * alpha * 255 + u32::from(*to) * below + 32512) / 65025)
                .min(255) as u8;
        }
        out
    }

    #[test]
    fn swar_dividers_match_exact_integer_division() {
        for k in 1..=511u32 {
            for n in [k * 65025 - 1, k * 65025] {
                if n > 33_195_262 {
                    continue;
                }
                let expected = (n / 65025).min(255) as u8;
                let pair = div_65025_pair(u64::from(n) + 511 | ((u64::from(n) + 511) << 32));
                assert_eq!(pair as u8, expected, "low {n}");
                assert_eq!((pair >> 32) as u8, expected, "high {n}");
            }
        }
        let max_n = 33_195_262u32;
        let pair = div_65025_pair(511u64 | ((u64::from(max_n) + 511) << 32));
        assert_eq!(pair as u8, 0);
        assert_eq!((pair >> 32) as u8, 255);
        for x in 0..=2 * 65025u32 {
            let expected = ((255 * x + 32512) / 65025).min(255) as u8;
            let t = u64::from(x) + 128;
            let pair = div_255_pair(t | (t << 32));
            assert_eq!(pair as u8, expected, "255 low {x}");
            assert_eq!((pair >> 32) as u8, expected, "255 high {x}");
        }
    }

    #[test]
    fn swar_blend_matches_reference_across_edge_values() {
        let vals = [0u8, 1, 127, 128, 254, 255];
        for &alpha in &[1u32, 2, 127, 128, 254, 255] {
            let scale = alpha * 255;
            for &sa in &vals {
                for &da in &vals {
                    for &sr in &vals {
                        for &dr in &[0u8, 1, 128, 255] {
                            let src = [sr, 255 - sr, sa, sa];
                            let dst = [dr, 255 - dr, da, da];
                            let mut got = dst;
                            let drawn = if alpha == 255 {
                                blend_pixel::<true>(&mut got, src, alpha, scale)
                            } else {
                                blend_pixel::<false>(&mut got, src, alpha, scale)
                            };
                            assert_eq!(drawn, u32::from(sa));
                            assert_eq!(got, reference(dst, src, alpha), "{alpha} {src:?} {dst:?}");
                        }
                    }
                }
            }
        }
    }
}
