use crate::number::{max, min};
use crate::{Point, Rect, Size};
pub const INSET: f64 = 20.;
pub const MARGIN: f64 = 4.;
pub const TOP_OVERLAP: f64 = 40.;
pub const TOP_DROP: f64 = 25.;
pub const EDGE: f64 = 0.5;
pub fn fit(at: f64, length: f64, limit: f64, margin: f64) -> f64 {
    max(
        margin,
        if at + length <= limit - margin {
            at
        } else if at - length >= margin {
            at - length
        } else {
            limit - length - margin
        },
    )
}
pub fn root_frame(trigger: Point, button: Option<Rect>, size: Size, bottom: bool, rtl: bool) -> Rect {
    let origin = button.map_or(trigger, |r| Point { x: r.min_x(), y: r.min_y() - 5. });
    let x = if rtl { button.map_or(trigger.x, |r| r.max_x()) + 18. - size.width } else { origin.x - 18. };
    let mut y = origin.y - size.height + INSET;
    if bottom {
        y += size.height - 2. * INSET
    }
    Rect::new(x, y, size.width, size.height)
}
pub fn submenu_frame(item: Rect, item_size: Size, size: Size, rtl: bool) -> Rect {
    let x = if rtl { item.min_x() + 25. - size.width } else { item.min_x() + item_size.width - 5. - INSET };
    Rect::new(x, item.max_y() + item_size.height - size.height, size.width, size.height)
}
pub fn adjusted(mut r: Rect, v: Rect, full: bool, parent: Option<Rect>, rtl: bool) -> Rect {
    if r.min_y() < v.min_y() {
        r.origin.y = v.min_y()
    } else if r.max_y() > v.max_y() && !full {
        r.origin.y = v.max_y() - r.height()
    }
    if r.min_x() < v.min_x() {
        r.origin.x = if let Some(p) = parent {
            p.max_x() - 2. * INSET
        } else if rtl {
            r.min_x() + r.width() - 2. * INSET
        } else {
            v.min_x() + 2. * INSET
        }
    } else if r.max_x() > v.max_x() {
        r.origin.x = if let Some(p) = parent {
            p.min_x() - r.width() + 2. * INSET + 5.
        } else {
            r.min_x() - r.width() + 2. * INSET
        }
    }
    r
}
fn clamp(x: f64, limit: f64) -> f64 {
    min(max(x, 0.), limit)
}
pub fn anchor(r: Rect, cursor: Point, button: Option<Rect>) -> Point {
    let panel = r.inset(INSET, INSET);
    let source = button
        .map_or(cursor, |b| Point { x: b.mid_x(), y: if panel.mid_y() <= b.mid_y() { b.min_y() } else { b.max_y() } });
    Point { x: clamp(source.x - panel.min_x(), panel.width()), y: clamp(source.y - panel.min_y(), panel.height()) }
}
pub fn submenu_anchor(r: Rect, item: Rect, panel: Rect) -> Point {
    Point {
        x: if r.mid_x() >= item.mid_x() { 0. } else { panel.width() },
        y: clamp(item.mid_y() - r.min_y() - panel.min_y(), panel.height()),
    }
}
pub fn top_panel_frame(menu: Rect, size: Size, extra: f64, outer: bool) -> Rect {
    Rect::new(
        menu.max_x() - size.width + TOP_OVERLAP - if outer { 0. } else { INSET },
        menu.max_y() - TOP_DROP - extra,
        size.width,
        size.height + extra,
    )
}
pub fn top_panel_anchor(menu: Rect, frame: Rect, cursor: Point) -> Point {
    Point {
        x: clamp(cursor.x - frame.min_x(), frame.width()),
        y: if frame.min_y() >= menu.max_y() - TOP_OVERLAP { 0. } else { frame.height() },
    }
}
pub fn appearance_origin(a: Point, b: Rect, p: Point, flipped: bool) -> Point {
    Point {
        x: clamp(a.x, b.width()) - b.width() * p.x,
        y: clamp(if flipped { b.height() - a.y } else { a.y }, b.height()) - b.height() * p.y,
    }
}
pub fn resized_frame(f: Rect, s: Size) -> Rect {
    Rect { origin: Point { x: f.min_x(), y: f.max_y() - s.height - 2. * INSET }, size: surface_size(s) }
}
pub fn constrained(mut r: Rect, v: Rect, top: bool) -> Rect {
    if r.width() > v.width() {
        r.size.width = v.width()
    }
    if r.max_x() > v.max_x() {
        r.origin.x = v.max_x() - r.width()
    }
    if r.min_x() < v.min_x() {
        r.origin.x = v.min_x()
    }
    if !top && r.min_y() < v.min_y() {
        r.origin.y = v.min_y()
    }
    if r.max_y() > v.max_y() {
        r.origin.y = v.max_y() - r.height()
    }
    r
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    pub shown: Rect,
    pub row: Rect,
    pub button: Rect,
    pub source: Rect,
    pub parent: Rect,
    pub owner: Rect,
    pub screen: Rect,
    pub trigger: Point,
    pub pointer: Point,
    pub content: Size,
    pub row_size: Size,
    pub panel: Size,
    pub strip: Size,
    pub extra: f64,
    pub event: isize,
    pub numbered: bool,
    pub bottom: bool,
    pub stays: bool,
    pub inside: bool,
    pub full: bool,
    pub rtl: bool,
    pub outer: bool,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub frame: Rect,
    pub panel: Rect,
    pub strip: Rect,
    pub anchor: Point,
    pub panel_anchor: Point,
    pub cursor: Point,
    pub content: Size,
    pub scrolls: bool,
}
impl Place {
    pub fn placed(self) -> Placed {
        let given = |r: Rect| (!r.width().is_nan()).then_some(r);
        let [shown, row, button, source, parent] =
            [self.shown, self.row, self.button, self.source, self.parent].map(given);
        let size = surface_size(self.content);
        let (wanted, keeps) = match (shown, row) {
            (Some(shown), _) => (resized_frame(shown, self.content), parent.is_none()),
            (None, Some(row)) => (submenu_frame(row, self.row_size, size, self.rtl), false),
            (None, None) => (root_frame(self.trigger, button, size, self.bottom, self.rtl), self.stays),
        };
        let visible = given(if self.full || self.inside && parent.is_none() { self.owner } else { self.screen });
        let frame = visible.map_or(wanted, |visible| {
            if keeps {
                let shade = if self.stays { MARGIN - INSET } else { 0. };
                return constrained(wanted, visible.inset(shade, shade), false);
            }
            let turned = adjusted(wanted, visible, self.full, parent, self.rtl);
            constrained(turned, visible.inset(-INSET, -INSET), false)
        });
        let above = top_panel_frame(frame, self.panel, self.extra, self.outer);
        let panel = visible.map_or(above, |visible| constrained(above, visible, true));
        let pressed = self.numbered && matches!(self.event, 0 | 2 | 3 | 5 | 6 | 8);
        let cursor = if pressed { self.pointer } else { self.trigger };
        Placed {
            frame,
            panel,
            strip: top_panel_content_frame(panel, self.strip, self.extra),
            anchor: match row {
                Some(row) => submenu_anchor(frame, row, panel_frame(frame.size)),
                None => anchor(frame, cursor, source.or(button)),
            },
            panel_anchor: top_panel_anchor(frame, panel, cursor),
            cursor,
            content: self.content,
            scrolls: false,
        }
    }
}
pub fn surface_size(s: Size) -> Size {
    Size { width: s.width + 2. * INSET, height: s.height + 2. * INSET }
}
pub fn panel_frame(s: Size) -> Rect {
    Rect::new(INSET, INSET, max(0., s.width - 2. * INSET), max(0., s.height - 2. * INSET))
}
pub fn top_panel_content_frame(f: Rect, s: Size, extra: f64) -> Rect {
    Rect::new(((f.width() - s.width) / 2.).floor(), extra, s.width, s.height)
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    pub frame: Rect,
    pub width: f64,
    pub gray: f64,
    pub alpha: f64,
    pub radius: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelLayout {
    pub shape: Rect,
    pub backdrop: Rect,
    pub effect: Rect,
    pub content_host: Rect,
    pub content: Rect,
    pub hits: Rect,
    pub rim: Edge,
    pub hairline: Edge,
    pub ground: f64,
}
impl PanelLayout {
    pub fn new(
        bounds: Rect,
        body: Option<Rect>,
        collapsed: Option<Rect>,
        radius: f64,
        glass: bool,
        hosts: bool,
        dark: bool,
    ) -> Self {
        let whole = body.unwrap_or(bounds);
        let shape = collapsed.unwrap_or(bounds);
        let backdrop = collapsed.unwrap_or(whole);
        let content_host = Rect { origin: Point::default(), size: backdrop.size };
        let edge = |outset: f64, width, gray, alpha| Edge {
            frame: shape.inset(-outset, -outset),
            width,
            gray,
            alpha,
            radius: radius + outset,
        };
        Self {
            shape,
            backdrop,
            content_host,
            effect: if glass { content_host } else { backdrop },
            content: if hosts { whole.moved(-backdrop.min_x(), -backdrop.min_y()) } else { whole },
            hits: collapsed.filter(|_| !glass && body != collapsed).unwrap_or(Rect::new(0., 0., f64::NAN, 0.)),
            rim: edge(0., 1., 1., if dark { 0.1 } else { 0.5 }),
            hairline: edge(EDGE, 0.5, 0., if dark { 0.85 } else { 0.2 }),
            ground: if dark { 0.16 } else { 1. },
        }
    }
}
