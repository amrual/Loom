use loom_pixels::box_blur;

#[test]
fn reduced_blur_matches_the_separate_output_buffer() {
    for ([w, h], [width, height], linear, expected) in [
        ([7, 5], [3, 3], true, &[
            116u8, 137, 133, 255, 136, 130, 132, 255, 134, 134, 143, 255,
            137, 140, 161, 255, 137, 144, 143, 255, 129, 149, 140, 255,
            155, 132, 178, 255, 136, 153, 153, 255, 129, 168, 139, 255,
        ][..]),
        ([8, 6], [4, 2], false, &[
            112, 127, 91, 255, 113, 107, 115, 255, 113, 108, 138, 255, 114, 129, 142, 255,
            115, 151, 113, 255, 116, 133, 136, 255, 116, 109, 149, 255, 117, 110, 132, 255,
        ][..]),
    ] {
        let input: Vec<u8> = (0..w * h).flat_map(|i| [(i * 43) as u8, (i * 29) as u8, (i * 17) as u8, 255]).collect();
        let look = loom_pixels::Blur {
            radius: 0.8,
            radius_y: 1.2,
            within: None,
            extends_edges: true,
            linear_light: linear,
            size: [width as f64, height as f64],
            scale: 1.,
        };
        let blurred = loom_pixels::blur_reduced(&input, [w, h], [width, height], look).unwrap();
        assert_eq!(blurred, expected);
    }
}

#[test]
fn edge_extend_single_pass_matches_clamped_corner_average() {
    let width = 2;
    let height = 2;
    let bytes_per_row = 8;
    let mut pixels: [u8; 16] = [
        90, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0,
    ];
    box_blur(&mut pixels, width, height, bytes_per_row, 3, 1);
    assert_eq!(pixels[0], 40);
    assert_eq!(pixels[4], 20);
    assert_eq!(pixels[8], 20);
    assert_eq!(pixels[12], 10);
}

#[test]
fn invalid_input_leaves_pixels_unchanged() {
    let original: Vec<u8> = (0..48).collect();
    for (width, height, stride, kernel, passes) in [
        (0, 3, 16, 5, 3),
        (usize::MAX, 3, 16, 5, 3),
        (4, 0, 16, 5, 3),
        (4, usize::MAX, 16, 5, 3),
        (4, 3, 15, 5, 3),
        (4, 3, 16, 2, 3),
        (4, 3, 16, (-7_isize) as usize, 3),
        (4, 3, 16, 5, 0),
        (4, 3, 16, 5, usize::MAX),
        (4, 4, 16, 5, 3),
        (3, 3, 17, 5, 3),
    ] {
        let mut pixels = original.clone();
        box_blur(&mut pixels, width, height, stride, kernel, passes);
        assert_eq!(pixels, original, "{width} {height} {stride} {kernel} {passes}");
    }
    let mut empty = Vec::new();
    box_blur(&mut empty, 1, 1, 4, 3, 3);
    assert!(empty.is_empty());
}
