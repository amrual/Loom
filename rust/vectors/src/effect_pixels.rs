use crate::geometry::Transform;
use crate::number::least;
use crate::vector_effect::{MAX_DEVIATION, VectorEffect, VectorShadow};
use std::sync::LazyLock;

const LANES: usize = 16;
type Block = [f32; LANES];

const MAX_SIDE: usize = 1 << 14;
const ROWS: usize = LANES / 4;

static DECODE_PREMUL: LazyLock<Box<[f32]>> = LazyLock::new(|| {
    let mut table = Vec::with_capacity(255 * 256 / 2);
    for a in 1..256usize {
        let af = UNIT[a];
        for c in 0..a {
            table.push(decode(least(1.0, UNIT[c] / af)) * af);
        }
    }
    table.into_boxed_slice()
});

pub fn apply(
    source: &[u8],
    out: &mut [u8],
    [width, height]: [usize; 2],
    effect: &VectorEffect,
    place: &Transform,
) -> bool {
    let is_side = |side: usize| (1..=MAX_SIDE).contains(&side);
    if !is_side(width) || !is_side(height) || [source.len(), out.len()] != [width * height * 4; 2] {
        return false;
    }
    let scale = VectorEffect::scale(place);
    if scale <= 0.0 {
        out.copy_from_slice(source);
        return true;
    }
    let shadows = effect.shadows.iter().filter(|shadow| shadow.color & 0xff != 0);
    let has_shadows = shadows.clone().next().is_some();
    let blurs = effect.blur > 0.0;
    if !has_shadows && (!effect.draws_source || !blurs) {
        if effect.draws_source {
            for (dest, pixel) in out.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                *dest = pixel.map(|value| value.min(pixel[3]));
            }
        } else {
            out.fill(0);
        }
        return true;
    }
    let alpha: Vec<u8> =
        if !has_shadows { Vec::new() } else { source.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect() };
    let shades = |is_inner: bool| {
        let shadows = shadows.clone().filter(move |shadow| shadow.is_inner == is_inner);
        shadows.map(|shadow| Shade::new(shadow, &alpha, width, height, place, scale)).collect()
    };
    let mut layers = Layers {
        width,
        row: 0,
        alpha: &alpha,
        outer: shades(false),
        inner: shades(true),
        draws_source: effect.draws_source,
        moved: vec![[0.0; LANES]; width.div_ceil(LANES) * ROWS],
    };
    let is_linear = effect.is_linear && blurs;
    let decode_inline = is_linear && layers.outer.is_empty() && layers.inner.is_empty() && layers.draws_source;
    let decode_premul = if decode_inline { Some(&**DECODE_PREMUL) } else { None };
    let mut blur = Blur::<4>::new(width, height, if blurs { effect.blur * scale } else { 0.0 });
    let mut rows = vec![[0.0; LANES]; blur.stride * ROWS];
    let mut known = vec![(0, 0.0); if is_linear && !decode_inline { 1 << KNOWN_BITS } else { 0 }];
    for out in out.chunks_mut(width * 4 * ROWS) {
        let rows = &mut rows[..blur.stride * (out.len() / (width * 4))];
        blur.next(rows, &mut |rows| {
            layers.next(source, rows, decode_premul);
            if is_linear && !decode_inline {
                decode_rows(rows, &mut known);
            }
        });
        for (row, bytes) in rows.chunks_exact(blur.stride).zip(out.chunks_exact_mut(width * 4)) {
            store(row, bytes, is_linear);
        }
    }
    true
}

fn store(row: &[Block], bytes: &mut [u8], is_linear: bool) {
    let to_bytes = |block: &Block| {
        if block[3] < 1.0 / 512.0 && block[7] < 1.0 / 512.0 && block[11] < 1.0 / 512.0 && block[15] < 1.0 / 512.0 {
            return [0; LANES];
        }
        if !is_linear {
            return round_fast(&levels(block));
        }
        let (mut bytes, is_near_border) = round(&levels(&encode_near(block)));
        if is_near_border != [false; LANES] {
            for lane in (0..LANES).filter(|lane| is_near_border[*lane] && lane % 4 < 3 && block[lane | 3] > 0.0) {
                let mut exact = *block;
                exact[lane] = encode(least(1.0, block[lane] / block[lane | 3])) * block[lane | 3];
                bytes[lane] = round_fast(&levels(&exact))[lane];
            }
        }
        bytes
    };
    let (blocks, rest) = bytes.as_chunks_mut::<LANES>();
    for (bytes, block) in blocks.iter_mut().zip(row) {
        *bytes = to_bytes(block);
    }
    if let Some(block) = row.get(blocks.len()) {
        rest.copy_from_slice(&to_bytes(block)[..rest.len()]);
    }
}

#[inline(always)]
fn round_fast(levels: &Block) -> [u8; LANES] {
    const WHOLE: f32 = 8_388_608.0;
    let mut bytes = [0u8; LANES];
    for lane in 0..LANES {
        let sum = levels[lane] + WHOLE;
        let part = levels[lane] - (sum - WHOLE);
        bytes[lane] = (sum.to_bits() as u8).wrapping_add(u8::from(part == 0.5));
    }
    bytes
}

fn levels(block: &Block) -> Block {
    let top: Block = std::array::from_fn(|lane| block[lane | 3].clamp(0.0, 1.0));
    std::array::from_fn(|lane| block[lane].max(0.0).min(top[lane]) * 255.0)
}

fn round(levels: &Block) -> ([u8; LANES], [bool; LANES]) {
    const WHOLE: f32 = 8_388_608.0;
    const MARGIN: f32 = 1.0 / 1024.0;
    let (mut bytes, mut is_near_border) = ([0; LANES], [false; LANES]);
    for lane in 0..LANES {
        let sum = levels[lane] + WHOLE;
        let part = levels[lane] - (sum - WHOLE);
        bytes[lane] = (sum.to_bits() as u8).wrapping_add(u8::from(part == 0.5));
        is_near_border[lane] = part.abs() > 0.5 - MARGIN;
    }
    (bytes, is_near_border)
}

fn decode(value: f32) -> f32 {
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn encode(value: f32) -> f32 {
    if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 }
}

fn encode_near(block: &Block) -> Block {
    let alpha: Block = std::array::from_fn(|lane| block[lane | 3]);
    let mut out = [0.0; LANES];
    for lane in 0..LANES {
        let value = least(1.0, block[lane] / alpha[lane]);
        let mut root = f32::from_bits(0x54a2_fa8c_u32.wrapping_sub(value.to_bits() / 3));
        for _ in 0..3 {
            root *= (4.0 - value * root * root * root) * (1.0 / 3.0);
        }
        let curved = 1.055 * (value * value * root).sqrt().sqrt() - 0.055;
        out[lane] = if value <= 0.003_130_8 { value * 12.92 } else { curved } * alpha[lane];
    }
    std::array::from_fn(|lane| if lane % 4 == 3 { block[lane] } else { out[lane] })
}

const KNOWN_BITS: u32 = 10;

fn decode_rows(rows: &mut [Block], known: &mut [(u32, f32)]) {
    for [colors @ .., alpha] in rows.as_flattened_mut().as_chunks_mut::<4>().0 {
        if *alpha > 0.0 {
            for color in colors {
                let value = least(1.0, *color / *alpha);
                let place = &mut known[(value.to_bits().wrapping_mul(0x9e37_79b1) >> (32 - KNOWN_BITS)) as usize];
                if place.0 != value.to_bits() {
                    *place = (value.to_bits(), decode(value));
                }
                *color = place.1 * *alpha;
            }
        }
    }
}

const UNIT: [f32; 256] = {
    let mut table = [0.0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.0;
        i += 1;
    }
    table
};

struct Layers<'a> {
    width: usize,
    row: usize,
    alpha: &'a [u8],
    outer: Vec<Shade<'a>>,
    inner: Vec<Shade<'a>>,
    draws_source: bool,
    moved: Vec<Block>,
}

impl Layers<'_> {
    fn next(&mut self, bgra: &[u8], rows: &mut [Block], decode_premul: Option<&[f32]>) {
        let (width, stride) = (self.width, (self.width * 4).div_ceil(LANES));
        let count = rows.len() / stride;
        let moved = &mut self.moved[..width.div_ceil(LANES) * count];
        let base = &self.alpha[(self.row * width).min(self.alpha.len())..];
        if self.outer.is_empty() && self.draws_source {
            let source = bgra[self.row * width * 4..].chunks_exact(width * 4);
            for (row, source) in rows.chunks_exact_mut(stride).zip(source) {
                let dst = row.as_flattened_mut().as_chunks_mut::<4>().0;
                let src = source.as_chunks::<4>().0;
                if let Some(table) = decode_premul {
                    for (pixel, &[b, g, r, a]) in dst.iter_mut().zip(src) {
                        if a == 0 {
                            *pixel = if [b, g, r] == [0; 3] {
                                [0.0; 4]
                            } else {
                                [UNIT[usize::from(b)], UNIT[usize::from(g)], UNIT[usize::from(r)], 0.0]
                            };
                            continue;
                        }
                        let af = UNIT[usize::from(a)];
                        let row_base = usize::from(a) * (usize::from(a) - 1) / 2;
                        let bi = usize::from(b);
                        let gi = usize::from(g);
                        let ri = usize::from(r);
                        *pixel = [
                            if b >= a { af } else { table[row_base + bi] },
                            if g >= a { af } else { table[row_base + gi] },
                            if r >= a { af } else { table[row_base + ri] },
                            af,
                        ];
                    }
                } else {
                    for (pixel, source) in dst.iter_mut().zip(src) {
                        *pixel = [
                            UNIT[usize::from(source[0])],
                            UNIT[usize::from(source[1])],
                            UNIT[usize::from(source[2])],
                            UNIT[usize::from(source[3])],
                        ];
                    }
                }
                for pixel in &mut dst[src.len()..] {
                    *pixel = [0.0; 4];
                }
            }
        } else {
            rows.fill([0.0; LANES]);
            for shade in &mut self.outer {
                shade.lay(rows, moved, base, false);
            }
            if self.draws_source {
                let source = bgra[self.row * width * 4..].chunks_exact(width * 4);
                for (row, source) in rows.chunks_exact_mut(stride).zip(source) {
                    for (pixel, source) in
                        row.as_flattened_mut().as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0)
                    {
                        if *source == [0; 4] {
                            continue;
                        }
                        let s0 = UNIT[usize::from(source[0])];
                        let s1 = UNIT[usize::from(source[1])];
                        let s2 = UNIT[usize::from(source[2])];
                        let s3 = UNIT[usize::from(source[3])];
                        if source[3] == 255 {
                            *pixel = [s0, s1, s2, s3];
                        } else {
                            let rest = 1.0 - s3;
                            pixel[0] = s0 + pixel[0] * rest;
                            pixel[1] = s1 + pixel[1] * rest;
                            pixel[2] = s2 + pixel[2] * rest;
                            pixel[3] = s3 + pixel[3] * rest;
                        }
                    }
                }
            }
        }
        for shade in &mut self.inner {
            shade.lay(rows, moved, base, true);
        }
        self.row += count;
    }
}

struct Shade<'a> {
    ink: [f32; 4],
    is_solid: bool,
    is_cut_out: bool,
    blur: Blur<1>,
    plane: Plane<'a>,
}

impl<'a> Shade<'a> {
    fn new(shadow: &VectorShadow, alpha: &'a [u8], width: usize, height: usize, place: &Transform, scale: f32) -> Self {
        let [red, green, blue, strength] = shadow.color.to_be_bytes().map(f32::from);
        let strength = strength / 255.0;
        let color = |value: f32| value / 255.0 * strength;
        Self {
            ink: [color(blue), color(green), color(red), strength],
            is_solid: shadow.is_solid,
            is_cut_out: shadow.is_cut_out,
            blur: Blur::new(width, height, shadow.blur * scale),
            plane: Plane::new(alpha, width, height, shadow.offset(place), shadow.is_solid),
        }
    }

    fn lay(&mut self, rows: &mut [Block], moved: &mut [Block], base: &[u8], is_inner: bool) {
        let width = self.plane.width;
        self.blur.next(moved, &mut |rows| self.plane.next(rows));
        let stride = self.blur.stride;
        let ink = self.ink;
        let is_solid = self.is_solid;
        let is_cut_out = self.is_cut_out;
        let rows = rows
            .chunks_exact_mut((width * 4).div_ceil(LANES))
            .zip(moved.chunks_exact(stride))
            .zip(base.chunks_exact(width));
        for ((row, moved), base) in rows {
            let pixels = row.as_flattened_mut().as_chunks_mut::<4>().0.iter_mut().zip(moved.as_flattened()).zip(base);
            if is_inner {
                for ((pixel, &m), &b) in pixels {
                    if b == 0 {
                        continue;
                    }
                    let shown = coverage(b, is_solid) - m;
                    if !(shown > 0.0) {
                        continue;
                    }
                    let rest = 1.0 - shown * ink[3];
                    pixel[0] = shown * ink[0] + pixel[0] * rest;
                    pixel[1] = shown * ink[1] + pixel[1] * rest;
                    pixel[2] = shown * ink[2] + pixel[2] * rest;
                    pixel[3] = shown * ink[3] + pixel[3] * rest;
                }
            } else if is_cut_out {
                for ((pixel, &m), &b) in pixels {
                    if m == 0.0 {
                        continue;
                    }
                    let shown = m * (1.0 - coverage(b, is_solid));
                    if shown == 0.0 {
                        continue;
                    }
                    let rest = 1.0 - shown * ink[3];
                    pixel[0] = shown * ink[0] + pixel[0] * rest;
                    pixel[1] = shown * ink[1] + pixel[1] * rest;
                    pixel[2] = shown * ink[2] + pixel[2] * rest;
                    pixel[3] = shown * ink[3] + pixel[3] * rest;
                }
            } else {
                for ((pixel, &m), _) in pixels {
                    if m == 0.0 {
                        continue;
                    }
                    let rest = 1.0 - m * ink[3];
                    pixel[0] = m * ink[0] + pixel[0] * rest;
                    pixel[1] = m * ink[1] + pixel[1] * rest;
                    pixel[2] = m * ink[2] + pixel[2] * rest;
                    pixel[3] = m * ink[3] + pixel[3] * rest;
                }
            }
        }
    }
}

#[inline(always)]
fn coverage(alpha: u8, is_solid: bool) -> f32 {
    let alpha = UNIT[usize::from(alpha)];
    if is_solid { (alpha * 127.0).min(1.0) } else { alpha }
}

struct Plane<'a> {
    alpha: &'a [u8],
    width: usize,
    left: isize,
    top: isize,
    part: [f32; 2],
    is_solid: bool,
    row: isize,
    line: Vec<f32>,
    above: Vec<f32>,
}

impl<'a> Plane<'a> {
    fn new(alpha: &'a [u8], width: usize, height: usize, offset: [f32; 2], is_solid: bool) -> Self {
        let is_inside = offset[0].abs() < width as f32 && offset[1].abs() < height as f32;
        let [dx, dy] = if is_inside { offset } else { [width as f32, 0.0] };
        let part = [dx - dx.floor(), dy - dy.floor()];
        let has_parts = part != [0.0; 2];
        let buffer = || vec![0.0; if has_parts { width + 2 } else { 0 }];
        Self {
            alpha,
            width,
            left: dx.floor() as isize,
            top: dy.floor() as isize,
            part,
            is_solid,
            row: 0,
            line: buffer(),
            above: buffer(),
        }
    }

    fn next(&mut self, rows: &mut [Block]) {
        for row in rows.chunks_exact_mut(self.width.div_ceil(LANES)) {
            let row = &mut row.as_flattened_mut()[..self.width];
            row.fill(0.0);
            let (from, to) = (self.left.min(0).unsigned_abs(), self.left.max(0).unsigned_abs());
            if self.line.is_empty() {
                if let Some(alpha) = source_row(self.alpha, self.width, self.row - self.top)
                    && to < self.width
                {
                    for (out, alpha) in row[to..].iter_mut().zip(&alpha[from..]) {
                        *out = coverage(*alpha, self.is_solid);
                    }
                }
            } else {
                if self.row == 0 {
                    self.interpolate(-self.top - 1);
                }
                std::mem::swap(&mut self.line, &mut self.above);
                self.interpolate(self.row - self.top);
                let y = self.part[1];
                let inv_y = 1.0 - y;
                for ((out, near), far) in row[to..].iter_mut().zip(&self.line[from..]).zip(&self.above[from..]) {
                    *out = near * inv_y + far * y;
                }
            }
            self.row += 1;
        }
    }

    fn interpolate(&mut self, row: isize) {
        self.line.fill(0.0);
        if let Some(alpha) = source_row(self.alpha, self.width, row) {
            let x = self.part[0];
            let inv_x = 1.0 - x;
            let mut before = 0.0;
            for (out, alpha) in self.line.iter_mut().zip(alpha.iter().chain(&[0])) {
                let value = coverage(*alpha, self.is_solid);
                *out = value * inv_x + before * x;
                before = value;
            }
        }
    }
}

fn source_row(alpha: &[u8], width: usize, row: isize) -> Option<&[u8]> {
    alpha.get(usize::try_from(row).ok()? * width..)?.get(..width)
}

struct Blur<const CHANNELS: usize> {
    width: usize,
    height: usize,
    stride: usize,
    packed: Vec<Block>,
    passes: Vec<Pass>,
}

struct Pass {
    before: usize,
    after: usize,
    kernel: Vec<f32>,
    ring: Vec<Block>,
    ring_rows: usize,
    filled: usize,
    done: usize,
    sum: Vec<Block>,
    input: Vec<Block>,
}

impl<const CHANNELS: usize> Blur<CHANNELS> {
    const BATCH: usize = LANES / CHANNELS;

    fn new(width: usize, height: usize, deviation: f32) -> Self {
        let deviation = least(deviation, MAX_DEVIATION);
        let stride = (width * CHANNELS).div_ceil(LANES);
        let pass = |before: usize, after: usize, kernel: Vec<f32>| {
            let ring_rows = height.min(before + after + Self::BATCH);
            Pass {
                before,
                after,
                sum: vec![[0.0; LANES]; if kernel.is_empty() { stride } else { 0 }],
                kernel,
                ring: vec![[0.0; LANES]; stride * ring_rows],
                ring_rows,
                filled: 0,
                done: 0,
                input: vec![[0.0; LANES]; stride * Self::BATCH.min(height)],
            }
        };
        let (mut passes, mut packed) = (Vec::new(), 0);
        if deviation >= 2.0 {
            let size = (deviation * 1.879_971_2 + 0.5) as usize;
            let half = size / 2;
            let windows =
                if size % 2 == 1 { [(half, half); 3] } else { [(half, half - 1), (half - 1, half), (half, half)] };
            passes.extend(windows.map(|(before, after)| pass(before, after, Vec::new())));
            packed = width + 2 * half;
        } else if deviation > 0.01 {
            let reach = (deviation * 3.0).ceil() as usize;
            let mut kernel: Vec<f32> =
                (0..=reach).map(|at| (-((at * at) as f32) / (2.0 * deviation * deviation)).exp()).collect();
            let total = kernel[0] + 2.0 * kernel[1..].iter().fold(0.0, |sum, value| sum + value);
            kernel.iter_mut().for_each(|value| *value /= total);
            packed = stride + (2 * reach * CHANNELS).div_ceil(LANES);
            passes.push(pass(reach, reach, kernel));
        }
        Self { width, height, stride, packed: vec![[0.0; LANES]; packed], passes }
    }

    fn next(&mut self, out: &mut [Block], source: &mut dyn FnMut(&mut [Block])) {
        let Self { width, height, stride, packed, passes } = self;
        Self::pull(passes, packed, [*width, *height, *stride], out, source);
    }

    fn pull(
        passes: &mut [Pass],
        packed: &mut [Block],
        size: [usize; 3],
        out: &mut [Block],
        source: &mut dyn FnMut(&mut [Block]),
    ) {
        let Some((pass, earlier)) = passes.split_last_mut() else {
            return source(out);
        };
        let [width, height, stride] = size;
        for out in out.chunks_exact_mut(stride) {
            while pass.filled < height.min(pass.done + pass.after + 1) {
                let count = Self::BATCH.min(height - pass.filled);
                let mut input = std::mem::take(&mut pass.input);
                Self::pull(earlier, packed, size, &mut input[..stride * count], source);
                if pass.kernel.is_empty() {
                    pass.sum_across::<CHANNELS>(&input, packed, width, stride, count);
                } else {
                    pass.weigh_across::<CHANNELS>(&input, packed, width, stride, count);
                }
                pass.input = input;
                pass.filled += count;
            }
            if pass.kernel.is_empty() {
                pass.sum_down(out, height);
            } else {
                pass.weigh_down(out, height);
            }
            pass.done += 1;
        }
    }
}

#[inline(always)]
fn add4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline(always)]
fn sub4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
}

#[inline(always)]
fn scale_pos4(v: [f32; 4], share: f32) -> [f32; 4] {
    [
        if v[0] > 0.0 { v[0] } else { 0.0 } * share,
        if v[1] > 0.0 { v[1] } else { 0.0 } * share,
        if v[2] > 0.0 { v[2] } else { 0.0 } * share,
        if v[3] > 0.0 { v[3] } else { 0.0 } * share,
    ]
}

fn sum_across_4_rows(
    s: [&[[f32; 4]]; 4],
    d: [&mut [[f32; 4]]; 4],
    width: usize,
    before: usize,
    after: usize,
    share: f32,
) {
    let [s0, s1, s2, s3] = s;
    let [d0, d1, d2, d3] = d;
    let (mut a0, mut a1, mut a2, mut a3) = ([0.0_f32; 4], [0.0_f32; 4], [0.0_f32; 4], [0.0_f32; 4]);
    for col in 0..after {
        a0 = add4(a0, s0[col]);
        a1 = add4(a1, s1[col]);
        a2 = add4(a2, s2[col]);
        a3 = add4(a3, s3[col]);
    }
    let span = before + after;
    let mid_end = width - after;
    for col in 0..before {
        a0 = add4(a0, s0[col + after]);
        a1 = add4(a1, s1[col + after]);
        a2 = add4(a2, s2[col + after]);
        a3 = add4(a3, s3[col + after]);
        d0[col] = scale_pos4(a0, share);
        d1[col] = scale_pos4(a1, share);
        d2[col] = scale_pos4(a2, share);
        d3[col] = scale_pos4(a3, share);
    }
    for col in 0..mid_end - before {
        let f0 = add4(a0, s0[col + span]);
        let f1 = add4(a1, s1[col + span]);
        let f2 = add4(a2, s2[col + span]);
        let f3 = add4(a3, s3[col + span]);
        a0 = sub4(f0, s0[col]);
        a1 = sub4(f1, s1[col]);
        a2 = sub4(f2, s2[col]);
        a3 = sub4(f3, s3[col]);
        d0[col + before] = scale_pos4(f0, share);
        d1[col + before] = scale_pos4(f1, share);
        d2[col + before] = scale_pos4(f2, share);
        d3[col + before] = scale_pos4(f3, share);
    }
    for col in mid_end..width {
        let f0 = a0;
        let f1 = a1;
        let f2 = a2;
        let f3 = a3;
        a0 = sub4(f0, s0[col - before]);
        a1 = sub4(f1, s1[col - before]);
        a2 = sub4(f2, s2[col - before]);
        a3 = sub4(f3, s3[col - before]);
        d0[col] = scale_pos4(f0, share);
        d1[col] = scale_pos4(f1, share);
        d2[col] = scale_pos4(f2, share);
        d3[col] = scale_pos4(f3, share);
    }
}

impl Pass {
    fn sum_across<const CHANNELS: usize>(
        &mut self,
        input: &[Block],
        packed: &mut [Block],
        width: usize,
        stride: usize,
        count: usize,
    ) {
        let (before, after) = (self.before, self.after);
        let share = 1.0 / (before + after + 1) as f32;
        if CHANNELS == 4 {
            let span = before + after;
            if count == 4 && span < width {
                let row_px = |row: usize| -> &[[f32; 4]] {
                    &input[row * stride..][..stride].as_flattened().as_chunks::<4>().0[..width]
                };
                let o0 = self.filled % self.ring_rows * stride;
                let o1 = (self.filled + 1) % self.ring_rows * stride;
                let o2 = (self.filled + 2) % self.ring_rows * stride;
                let o3 = (self.filled + 3) % self.ring_rows * stride;
                if o0 + stride == o1 && o1 + stride == o2 && o2 + stride == o3 {
                    let (d0, rest) = self.ring[o0..o0 + 4 * stride].split_at_mut(stride);
                    let (d1, rest) = rest.split_at_mut(stride);
                    let (d2, d3) = rest.split_at_mut(stride);
                    sum_across_4_rows(
                        [row_px(0), row_px(1), row_px(2), row_px(3)],
                        [
                            &mut d0.as_flattened_mut().as_chunks_mut::<4>().0[..width],
                            &mut d1.as_flattened_mut().as_chunks_mut::<4>().0[..width],
                            &mut d2.as_flattened_mut().as_chunks_mut::<4>().0[..width],
                            &mut d3.as_flattened_mut().as_chunks_mut::<4>().0[..width],
                        ],
                        width,
                        before,
                        after,
                        share,
                    );
                    return;
                }
            }
            for row in 0..count {
                let src = &input[row * stride..][..stride].as_flattened().as_chunks::<4>().0[..width];
                let out_start = (self.filled + row) % self.ring_rows * stride;
                let dst = &mut self.ring[out_start..][..stride].as_flattened_mut().as_chunks_mut::<4>().0[..width];
                if span < width {
                    let mut sum = [0.0_f32; 4];
                    for p in &src[..after] {
                        sum[0] += p[0];
                        sum[1] += p[1];
                        sum[2] += p[2];
                        sum[3] += p[3];
                    }
                    let mid_end = width - after;
                    for (out, &ent) in dst[..before].iter_mut().zip(&src[after..before + after]) {
                        let full = [sum[0] + ent[0], sum[1] + ent[1], sum[2] + ent[2], sum[3] + ent[3]];
                        sum = full;
                        *out = [
                            if full[0] > 0.0 { full[0] } else { 0.0 } * share,
                            if full[1] > 0.0 { full[1] } else { 0.0 } * share,
                            if full[2] > 0.0 { full[2] } else { 0.0 } * share,
                            if full[3] > 0.0 { full[3] } else { 0.0 } * share,
                        ];
                    }
                    for ((out, &ent), &lvg) in dst[before..mid_end]
                        .iter_mut()
                        .zip(&src[span..width])
                        .zip(&src[..mid_end - before])
                    {
                        let full = [sum[0] + ent[0], sum[1] + ent[1], sum[2] + ent[2], sum[3] + ent[3]];
                        sum = [full[0] - lvg[0], full[1] - lvg[1], full[2] - lvg[2], full[3] - lvg[3]];
                        *out = [
                            if full[0] > 0.0 { full[0] } else { 0.0 } * share,
                            if full[1] > 0.0 { full[1] } else { 0.0 } * share,
                            if full[2] > 0.0 { full[2] } else { 0.0 } * share,
                            if full[3] > 0.0 { full[3] } else { 0.0 } * share,
                        ];
                    }
                    for (out, &lvg) in dst[mid_end..width].iter_mut().zip(&src[mid_end - before..width - before]) {
                        let full = sum;
                        sum = [full[0] - lvg[0], full[1] - lvg[1], full[2] - lvg[2], full[3] - lvg[3]];
                        *out = [
                            if full[0] > 0.0 { full[0] } else { 0.0 } * share,
                            if full[1] > 0.0 { full[1] } else { 0.0 } * share,
                            if full[2] > 0.0 { full[2] } else { 0.0 } * share,
                            if full[3] > 0.0 { full[3] } else { 0.0 } * share,
                        ];
                    }
                } else {
                    let buf = packed.as_flattened_mut().as_chunks_mut::<4>().0;
                    if row == 0 {
                        buf[..before].fill([0.0; 4]);
                        buf[before + width..before + width + after].fill([0.0; 4]);
                    }
                    buf[before..before + width].copy_from_slice(src);
                    let mut sum = [0.0_f32; 4];
                    for p in &buf[before..before + after] {
                        sum[0] += p[0];
                        sum[1] += p[1];
                        sum[2] += p[2];
                        sum[3] += p[3];
                    }
                    for ((out, &ent), &lvg) in dst.iter_mut().zip(&buf[span..span + width]).zip(&buf[..width]) {
                        let full = [sum[0] + ent[0], sum[1] + ent[1], sum[2] + ent[2], sum[3] + ent[3]];
                        sum = [full[0] - lvg[0], full[1] - lvg[1], full[2] - lvg[2], full[3] - lvg[3]];
                        *out = [
                            if full[0] > 0.0 { full[0] } else { 0.0 } * share,
                            if full[1] > 0.0 { full[1] } else { 0.0 } * share,
                            if full[2] > 0.0 { full[2] } else { 0.0 } * share,
                            if full[3] > 0.0 { full[3] } else { 0.0 } * share,
                        ];
                    }
                }
            }
            return;
        }
        let columns = LANES / CHANNELS;
        packed[..before].fill([0.0; LANES]);
        packed[before + width..before + width + after].fill([0.0; LANES]);
        for (index, packed) in packed[before..before + width].chunks_mut(columns).enumerate() {
            for row in 0..count {
                let block = &input[row * stride + index];
                for (packed, pixel) in packed.iter_mut().zip(block.as_chunks::<CHANNELS>().0) {
                    packed.as_chunks_mut::<CHANNELS>().0[row] = *pixel;
                }
            }
        }
        let mut sum = [0.0; LANES];
        for column in &packed[before..before + after] {
            sum = each(&sum, column, |sum, value| sum + value);
        }
        for column in 0..width {
            let full = each(&sum, &packed[column + before + after], |sum, value| sum + value);
            sum = each(&full, &packed[column], |sum, value| sum - value);
            packed[column] = full.map(|sum| if sum > 0.0 { sum } else { 0.0 } * share);
        }
        let firsts: [usize; LANES] = std::array::from_fn(|row| (self.filled + row) % self.ring_rows * stride);
        for (index, packed) in packed[..width].chunks(columns).enumerate() {
            for (row, first) in firsts[..count].iter().enumerate() {
                let out = self.ring[first + index].as_chunks_mut::<CHANNELS>().0;
                for (pixel, column) in out.iter_mut().zip(packed) {
                    *pixel = column.as_chunks::<CHANNELS>().0[row];
                }
            }
        }
    }

    fn sum_down(&mut self, out: &mut [Block], height: usize) {
        let stride = out.len();
        let (row, rows) = (self.done, self.ring_rows);
        let line = |row: usize| &self.ring[row % rows * stride..][..stride];
        if row == 0 {
            for first in 0..self.after.min(height) {
                for (sum, line) in self.sum.iter_mut().zip(line(first)) {
                    *sum = each(sum, line, |sum, value| sum + value);
                }
            }
        }
        let share = 1.0 / (self.before + self.after + 1) as f32;
        let entering = (row + self.after < height).then(|| line(row + self.after));
        let leaving = (row >= self.before).then(|| line(row - self.before));
        if let (Some(entering), Some(leaving)) = (entering, leaving) {
            for (((out, sum), entering), leaving) in out.iter_mut().zip(&mut self.sum).zip(entering).zip(leaving) {
                let full = each(sum, entering, |sum, value| sum + value);
                *out = full.map(|sum| if sum > 0.0 { sum } else { 0.0 } * share);
                *sum = each(&full, leaving, |sum, value| sum - value);
            }
        } else {
            const NOTHING: Block = [0.0; LANES];
            for (index, (out, sum)) in out.iter_mut().zip(&mut self.sum).enumerate() {
                let entering = entering.map_or(&NOTHING, |line| &line[index]);
                let leaving = leaving.map_or(&NOTHING, |line| &line[index]);
                let full = each(sum, entering, |sum, value| sum + value);
                *out = full.map(|sum| if sum > 0.0 { sum } else { 0.0 } * share);
                *sum = each(&full, leaving, |sum, value| sum - value);
            }
        }
    }

    fn weigh_across<const CHANNELS: usize>(
        &mut self,
        input: &[Block],
        padded: &mut [Block],
        width: usize,
        stride: usize,
        count: usize,
    ) {
        let padded = padded.as_flattened_mut();
        let edge = self.before * CHANNELS;
        let padded_len = padded.len();
        let kernel = &self.kernel;
        let k0 = kernel[0];
        let rest_kernel = &kernel[1..];
        let copy_len = width * CHANNELS;
        for (row, input) in input.chunks_exact(stride).take(count).enumerate() {
            padded[edge..edge + copy_len].copy_from_slice(&input.as_flattened()[..copy_len]);
            let out = &mut self.ring[(self.filled + row) % self.ring_rows * stride..][..stride];
            for (index, out) in out.iter_mut().enumerate() {
                let center = index * LANES + edge;
                if center + LANES + edge <= padded_len {
                    let mid = &padded[center..center + LANES];
                    let mut sum = [0.0_f32; LANES];
                    for lane in 0..LANES {
                        sum[lane] = mid[lane] * k0;
                    }
                    for (step, &weight) in rest_kernel.iter().enumerate() {
                        let off = (step + 1) * CHANNELS;
                        let before = &padded[center - off..center - off + LANES];
                        let after = &padded[center + off..center + off + LANES];
                        for lane in 0..LANES {
                            sum[lane] = sum[lane] + before[lane] * weight + after[lane] * weight;
                        }
                    }
                    *out = sum;
                } else {
                    let at = |shift: usize| padded[index * LANES + shift..].first_chunk::<LANES>().unwrap_or(&[0.0; LANES]);
                    *out = weigh(kernel, at(edge), |step| [at(edge - step * CHANNELS), at(edge + step * CHANNELS)]);
                }
            }
        }
    }

    fn weigh_down(&self, out: &mut [Block], height: usize) {
        let (stride, row, rows) = (out.len(), self.done, self.ring_rows);
        let reach = self.kernel.len() - 1;
        if row >= reach && row + reach < height {
            let k0 = self.kernel[0];
            let center_base = row % rows * stride;
            let rest_kernel = &self.kernel[1..];
            for (index, out) in out.iter_mut().enumerate() {
                let c = &self.ring[center_base + index];
                let mut sum = [0.0_f32; LANES];
                for lane in 0..LANES {
                    sum[lane] = c[lane] * k0;
                }
                let mut b_row = row % rows;
                let mut a_row = b_row;
                for &weight in rest_kernel {
                    b_row = if b_row == 0 { rows - 1 } else { b_row - 1 };
                    a_row = if a_row + 1 == rows { 0 } else { a_row + 1 };
                    let before = &self.ring[b_row * stride + index];
                    let after = &self.ring[a_row * stride + index];
                    for lane in 0..LANES {
                        sum[lane] = sum[lane] + before[lane] * weight + after[lane] * weight;
                    }
                }
                *out = sum;
            }
            return;
        }
        let line = |row: usize| row % rows * stride;
        for (index, out) in out.iter_mut().enumerate() {
            let at = |row: usize| if row < height { &self.ring[line(row) + index] } else { &[0.0; LANES] };
            *out = weigh(&self.kernel, at(row), |step| [at(row.wrapping_sub(step)), at(row + step)]);
        }
    }
}

fn each(a: &Block, b: &Block, change: impl Fn(f32, f32) -> f32) -> Block {
    std::array::from_fn(|lane| change(a[lane], b[lane]))
}

fn weigh<'a>(kernel: &[f32], center: &Block, sides: impl Fn(usize) -> [&'a Block; 2]) -> Block {
    let mut sum = center.map(|value| value * kernel[0]);
    for (step, weight) in kernel.iter().enumerate().skip(1) {
        let [before, after] = sides(step);
        for lane in 0..LANES {
            sum[lane] = sum[lane] + before[lane] * weight + after[lane] * weight;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_zero_alpha_pixels_preserve_rgb_in_layers() {
        let src = [20u8, 30, 40, 0, 200, 10, 255, 35];
        let alpha = [0u8, 35];
        let mut layers = Layers {
            width: 2,
            row: 0,
            alpha: &alpha,
            outer: Vec::new(),
            inner: Vec::new(),
            draws_source: true,
            moved: vec![[0.0; LANES]],
        };
        let mut rows = vec![[0.0; LANES]];
        layers.next(&src, &mut rows, Some(&**DECODE_PREMUL));
        assert_eq!(rows[0][..4], [UNIT[20], UNIT[30], UNIT[40], 0.0]);
        assert_eq!(rows[0][7], UNIT[35]);

        let shadow = VectorShadow {
            dx: -1.0,
            dy: 0.0,
            blur: 0.0,
            color: 0x00ff_00ff,
            ..VectorShadow::default()
        };
        let mut layers = Layers {
            width: 2,
            row: 0,
            alpha: &alpha,
            outer: vec![Shade::new(&shadow, &alpha, 2, 1, &Transform::IDENTITY, 1.0)],
            inner: Vec::new(),
            draws_source: true,
            moved: vec![[0.0; LANES]],
        };
        let mut rows = vec![[0.0; LANES]];
        layers.next(&src, &mut rows, None);
        let s = UNIT[35];
        let rest = 1.0;
        assert_eq!(rows[0][0], UNIT[20] + 0.0 * rest);
        assert_eq!(rows[0][1], UNIT[30] + s * rest);
        assert_eq!(rows[0][2], UNIT[40] + 0.0 * rest);
        assert_eq!(rows[0][3], s);

        let mut out_lin = [0u8; 8];
        let mut out_srgb = [0u8; 8];
        let e_lin = VectorEffect {
            blur: 1.0,
            is_linear: true,
            shadows: vec![shadow],
            ..VectorEffect::default()
        };
        let e_srgb = VectorEffect {
            blur: 1.0,
            is_linear: false,
            shadows: vec![shadow],
            ..VectorEffect::default()
        };
        assert!(apply(&src, &mut out_lin, [2, 1], &e_lin, &Transform::IDENTITY));
        assert!(apply(&src, &mut out_srgb, [2, 1], &e_srgb, &Transform::IDENTITY));
        assert!(out_lin[3] > 0 && out_srgb[3] > 0);
    }
}
