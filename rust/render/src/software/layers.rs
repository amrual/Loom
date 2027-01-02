//! The layers of a group that move or mix what its children drew.

use super::{
    PaintError, Painter, bgra,
    blur::{BlurOptions, ChannelMode, Soft, composite_buffer, composite_soft},
    corners, glass::edges, integral, packed,
};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    list::{BoxShape, Command, Cutout, Error, Layer, MAX_GROUP_DEPTH, Picture, Quad, frame_ok},
    picture_layer::PictureLayer,
    runtime::{DisplayLayer, Op, Pose, RuntimeFrame, layer_pose, rectangle, transform},
    turns::{even, turned_scale, uniform},
};
use loom_pixels::{Area, Image, Run, Runs, polygon_coverage};

fn area_frame(area: &Area) -> Frame {
    Frame {
        x: area.columns.start as f64,
        y: area.rows.start as f64,
        width: (area.columns.end - area.columns.start) as f64,
        height: (area.rows.end - area.rows.start) as f64,
    }
}

fn outward_area(rect: Edges, whole: &Area) -> Area {
    let lo_x = (rect.left.floor() as i64).clamp(whole.columns.start, whole.columns.end);
    let hi_x = (rect.right.ceil() as i64).clamp(lo_x, whole.columns.end);
    let lo_y = (rect.top.floor() as i64).clamp(whole.rows.start, whole.rows.end);
    let hi_y = (rect.bottom.ceil() as i64).clamp(lo_y, whole.rows.end);
    Area {
        columns: lo_x..hi_x,
        rows: lo_y..hi_y,
    }
}

fn intersect_area(a: &Area, b: &Area) -> Area {
    let c0 = a.columns.start.max(b.columns.start);
    let c1 = a.columns.end.min(b.columns.end).max(c0);
    let r0 = a.rows.start.max(b.rows.start);
    let r1 = a.rows.end.min(b.rows.end).max(r0);
    Area {
        columns: c0..c1,
        rows: r0..r1,
    }
}

fn union_area(a: &Area, b: &Area) -> Area {
    if a.columns.is_empty() || a.rows.is_empty() {
        return b.clone();
    }
    if b.columns.is_empty() || b.rows.is_empty() {
        return a.clone();
    }
    Area {
        columns: a.columns.start.min(b.columns.start)..a.columns.end.max(b.columns.end),
        rows: a.rows.start.min(b.rows.start)..a.rows.end.max(b.rows.end),
    }
}

#[inline(always)]
fn bilinear_u32(p00: u32, p01: u32, p10: u32, p11: u32, fx: u32, fy: u32) -> (u32, u32) {
    let both = (fx * fy + 128) >> 8;
    let w00 = 256 + both - fx - fy;
    let w01 = fx - both;
    let w10 = fy - both;
    let w11 = both;
    let lo = (p00 & 0x00ff_00ff) * w00
        + (p01 & 0x00ff_00ff) * w01
        + (p10 & 0x00ff_00ff) * w10
        + (p11 & 0x00ff_00ff) * w11;
    let hi = ((p00 >> 8) & 0x00ff_00ff) * w00
        + ((p01 >> 8) & 0x00ff_00ff) * w01
        + ((p10 >> 8) & 0x00ff_00ff) * w10
        + ((p11 >> 8) & 0x00ff_00ff) * w11;
    ((lo >> 2) & 0x3fff_3fff, (hi >> 2) & 0x3fff_3fff)
}

#[inline(always)]
fn pack_bilinear_sum(sum_lo: u32, sum_hi: u32) -> [u8; 4] {
    (((sum_lo & 0xff00_ff00) >> 8) | (sum_hi & 0xff00_ff00)).to_le_bytes()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectedSpan {
    Interior,
    Miss,
    Mixed,
}

const PROJECTED_TAPS: [[f64; 2]; 4] = [
    [0.125, 0.375],
    [-0.125, -0.375],
    [0.375, -0.125],
    [-0.375, 0.125],
];

fn classify_projected_span<const UNIT_AFFINE: bool>(
    x0: f64,
    x1: f64,
    py: f64,
    back: [[f64; 3]; 3],
    src_frame: Frame,
    max_uv: [f64; 2],
    far: [f64; 2],
) -> ProjectedSpan {
    let mut all_interior = true;
    let mut all_miss = true;
    let [b0, b1, b2] = back;
    let (sx, sy) = (src_frame.x, src_frame.y);
    for [ox, oy] in PROJECTED_TAPS {
        let (y, xa, xb) = (py + oy, x0 + ox, x1 + ox);
        if !(xa.is_finite() && xb.is_finite() && y.is_finite()) {
            return ProjectedSpan::Mixed;
        }
        let (wa, wb) = if UNIT_AFFINE {
            (1.0, 1.0)
        } else {
            (
                xa * b0[2] + y * b1[2] + b2[2],
                xb * b0[2] + y * b1[2] + b2[2],
            )
        };
        if !(wa.is_finite() && wb.is_finite() && wa > 1e-12 && wb > 1e-12) {
            return ProjectedSpan::Mixed;
        }
        let w_min = wa.min(wb);
        let max_x = xa.abs().max(xb.abs());
        let bound_u = b0[0].abs() * max_x + b1[0].abs() * y.abs() + b2[0].abs();
        let bound_v = b0[1].abs() * max_x + b1[1].abs() * y.abs() + b2[1].abs();
        let bound_w = if UNIT_AFFINE {
            1.0
        } else {
            b0[2].abs() * max_x + b1[2].abs() * y.abs() + b2[2].abs()
        };
        let limit = w_min * 1e6;
        if !(limit.is_finite() && bound_u <= limit && bound_v <= limit && bound_w <= limit) {
            return ProjectedSpan::Mixed;
        }
        let (ua, va, ub, vb) = if UNIT_AFFINE {
            (
                ((xa * b0[0] + y * b1[0] + b2[0]) - sx) * 256.,
                ((xa * b0[1] + y * b1[1] + b2[1]) - sy) * 256.,
                ((xb * b0[0] + y * b1[0] + b2[0]) - sx) * 256.,
                ((xb * b0[1] + y * b1[1] + b2[1]) - sy) * 256.,
            )
        } else {
            (
                ((xa * b0[0] + y * b1[0] + b2[0]) / wa - sx) * 256.,
                ((xa * b0[1] + y * b1[1] + b2[1]) / wa - sy) * 256.,
                ((xb * b0[0] + y * b1[0] + b2[0]) / wb - sx) * 256.,
                ((xb * b0[1] + y * b1[1] + b2[1]) / wb - sy) * 256.,
            )
        };
        if !(ua >= 256.0
            && ua <= max_uv[0]
            && ub >= 256.0
            && ub <= max_uv[0]
            && va >= 256.0
            && va <= max_uv[1]
            && vb >= 256.0
            && vb <= max_uv[1])
        {
            all_interior = false;
        }
        let out_u = (ua < -256.0 && ub < -256.0) || (ua > far[0] + 256.0 && ub > far[0] + 256.0);
        let out_v = (va < -256.0 && vb < -256.0) || (va > far[1] + 256.0 && vb > far[1] + 256.0);
        if !(out_u || out_v) {
            all_miss = false;
        }
    }
    if all_miss {
        ProjectedSpan::Miss
    } else if all_interior {
        ProjectedSpan::Interior
    } else {
        ProjectedSpan::Mixed
    }
}

fn project_interior_span<const UNIT_AFFINE: bool>(
    src: &[[u8; 4]],
    src_width: usize,
    row: &mut [[u8; 4]],
    span: std::ops::Range<usize>,
    py: f64,
    src_frame: Frame,
    dst_x: f64,
    back: [[f64; 3]; 3],
) {
    let [b0, b1, b2] = back;
    let (sx, sy) = (src_frame.x, src_frame.y);
    for ix in span {
        let px = dst_x + ix as f64 + 0.5;
        let mut ui = [0u32; 4];
        let mut vi = [0u32; 4];
        for t in 0..4 {
            let (x, y) = (px + PROJECTED_TAPS[t][0], py + PROJECTED_TAPS[t][1]);
            let (u, v) = if UNIT_AFFINE {
                (
                    ((x * b0[0] + y * b1[0] + b2[0]) - sx) * 256.,
                    ((x * b0[1] + y * b1[1] + b2[1]) - sy) * 256.,
                )
            } else {
                let w = x * b0[2] + y * b1[2] + b2[2];
                (
                    ((x * b0[0] + y * b1[0] + b2[0]) / w - sx) * 256.,
                    ((x * b0[1] + y * b1[1] + b2[1]) / w - sy) * 256.,
                )
            };
            ui[t] = (u as u32) + 128;
            vi[t] = (v as u32) + 128;
        }
        let mut sum_lo = 0x0080_0080u32;
        let mut sum_hi = 0x0080_0080u32;
        for t in 0..4 {
            let (right, below) = ((ui[t] >> 8) as usize, (vi[t] >> 8) as usize);
            let base = (below - 1) * src_width + (right - 1);
            let (tl, th) = bilinear_u32(
                u32::from_le_bytes(src[base]),
                u32::from_le_bytes(src[base + 1]),
                u32::from_le_bytes(src[base + src_width]),
                u32::from_le_bytes(src[base + src_width + 1]),
                ui[t] & 255,
                vi[t] & 255,
            );
            sum_lo += tl;
            sum_hi += th;
        }
        row[ix] = pack_bilinear_sum(sum_lo, sum_hi);
    }
}

fn project_mixed_span(
    src: &[[u8; 4]],
    src_width: usize,
    src_height: usize,
    row: &mut [[u8; 4]],
    span: std::ops::Range<usize>,
    py: f64,
    src_frame: Frame,
    dst_x: f64,
    back: [[f64; 3]; 3],
    far: [f64; 2],
) {
    let [b0, b1, b2] = back;
    let (sx, sy) = (src_frame.x, src_frame.y);
    for ix in span {
        let px = dst_x + ix as f64 + 0.5;
        let mut sum_lo = 0x0080_0080u32;
        let mut sum_hi = 0x0080_0080u32;
        let mut hit = false;
        for [ox, oy] in PROJECTED_TAPS {
            let (x, y) = (px + ox, py + oy);
            let w = x * b0[2] + y * b1[2] + b2[2];
            if !(w > 0. && w.is_finite()) {
                continue;
            }
            let u = ((x * b0[0] + y * b1[0] + b2[0]) / w - sx) * 256.;
            let v = ((x * b0[1] + y * b1[1] + b2[1]) / w - sy) * 256.;
            if !(u >= 0. && u <= far[0] && v >= 0. && v <= far[1]) {
                continue;
            }
            hit = true;
            let (ui, vi) = ((u as u32).saturating_add(128), (v as u32).saturating_add(128));
            let (right, below) = ((ui >> 8) as usize, (vi >> 8) as usize);
            let above_row = &src[below.saturating_sub(1) * src_width..][..src_width];
            let below_row = &src[below.min(src_height - 1) * src_width..][..src_width];
            let (left, right) = (right.saturating_sub(1), right.min(src_width - 1));
            let (tl, th) = bilinear_u32(
                u32::from_le_bytes(above_row[left]),
                u32::from_le_bytes(above_row[right]),
                u32::from_le_bytes(below_row[left]),
                u32::from_le_bytes(below_row[right]),
                ui & 255,
                vi & 255,
            );
            sum_lo += tl;
            sum_hi += th;
        }
        if hit {
            row[ix] = pack_bilinear_sum(sum_lo, sum_hi);
        }
    }
}

fn project_pixels_into(
    src: &[[u8; 4]],
    dst: &mut [[u8; 4]],
    src_frame: Frame,
    dst_frame: Frame,
    back: [[f64; 3]; 3],
    (columns, rows): (std::ops::Range<usize>, std::ops::Range<usize>),
    workers: usize,
) {
    let (src_width, src_height) = (src_frame.width as usize, src_frame.height as usize);
    let dst_stride = dst_frame.width as usize;
    let far = [src_frame.width * 256., src_frame.height * 256.];
    if rows.is_empty() || columns.is_empty() {
        return;
    }
    let unit_affine = back[0][2] == 0.0 && back[1][2] == 0.0 && back[2][2] == 1.0;
    let back_finite = back.iter().flatten().all(|v| v.is_finite());
    let src_len = src_width.checked_mul(src_height);
    let can_fast = back_finite
        && src_width >= 3
        && src_height >= 3
        && src_len.is_some_and(|n| src.len() >= n)
        && far[0] < u32::MAX as f64 - 256.0
        && far[1] < u32::MAX as f64 - 256.0
        && src_frame.x.is_finite()
        && src_frame.y.is_finite()
        && src_frame.x.abs() <= 1e8
        && src_frame.y.abs() <= 1e8
        && dst_frame.x.is_finite()
        && dst_frame.y.is_finite();
    let max_uv = [
        (src_width as f64 - 1.0) * 256.0 - 256.0,
        (src_height as f64 - 1.0) * 256.0 - 256.0,
    ];
    let count = rows.len().div_ceil(workers);
    let parts = dst[rows.start * dst_stride..rows.end * dst_stride].chunks_mut(count * dst_stride);
    const CHUNK: usize = 32;
    loom_pixels::share(parts.enumerate(), workers, |(part, pixels)| {
        for (iy, row) in (rows.start + part * count..).zip(pixels.chunks_exact_mut(dst_stride)) {
            let py = dst_frame.y + iy as f64 + 0.5;
            if !can_fast {
                project_mixed_span(
                    src,
                    src_width,
                    src_height,
                    row,
                    columns.clone(),
                    py,
                    src_frame,
                    dst_frame.x,
                    back,
                    far,
                );
                continue;
            }
            let src_exact = &src[..src_width * src_height];
            let mut start = columns.start;
            while start < columns.end {
                let end = (start + CHUNK).min(columns.end);
                let x0 = dst_frame.x + start as f64 + 0.5;
                let x1 = dst_frame.x + (end - 1) as f64 + 0.5;
                if unit_affine {
                    match classify_projected_span::<true>(x0, x1, py, back, src_frame, max_uv, far) {
                        ProjectedSpan::Miss => {}
                        ProjectedSpan::Interior => {
                            project_interior_span::<true>(
                                src_exact,
                                src_width,
                                row,
                                start..end,
                                py,
                                src_frame,
                                dst_frame.x,
                                back,
                            );
                        }
                        ProjectedSpan::Mixed => {
                            project_mixed_span(
                                src_exact,
                                src_width,
                                src_height,
                                row,
                                start..end,
                                py,
                                src_frame,
                                dst_frame.x,
                                back,
                                far,
                            );
                        }
                    }
                } else {
                    match classify_projected_span::<false>(x0, x1, py, back, src_frame, max_uv, far) {
                        ProjectedSpan::Miss => {}
                        ProjectedSpan::Interior => {
                            project_interior_span::<false>(
                                src_exact,
                                src_width,
                                row,
                                start..end,
                                py,
                                src_frame,
                                dst_frame.x,
                                back,
                            );
                        }
                        ProjectedSpan::Mixed => {
                            project_mixed_span(
                                src_exact,
                                src_width,
                                src_height,
                                row,
                                start..end,
                                py,
                                src_frame,
                                dst_frame.x,
                                back,
                                far,
                            );
                        }
                    }
                }
                start = end;
            }
        }
    });
}

#[cfg(test)]
fn project_pixels(
    src: &[[u8; 4]], dst: &mut [[u8; 4]], [width, height]: [usize; 2],
    [x0, y0]: [f64; 2], back: [[f64; 3]; 3],
    (columns, rows): (std::ops::Range<usize>, std::ops::Range<usize>),
    workers: usize,
) {
    let frame = Frame { x: x0, y: y0, width: width as f64, height: height as f64 };
    project_pixels_into(src, dst, frame, frame, back, (columns, rows), workers);
}

#[cfg(test)]
mod projection_row_tests {
    use super::*;
    use crate::turns::Projection;

    #[test]
    fn projected_pixels_are_identical_for_one_or_many_row_workers() {
        let (width,height) = (73usize,47usize);
        let src: Vec<[u8;4]> = (0..width*height).map(|i| {
            let alpha = (i*37) as u8;
            let part = |n| ((i*n) % (usize::from(alpha)+1)) as u8;
            [part(7),part(11),part(19),alpha]
        }).collect();
        for projection in [
            Projection([1.,0.,0.,0.,1.,0.,0.,0.,1.]),
            Projection([0.91,0.12,0.0007,-0.07,1.03,-0.0004,11.,-8.,1.]),
            Projection([-1.,0.,0.0009,0.,1.,0.001,55.,2.,1.]),
        ] {
            let back = projection.back().unwrap();
            for (columns,rows) in [(0..width,0..height),(3..51,5..37),(2..2,7..19)] {
                let mut serial = vec![[0;4]; width*height];
                let mut parallel = serial.clone();
                project_pixels(&src,&mut serial,[width,height],[-7.,4.],back,(columns.clone(),rows.clone()),1);
                project_pixels(&src,&mut parallel,[width,height],[-7.,4.],back,(columns,rows),4);
                assert_eq!(serial,parallel);
                let frame = Frame { x: -7., y: 4., width: width as f64, height: height as f64 };
                let bytes = serial.as_flattened();
                let mut old = PictureLayer::covering(frame).unwrap();
                old.draw_pixels(Image::new(bytes, width, height, width * 4).unwrap(), frame, Affine::IDENTITY, true, None, None).unwrap();
                assert_eq!(old.bgra(), bytes);
            }
        }
    }

    fn reference_project_pixels_into(
        src: &[[u8; 4]],
        dst: &mut [[u8; 4]],
        src_frame: Frame,
        dst_frame: Frame,
        back: [[f64; 3]; 3],
        (columns, rows): (std::ops::Range<usize>, std::ops::Range<usize>),
    ) {
        let (src_width, src_height) = (src_frame.width as usize, src_frame.height as usize);
        let dst_stride = dst_frame.width as usize;
        let far = [src_frame.width * 256., src_frame.height * 256.];
        let spread = |texel: [u8; 4]| -> u64 {
            let wide = u64::from(u32::from_le_bytes(texel));
            let wide = (wide | wide << 16) & 0x0000_ffff_0000_ffff;
            (wide | wide << 8) & 0x00ff_00ff_00ff_00ff
        };
        for iy in rows {
            let row = &mut dst[iy * dst_stride..(iy + 1) * dst_stride];
            let py = dst_frame.y + iy as f64 + 0.5;
            for ix in columns.clone() {
                let px = dst_frame.x + ix as f64 + 0.5;
                let mut sum = 0x0080_0080_0080_0080u64;
                let mut hit = false;
                for [ox, oy] in PROJECTED_TAPS {
                    let (x, y) = (px + ox, py + oy);
                    let w = x * back[0][2] + y * back[1][2] + back[2][2];
                    if !(w > 0. && w.is_finite()) {
                        continue;
                    }
                    let u = ((x * back[0][0] + y * back[1][0] + back[2][0]) / w - src_frame.x) * 256.;
                    let v = ((x * back[0][1] + y * back[1][1] + back[2][1]) / w - src_frame.y) * 256.;
                    if !(u >= 0. && u <= far[0] && v >= 0. && v <= far[1]) {
                        continue;
                    }
                    hit = true;
                    let (ui, vi) = ((u as u32).saturating_add(128), (v as u32).saturating_add(128));
                    let (right, below) = ((ui >> 8) as usize, (vi >> 8) as usize);
                    let above_row = &src[below.saturating_sub(1) * src_width..][..src_width];
                    let below_row = &src[below.min(src_height - 1) * src_width..][..src_width];
                    let (left, right) = (right.saturating_sub(1), right.min(src_width - 1));
                    let (fx, fy) = (ui & 255, vi & 255);
                    let both = (fx * fy + 128) >> 8;
                    let [fx, fy, both] = [fx, fy, both].map(u64::from);
                    let tap = spread(above_row[left]) * (256 + both - fx - fy)
                        + spread(above_row[right]) * (fx - both)
                        + spread(below_row[left]) * (fy - both)
                        + spread(below_row[right]) * both;
                    sum += (tap >> 2) & 0x3fff_3fff_3fff_3fff;
                }
                if hit {
                    let bytes = sum.to_le_bytes();
                    row[ix] = [bytes[1], bytes[3], bytes[5], bytes[7]];
                }
            }
        }
    }

    #[test]
    fn projected_pixels_match_reference_bit_for_bit() {
        let matrices = [
            [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            [[0.55, 0.15, 0.], [-0.15, 0.55, 0.], [12., 10., 1.]],
            [[0.866, 0.5, 0.], [-0.5, 0.866, 0.], [45., -18., 1.]],
            [[0.65, 0.08, 0.], [-0.05, 0.72, 0.], [10., 8., 2.5]],
            [[0.91, 0.12, 0.002], [-0.07, 1.03, -0.001], [11., -8., 1.]],
            [[0.4, 0.05, 0.0005], [-0.03, 0.45, 0.0004], [20., 16., 1.]],
            [[1.0, 0.0, 0.04], [0.0, 1.0, 0.0], [-20., 0., -0.5]],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [5000., 5000., 1.]],
            [[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            [[1e-3, 0.0, 0.0], [0.0, 1e-3, 0.0], [1e-4, 1e-4, 1e-6]],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1e10, 0.0, 1.0]],
        ];
        for (sw, sh) in [(1, 1), (2, 2), (3, 3), (73, 47), (129, 97)] {
            let src: Vec<[u8; 4]> = (0..sw * sh)
                .map(|i| {
                    let x = (i as u64)
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    [(x >> 8) as u8, (x >> 16) as u8, (x >> 24) as u8, (x >> 32) as u8]
                })
                .collect();
            let (dw, dh) = (81usize, 53usize);
            for (src_frame, dst_frame) in [
                (
                    Frame { x: 0., y: 0., width: sw as f64, height: sh as f64 },
                    Frame { x: 0., y: 0., width: dw as f64, height: dh as f64 },
                ),
                (
                    Frame { x: -13., y: 7., width: sw as f64, height: sh as f64 },
                    Frame { x: -9., y: 3., width: dw as f64, height: dh as f64 },
                ),
            ] {
                for back in matrices {
                    for (cols, rows) in [(0..dw, 0..dh), (5..77, 4..49)] {
                        let sentinel = [0x11, 0x22, 0x33, 0x44];
                        let mut actual = vec![sentinel; dw * dh];
                        let mut expected = actual.clone();
                        reference_project_pixels_into(
                            &src,
                            &mut expected,
                            src_frame,
                            dst_frame,
                            back,
                            (cols.clone(), rows.clone()),
                        );
                        project_pixels_into(
                            &src,
                            &mut actual,
                            src_frame,
                            dst_frame,
                            back,
                            (cols, rows),
                            4,
                        );
                        assert_eq!(actual, expected, "{sw}x{sh} {back:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn classify_projected_span_rejects_cancellation_and_limit_overflow() {
        let miss_src = Frame { x: 99_999_997.891_777_02, y: 0.0, width: 10.0, height: 10.0 };
        let miss_dst = Frame { x: 0.0, y: 10_000_000.0, width: 32.0, height: 1.0 };
        let miss_back = [
            [0.048_068_260_420_607_474, 0.0, 2.375_161_980_252_817e-10],
            [0.0, 0.0, 6.710_886_232_227_844],
            [134_217_727.462_147_68, 5.0, -67_108_862.657_822_68],
        ];
        assert!(matches!(
            classify_projected_span::<false>(
                0.5,
                31.5,
                10_000_000.625,
                miss_back,
                miss_src,
                [(10.0 - 1.0) * 256.0 - 256.0; 2],
                [2560.0; 2],
            ),
            ProjectedSpan::Mixed
        ));
        let src = vec![[10u8, 20, 30, 255]; 100];
        let mut actual = vec![[0u8; 4]; 32];
        let mut expected = actual.clone();
        reference_project_pixels_into(&src, &mut expected, miss_src, miss_dst, miss_back, (0..32, 0..1));
        project_pixels_into(&src, &mut actual, miss_src, miss_dst, miss_back, (0..32, 0..1), 1);
        assert_eq!(actual, expected);

        let py = 1e14 + 0.625;
        let b12 = 2f64.powi(26) / (py - 0.375);
        let b22 = -(2f64.powi(26)) + 1.342_177_32;
        let interior_back = [
            [-0.048_068_260_420_607_474, 0.0, 2.375_161_980_252_817e-10],
            [0.0, 0.0, b12],
            [-134_217_727.462_147_68, 10.0 * 1.342_177_32, b22],
        ];
        let interior_src = Frame { x: -100_000_002.0, y: 0.0, width: 100.0, height: 100.0 };
        let interior_dst = Frame { x: 0.0, y: 1e14, width: 32.0, height: 1.0 };
        assert!(matches!(
            classify_projected_span::<false>(
                0.5,
                31.5,
                py,
                interior_back,
                interior_src,
                [(100.0 - 1.0) * 256.0 - 256.0; 2],
                [25_600.0; 2],
            ),
            ProjectedSpan::Mixed
        ));
        let src_100 = vec![[40u8, 50, 60, 255]; 100 * 100];
        let mut actual_in = vec![[0u8; 4]; 32];
        let mut expected_in = actual_in.clone();
        reference_project_pixels_into(
            &src_100,
            &mut expected_in,
            interior_src,
            interior_dst,
            interior_back,
            (0..32, 0..1),
        );
        project_pixels_into(
            &src_100,
            &mut actual_in,
            interior_src,
            interior_dst,
            interior_back,
            (0..32, 0..1),
            1,
        );
        assert_eq!(actual_in, expected_in);

        let overflow_back = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1e305],
        ];
        assert!(matches!(
            classify_projected_span::<false>(
                0.5,
                31.5,
                0.5,
                overflow_back,
                Frame { x: 0.0, y: 0.0, width: 100.0, height: 100.0 },
                [(100.0 - 1.0) * 256.0 - 256.0; 2],
                [25_600.0; 2],
            ),
            ProjectedSpan::Mixed
        ));
    }

    #[test]
    fn bilinear_u32_matches_u64_on_extreme_corners() {
        let spread = |texel: u32| -> u64 {
            let wide = u64::from(texel);
            let wide = (wide | wide << 16) & 0x0000_ffff_0000_ffff;
            (wide | wide << 8) & 0x00ff_00ff_00ff_00ff
        };
        let corners = [0x0000_0000u32, 0xffff_ffffu32, 0xff00_ff00u32, 0x00ff_00ffu32, 0x1234_5678u32];
        for p00 in corners {
            for p01 in corners {
                for p10 in [0x0000_0000u32, 0xffff_ffffu32, 0xa5b4_c3d2u32] {
                    for p11 in [0x0000_0000u32, 0xffff_ffffu32, 0x7f80_fe01u32] {
                        for fx in [0u32, 1, 127, 128, 254, 255] {
                            for fy in [0u32, 1, 127, 128, 254, 255] {
                                let (lo, hi) = bilinear_u32(p00, p01, p10, p11, fx, fy);
                                let both = (fx * fy + 128) >> 8;
                                let [fxl, fyl, bothl] = [fx, fy, both].map(u64::from);
                                let tap = spread(p00) * (256 + bothl - fxl - fyl)
                                    + spread(p01) * (fxl - bothl)
                                    + spread(p10) * (fyl - bothl)
                                    + spread(p11) * bothl;
                                let expected = (tap >> 2) & 0x3fff_3fff_3fff_3fff;
                                let eb = expected.to_le_bytes();
                                let lb = lo.to_le_bytes();
                                let hb = hi.to_le_bytes();
                                assert_eq!(
                                    [lb[0], lb[1], hb[0], hb[1], lb[2], lb[3], hb[2], hb[3]],
                                    eb,
                                    "{p00:08x} {p01:08x} {p10:08x} {p11:08x} {fx} {fy}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn axis_aligned(t: Affine) -> bool {
    t.b.abs() < 1e-9 && t.c.abs() < 1e-9 || t.a.abs() < 1e-9 && t.d.abs() < 1e-9
}

fn needs_raster(t: Affine, ops: &[Op], scale: f64, clip: Edges) -> bool {
    if even(t) {
        return ops.iter().any(|op| matches!(op, Op::Vector { .. }));
    }
    if !integral(clip) {
        return true;
    }
    ops.iter().any(|op| match op {
        Op::Fill {
            radius, ellipse, ..
        } => *radius != 0. || *ellipse,
        Op::Stroke { frame, radius, .. } => {
            *radius != 0.
                || !axis_aligned(t)
                || !uniform(t)
                || crate::clip::off_grid(t.bounds(*frame), scale)
        }
        _ => true,
    })
}

fn section(points: &[[f32; 2]; 4], axis: usize, at: f32) -> [f32; 2] {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for i in 0..4 {
        let (a, b) = (points[i], points[(i + 1) % 4]);
        if (a[axis] <= at) != (b[axis] <= at) {
            let t = (at - a[axis]) / (b[axis] - a[axis]);
            let other = 1 - axis;
            let edge = a[other] + (b[other] - a[other]) * t;
            low = low.min(edge);
            high = high.max(edge);
        }
    }
    [low, high]
}

fn edge_coverage([low, high]: [f32; 2], pixel: f32) -> (f32, f32) {
    let [a, b] = [low, high].map(|edge| (edge - pixel).clamp(0., 1.));
    let weight = 1. - 2. * (a - 0.5).abs().min((b - 0.5).abs());
    ((b - a).max(0.), weight)
}

fn op_bounds(ops: &[Op]) -> Edges {
    ops.iter()
        .map(|op| Edges::frame(op.frame()))
        .reduce(Edges::union)
        .unwrap_or_default()
}

fn cut_region(image: &mut PictureLayer, layer: &mut PictureLayer, area: &Area, mode: Cutout) {
    image.ink().canvas_mut().combine_pixels(area, layer.ink().canvas(), |under, over| {
        let scaled = |value: u8, by: u8| ((u32::from(value) * u32::from(255 - by) + 127) / 255) as u8;
        match mode {
            Cutout::SourceOut => over.map(|value| scaled(value, under[3])),
            Cutout::DestinationOut | Cutout::Copy => under.map(|value| scaled(value, over[3])),
        }
    });
}

impl<'a> Painter<'a> {
    pub(super) fn own_pose(&self, layer: &DisplayLayer) -> Pose {
        let runtime = self.runtime;
        if self.placed && runtime.display.surface().is_none() {
            return Pose::default();
        }
        runtime.resources.layout().map_or_else(Pose::default, |layout| layer_pose(layout, layer))
    }

    pub(super) fn display_layer(
        &self,
        image: &mut PictureLayer,
        index: usize,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let display = self.runtime.display;
        let layer = &display.layers[index];
        if layer.opacity <= 0. {
            return Ok(());
        }
        let ops = display.ops(index);
        let layout = self.runtime.resources.layout();
        let clip = clip.intersect(self.clip_edges(self.moved.bounds(layer.clip), layout.is_some()));
        let page = self.runtime.hosted(layer.instance);
        let bitmap = if page.is_none() {
            self.runtime.hosted_picture(layer.instance)
        } else {
            None
        };
        let hosted = page.is_some() || bitmap.is_some();
        if ops.is_empty() {
            if let Some(page) = page {
                return self.hosted(image, layer, page, clip);
            }
            if bitmap.is_none() {
                return Ok(());
            }
        }
        let pose = self.own_pose(layer);
        let placed = pose != Pose::default() || self.moved != Affine::IDENTITY;
        let place = if placed {
            Some(transform(layer.frame, pose)?.then(self.moved))
        } else {
            None
        };
        if place.is_some_and(|t| !even(t) && t.inverse().is_none()) {
            return Ok(());
        }
        let holds = bitmap.is_some() || ops.iter().any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }));
        let between = |t: Affine| {
            holds && even(t) && self.runtime.resources.layout().is_some_and(|layout| {
                crate::clip::fractional_layer(layout, layer.element, t.bounds(layer.frame), self.scale)
            })
        };
        let turn = place
            .filter(|&t| needs_raster(t, ops, self.scale, clip) || bitmap.is_some() && !even(t))
            .or_else(|| Some(place.unwrap_or(Affine::IDENTITY)).filter(|&t| between(t)));
        let draw = |image: &mut PictureLayer, layer: &DisplayLayer, clip| {
            if let Some(t) = turn {
                self.turned_layer(image, layer, ops, bitmap, t, clip)?;
            } else {
                self.layer_ops(image, layer, ops, clip, place)?;
            }
            if let Some(page) = page {
                self.hosted(image, layer, page, clip)?;
            } else if let Some(mut picture) = bitmap.filter(|_| turn.is_none()) {
                picture.opacity *= layer.opacity as f32;
                self.picture(image, place.map_or(picture, |t| picture.transformed(t)), clip)?;
            }
            Ok(())
        };
        let group =
            layer.opacity < 1. && (ops.len() > 1 && turn.is_none() || !ops.is_empty() && (page.is_some() || bitmap.is_some() && turn.is_none()));
        if !group {
            return draw(image, layer, clip);
        }
        let bounds = if ops
            .iter()
            .any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }))
            || hosted
        {
            clip
        } else {
            let frame = op_bounds(ops).points(1.);
            let placed = place.map_or(frame, |t| t.bounds(frame));
            clip.intersect(Edges::frame(placed).device(self.scale, true))
        };
        if !bounds.positive() {
            return draw(image, layer, Edges::default());
        }
        let mut group = PictureLayer::covering(bounds.points(1.))?;
        let opaque = DisplayLayer {
            opacity: 1.,
            ..*layer
        };
        draw(&mut group, &opaque, clip)?;
        image.composite(&group, layer.opacity as f32)?;
        Ok(())
    }

    fn turned_layer(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        ops: &[Op],
        bitmap: Option<Picture>,
        t: Affine,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let size = turned_scale(t);
        let holds = bitmap.is_some() || ops.iter().any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }));
        let moved = holds.then(|| Affine { tx: -layer.frame.x, ty: -layer.frame.y, ..Affine::IDENTITY });
        let corner = moved.map_or((0., 0.), |_| (layer.frame.x, layer.frame.y));
        let (tx, ty) = t.apply(corner.0, corner.1);
        let device = Affine {
            a: t.a / size,
            b: t.b / size,
            c: t.c / size,
            d: t.d / size,
            tx: tx * self.scale,
            ty: ty * self.scale,
        };
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let behind = super::Behind {
            layer: &*image,
            place: device,
            parent: self.behind,
        };
        let painter = Painter {
            scale: self.scale * size,
            transformed: self.transformed || holds,
            ..self.under(&behind)
        };
        let mut bounds = op_bounds(ops);
        if let Some(picture) = bitmap {
            bounds = bounds.union(Edges::frame(picture.shape.frame));
        }
        if let Some(moved) = moved {
            bounds = Edges::frame(moved.bounds(bounds.points(1.)));
        }
        let mut bounds = bounds.device(painter.scale, true);
        if !bounds.positive() || !clip.positive() {
            return self.layer_ops(image, layer, ops, Edges::default(), moved);
        }
        if holds {
            let spare = bounds.bottom - bounds.top;
            bounds = Edges {
                left: bounds.left - spare,
                top: bounds.top - spare,
                right: bounds.right + spare,
                bottom: bounds.bottom + spare,
            }
            .outward();
        }
        let opaque = DisplayLayer {
            opacity: 1.,
            ..*layer
        };
        let mut source = PictureLayer::covering(bounds.points(1.))?;
        painter.layer_ops(&mut source, &opaque, ops, bounds, moved)?;
        if let (Some(picture), Some(moved)) = (bitmap, moved) {
            painter.picture(&mut source, picture.transformed(moved), bounds)?;
        }
        let shifted = holds && even(device) && device.a == 1.;
        Self::turned_pixels(image, device, &source, clip, layer.opacity as f32, shifted)
    }

    fn layer_ops(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        ops: &[Op],
        clip: Edges,
        transform: Option<Affine>,
    ) -> Result<(), PaintError> {
        let moved = transform.unwrap_or(Affine::IDENTITY);
        for &op in ops {
            let mut quad = match op {
                Op::Picture { frame, radius } => {
                    Self { moved, ..*self }.placed_picture(image, layer, frame, radius, clip)?;
                    continue;
                }
                Op::Text {
                    frame,
                    color,
                    align,
                } => {
                    Self { moved, ..*self }.text(image, layer, frame, color, align, clip)?;
                    continue;
                }
                Op::Vector { frame, picture, color, tint } => {
                    let zoom = moved.a;
                    let frame = Frame { x: frame.x + moved.tx / zoom, y: frame.y + moved.ty / zoom, ..frame };
                    Self { scale: self.scale * zoom, ..*self }
                        .vector(image, layer, Op::Vector { frame, picture, color, tint }, clip)?;
                    continue;
                }
                Op::Corners { frame, color } => {
                    let (radii, smooth) = self.runtime.resources.corners(layer)?;
                    if !radii.iter().all(|r| r.is_finite() && *r >= 0.) {
                        return Err(Error::Geometry.into());
                    }
                    Quad {
                        shape: BoxShape {
                            frame,
                            radii,
                            smooth,
                        },
                        color: packed(color, layer.opacity),
                        ..Default::default()
                    }
                }
                Op::Fill { .. } | Op::Stroke { .. } => {
                    rectangle(op, layer.opacity).ok_or(Error::Geometry)?
                }
            };
            if let Some(t) = transform {
                let bounds = t.bounds(quad.shape.frame);
                let straight = t.straight();
                if !straight && (!axis_aligned(t) || crate::clip::off_grid(bounds, self.scale)) {
                    self.angled_fill(
                        image,
                        quad,
                        t,
                        clip.intersect(Edges::frame(bounds).device(self.scale, true)),
                    )?;
                    continue;
                }
                quad = quad.transformed(t);
                if !quad.shape.valid() || !quad.border.is_finite() {
                    return Err(Error::Geometry.into());
                }
                if straight && quad.shape.radii == [0.; 4] && !self.rounded_clip {
                    let exact =
                        self.runtime.resources.layout().is_some_and(|layout| {
                            crate::clip::is_fractional(layout, layer.element)
                        });
                    let rect = Edges::frame(quad.shape.frame).device(self.scale, exact);
                    self.straight(image, quad, rect, clip)?;
                    continue;
                }
            } else if !self.transformed && self.runtime.resources.layout().is_some_and(|layout| !layout.is_fractional(layer.element)) {
                quad = quad.on_pixels(self.scale);
            }
            self.quad(image, quad, clip)?;
        }
        Ok(())
    }

    fn angled_fill(
        &self,
        image: &mut PictureLayer,
        quad: Quad,
        t: Affine,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if !clip.positive() || quad.color & 255 == 0 {
            return Ok(());
        }
        let Edges {
            left,
            top,
            right,
            bottom,
        } = Edges::frame(quad.shape.frame);
        let points = [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| {
            let (x, y) = t.apply(x, y);
            [x, y].map(|v| v as f32 * self.scale as f32)
        });
        if !points.iter().flatten().all(|v| v.is_finite()) {
            return Err(Error::Geometry.into());
        }
        let mut coverage = Runs {
            top: clip.top.floor() as i64,
            ..Default::default()
        };
        let mut above = section(&points, 1, coverage.top as f32);
        for row in coverage.top..clip.bottom.ceil() as i64 {
            let y = row as f32;
            let below = section(&points, 1, y + 1.);
            let across = section(&points, 1, y + 0.5);
            let mut first = above[0].min(below[0]);
            let mut last = above[1].max(below[1]);
            for [x, v] in points {
                if y <= v && v <= y + 1. {
                    first = first.min(x);
                    last = last.max(x);
                }
            }
            let mut start = (first.floor() as i64).max(clip.left.floor() as i64);
            let stop = (last.ceil() as i64).min(clip.right.ceil() as i64);
            let full = above[0].max(below[0]).ceil() as i64..above[1].min(below[1]).floor() as i64;
            while start < stop {
                let (end, value) = if full.contains(&start) {
                    (full.end.min(stop), 1.)
                } else {
                    let x = start as f32;
                    let (h, a) = edge_coverage(across, x);
                    let (v, b) = edge_coverage(section(&points, 0, x + 0.5), y);
                    let blend = (h * a + v * b) / (a + b).max(1. / 65536.);
                    (start + 1, blend.max(h.min(v)))
                };
                if value > 0. {
                    coverage.runs.push(Run { start, end, value });
                }
                start = end;
            }
            coverage.ends.push(coverage.runs.len());
            above = below;
        }
        image.ink().canvas_mut().fill(bgra(quad.color), &coverage);
        Ok(())
    }

    /// The page a layer hosts: its layers are drawn upright into a layer of
    /// the size of the host's frame, which is laid on the picture at the
    /// frame's corner with the opacity of the host and cut by the frame and
    /// by `clip`. A corner between device pixels is refused, as the window
    /// draws the page there with edges of partial coverage.
    pub(super) fn hosted(
        &self,
        image: &mut PictureLayer,
        host: &DisplayLayer,
        page: RuntimeFrame<'a>,
        clip: Edges,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.depth >= MAX_GROUP_DEPTH {
            return Err(Error::Limit.into());
        }
        let pose = if self.transformed {
            Pose::default()
        } else {
            self.runtime
                .resources
                .layout()
                .map_or(Pose::default(), |layout| layer_pose(layout, host))
        };
        let transformed = pose != Pose::default();
        crate::runtime::Input::Runtime(page).validate()?;
        let place = Edges::frame(host.frame).device(self.scale, true);
        if !crate::list::frame_ok(place.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let device = if transformed {
            let t = crate::runtime::transform(host.frame, pose)?;
            let device = Affine {
                tx: t.tx * self.scale,
                ty: t.ty * self.scale,
                ..t
            };
            if !device.is_finite() {
                return Err(Error::Geometry.into());
            }
            device
        } else {
            Affine::IDENTITY
        };
        let bounds = if transformed {
            Edges::frame(device.bounds(place.points(1.)))
        } else {
            place
        };
        let visible = clip.intersect(bounds);
        if !visible.positive()
            || host.opacity <= 0.
            || (page.display.drawing().is_none() && page.display.layers.is_empty())
        {
            return Ok(());
        }
        if !transformed && !self.transformed && !integral(place) {
            return Err(Unsupported("hosted content between pixels"));
        }
        let size = Frame {
            x: 0.,
            y: 0.,
            width: place.right - place.left,
            height: place.bottom - place.top,
        };
        if size.width <= 0. || size.height <= 0. {
            return Ok(());
        }
        let mut content = PictureLayer::covering(size)?;
        let whole = Edges {
            left: 0.,
            top: 0.,
            right: size.width,
            bottom: size.height,
        };
        if let Some(scene) = page.display.drawing() {
            let viewport = Frame {
                x: 0.,
                y: 0.,
                width: host.frame.width,
                height: host.frame.height,
            };
            let drawing = crate::scene_drawing::SceneDrawing::new(
                scene,
                viewport,
                page.resources,
                page.display,
            )?;
            Painter {
                list: drawing.list(),
                runtime: drawing.frame(page),
                glyphs: self.glyphs,
                pictures: self.pictures,
                shades: self.shades,
                scale: self.scale,
                page_scale: self.page_scale,
                fade: self.fade,
                effects: self.effects,
                rounded_clip: self.rounded_clip,
                transformed: self.transformed,
                placed: self.placed,
                moved: Affine::IDENTITY,
                projected: self.projected,
                depth: self.depth + 1,
                flat_frost: self.flat_frost,
                behind: self.behind,
            }
            .draw(&mut content, drawing.list().commands, whole)?;
        } else {
            let commands = [Command::Layers(crate::TableRange {
                start: 0,
                count: page.display.layers.len() as u32,
            })];
            Self {
                list: Default::default(),
                runtime: page,
                depth: self.depth + 1,
                ..*self
            }
            .draw(&mut content, &commands, whole)?;
        }
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let pixels = Image::new(content.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
        let image_edges = edges(image.area());
        let vis = visible.intersect(image_edges);
        if !vis.positive() {
            return Ok(());
        }
        if !transformed && integral(place) && integral(vis) && host.opacity == 1. {
            let c0 = (vis.left - place.left) as usize;
            let c1 = (vis.right - place.left) as usize;
            let r0 = (vis.top - place.top) as usize;
            let r1 = (vis.bottom - place.top) as usize;
            if c1 <= width && r1 <= height
                && let Some(cropped) = pixels.part(c0..c1, r0..r1)
            {
                image
                    .ink()
                    .composite(&cropped, vis.left as i64, vis.top as i64);
                return Ok(());
            }
        }
        let vis_area = outward_area(vis, image.area());
        if vis_area.columns.is_empty() || vis_area.rows.is_empty() {
            return Ok(());
        }
        let mut shown = PictureLayer::covering(area_frame(&vis_area))?;
        let at = Affine {
            tx: place.left,
            ty: place.top,
            ..Affine::IDENTITY
        }
        .then(device);
        let source_frame = Frame {
            x: 0.,
            y: 0.,
            width: width as f64,
            height: height as f64,
        };
        shown.draw_pixels(pixels, source_frame, at, !transformed, None, None)?;
        let shown_edges = edges(shown.area());
        if clip.intersect(shown_edges) != shown_edges {
            let coverage = polygon_coverage(&[corners(clip.intersect(shown_edges))], false, shown.area());
            shown.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&shown, host.opacity as f32)?;
        Ok(())
    }

    /// `Layer::Transform`: the children are drawn upright into a layer of
    /// their own, and the layer is laid on the picture through the matrix,
    /// sampled bilinearly, with the edge of the layer smoothed. The matrix is
    /// in points, so its shift is scaled; what the matrix throws out of `clip`
    /// is cut. A matrix that cannot be inverted shows nothing.
    pub(super) fn turned(
        &self,
        image: &mut PictureLayer,
        t: Affine,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let placed = |size: f64| Affine {
            a: t.a / size,
            b: t.b / size,
            c: t.c / size,
            d: t.d / size,
            tx: t.tx * self.scale,
            ty: t.ty * self.scale,
        };
        let page = edges(image.area()).points(1.);
        let layer = |size| {
            let seen = Edges::frame(placed(size).inverse()?.bounds(page));
            let around = Edges { left: seen.left - 2., top: seen.top - 2., right: seen.right + 2., bottom: seen.bottom + 2. };
            PictureLayer::covering(around.points(1.)).ok()
        };
        let upright = t.b.abs() < 1e-9 && t.c.abs() < 1e-9;
        let kept = |side: f64| (side.abs() - 1.).abs() < 1e-9;
        let size = match upright {
            true if kept(t.a) || kept(t.d) => 1.,
            true => turned_scale(t).max(1.),
            false => turned_scale(t),
        };
        let (size, mut content) = match layer(size) {
            Some(content) => (size, content),
            None => (1., image.empty()),
        };
        let device = placed(size);
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let whole = edges(content.area());
        let behind = super::Behind { layer: &*image, place: device, parent: self.behind };
        Painter { scale: self.scale * size, ..self.under(&behind) }.draw(&mut content, children, whole)?;
        Self::turned_pixels(image, device, &content, clip, 1., false)
    }

    pub(super) fn turned_pixels(
        image: &mut PictureLayer,
        device: Affine,
        content: &PictureLayer,
        clip: Edges,
        opacity: f32,
        shifted: bool,
    ) -> Result<(), PaintError> {
        let frame = area_frame(content.area());
        let placed = Edges::frame(device.bounds(frame));
        let mut part = clip.intersect(placed);
        if !part.positive() {
            return Ok(());
        }
        if !shifted && (0. ..=1.).contains(&opacity) && PictureLayer::dimensions(part.points(1.)).is_ok() {
            let on_pixels = device.a == 1.
                && device.d.abs() == 1.
                && device.b == 0.
                && device.c == 0.
                && device.tx.fract() == 0.
                && device.ty.fract() == 0.
                && integral(clip);
            let used = edges(content.used());
            let reach = if on_pixels || !used.positive() { 0. } else { 1. };
            let around = Edges {
                left: used.left - reach,
                top: used.top - reach,
                right: used.right + reach,
                bottom: used.bottom + reach,
            };
            let used = part.intersect(Edges::frame(device.bounds(around.points(1.))));
            if !used.positive() {
                return Ok(());
            }
            if PictureLayer::dimensions(used.points(1.)).is_ok() {
                part = used;
            }
            if on_pixels && device.d == 1. && opacity == 1. {
                let area = Area {
                    columns: placed.left as i64..placed.right as i64,
                    rows: placed.top as i64..placed.bottom as i64,
                };
                composite_buffer(image, content.bgra(), &area, part)?;
                return Ok(());
            }
        }
        let mut turned = PictureLayer::covering(part.points(1.))?;
        let pixels = content.image().ok_or(Error::Geometry)?;
        if shifted {
            let Edges { left, top, right, bottom } = placed;
            let place = [left, top, right, bottom].map(|edge| edge as f32);
            let area = turned.area().clone();
            turned.ink().canvas_mut().draw_bilinear(pixels, &area, place, 1.);
        } else {
            turned.draw_pixels(pixels, frame, device, false, None, None)?;
        }
        if !integral(clip) {
            let coverage = polygon_coverage(&[corners(clip)], false, turned.area());
            turned.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&turned, opacity)?;
        Ok(())
    }

    fn local_bounds(&self, mut commands: &[Command], whole: &Area, pad: i64) -> Option<Area> {
        if self.shades.is_some() || !self.scale.is_finite() || !self.moved.is_finite() {
            return None;
        }
        let mut bounds: Option<Area> = None;
        let include = |bounds: &mut Option<Area>, rect: Edges, extra: f64| -> Option<()> {
            if ![rect.left, rect.top, rect.right, rect.bottom]
                .into_iter()
                .all(f64::is_finite)
            {
                return None;
            }
            let grown = Edges {
                left: rect.left - extra,
                top: rect.top - extra,
                right: rect.right + extra,
                bottom: rect.bottom + extra,
            };
            let area = outward_area(grown, whole);
            *bounds = Some(match bounds.take() {
                Some(cur) => union_area(&cur, &area),
                None => area,
            });
            Some(())
        };
        while let Some((&command, rest)) = commands.split_first() {
            commands = rest;
            match command {
                Command::Quad(i) => {
                    let quad = self.list.quads.get(i as usize)?.transformed(self.moved);
                    if !quad.shape.valid() || !quad.border.is_finite() || quad.shape.needs_contour() {
                        return None;
                    }
                    let rect = Edges::frame(quad.shape.frame).device(self.scale, false);
                    include(&mut bounds, rect, 2. + pad as f64)?;
                }
                Command::GradientPicture(i) => {
                    let mut picture = *self.list.gradients.get(i as usize)?;
                    picture.shape = picture.shape.transformed(self.moved);
                    if !picture.shape.valid() || picture.shape.needs_contour() {
                        return None;
                    }
                    let rect = Edges::frame(picture.shape.frame).device(self.scale, false);
                    include(&mut bounds, rect, 2. + pad as f64)?;
                }
                Command::Shadow(i) => {
                    let shadow = self.list.shadows.get(i as usize)?.transformed(self.moved);
                    if !shadow.shape.valid()
                        || !shadow.blur.is_finite()
                        || !shadow.spread.is_finite()
                        || !shadow.offset[0].is_finite()
                        || !shadow.offset[1].is_finite()
                    {
                        return None;
                    }
                    if shadow.inset {
                        let rect = Edges::frame(shadow.shape.frame).device(self.scale, false);
                        include(&mut bounds, rect, 2. + pad as f64)?;
                    } else {
                        let spread = f64::from(shadow.spread);
                        let frame = Frame {
                            x: shadow.shape.frame.x + f64::from(shadow.offset[0]) - spread,
                            y: shadow.shape.frame.y + f64::from(shadow.offset[1]) - spread,
                            width: shadow.shape.frame.width + 2. * spread,
                            height: shadow.shape.frame.height + 2. * spread,
                        };
                        if !frame_ok(frame) {
                            return None;
                        }
                        let rect = Edges::frame(frame).device(self.scale, false);
                        if shadow.blur > 0. {
                            return None;
                        }
                        include(&mut bounds, rect, 2. + pad as f64)?;
                    }
                }
                Command::Group { layer, children } => {
                    let count = children as usize;
                    if count > rest.len() {
                        return None;
                    }
                    let (group, tail) = rest.split_at(count);
                    commands = tail;
                    let layer = *self.list.layers.get(layer as usize)?;
                    match layer {
                        Layer::Clip(_)
                        | Layer::RoundedClip(_)
                        | Layer::Opacity(_)
                        | Layer::Composite(_)
                        | Layer::Blend { .. }
                        | Layer::Mask { .. }
                        | Layer::CrossFade { .. }
                        | Layer::Strips { .. }
                        | Layer::Cut { .. } => {
                            let sub = self.local_bounds(group, whole, pad)?;
                            bounds = Some(match bounds.take() {
                                Some(cur) => union_area(&cur, &sub),
                                None => sub,
                            });
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        Some(bounds.unwrap_or(Area {
            columns: whole.columns.start..whole.columns.start,
            rows: whole.rows.start..whole.rows.start,
        }))
    }

    pub(super) fn isolated(&self, image: &PictureLayer, children: &[Command]) -> Result<(PictureLayer, Edges), PaintError> {
        let mut content = image.empty();
        let area = content.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let behind = super::Behind {
            layer: image,
            place: Affine::IDENTITY,
            parent: self.behind,
        };
        self.under(&behind).draw(&mut content, children, whole)?;
        Ok((content, whole))
    }

    fn isolated_pair(
        &self,
        image: &PictureLayer,
        children: &[Command],
        split: u32,
        second_fade: f32,
    ) -> Result<(PictureLayer, PictureLayer, Edges), PaintError> {
        let (a, b) = children.split_at((split as usize).min(children.len()));
        let mut first = self.local_bounds(children, image.area(), 0)
            .and_then(|area| PictureLayer::covering(area_frame(&area)).ok())
            .unwrap_or_else(|| image.empty());
        let whole = edges(first.area());
        let behind = super::Behind { layer: image, place: Affine::IDENTITY, parent: self.behind };
        let mut painter = self.under(&behind);
        painter.draw(&mut first, a, whole)?;
        let mut second = first.empty();
        painter.fade = second_fade;
        painter.draw(&mut second, b, whole)?;
        Ok((first, second, whole))
    }

    pub(super) fn isolated_bounded(
        &self,
        image: &PictureLayer,
        children: &[Command],
        pad: i64,
    ) -> Result<Option<(PictureLayer, Edges)>, PaintError> {
        let whole_area = image.area();
        if let Some(area) = self.local_bounds(children, whole_area, pad) {
            if area.columns.is_empty() || area.rows.is_empty() {
                return Ok(None);
            }
            let whole = edges(&area);
            let mut content = PictureLayer::covering(area_frame(&area))?;
            let behind = super::Behind {
                layer: image,
                place: Affine::IDENTITY,
                parent: self.behind,
            };
            self.under(&behind).draw(&mut content, children, whole)?;
            return Ok(Some((content, whole)));
        }
        self.isolated(image, children).map(Some)
    }

    pub(super) fn blurred(
        &self,
        image: &mut PictureLayer,
        sigma: f32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if sigma <= 0. || children.is_empty() || !clip.positive() {
            return self.draw(image, children, if sigma <= 0. { clip } else { Edges::default() });
        }
        let whole_area = image.area().clone();
        let whole = edges(&whole_area);
        let visible = clip.intersect(whole);
        if !visible.positive() {
            return Ok(());
        }
        let Some((content, _)) = self.isolated_bounded(image, children, 0)? else {
            return Ok(());
        };
        let vis_area = outward_area(visible, &whole_area);
        if let Some(soft) = Soft::new_in(
            &content,
            &whole_area,
            sigma,
            self.scale,
            Some(&vis_area),
            BlurOptions { interpolate: false, mode: ChannelMode::Rgba, alpha_scale: 1.0 },
            |_| (),
        )? {
            composite_soft(image, &soft, clip)?;
        }
        Ok(())
    }

    /// Lays a layer drawn for the whole picture on it, cut by the clip.
    fn lay(&self, image: &mut PictureLayer, mut shown: PictureLayer, whole: Edges, clip: Edges) -> Result<(), PaintError> {
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, shown.area());
            shown.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&shown, 1.)?;
        Ok(())
    }

    /// `Layer::Mask`: the children before `content` are the body, the ones
    /// from it on draw the stencil; the body keeps the alpha of the stencil.
    pub(super) fn masked(
        &self,
        image: &mut PictureLayer,
        content: u32,
        bounds: Frame,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (mut shown, mask, whole) = if self.shades.is_some() {
            let (body, stencil) = children.split_at((content as usize).min(children.len()));
            let covered = clip.intersect(Edges::frame(bounds).device(self.scale, true));
            if !covered.positive() {
                return Ok(());
            }
            let whole = Edges {
                left: covered.left.floor(),
                top: covered.top.floor(),
                right: covered.right.ceil(),
                bottom: covered.bottom.ceil(),
            };
            let mut shown = PictureLayer::covering(whole.points(1.))?;
            self.draw(&mut shown, body, whole)?;
            let (mask, _) = Self { fade: 1., ..*self }.isolated(&shown, stencil)?;
            (shown, mask, whole)
        } else {
            self.isolated_pair(image, children, content, 1.)?
        };
        shown.keep_alpha(&mask)?;
        self.lay(image, shown, whole, clip)
    }

    pub(super) fn strips(
        &self,
        image: &mut PictureLayer,
        content: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let (body, strips) = children.split_at((content as usize).min(children.len()));
        for &strip in strips {
            let Command::Quad(strip) = strip else { return Err(Error::Group.into()) };
            let Quad { shape, color, .. } = self.list.quads[strip as usize];
            let fade = self.fade * (color & 255) as f32 / 255.;
            let part = clip.intersect(Edges::frame(shape.frame).device(self.scale, true));
            if fade > 0. && part.positive() {
                Self { fade, ..*self }.draw(image, body, part)?;
            }
        }
        Ok(())
    }

    pub(super) fn faded(&self, image: &mut PictureLayer, leaf: Command, clip: Edges) -> Result<(), PaintError> {
        let edges = |area: &Area| Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let part = clip.intersect(edges(image.area()));
        if !part.positive() {
            return Ok(());
        }
        let mut own = PictureLayer::covering(part.points(1.))?;
        let behind = super::Behind { layer: &*image, place: Affine::IDENTITY, parent: self.behind };
        Painter { fade: 1., ..self.under(&behind) }.draw(&mut own, &[leaf], part)?;
        image.composite(&own, self.fade)?;
        Ok(())
    }

    /// `Layer::CrossFade`: the children before `before` are the old picture,
    /// the rest the new one, mixed by `progress`. At the ends only one is drawn.
    pub(super) fn crossed(
        &self,
        image: &mut PictureLayer,
        before: u32,
        progress: f32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if progress == 0. || progress == 1. {
            let (old, new) = children.split_at((before as usize).min(children.len()));
            return self.draw(image, if progress == 0. { old } else { new }, clip);
        }
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (previous, mut shown, whole) = self.isolated_pair(image, children, before, self.fade)?;
        shown.cross(&previous, progress)?;
        self.lay(image, shown, whole, clip)
    }

    pub(super) fn shaded(
        &self,
        image: &mut PictureLayer,
        offset: [f32; 2],
        sigma: f32,
        color: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let whole_area = image.area().clone();
        let whole = edges(&whole_area);
        let visible = clip.intersect(whole);
        if !visible.positive() {
            return Ok(());
        }
        let Some((content, _)) = self.isolated_bounded(image, children, 0)? else {
            return Ok(());
        };
        let [rb, gb, bb, ab] = color.to_be_bytes();
        let [r, g, b, a] = [rb, gb, bb, ab].map(|v| f32::from(v) / 255.);
        let moved = Affine {
            tx: f64::from(offset[0]) * self.scale,
            ty: f64::from(offset[1]) * self.scale,
            ..Affine::IDENTITY
        };
        let vis_area = outward_area(visible, &whole_area);
        let soft_limit = moved.is_finite().then(|| {
            outward_area(
                Edges {
                    left: visible.left - moved.tx - 2.,
                    top: visible.top - moved.ty - 2.,
                    right: visible.right - moved.tx + 2.,
                    bottom: visible.bottom - moved.ty + 2.,
                },
                &whole_area,
            )
        });
        let mode = if rb == 0 && gb == 0 && bb == 0 {
            ChannelMode::AlphaOnly
        } else if rb == 255 && gb == 255 && bb == 255 {
            ChannelMode::Uniform
        } else {
            ChannelMode::Rgba
        };
        let soft = if a == 0. {
            None
        } else {
            Soft::new_in(
                &content,
                &whole_area,
                sigma,
                self.scale,
                soft_limit.as_ref(),
                BlurOptions { interpolate: true, mode, alpha_scale: a },
                |pixel| {
                    let alpha = pixel[3] * a;
                    *pixel = [b * alpha, g * alpha, r * alpha, alpha];
                },
            )?
        };
        if soft.is_some() && !moved.is_finite() {
            return Err(Error::Geometry.into());
        }
        let mut shown_area = intersect_area(content.used(), &vis_area);
        if let Some(ref soft) = soft {
            let moved_bounds = outward_area(Edges::frame(moved.bounds(soft.frame)), &whole_area);
            shown_area = union_area(&shown_area, &intersect_area(&moved_bounds, &vis_area));
        }
        if shown_area.columns.is_empty() || shown_area.rows.is_empty() {
            return Ok(());
        }
        let mut shown = PictureLayer::covering(area_frame(&shown_area))?;
        if let Some(soft) = soft {
            shown.draw_pixels(soft.image()?, soft.frame, moved, false, None, None)?;
        }
        shown.composite(&content, 1.)?;
        self.lay(image, shown, edges(&shown_area), clip)
    }

    /// `Layer::Cut`: inside `bounds` (a pixel wider on each side) the children
    /// are drawn on a clear layer and combined with what is already there.
    /// `DestinationOut` takes the shape of the children out of the picture,
    /// `SourceOut` leaves only what the children draw where the picture was
    /// clear, and `Copy` takes the shape out and draws the children in its
    /// place. Outside of the bounds, or of `clip`, nothing changes.
    pub(super) fn cut(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        mode: Cutout,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: region.left - 1.,
            top: region.top - 1.,
            right: region.right + 1.,
            bottom: region.bottom + 1.,
        };
        let whole = {
            let area = image.area();
            Edges {
                left: area.columns.start as f64,
                top: area.rows.start as f64,
                right: area.columns.end as f64,
                bottom: area.rows.end as f64,
            }
        };
        let part = region.intersect(clip).intersect(whole);
        if children.is_empty() || !part.positive() {
            return self.draw(image, children, Edges::default());
        }
        let mut replaced = Area {
            columns: part.left as i64..part.right as i64,
            rows: part.top as i64..part.bottom as i64,
        };
        let mut layer = if matches!(mode, Cutout::SourceOut) {
            self.isolated(image, children)?.0
        } else {
            let Some((layer, _)) = self.isolated_bounded(image, children, 0)? else {
                return Ok(());
            };
            replaced = intersect_area(&replaced, layer.used());
            layer
        };
        if !replaced.columns.is_empty() && !replaced.rows.is_empty() {
            cut_region(image, &mut layer, &replaced, mode);
        }
        if matches!(mode, Cutout::Copy) {
            self.draw(image, children, part)?;
        }
        Ok(())
    }

    pub(super) fn alpha_filter(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        filter: crate::silhouette::Silhouette,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.transformed || bounds.width <= 0. || bounds.height <= 0. {
            return self.draw(image, children, clip);
        }
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: region.left.floor(),
            top: region.top.floor(),
            right: region.right.ceil(),
            bottom: region.bottom.ceil(),
        };
        let (content, _) = self.isolated(image, children)?;
        let area = content.area().clone();
        let width = (area.columns.end - area.columns.start) as usize;
        let filtered = crate::silhouette::draw(
            content.bgra().as_chunks::<4>().0,
            width,
            [self.scale as f32; 2],
            filter,
            true,
        );
        composite_buffer(image, &filtered, &area, clip.intersect(region))?;
        Ok(())
    }

    pub(super) fn shader_effect(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        shader: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.projected || bounds.width <= 0. || bounds.height <= 0. {
            return self.draw(image, children, clip);
        }
        let effect = &self.list.shaders[shader as usize];
        let starts = effect
            .starts
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let passes = effect
            .passes
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let reach = f64::from(effect.reach) * self.scale;
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: (region.left - reach).floor(),
            top: (region.top - reach).floor(),
            right: (region.right + reach).ceil(),
            bottom: (region.bottom + reach).ceil(),
        };
        let (content, whole) = self.isolated(image, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let rgba: Vec<[u8; 4]> = content
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[b, g, r, a]| [r, g, b, a])
            .collect();
        let origin = [
            (bounds.x * self.scale - whole.left) as f32,
            (bounds.y * self.scale - whole.top) as f32,
        ];
        let content = crate::shade::Content {
            pixels: &rgba,
            columns: width,
            rows: height,
            origin,
            density: [self.scale as f32; 2],
        };
        let size = [bounds.width as f32, bounds.height as f32];
        let mut shaded = match effect.kind {
            crate::list::ShaderKind::Builtin(kind) => {
                let shade = crate::shade::BuiltinShade {
                    kind,
                    time: effect.time,
                    size,
                    arguments: effect.arguments,
                    starts,
                    columns: effect.columns as usize,
                    passes,
                };
                let Some(shaded) = shade.draw(&content) else {
                    return Err(Error::Geometry.into());
                };
                shaded
            }
            crate::list::ShaderKind::Program { words, .. } => {
                let words = words
                    .slice(self.list.shader_words)
                    .ok_or(Error::Index)?;
                let Some(program) = crate::shader_code::Program::new(words) else {
                    return self.draw(image, children, clip);
                };
                let Some(shaded) = crate::shader_code::draw_effect(
                    &program,
                    size,
                    effect.time,
                    effect.arguments,
                    &content,
                    effect.inputs.each_ref().map(Option::as_ref),
                ) else {
                    return self.draw(image, children, clip);
                };
                let parsed = crate::passes::read(passes);
                if parsed.is_empty() {
                    shaded
                } else {
                    crate::passes::draw(
                        shaded.as_chunks().0,
                        width,
                        origin,
                        [self.scale as f32; 2],
                        size,
                        &parsed,
                    )
                }
            }
        };
        for pixel in shaded.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        composite_buffer(image, &shaded, &area, clip.intersect(region))?;
        Ok(())
    }

    pub(super) fn fill_blur(
        &self,
        image: &mut PictureLayer,
        shape: crate::list::BoxShape,
        passes: crate::TableRange,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.transformed || shape.frame.width <= 0. || shape.frame.height <= 0. {
            return self.draw(image, children, clip);
        }
        let values = passes
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let bounds = Edges::frame(shape.frame).device(self.scale, true);
        if !crate::list::frame_ok(bounds.points(1.)) || !bounds.positive() {
            return Ok(());
        }
        let whole = Edges {
            left: bounds.left.floor(),
            top: bounds.top.floor(),
            right: bounds.right.ceil(),
            bottom: bounds.bottom.ceil(),
        };
        let mut content = PictureLayer::covering(whole.points(1.))?;
        self.draw(&mut content, children, whole)?;
        let area = content.area().clone();
        let target = [
            (area.columns.end - area.columns.start) as u32,
            (area.rows.end - area.rows.start) as u32,
        ];
        let mut current: Vec<u8> = content
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, a]| [r, g, b, a])
            .collect();
        let mut current_size = target;
        let size = [shape.frame.width as f32, shape.frame.height as f32];
        let resize_into = |bytes: &[u8], from: [u32; 2], to: [u32; 2], out: &mut Vec<u8>| -> Result<(), PaintError> {
            let [sw, sh] = from.map(|v| v as usize);
            let [dw, dh] = to.map(|v| v as usize);
            let src = Image::new(bytes, sw, sh, sw * 4).ok_or(Error::Geometry)?;
            let mut layer = PictureLayer::covering(Frame {
                x: 0.,
                y: 0.,
                width: dw as f64,
                height: dh as f64,
            })?;
            let area = crate::software::Area {
                columns: 0..dw as i64,
                rows: 0..dh as i64,
            };
            layer
                .ink()
                .canvas_mut()
                .draw_bilinear(src, &area, [0., 0., dw as f32, dh as f32], 1.);
            out.clear();
            out.extend_from_slice(layer.bgra());
            Ok(())
        };
        let mut scratch = Vec::new();
        let mut blurred = Vec::new();
        let mut cells = Vec::new();
        let stride = crate::passes::VALUES + 2;
        for chunk in values.chunks_exact(stride) {
            let mut pass = crate::passes::read(&chunk[..crate::passes::VALUES]);
            let [w, h] = pass[0].fill_size(size, current_size);
            if current_size != [w, h] {
                resize_into(&current, current_size, [w, h], &mut scratch)?;
                std::mem::swap(&mut current, &mut scratch);
            }
            let density = [w as f32 / size[0], h as f32 / size[1]];
            crate::passes::draw_into(
                current.as_chunks::<4>().0,
                w as usize,
                [0.; 2],
                density,
                size,
                &pass,
                &mut cells,
                &mut blurred,
            );
            let axis =
                |i: usize| (target[i] as f32 * chunk[crate::passes::VALUES + i]).round().max(1.) as u32;
            let output = [w.min(axis(0)), h.min(axis(1))];
            if output == [w, h] {
                std::mem::swap(&mut current, &mut blurred);
            } else {
                resize_into(&blurred, [w, h], output, &mut current)?;
            }
            current_size = output;
        }
        for pixel in current.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let [rw, rh] = current_size.map(|v| v as usize);
        let bitmap = Image::new(&current, rw, rh, rw * 4).ok_or(Error::Geometry)?;
        self.paint_bitmap(image, shape, shape.frame, 1., None, 1., clip, bitmap)
    }

    pub(super) fn projected(
        &self,
        image: &mut PictureLayer,
        projection: crate::turns::Projection,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let device = projection.scaled_device(self.scale);
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let Some(back) = device.back() else {
            return self.draw(image, children, Edges::default());
        };
        let whole_area = image.area().clone();
        let whole = edges(&whole_area);
        let visible = clip.intersect(whole);
        if !visible.positive() {
            return Ok(());
        }
        let Some((content, _)) = self.isolated_bounded(image, children, 2)? else {
            return Ok(());
        };
        let src_area = content.area().clone();
        let (src_width, src_height) = (
            (src_area.columns.end - src_area.columns.start) as usize,
            (src_area.rows.end - src_area.rows.start) as usize,
        );
        if src_width == 0 || src_height == 0 {
            return Ok(());
        }
        let out_area = outward_area(visible, &whole_area);
        let out_width = (out_area.columns.end - out_area.columns.start) as usize;
        let out_height = (out_area.rows.end - out_area.rows.start) as usize;
        if out_width == 0 || out_height == 0 {
            return Ok(());
        }
        let src = content.bgra().as_chunks::<4>().0;
        let mut out = vec![0u8; out_width * out_height * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let workers = loom_pixels::workers(
            out_height.saturating_mul(out_width).saturating_mul(8),
            out_height,
        );
        project_pixels_into(
            src,
            dst,
            area_frame(&src_area),
            area_frame(&out_area),
            back,
            (0..out_width, 0..out_height),
            workers,
        );
        composite_buffer(image, &out, &out_area, clip)?;
        Ok(())
    }
}


#[cfg(test)]
mod turned_tests {
    use super::*;

    #[test]
    fn a_turned_layer_is_the_same_when_only_its_used_part_is_drawn() {
        let side = |left: f64, top: f64, right: f64, bottom: f64| Edges { left, top, right, bottom };
        let clip = side(0., 0., 380., 720.);
        let pixels: Vec<u8> = (0..23 * 17).flat_map(|i| [i as u8 / 3, i as u8 / 2, i as u8, i as u8]).collect();
        for angle in [0., 0.3, 1.2, std::f64::consts::PI, 5.] {
            for (zoom, slant, tx, ty) in [([1., 1.], 0., 200., 90.), ([1., -1.], 0., 200., 90.), ([-1., 1.], 0., 200., 90.), ([-1.3, 0.9], 0.2, 200.25, 90.5), ([0.7, 0.7], 0., 200.25, 90.5), ([1.9, 1.9], 0., 2.4, 700.6), ([0.2, 0.2], 0., 200.25, 85.3), ([1.6, 0.4], 0.5, 200.6, 85.3)] {
                for cut in [clip, side(190.5, 70.25, 210., 100.)] {
                    let (sin, cos) = f64::sin_cos(angle);
                    let device = Affine { a: cos * zoom[0], b: sin * zoom[0], c: (slant * cos - sin) * zoom[1], d: (slant * sin + cos) * zoom[1], tx, ty };
                    let mut small = PictureLayer::covering(Frame { x: -500., y: -500., width: 1000., height: 1000. }).unwrap();
                    let part = Area { columns: -11..12, rows: -8..9 };
                    small.ink().canvas_mut().replace_rect(&part, &pixels, 23);
                    let bytes = small.bgra().to_vec();
                    let mut whole = small.empty();
                    assert!(whole.ink().canvas_mut().replace_bytes(&bytes));
                    let [first, second] = [&small, &whole].map(|layer| {
                        let mut image = PictureLayer::covering(clip.points(1.)).unwrap();
                        image.ink().canvas_mut().replace_bytes(&[90; 380 * 720 * 4]);
                        Painter::turned_pixels(&mut image, device, layer, cut, 0.8, false).unwrap();
                        image
                    });
                    assert!(first.bgra() == second.bgra(), "{angle} {zoom:?}");
                }
            }
        }
    }

    #[test]
    fn translated_emoji_touches_only_its_own_pixels() {
        let frame = Frame {
            x: -204.,
            y: -36.,
            width: 384.,
            height: 684.,
        };
        let mut source = PictureLayer::covering(frame).unwrap();
        let row = Area {
            columns: 0..40,
            rows: 104..144,
        };
        let n = row.columns.clone().count() * row.rows.clone().count();
        source.ink().canvas_mut().replace_rect(
            &row,
            &vec![113; n * 4],
            row.columns.clone().count(),
        );
        let transform = Affine {
            tx: 202.,
            ty: 34.,
            ..Affine::IDENTITY
        };
        let clip = Edges {
            left: 0.,
            top: 0.,
            right: 380.,
            bottom: 680.,
        };
        let mut output = PictureLayer::covering(clip.points(1.)).unwrap();
        Painter::turned_pixels(&mut output, transform, &source, clip, 1., false).unwrap();
        let touched = output.used();
        assert_eq!(
            touched.columns.clone().count() * touched.rows.clone().count(),
            n
        );
        assert_eq!(touched.rows, 138..178);
    }

    #[test]
    fn aligned_layers_match_the_full_offscreen_pass() {
        let frame = Frame {
            x: -11.,
            y: -7.,
            width: 59.,
            height: 43.,
        };
        let mut source = PictureLayer::covering(frame).unwrap();
        let area = Area {
            columns: -4..35,
            rows: -3..31,
        };
        let samples = |count, seed| {
            (0..count)
                .flat_map(|i: usize| {
                    let alpha = (i * 73 + seed) as u8;
                    let level = |n: usize| ((i * n) % (usize::from(alpha) + 1)) as u8;
                    [level(11), level(37), level(53), alpha]
                })
                .collect::<Vec<_>>()
        };
        let pixels = samples(area.columns.clone().count() * area.rows.clone().count(), 13);
        source
            .ink()
            .canvas_mut()
            .replace_rect(&area, &pixels, area.columns.clone().count());
        let mut under = source.empty();
        assert!(
            under
                .ink()
                .canvas_mut()
                .replace_bytes(&samples(59 * 43, 29))
        );
        for (d, tx, ty) in [(1., -5., 3.), (1., 5., -6.), (1., 0., 0.), (-1., -5., 28.)] {
            let device = Affine {
                d,
                tx,
                ty,
                ..Affine::IDENTITY
            };
            for (left, right) in [(-18., 56.), (-11., 48.), (-6., 25.), (-1., 0.), (30., 43.)] {
                let clip = Edges {
                    left,
                    top: -1.,
                    right,
                    bottom: 33.,
                };
                let part = clip.intersect(Edges::frame(device.bounds(frame)));
                let mut layer = PictureLayer::covering(part.points(1.)).unwrap();
                layer
                    .draw_pixels(source.image().unwrap(), frame, device, false, None, None)
                    .unwrap();
                for opacity in [1., 0.63] {
                    let mut expected = under.clone();
                    expected.composite(&layer, opacity).unwrap();
                    let mut actual = under.clone();
                    Painter::turned_pixels(&mut actual, device, &source, clip, opacity, false)
                        .unwrap();
                    assert_eq!(actual.bgra(), expected.bgra());
                }
            }
        }
    }

    #[test]
    fn tightening_the_layer_preserves_the_original_coordinate_limit() {
        let frame = Frame {
            x: 999_999_998.,
            y: 0.,
            width: 7.,
            height: 3.,
        };
        let mut source = PictureLayer::covering(frame).unwrap();
        let mark = Area {
            columns: 1_000_000_001..1_000_000_003,
            rows: 1..2,
        };
        source.ink().canvas_mut().replace_rect(&mark, &[255; 8], 2);
        let mut output = source.empty();
        Painter::turned_pixels(
            &mut output,
            Affine::IDENTITY,
            &source,
            Edges::frame(frame),
            1.,
            false,
        )
        .unwrap();
        assert_eq!(output.bgra(), source.bgra());
        let shift = Affine {
            tx: 2.,
            ..Affine::IDENTITY
        };
        let clip = Edges::frame(shift.bounds(frame));
        assert_eq!(
            Painter::turned_pixels(&mut output, shift, &source.empty(), clip, 1., false),
            Err(PaintError::Invalid(Error::Limit))
        );
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;

    #[test]
    fn clipped_cut_bytes_match_the_old_full_image_roundtrip() {
        let frame = Frame { x: -9., y: 13., width: 65., height: 31. };
        let (width,height) = (65,31);
        let mut image = PictureLayer::covering(frame).unwrap();
        let mut layer = image.empty();
        let bytes = |seed: usize| (0..width * height).flat_map(|i| {
            let alpha = (i * 73 + seed) as u8;
            let part = |n| ((i * n + seed) % (usize::from(alpha) + 1)) as u8;
            [part(11), part(19), part(31), alpha]
        }).collect::<Vec<_>>();
        let (under,over) = (bytes(3),bytes(97));
        assert!(image.ink().canvas_mut().replace_bytes(&under));
        assert!(layer.ink().canvas_mut().replace_bytes(&over));
        let area = Area { columns: -7..27, rows: 17..41 };
        for mode in [Cutout::SourceOut,Cutout::DestinationOut,Cutout::Copy] {
            let mut old = under.clone();
            let scaled = |value: u8, by: u8| ((u32::from(value) * u32::from(255 - by) + 127) / 255) as u8;
            for y in area.rows.clone() {
                for x in area.columns.clone() {
                    let index = ((y - 13) as usize * width + (x + 9) as usize) * 4;
                    for channel in 0..4 {
                        old[index + channel] = match mode {
                            Cutout::SourceOut => scaled(over[index + channel], under[index + 3]),
                            Cutout::DestinationOut | Cutout::Copy => scaled(under[index + channel], over[index + 3]),
                        };
                    }
                }
            }
            let mut painted = image.empty();
            painted.draw_pixels(Image::new(&old,width,height,width*4).unwrap(),frame,Affine::IDENTITY,true,None,None).unwrap();
            let mut expected = image.clone();
            expected.ink().canvas_mut().replace(&area, painted.ink().canvas());
            let mut actual = image.clone();
            cut_region(&mut actual, &mut layer, &area, mode);
            assert_eq!(actual.bgra(),expected.bgra(),"{mode:?}");
        }
        let empty = Area { columns: 1..1, rows: 20..25 };
        cut_region(&mut image, &mut layer, &empty, Cutout::Copy);
        assert_eq!(image.bgra(), under);
    }

    #[test]
    fn cut_inside_a_valid_layer_can_start_at_the_origin_limit() {
        let frame = Frame { x: 999_999_999., y: 0., width: 2., height: 1. };
        let mut image = PictureLayer::covering(frame).unwrap();
        let mut layer = image.empty();
        assert!(image.ink().canvas_mut().replace_bytes(&[255; 8]));
        assert!(layer.ink().canvas_mut().replace_bytes(&[128; 8]));
        let area = Area { columns: 1_000_000_000..1_000_000_001, rows: 0..1 };
        cut_region(&mut image, &mut layer, &area, Cutout::DestinationOut);
        assert_eq!(image.bgra(), &[255, 255, 255, 255, 127, 127, 127, 127]);
    }

    #[test]
    fn nested_shadow_keeps_the_canvas_kernel_at_fractional_scale() {
        use crate::list::{DisplayList, Shadow, Surface};
        let surface = Surface { width: 32., height: 32., scale: 1.75, effects: true };
        let display = crate::runtime::Display::default();
        let shadow = Shadow {
            shape: BoxShape {
                frame: Frame { x: 8., y: 8., width: 6.25, height: 6.25 },
                radii: [0.; 4],
                smooth: false,
            },
            offset: [0.; 2],
            blur: 1.,
            spread: 0.,
            inset: false,
            color: 0x000000ff,
        };
        let draw = |commands: &[Command]| {
            let list = DisplayList {
                commands,
                layers: &[Layer::Blend { mode: 1, linear: false }, Layer::Transform(Affine::IDENTITY)],
                shadows: &[shadow],
                ..DisplayList::default()
            };
            crate::software::paint(surface, list, &display).unwrap()
        };
        let bounded = draw(&[Command::Group { layer: 0, children: 1 }, Command::Shadow(0)]);
        let full = draw(&[
            Command::Group { layer: 0, children: 2 },
            Command::Group { layer: 1, children: 1 },
            Command::Shadow(0),
        ]);
        assert!(bounded.bgra() == full.bgra());
    }

    #[test]
    fn randomized_layers_match_unbounded_full_canvas_reference_bit_for_bit() {
        use crate::list::{ColorStop, DisplayList, Gradient, Shadow, Surface};
        use crate::software::paint;
        use crate::turns::Projection;
        use crate::TableRange;
        let mut seed = 0x4f3e_2d1c_b0a9_8765u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };
        let scales = [1.0_f32, 1.25, 1.5, 2.0];
        let display = crate::runtime::Display::default();
        struct SceneParts {
            quads: Vec<Quad>,
            shadows: Vec<Shadow>,
            layers: Vec<Layer>,
            stops: Vec<ColorStop>,
            commands: Vec<Command>,
        }
        let force_unbounded = |list: &mut SceneParts, clip_idx: Option<usize>| {
            let noop = list.layers.len() as u32;
            list.layers.push(Layer::Transform(Affine::IDENTITY));
            let old = std::mem::take(&mut list.commands);
            let mut rebuilt = Vec::new();
            let mut added = 0u32;
            for cmd in old {
                rebuilt.push(cmd);
                if let Command::Group { layer, children } = cmd {
                    let kind = list.layers[layer as usize];
                    if matches!(
                        kind,
                        Layer::Blur(_)
                            | Layer::ContentShadow { .. }
                            | Layer::Blend { .. }
                            | Layer::Cut { .. }
                            | Layer::Project(_)
                    ) {
                        let last = rebuilt.len() - 1;
                        rebuilt[last] = Command::Group {
                            layer,
                            children: children + 1,
                        };
                        rebuilt.push(Command::Group {
                            layer: noop,
                            children,
                        });
                        added += 1;
                    }
                }
            }
            if let Some(ci) = clip_idx
                && let Command::Group { layer, children } = rebuilt[ci]
            {
                rebuilt[ci] = Command::Group {
                    layer,
                    children: children + added,
                };
            }
            list.commands = rebuilt;
        };
        for case in 0..420 {
            let scale = scales[(next() as usize) % scales.len()];
            let w = (28 + (next() % 44)) as f32;
            let h = (28 + (next() % 44)) as f32;
            let surface = Surface {
                width: w,
                height: h,
                scale,
                effects: true,
            };
            let mut quads = Vec::new();
            let mut shadows = Vec::new();
            let mut layers = Vec::new();
            let mut stops = Vec::new();
            let mut commands = Vec::new();
            quads.push(Quad {
                shape: BoxShape {
                    frame: Frame { x: 0., y: 0., width: f64::from(w), height: f64::from(h) },
                    radii: [0.; 4],
                    smooth: false,
                },
                color: (next() as u32) | 0x40,
                ..Quad::default()
            });
            commands.push(Command::Quad(0));
            let use_clip = (next() % 3) != 0;
            if use_clip {
                let cx = ((next() % (w as u64)) as f64) * 0.5 + if next() & 1 == 0 { 0. } else { 0.35 };
                let cy = ((next() % (h as u64)) as f64) * 0.5 + if next() & 1 == 0 { 0. } else { 0.25 };
                let cw = 4. + (next() % (w as u64)) as f64 + if next() & 1 == 0 { 0. } else { 0.4 };
                let ch = 4. + (next() % (h as u64)) as f64 + if next() & 1 == 0 { 0. } else { 0.6 };
                layers.push(Layer::Clip(Frame { x: cx, y: cy, width: cw, height: ch }));
                commands.push(Command::Group { layer: 0, children: 0 });
            }
            let clip_idx = use_clip.then_some(commands.len() - 1);
            let group_layer = match case % 7 {
                0 => Layer::Blur([0.0, 0.5, 2.0, 5.5][(next() as usize) % 4]),
                1 => {
                    let color = [0x00000080u32, 0xffffffff, 0x3366ccaa, 0x00000000][(next() as usize) % 4];
                    Layer::ContentShadow {
                        offset: [((next() % 13) as f32 - 6.) * 0.35, ((next() % 13) as f32 - 6.) * 0.35],
                        sigma: [0.0, 0.8, 3.0, 6.0][(next() as usize) % 4],
                        color,
                    }
                }
                2 => Layer::Blend {
                    mode: 1 + (next() % 19) as u32,
                    linear: (next() & 1) != 0,
                },
                3 => Layer::Cut {
                    bounds: Frame { x: 0., y: 0., width: f64::from(w), height: f64::from(h) },
                    mode: [Cutout::SourceOut, Cutout::DestinationOut, Cutout::Copy][(next() as usize) % 3],
                },
                4 => Layer::Project(Projection([
                    0.92 + ((next() % 16) as f64) * 0.01,
                    ((next() % 9) as f64 - 4.) * 0.02,
                    ((next() % 5) as f64 - 2.) * 0.0003,
                    ((next() % 9) as f64 - 4.) * 0.02,
                    0.92 + ((next() % 16) as f64) * 0.01,
                    ((next() % 5) as f64 - 2.) * 0.0003,
                    ((next() % 9) as f64 - 4.) * 0.5,
                    ((next() % 9) as f64 - 4.) * 0.5,
                    1.,
                ])),
                5 => Layer::AlphaFilter {
                    bounds: Frame { x: 2., y: 2., width: f64::from(w) - 4., height: f64::from(h) - 4. },
                    filter: crate::silhouette::Silhouette {
                        radius: [0.0, 1.5, -1.0][(next() as usize) % 3],
                        blur: [0.0, 1.5, 3.0][(next() as usize) % 3],
                        gain: 1.0,
                        bias: 0.0,
                        tint: [0.8, 0.3, 0.2, 0.9],
                        invert: (next() & 1) != 0,
                    },
                },
                _ => Layer::Opacity(0.85),
            };
            let lid = layers.len() as u32;
            layers.push(group_layer);
            let group_idx = commands.len();
            commands.push(Command::Group { layer: lid, children: 0 });
            let leaf_start = commands.len();
            let leaf_count = 1 + (next() % 3) as usize;
            for _ in 0..leaf_count {
                let qx = ((next() % (w as u64 + 12)) as f64) - 6.;
                let qy = ((next() % (h as u64 + 12)) as f64) - 6.;
                let qw = 3. + (next() % 28) as f64;
                let qh = 3. + (next() % 28) as f64;
                if next() % 4 == 0 {
                    let s0 = stops.len() as u32;
                    stops.push(ColorStop { at: 0., color: (next() as u32) | 0x80 });
                    stops.push(ColorStop { at: 1., color: (next() as u32) | 0x80 });
                    let qid = quads.len() as u32;
                    quads.push(Quad {
                        shape: BoxShape {
                            frame: Frame { x: qx, y: qy, width: qw, height: qh },
                            radii: [(next() % 10) as f32; 4],
                            smooth: (next() & 1) != 0,
                        },
                        gradient: Some(Gradient {
                            angle: (next() % 360) as f32,
                            stops: TableRange { start: s0, count: 2 },
                        }),
                        ..Quad::default()
                    });
                    commands.push(Command::Quad(qid));
                } else if next() % 5 == 0 {
                    let sid = shadows.len() as u32;
                    shadows.push(Shadow {
                        shape: BoxShape {
                            frame: Frame { x: qx, y: qy, width: qw, height: qh },
                            radii: [(next() % 8) as f32; 4],
                            smooth: false,
                        },
                        offset: [((next() % 7) as f32 - 3.), ((next() % 7) as f32 - 3.)],
                        blur: [0., 2., 4.][(next() as usize) % 3],
                        spread: 0.,
                        inset: false,
                        color: [0x00000060u32, 0x3366cc70][(next() as usize) % 2],
                    });
                    commands.push(Command::Shadow(sid));
                } else {
                    let qid = quads.len() as u32;
                    let contoured = case % 7 == 6;
                    quads.push(Quad {
                        shape: BoxShape {
                            frame: Frame { x: qx, y: qy, width: qw, height: qh },
                            radii: if contoured {
                                [(qw.max(qh) as f32) * 0.75, 2., (qw.max(qh) as f32) * 0.75, 2.]
                            } else {
                                [(next() % 8) as f32; 4]
                            },
                            smooth: (next() & 1) != 0,
                        },
                        color: (next() as u32) | 0x40,
                        border: if contoured { 1.5 } else { 0. },
                        border_color: 0xffffff90,
                        gradient: None,
                    });
                    commands.push(Command::Quad(qid));
                }
            }
            let group_children = (commands.len() - leaf_start) as u32;
            commands[group_idx] = Command::Group { layer: lid, children: group_children };
            if let Some(ci) = clip_idx {
                commands[ci] = Command::Group {
                    layer: 0,
                    children: (commands.len() - (ci + 1)) as u32,
                };
            }
            let list = DisplayList {
                commands: &commands,
                quads: &quads,
                shadows: &shadows,
                layers: &layers,
                stops: &stops,
                ..DisplayList::default()
            };
            let actual = paint(surface, list, &display).unwrap();
            let mut ref_data = SceneParts {
                quads,
                shadows,
                layers,
                stops,
                commands,
            };
            force_unbounded(&mut ref_data, clip_idx);
            let ref_list = DisplayList {
                commands: &ref_data.commands,
                quads: &ref_data.quads,
                shadows: &ref_data.shadows,
                layers: &ref_data.layers,
                stops: &ref_data.stops,
                ..DisplayList::default()
            };
            let expected = paint(surface, ref_list, &display).unwrap();
            assert_eq!(actual.bgra(), expected.bgra(), "layer parity case {case} scale={scale}");
        }
    }

    #[test]
    fn hosted_and_contoured_tight_paths_match_full_canvas_reference() {
        use crate::list::{DisplayList, Surface};
        use crate::runtime::{Bindings, Display, HostedPage};
        use crate::software::paint_with_pictures;
        struct Hosted<'a>(Vec<HostedPage<'a>>);
        impl Bindings for Hosted<'_> {
            fn hosted_pages(&self) -> &[HostedPage<'_>] {
                &self.0
            }
        }
        struct NoPics;
        impl crate::software::PictureSource for NoPics {
            fn pixels(
                &self,
                _: u32,
                _: &mut dyn FnMut(crate::software::Bitmap<'_>) -> Result<(), PaintError>,
            ) -> Result<(), PaintError> {
                Ok(())
            }
        }
        for (opacity, clip_rect, scale) in [
            (1.0, Frame { x: 0., y: 0., width: 80., height: 60. }, 1.0_f32),
            (1.0, Frame { x: 12., y: 8., width: 30., height: 24. }, 2.0),
            (1.0, Frame { x: 12.25, y: 8.75, width: 30.5, height: 24.5 }, 1.0),
            (0.6, Frame { x: 6., y: 4., width: 45., height: 35. }, 1.5),
            (1.0, Frame { x: 90., y: 0., width: 20., height: 20. }, 1.0),
        ] {
            let mut parent = Display::default();
            parent.layers.push(DisplayLayer {
                element: 0,
                instance: 0,
                frame: Frame { x: 10., y: 6., width: 36., height: 28. },
                clip: clip_rect,
                opacity,
                ops: 0,
            });
            let mut child = Display::default();
            child.ops.push(Op::Fill {
                frame: Frame { x: 0., y: 0., width: 36., height: 28. },
                color: [0.9, 0.3, 0.2, 0.85],
                radius: 6.,
                ellipse: false,
            });
            child.layers.push(DisplayLayer {
                element: 0,
                instance: 0,
                frame: Frame { x: 0., y: 0., width: 36., height: 28. },
                clip: Frame { x: 0., y: 0., width: 36., height: 28. },
                opacity: 1.,
                ops: 0,
            });
            let host = Hosted(vec![HostedPage {
                instance: 0,
                page: RuntimeFrame { display: &child, resources: &() },
            }]);
            let surface = Surface { width: 80., height: 60., scale, effects: true };
            let bg_quad = Quad {
                shape: BoxShape {
                    frame: Frame { x: 0., y: 0., width: 80., height: 60. },
                    radii: [0.; 4],
                    smooth: false,
                },
                color: 0x203040ff,
                ..Quad::default()
            };
            let cmds = [
                Command::Quad(0),
                Command::Layers(crate::TableRange { start: 0, count: 1 }),
            ];
            let list = DisplayList {
                commands: &cmds,
                quads: &[bg_quad],
                ..DisplayList::default()
            };
            let runtime = RuntimeFrame { display: &parent, resources: &host };
            let actual = paint_with_pictures(surface, list, runtime, None, &NoPics).unwrap();
            let mut expected = PictureLayer::covering(Frame {
                x: 0.,
                y: 0.,
                width: f64::from((surface.width * scale).ceil()),
                height: f64::from((surface.height * scale).ceil()),
            })
            .unwrap();
            let bg_list = DisplayList {
                commands: &[Command::Quad(0)],
                quads: &[bg_quad],
                ..DisplayList::default()
            };
            let empty_display = Display::default();
            let bg_img = crate::software::paint(surface, bg_list, &empty_display).unwrap();
            assert!(expected.ink().canvas_mut().replace_bytes(bg_img.bgra()));
            let child_surface = Surface { width: 36., height: 28., scale, effects: true };
            let child_cmds = [Command::Layers(crate::TableRange { start: 0, count: 1 })];
            let child_list = DisplayList { commands: &child_cmds, ..DisplayList::default() };
            let child_img = crate::software::paint(child_surface, child_list, &child).unwrap();
            let mut shown = expected.empty();
            let at = Affine {
                tx: (10. * f64::from(scale)).round(),
                ty: (6. * f64::from(scale)).round(),
                ..Affine::IDENTITY
            };
            let cw = (child_img.area().columns.end - child_img.area().columns.start) as usize;
            let ch = (child_img.area().rows.end - child_img.area().rows.start) as usize;
            shown
                .draw_pixels(
                    Image::new(child_img.bgra(), cw, ch, cw * 4).unwrap(),
                    Frame { x: 0., y: 0., width: cw as f64, height: ch as f64 },
                    at,
                    true,
                    None,
                    None,
                )
                .unwrap();
            let clip_edges = Edges::frame(clip_rect).device(f64::from(scale), true);
            let shown_edges = edges(shown.area());
            if clip_edges.intersect(shown_edges) != shown_edges {
                let cov = polygon_coverage(&[corners(clip_edges.intersect(shown_edges))], false, shown.area());
                shown.ink().canvas_mut().keep(&cov);
            }
            expected.composite(&shown, opacity as f32).unwrap();
            assert_eq!(actual.bgra(), expected.bgra(), "hosted opacity={opacity} clip={clip_rect:?} scale={scale}");
        }
    }
}
