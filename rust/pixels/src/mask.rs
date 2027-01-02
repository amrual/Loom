use crate::runs::Runs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlphaMask {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl AlphaMask {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let count = width.checked_mul(height).filter(|&count| (1..=1 << 28).contains(&count))?;
        Some(Self { width, height, data: vec![0; count] })
    }

    pub fn filled(width: usize, height: usize) -> Option<Self> {
        let count = width.checked_mul(height).filter(|&count| (1..=1 << 28).contains(&count))?;
        Some(Self { width, height, data: vec![255; count] })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn fill_runs(&mut self, runs: &Runs) {
        if !runs.is_sound() {
            return;
        }
        let rows = runs.rows();
        let row_start = rows.start.max(0);
        let row_end = rows.end.min(self.height as i64);
        if row_start >= row_end {
            return;
        }
        let width_i = self.width as i64;
        for row in row_start..row_end {
            let dst_row = &mut self.data[row as usize * self.width..][..self.width];
            for run in runs.row(row) {
                let start = run.start.clamp(0, width_i) as usize;
                let end = run.end.clamp(0, width_i) as usize;
                if start >= end {
                    continue;
                }
                match to_alpha(run.value) {
                    0 => {}
                    255 => dst_row[start..end].fill(255),
                    cov => {
                        over_slice(&mut dst_row[start..end], cov, 255 - cov);
                    }
                }
            }
        }
    }

    pub fn intersect_runs(&mut self, runs: &Runs) {
        if !runs.is_sound() {
            return;
        }
        let width_i = self.width as i64;
        let rows = runs.rows();
        let row_start = rows.start.clamp(0, self.height as i64) as usize;
        let row_end = rows.end.clamp(row_start as i64, self.height as i64) as usize;
        self.data[..row_start * self.width].fill(0);
        self.data[row_end * self.width..].fill(0);
        for y in row_start..row_end {
            let dst_row = &mut self.data[y * self.width..][..self.width];
            let row_runs = runs.row(y as i64);
            if row_runs.is_empty() {
                dst_row.fill(0);
                continue;
            }
            let mut next = 0usize;
            for run in row_runs {
                let start = run.start.clamp(0, width_i) as usize;
                let end = run.end.clamp(0, width_i) as usize;
                if start >= end {
                    continue;
                }
                if start > next {
                    dst_row[next..start].fill(0);
                }
                match to_alpha(run.value) {
                    0 => dst_row[start..end].fill(0),
                    255 => {}
                    cov => {
                        scale_slice(&mut dst_row[start..end], cov);
                    }
                }
                next = next.max(end);
            }
            if next < self.width {
                dst_row[next..].fill(0);
            }
        }
    }

    pub fn intersect_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) || x1 <= x0 || y1 <= y0 {
            self.data.fill(0);
            return;
        }
        let left = x0.clamp(0.0, self.width as f32);
        let right = x1.clamp(0.0, self.width as f32);
        let top = y0.clamp(0.0, self.height as f32);
        let bottom = y1.clamp(0.0, self.height as f32);
        if right <= left || bottom <= top {
            self.data.fill(0);
            return;
        }
        let row_start = top.floor() as usize;
        let row_end = (bottom.ceil() as usize).min(self.height);
        let col_start = left.floor() as usize;
        let col_end = (right.ceil() as usize).min(self.width);
        self.data[..row_start * self.width].fill(0);
        self.data[row_end * self.width..].fill(0);
        for y in row_start..row_end {
            let dst_row = &mut self.data[y * self.width..][..self.width];
            dst_row[..col_start].fill(0);
            dst_row[col_end..].fill(0);
            if col_start >= col_end {
                continue;
            }
            let cov_y = (((y + 1) as f32).min(bottom) - (y as f32).max(top)).clamp(0.0, 1.0);
            if col_start + 1 == col_end {
                let cov_x = (((col_start + 1) as f32).min(right) - (col_start as f32).max(left)).clamp(0.0, 1.0);
                mul_alpha(&mut dst_row[col_start], to_alpha(cov_x * cov_y));
                continue;
            }
            let cov_l = ((col_start + 1) as f32 - left).clamp(0.0, 1.0) * cov_y;
            mul_alpha(&mut dst_row[col_start], to_alpha(cov_l));
            let mid = to_alpha(cov_y);
            match mid {
                0 => dst_row[col_start + 1..col_end - 1].fill(0),
                255 => {}
                c => {
                    scale_slice(&mut dst_row[col_start + 1..col_end - 1], c);
                }
            }
            let cov_r = (right - (col_end - 1) as f32).clamp(0.0, 1.0) * cov_y;
            mul_alpha(&mut dst_row[col_end - 1], to_alpha(cov_r));
        }
    }

    pub fn invert(&mut self) {
        for value in &mut self.data {
            *value = 255 - *value;
        }
    }
}

#[inline(always)]
fn to_alpha(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline(always)]
fn scale_byte(a: u8, b: u8) -> u8 {
    let product = u16::from(a) * u16::from(b) + 128;
    ((product + (product >> 8)) >> 8) as u8
}

#[inline(always)]
fn over_slice(dst: &mut [u8], cov: u8, inv: u8) {
    if dst.len() >= 16 {
        over_blocks(dst, cov, inv);
        return;
    }
    let s = u16::from(cov);
    let inv = u16::from(inv);
    for byte in dst {
        let d = *byte;
        if d == 0 {
            *byte = cov;
        } else if d < 255 {
            *byte = (s + (u16::from(d) * inv + 127) / 255) as u8;
        }
    }
}

#[inline(never)]
fn over_blocks(dst: &mut [u8], cov: u8, inv: u8) {
    let (blocks, rest) = dst.as_chunks_mut::<16>();
    for block in blocks {
        let (chunks, _) = block.as_chunks::<8>();
        let lo = u64::from_ne_bytes(chunks[0]);
        let hi = u64::from_ne_bytes(chunks[1]);
        if (lo & hi) == u64::MAX {
            continue;
        }
        if (lo | hi) == 0 {
            block.fill(cov);
            continue;
        }
        for byte in block {
            *byte = cov + scale_byte(*byte, inv);
        }
    }
    for byte in rest {
        let d = *byte;
        if d == 0 {
            *byte = cov;
        } else if d < 255 {
            *byte = cov + scale_byte(d, inv);
        }
    }
}

#[inline(always)]
fn scale_slice(dst: &mut [u8], factor: u8) {
    if dst.len() >= 16 {
        scale_blocks(dst, factor);
        return;
    }
    for byte in dst {
        if *byte != 0 {
            *byte = scale_byte(*byte, factor);
        }
    }
}

#[inline(never)]
fn scale_blocks(dst: &mut [u8], factor: u8) {
    let (blocks, rest) = dst.as_chunks_mut::<16>();
    for block in blocks {
        let (chunks, _) = block.as_chunks::<8>();
        let lo = u64::from_ne_bytes(chunks[0]);
        let hi = u64::from_ne_bytes(chunks[1]);
        if (lo | hi) == 0 {
            continue;
        }
        if (lo & hi) == u64::MAX {
            block.fill(factor);
            continue;
        }
        for byte in block {
            *byte = scale_byte(*byte, factor);
        }
    }
    for byte in rest {
        if *byte != 0 {
            *byte = scale_byte(*byte, factor);
        }
    }
}

#[inline(always)]
fn mul_alpha(dst: &mut u8, cov: u8) {
    match cov {
        0 => *dst = 0,
        255 => {}
        c if *dst != 0 => *dst = scale_byte(*dst, c),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::AlphaMask;
    use crate::canvas::Area;
    use crate::runs::{Runs, fill};

    #[test]
    fn alpha_mask_fill_intersect_and_invert() {
        assert!(AlphaMask::new(0, 4).is_none());
        assert!(AlphaMask::filled(4, 0).is_none());
        let mut mask = AlphaMask::new(8, 6).unwrap();
        assert_eq!((mask.width(), mask.height()), (8, 6));
        assert!(mask.data().iter().all(|&b| b == 0));

        let mut runs_a = Runs::new(1);
        runs_a.add(1, 5, 0.5);
        runs_a.end_row();
        runs_a.add(2, 6, 1.0);
        runs_a.end_row();
        mask.fill_runs(&runs_a);
        assert_eq!(mask.data()[8 + 1], 128);
        assert_eq!(mask.data()[8 + 5], 0);
        assert_eq!(mask.data()[16 + 2], 255);

        mask.fill_runs(&runs_a);
        assert_eq!(mask.data()[8 + 1], 192);
        assert_eq!(mask.data()[16 + 2], 255);

        let mut runs_b = Runs::new(1);
        runs_b.add(2, 4, 0.5);
        runs_b.end_row();
        runs_b.add(3, 5, 1.0);
        runs_b.end_row();
        mask.intersect_runs(&runs_b);
        assert_eq!(mask.data()[8 + 1], 0);
        assert_eq!(mask.data()[8 + 2], ((192u16 * 128 + 127) / 255) as u8);
        assert_eq!(mask.data()[8 + 4], 0);
        assert_eq!(mask.data()[16 + 2], 0);
        assert_eq!(mask.data()[16 + 3], 255);
        assert_eq!(mask.data()[16 + 5], 0);

        let before = mask.data().to_vec();
        mask.invert();
        for (a, b) in before.iter().zip(mask.data()) {
            assert_eq!(*b, 255 - *a);
        }
        mask.data_mut()[0] = 77;
        assert_eq!(mask.data()[0], 77);
    }

    #[test]
    fn alpha_mask_intersect_rect_matches_analytical_box_coverage() {
        let mut mask = AlphaMask::filled(12, 10).unwrap();
        mask.intersect_rect(2.25, 1.5, 8.75, 6.25);
        for y in 0..10 {
            let cy = (((y + 1) as f32).min(6.25) - (y as f32).max(1.5)).clamp(0.0, 1.0);
            for x in 0..12 {
                let cx = (((x + 1) as f32).min(8.75) - (x as f32).max(2.25)).clamp(0.0, 1.0);
                let expected = (cx * cy * 255.0).round() as u8;
                assert_eq!(mask.data()[y * 12 + x], expected, "at ({x}, {y})");
            }
        }

        let mut narrow = AlphaMask::filled(6, 4).unwrap();
        narrow.intersect_rect(2.2, 1.1, 2.7, 1.9);
        for y in 0..4 {
            for x in 0..6 {
                let expected = if x == 2 && y == 1 { (0.5_f32 * 0.8 * 255.0).round() as u8 } else { 0 };
                assert_eq!(narrow.data()[y * 6 + x], expected, "narrow at ({x}, {y})");
            }
        }

        let mut empty = AlphaMask::filled(4, 4).unwrap();
        empty.intersect_rect(3.0, 1.0, 2.0, 3.0);
        assert!(empty.data().iter().all(|&b| b == 0));

        let mut with_poly = AlphaMask::new(10, 10).unwrap();
        let rect = vec![[1.0, 1.0], [9.0, 1.0], [9.0, 9.0], [1.0, 9.0]];
        let runs = fill(&[rect], false, &Area { columns: 0..10, rows: 0..10 });
        with_poly.fill_runs(&runs);
        with_poly.intersect_rect(3.0, 3.0, 7.0, 7.0);
        for y in 0..10 {
            for x in 0..10 {
                let expected = if (3..7).contains(&x) && (3..7).contains(&y) { 255 } else { 0 };
                assert_eq!(with_poly.data()[y * 10 + x], expected, "poly at ({x}, {y})");
            }
        }
    }

    #[test]
    fn exact_shift_scaling_matches_division_and_handles_edge_widths_and_offsets() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let expected = ((u16::from(a) * u16::from(b) + 127) / 255) as u8;
                assert_eq!(super::scale_byte(a, b), expected, "a={a} b={b}");
            }
        }

        for width in [1usize, 15, 16, 17, 33, 64] {
            let height = 8usize;
            let init: Vec<u8> = (0..width * height)
                .map(|i| match i / width {
                    0 => 0,
                    1 => 255,
                    2 => if i % width == 7 { 128 } else { 0 },
                    3 => if i % width == 11 { 128 } else { 255 },
                    _ => ((i * 37 + 13) & 255) as u8,
                })
                .collect();
            let mut m_fill = AlphaMask::new(width, height).unwrap();
            let mut m_inter = AlphaMask::new(width, height).unwrap();
            let mut m_rect = AlphaMask::new(width, height).unwrap();
            m_fill.data_mut().copy_from_slice(&init);
            m_inter.data_mut().copy_from_slice(&init);
            m_rect.data_mut().copy_from_slice(&init);

            let mut ref_fill = init.clone();
            let mut ref_inter = init.clone();
            let mut ref_rect = init.clone();

            let mut runs = Runs::new(1);
            for _ in 1..7 {
                runs.add(0, width as i64, 0.4);
                runs.end_row();
            }
            let cov = super::to_alpha(0.4);
            let inv = 255 - u16::from(cov);
            for y in 1..7 {
                for x in 0..width {
                    let i = y * width + x;
                    let d = ref_fill[i];
                    ref_fill[i] = (u16::from(cov) + (u16::from(d) * inv + 127) / 255) as u8;
                    ref_inter[i] = ((u16::from(ref_inter[i]) * u16::from(cov) + 127) / 255) as u8;
                }
            }
            ref_inter[..width].fill(0);
            ref_inter[7 * width..].fill(0);

            m_fill.fill_runs(&runs);
            m_inter.intersect_runs(&runs);
            assert_eq!(m_fill.data(), &ref_fill[..], "fill width={width}");
            assert_eq!(m_inter.data(), &ref_inter[..], "inter width={width}");

            m_rect.intersect_rect(0.0, 1.25, width as f32, 6.75);
            for y in 0..height {
                let cy = (((y + 1) as f32).min(6.75) - (y as f32).max(1.25)).clamp(0.0, 1.0);
                let c = u16::from(super::to_alpha(cy));
                for x in 0..width {
                    let i = y * width + x;
                    ref_rect[i] = ((u16::from(ref_rect[i]) * c + 127) / 255) as u8;
                }
            }
            assert_eq!(m_rect.data(), &ref_rect[..], "rect width={width}");

            for top in [-20i64, 20] {
                let mut m_out = AlphaMask::new(width, height).unwrap();
                m_out.data_mut().copy_from_slice(&init);
                let mut out_runs = Runs::new(top);
                out_runs.add(0, width as i64, 1.0);
                out_runs.end_row();
                m_out.intersect_runs(&out_runs);
                assert!(m_out.data().iter().all(|&b| b == 0), "top={top}");
            }
        }
    }
}
