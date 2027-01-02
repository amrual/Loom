use std::collections::BTreeSet;

use crate::{
    desktop_input::{Screen, near},
    picture::Picture,
    pointer::surface,
};
use loom_runtime::{
    display::{Grid, Step},
    model::{Frame, Value},
    page::Surface,
    session::Input,
};

fn shot(parts: &str) -> Picture {
    let source = format!("ZStack(alignment: .topLeading) {{ {parts} }}.frame(width: 120, height: 20).margin(10)");
    Screen::open(&source, surface(140., 40.)).picture()
}

fn track(color: &str, width: i32) -> String {
    format!("Rect().background({color}).cornerRadius(2).frame(width: {width}, height: 4).offset(x: 0, y: 8)")
}

#[test]
fn a_plain_slider_has_a_round_knob_as_tall_as_the_view() {
    let knob = "Circle().background(\"#ffffff\").frame(width: 20, height: 20).shadow(color: \"#000000\", opacity: 0.25, radius: 2, x: 0, y: 1).offset(x: 50, y: 0)";
    let drawn = shot(&format!("{}; {}; {knob}", track(".blue", 120), track(".red", 60)));
    let slider = |value: &str| shot(&format!("Slider({value}).background(.blue).frame(width: 120, height: 20)"));
    assert_eq!(slider("0.5).tint(.red"), drawn);
    assert_eq!(slider("0.5).foreground(.red"), drawn);
    assert_ne!(slider("0.6).tint(.red"), drawn);
}

#[test]
fn a_track_slider_has_a_flat_knob_with_a_ring() {
    let knob = "Circle().background(.black).frame(width: 20, height: 20).offset(x: 50, y: 0); Circle().background(.green).frame(width: 18, height: 18).offset(x: 51, y: 1)";
    let slider = "Slider(0.5, lineWidth: 4).tint(.red).background(.blue).foreground(.green).borderColor(.black).frame(width: 120, height: 20)";
    let filled = "ZStack(alignment: .topLeading) { Rect().background(.red).cornerRadius(2).frame(width: 60, height: 4) }.frame(width: 120, height: 4).cornerRadius(2).clip().offset(x: 0, y: 8)";
    assert_eq!(shot(slider), shot(&format!("{}; {filled}; {knob}", track(".blue", 120))));
}

#[test]
fn a_click_on_a_padded_slider_follows_its_track() {
    for (option, track) in [("", 200.), (", knob: 20", 180.), (", lineWidth: 3", 200.)] {
        for (right_to_left, padding, inset) in [(false, "leading: 40, trailing: 10", 40.), (true, "h: 25", 25.), (true, "leading: 40, trailing: 10", 40.)] {
            let source = format!("state v = 50.0\nSlider(value: $v, min: 0, max: 100{option}).padding({padding}).frame(width: 250, height: 22)");
            let mut screen = Screen::open(&source, Surface { right_to_left, ..surface(250., 22.) });
            let start = inset + (200. - track) / 2. + track / 4.;
            screen.click(if right_to_left { 250. - start } else { start }, 11.);
            let Value::Double(value) = screen.value("v") else { panic!("{:?}", screen.value("v")) };
            assert!(near(value, 25., 0.5), "{option} {right_to_left}: {value}");
        }
    }
}

#[test]
fn view_padding_keeps_the_track_value_in_both_reading_directions() {
    for (option, end) in [("", 0.), (", lineWidth: 3", 0.), (", knob: 20", 10.)] {
        let source = format!(r#"
            state amount = 25
            ZStack(alignment: .topLeading) {{
                Rect().frame(width: 260, height: 400).onTap {{ emit("back") }}
                Slider(value: $amount, min: 0, max: 100{option}).frame(width: 240, height: 40)
                    .padding(leading: 40).onChange {{ emit("value", newValue) }}
            }}"#);
        for right_to_left in [false, true] {
            let mut screen = Screen::open(&source, Surface { right_to_left, ..surface(260., 400.) });
            for value in [75., 25.] {
                let along = 40. + end + (200. - 2. * end) * value / 100.;
                screen.click(if right_to_left { 260. - along } else { along }, 20.);
                let found: BTreeSet<_> = screen.take().into_iter().collect();
                assert_eq!(found, BTreeSet::from([format!("value {value}")]), "{option} {right_to_left}");
            }
        }
    }
}

#[test]
fn the_pointer_and_scrubber_follow_a_padded_track_after_turning() {
    let mut screen = Screen::open(r#"
        state amount = 25
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 260, height: 400).onTap { emit("back") }
            Slider(value: $amount, min: 0, max: 100, lineWidth: 3).frame(width: 240, height: 40).padding(leading: 40).rotation(180)
                .onScrub { emit("scrub", phase, value) }.onChange { emit("value", newValue) }
        }
    "#, surface(260., 400.));
    for (x, value) in [(90., 75), (190., 25)] {
        screen.move_to(x, 20.);
        assert_eq!(screen.take(), [format!("scrub hover {value}")]);
        screen.click(x, 20.);
        assert!(screen.take().contains(&format!("value {value}")), "{x}");
    }
}

#[test]
fn a_progress_bar_with_an_empty_range_draws_the_empty_track() {
    let bar = |arguments: &str| Screen::open(
        &format!("ZStack(alignment: .topLeading) {{ Rect().frame(width: 260, height: 400); Progress({arguments}).frame(width: 120, height: 6) }}"),
        surface(260., 400.),
    ).picture();
    assert_eq!(bar("0.5, min: 0, max: 0"), bar("0"));
    assert_ne!(bar("0.5"), bar("0"));
}

#[test]
fn a_click_follows_a_rotated_track_with_padding_on_one_side() {
    let source = r##"state v = 50.0
        VStack { Slider(value: $v, min: 0, max: 100).tint("#ff0000").background("#0000ff").padding(leading: 40).frame(width: 240).rotation(90).margin(120) }"##;
    let mut screen = Screen::open(source, surface(400., 500.));
    let track = frames(&screen)[0];
    let x = track.x + track.width / 2.;
    let y = track.y + track.height / 2. - 50.;
    let picture = screen.picture();
    assert_eq!(picture.pixels[y as usize * picture.width + x as usize], [0, 0, 255, 255]);
    screen.click(x, y);
    let Value::Double(value) = screen.value("v") else { panic!("{:?}", screen.value("v")) };
    assert!(near(value, 25., 0.5), "{value}");
}

fn value(screen: &Screen) -> f64 {
    let Value::Double(value) = screen.value("v") else { panic!("{:?}", screen.value("v")) };
    value
}

fn reading(slider: &str, right_to_left: bool) -> Screen {
    let source = format!("state v = 50.0\nVStack(spacing: 10) {{ Slider(value: $v, min: 0, max: 100{slider} }}");
    Screen::open(&source, Surface { right_to_left, ..surface(200., 20.) })
}

#[test]
fn a_click_maps_from_the_leading_end_of_the_reading_direction() {
    let sized = ").frame(width: 200, height: 20)";
    for (option, direction, right_to_left, x, expected, accuracy) in [
        ("", "", true, 50., 75., 0.5),
        (", lineWidth: 3", "", true, 50., 75., 1.),
        (", knob: 17", "", true, 8.5 + 183. * 0.25, 75., 1.),
        ("", "", false, 50., 25., 0.5),
        ("", ".layoutDirection(.leftToRight)", true, 50., 25., 0.5),
    ] {
        let mut screen = reading(&format!("{option}{sized}{direction}"), right_to_left);
        screen.click(x, 10.);
        assert!(near(value(&screen), expected, accuracy), "{option}{direction} {right_to_left}: {}", value(&screen));
    }
}

#[test]
fn arrow_keys_move_the_knob_the_way_they_point() {
    let mut screen = reading(", step: 10).frame(width: 200, height: 20)", true);
    screen.tab();
    screen.key("left");
    assert!(near(value(&screen), 60., 0.001), "{}", value(&screen));
    screen.key("right");
    screen.key("right");
    assert!(near(value(&screen), 40., 0.001), "{}", value(&screen));
}

#[test]
fn a_vertical_slider_is_not_mirrored() {
    let source = "state v = 0.25\nVStack { Slider(v, step: 0.1, vertical: true).frame(width: 30, height: 120) }";
    let shot = |right_to_left| Screen::open(source, Surface { right_to_left, ..surface(30., 120.) }).picture();
    assert_eq!(shot(true), shot(false));
}

#[test]
fn a_progress_bar_fills_from_the_leading_end_of_the_reading_direction() {
    let shots = |view: String, right_to_left| {
        let source = format!("state v = 0.25\nVStack {{ {view} }}.margin(10)");
        let mut screen = Screen::open(&source, Surface { right_to_left, ..surface(140., 30.) });
        [0.25, 0.5].map(|value| {
            screen.set("v", Input::Double(value));
            screen.picture()
        })
    };
    let bar = |color, width| format!("Rect().background({color}).cornerRadius(3).frame(width: {width}, height: 6).offset(x: 40, y: 4)");
    let bars = format!("ZStack(alignment: .topLeading) {{ {}; {} }}", bar(".blue", "80"), bar(".red", "80 * v"));
    let progress = "Progress(v).tint(.red).background(.blue).padding(leading: 40, top: 4)";
    let ltr = ".layoutDirection(.leftToRight)";
    for right_to_left in [false, true] {
        for (modifier, same) in [("", ""), (".flipsForRightToLeft()", ""), (ltr, ltr)] {
            let [shown, expected] = [progress.to_owned() + modifier, bars.clone() + same]
                .map(|view| shots(view + ".frame(width: 120, height: 10)", right_to_left));
            assert_eq!(shown, expected, "{modifier} {right_to_left}");
        }
    }
}

#[test]
fn a_mirrored_slider_leaves_clicks_beside_its_frame_to_the_next_view() {
    let source = r#"state v = 50.0
        HStack(spacing: 0) {
            Rect().frame(width: 60, height: 22).onTap { v = 1 }.id("next")
            Slider(value: $v, min: 0, max: 100).padding(trailing: 40).frame(width: 200)
        }"#;
    let mut screen = Screen::open(source, Surface { right_to_left: true, ..surface(260., 22.) });
    let next = screen.place("next");
    screen.click(next.x + 10., next.y + next.height / 2.);
    assert_eq!(screen.value("v"), Value::Int(1));
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

fn frames(screen: &Screen) -> Vec<Frame> {
    screen.fills().into_iter().map(|(shell, _)| shell.frame).collect()
}

fn drawn(control: &str, width: f64, height: f64, scale: f64) -> Vec<Frame> {
    let grid = Grid { factor: 1., backing: scale };
    let source = format!("VStack(spacing: 0) {{ {control}.frame(width: {width:?}, height: {height:?}) }}");
    frames(&Screen::open(&source, Surface { grid, ..surface(width, height) }))
}

#[test]
fn padding_insets_the_slider_and_progress_bar() {
    let source = r#"state v = 50.0
        VStack(spacing: 0) {
            Slider(value: $v, min: 0, max: 100).padding(10).frame(width: 220)
            Progress(0.5).padding(10).frame(width: 220)
        }"#;
    let screen = Screen::open(source, surface(220., 68.));
    assert_eq!(frames(&screen), [
        frame(10., 19., 200., 4.), frame(10., 19., 100., 4.), frame(99., 10., 22., 22.),
        frame(10., 52., 200., 6.), frame(10., 52., 100., 6.),
    ]);
}

#[test]
fn the_knob_of_a_plain_slider_stays_inside_the_view() {
    let shown = |fraction: f64| drawn(&format!("Slider({fraction:?})"), 200., 22., 1.);
    assert_eq!(shown(0.5), [frame(0., 9., 200., 4.), frame(0., 9., 100., 4.), frame(89., 0., 22., 22.)]);
    let knobs = [0., 0.05, 0.95, 1.].map(|fraction| shown(fraction).last().unwrap().x);
    assert_eq!(knobs, [0., 0., 178., 178.]);
}

#[test]
fn a_progress_bar_is_as_tall_as_the_view_and_has_no_knob() {
    assert_eq!(drawn("ProgressBar(0.25)", 200., 6., 1.), [frame(0., 0., 200., 6.), frame(0., 0., 50., 6.)]);
    let bar = r##"ProgressBar(0.5, lineWidth: 3).foreground("#aabbcc")"##;
    assert_eq!(
        drawn(bar, 200., 6., 1.),
        [frame(0., 0., 200., 6.), frame(0., 0., 100., 6.)]
    );
}

#[test]
fn a_progress_bar_replacing_a_slider_drops_the_knob() {
    let source = r#"state slider = true
        state bar = false
        state v = 0.5
        VStack(spacing: 10) {
            if slider { Slider(v).frame(width: 200, height: 20).id("s") }
            if bar { ProgressBar(value: 0.5).frame(width: 200, height: 4).id("p") }
        }"#;
    let mut screen = Screen::open(source, surface(200., 20.));
    assert_eq!(frames(&screen)[2], frame(90., 0., 20., 20.));
    screen.set("slider", Input::Bool(false));
    assert!(screen.page.named_instance("s").is_none());
    screen.set("bar", Input::Bool(true));
    assert_eq!(frames(&screen), [frame(0., 8., 200., 4.), frame(0., 8., 100., 4.)]);
}

#[test]
fn a_track_slider_ends_on_a_pixel() {
    for (scale, y, width) in [(1., 8., 33.), (2., 8.5, 33.5), (3., 8. + 1. / 3., 33. + 1. / 3.)] {
        let shown = drawn("Slider(0.335, lineWidth: 3)", 100., 20., scale);
        let expected = [frame(0., y, 100., 3.), frame(0., y, width, 3.), frame(width - 10., 0., 20., 20.)];
        assert_eq!(shown[..3], expected, "{scale}");
    }
}

#[test]
fn a_track_slider_resnaps_the_fill_and_knob_when_the_scale_changes() {
    let source = r#"state v = 0.37
        VStack { Slider(v, lineWidth: 3).frame(height: 20).fillWidth() }.padding(h: 20)"#;
    let mut screen = Screen::open(source, surface(401., 20.));
    for (scale, y, width) in [(2., 8.5, 133.5), (1., 8., 133.)] {
        screen.surface.grid.backing = scale;
        screen.frame();
        assert_eq!(frames(&screen), [
            frame(20., y, 361., 3.), frame(20., y, width, 3.),
            frame(10. + width, 0., 20., 20.), frame(11. + width, 1., 18., 18.),
        ]);
        assert_eq!(screen.fills()[0].0.radii, [1.5; 4]);
    }
    for (value, x) in [(0., 20.), (0.01, 20.), (1., 361.)] {
        screen.set("v", Input::Double(value));
        let shapes = frames(&screen);
        assert_eq!(shapes[shapes.len() - 2].x, x);
    }
}

#[test]
fn a_small_knob_moves_between_the_ends_of_its_track() {
    let shown = |value: f64, origin: &str| drawn(&format!("Slider({value:?}, knob: 17){origin}"), 200., 24., 1.);
    let tick = frame(98., 6., 4., 12.);
    for (value, x, width) in [(0.25, 54.25, 45.75), (0.5, 100., 0.), (0.75, 100., 45.75)] {
        let knob = frame(value * 183., 3., 17., 17.);
        assert_eq!(shown(value, ".origin(0.5)"), [frame(8.5, 11., 183., 2.), frame(x, 11., width, 2.), tick, knob]);
    }
    assert_eq!(shown(0.25, ".origin(0.5)")[3], frame(45.75, 3., 17., 17.));
    assert_eq!(shown(0.5, ""), [frame(8.5, 11., 183., 2.), frame(8.5, 11., 91.5, 2.), frame(91.5, 3., 17., 17.)]);
    assert_eq!(drawn("Slider(25, min: 0, max: 100, knob: 17)", 117., 26., 1.), [
        frame(8.5, 12., 100., 2.), frame(8.5, 12., 25., 2.), frame(25., 4., 17., 17.),
    ]);
    let slider = "Slider(25, min: 0, max: 100, origin: 50, knob: 17)";
    assert_eq!(
        drawn(slider, 117., 26., 1.),
        [
            frame(8.5, 12., 100., 2.),
            frame(33.5, 12., 25., 2.),
            frame(56.5, 7., 4., 12.),
            frame(25., 4., 17., 17.),
        ]
    );
    assert_eq!(drawn("Slider(1.0, knob: 30)", 20., 20., 1.)[0].width, 1.);
}

#[test]
fn turning_a_slider_vertical_removes_the_origin_tick() {
    let source = r#"state up = false
        state v = 0.8
        VStack { Slider(value: $v, knob: 12, origin: 0.5, vertical: up).frame(width: 30, height: 100) }"#;
    let mut screen = Screen::open(source, surface(30., 100.));
    assert_eq!(frames(&screen)[2], frame(13., 44., 4., 12.));
    screen.set("up", Input::Bool(true));
    assert_eq!(frames(&screen), [frame(13., 15., 4., 70.), frame(13., 29., 4., 56.), frame(0., 14., 30., 30.)]);
}

fn bipolar() -> Screen {
    let source = r##"state v = 50
        Slider(v, min: -100, max: 100, knob: 17, origin: 0).tint("#0000ff").background("#00ff00")
            .onChange { v = round(newValue); emit("set", v) }
            .onScrub { if phase != "hover" { emit("scrub", phase) } }
            .frame(width: 217, height: 26)"##;
    Screen::open(source, surface(217., 26.))
}

#[test]
fn the_tick_and_fill_share_the_tint_on_both_sides_of_the_origin() {
    let mut screen = bipolar();
    for (value, x, width, knob) in [(50., 108.5, 50., 150.), (-100., 8.5, 100., 0.)] {
        screen.set("v", Input::Double(value));
        assert_eq!(frames(&screen), [
            frame(8.5, 12., 200., 2.), frame(x, 12., width, 2.),
            frame(106.5, 7., 4., 12.), frame(knob, 4., 17., 17.),
        ]);
        let blue = [0., 0., 1., 1.];
        let fills = screen.fills();
        let colors: Vec<_> = fills.iter().map(|(_, color)| *color).collect();
        assert_eq!(colors, [[0., 1., 0., 1.], blue, blue, [1.; 4]]);
        let commands = &screen.page.snapshot().unwrap().display.drawing().unwrap().commands;
        let shadow = commands.iter().find_map(|command| match command.step {
            Step::Shadow { shell, offset, radius, color } => Some((shell, offset, radius, color)),
            _ => None,
        });
        assert_eq!(shadow, Some((fills[3].0, [0., 0.5], 0.75, [0., 0., 0., 0.5])));
    }
}

#[test]
fn the_knob_drags_across_the_origin_and_a_double_click_resets_it() {
    let mut screen = bipolar();
    screen.down(8.5, 13.);
    assert_eq!(screen.take(), ["scrub start", "set -100"]);
    screen.drag_to(158.5, 13.);
    assert_eq!(screen.take(), ["set 50"]);
    screen.drag_to(400., 13.);
    assert_eq!(screen.take(), ["set 100"]);
    screen.up(400., 13.);
    assert_eq!(screen.take(), ["set 100", "scrub end"]);
    screen.click_again(30., 13., 2);
    assert_eq!(screen.take(), ["set 0"]);
}

#[test]
fn a_slider_returns_to_its_plain_appearance() {
    let plain = "Slider(0.5).frame(width: 117, height: 22)";
    let knob = "state k = 17\nSlider(0.5, knob: k, origin: 0.5).frame(width: 117, height: 22)";
    let line = r#"state linear = true
        state v = 0.5
        VStack {
            if linear { Slider(0.5, lineWidth: 3).frame(height: 20).fillWidth() }
            else { Slider(value: $v).fillWidth() }
        }"#;
    let area = surface(117., 22.);
    let expected = Screen::open(plain, area).picture();
    for (source, key, value) in [(knob, "k", Input::Null), (line, "linear", Input::Bool(false))] {
        let mut screen = Screen::open(source, area);
        assert_eq!(screen.fills().len(), 4);
        assert_ne!(screen.picture(), expected);
        screen.set(key, value);
        assert_eq!(screen.fills().len(), 3);
        assert_eq!(screen.picture(), expected);
    }
}

#[test]
fn turning_off_the_scrubber_knob_restores_plain_slider_clicks() {
    let area = surface(200., 22.);
    let open = |option: &str| Screen::open(&format!(r#"state k = 16.0
            state v = 0.5
            Slider(value: $v{option}).frame(width: 200, height: 22).onScrub {{ emit("scrub", phase) }}"#), area);
    let mut plain = open("");
    let picture = plain.picture();
    plain.click(50., 11.);
    let events = plain.take();
    for diameter in [-20., 0.] {
        let mut screen = open(", knob: k");
        screen.set("k", Input::Double(diameter));
        assert_eq!(screen.picture(), picture);
        screen.click(50., 11.);
        assert_eq!(screen.value("v"), Value::Double(0.25));
        assert_eq!(screen.take(), events);
    }
}

#[test]
fn a_click_on_the_middle_of_the_knob_keeps_the_value() {
    for value in [0., 0.3, 0.5, 1.] {
        for (option, width) in [(", knob: 16", 216.), ("", 200.)] {
            let source = format!("state v = {value:?}\nSlider(value: $v{option}).frame(width: {width:?}, height: 20)");
            let mut screen = Screen::open(&source, surface(width, 20.));
            let fills = screen.fills();
            let x = if option.is_empty() { value * width } else { fills.last().unwrap().0.frame.x + 8. };
            screen.click(x.min(width - 1e-10), 10.);
            let Value::Double(kept) = screen.value("v") else { panic!("{:?}", screen.value("v")) };
            assert!(near(kept, value, 1e-9), "{option} {value}: {kept}");
        }
    }
}

#[test]
fn a_value_needs_a_range() {
    let filled = |value: f64, min: f64, max: f64| {
        let shown = drawn(&format!("ProgressBar({value:?}, min: {min:?}, max: {max:?})"), 200., 6., 1.);
        shown.get(1).map_or(0., |fill| fill.width / 200.)
    };
    assert_eq!(filled(30., -10., 90.), 0.4);
    assert_eq!([-20., 100.].map(|value| filled(value, -10., 90.)), [0., 1.]);
    assert_eq!([(5., 5.), (9., 1.)].map(|(min, max)| filled(5., min, max)), [0., 0.]);
}

#[test]
fn the_form_follows_the_options_of_the_slider() {
    let sizes = |options: &str| {
        let shown = drawn(&format!("Slider(0.5{options})"), 200., 22., 1.);
        (shown[0].height, shown[2].height)
    };
    assert_eq!(sizes(""), (4., 22.));
    assert_eq!(sizes(", knob: 17"), (2., 17.));
    assert_eq!(sizes(", lineWidth: 3"), (3., 22.));
    assert_eq!(sizes(", lineWidth: 3, knob: 17"), (3., 22.));
    assert_eq!(drawn("Slider(0.5, lineWidth: -2)", 200., 22., 1.), [frame(89., 0., 22., 22.), frame(90., 1., 20., 20.)]);
}

#[test]
fn a_vertical_slider_takes_its_ring_from_the_value() {
    let hex = |rgb: u32| [16, 8, 0].map(|shift| f64::from(rgb >> shift & 255) / 255.);
    for (value, ring) in [(0, 0x445566), (25, 0x778899), (50, 0x778899)] {
        let source = format!(
            r##"VStack {{ Slider({value}, min: 0, max: 100, origin: 50, vertical: true).tint("#112233").offTint("#445566").borderColor("#778899").foreground("#aabbcc").frame(width: 20, height: 100) }}"##
        );
        let screen = Screen::open(&source, surface(20., 100.));
        if value == 25 {
            assert_eq!(
                frames(&screen),
                [
                    frame(8., 10., 4., 80.),
                    frame(8., 70., 4., 20.),
                    frame(0., 60., 20., 20.),
                ]
            );
            assert_eq!(screen.fills()[1].1[..3], hex(0x112233));
        }
        let shown = screen.page.snapshot().unwrap();
        let mut rings = shown.display.drawing().unwrap().commands.iter().filter_map(|command| match &command.step {
            Step::Border { stroke, .. } => Some(stroke.color),
            _ => None,
        });
        assert_eq!(rings.next().unwrap()[..3], hex(ring), "{value}");
        assert_eq!(screen.fills().last().unwrap().1[..3], hex(0xaabbcc));
    }
    let screen = Screen::open(r##"VStack { Slider(0.5, lineWidth: 3).foreground("#aabbcc").frame(width: 200, height: 22) }"##, surface(200., 22.));
    assert_eq!(screen.fills().last().unwrap().1[..3], hex(0xaabbcc));
}

#[test]
fn every_form_of_slider_reports_its_drag_in_its_own_way() {
    let heard = |options: &str, modifiers: &str, size: (f64, f64), from: (f64, f64), to: (f64, f64)| {
        let source = format!(
            "state v = 0\nVStack {{ Slider(v, min: 0, max: 100{options}){modifiers}.frame(width: {:?}, height: {:?}).onScrub {{ emit(\"scrub\", phase, value) }}.onChange {{ v = newValue; emit(\"set\", newValue) }} }}",
            size.0, size.1
        );
        let mut screen = Screen::open(&source, surface(size.0, size.1));
        screen.down(from.0, from.1);
        screen.drag_to(to.0, to.1);
        let mut events = screen.take();
        events.push("up".into());
        screen.up(to.0, to.1);
        events.extend(screen.take());
        events.retain(|event| !event.starts_with("scrub hover"));
        events
    };
    let (wide, end) = ((200., 80.), (50., 40.));
    assert_eq!(heard("", "", wide, (0., 40.), end), ["set 0", "set 25", "up"]);
    let knob = heard(", knob: 16", "", (216., 80.), (8., 40.), (58., 40.));
    assert_eq!(knob, ["scrub start ", "set 0", "set 25", "up", "set 25", "scrub end "]);
    assert_eq!(heard(", lineWidth: 3", "", wide, (0., 40.), end), ["scrub start ", "set 25", "up", "scrub end ", "set 25"]);
    let linear = |live: bool| {
        let modifiers = format!(".linear([\"live\": {live}, \"scrubUsesControlWidth\": true]).padding(h: 8)");
        heard(", lineWidth: 3", &modifiers, (216., 80.), (8., 40.), (54., 40.))
    };
    assert_eq!(linear(false), ["scrub start ", "scrub move ", "scrub move 25", "up", "scrub end ", "set 23", "scrub move "]);
    assert_eq!(linear(true), ["scrub start ", "set 23", "up", "scrub end ", "set 23", "scrub move "]);
    let vertical = heard(", vertical: true", "", (20., 80.), (10., 40.), (10., 20.));
    assert_eq!(vertical, ["up".to_owned(), format!("set {}", 50. / 60. * 100.)]);
    assert_eq!(heard(", lineWidth: 3", ".linear([\"live\": false]).disabled(true)", wide, (0., 40.), end), ["up"]);
}

#[test]
fn the_knob_reports_the_press_drag_release_and_reset_in_order() {
    let source = r#"state exposure = 50
        Slider(value: $exposure, min: 0, max: 100, step: 39, knob: 40, origin: 35)
            .frame(width: 200, height: 100).onChange { emit("changed", newValue) }"#;
    let mut screen = Screen::open(source, surface(200., 100.));
    screen.down(20., 50.);
    screen.drag_to(60., 50.);
    screen.up(180., 50.);
    screen.click_again(50., 50., 2);
    assert_eq!(screen.take(), ["changed 0", "changed 25", "changed 100", "changed 35"]);

    let mut unbound = Screen::open(r#"Slider(50, min: 0, max: 100, knob: 40)
        .frame(width: 200, height: 100).onChange { emit("changed", newValue) }"#, surface(200., 100.));
    unbound.down(20., 50.);
    unbound.up(100., 50.);
    assert_eq!(unbound.take(), ["changed 0", "changed 50"]);
}

#[test]
fn a_knob_reports_repeated_samples_until_removed() {
    let source = r#"state exposure = 50
        state shown = true
        VStack {
            if shown {
                Slider(value: $exposure, min: 0, max: 100, knob: 40)
                    .frame(width: 200, height: 100).onChange { emit("changed", newValue) }
            }
        }"#;
    let mut screen = Screen::open(source, surface(200., 100.));
    screen.click(100., 50.);
    assert_eq!(screen.take(), ["changed 50", "changed 50"]);
    screen.down(180., 50.);
    screen.set("shown", Input::Bool(false));
    screen.frame_at(1.);
    screen.up(20., 50.);
    assert_eq!(screen.take(), ["changed 100"]);
}

#[test]
fn a_stepped_drag_reports_each_position_and_its_binding() {
    for (max, step, start, end, last, expected) in [
        (4, 1, 50., 150., Some(8.), &["changed 1 1", "changed 3 3", "changed 3 3", "changed 0.16 0.16"][..]),
        (10, 6, 100., 192., None, &["changed 5 5", "changed 9.6 9.6", "changed 9.6 9.6"][..]),
    ] {
        let source = format!(r#"state volume = 0
            Slider(value: $volume, min: 0, max: {max}, step: {step}).frame(width: 200, height: 100)
                .onChange {{ emit("changed", volume, newValue) }}"#);
        let mut screen = Screen::open(&source, surface(200., 100.));
        screen.down(start, 50.);
        for x in [end, end].into_iter().chain(last) {
            screen.drag_to(x, 50.);
        }
        screen.up(last.unwrap_or(end), 50.);
        assert_eq!(screen.take(), expected);
    }
}

#[test]
fn vertical_drags_use_the_padded_knob_limits_or_the_whole_short_track() {
    let source = r#"state volume = 0
        Slider(value: $volume, min: 0, max: 10, step: 1, vertical: true).padding(h: 6, v: 11)
            .frame(width: 30, height: 100).onChange { emit("volume", newValue) }"#;
    let mut screen = Screen::open(source, surface(30., 100.));
    screen.down(15., 81.);
    for y in [50., 19., 2., 81.] {
        screen.drag_to(15., y);
    }
    screen.up(15., 81.);
    let volumes = |screen: &mut Screen| screen.take().iter().map(|event| {
        event.strip_prefix("volume ").unwrap().parse::<f64>().unwrap().trunc()
    }).collect::<Vec<_>>();
    assert_eq!(volumes(&mut screen), [5., 10., 0.]);
    for height in [8., 16.] {
        let source = format!(r#"state volume = 0
            Slider(value: $volume, min: 0, max: 4, step: 1, vertical: true)
                .frame(width: 30, height: {height}).onChange {{ emit("volume", newValue) }}"#);
        let mut screen = Screen::open(&source, surface(30., height));
        screen.click(15., height / 4.);
        assert_eq!(volumes(&mut screen), [3.]);
    }
}

#[test]
fn a_right_click_during_a_drag_keeps_the_drag() {
    let mut screen = Screen::open(
        r#"state volume = 0
        Slider(value: $volume, min: 0, max: 4, step: 1).frame(width: 200, height: 100).onChange { emit("changed", newValue) }"#,
        surface(200., 100.),
    );
    screen.down(8., 50.);
    screen.right_click(8., 50.);
    screen.drag_to(150., 50.);
    screen.up(150., 50.);
    assert_eq!(screen.take(), ["changed 0.16", "changed 3"]);
}

#[test]
fn disabling_the_volume_slider_freezes_a_drag() {
    let source = include_str!("../../../../Tests/Fixtures/interaction-volume-slider.loom");
    let mut screen = Screen::open(source, surface(300., 400.));
    let slider = screen.place("volume");
    let start = crate::desktop_input::at(slider.x + slider.width / 4., slider.y + slider.height / 2.);
    let end = slider.x + slider.width - slider.width / 4.;
    screen.down(start.x, start.y);
    screen.frame();
    let held = screen.value("volume");
    assert!(screen.page.session().values().double(held).unwrap() < 50.);
    screen.set("locked", Input::Bool(true));
    let volume = screen.page.named_instance("volume").unwrap();
    assert!(screen.page.hit_target(start, |id, target| id == volume && target.control.disabled).unwrap().is_some());
    screen.drag_to(end, start.y);
    screen.up(end, start.y);
    assert_eq!(screen.value("volume"), held);
}
