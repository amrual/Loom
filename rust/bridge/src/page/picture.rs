use super::{frame::Writer, host, queries};
use loom_compiler::PropKey as P;
use loom_runtime::{
    display::{Affine, Shape},
    layout::tree::Kind,
    model::{Frame, Value},
    page::Snapshot,
    session::EvaluatedProperty,
    values::Values,
};

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Op {
    Push = 1,
    Pop = 2,
    ShadowGroup = 3,
    Shadow = 4,
    EndShadow = 5,
    PathMask = 6,
    ImageMask = 7,
    ContentMask = 8,
    CircleMask = 9,
    CapsuleMask = 10,
    PathClip = 11,
    Layer = 12,
    Path = 13,
    Text = 14,
    Gradient = 15,
    Cutout = 16,
    Fill = 17,
    Clip = 18,
    Image = 19,
    Border = 20,
    Mask = 21,
    EndMask = 22,
}

pub(super) fn write(s: &Snapshot<'_, '_>, native: bool, w: &mut Writer) -> Option<()> {
    if !s.allows_picture(None, true) {
        return None;
    }
    let root = s.layout.layout.tree.n(s.layout.element(0)?).frame;
    w.floats(&[root.width, root.height])?;
    let mut page = Picture { s, native, bounds: None, whole: false, w };
    page.element(0, [0.; 2], 0)?;
    if !native {
        if page.whole {
            page.w.byte(2)?;
        } else if let Some([x, y, end, bottom]) = page.bounds {
            page.w.byte(1)?;
            page.w.floats(&[x, y, end - x, bottom - y])?;
        } else {
            page.w.byte(0)?;
        }
        queries::write_row_tree(s.session, s.layout, 0, page.w)?;
    }
    Some(())
}

struct Picture<'a, 'b, 'd> {
    s: &'a Snapshot<'b, 'd>,
    native: bool,
    bounds: Option<[f64; 4]>,
    whole: bool,
    w: &'a mut Writer,
}

fn property(props: &[EvaluatedProperty], key: P) -> Value {
    props.iter().rev().find(|p| p.key == key as u16 && p.action.is_none()).map_or(Value::Null, |p| p.value)
}

fn text(values: Values<'_>, v: Value) -> Option<&str> {
    if let Value::String(id) = v { values.string(id).ok() } else { None }
}

fn rect(w: &mut Writer, f: Frame) -> Option<()> {
    w.floats(&[f.x, f.y, f.width, f.height])
}

fn gradient_axis(w: &mut Writer, values: Values<'_>, g: Value, f: Frame) -> Option<()> {
    let get = |name: &str| values.lookup(g, name).unwrap_or(Value::Null);
    let list = |v| match v {
        Value::List(range) => values.list(range).ok(),
        _ => None,
    };
    let colors = list(get("colors")).filter(|colors| !colors.is_empty())?;
    let kind = text(values, get("type")).unwrap_or("linear");
    if !matches!(kind, "linear" | "radial") || !text(values, get("space")).unwrap_or("").is_empty() {
        return None;
    }
    let point = |name: &str| {
        let [x, y] = list(get(name))? else { return None };
        let xy = [values.double(*x)?, values.double(*y)?];
        xy.iter().all(|&v| (v as f32).is_finite()).then_some(xy)
    };
    let axis = Shape::gradient(kind, |key| Ok(point(key)), || Ok(values.double(get("angle"))), || Ok(None)).ok()?;
    let (start, end, radial) = match axis {
        Shape::Axial { start, end } => (start, end, false),
        Shape::Radial { start, end } => (start, end, true),
        Shape::Conic { .. } => return None,
    };
    w.byte(radial.into())?;
    w.floats(&[f.x + start[0] * f.width, f.y + start[1] * f.height])?;
    if radial {
        w.floats(&[(end[0] - start[0]).abs() * f.width, (end[1] - start[1]).abs() * f.height])?;
    } else {
        w.floats(&[f.x + end[0] * f.width, f.y + end[1] * f.height])?;
    }
    w.count(colors.len().max(2))?;
    for color in colors.iter().cycle().take(colors.len().max(2)) {
        w.value(values, *color, 0)?;
    }
    let stops = list(get("stops")).or_else(|| list(get("locations")))
        .filter(|stops| stops.len() == colors.len() && colors.len() > 1).unwrap_or_default();
    w.count(stops.len())?;
    for &stop in stops {
        w.floats(&[values.double(stop).unwrap_or_default()])?;
    }
    Some(())
}

fn radii(values: Values<'_>, corners: Value, radius: f64) -> [f64; 4] {
    let corner = |name| values.lookup(corners, name).ok().and_then(|v| values.double(v));
    let all = corner("all").unwrap_or(radius);
    ["topLeading", "topTrailing", "bottomLeading", "bottomTrailing"].map(|key| corner(key).unwrap_or(all).max(0.))
}

pub(super) fn geometry(s: &Snapshot<'_, '_>, index: u32, w: &mut Writer) -> Option<()> {
    let e = s.layout.element(index as usize)?;
    let mut f = s.layout.shifted_frame(e);
    let item = s.session.instances().get(index as usize)?;
    let corners = property(item.properties.slice(s.session.properties())?, P::Corners);
    let mut ancestor = item.parent;
    while let Some(i) = ancestor {
        let parent = s.session.instances().get(i as usize)?;
        if !Kind::from_code(parent.kind)?.transparent() {
            let offset = s.layout.shifted_frame(s.layout.element(i as usize)?);
            f.x += offset.x;
            f.y += offset.y;
        }
        ancestor = parent.parent;
    }
    rect(w, f)?;
    let limit = f.width.min(f.height).max(0.) / 2.;
    w.floats(&radii(s.session.values(), corners, s.layout.paint(e).radius).map(|r| r.min(limit)))
}

impl Picture<'_, '_, '_> {
    fn after(&self, at: usize) -> usize {
        let items = self.s.session.instances();
        let mut end = at + 1;
        while items.get(end).and_then(|item| item.parent).is_some_and(|p| p as usize >= at) {
            end += 1;
        }
        end
    }

    fn children(&mut self, at: usize, origin: [f64; 2], depth: u32, mask: bool) -> Option<usize> {
        let session = self.s.session;
        let mut i = at + 1;
        while let Some(item) = session.instances().get(i).filter(|item| item.parent == Some(at as u32)) {
            let props = item.properties.slice(session.properties())?;
            let is_mask = session.values().truth(property(props, P::MaskContent)).ok()?;
            i = if is_mask == mask || !self.native {
                self.element(i, origin, depth + 1)?
            } else {
                self.after(i)
            };
        }
        Some(i)
    }

    fn element(&mut self, i: usize, origin: [f64; 2], depth: u32) -> Option<usize> {
        if depth > 128 { return None }
        let s = self.s;
        let session = s.session;
        let values = session.values();
        let item = session.instances().get(i)?;
        let props = item.properties.slice(session.properties())?;
        let get = |key| property(props, key);
        let has = |key| get(key) != Value::Null;
        let word = |key| text(values, get(key)).unwrap_or("");
        let kind = Kind::from_code(item.kind)?;
        let e = s.layout.element(i)?;
        if values.truth(get(P::Hidden)).ok()? || !s.layout.layout.tree.is_live(e) {
            return Some(self.after(i));
        }
        let paint = s.layout.paint(e);
        let mut f = s.layout.shifted_frame(e);
        f.x += origin[0];
        f.y += origin[1];
        let child_origin = if kind.transparent() { origin } else { [f.x, f.y] };
        let pose = s.layout.pose(e);
        let [all, sx, sy] = pose.scale;
        let (x, y) = (all * sx, all * sy);
        let turned = pose.rotation != 0. || x != 1. || y != 1.;
        let shadow = has(P::ShadowStyle) || values.double(get(P::Shadow)).unwrap_or_default() > 0.;
        let path = !word(P::PathData).is_empty();
        let plain = matches!(kind, Kind::Rect | Kind::Circle | Kind::VStack | Kind::HStack | Kind::ZStack | Kind::Spacer);
        if !self.native {
            if turned || shadow || !plain && !kind.transparent() || path || has(P::Mask) || has(P::Gradient) {
                self.whole = true;
            } else if matches!(kind, Kind::Rect | Kind::Circle) || has(P::Background) || paint.border > 0. {
                let [left, top, right, bottom] = self.bounds.unwrap_or([f.x, f.y, f.x, f.y]);
                self.bounds = Some([left.min(f.x - 1.), top.min(f.y - 1.), right.max(f.x + f.width + 1.), bottom.max(f.y + f.height + 1.)]);
            }
            return self.children(i, child_origin, depth, false);
        }
        let corners = get(P::Corners);
        let field = |record, name| values.lookup(record, name).unwrap_or(Value::Null);
        let number = |record, name, default| values.double(field(record, name)).unwrap_or(default);
        let radii = radii(values, corners, paint.radius);
        let equal = radii.iter().all(|&r| r == radii[0]);
        let curve = text(values, field(corners, "curve")).unwrap_or("");
        if !x.is_finite() || !y.is_finite() || x == 0. || y == 0. {
            return Some(self.after(i));
        }
        if paint.opacity != 1. || has(P::Rotation3D) || has(P::Shader) || turned && pose.flips {
            return None;
        }
        if turned {
            let [a, b] = s.layout.pivot(e, f);
            let t = Affine::moved(-a, -b).then(Affine::scaled(x, y))
                .then(Affine::turned(pose.rotation.to_radians())).then(Affine::moved(a, b));
            self.w.byte(Op::Push as u8)?;
            self.w.floats(&[t.a, t.b, t.c, t.d, t.tx, t.ty])?;
        }
        let mask = get(P::Mask);
        let gradient = has(P::Gradient);
        if kind.transparent() {
            if gradient || shadow || has(P::Mask) { return None }
            let end = self.children(i, child_origin, depth, false)?;
            if turned { self.w.byte(Op::Pop as u8)?; }
            return Some(end);
        }
        let ellipse = kind == Kind::Circle;
        let shape = |w: &mut Writer| {
            rect(w, f)?;
            if ellipse {
                w.byte(1)
            } else if curve == "path" && equal {
                w.byte(3)?;
                w.floats(&[radii[0]])
            } else if curve == "drawn" || !equal && !matches!(curve, "continuous" | "path") {
                w.byte(if curve == "drawn" { 5 } else { 4 })?;
                w.floats(&radii)
            } else if paint.radius > 0. {
                w.byte(2)?;
                w.floats(&[paint.radius])
            } else {
                w.byte(0)
            }
        };
        let mut follows = false;
        if shadow {
            if paint.clips || has(P::Mask) { return None }
            let style = get(P::ShadowStyle);
            let themed = matches!(style, Value::Record(_));
            let radius = number(style, "radius", if themed { 6. } else { values.double(get(P::Shadow))? });
            let dx = number(style, "x", 0.);
            let dy = number(style, "y", radius / 3.);
            if radius < 0. || ![radius, dx, dy].iter().all(|v| v.is_finite()) { return None }
            follows = themed && (path || field(style, "path") == Value::Bool(false));
            if !follows && (!equal || curve == "path") { return None }
            self.w.byte(if follows { Op::ShadowGroup } else { Op::Shadow } as u8)?;
            rect(self.w, f)?;
            let corner = if ellipse { f.width.min(f.height) * 0.5 } else { radii[0] };
            self.w.floats(&[corner, dx, dy, 2. * radius, number(style, "opacity", 0.18).clamp(0., 1.)])?;
            self.w.byte(themed.into())?;
            self.w.value(values, field(style, "color"), 0)?;
        }
        let mask_kind = match mask {
            Value::Record(_) if field(mask, "path") != Value::Null => Some(Op::PathMask),
            Value::Record(_) if field(mask, "image") != Value::Null => {
                if field(mask, "slice") != Value::Null { return None }
                Some(Op::ImageMask)
            }
            _ => match text(values, mask).or_else(|| text(values, field(mask, "value"))) {
                Some("content") => Some(Op::ContentMask),
                Some("circle") => Some(Op::CircleMask),
                Some("capsule") => Some(Op::CapsuleMask),
                Some("row" | "thumb" | "shimmer" | "pending" | "thinking") => return None,
                _ => None,
            },
        };
        let direct = mask_kind == Some(Op::PathMask) && kind == Kind::Image && !has(P::Background);
        if mask_kind.is_some() {
            self.w.byte(if direct { Op::PathClip } else { Op::Layer } as u8)?;
            rect(self.w, f)?;
            if direct { self.w.value(values, mask, 0)?; }
        }
        let children = session.instances().get(i + 1).is_some_and(|c| c.parent == Some(i as u32));
        let cutout = word(P::Blend) == "destinationOut";
        let leaf = |w: &mut Writer, tag: Op| {
            w.byte(tag as u8)?;
            rect(w, f)?;
            let pos = w.0.len();
            w.u32(0)?;
            host::append_target(session, i as u32, &mut w.0)?;
            let len = u32::try_from(w.0.len() - pos - 4).ok()?;
            w.0[pos..pos + 4].copy_from_slice(&len.to_le_bytes());
            Some(())
        };
        let end = if path {
            if children || paint.clips || gradient || has(P::Stroke) || has(P::Dash) { return None }
            leaf(self.w, Op::Path)?;
            i + 1
        } else if kind == Kind::Text {
            if children || paint.clips || gradient || has(P::Background) || paint.border > 0. { return None }
            leaf(self.w, Op::Text)?;
            i + 1
        } else {
            if !plain && kind != Kind::Image { return None }
            let fill = if has(P::Background) || !matches!(kind, Kind::Rect | Kind::Circle) { get(P::Background) } else { get(P::Foreground) };
            if cutout && (!matches!(kind, Kind::Rect | Kind::Circle) || gradient || children || paint.border > 0. || fill == Value::Null) { return None }
            if gradient {
                self.w.byte(Op::Gradient as u8)?;
                shape(self.w)?;
                gradient_axis(self.w, values, get(P::Gradient), f)?;
            } else if fill != Value::Null {
                self.w.byte(if cutout { Op::Cutout } else { Op::Fill } as u8)?;
                shape(self.w)?;
                self.w.value(values, fill, 0)?;
            }
            let end = if kind == Kind::Image {
                let mode = word(P::ContentMode);
                if children || gradient || paint.border > 0. || !word(P::Checkmark).is_empty()
                    || ["slice", "nine", "viewport"].iter().any(|prefix| mode.starts_with(prefix)) { return None }
                if f.width > 0. && f.height > 0. && !word(P::Image).is_empty() {
                    let clip = paint.radius > 0. || paint.clips || matches!(mode, "fill" | "aspectFill" | "center");
                    if clip { self.w.byte(Op::Clip as u8)?; shape(self.w)?; }
                    leaf(self.w, Op::Image)?;
                    if clip { self.w.byte(Op::Pop as u8)?; }
                }
                i + 1
            } else {
                if paint.clips && children { self.w.byte(Op::Clip as u8)?; shape(self.w)?; }
                let end = self.children(i, child_origin, depth, false)?;
                if paint.clips && children { self.w.byte(Op::Pop as u8)?; }
                end
            };
            if paint.border > 0. {
                if kind != Kind::Rect || has(P::BorderSides) || has(P::Dash) { return None }
                let arcs = has(P::Corners) && (curve != "drawn" || !equal);
                if arcs && matches!(curve, "continuous" | "path") { return None }
                self.w.byte(Op::Border as u8)?;
                rect(self.w, f)?;
                self.w.floats(&[paint.border])?;
                self.w.byte((curve == "drawn").into())?;
                self.w.byte(arcs.into())?;
                self.w.floats(&radii)?;
                self.w.value(values, get(P::BorderColor), 0)?;
            }
            end
        };
        if direct {
            self.w.byte(Op::Pop as u8)?;
        } else if let Some(mask_kind) = mask_kind {
            self.w.byte(Op::Mask as u8)?;
            match mask_kind {
                Op::ContentMask => { self.children(i, [f.x, f.y], depth, true)?; }
                Op::PathMask | Op::ImageMask => {
                    self.w.byte(mask_kind as u8)?;
                    rect(self.w, f)?;
                    self.w.value(values, mask, 0)?;
                }
                _ => {
                    let side = f.width.min(f.height);
                    self.w.byte(mask_kind as u8)?;
                    rect(self.w, if mask_kind == Op::CircleMask {
                        Frame { x: f.x + (f.width - side) / 2., y: f.y + (f.height - side) / 2., width: side, height: side }
                    } else { f })?;
                }
            }
            self.w.byte(Op::EndMask as u8)?;
        }
        if follows { self.w.byte(Op::EndShadow as u8)?; }
        if turned { self.w.byte(Op::Pop as u8)?; }
        Some(end)
    }
}
