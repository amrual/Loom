#![forbid(unsafe_code)]

use super::{
    media::{self, named_pictures::{HostPicture, loom_host_page_image_source}, tests::exclusive},
    resources::DecodedPicture,
};
use crate::desktop::{glass, window};
use loom_compiler::{Options, Trust, libraries::Libraries};
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::CString,
    sync::atomic::{AtomicU32, Ordering},
};

const APP: u32 = 2;
const DAY_BG: u32 = 0xffff_ffff;
const NIGHT_BG: u32 = 0x1c1c_1eff;
const HELD: i64 = 4096 | 16 | 262144;

static CAPTURE_SEQ: AtomicU32 = AtomicU32::new(1);

fn int(n: i64) -> Vec<u8> {
    [&[3][..], &n.to_le_bytes()].concat()
}

fn num(n: f64) -> Vec<u8> {
    [&[4][..], &n.to_le_bytes()].concat()
}

fn flag(on: bool) -> Vec<u8> {
    vec![1 + u8::from(on)]
}

fn text(s: &str) -> Vec<u8> {
    [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
}

fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
}

fn read_answer(answer: loom_bridge::LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!((answer.state, answer.reason), (0, 0));
    let bytes = loom_bridge::find::<Vec<u8>>(answer.id).unwrap().to_vec();
    loom_bridge::loom_bridge_free(answer.id);
    bytes
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(count);
        self.0 = rest;
        head
    }

    fn count(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }
}

extern "C" fn measure_callback(_: u64, kind: u32, request: u64, length: usize) {
    if kind == 0 || kind == 22 {
        let mut question = vec![0; length];
        if length > 0 {
            assert!(loom_bridge::loom_bridge_read(request, question.as_mut_ptr(), length));
        }
        let width = if question.len() > 28 && question[23] == 5 {
            let len = u32::from_le_bytes(question[24..28].try_into().unwrap()) as usize;
            (len.max(1) as f64) * 10.
        } else {
            48.
        };
        let size = [b"LPI1".to_vec(), list(&[num(width), num(24.)])].concat();
        assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
    } else if kind == 1 || kind == 13 {
        let size = [b"LPI1".to_vec(), list(&[num(64.), num(48.)])].concat();
        assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
    }
}

struct HostPage {
    id: u64,
    size: [f64; 2],
    scale: f64,
    dark: bool,
    reduces_transparency: bool,
    now: f64,
    slots: Vec<String>,
    child: Option<(Box<HostPage>, &'static str)>,
}

impl HostPage {
    fn open(source: &str, size: [f64; 2], scale: f64, dark: bool, reduces_transparency: bool) -> Self {
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document;
        let bytes = document.encoded().unwrap();
        let flags = HELD | i64::from(dark) | if reduces_transparency { 32 } else { 0 };
        let surface = list(&[
            num(size[0]),
            num(size[1]),
            num(0.),
            num(scale),
            num(scale),
            int(flags),
            vec![0],
            int(1),
        ]);
        let sources = document
            .functions
            .iter()
            .map(|name| list(&[text(name), int(2), int(0), int(0), int(4)]));
        let bindings = list(&sources.collect::<Vec<_>>());
        let state = list(
            &document
                .sources
                .iter()
                .map(|source| list(&[int(source.slot.into()), int(0)]))
                .collect::<Vec<_>>(),
        );
        let record = vec![7, 0, 0, 0, 0];
        let config = [
            b"LPI1".to_vec(),
            list(&[surface, bindings, state, record, vec![0], flag(true), text("drawsPins")]),
        ]
        .concat();
        let opened = loom_bridge::loom_page_open_hosted(
            bytes.as_ptr(),
            bytes.len(),
            APP,
            config.as_ptr(),
            config.len(),
            1,
            Some(measure_callback),
        ).answer;
        assert_eq!((opened.state, opened.reason), (0, 0));
        let slots = document.state.iter().map(|slot| slot.name.to_string()).collect();
        let mut page = Self {
            id: opened.id,
            size,
            scale,
            dark,
            reduces_transparency,
            now: 0.,
            slots,
            child: None,
        };
        page.send(&[int(2), int(0)]);
        page.request(&[text("projectChanges"), list(&[])]);
        page.request(&[text("resume")]);
        page
    }

    fn background(&self) -> u32 {
        if self.dark { NIGHT_BG } else { DAY_BG }
    }

    fn surface(&self) -> Vec<u8> {
        let flags = HELD | i64::from(self.dark) | if self.reduces_transparency { 32 } else { 0 };
        let field = list(&[num(8.), flag(false), flag(true)]);
        list(&[
            num(self.size[0]),
            num(self.size[1]),
            num(self.now),
            num(self.scale),
            num(self.scale),
            int(flags),
            vec![0],
            int(1),
            vec![0],
            vec![0],
            list(&[]),
            field,
            vec![0],
        ])
    }

    fn request(&mut self, command: &[Vec<u8>]) {
        let packet = [b"LPS1LPI1".to_vec(), list(command)].concat();
        let _ = read_answer(loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()));
    }

    fn send(&mut self, event: &[Vec<u8>]) {
        self.request(&[text("send"), num(self.now), list(event), flag(false)]);
    }

    fn set(&mut self, name: &str, value: Vec<u8>) {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap();
        self.send(&[int(0), int(slot as i64), value]);
    }

    fn set_list_children(&mut self, enabled: bool) {
        let packet = [b"LPI1".to_vec(), list(&[text("listChildren"), flag(enabled), flag(true)])].concat();
        let _ = read_answer(loom_bridge::loom_page_observe(self.id, packet.as_ptr(), packet.len()));
    }

    fn listed_children(&self) -> usize {
        let packet = [b"LPI1".to_vec(), list(&[text("listedChildren")])].concat();
        let reply = read_answer(loom_bridge::loom_page_observe(self.id, packet.as_ptr(), packet.len()));
        let mut reader = Reader(&reply);
        reader.count()
    }

    fn scroll(&mut self, [x, y]: [f64; 2], dx: f64, dy: f64, precise: bool) {
        let place = list(&[num(x), num(y), int(0), flag(true)]);
        let event = list(&[
            int(3),
            num(x),
            num(y),
            num(dx),
            num(dy),
            int(0),
            int(0),
            flag(precise),
            int(0),
            flag(false),
        ]);
        let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), place, list(&[event])])].concat();
        let reply = read_answer(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
        assert!(reply.starts_with(b"LPU1"));
    }

    fn frame(&mut self, now: f64) {
        self.now = now;
        self.request(&[text("render"), self.surface(), list(&[])]);
    }

    fn show(&mut self, now: f64) {
        self.frame(now);
        window::loom_host_page_begin_at(now, false, false, 0, true, false);
        if let Some((child, name)) = &mut self.child {
            child.frame(now);
            let slot = CString::new(format!("\u{1f}{}:{name}", self.id)).unwrap();
            assert!(window::loom_host_page_child(slot.as_c_str().into(), child.id, child.background(), false));
        }
        let [width, height] = self.size.map(|side| side as f32);
        assert!(window::loom_host_page_place(
            self.id,
            width,
            height,
            self.scale as f32,
            0.,
            0.,
            1.,
            1.,
            false,
            self.background(),
            c"".into(), 0., 0., 0, 0, 0).success);
    }
}

impl Drop for HostPage {
    fn drop(&mut self) {
        loom_bridge::loom_bridge_free(self.id);
    }
}

struct CaptureRun {
    page: HostPage,
    steps: usize,
    rate: f64,
    time: f64,
    on_step: Box<dyn FnMut(&mut HostPage, usize)>,
}

thread_local! {
    static ACTIVE: RefCell<Option<CaptureRun>> = const { RefCell::new(None) };
    static COVER_PIXELS: RefCell<Option<(u32, u32, Vec<u8>)>> = const { RefCell::new(None) };
    static COVER_PICTURE: RefCell<Option<DecodedPicture>> = const { RefCell::new(None) };
}

fn capture_page(
    page: HostPage,
    steps: usize,
    on_step: impl FnMut(&mut HostPage, usize) + 'static,
) -> (image::RgbaImage, usize) {
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {
        ACTIVE.with_borrow_mut(|run| {
            let run = run.as_mut().unwrap();
            run.page.show(run.time);
        });
    }
    extern "C" fn step(index: u32) -> f64 {
        ACTIVE.with_borrow_mut(|run| {
            let run = run.as_mut().unwrap();
            let idx = index as usize;
            if idx >= run.steps {
                return -1.;
            }
            run.time = (idx + 1) as f64 / run.rate;
            (run.on_step)(&mut run.page, idx);
            0.
        })
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}

    let [w, h] = page.size.map(|v| v as f32);
    let scale = page.scale as f32;
    ACTIVE.set(Some(CaptureRun {
        page,
        steps,
        rate: 60.,
        time: 0.,
        on_step: Box::new(on_step),
    }));
    let seq = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("loom-bbb-{}-{seq}.png", std::process::id()));
    let path = CString::new(file.to_str().unwrap()).unwrap();
    window::install_hooks(frame, mouse, scroll, key);
    assert!(window::loom_host_capture(path.as_c_str().into(), w, h, scale, frame, step));
    let bytes = std::fs::read(&file).unwrap();
    let _ = std::fs::remove_file(&file);
    let finished = ACTIVE.take().unwrap();
    let listed = finished.page.listed_children()
        + finished.page.child.as_ref().map_or(0, |(c, _)| c.listed_children());
    let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
    (img, listed)
}

fn shot(source: &str, size: [f64; 2], scale: f64) -> image::RgbaImage {
    let page = HostPage::open(source, size, scale, false, false);
    capture_page(page, 0, |_, _| {}).0
}

fn shot_with_theme(source: &str, size: [f64; 2], scale: f64, dark: bool, reduced: bool) -> image::RgbaImage {
    let page = HostPage::open(source, size, scale, dark, reduced);
    capture_page(page, 0, |_, _| {}).0
}

fn max_channel_gap(a: &image::RgbaImage, b: &image::RgbaImage) -> u8 {
    assert_eq!(a.dimensions(), b.dimensions());
    a.as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

fn backdrop_shot(modifiers: &str, under: &str, night: bool, reduced: bool) -> image::RgbaImage {
    let body = format!(
        r##"ZStack {{ Rect().gradient(colors: ["#ff0000", "#0000ff"], angle: 0).frame(width: 160, height: 100) {under} Rect().frame(width: 120, height: 80){modifiers} }}.fillWidth().fillHeight()"##
    );
    shot_with_theme(&body, [160., 100.], 1., night, reduced)
}

fn assert_backdrop_color(modifiers: &str, night: bool, reduced: bool, expected: [u8; 3]) {
    let picture = backdrop_shot(modifiers, r#"Text("Behind").font(30)"#, night, reduced);
    let p = picture.get_pixel(picture.width() / 2, picture.height() / 5).0;
    let rgb = [p[0], p[1], p[2]];
    assert!(
        rgb.into_iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
        "{modifiers} got {rgb:?} expected {expected:?}"
    );
}

#[test]
fn turned_dark_material_stays_dark() {
    let _guard = exclusive();
    for night in [false, true] {
        assert_backdrop_color(r#".backdrop(material: "ultraDark").rotation(3)"#, night, false, [13, 13, 13]);
        assert_backdrop_color(r#".backdrop(material: "dark").rotation(3)"#, night, false, [30, 30, 30]);
    }
    assert_backdrop_color(
        r##".backdrop(material: "window", tint: "#00000080", appearance: "dark").rotation(3)"##,
        false,
        false,
        [22, 22, 23],
    );
    assert_backdrop_color(r#".backdrop(material: "light").rotation(3)"#, false, false, [240, 240, 240]);
}

#[test]
fn reduced_transparency_draws_the_plate_in_place_of_the_blur() {
    let _guard = exclusive();
    let blur = backdrop_shot(".backdrop(blur: 6)", r#"Text("Behind").font(30)"#, false, false);
    let live = backdrop_shot(r#".backdrop(material: "ultraDark")"#, r#"Text("Behind").font(30)"#, false, false);
    assert_ne!(
        backdrop_shot(r#".backdrop(material: "ultraDark")"#, r#"Text("Behind").font(30)"#, false, true),
        live
    );
    assert_backdrop_color(r#".backdrop(material: "ultraDark")"#, false, true, [13, 13, 13]);
    assert_backdrop_color(r#".backdrop(material: "menu")"#, true, true, [40, 40, 40]);
    assert_ne!(
        backdrop_shot(".backdrop(blur: 6)", r#"Text("Behind").font(30)"#, false, true),
        blur
    );
    assert_backdrop_color(".backdrop(blur: 6)", false, true, [255, 255, 255]);
    assert_eq!(
        backdrop_shot(r#".backdrop(material: "variableBlur", blur: 6, edgeSize: 30)"#, r#"Text("Behind").font(30)"#, false, true),
        backdrop_shot(".hidden(true)", r#"Text("Behind").font(30)"#, false, true)
    );
}

#[test]
fn what_is_behind_backdrop_shows_through_and_is_blurred() {
    let _guard = exclusive();
    let text_behind = r#"Text("Behind").font(30)"#;
    let green_behind = r##"Rect().fill("#00ff00").frame(width: 40, height: 40)"##;
    let bare = backdrop_shot(".hidden(true)", text_behind, false, false);
    for look in [
        "blur: 6",
        r#"material: "window""#,
        r#"material: "ultraDark""#,
        r#"material: "light""#,
        r#"material: "menu""#,
        r#"material: "variableBlur", blur: 6, edgeSize: 30"#,
    ] {
        let m = format!(".backdrop({look})");
        let drawn = backdrop_shot(&m, text_behind, false, false);
        assert_ne!(drawn, bare, "{look}");
        assert_ne!(drawn, backdrop_shot(&m, green_behind, false, false), "{look}");
    }
    let top = backdrop_shot(r#".backdrop(material: "variableBlur", blur: 6, fade: "top", edgeSize: 40)"#, text_behind, false, false);
    let bottom = backdrop_shot(r#".backdrop(material: "variableBlur", blur: 6, fade: "bottom", edgeSize: 40)"#, text_behind, false, false);
    assert_ne!(top, bottom);
    assert_ne!(top, bare);
    assert_ne!(bottom, bare);
    assert_ne!(
        backdrop_shot(".backdrop(blur: 6)", text_behind, false, false),
        backdrop_shot(".backdrop(blur: 6).cornerRadius(30)", text_behind, false, false)
    );
    assert_ne!(
        backdrop_shot(".backdrop(blur: 6)", text_behind, false, false),
        backdrop_shot(".backdrop(blur: 6).opacity(0.5)", text_behind, false, false)
    );
}

fn with_cover_image<T>(f: impl FnOnce() -> T) -> T {
    extern "C" fn supply(
        _: safer_ffi::prelude::char_p::Raw,
        _: safer_ffi::prelude::char_p::Raw,
        _: f64,
        _: f64,
        _: f64,
        _: u32,
        _: u64,
    ) -> HostPicture {
        let id = COVER_PICTURE.with_borrow_mut(|slot| {
            if let Some(id) = slot.as_ref().and_then(|picture| picture.handle().ok()) {
                return id;
            }
            COVER_PIXELS.with_borrow(|pixels| {
                let (w, h, raw) = pixels.as_ref().unwrap();
                slot.insert(DecodedPicture::rgba(*w, *h, raw).unwrap())
                    .handle()
                    .unwrap()
            })
        });
        HostPicture {
            id,
            width: 64.,
            height: 48.,
            ..Default::default()
        }
    }
    let rgba = image::open(media::tests::fixture("sample.jpg")).unwrap().to_rgba8();
    COVER_PIXELS.set(Some((rgba.width(), rgba.height(), rgba.into_raw())));
    COVER_PICTURE.set(None);
    loom_host_page_image_source(Some(supply));
    let out = f();
    loom_host_page_image_source(None);
    COVER_PICTURE.set(None);
    COVER_PIXELS.set(None);
    out
}

fn cover_shot(modifiers: &str, around: &str) -> image::RgbaImage {
    let source = format!(
        r#"ZStack {{ ZStack {{ Image("cover").contentMode(.fill).frame(width: 60, height: 60){modifiers} }}{around} }}.fillWidth().fillHeight()"#
    );
    shot(&source, [160., 160.], 1.)
}

#[test]
fn blur_keyframes_match_static_pictures_and_groups() {
    let _guard = exclusive();
    with_cover_image(|| {
        let frames = r#".keyframes(blur: [0, 16], duration: 1, curve: "linear").scrub(by: 0.5)"#;
        assert_eq!(cover_shot(frames, ""), cover_shot(".blur(8)", ""));
        assert_eq!(cover_shot("", frames), cover_shot("", ".blur(8)"));
        assert_eq!(cover_shot(&format!(".blur(8){frames}.scrub(by: 0)"), ""), cover_shot("", ""));
    });
}

#[test]
fn blurred_picture_is_soft() {
    let _guard = exclusive();
    with_cover_image(|| {
        let sharp = cover_shot("", "");
        let soft = cover_shot(".blur(8)", "");
        assert_ne!(sharp, cover_shot(".hidden(true)", ""));
        assert_ne!(sharp, soft);
        assert_ne!(soft, cover_shot(".blur(3)", ""));
        assert_ne!(soft, cover_shot(".blur(8).opacity(0.3)", ""));
        assert_eq!(cover_shot(".blur(0)", ""), sharp);
        assert_eq!(cover_shot(".blur(8)", ""), soft);
    });
}

#[test]
fn blurred_picture_keeps_the_round_clip_around_it() {
    let _guard = exclusive();
    with_cover_image(|| {
        let square = cover_shot(".blur(8)", ".clip()");
        let round = cover_shot(".blur(8)", ".cornerRadius(30).clip()");
        assert_ne!(square, round);
        assert_ne!(square, cover_shot(".blur(8)", ""));
    });
}

#[test]
fn picture_inside_blurred_stack_is_soft_and_not_blurred_twice() {
    let _guard = exclusive();
    with_cover_image(|| {
        let sharp = cover_shot("", "");
        let stack = cover_shot("", ".blur(8)");
        assert_ne!(sharp, stack);
        assert_ne!(stack, cover_shot("", ".blur(3)"));
        assert_ne!(cover_shot(".blur(8)", ""), cover_shot(".blur(8)", ".blur(8)"));
    });
}

fn content_blur_shot(body: &str) -> image::RgbaImage {
    let source = format!("ZStack {{ {body} }}.fillWidth().fillHeight()");
    shot(&source, [160., 100.], 1.)
}

#[test]
fn every_kind_of_content_is_blurred() {
    let _guard = exclusive();
    let views = [
        r#"Text("Hidden").font(24)"#,
        r#"Text("Hidden").underline().color("red")"#,
        r#"Rect().fill("red").frame(width: 60, height: 40).cornerRadius(8)"#,
        r#"Circle().fill("red").frame(width: 40, height: 40)"#,
        r#"Rect().gradient(colors: ["red", "blue"]).frame(width: 60, height: 40)"#,
        r#"Path("M0 0 L60 0 L30 50 Z").fill("red").frame(width: 60, height: 50)"#,
        r#"Path("M4 25 L60 20").fill("clear").border("red", width: 5).frame(width: 64, height: 50)"#,
        r#"Text(spans: [["text": "Name", "background": "red", "color": "clear", "pill": true]])"#,
        r#"HStack { Circle().fill("red").frame(width: 20, height: 20) Text("Name") }.background("card")"#,
    ];
    for view in views {
        let sharp = content_blur_shot(view);
        let soft = content_blur_shot(&format!("{view}.blur(4)"));
        assert_ne!(sharp, soft, "{view}");
        assert_ne!(soft, content_blur_shot(&format!("{view}.blur(2)")), "{view}");
        assert_eq!(sharp, content_blur_shot(&format!("{view}.blur(0)")), "{view}");
    }
}

#[test]
fn blur_keeps_opacity_and_isolates_blends_and_shadows() {
    let _guard = exclusive();
    let square = r#"Rect().fill("red").frame(width: 60, height: 40)"#;
    assert_ne!(
        content_blur_shot(&format!("{square}.blur(4)")),
        content_blur_shot(&format!("{square}.blur(4).opacity(0.5)"))
    );
    let mixed = format!(r#"ZStack {{ {square}.blend("multiply") }}"#);
    assert_eq!(
        content_blur_shot(&format!("{mixed}.blur(4)")),
        content_blur_shot(&format!("ZStack {{ {square} }}.blur(4)"))
    );
    assert_ne!(content_blur_shot(&mixed), content_blur_shot(&format!("{mixed}.blur(4)")));
    let shadowed = format!("ZStack {{ {square}.shadow(radius: 6) }}");
    assert_ne!(content_blur_shot(&shadowed), content_blur_shot(&format!("{shadowed}.blur(4)")));
}

const HOLE: &str = r##"component Hole(size) { Circle().fill("#000000").frame(width: size, height: size).blend("destinationOut") }
"##;
const BOX: &str = r##"Rect().fill("#ff0000").frame(width: 24, height: 24)"##;

fn reach_plain(m: &str) -> String {
    format!(r##"VStack(spacing: 2) {{ {m} HStack(spacing: 2) {{ {m} Rect().fill("#00ff00").frame(width: 10, height: 6) Text("plain") }} }}"##)
}

fn reach_shot(
    source: &str,
    child: Option<&str>,
    listed: bool,
    steps: usize,
    change: impl FnMut(&mut HostPage, usize) + 'static,
) -> (image::RgbaImage, usize) {
    let mut page = HostPage::open(&format!("{HOLE}{source}"), [120., 120.], 2., false, false);
    page.set_list_children(listed);
    if let Some(child_src) = child {
        let mut sub = HostPage::open(&format!("{HOLE}{child_src}"), [120., 120.], 2., false, false);
        sub.set_list_children(listed);
        page.child = Some((Box::new(sub), "screen:child"));
    }
    capture_page(page, steps, change)
}

fn assert_same_as_long_way<F, G>(
    name: &str,
    document: F,
    child: Option<G>,
    steps: &[usize],
    change: impl Fn(&mut HostPage, usize) + Copy + 'static,
) -> Vec<image::RgbaImage>
where
    F: Fn(&str) -> String,
    G: Fn(&str) -> String,
{
    let mark = r#"if no { Rect().blend("destinationOut") }"#;
    let made = |marker: &str, listed: bool, count: usize| {
        let doc = format!("state no = false\n{}", document(marker));
        let sub = child.as_ref().map(|c| format!("state no = false\n{}", c(marker)));
        reach_shot(&doc, sub.as_deref(), listed, count, move |p, s| change(p, s))
    };
    steps
        .iter()
        .map(|&count| {
            let long = made(mark, false, count);
            let mut shortest = 0;
            for marker in ["", mark] {
                for listed in [true, false] {
                    let other = made(marker, listed, count);
                    assert_eq!(
                        other.0, long.0,
                        "{name}, step {count}, marker {}, listed {listed}",
                        !marker.is_empty()
                    );
                    if !listed {
                        assert_eq!(other.1, 0, "{name}");
                    }
                    if marker.is_empty() && listed {
                        shortest = other.1;
                    }
                }
            }
            assert!(
                shortest > made(mark, true, count).1,
                "{name}: containers without a blend keep the short way"
            );
            long.0
        })
        .collect()
}

#[test]
fn only_a_container_that_holds_a_cut_leaves_the_short_way() {
    let _guard = exclusive();
    let listed = |view: &str| -> usize {
        let plain = reach_plain("");
        let src = format!(
            "state effect = \"normal\"\nstate on = false\nZStack {{ VStack {{ HStack {{ ZStack {{ {BOX} {view} }} }} {plain} }} }}"
        );
        reach_shot(&src, None, true, 0, |_, _| {}).1
    };
    let without = listed("Circle().frame(width: 8, height: 8)");
    let per_container = listed("ZStack { Circle().frame(width: 8, height: 8) }") - without;
    assert!(per_container > 0);
    assert_eq!(listed(r#"Circle().frame(width: 8, height: 8).blend("multiply")"#), without);
    for view in [
        "Hole(size: 8)",
        "if on { Hole(size: 8) }",
        "for n in [1] key n { Circle().frame(width: 8, height: 8).blend(effect) }",
    ] {
        assert_eq!(listed(view), without - per_container, "{view}");
    }
}

#[test]
fn a_view_that_comes_and_goes_under_plain_containers_cuts_as_on_the_long_way() {
    let _guard = exclusive();
    let pictures = assert_same_as_long_way(
        "coming and going",
        |m| {
            let plain = reach_plain(m);
            format!(
                r##"state on = false
state effect = "normal"
ZStack(alignment: "topLeading") {{ {m}
    VStack(spacing: 4) {{ {m}
        HStack(spacing: 4) {{ {m}
            ZStack {{ {m} {BOX} if on {{ Hole(size: 16) }} }}
            ZStack {{ {m} {BOX} for n in [1] key n {{ Circle().fill("#000000").frame(width: 12, height: 12).blend(effect) }} }}
            ZStack {{ {m} {BOX} if on {{ if on {{ Hole(size: 8) }} }} }}
        }}
        {plain}
    }}
}}.frame(width: 120, height: 120).background("#0000ff")"##
            )
        },
        None::<fn(&str) -> String>,
        &[0, 1, 2, 3],
        |page, step| {
            if step != 1 {
                page.set("on", flag(step == 0));
            }
            if step == 1 {
                page.set("effect", text("destinationOut"));
            }
        },
    );
    for pair in pictures.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

#[test]
fn what_changes_below_a_blended_view_is_mixed_afresh() {
    let _guard = exclusive();
    let pictures = assert_same_as_long_way(
        "below",
        |m| {
            let plain = reach_plain(m);
            format!(
                r##"state tint = "#ff0000"
ZStack(alignment: "topLeading") {{ {m}
    HStack(spacing: 0) {{ {m} Rect().fill(tint).frame(width: 60, height: 60) {plain} }}
    VStack {{ {m} HStack {{ {m} Rect().fill("#808080").frame(width: 40, height: 40).blend("differenceBlendMode") }} }}
    VStack {{ {m} HStack {{ {m} Circle().fill("#000000").frame(width: 14, height: 14).blend("sourceOut") }} }}
}}.frame(width: 120, height: 120).background("#0000ff")"##
            )
        },
        None::<fn(&str) -> String>,
        &[0, 1],
        |page, _| page.set("tint", text("#ffff00")),
    );
    assert_ne!(pictures[0], pictures[1]);
}

#[test]
fn rows_of_a_scrolled_list_are_cut_as_on_the_long_way() {
    let _guard = exclusive();
    let pictures = assert_same_as_long_way(
        "scrolled",
        |m| {
            let plain = reach_plain(m);
            format!(
                r##"state dot = 14
ZStack(alignment: "topLeading") {{ {m}
    ScrollView {{ {m}
        VStack(spacing: 4) {{ {m}
            for row in range(40) key row {{
                HStack(spacing: 4) {{ {m}
                    ZStack {{ {m} {BOX} if row % 3 == 0 {{ Hole(size: dot) }} }}
                    {plain}
                }}
            }}
        }}
    }}.frame(width: 120, height: 100)
    HStack {{ {m} Rect().fill("#808080").frame(width: 120, height: 20).blend("difference") }}
}}.frame(width: 120, height: 120).background("#0000ff")"##
            )
        },
        None::<fn(&str) -> String>,
        &[0, 3, 8, 14],
        |page, step| {
            page.scroll([60., 60.], 0., -23., true);
            if step == 10 {
                page.set("dot", int(20));
            }
        },
    );
    let unique: HashSet<Vec<u8>> = pictures.iter().map(|p| p.as_raw().clone()).collect();
    assert_eq!(unique.len(), pictures.len());
}

#[test]
fn cuts_inside_clips_masks_and_layers_of_their_own_match_the_long_way() {
    let _guard = exclusive();
    for wrapper in [
        ".cornerRadius(12).clip()",
        r#".mask("circle")"#,
        ".blur(2)",
        ".opacity(0.5)",
        ".rotation(90)",
        ".scale(x: 1, y: -1)",
    ] {
        let _ = assert_same_as_long_way(
            wrapper,
            |m| {
                let plain = reach_plain(m);
                format!(
                    r##"ZStack(alignment: "topLeading") {{ {m}
    VStack(spacing: 2) {{ {m}
        HStack(spacing: 2) {{ {m} ZStack {{ {m} {BOX} Hole(size: 16) }} ZStack {{ {m} {BOX} Rect().fill("#00ff00").frame(width: 8, height: 8).blend("multiply") }} }}
        {plain}
    }}.frame(width: 70, height: 50){wrapper}
    {plain}
}}.frame(width: 120, height: 120).background("#0000ff")"##
                )
            },
            None::<fn(&str) -> String>,
            &[0],
            |_, _| {},
        );
    }
}

#[test]
fn a_hosted_view_with_a_cut_matches_the_long_way() {
    let _guard = exclusive();
    let outer = |m: &str| {
        let plain = reach_plain(m);
        format!(
            r##"ZStack(alignment: "topLeading") {{ {m}
    VStack(spacing: 2) {{ {m} Media("screen:child").frame(width: 100, height: 60) {plain} }}
    HStack {{ {m} Rect().fill("#808080").frame(width: 30, height: 30).blend("difference") }}
}}.frame(width: 120, height: 120).background("#0000ff")"##
        )
    };
    let child = |m: &str| {
        let plain = reach_plain(m);
        format!("VStack(spacing: 2) {{ {m} HStack(spacing: 2) {{ {m} ZStack {{ {m} {BOX} Hole(size: 16) }} }} {plain} }}")
    };
    let pictures = assert_same_as_long_way("hosted", outer, Some(child), &[0], |_, _| {});
    let missing = reach_shot(
        &outer("").replace("screen:child", "screen:none"),
        Some(&child("")),
        true,
        0,
        |_, _| {},
    )
    .0;
    assert_ne!(pictures[0], missing);
}

fn blend_shot(body: &str, scale: f64) -> image::RgbaImage {
    shot(body, [60., 40.], scale)
}

fn over(base: &str, top: &str) -> String {
    format!(r#"ZStack {{ Rect().fill("{base}").frame(width: 60, height: 40) {top} }}.frame(width: 60, height: 40)"#)
}

fn assert_same_clip(actual: &image::RgbaImage, expected: &image::RgbaImage, label: &str) {
    if glass::loom_glass_supported() {
        assert_eq!(actual, expected, "{label}");
    } else {
        assert!(max_channel_gap(actual, expected) <= 20, "{label}");
    }
}

#[test]
fn a_view_is_mixed_with_what_is_behind_it() {
    let _guard = exclusive();
    let half = r##"Rect().fill("#ff0000").frame(width: 30, height: 20)"##;
    let expected = blend_shot(&over("#0000ff", r##"Rect().fill("#ff00ff").frame(width: 30, height: 20)"##), 2.);
    assert_eq!(blend_shot(&over("#0000ff", &format!(r#"{half}.blend("plusL")"#)), 2.), expected);
    assert_eq!(blend_shot(&over("#0000ff", &format!(r#"{half}.blend("screen")"#)), 2.), expected);
    assert_ne!(blend_shot(&over("#0000ff", half), 2.), expected);
    assert_eq!(
        blend_shot(&over("#0000ff", &format!(r#"{half}.blend("normal")"#)), 2.),
        blend_shot(&over("#0000ff", half), 2.)
    );
}

#[test]
fn a_view_is_mixed_with_its_content() {
    let _guard = exclusive();
    let views = [
        r##"Text("Mix").font(20).color("#ff0000")"##,
        r##"Path("M0 0 L30 0 L15 20 Z").fill("#ff0000").frame(width: 30, height: 20)"##,
        r##"ZStack { Circle().fill("#ff0000").frame(width: 20, height: 20) }.frame(width: 30, height: 20)"##,
    ];
    for view in views {
        let mixed = blend_shot(&over("#0000ff", &format!(r#"{view}.blend("plusL")"#)), 2.);
        assert_ne!(mixed, blend_shot(&over("#0000ff", view), 2.), "{view}");
        if !view.starts_with("Text") {
            let solid = view.replace("#ff0000", "#ff00ff");
            assert_eq!(
                mixed,
                blend_shot(&over("#0000ff", &format!(r#"{solid}.blend("plusL")"#)), 2.),
                "{view}"
            );
        }
        assert_ne!(
            mixed,
            blend_shot(&over("#0000ff", &format!(r#"{view}.opacity(0.5).blend("plusL")"#)), 2.),
            "{view}"
        );
    }
}

#[test]
fn a_view_mixes_its_fill_and_its_blended_children_together() {
    let _guard = exclusive();
    let child = r##"Rect().fill("#00ff00").frame(width: 10, height: 10) Circle().fill("#00ff00").frame(width: 4, height: 4).blend("multiply")"##;
    let mixed = format!(r##"ZStack {{ {child} }}.frame(width: 30, height: 20).background("#ff0000").blend("plusL")"##);
    let plain = r##"ZStack { Rect().fill("#00ffff").frame(width: 10, height: 10) }.frame(width: 30, height: 20).background("#ff00ff")"##;
    assert_eq!(blend_shot(&over("#0000ff", &mixed), 2.), blend_shot(&over("#0000ff", plain), 2.));
}

#[test]
fn a_blended_view_that_holds_glass_or_a_backdrop_mixes_only_its_fill() {
    let _guard = exclusive();
    let below = r##"Rect().fill("#00ffff").frame(width: 30, height: 40).offset(x: 15)"##;
    let size = ".frame(width: 40, height: 20)";
    let dot = r##"Rect().fill("#00ff00").frame(width: 8, height: 8)"##;
    let shown = |views: &str| blend_shot(&over("#ff80c0", &format!("{below} {views}")), 2.);
    let empty = shown("");
    for mode in ["multiply", "screenBlendMode", "plusL"] {
        let fill = format!(r##"Rect().fill("#cc6622"){size}.blend("{mode}")"##);
        let group = |pane: &str| format!(r##"ZStack {{ {pane} {dot} }}{size}.background("#cc6622").blend("{mode}")"##);
        for look in [".backdrop(blur: 6)", ".glass(radius: 8)"] {
            let pane = format!("Rect(){size}{look}");
            let apart = if look.starts_with(".glass") { format!("{fill} {pane}") } else { format!("{pane} {fill}") };
            for (view, apart) in [(format!("{fill}{look}"), apart), (group(&pane), format!("{fill} {pane} {dot}"))] {
                let (view, apart) = (shown(&view), shown(&apart));
                assert!(apart != empty, "{mode} {look}");
                assert!(view == apart, "{mode} {look}: {} points differ", view.pixels().zip(apart.pixels()).filter(|(a, b)| a != b).count());
            }
        }
    }
}

#[test]
fn nested_blends_without_fills_read_the_nearest_backdrop() {
    let _guard = exclusive();
    let nested = r##"ZStack {
        Rect().fill("#ffff00").frame(width: 30, height: 20)
        ZStack {
            Rect().fill("#ff0000").frame(width: 16, height: 12)
            Rect().fill("#ffffff").frame(width: 16, height: 12).blend("differenceBlendMode")
        }.frame(width: 16, height: 12).blend("multiply")
    }.frame(width: 30, height: 20).blend("plusL")"##;
    let flat = r##"ZStack {
        Rect().fill("#ffffff").frame(width: 30, height: 20)
        Rect().fill("#00ffff").frame(width: 16, height: 12)
    }.frame(width: 30, height: 20)"##;
    assert_eq!(blend_shot(&over("#0000ff", nested), 2.), blend_shot(&over("#0000ff", flat), 2.));
}

#[test]
fn rounded_clips_apply_once_inside_and_around_a_blend() {
    let _guard = exclusive();
    let layers = r##"ZStack {
        Rect().fill("#ff0000").frame(width: 60, height: 40)
        Rect().fill("#ffff00").frame(width: 60, height: 40).blend("screenBlendMode")
    }"##;
    let clip = ".frame(width: 30, height: 20).cornerRadius(10).clip()";
    let inside = format!(r#"{layers}{clip}.blend("plusL")"#);
    let outside = format!(r#"ZStack {{ {layers}.frame(width: 60, height: 40).blend("plusL") }}{clip}"#);
    let flat = r##"Rect().fill("#ffffff").frame(width: 30, height: 20).cornerRadius(10)"##;
    for scale in [1., 2.] {
        let expected = blend_shot(&over("#0000ff", flat), scale);
        for view in [&inside, &outside] {
            assert_same_clip(&blend_shot(&over("#0000ff", view), scale), &expected, &format!("{scale}x {view}"));
        }
    }
}

#[test]
fn a_view_and_its_blended_sibling_share_the_rounded_clip() {
    let _guard = exclusive();
    let red = r##"Rect().fill("#ff0000").frame(width: 60, height: 40)"##;
    let neutral = r##"ZStack { Rect().fill("#000000").frame(width: 60, height: 40) }.frame(width: 60, height: 40).blend("plusL")"##;
    for scale in [1., 2.] {
        let clipped = |sibling: &str| {
            blend_shot(
                &over("#0000ff", &format!("ZStack {{ {red} {sibling} }}.frame(width: 30, height: 20).cornerRadius(10).clip()")),
                scale,
            )
        };
        assert_same_clip(&clipped(neutral), &clipped(""), &format!("{scale}x"));
    }
}

#[test]
fn opacity_on_a_parent_isolates_both_box_and_view_blends() {
    let _guard = exclusive();
    let rect = r##"Rect().fill("#ff0000").frame(width: 60, height: 40)"##;
    let wrapped = |view: &str| format!("ZStack {{ {view} }}.frame(width: 60, height: 40)");
    for source in [rect.to_string(), wrapped(rect)] {
        let mixed = format!(r#"{source}.blend("multiplyBlendMode")"#);
        let faded = blend_shot(&over("#0000ff", &format!("{}.opacity(0.5)", wrapped(&mixed))), 2.);
        let own = blend_shot(&over("#0000ff", &format!("{mixed}.opacity(0.5)")), 2.);
        let parent_px = faded.get_pixel(15, 15).0;
        let own_px = own.get_pixel(15, 15).0;
        assert!(parent_px[0].abs_diff(128) <= 1, "{parent_px:?}");
        assert!(parent_px[2].abs_diff(128) <= 1, "{parent_px:?}");
        assert_eq!(own_px[0], 0, "{own_px:?}");
        assert!(own_px[2].abs_diff(128) <= 1, "{own_px:?}");
        assert_eq!(
            blend_shot(&over("#0000ff", &wrapped(&mixed)), 2.),
            blend_shot(&over("#000000", ""), 2.)
        );
    }
}

#[test]
fn a_cutout_leaves_a_hole_of_its_shape() {
    let _guard = exclusive();
    let empty = blend_shot(&over("#0000ff", ""), 2.);
    for name in ["destinationOut", "sourceOut"] {
        let cut = |color: &str, blend: &str| {
            blend_shot(&over("#0000ff", &format!(r#"Circle().fill("{color}").frame(width: 20, height: 20){blend}"#)), 2.)
        };
        let hole = cut("#ff0000", &format!(r#".blend("{name}")"#));
        let dynamic = format!(
            "state effect = \"{name}\"\n{}",
            over("#0000ff", r##"Circle().fill("#ff0000").frame(width: 20, height: 20).blend(effect)"##)
        );
        assert_eq!(blend_shot(&dynamic, 2.), hole, "{name}");
        assert_ne!(hole, empty, "{name}");
        assert_eq!(hole, cut("#00ff00", &format!(r#".blend("{name}")"#)), "{name}");
        assert_ne!(hole, cut("#ff0000", ""), "{name}");
    }
}

#[test]
fn a_cutout_inside_a_condition_or_a_loop_cuts_the_views_below_it() {
    let _guard = exclusive();
    for name in ["destinationOut", "sourceOut", "copy"] {
        let shape = format!(r##"Circle().fill("#ff0000@0.5").frame(width: 20, height: 20).blend("{name}")"##);
        let direct = blend_shot(&over("#0000ff", &shape), 2.);
        assert_ne!(direct, blend_shot(&over("#0000ff", ""), 2.), "{name}");
        assert_eq!(blend_shot(&over("#0000ff", &format!("if true {{ {shape} }}")), 2.), direct, "{name}");
        assert_eq!(
            blend_shot(&over("#0000ff", &format!("for i in [1] {{ if i > 0 {{ {shape} }} }}")), 2.),
            direct,
            "{name}"
        );
    }
}

#[test]
fn a_hidden_cutout_inside_a_group_changes_nothing() {
    let _guard = exclusive();
    let scene = |cutter: &str| {
        over("#0000ff", &format!(r##"ZStack {{ Rect().fill("#ff0000").frame(width: 34, height: 20); {cutter} }}.frame(width: 20, height: 20)"##))
    };
    let cutter = r##"Rect().fill("#00ff00").frame(width: 10, height: 10).blend("destinationOut")"##;
    let plain = blend_shot(&scene(""), 2.);
    assert_eq!(blend_shot(&scene(&format!("Group {{ {cutter} }}.hidden(true)")), 2.), plain);
    assert_ne!(blend_shot(&scene(&format!("Group {{ {cutter} }}")), 2.), plain);
}

#[test]
fn a_cutout_also_cuts_among_views_with_an_order_of_their_own() {
    let _guard = exclusive();
    let scene = |order: &str, cutter: &str| {
        over(
            "#0000ff",
            &format!(r##"ZStack {{ Rect().fill("#ff0000").frame(width: 20, height: 20){order}; {cutter} }}.frame(width: 20, height: 20)"##),
        )
    };
    let cutter = r##"Rect().fill("#00ff00").frame(width: 10, height: 10).blend("destinationOut")"##;
    let direct = blend_shot(&scene("", cutter), 2.);
    for order in [".zIndex(0)", ".zIndex(-1)"] {
        assert_eq!(blend_shot(&scene(order, cutter), 2.), direct, "{order}");
        assert_eq!(blend_shot(&scene(order, &format!("if true {{ {cutter} }}")), 2.), direct, "{order}");
    }
    let uncut = blend_shot(&scene(".zIndex(1)", ""), 2.);
    assert_ne!(direct, uncut);
    assert_eq!(blend_shot(&scene(".zIndex(1)", cutter), 2.), uncut);
}

#[test]
fn a_mixed_view_is_cut_by_the_corners_of_its_parent() {
    let _guard = exclusive();
    let rows = |heights: &[usize], blend: &str| {
        let joined = heights
            .iter()
            .map(|h| format!(r##"Rect().fill("#ff0000").frame(width: 40, height: {h}){blend}"##))
            .collect::<Vec<_>>()
            .join("\n");
        over("#0000ff", &format!("VStack(spacing: 0) {{ {joined} }}.frame(width: 40, height: 30).cornerRadius(15).clip()"))
    };
    let rounded = r##"Rect().fill("#ff0000").frame(width: 40, height: 30).cornerRadius(15) Rect().fill("#ff0000").frame(width: 4, height: 4)"##;
    let whole = blend_shot(&over("#0000ff", &format!(r#"ZStack {{ {rounded} }}.frame(width: 40, height: 30).blend("plusL")"#)), 2.);
    for heights in [&[30usize][..], &[12, 18]] {
        assert_eq!(blend_shot(&rows(heights, r#".blend("plusL")"#), 2.), whole, "{heights:?}");
    }
    assert_ne!(blend_shot(&rows(&[30], ""), 2.), whole);
}

#[test]
fn every_kind_of_box_gradient_is_mixed() {
    let _guard = exclusive();
    for kind in ["linear", "radial", "conic"] {
        let box_view = format!(r##"Rect().gradient(type: "{kind}", colors: ["#ff0000", "#ff0000"]).frame(width: 60, height: 40)"##);
        for opacity in ["", ".opacity(0.5)"] {
            let solid = format!(r##"Rect().fill("#ff0000").frame(width: 60, height: 40).blend("plusL"){opacity}"##);
            let mixed = blend_shot(&over("#0000ff", &format!(r#"{box_view}.blend("plusL"){opacity}"#)), 2.);
            assert!(max_channel_gap(&mixed, &blend_shot(&over("#0000ff", &solid), 2.)) <= 2, "{kind}{opacity}");
            assert!(
                max_channel_gap(&mixed, &blend_shot(&over("#0000ff", &format!("{box_view}{opacity}")), 2.)) > 40,
                "{kind}{opacity}"
            );
        }
    }
}

#[test]
fn a_turned_view_is_mixed_with_what_is_behind_it() {
    let _guard = exclusive();
    if !glass::loom_glass_supported() {
        return;
    }
    let base = r##"ZStack { Rect().fill("#0000ff").frame(width: 60, height: 40) Rect().fill("#00ff00").frame(width: 60, height: 10) }"##;
    let views = [
        r##"Rect().fill("#c00000").frame(width: 30, height: 30)"##,
        r##"ZStack { Rect().fill("#c00000").frame(width: 30, height: 30) Rect().fill("#c0c000").frame(width: 10, height: 10) }"##,
    ];
    for view in views {
        for blend in ["plusL", "multiply", "differenceBlendMode"] {
            let upright = blend_shot(&format!(r#"ZStack {{ {base} {view}.blend("{blend}") }}"#), 2.);
            assert!(max_channel_gap(&upright, &blend_shot(&format!("ZStack {{ {base} {view} }}"), 2.)) > 40);
            for turn in [".rotation(90)", ".scale(x: 1, y: -1)", ".transform(matrix: [0, 1, -1, 0, 0, 0])"] {
                assert!(
                    max_channel_gap(
                        &blend_shot(&format!(r#"ZStack {{ {base} {view}{turn}.blend("{blend}") }}"#), 2.),
                        &upright
                    ) <= 2,
                    "{blend}{turn}"
                );
                assert!(
                    max_channel_gap(
                        &blend_shot(&format!(r#"ZStack {{ {base} ZStack {{ {view}.blend("{blend}") }}{turn} }}"#), 2.),
                        &upright
                    ) <= 2,
                    "child {blend}{turn}"
                );
            }
        }
    }
}

#[test]
fn blends_are_mixed_inside_the_picture_of_a_view() {
    let _guard = exclusive();
    let layers = |blend: &str| {
        format!(r##"ZStack {{ Rect().fill("#0000ff").frame(width: 40, height: 40) Rect().fill("#ff0000").frame(width: 40, height: 40){blend} }}"##)
    };
    let mixed = r##"ZStack { Rect().fill("#ff00ff").frame(width: 40, height: 40) }"##;
    let effect = r#".layerEffect("identity", passes: [["blur": [6, 3], "edge": "extend"]])"#;
    let flipped = format!("{effect}.scale(x: 1, y: -1)");
    for (picture, edge) in [(".blur(3)", 10u8), (effect, 2), (flipped.as_str(), 2)] {
        let expected = blend_shot(&format!("{mixed}{picture}"), 2.);
        assert!(
            max_channel_gap(&blend_shot(&format!(r#"{}{picture}"#, layers(r#".blend("plusL")"#)), 2.), &expected) <= edge,
            "{picture}"
        );
        assert!(
            max_channel_gap(&blend_shot(&format!("{}{picture}", layers("")), 2.), &expected) > 100,
            "{picture}"
        );
    }
}

#[test]
fn a_gradient_is_mixed() {
    let _guard = exclusive();
    let gradient = r##"Rect().frame(width: 60, height: 40).gradient(colors: ["#000000", "#ff0000"], angle: 90)"##;
    let mixed = blend_shot(&over("#0000ff", &format!(r#"{gradient}.blend("plusL")"#)), 2.);
    assert_ne!(mixed, blend_shot(&over("#0000ff", gradient), 2.));
    assert_ne!(mixed, blend_shot(&over("#0000ff", ""), 2.));
}
