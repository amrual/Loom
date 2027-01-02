use super::{queries::query, stage::{Reply, Stage, eased, within}};
use loom_runtime::{access::AccessHost, controls::Point, display::Affine, model::Frame, session::{Input, Input::{Bool, Double, Int, List, Null, Text}}};

const CENTER: [f64; 2] = [120., 100.];

fn apply(pose: Affine, [x, y]: [f64; 2]) -> [f64; 2] {
    [pose.a * x + pose.c * y + pose.tx, pose.b * x + pose.d * y + pose.ty]
}

#[track_caller]
fn point(found: [f64; 2], wanted: [f64; 2]) {
    for (value, wanted) in found.into_iter().zip(wanted) {
        within(value, wanted, 1e-7);
    }
}

fn wide(source: &str) -> Stage {
    let mut stage = Stage::open(source);
    stage.size = [240., 200.];
    stage
}

fn page(body: &str) -> Stage {
    wide(&format!("state m = nil\nZStack {{ {body} }}.frame(width: 240, height: 200)"))
}

fn face(modifiers: &str) -> Stage {
    page(&format!(r#"ZStack {{ Media("ink").frame(width: 40, height: 20) }}.frame(width: 40, height: 20){modifiers}.onTap {{ emit("tap") }}.accessibilityLabel("Face")"#))
}

fn pointed(modifiers: &str) -> Stage {
    let mut stage = face(modifiers);
    stage.draw(0., &[]);
    stage.hover([130., 105.]);
    for frame in 1..=120 {
        stage.draw(f64::from(frame) / 60., &[]);
    }
    stage.draw(3., &[]);
    stage
}

impl Stage {
    fn art_poses(&self) -> Vec<(String, Affine, f64, bool)> {
        let data = query(self.id, &[Text("presentedArt")]).unwrap();
        let (mut r, mut art) = (Reply(&data), Vec::new());
        while !r.0.is_empty() {
            let name = r.text();
            let [a, b, c, d, tx, ty, _, _, opacity] = r.numbers();
            art.push((name, Affine { a, b, c, d, tx, ty }, opacity, r.byte() != 0));
        }
        art
    }

    fn last(&self) -> Option<(Affine, bool)> {
        self.art_poses().pop().map(|(_, pose, _, simple)| (pose, simple))
    }

    fn pose(&mut self, time: f64) -> Option<Affine> {
        self.draw(time, &[]);
        self.last().map(|(pose, _)| pose)
    }

    fn corner(&mut self, time: f64) -> [f64; 2] {
        apply(self.pose(time).unwrap(), [0., 0.])
    }

    fn slant(&self, matrix: Option<&[f64]>) {
        let values = matrix.map(|matrix| matrix.iter().copied().map(Double).collect::<Vec<_>>());
        self.set("m", values.as_deref().map_or(Null, List));
    }

    fn hit(&self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let hit = self.page(|live| live.page.hit_target(Point { x, y }, |_, target| target.control.tap).unwrap());
        hit.map(|hit| [hit.point.x, hit.point.y])
    }

    fn told(&self, label: &str) -> [[f64; 2]; 2] {
        struct Reader;
        impl AccessHost for Reader {}
        let [width, height] = self.size;
        self.page(|live| {
            let rows = live.page.told(&Reader, Frame { x: 0., y: 0., width, height }, &mut live.metrics).unwrap().unwrap();
            let Frame { x, y, width, height } = rows.iter().find(|row| row.label == label).unwrap().frame;
            [[x, y], [x + width, y + height]]
        })
    }

    fn pointer(&self, kind: i64, [x, y]: [f64; 2], rest: &[Input<'_>]) -> Vec<String> {
        let event = [&[Int(kind), Double(x), Double(y)], rest].concat();
        let reply = self.ask(&[Text("pointer"), List(&event), Double(x), Double(y), Int(0), Double(self.time), Bool(false), Double(3.), Double(0.)]);
        Reply(&reply).emitted()
    }

    fn call(&mut self, handler: &str, time: f64) {
        self.time = time;
        self.ask(&[Text("send"), Double(time), List(&[Int(1), Text(handler), List(&[])])]);
    }
}

fn cube(faces: &str, window: &str, width: u32, height: u32) -> Stage {
    Stage::ready(&format!(r#"
        state p = 0.0
        state way = "right"
        state settle = false
        state on = true
        ZStack {{ ZStack {{ {faces} }}.frame(width: {width}, height: {height})
            .cube(on ? ["progress": p, "direction": way, "settle": settle {window}] : nil)
        }}.frame(width: 200, height: 200)
    "#))
}

fn cube_faces(width: u32, height: u32) -> String {
    ["one", "two"].map(|name| format!(r#"Media("{name}").frame(width: {width}, height: {height}).onTap {{ emit("{name}") }}"#)).join("\n")
}

fn flat_cube_side(stage: &Stage, side: &str) {
    let art = stage.art_poses();
    assert_eq!(art.len(), 1);
    let (name, pose, opacity, _) = &art[0];
    assert_eq!(name, side);
    assert_eq!(*opacity, 1.);
    pose_matches(*pose, [1., 0., 0., 1., 50., 80.]);
}

#[track_caller]
fn pose_matches(pose: Affine, expected: [f64; 6]) {
    for (value, wanted) in [pose.a, pose.b, pose.c, pose.d, pose.tx, pose.ty].into_iter().zip(expected) {
        within(value, wanted, 1e-6);
    }
}

#[test]
fn cube_faces_turn_fade_and_take_clicks() {
    for (way, sign) in [("right", 1.), ("left", -1.)] {
        let mut stage = cube(&cube_faces(100, 40), "", 100, 40);
        stage.draw(0., &[("way", Text(way))]);
        flat_cube_side(&stage, "one");
        assert_eq!(stage.click([100., 100.]), ["one"]);
        stage.draw(1., &[("p", Double(0.25))]);
        let art = stage.art_poses();
        let [one, two] = ["one", "two"].map(|name| art.iter().find(|row| row.0 == name).unwrap());
        let theta = std::f64::consts::FRAC_PI_8;
        within(one.2, 0.75, 1e-6);
        within(two.2, 0.25, 1e-6);
        within(one.1.a, theta.cos(), 0.02);
        within(two.1.a, theta.sin(), 0.02);
        let [first, second] = [one, two].map(|row| apply(row.1, [50., 20.]));
        assert!((first[0] - 100.) * sign > 5.);
        assert!((second[0] - 100.) * sign < -30.);
        within(first[1], 100., 1e-6);
        if way == "right" {
            assert_eq!(stage.click([60., 100.]), ["two"]);
            assert_eq!(stage.click([120., 100.]), ["one"]);
        }
        stage.draw(2., &[("p", Double(1.))]);
        flat_cube_side(&stage, "two");
        assert_eq!(stage.click([100., 100.]), ["two"]);
    }
}

#[test]
fn cube_drags_immediately_and_settles_only_when_requested() {
    for settle in [false, true] {
        let mut stage = cube(&cube_faces(100, 40), "", 100, 40);
        stage.draw(0., &[("settle", Bool(settle))]);
        stage.draw(1., &[("p", Double(0.5))]);
        assert_eq!(stage.art_poses().iter().find(|row| row.0 == "two").unwrap().2, 0.5);
        stage.draw(2., &[("p", Double(1.))]);
        if settle {
            assert_eq!(stage.art_poses().iter().find(|row| row.0 == "two").unwrap().2, 0.5);
            stage.draw(2.125, &[]);
            let art = stage.art_poses();
            let [one, two] = ["one", "two"].map(|name| art.iter().find(|row| row.0 == name).unwrap());
            within(one.1.a, std::f64::consts::FRAC_PI_8.sin(), 0.02);
            assert!(two.2 > 0.8 && two.2 < 0.95);
            within(one.2 + two.2, 1., 1e-6);
            stage.draw(2.3, &[]);
        }
        flat_cube_side(&stage, "two");
    }
}

#[test]
fn cube_faces_keep_their_box_and_follow_transparent_wrappers() {
    let mut small = cube(&cube_faces(100, 40), "", 100, 40);
    let mut large = cube(&cube_faces(200, 200), r#", "box": [50, 80, 100, 40]"#, 200, 200);
    for stage in [&mut small, &mut large] {
        stage.draw(0., &[("p", Double(0.4))]);
    }
    let center = |stage: &Stage, name: &str, center| apply(stage.art_poses().into_iter().find(|row| row.0 == name).unwrap().1, center);
    for name in ["one", "two"] {
        point(center(&small, name, [50., 20.]), center(&large, name, [100., 100.]));
    }
    for (faces, changes) in [
        (r#"for name in ["one", "two"] key name { Media(name).frame(width: 100, height: 40) }"#, [("on", Bool(false))]),
        (r#"Group { Media("one").frame(width: 100, height: 40) } if on { Media("two").frame(width: 100, height: 40) }"#, [("p", Double(0.5))]),
    ] {
        let mut stage = cube(faces, "", 100, 40);
        flat_cube_side(&stage, "one");
        stage.draw(1., &changes);
        let mut art = stage.art_poses();
        art.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(art.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        if changes[0].0 == "on" {
            for (_, pose, alpha, _) in art {
                assert_eq!(pose, Affine { a: 1., b: 0., c: 0., d: 1., tx: 50., ty: 80. });
                assert_eq!(alpha, 1.);
            }
        } else {
            assert_eq!(art[0].2, 0.5);
        }
    }
}

fn turned_face(state: &str, modifiers: &str) -> Stage {
    Stage::open(&format!(r#"{state}
        ZStack {{ ZStack {{ Media("face").frame(width: 100, height: 40) }}.frame(width: 100, height: 40){modifiers} }}
            .frame(width: 200, height: 200)
    "#))
}

#[test]
fn a_turn_keeps_its_anchor_before_rotation_scale_and_offset() {
    for (modifiers, pose) in [
        (".rotation3D(60)", [0.5, 0., 0., 1., 75., 80.]),
        (r#".rotation3D(-60, axis: "y", perspective: 0)"#, [0.5, 0., 0., 1., 75., 80.]),
        (r#".rotation3D(60, axis: "x")"#, [1., 0., 0., 0.5, 50., 90.]),
        (".rotation3D(180)", [-1., 0., 0., 1., 150., 80.]),
        (".rotation3D(60).rotation(90).scale(2).offset(x: 10, y: 20)", [0., 1., -2., 0., 150., 70.]),
        (r#".anchor("leading").rotation3D(60, perspective: 0)"#, [0.5, 0., 0., 1., 50., 80.]),
    ] {
        pose_matches(turned_face("", modifiers).pose(0.).unwrap(), pose);
    }
    let z = turned_face("", r#".rotation3D(30, axis: "z")"#).pose(0.).unwrap();
    assert_eq!(z, turned_face("", ".rotation(30)").pose(0.).unwrap());
    let near = turned_face("", r#".anchor("leading").rotation3D(60, perspective: 100)"#).pose(0.).unwrap();
    assert!((near.a - 0.5).abs() > 0.01);
    let w = 1. + 50. * 60_f64.to_radians().sin() / 100.;
    point(apply(near, [50., 20.]), [50. + 25. / w, 100.]);
}

#[test]
fn a_one_sided_turn_draws_and_taps_only_the_face_toward_the_viewer() {
    for (angle, shown) in [(0, true), (80, true), (100, false), (180, false), (260, false), (280, true), (-100, false)] {
        for axis in ["x", "y"] {
            for back in [false, true] {
                let modifiers = format!(r#".rotation3D({angle}, axis: "{axis}").backface({back})"#);
                assert_eq!(turned_face("", &modifiers).pose(0.).is_some(), shown || back, "{axis} {angle} {back}");
            }
        }
    }
    for modifiers in [r#".rotation3D(180, axis: "z").backface(false)"#, ".scaleX(-1).rotation3D(20).backface(false)"] {
        assert!(turned_face("", modifiers).pose(0.).is_some(), "{modifiers}");
    }
    let mut stage = Stage::open(r#"
        state angle = 0
        ZStack {
            Media("front").frame(width: 100, height: 40).rotation3D(angle).backface(false).onTap { emit("front") }
            Media("back").frame(width: 100, height: 40).rotation3D(angle + 180).backface(false).onTap { emit("back") }
        }.frame(width: 200, height: 200)
    "#);
    for (angle, side) in [(0., "front"), (180., "back"), (300., "front")] {
        stage.draw(angle, &[("angle", Double(angle))]);
        assert_eq!(stage.art_poses().into_iter().map(|row| row.0).collect::<Vec<_>>(), [side]);
        assert_eq!(stage.click([100., 100.]), [side]);
    }
    assert!(stage.hit([55., 100.]).is_none());
    assert!(stage.hit([80., 100.]).is_some());
}

#[test]
fn a_turn_passes_through_the_angles_between_in_both_directions() {
    let flat = [1., 0., 0., 1., 50., 80.];
    let narrow = [0.5, 0., 0., 1., 75., 80.];
    for target in ["0", "nil"] {
        let mut stage = turned_face("state on = false", &format!(r#".rotation3D(on ? 180 : {target}).backface(false).animation(1, curve: "linear")"#));
        pose_matches(stage.pose(0.).unwrap(), flat);
        stage.draw(1., &[("on", Bool(true))]);
        pose_matches(stage.pose(1. + 1. / 3.).unwrap(), narrow);
        for time in [1. + 2. / 3., 3.] {
            assert!(stage.pose(time).is_none());
        }
        stage.draw(4., &[("on", Bool(false))]);
        assert!(stage.pose(4. + 1. / 3.).is_none());
        pose_matches(stage.pose(4. + 2. / 3.).unwrap(), narrow);
        pose_matches(stage.pose(5.).unwrap(), flat);
    }
}

#[test]
fn a_matrix_comes_before_rotation_scale_and_offset_about_the_anchor() {
    let mut stage = face(".anchor(x: 0.25, y: 1).transform(matrix: [1, 0.5, -1, 2, 7, 3]).rotation(90).scale(x: 2, y: 3).offset(x: 5, y: -8)");
    let pose = stage.pose(0.).unwrap();
    point(apply(pose, [10., 20.]), [109., 123.]);
    point(apply(pose, [14., 18.]), [113., 141.]);
    point(stage.hit([113., 141.]).unwrap(), [14., 18.]);
}

#[test]
fn paint_hits_and_access_agree_with_the_four_corners() {
    let mut stage = face(".transform(matrix: m).anchor(x: 0.25, y: 0.75)");
    let mut seed = 1585_u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as f64 / 2147483648. - 1.
    };
    for i in 0..64 {
        let (a, b) = (if i % 2 == 0 { 1.1 } else { -1.1 } + next() / 3., next() / 2.);
        let (c, d, x, y) = (next() / 2., 1.1 + next() / 3., 30. * next(), 30. * next());
        let matrix = if i % 4 < 2 { vec![a, b, c, d, x, y] } else { vec![a, b, 0., 0., c, d, 0., 0., 0., 0., 1., 0., x, y, 0., 1.] };
        stage.slant(Some(&matrix));
        let pose = stage.pose(i.into()).unwrap();
        let expected = |u: f64, v: f64| [110. + x + a * (u - 10.) + c * (v - 15.), 105. + y + b * (u - 10.) + d * (v - 15.)];
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for (u, v) in [(0., 0.), (40., 0.), (40., 20.), (0., 20.)] {
            let corner = expected(u, v);
            point(apply(pose, [u, v]), corner);
            low = std::array::from_fn(|at| low[at].min(corner[at]));
            high = std::array::from_fn(|at| high[at].max(corner[at]));
            let inside = [if u == 0. { 1. } else { 39. }, if v == 0. { 1. } else { 19. }];
            point(stage.hit(expected(inside[0], inside[1])).unwrap(), inside);
            assert_eq!(stage.hit(expected(if u == 0. { -1. } else { 41. }, v)), None);
        }
        let [from, to] = stage.told("Face");
        point(from, low);
        point(to, high);
    }
}

#[test]
fn perspective_keeps_the_turn_and_the_corners() {
    let fold = [0.6, 0., 0., 0., 0.03, 0.4, 0.5, -0.002, 0., -0.8, 0.6, -0.001, 0., 0., 0., 1.];
    let sticker = [0.866, 0.5, 0., 0., -0.3, 0.52, 0.8, -0.005, 0.4, -0.7, 0.6, -0.003, 0., 0., 0., 1.];
    let door = [0.8, 0., 0.6, 0.003, 0., 1., 0., 0., -0.6, 0., 0.8, 0.004, 0., 0., 0., 1.];
    for m in [fold, sticker, door] {
        let mut stage = face(&format!(".transform(matrix: {m:?})"));
        let pose = stage.pose(0.).unwrap();
        let place = |x: f64, y: f64| {
            let k = 1. + x * m[3] + y * m[7];
            [120. + (x * m[0] + y * m[4]) / k, 100. + (x * m[1] + y * m[5]) / k]
        };
        let mut middle = [0.; 2];
        for (x, y) in [(-20., -10.), (20., -10.), (20., 10.), (-20., 10.)] {
            for (at, (shown, corner)) in apply(pose, [x + 20., y + 10.]).into_iter().zip(place(x, y)).enumerate() {
                within(shown, corner, 1.);
                middle[at] += corner / 4.;
            }
        }
        point(apply(pose, [20., 10.]), middle);
        point(stage.hit(place(-16., 6.)).unwrap(), [4., 16.]);
        assert_eq!(stage.hit([102., 100.]), None);
    }
}

#[test]
fn children_of_a_view_without_width_or_height_follow_its_perspective() {
    for size in ["width: 0, height: 20", "width: 40, height: 0"] {
        let mut stage = page(&format!(r#"ZStack {{ Media("ink").frame(width: 40, height: 20) }}.frame({size}).transform(matrix: [0, 1, 0, 0.002, -1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1])"#));
        let pose = stage.pose(0.).unwrap();
        point([pose.a, pose.b], [0., 1.]);
    }
}

#[test]
fn depth_is_kept_until_after_a_rotation_in_3d() {
    let mut stage = face(".transform(matrix: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 12, 1]).rotation3D(30, perspective: 0)");
    point(apply(stage.pose(0.).unwrap(), [20., 10.]), [126., 100.]);
}

#[test]
fn bad_counts_are_ignored_and_collapsed_layers_take_no_clicks() {
    let mut stage = face(".transform(matrix: m)");
    for matrix in [&[1., 0., 0., 1., 30.][..], &[1., 0., 0., 1., 30., 0., 0.], &[1.; 15]] {
        stage.slant(Some(matrix));
        point(stage.corner(0.), [100., 90.]);
    }
    let flat = [1., 1., 0., 0.01, 1., 1., 0., 0.02, 0., 0., 1., 0., 0., 0., 0., 1.];
    for matrix in [&[2., 1., 4., 2., 0., 0.][..], &[1., 0., 0., 0., 0., 0.], &[f64::NAN, 0., 0., 1., 0., 0.], &[1., 0., 0., 1., f64::INFINITY, 0.], &flat] {
        stage.slant(Some(matrix));
        assert_eq!(stage.pose(0.), None, "{matrix:?}");
        assert_eq!(stage.hit(CENTER), None, "{matrix:?}");
    }
    stage.slant(None);
    point(stage.corner(0.), [100., 90.]);
}

#[test]
fn the_matrix_of_a_scene_is_not_a_pose() {
    let mut stage = page("Scene3D(camera: .perspective) { Mesh(.box) }.frame(width: 40, height: 20).transform(matrix: [1, 0, 0, 1, 90, 0]).onTap {}");
    stage.draw(0., &[]);
    assert!(stage.hit(CENTER).is_some());
    assert_eq!(stage.hit([210., 100.]), None);
}

#[test]
fn a_child_can_move_outside_its_parent_until_the_parent_clips() {
    for clip in ["", ".clip()"] {
        let mut stage = page(&format!(r#"
            ZStack {{
                Rect().frame(width: 40, height: 20).transform(matrix: [1, 0, 0, 1, 30, 0]).onTap {{ emit("tap") }}
            }}.frame(width: 40, height: 20){clip}.transform(matrix: [1, 0, 0.5, 1, 10, 10])"#));
        stage.draw(0., &[]);
        assert!(stage.hit([145., 110.]).is_some());
        assert_eq!(stage.hit([170., 110.]).is_some(), clip.is_empty());
    }
}

#[test]
fn a_click_a_hover_a_drag_and_a_wheel_use_the_transformed_child() {
    let mut stage = page(r#"
        ZStack {
            Rect().frame(width: 40, height: 20)
                .onTap { emit("tap") }.onHover { emit("hover", hovering, x, y) }
                .onDrag { emit("drag", x, y, ended) }.onScroll { emit("wheel", x, y) }
        }.frame(width: 40, height: 20).transform(matrix: [1, 0, 0.5, 1, 60, 0])"#);
    stage.draw(0., &[]);
    let (p, q) = ([168., 96.], [190., 100.]);
    assert_eq!(stage.hover(p), ["hover true 10 6"]);
    assert_eq!(stage.click(p), ["tap"]);
    assert_eq!(stage.wheel(p, 0., 3.), ["wheel 10 6"]);
    stage.page(|live| (live.surface.renders_frames, live.display_link) = (false, true));
    stage.pointer(0, p, &[Int(1)]);
    assert_eq!(stage.pointer(6, q, &[Double(3.)]), ["drag 10 6 false"]);
    assert_eq!(stage.pointer(1, q, &[Null, Bool(true)]), ["drag 10 6 true"]);
    assert_eq!(stage.hit(CENTER), None);
}

#[test]
fn a_scrolled_child_keeps_its_local_hit_and_access_frame() {
    let mut stage = page(r#"
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40)
                Rect().frame(width: 40, height: 20).onTap { emit("tap") }.accessibilityLabel("Row")
                Rect().frame(width: 40, height: 120)
            }
        }.frame(width: 40, height: 60).transform(matrix: [1, 0, 0.5, 1, 60, 0])"#);
    stage.draw(0., &[]);
    stage.wheel([180., 100.], 0., -20.);
    stage.draw(1., &[]);
    point(stage.hit([180., 100.]).unwrap(), [20., 10.]);
    let [from, to] = stage.told("Row");
    point(from, [155., 90.]);
    point(to, [205., 110.]);
}

#[test]
fn a_reversed_face_is_different_from_a_mirror() {
    let mut stage = face(".transform(matrix: m).backface(false)");
    stage.slant(Some(&[-1., 0., 0., 1., 0., 0.]));
    point(stage.corner(0.), [140., 90.]);
    stage.slant(Some(&[-1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., 0., 0., 0., 0., 1.]));
    assert_eq!(stage.pose(0.), None);
    assert_eq!(stage.hit(CENTER), None);
}

#[test]
fn matrix_keyframes_play_alone_and_return_to_the_model() {
    let mut stage = face(r#"
        .keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0.5, 1, 40, 0], [1, 0, 0, 1, 0, 10]],
                   times: [0, 0.25, 1], duration: 2, curve: "easeIn", matrixCurve: "linear")"#);
    stage.draw(0., &[]);
    for (time, place) in [(0.5, [135., 90.]), (1.25, [117.5, 95.]), (3., [100., 90.])] {
        point(stage.corner(time), place);
    }
}

#[test]
fn an_animation_can_remove_and_retarget_a_matrix() {
    let mut stage = face(r#".transform(matrix: m).animation(1, curve: "linear")"#);
    stage.draw(0., &[]);
    stage.slant(Some(&[1., 0., 1., 1., 60., 0.]));
    for time in [1., 1.1, 1.2, 1.4] {
        stage.draw(time, &[]);
    }
    point(stage.corner(1.5), [125., 90.]);
    stage.time = 0.;
    stage.slant(None);
    stage.draw(1.5, &[]);
    point(stage.corner(2.), [112.5, 90.]);
    point(stage.corner(3.), [100., 90.]);
}

#[test]
fn an_animated_update_mixes_the_matrix() {
    let mut stage = wide(r#"
        state m = [1, 0, 0, 1, 0, 0]
        on turn() { withAnimation(1) { m = [1, 0, 1, 1, 60, 0] } }
        ZStack { ZStack { Media("ink").frame(width: 40, height: 20) }.frame(width: 40, height: 20).transform(matrix: m).onTap {} }.frame(width: 240, height: 200)"#);
    stage.draw(0., &[]);
    stage.call("turn", 1.);
    point(stage.corner(1.), [100., 90.]);
    point(stage.hit([180., 100.]).unwrap(), [20., 10.]);
    let half = stage.corner(1.5)[0];
    assert!(half > 105. && half < 145.);
    within(half, 100. + 50. * eased(0.5), 1e-6);
    point(stage.corner(3.), [150., 90.]);
}

#[test]
fn a_moving_view_follows_its_matrix() {
    let slanted = "[1, 0, 1, 1, 60, 0]";
    let keyframes = format!(r#".keyframes(matrix: [[1, 0, 0, 1, 0, 0], {slanted}], duration: 4, curve: "linear")"#);
    let ways: [(&str, Option<fn(f64) -> f64>, f64); 3] = [
        (r#".transform(matrix: m).animation(1, curve: "linear")"#, Some(|time| time - 1.25), 1.),
        (".transform(matrix: m)", None, 1.),
        (&keyframes, Some(|time| time / 4.), 0.),
    ];
    for (look, slant, last) in ways {
        let mut stage = wide(&format!(r#"
            state gap = 0
            state m = [1, 0, 0, 1, 0, 0]
            on slide() {{ withAnimation(2) {{ gap = 100 - gap }} }}
            on turn() {{ withAnimation(1) {{ m = {slanted} }} }}
            HStack(spacing: 0) {{
                Rect().frame(width: gap, height: 20)
                ZStack {{ Media("ink").frame(width: 40, height: 20) }}.frame(width: 40, height: 20){look}
            }}.frame(width: 240, height: 200)"#));
        let shown = |stage: &mut Stage, time| {
            let pose = stage.pose(time).unwrap();
            (pose.c, apply(pose, [20., 10.])[0] - 60. * pose.c)
        };
        shown(&mut stage, 0.);
        stage.call("slide", 1.);
        for time in [1., 1.1, 1.2] {
            shown(&mut stage, time);
        }
        stage.call("turn", 1.25);
        let mut before = shown(&mut stage, 1.25);
        for time in [1.4, 1.6, 1.8] {
            let next = shown(&mut stage, time);
            assert!(next.1 > before.1 && next.0 > before.0, "{look} {time}");
            if let Some(slant) = slant {
                within(next.0, slant(time), 1e-7);
            }
            before = next;
        }
        shown(&mut stage, 5.);
        stage.call("slide", 5.);
        before = shown(&mut stage, 5.);
        for time in [5.2, 5.4, 5.6] {
            let next = shown(&mut stage, time);
            assert!(next.1 < before.1, "{look} {time}");
            within(next.0, last, 1e-7);
            before = next;
        }
    }
}

#[test]
fn a_keyframe_matrix_comes_before_the_model_and_matching_offsets_come_last() {
    let mut stage = face(r#"
        .transform(matrix: [2, 0, 0, 1, 5, 0]).offset(x: 7)
        .keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 20, 0]], x: [0, 6], y: [0, 8], duration: 1, curve: "linear")"#);
    stage.draw(0., &[]);
    point(stage.corner(0.5), [115., 94.]);
    point(stage.corner(2.), [92., 90.]);
    let mut other = face(r#".keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 40, 0]], x: [0, 60, 0], duration: 1, curve: "linear")"#);
    other.draw(0., &[]);
    point(other.corner(0.5), [180., 90.]);
}

#[test]
fn a_curve_that_overshoots_stays_between_its_two_matrices() {
    let mut stage = face(r#".keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 40, 0], [1, 0, 0, 1, 40, 60]], curves: [[0.3, 2, 0.7, 2], "linear"], duration: 2)"#);
    stage.draw(0., &[]);
    let place = stage.corner(0.6);
    assert!(place[0] > 141.);
    assert_eq!(place[1], 90.);
}

#[test]
fn a_pointer_tilt_is_the_same_under_an_identity_matrix() {
    let tilt = ".pointerTransform(pitch: 10, yaw: 30, perspective: 200, raw: true)";
    let [(pose, stretched), (same, projected)] = ["", ".transform(matrix: [1, 0, 0, 1, 0, 0])"].map(|matrix| pointed(&format!("{tilt}{matrix}")).last().unwrap());
    assert!(pose.a < 0.99 && stretched && projected);
    for corner in [[0., 0.], [40., 20.]] {
        point(apply(same, corner), apply(pose, corner));
    }
}

#[test]
fn a_press_shrinks_the_view_before_its_matrix() {
    let mut stage = face(".pressScale(0.5).transform(matrix: [2, 0, 0.5, 1, 30, 0])");
    point(stage.corner(0.), [105., 90.]);
    stage.press([150., 100.]);
    stage.draw(0., &[]);
    point(stage.corner(1.), [127.5, 95.]);
}

#[test]
fn a_swiped_row_moves_along_its_matrix() {
    let mut stage = page(r#"
        ZStack { Media("ink").frame(width: 100, height: 40) }.frame(width: 100, height: 40).id("row")
            .reveal(leading: [["id": "read", "title": "Read"]]) { }.transform(matrix: [1, 0.5, 0, 1, 0, 0])"#);
    point(stage.corner(0.), [70., 55.]);
    for step in 1..=10 {
        stage.time = f64::from(step) * 0.05;
        stage.wheel([120., 100.], 5., 0.);
    }
    let place = apply(stage.pose(0.5).unwrap(), [90., 30.]);
    assert!(place[0] > 180.);
    within(place[1], 50. + place[0] / 2., 1e-7);
    let row = stage.instance("row");
    let hits = stage.page(|live| live.page.hits_at(Point { x: place[0], y: place[1] }).unwrap());
    let hit = hits.iter().find(|hit| hit.instance == row).unwrap();
    point([hit.point.x, hit.point.y], [90., 30.]);
}

#[test]
fn the_pointer_moves_a_view_before_its_matrix_and_leaves_the_clicks() {
    let mut stage = pointed(".pointerTransform(parallaxX: 40, raw: true).transform(matrix: [2, 0, 0, 1, 0, 0])");
    let (pose, simple) = stage.last().unwrap();
    point(apply(pose, [0., 0.]), [120., 90.]);
    assert!(simple);
    point(stage.hit([100., 100.]).unwrap(), [10., 10.]);
    assert_eq!(stage.hit([180., 100.]), None);
}
