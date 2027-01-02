#![forbid(unsafe_code)]

use loom_compiler::{Compiled, CompileError, Options, PropKey, PropValue, Record, Trust, Value, compile, libraries::Libraries};
use loom_game::decode_gids;

fn compiled(source: &str) -> Result<Compiled, CompileError> {
    let libraries = Libraries::standard();
    let options = Options { trust: Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: true, pixels: false };
    compile(source, &options)
}

fn game_props(doc: &Compiled) -> Vec<&Record> {
    doc.document.nodes.iter().flat_map(|node| &node.props).filter(|p| p.key == PropKey::Game).map(|p| {
        let PropValue::Constant(Value::Record(game)) = &p.value else { panic!("expected constant game property") };
        game
    }).collect()
}

fn get_record<'a>(record: &'a Record, key: &str) -> &'a Record {
    record.get(key).unwrap().as_record().unwrap()
}

fn get_list<'a>(record: &'a Record, key: &str) -> &'a [Value] {
    record.get(key).unwrap().as_list().unwrap()
}

fn integer(record: &Record, key: &str) -> i64 {
    record.get(key).unwrap().as_int().unwrap()
}

fn coordinate(record: &Record, key: &str) -> f64 {
    record.get(key).unwrap().as_double().unwrap()
}

fn gids(layer: &Record) -> Vec<u32> {
    let count = usize::try_from(integer(layer, "w") * integer(layer, "h")).unwrap();
    decode_gids(layer.get("gids").unwrap().as_str().unwrap(), count).unwrap()
}

#[test]
fn tiled_maps_sort_tile_ids_and_preserve_layer_and_object_data() {
    let doc = compiled(r#"tilemap m(tiled: """
        {"width":2,"height":2,"tilewidth":16,"tileheight":16,
         "layers":[{"type":"tilelayer","name":"ground","data":[1,2,0,5],"opacity":0.75,"offsetx":1,"offsety":2},
                   {"type":"objectgroup","objects":[{"id":3,"name":"spawn","type":"player","x":10,"y":20,"width":16,"height":16,"properties":[{"name":"role","value":"hero"}]}]}],
         "tilesets":[{"firstgid":1,"image":"sheet.png","imagewidth":64,"imageheight":64,"tilewidth":16,"tileheight":16,"columns":4,"tilecount":16,
                      "tiles":[{"id":9,"type":"solid","properties":[{"name":"trigger","value":"exit"}]},
                               {"id":2,"type":"oneWay","objectgroup":{"objects":[{"polygon":[{"x":0,"y":0},{"x":16,"y":0},{"x":16,"y":16}]}]}},
                               {"id":5,"properties":[{"name":"trigger","value":"coin"}]}]}]}
        """)
        Tilemap("m")"#).unwrap();
    let map = get_record(game_props(&doc)[0], "map");
    assert_eq!([integer(map, "w"), integer(map, "h")], [2, 2]);
    let [set] = get_list(map, "tilesets") else { panic!() };
    let tiles: Vec<_> = get_list(set.as_record().unwrap(), "tiles").iter().map(|tile| tile.as_list().unwrap()).collect();
    assert_eq!(tiles.iter().map(|tile| tile[0].as_int().unwrap()).collect::<Vec<_>>(), [2, 5, 9]);
    assert_eq!(tiles[2][2].as_str(), Some("exit"));
    assert_eq!(tiles[0][3].as_list().unwrap().len(), 1);
    let [layer] = get_list(map, "layers") else { panic!() };
    assert_eq!(layer.as_record().unwrap().get("gids").unwrap().as_str(), Some("AQEBAgEAAQU="));
    let object = get_list(map, "objects")[0].as_record().unwrap();
    assert_eq!(get_record(object, "props").get("role").unwrap().as_str(), Some("hero"));
}

#[test]
fn tilemap_rows_preserve_blank_lines_and_markers_with_crlf() {
    let source = r##"tilemap level(tileset: "tiles.png", tile: [8, 8], columns: 1, legend: ["#": 0], markers: ["P": "player"], data: """
#.

.P
""")
Tilemap("level")"##;
    for ending in ["\n", "\r\n"] {
        let doc = compiled(&source.replace('\n', ending)).unwrap();
        let game = game_props(&doc);
        let map = get_record(game[0], "map");
        assert_eq!([integer(map, "w"), integer(map, "h")], [2, 3]);
        assert_eq!(gids(get_list(map, "layers")[0].as_record().unwrap()), [1, 0, 0, 0, 0, 0]);
        let object = get_list(map, "objects")[0].as_record().unwrap();
        assert_eq!([coordinate(object, "x"), coordinate(object, "y")], [8., 16.]);
    }
}

#[test]
fn tilemap_layers_keep_blank_edge_rows() {
    let source = r##"tilemap level(tileset: "tiles.png", tile: [8, 8], columns: 1, legend: ["#": 0], markers: ["P": "player"], layers: ["back": """
##
##
##
""", "front": """

P#

"""])
Tilemap("level")"##;
    let doc = compiled(source).unwrap();
    let game = game_props(&doc);
    let map = get_record(game[0], "map");
    assert_eq!([integer(map, "w"), integer(map, "h")], [2, 3]);
    let front = get_list(map, "layers").iter().map(|value| value.as_record().unwrap())
        .find(|layer| layer.get("name").unwrap().as_str() == Some("front")).unwrap();
    assert_eq!(gids(front), [0, 0, 0, 1, 0, 0]);
    let objects = get_list(map, "objects");
    assert_eq!(objects.len(), 1);
    let object = objects[0].as_record().unwrap();
    assert_eq!([coordinate(object, "x"), coordinate(object, "y")], [0., 8.]);
}

#[test]
fn tilemap_drops_indented_closing_line() {
    for (last, height) in [("", 3), ("  ", 3), ("\n  ", 4)] {
        let source = format!("tilemap level(tileset: \"tiles.png\", tile: 8, columns: 1, legend: [\"#\": 0], data: \"\"\"\n  \n##\n  \n{last}\"\"\")\nTilemap(\"level\")");
        let doc = compiled(&source).unwrap();
        let game = game_props(&doc);
        let map = get_record(game[0], "map");
        assert_eq!(integer(map, "h"), height, "closing line {last:?}");
        let layer = get_list(map, "layers")[0].as_record().unwrap();
        assert_eq!(&gids(layer)[..4], [0, 0, 1, 1]);
    }
}

#[test]
fn game_codegen_atlas_span_and_unknown_arguments() {
    let valid = r##"pixels heroArt(
    palette: ["x": "#ff0000"],
    size: [14, 10],
    data: """
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    xxxxxxxxxxxxxx
    """
)
spritesheet hero(
    image: "heroArt",
    frame: [4, 4],
    margin: 1,
    spacing: 2,
    clips: ["idle": ["frames": [0], "fps": 8]]
)
tilemap level(
    tileset: "heroArt",
    tile: [4, 2],
    margin: 1,
    spacing: 2,
    legend: ["#": 0],
    data: """
    ##
    """
)
VStack {
    Sprite("hero", clip: "idle")
    Tilemap("level")
}"##;
    let doc = compiled(valid).unwrap();
    let props = game_props(&doc);
    assert_eq!(props.len(), 2);
    assert_eq!(integer(get_record(props[0], "sheet"), "cols"), 2);
    let map = get_record(props[1], "map");
    let tileset = get_list(map, "tilesets")[0].as_record().unwrap();
    assert_eq!([integer(tileset, "cols"), integer(tileset, "count")], [2, 4]);
    for (bad, expected) in [
        (r#"Physics(camera: .follow("hero", bogus: 1)) {
    Text("a")
}"#, "unknown camera argument bogus"),
        (r#"spritesheet hero(
    image: "atlas.png",
    frame: 8,
    columns: 2,
    clips: ["idle": ["frames": [0], "bogus": 1]]
)
VStack { Sprite("hero") }"#, "unknown clip argument bogus"),
        (r##"tilemap level(
    tileset: "atlas.png",
    columns: 2,
    legend: ["#": 0],
    bogus: 1,
    data: "#"
)
VStack { Tilemap("level") }"##, "unknown tilemap argument bogus"),
    ] {
        let error = compiled(bad).err().unwrap().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn bad_game_syntax_is_rejected() {
    for source in [
        "import p2d\nPhysics { Tilemap(\"missing\") }",
        "import p2d\nPhysics { Sprite(\"nope\") }",
        "import p2d\nPhysics(camera: .orbit) { }",
        "import p2d\nPhysics(camera: .follow(\"a\", wobble: 1)) { }",
        "import p2d\nPhysics { Rectangle().body(.platformer, flyHeight: 2) }",
        "tilemap m(tile: 8, data: \"ab\")",
        "spritesheet s(frame: 8)",
        "pixels p(size: [2, 2], palette: [\"a\": \"#fff\"], data: \"ab\\nab\")",
    ] {
        assert!(compiled(source).is_err(), "{source}");
    }
}

#[test]
fn asset_values_outside_the_limits_of_a_page_are_rejected() {
    let art = "pixels t(palette: [\"a\": \"#ff0000\"], size: [2, 4], data: \"aa\\naa\\naa\\naa\")\n";
    let sheet = |arguments: &str| format!("import p2d\n{art}spritesheet s(image: \"t\", frame: 2, {arguments})\nPhysics {{ Sprite(\"s\") }}");
    let map = |arguments: &str| {
        format!("import p2d\n{art}tilemap m(tileset: \"t\", tile: 2, legend: [\"#\": 0], {arguments})\nPhysics {{ Tilemap(\"m\") }}")
    };
    let refused = |source: String, message: &str| {
        let error = compiled(&source).err().unwrap_or_else(|| panic!("{source}")).to_string();
        assert!(error.contains(message), "{error}");
    };
    for frame in ["3000000000", "-1", "65536"] {
        refused(sheet(&format!("clips: [\"idle\": [\"frames\": {frame}]]")), "frame indexes 0…65535");
    }
    for label in ["margin", "spacing"] {
        for value in ["-2", "1025", "5000000000000000000"] {
            refused(sheet(&format!("{label}: {value}")), &format!("spritesheet {label}: is 0…1024 pixels"));
            refused(map(&format!("{label}: {value}, data: \"#\"")), &format!("tilemap {label}: is 0…1024 pixels"));
        }
    }
    for columns in ["0", "4097", "9000000000000000000"] {
        refused(sheet(&format!("columns: {columns}")), "spritesheet columns: is 1…4096");
        refused(map(&format!("columns: {columns}, data: \"#\"")), "tilemap columns: is 1…4096");
    }
    let (wide, tall) = ("#".repeat(1025), vec!["#"; 1024].join("\\n"));
    refused(map(&format!("layers: [\"a\": \"{wide}\", \"b\": \"{tall}\"]")), "cells over all layers");
    for source in [
        sheet("margin: 0, spacing: 1024, columns: 4096, clips: [\"idle\": [\"frames\": 65535]]"),
        map("layers: [\"a\": \"#\", \"b\": \"##\"]"),
    ] {
        assert!(compiled(&source).is_ok(), "{source}");
    }
}

const ART: &str = r##"pixels tiles(palette: ["g": "#4caf50", "d": "#795548", "s": "#9e9e9e", "y": "#ffeb3b"], size: [32, 8], data: """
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

#[test]
fn a_tilemap_names_the_layers_that_collide() {
    let source = |collides: &str| {
        format!(
            r##"{ART}
tilemap floor(tileset: "tiles", tile: 8, legend: ["#": 0], layers: ["back": "#", "ground": "#"], collides: {collides})
import p2d
Physics {{ Tilemap("floor") }}
"##
        )
    };
    assert!(compiled(&source("[\"ground\"]")).is_ok());
    for wrong in ["\"ground\"", "[\"grund\"]", "[1]"] {
        assert!(compiled(&source(wrong)).is_err(), "{wrong}");
    }
}

#[test]
fn an_event_of_a_sprite_lies_inside_its_clip() {
    let source = |position: &str| {
        format!(
            r##"{ART}
spritesheet runner(image: "heroArt", frame: 8, clips: ["run": ["frames": [0, 1], "events": ["{position}": "step"]]])
import p2d
Physics {{ Sprite("runner") }}
"##
        )
    };
    assert!(compiled(&source("1")).is_ok());
    for wrong in ["2", "-1"] {
        assert!(compiled(&source(wrong)).is_err(), "{wrong}");
    }
}
