use super::{stage::*, *};

const ART: &str = r##"
pixels tiles(palette: ["g": "#4caf50", "d": "#795548", "s": "#9e9e9e", "y": "#ffeb3b"], size: [32, 8], data: """
gggggggg dddddddd ssssssss yyyyyyyy
gggggggg dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
dddddddd dddddddd ssssssss yyyyyyyy
""")
pixels heroArt(palette: ["r": "#e53935", "b": "#1e88e5"], size: [16, 8], data: """
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
rrrrrrrr bbbbbbbb
""")
spritesheet hero(image: "heroArt", frame: 8, clips: [
    "idle": ["frames": [0], "fps": 0],
    "run": ["frames": [0, 1], "fps": 10, "events": ["0": "run-start", "1": "step"]],
    "jump": ["frames": [1]],
    "fall": ["frames": [0]]
])
"##;

const LEVEL: &str = r##"
tilemap level(tileset: "tiles", tile: 8, legend: ["#": 0, "=": 2, "/": 1, "^": 3], collision: ["#": .solid, "=": .oneWay, "/": .slopeRight], triggers: ["^": "spikes"], markers: ["@": "spawn"], data: """
........................................
........................................
........................................
........................................
..........====..........................
........................................
.@...........................^^.........
...................../##################
########......########################..
########################################
""")
"##;

fn opened(source: &str, width: f64, height: f64) -> Stage {
    stage(source, Trust::App, width, height)
}

fn platformer(tail: &str) -> String {
    let start = r#"
import p2d
state ticks = 0
state hits = 0
on fixedTick(dt) { ticks += 1 }
on sensor(a, b) { if a == "spikes" { hits += 1 } }
"#;
    let world = r#"
Physics(gravity: [0, 900], bounds: false, tickHz: 60, layers: ["hero", "ground"], world: [320, 80]) {
    Tilemap("level", scale: 1, layer: "ground").id("map")
    Rectangle().frame(width: 10, height: 10).offset(x: 100, y: 0).body(.dynamic).id("box")
    Sprite("hero").offset(x: 12, y: 20).body(.platformer, layer: "hero", collidesWith: ["ground"], speed: 80, jumpHeight: 20).id("hero")
}.frame(width: 320, height: 80)
"#;
    [ART, LEVEL, start, tail, world].concat()
}

fn game(tail: &str) -> Stage {
    opened(&platformer(tail), 320., 160.)
}

fn place(page: &mut Stage, id: &str, x: i64, y: i64) {
    page.act("p2d.place", &[Input::Text(id), Input::Int(x), Input::Int(y), Input::Int(0)]);
    page.act("p2d.velocity", &[Input::Text(id), Input::Int(0), Input::Int(0)]);
}

fn walk(page: &mut Stage, speed: i64, jump: bool) {
    page.act("p2d.input", &[Input::Text("hero"), Input::Int(speed), Input::Bool(jump)]);
}

fn hero(page: &Stage, field: &str) -> Is {
    page.ask("p2d.controller", &[Input::Text("hero")]).field(field).clone()
}

fn pictures(page: &Stage) -> usize {
    page.scene(|scene| scene.game_picture_stats().0)
}

fn ray(page: &Stage, x: i64, to: i64) -> Is {
    page.ask("p2d.raycast", &[x, 0, x, to].map(Input::Int))
}

fn tile(page: &Stage, x: i64, y: i64) -> Is {
    page.ask("p2d.tile", &[x, y].map(Input::Int))
}

fn time(page: &Stage) -> f64 {
    page.ask("p2d.time", &[]).number()
}

fn wakes(page: &Stage) -> bool {
    page.scene(|scene| scene.next_wake().is_some())
}

const DESKTOP_ART: &str = r##"
import p2d
state picked = 0
on tile(x, y, gid) { p2d.setTile(x, y, gid) }
on checkTile(x, y) { picked = p2d.tile(x, y) }
pixels heroArt(palette: ["r": "#ff0000", "b": "#0000ff", "g": "#00ff00"], size: [4, 2], data: "rbgg rbgg")
pixels tiles(palette: ["g": "#00ff00", "y": "#ffff00"], size: [4, 2], data: "ggyy ggyy")
spritesheet hero(image: "heroArt", frame: 2, clips: ["idle": ["frames": [0], "fps": 0], "walk": ["frames": [0, 1], "fps": 10], "hop": ["frames": [1], "fps": 10, "loop": false], "turn": ["frames": [0, 1], "fps": 2, "loop": false]])
tilemap level(tileset: "tiles", tile: 2, legend: ["#": 0, "=": 1], collision: ["#": .solid], data: "#=\n..\n##")
"##;

fn desktop_world(children: &str, arguments: &str) -> String {
    format!("Physics(gravity: [0, 0], bounds: false{arguments}) {{ {children} }}.frame(width: 160, height: 120)")
}

fn game_picture(page: &Stage, size: [f64; 2], scale: f32) -> Vec<u8> {
    use loom_render::{Frame, list::Surface, scene_drawing::SceneDrawing, software::paint};
    let [width, height] = size;
    let snapshot = page.page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let drawing = SceneDrawing::new(scene, Frame { width, height, ..Frame::default() }, &(), snapshot.display).unwrap();
    let surface = Surface { width: width as f32, height: height as f32, scale, effects: true };
    paint(surface, drawing.list(), &drawing.content).unwrap().bgra().to_vec()
}

#[test]
fn panning_reuses_a_chunk_until_a_zoom_or_tile_change_needs_a_redraw() {
    let map = desktop_world(r#"Tilemap("level", scale: 10.3).id("map")"#, ", camera: .fixed(at: [x, 60], zoom: zoom)");
    let mut page = opened(&format!("{DESKTOP_ART}state x = 80\nstate zoom = 1\n{map}"), 160., 120.);
    let draws = |page: &Stage| page.scene(|scene| scene.game_picture_stats().1);
    assert_eq!(draws(&page), 1);
    for step in 1..=40 {
        page.set("x", Input::Double(80. - f64::from(step) * 0.37));
    }
    assert_eq!(draws(&page), 1);
    for step in 1..=20 {
        page.set("zoom", Input::Double(1. + f64::from(step) * 0.01));
    }
    assert_eq!(draws(&page), 1);
    page.run(6, 60.);
    assert_eq!(draws(&page), 2);
    page.handle("tile", &[5, 5, 2].map(Input::Int));
    page.run(6, 60.);
    assert_eq!(draws(&page), 3);
}

#[test]
fn editing_earlier_chunks_does_not_starve_the_last_one() {
    let tiles = format!(r##"tilemap wide(tileset: "tiles", tile: 1, columns: 4, legend: ["#": 0], data: "{}")"##, "#".repeat(112));
    let map = desktop_world(r#"Tilemap("wide")"#, "");
    let mut page = opened(&format!("{DESKTOP_ART}{tiles}\n{map}"), 160., 120.);
    let draws = |page: &Stage| page.scene(|scene| scene.game_picture_stats().1);
    let edit = |page: &mut Stage, count, gid| {
        for chunk in 0..count {
            page.page.session().scene_call("p2d.setTile", &[16 * chunk, 0, gid].map(Input::Int), true, |_, _| ()).unwrap();
        }
        page.tick(1. / 60.);
    };
    assert_eq!(draws(&page), 7);
    edit(&mut page, 7, 3);
    assert_eq!(draws(&page), 13);
    assert_eq!(tile(&page, 96, 0), Is::Int(3));
    edit(&mut page, 6, 1);
    assert_eq!(draws(&page), 19);
    assert_eq!(&game_picture(&page, [160., 120.], 1.)[96 * 4..97 * 4], &[0, 255, 255, 255]);
    page.run(6, 60.);
    assert!(!wakes(&page));
}

#[test]
fn a_game_at_rest_asks_for_no_frame_and_leaves_no_picture_behind() {
    let map = desktop_world(r#"Tilemap("level", scale: 10); Sprite("hero", clip: clip).offset(x: 60, y: 40)"#, "");
    let mut page = opened(&format!("{DESKTOP_ART}state shown = true\nstate clip = \"idle\"\nVStack {{ if shown {{ {map} }}; Physics(bounds: false) {{ Rect().frame(width: 1, height: 1) }}.frame(width: 1, height: 1) }}"), 160., 120.);
    page.run(12, 60.);
    assert_eq!((pictures(&page), wakes(&page)), (2, false));
    page.set("clip", Input::Text("walk"));
    assert!(wakes(&page));
    page.run(18, 60.);
    assert_eq!(pictures(&page), 3);
    page.set("clip", Input::Text("idle"));
    page.run(6, 60.);
    assert!(!wakes(&page));
    page.set("shown", Input::Bool(false));
    assert_eq!((pictures(&page), wakes(&page)), (0, false));
}

#[test]
fn split_chunks_redraw_only_the_visible_changed_parts() {
    let source = format!(r#"{DESKTOP_ART}
        state zoom = 1
        state left = 0
        Physics(gravity: [0, 0], bounds: false) {{
            ZStack(align: .topLeading) {{ Tilemap("level").id("map") }}
                .frame(width: 32, height: 32).scale(x: zoom, y: 1).offset(x: 16 * (zoom - 1) - left)
        }}.frame(width: 8192, height: 32).clip()
    "#);
    let mut page = opened(&source, 8192., 32.);
    let stats = |page: &Stage| page.scene(|scene| scene.game_picture_stats());
    let initial = stats(&page).1;
    for (zoom, left, gid, drawn, pending) in [
        (256, 0, None, 8, false), (256, 0, Some(2), 14, true), (256, 0, Some(1), 20, true),
        (256, 6145, None, 20, false), (128, 0, None, 24, false), (256, 0, None, 26, false), (256, 0, None, 26, false),
    ] {
        if let Some(gid) = gid {
            page.page.session().scene_call("p2d.setTile", &[0, 0, gid].map(Input::Int), true, |_, _| ()).unwrap();
        }
        use loom_runtime::model::SlotId;
        let edits = [Event::Set(SlotId(1), Input::Int(zoom)), Event::Set(SlotId(2), Input::Int(left))];
        page.surface.now += 1. / 60.;
        page.step(&edits);
        assert_eq!((stats(&page).1 - initial, stats(&page).2), (drawn, pending), "{zoom} {left} {gid:?}");
    }
}

#[test]
fn a_game_has_its_map_its_marks_and_a_hero_that_lands() {
    let source = r#"
import p2d
state lands = 0
on land(id, speed) { lands += 1 }
Physics(gravity: [0, 900], bounds: false, layers: ["hero", "ground", "coin"], world: [320, 80]) {
    Tilemap("level", scale: 1, layer: "ground").id("map")
    Sprite("hero").offset(x: 12, y: 20).body(.platformer, layer: "hero", collidesWith: ["ground", "coin"], speed: 80, jumpHeight: 20).id("hero")
}.frame(width: 320, height: 80)
"#;
    let mut page = opened(&[ART, LEVEL, source].concat(), 320., 160.);
    let map = page.frame("map");
    assert_eq!((map.width, map.height), (320., 80.));
    let objects = page.ask("p2d.objects", &[]);
    assert_eq!(objects.list().len(), 1);
    assert_eq!(objects.list()[0].field("x").number(), 8.);
    assert_eq!((page.bodies(), pictures(&page)), (4, 4));
    page.run(120, 60.);
    assert_eq!(hero(&page, "grounded"), Is::Bool(true));
    close(page.body("hero", "y"), 64. - 4. - 0.5, 0.6);
    assert_eq!(page.state("lands"), Is::Int(1));
    assert_eq!(pictures(&page), 4);
}

#[test]
fn a_game_plays_the_same_at_60_and_120_frames() {
    let play = |hz: usize| {
        let mut page = game("");
        let mut trace = Vec::new();
        for frame in 0..4 * hz {
            let ms = (frame as f64 / hz as f64 * 1000.).round() as i64;
            walk(&mut page, i64::from(ms < 3500), (500..700).contains(&(ms % 1000)));
            page.tick(1. / hz as f64);
            if frame % (hz / 10) == hz / 10 - 1 {
                trace.push(page.place("hero"));
            }
        }
        (trace, page.place("box"), page.steps(), page.state("ticks"))
    };
    let slow = play(60);
    assert_eq!(slow, play(120));
    assert_eq!(slow.3, Is::Int(240));
    let last = slow.0.last().unwrap();
    assert!(last[0] > 150.);
    assert!(slow.0.iter().any(|place| place[1] < last[1]));
}

#[test]
fn a_stopped_sprite_asks_for_no_frames_until_its_speed_changes() {
    let source = r#"
import p2d
state rate = 0
state frame = 0
on spriteEvent(name, id, clip) { frame = name == "step" ? 1 : 0 }
Physics(bounds: false) {
    Sprite("hero", clip: "run", speed: rate).id("s")
}.frame(width: 100, height: 100)
"#;
    let mut page = opened(&[ART, source].concat(), 320., 160.);
    assert_eq!((pictures(&page), wakes(&page)), (1, false));
    page.tick(0.11);
    assert_eq!(page.state("frame"), Is::Int(0));
    page.set("rate", Input::Int(1));
    assert_eq!((pictures(&page), wakes(&page)), (1, true));
    page.tick(0.11);
    page.tick(1. / 60.);
    assert_eq!(page.state("frame"), Is::Int(1));
    page.set("rate", Input::Int(0));
    assert_eq!((pictures(&page), wakes(&page)), (2, false));
}

#[test]
fn a_game_pauses_and_runs_at_half_speed() {
    let source = platformer("state held = false\nstate speed = 1")
        .replace("Physics(gravity:", "Physics(paused: held, timeScale: speed, gravity:");
    let mut page = opened(&source, 320., 160.);
    page.run(60, 60.);
    let steps = page.steps();
    page.set("held", Input::Bool(true));
    let before = page.place("box");
    page.run(30, 60.);
    assert_eq!((page.steps(), page.place("box")), (steps, before));
    page.set("held", Input::Bool(false));
    page.set("speed", Input::Double(0.5));
    page.run(60, 60.);
    assert_eq!(page.steps() - steps, 60);
    assert_eq!(page.state("ticks"), Is::Int(90));
    close(time(&page), 1.5, 1e-6);
}

#[test]
fn a_page_sets_the_speed_of_time_and_stops_it() {
    let mut page = opened(
        r#"
import p2d
state scale = 0.25
Physics(gravity: [0, 900], timeScale: scale) {
    Rectangle().frame(width: 10, height: 10).body(.dynamic).id("a")
}.frame(width: 200, height: 400)
"#,
        320.,
        160.,
    );
    page.run(60, 60.);
    assert_eq!(page.steps(), 30);
    page.set("scale", Input::Double(0.));
    let y = page.body("a", "y");
    page.run(30, 60.);
    assert_eq!(page.body("a", "y"), y);
}

#[test]
fn the_time_of_a_game_goes_on_when_its_step_rate_changes() {
    let mut page = opened(
        r#"
import p2d
state rate = 120
state ticks = 0
on fixedTick(dt) { ticks += 1 }
Physics(gravity: [0, 0], bounds: false, hz: rate) {
    Circle().frame(width: 16, height: 16).body(.dynamic)
}.frame(width: 100, height: 100)
"#,
        320.,
        160.,
    );
    page.run(60, 60.);
    close(time(&page), 1., 1e-6);
    page.set("rate", Input::Int(60));
    assert_eq!(page.steps(), 120);
    close(time(&page), 1., 1e-6);
    page.run(30, 60.);
    close(time(&page), 1.5, 1e-6);
    page.set("rate", Input::Int(120));
    assert_eq!(page.steps(), 150);
    close(time(&page), 1.5, 1e-6);
    page.run(30, 60.);
    assert_eq!(page.steps(), 210);
    close(time(&page), 2., 1e-6);
}

#[test]
fn bodies_and_sensors_meet_only_the_layers_they_name() {
    let mut page = opened(
        r#"
import p2d
state touched = ""
on sensor(a, b) { touched = touched + a + ":" + b + ";" }
Physics(gravity: [0, 900], bounds: false, layers: ["player", "enemy", "ground"]) {
    Rectangle().frame(width: 200, height: 20).offset(x: 0, y: 180).body(.static, layer: "ground").id("floor")
    Rectangle().frame(width: 10, height: 10).offset(x: 20, y: 0).body(.dynamic, layer: "player", collidesWith: ["ground"]).id("p")
    Rectangle().frame(width: 10, height: 10).offset(x: 20, y: 40).body(.dynamic, layer: "enemy", collidesWith: ["ground"]).id("e")
    Rectangle().frame(width: 10, height: 10).offset(x: 120, y: 0).body(.dynamic, layer: "enemy", collidesWith: []).id("ghost")
    Rectangle().frame(width: 40, height: 40).offset(x: 0, y: 140).body(.sensor, layer: "ground", collidesWith: ["enemy"]).id("zone")
}.frame(width: 200, height: 200)
"#,
        320.,
        160.,
    );
    page.run(120, 60.);
    close(page.body("p", "y"), 175., 1.);
    close(page.body("e", "y"), 175., 1.);
    assert!(page.body("ghost", "y") > 200.);
    let Is::Text(touched) = page.state("touched") else { panic!() };
    assert!(touched.contains("zone:e") && !touched.contains("zone:p"), "{touched}");
    let player = [Input::Text("player")];
    for (layer, id) in [(Input::List(&player), "p"), (Input::Text("ground"), "floor")] {
        let way = [Input::Int(25), Input::Int(-50), Input::Int(25), Input::Int(300), layer];
        assert_eq!(page.ask("p2d.raycast", &way).field("id"), &Is::text(id));
    }
}

#[test]
fn a_layer_that_no_list_names_stays_itself_when_the_settings_change() {
    let mut page = opened(
        r#"
import p2d
state slow = false
state ticks = 0
on fixedTick(dt) { ticks += 1 }
Physics(gravity: [0, 0], bounds: false, timeScale: slow ? 0.5 : 1) {
    Rectangle().frame(width: 20, height: 100).offset(x: 50, y: 0).body(.static, layer: "wall").id("wall")
    Rectangle().frame(width: 20, height: 100).offset(x: 120, y: 0).body(.static, layer: "door").id("door")
}.frame(width: 200, height: 100)
"#,
        320.,
        160.,
    );
    let way = [Input::Int(0), Input::Int(50), Input::Int(200), Input::Int(50), Input::Text("door")];
    assert_eq!(page.ask("p2d.raycast", &way).field("id"), &Is::text("door"));
    page.set("slow", Input::Bool(true));
    page.run(60, 60.);
    assert_eq!(page.steps(), 60);
    assert_eq!(page.state("ticks"), Is::Int(30));
    assert_eq!(page.ask("p2d.raycast", &way).field("id"), &Is::text("door"));
}

#[test]
fn a_map_has_solid_and_thin_tiles_and_takes_edits() {
    let mut page = game("");
    assert_eq!((pictures(&page), page.bodies()), (4, 5));
    assert_eq!((tile(&page, 4, 68), tile(&page, 4, 4)), (Is::Int(1), Is::Int(0)));
    let ground = |page: &Stage, x| ray(page, x, 80).field("y").number();
    close(ground(&page, 84), 32., 0.5);
    close(ground(&page, 60), 64., 0.5);
    page.act("p2d.setTile", &[60, 68, 0].map(Input::Int));
    assert_eq!(tile(&page, 60, 68), Is::Int(0));
    close(ground(&page, 60), 72., 0.5);
    page.act("p2d.setTile", &[60, 68, 1].map(Input::Int));
    close(ground(&page, 60), 64., 0.5);
    assert_eq!(page.ask("p2d.objects", &[Input::Text("spawn")]).list().len(), 1);
}

#[test]
fn a_removed_map_leaves_the_triggers_of_the_other_maps() {
    let source = r##"
import p2d
tilemap first(tileset: "tiles", tile: 8, legend: ["^": 3], triggers: ["^": "door"], data: "^..")
tilemap second(tileset: "tiles", tile: 8, legend: ["^": 3], triggers: ["^": "spikes"], data: ".^.")
tilemap third(tileset: "tiles", tile: 8, legend: ["^": 3], triggers: ["^": "lava"], data: "..^")
state showFirst = true
state touched = ""
on sensor(a, b) { touched = touched + a + ";" }
Physics(gravity: [0, 0], bounds: false) {
    if showFirst { Tilemap("first") }
    Tilemap("second")
    Tilemap("third")
    Rectangle().frame(width: 4, height: 4).offset(x: 100, y: 0).body(.dynamic).id("box")
}.frame(width: 24, height: 8)
"##;
    let mut page = opened(&[ART, source].concat(), 320., 160.);
    assert_eq!(page.bodies(), 4);
    page.set("showFirst", Input::Bool(false));
    assert_eq!(page.bodies(), 3);
    for (x, touched) in [(12, "spikes;"), (20, "spikes;lava;")] {
        place(&mut page, "box", x, 4);
        page.run(6, 60.);
        assert_eq!(page.state("touched"), Is::text(touched));
    }
}

#[test]
fn a_hero_climbs_the_slope_and_meets_the_spikes() {
    let mut page = game("");
    place(&mut page, "hero", 150, 52);
    let mut top = 100_f64;
    for _ in 0..360 {
        walk(&mut page, 1, false);
        page.tick(1. / 60.);
        top = top.min(page.body("hero", "y"));
    }
    assert!(top < 56., "{top}");
    assert!(page.state("hits").number() >= 1.);
    assert!(matches!(hero(&page, "grounded"), Is::Bool(_)));
}

#[test]
fn a_thin_tile_lets_the_hero_through_from_below_and_on_request() {
    let mut page = game("");
    place(&mut page, "hero", 96, 52);
    page.run(60, 60.);
    close(page.body("hero", "y"), 72. - 4., 1.);
    page.act("p2d.velocity", &[Input::Text("hero"), Input::Int(0), Input::Int(-350)]);
    let mut top = 100_f64;
    for _ in 0..150 {
        page.tick(1. / 60.);
        top = top.min(page.body("hero", "y"));
    }
    assert!(top < 32., "{top}");
    close(page.body("hero", "y"), 32. - 4., 1.);
    assert_eq!(hero(&page, "grounded"), Is::Bool(true));
    page.act("p2d.input", &[Input::Text("hero"), Input::Int(0), Input::Bool(true), Input::Bool(true)]);
    page.run(40, 60.);
    assert!(page.body("hero", "y") > 40.);
}

#[test]
fn the_clips_of_a_sprite_follow_its_controller_and_send_events() {
    let source = platformer(
        r#"
state steps = 0
state active = ""
on spriteEvent(name, id, clip) {
    active = clip
    if name == "step" { steps += 1 }
}
"#,
    )
    .replace(r#""idle": ["frames": [0]"#, r#""idle": ["frames": [0], "events": ["0": "still"]"#)
    .replace(r#""jump": ["frames": [1]"#, r#""jump": ["frames": [1], "events": ["0": "air"]"#);
    let mut page = opened(&source, 320., 160.);
    page.run(40, 60.);
    assert_eq!(page.state("active"), Is::text("idle"));
    for _ in 0..60 {
        walk(&mut page, 1, false);
        page.tick(1. / 60.);
    }
    assert_eq!(page.state("active"), Is::text("run"));
    assert!(page.state("steps").number() >= 4.);
    page.act("p2d.play", &[Input::Text("hero"), Input::Text("jump")]);
    page.tick(1. / 60.);
    assert_eq!(page.state("active"), Is::text("jump"));
}

#[test]
fn a_named_clip_sends_the_event_of_its_first_frame() {
    let source = r#"
import p2d
state ended = ""
state active = ""
on spriteEvent(name, id, clip) { active = clip }
on spriteEnd(id, clip) { ended = clip }
Physics(bounds: false) {
    Sprite("hero", clip: "jump").id("s")
}.frame(width: 100, height: 100)
"#;
    let art = ART.replace(r#""jump": ["frames": [1]"#, r#""jump": ["frames": [1], "events": ["0": "air"]"#);
    let mut page = opened(&[&art, source].concat(), 320., 160.);
    assert_eq!(pictures(&page), 1);
    assert_eq!(page.scene(|scene| scene.pixels.len()), 1);
    page.tick(1. / 60.);
    assert_eq!(page.state("active"), Is::text("jump"));
}

#[test]
fn the_first_event_of_a_clip_comes_before_the_next_frame() {
    let mut page = game("state events = []\non spriteEvent(name, id, clip) { events.append(name) }");
    page.run(40, 60.);
    assert_eq!(hero(&page, "state"), Is::text("idle"));
    assert_eq!(page.state("events"), Is::List(vec![]));
    walk(&mut page, 1, false);
    page.run(3, 60.);
    assert_eq!(hero(&page, "state"), Is::text("run"));
    assert_eq!(page.state("events"), Is::texts(&["run-start"]));
    page.run(5, 60.);
    assert_eq!(page.state("events"), Is::texts(&["run-start", "step"]));
}

fn camera(page: &Stage, id: &str) -> [f64; 3] {
    let identity = page.identity(id).unwrap();
    page.scene(|scene| scene.body_camera(identity)).unwrap()
}

#[test]
fn bodies_and_plain_views_are_drawn_where_the_camera_shows_them() {
    let mut page = opened(
        r##"
Physics(bounds: false, camera: .fixed(at: [600, 50])) {
    Rectangle().fill("#ff0000").frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static).id("bell")
    Rectangle().fill("#ff0000").frame(width: 10, height: 10).offset(x: 615, y: 65).id("lamp")
}.frame(width: 200, height: 100).id("world")
"##,
        200.,
        100.,
    );
    page.run(2, 60.);
    let world = page.frame("world");
    for (id, x, y) in [("bell", 100., 50.), ("lamp", 120., 70.)] {
        let [drawn_x, drawn_y] = page.drawn(id);
        close(drawn_x, world.x + x, 0.6);
        close(drawn_y, world.y + y, 0.6);
    }
}

fn seen(page: &Stage, id: &str, x: f64) -> f64 {
    let [shift, _, zoom] = camera(page, id);
    (x - shift) / zoom
}

#[test]
fn a_point_of_the_view_is_found_through_the_camera() {
    let mut page = opened(
        r#"
import p2d
Physics(gravity: [0, 0], bounds: false, world: [1000, 200], camera: .follow("hero", smoothing: 0, deadZone: [20, 20])) {
    Rectangle().frame(width: 10, height: 10).offset(x: 45, y: 45).body(.kinematic).id("hero")
    Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static).id("far")
}.frame(width: 200, height: 100).id("world")
"#,
        200.,
        100.,
    );
    page.run(2, 60.);
    place(&mut page, "hero", 600, 150);
    page.run(3, 60.);
    assert_eq!(page.ask("p2d.pointQuery", &[600, 50].map(Input::Int)), Is::text("far"));
    close(seen(&page, "world", 110.), 600., 0.6);
}

#[test]
fn a_follow_camera_keeps_the_last_view_until_the_new_target_appears() {
    let mut page = stage(
        r##"
state next = false
state ready = false
Physics(bounds: false, camera: .follow(next ? "ball" : "hero", zoom: 2), tickHz: 15) {
    Rectangle().fill("#ff0000").frame(width: 10, height: 10).offset(x: 135, y: 45).body(.static).id("hero")
    if ready {
        Rectangle().fill("#00ff00").frame(width: 10, height: 10).offset(x: 295, y: 45).id("ball")
    }
}.frame(width: 200, height: 100).id("world")
"##,
        Trust::Untrusted,
        200.,
        100.,
    );
    page.run(2, 15.);
    close(page.drawn("hero")[0], 100., 0.01);
    page.set("next", Input::Bool(true));
    close(page.drawn("hero")[0], 100., 0.01);
    assert_eq!(camera(&page, "world")[2], 2.);
    page.set("ready", Input::Bool(true));
    close(page.drawn("ball")[0], 100., 0.01);
}

#[test]
fn a_camera_keeps_its_point_in_the_middle_of_a_resized_view() {
    for paused in [true, false] {
        let mut page = opened(
            &format!(
                r#"
state w = 200
HStack {{
    Physics(paused: {paused}, bounds: false, camera: .fixed(at: [600, 50])) {{
        Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static)
    }}.frame(width: w, height: 100).id("world")
}}
"#
            ),
            400.,
            100.,
        );
        for width in [200., 400., 120.] {
            page.set("w", Input::Double(width));
            page.run(2, 60.);
            let shown = page.ask("p2d.camera", &[]);
            assert_eq!(shown.field("w").number(), width);
            close(-shown.field("x").number(), width / 2. - 600., 0.6);
            close(seen(&page, "world", width / 2.), 600., 0.6);
        }
    }
}

#[test]
fn an_idle_camera_moves_to_a_new_point_inside_its_world() {
    for paused in [true, false] {
        let mut page = opened(
            &format!(
                r#"
state x = 0
Physics(paused: {paused}, bounds: false, world: [1000, 1000], camera: .fixed(at: [x, 500])) {{
    Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static)
}}.frame(width: 200, height: 200)
"#
            ),
            200.,
            200.,
        );
        page.run(2, 60.);
        let center = |page: &Stage| {
            let shown = page.ask("p2d.camera", &[]);
            ["x", "y"].map(|name| shown.field(name).number() + 100.)
        };
        assert_eq!(center(&page), [100., 500.], "{paused}");
        for (x, shown) in [(600., 600.), (2000., 900.), (-50., 100.)] {
            page.set("x", Input::Double(x));
            if !paused {
                assert!(page.running(), "the camera must move to {shown}");
                page.run(180, 60.);
            }
            close(center(&page)[0], shown, 0.6);
        }
    }
}

#[test]
fn the_camera_moves_presses_with_the_views() {
    let mut page = opened(
        r##"
state taps = 0
state fixed = 0
ZStack(align: .topLeading) {
    Physics(gravity: [0, 0], bounds: false, camera: .fixed(at: [500, 300], zoom: 2)) {
        Rectangle().fill("#ff0000").frame(width: 20, height: 20).offset(x: 500, y: 300).onTap { taps += 1 }.id("card")
        Rectangle().fill("#ff0000").frame(width: 20, height: 20).offset(x: 460, y: 290).body(.dynamic, drag: true).id("ball")
    }.frame(width: 160, height: 120).id("world")
    Rectangle().fill("#0000ff").frame(width: 60, height: 20).onTap { fixed += 1 }
}.frame(width: 160, height: 120)
"##,
        160.,
        120.,
    );
    page.run(2, 60.);
    assert_eq!(page.drawn("card"), [100., 80.]);
    for (x, y, taps, fixed) in [(118., 98., 1, 0), (125., 98., 1, 0), (78., 98., 1, 0), (10., 10., 1, 1)] {
        page.tap(x, y);
        assert_eq!([page.state("taps"), page.state("fixed")], [taps, fixed].map(Is::Int), "{x} {y}");
    }
    let [x, y] = page.drawn("ball");
    close(x, 20., 0.001);
    close(y, 60., 0.001);
    assert!(page.pointer(4, [x, y]));
    page.pointer(5, [60., 60.]);
    page.run(60, 60.);
    close(page.drawn("ball")[0], 60., 6.);
    page.pointer(6, [60., 60.]);
}

#[test]
fn a_page_without_its_camera_shows_and_presses_the_plain_view() {
    let mut page = opened(
        r##"
import p2d
state cameraOn = true
state taps = 0
Physics(bounds: false, camera: cameraOn ? .fixed(at: [140, 50], zoom: 2) : nil) {
    Rectangle().fill("#ff0000").frame(width: 10, height: 10).offset(x: 135, y: 45).id("target").onTap { taps += 1 }
}.frame(width: 200, height: 100).id("world")
"##,
        200.,
        100.,
    );
    page.run(2, 60.);
    let world = page.identity("world").unwrap();
    let presses = |page: &mut Stage, x: f64| {
        let before = page.state("taps");
        page.tap(x, 50.);
        page.state("taps") != before
    };
    assert_eq!(camera(&page, "world")[2], 2.);
    assert_eq!(page.drawn("target")[0], 100.);
    assert!(presses(&mut page, 100.));
    page.set("cameraOn", Input::Bool(false));
    assert_eq!(page.scene(|scene| scene.body_camera(world)), None);
    assert_eq!(page.drawn("target")[0], 140.);
    assert!(presses(&mut page, 140.));
    assert!(!presses(&mut page, 100.));
    page.set("cameraOn", Input::Bool(true));
    page.run(2, 60.);
    assert_eq!(camera(&page, "world")[2], 2.);
    assert!(presses(&mut page, 100.));
}

#[test]
fn a_path_follows_the_edits_of_every_layer_that_collides() {
    let source = r##"
import p2d
tilemap corridor(tiled: """
{"width":4,"height":1,"tilewidth":8,"tileheight":8,"orientation":"orthogonal",
 "tilesets":[{"firstgid":1,"image":"tiles","imagewidth":32,"imageheight":8,"tilewidth":8,"tileheight":8,"columns":4,"tilecount":4,
   "tiles":[{"id":0,"type":"solid"},{"id":1,"type":"oneWay"},{"id":2,"type":"slopeRight"}]}],
 "layers":[
   {"type":"tilelayer","name":"floor","width":4,"height":1,"data":[0,1,2147483651,0],
    "properties":[{"name":"collides","type":"bool","value":true}]},
   {"type":"tilelayer","name":"walls","width":2,"height":1,"data":[0,1],
    "properties":[{"name":"collides","type":"bool","value":true}]},
   {"type":"tilelayer","name":"paint","width":4,"height":1,"data":[0,0,0,0],
    "properties":[{"name":"collides","type":"bool","value":false}]}]}
""")
Physics(bounds: false) {
    Tilemap("corridor")
}.frame(width: 32, height: 8)
"##;
    let mut page = opened(&[ART, source].concat(), 320., 160.);
    let path = |page: &Stage| page.ask("p2d.path", &[4, 4, 28, 4].map(Input::Int));
    let paint = |page: &mut Stage, gid: i64, layer: &str, x: i64| {
        page.act("p2d.setTile", &[Input::Int(x), Input::Int(4), Input::Int(gid), Input::Text(layer)]);
    };
    assert_eq!(path(&page), Is::Null);
    paint(&mut page, 2, "floor", 12);
    assert_eq!(path(&page), Is::Null);
    paint(&mut page, 0, "walls", 12);
    assert_eq!(path(&page), Is::Null);
    paint(&mut page, 0, "floor", 20);
    let open = path(&page);
    assert!(matches!(open, Is::List(_)));
    paint(&mut page, 1, "paint", 12);
    assert_eq!(path(&page), open);
    paint(&mut page, 3, "floor", 12);
    assert_eq!(path(&page), Is::Null);
    paint(&mut page, 0, "floor", 12);
    assert_eq!(path(&page), open);
}

#[test]
fn a_path_goes_around_the_solid_tiles() {
    let page = game("");
    let path = page.ask("p2d.path", &[4, 4, 316, 52].map(Input::Int));
    let points: Vec<[f64; 2]> = path
        .list()
        .iter()
        .map(|point| {
            let &[ref x, ref y] = point.list() else { panic!() };
            [x.number(), y.number()]
        })
        .collect();
    assert!(points.len() > 1);
    assert_eq!((points[0], *points.last().unwrap()), ([4., 4.], [316., 52.]));
    let free = |[x, y]: [f64; 2]| page.ask("p2d.tile", &[x, y].map(Input::Double)) == Is::Int(0);
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        for step in 0..=20 {
            let t = f64::from(step) / 20.;
            assert!(free([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]), "{a:?} {b:?} {t}");
        }
    }
    assert_eq!(page.ask("p2d.path", &[4, 4, 4, 76].map(Input::Int)), Is::Null);
}

#[test]
fn a_tiled_map_has_its_tiles_objects_and_floor() {
    let page = opened(
        r##"
import p2d
pixels sheet(palette: ["a": "#ff0000"], size: [16, 8], data: """
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaa
""")
tilemap world(tiled: """
{"width":4,"height":2,"tilewidth":8,"tileheight":8,"orientation":"orthogonal",
 "tilesets":[{"firstgid":1,"image":"sheet","imagewidth":16,"imageheight":8,"tilewidth":8,"tileheight":8,"columns":2,"tilecount":2,
   "tiles":[{"id":0,"properties":[{"name":"collision","type":"string","value":"solid"}]}]}],
 "layers":[{"type":"tilelayer","name":"ground","width":4,"height":2,"data":[0,0,0,2,1,1,1,1]},
           {"type":"objectgroup","name":"things","objects":[{"id":1,"name":"door","type":"exit","x":24,"y":0,"width":8,"height":8}]}]}
""")
Physics(bounds: false) {
    Tilemap("world")
}.frame(width: 32, height: 16)
"##,
        320.,
        160.,
    );
    assert_eq!(pictures(&page), 1);
    assert_eq!(tile(&page, 28, 4), Is::Int(2));
    assert_eq!(page.ask("p2d.objects", &[Input::Text("exit")]).list().len(), 1);
    close(ray(&page, 4, 16).field("y").number(), 8., 0.5);
    assert_eq!(ray(&page, 28, 7), Is::Null);
}

#[test]
fn the_tiles_of_a_map_follow_a_new_scale_of_the_world() {
    let source = r##"
import p2d
state unit = 50.0
tilemap floor(tileset: "tiles", tile: 16, legend: ["#": 0], collision: ["#": .solid], data: """
..........
..........
..........
..........
##########
""")
Physics(gravity: [0, 900], bounds: false, scale: unit) {
    Tilemap("floor")
    Rect().frame(width: 16, height: 16).offset(x: 40, y: 8).body(.dynamic).id("box")
}.frame(width: 160, height: 80)
"##;
    let mut page = opened(&[ART, source].concat(), 160., 80.);
    page.set("unit", Input::Double(100.));
    page.run(180, 60.);
    close(page.body("box", "y"), 56., 2.);
}
