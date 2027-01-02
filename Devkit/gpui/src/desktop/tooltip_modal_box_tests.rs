#![forbid(unsafe_code)]

use crate::desktop::{
    media,
    runtime_render::{Capture, DesktopMeasurer, Input, NativePage},
    stage,
    window,
};
use gpui::px;
use loom_compiler::{Options, Trust as CompileTrust, libraries::Libraries};
use loom_render::{
    list::Trust,
    runtime::{
        Grid, Page, PageEvent, PageInput as Touch, PageSurface, Point, Size, SlotId, StateInput,
        Tap, TimedInput,
    },
};
use std::{
    collections::HashSet,
    ffi::CString,
    sync::atomic::{AtomicU32, Ordering},
};

const DAY_BG: u32 = 0xffff_ffff;
static SHOT_SEQ: AtomicU32 = AtomicU32::new(1);

fn compiled(source: &str) -> Vec<u8> {
    let options = Options {
        trust: CompileTrust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap()
}

struct ShotPage {
    page: Page<'static>,
    native: NativePage,
    capture: Capture,
    surface: PageSurface,
    scale: f64,
}

impl ShotPage {
    fn open(source: &str, size: [f64; 2], scale: f64, bg: Option<u32>) -> Self {
        Self::open_with(source, size, scale, bg, false)
    }

    fn open_with(source: &str, size: [f64; 2], scale: f64, bg: Option<u32>, dark: bool) -> Self {
        let bytes = compiled(source);
        let mut grid = Grid::default();
        grid.backing = scale;
        let surface = PageSurface {
            viewport: Size { width: size[0], height: size[1] },
            now: 0.,
            grid,
            dark,
            renders_frames: true,
            accessibility: true,
            capturing: true,
            ..PageSurface::default()
        };
        let mut measure = DesktopMeasurer::new(scale);
        let mut page = Page::open_owned(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        page.set_keeps_tooltip(true);
        let capture = Capture::open_on(size[0] as f32, size[1] as f32, scale as f32, bg).unwrap();
        Self {
            page,
            native: NativePage::default(),
            capture,
            surface,
            scale,
        }
    }

    fn slot(&self, name: &str) -> SlotId {
        let session = self.page.session();
        let idx = session
            .document()
            .slots
            .iter()
            .position(|slot| session.values().string(slot.name).unwrap() == name)
            .unwrap();
        SlotId(idx as u32)
    }

    fn set_at(&mut self, now: f64, name: &str, value: StateInput<'_>) {
        self.surface.now = now;
        let slot = self.slot(name);
        let mut measure = DesktopMeasurer::new(self.scale);
        let _ = self
            .page
            .step(&[PageEvent::Set(slot, value)], &[], self.surface, &mut measure)
            .unwrap();
    }

    fn input_at(&mut self, now: f64, events: &[Touch<'_>]) {
        self.surface.now = now;
        let timed: Vec<_> = events.iter().map(|&event| TimedInput { time: now, event }).collect();
        let tap = |_, local: Option<Point>, _| Tap {
            local: local.unwrap_or_default(),
            ..Tap::default()
        };
        let mut measure = DesktopMeasurer::new(self.scale);
        let _ = self
            .page
            .step_inputs(&[], &timed, self.surface, &mut measure, tap)
            .unwrap();
    }

    fn hover(&mut self, now: f64, x: f64, y: f64) {
        self.input_at(
            now,
            &[Touch::Hover {
                point: Point { x, y },
                leave_local: None,
                content_changed: false,
            }],
        );
    }

    fn mouse_down(&mut self, now: f64, x: f64, y: f64) {
        let point = Point { x, y };
        self.hover(now, x, y);
        self.input_at(
            now,
            &[
                Touch::DragBegin { point },
                Touch::PressHandlerBegin { point, replacing: true },
                Touch::ClickPress { point, clicks: 1 },
            ],
        );
    }

    fn click(&mut self, now: f64, x: f64, y: f64) {
        let point = Point { x, y };
        self.mouse_down(now, x, y);
        self.input_at(
            now,
            &[
                Touch::DragEnd { point, threshold: 3., modifiers: 0 },
                Touch::PressHandlerEnd { point: Some(point) },
                Touch::Release { point, window_local: None, cancelled: false },
            ],
        );
    }

    fn shot_at(&mut self, now: f64) -> image::RgbaImage {
        self.surface.now = now;
        let mut measure = DesktopMeasurer::new(self.scale);
        let _ = self.page.step(&[], &[], self.surface, &mut measure).unwrap();
        let snap = self.page.snapshot().unwrap();
        let scene = self.native.shot_scene(&snap).unwrap();
        match self.capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap() {
            Some(img) => img,
            None => self.capture.expose().unwrap(),
        }
    }
}

fn box_src(view: &str, style: &str) -> String {
    format!(
        r##"state text = ""
ZStack {{ {view}{style}.frame(width: 80, height: 50).cornerRadius(9).id("box") }}.fillWidth().fillHeight().background("#d0d0d0")"##
    )
}

fn box_shot(view: &str, style: &str) -> image::RgbaImage {
    ShotPage::open(&box_src(view, style), [140., 90.], 2., Some(DAY_BG)).shot_at(0.)
}

#[test]
fn box_styles_render_identically_with_and_without_ripple() {
    let _guard = media::tests::exclusive();
    let boxes = [
        (r#"VStack { }.background(.card)"#, ".shadow(5)"),
        (r#"VStack { }.background(.card)"#, r##".shadow(color: "#ff0000", radius: 4, x: 3, y: -2, opacity: 0.7)"##),
        (r#"VStack { }.background(.card)"#, ".shadow(color: .accent, path: false)"),
        (r#"VStack { }.background(.card).border(.accent, 2)"#, r#".shadow(2).blend("multiply")"#),
        ("Circle().fill(.green)", ".shadow(color: .accent, radius: 7)"),
        ("Rect().fill(.green)", r##".gradient(colors: ["accent", "#ff000080", "purple"], angle: 30, stops: [0, 0.2, 1])"##),
        ("VStack { }", r#".gradient(colors: ["accent", "purple"], type: "radial").shadow(3)"#),
        ("VStack { }", r#".gradient(colors: ["accent", "purple"], type: "conic").border(.green, 2)"#),
        (r#"VStack { }.background(.card)"#, ".border(.accent, top: 2, bottom: 40, leading: 3, trailing: 200)"),
        (r#"VStack { }.background(.card).clip()"#, r##".border("#ff000080", top: 6, leading: 9)"##),
        (r#"VStack { }.background(.card)"#, ".border(.accent, 3, dash: [6, 4])"),
        (r#"VStack { }.background(.card)"#, ".border(.accent, 3, dash: [6, 0, 2, 4]).gradient(colors: [])"),
    ];
    for (view, style) in boxes {
        let shown = box_shot(view, style);
        assert_eq!(shown, box_shot(view, &format!("{style}.ripple(.red)")), "{style}");
        assert_ne!(shown, box_shot(view, ""), "{style}");
    }
}

#[test]
fn box_every_shadow_and_border_value_is_drawn() {
    let _guard = media::tests::exclusive();
    let styles = [
        "",
        ".shadow(6)",
        ".shadow(radius: 9)",
        ".shadow(x: 5)",
        ".shadow(y: 9)",
        r##".shadow(color: "#ff0000")"##,
        ".shadow(opacity: 0.6)",
        ".border(.accent, 3)",
        ".border(.accent, 3, dash: [6, 4])",
        r#".border(.accent, 3, dash: ["pattern": [9, 3]])"#,
        r#".border(.accent, 3, dash: ["value": [3, 9]])"#,
        r##".border("#ff000080", top: 6, leading: 9)"##,
        r##".border("#ff000080", top: 6, leading: 9).clip()"##,
        r##".border("#ff000080", bottom: 6, trailing: 9)"##,
    ];
    let shot = |style: &str| box_shot("VStack { }.background(.card)", style);
    let pictures: Vec<_> = styles.iter().map(|s| shot(s)).collect();
    let unique: HashSet<Vec<u8>> = pictures.iter().map(|p| p.as_raw().clone()).collect();
    assert_eq!(unique.len(), styles.len());
    assert_eq!(shot(".shadow(color: .black, radius: 6, x: 0, y: 2, opacity: 0.18)"), pictures[1]);
    assert_eq!(shot(".shadow(opacity: 0.18)"), pictures[1]);
    assert_eq!(shot(".shadow(radius: 9, opacity: 0.18)"), pictures[2]);
    for style in [
        r##".border("#ff000080", top: -5, bottom: 6, trailing: 9)"##,
        r##".border("#ff000080", 0, bottom: 6, trailing: 9)"##,
    ] {
        assert_eq!(shot(style), pictures[13], "{style}");
    }
}

#[test]
fn box_sides_cover_edges_once() {
    let _guard = media::tests::exclusive();
    let view = "VStack { }.background(.card)";
    let sides = |widths: &str| box_shot(view, &format!(r##".border("#ff000080", {widths})"##));
    let covered = |edges: &[(f64, f64, f64, f64)]| {
        let rects: String = edges
            .iter()
            .map(|(w, h, x, y)| {
                format!(r##"Rect().fill("#ff000080").frame(width: {w}, height: {h}).offset(x: {x}, y: {y})"##)
            })
            .collect::<Vec<_>>()
            .join(" ");
        box_shot(&format!("ZStack {{ {view}.frame(width: 80, height: 50).cornerRadius(9) {rects} }}"), "")
    };
    assert_eq!(
        sides("top: 6, bottom: 4, leading: 10, trailing: 6"),
        covered(&[(80., 6., 0., -22.), (80., 4., 0., 23.), (10., 40., -35., 1.), (6., 40., 37., 1.)])
    );
    let whole = covered(&[(80., 50., 0., 0.)]);
    for widths in ["top: 60, bottom: 9", "top: 30, bottom: 30", "leading: 90, trailing: 9", "leading: 60, trailing: 60"] {
        assert_eq!(sides(widths), whole, "{widths}");
    }
}

#[test]
fn box_with_other_surfaces_and_transparent_shadow_renders_cleanly() {
    let _guard = media::tests::exclusive();
    for view in [
        r#"TextField("", text: $text)"#,
        r#"SearchField("", text: $text)"#,
        r#"Segments(titles: ["A", "B"], selected: 0)"#,
        r#"Path("M0 0H20V20Z")"#,
        "Rect().glass()",
        r#"Rect().mask("circle")"#,
        r##"Rect().alphaMorphology(radius: 2, color: "#0000ff")"##,
    ] {
        let shot = box_shot(view, ".shadow(3)");
        assert_eq!(shot.dimensions(), (280, 180), "{view}");
    }
    let segments = r#"Segments(titles: ["A", "B"], selected: 0).border(.accent, 3)"#;
    assert_eq!(
        box_shot(segments, r##".shadow(color: "#00000000")"##),
        box_shot(segments, "")
    );
}

#[test]
fn box_state_color_is_drawn_only_in_its_state() {
    let _guard = media::tests::exclusive();
    let hover = r##".hoverColor("#ff0000")"##;
    let press = r##".pressColor("#ff0000").onTap { }"##;
    for (content, fill, style) in [
        ("VStack { }", "", ""),
        ("VStack { }", ".background(.card)", ".border(.accent, 2)"),
        ("VStack { }", ".background(.card)", ".shadow(4)"),
        (r#"Text("Loom")"#, "", ".opacity(0.5)"),
    ] {
        let view = format!("{content}{fill}");
        let plain = box_shot(&view, style);
        let red = box_shot(&format!(r##"{content}.background("#ff0000")"##), style);
        assert_ne!(plain, red, "{content} {style}");

        let mut h = ShotPage::open(&box_src(&view, &format!("{style}{hover}")), [140., 90.], 2., Some(DAY_BG));
        assert_eq!(h.shot_at(0.), plain, "{style} hover rest");
        h.hover(0.1, 70., 45.);
        assert_eq!(h.shot_at(0.1), red, "{style} hover over");
        h.hover(0.2, 2., 2.);
        assert_eq!(h.shot_at(0.2), plain, "{style} hover away");
        h.mouse_down(0.3, 2., 2.);
        assert_eq!(h.shot_at(0.3), plain, "{style} hover click outside");

        let mut p = ShotPage::open(&box_src(&view, &format!("{style}{press}")), [140., 90.], 2., Some(DAY_BG));
        assert_eq!(p.shot_at(0.), plain, "{style} press rest");
        p.mouse_down(0.1, 70., 45.);
        assert_eq!(p.shot_at(0.1), red, "{style} press down");
    }
}

#[test]
fn box_in_motion_is_drawn_with_values_of_the_moment() {
    let _guard = media::tests::exclusive();
    let glow = |style: &str| {
        box_shot("VStack { }.background(.card)", &format!(".shadow(color: .red, radius: 4, path: false{style}"))
    };
    assert_eq!(
        glow(r#").keyframes(shadowOpacity: [0, 1], duration: 1, curve: "linear").scrub(by: 0.5)"#),
        glow(", opacity: 0.5)")
    );
    let positions: HashSet<Vec<u8>> = [")", ", x: 6)", ", y: 9)"]
        .into_iter()
        .map(|s| glow(s).as_raw().clone())
        .collect();
    assert_eq!(positions.len(), 3);

    for border in [
        ".border(.red, wide ? 8 : 2, dash: [5, 3])",
        ".border(wide ? .red : .blue, 4, dash: [5, 3])",
    ] {
        let source = format!(
            r#"state wide = false
ZStack {{ VStack {{ }}.frame(width: 80, height: 50){border}.animation(.linear(duration: 2)) }}.fillWidth().fillHeight().onTap {{ wide = true }}.id("box")"#
        );
        let mut p = ShotPage::open(&source, [140., 90.], 2., Some(DAY_BG));
        let start = p.shot_at(0.);
        p.click(0., 70., 45.);
        let mid = p.shot_at(1.);
        let end = p.shot_at(3.);
        let unique: HashSet<Vec<u8>> = [start, mid, end].into_iter().map(|img| img.as_raw().clone()).collect();
        assert_eq!(unique.len(), 3, "{border}");
    }
}

#[test]
fn box_gradient_follows_its_size() {
    let _guard = media::tests::exclusive();
    let source = r#"ZStack { VStack { }.fillWidth().fillHeight().gradient(colors: ["accent", "card"], angle: 30).id("box") }.fillWidth().fillHeight()"#;
    let mut resized = ShotPage::open(source, [140., 90.], 2., Some(DAY_BG));
    resized.surface.viewport = Size { width: 70., height: 60. };
    let _ = resized.shot_at(0.);
    resized.surface.viewport = Size { width: 140., height: 90. };
    let shown = resized.shot_at(0.1);
    let fresh = ShotPage::open(source, [140., 90.], 2., Some(DAY_BG)).shot_at(0.);
    assert_eq!(shown, fresh);
}

#[test]
fn box_follows_its_style_and_the_theme() {
    let _guard = media::tests::exclusive();
    for line in ["edge, dash: [4, 2]", "top: edge, leading: edge"] {
        let source = format!(
            r#"state tone = "accent"
state edge = 2
ZStack {{
    VStack {{ }}.frame(width: 60, height: 40).cornerRadius(8).id("box")
        .gradient(colors: [tone, "card"], angle: 30).shadow(color: tone, radius: edge * 2, opacity: 0.6).border(tone, {line})
}}.fillWidth().fillHeight()"#
        );
        let before = ShotPage::open(&source, [140., 90.], 2., Some(DAY_BG)).shot_at(0.);

        for (slot, val, dark) in [
            (Some(("tone", StateInput::Text("red"))), false),
            (Some(("edge", StateInput::Int(5))), false),
            (None, true),
        ]
        .into_iter()
        .map(|(s, d)| (s.map(|(k, _)| k), s.map(|(_, v)| v), d))
        {
            let mut shown = ShotPage::open(&source, [140., 90.], 2., Some(DAY_BG));
            let _ = shown.shot_at(0.);
            let mut fresh = ShotPage::open_with(&source, [140., 90.], 2., Some(DAY_BG), dark);
            if let (Some(k), Some(v)) = (slot, val) {
                shown.set_at(0.1, k, v);
                fresh.set_at(0.1, k, v);
            }
            if dark {
                shown.surface.dark = true;
            }
            let after = shown.shot_at(0.1);
            assert_eq!(after, fresh.shot_at(0.1), "{line} {slot:?} {dark}");
            assert_ne!(after, before, "{line} {slot:?} {dark}");
        }
    }
}

#[test]
fn canvas_edge_is_rounded_to_the_pixel_that_gpui_draws() {
    let _guard = media::tests::exclusive();
    let steps: Vec<i32> = (-12_i32..=12).filter(|s| s.abs() != 8).collect();
    for scale in [1.0_f64, 1.5, 2.0] {
        let areas: Vec<[f64; 4]> = steps
            .iter()
            .enumerate()
            .map(|(row, &step)| {
                [
                    (8.5 + f64::from(step) / 2048.) / scale,
                    (row * 2) as f64,
                    (20.5 + f64::from(step) / 2048.) / scale,
                    (row * 2 + 2) as f64,
                ]
            })
            .collect();
        thread_local! {
            static AREAS: std::cell::RefCell<Vec<[f64; 4]>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        AREAS.set(areas.clone());
        extern "C" fn draw(_: f32, _: f32, _: f32, _: f64) {
            stage::loom_quad(0., 0., 40., 60., 0., 0., 0., 0., 0x0000_00ff, 0., 0);
            AREAS.with_borrow(|areas| {
                for &[left, top, right, _] in areas {
                    stage::loom_quad(
                        left as f32,
                        top as f32,
                        (right - left) as f32,
                        2.,
                        0.,
                        0.,
                        0.,
                        0.,
                        0xffff_ffff,
                        0.,
                        0,
                    );
                }
            });
        }
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        extern "C" fn step(_: u32) -> f64 {
            -1.
        }
        let seq = SHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let file = std::env::temp_dir().join(format!("loom-edge-{}-{seq}.png", std::process::id()));
        let path = CString::new(file.to_str().unwrap()).unwrap();
        window::install_hooks(draw, mouse, scroll, key);
        assert!(window::loom_host_capture(
            path.as_c_str().into(),
            40.,
            60.,
            scale as f32,
            draw,
            step,
        ));
        let bytes = std::fs::read(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let width = (40. * scale) as u32;
        for (&[left, top, right, _], &step_n) in areas.iter().zip(&steps) {
            let row = ((top + 1.) * scale) as u32;
            let white: Vec<i32> = (0..width)
                .filter(|&x| img.get_pixel(x, row).0[0] == 255)
                .map(|x| x as i32)
                .collect();
            let got = [white.first().copied(), white.last().map(|&x| x + 1)];
            let expected = [
                Some(stage::snapped(px(left as f32), scale as f32) as i32),
                Some(stage::snapped(px(right as f32), scale as f32) as i32),
            ];
            assert_eq!(got, expected, "{step_n} of 2048 beside middle, scale {scale}");
        }
    }
}

#[test]
fn destination_out_shape_cuts_underneath_also_inside_conditions() {
    let _guard = media::tests::exclusive();
    let tail_body = r##"Path("M0 0Q0 8.5 13.5 8.5Q27 8.5 27 0Z").fill("#000000").frame(width: 27, height: 8.5).offset(x: 23, y: 23.5).pixelSnap(false)
Circle().fill("#000000").frame(width: 23, height: 21).offset(x: 32, y: 13).blend("destinationOut")"##;
    let view = |body: &str| format!("ZStack(alignment: .topLeading) {{ {body} }}.frame(width: 38, height: 32)");
    let bubble = |tail: String, shown: bool| {
        format!(
            r##"state shown = {shown}
ZStack(alignment: .topLeading) {{
    Rect().frame(width: 32, height: 32).background("#000000").cornerRadius(16)
    {tail}
}}.frame(width: 38, height: 32)"##
        )
    };
    let alpha_of = |src: &str| -> Vec<Vec<u8>> {
        let mut surface = PageSurface {
            viewport: Size { width: 38., height: 32. },
            ..PageSurface::default()
        };
        surface.grid.backing = 1.;
        let mut host = DesktopMeasurer::new(1.);
        let mut page = Page::open_owned(&compiled(src), Trust::App, &[], &[], surface, &mut host).unwrap();
        page.step(&[], &[], surface, &mut host).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut native = NativePage::default();
        let prepared = native.shot_scene(&snapshot).unwrap();
        let runtime = prepared.frame();
        let bounds = loom_render::Frame { x: 0., y: 0., width: 38., height: 32. };
        struct NoPictures;
        impl loom_render::software::PictureSource for NoPictures {
            fn pixels(
                &self,
                _: u32,
                _: &mut dyn FnMut(loom_render::software::Bitmap<'_>) -> Result<(), loom_render::software::PaintError>,
            ) -> Result<(), loom_render::software::PaintError> {
                Ok(())
            }
        }
        let screen = loom_render::list::Surface { width: 38., height: 32., scale: 1., effects: true };
        let image = if let Some(scene) = snapshot.display.drawing() {
            let drawing = loom_render::scene_drawing::SceneDrawing::new(
                scene,
                bounds,
                runtime.resources,
                snapshot.display,
            )
            .unwrap();
            loom_render::software::paint_with_pictures(
                screen,
                drawing.list(),
                drawing.frame(runtime),
                None,
                &NoPictures,
            )
            .unwrap()
        } else {
            let count = runtime.display.layers.len() as u32;
            let commands = [loom_render::list::Command::Layers(loom_render::TableRange { start: 0, count })];
            let list = loom_render::list::DisplayList {
                commands: if count == 0 { &[] } else { &commands },
                ..Default::default()
            };
            loom_render::software::paint_with_pictures(screen, list, runtime, None, &NoPictures).unwrap()
        };
        let pixels = image.bgra();
        (0..32)
            .map(|y| (0..38).map(|x| pixels[(y * 38 + x) * 4 + 3]).collect())
            .collect()
    };

    let plain = alpha_of(&bubble(view(tail_body), true));
    assert_eq!(plain[27][37], 0);
    assert_eq!(plain[30][33], 255);
    assert!(plain[30][34] > 150);
    assert_eq!(plain[16][16], 255);

    let nested = [
        bubble(format!("if shown {{ {} }}", view(tail_body)), true),
        bubble(view(&format!("if shown {{ {tail_body} }}")), true),
        bubble(view(&format!("if !shown {{ Rect() }} else {{ if shown {{ {tail_body} }} }}")), true),
        bubble(view(&format!("for i in [0] key i {{ {tail_body} }}")), true),
    ];
    for (idx, body) in nested.iter().enumerate() {
        assert_eq!(alpha_of(body), plain, "{idx}");
    }

    let hidden = alpha_of(&bubble(view(&format!("if shown {{ {tail_body} }}")), false));
    assert_eq!(hidden[30][33], 0);
    assert_eq!(hidden[30][34], 0);
    assert_eq!(hidden[16][16], 255);
}

#[test]
fn tooltip_in_embedded_screen_is_placed_in_the_window_with_dark_theme() {
    let _guard = media::tests::exclusive();
    let child_src = r#"Rect().fillWidth().fillHeight().tooltip("Inside")"#;
    let mut child = ShotPage::open_with(child_src, [200., 160.], 1., Some(DAY_BG), true);
    let _ = child.shot_at(0.);
    child.hover(0., 30., 20.);
    let _ = child.shot_at(1.1);
    let tip = child.page.tooltip().unwrap();
    assert_eq!(tip.text, "Inside");
    assert_eq!(tip.at, Point { x: 30., y: 20. });

    let img = child.shot_at(1.2);
    assert!(img.get_pixel(33, 44).0[0] < 64, "{:?}", img.get_pixel(33, 44));

    child.input_at(1.3, &[Touch::Leave, Touch::LeaveLook]);
    let _ = child.shot_at(1.3);
    assert!(child.page.tooltip().is_none());
}
