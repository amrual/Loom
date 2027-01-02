use crate::attributes::{Attributes, Name};
use crate::build::{Builder, PaintKey};
use crate::color::{color, mixed};
use crate::geometry::{Transform, max, min};
use crate::style::{fraction, is_inherit, keyword};
use crate::vector::{Gradient, Paint};
use crate::{Error, error, stylesheet, text, transform};
use std::rc::Rc;

fn box_fraction_value(v: &str) -> Option<f64> {
    if text::ends_with(v, "%") {
        text::double(&v[..v.len() - 1]).map(|n| n / 100.0)
    } else {
        text::double(v)
    }
}

pub(crate) fn box_fraction(raw: &str) -> Option<f64> {
    box_fraction_value(text::trimmed(raw)).filter(|n| n.is_finite())
}

impl<'a> Builder<'a> {
    pub fn paint_key(&self, element: usize, user_space: bool) -> PaintKey {
        let bits = |v: f64| if v == 0.0 { 0 } else { v.to_bits() };
        if user_space {
            PaintKey {
                element,
                width: bits(self.viewport.0),
                height: bits(self.viewport.1),
                font_size: bits(self.font_size),
            }
        } else {
            PaintKey {
                element,
                width: 0,
                height: 0,
                font_size: 0,
            }
        }
    }

    pub fn gradient(&mut self, e: usize) -> Result<Paint, Error> {
        let links = self.chain(e);
        let attr = |builder: &Self, name: Name| {
            links
                .iter()
                .find_map(|&l| builder.tree[l].attrs.get(name).map(str::to_string))
        };
        let name = self.tree[e].name.clone();
        let mut g = Gradient {
            radial: name == "radialGradient",
            user_space: attr(self, Name::GradientUnits).as_deref() == Some("userSpaceOnUse"),
            transform: -1,
            ..Gradient::default()
        };
        let key = self.paint_key(e, g.user_space);
        if let Some(&index) = self.gradient_index.get(&key) {
            return Ok(if index >= 0 {
                Paint::Gradient(index)
            } else {
                Paint::None
            });
        }
        self.steps += links
            .iter()
            .map(|&l| self.tree[l].attrs.steps(0))
            .sum::<usize>();
        g.spread = match attr(self, Name::SpreadMethod).as_deref() {
            Some("reflect") => 1,
            Some("repeat") => 2,
            _ => 0,
        };
        let turn = self.gradient_transform(&links, g.user_space);
        let coordinate = |builder: &Self, wanted: Name, fallback: f64, axis: usize| {
            for &link in &links {
                if link != e && builder.tree[link].name != name {
                    continue;
                }
                let value = builder.tree[link].attrs.get(wanted).and_then(|v| {
                    if g.user_space {
                        builder.length(v, axis)
                    } else {
                        box_fraction(v)
                    }
                });
                if let Some(value) = value {
                    return value as f32;
                }
            }
            fallback as f32
        };
        let (w, h) = self.viewport;
        let d = (w * w + h * h).sqrt() / 2f64.sqrt();
        let user = g.user_space;
        let coords = if g.radial {
            let cx = coordinate(self, Name::Cx, if user { w / 2.0 } else { 0.5 }, 0);
            let cy = coordinate(self, Name::Cy, if user { h / 2.0 } else { 0.5 }, 1);
            let r = coordinate(self, Name::R, if user { d / 2.0 } else { 0.5 }, 2);
            let fx = coordinate(self, Name::Fx, f64::from(cx), 0);
            let fy = coordinate(self, Name::Fy, f64::from(cy), 1);
            vec![
                cx,
                cy,
                r,
                fx,
                fy,
                max(0.0, coordinate(self, Name::Fr, 0.0, 2)),
            ]
        } else {
            vec![
                coordinate(self, Name::X1, 0.0, 0),
                coordinate(self, Name::Y1, 0.0, 1),
                coordinate(self, Name::X2, if user { w } else { 1.0 }, 0),
                coordinate(self, Name::Y2, 0.0, 1),
            ]
        };
        g.coords = coords;
        let owner = links.iter().copied().find(|&l| {
            self.tree[l]
                .children
                .iter()
                .any(|&c| self.tree[c].name == "stop")
        });
        let stops = owner.map_or_else(Vec::new, |o| self.tree[o].children.clone());
        let mut last = 0.0f32;
        for s in stops {
            if self.tree[s].name != "stop" {
                continue;
            }
            let p = self.props(s);
            let mut offset = 0.0f32;
            if let Some(o) = p.get(Name::Offset).map(text::trimmed) {
                offset = if text::ends_with(o, "%") {
                    (text::double(&o[..o.len() - 1]).unwrap_or(0.0) / 100.0) as f32
                } else {
                    text::double(o).unwrap_or(0.0) as f32
                };
            }
            offset = max(last, min(1.0, max(0.0, offset)));
            last = offset;
            let authored = self.inheriting(Name::StopColor, &p, s);
            let authored = authored.as_deref().unwrap_or("black");
            let mut found = color(authored, None);
            if found.is_none() && keyword(authored) == "currentcolor" {
                found = self.inherited_color(s);
                if found.is_none() {
                    self.warn(
                        "currentColor in gradient stops draws black without a color in the drawing",
                    );
                }
            }
            let value = found.unwrap_or(0x0000_00ff);
            let opacity = match p.get(Name::StopOpacity) {
                Some(raw) if is_inherit(raw) => self
                    .inheriting(Name::StopOpacity, &p, s)
                    .as_deref()
                    .and_then(fraction),
                authored => authored.and_then(fraction),
            };
            let alpha = (value & 0xff) as f32 / 255.0 * opacity.unwrap_or(1.0);
            g.offsets.push(offset);
            g.colors
                .push(value & 0xffff_ff00 | max(0.0, min(255.0, (alpha * 255.0).round())) as u32);
            if g.offsets.len() > self.limits.max_stops {
                return error(format!(
                    "a gradient has more than {} stops",
                    self.limits.max_stops
                ));
            }
        }
        if self.interpolates_in_linear_rgb(e) {
            self.add_linear_rgb_stops(&mut g);
        }
        let flat = if g.radial {
            g.coords[2] <= 0.0 || (turn.a == 0.0 && turn.b == 0.0 && turn.c == 0.0 && turn.d == 0.0)
        } else {
            let start = turn.point(f64::from(g.coords[0]), f64::from(g.coords[1]));
            let end = turn.point(f64::from(g.coords[2]), f64::from(g.coords[3]));
            start == end
        };
        Ok(match g.colors.last() {
            None => {
                self.gradient_index.insert(key, -1);
                Paint::None
            }
            Some(&last) if g.offsets.len() == 1 || flat => Paint::Color(last),
            Some(_) => {
                if self.c.gradients.len() >= self.limits.max_gradients {
                    return error(format!("more than {} gradients", self.limits.max_gradients));
                }
                g.transform = self.add_transform(turn);
                self.c.gradients.push(g);
                let index = self.c.gradients.len() as i32 - 1;
                self.gradient_index.insert(key, index);
                Paint::Gradient(index)
            }
        })
    }

    fn gradient_transform(&mut self, links: &[usize], user_space: bool) -> Transform {
        for &link in links {
            let Some(raw) = self.tree[link]
                .attrs
                .get(Name::GradientTransform)
                .map(str::to_string)
            else {
                continue;
            };
            let mut font_size = transform::uses_font_units(&raw)
                .then(|| self.inherited_style(link).font_size);
            let Some(t) = transform::parse_with_font(
                &raw,
                font_size.unwrap_or(self.font_size),
                self.root_font_size,
            ) else {
                continue;
            };
            let outer = (self.viewport, self.font_size);
            if !user_space {
                self.viewport = (1.0, 1.0);
            }
            let p = self.props(link);
            if p.get(Name::TransformOrigin).is_some_and(transform::uses_font_units) {
                self.font_size = *font_size.get_or_insert_with(|| self.inherited_style(link).font_size);
            }
            let result = self.around_origin(t, &p);
            (self.viewport, self.font_size) = outer;
            return result;
        }
        Transform::IDENTITY
    }

    fn quiet_props(&mut self, e: usize) -> Rc<Attributes<'a>> {
        let element = &self.tree[e];
        let extra = match element.raw_d {
            Some((from, to)) if element.attrs.get(Name::D).is_none() => 1 + to - from,
            _ => 0,
        };
        self.steps += element.attrs.steps(extra);
        let attrs = element.attrs.clone();
        if attrs.get(Name::Style).is_none_or(str::is_empty) {
            return attrs;
        }
        let mut out = (*attrs).clone();
        if let Some(style) = attrs.text(Name::Style) {
            stylesheet::apply_inline_style(style, &mut out, &mut Vec::new());
        }
        Rc::new(out)
    }

    fn resolve_color(parent: Option<u32>, value: Option<&str>) -> Option<u32> {
        match value {
            Some(v) if keyword(v) == "initial" => None,
            Some(v) if !is_inherit(v) => color(v, parent).or(parent),
            _ => parent,
        }
    }

    fn inherited_color(&mut self, e: usize) -> Option<u32> {
        let parent = self
            .tree[e]
            .parent
            .and_then(|parent| self.inherited_color(parent));
        let p = self.quiet_props(e);
        Self::resolve_color(parent, p.get(Name::Color))
    }

    fn inheriting(&mut self, name: Name, p: &Attributes<'a>, e: usize) -> Option<String> {
        let mut value = p.get(name).map(str::to_string);
        let mut owner = e;
        while value.as_deref().is_some_and(is_inherit) {
            owner = self.tree[owner].parent?;
            value = self.quiet_props(owner).get(name).map(str::to_string);
        }
        value
    }

    pub fn interpolates_in_linear_rgb(&mut self, e: usize) -> bool {
        let mut element = Some(e);
        while let Some(current) = element {
            let p = self.quiet_props(current);
            if let Some(value) = p
                .others
                .get("color-interpolation")
                .filter(|v| !is_inherit(v) && keyword(v) != "unset")
            {
                return keyword(value) == "linearrgb";
            }
            element = self.tree[current].parent;
        }
        false
    }

    fn add_linear_rgb_stops(&self, g: &mut Gradient) {
        let linear = |byte: u32| {
            let v = f64::from(byte & 0xff) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let middle = |a: u32, b: u32| {
            let channel = |shift: u32| {
                let v = (linear(a >> shift) + linear(b >> shift)) / 2.0;
                let power = 1.055 * v.powf(1.0 / 2.4);
                let encoded = if v <= 0.0031308 {
                    v * 12.92
                } else {
                    power - 0.055
                };
                encoded * 255.0
            };
            mixed(
                channel(24),
                channel(16),
                channel(8),
                f64::from((a & 0xff) + (b & 0xff)) / 510.0,
            )
        };
        let straight = |a: u32, b: u32, m: u32| {
            [24, 16, 8].iter().all(|shift| {
                let byte = |v: u32| (v >> shift & 0xff) as i32;
                (byte(a) + byte(b) - 2 * byte(m)).abs() <= 4
            })
        };
        self.add_stops(g, middle, straight);
    }

    pub fn add_stops(
        &self,
        g: &mut Gradient,
        middle: impl Fn(u32, u32) -> u32,
        straight: impl Fn(u32, u32, u32) -> bool,
    ) {
        for _ in 0..8 {
            let mut offsets: Vec<f32> = Vec::new();
            let mut colors: Vec<u32> = Vec::new();
            let mut room = self.limits.max_stops as i64 - g.offsets.len() as i64;
            for (&offset, &color) in g.offsets.iter().zip(&g.colors) {
                if let (Some(&from), Some(&first)) = (offsets.last(), colors.last())
                    && offset > from
                {
                    let between = middle(first, color);
                    if !straight(first, color, between) && room > 0 {
                        offsets.push((from + offset) / 2.0);
                        colors.push(between);
                        room -= 1;
                    }
                }
                offsets.push(offset);
                colors.push(color);
            }
            if offsets.len() <= g.offsets.len() {
                return;
            }
            (g.offsets, g.colors) = (offsets, colors);
        }
    }
}
