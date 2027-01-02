use super::paint::Bounds;
use crate::picture::{PictureBitmap, Surface};

const INLINE: u8 = 0;
const COMPACT: u8 = 1;
const ORIGIN: u8 = 2;
const LIVE: u8 = 3;
const FULL: u8 = 4;
const CROP: u8 = 5;
const CANVAS: u8 = 6;
const STREAM: u8 = 7;
const TALL: u8 = 8;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub frame: Bounds,
    pub ink: Bounds,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub image_scale: f64,
    pub leading: f64,
    pub top: f64,
    pub trailing: f64,
    pub bottom: f64,
    pub outset_x: f64,
    pub outset_y: f64,
    pub kind: u8,
    pub align: u8,
    pub mode: u8,
    pub hosted: bool,
    pub smooth: bool,
    pub fractional: bool,
    pub wrapped: bool,
    pub measured: bool,
    pub piece: bool,
    pub direct: bool,
    pub shown: bool,
    pub only: bool,
    pub spoiler: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Image {
    pub frame: Bounds,
    pub x: f64,
    pub y: f64,
    pub crop_x: usize,
    pub crop_y: usize,
    pub mode: u8,
    pub needs_ink: bool,
    pub reuses: bool,
}

impl Placement {
    pub fn place(self) -> Image {
        let mut result = Image::default();
        match self.kind {
            INLINE => {
                result.frame = self.frame.image(
                    [self.width as usize, self.height as usize],
                    self.image_scale,
                    self.scale,
                    self.shown,
                    self.only,
                    self.spoiler,
                );
            }
            COMPACT => self.compact(&mut result),
            ORIGIN => self.origin(&mut result),
            LIVE => self.live(&mut result),
            FULL | CROP | CANVAS => self.raster(&mut result),
            STREAM => self.stream(&mut result),
            TALL => {
                let [width, height] = self.pixels();
                if height > 8192.
                    && (1. ..=8192.).contains(&width)
                    && height <= (16777216. / width).floor()
                {
                    result.frame = Bounds {
                        width,
                        height,
                        ..Bounds::default()
                    };
                }
            }
            _ => {}
        }
        result
    }

    fn compact(&self, out: &mut Image) {
        out.frame = self.frame;
        if self.hosted || !matches!(self.align, 0 | 2) {
            return;
        }
        let side = if self.align == 0 {
            self.leading
        } else {
            self.trailing
        };
        let width = self.frame.width;
        if (!self.wrapped && width < (side + self.width + self.outset_x).ceil() + 1.)
            || width - (self.leading + self.trailing) < self.width - 0.5
        {
            return;
        }
        let pad = if self.smooth {
            0.4 / self.scale.max(1.)
        } else {
            0.
        };
        let left = self.ink.x;
        let right = left + self.ink.width;
        if !self.measured {
            out.needs_ink = true;
        }
        let safe = if !self.measured {
            side >= self.outset_x
        } else if self.align == 0 {
            side + left >= pad
        } else {
            side + (self.width - right) >= pad
        };
        if !safe {
            return;
        }
        let fits = self.align == 0 && self.wrapped && self.measured && right + pad <= self.width;
        let extent = if self.align == 0 {
            side + self.width.max(right)
        } else {
            side + self.width + (-left).max(0.)
        };
        let compact = (extent + if fits { 0. } else { self.outset_x }).ceil();
        if compact + if fits { 0. } else { 1. } <= width {
            out.frame.width = compact;
            out.mode = if self.align == 0 { 1 } else { 2 };
        }
    }

    fn origin(&self, out: &mut Image) {
        let width = self.frame.width - (self.leading + self.trailing);
        let height = self.frame.height - (self.top + self.bottom);
        let spare = width.abs() - self.width;
        let dx = match self.align {
            1 if self.fractional && !self.hosted => spare / 2.,
            1 => (spare / 2.).round(),
            2 => spare,
            _ => 0.,
        };
        out.x = self.leading + width.min(0.) + dx.max(0.);
        out.y = self.top + height.min(0.) + ((height.abs() - self.height) / 2.).round().max(0.);
    }

    fn live(&self, out: &mut Image) {
        self.origin(out);
        let (ox, oy) = (self.outset_x, self.outset_y);
        let bounds = Bounds {
            x: self.frame.x - ox,
            y: self.frame.y - oy,
            width: self.frame.width + 2. * ox,
            height: self.frame.height + 2. * oy,
        };
        let (mut left, mut top) = (out.x, out.y);
        let (mut right, mut bottom) = (left + self.width, top + self.height);
        if self.ink.width > 0. && self.ink.height > 0. {
            let (x, y) = (left + self.ink.x, top + self.ink.y);
            let (r, b) = (x + self.ink.width, y + self.ink.height);
            if self.piece {
                (left, top, right, bottom) = (x, y, r, b);
            } else {
                (left, top, right, bottom) = (left.min(x), top.min(y), right.max(r), bottom.max(b));
            }
        }
        let x = (left - ox).floor().max(bounds.x);
        let y = (top - oy).floor().max(bounds.y);
        let width = (right + ox).ceil().min(bounds.x + bounds.width) - x;
        let height = (bottom + oy).ceil().min(bounds.y + bounds.height) - y;
        out.frame = if width > 0. && height > 0. {
            Bounds {
                x,
                y,
                width,
                height,
            }
        } else {
            bounds
        };
    }

    fn pixels(&self) -> [f64; 2] {
        [
            (self.frame.width * self.scale).ceil() + (self.outset_x * 2. * self.scale).trunc(),
            (self.frame.height * self.scale).ceil() + (self.outset_y * 2. * self.scale).trunc(),
        ]
    }

    fn raster(&self, out: &mut Image) {
        let [mut width, height] = self.pixels();
        let raw_width = (self.frame.width * self.scale).ceil();
        if self.mode != 0 && self.kind != CANVAS {
            width = raw_width;
        }
        if !(raw_width >= 1. && (self.frame.height * self.scale).ceil() >= 1.)
            || PictureBitmap::byte_count([width as usize, height as usize]).is_err()
        {
            return;
        }
        self.origin(out);
        let x = if self.mode == 0 { self.outset_x } else { 0. };
        out.frame = Bounds {
            x,
            y: self.outset_y,
            width: if self.mode == 0 { width } else { raw_width },
            height,
        };
        if self.kind == FULL {
            return;
        }
        out.reuses = Surface::plan(out.frame.width as usize, height as usize, 8, true)
            .is_some_and(|surface| surface.reuses);
        if self.kind != CROP || !out.reuses {
            return;
        }
        let compact = self.mode != 0;
        if (compact || self.direct && self.frame.width - self.width <= 12.)
            && self.frame.height - self.height <= 12.
            && self.outset_x == 2.
            && self.outset_y == 3.
        {
            return;
        }
        if !self.measured {
            out.needs_ink = true;
            return;
        }
        if self.ink.width <= 0. || self.ink.height <= 0. {
            return;
        }
        let pad = if self.smooth { 4. } else { 3. };
        let bounds = |at: f64, edge: f64, start: f64, span: f64| {
            [
                (start + at + edge) * self.scale,
                (start + span + at + edge) * self.scale,
            ]
        };
        let horizontal = if compact {
            [0., width]
        } else {
            bounds(out.x, x, self.ink.x, self.ink.width)
        };
        let vertical = bounds(out.y, self.outset_y, self.ink.y, self.ink.height);
        if let Some([x, y]) = margins([width, height], horizontal, vertical, pad) {
            out.crop_x = x;
            out.crop_y = y;
        }
    }

    fn stream(&self, out: &mut Image) {
        let [width, height] = self.pixels();
        if !(self.frame.width > 0. && self.frame.height > 0. && self.scale > 0.)
            || PictureBitmap::byte_count([width as usize, height as usize]).is_err()
        {
            return;
        }
        let edge = if self.mode == 0 {
            self.outset_x * 2.
        } else {
            0.
        };
        let spare = self.width * self.scale - ((self.frame.width + edge) * self.scale).ceil();
        let x = match self.mode {
            1 => 0.,
            2 => spare,
            _ => spare / 2.,
        };
        let y = (self.height * self.scale - height) / 2.;
        if x == x.round() && y == y.round() {
            out.frame = Bounds {
                x: x / self.scale,
                y: y / self.scale,
                width,
                height,
            };
        }
    }
}

fn ink_span([start, end]: [f64; 2], pad: f64) -> std::ops::Range<f64> {
    start.floor() - pad..end.ceil() + pad
}

fn margin(side: f64, edges: [f64; 2], pad: f64) -> Option<usize> {
    let span = ink_span(edges, pad);
    let free = span.start.min(side - span.end).max(0.);
    (side > 2. * free).then_some(free as usize)
}

fn margins(
    [width, height]: [f64; 2],
    horizontal: [f64; 2],
    vertical: [f64; 2],
    pad: f64,
) -> Option<[usize; 2]> {
    let x = margin(width, horizontal, pad)?;
    let y = margin(height, vertical, pad)?;
    (x > 0 || y > 0).then_some([x, y])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partly_covered_pixels_count_on_both_sides_of_zero() {
        let span = ink_span([-1.25, 4.1], 2.);
        assert_eq!(span, -4. ..7.);
        assert_eq!(span.end - span.start, 11.);
        let full = ink_span([3., 5.], 0.);
        assert_eq!(full.end - full.start, 2.);
    }

    #[test]
    fn margin_is_the_smaller_free_side_so_the_crop_stays_centred() {
        assert_eq!(margin(100., [10., 60.], 3.), Some(7));
        assert_eq!(margin(100., [30., 90.], 3.), Some(7));
        assert_eq!(margin(100., [-5., 60.], 0.), Some(0));
        assert_eq!(margin(100., [30., 120.], 0.), Some(0));
    }

    #[test]
    fn margin_never_removes_the_whole_side() {
        assert_eq!(margin(10., [5., 5.], 0.), None);
        assert_eq!(margin(10., [5., 5.], 1.), Some(4));
        assert_eq!(margin(0., [0., 0.], 0.), None);
    }

    #[test]
    fn margins_need_one_side_to_crop() {
        assert_eq!(
            margins([100., 50.], [0., 100.], [20., 30.], 0.),
            Some([0, 20])
        );
        assert_eq!(margins([100., 50.], [0., 100.], [0., 50.], 0.), None);
        assert_eq!(margins([100., 50.], [50., 50.], [10., 40.], 0.), None);
    }

    fn label(kind: u8) -> Placement {
        Placement {
            kind,
            frame: Bounds {
                width: 100.,
                height: 20.,
                ..Default::default()
            },
            width: 35.,
            height: 16.,
            scale: 2.,
            outset_x: 2.,
            outset_y: 3.,
            ..Default::default()
        }
    }

    #[test]
    fn compact_text_keeps_overhang_and_wrapped_edges() {
        let mut p = label(COMPACT);
        assert!(p.place().needs_ink);
        assert_eq!(p.place().mode, 0);
        p.measured = true;
        p.ink = Bounds {
            x: 0.,
            width: 36.2,
            ..Default::default()
        };
        assert_eq!((p.place().mode, p.place().frame.width), (1, 39.));
        p.smooth = true;
        assert_eq!(p.place().mode, 0);
        p.leading = 1.;
        p.wrapped = true;
        p.ink.width = 34.;
        assert_eq!(p.place().frame.width, 36.);
        p.align = 2;
        p.ink.x = -1.5;
        assert_eq!((p.place().mode, p.place().frame.width), (2, 39.));
        p.hosted = true;
        assert_eq!(p.place().mode, 0);
        assert!(!p.place().needs_ink);
    }

    #[test]
    fn centered_and_live_piece_origins_match_their_pixels() {
        let mut p = label(LIVE);
        p.align = 1;
        p.fractional = true;
        p.piece = true;
        p.ink = Bounds {
            x: -1.,
            y: -3.,
            width: 22.,
            height: 24.,
        };
        let live = p.place();
        assert_eq!((live.x, live.y), (32.5, 2.));
        assert_eq!(
            live.frame,
            Bounds {
                x: 29.,
                y: -3.,
                width: 27.,
                height: 26.
            }
        );
        p.hosted = true;
        assert_eq!(p.place().x, 33.);
        p.ink.x = 250.;
        assert_eq!(
            p.place().frame,
            Bounds {
                x: -2.,
                y: -3.,
                width: 104.,
                height: 26.
            }
        );
    }

    #[test]
    fn crops_are_symmetric_and_skip_large_surfaces() {
        let mut p = label(CROP);
        p.frame.width = 64.;
        p.align = 1;
        p.measured = true;
        p.ink = Bounds {
            x: 1.,
            y: 1.,
            width: 32.,
            height: 14.,
        };
        assert!(p.place().reuses);
        assert_eq!((p.place().crop_x, p.place().crop_y), (33, 9));
        p.smooth = true;
        assert_eq!((p.place().crop_x, p.place().crop_y), (32, 8));
        p.frame.width = 200.;
        assert!(!p.place().reuses);
        p.measured = false;
        assert!(!p.place().needs_ink);
        assert_eq!(p.place().crop_x, 0);
        p.frame.width = 4093.;
        assert_eq!(p.place().frame.width, 0.);
        p.mode = 1;
        assert_eq!(p.place().frame.width, 8186.);
        p.kind = CANVAS;
        assert_eq!(p.place().frame.width, 0.);
        p.frame.width = 2500.;
        p.frame.height = 2500.;
        assert_eq!(p.place().frame.width, 0.);
        p.frame.width = f64::NAN;
        assert_eq!(p.place().frame.width, 0.);
    }

    #[test]
    fn bands_require_whole_pixel_placement_and_tall_text_respects_the_pixel_limit() {
        let mut p = label(STREAM);
        p.width = 107.;
        p.height = 20.;
        assert_eq!((p.place().frame.x, p.place().frame.y), (1.5, -3.));
        p.width = 106.5;
        assert_eq!(p.place().frame.width, 0.);
        p.mode = 2;
        assert_eq!(p.place().frame.x, 6.5);
        p.kind = TALL;
        p.frame.height = 4094.;
        assert_eq!(p.place().frame.height, 8200.);
        p.frame.width = 2048.;
        assert_eq!(p.place().frame.height, 0.);
    }
}
