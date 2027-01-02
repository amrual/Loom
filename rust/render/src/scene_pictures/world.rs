use super::{DocumentScene, NoPhysics, Rest, SceneClock};
use loom_runtime::{
    host::{LibraryCall, LibraryHost, SceneHost},
    model::Value,
    session::Input,
    values::{Error, Result},
};
use loom_scene_3d::{GameAnswer, GridAnswer};
use std::sync::Mutex;

pub(super) struct World(pub Mutex<Live>);

pub(super) struct Live {
    pub document: Box<DocumentScene>,
    pub clock: SceneClock,
    pub size: [f32; 2],
    pub moved: bool,
    pub lively: bool,
    pub raster_motion: bool,
    pub more: bool,
    pub draw_seconds: Option<f64>,
    pub origin: [f64; 2],
    pub press: Option<[f64; 2]>,
    pub is_touched: bool,
    pub used: f64,
    pub camera: Option<loom_scene_3d::Camera>,
    pub hover: String,
    pub opened: std::time::Instant,
    pub unseen: bool,
}

impl Live {
    pub fn rate(&mut self, now: f64, has_ticks: bool) -> f64 {
        let camera = self.document.driver.camera.camera;
        let is_moved = self.camera.replace(camera).is_some_and(|old| old != camera);
        if std::mem::take(&mut self.is_touched) || self.press.is_some() || is_moved {
            self.used = now;
        }
        self.document.driver.rate(now - self.used < 1.5, has_ticks)
    }
}

impl SceneHost for World {
    fn has_node(&self, id: &str) -> bool {
        self.0.lock().is_ok_and(|world| world.document.has_node(id))
    }

    fn panels(&self) -> Vec<loom_runtime::host::ScenePanel> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |world| world.document.panels())
    }

    fn listener(&self) -> Option<([[f32; 3]; 3], bool)> {
        self.0.lock().ok()?.document.driver.listener()
    }

    fn sound_position(&self, identity: u64) -> Option<[f32; 3]> {
        self.0.lock().ok()?.document.driver.sound_position(identity)
    }

    fn take_events(&self) -> Vec<loom_runtime::host::SceneEvent> {
        let Ok(mut world) = self.0.lock() else { return Vec::new() };
        let mut events = world.document.take_events();
        events.extend(world.document.driver.budget.take_freeze().map(loom_runtime::host::SceneEvent::Frozen));
        events
    }

    fn pointer(&self, point: [f64; 2], phase: u32) -> Option<(String, [f64; 3])> {
        let mut world = self.0.lock().ok()?;
        world.is_touched |= phase != 3;
        if phase == 3 && world.document.hover_paused { return None; }
        let local = [point[0] - world.origin[0], point[1] - world.origin[1]];
        let inside = (0..2).all(|i| (0.0..f64::from(world.size[i])).contains(&local[i]));
        let grab_only = phase == 9;
        let phase = if grab_only { 0 } else { phase };
        if (phase != 0 || inside) && phase != 3 && world.document.grab(local, phase) {
            world.press = None;
            world.moved = true;
            return (phase < 2).then_some((String::new(), [0.; 3]));
        }
        match phase {
            0 => {
                if grab_only { return None; }
                world.press = inside.then_some(local);
                inside.then_some((String::new(), [0.; 3]))
            }
            1 | 2 => {
                let start = world.press.take()?;
                if (local[0] - start[0]).hypot(local[1] - start[1]) > 4. { return None; }
                if phase == 1 { world.press = Some(start); return None; }
                world.document.pointer_hit(start, false)
            }
            3 if world.press.is_none() => {
                let hit = inside.then(|| world.document.pointer_hit(local, true)).flatten().unwrap_or_default();
                if world.hover == hit.0 { return None; }
                world.hover.clone_from(&hit.0);
                Some(hit)
            }
            8 => { world.press = None; None }
            _ => None,
        }
    }

    fn wants_frame(&self, ticks: bool, fixed: bool) -> bool {
        self.0.lock().is_ok_and(|world| {
            let driver = &world.document.driver;
            !world.unseen && (world.more || world.moved || !driver.paused &&
                (world.lively || fixed || ticks && driver.ticking))
        })
    }

    fn action(&self, name: &str, args: &[Value], values: loom_runtime::values::Values<'_>) {
        if let Ok(mut world) = self.0.lock()
            && world.document.world_action(values, name, args)
        {
            world.moved = true;
            world.lively = true;
        }
    }

    fn advance(
        &self,
        now: f64,
        fixed_tick: Option<&mut dyn FnMut(f64) -> Result<()>>,
    ) -> Result<Option<f64>> {
        let mut world = self.0.lock().map_err(|_| Error::PageFault)?;
        if world.unseen { return Ok(None); }
        let dt = world.clock.tick(now);
        if dt <= 0. || world.document.driver.paused {
            return Ok(None);
        }
        if let Some(tick) = fixed_tick {
            let steps = world.document.driver.scene.fixed_steps(dt.min(0.1));
            for step in steps {
                if let Some((time, interval)) = step
                    && !world.document.driver.budget.frozen
                {
                    world.document.driver.scene.set_tick_time(Some(time));
                    drop(world);
                    let start = std::time::Instant::now();
                    let result = tick(interval);
                    let elapsed = start.elapsed();
                    world = self.0.lock().map_err(|_| Error::PageFault)?;
                    world.document.driver.scene.set_tick_time(None);
                    result?;
                    let seconds = world.draw_seconds.unwrap_or_else(|| elapsed.as_secs_f64());
                    world
                        .document
                        .driver
                        .budget
                        .record(seconds * 1000.);
                }
                world.document.driver.scene.step_physics();
            }
        }
        let size = world.size;
        let frame = world
            .document
            .driver
            .frame(dt, size, &[], &mut NoPhysics, &mut Rest);
        let (tick, lively) = (frame.tick, frame.lively);
        world.moved |= world.lively || lively;
        world.lively = lively || world.raster_motion;
        Ok(tick)
    }
}

impl LibraryHost for World {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if !matches!(
            name,
            "g3d.time"
                | "g3d.position"
                | "g3d.body"
                | "g3d.vehicle"
                | "g3d.raycast"
                | "g3d.shapeCast"
                | "g3d.fixedTime"
                | "g3d.contacts"
                | "g3d.grounded"
                | "g3d.overlap"
                | "g3d.pointQuery"
                | "g3d.regionQuery"
                | "g3d.velocity"
                | "g3d.height"
                | "g3d.normal"
                | "g3d.hit"
                | "g3d.pick"
                | "g3d.jointPosition"
                | "g3d.joints"
                | "g3d.tickBudget"
                | "g3d.clips"
                | "g3d.navNearest"
                | "g3d.navPath"
                | "g3d.path"
                | "g3d.reachable"
                | "g3d.nearestFree"
        ) {
            return Ok(());
        }
        let mut world = self.0.lock().map_err(|_| Error::PageFault)?;
        let answer = if matches!(name, "g3d.path" | "g3d.reachable" | "g3d.nearestFree") {
            let now = world.opened.elapsed().as_secs_f64();
            world.document.grid_query(call.values(), name, args, now)
        } else {
            world.document.world_query(call.values(), name, args)
        };
        match answer {
            Some(GameAnswer::Vehicle {
                speed,
                wheels,
                contacts,
                steer,
            }) => call.answer(Input::Record(&[
                ("speed", Input::Double(speed)),
                ("wheels", Input::Int(wheels as i64)),
                ("contacts", Input::Int(contacts as i64)),
                ("steer", Input::Double(steer)),
            ])),
            Some(GameAnswer::Body(b)) => {
                let number = |n| Input::Double(f64::from(n));
                call.answer(Input::Record(&[
                    ("position", Input::List(&b.position.map(number))),
                    ("center", Input::List(&b.center.map(number))),
                    ("rotation", Input::List(&b.rotation.map(number))),
                    ("velocity", Input::List(&b.velocity.map(number))),
                    ("spin", Input::List(&b.spin.map(number))),
                    ("forward", Input::List(&b.forward.map(number))),
                    ("up", Input::List(&b.up.map(number))),
                    ("right", Input::List(&b.right.map(number))),
                    ("mass", number(b.mass)),
                    ("awake", Input::Bool(b.awake)),
                ]))
            }
            Some(GameAnswer::Path(path)) => {
                let points: Vec<_> = path.into_iter().map(|p| p.map(Input::Double)).collect();
                let items: Vec<_> = points.iter().map(|p| Input::List(p)).collect();
                call.answer(Input::List(&items))
            }
            Some(GameAnswer::Grid(GridAnswer::Path(path))) => {
                let points: Vec<_> = path.into_iter().map(|p| p.map(Input::Double)).collect();
                let items: Vec<_> = points.iter().map(|p| Input::List(p)).collect();
                call.answer(Input::List(&items))
            }
            Some(GameAnswer::Grid(GridAnswer::Reachable(reachable))) => call.answer(Input::Bool(reachable)),
            Some(GameAnswer::Grid(GridAnswer::NearestFree(point))) => call.answer(Input::List(&point.map(Input::Double))),
            Some(GameAnswer::Point(point)) => call.answer(Input::List(&point.map(Input::Double))),
            Some(GameAnswer::Time(time)) => call.answer(Input::Double(time)),
            Some(GameAnswer::Height(height)) => call.answer(Input::Double(height)),
            Some(GameAnswer::Node(node)) => call.answer(Input::Text(&node)),
            Some(GameAnswer::Flag(flag)) => call.answer(Input::Bool(flag)),
            Some(GameAnswer::Names(names)) => call.answer(Input::List(
                &names.iter().map(|v| Input::Text(v)).collect::<Vec<_>>(),
            )),
            Some(GameAnswer::Contacts(contacts)) => {
                let n = |v: f32| Input::Double(f64::from(v));
                let vectors: Vec<_> = contacts
                    .iter()
                    .map(|(_, normal, point, _)| (normal.map(n), point.map(n)))
                    .collect();
                let rows: Vec<_> = contacts
                    .iter()
                    .zip(&vectors)
                    .map(|((id, _, _, impulse), (normal, point))| {
                        [
                            ("id", Input::Text(id)),
                            ("normal", Input::List(normal)),
                            ("point", Input::List(point)),
                            ("impulse", n(*impulse)),
                        ]
                    })
                    .collect();
                let records: Vec<_> = rows.iter().map(|r| Input::Record(r)).collect();
                call.answer(Input::List(&records))
            }
            Some(GameAnswer::Ray {
                id,
                point: [x, y, z],
                normal: [nx, ny, nz],
                fraction,
            }) => {
                let entries = [
                    ("id", Input::Text(&id)),
                    ("x", Input::Double(x)),
                    ("y", Input::Double(y)),
                    ("z", Input::Double(z)),
                    ("nx", Input::Double(nx)),
                    ("ny", Input::Double(ny)),
                    ("nz", Input::Double(nz)),
                    ("fraction", Input::Double(fraction.unwrap_or_default())),
                ];
                call.answer(Input::Record(
                    &entries[..7 + usize::from(fraction.is_some())],
                ))
            }
            Some(GameAnswer::Pick {
                id,
                point: [x, y, z],
            }) => call.answer(Input::Record(&[
                ("id", Input::Text(&id)),
                ("x", Input::Double(x)),
                ("y", Input::Double(y)),
                ("z", Input::Double(z)),
            ])),
            Some(GameAnswer::TickBudget { budget_ms, last_ms, max_ms, frozen, diagnostic }) => {
                call.answer(Input::Record(&[
                    ("budgetMs", Input::Double(budget_ms)),
                    ("lastMs", Input::Double(last_ms)),
                    ("maxMs", Input::Double(max_ms)),
                    ("frozen", Input::Bool(frozen)),
                    ("diagnostic", Input::Text(&diagnostic)),
                ]))
            }
            _ => call.answer(Input::Null),
        }
    }
}
