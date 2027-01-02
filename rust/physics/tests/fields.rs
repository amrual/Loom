use loom_physics::fields::{Field, FieldKind, acceleration};
use loom_physics::math::V3;

fn field(kind: FieldKind) -> Field {
    Field { kind, center: V3::ZERO, half: None, radius: 0., vector: V3::ZERO, strength: 1., mask: u32::MAX }
}

fn at(field: Field, x: f32, y: f32) -> [f32; 2] {
    let push = field.acceleration(V3::new(x, y, 0.), V3::new(30., -20., 0.), V3::new(0., 600., 0.), 1);
    assert_eq!(push.z, 0.);
    [push.x, push.y]
}

#[test]
fn each_kind_of_field_pushes_by_its_own_rule() {
    let vector = V3::new(10., -40., 0.);
    assert_eq!(at(Field { vector, ..field(FieldKind::Gravity) }, 5., 5.), [10., -640.]);
    assert_eq!(at(Field { vector, strength: -3., ..field(FieldKind::Wind) }, 5., 5.), [-30., 120.]);
    assert_eq!(at(Field { strength: 2., ..field(FieldKind::Drag) }, 5., 5.), [-60., 40.]);
    assert_eq!(at(Field { strength: 90., ..field(FieldKind::Drag) }, 5., 5.), [-1800., 1200.]);
    assert_eq!(at(Field { strength: -2., ..field(FieldKind::Drag) }, 5., 5.), [0., 0.]);
    assert_eq!(at(Field { strength: 1.5, ..field(FieldKind::Buoyancy) }, 5., 5.), [-60., -860.]);
    assert_eq!(at(Field { strength: 700., ..field(FieldKind::Magnet) }, 0., 50.), [0., -700.]);
    assert_eq!(at(Field { strength: 700., ..field(FieldKind::Vortex) }, 0., 50.), [-700., 0.]);
}

#[test]
fn magnets_and_vortices_fade_to_the_edge_of_their_circle_and_rest_in_its_middle() {
    for (kind, near, half) in [
        (FieldKind::Magnet, [-600., 0.], [-400., 0.]),
        (FieldKind::Vortex, [0., 600.], [0., 400.]),
    ] {
        let field = Field { strength: 800., radius: 100., ..field(kind) };
        assert_eq!(at(field, 25., 0.), near);
        assert_eq!(at(field, 50., 0.), half);
        assert_eq!(at(field, 101., 0.), [0., 0.]);
        assert_eq!(at(field, 0., 0.), [0., 0.]);
    }
}

#[test]
fn a_field_ends_at_its_box_and_skips_other_categories() {
    let wind = Field { half: Some(V3::new(20., 10., 0.)), vector: V3::new(1., 0., 0.), ..field(FieldKind::Wind) };
    for (x, y, push) in [(20., 10., 1.), (20.5, 0., 0.), (0., -10.5, 0.), (-20., -10., 1.)] {
        assert_eq!(at(wind, x, y), [push, 0.], "{x} {y}");
    }
    let picky = Field { mask: 2, ..wind };
    let push = |category| acceleration(&[wind, picky, wind], V3::ZERO, V3::ZERO, V3::ZERO, category).x;
    assert_eq!([push(1), push(2), push(3)], [2., 3., 3.]);
}

#[test]
fn a_vortex_turns_around_its_own_axis() {
    let vortex = Field { strength: 10., vector: V3::new(0., 0., -3.), ..field(FieldKind::Vortex) };
    assert_eq!(at(vortex, 5., 0.), [0., -10.]);
}

#[test]
fn an_oblique_vortex_leaves_its_axis_still_and_turns_on_either_side() {
    let axis = V3::new(3., 4., 5.);
    let vortex = Field { vector: axis, strength: 10., ..field(FieldKind::Vortex) };
    for point in [axis * 16., axis * -16.] {
        let push = |p| vortex.acceleration(p, V3::ZERO, V3::ZERO, 1);
        assert_eq!(push(point), V3::ZERO);
        for side in [-1., 1.] {
            let force = push(point + V3::new(side, 0., 0.));
            assert!((force.len() - 10.).abs() < 1e-5);
            assert!(force.y * side > 0. && force.z * side < 0.);
        }
    }
}

#[test]
fn field_names_are_those_of_the_page() {
    let names = ["gravity", "wind", "magnet", "drag", "buoyancy", "vortex"];
    let kinds = [
        FieldKind::Gravity,
        FieldKind::Wind,
        FieldKind::Magnet,
        FieldKind::Drag,
        FieldKind::Buoyancy,
        FieldKind::Vortex,
    ];
    assert_eq!(names.map(FieldKind::from_raw), kinds.map(Some));
    assert_eq!(FieldKind::from_raw("noise"), None);
}

#[test]
fn a_vertical_vortex_ignores_height_and_axis_length() {
    let vortex = Field {
        strength: 4.,
        vector: V3::new(0., 2., 0.),
        ..field(FieldKind::from_raw("vortex").unwrap())
    };
    let push = vortex.acceleration(V3::new(3., 7., 0.), V3::ZERO, V3::new(0., 100., 0.), 1);
    assert_eq!([push.x, push.y, push.z], [0., 0., -4.]);
}

#[test]
fn magnet_and_vortex_handle_large_finite_and_non_finite_coordinates() {
    let magnet = Field { strength: 10., ..field(FieldKind::Magnet) };
    assert_eq!(magnet.acceleration(V3::new(1e20, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(-10., 0., 0.));
    assert_eq!(magnet.acceleration(V3::new(f32::MAX, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(-10., 0., 0.));

    let wide_magnet = Field { center: V3::new(f32::MAX, 0., 0.), strength: 10., ..field(FieldKind::Magnet) };
    assert_eq!(wide_magnet.acceleration(V3::new(-f32::MAX, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(10., 0., 0.));

    let bounded_magnet = Field { strength: 10., radius: 1e20, ..field(FieldKind::Magnet) };
    assert_eq!(bounded_magnet.acceleration(V3::new(5e19, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(-5., 0., 0.));
    assert_eq!(bounded_magnet.acceleration(V3::new(2e20, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::ZERO);

    let vortex = Field { strength: 10., vector: V3::new(0., 1., 0.), ..field(FieldKind::Vortex) };
    assert_eq!(vortex.acceleration(V3::new(1e20, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(0., 0., -10.));

    let huge_axis_vortex = Field { strength: 10., vector: V3::new(0., f32::MAX, 0.), ..field(FieldKind::Vortex) };
    assert_eq!(huge_axis_vortex.acceleration(V3::new(1., 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(0., 0., -10.));

    let huge_vortex_both = Field { strength: 10., vector: V3::new(0., f32::MAX, 0.), ..field(FieldKind::Vortex) };
    assert_eq!(huge_vortex_both.acceleration(V3::new(f32::MAX, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(0., 0., -10.));

    let boxed = Field { half: Some(V3::splat(1e21)), strength: 10., ..field(FieldKind::Magnet) };
    for bad in [
        V3::new(f32::NAN, 0., 0.),
        V3::new(f32::INFINITY, 0., 0.),
        V3::new(f32::NEG_INFINITY, 0., 0.),
    ] {
        assert_eq!(magnet.acceleration(bad, V3::ZERO, V3::ZERO, 1), V3::ZERO, "{bad:?}");
        assert_eq!(vortex.acceleration(bad, V3::ZERO, V3::ZERO, 1), V3::ZERO, "{bad:?}");
        assert_eq!(boxed.acceleration(bad, V3::ZERO, V3::ZERO, 1), V3::ZERO, "{bad:?}");
    }

    for tiny in [V3::ZERO, V3::new(1e-20, 0., 0.), V3::new(-f32::MIN_POSITIVE, 0., 0.)] {
        assert_eq!(magnet.acceleration(tiny, V3::ZERO, V3::ZERO, 1), V3::ZERO, "{tiny:?}");
        assert_eq!(vortex.acceleration(tiny, V3::ZERO, V3::ZERO, 1), V3::ZERO, "{tiny:?}");
    }

    let neg_radius = Field { strength: -10., radius: -5., ..field(FieldKind::Magnet) };
    assert_eq!(neg_radius.acceleration(V3::new(1e20, 0., 0.), V3::ZERO, V3::ZERO, 1), V3::new(10., 0., 0.));
}
