#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_raster_3d::Renderer;
use loom_render::{
    scene_files::{Files, deliver},
    scene_pictures::{ModelLibrary, ModelResource, ScenePictures, Trust as SceneTrust, demo_model},
};
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    document::decode,
    host::{Kind, NamedBinding},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust, Value},
    page::{Page, Surface},
    session::{Event, Input, Session},
    values::Values,
};
use loom_scene_3d::{DocumentScene, NoPhysics, Rest};
use std::sync::Arc;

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

#[derive(Clone, Debug, PartialEq)]
enum Found {
    Nil,
    Whole(i64),
    Number(f64),
    Text(String),
    List(Vec<Found>),
}

impl Found {
    fn read(values: Values<'_>, value: Value) -> Self {
        match value {
            Value::Null => Self::Nil,
            Value::Int(w) => Self::Whole(w),
            Value::Double(n) => Self::Number(n),
            Value::String(id) => Self::Text(values.string(id).unwrap().to_owned()),
            Value::List(range) => Self::List(
                values
                    .list(range)
                    .unwrap()
                    .iter()
                    .map(|&item| Self::read(values, item))
                    .collect(),
            ),
            _ => panic!("unexpected {value:?}"),
        }
    }

    fn numbers(&self) -> Vec<f64> {
        let Self::List(items) = self else { panic!("{self:?}") };
        items
            .iter()
            .map(|item| match item {
                Self::Number(n) => *n,
                Self::Whole(w) => *w as f64,
                _ => panic!("{item:?}"),
            })
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        let Self::List(items) = self else { panic!("{self:?}") };
        items
            .iter()
            .map(|item| match item {
                Self::Text(s) => s.clone(),
                _ => panic!("{item:?}"),
            })
            .collect()
    }
}

const ACTIONS: [&str; 4] = ["g3d.play", "g3d.stop", "g3d.setSpeed", "g3d.setTime"];

fn hero() -> Arc<ModelResource> {
    ModelLibrary::default()
        .asset("hero.glb", None, Some(&demo_model(false)), SceneTrust::App)
        .unwrap()
}

fn scene_markup(model: &str) -> String {
    format!(
        "Scene3D(camera: .ortho(size: 4, position: [0, 1.5, 10], target: [0, 1.5, 0]), paused: frozen, shadows: false) {{\n    {model}\n}}.frame(width: 96, height: 96)"
    )
}

fn compile(source: &str, trust: Trust) -> Vec<u8> {
    let options = Options {
        trust: match trust {
            Trust::App => loom_compiler::Trust::App,
            Trust::User => loom_compiler::Trust::User,
            Trust::Untrusted => loom_compiler::Trust::Untrusted,
        },
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap_or_else(|e| panic!("{e}\n{source}"))
        .document
        .encoded()
        .unwrap()
}

struct ControlStage {
    page: Page<'static>,
    pictures: ScenePictures,
    surface: Surface,
}

impl ControlStage {
    fn open(body: &str, height: f64, draw_immediately: bool) -> Self {
        let source = format!(
            "import g3d\nstate frozen = false\nstate events = []\nstate _inspect = nil\n\
             on _queries() {{ _inspect = [g3d.clips(\"hero\"), g3d.joints(\"hero\"), g3d.jointPosition(\"hero\", \"x\"), g3d.position(\"hero\"), g3d.time()] }}\n\
             on animationEvent(name, id, clip) {{ events = events + [[name, id, clip]] }}\n\
             on jump() {{ g3d.play(\"hero\", \"jump\", false, 0, 1) }}\n\
             on walk() {{ g3d.play(\"hero\", \"walk\") }}\n\
             on freeze() {{ g3d.stop(\"hero\") }}\n\
             on rate(value) {{ g3d.setSpeed(\"hero\", value) }}\n\
             on seek(value) {{ g3d.setTime(\"hero\", value) }}\n\
             {body}"
        );
        let bytes = compile(&source, Trust::App);
        let surface = Surface {
            viewport: Size { width: 96., height },
            now: 1.,
            ..Surface::default()
        };
        let bindings = ACTIONS.map(|name| NamedBinding {
            name,
            kind: Kind::Action,
            access: Trust::App,
            min_arguments: 1,
            max_arguments: 5,
            replies: &[],
        });
        let page = Page::open_owned(&bytes, Trust::App, &[], &bindings, surface, &mut Host).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.draw_seconds = Some(0.);
        pictures.models.push(("hero.glb".into(), hero()));
        let mut stage = Self { page, pictures, surface };
        if draw_immediately {
            stage.draw();
        }
        stage
    }

    fn session(&self) -> &Session<'static> {
        self.page.snapshot().unwrap().session
    }

    fn slot(&self, name: &str) -> u32 {
        let doc = self.session().document();
        doc.slots
            .iter()
            .position(|slot| doc.constants.string(slot.name) == Some(name))
            .unwrap() as u32
    }

    fn set(&mut self, name: &str, value: Input<'_>) {
        let id = self.slot(name);
        self.page
            .step(&[Event::Set(SlotId(id), value)], &[], self.surface, &mut Host)
            .unwrap();
    }

    fn handle(&mut self, name: &str, args: &[Input<'_>]) {
        self.page
            .step(&[Event::Handler(name, args)], &[], self.surface, &mut Host)
            .unwrap();
    }

    fn draw(&mut self) -> bool {
        self.pictures
            .prepare_frame(&self.page.snapshot().unwrap(), 1., true)
            .unwrap()
    }

    fn advance(&mut self, dt: f64) {
        self.surface.now += dt;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn pixels(&self) -> Vec<u8> {
        self.pictures.images()[0].pixels.to_vec()
    }

    fn top_row(&mut self) -> usize {
        self.draw();
        let pixels = self.pixels();
        let first = (3..pixels.len()).step_by(4).find(|&i| pixels[i] > 0).unwrap();
        first / (96 * 4)
    }

    fn ask(&self, name: &str, args: &[Input<'_>]) -> Found {
        self.session()
            .scene_call(name, args, false, Found::read)
            .unwrap()
    }

    fn tell(&self, name: &str, args: &[Input<'_>]) {
        self.session()
            .scene_call(name, args, true, |_, _| ())
            .unwrap();
    }

    fn joint(&self, name: &str, on: &str) -> Found {
        self.ask("g3d.jointPosition", &[Input::Text(on), Input::Text(name)])
    }

    fn value(&self, name: &str) -> Found {
        let session = self.session();
        Found::read(session.values(), session.state()[self.slot(name) as usize])
    }

    fn events(&self) -> Vec<Vec<String>> {
        let Found::List(items) = self.value("events") else { panic!("events is not a list") };
        items.iter().map(Found::texts).collect()
    }

    fn wants_clock(&self) -> bool {
        self.session().scene_moving()
    }

    fn scene_ids(&self) -> Vec<u64> {
        self.session()
            .instances()
            .iter()
            .filter(|i| i.kind == 24)
            .map(|i| i.identity.0)
            .collect()
    }
}

#[test]
fn jump_starts_at_rest_pauses_resumes_and_finishes_with_both_markers() {
    let mut stage = ControlStage::open(&scene_markup(r#"Model("hero.glb").id("hero")"#), 96., false);
    let standing = stage.top_row();
    assert!(!stage.wants_clock());
    stage.handle("jump", &[]);
    assert!(stage.wants_clock());
    for _ in 0..2 {
        stage.advance(1. / 16.);
    }
    assert_eq!(stage.events(), vec![vec!["takeoff", "hero", "jump"]]);
    stage.handle("rate", &[Input::Int(0)]);
    assert!(stage.draw());
    assert!(!stage.wants_clock());
    assert!(!stage.draw());
    stage.handle("rate", &[Input::Int(2)]);
    assert!(stage.wants_clock());
    for _ in 0..2 {
        stage.advance(1. / 16.);
    }
    assert_eq!(stage.joint("hips", "hero").numbers(), [0., 1.8, 0.]);
    assert!(stage.top_row() < standing - 12);
    for _ in 0..3 {
        stage.advance(1. / 16.);
    }
    assert_eq!(stage.top_row(), standing);
    assert!(!stage.wants_clock());
    assert_eq!(
        stage.events(),
        vec![vec!["takeoff", "hero", "jump"], vec!["land", "hero", "jump"]]
    );
}

#[test]
fn a_handler_inspects_a_model_and_the_next_one_reads_where_it_was_moved() {
    let handler = r#"state clips = []
state joints = []
state hips = []
on preview() {
    g3d.play("hero", "jump", false, 0, 0)
    g3d.setTime("hero", 0.375)
    clips = g3d.clips("hero")
    joints = g3d.joints("hero")
}
on look() { hips = g3d.jointPosition("hero", "hips") }"#;
    let mut stage = ControlStage::open(&format!("{handler}\n{}", scene_markup(r#"Model("hero.glb").id("hero")"#)), 96., true);
    let standing = stage.pixels();
    assert!(!stage.wants_clock());
    stage.handle("preview", &[]);
    assert!(stage.draw());
    assert!(stage.value("clips").texts().iter().any(|clip| clip == "jump"));
    assert!(stage.value("joints").texts().iter().any(|joint| joint == "rightHand"));
    stage.handle("look", &[]);
    assert_eq!(stage.value("hips").numbers(), [0., 1.8, 0.]);
    assert_ne!(stage.pixels(), standing);
    assert!(!stage.wants_clock());
    stage.handle("rate", &[Input::Int(1)]);
    stage.draw();
    assert!(stage.wants_clock());
    stage.handle("freeze", &[]);
    stage.draw();
    assert!(!stage.wants_clock());
}

#[test]
fn a_model_that_jumps_once_reports_both_events_and_comes_to_rest() {
    let mut stage = ControlStage::open(&scene_markup(r#"Model("hero.glb").play("jump", loop: false).id("player")"#), 96., true);
    let standing = stage.top_row();
    assert!(stage.wants_clock());
    let told = ["takeoff", "land"].map(|event| vec![event.to_owned(), "player".into(), "jump".into()]);
    for step in 1..=60 {
        stage.advance(1. / 60.);
        if step == 24 {
            assert_eq!(stage.events(), told[..1]);
            assert!(stage.top_row() < standing - 10);
        }
    }
    assert_eq!(stage.events(), told);
    assert_eq!(stage.top_row(), standing);
    assert!(!stage.wants_clock());
    assert!(!stage.page.snapshot().unwrap().moves_on);
}

#[test]
fn inspection_and_playback_stay_with_the_named_instance() {
    let body = format!(
        "VStack {{\n    {}\n    {}\n}}",
        scene_markup(r#"Model("hero.glb").id("first")"#),
        scene_markup(r#"Model("hero.glb").position([2, 0.5, -1]).scale([2, 2, 2]).id("hero")"#),
    );
    let mut stage = ControlStage::open(&body, 220., true);
    let ids = stage.scene_ids();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(
        stage.ask("g3d.clips", &[Input::Text("hero")]).texts(),
        ["idle", "walk", "run", "jump"]
    );
    let joints = stage.ask("g3d.joints", &[Input::Text("hero")]).texts();
    assert_eq!(joints[0], "root");
    assert!(joints.iter().any(|j| j == "rightHand"));
    assert_eq!(stage.joint("hips", "hero").numbers(), [2., 2.2, -1.]);
    assert_eq!(stage.joint("missing", "hero"), Found::Nil);
    let original = stage.joint("hips", "first").numbers();
    stage.handle("jump", &[]);
    stage.handle("seek", &[Input::Double(0.375)]);
    assert_eq!(stage.joint("hips", "hero").numbers(), [2., 4.1, -1.]);
    assert_eq!(stage.joint("hips", "first").numbers(), original);
    let first = stage.session().mounted_scene(ids[0]).unwrap();
    let second = stage.session().mounted_scene(ids[1]).unwrap();
    assert!(!first.wants_frame(false, false));
    assert!(second.wants_frame(false, false));
}

#[test]
fn inspecting_a_clip_does_not_deliver_its_markers_to_a_replacement_model() {
    for draw_first in [false, true] {
        let mut stage = ControlStage::open(
            &format!(
                "state source = \"hero.glb\"\non probe() {{ let h = g3d.pick(48, 48) }}\n{}",
                scene_markup(r#"Model(source).position([1, 0, 0]).events(["jump": [[0, "ready"]]]).id("hero")"#)
            ),
            96.,
            true,
        );
        if draw_first {
            stage.draw();
        }
        stage.handle("jump", &[]);
        assert_eq!(stage.joint("hips", "hero").numbers()[0], 1.);
        stage.handle("probe", &[]);
        stage.set("source", Input::Text("missing.glb"));
        stage.draw();
        assert_eq!(stage.joint("hips", "hero"), Found::Nil);
        assert!(stage.events().is_empty(), "{draw_first}: {:?}", stage.events());
    }
}

#[test]
fn joint_coordinates_follow_a_hidden_model() {
    let mut stage = ControlStage::open(
        &format!(
            "state x = 2\n{}",
            scene_markup(r#"Model("hero.glb").position([x, 0.5, -1]).scale([2, 2, 2]).visible(false).id("hero")"#)
        ),
        96.,
        true,
    );
    assert_eq!(stage.joint("hips", "hero").numbers(), [2., 2.2, -1.]);
    stage.set("x", Input::Int(3));
    stage.draw();
    assert_eq!(stage.joint("hips", "hero").numbers(), [3., 2.2, -1.]);
}

#[test]
fn seeking_while_paused_moves_an_attachment_without_replaying_skipped_markers() {
    let nodes = r#"Model("hero.glb").events(["jump": [[0, "ready"]]]).id("hero")
    Mesh(.sphere).size(0.1).attach(to: "hero", joint: "rightHand").id("orb")
    Mesh(.sphere).size(0.1).position([1, 0, 0]).attach(to: "orb").id("ring")"#;
    let mut stage = ControlStage::open(&scene_markup(nodes), 96., true);
    let places = |stage: &ControlStage| {
        ["orb", "ring"].map(|id| stage.ask("g3d.position", &[Input::Text(id)]).numbers())
    };
    stage.set("frozen", Input::Bool(true));
    stage.handle("jump", &[]);
    assert!(stage.draw());
    assert!(!stage.wants_clock());
    let standing = stage.pixels();
    stage.advance(0.1);
    stage.handle("freeze", &[]);
    stage.handle("seek", &[Input::Double(0.375)]);
    let hand = stage.joint("rightHand", "hero").numbers();
    assert!(hand[1] > 2.);
    let ring = vec![hand[0] + 1., hand[1], hand[2]];
    let moved = [hand, ring];
    assert_eq!(places(&stage), moved);
    assert!(stage.draw());
    assert_eq!(places(&stage), moved);
    assert_ne!(stage.pixels(), standing);
    stage.set("frozen", Input::Bool(false));
    stage.handle("rate", &[Input::Int(1)]);
    stage.draw();
    assert!(!stage.wants_clock());
    assert_eq!(stage.events(), [["ready", "hero", "jump"]]);
}

#[test]
fn a_query_after_a_command_in_a_paused_scene_sees_the_attached_model_move() {
    let nodes = r#"Model("hero.glb").id("hero")
    Model("hero.glb").attach(to: "hero", joint: "rightHand").id("rider")
    Mesh(.sphere).size(0.1).attach(to: "hero", joint: "rightHand").id("orb")"#;
    let mut stage = ControlStage::open(&scene_markup(nodes), 96., false);
    stage.set("frozen", Input::Bool(true));
    assert!(stage.draw());
    let places = |stage: &ControlStage| {
        let orb = stage.ask("g3d.position", &[Input::Text("orb")]);
        [stage.joint("hips", "rider"), orb].map(|place| place.numbers())
    };
    let resting = places(&stage);
    stage.handle("jump", &[]);
    stage.handle("seek", &[Input::Double(0.375)]);
    let moved = places(&stage);
    assert!(moved[0] != resting[0] && moved[1] != resting[1]);
    assert!(stage.draw());
    assert_eq!(places(&stage), moved);
    assert!(!stage.wants_clock());
    assert!(!stage.draw());
}

#[test]
fn stopping_one_player_leaves_the_other_on_the_same_scene_clock() {
    let mut stage = ControlStage::open(
        &scene_markup(
            r#"Model("hero.glb").id("hero")
            Model("hero.glb").play("walk").id("partner")"#,
        ),
        96.,
        true,
    );
    stage.handle("jump", &[]);
    stage.handle("freeze", &[]);
    assert!(stage.wants_clock());
    for _ in 0..4 {
        stage.advance(1. / 16.);
    }
    assert_eq!(stage.events(), vec![vec!["footstep_left", "partner", "walk"]]);
    stage.tell("g3d.stop", &[Input::Text("partner")]);
    stage.draw();
    assert!(!stage.wants_clock());
}

#[test]
fn reverse_playback_wraps_and_a_cross_fade_keeps_a_still_clip_running_until_it_finishes() {
    let mut stage = ControlStage::open(&scene_markup(r#"Model("hero.glb").id("hero")"#), 96., true);
    stage.handle("walk", &[]);
    stage.handle("seek", &[Input::Double(-0.2)]);
    stage.handle("rate", &[Input::Int(-1)]);
    stage.advance(0.1);
    assert_eq!(stage.events(), vec![vec!["footstep_right", "hero", "walk"]]);
    stage.tell(
        "g3d.play",
        &[
            Input::Text("hero"),
            Input::Text("jump"),
            Input::Bool(false),
            Input::Double(0.125),
            Input::Int(0),
        ],
    );
    stage.advance(1. / 16.);
    stage.draw();
    assert!(stage.wants_clock());
    stage.advance(1. / 16.);
    stage.draw();
    assert!(!stage.wants_clock());
    assert_eq!(stage.events().len(), 1);
}

#[test]
fn unknown_models_clips_and_invalid_values_leave_the_driver_at_rest() {
    let mut stage = ControlStage::open(
        &scene_markup(r#"Model("hero.glb").id("hero"); Model("absent.glb").id("missing")"#),
        96.,
        true,
    );
    stage.tell("g3d.play", &[Input::Text("missing"), Input::Text("jump")]);
    stage.tell("g3d.play", &[Input::Text("hero"), Input::Text("absent")]);
    stage.tell("g3d.setTime", &[Input::Text("hero"), Input::Double(f64::NAN)]);
    stage.tell("g3d.setSpeed", &[Input::Text("hero"), Input::Double(f64::INFINITY)]);
    assert_eq!(stage.ask("g3d.clips", &[Input::Text("missing")]).texts(), Vec::<String>::new());
    assert_eq!(stage.joint("hips", "missing"), Found::Nil);
    assert!(!stage.wants_clock());
    assert!(!stage.draw());
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn triangle_bytes(color: [f32; 4], mesh_count: usize, bad_index: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    let push_u32 = |buf: &mut Vec<u8>, v: u32| buf.extend_from_slice(&v.to_le_bytes());
    let push_f32 = |buf: &mut Vec<u8>, v: f32| buf.extend_from_slice(&v.to_le_bytes());
    for w in [0x334d_4754u32, 2, 1, 0, mesh_count as u32, 0, 0, 0] {
        push_u32(&mut bytes, w);
    }
    for v in [color[0], color[1], color[2], color[3], 0., 1.] {
        push_f32(&mut bytes, v);
    }
    push_u32(&mut bytes, u32::MAX);
    push_u32(&mut bytes, 4);
    push_u32(&mut bytes, 0);
    for _ in 0..mesh_count {
        push_u32(&mut bytes, 3);
        push_u32(&mut bytes, 1);
        push_u32(&mut bytes, 1 | 8);
        push_u32(&mut bytes, 0);
        push_u32(&mut bytes, 4);
        bytes.extend_from_slice(b"face");
        for v in [-1.0f32, -1., 0., 1., -1., 0., 0., 1., 0.] {
            push_f32(&mut bytes, v);
        }
        for v in [0.0f32, 0., 1., 0., 0., 1., 0., 0., 1.] {
            push_f32(&mut bytes, v);
        }
        for idx in [0u32, 1, if bad_index { 3 } else { 2 }] {
            push_u32(&mut bytes, idx);
        }
    }
    bytes
}

fn draw_model(
    trust: SceneTrust,
    resource: Option<Arc<ModelResource>>,
    modifiers: &str,
) -> [u8; 4] {
    let source = format!(
        "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: \"#0000ff\", shadows: false) {{\n    Model(\"driver-model.glb\"){modifiers}.id(\"actor\")\n}}.frame(width: 64, height: 64)"
    );
    let rt = match trust {
        SceneTrust::App => Trust::App,
        SceneTrust::User => Trust::User,
        SceneTrust::Untrusted => Trust::Untrusted,
    };
    let bytes = compile(&source, rt);
    let session = match rt {
        Trust::App => Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), rt).unwrap(),
        _ => Session::open_restricted(&bytes, rt, &[], &[]).unwrap(),
    };
    let root = DocumentScene::containers(&session, 0, None, 4)[0];
    let mut scene = DocumentScene::new(trust);
    if let Some(res) = resource {
        scene.model_resource("driver-model.glb", Some(res)).unwrap();
    }
    let frame = scene
        .frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest)
        .unwrap();
    assert!(!frame.lively);
    let mut renderer = Renderer::default();
    let pixels = renderer.draw(frame.picture, 64, 64).unwrap().pixels;
    assert_eq!(&pixels[..4], &BLUE);
    let mid = (32 * 64 + 32) * 4;
    pixels[mid..mid + 4].try_into().unwrap()
}

#[test]
fn only_app_scenes_without_an_explicit_source_see_global_models() {
    let mut library = ModelLibrary::default();
    let red = Arc::from(triangle_bytes([1., 0., 0., 1.], 1, false));
    let green = triangle_bytes([0., 1., 0., 1.], 1, false);
    library.register("driver-model.glb", Some(red));
    let app_global = library.asset("driver-model.glb", None, None, SceneTrust::App).ok();
    assert_eq!(draw_model(SceneTrust::App, app_global, ""), RED);
    assert!(library.asset("driver-model.glb", Some("explicit"), None, SceneTrust::App).is_err());
    assert_eq!(draw_model(SceneTrust::App, None, ""), BLUE);
    for trust in [SceneTrust::User, SceneTrust::Untrusted] {
        assert_eq!(draw_model(trust, None, ""), BLUE);
    }
    for trust in [SceneTrust::App, SceneTrust::User, SceneTrust::Untrusted] {
        let scoped = library
            .asset("driver-model.glb", Some("other"), Some(&green), trust)
            .unwrap();
        assert_eq!(draw_model(trust, Some(scoped), ""), GREEN);
    }
}

#[test]
fn same_name_in_different_sources_keeps_its_own_geometry_and_material() {
    let mut library = ModelLibrary::default();
    let red = triangle_bytes([1., 0., 0., 1.], 1, false);
    let green = triangle_bytes([0., 1., 0., 1.], 1, false);
    let a = library.asset("driver-model.glb", Some("a"), Some(&red), SceneTrust::App).unwrap();
    let b = library.asset("driver-model.glb", Some("b"), Some(&green), SceneTrust::App).unwrap();
    assert_eq!(draw_model(SceneTrust::App, Some(a.clone()), ""), RED);
    assert_eq!(draw_model(SceneTrust::App, Some(b), ""), GREEN);
    assert_eq!(draw_model(SceneTrust::App, Some(a.clone()), r#".meshes(hide: ["*"], show: ["face"])"#), RED);
    assert_eq!(draw_model(SceneTrust::App, Some(a), r#".meshes(hide: ["face"])"#), BLUE);
}

#[test]
fn reattaching_the_same_tree_uses_the_new_source_and_trust() {
    let mut library = ModelLibrary::default();
    let red = triangle_bytes([1., 0., 0., 1.], 1, false);
    let green = triangle_bytes([0., 1., 0., 1.], 1, false);
    let source = r##"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff", shadows: false) {
        Model("driver-model.glb").id("actor")
    }.frame(width: 64, height: 64)"##;
    let bytes = compile(source, Trust::App);
    let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let root = DocumentScene::containers(&session, 0, None, 4)[0];

    let mut first = DocumentScene::new(SceneTrust::App);
    let a = library.asset("driver-model.glb", Some("a"), Some(&red), SceneTrust::App).unwrap();
    first.model_resource("driver-model.glb", Some(a)).unwrap();
    let f1 = first.frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert_eq!(f1.picture.instances.len(), 1);

    let mut other = DocumentScene::new(SceneTrust::User);
    let b = library.asset("driver-model.glb", Some("b"), Some(&green), SceneTrust::User).unwrap();
    other.model_resource("driver-model.glb", Some(b)).unwrap();
    let f2 = other.frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest).unwrap();
    let mut renderer = Renderer::default();
    let pixels = renderer.draw(f2.picture, 64, 64).unwrap().pixels;
    let mid = (32 * 64 + 32) * 4;
    assert_eq!(&pixels[mid..mid + 4], &GREEN);

    let mut last = DocumentScene::new(SceneTrust::Untrusted);
    let f3 = last.frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert!(f3.picture.instances.is_empty());
    let f1_again = first.frame_session(&session, 1, root, 0., [64.; 2], &mut NoPhysics, &mut Rest).unwrap();
    assert_eq!(f1_again.picture.instances.len(), 1);
}

#[test]
fn marker_at_the_start_of_a_still_animation_is_sent_once() {
    let source = r##"state events = []
on animationEvent(name) { events = events + [[name]] }
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#0000ff", shadows: false) {
    Model("hero.glb").play("walk").speed(0).events(["walk": [[0, "ready"]]]).id("actor")
}.frame(width: 64, height: 64)"##;
    let bytes = compile(source, Trust::App);
    let mut surface = Surface { viewport: Size { width: 64., height: 64. }, now: 1., ..Surface::default() };
    let mut page = Page::open_owned(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let mut pictures = ScenePictures::default();
    pictures.models.push(("hero.glb".into(), hero()));
    for _ in 0..3 {
        pictures.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        assert!(!page.snapshot().unwrap().session.scene_moving());
        surface.now += 1. / 16.;
        page.step(&[], &[], surface, &mut Host).unwrap();
    }
    let session = page.snapshot().unwrap().session;
    let Found::List(events) = Found::read(session.values(), session.state()[0]) else { panic!() };
    assert_eq!(events, vec![Found::List(vec![Found::Text("ready".into())])]);
}

#[test]
fn cached_models_respect_the_trust_limits_of_each_scene() {
    let mut library = ModelLibrary::default();
    let payload = triangle_bytes([1., 0., 0., 1.], 65, false);
    let app = library.asset("driver-model.glb", Some("s"), Some(&payload), SceneTrust::App).unwrap();
    assert_eq!(draw_model(SceneTrust::App, Some(app), ""), RED);
    assert!(library.asset("driver-model.glb", Some("s"), Some(&payload), SceneTrust::Untrusted).is_err());
    assert_eq!(draw_model(SceneTrust::Untrusted, None, ""), BLUE);
    let user = library.asset("driver-model.glb", Some("s"), Some(&payload), SceneTrust::User).unwrap();
    assert_eq!(draw_model(SceneTrust::User, Some(user), ""), RED);
}

#[test]
fn malformed_payloads_never_reach_the_scene() {
    let mut library = ModelLibrary::default();
    let valid = triangle_bytes([1., 0., 0., 1.], 1, false);
    let truncated = valid[..valid.len() - 1].to_vec();
    let invalid = triangle_bytes([1., 0., 0., 1.], 1, true);
    for (i, data) in [Vec::new(), truncated, invalid].into_iter().enumerate() {
        assert!(
            library
                .asset("driver-model.glb", Some(&format!("bad-{i}")), Some(&data), SceneTrust::App)
                .is_err(),
            "case {i}"
        );
    }
}

#[test]
fn walking_model_delivers_each_marker_once_with_the_declared_arguments() {
    let left = ["footstep_left", "actor", "walk"];
    let right = ["footstep_right", "actor", "walk"];
    for count in 1..=3 {
        let params = ["name", "id", "clip"][..count].join(", ");
        let pack = ["name", "id", "clip"][..count].join(", ");
        let source = format!(
            "state events = []\non animationEvent({params}) {{ events = events + [[{pack}]] }}\n\
             Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: \"#0000ff\", shadows: false) {{\n\
             Model(\"hero.glb\").play(\"walk\").id(\"actor\")\n}}.frame(width: 64, height: 64)"
        );
        let bytes = compile(&source, Trust::App);
        let mut surface = Surface { viewport: Size { width: 64., height: 64. }, now: 1., ..Surface::default() };
        let mut page = Page::open_owned(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.draw_seconds = Some(0.);
        pictures.models.push(("hero.glb".into(), hero()));
        pictures.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        assert!(page.snapshot().unwrap().session.scene_moving());
        let first = pictures.images()[0].pixels.to_vec();
        for _ in 0..3 {
            surface.now += 0.1;
            page.step(&[], &[], surface, &mut Host).unwrap();
        }
        pictures.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        assert_ne!(pictures.images()[0].pixels.as_ref(), first.as_slice());
        let read_events = |page: &Page<'_>| -> Vec<Vec<String>> {
            let session = page.snapshot().unwrap().session;
            let Found::List(items) = Found::read(session.values(), session.state()[0]) else { panic!() };
            items.iter().map(Found::texts).collect()
        };
        assert_eq!(read_events(&page), vec![left[..count].to_vec()]);
        for _ in 0..6 {
            surface.now += 0.1;
            page.step(&[], &[], surface, &mut Host).unwrap();
        }
        assert_eq!(read_events(&page), vec![left[..count].to_vec(), right[..count].to_vec()]);
    }
}

#[test]
fn a_letter_that_a_step_brings_shows_in_the_next_picture() {
    fn mask(_: char, [width, height]: [usize; 2], _: bool) -> Option<Vec<u8>> {
        Some(vec![255; width * height])
    }
    let mut stages = [false, true].map(|dust| {
        let nodes = format!(
            r#"Model("rig.glb").position([x, 0, 0]).locomotion(walk: "walk").footIK(["foot_L", "foot_R"], dust: {dust})
            Mesh(.box).size([9, 0.2, 9]).position([0, -0.1, 0])"#
        );
        let mut stage = ControlStage::open(&format!("state x = 0.0\n{}", scene_markup(&nodes)), 96., false);
        let rig = ModelLibrary::default().asset("rig.glb", None, Some(&demo_model(true)), SceneTrust::App);
        stage.pictures.models.push(("rig.glb".into(), rig.unwrap()));
        stage.pictures.glyph_mask = Some(mask);
        stage
    });
    let raised = (0..60).any(|i| {
        let pictures = stages.each_mut().map(|stage| {
            stage.set("x", Input::Double(f64::from(i) * 0.02));
            stage.advance(1. / 60.);
            stage.draw();
            stage.pixels()
        });
        pictures[0] != pictures[1]
    });
    assert!(raised);
}

#[test]
fn two_scenes_ask_once_for_a_model_and_both_show_it() {
    let scene = scene_markup(r#"Model("loaded.glb").id("hero")"#);
    let body = format!("VStack(spacing: 0) {{\n{scene}\n{scene}\n}}");
    let mut stage = ControlStage::open(&body, 192., true);
    let mut files = Files::<()>::default();
    let mut asked = Vec::new();
    let mut show = |asked: &mut Vec<_>| {
        let page = stage.page.snapshot().unwrap();
        files.prepare(
            std::time::Instant::now(),
            &page,
            &mut stage.pictures,
            true,
            || true,
            |name, is_model, request| {
                asked.push((name.to_owned(), is_model, request));
                Some(())
            },
        );
        stage.draw();
        let images = stage.pictures.images().iter();
        images
            .map(|image| {
                image
                    .pixels
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .filter(|&&alpha| alpha > 0)
                    .count()
            })
            .collect::<Vec<_>>()
    };
    for _ in 0..2 {
        assert_eq!(show(&mut asked), [0, 0]);
    }
    let [(name, is_model, request)] = &asked[..] else {
        panic!("asked {} times", asked.len())
    };
    assert_eq!((name.as_str(), is_model), ("loaded.glb", &true));
    assert!(deliver(request, 0, 0, &demo_model(false)));
    let mut again = Vec::new();
    let shown = show(&mut again);
    assert!(
        shown[0] > 200 && shown[0] == shown[1] && again.is_empty(),
        "{shown:?}"
    );
    assert_eq!(stage.pictures.models.len(), 2);
}

#[test]
fn closing_the_overlay_releases_its_picture_and_leaves_the_scene_under_it() {
    let source = r##"
state overlay = true
ZStack(alignment: .topLeading) {
    Scene3D(camera: .perspective(fov: 40, position: [0, 6, 8], target: [0, 0, 0]), background: "#203040", shadows: false) {
        Light(.ambient, intensity: 1)
        Mesh(.plane).size([20, 1, 20]).color("#707070").id("ground")
        Mesh(.box).size(2).color("#ff0000").id("barn")
    }.frame(width: 96, height: 96)
    if overlay {
        Scene3D(camera: .ortho(size: 2, position: [0, 0, 5], target: [0, 0, 0]), shadows: false) {
            Light(.ambient, intensity: 1)
            Mesh(.box).size(1).color("#00ff00").id("tool")
        }.frame(width: 48, height: 48).offset(x: 44, y: 44)
    }
}.frame(width: 96, height: 96)"##;
    let mut stage = ControlStage::open(source, 96., true);
    let both = stage.pictures.raster_bytes();
    let ids = stage.scene_ids();
    assert_eq!(ids.len(), 2);
    let check = |stage: &ControlStage| {
        let [farm, tool] = stage.pictures.images() else {
            panic!()
        };
        assert_ne!(farm.instance, tool.instance);
        assert_eq!(
            (farm.width, farm.height, tool.width, tool.height),
            (96, 96, 48, 48)
        );
        let barn = &farm.pixels[(48 * 96 + 48) * 4..][..4];
        let middle = &tool.pixels[(24 * 48 + 24) * 4..][..4];
        assert!(i32::from(barn[0]) > i32::from(barn[1]) + 40, "{barn:?}");
        assert!(
            i32::from(middle[1]) > i32::from(middle[0]) + 40,
            "{middle:?}"
        );
        assert_eq!(farm.pixels[(4 * 96 + 4) * 4 + 3], 255);
        assert_eq!(tool.pixels[(4 * 48 + 4) * 4 + 3], 0);
        std::sync::Arc::downgrade(&tool.pixels)
    };
    let tool = check(&stage);
    let farm = stage.pixels();
    stage.set("overlay", Input::Bool(false));
    stage.draw();
    assert_eq!(stage.scene_ids(), [ids[0]]);
    assert_eq!(stage.pictures.images().len(), 1);
    assert_eq!(stage.pixels(), farm);
    assert!(tool.upgrade().is_none());
    assert!((1..both).contains(&stage.pictures.raster_bytes()));
    stage.set("overlay", Input::Bool(true));
    stage.draw();
    check(&stage);
    assert_eq!(stage.pictures.raster_bytes(), both);
}

#[test]
fn the_first_four_of_six_scenes_draw_the_same_shared_model() {
    let source = r#"
VStack(spacing: 0) {
    for i in range(6) key i {
        Scene3D(camera: .ortho(size: 4, position: [0, 1.5, 10], target: [0, 1.5, 0]), shadows: false) {
            Model("hero.glb").id("m\(i)")
        }.frame(width: 96, height: 48)
    }
}.frame(width: 96, height: 288)"#;
    let mut stage = ControlStage::open(source, 288., false);
    let initial = Arc::strong_count(&stage.pictures.models[0].1);
    stage.draw();
    let ids = stage.scene_ids();
    assert_eq!(ids.len(), 6);
    let images = stage.pictures.images();
    assert_eq!(images.len(), 4);
    for (image, id) in images.iter().zip(&ids) {
        assert_eq!(
            stage.session().instances()[image.instance as usize]
                .identity
                .0,
            *id
        );
        assert!(image.pixels.chunks_exact(4).any(|p| p[3] != 0));
    }
    assert_eq!(stage.pictures.models.len(), 1);
    assert_eq!(Arc::strong_count(&stage.pictures.models[0].1), initial + 4);
}
