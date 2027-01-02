use crate::{list::Error, sampling::bytes};
use loom_pixels::{Clip, Image, Page};

pub struct Surface {
    pub stride: usize,
    pub width: usize,
    pub reuses: bool,
}

impl Surface {
    pub fn plan(width: usize, height: usize, bits: isize, sharing_stride: bool) -> Option<Self> {
        let bytes = match bits {
            8 => 4,
            16 => 8,
            _ => return None,
        };
        if width == 0 || height == 0 || width > i32::MAX as usize / bytes {
            return None;
        }
        let stride = (width * bytes + 63) & !63;
        let total = stride.checked_mul(height)?;
        if total > isize::MAX as usize {
            return None;
        }
        let reuses = total < 32 << 10;
        let width = if sharing_stride && reuses { stride / bytes } else { width };
        Some(Self { stride, width, reuses })
    }
}

#[derive(Clone, Debug)]
pub struct PictureBitmap {
    width: usize,
    height: usize,
    stride: usize,
    pixels: Vec<u8>,
}

impl PictureBitmap {
    pub fn byte_count(size: [usize; 2]) -> Result<usize, Error> {
        if size.into_iter().any(|side| side > 8192) {
            return Err(Error::Limit);
        }
        bytes(size)
    }

    pub fn coverage(size: [usize; 2], even_odd: bool, program: &[f64]) -> Result<Vec<f32>, Error> {
        let mut values = vec![0.0; Self::byte_count(size)? / 4];
        loom_pixels::coverage(program, size[0], size[1], even_odd, &mut values)
            .map_err(|_| Error::Resource)?;
        Ok(values)
    }

    pub fn from_bgra(
        width: usize,
        height: usize,
        stride: usize,
        pixels: Vec<u8>,
    ) -> Result<Self, Error> {
        Self::byte_count([width, height])?;
        if height.checked_mul(stride) != Some(pixels.len()) || stride / 4 < width {
            return Err(Error::Index);
        }
        Ok(Self {
            width,
            height,
            stride,
            pixels,
        })
    }

    pub fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    pub fn stride(&self) -> usize {
        self.stride
    }

    pub fn bgra(&self) -> &[u8] {
        &self.pixels
    }

    pub fn image(&self) -> Image<'_> {
        Image::new(&self.pixels, self.width, self.height, self.stride)
            .expect("validated picture dimensions")
    }

    pub fn draw_into(
        size: [usize; 2],
        stride: usize,
        opaque: bool,
        program: &[f64],
        images: &[Image<'_>],
        cleared: &mut [u8],
    ) -> Result<(), Error> {
        let [width, height] = size;
        Self::byte_count(size)?;
        if stride < width * 4 || height.checked_mul(stride) != Some(cleared.len()) {
            return Err(Error::Index);
        }
        if opaque {
            for row in cleared.chunks_exact_mut(stride) {
                for alpha in row.iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
                }
            }
        }
        let page = Page {
            width,
            height,
            bytes_per_row: stride,
            is_opaque: opaque,
        };
        loom_pixels::draw(cleared, &page, program, images, None).map_err(|_| Error::Resource)
    }

    pub fn draw(
        size: [usize; 2],
        opaque: bool,
        program: &[f64],
        images: &[Image<'_>],
        clip: Option<&Clip<'_>>,
    ) -> Result<Self, Error> {
        let [width, height] = size;
        let mut pixels = vec![0; Self::byte_count(size)?];
        if opaque {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        let stride = width * 4;
        let mut bitmap = Self::from_bgra(width, height, stride, pixels)?;
        bitmap.apply(opaque, program, images, clip)?;
        Ok(bitmap)
    }

    pub fn painted(
        &self,
        opaque: bool,
        program: &[f64],
        images: &[Image<'_>],
        clip: &Clip<'_>,
    ) -> Result<Self, Error> {
        let mut next = self.clone();
        next.apply(opaque, program, images, Some(clip))?;
        Ok(next)
    }

    fn apply(
        &mut self,
        opaque: bool,
        program: &[f64],
        images: &[Image<'_>],
        clip: Option<&Clip<'_>>,
    ) -> Result<(), Error> {
        let page = Page {
            width: self.width,
            height: self.height,
            bytes_per_row: self.stride,
            is_opaque: opaque,
        };
        loom_pixels::draw(&mut self.pixels, &page, program, images, clip)
            .map_err(|_| Error::Resource)
    }
}

pub use loom_pixels::{Clip as PictureClip, Image as PictureImage};
