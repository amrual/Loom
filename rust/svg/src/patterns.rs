use std::collections::HashSet;

use crate::attributes::Name;
use crate::build::Builder;
use crate::geometry::{Rect, Transform};
use crate::gradients::box_fraction;
use crate::style::{Paint as SvgPaint, Style};
use crate::transform::{self, aspect, fit};
use crate::vector::{Clip, Node, Paint};
use crate::{Error, error, numbers};

struct Tiles {
    owner: usize,
    size: (f64, f64),
    turn: Transform,
    content: Transform,
    viewport: (f64, f64),
    clipped: bool,
    places: Vec<(f64, f64)>,
}

impl Tiles {
    fn transform(&self, place: (f64, f64)) -> Transform {
        Transform::translation(place.0, place.1).then(self.turn)
    }
}

fn grid(
    size: (f64, f64),
    corner: (f64, f64),
    turn: Transform,
    covering: Rect,
    limit: i64,
) -> Option<(std::ops::Range<i64>, std::ops::Range<i64>)> {
    let region = turn.inverted().rect(covering);
    let slack = 1e-6;
    let left = ((region.min_x() - corner.0) / size.0 + slack).floor();
    let right = ((region.max_x() - corner.0) / size.0 - slack).floor();
    let top = ((region.min_y() - corner.1) / size.1 + slack).floor();
    let bottom = ((region.max_y() - corner.1) / size.1 - slack).floor();
    if ![left, right, top, bottom].iter().all(|v| v.abs() < 1e9) {
        return None;
    }
    if !(right >= left && bottom >= top) {
        return Some((0..0, 0..0));
    }
    ((right - left + 1.0) * (bottom - top + 1.0) <= limit.max(0) as f64)
        .then(|| (left as i64..right as i64 + 1, top as i64..bottom as i64 + 1))
}

fn places(
    columns: &std::ops::Range<i64>,
    rows: &std::ops::Range<i64>,
    size: (f64, f64),
    corner: (f64, f64),
    turn: Transform,
    covering: Rect,
) -> Vec<(f64, f64)> {
    let mut places = Vec::new();
    for row in rows.clone() {
        for column in columns.clone() {
            let place = (
                corner.0 + column as f64 * size.0,
                corner.1 + row as f64 * size.1,
            );
            if turn
                .rect(Rect::new(place.0, place.1, size.0, size.1))
                .intersects(covering)
            {
                places.push(place);
            }
        }
    }
    places
}

impl<'a> Builder<'a> {
    pub fn pattern(&self, paint: &SvgPaint) -> Option<usize> {
        let SvgPaint::Url(id, _) = paint else {
            return None;
        };
        self.ids
            .get(id.as_ref())
            .copied()
            .filter(|&target| self.expands_paints && self.tree[target].name == "pattern")
    }

    pub fn draw_patterned(
        &mut self,
        shape: Node,
        target: usize,
        style: &Style,
        marked: bool,
        joins: &HashSet<usize>,
    ) -> Result<(), Error> {
        self.has_expanded_paints = true;
        if self.box_clip_depth > 0 {
            self.warn("patterns under an objectBoundingBox clip are ignored");
        }
        let mut rest = Node {
            fill: Paint::None,
            ..shape
        };
        let tiles = if self.box_clip_depth == 0 {
            self.tiles(target, &shape)?
        } else {
            None
        };
        let Some(tiles) = tiles else {
            rest.fill = self.fallback(style);
            if marked || (style.stroke_first && !rest.fill.is_none() && !rest.stroke.is_none()) {
                self.append_layers(rest, style, marked, joins)?;
            } else if !rest.fill.is_none() || !rest.stroke.is_none() || self.box_clip_depth > 0 {
                self.append_shape(rest)?;
            }
            return Ok(());
        };
        if marked && (style.stroke_first || style.marker_index < 2) {
            self.warn("paint-order of markers over a pattern is ignored");
        }
        self.spend()?;
        let whole = self.c.nodes.len();
        self.c.nodes.push(Node {
            transform: shape.transform,
            opacity: shape.opacity,
            clip: shape.clip,
            ..Node::group()
        });
        (rest.transform, rest.opacity, rest.clip) = (-1, 1.0, -1);
        if !style.stroke_first {
            self.fill_tiles(shape, &tiles, style)?;
        }
        if marked {
            self.append_layers(rest, style, marked, joins)?;
        } else if !rest.stroke.is_none() {
            self.append_shape(rest)?;
        }
        if style.stroke_first {
            self.fill_tiles(shape, &tiles, style)?;
        }
        self.close_group(whole);
        Ok(())
    }

    fn fallback(&self, style: &Style) -> Paint {
        match &style.fill {
            SvgPaint::Url(_, Paint::Current) => style.color.map_or(Paint::Current, Paint::Color),
            SvgPaint::Url(_, fallback) => *fallback,
            _ => Paint::None,
        }
    }

    fn tiles(&mut self, target: usize, shape: &Node) -> Result<Option<Tiles>, Error> {
        let links = self.chain(target);
        let attribute = |builder: &Self, name: &str| {
            links
                .iter()
                .find_map(|&l| builder.tree[l].attrs.named(name).map(str::to_string))
        };
        let b = self.c.outline_box(shape, Transform::IDENTITY);
        let boxed = attribute(self, "patternUnits").as_deref() != Some("userSpaceOnUse");
        let side = |builder: &Self, name: &str, axis: usize, whole: f64| {
            let Some(raw) = attribute(builder, name) else {
                return 0.0;
            };
            if boxed {
                box_fraction(&raw).unwrap_or(0.0) * whole
            } else {
                builder.length(&raw, axis).unwrap_or(0.0)
            }
        };
        let size = (
            side(self, "width", 0, b.width()),
            side(self, "height", 1, b.height()),
        );
        let corner = (
            side(self, "x", 0, b.width()) + if boxed { b.min_x() } else { 0.0 },
            side(self, "y", 1, b.height()) + if boxed { b.min_y() } else { 0.0 },
        );
        if !(size.0 > 0.0 && size.1 > 0.0) {
            return Ok(None);
        }
        let Some(owner) = links
            .iter()
            .copied()
            .find(|&l| {
                self.tree[l].children.iter().any(|&child| {
                    !matches!(self.tree[child].name.as_ref(), "title" | "desc" | "metadata")
                })
            })
            .or_else(|| links.iter().copied().find(|&l| !self.tree[l].children.is_empty()))
        else {
            return Ok(None);
        };
        if self.expanding.contains(&owner) {
            self.warn("a pattern inside itself is ignored");
            return Ok(None);
        }
        let mut content = Transform::IDENTITY;
        let mut inner = self.viewport;
        let view = numbers::list(&attribute(self, "viewBox").unwrap_or_default());
        if view.len() == 4 {
            if !(view[2] > 0.0 && view[3] > 0.0) {
                return Ok(None);
            }
            let (align, slice) = aspect(attribute(self, "preserveAspectRatio").as_deref());
            let bounds = Rect::new(view[0], view[1], view[2], view[3]);
            content = fit(bounds, size, align, slice);
            inner = (bounds.w, bounds.h);
        } else if attribute(self, "patternContentUnits").as_deref() == Some("objectBoundingBox") {
            content = Transform::scale(b.width(), b.height());
            inner = (1.0, 1.0);
        }
        let turn = self.pattern_transform(&links);
        let Some((columns, rows)) = grid(size, corner, turn, b, self.budget / 2) else {
            self.warn("a pattern with too many tiles is ignored");
            return Ok(None);
        };
        self.spend_visit(((columns.end - columns.start) * (rows.end - rows.start)) as usize)?;
        let clipped = self.quietly(|b| b.clips_overflow(target));
        let tiles = Tiles {
            owner,
            size,
            turn,
            content,
            viewport: inner,
            clipped,
            places: places(&columns, &rows, size, corner, turn, b),
        };
        let fits = tiles.places.iter().all(|&place| {
            let t = tiles.transform(place);
            [t.a, t.b, t.c, t.d, t.tx, t.ty]
                .iter()
                .all(|&v| (v as f32).abs() < 1e7)
        });
        if !fits {
            self.warn("a pattern with an extreme transform is ignored");
            return Ok(None);
        }
        Ok(Some(tiles))
    }

    fn quietly<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        let saved_losses = self.losses;
        let saved_warnings = self.warnings.len();
        let saved_context = self.context_paints.take();
        let result = read(self);
        self.context_paints = saved_context;
        self.warnings.truncate(saved_warnings);
        self.losses = saved_losses;
        result
    }

    fn pattern_transform(&mut self, links: &[usize]) -> Transform {
        for &link in links {
            let Some(raw) = self.tree[link]
                .attrs
                .named("patternTransform")
                .map(str::to_string)
            else {
                continue;
            };
            let mut font_size = transform::uses_font_units(&raw)
                .then(|| self.quietly(|b| b.inherited_style(link).font_size));
            let found = transform::parse_with_font(
                &raw,
                font_size.unwrap_or(self.font_size),
                self.root_font_size,
            );
            let Some(t) = found.filter(|t| t.determinant().abs() > 1e-9) else {
                continue;
            };
            let saved = self.font_size;
            let p = self.quietly(|b| b.props(link));
            if p.get(Name::TransformOrigin).is_some_and(transform::uses_font_units) {
                self.font_size =
                    *font_size.get_or_insert_with(|| self.quietly(|b| b.inherited_style(link).font_size));
            }
            let result = self.around_origin(t, &p);
            self.font_size = saved;
            return result;
        }
        Transform::IDENTITY
    }

    fn fill_tiles(&mut self, shape: Node, tiles: &Tiles, style: &Style) -> Result<(), Error> {
        if tiles.places.is_empty() {
            return Ok(());
        }
        if self.use_depth >= self.limits.max_use_depth {
            return error(format!(
                "patterns nested deeper than {}",
                self.limits.max_use_depth
            ));
        }
        let outer = (
            self.viewport,
            self.font_size,
            self.context_paints.clone(),
            self.marker_context,
        );
        self.expanding.insert(tiles.owner);
        self.use_depth += 1;
        (self.viewport, self.context_paints, self.marker_context) = (tiles.viewport, None, None);
        let result = self.tiled(shape, tiles, style);
        (
            self.viewport,
            self.font_size,
            self.context_paints,
            self.marker_context,
        ) = outer;
        self.expanding.remove(&tiles.owner);
        self.use_depth -= 1;
        result
    }

    fn tiled(&mut self, shape: Node, tiles: &Tiles, style: &Style) -> Result<(), Error> {
        self.spend()?;
        self.spend()?;
        let end = self.c.clip_nodes.len() as i32 + 1;
        let outline = Node {
            verb_start: shape.verb_start,
            verb_count: shape.verb_count,
            point_start: shape.point_start,
            even_odd: shape.even_odd,
            end,
            ..Node::default()
        };
        let clip = Clip {
            start: end - 1,
            end,
            ..Clip::default()
        };
        self.c.clip_nodes.push(outline);
        let window = self.c.nodes.len();
        let group = Node {
            opacity: style.fill_opacity,
            clip: self.add_clip(clip)?,
            ..Node::group()
        };
        let window_clip = group.clip as usize;
        self.pattern_windows
            .resize(self.pattern_windows.len().max(window_clip + 1), false);
        self.pattern_windows[window_clip] = true;
        self.c.nodes.push(group);
        self.spend()?;
        let first = self.c.nodes.len();
        self.c.nodes.push(Node::group());
        let parent = self.tree[tiles.owner].parent;
        let parent_style = match parent {
            Some(parent) => self.quietly(|b| b.inherited_style(parent)),
            None => Style::default(),
        };
        let p = self.props(tiles.owner);
        let inherited = self.inherit(&parent_style, &p, parent.is_none());
        let before = self.losses;
        for child in self.tree[tiles.owner].children.clone() {
            self.element(child, false, &inherited, tiles.content, Transform::IDENTITY)?;
        }
        self.close_group(first);
        let drawn = self.c.nodes.len() - first;
        let mut corners = 0;
        for node in &self.c.nodes[first..] {
            self.c
                .steps(node, |_, points| corners += (points.len() / 2).max(1));
        }
        let count = tiles.places.len();
        let too_much = drawn as i64 * (count as i64 - 1) > self.budget / 2
            || self.copied_points + corners * count > self.limits.max_points * 2;
        if too_much || (drawn == 0 && self.losses > before) {
            if too_much {
                self.warn("a pattern with too many tiles is ignored");
            }
            self.c.nodes.truncate(first);
            let plain = Node {
                fill: self.fallback(style),
                stroke: Paint::None,
                transform: -1,
                opacity: 1.0,
                clip: -1,
                ..shape
            };
            if !plain.fill.is_none() {
                self.append_shape(plain)?;
            }
        } else if drawn > 0 {
            self.copied_points += corners * count;
            let bounds = Rect::new(0.0, 0.0, tiles.size.0, tiles.size.1);
            if self.reaches_outside(bounds, first, Transform::IDENTITY) {
                if !tiles.clipped {
                    self.warn("what a pattern draws outside its tile is left out");
                }
                self.c.nodes[first].clip = self.rectangle_clip(bounds, -1)?;
            }
            for (index, &place) in tiles.places.iter().enumerate() {
                if index > 0 {
                    for original in first..first + drawn {
                        self.spend()?;
                        let mut copy = self.c.nodes[original];
                        copy.end += (index * drawn) as i32;
                        self.c.nodes.push(copy);
                    }
                }
                let transform = self.add_transform(tiles.transform(place));
                self.c.nodes[first + index * drawn].transform = transform;
            }
        }
        self.close_group(window);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pattern_ancestor_style_warnings_do_not_drop_mask() {
        let cases = [
            (
                "negative_stroke_width_on_group",
                "<svg viewBox='0 0 100 100'><g stroke-width='-5'><defs><pattern id='p' patternUnits='userSpaceOnUse' width='100' height='100'><rect width='100' height='100' fill='white'/></pattern></defs></g><mask id='m'><rect width='100' height='100' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                true,
            ),
            (
                "unknown_inline_paint_on_defs",
                "<svg viewBox='0 0 100 100'><defs style='fill:bogus'><pattern id='p' patternUnits='userSpaceOnUse' width='100' height='100'><rect width='100' height='100' fill='white'/></pattern></defs><mask id='m'><rect width='100' height='100' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                false,
            ),
            (
                "unknown_inline_paint_on_defs_with_font_pattern_transform",
                "<svg viewBox='0 0 100 100'><defs font-size='20' style='fill:bogus'><pattern id='p' patternUnits='userSpaceOnUse' width='100' height='100' patternTransform='translate(1em, 0)'><rect width='100' height='100' fill='white'/></pattern></defs><mask id='m'><rect width='20' height='20' x='20' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                false,
            ),
            (
                "unknown_inline_paint_on_defs_with_font_transform_origin",
                "<svg viewBox='0 0 100 100'><defs font-size='20' style='fill:bogus'><pattern id='p' patternUnits='userSpaceOnUse' width='100' height='100' patternTransform='scale(2)' transform-origin='1em 0'><rect width='100' height='100' fill='white'/></pattern></defs><mask id='m'><rect width='20' height='20' x='20' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                false,
            ),
            (
                "unknown_inline_paint_on_defs_with_inherited_overflow",
                "<svg viewBox='0 0 100 100'><defs style='fill:bogus'><pattern id='p' overflow='inherit' patternUnits='userSpaceOnUse' width='100' height='100'><rect width='100' height='100' fill='white'/></pattern></defs><mask id='m'><rect width='100' height='100' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                false,
            ),
            (
                "unknown_inline_paint_on_chained_pattern_transform_link",
                "<svg viewBox='0 0 100 100'><defs><pattern id='base' patternUnits='userSpaceOnUse' width='100' height='100'><rect width='100' height='100' fill='white'/></pattern><pattern id='derived' href='#base' patternTransform='scale(2)' style='fill:bogus'/></defs><mask id='m'><rect width='100' height='100' fill='url(#derived)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>",
                false,
            ),
        ];

        for (name, svg, expect_warning) in cases {
            let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
            let masked = compiled.vector.nodes.iter().any(|n| n.group && n.clip >= 0);
            assert!(
                masked,
                "{name}: mask was dropped, warnings={:?}",
                compiled.warnings
            );
            assert!(
                !compiled
                    .warnings
                    .iter()
                    .any(|w| w == "a mask with something that is ignored is left out"),
                "{name}: unexpected mask warning {:?}",
                compiled.warnings
            );
            if expect_warning {
                assert_eq!(compiled.warnings, vec!["a negative stroke-width is ignored"], "{name}");
            } else {
                assert!(
                    compiled.warnings.is_empty(),
                    "{name}: unexpected warnings {:?}",
                    compiled.warnings
                );
            }
        }
    }

    #[test]
    fn pattern_transform_font_size_ignores_ancestor_warning_but_keeps_value() {
        let with_warning = "<svg viewBox='0 0 100 100' font-size='20'><defs font-size='30' style='fill:bogus'><pattern id='p' patternUnits='userSpaceOnUse' width='10' height='10' patternTransform='translate(1em, 1rem)'><rect width='5' height='5' fill='red'/></pattern></defs><rect width='40' height='40' fill='url(#p)'/></svg>";
        let clean = "<svg viewBox='0 0 100 100' font-size='20'><defs font-size='30'><pattern id='p' patternUnits='userSpaceOnUse' width='10' height='10' patternTransform='translate(1em, 1rem)'><rect width='5' height='5' fill='red'/></pattern></defs><rect width='40' height='40' fill='url(#p)'/></svg>";
        let actual = crate::compile(with_warning, &crate::Limits::APP).unwrap();
        let expected = crate::compile(clean, &crate::Limits::APP).unwrap();
        assert!(actual.warnings.is_empty(), "{:?}", actual.warnings);
        assert!(expected.warnings.is_empty(), "{:?}", expected.warnings);
        assert_eq!(actual.vector.encoded(), expected.vector.encoded());
    }

    #[test]
    fn pattern_own_invalid_child_still_drops_mask() {
        let svg = "<svg viewBox='0 0 100 100'><defs><pattern id='p' patternUnits='userSpaceOnUse' width='100' height='100'><rect width='100' height='100' style='fill:bogus'/></pattern></defs><mask id='m'><rect width='100' height='100' fill='url(#p)'/></mask><rect width='100' height='100' fill='red' mask='url(#m)'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        assert!(
            !compiled.vector.nodes.iter().any(|n| n.group && n.clip >= 0),
            "{:?}",
            compiled.warnings
        );
        assert!(
            compiled
                .warnings
                .iter()
                .any(|w| w == "a mask with something that is ignored is left out")
        );
    }
}
