use super::{Fill, Item, Shape, Stage, replay::{self, LoomStretch}, text};
use gpui::{App, Bounds, ContentMask, CornerCurve, ImageId, Pixels, Point, Window, px};
use std::{rc::Rc, sync::Arc};

pub(super) const MIN_ITEMS: usize = 4;
pub(super) const MAX_ROW_PIXELS: f32 = 262_144.;
const MAX_ITEMS: usize = 4 * 1024 * 1024 / (size_of::<Item>() * 2);

pub(super) struct Row {
    pub(super) items: Box<[Item]>,
    outer: Bounds<Pixels>,
    pub(super) ink: Bounds<Pixels>,
    inner: Option<Bounds<Pixels>>,
    pub(super) pictures: Box<[ImageId]>,
    pub(super) texts: usize,
    alphas: Box<[(u32, f64)]>,
    _blocks: text::batch::Retained,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

pub(super) fn same_layer(left: &[Item], right: &[Item], equal: impl Fn(&Item, &Item) -> bool) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| {
        if equal(a, b) { return true; }
        let (Shape::Row(first, x), Shape::Row(second, y)) = (&a.shape, &b.shape) else { return false };
        a.clip == b.clip && a.curve == b.curve && x == y && first.outer == second.outer
            && first.ink == second.ink && first.items == second.items
    })
}

impl Stage {
    pub(super) fn retain_row(&mut self, stretch: &mut LoomStretch) -> bool {
        self.retain_row_with_alphas(stretch, Box::default())
    }

    pub(super) fn retain_row_with_alphas(&mut self, stretch: &mut LoomStretch, alphas: Box<[(u32, f64)]>) -> bool {
        let start = stretch.start as usize;
        let items = &self.frame.items[start..];
        if stretch.cut || items.len() < MIN_ITEMS || self.parts.is_open() || !self.parts.after(start).is_empty()
            || self.frame.packed + items.len() > MAX_ITEMS
        {
            return false;
        }
        let outer = *self.clips.last().unwrap();
        let mut inner = None::<Bounds<Pixels>>;
        let mut texts = 0;
        let mut ink = None::<Bounds<Pixels>>;
        for item in items {
            if item.clip != outer {
                inner = Some(inner.map_or(item.clip, |clip| clip.union(&item.clip)));
            }
            let bounds = match &item.shape {
                Shape::Quad(bounds, _, Fill::Solid(_), ..) => *bounds,
                Shape::Image(draw) => draw.bounds.union(&draw.image),
                Shape::Text(id, line, x, y, 1., false, ..) => {
                    texts += 1;
                    let Some(area) = text::block(*id).and_then(|block| block.area(*line as usize, *x, *y, 1.)) else { return false };
                    area
                }
                _ => return false,
            };
            ink = Some(ink.map_or(bounds, |all| all.union(&bounds)));
        }
        let mut blocks = text::batch::Retained::default();
        blocks.replace(items.iter().filter_map(|item| match item.shape {
            Shape::Text(id, ..) => Some(id),
            _ => None,
        }));
        let pictures = items.iter().filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some(draw.data.id),
            _ => None,
        }).collect();
        self.frame.packed += items.len() - 1;
        let items = self.frame.items.split_off(start).into_boxed_slice();
        let row = Row { items, outer, ink: ink.unwrap(), inner, pictures, texts, alphas, _blocks: blocks };
        self.frame.items.push(Item { clip: outer, shape: Shape::Row(Rc::new(row), Point::default()), curve: CornerCurve::Circular });
        stretch.end = stretch.start + 1;
        true
    }
}

impl Row {
    pub(super) fn opaque_band(&self, by: Point<Pixels>, viewport: Bounds<Pixels>, scale: f32) -> Option<Bounds<Pixels>> {
        let item = self.items.first()?;
        let Shape::Quad(bounds, radii, Fill::Solid(color), edges, _) = item.shape else { return None };
        let area = bounds + by;
        (item.clip == self.outer && color.a == 1. && radii == Default::default() && edges == Default::default()
            && area.left() == viewport.left() && area.right() == viewport.right() && !area.is_empty()
            && f32::from(by.y).abs() * scale <= MAX_ROW_PIXELS && f32::from(area.size.height) * scale <= MAX_ROW_PIXELS
            && super::layer::is_on_grid(&area, scale)).then_some(area)
    }

    pub(super) fn extent(&self, by: Point<Pixels>, viewport: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.items.iter().find_map(|item| {
            let Shape::Quad(bounds, _, Fill::Solid(color), ..) = item.shape else { return None };
            let bounds = bounds + by;
            (item.clip == self.outer && color.a == 1. && bounds.left() == viewport.left()
                && bounds.right() == viewport.right() && !bounds.is_empty()).then_some(bounds)
        })
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    pub(super) fn fits(&self, packed: usize, by: Point<Pixels>, outer: &Bounds<Pixels>, limit: &Bounds<Pixels>) -> bool {
        packed + self.len() <= MAX_ITEMS && self.outer == *outer && self.inner.is_none_or(|clip| replay::is_within(&(clip + by), limit))
    }

    pub(super) fn expanded(&self, by: Point<Pixels>, outer: &Bounds<Pixels>) -> Vec<Item> {
        self.expanded_slice(0..self.items.len(), by, outer)
    }

    pub(super) fn expanded_slice(&self, range: std::ops::Range<usize>, by: Point<Pixels>, outer: &Bounds<Pixels>) -> Vec<Item> {
        self.items.get(range).unwrap_or_default().iter().map(|item| {
            let clip = if item.clip == self.outer { *outer } else { (item.clip + by).intersect(outer) };
            let shape = replay::moved(&item.shape, by, |_, _| unreachable!()).unwrap();
            Item { clip, shape, curve: item.curve }
        }).collect()
    }

    pub(super) fn dimmed(&self, id: ImageId, factor: f32) -> Option<Rc<Self>> {
        let mut items = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let mut copy = item.copied()?;
            if let Shape::Image(draw) = &mut copy.shape && draw.data.id == id {
                draw.opacity *= factor;
            }
            items.push(copy);
        }
        let mut blocks = text::batch::Retained::default();
        blocks.replace(items.iter().filter_map(|item| match item.shape {
            Shape::Text(id, ..) => Some(id),
            _ => None,
        }));
        Some(Rc::new(Self {
            items: items.into_boxed_slice(),
            outer: self.outer,
            ink: self.ink,
            inner: self.inner,
            pictures: self.pictures.clone(),
            texts: self.texts,
            alphas: self.alphas.clone(),
            _blocks: blocks,
        }))
    }

    pub(super) fn alphas(&self) -> &[(u32, f64)] {
        &self.alphas
    }

    pub(in crate::desktop) fn near(&self, by: Point<Pixels>, viewport: Bounds<Pixels>) -> bool {
        (self.ink + by).intersects(&viewport.dilate(px(48.)))
    }

    pub(super) fn paint(&self, by: Point<Pixels>, window: &mut Window, cx: &mut App, last: &mut Option<(u32, Arc<text::Block>)>, letters: &mut text::Letters) {
        let outer = window.content_mask().bounds;
        if !self.near(by, outer) { return; }
        for item in &self.items {
            let mut paint = |window: &mut Window| item.shape.paint_at(by, &[], window, cx, last, letters);
            let mut draw = |window: &mut Window| match item.curve {
                CornerCurve::Circular => paint(window),
                curve => window.with_corner_curve(curve, &mut paint),
            };
            if item.clip == self.outer {
                draw(window);
            } else {
                let bounds = (item.clip + by).intersect(&outer);
                if !bounds.is_empty() {
                    window.with_content_mask(Some(ContentMask { bounds }), draw);
                }
            }
        }
    }
}

#[test]
fn a_repacked_row_keeps_its_layer_only_with_the_same_paint_and_position() {
    let packed = |color| {
        let clip = super::rect(0., 0., 120., 44.);
        let mut stage = Stage { clips: vec![clip], ..Stage::default() };
        stage.frame.items = (0..MIN_ITEMS).map(|_| Item {
            shape: Shape::Quad(clip, Default::default(), Fill::Solid(gpui::rgba(color).into()), Default::default(), gpui::rgba(0).into()),
            clip, curve: CornerCurve::Circular,
        }).collect();
        stage.retain_row(&mut LoomStretch::default());
        assert_eq!(stage.frame.items.len(), 1);
        stage.frame.items
    };
    let original = packed(0x4477aaff);
    let mut repeat = packed(0x4477aaff);
    assert!(original != repeat);
    assert!(same_layer(&original, &repeat, PartialEq::eq));
    assert!(!same_layer(&original, &packed(0x884411ff), PartialEq::eq));
    let Shape::Row(_, offset) = &mut repeat[0].shape else { unreachable!() };
    offset.y = gpui::px(1.);
    assert!(!same_layer(&original, &repeat, PartialEq::eq));
}
