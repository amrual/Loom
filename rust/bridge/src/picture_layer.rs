#![forbid(unsafe_code)]

pub(crate) mod host;
pub(crate) mod tiles;
pub(crate) mod context;

use crate::{LoomBridgeAnswer, find, keep};
use loom_render::{
    Frame,
    context::{bitmap::decode_path, codec::Reader},
    geometry::Affine,
    picture_layer::{Cap, CornerClip, Element, Gradient, Join, Pen, PictureLayer, Spread},
};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
impl From<Rect> for Frame {
    fn from(r: Rect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Transform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}
impl From<Transform> for Affine {
    fn from(t: Transform) -> Self {
        Self {
            a: t.a,
            b: t.b,
            c: t.c,
            d: t.d,
            tx: t.tx,
            ty: t.ty,
        }
    }
}

struct Layers(Mutex<Vec<PictureLayer>>);

#[repr(C)]
pub(crate) struct Canvas {
    answer: LoomBridgeAnswer,
    frame: Rect,
    scale: f64,
    width: usize,
    height: usize,
}

impl Default for Canvas {
    fn default() -> Self {
        Self { answer: crate::REFUSED_ANSWER, frame: Rect::default(), scale: 0., width: 0, height: 0 }
    }
}

pub(crate) fn open(frame: Rect, requested: Option<f64>) -> Option<Canvas> {
    let scale = match requested {
        Some(unit) => loom_render::picture_layer::host::scale(unit, frame.width, frame.height)?,
        None => 1.,
    };
    let device = Affine { a: scale, d: scale, ..Affine::IDENTITY };
    let placed = if scale == 1. { frame.into() } else { device.bounds(frame.into()) };
    let layer = PictureLayer::covering(placed).ok()?;
    let area = layer.area();
    let width = (area.columns.end - area.columns.start) as usize;
    let height = (area.rows.end - area.rows.start) as usize;
    let frame = Rect {
        x: area.columns.start as f64 / scale,
        y: area.rows.start as f64 / scale,
        width: width as f64 / scale,
        height: height as f64 / scale,
    };
    let answer = keep(|_: &Layers| 0, || Some(Layers(Mutex::new(vec![layer]))));
    Some(Canvas { answer, frame, scale, width, height })
}

fn with_layer<T>(id: u64, work: impl FnOnce(&mut Vec<PictureLayer>) -> Option<T>) -> Option<T> {
    find::<Layers>(id).and_then(|handle| handle.0.lock().ok().and_then(|mut stack| work(&mut stack)))
}

fn change(id: u64, work: impl FnOnce(&mut Vec<PictureLayer>) -> Option<()>) -> bool {
    with_layer(id, work).is_some()
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Pixel {
    pub blue: f32,
    pub green: f32,
    pub red: f32,
    pub alpha: f32,
}
impl Pixel {
    fn channels(self) -> [f32; 4] {
        loom_pixels::premultiplied([self.blue, self.green, self.red, self.alpha])
    }
}

pub(crate) fn path_ok(elements: &[Element]) -> bool {
    elements.iter().all(|e| match *e {
        Element::Move(p) | Element::Line(p) => p[0].is_finite() && p[1].is_finite(),
        Element::Curve(a, b, c) => [a, b, c].into_iter().flatten().all(f64::is_finite),
        Element::Close => true,
    })
}

pub(crate) fn read_f32(r: &mut Reader<'_>) -> Option<f32> {
    Some(f32::from_bits(r.u32()?))
}

pub(crate) fn read_pixel(r: &mut Reader<'_>) -> Option<[f32; 4]> {
    Some([read_f32(r)?, read_f32(r)?, read_f32(r)?, read_f32(r)?])
}

pub(crate) fn read_color(r: &mut Reader<'_>) -> Option<[f32; 4]> {
    Some(loom_pixels::premultiplied(read_pixel(r)?))
}

pub(crate) fn read_corners(r: &mut Reader<'_>) -> Option<CornerClip> {
    let frame = r.frame()?;
    let radius = r.f64()?;
    let bits = r.u8()?;
    (bits < 16).then(|| CornerClip {
        frame,
        radius,
        corners: std::array::from_fn(|i| bits & (1 << i) != 0),
        smooth: false,
    })
}

pub(crate) fn read_image<'a>(r: &mut Reader<'a>) -> Option<loom_pixels::Image<'a>> {
    let width = r.u32()? as usize;
    let height = r.u32()? as usize;
    let stride = r.u32()? as usize;
    let pixels = r.bytes_vec()?;
    loom_pixels::Image::new(pixels, width, height, stride)
}

pub(crate) struct DecodedGradient {
    pub spread: Spread,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub colors: Vec<[f32; 4]>,
    pub places: Vec<f64>,
}

pub(crate) fn decode_gradient(r: &mut Reader<'_>) -> Option<DecodedGradient> {
    let spread = match r.u8()? {
        0 => Spread::Axial,
        1 => Spread::Radial,
        2 => Spread::Conic,
        _ => return None,
    };
    let start = [r.f64()?, r.f64()?];
    let end = [r.f64()?, r.f64()?];
    let n_colors = r.u32()? as usize;
    if n_colors > r.remaining() / 16 {
        return None;
    }
    let mut colors = Vec::with_capacity(n_colors.min(64));
    for _ in 0..n_colors {
        colors.push(read_pixel(r)?);
    }
    let n_places = r.u32()? as usize;
    if n_places > r.remaining() / 8 {
        return None;
    }
    let mut places = Vec::with_capacity(n_places.min(64));
    for _ in 0..n_places {
        places.push(r.f64()?);
    }
    Some(DecodedGradient { spread, start, end, colors, places })
}

impl DecodedGradient {
    pub(crate) fn draw(&self, layer: &mut PictureLayer, clip: CornerClip, transform: Affine) -> Option<()> {
        let gradient = Gradient {
            spread: self.spread,
            size: [clip.frame.width, clip.frame.height],
            start: self.start,
            end: self.end,
            colors: &self.colors,
            places: Some(&self.places),
        };
        layer.draw_gradient(&gradient, clip, transform).ok()
    }
}

pub(crate) struct DecodedPath {
    pub fill: [f32; 4],
    pub stroke: [f32; 4],
    pub pen: Pen,
    pub start: f64,
    pub end: f64,
    pub even_odd: bool,
    pub elements: Vec<Element>,
}

pub(crate) fn decode_path_draw(r: &mut Reader<'_>) -> Option<DecodedPath> {
    let fill = read_color(r)?;
    let stroke = read_color(r)?;
    let width = r.f64()?;
    let miter_limit = r.f64()?;
    let start = r.f64()?;
    let end = r.f64()?;
    let cap = match r.u8()? {
        0 => Cap::Butt,
        1 => Cap::Round,
        2 => Cap::Square,
        _ => return None,
    };
    let join = match r.u8()? {
        0 => Join::Miter,
        1 => Join::Round,
        2 => Join::Bevel,
        _ => return None,
    };
    let even_odd = r.bool()?;
    let elements = decode_path(r)?;
    if !path_ok(&elements) {
        return None;
    }
    Some(DecodedPath {
        fill,
        stroke,
        pen: Pen { width, miter_limit, cap, join },
        start,
        end,
        even_odd,
        elements,
    })
}

impl DecodedPath {
    pub(crate) fn draw(&self, layer: &mut PictureLayer, transform: Affine) -> Option<()> {
        layer
            .draw_path(
                &self.elements,
                transform,
                self.fill,
                self.even_odd,
                self.stroke,
                &self.pen,
                self.start..self.end,
                &[],
            )
            .ok()
    }
}

fn paint_pixels(
    layer: &mut PictureLayer,
    image: loom_pixels::Image<'_>,
    frame: Frame,
    transform: Affine,
    nearest: bool,
    tint: Option<[f32; 4]>,
    clip: Option<CornerClip>,
    opacity: f32,
) -> Option<()> {
    if !(0. ..=1.).contains(&opacity) {
        return None;
    }
    if opacity == 1. {
        return layer.draw_pixels(image, frame, transform, nearest, tint, clip).ok();
    }
    let mut group = layer.empty();
    group.draw_pixels(image, frame, transform, nearest, tint, clip).ok()?;
    layer.composite(&group, opacity).ok()
}

pub(crate) fn draw_packet(r: &mut Reader<'_>) -> Option<()> {
    let id = r.u64()?;
    let op = r.u8()?;
    with_layer(id, |stack| {
        let layer = stack.last_mut()?;
        match op {
            0 => {
                let transform = r.affine()?;
                let outer = read_corners(r)?;
                let width = r.f64()?;
                let color = read_color(r)?;
                if r.remaining() != 0 {
                    return None;
                }
                layer
                    .fill_round(outer, loom_render::picture_layer::host::inside(outer, width), transform, color)
                    .ok()?;
            }
            1 => {
                let transform = r.affine()?;
                let clip = read_corners(r)?;
                let gradient = decode_gradient(r)?;
                if r.remaining() != 0 {
                    return None;
                }
                gradient.draw(layer, clip, transform)?;
            }
            2 => {
                let transform = r.affine()?;
                let path = decode_path_draw(r)?;
                if r.remaining() != 0 {
                    return None;
                }
                path.draw(layer, transform)?;
            }
            3 => {
                let image = read_image(r)?;
                let frame = r.frame()?;
                let transform = r.affine()?;
                let flags = r.u8()?;
                if flags & !7 != 0 {
                    return None;
                }
                let tint = if flags & 2 != 0 { Some(read_color(r)?) } else { None };
                let clip = if flags & 4 != 0 { Some(read_corners(r)?) } else { None };
                let opacity = read_f32(r)?;
                if r.remaining() != 0 {
                    return None;
                }
                paint_pixels(layer, image, frame, transform, flags & 1 != 0, tint, clip, opacity)?;
            }
            _ => return None,
        }
        Some(())
    })
}

pub(crate) fn read(id: u64, copy: impl FnOnce(&[u8]) -> bool) -> bool {
    let Some(picture) = crate::held(id) else { return false };
    if let Some(layers) = picture.downcast_ref::<Layers>() {
        return layers.0.lock().is_ok_and(|stack| stack.last().is_some_and(|layer| copy(layer.bgra())));
    }
    picture.downcast_ref::<loom_render::picture::PictureBitmap>().is_some_and(|bitmap| copy(bitmap.bgra()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DONE, free};
    use loom_render::context::codec::Writer;

    fn write_f32(w: &mut Writer, v: f32) {
        w.u32(v.to_bits());
    }

    fn write_bgra(w: &mut Writer, bgra: [f32; 4]) {
        for v in bgra {
            write_f32(w, v);
        }
    }

    fn write_corners(w: &mut Writer, frame: Frame, radius: f64, bits: u8) {
        w.frame(frame);
        w.f64(radius);
        w.u8(bits);
    }

    fn run_draw(mut packet: Vec<u8>) -> Option<()> {
        packet.insert(0, 3);
        let answer = crate::context::render(&packet);
        assert_eq!((answer.id, answer.length), (0, 0));
        assert!(matches!(answer.state, DONE | crate::REFUSED));
        (answer.state == DONE).then_some(())
    }

    #[test]
    fn the_canvas_reports_its_actual_pixel_edges_in_points() {
        let frame = Rect { x: -1.25, y: 0.75, width: 11., height: 7.5 };
        let canvas = open(frame, Some(2.)).unwrap();
        assert_eq!((canvas.width, canvas.height), (23, 16));
        assert_eq!((canvas.frame.x, canvas.frame.y), (-1.5, 0.5));
        assert_eq!((canvas.frame.width, canvas.frame.height), (11.5, 8.));
        assert!(free(canvas.answer.id));
        assert!(open(frame, Some(0.)).is_none());
        let wide = Rect { width: 16380., height: 2., ..Rect::default() };
        let canvas = open(wide, Some(3.)).unwrap();
        assert_eq!((canvas.scale, canvas.width, canvas.height), (0.5, 8190, 1));
        assert!(free(canvas.answer.id));
        assert!(open(wide, None).is_none());
    }

    #[test]
    fn packet_border_matches_picture_layer_fill_round() {
        let f = Frame { x: 0., y: 0., width: 12., height: 10. };
        let canvas = open(Rect { x: 0., y: 0., width: 12., height: 10. }, None).unwrap();
        assert_eq!(canvas.answer.state, DONE);
        let mut w = Writer::new();
        w.u64(canvas.answer.id);
        w.u8(0);
        w.affine(Affine::IDENTITY);
        write_corners(&mut w, f, 3., 15);
        w.f64(2.);
        write_bgra(&mut w, [0.2, 0.5, 0.9, 0.8]);
        assert!(run_draw(w.into_bytes()).is_some());

        let mut expected = PictureLayer::covering(f).unwrap();
        let outer = CornerClip { frame: f, radius: 3., corners: [true; 4], smooth: false };
        let inner = loom_render::picture_layer::host::inside(outer, 2.);
        expected.fill_round(outer, inner, Affine::IDENTITY, loom_pixels::premultiplied([0.2, 0.5, 0.9, 0.8])).unwrap();

        let mut actual = vec![0u8; 12 * 10 * 4];
        assert!(read(canvas.answer.id, |b| crate::read(b, &mut actual)));
        assert_eq!(actual, expected.bgra());
        assert!(actual.iter().any(|&v| v > 0));
        assert!(free(canvas.answer.id));
    }

    #[test]
    fn packet_gradient_matches_picture_layer_draw_gradient() {
        let f = Frame { x: 0., y: 0., width: 10., height: 8. };
        let colors = [[0., 0., 1., 1.], [0., 1., 0.2, 0.5], [1., 0.2, 0., 1.]];
        let places = [0., 0.4, 1.];
        for (kind, spread) in [(0u8, Spread::Axial), (1, Spread::Radial), (2, Spread::Conic)] {
            let canvas = open(Rect { x: 0., y: 0., width: 10., height: 8. }, None).unwrap();
            let mut w = Writer::new();
            w.u64(canvas.answer.id);
            w.u8(1);
            w.affine(Affine::IDENTITY);
            write_corners(&mut w, f, 2., 15);
            w.u8(kind);
            for v in [0.1, 0.2, 0.9, 0.8] { w.f64(v); }
            w.u32(colors.len() as u32);
            for c in colors { write_bgra(&mut w, c); }
            w.u32(places.len() as u32);
            for p in places { w.f64(p); }
            assert!(run_draw(w.into_bytes()).is_some());

            let mut expected = PictureLayer::covering(f).unwrap();
            let clip = CornerClip { frame: f, radius: 2., corners: [true; 4], smooth: false };
            let grad = Gradient {
                spread,
                size: [10., 8.],
                start: [0.1, 0.2],
                end: [0.9, 0.8],
                colors: &colors,
                places: Some(&places),
            };
            expected.draw_gradient(&grad, clip, Affine::IDENTITY).unwrap();

            let mut actual = vec![0u8; 10 * 8 * 4];
            assert!(read(canvas.answer.id, |b| crate::read(b, &mut actual)));
            assert_eq!(actual, expected.bgra());
            assert!(actual.iter().any(|&v| v > 0));
            assert!(free(canvas.answer.id));
        }
    }

    #[test]
    fn packet_path_matches_picture_layer_draw_path() {
        let f = Frame { x: 0., y: 0., width: 16., height: 16. };
        let canvas = open(Rect { x: 0., y: 0., width: 16., height: 16. }, None).unwrap();
        let mut w = Writer::new();
        w.u64(canvas.answer.id);
        w.u8(2);
        w.affine(Affine::IDENTITY);
        write_bgra(&mut w, [0.1, 0.8, 0.2, 0.7]);
        write_bgra(&mut w, [0.9, 0.2, 0.1, 1.]);
        for v in [2.5, 8., 0.1, 0.9] { w.f64(v); }
        w.u8(1);
        w.u8(2);
        w.bool(true);
        w.u32(5);
        w.u8(0); w.f64(2.); w.f64(2.);
        w.u8(1); w.f64(14.); w.f64(2.);
        w.u8(2); for v in [14., 8., 10., 14., 6., 14.] { w.f64(v); }
        w.u8(1); w.f64(2.); w.f64(12.);
        w.u8(3);
        assert!(run_draw(w.into_bytes()).is_some());

        let elems = [
            Element::Move([2., 2.]),
            Element::Line([14., 2.]),
            Element::Curve([14., 8.], [10., 14.], [6., 14.]),
            Element::Line([2., 12.]),
            Element::Close,
        ];
        let mut expected = PictureLayer::covering(f).unwrap();
        let pen = Pen { width: 2.5, miter_limit: 8., cap: Cap::Round, join: Join::Bevel };
        expected
            .draw_path(
                &elems,
                Affine::IDENTITY,
                loom_pixels::premultiplied([0.1, 0.8, 0.2, 0.7]),
                true,
                loom_pixels::premultiplied([0.9, 0.2, 0.1, 1.]),
                &pen,
                0.1..0.9,
                &[],
            )
            .unwrap();

        let mut actual = vec![0u8; 16 * 16 * 4];
        assert!(read(canvas.answer.id, |b| crate::read(b, &mut actual)));
        assert_eq!(actual, expected.bgra());
        assert!(actual.iter().any(|&v| v > 0));
        assert!(free(canvas.answer.id));
    }

    #[test]
    fn packet_pixels_matches_nearest_tint_clip_and_opacity() {
        let f = Frame { x: 0., y: 0., width: 8., height: 8. };
        let src = [40, 80, 120, 200, 10, 20, 30, 255, 60, 90, 150, 255, 0, 128, 255, 255];
        let canvas = open(Rect { x: 0., y: 0., width: 8., height: 8. }, None).unwrap();
        let mut w = Writer::new();
        w.u64(canvas.answer.id);
        w.u8(3);
        w.u32(2); w.u32(2); w.u32(8); w.bytes_slice(&src);
        w.frame(f);
        w.affine(Affine::IDENTITY);
        w.u8(7);
        write_bgra(&mut w, [0.5, 0.25, 1., 1.]);
        write_corners(&mut w, f, 2., 15);
        write_f32(&mut w, 0.5);
        assert!(run_draw(w.into_bytes()).is_some());

        let mut expected = PictureLayer::covering(f).unwrap();
        let mut group = expected.empty();
        let img = loom_pixels::Image::new(&src, 2, 2, 8).unwrap();
        let clip = CornerClip { frame: f, radius: 2., corners: [true; 4], smooth: false };
        group
            .draw_pixels(img, f, Affine::IDENTITY, true, Some(loom_pixels::premultiplied([0.5, 0.25, 1., 1.])), Some(clip))
            .unwrap();
        expected.composite(&group, 0.5).unwrap();

        let mut actual = vec![0u8; 8 * 8 * 4];
        assert!(read(canvas.answer.id, |b| crate::read(b, &mut actual)));
        assert_eq!(actual, expected.bgra());
        assert!(actual.iter().any(|&v| v > 0));
        assert!(free(canvas.answer.id));
    }

    #[test]
    fn packet_rejects_malformed_inputs() {
        let canvas = open(Rect { x: 0., y: 0., width: 2., height: 2. }, None).unwrap();
        let mut bad_op = Writer::new();
        bad_op.u64(canvas.answer.id);
        bad_op.u8(9);
        assert!(run_draw(bad_op.into_bytes()).is_none());
        let mut bad_flags = Writer::new();
        bad_flags.u64(canvas.answer.id);
        bad_flags.u8(3);
        bad_flags.u32(1); bad_flags.u32(1); bad_flags.u32(4); bad_flags.bytes_slice(&[0, 0, 0, 255]);
        bad_flags.frame(Frame { x: 0., y: 0., width: 1., height: 1. });
        bad_flags.affine(Affine::IDENTITY);
        bad_flags.u8(8);
        write_f32(&mut bad_flags, 1.);
        assert!(run_draw(bad_flags.into_bytes()).is_none());
        assert!(free(canvas.answer.id));
    }
}
