use super::*;
use loom_animation_clock::{Subscriber, clamped_requested_fps};
use std::collections::BTreeMap;

const PRECISION: f64 = 1e-6;
const WALL_PRECISION: f64 = 1e-5;
const WALL_JUMP: f64 = 1e-3;
const SHORTEST_MS: f64 = 33.0;
const LONGEST: f64 = 9_000_000_000.0;
const LONGEST_FRAME: f64 = 0.25;

#[derive(Clone, Copy)]
enum Beat {
    Tick { count: i64, cap: i64 },
    Now { next: f64 },
    Frame { elapsed: f64, exact: bool, pace: Option<Subscriber> },
}

#[derive(Clone, Copy)]
struct Clock {
    beat: Beat,
    restart: u64,
    interval: f64,
    due: f64,
}

#[derive(Clone, Default)]
pub(super) struct Clocks {
    ahead: Option<f64>,
    entries: BTreeMap<usize, Clock>,
    held: bool,
    tick_open: Option<bool>,
}

pub(super) fn is_clock(name: &str) -> bool {
    matches!(name, "time.tick" | "time.now" | "time.frame")
}

fn aligned(interval: f64, wall: f64) -> (f64, f64) {
    let next = wall - wall % interval + interval;
    if next - wall > WALL_PRECISION { (wall, next) } else { (next, next + interval) }
}

fn system_wall() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

impl Clocks {
    fn wall(&self, now: f64) -> f64 {
        self.ahead.map_or_else(system_wall, |ahead| now + ahead)
    }

    pub(super) fn set_wall(&mut self, now: f64, wall: f64) {
        let ahead = wall - now;
        let jumped = self.ahead.is_some_and(|old| (old - ahead).abs() > WALL_JUMP);
        self.ahead = Some(ahead);
        if !jumped {
            return;
        }
        for clock in self.entries.values_mut() {
            if let Beat::Now { next } = clock.beat
                && clock.due.is_finite()
            {
                let rest = next - wall;
                clock.due = if rest > 0.0 && rest <= clock.interval { now + rest } else { now };
            }
        }
    }

    fn wall_observation(&self) -> Option<bool> {
        let mut active = self.entries.values()
            .filter(|clock| matches!(clock.beat, Beat::Now { .. }))
            .map(|clock| clock.due.is_finite());
        Some(active.next()? || active.any(|running| running))
    }

    pub(super) fn strike(&mut self, now: f64) {
        for clock in self.entries.values_mut() {
            if let Beat::Now { next } = &mut clock.beat
                && clock.due.is_finite()
            {
                (*next, clock.due) = (f64::NEG_INFINITY, now);
            }
        }
    }

    pub(super) fn suspend(&mut self) {
        for clock in self.entries.values_mut() {
            clock.due = f64::INFINITY;
            if let Beat::Frame { pace, .. } = &mut clock.beat {
                *pace = None;
            }
        }
    }

    pub(super) fn forget(&mut self) {
        self.entries.clear();
    }

    pub(super) fn release(&mut self, index: usize) {
        self.entries.remove(&index);
    }

    pub(super) fn next(&self) -> Option<(usize, f64)> {
        self.entries
            .iter()
            .filter(|(_, clock)| clock.due.is_finite())
            .min_by(|a, b| a.1.due.total_cmp(&b.1.due))
            .map(|(&index, clock)| (index, clock.due - PRECISION))
    }

    fn start(
        &mut self,
        index: usize,
        name: &str,
        values: Values<'_>,
        args: &[Value],
        shown: Value,
        now: f64,
        untrusted: bool,
    ) -> Result<Option<Input<'static>>> {
        let truthy = |at: usize| args.get(at).map(|&value| crate::display::timing::truthy(values, value));
        let restart = match name {
            "time.tick" => 2,
            _ => 1,
        };
        let restart = crate::layout::page::fingerprint(values, args.get(restart).copied().unwrap_or(Value::Null))?;
        let resumed = self.entries.get(&index).is_some_and(|clock| clock.restart == restart);
        let ms = args.first().and_then(|&ms| values.double(ms)).filter(|ms| ms.is_finite()).unwrap_or(1000.0);
        let interval = (ms.max(SHORTEST_MS) / 1000.0).min(LONGEST);
        let (beat, due, first) = match name {
            "time.tick" => {
                let limit = args.get(1).and_then(|&limit| values.integer(limit)).unwrap_or(0);
                let count = if resumed { values.integer(shown).unwrap_or(0).max(0) } else { 0 };
                let cap = if limit > 0 { limit } else { i64::MAX };
                let runs = truthy(3).unwrap_or(true) && count < cap;
                (Beat::Tick { count, cap }, if runs { now + interval } else { f64::INFINITY }, Input::Int(0))
            }
            "time.now" => {
                let (wall, next) = aligned(interval, self.wall(now));
                let due = if truthy(1).unwrap_or(true) { now + (next - wall) } else { f64::INFINITY };
                (Beat::Now { next }, due, Input::Double(wall))
            }
            _ => {
                let elapsed = if resumed { values.double(shown).filter(|ms| ms.is_finite()).unwrap_or(0.0).max(0.0) } else { 0.0 };
                let rate = args.first().and_then(|&rate| values.double(rate)).unwrap_or(0.0);
                let pace = truthy(2).unwrap_or(true).then(|| Subscriber::new(index, clamped_requested_fps(rate, untrusted), false, None));
                (Beat::Frame { elapsed, exact: truthy(3).unwrap_or(false), pace }, f64::INFINITY, Input::Int(0))
            }
        };
        self.entries.insert(index, Clock { beat, restart, interval, due });
        Ok((!resumed || name == "time.now").then_some(first))
    }

    fn paces(&self) -> impl Iterator<Item = &Subscriber> {
        self.entries.values().filter_map(|clock| match &clock.beat {
            Beat::Frame { pace, .. } => pace.as_ref(),
            _ => None,
        })
    }

    fn frames(&mut self, now: f64) -> Vec<(usize, Input<'static>)> {
        if self.held {
            return Vec::new();
        }
        let waits = self.tick_open == Some(false);
        let entries = self.entries.iter_mut();
        entries
            .filter_map(|(&index, clock)| {
                let Beat::Frame { elapsed, exact, pace: Some(pace) } = &mut clock.beat else {
                    return None;
                };
                if waits && pace.is_started() {
                    return None;
                }
                let step = pace.notify(now).filter(|step| step.dt > 0.0)?.dt;
                *elapsed += step.min(LONGEST_FRAME) * 1000.0;
                Some((index, if *exact { Input::Double(*elapsed) } else { Input::Int(elapsed.round() as i64) }))
            })
            .collect()
    }

    fn beat(&mut self, index: usize, now: f64) -> Option<Input<'static>> {
        let wall = self.wall(now);
        let clock = self.entries.get_mut(&index)?;
        match &mut clock.beat {
            Beat::Tick { count, cap } => {
                *count += 1;
                let missed = ((now - clock.due + PRECISION).max(0.0) / clock.interval).floor();
                clock.due = if count < cap { clock.due + (missed + 1.0) * clock.interval } else { f64::INFINITY };
                Some(Input::Int(*count))
            }
            Beat::Now { next } => {
                let (wall, after) = aligned(clock.interval, wall);
                let rest = *next - wall;
                if rest > WALL_PRECISION && rest <= clock.interval {
                    clock.due = now + rest;
                    return None;
                }
                (*next, clock.due) = (after, now + (after - wall));
                Some(Input::Double(wall))
            }
            Beat::Frame { .. } => None,
        }
    }
}

impl Session<'_> {
    pub fn wall_observation(&self) -> Option<bool> {
        self.frame.clocks.wall_observation()
    }

    pub fn set_wall(&mut self, now: f64, wall: Option<f64>) {
        if let Some(wall) = wall.filter(|wall| wall.is_finite() && now.is_finite()) {
            self.frame.clocks.set_wall(now, wall);
        }
    }

    pub fn set_clock(&mut self, now: f64, wall: Option<f64>) -> Result<()> {
        if !now.is_finite() {
            return Err(Error::InvalidReference);
        }
        self.set_wall(now, wall);
        self.frame.pending.now = now.max(self.frame.pending.now);
        if self.has_document_scope() {
            self.set_scope_clock(self.frame.pending.now);
        }
        Ok(())
    }

    pub(crate) fn advance_frames(&mut self, now: f64) -> Result<()> {
        let steps = self.frame.clocks.frames(now);
        if steps.is_empty() {
            return Ok(());
        }
        let sources = &self.document.sources;
        let events: Vec<_> = steps
            .into_iter()
            .map(|(at, value)| Event::Source { slot: sources[at].slot, generation: self.frame.subscriptions[at].generation, value })
            .collect();
        self.frame.clocks.tick_open = self.frame.clocks.tick_open.map(|_| false);
        self.project(|session| session.step(&events))?;
        self.frame.clocks.frames(now);
        Ok(())
    }

    pub fn follow_frame_ticks(&mut self, follows: bool) {
        let open = self.frame.clocks.tick_open.unwrap_or(true);
        self.frame.clocks.tick_open = follows.then_some(open);
    }

    pub fn frame_tick(&mut self) {
        self.frame.clocks.tick_open = self.frame.clocks.tick_open.map(|_| true);
    }

    pub fn pause_frames(&mut self, seconds: f64) {
        self.frame.clocks.held = seconds == f64::INFINITY;
        for clock in self.frame.clocks.entries.values_mut() {
            if let Beat::Frame { pace: Some(pace), .. } = &mut clock.beat {
                pace.pause(seconds.max(0.0));
            }
        }
    }

    pub fn next_frame(&self, now: f64) -> Option<f64> {
        self.frame.clocks.paces().map(|pace| pace.next_tick(now)).reduce(f64::min)
    }

    pub fn forget_clocks(&mut self) {
        self.frame.clocks.forget();
    }
}

impl Turn<'_, '_> {
    pub(super) fn start_clock(&mut self, index: usize, name: &str, args: &[Value]) -> Result<()> {
        let slot = self.doc.sources.get(index).ok_or(Error::InvalidReference)?.slot;
        let shown = *self.state.slots.get(slot.0 as usize).ok_or(Error::InvalidReference)?;
        let values = Values { constants: &self.doc.constants, arena: &self.state.arena };
        let first = self.state.clocks.start(index, name, values, args, shown, self.state.pending.now, self.trust == Trust::Untrusted)?;
        first.map_or(Ok(()), |value| self.deliver(slot, value))
    }

    pub(super) fn fire_clock(&mut self, index: usize) -> Result<()> {
        let slot = self.doc.sources.get(index).ok_or(Error::InvalidReference)?.slot;
        let value = self.state.clocks.beat(index, self.state.pending.now);
        value.map_or(Ok(()), |value| self.deliver(slot, value))
    }
}
