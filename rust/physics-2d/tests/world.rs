#![forbid(unsafe_code)]

use loom_physics_2d::admission::WorldDef;
use loom_physics_2d::geometry::Geometry;
use loom_physics_2d::joints::{JointDef, JointType};
use loom_physics_2d::math::{Transform, V2, length};
use loom_physics_2d::types::{BodyDef, BodyType, ShapeDef};
use loom_physics_2d::world::World;

const DT: f32 = 1.0 / 60.0;

fn at(x: f32, y: f32) -> V2 {
    V2::new(x, y)
}

fn add(world: &mut World, kind: BodyType, position: V2, width: f32, height: f32) -> i32 {
    let body = world.create_body(&BodyDef::new(kind, position));
    assert!(world.add_shape(body, &Geometry::rectangle(width, height), &ShapeDef::default()) >= 0);
    body
}

fn world_with_floor() -> World {
    let mut world = World::new(WorldDef::default());
    add(&mut world, BodyType::Static, at(0.0, -0.5), 40.0, 1.0);
    world
}

fn run(world: &mut World, steps: usize) {
    for _ in 0..steps {
        world.step(DT, 4);
    }
}

#[test]
fn box_comes_to_rest_and_sleeps_until_it_is_pushed() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 2.0), 1.0, 1.0);
    run(&mut world, 240);
    assert!((world.position(body).y - 0.5).abs() < 0.02);
    assert!(!world.is_awake(body));
    assert!(world.is_sleeping());
    let rest = world.position(body);
    run(&mut world, 60);
    assert_eq!(world.position(body), rest);
    world.apply_linear_impulse(body, at(3.0, 0.0), None);
    assert!(world.is_awake(body));
    run(&mut world, 10);
    assert!(world.position(body).x > rest.x);
}

#[test]
fn falling_asleep_takes_no_new_memory() {
    let mut world = world_with_floor();
    let boxes: Vec<i32> =
        (0..10).map(|i| add(&mut world, BodyType::Dynamic, at(0.0, 0.5 + i as f32), 1.0, 1.0)).collect();
    run(&mut world, 5);
    let bytes = world.memory_bytes();
    run(&mut world, 240);
    assert!(boxes.iter().all(|&body| !world.is_awake(body)));
    assert_eq!(world.memory_bytes(), bytes);
}

#[test]
fn stack_stands_and_keeps_its_buffers() {
    let mut world = world_with_floor();
    let boxes: Vec<i32> =
        (0..10).map(|i| add(&mut world, BodyType::Dynamic, at(0.0, 0.5 + i as f32), 1.0, 1.0)).collect();
    world.configure(WorldDef { enable_sleep: false, ..WorldDef::default() });
    run(&mut world, 120);
    let bytes = world.memory_bytes();
    run(&mut world, 240);
    assert_eq!(world.memory_bytes(), bytes);
    for (i, &body) in boxes.iter().enumerate() {
        let p = world.position(body);
        assert!(p.x.abs() < 0.05 && (p.y - 0.5 - i as f32).abs() < 0.1, "box {i} is at {p:?}");
    }
}

#[test]
fn a_pile_on_several_workers_takes_no_new_memory() {
    let mut world = World::new(WorldDef { workers: 4, ..WorldDef::default() });
    add(&mut world, BodyType::Static, at(0.0, -0.5), 80.0, 1.0);
    for row in 0..40 {
        for i in 0..40 - row {
            let x = (i as f32 - (39 - row) as f32 * 0.5) * 1.05;
            add(&mut world, BodyType::Dynamic, at(x, 0.5 + row as f32), 1.0, 1.0);
        }
    }
    run(&mut world, 15);
    let held = world.memory_report();
    for step in 0..60 {
        run(&mut world, 1);
        assert!(world.contacts().len() > 2048);
        assert_eq!(world.memory_report(), held, "step {step}");
    }
}

#[test]
fn bullet_stops_at_a_thin_wall() {
    let shoot = |enable_continuous| {
        let mut world = World::new(WorldDef { gravity: V2::ZERO, enable_continuous, ..WorldDef::default() });
        add(&mut world, BodyType::Static, V2::ZERO, 0.02, 10.0);
        let shot = world.create_body(&BodyDef {
            linear_velocity: at(300.0, 0.0),
            bullet: true,
            ..BodyDef::new(BodyType::Dynamic, at(-3.0, 0.0))
        });
        world.add_shape(shot, &Geometry::circle(0.1), &ShapeDef::default());
        run(&mut world, 30);
        world.position(shot).x
    };
    assert!(shoot(true) < 0.0);
    assert!(shoot(false) > 0.0);
}

#[test]
fn bullet_sweeps_match_across_wall_types_and_workers() {
    let shoot = |workers, obstacle: BodyDef| {
        let mut world = World::new(WorldDef { gravity: V2::ZERO, workers, ..WorldDef::default() });
        let shots: [_; 64] = std::array::from_fn(|i| {
            let shot = world.create_body(&BodyDef {
                linear_velocity: at(300.0, 0.0),
                bullet: true,
                ..BodyDef::new(BodyType::Dynamic, at(-3.0, i as f32 - 32.0))
            });
            world.add_shape(shot, &Geometry::circle(0.1), &ShapeDef::default());
            shot
        });
        let wall = world.create_body(&obstacle);
        world.add_shape(wall, &Geometry::rectangle(0.02, 80.0), &ShapeDef::default());
        world.step(DT, 4);
        shots.map(|shot| {
            let p = world.position(shot);
            [p.x.to_bits(), p.y.to_bits(), world.angle(shot).to_bits()]
        })
    };
    let fixed = BodyDef::new(BodyType::Static, V2::ZERO);
    let dynamic = BodyDef::new(BodyType::Dynamic, V2::ZERO);
    let kinematic = BodyDef::new(BodyType::Kinematic, V2::ZERO);
    let expected = shoot(1, fixed);
    assert!(expected.iter().all(|p| (-0.2..0.0).contains(&f32::from_bits(p[0]))));
    let sleeping = BodyDef { awake: false, ..dynamic };
    let flagged = BodyDef { bullet: true, ..kinematic };
    for wall in [fixed, dynamic, sleeping, kinematic, flagged] {
        for workers in [1, 4] {
            assert_eq!(shoot(workers, wall), expected, "{wall:?}, {workers} workers");
        }
    }
}

#[test]
fn one_way_platform_lets_bodies_up_and_holds_them_from_above() {
    let mut world = World::new(WorldDef { gravity: at(0.0, 10.0), ..WorldDef::default() });
    let platform = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let one_way = ShapeDef { one_way: true, ..ShapeDef::default() };
    world.add_shape(platform, &Geometry::rectangle(8.0, 0.2), &one_way);
    let jumper = world.create_body(&BodyDef {
        linear_velocity: at(0.0, -9.0),
        ..BodyDef::new(BodyType::Dynamic, at(0.0, 2.0))
    });
    world.add_shape(jumper, &Geometry::rectangle(0.5, 0.5), &ShapeDef::default());
    let mut highest = f32::INFINITY;
    for _ in 0..240 {
        world.step(DT, 4);
        highest = highest.min(world.position(jumper).y);
    }
    assert!(highest < -1.0);
    assert!((world.position(jumper).y + 0.35).abs() < 0.03);
}

#[test]
fn distance_joint_keeps_its_length() {
    let mut world = World::new(WorldDef::default());
    let anchor = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let load = add(&mut world, BodyType::Dynamic, at(3.0, 0.0), 0.4, 0.4);
    let rope = world.create_joint(&JointDef { length: 3.0, ..JointDef::new(JointType::Distance, anchor, load) });
    for _ in 0..300 {
        world.step(DT, 4);
        assert!((length(world.position(load)) - 3.0).abs() < 0.03);
    }
    assert!(length(world.joint_reaction_force(rope)) > 0.0);
    world.destroy_joint(rope);
    run(&mut world, 60);
    assert!(length(world.position(load)) > 3.5);
}

#[test]
fn touches_begin_and_end_in_pairs() {
    let mut world = world_with_floor();
    let gate = world.create_body(&BodyDef::new(BodyType::Static, at(0.0, 2.0)));
    let sensor = ShapeDef { sensor: true, ..ShapeDef::default() };
    world.add_shape(gate, &Geometry::rectangle(2.0, 0.5), &sensor);
    let ball = world.create_body(&BodyDef::new(BodyType::Dynamic, at(0.0, 4.0)));
    let bouncy = ShapeDef { restitution: 0.9, ..ShapeDef::default() };
    world.add_shape(ball, &Geometry::circle(0.25), &bouncy);
    let (mut touches, mut visits) = ((0, 0), (0, 0));
    for i in 0..400 {
        if i == 390 {
            world.destroy_body(ball);
        }
        world.step(DT, 4);
        for event in world.contact_begin_events() {
            assert!(event.speed > 0.0);
        }
        touches.0 += world.contact_begin_events().len();
        touches.1 += world.contact_end_events().len();
        visits.0 += world.sensor_begin_events().len();
        visits.1 += world.sensor_end_events().len();
    }
    assert!(touches.0 > 2 && visits.0 > 1);
    assert!(touches.0 - touches.1 <= 1);
    assert_eq!(visits.0, visits.1);
}

#[test]
fn a_changed_body_goes_on_where_it_is() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 5.0), 1.0, 1.0);
    world.set_linear_velocity(body, at(2.0, 0.0));
    world.set_angular_velocity(body, 1.0);
    run(&mut world, 10);
    let motion = |world: &World| {
        let between = world.interpolated_transform(body, 0.25);
        (
            world.transform(body),
            between,
            world.linear_velocity(body),
            world.angular_velocity(body),
        )
    };
    let before = motion(&world);
    let floating = BodyDef {
        gravity_scale: 0.0,
        ..BodyDef::new(BodyType::Dynamic, V2::ZERO)
    };
    assert!(
        world.change_body(
            body,
            &floating,
            &Geometry::rectangle(3.0, 1.0),
            &ShapeDef::default()
        ) >= 0
    );
    assert_eq!(motion(&world), before);
    assert!((world.mass(body) - 3.0).abs() < 1e-5);
    run(&mut world, 10);
    assert_eq!(world.linear_velocity(body), before.2);
    let steady = BodyDef {
        fixed_rotation: true,
        ..BodyDef::new(BodyType::Kinematic, V2::ZERO)
    };
    assert!(world.change_body(body, &steady, &Geometry::circle(0.5), &ShapeDef::default()) >= 0);
    assert_eq!(
        (world.body_type(body), world.mass(body)),
        (BodyType::Kinematic, 0.0)
    );
    assert_eq!(
        (world.linear_velocity(body), world.angular_velocity(body)),
        (before.2, 0.0)
    );
    assert_eq!((world.body_count(), world.shape_count(body)), (2, 1));
}

#[test]
fn a_change_at_rest_is_not_another_touch() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 0.5), 1.0, 1.0);
    run(&mut world, 240);
    assert!(world.is_sleeping());
    let def = BodyDef::new(BodyType::Dynamic, V2::ZERO);
    for width in [1.2, 0.8, 1.0] {
        world.change_body(
            body,
            &def,
            &Geometry::rectangle(width, 1.0),
            &ShapeDef::default(),
        );
        assert!(world.is_awake(body));
        for _ in 0..120 {
            world.step(DT, 4);
            assert_eq!(
                world.contact_begin_events().len() + world.contact_end_events().len(),
                0
            );
        }
        assert!((world.position(body).y - 0.5).abs() < 0.02);
        assert!(world.is_sleeping());
    }
    let ghost = ShapeDef {
        sensor: true,
        ..ShapeDef::default()
    };
    world.change_body(body, &def, &Geometry::rectangle(1.0, 1.0), &ghost);
    world.step(DT, 4);
    assert_eq!(world.sensor_begin_events().len(), 1);
    run(&mut world, 60);
    assert!(world.position(body).y < -2.0);
}

#[test]
fn bad_ids_and_numbers_change_nothing() {
    let mut world = world_with_floor();
    let body = add(&mut world, BodyType::Dynamic, at(0.0, 0.5), 1.0, 1.0);
    let before = (world.transform(body), world.linear_velocity(body), world.memory_bytes());
    let nan = at(f32::NAN, 0.0);
    for id in [-1, 2, i32::MIN, i32::MAX] {
        world.set_transform(id, V2::ZERO, 0.0);
        world.set_linear_velocity(id, at(1.0, 0.0));
        world.apply_force(id, at(1.0, 0.0), None);
        world.wake(id);
        world.sleep(id);
        world.destroy_body(id);
        world.destroy_joint(id);
        world.set_joint_target(id, V2::ZERO);
        assert_eq!(world.add_shape(id, &Geometry::circle(1.0), &ShapeDef::default()), -1);
        let moving = BodyDef::new(BodyType::Dynamic, V2::ZERO);
        assert_eq!(world.change_body(id, &moving, &Geometry::circle(1.0), &ShapeDef::default()), -1);
        assert_eq!(world.create_joint(&JointDef::new(JointType::Weld, id, body)), -1);
        assert_eq!(world.transform(id), Transform::IDENTITY);
        assert_eq!((world.shape_body(id), world.shape_count(id), world.mass(id)), (-1, 0, 0.0));
    }
    world.set_transform(body, nan, 0.0);
    world.set_linear_velocity(body, nan);
    world.apply_linear_impulse(body, at(1.0, 0.0), Some(nan));
    assert_eq!(world.create_body(&BodyDef::new(BodyType::Dynamic, nan)), -1);
    assert!(world.last_admission_error().is_some());
    let moving = BodyDef::new(BodyType::Dynamic, V2::ZERO);
    for (kind, gravity_scale, radius) in [
        (BodyType::Static, 1.0, 1.0),
        (BodyType::Dynamic, f32::NAN, 1.0),
        (BodyType::Dynamic, 1.0, 0.0),
    ] {
        let def = BodyDef {
            kind,
            gravity_scale,
            ..moving
        };
        assert_eq!(
            world.change_body(body, &def, &Geometry::circle(radius), &ShapeDef::default()),
            -1
        );
    }
    assert_eq!(world.ray_cast_closest(nan, V2::ZERO, u32::MAX), None);
    for dt in [f32::NAN, 0.0, -1.0, 2.0] {
        world.step(dt, 4);
    }
    assert_eq!(world.step_count(), 0);
    assert_eq!((world.transform(body), world.linear_velocity(body), world.memory_bytes()), before);
}

#[test]
fn freed_slots_are_used_again() {
    let mut world = world_with_floor();
    let first = add(&mut world, BodyType::Dynamic, at(0.0, 3.0), 1.0, 1.0);
    run(&mut world, 5);
    for _ in 0..50 {
        world.destroy_body(first);
        assert_eq!(world.body_count(), 1);
        assert_eq!(add(&mut world, BodyType::Dynamic, at(0.0, 3.0), 1.0, 1.0), first);
        run(&mut world, 5);
    }
    assert_eq!(world.body_slots(), 2);
}

#[test]
fn queries_find_the_nearest_body() {
    let mut world = World::new(WorldDef::default());
    let near = add(&mut world, BodyType::Static, at(2.0, 0.0), 1.0, 1.0);
    let far = add(&mut world, BodyType::Dynamic, at(5.0, 0.0), 1.0, 1.0);
    let hit = world.ray_cast_closest(V2::ZERO, at(10.0, 0.0), u32::MAX).unwrap();
    assert_eq!((hit.body, hit.point, hit.normal), (near, at(1.5, 0.0), at(-1.0, 0.0)));
    assert_eq!(world.query_point(at(5.2, 0.3), u32::MAX), Some(far));
    assert_eq!(world.query_point(at(3.5, 0.0), u32::MAX), None);
    assert_eq!(world.region(at(6.0, 1.0), at(0.0, -1.0), 8), [near, far]);
    let cast = world.shape_cast(&Geometry::circle(0.5), Transform::IDENTITY, at(10.0, 0.0), u32::MAX);
    assert!(cast.is_some_and(|(body, fraction)| body == near && (fraction - 0.1).abs() < 0.01));
}

#[test]
fn long_rays_keep_circle_miss_and_hit_boundaries() {
    let mut circles = World::new(WorldDef::default());
    add_circle(&mut circles, V2::ZERO, 0.5);
    assert!(circles.ray_cast_closest(at(-10000.0, -9999.25), at(10000.0, 10000.75), u32::MAX).is_none());
    let hit = circles.ray_cast_closest(at(-10000.0, 0.4), at(10000.0, 0.4), u32::MAX).unwrap();
    assert!((hit.point.x + 0.3).abs() < 1e-3 && (hit.point.y - 0.4).abs() < 1e-3, "got {:?}", hit.point);
}

#[test]
fn long_rays_keep_rounded_box_corner_boundaries() {
    let mut rounded = World::new(WorldDef::default());
    let rb = rounded.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let rbox = Geometry::Box {
        half_width: 1.0,
        half_height: 1.0,
        center: V2::ZERO,
        angle: 0.0,
        radius: 0.5,
    };
    assert!(rounded.add_shape(rb, &rbox, &ShapeDef::default()) >= 0);
    assert!(rounded.ray_cast_closest(at(-10000.0, -9999.25), at(10000.0, 10000.75), u32::MAX).is_some());
    let miss_corner = rounded.ray_cast_closest(at(-10000.0, -9997.25), at(10000.0, 10002.75), u32::MAX);
    assert!(miss_corner.is_none(), "expected miss past rounded corner, got {miss_corner:?}");
    let hit = rounded.ray_cast_closest(at(-10000.0, 1.4), at(10000.0, 1.4), u32::MAX).unwrap();
    assert!((hit.point.x + 1.3).abs() < 1e-3 && (hit.point.y - 1.4).abs() < 1e-3, "got {:?}", hit.point);
}

#[test]
fn long_rays_keep_box_corner_boundaries() {
    let mut boxes = World::new(WorldDef::default());
    add(&mut boxes, BodyType::Static, V2::ZERO, 2.0, 2.0);
    let start = at(-1024.0, -1022.0);
    let cast = |y| boxes.ray_cast_closest(start, at(1024.0, y), u32::MAX);
    assert!(cast(1026.0001).is_none());
    assert_eq!(cast(1026.0).unwrap().point, at(-1.0, 1.0));
    let inside = cast(1025.9999).unwrap();
    assert!(inside.point.y < 1.0);
}

#[test]
fn large_force_on_tiny_body_clamps_speed_instead_of_zeroing_velocity() {
    let mut world = World::new(WorldDef { gravity: V2::ZERO, max_linear_speed: 400.0, ..WorldDef::default() });
    let body = world.create_body(&BodyDef::new(BodyType::Dynamic, V2::ZERO));
    let shape = ShapeDef { density: 1e-2, ..ShapeDef::default() };
    assert!(world.add_shape(body, &Geometry::rectangle(1e-4, 1e-4), &shape) >= 0);
    world.apply_force(body, at(1e12, 0.0), None);
    world.step(DT, 1);
    let v = world.linear_velocity(body);
    assert!((v.x - 400.0).abs() < 1e-3 && v.y.abs() < 1e-3, "default kernel got {v:?}");

    let mut fused = World::new(WorldDef { gravity: V2::ZERO, max_linear_speed: 400.0, ..WorldDef::default() });
    fused.set_kernels(loom_bridge::physics_2d_kernels());
    let body = fused.create_body(&BodyDef::new(BodyType::Dynamic, V2::ZERO));
    assert!(fused.add_shape(body, &Geometry::rectangle(1e-4, 1e-4), &shape) >= 0);
    fused.apply_force(body, at(1e12, 0.0), None);
    fused.step(DT, 1);
    let v = fused.linear_velocity(body);
    assert!((v.x - 400.0).abs() < 1e-3 && v.y.abs() < 1e-3, "fused kernel got {v:?}");
}

#[test]
fn distance_joint_clamps_max_length_against_clamped_min_length() {
    let mut world = World::new(WorldDef::default());
    let a = world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let b = world.create_body(&BodyDef::new(BodyType::Dynamic, at(1.0, 0.0)));
    for (min_in, max_in, expected_min, expected_max) in [
        (-5.0_f32, -2.0_f32, 0.0_f32, 0.0_f32),
        (-5.0, -10.0, 0.0, 0.0),
        (-0.0, -0.0, 0.0, 0.0),
        (2.0, 1.0, 2.0, 2.0),
        (0.5, f32::MAX, 0.5, f32::MAX),
    ] {
        let def = JointDef {
            min_length: min_in,
            max_length: max_in,
            ..JointDef::new(JointType::Distance, a, b)
        };
        let id = world.create_joint(&def);
        assert!(id >= 0);
        let joint = world.joints()[id as usize];
        assert_eq!(joint.min_length.to_bits(), expected_min.to_bits(), "min for ({min_in}, {max_in})");
        assert_eq!(joint.max_length.to_bits(), expected_max.to_bits(), "max for ({min_in}, {max_in})");
        assert!(joint.min_length >= 0.0 && joint.min_length <= joint.max_length);
    }
}

#[test]
fn mouse_and_motor_joints_clamp_large_linear_impulse_in_f64() {
    let shape = ShapeDef { density: 1e6, ..ShapeDef::default() };
    let max_force = 1e8_f32;
    let most = max_force * DT;
    let expected_x = most * 0.6;
    let expected_y = most * 0.8;

    let mut mouse_world = World::new(WorldDef { gravity: V2::ZERO, ..WorldDef::default() });
    let anchor = mouse_world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let mouse_body = mouse_world.create_body(&BodyDef::new(BodyType::Dynamic, V2::ZERO));
    assert!(mouse_world.add_shape(mouse_body, &Geometry::rectangle(100.0, 100.0), &shape) >= 0);
    let mouse_def = JointDef {
        target: at(3e9, 4e9),
        max_force,
        linear_hertz: 10.0,
        damping_ratio: 1.0,
        ..JointDef::new(JointType::Mouse, anchor, mouse_body)
    };
    let mouse_id = mouse_world.create_joint(&mouse_def);
    assert!(mouse_id >= 0);
    mouse_world.step(DT, 1);
    let mouse_imp = mouse_world.joints()[mouse_id as usize].linear_impulse;
    assert!(
        ((mouse_imp.x - expected_x) / expected_x).abs() < 1e-4
            && ((mouse_imp.y - expected_y) / expected_y).abs() < 1e-4,
        "mouse impulse got {mouse_imp:?}, expected ({expected_x}, {expected_y})"
    );
    let mouse_v = mouse_world.linear_velocity(mouse_body);
    assert!(mouse_v.x > 0.0 && mouse_v.y > 0.0 && mouse_v.x.is_finite() && mouse_v.y.is_finite(), "mouse v={mouse_v:?}");

    let mut motor_world = World::new(WorldDef { gravity: V2::ZERO, ..WorldDef::default() });
    let base = motor_world.create_body(&BodyDef::new(BodyType::Static, V2::ZERO));
    let motor_body = motor_world.create_body(&BodyDef::new(BodyType::Dynamic, V2::ZERO));
    assert!(motor_world.add_shape(motor_body, &Geometry::rectangle(100.0, 100.0), &shape) >= 0);
    let motor_def = JointDef {
        linear_offset: at(3e9, 4e9),
        max_force,
        max_torque: 0.0,
        ..JointDef::new(JointType::Motor, base, motor_body)
    };
    let motor_id = motor_world.create_joint(&motor_def);
    assert!(motor_id >= 0);
    motor_world.step(DT, 1);
    let motor_imp = motor_world.joints()[motor_id as usize].linear_impulse;
    assert!(
        ((motor_imp.x - expected_x) / expected_x).abs() < 1e-4
            && ((motor_imp.y - expected_y) / expected_y).abs() < 1e-4,
        "motor impulse got {motor_imp:?}, expected ({expected_x}, {expected_y})"
    );
    let motor_v = motor_world.linear_velocity(motor_body);
    assert!(motor_v.x > 0.0 && motor_v.y > 0.0 && motor_v.x.is_finite() && motor_v.y.is_finite(), "motor v={motor_v:?}");
}

fn add_circle(world: &mut World, position: V2, radius: f32) -> i32 {
    let body = world.create_body(&BodyDef::new(BodyType::Static, position));
    assert!(world.add_shape(body, &Geometry::circle(radius), &ShapeDef::default()) >= 0);
    body
}
