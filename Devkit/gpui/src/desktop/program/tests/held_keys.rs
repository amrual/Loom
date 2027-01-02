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
