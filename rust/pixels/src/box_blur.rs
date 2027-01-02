use crate::blocks::{LANES, padded};
use crate::strips::{share, workers};

const PIECE: usize = 64;
const LARGEST_FLOAT_KERNEL: usize = 8191;

type Pixel = [u8; 4];
type Lanes = [Pixel; LANES];

pub fn box_blur(pixels: &mut [u8], width: usize, height: usize, bytes_per_row: usize, kernel: usize, passes: usize) {
    let Some(row) = width.checked_mul(4) else { return };
    let Some(bytes) = height.checked_mul(bytes_per_row) else { return };
    if row == 0
        || height == 0
        || bytes_per_row < row
        || passes == 0
        || passes > isize::MAX as usize
        || kernel < 3
        || kernel > u32::MAX as usize
        || pixels.len() < bytes
    {
        return;
    }
    if bytes_per_row == row {
        return blur_packed(pixels[..bytes].as_chunks_mut().0, width, kernel | 1, passes);
    }
    let mut packed = Vec::with_capacity(width * height);
    for line in pixels[..bytes].chunks_exact(bytes_per_row) {
        packed.extend_from_slice(line[..row].as_chunks::<4>().0);
    }
    blur_packed(&mut packed, width, kernel | 1, passes);
    for (line, blurred) in pixels[..bytes].chunks_exact_mut(bytes_per_row).zip(packed.chunks_exact(width)) {
        line[..row].copy_from_slice(blurred.as_flattened());
    }
}

fn blur_packed(pixels: &mut [Pixel], width: usize, kernel: usize, passes: usize) {
    if let Some(mean) = Short::new(kernel) {
        blur(pixels, width, kernel / 2, passes, mean);
    } else if kernel <= LARGEST_FLOAT_KERNEL {
        blur(pixels, width, kernel / 2, passes, Float { inverse: 1.0 / kernel as f32 });
    } else {
        blur(pixels, width, kernel / 2, passes, Wide { kernel: kernel as u64 });
    }
}

trait Mean: Copy + Sync {
    type Sum: Copy + Default;
    fn add(sum: Self::Sum, value: u8, count: usize) -> Self::Sum;
    fn slide(sum: Self::Sum, entering: u8, leaving: u8) -> Self::Sum;
    fn mean(self, sum: Self::Sum) -> u8;
}

#[derive(Clone, Copy)]
struct Short {
    half: u16,
    factor: u16,
    shift: u32,
}

impl Short {
    fn new(kernel: usize) -> Option<Self> {
        if kernel > usize::from(u8::MAX) {
            return None;
        }
        let shift = kernel.ilog2();
        let factor = (1usize << (16 + shift)).div_ceil(kernel);
        let factor = u16::try_from(factor).ok()?;
        let last = 256 * kernel - 1;
        if (last * usize::from(factor)) >> (16 + shift) != 255 {
            return None;
        }
        Some(Self { half: (kernel / 2) as u16, factor, shift })
    }
}

impl Mean for Short {
    type Sum = u16;

    #[inline(always)]
    fn add(sum: u16, value: u8, count: usize) -> u16 {
        sum.wrapping_add(u16::from(value).wrapping_mul(count as u16))
    }

    #[inline(always)]
    fn slide(sum: u16, entering: u8, leaving: u8) -> u16 {
        sum.wrapping_add(u16::from(entering)).wrapping_sub(u16::from(leaving))
    }

    #[inline(always)]
    fn mean(self, sum: u16) -> u8 {
        (((u32::from(sum.wrapping_add(self.half)) * u32::from(self.factor)) >> 16) as u16 >> self.shift) as u8
    }
}

#[derive(Clone, Copy)]
struct Float {
    inverse: f32,
}

impl Mean for Float {
    type Sum = i32;

    #[inline(always)]
    fn add(sum: i32, value: u8, count: usize) -> i32 {
        sum + i32::from(value) * count as i32
    }

    #[inline(always)]
    fn slide(sum: i32, entering: u8, leaving: u8) -> i32 {
        sum + i32::from(entering) - i32::from(leaving)
    }

    #[inline(always)]
    fn mean(self, sum: i32) -> u8 {
        (sum as f32 * self.inverse + 8_388_608.0).to_bits() as u8
    }
}

#[derive(Clone, Copy)]
struct Wide {
    kernel: u64,
}

impl Mean for Wide {
    type Sum = u64;

    #[inline(always)]
    fn add(sum: u64, value: u8, count: usize) -> u64 {
        sum + u64::from(value) * count as u64
    }

    #[inline(always)]
    fn slide(sum: u64, entering: u8, leaving: u8) -> u64 {
        sum + u64::from(entering) - u64::from(leaving)
    }

    #[inline(always)]
    fn mean(self, sum: u64) -> u8 {
        ((sum + self.kernel / 2) / self.kernel) as u8
    }
}

fn blur<M: Mean>(pixels: &mut [Pixel], width: usize, half: usize, passes: usize, mean: M) {
    let height = pixels.len() / width;
    let h_workers = workers(pixels.len(), height.div_ceil(LANES));
    let h_rows = height.div_ceil(LANES).div_ceil(h_workers) * LANES;
    let v_workers = workers(pixels.len(), width.div_ceil(LANES));
    if v_workers > 1 && half.saturating_mul(4) >= h_rows {
        let v_cols = width.div_ceil(LANES).div_ceil(v_workers) * LANES;
        for _ in 0..passes {
            share(pixels.chunks_mut(h_rows * width), h_workers, |lines| {
                let mut source = vec![[[0; 4]; LANES]; width];
                across(lines, width, half, mean, &mut source);
            });
            let mut parts: Vec<Vec<&mut [Pixel]>> = Vec::new();
            parts.resize_with(width.div_ceil(v_cols), || Vec::with_capacity(height));
            for line in pixels.chunks_exact_mut(width) {
                parts.iter_mut().zip(line.chunks_mut(v_cols)).for_each(|(part, piece)| part.push(piece));
            }
            share(parts.into_iter(), v_workers, |mut part| down(&mut part, height, half, mean));
        }
        return;
    }
    let workers = workers(pixels.len(), height.div_ceil(LANES).min(height / (half + 1)));
    let count = height.div_ceil(LANES).div_ceil(workers) * LANES;
    if passes > 0 {
        share(pixels.chunks_mut(count * width), workers, |lines| {
            let mut source = vec![[[0; 4]; LANES]; width];
            across(lines, width, half, mean, &mut source);
        });
    }
    for pass in 1..=passes {
        let kept: Vec<Kept> =
            (0..height).step_by(count).map(|top| Kept::new(pixels, width, half, top, count)).collect();
        share(pixels.chunks_mut(count * width).zip(kept), workers, |(lines, kept)| {
            let mut source = if pass < passes { vec![[[0; 4]; LANES]; width] } else { Vec::new() };
            kept.down(lines, mean, |lines| {
                if pass < passes {
                    across(lines, width, half, mean, &mut source);
                }
            });
        });
    }
}

fn across<M: Mean>(pixels: &mut [Pixel], width: usize, half: usize, mean: M, source: &mut [Lanes]) {
    let last = width - 1;
    let mut target = [[[0; 4]; LANES]; PIECE];
    let interior = if width > 2 * half + 1 { half..width - half - 1 } else { 0..0 };
    for lines in pixels.chunks_mut(LANES * width) {
        for (index, blocks) in source.chunks_mut(PIECE).enumerate() {
            for (lane, line) in lines.chunks_exact(width).enumerate() {
                blocks.iter_mut().zip(&line[index * PIECE..]).for_each(|(block, &pixel)| block[lane] = pixel);
            }
        }
        let mut sums = [[M::Sum::default(); 4]; LANES];
        let mut add = |block: &Lanes, count: usize| {
            sums.as_flattened_mut()
                .iter_mut()
                .zip(block.as_flattened())
                .for_each(|(sum, &value)| *sum = M::add(*sum, value, count));
        };
        add(&source[0], half + 1);
        source[1..=half.min(last)].iter().for_each(|block| add(block, 1));
        add(&source[last], half.saturating_sub(last));
        for left in (0..width).step_by(PIECE) {
            let end = (left + PIECE).min(width);
            if left >= interior.start && end <= interior.end {
                for (offset, out) in target[..end - left].iter_mut().enumerate() {
                    let index = left + offset;
                    step(mean, &mut sums, out, &source[index + half + 1], &source[index - half]);
                }
            } else {
                for (index, out) in (left..end).zip(&mut target) {
                    let entering = &source[(index + half + 1).min(last)];
                    let leaving = &source[index.saturating_sub(half)];
                    step(mean, &mut sums, out, entering, leaving);
                }
            }
            for (lane, line) in lines.chunks_exact_mut(width).enumerate() {
                line[left..end].iter_mut().zip(&target).for_each(|(pixel, block)| *pixel = block[lane]);
            }
        }
    }
}

fn down<M: Mean>(rows: &mut [&mut [Pixel]], height: usize, half: usize, mean: M) {
    let width = rows[0].len();
    let last = height - 1;
    let slots = half.saturating_add(1).min(height);
    let mut ring = vec![[0; 4]; slots * width];
    let mut sums = vec![[[M::Sum::default(); 4]; LANES]; width.div_ceil(LANES)];
    let mut add = |line: &[Pixel], count: usize| {
        sums.as_flattened_mut()
            .as_flattened_mut()
            .iter_mut()
            .zip(line.as_flattened())
            .for_each(|(sum, &value)| *sum = M::add(*sum, value, count));
    };
    add(rows[0], half + 1);
    for row in 1..=half.min(last) {
        add(rows[row], 1);
    }
    if half > last {
        add(rows[last], half - last);
    }
    let (mut save_slot, mut leave_slot) = (0usize, 0usize);
    for row in 0..height {
        let save = save_slot * width;
        let leave = leave_slot * width;
        save_slot += 1;
        if save_slot == slots {
            save_slot = 0;
        }
        if row >= half {
            leave_slot += 1;
            if leave_slot == slots {
                leave_slot = 0;
            }
        }
        ring[save..save + width].copy_from_slice(rows[row]);
        let leaving = &ring[leave..leave + width];
        let (upper, lower) = rows.split_at_mut(row + 1);
        let out_row = &mut *upper[row];
        let (out_blocks, rest) = out_row.as_chunks_mut::<LANES>();
        let (leaving_blocks, last_leaving) = leaving.as_chunks::<LANES>();
        let (sum_blocks, last_sums) = sums.split_at_mut(out_blocks.len());
        if row < last {
            let next = (row + half + 1).min(last);
            let (entering_blocks, last_entering) = lower[next - row - 1].as_chunks::<LANES>();
            for (((s, out), ent), lvg) in sum_blocks.iter_mut().zip(out_blocks).zip(entering_blocks).zip(leaving_blocks) {
                step(mean, s, out, ent, lvg);
            }
            if let [s] = last_sums {
                let mut out = [[0; 4]; LANES];
                step(mean, s, &mut out, &padded(last_entering), &padded(last_leaving));
                rest.copy_from_slice(&out[..rest.len()]);
            }
        } else {
            for ((s, out), lvg) in sum_blocks.iter_mut().zip(out_blocks).zip(leaving_blocks) {
                step(mean, s, out, lvg, lvg);
            }
            if let [s] = last_sums {
                let lvg = padded(last_leaving);
                let mut out = [[0; 4]; LANES];
                step(mean, s, &mut out, &lvg, &lvg);
                rest.copy_from_slice(&out[..rest.len()]);
            }
        }
    }
}

#[inline(always)]
fn step<M: Mean>(mean: M, sums: &mut [[M::Sum; 4]; LANES], out: &mut Lanes, entering: &Lanes, leaving: &Lanes) {
    let (entering, leaving, mut means) = (*entering, *leaving, [[0; 4]; LANES]);
    for index in 0..LANES * 4 {
        let sum = &mut sums.as_flattened_mut()[index];
        means.as_flattened_mut()[index] = mean.mean(*sum);
        *sum = M::slide(*sum, entering.as_flattened()[index], leaving.as_flattened()[index]);
    }
    *out = means;
}

struct Kept {
    width: usize,
    height: usize,
    half: usize,
    top: usize,
    ring: Vec<Pixel>,
    after: Vec<Pixel>,
}

impl Kept {
    fn new(pixels: &[Pixel], width: usize, half: usize, top: usize, count: usize) -> Self {
        let height = pixels.len() / width;
        let bottom = (top + count).min(height);
        let mut ring = vec![[0; 4]; half.saturating_add(1).min(height) * width];
        let slots = ring.len() / width;
        for row in top.saturating_sub(half)..top {
            ring[row % slots * width..][..width].copy_from_slice(&pixels[row * width..][..width]);
        }
        let after = pixels[bottom * width..bottom.saturating_add(half + 1).min(height) * width].to_vec();
        Self { width, height, half, top, ring, after }
    }

    fn down<M: Mean>(mut self, lines: &mut [Pixel], mean: M, mut finish: impl FnMut(&mut [Pixel])) {
        let (width, half, last) = (self.width, self.half, self.height - 1);
        let (count, slots) = (lines.len() / width, self.ring.len() / width);
        let bottom = self.top + count;
        let mut sums = vec![[[M::Sum::default(); 4]; LANES]; width.div_ceil(LANES)];
        let mut add = |line: &[Pixel], count: usize| {
            let sums = sums.as_flattened_mut().as_flattened_mut().iter_mut();
            sums.zip(line.as_flattened()).for_each(|(sum, &value)| *sum = M::add(*sum, value, count));
        };
        for row in self.top.saturating_sub(half)..=(self.top + half).min(last) {
            let above = if row == 0 { half.saturating_sub(self.top) } else { 0 };
            let below = if row == last { (self.top + half).saturating_sub(last) } else { 0 };
            let line = match row {
                _ if row < self.top => &self.ring[row % slots * width..],
                _ if row < bottom => &lines[(row - self.top) * width..],
                _ => &self.after[(row - bottom) * width..],
            };
            add(&line[..width], 1 + above + below);
        }
        for index in 0..count {
            let row = self.top + index;
            let (upper, lower) = lines.split_at_mut((index + 1) * width);
            let out = &mut upper[index * width..];
            self.ring[row % slots * width..][..width].copy_from_slice(out);
            let leaving = &self.ring[row.saturating_sub(half) % slots * width..][..width];
            let next = (row + half + 1).min(last);
            let entering = match next {
                _ if next <= row => leaving,
                _ if next < bottom => &lower[(next - row - 1) * width..][..width],
                _ => &self.after[(next - bottom) * width..][..width],
            };
            let (out, rest) = out.as_chunks_mut::<LANES>();
            let (entering, last_entering) = entering.as_chunks::<LANES>();
            let (leaving, last_leaving) = leaving.as_chunks::<LANES>();
            let (blocks, last_sums) = sums.split_at_mut(out.len());
            for (((sums, out), entering), leaving) in blocks.iter_mut().zip(out).zip(entering).zip(leaving) {
                step(mean, sums, out, entering, leaving);
            }
            if let [sums] = last_sums {
                let mut out = [[0; 4]; LANES];
                step(mean, sums, &mut out, &padded(last_entering), &padded(last_leaving));
                rest.copy_from_slice(&out[..rest.len()]);
            }
            if (index + 1) % LANES == 0 || index + 1 == count {
                finish(&mut lines[index / LANES * LANES * width..(index + 1) * width]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_reciprocals_round_every_possible_channel_sum() {
        for kernel in (3..=255).step_by(2) {
            let Some(short) = Short::new(kernel) else { continue };
            for sum in 0..=255 * kernel {
                let rounded = (sum + kernel / 2) / kernel;
                assert_eq!(short.mean(sum as u16), rounded as u8, "kernel {kernel}, sum {sum}");
            }
        }
        assert!(Short::new(3).is_some());
        assert!(Short::new(257).is_none());
    }

    fn naive_box_blur(pixels: &mut [u8], width: usize, height: usize, kernel: usize, passes: usize) {
        let k = kernel | 1;
        let half = k / 2;
        let row = width * 4;
        let mut temp = vec![0u8; height * row];
        let mean = |sum: u64| -> u8 {
            if k <= usize::from(u8::MAX) || k > LARGEST_FLOAT_KERNEL {
                ((sum + half as u64) / k as u64) as u8
            } else {
                ((sum as i32) as f32 * (1.0 / k as f32) + 8_388_608.0).to_bits() as u8
            }
        };
        for _ in 0..passes {
            for y in 0..height {
                for x in 0..width {
                    for c in 0..4 {
                        let mut sum = 0u64;
                        for dx in -(half as isize)..=(half as isize) {
                            let sx = (x as isize + dx).clamp(0, width as isize - 1) as usize;
                            sum += u64::from(pixels[y * row + sx * 4 + c]);
                        }
                        temp[y * row + x * 4 + c] = mean(sum);
                    }
                }
            }
            for y in 0..height {
                for x in 0..width {
                    for c in 0..4 {
                        let mut sum = 0u64;
                        for dy in -(half as isize)..=(half as isize) {
                            let sy = (y as isize + dy).clamp(0, height as isize - 1) as usize;
                            sum += u64::from(temp[sy * row + x * 4 + c]);
                        }
                        pixels[y * row + x * 4 + c] = mean(sum);
                    }
                }
            }
        }
    }

    #[test]
    fn box_blur_and_column_down_match_reference_across_edge_cases() {
        let mut state = 0x517c_c1b7_2722_0a95u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 32) as u8
        };
        for &(w, h) in &[(1, 1), (1, 17), (17, 1), (15, 19), (16, 16), (33, 29), (65, 37)] {
            for &kernel in &[3usize, 5, 15, 31, 255, 257] {
                for &passes in &[1usize, 2, 3] {
                    let src: Vec<u8> = (0..w * h * 4).map(|_| next()).collect();
                    let mut got = src.clone();
                    let mut want = src.clone();
                    box_blur(&mut got, w, h, w * 4, kernel, passes);
                    naive_box_blur(&mut want, w, h, kernel, passes);
                    assert_eq!(got, want, "{w}x{h} k={kernel} p={passes}");

                    if let Some(short) = Short::new(kernel | 1) {
                        let mut col: Vec<Pixel> = src.as_chunks::<4>().0.to_vec();
                        let mut row: Vec<Pixel> = col.clone();
                        let half = (kernel | 1) / 2;
                        let mut scratch = vec![[[0; 4]; LANES]; w];
                        for _ in 0..passes {
                            across(&mut col, w, half, short, &mut scratch);
                            let mut rows: Vec<&mut [Pixel]> = col.chunks_exact_mut(w).collect();
                            down(&mut rows, h, half, short);
                            across(&mut row, w, half, short, &mut scratch);
                            let kept = Kept::new(&row, w, half, 0, h);
                            kept.down(&mut row, short, |_| {});
                        }
                        assert_eq!(col, row, "col vs row {w}x{h} k={kernel} p={passes}");
                    }
                }
            }
        }
        let (w, h, bpr) = (35usize, 19usize, 35 * 4 + 12);
        let mut got = vec![0xA5u8; h * bpr];
        let mut src_packed = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w * 4 {
                let v = next();
                got[y * bpr + x] = v;
                src_packed.push(v);
            }
        }
        let mut want = src_packed;
        box_blur(&mut got, w, h, bpr, 8193, 2);
        naive_box_blur(&mut want, w, h, 8193, 2);
        for y in 0..h {
            assert_eq!(&got[y * bpr..y * bpr + w * 4], &want[y * w * 4..(y + 1) * w * 4]);
            assert!(got[y * bpr + w * 4..(y + 1) * bpr].iter().all(|&b| b == 0xA5));
        }
    }
}
