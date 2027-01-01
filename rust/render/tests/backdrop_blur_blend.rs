#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_render::{Frame, glass::FADE_LEVELS, list::Layer};
use loom_runtime::{
    binary::DecodeProfile,
    display::{BackdropFilter, Effect, Fade, Grid, Scene, Stage, Step, Theme},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::Trust,
    session::Session,
};

struct Host;

impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.chars().count().max(1) as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 64.,
            height: 48.,
        }
    }
}

fn scene_of(source: &str, dark: bool, trust: Trust) -> (Scene, Theme) {
    let options = Options {
        trust: match trust {
            Trust::Untrusted => loom_compiler::Trust::Untrusted,
            Trust::User => loom_compiler::Trust::User,
            Trust::App => loom_compiler::Trust::App,
        },
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let mut session = match trust {
        Trust::App => Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), trust).unwrap(),
        _ => Session::open_restricted(&bytes, trust, &[], &[]).unwrap(),
    };
    let mut layout = PageLayout::default();
    layout.theme = Theme::standard(dark);
    let size = Size {
        width: 160.,
        height: 100.,
    };
    layout.show(&mut session, &mut Host, size).unwrap();
    let mut scene = Scene::default();
    layout.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    (scene, layout.theme)
}

fn backdrop_filter(modifier: &str, dark: bool, trust: Trust) -> (Option<BackdropFilter>, Theme) {
    let source = format!(r#"Rect().frame(width: 80, height: 60).backdrop({modifier})"#);
    let (scene, theme) = scene_of(&source, dark, trust);
    let found = scene.commands.iter().find_map(|c| match c.step {
        Step::Backdrop { filter, .. } => Some(filter),
        _ => None,
    });
    (found, theme)
}

fn rgb(hex: u32, alpha: f64) -> [f64; 4] {
    [
        f64::from((hex >> 16) & 0xff) / 255.,
        f64::from((hex >> 8) & 0xff) / 255.,
        f64::from(hex & 0xff) / 255.,
        alpha,
    ]
}

fn assert_rgba_near(actual: [f64; 4], expected: [f64; 4], eps: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= eps, "{actual:?} != {expected:?}");
    }
}

#[test]
fn backdrop_materials_read_their_blur_and_tones() {
    let (window, _) = backdrop_filter(r#"material: "window""#, false, Trust::App);
    let window = window.unwrap();
    assert_eq!([window.blur, window.saturation, window.brightness], [30., 2.2, 0.]);
    assert_rgba_near(window.tint, [0., 0., 0., 0.2], 1e-6);

    let (dark_window, _) = backdrop_filter(r#"material: "window", appearance: "dark""#, false, Trust::App);
    assert_eq!(dark_window.unwrap().saturation, 2.4);

    let (clear_window, _) = backdrop_filter(r#"material: "window", tint: "clear""#, false, Trust::App);
    assert_eq!(clear_window.unwrap().tint[3], 0.);

    let (light, _) = backdrop_filter(r#"material: "light""#, false, Trust::App);
    let light = light.unwrap();
    assert_rgba_near(light.tone, [1., 1., 1., 0.3], 1e-6);
    assert_rgba_near(light.darken, rgb(0xf0f0f0, 1.), 1e-6);
    assert_rgba_near(light.tint, [0.; 4], 1e-6);

    let (unknown, _) = backdrop_filter(r#"material: "unknown""#, false, Trust::App);
    assert!(!unknown.unwrap().blurs());

    for none_case in [r#"material: "glass""#, r#""glass""#] {
        let (found, _) = backdrop_filter(none_case, false, Trust::App);
        assert!(found.is_none_or(|f| !f.blurs()), "{none_case}");
    }
}

#[test]
fn backdrop_plate_keeps_the_tone_of_its_material() {
    for dark in [false, true] {
        let (d, _) = backdrop_filter(r#"material: "dark""#, dark, Trust::App);
        assert_rgba_near(d.unwrap().plate().unwrap(), rgb(0x1e1e1e, 1.), 1e-6);

        let (ud, _) = backdrop_filter(r#"material: "ultraDark""#, dark, Trust::App);
        assert_rgba_near(ud.unwrap().plate().unwrap(), rgb(0x0d0d0d, 1.), 1e-6);

        let (l, _) = backdrop_filter(r#"material: "light""#, dark, Trust::App);
        assert_rgba_near(l.unwrap().plate().unwrap(), rgb(0xf0f0f0, 1.), 1e-6);

        let (m, _) = backdrop_filter(r#"material: "menu""#, dark, Trust::App);
        assert_rgba_near(
            m.unwrap().plate().unwrap(),
            rgb(if dark { 0x282828 } else { 0xf6f6f6 }, 1.),
            1e-6,
        );

        for (look, tone, plate) in [("light", 0xcccccc, 0xdddddd), ("dark", 0x525252, 0x525252)] {
            let fields = format!(r#"material: "selection", appearance: "{look}""#);
            let (selection, _) = backdrop_filter(&fields, dark, Trust::App);
            let selection = selection.unwrap();
            assert_rgba_near(selection.tone, rgb(tone, 0.6), 1e-6);
            assert_rgba_near(selection.plate().unwrap(), rgb(plate, 1.), 1e-6);
        }

        let (clear_f, theme) = backdrop_filter(r#"material: "window", tint: "clear""#, dark, Trust::App);
        let clear = clear_f.unwrap().plate().unwrap();
        assert_rgba_near(clear, theme.token("card"), 1e-6);

        let (win, _) = backdrop_filter(r#"material: "window""#, dark, Trust::App);
        let mixed = [clear[0] * 0.8, clear[1] * 0.8, clear[2] * 0.8, 1.];
        assert_rgba_near(win.unwrap().plate().unwrap(), mixed, 1e-6);

        let (red_ud, _) = backdrop_filter(r##"material: "ultraDark", tint: "#ff0000""##, dark, Trust::App);
        assert_rgba_near(red_ud.unwrap().plate().unwrap(), [1., 0., 0., 1.], 1e-6);
    }

    let (forced_dark, _) = backdrop_filter(
        r##"material: "window", tint: "#00000033", appearance: "dark""##,
        false,
        Trust::App,
    );
    assert!(forced_dark.unwrap().plate().unwrap()[0] < 0.2);

    let (forced_light, _) = backdrop_filter(
        r#"material: "window", tint: "clear", appearance: "light""#,
        true,
        Trust::App,
    );
    assert!(forced_light.unwrap().plate().unwrap()[0] > 0.9);

    let (plain, _) = backdrop_filter("blur: 6", false, Trust::App);
    assert_eq!(plain.unwrap().plate(), None);

    let (variable, _) = backdrop_filter(r#"material: "variableBlur""#, false, Trust::App);
    assert_eq!(variable.unwrap().plate(), None);
}

#[test]
fn backdrop_plain_blur_reads_its_numbers() {
    let (missing, _) = backdrop_filter("nil", false, Trust::App);
    assert!(missing.is_none());

    let (null_material, _) = backdrop_filter("material: nil, blur: 9", false, Trust::App);
    assert!(!null_material.unwrap().blurs());

    let (empty, _) = backdrop_filter("[:]", false, Trust::App);
    let empty = empty.unwrap();
    assert_eq!([empty.blur, empty.saturation, empty.brightness], [20., 1., 0.]);

    let (plain, _) = backdrop_filter("blur: 900, saturation: 1.8, brightness: -0.1", false, Trust::App);
    let plain = plain.unwrap();
    assert_eq!([plain.blur, plain.saturation, plain.brightness], [200., 1.8, -0.1]);
    assert_eq!(plain.tint[3], 0.);

    let (negative, _) = backdrop_filter("blur: -5", false, Trust::App);
    assert_eq!(negative.unwrap().blur, 0.);

    let (zero_wins, _) = backdrop_filter("blur: 0, value: 12, brightness: -0.5", false, Trust::App);
    let zero_wins = zero_wins.unwrap();
    assert_eq!([zero_wins.blur, zero_wins.saturation, zero_wins.brightness], [0., 1., -0.5]);

    let (value_fallback, _) = backdrop_filter("blur: nil, value: 7, saturation: 0", false, Trust::App);
    let value_fallback = value_fallback.unwrap();
    assert_eq!([value_fallback.blur, value_fallback.saturation, value_fallback.brightness], [7., 0., 0.]);

    let (sat_only, _) = backdrop_filter("saturation: 2", false, Trust::App);
    assert_eq!(sat_only.unwrap().blur, 20.);

    let (scalar, _) = backdrop_filter("3.5", false, Trust::App);
    assert_eq!(scalar.unwrap().blur, 3.5);
}

#[test]
fn backdrop_variable_blur_fades_with_the_shared_curve() {
    let (bottom, _) = backdrop_filter(
        r#"material: "variableBlur", blur: 3, fade: "bottom", edgeSize: 40"#,
        false,
        Trust::App,
    );
    assert_eq!(bottom.unwrap().fade(), Some(Fade { edge: 40., rises: false }));

    let (top, _) = backdrop_filter(r#"material: "variableBlur", fade: "top""#, false, Trust::App);
    assert_eq!(top.unwrap().fade(), Some(Fade { edge: f64::INFINITY, rises: true }));

    let (unbounded, _) = backdrop_filter(r#"material: "variableBlur""#, false, Trust::App);
    assert_eq!(unbounded.unwrap().fade(), Some(Fade { edge: f64::INFINITY, rises: false }));

    assert_eq!(FADE_LEVELS.len(), 32);
    assert_eq!(FADE_LEVELS[0], 1.0);
    assert!((FADE_LEVELS[31] - 0.0).abs() <= 1e-6);
    assert!(FADE_LEVELS.windows(2).all(|pair| pair[0] >= pair[1]));
    assert!((FADE_LEVELS[15] - 0.517).abs() <= 0.02);
}

#[test]
fn blur_radius_is_read_and_limited_by_trust() {
    let blurs = |source: &str, trust: Trust| -> Vec<f64> {
        let (scene, _) = scene_of(source, false, trust);
        scene
            .commands
            .iter()
            .filter_map(|c| match c.step {
                Step::Group { effect: Effect::Blur(radius), .. } => Some(radius),
                _ => None,
            })
            .collect()
    };

    assert_eq!(blurs(r#"Image("cover").blur(300)"#, Trust::App), [200.]);
    assert!(blurs(r#"Image("cover")"#, Trust::App).is_empty());
    assert_eq!(blurs(r#"Text("a").blur(4)"#, Trust::App), [4.]);

    let untrusted = r#"ZStack {
        Image("cover").blur(300)
        Rect().fill("red").frame(width: 20, height: 20).keyframes(blur: [0, 300], duration: 1, curve: "linear").scrub(by: 0.5)
    }"#;
    let radii = blurs(untrusted, Trust::Untrusted);
    assert_eq!(radii.len(), 2, "{radii:?}");
    assert_eq!(radii[0], 30.);
    assert!((radii[1] - 15.).abs() <= 1e-9, "{radii:?}");

    let (plain_untrusted, _) = backdrop_filter("blur: 500", false, Trust::Untrusted);
    assert_eq!(plain_untrusted.unwrap().blur, 30.);

    let (var_app, _) = backdrop_filter(r#"material: "variableBlur", radius: 80"#, false, Trust::App);
    assert_eq!(var_app.unwrap().blur, 80.);

    let (var_untrusted, _) = backdrop_filter(r#"material: "variableBlur", radius: 80"#, false, Trust::Untrusted);
    assert_eq!(var_untrusted.unwrap().blur, 30.);
}

fn blend_spec(name: &str) -> Option<(u32, bool)> {
    match Layer::blend(name, Frame::default()) {
        Some(Layer::Blend { mode, linear }) => Some((mode, linear)),
        Some(other) => panic!("unexpected layer for {name}: {other:?}"),
        None => None,
    }
}

#[test]
fn blend_names_of_core_animation_mix_in_display_colors() {
    let (mul_mode, mul_linear) = blend_spec("multiply").expect("multiply");
    let (ca_mode, ca_linear) = blend_spec("multiplyBlendMode").expect("multiplyBlendMode");
    assert!(mul_linear);
    assert!(!ca_linear);
    assert_eq!(mul_mode, ca_mode);
    assert_eq!(blend_spec("plusL"), blend_spec("linearDodgeBlendMode"));
    assert_eq!(blend_spec("plusD"), blend_spec("linearBurnBlendMode"));
    for name in ["", "normal", "sourceOver", "plusLBlendMode", "BlendMode"] {
        assert_eq!(blend_spec(name), None, "{name}");
    }
}
