use super::*;

fn bitmap(width: usize, height: usize, padding: usize) -> Page {
    Page {
        width,
        height,
        bytes_per_row: width * 4 + padding,
        is_opaque: false,
    }
}

#[test]
fn scaled_radii_truncate_and_skip_invalid_or_empty_corners() {
    assert_eq!([3.7, 0., -2., 0.4].map(|r| side(r, 2.)), [Some(7), None, None, None]);
    assert_eq!(side(0.4, 3.), Some(1));
    assert_eq!(side(4096.9, 1.), Some(4096));
    for r in [4097., f64::INFINITY, f64::NAN, 1e9] {
        assert_eq!(side(r, 1.), None);
    }
}

#[test]
fn each_disc_faces_inward_and_leaves_the_middle_and_padding_untouched() {
    let page = bitmap(20, 12, 16);
    let mut pixels = vec![255; page.bytes_per_row * page.height];
    for corner in 0..4 {
        let mask = disc(corner, 5).unwrap();
        let outer = [0, 4, 20, 24][corner];
        assert_eq!(mask[outer], 0);
        assert_eq!(mask[24 - outer], 255);
    }
    apply(&page, &[IMAGE, 1., 5., 5., 5., 5., 1.], &mut pixels).unwrap();
    let alpha = |x: usize, y: usize| pixels[y * page.bytes_per_row + x * 4 + 3];
    for (x, y) in [(0, 0), (19, 0), (0, 11), (19, 11)] {
        assert_eq!(alpha(x, y), 0);
    }
    for (x, y) in [(10, 0), (0, 6), (19, 6), (10, 11), (10, 6)] {
        assert_eq!(alpha(x, y), 255);
    }
    for y in 0..12 {
        for x in 0..20 {
            assert_eq!(alpha(x, y), alpha(19 - x, y));
            assert_eq!(alpha(x, y), alpha(x, 11 - y));
        }
        assert_eq!(
            &pixels[y * page.bytes_per_row + 80..(y + 1) * page.bytes_per_row],
            &[255; 16]
        );
    }
}

#[test]
fn overlapping_discs_are_cropped_from_their_own_corner_in_order() {
    let page = bitmap(4, 3, 0);
    let mut pixels = [255; 48];
    apply(&page, &[IMAGE, 1., 9., 0., 0., 7., 1.], &mut pixels).unwrap();
    assert_eq!(pixels[3], 0);
    assert_eq!(pixels[47], 0);
    let mask: Vec<_> = (0..49).collect();
    pixels.fill(255);
    multiply(&page, &mut pixels, 3, 7, &mask);
    for y in 0..3 {
        for x in 0..4 {
            assert_eq!(pixels[(y * 4 + x) * 4], mask[(y + 4) * 7 + x + 3]);
        }
    }
    let mut pair = [200, 100, 50, 128, 255, 255, 255, 255];
    multiply(&bitmap(2, 1, 0), &mut pair, 0, 1, &[128]);
    assert_eq!(pair, [100, 50, 25, 64, 255, 255, 255, 255]);
}

#[test]
fn masks_are_shared_by_key_and_evicted_as_a_group() {
    let cache = Cache(Mutex::new(BTreeMap::new()));
    let first = cache.get(0, 2).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.get(0, 2).unwrap()));
    assert!(!Arc::ptr_eq(&first, &cache.get(1, 2).unwrap()));
    for n in 3..=65 {
        cache.get(0, n).unwrap();
    }
    assert_eq!(cache.0.lock().unwrap().len(), 1);
    assert!(cache.get(0, 0).is_none());
    assert_eq!(cache.0.lock().unwrap().len(), 1);
}

#[test]
fn malformed_effects_never_touch_the_destination() {
    let mut short = [255; 12];
    assert!(
        apply(
            &bitmap(2, 2, 0),
            &[IMAGE, 1., 1., 1., 1., 1., 1.],
            &mut short
        )
        .is_none()
    );
    assert_eq!(short, [255; 12]);
    let mut pixels = [255; 16];
    multiply(&bitmap(2, 2, 0), &mut pixels, 0, 2, &[0; 3]);
    let header = [2., 2., 8., 0., 0., 2., 0., 2., 0., 0.];
    let command = [&header[..], &[IMAGE, 1., 1., 1., 1., 1., 1.]].concat();
    assert!(!crate::pixels::draw(&command[..15], &[], &mut pixels));
    assert!(
        apply(
            &bitmap(2, 2, 0),
            &[SHADOW, 1., 1., 0., 1., 0., 1., f64::NAN],
            &mut pixels
        )
        .is_none()
    );
    assert_eq!(pixels, [255; 16]);
}

#[test]
fn image_effects_handle_plain_rounded_blurred_and_oversized_corners() {
    let page = bitmap(12, 12, 0);
    let solid = [255; 12 * 12 * 4];
    for (radius, kernel) in [(0., 1.), (4., 1.), (4., 3.), (1e9, 1.)] {
        let mut pixels = solid;
        apply(
            &page,
            &[IMAGE, 1., radius, radius, radius, radius, kernel],
            &mut pixels,
        )
        .unwrap();
        if radius == 4. {
            assert_eq!(pixels[3], 0);
            assert_eq!(pixels[(6 * 12 + 6) * 4 + 3], 255);
        } else {
            assert_eq!(pixels, solid);
        }
    }
}

#[test]
fn image_blurs_three_times_before_masking_and_keeps_row_padding() {
    let mut pixels = [0; 7 * 31];
    for row in pixels.chunks_exact_mut(31) {
        row[..4].fill(255);
        row[28..].fill(123);
    }
    let program = [
        7., 7., 31., 0., 0., 7., 0., 7., 0., 0., IMAGE, 2., 2., 0., 0., 0., 3.,
    ];
    assert!(crate::pixels::draw(&program, &[], &mut pixels));
    assert_eq!(&pixels[..4], &[0; 4]);
    for row in pixels.chunks_exact(31) {
        assert_eq!(&row[28..], &[123; 3]);
    }
    for (pixel, expected) in pixels[6 * 31..]
        .chunks_exact(4)
        .zip([123, 85, 38, 9, 0, 0, 0])
    {
        assert_eq!(pixel, &[expected; 4]);
    }
}

#[test]
fn invalid_image_kernels_leave_every_byte_untouched() {
    let original = [167; 64];
    for kernel in [-7., 0., 2., 3.5, 4294967296., f64::INFINITY, f64::NAN] {
        let mut pixels = original;
        assert!(
            apply(
                &bitmap(4, 4, 0),
                &[IMAGE, 1., 4., 4., 4., 4., kernel],
                &mut pixels
            )
            .is_none()
        );
        assert_eq!(pixels, original);
    }
}

#[test]
fn picture_corners_match_the_previous_swift_masks() {
    let sizes = [(19., 23.), (40., 40.), (23.5, 18.25)];
    let shapes = [
        [0., 0., 0., 0.],
        [1., 1., 1., 1.],
        [11., 11., 11., 11.],
        [2., 4., 7., 1.],
        [0., 0., 4., 8.],
        [3.5, 0.5, 2.25, 1.25],
        [0., 0., 20., 20.],
        [4., 4., 25., 19.],
        [25., 0., 9., 19.],
        [8., 10., 25., 30.],
    ];
    let colors = [[0, 0, 0, 255], [255; 4], [115, 77, 32, 128]];
    let mut recorded = 14_695_981_039_346_656_037u64;
    for scale in [1., 1.25, 1.5, 1.75, 2., 3.] {
        for (w, h) in sizes {
            let (width, height) = ((w * scale) as usize, (h * scale) as usize);
            let page = bitmap(width, height, (64 - width * 4 % 64) % 64);
            for radii in shapes {
                let [tl, tr, bl, br] = radii.map(|r| (r * scale) as usize);
                let overlaps = tl + tr > width || bl + br > width
                    || tl + bl > height || tr + br > height
                    || (tl + br).max(tr + bl) > width.max(height);
                let limit = if radii == [0.; 4] { 0 } else if overlaps { 2 } else { 1 };
                for color in colors {
                    let mut source = vec![0; page.bytes_per_row * height];
                    for row in source.chunks_exact_mut(page.bytes_per_row) {
                        for pixel in row[..width * 4].chunks_exact_mut(4) {
                            pixel.copy_from_slice(&color);
                        }
                    }
                    let mut expected = source.clone();
                    for (corner, radius) in [tl, tr, bl, br].into_iter().enumerate() {
                        if radius == 0 {
                            continue;
                        }
                        let alpha = disc(corner, radius).unwrap();
                        let mask: Vec<_> = alpha.iter().flat_map(|&a| [0, 0, 0, a]).collect();
                        let image = loom_pixels::Image::new(&mask, radius, radius, radius * 4).unwrap();
                        let pixels = radius as f64;
                        let side = pixels / scale;
                        let x = if corner % 2 == 0 { 0. } else { (width as f64 - pixels) / scale };
                        let y = if corner < 2 { (height as f64 - pixels) / scale } else { 0. };
                        let rect = [x, y, side, side];
                        let transform = [scale, 0., 0., -scale, 0., height as f64];
                        let inverse = [1. / scale, 0., 0., -1. / scale, 0., height as f64 / scale];
                        let frame = [x * scale, height as f64 - (y + side) * scale, (x + side) * scale, height as f64 - y * scale];
                        let program = [&[0., 4., 1., 3.][..], &transform, &inverse, &rect, &frame, &[0., 0.]].concat();
                        draw(&mut expected, &page, &program, &[image], None).unwrap();
                    }
                    for &byte in &expected {
                        recorded = (recorded ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
                    }
                    let mut actual = source;
                    apply(&page, &[IMAGE, scale, radii[0], radii[1], radii[2], radii[3], 1.], &mut actual).unwrap();
                    let delta = actual.iter().zip(&expected).map(|(&a, &b)| a.abs_diff(b)).max().unwrap();
                    assert!(delta <= limit, "{w}x{h} at {scale}, {radii:?}, overlapping={overlaps}: {delta} > {limit}");
                }
            }
        }
    }
    assert_eq!(recorded, 0x39d0a41c8caa1b1c, "recorded legacy Swift pictures");
}

fn mesh(size: [usize; 2], padding: usize, flip: f64, colors: &[u32]) -> Option<Vec<u8>> {
    let [width, height] = size;
    let row = width * 4 + padding;
    let page = [width, height, row, 0, 0, width, 0, height, 0, 0].map(|value| value as f64);
    let inks = colors.iter().flat_map(|ink| [16, 8, 0].map(|shift| f64::from(ink >> shift & 255) / 255.));
    let program: Vec<_> = page.into_iter().chain([MESH, flip]).chain(inks).collect();
    let mut pixels = vec![0; row * height];
    crate::pixels::draw(&program, &[], &mut pixels).then_some(pixels)
}

const WALLPAPER: [u32; 4] = [0x7FA381, 0xFFF5C5, 0x336F55, 0xFBE37D];

#[test]
fn a_wallpaper_mesh_has_the_same_pixels_each_time_it_is_drawn() {
    let places = [[0.8, 0.9], [0.35, 0.75], [0.2, 0.1], [0.65, 0.25]];
    for (size, colors) in [([32, 32], &WALLPAPER[..]), ([50, 30], &[0xDBDDBB, 0x6BA587]), ([7, 13], &WALLPAPER[..3])] {
        let inks = colors.iter().map(|ink| [16, 8, 0].map(|shift| (f64::from(ink >> shift & 255) / 255.) as f32));
        let stops: Vec<_> = places.into_iter().zip(inks).collect();
        let mut expected = vec![0; size[0] * size[1] * 4];
        Pixels::gradient(&mut expected, size, size[0] * 4, &stops, false, false);
        for _ in 0..2 {
            assert_eq!(mesh(size, 0, 0., colors).unwrap(), expected, "{size:?}");
        }
    }
    let first = mesh([16, 8], 0, 0., &WALLPAPER).unwrap();
    let reversed = [WALLPAPER[3], WALLPAPER[2], WALLPAPER[1], WALLPAPER[0]];
    assert_ne!(mesh([16, 8], 0, 0., &reversed).unwrap(), first);
    assert_ne!(mesh([8, 16], 0, 0., &WALLPAPER).unwrap(), first);
}

#[test]
fn a_flipped_mesh_reverses_its_rows_and_leaves_the_padding() {
    for colors in [WALLPAPER, [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00]] {
        let [plain, flipped] = [0., 1.].map(|flip| mesh([7, 13], 36, flip, &colors).unwrap());
        assert_ne!(plain, flipped);
        assert!(plain.chunks_exact(64).eq(flipped.chunks_exact(64).rev()));
        assert!(plain.chunks_exact(64).all(|row| row[28..] == [0; 36]));
    }
}

#[test]
fn a_mesh_of_equal_colors_is_that_color_and_of_none_is_black() {
    let near = |pixel: &[u8]| pixel.iter().zip([0x99, 0x66, 0x33, 255]).all(|(&a, b)| a.abs_diff(b) <= 1);
    assert!(mesh([8, 8], 0, 0., &[0x336699; 4]).unwrap().chunks_exact(4).all(near));
    assert_eq!(mesh([4, 4], 0, 0., &[]).unwrap(), [0, 0, 0, 255].repeat(16));
}

#[test]
fn a_mesh_takes_up_to_four_whole_colors() {
    let page = bitmap(2, 1, 0);
    let mut pixels = [9; 8];
    for program in [
        [&[MESH, 0.][..], &[1.; 15]].concat(),
        vec![MESH, 0., 1., 1.],
        vec![MESH, 2., 1., 1., 1.],
        vec![MESH],
    ] {
        assert_eq!(apply(&page, &program, &mut pixels), None, "{program:?}");
    }
    assert_eq!(pixels, [9; 8]);
    apply(&page, &[&[MESH, 0.][..], &[7., -7., 1.].repeat(4)].concat(), &mut pixels).unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().all(|&[_, green, red, _]| green == 0 && red >= 254));
}

#[test]
fn wallpaper_previews_keep_their_pixel_digests() {
    let theme = [0xDBDDBB, 0x6BA587, 0xD5D88D, 0x88B884];
    for (size, colors, expected) in [
        ([32, 32], &WALLPAPER[..], 0xe9c912b9c49d7172),
        ([50, 30], &theme[..], 0x24c48b43f94faeb5),
        ([7, 13], &WALLPAPER[..3], 0x714b6f3fb61dbd59),
    ] {
        let pixels = mesh(size, 0, 0., colors).unwrap();
        assert_eq!(pixels.len(), size[0] * size[1] * 4);
        let digest = pixels.iter().fold(0xcbf29ce484222325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        assert_eq!(digest, expected, "{size:?} {digest:x}");
    }
}
