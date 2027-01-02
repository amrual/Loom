#![forbid(unsafe_code)]

use crate::find;
use loom_render::picture::PictureBitmap;

pub(crate) fn quote_slice(
    width: usize,
    height: usize,
    points: [f64; 2],
    radius: f64,
    bar_width: f64,
    header_height: f64,
    fill: u32,
    header: u32,
    tint: u32,
    secondary: u64,
    tertiary: u64,
    clip: [f64; 4],
) -> Option<Vec<u8>> {
    use loom_render::{
        Frame, geometry::Affine, list::Error,
        picture_layer::{Cap, CornerClip, Element, Join, Pen, PictureLayer},
        quote_bar::QuoteBar,
    };
    let [x, y, wide, tall] = clip;
    if !points.into_iter().all(|v| v.is_finite() && v > 0. && v < 1_000_000.)
        || ![x, y].into_iter().all(|v| v.is_finite() && v >= 0.)
        || ![wide, tall].into_iter().all(|v| v.is_finite() && v > 0. && v <= 8192.)
        || x + wide > points[0] + 1e-6 || y + tall > points[1] + 1e-6
        || ![radius, bar_width, header_height].into_iter().all(|v| v.is_finite() && (0. ..=8192.).contains(&v))
        || bar_width == 0.
    {
        return None;
    }
    let mut image = PictureLayer::covering(Frame {
        width: width as f64, height: height as f64, ..Default::default()
    }).ok()?;
    let transform = Affine {
        a: width as f64 / wide,
        d: height as f64 / tall,
        tx: -x * width as f64 / wide,
        ty: -y * height as f64 / tall,
        ..Affine::IDENTITY
    };
    if !transform.is_finite() {
        return None;
    }
    let color = |rgba: u32| rgba.to_be_bytes().map(|v| f64::from(v) / 255.);
    let ink = |[r, g, b, a]: [f64; 4]| [b * a, g * a, r * a, a].map(|v| v as f32);
    let frame = Frame { width: points[0], height: points[1], ..Default::default() };
    let body = CornerClip { frame, radius, corners: [true; 4], smooth: false };
    if fill & 255 != 0 {
        image.fill_round(body, None, transform, ink(color(fill))).ok()?;
    }
    if header_height > 0. && header & 255 != 0 {
        let top = CornerClip {
            frame: Frame { height: header_height.min(frame.height), ..frame },
            corners: [true, true, false, false],
            ..body
        };
        image.fill_round(top, None, transform, ink(color(header))).ok()?;
    }
    let mark = QuoteBar::new(
        color(tint),
        u32::try_from(secondary).ok().map(color),
        u32::try_from(tertiary).ok().map(color),
    );
    let bar = Frame { width: bar_width, ..frame };
    let r = radius.min(bar_width).min(frame.height / 2.);
    let h = frame.height;
    let k = r * (1. - 0.5522847498307936);
    let pen = Pen { width: 0., cap: Cap::Butt, join: Join::Round, miter_limit: 1. };
    let mut path = vec![
        Element::Move([0., r]),
        Element::Curve([0., k], [k, 0.], [r, 0.]),
        Element::Line([bar_width, 0.]),
        Element::Line([bar_width, h]),
        Element::Line([r, h]),
        Element::Curve([k, h], [0., h - k], [0., h - r]),
        Element::Close,
    ];
    let mut draw = |path: &[Element], tint| image.draw_path(path, transform, ink(tint), false, [0.; 4], &pen, 0. ..1., &[]);
    draw(&path, mark.color).ok()?;
    mark.stripes_in(bar, r, y..y + tall, |tint, points| {
        if let Some((&start, rest)) = points.split_first() {
            path.clear();
            path.push(Element::Move(start));
            path.extend(rest.iter().copied().map(Element::Line));
            path.push(Element::Close);
            draw(&path, tint)?;
        }
        Ok::<_, Error>(())
    }).ok()?;
    Some(image.into_bgra())
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VectorPlacement {
    pub sx: f64,
    pub sy: f64,
    pub tx: f64,
    pub ty: f64,
    pub plate: crate::picture_layer::Rect,
    pub radius: f64,
    pub color: u32,
}

impl VectorPlacement {
    pub fn vector(self, width: usize, height: usize, current: u32, tint: u64, source: &[u8]) -> Option<Vec<u8>> {
        use loom_render::vector::{VectorLimits, VectorPicture};
        self.paint_vector(width, height, current, tint, || VectorPicture::decode(source, &VectorLimits::APP).ok())
    }

    pub fn paint_vector<'a>(self, width: usize, height: usize, current: u32, tint: u64, picture: impl FnOnce() -> Option<loom_render::vector::VectorPicture<'a>>) -> Option<Vec<u8>> {
        use loom_render::{
            Frame, geometry::Affine,
            list::{Surface, Trust},
            picture_layer::{CornerClip, PictureLayer},
            software,
        };
        let placed = self.sx != 0. || self.sy != 0.;
        if width == 0 || height == 0 || placed && (self.sx == 0. || self.sy == 0. || width.max(height) > 4096 || width.checked_mul(height)? > 1 << 23) {
            return None;
        }
        let mut vector = picture()?;
        let margin = if placed && !vector.effects.is_empty() {
            let inside = Affine { a: self.sx, d: self.sy, tx: self.tx, ty: self.ty, ..Affine::IDENTITY };
            loom_render::vector::effect_margin(&vector, width as u32, height as u32, inside).ok()? as usize
        } else {
            0
        };
        let columns = width.checked_add(2 * margin)?;
        let rows = height.checked_add(2 * margin)?;
        let surface = Surface { width: columns as f32, height: rows as f32, scale: 1., effects: true };
        surface.validate().ok()?;
        let bounds = Frame { width: width as f64, height: height as f64, ..Default::default() };
        let frame = if placed {
            let [x, y, w, h] = vector.view_box.map(f64::from);
            let offset = |start: f64, scale: f64, shift: f64, extent: f64| {
                let at = start * scale + shift;
                margin as f64 + if scale < 0. { extent - at } else { at }
            };
            vector.align = 0;
            Frame {
                x: offset(x, self.sx, self.tx, bounds.width),
                y: offset(y, self.sy, self.ty, bounds.height),
                width: w * self.sx.abs(),
                height: h * self.sy.abs(),
            }
        } else {
            bounds
        };
        let rgba = |value: u32| value.to_be_bytes().map(|b| f64::from(b) / 255.);
        let tint = u32::try_from(tint).ok();
        let paint = if placed { None } else { tint.map(rgba) };
        let mut pixels = software::vector_pixels(surface, &vector, frame, rgba(current), paint, Trust::App).ok()?;
        if margin > 0 {
            for row in 0..height {
                let start = ((row + margin) * columns + margin) * 4;
                pixels.copy_within(start..start + width * 4, row * width * 4);
            }
            pixels.truncate(width * height * 4);
        }
        let (mirror, flip) = (self.sx < 0., self.sy < 0.);
        if flip {
            pixels.as_chunks_mut::<4>().0.reverse();
        }
        if mirror != flip {
            for row in pixels.as_chunks_mut::<4>().0.chunks_exact_mut(width) {
                row.reverse();
            }
        }
        if placed && let Some(tint) = tint.filter(|color| color & 255 != 0) {
            let [r, g, b, strength] = tint.to_be_bytes().map(u32::from);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                let alpha = strength * u32::from(pixel[3]);
                *pixel = [b, g, r, 255].map(|v| ((v * alpha + 32512) / 65025) as u8);
            }
        }
        if self.color & 255 != 0 {
            let mut plate = PictureLayer::covering(bounds).ok()?;
            let edge = |v: f64| (v - 0.5).ceil();
            let p = self.plate;
            let (x, y) = (edge(p.x), edge(p.y));
            let frame = Frame { x, y, width: edge(p.x + p.width) - x, height: edge(p.y + p.height) - y };
            let clip = CornerClip { frame, radius: self.radius, corners: [true; 4], smooth: false };
            let [r, g, b, a] = rgba(self.color);
            plate.fill_round(clip, None, Affine::IDENTITY, [b * a, g * a, r * a, a].map(|v| v as f32)).ok()?;
            let image = loom_pixels::Image::new(&pixels, width, height, width * 4)?;
            plate.draw_pixels(image, bounds, Affine::IDENTITY, true, None, None).ok()?;
            pixels.copy_from_slice(plate.bgra());
        }
        Some(pixels)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Rows {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

pub fn with_decoded_picture<T>(id: u64, read: impl FnOnce(&PictureBitmap) -> T) -> Option<T> {
    let bitmap = find::<PictureBitmap>(id)?;
    Some(read(&bitmap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector(width: usize, height: usize, current: u32, tint: u64, source: &[u8]) -> Option<Vec<u8>> {
        VectorPlacement::default().vector(width, height, current, tint, source)
    }

    #[test]
    fn quote_background_header_and_stripes_keep_top_left_coordinates_at_both_scales() {
        for scale in [1, 2] {
            let w = 64 * scale;
            let data = super::quote_slice(
                w, 60 * scale, [64., 60.], 3., 3., 22., 0x00ff0040, 0xff000080, 0x0000ffff,
                0xff0000ff, u64::MAX, [0., 0., 64., 60.],
            ).unwrap();
            let at = |x: usize, y: usize| &data[(y * w + x) * scale * 4..][..4];
            assert_eq!(at(1, 20), [255, 0, 0, 255]);
            assert_eq!(at(1, 10), [0, 0, 255, 255]);
            assert_eq!(at(30, 43), [0, 64, 0, 64]);
            assert!(at(30, 8)[2] >= 127 && at(30, 8)[3] > at(30, 43)[3]);
            assert!(at(0, 0)[3] < at(0, 20)[3]);
        }
    }

    #[test]
    fn a_scrolled_quote_keeps_the_stripe_phase_without_a_full_height_surface() {
        for scale in [1, 2] {
            let row = 8 * scale;
            let render = |height: f64, y: f64, rows: usize| super::quote_slice(
                row, rows * scale, [8., height], 3., 3., 10., 0x00ff0040, 0xff000080,
                0x0000ffff, 0xff0000ff, 0x00ff00ff, [0., y, 8., rows as f64],
            ).unwrap();
            let full = render(100., 0., 100);
            let strip = render(25000., 18. * 600. + 20., 32);
            assert_eq!(&full[20 * scale * row * 4..52 * scale * row * 4], strip);
        }
    }

    #[test]
    fn quote_slice_clips_the_header_and_stripes_without_changing_their_alignment() {
        for scale in [1, 2] {
            let render = |w: usize, h: usize, view| super::quote_slice(
                w * scale, h * scale, [32., 96.], 3., 3., 13., 0x11447740, 0x006622ff,
                0x0000ffff, 0xff0000ff, 0x00ff00ff, view,
            );
            let full = render(32, 96, [0., 0., 32., 96.]).unwrap();
            for (x, y) in [(0, 0), (1, 9), (2, 64), (16, 64)] {
                let slice = render(16, 32, [x as f64, y as f64, 16., 32.]).unwrap();
                for row in 0..32 * scale {
                    let start = ((y * scale + row) * 32 + x) * scale * 4;
                    let width = 16 * scale * 4;
                    assert_eq!(&full[start..start + width], &slice[row * width..(row + 1) * width]);
                }
            }
            for view in [
                [-1., 0., 16., 32.], [0., 65., 16., 32.],
                [0., 0., f64::NAN, 32.], [0., 0., 16., 0.],
                [0., f64::INFINITY, 16., 32.], [0., 0., f64::MIN_POSITIVE, 32.],
            ] {
                assert!(render(16, 32, view).is_none());
            }
        }
    }

    #[test]
    fn quote_rejects_invalid_dimensions_and_handles_monochrome_ink() {
        let bar = |w, h, points: [f64; 2]| super::quote_slice(
            w, h, points, 3., 3., 0., 0, 0, 0x0000ffff, 0x0000ff33, 0x00ff00ff,
            [0., 0., points[0], points[1]],
        );
        assert!(bar(8193, 4, [3., 60.]).is_none());
        assert!(bar(3, 60, [3., f64::NAN]).is_none());
        assert!(bar(3, 60, [0., 60.]).is_none());
        let data = bar(3, 60, [3., 60.]).unwrap();
        assert!(data.chunks_exact(4).any(|p| p[3] == 51));
        assert!(data.chunks_exact(4).any(|p| p[3] == 255));
        assert!(data.chunks_exact(4).all(|p| p[0] == p[3] && p[1] == 0 && p[2] == 0));
    }

    fn painted(view_box: &str, body: &str, width: usize, height: usize) -> impl Fn(usize, usize) -> [u8; 4] + use<> {
        let svg = format!("<svg viewBox='{view_box}'>{body}</svg>");
        let source = loom_svg::compile(&svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(width, height, 0xff, u64::MAX, &source).unwrap();
        assert_eq!(pixels.len(), width * height * 4);
        move |x, y| pixels.as_chunks::<4>().0[y * width + x]
    }

    #[test]
    fn vector_pixels_paint_blurs_and_shadows() {
        const RED: [u8; 4] = [0, 0, 255, 255];
        const BLUE: [u8; 4] = [255, 0, 0, 255];
        let near = |alpha: i32, expected: i32, accuracy: i32| (alpha - expected).abs() <= accuracy;
        let square = "<rect x='10' y='10' width='20' height='20' fill='red'";
        let at = painted("0 0 40 40", &format!("{square} filter='blur(2px)'/>"), 80, 80);
        let alpha = |x: usize| i32::from(at(x, 40)[3]);
        assert_eq!((at(40, 40), at(5, 40)), (RED, [0; 4]));
        assert!(near(alpha(19) + alpha(20), 255, 4) && near(alpha(23), 206, 6), "{} {} {}", alpha(19), alpha(20), alpha(23));
        let at = painted("0 0 40 40", &format!("{square} filter='drop-shadow(5px 3px 0 blue)'/>"), 80, 80);
        assert_eq!([at(58, 58), at(65, 60), at(65, 24), at(72, 40)], [RED, BLUE, [0; 4], [0; 4]]);
        let group = "<clipPath id='c'><rect width='32' height='40'/></clipPath><g opacity='.5' clip-path='url(#c)' filter='drop-shadow(5px 0 0 blue)'>";
        let at = painted("0 0 40 40", &format!("{group}{square}/></g>"), 80, 80);
        assert_eq!([at(40, 40), at(62, 40), at(66, 40)], [[0, 0, 128, 128], [128, 0, 0, 128], [0; 4]]);
    }

    #[test]
    fn small_effects_in_a_large_picture_pay_for_their_groups() {
        let shapes: String = (0..80).map(|at| format!("<rect x='{}' y='10' width='4' height='4' fill='red' filter='blur(2px)'/>", at * 24 + 10)).collect();
        let at = painted("0 0 2000 2000", &shapes, 2000, 2000);
        let soft: Vec<_> = (0..80).filter(|shape| at(shape * 24 + 12, 12)[3] < 255).collect();
        assert_eq!(soft, (0..66).collect::<Vec<_>>());
    }

    #[test]
    fn a_group_past_the_limit_is_drawn_without_its_effect_and_not_left_out() {
        let shape = |color: &str| format!("<rect x='100' y='100' width='1800' height='1300' fill='{color}' filter='blur(3px)'/>");
        let first = painted("0 0 2000 1500", &shape("red"), 2000, 1500);
        let both = painted("0 0 2000 1500", &(shape("red") + &shape("blue")), 2000, 1500);
        assert_ne!(first(100, 700)[3], 255);
        assert_eq!([both(1000, 700), both(100, 700)], [[255, 0, 0, 255]; 2]);
        assert_eq!(both(99, 700), first(99, 700));
    }

    #[test]
    fn a_picture_keeps_the_aspect_ratio_of_its_drawing() {
        for (ratio, filled) in [("xMidYMid", [false, true, false]), ("xMinYMid", [true, false, false]), ("none", [true, true, true])] {
            let at = painted(&format!("0 0 10 10' width='40' height='20' preserveAspectRatio='{ratio}"), "<rect width='10' height='10' fill='red'/>", 40, 20);
            assert_eq!([5, 20, 35].map(|x| at(x, 10)[3] == 255), filled, "{ratio}");
        }
    }

    #[test]
    fn a_shadow_of_a_stretched_shape_is_not_cut() {
        let at = painted("0 0 100 100", "<g transform='scale(4 .25)'><rect x='2' y='40' width='5' height='40' fill='red' filter='drop-shadow(10px 0 0 blue)'/></g>", 100, 100);
        assert_eq!([18, 38, 49, 66, 70].map(|x| at(x, 15)), [[0, 0, 255, 255], [0; 4], [255, 0, 0, 255], [255, 0, 0, 255], [0; 4]]);
    }

    #[test]
    fn extreme_transforms_around_an_effect_are_drawn() {
        for transform in ["scale(1e30)", "scale(1e-30)", "scale(0)", "matrix(1e30 -1e30 1e30 1e30 1e30 -1e30)"] {
            let nested = format!("<g transform='{transform}'>").repeat(14);
            let shape = "<rect width='9' height='9' filter='drop-shadow(1e5px -1e5px 1e4px red) blur(9px)'/>";
            painted("0 0 20 20", &format!("{nested}{shape}{}", "</g>".repeat(14)), 20, 20);
        }
    }

    #[test]
    fn the_view_box_of_a_picture_can_start_anywhere() {
        let at = painted("30 20 10 10", "<rect x='30' y='20' width='5' height='5' fill='red'/>", 20, 20);
        assert_eq!([at(0, 0), at(15, 15)], [[0, 0, 255, 255], [0; 4]]);
    }

    #[test]
    fn vector_pixels_preserve_the_clip_tint_and_row_order() {
        let svg =
            r#"<svg viewBox="0 0 4 4"><rect width="2" height="2" fill="currentColor"/></svg>"#;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP)
            .unwrap()
            .vector
            .encoded();
        let pixels = vector(4, 4, 0xff0000ff, u64::MAX, &source).unwrap();
        assert_eq!(pixels.len(), 64);
        assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
        assert_eq!(&pixels[12..16], &[0; 4]);
        assert_eq!(&pixels[48..52], &[0; 4]);
        let tinted = vector(8, 8, 0xff0000ff, 0x0000ff80, &source).unwrap();
        assert_eq!(&tinted[..4], &[128, 0, 0, 128]);
        assert!(vector(4, 4, 0, 0, &source[..source.len() - 1]).is_none());
        assert!(vector(usize::MAX, 1, 0, 0, &source).is_none());
    }

    #[test]
    fn a_placed_vector_keeps_its_fitted_view_box_and_reflects_inside_the_plate() {
        let svg = r#"<svg viewBox="1 2 4 4"><rect x="1" y="2" width="2" height="2" fill="red"/></svg>"#;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        for (sx, tx, x) in [(2., 0., 2), (-2., 12., 9)] {
            for (sy, ty, y) in [(1., 0., 2), (-1., 8., 5)] {
                let placement = VectorPlacement {
                    sx, sy, tx, ty,
                    plate: crate::picture_layer::Rect { x: 0.6, y: 0.6, width: 10.8, height: 6.8 },
                    radius: 1.,
                    color: 0x00ff00ff,
                };
                let pixels = placement.vector(12, 8, 0, 0x0000ff80, &source).unwrap();
                let at = |x: usize, y: usize| &pixels[(y * 12 + x) * 4..(y * 12 + x + 1) * 4];
                assert_eq!(pixels.len(), 12 * 8 * 4);
                assert_eq!(at(0, 4), [0; 4]);
                assert_eq!(at(1, 4), [0, 255, 0, 255]);
                assert_eq!(at(x, y), [128, 127, 0, 255]);
                assert_eq!(at(11 - x, 7 - y), [0, 255, 0, 255]);
            }
        }
    }

    #[test]
    fn a_placed_vector_blurs_outside_ink_before_cropping_the_margin() {
        let svg = r#"<svg viewBox="10 10 20 20"><filter id="f" filterUnits="userSpaceOnUse" x="-50" y="-50" width="200" height="200"><feGaussianBlur stdDeviation="3"/></filter><rect x="-20" y="-20" width="80" height="80" fill="red" filter="url(#f)"/></svg>"#;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let placement = VectorPlacement { sx: 2., sy: 2., tx: -20., ty: -20., ..Default::default() };
        let pixels = placement.vector(40, 40, 0, u64::MAX, &source).unwrap();
        assert_eq!(pixels.len(), 40 * 40 * 4);
        assert!(pixels.chunks_exact(4).all(|p| p == [0, 0, 255, 255]));
        assert!(placement.vector(3000, 2800, 0, u64::MAX, &source).is_none());
        assert!(placement.vector(4097, 40, 0, u64::MAX, &source).is_none());
        assert!(placement.vector(40, usize::MAX, 0, u64::MAX, &source).is_none());
    }

    #[test]
    fn an_overflowing_transform_does_not_hide_the_next_icon_path() {
        let start = r#"<g transform="scale(1e30)">"#.repeat(14);
        let end = "</g>".repeat(14);
        let svg = format!(r#"<svg viewBox="0 0 20 20">{start}<rect width="9" height="9" filter="blur(9px)"/>{end}<rect x="10" width="10" height="20" fill="red"/></svg>"#);
        let source = loom_svg::compile(&svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let placement = VectorPlacement { sx: 1., sy: 1., ..Default::default() };
        let pixels = placement.vector(20, 20, 0, u64::MAX, &source).unwrap();
        assert_eq!(&pixels[60..64], &[0, 0, 255, 255]);
    }

    #[test]
    fn vector_pixels_repeat_and_reflect_gradients_in_user_space() {
        for (kind, geometry) in [
            ("linearGradient", r#"x1="0" x2="20""#),
            ("radialGradient", r#"cx="0" cy="5" r="20""#),
        ] {
            for (spread, middle) in [("repeat", [0, 0, 255, 255]), ("reflect", [255, 0, 0, 255])] {
                let svg = format!(
                    r##"<svg viewBox="0 0 60 10"><defs><{kind} id="g" gradientUnits="userSpaceOnUse" {geometry} spreadMethod="{spread}"><stop offset=".25" stop-color="#ff0000"/><stop offset=".5" stop-color="#0000ff"/></{kind}></defs><rect width="60" height="10" fill="url(#g)"/></svg>"##
                );
                let source = loom_svg::compile(&svg, &loom_svg::Limits::APP)
                    .unwrap()
                    .vector
                    .encoded();
                let pixels = vector(60, 10, 0, u64::MAX, &source).unwrap();
                let at = |x: usize| {
                    let i = (5 * 60 + x) * 4;
                    &pixels[i..i + 4]
                };
                for start in [0, 40] {
                    assert_eq!(at(start + 2), [0, 0, 255, 255]);
                    assert_eq!(at(start + 17), [255, 0, 0, 255]);
                }
                assert_eq!(at(22), middle);
                assert_eq!(at(37), if spread == "repeat" { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
            }
        }
    }

    #[test]
    fn vector_pixels_scale_dash_offsets_per_path_and_apply_stroke_overrides() {
        use loom_render::{
            Frame, list::{Surface, Trust}, software,
            vector::{VectorLimits, VectorPicture, VectorStroke},
        };
        let svg = r##"<svg viewBox="0 0 32 16"><path d="M0 4H32" stroke="#ff0000" stroke-width="4" stroke-dasharray="4 4" stroke-dashoffset="4"/><path d="M0 12H32" stroke="#ff0000" stroke-width="4" stroke-dasharray="4 4"/></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let original = vector(64, 32, 0, u64::MAX, &data).unwrap();
        let source = VectorPicture::decode(&data, &VectorLimits::APP).unwrap();
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[4 * (y * 64 + x) + 3];
        for x in [4, 20, 36, 52] {
            assert_eq!(alpha(&original, x, 8), 0);
            assert_eq!(alpha(&original, x + 8, 8), 255);
            assert_eq!(alpha(&original, x, 24), 255);
            assert_eq!(alpha(&original, x + 8, 24), 0);
        }
        let stroke = VectorStroke { trim: Some([0., 0.5]), width: Some(2.), dash: &[8., 8.], ..Default::default() };
        let sampled = software::vector_pixels_stroked(
            Surface { width: 64., height: 32., scale: 1., effects: true },
            &source,
            Frame { width: 64., height: 32., ..Default::default() },
            [0.; 4], None, Trust::App, stroke,
        ).unwrap();
        for y in [8, 24] {
            assert_eq!(alpha(&sampled, 4, y), 255);
            assert_eq!(alpha(&sampled, 4, y - 3), 0);
            assert_eq!(alpha(&sampled, 12, y), 0);
            assert_eq!(alpha(&sampled, 20, y), 255);
            assert_eq!(alpha(&sampled, 36, y), 0);
        }
    }

    #[test]
    fn vector_pixels_apply_scaled_shadows_before_group_opacity() {
        let svg = r##"<svg viewBox="0 0 32 16"><defs><filter id="f"><feDropShadow dx="10" dy="2" stdDeviation="0" flood-color="#0000ff"/></filter></defs><g opacity="0.5" filter="url(#f)"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></g></svg>"##;
        let clipped = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &clipped).unwrap();
        assert_eq!(pixels[(12 * 64 + 30) * 4 + 3], 0);
        let svg = svg.replace(
            r#"<filter id="f">"#,
            r#"<filter id="f" filterUnits="userSpaceOnUse" x="0" y="0" width="32" height="16">"#,
        );
        let content = loom_svg::compile(&svg, &loom_svg::Limits::APP).unwrap().vector;
        assert_eq!(content.effects.len(), 1);
        let source = content.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &source).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(8, 8), [0, 0, 128, 128]);
        assert_eq!(at(19, 9), [0; 4]);
        assert_eq!(at(30, 6), [0; 4]);
        assert_eq!(at(30, 12), [128, 0, 0, 128]);
        assert_eq!(at(40, 12), [0; 4]);
    }

    #[test]
    fn vector_pixels_blur_the_composited_group_and_preserve_adjacent_ink() {
        let svg = r##"<svg viewBox="0 0 64 32"><defs><filter id="f"><feGaussianBlur stdDeviation="2"/></filter></defs><g filter="url(#f)"><rect x="8" y="8" width="8" height="16" fill="#ff0000"/><rect x="16" y="8" width="8" height="16" fill="#ff0000"/></g><rect x="48" y="8" width="8" height="8" fill="#00ff00"/></svg>"##;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &source).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(16, 16), [0, 0, 255, 255]);
        let edge = at(7, 16);
        assert!(edge[3] > 0 && edge[3] < 128);
        assert_eq!(edge[2], edge[3]);
        assert_eq!(at(47, 12), [0; 4]);
        assert_eq!(at(48, 12), [0, 255, 0, 255]);
    }

    #[test]
    fn vector_pixels_union_disjoint_clip_outlines_and_keep_their_holes() {
        let svg = r##"<svg viewBox="0 0 64 32"><defs><clipPath id="c"><path clip-rule="evenodd" d="M2 2H26V26H2Z M10 10H18V18H10Z"/><circle cx="44" cy="14" r="10"/></clipPath></defs><g clip-path="url(#c)" opacity=".5"><rect width="64" height="32" fill="#ff0000"/><rect x="30" width="34" height="32" fill="#0000ff"/></g></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(64, 32, 0, u64::MAX, &data).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
        assert_eq!(at(6, 14), [0, 0, 128, 128]);
        assert_eq!(at(14, 14), [0; 4]);
        assert_eq!(at(30, 14), [0; 4]);
        assert_eq!(at(44, 14), [128, 0, 0, 128]);
        assert_eq!(at(35, 5), [0; 4]);
        assert_eq!(at(56, 14), [0; 4]);
    }

    #[test]
    fn vector_pixels_keep_gradient_coordinates_inside_a_relative_clip() {
        let svg = r##"<svg viewBox="0 0 60 30"><defs><linearGradient id="g"><stop stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient><clipPath id="c" clipPathUnits="objectBoundingBox"><circle cx="0.5" cy="0.5" r="0.35"/></clipPath></defs><rect x="10" y="5" width="40" height="20" clip-path="url(#c)" fill="url(#g)"/></svg>"##;
        let data = loom_svg::compile(svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        let pixels = vector(60, 30, 0, u64::MAX, &data).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 60 + x) * 4..(y * 60 + x + 1) * 4];
        assert_eq!(at(12, 15), [0; 4]);
        assert_eq!(at(20, 8), [0; 4]);
        assert!(at(20, 15)[2] > at(20, 15)[0]);
        assert!(at(40, 15)[2] < at(40, 15)[0]);
        assert!(at(30, 15)[3] == 255);
        assert_eq!(at(46, 15), [0; 4]);
    }

    #[test]
    fn vector_pixels_round_a_uniform_ink_once_after_compositing() {
        let svg = r##"<svg viewBox="0 0 12 10"><circle cx="5" cy="5" r="3.4" fill="#3366cc"/><path d="M1 9 L11 1" fill="none" stroke="#3366cc" stroke-opacity="0.5" stroke-width="1.3"/></svg>"##;
        let source = loom_svg::compile(svg, &loom_svg::Limits::APP)
            .unwrap()
            .vector
            .encoded();
        let pixels = vector(24, 20, 0, u64::MAX, &source).unwrap();
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        for pixel in pixels.chunks_exact(4) {
            let alpha = f64::from(pixel[3]) / 255.;
            assert_eq!(
                pixel[..3],
                [204., 102., 51.].map(|c| (c * alpha).round() as u8)
            );
        }
    }

    #[test]
    fn shared_upload_pins_the_bitmap_for_the_duration_of_the_read() {
        let pixels = [3, 4, 5, 255];
        let handle = crate::keep(|bitmap: &PictureBitmap| bitmap.bgra().len(), || PictureBitmap::from_bgra(1, 1, 4, pixels.to_vec()).ok()).id;
        let read = with_decoded_picture(handle, |bitmap| {
            assert!(crate::free(handle));
            assert_eq!(bitmap.bgra(), pixels);
            bitmap.size()
        });
        assert_eq!(read, Some([1, 1]));
        assert!(with_decoded_picture(handle, |_| ()).is_none());
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Icon {
    size: [f64; 2],
    destination: [f64; 2],
    transform: [f64; 4],
    scale: f64,
    pixels: [isize; 2],
    masks: [[isize; 2]; 2],
    first: isize,
    last: isize,
    selected: isize,
    action: u8,
    prepared: u8,
    device: bool,
    valid: bool,
}

impl Icon {
    fn density(&self) -> Option<f64> {
        if !self.device {
            return None;
        }
        let [a, b, c, d] = self.transform;
        let [w, h] = self.size;
        let [x, y] = self.destination;
        let fit = if w > 0. && h > 0. && x > 0. && y > 0. {
            (x / w).max(y / h)
        } else {
            1.
        };
        Some(a.hypot(b).max(c.hypot(d)) * fit)
    }

    fn scales(density: Option<f64>) -> (isize, isize) {
        match density {
            None => (1, 2),
            Some(value) if value > 1. => (2, 2),
            Some(_) => (1, 1),
        }
    }

    pub(crate) fn plan(&mut self) {
        match self.action {
            0 => {
                self.valid = self.size.iter().all(|v| *v > 0. && v.is_finite());
                let pixels = self.size.map(|v| v * self.scale);
                self.pixels = if self.scale > 0. && self.scale <= 8. && pixels.iter().all(|v| *v > 0. && *v <= 4096.) {
                    pixels.map(|v| v.ceil() as isize)
                } else {
                    [0; 2]
                };
            }
            1 => (self.first, self.last) = Self::scales(self.density()),
            2 => {
                let bit = match self.scale { 1. => 1, 2. => 2, _ => 0 };
                self.valid = bit != 0 && self.prepared & bit == 0;
                self.prepared |= bit;
                (self.first, self.last) = match self.prepared {
                    1 => (1, 1),
                    2 => (2, 2),
                    3 => (1, 2),
                    _ => (0, 0),
                };
            }
            3 => {
                self.selected = -1;
                if self.pixels[0] > 0 && let Some(index) = self.masks.iter().position(|&m| m == self.pixels) {
                    self.selected = index as isize;
                }
            }
            _ => self.valid = false,
        }
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn pixel_size_rounds_up_and_respects_both_limits() {
        let pixels = |size, scale| {
            let mut icon = Icon { size, scale, ..Icon::default() };
            icon.plan();
            icon.pixels
        };
        assert_eq!(pixels([10.2, 5.1], 2.), [21, 11]);
        for (size, scale) in [([0., 10.], 2.), ([10., 10.], 0.), ([10., 10.], 9.), ([2049., 10.], 2.)] {
            assert_eq!(pixels(size, scale), [0; 2]);
        }
    }

    #[test]
    fn density_follows_the_stronger_axis_of_the_device() {
        let mut icon = Icon { size: [10., 8.], destination: [10., 8.], device: true, ..Icon::default() };
        for (transform, density) in [
            ([1., 0., 0., 1.], 1.), ([2., 0., 0., -2.], 2.), ([1., 0., 0., 3.], 3.),
            ([0., 2., -2., 0.], 2.), ([3., 4., 0., 1.], 5.),
        ] {
            icon.transform = transform;
            assert_eq!(icon.density(), Some(density));
        }
        icon.transform = [1., 0., 0., 1.];
        icon.destination = [10., 24.];
        assert_eq!(icon.density(), Some(3.));
        icon.transform = [2., 0., 0., 2.];
        icon.destination = [5., 4.];
        assert_eq!(icon.density(), Some(1.));
        icon.destination = [0.; 2];
        assert_eq!(icon.density(), Some(2.));
        icon.destination = [10., 8.];
        icon.size = [0., 8.];
        assert_eq!(icon.density(), Some(2.));
    }

    #[test]
    fn only_the_scales_the_device_needs_are_drawn() {
        assert_eq!(Icon::scales(None), (1, 2));
        for d in [1., 0.5, f64::NAN] { assert_eq!(Icon::scales(Some(d)), (1, 1)); }
        for d in [1.01, 3.] { assert_eq!(Icon::scales(Some(d)), (2, 2)); }
    }

    #[test]
    fn accepts_vector_size_and_prepare_rules() {
        for (size, valid) in [([16., 16.], true), ([0., 16.], false), ([16., -1.], false), ([f64::INFINITY, 16.], false)] {
            let mut icon = Icon { size, ..Icon::default() };
            icon.plan();
            assert_eq!(icon.valid, valid);
        }
        let mut icon = Icon { action: 2, ..Icon::default() };
        for (scale, valid) in [(1., true), (2., true), (2., false)] {
            icon.scale = scale;
            icon.plan();
            assert_eq!(icon.valid, valid);
        }
        assert_eq!((icon.first, icon.last), (1, 2));
        icon.prepared = 0;
        icon.scale = 3.;
        icon.plan();
        assert!(!icon.valid);
    }

    #[test]
    fn matching_mask_index() {
        let mut icon = Icon { action: 3, masks: [[16, 16], [32, 32]], ..Icon::default() };
        for (side, selected) in [(32, 1), (0, -1), (24, -1)] {
            icon.pixels = [side; 2];
            icon.plan();
            assert_eq!(icon.selected, selected);
        }
    }
}
