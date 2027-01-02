use super::box_model::Size;
use super::page::PageLayout;
use super::tree::{Kind, Point, bit};
use super::window::{furthest, position, starts_right};
use crate::model::{Frame, Value};
use crate::session::Session;
use crate::values::{Result, Values};
use loom_motion::{NavigationPlan, clamped};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Nearest,
    Start,
    Center,
    End,
}

impl Anchor {
    pub fn named(name: &str) -> Self {
        match name {
            "top" | "leading" | "start" => Self::Start,
            "center" => Self::Center,
            "bottom" | "trailing" | "end" => Self::End,
            _ => Self::Nearest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    Anchor(Anchor, f64),
    Reveal(f64),
    Centered(f64),
    Minimal { top: bool, previous: f64 },
    Offset(f64),
    By(f64),
}

const LONGEST_SCROLL: f64 = 10.;

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollRequest {
    pub id: String,
    pub aim: Aim,
    pub animated: bool,
    pub duration: Option<f64>,
}

impl ScrollRequest {
    pub fn lasting(mut self, seconds: Option<f64>) -> Self {
        self.duration = seconds.filter(|s| s.is_finite()).map(|s| s.min(LONGEST_SCROLL));
        self.animated &= self.duration.is_none_or(|s| s > 0.);
        self
    }

    pub fn read(values: Values<'_>, function: &str, args: &[Value]) -> Result<Option<Self>> {
        let Some(&Value::String(id)) = args.first() else {
            return Ok(None);
        };
        let finite = |at: usize| {
            let number = args.get(at).and_then(|&v| values.double(v));
            number.filter(|n| n.is_finite())
        };
        let (aim, flag) = match function {
            "scroll.to" => {
                let anchor = match args.get(1) {
                    Some(&Value::String(name)) => Anchor::named(values.string(name)?),
                    _ => Anchor::Nearest,
                };
                (Aim::Anchor(anchor, finite(3).unwrap_or(0.0)), 2)
            }
            "scroll.reveal" => (Aim::Reveal(finite(1).unwrap_or(0.0)), 2),
            "scroll.by" | "scroll.toOffset" => {
                let Some(number) = finite(1) else { return Ok(None) };
                let by = function == "scroll.by";
                (if by { Aim::By(number) } else { Aim::Offset(number) }, 2)
            }
            _ => return Ok(None),
        };
        let request = Self {
            id: values.string(id)?.to_owned(),
            aim,
            animated: args.get(flag).map_or(Ok(true), |&v| values.truth(v))?,
            duration: None,
        };
        Ok(Some(request.lasting(finite(3).filter(|_| function == "scroll.toOffset"))))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub viewport: Frame,
    pub offset: Point,
    pub size: Size,
    pub insets: [f64; 2],
}

pub fn row_offset(row: Frame, seen: Seen, gap: f64) -> Option<f64> {
    let [top, bottom] = seen.insets;
    let end = seen.viewport.y + seen.viewport.height - bottom;
    if row.y >= seen.viewport.y + top && row.y + row.height <= end {
        return None;
    }
    Some(row.y - seen.viewport.y + seen.offset.y - top - gap)
}

pub fn element_offset(
    e: Frame,
    seen: Seen,
    across: bool,
    mirrored: bool,
    anchor: Anchor,
    offset: f64,
) -> Option<f64> {
    let [top, bottom] = seen.insets;
    let (start, length, visible, current) = if across {
        (e.x - seen.viewport.x + seen.offset.x, e.width, seen.size.width, seen.offset.x)
    } else {
        let start = e.y - seen.viewport.y + seen.offset.y - top;
        (start, e.height, seen.size.height - top - bottom, seen.offset.y)
    };
    let end = start + length - visible;
    let target = match anchor {
        Anchor::Start => if mirrored { end } else { start },
        Anchor::Center => start - (visible - length) / 2.0,
        Anchor::End => if mirrored { start } else { end },
        Anchor::Nearest if mirrored && length > visible => end,
        Anchor::Nearest if start < current => start,
        Anchor::Nearest if start + length > current + visible => start.min(end),
        Anchor::Nearest => return None,
    };
    Some(target + if mirrored { -offset } else { offset })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Destination {
    pub scroll: u32,
    pub offset: f64,
    pub sticks_to_bottom: bool,
    pub animate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollPreview {
    pub instance: u32,
    pub edge: f64,
    pub destination: Option<Destination>,
}

impl PageLayout {
    pub(super) fn frame_in_page(&self, e: u32) -> Frame {
        self.frame_after(e, None)
    }

    pub(crate) fn frame_after(&self, e: u32, slide: Option<crate::page::Scroll>) -> Frame {
        let tree = &self.layout.tree;
        let slid = slide.and_then(|slide| Some((self.element(slide.instance as usize)?, slide.distance)));
        let mut rect = self.projected_frame(e);
        let mut host = tree.host(e);
        while let Some(h) = host {
            let (frame, offset) = (self.projected_frame(h), tree.offset(h));
            rect.x += frame.x - offset.x;
            rect.y += frame.y - offset.y - slid.map_or(0., |(e, distance)| if e == h { distance } else { 0. });
            host = tree.host(h);
        }
        rect
    }

    pub fn text_frame_in_page(&self, e: u32) -> Frame {
        let frame = self.frame_in_page(e);
        let padding = self.insets(e);
        Frame {
            x: frame.x + padding.leading,
            y: frame.y + padding.top,
            width: (frame.width - padding.horizontal()).max(0.),
            height: (frame.height - padding.vertical()).max(0.),
        }
    }

    pub fn text_effects(&self, mut e: u32, time: f64) -> (Option<crate::display::Replicas>, Option<(Frame, crate::display::MaskBand)>) {
        let (mut copies, mut mask) = (None, None);
        loop {
            if let Some(effects) = self.effects.get(&e) {
                copies = copies.or_else(|| effects.replicas());
                if mask.is_none() && let Some(operand) = effects.mask() {
                    let frame = self.frame_in_page(e);
                    mask = operand.at(frame.width, time).map(|band| (frame, band));
                }
            }
            let Some(parent) = self.layout.tree.host(e) else { return (copies, mask) };
            e = parent;
        }
    }

    pub fn text_opacity(&self, e: u32) -> f64 {
        self.path_shift(e).and_then(|path| path.opacity).unwrap_or(self.paint(e).opacity)
    }

    fn found_move(&self, a: u32, text: Option<u32>) -> Option<[f64; 2]> {
        let mut shift = [0.; 2];
        if self.poses.contains_key(&a) {
            let p = self.pose(a);
            if p.rotation != 0. || p.scale != [1., 1., 1.] || p.flips {
                return None;
            }
            shift = p.offset;
        }
        if let Some(path) = self.path_shift(a) {
            if path.scale != 1. {
                return None;
            }
            shift = [shift[0] + path.shift[0], shift[1] + path.shift[1]];
        }
        let changes = self.effects.get(&a).is_some_and(|fx| {
            fx.blur > 0. || fx.is_mask || fx.extra.as_deref().is_some_and(|x| {
                x.shader.is_some()
                    || x.mask.is_some()
                    || x.morphology.is_some()
                    || x.matrix.is_some()
                    || x.cube.is_some()
                    || x.tilt.is_some()
                    || x.replicas.is_some()
                    || (text == Some(a) && (x.text_roll.is_some() || x.text_path.is_some()))
            })
        });
        (!changes).then_some(shift)
    }

    pub fn found_origin(&self, e: u32, whole: bool) -> [f64; 2] {
        let mut origin = if whole { self.frame_in_page(e) } else { self.text_frame_in_page(e) };
        let mut current = Some(e);
        while let Some(a) = current {
            let [x, y] = self.found_move(a, None).unwrap_or_default();
            (origin.x, origin.y) = (origin.x + x, origin.y + y);
            current = self.layout.tree.host(a);
        }
        [origin.x, origin.y]
    }

    pub fn finds_rows(&self, list: u32) -> bool {
        !super::window::is_grid(&self.layout.tree, list)
            && std::iter::successors(Some(list), |&a| self.layout.tree.host(a)).all(|a| self.found_move(a, None).is_some())
    }

    pub fn text_document_clip(&self, e: u32, whole: bool) -> (u8, Frame, Frame) {
        const REACH: f64 = 1048576.;
        let origin = if whole { self.frame_in_page(e) } else { self.text_frame_in_page(e) };
        let content = Frame { x: 0., y: 0., width: origin.width, height: origin.height };
        if content.width <= 0. || content.height <= 0. {
            return (0, content, Frame::default());
        }
        let tree = &self.layout.tree;
        let mut clip = if whole {
            Frame { x: -REACH, y: -REACH, width: content.width + 2. * REACH, height: content.height + 2. * REACH }
        } else {
            content
        };
        let mut moved = [0.; 2];
        let mut scrolled = false;
        let mut current = Some(e);
        while let Some(a) = current {
            let paint = self.paint(a);
            if self.text_opacity(a) <= 0. || tree.style(a).has(super::style::flag::HIDDEN) {
                return (0, content, Frame::default());
            }
            let Some(shift) = self.found_move(a, Some(e)) else {
                return (1, content, Frame::default());
            };
            let kind = tree.n(a).kind;
            let is_scroll = matches!(kind, Kind::Scroll | Kind::HScroll);
            let next = tree.host(a);
            scrolled |= is_scroll;
            let cut = (paint.clips || next.is_none() && whole) && !is_scroll && !(next.is_none() && scrolled);
            if cut {
                if paint.clips && (paint.radius > 0. || paint.corners) {
                    return (1, content, Frame::default());
                }
                let af = self.frame_in_page(a);
                let ax = af.x - origin.x - moved[0];
                let ay = af.y - origin.y - moved[1];
                let x = clip.x.max(ax);
                let y = clip.y.max(ay);
                let r = (clip.x + clip.width).min(ax + af.width);
                let b = (clip.y + clip.height).min(ay + af.height);
                if r <= x || b <= y {
                    return (0, content, Frame::default());
                }
                clip = Frame { x, y, width: r - x, height: b - y };
            }
            moved = [moved[0] + shift[0], moved[1] + shift[1]];
            current = next;
        }
        (2, content, clip)
    }

    pub fn reveal_text(&self, instance: usize, mut first: Frame, mut span: Frame, scale: f64) -> Option<Vec<(u32, bool, f64)>> {
        if !scale.is_finite() || scale <= 0. { return None; }
        let mut targets = Vec::new();
        let mut element = self.element(instance)?;
        let tree = &self.layout.tree;
        if tree.n(element).kind != Kind::Text { return None; }
        while let Some(scroll) = self.nearest(element, true) {
            let seen = self.seen(scroll);
            let content = tree.content(scroll);
            let across = tree.n(scroll).kind == Kind::HScroll;
            let target = if across {
                let x = first.x + first.width / 2. - seen.viewport.x + seen.offset.x;
                let offset = loom_motion::clamped(x - seen.size.width / 2., (content.width - seen.size.width).max(0.));
                let delta = offset - seen.offset.x;
                first.x -= delta;
                span.x -= delta;
                delta
            } else {
                let [top, bottom] = seen.insets;
                if span.height > seen.size.height - bottom { span = first; }
                let y = span.y - seen.viewport.y + seen.offset.y;
                let offset = center(seen.size.height, top, bottom, content.height, scale, y, span.height);
                if offset.is_finite() {
                    first.y += seen.offset.y - offset;
                    span.y += seen.offset.y - offset;
                }
                offset
            };
            if target.is_finite() { targets.push((self.instance(scroll)?, across, target)); }
            element = scroll;
        }
        Some(targets)
    }

    fn reveal_frame(&self, e: u32) -> Frame {
        let tree = &self.layout.tree;
        let mut frame = self.frame_in_page(e);
        let Some(parent) = tree.host(e) else { return frame };
        let siblings = tree.n(parent).laid;
        if tree.n(parent).has(bit::LAID)
            && let Some(index) = (1..siblings.len()).find(|&i| tree.id(siblings, i - 1) == e)
        {
            let next = tree.n(tree.id(siblings, index));
            if next.kind == Kind::Divider || next.kind == Kind::Spacer && next.frame.height == 1. {
                frame.height = frame.height.max(next.frame.y + next.frame.height - tree.n(e).frame.y);
            }
        }
        frame
    }

    pub fn reveal_flash(&self, instance: u32) -> Option<(Frame, Option<(u32, Frame)>)> {
        let e = self.element(instance as usize)?;
        let mut frame = self.reveal_frame(e);
        let tree = &self.layout.tree;
        let mut ancestor = tree.host(e);
        while let Some(host) = ancestor {
            let paint = self.paint(host);
            if tree.n(host).kind == Kind::Scroll {
                let viewport = self.frame_in_page(host);
                frame.x = viewport.x;
                frame.width = viewport.width;
                break;
            }
            if paint.clips && paint.radius > 0. {
                let card = self.frame_in_page(host);
                frame.x = card.x;
                frame.width = card.width;
                return Some((frame, Some((self.instance(host)?, card))));
            }
            ancestor = tree.host(host);
        }
        Some((frame, None))
    }

    pub fn reveal_location(&self, instance: u32, scroll: u32) -> Option<(Frame, f64)> {
        let e = self.element(instance as usize)?;
        let frame = self.reveal_frame(e);
        let mut host = self.layout.tree.host(e);
        while let Some(h) = host {
            if self.instance(h) == Some(scroll) {
                let seen = self.seen(h);
                return Some((frame, frame.y - seen.viewport.y + seen.offset.y));
            }
            host = self.layout.tree.host(h);
        }
        Some((frame, f64::NAN))
    }

    pub fn keyboard_offset(&self, scroll: u32, row: u32, inset: f64, direction: Option<i64>, previous: Option<u32>) -> Option<f64> {
        let host = self.nearest(self.element(row as usize)?, false)?;
        if self.instance(host) != Some(scroll) { return None }
        let (frame, y) = self.reveal_location(row, scroll)?;
        let seen = self.seen(host);
        let start = y - inset;
        let end = y + frame.height - (seen.size.height - seen.insets[1]);
        if start >= seen.offset.y && end <= seen.offset.y { return None }
        if let Some(direction) = direction {
            let height = previous.and_then(|p| self.element(p as usize)).map_or(0., |e| self.reveal_frame(e).height);
            return Some(if direction > 0 { start - height } else { end + height });
        }
        Some(if start < seen.offset.y { start } else { start.min(end) })
    }

    fn seen(&self, scroll: u32) -> Seen {
        let tree = &self.layout.tree;
        let frame = tree.n(scroll).frame;
        Seen {
            viewport: self.frame_in_page(scroll),
            offset: tree.offset(scroll),
            size: Size { width: frame.width, height: frame.height },
            insets: tree.scroll(scroll).map_or([0.0; 2], |s| [s.inset_top, s.inset_bottom]),
        }
    }

    pub fn from_leading(&self, scroll: u32, offset: f64) -> f64 {
        let tree = &self.layout.tree;
        if starts_right(tree, scroll) && !tree.is_pager(scroll) {
            furthest(tree, scroll) - offset
        } else {
            offset
        }
    }

    fn place_in(&self, scroll: u32, e: u32) -> f64 {
        let tree = &self.layout.tree;
        let (mut y, mut host) = (self.projected_frame(e).y, tree.host(e));
        while let Some(h) = host.filter(|&h| h != scroll) {
            y += self.projected_frame(h).y - tree.offset(h).y;
            host = tree.host(h);
        }
        y
    }

    pub(super) fn nearest(&self, e: u32, across: bool) -> Option<u32> {
        let tree = &self.layout.tree;
        let mut host = tree.host(e);
        while let Some(h) = host {
            let kind = tree.n(h).kind;
            if kind == Kind::Scroll || across && kind == Kind::HScroll {
                return Some(h);
            }
            host = tree.host(h);
        }
        None
    }

    pub fn scroll_moved_by(
        &self,
        session: &mut Session<'_>,
        request: &ScrollRequest,
    ) -> Result<Option<ScrollPreview>> {
        let (scroll, edge, destination) = if let Some(e) = self.find(session, &request.id)? {
            if self.is_hidden(e) { return Ok(None); }
            let Some(to) = self.destination(request.aim, e, None) else { return Ok(None) };
            let limit = furthest(&self.layout.tree, to.scroll);
            let edge = if NavigationPlan::is_settled(clamped(to.offset, limit), 0.0) {
                -1.0
            } else if NavigationPlan::is_settled(clamped(to.offset, limit), limit) {
                1.0
            } else {
                0.0
            };
            (Some(to.scroll), edge, Some(to))
        } else {
            let row = self.matching_row(session, &request.id, None)?;
            let list = row.and_then(|(list, _)| self.live(list));
            let across = matches!(request.aim, Aim::Anchor(..));
            (list.and_then(|list| self.nearest(list, across)), 0.0, None)
        };
        Ok(scroll.and_then(|scroll| self.instance(scroll)).map(|instance| ScrollPreview { instance, edge, destination }))
    }

    pub fn destination(&self, aim: Aim, e: u32, goal: Option<f64>) -> Option<Destination> {
        self.alignment(aim, e, goal, false)
    }

    pub(super) fn alignment(&self, aim: Aim, e: u32, goal: Option<f64>, settling: bool) -> Option<Destination> {
        let tree = &self.layout.tree;
        let kind = tree.n(e).kind;
        let scrolls = matches!(kind, Kind::Scroll | Kind::HScroll);
        let to = |scroll, offset| Destination { scroll, offset, sticks_to_bottom: false, animate: true };
        match aim {
            Aim::Offset(offset) => scrolls.then(|| to(e, self.from_leading(e, offset))),
            Aim::By(distance) => scrolls.then(|| {
                let current = self.from_leading(e, goal.unwrap_or_else(|| position(tree, e)));
                to(e, self.from_leading(e, current + distance))
            }),
            Aim::Anchor(anchor, _) if scrolls => {
                let ends = anchor == Anchor::End;
                let offset = if ends { furthest(tree, e) } else { 0.0 };
                Some(Destination {
                    scroll: e,
                    offset: self.from_leading(e, offset),
                    sticks_to_bottom: ends && kind == Kind::Scroll,
                    animate: true,
                })
            }
            Aim::Anchor(anchor, offset) => {
                let scroll = self.nearest(e, true)?;
                let across = tree.n(scroll).kind == Kind::HScroll;
                let mirrored = across && tree.n(scroll).has(bit::RTL) && !tree.is_pager(scroll);
                let (frame, seen) = (self.frame_in_page(e), self.seen(scroll));
                if let Some(target) = element_offset(frame, seen, across, mirrored, anchor, offset) {
                    return Some(to(scroll, target));
                }
                if settling { return None; }
                let flight = self.scroll_flight(scroll)?;
                let mut landing = frame;
                let current = if across { seen.offset.x } else { seen.offset.y };
                if across { landing.x += current - flight.to; } else { landing.y += current - flight.to; }
                element_offset(landing, seen, across, mirrored, anchor, offset).map(|_| to(scroll, current))
            }
            Aim::Centered(_) | Aim::Minimal { .. } => {
                let scroll = self.nearest(e, false)?;
                let (height, row) = (self.reveal_frame(e).height, self.place_in(scroll, e));
                let seen = self.seen(scroll);
                let [top, bottom] = seen.insets;
                let (viewport, content) = (seen.size.height, tree.content(scroll).height);
                let (offset, animate) = match aim {
                    Aim::Centered(scale) => (center(viewport, top, bottom, content, scale, row, height), true),
                    Aim::Minimal { top: start, previous } => {
                        let rest = goal.unwrap_or(seen.offset.y);
                        if !settling && shows(row - rest, height, rest, top, bottom, viewport) { return None; }
                        minimal(row, height, viewport, 0., content, top, bottom, furthest(tree, scroll), start, previous)
                    }
                    _ => return None,
                };
                offset.is_finite().then(|| Destination { animate, ..to(scroll, offset) })
            }
            Aim::Reveal(gap) => {
                let scroll = self.nearest(e, false)?;
                let seen = self.seen(scroll);
                let mut row = self.frame_in_page(e);
                if let Some(offset) = row_offset(row, seen, gap) {
                    return Some(to(scroll, offset));
                }
                if settling { return None; }
                let flight = self.scroll_flight(scroll)?;
                row.y += seen.offset.y - flight.to;
                row_offset(row, seen, gap).map(|_| to(scroll, seen.offset.y))
            }
        }
    }
}

pub fn center(
    viewport: f64,
    top: f64,
    bottom: f64,
    content: f64,
    scale: f64,
    row: f64,
    row_height: f64,
) -> f64 {
    let height = (viewport - bottom).max(0.);
    let document = content - top - bottom;
    if document < height {
        return f64::NAN;
    }
    let start = row - top;
    let y = if row_height > height {
        start
    } else if start + row_height > height / 2. {
        start - ((height - row_height) / 2. * scale).floor() / scale
    } else {
        0.
    };
    let y = y
        .max(-top)
        .min(document - height)
        .round()
        .min(document - viewport + bottom);
    loom_motion::clamped(y + top, (content - viewport).max(0.))
}

pub fn shows(row: f64, height: f64, offset: f64, top: f64, bottom: f64, viewport: f64) -> bool {
    let end = (row + offset - top).round() + height + top - offset;
    row >= 0. && row + height <= viewport && (bottom == 0. || end <= viewport - bottom)
}

pub fn minimal(
    row: f64, height: f64, viewport: f64, offset: f64, content: f64, top: f64, bottom: f64,
    limit: f64, start: bool, previous: f64,
) -> (f64, bool) {
    let space = (viewport - bottom).max(0.);
    let document = viewport.max(content - top - bottom);
    let y = (row + offset - top).round();
    let edge = if start { y - previous } else { y - (space - height) + previous };
    let clipped = edge.max(-top).min(document - space).round().min(document - viewport + bottom);
    let goal = if start { clipped } else { clipped + top };
    (loom_motion::clamped(goal, limit), goal >= 0.)
}

#[test]
fn reveal_edges_keep_the_previous_row_and_respect_bottom_insets() {
    assert_eq!(minimal(-40., 20., 100., 90., 500., 10., 5., 400., true, 15.), (25., true));
    assert_eq!(minimal(100., 20., 100., 90., 500., 10., 5., 400., false, 15.), (130., true));
    assert!(!shows(76., 20., 90., 10., 5., 100.));
    assert!(shows(75., 20., 90., 10., 5., 100.));
    assert_eq!(minimal(-100., 20., 100., 20., 500., 10., 5., 400., true, 0.), (0., false));
    assert_eq!(center(100., 0., 0., 500., 2., 100., 20.), 60.);
}

#[test]
fn scroll_actions_default_optional_distances_and_reject_invalid_required_ones() {
    use crate::binary::Constants;
    use crate::model::StringId;
    use crate::values::Arena;
    use Value::{Bool, Double};

    let constants = Constants::of_texts(&["row", "list", "center", "top", "bottom"]);
    let [row, list, center, top, bottom] = [0, 1, 2, 3, 4].map(|i| Value::String(StringId(i)));
    let values = Values { constants: &constants, arena: &Arena::default() };
    let read = |name, args: &[Value]| ScrollRequest::read(values, name, args).unwrap();
    let request = |id: &str, aim, animated| Some(ScrollRequest { id: id.to_owned(), aim, animated, duration: None });
    let (nan, infinity) = (Double(f64::NAN), Double(f64::INFINITY));

    assert_eq!(read("scroll.to", &[]), None);
    assert_eq!(read("scroll.to", &[list, bottom, Bool(false)]), request("list", Aim::Anchor(Anchor::End, 0.), false));
    assert_eq!(
        read("scroll.to", &[row, center, Bool(false), Double(12.)]),
        request("row", Aim::Anchor(Anchor::Center, 12.), false)
    );
    assert_eq!(
        read("scroll.to", &[row, top, Bool(true), nan]),
        request("row", Aim::Anchor(Anchor::Start, 0.), true)
    );
    assert_eq!(read("scroll.by", &[list]), None);
    assert_eq!(read("scroll.by", &[list, infinity]), None);
    assert_eq!(read("scroll.by", &[list, Double(-40.), Bool(false)]), request("list", Aim::By(-40.), false));
    assert_eq!(read("scroll.toOffset", &[list, nan]), None);
    assert_eq!(read("scroll.toOffset", &[list, Double(125.)]), request("list", Aim::Offset(125.), true));
    let lasting = |animated, seconds| {
        let args = [list, Double(125.), Bool(animated), Double(seconds)];
        let asked = read("scroll.toOffset", &args).unwrap();
        (asked.animated, asked.duration)
    };
    assert_eq!(lasting(true, 0.07), (true, Some(0.07)));
    assert_eq!(lasting(true, 60.), (true, Some(10.)));
    assert_eq!(lasting(true, f64::NAN), (true, None));
    assert_eq!(lasting(true, 0.), (false, Some(0.)));
    assert_eq!(lasting(false, 0.25), (false, Some(0.25)));
    assert_eq!(read("scroll.to", &[row, top, Bool(true), Double(12.)]).unwrap().duration, None);
    assert_eq!(read("scroll.reveal", &[row, infinity, Bool(false)]), request("row", Aim::Reveal(0.), false));
    assert_eq!(read("scroll.reveal", &[row, Double(16.)]), request("row", Aim::Reveal(16.), true));
}

#[test]
fn a_centred_row_needs_content_taller_than_the_viewport_and_stays_inside_it() {
    assert!(center(400., 20., 20., 350., 2., 100., 40.).is_nan());
    assert_eq!(center(200., 10., 10., 1000., 2., 20., 30.), 10.);
    assert_eq!(center(200., 10., 10., 1000., 2., 500., 40.), 425.);
    assert_eq!(center(200., 10., 10., 1000., 2., 950., 30.), 800.);
    assert_eq!(center(200., 10., 10., 1000., 2., 300., 300.), 300.);
}
