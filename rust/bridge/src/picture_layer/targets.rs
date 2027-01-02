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

pub(crate) fn open(target: &mut Target, frame: Rect, scale: f64) -> Option<Canvas> {
    target.discard = 0;
    target.reuse = 0;
    target.accepted = false;
    match target.action {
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
