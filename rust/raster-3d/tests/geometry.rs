#![forbid(unsafe_code)]

use loom_raster_3d::{
    AsciiSets, Binding, Coverage, Error, IDENTITY, Instance, MAX_SIDE, Matrix, Mesh, Renderer, Scene, ShadowProjection,
    Surface, Vertex,
};

fn square(z: f32, color: u32) -> Instance {
    let vertices = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[x, y]| Vertex {
        position: [x, y, z],
        color: u32::MAX,
        normal: [0., 0., 1.],
        uv: [0.; 2],
    });
    Instance {
        mesh: Mesh::new(vertices.into(), vec![0, 1, 2, 0, 2, 3]).expect("square"),
        transform: IDENTITY,
        color,
        surface: Surface::default(),
    }
}

#[test]
fn coverage_and_depth_are_independent_of_lanes() {
    let mut renderer = Renderer::default();
    let near = square(0.25, 0xff00_ff00);
    let far = square(0.75, 0xff00_00ff);
    let mut scene = Scene { instances: vec![far, near], ..Default::default() };
    for lanes in [1, 2, 3, 4, 5, 6] {
        renderer.set_lanes(lanes);
        let image = renderer.draw(&scene, 71, 119).expect("draw");
        assert!(image.pixels.as_chunks::<4>().0.iter().all(|p| *p == [0, 255, 0, 255]));
        scene.instances.reverse();
    }
    let bytes = renderer.bytes();
    renderer.draw(&scene, 71, 119).expect("repeat");
    assert_eq!(bytes, renderer.bytes());
    renderer.release();
    assert_eq!(renderer.bytes(), 0);
}

#[test]
fn nonfinite_vignette_leaves_the_rendered_frame_intact() {
    let mut renderer = Renderer::default();
    let mut scene = Scene::default();
    scene.view.background = 0xffab_35ee;
    let plain = renderer.draw(&scene, 5, 7).expect("plain").pixels.to_vec();
    for value in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        scene.view.vignette = 1.;
        assert_ne!(renderer.draw(&scene, 5, 7).expect("darkened").pixels, plain);
        let kept = renderer.bytes();
        scene.view.vignette = value;
        assert_eq!(renderer.draw(&scene, 5, 7).expect("disabled").pixels, plain);
        assert_eq!(kept - renderer.bytes(), 3 * 4 * 4);
    }
}

#[test]
fn ascii_metadata_and_clear_follow_the_mode() {
    let mut renderer = Renderer::default();
    let mut scene = Scene::default();
    scene.view.ascii = true;
    scene.view.eye = [0., 0., 8.25];
    scene.view.background = 0x8000_00ff;
    let mut object = square(0.25, 0xff00_ff00);
    object.surface.ascii_style = 3;
    object.surface.ascii_set = scene.ascii_sets.index([0.75, 0.25, 1., 1.], [0., 1., 0., 0.5]);
    scene.instances.push(object);
    let image = renderer.draw(&scene, 1, 1).expect("ascii");
    assert_eq!(image.depth, [0.25]);
    assert_eq!(image.info, [[128, 3, 1, 189]]);
    assert_eq!(image.sets.len(), 8);
    assert_eq!(image.tints[1], [0., 1., 0., 0.5]);
    scene.instances.clear();
    let image = renderer.draw(&scene, 1, 1).expect("clear");
    assert_eq!(image.pixels, [128, 0, 0, 255]);
    assert_eq!(image.info, [[255, 0, 0, 128]]);
    scene.view.ascii = false;
    let image = renderer.draw(&scene, 1, 1).expect("normal");
    assert_eq!(image.pixels, [128, 0, 0, 128]);
    assert!(image.info.is_empty() && image.depth.is_empty() && image.tints.is_empty() && image.sets.is_empty());
}

#[test]
fn set_table_keeps_the_first_seven_overrides() {
    let mut table = AsciiSets::default();
    for i in 1..10 {
        let key = [i as f32, 1., 0., 1.];
        for _ in 0..2 {
            assert_eq!(table.index(key, [0.; 4]), if i < 8 { i } else { 0 });
        }
    }
}

#[test]
fn malformed_meshes_and_limits() {
    let mut renderer = Renderer::default();
    let mut scene = Scene::default();
    assert!(matches!(Mesh::new(Vec::new(), vec![u32::MAX, 0, 1]), Err(Error::InvalidMesh)));
    assert!(matches!(Mesh::new(Vec::new(), vec![0]), Err(Error::InvalidMesh)));
    for side in [0, MAX_SIDE + 1, usize::MAX] {
        assert_eq!(renderer.draw(&scene, side, 1).expect_err("width"), Error::InvalidSize);
        assert_eq!(renderer.draw(&scene, 1, side).expect_err("height"), Error::InvalidSize);
    }
    let mut object = square(0.5, u32::MAX);
    object.transform[0][1] = f32::NAN;
    scene.instances.push(object);
    assert_eq!(renderer.draw(&scene, 1, 1).expect("invalid matrix").pixels, [0; 4]);
    scene.instances.push(square(0.5, u32::MAX));
    scene.view.triangles = 1;
    assert_eq!(renderer.draw(&scene, 1, 1).expect("budget").pixels, [0; 4]);
}

#[test]
fn shared_workers_and_cached_geometry_follow_each_edit() {
    use std::sync::Arc;
    let mut scene = Arc::new(Scene { instances: vec![square(0.25, 0xff00_ff00)], ..Scene::default() });
    let mut renderer = Renderer::default();
    renderer.set_lanes(6);
    for i in 0..20 {
        let s = Arc::make_mut(&mut scene);
        match i {
            1 => s.view.background = 0xff00_00ff,
            2 => s.view.light.fog = Some([0., 1.]),
            3 => s.view.light.fog_color = [0., 0., 1.],
            4 => s.view.light.fog = None,
            5 => s.instances[0].surface = Surface::new(1, 90, 0),
            6 => s.view.light.ambient = [0.; 3],
            7 => s.instances[0].surface = Surface::default(),
            8 => s.instances[0].transform[3][0] = 0.3,
            9 => s.instances[0].color = 0xff00_00ff,
            10 => s.view.view_proj[0][0] = 0.75,
            11 => {
                s.instances[0].surface.texture =
                    Some(loom_raster_3d::Texture::new(1, 1, vec![123, 144, 17, 255]).expect("map"))
            }
            12 => s.view.ascii = true,
            13 => s.instances[0].surface.ascii_style = 5,
            14 => s.view.triangles = 0,
            15 => s.view.triangles = 10,
            16 => s.view.ascii = false,
            17 => s.instances[0] = square(0.7, 0xffff_0000),
            18 => s.instances.clear(),
            _ => {}
        }
        let mut fresh = Renderer::default();
        fresh.set_lanes(1);
        let expected = fresh.draw(&scene, 137, 125).expect("single lane");
        let actual = renderer.draw_shared(&scene, 137, 125).expect("workers");
        assert!(
            actual.pixels == expected.pixels && actual.depth == expected.depth && actual.info == expected.info,
            "change {i}"
        );
        assert_eq!(Arc::strong_count(&scene), 1);
    }
    renderer.release();
    assert_eq!(renderer.bytes(), 0);
}

#[test]
fn pose_and_billboard_apply_after_mesh_upload() {
    use loom_raster_3d::Binding;
    let mut object = square(0.5, 0xff00_00ff);
    let v = object.mesh.vertices().to_vec();
    let indices = object.mesh.indices().to_vec();
    assert!(Mesh::model(v.clone(), indices.clone(), vec![]).is_err());
    let binding = Binding { weights: [0.5, 0.5, 0., 0.], joints: [0, 400, 0, 0], card: [512, 0] };
    let mesh = Mesh::model(v, indices, vec![binding; 4]).expect("model");
    let mut right = IDENTITY;
    right[3][0] = 1.;
    object.mesh = mesh.posed(vec![IDENTITY, right].into()).expect("bones");
    assert!(mesh.posed(vec![IDENTITY; 257].into()).is_err());
    let mut scene = Scene { instances: vec![object], ..Scene::default() };
    let mut renderer = Renderer::default();
    assert_eq!(renderer.draw(&scene, 2, 1).expect("posed").pixels, [0, 0, 0, 0, 255, 0, 0, 255]);
    scene.view.right = [-1., 0., 0.];
    assert_eq!(renderer.draw(&scene, 2, 1).expect("turned").pixels, [255, 0, 0, 255, 255, 0, 0, 255]);
}

#[test]
fn four_bones_move_a_vertex_by_their_weights_and_turn_its_normal() {
    let drawn = |mut object: Instance| {
        object.surface.kind = 1;
        let scene = Scene { instances: vec![object], ..Scene::default() };
        let mut renderer = Renderer::default();
        let picture = renderer.draw(&scene, 16, 16).expect("drawn");
        (picture.pixels.to_vec(), picture.depth.to_vec())
    };
    let posed = |weights, bones: [Matrix; 4]| {
        let object = square(0., 0xff80_8080);
        let (vertices, indices) = (object.mesh.vertices().to_vec(), object.mesh.indices().to_vec());
        let binding = Binding { weights, joints: [0, 1, 2, 3], card: [0; 2] };
        let mesh = Mesh::model(vertices, indices, vec![binding; 4]).expect("model");
        drawn(Instance { mesh: mesh.posed(bones.into()).expect("bones"), ..object })
    };
    let placed = |transform| drawn(Instance { transform, ..square(0., 0xff80_8080) });
    let shift = |[x, y, z]: [f32; 3]| {
        let mut bone = IDENTITY;
        bone[3] = [x, y, z, 1.];
        bone
    };
    let bones = [[1., 0., 0.], [0., 2., 0.], [0., 0., 1.], [2., 2., 2.]].map(shift);
    assert!(posed([0.5, 0.25, 0.125, 0.125], bones) == placed(shift([0.75, 0.75, 0.375])));

    let (sin, cos) = 0.5f32.sin_cos();
    let mut turned = shift([0., 0., 0.5]);
    turned[1] = [0., cos, sin, 0.];
    turned[2] = [0., -sin, cos, 0.];
    let (found, _) = posed([0., 1., 0., 0.], [IDENTITY, turned, IDENTITY, IDENTITY]);
    let ((expected, _), (flat, _)) = (placed(turned), placed(shift([0., 0., 0.5])));
    assert!(found.iter().zip(&expected).all(|(a, b)| a.abs_diff(*b) <= 1));
    let middle = (8 * 16 + 8) * 4;
    assert!(found[middle].abs_diff(flat[middle]) > 8, "{} {}", found[middle], flat[middle]);
}

#[test]
fn clouds_animate_only_when_the_sun_reaches_a_lit_surface() {
    let mut scene = Scene { instances: vec![square(0.25, u32::MAX)], ..Scene::default() };
    scene.view.clouds_moving = true;
    scene.view.light.clouds = Some(loom_raster_3d::Clouds::new([0.5; 4], [0.; 2]));
    let mut renderer = Renderer::default();
    renderer.draw(&scene, 2, 2).expect("unlit");
    assert!(!renderer.animates_clouds());
    scene.instances[0].surface.kind = 1;
    renderer.draw(&scene, 2, 2).expect("lit");
    assert!(renderer.animates_clouds());
    scene.view.light.sun = [0.; 3];
    renderer.draw(&scene, 2, 2).expect("night");
    assert!(!renderer.animates_clouds());
}

#[test]
fn ascii_node_defaults_and_packed_indices_use_the_swift_layout() {
    let mut table = AsciiSets::default();
    assert_eq!(table.index_node([1., 0., 0., 1.], [1., 1., 1., 0.]), 0);
    for i in 1..8 {
        assert_eq!(table.bits([i as f32, 0., 0., 0.], [0.; 4]), ((i & 3) << 26) | ((i >> 2) << 31));
    }
}

#[test]
fn flat_mesh_scratch_matches_vertex_shading_across_edits() {
    let grid = |n: u32, uniform: bool| {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                let u = 2. * x as f32 / n as f32 - 1.;
                let v = 2. * y as f32 / n as f32 - 1.;
                vertices.push(Vertex {
                    position: [u, v, 0.25 + 0.4 * u * v],
                    normal: [0., 0., 1.],
                    color: 0xff9b_e357,
                    uv: [0.; 2],
                });
                if x > 0 && y > 0 {
                    let i = y * (n + 1) + x;
                    indices.extend([i - n - 2, i - n - 1, i, i - n - 2, i, i - 1]);
                }
            }
        }
        if !uniform {
            vertices.push(Vertex { color: 0, ..vertices[0] });
        }
        Mesh::new(vertices, indices).expect("grid")
    };
    let make = |uniform| {
        let mut scene = Scene::default();
        for (i, n) in [9, 2, 6].into_iter().enumerate() {
            let mut instance = square(0., [0xff1d_44ff, 0xff56_1234, 0xff89_e132][i]);
            instance.mesh = grid(n, uniform);
            instance.transform[3][0] = i as f32 * 0.25 - 0.25;
            instance.transform[3][2] = i as f32 * 0.02;
            scene.instances.push(instance);
        }
        scene
    };
    let mut scene = make(true);
    let mut reference = make(false);
    let mut a = Renderer::default();
    let mut b = Renderer::default();
    a.set_lanes(6);
    b.set_lanes(1);
    for offset in [0., 0.125, 0.125, 0.625, -0.375] {
        scene.view.view_proj[3][0] = offset;
        reference.view.view_proj = scene.view.view_proj;
        let expected = b.draw(&reference, 105, 97).expect("full vertices");
        let actual = a.draw(&scene, 105, 97).expect("flat vertices");
        assert!(actual.pixels == expected.pixels);
    }
}

#[test]
fn repeated_flat_draws_invalidate_on_filters_errors_and_changes() {
    use loom_raster_3d::SpriteLayer;
    let mut scene = Scene { instances: vec![square(0.5, 0xff34_57af)], ..Default::default() };
    let mut renderer = Renderer::default();
    renderer.set_lanes(1);
    for step in 0..13 {
        match step {
            2 => scene.view.vignette = 0.75,
            3 => scene.view.vignette = 0.,
            4 => scene.instances[0].transform[3][0] = 0.25,
            5 => scene.view.background = 0xff98_2345,
            6 => scene.view.view_proj[3][0] = -0.5,
            7 => scene.instances[0].color = 0xff22_4466,
            8 => scene.detail.sprites_in_front = Some(SpriteLayer::Sparse(vec![(37 * 29, [1.; 4])].into())),
            9 => scene.detail.sprites_in_front = None,
            10 => scene.view.ascii = true,
            11 => scene.view.ascii = false,
            _ => {}
        }
        let mut fresh = Renderer::default();
        fresh.set_lanes(1);
        let expected = fresh.draw(&scene, 37, 29);
        let actual = renderer.draw(&scene, 37, 29);
        match (actual, expected) {
            (Ok(a), Ok(b)) => assert!(a.pixels == b.pixels && a.depth == b.depth && a.info == b.info, "step {step}"),
            (Err(a), Err(b)) => assert_eq!(a, b),
            _ => panic!("step {step}"),
        }
    }
}

#[test]
fn material_colors_follow_coverage_and_can_only_resolve_the_requested_band() {
    let mut renderer = Renderer::default();
    let mut near = square(0.25, 0xff00_ff00);
    near.surface.shader_range = Some(7..9);
    let far = square(0.75, 0xff00_00ff);
    let mut scene = Scene { instances: vec![far, near], ..Default::default() };
    let prepared = renderer.materials(scene.clone(), 17, 19).unwrap();
    let mut owners = vec![0; 17 * 3 * 4];
    let mut pixels = vec![0; owners.len()];
    let colors = vec![0xffaa_bbcc; owners.len()];
    assert!(prepared.owners(6, 1, &mut owners).is_err());
    assert!(prepared.owners(0, 2, &mut owners).is_err());
    assert!(prepared.owners(0, 1, &mut owners[..12]).is_err());
    assert!(prepared.resolve(0, 1, &colors, &mut pixels).is_err());
    prepared.owners(0, 1, &mut owners).unwrap();
    assert!(owners.iter().all(|&id| id == 8 || id == 9));
    assert!(prepared.resolve(1, 1, &colors, &mut pixels).is_err());
    prepared.resolve(0, 1, &colors, &mut pixels).unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().all(|&c| c == [0xcc, 0xbb, 0xaa, 0xff]));
    assert!(prepared.resolve(0, 1, &colors, &mut pixels).is_err());
    drop(prepared);
    scene.instances[1].surface.shader_range = Some(7..8);
    assert!(renderer.materials(scene, 17, 19).is_err());
}

#[test]
fn material_owners_match_source_ids_when_a_neighbour_is_not_projected_on_both_sides() {
    let mut renderer = Renderer::default();
    let mut mesh = square(0.25, 0xff00_ff00);
    mesh.surface.shader_range = Some(7..9);
    let scene = Scene { instances: vec![mesh], ..Default::default() };
    let render = |renderer: &mut Renderer, ids: &[u32]| {
        let prepared = renderer.materials_with_ids(scene.clone(), 17, 19, Some(ids)).unwrap();
        let mut owners = vec![0; 17 * 16 * 4];
        let mut pixels = vec![0; owners.len()];
        prepared.owners(0, 0, &mut owners).unwrap();
        prepared.resolve(0, 0, &vec![0xffaa_bbcc; owners.len()], &mut pixels).unwrap();
        (owners, pixels)
    };
    let (both, colored) = render(&mut renderer, &[57, 65]);
    assert!(both.contains(&1) && both.contains(&2));
    let (extra, same) = render(&mut renderer, &[1, 57, 58, 65]);
    assert_eq!(same, colored);
    let (second, mixed) = render(&mut renderer, &[65]);
    assert_ne!(mixed, colored);
    for i in 0..both.len() {
        assert_eq!(extra[i], if both[i] == 1 { 2 } else { 4 });
        assert_eq!(second[i], u32::from(both[i] == 2));
    }
    assert!(render(&mut renderer, &[]).0.iter().all(|&id| id == 0));
}

#[test]
fn material_owners_match_source_ids_when_instances_are_not_in_range_order() {
    let mut left = square(0.25, 0xff00_ff00);
    left.transform[0][0] = 0.5;
    left.transform[3][0] = -0.5;
    left.surface.shader_range = Some(7..9);
    let mut right = square(0.25, 0xff00_00ff);
    right.transform[0][0] = 0.5;
    right.transform[3][0] = 0.5;
    right.surface.shader_range = Some(0..2);
    let scene = Scene { instances: vec![left, right], ..Default::default() };
    let ids = [1, 9, 57, 65];
    let palette = [0xff11_2233, 0xff44_5566, 0xff77_8899, 0xffaa_bbcc];
    let mut renderer = Renderer::default();
    let prepared = renderer.materials_with_ids(scene.clone(), 32, 16, Some(&ids)).unwrap();
    let mut owners = vec![0; 32 * 16 * 4];
    let mut resolved = vec![0; owners.len()];
    prepared.owners(0, 0, &mut owners).unwrap();
    assert!((1..=4).all(|id| owners.contains(&id)));
    let colors: Vec<u32> = owners.iter().map(|&id| if id == 0 { 0 } else { palette[id as usize - 1] }).collect();
    prepared.resolve(0, 0, &colors, &mut resolved).unwrap();
    drop(prepared);
    let painted = renderer.painted_materials(scene, 32, 16, Some(&ids), &palette).unwrap();
    let mut pixels = vec![0; owners.len()];
    painted.resolve(0, 0, &[], &mut pixels).unwrap();
    assert_eq!(pixels, resolved);
    for color in palette {
        assert!(pixels.as_chunks::<4>().0.contains(&color.to_le_bytes()));
    }
}

#[test]
fn clipped_material_pieces_keep_their_number_within_the_source_triangle() {
    let mut mesh = square(0.25, 0xff00_ff00);
    let mut vertices = mesh.mesh.vertices().to_vec();
    vertices[1].position[2] = -0.25;
    mesh.mesh = Mesh::new(vertices, mesh.mesh.indices().to_vec()).unwrap();
    mesh.surface.shader_range = Some(0..2);
    let scene = Scene { instances: vec![mesh], ..Default::default() };
    let mut renderer = Renderer::default();
    let mut owners = |ids: &[u32]| {
        let prepared = renderer.materials_with_ids(scene.clone(), 32, 16, Some(ids)).unwrap();
        let mut out = vec![0; 32 * 16 * 4];
        prepared.owners(0, 0, &mut out).unwrap();
        out
    };
    let all = owners(&[1, 2, 9]);
    assert!((0..=3).all(|id| all.contains(&id)));
    let remaining = owners(&[2, 9]);
    assert!(all.iter().zip(remaining).all(|(id, kept)| kept == id.saturating_sub(1)));
}

#[test]
fn constant_materials_match_the_sample_path_across_empty_and_partial_bands() {
    let mut mesh = square(0.25, 0xff00_ff00);
    mesh.transform[0][0] = 0.6;
    mesh.transform[1][1] = 0.4;
    mesh.surface.shader_range = Some(0..2);
    let scene = Scene { instances: vec![mesh], ..Default::default() };
    let mut renderer = Renderer::default();
    let palette = [0xff00_00bb, 0xffcc_ee00];
    let mut render = |painted: bool| {
        let flat = if painted { &palette[..] } else { &[] };
        let frame = renderer.painted_materials(scene.clone(), 35, 65, Some(&[1, 9]), flat).unwrap();
        let mut picture = vec![0; 35 * 65 * 4];
        for (band, pixels) in picture.chunks_mut(35 * 16 * 4).enumerate() {
            let mut colors = Vec::new();
            if !painted {
                colors.resize(pixels.len(), 0);
                frame.owners(0, band, &mut colors).unwrap();
                for id in colors.iter_mut().filter(|id| **id != 0) {
                    *id = palette[*id as usize - 1];
                }
            }
            frame.resolve(0, band, &colors, pixels).unwrap();
        }
        picture
    };
    let samples = render(false);
    assert!(palette.iter().all(|c| samples.chunks_exact(4).any(|px| px == c.to_le_bytes())));
    assert_eq!(render(true), samples);
    assert_eq!(render(false), samples);
}

#[test]
fn diffuse_quads_and_the_general_shader_give_the_same_color_at_every_edge() {
    let mut renderer = Renderer::default();
    let mut scene = Scene::default();
    let mut mesh = square(0.5, 0xff89_7305);
    let mut vertices = mesh.mesh.vertices().to_vec();
    for (i, v) in vertices.iter_mut().enumerate() {
        v.normal = [i as f32 - 1., 0.25, 0.8];
        v.color = [0xff00_11ff, 0xffff_ffff, 0x00ff_00ff, 0x3f12_19ff][i];
    }
    mesh.mesh = Mesh::new(vertices, mesh.mesh.indices().to_vec()).unwrap();
    mesh.surface.kind = 1;
    scene.instances.push(mesh);
    for width in 1..34 {
        scene.view.light.fog = None;
        let image = renderer.draw(&scene, width, 35).unwrap().pixels.to_vec();
        scene.view.light.fog = Some([100., 200.]);
        assert_eq!(image, renderer.draw(&scene, width, 35).unwrap().pixels);
    }
}

#[test]
fn diffuse_models_keep_their_own_colors_after_clipping_and_mode_changes() {
    let mut renderer = Renderer::default();
    let mut scene = Scene::default();
    for (index, color) in [0xff68_5432, 0xff56_cc40, 0xffca_0423].into_iter().enumerate() {
        let mut part = square(0.8 - index as f32 * 0.2, color);
        let mut vertices = part.mesh.vertices().to_vec();
        vertices[0].position[2] = -0.1;
        vertices[1].normal = [0., 1., 0.];
        vertices[2].color = 0xffaa_88cc;
        part.mesh = Mesh::model(vertices, part.mesh.indices().to_vec(), vec![Default::default(); 4]).unwrap();
        part.surface.kind = 1;
        part.transform[0][0] = 0.4;
        part.transform[3][0] = index as f32 * 0.6 - 0.6;
        scene.instances.push(part);
    }
    scene.view.light.ambient = [0.8, 0.7, 0.9];
    for lanes in [1, 6] {
        renderer.set_lanes(lanes);
        scene.view.light.fog = None;
        let pixels = renderer.draw(&scene, 79, 49).unwrap().pixels.to_vec();
        assert!(pixels.as_chunks::<4>().0.windows(2).any(|p| p[0] != p[1]));
        assert!(renderer.materials(scene.clone(), 79, 49).is_err());
        scene.view.light.fog = Some([100., 200.]);
        assert_eq!(pixels, renderer.draw(&scene, 79, 49).unwrap().pixels);
        scene.instances.reverse();
    }
}

#[derive(Debug)]
struct ScreenCoordinates;
impl loom_raster_3d::MaterialShader for ScreenCoordinates {
    fn cost(&self) -> f64 {
        100_000.
    }
    fn shade(&self, p: loom_raster_3d::MaterialPoint) -> [f32; 4] {
        [p.screen[0], p.screen[1], p.local[0] * 0.5 + 0.5, 1.]
    }
}

#[test]
fn material_samples_follow_visible_block_centers_in_every_band() {
    let mut object = square(0.5, u32::MAX);
    object.surface.shader = Some(std::sync::Arc::new(ScreenCoordinates));
    let mut renderer = Renderer::default();
    let scene = Scene { instances: vec![object], ..Default::default() };
    for lanes in [1, 3, 6] {
        renderer.set_lanes(lanes);
        let image = renderer.draw(&scene, 64, 64).unwrap();
        for (index, color) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
            let sample = |v: usize| (((v / 4 * 4 + 2) as f32 + 0.5) * 255. / 64.).round() as u8;
            let x = sample(index % 64);
            let y = sample(index / 64);
            assert_eq!(*color, [x, y, x, 255], "pixel {index}, {lanes} lanes");
        }
    }
}

#[derive(Debug, Default)]
struct Counted {
    cost: f64,
    single: std::sync::atomic::AtomicUsize,
    together: std::sync::atomic::AtomicUsize,
}
impl loom_raster_3d::MaterialShader for Counted {
    fn cost(&self) -> f64 {
        self.cost
    }
    fn shade(&self, p: loom_raster_3d::MaterialPoint) -> [f32; 4] {
        self.single.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        [p.screen[0], p.screen[1], p.color[0], 1.]
    }
    fn shade_all(&self, points: &[loom_raster_3d::MaterialPoint], colors: &mut [[f32; 4]]) {
        assert!(points.len() == colors.len() && points.len() <= 64);
        self.together.fetch_add(points.len(), std::sync::atomic::Ordering::Relaxed);
        for (color, p) in colors.iter_mut().zip(points) {
            *color = [p.screen[0], p.screen[1], p.color[0], 1.];
        }
    }
}

#[test]
fn visible_pixels_are_shaded_together_with_others() {
    let draw = |cost: f64, lanes: usize, is_covered: bool| {
        let shaders = [0, 1].map(|_| std::sync::Arc::new(Counted { cost, ..Counted::default() }));
        let mut scene = Scene::default();
        for (i, shader) in shaders.iter().enumerate() {
            let mut object = square(0.5 - i as f32 * 0.1, [0xff00_0000, 0xff00_00ff][i]);
            object.transform[0][0] = 1. - i as f32 * 0.5;
            object.surface.shader = Some(shader.clone());
            scene.instances.push(object);
        }
        if is_covered {
            let mut glass = square(0.1, 0x0000_0000);
            glass.surface.coverage = loom_raster_3d::Coverage::Blend;
            scene.instances.push(glass);
        }
        let mut renderer = Renderer::default();
        renderer.set_lanes(lanes);
        let pixels = renderer.draw(&scene, 64, 48).unwrap().pixels.to_vec();
        let count = |f: fn(&Counted) -> &std::sync::atomic::AtomicUsize| {
            shaders.iter().map(|s| f(s).load(std::sync::atomic::Ordering::Relaxed)).sum::<usize>()
        };
        (pixels, count(|s| &s.single), count(|s| &s.together))
    };
    for lanes in [1, 3] {
        for is_covered in [false, true] {
            let (pixels, single, together) = draw(1., lanes, is_covered);
            assert!(single == 0 && (64 * 48..64 * 49 + 1).contains(&together), "{single} {together}");
            for (i, color) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i % 64, i / 64);
                let byte = |v: usize, side: f32| ((v as f32 + 0.5) / side * 255. + 0.5) as u8;
                let red = if (16..48).contains(&x) { 255 } else { 0 };
                assert_eq!(*color, [byte(x, 64.), byte(y, 48.), red, 255], "{x} {y} {lanes} {is_covered}");
            }
        }
        let (_, single, together) = draw(1e5, lanes, false);
        assert!(single == 0 && together < 64 * 48 / 3, "{single} {together}");
    }
}

#[test]
fn still_materials_sharpen_one_band_at_a_time_and_restart_after_a_new_draw() {
    let mut object = square(0.5, u32::MAX);
    object.surface.shader = Some(std::sync::Arc::new(ScreenCoordinates));
    let scene = Scene { instances: vec![object], ..Default::default() };
    let mut renderer = Renderer::default();
    let rough = renderer.draw_progressive(&scene, 64, 64).unwrap().pixels.to_vec();
    for step in 1..=4 {
        assert!(renderer.refining());
        let image = renderer.refine().unwrap();
        for (i, color) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
            if i / 64 >= step * 16 {
                assert_eq!(color, &rough[4 * i..4 * i + 4]);
            } else {
                let sample = |v: usize| (((v as f32 + 0.5) * 255.) / 64.).round() as u8;
                let x = sample(i % 64);
                assert_eq!(*color, [x, sample(i / 64), x, 255]);
            }
        }
    }
    assert!(!renderer.refining());
    assert_eq!(renderer.draw_progressive(&scene, 64, 64).unwrap().pixels, rough);
    renderer.draw(&Scene::default(), 1, 1).unwrap();
    assert!(!renderer.refining());
}

#[test]
fn refining_another_band_does_not_blend_the_sprites_twice() {
    let mut object = square(0.5, u32::MAX);
    object.surface.shader = Some(std::sync::Arc::new(ScreenCoordinates));
    let mut scene = Scene { instances: vec![object], ..Default::default() };
    let overlay = [(0, [0.5, 0., 0., 0.5]), (4095, [0., 0., 0.5, 0.5])];
    scene.detail.sprites_in_front = Some(loom_raster_3d::SpriteLayer::Sparse(overlay.into()));
    let mut renderer = Renderer::default();
    let image = renderer.draw_progressive(&scene, 64, 64).unwrap();
    let last = image.pixels[4095 * 4..].to_vec();
    let image = renderer.refine().unwrap();
    assert_eq!(&image.pixels[4095 * 4..], last);
    let first = image.pixels[..4].to_vec();
    for _ in 0..3 {
        assert_eq!(&renderer.refine().unwrap().pixels[..4], first);
    }
}

#[test]
fn advancing_sprites_keeps_the_material_refinement_in_progress() {
    let mut object = square(0.5, u32::MAX);
    object.surface.shader = Some(std::sync::Arc::new(ScreenCoordinates));
    let mut scene = Scene { instances: vec![object], ..Default::default() };
    let mut renderer = Renderer::default();
    let start = renderer.draw_progressive(&scene, 64, 64).unwrap().pixels.to_vec();
    let mut count = 0;
    while renderer.refining() {
        let index = count % 2;
        scene.detail.sprites_in_front =
            Some(loom_raster_3d::SpriteLayer::Sparse([(index as u32, [1., 0., 0., 1.])].into()));
        let pixels = renderer.refine_with_sprites(&scene).unwrap().pixels;
        assert_eq!(&pixels[index * 4..index * 4 + 4], &[255, 0, 0, 255]);
        assert_ne!(&pixels[(1 - index) * 4..(1 - index) * 4 + 4], &[255, 0, 0, 255]);
        assert_ne!(&pixels[8..], &start[8..]);
        count += 1;
        assert!(count <= 64);
    }
    assert!(count > 1);
}

#[test]
fn only_a_model_material_without_wrapping_or_glow_texture_keeps_one_color_under_fog() {
    use loom_raster_3d::{Texture, Wrap, WrapMode};
    let mut object = square(0.5, 0xff98_c475);
    let corners = [[-0.9, -0.6, 0.2], [0.9, -0.9, 0.4], [0.6, 0.9, 0.7], [-0.9, 0.6, 0.6]];
    let mut vertices = object.mesh.vertices().to_vec();
    for (v, at) in vertices.iter_mut().zip(corners) {
        v.position = at;
    }
    object.mesh = Mesh::model(vertices, object.mesh.indices().to_vec(), vec![Default::default(); 4]).unwrap();
    object.surface.culls = false;
    let mut scene = Scene { instances: vec![object], ..Scene::default() };
    scene.view.eye = [-0.4, -0.3, 1.5];
    scene.view.light.fog = Some([0.5, 3.1]);
    scene.view.light.fog_color = [0.2, 0.14, 0.53];
    let clamped = Wrap { u: WrapMode::Clamp, v: WrapMode::Repeat };
    let plain = scene.instances[0].surface.clone();
    let glow = Texture::new(1, 1, vec![255; 4]).unwrap();
    let mut renderer = Renderer::default();
    let mut differs = false;
    for tint in (0..400u32).map(|i| 0xff00_0000 | i.wrapping_mul(0x9e37_79b1) >> 8) {
        scene.instances[0].color = tint;
        let mut draw = |surface: Surface| {
            scene.instances[0].surface = surface;
            renderer.draw(&scene, 64, 64).unwrap().pixels.to_vec()
        };
        let constant = draw(plain.clone());
        let wrapped = draw(Surface { wrap: clamped, ..plain.clone() });
        assert_eq!(wrapped, draw(Surface { emission_wrap: clamped, ..plain.clone() }));
        assert_eq!(wrapped, draw(Surface { emission_texture: Some(glow.clone()), ..plain.clone() }));
        differs |= wrapped != constant;
    }
    assert!(differs);
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, low: f32, high: f32) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * ((self.0 >> 40) as f32 / (1u32 << 24) as f32)
    }

    fn place(&mut self) -> Matrix {
        let axes = [0, 1, 2].map(|_| [self.roll(-1., 1.), self.roll(-1., 1.), self.roll(-1., 1.), 0.]);
        [axes[0], axes[1], axes[2], [self.roll(-6., 6.), self.roll(-6., 6.), self.roll(-9., 3.), 1.]]
    }

    fn border(&mut self) -> Matrix {
        let [across, up, depth] = [self.roll(-2., 2.), self.roll(-2., 2.), self.roll(0.5, 9.)];
        let side = depth * self.roll(-1., 1.).signum();
        let mut place = self.place();
        let is_beside = self.roll(0., 1.) < 0.5;
        place[3] = if is_beside { [side / 1.5 + across, up, -depth, 1.] } else { [across, side / 2. + up, -depth, 1.] };
        place
    }
}

const LENS: Matrix = [[1.5, 0., 0., 0.], [0., 2., 0., 0.], [0., 0., -1.01, -1.], [0., 0., -0.1, 0.]];

fn ball(steps: u32) -> (Vec<Vertex>, Vec<u32>) {
    let point = |i: u32| {
        let (turn, tilt) = ((i % steps) as f32 / steps as f32, (i / steps) as f32 / (steps - 1) as f32);
        let ((s, c), (r, y)) = ((turn * std::f32::consts::TAU).sin_cos(), (tilt * std::f32::consts::PI).sin_cos());
        Vertex { position: [r * c, y, r * s], normal: [r * c, y, r * s], color: u32::MAX, uv: [0.; 2] }
    };
    let faces = (0..steps * (steps - 1)).flat_map(|i| {
        let next = i - i % steps + (i + 1) % steps;
        [i, next, i + steps, next, next + steps, i + steps]
    });
    ((0..steps * steps).map(point).collect(), faces.collect())
}

fn cube() -> (Vec<Vertex>, Vec<u32>) {
    let point = |i: u8| {
        let position = [1, 2, 4].map(|bit| if i & bit == 0 { -1. } else { 1. });
        Vertex { position, normal: position, color: u32::MAX, uv: [0.; 2] }
    };
    let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    ((0..8).map(point).collect(), faces.into_iter().flat_map(|[a, b, c, d]| [a, b, c, a, c, d]).collect())
}

fn drawn(scene: &Scene) -> Vec<u8> {
    Renderer::default().draw(scene, 48, 36).expect("draw").pixels.to_vec()
}

#[test]
fn a_mesh_left_out_of_the_view_was_not_visible() {
    let still = Binding { weights: [1., 0., 0., 0.], ..Binding::default() };
    let models = [ball(6), cube()].map(|(points, faces)| {
        let model = Mesh::model(points.clone(), faces, vec![still; points.len()]).expect("model");
        let always = model.posed([IDENTITY].into()).expect("pose");
        (model, always)
    });
    let mut dice = Dice(7);
    let mut seen = 0;
    for round in 0..240 {
        let (model, always) = &models[round % 2];
        let mut scene = Scene::default();
        scene.view.view_proj = LENS;
        scene.view.background = 0xff00_0000;
        scene.view.light.ambient = [0.3; 3];
        scene.view.light.sun = [0.7; 3];
        scene.view.light.towards_sun = [0., 0.8, 0.6];
        scene.view.light.projection = (round % 7 == 1).then(|| ShadowProjection {
            matrix: [[0.2, 0., 0., 0.], [0., 0.1, 0.05, 0.], [0., 0.2, -0.05, 0.], [0., 0., 0.5, 1.]],
            texel: 0.01,
            bias: 0.001,
        });
        for _ in 0..1 + round % 5 {
            scene.instances.push(Instance {
                mesh: model.clone(),
                transform: if round % 4 < 2 { dice.border() } else { dice.place() },
                color: 0xff00_0000 | dice.roll(0., 16_777_215.) as u32,
                surface: Surface { culls: round % 3 == 0, ..Surface::new(1, 128, 0) },
            });
        }
        let mut whole = scene.clone();
        for item in &mut whole.instances {
            item.mesh = always.clone();
        }
        let picture = drawn(&whole);
        assert!(drawn(&scene) == picture, "{round}");
        seen += usize::from(picture.as_chunks::<4>().0.iter().any(|&p| p != [0, 0, 0, 255]));
    }
    assert!((60..220).contains(&seen), "{seen}");
}

#[test]
fn a_pose_brings_a_model_into_the_view() {
    let bone = Binding { weights: [1., 0., 0., 0.], ..Binding::default() };
    let (points, faces) = cube();
    let model = Mesh::model(points, faces, vec![bone; 8]).expect("model");
    let mut moved = IDENTITY;
    moved[3] = [-40., 0., -5., 1.];
    let mesh = model.posed([moved].into()).expect("pose");
    let mut transform = IDENTITY;
    transform[3][0] = 40.;
    let mut scene = Scene::default();
    scene.view.view_proj = LENS;
    for (mesh, is_seen) in [(model, false), (mesh, true)] {
        scene.instances = vec![Instance { mesh, transform, color: u32::MAX, surface: Surface::default() }];
        assert_eq!(drawn(&scene)[(18 * 48 + 24) * 4], if is_seen { 255 } else { 0 });
    }
}

#[test]
fn meshes_out_of_the_view_change_no_pixel_of_the_others() {
    let (points, faces) = ball(9);
    let round = Mesh::new(points, faces).expect("ball");
    let mut dice = Dice(11);
    let mut seen = 0;
    for turn in 0..60 {
        let mesh = if turn % 2 == 0 { round.clone() } else { square(0., 0).mesh };
        let item = |transform, color| Instance { mesh: mesh.clone(), transform, color, surface: Surface::default() };
        let mut scene = Scene::default();
        scene.view.view_proj = LENS;
        for i in 0..6 {
            let mut place = dice.place();
            place[3] = [dice.roll(-3., 3.), dice.roll(-2., 2.), dice.roll(-9., -4.), 1.];
            scene.instances.push(item(place, 0xff00_0000 | (i + 1) * 0x1a_2b3c));
        }
        let mut crowd = scene.clone();
        for i in 0..6 {
            let mut place = dice.place();
            place[3] = [[40., 0., -5., 1.], [0., -40., -5., 1.], [0., 0., 9., 1.]][i % 3];
            crowd.instances.insert(i * 2, item(place, u32::MAX));
        }
        let mut renderer = Renderer::default();
        for step in 0..3 {
            if step == 2 {
                scene.instances[turn % 6].surface = Surface::new(1, 90, 0);
                crowd.instances[turn % 6 * 2 + 1].surface = Surface::new(1, 90, 0);
            }
            let picture = renderer.draw(&crowd, 48, 36).expect("crowd").pixels;
            assert!(picture == drawn(&scene), "{turn} {step}");
            seen += usize::from(picture.iter().any(|&byte| byte != 0));
        }
        crowd.view.triangles = mesh.indices().len() / 3 * 6;
        assert!(drawn(&crowd) == drawn(&scene), "{turn}, limit");
    }
    assert!(seen > 150);
}

#[test]
fn a_mirrored_mesh_keeps_its_front_side() {
    let across = |v: [f32; 3]| [-v[0], v[1], v[2]];
    let (points, faces) = ball(9);
    let other: Vec<Vertex> =
        points.iter().map(|&v| Vertex { position: across(v.position), normal: across(v.normal), ..v }).collect();
    let turned: Vec<u32> = faces.as_chunks::<3>().0.iter().flat_map(|&[a, b, c]| [a, c, b]).collect();
    let (ball, baked) = (Mesh::new(points, faces).expect("ball"), Mesh::new(other, turned).expect("mirrored"));
    let mut mirror = IDENTITY;
    mirror[0][0] = -1.;
    mirror[3] = [1., 0., -5., 1.];
    let mut place = IDENTITY;
    place[3] = mirror[3];
    let plain = Surface::default();
    let cases = [
        ("flat", plain.clone(), u32::MAX),
        ("lit", Surface::new(1, 90, 0), u32::MAX),
        ("both sides", Surface { culls: false, flips_back: true, ..Surface::new(1, 90, 0) }, u32::MAX),
        ("blend", Surface { coverage: Coverage::Blend, ..plain.clone() }, 0x80ff_ffff),
    ];
    let mut wrong = Vec::new();
    for (name, surface, color) in cases {
        for shadows in [false, true] {
            let mut scene = Scene::default();
            scene.view.view_proj = LENS;
            scene.view.light.ambient = [0.3; 3];
            scene.view.light.sun = [0.7; 3];
            scene.view.light.towards_sun = [0.6, 0.6, 0.5];
            scene.view.light.projection = shadows.then(|| ShadowProjection {
                matrix: [[0.2, 0., 0., 0.], [0., 0.1, 0.05, 0.], [0., 0.2, -0.05, 0.], [0., 0., 0.5, 1.]],
                texel: 0.01,
                bias: 0.001,
            });
            let item =
                |mesh: &Mesh, transform| Instance { mesh: mesh.clone(), transform, color, surface: surface.clone() };
            scene.instances = vec![item(&ball, mirror)];
            let shown = drawn(&scene);
            scene.instances = vec![item(&baked, place)];
            if shown != drawn(&scene) {
                wrong.push((name, shadows));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
