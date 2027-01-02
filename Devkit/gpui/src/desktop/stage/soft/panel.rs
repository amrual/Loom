use super::super::{Stage, rect, stage};
use super::{Capture, Group, Layers, boundless, finite};
use gpui::{Bounds, Pixels};
use loom_render::pixels::Area;
use safer_ffi::prelude::*;
use std::collections::HashMap;

const MAX_SIDE: f32 = 16_384.;
const MAX_PAGE_BYTES: usize = 32 << 20;
const SPARE_LETTERS: usize = 1 << 16;
const FAILED: u32 = 0;
const UNCHANGED: u32 = 1;
const DRAWN: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Crop {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Crop {
    pub(super) fn from_xywh(x: i32, y: i32, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        x.checked_add(i32::try_from(width).ok()?)?;
        y.checked_add(i32::try_from(height).ok()?)?;
        Some(Self { x, y, width, height })
    }

    fn area(self) -> Area {
        Area {
            columns: i64::from(self.x)..i64::from(self.x) + i64::from(self.width),
            rows: i64::from(self.y)..i64::from(self.y) + i64::from(self.height),
        }
    }
}

struct Panel {
    crop: Option<Crop>,
    key: Vec<u32>,
    size: [u32; 2],
    pixels: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Panels(HashMap<u32, Panel>);

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomPanel {
    pub state: u32,
    pub width: u32,
    pub height: u32,
}

#[ffi_export]
pub fn loom_panel_begin(width: f32, height: f32) {
    stage(|s| {
        if s.scale == 0. {
            s.scale = 1.;
        }
        let outer = std::mem::replace(&mut s.clips, vec![rect(0., 0., width, height)]);
        s.layers.open.push(Capture { start: s.frame.items.len(), outer: Some(outer) });
        s.layers.panel_crops.push(None);
    });
}

#[ffi_export]
pub fn loom_panel_crop(left: i32, top: i32, width: u32, height: u32) {
    stage(|s| {
        if let Some(crop) = s.layers.panel_crops.last_mut() {
            *crop = Crop::from_xywh(left, top, width, height);
        }
    });
}

fn draw(
    s: &mut Stage,
    start: usize,
    id: u32,
    region: Bounds<Pixels>,
    resolution: f32,
    crop: Option<Crop>,
    previous: Option<(&[u32], [u32; 2])>,
) -> Option<LoomPanel> {
    let longest = f32::from(region.size.width.max(region.size.height)) * resolution;
    if region.is_empty() || !(longest > 0. && longest <= MAX_SIDE) {
        return None;
    }
    let mut group = Group::collect(&boundless(), &s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn, true, SPARE_LETTERS)?;
    group.bounds = region;
    let mut key = Vec::new();
    group.write_key(&mut key, resolution, 0., &s.layers.drawn);
    let previous = previous.or_else(|| {
        let known = s.layers.panels.0.get(&id)?;
        (known.crop == crop).then_some((known.key.as_slice(), known.size))
    });
    if let Some((_, [width, height])) = previous.filter(|(old, _)| *old == key) {
        return Some(LoomPanel {
            state: UNCHANGED,
            width,
            height,
        });
    }
    let map = if let Some(rect) = crop && let Some((_, page)) = s.layers.region_page.as_ref().filter(|(drawing, _)| *drawing == key) {
        page.clone_rect(&rect.area())?
    } else {
        s.layers.region_page = None;
        let page = group.draw(resolution, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, true)?;
        if let Some(rect) = crop {
            let part = page.clone_rect(&rect.area())?;
            if page.bytes().len() <= MAX_PAGE_BYTES {
                s.layers.region_page = Some((key.clone(), page));
            }
            part
        } else {
            page
        }
    };
    let size = [map.width() as u32, map.height() as u32];
    s.layers.panels.0.insert(id, Panel { crop, key, size, pixels: map.into_bytes() });
    Some(LoomPanel { state: DRAWN, width: size[0], height: size[1] })
}

#[ffi_export]
pub fn loom_panel_end(id: u32, resolution: f32) -> LoomPanel {
    finish(id, resolution, None)
}

fn finish(id: u32, resolution: f32, previous: Option<(&[u32], [u32; 2])>) -> LoomPanel {
    stage(|s| {
        let failed = LoomPanel { state: FAILED, width: 0, height: 0 };
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return failed;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return failed };
        let crop = s.layers.panel_crops.pop().flatten();
        let region = std::mem::replace(&mut s.clips, outer).first().copied().unwrap_or_default();
        let drawn = draw(s, start, id, region, finite(resolution), crop, previous).unwrap_or_else(|| {
            s.layers.panels.0.remove(&id);
            failed
        });
        s.drop_items(start);
        drawn
    })
}

pub(in crate::desktop::stage) fn finish_image(
    resolution: f32,
    previous: Option<(&[u32], [u32; 2])>,
) -> Option<(PanelPicture, Vec<u32>)> {
    let result = finish(0, resolution, previous);
    if result.state == UNCHANGED {
        return Some((PanelPicture::Unchanged, Vec::new()));
    }
    let panel = stage(|s| s.layers.panels.0.remove(&0))?;
    #[cfg(feature = "capture")]
    PANEL_DRAWS.set(PANEL_DRAWS.get().wrapping_add(1));
    let [w, h] = panel.size;
    Some((
        PanelPicture::Drawn(w as usize, h as usize, panel.pixels),
        panel.key,
    ))
}

#[cfg(test)]
pub(in crate::desktop::stage) fn finish_texture(
    resolution: f32,
) -> Option<(usize, usize, Vec<u8>)> {
    match finish_image(resolution, None)?.0 {
        PanelPicture::Drawn(w, h, pixels) => Some((w, h, pixels)),
        PanelPicture::Unchanged => None,
    }
}

#[cfg(feature = "capture")]
thread_local! {
    static PANEL_DRAWS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[ffi_export]
pub fn loom_panel_draws() -> u64 {
    #[cfg(feature = "capture")]
    { PANEL_DRAWS.get() }
    #[cfg(not(feature = "capture"))]
    { 0 }
}

#[derive(Default)]
pub(in crate::desktop::stage) struct KeptPanel(Layers);

pub(in crate::desktop::stage) enum PanelPicture {
    Unchanged,
    Drawn(usize, usize, Vec<u8>),
}

impl KeptPanel {
    pub(in crate::desktop::stage) fn begin(&mut self, width: f32, height: f32) {
        stage(|s| {
            std::mem::swap(&mut s.layers, &mut self.0);
            s.layers.begin();
        });
        loom_panel_begin(width, height);
    }

    pub(in crate::desktop::stage) fn finish(&mut self, resolution: f32) -> Option<PanelPicture> {
        let result = loom_panel_end(0, resolution);
        stage(|s| {
            s.layers.sweep(drop);
            std::mem::swap(&mut s.layers, &mut self.0);
        });
        let panel = self.0.panels.0.get_mut(&0)?;
        let pixels = std::mem::take(&mut panel.pixels);
        Some(if result.state == DRAWN {
            PanelPicture::Drawn(panel.size[0] as usize, panel.size[1] as usize, pixels)
        } else {
            PanelPicture::Unchanged
        })
    }
}

#[ffi_export]
pub fn loom_panel_read(id: u32, mut rgba: c_slice::Mut<'_, u8>) -> bool {
    stage(|s| {
        let Some(panel) = s.layers.panels.0.get_mut(&id) else { return false };
        let pixels = std::mem::take(&mut panel.pixels);
        let fits = !pixels.is_empty() && pixels.len() == rgba.len();
        if fits {
            rgba.copy_from_slice(&pixels);
        }
        fits
    })
}

#[ffi_export]
pub fn loom_panel_close(id: u32) {
    stage(|s| s.layers.panels.0.remove(&id));
}

#[cfg(test)]
mod tests {
    use super::super::super::{STAGE, begin, end, expect_single_frame, layer::{loom_fade_begin, loom_fade_end}, loom_blend, loom_clip_pop, loom_clip_push, loom_group_begin, loom_group_end, loom_path_begin, loom_path_close, loom_path_fill, loom_path_line, loom_path_move, loom_quad, reset, soft::{loom_blur_begin, loom_blur_end, loom_turn_begin, loom_turn_end}};
    use super::*;
    use crate::desktop::{glass::set_window_effects, media::tests::exclusive};

    fn square(x: f32, y: f32, color: u32) {
        loom_quad(x, y, 10., 10., 0., 0., 0., 0., color, 0., 0);
    }

    fn panel(id: u32, resolution: f32, draw: impl FnOnce()) -> LoomPanel {
        loom_panel_begin(20., 10.);
        draw();
        loom_panel_end(id, resolution)
    }

    fn pixels(id: u32, panel: LoomPanel) -> Option<Vec<[u8; 4]>> {
        let mut bytes = vec![0; (panel.width * panel.height * 4) as usize];
        loom_panel_read(id, bytes.as_mut_slice().into()).then(|| bytes.as_chunks::<4>().0.to_vec())
    }

    #[test]
    fn a_panel_is_drawn_only_when_its_content_changes_and_leaves_the_frame_as_it_was() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 400., 400.), 1.);
        square(300., 300., 0xff0000ff);
        let first = panel(1, 2., || square(0., 0., 0x0000ffff));
        assert_eq!(first, LoomPanel { state: DRAWN, width: 40, height: 20 });
        let drawn = pixels(1, first).unwrap();
        assert_eq!([drawn[0], drawn[19], drawn[20], drawn[799]], [[0, 0, 255, 255], [0, 0, 255, 255], [0; 4], [0; 4]]);
        assert_eq!(pixels(1, first), None);
        assert_eq!(panel(1, 2., || square(0., 0., 0x0000ffff)).state, UNCHANGED);
        assert_eq!(panel(2, 2., || square(0., 0., 0x0000ffff)).state, DRAWN);
        assert_eq!(panel(1, 2., || square(1., 0., 0x0000ffff)).state, DRAWN);
        assert_eq!(panel(1, 1., || square(1., 0., 0x0000ffff)), LoomPanel { state: DRAWN, width: 20, height: 10 });
        STAGE.with_borrow(|s| assert_eq!((s.frame.items.len(), s.clips.len(), s.layers.open.len(), s.layers.drawn.len()), (1, 1, 0, 0)));
        loom_panel_close(1);
        assert_eq!(panel(1, 1., || square(1., 0., 0x0000ffff)).state, DRAWN);
        reset();
    }

    #[test]
    fn a_kept_panel_with_a_soft_part_is_drawn_once_until_it_changes() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 400., 400.), 1.);
        let mut kept = KeptPanel::default();
        let mut drawn = |x: f32| {
            kept.begin(20., 10.);
            loom_blur_begin();
            square(x, 0., 0x0000ffff);
            assert!(loom_blur_end(2.));
            match kept.finish(2.).unwrap() {
                PanelPicture::Drawn(width, height, pixels) => Some((width, height, pixels)),
                PanelPicture::Unchanged => None,
            }
        };
        let first = drawn(0.).unwrap();
        assert_eq!((first.0, first.1), (40, 20));
        assert!([drawn(0.), drawn(0.)].iter().all(Option::is_none));
        assert!(drawn(5.).is_some_and(|moved| moved != first));
        assert!(drawn(5.).is_none());
        assert!(drawn(0.) == Some(first));
        STAGE.with_borrow(|s| assert!(s.layers.held.is_empty() && s.layers.panels.0.is_empty()));
        reset();
    }

    #[test]
    fn crop_rejects_empty_or_overflowing_rects() {
        assert_eq!(Crop::from_xywh(0, 0, 0, 0), None);
        assert_eq!(Crop::from_xywh(0, 0, 1, 0), None);
        assert_eq!(Crop::from_xywh(0, 0, 0, 1), None);
        assert_eq!(Crop::from_xywh(0, 0, u32::MAX, 1), None);
        assert_eq!(Crop::from_xywh(i32::MAX, 0, 1, 1), None);
        assert_eq!(Crop::from_xywh(0, i32::MAX, 1, 1), None);
        assert_eq!(Crop::from_xywh(4, 8, 86, 29), Some(Crop { x: 4, y: 8, width: 86, height: 29 }));
    }

    #[test]
    fn a_crop_keeps_the_pixel_coverage_of_a_curve_crossing_its_edge() {
        let _guard = exclusive();
        reset();
        let draw = || loom_quad(25., 21., 90., 50., 16., 16., 16., 16., 0xff440080, 0., 0);
        for scale in [1., 1.25, 1.5, 2.] {
            loom_panel_begin(181., 113.);
            draw();
            let full = loom_panel_end(1, scale);
            let page = pixels(1, full).unwrap();
            for left in [0, 4] {
                loom_panel_begin(181., 113.);
                loom_panel_crop(left, 0, 86, 29);
                draw();
                let cut = loom_panel_end(1, scale);
                let part = pixels(1, cut).unwrap();
                assert_eq!([cut.width, cut.height], [86, 29]);
                for (whole, row) in page.chunks(full.width as usize).zip(part.chunks(86)) {
                    assert_eq!(row, &whole[left as usize..][..86]);
                }
            }
        }
        reset();
    }

    #[test]
    fn regions_between_frames_follow_a_row_that_hides() {
        let _guard = exclusive();
        reset();
        let capture = |id, left, visible| {
            let made = panel(id, 1., || {
                loom_panel_crop(left, 0, 5, 5);
                if visible {
                    square(0., 0., 0xff0000ff);
                }
            });
            pixels(id, made).unwrap()[0]
        };
        assert_eq!(capture(1, 0, true), [255, 0, 0, 255]);
        loom_panel_close(1);
        assert_eq!(capture(2, 5, true), [255, 0, 0, 255]);
        assert_eq!(capture(3, 5, false), [0; 4]);
        STAGE.with_borrow(|s| assert!(s.layers.region_page.is_some()));
        begin(rect(0., 0., 400., 400.), 1.);
        STAGE.with_borrow(|s| assert!(s.layers.region_page.is_none()));
        reset();
    }

    #[test]
    fn a_panel_between_frames_draws_its_own_path() {
        let _guard = exclusive();
        reset();
        set_window_effects(false);
        let draw = |x: f32| {
            square(x, 0., 0xffffffff);
            loom_path_begin();
            loom_path_move(x + 2., 2.);
            loom_path_line(x + 8., 2.);
            loom_path_line(x + 8., 8.);
            loom_path_line(x + 2., 8.);
            loom_path_close();
            loom_path_fill(0x000000ff, false);
        };
        begin(rect(0., 0., 400., 400.), 1.);
        expect_single_frame();
        draw(300.);
        let _scene = end();
        let drawn = pixels(1, panel(1, 1., || draw(0.))).unwrap();
        assert_eq!([drawn[0], drawn[105]], [[255; 4], [0, 0, 0, 255]]);
        reset();
    }

    #[test]
    fn a_panel_drawn_before_the_first_frame_keeps_its_mirrored_part() {
        let _guard = exclusive();
        reset();
        let drawn = panel(1, 1., || {
            assert!(loom_turn_begin());
            loom_clip_push(0., 0., 5., 10.);
            square(0., 0., 0xff0000ff);
            loom_clip_pop();
            assert!(loom_turn_end(-1., 0., 0., 1., 20., 0., 1.));
        });
        let drawn = pixels(1, drawn).unwrap();
        assert_eq!([drawn[2], drawn[12], drawn[17]], [[0; 4], [0; 4], [255, 0, 0, 255]]);
        reset();
    }

    #[test]
    fn a_panel_draws_more_letters_than_a_layer_holds() {
        use super::super::super::{loom_text_paint, text};
        let _guard = exclusive();
        reset();
        text::reset();
        text::tests::install_bundled();
        text::loom_text_begin();
        text::loom_text_span(c"a".into(), c"IBM Plex Sans".into(), 13., 400., 0, 0x000000ff, 0., 0.);
        text::loom_text_line(0, u32::MAX, false, 0, 0);
        let letter = text::loom_text_end();
        for (id, letters) in [(1, 4096), (2, 4097)] {
            let made = panel(id, 1., || (0..letters).for_each(|_| loom_text_paint(letter, 0, 2., 8., 1., 1., false, 0)));
            assert_eq!(made.state, DRAWN, "{letters} letters");
            assert!(pixels(id, made).unwrap().iter().any(|pixel| pixel[3] > 0));
        }
        reset();
    }

    #[test]
    fn an_empty_panel_is_clear_and_an_impossible_one_fails() {
        let _guard = exclusive();
        reset();
        let empty = panel(1, 1., || {});
        assert!(pixels(1, empty).unwrap().iter().all(|pixel| *pixel == [0; 4]));
        for resolution in [0., -1., f32::NAN, f32::INFINITY, 1e6] {
            assert_eq!(panel(1, resolution, || {}).state, FAILED);
        }
        assert_eq!(loom_panel_end(1, 1.).state, FAILED);
        reset();
    }

    #[test]
    fn a_shape_cut_out_of_a_path_leaves_the_rest_of_the_path_in_any_window() {
        let _guard = exclusive();
        for effects in [true, false] {
            for scale in [None, Some(1.), Some(1.5)] {
                reset();
                if let Some(scale) = scale {
                    begin(rect(0., 0., 400., 400.), scale);
                }
                set_window_effects(effects);
                let drawn = panel(1, 1., || {
                    square(0., 0., 0xff0000ff);
                    assert!(loom_group_begin(0., 0., 20., 10., true));
                    loom_path_begin();
                    loom_path_move(5., 0.);
                    loom_path_line(20., 0.);
                    loom_path_line(20., 10.);
                    loom_path_line(5., 10.);
                    loom_path_close();
                    loom_path_fill(0x000000ff, false);
                    assert!(loom_group_begin(15., 0., 5., 10., true));
                    square(15., 0., 0x000000ff);
                    assert!(loom_group_end(2, 1.));
                    assert!(loom_group_end(1, 1.));
                    assert!(loom_fade_begin());
                    square(18., 0., 0xff0000ff);
                    square(18., 0., 0x0000ffff);
                    assert!(loom_fade_end(0.5));
                });
                let drawn = pixels(1, drawn).unwrap();
                assert_eq!([drawn[2], drawn[12], drawn[16], drawn[19]], [[255, 0, 0, 255], [0, 0, 0, 255], [0; 4], [0, 0, 128, 128]], "{effects} {scale:?}");
            }
        }
        reset();
    }

    #[test]
    fn a_blend_mode_over_nothing_keeps_its_color_and_a_faded_view_fades() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 400., 400.), 1.);
        let drawn = panel(1, 1., || {
            loom_blend(1, false);
            square(0., 0., 0xff0000ff);
            loom_blend(0, false);
            assert!(loom_fade_begin());
            square(10., 0., 0xff0000ff);
            square(10., 0., 0x0000ffff);
            assert!(loom_fade_end(0.5));
        });
        let drawn = pixels(1, drawn).unwrap();
        assert_eq!([drawn[5], drawn[15]], [[255, 0, 0, 255], [0, 0, 128, 128]]);
        reset();
    }

    #[cfg(feature = "capture")]
    fn picture_page(source: &str, config: &[u8]) -> u64 {
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let opened = loom_bridge::loom_page_open(document.as_ptr(), document.len(), 2, config.as_ptr(), config.len());
        assert_eq!(opened.state, 0);
        opened.id
    }

    #[cfg(feature = "capture")]
    fn page_pixels(source: &str, side: f32) -> Vec<[u8; 4]> {
        use crate::desktop::window::{loom_host_page_element_picture, tests::page_config};
        let page = picture_page(source, &page_config(1., 0, &[]));
        loom_panel_begin(side, side);
        assert!(loom_host_page_element_picture(page, 0, side, side, 1., 0., 0., false));
        let drawn = pixels(1, loom_panel_end(1, 1.)).unwrap();
        loom_panel_close(1);
        assert!(loom_bridge::loom_bridge_free(page));
        drawn
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_ring_inside_fifteen_masks_keeps_its_hole() {
        let _guard = exclusive();
        reset();
        let shot = |path: &str, depth| {
            let mut view = format!(
                r#"ZStack {{ Rect().fill("red") Rect().fill("blue").frame(width: 30, height: 80) }}.frame(width: 80, height: 80).mask(path: {path})"#
            );
            for _ in 0..depth {
                view = format!(r#"ZStack {{ {view} }}.frame(width: 80, height: 80).mask(path: "M0 0 H80 V80 H0 Z")"#);
            }
            page_pixels(&format!("ZStack {{ {view} }}.frame(width: 100, height: 100)"), 100.)
        };
        let outline = r#""M10 40 H70", outline: [20, 8], fillRule: "evenOdd""#;
        let bands = r#""M10 30 H70 V36 H10 Z M10 44 H70 V50 H10 Z""#;
        let nested = shot(outline, 15);
        assert_eq!(nested, shot(bands, 15));
        assert_eq!(nested, shot(outline, 0));
        assert!(nested.iter().any(|pixel| pixel[3] > 0));
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_hosted_dust_picture_keeps_the_word_and_omits_protected_ink() {
        use crate::desktop::{stage::runtime_render::{DesktopPages, Placing}, window::tests::page_config};
        use loom_render::{list::Surface, word_dust::HostedWord};
        let _guard = exclusive();
        reset();
        let source = r##"ZStack(alignment: .topLeading) {
            Media("dust").frame(width: 200, height: 100).id("word")
            Rect().fill("#00ff00").frame(width: 20, height: 10).preventsCapture()
        }.frame(width: 200, height: 100)"##;
        let isolated = r#"ZStack { Media("dust").frame(width: 200, height: 100).id("word") }.frame(width: 200, height: 100)"#;
        for (document, whole) in [(source, true), (isolated, false)] {
            let page = picture_page(document, &page_config(1., 0, &[]));
            let tick = [b"LPI0".as_slice(), &11_f64.to_le_bytes()].concat();
            assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
            let mut pages = DesktopPages::default();
            pages.frame();
            pages.begin_at(11.);
            let word = HostedWord { rect: [60., 40., 80., 20.], births: 100., stream: 1, from: 0., until: 1. };
            assert!(pages.dust("dust", [200., 100.], 0xff0000ff, 0.75, true, word));
            let surface = Surface { width: 200., height: 100., scale: 1., effects: false };
            pages.draw(page, surface).unwrap();
            pages.take().unwrap();
            let element = if whole { 0 } else {
                loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "word").unwrap()).0).unwrap()
            };
            let placing = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: true, background: 0 };
            loom_panel_begin(200., 100.);
            assert!(pages.public_picture(page, element, surface, placing, !whole).unwrap());
            let drawn = pixels(1, loom_panel_end(1, 1.)).unwrap();
            assert!(drawn.iter().all(|p| p[1] == 0));
            assert!(drawn.iter().any(|p| p[0] > 0));
            loom_panel_close(1);
            assert!(loom_bridge::loom_bridge_free(page));
        }
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_copy_blend_keeps_its_stroke_at_the_panel_resolution() {
        use crate::desktop::window::{loom_host_page_element_picture, tests::page_config};
        let _guard = exclusive();
        reset();
        let source = r##"ZStack(alignment: .topLeading) {
            for i in [1] { Path("M0 5L40 5").contentMode("original").border("#ff0000", width: 4).frame(width: 40, height: 20).blend("copy") }
        }.frame(width: 40, height: 20)"##;
        let page = picture_page(source, &page_config(1., 0, &[]));
        for scale in [1, 100] {
            loom_panel_begin(40., 20.);
            assert!(loom_host_page_element_picture(page, 0, 40., 20., (scale as f32).min(64.), 0., 0., false));
            let panel = loom_panel_end(1, scale as f32);
            assert_eq!([panel.width, panel.height], [40 * scale, 20 * scale]);
            let drawn = pixels(1, panel).unwrap();
            let at = |y: u32| drawn[((y * panel.width + 20) * scale) as usize];
            assert_eq!(at(5), [255, 0, 0, 255]);
            assert_eq!(at(15), [0; 4]);
        }
        assert!(loom_bridge::loom_bridge_free(page));
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_picture_before_the_first_frame_hides_spoiler_letters() {
        use super::super::super::text;
        use crate::desktop::window::{loom_host_page_element_picture, tests::text_page_config};
        let _guard = exclusive();
        reset();
        text::reset();
        text::tests::install_bundled();
        let config = text_page_config(1., 0, "M", &[(0, 200., 20., 20.), (0, 20., 20., 20.)]);
        for (id, conceal) in [(1, ""), (2, ".spoiler()")] {
            let source = format!(r##"Text {{ Span("M").color("#ff0000"){conceal} }}.frame(width: 200, height: 100)"##);
            let page = picture_page(&source, &config);
            loom_panel_begin(200., 100.);
            assert!(loom_host_page_element_picture(page, 0, 200., 100., 1., 0., 0., false));
            let drawn = pixels(id, loom_panel_end(id, 1.)).unwrap();
            assert_eq!(drawn.iter().any(|pixel| pixel[0] > pixel[1] && pixel[0] > pixel[2]), conceal.is_empty());
            assert!(loom_bridge::loom_bridge_free(page));
        }
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_public_element_flies_without_its_protected_neighbors() {
        use crate::desktop::window::{loom_host_page_begin, loom_host_page_element_picture, loom_host_page_place, loom_host_stage_frame, tests::page_config};
        thread_local! { static PAGE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
        extern "C" fn place(width: f32, height: f32, scale: f32, _: f64) {
            loom_host_page_begin();
            loom_host_page_place(PAGE.get(), width, height, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
        }
        let _guard = exclusive();
        reset();
        let source = r##"ZStack(alignment: .topLeading) {
            Rect().fill("#ffff00").frame(width: 20, height: 10)
            Rect().fill("#00ff00").frame(width: 10, height: 10)
            Rect().fill("#ff0000").frame(width: 10, height: 10).preventsCapture()
            CodeField(count: 4).secretField("pin").background("#0000ff").frame(width: 10, height: 10).offset(x: 10)
            Media("private").frame(width: 20, height: 10).preventsCapture()
            ZStack { Rect().fill("#00ff00").frame(width: 10, height: 10).blur(3) }.frame(width: 10, height: 10)
            ZStack { Rect().fill("#ff0000").frame(width: 10, height: 10).preventsCapture().blur(3) }.frame(width: 10, height: 10)
        }.frame(width: 200, height: 100)"##;
        let page = picture_page(source, &page_config(1., 0, &[]));
        PAGE.set(page);
        let tick = [b"LPI0".as_slice(), &11_f64.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
        loom_host_stage_frame(200., 100., 1., 11., place);
        let [_, photo, lock, code, media, blurred, private] = loom_bridge::with_presented_page(page, |s| {
            let children: [u32; 7] = s.layout.layout.tree.children(s.layout.root()).try_into().unwrap();
            children.map(|child| s.layout.identity(child).0)
        }).unwrap();
        for isolated in [false, true] {
            let take = |id| loom_host_page_element_picture(page, id, 200., 100., 1., 0., 0., isolated);
            let drawn = panel(1, 1., || {
                for id in [lock, code, media, private] { assert!(!take(id)); }
                assert!(take(photo));
            });
            let drawn = pixels(1, drawn).unwrap();
            assert_eq!(drawn.len(), 200);
            for row in drawn.chunks_exact(20) {
                assert_eq!(row[..10], [[0, 255, 0, 255]; 10]);
                assert_eq!(row[10..], [[0; 4]; 10]);
            }
            let card = panel(1, 1., || assert!(take(blurred)));
            let card = pixels(1, card).unwrap();
            assert!(card[105][1] > 0);
            assert!(card.iter().all(|pixel| pixel[0] == 0 && pixel[2] == 0));
        }
        assert!(loom_bridge::loom_bridge_free(page));
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_picture_before_the_first_frame_redacts_private_content_without_presenting_the_page() {
        use crate::desktop::window::{loom_host_page_element_picture, tests::page_config};
        let _guard = exclusive();
        reset();
        let source = r##"ZStack(alignment: .topLeading) {
            Rect().fill("#00ff00").frame(width: 20, height: 10)
            Rect().fill("#ff0000").frame(width: 10, height: 10).preventsCapture()
            CodeField(count: 4).secretField("pin").background("#0000ff").frame(width: 10, height: 10).offset(x: 10)
        }.frame(width: 200, height: 100)"##;
        let page = picture_page(source, &page_config(1., 0, &[]));
        let state = || loom_bridge::with_page_snapshot(page, |s| (s.revision, s.seconds, s.session.revision())).unwrap();
        let before = state();
        let root = loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.root()).0).unwrap();
        assert_ne!(root, 0);
        let take = |element, isolated| loom_host_page_element_picture(page, element, 200., 100., 1., 0., 0., isolated);
        let drawn = panel(1, 1., || {
            assert!(!take(root, true));
            assert!(!take(root, false));
            assert!(take(0, false));
        });
        assert_eq!(pixels(1, drawn).unwrap(), vec![[0, 255, 0, 255]; 200]);
        assert_eq!(state(), before);
        assert!(loom_bridge::with_presented_page(page, |_| ()).is_none());
        assert!(loom_bridge::loom_bridge_free(page));
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn the_picture_of_one_element_of_a_page_comes_alone_on_clear_and_the_page_comes_whole() {
        const PAGE: &str = r##"ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { Rect().fill("#0000ff").frame(width: 2, height: 2) }.frame(width: 4, height: 2).id("art")
            Rect().fill("#0000ff").frame(width: 1, height: 1).opacity(0.5).rotation(45).offset(x: 20, y: 20).id("faint") }.frame(width: 10, height: 6).background("#ff0000").offset(x: 3, y: 2)
            ZStack { Media("body").frame(width: 4, height: 4) }.frame(width: 4, height: 4).id("host").rotation(180).offset(x: 40, y: 40) }.frame(width: 80, height: 80)"##;
        const CHILD: &str = r##"ZStack(alignment: .topLeading) { Rect().fill("#00ff00").frame(width: 2, height: 2).id("leaf") }.frame(width: 4, height: 4)"##;
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        const CLEAR: [u8; 4] = [0; 4];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const RED: [u8; 4] = [255, 0, 0, 255];
        thread_local! {
            static SHOWN: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
            static TAKEN: RefCell<Vec<Vec<[u8; 4]>>> = const { RefCell::new(Vec::new()) };
        }
        use crate::desktop::window::{install_hooks, loom_host_capture, loom_host_page_begin, loom_host_page_child, loom_host_page_element_picture, loom_host_page_place, tests::open_page};
        use crate::desktop::stage::soft::{loom_snapshot_begin, loom_snapshot_end};
        use std::cell::{Cell, RefCell};
        fn taken(size: [f32; 2], draw: impl FnOnce() -> bool) -> Vec<[u8; 4]> {
            loom_panel_begin(size[0], size[1]);
            assert!(draw());
            let panel = loom_panel_end(4184, 1.);
            let mut bytes = vec![0; (panel.width * panel.height * 4) as usize];
            assert!(loom_panel_read(4184, bytes.as_mut_slice().into()));
            loom_panel_close(4184);
            bytes.as_chunks::<4>().0.to_vec()
        }
        extern "C" fn placed(_: f32, _: f32, scale: f32, _: f64) {
            let [page, child] = SHOWN.get();
            let tick = [b"LPI0".as_slice(), &11_f64.to_le_bytes()].concat();
            assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
            assert_eq!(loom_bridge::loom_page_advance(child, tick.as_ptr(), tick.len()).state, 0);
            loom_host_page_begin();
            assert!(loom_host_page_child(c"body".into(), child, 0, false));
            assert!(loom_host_page_place(page, 80., 80., scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0).success);
            let art = loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "art").unwrap()).0).unwrap();
            assert!(!loom_host_page_element_picture(page, art, 4., 2., scale, 0., 0., true));
            let alone = taken([4., 2.], || loom_host_page_element_picture(page, art, 4., 2., scale, 0., 0., true));
            let moved = taken([6., 4.], || loom_host_page_element_picture(page, art, 4., 2., scale, 1., 1., true));
            let whole = taken([80., 80.], || loom_host_page_element_picture(page, 0, 80., 80., scale, 0., 0., false));
            let host = loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "host").unwrap()).0).unwrap();
            let shown = taken([4., 4.], || loom_host_page_element_picture(page, host, 80., 80., scale, -40., -40., false));
            let flight = taken([4., 4.], || loom_host_page_element_picture(page, host, 4., 4., scale, 0., 0., true));
            assert_eq!(shown, [CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR,
                               CLEAR, CLEAR, GREEN, GREEN, CLEAR, CLEAR, GREEN, GREEN]);
            assert_eq!(flight, [GREEN, GREEN, CLEAR, CLEAR, GREEN, GREEN, CLEAR, CLEAR,
                                CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR, CLEAR]);
            let faint = loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "faint").unwrap()).0).unwrap();
            assert_eq!(taken([1., 1.], || loom_host_page_element_picture(page, faint, 1., 1., scale, 0., 0., true)), [[0, 0, 128, 128]]);
            let leaf = loom_bridge::with_page_snapshot(child, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "leaf").unwrap()).0).unwrap();
            let inner = taken([3., 3.], || loom_host_page_element_picture(child, leaf, 2., 2., scale, 1., 1., true));
            let image = crate::desktop::media::loom_image_create();
            loom_snapshot_begin();
            assert!(loom_host_page_element_picture(child, leaf, 2., 2., scale, 0., 0., true));
            assert!(loom_snapshot_end(image, 0., 0., 2., 2.));
            let mut bgra = vec![0; 16];
            assert!(crate::desktop::media::loom_image_read(image, bgra.as_mut_slice().into()));
            let held = bgra.as_chunks::<4>().0.iter().map(|&[b, g, r, a]| [r, g, b, a]).collect();
            loom_snapshot_begin();
            assert!(loom_host_page_element_picture(page, art, 4., 2., scale, 0., 0., true));
            assert!(!loom_host_page_element_picture(page, art ^ 1 << 40, 4., 2., scale, 0., 0., true));
            assert!(!loom_host_page_element_picture(page, 0, 80., 80., scale, 0., 0., false));
            assert!(loom_snapshot_end(image, 0., 0., 4., 2.));
            assert_eq!([crate::desktop::media::loom_image_width(image), crate::desktop::media::loom_image_height(image)], [4, 2]);
            let mut bgra = vec![0; 32];
            assert!(crate::desktop::media::loom_image_read(image, bgra.as_mut_slice().into()));
            crate::desktop::media::loom_image_close(image);
            let snapshot = bgra.as_chunks::<4>().0.iter().map(|&[b, g, r, a]| [r, g, b, a]).collect();
            TAKEN.set(vec![alone, moved, whole, snapshot, inner, held]);
        }
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
        extern "C" fn key(_: u32, _: u32, _: u32) {}
        extern "C" fn stop(_: u32) -> f64 { -1. }
        let _guard = exclusive();
        let options = loom_compiler::Options {
            trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let document = loom_compiler::compile(PAGE, &options).unwrap().document.encoded().unwrap();
        let page = open_page(&document.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), 1., false, false);
        let document = loom_compiler::compile(CHILD, &options).unwrap().document.encoded().unwrap();
        let child = open_page(&document.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), 1., false, false);
        SHOWN.set([page, child]);
        let file = std::env::temp_dir().join(format!("loom-element-picture-{}.png", std::process::id()));
        let path = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        install_hooks(placed, mouse, scroll, key);
        assert!(loom_host_capture(path.as_c_str().into(), 80., 80., 1., placed, stop));
        assert!(loom_bridge::loom_bridge_free(page));
        assert!(loom_bridge::loom_bridge_free(child));
        let window = image::open(&file).unwrap().to_rgba8();
        crate::desktop::glass::reset();
        std::fs::remove_file(file).unwrap();
        let [alone, moved, whole, snapshot, inner, held] = TAKEN.take().try_into().unwrap();
        assert_eq!(held, vec![GREEN; 4]);
        assert_eq!(inner, [CLEAR, CLEAR, CLEAR, CLEAR, GREEN, GREEN, CLEAR, GREEN, GREEN]);
        let art = vec![BLUE, BLUE, CLEAR, CLEAR, BLUE, BLUE, CLEAR, CLEAR];
        assert_eq!(alone, art);
        assert_eq!(snapshot, art);
        let mut shifted = vec![CLEAR; 24];
        for at in [7, 8, 13, 14] { shifted[at] = BLUE; }
        assert_eq!(moved, shifted);
        for (x, y, pixel) in window.enumerate_pixels() {
            let shown = match (x, y) {
                (3..5, 2..4) => BLUE,
                (3..13, 2..8) => RED,
                (42..44, 42..44) => GREEN,
                (22..26, 21..25) => continue,
                _ => CLEAR,
            };
            assert_eq!(whole[(y * 80 + x) as usize], shown, "{x} {y}");
            if shown != CLEAR { assert_eq!(pixel.0, shown, "{x} {y}"); }
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_picture_follows_the_state_and_the_scroll_of_the_page_inside() {
        use crate::desktop::window::{loom_host_page_begin, loom_host_page_child, loom_host_page_element_picture, loom_host_page_place, loom_host_stage_frame, tests::page_config};
        use std::cell::{Cell, RefCell};
        const ROWS: &str = r##"ScrollView { VStack(spacing: 0) { for i in range(8) key i { Rect().fill(i % 2 == 0 ? "#ff0000" : tint).frame(width: 60, height: 30) } } }.frame(width: 60, height: 60)"##;
        const STATE: &str = "state tint = \"#00ff00\"\nstate top = 0\n";
        const RED: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        const YELLOW: [u8; 4] = [255, 255, 0, 255];
        const PINK: [u8; 4] = [255, 0, 255, 255];
        const CLEAR: [u8; 4] = [0; 4];
        thread_local! {
            static SHOWN: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
            static TAKEN: RefCell<Vec<[[u8; 4]; 5]>> = const { RefCell::new(Vec::new()) };
        }
        fn list(items: &[Vec<u8>]) -> Vec<u8> { [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat() }
        fn int(value: i64) -> Vec<u8> { [vec![3], value.to_le_bytes().to_vec()].concat() }
        fn number(value: f64) -> Vec<u8> { [vec![4], value.to_le_bytes().to_vec()].concat() }
        fn text(value: &str) -> Vec<u8> { [vec![5], (value.len() as u32).to_le_bytes().to_vec(), value.as_bytes().to_vec()].concat() }
        fn advance(page: u64, head: &[u8], rest: Vec<u8>) {
            let packet = [head.to_vec(), rest].concat();
            let answer = loom_bridge::loom_page_advance(page, packet.as_ptr(), packet.len());
            assert_eq!(answer.state, 0);
            loom_bridge::loom_bridge_free(answer.id);
        }
        fn set(page: u64, time: f64, slot: i64, value: Vec<u8>) {
            advance(page, b"LPS1LPI1", list(&[text("send"), number(time), list(&[int(0), int(slot), value]), vec![1]]));
        }
        fn scroll(page: u64, time: f64) {
            let at = loom_bridge::with_page_snapshot(page, |s| s.session.instances().iter().position(|i| i.kind == loom_render::Kind::Scroll as u8)).flatten().unwrap();
            let surface = list(&[number(200.), number(100.), number(time), number(1.), number(1.), int(0), vec![0], int(0)]);
            advance(page, b"LPI1", list(&[surface, list(&[]), list(&[]), list(&[list(&[int(at as i64), int(45)])])]));
        }
        extern "C" fn placed(width: f32, height: f32, scale: f32, time: f64) {
            let [page, child] = SHOWN.get();
            for shown in [page, child] {
                if shown != 0 { advance(shown, b"LPI0", time.to_le_bytes().to_vec()); }
            }
            loom_host_page_begin();
            if child != 0 { assert!(loom_host_page_child(c"page".into(), child, 0, false)); }
            assert!(loom_host_page_place(page, width, height, scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0).success);
            let card = loom_bridge::with_page_snapshot(page, |s| s.layout.identity(s.layout.texture_source(u32::MAX, "card").unwrap()).0).unwrap();
            for (element, isolated) in [(0, false), (card, true)] {
                loom_panel_begin(width, height);
                assert!(loom_host_page_element_picture(page, element, width, height, scale, 0., 0., isolated));
                let drawn = pixels(1, loom_panel_end(1, 1.)).unwrap();
                loom_panel_close(1);
                TAKEN.with_borrow_mut(|all| all.push([(20, 10), (20, 40), (20, 60), (105, 40), (115, 40)].map(|(x, y)| drawn[y * 120 + x])));
            }
        }
        let _guard = exclusive();
        let inside = format!(r##"{STATE}ZStack(alignment: .topLeading) {{ {ROWS}.margin(top: top) }}.frame(width: 100, height: 70, alignment: .topLeading).background("#ffff00")"##);
        let host = r##"ZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { Media("page").frame(width: 100, height: 70) }.id("card").frame(width: 110, height: 76, alignment: .topLeading).background("#0000ff") }.frame(width: 120, height: 80, alignment: .topLeading)"##;
        let alone = format!(r#"{STATE}ZStack(alignment: .topLeading) {{ ZStack {{ {ROWS} }}.id("card").margin(top: top) }}.frame(width: 120, height: 80, alignment: .topLeading)"#);
        let recolor = |page, time| set(page, time, 0, text("#ff00ff"));
        let frame = |time| loom_host_stage_frame(120., 80., 1., time, placed);

        reset();
        let [page, child] = [host, &inside].map(|source| picture_page(source, &page_config(1., 0, &[])));
        SHOWN.set([page, child]);
        frame(11.);
        recolor(child, 12.);
        set(child, 12., 1, int(10));
        frame(16.);
        scroll(child, 17.);
        frame(21.);
        let expected = [[RED, GREEN, YELLOW, BLUE, CLEAR], [RED, PINK, PINK, BLUE, CLEAR], [PINK, RED, PINK, BLUE, CLEAR]];
        assert_eq!(TAKEN.take(), expected.map(|colors| [colors; 2]).concat());
        for page in [page, child] { assert!(loom_bridge::loom_bridge_free(page)); }

        reset();
        let page = picture_page(&alone, &page_config(1., 0, &[]));
        SHOWN.set([page, 0]);
        frame(11.);
        scroll(page, 12.);
        frame(16.);
        recolor(page, 17.);
        frame(21.);
        let expected = [[RED, GREEN, CLEAR, CLEAR, CLEAR], [GREEN, RED, CLEAR, CLEAR, CLEAR], [PINK, RED, CLEAR, CLEAR, CLEAR]];
        assert_eq!(TAKEN.take(), expected.map(|colors| [colors; 2]).concat());
        assert!(loom_bridge::loom_bridge_free(page));
        reset();
    }
}
