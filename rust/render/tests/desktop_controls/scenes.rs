use crate::{
    desktop_input::{Host, Screen, at},
    hover::move_asks,
    pointer::surface,
};
use loom_raster_3d::math::transform;
use loom_render::scene_pictures::ScenePictures;
use loom_runtime::{controls::batch::{Change, Input as Touch}, host::{Kind, NamedBinding}, model::{Frame, Trust}, session::{Event, Input}};
use loom_scene_3d::Camera;

struct Scene {
    screen: Screen,
    pictures: ScenePictures,
}

impl Scene {
    fn open(source: &str) -> Self {
        Self::sized(source, 400., 300.)
    }

    fn sized(source: &str, width: f64, height: f64) -> Self {
        let actions = ["g3d.force", "g3d.push", "g3d.navigate", "g3d.cameraShake", "g3d.sculpt"];
        let bindings = actions.map(|name| NamedBinding {
            name, kind: Kind::Action, access: Trust::App, min_arguments: 0, max_arguments: 8, replies: &[],
        });
        let mut scene = Self {
            screen: Screen::with_bindings(source, surface(width, height), &bindings),
            pictures: ScenePictures::default(),
        };
        scene.screen.frame();
        scene.show();
        scene
    }

    fn show(&mut self) {
        self.screen.frame();
        let shown = self.screen.page.snapshot().unwrap();
        self.pictures.prepare_frame(&shown, 1., true).unwrap();
    }

    fn tell(&mut self, phase: u32, [x, y]: [f64; 2]) {
        for (event, id, place) in self.screen.page.scene_input(phase, at(x, y)).unwrap() {
            if event.is_empty() {
                continue;
            }
            let [x, y, z, _] = place.map(Input::Double);
            let event = Event::Handler(event, &[Input::Text(&id), x, y, z]);
            self.screen
                .page
                .step(&[event], &[], self.screen.surface, &mut Host)
                .unwrap();
            self.screen.hear();
        }
        self.show();
    }

    fn hover(&mut self, place: [f64; 2]) {
        self.tell(3, place);
    }

    fn down(&mut self, [x, y]: [f64; 2]) {
        self.tell(0, [x, y]);
        self.screen.down(x, y);
        self.show();
    }

    fn drag(&mut self, [x, y]: [f64; 2]) {
        self.tell(1, [x, y]);
        self.screen.drag_to(x, y);
        self.show();
    }

    fn up(&mut self, [x, y]: [f64; 2]) {
        self.tell(2, [x, y]);
        self.screen.up(x, y);
        self.show();
    }

    fn click(&mut self, place: [f64; 2]) {
        self.down(place);
        self.up(place);
    }

    fn set(&mut self, name: &str, value: Input<'_>) {
        self.screen.set(name, value);
        self.show();
    }

    fn state(&self, name: &str) -> String {
        let session = self.screen.page.session();
        session.values().text(self.screen.value(name)).unwrap()
    }

    fn states<const N: usize>(&self, names: [&str; N]) -> [String; N] {
        names.map(|name| self.state(name))
    }
}

fn seen_from_above(x: f32, z: f32) -> [f64; 2] {
    let camera = Camera {
        position: [0., 10., 0.01],
        target: [0.; 3],
        ortho_size: Some(8.),
        ..Camera::default()
    };
    let clip = transform(camera.project([400., 300.]).matrix, [x, 0.5, z, 1.]);
    let [x, y] = [clip[0] / clip[3], clip[1] / clip[3]].map(f64::from);
    [(x + 1.) / 2. * 400., (1. - y) / 2. * 300.]
}

#[test]
fn a_control_above_a_scene_takes_the_click_and_a_label_lets_it_through() {
    let mut scene = Scene::open(
        r#"
state taps = 0
state presses = 0
state hudTaps = 0
on tap3d(id, x, y, z) { taps += 1 }
ZStack(alignment: .topLeading) {
    Scene3D(camera: .perspective(fov: 40, position: [0, 6, 8], target: [0, 0, 0]), shadows: false) {
        Mesh(.plane).size([20, 1, 20])
    }.frame(width: 400, height: 300)
    Button("Hit") { presses += 1 }.frame(width: 80, height: 40).offset(x: 20, y: 20)
    Text("HUD").frame(width: 80, height: 30).onTap { hudTaps += 1 }.offset(x: 300, y: 250)
    Text("label").frame(width: 80, height: 30).offset(x: 200, y: 20)
}.frame(width: 400, height: 300)
"#,
    );
    for (place, counts) in [
        ([60., 40.], ["1", "0", "0"]),
        ([340., 265.], ["1", "1", "0"]),
        ([240., 35.], ["1", "1", "1"]),
        ([200., 160.], ["1", "1", "2"]),
    ] {
        scene.click(place);
        assert_eq!(
            scene.states(["presses", "hudTaps", "taps"]),
            counts,
            "{place:?}"
        );
    }
}

#[test]
fn a_scene_is_tapped_on_the_release_and_never_by_a_drag() {
    let mut scene = Scene::open(
        r#"
state taps = 0
state drags = 0
state ends = 0
on tap3d(id, x, y, z) { taps += 1 }
Scene3D(camera: .perspective(fov: 40, position: [0, 6, 8], target: [0, 0, 0]), shadows: false) {
    Mesh(.plane).size([20, 1, 20]).id("ground")
}.onDrag { drags += 1
    if ended { ends += 1 } }.frame(width: 400, height: 300)
"#,
    );
    let place = [200., 180.];
    scene.down(place);
    assert_eq!(scene.state("taps"), "0");
    scene.drag([202., 181.]);
    scene.up([202., 181.]);
    assert_eq!(scene.states(["taps", "drags"]), ["1", "0"]);
    scene.down(place);
    scene.drag([230., 180.]);
    scene.drag([260., 190.]);
    scene.up([260., 190.]);
    assert_eq!(scene.states(["taps", "ends"]), ["1", "1"]);
    let drags: i64 = scene.state("drags").parse().unwrap();
    assert!(drags >= 2, "{drags}");
    scene.down(place);
    scene.drag([220., 180.]);
    scene.drag(place);
    scene.up(place);
    assert_eq!(scene.state("taps"), "1");
    scene.click(place);
    assert_eq!(scene.state("taps"), "2");
}

#[test]
fn the_hover_catches_up_after_a_drag_and_waits_while_the_page_pauses_it() {
    let mut scene = Scene::open(
        r#"
state seen = ""
state camX = 0.0
state paused = false
on hover3d(id, x, y, z) { seen = seen + "[" + id + "]" }
Scene3D(camera: .ortho(size: 8, position: [camX, 10, 0.01], target: [camX, 0, 0]), shadows: false) {
    Mesh(.plane).size([60, 1, 60]).hoverable(false)
    Mesh(.box).size([2, 1, 2]).position([-2, 0.5, 0]).id("a")
    Mesh(.box).size([2, 1, 2]).position([2, 0.5, 0]).id("b")
}.hoverPaused(paused).onDrag { camX = 0 - dx / 50 }.frame(width: 400, height: 300)
"#,
    );
    let [x, y] = seen_from_above(-2., 0.);
    scene.hover([x, y]);
    assert_eq!(scene.state("seen"), "[a]");
    scene.down([x, y]);
    for step in 1..=8 {
        scene.drag([x - f64::from(step) * 25., y]);
    }
    assert_ne!(scene.state("camX"), "0");
    assert_eq!(scene.state("seen"), "[a]");
    scene.up([x - 200., y]);
    assert_eq!(scene.state("seen"), "[a][b]");
    scene.set("paused", Input::Bool(true));
    scene.set("camX", Input::Double(0.));
    for _ in 0..5 {
        scene.hover([x, y]);
    }
    assert_eq!(scene.state("seen"), "[a][b]");
    scene.set("paused", Input::Bool(false));
    scene.screen.frame_at(1.);
    assert_eq!(scene.state("seen"), "[a][b][a]");
}

#[test]
fn the_hover_is_told_only_when_the_node_changes() {
    let mut scene = Scene::open(
        r#"
state seen = ""
on hover3d(id, x, y, z) { seen = seen + "[" + id + "]" }
ZStack(alignment: .topLeading) {
    Scene3D(camera: .ortho(size: 8, position: [0, 10, 0.01], target: [0, 0, 0]), shadows: false) {
        Mesh(.plane).size([20, 1, 20]).hoverable(false)
        Mesh(.box).size([2, 1, 2]).position([-2, 0.5, 0]).id("a")
        Mesh(.box).size([2, 1, 2]).position([2, 0.5, 0]).id("b")
        Group { Mesh(.box).size([1, 1, 1]).position([0, 0.5, 3]).id("ghost") }.hoverable(false)
    }.frame(width: 400, height: 300)
    Button("Menu") { }.frame(width: 120, height: 60).offset(x: 10, y: 230)
}.frame(width: 400, height: 300)
"#,
    );
    let (a, b) = (seen_from_above(-2., 0.), seen_from_above(2., 0.));
    let [x, y] = a;
    for (place, seen) in [
        (a, "[a]"),
        ([x + 3., y + 2.], "[a]"),
        ([x - 2., y + 1.], "[a]"),
        (b, "[a][b]"),
        (seen_from_above(-6., -3.), "[a][b][]"),
        (seen_from_above(0., 3.), "[a][b][]"),
        (a, "[a][b][][a]"),
        ([70., 260.], "[a][b][][a][]"),
        (a, "[a][b][][a][][a]"),
        ([-1e9; 2], "[a][b][][a][][a][]"),
    ] {
        scene.hover(place);
        assert_eq!(scene.state("seen"), seen, "{place:?}");
    }
}

#[test]
fn the_scene_under_the_pointer_handles_the_tap_and_leaves_before_the_next_enter() {
    let mut scene = Scene::open(
        r#"
state seen = ""
state taps = ""
on hover3d(id, x, y, z) { seen = seen + "[" + id + "]" }
on tap3d(id, x, y, z) { taps = taps + id }
HStack(spacing: 0) {
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
        Mesh(.box).size(2).id("left")
    }.frame(width: 200, height: 300)
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
        Mesh(.box).size(2).id("right")
    }.frame(width: 200, height: 300)
}
"#,
    );
    let left = [100., 150.];
    let right = [300., 150.];
    scene.hover(right);
    scene.down(right);
    scene.hover(left);
    assert_eq!(scene.state("seen"), "[right]");
    scene.up(right);
    assert_eq!(scene.state("taps"), "right");
    scene.hover(left);
    scene.click(left);
    assert_eq!(
        scene.states(["seen", "taps"]),
        ["[right][][left]", "rightleft"]
    );
}

#[test]
fn a_draggable_body_owns_the_drag_even_without_a_tap_handler() {
    let mut scene = Scene::open(
        r#"
state drags = 0
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), gravity: [0, 0, 0]) {
    Mesh(.box).size(1).body3d(.dynamic, drag: true).id("cube")
}.onDrag { drags += 1 }.frame(width: 400, height: 300)
"#,
    );
    scene.down([200., 150.]);
    assert!(scene.screen.page.holds_scene());
    scene.drag([230., 150.]);
    scene.up([240., 150.]);
    assert!(!scene.screen.page.holds_scene());
    assert_eq!(scene.state("drags"), "0");
    scene.down([20., 20.]);
    assert!(!scene.screen.page.holds_scene());
    scene.drag([70., 30.]);
    scene.up([80., 30.]);
    assert_ne!(scene.state("drags"), "0");
}

#[test]
fn fields_pickers_and_physics_above_a_scene_keep_the_press() {
    for element in [
        r#"TextField("Name", text: $name)"#,
        r##"ColorPicker(color: "#2481cc")"##,
        "Physics { Circle().frame(width: 20, height: 20).body(.dynamic) }",
    ] {
        let mut scene = Scene::open(&format!(
            r#"
state name = ""
state taps = 0
on tap3d(id, x, y, z) {{ taps += 1 }}
ZStack {{
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {{
        Mesh(.box).size(4).id("cube")
    }}.frame(width: 400, height: 300)
    {element}.frame(width: 160, height: 80)
}}
"#
        ));
        scene.down([200., 150.]);
        assert!(!scene.screen.page.holds_scene(), "{element}");
        scene.up([200., 150.]);
        assert_eq!(scene.state("taps"), "0", "{element}");
        scene.click([200., 90.]);
        assert_eq!(scene.state("taps"), "1", "{element}");
    }
}

#[test]
fn only_interactive_content_in_a_hittable_panel_keeps_the_press() {
    for (action, modifier, expected) in [
        ("", "", ["behind", "0", "behind"]),
        (".onTap { clicks += 1 }", "", ["", "1", ""]),
        (
            ".onTap { clicks += 1 }",
            ".hoverable(false)",
            ["behind", "0", "behind"],
        ),
    ] {
        let mut scene = Scene::open(&format!(
            r#"
state taps = ""
state seen = ""
state clicks = 0
on tap3d(id, x, y, z) {{ taps = taps + id }}
on hover3d(id, x, y, z) {{ seen = seen + id }}
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {{
    Mesh(.box).size(3).position([0, 0, -2]).id("behind")
    Panel3D(.texture, width: 2) {{
        Rect().frame(width: 60, height: 60){action}
    }}.frame(width: 100, height: 100){modifier}.id("panel")
}}.frame(width: 400, height: 300)
"#
        ));
        scene.hover([200., 150.]);
        scene.click([200., 150.]);
        assert_eq!(
            scene.states(["taps", "clicks", "seen"]),
            expected,
            "{action} {modifier}"
        );
    }
}

fn panel_scene(source: &str) -> Scene {
    panel_scene_sized(source, 400., 300.)
}

fn panel_scene_sized(source: &str, width: f64, height: f64) -> Scene {
    let mut scene = Scene {
        screen: Screen::open(source, surface(width, height)),
        pictures: ScenePictures::default(),
    };
    scene.screen.frame();
    scene
}

#[test]
fn a_press_after_a_tick_reaches_the_back_panel_only_through_clear_pixels() {
    for (open, close) in [("", ""), ("Group {", "}")] {
        let mut scene = panel_scene(&format!(
            r#"
state clicks = 0
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {{
    {open}
    Panel3D(.texture, width: 2) {{
        Rect()
    }}.frame(width: 100, height: 100).position([0, 0, 1]).id("cover")
    {close}
    Panel3D(.texture, width: 2) {{
        Button("Back") {{ clicks += 1 }}.frame(width: 100, height: 100)
    }}.frame(width: 100, height: 100)
}}.frame(width: 400, height: 300)
"#
        ));
        let cover = scene.screen.page.named_instance("cover").unwrap() as usize;
        let shown = scene.screen.page.snapshot().unwrap();
        let mut pixels = vec![255; 100 * 100 * 4];
        for row in pixels.chunks_exact_mut(400) {
            row[..200].fill(0);
        }
        let mask = loom_raster_3d::Texture::new(100, 100, pixels).unwrap();
        let button = loom_raster_3d::Texture::new(100, 100, vec![255; 40000]).unwrap();
        scene
            .pictures
            .prepare_panels(&shown, 1., true, |id, _| {
                Ok(Some(if id == cover {
                    mask.clone()
                } else {
                    button.clone()
                }))
            })
            .unwrap();
        scene.screen.frame_at(0.1);
        scene.screen.click(240., 150.);
        assert_eq!(scene.state("clicks"), "0", "{open}");
        scene.screen.click(160., 150.);
        assert_eq!(scene.state("clicks"), "1", "{open}");
    }
}

#[test]
fn the_button_takes_the_press_only_where_it_is_in_front() {
    let mut results = Vec::new();
    for (cover, button) in [("0, 0, 0", "0.8, 0, 0.01"), ("0.8, 0, 0.01", "0, 0, 0")] {
        let mut scene = panel_scene(&format!(
            r#"
state clicks = 0
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {{
    Panel3D(.texture, width: 2) {{
        Rect()
    }}.frame(width: 100, height: 100).position([{cover}]).id("cover").material(.unlit)
    Panel3D(.texture, width: 2) {{
        Button("Press") {{ clicks += 1 }}.frame(width: 100, height: 100)
    }}.frame(width: 100, height: 100).position([{button}]).material(.unlit)
}}.frame(width: 400, height: 300)
"#
        ));
        let cover = scene.screen.page.named_instance("cover").unwrap() as usize;
        let shown = scene.screen.page.snapshot().unwrap();
        scene
            .pictures
            .prepare_panels(&shown, 1., true, |id, _| {
                let rgba = if id == cover {
                    [255; 4]
                } else {
                    [0, 255, 0, 255]
                };
                Ok(Some(
                    loom_raster_3d::Texture::new(100, 100, rgba.repeat(10000)).unwrap(),
                ))
            })
            .unwrap();
        let image = &scene.pictures.images()[0];
        let pixel = 4 * (150 * image.width + 240);
        let color = image.pixels[pixel..pixel + 4].to_vec();
        scene.screen.frame_at(0.1);
        scene.screen.click(240., 150.);
        results.push((color, scene.state("clicks")));
    }
    assert_eq!(
        results,
        [
            (vec![0, 255, 0, 255], "1".into()),
            (vec![255; 4], "0".into())
        ]
    );
}

#[test]
fn the_first_scene_in_the_current_tree_owns_the_panel() {
    let view = |name| {
        format!(
            r#"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), background: .clear) {{
    Panel3D(.texture, width: 2) {{ Rect() }}.frame(width: 100, height: 100).id("{name}")
}}.frame(width: 400, height: 150)
"#
        )
    };
    let mut scene = panel_scene(&format!(
        "state show = false\nVStack(spacing: 0) {{ if show {{ {} }} {} }}",
        view("top"),
        view("bottom")
    ));
    for show in [false, true, false] {
        scene.screen.set("show", Input::Bool(show));
        scene.screen.frame();
        let owner = if show { "top" } else { "bottom" };
        let expected = scene.screen.page.named_instance(owner).unwrap() as usize;
        let shown = scene.screen.page.snapshot().unwrap();
        let mut calls = Vec::new();
        scene
            .pictures
            .prepare_panels(&shown, 1., true, |id, _| {
                calls.push(id);
                Ok(Some(
                    loom_raster_3d::Texture::new(100, 100, vec![255; 40000]).unwrap(),
                ))
            })
            .unwrap();
        let alpha: Vec<_> = scene
            .pictures
            .images()
            .iter()
            .map(|i| i.pixels[4 * (i.height / 2 * i.width + i.width / 2) + 3])
            .collect();
        assert_eq!(calls, [expected]);
        assert_eq!(alpha, if show { vec![255, 0] } else { vec![255] });
    }
}

#[test]
fn hover_follows_a_moving_camera_without_another_pointer_event() {
    let mut scene = Scene::open(
        r#"
state seen = ""
state shift = 0
on hover3d(id, x, y, z) { seen = seen + "[" + id + "]" }
Scene3D(camera: .ortho(size: 4, position: [shift, 0, 10], target: [shift, 0, 0])) {
    Mesh(.box).size(1).id("a")
    Mesh(.box).size(1).position([2, 0, 0]).id("b")
}.frame(width: 400, height: 300)
"#,
    );
    scene.hover([200., 150.]);
    assert_eq!(scene.state("seen"), "[a]");
    scene.set("shift", Input::Int(2));
    scene.screen.frame_at(0.1);
    scene.screen.frame_at(0.2);
    assert_eq!(scene.state("seen"), "[a][b]");
}

#[test]
fn an_empty_corner_of_the_top_scene_does_not_pick_the_scene_behind_it() {
    let mut scene = Scene::open(
        r#"
state taps = ""
state seen = ""
on tap3d(id, x, y, z) { taps = taps + "[" + id + "]" }
on hover3d(id, x, y, z) { seen = seen + "[" + id + "]" }
ZStack(alignment: .topLeading) {
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
        Mesh(.box).size([7, 5, 1]).id("barn")
    }.frame(width: 400, height: 300)
    Scene3D(camera: .ortho(size: 2, position: [0, 0, 5])) {
        Mesh(.box).size(1).id("tool")
    }.frame(width: 120, height: 120).offset(x: 260, y: 160)
}.frame(width: 400, height: 300)
"#,
    );
    scene.click([320., 220.]);
    assert_eq!(scene.state("taps"), "[tool]");
    scene.click([200., 150.]);
    scene.click([266., 166.]);
    assert_eq!(scene.state("taps"), "[tool][barn]");
    scene.hover([320., 220.]);
    scene.hover([200., 150.]);
    scene.hover([320., 220.]);
    assert_eq!(scene.state("seen"), "[tool][][barn][][tool]");
}

#[test]
fn pointer_changes_carry_the_panel_transform_once() {
    use loom_runtime::controls::{
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
        wheel::Phase,
    };
    let mut scene = panel_scene(
        r#"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
    Panel3D(.texture, width: 2) {
        Button("Press") { }.frame(width: 60, height: 60)
    }.frame(width: 100, height: 100).position([0.4, 0, 0]).id("card")
}.frame(width: 400, height: 300)
"#,
    );
    let screen = &mut scene.screen;
    let card = screen.page.named_instance("card").unwrap() as usize;
    let shown = screen.page.snapshot().unwrap();
    let expected = shown.session.instances()[card].identity.0;
    scene
        .pictures
        .prepare_panels(&shown, 1., true, |_, _| {
            Ok(Some(
                loom_raster_3d::Texture::new(100, 100, vec![255; 40000]).unwrap(),
            ))
        })
        .unwrap();
    let point = at(230., 150.);
    for event in [
        Touch::Hover {
            point,
            leave_local: None,
            content_changed: false,
        },
        Touch::ClickPress { point, clicks: 1 },
        Touch::MovePress {
            point,
            threshold: 3.,
        },
        Touch::Release {
            point,
            window_local: None,
            cancelled: false,
        },
        Touch::Wheel {
            point,
            dx: 0.,
            dy: 1.,
            phase: Phase::None,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: false,
        },
        Touch::Hover {
            point: at(1., 1.),
            leave_local: None,
            content_changed: false,
        },
    ] {
        let (_, changes) = screen
            .page
            .step_inputs(
                &[],
                &[TimedInput { time: 0., event }],
                screen.surface,
                &mut Host,
                |_, _, _| Tap::default(),
            )
            .unwrap();
        let mut places = changes.iter().filter_map(|change| match change {
            Change::PanelPlacement {
                identity,
                transform,
            } => Some((*identity, *transform)),
            _ => None,
        });
        if !matches!(event, Touch::Hover { point: p, .. } if p != point) {
            let (id, matrix) = places
                .next()
                .unwrap_or_else(|| panic!("{event:?} {changes:?}"));
            assert_eq!(id, expected);
            for (value, want) in matrix.into_iter().zip([1.5, 0., 0., 1.5, 180., 100.]) {
                assert!((value - want).abs() < 1e-4, "{event:?} {matrix:?}");
            }
        }
        assert!(places.next().is_none(), "{event:?}");
    }
}

#[test]
fn the_first_wheel_hit_finds_the_front_panel() {
    let source = r#"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
    Panel3D(.texture, width: 2) {
        ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id("front")
    }.frame(width: 100, height: 100).position([0, 0, 1])
    Panel3D(.texture, width: 2) {
        ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id("back")
    }.frame(width: 100, height: 100).position([0, 0, 0])
}.frame(width: 100, height: 100)
"#;
    let results = [(100., 100.), (400., 300.)].map(|(width, height)| {
        let mut screen = Screen::open(source, surface(width, height));
        screen.frame();
        let mut pictures = ScenePictures::default();
        pictures
            .prepare_frame(&screen.page.snapshot().unwrap(), 1., true)
            .unwrap();
        let center = at(width / 2., height / 2.);
        let hit = screen
            .page
            .wheel_hit(Some(center), false, true, None)
            .unwrap();
        (hit, screen.page.named_instance("front").unwrap())
    });
    assert_eq!(results.map(|(hit, _)| hit), results.map(|(_, id)| Some(id)));
}

fn framed_panels(source: &str) -> Scene {
    let mut scene = Scene {
        screen: Screen::open(source, surface(200., 200.)),
        pictures: ScenePictures::default(),
    };
    scene.show();
    scene
}

#[test]
fn the_first_frame_and_tab_position_a_panel_before_any_hit() {
    let mut scene = framed_panels(
        r#"
state x = 0.6
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
    Panel3D(.texture, width: 2) {
        Button("Focus") { }.frame(width: 40, height: 40).id("focus")
    }.frame(width: 100, height: 100).position([x, 0, 0])
}.frame(width: 200, height: 200)
"#,
    );
    let page = &mut scene.screen.page;
    let first = page.panel_placements(&mut vec![]).unwrap();
    let &[(id, matrix)] = first.as_slice() else {
        panic!("{first:?}");
    };
    assert!((matrix[4] + 50. - 130.).abs() < 1e-5);
    assert!((matrix[5] + 50. - 100.).abs() < 1e-5);
    assert_eq!(
        page.tab_stop(None, true).unwrap(),
        page.named_instance("focus")
    );
    scene.show();
    assert!(
        scene
            .screen
            .page
            .panel_placements(&mut vec![])
            .unwrap()
            .is_empty()
    );
    scene.set("x", Input::Double(-0.6));
    let moved = scene.screen.page.panel_placements(&mut vec![]).unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].0, id);
    assert!((moved[0].1[4] + 50. - 70.).abs() < 1e-5);
}

#[test]
fn moving_another_panel_preserves_the_hover_and_wheel_projections() {
    use loom_runtime::controls::{
        actions::Tap,
        batch::{Change, Input as Touch, TimedInput},
    };
    let mut scene = framed_panels(
        r#"
state x = -2.0
Scene3D(camera: .perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])) {
    Panel3D(.texture, width: 2) {
        Button("Focus") { }.frame(width: 40, height: 40).id("focus")
    }.frame(width: 100, height: 100).rotation([0, 30, 0]).id("card")
    Panel3D(.texture, width: 0.5) {
        Rect()
    }.frame(width: 50, height: 50).position([x, 0, 0])
}.frame(width: 200, height: 200)
"#,
    );
    let page = &mut scene.screen.page;
    let first = page.panel_placements(&mut vec![]).unwrap();
    assert_eq!(first.len(), 2);
    let card = page.named_instance("card").unwrap() as usize;
    let id = page.session().instances()[card].identity.0;
    let focus = page.named_instance("focus").unwrap();
    let point = at(112., 112.);
    let local = page
        .hits_at(point)
        .unwrap()
        .into_iter()
        .find(|hit| hit.instance == focus)
        .unwrap()
        .point;
    let event = Touch::Hover {
        point,
        leave_local: None,
        content_changed: false,
    };
    let (_, changes) = page
        .step_inputs(
            &[],
            &[TimedInput { time: 0., event }],
            scene.screen.surface,
            &mut Host,
            |_, _, _| Tap::default(),
        )
        .unwrap();
    let hover = changes
        .iter()
        .find_map(|change| match change {
            Change::PanelPlacement {
                identity,
                transform,
            } if *identity == id => Some(*transform),
            _ => None,
        })
        .unwrap();
    let [a, b, c, d, tx, ty] = hover;
    let (x, y) = (local.x - 20., local.y - 20.);
    assert!((50. + a * x + c * y + tx - point.x).abs() < 1e-4);
    assert!((50. + b * x + d * y + ty - point.y).abs() < 1e-4);
    scene.show();
    assert!(
        scene
            .screen
            .page
            .panel_placements(&mut vec![])
            .unwrap()
            .is_empty()
    );
    scene.set("x", Input::Double(-1.6));
    let changed = scene.screen.page.panel_placements(&mut vec![]).unwrap();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_ne!(changed[0].0, id);
    let mut wheel = vec![(id, hover)];
    scene.set("x", Input::Double(-2.));
    let updates = scene.screen.page.panel_placements(&mut wheel).unwrap();
    assert!(wheel.is_empty());
    assert_eq!(
        updates,
        [(id, hover), *first.iter().find(|p| p.0 != id).unwrap()]
    );
    scene.set("x", Input::Double(-1.6));
    let other = changed[0].0;
    let mut wheel = vec![(other, hover)];
    let updates = scene.screen.page.panel_placements(&mut wheel).unwrap();
    assert_eq!(updates, [(other, hover)]);
    assert!(
        scene
            .screen
            .page
            .panel_placements(&mut wheel)
            .unwrap()
            .is_empty()
    );
}

const BOX: &str = r#"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box).id("box") }"#;
const HOVERED: &str = r#"on hover3d(id, x, y, z) { emit("hover", id) }"#;
const TAPPED: &str = r#"on tap3d(id, x, y, z) { emit("tap3d") }"#;
const AWAY: [f64; 2] = [-1e9, -1e9];

#[test]
fn a_tap_names_the_node_under_the_pointer() {
    let mut scene = Scene::sized(
        r##"
on tap3d(id, x, y, z) { emit("tap", id, z) }
ZStack {
    Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) {
        Mesh(.box).id("left").position([-1, 0, 0]); Mesh(.box).id("right").position([1, 0, 0])
    }.frame(width: 200, height: 200)
    Rect().fill("#ffffff").frame(width: 200, height: 20).onTap { emit("cover") }
}.frame(width: 200, height: 200)
"##,
        200.,
        200.,
    );
    scene.click([50., 80.]);
    scene.click([150., 80.]);
    for x in [153., 160.] {
        scene.down([150., 80.]);
        scene.drag([x, 80.]);
        scene.up([x, 80.]);
    }
    scene.click([150., 100.]);
    assert_eq!(scene.screen.take(), ["tap left 0.5", "tap right 0.5", "tap right 0.5", "cover"]);
}

#[test]
fn hover_runs_only_when_the_node_changes_and_again_after_the_release() {
    let mut scene = Scene::sized(&format!("{HOVERED}\n{BOX}.frame(width: 200, height: 200)"), 200., 200.);
    for x in [20., 100., 105., 30., 100.] {
        scene.hover([x, 100.]);
    }
    scene.hover(AWAY);
    assert_eq!(scene.screen.take(), ["hover box", "hover ", "hover box", "hover "]);
    scene.hover([100., 100.]);
    scene.down([100., 100.]);
    scene.hover([20., 100.]);
    scene.drag([20., 100.]);
    assert_eq!(scene.screen.events, ["hover box"]);
    scene.up([20., 100.]);
    scene.screen.frame_at(0.1);
    assert_eq!(scene.screen.events, ["hover box", "hover "]);
}

#[test]
fn hover_clears_the_left_scene_before_it_enters_the_new_one() {
    let one = r#"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box).size(2).id("box") }.frame(width: 100, height: 200)"#;
    let mut scene = Scene::sized(&format!("{HOVERED}\nHStack(spacing: 0) {{ {one}; {one} }}"), 200., 200.);
    for x in [50., 150., 50.] {
        scene.hover([x, 100.]);
    }
    scene.hover(AWAY);
    assert_eq!(
        scene.screen.take(),
        ["hover box", "hover ", "hover box", "hover ", "hover box", "hover "]
    );
}

#[test]
fn a_paused_hover_holds_when_the_pointer_leaves_and_a_release_updates_it_at_once() {
    let mut scene = Scene::sized(
        &format!("state paused = false\n{HOVERED}\n{BOX}.hoverPaused(paused).frame(width: 200, height: 200)"),
        200.,
        200.,
    );
    scene.hover([100., 100.]);
    scene.set("paused", Input::Bool(true));
    scene.screen.frame_at(0.1);
    scene.hover(AWAY);
    assert_eq!(scene.screen.events, ["hover box"]);
    scene.set("paused", Input::Bool(false));
    scene.screen.frame_at(0.2);
    assert_eq!(scene.screen.take(), ["hover box", "hover "]);
    scene.hover([100., 100.]);
    scene.down([100., 100.]);
    scene.hover([20., 100.]);
    scene.drag([20., 100.]);
    assert_eq!(scene.screen.events, ["hover box"]);
    scene.up([20., 100.]);
    assert_eq!(scene.screen.events, ["hover box", "hover "]);
}

#[test]
fn a_scene_that_takes_the_press_keeps_taps_from_itself_and_above() {
    use loom_runtime::controls::batch::Input as Touch;
    let mut scene = Scene::sized(
        &format!(
            r#"{TAPPED}
ZStack {{
    {BOX}.frame(width: 200, height: 200).onTap {{ emit("scene") }}.onDoubleTap {{ emit("twice") }}
}}.frame(width: 200, height: 200).onTap {{ emit("above") }}
"#
        ),
        200.,
        200.,
    );
    for clicks in [1, 2] {
        scene.tell(0, [100., 100.]);
        scene.screen.down_again(100., 100., 1);
        scene.screen.input(&[Touch::DoubleTap { point: at(100., 100.), clicks }]);
        scene.tell(2, [100., 100.]);
        scene.screen.up(100., 100.);
    }
    assert_eq!(scene.screen.take(), ["tap3d", "tap3d"]);
}

#[test]
fn a_drag_still_runs_on_a_scene_that_takes_the_press() {
    let mut scene = Scene::sized(
        &format!(
            r#"state dragged = false
{TAPPED}
{BOX}.frame(width: 200, height: 200).onDrag {{ dragged = true }}.onTap {{ emit("scene") }}
"#
        ),
        200.,
        200.,
    );
    scene.down([50., 100.]);
    scene.drag([150., 100.]);
    scene.up([150., 100.]);
    assert_eq!(scene.state("dragged"), "true");
    assert_eq!(scene.screen.take(), Vec::<String>::new());
}

#[test]
fn a_tap_on_the_scene_itself_still_runs() {
    let mut scene = Scene::sized(&format!("{BOX}.frame(width: 200, height: 200).onTap {{ emit(\"tapped\") }}"), 200., 200.);
    scene.click([100., 100.]);
    assert_eq!(scene.screen.take(), ["tapped"]);
}

#[test]
fn only_the_first_scene_holds_panels_and_a_scene_without_them_keeps_none() {
    let view = r#"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) { Panel3D(.texture, width: 2) { Rect() }.frame(width: 100, height: 100) }.frame(width: 200, height: 100)"#;
    for (source, count) in [(format!("VStack(spacing: 0) {{ {view}; {view} }}"), 1), (format!("{BOX}.frame(width: 200, height: 200)"), 0)] {
        let mut scene = panel_scene_sized(&source, 200., 200.);
        let shown = scene.screen.page.snapshot().unwrap();
        let mut calls = 0;
        scene
            .pictures
            .prepare_panels(&shown, 1., true, |_, _| {
                calls += 1;
                Ok(Some(loom_raster_3d::Texture::new(100, 100, vec![255; 40000]).unwrap()))
            })
            .unwrap();
        assert!(!scene.pictures.images().is_empty());
        assert_eq!(calls, count, "{source}");
    }
}

#[test]
fn a_tap_on_a_panel_beside_its_button_reaches_the_scene() {
    for (look, expected) in [("", ["tap 20 20", "tap3d"]), (".hoverable(false)", ["tap3d", "tap3d"])] {
        let mut scene = panel_scene_sized(
            &format!(
                r##"
{TAPPED}
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {{
    Mesh(.box).size([4, 4, 0.2]).position([0, 0, -1])
    Panel3D(.texture, width: 2) {{
        Rect().fill("#ff0000").frame(width: 40, height: 40).onTap {{ emit("tap", round(x), round(y)) }}
    }}.frame(width: 100, height: 100).material(.unlit){look}
}}.frame(width: 200, height: 200)
"##
            ),
            200.,
            200.,
        );
        let shown = scene.screen.page.snapshot().unwrap();
        scene
            .pictures
            .prepare_panels(&shown, 1., true, |_, _| {
                Ok(Some(loom_raster_3d::Texture::new(100, 100, vec![255; 40000]).unwrap()))
            })
            .unwrap();
        scene.click([100., 100.]);
        scene.click([60., 60.]);
        assert_eq!(scene.screen.take(), expected, "{look}");
    }
}

const PANEL_BUTTON: &str = r##"Rect().fill("#ff0000").frame(width: 40, height: 40).onTap { emit("tap", round(x), round(y)) }"##;

fn small_scene(camera: &str, view: &str, look: &str) -> Scene {
    let mut scene = Scene {
        screen: Screen::open(
            &format!(
                r##"state value = 0.0
Scene3D(camera: {camera}, background: "#000000") {{ Panel3D(.texture, width: 2) {{ {view} }}.frame(width: 100, height: 100){look} }}.frame(width: 200, height: 200)
"##
            ),
            surface(200., 200.),
        ),
        pictures: ScenePictures::default(),
    };
    scene.show();
    scene
}

const AHEAD: &str = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])";

const ASIDE: &str = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])";
const PLANE: [f64; 9] = [
    4.512544691562653, 0.054422251880168915, 0.0026736557483673096,
    0.696310636587441, 4.71698981244117, 0.0069631063379347324,
    314.0134599413723, 335.88556209765375, 5.2627240447327495,
];

fn projected(x: f64, y: f64) -> [f64; 2] {
    let [a, b, p, c, d, q, tx, ty, r] = PLANE;
    let w = p * x + q * y + r;
    [(a * x + c * y + tx) / w, (b * x + d * y + ty) / w]
}

fn unprojected(x: f64, y: f64) -> [f64; 2] {
    let [a, b, p, c, d, q, tx, ty, r] = PLANE;
    let w = (b * q - p * d) * x + (p * c - a * q) * y + (a * d - b * c);
    [
        ((d * r - q * ty) * x + (q * tx - c * r) * y + (c * ty - d * tx)) / w,
        ((p * ty - b * r) * x + (a * r - p * tx) * y + (b * tx - a * ty)) / w,
    ]
}

#[test]
fn a_tap_reaches_a_view_of_a_panel_through_the_perspective() {
    let mut scene = small_scene(ASIDE, PANEL_BUTTON, ".rotation([0, 30, 0]).material(.unlit)");
    let mut taps = 0;
    for row in 0..20 {
        for column in 0..20 {
            let [x, y] = [column, row].map(|i| 5. + 10. * f64::from(i));
            scene.click([x, y]);
            let [left, top] = unprojected(x, y).map(|n| n - 30.);
            let inside = left >= 0. && top >= 0. && left < 40. && top < 40.;
            let expected = inside.then(|| format!("tap {} {}", left.round(), top.round()));
            let events = scene.screen.take();
            assert_eq!(events, expected.into_iter().collect::<Vec<_>>(), "{x} {y}");
            taps += events.len();
        }
    }
    assert!(taps > 3, "{taps}");
}

#[test]
fn a_slanted_view_of_a_panel_is_tapped_in_its_place() {
    let view = PANEL_BUTTON.replace(".onTap", ".transform(matrix: [1, 0, 1, 1, 0, 0]).onTap");
    let mut scene = small_scene(AHEAD, &view, ".material(.unlit)");
    for (place, tap) in [
        ([64., 82.], Some("tap 2 2")),
        ([100., 100.], Some("tap 20 20")),
        ([134., 118.], Some("tap 36 38")),
        ([84., 118.], None),
        ([116., 82.], None),
    ] {
        scene.click(place);
        assert_eq!(
            scene.screen.take(),
            Vec::from_iter(tap.map(String::from)),
            "{place:?}"
        );
    }
}

#[test]
fn a_slider_of_a_panel_follows_the_drag_through_the_projection() {
    let mut scene = small_scene(
        AHEAD,
        "Slider(value: $value, min: 0, max: 1).frame(width: 100, height: 40)",
        ".material(.unlit)",
    );
    scene.down([80., 100.]);
    scene.drag([100., 100.]);
    let value: f64 = scene.state("value").parse().unwrap();
    assert!((value - 0.5).abs() <= 0.02, "{value}");
    scene.up([100., 100.]);
}

#[test]
fn a_layers_panel_takes_the_tap_of_its_view() {
    let source = format!(
        r#"Scene3D(camera: {AHEAD}) {{ Panel3D(width: 2) {{ {PANEL_BUTTON} }}.frame(width: 100, height: 100) }}.frame(width: 200, height: 200)"#
    );
    let mut scene = Scene {
        screen: Screen::open(&source, surface(200., 200.)),
        pictures: ScenePictures::default(),
    };
    scene.show();
    scene.click([100., 100.]);
    assert_eq!(scene.screen.take().len(), 1);
}

#[test]
fn a_busy_scene_does_not_send_taps() {
    for (own, around) in [(".busy(wait)", ""), ("", ".busy(wait)")] {
        let source = format!(r#"
            state wait = false
            state taps = 0
            state hovers = 0
            on tap3d(id, x, y, z) {{ taps += 1 }}
            on hover3d(id, x, y, z) {{ if id != "" {{ hovers += 1 }} }}
            ZStack {{ {BOX}.frame(width: 200, height: 200){own} }}{around}
        "#);
        let mut scene = Scene::sized(&source, 200., 200.);
        let point = [100., 100.];
        scene.click(point);
        assert_eq!(scene.state("taps"), "1");
        scene.hover(point);
        assert_eq!(scene.state("hovers"), "1");
        scene.hover(AWAY);
        scene.set("wait", Input::Bool(true));
        scene.click(point);
        scene.hover(point);
        assert_eq!(scene.states(["taps", "hovers"]), ["1", "1"], "{own} {around}");
        scene.hover(AWAY);
        scene.set("wait", Input::Bool(false));
        scene.down(point);
        scene.set("wait", Input::Bool(true));
        scene.up(point);
        assert_eq!(scene.state("taps"), "1", "became busy while held: {own} {around}");
        scene.set("wait", Input::Bool(false));
        scene.click(point);
        assert_eq!(scene.state("taps"), "2");
    }
}

#[test]
fn a_busy_foreground_scene_still_blocks_the_scene_behind_it() {
    let mut scene = Scene::open(r#"
        state wait = false
        state taps = ""
        state seen = ""
        on tap3d(id, x, y, z) { taps = taps + "[" + id + "]" }
        on hover3d(id, x, y, z) { if id != "" { seen = seen + "[" + id + "]" } }
        ZStack(alignment: .topLeading) {
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
                Mesh(.box).size([7, 5, 1]).id("back")
            }.frame(width: 400, height: 300)
            Scene3D(camera: .ortho(size: 2, position: [0, 0, 5])) {
                Mesh(.box).size(1).id("front")
            }.frame(width: 120, height: 120).offset(x: 260, y: 160).busy(wait)
        }.frame(width: 400, height: 300)
    "#);
    let front = [320., 220.];
    let back = [200., 150.];
    scene.click(front);
    scene.hover(front);
    assert_eq!(scene.states(["taps", "seen"]), ["[front]", "[front]"]);
    scene.hover(AWAY);
    scene.set("wait", Input::Bool(true));
    scene.click(front);
    scene.hover(front);
    assert_eq!(scene.states(["taps", "seen"]), ["[front]", "[front]"]);
    scene.click(back);
    scene.hover(back);
    assert_eq!(scene.states(["taps", "seen"]), ["[front][back]", "[front][back]"]);
    scene.hover(AWAY);
    scene.set("wait", Input::Bool(false));
    scene.click(front);
    scene.hover(front);
    assert_eq!(scene.states(["taps", "seen"]), ["[front][back][front]", "[front][back][front]"]);
}

#[test]
fn desktop_fixed_ticks_keep_the_body_when_a_scene_is_inserted_before_it() {
    let mut scene = Scene::sized(r#"
        import g3d
        state extra = false
        state mass = 0.0
        state elapsed = 0.0
        state x = 0.0
        state y = 0.0
        state ticks = 0
        on fixedTick(dt) {
            let b = g3d.body("pod")
            g3d.force("pod", [0, 9.81 * b.mass, 0])
            elapsed = g3d.fixedTime()
            x = b.position[0]
            y = b.position[1]
            ticks += 1
        }
        VStack(spacing: 0) {
            if extra { Scene3D { Mesh(.box) }.frame(width: 96, height: 24) }
            Scene3D(shadows: false) {
                Mesh(.sphere).position([0, 1, 0]).body3d(.custom, mass: 2).id("pod")
            }.frame(width: 96, height: 64).onAppear {
                mass = g3d.body("pod").mass
                g3d.push("pod", 3, 0, 0)
            }
        }
    "#, 96., 96.);
    let number = |scene: &Scene, name| scene.screen.page.session().values().double(scene.screen.value(name)).unwrap();
    assert!((number(&scene, "mass") - 2.).abs() < 0.001);
    for step in 1..=20 {
        if step == 11 {
            scene.screen.set("extra", Input::Bool(true));
        }
        scene.screen.now = f64::from(step) / 60.;
        scene.show();
    }
    assert_eq!(scene.state("ticks"), "20");
    assert!(number(&scene, "x") > 0.7);
    for (name, expected) in [("elapsed", 20. / 60.), ("y", 1.)] {
        assert!((number(&scene, name) - expected).abs() < 0.001, "{name}");
    }
}

#[test]
fn desktop_navigation_brings_the_character_and_follow_camera_to_rest() {
    let mut scene = Scene::sized(r##"
        import g3d
        state path = 0
        on arrive3d(id) { emit("arrived", id) }
        VStack(spacing: 0) {
            Scene3D(camera: .follow("hero", offset: [0, 6, 10], deadZone: [2, 0, 2], shake: 0.4), shadows: false) {
                Mesh(.plane).size([30, 1, 30]).navmesh().body3d(.static)
                Mesh(.cylinder).position([0, 1, 0]).body3d(.character).id("hero")
            }.frame(width: 96, height: 76).onAppear { path = count(g3d.navPath(0, 0, 0, 8, 0, -8) ?? []) }
            Rect().fill("#ffffff").frame(width: 96, height: 20).onTap { g3d.navigate("hero", 8, 0, -8); g3d.cameraShake(0.6) }
        }
    "##, 96., 96.);
    let play = |scene: &mut Scene, seconds| {
        let start = scene.screen.now;
        for step in 1..=60 * 240 {
            if step > seconds * 60 && !scene.screen.page.session().scene_moving() {
                break;
            }
            scene.screen.now = start + f64::from(step) / 60.;
            scene.show();
        }
        assert!(!scene.screen.page.session().scene_moving());
        scene.pictures.images()[0].pixels.clone()
    };
    assert_eq!(scene.state("path"), "2");
    let resting = play(&mut scene, 2);
    scene.click([48., 86.]);
    assert!(scene.screen.page.session().scene_moving());
    assert!(play(&mut scene, 8) != resting);
    assert_eq!(scene.screen.take(), ["arrived hero"]);
}

#[test]
fn desktop_terrain_taps_sculpt_the_picked_point_at_double_scale() {
    let mut scene = Scene::sized(r##"
        import g3d
        on tap3d(id, x, y, z) {
            g3d.sculpt(id, x, z, 2, 1)
            let hit = g3d.pick(60, 36, true)
            emit("brush", hit.id, hit.y, g3d.height(1, -1, id))
        }
        Scene3D(camera: .ortho(size: 8, position: [0, 10, 0]), shadows: false) {
            Terrain(size: [8, 8], colors: [[0, "#00ff00"], [1, "#ff0000"]]).id("field")
        }.frame(width: 96, height: 96)
    "##, 96., 96.);
    for raised in [false, true] {
        if raised {
            scene.click([60., 36.]);
            assert_eq!(scene.screen.take(), ["brush field 1 1"]);
        }
        let shown = scene.screen.page.snapshot().unwrap();
        scene.pictures.prepare_frame(&shown, 2., true).unwrap();
        let image = &scene.pictures.images()[0];
        let pixel = (72 * image.width + 120) * 4;
        let [red, green] = [image.pixels[pixel], image.pixels[pixel + 1]];
        assert!(if raised { red > green } else { green > red });
    }
    assert!(!scene.screen.page.session().scene_moving());
}

fn sides(frame: Frame) -> [f64; 4] {
    [frame.x, frame.y, frame.width, frame.height]
}

fn same(shown: Frame, expected: Frame) {
    assert!(sides(shown).iter().zip(sides(expected)).all(|(a, b)| (a - b).abs() < 1e-6), "{shown:?} {expected:?}");
}

impl Scene {
    fn leans(&mut self, x: f64, y: f64) -> Option<[f64; 6]> {
        let [x, y] = projected(x, y);
        let changes = self.screen.changes_after(Touch::Hover { point: at(x, y), leave_local: None, content_changed: false });
        changes.into_iter().find_map(|change| match change {
            Change::PanelPlacement { transform, .. } => Some(transform),
            _ => None,
        })
    }

    fn focused(&mut self) -> Frame {
        let id = self.screen.page.focused_identity().unwrap();
        let at = self.screen.page.host_tab_ring(id).unwrap();
        assert_eq!(Some(at), self.screen.page.named_instance("focus"));
        self.screen.page.tab_ring(at, None).unwrap().frame
    }

    fn spoken(&mut self, id: &str) -> (Frame, bool) {
        let instance = self.screen.page.named_instance(id).unwrap();
        let area = Frame { width: 200., height: 200., ..Frame::default() };
        let rows = self.screen.page.told(&Host, area, &mut Host).unwrap().unwrap();
        let row = rows.iter().find(|row| row.instance == instance).unwrap();
        assert!(row.frame.width > 0. && row.frame.height > 0., "{row:?}");
        (row.frame, row.is_focused)
    }
}

#[test]
fn the_ring_and_the_spoken_frame_stay_while_the_pointer_moves_over_their_panel() {
    let view = r#"Button("Focus") { }.frame(width: 40, height: 40).id("focus")"#;
    let mut scene = small_scene(ASIDE, view, ".rotation([0, 30, 0])");
    let mut placed = scene.leans(50., 50.);
    scene.screen.traverse(true);
    let center = scene.screen.place("focus");
    let (ring, (spoken, is_focused)) = (scene.focused(), scene.spoken("focus"));
    assert!(is_focused);
    same(ring, Frame { x: center.x - 3., y: center.y - 3., width: center.width + 6., height: center.height + 6. });
    same(spoken, center);
    for (x, y) in [(15., 25.), (85., 75.)] {
        let leaning = scene.leans(x, y);
        assert!(leaning.is_some() && leaning != placed, "{leaning:?}");
        placed = leaning;
        same(scene.focused(), ring);
        let (frame, is_focused) = scene.spoken("focus");
        same(frame, spoken);
        assert!(is_focused);
    }
}

#[test]
fn a_move_over_a_panel_asks_for_a_frame_only_when_it_changes_its_views() {
    let views = r##"VStack(spacing: 0) {
        Rect().fill("#ff0000").hoverColor("#00ff00").frame(width: 100, height: 50)
        Rect().fill("#0000ff").frame(width: 100, height: 50)
    }"##;
    let mut scene = small_scene(AHEAD, views, ".material(.unlit)");
    move_asks(&mut scene.screen, 100., 125.);
    scene.show();
    for (x, y, asks) in [(110., 125., false), (20., 20., false), (100., 75., true), (120., 80., false), (120., 125., true), (120., 130., false)] {
        assert_eq!(move_asks(&mut scene.screen, x, y), asks, "{x} {y}");
        if asks {
            scene.show();
        }
    }
}

#[test]
fn a_turned_control_away_from_the_middle_of_a_panel_keeps_its_projected_center() {
    let view = r#"VStack(spacing: 0) {
        HStack(spacing: 0) {
            Rect().frame(width: 20, height: 20)
            Button("Focus") { }.frame(width: 20, height: 20).id("focus")
        }.frame(width: 40, height: 20).rotation(90).offset(x: 25, y: -18).id("turned")
    }.frame(width: 100, height: 100).id("container")"#;
    let mut scene = small_scene(ASIDE, view, ".rotation([0, 30, 0])");
    scene.screen.traverse(true);
    let [control, row, container] = ["focus", "turned", "container"].map(|id| scene.screen.area(id));
    let middle = |frame: Frame| [frame.x + frame.width / 2., frame.y + frame.height / 2.];
    let ([x, y], [across, down]) = (middle(control), middle(row));
    let (x, y) = (x - row.width / 2., y - row.height / 2.);
    let expected = [container.x + across - y + 25., container.y + down + x - 18.];
    assert!((expected[0] - 50.).abs() + (expected[1] - 50.).abs() > 20., "{expected:?}");
    let centered = |frame: Frame| {
        let [x, y] = middle(frame);
        let shown = unprojected(x, y);
        assert!((shown[0] - expected[0]).abs() < 1e-4 && (shown[1] - expected[1]).abs() < 1e-4, "{shown:?} {expected:?}");
    };
    let first = [scene.focused(), scene.spoken("focus").0];
    assert!(first[0].width > 0. && first[0].height > 0., "{first:?}");
    first.into_iter().for_each(centered);
    for (x, y) in [(15., 25.), (85., 75.)] {
        assert!(scene.leans(x, y).is_some());
        assert_eq!([scene.focused(), scene.spoken("focus").0], first);
    }
}

#[test]
fn a_padded_slider_of_a_panel_is_spoken_in_its_drawn_frame_while_the_pointer_moves() {
    let view = r#"Slider(value: $value, min: 0, max: 1).padding(leading: 12, top: 8).frame(width: 60, height: 40).id("slider")"#;
    let mut scene = small_scene(ASIDE, view, ".rotation([0, 30, 0])");
    let whole = scene.screen.area("slider");
    assert_eq!(sides(whole), [20., 30., 60., 40.]);
    let [x, y] = [whole.x + 12. + 24., whole.y + 8. + 16.];
    let mut placed = scene.leans(x, y);
    let instance = scene.screen.page.named_instance("slider").unwrap();
    let (first, _) = scene.spoken("slider");
    same(first, scene.screen.page.drawn_frame(instance).unwrap());
    let middle = unprojected(first.x + first.width / 2., first.y + first.height / 2.);
    assert!((middle[0] - x).abs() < 1e-4 && (middle[1] - y).abs() < 1e-4, "{middle:?}");
    for (x, y) in [(15., 25.), (85., 75.)] {
        let leaning = scene.leans(x, y);
        assert!(leaning.is_some() && leaning != placed, "{leaning:?}");
        placed = leaning;
        assert_eq!(scene.spoken("slider").0, first);
    }
}
