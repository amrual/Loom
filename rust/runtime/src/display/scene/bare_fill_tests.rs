use crate::display::Effects;
use crate::display::effects::key;
use crate::layout::page::PageLayout;
use crate::layout::tree::Kind;
use crate::session::{EvaluatedProperty, Input};
use crate::values::{Arena, Values};

fn stays_bare(key: u16, input: Input<'_>) -> bool {
    let constants = crate::binary::Constants::default();
    let mut arena = Arena::default();
    let value = input.value(&constants, &mut arena).unwrap();
    let values = Values { constants: &constants, arena: &arena };
    let mut page = PageLayout::default();
    let element = page.layout.tree.create_default(Kind::Rect);
    for _ in 0..=element {
        page.paints.push(Default::default());
    }
    assert!(page.is_bare_fill(element));
    let props = [EvaluatedProperty { key, value, action: None, binding: None }];
    let effects = Effects::read(values, &mut page.theme, Kind::Rect, &props, &page.limits).unwrap();
    page.effects.insert(element, effects.unwrap_or_default().into());
    page.is_bare_fill(element)
}

#[test]
fn a_set_look_ends_a_bare_fill_even_when_it_draws_nothing() {
    let color = Input::Text("#4d93c9");
    for (name, key, value) in [
        ("plain shadow", key::SHADOW, Input::Double(8.)),
        ("clear shadow", key::SHADOW_STYLE, Input::Record(&[("color", Input::Text("#00000000"))])),
        ("shadow without opacity", key::SHADOW_STYLE, Input::Record(&[("opacity", Input::Double(0.))])),
        ("gradient", key::GRADIENT, Input::Record(&[("colors", Input::List(&[color, color]))])),
        ("one color", key::GRADIENT, Input::List(&[color])),
        ("gradient without colors", key::GRADIENT, Input::Record(&[("colors", Input::List(&[]))])),
        ("path", key::PATH_DATA, Input::Text("M0 0L4 0L4 4Z")),
        ("blend", key::BLEND, Input::Text("multiply")),
        ("backdrop", key::BACKDROP, Input::Record(&[("blur", Input::Double(8.))])),
        ("glass", key::BACKDROP, Input::Text("glass")),
        ("border sides", key::BORDER_SIDES, Input::Record(&[("top", Input::Double(2.))])),
    ] {
        assert!(!stays_bare(key, value), "{name}");
    }
}

#[test]
fn looks_around_the_fill_keep_it_bare() {
    for (name, key, value) in [
        ("no shadow", key::SHADOW, Input::Double(0.)),
        ("null shadow", key::SHADOW_STYLE, Input::Null),
        ("null gradient", key::GRADIENT, Input::Null),
        ("null backdrop", key::BACKDROP, Input::Null),
        ("empty path", key::PATH_DATA, Input::Text("")),
        ("normal blend", key::BLEND, Input::Text("")),
        ("blur", key::BLUR, Input::Double(3.)),
        ("mask", key::MASK, Input::Record(&[("image", Input::Text("bubble.out"))])),
    ] {
        assert!(stays_bare(key, value), "{name}");
    }
}

#[test]
fn a_wallpaper_fill_uses_the_screen_a_bounded_canvas_or_its_own_frame() {
    use super::{Grid, Scene, Shell, Size, Step};
    use crate::display::{HostWallpaper, Theme, effects::Fields, wallpaper::Wallpaper};
    use crate::identity::InstanceId;
    use crate::model::Frame;

    let own = Frame { width: 900., height: 21_000., ..Frame::default() };
    let fill = |fields: &[(&str, Input<'_>)]| {
        let constants = crate::binary::Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(fields).value(&constants, &mut arena).unwrap();
        let values = Values { constants: &constants, arena: &arena };
        let mut theme = Theme::standard(false);
        let paper = Wallpaper::read(&Fields { values, record }, &mut theme, 60.).unwrap().unwrap();
        let mut scene = Scene::default();
        PageLayout::default().scene(Size { width: 800., height: 600. }, Grid::default(), &mut scene);
        let shell = Shell { frame: own, radii: [0.; 4], smooth: false };
        paper.draw(&theme, &(HostWallpaper::Plain, 0), InstanceId(0), shell, None, &mut scene.pen(0, 0));
        let Step::Fill { shell, .. } = scene.commands.last().unwrap().step else { panic!() };
        shell.frame
    };
    assert_eq!(fill(&[("canvas", Input::Text("screen"))]), Frame { width: 800., height: 600., ..own });
    let fixed = [Input::Int(300), Input::Double(20_000.)];
    assert_eq!(fill(&[("canvas", Input::List(&fixed))]), Frame { width: 300., height: 16_384., ..own });
    assert_eq!(fill(&[]), own);
    for canvas in [
        Input::Null, Input::Text("view"), Input::List(&[Input::Int(300)]), Input::List(&[Input::Int(0), Input::Int(10)]),
        Input::List(&[Input::Double(f64::INFINITY), Input::Double(100.)]),
        Input::List(&[Input::Double(f64::NAN), Input::Double(100.)]),
    ] {
        assert_eq!(fill(&[("canvas", canvas)]), own);
    }
}

#[test]
fn a_border_or_a_child_ends_a_bare_fill() {
    let mut page = PageLayout::default();
    let element = page.layout.tree.create_default(Kind::Rect);
    let child = page.layout.tree.create_default(Kind::Rect);
    for _ in 0..=child {
        page.paints.push(Default::default());
    }
    page.paints[element as usize].border = 1.;
    assert!(!page.is_bare_fill(element));
    page.paints[element as usize].border = 0.;
    assert!(page.is_bare_fill(element));
    page.layout.tree.set_children(element, &[child]);
    assert!(!page.is_bare_fill(element));
}

#[test]
fn wallpaper_clips_the_gradient_without_resizing_its_screen_or_fixed_canvas() {
    use super::{Grid, Scene, Shell, Size, Step};
    use crate::display::{HostWallpaper, Theme, effects::Fields, wallpaper::Wallpaper};
    use crate::identity::InstanceId;
    use crate::model::Frame;

    let fixed = [Input::Int(400), Input::Int(700)];
    let host = (HostWallpaper::Gradient { colors: vec![[0., 0., 0., 1.], [1.; 4]], rotation: 0. }, 0);
    for (canvas, heights, width, clip) in [
        (Input::Text("screen"), &[200_f64, 400.][..], 300., [120., 60.]),
        (Input::List(&fixed), &[700.][..], 400., [100., 50.]),
    ] {
        let constants = crate::binary::Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(&[("canvas", canvas)]).value(&constants, &mut arena).unwrap();
        let values = Values { constants: &constants, arena: &arena };
        let mut theme = Theme::standard(false);
        let paper = Wallpaper::read(&Fields { values, record }, &mut theme, 60.).unwrap().unwrap();
        let mut scene = Scene::default();
        for &height in heights {
            let size = Size { width: 300., height: height.min(400.) };
            PageLayout::default().scene(size, Grid::default(), &mut scene);
            for [w, h] in [[800., 800.], clip] {
                let shell = Shell { frame: Frame { width: w, height: h, ..Frame::default() }, radii: [0.; 4], smooth: false };
                paper.draw(&theme, &host, InstanceId(0), shell, None, &mut scene.pen(0, 0));
                let Step::Shade { shell, .. } = scene.commands.last().unwrap().step else { panic!() };
                assert_eq!(shell.frame, Frame { width: w.min(width), height: h.min(height), ..Frame::default() });
                assert_eq!(shell.radii, [0.; 4]);
                let stops = &scene.stops[scene.stops.len() - 2..];
                assert!(((stops[1].0 - stops[0].0) * shell.frame.height - height).abs() < 1e-9);
            }
        }
    }
}
