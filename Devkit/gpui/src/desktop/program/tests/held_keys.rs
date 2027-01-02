use super::*;
use super::super::input::HELD;

const PLATFORMER: &str = r##"
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().fill("#3a7d44").frame(width: 320, height: 40).offset(x: 0, y: 200).body(.static)
        Rect().fill("#e5484d").frame(width: 20, height: 40).offset(x: 20, y: 160).body(.platformer, speed: 100)
    }.frame(width: 320, height: 240)
"##;

#[test]
fn releases_follow_the_handlers_of_the_document() {
    let game = format!("on key(code) {{ emit(\"key\", code) }}\non keyUp(code) {{ emit(\"up\", code) }}\n{PLATFORMER}");
    let repeats = "on key(code, modifiers, repeated) { emit(\"got\", code, repeated) }\nRect()";
    let expected = [
        (game.as_str(), false, vec![r#"key Text("up")"#, r#"up Text("up")"#]),
        (repeats, true, vec![r#"got Text("up") Bool(false)"#, r#"got Text("up") Bool(true)"#]),
    ];
    for (source, repeats, expected) in expected {
        let (heard, _) = film(source, [320., 240.], |index, page| {
            match index {
                0 => _ = page.press_key("up", true),
                1 if repeats => page.key("up", HELD),
                1 => {}
                2 => _ = page.lift_key("up"),
                _ => return false,
            }
            true
        });
        assert_eq!(heard, expected);
    }
}

const HELD_CONTROL: u32 = 2 | 16 | HELD;

const SCENE: &str = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.frame(width: 320, height: 160)";

fn played(source: &str, steps: &[&dyn Fn(&Page)]) -> (Vec<String>, image::RgbaImage) {
    film(source, [320., 240.], |index, page| steps.get(index as usize).inspect(|step| step(page)).is_some())
}

#[test]
fn a_game_hears_each_key_once_and_its_release() {
    for game in [PLATFORMER, SCENE] {
        let (heard, _) = played(&format!("on key(code, down) {{ emit(\"key\", code, down) }}\n{game}"), &[
            &|page| {
                page.press_key("left", true);
                page.press_key("shift-w", true);
            },
            &|page| {
                page.key("left", HELD);
                page.key("w", HELD);
                page.press_key("enter", true);
            },
            &|page| {
                for name in ["right", "w", "enter", "left", "left"] {
                    page.lift_key(name);
                }
            },
            &|page| {
                page.key("w", HELD);
                page.press_key("w", true);
            },
        ]);
        let told = |code: &str, down: bool| format!(r#"key Text("{code}") Bool({down})"#);
        let pressed = [("left", true), ("w", true), ("return", true), ("w", false), ("return", false), ("left", false), ("w", true)];
        assert_eq!(heard, pressed.map(|(code, down)| told(code, down)), "{game}");
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn shortcuts_stay_out_of_a_game() {
    let source = format!("import p2d\non look() {{ emit(\"held\", join(p2d.keys(), \" \")) }}\n{PLATFORMER}");
    let (heard, moved) = played(&source, &[
        &|page| {
            for name in ["ctrl-w", "ctrl-right", "alt-right", "super-right"] {
                page.press_key(name, true);
            }
        },
        &|page| page.wait(0.2),
        &|page| _ = page.handle("look", &[]),
    ]);
    assert_eq!(heard, [r#"held Text("")"#]);
    let (_, resting) = played(&source, &[&|_| {}, &|page| page.wait(0.2), &|_| {}]);
    assert!(moved == resting);
    for game in [PLATFORMER, SCENE] {
        let (heard, _) = played(&format!("on key(code, down) {{ emit(\"key\", code, down) }}\n{game}"), &[&|page| {
            for name in ["ctrl-f", "ctrl-right", "shift-right"] {
                page.press_key(name, true);
            }
        }, &|page| page.key("right", HELD_CONTROL), &|page| _ = page.lift_key("right")]);
        let told = [r#""search") List([Text("ctrl")])"#, r#""right") List([])"#, r#""right") Bool(true)"#, r#""right") Bool(false)"#];
        assert_eq!(heard, told.map(|told| format!("key Text({told}")), "{game}");
    }
}

#[test]
fn a_document_reads_the_keys_that_are_held() {
    for (game, library) in [(PLATFORMER, "p2d"), (SCENE, "g3d")] {
        let source = format!("import {library}\non look() {{ emit(\"held\", join({library}.keys(), \" \")) }}\n{game}");
        let look = |page: &Page| _ = page.handle("look", &[]);
        let (heard, _) = played(&source, &[
            &look,
            &|page| {
                page.press_key("right", true);
                page.press_key("a", true);
            },
            &look,
            &|page| _ = page.lift_key("right"),
            &look,
            &|page| _ = page.lift_key("a"),
            &look,
        ]);
        assert_eq!(heard, ["", "a right", "a", ""].map(|held| format!(r#"held Text("{held}")"#)), "{library}");
    }
}
