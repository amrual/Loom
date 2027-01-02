use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use crate::attributes::{Attributes, Name};
use crate::build::{Builder, PaintKey};
use crate::geometry::{Rect, Transform};
use crate::numbers::{self, Scanner};
use crate::style::{Paint as SvgPaint, Style};
use crate::transform::{ANGLE_UNITS, aspect, fit};
use crate::vector::Node;
use crate::{Error, error, text};

#[derive(Clone, Copy, Default)]
pub(crate) struct Markers {
    pub start: Option<usize>,
    pub mid: Option<usize>,
    pub end: Option<usize>,
}

impl Markers {
    pub fn is_empty(&self) -> bool {
        self.start.is_none() && self.mid.is_none() && self.end.is_none()
    }
}

#[derive(Clone, Copy)]
struct Drawing {
    from: usize,
    to: usize,
    placement: Transform,
    angle: Option<f64>,
    reverse_start: bool,
}

fn marker_angle(value: &str) -> f64 {
    let mut scanner = Scanner::new(value);
    let Some(number) = scanner.number() else {
        return 0.0;
    };
    let factor = scanner.unit(&ANGLE_UNITS);
    let angle = number * factor * PI / 180.0;
    if scanner.at_end() && angle.is_finite() {
        angle
    } else {
        0.0
    }
}

impl<'a> Builder<'a> {
    pub fn append_layers(
        &mut self,
        shape: Node,
        style: &Style,
        marked: bool,
        joins: &HashSet<usize>,
    ) -> Result<(), Error> {
        let mut node = shape;
        if node.stroke_width == 0.0 {
            node.stroke = crate::vector::Paint::None;
        }
        let group = self.c.nodes.len();
        let grouped = node.opacity < 1.0 || (marked && (node.transform >= 0 || node.clip >= 0));
        if grouped {
            self.spend()?;
            let parent = Node {
                transform: node.transform,
                opacity: node.opacity,
                clip: node.clip,
                ..Node::group()
            };
            self.c.nodes.push(parent);
            (node.transform, node.opacity, node.clip) = (-1, 1.0, -1);
        }
        let result = self.layers(shape, node, style, marked, joins);
        if grouped {
            self.close_group(group);
        }
        result
    }

    fn layers(
        &mut self,
        shape: Node,
        node: Node,
        style: &Style,
        marked: bool,
        joins: &HashSet<usize>,
    ) -> Result<(), Error> {
        let position = if marked { style.marker_index } else { 2 };
        if position == 0 {
            self.draw_markers(style, shape, joins)?;
        }
        if position == 1 || (style.stroke_first && !node.fill.is_none() && !node.stroke.is_none()) {
            let stroke = Node {
                fill: crate::vector::Paint::None,
                ..node
            };
            let fill = Node {
                stroke: crate::vector::Paint::None,
                ..node
            };
            let (first, last) = if style.stroke_first {
                (stroke, fill)
            } else {
                (fill, stroke)
            };
            if !first.fill.is_none() || !first.stroke.is_none() {
                self.append_shape(first)?;
            }
            if position == 1 {
                self.draw_markers(style, shape, joins)?;
            }
            if !last.fill.is_none() || !last.stroke.is_none() {
                self.append_shape(last)?;
            }
        } else if !node.fill.is_none() || !node.stroke.is_none() || self.box_clip_depth > 0 {
            self.append_shape(node)?;
        }
        if marked && position >= 2 {
            self.draw_markers(style, shape, joins)?;
        }
        Ok(())
    }

    fn draw_markers(
        &mut self,
        style: &Style,
        shape: Node,
        joins: &HashSet<usize>,
    ) -> Result<(), Error> {
        if self.c.verbs.len() > self.limits.max_points * 2 {
            return error("too many path points");
        }
        let vertices = self.c.marker_vertices(&shape, joins);
        let previous = (self.marker_context, self.context_paints.take());
        self.marker_context = Some(shape);
        let fill = if self.pattern(&style.fill).is_none() {
            SvgPaint::Context(shape.fill)
        } else {
            style.fill.clone()
        };
        self.context_paints = Some((fill, SvgPaint::Context(shape.stroke)));
        let mut drawings = HashMap::new();
        let markers = style.markers;
        let result = vertices.iter().enumerate().try_for_each(|(i, vertex)| {
            let last = vertices.len() - 1;
            for (wanted, target, start) in [
                (i == 0, markers.start, true),
                (i > 0 && i < last, markers.mid, false),
                (i == last, markers.end, false),
            ] {
                if let Some(target) = target.filter(|_| wanted) {
                    self.draw_marker(
                        target,
                        (vertex.x, vertex.y, vertex.angle),
                        start,
                        &mut drawings,
                    )?;
                }
            }
            Ok(())
        });
        (self.marker_context, self.context_paints) = previous;
        result
    }

    fn draw_marker(
        &mut self,
        target: usize,
        vertex: (f64, f64, f64),
        start: bool,
        drawings: &mut HashMap<usize, Option<Drawing>>,
    ) -> Result<(), Error> {
        self.spend_visit(1)?;
        let index = self.c.nodes.len();
        let drawing = match drawings.get(&target) {
            Some(&cached) => {
                let Some(drawing) = cached else { return Ok(()) };
                let offset = index as i32 - drawing.from as i32;
                for original in drawing.from..drawing.to {
                    self.spend()?;
                    let mut copy = self.c.nodes[original];
                    copy.end += offset;
                    self.c.nodes.push(copy);
                }
                drawing
            }
            None => {
                let made = self.marker_drawing(target)?;
                drawings.insert(target, made);
                let Some(made) = made else { return Ok(()) };
                made
            }
        };
        let (x, y, angle) = vertex;
        let rotation = drawing.angle.unwrap_or(
            angle
                + if drawing.reverse_start && start {
                    PI
                } else {
                    0.0
                },
        );
        let t = drawing
            .placement
            .then(Transform::rotation(rotation))
            .then(Transform::translation(x, y));
        let placement = self.add_transform(t);
        if placement < 0 && !t.is_identity() {
            return error("bad marker transform");
        }
        self.c.nodes[index].transform = placement;
        Ok(())
    }

    fn marker_drawing(&mut self, target: usize) -> Result<Option<Drawing>, Error> {
        if self.expanding.contains(&target) {
            self.warn("a marker cycle is ignored");
            return Ok(None);
        }
        if self.use_depth >= self.limits.max_use_depth {
            return error(format!(
                "marker nested deeper than {}",
                self.limits.max_use_depth
            ));
        }
        let p = self.props(target);
        if self.reference(p.get(Name::Mask), "mask").is_some() {
            self.warn("a mask on a marker is ignored");
        }
        if p.get(Name::Filter)
            .is_some_and(|f| !text::trimmed(f).eq_ignore_ascii_case("none"))
        {
            self.warn("a filter on a marker is ignored");
        }
        let width = p
            .named("markerWidth")
            .and_then(|v| self.length(v, 0))
            .unwrap_or(3.0);
        let height = p
            .named("markerHeight")
            .and_then(|v| self.length(v, 1))
            .unwrap_or(3.0);
        let scale = if p.named("markerUnits") == Some("userSpaceOnUse") {
            1.0
        } else {
            f64::from(self.marker_context.map_or(1.0, |n| n.stroke_width))
        };
        if !(scale > 0.0 && width > 0.0 && height > 0.0) {
            return Ok(None);
        }
        let outer = self.viewport;
        self.expanding.insert(target);
        self.use_depth += 1;
        let result = self.marker_content(target, &p, (width, height), scale, outer);
        self.expanding.remove(&target);
        self.use_depth -= 1;
        self.viewport = outer;
        result
    }

    fn marker_content(
        &mut self,
        target: usize,
        p: &Attributes<'a>,
        size: (f64, f64),
        scale: f64,
        outer: (f64, f64),
    ) -> Result<Option<Drawing>, Error> {
        let view = numbers::list(p.get(Name::ViewBox).unwrap_or(""));
        let mut fitted = Transform::IDENTITY;
        let mut view_origin = (0.0, 0.0);
        self.viewport = size;
        if view.len() == 4 {
            if !(view[2] > 0.0 && view[3] > 0.0) {
                return Ok(None);
            }
            let (align, slice) = aspect(p.get(Name::PreserveAspectRatio));
            fitted = fit(
                Rect::new(view[0], view[1], view[2], view[3]),
                size,
                align,
                slice,
            );
            if ![fitted.a, fitted.d, fitted.tx, fitted.ty]
                .iter()
                .all(|v| v.abs() < 1e7)
            {
                return error("bad marker viewBox");
            }
            view_origin = (view[0], view[1]);
            self.viewport = (view[2].abs(), view[3].abs());
        }
        let base = if view.len() == 4 {
            self.viewport
        } else {
            outer
        };
        let x = self.marker_reference(p.named("refX"), 0, base, view_origin.0);
        let y = self.marker_reference(p.named("refY"), 1, base, view_origin.1);
        let (x, y) = fitted.point(x, y);
        let placement = Transform::translation(-x, -y).then(Transform::scale(scale, scale));
        let index = self.c.nodes.len();
        self.spend()?;
        self.c.nodes.push(Node::group());
        let style = self.inherited_style(target);
        for child in self.tree[target].children.clone() {
            self.element(child, false, &style, fitted, Transform::IDENTITY)?;
        }
        self.close_group(index);
        if index >= self.c.nodes.len() {
            return Ok(None);
        }
        if self.clips_overflow(target) {
            let bits = |v: f64| v.to_bits();
            let key = PaintKey {
                element: target,
                width: bits(size.0),
                height: bits(size.1),
                font_size: 0,
            };
            if !self.clip_index.contains_key(&key) {
                let clip = self.rectangle_clip(Rect::new(0.0, 0.0, size.0, size.1), -1)?;
                self.clip_index.insert(key, clip);
            }
            self.c.nodes[index].clip = self.clip_index.get(&key).copied().unwrap_or(-1);
        }
        let orient = text::trim_set(p.named("orient").unwrap_or("0"), true);
        let reverse = orient == "auto-start-reverse";
        let angle = (!reverse && orient != "auto").then(|| marker_angle(orient));
        Ok(Some(Drawing {
            from: index,
            to: self.c.nodes.len(),
            placement,
            angle,
            reverse_start: reverse,
        }))
    }

    fn marker_reference(
        &mut self,
        value: Option<&str>,
        axis: usize,
        base: (f64, f64),
        origin: f64,
    ) -> f64 {
        let Some(value) = value else { return 0.0 };
        let keywords = if axis == 0 {
            ["left", "center", "right"]
        } else {
            ["top", "center", "bottom"]
        };
        let trimmed = value.trim_ascii();
        if let Some(index) = keywords.iter().position(|k| *k == trimmed) {
            return origin
                + index as f64
                    * if axis == 0 {
                        self.viewport.0
                    } else {
                        self.viewport.1
                    }
                    / 2.0;
        }
        let inner = self.viewport;
        self.viewport = base;
        let found = self.length(value, axis).unwrap_or(0.0);
        self.viewport = inner;
        found
    }
}

#[cfg(test)]
mod tests {
    use crate::{Limits, compile};

    fn marker_transforms(marker_attrs: &str) -> Vec<f32> {
        let svg = format!(
            "<svg viewBox='0 0 100 100'><defs>\
             <marker id='m' markerUnits='userSpaceOnUse' orient='0' {marker_attrs}>\
             <path d='M10 20h4v4h-4z'/></marker></defs>\
             <path d='M50 60h10' fill='none' stroke='black' marker-start='url(#m)'/></svg>"
        );
        let compiled = compile(&svg, &Limits::APP).unwrap();
        assert!(compiled.warnings.is_empty(), "{:?}", compiled.warnings);
        compiled.vector.transforms
    }

    #[test]
    fn marker_reference_keywords_respect_nonzero_view_box_origin() {
        for (ref_x, expected_x) in [("left", "10"), ("center", "12"), ("right", "14")] {
            for (ref_y, expected_y) in [("top", "20"), ("center", "22"), ("bottom", "24")] {
                let actual = marker_transforms(&format!(
                    "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='{ref_x}' refY='{ref_y}'"
                ));
                let expected = marker_transforms(&format!(
                    "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='{expected_x}' refY='{expected_y}'"
                ));
                assert_eq!(actual, expected, "refX={ref_x} refY={ref_y}");
            }
        }
        assert_eq!(
            marker_transforms(
                "viewBox='-5 -5 10 10' markerWidth='20' markerHeight='10' refX='center' refY='center'"
            ),
            marker_transforms(
                "viewBox='-5 -5 10 10' markerWidth='20' markerHeight='10' refX='0' refY='0'"
            )
        );
        assert_eq!(
            marker_transforms("markerWidth='8' markerHeight='6' refX='right' refY='bottom'"),
            marker_transforms("markerWidth='8' markerHeight='6' refX='8' refY='6'")
        );
        assert_eq!(
            marker_transforms("viewBox='10 20 4 4' markerWidth='8' markerHeight='8'"),
            marker_transforms(
                "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='0' refY='0'"
            )
        );
    }

    #[test]
    fn marker_reference_keywords_ignore_surrounding_whitespace() {
        for (ref_x, expected_x) in [
            (" left ", "10"),
            ("\tcenter\n", "12"),
            ("&#10;right&#13;", "14"),
            ("&#12;center&#12;", "12"),
        ] {
            for (ref_y, expected_y) in [
                (" top ", "20"),
                ("\ncenter\t", "22"),
                ("&#9;bottom&#10;", "24"),
                ("&#12;center&#12;", "22"),
            ] {
                let actual = marker_transforms(&format!(
                    "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='{ref_x}' refY='{ref_y}'"
                ));
                let expected = marker_transforms(&format!(
                    "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='{expected_x}' refY='{expected_y}'"
                ));
                assert_eq!(actual, expected, "refX={ref_x:?} refY={ref_y:?}");
            }
        }
        assert_eq!(
            marker_transforms("markerWidth='8' markerHeight='6' refX=' right ' refY=' bottom '"),
            marker_transforms("markerWidth='8' markerHeight='6' refX='8' refY='6'")
        );
        let origin = marker_transforms(
            "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='0' refY='0'",
        );
        for non_svg in [
            "\u{a0}center\u{a0}",
            "&#11;center&#11;",
            "\u{200b}center\u{200b}",
        ] {
            assert_eq!(
                marker_transforms(&format!(
                    "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='{non_svg}' refY='{non_svg}'"
                )),
                origin,
                "ref={non_svg:?}"
            );
        }
        assert_eq!(
            marker_transforms(
                "viewBox='10 20 4 4' markerWidth='8' markerHeight='8' refX='&#10;12&#13;' refY='&#10;22&#13;'"
            ),
            origin
        );
    }
}
