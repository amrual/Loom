use super::{
    Affine, Cap, Element, Frame, Join, Look, Pen, PictureLayer, Place, Round, device_inverse,
};
use loom_pixels::{Image, Ink, Outline};

#[derive(Clone)]
struct Style {
    transform: Affine,
    fill: [f32; 4],
    stroke: [f32; 4],
    pen: Pen,
    dash: Vec<f64>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            transform: Affine::IDENTITY,
            fill: [0., 0., 0., 1.],
            stroke: [0., 0., 0., 1.],
            pen: Pen {
                width: 1.,
                cap: Cap::Butt,
                join: Join::Miter,
                miter_limit: 10.,
            },
            dash: Vec::new(),
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Context {
    current: Style,
    stack: Vec<Style>,
}

pub enum Command<'a> {
    Save,
    Restore,
    Concat(Affine),
    Fill([f32; 4]),
    Stroke([f32; 4]),
    Width(f64),
    End(Cap),
    Corner(Join),
    Dash(&'a [f64]),
    Draw(Mode, Shape<'a>),
    Image(Image<'a>, Frame, Source),
}

pub enum Mode {
    Clip,
    Fill,
    Stroke(f64),
}
pub enum Shape<'a> {
    Rect(Frame),
    Ellipse(Frame),
    Path(&'a [Element]),
}
#[derive(PartialEq, Eq)]
pub enum Source {
    Mask,
    Text,
    Image,
}

fn place(t: Affine) -> Place {
    Place {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: t.tx,
        ty: t.ty,
    }
}

pub fn inverse(t: Affine) -> Affine {
    let Some((p, _)) = device_inverse(t) else {
        return t;
    };
    Affine {
        a: p.a,
        b: p.b,
        c: p.c,
        d: p.d,
        tx: p.tx,
        ty: p.ty,
    }
}

fn edges(f: Frame) -> [f64; 4] {
    [f.x, f.y, f.x + f.width, f.y + f.height]
}

impl PictureLayer {
    pub fn ink_bounds(&self) -> (Frame, f64) {
        let area = self.0.area();
        let bounds = Frame {
            x: area.columns.start as f64,
            y: area.rows.start as f64,
            width: area.columns.end as f64 - area.columns.start as f64,
            height: area.rows.end as f64 - area.rows.start as f64,
        };
        let t = self
            .1
            .as_ref()
            .map_or(Affine::IDENTITY, |s| s.current.transform);
        (inverse(t).bounds(bounds), t.magnitude())
    }

    pub fn paint(&mut self, command: Command<'_>) {
        let context = self.1.get_or_insert_with(Default::default);
        let style = &mut context.current;
        let ink = &mut self.0;
        match command {
            Command::Save => {
                context.stack.push(style.clone());
                ink.save();
            }
            Command::Restore => {
                if let Some(s) = context.stack.pop() {
                    *style = s;
                    ink.restore();
                }
            }
            Command::Concat(t) => style.transform = t.then(style.transform),
            Command::Fill(c) => style.fill = c,
            Command::Stroke(c) => style.stroke = c,
            Command::Width(w) => style.pen.width = w,
            Command::End(cap) => style.pen.cap = cap,
            Command::Corner(join) => style.pen.join = join,
            Command::Dash(pattern) => style.dash = pattern.to_vec(),
            Command::Draw(mode, shape) => style.draw(ink, mode, shape),
            Command::Image(image, frame, source) => style.image(ink, image, frame, source),
        }
    }
}

impl Style {
    fn draw(&self, ink: &mut Ink, mode: Mode, shape: Shape<'_>) {
        use Element::*;
        let t = self.transform;
        let upright = t.b == 0. && t.c == 0.;
        let path;
        let outline = match shape {
            Shape::Rect(rect) if upright && !matches!(mode, Mode::Stroke(_)) => {
                Outline::Rect(edges(t.bounds(rect)))
            }
            shape => {
                let elements: &[Element] = match shape {
                    Shape::Rect(rect) => {
                        let [x, y, r, b] = edges(rect);
                        path = [
                            Move([x, y]),
                            Line([r, y]),
                            Line([r, b]),
                            Line([x, b]),
                            Close,
                            Close,
                        ];
                        &path[..5]
                    }
                    Shape::Ellipse(rect) => {
                        let [x, y, r, b] = edges(rect);
                        let (cx, cy) = (x + rect.width / 2., y + rect.height / 2.);
                        let k = 0.5522847498307936;
                        let (w, h) = (rect.width / 2. * k, rect.height / 2. * k);
                        path = [
                            Move([r, cy]),
                            Curve([r, cy + h], [cx + w, b], [cx, b]),
                            Curve([cx - w, b], [x, cy + h], [x, cy]),
                            Curve([x, cy - h], [cx - w, y], [cx, y]),
                            Curve([cx + w, y], [r, cy - h], [r, cy]),
                            Close,
                        ];
                        &path
                    }
                    Shape::Path(p) => p,
                };
                Outline::Path {
                    elements,
                    place: place(t),
                    unit: t.magnitude(),
                }
            }
        };
        match mode {
            Mode::Clip => ink.clip(&outline),
            Mode::Fill => ink.fill(&outline, self.fill),
            Mode::Stroke(width) => {
                if let Outline::Path {
                    elements,
                    place,
                    unit,
                } = outline
                {
                    ink.stroke(
                        elements,
                        self.stroke,
                        &Pen { width, ..self.pen },
                        &self.dash,
                        &place,
                        unit,
                    )
                }
            }
        }
    }

    fn image(&self, ink: &mut Ink, image: Image<'_>, mut frame: Frame, source: Source) {
        let t = self.transform;
        let inv = inverse(t);
        let upright = t.a > 0. && t.d > 0. && t.b == 0. && t.c == 0.;
        if source == Source::Text && upright {
            let (x, y) = t.apply(frame.x, frame.y);
            (frame.x, frame.y) = inv.apply(x.round(), y.round());
        }
        let bounds = t.bounds(frame);
        let edge = Round {
            middle: [frame.x + frame.width / 2., frame.y + frame.height / 2.],
            size: [frame.width, frame.height],
            radius: 0.,
            corners: [true; 4],
            unit: t.magnitude(),
            continuous: false,
        };
        if source == Source::Mask {
            return ink.clip_mask(
                &image,
                edges(bounds),
                [frame.x, frame.y + frame.height],
                &edge,
                &place(inv),
            );
        }
        let [w, h] = image.size();
        let (x, y) = (bounds.x.round(), bounds.y.round());
        if upright
            && [
                bounds.x - x,
                bounds.y - y,
                bounds.width - w as f64,
                bounds.height - h as f64,
            ]
            .iter()
            .all(|n| n.abs() < 0.001)
        {
            return ink.composite(&image, x as i64, y as i64);
        }
        let look = Look {
            image,
            corner: [frame.x, frame.y],
            size: edge.size,
            is_nearest: false,
            tint: None,
        };
        ink.draw_image(&look, edges(bounds), &place(inv), &edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn saving_restores_the_transform_and_ink_together() {
        let frame = rect(0., 0., 6., 4.);
        let mut layer = PictureLayer::covering(frame).unwrap();
        for op in [
            Command::Fill([0., 0., 1., 1.]),
            Command::Save,
            Command::Concat(Affine {
                a: 2.,
                d: 2.,
                tx: 2.,
                ..Affine::IDENTITY
            }),
            Command::Draw(Mode::Clip, Shape::Rect(rect(0., 0., 1., 2.))),
            Command::Fill([1., 0., 0., 1.]),
            Command::Draw(Mode::Fill, Shape::Rect(frame)),
        ] {
            layer.paint(op)
        }
        assert_eq!(layer.ink_bounds(), (rect(0., 0., 1., 2.), 2.));
        layer.paint(Command::Restore);
        layer.paint(Command::Restore);
        assert_eq!(layer.ink_bounds(), (frame, 1.));
        layer.paint(Command::Draw(Mode::Fill, Shape::Rect(rect(1., 0., 1., 4.))));
        for row in layer.bgra().chunks_exact(24) {
            assert_eq!(
                &row[..16],
                &[0, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 255, 255, 0, 0, 255]
            );
            assert_eq!(&row[16..], &[0; 8]);
        }
    }

    #[test]
    fn text_snaps_to_whole_pixels_at_fractional_offsets() {
        let mut layer = PictureLayer::covering(rect(0., 0., 4., 1.)).unwrap();
        let src = [10, 20, 30, 255, 40, 50, 60, 255];
        let image = Image::new(&src, 2, 1, 8).unwrap();
        layer.paint(Command::Image(image, rect(0.75, 0., 2., 1.), Source::Text));
        assert_eq!(&layer.bgra()[4..12], &src);
        assert_eq!(layer.bgra()[3], 0);
        assert_eq!(layer.bgra()[15], 0);
    }

    #[test]
    fn far_shapes_fill_the_whole_picture_and_empty_ones_nothing() {
        let whole = rect(0., 0., 40., 40.);
        let painted = |commands: Vec<Command<'_>>| {
            let mut layer = PictureLayer::covering(whole).unwrap();
            commands
                .into_iter()
                .for_each(|command| layer.paint(command));
            layer
                .bgra()
                .chunks_exact(4)
                .filter(|pixel| pixel[3] > 0)
                .count()
        };
        for (area, pixels) in [
            (rect(-1e12, -1e12, 3e12, 3e12), 1600),
            (rect(5., 5., 0., 10.), 0),
            (rect(f64::INFINITY, f64::INFINITY, 0., 0.), 0),
            (Frame::default(), 0),
        ] {
            assert_eq!(
                painted(vec![Command::Draw(Mode::Fill, Shape::Rect(area))]),
                pixels
            );
            assert_eq!(
                painted(vec![Command::Draw(Mode::Fill, Shape::Ellipse(area))]),
                pixels
            );
            let clip = Command::Draw(Mode::Clip, Shape::Rect(area));
            assert_eq!(
                painted(vec![clip, Command::Draw(Mode::Fill, Shape::Rect(whole))]),
                pixels
            );
        }
    }
}
