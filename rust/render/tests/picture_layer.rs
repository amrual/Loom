use loom_render::{
    Frame,
    geometry::Affine,
    picture::PictureBitmap,
    picture_layer::{Cap, CornerClip, Element, Gradient, Join, Pen, PictureLayer, Spread, host},
};
use loom_runtime::display::Theme;

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn finished_layer_keeps_the_same_bgra_allocation() {
    let mut layer = PictureLayer::covering(frame(-2., 4., 2., 2.)).unwrap();
    let bytes = [1, 2, 3, 4, 0, 0, 0, 0, 10, 20, 30, 128, 90, 40, 10, 255];
    assert!(layer.ink().canvas_mut().replace_bytes(&bytes));
    layer.ink().save();
    let start = layer.bgra().as_ptr();
    let pixels = layer.into_bgra();
    assert_eq!(pixels.as_ptr(), start);
    assert_eq!(pixels, bytes);
}

#[test]
fn masks_use_alpha_and_absolute_device_coordinates() {
    let f = frame(-1., 3., 2., 1.);
    let a = Affine::IDENTITY;
    let mut layer = PictureLayer::covering(f).unwrap();
    let mut mask = layer.empty();
    let src = PictureBitmap::from_bgra(2, 1, 8, vec![3, 2, 1, 255, 8, 6, 4, 255]).unwrap();
    let alpha = PictureBitmap::from_bgra(2, 1, 8, vec![40, 0, 0, 128, 0, 0, 0, 0]).unwrap();
    layer.draw_image(&src, f, a, true, None, None).unwrap();
    mask.draw_image(&alpha, f, a, true, None, None).unwrap();
    layer.keep_alpha(&mask).unwrap();
    assert_eq!(layer.bgra(), [2, 1, 1, 128, 0, 0, 0, 0]);
    assert!(
        layer
            .keep_alpha(&PictureLayer::covering(frame(0., 0., 2., 1.)).unwrap())
            .is_err()
    );
}

#[test]
fn corner_masks_select_each_corner_at_both_device_scales() {
    let image = PictureBitmap::from_bgra(1, 1, 4, vec![255; 4]).unwrap();
    let f = frame(0., 0., 8., 8.);
    for scale in [1., 2.] {
        let place = Affine {
            a: scale,
            d: scale,
            ..Affine::IDENTITY
        };
        let side = (8. * scale) as usize;
        for corner in 0..4 {
            let clip = CornerClip {
                frame: f,
                radius: 4.,
                corners: std::array::from_fn(|i| i == corner),
                smooth: false,
            };
            let mut layer = PictureLayer::covering(place.bounds(f)).unwrap();
            let mut cut = layer.empty();
            layer
                .draw_image(&image, f, place, false, Some(0xff0000ff), Some(clip))
                .unwrap();
            cut.draw_image(&image, f, place, false, Some(0xff0000ff), None)
                .unwrap();
            cut.keep_corners(clip, place).unwrap();
            assert_eq!(layer.bgra(), cut.bgra());
            for (i, pixel) in [0, side - 1, side * (side - 1), side * side - 1]
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    &layer.bgra()[4 * pixel..4 * pixel + 4],
                    if i == corner {
                        &[0; 4]
                    } else {
                        &[0, 0, 255, 255]
                    }
                );
            }
        }
    }
}

#[test]
fn canvas_dimensions_are_checked_before_allocation() {
    assert!(PictureLayer::covering(frame(0., 0., 4097., 4096.)).is_err());
    assert!(PictureLayer::covering(frame(0.1, 0., 8192., 1.)).is_err());
    assert!(PictureLayer::covering(frame(1e9, 0., 1., 1.)).is_err());
}

#[test]
fn transformed_masked_layers_match_swift_at_one_and_two_x() {
    let src = PictureBitmap::from_bgra(
        2,
        2,
        12,
        vec![
            5, 10, 20, 64, 3, 45, 7, 128, 245, 245, 245, 245, 200, 8, 16, 255, 23, 7, 0, 30, 245,
            245, 245, 245,
        ],
    )
    .unwrap();
    let mut output = Vec::new();
    for scale in [1., 2.] {
        for nearest in [false, true] {
            let rect = frame(-1.5, -0.25, 9.5, 7.);
            let transform = Affine {
                a: scale,
                b: scale / 8.,
                c: -scale / 4.,
                d: scale,
                tx: 0.5,
                ty: 0.125,
            };
            let clip = CornerClip {
                frame: rect,
                radius: 3.5,
                corners: [true, false, false, true],
                smooth: false,
            };
            let mut canvas =
                PictureLayer::covering(frame(-2. * scale, -scale, 10. * scale, 9. * scale))
                    .unwrap();
            let mut mask = canvas.empty();
            let mut result = canvas.empty();
            canvas
                .draw_image(&src, rect, transform, nearest, None, Some(clip))
                .unwrap();
            mask.draw_image(&src, rect, transform, !nearest, Some(0xff0000ff), None)
                .unwrap();
            mask.keep_corners(clip, transform).unwrap();
            canvas.keep_alpha(&mask).unwrap();
            result.composite(&canvas, 0.75).unwrap();
            output.extend_from_slice(result.bgra());
        }
    }
    let reference = include_bytes!("../proof/picture-layer/swift.bgra");
    assert_eq!(output.len(), reference.len());
    assert_eq!(output.iter().zip(reference).position(|(a, b)| a != b), None);
}

#[test]
fn border_holes_and_crossfades_share_the_absolute_layer_origin() {
    let bounds = frame(3., 2., 3., 1.);
    let round = |frame| CornerClip {
        frame,
        radius: 0.,
        corners: [true; 4],
        smooth: false,
    };
    let mut layer = PictureLayer::covering(bounds).unwrap();
    let mut old = layer.empty();
    layer
        .fill_round(
            round(bounds),
            Some(round(frame(4., 2., 1., 1.))),
            Affine::IDENTITY,
            [0.5, 0., 0., 1.],
        )
        .unwrap();
    assert_eq!(layer.bgra(), [128, 0, 0, 255, 0, 0, 0, 0, 128, 0, 0, 255]);
    old.fill_round(round(bounds), None, Affine::IDENTITY, [0., 0., 1., 1.])
        .unwrap();
    layer.cross(&old, 0.).unwrap();
    assert_eq!(layer.bgra(), old.bgra());
}

const RED: [f32; 4] = [0., 0., 1., 1.];
const BLUE: [f32; 4] = [1., 0., 0., 1.];
const BLACK: [f32; 4] = [0., 0., 0., 1.];
const WHITE: [f32; 4] = [1.; 4];

fn clip(size: [f64; 2], radius: f64) -> CornerClip {
    CornerClip {
        frame: frame(0., 0., size[0], size[1]),
        radius,
        corners: [true; 4],
        smooth: false,
    }
}

fn pixel(layer: &PictureLayer, x: usize, y: usize) -> [u8; 4] {
    let width = layer.image().unwrap().size()[0];
    layer.bgra().as_chunks::<4>().0[y * width + x]
}

#[track_caller]
fn compare_pixels(area: Frame, x: f64, y: f64, paint: impl Fn(&mut PictureLayer, Affine)) {
    for scale in [1., 1.5, 2.] {
        let device = Affine { a: scale, d: scale, ..Affine::IDENTITY };
        let draw = |tilt| {
            let mut layer = PictureLayer::covering(device.bounds(area)).unwrap();
            let transform = Affine { tx: x, ty: y, b: tilt, c: tilt, ..Affine::IDENTITY };
            paint(&mut layer, transform.then(device));
            layer.into_bgra()
        };
        let fast = draw(0.);
        let scalar = draw(1e-300);
        assert!(fast.iter().any(|&v| v != 0));
        assert_eq!(fast.len(), scalar.len());
        let mismatch = fast.iter().zip(&scalar).position(|(a, b)| a != b);
        assert_eq!(mismatch, None, "origin ({x}, {y}) at {scale}");
    }
}

#[test]
fn gradients_in_every_direction_match_individual_pixels() {
    let check = |gradient: Gradient<'_>, radius, x, y, area| {
        let corners = clip(gradient.size, radius);
        compare_pixels(area, x, y, |layer, transform| {
            layer.draw_gradient(&gradient, corners, transform).unwrap();
        });
    };
    for dark in [false, true] {
        let theme = Theme::standard(dark);
        let colors = ["text", "accent", "background"].map(|name| {
            let [r, g, b, a] = theme.token(name);
            [b, g, r, a].map(|v| v as f32)
        });
        let ramp = Gradient {
            spread: Spread::Axial,
            size: [36., 24.],
            start: [0.5, 0.],
            end: [0.5, 1.],
            colors: &colors,
            places: None,
        };
        check(ramp, 5., 0., 0., frame(0., 0., 36., 24.));
        check(ramp, 5., 0., 0., frame(-3., -3., 80., 70.));
    }
    for spread in [Spread::Axial, Spread::Radial, Spread::Conic] {
        for (start, end) in [
            ([0.5, 0.], [0.5, 1.]),
            ([0., 0.5], [1., 0.5]),
            ([0.1, 0.], [1., 0.7]),
            ([0.5, 0.5], [0.5, 0.5]),
        ] {
            let ramp = Gradient {
                spread,
                size: [64., 50.3],
                start,
                end,
                colors: &[RED, [0.3, 1., 0., 0.4], [1., 0.2, 0., 1.]],
                places: None,
            };
            for radius in [0., 11.] {
                check(ramp, radius, 0.4, 1., frame(-3., -3., 80., 70.));
            }
        }
    }
}

#[test]
fn gradients_follow_their_points_stops_and_selected_corners() {
    let mut ramp = Gradient {
        spread: Spread::Axial,
        size: [100.; 2],
        start: [0., 0.5],
        end: [1., 0.5],
        colors: &[RED, BLUE],
        places: None,
    };
    let draw = |ramp: &Gradient<'_>, corners: CornerClip| {
        let mut layer = PictureLayer::covering(corners.frame).unwrap();
        layer.draw_gradient(ramp, corners, Affine::IDENTITY).unwrap();
        layer
    };
    let square = clip(ramp.size, 0.);
    let axial = draw(&ramp, square);
    assert!(pixel(&axial, 0, 10)[2].abs_diff(254) <= 2);
    assert!(pixel(&axial, 99, 90)[0].abs_diff(254) <= 2);
    assert!(pixel(&axial, 50, 50)[2].abs_diff(127) <= 3);
    ramp.places = Some(&[0.5, 1.]);
    assert_eq!(pixel(&draw(&ramp, square), 40, 50), [0, 0, 255, 255]);
    ramp.places = None;
    ramp.spread = Spread::Radial;
    ramp.start = [0.5; 2];
    ramp.end = [1.; 2];
    let radial = draw(&ramp, square);
    assert!(pixel(&radial, 50, 50)[2].abs_diff(252) <= 4);
    assert!(pixel(&radial, 99, 50)[0].abs_diff(252) <= 4);
    assert!(pixel(&radial, 50, 0)[0].abs_diff(252) <= 4);
    ramp.spread = Spread::Conic;
    ramp.end = [1., 0.5];
    let conic = draw(&ramp, square);
    assert!(pixel(&conic, 90, 51)[2].abs_diff(250) <= 5);
    assert!(pixel(&conic, 9, 50)[2].abs_diff(127) <= 6);
    assert!(pixel(&conic, 90, 48)[0].abs_diff(250) <= 5);
    assert_eq!(pixel(&draw(&ramp, clip(ramp.size, 50.)), 2, 2)[3], 0);
    ramp.size = [21.; 2];
    ramp.colors = &[RED, [0., 1., 0., 1.]];
    let wheel = draw(&ramp, clip(ramp.size, 0.));
    for (x, y, green) in [(20, 11, 0.), (10, 20, 0.25), (0, 10, 0.5), (10, 0, 0.75), (20, 9, 1.)] {
        assert!((f64::from(pixel(&wheel, x, y)[1]) - green * 255.).abs() <= 6., "{x} {y}");
    }
    let corners = CornerClip { corners: [true, false, false, true], ..clip([40.; 2], 16.) };
    let ramp = Gradient { size: [40.; 2], spread: Spread::Axial, colors: &[RED, RED], ..ramp };
    let layer = draw(&ramp, corners);
    let alpha = [(1, 1), (38, 1), (1, 38), (38, 38), (20, 20)].map(|(x, y)| pixel(&layer, x, y)[3]);
    assert_eq!(alpha, [0, 255, 255, 0, 255]);
}

#[test]
fn a_tall_gradient_preserves_its_frame_at_a_reduced_scale() {
    let size = [100., 5000.];
    let scale = host::scale(2., size[0], size[1]).unwrap();
    let device = Affine { a: scale, d: scale, ..Affine::IDENTITY };
    let corners = clip(size, 0.);
    let mut layer = PictureLayer::covering(device.bounds(corners.frame)).unwrap();
    let ramp = Gradient {
        size,
        spread: Spread::Axial,
        start: [0.5, 0.],
        end: [0.5, 1.],
        colors: &[RED, BLUE],
        places: None,
    };
    layer.draw_gradient(&ramp, corners, device).unwrap();
    let [width, height] = layer.image().unwrap().size();
    assert!((8001..=8192).contains(&height));
    assert!((height as f64 / scale - size[1]).abs() < 1e-9);
    assert_eq!(width, (size[0] * scale).ceil() as usize);
    assert_eq!(pixel(&layer, 50, 0), [0, 0, 255, 255]);
    assert_eq!(pixel(&layer, 50, height - 1), [255, 0, 0, 255]);
    for side in [0., 1e6, 1e9, f64::NAN, f64::INFINITY] {
        assert_eq!(host::scale(2., side, side), None);
        assert!(PictureLayer::covering(frame(0., 0., side, side)).is_err());
    }
}

const PEN: Pen = Pen {
    width: 6.,
    miter_limit: 10.,
    cap: Cap::Butt,
    join: Join::Miter,
};

fn circle(center: f64, radius: f64) -> [Element; 6] {
    let c = center;
    let (a, b) = (c - radius, c + radius);
    let tangent = radius * 0.5522847498307936;
    let (lo, hi) = (c - tangent, c + tangent);
    [
        Element::Move([b, c]),
        Element::Curve([b, hi], [hi, b], [c, b]),
        Element::Curve([lo, b], [a, hi], [a, c]),
        Element::Curve([a, lo], [lo, a], [c, a]),
        Element::Curve([hi, a], [b, lo], [b, c]),
        Element::Close,
    ]
}

#[test]
fn shapes_fill_by_rule_and_stroke_the_trimmed_path() {
    let area = frame(0., 0., 60., 60.);
    let rings = [circle(30., 30.), circle(30., 15.)].concat();
    let fill = |even_odd| {
        let mut layer = PictureLayer::covering(area).unwrap();
        layer.draw_path(&rings, Affine::IDENTITY, RED, even_odd, [0.; 4], &PEN, 0. ..1., &[]).unwrap();
        layer
    };
    let winding = fill(false);
    assert_eq!(pixel(&winding, 30, 30), [0, 0, 255, 255]);
    assert_eq!(pixel(&winding, 2, 2)[3], 0);
    let even_odd = fill(true);
    assert_eq!(pixel(&even_odd, 30, 30)[3], 0);
    assert_eq!(pixel(&even_odd, 30, 7), [0, 0, 255, 255]);

    let square = [
        Element::Move([10., 10.]),
        Element::Line([50., 10.]),
        Element::Line([50., 50.]),
        Element::Line([10., 50.]),
        Element::Close,
    ];
    let stroke = |join, kept| {
        let mut layer = PictureLayer::covering(area).unwrap();
        let pen = Pen { join, ..PEN };
        layer.draw_path(&square, Affine::IDENTITY, [0.; 4], true, BLUE, &pen, kept, &[]).unwrap();
        layer
    };
    let miter = stroke(Join::Miter, 0. ..1.);
    assert_eq!(pixel(&miter, 30, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&miter, 7, 7), [255, 0, 0, 255]);
    assert_eq!(pixel(&miter, 30, 30)[3], 0);
    assert_eq!(pixel(&stroke(Join::Round, 0. ..1.), 7, 7)[3], 0);
    let top = stroke(Join::Round, 0. ..0.25);
    assert_eq!(pixel(&top, 30, 10)[3], 255);
    assert_eq!(pixel(&top, 50, 30)[3], 0);
    let right = stroke(Join::Round, 0.25..0.5);
    assert_eq!(pixel(&right, 30, 10)[3], 0);
    assert_eq!(pixel(&right, 50, 30)[3], 255);
    assert!(stroke(Join::Round, 0.5..0.5).bgra().iter().all(|&v| v == 0));
}

#[test]
fn a_gradient_and_a_shape_leave_the_rest_of_the_page_untouched() {
    let page = clip([40., 20.], 0.);
    let mut layer = PictureLayer::covering(page.frame).unwrap();
    let identity = Affine::IDENTITY;
    layer.fill_round(page, None, identity, WHITE).unwrap();
    let ramp = Gradient {
        spread: Spread::Axial,
        size: [20.; 2],
        start: [0.5, 0.],
        end: [0.5, 1.],
        colors: &[RED, BLACK],
        places: Some(&[0.5, 0.5]),
    };
    layer.draw_gradient(&ramp, clip(ramp.size, 0.), identity).unwrap();
    assert_eq!(pixel(&layer, 10, 5), [0, 0, 255, 255]);
    assert_eq!(pixel(&layer, 10, 15), [0, 0, 0, 255]);
    assert_eq!(pixel(&layer, 30, 5), [255; 4]);

    let left = [
        Element::Move([0., 0.]),
        Element::Line([10., 0.]),
        Element::Line([10., 20.]),
        Element::Line([0., 20.]),
        Element::Close,
    ];
    layer.fill_round(page, None, identity, WHITE).unwrap();
    layer.draw_path(&left, identity, BLACK, false, [0.; 4], &PEN, 0. ..1., &[]).unwrap();
    assert_eq!(pixel(&layer, 5, 10), [0, 0, 0, 255]);
    assert_eq!(pixel(&layer, 15, 10), [255; 4]);
}

#[test]
fn an_offset_moves_the_pictures_without_changing_their_pixels() {
    let ramp = Gradient {
        spread: Spread::Axial,
        size: [50., 20.],
        start: [0.5, 0.],
        end: [0.5, 1.],
        colors: &[RED, WHITE],
        places: None,
    };
    let disk = circle(20., 20.);
    let draw = |x: f64, scale: f64, path: &[Element]| {
        let device = Affine {
            a: scale,
            d: scale,
            tx: x * scale,
            ty: 50. * scale,
            ..Affine::IDENTITY
        };
        let corners = clip(ramp.size, 0.);
        let mut gradient = PictureLayer::covering(device.bounds(corners.frame)).unwrap();
        gradient.draw_gradient(&ramp, corners, device).unwrap();
        let transform = Affine { tx: 10., ty: 30., ..Affine::IDENTITY }.then(device);
        let mut shape = PictureLayer::covering(transform.bounds(frame(0., 0., 40., 40.))).unwrap();
        shape.draw_path(path, transform, BLACK, false, [0.; 4], &PEN, 0. ..1., &[]).unwrap();
        [gradient, shape]
    };
    let pictures = draw(100., 1., &disk);
    assert_eq!(pictures[0].area().columns, 100..150);
    assert_eq!(pictures[1].area().columns, 110..150);
    let moved = draw(101., 1., &disk);
    let scaled = draw(101., 2., &disk);
    for i in [0, 1] {
        assert!(pictures[i].bgra().iter().any(|&v| v > 0));
        assert_eq!(pictures[i].bgra(), moved[i].bgra());
        assert_eq!(4 * pictures[i].bgra().len(), scaled[i].bgra().len());
    }
    let empty = draw(100., 1., &[]);
    assert_eq!(pictures[0].bgra(), empty[0].bgra());
    assert!(empty[1].bgra().iter().all(|&v| v == 0));
}

#[test]
fn fills_borders_and_clips_match_individual_pixels() {
    let fill = loom_pixels::premultiplied([1., 0.6, 0.2, 0.7]);
    let border = loom_pixels::premultiplied([0., 0.5, 1., 0.8]);
    for mask in [15, 1, 6, 5, 0] {
        for radius in [0., 7.3, 30.] {
            let corners = std::array::from_fn(|i| mask & (1 << i) != 0);
            let card = CornerClip { corners, ..clip([61.5, 47.2], radius) };
            for (outlined, clipped) in [(false, false), (true, false), (true, true)] {
                compare_pixels(frame(-3., -3., 80., 70.), 1.25, 2., |layer, t| {
                    layer.fill_round(card, None, t, fill).unwrap();
                    if clipped {
                        let mut child = layer.empty();
                        let offset = Affine { tx: -4., ty: 9.5, ..Affine::IDENTITY };
                        child.fill_round(clip([40., 60.], 0.), None, offset.then(t), fill).unwrap();
                        child.keep_corners(card, t).unwrap();
                        layer.composite(&child, 1.).unwrap();
                    }
                    if outlined {
                        layer.fill_round(card, host::inside(card, 2.4), t, border).unwrap();
                    }
                });
            }
        }
    }
}

#[test]
fn sampled_pictures_match_individual_pixels() {
    let mut state = 5u64;
    let mut next = |count| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) % count) as u8
    };
    for (x, y, size) in [(2., 3., [24., 20.]), (2.5, 3.25, [24., 20.]), (0., 1., [60., 13.]), (4., 4., [9.5, 55.])] {
        let [r, g, b] = std::array::from_fn(|_| next(256));
        let a = if next(2) == 0 { 255 } else { next(256) };
        let tint = Some(u32::from_be_bytes([r, g, b, a]));
        for (nearest, color, radius) in [(false, None, 0.), (true, None, 0.), (false, tint, 6.), (false, None, 6.)] {
            let bytes = (0..480).flat_map(|_| {
                let alpha = if next(3) == 0 { next(256) } else { 255 };
                let limit = u64::from(alpha) + 1;
                [next(limit), next(limit), next(limit), alpha]
            }).collect();
            let picture = PictureBitmap::from_bgra(24, 20, 96, bytes).unwrap();
            let cut = clip(size, radius);
            compare_pixels(frame(-3., -3., 80., 70.), x, y, |layer, t| {
                layer.draw_image(&picture, cut.frame, t, nearest, color, (radius > 0.).then_some(cut)).unwrap();
            });
        }
    }
}

#[test]
fn translucent_fills_and_pictures_show_the_layer_below() {
    let base = clip([12., 4.], 0.);
    let mut layer = PictureLayer::covering(base.frame).unwrap();
    layer.fill_round(base, None, Affine::IDENTITY, BLUE).unwrap();
    layer.fill_round(clip([4.; 2], 0.), None, Affine::IDENTITY, [0., 0., 0.6, 0.6]).unwrap();
    let picture = PictureBitmap::from_bgra(4, 4, 16, [0, 100, 0, 200].repeat(16)).unwrap();
    layer.draw_image(&picture, frame(4., 0., 4., 4.), Affine::IDENTITY, false, None, None).unwrap();
    assert_eq!([1, 5, 9].map(|x| pixel(&layer, x, 0)), [[102, 0, 153, 255], [55, 100, 0, 255], [255, 0, 0, 255]]);
}

#[test]
fn stretched_pictures_mix_neighbors_and_tint_replaces_color() {
    let draw = |width, height, bytes, tint| {
        let picture = PictureBitmap::from_bgra(width, height, 4 * width, bytes).unwrap();
        let area = frame(0., 0., 4., 4.);
        let mut layer = PictureLayer::covering(area).unwrap();
        layer.draw_image(&picture, area, Affine::IDENTITY, false, tint, None).unwrap();
        layer
    };
    let across = draw(2, 4, [255, 255, 255, 255, 55, 55, 55, 255].repeat(4), None);
    let rows = || [vec![255; 16], [55, 55, 55, 255].repeat(4)].concat();
    let down = draw(4, 2, rows(), None);
    assert_eq!([0, 1, 2, 3].map(|x| pixel(&across, x, 1)[0]), [255, 230, 80, 55]);
    assert_eq!([0, 1, 2, 3].map(|y| pixel(&down, 1, y)[0]), [255, 230, 80, 55]);
    for (height, bytes) in [(2, rows()), (4, vec![255; 64])] {
        assert_eq!(draw(4, height, bytes, Some(0xff0000ff)).bgra(), [0, 0, 255, 255].repeat(16));
    }
}

#[test]
fn round_clips_cut_pictures_and_sublayers_equally() {
    let circle = clip([20.; 2], 10.);
    let mut photo = PictureLayer::covering(circle.frame).unwrap();
    let picture = PictureBitmap::from_bgra(20, 20, 80, vec![255; 1600]).unwrap();
    photo.draw_image(&picture, circle.frame, Affine::IDENTITY, false, None, Some(circle)).unwrap();
    let mut child = photo.empty();
    child.fill_round(clip([20.; 2], 0.), None, Affine::IDENTITY, WHITE).unwrap();
    child.keep_corners(circle, Affine::IDENTITY).unwrap();
    let mut group = photo.empty();
    group.composite(&child, 1.).unwrap();
    for layer in [photo, group] {
        for i in 0..400 {
            let distance = ((i % 20) as f64 - 9.5).hypot((i / 20) as f64 - 9.5) - 10.;
            let expected = (0.5 - distance).clamp(0., 1.) * 255.;
            assert!((f64::from(layer.bgra()[4 * i + 3]) - expected).abs() <= 0.6, "{i}");
        }
    }
}

#[test]
fn rotated_edges_follow_the_distance_to_the_rectangle() {
    let mut layer = PictureLayer::covering(frame(0., 0., 50., 40.)).unwrap();
    let rotation = Affine { a: 0.8, b: 0.6, c: -0.6, d: 0.8, tx: 19., ty: 3. };
    layer.fill_round(clip([30., 20.], 0.), None, rotation, RED).unwrap();
    for y in 0..40 {
        for x in 0..50 {
            let across = x as f64 - 24.5;
            let down = y as f64 - 19.5;
            let dx = (0.8 * across + 0.6 * down).abs() - 15.;
            let dy = (0.8 * down - 0.6 * across).abs() - 10.;
            let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.);
            let expected = (0.5 - distance).clamp(0., 1.) * 255.;
            assert!((f64::from(pixel(&layer, x, y)[3]) - expected).abs() <= 0.6, "{x} {y}");
        }
    }
}

#[test]
fn fractional_layer_edges_stay_inside_the_canvas() {
    for part in [0.2, 5. / 3., 8. / 11., 12. / 7.] {
        let mut layer = PictureLayer::covering(frame(-3., -3., 10., 10.)).unwrap();
        let t = Affine { tx: -3. + part, ty: -3. + part, ..Affine::IDENTITY };
        let color = loom_pixels::premultiplied([1., 0.6, 0.2, 0.7]);
        layer.fill_round(clip([50.; 2], 0.), None, t, color).unwrap();
        assert_eq!(layer.bgra().len(), 400);
        assert_eq!(pixel(&layer, 9, 9)[3], 179);
    }
}
