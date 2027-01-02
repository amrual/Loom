use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use crate::admission::{MAX_CONTACTS, MAX_GEOMETRY_ROWS, MAX_SHAPES, valid_f32, valid_quat, valid_v3};
use crate::collide::{Collide, Scratch};
use crate::coloring::ContactColoring;
use crate::contact_ends::ContactEnds;
use crate::distance::p3_distance_default;
use crate::heightfield::{HeightSamples, HeightfieldPatch, PATCH_SIDE};
use crate::heightfield_collision::{heightfield_toi_sim, shape_proxy as hf_shape_proxy};
use crate::islands::{BodyFlags, BodyIslands};
use crate::joint_solver::JointWorkspace;
use crate::limits::{Limits, Watchdog};
use crate::math::{
    AABB_MARGIN, Aabb, F4, HUGE, LINEAR_SLOP, M3, Quat, SPECULATIVE_DISTANCE, Transform, V3,
    clamp_vector, inv_rotate, p3_rotation, quat_axis_angle, rotate, world_inertia,
};
use crate::pair_map::{PairMap, pair_key};
use crate::shapes::{
    Edge, Face, Geometry, GeometryRows, HullBuild, HullBuilder, MAX_POLY_FACES, MAX_POLY_VERTICES,
    Mass, MassData, PolyData, Proxy, ShapeKind,
};
use crate::solver::{SolveJob, SolverWorkspace, solve_step_with_runner};
use crate::tree::BoxTree;
use crate::workers::{ThreadPool, Work};
use crate::world_types::{
    BodyDef, BodySim, BodyState, BodyType, CollideResult, Contact, ContactEvent, ContactFlags,
    Joint, Manifold, Profile, SatCache, ShapeData, ShapeDef, ShapeFlags, WorldDef,
};

pub type HeightfieldEntry = (HeightfieldPatch, Arc<RwLock<HeightSamples>>);

struct CollideWorkerScratch {
    scratch: Scratch,
    results: Vec<(u32, u8)>,
    manifolds: Vec<(u32, Manifold)>,
    sats: Vec<(u32, SatCache)>,
}

impl CollideWorkerScratch {
    fn new() -> Self {
        Self {
            scratch: Scratch::new(),
            results: Vec::new(),
            manifolds: Vec::new(),
            sats: Vec::new(),
        }
    }
}

struct FinalizeBodyUpdate {
    k: usize,
    body: usize,
    c: V3,
    q: Quat,
    sleep_time: f32,
    result: u8,
}

struct FinalizeShapeUpdate {
    shape: usize,
    world_transform: Transform,
    tight: Aabb,
}

struct FinalizeWorkerScratch {
    bodies: Vec<FinalizeBodyUpdate>,
    shapes: Vec<FinalizeShapeUpdate>,
}

impl FinalizeWorkerScratch {
    fn new() -> Self {
        Self {
            bodies: Vec::new(),
            shapes: Vec::new(),
        }
    }
}

struct PairsJob {
    moves: Vec<i32>,
    shapes: Vec<ShapeData>,
    sims: Vec<BodySim>,
    joints: Vec<Joint>,
    existing: PairMap,
    static_tree: BoxTree,
    dynamic_tree: BoxTree,
    outputs: Vec<Mutex<Vec<[i32; 2]>>>,
    block_size: usize,
    max_contacts: usize,
}

struct CollideJob {
    contacts: Vec<Contact>,
    shapes: Vec<ShapeData>,
    sims: Vec<BodySim>,
    states: Vec<BodyState>,
    polys: Vec<PolyData>,
    poly_verts: Vec<V3>,
    poly_planes: Vec<F4>,
    poly_faces: Vec<Face>,
    poly_face_verts: Vec<i32>,
    poly_edges: Vec<Edge>,
    heightfields: Vec<Option<HeightfieldEntry>>,
    dynamic_tree: Mutex<BoxTree>,
    workers: Vec<Mutex<CollideWorkerScratch>>,
}

struct FinalizeJob {
    awake: Vec<i32>,
    states: Vec<BodyState>,
    sims: Vec<BodySim>,
    shapes: Vec<ShapeData>,
    polys: Vec<PolyData>,
    poly_local_box: Vec<Aabb>,
    heightfields: Vec<Option<HeightfieldEntry>>,
    workers: Vec<Mutex<FinalizeWorkerScratch>>,
    dt: f32,
    threshold: f32,
    continuous_on: bool,
}

struct ContinuousJob {
    fast: Vec<i32>,
    states: Vec<BodyState>,
    sims: Vec<BodySim>,
    shapes: Vec<ShapeData>,
    joints: Vec<Joint>,
    polys: Vec<PolyData>,
    poly_local_box: Vec<Aabb>,
    poly_verts: Vec<V3>,
    poly_planes: Vec<F4>,
    poly_faces: Vec<Face>,
    poly_face_verts: Vec<i32>,
    poly_edges: Vec<Edge>,
    heightfields: Vec<Option<HeightfieldEntry>>,
    static_tree: BoxTree,
    dynamic_tree: BoxTree,
    results: Vec<AtomicU32>,
}

enum WorldJob {
    Pairs(PairsJob),
    Collide(CollideJob),
    Solve(SolveJob),
    Finalize(FinalizeJob),
    Continuous(ContinuousJob),
}

const COLLIDE_BLOCK: usize = 32;
const FINALIZE_BLOCK: usize = 128;
const CONTINUOUS_BLOCK: usize = 8;

impl Work for WorldJob {
    fn most_parts(&self) -> usize {
        if let Self::Solve(job) = self {
            job.most_parts()
        } else {
            self.parts(0).len()
        }
    }

    fn parts(&self, task: u32) -> Range<usize> {
        match self {
            Self::Solve(job) => job.parts(task),
            Self::Pairs(job) => 0..job.moves.len().div_ceil(job.block_size),
            Self::Collide(job) => 0..job.contacts.len().div_ceil(COLLIDE_BLOCK) + 1,
            Self::Finalize(job) => 0..job.awake.len().div_ceil(FINALIZE_BLOCK),
            Self::Continuous(job) => 0..job.fast.len().div_ceil(CONTINUOUS_BLOCK),
        }
    }

    fn run(&self, task: u32, part: usize, worker: usize) {
        match self {
            Self::Solve(job) => job.run(task, part, worker),
            _ => run_world_part(self, part, worker),
        }
    }
}

fn block_of(part: usize, block: usize, count: usize) -> Range<usize> {
    part * block..count.min((part + 1) * block)
}

fn run_world_part(job: &WorldJob, part: usize, worker: usize) {
    match job {
        WorldJob::Solve(_) => unreachable!(),
        WorldJob::Pairs(j) => {
            let mut output = j.outputs[part].lock().unwrap();
            collect_pairs_range(
                &j.moves[block_of(part, j.block_size, j.moves.len())],
                &j.shapes,
                &j.sims,
                &j.joints,
                &j.existing,
                &j.static_tree,
                &j.dynamic_tree,
                j.max_contacts,
                &mut output,
            );
        }
        WorldJob::Collide(j) => {
            if part == 0 {
                j.dynamic_tree.lock().unwrap().rebuild();
                return;
            }
            let rows = GeometryRows {
                verts: &j.poly_verts,
                planes: &j.poly_planes,
                faces: &j.poly_faces,
                face_verts: &j.poly_face_verts,
                edges: &j.poly_edges,
            };
            let mut guard = j.workers[worker].lock().unwrap();
            let CollideWorkerScratch {
                scratch,
                results,
                manifolds,
                sats,
            } = &mut *guard;
            for i in block_of(part - 1, COLLIDE_BLOCK, j.contacts.len()) {
                let c = &j.contacts[i];
                let flags = j.states[c.body_a as usize].flags()
                    | j.states[c.body_b as usize].flags();
                if (flags & BodyFlags::AWAKE) == 0 {
                    continue;
                }
                let mut manifold = c.manifold;
                let mut sat = c.sat;
                let res = update_contact_parts(
                    c,
                    &mut manifold,
                    &mut sat,
                    &j.shapes,
                    &j.sims,
                    &j.polys,
                    rows,
                    &j.heightfields,
                    scratch,
                );
                results.push((i as u32, res));
                if c.manifold.count != 0 || manifold.count != 0 {
                    manifolds.push((i as u32, manifold));
                }
                if !sat.same_bits(&c.sat) {
                    sats.push((i as u32, sat));
                }
            }
        }
        WorldJob::Finalize(j) => {
            let threshold_sq = j.threshold * j.threshold;
            let mut guard = j.workers[worker].lock().unwrap();
            for k in block_of(part, FINALIZE_BLOCK, j.awake.len()) {
                let i = j.awake[k] as usize;
                let state = j.states[i];
                let sim = j.sims[i];
                let c = sim.c0 + state.dp();
                let q = if state.dq == Quat::IDENTITY.to_f4() {
                    sim.q0
                } else {
                    (state.dq_quat() * sim.q0).normalize()
                };
                let v = state.v();
                let w = state.w();
                let max_extent = sim.max_extent;
                let travels = (state.flags() & BodyFlags::KINEMATIC) != 0
                    && ((v != V3::ZERO && c != sim.c0)
                        || (w != V3::ZERO
                            && state.dq != Quat::IDENTITY.to_f4()
                            && q.to_f4() != sim.q0.normalize().to_f4()));
                let sleep_time = if travels
                    || (state.flags() & BodyFlags::SLEEP_ENABLED) == 0
                    || v.len_sq() > threshold_sq
                    || w.len_sq() * max_extent * max_extent > threshold_sq
                {
                    0.0
                } else {
                    sim.sleep_time + j.dt
                };
                if j.continuous_on && (state.flags() & BodyFlags::DYNAMIC) != 0 {
                    let travel = state.dp().len() + w.len() * j.dt * max_extent;
                    if sim.min_extent * 0.5 < travel
                        || ((state.flags() & BodyFlags::BULLET) != 0
                            && sim.min_extent < travel * 2.0)
                    {
                        guard.bodies.push(FinalizeBodyUpdate {
                            k,
                            body: i,
                            c,
                            q,
                            sleep_time,
                            result: 2,
                        });
                        continue;
                    }
                }
                let xf = Transform::new(c - rotate(q, sim.local_center), q);
                let mut moved: u8 = 0;
                let mut s = sim.first_shape;
                while s != -1 {
                    let su = s as usize;
                    let sh = &j.shapes[su];
                    let sxf = xf.mul(sh.local);
                    let box_aabb = shape_bounds_parts(
                        sh,
                        sxf,
                        &j.poly_local_box,
                        &j.heightfields,
                    );
                    guard.shapes.push(FinalizeShapeUpdate {
                        shape: su,
                        world_transform: sxf,
                        tight: box_aabb,
                    });
                    if !sh.fat.contains(box_aabb.inflated(SPECULATIVE_DISTANCE)) {
                        moved = 1;
                    }
                    s = sh.next;
                }
                guard.bodies.push(FinalizeBodyUpdate {
                    k,
                    body: i,
                    c,
                    q,
                    sleep_time,
                    result: moved,
                });
            }
        }
        WorldJob::Continuous(j) => {
            let rows = GeometryRows {
                verts: &j.poly_verts,
                planes: &j.poly_planes,
                faces: &j.poly_faces,
                face_verts: &j.poly_face_verts,
                edges: &j.poly_edges,
            };
            for k in block_of(part, CONTINUOUS_BLOCK, j.fast.len()) {
                let t_min = sweep_body_parts(
                    j.fast[k],
                    &j.states,
                    &j.sims,
                    &j.shapes,
                    &j.joints,
                    &j.polys,
                    &j.poly_local_box,
                    rows,
                    &j.heightfields,
                    &j.static_tree,
                    &j.dynamic_tree,
                );
                j.results[k].store(t_min.to_bits(), Ordering::Relaxed);
            }
        }
    }
}

pub struct World {
    pub def: WorldDef,
    pub profiling: bool,
    pub profile: Profile,
    pub states: Vec<BodyState>,
    pub sims: Vec<BodySim>,
    pub free_bodies: Vec<i32>,
    pub shapes: Vec<ShapeData>,
    pub free_shapes: Vec<i32>,
    pub polys: Vec<PolyData>,
    pub poly_local_box: Vec<Aabb>,
    pub poly_verts: Vec<V3>,
    pub poly_planes: Vec<F4>,
    pub poly_faces: Vec<Face>,
    pub poly_face_verts: Vec<i32>,
    pub poly_edges: Vec<Edge>,
    recent_box: (V3, i32),
    pub heightfields: Vec<Option<HeightfieldEntry>>,
    pub free_heightfields: Vec<i32>,
    pub free_triangle_polys: Vec<i32>,
    poly_users: Vec<i32>,
    free_hull_polys: HashMap<[i32; 4], Vec<i32>>,
    pub triangle_face_start: i32,
    pub triangle_edge_start: i32,
    pub contacts: Vec<Contact>,
    pub contact_ends: ContactEnds,
    listing: bool,
    pub pairs: PairMap,
    pub static_tree: BoxTree,
    pub dynamic_tree: BoxTree,
    pub move_buffer: Vec<i32>,
    pub awake: Vec<i32>,
    rebuild_awake: bool,
    pub fast: Vec<i32>,
    pub collide_results: Vec<u8>,
    pub finalize_results: Vec<u8>,
    pub sweep_results: Vec<f32>,
    pub coloring: ContactColoring,
    pub solver_ws: SolverWorkspace,
    pub joint_ws: JointWorkspace,
    pub joints: Vec<Joint>,
    pub(crate) couplings: Vec<crate::joints::Coupling>,
    pub free_joints: Vec<i32>,
    pub island_parent: BodyIslands,
    pub solved_contacts: Vec<i32>,
    pub begin_events: Vec<ContactEvent>,
    pub end_events: Vec<ContactEvent>,
    pub sensor_begin_events: Vec<ContactEvent>,
    pub sensor_end_events: Vec<ContactEvent>,
    pub step_count: usize,
    pub awake_body_count: usize,
    pub last_admission_error: Option<String>,
    pub body_count: usize,
    pub joint_count: usize,
    pub watchdog: Watchdog,
    pool: ThreadPool<WorldJob>,
    pair_outputs: Vec<Mutex<Vec<[i32; 2]>>>,
    collide_workers: Vec<Mutex<CollideWorkerScratch>>,
    finalize_workers: Vec<Mutex<FinalizeWorkerScratch>>,
    sweep_atomic: Vec<AtomicU32>,
}

impl Default for World {
    fn default() -> Self {
        Self::new(WorldDef::default())
    }
}

impl World {
    pub fn new(def: WorldDef) -> Self {
        let pool = ThreadPool::new();
        let max_workers = pool.max_workers().max(1);
        let pair_outputs = (0..max_workers)
            .map(|_| Mutex::new(Vec::new()))
            .collect();
        let collide_workers = (0..max_workers)
            .map(|_| Mutex::new(CollideWorkerScratch::new()))
            .collect();
        let finalize_workers = (0..max_workers)
            .map(|_| Mutex::new(FinalizeWorkerScratch::new()))
            .collect();
        let (t_faces, t_edges) = HullBuilder::triangle_template();
        let mut poly_faces = Vec::new();
        let mut poly_face_verts = Vec::new();
        let mut poly_edges = Vec::new();
        let triangle_face_start = poly_faces.len() as i32;
        for f in t_faces {
            poly_faces.push(Face {
                first: poly_face_verts.len() as i32,
                count: f.len() as i32,
            });
            for v in f {
                poly_face_verts.push(v);
            }
        }
        let triangle_edge_start = poly_edges.len() as i32;
        for e in t_edges {
            poly_edges.push(e);
        }
        Self {
            def: def.validated(),
            profiling: false,
            profile: Profile::default(),
            states: Vec::with_capacity(64),
            sims: Vec::with_capacity(64),
            free_bodies: Vec::with_capacity(16),
            shapes: Vec::with_capacity(64),
            free_shapes: Vec::with_capacity(16),
            polys: Vec::with_capacity(16),
            poly_local_box: Vec::with_capacity(16),
            poly_verts: Vec::new(),
            poly_planes: Vec::new(),
            poly_faces,
            poly_face_verts,
            poly_edges,
            recent_box: (V3::ZERO, -1),
            heightfields: Vec::new(),
            free_heightfields: Vec::new(),
            free_triangle_polys: Vec::new(),
            poly_users: Vec::new(),
            free_hull_polys: HashMap::new(),
            triangle_face_start,
            triangle_edge_start,
            contacts: Vec::with_capacity(256),
            contact_ends: ContactEnds::new(),
            listing: false,
            pairs: PairMap::with_capacity(256),
            static_tree: BoxTree::new(),
            dynamic_tree: BoxTree::new(),
            move_buffer: Vec::with_capacity(64),
            awake: Vec::with_capacity(64),
            rebuild_awake: false,
            fast: Vec::with_capacity(16),
            collide_results: Vec::with_capacity(256),
            finalize_results: Vec::with_capacity(64),
            sweep_results: Vec::with_capacity(16),
            coloring: ContactColoring::new(4),
            solver_ws: SolverWorkspace::new(),
            joint_ws: JointWorkspace::new(),
            joints: Vec::with_capacity(16),
            couplings: Vec::new(),
            free_joints: Vec::with_capacity(4),
            island_parent: BodyIslands::new(),
            solved_contacts: Vec::with_capacity(64),
            begin_events: Vec::new(),
            end_events: Vec::new(),
            sensor_begin_events: Vec::new(),
            sensor_end_events: Vec::new(),
            step_count: 0,
            awake_body_count: 0,
            last_admission_error: None,
            body_count: 0,
            joint_count: 0,
            watchdog: Watchdog::default(),
            pool,
            pair_outputs,
            collide_workers,
            finalize_workers,
            sweep_atomic: Vec::new(),
        }
    }

    pub fn set_def(&mut self, def: WorldDef) {
        self.def = def.validated();
    }

    pub fn memory_report(&self) -> Vec<(&'static str, usize)> {
        let (bundle_bytes, point_bytes) = self.solver_ws.contact_bytes();
        let mut counted: HashSet<usize> = HashSet::new();
        let mut field_bytes = self.heightfields.capacity()
            * core::mem::size_of::<Option<HeightfieldEntry>>()
            + self.free_heightfields.capacity() * core::mem::size_of::<i32>();
        for entry in self.heightfields.iter().flatten() {
            let key = Arc::as_ptr(&entry.1) as usize;
            if counted.insert(key) {
                let guard = entry.1.read().unwrap();
                field_bytes += guard.heights.capacity() * core::mem::size_of::<f32>();
            }
        }
        let pair_out_bytes: usize = self
            .pair_outputs
            .iter()
            .map(|m| m.lock().unwrap().capacity() * core::mem::size_of::<[i32; 2]>())
            .sum();
        let poly_bytes = self.polys.capacity() * core::mem::size_of::<PolyData>()
            + self.poly_local_box.capacity() * core::mem::size_of::<Aabb>()
            + self.poly_verts.capacity() * core::mem::size_of::<V3>()
            + self.poly_planes.capacity() * core::mem::size_of::<F4>()
            + self.poly_faces.capacity() * core::mem::size_of::<Face>()
            + self.poly_face_verts.capacity() * core::mem::size_of::<i32>()
            + self.poly_edges.capacity() * core::mem::size_of::<Edge>();
        let event_bytes = (self.begin_events.capacity()
            + self.end_events.capacity()
            + self.sensor_begin_events.capacity()
            + self.sensor_end_events.capacity())
            * core::mem::size_of::<ContactEvent>();
        vec![
            ("heightfields", field_bytes),
            (
                "states",
                self.states.capacity() * core::mem::size_of::<BodyState>(),
            ),
            (
                "sims",
                self.sims.capacity() * core::mem::size_of::<BodySim>(),
            ),
            (
                "shapes",
                self.shapes.capacity() * core::mem::size_of::<ShapeData>(),
            ),
            ("polys", poly_bytes),
            (
                "contacts",
                self.contacts.capacity() * core::mem::size_of::<Contact>(),
            ),
            ("contactEnds", self.contact_ends.bytes()),
            ("pairs", self.pairs.bytes()),
            ("staticTree", self.static_tree.bytes()),
            ("dynamicTree", self.dynamic_tree.bytes()),
            (
                "velocitySteps",
                self.solver_ws.velocity_steps.capacity()
                    * core::mem::size_of::<crate::world_types::VelocityStep>(),
            ),
            (
                "moveBuffer",
                self.move_buffer.capacity() * core::mem::size_of::<i32>(),
            ),
            (
                "awake",
                self.awake.capacity() * core::mem::size_of::<i32>(),
            ),
            ("fast", self.fast.capacity() * core::mem::size_of::<i32>()),
            (
                "collideResults",
                self.collide_results.capacity() * core::mem::size_of::<u8>(),
            ),
            (
                "finalizeResults",
                self.finalize_results.capacity() * core::mem::size_of::<u8>(),
            ),
            (
                "sweepResults",
                self.sweep_results.capacity() * core::mem::size_of::<f32>(),
            ),
            ("pairOut", pair_out_bytes),
            ("bundles", bundle_bytes),
            ("bundlePoints", point_bytes),
            ("coloring", self.coloring.bytes()),
            (
                "joints",
                self.joints.capacity() * core::mem::size_of::<Joint>()
                    + self.couplings.capacity() * core::mem::size_of::<crate::joints::Coupling>()
                    + self.joint_ws.active_joints.capacity() * core::mem::size_of::<i32>(),
            ),
            ("islands", self.island_parent.bytes()),
            (
                "solvedContacts",
                self.solved_contacts.capacity() * core::mem::size_of::<i32>(),
            ),
            ("jointBundles", self.joint_ws.bytes()),
            ("events", event_bytes),
        ]
    }

    pub fn memory_bytes(&self) -> usize {
        self.memory_report().iter().map(|(_, b)| *b).sum()
    }

    #[inline(always)]
    pub fn contact_count(&self) -> usize {
        self.contacts.len()
    }

    pub fn touching_contact_count(&self) -> usize {
        let mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
        let mut n = 0usize;
        for c in &self.contacts {
            if (c.flags & mask) == ContactFlags::TOUCHING {
                n += 1;
            }
        }
        n
    }

    #[inline(always)]
    pub fn lists_contacts(&self) -> bool {
        self.listing
    }

    #[inline(always)]
    pub fn is_sleeping(&self) -> bool {
        self.awake_body_count == 0 && self.move_buffer.is_empty()
    }

    #[inline(always)]
    pub fn begin_contact_events(&self) -> &[ContactEvent] {
        &self.begin_events
    }

    #[inline(always)]
    pub fn end_contact_events(&self) -> &[ContactEvent] {
        &self.end_events
    }

    #[inline(always)]
    pub fn sensor_begin_events(&self) -> &[ContactEvent] {
        &self.sensor_begin_events
    }

    #[inline(always)]
    pub fn sensor_end_events(&self) -> &[ContactEvent] {
        &self.sensor_end_events
    }

    #[inline(never)]
    pub(crate) fn reject_admission(&mut self, description: &str) -> i32 {
        self.last_admission_error = Some(description.to_string());
        -1
    }

    pub fn create_body(&mut self, d: BodyDef) -> i32 {
        if self.body_count >= self.def.limits.max_bodies {
            return self.reject_admission("Invalid body definition or body limit reached");
        }
        if !valid_v3(d.position)
            || !valid_v3(d.linear_velocity)
            || !valid_v3(d.angular_velocity)
            || !valid_quat(d.rotation)
            || !valid_f32(d.linear_damping)
            || !valid_f32(d.angular_damping)
            || !valid_f32(d.gravity_scale)
        {
            return self.reject_admission("Invalid body definition or body limit reached");
        }
        let mut flags = BodyFlags::ALIVE;
        if d.body_type == BodyType::Dynamic {
            flags |= BodyFlags::DYNAMIC;
        }
        if d.body_type == BodyType::Kinematic {
            flags |= BodyFlags::KINEMATIC;
        }
        if d.awake && d.body_type != BodyType::Static {
            flags |= BodyFlags::AWAKE;
        }
        if d.bullet {
            flags |= BodyFlags::BULLET;
        }
        if d.sleep_enabled {
            flags |= BodyFlags::SLEEP_ENABLED;
        }
        if d.fixed_rotation {
            flags |= BodyFlags::FIXED_ROTATION;
        }
        let rot = p3_rotation(d.rotation);
        let mut st = BodyState::default();
        st.set_v(if d.body_type == BodyType::Static {
            V3::ZERO
        } else {
            self.clamp_speed(d.linear_velocity)
        });
        st.set_w(if d.body_type == BodyType::Static || d.fixed_rotation {
            V3::ZERO
        } else {
            d.angular_velocity
        });
        st.set_flags(flags);
        let mut sim = BodySim {
            c: d.position,
            q: rot,
            c0: d.position,
            q0: rot,
            linear_damping: d.linear_damping.max(0.0),
            angular_damping: d.angular_damping.max(0.0),
            gravity_scale: if d.gravity_scale.is_finite() {
                d.gravity_scale
            } else {
                1.0
            },
            body_type: d.body_type,
            user_data: d.user_data,
            ..BodySim::default()
        };
        let index: i32;
        if let Some(recycled) = self.free_bodies.pop() {
            index = recycled;
            let idx = index as usize;
            sim.generation = self.sims[idx].generation.wrapping_add(1);
            self.states[idx] = st;
            self.sims[idx] = sim;
        } else {
            index = self.sims.len() as i32;
            self.states.push(st);
            self.sims.push(sim);
            if self.listing {
                self.contact_ends.add_body();
            }
        }
        self.body_count += 1;
        if (st.flags() & BodyFlags::AWAKE) != 0 {
            self.awake_body_count += 1;
            self.rebuild_awake = true;
        }
        index
    }

    #[inline(always)]
    fn finite_v3(v: V3) -> bool {
        v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
    }

    #[inline(always)]
    fn clamp_speed(&self, v: V3) -> V3 {
        clamp_vector(v, self.def.max_linear_speed)
    }

    #[inline(always)]
    pub fn is_valid(&self, body: i32) -> bool {
        body >= 0
            && (body as usize) < self.sims.len()
            && (self.states[body as usize].flags() & BodyFlags::ALIVE) != 0
    }

    pub fn destroy_body(&mut self, body: i32) {
        if !self.is_valid(body) {
            return;
        }
        let mut joint = self.sims[body as usize].first_joint;
        while joint != -1 {
            let j = joint as usize;
            let next = if self.joints[j].body_a == body {
                self.joints[j].next_a
            } else {
                self.joints[j].next_b
            };
            self.destroy_joint(joint);
            joint = next;
        }
        if !self.destroy_listed_contacts(body) {
            let mut i = self.contacts.len();
            while i > 0 {
                i -= 1;
                let ba = self.contacts[i].body_a;
                let bb = self.contacts[i].body_b;
                if ba == body || bb == body {
                    if (self.contacts[i].flags & ContactFlags::TOUCHING) != 0 {
                        self.wake(if ba == body { bb } else { ba });
                    }
                    self.destroy_contact(i, false);
                }
            }
        }
        let mut s = self.sims[body as usize].first_shape;
        while s != -1 {
            let su = s as usize;
            let next = self.shapes[su].next;
            if self.shapes[su].tree == 0 {
                self.static_tree.remove(self.shapes[su].proxy);
            } else {
                self.dynamic_tree.remove(self.shapes[su].proxy);
            }
            match self.shapes[su].kind {
                ShapeKind::Heightfield => {
                    let slot = self.shapes[su].poly;
                    self.heightfields[slot as usize] = None;
                    self.free_heightfields.push(slot);
                }
                ShapeKind::Triangle => {
                    self.free_triangle_polys.push(self.shapes[su].poly);
                }
                ShapeKind::Poly => {
                    let poly = self.shapes[su].poly;
                    self.release_hull(poly);
                }
                _ => {}
            }
            self.shapes[su].flags &= ShapeFlags::MOVED;
            self.free_shapes.push(s);
            s = next;
        }
        let idx = body as usize;
        self.sims[idx].first_shape = -1;
        if (self.states[idx].flags() & BodyFlags::AWAKE) != 0 {
            self.awake_body_count = self.awake_body_count.saturating_sub(1);
        }
        self.states[idx].set_flags(0);
        self.states[idx].set_v(V3::ZERO);
        self.states[idx].set_w(V3::ZERO);
        self.free_bodies.push(body);
        self.body_count -= 1;
    }

    #[inline(always)]
    fn in_range(&self, body: i32) -> bool {
        (body as u32) < (self.sims.len() as u32)
    }

    #[inline(always)]
    pub fn body_type(&self, body: i32) -> BodyType {
        if self.in_range(body) {
            self.sims[body as usize].body_type
        } else {
            BodyType::Static
        }
    }

    #[inline(always)]
    pub fn user_data(&self, body: i32) -> i32 {
        if self.in_range(body) {
            self.sims[body as usize].user_data
        } else {
            0
        }
    }

    #[inline(always)]
    pub fn transform(&self, body: i32) -> Transform {
        if self.in_range(body) {
            self.sims[body as usize].transform()
        } else {
            Transform::IDENTITY
        }
    }

    #[inline(always)]
    pub fn position(&self, body: i32) -> V3 {
        if self.in_range(body) {
            self.sims[body as usize].origin()
        } else {
            V3::ZERO
        }
    }

    #[inline(always)]
    pub fn rotation(&self, body: i32) -> Quat {
        if self.in_range(body) {
            self.sims[body as usize].q
        } else {
            Quat::IDENTITY
        }
    }

    #[inline(always)]
    pub fn center(&self, body: i32) -> V3 {
        if self.in_range(body) {
            self.sims[body as usize].c
        } else {
            V3::ZERO
        }
    }

    #[inline(always)]
    pub fn mass(&self, body: i32) -> f32 {
        if self.in_range(body) {
            self.sims[body as usize].mass
        } else {
            0.0
        }
    }

    #[inline(always)]
    pub fn linear_velocity(&self, body: i32) -> V3 {
        if self.in_range(body) {
            self.states[body as usize].v()
        } else {
            V3::ZERO
        }
    }

    #[inline(always)]
    pub fn angular_velocity(&self, body: i32) -> V3 {
        if self.in_range(body) {
            self.states[body as usize].w()
        } else {
            V3::ZERO
        }
    }

    #[inline(always)]
    pub fn is_awake(&self, body: i32) -> bool {
        self.in_range(body) && (self.states[body as usize].flags() & BodyFlags::AWAKE) != 0
    }

    pub fn interpolated_transform(&self, body: i32, alpha: f32) -> Transform {
        if !self.in_range(body) {
            return Transform::IDENTITY;
        }
        let s = self.sims[body as usize];
        let a = alpha.clamp(0.0, 1.0);
        let q = Quat::slerp(s.q0, s.q, a);
        let c = s.c0 + (s.c - s.c0) * a;
        Transform::new(c - rotate(q, s.local_center), q)
    }

    pub fn set_linear_velocity(&mut self, body: i32, v: V3) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type == BodyType::Static
            || !valid_v3(v)
        {
            return;
        }
        let velocity = self.clamp_speed(v);
        self.wake_on_motion(body, velocity);
        self.states[body as usize].set_v(velocity);
        if velocity != V3::ZERO {
            self.wake(body);
        }
    }

    pub fn set_angular_velocity(&mut self, body: i32, w: V3) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type == BodyType::Static
            || !valid_v3(w)
            || (self.states[body as usize].flags() & BodyFlags::FIXED_ROTATION) != 0
        {
            return;
        }
        self.wake_on_motion(body, w);
        self.states[body as usize].set_w(w);
        if w != V3::ZERO {
            self.wake(body);
        }
    }

    pub fn apply_linear_impulse(&mut self, body: i32, impulse: V3, point: Option<V3>) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Dynamic
            || !valid_v3(impulse)
            || !point.is_none_or(valid_v3)
        {
            return;
        }
        let idx = body as usize;
        let s = self.sims[idx];
        let next_v = self.clamp_speed(self.states[idx].v() + impulse * s.inv_mass);
        self.states[idx].set_v(next_v);
        if let Some(p) = point {
            let next_w =
                self.states[idx].w() + world_inertia(s.q, s.inv_inertia_local) * (p - s.c).cross(impulse);
            self.states[idx].set_w(next_w);
        }
        self.wake(body);
    }

    pub fn inverse_angular_mass(&self, body: i32, axis: V3) -> f32 {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Dynamic
            || !valid_v3(axis)
        {
            return 0.0;
        }
        let sim = self.sims[body as usize];
        axis.dot(world_inertia(sim.q, sim.inv_inertia_local) * axis)
    }

    pub fn apply_angular_impulse(&mut self, body: i32, impulse: V3) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Dynamic
            || !valid_v3(impulse)
        {
            return;
        }
        let idx = body as usize;
        let s = self.sims[idx];
        let next_w = self.states[idx].w() + world_inertia(s.q, s.inv_inertia_local) * impulse;
        self.states[idx].set_w(next_w);
        self.wake(body);
    }

    pub fn apply_force(&mut self, body: i32, force: V3, point: Option<V3>) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Dynamic
            || !valid_v3(force)
            || !point.is_none_or(valid_v3)
        {
            return;
        }
        let idx = body as usize;
        self.sims[idx].force += force;
        if let Some(p) = point {
            let c = self.sims[idx].c;
            self.sims[idx].torque += (p - c).cross(force);
        }
        self.wake(body);
    }

    pub fn apply_torque(&mut self, body: i32, torque: V3) {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Dynamic
            || !valid_v3(torque)
        {
            return;
        }
        self.sims[body as usize].torque += torque;
        self.wake(body);
    }

    pub fn set_transform(&mut self, body: i32, position: V3, rotation: Quat) {
        if !self.is_valid(body) || !valid_v3(position) || !valid_quat(rotation) {
            return;
        }
        let idx = body as usize;
        let requested = p3_rotation(rotation);
        let previous = self.sims[idx].q.to_f4();
        let req_v = requested.to_f4();
        let aligned = if req_v.dot(previous) < 0.0 {
            -req_v
        } else {
            req_v
        };
        let diff = aligned - previous;
        let turned = diff.dot(diff).sqrt() > 1e-6;
        let q = if turned {
            requested
        } else {
            Quat::from_f4(aligned)
        };
        let c = position + rotate(q, self.sims[idx].local_center);
        let moved = self.sims[idx].c != c || self.sims[idx].q.to_f4() != q.to_f4();
        if moved {
            self.wake_dependents(body);
        }
        self.sims[idx].c = c;
        self.sims[idx].q = q;
        self.sims[idx].c0 = c;
        self.sims[idx].q0 = q;
        if turned {
            self.reset_hinge_turns(body);
        }
        self.update_body_aabbs(body, 0.0, true, false);
        if moved {
            self.wake_dependents(body);
        }
        if self.sims[idx].body_type != BodyType::Static {
            self.wake(body);
        }
    }

    fn wake_on_motion(&mut self, body: i32, velocity: V3) {
        let idx = body as usize;
        if self.sims[idx].body_type != BodyType::Kinematic
            || velocity == V3::ZERO
            || self.states[idx].v() != V3::ZERO
            || self.states[idx].w() != V3::ZERO
        {
            return;
        }
        self.wake_dependents(body);
    }

    fn wake_dependents(&mut self, body: i32) {
        let mut to_wake: Vec<i32> = Vec::new();
        let idx = body as usize;
        let mut joint = self.sims[idx].first_joint;
        while joint != -1 {
            let link = self.joints[joint as usize];
            to_wake.push(if link.body_a == body {
                link.body_b
            } else {
                link.body_a
            });
            joint = if link.body_a == body {
                link.next_a
            } else {
                link.next_b
            };
        }
        let is_static = self.sims[idx].body_type == BodyType::Static;
        let mut shape = self.sims[idx].first_shape;
        while shape != -1 {
            let support = self.shapes[shape as usize];
            if (support.flags & ShapeFlags::SENSOR) == 0 || is_static {
                let box_aabb = support.tight.inflated(SPECULATIVE_DISTANCE);
                self.dynamic_tree.visit(box_aabb, |id| {
                    let other = self.shapes[id as usize];
                    if (other.flags & ShapeFlags::SENSOR) == 0
                        && box_aabb.overlaps(other.tight)
                        && should_shapes_collide(
                            shape,
                            id,
                            &self.shapes,
                            &self.sims,
                            &self.joints,
                        )
                    {
                        to_wake.push(other.body);
                    }
                });
            }
            shape = support.next;
        }
        for b in to_wake {
            self.wake(b);
        }
    }

    pub fn wake(&mut self, body: i32) {
        if !self.is_valid(body) {
            return;
        }
        let before = self.awake_body_count;
        wake_world_body(body, &mut self.states, &mut self.sims, &mut self.awake_body_count);
        self.rebuild_awake |= before != self.awake_body_count;
    }

    pub fn sleep(&mut self, body: i32) {
        if !self.is_valid(body) {
            return;
        }
        if !sleep_world_body(
            body,
            &mut self.states,
            &mut self.sims,
            &mut self.awake_body_count,
        ) {
            return;
        }
        let idx = body as usize;
        self.states[idx].set_dp(V3::ZERO);
        self.states[idx].set_dq_quat(Quat::IDENTITY);
    }

    pub fn add_shape(&mut self, body: i32, geometry: &Geometry, d: ShapeDef) -> i32 {
        let shape = self.place_shape(body, geometry, d);
        if shape >= 0 && geometry.is_solid() {
            self.update_mass(body);
        }
        shape
    }

    pub fn add_shapes(&mut self, body: i32, added: &[(Geometry, ShapeDef)]) -> Vec<i32> {
        if !self.is_valid(body)
            || added.len() <= 1
            || !added.iter().all(|(g, _)| g.is_solid())
        {
            return added
                .iter()
                .map(|(g, d)| self.add_shape(body, g, *d))
                .collect();
        }
        let dynamic = self.sims[body as usize].body_type == BodyType::Dynamic;
        let mut parts = self.mass_parts(body);
        parts.reverse();
        let mut weights: Vec<F4> = parts.iter().map(MassData::weight).collect();
        let mut placed = false;
        let mut result = Vec::with_capacity(added.len());
        for (geometry, definition) in added {
            let shape = self.place_shape(body, geometry, *definition);
            if shape < 0 {
                result.push(shape);
                continue;
            }
            if dynamic && !definition.is_sensor {
                let part = self.shape_mass(shape);
                parts.push(part);
                weights.push(part.weight());
            }
            let total = weights.iter().rev().copied().fold(F4::ZERO, |a, b| a + b);
            let mut sim = self.sims[body as usize];
            self.balance(body, &mut sim, total);
            self.sims[body as usize] = sim;
            placed = true;
            result.push(shape);
        }
        if placed {
            let mut sim = self.sims[body as usize];
            self.settle(body, &mut sim, parts.iter().rev().copied());
            self.sims[body as usize] = sim;
        }
        result
    }

    fn place_shape(&mut self, body: i32, geometry: &Geometry, d: ShapeDef) -> i32 {
        if !self.is_valid(body) || !self.can_insert_shapes(1) || !self.valid_shape_definition(&d) {
            return self.reject_admission("Invalid shape geometry, reference or capacity");
        }
        let local = Transform::new(d.position, p3_rotation(d.rotation));
        let lim = self.def.limits;
        match geometry {
            Geometry::Sphere { radius } => {
                let r = *radius;
                if !r.is_finite() || !(r > 0.0) {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                self.insert_shape(
                    body,
                    ShapeKind::Sphere,
                    -1,
                    r.min(lim.max_extent),
                    0.0,
                    local,
                    d,
                )
            }
            Geometry::Capsule {
                half_height,
                radius,
            } => {
                let hh = *half_height;
                let r = *radius;
                if !r.is_finite() || !hh.is_finite() || !(r > 0.0) || !(hh >= 0.0) {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                self.insert_shape(
                    body,
                    ShapeKind::Capsule,
                    -1,
                    r.min(lim.max_extent),
                    hh.min(lim.max_extent),
                    local,
                    d,
                )
            }
            Geometry::Box { half_extents } => {
                let h = *half_extents;
                if !Self::finite_v3(h) || !(h.x > 0.0) || !(h.y > 0.0) || !(h.z > 0.0) {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                let half = h.min(V3::splat(lim.max_extent));
                let poly = if self.recent_box.1 >= 0 && self.recent_box.0 == half {
                    self.recent_box.1
                } else {
                    let p = self.add_poly(&HullBuilder::from_box(half), true);
                    if p < 0 {
                        return self
                            .reject_admission("Invalid shape geometry, reference or capacity");
                    }
                    self.recent_box = (half, p);
                    p
                };
                self.insert_shape(body, ShapeKind::Poly, poly, 0.0, 0.0, local, d)
            }
            Geometry::Hull { points } => {
                if points.len() > lim.max_hull_points || !points.iter().all(|&p| valid_v3(p)) {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                let clamped: Vec<V3> = points
                    .iter()
                    .map(|&p| p.clamp(V3::splat(-lim.max_extent), V3::splat(lim.max_extent)))
                    .collect();
                let Some(build) = HullBuilder::hull(&clamped) else {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                };
                let p = self.add_poly(&build, false);
                if p < 0 {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                self.insert_shape(body, ShapeKind::Poly, p, 0.0, 0.0, local, d)
            }
            Geometry::Mesh { vertices, indices } => {
                if self.sims[body as usize].body_type != BodyType::Static
                    || indices.is_empty()
                    || !indices.len().is_multiple_of(3)
                    || indices.len() / 3 > lim.max_triangles
                    || vertices.len() > Limits::APP.max_triangles * 3
                    || !self.can_insert_shapes(indices.len() / 3)
                    || !vertices.iter().all(|&v| valid_v3(v))
                    || !indices
                        .iter()
                        .all(|&idx| idx >= 0 && (idx as usize) < vertices.len())
                {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                let mut first: i32 = -1;
                let mut t = 0usize;
                while t < indices.len() {
                    let i0 = indices[t] as usize;
                    let i1 = indices[t + 1] as usize;
                    let i2 = indices[t + 2] as usize;
                    let s = self.add_triangle(
                        body,
                        local.apply(vertices[i0]),
                        local.apply(vertices[i1]),
                        local.apply(vertices[i2]),
                        d,
                    );
                    if first == -1 {
                        first = s;
                    }
                    t += 3;
                }
                if first >= 0 {
                    first
                } else {
                    self.reject_admission("Mesh has no usable triangles")
                }
            }
            Geometry::Heightfield {
                heights,
                rows,
                columns,
                cell_size,
            } => {
                let rows = *rows;
                let columns = *columns;
                let cell = *cell_size;
                if self.sims[body as usize].body_type != BodyType::Static
                    || rows < 2
                    || columns < 2
                    || rows > heights.len() / columns
                    || rows - 1 > lim.max_triangles / 2 / (columns - 1)
                    || !valid_v3(cell)
                {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                let count = rows * columns;
                if heights.len() != count {
                    return self.reject_admission("Invalid shape geometry, reference or capacity");
                }
                let samples = Arc::new(RwLock::new(HeightSamples::new(
                    heights.clone(),
                    columns,
                    rows,
                    0.0,
                )));
                let ids = self.add_heightfield(body, samples, cell, d, None);
                if let Some(&shape) = ids.first() {
                    shape
                } else {
                    self.reject_admission("Heightfield cell size or patch capacity is invalid")
                }
            }
        }
    }

    pub fn add_heightfield(
        &mut self,
        body: i32,
        samples: Arc<RwLock<HeightSamples>>,
        cell: V3,
        definition: ShapeDef,
        initial_ranges: Option<&[[f32; 2]]>,
    ) -> Vec<i32> {
        if !self.is_valid(body)
            || self.sims[body as usize].body_type != BodyType::Static
            || !valid_v3(cell)
            || cell.x.abs() < 1e-6
            || cell.y.abs() < 1e-6
            || cell.z.abs() < 1e-6
            || !self.valid_shape_definition(&definition)
        {
            return Vec::new();
        }
        let patches = {
            let guard = samples.read().unwrap();
            if guard.columns < 2 || guard.rows < 2 {
                return Vec::new();
            }
            let count =
                ((guard.columns - 2) / PATCH_SIDE + 1) * ((guard.rows - 2) / PATCH_SIDE + 1);
            if !self.can_insert_shapes(count) {
                return Vec::new();
            }
            guard.patches(cell, initial_ranges)
        };
        let local = Transform::new(definition.position, p3_rotation(definition.rotation));
        let mut ids = Vec::with_capacity(patches.len());
        for patch in patches {
            let index = if let Some(slot) = self.free_heightfields.pop() {
                self.heightfields[slot as usize] = Some((patch, Arc::clone(&samples)));
                slot
            } else {
                let idx = self.heightfields.len() as i32;
                self.heightfields.push(Some((patch, Arc::clone(&samples))));
                idx
            };
            ids.push(self.insert_shape(
                body,
                ShapeKind::Heightfield,
                index,
                0.0,
                0.0,
                local,
                definition,
            ));
        }
        ids
    }

    pub fn refit_heightfield(&mut self, id: i32) {
        if !self.is_live_shape(id) || self.shapes[id as usize].kind != ShapeKind::Heightfield {
            return;
        }
        let shape = self.shapes[id as usize];
        let index = shape.poly as usize;
        if index >= self.heightfields.len() {
            return;
        }
        if let Some((patch, samples)) = &mut self.heightfields[index] {
            let guard = samples.read().unwrap();
            patch.refit(&guard, None);
        } else {
            return;
        }
        let body_xf = self.sims[shape.body as usize].transform();
        let box_aabb = self.refresh_bounds(id, body_xf);
        if box_aabb != shape.fat {
            self.static_tree.move_leaf(shape.proxy, box_aabb);
            self.shapes[id as usize].fat = box_aabb;
        }
        self.wake_heightfield_overlaps(box_aabb.union(shape.fat));
    }

    fn wake_heightfield_overlaps(&mut self, box_aabb: Aabb) {
        let inflated = box_aabb.inflated(SPECULATIVE_DISTANCE);
        let shapes = &mut self.shapes;
        let states = &mut self.states;
        let sims = &mut self.sims;
        let before = self.awake_body_count;
        let awake_body_count = &mut self.awake_body_count;
        let move_buffer = &mut self.move_buffer;
        self.dynamic_tree.visit(inflated, |id| {
            let body = shapes[id as usize].body;
            if body >= 0
                && (body as usize) < sims.len()
                && (states[body as usize].flags() & BodyFlags::ALIVE) != 0
            {
                wake_world_body(body, states, sims, awake_body_count);
            }
            mark_shape_moved(id, shapes, move_buffer);
        });
        self.rebuild_awake |= before != self.awake_body_count;
    }

    pub fn add_poly(&mut self, b: &HullBuild, is_box: bool) -> i32 {
        let vc = b.verts.len();
        let fc = b.faces.len();
        let fvc = b.face_verts.len();
        let ec = b.edges.len();
        let mut next_fv = 0usize;
        let valid_faces = b.faces.iter().all(|f| {
            if f.count < 3
                || (f.count as usize) > vc
                || usize::try_from(f.first) != Ok(next_fv)
            {
                return false;
            }
            next_fv = match next_fv.checked_add(f.count as usize) {
                Some(end) if end <= fvc => end,
                _ => return false,
            };
            true
        }) && next_fv == fvc;
        if vc < 3
            || vc > MAX_POLY_VERTICES
            || fc == 0
            || fc > MAX_POLY_FACES
            || b.planes.len() != fc
            || !valid_faces
            || !b.face_verts.iter().all(|&v| v >= 0 && (v as usize) < vc)
            || ec > 4 * MAX_POLY_VERTICES
            || !b.edges.iter().all(|e| {
                e.v1 >= 0
                    && (e.v1 as usize) < vc
                    && e.v2 >= 0
                    && (e.v2 as usize) < vc
                    && e.f1 >= 0
                    && (e.f1 as usize) < fc
                    && e.f2 >= 0
                    && (e.f2 as usize) < fc
            })
        {
            return -1;
        }
        let layout = [vc as i32, fc as i32, fvc as i32, ec as i32];
        let reused = if self.free_hull_polys.is_empty() {
            None
        } else {
            self.free_hull_polys.get_mut(&layout).and_then(Vec::pop)
        };
        if reused.is_none()
            && (self.polys.len() >= MAX_GEOMETRY_ROWS
                || self.poly_verts.len() > MAX_GEOMETRY_ROWS - MAX_POLY_VERTICES
                || self.poly_planes.len() > MAX_GEOMETRY_ROWS - MAX_POLY_FACES
                || self.poly_edges.len() > MAX_GEOMETRY_ROWS - 4 * MAX_POLY_VERTICES
                || self.poly_faces.len() > MAX_GEOMETRY_ROWS - fc
                || self.poly_face_verts.len() > MAX_GEOMETRY_ROWS - fvc)
        {
            return -1;
        }
        let old = reused.map(|idx| self.polys[idx as usize]);
        let v_start = old.map_or(self.poly_verts.len() as i32, |o| o.v_start);
        let plane_start = old.map_or(self.poly_planes.len() as i32, |o| o.plane_start);
        let face_start = old.map_or(self.poly_faces.len() as i32, |o| o.face_start);
        let e_start = old.map_or(self.poly_edges.len() as i32, |o| o.e_start);
        let first = old.map_or(self.poly_face_verts.len() as i32, |o| {
            self.poly_faces[o.face_start as usize].first
        });
        write_rows(&b.face_verts, &mut self.poly_face_verts, first as usize);
        write_rows(&b.verts, &mut self.poly_verts, v_start as usize);
        write_rows(&b.planes, &mut self.poly_planes, plane_start as usize);
        let shifted_faces: Vec<Face> = b
            .faces
            .iter()
            .map(|f| Face {
                first: first + f.first,
                count: f.count,
            })
            .collect();
        write_rows(&shifted_faces, &mut self.poly_faces, face_start as usize);
        write_rows(&b.edges, &mut self.poly_edges, e_start as usize);
        let mut lo = b.verts[0];
        let mut hi = b.verts[0];
        let mut sum = V3::ZERO;
        for &v in &b.verts {
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v;
        }
        let centroid = sum / (vc as f32);
        let mut interior_radius = f32::INFINITY;
        for &plane in &b.planes {
            let d = plane.0[3] - centroid.dot(plane.xyz());
            interior_radius = interior_radius.min(d);
        }
        let data = PolyData {
            v_start,
            v_count: vc as i32,
            plane_start,
            f_count: fc as i32,
            face_start,
            e_start,
            e_count: ec as i32,
            flat: false,
            is_box,
            center_and_radius: F4::from_v3(centroid, interior_radius),
        };
        let box_aabb = Aabb::new(lo, hi);
        if let Some(idx) = reused {
            self.polys[idx as usize] = data;
            self.poly_local_box[idx as usize] = box_aabb;
            return idx;
        }
        self.polys.push(data);
        self.poly_local_box.push(box_aabb);
        self.poly_users.push(0);
        (self.polys.len() - 1) as i32
    }

    fn release_hull(&mut self, poly: i32) {
        let p = poly as usize;
        self.poly_users[p] -= 1;
        if self.poly_users[p] != 0 {
            return;
        }
        if self.recent_box.1 == poly {
            self.recent_box = (V3::ZERO, -1);
        }
        let data = self.polys[p];
        let start = data.face_start as usize;
        let end = (data.face_start + data.f_count) as usize;
        let fv_count: i32 = self.poly_faces[start..end].iter().map(|f| f.count).sum();
        let layout = [data.v_count, data.f_count, fv_count, data.e_count];
        self.free_hull_polys.entry(layout).or_default().push(poly);
    }

    pub fn add_triangle(&mut self, body: i32, a: V3, b: V3, c: V3, d: ShapeDef) -> i32 {
        if !self.is_valid(body)
            || !self.can_insert_shapes(1)
            || !valid_v3(a)
            || !valid_v3(b)
            || !valid_v3(c)
        {
            return -1;
        }
        let n = (b - a).cross(c - a);
        let l = n.len();
        if !l.is_finite() || !(l > 1e-9) {
            return -1;
        }
        let nn = n / l;
        let dd = nn.dot(a);
        let front = F4::new(nn.x, nn.y, nn.z, dd);
        let box_aabb = Aabb::new(a.min(b.min(c)), a.max(b.max(c)));
        let centroid = (a + b + c) / 3.0;
        let index = if let Some(recycled) = self.free_triangle_polys.pop() {
            let ru = recycled as usize;
            let data = self.polys[ru];
            let vs = data.v_start as usize;
            let ps = data.plane_start as usize;
            self.poly_verts[vs] = a;
            self.poly_verts[vs + 1] = b;
            self.poly_verts[vs + 2] = c;
            self.poly_planes[ps] = front;
            self.poly_planes[ps + 1] = -front;
            self.polys[ru].center_and_radius = F4::from_v3(centroid, 0.0);
            self.poly_local_box[ru] = box_aabb;
            recycled
        } else {
            if self.polys.len() >= MAX_GEOMETRY_ROWS
                || self.poly_verts.len() > MAX_GEOMETRY_ROWS - 3
                || self.poly_planes.len() > MAX_GEOMETRY_ROWS - 2
            {
                return -1;
            }
            let idx = self.polys.len() as i32;
            let v_start = self.poly_verts.len() as i32;
            self.poly_verts.push(a);
            self.poly_verts.push(b);
            self.poly_verts.push(c);
            let plane_start = self.poly_planes.len() as i32;
            self.poly_planes.push(front);
            self.poly_planes.push(-front);
            self.polys.push(PolyData {
                v_start,
                v_count: 3,
                plane_start,
                f_count: 2,
                face_start: self.triangle_face_start,
                e_start: self.triangle_edge_start,
                e_count: 3,
                flat: true,
                is_box: false,
                center_and_radius: F4::from_v3(centroid, 0.0),
            });
            self.poly_local_box.push(box_aabb);
            self.poly_users.push(0);
            idx
        };
        self.insert_shape(
            body,
            ShapeKind::Triangle,
            index,
            0.0,
            0.0,
            Transform::IDENTITY,
            d,
        )
    }

    pub(crate) fn can_insert_shapes(&self, count: usize) -> bool {
        count <= MAX_SHAPES - self.shapes.len() + self.free_shapes.len()
    }

    pub(crate) fn valid_shape_definition(&self, d: &ShapeDef) -> bool {
        valid_v3(d.position)
            && valid_quat(d.rotation)
            && valid_f32(d.density)
            && valid_f32(d.friction)
            && valid_f32(d.restitution)
    }

    #[inline(always)]
    pub(crate) fn is_live_shape(&self, shape: i32) -> bool {
        shape >= 0
            && (shape as usize) < self.shapes.len()
            && (self.shapes[shape as usize].flags & ShapeFlags::ALIVE) != 0
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_shape(
        &mut self,
        body: i32,
        kind: ShapeKind,
        poly: i32,
        radius: f32,
        half_height: f32,
        local: Transform,
        d: ShapeDef,
    ) -> i32 {
        let mut flags = ShapeFlags::ALIVE;
        if d.is_sensor {
            flags |= ShapeFlags::SENSOR;
        }
        if d.enable_events || d.is_sensor {
            flags |= ShapeFlags::EVENTS;
        }
        let body_idx = body as usize;
        let is_static = self.sims[body_idx].body_type == BodyType::Static;
        let lim = self.def.limits;
        let mut data = ShapeData {
            body,
            next: self.sims[body_idx].first_shape,
            kind,
            flags,
            tree: if is_static { 0 } else { 1 },
            poly,
            radius,
            half_height,
            local,
            density: clamp_f32(d.density, 0.001, 1000.0),
            friction: clamp_f32(d.friction, 0.0, 10.0),
            restitution: clamp_f32(d.restitution, 0.0, lim.max_restitution),
            category: d.category,
            mask: d.mask,
            proxy: -1,
            fat: Aabb::ZERO,
            world_transform: Transform::IDENTITY,
            tight: Aabb::ZERO,
            user_data: d.user_data,
        };
        if kind == ShapeKind::Poly {
            self.poly_users[poly as usize] += 1;
        }
        let index = if let Some(recycled) = self.free_shapes.pop() {
            data.flags |= self.shapes[recycled as usize].flags & ShapeFlags::MOVED;
            self.shapes[recycled as usize] = data;
            recycled
        } else {
            let idx = self.shapes.len() as i32;
            self.shapes.push(data);
            idx
        };
        self.sims[body_idx].first_shape = index;
        let body_xf = self.sims[body_idx].transform();
        let box_aabb = self.refresh_bounds(index, body_xf);
        let fat = if is_static {
            box_aabb
        } else {
            box_aabb.inflated(AABB_MARGIN)
        };
        self.shapes[index as usize].fat = fat;
        if is_static {
            self.shapes[index as usize].proxy = self.static_tree.insert(fat, index);
        } else {
            self.shapes[index as usize].proxy = self.dynamic_tree.insert(fat, index);
        }
        if kind == ShapeKind::Heightfield {
            self.wake_heightfield_overlaps(box_aabb);
        } else {
            self.mark_moved(index);
            if is_static || d.is_sensor {
                self.wake_overlaps(index, box_aabb);
            }
        }
        index
    }

    fn wake_overlaps(&mut self, shape: i32, box_aabb: Aabb) {
        let mut to_wake: Vec<i32> = Vec::new();
        self.dynamic_tree.visit(box_aabb, |id| {
            if should_shapes_collide(shape, id, &self.shapes, &self.sims, &self.joints)
                && box_aabb.overlaps(self.shapes[id as usize].tight)
            {
                to_wake.push(self.shapes[id as usize].body);
            }
        });
        for b in to_wake {
            self.wake(b);
        }
    }

    #[inline(always)]
    pub(crate) fn mark_moved(&mut self, s: i32) {
        mark_shape_moved(s, &mut self.shapes, &mut self.move_buffer);
    }

    #[inline(always)]
    pub fn shape_user_data(&self, shape: i32) -> i32 {
        if self.is_live_shape(shape) {
            self.shapes[shape as usize].user_data
        } else {
            0
        }
    }

    #[inline(always)]
    pub fn shape_body(&self, shape: i32) -> i32 {
        if self.is_live_shape(shape) {
            self.shapes[shape as usize].body
        } else {
            -1
        }
    }

    #[inline(always)]
    pub fn is_sensor(&self, shape: i32) -> bool {
        self.is_live_shape(shape) && (self.shapes[shape as usize].flags & ShapeFlags::SENSOR) != 0
    }

    pub fn shape_mass(&self, s: i32) -> MassData {
        let sh = self.shapes[s as usize];
        let m = match sh.kind {
            ShapeKind::Sphere => Mass::sphere(sh.radius, sh.density),
            ShapeKind::Capsule => Mass::capsule(sh.half_height, sh.radius, sh.density),
            ShapeKind::Poly => {
                let p = self.polys[sh.poly as usize];
                HullBuilder::mass(
                    &self.poly_verts,
                    (p.v_start as usize)..((p.v_start + p.v_count) as usize),
                    &self.poly_faces,
                    (p.face_start as usize)..((p.face_start + p.f_count) as usize),
                    &self.poly_face_verts,
                    sh.density,
                )
            }
            ShapeKind::Triangle | ShapeKind::Heightfield => MassData::default(),
        };
        Mass::transformed(m, sh.local)
    }

    fn mass_parts(&self, body: i32) -> Vec<MassData> {
        let mut parts = Vec::new();
        if self.sims[body as usize].body_type != BodyType::Dynamic {
            return parts;
        }
        let mut s = self.sims[body as usize].first_shape;
        while s != -1 {
            let su = s as usize;
            if (self.shapes[su].flags & ShapeFlags::SENSOR) == 0 {
                parts.push(self.shape_mass(s));
            }
            s = self.shapes[su].next;
        }
        parts
    }

    fn update_mass(&mut self, body: i32) {
        let parts = self.mass_parts(body);
        let mut sim = self.sims[body as usize];
        let total = parts
            .iter()
            .fold(F4::ZERO, |acc, part| acc + part.weight());
        self.balance(body, &mut sim, total);
        self.settle(body, &mut sim, parts.into_iter());
        self.sims[body as usize] = sim;
    }

    #[inline(always)]
    fn balance(&mut self, body: i32, sim: &mut BodySim, total: F4) {
        let old_world_center = sim.c;
        let origin = sim.c - rotate(sim.q, sim.local_center);
        sim.mass = 0.0;
        sim.inv_mass = 0.0;
        sim.local_center = V3::ZERO;
        if sim.body_type == BodyType::Dynamic
            && total.0[3].is_finite()
            && total.0[3] >= f32::MIN_POSITIVE
        {
            sim.mass = total.0[3];
            sim.inv_mass = 1.0 / total.0[3];
            sim.local_center = total.xyz() / total.0[3];
        } else if sim.body_type == BodyType::Dynamic {
            sim.mass = 1.0;
            sim.inv_mass = 1.0;
        }
        sim.c = origin + rotate(sim.q, sim.local_center);
        sim.c0 = sim.c;
        if sim.body_type == BodyType::Dynamic {
            let idx = body as usize;
            let next_v = self.states[idx].v() + self.states[idx].w().cross(sim.c - old_world_center);
            self.states[idx].set_v(next_v);
        }
    }

    #[inline(always)]
    fn settle<I: Iterator<Item = MassData>>(&mut self, body: i32, sim: &mut BodySim, parts: I) {
        sim.inv_inertia_local = M3::ZERO;
        let mut total: f32 = 0.0;
        let mut inertia = M3::ZERO;
        let parts_vec: Vec<MassData> = parts.collect();
        for p in &parts_vec {
            total += p.mass;
        }
        if total.is_finite()
            && total >= f32::MIN_POSITIVE
            && (self.states[body as usize].flags() & BodyFlags::FIXED_ROTATION) == 0
        {
            for p in &parts_vec {
                inertia += Mass::shift(p.inertia, p.mass, p.center - sim.local_center);
            }
            let scale = 1.0 / (inertia.cols[0].x + inertia.cols[1].y + inertia.cols[2].z);
            let unit = inertia * scale;
            let determinant = unit.determinant();
            if determinant.is_finite() && determinant > 1e-12 {
                let inverse = unit.inverse() * scale;
                if (inverse.cols[0].x + inverse.cols[1].y + inverse.cols[2].z).is_finite() {
                    sim.inv_inertia_local = inverse;
                }
            }
        }
        sim.min_extent = HUGE;
        sim.max_extent = 0.0;
        let mut s = sim.first_shape;
        let transform = sim.transform();
        while s != -1 {
            let (e_min, e_max) = self.shape_extent(s, sim.local_center);
            sim.min_extent = sim.min_extent.min(e_min);
            if self.shapes[s as usize].kind == ShapeKind::Poly {
                let poly = self.polys[self.shapes[s as usize].poly as usize];
                sim.min_extent = sim.min_extent.min(self.half_thickness(&poly));
            }
            sim.max_extent = sim.max_extent.max(e_max);
            self.refresh_bounds(s, transform);
            s = self.shapes[s as usize].next;
        }
        if sim.min_extent == HUGE {
            sim.min_extent = 0.0;
        }
    }

    fn half_thickness(&self, hull: &PolyData) -> f32 {
        let mut thickness = f32::INFINITY;
        let p_start = hull.plane_start as usize;
        let v_start = hull.v_start as usize;
        let v_count = hull.v_count as usize;
        for face in 0..(hull.f_count as usize) {
            let plane = self.poly_planes[p_start + face];
            let normal = plane.xyz();
            let mut depth: f32 = 0.0;
            for corner in 0..v_count {
                depth = depth.max(plane.0[3] - normal.dot(self.poly_verts[v_start + corner]));
            }
            thickness = thickness.min(depth);
        }
        thickness * 0.5
    }

    pub(crate) fn shape_extent(&self, s: i32, center: V3) -> (f32, f32) {
        shape_extent_parts(
            &self.shapes[s as usize],
            center,
            &self.polys,
            &self.poly_local_box,
            &self.poly_verts,
            &self.heightfields,
        )
    }

    #[inline(always)]
    pub(crate) fn local_bounds(&self, kind: ShapeKind, poly: i32) -> Aabb {
        local_bounds_parts(kind, poly, &self.poly_local_box, &self.heightfields)
    }

    #[inline(always)]
    pub(crate) fn shape_transform(&self, s: i32, body_xf: Transform) -> Transform {
        body_xf.mul(self.shapes[s as usize].local)
    }

    #[inline(always)]
    pub fn shape_aabb(&self, s: i32, body_xf: Transform) -> Aabb {
        let xf = self.shape_transform(s, body_xf);
        shape_bounds_parts(
            &self.shapes[s as usize],
            xf,
            &self.poly_local_box,
            &self.heightfields,
        )
    }

    #[inline(always)]
    pub(crate) fn refresh_bounds(&mut self, s: i32, body_xf: Transform) -> Aabb {
        let su = s as usize;
        let xf = body_xf.mul(self.shapes[su].local);
        let box_aabb = shape_bounds_parts(
            &self.shapes[su],
            xf,
            &self.poly_local_box,
            &self.heightfields,
        );
        self.shapes[su].world_transform = xf;
        self.shapes[su].tight = box_aabb;
        box_aabb
    }

    #[inline(always)]
    pub(crate) fn geometry_rows(&self) -> GeometryRows<'_> {
        GeometryRows {
            verts: &self.poly_verts,
            planes: &self.poly_planes,
            faces: &self.poly_faces,
            face_verts: &self.poly_face_verts,
            edges: &self.poly_edges,
        }
    }

    pub fn contact_impulse(&self, event: ContactEvent) -> f32 {
        if !self.is_live_shape(event.shape_a) || !self.is_live_shape(event.shape_b) {
            return 0.0;
        }
        let i = self.pairs.find(pair_key(event.shape_a, event.shape_b));
        if i < 0 || (i as usize) >= self.contacts.len() {
            return 0.0;
        }
        let m = &self.contacts[i as usize].manifold;
        let mut impulse: f32 = 0.0;
        for j in 0..(m.count as usize) {
            impulse += m.point(j).max_normal_impulse;
        }
        impulse
    }

    pub fn visit_contact_impulses(&self, mut visit: impl FnMut(i32, i32, f32)) {
        let mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
        for c in &self.contacts {
            if (c.flags & mask) != ContactFlags::TOUCHING {
                continue;
            }
            if !self.is_awake(c.body_a) && !self.is_awake(c.body_b) {
                continue;
            }
            let mut impulse: f32 = 0.0;
            for j in 0..(c.manifold.count as usize) {
                impulse += c.manifold.point(j).max_normal_impulse;
            }
            if impulse > 0.0 {
                visit(c.body_a, c.body_b, impulse);
            }
        }
    }

    pub fn set_mass(&mut self, body: i32, mass: Option<f32>, inertia: Option<V3>) {
        if !self.is_valid(body) || self.sims[body as usize].body_type != BodyType::Dynamic {
            return;
        }
        let idx = body as usize;
        let mut sim = self.sims[idx];
        if let Some(m) = mass
            && valid_f32(m)
            && m >= 1e-9
            && sim.mass > 0.0
        {
            let k = m / sim.mass;
            sim.mass = m;
            sim.inv_mass = 1.0 / m;
            sim.inv_inertia_local = sim.inv_inertia_local * (1.0 / k);
        }
        if let Some(i) = inertia
            && valid_v3(i)
            && i.x >= 1e-9
            && i.y >= 1e-9
            && i.z >= 1e-9
            && (self.states[idx].flags() & BodyFlags::FIXED_ROTATION) == 0
        {
            sim.inv_inertia_local = M3::from_diagonal(V3::new(1.0 / i.x, 1.0 / i.y, 1.0 / i.z));
        }
        self.sims[idx] = sim;
    }

    pub fn visit_touching(&self, body: i32, mut visit: impl FnMut(i32, V3, V3, f32)) {
        if !self.is_valid(body) {
            return;
        }
        if let Some(listed) = self.listed_contacts(body) {
            for i in listed {
                let iu = i as usize;
                if iu < self.contacts.len() {
                    self.visit_touching_contact(body, &self.contacts[iu], &mut visit);
                }
            }
            return;
        }
        for c in &self.contacts {
            self.visit_touching_contact(body, c, &mut visit);
        }
    }

    #[inline(always)]
    fn visit_touching_contact(
        &self,
        body: i32,
        c: &Contact,
        visit: &mut impl FnMut(i32, V3, V3, f32),
    ) {
        let mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
        if (c.flags & mask) != ContactFlags::TOUCHING
            || (c.body_a != body && c.body_b != body)
            || c.manifold.count <= 0
        {
            return;
        }
        let mut impulse: f32 = 0.0;
        let mut anchor = V3::ZERO;
        for j in 0..(c.manifold.count as usize) {
            let pt = c.manifold.point(j);
            impulse += pt.max_normal_impulse;
            anchor += pt.anchor_a;
        }
        anchor /= c.manifold.count as f32;
        let point = self.sims[c.body_a as usize].c + anchor;
        let n = c.manifold.normal;
        if c.body_a == body {
            visit(c.body_b, -n, point, impulse);
        } else {
            visit(c.body_a, n, point, impulse);
        }
    }

    pub fn step(&mut self, dt: f32, substeps: usize) {
        self.step_inner(dt, substeps, None);
    }

    pub fn step_with_clock<F: FnMut() -> f64>(
        &mut self,
        dt: f32,
        substeps: usize,
        mut clock: F,
    ) {
        self.step_inner(dt, substeps, Some(&mut clock));
    }

    fn step_inner(&mut self, dt: f32, substeps: usize, clock: Option<&mut dyn FnMut() -> f64>) {
        self.begin_events.clear();
        self.end_events.clear();
        self.sensor_begin_events.clear();
        self.sensor_end_events.clear();
        if !(1e-7..=1.0).contains(&dt) || self.watchdog.paused {
            return;
        }
        let start = if self.watchdog.enabled && clock.is_none() {
            Some(Instant::now())
        } else {
            None
        };
        if !self.couplings.is_empty() {
            self.advance_couplings(dt);
        }
        self.step_count += 1;
        let t0 = if self.profiling {
            Some(Instant::now())
        } else {
            None
        };
        self.update_pairs();
        let t1 = if self.profiling {
            Some(Instant::now())
        } else {
            None
        };
        self.collide();
        let t2 = if self.profiling {
            Some(Instant::now())
        } else {
            None
        };
        let awake_mask = BodyFlags::AWAKE | BodyFlags::ALIVE;
        if self.rebuild_awake || self.awake.len() == self.sims.len() {
            self.awake.clear();
            for (i, st) in self.states.iter().enumerate().take(self.sims.len()) {
                if (st.flags() & awake_mask) == awake_mask {
                    self.awake.push(i as i32);
                }
            }
            self.rebuild_awake = false;
        } else {
            self.awake.retain(|&id| self.states[id as usize].flags() & awake_mask == awake_mask);
        }
        self.awake_body_count = self.awake.len();
        if !self.awake.is_empty() {
            let clamped_substeps = substeps.clamp(1, 16);
            let pool = &self.pool;
            let max_workers = pool.max_workers();
            solve_step_with_runner(
                &self.def,
                &mut self.states,
                &mut self.sims,
                &mut self.contacts,
                &self.joints,
                &mut self.awake,
                &mut self.solved_contacts,
                &mut self.coloring,
                &mut self.joint_ws,
                &mut self.solver_ws,
                dt,
                clamped_substeps,
                max_workers,
                |workers, job, joints| {
                    let done = pool.run(workers, WorldJob::Solve(job), |shift| {
                        if let WorldJob::Solve(job) = shift.job() {
                            job.lead(joints, |task| shift.stage(task));
                        }
                    });
                    let WorldJob::Solve(done) = done else {
                        unreachable!()
                    };
                    done
                },
            );
            let t3 = if self.profiling {
                Some(Instant::now())
            } else {
                None
            };
            self.finalize(dt);
            let t4 = if self.profiling {
                Some(Instant::now())
            } else {
                None
            };
            if !self.fast.is_empty() {
                self.continuous();
            }
            let t5 = if self.profiling {
                Some(Instant::now())
            } else {
                None
            };
            if self.def.enable_sleep {
                self.sleep_islands(dt);
            }
            let t6 = if self.profiling {
                Some(Instant::now())
            } else {
                None
            };
            if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(t4), Some(t5), Some(t6)) =
                (t0, t1, t2, t3, t4, t5, t6)
            {
                self.profile.pairs = (t1 - t0).as_secs_f64() * 1e3;
                self.profile.collide = (t2 - t1).as_secs_f64() * 1e3;
                self.profile.solve = (t3 - t2).as_secs_f64() * 1e3;
                self.profile.finalize = (t4 - t3).as_secs_f64() * 1e3;
                self.profile.continuous = (t5 - t4).as_secs_f64() * 1e3;
                self.profile.sleep = (t6 - t5).as_secs_f64() * 1e3;
                self.profile.total = (t6 - t0).as_secs_f64() * 1e3;
            }
        } else if let (Some(t0), Some(t1), Some(t2)) = (t0, t1, t2) {
            self.profile = Profile {
                pairs: (t1 - t0).as_secs_f64() * 1e3,
                collide: (t2 - t1).as_secs_f64() * 1e3,
                total: (t2 - t0).as_secs_f64() * 1e3,
                ..Profile::default()
            };
        }
        if self.watchdog.enabled {
            let ms = if let Some(clock_fn) = clock {
                clock_fn()
            } else if let Some(s) = start {
                s.elapsed().as_secs_f64() * 1e3
            } else {
                0.0
            };
            self.watchdog.record(
                ms,
                self.def.limits.step_budget_ms,
                self.def.limits.watchdog_steps,
            );
        }
    }

    fn update_pairs(&mut self) {
        let count = self.move_buffer.len();
        if count == 0 {
            return;
        }
        let workers = if count >= 512 {
            self.def.workers.min(self.pool.max_workers()).max(1)
        } else {
            1
        };
        if workers == 1 {
            let mut pairs_buf = core::mem::take(self.pair_outputs[0].get_mut().unwrap());
            collect_pairs_range(
                &self.move_buffer,
                &self.shapes,
                &self.sims,
                &self.joints,
                &self.pairs,
                &self.static_tree,
                &self.dynamic_tree,
                MAX_CONTACTS,
                &mut pairs_buf,
            );
            for &s in &self.move_buffer {
                self.shapes[s as usize].flags &= !ShapeFlags::MOVED;
            }
            for &[a, b] in &pairs_buf {
                self.create_contact(a, b, pair_key(a, b));
            }
            *self.pair_outputs[0].get_mut().unwrap() = pairs_buf;
            self.move_buffer.clear();
            return;
        }
        let block_size = count.div_ceil(workers);
        for out in self.pair_outputs.iter_mut().take(workers) {
            out.get_mut().unwrap().clear();
        }
        let job = WorldJob::Pairs(PairsJob {
            moves: core::mem::take(&mut self.move_buffer),
            shapes: core::mem::take(&mut self.shapes),
            sims: core::mem::take(&mut self.sims),
            joints: core::mem::take(&mut self.joints),
            existing: core::mem::take(&mut self.pairs),
            static_tree: core::mem::take(&mut self.static_tree),
            dynamic_tree: core::mem::take(&mut self.dynamic_tree),
            outputs: core::mem::take(&mut self.pair_outputs),
            block_size,
            max_contacts: MAX_CONTACTS,
        });
        let done = self.pool.run(workers, job, |shift| shift.stage(0));
        let WorldJob::Pairs(done) = done else {
            unreachable!()
        };
        self.move_buffer = done.moves;
        self.shapes = done.shapes;
        self.sims = done.sims;
        self.joints = done.joints;
        self.pairs = done.existing;
        self.static_tree = done.static_tree;
        self.dynamic_tree = done.dynamic_tree;
        self.pair_outputs = done.outputs;
        for &s in &self.move_buffer {
            self.shapes[s as usize].flags &= !ShapeFlags::MOVED;
        }
        for b in 0..workers {
            let pairs_buf = core::mem::take(self.pair_outputs[b].get_mut().unwrap());
            for &[a, c] in &pairs_buf {
                self.create_contact(a, c, pair_key(a, c));
            }
            *self.pair_outputs[b].get_mut().unwrap() = pairs_buf;
        }
        self.move_buffer.clear();
    }

    fn create_contact(&mut self, s: i32, t: i32, key: u64) {
        if self.pairs.find(key) != -1 || self.contacts.len() >= MAX_CONTACTS {
            return;
        }
        let mut a = s;
        let mut b = t;
        if (self.shapes[a as usize].kind as u8) > (self.shapes[b as usize].kind as u8) {
            core::mem::swap(&mut a, &mut b);
        }
        let sa = self.shapes[a as usize];
        let sb = self.shapes[b as usize];
        let mut flags: u8 = 0;
        if (sa.flags & ShapeFlags::SENSOR) != 0 || (sb.flags & ShapeFlags::SENSOR) != 0 {
            flags |= ContactFlags::SENSOR;
        }
        if (sa.flags & ShapeFlags::EVENTS) != 0 || (sb.flags & ShapeFlags::EVENTS) != 0 {
            flags |= ContactFlags::EVENTS;
        }
        let c = Contact {
            shape_a: a,
            shape_b: b,
            body_a: sa.body,
            body_b: sb.body,
            flags,
            color: 0,
            friction: (sa.friction * sb.friction).sqrt(),
            restitution: sa.restitution.max(sb.restitution),
            manifold: Manifold::default(),
            sat: SatCache::default(),
        };
        let idx = self.contacts.len() as i32;
        self.pairs.insert(key, idx);
        self.contacts.push(c);
        if self.listing {
            self.contact_ends.add(c.body_a, c.body_b);
        } else if self.contacts.len() >= ContactEnds::ENOUGH {
            self.contact_ends.fill(
                self.sims.len(),
                self.contacts.iter().map(|ct| (ct.body_a, ct.body_b)),
            );
            self.listing = true;
        }
    }

    pub fn listed_contacts(&self, body: i32) -> Option<Vec<i32>> {
        if self.listing {
            self.contact_ends
                .contacts_of(body, self.contacts.len() / 16)
        } else {
            None
        }
    }

    pub(crate) fn destroy_contact(&mut self, i: usize, report: bool) {
        let c = self.contacts[i];
        if report
            && (c.flags & ContactFlags::TOUCHING) != 0
            && (c.flags & ContactFlags::EVENTS) != 0
        {
            let e = ContactEvent {
                shape_a: c.shape_a,
                shape_b: c.shape_b,
                body_a: c.body_a,
                body_b: c.body_b,
                point: self.sims[c.body_a as usize].c + c.manifold.points[0].anchor_a,
                normal: c.manifold.normal,
                speed: 0.0,
            };
            let cap = self.def.limits.max_events_per_step;
            if (c.flags & ContactFlags::SENSOR) != 0 {
                if self.sensor_end_events.len() < cap {
                    self.sensor_end_events.push(e);
                }
            } else if self.end_events.len() < cap {
                self.end_events.push(e);
            }
        }
        let last_idx = self.contacts.len() - 1;
        let last = self.contacts[last_idx];
        self.pairs.remove(pair_key(c.shape_a, c.shape_b));
        if i != last_idx {
            self.pairs
                .update(pair_key(last.shape_a, last.shape_b), i as i32);
        }
        self.contacts.swap_remove(i);
        if self.listing {
            self.contact_ends
                .remove(i, c.body_a, c.body_b, last.body_a, last.body_b);
            if self.contacts.len() < ContactEnds::FEWEST {
                self.contact_ends.clear();
                self.listing = false;
            }
        }
    }

    fn destroy_listed_contacts(&mut self, body: i32) -> bool {
        let Some(listed) = self.listed_contacts(body) else {
            return false;
        };
        for i in listed.into_iter().rev() {
            let iu = i as usize;
            let c = self.contacts[iu];
            if (c.flags & ContactFlags::TOUCHING) != 0 {
                self.wake(if c.body_a == body { c.body_b } else { c.body_a });
            }
            self.destroy_contact(iu, false);
        }
        true
    }

    fn collide(&mut self) {
        let count = self.contacts.len();
        self.collide_results.clear();
        self.collide_results.resize(count, 0);
        let workers = if count >= 256 {
            self.def.workers.min(self.pool.max_workers()).max(1)
        } else {
            1
        };
        if workers == 1 {
            self.dynamic_tree.rebuild();
            let rows = GeometryRows {
                verts: &self.poly_verts,
                planes: &self.poly_planes,
                faces: &self.poly_faces,
                face_verts: &self.poly_face_verts,
                edges: &self.poly_edges,
            };
            let scratch = &mut self.collide_workers[0].get_mut().unwrap().scratch;
            for i in 0..count {
                let c = &mut self.contacts[i];
                let flags = self.states[c.body_a as usize].flags()
                    | self.states[c.body_b as usize].flags();
                if (flags & BodyFlags::AWAKE) == 0 {
                    self.collide_results[i] = 0;
                    continue;
                }
                let mut manifold = c.manifold;
                let mut sat = c.sat;
                let res = update_contact_parts(
                    c,
                    &mut manifold,
                    &mut sat,
                    &self.shapes,
                    &self.sims,
                    &self.polys,
                    rows,
                    &self.heightfields,
                    scratch,
                );
                c.manifold = manifold;
                c.sat = sat;
                self.collide_results[i] = res;
            }
        } else {
            for worker in &mut self.collide_workers {
                let worker = worker.get_mut().unwrap();
                worker.results.clear();
                worker.manifolds.clear();
                worker.sats.clear();
            }
            let job = WorldJob::Collide(CollideJob {
                contacts: core::mem::take(&mut self.contacts),
                shapes: core::mem::take(&mut self.shapes),
                sims: core::mem::take(&mut self.sims),
                states: core::mem::take(&mut self.states),
                polys: core::mem::take(&mut self.polys),
                poly_verts: core::mem::take(&mut self.poly_verts),
                poly_planes: core::mem::take(&mut self.poly_planes),
                poly_faces: core::mem::take(&mut self.poly_faces),
                poly_face_verts: core::mem::take(&mut self.poly_face_verts),
                poly_edges: core::mem::take(&mut self.poly_edges),
                heightfields: core::mem::take(&mut self.heightfields),
                dynamic_tree: Mutex::new(core::mem::take(&mut self.dynamic_tree)),
                workers: core::mem::take(&mut self.collide_workers),
            });
            let done = self.pool.run(workers, job, |shift| shift.stage(0));
            let WorldJob::Collide(done) = done else {
                unreachable!()
            };
            self.contacts = done.contacts;
            self.shapes = done.shapes;
            self.sims = done.sims;
            self.states = done.states;
            self.polys = done.polys;
            self.poly_verts = done.poly_verts;
            self.poly_planes = done.poly_planes;
            self.poly_faces = done.poly_faces;
            self.poly_face_verts = done.poly_face_verts;
            self.poly_edges = done.poly_edges;
            self.heightfields = done.heightfields;
            self.dynamic_tree = done.dynamic_tree.into_inner().unwrap();
            self.collide_workers = done.workers;
            for worker in self.collide_workers.iter_mut().take(workers) {
                let done = worker.get_mut().unwrap();
                for &(i, res) in &done.results {
                    self.collide_results[i as usize] = res;
                }
                for (i, manifold) in &done.manifolds {
                    self.contacts[*i as usize].manifold = *manifold;
                }
                for (i, sat) in &done.sats {
                    self.contacts[*i as usize].sat = *sat;
                }
            }
        }
        let mut i = count;
        while i > 0 {
            i -= 1;
            let result = self.collide_results[i];
            if (result & CollideResult::PROCESSED) == 0 {
                continue;
            }
            if (result & CollideResult::DISJOINT) != 0 {
                self.destroy_contact(i, true);
                continue;
            }
            let body_a = self.contacts[i].body_a;
            let body_b = self.contacts[i].body_b;
            let flags = self.contacts[i].flags;
            let fa = self.states[body_a as usize].flags();
            let fb = self.states[body_b as usize].flags();
            let was_touching = (flags & ContactFlags::TOUCHING) != 0;
            let touching = (result & CollideResult::TOUCHING) != 0;
            if touching {
                self.contacts[i].flags |= ContactFlags::TOUCHING;
            } else {
                self.contacts[i].flags &= !ContactFlags::TOUCHING;
            }
            if touching != was_touching {
                if touching {
                    if (fa & BodyFlags::AWAKE) == 0 {
                        self.wake(body_a);
                    }
                    if (fb & BodyFlags::AWAKE) == 0 {
                        self.wake(body_b);
                    }
                }
                if (flags & ContactFlags::EVENTS) != 0 {
                    let c = self.contacts[i];
                    let m = c.manifold;
                    let mut speed: f32 = 0.0;
                    if touching && (c.flags & ContactFlags::SENSOR) == 0 {
                        let r_a = m.points[0].anchor_a;
                        let r_b = m.points[0].anchor_b;
                        let dv = self.states[c.body_b as usize].v()
                            + self.states[c.body_b as usize].w().cross(r_b)
                            - self.states[c.body_a as usize].v()
                            - self.states[c.body_a as usize].w().cross(r_a);
                        speed = -dv.dot(m.normal);
                    }
                    let point = if (c.flags & ContactFlags::SENSOR) != 0 {
                        self.sims[c.body_b as usize].c
                    } else {
                        self.sims[c.body_a as usize].c + m.points[0].anchor_a
                    };
                    let e = ContactEvent {
                        shape_a: c.shape_a,
                        shape_b: c.shape_b,
                        body_a: c.body_a,
                        body_b: c.body_b,
                        point,
                        normal: m.normal,
                        speed,
                    };
                    let cap = self.def.limits.max_events_per_step;
                    if (c.flags & ContactFlags::SENSOR) != 0 {
                        if touching {
                            if self.sensor_begin_events.len() < cap {
                                self.sensor_begin_events.push(e);
                            }
                        } else if self.sensor_end_events.len() < cap {
                            self.sensor_end_events.push(e);
                        }
                    } else if touching {
                        if self.begin_events.len() < cap {
                            self.begin_events.push(e);
                        }
                    } else if self.end_events.len() < cap {
                        self.end_events.push(e);
                    }
                }
            }
        }
    }

    fn finalize(&mut self, dt: f32) {
        let count = self.awake.len();
        self.finalize_results.clear();
        self.finalize_results.resize(count, 0);
        let threshold = self.def.sleep_threshold;
        let threshold_sq = threshold * threshold;
        let continuous_on = self.def.enable_continuous;
        let workers = if count >= 4096 {
            self.def.workers.min(self.pool.max_workers()).max(1)
        } else {
            1
        };
        if workers == 1 {
            for k in 0..count {
                let i = self.awake[k] as usize;
                let state = self.states[i];
                let sim = &mut self.sims[i];
                sim.c = sim.c0 + state.dp();
                sim.q = if state.dq == Quat::IDENTITY.to_f4() {
                    sim.q0
                } else {
                    (state.dq_quat() * sim.q0).normalize()
                };
                sim.force = V3::ZERO;
                sim.torque = V3::ZERO;
                let v = state.v();
                let w = state.w();
                let max_extent = sim.max_extent;
                let travels = (state.flags() & BodyFlags::KINEMATIC) != 0
                    && ((v != V3::ZERO && sim.c != sim.c0)
                        || (w != V3::ZERO
                            && state.dq != Quat::IDENTITY.to_f4()
                            && sim.q.to_f4() != sim.q0.normalize().to_f4()));
                if travels
                    || (state.flags() & BodyFlags::SLEEP_ENABLED) == 0
                    || v.len_sq() > threshold_sq
                    || w.len_sq() * max_extent * max_extent > threshold_sq
                {
                    sim.sleep_time = 0.0;
                } else {
                    sim.sleep_time += dt;
                }
                if continuous_on && (state.flags() & BodyFlags::DYNAMIC) != 0 {
                    let travel = state.dp().len() + w.len() * dt * max_extent;
                    if sim.min_extent * 0.5 < travel
                        || ((state.flags() & BodyFlags::BULLET) != 0
                            && sim.min_extent < travel * 2.0)
                    {
                        self.finalize_results[k] = 2;
                        continue;
                    }
                }
                let xf = sim.transform();
                let mut moved: u8 = 0;
                let mut s = sim.first_shape;
                while s != -1 {
                    let su = s as usize;
                    let sxf = xf.mul(self.shapes[su].local);
                    let box_aabb = shape_bounds_parts(
                        &self.shapes[su],
                        sxf,
                        &self.poly_local_box,
                        &self.heightfields,
                    );
                    self.shapes[su].world_transform = sxf;
                    self.shapes[su].tight = box_aabb;
                    if !self.shapes[su]
                        .fat
                        .contains(box_aabb.inflated(SPECULATIVE_DISTANCE))
                    {
                        moved = 1;
                    }
                    s = self.shapes[su].next;
                }
                self.finalize_results[k] = moved;
            }
        } else {
            for worker in &mut self.finalize_workers {
                let worker = worker.get_mut().unwrap();
                worker.bodies.clear();
                worker.shapes.clear();
            }
            let job = WorldJob::Finalize(FinalizeJob {
                awake: core::mem::take(&mut self.awake),
                states: core::mem::take(&mut self.states),
                sims: core::mem::take(&mut self.sims),
                shapes: core::mem::take(&mut self.shapes),
                polys: core::mem::take(&mut self.polys),
                poly_local_box: core::mem::take(&mut self.poly_local_box),
                heightfields: core::mem::take(&mut self.heightfields),
                workers: core::mem::take(&mut self.finalize_workers),
                dt,
                threshold,
                continuous_on,
            });
            let done = self.pool.run(workers, job, |shift| shift.stage(0));
            let WorldJob::Finalize(done) = done else {
                unreachable!()
            };
            self.awake = done.awake;
            self.states = done.states;
            self.sims = done.sims;
            self.shapes = done.shapes;
            self.polys = done.polys;
            self.poly_local_box = done.poly_local_box;
            self.heightfields = done.heightfields;
            self.finalize_workers = done.workers;
            for worker in self.finalize_workers.iter_mut().take(workers) {
                let guard = worker.get_mut().unwrap();
                for upd in &guard.bodies {
                    let sim = &mut self.sims[upd.body];
                    sim.c = upd.c;
                    sim.q = upd.q;
                    sim.force = V3::ZERO;
                    sim.torque = V3::ZERO;
                    sim.sleep_time = upd.sleep_time;
                    self.finalize_results[upd.k] = upd.result;
                }
                for upd in &guard.shapes {
                    let sh = &mut self.shapes[upd.shape];
                    sh.world_transform = upd.world_transform;
                    sh.tight = upd.tight;
                }
            }
        }
        self.fast.clear();
        for k in 0..count {
            let result = self.finalize_results[k];
            let body = self.awake[k];
            if result == 2 {
                self.fast.push(body);
            } else if result == 1 {
                self.update_body_aabbs(body, dt, false, true);
            }
        }
    }

    pub(crate) fn update_body_aabbs(&mut self, body: i32, dt: f32, force: bool, reuse_tight: bool) {
        let idx = body as usize;
        let xf = self.sims[idx].transform();
        let d = self.states[idx].v() * (2.0 * dt);
        let is_static = self.sims[idx].body_type == BodyType::Static;
        let mut s = self.sims[idx].first_shape;
        while s != -1 {
            let su = s as usize;
            let box_aabb = if reuse_tight {
                self.shapes[su].tight
            } else {
                self.refresh_bounds(s, xf)
            };
            if force
                || !self.shapes[su]
                    .fat
                    .contains(box_aabb.inflated(SPECULATIVE_DISTANCE))
            {
                if is_static {
                    self.shapes[su].fat = box_aabb;
                    self.static_tree.move_leaf(self.shapes[su].proxy, box_aabb);
                } else {
                    let mut fat = box_aabb.inflated(AABB_MARGIN);
                    fat.lower += d.min(V3::ZERO);
                    fat.upper += d.max(V3::ZERO);
                    self.shapes[su].fat = fat;
                    if force {
                        self.dynamic_tree.move_leaf(self.shapes[su].proxy, fat);
                    } else {
                        self.dynamic_tree.enlarge(self.shapes[su].proxy, fat);
                    }
                }
                self.mark_moved(s);
            }
            s = self.shapes[su].next;
        }
    }

    fn continuous(&mut self) {
        let count = self.fast.len();
        self.sweep_results.clear();
        self.sweep_results.resize(count, 0.0);
        let workers = if count >= 512 {
            self.def.workers.min(self.pool.max_workers()).max(1)
        } else {
            1
        };
        if workers == 1 {
            let rows = GeometryRows {
                verts: &self.poly_verts,
                planes: &self.poly_planes,
                faces: &self.poly_faces,
                face_verts: &self.poly_face_verts,
                edges: &self.poly_edges,
            };
            for k in 0..count {
                self.sweep_results[k] = sweep_body_parts(
                    self.fast[k],
                    &self.states,
                    &self.sims,
                    &self.shapes,
                    &self.joints,
                    &self.polys,
                    &self.poly_local_box,
                    rows,
                    &self.heightfields,
                    &self.static_tree,
                    &self.dynamic_tree,
                );
            }
        } else {
            if self.sweep_atomic.len() < count {
                self.sweep_atomic
                    .resize_with(count, || AtomicU32::new(0));
            }
            let job = WorldJob::Continuous(ContinuousJob {
                fast: core::mem::take(&mut self.fast),
                states: core::mem::take(&mut self.states),
                sims: core::mem::take(&mut self.sims),
                shapes: core::mem::take(&mut self.shapes),
                joints: core::mem::take(&mut self.joints),
                polys: core::mem::take(&mut self.polys),
                poly_local_box: core::mem::take(&mut self.poly_local_box),
                poly_verts: core::mem::take(&mut self.poly_verts),
                poly_planes: core::mem::take(&mut self.poly_planes),
                poly_faces: core::mem::take(&mut self.poly_faces),
                poly_face_verts: core::mem::take(&mut self.poly_face_verts),
                poly_edges: core::mem::take(&mut self.poly_edges),
                heightfields: core::mem::take(&mut self.heightfields),
                static_tree: core::mem::take(&mut self.static_tree),
                dynamic_tree: core::mem::take(&mut self.dynamic_tree),
                results: core::mem::take(&mut self.sweep_atomic),
            });
            let done = self.pool.run(workers, job, |shift| shift.stage(0));
            let WorldJob::Continuous(done) = done else {
                unreachable!()
            };
            self.fast = done.fast;
            self.states = done.states;
            self.sims = done.sims;
            self.shapes = done.shapes;
            self.joints = done.joints;
            self.polys = done.polys;
            self.poly_local_box = done.poly_local_box;
            self.poly_verts = done.poly_verts;
            self.poly_planes = done.poly_planes;
            self.poly_faces = done.poly_faces;
            self.poly_face_verts = done.poly_face_verts;
            self.poly_edges = done.poly_edges;
            self.heightfields = done.heightfields;
            self.static_tree = done.static_tree;
            self.dynamic_tree = done.dynamic_tree;
            self.sweep_atomic = done.results;
            for k in 0..count {
                self.sweep_results[k] =
                    f32::from_bits(self.sweep_atomic[k].load(Ordering::Relaxed));
            }
        }
        for k in 0..count {
            let body = self.fast[k];
            let t_min = self.sweep_results[k];
            if t_min < 1.0 {
                let idx = body as usize;
                let s0 = self.sims[idx];
                self.sims[idx].q = Quat::slerp(s0.q0, s0.q, t_min);
                self.sims[idx].c = s0.c0 + (s0.c - s0.c0) * t_min;
            }
            self.update_body_aabbs(body, 0.0, false, false);
        }
    }

    pub fn sleep_islands(&mut self, _dt: f32) {
        let mut awake_count = self.awake_body_count;
        let joints = &self.joints;
        let time_to_sleep = self.def.time_to_sleep;
        let mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
        self.awake_body_count = self.island_parent.sleep_world(
            &mut self.awake,
            &mut self.states,
            &mut self.sims,
            &self.contacts,
            &mut self.solved_contacts,
            mask,
            joints,
            &mut self.joint_ws.active_joints,
            time_to_sleep,
            |body, states, sims| {
                if sleep_world_body(body, states, sims, &mut awake_count) {
                    let idx = body as usize;
                    states[idx].set_dp(V3::ZERO);
                    states[idx].set_dq_quat(Quat::IDENTITY);
                }
            },
            |jid, states, sims| {
                let joint = joints[jid as usize];
                if joint.motor_enabled && joint.max_motor_force > 0.0 && joint.motor_speed != 0.0 {
                    let a = joint.body_a as usize;
                    let b = joint.body_b as usize;
                    if (states[a].flags() & BodyFlags::DYNAMIC) != 0 {
                        sims[a].sleep_time = 0.0;
                    }
                    if (states[b].flags() & BodyFlags::DYNAMIC) != 0 {
                        sims[b].sleep_time = 0.0;
                    }
                }
                (joint.body_a, joint.body_b)
            },
        );
    }
}

#[inline(always)]
fn clamp_f32(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() {
        x.max(lo).min(hi)
    } else {
        lo
    }
}

fn write_rows<T: Copy>(rows: &[T], storage: &mut Vec<T>, start: usize) {
    let end = start + rows.len();
    if end <= storage.len() {
        storage[start..end].copy_from_slice(rows);
    } else {
        let overlap = storage.len().saturating_sub(start);
        if overlap > 0 {
            storage[start..start + overlap].copy_from_slice(&rows[..overlap]);
        }
        storage.extend_from_slice(&rows[overlap..]);
    }
}

#[inline(always)]
pub(crate) fn wake_world_body(
    body: i32,
    states: &mut [BodyState],
    sims: &mut [BodySim],
    awake_body_count: &mut usize,
) {
    let idx = body as usize;
    if sims[idx].is_static() {
        return;
    }
    let flags = states[idx].flags();
    if (flags & BodyFlags::AWAKE) == 0 {
        states[idx].set_flags(flags | BodyFlags::AWAKE);
        *awake_body_count += 1;
    }
    sims[idx].sleep_time = 0.0;
}

#[inline(always)]
pub(crate) fn sleep_world_body(
    body: i32,
    states: &mut [BodyState],
    sims: &[BodySim],
    awake_body_count: &mut usize,
) -> bool {
    let idx = body as usize;
    if sims[idx].is_static() {
        return false;
    }
    if (states[idx].flags() & BodyFlags::AWAKE) != 0 {
        *awake_body_count = awake_body_count.saturating_sub(1);
    }
    states[idx].stop();
    true
}

#[inline(always)]
pub(crate) fn mark_shape_moved(shape: i32, shapes: &mut [ShapeData], moves: &mut Vec<i32>) {
    let su = shape as usize;
    if (shapes[su].flags & ShapeFlags::MOVED) == 0 {
        shapes[su].flags |= ShapeFlags::MOVED;
        moves.push(shape);
    }
}

#[inline(always)]
pub(crate) fn should_shapes_collide(
    a: i32,
    b: i32,
    shapes: &[ShapeData],
    sims: &[BodySim],
    joints: &[Joint],
) -> bool {
    let ia = a as usize;
    let ib = b as usize;
    let ba = shapes[ia].body;
    let bb = shapes[ib].body;
    if ba == bb {
        return false;
    }
    if (shapes[ia].category & shapes[ib].mask) == 0 || (shapes[ib].category & shapes[ia].mask) == 0
    {
        return false;
    }
    let fa = shapes[ia].flags;
    let fb = shapes[ib].flags;
    if (fa & ShapeFlags::SENSOR) != 0 && (fb & ShapeFlags::SENSOR) != 0 {
        return false;
    }
    let iba = ba as usize;
    let ibb = bb as usize;
    if !sims[iba].is_dynamic()
        && !sims[ibb].is_dynamic()
        && (((fa | fb) & ShapeFlags::SENSOR) == 0
            || !(sims[iba].is_kinematic() || sims[ibb].is_kinematic()))
    {
        return false;
    }
    let mut joint_index = sims[iba].first_joint;
    while joint_index != -1 {
        let j = joint_index as usize;
        let ja = joints[j].body_a;
        let jb = joints[j].body_b;
        if !joints[j].collide_connected && ((ja == ba && jb == bb) || (jb == ba && ja == bb)) {
            return false;
        }
        joint_index = if ja == ba {
            joints[j].next_a
        } else {
            joints[j].next_b
        };
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn collect_pairs_range(
    moves: &[i32],
    shapes: &[ShapeData],
    sims: &[BodySim],
    joints: &[Joint],
    existing: &PairMap,
    static_tree: &BoxTree,
    dynamic_tree: &BoxTree,
    max_contacts: usize,
    output: &mut Vec<[i32; 2]>,
) {
    output.clear();
    for &s in moves {
        let su = s as usize;
        if (shapes[su].flags & ShapeFlags::ALIVE) == 0 {
            continue;
        }
        let box_aabb = shapes[su].fat;
        let mut candidate = |t: i32| {
            if t == s {
                return;
            }
            let tu = t as usize;
            if (shapes[tu].flags & ShapeFlags::MOVED) != 0 && t < s && shapes[tu].tree == 1 {
                return;
            }
            if existing.find(pair_key(s, t)) != -1 {
                return;
            }
            if !should_shapes_collide(s, t, shapes, sims, joints) {
                return;
            }
            if output.len() < max_contacts {
                output.push([s, t]);
            }
        };
        dynamic_tree.visit(box_aabb, &mut candidate);
        if shapes[su].tree != 0 && !sims[shapes[su].body as usize].is_static() {
            static_tree.visit(box_aabb, &mut candidate);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_contact_parts(
    c: &Contact,
    manifold: &mut Manifold,
    sat: &mut SatCache,
    shapes: &[ShapeData],
    sims: &[BodySim],
    polys: &[PolyData],
    rows: GeometryRows<'_>,
    heightfields: &[Option<HeightfieldEntry>],
    scratch: &mut Scratch,
) -> u8 {
    let sa = &shapes[c.shape_a as usize];
    let sb = &shapes[c.shape_b as usize];
    if !sa.fat.overlaps(sb.fat) {
        return CollideResult::PROCESSED | CollideResult::DISJOINT;
    }
    if !sa.tight.inflated(SPECULATIVE_DISTANCE).overlaps(sb.tight) {
        if manifold.count != 0 {
            *manifold = Manifold::default();
        }
        return CollideResult::PROCESSED;
    }
    let xf_a = sa.world_transform;
    let xf_b = sb.world_transform;
    let lm = if sb.kind == ShapeKind::Heightfield {
        let idx = sb.poly as usize;
        if idx < heightfields.len() {
            if let Some((patch, samples)) = &heightfields[idx] {
                let samples = samples.read().unwrap();
                Collide::local_manifold(
                    sa,
                    xf_a,
                    sb,
                    xf_b,
                    polys,
                    rows,
                    Some((patch, &samples)),
                    scratch,
                    sat,
                )
            } else {
                crate::collide::LocalManifold::default()
            }
        } else {
            crate::collide::LocalManifold::default()
        }
    } else {
        Collide::local_manifold(sa, xf_a, sb, xf_b, polys, rows, None, scratch, sat)
    };
    if lm.count == 0 && manifold.count == 0 {
        return CollideResult::PROCESSED;
    }
    if (c.flags & ContactFlags::SENSOR) != 0 {
        let mut touching = false;
        for k in 0..lm.count {
            if lm.point(k).separation <= 0.0 {
                touching = true;
            }
        }
        return CollideResult::PROCESSED | if touching { CollideResult::TOUCHING } else { 0 };
    }
    let c_a = sims[c.body_a as usize].c;
    let c_b = sims[c.body_b as usize].c;
    let m = Collide::compute_contact_manifold(&lm, xf_a, c_a, c_b, manifold);
    *manifold = m;
    CollideResult::PROCESSED | if m.count > 0 { CollideResult::TOUCHING } else { 0 }
}

#[inline(always)]
fn local_bounds_parts(
    kind: ShapeKind,
    poly: i32,
    poly_local_box: &[Aabb],
    heightfields: &[Option<HeightfieldEntry>],
) -> Aabb {
    if kind == ShapeKind::Heightfield {
        let i = poly as usize;
        if i < heightfields.len()
            && let Some((patch, _)) = &heightfields[i]
        {
            return patch.bounds;
        }
        return Aabb::ZERO;
    }
    poly_local_box[poly as usize]
}

#[inline(always)]
fn shape_bounds_parts(
    sh: &ShapeData,
    xf: Transform,
    poly_local_box: &[Aabb],
    heightfields: &[Option<HeightfieldEntry>],
) -> Aabb {
    match sh.kind {
        ShapeKind::Sphere => {
            let r = V3::splat(sh.radius);
            Aabb::new(xf.p - r, xf.p + r)
        }
        ShapeKind::Capsule => {
            let axis = rotate(xf.q, V3::new(0.0, sh.half_height, 0.0));
            let a = xf.p + axis;
            let b = xf.p - axis;
            let r = V3::splat(sh.radius);
            Aabb::new(a.min(b) - r, a.max(b) + r)
        }
        ShapeKind::Poly | ShapeKind::Triangle | ShapeKind::Heightfield => {
            let box_aabb = local_bounds_parts(sh.kind, sh.poly, poly_local_box, heightfields);
            let c = xf.apply(box_aabb.center());
            let e = box_aabb.extents();
            let m = M3::from_quat(xf.q);
            let ext = m.cols[0].abs() * e.x + m.cols[1].abs() * e.y + m.cols[2].abs() * e.z;
            Aabb::new(c - ext, c + ext)
        }
    }
}

fn shape_extent_parts(
    sh: &ShapeData,
    center: V3,
    polys: &[PolyData],
    poly_local_box: &[Aabb],
    poly_verts: &[V3],
    heightfields: &[Option<HeightfieldEntry>],
) -> (f32, f32) {
    match sh.kind {
        ShapeKind::Sphere => (sh.radius, (sh.local.p - center).len() + sh.radius),
        ShapeKind::Capsule => {
            let a = sh.local.apply(V3::new(0.0, sh.half_height, 0.0));
            let b = sh.local.apply(V3::new(0.0, -sh.half_height, 0.0));
            (
                sh.radius,
                (a - center).len().max((b - center).len()) + sh.radius,
            )
        }
        ShapeKind::Heightfield => {
            let i = sh.poly as usize;
            if i < heightfields.len()
                && let Some((patch, _)) = &heightfields[i]
            {
                let box_aabb = patch.bounds;
                return (
                    0.0,
                    (sh.local.apply(box_aabb.center()) - center).len() + box_aabb.extents().len(),
                );
            }
            (0.0, 0.0)
        }
        ShapeKind::Poly | ShapeKind::Triangle => {
            let p = &polys[sh.poly as usize];
            let box_aabb = poly_local_box[sh.poly as usize];
            let e = box_aabb.extents();
            let v_start = p.v_start as usize;
            let mut far: f32 = 0.0;
            for i in 0..(p.v_count as usize) {
                far = far.max((sh.local.apply(poly_verts[v_start + i]) - center).len());
            }
            (e.x.min(e.y.min(e.z)), far)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sweep_body_parts(
    body: i32,
    states: &[BodyState],
    sims: &[BodySim],
    shapes: &[ShapeData],
    joints: &[Joint],
    polys: &[PolyData],
    poly_local_box: &[Aabb],
    rows: GeometryRows<'_>,
    heightfields: &[Option<HeightfieldEntry>],
    static_tree: &BoxTree,
    dynamic_tree: &BoxTree,
) -> f32 {
    let is_bullet = (states[body as usize].flags() & BodyFlags::BULLET) != 0;
    let s0 = sims[body as usize];
    let xf1 = Transform::new(s0.c0 - rotate(s0.q0, s0.local_center), s0.q0);
    let xf2 = s0.transform();
    let mut box_aabb = Aabb::new(V3::splat(HUGE), V3::splat(-HUGE));
    let mut any = false;
    let mut s = s0.first_shape;
    while s != -1 {
        let sh = &shapes[s as usize];
        if (sh.flags & ShapeFlags::SENSOR) == 0 {
            let a1 = shape_bounds_parts(sh, xf1.mul(sh.local), poly_local_box, heightfields);
            let a2 = shape_bounds_parts(sh, xf2.mul(sh.local), poly_local_box, heightfields);
            box_aabb = box_aabb.union(a1.union(a2));
            any = true;
        }
        s = sh.next;
    }
    if !any {
        return 1.0;
    }
    let mut t_min: f32 = 1.0;
    let mut visit = |other: i32| {
        let osh = &shapes[other as usize];
        let ob = osh.body;
        if ob == body || (osh.flags & ShapeFlags::SENSOR) != 0 {
            return;
        }
        if sims[ob as usize].body_type == BodyType::Dynamic
            && (states[ob as usize].flags() & BodyFlags::BULLET) != 0
        {
            return;
        }
        if !osh.fat.overlaps(box_aabb) {
            return;
        }
        let oxf = sims[ob as usize].transform().mul(osh.local);
        let mut s = s0.first_shape;
        while s != -1 {
            let sh = &shapes[s as usize];
            if (sh.flags & ShapeFlags::SENSOR) == 0
                && should_shapes_collide(s, other, shapes, sims, joints)
            {
                let t = time_of_impact_parts(
                    sh,
                    &s0,
                    osh,
                    oxf,
                    t_min,
                    polys,
                    poly_local_box,
                    rows,
                    heightfields,
                );
                if t < t_min {
                    t_min = t;
                }
            }
            s = sh.next;
        }
    };
    static_tree.visit(box_aabb, &mut visit);
    if is_bullet {
        dynamic_tree.visit(box_aabb, &mut visit);
    }
    t_min
}

#[allow(clippy::too_many_arguments)]
fn time_of_impact_parts(
    sh: &ShapeData,
    sim: &BodySim,
    other: &ShapeData,
    oxf: Transform,
    t_max: f32,
    polys: &[PolyData],
    poly_local_box: &[Aabb],
    rows: GeometryRows<'_>,
    heightfields: &[Option<HeightfieldEntry>],
) -> f32 {
    if other.kind == ShapeKind::Heightfield {
        let idx = other.poly as usize;
        if idx < heightfields.len()
            && let Some((patch, samples_arc)) = &heightfields[idx]
        {
            let guard = samples_arc.read().unwrap();
            return heightfield_toi_sim(sh, sim, patch, &guard, polys, rows, oxf, t_max);
        }
        return t_max;
    }
    let target = LINEAR_SLOP;
    let tolerance = 0.25 * LINEAR_SLOP;
    let whole = hf_shape_proxy(sh, polys, rows, 1.0);
    let dq = sim.q * sim.q0.conjugate();
    let turn = quat_axis_angle(dq);
    let d_angle = turn.len();
    let d_center = (sim.c - sim.c0).len();
    let extent = (sh.local.p - sim.local_center).len()
        + shape_extent_parts(
            sh,
            sh.local.p,
            polys,
            poly_local_box,
            rows.verts,
            heightfields,
        )
        .1;
    let bound = d_center + d_angle * extent;
    if !(bound > 1e-9) {
        return 1.0;
    }
    let centered = sh.kind == ShapeKind::Sphere && sh.local.p == sim.local_center;
    let pb: Proxy<'_> = hf_shape_proxy(other, polys, rows, 1.0);
    let mut t: f32 = 0.0;
    let mut size: f32 = 1.0;
    let mut pa = whole;
    let mut turning: f32 = 0.0;
    for _ in 0..30 {
        let q = Quat::slerp(sim.q0, sim.q, t);
        let c = sim.c0 + (sim.c - sim.c0) * t;
        let bxf = Transform::new(c - rotate(q, sim.local_center), q);
        let xf = bxf.mul(sh.local);
        let out = p3_distance_default(&pa, &pb, xf.inv_mul(oxf));
        let d = if out.overlap { -1.0 } else { out.distance };
        if d <= target + tolerance {
            if t > 0.0 {
                return t;
            }
            if size < 0.02 || centered {
                return 1.0;
            }
            size *= 0.7;
            pa = hf_shape_proxy(sh, polys, rows, size);
            let axis = inv_rotate(sim.q0, turn);
            turning = 0.0;
            for k in 0..pa.count() {
                let arm = sh.local.apply(pa.vertex(k)) - sim.local_center;
                turning = turning.max(axis.cross(arm).len());
            }
            continue;
        }
        let approach = if size == 1.0 {
            bound
        } else {
            0.0f32.max((sim.c - sim.c0).dot(rotate(xf.q, out.normal))) + turning
        };
        t += (d - target) / approach;
        if t >= t_max {
            return 1.0;
        }
    }
    t
}
