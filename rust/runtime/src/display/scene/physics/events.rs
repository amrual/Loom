use super::{BodyType, Simulation, Simulations};
use crate::display::effects::Fields;
use crate::model::{Trust, Value};
use crate::session::{Event, Input, Session};
use crate::values::Result;
use loom_physics_2d::types::ContactEvent;
use std::sync::{Arc, Mutex};

pub(super) const PER_FRAME: usize = 16;
const NAMES: [&str; 16] = [
    "fixedTick",
    "tick",
    "collide",
    "sensor",
    "physicsContactBegin",
    "physicsContactEnd",
    "physicsContactImpulse",
    "physicsSensorEnter",
    "physicsSensorExit",
    "physicsBreak",
    "physicsWake",
    "physicsSleep",
    "settle",
    "arrive",
    "land",
    "jump",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Heard(u16);

impl Heard {
    pub(crate) fn of(document: &crate::document::Document<'_>) -> Self {
        let mut heard = 0;
        for handler in &document.handlers {
            let name = document.constants.string(handler.name);
            if let Some(at) = NAMES.iter().position(|&n| Some(n) == name) {
                heard |= 1 << at;
            }
        }
        Self(heard)
    }

    pub(super) fn has(self, name: &str) -> bool {
        let mut bits = self.0;
        while bits != 0 {
            if NAMES[bits.trailing_zeros() as usize] == name {
                return true;
            }
            bits &= bits - 1;
        }
        false
    }

    pub(super) fn keeps_time(self) -> bool {
        self.0 & 0b11 != 0
    }

    pub(super) fn contacts(self) -> bool {
        self.0 & 0b1_1111_1100 != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Pairs([(u32, u32); PER_FRAME], usize);

impl Pairs {
    pub(super) fn read(f: &Fields<'_>) -> Result<Self> {
        let mut pairs = Self::default();
        let Some(Value::List(range)) = f.find("eventPairs")? else { return Ok(pairs) };
        let bits = |v: Value| f.values.double(v).filter(|n| n.is_finite()).map_or(0, |n| n as u32);
        for &pair in f.values.list(range)?.iter().take(PER_FRAME) {
            if let Value::List(pair) = pair
                && let &[a, b] = f.values.list(pair)?
            {
                pairs.0[pairs.1] = (bits(a), bits(b));
                pairs.1 += 1;
            }
        }
        Ok(pairs)
    }

    pub(super) fn admit(&self, a: u32, b: u32) -> bool {
        self.1 == 0
            || self.0[..self.1]
                .iter()
                .any(|&(x, y)| a & x != 0 && b & y != 0 || a & y != 0 && b & x != 0)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Note {
    name: &'static str,
    ids: Vec<Arc<str>>,
    number: Option<f64>,
}

impl Note {
    pub(super) fn arrival(id: Arc<str>) -> Self {
        Self { name: "arrive", ids: vec![id], number: None }
    }

    pub(super) fn sensor(name: &'static str, sensor: &str, body: Arc<str>) -> Self {
        Self { name, ids: vec![sensor.into(), body], number: None }
    }
}

#[derive(Default)]
struct Frame {
    collisions: Vec<Note>,
    sensors: Vec<Note>,
    notes: Vec<Note>,
}

fn note(list: &mut Vec<Note>, name: &'static str, ids: [Arc<str>; 2], number: Option<f64>) {
    list.push(Note { name, ids: ids.into(), number });
}

impl Simulation {
    pub(super) fn report(&mut self, name: &'static str, ids: impl FnOnce(&Self) -> Vec<Arc<str>>, number: Option<f64>) {
        if self.heard.has(name) && self.notes.len() < PER_FRAME {
            let ids = ids(self);
            self.notes.push(Note { name, ids, number });
        }
    }

    pub(super) fn event_id(&self, body: i32) -> Arc<str> {
        let member = self.members.values().find(|m| m.id == body);
        member.and_then(|m| m.label.clone()).unwrap_or_else(|| "".into())
    }

    fn reports(&self, a: i32, b: i32) -> bool {
        let side = |id| self.members.values().find(|m| m.id == id).map_or(1, |m| m.sides.0);
        self.config.pairs.1 == 0 || self.config.pairs.admit(side(a), side(b))
    }

    fn sensor_ids(&self, e: &ContactEvent) -> [Arc<str>; 2] {
        let (sensor, shape, other) = if self.world.is_sensor(e.shape_a) {
            (e.body_a, e.shape_a, e.body_b)
        } else {
            (e.body_b, e.shape_b, e.body_a)
        };
        let trigger = self.world.shape_user_data(shape) as u32;
        let id = self.maps.iter().find_map(|tiles| {
            let map = tiles.lock().ok()?;
            map.trigger(sensor, trigger).map(Arc::from)
        });
        [id.unwrap_or_else(|| self.event_id(sensor)), self.event_id(other)]
    }

    fn gather(&mut self, frame: &mut Frame) {
        if self.heard.0 == 0 && self.fragile.is_empty() {
            return;
        }
        let handlers = self.heard;
        let heard = |name| handlers.has(name);
        let named = |ids: &[Arc<str>; 2]| ids.iter().any(|id| !id.is_empty());
        if heard("sensor") {
            for e in self.world.sensor_begin_events() {
                if frame.sensors.len() == PER_FRAME { break; }
                let ids = self.sensor_ids(e);
                if named(&ids) {
                    note(&mut frame.sensors, "sensor", ids, None);
                }
            }
        }
        let reported = |e: &&ContactEvent| self.reports(e.body_a, e.body_b);
        let ids = |e: &ContactEvent| [self.event_id(e.body_a), self.event_id(e.body_b)];
        if heard("collide") {
            for e in self.world.contact_begin_events().iter().filter(reported) {
                if frame.collisions.len() == PER_FRAME { break; }
                let ids = ids(e);
                if named(&ids) {
                    note(&mut frame.collisions, "collide", ids, Some((e.speed * self.config.scale).into()));
                }
            }
        }
        let notes = &mut frame.notes;
        if heard("physicsContactEnd") {
            for e in self.world.contact_end_events().iter().filter(reported) {
                note(notes, "physicsContactEnd", ids(e), None);
            }
        }
        for (name, list) in [
            ("physicsSensorEnter", self.world.sensor_begin_events()),
            ("physicsSensorExit", self.world.sensor_end_events()),
        ] {
            for e in list.iter().filter(|_| heard(name)) {
                note(notes, name, self.sensor_ids(e), None);
            }
        }
        if heard("physicsContactBegin") {
            for e in self.world.contact_begin_events().iter().filter(reported) {
                let impulse = self.world.contact_impulse(e.shape_a, e.shape_b);
                note(notes, "physicsContactBegin", ids(e), Some(impulse.into()));
            }
        }
        if heard("physicsContactImpulse") || !self.fragile.is_empty() {
            let mut broken = std::collections::BTreeMap::new();
            self.world.visit_contact_impulses(|a, b, impulse| {
                if heard("physicsContactImpulse") && notes.len() < PER_FRAME && self.reports(a, b) {
                    let ids = [self.event_id(a), self.event_id(b)];
                    note(notes, "physicsContactImpulse", ids, Some(impulse.into()));
                }
                for body in [a, b] {
                    if let Some(&(id, threshold)) = self.fragile.get(&body) && impulse >= threshold {
                        let entry = broken.entry(body).or_insert((id, impulse));
                        entry.1 = entry.1.max(impulse);
                    }
                }
            });
            for (body, (id, impulse)) in broken {
                if self.heard.has("physicsBreak") && notes.len() < PER_FRAME {
                    note(notes, "physicsBreak", [self.event_id(body), "body".into()], Some(impulse.into()));
                }
                if let Some(m) = self.members.get(&id) {
                    self.shattered.insert(id, (m.body.clone(), false));
                    self.remove(id);
                }
            }
        }
        if heard("physicsWake") || heard("physicsSleep") {
            let mut turned: Vec<_> = self
                .members
                .values_mut()
                .filter(|m| m.body.kind != BodyType::Static)
                .filter(|m| self.world.is_awake(m.id) != m.awake)
                .collect();
            turned.sort_unstable_by_key(|m| m.order);
            for m in turned {
                m.awake = !m.awake;
                let name = if m.awake { "physicsWake" } else { "physicsSleep" };
                if self.heard.has(name) {
                    let id = m.label.clone().unwrap_or_else(|| "".into());
                    notes.push(Note { name, ids: vec![id], number: None });
                }
            }
        }
        notes.append(&mut self.notes);
        if heard("land") || heard("jump") {
            for controller in self.controllers.iter() {
                if notes.len() >= PER_FRAME { break; }
                let state = &controller.state;
                if state.landed && heard("land") {
                    notes.push(Note {
                        name: "land",
                        ids: vec![self.event_id(controller.filter.id)],
                        number: Some((state.landing_speed * self.config.scale).round().into()),
                    });
                }
                if state.jumped && heard("jump") {
                    notes.push(Note { name: "jump", ids: vec![self.event_id(controller.filter.id)], number: None });
                }
            }
        }
        notes.truncate(PER_FRAME);
    }

    fn close(&mut self, time: f64, trust: Trust, frame: &mut Frame) {
        let mut own = |name, number| frame.notes.push(Note { name, ids: Vec::new(), number });
        let interval = match trust {
            Trust::App => 1. / 60.,
            Trust::User => 1. / 30.,
            Trust::Untrusted => 1. / 15.,
        };
        let past = (time - self.last_tick).min(0.25);
        if self.heard.has("tick") && past >= interval * 0.999 {
            self.last_tick = time;
            own("tick", Some((past * 1000.).round() / 1000.));
        }
        let awake = self.world.awake_body_count() > 0 || self.softs_move() || self.confetti.active() || self.letters_active();
        if std::mem::replace(&mut self.was_awake, awake) && !awake && self.heard.has("settle") {
            own("settle", None);
        }
    }
}

fn tell(session: &mut Session<'_>, notes: &[Note]) -> Result<()> {
    for note in notes {
        let mut arguments: Vec<_> = note.ids.iter().map(|id| Input::Text(id)).collect();
        arguments.extend(note.number.map(Input::Double));
        session.step(&[Event::Handler(note.name, &arguments)])?;
    }
    Ok(())
}

enum ReadingValue {
    Position([Input<'static>; 2]),
    Angle(Input<'static>),
    All(Vec<(Arc<str>, [Input<'static>; 3])>),
}

struct Reading {
    slot: crate::model::SlotId,
    generation: u64,
    value: ReadingValue,
}

impl Simulations {
    fn readings(&mut self, session: &Session<'_>) -> Vec<Reading> {
        let mut sources = session.physics_sources().peekable();
        if sources.peek().is_none() { return Vec::new(); }
        let now = self.worlds.values().map(|s| s.clock.steps() as f64 * s.clock.dt() * 1000.).fold(0., f64::max);
        let rest = !self.worlds.values().any(|s| s.active());
        let limit = match session.trust() { Trust::Untrusted => 100., Trust::User => 16., Trust::App => 0. };
        let values = session.values();
        let mut readings = Vec::new();
        for (slot, generation, kind, args) in sources {
            let all = kind == "p2d.positions";
            let delay = args.get(usize::from(!all)).and_then(|&v| values.double(v))
                .filter(|&v| v.is_finite() && v >= 0.).unwrap_or(if all { 250. } else { 100. }).max(limit);
            if let Some(&(last, then)) = self.last_read.get(&slot.0)
                && last == generation && then <= now && (then == now || !rest && now - then < delay)
            {
                continue;
            }
            let name = match args.first() {
                Some(Value::String(id)) => values.string(*id).ok(),
                _ => None,
            };
            let worlds = self.order.iter().filter_map(|key| self.worlds.get(key));
            let sample = |s: &Simulation, body| {
                let pos = s.world.position(body) * s.config.scale;
                [pos.x, pos.y, s.world.angle(body).to_degrees()].map(|v| Input::Double((f64::from(v) * 10.).round() / 10.))
            };
            let value = if all {
                let mut bodies = std::collections::BTreeMap::new();
                for sim in worlds {
                    let mut members: Vec<_> = sim.members.values().filter(|m| m.label.is_some()).collect();
                    members.sort_unstable_by_key(|m| m.order);
                    for m in members {
                        if let Some(id) = m.label.as_ref().filter(|id| !id.is_empty()) {
                            bodies.insert(id.clone(), sample(sim, m.id));
                        }
                    }
                }
                ReadingValue::All(bodies.into_iter().collect())
            } else {
                let Some(name) = name else { continue };
                let mut found = worlds.filter_map(|s| s.body_named(name).map(|id| sample(s, id)));
                let Some([x, y, angle]) = found.next() else { continue };
                if kind == "p2d.angle" { ReadingValue::Angle(angle) } else { ReadingValue::Position([x, y]) }
            };
            self.reads = self.reads.saturating_add(1);
            self.last_read.insert(slot.0, (generation, now));
            readings.push(Reading { slot, generation, value });
        }
        readings
    }
}

pub(crate) fn advance(worlds: &Mutex<Simulations>, session: &mut Session<'_>, time: f64) -> Result<()> {
    let lock = || worlds.lock().map_err(|_| crate::values::Error::PageFault);
    let (heard, trust) = (session.heard(), session.trust());
    let mut sims = lock()?;
    sims.heard = heard;
    let mut charges = sims.surface.as_ref().map(|_| [super::budget::Charge::default(), super::budget::Charge::default()]);
    for i in 0..sims.order.len() {
        let Some(&id) = sims.order.get(i) else { break };
        let Some(sim) = sims.worlds.get_mut(&id) else { continue };
        sim.heard = heard;
        if !sim.started && !sim.was_awake && !sim.active() {
            sim.time = time;
            continue;
        }
        let past = time - sim.time;
        let game = sim.config.continuous;
        let Some((due, elapsed)) = sim.wind(time) else { continue };
        let start = std::time::Instant::now();
        let ticks = heard.has("fixedTick").then_some(sim.tick_every);
        let interval = sim.tick_every as f64 / sim.clock.hz() as f64;
        let first = sim.clock.steps() - due;
        let mut frame = Frame { notes: std::mem::take(&mut sim.notes), ..Frame::default() };
        for step in first..first + due {
            if ticks.is_some_and(|every| step % every == 0) {
                drop(sims);
                session.step(&[Event::Handler("fixedTick", &[Input::Double(interval)])])?;
                sims = lock()?;
            }
            let Some(sim) = sims.worlds.get_mut(&id) else { break };
            sim.step();
            sim.gather(&mut frame);
        }
        if let Some(sim) = sims.worlds.get_mut(&id) {
            sim.step_softs(elapsed);
            frame.notes.append(&mut sim.notes);
            frame.notes.truncate(PER_FRAME);
            sim.show();
            sim.close(time, trust, &mut frame);
        }
        if !frame.collisions.is_empty() || !frame.sensors.is_empty() || !frame.notes.is_empty() {
            drop(sims);
            for notes in [&frame.collisions, &frame.sensors, &frame.notes] {
                tell(session, notes)?;
            }
            sims = lock()?;
        }
        if let Some(charges) = &mut charges {
            charges[usize::from(game)].record(past, due, start);
        } else if let Some(sim) = sims.worlds.get_mut(&id) {
            sim.observe_work(trust, start.elapsed());
        }
    }
    if let Some(charges) = charges { sims.account(charges); }
    let mut readings = sims.readings(session);
    drop(sims);
    readings.reverse();
    let mut edits = 0;
    while let Some(Reading { slot, generation, value }) = readings.pop() {
        let record;
        let value = match &value {
            ReadingValue::Angle(angle) => *angle,
            ReadingValue::Position(xy) => Input::List(xy),
            ReadingValue::All(bodies) => {
                record = bodies.iter().map(|(name, items)| (name.as_ref(), Input::List(items))).collect::<Vec<_>>();
                Input::Record(&record)
            }
        };
        session.step(&[Event::Source { slot, generation, value }])?;
        if edits < 8 && session.effects().iter().any(|e| matches!(e, crate::host::Effect::Subscribe { .. })) {
            edits += 1;
            readings.extend(lock()?.readings(session).into_iter().rev());
        }
    }
    Ok(())
}
