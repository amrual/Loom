use std::{array, mem, ops::Range};

pub const LANES: usize = 8;
const WHOLE_FLOATS: f32 = 12_582_912.;
pub const LEVEL: f32 = 1. / 255.;

pub type Lane = [f32; LANES];
pub type Colors = [Lane; 4];

struct Axis {
    cells: Vec<[usize; 2]>,
    weights: Vec<[f32; 2]>,
}

impl Axis {
    fn new(range: Range<i64>, scale: f32, start: f32, count: usize) -> Self {
        let last = (count as f32).next_down();
        let (cells, weights) = range
            .map(|at| {
                let at = (at as f32 + 0.5) * scale + start;
                let first = at - 0.5;
                let far = (at + 0.5) - (at + 0.5).floor();
                ([first, first + 1.].map(|cell| cell.max(0.).min(last) as usize), [1. - far, far])
            })
            .unzip();
        Self { cells, weights }
    }
}

#[derive(Default)]
struct Line {
    row: Option<usize>,
    opaque: bool,
    colors: Vec<[Colors; 2]>,
}

impl Line {
    fn read(&mut self, pixels: &[[u8; 4]], row: usize, cells: &[[usize; 2]]) {
        if self.row.replace(row) == Some(row) {
            return;
        }
        let mut alpha = 255;
        self.colors.clear();
        self.colors.extend(cells.chunks(LANES).map(|cells| {
            let mut sides = [[0; LANES]; 2];
            for (lane, cells) in cells.iter().enumerate() {
                for (side, cell) in sides.iter_mut().zip(cells) {
                    let pixel = pixels[*cell];
                    alpha &= pixel[3];
                    side[lane] = u32::from_le_bytes(pixel);
                }
            }
            array::from_fn(|side| array::from_fn(|channel| color(&sides[side], channel)))
        }));
        self.opaque = alpha == 255;
    }
}

#[inline(always)]
fn color(pixels: &[u32; LANES], channel: usize) -> Lane {
    array::from_fn(|i| (pixels[i] >> (channel * 8) & 255) as f32 * LEVEL)
}

#[inline(always)]
fn weights(across: &[Lane; 2], [d0, d1]: [f32; 2]) -> [Lane; 4] {
    [
        array::from_fn(|i| across[0][i] * d0),
        array::from_fn(|i| across[1][i] * d0),
        array::from_fn(|i| across[0][i] * d1),
        array::from_fn(|i| across[1][i] * d1),
    ]
}

#[inline(always)]
fn pack_into(mixed: &mut [u32; LANES], values: &Lane, shift: u32) {
    for i in 0..LANES {
        let color = values[i].max(0.).min(1.);
        mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << shift;
    }
}

#[inline(always)]
fn blend_channel(mixed: &mut [u32; LANES], over: &Lane, under: &[u32; LANES], clear: &Lane, channel: usize) {
    let base = color(under, channel);
    let shift = (channel * 8) as u32;
    for i in 0..LANES {
        let color = (base[i] * clear[i] + over[i]).max(0.).min(1.);
        mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << shift;
    }
}

#[inline(always)]
fn finish_blend(pixels: &mut [[u8; 4]; LANES], mut sample: impl FnMut(usize) -> Lane) {
    let under = array::from_fn(|i| u32::from_le_bytes(pixels[i]));
    let is_clear = under.iter().fold(0u32, |acc, &v| acc | v) == 0;
    let mut mixed = [0; LANES];
    if is_clear {
        for channel in 0..4 {
            let over = sample(channel);
            pack_into(&mut mixed, &over, (channel * 8) as u32);
        }
    } else {
        let alpha = sample(3);
        let clear: Lane = array::from_fn(|i| 1. - alpha[i]);
        blend_channel(&mut mixed, &alpha, &under, &clear, 3);
        for channel in 0..3 {
            let over = sample(channel);
            blend_channel(&mut mixed, &over, &under, &clear, channel);
        }
    }
    *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
}

#[inline(always)]
fn scale_over(mut over: Lane, opacity: f32, cover: Option<&Lane>) -> Lane {
    if opacity != 1. {
        over = array::from_fn(|i| over[i] * opacity);
    }
    if let Some(cover) = cover {
        over = array::from_fn(|i| over[i] * cover[i]);
    }
    over
}

#[inline(always)]
fn blend_opaque_row(pixels: &mut [[u8; 4]; LANES], above: &[Colors; 2], across: &[Lane; 2], d0: f32) {
    let w00: Lane = array::from_fn(|i| across[0][i] * d0);
    let w10: Lane = array::from_fn(|i| across[1][i] * d0);
    if (0..LANES).fold(false, |leaves, i| leaves | (w00[i] + w10[i] != 1.)) {
        return blend_row_unit(pixels, above, across, d0);
    }
    let mut mixed = [0xff00_0000; LANES];
    for channel in 0..3 {
        let over: Lane = array::from_fn(|i| w00[i] * above[0][channel][i] + w10[i] * above[1][channel][i]);
        pack_into(&mut mixed, &over, (channel * 8) as u32);
    }
    *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
}

#[inline(always)]
pub fn blend_opaque(
    pixels: &mut [[u8; 4]; LANES],
    [above, below]: [&[Colors; 2]; 2],
    across: &[Lane; 2],
    down: [f32; 2],
) {
    if down[1] == 0. {
        return blend_opaque_row(pixels, above, across, down[0]);
    }
    let [w00, w10, w01, w11] = weights(across, down);
    if (0..LANES).fold(false, |leaves, i| leaves | (w00[i] + w10[i] + w01[i] + w11[i] != 1.)) {
        return blend_unit(pixels, [above, below], across, down);
    }
    let mut mixed = [0xff00_0000; LANES];
    for channel in 0..3 {
        for i in 0..LANES {
            let over = w00[i] * above[0][channel][i]
                + w10[i] * above[1][channel][i]
                + w01[i] * below[0][channel][i]
                + w11[i] * below[1][channel][i];
            let color = over.max(0.).min(1.);
            mixed[i] |= ((color * 255. + WHOLE_FLOATS).to_bits() & 255) << (channel * 8);
        }
    }
    *pixels = array::from_fn(|i| mixed[i].to_le_bytes());
}

#[inline(always)]
fn blend_row_unit(pixels: &mut [[u8; 4]; LANES], above: &[Colors; 2], across: &[Lane; 2], d0: f32) {
    let w00: Lane = array::from_fn(|i| across[0][i] * d0);
    let w10: Lane = array::from_fn(|i| across[1][i] * d0);
    finish_blend(pixels, |channel| array::from_fn(|i| w00[i] * above[0][channel][i] + w10[i] * above[1][channel][i]));
}

#[inline(always)]
fn blend_unit(pixels: &mut [[u8; 4]; LANES], [above, below]: [&[Colors; 2]; 2], across: &[Lane; 2], down: [f32; 2]) {
    let [w00, w10, w01, w11] = weights(across, down);
    finish_blend(pixels, |channel| {
        array::from_fn(|i| {
            w00[i] * above[0][channel][i]
                + w10[i] * above[1][channel][i]
                + w01[i] * below[0][channel][i]
                + w11[i] * below[1][channel][i]
        })
    });
}

#[inline(always)]
fn blend_row(
    pixels: &mut [[u8; 4]; LANES],
    above: &[Colors; 2],
    across: &[Lane; 2],
    d0: f32,
    opacity: f32,
    cover: Option<&Lane>,
) {
    let w00: Lane = array::from_fn(|i| across[0][i] * d0);
    let w10: Lane = array::from_fn(|i| across[1][i] * d0);
    finish_blend(pixels, |channel| {
        let over: Lane = array::from_fn(|i| w00[i] * above[0][channel][i] + w10[i] * above[1][channel][i]);
        scale_over(over, opacity, cover)
    });
}

#[inline(always)]
fn blend(
    pixels: &mut [[u8; 4]; LANES],
    [above, below]: [&[Colors; 2]; 2],
    across: &[Lane; 2],
    down: [f32; 2],
    opacity: f32,
    cover: Option<&Lane>,
) {
    let [w00, w10, w01, w11] = weights(across, down);
    finish_blend(pixels, |channel| {
        let over: Lane = array::from_fn(|i| {
            w00[i] * above[0][channel][i]
                + w10[i] * above[1][channel][i]
                + w01[i] * below[0][channel][i]
                + w11[i] * below[1][channel][i]
        });
        scale_over(over, opacity, cover)
    });
}

pub(super) fn put_over(out: &mut [[u8; 4]], sources: &[[u8; 4]], filled: u8) {
    let count = if cfg!(target_arch = "aarch64") { 0 } else { out.len() / 4 * 4 };
    let ((blocks, out), (levels, sources)) = (out.split_at_mut(count), sources.split_at(count));
    for (out, levels) in blocks.as_chunks_mut::<4>().0.iter_mut().zip(levels.as_chunks::<4>().0) {
        let rests = levels.map(|level| [255 - u16::from(level[3]); 4]);
        let pairs = levels.as_flattened().iter().zip(rests.as_flattened());
        out.as_flattened_mut().iter_mut().zip(pairs).for_each(|(out, (&level, &rest))| *out = put(level, *out, rest));
        out.iter_mut().for_each(|out| out[3] |= filled);
    }
    for (out, source) in out.iter_mut().zip(sources) {
        let rest = 255 - u16::from(source[3]);
        out.iter_mut().zip(source).for_each(|(out, &level)| *out = put(level, *out, rest));
        out[3] |= filled;
    }
}

#[inline(always)]
fn put(level: u8, under: u8, rest: u16) -> u8 {
    let product = u16::from(under) * rest + 128;
    level.saturating_add(((product + (product >> 8)) >> 8) as u8)
}

pub struct Bilinear {
    direct: Option<usize>,
    columns: Vec<[usize; 2]>,
    weights: Vec<[Lane; 2]>,
    top: i64,
    down: Axis,
}

#[derive(Default)]
pub struct Lines([Line; 2]);

impl Bilinear {
    pub fn new(
        columns: Range<i64>,
        rows: Range<i64>,
        [width, height]: [usize; 2],
        [sx, sy]: [f32; 2],
        [tx, ty]: [f32; 2],
    ) -> Self {
        let across = Axis::new(columns, sx, tx, width);
        let top = rows.start;
        let down = Axis::new(rows, sy, ty, height);
        let weights = across
            .weights
            .chunks(LANES)
            .map(|weights| {
                array::from_fn(|side| array::from_fn(|i| weights.get(i).map_or(0., |weights| weights[side])))
            })
            .collect();
        let direct = across.cells.first().map(|pair| pair[0]).filter(|first| {
            across.weights.iter().all(|w| w[1] == 0.)
                && across.cells.iter().enumerate().all(|(i, pair)| pair[0] == first + i)
        });
        Self { direct, columns: across.cells, weights, top, down }
    }

    pub fn crop_source(&mut self) -> [Range<usize>; 2] {
        let span = |cells: &[[usize; 2]]| cells[0][0]..cells[cells.len() - 1][1] + 1;
        let columns = span(&self.columns);
        let left = columns.start;
        if left != 0 {
            for cell in self.columns.as_flattened_mut() {
                *cell -= left;
            }
            self.direct = self.direct.map(|x| x - left);
        }
        [columns, span(&self.down.cells)]
    }

    pub fn paint<'a>(
        &self,
        lines: &mut Lines,
        row: i64,
        source: impl Fn(usize) -> &'a [[u8; 4]],
        target: &mut [[u8; 4]],
        opacity: f32,
        covers: Option<&[u8]>,
    ) {
        let index = (row - self.top) as usize;
        let (cells, down) = (&self.down.cells[index], &self.down.weights[index]);
        let top = source(cells[0]);
        if let Some(first) = self.direct
            && down[1] == 0.
            && opacity == 1.
            && covers.is_none()
        {
            let pixels = &top[first..][..target.len()];
            if pixels.iter().all(|pixel| pixel[3] == 255) {
                target.copy_from_slice(pixels);
            } else {
                put_over(target, pixels, 0);
            }
            return;
        }
        let [above, below] = &mut lines.0;
        if below.row == Some(cells[0]) {
            mem::swap(above, below);
        }
        above.read(top, cells[0], &self.columns);
        let single_tap_y = down[1] == 0.;
        let same_row = single_tap_y || cells[0] == cells[1];
        if !same_row {
            below.read(source(cells[1]), cells[1], &self.columns);
        }
        let covers = covers.filter(|covers| covers.iter().any(|cover| *cover < 255));
        let unit = opacity == 1. && covers.is_none();
        let opaque_row = unit && above.opaque && (same_row || below.opaque);
        let (full, rest) = target.as_chunks_mut::<LANES>();
        if opaque_row && single_tap_y {
            for (i, chunk) in full.iter_mut().enumerate() {
                blend_opaque_row(chunk, &above.colors[i], &self.weights[i], down[0]);
            }
        } else if opaque_row {
            for (i, chunk) in full.iter_mut().enumerate() {
                let below = if same_row { &above.colors[i] } else { &below.colors[i] };
                blend_opaque(chunk, [&above.colors[i], below], &self.weights[i], *down);
            }
        } else if unit && single_tap_y {
            for (i, chunk) in full.iter_mut().enumerate() {
                blend_row_unit(chunk, &above.colors[i], &self.weights[i], down[0]);
            }
        } else if unit {
            for (i, chunk) in full.iter_mut().enumerate() {
                let below = if same_row { &above.colors[i] } else { &below.colors[i] };
                blend_unit(chunk, [&above.colors[i], below], &self.weights[i], *down);
            }
        } else if single_tap_y {
            for (i, chunk) in full.iter_mut().enumerate() {
                let cover: Option<Lane> = covers.map(|covers| {
                    let covers = &covers[i * LANES..];
                    array::from_fn(|i| f32::from(covers[i]) / 255.)
                });
                blend_row(chunk, &above.colors[i], &self.weights[i], down[0], opacity, cover.as_ref());
            }
        } else {
            for (i, chunk) in full.iter_mut().enumerate() {
                let below = if same_row { &above.colors[i] } else { &below.colors[i] };
                let cover: Option<Lane> = covers.map(|covers| {
                    let covers = &covers[i * LANES..];
                    array::from_fn(|i| f32::from(covers[i]) / 255.)
                });
                blend(chunk, [&above.colors[i], below], &self.weights[i], *down, opacity, cover.as_ref());
            }
        }
        if !rest.is_empty() {
            let i = full.len();
            let below = if same_row { &above.colors[i] } else { &below.colors[i] };
            let cover: Option<Lane> = covers.map(|covers| {
                let covers = &covers[i * LANES..];
                array::from_fn(|i| covers.get(i).map_or(0., |cover| f32::from(*cover) / 255.))
            });
            let mut whole = [[0; 4]; LANES];
            whole[..rest.len()].copy_from_slice(rest);
            if opaque_row && single_tap_y {
                blend_opaque_row(&mut whole, &above.colors[i], &self.weights[i], down[0]);
            } else if opaque_row {
                blend_opaque(&mut whole, [&above.colors[i], below], &self.weights[i], *down);
            } else if unit && single_tap_y {
                blend_row_unit(&mut whole, &above.colors[i], &self.weights[i], down[0]);
            } else if unit {
                blend_unit(&mut whole, [&above.colors[i], below], &self.weights[i], *down);
            } else if single_tap_y {
                blend_row(&mut whole, &above.colors[i], &self.weights[i], down[0], opacity, cover.as_ref());
            } else {
                blend(&mut whole, [&above.colors[i], below], &self.weights[i], *down, opacity, cover.as_ref());
            }
            rest.copy_from_slice(&whole[..rest.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bilinear, Lines};

    #[test]
    fn clipped_texture_keeps_both_filter_taps_at_the_edges() {
        let mut plan = Bilinear::new(0..780, 0..96, [1024; 2], [0.5; 2], [300., 976.]);
        assert_eq!(plan.crop_source(), [299..691, 975..1024]);
        assert_eq!(plan.columns[0], [0, 1]);
        assert_eq!(plan.columns[779], [390, 391]);
        assert_eq!(plan.down.cells[95], [1023, 1023]);
        let mut aligned = Bilinear::new(4..13, 8..11, [20; 2], [1.; 2], [0.; 2]);
        assert_eq!(aligned.crop_source(), [4..14, 8..12]);
        assert_eq!(aligned.direct, Some(0));
    }

    #[test]
    fn aligned_crop_reads_only_the_requested_rows() {
        let plan = Bilinear::new(-7..12, 9..16, [25, 10], [1., 1.], [10., -8.]);
        let source: Vec<[u8; 4]> = (0..250).map(|i| [i as u8, (i * 13) as u8, (i * 37) as u8, 255]).collect();
        let pixels = |row: usize| &source[row * 25..][..25];
        let reads = std::cell::Cell::new(0);
        let mut lines = Lines::default();
        for row in 9..16 {
            let mut actual = [[21, 33, 72, 131]; 19];
            let mut expected = actual;
            plan.paint(&mut Lines::default(), row, pixels, &mut expected, 1., Some(&[255; 19]));
            plan.paint(
                &mut lines,
                row,
                |y| {
                    reads.set(reads.get() + 1);
                    pixels(y)
                },
                &mut actual,
                1.,
                None,
            );
            assert_eq!(actual, expected);
        }
        assert_eq!(reads.get(), 7);
        assert!(lines.0.iter().all(|line| line.colors.is_empty()));
    }

    #[test]
    fn aligned_translucent_rows_match_filtering_without_reading_the_next_row() {
        let plan = Bilinear::new(-2..257, 0..256, [263, 257], [1., 1.], [4., 0.]);
        let source: Vec<[u8; 4]> = (0..263)
            .map(|x| {
                let a = x as u8;
                [a / 2, a, a / 3, a]
            })
            .collect();
        let reads = std::cell::Cell::new(0);
        let mut lines = Lines::default();
        for row in 0..256 {
            let b = row as u8;
            let mut actual = [[b, 0, b / 2, b]; 259];
            let mut expected = actual;
            plan.paint(&mut Lines::default(), row, |_| &source, &mut expected, 1., Some(&[255; 259]));
            plan.paint(
                &mut lines,
                row,
                |_| {
                    reads.set(reads.get() + 1);
                    &source
                },
                &mut actual,
                1.,
                None,
            );
            assert_eq!(actual, expected);
        }
        assert_eq!(reads.get(), 256);
        assert!(lines.0.iter().all(|line| line.colors.is_empty()));
    }

    #[test]
    fn transparent_or_partly_covered_pixels_still_blend() {
        let plan = Bilinear::new(0..17, 0..1, [17, 1], [1., 1.], [0., 0.]);
        let mut pixels = [[100, 50, 25, 255]; 17];
        for (alpha, opacity, mask) in [(255, 0.5, None), (255, 1., Some([128; 17])), (128, 1., None)] {
            pixels[16][3] = alpha;
            let mut out = [[10, 40, 100, 255]; 17];
            let mut lines = Lines::default();
            plan.paint(&mut lines, 0, |_| &pixels, &mut out, opacity, mask.as_ref().map(|m| &m[..]));
            assert_ne!(out[16], pixels[16]);
            assert_eq!(out[16][3], 255);
        }
    }

    #[test]
    fn bilinear_clear_destination_matches_non_clear_path() {
        let src: Vec<[u8; 4]> =
            (0..16).map(|i| [(i * 15) as u8, (i * 11) as u8, (i * 7) as u8, ((i * 16) + 15) as u8]).collect();
        let plan = Bilinear::new(0..19, 0..5, [4, 4], [4.0 / 19.0, 4.0 / 5.0], [0.0, 0.0]);
        let cover: Vec<u8> = (0..19).map(|i| ((i * 13) % 256) as u8).collect();
        for opacity in [1.0f32, 0.6] {
            for use_cover in [false, true] {
                let mut lines_clear = Lines::default();
                let mut lines_ref = Lines::default();
                for row in 0..5 {
                    let mut out_clear = vec![[0u8; 4]; 19];
                    plan.paint(
                        &mut lines_clear,
                        row,
                        |r| &src[r * 4..(r + 1) * 4],
                        &mut out_clear,
                        opacity,
                        use_cover.then_some(&cover),
                    );
                    let mut out_tail = vec![[0u8; 4]; 19];
                    out_tail[0] = [1, 2, 3, 4];
                    plan.paint(
                        &mut lines_ref,
                        row,
                        |r| &src[r * 4..(r + 1) * 4],
                        &mut out_tail,
                        opacity,
                        use_cover.then_some(&cover),
                    );
                    assert_eq!(&out_clear[8..], &out_tail[8..]);
                }
            }
        }
    }

    #[test]
    fn single_tap_y_skips_second_row_read_and_matches_full_blend() {
        let src: Vec<[u8; 4]> = (0..16 * 8)
            .map(|i| {
                let a = if i % 4 == 0 { 255 } else { ((i * 29) % 256) as u8 };
                [
                    (((i * 17) % 256) as u16 * a as u16 / 255) as u8,
                    (((i * 31) % 256) as u16 * a as u16 / 255) as u8,
                    (((i * 43) % 256) as u16 * a as u16 / 255) as u8,
                    a,
                ]
            })
            .collect();
        let src_opaque: Vec<[u8; 4]> = src.iter().map(|p| [p[0], p[1], p[2], 255]).collect();
        for width in [1, 3, 7, 8, 9, 17] {
            let plan = Bilinear::new(0..width, 0..4, [16, 8], [0.8, 1.0], [0.25, 0.0]);
            let cover: Vec<u8> = (0..width as usize).map(|i| ((i * 53) % 256) as u8).collect();
            for (source_buf, opacity, use_cover) in [
                (&src_opaque, 1.0f32, false),
                (&src_opaque, 0.6, false),
                (&src_opaque, 1.0, true),
                (&src, 1.0, false),
                (&src, 0.5, true),
                (&src, 0.0, false),
            ] {
                let mut lines = Lines::default();
                let reads = std::cell::Cell::new(0);
                for row in 0..4 {
                    let mut actual = vec![[11u8, 22, 33, 200]; width as usize];
                    if row % 2 == 0 {
                        actual.fill([0; 4]);
                    }
                    let mut expected = actual.clone();
                    plan.paint(
                        &mut lines,
                        row,
                        |r| {
                            reads.set(reads.get() + 1);
                            &source_buf[r * 16..][..16]
                        },
                        &mut actual,
                        opacity,
                        use_cover.then_some(&cover[..]),
                    );
                    let mut ref_lines = Lines::default();
                    let down = &plan.down.weights[row as usize];
                    let cells = &plan.down.cells[row as usize];
                    ref_lines.0[0].read(&source_buf[cells[0] * 16..][..16], cells[0], &plan.columns);
                    let (full, rest) = expected.as_chunks_mut::<{ super::LANES }>();
                    let eff_cover = use_cover.then_some(&cover[..]).filter(|c| c.iter().any(|&v| v < 255));
                    for (i, chunk) in full.iter_mut().enumerate() {
                        let cov = eff_cover.map(|c| {
                            let c = &c[i * super::LANES..];
                            std::array::from_fn(|j| f32::from(c[j]) / 255.)
                        });
                        super::blend(
                            chunk,
                            [&ref_lines.0[0].colors[i], &ref_lines.0[0].colors[i]],
                            &plan.weights[i],
                            *down,
                            opacity,
                            cov.as_ref(),
                        );
                    }
                    if !rest.is_empty() {
                        let i = full.len();
                        let cov = eff_cover.map(|c| {
                            let c = &c[i * super::LANES..];
                            std::array::from_fn(|j| c.get(j).map_or(0., |&v| f32::from(v) / 255.))
                        });
                        let mut whole = [[0; 4]; super::LANES];
                        whole[..rest.len()].copy_from_slice(rest);
                        super::blend(
                            &mut whole,
                            [&ref_lines.0[0].colors[i], &ref_lines.0[0].colors[i]],
                            &plan.weights[i],
                            *down,
                            opacity,
                            cov.as_ref(),
                        );
                        rest.copy_from_slice(&whole[..rest.len()]);
                    }
                    assert_eq!(actual, expected, "w={width} r={row} op={opacity} cov={use_cover}");
                }
                assert_eq!(reads.get(), 4, "w={width} op={opacity} cov={use_cover}");
            }
        }
    }

    #[test]
    fn unit_weight_sum_guard_and_nan_opacity_stay_exact() {
        let mut lines = Lines::default();
        let src: Vec<[u8; 4]> = (0..16).map(|i| [(i * 15) as u8, (i * 9) as u8, (i * 5) as u8, 255]).collect();
        let plan = Bilinear::new(0..16, 0..1, [16, 1], [0.8, 1.0], [0.1, 0.0]);
        lines.0[0].read(&src, 0, &plan.columns);
        let mut out = [[10u8, 20, 30, 128]; 8];
        let mut expected = out;
        super::blend_opaque(
            &mut out,
            [&lines.0[0].colors[0], &lines.0[0].colors[0]],
            &plan.weights[0],
            [1.0, 0.0],
        );
        super::blend(
            &mut expected,
            [&lines.0[0].colors[0], &lines.0[0].colors[0]],
            &plan.weights[0],
            [1.0, 0.0],
            1.0,
            None,
        );
        assert_eq!(out, expected);

        let mut nan_out = [[10u8, 20, 30, 128]; 8];
        let mut nan_exp = nan_out;
        plan.paint(&mut Lines::default(), 0, |_| &src, &mut nan_out, f32::NAN, None);
        super::blend(
            &mut nan_exp,
            [&lines.0[0].colors[0], &lines.0[0].colors[0]],
            &plan.weights[0],
            [1.0, 0.0],
            f32::NAN,
            None,
        );
        assert_eq!(nan_out, nan_exp);
    }
}
