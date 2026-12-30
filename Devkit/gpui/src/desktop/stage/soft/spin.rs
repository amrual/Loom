use super::{Capture, Placement, flat, turn_layer};
use crate::desktop::{
    media, stage::{Fill, Item, Shape, Stage, replay}, window::staged_at,
};
use gpui::{Bounds, CornerCurve, Corners, Pixels, Point};
use loom_render::{
    Frame,
    clip::RoundedRect,
    drawing::{self, PictureTurn, Rgba},
    geometry::{Affine, Edges},
    list::BoxShape,
    runtime::packed,
    turns::{even, turned_scale},
};
use std::rc::Rc;
use tiny_skia::Transform;

#[derive(Clone)]
pub(in crate::desktop::stage) struct Spin {
    body: Body,
    by: Point<Pixels>,
    clip: Bounds<Pixels>,
}

#[derive(Clone)]
enum Body {
    Picture(Rc<Picture>),
    Fill(Rc<Stretch>),
}

struct Stretch {
    clock: PictureTurn,
    under: Affine,
    shape: BoxShape,
    is_snapped: bool,
    ink: (Rgba, f64),
}

struct Picture {
    clock: PictureTurn,
    under: Affine,
    local: Affine,
    size: f64,
    image: media::Draw,
    curve: CornerCurve,
    inside: Bounds<Pixels>,
    outside: Bounds<Pixels>,
    clips: Vec<flat::RoundedArea>,
    opacity: f32,
}

fn affine(t: drawing::Affine) -> Affine {
    Affine { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty }
}

impl Stretch {
    fn outline(&self, t: drawing::Affine, scale: f32) -> RoundedRect {
        let BoxShape { frame, radii, smooth } = self.shape.transformed(affine(t).then(self.under));
        if self.is_snapped { return RoundedRect::pixels(BoxShape { frame, radii, smooth }, scale.into()) }
        RoundedRect { rect: Edges::frame(frame), radii: radii.map(f64::from), smooth }
    }

    fn place(&self, outline: RoundedRect, scale: f32) -> (Bounds<Pixels>, Corners<Pixels>) {
        let BoxShape { frame: Frame { x, y, width, height }, radii: [a, b, c, d], .. } = outline.points(if self.is_snapped { scale.into() } else { 1. });
        (crate::desktop::stage::rect(x as f32, y as f32, width as f32, height as f32), crate::desktop::stage::corners(a, b, c, d))
    }

    fn shape(&self, time: f64, by: Point<Pixels>, scale: f32) -> Option<Shape> {
        let (bounds, corners) = self.place(self.outline(self.clock.sample(time)?, scale), scale);
        let ink = gpui::rgba(packed(self.ink.0, self.ink.1 * self.clock.opacity(time))).into();
        Some(Shape::Quad(bounds + by, corners, Fill::Solid(ink), Default::default(), gpui::rgba(0).into()))
    }
}

impl Spin {
    pub(in crate::desktop::stage) fn stretched(clock: PictureTurn, under: Affine, shape: BoxShape, is_snapped: bool, ink: (Rgba, f64)) -> Option<Self> {
        #[cfg(test)]
        if crate::desktop::stage::cycle::REFUSES.get() {
            return None;
        }
        let body = Body::Fill(Rc::new(Stretch { clock, under, shape, is_snapped, ink }));
        Some(Self { body, by: Point::default(), clip: Bounds::default() })
    }

    pub(in crate::desktop) fn ends(&self, scale: f32) -> Option<Edges> {
        let Body::Fill(p) = &self.body else { return None };
        let [a, b] = p.clock.ends()?.map(|t| p.outline(t, scale).rect);
        Some(Edges { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) })
    }

    pub(in crate::desktop::stage) fn reach(&self, scale: f32) -> Bounds<Pixels> {
        let (Body::Fill(p), Some(area)) = (&self.body, self.ends(scale)) else { return self.clip };
        p.place(RoundedRect { rect: area, ..Default::default() }, scale).0 + self.by
    }

    pub(in crate::desktop::stage) fn over(self, item: &Item, scale: f32) -> Option<Self> {
        let Body::Fill(p) = &self.body else { return Some(self) };
        (p.shape(p.clock.composed, self.by, scale)? == item.shape).then_some(Self { clip: item.clip, ..self })
    }

    pub(in crate::desktop::stage) fn capture(s: &Stage, clock: PictureTurn, under: Affine, local: Affine, size: f64, opacity: f32) -> Option<(usize, Self)> {
        #[cfg(test)]
        if crate::desktop::stage::cycle::REFUSES.get() {
            return None;
        }
        let [Capture { start, outer: Some(outer) }] = &s.layers.open[..] else { return None };
        let [Item { shape: Shape::Image(draw), clip: inside, curve }] = s.frame.items.get(*start..)? else { return None };
        let clip = *outer.last()?;
        let bounds = draw.bounds.size;
        let diameter = f32::from(bounds.width).hypot(f32::from(bounds.height)) * s.scale;
        if !even(under) || (diameter * (under.a.max(under.d) / size) as f32 + 2.).powi(2) > super::TURNING_AREA {
            return None;
        }
        let image = Picture {
            clock, under, local, size, image: draw.clone(), curve: *curve,
            inside: *inside, outside: clip, clips: s.layers.clips.clone(), opacity,
        };
        Some((*start, Self { body: Body::Picture(Rc::new(image)), by: Point::default(), clip }))
    }

    pub(in crate::desktop::stage) fn placed(&self, by: Point<Pixels>, clip: Bounds<Pixels>) -> Self {
        Self { body: self.body.clone(), by: self.by + by, clip }
    }

    pub(in crate::desktop::stage) fn current(&self) -> bool {
        match &self.body {
            Body::Picture(p) => p.clock.composed == staged_at(),
            Body::Fill(p) => p.clock.composed == staged_at(),
        }
    }

    pub(in crate::desktop::stage) fn item(&self, s: &mut Stage, time: f64) -> Option<Item> {
        let p = match &self.body {
            Body::Picture(p) => p,
            Body::Fill(p) => {
                return Some(Item { shape: p.shape(time, self.by, s.scale)?, clip: self.clip, curve: CornerCurve::Circular });
            }
        };
        let t = p.clock.sample(time)?;
        let t = affine(t).then(p.under);
        if turned_scale(t) != p.size { return None; }
        let upright = even(t);
        let t = p.local.then(t);
        if upright && p.clips.is_empty() {
            let place = |b: Bounds<Pixels>| {
                let [x, y, w, h] = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(|v| f64::from(f32::from(v)));
                crate::desktop::stage::rect((x * t.a + t.tx) as f32, (y * t.d + t.ty) as f32, (w * t.a) as f32, (h * t.d) as f32) + self.by
            };
            let mut draw = p.image.clone();
            draw.bounds = place(draw.bounds);
            draw.image = place(draw.image);
            draw.radii *= t.magnitude() as f32;
            draw.opacity *= p.opacity;
            return Some(Item { shape: Shape::Image(draw), clip: self.clip, curve: p.curve });
        }
        let turn = Placement {
            flat: Transform::from_row(t.a as f32, t.b as f32, t.c as f32, t.d as f32, t.tx as f32, t.ty as f32),
            depth: [0., 0., 1.],
        };
        if !turn.is_finite() { return None; }
        let start = s.frame.items.len();
        let curve = std::mem::take(&mut s.curve);
        s.frame.items.push(Item { shape: Shape::Image(p.image.clone()), clip: p.inside, curve: p.curve });
        s.clips.push(p.outside);
        let done = turn_layer(s, start, turn, p.clips.clone(), p.opacity);
        s.clips.pop();
        s.curve = curve;
        s.layers.forget(start);
        if done && s.frame.items.len() == start {
            let empty = media::Draw { opacity: 0., ..p.image.clone() };
            return Some(Item { shape: Shape::Image(empty), clip: self.clip, curve: p.curve });
        }
        if !done || s.frame.items.len() != start + 1 {
            s.frame.items.truncate(start);
            return None;
        }
        let item = s.frame.items.pop()?;
        let shape = replay::set_down(&item.shape, self.by, &self.clip, s.scale, |_, _| unreachable!())?;
        Some(Item { shape, clip: self.clip, curve: item.curve })
    }
}
