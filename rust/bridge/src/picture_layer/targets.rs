use super::{Canvas, Rect};
use loom_render::picture_layer::host::Picture;
use crate::{find, keep};
use loom_render::shader_texture::{MAX_BYTES, fits};
use std::collections::VecDeque;
use std::sync::{Mutex, atomic::{AtomicUsize, Ordering::Relaxed}};

const ACQUIRE: u32 = 1;
const RETURN: u32 = 2;
const CANCEL: u32 = 3;
const DRAIN: u32 = 4;
const RESERVE: u32 = 5;
const MIPMAP: u32 = 6;
const USAGE: u32 = 7;
const PLACE: u32 = 8;
const RENDERER: u32 = 9;
const RETIRE: u32 = 10;
const RELEASE: u32 = 11;
const NATIVE: u32 = 12;
const MASK: u32 = 13;
const DOCUMENT: u32 = 14;
const HEADLESS: u32 = 15;
const WINDOW: u32 = 16;
const BITMAP: u32 = 17;
const HEADLESS_KEY: &str = "LOOM_HEADLESS";

#[repr(C)]
pub(crate) struct Target {
    pool: u64,
    limit: usize,
    idle_limit: usize,
    width: usize,
    height: usize,
    bytes: usize,
    created: usize,
    discard: usize,
    reuse: usize,
    action: u32,
    accepted: bool,
    nearest: bool,
    picture: Picture,
    device: usize,
    renderer_device: usize,
    generation: usize,
    ticket: usize,
    idle: f64,
    content_height: f64,
    rate: u32,
    bits_per_component: isize,
    sharing_stride: bool,
}

static USED: AtomicUsize = AtomicUsize::new(0);

struct Reservation(usize);

impl Drop for Reservation {
    fn drop(&mut self) {
        USED.fetch_sub(self.0, Relaxed);
    }
}

#[derive(Default)]
struct Pool {
    idle: VecDeque<[usize; 2]>,
    idle_bytes: usize,
    bytes: usize,
    created: usize,
}

impl Pool {
    fn trim(&mut self, limit: usize) -> usize {
        let before = self.idle.len();
        while self.idle_bytes > limit {
            let Some([w, h]) = self.idle.pop_front() else { break };
            let cost = w * h * 4;
            self.idle_bytes -= cost;
            self.bytes -= cost;
        }
        before - self.idle.len()
    }

    fn apply(&mut self, target: &mut Target) -> Option<()> {
        if target.action == DRAIN {
            target.discard = self.trim(0);
            return Some(());
        }
        let size = [target.width, target.height];
        if !size.iter().all(|side| (1..=8192).contains(side)) {
            return None;
        }
        let cost = target.width * target.height * 4;
        match target.action {
            ACQUIRE => {
                if let Some(index) = self.idle.iter().position(|&item| item == size) {
                    self.idle.remove(index);
                    self.idle_bytes -= cost;
                    target.reuse = index + 1;
                } else {
                    let active = self.bytes - self.idle_bytes;
                    target.discard = self.trim(target.limit.saturating_sub(active).saturating_sub(cost));
                    if cost > target.limit.checked_sub(self.bytes)? {
                        return None;
                    }
                    self.bytes += cost;
                    self.created += 1;
                }
            }
            RETURN if cost <= self.bytes - self.idle_bytes => {
                self.idle.push_back(size);
                self.idle_bytes += cost;
                target.discard = self.trim(target.idle_limit);
            }
            CANCEL if cost <= self.bytes - self.idle_bytes && self.created != 0 => {
                self.bytes -= cost;
                self.created -= 1;
            }
            _ => return None,
        }
        Some(())
    }
}

fn headless(target: &mut Target, enabled: Option<&str>) -> Canvas {
    target.accepted = enabled == Some("1");
    target.rate = 60;
    Canvas {
        frame: Rect { width: 1080., height: 800., ..Rect::default() },
        scale: 2.,
        ..Canvas::default()
    }
}

fn bitmap(frame: Rect, scale: f64, action: u32) -> Option<Canvas> {
    let side = |points: f64| {
        let pixels = points * scale;
        if points < 1. || action == DOCUMENT && pixels > 8192. {
            return None;
        }
        let rounded = if action == MASK { pixels.ceil() } else { pixels.floor() };
        (rounded >= 1. && rounded < -(isize::MIN as f64)).then_some(rounded as usize)
    };
    Some(Canvas { width: side(frame.width)?, height: side(frame.height)?, scale, ..Canvas::default() })
}

pub(crate) fn open(target: &mut Target, frame: Rect, scale: f64) -> Option<Canvas> {
    target.discard = 0;
    target.reuse = 0;
    target.accepted = false;
    match target.action {
        RENDERER => {
            if target.device == 0 { return None; }
            if target.renderer_device == target.device {
                target.reuse = 1;
            } else {
                target.renderer_device = target.device;
                target.created += 1;
            }
        }
        RETIRE => {
            target.generation = target.generation.wrapping_add(1);
            target.idle = 2.;
        }
        RELEASE => {
            target.accepted = target.ticket == target.generation;
            if target.accepted { target.renderer_device = 0; }
        }
        BITMAP => {
            let surface = loom_render::picture::Surface::plan(target.width, target.height, target.bits_per_component, target.sharing_stride)?;
            target.bytes = surface.stride;
            target.reuse = usize::from(surface.reuses);
            target.width = surface.width;
            target.accepted = true;
        }
        NATIVE | MASK | DOCUMENT => return bitmap(frame, scale, target.action),
        HEADLESS => return Some(headless(target, std::env::var(HEADLESS_KEY).ok().as_deref())),
        WINDOW => {
            let side = |points: f64| (points * scale).round() as usize;
            return Some(Canvas {
                width: side(target.picture.width),
                height: side(target.picture.height),
                scale,
                frame: Rect { height: frame.height.max(target.content_height), ..frame },
                ..Canvas::default()
            });
        }
        PLACE => {
            let placed = target.picture.frame(frame.width, frame.height);
            target.nearest = target.picture.nearest(placed, scale) && placed.width * scale != target.picture.width;
            return Some(Canvas { frame: placed.into(), ..Canvas::default() });
        }
        USAGE => target.bytes = USED.load(Relaxed),
        RESERVE | MIPMAP => {
            if !fits(target.width, target.height) { return None; }
            let cost = target.width * target.height * if target.action == MIPMAP { 16 } else { 12 } / 3;
            let answer = keep(|_| 0, || {
                USED.try_update(Relaxed, Relaxed, |used| (used + cost <= MAX_BYTES).then_some(used + cost)).ok()?;
                Some(Reservation(cost))
            });
            return Some(Canvas { answer, ..Canvas::default() });
        }
        ACQUIRE | RETURN | CANCEL | DRAIN => {
            if target.pool == 0 {
                if target.action != ACQUIRE { return None; }
                target.pool = keep(|_| 0, || Some(Mutex::new(Pool::default()))).id;
            }
            let held = find::<Mutex<Pool>>(target.pool)?;
            let mut pool = held.lock().ok()?;
            target.accepted = pool.apply(target).is_some();
            target.bytes = pool.bytes;
            target.created = pool.created;
        }
        _ => return None,
    }
    Some(Canvas::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            pool: 0, limit: 0, idle_limit: 0, width: 0, height: 0, bytes: 0, created: 0,
            discard: 0, reuse: 0, action: 0, accepted: false, nearest: false,
            picture: Picture {
                width: 0., height: 0., scale: 0., gravity: 0,
                minify_nearest: false, magnify_nearest: false,
            },
            device: 0, renderer_device: 0, generation: 0, ticket: 0, idle: 0.,
            content_height: 0., rate: 0, bits_per_component: 8, sharing_stride: false,
        }
    }

    fn apply(t: &mut Target, action: u32) {
        t.action = action;
        open(t, Rect::default(), 1.).unwrap();
    }

    #[test]
    fn texture_pool_reuses_only_the_same_size() {
        let tile = 10 * 10 * 4;
        let mut t = Target { limit: 4 * tile, idle_limit: 4 * tile, width: 10, height: 10, ..target() };
        apply(&mut t, ACQUIRE);
        assert!(t.accepted && t.reuse == 0);
        apply(&mut t, RETURN);
        assert!(t.accepted && t.discard == 0);
        (t.width, t.height) = (20, 5);
        apply(&mut t, ACQUIRE);
        assert!(t.accepted && t.reuse == 0 && t.discard == 0);
        assert_eq!(find::<Mutex<Pool>>(t.pool).unwrap().lock().unwrap().idle.len(), 1);
        (t.width, t.height) = (10, 10);
        apply(&mut t, ACQUIRE);
        assert!(t.accepted && t.reuse == 1);
        assert_eq!((t.created, t.bytes), (2, 2 * tile));
        assert!(crate::free(t.pool));
    }

    #[test]
    fn texture_pool_evicts_oldest_for_new_size_or_idle_limit() {
        let tile = 10 * 10 * 4;
        for (limit, idle, count) in [(3, 3, 3), (8, 2, 4)] {
            let mut t = Target { limit: limit * tile, idle_limit: idle * tile, width: 10, height: 10, ..target() };
            for _ in 0..count {
                apply(&mut t, ACQUIRE);
                assert!(t.accepted && t.reuse == 0);
            }
            if count == limit {
                apply(&mut t, ACQUIRE);
                assert!(!t.accepted);
            }
            for _ in 0..2 {
                apply(&mut t, RETURN);
                assert!(t.accepted && t.discard == 0);
            }
            if count == limit {
                (t.width, t.height) = (20, 5);
                apply(&mut t, ACQUIRE);
                assert_eq!(t.reuse, 0);
            } else {
                apply(&mut t, RETURN);
                assert_eq!(find::<Mutex<Pool>>(t.pool).unwrap().lock().unwrap().idle.len(), 2);
            }
            assert!(t.accepted);
            assert_eq!((t.discard, t.bytes), (1, 3 * tile));
            let remaining = &["a", "b", "c"][t.discard..count - 1];
            (t.width, t.height) = (10, 10);
            apply(&mut t, ACQUIRE);
            assert!(t.accepted);
            assert_eq!(remaining[t.reuse - 1], "b");
            assert!(crate::free(t.pool));
        }
    }

    #[test]
    fn texture_pool_charges_nothing_for_failed_or_rejected_allocations() {
        let mut t = Target { limit: 800, idle_limit: 800, width: 10, height: 10, ..target() };
        apply(&mut t, ACQUIRE);
        assert!(t.accepted && t.reuse == 0);
        apply(&mut t, CANCEL);
        assert!(t.accepted);
        for size in [(0, 4), (4, 8193), (30, 10)] {
            (t.width, t.height) = size;
            apply(&mut t, ACQUIRE);
            assert!(!t.accepted);
        }
        assert_eq!((t.bytes, t.created), (0, 0));
        assert!(crate::free(t.pool));
    }

    #[test]
    fn texture_pool_drain_keeps_bytes_in_use() {
        let tile = 10 * 10 * 4;
        let mut t = Target { limit: 4 * tile, idle_limit: 4 * tile, width: 10, height: 10, ..target() };
        for _ in 0..2 {
            apply(&mut t, ACQUIRE);
            assert!(t.accepted);
        }
        for bytes in [tile, 0] {
            apply(&mut t, RETURN);
            assert!(t.accepted);
            apply(&mut t, DRAIN);
            assert_eq!(t.bytes, bytes);
            assert_eq!(find::<Mutex<Pool>>(t.pool).unwrap().lock().unwrap().idle.len(), 0);
        }
        assert!(crate::free(t.pool));
    }

    #[test]
    fn renderer_reuses_the_same_device_until_cleared_or_switched() {
        let mut t = target();
        assert_eq!(t.created, 0);
        t.device = 1;
        apply(&mut t, RENDERER);
        assert_eq!((t.created, t.reuse), (1, 0));
        apply(&mut t, RENDERER);
        assert_eq!((t.created, t.reuse), (1, 1));
        t.device = 2;
        apply(&mut t, RENDERER);
        assert_eq!((t.created, t.reuse), (2, 0));
        apply(&mut t, RELEASE);
        apply(&mut t, RENDERER);
        assert_eq!((t.created, t.reuse), (3, 0));
    }

    #[test]
    fn only_the_latest_release_gives_back_the_renderer() {
        let mut t = target();
        t.device = 1;
        apply(&mut t, RENDERER);
        apply(&mut t, RETIRE);
        assert_eq!(t.idle, 2.);
        let early = t.generation;
        apply(&mut t, RENDERER);
        assert_eq!(t.reuse, 1);
        apply(&mut t, RETIRE);
        let late = t.generation;
        t.ticket = early;
        apply(&mut t, RELEASE);
        assert!(!t.accepted);
        apply(&mut t, RENDERER);
        assert_eq!(t.reuse, 1);
        t.ticket = late;
        apply(&mut t, RELEASE);
        assert!(t.accepted);
        apply(&mut t, RENDERER);
        assert_eq!((t.created, t.reuse), (2, 0));
    }

    #[test]
    fn headless_defaults_and_window_composition() {
        let mut t = target();
        assert_eq!(HEADLESS_KEY, "LOOM_HEADLESS");
        let defaults = headless(&mut t, Some("1"));
        assert!(t.accepted);
        assert_eq!((defaults.scale, t.rate), (2., 60));
        let frame = defaults.frame;
        assert_eq!([frame.x, frame.y, frame.width, frame.height], [0., 0., 1080., 800.]);
        for value in [None, Some("0")] {
            headless(&mut t, value);
            assert!(!t.accepted);
        }
        t.action = WINDOW;
        t.picture.width = 100.4;
        t.picture.height = 50.6;
        t.content_height = 620.;
        for (height, expected) in [(500., 620.), (700., 700.)] {
            let canvas = open(&mut t, Rect { width: 800., height, ..Rect::default() }, 2.).unwrap();
            assert_eq!((canvas.width, canvas.height), (201, 101));
            let frame = canvas.frame;
            assert_eq!([frame.x, frame.y, frame.width, frame.height], [0., 0., 800., expected]);
        }
    }

    #[test]
    fn bitmap_surface_uses_aligned_rows_only_below_the_pool_limit() {
        let mut t = target();
        t.action = BITMAP;
        t.sharing_stride = true;
        for (bits, width, height, stride, shared) in [
            (8, 193, 22, 832, 208), (8, 401, 19, 1664, 416), (8, 401, 50, 1664, 401),
            (8, 64, 128, 256, 64), (16, 64, 63, 512, 64), (16, 64, 64, 512, 64),
        ] {
            (t.bits_per_component, t.width, t.height) = (bits, width, height);
            open(&mut t, Rect::default(), 1.).unwrap();
            assert!(t.accepted);
            assert_eq!((t.width, t.bytes), (shared, stride));
            assert_eq!(t.reuse, usize::from(stride * height < 32768));
        }
        for (bits, width, height) in [(5, 20, 10), (8, 0, 22), (8, 20, 0), (8, usize::MAX, 1), (16, 1, usize::MAX)] {
            (t.bits_per_component, t.width, t.height) = (bits, width, height);
            assert!(open(&mut t, Rect::default(), 1.).is_none());
            assert_eq!((t.accepted, t.width), (false, width));
        }
    }

    #[test]
    fn snapshot_rounding_and_document_limits() {
        let size = |height, action| bitmap(Rect { width: 4., height, ..Rect::default() }, 2., action).map(|c| c.height);
        assert_eq!(size(4500., NATIVE), Some(9000));
        assert_eq!(size(4096., DOCUMENT), Some(8192));
        assert_eq!(size(4096.1, DOCUMENT), None);
        assert_eq!(size(1.1, MASK), Some(3));
        assert_eq!(size(1.1, NATIVE), Some(2));
        for height in [0.9, f64::NAN, f64::INFINITY, f64::MAX, -(isize::MIN as f64) / 2.] {
            for action in [MASK, NATIVE, DOCUMENT] {
                assert_eq!(size(height, action), None);
            }
        }
    }
}
