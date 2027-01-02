use loom_tools::{Value, json, protocol::Fields};
use std::{fs, path::PathBuf, process::Command};

struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("loom-desktop-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn run(&self, args: &[&str]) -> Result<Vec<String>, String> {
        let page = self.path("page.loom");
        let output = Command::new(env!("CARGO_BIN_EXE_LoomDesktop")).arg(page).args(args).output().unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        let lines = said.lines().filter_map(|line| line.strip_prefix("LoomDesktop: ")).map(str::to_owned).collect::<Vec<_>>();
        if output.status.success() { Ok(lines) } else { Err(lines.join("\n")) }
    }

    fn shot(&self, args: &[&str]) -> Result<image::RgbaImage, String> {
        let file = self.path("shot.png");
        self.run(&[args, &["--scale", "1", "--shot", &file]].concat())?;
        let picture = image::open(&file).unwrap().to_rgba8();
        fs::remove_file(file).unwrap();
        Ok(picture)
    }

    fn tree(&self, args: &[&str]) -> Vec<Value> {
        let file = self.path("tree.json");
        self.shot(&[args, &["--tree", &file]].concat()).unwrap();
        json::parse(&fs::read_to_string(file).unwrap()).unwrap().as_list().unwrap().to_vec()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn texts(rows: &[Value], key: &str) -> Vec<String> {
    rows.iter().filter_map(|row| row.field(key).as_str().map(str::to_owned)).collect()
}

#[test]
fn the_tree_shows_the_screen_after_the_last_step() {
    let room = Room::new("tree");
    room.write("page.loom", r##"
        state open = false
        VStack(spacing: 0, alignment: .leading) {
            Text("Open").color("#ff0000").frame(width: 60, height: 20).onTap { open = true }.id("open")
            if open { Rect().frame(width: 50, height: 90).id("panel") }
            TextField("Code").secure().accessibility(label: "private").id("code")
        }.frame(width: 200, height: 100, alignment: .topLeading).id("page")
    "##);
    let size = ["--size", "200x100"];
    let closed = room.tree(&size);
    assert_eq!(texts(&closed, "id"), ["page", "open", "code"]);
    assert_eq!(closed.iter().map(|row| row.field("depth").as_int()).collect::<Vec<_>>(), [Some(0), Some(1), Some(1)]);
    let rows = room.tree(&[&size[..], &["--tap", "open"]].concat());
    assert_eq!(texts(&rows, "id"), ["page", "open", "panel", "code"]);
    let whole = |row: &Value| row.field("frame").as_list().unwrap().iter().map(|side| side.as_double().unwrap()).collect::<Vec<_>>();
    assert_eq!(whole(&rows[1]), [0., 0., 60., 20.]);
    assert_eq!(rows[1].field("tappable"), &Value::Bool(true));
    assert_eq!(rows[1].field("text").as_str(), Some("Open"));
    assert_eq!(rows[1].field("style").field("foreground").as_str(), Some("#FF0000FF"));
    assert!(rows[1].field("style").field("font").as_str().unwrap().contains(' '));
    assert_eq!(rows[2].field("clippedBy"), &Value::list(vec![Value::string("viewport")]));
    assert_eq!(rows[2].field("visible"), &Value::Bool(true));
    assert_eq!(rows[3].field("offscreen"), &Value::Bool(true));
    assert_eq!(rows[3].field("secure"), &Value::Bool(true));
    for name in ["text", "label", "more"] {
        assert_eq!(rows[3].field(name), &Value::Null, "{name}");
    }
    let problem = room.shot(&["--tree", &room.path("no/such/tree.json")]).unwrap_err();
    assert!(problem.contains("tree.json: "), "{problem}");
    room.write("page.loom", r#"VStack { Text("A long caption that cannot fit").frame(width: 20, height: 18).lineLimit(1).id("caption") }"#);
    let rows = room.tree(&size);
    let measured = rows.last().unwrap().field("measurement");
    assert_eq!(measured.field("truncated"), &Value::Bool(true));
    assert!(measured.field("fullWidth").as_double().unwrap() > 100.);
}

#[test]
fn the_tree_leaves_out_what_was_typed_into_a_field_without_a_binding() {
    let room = Room::new("typed");
    room.write("page.loom", r#"
        state revealed = false
        VStack(spacing: 0, alignment: .leading) {
            TextField("Password").secure(!revealed).frame(width: 200, height: 40).id("password")
            TextField("Name").frame(width: 200, height: 40).id("name")
            Text(revealed ? "Hide" : "Reveal").frame(width: 200, height: 40).onTap { revealed = !revealed }.id("reveal")
        }.frame(width: 200, height: 120)
    "#);
    let rows = room.tree(&["--size", "200x120", "--tap", "password", "--type", "abc12", "--tap", "reveal", "--tap", "name", "--type", "Ann"]);
    assert_eq!(texts(&rows, "text"), ["Hide"]);
    assert!(rows.iter().all(|row| row.field("secure") == &Value::Null));
    assert!(!fs::read_to_string(room.path("tree.json")).unwrap().contains("abc12"));
}

#[test]
fn the_tree_names_the_line_and_the_components_of_each_element() {
    let room = Room::new("sites");
    room.write("prelude.loom", "component Name(text) {\n    Text(text)\n}\n");
    room.write("page.loom", "component Card(text) {\n    Name(text: text)\n}\nVStack {\n    Card(text: \"Ann\")\n}\n");
    let page = fs::canonicalize(room.path("page.loom")).unwrap().display().to_string();
    let rows = room.tree(&["--size", "60x40"]);
    assert_eq!(texts(&rows, "source"), [format!("{page}:4:1"), "prelude:2:5".into()]);
    assert_eq!(rows[0].field("components"), &Value::Null);
    let around = [format!("Name@{page}:2:5"), format!("Card@{page}:5:5")];
    assert_eq!(rows[1].field("components"), &Value::list(around.map(|name| Value::string(&name)).to_vec()));
}

#[test]
fn a_page_measures_text_in_the_fonts_of_its_theme() {
    let room = Room::new("fonts");
    room.write("themes.json", r#"{"Day":{"isDark":false,"colors":{},"fonts":{"row":[40,"regular"]}}}"#);
    room.write("page.loom", r#"
        import text
        VStack {
            let sides = [text.measure("Caption", ["style": "row"]), text.measure("Caption", ["size": 40]), text.measure("Caption", ["size": 13])]
            for side in sides { Text("\(side[0])") }
        }
    "#);
    let rows = room.tree(&["--size", "300x100", "--theme", &room.path("themes.json")]);
    let sides = texts(&rows, "text");
    assert_eq!(sides.len(), 3);
    assert_eq!(sides[0], sides[1]);
    assert_ne!(sides[0], sides[2]);
}

#[test]
fn an_element_that_cannot_be_tapped_says_why() {
    let room = Room::new("tap");
    room.write("page.loom", r#"
        state open = false
        VStack(alignment: .leading, spacing: 0) {
            Text("a").frame(width: 60, height: 20).onTap { open = true emit("first") }.id("first")
            if open { Text("b").frame(width: 60, height: 20).onTap { emit("second") }.id("second") }
            Text("c").id("label")
            Text("d").onTap { emit("ghost") }.opacity(0).id("ghost")
            ScrollView { VStack(spacing: 0) {
                Rect().frame(width: 60, height: 50).onTap { emit("cut") }.id("cut")
                Rect().frame(width: 60, height: 50).onTap { emit("below") }.id("below")
            } }.frame(width: 60, height: 30).id("list")
            CodeField(count: 2).onFocus { emit("code") }.id("code")
        }
    "#);
    let shot = room.path("shot.png");
    let tap = |ids: &[&str]| {
        let taps = ids.iter().flat_map(|&id| ["--tap", id]).collect::<Vec<_>>();
        let lines = room.run(&[&taps[..], &["--size", "120x160", "--verbose", "--shot", &shot]].concat())?;
        Ok::<_, String>(lines.into_iter().filter_map(|line| Some(line.strip_prefix("event ")?.to_owned())).collect::<Vec<_>>())
    };
    assert_eq!(tap(&["first", "second"]).unwrap(), ["first()", "second()"]);
    assert_eq!(tap(&["cut"]).unwrap(), ["cut()"]);
    let rows = room.tree(&["--size", "120x160", "--tap", "code"]);
    let code = rows.iter().find(|row| row.field("id").as_str() == Some("code")).unwrap();
    assert_eq!(code.field("focused"), &Value::Bool(true));
    for (id, reason) in [
        ("nope", "no element has this id"),
        ("ghost", "it is hidden or fully transparent"),
        ("label", "it does not respond to taps"),
        ("below", "it is clipped by #list"),
    ] {
        let problem = tap(&[id]).unwrap_err();
        assert!(problem.contains(&format!("cannot tap #{id}: {reason}")), "{problem}");
    }
}

#[test]
fn a_picture_of_an_element_has_its_size_or_says_why_not() {
    let room = Room::new("element");
    room.write("page.loom", r##"
        state wide = false
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: wide ? 60 : 40, height: 20).onTap { wide = true }.id("bar").offset(x: 10, y: 30)
            Rect().fill("#00ff00").frame(width: 50, height: 50).id("cut").offset(x: 80, y: 80)
            Rect().frame(width: 10, height: 10).opacity(0).id("ghost")
        }.frame(width: 100, height: 100)
    "##);
    let shot = |args: &[&str]| room.shot(&[&["--size", "100x100"], args].concat()).map(|picture| picture.dimensions());
    assert_eq!(shot(&["--element", "bar"]), Ok((40, 20)));
    assert_eq!(shot(&["--element", "cut"]), Ok((20, 20)));
    assert_eq!(shot(&[]), Ok((100, 100)));
    assert_eq!(shot(&["--element", "bar", "--tap", "bar"]), Ok((60, 20)));
    for (id, reason) in [("none", "no element has this id"), ("ghost", "it is hidden or fully transparent")] {
        let problem = shot(&["--element", id]).unwrap_err();
        assert!(problem.contains(&format!("cannot save a picture of #{id}: {reason}")), "{problem}");
    }
    let photo = room.path("shot.jpg");
    assert!(room.run(&["--shot", &photo]).is_err());
    assert!(room.run(&["--shot", &room.path("shot.png"), "--sounds", &room.path("absent.json")]).is_err());
}

fn is_near(one: &image::RgbaImage, other: &image::RgbaImage) -> bool {
    one.dimensions() == other.dimensions() && one.as_raw().iter().zip(other.as_raw()).all(|(one, other)| one.abs_diff(*other) <= 2)
}

#[test]
fn icons_take_the_tint_the_plate_and_the_size_of_their_index() {
    let room = Room::new("icons");
    room.write("card.svg", r#"<svg width="20" height="10"><rect width="20" height="10"/></svg>"#);
    room.write("icons.json", r##"{"badge": {"file": "card.svg", "tint": "#ff0000", "plate": "round:accent:2:24", "flip": true}, "plain": {"file": "card.svg", "plate": "round:red:2", "zoom": 1.5}}"##);
    let icons = room.path("");
    let shot = |body: &str| {
        room.write("page.loom", format!("ZStack {{ {body} }}"));
        room.shot(&["--size", "60x60", "--icons", &icons]).unwrap()
    };
    let rect = |fill: &str, width: usize, height: usize| shot(&format!("Rect().fill({fill}).frame(width: {width}, height: {height})"));
    let badge = shot("Image(\"badge\")");
    assert_eq!(badge.get_pixel(30, 30).0, [255, 0, 0, 255]);
    assert_eq!(badge.get_pixel(30, 20), rect("\"accent\"", 24, 24).get_pixel(30, 20));
    assert_ne!(badge.get_pixel(30, 20), badge.get_pixel(30, 5));
    assert!(is_near(&shot("Image(\"theme:card:red:0.5\")"), &rect("\"red@0.5\"", 20, 10)));
    room.write("symbol.star.svg", r#"<svg width="12" height="12"><rect width="12" height="12"/></svg>"#);
    assert!(is_near(&shot("Image(\"symbol:star:16:gray\")"), &rect("\"secondary\"", 12, 12)));
    let plain = shot("Image(\"plain\")");
    assert_ne!(plain.get_pixel(17, 30), plain.get_pixel(5, 30));
    assert_ne!(plain.get_pixel(42, 24), plain.get_pixel(5, 30));
    room.write("page.loom", "Rect()");
    assert!(room.shot(&["--icons", "/absent"]).is_ok());
}

#[test]
fn a_page_draws_the_models_of_its_manifest() {
    let room = Room::new("models");
    let one = 1f32.to_bits();
    let words = [0x334d4754, 1, 1, 0, 1, one, 0, 0, one, 0, 0.5f32.to_bits(), u32::MAX, 1, 1, 3, 1, 0, 0];
    let corners = [-1f32, -1., 0., 1., -1., 0., 0., 1., 0.].map(f32::to_bits);
    let payload = [&words[..], &corners, &[0, 1, 2]].concat().into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
    fs::create_dir(room.0.join("assets")).unwrap();
    room.write("assets/hero.tgm3", payload);
    room.write("assets/models.json", r#"{"hero.glb":"./hero.tgm3"}"#);
    room.write("page.loom", r##"
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#00000000", shadows: false) {
            Light(.ambient, intensity: 1)
            Model("hero.glb")
        }.frame(width: 96, height: 96)
    "##);
    let picture = room.shot(&["--size", "96x96", "--models", &room.path("assets/models.json")]).unwrap();
    assert_eq!(picture.dimensions(), (96, 96));
    assert_ne!(picture.get_pixel(48, 54), picture.get_pixel(0, 0));
}

#[test]
fn a_verbose_run_names_what_is_missing_once() {
    let room = Room::new("missing");
    room.write("page.loom", r#"
        VStack {
            Text(tr("Hello.World"))
            Text(tr("Hello"))
            Image("nobody")
            Rect().fill("nocolor").frame(width: 20, height: 20)
        }.onTap { emit("tap") }.id("page")
    "#);
    let shot = room.path("shot.png");
    let missing = |args: &[&str]| {
        let lines = room.run(&[&["--tap", "page", "--tap", "page", "--shot", &shot], args].concat()).unwrap();
        let mut lines = lines.into_iter().filter(|line| line.starts_with("missing ")).collect::<Vec<_>>();
        lines.sort();
        lines
    };
    assert_eq!(missing(&["--verbose"]), ["missing color: nocolor", "missing image: nobody", "missing string: Hello.World"]);
    assert_eq!(missing(&[]), [""; 0]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_window_tells_a_problem_of_its_page_at_once() {
    let room = Room::new("problem");
    room.write("page.mock.json", r#"{"libraries":{"theme.components":{"sequence":[{"value":[0,1,0,1]}]}}}"#);
    room.write("page.loom", r#"
        import theme
        state shade = [1, 0, 0, 1] from theme.components(.accent)
        state other = [1, 0, 0, 1] from theme.components(.red)
        Text("\(shade[1])\(other[1])")
    "#);
    let problem = room.run(&[]).unwrap_err();
    assert!(problem.contains("theme.components"), "{problem}");
}

#[test]
fn a_fixture_shows_one_shot_and_repeating_keyframes_at_rest() {
    let room = Room::new("keyframes");
    room.write("page.loom", r##"
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 20).background("#204060").keyframes(opacity: [0, 1], duration: 1)
            Rect().frame(width: 40, height: 20).background("#ff8000").keyframes(opacity: [0, 1], duration: 1, repeat: true)
        }.frame(width: 80, height: 40)
    "##);
    let first = room.shot(&["--size", "80x40"]).unwrap();
    let fixture = room.shot(&["--size", "80x40", "--fixture"]).unwrap();
    for (y, ink) in [(10, [32, 64, 96, 255]), (30, [255, 128, 0, 255])] {
        assert_eq!(first.get_pixel(40, y), first.get_pixel(5, y));
        assert_eq!(fixture.get_pixel(40, y).0, ink);
    }
}

#[test]
fn a_page_has_its_theme_and_then_the_update_of_its_mock_before_its_first_picture() {
    let room = Room::new("order");
    room.write("themes.json", r##"{"Day":{"isDark":false,"colors":{"accent":"#00ff00"},"fonts":{}}}"##);
    room.write("page.mock.json", r#"{"update":{"width":40}}"#);
    room.write("page.loom", r##"
        import theme
        state shade = [1, 0, 0, 1] from theme.components(.accent)
        state width = 10
        HStack(spacing: 0) {
            Rect().fill(shade[1] == 1 ? "#00ff00" : "#ff0000").frame(width: width, height: 40).animation(.linear(duration: 2), value: width)
        }.frame(width: 40, height: 40, alignment: .leading)
    "##);
    let picture = room.shot(&["--size", "40x40", "--theme", &room.path("themes.json")]).unwrap();
    assert_eq!([2, 35].map(|x| picture.get_pixel(x, 20).0), [[0, 255, 0, 255]; 2]);
}

#[test]
fn a_page_hears_what_was_picked_in_its_menu_and_that_the_menu_opened_and_closed() {
    let room = Room::new("document-menu");
    room.write("prelude.loom", "");
    room.write("TelegramLibraries.json", r#"[{"name": "ui", "summary": "Host", "functions": [
        {"name": "menu", "summary": "Menu", "kind": "action", "access": "user", "parameters": ["event", "items", "hoverEvent", "options"], "parameterTypes": ["string", "[any]", "string", "record"], "optional": 2},
        {"name": "menu", "summary": "Menu", "kind": "async", "access": "user", "parameters": ["items"], "parameterTypes": ["[any]"], "returnType": "any"}
    ]}]"#);
    room.write("page.loom", r#"
        import ui
        state log = ""
        on picked(id) { log = log + "pick " + str(id) + ", " }
        on opened() { log = log + "opened, " }
        on closed() { log = log + "closed, " }
        VStack(spacing: 0) {
            Text(log).frame(height: 20)
            Rect().frame(width: 480, height: 200).onMenu { ui.menu("picked", ["Reply", ["title": "Info", "header": true], ["title": "Pin", "id": "pin", "enabled": false], ["title": "Mute", "id": "mute"], ["title": "Delete", "id": "delete"]], "", ["open": "opened", "close": "closed"]) }
            Rect().frame(width: 480, height: 100).id("wait").onTap { let picked = await ui.menu([["title": "One", "id": "one"], "Two"]); log = log + "got " + str(picked ?? "none") + ", " }
        }.frame(width: 480, height: 400, alignment: .topLeading)
    "#);
    let prelude = room.path("prelude.loom");
    let steps = [
        "--prelude", &prelude, "--size", "480x400",
        "--menu", "40,100", "--key", "up", "--key", "enter",
        "--menu", "40,100", "--key", "down", "--key", "enter",
        "--menu", "40,100", "--key", "escape",
        "--tap", "wait", "--key", "down", "--key", "down", "--key", "enter",
        "--tap", "wait", "--key", "escape",
    ];
    let rows = room.tree(&steps);
    assert_eq!(texts(&rows, "text"), ["opened, pick delete, closed, opened, pick 0, closed, opened, closed, got 1, got none, "]);
}

#[test]
fn a_picture_after_a_click_does_not_catch_the_fade() {
    let room = Room::new("press-leave");
    room.write("page.loom", r##"Rect().fill("#FF0000").fillWidth().fillHeight().onTap {}"##);
    let shot = |steps: &[&str]| room.shot(&[&["--size", "200x100"], steps].concat()).unwrap();
    assert_eq!(shot(&["--click", "50,50"]), shot(&[]));
}
