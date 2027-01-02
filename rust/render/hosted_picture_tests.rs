use super::{letters, stills::still, test_page::table, *};
use crate::desktop::media::named_pictures::{HostPicture, loom_host_page_image_source, loom_host_page_registered_image_changed, set_own};
use loom_render::text::{NamedPicture, PictureLook};
use safer_ffi::prelude::char_p;
use std::{collections::HashMap, path::PathBuf, rc::Rc};

const LATE: &str = "late:1";
const ROOM: [f64; 2] = [400., 300.];
const MISSING: f64 = 21.;

thread_local! { static SIDE: Cell<f64> = const { Cell::new(MISSING) }; }

extern "C" fn app(page: u64, kind: u32, request: u64, length: usize) {
    const PICTURE: u32 = 1;
    if kind != PICTURE {
        return answer(page, kind, request, length);
    }
    let packet = [b"LPI1".to_vec(), list(&[num(SIDE.get()), num(SIDE.get())])].concat();
    assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
}

extern "C" fn absent(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32, _: u64) -> HostPicture {
    HostPicture { miss: 1, ..HostPicture::default() }
}

#[derive(Clone)]
struct Album {
    folder: Rc<PathBuf>,
    named: Rc<RefCell<HashMap<&'static str, NamedPicture>>>,
}

impl Album {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("loom-late-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let save = |name: &str, side: u32, color: fn(u32, u32) -> [u8; 4]| {
            image::RgbaImage::from_fn(side, side, |x, y| image::Rgba(color(x, y))).save(folder.join(name)).unwrap();
        };
        save("sharp.png", 48, |x, y| match (x < 24, y < 24) {
            (true, true) => [255, 0, 0, 255],
            (true, false) => [0; 4],
            (false, true) => [0, 0, 255, 255],
            (false, false) => [0, 200, 0, 255],
        });
        save("blurred.png", 48, |x, y| [90, y as u8 * 4, x as u8 * 4, 255]);
        save("small.png", 12, |_, _| [255, 0, 0, 255]);
        Self { folder: folder.into(), named: Rc::default() }
    }

    fn wear(&self) {
        let named = self.named.clone();
        set_own(Some(Rc::new(move |name| named.borrow().get(name).cloned())));
        loom_host_page_image_source(Some(absent));
        loom_host_page_registered_image_changed();
    }

    fn film(&self, page: Page, steps: Vec<Step>) -> (Page, Vec<u8>) {
        self.wear();
        let (page, _, picture) = film(page, steps);
        set_own(None);
        loom_host_page_image_source(None);
        (page, picture)
    }

    fn play(&self, page: Page, steps: Vec<Step>) -> Vec<u8> {
        self.film(page, steps).1
    }

    fn give(&self, name: &'static str, picture: Option<&str>) {
        let given = picture.map_or(NamedPicture::Waiting, |file| NamedPicture::File { path: self.folder.join(file), scale: 2. });
        SIDE.set(picture.map_or(MISSING, |file| if file == "small.png" { 6. } else { 24. }));
        self.named.borrow_mut().insert(name, given);
        loom_host_page_registered_image_changed();
    }

    fn icon(&self, name: &'static str, shape: &str) {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">{shape}</svg>"#);
        let vector = loom_svg::compile(&svg, &loom_svg::Limits::APP).unwrap().vector.encoded();
        self.named.borrow_mut().insert(name, NamedPicture::Vector(vector.into(), PictureLook { is_template: true, ..PictureLook::default() }));
    }
}

impl Drop for Album {
    fn drop(&mut self) {
        if Rc::strong_count(&self.folder) == 1 {
            let _ = std::fs::remove_dir_all(&*self.folder);
        }
    }
}

fn open(source: &str) -> Page {
    let mut page = Page::hosted(source, ROOM, &[], vec![0], app);
    (page.scale, page.next) = (2., 0.);
    page
}

fn steps(count: i64, step: impl Fn(&mut Page, i64) + 'static) -> Vec<Step> {
    let step = Rc::new(step);
    (0..count).map(|index| {
        let step = step.clone();
        act(move |page| step(page, index))
    }).collect()
}

fn rows(row: &str) -> String {
    format!(r#"
        state step = 0
        VStack(spacing: 4) {{
            Rect().fill("accent").frame(width: 10 + step, height: 12)
            ScrollView {{
                VStack(spacing: 6) {{
                    for i in range(3) key i {{ HStack(spacing: 6) {{ {row} Rect().fill("red").frame(width: 20, height: 20) }}.padding(4).background("surface").cornerRadius(8) }}
                }}
            }}
            .fillWidth().grow()
        }}
        .fillWidth().fillHeight()
    "#)
}

const PLACES: [&str; 21] = [
    r#"Image("late:1").frame(width: 40, height: 40)"#,
    r#"Image("late:1").grayscale(linear: true).frame(width: 40, height: 40)"#,
    r#"Image("late:1").sampling("nearest").frame(width: 40, height: 40)"#,
    r#"Image("late:1").grayscale(linear: true).sampling("nearest").frame(width: 40, height: 40)"#,
    r#"Image("late:1").grayscale(linear: true).sampling("trilinear").frame(width: 9, height: 9)"#,
    r#"Image("late:1").blur(2).frame(width: 40, height: 40)"#,
    r#"Image("late:1").contentMode("slice 4 4 4 4").frame(width: 40, height: 40)"#,
    r#"Image("late:1").crossfade(0.2).frame(width: 40, height: 40)"#,
    r#"Image("no.such.symbol").symbol(fallback: "late:1").frame(width: 40, height: 40)"#,
    r#"Rect().fill("red").frame(width: 40, height: 40).mask(image: "late:1", slice: "stretch")"#,
    r##"Rect().gradient(colors: ["#7FA381"], type: "wallpaper", pattern: "late:1").frame(width: 40, height: 40)"##,
    r#"Text { Span("a"); Span("👍").emoji("late:1"); Span("b") }.font(size: 24)"#,
    r##"Text { Span("a"); Span("#").image("late:1"); Span("b") }.font(size: 24).frame(width: 90, height: 30)"##,
    r#"Text(spans: [["text": "word", "quote": ["id": "q", "icon": "late:1"]]]).font(size: 24).frame(width: 90)"#,
    r#"RadialProgress("icon", image: "late:1").frame(width: 40, height: 40)"#,
    r#"Slider(0.5).linear(["scrubber": "late:1"]).lineWidth(4).frame(width: 90, height: 30)"#,
    r#"StepSlider(value: 0, steps: [["title": "A", "image": "late:1"], ["title": "B"]]).frame(width: 90)"#,
    r#"Segments(titles: [["id": "a", "title": "A", "icon": "late:1"], "B"], selected: 0).frame(width: 120, height: 36)"#,
    r#"PieChart([["id": "a", "count": 1, "color": "red", "particle": "late:1"]], text: "1").frame(width: 270, height: 270)"#,
    r#"Particles(birthRate: 30, lifetime: 2, velocity: 20, image: "late:1").frame(width: 40, height: 40)"#,
    r#"SearchField("Find").frame(width: 120, height: 30)"#,
];

#[test]
fn every_place_that_names_a_picture_shows_a_late_one() {
    let _guard = exclusive();
    let album = Album::new();
    for place in PLACES {
        let name = if place.starts_with("SearchField") { "icon.searchField" } else { LATE };
        let run = |first, arrivals: &'static [(i64, &str)]| {
            album.give(name, first);
            let late = album.clone();
            album.play(open(&rows(place)), steps(9, move |page, step| {
                page.set("step", int(step));
                if let Some((_, arrived)) = arrivals.iter().find(|(at, _)| *at == step) {
                    late.give(name, Some(arrived));
                }
            }))
        };
        let late = run(None, &[(3, "blurred.png"), (6, "sharp.png")]);
        if !place.starts_with("PieChart") {
            assert!(late == run(Some("sharp.png"), &[]), "{place}");
        }
        assert!(late != run(None, &[]), "{place}");
        assert!(late != run(None, &[(3, "blurred.png")]), "{place}");
    }
}

#[test]
fn a_new_layout_takes_the_size_of_the_late_picture() {
    let _guard = exclusive();
    let album = Album::new();
    let run = |first, arrives| {
        album.give(LATE, first);
        let late = album.clone();
        let source = r#"state step = 0
            HStack { Image("late:1").padding(step) Rect().fill("red").frame(width: 20, height: 20) }"#;
        album.play(open(source), steps(2, move |page, step| {
            if arrives && step == 1 {
                late.give(LATE, Some("sharp.png"));
            }
            page.set("step", int(step + 1));
        }))
    };
    let early = run(Some("sharp.png"), false);
    for first in [None, Some("small.png")] {
        assert!(run(first, true) == early, "{first:?}");
        assert!(run(first, false) != early, "{first:?}");
    }
}

#[test]
fn a_gray_icon_follows_the_icons_of_the_new_theme() {
    let _guard = exclusive();
    let album = Album::new();
    let run = |shapes: &'static [&'static str]| {
        album.icon("card", shapes[0]);
        let next = album.clone();
        let page = open(r#"Image("card").renderingMode("original").grayscale(linear: true).frame(width: 40, height: 40)"#);
        album.play(page, steps(shapes.len() as i64 - 1, move |page, step| {
            next.icon("card", shapes[step as usize + 1]);
            next.wear();
            letters::wear(page, table(&[("body", 13., 400., "", false, "")], &[], [[""; 9]; 2]));
        }))
    };
    const SHAPES: [&str; 2] = [r#"<rect width="20" height="20"/>"#, r#"<rect width="9" height="9"/>"#];
    let next = run(&SHAPES[1..]);
    assert!(run(&SHAPES) == next);
    assert!(run(&SHAPES[..1]) != next);
}

#[test]
fn a_picture_fades_in_after_a_name_that_is_still_awaited() {
    let _guard = exclusive();
    let album = Album::new();
    let run = |first: &str| {
        album.give(LATE, None);
        album.give("late:2", Some("sharp.png"));
        let late = album.clone();
        let page = open(&format!("state name = \"{first}\"\nImage(name).frame(width: 40, height: 40).crossfade(10)"));
        album.play(page, steps(3, move |page, step| match step {
            0 => page.set("name", text("late:2")),
            1 => late.give(LATE, Some("blurred.png")),
            _ => (),
        }))
    };
    let fading = run(LATE);
    assert!(fading == run(""));
    assert!(fading != album.play(open(r#"Image("late:2").frame(width: 40, height: 40)"#), vec![]));
}

#[test]
fn an_effect_shows_the_picture_that_arrives_while_it_runs() {
    let _guard = exclusive();
    let album = Album::new();
    let run = |first: Option<&str>, arrives| {
        match first {
            None => album.named.borrow_mut().clear(),
            first => album.give(LATE, first),
        }
        let late = album.clone();
        let mut page = open(r#"
            import effects
            on go() { effects.play("late:1", "row", ["size": 40, "duration": 100]) }
            ZStack { Rect().frame(width: 60, height: 60).id("row") }.fillWidth().fillHeight()
        "#);
        page.flags |= NAMED_EFFECTS;
        let (page, picture) = album.film(page, steps(3, move |page, step| match step {
            0 => page.send(&[int(1), text("go"), list(&[])]),
            1 if arrives => late.give(LATE, Some("sharp.png")),
            _ => (),
        }));
        let running = loom_bridge::with_page_snapshot(page.id, |shown| shown.effects.len()).unwrap();
        (picture, running)
    };
    const NAMED_EFFECTS: i64 = 4_194_304;
    let (early, late, blurred, none) = (run(Some("sharp.png"), false), run(Some("blurred.png"), true), run(Some("blurred.png"), false), run(None, false));
    assert!(late.0 == early.0);
    assert!(blurred.0 != early.0);
    assert_eq!([early.1, late.1, none.1], [1, 1, 0]);
}

#[test]
fn the_chips_of_a_field_follow_its_affine_transform() {
    let _guard = exclusive();
    let source = r#"
        state query = ""
        TokenField("Find", text: $query, tokens: [["id": 1, "title": "A"], ["id": 2, "title": "Hello"]])
            .frame(width: 176, height: 60).transform(matrix: [0.9, 0.14, -0.1, 0.8, 5, 4])
    "#;
    for scale in [1, 2] {
        let mut page = still(source, [220., 92.], &[]);
        page.scale = scale.into();
        let picture = pixels(&play(page, vec![]).1);
        let blue = |x: u32, y: u32| {
            let [red, _, blue, _] = picture.get_pixel(x * scale, y * scale).0.map(i32::from);
            blue - red
        };
        for [x, y] in [[30, 11], [108, 30]] {
            assert!(blue(x, y) > 100, "{scale}, {x}: {}", blue(x, y));
        }
        assert!(blue(10, 11).abs() < 10, "{scale}: {}", blue(10, 11));
    }
}
