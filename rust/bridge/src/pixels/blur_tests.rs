use super::*;
use crate::{DONE, REFUSED, border::loom_pixels_blur};

fn run(
    bytes: &mut [u8],
    width: usize,
    height: usize,
    stride: usize,
    passes: &[LoomPixelBlur],
) -> u32 {
    loom_pixels_blur(
        bytes.as_mut_ptr(),
        bytes.len(),
        width,
        height,
        stride,
        passes.as_ptr(),
        passes.len(),
    )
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
