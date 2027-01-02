use super::*;

fn page(body: &str, size: [f64; 2], scale: f32) -> Shown {
    Shown::open_at(&format!("ZStack {{ {body} }}.fillWidth().fillHeight().background(\"#ffffff\")"), size, scale, 0.)
}

#[test]
fn a_picture_leans_with_the_pointer() {
    let open = |modifier: &str| Shown::open(&format!("ZStack {{ Rect().fill(\"#ff0000\").frame(width: 40, height: 40){modifier} }}.fillWidth().fillHeight().id(\"card\")"), 100., 100., 1.);
    let rest = open("").shot();
    let mut tilted = open(".pointerTransform(reference: \"card\", parallaxX: 20, raw: true)");
    assert_eq!(tilted.shot(), rest);
    assert_ne!(tilted.hover(99., 50.).play(180).shot(), rest);
    assert_eq!(tilted.hover(150., 50.).play(180).shot(), rest);
}

#[test]
fn a_checkmark_is_drawn_and_makes_room_for_itself() {
    let icon = |width: u32, height: u32| format!("<svg width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\"><path d=\"M2 2H9V9H2Z\" fill=\"#00aa44\"/></svg>");
    let pictures = Pictures::new().icon("box", &icon(16, 20), PictureLook::default()).icon("tick", &icon(24, 14), PictureLook::default());
    pictures.show();
    let marked = "Image(\"box\").checkmark(\"tick\")";
    assert_eq!(page(&format!("{marked}.id(\"mark\")"), [100.; 2], 1.).size_of("mark"), [24., 20.]);
    let shot = |view: &str| page(view, [40.; 2], 2.).shot();
    let room = ".frame(width: 24, height: 20)";
    let plain = shot(&format!("Image(\"box\"){room}"));
    assert_eq!(shot(&format!("{marked}.selected(false){room}")), plain);
    assert_ne!(shot(&format!("{marked}.selected(true){room}")), plain);
    let pair = shot("Image(\"box\") Image(\"tick\")");
    for frame in ["", ".frame(width: 10, height: 10)", ".frame(width: 36, height: 36)", ".frame(width: 36, height: 36).clip()"] {
        assert_eq!(shot(&format!("{marked}.selected(true){frame}")), pair, "{frame}");
    }
    assert_ne!(shot(&format!("{marked}.selected(true).frame(width: 10, height: 10).clip()")), pair);
    let symbol = ".symbol(size: 12).frame(width: 36, height: 36)";
    assert_eq!(shot(&format!("{marked}.selected(true){symbol}")), shot(&format!("Image(\"box\"){symbol} Image(\"tick\"){symbol}")));
}

#[test]
fn a_view_draws_the_font_features_it_inherits() {
    let shot = |inner: &str, outer: &str| page(&format!("VStack {{ Text(\"1234\").color(\"#000000\"){inner} }}{outer}"), [80., 40.], 2.).shot();
    let raised = shot("", ".fontFeatures([\"sups\"])");
    assert_eq!(raised, shot(".fontFeatures([\"none\", \"sups\"])", ""));
    assert_ne!(raised, shot("", ""));
}

fn gray_pictures() -> Pictures {
    let square = |color: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\" viewBox=\"0 0 20 20\"><rect x=\"2\" y=\"2\" width=\"16\" height=\"16\" fill=\"{color}\"/></svg>");
    let own = PictureLook::default();
    Pictures::new()
        .icon("red", &square("#ff0000"), own)
        .icon("gray", &square("#7f7f7f"), own)
        .icon("own", &square("currentColor"), own)
        .bitmap("cover", [32, 24], 1., |x, y| [(x * 8) as u8, (y * 10) as u8, 200, 255])
}

#[test]
fn a_picture_turns_gray_unless_a_tint_wins() {
    let pictures = gray_pictures();
    pictures.show();
    let cover = |modifiers: &str| page(&format!("Image(\"cover\").contentMode(.fill).frame(width: 60, height: 60){modifiers}"), [100.; 2], 1.).shot();
    let (plain, gray) = (cover(""), cover(".grayscale(linear: true)"));
    assert_ne!(gray, plain);
    assert!(gray.picture.pixels().all(|pixel| { let [r, g, b, _] = pixel.0; r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1 }));
    assert!(gray.rgb(50., 50.) != [255; 3]);
    assert_eq!(cover(".grayscale(linear: false)"), plain);
    assert_eq!(cover(".tint(.accent).grayscale(linear: true)"), cover(".tint(.accent)"));
}

#[test]
fn an_icon_turns_gray_with_the_same_luminance() {
    let pictures = gray_pictures();
    pictures.show();
    let icon = |name: &str, modifiers: &str| page(&format!("Image(\"{name}\").frame(width: 40, height: 40){modifiers}"), [100.; 2], 1.).shot();
    let gray = icon("red", ".grayscale(linear: true)");
    assert_ne!(icon("red", ""), gray);
    assert_eq!(icon("gray", ""), icon("gray", ".grayscale(linear: true)"));
    let named = icon("own", ".color(\"#828282\")");
    assert_eq!(icon("own", ".color(\"#ff0000\").grayscale(linear: true)"), named);
    assert_eq!(gray, named);
}

#[test]
fn a_mask_of_keyframes_cuts_holds_and_goes() {
    let source = include_str!("../../../Devkit/desktop/fixtures/keyframes.mask-rect.loom");
    for dark in [false, true] {
        let open = |source: &str| {
            let mut shown = Shown::open(source, 96., 96., 1.);
            shown.dark(dark);
            shown
        };
        let still = |region: &str| open(&source.replace("reference = false", "reference = true").replace("[0, 0, 64, 64]", region)).shot();
        let mut masked = open(source);
        masked.shot();
        assert_eq!(masked.at(0.5).shot(), still("[16, 12, 24, 20]"), "{dark}");
        let held = masked.at(5.).shot();
        assert_eq!(held, still("[40, 24, 24, 32]"), "{dark}");
        assert_eq!(masked.send("clearTrack", &[]).shot(), still("[0, 0, 64, 64]"), "{dark}");
    }
}

#[test]
fn a_sprite_shows_the_picture_of_a_file() {
    let pictures = Pictures::new().bitmap("two", [2, 1], 1., |x, _| if x == 0 { [0, 0, 0, 255] } else { [255; 4] });
    pictures.show();
    let shot = |body: &str| Shown::open(&format!("import p2d\nspritesheet two(image: \"two\", frame: [2, 1], clips: [\"idle\": [\"frames\": [0]]], columns: 1)\nZStack(align: .topLeading) {{ {body} }}.frame(width: 160, height: 120)"), 160., 120., 1.).shots(&[0., 0.2]);
    let half = |color: &str, x: u32| format!("Rect().fill(\"{color}\").frame(width: 32, height: 32).offset(x: {x}, y: 8)\n");
    assert_eq!(shot("Sprite(\"two\", scale: 32).offset(x: 8, y: 8)"), shot(&(half("#000000", 8) + &half("#ffffff", 40))));
}

#[test]
fn a_rolling_text_has_the_size_of_its_end() {
    let open = |roll: &str| page(&format!("Text(\"$1,234.56\").font(size: 34).id(\"sum\"){roll}"), [320., 160.], 1.);
    let (mut plain, mut pending) = (open(""), open(".roll(pending: true, at: 0)"));
    assert_eq!(pending.size_of("sum"), plain.size_of("sum"));
    assert_ne!(pending.shot(), plain.shot());
}

#[test]
fn filled_and_centered_pictures_round_their_corners_without_a_clip() {
    let pictures = Pictures::new()
        .bitmap("photo", [160, 120], 1., |x, y| [x as u8, y as u8, 90, 255])
        .icon("tile", "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 120\"><rect x=\"0\" y=\"0\" width=\"120\" height=\"120\" fill=\"#2060c0\"/></svg>", PictureLook::default());
    pictures.show();
    let shot = |name: &str, mode: &str, corners: &str| page(&format!("Image(\"{name}\").contentMode(\"{mode}\").frame(width: 80, height: 80){corners}"), [120.; 2], 1.).shot();
    for (name, mode) in [("photo", "fill"), ("photo", "center"), ("tile", "fill"), ("tile", "center")] {
        let rounded = shot(name, mode, ".cornerRadius(40)");
        assert_eq!(rounded, shot(name, mode, ".cornerRadius(40).clip()"), "{name} {mode}");
        assert_ne!(rounded, shot(name, mode, ""), "{name} {mode}");
    }
    for mode in ["fit", "stretch"] {
        assert_eq!(shot("photo", mode, ".cornerRadius(40)"), shot("photo", mode, ""), "{mode}");
    }
}

#[test]
fn the_pattern_of_a_wallpaper_follows_its_options() {
    let pictures = Pictures::new().bitmap("stars", [60, 40], 1., |x, y| [0, 0, 0, if (x / 6 + y / 9) % 3 == 0 { 255 } else { 20 }]);
    pictures.show();
    let wall = |colors: &str, options: &str, modifiers: &str| {
        Shown::open(&format!("ZStack {{ Rect().gradient(colors: [{colors}], type: \"wallpaper\"{options}).frame(width: 120, height: 100){modifiers} }}.fillWidth().fillHeight().background(\"#ffffff\")"), 160., 120., 2.).shots(&[0., 0.1])
    };
    let two = "\"#6080a0\", \"#6080a0\"";
    let stars = ", pattern: \"stars\"";
    let (plain, mixed) = (wall(two, "", ""), wall(two, stars, ""));
    assert_ne!(plain, mixed);
    for options in [", pattern: \"stars\", intensity: 0", ", pattern: \"missing\""] {
        assert_eq!(plain, wall(two, options, ""), "{options}");
    }
    for (options, modifiers) in [(", intensity: 100", ""), (", invert: true", ""), (", patternSize: [300, 100]", ""), (", canvas: [300, 300]", ""), ("", ".cornerRadius(30)"), ("", ".opacity(0.5)")] {
        assert_ne!(mixed, wall(two, &format!("{stars}{options}"), modifiers), "{options}{modifiers}");
    }
    let turn = ".rotation3D(30, axis: \"y\")";
    let flat = wall(two, ", pattern: \"missing\"", turn);
    assert_ne!(flat, wall(two, stars, turn));
    assert_ne!(wall("", stars, ""), wall(two, "", ".hidden(true)"));
}

#[test]
fn a_turned_symbol_keeps_its_shape() {
    let ink = |turn: &str| {
        let shot = page(&format!("Image(\"camera\").symbol(size: 25).color(\"#cc0000\").frame(width: 60, height: 50){turn}"), [160., 80.], 2.).shot();
        let places: Vec<_> = shot.picture.enumerate_pixels().filter(|(.., pixel)| pixel.0[1] < 128).map(|(x, y, _)| [x, y]).collect();
        [0, 1].map(|axis| places.iter().map(|place| place[axis]).max().unwrap() - places.iter().map(|place| place[axis]).min().unwrap() + 1)
    };
    let (upright, turned) = (ink(""), ink(".rotation(90)"));
    assert!(upright[0] > upright[1] + 4, "{upright:?}");
    assert!(upright[0].abs_diff(turned[1]) <= 2 && upright[1].abs_diff(turned[0]) <= 2, "{upright:?} {turned:?}");
}

#[test]
fn a_moving_glass_wave_takes_a_new_level_and_a_still_one_keeps_its_shape() {
    let open = |level: f64, parameters: &str| page_with(
        &format!("state level = {level}\non raise() {{ level = 1.2 }}"),
        &format!("GlassWave(level: level, colors: [\"#f03060\", \"#9050ff\"], {parameters}).frame(width: 120, height: 68).opacity(0.8)"));
    for parameters in ["seed: 1, rest: 24", "seed: 1, disc: 52", "seed: 1, rest: 24, flat: true", "seed: 1, disc: 48, flat: true"] {
        let still = format!("{parameters}, animated: false");
        let mut wave = open(0.3, &still);
        let before = wave.shot();
        wave.send_at(1., "raise", &[]).shot();
        assert_eq!(wave.shots(&[1.1, 1.5, 3.]), before, "{still}");
        assert_eq!(open(1.2, &still).shot(), before, "{still}");
    }
    for parameters in ["seed: 1, rest: 24", "seed: 1, disc: 52"] {
        let shown = |raised: bool| {
            let mut wave = open(0.3, parameters);
            wave.shots(&[0., 0.5]);
            if raised { wave.send("raise", &[]).shot(); }
            wave.shots(&[0.55, 0.6, 0.65, 0.7])
        };
        assert_ne!(shown(true), shown(false), "{parameters}");
    }
}

fn page_with(state: &str, body: &str) -> Shown {
    Shown::open(&format!("{state}\nZStack {{ {body} }}.frame(width: 160, height: 80).background(\"#242424\")"), 160., 80., 1.)
}

fn voice(transition: &str, ink: &str, next: &str) -> Shown {
    page_with(&format!("state shown = true\nstate ink = {ink}\non dim() {{ ink = {next} }}\non hide() {{ shown = false }}"), &format!("
        if shown {{
            ZStack {{
                VoiceBlob(level: 0.5, max: 1, animated: true).color(\"#cc6633\").frame(width: 60, height: 60)
                Circle().fill(ink).frame(width: 40, height: 40).colorAnimation(duration: 0.4)
                Path(\"M0 0 L20 0 L10 18 Z\").fill(\"#66ccff\").frame(width: 20, height: 18)
            }}.transition(\"{transition}|{transition}\")
        }}"))
}

#[test]
fn a_voice_leaves_with_each_kind_of_exit() {
    let empty = page_with("", "").shot();
    for transition in ["fade/0.3/linear", "springGrow@0.1/0.4/spring", "slideRight/0.3/linear"] {
        let mut page = voice(transition, "\"#66ccff\"", "nil");
        page.at(1.).shot();
        page.send_at(1., "hide", &[]).shot();
        let shots = [1.05, 1.1, 1.2].map(|now| page.at(now).shot());
        assert_eq!(distinct(&shots), 3, "{transition}");
        assert!(shots.iter().all(|shot| *shot != empty), "{transition}");
        assert_eq!(page.at(3.).shot(), empty, "{transition}");
    }
}

#[test]
fn a_color_goes_on_changing_while_its_view_leaves() {
    for (ink, next) in [("\"#66ccff\"", "nil"), ("nil", "\"#66ccff\""), ("\"#66ccff\"", "\"#ffcc6680\"")] {
        let leaving = |dims: bool| {
            let mut page = voice("fade/0.3/linear", ink, next);
            page.at(1.).shot();
            if dims {
                page.send_at(1., "dim", &[]).shot();
            }
            page.at(1.04).shot();
            page.send("hide", &[]).shot();
            [1.1, 1.2].map(|now| page.at(now).shot())
        };
        let (still, dimmed) = (leaving(false), leaving(true));
        assert!(still[0] != dimmed[0] && still[1] != dimmed[1], "{ink} {next}");
        let apart = [0, 1].map(|at| still[at].rgb(80., 24.)[2].abs_diff(dimmed[at].rgb(80., 24.)[2]));
        assert!(apart[0] > 0 && apart[1] > 0, "{ink} {next}: {apart:?}");
    }
}

#[test]
fn a_disabled_time_picker_is_fainter() {
    let picker = |modifier: &str| page(&format!("TimePicker(time: [\"hours\": 9, \"minutes\": 30]){modifier}.frame(width: 100, height: 26)"), [160., 80.], 2.).shot();
    let ink = |shot: &Shot| shot.picture.pixels().map(|pixel| 255 - u64::from(pixel.0[1])).sum::<u64>();
    let [enabled, disabled] = ["", ".disabled(true)"].map(picker);
    assert!(0 < ink(&disabled) && ink(&disabled) < ink(&enabled), "{} {}", ink(&disabled), ink(&enabled));
}

#[test]
fn a_color_follows_the_focused_field() {
    let mut page = Shown::open("state name = \"\"\nVStack(spacing: 4) {\n    Rect().fill(focusedField == \"name\" ? \"#cc6633\" : \"#003399\").frame(width: 60, height: 20)\n    TextField(\"Name\", text: $name).id(\"name\").frame(width: 140, height: 24)\n}.frame(width: 160, height: 60)", 160., 60., 1.);
    let color = |page: &mut Shown| page.shot().rgb(80., 14.);
    assert_eq!(color(&mut page), [0, 0x33, 0x99]);
    page.input(&[Touch::Traverse { forward: true }]);
    assert_eq!(color(&mut page), [0xcc, 0x66, 0x33]);
}

#[test]
fn a_leaning_card_keeps_its_anchor_its_depth_its_shadow_and_the_corners_of_its_parent() {
    let card = "Rect().fill(\"#3366cc\").frame(width: 100, height: 70)";
    let lean = |body: &str, options: &str, tail: &str, around: &str| {
        let mut shown = page(&format!("VStack(spacing: 0) {{ ZStack {{ {body}.pointerTransform(reference: \"card\", {options}){tail} }}.frame(width: 100, height: 70).id(\"card\") }}{around}"), [160., 120.], 1.);
        let rest = shown.shot();
        (rest, shown.hover(128., 93.).play(180).shot())
    };
    let bounds = |shot: &Shot| {
        let places: Vec<_> = shot.picture.enumerate_pixels().filter(|(.., pixel)| pixel.0[0] < 120 && pixel.0[2] > 150).map(|(x, y, _)| [x, y]).collect();
        let edge = |axis: usize, last: bool| { let line = places.iter().map(|place| place[axis]); f64::from(if last { line.max().unwrap() + 1 } else { line.min().unwrap() }) };
        [edge(0, false), edge(1, false), edge(0, true), edge(1, true)]
    };
    let (rest, plain) = lean(card, "yaw: 20, perspective: 300", "", "");
    assert_eq!(bounds(&rest), [30., 25., 130., 95.]);
    assert_ne!(plain, rest);
    let deep = lean(card, "yaw: 20, perspective: 300, translateZ: 40", "", "").1;
    let width = |shot: &Shot| { let [left, _, right, _] = bounds(shot); right - left };
    assert!(width(&deep) > width(&plain) + 5., "{:?} {:?}", bounds(&deep), bounds(&plain));
    let anchored = lean(card, "yaw: 20", ".anchor(.leading)", "").1;
    let centered = lean(card, "yaw: 20", "", "").1;
    assert!((bounds(&anchored)[0] - 30.).abs() <= 1. && bounds(&centered)[0] > 31., "{:?} {:?}", bounds(&anchored), bounds(&centered));
    let shaded = lean(&format!("{card}.shadow(color: \"#000000\", radius: 4)"), "yaw: 20, perspective: 300", "", "");
    assert_eq!(bounds(&shaded.1), bounds(&plain));
    assert!(shaded.1 != plain && shaded.1 != shaded.0);
    let (_, round) = lean(card, "yaw: 20, perspective: 300, translateZ: 40", "", ".cornerRadius(16).clip()");
    let [left, top, right, bottom] = bounds(&round);
    assert!(left >= 30. && top >= 25. && right <= 130. && bottom <= 95., "{:?}", bounds(&round));
    assert!([[31., 26.], [128., 26.], [31., 93.], [128., 93.]].iter().all(|&[x, y]| round.rgb(x, y) == [255; 3]));
}

#[test]
fn a_spinner_asks_for_twenty_five_frames_per_second_without_painting_its_page_anew() {
    for look in ["", ".blur(3)"] {
        let shown = Shown::open_at(&format!("Spinner().frame(width: 20, height: 20){look}"), [100., 100.], 1., 0.025);
        let page = shown.page.snapshot().unwrap();
        let scene = page.display.drawing().unwrap();
        assert_eq!(scene.wake, None, "{look}");
        assert!((scene.frame_wake().unwrap() - 0.015).abs() < 0.0001, "{look}");
    }
}

#[test]
fn dust_asks_for_pictures_only_while_its_window_is_active() {
    let media = |still: bool| format!("Rect().frame(width: 120, height: 80).particles(style: \"spoiler\", stationary: {still}, revealed: false)");
    for view in [media(true), media(false), "Text { Span(\"Hidden words\").spoiler() }.font(24)".into()] {
        let mut shown = Shown::open(&view, 200., 160., 1.);
        for (now, inactive, wake) in [(1., false, Some(1. / 30.)), (2., true, None), (4., true, None), (10., false, Some(1. / 30.))] {
            shown.surface.inactive = inactive;
            assert_eq!(shown.at(now).wake(), wake, "{view} {now}");
        }
    }
}

#[test]
fn a_panel_is_drawn_again_only_when_the_pointer_changes_its_views() {
    use crate::desktop::stage::soft::panel::panel_draws;
    let drawn = panel_draws();
    let mut shown = Shown::open(r##"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {
        Panel3D(.texture, width: 2) {
            VStack(spacing: 0) {
                Rect().fill("#ff0000").hoverColor("#00ff00").frame(width: 100, height: 50)
                Rect().fill("#0000ff").frame(width: 100, height: 50)
            }
        }.frame(width: 100, height: 100).material(.unlit)
    }.frame(width: 200, height: 200)"##, 200., 200., 1.);
    shown.shot();
    for (now, x, y, color, drawings) in [
        (0.1, 100., 125., [255, 0, 0], 1), (1., 110., 125., [255, 0, 0], 1), (1.1, 20., 20., [255, 0, 0], 1),
        (1.2, 100., 75., [0, 255, 0], 2), (2., 120., 80., [0, 255, 0], 2),
        (2.1, 120., 125., [255, 0, 0], 3), (3., 120., 130., [255, 0, 0], 3),
    ] {
        let shot = shown.at(now).hover(x, y).at(now).shot();
        assert_eq!(shot.rgb(100., 75.), color, "{x} {y}");
        assert_eq!(panel_draws() - drawn, drawings, "{x} {y}");
    }
}
