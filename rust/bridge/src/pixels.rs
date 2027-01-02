#![forbid(unsafe_code)]

mod effects;
pub(crate) mod cache;
#[cfg(test)]
mod flat;
pub(crate) mod ink;
mod pack;

use loom_pixels::{Clip, Image, Page};
use loom_render::shader_chain::within;

fn sizes<const COUNT: usize>(program: &mut &[f64]) -> Option<[usize; COUNT]> {
    let (numbers, rest) = program.split_first_chunk()?;
    *program = rest;
    let is_size = |&number: &f64| (0.0..1e15).contains(&number) && number.fract() == 0.0;
    numbers
        .iter()
        .all(is_size)
        .then(|| numbers.map(|number| number as usize))
}

pub(crate) fn draw(program: &[f64], bytes: &[u8], pixels: &mut [u8]) -> bool {
    drawn(program, bytes, pixels).is_some()
}

fn drawn(mut program: &[f64], mut bytes: &[u8], pixels: &mut [u8]) -> Option<()> {
    let [width, height, bytes_per_row, is_opaque] = sizes(&mut program)?;
    let [left, right, top, bottom, is_crisp, count] = sizes(&mut program)?;
    if is_opaque > 2 { return None; }
    let (program, mut sources) = program.split_at(program.len().checked_sub(count.checked_mul(4)?)?);
    let mut images = Vec::new();
    for _ in 0..count {
        let [width, height, bytes_per_row, length] = sizes(&mut sources)?;
        let (image, rest) = bytes.split_at_checked(length)?;
        images.push(Image::new(image, width, height, bytes_per_row)?);
        bytes = rest;
    }
    let whole = [left, right, top, bottom, is_crisp] == [0, width, 0, height, 0];
    if is_opaque == 2 {
        if !whole || !bytes.is_empty() { return None; }
        return loom_render::picture::PictureBitmap::draw_into(
            [width, height], bytes_per_row, true, program, &images, pixels,
        ).ok();
    }
    let page = Page {
        width,
        height,
        bytes_per_row,
        is_opaque: is_opaque == 1,
    };
    let full_page = whole && count == 0 && is_opaque == 0;
    match program.first() {
        Some(&pack::BGRA | &pack::RGBA | &pack::ALPHA) => {
            return full_page.then(|| pack::write(&page, program, bytes, pixels))?;
        }
        Some(&effects::IMAGE | &effects::SHADOW | &effects::BLOCK | &effects::MESH) => {
            return (full_page && bytes.is_empty()).then(|| effects::apply(&page, program, pixels))?;
        }
        _ => {}
    }
    let clip = Clip {
        columns: left..right,
        rows: top..bottom,
        mask: None,
        is_crisp: is_crisp == 1,
    };
    loom_pixels::draw(pixels, &page, program, &images, Some(&clip)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: [f64; 12] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    const LEFT: [f64; 5] = [0.0, 0.0, 0.0, 1.0, 1.0];
    const PAGE: [f64; 10] = [2.0, 1.0, 8.0, 0.0, 0.0, 2.0, 0.0, 1.0, 0.0, 0.0];
    const RED: [f64; 8] = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0];

    #[test]
    fn a_blur_cuts_its_rectangle_from_points_to_the_picture() {
        let mut pixels = [0., 0., 0., 0., 0.5, 0.25, 0., 0.5, 1., 1., 1., 1.];
        let look = LoomPixelBlur {
            radius: 0.,
            radius_y: 0.,
            within: [1., 0., 1., 1.],
            width: 3.,
            height: 1.,
            scale: 1.,
            has_rect: 1,
            extends_edges: 1,
            linear_light: 0,
            grayscale: 0,
        };
        assert!(look.apply(&mut pixels, 3, 1));
        assert_eq!(pixels.as_chunks::<4>().0, [[0.5, 0.25, 0., 0.5]; 3]);
    }

    fn red(page: &[f64]) -> Vec<f64> {
        [&page[..10], &RED, &PLACES, &LEFT, &page[10..]].concat()
    }

    #[test]
    fn opaque_pictures_initialize_padding_only_on_the_first_batch() {
        let mut page = [1., 2., 8., 2., 0., 1., 0., 2., 0., 0.];
        let mut pixels = [0; 16];
        assert!(draw(&page, &[], &mut pixels));
        assert_eq!(pixels, [0, 0, 0, 255].repeat(4).as_slice());
        pixels[7] = 7;
        page[3] = 1.;
        assert!(draw(&red(&page), &[], &mut pixels));
        assert_eq!(pixels[..8], [0, 0, 255, 255, 0, 0, 0, 7]);
        page[3] = 2.;
        page[5] = 0.;
        assert!(!draw(&page, &[], &mut pixels));
    }

    #[test]
    fn a_step_changes_only_its_own_pixels() {
        let mut pixels = [9; 8];
        assert!(draw(&red(&PAGE), &[], &mut pixels));
        assert_eq!(pixels, [0, 0, 255, 255, 9, 9, 9, 9]);
        let one_image = [&PAGE[..9], &[1.0, 1.0, 1.0, 4.0, 4.0]].concat();
        assert!(draw(&red(&one_image), &[1, 2, 3, 4], &mut pixels));
    }

    #[test]
    fn a_head_that_does_not_fit_is_refused() {
        let mut pixels = [9; 8];
        for (place, number) in [
            (0, 0.0),
            (0, 3.0),
            (0, -1.0),
            (1, 2.0),
            (1, f64::NAN),
            (2, 4.0),
            (2, 7.5),
            (2, 1e18),
            (3, 3.0),
            (4, -1.0),
            (9, 1.0),
            (9, 1e14),
        ] {
            let mut page = PAGE;
            page[place] = number;
            assert!(
                !draw(&red(&page), &[], &mut pixels),
                "{place} {number}"
            );
        }
        assert!(!draw(&red(&PAGE)[..30], &[], &mut pixels));
        assert!(!draw(&PAGE[..9], &[], &mut pixels));
        for image in [
            [1.0, 1.0, 4.0, 5.0],
            [2.0, 1.0, 4.0, 4.0],
            [1.0, 2.0, 4.0, 4.0],
        ] {
            let page = [&PAGE[..9], &[1.0], &image[..]].concat();
            assert!(!draw(&red(&page), &[1; 4], &mut pixels), "{image:?}");
        }
        assert_eq!(pixels, [9; 8]);
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomPixelBlur {
    radius: f32,
    radius_y: f32,
    within: [f32; 4],
    width: f64,
    height: f64,
    scale: f64,
    has_rect: u8,
    extends_edges: u8,
    linear_light: u8,
    grayscale: u8,
}

impl LoomPixelBlur {
    fn apply(self, pixels: &mut [f32], width: usize, height: usize) -> bool {
        let look = loom_pixels::Blur {
            radius: self.radius,
            radius_y: self.radius_y,
            within: (self.has_rect != 0)
                .then(|| within(self.within, [self.width, self.height]))
                .flatten(),
            extends_edges: self.extends_edges != 0,
            linear_light: self.linear_light != 0,
            size: [self.width, self.height],
            scale: self.scale,
        };
        loom_pixels::blur(pixels, width, height, &look)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomPixelSize {
    width: usize,
    height: usize,
}

const MAX_SIGMA: f32 = 16.;

impl LoomPixelSize {
    fn reduced(self, passes: &[LoomPixelBlur]) -> Self {
        let sigma = passes.iter().map(|p| p.radius.max(p.radius_y) * p.scale as f32).fold(0., f32::max);
        let mut factor = 1;
        while sigma / factor as f32 > MAX_SIGMA && self.width.min(self.height) / (factor * 2) >= 2 {
            factor *= 2;
        }
        Self { width: self.width / factor, height: self.height / factor }
    }

    fn mean(self, pixels: &[f32], to: Self) -> Vec<f32> {
        let (source, _) = pixels.as_chunks::<4>();
        let part = |at: usize, from: usize, to: usize| at * from / to..(at + 1) * from / to;
        let mut out = Vec::with_capacity(to.width * to.height * 4);
        for y in 0..to.height {
            let rows = part(y, self.height, to.height);
            for x in 0..to.width {
                let columns = part(x, self.width, to.width);
                let mut sum = [0.; 4];
                for row in rows.clone() {
                    for pixel in &source[row * self.width..][columns.clone()] {
                        sum.iter_mut().zip(pixel).for_each(|(sum, value)| *sum += value);
                    }
                }
                let count = (rows.len() * columns.len()) as f32;
                out.extend(sum.map(|sum| sum / count));
            }
        }
        out
    }
}

pub(crate) fn blur(
    bytes: &mut [u8],
    size: &mut LoomPixelSize,
    stride: usize,
    passes: &[LoomPixelBlur],
) -> bool {
    let LoomPixelSize { width, height } = *size;
    if let [pass] = passes && pass.grayscale == 1 {
        return stride <= isize::MAX as usize
            && loom_render::sampling::gray_bgra(bytes, [width, height], stride).is_ok();
    }
    if height == 0
        || width > 4096 * 4096 / height
        || stride > isize::MAX as usize
        || passes.len() > 8
    {
        return false;
    }
    let Some(mut pixels) = loom_pixels::floats(bytes, width, height, stride) else {
        return false;
    };
    let shown = size.reduced(passes);
    if shown != *size {
        pixels = size.mean(&pixels, shown);
    }
    for pass in passes {
        if pass.grayscale != 0 || !pass.apply(&mut pixels, shown.width, shown.height) {
            return false;
        }
    }
    *size = shown;
    loom_pixels::bytes_into(&pixels, &mut bytes[..pixels.len()])
}

#[cfg(test)]
mod blur_tests;
