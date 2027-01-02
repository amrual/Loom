use super::{PaintError, Painter, corners};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    glass::{Frost, frost_step},
    list::{BoxShape, Error, Glass, Quad},
    picture_layer::{CornerClip, PictureLayer},
};
use loom_pixels::{
    Area, Image, bytes, bytes_into, convolve, kernel, polygon_coverage, share, workers,
};

impl Painter<'_> {
    pub(super) fn glass(
        &self,
        image: &mut PictureLayer,
        glass: Glass,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if self.effects && glass.program.count > 0 {
            let bytes = glass.program.slice(self.list.programs).ok_or(Error::Index)?;
            if self.lens(image, bytes, clip)? {
                return Ok(());
            }
        }
        if let Some(shadow) = glass.shadow() {
            self.box_shadow(image, shadow, clip)?;
        }
        if self.effects
            && let Some(frost) = glass.frost
            && self.frost(image, glass.panel.shape, frost, clip)?
        {
            if glass.panel.border > 0. && glass.panel.border_color & 255 != 0 {
                self.quad(image, Quad { color: 0, ..glass.panel }, clip)?;
            }
            return Ok(());
        }
        self.quad(image, glass.panel, clip)
    }

    pub(super) fn screen(&self) -> Option<Edges> {
        let mut behind = self.behind?;
        let mut place = behind.place;
        while let Some(parent) = behind.parent {
            place = place.then(parent.place);
            behind = parent;
        }
        let whole = edges(behind.layer.area()).points(1.);
        let seen = Edges::frame(place.inverse()?.bounds(whole));
        Some(Edges {
            left: seen.left.round(),
            top: seen.top.round(),
            right: seen.right.round(),
            bottom: seen.bottom.round(),
        })
    }

    pub(super) fn below(&self, image: &PictureLayer, box_rect: Edges) -> Result<Option<PictureLayer>, PaintError> {
        let mut chain = Vec::new();
        let mut to_ancestor = Affine::IDENTITY;
        let mut cursor = self.behind;
        while let Some(behind) = cursor {
            to_ancestor = to_ancestor.then(behind.place);
            if !to_ancestor.straight() || to_ancestor.inverse().is_none() {
                return Ok(None);
            }
            chain.push((behind.layer, to_ancestor));
            cursor = behind.parent;
        }
        let mut merged = PictureLayer::covering(box_rect.points(1.))?;
        for (layer, place) in chain.into_iter().rev() {
            if place == Affine::IDENTITY {
                merged.composite(layer, 1.)?;
                continue;
            }
            let Some(inverse) = place.inverse() else {
                return Ok(None);
            };
            let area = layer.area();
            let width = (area.columns.end - area.columns.start) as usize;
            let height = (area.rows.end - area.rows.start) as usize;
            let source = Image::new(layer.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
            let frame = Frame {
                x: area.columns.start as f64,
                y: area.rows.start as f64,
                width: width as f64,
                height: height as f64,
            };
            let nearest = place.a == 1.
                && place.d == 1.
                && place.tx.fract() == 0.
                && place.ty.fract() == 0.;
            merged.draw_pixels(source, frame, inverse, nearest, None, None)?;
        }
        merged.composite(image, 1.)?;
        Ok(Some(merged))
    }

    pub(super) fn frost(
        &self,
        image: &mut PictureLayer,
        shape: BoxShape,
        frost: Frost,
        clip: Edges,
    ) -> Result<bool, PaintError> {
        if self.flat_frost {
            return Ok(false);
        }
        let shape = self.shape(shape)?;
        let mut box_rect = shape.rect.intersect(edges(image.area()));
        if let Some(screen) = self.screen() {
            box_rect = box_rect.intersect(screen);
        }
        let part = clip.intersect(box_rect);
        if !part.positive() {
            return Ok(true);
        }
        let part_rect = Edges {
            left: part.left.floor(),
            top: part.top.floor(),
            right: part.right.ceil(),
            bottom: part.bottom.ceil(),
        };
        let left = box_rect.left as i64;
        let top = box_rect.top as i64;
        let width = (box_rect.right as i64 - left) as usize;
        let height = (box_rect.bottom as i64 - top) as usize;
        let sigma = (frost.blur * self.scale).min(400.) as f32;
        let edge = (frost.edge * self.scale) as f32;
        let step = frost_step(if edge == 0. { sigma } else { sigma / 2. }) as usize;
        let sw = width.div_ceil(step).max(1);
        let sh = height.div_ceil(step).max(1);
        let lx0 = ((part_rect.left as i64 - left).max(0) as usize).min(width);
        let lx1 = ((part_rect.right as i64 - left).max(0) as usize).min(width);
        let ly0 = ((part_rect.top as i64 - top).max(0) as usize).min(height);
        let ly1 = ((part_rect.bottom as i64 - top).max(0) as usize).min(height);
        if lx0 >= lx1 || ly0 >= ly1 {
            return Ok(true);
        }
        let (vis_sx0, vis_sx1, vis_sy0, vis_sy1) = if step == 1 {
            (lx0, lx1.min(sw), ly0, ly1.min(sh))
        } else {
            (
                (lx0 / step).saturating_sub(1),
                (lx1.div_ceil(step) + 1).min(sw),
                (ly0 / step).saturating_sub(1),
                (ly1.div_ceil(step) + 1).min(sh),
            )
        };
        let (kx, ky, reach_x, reach_y) = if sigma > 0. {
            if edge == 0. {
                let side_x = ((sw * step) as f64).max(1.0) as f32;
                let side_y = ((sh * step) as f64).max(1.0) as f32;
                let sx = sigma * sw as f32 / side_x;
                let sy = sigma * sh as f32 / side_y;
                if sx.max(sy) > 0.01 {
                    let kx = kernel(sx);
                    let ky = if sy == sx { kx.clone() } else { kernel(sy) };
                    let rx = kx.len() / 2;
                    let ry = ky.len() / 2;
                    (kx, ky, rx, ry)
                } else {
                    (Vec::new(), Vec::new(), 0, 0)
                }
            } else {
                let r = ((sigma / step as f32).max(0.01) * 3.).ceil() as usize;
                (Vec::new(), Vec::new(), r, r)
            }
        } else {
            (Vec::new(), Vec::new(), 0, 0)
        };
        let crop_sx0 = vis_sx0.saturating_sub(reach_x);
        let crop_sx1 = (vis_sx1 + reach_x).min(sw);
        let crop_sy0 = vis_sy0.saturating_sub(reach_y);
        let crop_sy1 = (vis_sy1 + reach_y).min(sh);
        let crop_sw = crop_sx1 - crop_sx0;
        let crop_sh = crop_sy1 - crop_sy0;
        let sample_rect = Edges {
            left: (left + (crop_sx0 * step) as i64) as f64,
            top: (top + (crop_sy0 * step) as i64) as f64,
            right: (left + (crop_sx1 * step).min(width) as i64) as f64,
            bottom: (top + (crop_sy1 * step).min(height) as i64) as f64,
        };
        let merged;
        let backdrop = if self.behind.is_some() {
            let Some(layer) = self.below(image, sample_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra().as_chunks::<4>().0;
        let mut pixels = vec![0.0f32; crop_sw * crop_sh * 4];
        let base_y = top - src_area.rows.start;
        let base_x = left - src_area.columns.start;
        let inv = 1. / ((step * step) as f32 * 255.);
        let ds_workers = workers((crop_sw * crop_sh * step * step) / 4, crop_sh);
        let ds_rows = crop_sh.div_ceil(ds_workers);
        let full_sx_end = (width / step).min(crop_sx1);
        let full_sy_end = (height / step).min(crop_sy1);
        share(
            pixels.chunks_mut(ds_rows * crop_sw * 4).enumerate(),
            ds_workers,
            |(chunk_idx, out_chunk)| {
                let sy_base = crop_sy0 + chunk_idx * ds_rows;
                let row_count = out_chunk.len() / (crop_sw * 4);
                if step == 1 {
                    for local_y in 0..row_count {
                        let sy = sy_base + local_y;
                        let src_row = (base_y + sy as i64) as usize * stride
                            + (base_x + crop_sx0 as i64) as usize;
                        let dst_row =
                            &mut out_chunk[local_y * crop_sw * 4..(local_y + 1) * crop_sw * 4];
                        for (dst_px, &p) in dst_row
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .zip(&src[src_row..src_row + crop_sw])
                        {
                            *dst_px = [
                                f32::from(p[0]) * inv,
                                f32::from(p[1]) * inv,
                                f32::from(p[2]) * inv,
                                f32::from(p[3]) * inv,
                            ];
                        }
                    }
                } else {
                    let full_local_x = full_sx_end.saturating_sub(crop_sx0);
                    let mut band = Vec::new();
                    let mut acc = Vec::new();
                    for local_y in 0..row_count {
                        let sy = sy_base + local_y;
                        let y0 = sy * step;
                        let dst_row =
                            &mut out_chunk[local_y * crop_sw * 4..(local_y + 1) * crop_sw * 4];
                        let dst_pxs = dst_row.as_chunks_mut::<4>().0;
                        if sy < full_sy_end {
                            if full_local_x > 0 {
                                let row_base = (base_y + y0 as i64) as usize;
                                let col_base = (base_x + (crop_sx0 * step) as i64) as usize;
                                downsample_interior(
                                    &mut dst_pxs[..full_local_x],
                                    src,
                                    stride,
                                    row_base,
                                    col_base,
                                    step,
                                    inv,
                                    &mut band,
                                    &mut acc,
                                );
                            }
                            for (offset, dst_px) in dst_pxs[full_local_x..].iter_mut().enumerate() {
                                let x0 = (crop_sx0 + full_local_x + offset) * step;
                                let mut sum = [0u32; 4];
                                for dy in 0..step {
                                    let row = (base_y + (y0 + dy) as i64) as usize * stride;
                                    for dx in 0..step {
                                        let p = src[row + (base_x + (x0 + dx).min(width - 1) as i64) as usize];
                                        sum[0] += u32::from(p[0]);
                                        sum[1] += u32::from(p[1]);
                                        sum[2] += u32::from(p[2]);
                                        sum[3] += u32::from(p[3]);
                                    }
                                }
                                *dst_px = [
                                    sum[0] as f32 * inv,
                                    sum[1] as f32 * inv,
                                    sum[2] as f32 * inv,
                                    sum[3] as f32 * inv,
                                ];
                            }
                        } else {
                            for (local_x, dst_px) in dst_pxs.iter_mut().enumerate() {
                                let x0 = (crop_sx0 + local_x) * step;
                                let mut sum = [0u32; 4];
                                for dy in 0..step {
                                    let row = (base_y + (y0 + dy).min(height - 1) as i64) as usize * stride;
                                    for dx in 0..step {
                                        let p = src[row + (base_x + (x0 + dx).min(width - 1) as i64) as usize];
                                        sum[0] += u32::from(p[0]);
                                        sum[1] += u32::from(p[1]);
                                        sum[2] += u32::from(p[2]);
                                        sum[3] += u32::from(p[3]);
                                    }
                                }
                                *dst_px = [
                                    sum[0] as f32 * inv,
                                    sum[1] as f32 * inv,
                                    sum[2] as f32 * inv,
                                    sum[3] as f32 * inv,
                                ];
                            }
                        }
                    }
                }
            },
        );
        let first = (box_rect.top - shape.rect.top) as f32;
        let whole = (shape.rect.bottom - shape.rect.top) as f32;
        let level_at = |sy: usize| {
            crate::glass::fade_level(edge, first + (sy as f32 + 0.5) * step as f32, whole)
        };
        if sigma > 0. {
            if edge == 0. {
                if !kx.is_empty()
                    && (!convolve(&mut pixels, crop_sw, crop_sh, true, &kx, true)
                        || !convolve(&mut pixels, crop_sw, crop_sh, false, &ky, true))
                {
                    return Err(Error::Geometry.into());
                }
            } else {
                blur_progressive(&mut pixels, crop_sw, crop_sh, sigma / step as f32, |sy| {
                    level_at(crop_sy0 + sy)
                });
            }
        }
        let [or, og, ob, oa] = frost.tone.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [dr, dg, db, da] = frost.darken.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [tr, tg, tb, ta] = frost.tint.to_be_bytes().map(|v| f32::from(v) / 255.);
        let sat = frost.saturation as f32;
        let bright = frost.brightness as f32;
        let vis_sw = vis_sx1 - vis_sx0;
        let vis_sh = vis_sy1 - vis_sy0;
        let rel_x0 = vis_sx0 - crop_sx0;
        let rel_y0 = vis_sy0 - crop_sy0;
        let shade_row = |sy: usize, row: &mut [f32]| {
            let level = level_at(sy);
            let shown = level.max((sigma / step as f32 * level).min(1.));
            for pixel in row.as_chunks_mut::<4>().0 {
                let denom = pixel[3].max(1e-6);
                let [b, g, r] = [pixel[0] / denom, pixel[1] / denom, pixel[2] / denom];
                let alpha = pixel[3] * shown;
                let gray = r * 0.2126 + g * 0.7152 + b * 0.0722;
                let shade = |c: f32, o: f32, d: f32, t: f32| {
                    let v = (gray + (c - gray) * sat + bright).clamp(0., 1.);
                    let v = v + (o - v) * oa;
                    let v = v + (v.min(d) - v) * da;
                    (c + (v + (t - v) * ta - c) * level) * alpha
                };
                *pixel = [
                    shade(b, ob, db, tb),
                    shade(g, og, dg, tg),
                    shade(r, or, dr, tr),
                    alpha,
                ];
            }
        };
        let shaded = if vis_sw == crop_sw && vis_sh == crop_sh {
            let w = workers(crop_sw * crop_sh * 8, crop_sh);
            let per = crop_sh.div_ceil(w);
            share(pixels.chunks_mut(per * crop_sw * 4).enumerate(), w, |(ci, chunk)| {
                let y_start = crop_sy0 + ci * per;
                for (local_y, row) in chunk.chunks_exact_mut(crop_sw * 4).enumerate() {
                    shade_row(y_start + local_y, row);
                }
            });
            bytes(&pixels)
        } else {
            let mut out = vec![0u8; vis_sw * vis_sh * 4];
            let w = workers(vis_sw * vis_sh * 8, vis_sh);
            let per = vis_sh.div_ceil(w);
            let vis_pixels = &mut pixels[rel_y0 * crop_sw * 4..(rel_y0 + vis_sh) * crop_sw * 4];
            share(
                vis_pixels
                    .chunks_mut(per * crop_sw * 4)
                    .zip(out.chunks_mut(per * vis_sw * 4))
                    .enumerate(),
                w,
                |(ci, (in_chunk, out_chunk))| {
                    let y_start = vis_sy0 + ci * per;
                    for (local_y, (in_row, out_row)) in in_chunk
                        .chunks_exact_mut(crop_sw * 4)
                        .zip(out_chunk.chunks_exact_mut(vis_sw * 4))
                        .enumerate()
                    {
                        let slice = &mut in_row[rel_x0 * 4..(rel_x0 + vis_sw) * 4];
                        shade_row(y_start + local_y, slice);
                        bytes_into(slice, out_row);
                    }
                },
            );
            out
        };
        let [tl, tr, br, bl] = shape.radii;
        let radii = [tl, tr, bl, br];
        let no_radii = radii == [0.; 4];
        let integral_part = part == part_rect;
        let all_opaque = no_radii
            && integral_part
            && shaded.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        if all_opaque {
            let pw = (part_rect.right as i64 - part_rect.left as i64) as usize;
            let ph = (part_rect.bottom as i64 - part_rect.top as i64) as usize;
            if step == 1 && vis_sw == pw && vis_sh == ph {
                let area = Area {
                    columns: part_rect.left as i64..part_rect.right as i64,
                    rows: part_rect.top as i64..part_rect.bottom as i64,
                };
                image.ink().canvas_mut().replace_rect(&area, &shaded, vis_sw);
                return Ok(true);
            }
            let source = Image::new(&shaded, vis_sw, vis_sh, vis_sw * 4).ok_or(Error::Geometry)?;
            let draw_frame = Frame {
                x: box_rect.left + (vis_sx0 * step) as f64,
                y: box_rect.top + (vis_sy0 * step) as f64,
                width: (vis_sw * step) as f64,
                height: (vis_sh * step) as f64,
            };
            let direct_clip = (draw_frame.x < part_rect.left
                || draw_frame.y < part_rect.top
                || draw_frame.x + draw_frame.width > part_rect.right
                || draw_frame.y + draw_frame.height > part_rect.bottom)
                .then_some(CornerClip {
                    frame: part_rect.points(1.),
                    radius: 0.,
                    corners: [false; 4],
                    smooth: false,
                });
            image.draw_pixels(source, draw_frame, Affine::IDENTITY, step == 1, None, direct_clip)?;
            return Ok(true);
        }
        let mut layer = PictureLayer::covering(part_rect.points(1.))?;
        if step == 1 && vis_sw == (part_rect.right as i64 - part_rect.left as i64) as usize && vis_sh == (part_rect.bottom as i64 - part_rect.top as i64) as usize {
            layer.ink().canvas_mut().replace_bytes(&shaded);
        } else {
            let source = Image::new(&shaded, vis_sw, vis_sh, vis_sw * 4).ok_or(Error::Geometry)?;
            let draw_frame = Frame {
                x: box_rect.left + (vis_sx0 * step) as f64,
                y: box_rect.top + (vis_sy0 * step) as f64,
                width: (vis_sw * step) as f64,
                height: (vis_sh * step) as f64,
            };
            layer.draw_pixels(source, draw_frame, Affine::IDENTITY, step == 1, None, None)?;
        }
        for (i, &radius) in radii.iter().enumerate() {
            if radius > 0. && !radii[..i].contains(&radius) {
                let corners = radii.map(|r| r == radius);
                layer.keep_corners(
                    CornerClip {
                        frame: shape.rect.points(1.),
                        radius,
                        corners,
                        smooth: false,
                    },
                    Affine::IDENTITY,
                )?;
            }
        }
        if !integral_part {
            let coverage = polygon_coverage(&[corners(part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(true)
    }
}

#[inline(always)]
fn fold_swar_row<const STEP: usize>(band: &mut [[u32; 2]], row: &[[u8; 4]]) {
    for (acc, group) in band.iter_mut().zip(row.as_chunks::<STEP>().0) {
        let mut s0 = 0u32;
        let mut s1 = 0u32;
        for p in group {
            let v = u32::from_le_bytes(*p);
            s0 += v & 0x00ff_00ff;
            s1 += (v >> 8) & 0x00ff_00ff;
        }
        acc[0] += s0;
        acc[1] += s1;
    }
}

#[allow(clippy::too_many_arguments)]
fn downsample_interior(
    dst_pxs: &mut [[f32; 4]],
    src: &[[u8; 4]],
    stride: usize,
    row_base: usize,
    col_base: usize,
    step: usize,
    inv: f32,
    band: &mut Vec<[u32; 2]>,
    acc: &mut Vec<[u32; 4]>,
) {
    let count = dst_pxs.len();
    let span = count * step;
    if step == 2 {
        let r0 = &src[row_base * stride + col_base..][..span];
        let r1 = &src[(row_base + 1) * stride + col_base..][..span];
        for ((d, a), b) in dst_pxs.iter_mut().zip(r0.as_chunks::<2>().0).zip(r1.as_chunks::<2>().0) {
            let va = u32::from_le_bytes(a[0]);
            let vb = u32::from_le_bytes(a[1]);
            let vc = u32::from_le_bytes(b[0]);
            let vd = u32::from_le_bytes(b[1]);
            let s0 = (va & 0x00ff_00ff) + (vb & 0x00ff_00ff) + (vc & 0x00ff_00ff) + (vd & 0x00ff_00ff);
            let s1 = ((va >> 8) & 0x00ff_00ff)
                + ((vb >> 8) & 0x00ff_00ff)
                + ((vc >> 8) & 0x00ff_00ff)
                + ((vd >> 8) & 0x00ff_00ff);
            *d = [
                (s0 & 0xffff) as f32 * inv,
                (s1 & 0xffff) as f32 * inv,
                (s0 >> 16) as f32 * inv,
                (s1 >> 16) as f32 * inv,
            ];
        }
        return;
    }
    if step == 4 {
        let r0 = &src[row_base * stride + col_base..][..span];
        let r1 = &src[(row_base + 1) * stride + col_base..][..span];
        let r2 = &src[(row_base + 2) * stride + col_base..][..span];
        let r3 = &src[(row_base + 3) * stride + col_base..][..span];
        for (d, (((a, b), c), e)) in dst_pxs.iter_mut().zip(
            r0.as_chunks::<4>()
                .0
                .iter()
                .zip(r1.as_chunks::<4>().0)
                .zip(r2.as_chunks::<4>().0)
                .zip(r3.as_chunks::<4>().0),
        ) {
            let mut s0 = 0u32;
            let mut s1 = 0u32;
            for row in [a, b, c, e] {
                for p in row {
                    let v = u32::from_le_bytes(*p);
                    s0 += v & 0x00ff_00ff;
                    s1 += (v >> 8) & 0x00ff_00ff;
                }
            }
            *d = [
                (s0 & 0xffff) as f32 * inv,
                (s1 & 0xffff) as f32 * inv,
                (s0 >> 16) as f32 * inv,
                (s1 >> 16) as f32 * inv,
            ];
        }
        return;
    }
    if step == 8 || step == 16 {
        band.clear();
        band.resize(count, [0; 2]);
        for dy in 0..step {
            let row = &src[(row_base + dy) * stride + col_base..][..span];
            if step == 8 {
                fold_swar_row::<8>(band, row);
            } else {
                fold_swar_row::<16>(band, row);
            }
        }
        for (d, &[s0, s1]) in dst_pxs.iter_mut().zip(band.iter()) {
            *d = [
                (s0 & 0xffff) as f32 * inv,
                (s1 & 0xffff) as f32 * inv,
                (s0 >> 16) as f32 * inv,
                (s1 >> 16) as f32 * inv,
            ];
        }
        return;
    }
    if step == 32 {
        acc.clear();
        acc.resize(count, [0; 4]);
        let mut dy = 0;
        while dy < 32 {
            band.clear();
            band.resize(count, [0; 2]);
            for y in dy..dy + 8 {
                let row = &src[(row_base + y) * stride + col_base..][..span];
                fold_swar_row::<32>(band, row);
            }
            for (sum, &[s0, s1]) in acc.iter_mut().zip(band.iter()) {
                sum[0] += s0 & 0xffff;
                sum[1] += s1 & 0xffff;
                sum[2] += s0 >> 16;
                sum[3] += s1 >> 16;
            }
            dy += 8;
        }
        for (d, s) in dst_pxs.iter_mut().zip(acc.iter()) {
            *d = [
                s[0] as f32 * inv,
                s[1] as f32 * inv,
                s[2] as f32 * inv,
                s[3] as f32 * inv,
            ];
        }
        return;
    }
    for (local_x, dst_px) in dst_pxs.iter_mut().enumerate() {
        let x0 = col_base + local_x * step;
        let mut sum = [0u32; 4];
        for dy in 0..step {
            let row = (row_base + dy) * stride + x0;
            for p in &src[row..row + step] {
                sum[0] += u32::from(p[0]);
                sum[1] += u32::from(p[1]);
                sum[2] += u32::from(p[2]);
                sum[3] += u32::from(p[3]);
            }
        }
        *dst_px = [
            sum[0] as f32 * inv,
            sum[1] as f32 * inv,
            sum[2] as f32 * inv,
            sum[3] as f32 * inv,
        ];
    }
}

pub(super) fn edges(area: &Area) -> Edges {
    Edges {
        left: area.columns.start as f64,
        top: area.rows.start as f64,
        right: area.columns.end as f64,
        bottom: area.rows.end as f64,
    }
}

fn gaussian_weights(weights: &mut Vec<f32>, last: &mut f32, s: f32) {
    if std::mem::replace(last, s) == s {
        return;
    }
    let reach = (s * 3.).ceil() as usize;
    weights.clear();
    weights.extend((0..=reach).map(|i| (-((i * i) as f32) / (2. * s * s)).exp()));
    let total = weights[0] + 2. * weights[1..].iter().sum::<f32>();
    for w in weights.iter_mut() {
        *w /= total;
    }
}

const V_TILE: usize = 32;

fn blur_progressive_vertical_row(
    src_rows: &[f32],
    dst: &mut [f32],
    center_base: usize,
    w0: f32,
    pairs: &[(usize, usize, f32)],
) {
    let (tiles, rem) = dst.as_chunks_mut::<V_TILE>();
    for (ti, tile) in tiles.iter_mut().enumerate() {
        let col = ti * V_TILE;
        let center = &src_rows[center_base + col..][..V_TILE];
        let mut acc = [0.0f32; V_TILE];
        for j in 0..V_TILE {
            acc[j] = center[j] * w0;
        }
        for &(up_base, dn_base, w) in pairs {
            let up = &src_rows[up_base + col..][..V_TILE];
            let dn = &src_rows[dn_base + col..][..V_TILE];
            for j in 0..V_TILE {
                acc[j] += (up[j] + dn[j]) * w;
            }
        }
        *tile = acc;
    }
    if !rem.is_empty() {
        let col = tiles.len() * V_TILE;
        let center = &src_rows[center_base + col..][..rem.len()];
        for (out, &v) in rem.iter_mut().zip(center) {
            *out = v * w0;
        }
        for &(up_base, dn_base, w) in pairs {
            let up = &src_rows[up_base + col..][..rem.len()];
            let dn = &src_rows[dn_base + col..][..rem.len()];
            for ((out, &a), &b) in rem.iter_mut().zip(up).zip(dn) {
                *out += (a + b) * w;
            }
        }
    }
}

fn blur_progressive(
    pixels: &mut [f32],
    width: usize,
    height: usize,
    sigma: f32,
    level: impl Fn(usize) -> f32,
) {
    if width == 0 || height == 0 {
        return;
    }
    let max_sigma = sigma.max(0.01);
    let sigmas: Vec<f32> = (0..height)
        .map(|y| (sigma * level(y)).clamp(0.01, max_sigma))
        .collect();
    let max_reach = (max_sigma * 3.).ceil() as usize;
    let row_len = width * 4;
    let n_workers = workers((width * height * (max_reach + 1)) / 2, height);
    if n_workers > 1 {
        let mut h_rows = vec![0.0f32; pixels.len()];
        let band = (height / (n_workers * 4)).clamp(4, 16);
        let h_queue = std::sync::Mutex::new(
            pixels
                .chunks(band * row_len)
                .zip(h_rows.chunks_mut(band * row_len))
                .enumerate(),
        );
        share(0..n_workers, n_workers, |_| {
            let mut h_weights = Vec::new();
            let mut h_last = -1.0f32;
            while let Some((ci, (src_chunk, dst_chunk))) =
                h_queue.lock().ok().and_then(|mut q| q.next())
            {
                let y0 = ci * band;
                for (local_y, (src, dst)) in src_chunk
                    .chunks_exact(row_len)
                    .zip(dst_chunk.chunks_exact_mut(row_len))
                    .enumerate()
                {
                    gaussian_weights(&mut h_weights, &mut h_last, sigmas[y0 + local_y]);
                    blur_progressive_row(src, dst, width, &h_weights);
                }
            }
        });
        let v_queue = std::sync::Mutex::new(pixels.chunks_mut(band * row_len).enumerate());
        share(0..n_workers, n_workers, |_| {
            let mut v_weights = Vec::new();
            let mut v_last = -1.0f32;
            let mut pairs = Vec::with_capacity(max_reach);
            while let Some((ci, dst_chunk)) = v_queue.lock().ok().and_then(|mut q| q.next()) {
                let y0 = ci * band;
                for (local_y, dst) in dst_chunk.chunks_exact_mut(row_len).enumerate() {
                    let y = y0 + local_y;
                    gaussian_weights(&mut v_weights, &mut v_last, sigmas[y]);
                    pairs.clear();
                    for (i, &w) in v_weights.iter().enumerate().skip(1) {
                        pairs.push((
                            y.saturating_sub(i) * row_len,
                            (y + i).min(height - 1) * row_len,
                            w,
                        ));
                    }
                    blur_progressive_vertical_row(&h_rows, dst, y * row_len, v_weights[0], &pairs);
                }
            }
        });
        return;
    }
    let window = max_reach.saturating_mul(2).saturating_add(1).min(height);
    let mut ring = vec![0.0f32; window * row_len];
    let mut h_weights = Vec::new();
    let mut h_last = -1.0f32;
    let mut v_weights = Vec::new();
    let mut v_last = -1.0f32;
    let mut pairs = Vec::with_capacity(max_reach);
    let mut produced = 0usize;

    for y in 0..height {
        let s = sigmas[y];
        gaussian_weights(&mut v_weights, &mut v_last, s);
        let need = (y + v_weights.len() - 1).min(height - 1) + 1;
        while produced < need {
            let sy = produced;
            gaussian_weights(&mut h_weights, &mut h_last, sigmas[sy]);
            let src = &pixels[sy * row_len..(sy + 1) * row_len];
            let slot = sy % window;
            let dst = &mut ring[slot * row_len..(slot + 1) * row_len];
            blur_progressive_row(src, dst, width, &h_weights);
            produced += 1;
        }
        let dst = &mut pixels[y * row_len..(y + 1) * row_len];
        pairs.clear();
        for (i, &w) in v_weights.iter().enumerate().skip(1) {
            pairs.push((
                (y.saturating_sub(i) % window) * row_len,
                ((y + i).min(height - 1) % window) * row_len,
                w,
            ));
        }
        blur_progressive_vertical_row(&ring, dst, (y % window) * row_len, v_weights[0], &pairs);
    }
}

#[inline(always)]
fn accumulate_pixel(sum: &mut [f32; 4], l: [f32; 4], r: [f32; 4], w: f32) {
    sum[0] += (l[0] + r[0]) * w;
    sum[1] += (l[1] + r[1]) * w;
    sum[2] += (l[2] + r[2]) * w;
    sum[3] += (l[3] + r[3]) * w;
}

fn blur_progressive_row(src: &[f32], dst: &mut [f32], width: usize, weights: &[f32]) {
    let w0 = weights[0];
    let reach = weights.len() - 1;
    let src_px = src.as_chunks::<4>().0;
    let dst_px = dst.as_chunks_mut::<4>().0;
    let mid_start = reach.min(width);
    let mid_end = width.saturating_sub(reach).max(mid_start);
    for x in 0..mid_start {
        let p = src_px[x];
        let mut sum = [p[0] * w0, p[1] * w0, p[2] * w0, p[3] * w0];
        for (i, &w) in weights.iter().enumerate().skip(1) {
            accumulate_pixel(&mut sum, src_px[x.saturating_sub(i)], src_px[(x + i).min(width - 1)], w);
        }
        dst_px[x] = sum;
    }
    let mut x = mid_start;
    if reach > 0 {
        while x + 4 <= mid_end {
            let p0 = src_px[x];
            let p1 = src_px[x + 1];
            let p2 = src_px[x + 2];
            let p3 = src_px[x + 3];
            let mut s0 = [p0[0] * w0, p0[1] * w0, p0[2] * w0, p0[3] * w0];
            let mut s1 = [p1[0] * w0, p1[1] * w0, p1[2] * w0, p1[3] * w0];
            let mut s2 = [p2[0] * w0, p2[1] * w0, p2[2] * w0, p2[3] * w0];
            let mut s3 = [p3[0] * w0, p3[1] * w0, p3[2] * w0, p3[3] * w0];
            let mut l = [src_px[x - 1], p0, p1, p2];
            let mut r = [p1, p2, p3, src_px[x + 4]];
            let left_ext = &src_px[x - reach..x - 1];
            let right_ext = &src_px[x + 5..x + 4 + reach];
            for (&w, (&nl, &nr)) in weights[1..reach].iter().zip(left_ext.iter().rev().zip(right_ext.iter())) {
                accumulate_pixel(&mut s0, l[0], r[0], w);
                accumulate_pixel(&mut s1, l[1], r[1], w);
                accumulate_pixel(&mut s2, l[2], r[2], w);
                accumulate_pixel(&mut s3, l[3], r[3], w);
                l = [nl, l[0], l[1], l[2]];
                r = [r[1], r[2], r[3], nr];
            }
            let w_last = weights[reach];
            accumulate_pixel(&mut s0, l[0], r[0], w_last);
            accumulate_pixel(&mut s1, l[1], r[1], w_last);
            accumulate_pixel(&mut s2, l[2], r[2], w_last);
            accumulate_pixel(&mut s3, l[3], r[3], w_last);
            dst_px[x] = s0;
            dst_px[x + 1] = s1;
            dst_px[x + 2] = s2;
            dst_px[x + 3] = s3;
            x += 4;
        }
    }
    while x < mid_end {
        let p = src_px[x];
        let mut sum = [p[0] * w0, p[1] * w0, p[2] * w0, p[3] * w0];
        for (i, &w) in weights.iter().enumerate().skip(1) {
            accumulate_pixel(&mut sum, src_px[x - i], src_px[x + i], w);
        }
        dst_px[x] = sum;
        x += 1;
    }
    for x in mid_end..width {
        let p = src_px[x];
        let mut sum = [p[0] * w0, p[1] * w0, p[2] * w0, p[3] * w0];
        for (i, &w) in weights.iter().enumerate().skip(1) {
            accumulate_pixel(&mut sum, src_px[x.saturating_sub(i)], src_px[(x + i).min(width - 1)], w);
        }
        dst_px[x] = sum;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blur_progressive_ref(
        pixels: &mut [f32],
        width: usize,
        height: usize,
        sigma: f32,
        level: impl Fn(usize) -> f32,
    ) {
        let max_sigma = sigma.max(0.01);
        let mut weights = Vec::new();
        let mut last = -1.0f32;
        let mut rows = vec![0.0f32; pixels.len()];
        let row_len = width * 4;
        for y in 0..height {
            let s = (sigma * level(y)).clamp(0.01, max_sigma);
            gaussian_weights(&mut weights, &mut last, s);
            let src = &pixels[y * row_len..(y + 1) * row_len];
            let dst = &mut rows[y * row_len..(y + 1) * row_len];
            for x in 0..width {
                let mut sum = [0.0f32; 4];
                let w0 = weights[0];
                for c in 0..4 {
                    sum[c] = src[x * 4 + c] * w0;
                }
                for (i, &w) in weights.iter().enumerate().skip(1) {
                    let l = x.saturating_sub(i) * 4;
                    let r = (x + i).min(width - 1) * 4;
                    for c in 0..4 {
                        sum[c] += (src[l + c] + src[r + c]) * w;
                    }
                }
                dst[x * 4..x * 4 + 4].copy_from_slice(&sum);
            }
        }
        for y in 0..height {
            let s = (sigma * level(y)).clamp(0.01, max_sigma);
            gaussian_weights(&mut weights, &mut last, s);
            let dst = &mut pixels[y * row_len..(y + 1) * row_len];
            let center = &rows[y * row_len..(y + 1) * row_len];
            let w0 = weights[0];
            for (out, &v) in dst.iter_mut().zip(center) {
                *out = v * w0;
            }
            for (i, &w) in weights.iter().enumerate().skip(1) {
                let up = &rows[y.saturating_sub(i) * row_len..(y.saturating_sub(i) + 1) * row_len];
                let dn = &rows[(y + i).min(height - 1) * row_len..((y + i).min(height - 1) + 1) * row_len];
                for ((out, &a), &b) in dst.iter_mut().zip(up).zip(dn) {
                    *out += (a + b) * w;
                }
            }
        }
    }

    #[test]
    fn progressive_blur_matches_reference_across_widths_and_parallel_paths() {
        for (width, height, sigma) in [
            (1, 1, 0.0),
            (1, 5, 2.0),
            (3, 7, 1.5),
            (7, 4, f32::MIN_POSITIVE / 2.0),
            (8, 6, 0.5),
            (9, 10, 1.2),
            (17, 12, 1.0),
            (63, 18, 2.0),
            (64, 18, 2.5),
            (65, 18, 3.0),
            (257, 256, 4.0),
            (513, 128, 4.0),
        ] {
            let input: Vec<f32> = (0..width * height * 4)
                .map(|i| ((i * 53 + 17) % 257) as f32 / 256.0)
                .collect();
            let level = |y: usize| {
                let t = y as f32 / (height.max(2) - 1) as f32;
                if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 }
            };
            let mut got = input.clone();
            let mut want = input.clone();
            blur_progressive(&mut got, width, height, sigma, level);
            blur_progressive_ref(&mut want, width, height, sigma, level);
            for (i, (a, b)) in got.iter().zip(want.iter()).enumerate() {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "mismatch at {width}x{height} sigma={sigma} idx={i}: {a} != {b}"
                );
            }
        }
    }

    #[test]
    fn ring_buffer_matches_full_progressive_blur() {
        for (width, height, sigma) in [
            (7, 3, 2.0),
            (11, 13, 2.0),
            (9, 40, 2.0),
            (5, 25, 0.5),
            (180, 96, 5.0),
        ] {
            let input: Vec<f32> = (0..width * height * 4)
                .map(|i| ((i * 37 + 13) % 251) as f32 / 250.0)
                .collect();
            for profile in 0..3 {
                let level = |y: usize| match profile {
                    0 => y as f32 / (height.max(2) - 1) as f32,
                    1 => {
                        let t = y as f32 / (height.max(2) - 1) as f32;
                        if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 }
                    }
                    _ => 1.0,
                };
                let mut got = input.clone();
                let mut want = input.clone();
                blur_progressive(&mut got, width, height, sigma, level);
                blur_progressive_ref(&mut want, width, height, sigma, level);
                for (i, (a, b)) in got.iter().zip(want.iter()).enumerate() {
                    assert_eq!(
                        a.to_bits(),
                        b.to_bits(),
                        "mismatch at {width}x{height} sigma={sigma} profile={profile} idx={i}: {a} != {b}"
                    );
                }
            }
        }
    }

    fn frost_reference(
        painter: &Painter<'_>,
        image: &mut PictureLayer,
        shape: BoxShape,
        frost: Frost,
        clip: Edges,
    ) -> Result<bool, PaintError> {
        if painter.flat_frost {
            return Ok(false);
        }
        let shape = painter.shape(shape)?;
        let mut box_rect = shape.rect.intersect(edges(image.area()));
        if let Some(screen) = painter.screen() {
            box_rect = box_rect.intersect(screen);
        }
        let part = clip.intersect(box_rect);
        if !part.positive() {
            return Ok(true);
        }
        let merged;
        let backdrop = if painter.behind.is_some() {
            let Some(layer) = painter.below(image, box_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let left = box_rect.left as i64;
        let top = box_rect.top as i64;
        let width = (box_rect.right as i64 - left) as usize;
        let height = (box_rect.bottom as i64 - top) as usize;
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra().as_chunks::<4>().0;
        let sigma = (frost.blur * painter.scale).min(400.) as f32;
        let edge = (frost.edge * painter.scale) as f32;
        let step = frost_step(if edge == 0. { sigma } else { sigma / 2. }) as usize;
        let sw = width.div_ceil(step).max(1);
        let sh = height.div_ceil(step).max(1);
        let mut pixels = vec![0.0f32; sw * sh * 4];
        let base_y = (top - src_area.rows.start) as usize;
        let base_x = (left - src_area.columns.start) as usize;
        let inv = 1. / ((step * step) as f32 * 255.);
        for sy in 0..sh {
            let y0 = sy * step;
            for sx in 0..sw {
                let x0 = sx * step;
                let mut sum = [0.0f32; 4];
                for dy in 0..step {
                    let row = (base_y + (y0 + dy).min(height - 1)) * stride + base_x;
                    for dx in 0..step {
                        let p = src[row + (x0 + dx).min(width - 1)];
                        for c in 0..4 {
                            sum[c] += f32::from(p[c]);
                        }
                    }
                }
                let out = (sy * sw + sx) * 4;
                for c in 0..4 {
                    pixels[out + c] = sum[c] * inv;
                }
            }
        }
        let first = (box_rect.top - shape.rect.top) as f32;
        let whole = (shape.rect.bottom - shape.rect.top) as f32;
        let level_at = |sy: usize| {
            crate::glass::fade_level(edge, first + (sy as f32 + 0.5) * step as f32, whole)
        };
        if sigma > 0. {
            if edge == 0. {
                let look = loom_pixels::Blur {
                    radius: sigma,
                    radius_y: sigma,
                    within: None,
                    extends_edges: true,
                    linear_light: false,
                    size: [(sw * step) as f64, (sh * step) as f64],
                    scale: 1.,
                };
                if !loom_pixels::blur(&mut pixels, sw, sh, &look) {
                    return Err(Error::Geometry.into());
                }
            } else {
                blur_progressive_ref(&mut pixels, sw, sh, sigma / step as f32, level_at);
            }
        }
        let [or, og, ob, oa] = frost.tone.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [dr, dg, db, da] = frost.darken.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [tr, tg, tb, ta] = frost.tint.to_be_bytes().map(|v| f32::from(v) / 255.);
        let sat = frost.saturation as f32;
        let bright = frost.brightness as f32;
        for (sy, row) in pixels.chunks_exact_mut(sw * 4).enumerate() {
            let level = level_at(sy);
            let shown = level.max((sigma / step as f32 * level).min(1.));
            for pixel in row.as_chunks_mut::<4>().0 {
                let denom = pixel[3].max(1e-6);
                let [b, g, r] = [pixel[0] / denom, pixel[1] / denom, pixel[2] / denom];
                let alpha = pixel[3] * shown;
                let gray = r * 0.2126 + g * 0.7152 + b * 0.0722;
                let shade = |c: f32, o: f32, d: f32, t: f32| {
                    let v = (gray + (c - gray) * sat + bright).clamp(0., 1.);
                    let v = v + (o - v) * oa;
                    let v = v + (v.min(d) - v) * da;
                    (c + (v + (t - v) * ta - c) * level) * alpha
                };
                *pixel = [
                    shade(b, ob, db, tb),
                    shade(g, og, dg, tg),
                    shade(r, or, dr, tr),
                    alpha,
                ];
            }
        }
        let shaded = bytes(&pixels);
        let source = Image::new(&shaded, sw, sh, sw * 4).ok_or(Error::Geometry)?;
        let mut layer = PictureLayer::covering(box_rect.points(1.))?;
        let draw_frame = Frame {
            x: box_rect.left,
            y: box_rect.top,
            width: (sw * step) as f64,
            height: (sh * step) as f64,
        };
        layer.draw_pixels(source, draw_frame, Affine::IDENTITY, step == 1, None, None)?;
        let [tl, tr, br, bl] = shape.radii;
        let radii = [tl, tr, bl, br];
        for (i, &radius) in radii.iter().enumerate() {
            if radius > 0. && !radii[..i].contains(&radius) {
                let corners = radii.map(|r| r == radius);
                layer.keep_corners(
                    CornerClip {
                        frame: shape.rect.points(1.),
                        radius,
                        corners,
                        smooth: false,
                    },
                    Affine::IDENTITY,
                )?;
            }
        }
        if part != box_rect {
            let coverage = polygon_coverage(&[corners(part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(true)
    }

    #[test]
    fn randomized_frost_matches_unoptimized_reference_bit_for_bit() {
        use crate::{list::DisplayList, runtime::{Display, RuntimeFrame}};
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        let display = Display::default();
        let list = DisplayList::default();
        let runtime = RuntimeFrame { display: &display, resources: &() };

        for case in 0..320 {
            let scale = [1.0, 1.5, 2.0, 2.5][(next() % 4) as usize];
            let cw = 24 + (next() % 64) as usize;
            let ch = 24 + (next() % 64) as usize;
            let ox = ((next() % 17) as i64 - 8) as f64;
            let oy = ((next() % 17) as i64 - 8) as f64;
            let mut base_layer = PictureLayer::covering(Frame {
                x: ox,
                y: oy,
                width: cw as f64,
                height: ch as f64,
            })
            .unwrap();
            let translucent = (next() % 3) == 0;
            let mut init = vec![0u8; cw * ch * 4];
            for y in 0..ch {
                for x in 0..cw {
                    let a = if translucent {
                        ((next() >> 24) & 0xff) as u8
                    } else {
                        255
                    };
                    let scale_a = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
                    let off = (y * cw + x) * 4;
                    init[off] = scale_a(((x * 13 + y * 5 + case) & 255) as u8);
                    init[off + 1] = scale_a(((x * 7 + y * 19 + case * 3) & 255) as u8);
                    init[off + 2] = scale_a(((x * 23 + y * 3 + case * 7) & 255) as u8);
                    init[off + 3] = a;
                }
            }
            base_layer.ink().canvas_mut().replace_bytes(&init);

            let bx = (ox + ((next() % 20) as i64 - 5) as f64) / scale;
            let by = (oy + ((next() % 20) as i64 - 5) as f64) / scale;
            let bw = (8. + (next() % 40) as f64) / scale;
            let bh = (8. + (next() % 40) as f64) / scale;
            let r_mode = next() % 4;
            let radii = match r_mode {
                0 => [0.; 4],
                1 => [(next() % 14) as f32; 4],
                2 => [
                    (next() % 12) as f32,
                    (next() % 12) as f32,
                    (next() % 12) as f32,
                    (next() % 12) as f32,
                ],
                _ => [6., 0., 6., 0.],
            };
            let shape = BoxShape {
                frame: Frame { x: bx, y: by, width: bw, height: bh },
                radii,
                smooth: false,
            };
            let blur = [0., 1.5, 3.0, 7.0, 15.0, 34.0][(next() % 6) as usize];
            let edge = match next() % 4 {
                0 | 1 => 0.,
                2 => bh * 0.75,
                _ => -bh * 0.6,
            };
            let frost = Frost {
                blur,
                saturation: 0.5 + (next() % 150) as f64 / 100.,
                brightness: ((next() % 41) as i64 - 20) as f64 / 100.,
                tone: if next() % 2 == 0 { 0xffffff30 } else { 0 },
                darken: if next() % 2 == 0 { 0x10203040 } else { 0 },
                tint: if next() % 2 == 0 { 0x289af466 } else { 0 },
                edge,
            };
            let clip_mode = next() % 5;
            let clip = match clip_mode {
                0 => edges(base_layer.area()),
                1 => Edges {
                    left: ox + (next() % (cw as u64 / 2).max(1)) as f64,
                    top: oy + (next() % (ch as u64 / 2).max(1)) as f64,
                    right: ox + cw as f64 - (next() % (cw as u64 / 2).max(1)) as f64,
                    bottom: oy + ch as f64 - (next() % (ch as u64 / 2).max(1)) as f64,
                },
                2 => Edges {
                    left: ox + (next() % (cw as u64 / 2).max(1)) as f64 + 0.35,
                    top: oy + (next() % (ch as u64 / 2).max(1)) as f64 + 0.6,
                    right: ox + cw as f64 - 0.25,
                    bottom: oy + ch as f64 - 0.7,
                },
                3 => Edges {
                    left: ox + cw as f64 + 4.,
                    top: oy,
                    right: ox + cw as f64 + 12.,
                    bottom: oy + 10.,
                },
                _ => Edges {
                    left: ox + 3.,
                    top: oy + 5.,
                    right: ox + (cw as f64 * 0.6).floor(),
                    bottom: oy + (ch as f64 * 0.5).floor(),
                },
            };

            let use_behind = (next() % 4) == 0;
            let behind_holder;
            let mut got_img;
            let mut want_img;
            let painter = if use_behind {
                let mut child = base_layer.empty();
                let mut child_px = vec![0u8; cw * ch * 4];
                for y in 0..ch {
                    for x in 0..cw {
                        let off = (y * cw + x) * 4;
                        child_px[off] = ((x * 5 + case) & 127) as u8;
                        child_px[off + 1] = ((y * 9 + case) & 127) as u8;
                        child_px[off + 2] = 0;
                        child_px[off + 3] = 128;
                    }
                }
                child.ink().canvas_mut().replace_bytes(&child_px);
                got_img = child.clone();
                want_img = child;
                behind_holder = crate::software::Behind {
                    layer: &base_layer,
                    place: Affine::IDENTITY,
                    parent: None,
                };
                Painter {
                    list,
                    runtime,
                    glyphs: None,
                    pictures: None,
                    shades: None,
                    scale,
                    page_scale: scale,
                    fade: 1.,
                    effects: true,
                    rounded_clip: false,
                    transformed: false,
                    placed: false,
                    moved: Affine::IDENTITY,
                    projected: false,
                    depth: 0,
                    flat_frost: false,
                    behind: Some(&behind_holder),
                }
            } else {
                got_img = base_layer.clone();
                want_img = base_layer;
                Painter {
                    list,
                    runtime,
                    glyphs: None,
                    pictures: None,
                    shades: None,
                    scale,
                    page_scale: scale,
                    fade: 1.,
                    effects: true,
                    rounded_clip: false,
                    transformed: false,
                    placed: false,
                    moved: Affine::IDENTITY,
                    projected: false,
                    depth: 0,
                    flat_frost: false,
                    behind: None,
                }
            };

            let got_res = painter.frost(&mut got_img, shape, frost, clip);
            let want_res = frost_reference(&painter, &mut want_img, shape, frost, clip);
            assert_eq!(got_res, want_res, "result mismatch in case {case}");
            assert_eq!(
                got_img.bgra(),
                want_img.bgra(),
                "pixel mismatch in frost case {case} (scale={scale}, blur={blur}, edge={edge}, clip_mode={clip_mode}, r_mode={r_mode}, behind={use_behind})"
            );
        }
    }

    #[test]
    fn frost_downsample_interior_matches_scalar_reference_bit_for_bit() {
        let reference = |src: &[[u8; 4]], stride: usize, row_base: usize, col_base: usize, count: usize, step: usize, inv: f32| {
            let mut out = vec![[0.0f32; 4]; count];
            for (local_x, dst_px) in out.iter_mut().enumerate() {
                let x0 = col_base + local_x * step;
                let mut sum = [0u32; 4];
                for dy in 0..step {
                    let row = (row_base + dy) * stride + x0;
                    for p in &src[row..row + step] {
                        sum[0] += u32::from(p[0]);
                        sum[1] += u32::from(p[1]);
                        sum[2] += u32::from(p[2]);
                        sum[3] += u32::from(p[3]);
                    }
                }
                *dst_px = [
                    sum[0] as f32 * inv,
                    sum[1] as f32 * inv,
                    sum[2] as f32 * inv,
                    sum[3] as f32 * inv,
                ];
            }
            out
        };
        let mut band = Vec::new();
        let mut acc = Vec::new();
        for step in [2usize, 3, 4, 8, 16, 32] {
            let count = 3usize;
            let stride = count * step + 7;
            let rows = step + 5;
            let inv = 1. / ((step * step) as f32 * 255.);
            for pattern in 0..4u8 {
                let src: Vec<[u8; 4]> = (0..stride * rows)
                    .map(|i| match pattern {
                        0 => [0, 0, 0, 0],
                        1 => [255, 255, 255, 255],
                        2 => [
                            if i % 2 == 0 { 255 } else { 0 },
                            if i % 3 == 0 { 255 } else { 0 },
                            if i % 5 == 0 { 255 } else { 0 },
                            255,
                        ],
                        _ => [
                            ((i * 13 + 7) & 255) as u8,
                            ((i * 29 + 3) & 255) as u8,
                            ((i * 41 + 19) & 255) as u8,
                            ((i * 53 + 11) & 255) as u8,
                        ],
                    })
                    .collect();
                for (row_base, col_base, len) in [(0, 0, 1), (0, 0, count), (3, 4, count), (2, 1, 2)] {
                    let mut got = vec![[0.0f32; 4]; len];
                    downsample_interior(&mut got, &src, stride, row_base, col_base, step, inv, &mut band, &mut acc);
                    let want = reference(&src, stride, row_base, col_base, len, step, inv);
                    for (g, w) in got.iter().zip(&want) {
                        assert_eq!(
                            g.map(f32::to_bits),
                            w.map(f32::to_bits),
                            "mismatch step={step} pattern={pattern} row={row_base} col={col_base} len={len}"
                        );
                    }
                }
            }
        }
    }
}
