use super::frame::Writer;
use loom_runtime::{controls::held_keys::HeldKeys, page::Snapshot, session::Input};

pub(super) fn command(
    page: Snapshot<'_, '_>,
    method: &str,
    args: &[Input<'_>],
) -> Option<Vec<u8>> {
    let mut writer = Writer(Vec::new());
    let two = method == "p2d.keys";
    let keys = &mut page.session.scene_keys()?[usize::from(!two)];
    let drive = |keys: &HeldKeys| {
        two && page
            .display
            .drawing()
            .is_some_and(|s| s.physics_keys(&keys.names()))
    };
    match args {
        [] => {
            let names = keys.names();
            writer.byte(6)?;
            writer.count(names.len())?;
            for name in names {
                writer.byte(5)?;
                writer.string(&name)?;
            }
        }
        [
            Input::Int(code),
            Input::Text(name),
            Input::Bool(again),
            Input::Bool(hears),
        ] => {
            if !two && !page.session.has_visible_scene() {
                writer.byte(0)?;
                return Some(writer.0);
            }
            let code = u16::try_from(*code).ok()?;
            let taken = if *again {
                keys.taken(code)
            } else {
                keys.press(code, name, *hears)?;
                let drives = drive(keys) && *name != "escape";
                if drives {
                    keys.set_taken(code, true);
                }
                drives
            };
            writer.byte(if taken { 2 } else { 1 })?;
        }
        [Input::Int(code), Input::Bool(false)] => {
            keys.set_taken(u16::try_from(*code).ok()?, false);
            writer.byte(0)?;
        }
        [Input::Int(code)] => {
            let released = keys.release(u16::try_from(*code).ok()?);
            drive(keys);
            if let Some(name) = released {
                writer.byte(5)?;
                writer.string(&name)?;
            } else {
                writer.byte(0)?;
            }
        }
        _ => return None,
    }
    Some(writer.0)
}

pub(super) fn press(page: Snapshot<'_, '_>, name: &str, modifiers: u32) -> Option<Option<(bool, bool)>> {
    use loom_runtime::controls::held_keys::{REPEAT, plays};
    let doc = page.session.document();
    let handler = |name: &str| doc.handlers.iter().find(|h| doc.constants.string(h.name) == Some(name));
    let key = handler("key");
    let mut held = page.session.scene_keys()?;
    let scene = page.display.drawing()?;
    let two = scene.physics_stats()?.0 != 0;
    let three = page.session.has_visible_scene();
    if !two && !three {
        return Some(None);
    }
    let [flat, deep] = &mut *held;
    let (keys, next) = if two {
        (flat, three.then_some(deep))
    } else {
        (deep, None)
    };
    let mut taken = false;
    let mut offer = false;
    if plays(modifiers) {
        if modifiers & REPEAT != 0 {
            taken = keys.code(name).is_some_and(|code| keys.taken(code));
        } else {
            offer = key.is_some();
            let code = keys.press_named(name, offer || two && handler("keyUp").is_some())?;
            taken = two && scene.physics_keys(&keys.names()) && name != "escape";
            if taken {
                keys.set_taken(code, true);
            } else if !offer && let Some(next) = next {
                next.press_named(name, false)?;
            }
        }
    }
    Some((taken || key.is_some()).then_some((taken, offer)))
}

pub(super) fn named(page: Snapshot<'_, '_>, args: &[Input<'_>]) -> Option<Vec<u8>> {
    let mut writer = Writer(Vec::new());
    if let [Input::Text(name), Input::Int(modifiers)] = args {
        if let Some((taken, offer)) = press(page, name, u32::try_from(*modifiers).ok()?)? {
            writer.byte(taken.into())?;
            writer.byte(offer.into())?;
        }
        return Some(writer.0);
    }
    let doc = page.session.document();
    let handler = |name: &str| doc.handlers.iter().find(|h| doc.constants.string(h.name) == Some(name));
    let key = handler("key");
    let mut held = page.session.scene_keys()?;
    match args {
        [Input::Text(name), Input::Bool(false)] => {
            if held[0].code(name).is_some() && page.session.has_visible_scene() {
                held[1].press_named(name, false)?;
            }
            for keys in held.iter_mut() {
                if let Some(code) = keys.code(name) {
                    keys.set_taken(code, false);
                }
            }
        }
        [Input::Text(_)] | [Input::Null] => {
            writer.byte(0)?;
            for (index, keys) in held.iter_mut().enumerate() {
                let mut released = if let Input::Text(name) = args[0] {
                    let Some(code) = keys.code(name) else { continue };
                    keys.release(code).into_iter().collect::<Vec<_>>()
                } else {
                    keys.release_all()
                };
                if index == 0 && let Some(scene) = page.display.drawing() {
                    scene.physics_keys(&keys.names());
                }
                released.sort_unstable();
                for name in released {
                    writer.0[0] = 1;
                    if index == 0 && handler("keyUp").is_some() {
                        writer.string("keyUp")?;
                        writer.count(1)?;
                        super::library::input(&mut writer, Input::Text(&name))?;
                    }
                    if key.is_some_and(|h| h.parameters >= 2) {
                        writer.string("key")?;
                        writer.count(2)?;
                        super::library::input(&mut writer, Input::Text(&name))?;
                        super::library::input(&mut writer, Input::Bool(false))?;
                    }
                }
            }
        }
        _ => return None,
    }
    Some(writer.0)
}

#[cfg(test)]
mod tests {
    use super::super::{LivePage, Output, PageHandle, find, motion_tests::test_page, perform};
    use super::{command, named};
    use loom_runtime::{
        model::{SlotId, Value},
        session::{
            Event,
            Input::{self, Bool, Int, Text},
        },
    };

    const PLATFORMER: &str = r#"
import p2d
state held = []
on key(code, down) { held = p2d.keys() }
on keyUp(code) {}
Physics(gravity: [0, 1500], bounds: false) {
    Rect().frame(width: 400, height: 20).offset(x: 0, y: 300).body(.static)
    Rect().frame(width: 20, height: 40).offset(x: 40, y: 260).body(.platformer, speed: 100).id("hero")
}.frame(width: 400, height: 600)
"#;

    fn game(doc: &str, check: impl FnOnce(&mut LivePage)) {
        let id = test_page(doc);
        let handle = find::<PageHandle>(id).unwrap();
        let mut guard = handle.lock().unwrap();
        let live = guard.as_mut().unwrap();
        live.surface.renders_frames = true;
        live.surface.app_active = true;
        check(live);
        drop(guard);
        assert!(crate::free(id));
    }

    fn key(game: &LivePage, args: &[Input<'_>]) -> Vec<u8> {
        command(game.page.snapshot().unwrap(), "p2d.keys", args).unwrap()
    }

    fn run(game: &mut LivePage, n: u32) {
        for _ in 0..n {
            game.surface.now += 1. / 60.;
            perform(game, game.surface, &[], &[], Output::Advance).unwrap();
        }
    }

    fn place(game: &LivePage) -> [f32; 2] {
        let i = game.page.named_instance("hero").unwrap();
        let page = game.page.snapshot().unwrap();
        let id = page.session.instances()[i as usize].identity;
        let body = page.display.drawing().unwrap().body_state(id).unwrap();
        body.position.map(|x| x * body.scale)
    }

    fn held(game: &LivePage) -> Vec<String> {
        let s = game.page.snapshot().unwrap().session;
        let v = s.values();
        let Value::List(list) = s.state()[0] else {
            panic!()
        };
        v.list(list)
            .unwrap()
            .iter()
            .map(|&n| {
                let Value::String(id) = n else { panic!() };
                v.string(id).unwrap().to_owned()
            })
            .collect()
    }

    #[test]
    fn focus_route_offers_a_scene_press_once_and_never_navigates_after_it_takes_the_key() {
        game(PLATFORMER, |g| {
            run(g, 30);
            let route = |g: &mut LivePage, repeat, game| {
                super::super::queries::answer(0, g, &[
                    Text("focusRoute"), Int(124), if game { Text("right") } else { Input::Null },
                    Int(0), Bool(repeat), Bool(true), Bool(true), Bool(false), Bool(game), Text("right"),
                ], &mut super::super::Reason::Invalid).unwrap()
            };
            for game in [false, true] {
                assert_eq!(route(g, false, game), [2, 4]);
                assert_eq!(route(g, true, game), [2]);
                assert_eq!(named(g.page.snapshot().unwrap(), &[Text("right")]).unwrap()[0], 1);
            }
        });
    }

    #[test]
    fn a_platformer_walks_while_a_key_is_held_and_stops_after_its_release() {
        game(PLATFORMER, |g| {
            run(g, 30);
            let start = place(g);
            assert_eq!(
                key(g, &[Int(124), Text("right"), Bool(false), Bool(true)]),
                [2]
            );
            perform(
                g,
                g.surface,
                &[Event::Handler("key", &[Text("right"), Bool(true)])],
                &[],
                Output::Advance,
            )
            .unwrap();
            assert_eq!(held(g), ["right"]);
            for _ in 0..10 {
                assert_eq!(
                    key(g, &[Int(124), Text("right"), Bool(true), Bool(true)]),
                    [2]
                );
                run(g, 6);
            }
            let walked = place(g);
            assert!((walked[0] - start[0] - 100.).abs() <= 8.);
            assert!((walked[1] - start[1]).abs() <= 0.5);
            let released = named(g.page.snapshot().unwrap(), &[Text("right")]).unwrap();
            assert_eq!(released,b"\x01\x05\0\0\0keyUp\x01\0\0\0\x05\x05\0\0\0right\x03\0\0\0key\x02\0\0\0\x05\x05\0\0\0right\x01");
            perform(
                g,
                g.surface,
                &[
                    Event::Handler("keyUp", &[Text("right")]),
                    Event::Handler("key", &[Text("right"), Bool(false)]),
                ],
                &[],
                Output::Advance,
            )
            .unwrap();
            assert!(held(g).is_empty());
            run(g, 18);
            let stopped = place(g)[0];
            assert!(stopped - walked[0] < 6.);
            run(g, 30);
            assert!((place(g)[0] - stopped).abs() <= 0.05);
            assert_eq!(key(g, &[Int(124)]), [0]);
            assert_eq!(key(g, &[Int(0), Text("a"), Bool(false), Bool(true)]), [2]);
            assert_eq!(
                key(g, &[Int(49), Text("space"), Bool(false), Bool(true)]),
                [2]
            );
            run(g, 6);
            assert!(place(g)[0] < stopped);
            assert!(place(g)[1] < start[1] - 10.);
        });
    }

    #[test]
    fn a_platformer_takes_escape_only_for_the_handler_of_the_document() {
        game(PLATFORMER, |g| {
            let press = [Int(53), Text("escape"), Bool(false), Bool(true)];
            assert_eq!(key(g, &press), [1]);
            assert_eq!(key(g, &[Int(53), Bool(false)]), [0]);
            assert_eq!(key(g, &[Int(53)]), [0]);
            assert_eq!(key(g, &[]), [6, 0, 0, 0, 0]);
            assert_eq!(key(g, &press), [1]);
            assert_eq!(key(g, &[Int(53)]), b"\x05\x06\0\0\0escape");
            assert_eq!(key(g, &[Int(12), Text("q"), Bool(false), Bool(false)]), [2]);
        });
    }

    #[test]
    fn a_platformer_with_its_own_keys_or_out_of_sight_leaves_them_to_the_document() {
        game(
            &PLATFORMER.replace("speed: 100", "speed: 100, keys: false"),
            |g| {
                run(g, 30);
                let start = place(g)[0];
                assert_eq!(
                    key(g, &[Int(124), Text("right"), Bool(false), Bool(false)]),
                    [1]
                );
                run(g, 30);
                assert!((place(g)[0] - start).abs() <= 0.05);
            },
        );
        game(
            r#"state shown = false
if shown { Physics { Rect().frame(width: 20, height: 40).body(.platformer) }.frame(width: 400, height: 600) }"#,
            |g| {
                let press = [Text("right"), Int(0)];
                assert!(
                    named(g.page.snapshot().unwrap(), &press)
                        .is_none_or(|answer| answer.is_empty())
                );
                assert_eq!(key(g, &[]), [6, 0, 0, 0, 0]);
                perform(
                    g,
                    g.surface,
                    &[Event::Set(SlotId(0), Bool(true))],
                    &[],
                    Output::Advance,
                )
                .unwrap();
                assert_eq!(named(g.page.snapshot().unwrap(), &press).unwrap(), [1, 0]);
                assert_eq!(key(g, &[]), b"\x06\x01\0\0\0\x05\x05\0\0\0right");
            },
        );
    }
}
