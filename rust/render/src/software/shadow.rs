//! `Command::Shadow`: the shadow of a box. As in the window, it is the box
//! (moved by the offset, grown by the spread, with its corners) filled with
//! the colour and blurred by a Gaussian whose sigma is the blur in points.

use super::{
    PaintError, Painter,
    blur::{BlurOptions, ChannelMode, Soft, axis_kernel, axis_sigma, composite_soft},
    corners,
};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    list::{Error, Shadow, frame_ok},
    picture_layer::{CornerClip, PictureLayer},
};
use loom_pixels::{Area, Place, Round, polygon_coverage, round_coverage};

fn area_frame(area: &Area) -> Frame {
    Frame {
        x: area.columns.start as f64,
        y: area.rows.start as f64,
        width: (area.columns.end - area.columns.start) as f64,
        height: (area.rows.end - area.rows.start) as f64,
    }
}

fn clamp_range(start: i64, end: i64, limit: &std::ops::Range<i64>) -> std::ops::Range<i64> {
    let lo = start.clamp(limit.start, limit.end);
    lo..end.clamp(lo, limit.end)
}

impl Painter<'_> {
    pub(super) fn box_shadow(&self, image: &mut PictureLayer, shadow: Shadow, clip: Edges) -> Result<(), PaintError> {
        if shadow.inset {
            return self.inset_shadow(image, shadow, clip);
        }
        let whole_area = image.area().clone();
        self.box_shadow_in(image, &whole_area, shadow, clip)
    }

    fn box_shadow_in(
        &self,
        image: &mut PictureLayer,
        whole_area: &Area,
        shadow: Shadow,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let [rb, gb, bb, ab] = shadow.color.to_be_bytes();
        let [r, g, b, a] = [rb, gb, bb, ab].map(|v| f32::from(v) / 255.);
        if ab == 0 || !clip.positive() {
            return Ok(());
        }
        let (spread, [dx, dy]) = (f64::from(shadow.spread), shadow.offset.map(f64::from));
        let frame = Frame {
            x: shadow.shape.frame.x + dx - spread,
            y: shadow.shape.frame.y + dy - spread,
            width: shadow.shape.frame.width + 2. * spread,
            height: shadow.shape.frame.height + 2. * spread,
        };
        if !(frame.width > 0. && frame.height > 0.) {
            return Ok(());
        }
        let raw_radii = shadow.shape.radii;
        let radii = raw_radii.map(|v| if v > 0. { (f64::from(v) + spread).max(0.) } else { 0. });
        let uniform = radii == [radii[0]; 4];
        if !self.scale.is_finite()
            || !frame_ok(frame)
            || !raw_radii.iter().all(|r| r.is_finite())
            || !radii.iter().all(|r| r.is_finite())
        {
            return Err(Error::Geometry.into());
        }
        let target_area = image.area();
        let target_edges = Edges {
            left: target_area.columns.start as f64,
            top: target_area.rows.start as f64,
            right: target_area.columns.end as f64,
            bottom: target_area.rows.end as f64,
        };
        let whole = Edges {
            left: whole_area.columns.start as f64,
            top: whole_area.rows.start as f64,
            right: whole_area.columns.end as f64,
            bottom: whole_area.rows.end as f64,
        };
        let visible = clip.intersect(whole).intersect(target_edges);
        if !visible.positive() {
            return Ok(());
        }
        let vis_cols = clamp_range(
            visible.left.floor() as i64,
            visible.right.ceil() as i64,
            &target_area.columns,
        );
        let vis_rows = clamp_range(
            visible.top.floor() as i64,
            visible.bottom.ceil() as i64,
            &target_area.rows,
        );
        if vis_cols.is_empty() || vis_rows.is_empty() {
            return Ok(());
        }
        let device = Affine {
            a: self.scale,
            d: self.scale,
            ..Affine::IDENTITY
        };
        let (box_cols, box_rows) = if uniform {
            let bounds = device.bounds(frame);
            (
                clamp_range(
                    bounds.x.floor() as i64,
                    (bounds.x + bounds.width).ceil() as i64,
                    &whole_area.columns,
                ),
                clamp_range(
                    bounds.y.floor() as i64,
                    (bounds.y + bounds.height).ceil() as i64,
                    &whole_area.rows,
                ),
            )
        } else {
            let sx = frame.x * self.scale;
            let sy = frame.y * self.scale;
            let sw = frame.width * self.scale;
            let sh = frame.height * self.scale;
            (
                clamp_range(
                    (sx.floor() as i64).saturating_sub(1),
                    ((sx + sw).ceil() as i64).saturating_add(1),
                    &whole_area.columns,
                ),
                clamp_range(
                    (sy.floor() as i64).saturating_sub(1),
                    ((sy + sh).ceil() as i64).saturating_add(1),
                    &whole_area.rows,
                ),
            )
        };
        if box_cols.is_empty() || box_rows.is_empty() {
            return Ok(());
        }
        let color = [b * a, g * a, r * a, a];
        let fill_box = |layer: &mut PictureLayer| -> Result<(), PaintError> {
            if uniform {
                let outer = CornerClip {
                    frame,
                    radius: radii[0],
                    corners: [radii[0] > 0.; 4],
                    smooth: shadow.shape.smooth,
                };
                layer.fill_round(outer, None, device, color)?;
            } else {
                let scaled = Frame {
                    x: frame.x * self.scale,
                    y: frame.y * self.scale,
                    width: frame.width * self.scale,
                    height: frame.height * self.scale,
                };
                let middle = [scaled.x + scaled.width / 2., scaled.y + scaled.height / 2.];
                let limit = scaled.width.min(scaled.height) / 2.;
                let sub = layer.area().clone();
                let lo_x = sub.columns.start;
                let hi_x = sub.columns.end;
                let lo_y = sub.rows.start;
                let hi_y = sub.rows.end;
                let mx = ((middle[0] - 0.5).ceil() as i64).clamp(lo_x, hi_x);
                let my = ((middle[1] - 0.5).ceil() as i64).clamp(lo_y, hi_y);
                let inverse = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
                let [tl, tr, br, bl] = radii.map(|v| (v * self.scale).min(limit));
                for (left, right, top, bottom, radius) in [
                    (lo_x, mx, lo_y, my, tl),
                    (mx, hi_x, lo_y, my, tr),
                    (lo_x, mx, my, hi_y, bl),
                    (mx, hi_x, my, hi_y, br),
                ] {
                    if left >= right || top >= bottom {
                        continue;
                    }
                    let area = Area { columns: left..right, rows: top..bottom };
                    let outer = Round {
                        middle,
                        size: [scaled.width, scaled.height],
                        radius,
                        corners: [radius > 0.; 4],
                        unit: 1.,
                        continuous: shadow.shape.smooth,
                    };
                    layer.ink().canvas_mut().fill(color, &round_coverage(&area, &inverse, &outer, None));
                }
            }
            Ok(())
        };
        if shadow.blur <= 0. || shadow.blur.is_nan() {
            let out_cols = box_cols.start.max(vis_cols.start)..box_cols.end.min(vis_cols.end);
            let out_rows = box_rows.start.max(vis_rows.start)..box_rows.end.min(vis_rows.end);
            if out_cols.start >= out_cols.end || out_rows.start >= out_rows.end {
                return Ok(());
            }
            let out_area = Area { columns: out_cols, rows: out_rows };
            let mut layer = PictureLayer::covering(area_frame(&out_area))?;
            fill_box(&mut layer)?;
            let layer_edges = Edges {
                left: out_area.columns.start as f64,
                top: out_area.rows.start as f64,
                right: out_area.columns.end as f64,
                bottom: out_area.rows.end as f64,
            };
            let cut = clip.intersect(layer_edges);
            if cut != layer_edges {
                let coverage = polygon_coverage(&[corners(cut)], false, layer.area());
                layer.ink().canvas_mut().keep(&coverage);
            }
            image.composite(&layer, 1.)?;
            return Ok(());
        }
        let across = axis_kernel(&whole_area.columns, shadow.blur, self.scale);
        let down = axis_kernel(&whole_area.rows, shadow.blur, self.scale);
        let sigmas = (
            axis_sigma(&whole_area.columns, shadow.blur, self.scale),
            axis_sigma(&whole_area.rows, shadow.blur, self.scale),
        );
        let reach_x = (across.len() / 2) as i64;
        let reach_y = (down.len() / 2) as i64;
        let out_cols = box_cols.start.saturating_sub(reach_x).max(vis_cols.start)
            ..box_cols.end.saturating_add(reach_x).min(vis_cols.end);
        let out_rows = box_rows.start.saturating_sub(reach_y).max(vis_rows.start)
            ..box_rows.end.saturating_add(reach_y).min(vis_rows.end);
        if out_cols.start >= out_cols.end || out_rows.start >= out_rows.end {
            return Ok(());
        }
        let src_cols = box_cols.start.max(out_cols.start.saturating_sub(reach_x))
            ..box_cols.end.min(out_cols.end.saturating_add(reach_x));
        let src_rows = box_rows.start.max(out_rows.start.saturating_sub(reach_y))
            ..box_rows.end.min(out_rows.end.saturating_add(reach_y));
        if src_cols.start >= src_cols.end || src_rows.start >= src_rows.end {
            return Ok(());
        }
        let src_area = Area { columns: src_cols, rows: src_rows };
        let out_area = Area { columns: out_cols, rows: out_rows };
        let mut layer = PictureLayer::covering(area_frame(&src_area))?;
        fill_box(&mut layer)?;
        let mode = if rb == 0 && gb == 0 && bb == 0 {
            ChannelMode::AlphaOnly
        } else if rb == 255 && gb == 255 && bb == 255 {
            ChannelMode::Uniform
        } else {
            ChannelMode::Rgba
        };
        if let Some(soft) = Soft::convolve_in(
            &layer,
            whole_area,
            Some(&out_area),
            &across,
            &down,
            sigmas,
            BlurOptions { interpolate: false, mode, alpha_scale: 1.0 },
            |_| (),
        )? {
            composite_soft(image, &soft, clip)?;
        }
        Ok(())
    }

    fn inset_shadow(&self, image: &mut PictureLayer, shadow: Shadow, clip: Edges) -> Result<(), PaintError> {
        if shadow.color & 255 == 0 || !clip.positive() {
            return Ok(());
        }
        let area = image.area();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let visible = clip.intersect(whole).intersect(Edges::frame(shadow.shape.frame).device(self.scale, false));
        if !visible.positive() {
            return Ok(());
        }
        let mut body = PictureLayer::covering(visible.points(1.))?;
        let upright = Shadow { inset: false, offset: [0.; 2], blur: 0., spread: 0., ..shadow };
        self.box_shadow(&mut body, upright, clip)?;
        let spread = f64::from(shadow.spread);
        let mut hole = shadow.shape;
        hole.frame.x += f64::from(shadow.offset[0]) + spread;
        hole.frame.y += f64::from(shadow.offset[1]) + spread;
        hole.frame.width -= 2. * spread;
        hole.frame.height -= 2. * spread;
        let grow = -shadow.spread;
        hole.radii = hole.radii.map(|radius| {
            let factor = if grow > 0. && radius < grow {
                1. + (radius / grow - 1.).powi(3)
            } else {
                1.
            };
            (radius + grow * factor).max(0.)
        });
        if hole.frame.width <= 0. || hole.frame.height <= 0. {
            image.composite(&body, 1.)?;
            return Ok(());
        }
        let area = body.area().clone();
        let pad = (6. * f64::from(shadow.blur) * self.scale).ceil() + 2.;
        let bounds = Frame {
            x: area.columns.start as f64 - pad,
            y: area.rows.start as f64 - pad,
            width: (area.columns.end - area.columns.start) as f64 + 2. * pad,
            height: (area.rows.end - area.rows.start) as f64 + 2. * pad,
        };
        if !frame_ok(bounds) {
            return Err(Error::Geometry.into());
        }
        let bx = bounds.x.floor();
        let by = bounds.y.floor();
        let bw = (bounds.x + bounds.width).ceil() - bx;
        let bh = (bounds.y + bounds.height).ceil() - by;
        if bx.abs() >= 1e9
            || by.abs() >= 1e9
            || !(1. ..=8192.).contains(&bw)
            || !(1. ..=8192.).contains(&bh)
            || bw * bh > (16 << 20) as f64
        {
            return Err(Error::Limit.into());
        }
        let bounds_area = Area {
            columns: bx as i64..bx as i64 + bw as i64,
            rows: by as i64..by as i64 + bh as i64,
        };
        let mut stencil = body.empty();
        let body_edges = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        self.box_shadow_in(
            &mut stencil,
            &bounds_area,
            Shadow {
                shape: hole,
                blur: shadow.blur,
                color: 0xffffffff,
                ..upright
            },
            body_edges,
        )?;
        body.ink().canvas_mut().drop_alpha(stencil.ink().canvas());
        image.composite(&body, 1.)?;
        Ok(())
    }
}

#[cfg(test)]
mod parity_tests {
    use super::*;
    use crate::list::BoxShape;
    use loom_pixels::{Blur, blur, bytes, floats};

    fn ref_box_shadow(
        image: &mut PictureLayer,
        shadow: Shadow,
        scale: f64,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if shadow.inset {
            return ref_inset_shadow(image, shadow, scale, clip);
        }
        let [r, g, b, a] = shadow.color.to_be_bytes().map(|v| f32::from(v) / 255.);
        if shadow.color & 255 == 0 || !clip.positive() {
            return Ok(());
        }
        let (spread, [dx, dy]) = (f64::from(shadow.spread), shadow.offset.map(f64::from));
        let frame = Frame {
            x: shadow.shape.frame.x + dx - spread,
            y: shadow.shape.frame.y + dy - spread,
            width: shadow.shape.frame.width + 2. * spread,
            height: shadow.shape.frame.height + 2. * spread,
        };
        if !(frame.width > 0. && frame.height > 0.) {
            return Ok(());
        }
        let radii = shadow
            .shape
            .radii
            .map(|v| if v > 0. { (f64::from(v) + spread).max(0.) } else { 0. });
        let color = [b * a, g * a, r * a, a];
        let mut layer = image.empty();
        if radii == [radii[0]; 4] {
            let outer = CornerClip {
                frame,
                radius: radii[0],
                corners: [radii[0] > 0.; 4],
                smooth: shadow.shape.smooth,
            };
            let device = Affine { a: scale, d: scale, ..Affine::IDENTITY };
            layer.fill_round(outer, None, device, color)?;
        } else {
            let scaled = Frame {
                x: frame.x * scale,
                y: frame.y * scale,
                width: frame.width * scale,
                height: frame.height * scale,
            };
            let middle = [scaled.x + scaled.width / 2., scaled.y + scaled.height / 2.];
            let limit = scaled.width.min(scaled.height) / 2.;
            let whole = layer.area().clone();
            let lo_x = (scaled.x.floor() as i64 - 1).clamp(whole.columns.start, whole.columns.end);
            let hi_x = ((scaled.x + scaled.width).ceil() as i64 + 1).clamp(lo_x, whole.columns.end);
            let lo_y = (scaled.y.floor() as i64 - 1).clamp(whole.rows.start, whole.rows.end);
            let hi_y = ((scaled.y + scaled.height).ceil() as i64 + 1).clamp(lo_y, whole.rows.end);
            let mx = ((middle[0] - 0.5).ceil() as i64).clamp(lo_x, hi_x);
            let my = ((middle[1] - 0.5).ceil() as i64).clamp(lo_y, hi_y);
            let inverse = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
            let [tl, tr, br, bl] = radii.map(|v| (v * scale).min(limit));
            for (left, right, top, bottom, radius) in [
                (lo_x, mx, lo_y, my, tl),
                (mx, hi_x, lo_y, my, tr),
                (lo_x, mx, my, hi_y, bl),
                (mx, hi_x, my, hi_y, br),
            ] {
                if left >= right || top >= bottom {
                    continue;
                }
                let area = Area { columns: left..right, rows: top..bottom };
                let outer = Round {
                    middle,
                    size: [scaled.width, scaled.height],
                    radius,
                    corners: [radius > 0.; 4],
                    unit: 1.,
                    continuous: shadow.shape.smooth,
                };
                layer.ink().canvas_mut().fill(color, &round_coverage(&area, &inverse, &outer, None));
            }
        }
        if shadow.blur > 0. {
            let area = layer.area();
            let w = (area.columns.end - area.columns.start) as usize;
            let h = (area.rows.end - area.rows.start) as usize;
            let mut f = floats(layer.bgra(), w, h, w * 4).unwrap();
            let look = Blur {
                radius: shadow.blur,
                radius_y: shadow.blur,
                within: None,
                extends_edges: false,
                linear_light: false,
                size: [w as f64 / scale, h as f64 / scale],
                scale,
            };
            assert!(blur(&mut f, w, h, &look));
            let b = bytes(&f);
            let mut blurred = image.empty();
            assert!(blurred.ink().canvas_mut().replace_bytes(&b));
            layer = blurred;
        }
        let area = layer.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(())
    }

    fn ref_inset_shadow(
        image: &mut PictureLayer,
        shadow: Shadow,
        scale: f64,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if shadow.color & 255 == 0 || !clip.positive() {
            return Ok(());
        }
        let area = image.area();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let visible = clip.intersect(whole).intersect(Edges::frame(shadow.shape.frame).device(scale, false));
        if !visible.positive() {
            return Ok(());
        }
        let mut body = PictureLayer::covering(visible.points(1.))?;
        let upright = Shadow { inset: false, offset: [0.; 2], blur: 0., spread: 0., ..shadow };
        ref_box_shadow(&mut body, upright, scale, clip)?;
        let spread = f64::from(shadow.spread);
        let mut hole = shadow.shape;
        hole.frame.x += f64::from(shadow.offset[0]) + spread;
        hole.frame.y += f64::from(shadow.offset[1]) + spread;
        hole.frame.width -= 2. * spread;
        hole.frame.height -= 2. * spread;
        let grow = -shadow.spread;
        hole.radii = hole.radii.map(|radius| {
            let factor = if grow > 0. && radius < grow {
                1. + (radius / grow - 1.).powi(3)
            } else {
                1.
            };
            (radius + grow * factor).max(0.)
        });
        if hole.frame.width <= 0. || hole.frame.height <= 0. {
            image.composite(&body, 1.)?;
            return Ok(());
        }
        let area = body.area().clone();
        let pad = (6. * f64::from(shadow.blur) * scale).ceil() + 2.;
        let bounds = Frame {
            x: area.columns.start as f64 - pad,
            y: area.rows.start as f64 - pad,
            width: (area.columns.end - area.columns.start) as f64 + 2. * pad,
            height: (area.rows.end - area.rows.start) as f64 + 2. * pad,
        };
        let mut stencil = PictureLayer::covering(bounds)?;
        ref_box_shadow(
            &mut stencil,
            Shadow {
                shape: hole,
                blur: shadow.blur,
                color: 0xffffffff,
                ..upright
            },
            scale,
            Edges::frame(bounds),
        )?;
        body.ink().canvas_mut().drop_alpha(stencil.ink().canvas());
        image.composite(&body, 1.)?;
        Ok(())
    }

    #[test]
    fn randomized_box_and_inset_shadows_match_full_canvas_reference_bit_for_bit() {
        let mut seed = 0x9182_7364_55aa_cc33u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };
        let scales = [1.0, 1.25, 1.5, 2.0];
        let colors = [
            0x00000000u32,
            0x00000040,
            0x000000ff,
            0xffffff80,
            0xffffffff,
            0x80808099,
            0x3366ccaa,
            0xff442255,
        ];
        let blurs = [0.0_f32, 0.004, 0.5, 1.5, 3.5, 7.0];
        let display = crate::runtime::Display::default();
        let runtime = crate::runtime::RuntimeFrame {
            display: &display,
            resources: &(),
        };
        for case in 0..420 {
            let scale = scales[(next() as usize) % scales.len()];
            let cw = 24 + (next() % 56) as usize;
            let ch = 24 + (next() % 56) as usize;
            let x0 = ((next() % 11) as i64) - 5;
            let y0 = ((next() % 11) as i64) - 5;
            let canvas_frame = Frame {
                x: x0 as f64,
                y: y0 as f64,
                width: cw as f64,
                height: ch as f64,
            };
            let bg: Vec<u8> = (0..cw * ch)
                .flat_map(|i| {
                    let a = ((i * 31 + case * 17) % 256) as u8;
                    [
                        ((i * 5) % (usize::from(a) + 1)) as u8,
                        ((i * 11) % (usize::from(a) + 1)) as u8,
                        ((i * 17) % (usize::from(a) + 1)) as u8,
                        a,
                    ]
                })
                .collect();
            let mut expected = PictureLayer::covering(canvas_frame).unwrap();
            assert!(expected.ink().canvas_mut().replace_bytes(&bg));
            let mut actual = expected.clone();
            let fx = (x0 as f64 - 8. + (next() % (cw as u64 + 16)) as f64) / scale;
            let fy = (y0 as f64 - 8. + (next() % (ch as u64 + 16)) as f64) / scale;
            let fw = (2. + (next() % 40) as f64) / scale;
            let fh = (2. + (next() % 40) as f64) / scale;
            let radii = if next() & 1 == 0 {
                let r = (next() % 14) as f32;
                [r; 4]
            } else {
                [
                    (next() % 14) as f32,
                    (next() % 14) as f32,
                    (next() % 14) as f32,
                    (next() % 14) as f32,
                ]
            };
            let shadow = Shadow {
                shape: BoxShape {
                    frame: Frame {
                        x: fx,
                        y: fy,
                        width: fw,
                        height: fh,
                    },
                    radii,
                    smooth: (next() & 1) != 0,
                },
                offset: [
                    ((next() % 17) as f32 - 8.) * 0.5,
                    ((next() % 17) as f32 - 8.) * 0.5,
                ],
                blur: blurs[(next() as usize) % blurs.len()],
                spread: ((next() % 11) as f32 - 5.) * 0.5,
                inset: case % 3 == 0,
                color: colors[(next() as usize) % colors.len()],
            };
            let clip = match case % 5 {
                0 => Edges {
                    left: x0 as f64,
                    top: y0 as f64,
                    right: (x0 + cw as i64) as f64,
                    bottom: (y0 + ch as i64) as f64,
                },
                1 => {
                    let cl = x0 + (next() % (cw as u64 / 2).max(1)) as i64;
                    let ct = y0 + (next() % (ch as u64 / 2).max(1)) as i64;
                    Edges {
                        left: cl as f64 + 0.25,
                        top: ct as f64 + 0.75,
                        right: (cl + 4 + (next() % (cw as u64)) as i64) as f64 + 0.6,
                        bottom: (ct + 4 + (next() % (ch as u64)) as i64) as f64 + 0.4,
                    }
                }
                2 => {
                    let cl = x0 + (next() % cw as u64) as i64;
                    let ct = y0 + (next() % ch as u64) as i64;
                    Edges {
                        left: cl as f64,
                        top: ct as f64,
                        right: (cl + 1 + (next() % cw as u64) as i64) as f64,
                        bottom: (ct + 1 + (next() % ch as u64) as i64) as f64,
                    }
                }
                3 => Edges {
                    left: (x0 + cw as i64 + 5) as f64,
                    top: y0 as f64,
                    right: (x0 + cw as i64 + 20) as f64,
                    bottom: (y0 + ch as i64) as f64,
                },
                _ => Edges {
                    left: x0 as f64 - 5.,
                    top: y0 as f64 - 5.,
                    right: (x0 + cw as i64) as f64 - 7.3,
                    bottom: (y0 + ch as i64) as f64 - 9.2,
                },
            };
            let painter = Painter {
                list: crate::list::DisplayList::default(),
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
            };
            let got_res = painter.box_shadow(&mut actual, shadow, clip);
            let exp_res = ref_box_shadow(&mut expected, shadow, scale, clip);
            assert_eq!(
                got_res, exp_res,
                "result mismatch case {case} scale={scale} shadow={shadow:?} clip={clip:?}"
            );
            if got_res.is_ok() {
                assert_eq!(
                    actual.bgra(),
                    expected.bgra(),
                    "case {case} scale={scale} shadow={shadow:?} clip={clip:?}"
                );
            }
        }
    }

    #[test]
    fn non_uniform_and_nan_shadow_radii_reject_invalid_geometry() {
        let display = crate::runtime::Display::default();
        let runtime = crate::runtime::RuntimeFrame {
            display: &display,
            resources: &(),
        };
        let frame = Frame {
            x: 2.,
            y: 2.,
            width: 12.,
            height: 12.,
        };
        let clip = Edges {
            left: 0.,
            top: 0.,
            right: 24.,
            bottom: 24.,
        };
        let cases = [
            (
                1.,
                Shadow {
                    shape: BoxShape {
                        frame: Frame {
                            x: f64::NAN,
                            ..frame
                        },
                        radii: [4., 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                1.,
                Shadow {
                    shape: BoxShape {
                        frame: Frame {
                            width: 1e39,
                            ..frame
                        },
                        radii: [4., 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                f64::INFINITY,
                Shadow {
                    shape: BoxShape {
                        frame,
                        radii: [4., 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                f64::NAN,
                Shadow {
                    shape: BoxShape {
                        frame,
                        radii: [4., 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                1.,
                Shadow {
                    shape: BoxShape {
                        frame,
                        radii: [f32::INFINITY, 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                1.,
                Shadow {
                    shape: BoxShape {
                        frame,
                        radii: [f32::NAN, 4., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
            (
                1.,
                Shadow {
                    shape: BoxShape {
                        frame,
                        radii: [f32::NAN, 0., 0., 0.],
                        smooth: false,
                    },
                    offset: [0., 0.],
                    blur: 0.,
                    spread: 0.,
                    inset: false,
                    color: 0x000000ff,
                },
            ),
        ];
        for (i, (scale, shadow)) in cases.into_iter().enumerate() {
            let mut layer = PictureLayer::covering(Frame {
                x: 0.,
                y: 0.,
                width: 24.,
                height: 24.,
            })
            .unwrap();
            let painter = Painter {
                list: crate::list::DisplayList::default(),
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
            };
            assert_eq!(
                painter.box_shadow(&mut layer, shadow, clip),
                Err(Error::Geometry.into()),
                "case {i}"
            );
            assert!(layer.bgra().iter().all(|&b| b == 0), "case {i}");
        }
    }
}
