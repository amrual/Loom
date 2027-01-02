use super::*;
use crate::{DONE, REFUSED, border::loom_pixels_blur};

fn run(
    bytes: &mut [u8],
    width: usize,
    height: usize,
    stride: usize,
    passes: &[LoomPixelBlur],
) -> u32 {
    let mut size = LoomPixelSize { width, height };
    loom_pixels_blur(bytes.as_mut_ptr(), bytes.len(), Some(&mut size), stride, passes.as_ptr(), passes.len())
}

#[test]
fn a_wide_blur_halves_the_picture_until_the_radius_or_the_smaller_side_stops_it() {
    let pass = |radius, scale| LoomPixelBlur { radius, scale, width: 64., height: 16., extends_edges: 1, ..Default::default() };
    for (height, radius, scale, factor) in [(16, 16., 1., 1), (16, 16., 2., 2), (16, 100., 1., 8), (3, 100., 1., 1)] {
        let mut bytes = [200, 100, 50, 255].repeat(64 * height);
        let mut size = LoomPixelSize { width: 64, height };
        let passes = [LoomPixelBlur { radius: 0., radius_y: radius, ..pass(0., scale) }, pass(0., scale)];
        let state = loom_pixels_blur(bytes.as_mut_ptr(), bytes.len(), Some(&mut size), 256, passes.as_ptr(), passes.len());
        assert_eq!((state, size), (DONE, LoomPixelSize { width: 64 / factor, height: height / factor }));
        assert_eq!(bytes[..size.width * size.height * 4], [200, 100, 50, 255].repeat(size.width * size.height));
    }
    let size = LoomPixelSize { width: 5, height: 2 };
    let row = [0., 1., 2., 3., 4.].map(|v| [v; 4]).concat();
    assert_eq!(size.mean(&[row.clone(), row].concat(), LoomPixelSize { width: 2, height: 1 }), [0.5, 0.5, 0.5, 0.5, 3., 3., 3., 3.]);
}

#[test]
fn grayscale_preserves_padding_and_rejects_incomplete_rows_before_writing() {
    let gray = LoomPixelBlur { grayscale: 1, ..Default::default() };
    let input = [0, 0, 128, 128, 1, 2, 3, 4, 0, 255, 0, 255];
    let mut bytes = input;
    for (w, h, stride) in [(2, 2, 8), (2, 1, 4), (0, 1, 4), (1, 0, 4), (1, 1, usize::MAX), (usize::MAX, 1, 4)] {
        assert_eq!(run(&mut bytes, w, h, stride, &[gray]), REFUSED);
        assert_eq!(bytes, input);
    }
    assert_eq!(run(&mut bytes, 1, 2, 8, &[gray, gray]), REFUSED);
    assert_eq!(bytes, input);
    assert_eq!(run(&mut bytes, 1, 2, 8, &[gray]), DONE);
    assert_eq!(bytes, [65, 65, 65, 128, 1, 2, 3, 4, 220, 220, 220, 255]);
}

#[test]
fn padded_rows_become_tight_rgba_without_needing_last_row_padding() {
    let source = [64, 32, 16, 128, 255, 255, 255, 255, 0, 8, 4, 32];
    let mut bytes = source;
    assert_eq!(run(&mut bytes, 1, 2, 8, &[]), DONE);
    assert_eq!(&bytes[..8], &[64, 32, 16, 128, 0, 8, 4, 32]);
    assert_eq!(&bytes[8..], &source[8..]);
    let mut short = source;
    assert_eq!(run(&mut short[..11], 1, 2, 8, &[]), REFUSED);
    assert_eq!(short, source);
}

#[test]
fn invalid_dimensions_and_strides_leave_the_input_alone() {
    for (width, height, stride) in [
        (0, 1, 0),
        (isize::MAX as usize, 2, 4),
        (1, 2, 3),
        (1, 1, usize::MAX),
        (1, 2, isize::MAX as usize),
        (1, 0, 4),
        (4096, 4097, 16384),
    ] {
        let mut bytes = [71; 8];
        assert_eq!(run(&mut bytes, width, height, stride, &[]), REFUSED);
        assert_eq!(bytes, [71; 8]);
    }
}

#[test]
fn linear_light_blurs_premultiplied_color_without_changing_alpha() {
    let pass = LoomPixelBlur {
        radius: 1.,
        width: 2.,
        height: 1.,
        scale: 1.,
        extends_edges: 1,
        ..Default::default()
    };
    let mut gamma = [0.5, 0.5, 0.5, 0.5, 0., 0., 0., 0.5];
    let mut linear = gamma;
    assert!(pass.apply(&mut gamma, 2, 1));
    assert!(
        LoomPixelBlur {
            linear_light: 1,
            ..pass
        }
        .apply(&mut linear, 2, 1)
    );
    assert!(linear[4] > gamma[4]);
    for i in [3, 7] {
        assert!((linear[i] - gamma[i]).abs() <= 1e-6);
    }
}

#[test]
fn a_chain_rounds_only_after_the_last_pass() {
    let first = LoomPixelBlur {
        radius: 0.7,
        width: 3.,
        height: 1.,
        scale: 1.,
        extends_edges: 1,
        ..Default::default()
    };
    let second = LoomPixelBlur {
        radius: 1.2,
        linear_light: 1,
        ..first
    };
    let source = [0, 0, 0, 255, 254, 43, 26, 255, 10, 81, 200, 255];
    let mut expected = loom_pixels::floats(&source, 3, 1, 12).unwrap();
    assert!(first.apply(&mut expected, 3, 1));
    assert!(second.apply(&mut expected, 3, 1));
    let mut together = source;
    assert_eq!(run(&mut together, 3, 1, 12, &[first, second]), DONE);
    assert_eq!(together.as_slice(), loom_pixels::bytes(&expected));
    let mut separate = source;
    for pass in [first, second] {
        assert_eq!(run(&mut separate, 3, 1, 12, &[pass]), DONE);
    }
    assert_ne!(together, separate);
    let mut reversed = source;
    assert_eq!(run(&mut reversed, 3, 1, 12, &[second, first]), DONE);
    assert_ne!(together, reversed);
    let mut limit = source;
    assert_eq!(run(&mut limit, 3, 1, 12, &[first; 9]), REFUSED);
    assert_eq!(limit, source);
    assert_eq!(run(&mut limit, 3, 1, 12, &[first; 8]), DONE);
}

#[test]
fn grayscale_keeps_both_rows_of_padding_and_the_original() {
    let input = [0, 0, 128, 128, 1, 2, 3, 4, 0, 255, 0, 255, 5, 6, 7, 8];
    let mut pixels = input;
    let gray = LoomPixelBlur { grayscale: 1, ..Default::default() };
    assert_eq!(run(&mut pixels, 1, 2, 8, &[gray]), DONE);
    assert_eq!(pixels, [65, 65, 65, 128, 1, 2, 3, 4, 220, 220, 220, 255, 5, 6, 7, 8]);
    assert_eq!(input, [0, 0, 128, 128, 1, 2, 3, 4, 0, 255, 0, 255, 5, 6, 7, 8]);
}

#[test]
fn linear_blur_rounds_to_the_recorded_color_bytes() {
    for (linear_light, expected) in [(0, 38), (1, 75)] {
        let mut pixels = [128, 128, 128, 128, 0, 0, 0, 128];
        let pass = LoomPixelBlur {
            radius: 1.,
            width: 2.,
            height: 1.,
            scale: 1.,
            extends_edges: 1,
            linear_light,
            ..Default::default()
        };
        assert_eq!(run(&mut pixels, 2, 1, 8, &[pass]), DONE);
        assert_eq!(pixels[4], expected);
        assert_eq!([pixels[3], pixels[7]], [128; 2]);
    }
}

#[test]
fn zero_radius_extends_the_selected_pixel_in_pass_order() {
    let middle = LoomPixelBlur {
        within: [1., 0., 1., 1.],
        width: 3.,
        height: 1.,
        scale: 1.,
        has_rect: 1,
        extends_edges: 1,
        ..Default::default()
    };
    let mut pixels = [0, 0, 0, 0, 128, 64, 0, 128, 255, 255, 255, 255];
    assert_eq!(run(&mut pixels, 3, 1, 12, &[middle]), DONE);
    assert_eq!(pixels, [128, 64, 0, 128, 128, 64, 0, 128, 128, 64, 0, 128]);

    let right = LoomPixelBlur { width: 2., ..middle };
    let left = LoomPixelBlur { within: [0., 0., 1., 1.], ..right };
    for (passes, expected) in [
        ([left, right], [12, 0, 0, 255, 12, 0, 0, 255]),
        ([right, left], [0, 30, 0, 255, 0, 30, 0, 255]),
    ] {
        let mut pair = [12, 0, 0, 255, 0, 30, 0, 255];
        assert_eq!(run(&mut pair, 2, 1, 8, &passes), DONE);
        assert_eq!(pair, expected);
    }
}
