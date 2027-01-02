#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::PI;
use std::sync::{Arc, RwLock};

use loom_physics::heightfield::HeightSamples;
use loom_physics::islands::BodyFlags;
use loom_physics::limits::Limits;
use loom_physics::math::{F4, M3, Quat, Transform, V3, rotate};
use loom_physics::scenes::{Random, Scenes};
use loom_physics::shapes::{Geometry, HullBuilder, Mass, MassData, ShapeKind};
use loom_physics::world::World;
use loom_physics::world_types::{
    BodyDef, BodyState, BodyType, ContactFlags, JointDef, JointType, QueryShape, ShapeDef,
    ShapeFlags, WorldDef,
};

fn make_world(workers: usize) -> World {
    let mut d = WorldDef::default();
    d.workers = workers;
    let mut w = World::new(d);
    w.watchdog.enabled = false;
    w
}

fn run_steps(w: &mut World, steps: usize, hz: f32) {
    for _ in 0..steps {
        w.step(1.0 / hz, 4);
    }
}

fn assert_approx(actual: f32, expected: f32, tol: f32, msg: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{msg}: actual={actual} expected={expected} diff={} tol={tol}",
        (actual - expected).abs()
    );
}

fn quat_from_m3(m: M3) -> Quat {
    let m00 = m.cols[0].x;
    let m10 = m.cols[0].y;
    let m20 = m.cols[0].z;
    let m01 = m.cols[1].x;
    let m11 = m.cols[1].y;
    let m21 = m.cols[1].z;
    let m02 = m.cols[2].x;
    let m12 = m.cols[2].y;
    let m22 = m.cols[2].z;
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        Quat::new((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        Quat::new(0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        Quat::new((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        Quat::new((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    };
    q.normalize()
}

fn cube_corners() -> Vec<V3> {
    let mut out = Vec::with_capacity(8);
    for x in [-1.0f32, 1.0] {
        for y in [-1.0f32, 1.0] {
            for z in [-1.0f32, 1.0] {
                out.push(V3::new(x, y, z));
            }
        }
    }
    out
}

fn grid_points(x: usize, y: usize, z: usize) -> Vec<V3> {
    (0..(x * y * z))
        .map(|i| V3::new((i % x) as f32, ((i / x) % y) as f32, (i / x / y) as f32))
        .collect()
}

fn ring_points(count: usize, y: f32, radius: f32) -> Vec<V3> {
    (0..count)
        .map(|i| {
            let angle = (i as f32) / (count as f32) * 2.0 * PI;
            V3::new(angle.cos() * radius, y, angle.sin() * radius)
        })
        .collect()
}

#[test]
fn repeated_boxes_share_geometry_with_independent_shapes() {
    let mut w = make_world(1);
    let geom = Geometry::Box {
        half_extents: V3::new(0.5, 0.25, 0.75),
    };
    let first = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let first_shape = w.add_shape(first, &geom, ShapeDef::default());
    assert!(first_shape >= 0);
    let geometry_bytes = w
        .memory_report()
        .into_iter()
        .find(|(k, _)| *k == "polys")
        .unwrap()
        .1;
    w.destroy_body(first);

    let mut bodies = Vec::new();
    for i in 0..32i32 {
        let x = (i as f32) * 4.0;
        let body = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(x, 5.0, 0.0),
            Quat::IDENTITY,
        ));
        let mut shape = ShapeDef::default();
        shape.density = if i == 0 { 2.0 } else { 1.0 };
        shape.position = V3::new(0.5, 0.0, 0.0);
        shape.user_data = i;
        let id = w.add_shape(body, &geom, shape);
        assert!(id >= 0);
        assert_eq!(w.shape_user_data(id), i);
        assert_eq!(
            w.ray_cast_closest(V3::new(x + 0.5, 6.0, 0.0), V3::new(x + 0.5, 4.0, 0.0), u32::MAX)
                .map(|h| h.body),
            Some(body)
        );
        bodies.push(body);
    }
    assert_eq!(
        w.memory_report()
            .into_iter()
            .find(|(k, _)| *k == "polys")
            .unwrap()
            .1,
        geometry_bytes
    );
    assert_approx(w.mass(bodies[0]), 1.5, 1e-6, "mass 0");
    assert_approx(w.mass(bodies[1]), 0.75, 1e-6, "mass 1");
    assert_eq!(w.center(bodies[0]), V3::new(0.5, 5.0, 0.0));

    let support = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        support,
        &Geometry::Box {
            half_extents: V3::new(3.0, 0.5, 3.0),
        },
        ShapeDef::default(),
    );
    run_steps(&mut w, 120, 60.0);
    assert_approx(w.position(bodies[0]).y, 0.25, 0.02, "bodies[0].y");
    let hit = w
        .ray_cast_closest(V3::new(2.0, 1.0, 0.0), V3::new(2.0, -1.0, 0.0), u32::MAX)
        .unwrap();
    assert_eq!(hit.body, support);
    assert_approx(hit.point.y, 0.0, 1e-6, "hit.point.y");
}

#[test]
fn destroyed_hull_geometry_is_reused_once_no_shape_uses_it() {
    let mut w = make_world(1);
    let shared = Geometry::Box {
        half_extents: V3::splat(0.5),
    };
    let removed = w.create_body(BodyDef::new(BodyType::Dynamic, V3::ZERO, Quat::IDENTITY));
    let kept = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(4.0, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(removed, &shared, ShapeDef::default());
    w.add_shape(kept, &shared, ShapeDef::default());
    w.destroy_body(removed);

    let top = |w: &World, x: f32| -> f32 {
        w.ray_cast_closest(V3::new(x, 10.0, 0.0), V3::new(x, -10.0, 0.0), u32::MAX)
            .unwrap()
            .point
            .y
    };
    let respawn = |w: &mut World, h: f32| {
        let bx = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(8.0, 0.0, 0.0),
            Quat::IDENTITY,
        ));
        let prism = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(16.0, 0.0, 0.0),
            Quat::IDENTITY,
        ));
        assert!(
            w.add_shape(
                bx,
                &Geometry::Box {
                    half_extents: V3::splat(h),
                },
                ShapeDef::default(),
            ) >= 0
        );
        let corners = [V3::new(-h, -h, -h), V3::new(h, -h, -h), V3::new(0.0, -h, h)];
        let mut pts = corners.to_vec();
        for c in corners {
            pts.push(V3::new(c.x, h, c.z));
        }
        assert!(w.add_shape(prism, &Geometry::Hull { points: pts }, ShapeDef::default()) >= 0);
        assert_approx(top(w, 4.0), 0.5, 1e-4, "top 4");
        assert_approx(top(w, 8.0), h, 1e-4, "top 8");
        assert_approx(top(w, 16.0), h, 1e-4, "top 16");
        w.destroy_body(bx);
        w.destroy_body(prism);
    };
    respawn(&mut w, 1.0);
    let geometry_bytes = w
        .memory_report()
        .into_iter()
        .find(|(k, _)| *k == "polys")
        .unwrap()
        .1;
    for i in 0..64 {
        respawn(&mut w, if i % 2 == 0 { 2.0 } else { 1.0 });
    }
    assert_eq!(
        w.memory_report()
            .into_iter()
            .find(|(k, _)| *k == "polys")
            .unwrap()
            .1,
        geometry_bytes
    );
}

#[test]
fn falling_sphere_rests_on_ground() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 3.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(b, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    run_steps(&mut w, 180, 60.0);
    assert_approx(w.position(b).y, 0.5, 0.02, "sphere y");
    assert!(!w.is_awake(b));
}

#[test]
fn identity_transforms_keep_box_faces_at_their_exact_bounds() {
    let mut w = make_world(1);
    let body = w.create_body(BodyDef::default());
    let half = V3::new(1.0, 0.5, 2.0);
    let shape = w.add_shape(
        body,
        &Geometry::Box { half_extents: half },
        ShapeDef::default(),
    );
    let bounds = w.shape_aabb(shape, w.transform(body));
    assert_eq!(bounds.lower, -half);
    assert_eq!(bounds.upper, half);

    w.set_transform(body, V3::ZERO, Quat::new(0.0, 0.0, 0.0, 2.0));
    assert_eq!(w.rotation(body).to_f4(), Quat::IDENTITY.to_f4());
    assert_eq!(w.shape_aabb(shape, w.transform(body)), bounds);
}

#[test]
fn fixed_rotation_body_ignores_angular_velocity() {
    let mut w = make_world(1);
    let mut def = BodyDef::new(BodyType::Dynamic, V3::new(0.0, 3.0, 0.0), Quat::IDENTITY);
    def.gravity_scale = 0.0;
    def.fixed_rotation = true;
    def.angular_velocity = V3::new(0.0, 2.0, 0.0);
    let b = w.create_body(def);
    w.add_shape(
        b,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    assert_eq!(w.angular_velocity(b), V3::ZERO);
    w.set_angular_velocity(b, V3::new(3.0, 0.0, 0.0));
    assert_eq!(w.angular_velocity(b), V3::ZERO);
    run_steps(&mut w, 30, 60.0);
    assert_eq!(w.rotation(b).to_f4(), Quat::IDENTITY.to_f4());
}

#[test]
fn cached_contact_bounds_track_mass_changes_teleports_and_terrain_edits() {
    let mut w = make_world(1);
    let body = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(2.0, 4.0, 2.0),
        Quat::IDENTITY,
    ));
    let bx = w.add_shape(
        body,
        &Geometry::Box {
            half_extents: V3::new(0.2, 0.3, 0.4),
        },
        ShapeDef::default(),
    );
    let mut offset = ShapeDef::default();
    offset.position = V3::new(0.35, 0.13, 0.21);
    let sphere = w.add_shape(body, &Geometry::Sphere { radius: 0.3 }, offset);
    let ground = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let samples = Arc::new(RwLock::new(HeightSamples::new(vec![0.0; 25], 5, 5, 0.0)));
    let patch = w.add_heightfield(
        ground,
        Arc::clone(&samples),
        V3::splat(1.0),
        ShapeDef::default(),
        None,
    )[0];
    let check_bounds = |w: &World, shape: i32, b: i32| {
        assert_eq!(w.shapes[shape as usize].tight, w.shape_aabb(shape, w.transform(b)));
    };
    check_bounds(&w, bx, body);
    check_bounds(&w, sphere, body);
    w.set_transform(
        body,
        V3::new(2.1, 2.0, 2.2),
        Quat::from_axis_angle(0.35, V3::new(1.0, 0.0, 0.0)),
    );
    check_bounds(&w, bx, body);
    check_bounds(&w, sphere, body);
    w.set_linear_velocity(body, V3::new(0.0, -200.0, 0.0));
    run_steps(&mut w, 1, 60.0);
    check_bounds(&w, bx, body);
    check_bounds(&w, sphere, body);
    samples.write().unwrap().set_height(0.6, 12);
    w.refit_heightfield(patch);
    check_bounds(&w, patch, ground);
    w.set_transform(ground, V3::new(0.0, -0.1, 0.0), Quat::IDENTITY);
    check_bounds(&w, patch, ground);
    run_steps(&mut w, 6, 60.0);
    assert!(w.touching_contact_count() > 0);
}

#[test]
fn prepared_height_ranges_match_refits_at_signed_scale_and_tile_edges_world() {
    let heights: Vec<f32> = (0..(34 * 40))
        .map(|index| {
            let sample = ((index * 31) % 113) as i32 - 56;
            (sample as f32) / 5.0
        })
        .collect();
    let samples = Arc::new(RwLock::new(HeightSamples::new(heights, 34, 40, 0.37)));
    let ranges = samples.read().unwrap().patch_height_ranges();
    assert_eq!(ranges.len(), 4);
    let mut w = make_world(1);
    let body = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let patches = w.add_heightfield(
        body,
        samples,
        V3::new(-0.1, -2.0, 1.5),
        ShapeDef::default(),
        Some(&ranges),
    );
    for id in patches {
        let index = w.shapes[id as usize].poly as usize;
        let before = w.heightfields[index].as_ref().unwrap().0.bounds();
        w.refit_heightfield(id);
        assert_eq!(before, w.heightfields[index].as_ref().unwrap().0.bounds());
    }
}

#[test]
fn crate_balances_on_the_ridge_under_any_of_its_edges() {
    let half = V3::new(0.5, 0.4, 0.3);
    let crate_hull = HullBuilder::from_box(half);
    let mesh = Geometry::Mesh {
        vertices: vec![
            V3::new(0.0, 0.0, -3.0),
            V3::new(0.0, 0.0, 3.0),
            V3::new(-3.0, -3.0, 0.0),
            V3::new(3.0, -3.0, 0.0),
        ],
        indices: vec![0, 1, 2, 0, 3, 1],
    };
    let heightfield = Geometry::Heightfield {
        heights: vec![-3.0, 0.0, -3.0, -3.0, 0.0, -3.0],
        rows: 2,
        columns: 3,
        cell_size: V3::new(3.0, 1.0, 6.0),
    };
    let ridges = [("mesh", mesh, V3::ZERO), ("heightfield", heightfield, V3::new(-3.0, 0.0, -3.0))];
    let shapes = [
        Geometry::Box { half_extents: half },
        Geometry::Hull {
            points: crate_hull.verts.clone(),
        },
    ];
    for (name, ridge, origin) in &ridges {
        for shape in &shapes {
            for (i, edge) in crate_hull.edges.iter().enumerate() {
                let label = format!("{name}, edge {i}");
                let a = crate_hull.verts[edge.v1 as usize];
                let b = crate_hull.verts[edge.v2 as usize];
                let along = (b - a).norm_or_zero();
                let up = -(a + b).norm_or_zero();
                let mut w = make_world(1);
                let g = w.create_body(BodyDef::new(BodyType::Static, *origin, Quat::IDENTITY));
                w.add_shape(g, ridge, ShapeDef::default());
                let q = quat_from_m3(M3::from_rows(along, up, along.cross(up)));
                let body = w.create_body(BodyDef::new(
                    BodyType::Dynamic,
                    V3::new(0.0, 0.01 + (a + b).len() / 2.0, 0.0),
                    q,
                ));
                let mut sd = ShapeDef::default();
                sd.enable_events = true;
                w.add_shape(body, shape, sd);
                run_steps(&mut w, 1, 60.0);
                assert!(!w.begin_contact_events().is_empty(), "{label}");
                for event in w.begin_contact_events() {
                    assert!(event.point.len() < 0.01, "{label}: {:?}", event.point);
                }
                run_steps(&mut w, 30, 60.0);
                assert!(w.touching_contact_count() > 0, "{label}");
                w.visit_touching(body, |_, _, point, _| {
                    assert!(point.len() < 0.01, "{label}: {point:?}");
                });
                assert!(w.angular_velocity(body).len() < 0.01, "{label}");
            }
        }
    }
}

#[test]
fn tip_that_meets_an_edge_is_the_contact_point() {
    let fin = Geometry::Mesh {
        vertices: vec![V3::ZERO, V3::new(0.0, -1.0, 1.0), V3::new(0.0, -1.0, 3.0)],
        indices: vec![0, 1, 2],
    };
    let ridge = Geometry::Mesh {
        vertices: vec![
            V3::new(0.0, 0.0, -3.0),
            V3::new(0.0, 0.0, 3.0),
            V3::new(3.0, -3.0, 0.0),
        ],
        indices: vec![0, 1, 2],
    };
    let crate_geom = Geometry::Box {
        half_extents: V3::splat(0.5),
    };
    let spike = Geometry::Hull {
        points: vec![
            V3::ZERO,
            V3::new(0.5, 1.0, -1.0),
            V3::new(1.0, 1.0, -1.0),
            V3::new(0.5, 1.0, 1.0),
            V3::new(1.0, 1.0, 1.0),
        ],
    };
    let on_its_edge = BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.01 + 0.5f32.sqrt(), 0.0),
        Quat::from_axis_angle(PI / 4.0, V3::new(1.0, 0.0, 0.0)),
    );
    let on_its_tip = BodyDef::new(BodyType::Dynamic, V3::new(0.0, 0.01, 0.0), Quat::IDENTITY);
    for (ground, shape, body) in [(fin, crate_geom, on_its_edge), (ridge, spike, on_its_tip)] {
        let mut w = make_world(1);
        let g = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(g, &ground, ShapeDef::default());
        let b = w.create_body(body);
        let mut sd = ShapeDef::default();
        sd.enable_events = true;
        w.add_shape(b, &shape, sd);
        run_steps(&mut w, 1, 60.0);
        let event = *w.begin_contact_events().first().unwrap();
        assert_approx(event.normal.y.abs(), 1.0, 1e-4, "normal.y");
        assert!(event.point.len() < 0.01);
    }
}

#[test]
fn contact_follows_a_crate_that_tilts_on_a_ledge() {
    let slope = Quat::from_axis_angle(0.007, V3::new(1.0, 0.0, 0.0));
    for reach in [0.2f32, 2.0] {
        let mut w = make_world(1);
        let mut d = w.def;
        d.gravity = V3::ZERO;
        w.set_def(d);
        let ledge = vec![
            rotate(slope, V3::new(0.0, 0.0, -reach)),
            rotate(slope, V3::new(0.0, 0.0, reach)),
            V3::new(0.0, -1.0, 0.0),
        ];
        let g = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(
            g,
            &Geometry::Mesh {
                vertices: ledge,
                indices: vec![0, 1, 2],
            },
            ShapeDef::default(),
        );
        let crate_body = w.create_body(BodyDef::default());
        w.add_shape(
            crate_body,
            &Geometry::Box {
                half_extents: V3::splat(0.5),
            },
            ShapeDef::default(),
        );
        for (angle, touching) in [(0.0f32, 0.0f32), (0.009, reach.min(1.0))] {
            let tilt = Quat::from_axis_angle(angle, V3::new(1.0, 0.0, 0.0));
            w.set_transform(crate_body, rotate(tilt, V3::new(0.0, 0.5, 0.5)), tilt);
            run_steps(&mut w, 1, 60.0);
            let label = format!("reach {reach}, tilt {angle}");
            assert_eq!(w.touching_contact_count(), 1, "{label}");
            let manifold = w.contacts[0].manifold;
            let deepest = (0..(manifold.count as usize))
                .map(|i| manifold.point(i))
                .min_by(|a, b| a.separation.total_cmp(&b.separation))
                .unwrap();
            assert_approx(deepest.anchor_b.z, touching, 0.01, &label);
            assert_approx(deepest.anchor_b.y, 0.0, 0.01, &label);
        }
    }
}

#[test]
fn a_tipping_crate_stays_outside_the_box_under_it() {
    let floors: [(f32, f32); 4] = [
        (2.273314, 1.2300987),
        (2.7111936, -1.1510997),
        (2.0005965, 2.8902035),
        (1.2506356, 1.9340639),
    ];
    let blocks: [(f32, f32); 4] = [(0.35, 0.75), (0.35, 1.0), (0.4, 0.75), (0.4, 1.0)];
    let mut starts = Vec::new();
    for (y, angle) in floors {
        starts.push((
            V3::new(50.0, 0.5, 50.0),
            V3::new(0.0, y, 0.0),
            angle,
            V3::new(1.0, 0.0, 0.0),
        ));
    }
    for (x, y) in blocks {
        starts.push((
            V3::splat(0.5),
            V3::new(x, y, 0.0),
            2.6f32,
            V3::new(1.0, 0.0, 1.0),
        ));
    }
    for (ground, at, angle, axis) in starts {
        let mut w = make_world(1);
        let g = w.create_body(BodyDef::new(
            BodyType::Static,
            V3::new(0.0, -0.5, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(
            g,
            &Geometry::Box {
                half_extents: ground,
            },
            ShapeDef::default(),
        );
        let crate_body = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            at,
            Quat::from_axis_angle(angle, axis.norm_or_zero()),
        ));
        w.add_shape(
            crate_body,
            &Geometry::Box {
                half_extents: V3::splat(0.2),
            },
            ShapeDef::default(),
        );
        let mut nearest = f32::INFINITY;
        for _ in 0..240 {
            run_steps(&mut w, 1, 60.0);
            let dist = ((w.position(crate_body) - V3::new(0.0, -0.5, 0.0)).abs() - ground)
                .max(V3::ZERO)
                .len();
            nearest = nearest.min(dist);
        }
        assert!(nearest > 0.1, "{ground:?}, {at:?}, {angle}: nearest={nearest}");
    }
}

#[test]
fn refitting_heightfield_preserves_neighbours_and_shape_identity() {
    let mut w = make_world(1);
    let body = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let samples = Arc::new(RwLock::new(HeightSamples::new(vec![0.0; 194], 97, 2, 0.0)));
    let ids = w.add_heightfield(
        body,
        Arc::clone(&samples),
        V3::splat(1.0),
        ShapeDef::default(),
        None,
    );
    assert_eq!(ids.len(), 3);
    let hit = |w: &World, x: f32| {
        w.ray_cast_closest(V3::new(x, 100.0, 0.4), V3::new(x, -1.0, 0.4), u32::MAX)
    };
    for i in 0..40 {
        {
            let mut guard = samples.write().unwrap();
            for k in [48usize, 49, 145, 146] {
                guard.set_height(i as f32, k);
            }
        }
        w.refit_heightfield(ids[1]);
        let middle = hit(&w, 48.5).unwrap();
        assert_eq!(middle.shape, ids[1]);
        assert_approx(middle.point.y, i as f32, 0.0001, "middle y");
        assert_approx(hit(&w, 0.5).unwrap().point.y, 0.0, 0.0001, "left y");
        assert_approx(hit(&w, 80.5).unwrap().point.y, 0.0, 0.0001, "right y");
    }
    assert_eq!(w.polys.len(), 0);
    assert_eq!(w.shapes.len(), 3);
    w.destroy_body(body);
    assert!(hit(&w, 48.5).is_none());
    let reused = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    assert_eq!(reused, body);
    assert_eq!(
        w.add_heightfield(reused, samples, V3::splat(1.0), ShapeDef::default(), None)
            .len(),
        3
    );
    assert_approx(hit(&w, 48.5).unwrap().point.y, 39.0, 0.0001, "reused y");
}

#[test]
fn heightfield_casts_across_tiles_and_along_outer_edges_world() {
    let mut w = make_world(1);
    let ground = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(-16.0, 1.0, -16.0),
        Quat::IDENTITY,
    ));
    let columns = 36usize;
    let rows = 37usize;
    let heights: Vec<f32> = (0..(rows * columns))
        .map(|i| ((i % columns) as f32) * 0.25)
        .collect();
    w.add_shape(
        ground,
        &Geometry::Heightfield {
            heights,
            rows,
            columns,
            cell_size: V3::splat(1.0),
        },
        ShapeDef::default(),
    );
    for x in [0usize, 32, columns - 1] {
        for z in [0usize, 32, rows - 1] {
            let p = V3::new((x as f32) - 16.0, (x as f32) * 0.25 + 1.0, (z as f32) - 16.0);
            let dy = V3::new(0.0, 10.0, 0.0);
            let hit = w.ray_cast_closest(p + dy, p - dy, u32::MAX).unwrap();
            assert_approx(hit.point.y, p.y, 0.0001, "edge hit");
        }
    }
    let direction = V3::new(32.0, -8.0, 32.0);
    let center = V3::new(1.0, 5.25, 1.0);
    let from = center - direction * 0.5;
    let ray = w
        .ray_cast_closest(from, from + direction, u32::MAX)
        .unwrap();
    assert_approx(ray.fraction, 0.5, 0.0001, "ray fraction");
    let normal = V3::new(-0.25, 1.0, 0.0).normalize();
    let cases = [
        (QueryShape::Sphere { radius: 0.25 }, 0.25f32),
        (
            QueryShape::Capsule {
                half_height: 0.5,
                radius: 0.25,
            },
            0.25 + 0.5 * normal.y,
        ),
        (
            QueryShape::Box {
                half_extents: V3::splat(0.5),
            },
            0.5 * (normal.y - normal.x),
        ),
    ];
    for (shape, support) in cases {
        let hit = w
            .shape_cast(shape, Transform::new(from, Quat::IDENTITY), direction, u32::MAX)
            .unwrap();
        assert_approx(
            hit.fraction,
            0.5 + support / direction.dot(normal),
            0.001,
            "shape cast fraction",
        );
        assert!(hit.normal.dot(normal) > 0.995);
    }
}

#[test]
fn heightfield_memory_at_terrain_caps() {
    for (cells, budget) in [(256usize, 5usize), (512, 15)] {
        let mut w = make_world(1);
        let ground = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        let before = w.memory_bytes();
        let samples = Arc::new(RwLock::new(HeightSamples::new(
            vec![0.0; (cells + 1) * (cells + 1)],
            cells + 1,
            cells + 1,
            0.0,
        )));
        let patches = w.add_heightfield(ground, samples, V3::splat(1.0), ShapeDef::default(), None);
        assert_eq!(patches.len(), (cells / 32) * (cells / 32));
        assert_eq!(w.polys.len(), 0);
        assert_eq!(w.move_buffer.len(), 0);
        let bytes = w.memory_bytes() - before;
        assert!(bytes < (budget << 20), "cells {cells} bytes {bytes}");
    }
}

#[test]
fn new_and_refitted_terrain_wakes_stationary_overlapping_proxies() {
    let mut w = make_world(1);
    let ball = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(1.0, 0.5, 1.0),
        Quat::IDENTITY,
    ));
    let sphere = w.add_shape(ball, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    w.step(1.0 / 60.0, 4);
    w.sleep(ball);
    let terrain = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let samples = Arc::new(RwLock::new(HeightSamples::new(
        vec![0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        3,
        3,
        0.0,
    )));
    let patches = w.add_heightfield(
        terrain,
        Arc::clone(&samples),
        V3::splat(1.0),
        ShapeDef::default(),
        None,
    );
    assert!(w.is_awake(ball));
    assert_eq!(w.move_buffer.len(), 1);
    assert_eq!(w.move_buffer[0], sphere);
    w.step(1.0 / 60.0, 4);
    assert!(w.touching_contact_count() > 0);
    w.sleep(ball);
    samples.write().unwrap().set_height(0.05, 4);
    w.refit_heightfield(patches[0]);
    assert!(w.is_awake(ball));
    assert_eq!(w.move_buffer.len(), 1);
    assert_eq!(w.move_buffer[0], sphere);
}

#[test]
fn recreating_static_meshes_reuses_their_triangle_storage() {
    let mut w = make_world(1);
    for height in 0..8 {
        let y = height as f32;
        let body = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        let mesh = Geometry::Mesh {
            vertices: vec![V3::new(0.0, y, 0.0), V3::new(0.0, y, 1.0), V3::new(1.0, y, 0.0)],
            indices: vec![0, 1, 2],
        };
        w.add_shape(body, &mesh, ShapeDef::default());
        let hit = w
            .ray_cast_closest(V3::new(0.25, 9.0, 0.25), V3::new(0.25, -1.0, 0.25), u32::MAX)
            .unwrap();
        assert_approx(hit.point.y, y, 0.0001, "mesh y");
        assert_eq!(w.polys.len(), 1);
        assert_eq!(w.poly_verts.len(), 3);
        w.destroy_body(body);
    }
}

#[test]
fn heightfield_stack_ccd_and_deterministic_contacts() {
    let simulate = || -> Vec<u32> {
        let mut w = make_world(1);
        let ground = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(
            ground,
            &Geometry::Heightfield {
                heights: vec![1.0; 81],
                rows: 9,
                columns: 9,
                cell_size: V3::splat(1.0),
            },
            ShapeDef::default(),
        );
        let mut corners = Vec::new();
        for x in [-0.5f32, 0.5] {
            for y in [-0.5f32, 0.5] {
                for z in [-0.5f32, 0.5] {
                    corners.push(V3::new(x, y, z));
                }
            }
        }
        let shapes = [
            Geometry::Box {
                half_extents: V3::splat(0.5),
            },
            Geometry::Hull { points: corners },
            Geometry::Capsule {
                half_height: 0.25,
                radius: 0.25,
            },
        ];
        let mut bodies = Vec::new();
        for (i, shape) in shapes.iter().enumerate() {
            let b = w.create_body(BodyDef::new(
                BodyType::Dynamic,
                V3::new(3.5, 1.51 + i as f32, 3.5),
                Quat::IDENTITY,
            ));
            w.add_shape(b, shape, ShapeDef::default());
            bodies.push(b);
        }
        let mut bullet = BodyDef::new(
            BodyType::Dynamic,
            V3::new(5.0, 3.0, 5.0),
            Quat::IDENTITY,
        );
        bullet.bullet = true;
        bullet.linear_velocity.y = -250.0;
        let ball = w.create_body(bullet);
        w.add_shape(ball, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
        let mut trace = Vec::new();
        for _ in 0..240 {
            w.step(1.0 / 60.0, 4);
            assert!(w.position(ball).y > 1.15);
            for c in &w.contacts {
                let m = c.manifold;
                for k in 0..(m.count as usize) {
                    let pt = m.point(k);
                    trace.push(pt.id);
                    trace.push(pt.normal_impulse.to_bits());
                    trace.push(pt.separation.to_bits());
                }
            }
        }
        for (i, &b) in bodies.iter().enumerate() {
            assert_approx(w.position(b).y, 1.5 + i as f32, 0.05, "stack body");
        }
        assert_approx(w.position(ball).y, 1.2, 0.02, "ball y");
        assert!(!trace.is_empty());
        trace
    };
    assert_eq!(simulate(), simulate());
}

#[test]
fn small_bodies_rotate_and_land_on_a_face() {
    for size in [0.05f32, 0.1, 0.2, 1.0] {
        for density in [1.0f32, 1200.0] {
            let mut w = make_world(1);
            Scenes::ground(&mut w, 50.0);
            let tilt = Quat::from_axis_angle(0.7, V3::new(1.0, 0.3, 0.6).normalize());
            let b = w.create_body(BodyDef::new(
                BodyType::Dynamic,
                V3::new(0.0, size * 1.5, 0.0),
                tilt,
            ));
            let mut sd = ShapeDef::default();
            sd.density = density;
            w.add_shape(
                b,
                &Geometry::Box {
                    half_extents: V3::splat(size / 2.0),
                },
                sd,
            );
            assert!(
                w.inverse_angular_mass(b, V3::new(0.0, 1.0, 0.0)) > 0.0,
                "size {size} density {density}"
            );
            run_steps(&mut w, 600, 60.0);
            let q = w.rotation(b);
            let upright = rotate(q, V3::new(1.0, 0.0, 0.0))
                .y
                .abs()
                .max(rotate(q, V3::new(0.0, 1.0, 0.0)).y.abs())
                .max(rotate(q, V3::new(0.0, 0.0, 1.0)).y.abs());
            assert!(upright > 0.99, "size {size} density {density} upright {upright}");
        }
    }
}

#[test]
fn box_tower_of_20_stands() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let boxes = Scenes::tower(&mut w, 20, 0.5, 0.0);
    run_steps(&mut w, 300, 60.0);
    for (i, &b) in boxes.iter().enumerate() {
        let p = w.position(b);
        assert_approx(p.y, 0.5 + i as f32, 0.15, "tower y");
        assert!(p.x.abs() + p.z.abs() < 0.05);
    }
    assert!(w.is_sleeping());
}

#[test]
fn pyramid_of_20_rows_stands() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let boxes = Scenes::pyramid(&mut w, 20, 0.5);
    let start: Vec<V3> = boxes.iter().map(|&b| w.position(b)).collect();
    run_steps(&mut w, 240, 60.0);
    let mut worst: f32 = 0.0;
    for (k, &b) in boxes.iter().enumerate() {
        let d = w.position(b) - start[k];
        worst = worst.max(d.x.abs().max(d.z.abs()));
        assert_approx(w.position(b).y, start[k].y, 0.15, "pyramid y");
    }
    assert!(worst < 0.05);
    assert!(w.is_sleeping());
}

fn mixed_positions(workers: usize) -> Vec<u32> {
    let mut d = WorldDef::default();
    d.workers = workers;
    d.parallel_solve_bundles = 1;
    let mut w = World::new(d);
    w.watchdog.enabled = false;
    Scenes::ground(&mut w, 50.0);
    Scenes::walls(&mut w, 4.0, 3.0);
    let bodies = Scenes::mixed(&mut w, 300, 3, 12.0);
    run_steps(&mut w, 90, 60.0);
    let mut out = Vec::with_capacity(bodies.len() * 7);
    for b in bodies {
        let p = w.position(b);
        let q = w.rotation(b);
        out.extend_from_slice(&[
            p.x.to_bits(),
            p.y.to_bits(),
            p.z.to_bits(),
            q.x.to_bits(),
            q.y.to_bits(),
            q.z.to_bits(),
            q.w.to_bits(),
        ]);
    }
    out
}

#[test]
fn determinism() {
    assert_eq!(mixed_positions(1), mixed_positions(1));
}

#[test]
fn same_result_for_any_thread_count() {
    let one = mixed_positions(1);
    assert_eq!(one, mixed_positions(2));
    assert_eq!(one, mixed_positions(4));
}

fn plate_positions(workers: usize) -> Vec<u32> {
    let mut d = WorldDef::default();
    d.workers = workers;
    d.parallel_solve_bundles = 1;
    let mut w = World::new(d);
    w.watchdog.enabled = false;
    let _ = Scenes::heightfield_ground(&mut w, 32, 40.0);
    let wide = V3::new(6.0, 0.4, 6.0);
    let at = V3::new(wide.x, 4.0, 0.0);
    let mut bodies = vec![w.create_body(BodyDef::new(BodyType::Dynamic, at, Quat::IDENTITY))];
    w.add_shape(bodies[0], &Geometry::Box { half_extents: wide }, ShapeDef::default());
    for i in 0..144 {
        let at = V3::new(0.5 + (i % 12) as f32, 4.9 + (i % 5) as f32 * 0.1, (i / 12) as f32 - 5.5);
        let b = w.create_body(BodyDef::new(BodyType::Dynamic, at, Quat::IDENTITY));
        w.add_shape(b, &Geometry::Box { half_extents: V3::splat(0.4) }, ShapeDef::default());
        bodies.push(b);
    }
    let mut hinge = JointDef::new(JointType::Hinge, bodies[1], bodies[2]);
    hinge.world_anchor = Some(w.position(bodies[1]));
    w.create_joint(hinge);
    run_steps(&mut w, 90, 60.0);
    assert!(w.touching_contact_count() > 100);
    let bits = |v: V3| [v.x, v.y, v.z].map(f32::to_bits);
    bodies
        .iter()
        .flat_map(|&b| [bits(w.position(b)), bits(w.linear_velocity(b)), bits(w.angular_velocity(b))])
        .flatten()
        .collect()
}

#[test]
fn same_result_for_any_thread_count_when_one_body_has_many_contacts() {
    let one = plate_positions(1);
    assert_eq!(one, plate_positions(2));
    assert_eq!(one, plate_positions(4));
}

fn total_energy(w: &World, bodies: &[i32]) -> f32 {
    let mut e = 0.0f32;
    for &b in bodies {
        let m = w.mass(b);
        let v = w.linear_velocity(b);
        e += 0.5 * m * v.len_sq() + m * 9.81 * w.center(b).y;
    }
    e
}

#[test]
fn energy_never_grows() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let mut bodies = Vec::new();
    let mut rng = Random::new(11);
    for i in 0..40 {
        let pos = V3::new(rng.range(-3.0, 3.0), 1.0 + (i as f32) * 0.6, rng.range(-3.0, 3.0));
        let b = w.create_body(BodyDef::new(BodyType::Dynamic, pos, Quat::IDENTITY));
        if i % 2 == 0 {
            w.add_shape(
                b,
                &Geometry::Box {
                    half_extents: V3::new(0.3, 0.2, 0.4),
                },
                ShapeDef::default(),
            );
        } else {
            w.add_shape(b, &Geometry::Sphere { radius: 0.3 }, ShapeDef::default());
        }
        bodies.push(b);
    }
    let e0 = total_energy(&w, &bodies);
    let mut max_e = e0;
    for _ in 0..240 {
        w.step(1.0 / 60.0, 4);
        max_e = max_e.max(total_energy(&w, &bodies));
    }
    assert!(max_e <= e0 * 1.01);
    assert!(total_energy(&w, &bodies) < e0 * 0.9);
}

#[test]
fn bouncing_ball_never_gains_height() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let mut sd = ShapeDef::default();
    sd.restitution = 0.8;
    w.add_shape(b, &Geometry::Sphere { radius: 0.25 }, sd);
    let mut peak: f32 = 0.0;
    let mut falling = true;
    let mut last: f32 = 5.0;
    let mut peaks = Vec::new();
    for _ in 0..600 {
        w.step(1.0 / 60.0, 4);
        let y = w.position(b).y;
        peak = peak.max(y);
        if !falling && y < last {
            peaks.push(last);
            falling = true;
        }
        if falling && y > last {
            falling = false;
        }
        last = y;
    }
    assert!(peak <= 5.001);
    assert!(peaks.len() > 2);
    for k in 1..peaks.len() {
        assert!(peaks[k] <= peaks[k - 1] + 0.01);
    }
}

#[test]
fn every_shape_settles_on_box_and_mesh() {
    for use_mesh in [false, true] {
        let mut w = make_world(1);
        if use_mesh {
            let g = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
            let v = vec![
                V3::new(-10.0, 0.0, -10.0),
                V3::new(10.0, 0.0, -10.0),
                V3::new(10.0, 0.0, 10.0),
                V3::new(-10.0, 0.0, 10.0),
            ];
            assert!(
                w.add_shape(
                    g,
                    &Geometry::Mesh {
                        vertices: v,
                        indices: vec![0, 2, 1, 0, 3, 2],
                    },
                    ShapeDef::default(),
                ) >= 0
            );
        } else {
            Scenes::ground(&mut w, 50.0);
        }
        let mut rng = Random::new(5);
        let shapes = [
            Geometry::Sphere { radius: 0.4 },
            Geometry::Box {
                half_extents: V3::new(0.4, 0.3, 0.5),
            },
            Geometry::Capsule {
                half_height: 0.3,
                radius: 0.2,
            },
            Geometry::Hull {
                points: Scenes::hull_points(&mut rng, 0.5),
            },
        ];
        let mut bodies = Vec::new();
        for (i, g) in shapes.iter().enumerate() {
            let b = w.create_body(BodyDef::new(
                BodyType::Dynamic,
                V3::new((i as f32) * 2.0 - 3.0, 2.0, 0.0),
                Quat::from_axis_angle(0.3, V3::new(0.0, 0.0, 1.0)),
            ));
            assert!(w.add_shape(b, g, ShapeDef::default()) >= 0);
            bodies.push(b);
        }
        run_steps(&mut w, 360, 60.0);
        for b in bodies {
            assert!(w.center(b).y > 0.1, "mesh {use_mesh}");
            assert!(w.center(b).y < 0.8, "mesh {use_mesh}");
            assert!(w.linear_velocity(b).len() < 0.1, "mesh {use_mesh}");
        }
    }
}

#[test]
fn box_on_heightfield_stays() {
    let mut w = make_world(1);
    let _ = Scenes::heightfield_ground(&mut w, 16, 16.0);
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.3, 2.0, 0.2),
        Quat::IDENTITY,
    ));
    w.add_shape(
        b,
        &Geometry::Box {
            half_extents: V3::splat(0.4),
        },
        ShapeDef::default(),
    );
    run_steps(&mut w, 300, 60.0);
    assert!(w.center(b).y > -0.6);
    assert!(w.center(b).y < 1.2);
}

#[test]
fn ball_joint_pendulum_keeps_length() {
    let mut w = make_world(1);
    let anchor = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let bob = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(2.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(bob, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
    let mut jd = JointDef::new(JointType::Ball, anchor, bob);
    jd.world_anchor = Some(V3::new(0.0, 5.0, 0.0));
    assert!(w.create_joint(jd) >= 0);
    let mut max_err: f32 = 0.0;
    for _ in 0..300 {
        w.step(1.0 / 60.0, 4);
        max_err = max_err.max(((w.position(bob) - V3::new(0.0, 5.0, 0.0)).len() - 2.0).abs());
    }
    assert!(max_err < 0.03);
    assert!(w.position(bob).y < 5.0);
}

#[test]
fn joint_hertz_sets_how_fast_a_joint_closes() {
    let gap = |configure: &dyn Fn(&mut WorldDef)| -> f32 {
        let mut w = make_world(1);
        let mut def = w.def;
        def.gravity = V3::ZERO;
        configure(&mut def);
        w.set_def(def);
        let a = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        let b = w.create_body(BodyDef::default());
        w.add_shape(b, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
        w.create_joint(JointDef::new(JointType::Ball, a, b));
        let rot = w.rotation(b);
        w.set_transform(b, V3::new(0.5, 0.0, 0.0), rot);
        run_steps(&mut w, 10, 60.0);
        w.position(b).len()
    };
    assert!(gap(&|_| {}) < 0.02);
    assert!(gap(&|d| d.joint_hertz = 2.0) > 0.3);
    assert!(gap(&|d| d.contact_hertz = 2.0) < 0.02);
}

#[test]
fn hinge_limit_and_motor() {
    let mut w = make_world(1);
    let anchor = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let arm = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(1.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        arm,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.1, 0.1),
        },
        ShapeDef::default(),
    );
    let mut jd = JointDef::new(JointType::Hinge, anchor, arm);
    jd.world_anchor = Some(V3::new(0.0, 5.0, 0.0));
    jd.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    jd.enable_limit = true;
    jd.lower = -0.5;
    jd.upper = 0.5;
    let j = w.create_joint(jd);
    let mut min_angle: f32 = 0.0;
    for _ in 0..240 {
        w.step(1.0 / 60.0, 4);
        min_angle = min_angle.min(w.hinge_angle(j));
        let axis = rotate(w.rotation(arm), V3::new(0.0, 0.0, 1.0));
        assert!(axis.z > 0.999);
    }
    assert_approx(min_angle, -0.5, 0.05, "min_angle");
    assert_approx((w.center(arm) - V3::new(0.0, 5.0, 0.0)).len(), 1.0, 0.02, "arm len");

    let mut w2 = make_world(1);
    let base = w2.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let wheel = w2.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 3.0, 0.0),
        Quat::IDENTITY,
    ));
    w2.add_shape(
        wheel,
        &Geometry::Box {
            half_extents: V3::new(0.5, 0.5, 0.1),
        },
        ShapeDef::default(),
    );
    let mut md = JointDef::new(JointType::Hinge, base, wheel);
    md.world_anchor = Some(V3::new(0.0, 3.0, 0.0));
    md.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    md.enable_motor = true;
    md.motor_speed = 3.0;
    md.max_motor_force = 1000.0;
    w2.create_joint(md);
    run_steps(&mut w2, 120, 60.0);
    assert_approx(w2.angular_velocity(wheel).z, 3.0, 0.05, "wheel speed");
    assert_approx((w2.center(wheel) - V3::new(0.0, 3.0, 0.0)).len(), 0.0, 0.01, "wheel pos");
}

#[test]
fn fixed_joint_holds_bodies_together() {
    let mut w = make_world(1);
    let a = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(1.5, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        b,
        &Geometry::Box {
            half_extents: V3::new(0.5, 0.2, 0.2),
        },
        ShapeDef::default(),
    );
    let mut jd = JointDef::new(JointType::Fixed, a, b);
    jd.world_anchor = Some(V3::new(1.0, 5.0, 0.0));
    w.create_joint(jd);
    run_steps(&mut w, 240, 60.0);
    assert_approx(w.position(b).y, 5.0, 0.05, "fixed y");
    assert!(w.rotation(b).real().abs() > 0.995);
}

#[test]
fn shape_added_after_a_joint_keeps_the_anchor_on_the_body() {
    for jt in [
        JointType::Ball,
        JointType::Hinge,
        JointType::Fixed,
        JointType::Slider,
    ] {
        let mut w = make_world(1);
        let mut def = w.def;
        def.gravity = V3::ZERO;
        w.set_def(def);
        let a = w.create_body(BodyDef::new(
            BodyType::Static,
            V3::new(0.0, 5.0, 0.0),
            Quat::IDENTITY,
        ));
        let b = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(1.0, 5.0, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(
            b,
            &Geometry::Box {
                half_extents: V3::splat(0.2),
            },
            ShapeDef::default(),
        );
        let mut jd = JointDef::new(jt, a, b);
        jd.world_anchor = Some(V3::new(0.0, 5.0, 0.0));
        let joint = w.create_joint(jd);
        let mut side = ShapeDef::default();
        side.position = V3::new(2.0, 1.0, 0.0);
        w.add_shape(
            b,
            &Geometry::Box {
                half_extents: V3::splat(0.2),
            },
            side,
        );
        assert_approx(w.slider_translation(joint), 0.0, 1e-5, &format!("{jt:?}"));
        run_steps(&mut w, 60, 60.0);
        assert!(
            (w.position(b) - V3::new(1.0, 5.0, 0.0)).len() < 1e-3,
            "{jt:?}"
        );
    }
}

#[test]
fn slider_stays_on_axis_within_limits() {
    let mut w = make_world(1);
    let a = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        b,
        &Geometry::Box {
            half_extents: V3::splat(0.2),
        },
        ShapeDef::default(),
    );
    let mut jd = JointDef::new(JointType::Slider, a, b);
    jd.world_anchor = Some(V3::new(0.0, 5.0, 0.0));
    jd.world_axis = Some(V3::new(1.0, -1.0, 0.0).norm_or_zero());
    jd.enable_limit = true;
    jd.lower = -1.0;
    jd.upper = 2.0;
    let j = w.create_joint(jd);
    w.set_linear_velocity(b, V3::new(0.0, 0.0, 3.0));
    run_steps(&mut w, 240, 60.0);
    assert_approx(w.slider_translation(j), 2.0, 0.05, "slider trans");
    assert_approx(w.position(b).z, 0.0, 0.02, "slider z");
    let expected = V3::new(0.0, 5.0, 0.0) + V3::new(1.0, -1.0, 0.0).norm_or_zero() * 2.0;
    assert!((w.position(b) - expected).len() < 0.06);
}

#[test]
fn distance_joint_and_spring() {
    let mut w = make_world(1);
    let a = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 3.0, 1.0),
        Quat::IDENTITY,
    ));
    w.add_shape(b, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
    let mut jd = JointDef::new(JointType::Distance, a, b);
    jd.world_anchor = Some(V3::new(0.0, 5.0, 0.0));
    jd.world_anchor_b = Some(V3::new(0.0, 3.0, 1.0));
    w.create_joint(jd);
    let length = V3::new(0.0, -2.0, 1.0).len();
    let mut max_err: f32 = 0.0;
    for _ in 0..240 {
        w.step(1.0 / 60.0, 4);
        max_err = max_err.max(((w.position(b) - V3::new(0.0, 5.0, 0.0)).len() - length).abs());
    }
    assert!(max_err < 0.02);

    let mut w2 = make_world(1);
    let mut def = w2.def;
    def.gravity = V3::ZERO;
    w2.set_def(def);
    let s = w2.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let m = w2.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(3.0, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    w2.add_shape(m, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
    let mut sd = JointDef::new(JointType::Distance, s, m);
    sd.world_anchor = Some(V3::ZERO);
    sd.world_anchor_b = Some(V3::new(3.0, 0.0, 0.0));
    sd.length = 2.0;
    sd.enable_spring = true;
    sd.hertz = 1.0;
    sd.damping_ratio = 0.1;
    w2.create_joint(sd);
    let mut min_x: f32 = 10.0;
    let mut max_x: f32 = 0.0;
    for _ in 0..120 {
        w2.step(1.0 / 60.0, 4);
        min_x = min_x.min(w2.position(m).x);
        max_x = max_x.max(w2.position(m).x);
    }
    assert!(min_x < 1.6);
    assert!(max_x > 2.9);
    run_steps(&mut w2, 900, 60.0);
    assert_approx(w2.position(m).x, 2.0, 0.1, "spring rest");
}

#[test]
fn ray_inside_capsule_skips_internal_cap_surfaces() {
    let mut w = make_world(1);
    let body = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        body,
        &Geometry::Capsule {
            half_height: 2.0,
            radius: 0.5,
        },
        ShapeDef::default(),
    );
    for sign in [-1.0f32, 1.0] {
        let end = V3::new(0.0, sign * 4.0, 0.0);
        assert!(w.ray_cast_closest(V3::ZERO, end, u32::MAX).is_none());
        let hit = w.ray_cast_closest(end, V3::ZERO, u32::MAX).unwrap();
        assert_approx(hit.point.y, sign * 2.5, 1e-5, "cap point");
        assert_approx(hit.normal.y, sign, 1e-5, "cap normal");
    }
}

#[test]
fn long_rays_resolve_sphere_and_capsule_silhouettes() {
    let cases = [
        (Geometry::Sphere { radius: 1.0 }, 0.0f32),
        (
            Geometry::Capsule {
                half_height: 2.0,
                radius: 1.0,
            },
            2.0f32,
        ),
    ];
    for (geometry, center_y) in cases {
        let mut w = make_world(1);
        let body = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(body, &geometry, ShapeDef::default());
        let cast = |y: f32, z: f32| {
            w.ray_cast_closest(V3::new(-1024.0, y, z), V3::new(1024.0, y, z), u32::MAX)
        };
        assert!(cast(center_y + 0.75, 0.75).is_none());
        let hit = cast(center_y + 0.75, 0.5).unwrap();
        let x = -0.1875f32.sqrt();
        assert_approx(hit.point.x, x, 1e-5, "hit x");
        assert_approx(hit.normal.x, x, 1e-5, "normal x");
        if center_y > 0.0 {
            let side = cast(0.0, 0.875).unwrap();
            let side_x = -(1.0 - 0.875f32 * 0.875).sqrt();
            assert_approx(side.point.x, side_x, 1e-5, "side x");
            assert_approx(side.normal.x, side_x, 1e-5, "side normal x");
        }
    }
}

#[test]
fn round_rays_keep_start_and_end_conventions() {
    let shapes = [
        Geometry::Sphere { radius: 1.0 },
        Geometry::Capsule {
            half_height: 2.0,
            radius: 1.0,
        },
    ];
    for shape in shapes {
        let mut w = make_world(1);
        let b = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(b, &shape, ShapeDef::default());
        assert!(w.ray_cast_closest(V3::ZERO, V3::new(2.0, 0.0, 0.0), u32::MAX).is_none());
        assert!(w
            .ray_cast_closest(V3::new(-2.0, 0.0, 0.0), V3::new(-1.0, 0.0, 0.0), u32::MAX)
            .is_none());
        assert_eq!(
            w.ray_cast_closest(V3::new(-1.0, 0.0, 0.0), V3::ZERO, u32::MAX)
                .map(|h| h.fraction),
            Some(0.0)
        );
        assert_eq!(
            w.ray_cast_closest(V3::new(-2.0, 0.0, 1.0), V3::new(2.0, 0.0, 1.0), u32::MAX)
                .map(|h| h.fraction),
            Some(0.5)
        );
    }
}

#[test]
fn a_ray_just_past_a_box_corner_misses() {
    let mut w = make_world(1);
    let b = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let shape = Geometry::Box {
        half_extents: V3::splat(1.0),
    };
    w.add_shape(b, &shape, ShapeDef::default());
    let start = V3::new(-1024.0, 0.0, -1022.0);
    let cast = |z| w.ray_cast_closest(start, V3::new(1024.0, 0.0, z), u32::MAX);
    assert!(cast(1026.0001).is_none());
    assert_eq!(cast(1026.0).unwrap().point, V3::new(-1.0, 0.0, 1.0));
    let hit = cast(1025.9999).unwrap();
    assert!(hit.point.z < 1.0);
}

#[test]
fn box_and_hull_rays_keep_start_and_end_conventions() {
    let wedge = vec![
        V3::new(-1.0, -1.0, -1.0),
        V3::new(-1.0, 1.0, -1.0),
        V3::new(-1.0, 0.0, 1.0),
        V3::new(1.0, -1.0, -1.0),
        V3::new(1.0, 1.0, -1.0),
        V3::new(1.0, 0.0, 1.0),
    ];
    let shapes = [
        Geometry::Box {
            half_extents: V3::splat(1.0),
        },
        Geometry::Hull { points: wedge },
    ];
    for shape in shapes {
        let mut w = make_world(1);
        let b = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        w.add_shape(b, &shape, ShapeDef::default());
        assert!(w.ray_cast_closest(V3::ZERO, V3::new(2.0, 0.0, 0.0), u32::MAX).is_none());
        assert!(w
            .ray_cast_closest(V3::new(-2.0, 0.0, 0.0), V3::new(-1.0, 0.0, 0.0), u32::MAX)
            .is_none());
        assert!(w
            .ray_cast_closest(V3::new(-1.0, 0.0, 0.0), V3::new(-2.0, 0.0, 0.0), u32::MAX)
            .is_none());
        assert!(w
            .ray_cast_closest(V3::new(-1.0, 0.0, 0.0), V3::new(-1.0, 0.25, 0.0), u32::MAX)
            .is_none());
        let hit = w.ray_cast_closest(V3::new(-1.0, 0.0, 0.0), V3::new(2.0, 0.0, 0.0), u32::MAX);
        assert_eq!(hit.map(|h| h.fraction), Some(0.0));
        assert_eq!(hit.map(|h| h.point), Some(V3::new(-1.0, 0.0, 0.0)));
        assert_eq!(hit.map(|h| h.normal), Some(V3::new(-1.0, 0.0, 0.0)));
    }
}

#[test]
fn ray_from_the_top_of_a_tiled_floor_stops_at_the_floor() {
    let mut w = make_world(1);
    for x in [-1.0f32, 1.0] {
        let tile = w.create_body(BodyDef::new(
            BodyType::Static,
            V3::new(x, -0.5, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(
            tile,
            &Geometry::Box {
                half_extents: V3::new(1.0, 0.5, 1.0),
            },
            ShapeDef::default(),
        );
    }
    let buried = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, -4.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(buried, &Geometry::Sphere { radius: 2.0 }, ShapeDef::default());
    for x in [-1.0f32, 0.0, 1.0] {
        let down = w.ray_cast_closest(V3::new(x, 0.0, 0.0), V3::new(x, -5.0, 0.0), u32::MAX);
        assert_eq!(down.map(|h| h.fraction), Some(0.0));
        assert_eq!(down.map(|h| h.normal), Some(V3::new(0.0, 1.0, 0.0)));
        assert!(w
            .ray_cast_closest(V3::new(x, 0.0, 0.0), V3::new(x, 5.0, 0.0), u32::MAX)
            .is_none());
    }
    assert!(w
        .ray_cast_closest(V3::new(-2.0, 0.0, 0.0), V3::new(0.0, 2.0, 0.0), u32::MAX)
        .is_none());
}

#[test]
fn ray_cast_hits_closest() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let near = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 1.0, 3.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        near,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    let far = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 1.0, 6.0),
        Quat::IDENTITY,
    ));
    w.add_shape(far, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    let cap = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(4.0, 1.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        cap,
        &Geometry::Capsule {
            half_height: 0.5,
            radius: 0.25,
        },
        ShapeDef::default(),
    );
    w.step(1.0 / 60.0, 4);
    let hit = w
        .ray_cast_closest(V3::new(0.0, 1.0, 0.0), V3::new(0.0, 1.0, 10.0), u32::MAX)
        .unwrap();
    assert_eq!(hit.body, near);
    assert_approx(hit.point.z, 2.5, 1e-3, "near z");
    assert_approx(hit.normal.z, -1.0, 1e-3, "near normal");
    let down = w
        .ray_cast_closest(V3::new(10.0, 5.0, 10.0), V3::new(10.0, -5.0, 10.0), u32::MAX)
        .unwrap();
    assert_approx(down.point.y, 0.0, 1e-3, "down y");
    let side = w
        .ray_cast_closest(V3::new(0.0, 1.2, 0.0), V3::new(8.0, 1.2, 0.0), u32::MAX)
        .unwrap();
    assert_eq!(side.body, cap);
    assert_approx(side.point.x, 3.75, 1e-3, "side x");
    assert!(w
        .ray_cast_closest(V3::new(0.0, 5.0, 0.0), V3::new(0.0, 9.0, 0.0), u32::MAX)
        .is_none());
}

#[test]
fn overlap_reuses_results_and_sorts_both_trees() {
    let mut w = World::new(WorldDef::new(V3::ZERO));
    let mut expected = Vec::new();
    for (index, bt) in [BodyType::Static, BodyType::Dynamic, BodyType::Static]
        .into_iter()
        .enumerate()
    {
        let b = w.create_body(BodyDef::new(
            bt,
            V3::new((index as f32) - 1.0, 0.0, 0.0),
            Quat::IDENTITY,
        ));
        let mut def = ShapeDef::default();
        def.category = if index == 1 { 2 } else { 1 };
        expected.push(w.add_shape(b, &Geometry::Sphere { radius: 0.25 }, def));
    }
    let query = QueryShape::Sphere { radius: 2.0 };
    let mut results = vec![999];
    w.overlap(query, Transform::new(V3::ZERO, Quat::IDENTITY), u32::MAX, &mut results);
    assert_eq!(results, expected);
    w.overlap(query, Transform::new(V3::ZERO, Quat::IDENTITY), 1, &mut results);
    assert_eq!(results, vec![expected[0], expected[2]]);
    w.overlap(
        query,
        Transform::new(V3::new(0.0, 10.0, 0.0), Quat::IDENTITY),
        u32::MAX,
        &mut results,
    );
    assert!(results.is_empty());
}

#[test]
fn shape_cast_and_overlap() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let bx = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 0.5, 5.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        bx,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    w.step(1.0 / 60.0, 4);
    let hit = w
        .shape_cast(
            QueryShape::Sphere { radius: 0.25 },
            Transform::new(V3::new(0.0, 0.5, 0.0), Quat::IDENTITY),
            V3::new(0.0, 0.0, 10.0),
            u32::MAX,
        )
        .unwrap();
    assert_eq!(hit.body, bx);
    assert_approx(hit.fraction, 0.425, 0.002, "sphere cast");
    let drop = w
        .shape_cast(
            QueryShape::Box {
                half_extents: V3::splat(0.5),
            },
            Transform::new(V3::new(10.0, 5.0, 10.0), Quat::IDENTITY),
            V3::new(0.0, -10.0, 0.0),
            u32::MAX,
        )
        .unwrap();
    assert_approx(drop.fraction, 0.45, 0.002, "box cast");
    let mut found = Vec::new();
    w.overlap(
        QueryShape::Sphere { radius: 0.2 },
        Transform::new(V3::new(0.0, 0.9, 5.0), Quat::IDENTITY),
        u32::MAX,
        &mut found,
    );
    let found_bodies: Vec<i32> = found.iter().map(|&s| w.shape_body(s)).collect();
    assert_eq!(found_bodies, vec![bx]);
    w.overlap(
        QueryShape::Sphere { radius: 0.2 },
        Transform::new(V3::new(0.0, 3.0, 0.0), Quat::IDENTITY),
        u32::MAX,
        &mut found,
    );
    assert!(found.is_empty());
}

#[test]
fn fast_bodies_do_not_tunnel() {
    let mut w = make_world(1);
    let wall = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 0.0, 10.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        wall,
        &Geometry::Box {
            half_extents: V3::new(5.0, 5.0, 0.05),
        },
        ShapeDef::default(),
    );
    let tri = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        tri,
        &Geometry::Mesh {
            vertices: vec![
                V3::new(-5.0, -5.0, -10.0),
                V3::new(5.0, -5.0, -10.0),
                V3::new(0.0, 5.0, -10.0),
            ],
            indices: vec![0, 1, 2],
        },
        ShapeDef::default(),
    );
    let mut def = w.def;
    def.gravity = V3::ZERO;
    w.set_def(def);
    let ball = w.create_body(BodyDef::default());
    w.add_shape(ball, &Geometry::Sphere { radius: 0.1 }, ShapeDef::default());
    w.set_linear_velocity(ball, V3::new(0.0, 0.0, 300.0));
    let bx = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(1.0, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        bx,
        &Geometry::Box {
            half_extents: V3::splat(0.1),
        },
        ShapeDef::default(),
    );
    w.set_linear_velocity(bx, V3::new(0.0, 0.0, -250.0));
    for _ in 0..60 {
        w.step(1.0 / 60.0, 4);
        assert!(w.position(ball).z < 10.0);
        assert!(w.position(bx).z > -10.0);
    }
}

#[test]
fn contact_and_sensor_events() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let sensor_body = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, 2.0, 0.0),
        Quat::IDENTITY,
    ));
    let mut sensor_def = ShapeDef::default();
    sensor_def.is_sensor = true;
    w.add_shape(
        sensor_body,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.5, 1.0),
        },
        sensor_def,
    );
    let b = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 4.0, 0.0),
        Quat::IDENTITY,
    ));
    let mut b_def = ShapeDef::default();
    b_def.enable_events = true;
    w.add_shape(b, &Geometry::Sphere { radius: 0.3 }, b_def);
    let mut begins = 0usize;
    let mut sensor_begins = 0usize;
    let mut sensor_ends = 0usize;
    let mut speed: f32 = 0.0;
    for _ in 0..180 {
        w.step(1.0 / 60.0, 4);
        for e in w.begin_contact_events() {
            begins += 1;
            speed = speed.max(e.speed);
        }
        sensor_begins += w.sensor_begin_events().len();
        sensor_ends += w.sensor_end_events().len();
    }
    assert_eq!(begins, 1);
    assert!(speed > 5.0);
    assert_eq!(sensor_begins, 1);
    assert_eq!(sensor_ends, 1);
}

#[test]
fn static_shape_added_over_a_sleeping_body_touches_it() {
    for sensor in [false, true] {
        let mut w = make_world(1);
        Scenes::ground(&mut w, 50.0);
        let b = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(0.0, 0.5, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(b, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
        run_steps(&mut w, 240, 60.0);
        assert!(!w.is_awake(b));
        let area = w.create_body(BodyDef::new(
            BodyType::Static,
            V3::new(0.0, 0.5, 0.0),
            Quat::IDENTITY,
        ));
        let mut sd = ShapeDef::default();
        sd.is_sensor = sensor;
        sd.enable_events = true;
        w.add_shape(
            area,
            &Geometry::Box {
                half_extents: V3::splat(0.25),
            },
            sd,
        );
        w.step(1.0 / 60.0, 4);
        let count = if sensor {
            w.sensor_begin_events().len()
        } else {
            w.begin_contact_events().len()
        };
        assert_eq!(count, 1, "sensor {sensor}");
    }
}

#[test]
fn static_sensor_moved_over_a_sleeping_body_reports_its_entry_and_exit() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let ball = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.5, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(ball, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    let zone = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(20.0, 0.5, 0.0),
        Quat::IDENTITY,
    ));
    let mut sd = ShapeDef::default();
    sd.is_sensor = true;
    w.add_shape(
        zone,
        &Geometry::Box {
            half_extents: V3::splat(0.25),
        },
        sd,
    );
    run_steps(&mut w, 240, 60.0);
    assert!(!w.is_awake(ball));
    w.set_transform(zone, V3::new(0.0, 0.5, 0.0), Quat::IDENTITY);
    run_steps(&mut w, 1, 60.0);
    assert_eq!(
        w.sensor_begin_events()
            .iter()
            .map(|e| e.body_a)
            .collect::<Vec<_>>(),
        vec![ball]
    );
    run_steps(&mut w, 240, 60.0);
    assert!(!w.is_awake(ball));
    w.set_transform(zone, V3::new(20.0, 0.5, 0.0), Quat::IDENTITY);
    run_steps(&mut w, 1, 60.0);
    assert_eq!(
        w.sensor_end_events()
            .iter()
            .map(|e| e.body_a)
            .collect::<Vec<_>>(),
        vec![ball]
    );
}

#[test]
fn capsule_rests_on_a_nearly_parallel_capsule_without_sinking_or_drifting() {
    for degrees in [-5.0f32, -3.0, 0.0, 3.0, 5.0, 8.0] {
        let mut w = make_world(1);
        let sideways = Quat::from_axis_angle(PI / 2.0, V3::new(0.0, 0.0, 1.0));
        let lower = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, sideways));
        w.add_shape(
            lower,
            &Geometry::Capsule {
                half_height: 1.0,
                radius: 0.1,
            },
            ShapeDef::default(),
        );
        let turned = Quat::from_axis_angle(degrees * PI / 180.0, V3::new(0.0, 1.0, 0.0)) * sideways;
        let upper = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(0.0, 0.201, 0.0),
            turned,
        ));
        w.add_shape(
            upper,
            &Geometry::Capsule {
                half_height: 1.0,
                radius: 0.1,
            },
            ShapeDef::default(),
        );
        run_steps(&mut w, 30, 60.0);
        assert_approx(w.position(upper).y, 0.2, 0.002, &format!("{degrees} deg y"));
        assert_approx(w.position(upper).z, 0.0, 0.0005, &format!("{degrees} deg z"));
    }
}

#[test]
fn platform_put_to_sleep_while_moving_still_holds_its_rider_at_the_surface() {
    let mut w = make_world(1);
    let platform = w.create_body(BodyDef::new(BodyType::Kinematic, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        platform,
        &Geometry::Box {
            half_extents: V3::new(5.0, 0.5, 5.0),
        },
        ShapeDef::default(),
    );
    let rider = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        rider,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    w.set_linear_velocity(platform, V3::new(0.0, -2.0, 0.0));
    run_steps(&mut w, 30, 60.0);
    w.sleep(platform);
    run_steps(&mut w, 240, 60.0);
    assert_approx(
        w.position(rider).y,
        w.position(platform).y + 1.0,
        0.005,
        "rider y",
    );
}

#[test]
fn contact_and_sensor_end_events_respect_the_per_step_limit() {
    let mut w = make_world(1);
    let mut def = w.def;
    def.gravity = V3::ZERO;
    def.limits.max_events_per_step = 1;
    w.set_def(def);
    let sensor = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let mut sensor_def = ShapeDef::default();
    sensor_def.is_sensor = true;
    w.add_shape(
        sensor,
        &Geometry::Box {
            half_extents: V3::splat(1.5),
        },
        sensor_def,
    );
    let solid = w.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(10.0, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    let mut solid_def = ShapeDef::default();
    solid_def.enable_events = true;
    w.add_shape(
        solid,
        &Geometry::Box {
            half_extents: V3::splat(1.5),
        },
        solid_def,
    );
    for x in [-1.0f32, 0.0, 1.0] {
        let a = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(x, 0.0, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(a, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
        let b = w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(10.0 + x, 0.0, 0.0),
            Quat::IDENTITY,
        ));
        w.add_shape(b, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default());
    }
    w.step(1.0 / 60.0, 4);
    assert_eq!(w.sensor_begin_events().len(), 1);
    assert_eq!(w.begin_contact_events().len(), 1);
    w.set_transform(sensor, V3::new(100.0, 0.0, 0.0), Quat::IDENTITY);
    w.set_transform(solid, V3::new(100.0, 0.0, 0.0), Quat::IDENTITY);
    w.step(1.0 / 60.0, 4);
    assert_eq!(w.sensor_end_events().len(), 1);
    assert_eq!(w.end_contact_events().len(), 1);
}

#[test]
fn moving_platform_wakes_its_sleeping_rider() {
    let mut w = make_world(1);
    let platform = w.create_body(BodyDef::new(BodyType::Kinematic, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        platform,
        &Geometry::Box {
            half_extents: V3::new(2.0, 0.5, 2.0),
        },
        ShapeDef::default(),
    );
    let rider = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(rider, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    run_steps(&mut w, 120, 60.0);
    assert!(!w.is_awake(rider));
    w.set_linear_velocity(platform, V3::ZERO);
    assert!(!w.is_awake(rider));
    w.set_linear_velocity(platform, V3::new(0.0, 1.0, 0.0));
    run_steps(&mut w, 12, 60.0);
    assert!(w.is_awake(rider));
    assert_approx(
        w.position(rider).y,
        w.position(platform).y + 1.0,
        0.03,
        "rider lifted",
    );
}

#[test]
fn rotating_support_wakes_its_joint_partner_but_not_sensors() {
    let mut w = make_world(1);
    let support = w.create_body(BodyDef::new(BodyType::Kinematic, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        support,
        &Geometry::Box {
            half_extents: V3::splat(1.0),
        },
        ShapeDef::default(),
    );
    let partner = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(3.0, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(partner, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    let _ = w.create_joint(JointDef::new(JointType::Ball, support, partner));
    let sensor = w.create_body(BodyDef::default());
    let mut sd = ShapeDef::default();
    sd.is_sensor = true;
    w.add_shape(sensor, &Geometry::Sphere { radius: 0.5 }, sd);
    w.sleep(partner);
    w.sleep(sensor);
    w.set_angular_velocity(support, V3::new(0.0, 1.0, 0.0));
    assert!(w.is_awake(partner));
    assert!(!w.is_awake(sensor));
}

#[test]
fn moved_floor_wakes_old_and_new_contacts_but_not_bodies_in_between() {
    let mut w = make_world(1);
    let floor = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        floor,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.5, 1.0),
        },
        ShapeDef::default(),
    );
    let balls: Vec<i32> = [0.0f32, 5.0, 10.0]
        .into_iter()
        .map(|x| {
            let body = w.create_body(BodyDef::new(
                BodyType::Dynamic,
                V3::new(x, 1.0, 0.0),
                Quat::IDENTITY,
            ));
            w.add_shape(body, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
            w.sleep(body);
            body
        })
        .collect();
    w.set_transform(floor, V3::new(10.0, 0.0, 0.0), Quat::IDENTITY);
    assert!(w.is_awake(balls[0]));
    assert!(!w.is_awake(balls[1]));
    assert!(w.is_awake(balls[2]));
}

#[test]
fn destroying_a_joint_restores_the_contact_between_its_bodies() {
    let mut w = make_world(1);
    let ground = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        ground,
        &Geometry::Box {
            half_extents: V3::new(2.0, 0.5, 2.0),
        },
        ShapeDef::default(),
    );
    let crate_body = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.99, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        crate_body,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    let joint = w.create_joint(JointDef::new(JointType::Ball, ground, crate_body));
    run_steps(&mut w, 10, 60.0);
    assert_eq!(w.contact_count(), 0);
    w.destroy_joint(joint);
    run_steps(&mut w, 1, 60.0);
    assert_eq!(w.contact_count(), 1);
}

#[test]
fn crate_moved_from_under_a_sleeping_crate_lets_it_fall() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let crates = Scenes::tower(&mut w, 2, 0.5, 0.0);
    run_steps(&mut w, 120, 60.0);
    assert!(!w.is_awake(crates[1]));
    w.set_transform(crates[0], V3::new(5.0, 0.5, 0.0), Quat::IDENTITY);
    run_steps(&mut w, 60, 60.0);
    assert_approx(w.position(crates[1]).y, 0.5, 0.03, "dropped crate y");
}

#[test]
fn removing_the_support_of_a_sleeping_world_lets_the_crate_fall() {
    let mut w = make_world(1);
    let ground = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(
        ground,
        &Geometry::Box {
            half_extents: V3::new(2.0, 0.5, 2.0),
        },
        ShapeDef::default(),
    );
    let crate_body = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        crate_body,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    run_steps(&mut w, 120, 60.0);
    assert!(w.is_sleeping());
    w.destroy_body(ground);
    assert!(!w.is_sleeping());
    run_steps(&mut w, 30, 60.0);
    assert!(w.position(crate_body).y < 0.5);
}

#[test]
fn moving_hook_pulls_a_resting_crate_when_its_slack_rope_tightens() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let crate_body = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.5, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        crate_body,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    let hook = w.create_body(BodyDef::new(
        BodyType::Kinematic,
        V3::new(2.0, 0.5, 0.0),
        Quat::IDENTITY,
    ));
    let mut rope = JointDef::new(JointType::Distance, hook, crate_body);
    rope.enable_limit = true;
    rope.upper = 4.0;
    w.create_joint(rope);
    w.set_linear_velocity(hook, V3::new(1.0, 0.0, 0.0));
    run_steps(&mut w, 180, 60.0);
    assert_approx(
        w.position(crate_body).x,
        w.position(hook).x - 4.0,
        0.05,
        "pulled crate x",
    );
}

#[test]
fn islands_sleep_and_wake() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let a = Scenes::tower(&mut w, 3, 0.5, -3.0);
    let b = Scenes::tower(&mut w, 3, 0.5, 3.0);
    run_steps(&mut w, 120, 60.0);
    assert!(w.is_sleeping());
    w.apply_linear_impulse(a[0], V3::new(5.0, 0.0, 0.0), None);
    w.step(1.0 / 60.0, 4);
    w.step(1.0 / 60.0, 4);
    assert!(w.is_awake(a[2]));
    assert!(!w.is_awake(b[0]));
}

#[test]
fn a_push_reports_the_contact_of_a_crate_put_to_sleep_on_the_floor() {
    let mut w = make_world(1);
    let half = Geometry::Box { half_extents: V3::splat(0.5) };
    let mut def = ShapeDef::default();
    def.enable_events = true;
    let floor = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    w.add_shape(floor, &half, def);
    let b = w.create_body(BodyDef::new(BodyType::Dynamic, V3::new(0.0, 1.0, 0.0), Quat::IDENTITY));
    w.add_shape(b, &half, def);
    w.sleep(b);
    w.step(1.0 / 60.0, 4);
    assert!(w.is_sleeping() && w.begin_contact_events().is_empty());
    w.apply_linear_impulse(b, V3::new(0.0, -1.0, 0.0), None);
    let hit = w.ray_cast_closest(V3::new(0.0, 5.0, 0.0), V3::new(0.0, -5.0, 0.0), u32::MAX);
    assert_eq!(hit.map(|h| h.body), Some(b));
    w.step(1.0 / 60.0, 4);
    let [event] = w.begin_contact_events() else {
        panic!("one contact is expected");
    };
    let event = *event;
    assert_eq!([event.body_a.min(event.body_b), event.body_a.max(event.body_b)], [floor, b]);
    let impulse = w.contact_impulse(event);
    w.apply_force(b, V3::new(1.0, 0.0, 0.0), None);
    assert_eq!(w.contact_impulse(event), impulse);
}

#[test]
fn a_refused_joint_is_not_counted() {
    let mut w = make_world(1);
    let bodies: Vec<i32> = (0..10)
        .map(|i| w.create_body(BodyDef::new(BodyType::Dynamic, V3::new(i as f32 * 1.5, 3.0, 0.0), Quat::IDENTITY)))
        .collect();
    for (i, pair) in bodies.windows(2).enumerate() {
        assert!(w.create_joint(JointDef::new(JointType::Ball, pair[0], pair[1])) >= 0);
        assert_eq!(w.joint_count, i + 1);
    }
    assert_eq!(w.create_joint(JointDef::new(JointType::Ball, bodies[0], bodies[0])), -1);
    w.step(1.0 / 60.0, 4);
    assert_eq!(w.joint_count, bodies.len() - 1);
}

#[test]
fn no_allocations_once_warm() {
    for workers in [1usize, 4] {
        let mut d = WorldDef::default();
        d.workers = workers;
        d.parallel_solve_bundles = 1;
        let mut w = World::new(d);
        w.watchdog.enabled = false;
        Scenes::ground(&mut w, 50.0);
        let _ = Scenes::pyramid(&mut w, 10, 0.5);
        Scenes::walls(&mut w, 6.0, 2.0);
        let _ = Scenes::mixed(&mut w, 60, 9, 12.0);
        let mut jd = JointDef::new(JointType::Hinge, 0, 1);
        jd.world_anchor = Some(w.position(1));
        w.create_joint(jd);
        run_steps(&mut w, 120, 60.0);
        let before = w.memory_bytes();
        run_steps(&mut w, 60, 60.0);
        let after = w.memory_bytes();
        assert!(
            after <= before,
            "workers {workers}: before={before} after={after}"
        );
    }
}

#[test]
fn limits_and_watchdog() {
    let mut d = WorldDef::default();
    d.limits = Limits::UNTRUSTED;
    let mut w = World::new(d);
    for _ in 0..200 {
        assert!(w.create_body(BodyDef::default()) >= 0);
    }
    assert_eq!(w.create_body(BodyDef::default()), -1);
    assert_eq!(
        w.create_body(BodyDef::new(
            BodyType::Dynamic,
            V3::new(f32::NAN, 0.0, 0.0),
            Quat::IDENTITY,
        )),
        -1
    );
    assert_eq!(
        w.add_shape(0, &Geometry::Sphere { radius: f32::INFINITY }, ShapeDef::default()),
        -1
    );
    assert_eq!(
        w.add_shape(
            0,
            &Geometry::Hull {
                points: vec![V3::ZERO, V3::new(1.0, 0.0, 0.0)],
            },
            ShapeDef::default(),
        ),
        -1
    );
    w.set_linear_velocity(0, V3::new(f32::NAN, 0.0, 0.0));
    assert!(w.linear_velocity(0).x.is_finite());

    let mut slow = World::new(WorldDef::default());
    Scenes::ground(&mut slow, 50.0);
    let b = slow.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 5.0, 0.0),
        Quat::IDENTITY,
    ));
    slow.add_shape(b, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    for _ in 0..59 {
        slow.step_with_clock(1.0 / 60.0, 4, || 100.0);
    }
    assert!(!slow.watchdog.paused);
    slow.step_with_clock(1.0 / 60.0, 4, || 100.0);
    assert!(slow.watchdog.paused);
    let y = slow.position(b).y;
    slow.step_with_clock(1.0 / 60.0, 4, || 100.0);
    assert_eq!(slow.position(b).y, y);
}

#[test]
fn destroy_body_keeps_contacts_consistent() {
    let mut w = make_world(1);
    Scenes::ground(&mut w, 50.0);
    let boxes = Scenes::tower(&mut w, 5, 0.5, 0.0);
    run_steps(&mut w, 30, 60.0);
    w.destroy_body(boxes[2]);
    run_steps(&mut w, 120, 60.0);
    assert_approx(w.position(boxes[4]).y, 3.5, 0.2, "boxes[4] y");
    let again = w.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 8.0, 0.0),
        Quat::IDENTITY,
    ));
    w.add_shape(
        again,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    run_steps(&mut w, 180, 60.0);
    assert_approx(w.position(again).y, 4.5, 0.2, "again y");
    for c in &w.contacts {
        assert!(w.is_valid(c.body_a) && w.is_valid(c.body_b));
    }
}

#[test]
fn awake_body_count_tracks_create_sleep_wake_and_destroy() {
    let mut w = make_world(1);
    let b = w.create_body(BodyDef::default());
    assert_eq!(w.awake_body_count, 1);
    assert!(!w.is_sleeping());
    let _ = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    assert_eq!(w.awake_body_count, 1);
    w.sleep(b);
    assert_eq!(w.awake_body_count, 0);
    assert!(w.is_sleeping());
    w.sleep(b);
    assert_eq!(w.awake_body_count, 0);
    w.wake(b);
    assert_eq!(w.awake_body_count, 1);
    assert!(!w.is_sleeping());
    w.destroy_body(b);
    assert_eq!(w.awake_body_count, 0);
    assert!(w.is_sleeping());
}

#[test]
fn zero_velocity_does_not_wake_sleeping_body() {
    let mut w = make_world(1);
    let b = w.create_body(BodyDef::default());
    w.sleep(b);
    assert!(!w.is_awake(b));
    w.set_linear_velocity(b, V3::ZERO);
    w.set_angular_velocity(b, V3::ZERO);
    assert!(!w.is_awake(b));
    assert_eq!(w.awake_body_count, 0);
    assert!(w.is_sleeping());
}

struct BodyContactsRng {
    seed: u64,
}

impl BodyContactsRng {
    fn new() -> Self {
        Self { seed: 0x51ED_270B }
    }

    fn below(&mut self, n: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.seed >> 33) as usize) % n
    }

    fn float(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.below(1 << 20) as f32) / ((1u32 << 20) as f32)
    }

    fn add_body(&mut self, world: &mut World) -> i32 {
        let bt = if self.below(6) == 0 {
            BodyType::Kinematic
        } else {
            BodyType::Dynamic
        };
        let pos = V3::new(
            self.float(-2.0, 2.0),
            self.float(0.3, 3.0),
            self.float(-2.0, 2.0),
        );
        let body = world.create_body(BodyDef::new(bt, pos, Quat::IDENTITY));
        let shapes_count = self.below(2) + 1;
        for _ in 0..shapes_count {
            let mut d = ShapeDef::default();
            d.position = V3::new(self.float(-0.3, 0.3), 0.0, 0.0);
            d.is_sensor = self.below(8) == 0;
            let geom = if self.below(2) == 0 {
                Geometry::Box {
                    half_extents: V3::splat(0.3),
                }
            } else {
                Geometry::Sphere { radius: 0.3 }
            };
            world.add_shape(body, &geom, d);
        }
        body
    }

    fn crowd(&mut self, count: usize) -> (World, Vec<i32>) {
        let mut world = make_world(1);
        Scenes::ground(&mut world, 30.0);
        let bodies = (0..count).map(|_| self.add_body(&mut world)).collect();
        (world, bodies)
    }
}

fn check_body_contacts(world: &World, message: &str) {
    let mut expected: Vec<Vec<i32>> = vec![Vec::new(); world.sims.len()];
    for (i, contact) in world.contacts.iter().enumerate() {
        expected[contact.body_a as usize].push(i as i32);
        expected[contact.body_b as usize].push(i as i32);
    }
    for body in 0..world.sims.len() {
        if world.lists_contacts() {
            assert_eq!(
                world.contact_ends.contacts_of(body as i32, usize::MAX),
                Some(expected[body].clone()),
                "{message}"
            );
        }
        if let Some(listed) = world.listed_contacts(body as i32) {
            assert_eq!(listed, expected[body], "{message}");
        }
    }
}

fn settled_sphere(world: &mut World, index: usize) -> i32 {
    let pos = V3::new(
        ((index % 30) as f32) * 2.0 - 29.0,
        0.29,
        ((index / 30) as f32) * 2.0 - 29.0,
    );
    let body = world.create_body(BodyDef::new(BodyType::Dynamic, pos, Quat::IDENTITY));
    world.add_shape(body, &Geometry::Sphere { radius: 0.3 }, ShapeDef::default());
    body
}

#[test]
fn the_contacts_of_a_body_are_found_in_order_while_the_world_changes() {
    let mut rng = BodyContactsRng::new();
    let mut changes = 0usize;
    let counts = [1usize, 12, 90, 180];
    for round in 0..8 {
        let (mut world, mut bodies) = rng.crowd(counts[round % 4]);
        let mut active = world.lists_contacts();
        for change in 0..40 {
            match rng.below(5) {
                0 => {
                    let b = rng.add_body(&mut world);
                    bodies.push(b);
                }
                1 if !bodies.is_empty() => {
                    let idx = rng.below(bodies.len());
                    let b = bodies.remove(idx);
                    world.destroy_body(b);
                }
                2 if bodies.len() > 1 => {
                    let a = bodies[rng.below(bodies.len())];
                    let b = bodies[rng.below(bodies.len())];
                    if a != b {
                        world.create_joint(JointDef::new(JointType::Ball, a, b));
                    }
                }
                _ => {
                    world.step(1.0 / 60.0, 2);
                }
            }
            check_body_contacts(&world, &format!("round {round} change {change}"));
            if world.lists_contacts() != active {
                changes += 1;
            }
            active = world.lists_contacts();
        }
        for body in bodies {
            world.destroy_body(body);
            check_body_contacts(&world, &format!("round {round} without {body}"));
        }
        assert!(!world.lists_contacts());
        assert_eq!(world.contacts.len(), 0);
    }
    assert!(changes > 2);
}

#[test]
fn a_world_that_empties_and_fills_again_finds_its_contacts() {
    let mut rng = BodyContactsRng::new();
    let (mut world, mut bodies) = rng.crowd(180);
    for round in 0..3 {
        for _ in 0..20 {
            world.step(1.0 / 60.0, 2);
        }
        assert!(world.lists_contacts());
        check_body_contacts(&world, &format!("round {round} full"));
        let keep_start = bodies.len().saturating_sub(2);
        for &body in &bodies[..keep_start] {
            world.destroy_body(body);
        }
        assert!(!world.lists_contacts());
        check_body_contacts(&world, &format!("round {round} empty"));
        let mut next = bodies[keep_start..].to_vec();
        for _ in 0..180 {
            next.push(rng.add_body(&mut world));
        }
        bodies = next;
    }
}

#[test]
fn lists_start_at_512_contacts_and_end_below_256() {
    let mut world = make_world(1);
    Scenes::ground(&mut world, 40.0);
    let mut bodies: Vec<i32> = (0..511).map(|i| settled_sphere(&mut world, i)).collect();
    let expect = |world: &mut World, count: usize, active: bool| {
        world.step(1.0 / 60.0, 1);
        assert_eq!(world.contacts.len(), count);
        assert_eq!(world.lists_contacts(), active);
        check_body_contacts(world, &format!("{count} contacts"));
    };
    expect(&mut world, 511, false);
    for count in [512usize, 513] {
        bodies.push(settled_sphere(&mut world, count - 1));
        expect(&mut world, count, true);
    }
    for _ in 0..4 {
        for _ in 0..3 {
            let b = bodies.pop().unwrap();
            world.destroy_body(b);
        }
        expect(&mut world, 510, true);
        for count in 511..=513 {
            bodies.push(settled_sphere(&mut world, count - 1));
        }
        expect(&mut world, 513, true);
    }
    while bodies.len() > 257 {
        let b = bodies.pop().unwrap();
        world.destroy_body(b);
    }
    expect(&mut world, 257, true);
    let b = bodies.pop().unwrap();
    world.destroy_body(b);
    expect(&mut world, 256, true);
    let b = bodies.pop().unwrap();
    world.destroy_body(b);
    expect(&mut world, 255, false);
    for _ in 0..4 {
        bodies.push(settled_sphere(&mut world, 255));
        expect(&mut world, 256, false);
        let b = bodies.pop().unwrap();
        world.destroy_body(b);
        expect(&mut world, 255, false);
    }
    for index in 255..512 {
        bodies.push(settled_sphere(&mut world, index));
    }
    expect(&mut world, 512, true);
}

#[test]
fn a_body_can_be_removed_while_its_contacts_are_visited() {
    let mut rng = BodyContactsRng::new();
    let (mut world, bodies) = rng.crowd(180);
    for _ in 0..20 {
        world.step(1.0 / 60.0, 2);
    }
    for body in bodies {
        let mut touched = Vec::new();
        world.visit_touching(body, |other, _, _, _| {
            touched.push(other);
        });
        for &other in &touched {
            if other != 0 {
                world.destroy_body(other);
            }
        }
        check_body_contacts(&world, &format!("body {body} touched {touched:?}"));
    }
}

#[test]
fn a_joint_removes_only_the_contacts_between_its_bodies() {
    let mut rng = BodyContactsRng::new();
    let (mut world, bodies) = rng.crowd(180);
    for _ in 0..20 {
        world.step(1.0 / 60.0, 2);
    }
    let pairs = |w: &World| -> Vec<[i32; 4]> {
        let mut out: Vec<[i32; 4]> = w
            .contacts
            .iter()
            .map(|c| [c.shape_a, c.shape_b, c.body_a, c.body_b])
            .collect();
        out.sort_unstable();
        out
    };
    let mut removed = 0usize;
    for &body in bodies.iter().take(60) {
        let mut touched = Vec::new();
        world.visit_touching(body, |other, _, _, _| touched.push(other));
        let Some(&other) = touched.last() else {
            continue;
        };
        let before = pairs(&world);
        let expected: Vec<[i32; 4]> = before
            .iter()
            .copied()
            .filter(|p| !((p[2] == body && p[3] == other) || (p[2] == other && p[3] == body)))
            .collect();
        world.create_joint(JointDef::new(JointType::Ball, body, other));
        assert_eq!(pairs(&world), expected);
        check_body_contacts(&world, &format!("joint {body} {other}"));
        removed += before.len() - expected.len();
    }
    assert!(removed > 20);
}

#[test]
fn the_neighbours_of_a_removed_body_wake_up() {
    let mut rng = BodyContactsRng::new();
    for count in [12usize, 180] {
        let (mut world, bodies) = rng.crowd(count);
        for _ in 0..20 {
            world.step(1.0 / 60.0, 2);
        }
        assert_eq!(world.lists_contacts(), count == 180);
        let mut woken = 0usize;
        for &body in bodies.iter().take(20) {
            if !world.is_valid(body) {
                continue;
            }
            let mut touched = Vec::new();
            world.visit_touching(body, |other, _, _, _| {
                if world.body_type(other) == BodyType::Dynamic {
                    touched.push(other);
                }
            });
            for &other in &touched {
                world.sleep(other);
            }
            assert!(touched
                .iter()
                .all(|&o| (world.states[o as usize].flags() & BodyFlags::AWAKE) == 0));
            world.destroy_body(body);
            assert!(
                touched
                    .iter()
                    .all(|&o| (world.states[o as usize].flags() & BodyFlags::AWAKE) != 0),
                "{count} {body}"
            );
            woken += touched.len();
        }
        assert!(woken > 0);
    }
}

struct CompoundSplitMix {
    seed: u64,
}

impl CompoundSplitMix {
    fn new(seed: u64) -> Self {
        Self { seed }
    }

    fn next(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % (n as u64)) as usize
    }

    fn float(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn vector(&mut self, size: f32) -> V3 {
        V3::new(
            self.float(-size, size),
            self.float(-size, size),
            self.float(-size, size),
        )
    }

    fn rotation(&mut self) -> Quat {
        let v = self.vector(1.0);
        Quat::new(v.x, v.y, v.z, self.float(-1.0, 1.0))
    }

    fn part(&mut self, meshes: bool) -> (Geometry, ShapeDef) {
        let mut d = ShapeDef::default();
        d.density = self.float(0.01, 5.0);
        d.position = if self.below(30) == 0 {
            self.vector(1e6)
        } else {
            self.vector(2.0)
        };
        if self.below(2) == 0 {
            d.rotation = self.rotation();
        }
        d.is_sensor = self.below(6) == 0;
        d.enable_events = self.below(2) == 0;
        if self.below(25) == 0 {
            let vals = [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e-30];
            d.density = vals[self.below(5)];
        }
        let odd = if self.below(25) == 0 {
            let vals = [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e13, 1e-20];
            Some(vals[self.below(6)])
        } else {
            None
        };
        let geom = match self.below(if meshes { 10 } else { 8 }) {
            0..=2 => Geometry::Box {
                half_extents: V3::new(
                    odd.unwrap_or_else(|| self.float(0.01, 1.0)),
                    self.float(0.01, 1.0),
                    self.float(0.01, 1.0),
                ),
            },
            3 | 4 => Geometry::Sphere {
                radius: odd.unwrap_or_else(|| self.float(0.05, 0.8)),
            },
            5 => Geometry::Capsule {
                half_height: odd.unwrap_or_else(|| self.float(0.0, 0.8)),
                radius: self.float(0.05, 0.4),
            },
            6 => {
                let n = self.below(10) + 3;
                let points = (0..n)
                    .map(|_| odd.map(V3::splat).unwrap_or_else(|| self.vector(0.8)))
                    .collect();
                Geometry::Hull { points }
            }
            7 => Geometry::Box {
                half_extents: V3::new(1e-7, 1e-7, if self.below(2) == 0 { 1e-7 } else { 0.5 }),
            },
            8 => Geometry::Mesh {
                vertices: (0..6).map(|_| self.vector(2.0)).collect(),
                indices: vec![0, 1, 2, 3, 4, 5],
            },
            _ => Geometry::Heightfield {
                heights: (0..9).map(|_| self.float(-0.2, 0.2)).collect(),
                rows: 3,
                columns: 3,
                cell_size: V3::splat(1.0),
            },
        };
        (geom, d)
    }
}

fn world_bits(world: &World) -> Vec<u32> {
    let mut out = Vec::new();
    let add_f = |out: &mut Vec<u32>, v: f32| out.push(v.to_bits());
    let add_v = |out: &mut Vec<u32>, v: V3| {
        add_f(out, v.x);
        add_f(out, v.y);
        add_f(out, v.z);
    };
    let add_q = |out: &mut Vec<u32>, q: Quat| {
        add_f(out, q.x);
        add_f(out, q.y);
        add_f(out, q.z);
        add_f(out, q.w);
    };
    for i in 0..world.sims.len() {
        let sim = world.sims[i];
        let state = world.states[i];
        for v in [
            sim.c,
            sim.c0,
            sim.local_center,
            state.v(),
            state.w(),
            sim.inv_inertia_local.cols[0],
            sim.inv_inertia_local.cols[1],
            sim.inv_inertia_local.cols[2],
        ] {
            add_v(&mut out, v);
        }
        add_q(&mut out, sim.q);
        for f in [
            sim.mass,
            sim.inv_mass,
            sim.min_extent,
            sim.max_extent,
            sim.sleep_time,
        ] {
            add_f(&mut out, f);
        }
        out.push(sim.first_shape as u32);
        out.push(state.flags());
    }
    for shape in &world.shapes {
        if (shape.flags & ShapeFlags::ALIVE) == 0 {
            continue;
        }
        for v in [
            shape.fat.lower,
            shape.fat.upper,
            shape.tight.lower,
            shape.tight.upper,
            shape.world_transform.p,
        ] {
            add_v(&mut out, v);
        }
        add_q(&mut out, shape.world_transform.q);
        out.push(shape.next as u32);
        out.push(shape.flags as u32);
        out.push(shape.poly as u32);
    }
    for c in &world.contacts {
        out.push(c.shape_a as u32);
        out.push(c.shape_b as u32);
        out.push(c.flags as u32);
    }
    for &m in &world.move_buffer {
        out.push(m as u32);
    }
    out.push(world.awake_body_count as u32);
    out
}

fn check_compound_mass(world: &World, body: i32, message: &str) {
    let sim = world.sims[body as usize];
    let mut parts: Vec<MassData> = Vec::new();
    let mut mass: f32 = 0.0;
    let mut center = V3::ZERO;
    let mut solid = false;
    let mut s = sim.first_shape;
    while s != -1 {
        let shape = world.shapes[s as usize];
        solid = solid || (shape.kind != ShapeKind::Triangle && shape.kind != ShapeKind::Heightfield);
        if (shape.flags & ShapeFlags::SENSOR) == 0 {
            let part = world.shape_mass(s);
            parts.push(part);
            mass += part.mass;
            center += part.center * part.mass;
        }
        s = shape.next;
    }
    if !solid {
        return;
    }
    let mut inverse = M3::ZERO;
    if sim.body_type != BodyType::Dynamic {
        mass = 0.0;
        center = V3::ZERO;
    } else if mass.is_finite() && mass >= f32::MIN_POSITIVE {
        center /= mass;
        let mut inertia = M3::ZERO;
        for p in &parts {
            inertia = inertia + Mass::shift(p.inertia, p.mass, p.center - center);
        }
        let scale = 1.0 / (inertia.cols[0].x + inertia.cols[1].y + inertia.cols[2].z);
        let unit = inertia * scale;
        let determinant = unit.determinant();
        if determinant.is_finite()
            && determinant > 1e-12
            && (world.states[body as usize].flags() & BodyFlags::FIXED_ROTATION) == 0
        {
            let found = unit.inverse() * scale;
            if (found.cols[0].x + found.cols[1].y + found.cols[2].z).is_finite() {
                inverse = found;
            }
        }
    } else {
        mass = 1.0;
        center = V3::ZERO;
    }
    assert_eq!(sim.mass.to_bits(), mass.to_bits(), "{message}");
    for k in 0..3 {
        assert_eq!(
            sim.local_center.axis(k).to_bits(),
            center.axis(k).to_bits(),
            "{message}"
        );
        for row in 0..3 {
            assert_eq!(
                sim.inv_inertia_local.cols[k].axis(row).to_bits(),
                inverse.cols[k].axis(row).to_bits(),
                "{message}"
            );
        }
    }
}

#[test]
fn adding_shapes_together_makes_the_same_body_as_one_by_one() {
    let mut random = CompoundSplitMix::new(0x10C4);
    let btypes = [
        BodyType::Dynamic,
        BodyType::Dynamic,
        BodyType::Dynamic,
        BodyType::Static,
        BodyType::Kinematic,
    ];
    let counts = [0usize, 1, 2, 3, 10, 40];
    for round in 0..60 {
        let mut w0 = make_world(1);
        let mut w1 = make_world(1);
        Scenes::ground(&mut w0, 30.0);
        Scenes::ground(&mut w1, 30.0);
        for step in 0..4 {
            let bt = btypes[random.below(5)];
            let mut d = BodyDef::new(bt, random.vector(3.0) + V3::new(0.0, 3.0, 0.0), random.rotation());
            d.angular_velocity = random.vector(5.0);
            d.linear_velocity = random.vector(5.0);
            d.fixed_rotation = random.below(5) == 0;
            d.awake = random.below(4) > 0;
            let b0 = w0.create_body(d);
            let b1 = w1.create_body(d);
            let batch_counts = [counts[random.below(6)], random.below(4)];
            for count in batch_counts {
                let meshes = random.below(8) == 0;
                let parts: Vec<(Geometry, ShapeDef)> =
                    (0..count).map(|_| random.part(meshes)).collect();
                let together = w0.add_shapes(b0, &parts);
                let single: Vec<i32> = parts
                    .iter()
                    .map(|(g, sd)| w1.add_shape(b1, g, *sd))
                    .collect();
                assert_eq!(together, single, "round {round} step {step}");
                assert_eq!(world_bits(&w0), world_bits(&w1), "round {round} step {step}");
                check_compound_mass(&w0, b0, &format!("round {round} step {step}"));
            }
            for _ in 0..2 {
                w0.step(1.0 / 60.0, 4);
                w1.step(1.0 / 60.0, 4);
            }
            assert_eq!(
                world_bits(&w0),
                world_bits(&w1),
                "round {round} after step {step}"
            );
        }
    }
}

#[test]
fn refused_shapes_do_not_weigh_anything() {
    let mut world = World::new(WorldDef::default());
    let body = world.create_body(BodyDef::default());
    let parts: Vec<(Geometry, ShapeDef)> = (0..5)
        .map(|i| {
            let mut d = ShapeDef::default();
            d.density = if i == 3 { f32::NAN } else { 1.0 };
            d.position = V3::new(i as f32, 0.0, 0.0);
            let g = Geometry::Box {
                half_extents: V3::splat(if i == 1 { -1.0 } else { 0.5 }),
            };
            (g, d)
        })
        .collect();
    let shapes = world.add_shapes(body, &parts);
    let ok: Vec<bool> = shapes.iter().map(|&s| s >= 0).collect();
    assert_eq!(ok, vec![true, false, true, false, true]);
    assert_approx(world.mass(body), 3.0, 1e-5, "compound mass");
    assert_approx(world.sims[body as usize].local_center.x, 2.0, 1e-5, "compound com");
    assert_eq!(
        world.add_shapes(
            99,
            &[
                (Geometry::Sphere { radius: 1.0 }, ShapeDef::default()),
                (Geometry::Sphere { radius: 1.0 }, ShapeDef::default()),
            ],
        ),
        vec![-1, -1]
    );
    assert_eq!(world.add_shapes(body, &[]), Vec::<i32>::new());
}

fn make_hinge(limit: Option<f32>) -> (World, i32, i32) {
    let mut definition = WorldDef::default();
    definition.gravity = V3::ZERO;
    let mut world = World::new(definition);
    world.watchdog.enabled = false;
    let anchor = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let arm = world.create_body(BodyDef::default());
    world.add_shape(
        arm,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.1, 0.1),
        },
        ShapeDef::default(),
    );
    let mut hinge = JointDef::new(JointType::Hinge, anchor, arm);
    hinge.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    if let Some(lim) = limit {
        hinge.enable_limit = true;
        hinge.lower = -lim;
        hinge.upper = lim;
    }
    let joint = world.create_joint(hinge);
    (world, arm, joint)
}

fn hinge_turn(angle: f32, opposite: bool) -> Quat {
    let r = Quat::from_axis_angle(angle, V3::new(0.0, 0.0, 1.0));
    if opposite {
        Quat::new(-r.x, -r.y, -r.z, -r.w)
    } else {
        r
    }
}

#[test]
fn hinge_stays_at_rest_inside_its_limits_for_both_quaternion_signs() {
    for opposite in [false, true] {
        let (mut world, arm, joint) = make_hinge(Some(0.5));
        world.set_transform(arm, V3::ZERO, hinge_turn(0.2, opposite));
        assert_approx(world.hinge_angle(joint), 0.2, 1e-4, "initial angle");
        for _ in 0..30 {
            world.step(1.0 / 60.0, 4);
        }
        assert_approx(world.hinge_angle(joint), 0.2, 1e-3, "settled angle");
        assert!(world.angular_velocity(arm).len() < 1e-3);
    }
}

#[test]
fn hinge_angle_does_not_depend_on_earlier_orientations() {
    for limit in [None, Some(1.5f32)] {
        let (mut world, arm, joint) = make_hinge(limit);
        for opposite in [false, true, false] {
            for angle in [3.0f32, -0.2, 1.0, -1.0, 3.0, -1.0] {
                world.set_transform(arm, V3::ZERO, hinge_turn(angle, opposite));
                assert_approx(world.hinge_angle(joint), angle, 1e-4, "angle");
            }
        }
    }
}

#[test]
fn half_turn_limits_choose_their_own_side() {
    let (mut world, arm, _) = make_hinge(None);
    let anchor2 = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let mut hinge = JointDef::new(JointType::Hinge, anchor2, arm);
    hinge.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    hinge.enable_limit = true;
    hinge.lower = -PI;
    hinge.upper = 0.0;
    let joint = world.create_joint(hinge);
    for opposite in [false, true] {
        world.set_transform(arm, V3::ZERO, hinge_turn(PI / 2.0, opposite));
        assert_approx(world.hinge_angle(joint), PI / 2.0, 1e-4, "half pi");
        world.set_transform(
            arm,
            V3::ZERO,
            Quat::new(0.0, 0.0, if opposite { 1.0 } else { -1.0 }, 0.0),
        );
        assert_approx(world.hinge_angle(joint), -PI, 1e-4, "neg pi");
    }
}

#[test]
fn reference_orientation_reads_zero_outside_the_limits() {
    let (mut world, arm, _) = make_hinge(None);
    let anchor2 = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let mut hinge = JointDef::new(JointType::Hinge, anchor2, arm);
    hinge.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    hinge.enable_limit = true;
    hinge.lower = -2.0 * PI;
    hinge.upper = -0.5;
    let joint = world.create_joint(hinge);
    for opposite in [false, true] {
        world.set_transform(arm, V3::ZERO, hinge_turn(-1.0, opposite));
        assert_approx(world.hinge_angle(joint), -1.0, 1e-4, "-1");
        world.set_transform(arm, V3::ZERO, hinge_turn(-6.28, opposite));
        assert_approx(world.hinge_angle(joint), -6.28, 1e-4, "-6.28");
        world.set_transform(arm, V3::ZERO, hinge_turn(0.0, opposite));
        assert_approx(world.hinge_angle(joint), 0.0, 1e-4, "0");
    }
}

#[test]
fn half_a_turn_reads_the_same_for_both_quaternion_signs() {
    for limit in [None, Some(0.5f32)] {
        let angles: Vec<f32> = [1.0f32, -1.0]
            .into_iter()
            .map(|z| {
                let (mut world, arm, joint) = make_hinge(limit);
                world.set_transform(arm, V3::ZERO, Quat::new(0.0, 0.0, z, 0.0));
                world.hinge_angle(joint)
            })
            .collect();
        assert_approx(angles[0].abs(), PI, 1e-4, "abs pi");
        assert_approx(angles[0], angles[1], 1e-4, "equal signs");
    }
}

#[test]
fn sign_only_teleport_keeps_an_accumulated_turn() {
    let (mut world, arm, joint) = make_hinge(None);
    world.set_angular_velocity(arm, V3::new(0.0, 0.0, 3.5));
    for _ in 0..60 {
        world.step(1.0 / 60.0, 4);
    }
    let angle = world.hinge_angle(joint);
    assert!(angle > PI);
    let q = world.rotation(arm);
    let p = world.position(arm);
    world.set_transform(arm, p, Quat::new(-q.x, -q.y, -q.z, -q.w));
    assert_approx(world.hinge_angle(joint), angle, 1e-4, "flipped sign");
    for _ in 0..8 {
        let q = world.rotation(arm);
        world.set_transform(arm, V3::ZERO, q);
        assert_approx(world.hinge_angle(joint), angle, 1e-4, "repeated teleport");
    }
}

#[test]
fn hinges_on_one_body_choose_their_turns_independently() {
    let (mut world, arm, joint) = make_hinge(None);
    let anchor2 = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let mut hinge = JointDef::new(JointType::Hinge, anchor2, arm);
    hinge.world_axis = Some(V3::new(0.0, 0.0, 1.0));
    hinge.enable_limit = true;
    hinge.lower = -2.0;
    hinge.upper = 4.0;
    let wide = world.create_joint(hinge);
    for opposite in [false, true] {
        world.set_transform(arm, V3::ZERO, hinge_turn(3.5, opposite));
        assert_approx(world.hinge_angle(joint), 3.5 - 2.0 * PI, 1e-4, "narrow");
        assert_approx(world.hinge_angle(wide), 3.5, 1e-4, "wide");
        world.set_transform(arm, V3::ZERO, hinge_turn(-2.0, opposite));
        assert_approx(world.hinge_angle(joint), -2.0, 1e-4, "narrow -2");
        assert_approx(world.hinge_angle(wide), -2.0, 1e-4, "wide -2");
    }
}

fn sleep_box(world: &mut World, x: f32, y: f32, bt: BodyType) -> i32 {
    let body = world.create_body(BodyDef::new(bt, V3::new(x, y, 0.0), Quat::IDENTITY));
    world.add_shape(
        body,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    body
}

fn sleep_ground(world: &mut World) {
    let g = world.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
    ));
    world.add_shape(
        g,
        &Geometry::Box {
            half_extents: V3::new(100.0, 0.5, 100.0),
        },
        ShapeDef::default(),
    );
}

fn expected_awake_set(world: &World) -> HashSet<i32> {
    let mut pairs: Vec<(i32, i32)> = Vec::new();
    for c in &world.contacts {
        if (c.flags & (ContactFlags::TOUCHING | ContactFlags::SENSOR)) == ContactFlags::TOUCHING {
            pairs.push((c.body_a, c.body_b));
        }
    }
    let mut timers: Vec<f32> = world.sims.iter().map(|s| s.sleep_time).collect();
    for &(a, b) in &pairs {
        if world.sims[a as usize].body_type == BodyType::Kinematic
            && world.linear_velocity(a) != V3::ZERO
        {
            timers[b as usize] = 0.0;
        }
        if world.sims[b as usize].body_type == BodyType::Kinematic
            && world.linear_velocity(b) != V3::ZERO
        {
            timers[a as usize] = 0.0;
        }
    }
    for jt in &world.joints {
        if jt.alive {
            pairs.push((jt.body_a, jt.body_b));
            if jt.motor_enabled {
                timers[jt.body_a as usize] = 0.0;
                timers[jt.body_b as usize] = 0.0;
            }
        }
    }
    let dynamic: HashSet<i32> = (0..(world.sims.len() as i32))
        .filter(|&b| world.is_valid(b) && world.sims[b as usize].body_type == BodyType::Dynamic)
        .collect();
    let mut neighbours: HashMap<i32, Vec<i32>> = HashMap::new();
    for &(a, b) in &pairs {
        if dynamic.contains(&a) && dynamic.contains(&b) {
            neighbours.entry(a).or_default().push(b);
            neighbours.entry(b).or_default().push(a);
        }
    }
    let mut seen: HashSet<i32> = HashSet::new();
    let mut islands: Vec<Vec<i32>> = Vec::new();
    for b in 0..(world.sims.len() as i32) {
        if !dynamic.contains(&b) || !seen.insert(b) {
            continue;
        }
        let mut island = vec![b];
        let mut next = 0usize;
        while next < island.len() {
            if let Some(adj) = neighbours.get(&island[next]) {
                for &n in adj {
                    if seen.insert(n) {
                        island.push(n);
                    }
                }
            }
            next += 1;
        }
        islands.push(island);
    }
    let mut awake: HashSet<i32> = (0..(world.sims.len() as i32))
        .filter(|&b| {
            world.sims[b as usize].body_type == BodyType::Kinematic
                && world.is_awake(b)
                && timers[b as usize] < 0.5
        })
        .collect();
    for island in islands {
        let least = island
            .iter()
            .copied()
            .filter(|&b| world.is_awake(b))
            .map(|b| timers[b as usize])
            .fold(f32::INFINITY, f32::min);
        if least < 0.5 {
            awake.extend(island);
        }
    }
    awake
}

#[test]
fn islands_sleep_and_wake_as_a_whole() {
    let mut def = WorldDef::default();
    def.enable_sleep = false;
    let mut world = World::new(def);
    world.watchdog.enabled = false;
    sleep_ground(&mut world);
    let mut boxes = Vec::new();
    for column in 0..12 {
        for row in 0..4 {
            boxes.push(sleep_box(
                &mut world,
                (column as f32) * 3.0 - 18.0,
                0.5 + (row as f32),
                BodyType::Dynamic,
            ));
        }
    }
    let lift = sleep_box(&mut world, 24.0, 0.5, BodyType::Kinematic);
    let rider = sleep_box(&mut world, 24.0, 1.5, BodyType::Dynamic);
    world.create_joint(JointDef::new(JointType::Distance, boxes[3], boxes[7]));
    let mut hinge = JointDef::new(JointType::Hinge, boxes[11], boxes[15]);
    hinge.enable_motor = true;
    hinge.motor_speed = 0.01;
    hinge.max_motor_force = 0.01;
    let motor = world.create_joint(hinge);
    let mut fell_asleep = 0usize;
    let mut woken_by_neighbour = 0usize;
    for step in 0..1200 {
        if step % 90 == 60 {
            world.wake(boxes[((step / 90) * 7) % boxes.len()]);
        }
        if step == 200 {
            world.set_linear_velocity(lift, V3::new(0.0, 0.02, 0.0));
        }
        if step == 500 {
            world.set_linear_velocity(lift, V3::ZERO);
        }
        if step == 600 {
            world.destroy_joint(motor);
        }
        if step == 700 {
            world.destroy_body(boxes[20]);
        }
        if step == 800 {
            let extra = sleep_box(&mut world, 0.0, 12.0, BodyType::Dynamic);
            boxes.push(extra);
        }
        world.step(1.0 / 60.0, 4);
        if world.awake.is_empty() {
            continue;
        }
        let before: HashSet<i32> = (0..(world.sims.len() as i32))
            .filter(|&b| world.is_awake(b))
            .collect();
        let expected = expected_awake_set(&world);
        world.sleep_islands(1.0 / 60.0);
        let after: HashSet<i32> = (0..(world.sims.len() as i32))
            .filter(|&b| world.is_awake(b))
            .collect();
        assert_eq!(after, expected, "step {step}");
        assert_eq!(world.awake_body_count, expected.len(), "step {step}");
        fell_asleep += before.difference(&after).count();
        woken_by_neighbour += after.difference(&before).count();
    }
    assert!(fell_asleep > 50);
    assert!(woken_by_neighbour > 10);
    assert!(!world.is_awake(rider));
}

#[test]
fn step_skips_islands_at_rest() {
    let mut world = World::new(WorldDef::default());
    world.watchdog.enabled = false;
    sleep_ground(&mut world);
    let resting: Vec<i32> = (0..40)
        .map(|i| sleep_box(&mut world, (i as f32) * 2.0 - 40.0, 0.5, BodyType::Dynamic))
        .collect();
    for _ in 0..120 {
        world.step(1.0 / 60.0, 4);
    }
    assert!(world.is_sleeping());
    let moving = sleep_box(&mut world, 60.0, 0.5, BodyType::Dynamic);
    world.step(1.0 / 60.0, 4);
    for &body in &resting {
        world.island_parent.set_parent(body, -7);
    }
    world.set_linear_velocity(moving, V3::new(1.0, 0.0, 0.0));
    world.step(1.0 / 60.0, 4);
    assert_eq!(world.awake, vec![moving]);
    assert_eq!(world.solved_contacts.len(), 1);
    assert!(resting
        .iter()
        .all(|&b| world.island_parent.parent(b) == -7 && !world.is_awake(b)));
}

fn jointed_sweep_distance(collide_connected: Option<bool>) -> f32 {
    let mut world = World::new(WorldDef::new(V3::ZERO));
    let wall = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    world.add_shape(
        wall,
        &Geometry::Box {
            half_extents: V3::new(0.1, 1.0, 1.0),
        },
        ShapeDef::default(),
    );
    let bead = world.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(-0.6, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    world.add_shape(bead, &Geometry::Sphere { radius: 0.1 }, ShapeDef::default());
    if let Some(cc) = collide_connected {
        let mut rail = JointDef::new(JointType::Slider, wall, bead);
        rail.world_axis = Some(V3::new(1.0, 0.0, 0.0));
        rail.collide_connected = cc;
        assert!(world.create_joint(rail) >= 0);
    }
    world.set_linear_velocity(bead, V3::new(60.0, 0.0, 0.0));
    world.step(1.0 / 60.0, 4);
    world.position(bead).x
}

#[test]
fn fast_body_passes_the_body_its_joint_keeps_it_from_touching() {
    assert_approx(jointed_sweep_distance(Some(false)), 0.4, 0.01, "pass");
}

#[test]
fn fast_body_still_stops_at_bodies_it_collides_with() {
    assert_approx(jointed_sweep_distance(None), -0.2, 0.02, "no joint");
    assert_approx(jointed_sweep_distance(Some(true)), -0.2, 0.02, "collide true");
}

fn jl_world(workers: usize) -> World {
    let mut d = WorldDef::default();
    d.workers = workers;
    d.enable_sleep = false;
    World::new(d)
}

fn jl_joint(kind: usize, a: i32, b: i32) -> JointDef {
    let mut joint = JointDef::new(JointType::from_u8((kind % 6) as u8), a, b);
    joint.world_axis = Some(V3::new(0.2, 1.0, 0.3));
    joint.enable_limit = ((kind / 6) & 1) != 0;
    joint.lower = -0.3;
    joint.upper = 0.4;
    joint.enable_motor = ((kind / 6) & 2) != 0;
    joint.motor_speed = 3.0;
    joint.max_motor_force = 20.0;
    joint.enable_spring = ((kind / 6) & 4) != 0;
    joint.hertz = 4.0;
    joint.damping_ratio = 0.5;
    joint
}

fn jl_body(world: &mut World, bt: BodyType, position: V3, density: f32) -> i32 {
    let body = world.create_body(BodyDef::new(bt, position, Quat::IDENTITY));
    let mut shape = ShapeDef::default();
    shape.density = density;
    shape.mask = 0;
    world.add_shape(
        body,
        &Geometry::Box {
            half_extents: V3::new(0.3, 0.1, 0.2),
        },
        shape,
    );
    body
}

fn jl_hang(world: &mut World, kind: usize, variant: usize) -> Vec<i32> {
    let places: Vec<V3> = [
        V3::new(0.0, 3.0, 0.0),
        V3::new(0.7, 2.8, 0.1),
        V3::new(1.4, 2.6, 0.2),
    ]
    .into_iter()
    .map(|p| p + V3::new(0.0, 0.0, variant as f32))
    .collect();
    let bodies: Vec<i32> = places
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            jl_body(
                world,
                if i == 0 {
                    BodyType::Static
                } else {
                    BodyType::Dynamic
                },
                p,
                (1 + variant) as f32,
            )
        })
        .collect();
    for k in 1..bodies.len() {
        let mut joint = jl_joint(kind, bodies[k - 1], bodies[k]);
        joint.lower -= 0.1 * (variant as f32);
        joint.motor_speed += variant as f32;
        joint.hertz += variant as f32;
        joint.world_anchor = Some((places[k - 1] + places[k]) * 0.5);
        assert!(world.create_joint(joint) >= 0);
    }
    bodies[1..].to_vec()
}

fn jl_motion(world: &World, bodies: &[i32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bodies.len() * 13);
    for &body in bodies {
        let p = world.position(body);
        let q = world.rotation(body);
        let v = world.linear_velocity(body);
        let w = world.angular_velocity(body);
        for f in [p.x, p.y, p.z, q.x, q.y, q.z, q.w, v.x, v.y, v.z, w.x, w.y, w.z] {
            out.push(f.to_bits());
        }
    }
    out
}

#[test]
fn joints_solved_together_move_like_joints_solved_alone() {
    let kinds = 48usize;
    let links: Vec<(usize, usize)> = (0..(kinds * 3)).map(|i| (i % kinds, i / kinds)).collect();
    let alone: Vec<Vec<u32>> = links
        .iter()
        .map(|&(kind, variant)| {
            let mut world = jl_world(1);
            let bodies = jl_hang(&mut world, kind, variant);
            for _ in 0..20 {
                world.step(1.0 / 60.0, 2);
            }
            jl_motion(&world, &bodies)
        })
        .collect();
    let unique: HashSet<&Vec<u32>> = alone.iter().collect();
    assert!(unique.len() > 60);
    for workers in [1usize, 4] {
        let mut world = jl_world(workers);
        let bodies: Vec<Vec<i32>> = links
            .iter()
            .map(|&(k, v)| jl_hang(&mut world, k, v))
            .collect();
        for _ in 0..20 {
            world.step(1.0 / 60.0, 2);
        }
        for k in 0..links.len() {
            assert_eq!(
                jl_motion(&world, &bodies[k]),
                alone[k],
                "{:?}, {workers} workers",
                links[k]
            );
        }
    }
}

#[test]
fn a_body_is_in_one_lane_and_its_joints_keep_their_order() {
    let mut world = jl_world(1);
    let count = 64usize;
    let bodies: Vec<i32> = (0..count)
        .map(|k| {
            let column = k % 8;
            let place = V3::new(column as f32, (k / 8) as f32, 0.0);
            jl_body(
                &mut world,
                if column == 0 {
                    BodyType::Static
                } else {
                    BodyType::Dynamic
                },
                place,
                1.0,
            )
        })
        .collect();
    let mut pairs: BTreeMap<i32, (i32, i32)> = BTreeMap::new();
    for k in 0..200 {
        let a = bodies[(k * 7 + k / 5) % count];
        let b = bodies[(k * 11 + 3) % count];
        if a == b {
            continue;
        }
        let id = world.create_joint(jl_joint(k % 3, a, b));
        if id >= 0 {
            pairs.insert(id, (a, b));
        }
    }
    assert!(pairs.len() > 150);
    world.step(1.0 / 60.0, 1);
    let mut last: HashMap<i32, i32> = HashMap::new();
    let mut solved: Vec<i32> = Vec::new();
    let mut widest = 0usize;
    for bundle in &world.joint_ws.joint_bundles {
        let joints: Vec<i32> = (0..(bundle.lanes as usize))
            .map(|lane| bundle.joint[lane])
            .collect();
        widest = widest.max(joints.len());
        solved.extend_from_slice(&joints);
        let moved: Vec<i32> = joints
            .iter()
            .flat_map(|j| {
                let (a, b) = pairs[j];
                [a, b]
            })
            .filter(|&b| world.sims[b as usize].body_type == BodyType::Dynamic)
            .collect();
        let moved_set: HashSet<i32> = moved.iter().copied().collect();
        assert_eq!(moved_set.len(), moved.len());
        for &joint in &joints {
            let (a, b) = pairs[&joint];
            for body in [a, b] {
                if world.sims[body as usize].body_type == BodyType::Dynamic {
                    let prev = last.get(&body).copied().unwrap_or(-1);
                    assert!(prev < joint);
                    last.insert(body, joint);
                }
            }
        }
    }
    solved.sort_unstable();
    let expected: Vec<i32> = pairs
        .iter()
        .filter(|&(_, &(a, b))| {
            world.sims[a as usize].body_type == BodyType::Dynamic
                || world.sims[b as usize].body_type == BodyType::Dynamic
        })
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(solved, expected);
    assert_eq!(widest, 4);
}

#[test]
fn flags_share_the_velocity_without_slow_numbers() {
    let mut state = BodyState::default();
    assert_eq!(state.flags(), 0);
    assert!(state.v4.0[3].is_normal());
    state.set_v(V3::new(1.0, 2.0, 3.0));
    for flags in [
        BodyFlags::AWAKE,
        BodyFlags::DYNAMIC,
        BodyFlags::AWAKE | BodyFlags::DYNAMIC,
        0x7F_FFFF,
        0,
    ] {
        state.set_flags(flags);
        assert_eq!(state.flags(), flags);
        assert!(state.v4.0[3].is_normal());
        state.v4 = state.v4 + F4::new(1.0, 1.0, 1.0, 0.0);
        let v = state.v() - V3::splat(1.0);
        state.set_v(v);
        assert_eq!(state.flags(), flags);
        assert_eq!(state.v(), V3::new(1.0, 2.0, 3.0));
    }
}

fn slow_platform(world: &mut World) -> i32 {
    let body = world.create_body(BodyDef::new(BodyType::Kinematic, V3::ZERO, Quat::IDENTITY));
    world.add_shape(
        body,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.5, 1.0),
        },
        ShapeDef::default(),
    );
    body
}

#[test]
fn slow_platform_keeps_moving_with_its_rider() {
    let mut world = World::new(WorldDef::default());
    let lift = slow_platform(&mut world);
    let rider = world.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
    ));
    world.add_shape(
        rider,
        &Geometry::Box {
            half_extents: V3::splat(0.5),
        },
        ShapeDef::default(),
    );
    world.set_linear_velocity(lift, V3::new(0.0, 0.04, 0.0));
    run_steps(&mut world, 5 * 60, 60.0);
    assert_approx(world.position(lift).y, 0.2, 0.005, "lift y");
    assert_approx(
        world.position(rider).y,
        world.position(lift).y + 1.0,
        0.03,
        "rider y",
    );
}

#[test]
fn slow_turntable_keeps_turning() {
    let mut world = World::new(WorldDef::default());
    let table = slow_platform(&mut world);
    world.set_angular_velocity(table, V3::new(0.0, 0.01, 0.0));
    run_steps(&mut world, 10 * 60, 60.0);
    assert_approx(2.0 * world.rotation(table).imag().y.asin(), 0.1, 0.002, "turn");
    assert!(world.is_awake(table));
}

#[test]
fn motion_too_small_to_move_the_platform_falls_asleep() {
    let mut world = World::new(WorldDef::default());
    let table = world.create_body(BodyDef::new(
        BodyType::Kinematic,
        V3::new(1.0, 1.0, 1.0),
        Quat::new(0.52786213, 0.287923, 0.5383152, 0.59049016),
    ));
    world.add_shape(
        table,
        &Geometry::Box {
            half_extents: V3::new(1.0, 0.5, 1.0),
        },
        ShapeDef::default(),
    );
    world.set_linear_velocity(table, V3::new(1e-8, 0.0, 0.0));
    world.set_angular_velocity(table, V3::new(1e-8, 0.0, 0.0));
    run_steps(&mut world, 2 * 60, 60.0);
    assert!(!world.is_awake(table));
    assert!(world.is_sleeping());
}

#[test]
fn stopped_platform_falls_asleep() {
    let mut world = World::new(WorldDef::default());
    let lift = slow_platform(&mut world);
    world.set_linear_velocity(lift, V3::new(0.0, 0.04, 0.0));
    run_steps(&mut world, 2 * 60, 60.0);
    world.set_linear_velocity(lift, V3::ZERO);
    run_steps(&mut world, 2 * 60, 60.0);
    assert!(!world.is_awake(lift));
    assert!(world.is_sleeping());
}

struct SweepNumbers {
    state: u64,
}

impl SweepNumbers {
    fn new(state: u64) -> Self {
        Self { state }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state ^ (self.state >> 31)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = ((self.next() >> 40) as f32) / ((1u32 << 24) as f32);
        lo + (hi - lo) * u
    }

    fn point(&mut self, size: f32) -> V3 {
        V3::new(
            self.range(-size, size),
            self.range(-size, size),
            self.range(-size, size),
        )
    }
}

fn sweep_world(workers: usize) -> World {
    let mut definition = WorldDef::default();
    definition.gravity = V3::ZERO;
    definition.workers = workers;
    let mut world = World::new(definition);
    world.watchdog.enabled = false;
    world
}

fn wall_and_body(gap: f32, speed: f32, bullet: bool) -> (World, i32) {
    let mut world = sweep_world(1);
    let wall = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    world.add_shape(
        wall,
        &Geometry::Box {
            half_extents: V3::new(0.05, 3.0, 3.0),
        },
        ShapeDef::default(),
    );
    let mut definition = BodyDef::new(
        BodyType::Dynamic,
        V3::new(-0.15 - gap, 0.0, 0.0),
        Quat::IDENTITY,
    );
    definition.bullet = bullet;
    definition.linear_velocity = V3::new(speed, 0.0, 0.0);
    let body = world.create_body(definition);
    world.add_shape(body, &Geometry::Sphere { radius: 0.1 }, ShapeDef::default());
    (world, body)
}

#[test]
fn fast_bodies_stop_at_a_thin_wall() {
    let gaps = [0.099f32, 0.101, 0.103, 0.105, 0.11];
    let stop = -0.148f32;
    for (speed, bullet) in [(30.0f32, true), (30.0, false), (7.0, false)] {
        for gap in gaps {
            let (mut world, body) = wall_and_body(gap, speed, bullet);
            for _ in 0..4 {
                world.step(1.0 / 60.0, 4);
                assert!(
                    world.position(body).x < stop,
                    "gap {gap}, speed {speed}, bullet {bullet}: x={}",
                    world.position(body).x
                );
            }
        }
    }
}

#[test]
fn kicked_body_stops_at_a_thin_wall_after_rolling_up_to_it() {
    let gaps = [0.099f32, 0.101, 0.103, 0.105, 0.11];
    let stop = -0.148f32;
    for gap in gaps {
        let (mut world, body) = wall_and_body(gap, 0.3, false);
        for _ in 0..30 {
            if world.position(body).x < -0.156 {
                world.step(1.0 / 60.0, 4);
            }
        }
        world.set_linear_velocity(body, V3::new(30.0, 0.0, 0.0));
        for _ in 0..2 {
            world.step(1.0 / 60.0, 4);
        }
        assert!(
            world.position(body).x < stop,
            "gap {gap}: x={}",
            world.position(body).x
        );
    }
}

#[test]
fn slow_body_does_not_sink_into_a_wall() {
    let gaps = [0.099f32, 0.101, 0.103, 0.105, 0.11];
    let stop = -0.148f32;
    for gap in gaps {
        let (mut world, body) = wall_and_body(gap, 1.0, false);
        for _ in 0..12 {
            world.step(1.0 / 60.0, 4);
            assert!(
                world.position(body).x < stop,
                "gap {gap}: x={}",
                world.position(body).x
            );
        }
    }
}

fn count_passing(shapes: &[(Geometry, V3)], speed: f32) -> usize {
    let mut numbers = SweepNumbers::new(5);
    let mut passed = 0usize;
    for _ in 0..200 {
        let mut world = sweep_world(1);
        let wall = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        world.add_shape(
            wall,
            &Geometry::Box {
                half_extents: V3::new(0.05, 10.0, 10.0),
            },
            ShapeDef::default(),
        );
        let axis = numbers.point(1.0).normalize();
        let turn = Quat::from_axis_angle(numbers.point(PI).x, axis);
        let mut definition = BodyDef::new(
            BodyType::Dynamic,
            V3::new(-0.6 + numbers.point(0.3).x, 0.0, 0.0),
            turn,
        );
        definition.linear_velocity = V3::new(speed, 0.0, 0.0);
        let body = world.create_body(definition);
        for (shape, place) in shapes {
            let mut part = ShapeDef::default();
            part.position = *place;
            world.add_shape(body, shape, part);
        }
        for _ in 0..12 {
            world.step(1.0 / 60.0, 4);
        }
        if world.center(body).x > 0.0 {
            passed += 1;
        }
    }
    passed
}

#[test]
fn turned_bodies_do_not_swing_through_a_thin_wall() {
    assert_eq!(
        count_passing(
            &[(
                Geometry::Box {
                    half_extents: V3::splat(0.1),
                },
                V3::ZERO,
            )],
            30.0
        ),
        0
    );
    assert_eq!(
        count_passing(
            &[(
                Geometry::Capsule {
                    half_height: 0.2,
                    radius: 0.05,
                },
                V3::ZERO,
            )],
            30.0
        ),
        0
    );
    assert_eq!(
        count_passing(
            &[(
                Geometry::Hull {
                    points: vec![
                        V3::new(-0.15, -0.1, -0.1),
                        V3::new(0.2, -0.05, 0.0),
                        V3::new(0.0, 0.2, 0.05),
                        V3::new(0.0, 0.0, 0.2),
                    ],
                },
                V3::ZERO,
            )],
            30.0
        ),
        0
    );
}

#[test]
fn two_joined_balls_do_not_swing_through_a_thin_wall() {
    assert_eq!(
        count_passing(
            &[
                (Geometry::Sphere { radius: 0.05 }, V3::new(0.1, 0.0, 0.0)),
                (Geometry::Sphere { radius: 0.05 }, V3::new(-0.1, 0.0, 0.0)),
            ],
            60.0
        ),
        0
    );
}

#[test]
fn rolling_capsule_is_not_held_back_by_the_floor() {
    let mut world = World::new(WorldDef::default());
    let floor = world.create_body(BodyDef::new(
        BodyType::Static,
        V3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
    ));
    world.add_shape(
        floor,
        &Geometry::Box {
            half_extents: V3::new(50.0, 0.5, 50.0),
        },
        ShapeDef::default(),
    );
    let mut definition = BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.02, 0.0),
        Quat::from_axis_angle(PI / 2.0, V3::new(1.0, 0.0, 0.0)),
    );
    definition.linear_velocity = V3::new(30.0, 0.0, 0.0);
    definition.angular_velocity = V3::new(0.0, 0.0, -30.0 / 0.02);
    let capsule = world.create_body(definition);
    world.add_shape(
        capsule,
        &Geometry::Capsule {
            half_height: 0.5,
            radius: 0.02,
        },
        ShapeDef::default(),
    );
    for _ in 0..60 {
        world.step(1.0 / 60.0, 4);
    }
    assert!(world.position(capsule).x > 24.0);
}

fn simulate_bullets(workers: usize) -> Vec<V3> {
    let mut numbers = SweepNumbers::new(3);
    let mut world = sweep_world(workers);
    for axis in 0..3 {
        for side in [-10.5f32, 10.5] {
            let mut center = V3::ZERO;
            let mut half = V3::splat(11.0);
            center.set_axis(axis, side);
            half.set_axis(axis, 0.5);
            let wall = world.create_body(BodyDef::new(BodyType::Static, center, Quat::IDENTITY));
            world.add_shape(wall, &Geometry::Box { half_extents: half }, ShapeDef::default());
        }
    }
    for _ in 0..60 {
        let pos = numbers.point(8.0);
        let b = world.create_body(BodyDef::new(BodyType::Static, pos, Quat::IDENTITY));
        world.add_shape(
            b,
            &Geometry::Box {
                half_extents: V3::splat(0.4),
            },
            ShapeDef::default(),
        );
    }
    let bodies: Vec<i32> = (0..160)
        .map(|_| {
            let mut definition = BodyDef::new(BodyType::Dynamic, numbers.point(9.0), Quat::IDENTITY);
            definition.bullet = true;
            definition.linear_velocity = numbers.point(40.0);
            let body = world.create_body(definition);
            let mut sd = ShapeDef::default();
            sd.friction = 0.0;
            sd.restitution = 1.0;
            world.add_shape(body, &Geometry::Sphere { radius: 0.1 }, sd);
            body
        })
        .collect();
    let mut fastest = 0usize;
    for _ in 0..240 {
        world.step(1.0 / 60.0, 4);
        fastest = fastest.max(world.fast.len());
    }
    assert!(fastest > 64);
    bodies.into_iter().map(|b| world.position(b)).collect()
}

#[test]
fn bullets_stop_at_walls_the_same_with_any_number_of_workers() {
    let positions = simulate_bullets(1);
    let inside = positions
        .iter()
        .filter(|p| p.x.abs().max(p.y.abs()).max(p.z.abs()) < 10.0)
        .count();
    assert_eq!(inside, 160);
    assert_eq!(positions, simulate_bullets(4));
}

fn thin_plank_setup(geometry: &Geometry, rotation: Quat) -> (World, i32) {
    let mut world = World::new(WorldDef::new(V3::ZERO));
    let floor = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    world.add_shape(
        floor,
        &Geometry::Mesh {
            vertices: vec![
                V3::new(-9.0, 0.0, -9.0),
                V3::new(-9.0, 0.0, 9.0),
                V3::new(9.0, 0.0, 0.0),
            ],
            indices: vec![0, 1, 2],
        },
        ShapeDef::default(),
    );
    let body = world.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(0.0, 0.07, 0.0),
        rotation,
    ));
    assert!(world.add_shape(body, geometry, ShapeDef::default()) >= 0);
    (world, body)
}

fn thin_plank_height(plank: &Geometry, rotation: Quat) -> f32 {
    let (mut world, body) = thin_plank_setup(plank, rotation);
    world.set_linear_velocity(body, V3::new(0.0, -8.0, 0.0));
    world.step(1.0 / 60.0, 4);
    world.position(body).y
}

#[test]
fn plank_modelled_at_an_angle_stops_at_the_floor_like_a_straight_one() {
    let half = V3::new(0.4, 0.01, 0.4);
    let tilt = Quat::from_axis_angle(PI / 4.0, V3::new(0.0, 0.0, 1.0));
    let corners: Vec<V3> = (0..8)
        .map(|i| {
            half * V3::new(
                if (i & 1) == 0 { 1.0 } else { -1.0 },
                if (i & 2) == 0 { 1.0 } else { -1.0 },
                if (i & 4) == 0 { 1.0 } else { -1.0 },
            )
        })
        .collect();
    let tilted = Geometry::Hull {
        points: corners.iter().map(|&c| rotate(tilt, c)).collect(),
    };
    assert!(thin_plank_height(&Geometry::Box { half_extents: half }, Quat::IDENTITY) > 0.0);
    assert!(thin_plank_height(&Geometry::Hull { points: corners }, Quat::IDENTITY) > 0.0);
    assert!(thin_plank_height(&tilted, tilt.conjugate()) > 0.0);
}

#[test]
fn a_hull_is_as_thin_as_its_narrowest_side() {
    let half = V3::new(0.4, 0.01, 0.4);
    let tilt = Quat::from_axis_angle(PI / 4.0, V3::new(0.0, 0.0, 1.0));
    let corners: Vec<V3> = (0..8)
        .map(|i| {
            half * V3::new(
                if (i & 1) == 0 { 1.0 } else { -1.0 },
                if (i & 2) == 0 { 1.0 } else { -1.0 },
                if (i & 4) == 0 { 1.0 } else { -1.0 },
            )
        })
        .collect();
    let tilted = Geometry::Hull {
        points: corners.iter().map(|&c| rotate(tilt, c)).collect(),
    };
    let min_extent = |g: &Geometry| -> f32 {
        let (world, body) = thin_plank_setup(g, Quat::IDENTITY);
        world.sims[body as usize].min_extent
    };
    assert_approx(
        min_extent(&Geometry::Hull { points: corners }),
        0.01,
        0.0001,
        "corners min_extent",
    );
    assert_approx(min_extent(&tilted), 0.01, 0.0001, "tilted min_extent");
    let mut rim: Vec<V3> = (0..16)
        .map(|i| {
            let angle = (i as f32) * PI / 8.0;
            V3::new(0.4 * angle.cos(), -0.4, 0.4 * angle.sin())
        })
        .collect();
    rim.push(V3::new(0.0, 0.4, 0.0));
    assert_approx(
        min_extent(&Geometry::Hull { points: rim }),
        0.35,
        0.02,
        "cone min_extent",
    );
}

#[test]
fn heightfield_bounds_raycast_debug_shapes_and_collision() {
    let mut world = World::new(WorldDef::new(V3::new(0.0, -10.0, 0.0)));
    let ground = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let samples = Arc::new(RwLock::new(HeightSamples::new(vec![2.0; 16], 4, 4, 0.0)));
    let ids = world.add_heightfield(
        ground,
        Arc::clone(&samples),
        V3::splat(1.0),
        ShapeDef::default(),
        None,
    );
    assert_eq!(ids.len(), 1);

    let aabb = world.shape_aabb(ids[0], world.transform(ground));
    assert_approx(aabb.lower.x, 0.0, 0.001, "lower.x");
    assert_approx(aabb.upper.x, 3.0, 0.001, "upper.x");
    assert_approx(aabb.lower.y, 2.0, 0.001, "lower.y");
    assert_approx(aabb.upper.y, 2.0, 0.001, "upper.y");

    let hit = world
        .ray_cast_closest(V3::new(1.5, 10.0, 1.5), V3::new(1.5, -5.0, 1.5), u32::MAX)
        .unwrap();
    assert_eq!(hit.shape, ids[0]);
    assert_approx(hit.point.y, 2.0, 0.001, "hit.y");

    let colliders = world.particle_colliders(16, false);
    assert_eq!(colliders.len(), 1);
    assert_approx(colliders[0].half.x, 1.5, 0.001, "collider half.x");

    samples.write().unwrap().set_height(5.0, 5);
    world.refit_heightfield(ids[0]);
    let updated_aabb = world.shape_aabb(ids[0], world.transform(ground));
    assert_approx(updated_aabb.upper.y, 5.0, 0.001, "updated upper.y");

    let ball = world.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(1.5, 6.0, 1.5),
        Quat::IDENTITY,
    ));
    world.add_shape(ball, &Geometry::Sphere { radius: 0.5 }, ShapeDef::default());
    for _ in 0..60 {
        world.step(1.0 / 60.0, 4);
    }
    assert!(world.transform(ball).p.y > 1.5);
}

#[test]
fn a_box_rests_on_every_quarter_of_a_block_with_a_raised_corner() {
    for raised in [0.0f32, 0.0005, 0.001, 0.002, 0.004] {
        for (x, z) in [(0.25f32, 0.25f32), (-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25)] {
            let mut world = World::new(WorldDef::default());
            let mut block: Vec<V3> = grid_points(2, 2, 2)
                .into_iter()
                .map(|p| p - V3::splat(0.5))
                .collect();
            block[7].y += raised;
            let g = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
            world.add_shape(g, &Geometry::Hull { points: block }, ShapeDef::default());
            let bx = world.create_body(BodyDef::new(
                BodyType::Dynamic,
                V3::new(x, 0.8, z),
                Quat::IDENTITY,
            ));
            world.add_shape(
                bx,
                &Geometry::Box {
                    half_extents: V3::splat(0.05),
                },
                ShapeDef::default(),
            );
            for _ in 0..120 {
                world.step(1.0 / 60.0, 4);
            }
            assert_approx(
                world.position(bx).y,
                0.55,
                0.005,
                &format!("corner higher by {raised}, box at {x}, {z}"),
            );
        }
    }
}

#[test]
fn world_shape_mass_matches_hull_builder_mass() {
    let mut rng = Random::new(0xB01D);
    let mut world = World::new(WorldDef::default());
    let mut frustum = ring_points(12, -0.4, 1.0);
    frustum.extend(ring_points(7, 0.6, 0.5));
    let ellipsoid: Vec<V3> = (0..20)
        .map(|_| {
            let v = V3::new(
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0) + 0.001,
                rng.range(-1.0, 1.0),
            )
            .norm_or_zero();
            v * V3::new(1.0, 0.3, 2.0)
        })
        .collect();
    let shifted_grid: Vec<V3> = grid_points(3, 2, 4)
        .into_iter()
        .map(|p| p * V3::new(0.5, 1.0, 0.3) + V3::new(2.0, 0.0, -1.0))
        .collect();
    for points in [frustum, ellipsoid, shifted_grid] {
        let hull = HullBuilder::hull(&points).unwrap();
        let mass = HullBuilder::mass_build(&hull, 2.0);
        let size = mass.inertia.cols[0].x + mass.inertia.cols[1].y + mass.inertia.cols[2].z;
        let b = world.create_body(BodyDef::default());
        let shape = world.add_shape(b, &Geometry::Hull { points }, ShapeDef::default());
        let found = world.shape_mass(shape);
        let density = world.shapes[shape as usize].density;
        assert_approx(found.mass * 2.0, mass.mass * density, 1e-4 * mass.mass * density, "mass");
        assert_approx((found.center - mass.center).len(), 0.0, 1e-4, "center");
        assert_approx(
            found.inertia.cols[1].y * 2.0,
            mass.inertia.cols[1].y * density,
            1e-4 * size * density,
            "Iyy",
        );
    }
}

#[test]
fn a_box_rests_on_a_hull_with_a_point_inside_its_top_face() {
    let mut world = make_world(1);
    let ground = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    let mut pts = vec![V3::new(0.0, 1.0, 0.0)];
    pts.extend(cube_corners());
    world.add_shape(ground, &Geometry::Hull { points: pts }, ShapeDef::default());
    let bx = world.create_body(BodyDef::new(
        BodyType::Dynamic,
        V3::new(-0.6, 1.1, -0.2),
        Quat::IDENTITY,
    ));
    world.add_shape(
        bx,
        &Geometry::Box {
            half_extents: V3::splat(0.1),
        },
        ShapeDef::default(),
    );
    for _ in 0..60 {
        world.step(1.0 / 60.0, 4);
    }
    assert_approx(world.position(bx).y, 1.1, 0.02, "box y");
}

fn fall_hull(points: Vec<V3>, place: V3, ground: V3) -> (World, i32) {
    let mut world = make_world(1);
    let g = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    world.add_shape(g, &Geometry::Box { half_extents: ground }, ShapeDef::default());
    let body = world.create_body(BodyDef::new(BodyType::Dynamic, place, Quat::IDENTITY));
    world.add_shape(body, &Geometry::Hull { points }, ShapeDef::default());
    (world, body)
}

#[test]
fn a_hull_over_the_rim_of_a_box_touches_it_world() {
    let past_the_rim = vec![
        V3::new(0.2, 0.0, -0.3),
        V3::new(0.2, 0.2, -0.3),
        V3::new(-0.1, 0.0, -0.1),
        V3::new(-0.1, -0.1, 0.3),
    ];
    let on_the_top = vec![
        V3::new(0.1, 0.2, 0.2),
        V3::new(-0.1, 0.2, 0.3),
        V3::new(-0.3, -0.1, -0.2),
        V3::new(-0.1, 0.0, 0.1),
    ];
    for (points, place) in [
        (past_the_rim, V3::new(0.5, 0.5, -0.5)),
        (on_the_top, V3::new(0.4, 0.5, -0.2)),
    ] {
        let (mut world, body) = fall_hull(points, place, V3::splat(0.5));
        world.step(1.0 / 60.0, 4);
        assert_eq!(world.touching_contact_count(), 1, "{place:?}");
        assert!(world.position(body).y > place.y, "{place:?}");
    }
}

#[test]
fn a_hull_lies_still_on_a_floor() {
    let mut random = Random::new(5);
    for corners in [8usize, 16] {
        for start in 0..20 {
            let points: Vec<V3> = (0..corners)
                .map(|_| {
                    V3::new(
                        random.range(-1.0, 1.0),
                        random.range(-1.0, 1.0),
                        random.range(-1.0, 1.0),
                    )
                    .norm_or_zero()
                        * 0.3
                })
                .collect();
            let (mut world, body) = fall_hull(
                points.clone(),
                V3::new(0.0, 0.9, 0.0),
                V3::new(20.0, 0.5, 20.0),
            );
            for _ in 0..600 {
                world.step(1.0 / 60.0, 4);
            }
            assert!(!world.is_awake(body), "{corners} corners, start {start}");
            let lowest = points
                .iter()
                .map(|&p| world.position(body).y + world.rotation(body).act(p).y)
                .fold(f32::INFINITY, f32::min);
            assert!(lowest > 0.49, "{corners} corners, start {start}: {lowest}");
        }
    }
}

fn tree_vector(r: &mut Random, reach: f32) -> V3 {
    V3::new(
        r.range(-reach, reach),
        r.range(-reach, reach),
        r.range(-reach, reach),
    )
}

fn query_crowd(r: &mut Random) -> World {
    let mut world = World::new(WorldDef::new(V3::ZERO));
    for i in 0..31u32 {
        let angle = r.range(0.0, 3.0);
        let axis = (tree_vector(r, 1.0) + V3::new(0.0, 2.0, 0.0)).normalize();
        let turn = Quat::from_axis_angle(angle, axis);
        let pos = tree_vector(r, 6.0);
        let bt = if i % 3 == 0 {
            BodyType::Dynamic
        } else {
            BodyType::Static
        };
        let body = world.create_body(BodyDef::new(bt, pos, turn));
        let mut shape = ShapeDef::default();
        shape.category = 1u32 << i;
        let geom = match i % 4 {
            0 => Geometry::Sphere {
                radius: r.range(0.3, 1.5),
            },
            1 => Geometry::Capsule {
                half_height: r.range(0.2, 2.0),
                radius: r.range(0.2, 0.8),
            },
            2 => Geometry::Box {
                half_extents: V3::new(r.range(0.2, 2.0), r.range(0.2, 2.0), r.range(0.2, 2.0)),
            },
            _ => Geometry::Mesh {
                vertices: vec![
                    tree_vector(r, 2.0),
                    tree_vector(r, 2.0),
                    tree_vector(r, 2.0),
                ],
                indices: vec![0, 1, 2],
            },
        };
        world.add_shape(body, &geom, shape);
    }
    world
}

#[test]
fn ray_finds_the_nearest_of_many_shapes() {
    let mut r = Random::new(13);
    let world = query_crowd(&mut r);
    let mut hits = 0usize;
    for i in 0..600usize {
        let from = tree_vector(&mut r, 14.0);
        let mut to = tree_vector(&mut r, 14.0);
        if i % 5 == 0 {
            to.set_axis(i % 3, from.axis(i % 3));
        }
        let single: Vec<_> = (0..31u32)
            .filter_map(|bit| world.ray_cast_closest(from, to, 1u32 << bit))
            .collect();
        let hit = world.ray_cast_closest(from, to, u32::MAX);
        let min_frac = single
            .iter()
            .map(|h| h.fraction)
            .reduce(f32::min);
        assert_eq!(hit.map(|h| h.fraction), min_frac);
        if let Some(h) = hit {
            hits += 1;
            assert!(single
                .iter()
                .any(|s| s.shape == h.shape && s.point == h.point && s.normal == h.normal));
        }
    }
    assert!(hits > 100);
}

#[test]
fn swept_shape_stops_at_the_first_of_many_shapes() {
    let mut r = Random::new(14);
    let world = query_crowd(&mut r);
    let mut hits = 0usize;
    let mut clear = 0usize;
    let mut touched = Vec::new();
    for i in 0..300usize {
        let shape = match i % 3 {
            0 => QueryShape::Sphere { radius: 0.4 },
            1 => QueryShape::Capsule {
                half_height: 0.6,
                radius: 0.3,
            },
            _ => QueryShape::Box {
                half_extents: V3::new(0.5, 0.3, 0.7),
            },
        };
        let p = tree_vector(&mut r, 14.0);
        let angle = r.range(0.0, 3.0);
        let start = Transform::new(p, Quat::from_axis_angle(angle, V3::new(0.0, 0.0, 1.0)));
        let target = tree_vector(&mut r, 6.0);
        let scale = r.range(0.4, 1.6);
        let mut path = (target - start.p) * scale;
        if i % 4 == 0 {
            path.set_axis(i % 3, 0.0);
        }
        let single: Vec<_> = (0..31u32)
            .filter_map(|bit| world.shape_cast(shape, start, path, 1u32 << bit))
            .collect();
        let hit = world.shape_cast(shape, start, path, u32::MAX);
        let min_frac = single.iter().map(|h| h.fraction).reduce(f32::min);
        assert_eq!(hit.map(|h| h.fraction), min_frac);
        if let Some(h) = hit {
            assert!(single
                .iter()
                .any(|s| s.shape == h.shape && s.point == h.point && s.normal == h.normal));
            hits += 1;
        } else {
            clear += 1;
        }
        let free = hit.map_or(1.0, |h| h.fraction) - 0.002;
        if free > 0.0 {
            for step in 0..40 {
                world.overlap(
                    shape,
                    Transform::new(start.p + path * (free * (step as f32) / 39.0), start.q),
                    u32::MAX,
                    &mut touched,
                );
                assert!(touched.is_empty(), "cast {i}, step {step}");
            }
        }
    }
    assert!(hits > 100);
    assert!(clear > 30);
}

#[test]
fn swept_shape_finds_a_target_far_from_the_origin() {
    for distance in [0.0f32, 1_000.0, 1_000_000.0, 10_000_000.0, -10_000_000.0] {
        for bt in [BodyType::Static, BodyType::Dynamic] {
            let mut world = World::new(WorldDef::new(V3::ZERO));
            let body = world.create_body(BodyDef::new(
                bt,
                V3::new(distance, 0.0, 0.0),
                Quat::IDENTITY,
            ));
            let target = world.add_shape(body, &Geometry::Sphere { radius: 0.4 }, ShapeDef::default());
            for drift in [-1.0f32, 1.0] {
                let hit = world
                    .shape_cast(
                        QueryShape::Sphere { radius: 0.4 },
                        Transform::new(V3::new(distance, 4.0, 0.0), Quat::IDENTITY),
                        V3::new(drift, -16.0, 0.0),
                        u32::MAX,
                    )
                    .unwrap_or_else(|| panic!("{distance} {drift}"));
                assert_eq!(hit.shape, target);
                assert_approx(hit.fraction, 0.2, 0.01, &format!("{distance} {drift}"));
            }
        }
    }
}

#[test]
fn ray_meets_a_heightfield_where_it_meets_its_triangles() {
    let mut r = Random::new(15);
    let columns = 9usize;
    let rows = 7usize;
    for cell in [
        V3::new(1.0, 1.0, 1.0),
        V3::new(-0.75, 2.0, 1.25),
        V3::new(1.5, -0.5, -1.0),
    ] {
        let heights: Vec<f32> = (0..(columns * rows)).map(|_| r.range(-1.0, 1.0)).collect();
        let vertices: Vec<V3> = heights
            .iter()
            .enumerate()
            .map(|(i, &h)| V3::new((i % columns) as f32, h, (i / columns) as f32) * cell)
            .collect();
        let mut indices: Vec<i32> = Vec::new();
        for z in 0..(rows - 1) {
            for x in 0..(columns - 1) {
                let a = (z * columns + x) as i32;
                let b = a + 1;
                let c = a + (columns as i32);
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mut field = World::new(WorldDef::default());
        let mut mesh = World::new(WorldDef::default());
        let fb = field.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        field.add_shape(
            fb,
            &Geometry::Heightfield {
                heights,
                rows,
                columns,
                cell_size: cell,
            },
            ShapeDef::default(),
        );
        let mb = mesh.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        mesh.add_shape(mb, &Geometry::Mesh { vertices, indices }, ShapeDef::default());
        let middle = V3::new(4.0, 0.0, 3.0) * cell;
        let mut hits = 0usize;
        for i in 0..400usize {
            let from = middle + tree_vector(&mut r, 7.0) * V3::new(1.0, 0.4, 1.0);
            let mut to = middle + tree_vector(&mut r, 7.0) * V3::new(1.0, 0.4, 1.0);
            if i % 5 == 0 {
                to.set_axis(i % 3, from.axis(i % 3));
            }
            let a = field.ray_cast_closest(from, to, u32::MAX);
            let b = mesh.ray_cast_closest(from, to, u32::MAX);
            assert_eq!(a.map(|h| h.fraction), b.map(|h| h.fraction));
            assert_eq!(a.map(|h| h.normal), b.map(|h| h.normal));
            assert_eq!(a.map(|h| h.point), b.map(|h| h.point));
            if a.is_some() {
                hits += 1;
            }
        }
        assert!(hits > 100);
    }
}

fn tri_ray_world(geometry: &Geometry) -> World {
    let mut world = World::new(WorldDef::default());
    let body = world.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
    assert!(world.add_shape(body, geometry, ShapeDef::default()) >= 0);
    world
}

#[test]
fn shared_diagonal_from_both_sides_across_dominant_axes() {
    let vertices = vec![
        V3::ZERO,
        V3::new(1.0, 0.0, 0.0),
        V3::new(0.0, 0.0, 1.0),
        V3::new(1.0, 0.0, 1.0),
    ];
    for indices in [vec![0, 2, 1, 1, 2, 3], vec![3, 2, 1, 1, 2, 0]] {
        let w = tri_ray_world(&Geometry::Mesh {
            vertices: vertices.clone(),
            indices,
        });
        for i in 0..=32 {
            let x = (i as f32) / 32.0;
            let target = V3::new(x, 0.0, 1.0 - x);
            for delta in [
                V3::new(8191.0, 257.0, -313.0),
                V3::new(-433.0, 8191.0, 73.0),
                V3::new(173.0, -137.0, 8191.0),
            ] {
                for d in [delta, -delta] {
                    let hit = w
                        .ray_cast_closest(target - d, target + d, u32::MAX)
                        .unwrap_or_else(|| panic!("{target:?}, {d:?}"));
                    assert_eq!(hit.fraction, 0.5);
                    assert_eq!(hit.point, target);
                    assert_eq!(hit.normal, V3::new(0.0, if d.y > 0.0 { -1.0 } else { 1.0 }, 0.0));
                }
            }
        }
    }
}

#[test]
fn no_tolerance_band_outside_triangle() {
    let w = tri_ray_world(&Geometry::Mesh {
        vertices: vec![V3::ZERO, V3::new(1.0, 0.0, 0.0), V3::new(0.0, 0.0, 1.0)],
        indices: vec![0, 1, 2],
    });
    let cast = |x: f32| w.ray_cast_closest(V3::new(x, 1.0, 0.5), V3::new(x, -1.0, 0.5), u32::MAX);
    assert!(cast(0.5f32.next_up()).is_none());
    assert!(cast(0.5f32).is_some());
    assert!(cast(0.5f32.next_down()).is_some());
}

#[test]
fn short_rays_and_half_open_segment() {
    let w = tri_ray_world(&Geometry::Mesh {
        vertices: vec![
            V3::ZERO,
            V3::new(0.001, 0.0, 0.0),
            V3::new(0.0, 0.0, 0.001),
        ],
        indices: vec![0, 1, 2],
    });
    let p = V3::new(0.00025, 0.0, 0.00025);
    let d = V3::new(0.0, 1e-8, 0.0);
    assert_eq!(w.ray_cast_closest(p + d, p - d, u32::MAX).map(|h| h.fraction), Some(0.5));
    assert_eq!(w.ray_cast_closest(p, p - d, u32::MAX).map(|h| h.fraction), Some(0.0));
    assert!(w.ray_cast_closest(p + d, p, u32::MAX).is_none());
    assert!(w.ray_cast_closest(p, p, u32::MAX).is_none());
    assert!(w.ray_cast_closest(p, V3::ZERO, u32::MAX).is_none());
}

#[test]
fn heightfield_boundary_uses_stored_vertex_coordinates() {
    for width in [0.1f32, -0.1] {
        let w = tri_ray_world(&Geometry::Heightfield {
            heights: vec![0.0; 28],
            rows: 2,
            columns: 14,
            cell_size: V3::new(width, 1.0, 1.0),
        });
        let x = 13.0 * width;
        let cast = |x: f32| {
            w.ray_cast_closest(V3::new(x, 2.0, 0.25), V3::new(x, -2.0, 0.25), u32::MAX)
        };
        assert_eq!(cast(x).map(|h| h.point), Some(V3::new(x, 0.0, 0.25)));
        assert!(cast(if width > 0.0 { x.next_up() } else { x.next_down() }).is_none());
        assert!(cast(if width > 0.0 { x.next_down() } else { x.next_up() }).is_some());
    }
}

fn sleeping_pair(first: BodyType, x: f32, y: f32) -> (World, i32, i32) {
    let mut w = make_world(1);
    sleep_ground(&mut w);
    let a = sleep_box(&mut w, 0.0, 0.5, first);
    let b = sleep_box(&mut w, x, y, BodyType::Dynamic);
    for _ in 0..600 {
        if w.is_sleeping() {
            break;
        }
        w.step(1.0 / 60.0, 4);
    }
    assert!(w.is_sleeping());
    (w, a, b)
}

#[test]
fn a_collision_wakes_and_moves_a_sleeping_body() {
    let (mut w, a, b) = sleeping_pair(BodyType::Dynamic, 3.0, 0.5);
    let resting = w.position(b);
    w.set_linear_velocity(a, V3::new(12.0, 0.0, 0.0));
    assert!(!w.is_awake(b));
    for _ in 0..60 {
        if w.is_awake(b) {
            break;
        }
        w.step(1.0 / 60.0, 4);
    }
    assert!(w.is_awake(b));
    run_steps(&mut w, 10, 60.0);
    assert!(w.position(b).x > resting.x + 0.1);
}

#[test]
fn a_fixed_joint_wakes_its_partner_and_transmits_impulses() {
    let (mut w, a, b) = sleeping_pair(BodyType::Dynamic, 1.5, 0.5);
    let mut joint = JointDef::new(JointType::Fixed, a, b);
    joint.world_anchor = Some(V3::new(0.75, 0.5, 0.0));
    assert!(w.create_joint(joint) >= 0);
    assert!(w.is_awake(b));
    w.step(1.0 / 60.0, 4);
    let before = w.position(b);
    for _ in 0..20 {
        w.apply_linear_impulse(a, V3::new(0.0, 0.0, 2.0 * w.mass(a)), None);
        w.step(1.0 / 60.0, 4);
    }
    assert!(w.position(b).z > before.z + 0.1);
    assert!(w.linear_velocity(b).z > 0.1);
}

#[test]
fn a_platform_wakes_its_rider_before_the_next_step() {
    let (mut w, platform, rider) = sleeping_pair(BodyType::Kinematic, 0.0, 1.5);
    assert!(!w.is_awake(rider));
    w.set_linear_velocity(platform, V3::new(1.0, 0.0, 0.0));
    assert!(w.is_awake(rider));
}

#[test]
fn a_chain_of_one_hundred_boxes_counts_every_joint_immediately() {
    let mut w = make_world(1);
    let boxes: Vec<_> = (0..100)
        .map(|i| sleep_box(&mut w, i as f32 * 1.5, 3.0, BodyType::Dynamic))
        .collect();
    assert_eq!(w.joint_count, 0);
    for (i, pair) in boxes.windows(2).enumerate() {
        let mut joint = JointDef::new(JointType::Ball, pair[0], pair[1]);
        joint.world_anchor = Some((w.position(pair[0]) + w.position(pair[1])) * 0.5);
        assert!(w.create_joint(joint) >= 0);
        assert_eq!(w.joint_count, i + 1);
    }
    assert!(w.create_joint(JointDef::new(JointType::Ball, boxes[0], boxes[0])) < 0);
    assert_eq!(w.joint_count, 99);
    w.step(1.0 / 60.0, 4);
    assert_eq!(w.joint_count, 99);
}

#[test]
fn large_impulse_and_force_on_tiny_body_clamp_speed_instead_of_zeroing() {
    let tiny = Geometry::Box {
        half_extents: V3::splat(1e-3),
    };
    let mut shape = ShapeDef::default();
    shape.density = 1e-4;

    let mut impulse_world = make_world(1);
    let b = impulse_world.create_body(BodyDef::new(BodyType::Dynamic, V3::ZERO, Quat::IDENTITY));
    assert!(impulse_world.add_shape(b, &tiny, shape) >= 0);
    impulse_world.apply_linear_impulse(b, V3::new(1e10, 0.0, 0.0), None);
    let iv = impulse_world.linear_velocity(b);
    assert_approx(iv.x, 400.0, 1e-3, "impulse linear x");
    assert_approx(iv.y, 0.0, 1e-3, "impulse linear y");
    assert_approx(iv.z, 0.0, 1e-3, "impulse linear z");

    for (workers, label) in [(1, "serial"), (2, "parallel")] {
        let mut d = WorldDef::new(V3::ZERO);
        d.workers = workers;
        d.parallel_solve_bundles = 1;
        d.max_linear_speed = 400.0;
        let mut w = World::new(d);
        w.watchdog.enabled = false;
        let floor = w.create_body(BodyDef::new(BodyType::Static, V3::ZERO, Quat::IDENTITY));
        assert!(
            w.add_shape(
                floor,
                &Geometry::Box {
                    half_extents: V3::splat(1.0),
                },
                ShapeDef::default(),
            ) >= 0
        );
        let body = w.create_body(BodyDef::new(BodyType::Dynamic, V3::new(0.0, 5.0, 0.0), Quat::IDENTITY));
        assert!(w.add_shape(body, &tiny, shape) >= 0);
        let partner = w.create_body(BodyDef::new(BodyType::Dynamic, V3::new(0.0, 1.0, 0.0), Quat::IDENTITY));
        assert!(w.add_shape(partner, &Geometry::Sphere { radius: 0.2 }, ShapeDef::default()) >= 0);
        let dt = 1.0 / 60.0;
        let max_angular = 0.25 * loom_physics::math::SWIFT_FLOAT_PI / dt;
        w.apply_force(body, V3::new(5e11, 1e12, 0.0), None);
        w.apply_torque(body, V3::new(0.0, 0.0, 1e12));
        w.step(dt, 1);
        let v = w.linear_velocity(body);
        let inv = 5.0_f32.sqrt();
        assert_approx(v.x, 400.0 / inv, 1e-2, &format!("{label} linear x"));
        assert_approx(v.y, 800.0 / inv, 1e-2, &format!("{label} linear y"));
        assert_approx(v.z, 0.0, 1e-3, &format!("{label} linear z"));
        let ang = w.angular_velocity(body);
        assert_approx(ang.z, max_angular, 1e-2, &format!("{label} angular z"));
    }
}

#[test]
fn add_poly_rejects_invalid_face_vertex_ranges() {
    use loom_physics::shapes::Face;

    let mut w = make_world(1);
    let tetra = [
        V3::new(0.0, 0.0, 0.0),
        V3::new(1.0, 0.0, 0.0),
        V3::new(0.0, 1.0, 0.0),
        V3::new(0.0, 0.0, 1.0),
    ];
    let valid = HullBuilder::hull(&tetra).expect("valid tetrahedron");
    assert!(w.add_poly(&valid, false) >= 0);

    let mut negative_first = valid.clone();
    negative_first.faces[0] = Face { first: -1, count: 3 };
    assert_eq!(w.add_poly(&negative_first, false), -1);

    let mut out_of_bounds = valid.clone();
    let last = out_of_bounds.faces.len() - 1;
    out_of_bounds.faces[last].first += 1;
    assert_eq!(w.add_poly(&out_of_bounds, false), -1);

    let mut overlapping_short = valid.clone();
    for face in &mut overlapping_short.faces {
        face.first = 0;
    }
    overlapping_short.face_verts.truncate(3);
    assert_eq!(w.add_poly(&overlapping_short, false), -1);

    let mut overlapping_same_len = valid.clone();
    overlapping_same_len.faces[1].first = 0;
    assert_eq!(w.add_poly(&overlapping_same_len, false), -1);

    let mut reordered = valid.clone();
    reordered.faces.swap(0, 1);
    assert_eq!(w.add_poly(&reordered, false), -1);

    let mut trailing = valid.clone();
    trailing.face_verts.push(0);
    assert_eq!(w.add_poly(&trailing, false), -1);
}
