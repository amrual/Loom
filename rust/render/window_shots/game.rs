use super::*;

const ART: &str = r##"
    import p2d
    pixels heroArt(palette: ["r": "#ff0000", "b": "#0000ff", "g": "#00ff00"], size: [4, 2], data: "rbgg rbgg")
    pixels tiles(palette: ["g": "#00ff00", "y": "#ffff00"], size: [4, 2], data: "ggyy ggyy")
    spritesheet hero(image: "heroArt", frame: 2, clips: ["idle": ["frames": [0], "fps": 0], "hop": ["frames": [1], "fps": 10, "loop": false], "turn": ["frames": [0, 1], "fps": 2, "loop": false]])
    tilemap level(tileset: "tiles", tile: 2, legend: ["#": 0, "=": 1], collision: ["#": .solid], data: "#=\n..\n##")
"##;
const RED: &str = "#ff0000";
const GREEN: &str = "#00ff00";
const BLUE: &str = "#0000ff";
const YELLOW: &str = "#ffff00";

fn at_scale(body: &str, scale: f32, times: &[f64]) -> Shot {
    Shown::open(&format!("{ART}\nZStack(align: .topLeading) {{ {body} }}.frame(width: 160, height: 120)"), 160., 120., scale).shots(times)
}

fn shot(body: &str) -> Shot {
    at_scale(body, 1., &[0.])
}

fn rect(color: &str, [x, y, width, height]: [u32; 4]) -> String {
    format!("Rect().fill(\"{color}\").frame(width: {width}, height: {height}).offset(x: {x}, y: {y})\n")
}

fn world(children: &str, arguments: &str) -> String {
    format!("Physics(gravity: [0, 0], bounds: false{arguments}) {{ {children} }}.frame(width: 160, height: 120)")
}

#[test]
fn a_sprite_shows_its_frame_in_whole_pixels() {
    let halves = |left: &str, right: &str| rect(left, [20, 10, 24, 48]) + &rect(right, [44, 10, 24, 48]);
    let sprite = |options: &str, look: &str| format!("Sprite(\"hero\", scale: 24{options}){look}.offset(x: 20, y: 10)");
    for scale in [1., 2.] {
        assert_eq!(at_scale(&sprite("", ""), scale, &[0.]), at_scale(&halves(RED, BLUE), scale, &[0.]), "{scale}");
    }
    assert_eq!(shot(&sprite(", flip: true", "")), shot(&halves(BLUE, RED)));
    assert_eq!(shot(&world(&format!("{}.body(.static)", sprite(", clip: \"hop\"", "")), "")), shot(&rect(GREEN, [20, 10, 48, 48])));
    assert_eq!(shot(&sprite("", ".opacity(0.8)")), shot(&format!("ZStack(align: .topLeading) {{ {} }}.opacity(0.8)", halves(RED, BLUE))));
}

#[test]
fn a_sprite_in_a_list_keeps_playing() {
    let list = |row: &str| format!("ScrollView {{ VStack(align: .leading, spacing: 0) {{ for i in [0, 1, 2, 3] {{ HStack(spacing: 0) {{ {row} }} }} }} }}.frame(width: 160, height: 120)");
    let times: Vec<_> = (0..=24).map(|step| f64::from(step) / 10.).collect();
    let playing = |times: &[f64]| at_scale(&list("Sprite(\"hero\", scale: 12, clip: \"turn\")"), 1., times);
    let block = |color: &str, width: u32| format!("Rect().fill(\"{color}\").frame(width: {width}, height: 24); ");
    assert_eq!(playing(&times[..2]), shot(&list(&(block(RED, 12) + &block(BLUE, 12)))));
    assert_eq!(playing(&times), shot(&list(&block(GREEN, 24))));
}

#[test]
fn a_map_shows_its_tiles_under_the_camera() {
    let tiles = rect(GREEN, [0, 0, 20, 20]) + &rect(YELLOW, [20, 0, 20, 20]) + &rect(GREEN, [0, 40, 40, 20]);
    let level = |scale: u32| format!("Tilemap(\"level\", scale: {scale})");
    assert_eq!(shot(&world(&level(10), "")), shot(&tiles));
    let zoomed = rect(GREEN, [60, 30, 40, 40]) + &rect(YELLOW, [100, 30, 40, 40]) + &rect(GREEN, [60, 110, 80, 40]) + &rect(RED, [90, 80, 10, 10]);
    let watched = world(&format!("{}; {}", level(10), rect(RED, [15, 25, 5, 5])), ", camera: .fixed(at: [10, 15], zoom: 2)");
    for scale in [1., 2.] {
        assert_eq!(at_scale(&watched, scale, &[0.]), at_scale(&zoomed, scale, &[0.]), "{scale}");
    }
    assert_eq!(shot(&world(&level(60), "")), shot(&(rect(GREEN, [0, 0, 120, 120]) + &rect(YELLOW, [120, 0, 40, 120]))));
    assert_ne!(shot(&tiles), shot(&zoomed));
    let far = world(&rect(RED, [500, 300, 20, 20]), ", camera: .fixed(at: [500, 300], zoom: 2)");
    assert_eq!(shot(&far), shot(&rect(RED, [80, 60, 40, 40])));
}
