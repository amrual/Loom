use super::{
    Pixel, Rect, Transform, paint_gradient, paint_path, read_color, read_image, with_layer,
};
use crate::{DONE, LoomBridgeAnswer, REFUSED_ANSWER, bytes, find, keep};
use loom_render::{
    Frame,
    context::codec::{Reader, Writer},
    geometry::Affine,
    picture_layer::{
        CornerClip, PictureLayer,
        host::{self, Blend, Content, Layer, Surface},
    },
};
use std::{cell::RefCell, sync::Mutex};

#[repr(C)]
pub(crate) struct Node {
    frame: Rect,
    played: Rect,
    picture: host::Picture,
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
pub(crate) struct Drawing {
    canvas: super::Canvas,
    area: Rect,
    requests: LoomBridgeAnswer,
    plan: u64,
    count: u32,
    has_page: bool,
    reused: bool,
}

pub(crate) type Read = extern "C" fn(u64, usize, bool) -> Node;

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

fn to_layer(n: Node) -> Layer {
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
        picture: n.has_picture.then_some(n.picture),
        page: n.has_page.then(|| n.page.into()),
        previous: n.has_previous.then(|| (n.previous.into(), n.part as f32)),
    }
}

enum Op {
    Begin,
    End(Blend),
    Fill(Affine, CornerClip, Option<CornerClip>, [f32; 4]),
    Clip(Affine, CornerClip),
    Paint(usize, Affine, Content),
}

struct Plan {
    canvas: u64,
    capture: bool,
    paints: u32,
    ops: Vec<Op>,
}

struct Planner {
    id: u64,
    read: Read,
    ops: RefCell<Vec<Op>>,
    paints: RefCell<u32>,
}

impl Surface for Planner {
    fn layer(&self, index: usize, measuring: bool) -> Layer {
        to_layer((self.read)(self.id, index, measuring))
    }

    fn fill(&self, t: Affine, outer: CornerClip, hole: Option<CornerClip>, color: [f32; 4]) {
        self.ops.borrow_mut().push(Op::Fill(t, outer, hole, color));
    }

    fn paint(&self, index: usize, t: Affine, content: Content) {
        self.ops.borrow_mut().push(Op::Paint(index, t, content));
        let mut count = self.paints.borrow_mut();
        *count = count.saturating_add(1);
    }

    fn begin(&self) -> bool {
        self.ops.borrow_mut().push(Op::Begin);
        true
    }

    fn end(&self, operation: Blend) {
        self.ops.borrow_mut().push(Op::End(operation));
    }

    fn clip(&self, t: Affine, clip: CornerClip) {
        self.ops.borrow_mut().push(Op::Clip(t, clip));
    }
}

fn execute(
    stack: &mut Vec<PictureLayer>,
    ops: &[Op],
    mut payloads: Option<&mut Reader<'_>>,
    capture: bool,
) -> Option<bool> {
    for op in ops {
        match op {
            Op::Begin => {
                let child = stack.last()?.empty();
                stack.push(child);
            }
            Op::End(blend) => {
                let (top, others) = stack.split_last_mut()?;
                let parent = others.last_mut()?;
                match *blend {
                    Blend::Over(alpha) => parent.composite(top, alpha).ok()?,
                    Blend::Mask => parent.keep_alpha(top).ok()?,
                    Blend::Cross(part) => parent.cross(top, part).ok()?,
                }
                stack.pop();
            }
            Op::Fill(t, outer, hole, color) => {
                let _ = stack.last_mut()?.fill_round(*outer, *hole, *t, *color);
            }
            Op::Clip(t, clip) => {
                let canvas = stack.last_mut()?.ink().canvas_mut();
                let inv = loom_render::picture_layer::context::inverse(*t);
                let place = loom_pixels::Place {
                    a: inv.a,
                    b: inv.b,
                    c: inv.c,
                    d: inv.d,
                    tx: inv.tx,
                    ty: inv.ty,
                };
                let round = clip.coverage(t.magnitude());
                let mask = loom_pixels::round_coverage(canvas.whole(), &place, &round, None);
                canvas.keep(&mask);
            }
            Op::Paint(_, t, content) => {
                let r = payloads.as_deref_mut()?;
                if !r.bool()? {
                    continue;
                }
                let layer = stack.last_mut()?;
                match *content {
                    Content::Gradient(clip) => paint_gradient(r, layer, clip, *t)?,
                    Content::Path => paint_path(r, layer, *t)?,
                    Content::Page(frame, _) | Content::Previous(frame) => {
                        let image = read_image(r)?;
                        if frame.width > 0. && frame.height > 0. {
                            let _ = layer.draw_pixels(image, frame, *t, false, None, None);
                        }
                    }
                    Content::Picture(frame, clip, nearest) => {
                        let image = read_image(r)?;
                        let tint = if r.bool()? { Some(read_color(r)?) } else { None };
                        if frame.width > 0. && frame.height > 0. {
                            let _ = layer.draw_pixels(image, frame, *t, nearest, tint, clip);
                        }
                    }
                }
            }
        }
    }
    if let Some(r) = payloads && r.remaining() != 0 {
        return None;
    }
    Some(!capture || !stack.last_mut()?.ink().canvas().is_clear())
}

pub(crate) fn draw(
    id: u64,
    read: Read,
    canvas: u64,
    placement: Rect,
    scale: f64,
    alpha: f32,
    capture: bool,
    snapshot: bool,
    visible: Rect,
    cached: Rect,
) -> Drawing {
    let mut drawing = Drawing { requests: REFUSED_ANSWER, ..Drawing::default() };
    let planner = Planner {
        id,
        read,
        ops: RefCell::new(Vec::new()),
        paints: RefCell::new(0),
    };
    let (canvas, scale) = if canvas == 0 {
        let view = (!snapshot).then(|| visible.into());
        let Some((frame, has_page)) = host::area(&planner, view, scale) else { return drawing };
        if frame.width <= 0. || frame.height <= 0. { return drawing; }
        drawing.area = frame.into();
        drawing.has_page = has_page;
        if !has_page && frame == cached.into() {
            drawing.reused = true;
            return drawing;
        }
        let Some(opened) = super::open(drawing.area, Some(scale)) else { return drawing };
        drawing.canvas = opened;
        (drawing.canvas.answer.id, drawing.canvas.scale)
    } else {
        if with_layer(canvas, |stack| (!stack.is_empty()).then_some(())).is_none() { return drawing; }
        (canvas, scale)
    };
    let transform = Affine {
        a: placement.width * scale,
        d: placement.height * scale,
        tx: placement.x * scale,
        ty: placement.y * scale,
        ..Affine::IDENTITY
    };
    host::draw(&planner, transform, alpha, capture, snapshot);
    let ops = planner.ops.into_inner();
    let paints = planner.paints.into_inner();
    if paints == 0 {
        if with_layer(canvas, |stack| execute(stack, &ops, None, capture)) == Some(true) {
            drawing.requests = LoomBridgeAnswer::default();
        }
        return drawing;
    }
    drawing.requests = bytes(|| {
        let mut requests = Writer::with_capacity(paints as usize * 13);
        for op in &ops {
            if let Op::Paint(index, _, content) = *op {
                requests.u32(u32::try_from(index).ok()?);
                match content {
                    Content::Gradient(_) => requests.u8(0),
                    Content::Path => requests.u8(1),
                    Content::Page(_, page_scale) => {
                        requests.u8(2);
                        requests.f64(page_scale);
                    }
                    Content::Picture(_, _, _) => requests.u8(3),
                    Content::Previous(_) => requests.u8(4),
                }
            }
        }
        let plan = Plan { canvas, capture, paints, ops };
        let held = keep(|_: &Mutex<Option<Plan>>| 0, || Some(Mutex::new(Some(plan))));
        if held.state != DONE || held.id == 0 {
            return None;
        }
        drawing.plan = held.id;
        drawing.count = paints;
        Some(requests.into_bytes())
    });
    drawing
}

pub(crate) fn finish(reader: &mut Reader<'_>) -> Option<Vec<u8>> {
    let plan_id = reader.u64()?;
    let count = reader.u32()?;
    let plan = find::<Mutex<Option<Plan>>>(plan_id)?.lock().ok()?.take()?;
    if count != plan.paints {
        return None;
    }
    let ok = with_layer(plan.canvas, |stack| {
        execute(stack, &plan.ops, Some(reader), plan.capture)
    })?;
    Some(vec![u8::from(ok)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{free, picture_layer::{open, read}};

    extern "C" fn read_tree(_: u64, index: usize, _: bool) -> Node {
        let mut n = Node {
            frame: Rect { x: 0., y: 0., width: 4., height: 4. },
            played: Rect { x: 0., y: 0., width: 1., height: 1. },
            picture: host::Picture { width: 0., height: 0., scale: 1., gravity: 0, minify_nearest: false, magnify_nearest: false },
            path: Rect::default(),
            page: Rect::default(),
            previous: Rect::default(),
            transform: Transform { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. },
            fill: Pixel { blue: 0., green: 0., red: 0., alpha: 0. },
            border: Pixel { blue: 0., green: 0., red: 0., alpha: 0. },
            anchor_x: 0.5, anchor_y: 0.5,
            slide_x: 0., slide_y: 0., scroll_x: 0., scroll_y: 0.,
            radius: 0., width: 0., opacity: 1., part: 0.,
            first: 0, count: 0, mask: 0, corners: 15,
            hidden: false, protected: false, clips: false, hard: false,
            gradient: false, has_fill: false, has_border: false,
            has_picture: false, has_path: false, has_page: false, has_previous: false,
        };
        if index == 0 {
            n.has_fill = true;
            n.fill = Pixel { blue: 1., green: 0., red: 0., alpha: 1. };
            n.mask = 1;
        } else {
            n.has_picture = true;
            n.picture = host::Picture { width: 1., height: 1., scale: 1., gravity: 0, minify_nearest: true, magnify_nearest: true };
        }
        n
    }

    #[test]
    fn host_plan_draws_mask_and_picture_without_draw_callback() {
        let canvas = open(Rect { x: 0., y: 0., width: 4., height: 4. }, None).unwrap();
        let drawing = draw(0, read_tree, canvas.answer.id, Rect { x: 0., y: 0., width: 1., height: 1. }, 1., 1., true, false, Rect::default(), Rect::default());
        let ans = drawing.requests;
        assert_eq!(ans.state, DONE);
        let mut resp = vec![0u8; ans.length];
        assert!(crate::with::<Vec<u8>, _>(ans.id, |b| crate::read(b, &mut resp)).unwrap_or(false));
        assert!(free(ans.id));

        let mut r = Reader::new(&resp);
        let plan_id = drawing.plan;
        assert_ne!(plan_id, 0);
        assert_eq!(drawing.count, 1);
        assert_eq!(r.u32(), Some(1));
        assert_eq!(r.u8(), Some(3));
        assert_eq!(r.remaining(), 0);

        let mut req = Writer::new();
        req.u64(plan_id);
        req.u32(1);
        req.bool(true);
        req.u32(1); req.u32(1); req.u32(4); req.bytes_slice(&[0, 0, 0, 128]);
        req.bool(false);
        let done = finish(&mut Reader::new(&req.into_bytes())).unwrap();
        assert_eq!(done, vec![1]);
        assert!(free(plan_id));

        let mut pixels = [0u8; 64];
        assert!(read(canvas.answer.id, |b| crate::read(b, &mut pixels)));
        assert_eq!(&pixels[0..4], &[128, 0, 0, 128]);
        assert!(free(canvas.answer.id));
    }

    extern "C" fn read_solid(_: u64, _: usize, _: bool) -> Node {
        Node {
            frame: Rect { x: 0., y: 0., width: 2., height: 2. },
            played: Rect { x: 0., y: 0., width: 1., height: 1. },
            picture: host::Picture { width: 0., height: 0., scale: 1., gravity: 0, minify_nearest: false, magnify_nearest: false },
            path: Rect::default(),
            page: Rect::default(),
            previous: Rect::default(),
            transform: Transform { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. },
            fill: Pixel { blue: 0., green: 1., red: 0., alpha: 1. },
            border: Pixel { blue: 0., green: 0., red: 0., alpha: 0. },
            anchor_x: 0.5, anchor_y: 0.5,
            slide_x: 0., slide_y: 0., scroll_x: 0., scroll_y: 0.,
            radius: 0., width: 0., opacity: 1., part: 0.,
            first: 0, count: 0, mask: 0, corners: 15,
            hidden: false, protected: false, clips: false, hard: false,
            gradient: false, has_fill: true, has_border: false,
            has_picture: false, has_path: false, has_page: false, has_previous: false,
        }
    }

    #[test]
    fn a_flattened_layer_owns_its_extent_and_reuses_only_the_same_visible_area() {
        let place = Rect { width: 1., height: 1., ..Rect::default() };
        let render = |view, cached| draw(0, read_solid, 0, place, 2., 1., false, false, view, cached);
        let whole = Rect { width: 2., height: 2., ..Rect::default() };
        let drawn = render(whole, Rect::default());
        assert_eq!(drawn.requests.state, DONE);
        assert_eq!((drawn.canvas.width, drawn.canvas.height), (4, 4));
        assert!(free(drawn.canvas.answer.id));
        let kept = render(whole, drawn.area);
        assert!(kept.reused);
        assert_eq!(kept.canvas.answer.id, 0);
        let clipped = render(Rect { width: 0.5, ..whole }, drawn.area);
        assert!(!clipped.reused);
        assert_eq!((clipped.canvas.width, clipped.canvas.height), (1, 4));
        assert!(free(clipped.canvas.answer.id));
        let outside = render(Rect { x: 10., ..whole }, drawn.area);
        assert_eq!(outside.requests.state, REFUSED_ANSWER.state);
        assert_eq!(outside.canvas.answer.id, 0);
    }

    #[test]
    fn host_plan_without_paints_completes_in_one_call() {
        let canvas = open(Rect { x: 0., y: 0., width: 2., height: 2. }, None).unwrap();
        let drawing = draw(0, read_solid, canvas.answer.id, Rect { x: 0., y: 0., width: 1., height: 1. }, 1., 1., true, false, Rect::default(), Rect::default());
        let ans = drawing.requests;
        assert_eq!(ans.state, DONE);
        assert_eq!((drawing.plan, drawing.count, ans.id, ans.length), (0, 0, 0, 0));
        let mut pixels = [0u8; 16];
        assert!(read(canvas.answer.id, |b| crate::read(b, &mut pixels)));
        assert_eq!(&pixels[0..4], &[0, 255, 0, 255]);
        assert!(free(canvas.answer.id));
    }

    #[test]
    fn hard_edges_cover_whole_pixels_at_every_scale() {
        extern "C" fn card(hard: u64, _: usize, _: bool) -> Node {
            Node {
                frame: Rect { x: 4.4, y: 6.3, width: 20., height: 10. },
                fill: Pixel { blue: 1., green: 1., red: 1., alpha: 1. },
                hard: hard != 0,
                ..read_solid(0, 0, false)
            }
        }
        let area = Frame { x: -3., y: -3., width: 80., height: 70. };
        for scale in [1., 1.25, 1.5, 2., 3.75] {
            let device = Affine { a: scale, d: scale, ..Affine::IDENTITY };
            for hard in [false, true] {
                let planner = Planner { id: hard.into(), read: card, ops: RefCell::default(), paints: RefCell::default() };
                host::draw(&planner, device, 1., false, false);
                let mut stack = vec![PictureLayer::covering(device.bounds(area)).unwrap()];
                assert_eq!(execute(&mut stack, &planner.ops.into_inner(), None, false), Some(true));
                let pixels = stack[0].bgra();
                assert!(pixels.contains(&0) && pixels.contains(&255));
                assert_eq!(pixels.iter().all(|&v| v == 0 || v == 255), hard, "{scale}");
            }
        }
    }
}
