use super::*;
use loom_animation_clock::{Kind, Preset, Timing};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface { Modal, Sheet, Alert, Popover, Toast, Menu, Input, Keyboard }

use Surface::*;

thread_local! {
    static SURFACE: Cell<Surface> = const { Cell::new(Modal) };
    static CLOSING: Cell<bool> = const { Cell::new(false) };
    static REFERENCE: Cell<Option<f64>> = const { Cell::new(None) };
}

fn tracks(surface: Surface, closing: bool) -> Vec<(u8, f64, f64, Timing)> {
    let ease = |d| Timing::new(Kind::Timing(Preset::EaseOut), d, 0.);
    let linear = |d| Timing::new(Kind::Timing(Preset::Linear), d, 0.);
    let spring = |d| Timing::new(Kind::Spring { mass: 3., stiffness: 1000., damping: 500., spring_duration: 0.5 }, d, 0.);
    let fade = |t| if closing { (2, 1., 0., t) } else { (2, 0., 1., t) };
    let slide = |y, t| if closing { (1, 0., y, t) } else { (1, y, 0., t) };
    match surface {
        Modal | Alert if closing => vec![fade(ease(0.25))],
        Modal => vec![fade(ease(0.15)), (2, 0.1, 1., spring(0.25)), slide(100., spring(0.2))],
        Alert => vec![fade(ease(0.15)), (2, 0.1, 1., spring(0.25))],
        Sheet => vec![fade(ease(0.2)), slide(44., ease(0.2))],
        Popover => vec![fade(ease(0.2))],
        Toast => vec![fade(linear(0.2))],
        Menu => vec![fade(if closing { linear(0.2) } else { ease(0.2) })],
        Input => vec![if closing { (3, 28., 12., ease(0.2)) } else { (3, 12., 28., ease(0.2)) }, slide(16., ease(0.2))],
        Keyboard => vec![slide(36., ease(0.25))],
    }
}

extern "C" fn overlay(w: f32, h: f32, scale: f32, time: f64) {
    STAGED.set(STAGED.get() + 1);
    let surface = SURFACE.get();
    let tracks = tracks(surface, CLOSING.get());
    let dim = matches!(surface, Modal | Alert | Sheet);
    let reference = REFERENCE.get();
    let (mut y, mut alpha, mut shade) = (0., 1., 1.);
    let mut height = 28.;
    let mut mask = 0;
    for (index, &(property, from, to, timing)) in tracks.iter().enumerate() {
        let first = if dim && index > 0 { 2 } else { 1 };
        let end = if dim && index == 0 && tracks.len() > 1 { 2 } else { 3 };
        if end == 3 { mask |= 1 << index; }
        if let Some(t) = reference {
            let fraction = if t >= timing.duration { 1. } else { timing.progress(t) };
            let value = (from + (to-from) * fraction) as f32;
            if property == 1 { y = (value * scale).round() / scale; }
            else if property == 3 { height = (value * scale).round() / scale; }
            else if end == 2 { shade = value; }
            else { alpha = value; }
        } else {
            let mut track = LoomPageTrack { time, property, first, end, view: first as u64, layer: index as u64, base: if property == 3 { 60. } else { 0. },
                width: w.into(), height: h.into(), views: 3, tracks: tracks.len(), ..Default::default() };
            if surface == Sheet && property == 1 {
                (track.grip_left, track.grip_width, track.base, track.target) = (16., 88., 46., 46.);
            }
            if !navigation::test_timing(track, from, to, timing) { return; }
        }
    }
    let dark = DARK.get();
    loom_quad(0., 0., w, h, 0., 0., 0., 0., if dark { 0x132337ff } else { 0xdce8f4ff }, 0., 0);
    for row in 0..5 {
        let top = 3. + row as f32 * 18.;
        block(2., top, 13., 13., COLORS[row]);
        show(&Part::Text(row, [19., top+9., 1.], 1., 0), time);
    }
    let group = dim && tracks.len() == 1 && alpha > 0. && alpha < 1.;
    if alpha <= 0. && tracks.len() == 1 { return; }
    if group { assert!(loom_fade_begin()); }
    if dim {
        if reference.is_none() { navigation::mark(1); }
        loom_quad(0., 0., w, h, 0., 0., 0., 0., (102. * shade).round() as u32, 0., 0);
    }
    if reference.is_none() && (!dim || mask != 1) { navigation::mark(mask); }
    if alpha <= 0. { return; }
    if surface == Menu {
        navigation::test_glass(0., dark, alpha);
        return;
    }
    let top = y + match surface { Sheet => 46., Input => 60., Keyboard => 34., Toast => 55., _ => 20. };
    if top >= h { return; }
    if !group && alpha < 1. { assert!(loom_fade_begin()); }
    if surface == Input { loom_clip_push(0., top, w, height); }
    block(16., top, 88., 44., if dark { 0x273b50ff } else { 0xfff4ebff });
    block(22., top+6., 60., 10., if CHANGED.get() { COLORS[0] } else { COLORS[2] });
    show(&Part::Text(2, [25., top+14., 1.], 1., 0), time);
    if surface == Input { loom_clip_pop(); }
    if alpha < 1. { assert!(loom_fade_end(alpha)); }
}

#[test]
fn overlays_keep_the_underlying_page_and_present_without_host_work() {
    let _guard = exclusive();
    for surface in [Sheet, Modal, Popover, Toast, Alert, Input, Keyboard, Menu] {
        SURFACE.set(surface);
        for closing in [false, true] {
            CLOSING.set(closing);
            let duration = tracks(surface, closing).iter().map(|t| t.3.duration).fold(0., f64::max);
            for dark in [false, true] {
                DARK.set(dark);
                let pictures = [0., 0.5, 1.].map(|fraction| {
                    REFERENCE.set(Some(duration * fraction));
                    stand_for(overlay, 2.).pixels()
                });
                REFERENCE.set(None);
                let mut stand = stand_for(overlay, 2.);
                let before = stand.painted();
                let paints = painted_items();
                assert!(retained().0 > 0, "{surface:?}");
                let mut expected = before.1;
                let mut previous = None;
                for tick in 0..=18 {
                    let elapsed = duration * f64::from(tick) / 18.;
                    let position = (surface == Keyboard).then(|| {
                        let (_, from, to, timing) = tracks(surface, closing)[0];
                        ((from + (to - from) * timing.progress(elapsed)) * 2.).round()
                    });
                    if tick > 0 {
                        advance(&mut stand, 10. + elapsed);
                        if position.is_none() || position != previous { expected += 1; }
                        assert_eq!(stand.painted(), (before.0, expected), "{surface:?} close {closing} tick {tick}");
                        assert_eq!(painted_items(), paints);
                        assert_eq!(retained().1, 0);
                    }
                    previous = position;
                    if tick % 9 == 0 {
                        let got = stand.pixels();
                        let expected = &pictures[tick as usize / 9];
                        let difference = got.iter().zip(expected).map(|(a, b)| a.abs_diff(*b)).max();
                        assert_eq!(got.len(), expected.len());
                        assert!(matches!(difference, Some(0..=1)), "{surface:?} close {closing} dark {dark} tick {tick}: {difference:?}");
                    }
                }
                assert_eq!(retained(), (0, 0));
            }
        }
    }
}

#[test]
fn a_sheet_captures_just_its_rectangle_and_the_page_without_a_dimming_texture() {
    extern "C" fn sheet(w: f32, h: f32, _: f32, time: f64) {
        for (index, property) in [2, 1].into_iter().enumerate() {
            let track = LoomPageTrack { time, property, first: index + 1, end: index + 2, view: index as u64,
                width: w.into(), height: h.into(), views: 3, tracks: 2, ..Default::default() };
            if !navigation::test_track(track, 0., 1., 1.) { return; }
        }
        loom_quad(0., 0., w, h, 0., 0., 0., 0., 0xffffffff, 0., 0);
        for row in 0..4 { block(2., 2. + 8. * row as f32, 6., 6., 0xffffffff); }
        navigation::mark(1);
        loom_quad(0., 0., w, h, 0., 0., 0., 0., 0x00000066, 0., 0);
        navigation::mark(2);
        block(16., 46., 88., 44., 0x00ff00ff);
    }
    let _guard = exclusive();
    let mut stand = stand_for(sheet, 2.);
    let cost = (120 * 90 + 92 * 46) * 4 * 4;
    assert_eq!(retained(), (cost, 2));
    assert!(cost < 240 * 180 * 6);
    let first = stand.pixels();
    advance(&mut stand, 10.5);
    assert_eq!(retained(), (cost, 0));
    let halfway = stand.pixels();
    assert_ne!(&first[..4], &halfway[..4]);
    assert_eq!(&halfway[240 * 130 * 4..][400..404], &[0, 255, 0, 255]);
    drop(stand);
    let mut fractional = stand_for(sheet, 1.875);
    assert_eq!(retained().1, 2);
    assert!(fractional.pixels().chunks_exact(4).all(|pixel| pixel[3] == 255));
}

#[test]
fn an_opaque_page_keeps_only_the_rows_above_the_inset() {
    extern "C" fn panel<const SHADED: bool>(w: f32, h: f32, _: f32, time: f64) {
        let visible = h - 12.;
        let shaded = SHADED;
        let track = LoomPageTrack { time, property: 1, first: 1, end: 2, view: 1,
            width: w.into(), height: visible.into(), views: 2 + usize::from(shaded), tracks: 1 + usize::from(shaded), ..Default::default() };
        if shaded && !navigation::test_track(LoomPageTrack { property: 2, ..track }, 0., 1., 1.) { return; }
        let sheet = if shaded { LoomPageTrack { first: 2, end: 3, view: 2, ..track } } else { track };
        if !navigation::test_track(sheet, 20., 0., 1.) { return; }
        loom_clip_push(0., 0., w, visible);
        loom_quad(0., 0., w, visible, 0., 0., 0., 0., 0xffffffff, 0., 0);
        for row in 0..4 { block(2., 2. + 8. * row as f32, 6., 6., 0xffffffff); }
        navigation::mark(1);
        if shaded {
            loom_quad(0., 0., w, visible, 0., 0., 0., 0., 0x00000066, 0., 0);
            navigation::mark(2);
        }
        block(16., 40., 88., 24., 0x00ff00ff);
        loom_clip_pop();
    }
    let _guard = exclusive();
    let mut stand = stand_for(panel::<false>, 2.);
    let size = (120 * 78 + 92 * 28) * 4 * 4;
    assert_eq!(retained(), (size, 2));
    let start = stand.pixels();
    let before = painted_items();
    advance(&mut stand, 10.5);
    assert_eq!(retained(), (size, 0));
    assert_eq!(painted_items(), before);
    let now = stand.pixels();
    let bottom = 240 * 156 * 4;
    assert_ne!(&start[..bottom], &now[..bottom]);
    assert_eq!(&start[bottom..], &now[bottom..]);
    assert_eq!(&now[(240 * 117 + 120) * 4..][..4], &[0, 255, 0, 255]);
    drop(stand);
    let mut shaded = stand_for(panel::<true>, 2.);
    assert_eq!(retained(), (size, 2));
    advance(&mut shaded, 10.5);
    let dimmed = shaded.pixels();
    assert_ne!(&now[..4], &dimmed[..4]);
    assert_eq!(&now[bottom..], &dimmed[bottom..]);
    assert_eq!(retained(), (size, 0));
}

#[test]
fn a_refresh_after_the_first_draw_reuses_the_page_and_the_sheet() {
    let _guard = exclusive();
    SURFACE.set(Sheet);
    let mut stand = stand_for(overlay, 2.);
    let initial = stand.pixels();
    assert_eq!(retained().1, 2);
    let paints = painted_items();
    stand.change(&[]);
    assert_eq!(retained().1, 0);
    assert_eq!(painted_items(), paints);
    assert!(stand.pixels() == initial);
    advance(&mut stand, 10.1);
    assert!(stand.pixels() != initial);
}

#[test]
fn new_sheet_content_replaces_one_texture_without_restarting_the_slide() {
    let _guard = exclusive();
    SURFACE.set(Sheet);
    CHANGED.set(true);
    REFERENCE.set(Some(0.1));
    let expected = stand_for(overlay, 2.).pixels();
    REFERENCE.set(None);
    CHANGED.set(false);
    let mut stand = stand_for(overlay, 2.);
    let _ = stand.pixels();
    advance(&mut stand, 10.05);
    let before_update = stand.pixels();
    CHANGED.set(true);
    stand.change(&[]);
    assert_eq!(retained().1, 1);
    assert!(stand.pixels() != before_update);
    let before = stand.painted();
    advance(&mut stand, 10.1);
    assert_eq!(stand.painted().0, before.0);
    assert_eq!(retained().1, 0);
    let got = stand.pixels();
    assert_eq!(got.len(), expected.len());
    assert!(got.iter().zip(&expected).all(|(a,b)| a.abs_diff(*b) <= 1));
}

#[test]
fn a_drag_can_outlive_the_entrance_and_settle_without_host_frames() {
    use gpui::TouchPhase::*;
    let _guard = exclusive();
    SURFACE.set(Sheet);
    let mut stand = stand_for(overlay, 2.);
    let _ = stand.pixels();
    advance(&mut stand, 10.1);
    let before = stand.painted();
    let paints = painted_items();
    let start_position = gpui::point(px(50.), px(70.));
    let drag = |stand: &mut Stand, phase, y, at| {
        let event = gpui::TouchDragEvent { phase, start_position, position: gpui::point(px(50.), px(y)) };
        TEST_TIME.set(Some(at));
        frame_log::system::open(true);
        stand.cx.update_window(stand.window, |_, window, cx| assert!(contact::drag_sheet(&event, window, cx))).unwrap();
        stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        assert_eq!(frame_log::system::lines(), ["[S] m=0 a=0 r=0 e=0 p=0 d=0"]);
        frame_log::system::open(false);
        assert_eq!(retained().1, 0);
        assert_eq!(stand.painted().0, before.0);
        assert_eq!(painted_items(), paints);
        stand.pixels()
    };
    let first = drag(&mut stand, Started, 70., 10.1);
    let moved = drag(&mut stand, Moved, 76., 10.12);
    assert!(moved != first);
    advance(&mut stand, 10.3);
    assert!(next_look().is_none());
    let held = stand.pixels();
    assert!(drag(&mut stand, Moved, 79., 10.32) != held);
    drag(&mut stand, Ended, 79., 10.33);
    for i in 1..=10 {
        advance(&mut stand, 10.33 + f64::from(i) * 0.02);
        assert_eq!(stand.painted().0, before.0);
        assert_eq!(painted_items(), paints);
    }
    assert_eq!(retained(), (0, 0));
}

#[test]
fn scale_rounding_and_an_independent_width_use_the_same_clock() {
    extern "C" fn surface(w: f32, h: f32, _: f32, time: f64) {
        for (i, (property, from, to, first)) in [(6, 0., 20., 1), (5, 0.5, 1., 1), (4, 16., 72., 2)].into_iter().enumerate() {
            let track = LoomPageTrack { time, property, first, end: first + 1, view: first as u64, layer: i as u64,
                base: if property == 4 { 12. } else { 0. }, shape_x: 20., shape_y: 8., shape_width: 80., shape_height: 48.,
                width: w.into(), height: h.into(), views: 3, tracks: 3, ..Default::default() };
            if !navigation::test_track(track, from, to, 1.) { return; }
        }
        loom_quad(0., 0., w, h, 0., 0., 0., 0., 0xffffffff, 0., 0);
        for row in 0..4 { block(2., 2. + 8. * row as f32, 6., 6., 0xffffffff); }
        navigation::mark(3);
        loom_quad(20., 8., 80., 48., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
        navigation::mark(4);
        loom_quad(12., 65., 72., 15., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
    }
    let _guard = exclusive();
    let mut stand = stand_for(surface, 2.);
    let before = stand.painted();
    let paints = painted_items();
    assert_eq!(retained().1, 3);
    for tick in 0..=20 {
        let t = f64::from(tick) / 20.;
        if tick > 0 { advance(&mut stand, 10. + t); }
        assert_eq!(stand.painted().0, before.0);
        assert_eq!(painted_items(), paints);
        let pixels = stand.pixels();
        let half = (0.5 + 0.5 * t) * 80.;
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            let x = (index % 240) as f64 + 0.5;
            let y = (index / 240) as f64 + 0.5;
            let radius = 40. * t * (0.5 + 0.5 * t);
            let dx = (x - 120.).abs() - half + radius;
            let dy = (y - 64.).abs() - half * 0.6 + radius;
            let d = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius;
            if d.abs() < 1. { continue; }
            let green = d < 0. || (24.0..56. + 112. * t).contains(&x) && (130.0..160.).contains(&y);
            assert_eq!(pixel, if green { &[0,255,0,255] } else { &[255;4] }, "{tick} {x} {y}");
        }
    }
}

#[test]
fn an_image_opens_from_a_clipped_thumbnail_and_keeps_each_axis() {
    extern "C" fn two_sizes(w: f32, h: f32, _: f32, time: f64) {
        for (i, (property, from, to)) in [(12, 4., 0.), (11, 8., 0.), (10, 12., 0.), (9, 4., 0.), (8, 0.5, 1.),
            (7, 0.25, 1.), (1, 18., 0.), (0, -24., 0.)].into_iter().enumerate() {
            let track = LoomPageTrack { time, property, first: 1, end: 2, view: 1, layer: i as u64,
                shape_x: 20., shape_y: 16., shape_width: 80., shape_height: 48.,
                width: w.into(), height: h.into(), views: 2, tracks: 8, ..Default::default() };
            if !navigation::test_track(track, from, to, 1.) { return; }
        }
        loom_quad(0., 0., w, h, 0., 0., 0., 0., 0xffffffff, 0., 0);
        navigation::mark(255);
        loom_quad(20., 16., 80., 48., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
    }
    let _guard = exclusive();
    let mut stand = stand_for(two_sizes, 2.);
    let before = (stand.painted().0, painted_items());
    assert_eq!(retained().1, 1);
    for tick in 0..=20 {
        let t = f64::from(tick) / 20.;
        if tick > 0 { advance(&mut stand, 10. + t); }
        assert_eq!((stand.painted().0, painted_items()), before);
        let k = 1. - t;
        let (cx, cy) = (120. - 48. * k, 80. + 36. * k);
        let (sx, sy) = (1. - 0.75 * k, 1. - 0.5 * k);
        let left = cx - (80. - 8. * k) * sx;
        let right = cx + (80. - 16. * k) * sx;
        let top = cy - (48. - 24. * k) * sy;
        let bottom = cy + (48. - 8. * k) * sy;
        for (i, pixel) in stand.pixels().chunks_exact(4).enumerate() {
            let (x, y) = ((i % 240) as f64 + 0.5, (i / 240) as f64 + 0.5);
            if [x-left, x-right, y-top, y-bottom].iter().any(|v| v.abs() < 1.) { continue; }
            let inside = (left..right).contains(&x) && (top..bottom).contains(&y);
            assert_eq!(pixel, if inside { &[0,255,0,255] } else { &[255;4] }, "{tick} {x} {y}");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ground { Plate, Frost, Grouped, Glass }

#[derive(Clone, Copy, Debug)]
struct Grown {
    ground: Ground,
    corners: usize,
    property: u8,
    from: f64,
    shift: [f64; 2],
    radius: f32,
    panel: [f32; 4],
    inset: f32,
    clip: Option<f32>,
}

const BUBBLE: Grown = Grown { ground: Ground::Frost, corners: 1, property: 5, from: 0.42, shift: [-12., 18.], radius: 0., panel: [20., 14., 80., 56.], inset: 0., clip: None };
const MENU: Grown = Grown { corners: 5, ..BUBBLE };
const STRIP: Grown = Grown { corners: 0, from: 0.3, shift: [-20., 10.], radius: 15., panel: [12., 20., 96., 30.], clip: Some(5.), ..BUBBLE };
const EMOJI: Grown = Grown { corners: 0, from: 0.1, shift: [30., 24.], radius: 18., panel: [14.3, 6.2, 91.4, 71.6], clip: Some(0.), ..BUBBLE };
const AT_THE_EDGE: Grown = Grown { shift: [44., 40.], panel: [38., 32., 80., 56.], ..BUBBLE };

thread_local! {
    static GROWN: Cell<Grown> = const { Cell::new(BUBBLE) };
    static DECLINED: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn growing(w: f32, h: f32, _: f32, time: f64) {
    STAGED.set(STAGED.get() + 1);
    let Grown { ground, corners, property, from, shift, radius, panel, inset, clip } = GROWN.get();
    let reference = REFERENCE.get();
    let linear = |d| Timing::new(Kind::Timing(Preset::Linear), d, 0.);
    let own = (0..corners).map(|view| (6, 40., 10., view, linear(1.)));
    let whole = [(property, from, 1., linear(1.)), (2, 0., 1., linear(0.5)), (1, shift[1], 0., linear(1.)), (0, shift[0], 0., linear(1.))];
    let tracks: Vec<_> = own.chain(whole.map(|(property, from, to, timing)| (property, from, to, corners, timing))).collect();
    let [x, y, width, height] = panel;
    let carried = reference.is_none() && tracks.iter().enumerate().all(|(layer, &(property, from, to, view, timing))| {
        let line = match view { 3 if property == 6 => (1., 0xffffff80), 4 if property == 6 => (0.5, 0x000000c0), _ => (0., 0) };
        navigation::test_timing(LoomPageTrack { time, property, first: 1, end: 2, view: view as u64, layer: layer as u64,
            shape_x: x.into(), shape_y: y.into(), shape_width: width.into(), shape_height: height.into(), stroke_width: line.0, stroke: line.1,
            width: w.into(), height: h.into(), views: 2, tracks: tracks.len(), ..Default::default() }, from, to, timing)
    });
    if reference.is_none() && !carried { DECLINED.set(DECLINED.get() + 1); }
    let pose = |property| {
        let &(_, from, to, _, timing) = tracks.iter().find(|track| track.0 == property).unwrap();
        let t = reference.unwrap_or(time - 10.);
        if carried || t >= timing.duration { to } else { from + (to - from) * timing.progress(t) }
    };
    loom_quad(0., 0., w, h, 0., 0., 0., 0., 0xdce8f4ff, 0., 0);
    for row in 0..5 { block(2. + 19. * row as f32, 3. + 17. * row as f32, 40., 13., COLORS[row] | 0xff); }
    let child = |corner: Option<usize>| if carried {
        navigation::mark((15 << corners) | corner.filter(|&i| i < corners).map_or(0, |i| 1 << i));
    };
    let zoom = pose(property);
    let at = |start: f32, side: f32, size: f32, shift: f64| (f64::from(start) + f64::from(side) / 2. - f64::from(size) * zoom / 2. + shift) as f32;
    let (left, top) = (at(x, width, width - inset, pose(0)), at(y, height, height - inset, pose(1)));
    let (across, down, zoom) = ((width - inset) * zoom as f32, (height - inset) * zoom as f32, zoom as f32);
    let radius = if corners == 0 { radius * zoom } else if carried { 0. } else { (pose(6) as f32 * zoom).min(across / 2.).min(down / 2.) };
    let opacity = pose(2) as f32;
    let picture = |frame| show(&Part::Paper(frame), time);
    if corners == 5 {
        for i in 0..8 {
            child(None);
            picture([left - 6. + across / 8. * i as f32, top - 6., across / 8., 6.]);
        }
    }
    child(Some(0));
    if let Some(margin) = clip.map(|margin| margin * zoom) { loom_clip_push(left - margin, top - margin, across + 2. * margin, down + 2. * margin); }
    match ground {
        Ground::Plate => loom_quad(left, top, across, down, radius, radius, radius, radius, 0xf6f6f600 | (opacity * 255.).round() as u32, 0., 0),
        Ground::Glass => navigation::test_glass(0., false, 1.),
        _ if opacity <= 0. => {}
        Ground::Frost | Ground::Grouped => {
            let look = LoomBackdrop { blur: 3. * zoom, saturation: 1.4, opacity, tint: 0x40506060, ..Default::default() };
            if ground == Ground::Grouped { assert!(loom_group_begin(left, top, across, down, false)); }
            assert!(loom_backdrop([left, top, across, down], [radius; 4], look, &[]));
            if ground == Ground::Grouped {
                loom_group_next();
                loom_quad(left, top, across, down, down / 2., down / 2., down / 2., down / 2., 0xffffffff, 0., 0);
                assert!(loom_group_end(0, 1.));
            }
        }
    }
    if clip.is_some() { loom_clip_pop(); }
    if corners == 5 {
        child(Some(1));
        loom_quad(left, top, across, down, radius, radius, radius, radius, 0xffffff73, 0., 0);
        child(Some(2));
        block(left + 10., top + 10., 40., 8., 0x202020ff);
        show(&Part::Text(0, [left + 10., top + 36., 1.], 1., 0), time);
        for edge in [3, 4] {
            child(Some(edge));
            picture([left, top, across, down]);
        }
    }
}

fn grown(shown: Grown, scale: f32) -> Stand {
    REFERENCE.set(None);
    GROWN.set(shown);
    DECLINED.set(0);
    stand_for(growing, scale)
}

fn stays_in_rust(shown: Grown) {
    for scale in [1., 2.] {
        let mut stand = grown(shown, scale);
        assert_eq!((DECLINED.get(), retained().0 > 0), (0, true), "{shown:?} at {scale}: frames staged twice, layers held");
        let before = (stand.painted().0, painted_items());
        for tick in 1..=30 {
            advance(&mut stand, 10. + f64::from(tick) / 30.);
            assert_eq!((stand.painted().0, painted_items()), before, "{shown:?} at {scale}, frame {tick}");
            assert_eq!((DECLINED.get(), retained().0 > 0), (0, tick < 30), "{shown:?} at {scale}, frame {tick}");
        }
    }
}

#[test]
fn a_growing_menu_on_a_plain_plate_stays_in_rust() {
    let _guard = exclusive();
    for shown in [BUBBLE, MENU, STRIP, EMOJI] { stays_in_rust(Grown { ground: Ground::Plate, ..shown }); }
}

#[test]
fn a_growing_menu_over_a_blur_stays_in_rust_from_the_first_frame_to_the_last() {
    let _guard = exclusive();
    stays_in_rust(MENU);
}

#[test]
fn a_strip_of_reactions_over_a_blur_stays_in_rust() {
    let _guard = exclusive();
    stays_in_rust(STRIP);
}

#[test]
fn an_emoji_panel_over_a_blur_stays_in_rust() {
    let _guard = exclusive();
    stays_in_rust(EMOJI);
}

#[test]
fn a_carried_blur_looks_like_the_staged_frame_of_the_same_time() {
    let _guard = exclusive();
    for (shown, scale) in [BUBBLE, STRIP, EMOJI, AT_THE_EDGE].into_iter().flat_map(|shown| [1., 1.5, 2.].map(|scale| (shown, scale))) {
        let times = [0.07, 0.19, 0.31, 0.43, 0.58, 0.77, 0.91, 1.];
        GROWN.set(shown);
        let pictures = times.map(|t| {
            REFERENCE.set(Some(t));
            stand_for(growing, scale).pixels()
        });
        assert!(pictures.windows(2).all(|pair| pair[0] != pair[1]));
        let mut stand = grown(shown, scale);
        let _ = stand.pixels();
        let before = (stand.painted().0, painted_items());
        for (t, expected) in times.into_iter().zip(&pictures) {
            advance(&mut stand, 10. + t);
            assert_eq!((stand.painted().0, painted_items()), before, "{shown:?} at {scale}, {t} s");
            let got = stand.pixels();
            assert_eq!(got.len(), expected.len());
            let worst = got.iter().zip(expected).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(matches!(worst, Some(0..=1)), "{shown:?} at {scale}, {t} s: {worst:?}");
        }
    }
}

#[test]
fn a_blur_the_window_cannot_pose_stays_with_the_host() {
    let _guard = exclusive();
    for shown in [
        Grown { property: 7, ..BUBBLE },
        Grown { inset: 12., ..BUBBLE },
        Grown { ground: Ground::Glass, ..BUBBLE },
        Grown { panel: [60., 14., 80., 56.], ..STRIP },
        Grown { clip: Some(-4.), ..STRIP },
    ] {
        let _stand = grown(shown, 2.);
        assert_eq!((retained(), DECLINED.get() > 0), ((0, 0), true), "{shown:?}");
    }
}

#[test]
fn a_blur_inside_a_group_stays_with_the_host_and_shows_what_stands_behind_it() {
    let _guard = exclusive();
    for scale in [1., 1.5, 2.] {
        let shown = Grown { ground: Ground::Grouped, ..STRIP };
        let times = [0.07, 0.31, 0.58, 0.91, 1.];
        GROWN.set(shown);
        let pictures = times.map(|t| {
            REFERENCE.set(Some(t));
            stand_for(growing, scale).pixels()
        });
        let mut stand = grown(shown, scale);
        let _ = stand.pixels();
        assert_eq!((retained(), DECLINED.get() > 0), ((0, 0), true), "at {scale}");
        for (t, expected) in times.into_iter().zip(&pictures) {
            advance(&mut stand, 10. + t);
            stand.repaint();
            let got = stand.pixels();
            let worst = got.iter().zip(expected).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(matches!(worst, Some(0..=1)), "at {scale}, {t} s: {worst:?}");
        }
    }
}

fn menu_blur() {
    let look = LoomBackdrop { blur: 12., saturation: 1.4, opacity: 1., tone: 0xf6f6f699, ..Default::default() };
    assert!(loom_backdrop([10., 10., 80., 60.], [0.; 4], look, &[]));
}

extern "C" fn over_the_window(_: f32, _: f32, _: f32, _: f64) {
    menu_blur();
}

extern "C" fn over_nothing(_: f32, _: f32, _: f32, _: f64) {
    assert!(loom_group_begin(0., 0., 120., 90., true));
    menu_blur();
    loom_group_next();
    loom_quad(0., 0., 120., 90., 0., 0., 0., 0., 0xffffffff, 0., 0);
    assert!(loom_group_end(0, 1.));
}

#[test]
fn a_menu_blur_with_nothing_behind_it_shows_its_colour_and_not_black() {
    let _guard = exclusive();
    for scale in [1., 1.5, 2.] {
        let at = ((40. * scale) as usize * (120. * scale) as usize + (50. * scale) as usize) * 4;
        let pixels = stand_for(over_nothing, scale).pixels();
        assert!(pixels[at..at + 4].iter().all(|channel| *channel >= 245), "at {scale}: {:?}", &pixels[at..at + 4]);
        let pixels = stand_for(over_the_window, scale).pixels();
        assert_eq!(pixels[at..at + 4], [148, 148, 148, 255], "at {scale}, over an opaque black window");
    }
}
