use super::{Corners, Pixel, Rect, Transform, change};
use loom_render::{
    Frame,
    geometry::Affine,
    picture_layer::{
        CornerClip,
        host::{self, Blend, Content, Layer, Surface},
    },
};

#[repr(C)]
pub(crate) struct Node {
    frame: Rect,
    played: Rect,
    picture: Rect,
    path: Rect,
    page: Rect,
    previous: Rect,
    transform: Transform,
    fill: Pixel,
    border: Pixel,
    anchor_x: f64,
    anchor_y: f64,
    slide_x: f64,
    slide_y: f64,
    scroll_x: f64,
    scroll_y: f64,
    radius: f64,
    width: f64,
    opacity: f64,
    part: f64,
    first: usize,
    count: usize,
    mask: usize,
    corners: u32,
    hidden: bool,
    protected: bool,
    clips: bool,
    hard: bool,
    gradient: bool,
    has_fill: bool,
    has_border: bool,
    has_picture: bool,
    has_path: bool,
    has_page: bool,
    has_previous: bool,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Area {
    frame: Rect,
    has_page: bool,
}

#[repr(C)]
pub(crate) struct Paint {
    transform: Transform,
    clip: Corners,
    frame: Rect,
    scale: f64,
    kind: u32,
    clipped: bool,
}

pub(crate) type Read = extern "C" fn(u64, usize, bool) -> Node;
pub(crate) type Draw = extern "C" fn(u64, usize, Paint);

struct Host {
    id: u64,
    canvas: u64,
    read: Read,
    draw: Option<Draw>,
}

impl From<Frame> for Rect {
    fn from(f: Frame) -> Self {
        Self {
            x: f.x,
            y: f.y,
            width: f.width,
            height: f.height,
        }
    }
}

impl From<CornerClip> for Corners {
    fn from(c: CornerClip) -> Self {
        let bits = c
            .corners
            .iter()
            .enumerate()
            .fold(0, |b, (i, v)| b | u32::from(*v) << i);
        Self {
            frame: c.frame.into(),
            radius: c.radius,
            bits,
        }
    }
}

impl From<Affine> for Transform {
    fn from(t: Affine) -> Self {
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

impl Surface for Host {
    fn layer(&self, index: usize, measuring: bool) -> Layer {
        let n = (self.read)(self.id, index, measuring);
        Layer {
            frame: n.frame.into(),
            anchor: [n.anchor_x, n.anchor_y],
            transform: n.transform.into(),
            motion: (n.played.width != 1.
                || n.played.height != 1.
                || n.played.x != 0.
                || n.played.y != 0.
                || n.slide_x != 0.
                || n.slide_y != 0.)
                .then(|| {
                    host::motion(
                        n.frame.into(),
                        [n.anchor_x, n.anchor_y],
                        n.transform.into(),
                        [n.slide_x, n.slide_y],
                        n.played.into(),
                    )
                }),
            scroll: [n.scroll_x, n.scroll_y],
            children: n.first..n.first.saturating_add(n.count),
            mask: (n.mask != 0).then_some(n.mask),
            opacity: n.opacity as f32,
            hidden: n.hidden,
            protected: n.protected,
            clips: n.clips,
            hard: n.hard,
            radius: n.radius,
            corners: std::array::from_fn(|i| n.corners & (1 << i) != 0),
            fill: n.has_fill.then(|| n.fill.channels()),
            border: n.has_border.then(|| n.border.channels()),
            width: n.width,
            gradient: n.gradient,
            path: n.has_path.then(|| n.path.into()),
            picture: n.has_picture.then(|| n.picture.into()),
            page: n.has_page.then(|| n.page.into()),
            previous: n.has_previous.then(|| (n.previous.into(), n.part as f32)),
        }
    }

    fn paint(&self, index: usize, t: Affine, content: Content) {
        let Some(draw) = self.draw else { return };
        let mut paint = Paint {
            transform: t.into(),
            clip: Corners {
                frame: Rect::default(),
                radius: 0.,
                bits: 0,
            },
            frame: Rect::default(),
            scale: 1.,
            kind: 0,
            clipped: false,
        };
        match content {
            Content::Gradient(clip) => paint.clip = clip.into(),
            Content::Path => paint.kind = 1,
            Content::Page(frame, scale) => {
                paint.kind = 2;
                paint.frame = frame.into();
                paint.scale = scale;
            }
            Content::Picture(frame, clip, across) => {
                paint.kind = 3;
                paint.frame = frame.into();
                paint.scale = across;
                if let Some(clip) = clip {
                    paint.clipped = true;
                    paint.clip = clip.into();
                }
            }
            Content::Previous(frame) => {
                paint.kind = 4;
                paint.frame = frame.into();
            }
        }
        draw(self.id, index, paint);
    }

    fn begin(&self) -> bool {
        change(self.canvas, |stack| {
            let child = stack.last()?.empty();
            stack.push(child);
            Some(())
        })
    }

    fn end(&self, operation: Blend) {
        let (code, alpha) = match operation {
            Blend::Over(alpha) => (1, alpha),
            Blend::Mask => (2, 1.),
            Blend::Cross(part) => (3, part),
        };
        super::group(self.canvas, code, alpha);
    }

    fn fill(&self, t: Affine, outer: CornerClip, hole: Option<CornerClip>, color: [f32; 4]) {
        change(self.canvas, |stack| {
            stack.last_mut()?.fill_round(outer, hole, t, color).ok()
        });
    }

    fn clip(&self, t: Affine, clip: CornerClip) {
        super::keep_round(
            self.canvas,
            loom_render::picture_layer::context::inverse(t).into(),
            t.magnitude(),
            clip.into(),
        );
    }
}

pub(crate) fn area(id: u64, read: Read, snapshot: bool, visible: Rect, scale: f64) -> Area {
    let host = Host {
        id,
        canvas: 0,
        read,
        draw: None,
    };
    host::area(&host, (!snapshot).then(|| visible.into()), scale)
        .map(|(frame, has_page)| Area {
            frame: frame.into(),
            has_page,
        })
        .unwrap_or_default()
}

pub(crate) fn draw(
    id: u64,
    read: Read,
    draw: Draw,
    canvas: u64,
    t: Transform,
    alpha: f32,
    capture: bool,
    snapshot: bool,
) -> bool {
    let host = Host {
        id,
        canvas,
        read,
        draw: Some(draw),
    };
    host::draw(&host, t.into(), alpha, capture, snapshot);
    !(capture && super::clear(canvas))
}
