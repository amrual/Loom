use crate::desktop::glass::{MAX_PANELS, Panel};
use super::{PAINTED, Scene, Shape, part::TimedQuad, retained::MAX_ROW_PIXELS, text};
use gpui::{App, Bounds, ContentMask, CornerCurve, ImageId, Pixels, Point, Window, point, px};
use loom_render::presentation::{Motion, Sample};
use std::{ops::{Range, RangeInclusive}, rc::Rc, sync::Arc};

pub(super) struct List {
    items: Range<usize>,
    viewport: Bounds<Pixels>,
    scroll: [f64; 2],
}

impl List {
    pub(super) fn placed(&self, first: usize, by: Point<Pixels>, outer: &Bounds<Pixels>) -> Option<Self> {
        let viewport = self.viewport + by;
        viewport.is_contained_within(outer)
            .then(|| Self { items: first + self.items.start..first + self.items.end, viewport, scroll: self.scroll })
    }

    #[cfg(feature = "redraw_log")]
    pub(super) fn contains(&self, index: usize) -> bool {
        self.items.contains(&index)
    }

    #[cfg(feature = "redraw_log")]
    pub(super) fn scroll_y(&self) -> f64 {
        self.scroll[1]
    }
}

#[derive(Clone)]
pub(super) struct Strip {
    pub items: Range<usize>,
    pub viewport: Bounds<Pixels>,
    pub above: f64,
    pub below: f64,
    pub(super) clips: Vec<(usize, Bounds<Pixels>)>,
    pins: Vec<(Range<usize>, loom_render::drawing::PinBounds, f64)>,
    pub(super) viewport_images: Vec<usize>,
}

impl super::Stage {
    pub(super) fn begin_strip_edge(&mut self, top: f64, bottom: f64, at_start: bool, at_end: bool) -> Option<Strip> {
        let viewport = *self.clips.last()?;
        let top = if at_start { top.min(f64::from(f32::from(viewport.top()))) } else { top };
        let bottom = if at_end { bottom.max(f64::from(f32::from(viewport.bottom()))) } else { bottom };
        self.begin_strip(top, bottom)
    }

    pub(super) fn begin_strip(&mut self, top: f64, bottom: f64) -> Option<Strip> {
        let viewport = *self.clips.last()?;
        let above = f64::from(f32::from(viewport.top())) - top;
        let below = bottom - f64::from(f32::from(viewport.bottom()));
        if self.preparing.is_some() || self.is_layered() || above < 0. || below < 0. { return None; }
        let mut full = viewport;
        full.origin.y = px(top as f32);
        full.size.height = px((bottom - top) as f32);
        self.viewport_images.clear();
        self.preparing = Some((viewport, full));
        Some(Strip { items: self.frame.items.len()..0, viewport, above, below, clips: Vec::new(), pins: Vec::new(), viewport_images: Vec::new() })
    }

    pub(super) fn put_list(&mut self, first: usize, scroll: [f64; 2]) {
        let items = first..self.frame.items.len();
        if let Some(&viewport) = self.clips.last() && !items.is_empty() && !self.is_layered() {
            self.frame.lists.push(List { items, viewport, scroll });
        }
    }

    pub(super) fn begin_pin(&mut self) -> Option<usize> {
        let strip = self.frame.strip.as_ref()?;
        if self.preparing.is_some() || self.is_layered() || *self.clips.last()? != strip.viewport { return None; }
        self.preparing = Some(strip.coverage());
        Some(self.frame.items.len())
    }

    pub(super) fn end_pin(&mut self, first: usize, pin: loom_render::drawing::PinBounds, y: f64) {
        self.preparing = None;
        let Some(strip) = self.frame.strip.as_mut() else { return };
        let end = self.frame.items.len();
        if first < strip.items.end || first >= end { return; }
        strip.clamp(first..end, &mut self.frame.items);
        if self.frame.items[first..].iter().all(moves) {
            strip.pins.push((first..end, pin, y));
        }
    }

    pub(super) fn end_strip(&mut self, mut strip: Strip) {
        self.preparing = None;
        strip.items.end = self.frame.items.len();
        if strip.items.is_empty() { return; }
        strip.viewport_images = std::mem::take(&mut self.viewport_images);
        strip.viewport_images.retain_mut(|index| {
            if !strip.items.contains(index) { return false; }
            *index -= strip.items.start;
            true
        });
        strip.clamp(strip.items.clone(), &mut self.frame.items);
        self.frame.strip = Some(strip);
    }
}

impl Strip {
    pub(super) fn coverage(&self) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let mut full = self.viewport;
        full.origin.y -= px(self.above as f32);
        full.size.height += px((self.above + self.below) as f32);
        (self.viewport, full)
    }

    fn clamp(&mut self, range: Range<usize>, items: &mut [super::Item]) {
        for index in range {
            let item = &mut items[index];
            if !item.clip.is_contained_within(&self.viewport) {
                self.clips.push((index - self.items.start, item.clip));
                item.clip = item.clip.intersect(&self.viewport);
                if let Shape::Group(_, bounds) = &mut item.shape { *bounds = item.clip; }
            }
        }
    }

    pub(super) fn original_clip(&self, index: usize, fallback: Bounds<Pixels>) -> Bounds<Pixels> {
        self.clips.iter().find(|(i, _)| self.items.start + i == index).map_or(fallback, |(_, clip)| *clip)
    }

    pub(super) fn placed(&self, first: usize, by: Point<Pixels>) -> Self {
        let mut placed = self.clone();
        placed.viewport = self.viewport + by;
        placed.items = first + self.items.start..first + self.items.end;
        for (range, ..) in &mut placed.pins { range.start += first; range.end += first; }
        for (_, clip) in &mut placed.clips { *clip = *clip + by; }
        placed
    }
}

// A software effect is already composited with the pixels below it. Keep its
// source area and the resulting pictures with the frame, not the staging cache.
pub(super) struct SoftwareRead {
    area: Bounds<Pixels>,
    first: usize,
    pictures: Rc<[ImageId]>,
}

impl SoftwareRead {
    pub(super) fn placed(&self, first: usize, by: Point<Pixels>) -> Self {
        Self { area: self.area + by, first: first + self.first, pictures: self.pictures.clone() }
    }

    fn before(&self, items: &[super::Item], at: usize) -> bool {
        // A background painted before the moving strip is safe. Verify the
        // actual pictures: group flattening or row packing may shift indices.
        self.first.checked_add(self.pictures.len()).filter(|end| *end <= at)
            .and_then(|end| items.get(self.first..end))
            .is_some_and(|items| items.iter().zip(self.pictures.iter()).all(|(item, id)| {
                matches!(&item.shape, Shape::Image(draw) if draw.data.id == *id)
            }))
    }
}

impl super::Frame {
    pub(super) fn remember_software_read(&mut self, first: usize, area: Bounds<Pixels>) {
        let pictures = self.items[first..].iter().filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some(draw.data.id),
            _ => None,
        }).collect::<Rc<[_]>>();
        if !pictures.is_empty() {
            self.software_reads.push(SoftwareRead { area, first, pictures });
        }
    }
}

pub struct ScrollBand {
    pub generation: u64,
    pub items: Range<usize>,
    pub viewport: Bounds<Pixels>,
    pub prepared: RangeInclusive<f64>,
    pub origin: f64,
    pub motion: Motion,
}

#[derive(Clone)]
pub(super) struct Scroll {
    content: Rc<ScrollContent>,
    pub sample: Sample,
    held: Option<(f64, f64)>,
    is_refilled: bool,
}

pub(super) struct ScrollContent {
    pub layer: Option<Rc<gpui::SystemLayer>>,
    pub band: ScrollBand,
    pub panels: Box<[Panel]>,
    pub(super) thumb: Option<Arc<TimedQuad>>,
    tail: usize,
    is_list: bool,
}

impl std::ops::Deref for Scroll {
    type Target = ScrollContent;

    fn deref(&self) -> &Self::Target {
        &self.content
    }
}

impl super::Item {
    pub(super) fn same_quad(&self, other: &Self, scale: f32) -> bool {
        let (Shape::Quad(a, r, fill, edges, stroke), Shape::Quad(b, s, last, border, ink)) = (&self.shape, &other.shape) else { return false };
        self.clip == other.clip && self.curve == other.curve && a.size == b.size && r == s && fill == last && edges == border && stroke == ink
            && super::as_painted(*a, scale) == super::as_painted(*b, scale)
    }
}

impl Scroll {
    pub(super) fn range(&self) -> Range<usize> {
        self.band.items.start..self.tail
    }

    pub(super) fn advance(&mut self, time: f64) -> Option<()> {
        if self.held.is_some() { return Some(()); }
        let sample = self.band.motion.sample(time);
        if !self.band.prepared.contains(&sample.position) { return None; }
        self.sample = sample;
        Some(())
    }

    pub(super) fn translation(&self, scale: f32) -> Point<Pixels> {
        let scale = f64::from(scale);
        let offset = |y: f64| if self.is_list { (y * scale).round() / scale } else { y };
        point(px(0.), px((offset(self.band.origin) - offset(self.sample.position)) as f32))
    }

    pub(super) fn knob(&self, time: f64) -> Option<super::Item> {
        self.thumb.as_ref()?.following(self.sample.position, self.elapsed(time)).0
    }

    pub(super) fn repeats_at(&self, time: f64, previous: &Self, before: f64, window: &Window) -> bool {
        if !Rc::ptr_eq(&self.content, &previous.content) { return false; }
        let scale = window.scale_factor();
        if self.translation(scale) != previous.translation(scale) { return false; }
        if self.tail > self.band.items.end + usize::from(self.thumb.is_some()) && self.sample.position != previous.sample.position { return false; }
        if !previous.sample.finished && !self.panels.is_empty() && Panel::needed(window.initial_effect_frame_time()) { return false; }
        match (self.knob(time), previous.knob(before)) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_quad(&b, scale),
            _ => false,
        }
    }

    fn elapsed(&self, time: f64) -> f64 {
        time - self.held.map_or_else(|| self.band.motion.end_time(), |(at, _)| at)
    }
}

pub(super) fn moves(item: &super::Item) -> bool {
    matches!(item.shape, Shape::Quad(..) | Shape::Image(_) | Shape::Row(..)
        | Shape::Group(..) | Shape::Path(..) | Shape::Blend(..) | Shape::Turned(..) | Shape::Specks(..)
        | Shape::Shadow(..) | Shape::Backdrop(_) | Shape::Text(_, _, _, _, 1., false, ..))
}

impl Scene {
    fn indicator(&self) -> Option<&super::part::Part> {
        let mut parts = self.visible_parts().filter(|p| p.scroll_offset().is_some());
        let part = parts.next()?;
        parts.next().is_none().then_some(part)
    }

    pub(in crate::desktop) fn has_strip(&self) -> bool {
        self.scroll.is_some()
    }

    pub(in crate::desktop) fn shares_strip(&self, other: &Self) -> bool {
        self.scroll.as_ref().zip(other.scroll.as_ref()).is_some_and(|(a, b)| Rc::ptr_eq(&a.content, &b.content))
            && self.shares_items(other)
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(other.parts.iter()).all(|(a, b)| a.items == b.items && a.shown.is_some() == b.shown.is_some())
    }

    pub(in crate::desktop) fn shift_by(&mut self, at: Point<Pixels>, time: f64, dy: f64) -> Option<()> {
        let scroll = self.scroll.as_mut().filter(|s| s.held.is_some() && s.band.viewport.contains(&at))?;
        let position = scroll.sample.position - dy;
        if !scroll.band.prepared.contains(&position) { return None; }
        scroll.sample.position = position;
        scroll.held = Some((time, -dy));
        self.time = time;
        Some(())
    }

    pub(in crate::desktop) fn hold(&mut self, band: ScrollBand, time: f64) -> Option<()> {
        self.release(band)?;
        let scroll = self.scroll.as_mut()?;
        scroll.held = Some((time, scroll.sample.position - scroll.band.origin));
        self.time = time;
        Some(())
    }

    pub(in crate::desktop) fn resume_hold(&mut self, previous: &Self, at: Point<Pixels>, dy: f64) -> Option<()> {
        let scroll = previous.scroll.as_ref()?;
        let held = scroll.held?;
        let position = scroll.sample.position;
        let band = self.strip(at, 0, |origin| {
            if (origin - position - dy).abs() > 0.5 { return None; }
            Motion::hold(held.0, position)
        })?;
        self.release(band)?;
        self.scroll.as_mut()?.held = Some(held);
        self.refilled();
        Some(())
    }

    pub(in crate::desktop) fn indicator_offset(&self) -> Option<f64> {
        if let Some(scroll) = &self.scroll { return Some(scroll.sample.position); }
        self.indicator()?.scroll_offset()
    }

    #[cfg(feature = "desktop")]
    pub(in crate::desktop) fn page_handles(&self) -> Vec<u64> {
        let Some(frame) = &self.frame else { return Vec::new() };
        let mut handles = Vec::new();
        for page in &frame.pages {
            if !handles.contains(&page.handle) { handles.push(page.handle); }
            for &(_, _, child, _) in &page.children {
                if !handles.contains(&child) { handles.push(child); }
            }
        }
        handles
    }

    pub(in crate::desktop) fn bounce_strip(&self, generation: u64, offset: f64, limit: f64, motion: Motion) -> Option<(Point<Pixels>, ScrollBand)> {
        let frame = self.frame.as_ref()?;
        let list = frame.lists.iter().rev().find(|list| {
            (list.scroll[0] - offset).abs() <= 1. && (list.scroll[1] - limit).abs() <= 1.
        })?;
        let at = list.viewport.center();
        let origin = list.scroll[0];
        let end = self.indicator().filter(|bar| bar.items.start == list.items.end)
            .map_or(list.items.end, |bar| bar.items.start);
        let mut band = self.rows(at, generation, end, origin, |_| Some(motion))?;
        let span = f64::from(f32::from(band.viewport.size.height)).max(1.);
        let start = if *band.prepared.start() <= 0.5 { -span } else { *band.prepared.start() };
        let finish = if *band.prepared.end() >= limit - 0.5 { limit + span } else { *band.prepared.end() };
        band.prepared = start..=finish;
        band.prepared.contains(&band.motion.target()).then_some((at, band))
    }

    pub(in crate::desktop) fn strip(&self, at: Point<Pixels>, generation: u64, launch: impl FnOnce(f64) -> Option<Motion>) -> Option<ScrollBand> {
        if let Some(scroll) = &self.scroll {
            let old = &scroll.band;
            if !old.viewport.contains(&at) || self.scroll_at(at).is_none() { return None; }
            return Some(ScrollBand {
                generation, items: old.items.clone(), viewport: old.viewport, prepared: old.prepared.clone(),
                origin: old.origin, motion: launch(scroll.sample.position)?,
            });
        }
        let (end, [origin, _]) = self.resting_at(at)?;
        self.rows(at, generation, end, origin, launch)
    }

    fn list_at(&self, at: Point<Pixels>) -> Option<&List> {
        self.frame.as_ref()?.lists.iter().filter(|list| list.viewport.contains(&at)).max_by_key(|list| list.items.start)
    }

    pub(in crate::desktop) fn scroll_at(&self, at: Point<Pixels>) -> Option<[f64; 2]> {
        if let Some(scroll) = &self.scroll {
            return Some([scroll.sample.position, self.limit(scroll)?]);
        }
        Some(self.resting_at(at)?.1)
    }

    fn resting_at(&self, at: Point<Pixels>) -> Option<(usize, [f64; 2])> {
        let bar = self.indicator().and_then(|part| Some((part.items.start, [part.scroll_offset()?, part.scroll_limit()?])));
        let Some(list) = self.list_at(at) else { return bar };
        let own = (list.items.end, list.scroll);
        bar.filter(|bar| bar.0 == own.0 || bar.1 == own.1).or(Some(own))
    }

    fn limit(&self, scroll: &Scroll) -> Option<f64> {
        if let Some(thumb) = &scroll.thumb { return thumb.scroll_limit(); }
        self.frame.as_ref()?.lists.iter().find(|list| list.items.end == scroll.band.items.end).map(|list| list.scroll[1])
    }

    pub(in crate::desktop) fn goes_on(&self, at: Point<Pixels>) -> bool {
        self.scroll_limit().is_some()
            || self.scroll.as_ref().is_none_or(|scroll| scroll.is_refilled) && self.scroll_at(at).is_some()
    }

    pub(in crate::desktop) fn refilled(&mut self) {
        if let Some(scroll) = &mut self.scroll { scroll.is_refilled = true; }
    }

    pub(in crate::desktop) fn takes_wheel(&self, at: Point<Pixels>, position: f64, dy: f64) -> bool {
        let end = self.resting_at(at).map(|(end, _)| end);
        if self.scroll.is_some() || self.indicator().is_some_and(|bar| Some(bar.items.start) == end) { return true; }
        #[cfg(feature = "desktop")]
        return self.target(at).and_then(|(page, point, ..)| loom_bridge::window_scroll(page, point, dy))
            .is_some_and(|(offset, _)| offset == position);
        #[cfg(not(feature = "desktop"))]
        { let _ = (position, dy); false }
    }


    #[cfg(feature = "desktop")]
    pub(in crate::desktop) fn start_wheel(&self, at: Point<Pixels>, time: f64, dy: f64) -> Option<ScrollBand> {
        if self.parts.iter().any(|part| !part.is_loop()) || self.scroll.is_some() { return None; }
        let end = self.items().iter().rposition(|item| matches!(item.shape, Shape::Row(..)) && item.clip.contains(&at))?;
        let (handle, point, _, false) = self.target(at)? else { return None };
        let (offset, frame) = loom_bridge::window_scroll(handle, point, dy)?;
        let viewport = super::rect(f32::from(at.x) + (frame.x - point.x) as f32, f32::from(at.y) + (frame.y - point.y) as f32,
            frame.width as f32, frame.height as f32);
        if viewport != self.items()[end].clip { return None; }
        self.rows(at, 0, end + 1, offset, |y| Motion::hold(time, y - dy))
    }

    fn rows(&self, at: Point<Pixels>, generation: u64, end: usize, origin: f64, launch: impl FnOnce(f64) -> Option<Motion>) -> Option<ScrollBand> {
        if let Some(strip) = self.frame.as_ref()?.strip.as_ref().filter(|s| s.items.end == end && s.viewport.contains(&at)) {
            let prepared = (origin - strip.above).max(0.)..=origin + strip.below;
            return Some(ScrollBand {
                generation, items: strip.items.clone(), viewport: strip.viewport, prepared, origin, motion: launch(origin)?,
            });
        }
        let items = self.items().get(..end)?;
        let viewport = items.last()?.clip;
        if !viewport.contains(&at) { return None; }
        let mut span = None::<Bounds<Pixels>>;
        let mut first = end;
        for item in items.iter().rev() {
            let Shape::Row(row, by) = &item.shape else { break };
            if item.clip != viewport { break; }
            let Some(area) = row.extent(*by, viewport) else { break };
            if span.is_some_and(|next| (f32::from(next.top()) - f32::from(area.bottom())).abs() > 1. / 1024.) { break; }
            span = Some(span.map_or(area, |next| next.union(&area)));
            first -= 1;
        }
        let all = span?;
        if !viewport.is_contained_within(&all) || end - first < 2 { return None; }
        let above = f64::from(f32::from(viewport.top() - all.top()));
        let below = f64::from(f32::from(all.bottom() - viewport.bottom()));
        let prepared = (origin - above).max(0.)..=origin + below;
        Some(ScrollBand { generation, items: first..end, viewport, prepared, origin, motion: launch(origin)? })
    }

    pub(in crate::desktop) fn release(&mut self, band: ScrollBand) -> Option<()> {
        if !band.prepared.contains(&band.motion.target()) { return None; }
        self.carry(band, self.time)
    }

    pub(in crate::desktop) fn stop(&mut self, generation: u64, time: f64) -> Option<Sample> {
        let scroll = self.scroll.as_mut().filter(|s| s.band.generation == generation)?;
        scroll.sample.velocity = 0.;
        scroll.sample.finished = true;
        scroll.held = Some((time, 0.));
        Some(scroll.sample)
    }

    pub(in crate::desktop) fn refill_travel(&self, generation: u64, time: f64, interval: f64) -> Option<f64> {
        let scroll = self.scroll.as_ref().filter(|s| s.band.generation == generation && s.held.is_none())?;
        let motion = scroll.band.motion;
        Some(motion.sample(time + 3. * interval).position - motion.sample(time).position)
    }

    pub(in crate::desktop) fn refill_at(&self, generation: u64, interval: f64, ahead: bool) -> Option<f64> {
        let scroll = self.scroll.as_ref().filter(|s| s.band.generation == generation)?;
        let band = &scroll.band;
        let (time, sample) = if ahead {
            if scroll.held.is_some() { return None; }
            let time = self.time + interval;
            let sample = band.motion.sample(time);
            if !band.prepared.contains(&sample.position) { return None; }
            (time, sample)
        } else {
            (self.time, scroll.sample)
        };
        let y = sample.position;
        let stride = if let Some((_, stride)) = scroll.held {
            if stride == 0. { return None; }
            stride * 2.
        } else {
            if sample.finished || band.prepared.contains(&band.motion.target()) || y == band.origin { return None; }
            sample.velocity * interval * 2.
        };
        if scroll.thumb.is_none() && !scroll.is_refilled { return Some(time); }
        let left = if stride > 0. {
            let end = *band.prepared.end();
            if end >= self.limit(scroll)? { return None; }
            end - y
        } else {
            let start = *band.prepared.start();
            if start <= 0. { return None; }
            y - start
        };
        (left <= stride.abs().max(64.)).then_some(time)
    }

    pub(in crate::desktop) fn scroll_limit(&self) -> Option<f64> {
        if let Some(scroll) = &self.scroll { return scroll.thumb.as_ref()?.scroll_limit(); }
        self.indicator()?.scroll_limit()
    }

    fn reads_moving_pixels(&self, band: &ScrollBand) -> bool {
        let Some(frame) = &self.frame else { return false };
        if frame.software_reads.is_empty() { return false; }
        // Software readbacks are pictures of the pixels below them at staging time.
        // A retained shift does not sample that background again. The prepared
        // extent also includes pictures that can enter the viewport during a drag.
        let above = (band.origin - band.prepared.start()).max(0.);
        let below = (band.prepared.end() - band.origin).max(0.);
        let (top, bottom) = (
            f64::from(f32::from(band.viewport.top())) - above,
            f64::from(f32::from(band.viewport.bottom())) + below,
        );
        frame.software_reads.iter().any(|read| {
            read.area.left() < band.viewport.right()
                && read.area.right() > band.viewport.left()
                && f64::from(f32::from(read.area.top())) < bottom
                && f64::from(f32::from(read.area.bottom())) > top
                && !read.before(self.items(), band.items.start)
        })
    }

    pub(in crate::desktop) fn carry(&mut self, band: ScrollBand, time: f64) -> Option<()> {
        let items = self.items().get(band.items.clone())?;
        if items.is_empty() || band.viewport.is_empty() || band.items.start < self.hidden()
            || !self.arcs().is_empty() || !self.cycles_in(&band.items).is_empty()
            || !band.prepared.contains(&band.origin)
            || !band.origin.is_finite() || !items.iter().all(moves)
            || !self.parts.iter().all(|part| part.can_move_in(&band.items))
            || self.items().get(band.items.end).is_some_and(|item| matches!(&item.shape, Shape::Pattern(pattern) if pattern.ground.is_some()))
            || self.reads_moving_pixels(&band)
        {
            return None;
        }
        let sample = band.motion.sample(time);
        if !band.prepared.contains(&sample.position) { return None; }
        let thumb = if let Some(old) = &self.scroll {
            if old.band.items != band.items || old.band.origin != band.origin { return None; }
            old.thumb.clone()
        } else if let Some(i) = self.parts.iter().position(|p| p.items.start == band.items.end && p.scroll_offset().is_some()) {
            let thumb = self.parts[i].thumb(band.items.end, band.origin)?;
            self.parts.edit().remove(i);
            Some(Arc::new(thumb))
        } else {
            None
        };
        let panels = self.items().iter().enumerate().skip(band.items.end)
            .filter(|(_, item)| matches!(&item.shape, Shape::Glass(_)))
            .take(MAX_PANELS).map(|(item, _)| Panel::new(item)).collect();
        let tail = self.frame.as_ref().and_then(|f| f.strip.as_ref()).filter(|s| s.items == band.items)
            .and_then(|s| s.pins.last()).map_or(band.items.end + usize::from(thumb.is_some()), |(range, ..)| range.end);
        let layer = match &self.scroll {
            Some(old) if old.band.viewport == band.viewport && old.band.prepared == band.prepared => old.layer.clone(),
            _ if tail == band.items.end + 1 => thumb.as_ref().and_then(|_| self.list_layer(&band)).map(Rc::new),
            _ => None,
        };
        let is_list = thumb.is_some()
            || self.frame.as_ref().is_some_and(|frame| frame.lists.iter().any(|list| list.items.end == band.items.end));
        let is_refilled = self.scroll.as_ref().is_some_and(|old| old.is_refilled);
        let content = Rc::new(ScrollContent { band, thumb, panels, tail, is_list, layer });
        self.scroll = Some(Scroll { content, sample, held: None, is_refilled });
        Some(())
    }

    pub(in crate::desktop) fn scroll_sample(&self, generation: u64) -> Option<Sample> {
        self.scroll.as_ref().filter(|scroll| scroll.band.generation == generation).map(|scroll| scroll.sample)
    }

    pub(in crate::desktop) fn covers_scroll(&self, generation: u64, position: f64) -> bool {
        self.scroll.as_ref().is_some_and(|s| s.band.generation == generation && s.band.prepared.contains(&position))
    }

    pub(super) fn scroll_alike(&self, other: &Self) -> bool {
        match (&self.scroll, &other.scroll) {
            (Some(a), Some(b)) => Rc::ptr_eq(&a.content, &b.content) && a.sample == b.sample && (a.thumb.is_none() || self.time == other.time),
            (None, None) => true,
            _ => false,
        }
    }

    pub(super) fn scrolling(&self) -> bool {
        self.scroll.as_ref().is_some_and(|scroll| !scroll.sample.finished)
    }

    pub(super) fn next_thumb(&self) -> Option<f64> {
        let scroll = self.scroll.as_ref().filter(|scroll| scroll.sample.finished)?;
        let (_, wait) = scroll.thumb.as_ref()?.following(scroll.sample.position, scroll.elapsed(self.time));
        wait.is_finite().then_some(self.time + wait)
    }

    pub(super) fn rows_cover_background(&self, start: usize, scale: f32) -> bool {
        let items = self.items();
        let Some(base) = items.get(start) else { return false };
        let Shape::Quad(bounds, ..) = base.shape else { return false };
        let area = base.clip;
        if area != bounds || area.is_empty() || !super::layer::is_on_grid(&area, scale)
            || !self.cycles_in(&(start..items.len())).is_empty()
        {
            return false;
        }
        let first = start + 1;
        let pixel = |v: Pixels| (f32::from(v) * scale).round();
        let (mut top, mut bottom) = (pixel(area.top()), pixel(area.bottom()));
        let mut end = self.parts.first().map_or(items.len(), |part| part.items.start);
        let mut clips = &[][..];
        if let Some(scroll) = &self.scroll {
            let band = &scroll.band;
            if scroll.thumb.is_none() || band.items.start != first || band.viewport != area { return false; }
            let offset = |v: f64| (v * f64::from(scale)).round();
            top += (offset(*band.prepared.start()) - offset(band.origin)) as f32;
            bottom += (offset(*band.prepared.end()) - offset(band.origin)) as f32;
            end = end.min(band.items.end);
            if let Some(strip) = self.frame.as_ref().and_then(|frame| frame.strip.as_ref()).filter(|strip| strip.items == band.items) {
                clips = &strip.clips;
            }
        }
        if first >= end || !(top < bottom && top >= -MAX_ROW_PIXELS && bottom <= MAX_ROW_PIXELS) { return false; }
        let mut clips = clips.iter().peekable();
        for (i, item) in items[first..end].iter().enumerate() {
            let clip = clips.next_if(|(at, _)| *at == i);
            if matches!(item.shape, Shape::Image(_)) { continue; }
            let Shape::Row(row, by) = &item.shape else { break };
            if item.clip != area { break; }
            let Some(rect) = row.opaque_band(*by, area, scale) else { break };
            let (mut from, mut to) = (pixel(rect.top()), pixel(rect.bottom()));
            if let Some((_, clip)) = clip {
                if !super::layer::is_on_grid(clip, scale) { break; }
                from = from.max(pixel(clip.top()));
                to = to.min(pixel(clip.bottom()));
            }
            if from > top { break; }
            top = top.max(to);
            if top >= bottom { return true; }
        }
        false
    }

    pub(super) fn paint_scroll(&self, scroll: &Scroll, range: Range<usize>, letters: &mut text::Letters, window: &mut Window, cx: &mut App) {
        let scale = f64::from(window.scale_factor());
        let by = scroll.translation(window.scale_factor());
        if let Some(layer) = &scroll.layer && crate::desktop::window::SYSTEM_LAYERS.get()
            && range == scroll.range() && self.frame.as_ref().is_some_and(|frame| frame.scale == window.scale_factor()) {
            return self.paint_layer_plan(scroll, layer, by, letters, window, cx);
        }
        let mut start = range.start;
        let mut parts = self.parts_in(&range).peekable();
        let mut paint = |moving: Range<usize>, by| {
            if moving.is_empty() { return; }
            let mut first = moving.start;
            while let Some((items, shown)) = parts.next_if(|(items, _)| items.end <= moving.end) {
                self.paint_shifted(scroll, first..items.start, by, scroll.band.viewport, letters, window, cx);
                shown.paint_shifted(scroll, 0..shown.items().len(), by, scroll.band.viewport, letters, window, cx);
                first = items.end;
            }
            self.paint_shifted(scroll, first..moving.end, by, scroll.band.viewport, letters, window, cx);
        };
        let tail = range.end;
        let end = tail.min(scroll.band.items.end + usize::from(scroll.thumb.is_some()));
        paint(start..end, by);
        if end >= tail { return; }
        start = start.max(end);
        if let Some(strip) = self.frame.as_ref().and_then(|f| f.strip.as_ref()) {
            for (indices, pin, y) in &strip.pins {
                if indices.start >= tail { break; }
                if indices.end <= start { continue; }
                if start < indices.start { paint(start..indices.start, Default::default()); }
                let dy = pin.shift(scroll.sample.position, scale) - y;
                let end = indices.end.min(tail);
                paint(start.max(indices.start)..end, point(px(0.), px(dy as f32)));
                start = end;
            }
        }
        self.paint_parts(start..tail, letters, window, cx);
    }

    pub(super) fn paint_shifted(&self, scroll: &Scroll, range: Range<usize>, by: Point<Pixels>, viewport: Bounds<Pixels>, letters: &mut text::Letters, window: &mut Window, cx: &mut App) {
        if range.is_empty() { return; }
        let thumb = scroll.band.items.end;
        let knob = (self.scroll.is_some() && scroll.thumb.is_some() && range.contains(&thumb)).then(|| scroll.knob(self.time));
        let strip = self.frame.as_ref().and_then(|frame| frame.strip.as_ref())
            .filter(|strip| strip.items == scroll.band.items);
        let mut clips = strip
            .map(|strip| {
                let start = range.start.saturating_sub(strip.items.start);
                let first = if start == 0 { 0 } else { strip.clips.partition_point(|(i, _)| *i < start) };
                &strip.clips[first..]
            }).unwrap_or_default().iter().peekable();
        let mut last = None;
        let mut painted = 0;
        let mut next = range.start;
        let mut record_to = if self.scroll.is_some() && scroll.thumb.is_some() { thumb.min(range.end) } else { 0 };
        let recorded = |i: usize| matches!(self.items()[i].shape, Shape::Row(..) | Shape::Text(..));
        while next < range.end {
            let index = next;
            next += 1;
            if index < record_to && recorded(index) {
                while next < record_to && recorded(next) {
                    next += 1;
                }
                let band = &scroll.band;
                let mut extent = viewport;
                let (above, below) = if let Some(strip) = strip {
                    (px(strip.above.ceil() as f32 + 1.), px(strip.below.ceil() as f32 + 1.))
                } else {
                    (px((band.origin - *band.prepared.start()).ceil() as f32 + 1.), px((*band.prepared.end() - band.origin).ceil() as f32 + 1.))
                };
                extent.origin.y -= above;
                extent.size.height += above + below;
                if window.paint_scroll_band(viewport, extent, by.y, |window| {
                    for i in index..next {
                        let item = &self.items()[i];
                        let clip = clips.next_if(|(offset, _)| band.items.start + offset == i).map_or(item.clip, |(_, clip)| *clip);
                        let mask = (clip != viewport).then_some(ContentMask { bounds: clip });
                        painted += item.drawings();
                        window.with_content_mask(mask, |window| {
                            item.shape.paint_at(Point::default(), self.stops(), window, cx, &mut last, letters);
                        });
                    }
                }) {
                    while clips.next_if(|(offset, _)| band.items.start + offset < next).is_some() {}
                    continue;
                }
                record_to = 0;
            }
            while next < record_to && !recorded(next) {
                next += 1;
            }
            if next >= record_to { next = range.end; }
            let mut shifted = (index..next).filter_map(|index| {
                let (item, by) = match &knob {
                    Some(item) if index == thumb => (item.as_ref()?, Point::default()),
                    _ => (&self.items()[index], by),
                };
                let clip = clips.next_if(|(i, _)| scroll.band.items.start + i == index).map_or(item.clip, |(_, clip)| *clip);
                let bounds = if clip == scroll.band.viewport { viewport } else { (clip + by).intersect(&viewport) };
                (!bounds.is_empty()).then_some((index, item, by, bounds))
            }).peekable();
            let outer = window.content_mask().bounds;
            while let Some(first) = shifted.next() {
                let bounds = first.3;
                let mask = (bounds != outer || bounds.origin != Point::default()).then_some(ContentMask { bounds });
                window.with_content_mask(mask, |window| {
                    let mut current = Some(first);
                    while let Some((index, item, by, _)) = current {
                        current = shifted.next_if(|entry| entry.3 == bounds);
                        painted += item.drawings();
                        if let Shape::Group(group, _) = item.shape {
                            if matches!(group, super::Group::Keep { clears: true })
                                && let Some((_, quad, offset, _)) = current
                                && let Some((area, radius)) = quad.round_mask(offset, bounds, window)
                                && shifted.next_if(|(_, mask, _, clip)| *clip == bounds && matches!(mask.shape, Shape::Group(super::Group::Mask, _))).is_some()
                            {
                                super::group::round(bounds, area, radius, window);
                                current = shifted.next_if(|entry| entry.3 == bounds);
                            } else {
                                group.paint(bounds, window);
                            }
                            continue;
                        }
                        let mut paint = |window: &mut Window| {
                            if let Shape::Image(draw) = &item.shape
                                && strip.is_some_and(|strip| strip.viewport_images.binary_search(&(index - strip.items.start)).is_ok())
                            {
                                draw.paint_shifted(by, Point::default(), window);
                            } else {
                                item.shape.paint_at(by, self.stops(), window, cx, &mut last, letters);
                            }
                        };
                        match item.curve {
                            CornerCurve::Circular => paint(window),
                            curve => window.with_corner_curve(curve, paint),
                        }
                    }
                });
            }
        }
        PAINTED.set(PAINTED.get() + painted);
    }
}

#[test]
fn a_held_strip_shares_its_content_but_not_its_position() {
    use super::{begin, end, loom_quad, rect};

    let _guard = crate::desktop::media::tests::exclusive();
    let viewport = rect(0., 0., 100., 60.);
    begin(viewport, 1.);
    loom_quad(0., 10., 40., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
    let mut scene = end();
    let time = scene.time;
    let motion = Motion::hold(time, 0.).unwrap();
    let band = || ScrollBand { generation: 1, items: 0..1, viewport, prepared: 0. ..=20., origin: 0., motion };
    scene.hold(band(), time).unwrap();
    let mut next = scene.clone();
    assert!(scene.scroll_alike(&next));
    next.shift_by(point(px(5.), px(5.)), time + 0.1, -10.).unwrap();
    next.refilled();
    assert!(scene.shares_strip(&next));
    assert!(!scene.scroll_alike(&next));
    assert_eq!(scene.indicator_offset(), Some(0.));
    assert_eq!(next.indicator_offset(), Some(10.));
    assert!(!scene.scroll.as_ref().unwrap().is_refilled);
    next.release(band()).unwrap();
    assert_eq!(next.indicator_offset(), Some(0.));
    assert!(!scene.shares_strip(&next));
}
