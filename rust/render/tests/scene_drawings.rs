#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_render::scene_pictures::{FillPicture, PanelTexture, ScenePictures, ShownTexture};
use loom_runtime::{
    access::AccessHost,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};
use std::cell::RefCell;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const VIEW: &str = r##"camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff""##;

type Mask = fn(char, [usize; 2], bool) -> Option<Vec<u8>>;

struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Stage {
    page: Page<'static>,
    scenes: ScenePictures,
    surface: Surface,
}

impl Stage {
    fn new(source: &str) -> Self {
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap().leak();
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let page = Page::open_owned(document, Trust::App, &[], &[], surface, &mut Host).unwrap();
        Self { page, scenes: ScenePictures::default(), surface }
    }

    fn masked(source: &str, mask: Mask) -> Self {
        let mut stage = Self::new(source);
        stage.scenes.glyph_mask = Some(mask);
        stage
    }

    fn drawn(mut self) -> Self {
        assert!(self.draw());
        self
    }

    fn draw(&mut self) -> bool {
        let before = self.scenes.images().first().map(|image| image.pixels.clone());
        self.scenes.prepare_frame(&self.page.snapshot().unwrap(), 1., true).unwrap();
        let after = &self.scenes.images()[0].pixels;
        before.is_none_or(|before| !std::sync::Arc::ptr_eq(&before, after))
    }

    fn step(&mut self, seconds: f64) -> bool {
        self.surface.now += seconds;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
        self.draw()
    }

    fn set(&mut self, slot: u32, value: Input<'_>) -> bool {
        self.page.step(&[Event::Set(SlotId(slot), value)], &[], self.surface, &mut Host).unwrap();
        self.draw()
    }

    fn moves(&self) -> bool {
        self.page.snapshot().unwrap().session.scene_moving()
    }

    fn pixels(&self) -> Vec<u8> {
        self.scenes.images()[0].pixels.to_vec()
    }

    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        self.scenes.images()[0].pixels[(y * 100 + x) * 4..][..4].try_into().unwrap()
    }
}

fn scene(nodes: &str) -> String {
    seen(VIEW, nodes)
}

fn seen(arguments: &str, nodes: &str) -> String {
    format!("Scene3D({arguments}) {{ {nodes} }}.frame(width: 100, height: 100)")
}

fn near(a: u8, b: i32, gap: i32) {
    assert!((i32::from(a) - b).abs() <= gap, "{a} is not {b}");
}

thread_local! {
    static ASKED: RefCell<Vec<(char, bool)>> = const { RefCell::new(Vec::new()) };
}

fn asked() -> Vec<(char, bool)> {
    let mut asked = ASKED.with(|asked| std::mem::take(&mut *asked.borrow_mut()));
    asked.sort_unstable();
    asked
}

fn holes_for_a(letter: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    ASKED.with(|asked| asked.borrow_mut().push((letter, bold)));
    Some(vec![if letter == 'A' { 0 } else { 255 }; width * height])
}

fn empty(letter: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    ASKED.with(|asked| asked.borrow_mut().push((letter, bold)));
    Some(vec![0; width * height])
}

fn left_half(_: char, [width, height]: [usize; 2], _: bool) -> Option<Vec<u8>> {
    Some((0..width * height).map(|i| if i % width < width / 2 { 255 } else { 0 }).collect())
}

fn checks(letter: char, [width, height]: [usize; 2], _: bool) -> Option<Vec<u8>> {
    let code = letter as usize;
    Some((0..width * height).map(|i| ((i % width / 5 * code + i / width / 7) % 3 * 127) as u8).collect())
}

#[test]
fn the_camera_is_the_ear() {
    let nodes = r#"Mesh(.box).position([2, 1, 0]).id("horn"); Mesh(.box).id("hero")"#;
    let stage = Stage::new(&seen(r#"camera: .follow("hero", offset: [0, 9, 0])"#, nodes)).drawn();
    let snapshot = stage.page.snapshot().unwrap();
    let session = snapshot.session;
    let ([position, forward, up], is_paused) = session.scene_listener().unwrap();
    assert_eq!((position, forward, up), ([0., 9., 0.], [0., -1., 0.], [0., 0., -1.]));
    assert!(!is_paused);
    let places: Vec<_> = session.instances().iter().filter_map(|e| session.sound_position(e.identity.0)).collect();
    assert!(places.contains(&[2., 1., 0.]), "{places:?}");
    assert!(session.sound_position(session.instances()[0].identity.0).is_none_or(|_| session.instances()[0].kind == 24));
}

#[test]
fn a_still_scene_is_drawn_once() {
    let mut stage = Stage::new(&scene(r##"Mesh(.box).material(.unlit("#ff0000"))"##)).drawn();
    assert_eq!((stage.at(50, 50), stage.at(10, 10)), (RED, BLUE));
    assert!(!stage.moves());
    assert!(!stage.draw());
    assert!(!stage.step(0.1));
}

#[test]
fn a_change_of_state_draws_again_and_a_tween_runs_to_its_end() {
    let nodes = r##"Mesh(.box).material(.unlit("#ff0000")).position([x, 0, 0]).animation(duration: 0.5, curve: "linear")"##;
    let mut stage = Stage::new(&format!("state x = 0.0\n{}", scene(nodes))).drawn();
    assert!(!stage.moves());
    stage.set(0, Input::Double(1.4));
    assert!(stage.moves());
    let mut frames = 0;
    while stage.moves() && frames < 40 {
        assert!(stage.step(1. / 60.));
        frames += 1;
    }
    assert!((25..40).contains(&frames), "{frames}");
    assert_eq!([(97, 50), (85, 50), (50, 50)].map(|(x, y)| stage.at(x, y)), [[128, 0, 128, 255], RED, BLUE]);
    assert!(!stage.draw());
}

#[test]
fn motion_asks_for_frames_unless_the_scene_is_paused() {
    let nodes = r##"Mesh(.box).move([1, 0, 0]).material(.unlit("#ff0000"))"##;
    let mut stage = Stage::new(&scene(nodes)).drawn();
    assert!(stage.moves());
    for _ in 0..15 {
        assert!(stage.step(0.1));
    }
    assert_eq!(stage.at(87, 50), RED);
    let mut paused = Stage::new(&seen("camera: .ortho(size: 4, position: [0, 0, 10]), paused: true", nodes)).drawn();
    assert!(!paused.step(0.1));
    assert!(!paused.moves());
}

#[test]
fn a_kick_starts_a_sway_that_comes_to_rest() {
    let nodes = r##"Mesh(.box).size(2).material(.unlit("#ff0000")).sway(wind: false, kick: hits)"##;
    let mut stage = Stage::new(&format!("state hits = 0\n{}", scene(nodes))).drawn();
    stage.step(1. / 60.);
    assert!(!stage.moves());
    let still = stage.pixels();
    stage.set(0, Input::Int(1));
    assert!(stage.moves());
    let mut moved = false;
    for _ in 0..600 {
        if !stage.moves() {
            break;
        }
        stage.step(1. / 60.);
        moved |= stage.pixels() != still;
    }
    assert!(moved);
    assert!(!stage.moves());
}

const SUN: &str = "Light(.directional, intensity: 0.8, direction: [0, -1, 0])";

fn ground(options: &str, light: &str, mesh: &str) -> Stage {
    let nodes = format!(
        r##"Light(.ambient, intensity: 0.2)
        {light}
        Mesh(.plane).size([16, 1, 16]).color("#ffffff").receiveShadow(false){mesh}"##
    );
    Stage::new(&seen(&format!("camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, {options}"), &nodes)).drawn()
}

#[test]
fn clouds_shade_the_sun_and_drift_without_a_shadow_map() {
    let clear = ground("cloudShadows: false", SUN, "");
    let mut clouds = ground(r#"cloudShadows: ["scale": 3, "speed": [3, 0], "darkness": 1]"#, SUN, "");
    let first = clouds.pixels();
    assert!(clouds.moves());
    let shades: std::collections::BTreeSet<_> = first.iter().step_by(4).copied().collect();
    assert_eq!((shades.first(), shades.last()), (Some(&51), Some(&clear.at(50, 50)[0])));
    assert!(shades.len() > 50);
    for _ in 0..4 {
        assert!(clouds.step(0.1));
    }
    for y in (5..96).step_by(10) {
        for x in (5..85).step_by(10) {
            near(clouds.at(x + 10, y)[0], first[(y * 100 + x) * 4].into(), 1);
        }
    }
    assert_ne!(clouds.pixels(), first);
}

#[test]
fn clouds_go_with_the_wind_unless_they_have_a_speed() {
    let [wind, speed] = [
        "cloudShadows: true, fields: [.wind(vector: [-2, 0, 3])], gust: 2",
        r#"cloudShadows: ["speed": [-4, 6]], fields: [.wind(vector: [2, 0, 2])], gust: 0"#,
    ]
    .map(|options| {
        let mut stage = ground(options, SUN, "");
        assert!(stage.moves());
        assert!(stage.step(0.1));
        stage.pixels()
    });
    assert_eq!(wind, speed);
}

#[test]
fn clouds_at_rest_ask_for_no_frames() {
    let clear = ground("cloudShadows: false", SUN, "").pixels();
    for (options, is_clear) in [
        (r#"cloudShadows: ["coverage": 0]"#, true),
        (r#"cloudShadows: ["darkness": 0]"#, true),
        (r#"cloudShadows: ["speed": [0, 0]]"#, false),
        ("cloudShadows: true, paused: true", false),
        ("cloudShadows: true, fields: [.wind(vector: [1, 0, 1])], gust: 0", false),
    ] {
        let mut stage = ground(options, SUN, "");
        assert!(!stage.moves(), "{options}");
        assert_eq!(stage.pixels() == clear, is_clear, "{options}");
        assert!(!stage.draw());
    }
    for (light, mesh) in [
        ("", ""),
        ("Light(.directional, direction: [0, 1, 0])", ""),
        (SUN, ".visible(false)"),
        (SUN, r##".material(.unlit("#ffffff"))"##),
    ] {
        assert!(!ground("cloudShadows: true", light, mesh).moves(), "{light} {mesh}");
    }
}

#[test]
fn a_gust_starts_clouds_that_were_at_rest() {
    let source = seen(
        "camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, cloudShadows: true, fields: [.wind(vector: [2, 0, 1])], gust: strength",
        "Mesh(.plane).size([16, 1, 16])",
    );
    let mut stage = Stage::new(&format!("state strength = 0\n{source}")).drawn();
    assert!(!stage.moves());
    let first = stage.pixels();
    stage.set(0, Input::Int(1));
    assert!(stage.moves());
    assert!(stage.step(0.1));
    assert_ne!(stage.pixels(), first);
}

#[test]
fn mist_follows_the_height_and_combines_with_fog_on_unlit_faces() {
    let boxes = r##"Mesh(.box).position([0, -1, 0]).material(.unlit("#ff0000"))
        Mesh(.box).position([0, 1, 0]).material(.unlit("#ff0000"))"##;
    let camera = r##"camera: .ortho(size: 4, position: [0, 0, 10]), background: "#0000ff", mist: 1"##;
    let mist = Stage::new(&seen(camera, boxes)).drawn();
    assert!(!mist.moves());
    assert_eq!((mist.at(50, 75), mist.at(10, 75)), ([153, 0, 102, 255], BLUE));
    near(mist.at(50, 25)[2], 31, 1);
    let both = Stage::new(&seen(&format!(r##"{camera}, fog: [9, 10], fogColor: "#00ff00""##), boxes)).drawn();
    near(both.at(50, 75)[1], 187, 2);
    assert_eq!(both.at(50, 75)[2], 0);
}

#[test]
fn the_follow_camera_eases_to_its_node_and_settles() {
    let source = seen(
        r#"camera: .follow("hero", offset: [0, 0, 10], smoothing: 0.1, size: 4)"#,
        r##"Mesh(.box).position([x, 0, 0]).material(.unlit("#ff0000")).id("hero")"##,
    );
    let mut stage = Stage::new(&format!("state x = 0.0\n{source}")).drawn();
    assert!(!stage.moves());
    stage.set(0, Input::Double(2.));
    assert!(stage.moves());
    assert_eq!(stage.at(50, 50)[3], 0);
    for _ in 0..120 {
        if !stage.moves() {
            break;
        }
        stage.step(1. / 60.);
    }
    assert!(!stage.moves());
    assert_eq!(stage.at(50, 50), RED);
}

#[test]
fn voxels_keep_their_colors_and_hidden_nodes_stay_out() {
    let nodes = r##"Voxels(palette: ["r": "#ff0000", "g": "#00ff00"], size: [2, 1, 1], data: "rg", scale: 1).material(.unlit("#ffffff")).position([0, -0.5, 0])
        Mesh(.box).size(4).visible(false)"##;
    let stage = Stage::new(&scene(nodes)).drawn();
    assert_eq!((stage.at(37, 50), stage.at(62, 50)), (RED, GREEN));
}

#[test]
fn letters_of_the_ascii_picture_and_of_a_surface_do_not_share_masks() {
    let mut stage = Stage::masked(
        r##"state effect = true
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) {
            Light(.ambient, intensity: 1.25)
            Mesh(.box).size([10, 10, 1]).material(.glyphs("#ff0000", alphabet: "B", grain: 0, fill: 0))
        }.ascii(effect, cell: [8, 12], ramp: "#", edges: false, crisp: true).frame(width: 100, height: 100)"##,
        empty,
    )
    .drawn();
    let ascii = stage.pixels();
    assert!(asked().contains(&('#', false)));
    assert!(stage.set(0, Input::Bool(false)));
    assert_ne!(stage.pixels(), ascii);
    assert!(stage.set(0, Input::Bool(true)));
    assert_eq!(stage.pixels(), ascii);
}

#[test]
fn a_cutout_keeps_the_ink_above_its_limit_and_nothing_else() {
    let nodes = r##"Light(.ambient, intensity: 1)
        Mesh(.box).size(3).position([0.0123, 0.0171, 0]).material(.glyphs("#ff0000", alphabet: "AB#", scale: 6, grain: 0, fill: 0, ink: 1, inkFloor: 1, cutout: limit))"##;
    let mut stage = Stage::masked(&format!("state limit = 0.0\n{}", scene(nodes)), checks).drawn();
    let whole = stage.pixels();
    assert!(stage.set(0, Input::Double(0.5)));
    let (mut least, mut most, mut holes) = (u8::MAX, u8::MIN, 0);
    for (x, y) in (20..80).flat_map(|y| (20..80).map(move |x| (x, y))) {
        let ink = whole[(y * 100 + x) * 4];
        if stage.at(x, y) == BLUE {
            most = most.max(ink);
            holes += 1;
        } else {
            least = least.min(ink);
        }
    }
    assert!((501..3000).contains(&holes), "{holes}");
    assert!(least >= 127 && most <= 128, "{least} {most}");
}

fn check_bars(nodes: &str) {
    let mut stage = Stage::masked(
        &format!(
            r##"state shown = true
            state bars = false
            state shift = 0.0
            Scene3D(camera: .perspective(fov: 45, position: [0, 1, 6], target: [0, 0, 0]), fog: [3, 12], frost: 0.4, wetness: 0.7) {{
                Light(.ambient, intensity: 0.4)
                Light(.directional, direction: [-0.5, -1, -0.6])
                Light(.point, color: "#5099ff", range: 6).position([1, 1, 3])
                if shown {{
                    {nodes}
                }}
                if bars {{
                    for i in range(14) key i {{
                        Mesh(.box).size([0.012, 2, 0.01]).position([i * 0.07 - 0.45 + shift, 1, 5]).rotation([0, 0, i * 1.3 - 8]).material(.unlit("#ff0000")).castShadow(false)
                    }}
                }}
            }}.frame(width: 100, height: 100)"##
        ),
        checks,
    );
    let mut picture = |shift: f64, shown: bool, bars: bool| {
        stage.set(2, Input::Double(shift));
        stage.set(0, Input::Bool(shown));
        stage.set(1, Input::Bool(bars));
        stage.pixels().as_chunks::<4>().0.to_vec()
    };
    let (nothing, whole) = (picture(0., false, false), picture(0., true, false));
    for shift in [0., 0.013, 0.029] {
        let (alone, fenced) = (picture(shift, false, true), picture(shift, true, true));
        let open: Vec<_> = (0..alone.len()).filter(|&i| alone[i] == nothing[i]).collect();
        assert!(open.len() < alone.len());
        assert!(open.iter().filter(|&&i| whole[i] != nothing[i]).count() > 1000);
        assert_eq!(open.iter().filter(|&&i| fenced[i] != whole[i]).count(), 0, "{shift}");
    }
}

#[test]
fn bars_in_front_of_letters_change_no_color_between_them() {
    check_bars(
        r##"Mesh(.sphere).size(2.4).position([-1, 0, 0]).material(.glyphs("#d0a060", alphabet: "AB#", scale: 10, inkFloor: 0.8, live: ["rate": 0, "light": 2]))
        Mesh(.box).size([1.8, 2, 0.6]).position([1, 0, 0]).rotation([10, 30, 0]).material(.glyphs("#50c070", alphabet: "foliage", scale: 2, cutout: 0.4))"##,
    );
}

#[test]
fn bars_in_front_of_water_change_no_color_between_them() {
    check_bars(
        r##"Light(.point, color: "#ff8040", intensity: 3, range: 8).position([-0.5, 1, -3])
        Mesh(.plane).size([20, 1, 20]).position([0, -0.6, 0]).material(.water("#163080", alphabet: "AB#", ripples: ["buoy"]))
        Mesh(.sphere).size(0.4).position([0.6, -0.5, 1]).material(.pbr("#c04020")).id("buoy")"##,
    );
}

#[test]
fn letters_follow_their_mesh_across_the_origin_and_keep_their_masks() {
    let nodes = r##"Light(.ambient, intensity: 1.25)
        Mesh(.box).size(2).position([x, 0, 0]).material(.glyphs("#ff0000", alphabet: "AA◇◇", weight: "heavy", scale: 4, grain: 0, fill: 0, ink: 1))"##;
    let mut stage = Stage::masked(&format!("state x = 0.0\n{}", scene(nodes)), holes_for_a).drawn();
    assert_eq!(asked(), [('A', true), ('◇', true)]);
    assert!(!stage.moves());
    assert!(!stage.draw());
    assert_eq!([(54, 54), (65, 54), (44, 44)].map(|(x, y)| stage.at(x, y)), [BLACK, RED, RED]);
    let first = stage.pixels();
    assert!(stage.set(0, Input::Double(0.4)));
    assert_eq!([(64, 54), (75, 54), (54, 44)].map(|(x, y)| stage.at(x, y)), [BLACK, RED, RED]);
    assert_ne!(stage.pixels(), first);
    assert_eq!(asked(), []);
}

#[test]
fn holes_between_letters_take_no_depth_from_the_box_behind_them() {
    let front = r##"Mesh(.box).size([2, 2, 0.1]).position([0, 0, 1]).material(.glyphs("#ff0000", alphabet: "B", scale: 8, cutout: 0.5, grain: 0, ink: 1))"##;
    let back = r##"Mesh(.box).size(1.9).material(.unlit("#00ff00"))"##;
    for [first, second] in [[front, back], [back, front]] {
        let nodes = format!("Light(.ambient, intensity: 1.25); {first}; {second}");
        let stage = Stage::masked(&scene(&nodes), left_half).drawn();
        assert_eq!((stage.at(54, 55), stage.at(66, 55)), (RED, GREEN));
    }
}

#[test]
fn the_ink_floor_gets_fog_but_no_mist() {
    let nodes = r##"Light(.ambient, intensity: 0)
        Mesh(.box).size(2).material(.glyphs("#ff0000", alphabet: "B", scale: 4, grain: 0, inkFloor: 0.5))"##;
    let arguments = r##"camera: .ortho(size: 4, position: [0, 0, 10]), background: "#0000ff", fog: [8, 10], mist: 1"##;
    let stroke = Stage::masked(&seen(arguments, nodes), holes_for_a).drawn().at(50, 50);
    near(stroke[0], 64, 1);
    near(stroke[2], 179, 1);
}

#[test]
fn live_letters_change_only_while_the_scene_runs() {
    let nodes = r##"Mesh(.box).size(2).material(.glyphs("#ff0000", alphabet: "AB", live: ["rate": 5, "motion": 0, "wind": 0]))"##;
    let source = seen("camera: .ortho(size: 4, position: [0, 0, 10]), paused: stop", nodes);
    let mut stage = Stage::masked(&format!("state stop = false\n{source}"), holes_for_a).drawn();
    let first = stage.pixels();
    assert!(stage.moves());
    assert!(stage.step(0.1));
    assert_ne!(stage.pixels(), first);
    stage.set(0, Input::Bool(true));
    assert!(!stage.moves());
    assert!(!stage.step(0.1));
}

#[test]
fn letters_change_with_the_light_on_them_and_not_with_time_alone() {
    let nodes = r##"Light(.ambient, intensity: 0.4)
        Light(.directional, intensity: 0.8, direction: [side, 0, -1])
        Mesh(.box).size(3).material(.glyphs("#ff0000", alphabet: "AB", scale: 4, grain: 0, fill: 0, live: ["rate": 0, "motion": 0, "wind": 0, "light": share]))"##;
    let mut stage = Stage::masked(
        &format!("state side = 0.0\nstate share = 4.0\n{}", scene(nodes)),
        holes_for_a,
    )
    .drawn();
    let ink = |stage: &Stage| {
        stage
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0] > 40)
            .collect::<Vec<_>>()
    };
    let first = ink(&stage);
    stage.step(1.);
    assert!(ink(&stage) == first);
    stage.set(0, Input::Double(2.));
    assert!(ink(&stage) != first);
    stage.set(1, Input::Double(0.));
    let still = ink(&stage);
    stage.set(0, Input::Double(0.));
    assert!(ink(&stage) == still);
}

#[test]
fn a_new_mask_reaches_grass_and_surfaces_together() {
    let nodes = r##"Light(.ambient, intensity: 1)
        Mesh(.box).size([3, 3, 0.1]).position([0, 0, -1]).material(.glyphs("#ff0000", alphabet: "B", grain: 0, fill: 0, weight: "heavy"))
        GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"], glyphs: "↑", weight: "bold").position([0.5, -0.5, 0.5])"##;
    let stage = Stage::masked(&scene(nodes), holes_for_a).drawn();
    assert_eq!(asked(), [('B', true), ('↑', true)]);
    assert!(stage.at(25, 50)[0] > 120 && stage.at(50, 50)[1] > 120);
    let mut stage = Stage::masked(&scene(nodes), empty).drawn();
    assert_eq!(asked(), [('B', true), ('↑', true)]);
    assert_eq!((stage.at(25, 50)[0], stage.at(50, 50)[1]), (0, 0));
    assert!(!stage.draw());
}

#[test]
fn water_rests_with_the_scene_and_leaves_when_it_hides() {
    let mut stage = Stage::masked(
        r##"state stop = false
        state shown = true
        Scene3D(camera: .perspective(fov: 40, position: [0, 4, 8], target: [0, 0, 0]), background: "#0000ff", shadows: false, paused: stop) {
            Light(.ambient, intensity: 0.3)
            Light(.point, color: "#ff4000", intensity: 3, range: 6).position([0, 1.2, -3])
            Mesh(.plane).size([20, 1, 20]).material(.water("#0c2030", alphabet: "◇", weight: "heavy")).visible(shown)
        }.frame(width: 100, height: 100)"##,
        holes_for_a,
    )
    .drawn();
    assert_eq!(asked(), [('-', true), ('=', true), ('◇', true)]);
    assert!(stage.moves());
    let first = stage.pixels();
    assert!(stage.step(0.1));
    assert_ne!(stage.pixels(), first);
    assert_eq!(asked(), []);
    stage.set(0, Input::Bool(true));
    assert!(!stage.moves());
    assert!(!stage.step(0.1));
    stage.set(0, Input::Bool(false));
    assert!(stage.set(1, Input::Bool(false)));
    assert_eq!(stage.at(50, 50), BLUE);
    assert!(!stage.moves());
}

#[test]
fn clouds_move_over_water_without_a_sun_and_mist_does_not_tint_it() {
    let water = |options: &str| {
        let arguments = format!(r##"camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, fogColor: "#000000", {options}"##);
        let nodes = r##"Light(.ambient, intensity: 1)
            Mesh(.plane).size([16, 1, 16]).material(.water("#ffffff", alphabet: "A"))"##;
        Stage::masked(&seen(&arguments, nodes), holes_for_a).drawn()
    };
    let clear = water("mist: 0");
    assert!(water("mist: 1").pixels() == clear.pixels());
    let mut clouds = water(r#"cloudShadows: ["scale": 3, "speed": [3, 0], "darkness": 1]"#);
    let first = clouds.pixels();
    assert!(clouds.moves());
    let shades = || first.iter().step_by(4).copied();
    let full = i32::from(clear.at(50, 50)[0]);
    near(shades().min().unwrap(), full * 7 / 10, 1);
    near(shades().max().unwrap(), full, 1);
    for _ in 0..4 {
        assert!(clouds.step(0.1));
    }
    assert_ne!(clouds.pixels(), first);
}

#[test]
fn clouds_shade_the_reflection_of_the_sun_but_not_of_a_lamp() {
    let reflection = |light: &str, is_covered: bool| {
        let clouds = if is_covered { r#"["coverage": 1, "darkness": 1, "softness": 0]"# } else { "false" };
        let arguments = format!(
            r##"camera: .perspective(fov: 40, position: [0, 4, 8], target: [0, 0, 0]), shadows: false, fogColor: "#000000", cloudShadows: {clouds}"##
        );
        let nodes = format!(r##"{light}; Mesh(.plane).size([20, 1, 20]).material(.water("#000000", alphabet: "A"))"##);
        Stage::masked(&seen(&arguments, &nodes), holes_for_a).drawn().at(50, 50)[0]
    };
    let sun = r##"Light(.directional, color: "#ff0000", intensity: 1, direction: [0, -1, 2])"##;
    let lamp = r##"Light(.point, color: "#ff0000", intensity: 3, range: 6).position([0, 1.2, -3])"##;
    assert!(reflection(sun, false) > 200);
    assert_eq!(reflection(sun, true), 0);
    assert!(reflection(lamp, false) > 200);
    assert_eq!(reflection(lamp, true), reflection(lamp, false));
}

#[test]
fn water_stays_in_the_world_and_fades_into_fog() {
    let mut stage = Stage::masked(
        r##"state x = 0.0
        state far = 50.0
        Scene3D(camera: .ortho(size: 3, position: [0, 6, 3], target: [0, 0, 0]), fog: [0, far], fogColor: "#ff0000", shadows: false) {
            Mesh(.plane).size([20, 1, 20]).position([x, 0, 0]).material(.water("#163080", alphabet: "AB"))
        }.frame(width: 100, height: 100)"##,
        holes_for_a,
    )
    .drawn();
    let first = stage.pixels();
    assert!(stage.set(0, Input::Double(0.8)));
    let changed = stage.pixels().iter().zip(&first).filter(|(a, b)| a.abs_diff(**b) > 1).count();
    assert!(changed < 20, "{changed}");
    assert_ne!(stage.at(50, 50), RED);
    assert!(stage.set(1, Input::Double(1.)));
    assert_eq!(stage.at(50, 50), RED);
}

#[test]
fn water_needs_no_clock_in_ascii_and_linear_scenes() {
    let pictures = [(true, holes_for_a as Mask), (true, empty), (false, holes_for_a), (false, empty)].map(|(is_linear, mask)| {
        let mut stage = Stage::masked(
            &format!(
                r##"Scene3D(camera: .ortho(size: 3, position: [0, 6, 3], target: [0, 0, 0]), linear: {is_linear}) {{
                    Mesh(.plane).size([20, 1, 20]).material(.water("#163080", live: true))
                }}.ascii(true, cell: [8, 12], animate: false).frame(width: 100, height: 100)"##
            ),
            mask,
        )
        .drawn();
        assert!(!stage.moves());
        assert!(!stage.step(0.1));
        stage.pixels()
    });
    assert_eq!(pictures[0], pictures[1]);
    assert_ne!(pictures[2], pictures[3]);
}

#[test]
fn letters_beyond_the_table_of_a_scene_stay_plain() {
    Stage::masked(&scene(r##"Mesh(.box).material(.unlit("#ff0000"))"##), holes_for_a).drawn();
    assert_eq!(asked(), []);
    let others: Vec<_> = (0..128)
        .map(|i| format!(r##"Mesh(.box).position([40, 0, 0]).material(.glyphs("#ffffff", alphabet: "A{i}"))"##))
        .collect();
    let shown = r##"Mesh(.box).material(.glyphs("#ff0000", alphabet: "A", grain: 0, fill: 0))"##;
    for (count, color) in [(127, BLACK), (128, RED)] {
        let nodes = format!("Light(.ambient, intensity: 1.25)\n{}\n{shown}", others[..count].join("\n"));
        assert_eq!(Stage::masked(&scene(&nodes), holes_for_a).drawn().at(50, 50), color, "{count}");
    }
}

#[test]
fn the_last_letter_that_leaves_stops_the_frames() {
    let nodes = r##"if marked { Mesh(.box).material(.glyphs("#ff0000", alphabet: "A", live: true)) }
        else { Mesh(.box).material(.unlit("#ff0000")) }"##;
    let mut stage = Stage::masked(&format!("state marked = true\n{}", scene(nodes)), holes_for_a).drawn();
    assert!(stage.moves());
    assert!(stage.set(0, Input::Bool(false)));
    assert!(!stage.moves());
    assert_eq!(stage.at(50, 50), RED);
}

#[test]
fn grass_and_panels_without_a_host_are_left_out() {
    let nodes = r##"GlyphGrass(area: [4, 4], density: 4); Panel3D(width: 3) { Text("a") }; Mesh(.box).material(.unlit("#ff0000"))"##;
    let stage = Stage::new(&scene(nodes)).drawn();
    assert_eq!((stage.at(50, 50), stage.at(20, 20)), (RED, BLUE));
}

#[test]
fn a_terrain_of_both_styles_fills_the_picture() {
    for style in ["smooth", "blocks"] {
        let nodes = format!("Terrain(size: [64, 64], cell: 0.25, style: .{style})");
        let arguments = "camera: .ortho(size: 8, position: [0, 20, 0.01], target: [0, 0, 0])";
        let stage = Stage::new(&seen(arguments, &nodes)).drawn();
        assert!(!stage.moves(), "{style}");
        for (x, y) in [(5, 5), (50, 50), (95, 95), (20, 80)] {
            assert_eq!(stage.at(x, y)[3], 255, "{style} {x} {y}");
        }
    }
}

const STILL: &str = r##"Particles3D(count: 1, area: 0.1, life: 60, size: 1, lit: false, color: "#ff0000", glyphs: "o")"##;

fn whole(letter: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    ASKED.with(|asked| asked.borrow_mut().push((letter, bold)));
    Some(vec![255; width * height])
}

fn sides(_: char, [width, height]: [usize; 2], _: bool) -> Option<Vec<u8>> {
    Some((0..width * height).map(|i| if (i % width * 2).abs_diff(width) > width / 2 { 255 } else { 0 }).collect())
}

fn dark(nodes: &str, options: &str) -> String {
    seen(&format!(r##"camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000"{options}"##), nodes)
}

fn painted(stage: &Stage) -> Vec<(usize, usize)> {
    (0..100 * 100).map(|i| (i % 100, i / 100)).filter(|&(x, y)| stage.at(x, y) != BLACK).collect()
}

#[test]
fn a_particle_is_drawn_at_its_place_in_its_size_and_color() {
    let stage = Stage::masked(&dark(&format!("{STILL}.position([0.5, 0.5, 0])"), ""), whole).drawn();
    let places = painted(&stage);
    let (left, right) = (places.iter().map(|p| p.0).min().unwrap(), places.iter().map(|p| p.0).max().unwrap());
    let (top, bottom) = (places[0].1, places[places.len() - 1].1);
    assert!((49..=51).contains(&left) && (73..=75).contains(&right), "{left} {right}");
    assert!((24..=26).contains(&top) && (48..=50).contains(&bottom), "{top} {bottom}");
    for y in [top + 2, 37, bottom - 2] {
        let up = (bottom as f64 + 0.5 - y as f64) / 25.;
        for x in [left + 2, 62, right - 2] {
            let [red, green, blue, alpha] = stage.at(x, y);
            near(red, (255. * (0.7 + 0.4 * up)).min(255.) as i32, 6);
            assert_eq!([green, blue, alpha], [0, 0, 255]);
        }
    }
}

#[test]
fn an_edge_in_front_of_a_particle_hides_half_of_the_pixel_it_crosses() {
    let nodes = format!(r##"{STILL}.position([0.5, 0.5, 0]); Mesh(.box).size([2, 4, 0.1]).position([1.5, 0, 2]).material(.unlit("#0000ff"))"##);
    let stage = Stage::masked(&dark(&nodes, ""), whole).drawn();
    let [free, half, hidden] = [61, 62, 63].map(|x| stage.at(x, 37));
    near(half[0], i32::from(free[0]) / 2, 2);
    near(half[2], 127, 2);
    assert_eq!((free[2], hidden), (0, BLUE));
}

#[test]
fn nearer_objects_hide_particles_and_farther_ones_do_not() {
    for (depth, shows) in [(2, false), (-2, true)] {
        let nodes = format!(r##"{STILL}; Mesh(.box).size([4, 4, 0.1]).position([0, 0, {depth}]).material(.unlit("#0000ff"))"##);
        let stage = Stage::masked(&dark(&nodes, ""), whole).drawn();
        assert_eq!(stage.at(50, 50) != BLUE, shows, "{depth}");
        assert_eq!(stage.at(5, 5), BLUE);
    }
}

#[test]
fn lit_particles_take_the_light_and_all_take_the_fog_of_the_scene() {
    let lit = STILL.replace("lit: false, ", "");
    let dim = Stage::masked(&dark(&format!("Light(.ambient, intensity: 0.4); {lit}"), ""), whole).drawn();
    near(dim.at(50, 50)[0], 92, 14);
    let foggy = Stage::masked(&dark(STILL, r##", fog: [0, 1], fogColor: "#00ff00""##), whole).drawn();
    assert_eq!(foggy.at(50, 50), GREEN);
}

#[test]
fn particles_ask_for_frames_only_while_they_can_move() {
    let source = format!("state amount = 5\nstate held = false\n{}", dark("Particles3D(count: amount)", ", paused: held"));
    let mut stage = Stage::masked(&source, whole).drawn();
    assert!(stage.moves());
    assert!(stage.step(1. / 60.));
    stage.set(1, Input::Bool(true));
    assert!(!stage.moves());
    assert!(!stage.step(1. / 60.));
    stage.set(1, Input::Bool(false));
    assert!(stage.moves());
    stage.set(0, Input::Int(0));
    assert!(!stage.moves());
    assert!(!stage.step(1. / 60.));
}

#[test]
fn a_linear_scene_and_one_whose_particles_left_draw_none() {
    asked();
    let linear = Stage::masked(&dark(STILL, ", linear: true"), whole).drawn();
    assert_eq!((painted(&linear), asked()), (vec![], vec![]));
    assert!(!linear.moves());
    let plain = Stage::masked(&dark("Mesh(.box)", ""), whole).drawn();
    let source = format!("state shown = true\n{}", dark(&format!("Mesh(.box); if shown {{ {STILL} }}"), ""));
    let mut left = Stage::masked(&source, whole).drawn();
    assert_ne!(left.pixels(), plain.pixels());
    left.set(0, Input::Bool(false));
    assert_eq!(left.pixels(), plain.pixels());
    assert!(!left.moves());
}

#[test]
fn particles_and_grass_hide_each_other_by_depth() {
    let grass = r##"GlyphGrass(area: [1, 1], density: 1, height: 1, patches: 0, sway: 0, colors: ["#00ff00"], glyphs: "i").position([0.5, -0.5, 0.5])"##;
    for (depth, is_particle) in [(3, true), (-3, false)] {
        let nodes = format!("Light(.ambient, intensity: 1); {grass}; {STILL}.position([0, 0, {depth}])");
        let stage = Stage::masked(&dark(&nodes, ""), whole).drawn();
        let pixel = stage.at(47, 50);
        assert_eq!((pixel[0] > 100, pixel[1] > 100), (is_particle, !is_particle), "{pixel:?}");
    }
}

#[test]
fn a_streak_shows_only_the_middle_of_its_glyph() {
    for (stretch, has_ink) in [(0, true), (1, false)] {
        let nodes = format!("Particles3D(count: 20, area: 1, velocity: [0, -1, 0], life: 1, size: 0.3, stretch: {stretch}, lit: false)");
        assert_eq!(painted(&Stage::masked(&dark(&nodes, ""), sides).drawn()).is_empty(), !has_ink);
    }
}

#[test]
fn every_glyph_of_the_particles_is_asked_for_once() {
    asked();
    let mut stage = Stage::masked(&dark(r#"Particles3D(count: 90, life: 60, glyphs: "*+●")"#, ""), whole).drawn();
    stage.step(1. / 60.);
    stage.step(1. / 60.);
    assert_eq!(asked().iter().map(|(letter, _)| *letter).collect::<String>(), "*+●");
}

#[test]
fn particles_at_endless_places_leave_the_others_alone() {
    let nodes = format!(
        "Group {{ Group {{ Group {{ Mesh(.plane).size([900000, 1, 900000]).position([0, 0, 5]) }}.scale(900000) }}.scale(900000) }}.scale(900000)
        Group {{ Group {{ Particles3D(count: 50, life: 60, collide: true, splash: true, velocity: [0, -5, 0]) }}.position([900000, 900000, 900000]).scale(900000) }}.scale(900000)
        {STILL}"
    );
    let mut stage = Stage::masked(&dark(&nodes, ""), whole).drawn();
    stage.step(1.);
    assert!(painted(&stage).len() > 100);
}

#[test]
fn the_same_time_draws_the_same_particles() {
    let source = dark(r##"Particles3D(count: 400, area: 4, velocity: [0, -1, 0], life: 60, size: 0.3, color: "#ff8800")"##, "");
    let [mut a, mut b] = [(); 2].map(|_| Stage::masked(&source, whole).drawn());
    assert_eq!(a.pixels(), b.pixels());
    a.step(0.5);
    assert_ne!(a.pixels(), b.pixels());
    b.step(0.5);
    assert_eq!(a.pixels(), b.pixels());
}

#[test]
fn the_wind_of_the_scene_carries_its_particles() {
    let middle = |fields: &str| {
        let nodes = "Particles3D(count: 60, area: 1, life: 1, size: 0.2, lit: false, wind: 1)";
        let mut stage = Stage::masked(&dark(nodes, fields), whole).drawn();
        stage.step(0.5);
        let places = painted(&stage);
        places.iter().map(|p| p.0).sum::<usize>() / places.len()
    };
    let (calm, windy) = (middle(""), middle(", fields: [.wind(vector: [3, 0, 0])]"));
    assert!(windy > calm + 5, "{calm} {windy}");
}

#[test]
fn a_kinematic_body_waits_for_a_new_position() {
    let nodes = r##"Mesh(.box).material(.unlit("#ff0000")).position([x, 0, 0]).body3d(.kinematic).id("platform")"##;
    let mut stage = Stage::new(&format!("state x = 0.0\n{}", scene(nodes))).drawn();
    for _ in 0..300 {
        stage.step(1. / 60.);
    }
    assert!(!stage.moves());
    assert_eq!((stage.at(50, 50), stage.at(75, 50)), (RED, BLUE));
    stage.set(0, Input::Double(1.));
    for _ in 0..5 {
        stage.step(1. / 60.);
    }
    assert!(!stage.moves());
    assert_eq!((stage.at(50, 50), stage.at(75, 50)), (BLUE, RED));
}

#[test]
fn the_ascii_picture_leaves_out_emitter_sprites_and_their_frames() {
    let nodes = r#"Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)"#;
    let source = format!("state effect = false\nScene3D({VIEW}) {{ {nodes} }}.ascii(effect, cell: [8, 12], animate: false).frame(width: 100, height: 100)");
    let mut stage = Stage::masked(&source, empty);
    for (is_ascii, is_asked) in [(false, true), (true, false), (false, false)] {
        stage.page.step(&[Event::Set(SlotId(0), Input::Bool(is_ascii))], &[], stage.surface, &mut Host).unwrap();
        let mut asked = 0;
        let snapshot = stage.page.snapshot().unwrap();
        let spark = |_: &str| {
            asked += 1;
            PanelTexture::sprite(1, 1, vec![255, 0, 0, 255]).ok()
        };
        stage.scenes.prepare_with_sprites(&snapshot, 1., true, |_, _| Ok(None), spark, |_| Ok(None)).unwrap();
        assert_eq!((asked > 0, stage.moves(), stage.at(50, 50)[0] > 200), (is_asked, !is_ascii, !is_ascii));
    }
}

#[test]
fn a_material_knows_the_scale_of_its_picture() {
    let shader = r#"shader scaled """
        LOOM_MATERIAL(scaled) { return half4(u.scale / 4, 0, 0, 1); }
        """"#;
    let source = format!("{shader}\n{}", seen(&format!("{VIEW}, shadows: false, paused: true"), r#"Mesh(.box).material(.shader("scaled"))"#));
    let mut stage = Stage::new(&source);
    for scale in [1, 2] {
        stage.scenes.prepare_frame(&stage.page.snapshot().unwrap(), scale.into(), true).unwrap();
        let image = &stage.scenes.images()[0];
        let side = 100 * scale as usize;
        assert_eq!((image.width, image.height), (side, side));
        near(image.pixels[(side / 2 * side + side / 2) * 4], 64 * scale, 1);
    }
}

#[test]
fn the_letters_of_a_node_change_with_the_way_it_has_gone() {
    let nodes = r##"Light(.ambient, intensity: 1.25)
        Mesh(.box).size(2).position([x, 0, 0]).material(.glyphs("#ff0000", alphabet: "AB", scale: 4, grain: 0, fill: 0, ink: 1, live: ["rate": 0, "motion": 2, "wind": 0]))"##;
    let mut stage = Stage::masked(&format!("state x = 0.0\n{}", scene(nodes)), holes_for_a).drawn();
    let first = stage.pixels();
    for i in (1..=20).chain((0..20).rev()) {
        stage.set(0, Input::Double(f64::from(i) * 0.05));
        stage.step(1. / 60.);
    }
    assert_ne!(stage.pixels(), first);
}

#[test]
fn a_panel_keeps_its_own_look_among_letters() {
    use loom_render::scene_pictures::PanelTexture;
    let white = |look: &str| {
        let nodes = format!(r##"Panel3D(.texture, width: 3) {{ Rect().fill("#ffffff").frame(width: 100, height: 100) }}.material(.unlit){look}"##);
        let source = format!(
            r##"Scene3D({VIEW}) {{ {nodes} }}.ascii(true, cell: [8, 12], ramp: "#", edges: false, animate: false).frame(width: 100, height: 100)"##
        );
        let mut stage = Stage::masked(&source, left_half);
        let paint = |_, _| Ok(Some(PanelTexture::new(100, 100, vec![255; 40_000]).unwrap()));
        stage.scenes.prepare_panels(&stage.page.snapshot().unwrap(), 1., true, paint).unwrap();
        stage.pixels().as_chunks::<4>().0.iter().filter(|pixel| pixel[0] > 200 && pixel[1] > 200).count()
    };
    let [letters, plain] = ["", ".ascii(.plain)"].map(white);
    assert!(letters > 1000 && plain > letters + 1000, "{letters} {plain}");
}

#[test]
fn a_wet_face_catches_the_sun_but_is_never_washed_to_white() {
    for color in ["#8a8a8a", "#c8c8c8", "#404040"] {
        let [away, mirror] = [1, -1].map(|z| {
            let arguments = r##"camera: .perspective(fov: 30, position: [0, 4, -4], target: [0, 0, 0]), background: "#000000", shadows: false, wetness: 1"##;
            let nodes = format!(
                r##"Light(.ambient, intensity: 0.35)
                Light(.directional, color: "#ffffff", intensity: 1.6, direction: [0, -1, {z}])
                Mesh(.plane).size([6, 1, 6]).material(.glyphs("{color}", alphabet: "#", scale: 2, fill: 0.4))"##
            );
            Stage::masked(&seen(arguments, &nodes), checks).drawn().pixels()
        });
        let (mut brighter, mut worst) = (0, 0f64);
        for (dry, wet) in away
            .as_chunks::<4>()
            .0
            .iter()
            .zip(mirror.as_chunks::<4>().0)
        {
            let [before, after] =
                [dry, wet].map(|pixel| pixel[..3].iter().map(|&part| f64::from(part)).sum::<f64>());
            if before > 30. {
                brighter += usize::from(after > before * 1.05);
                worst = worst.max(after / before);
                assert!(
                    wet[..3].iter().any(|&part| part <= 250) || dry[0] >= 230,
                    "{color}: {dry:?} {wet:?}"
                );
            }
        }
        assert!(
            brighter > 200 && worst < 1.36,
            "{color}: {brighter} {worst}"
        );
    }
}

#[test]
fn a_ground_takes_letters_as_its_material() {
    let ground = |material: &str| {
        let nodes = format!(
            "Light(.ambient, intensity: 1); Terrain(size: [8, 8], height: .flat(0)){material}"
        );
        let arguments = r##"camera: .ortho(size: 4, position: [0, 20, 0.01], target: [0, 0, 0]), background: "#000000""##;
        Stage::masked(&seen(arguments, &nodes), left_half)
            .drawn()
            .pixels()
    };
    let letters = ground(
        r##".material(.glyphs("#ffffff", alphabet: "A", scale: 2, grain: 0, fill: 0, ink: 1))"##,
    );
    let ink = letters
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 120)
        .count();
    let empty = letters
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] < 20)
        .count();
    assert!(ink > 2000 && empty > 2000, "{ink} {empty}");
    assert!(
        ground("")
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[0] > 120)
    );
}

fn textured(nodes: &str, paused: bool) -> Stage {
    Stage::new(&format!(
        r#"state shown = false
shader channels """
LOOM_MATERIAL(channels) {{ return half4(inputs.sample0(float2(0.5)).rgb, 1); }}
"""
Scene3D({VIEW}, shadows: false, paused: {paused}) {{ {nodes} }}.frame(width: 100, height: 100)"#
    ))
}

fn pictured(stage: &mut Stage, picture: Option<&FillPicture>) -> (bool, usize) {
    let mut asked = 0;
    let changed = stage
        .scenes
        .prepare_with_sprites(
            &stage.page.snapshot().unwrap(),
            1.,
            stage.scenes.pipelines.is_none(),
            |_, _| Ok(None),
            |_| None,
            |_| {
                asked += 1;
                Ok(Some(ShownTexture {
                    picture: picture.cloned(),
                    is_awaited: picture.is_none(),
                    ..ShownTexture::default()
                }))
            },
        )
        .unwrap();
    (changed, asked)
}

#[test]
fn a_moving_scene_draws_alone_only_without_pictures_in_its_materials() {
    let red = FillPicture::new(1, 1, &RED, false).unwrap();
    let noise = r#"["noise": 7, "width": 4, "height": 2]"#;
    let asset = r#"["asset": "a"]"#;
    for (texture, hidden, is_alone) in [
        (noise, noise, true),
        (r#"["values": [1], "width": 1, "height": 1]"#, noise, true),
        (noise, asset, true),
        (asset, noise, false),
        (r#"["element": "a"]"#, noise, false),
    ] {
        let mesh = |options: &str, texture: &str| {
            format!(r#"Mesh(.box){options}.material(.shader("channels", textures: [{texture}]))"#)
        };
        let nodes = mesh(".spin([0, 90, 0])", texture) + "\n" + &mesh(".visible(false)", hidden);
        let mut stage = textured(&nodes, false);
        let (_, requests) = pictured(&mut stage, Some(&red));
        assert_eq!(requests, usize::from(!is_alone));
        let snapshot = stage.page.snapshot().unwrap();
        let alone = stage.scenes.independent(&snapshot, 0);
        assert_eq!(alone.is_some(), is_alone, "{texture} {hidden}");
    }
}

#[test]
fn a_hidden_mesh_asks_for_no_picture_and_keeps_none() {
    let red = FillPicture::new(1, 1, &RED, false).unwrap();
    let mesh = |kind: &str, options: &str| {
        format!(r#"Mesh(.box){options}.material(.shader("channels", textures: [["{kind}": "a"]]))"#)
    };
    for nodes in [
        mesh("asset", ".visible(shown)"),
        mesh("element", ".visible(shown)"),
        format!("Group {{ {} }}.visible(shown)", mesh("asset", "")),
    ] {
        for listed in [false, true] {
            let mut stage = textured(&nodes, true);
            if listed {
                stage.scenes.pipelines = Some(std::sync::Arc::new(|_| true));
            }
            for (is_shown, answer, seen) in [
                (false, None, BLUE),
                (true, Some(&red), RED),
                (false, Some(&red), BLUE),
                (true, None, BLACK),
                (false, None, BLUE),
            ] {
                let event = Event::Set(SlotId(0), Input::Bool(is_shown));
                stage
                    .page
                    .step(&[event], &[], stage.surface, &mut Host)
                    .unwrap();
                for turn in 0..2 {
                    let (is_new, asked) = pictured(&mut stage, answer);
                    let waits = is_shown && answer.is_none();
                    assert_eq!(asked, usize::from(is_shown && (turn == 0 || waits)));
                    assert_eq!(stage.scenes.awaits(), waits);
                    assert_eq!(is_new, turn == 0 || waits);
                    if listed {
                        assert_eq!(stage.scenes.lists().len(), 1);
                    } else {
                        assert_eq!(stage.at(50, 50), seen, "{nodes} {is_shown} {turn}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_sample_without_a_level_reads_the_full_picture() {
    let side = 64;
    let pixels: Vec<_> = (0..side * side)
        .map(|i| {
            if (i % side / 2 + i / side / 2) % 2 == 0 {
                RED
            } else {
                GREEN
            }
        })
        .collect();
    let checks = FillPicture::new(side, side, pixels.as_flattened(), true).unwrap();
    let [free, full, reduced] = ["", ", 0", ", 4"].map(|level| {
        let page = format!(
            r#"shader placed """
LOOM_MATERIAL(placed) {{ return half4(inputs.sample0(surface.local.xy + 0.5{level}).rgb, 1); }}
"""
Scene3D({VIEW}, shadows: false, paused: true) {{ Mesh(.box).scale([3.2, 3.2, 1]).rotation([0, 40, 0]).material(.shader("placed", textures: [["asset": "a", "filter": "trilinear"]])) }}.frame(width: 100, height: 100)"#
        );
        let mut stage = Stage::new(&page);
        assert_eq!(pictured(&mut stage, Some(&checks)), (true, 1));
        stage.pixels()
    });
    assert!(full != reduced);
    let other = free
        .chunks(4)
        .zip(full.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(other, 0);
}
