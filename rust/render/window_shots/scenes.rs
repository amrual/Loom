use super::*;
use crate::desktop::media::{loom_image_close, loom_image_create, loom_image_push, named_pictures::{HostPicture, loom_host_page_image_source}};
use safer_ffi::prelude::char_p;

const AHEAD: &str = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])";
const WHOLE: &str = ".frame(width: 200, height: 200)";

fn scene(nodes: &str, arguments: &str) -> String {
    format!("Scene3D(camera: {AHEAD}{arguments}) {{ {nodes} }}")
}

fn shot(body: &str) -> Shot {
    Shown::open(&format!("ZStack {{ {body} }}{WHOLE}"), 200., 200., 1.).shot()
}

fn rect(color: &str, side: u32) -> String {
    format!("Rect().fill(\"{color}\").frame(width: {side}, height: {side})")
}

#[test]
fn glyph_surfaces_use_the_letters_of_their_alphabet() {
    let glyphs = |alphabet: &str| {
        let nodes = format!("Mesh(.box).size(3).material(.glyphs(\"#ffffff\", alphabet: \"{alphabet}\", scale: 5, fill: 0, grain: 0, cutout: 0.3))");
        shot(&(scene(&nodes, ", background: \"#000000\"") + WHOLE))
    };
    let marks = glyphs("#");
    assert_ne!(marks, shot(&rect("#000000", 200)));
    assert_ne!(marks, glyphs("+"));
    assert_eq!(marks, glyphs("#"));
}

#[test]
fn a_scene_keeps_to_its_clip_and_opacity() {
    let red = scene("Mesh(.box).size([20, 20, 1]).material(.unlit(\"#ff0000\"))", "") + ".frame(width: 100, height: 100)";
    for look in ["", ".cornerRadius(50).clip()", ".opacity(0.8)"] {
        let over = |view: &str| shot(&format!("{}; {view}{look}", rect("#ffffff", 200)));
        assert_eq!(over(&red), over(&rect("#ff0000", 100)), "{look}");
    }
}

#[test]
fn a_view_behind_shows_through_a_clear_background() {
    let red = scene("Mesh(.box).size(2).material(.unlit(\"#ff0000\"))", "") + WHOLE;
    let over = |view: &str| shot(&format!("{}; {view}", rect("#00ff00", 200)));
    assert_eq!(over(&red), over(&rect("#ff0000", 100)));
}

fn small(view: &str, pictures: Pictures) -> Shot {
    pictures.show();
    Shown::open(&format!("{view}.frame(width: 64, height: 32)"), 64., 32., 1.).shot()
}

fn glossy(maps: &str) -> String {
    let nodes = format!("Light(.ambient, intensity: 1); Mesh(.plane).size([4, 1, 2]).rotation([90, 0, 0]).material(.gloss({maps}))");
    format!("Scene3D(camera: .ortho(size: 2, position: [0, 0, 10], target: [0, 0, 0]), background: \"#336699\", linear: true) {{ {nodes} }}")
}

#[test]
fn a_picture_lies_on_a_glossy_surface() {
    let two = || Pictures::new().bitmap("two", [2, 1], 1., |x, _| if x == 0 { [0, 0, 0, 255] } else { [255; 4] });
    let halves = small("HStack(spacing: 0) { Rect().fill(\"#000000\").frame(width: 32, height: 32); Rect().fill(\"#ffffff\").frame(width: 32, height: 32) }", two());
    let picture = "[\"asset\": \"two\", \"filter\": \"nearest\"]";
    for maps in [format!("\"#ffffff\", texture: {picture}"), format!("\"#000000\", emissive: {picture}")] {
        assert_eq!(small(&glossy(&maps), two()), halves, "{maps}");
    }
    assert_eq!(small(&glossy("\"#ffffff\", texture: \"lost\""), two()), small("Rect().fill(\"#336699\")", two()));
}

thread_local! { static TWO: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) }; }

extern "C" fn two_of_the_app(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32, _: u64) -> HostPicture {
    TWO.get().map_or(HostPicture { miss: 1, ..HostPicture::default() }, |id| HostPicture { id, borrowed: true, scale: 1., ..HostPicture::default() })
}

#[test]
fn a_picture_of_the_app_lies_on_a_glossy_surface() {
    let id = loom_image_create();
    assert!(loom_image_push(id, 2, 1, Some([0, 0, 0, 255, 255, 255, 255, 255].as_slice().into())));
    let [known, lost] = [("two", Some(id)), ("lost", None)].map(|(name, answer)| {
        TWO.set(answer);
        loom_host_page_image_source(Some(two_of_the_app));
        let texture = format!("\"#ffffff\", texture: [\"asset\": \"resource:{name}.png\", \"filter\": \"nearest\"]");
        let shot = Shown::open(&format!("{}.frame(width: 64, height: 32)", glossy(&texture)), 64., 32., 1.).shot();
        [[0., 0.], [63., 31.], [20., 9.], [40., 25.]].map(|[x, y]| shot.rgb(x, y))
    });
    loom_host_page_image_source(None);
    loom_image_close(id);
    assert_eq!(known, [[0; 3], [255; 3], [0; 3], [255; 3]]);
    assert_eq!(lost, [lost[0]; 4]);
    assert_ne!(lost, known);
}

#[test]
fn a_sheet_of_an_emitter_keeps_its_premultiplied_color() {
    let source = r##"ZStack { Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), paused: true) {
        Emitter3D(image: "sheet", frames: [2, 1], rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)
    }.frame(width: 96, height: 96) }.background("#000000")"##;
    let pictures = Pictures::new().bitmap("sheet", [4, 2], 1., |_, _| [253, 128, 64, 127]);
    pictures.show();
    assert_eq!(Shown::open(source, 96., 96., 1.).at(0.).shot().rgb(48., 48.), [126, 64, 32]);
}
