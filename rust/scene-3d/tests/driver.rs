#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_scene_3d::*;
const HERO: Id = Id {
    index: 0,
    generation: 1,
};
fn at(x: f32) -> Node {
    Node {
        pose: Pose {
            position: [x, 0., 0.],
            ..Default::default()
        },
        shape: Some(Bounds {
            lo: [-0.5; 3],
            hi: [0.5; 3],
        }),
        ..Default::default()
    }
}
#[test]
fn testTickBudgetFreezesAfterRepeatedOverruns() {
    let mut b = TickBudget::new(Trust::Untrusted, 2.);
    assert!(!(0..30).any(|_| b.record(50.)));
    assert_eq!((0..8).position(|_| b.record(3.)), Some(7));
    assert!(b.frozen && b.diagnostic.contains("3.00 ms"));
}
#[test]
fn testConfigEffectiveFlagsAndClamping() {
    let c = Config {
        background: 0xff332211,
        fog: Some([5., 25.]),
        seed: -42.,
        idle_fps: 120.,
        frost: 2.,
        gust: 9.,
        wetness: -1.,
        vignette: 0.75,
        contacts: true,
        linear: true,
        ascii: true,
        ..Default::default()
    }
    .effective(60.);
    assert_eq!(
        (c.seed, c.idle_fps, c.frost, c.gust, c.wetness),
        (42., 60., 1., 6., 0.)
    );
    assert_eq!(c.fog_color, Some(c.background));
    assert_eq!(c.fog, Some([5., 25.]));
    assert!(!c.ascii && !c.contacts);
    assert_eq!(c.vignette, 0.);
    assert_eq!(c.atmosphere.mist, 0.);
    let ascii = Config {
        vignette: 0.6,
        ascii: true,
        ..Default::default()
    }
    .effective(60.);
    assert!(ascii.ascii && ascii.contacts);
    assert_eq!(ascii.vignette, 0.);
    assert_eq!(
        Config {
            vignette: 0.6,
            ..Default::default()
        }
        .effective(60.)
        .vignette,
        0.6
    );
    let strong = Config { vignette: 2., ..Default::default() };
    assert_eq!(strong.effective(60.).vignette, 1.);
}
fn follow() -> GameCamera {
    let mut camera = GameCamera::default();
    camera.follow = Some(Follow {
        id: HERO,
        offset: [0., 5., 5.],
        smoothing: 0.15,
    });
    camera
}
#[test]
fn testTheFollowCameraKeepsItsDeadZoneAndItsBounds() {
    let mut s = Scene::new(Trust::App);
    let mut c = follow();
    c.rigged = true;
    c.follow.as_mut().unwrap().smoothing = 0.;
    c.rig.dead_zone = [2., 0., 2.];
    c.rig.bounds_min = Some([-5., 0., -5.]);
    c.rig.bounds_max = Some([5., 0., 5.]);
    c.look(
        &s.frame(0., 0., &[Command::Add(None, at(0.))], &mut NoPhysics),
        0.,
        None,
    );
    for (x, target) in [(0.5, 0.), (3., 2.), (30., 5.), (4., 5.), (2., 3.)] {
        let f = s.frame(0., 0., &[Command::Set(HERO, at(x))], &mut NoPhysics);
        for _ in 0..120 {
            c.look(&f, 1. / 60., None);
        }
        let p = c.look(&f, 0., None).position;
        assert!((p[0] - target).abs() < 0.0001);
        assert_eq!(p[1], 5.);
        assert!(c.settled);
    }
}
#[test]
fn testTheFollowCameraCatchesUpWhenTheDocumentMovesItsTarget() {
    for (i, x) in [4., 3.5, 4., 3.].into_iter().enumerate() {
        let mut s = Scene::new(Trust::App);
        let mut c = follow();
        c.rigged = i != 0;
        match i {
            1 => c.rig.dead_zone = [1.; 3],
            2 => c.rig.look_ahead = [0.3; 3],
            3 => {
                c.rig.bounds_min = Some([-3., 0., -3.]);
                c.rig.bounds_max = Some([3., 0., 3.])
            }
            _ => (),
        }
        c.look(
            &s.frame(0., 0., &[Command::Add(None, at(0.))], &mut NoPhysics),
            0.,
            None,
        );
        assert!(c.settled);
        let f = s.frame(0., 0., &[Command::Set(HERO, at(4.))], &mut NoPhysics);
        c.look(&f, 0., None);
        assert!(!c.settled);
        for _ in 0..1200 {
            c.look(&f, 1. / 60., None);
        }
        assert!((c.look(&f, 0., None).position[0] - x).abs() < 0.002);
        assert!(c.settled)
    }
}
#[test]
fn testANewFollowTargetStartsTheCameraAfresh() {
    let mut c = follow();
    c.rigged = true;
    c.rig.dead_zone = [1.; 3];
    let mut s = Scene::new(Trust::App);
    let f = s.frame(
        0.,
        0.,
        &[Command::Add(None, at(0.)), Command::Add(None, at(8.))],
        &mut NoPhysics,
    );
    assert_eq!(c.look(&f, 0., None).position[0], 0.);
    c.follow.as_mut().unwrap().id = f.added[1];
    assert_eq!(c.look(&f, 0., None).position[0], 8.);
    assert!(c.settled)
}
#[test]
fn batch_and_preview() {
    let mut d = Driver::new(Trust::Untrusted);
    d.camera = follow();
    let f = d.frame(
        0.01,
        [400., 200.],
        &[Command::Add(None, at(0.))],
        &mut NoPhysics,
        &mut Rest,
    );
    assert!(f.tick.is_none());
    let (o, dir) = f.projection.ray([200., 100.], [400., 200.]).unwrap();
    assert_eq!(f.snapshot.pick(o, dir, |_| true).unwrap().0, HERO);
    let f = d.frame(0.03, [400., 200.], &[], &mut NoPhysics, &mut Rest);
    assert_eq!(f.tick, Some(0.04));
    assert!(f.snapshot.changed.is_empty());
    let mut p = Pointer::default();
    p.press([1., 1.], true);
    p.drag([5., 1.]);
    assert_eq!(p.release(Some([1., 1.])), Some([1., 1.]));
    p.press([0.; 2], true);
    p.drag([4., 1.]);
    assert!(p.release(Some([0.; 2])).is_none());
    assert!(p.hover(Some(HERO), false, false));
    assert!(!p.hover(Some(HERO), false, false))
}
#[test]
fn a_final_stride_moves_the_character_before_reporting_arrival() {
    let mut nav = Navigation::default();
    nav.mesh = Some(loom_game::NavMesh::new(
        &[[[-3., 0., -3.], [-3., 0., 3.], [3., 0., 3.], [3., 0., -3.]]],
        0.35,
        0.05,
    ));
    let mut out = Vec::new();
    let dt = 1. / 60.;
    for (speed, remaining) in [(4., 0.06), (50., 0.75)] {
        let goal = [0., 0., 1.];
        let here = [-remaining, 0., 1.];
        assert_eq!(nav.navigate(1, here, goal, speed), Some(Walk::Wake(1)));
        nav.step(dt, &[(1, here)], &mut out);
        let [Walk::Move(1, [vx, 0., 0.])] = out[..] else {
            panic!("expected a final move, got {out:?}");
        };
        assert!((vx * dt - remaining).abs() < 1e-6);
        out.clear();
        nav.step(dt, &[(1, goal)], &mut out);
        assert_eq!(out, [Walk::Arrive(1)]);
        out.clear();
    }
}

#[test]
fn nav_agents_arrive_in_body_order() {
    let mut nav = Navigation::default();
    nav.mesh = Some(loom_game::NavMesh::new(
        &[[[0., 0., 0.], [0., 0., 5.], [5., 0., 5.], [5., 0., 0.]]],
        0.25,
        0.01,
    ));
    for id in (0..32).rev() {
        assert_eq!(
            nav.navigate(id, [1., 0., 1.], [4., 0., 4.], 3.),
            Some(Walk::Wake(id))
        )
    }
    assert_eq!(nav.navigate(32, [1., 0., 1.], [4., 0., 4.], 3.), None);
    let mut out = Vec::new();
    nav.step(0.1, &[(2, [1., 0., 1.]), (1, [1., 0., 1.])], &mut out);
    assert!(matches!(&out[..], [Walk::Move(1, _), Walk::Move(2, _)]));
    out.clear();
    nav.step(0.1, &[(1, [4., 0., 4.])], &mut out);
    assert_eq!(out, [Walk::Arrive(1)])
}
#[test]
fn grid_query_budget_refills_with_time() {
    let mut grids = NavGrids::default();
    let id = Id {
        index: 0,
        generation: 1,
    };
    assert!(grids.configure(id, Trust::Untrusted, [0.; 2], [4.; 2], 1., &[], &[]));
    for _ in 0..120 {
        assert_eq!(
            grids.query(
                id,
                Trust::Untrusted,
                0.,
                GridQuery::Reachable([0.; 2], [2.; 2]),
                0.
            ),
            Some(GridAnswer::Reachable(true))
        )
    }
    assert!(
        grids
            .query(
                id,
                Trust::Untrusted,
                0.,
                GridQuery::NearestFree([1.; 2]),
                0.
            )
            .is_none()
    );
    assert!(
        grids
            .query(
                id,
                Trust::Untrusted,
                1.,
                GridQuery::Path([0.; 2], [2.; 2]),
                0.
            )
            .is_some()
    );
}
#[test]
fn retained_mesh_draws_and_disappears() {
    use loom_raster_3d::{Mesh, Renderer, Vertex};
    let vertices = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]].map(|position| Vertex {
        position,
        normal: [0., 0., 1.],
        color: u32::MAX,
        uv: [0.; 2],
    });
    let mesh = Mesh::new(vertices.to_vec(), vec![0, 1, 2, 2, 1, 0]).unwrap();
    let mut driver = Driver::new(Trust::Untrusted);
    driver.camera.camera.position = [0., 0., 5.];
    driver.shadows = false;
    let commands = [
        Command::Add(None, at(0.)),
        Command::Surface(
            HERO,
            Some(Surface {
                casts: true,
                receives: true,
                mesh: 3,
                material: Material::Unlit,
                shader: None,
                color: u32::MAX,
                metalness: 0,
                roughness: 128,
            }),
        ),
    ];
    assert!(driver.mesh(3, Some(&mesh)));
    let frame = driver.frame(0., [48., 48.], &commands, &mut NoPhysics, &mut Rest);
    let mut renderer = Renderer::default();
    let image = renderer.draw(frame.picture, 48, 48).unwrap();
    assert!(image.pixels.chunks_exact(4).any(|p| p[0] > 200));
    let f = driver.frame(0., [48., 48.], &[], &mut NoPhysics, &mut Rest);
    assert!(f.snapshot.changed.is_empty());
    assert_eq!(f.picture.instances.len(), 1);
    driver.mesh(3, None);
    let f = driver.frame(0., [48., 48.], &[], &mut NoPhysics, &mut Rest);
    assert!(f.picture.instances.is_empty());
    driver.mesh(3, Some(&mesh));
    let f = driver.frame(
        0.,
        [48., 48.],
        &[Command::Show(HERO, false)],
        &mut NoPhysics,
        &mut Rest,
    );
    assert!(f.picture.instances.is_empty());
}

#[test]
fn testTheSeedChoosesTheShake() {
    let shaken = |seed| {
        let mut d = Driver::new(Trust::App);
        d.camera.camera.position = [0., 5., 5.];
        d.camera.rig.seed(seed);
        d.camera.shake(1.);
        d.frame(0.1, [60.; 2], &[], &mut NoPhysics, &mut Rest)
            .picture
            .view
            .eye
    };
    assert_eq!(shaken(7), shaken(7));
    assert_ne!(shaken(7), shaken(8));
}

#[test]
fn testTheFollowCameraLooksAheadAndComesBack() {
    for duration in [0., 0.5] {
        let mut s = Scene::new(Trust::App);
        let mut c = follow();
        c.rigged = true;
        c.follow.as_mut().unwrap().smoothing = 0.;
        c.rig.look_ahead = [0.5; 3];
        c.rig.look_ahead_smoothing = duration;
        c.look(
            &s.frame(0., 0., &[Command::Add(None, at(0.))], &mut NoPhysics),
            0.,
            None,
        );
        let mut eye = 0.;
        for i in 1..=30 {
            let x = 4. * i as f32 / 60.;
            let f = s.frame(0., 0., &[Command::Set(HERO, at(x))], &mut NoPhysics);
            eye = c.look(&f, 1. / 60., Some([4., 0., 0.])).position[0];
        }
        let expected = if duration == 0. {
            2.
        } else {
            2. * (1. - (-1f32).exp())
        };
        assert!((eye - 2. - expected).abs() < 0.05);
        let f = s.frame(0., 0., &[], &mut NoPhysics);
        for _ in 0..1200 {
            eye = c.look(&f, 1. / 60., Some([0.; 3])).position[0];
        }
        assert!((eye - 2.).abs() < 0.001);
        assert!(c.settled);
    }
}

#[test]
fn game_actions_reach_the_same_frame_and_fixed_navigation_uses_body_positions() {
    struct Bodies {
        characters: Vec<(u32, V)>,
        commands: Vec<Walk>,
    }
    impl Physics for Bodies {
        fn characters(&self) -> &[(u32, V)] {
            &self.characters
        }
        fn walk(&mut self, commands: &[Walk]) {
            self.commands.extend_from_slice(commands)
        }
        fn step(&mut self, _: f32, _: &[Command], _: &mut Vec<(Id, Pose)>) {}
    }
    let mut bodies = Bodies {
        characters: vec![(19, [1., 0., 1.])],
        commands: vec![],
    };
    let mut driver = Driver::new(Trust::App);
    driver.camera.camera.position = [0., 5., 5.];
    driver.navigation.mesh = Some(loom_game::NavMesh::new(
        &[[[0., 0., 0.], [0., 0., 5.], [5., 0., 5.], [5., 0., 0.]]],
        0.25,
        0.01,
    ));
    let camera = CameraOverride {
        eye: [4., 9., 3.],
        target: [4., 0., 0.],
        up: [1., 0., 0.],
        fov: Some(90.),
    };
    let commands = [
        Command::Game(GameCommand::SetCamera(Some(camera))),
        Command::Game(GameCommand::Navigate {
            body: 19,
            target: [4., 0., 4.],
            speed: 3.,
        }),
        Command::Game(GameCommand::Navigate {
            body: 22,
            target: [2., 0., 1.],
            speed: 1.,
        }),
    ];
    assert_eq!(
        driver
            .frame(0., [60.; 2], &commands, &mut bodies, &mut Rest)
            .picture
            .view
            .eye,
        camera.eye
    );
    assert_eq!(bodies.commands, [Walk::Wake(19)]);
    driver.fixed_navigation(1. / 60., &mut bodies);
    assert!(matches!(bodies.commands.last(),Some(Walk::Move(19,v)) if v[0]>0. && v[2]>0.));
    bodies.characters[0].1 = [4., 0., 4.];
    driver.fixed_navigation(1. / 60., &mut bodies);
    assert!(matches!(bodies.commands.last(), Some(Walk::Arrive(19))));
    assert_eq!(
        driver
            .frame(
                0.,
                [60.; 2],
                &[Command::Game(GameCommand::SetCamera(None))],
                &mut bodies,
                &mut Rest
            )
            .picture
            .view
            .eye,
        [0., 5., 5.]
    );
}
#[test]
fn override_view_falls_back_to_up_when_up_length_is_not_finite() {
    let invalid = [
        [1e20, 0., 0.],
        [f32::MAX, 0., 0.],
        [1.5e19, 1.5e19, 0.],
        [f32::INFINITY, 0., 0.],
        [f32::NEG_INFINITY, 0., 0.],
        [f32::INFINITY, 1., 0.],
        [f32::NAN, 1., 0.],
        [1e-7, 0., 0.],
        [0., 0., 0.],
    ];
    for up in invalid {
        let mut cam = GameCamera::default();
        cam.override_view = Some(CameraOverride {
            eye: [0., 2., 5.],
            target: [0., 0., 0.],
            up,
            fov: Some(60.),
        });
        let result = cam.look_at_target(None, 0., |_| None);
        assert_eq!(result.up, [0., 1., 0.], "up={up:?}");
        let proj = result.project([60.; 2]);
        assert!(proj.right.iter().all(|v| v.is_finite()), "up={up:?}");
        assert!(proj.up.iter().all(|v| v.is_finite()), "up={up:?}");
        assert!(
            proj.matrix.iter().flatten().all(|v| v.is_finite()),
            "up={up:?}"
        );
    }
    let mut cam = GameCamera::default();
    cam.override_view = Some(CameraOverride {
        eye: [0., 2., 5.],
        target: [0., 0., 0.],
        up: [1e19, 0., 0.],
        fov: Some(60.),
    });
    assert_eq!(
        cam.look_at_target(None, 0., |_| None).up,
        [1., 0., 0.]
    );
}
