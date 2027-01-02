use super::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn square(color: &str, ratio: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" preserveAspectRatio="{ratio}"><rect width="10" height="10" fill="{color}"/></svg>"#)
}

fn framed() -> &'static str {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/><rect x="2" y="3" width="4" height="3" fill="#0000ff"/></svg>"##
}

fn pictures() -> Pictures {
    let own = PictureLook::default();
    let green = PictureLook { is_template: true, tint: Some(0x00ff_00ff), ..own };
    Pictures::new()
        .icon("red", &square("#ff0000", "xMidYMid"), own)
        .icon("blue", &square("#0000ff", "xMidYMid"), own)
        .icon("loose", &square("#ff0000", "none"), own)
        .icon("tile", framed(), own)
        .icon("redGreen", &square("#ff0000", "xMidYMid"), green)
        .icon("blueGreen", &square("#0000ff", "xMidYMid"), green)
        .bitmap("photo", [32, 24], 1., |x, y| [(x * 8) as u8, (y * 10) as u8, 128, if (x / 4 + y / 4) % 3 == 0 { 90 } else { 255 }])
        .bitmap("plate", [24; 2], 2., |x, y| if (6..14).contains(&x) && (6..14).contains(&y) { BLUE } else { RED })
}

fn open(body: &str) -> Shown {
    let mut shown = Shown::open(&format!("ZStack {{ {body} }}"), 60., 60., 2.);
    glass::set_window_effects(true);
    shown.lit();
    shown
}

fn shot(body: &str) -> Shot {
    shot_at(body, 0.)
}

fn shot_at(body: &str, now: f64) -> Shot {
    let pictures = pictures();
    pictures.show();
    let mut shown = open(body);
    shown.shots(&[0., now])
}

#[test]
fn a_legacy_strike_is_visible_and_differs_from_the_ordinary_one() {
    let text = "Text(\"HHH\").color(\"#ff0000\")";
    let [plain, ordinary, legacy, unstruck] = ["", ".strikethrough()", ".strikethrough().strikeStyle(\"legacy\")", ".strikeStyle(\"legacy\")"].map(|strike| shot(&format!("{text}{strike}")));
    assert_ne!(ordinary, plain);
    assert_ne!(legacy, plain);
    assert_ne!(legacy, ordinary);
    assert_eq!(unstruck, plain);
}

#[test]
fn an_icon_is_cut_to_its_frame() {
    for (mode, side) in [("fill", 40), ("center", 6)] {
        let half = side / 2;
        let image = format!("Image(\"red\").contentMode(\"{mode}\").frame(width: {side}, height: {half})");
        assert_eq!(shot(&image), shot(&format!("ZStack {{ {image} }}.frame(width: {side}, height: {half}).clip()")), "{mode}");
    }
}

#[test]
fn an_icon_stretches_to_its_frame() {
    let drawn = |name: &str, mode: &str| shot(&format!("Image(\"{name}\").contentMode(\"{mode}\").frame(width: 40, height: 20)"));
    assert_ne!(drawn("red", "stretch"), drawn("red", "fit"));
    assert_eq!(drawn("red", "stretch"), drawn("loose", "stretch"));
}

#[test]
fn an_image_takes_every_name_of_a_mode() {
    for name in ["red", "plate"] {
        let drawn = |mode: &str| shot(&format!("Image(\"{name}\").contentMode(\"{mode}\").frame(width: 40, height: 20)"));
        for (other, mode) in [("aspect", "fit"), ("aspectFill", "fill"), ("resize", "stretch"), ("original", ""), ("aspectFit", "")] {
            assert_eq!(drawn(other), drawn(mode), "{name} {other}");
        }
    }
}

#[test]
fn a_slice_takes_no_negative_or_missing_insets() {
    let drawn = |mode: &str| shot(&format!("Image(\"plate\").contentMode(\"{mode}\").frame(width: 50, height: 40)"));
    assert_ne!(drawn("slice 0 3 0 3"), drawn("stretch"));
    for (mode, same) in [("slice -2 3", "slice 0 3 0 3"), ("nine 4 -3 4 3", "nine 4 0 4 3"), ("slice -8", "stretch"), ("slice 4 6 8", "stretch")] {
        assert_eq!(drawn(mode), drawn(same), "{mode}");
    }
}

#[test]
fn a_sliced_image_is_cut_to_its_frame() {
    for name in ["tile", "plate"] {
        let small = format!("Image(\"{name}\").contentMode(\"slice 4\").frame(width: 3, height: 3)");
        assert_eq!(shot(&small), shot(&format!("ZStack {{ {small} }}.frame(width: 3, height: 3).clip()")), "{name}");
    }
}

#[test]
fn a_sliced_bitmap_is_cut_to_its_corners() {
    let image = |mode: &str, side: u32, round: &str| shot(&format!("Image(\"plate\").contentMode(\"{mode}\").frame(width: {side}, height: {side}){round}"));
    let round = ".cornerRadius(2).clip()";
    assert_eq!(image("slice 4", 12, round), image("stretch", 12, round));
    assert_ne!(image("slice 4", 40, round), image("slice 4", 40, ""));
}

#[test]
fn a_strip_of_a_sliced_bitmap_takes_only_the_corners_of_its_frame() {
    let frame = ".frame(width: 40, height: 12).cornerRadius(6).clip()";
    let strip = "Image(\"plate\").contentMode(\"stretch\").frame(width: 12, height: 12)";
    assert_eq!(shot(&format!("Image(\"plate\").contentMode(\"slice 0 12 0 12\"){frame}")), shot(&format!("ZStack(alignment: .leading) {{ {strip} }}{frame}")));
}

#[test]
fn a_sliced_bitmap_in_one_part_is_blurred_once() {
    let image = |blur: &str| format!("Image(\"photo\").contentMode(\"slice 0\"){blur}.frame(width: 40, height: 40)");
    assert_eq!(shot(&image(".blur(8)")), shot(&format!("ZStack {{ {} }}.blur(8)", image(""))));
}

fn scrolls(rows: &str) -> String {
    format!("ScrollView {{ VStack(spacing: 0, alignment: .leading) {{ {rows} }} }}.fillWidth().fillHeight()")
}

fn part(name: &str, mode: &str, width: u32, height: u32) -> String {
    format!("Image(\"{name}\").contentMode(\"{mode}\").frame(width: {width}, height: {height})\n")
}

#[test]
fn a_viewport_image_keeps_its_place_in_the_scroll_view() {
    for name in ["tile", "plate"] {
        let whole = shot(&scrolls(&part(name, "stretch", 60, 60)));
        let three = part(name, "viewport 0 0 60 60", 60, 20).repeat(3);
        let space = "Spacer().frame(width: 60, height: 20)\n";
        let spaced = scrolls(&format!("{space}{three}{space}"));
        assert_eq!(shot(&scrolls(&three)), whole, "{name}");
        let pictures = pictures();
        pictures.show();
        let mut shown = open(&spaced);
        assert_ne!(shown.shot(), whole, "{name}");
        assert_eq!(shown.scroll(30., 30., -20.).at(4.).shot(), whole, "{name}");
        drop(pictures);
        assert_eq!(shot(&format!("{}.rotation(90)", scrolls(&three))), shot(&format!("{}.rotation(90)", scrolls(&part(name, "stretch", 60, 60)))), "{name}");
        assert_eq!(shot(&part(name, "viewport 0 0 90 90", 60, 30)), shot(&part(name, "stretch", 60, 30)), "{name}");
    }
}

#[test]
fn a_mirrored_viewport_image_shows_the_same_part() {
    for name in ["tile", "plate"] {
        let half = part(name, "viewport 0 0 60 60", 30, 60);
        let whole = format!("ZStack(alignment: .leading) {{ {} }}.frame(width: 30, height: 60).clip()", part(name, "stretch", 60, 60));
        for turn in ["", ".scale(x: -1, y: 1)", ".scale(x: 1, y: -1)"] {
            assert_eq!(shot(&scrolls(&format!("{}{turn}", half.trim_end()))), shot(&scrolls(&format!("{whole}{turn}"))), "{name}{turn}");
        }
    }
}

#[test]
fn a_viewport_image_keeps_its_place_in_a_dragged_row() {
    for name in ["tile", "plate"] {
        let whole = shot(&scrolls(&part(name, "stretch", 60, 60)));
        let pictures = pictures();
        pictures.show();
        let mut shown = open(&scrolls(&format!("for row in range(3) key row {{ {} }}.onMove {{ emit(\"move\", from, to) }}", part(name, "viewport 0 0 60 60", 60, 20))));
        shown.press(30., 5.).drag(30., 25.);
        assert_eq!(shown.at(1.).shot(), whole, "{name}");
    }
}

#[test]
fn a_mask_image_without_a_slice_keeps_its_shape() {
    let mask = shot("Rect().fill(\"#ff0000\").frame(width: 40, height: 40).mask(image: \"photo\")");
    assert_eq!(mask, shot("Image(\"photo\").tint(\"#ff0000\").frame(width: 40, height: 40)"));
    assert_ne!(mask, shot("Image(\"photo\").tint(\"#ff0000\").contentMode(\"stretch\").frame(width: 40, height: 40)"));
}

#[test]
fn a_bitmap_particle_spins_around_its_center() {
    let particle = |spin: i32| shot_at(&format!("Particles(image: \"photo\", birthRate: 0.01, lifetime: 100, velocity: 0, spin: {spin}).frame(width: 40, height: 40)"), 0.9);
    assert_eq!(distinct(&[particle(0), particle(90), particle(-90)]), 3);
}

#[test]
fn only_a_picture_that_fits_the_limit_is_turned() {
    let particle = |options: &str| shot_at(&format!("Particles(image: \"plate\", birthRate: 0.01, lifetime: 100, velocity: 0, {options}).frame(width: 40, height: 40)"), 1.);
    assert_ne!(particle("x: 2.9, scale: 16, spin: 45"), particle("x: 2.9, scale: 16"));
    assert_eq!(particle("x: 15.5, scale: 100, spin: 45"), particle("x: 15.5, scale: 100"));
}

#[test]
fn a_particle_keeps_the_colors_of_its_image() {
    let drawn = |arguments: &str| shot(&format!("Particles(birthRate: 1, lifetime: 100, velocity: 0, {arguments}).frame(width: 40, height: 40)"));
    assert_eq!(drawn("image: \"red\""), shot("Image(\"red\").frame(width: 10, height: 10)"));
    assert_eq!(drawn("image: \"photo\""), shot("Image(\"photo\").frame(width: 32, height: 24)"));
    assert_eq!(drawn("image: \"redGreen\""), shot("Image(\"blueGreen\").frame(width: 10, height: 10)"));
    for color in ["color: \"#00ff00\"", "colors: [\"#ffffff\", \"#00ff00\"]"] {
        assert_eq!(drawn(&format!("image: \"red\", {color}")), drawn(&format!("image: \"blue\", {color}")), "{color}");
    }
    assert_ne!(drawn("image: \"redGreen\", colorRange: 0.9"), drawn("image: \"redGreen\""));
}

#[test]
fn sprite_particles_use_their_declared_size_and_turn_a_bitmap() {
    let bitmap = |spin: u32| shot_at(&format!("Particles(engine: \"spritekit\", image: \"photo\", size: 40, spin: {spin}, velocity: 0, lifetime: 100, count: 1).frame(width: 60, height: 60)"), 1.);
    let still = bitmap(0);
    assert_eq!(still, shot("Image(\"photo\").contentMode(\"stretch\").frame(width: 40, height: 40)"));
    assert_ne!(still, bitmap(90));
}

#[test]
fn added_sprites_blend_with_the_ones_before_them() {
    let dots = |mode: &str, count: u32| shot_at(&format!(r##"
        Rect().fill("#101010").frame(width: 60, height: 60)
        Particles(engine: "spritekit", renderMode: "{mode}", size: 32, color: "#203040",
            velocity: 0, lifetime: 100, count: {count}, birthRate: 10).frame(width: 60, height: 60)"##), 0.5);
    let single = dots("additive", 1);
    assert_ne!(single, dots("alpha", 1));
    assert_ne!(single, dots("additive", 2));
}

#[test]
fn added_pictures_mix_with_the_window_behind_a_turned_view() {
    let mixes = |mode: &str, outer: &str| {
        let shown = shot_at(&format!(r##"
            Rect().fill("#0000ff").frame(width: 60, height: 60)
            ZStack {{
                ZStack {{
                    Particles(engine: "spritekit", image: "plate", renderMode: "{mode}", size: 32, velocity: 0, lifetime: 100, count: 1).frame(width: 60, height: 60)
                }}.rotation3D(10, axis: "y")
            }}{outer}"##), 0.5);
        shown.picture.pixels().any(|pixel| pixel.0[0] > 200 && pixel.0[1] < 60 && pixel.0[2] > 200)
    };
    assert!(mixes("additive", ""));
    assert!(mixes("additive", ".scale(x: 0.8, y: 1)"));
    assert!(!mixes("alpha", ""));
}

const GROUP: &str = r#"
    ZStack {
        Rect().fill("red")
        Rect().fill("blue").frame(width: 35, height: 18).offset(x: 11, y: 3)
    }.frame(width: 120, height: 90)"#;

fn drawn(pictures: &Pictures, body: &str, size: [f64; 2], scale: f32) -> Shot {
    pictures.show();
    Shown::open_at(&format!("ZStack {{ {body} }}.fillWidth().fillHeight().background(\"#000000\")"), size, scale, 0.).shots(&[0., 0.1])
}

#[test]
fn a_mask_of_an_icon_uses_its_alpha_over_the_whole_group() {
    let wedge = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 60"><path d="M0 0H120L55 60H0Z" fill="red"/><path d="M75 35H120V60H75Z" fill="blue" fill-opacity=".4"/></svg>"#;
    let pictures = Pictures::new().icon("icon.Wedge", wedge, PictureLook::default());
    let [image, view, plain] = [r#".mask(image: "icon.Wedge")"#, r#".mask { Image("icon.Wedge").frame(width: 120, height: 90) }"#, ""].map(|mask| drawn(&pictures, &format!("{GROUP}{mask}"), [140., 110.], 1.));
    assert_ne!(view, plain);
    assert_eq!(image, view);
}

#[test]
fn a_mask_of_a_bitmap_keeps_its_alpha() {
    let frame = ".frame(width: 120, height: 90)";
    let mask = r#".mask(image: "ribbon", slice: "stretch")"#;
    let fill = format!("Rect().fill(\"#ffffff\"){frame}");
    for (full, empty) in [(0, 2), (2, 0)] {
        let pictures = Pictures::new().bitmap("ribbon", [120, 90], 2., |x, _| {
            let stripe = x / 40;
            [0, 0, 0, if stripe == 1 { 128 } else if stripe == full { 255 } else { 0 }]
        });
        let look = |body: &str| {
            let shot = drawn(&pictures, body, [140., 110.], 1.);
            [30., 70., 110.].map(|x| shot.rgb(x, 55.)[0])
        };
        let expected = look(&format!("Image(\"ribbon\").tint(\"#ffffff\").contentMode(\"stretch\"){frame}"));
        assert_eq!((expected[full as usize], expected[empty]), (255, 0));
        assert!((1..255).contains(&expected[1]));
        assert_eq!(look(&format!("{fill}{mask}")), expected);
        let grouped = look(&format!("ZStack {{ {fill} }}{frame}{mask}"));
        assert!(grouped.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1), "{grouped:?} {expected:?}");
    }
}

fn white(shot: &Shot) -> usize {
    shot.picture.pixels().filter(|pixel| pixel.0 == [255; 4]).count()
}

#[test]
fn the_parts_of_a_sliced_picture_meet_without_a_line() {
    let pictures = Pictures::new().bitmap("plain", [20, 20], 2., |_, _| [255; 4]);
    let fill = "Rect().fill(\"#ffffff\").frame(width: 40, height: 40)";
    for (start, end) in [
        ("Image(\"plain\").tint(\"#ffffff\").contentMode(\"".to_owned(), "\").frame(width: 40, height: 40)"),
        (format!("{fill}.mask(image: \"plain\", slice: \""), "\")"),
        (format!("ZStack {{ {fill} }}.mask(image: \"plain\", slice: \""), "\")"),
    ] {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            for place in ["", ".offset(x: 0.2, y: 0.2)"] {
                let filled = |mode: &str| white(&drawn(&pictures, &format!("{start}{mode}{end}{place}"), [60.; 2], scale));
                let whole = filled("stretch");
                assert!(whole > 1500, "{whole}");
                assert_eq!(filled("slice 3 4 2 5"), whole, "{start} {scale} {place}");
            }
        }
    }
}

#[test]
fn a_mask_made_for_a_small_scale_keeps_its_middle() {
    for scale in [0.7_f32, 0.85, 0.9, 1., 1.25] {
        let side = (37. * scale).ceil() as u32;
        let pictures = Pictures::new().bitmap("bubble", [side; 2], 1., |_, _| [255; 4]);
        let mask = format!("Rect().fill(\"#ffffff\").frame(width: 200, height: 60).mask(image: \"bubble\", slice: \"slice 18 18 18 18\", assetScale: {scale})");
        let filled = white(&drawn(&pictures, &mask, [220., 80.], scale)) as f32;
        assert!(filled > 0.95 * 200. * 60. * scale * scale, "{scale}: {filled}");
    }
}

fn sampled(view: &str, [width, height]: [f64; 2]) -> Shot {
    let gray = |light: bool| if light { [255; 4] } else { [0, 0, 0, 255] };
    let pictures = Pictures::new().bitmap("two", [2, 1], 1., |x, _| gray(x == 1)).bitmap("stripes", [64, 64], 1., |x, _| gray(x % 4 == 0));
    drawn(&pictures, view, [width, height], 1.)
}

#[test]
fn nearest_keeps_the_edges_of_an_enlarged_picture() {
    let halves = "HStack(spacing: 0) { Rect().fill(\"#000000\").frame(width: 32, height: 32); Rect().fill(\"#ffffff\").frame(width: 32, height: 32) }";
    for view in ["Image(\"two\")", "Media(\"two\")"] {
        let shot = |sampling: &str| sampled(&format!("{view}.contentMode(\"stretch\").frame(width: 64, height: 32){sampling}"), [64., 32.]);
        let [nearest, linear, named, trilinear] = [".sampling(\"nearest\")", "", ".sampling(\"linear\")", ".sampling(\"trilinear\")"].map(shot);
        assert_ne!(nearest, linear, "{view}");
        assert_eq!(named, linear, "{view}");
        assert_eq!(trilinear, linear, "{view}");
        assert_eq!(nearest, sampled(halves, [64., 32.]), "{view}");
    }
}

#[test]
fn nearest_follows_the_picture_and_not_the_wider_frame_around_it() {
    for scale in [1., 2.] {
        let pictures = Pictures::new().bitmap("square", [16, 16], 1., |x, y| [x as u8 * 16, y as u8 * 16, ((x * 7 + y * 5) % 16) as u8 * 16, 255]);
        let shot = |frame: &str| drawn(&pictures, &format!("ZStack {{ Image(\"square\").sampling(\"nearest\").frame({frame}) }}.frame(width: 120, height: 90)"), [120., 90.], scale);
        let square = shot("width: 90, height: 90");
        assert_eq!(shot("width: 120, height: 90"), square, "{scale}");
        assert_ne!(shot("width: 80, height: 80"), square, "{scale}");
    }
}

#[test]
fn a_lone_picture_that_ends_inside_a_pixel_has_a_soft_edge() {
    for view in ["Image(\"white\")", "Media(\"white\")"] {
        let edge = |look: &str| {
            let pictures = Pictures::new().bitmap("white", [40, 20], 1., |_, _| [255; 4]);
            pictures.show();
            let mut shown = Shown::open(&format!("ZStack(alignment: .topLeading) {{ {view}.contentMode(\"stretch\").frame(width: 30.5, height: 20){look} }}.frame(width: 60, height: 20, alignment: .topLeading)"), 60., 20., 1.);
            let shot = shown.shots(&[0., 0.1]);
            [shot.picture.get_pixel(10, 10).0, shot.picture.get_pixel(30, 10).0, shot.picture.get_pixel(50, 10).0]
        };
        let [inside, border, page] = edge(".pixelSnap(false)");
        assert!(border != inside && border != page, "{view}: {inside:?} {border:?} {page:?}");
        let [inside, border, page] = edge("");
        assert!(border == inside || border == page, "{view}: {inside:?} {border:?} {page:?}");
    }
}

#[test]
fn trilinear_averages_a_small_picture() {
    let source = "Image(\"stripes\").contentMode(\"stretch\").frame(width: 16, height: 16)";
    let [linear, trilinear] = ["", ".sampling(\"trilinear\")"].map(|sampling| sampled(&format!("{source}{sampling}"), [64., 32.]));
    assert_ne!(linear, trilinear);
    assert_eq!(trilinear, sampled("Rect().fill(\"#404040\").frame(width: 16, height: 16)", [64., 32.]));
}

#[test]
fn nearest_has_only_the_colors_of_the_picture_at_odd_sizes() {
    for (view, size) in [("Image(\"two\")", [90., 30.]), ("Media(\"two\")", [90., 30.]), ("Image(\"stripes\")", [30., 30.])] {
        let [width, height] = size;
        let shot = sampled(&format!("{view}.contentMode(\"stretch\").frame(width: {width}, height: {height}).sampling(\"nearest\")"), size);
        let colors: std::collections::HashSet<_> = shot.picture.pixels().map(|pixel| pixel.0).collect();
        assert_eq!(colors, [[0, 0, 0, 255], [255; 4]].into(), "{view}");
    }
}

#[test]
fn a_picture_is_sampled_at_its_last_size_and_side() {
    let step = |on: bool| if on { [255, 200, 40, 255] } else { [20, 60, 160, 255] };
    let pictures = Pictures::new()
        .bitmap("one", [8, 4], 1., |x, y| step(x < 3 && y < 2)).bitmap("mirrored", [8, 4], 1., |x, y| step(x >= 5 && y < 2)).bitmap("turned", [4, 8], 1., |x, y| step(x >= 2 && y < 3))
        .bitmap("stripes", [64, 64], 1., |x, _| if x % 4 == 0 { [255; 4] } else { [0, 0, 0, 255] });
    for scale in [1., 1.25, 1.5, 2.] {
        let shot = |view: &str| drawn(&pictures, view, [112.; 2], scale);
        for sampling in ["linear", "trilinear"] {
            let image = |name: &str, width: f64, height: f64| format!("Image(\"{name}\").contentMode(\"stretch\").sampling(\"{sampling}\").frame(width: {width}, height: {height})");
            for group in [false, true] {
                let changed = |modifier: &str| if group { shot(&format!("VStack {{ {} }}{modifier}", image("one", 48., 32.))) } else { shot(&(image("one", 48., 32.) + modifier)) };
                for (modifier, expected) in [(".scale(x: -1, y: 1)", image("mirrored", 48., 32.)), (".rotation(90)", image("turned", 32., 48.)), (".scale(2)", image("one", 96., 64.)), (".scale(x: 2, y: 1)", image("one", 96., 32.))] {
                    let apart = changed(modifier).differs(&shot(&expected));
                    assert!(apart <= 3, "{sampling} {group} {scale} {modifier}: {apart}");
                }
            }
        }
    }
    let small = drawn(&pictures, "Image(\"stripes\").sampling(\"trilinear\").frame(width: 64, height: 64).scale(0.25)", [112.; 2], 1.).rgb(56., 56.);
    assert!(small.iter().all(|part| part.abs_diff(0x40) <= 24), "{small:?}");
}

#[test]
fn an_icon_is_sliced() {
    let icon = |[width, height]: [u32; 2]| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\"><rect width=\"{width}\" height=\"{height}\" fill=\"#ff0000\"/><rect x=\"2\" y=\"3\" width=\"{}\" height=\"{}\" fill=\"#0000ff\"/></svg>", width - 6, height - 7);
    let look = PictureLook::default();
    let pictures = Pictures::new().icon("tile", &icon([10, 10]), look).icon("wide", &icon([40, 20]), look);
    pictures.show();
    for scale in [1., 2.] {
        let shot = |image: &str| Shown::open(&format!("ZStack {{ {image}.frame(width: 40, height: 20) }}"), 60., 60., scale).shot();
        let wide = shot("Image(\"wide\")");
        for mode in ["slice 3 2 4 4", "nine 3,2,4,4"] {
            assert_eq!(shot(&format!("Image(\"tile\").contentMode(\"{mode}\")")).differs(&wide), 0, "{mode} at {scale}");
        }
    }
}
