use super::*;
use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use std::cell::RefCell;

const FULL_LIST: &str = r#"ScrollView { Rect().frame(width: 200, height: 900) }.fillWidth().fillHeight()"#;

type Step<'a> = &'a dyn Fn(&Page, &Heard);

fn tidy(events: Vec<String>) -> Vec<String> {
    events.iter().map(|event| event.replace("Double(", "").replace("Bool(", "").replace("Text(\"", "").replace("Int(", "").replace(['"', ')'], "").trim().to_string()).collect()
}

fn embed(page: &Page, slot: &str, source: &str, heard: &Heard, passes_through: bool) -> Page {
    let bytes = loom_compiler::compile(source, &Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false,
    }).unwrap().document.encoded().unwrap();
    let environment = Environment::new(&[], &[]).unwrap();
    let within = Within { bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment, passes_through };
    page.embed(slot, within, Inner(heard.clone(), Box::leak(slot.to_owned().into_boxed_str()))).unwrap()
}

fn run(source: &str, size: [f32; 2], steps: &[Step<'_>]) {
    let heard = Heard::default();
    let mut next = 0;
    watched(source, size, |_, page, _| {
        let Some(step) = steps.get(next) else { return false };
        next += 1;
        page.wait(1. / 60.);
        step(page, &heard);
        true
    });
    assert_eq!(next, steps.len());
}

fn offset(page: &Page, x: f64, y: f64) -> f64 {
    loom_bridge::scroll_places(page.0.id, loom_bridge::Point { x, y }).first().map_or(0., |place| place[1])
}

fn right(page: &Page, x: f32, y: f32) {
    page.click([x.into(), y.into()], true);
}

#[test]
fn a_notch_goes_to_the_first_inner_page_that_scrolls_under_it() {
    let source = r#"ZStack(alignment: .topLeading) { for name in ["list", "strip", "button"] key name { Media(name).fillWidth().fillHeight() } }.fillWidth().fillHeight()"#;
    let strip = "ZStack(alignment: .topLeading) { ScrollView { Rect().frame(width: 40, height: 100).onTap { } }.frame(width: 40, height: 40) }.fillWidth().fillHeight()";
    let button = "ZStack(alignment: .topLeading) { Rect().frame(width: 80, height: 40).onTap { } }.fillWidth().fillHeight()";
    let pages = RefCell::new(Vec::<Page>::new());
    let places = || [offset(&pages.borrow()[0], 20., 20.), offset(&pages.borrow()[1], 20., 20.)];
    let notch = |x: f64| move |page: &Page, _: &Heard| page.scroll([x, 20.], [0., -30.], false, 0);
    let (first, second) = (notch(20.), notch(60.));
    run(source, [200., 200.], &[
        &|page, heard| *pages.borrow_mut() = [("list", FULL_LIST, false), ("strip", strip, true), ("button", button, true)].map(|(slot, source, through)| embed(page, slot, source, heard, through)).into(),
        &|_, _| (),
        &first,
        &|page, _| page.wait(2.),
        &|_, _| assert_eq!(places(), [0., 30.]),
        &second,
        &|page, _| page.wait(2.),
        &|page, heard| {
            assert_eq!(places(), [30., 30.]);
            embed(page, "button", button, heard, false);
        },
        &|_, _| (),
        &second,
        &|page, _| page.wait(2.),
        &|_, _| assert_eq!(places(), [30., 30.]),
    ]);
}

#[test]
fn a_wheel_goes_to_the_list_or_the_inner_page_that_is_on_top() {
    let media = r#"Media("child").fillWidth().fillHeight()"#;
    for (layers, expected) in [
        (format!("{media}\n{FULL_LIST}"), [60., 0.]),
        (format!("{FULL_LIST}\n{media}.onScroll {{ }}"), [0., 60.]),
        (format!("{FULL_LIST}\nif shown {{ {media} }}"), [30., 30.]),
    ] {
        let source = format!("state shown = true\non hide() {{ shown = false }}\nZStack(alignment: .topLeading) {{ {layers} }}.fillWidth().fillHeight()");
        let child = RefCell::new(None::<Page>);
        let turn = |precise: bool| move |page: &Page, _: &Heard| page.scroll([20., 20.], [0., -30.], precise, 0);
        let (notched, precise) = (turn(false), turn(true));
        let hide: Step<'_> = &|page, _| {
            page.wait(2.);
            assert!(page.handle("hide", &[]));
        };
        run(&source, [200., 200.], &[
            &|page, heard| *child.borrow_mut() = Some(embed(page, "child", FULL_LIST, heard, false)),
            &|_, _| (),
            &notched,
            hide,
            &|_, _| (),
            &precise,
            &|page, _| page.wait(2.),
            &|page, _| assert_eq!([offset(page, 20., 20.), offset(child.borrow().as_ref().unwrap(), 20., 20.)], expected, "{layers}"),
        ]);
    }
}

#[test]
fn a_press_reaches_a_page_inside_an_inner_page_that_lets_presses_through() {
    let source = r#"ZStack(alignment: .topLeading) { for name in ["below", "layer"] key name { Media(name).fillWidth().fillHeight() } }.fillWidth().fillHeight()"#;
    let tapped = |name: &str| format!("Rect().fillWidth().fillHeight().onTap {{ emit(\"{name}\") }}");
    let layer = r#"ZStack(alignment: .topLeading) { Media("pane").frame(width: 100, height: 100) }.fillWidth().fillHeight()"#;
    let taps = Heard::default();
    run(source, [200., 200.], &[
        &|page, _| {
            embed(page, "below", &tapped("below"), &taps, false);
            let layer = embed(page, "layer", layer, &taps, true);
            embed(&layer, "pane", &tapped("pane"), &taps, false);
        },
        &|_, _| (),
        &|_, _| (),
        &|page, _| click(page, 50., 50.),
        &|page, _| click(page, 150., 150.),
    ]);
    assert_eq!(tidy(taps.take()), ["pane pane", "below below"]);
}

#[test]
fn an_overlay_keeps_its_open_menu_and_the_focus_of_the_window() {
    let source = r#"
        state text = ""
        VStack(spacing: 0) {
            TextField("Search", text: $text).frame(width: 200, height: 40).onChange { emit("typed", newValue) }
            ZStack(alignment: .topLeading) { Media("below").fillWidth().fillHeight()
                Media("above").fillWidth().fillHeight() }.frame(width: 200, height: 260)
            Rect().frame(width: 0, height: 0).takesFocus(false)
        }
    "#;
    let below = "Rect().fillWidth().fillHeight().takesFocus(false).onTap { }";
    let above = r#"ZStack(alignment: .topLeading) { TextField("Name").frame(width: 200, height: 30) }.fillWidth().fillHeight()"#;
    let typed = |page: &Page, heard: &Heard, letter: &'static str| {
        press(page, letter);
        heard.take()
    };
    let events = watched(source, [200., 300.], |index, page, _| {
        let heard = Heard::default();
        match index {
            0 => {
                embed(page, "below", below, &heard, false);
                embed(page, "above", above, &heard, true);
            }
            1 => (),
            2 => click(page, 20., 20.),
            3 => _ = typed(page, &heard, "a"),
            4 => click(page, 100., 200.),
            5 => _ = typed(page, &heard, "b"),
            6 => right(page, 20., 55.),
            7 => assert!(page.shows_menu()),
            8 => click(page, 195., 295.),
            9 => assert!(!page.shows_menu()),
            _ => return false,
        }
        page.wait(1. / 60.);
        true
    });
    assert_eq!(tidy(events), ["typed a", "typed ab"]);
}

#[test]
fn a_file_dropped_onto_a_scrolled_list_hits_the_scrolled_row() {
    let source = r#"ScrollView { VStack(spacing: 0) { for i in [0, 1, 2, 3] key i { Rect().frame(width: 200, height: 100).onDropHover { emit("over", i, hovering) }.onDrop { emit("drop", i, files.count) } } } }.frame(width: 200, height: 100)"#;
    let events = watched(source, [200., 100.], |index, page, heard| {
        match index {
            0 => page.scroll([100., 50.], [0., -100.], true, 0),
            1 => page.wait(1.),
            2 => carry_file(page, 100., 50.),
            3 => assert_eq!(tidy(heard.borrow().clone()), ["over 1 true"]),
            4 => let_file_go(page, 100., 50.),
            _ => return false,
        }
        true
    });
    assert_eq!(tidy(events), ["over 1 true", "drop 1 1", "over 1 false"]);
}

#[test]
fn a_control_click_is_a_menu_on_the_mac_and_a_tap_with_control_elsewhere() {
    let source = r#"Rect().fillWidth().fillHeight().onTap { emit("tap", contains(modifiers, "ctrl")) }.onMenu { emit("asked") }"#;
    let control = |page: &Page, button: MouseButton| {
        let (position, modifiers) = (at(50., 50.), Modifiers { control: true, ..Default::default() });
        page.input(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }));
        page.input(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }));
    };
    let events = watched(source, [100., 100.], |index, page, _| {
        match index {
            0 => click(page, 50., 50.),
            1 => control(page, MouseButton::Left),
            2 => control(page, MouseButton::Right),
            _ => return false,
        }
        true
    });
    assert_eq!(tidy(events), ["tap false", if cfg!(target_os = "macos") { "asked" } else { "tap true" }, "asked"]);
}

const NAMED: &str = r#"state text = ""
    TextField("Name", text: $text).frame(width: 240, height: 240).onChange { emit("typed", newValue) }"#;

#[test]
fn opening_an_edit_menu_over_undo_does_not_undo_the_edit() {
    let events = watched(NAMED, [240., 240.], |index, page, heard| {
        match index {
            0 => click(page, 120., 120.),
            1 => press(page, "a"),
            2 => right(page, 120., 48.),
            3 => {
                assert_eq!(tidy(heard.borrow().clone()), ["typed a"]);
                assert!(page.shows_menu());
                click(page, 120., 48.);
            }
            4 => assert!(!page.shows_menu()),
            _ => return false,
        }
        page.wait(0.2);
        true
    });
    assert_eq!(tidy(events), ["typed a", "typed"]);
}

#[test]
fn an_edit_menu_of_an_inner_page_takes_its_own_presses() {
    let source = r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 20)
        Media("child").frame(width: 200, height: 380) }"#;
    let child = r#"state text = "word"
        VStack { TextField("Name", text: $text).frame(width: 180, height: 30).onChange { emit("typed", newValue) } }"#;
    let heard = Heard::default();
    run(source, [200., 400.], &[
        &|page, _| _ = embed(page, "child", child, &heard, false),
        &|_, _| (),
        &|page, _| right(page, 100., 210.),
        &|page, _| {
            assert!(page.shows_menu());
            pick(page, "Select All");
        },
        &|page, _| {
            assert!(!page.shows_menu());
            press(page, "x");
        },
        &|page, _| right(page, 100., 210.),
        &|page, _| {
            assert!(page.shows_menu());
            click(page, 5., 5.);
        },
        &|page, _| assert!(!page.shows_menu()),
    ]);
    assert_eq!(tidy(heard.take()), ["child typed x"]);
}

struct Clock(Heard);

impl Program for Clock {
    fn event(&mut self, _: &Page, name: &str, args: &[Input<'_>]) {
        self.0.borrow_mut().push(format!("{name}{}", shown(args)));
    }

    fn call(&mut self, page: &Page, call: Call, name: &str, _: &[Input<'_>]) {
        if name == "time.now" {
            assert!(page.answer(call, Ok(Input::Int(1000))));
        }
    }
}

#[test]
fn a_source_has_its_value_by_the_first_press() {
    let _guard = exclusive();
    let options = Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
    let source = "import time\nstate now = 0 from time.now(1000)\nRect().fillWidth().fillHeight().onTap { emit(\"now\", now > 0) }";
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let pictures: PictureSource = Rc::new(|_| None);
    let environment = Environment::new(&[], &[]).unwrap();
    let document = Document { bytes: &bytes, trust: Trust::App, is_dark: false, is_right_to_left: false, is_fixture: false, background: None, glass: None, state: &[], functions: &[], environment, pictures, models: Vec::new(), sounds: None, fonts: None, menu: None, checks_words: false };
    let heard = Heard::default();
    picture(document, [100., 100.], 1., Clock(heard.clone()), |index, page| {
        page.wait(1. / 60.);
        if index == 1 {
            click(page, 50., 50.);
        }
        index < 3
    }).unwrap();
    assert_eq!(tidy(heard.take()), ["now true"]);
}

#[test]
fn the_second_button_keeps_a_slider_drag_in_an_inner_page() {
    let child = r#"state volume = 0
        Slider(value: $volume, min: 0, max: 4, step: 1).frame(width: 200, height: 60).onChange { emit("changed", newValue) }"#;
    let inner = r#"VStack(spacing: 0) { Rect().frame(width: 200, height: 40)
        Media("child").frame(width: 200, height: 60) }"#;
    let outer = r#"state volume = 0
        VStack(spacing: 0) { Rect().frame(width: 200, height: 40)
        Slider(value: $volume, min: 0, max: 4, step: 1).frame(width: 200, height: 60).onChange { emit("changed", newValue) } }"#;
    let mut seen = Vec::new();
    for (source, is_inner) in [(outer, false), (inner, true)] {
        for second in [[100., 20.], [100., 70.]] {
            let heard = Heard::default();
            let events = watched(source, [200., 100.], |index, page, _| {
                page.wait(1. / 60.);
                match index {
                    0 => {
                        if is_inner {
                            embed(page, "child", child, &heard, false);
                        }
                    }
                    1 => (),
                    2 => hold(page, 8., 70.),
                    3 => right(page, second[0], second[1]),
                    4 => mouse_at(page, 150., 70., true),
                    5 => let_go(page, 150., 70.),
                    _ => return false,
                }
                true
            });
            seen.push(tidy([events, heard.take()].concat()).len());
        }
    }
    assert_eq!(seen, [2, 2, 2, 2], "window then inner page, second press outside and inside the slider");
}

enum Cue {
    At(f32, f32, Vec<String>),
    Through,
    Hide,
}

#[test]
fn an_overlay_leaves_to_the_page_below_what_its_controls_do_not_take() {
    let inputs = r#".onTap { emit("tap") }.onHover { emit("hover", hovering) }.onMenu { emit("menu") }.onMagnify { emit("pinch") }.onDrop { emit("drop") }"#;
    let source = r#"state shown = true
        ZStack(alignment: .topLeading) { Media("below").fillWidth().fillHeight()
        Media("above").fillWidth().fillHeight() }.fillWidth().fillHeight()"#;
    let below = format!("ScrollView {{ Rect().frame(width: 200, height: 900){inputs} }}.fillWidth().fillHeight()");
    let above = format!(r##"state shown = true
        on hide() {{ shown = false }}
        ZStack(alignment: .topLeading) {{
            Rect().frame(width: 40, height: 40).background("#FF0000").margin(leading: 10, top: 10)
            Media("unclaimed").frame(width: 40, height: 40).margin(leading: 60, top: 10)
            if shown {{ ZStack {{ Media("claimed").frame(width: 40, height: 40) }}.frame(width: 40, height: 40).margin(leading: 120, top: 10){inputs} }}
        }}.fillWidth().fillHeight()"##);
    let all = |name: &str, scrolls: bool| {
        let mut events: Vec<String> = ["hover true", "tap", "menu", "pinch", "pinch", "drop"].iter().map(|event| format!("{name} {event}")).collect();
        events.extend(scrolls.then(|| "below scrolls".to_owned()));
        events.push(format!("{name} hover false"));
        events
    };
    let heard = Heard::default();
    let pages = RefCell::new(Vec::<Page>::new());
    let nothing = Vec::new();
    let points = [(30., 30.), (80., 30.), (28., 178.)];
    let mut cues: Vec<Cue> = points.iter().map(|&(x, y)| Cue::At(x, y, nothing.clone())).collect();
    cues.extend([Cue::At(140., 30., all("above", false)), Cue::Through]);
    cues.extend(points.iter().map(|&(x, y)| Cue::At(x, y, all("below", true))));
    cues.extend([Cue::At(140., 30., all("above", true)), Cue::Hide, Cue::At(140., 30., all("below", true))]);
    let mut seen = Vec::new();
    let mut scrolled = false;
    watched(source, [200., 200.], |index, page, _| {
        page.wait(1. / 60.);
        if index == 0 {
            *pages.borrow_mut() = vec![embed(page, "below", &below, &heard, false), embed(page, "above", &above, &heard, false)];
            return true;
        }
        let (number, part) = ((index as usize).saturating_sub(3) / 4, (index as usize).saturating_sub(3) % 4);
        if index < 3 {
            return true;
        }
        let Some(cue) = cues.get(number) else { return false };
        match (cue, part) {
            (&Cue::At(x, y, _), 0) => {
                heard.take();
                mouse_at(page, x, y, false);
                click(page, x, y);
                right(page, x, y);
                for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
                    page.input(PlatformInput::Pinch(gpui::PinchEvent { position: at(x, y), delta: 0., phase, ..Default::default() }));
                }
                carry_file(page, x, y);
                let_file_go(page, x, y);
                page.input(PlatformInput::Scroll(ScrollEvent { position: at(x, y), delta: ScrollDelta::Pixels(at(0., -30.)), ..Default::default() }));
            }
            (&Cue::At(x, y, _), 1) => {
                let below = pages.borrow()[0].clone();
                scrolled = offset(&below, f64::from(x), f64::from(y)) != 0.;
                if scrolled {
                    page.scroll([x.into(), y.into()], [0., 30.], true, 0);
                }
                mouse_at(page, -10., -10., false);
            }
            (Cue::At(x, y, expected), 2) => {
                let mut events = tidy(heard.take());
                if scrolled {
                    events.insert(events.len().saturating_sub(1), "below scrolls".to_owned());
                }
                if events != *expected {
                    seen.push(format!("cue {number} at {x} {y}: {events:?}"));
                }
            }
            (Cue::Through, 0) => {
                let shown = embed(page, "above", &above, &heard, true);
                pages.borrow_mut()[1] = shown;
            }
            (Cue::Hide, 0) => assert!(pages.borrow()[1].handle("hide", &[])),
            _ => (),
        }
        true
    });
    assert_eq!(seen, Vec::<String>::new());
}

#[test]
fn a_notch_passes_on_to_the_window_at_the_end_of_the_list_of_an_inner_page() {
    let source = r#"
        ScrollView { VStack {
            Media("child").frame(width: 200, height: 60)
            Rect().frame(width: 200, height: 300).onTap { emit("below") }
        } }
    "#;
    let child = r#"ScrollView { Rect().frame(width: 200, height: 200).onTap { emit("card") } }"#;
    let heard = Heard::default();
    let notch: Step<'_> = &|page, _| page.scroll([50., 30.], [0., -100.], false, 0);
    let press: Step<'_> = &|page, _| {
        page.wait(2.);
        click(page, 50., 30.);
    };
    let events = RefCell::new(Vec::new());
    let mut next = 0;
    let first: Step<'_> = &|page, _| _ = embed(page, "child", child, &heard, false);
    let idle: Step<'_> = &|_, _| ();
    let steps = [first, idle, notch, press, notch, press, notch, press];
    watched(source, [200., 200.], |_, page, window| {
        let Some(step) = steps.get(next) else {
            events.borrow_mut().extend(tidy(window.take()));
            return false;
        };
        next += 1;
        page.wait(1. / 60.);
        step(page, &heard);
        true
    });
    assert_eq!((tidy(heard.take()), events.take()), (vec!["child card".to_owned(), "child card".to_owned()], vec!["below".to_owned()]));
}

fn command(page: &Page) -> Option<String> {
    loom_bridge::with_page(page.0.id, |page| page.edit_menus().open().and_then(|menu| menu.selected.map(|row| menu.rows[row].title.clone()))).flatten()
}

#[test]
fn arrows_step_through_the_enabled_edit_commands_and_return_runs_one() {
    let keys = [("up", "Select All"), ("down", "Undo"), ("down", "Paste"), ("space", "Paste"), ("up", "Undo")];
    let events = watched(NAMED, [240., 240.], |index, page, _| {
        match index {
            0 => click(page, 120., 120.),
            1 => press(page, "a"),
            2 => right(page, 120., 48.),
            3 => assert!(page.shows_menu(), "opened"),
            4..14 => {
                let (key, title) = keys[(index as usize - 4) / 2];
                if index % 2 == 0 {
                    press(page, key);
                } else {
                    assert_eq!((page.shows_menu(), command(page).as_deref()), (true, Some(title)), "{key}");
                }
            }
            14 => press(page, "enter"),
            15 => {
                assert!(!page.shows_menu());
                right(page, 120., 48.);
            }
            16 => {
                assert!(page.shows_menu());
                press(page, "escape");
            }
            17 => {
                assert!(!page.shows_menu());
                press(page, "b");
            }
            _ => return false,
        }
        page.wait(0.2);
        true
    });
    assert_eq!(tidy(events), ["typed a", "typed", "typed b"]);
}

#[test]
fn typing_with_an_open_edit_menu_selects_a_command_and_leaves_the_text_alone() {
    let events = watched(NAMED, [240., 240.], |index, page, _| {
        let open = |page: &Page| right(page, 14., 120.);
        match index {
            0 => click(page, 120., 120.),
            1 => ["w", "o", "r", "d"].into_iter().for_each(|letter| page.type_character(letter)),
            2 => open(page),
            3 => {
                assert!(page.shows_menu(), "opened");
                page.commit("p");
            }
            4 => assert_eq!((page.shows_menu(), command(page).as_deref()), (true, Some("Paste")), "after a letter"),
            _ => return false,
        }
        page.wait(0.2);
        true
    });
    assert_eq!(tidy(events), ["typed w", "typed wo", "typed wor", "typed word"]);
}
