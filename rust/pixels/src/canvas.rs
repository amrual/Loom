use crate::blocks::{Colors, LANES, Levels, colors, in_blocks, over as over_block, padded, put_over, rounded, same};
use crate::grid::{Color, Level, color, levels, mix, times};
use crate::number::{least, most};
use crate::runs::{Edge, RowSink, Run, Runs, fill_edges_into};
use crate::strips::{AREA_PER_WORKER, share, workers};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub columns: Range<i64>,
    pub rows: Range<i64>,
}

impl Area {
    pub(crate) fn shared(&self, other: &Self) -> Self {
        let within = |a: &Range<i64>, b: &Range<i64>| {
            let start = a.start.max(b.start);
            start..a.end.min(b.end).max(start)
        };
        Self { columns: within(&self.columns, &other.columns), rows: within(&self.rows, &other.rows) }
    }

    pub(crate) fn joined(&self, other: &Self) -> Self {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }
        let around = |a: &Range<i64>, b: &Range<i64>| a.start.min(b.start)..a.end.max(b.end);
        Self { columns: around(&self.columns, &other.columns), rows: around(&self.rows, &other.rows) }
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty() || self.rows.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Canvas {
    whole: Area,
    used: Area,
    pixels: Vec<Level>,
}

impl Canvas {
    pub fn new(left: i64, top: i64, width: usize, height: usize) -> Option<Self> {
        let right = left.checked_add_unsigned(u64::try_from(width).ok()?)?;
        let bottom = top.checked_add_unsigned(u64::try_from(height).ok()?)?;
        let count = width.checked_mul(height).filter(|&count| (1..=1 << 28).contains(&count))?;
        let whole = Area { columns: left..right, rows: top..bottom };
        let used = Area { columns: left..left, rows: top..top };
        Some(Self { whole, used, pixels: vec![[0; 4]; count] })
    }

    pub fn from_pixels(left: i64, top: i64, width: usize, height: usize, pixels: Vec<[u8; 4]>) -> Option<Self> {
        let right = left.checked_add_unsigned(u64::try_from(width).ok()?)?;
        let bottom = top.checked_add_unsigned(u64::try_from(height).ok()?)?;
        let count = width.checked_mul(height).filter(|&count| (1..=1 << 28).contains(&count) && pixels.len() == count)?;
        let _ = count;
        let whole = Area { columns: left..right, rows: top..bottom };
        let used = whole.clone();
        Some(Self { whole, used, pixels })
    }

    pub fn from_bytes(left: i64, top: i64, width: usize, height: usize, bytes: &[u8]) -> Option<Self> {
        let mut canvas = Self::new(left, top, width, height)?;
        canvas.replace_bytes(bytes).then_some(canvas)
    }

    pub fn empty(&self) -> Self {
        let (left, top) = (self.whole.columns.start, self.whole.rows.start);
        let used = Area { columns: left..left, rows: top..top };
        Self { whole: self.whole.clone(), used, pixels: vec![[0; 4]; self.pixels.len()] }
    }

    pub fn clear(&mut self) {
        if !self.used.is_empty() {
            self.pixels.fill([0; 4]);
            let (left, top) = (self.whole.columns.start, self.whole.rows.start);
            self.used = Area { columns: left..left, rows: top..top };
        }
    }

    pub fn whole(&self) -> &Area {
        &self.whole
    }

    pub fn used(&self) -> &Area {
        &self.used
    }

    pub fn width(&self) -> usize {
        (self.whole.columns.end - self.whole.columns.start) as usize
    }

    pub fn height(&self) -> usize {
        (self.whole.rows.end - self.whole.rows.start) as usize
    }

    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        self.used = self.whole.clone();
        self.pixels.as_flattened_mut()
    }

    pub fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        self.used = self.whole.clone();
        &mut self.pixels
    }

    pub fn image(&self) -> crate::grid::Image<'_> {
        let width = self.width();
        crate::grid::Image {
            width,
            height: self.height(),
            bytes_per_row: width * 4,
            pixels: self.bytes(),
        }
    }

    pub fn clone_rect(&self, area: &Area) -> Option<Self> {
        let part = self.part(area);
        if part.is_empty() {
            return None;
        }
        let width = (part.columns.end - part.columns.start) as usize;
        let height = (part.rows.end - part.rows.start) as usize;
        let mut copy = Self::new(0, 0, width, height)?;
        let active = self.used.shared(&part);
        if active.is_empty() {
            return Some(copy);
        }
        let x0 = (active.columns.start - part.columns.start) as usize;
        let y0 = (active.rows.start - part.rows.start) as usize;
        let copy_w = (active.columns.end - active.columns.start) as usize;
        let copy_h = (active.rows.end - active.rows.start) as usize;
        for dy in 0..copy_h {
            let src = self.line(active.rows.start + dy as i64, &active.columns);
            let dst_start = (y0 + dy) * width + x0;
            copy.pixels[dst_start..dst_start + copy_w].copy_from_slice(src);
        }
        copy.used = Area {
            columns: x0 as i64..(x0 + copy_w) as i64,
            rows: y0 as i64..(y0 + copy_h) as i64,
        };
        Some(copy)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.pixels.into_flattened()
    }

    pub fn replace_bytes(&mut self, bytes: &[u8]) -> bool {
        let pixels = self.pixels.as_flattened_mut();
        if bytes.len() != pixels.len() {
            return false;
        }
        pixels.copy_from_slice(bytes);
        self.used = self.whole.clone();
        true
    }

    pub fn is_clear(&self) -> bool {
        self.used.rows.clone().all(|row| {
            let (blocks, tail) = self.line(row, &self.used.columns).as_chunks::<LANES>();
            blocks.iter().all(block_is_clear) && tail.iter().all(|level| *level == [0; 4])
        })
    }

    fn place(&self, row: i64, columns: &Range<i64>) -> Range<usize> {
        let start = (row - self.whole.rows.start) as usize * self.width();
        let left = self.whole.columns.start;
        start + (columns.start - left) as usize..start + (columns.end - left) as usize
    }

    pub(crate) fn line(&self, row: i64, columns: &Range<i64>) -> &[Level] {
        &self.pixels[self.place(row, columns)]
    }

    fn part(&self, area: &Area) -> Area {
        self.whole.shared(area)
    }

    pub(crate) fn change(&mut self, area: &Area, work: impl Fn(i64, i64, &mut [Level]) + Sync) {
        self.change_with(area, 1, |(), row, first, line| work(row, first, line));
    }

    pub(crate) fn change_with<State: Default>(
        &mut self,
        area: &Area,
        effort: usize,
        work: impl Fn(&mut State, i64, i64, &mut [Level]) + Sync,
    ) {
        let area = self.part(area);
        if area.is_empty() {
            return;
        }
        self.used = self.used.joined(&area);
        let width = self.width();
        let rows = (area.rows.end - area.rows.start) as usize;
        let columns = self.place(self.whole.rows.start, &area.columns);
        let first = self.place(area.rows.start, &self.whole.columns).start;
        let workers = workers(rows * columns.len() * effort, rows);
        let count = rows.div_ceil(workers);
        let lines = self.pixels[first..][..rows * width].chunks_mut(count * width);
        share(lines.enumerate(), workers, |(index, lines)| {
            let mut state = State::default();
            for (row, line) in (area.rows.start + (index * count) as i64..).zip(lines.chunks_exact_mut(width)) {
                work(&mut state, row, area.columns.start, &mut line[columns.clone()]);
            }
        });
    }

    pub fn replace(&mut self, area: &Area, other: &Self) {
        self.change(&other.part(area), |row, first, line| {
            line.copy_from_slice(other.line(row, &(first..first + line.len() as i64)));
        });
    }

    pub fn replace_rect(&mut self, area: &Area, bgra: &[u8], stride_pixels: usize) {
        let part = self.part(area);
        if part.is_empty() {
            return;
        }
        let pixels = bgra.as_chunks::<4>().0;
        let top = area.rows.start;
        let left = area.columns.start;
        self.change(&part, |row, first, line| {
            let src_y = (row - top) as usize;
            let src_x = (first - left) as usize;
            let start = src_y * stride_pixels + src_x;
            line.copy_from_slice(&pixels[start..start + line.len()]);
        });
    }

    pub fn combine_pixels(&mut self, area: &Area, other: &Self, mix: impl Fn([u8; 4], [u8; 4]) -> [u8; 4] + Sync) {
        self.change_with(&other.part(area), 8, |(), row, first, line| {
            let other = other.line(row, &(first..first + line.len() as i64));
            for (pixel, &source) in line.iter_mut().zip(other) {
                *pixel = mix(*pixel, source);
            }
        });
    }

    pub fn fill(&mut self, source: [f32; 4], coverage: &Runs) {
        if !(source[3] > 0.0 && coverage.is_sound()) {
            return;
        }
        self.change_runs(coverage, 1, |lut, _, _, value, out| over_color(out, times(source, value), Some(lut)));
    }

    pub fn fill_masked(&mut self, source: [f32; 4], coverage: &Runs, mask: &[u8]) {
        if !(source[3] > 0.0 && coverage.is_sound()) || mask.len() != self.pixels.len() {
            return;
        }
        let width = self.width();
        let whole_left = self.whole.columns.start;
        let whole_top = self.whole.rows.start;
        self.change_with(&coverage.area(), 1, |table: &mut Option<Table>, row, first, line| {
            let last = first + line.len() as i64;
            let mask_base = (row - whole_top) as usize * width + (first - whole_left) as usize;
            let mask_line = &mask[mask_base..mask_base + line.len()];
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if columns.is_empty() {
                    continue;
                }
                let run_source = if run.value == 1.0 { source } else { times(source, run.value) };
                if !(run_source[3] > 0.0) {
                    continue;
                }
                let solid = (run_source[3] == 1.0).then(|| levels(times(run_source, 255.0)));
                let place = (columns.start - first) as usize..(columns.end - first) as usize;
                blend_mask_row(&mut line[place.clone()], &mask_line[place], run_source, solid, table);
            }
        });
    }

    pub fn fill_rect(&mut self, area: &Area, source: [f32; 4]) {
        if !(source[3] > 0.0) {
            return;
        }
        self.change_with(area, 1, |lut: &mut Table, _, _, line| {
            over_color(line, source, Some(lut));
        });
    }

    pub fn fill_mask(&mut self, area: &Area, source: [f32; 4], mask: &[u8], stride: usize) {
        if !(source[3] > 0.0) {
            return;
        }
        let part = self.part(area);
        if part.is_empty() {
            return;
        }
        let Some(src_w) = area.columns.end.checked_sub(area.columns.start).and_then(|v| usize::try_from(v).ok()) else {
            return;
        };
        let Some(src_h) = area.rows.end.checked_sub(area.rows.start).and_then(|v| usize::try_from(v).ok()) else {
            return;
        };
        let valid = stride >= src_w
            && src_h
                .checked_sub(1)
                .and_then(|last| last.checked_mul(stride))
                .and_then(|base| base.checked_add(src_w))
                .is_some_and(|end| end <= mask.len());
        if !valid {
            return;
        }
        let orig_left = area.columns.start;
        let orig_top = area.rows.start;
        let solid = (source[3] == 1.0).then(|| levels(times(source, 255.0)));
        let rows_count = (part.rows.end - part.rows.start) as usize;
        let cols_count = (part.columns.end - part.columns.start) as usize;
        if rows_count < 2 || rows_count.saturating_mul(cols_count) < AREA_PER_WORKER.saturating_mul(2) {
            let mut table = None;
            let width = self.width();
            let col_start = (part.columns.start - self.whole.columns.start) as usize;
            let mut first_row = self.whole.rows.end;
            let mut last_row = self.whole.rows.start;
            let mut min_col = part.columns.end;
            let mut max_col = part.columns.start;
            let mut row_start = (part.rows.start - self.whole.rows.start) as usize * width;
            for row in part.rows.clone() {
                let line = &mut self.pixels[row_start + col_start..][..cols_count];
                let mask_start = (row - orig_top) as usize * stride + (part.columns.start - orig_left) as usize;
                if let Some((first_x, last_x)) =
                    blend_mask_row(line, &mask[mask_start..mask_start + cols_count], source, solid, &mut table)
                {
                    first_row = first_row.min(row);
                    last_row = row + 1;
                    min_col = min_col.min(part.columns.start + first_x as i64);
                    max_col = max_col.max(part.columns.start + last_x as i64);
                }
                row_start += width;
            }
            if first_row < last_row {
                self.used = self.used.joined(&Area {
                    columns: min_col..max_col,
                    rows: first_row..last_row,
                });
            }
            return;
        }
        let Some(min_cov) = (1u8..=255).find(|&c| source[3] * BYTE_PART[usize::from(c)] > 0.0) else {
            return;
        };
        let mut active_rows = None::<Range<i64>>;
        let mut min_col = part.columns.end;
        let mut max_col = part.columns.start;
        for row in part.rows.clone() {
            let mask_start = (row - orig_top) as usize * stride + (part.columns.start - orig_left) as usize;
            let mask_row = &mask[mask_start..mask_start + cols_count];
            if let Some(first_nz) = mask_row.iter().position(|&b| b >= min_cov) {
                let last_nz = mask_row.iter().rposition(|&b| b >= min_cov).unwrap();
                min_col = min_col.min(part.columns.start + first_nz as i64);
                max_col = max_col.max(part.columns.start + last_nz as i64 + 1);
                active_rows = Some(match active_rows {
                    Some(r) => r.start..row + 1,
                    None => row..row + 1,
                });
            }
        }
        let Some(rows) = active_rows else {
            return;
        };
        let tight = Area { columns: min_col..max_col, rows };
        self.change_with(&tight, 1, |table: &mut Option<Table>, row, first, line| {
            let mask_start = (row - orig_top) as usize * stride + (first - orig_left) as usize;
            blend_mask_row(line, &mask[mask_start..mask_start + line.len()], source, solid, table);
        });
    }

    pub(crate) fn change_runs(
        &mut self,
        coverage: &Runs,
        effort: usize,
        work: impl Fn(&mut Table, i64, i64, f32, &mut [Level]) + Sync,
    ) {
        self.change_with(&coverage.area(), effort, |table: &mut Table, row, first, line| {
            let last = first + line.len() as i64;
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if !columns.is_empty() {
                    let place = (columns.start - first) as usize..(columns.end - first) as usize;
                    work(table, row, columns.start, run.value, &mut line[place]);
                }
            }
        });
    }

    pub(crate) fn fill_edges_direct<const QUANTIZED: bool>(
        &mut self,
        edges: Vec<Edge>,
        even_odd: bool,
        clip_area: &Area,
        source: Color,
    ) {
        if !(source[3] > 0.0) {
            return;
        }
        let part = self.part(clip_area);
        if part.is_empty() {
            return;
        }
        let canvas_width = self.width();
        let whole_left = self.whole.columns.start;
        let whole_top = self.whole.rows.start;
        let clip_left = part.columns.start;
        let clip_right = part.columns.end;
        let clip_top = part.rows.start;
        let is_clear = self.used.shared(&part).is_empty();
        let solid = if QUANTIZED {
            let s = levels(times(source, 255.0));
            (s[3] == 255).then_some(s)
        } else {
            (source[3] == 1.0).then(|| levels(times(source, 255.0)))
        };
        let cov_color: [Color; 9] = std::array::from_fn(|k| {
            let c = times(source, k as f32 * 0.125);
            if QUANTIZED { color(levels(times(c, 255.0))) } else { c }
        });
        let cov_solid: [Level; 9] = std::array::from_fn(|k| {
            levels(times(times(source, k as f32 * 0.125), 255.0))
        });
        let pixels = &mut self.pixels;
        let mut joined = self.used.clone();
        fill_edges_into(
            edges,
            even_odd,
            &part,
            |ranges| {
                let mut sinks = Vec::with_capacity(ranges.len());
                let mut cur_row_in_part = 0i64;
                let part_start_idx = (clip_top - whole_top) as usize * canvas_width;
                let mut rest = &mut pixels[part_start_idx..];
                for r in ranges {
                    if r.start > cur_row_in_part {
                        let skip = (r.start - cur_row_in_part) as usize * canvas_width;
                        let (_, next) = rest.split_at_mut(skip);
                        rest = next;
                    }
                    let len = (r.end - r.start) as usize * canvas_width;
                    let (slice, next) = rest.split_at_mut(len);
                    rest = next;
                    cur_row_in_part = r.end;
                    sinks.push(CanvasRowSink::<QUANTIZED> {
                        pixels: slice,
                        clip_top,
                        slice_base_row: clip_top + r.start,
                        whole_left,
                        clip_left,
                        clip_right,
                        stride: canvas_width,
                        source,
                        solid,
                        cov_color,
                        cov_solid,
                        lut: Table::default(),
                        is_clear,
                        min_col: clip_right,
                        max_col: clip_left,
                        first_row: clip_top + r.end,
                        last_row: clip_top + r.start,
                        cur_row: clip_top + r.start,
                        cur_row_off: 0,
                        track_steady: false,
                        cur_spans: Vec::new(),
                        last_spans: Vec::new(),
                    });
                }
                sinks
            },
            |sinks| {
                for s in sinks {
                    if s.first_row < s.last_row && s.min_col < s.max_col {
                        joined = joined.joined(&Area {
                            columns: s.min_col..s.max_col,
                            rows: s.first_row..s.last_row,
                        });
                    }
                }
            },
        );
        self.used = joined;
    }

    pub fn composite(&mut self, other: &Self, opacity: f32) {
        self.change(&other.used, |row, first, line| {
            let end = first + line.len() as i64;
            over_levels(line, first, &[Run { start: first, end, value: opacity }], other.line(row, &(first..end)));
        });
    }

    pub fn keep(&mut self, coverage: &Runs) {
        if !coverage.is_sound() {
            return;
        }
        let Area { columns, rows } = &self.used;
        let width = (columns.end - columns.start) as usize;
        let mut effort = 1;
        if width * (rows.end - rows.start) as usize >= 2 * AREA_PER_WORKER {
            let mut changed = 0;
            for row in rows.clone() {
                let kept = match coverage.row(row) {
                    [run] if run.value == 1.0 => {
                        let first = run.start.max(columns.start);
                        let last = run.end.min(columns.end);
                        (last.max(first) - first) as usize
                    }
                    _ => 0,
                };
                changed += width - kept;
                if changed >= AREA_PER_WORKER {
                    break;
                }
            }
            if changed == 0 {
                return;
            }
            effort = usize::from(changed >= AREA_PER_WORKER);
        }
        self.change_with(&self.used.clone(), effort, |(), row, first, line| {
            let (last, mut next) = (first + line.len() as i64, 0);
            for run in coverage.row(row) {
                let columns = run.start.max(first)..run.end.min(last);
                if columns.is_empty() {
                    continue;
                }
                let (start, end) = ((columns.start - first) as usize, (columns.end - first) as usize);
                line[next.min(start)..start].fill([0; 4]);
                line[start..end].iter_mut().for_each(|level| *level = faded(*level, run.value));
                next = end;
            }
            line[next..].fill([0; 4]);
        });
    }

    pub fn apply_mask(&mut self, mask: &[u8]) {
        if mask.len() != self.pixels.len() || self.used.is_empty() {
            return;
        }
        let width = self.width();
        let whole_left = self.whole.columns.start;
        let whole_top = self.whole.rows.start;
        self.change(&self.used.clone(), |row, first, line| {
            let start = (row - whole_top) as usize * width + (first - whole_left) as usize;
            let mask_row = &mask[start..start + line.len()];
            let (blocks, rest) = line.as_chunks_mut::<LANES>();
            let (mask_blocks, mask_rest) = mask_row.as_chunks::<LANES>();
            for (block, masks) in blocks.iter_mut().zip(mask_blocks) {
                mask_block(block, masks);
            }
            for (level, &m) in rest.iter_mut().zip(mask_rest) {
                *level = scale_level(*level, u16::from(m));
            }
        });
    }

    pub fn keep_alpha(&mut self, stencil: &Self) {
        self.mask_alpha::<false>(stencil);
    }

    pub fn drop_alpha(&mut self, stencil: &Self) {
        self.mask_alpha::<true>(stencil);
    }

    fn mask_alpha<const INVERT: bool>(&mut self, stencil: &Self) {
        self.change(&self.used.clone(), |row, first, line| {
            let stencil = stencil.line(row, &(first..first + line.len() as i64));
            let (blocks, rest) = line.as_chunks_mut::<LANES>();
            let (s_blocks, s_rest) = stencil.as_chunks::<LANES>();
            for (block, st) in blocks.iter_mut().zip(s_blocks) {
                let alphas = st.map(|[_, _, _, alpha]| if INVERT { 255 - alpha } else { alpha });
                mask_block(block, &alphas);
            }
            for (level, &[_, _, _, alpha]) in rest.iter_mut().zip(s_rest) {
                let amount = if INVERT { 255 - u16::from(alpha) } else { u16::from(alpha) };
                *level = scale_level(*level, amount);
            }
        });
    }

    pub fn cross(&mut self, old: &Self, part: f32) {
        self.change(&self.used.joined(&old.used), |row, first, line| {
            let old = old.line(row, &(first..first + line.len() as i64));
            if part == 1.0 || ((0.0..=1.0).contains(&part) && line == old) {
                return;
            }
            if part == 0.0 {
                return line.copy_from_slice(old);
            }
            if part == 0.5 {
                for (to, &from) in line.as_flattened_mut().iter_mut().zip(old.as_flattened()) {
                    *to = (u16::from(*to) + u16::from(from)).div_ceil(2) as u8;
                }
                return;
            }
            let blend = |a, b| levels(times(mix(color(a), color(b), part), 255.0));
            for (out, input) in line.chunks_mut(LANES).zip(old.chunks(LANES)) {
                if out.first_chunk().is_some_and(block_is_uniform) && input.first_chunk().is_some_and(block_is_uniform)
                {
                    let value = blend(input[0], out[0]);
                    out.fill(value);
                } else {
                    for (level, &old) in out.iter_mut().zip(input) {
                        *level = blend(old, *level);
                    }
                }
            }
        });
    }
}

struct CanvasRowSink<'a, const QUANTIZED: bool> {
    pixels: &'a mut [Level],
    clip_top: i64,
    slice_base_row: i64,
    whole_left: i64,
    clip_left: i64,
    clip_right: i64,
    stride: usize,
    source: Color,
    solid: Option<Level>,
    cov_color: [Color; 9],
    cov_solid: [Level; 9],
    lut: Table,
    is_clear: bool,
    min_col: i64,
    max_col: i64,
    first_row: i64,
    last_row: i64,
    cur_row: i64,
    cur_row_off: usize,
    track_steady: bool,
    cur_spans: Vec<(i64, i64, f32)>,
    last_spans: Vec<(i64, i64, f32)>,
}

impl<const QUANTIZED: bool> CanvasRowSink<'_, QUANTIZED> {
    #[inline(always)]
    fn blend_span(&mut self, start: i64, end: i64, value: f32) {
        let s = start.max(self.clip_left);
        let e = end.min(self.clip_right);
        if s >= e || !(value > 0.0) {
            return;
        }
        let off = self.cur_row_off + (s - self.whole_left) as usize;
        let len = (e - s) as usize;
        let out = &mut self.pixels[off..off + len];
        let drew = if value == 1.0 {
            if let Some(filled) = self.solid {
                out.fill(filled);
                true
            } else if QUANTIZED {
                let q = self.cov_solid[8];
                if q[3] == 0 {
                    false
                } else if self.is_clear || q[3] == 255 {
                    out.fill(q);
                    true
                } else {
                    over_color(out, self.cov_color[8], Some(&mut self.lut));
                    true
                }
            } else if self.is_clear {
                out.fill(self.cov_solid[8]);
                true
            } else {
                over_color(out, self.source, Some(&mut self.lut));
                true
            }
        } else {
            let k = (value * 8.0) as usize;
            if (1..=8).contains(&k) && (k as f32 * 0.125) == value {
                let c = self.cov_color[k];
                let q = self.cov_solid[k];
                if QUANTIZED {
                    if q[3] == 0 {
                        false
                    } else if self.is_clear || q[3] == 255 {
                        out.fill(q);
                        true
                    } else if out.len() == 1 && out[0] == [0; 4] {
                        out[0] = q;
                        true
                    } else {
                        over_color(out, c, Some(&mut self.lut));
                        true
                    }
                } else if self.is_clear {
                    out.fill(q);
                    true
                } else if c[3] > 0.0 {
                    if c[3] == 1.0 {
                        out.fill(q);
                    } else if out.len() == 1 && out[0] == [0; 4] {
                        out[0] = q;
                    } else {
                        over_color(out, c, Some(&mut self.lut));
                    }
                    true
                } else {
                    false
                }
            } else {
                let c = times(self.source, value);
                if QUANTIZED {
                    let q = levels(times(c, 255.0));
                    if q[3] == 0 {
                        false
                    } else if self.is_clear || q[3] == 255 {
                        out.fill(q);
                        true
                    } else if out.len() == 1 && out[0] == [0; 4] {
                        out[0] = q;
                        true
                    } else {
                        over_color(out, color(q), Some(&mut self.lut));
                        true
                    }
                } else if c[3] > 0.0 {
                    if self.is_clear || c[3] == 1.0 {
                        out.fill(levels(times(c, 255.0)));
                    } else if out.len() == 1 && out[0] == [0; 4] {
                        out[0] = levels(times(c, 255.0));
                    } else {
                        over_color(out, c, Some(&mut self.lut));
                    }
                    true
                } else {
                    false
                }
            }
        };
        if drew {
            if s < self.min_col {
                self.min_col = s;
            }
            if e > self.max_col {
                self.max_col = e;
            }
            if self.cur_row < self.first_row {
                self.first_row = self.cur_row;
            }
            if self.cur_row + 1 > self.last_row {
                self.last_row = self.cur_row + 1;
            }
        }
    }
}

impl<const QUANTIZED: bool> RowSink for CanvasRowSink<'_, QUANTIZED> {
    #[inline(always)]
    fn start_row(&mut self, row: i64, track_steady: bool) {
        self.cur_row = self.clip_top + row;
        self.cur_row_off = (self.cur_row - self.slice_base_row) as usize * self.stride;
        self.track_steady = track_steady;
        if track_steady {
            self.cur_spans.clear();
        }
    }

    #[inline(always)]
    fn span(&mut self, start: i64, end: i64, value: f32) {
        if self.track_steady {
            self.cur_spans.push((start, end, value));
        }
        self.blend_span(start, end, value);
    }

    #[inline(always)]
    fn end_row(&mut self, _row: i64) {
        if self.track_steady {
            std::mem::swap(&mut self.last_spans, &mut self.cur_spans);
            self.track_steady = false;
        }
    }

    #[inline(always)]
    fn repeat_row(&mut self, row: i64) {
        self.cur_row = self.clip_top + row;
        self.cur_row_off = (self.cur_row - self.slice_base_row) as usize * self.stride;
        let spans = std::mem::take(&mut self.last_spans);
        for &(s, e, v) in &spans {
            self.blend_span(s, e, v);
        }
        self.last_spans = spans;
    }
}

#[inline(always)]
fn over(source: Color, under: Level) -> Level {
    let (under, rest) = (color(under), 1.0 - source[3]);
    levels(std::array::from_fn(|channel| (source[channel] + under[channel] * rest) * 255.0))
}

pub(crate) struct Table {
    source: Option<[u32; 4]>,
    levels: [[u8; 256]; 4],
}

impl Default for Table {
    fn default() -> Self {
        Self { source: None, levels: [[0; 256]; 4] }
    }
}

impl Table {
    fn prepare(&mut self, source: Color) {
        let key = source.map(f32::to_bits);
        if self.source == Some(key) {
            return;
        }
        let source = same(source);
        for first in (0..256).step_by(LANES) {
            let under: Levels = std::array::from_fn(|lane| [(first + lane) as u8; 4]);
            let result = rounded(&over_block(&source, &colors(&under)));
            for (lane, level) in result.iter().enumerate() {
                for (channel, &value) in level.iter().enumerate() {
                    self.levels[channel][first + lane] = value;
                }
            }
        }
        self.source = Some(key);
    }
}

const TABLE_FROM: usize = 32;

pub(crate) const BYTE_PART: [f32; 256] = {
    let mut parts = [0.0; 256];
    let mut i = 0;
    while i < 256 {
        parts[i] = i as f32 / 255.0;
        i += 1;
    }
    parts
};

fn blend_mask_row(
    line: &mut [Level],
    mask_row: &[u8],
    source: Color,
    solid: Option<Level>,
    table: &mut Option<Table>,
) -> Option<(usize, usize)> {
    let len = mask_row.len();
    let mut x = 0;
    let mut first = len;
    let mut last = 0;
    while x < len {
        while let Some(chunk) = mask_row[x..].first_chunk::<8>() {
            if u64::from_ne_bytes(*chunk) != 0 {
                break;
            }
            x += 8;
        }
        while x < len && mask_row[x] == 0 {
            x += 1;
        }
        if x >= len {
            break;
        }
        let start = x;
        let cov = mask_row[x];
        x += 1;
        let fill = u64::from_ne_bytes([cov; 8]);
        while let Some(chunk) = mask_row[x..].first_chunk::<8>() {
            if u64::from_ne_bytes(*chunk) != fill {
                break;
            }
            x += 8;
        }
        while x < len && mask_row[x] == cov {
            x += 1;
        }
        if cov == 255
            && let Some(filled) = solid
        {
            line[start..x].fill(filled);
            first = first.min(start);
            last = x;
        } else {
            let color = if cov == 255 {
                source
            } else {
                times(source, BYTE_PART[usize::from(cov)])
            };
            if color[3] > 0.0 {
                let span = &mut line[start..x];
                if color[3] == 1.0 {
                    span.fill(levels(times(color, 255.0)));
                } else if span.len() < LANES / 2 {
                    for pixel in span {
                        *pixel = over(color, *pixel);
                    }
                } else if span.len() < TABLE_FROM {
                    over_color(span, color, None);
                } else {
                    let lut = table.get_or_insert_with(Table::default);
                    over_color(span, color, Some(lut));
                }
                first = first.min(start);
                last = x;
            }
        }
    }
    (first < last).then_some((first, last))
}

#[inline(always)]
fn blocks_equal(a: &Levels, b: &Levels) -> bool {
    let a = a.as_flattened();
    let b = b.as_flattened();
    let (ac, _) = a.as_chunks::<8>();
    let (bc, _) = b.as_chunks::<8>();
    let mut diff = 0u64;
    for (x, y) in ac.iter().zip(bc) {
        diff |= u64::from_ne_bytes(*x) ^ u64::from_ne_bytes(*y);
    }
    diff == 0
}

#[inline(always)]
fn block_is_clear(block: &Levels) -> bool {
    let (chunks, _) = block.as_flattened().as_chunks::<8>();
    let mut acc = 0u64;
    for x in chunks {
        acc |= u64::from_ne_bytes(*x);
    }
    acc == 0
}

#[inline(always)]
fn block_is_uniform(block: &Levels) -> bool {
    let first = u32::from_ne_bytes(block[0]);
    let pair = u64::from(first) | (u64::from(first) << 32);
    let (chunks, _) = block.as_flattened().as_chunks::<8>();
    let mut diff = 0u64;
    for x in chunks {
        diff |= u64::from_ne_bytes(*x) ^ pair;
    }
    diff == 0
}

pub(crate) fn over_color(out: &mut [Level], source: Color, table: Option<&mut Table>) {
    if source[3] == 1.0 {
        out.fill(levels(times(source, 255.0)));
    } else if source[3] > 0.0 && out.len() < LANES / 2 {
        out.iter_mut().for_each(|out| *out = over(source, *out));
    } else if source[3] > 0.0 {
        if let Some(table) = table.filter(|_| out.len() >= TABLE_FROM) {
            table.prepare(source);
            let [b, g, r, a] = &table.levels;
            let mut last_px = u32::from_ne_bytes(out[0]).wrapping_add(1);
            let mut last_out = [0; 4];
            in_blocks(out, |_, block| {
                let first = u32::from_ne_bytes(block[0]);
                if first == last_px && block_is_uniform(block) {
                    *block = [last_out; LANES];
                    return;
                }
                if block[LANES - 1] == block[0] && block_is_uniform(block) {
                    let p = block[0];
                    last_px = first;
                    last_out = [
                        b[usize::from(p[0])],
                        g[usize::from(p[1])],
                        r[usize::from(p[2])],
                        a[usize::from(p[3])],
                    ];
                    *block = [last_out; LANES];
                } else {
                    for dst in block.iter_mut() {
                        let p = *dst;
                        *dst = [
                            b[usize::from(p[0])],
                            g[usize::from(p[1])],
                            r[usize::from(p[2])],
                            a[usize::from(p[3])],
                        ];
                    }
                }
            });
            return;
        }
        let mut last = [[0; 4]; LANES];
        let source_block = same(source);
        let mut result = rounded(&source_block);
        in_blocks(out, |_, block| {
            if !blocks_equal(block, &last) {
                last = *block;
                result = if block_is_uniform(&last) {
                    [over(source, last[0]); LANES]
                } else {
                    rounded(&over_block(&source_block, &colors(block)))
                };
            }
            *block = result;
        });
    }
}

#[inline(always)]
fn blend_table_block(
    block: &mut Levels,
    ids: [usize; LANES],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    lut: Option<&mut Table>,
) {
    if value == 1.0 {
        if let Some(solid) = precomputed {
            if all_opaque || block_is_clear(block) {
                for (level, id) in block.iter_mut().zip(ids) {
                    *level = solid[id];
                }
                return;
            }
        }
        let first = ids[0];
        if ids[LANES - 1] == first && ids.iter().all(|&id| id == first) {
            let c = table[first];
            if c[3] == 0.0 {
                return;
            }
            if c[3] == 1.0 {
                let filled = precomputed.map_or_else(|| levels(times(c, 255.0)), |s| s[first]);
                block.fill(filled);
                return;
            }
            over_color(block, c, lut);
            return;
        }
        let mut sources = [0.0; LANES * 4];
        let mut min_alpha = 1.0f32;
        let mut max_alpha = 0.0f32;
        for (source, id) in sources.as_chunks_mut::<4>().0.iter_mut().zip(ids) {
            let c = table[id];
            let a = c[3];
            if a < min_alpha {
                min_alpha = a;
            }
            if a > max_alpha {
                max_alpha = a;
            }
            *source = c;
        }
        if max_alpha == 0.0 {
            return;
        }
        if min_alpha == 1.0 {
            if let Some(solid) = precomputed {
                for (level, id) in block.iter_mut().zip(ids) {
                    *level = solid[id];
                }
            } else {
                *block = rounded(&sources);
            }
            return;
        }
        let under = if block_is_uniform(block) {
            same(color(block[0]))
        } else {
            colors(block)
        };
        let result = rounded(&over_block(&sources, &under));
        if min_alpha > 0.0 {
            *block = result;
        } else {
            for ((level, new), source) in block.iter_mut().zip(result).zip(sources.as_chunks::<4>().0) {
                if source[3] > 0.0 {
                    *level = new;
                }
            }
        }
        return;
    }
    let mut sources = [0.0; LANES * 4];
    for (source, id) in sources.as_chunks_mut::<4>().0.iter_mut().zip(ids) {
        *source = times(table[id], value);
    }
    let under = if block_is_uniform(block) {
        same(color(block[0]))
    } else {
        colors(block)
    };
    let result = rounded(&over_block(&sources, &under));
    for ((level, new), source) in block.iter_mut().zip(result).zip(sources.as_chunks::<4>().0) {
        if source[3] > 0.0 {
            *level = new;
        }
    }
}

pub(crate) fn over_table_axial(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    across: &[f64],
    down: f64,
    inv_length: f64,
    step_fn: impl Fn(f64) -> usize,
) {
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let (xs_blocks, xs_rest) = across.as_chunks::<LANES>();
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        for (block, xs) in blocks.iter_mut().zip(xs_blocks) {
            let p0 = (xs[0] + down) * inv_length;
            let p1 = (xs[LANES - 1] + down) * inv_length;
            if p0 <= 0.0 && p1 <= 0.0 {
                block.fill(solid[0]);
            } else if p0 >= 1.0 && p1 >= 1.0 {
                block.fill(solid[solid.len() - 1]);
            } else {
                for (level, &a) in block.iter_mut().zip(xs) {
                    *level = solid[step_fn((a + down) * inv_length)];
                }
            }
        }
        for (out, &a) in rest.iter_mut().zip(xs_rest) {
            *out = solid[step_fn((a + down) * inv_length)];
        }
        return;
    }
    for (block, xs) in blocks.iter_mut().zip(xs_blocks) {
        let p0 = (xs[0] + down) * inv_length;
        let p1 = (xs[LANES - 1] + down) * inv_length;
        if p0 <= 0.0 && p1 <= 0.0 {
            let c = if value == 1.0 { table[0] } else { times(table[0], value) };
            if c[3] > 0.0 {
                over_color(block, c, lut.as_deref_mut());
            }
            continue;
        }
        if p0 >= 1.0 && p1 >= 1.0 {
            let last = table.len() - 1;
            let c = if value == 1.0 { table[last] } else { times(table[last], value) };
            if c[3] > 0.0 {
                over_color(block, c, lut.as_deref_mut());
            }
            continue;
        }
        let ids: [usize; LANES] = std::array::from_fn(|lane| step_fn((xs[lane] + down) * inv_length));
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (out, &a) in rest.iter_mut().zip(xs_rest) {
        let id = step_fn((a + down) * inv_length);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

#[cold]
#[inline(never)]
fn conic_step_exact(y: f64, x: f64, turn: f64, last: usize) -> usize {
    let angle = (y.atan2(x) - turn) / (2.0 * std::f64::consts::PI);
    let part = most(0.0, least(1.0, angle - angle.floor()));
    let at = part * last as f64;
    let whole = at as usize;
    whole + usize::from(at - whole as f64 >= 0.5)
}

#[inline(always)]
fn conic_ids(
    xs: &[f32; LANES],
    xs64: &[f64; LANES],
    y: f64,
    turn: f64,
    turn_turns: f32,
    last: usize,
) -> [usize; LANES] {
    const INV_TAU: f32 = (1.0 / (2.0 * std::f64::consts::PI)) as f32;
    const C0: f32 = 0.999_977_26 * INV_TAU;
    const C1: f32 = -0.332_623_47 * INV_TAU;
    const C2: f32 = 0.193_543_46 * INV_TAU;
    const C3: f32 = -0.116_432_87 * INV_TAU;
    const C4: f32 = 0.052_653_32 * INV_TAU;
    const C5: f32 = -0.011_721_20 * INV_TAU;
    let yf = y as f32;
    let ay = yf.abs();
    let y_neg = yf.is_sign_negative();
    let y_ok = yf.is_finite();
    let last_f = last as f32;
    let half_guard = 0.004_f32.max(last_f * 2.0e-6);
    let frac_guard = 1e-5_f32.max(half_guard / last_f);
    let mut fracs = [0.0f32; LANES];
    let mut dens = [0.0f32; LANES];
    for i in 0..LANES {
        let x = xs[i];
        let ax = x.abs();
        let num = ax.min(ay);
        let den = ax.max(ay);
        dens[i] = den;
        let z = num / den;
        let z2 = z * z;
        let a = z * (C0 + z2 * (C1 + z2 * (C2 + z2 * (C3 + z2 * (C4 + z2 * C5)))));
        let oct = if ay > ax { 0.25 - a } else { a };
        let angle = if x >= 0.0 { oct } else { 0.5 - oct };
        let signed = if y_neg { 1.0 - angle } else { angle };
        let mut frac = signed - turn_turns;
        frac += if frac < 0.0 { 1.0 } else { 0.0 };
        fracs[i] = frac;
    }
    let mut ids = [0usize; LANES];
    let mut bad_mask = 0u16;
    for i in 0..LANES {
        let frac = fracs[i];
        let den = dens[i];
        let at = frac * last_f;
        let whole = at as u32;
        let f = at - whole as f32;
        ids[i] = (whole + u32::from(f >= 0.5)) as usize;
        let ok = y_ok
            && xs[i].is_finite()
            && den.is_normal()
            && frac > frac_guard
            && frac < 1.0 - frac_guard
            && (f - 0.5).abs() > half_guard;
        bad_mask |= u16::from(!ok) << i;
    }
    while bad_mask != 0 {
        let i = bad_mask.trailing_zeros() as usize;
        bad_mask &= bad_mask - 1;
        ids[i] = conic_step_exact(y, xs64[i], turn, last);
    }
    ids
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn over_table_conic(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    across_f32: &[f32],
    across: &[f64],
    down: f64,
    turn: f64,
    turn_turns: f32,
) {
    if table.is_empty() {
        return;
    }
    let last = table.len() - 1;
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let (xs_blocks, _) = across_f32.as_chunks::<LANES>();
    let (xs64_blocks, xs64_rest) = across.as_chunks::<LANES>();
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        for ((block, xs), xs64) in blocks.iter_mut().zip(xs_blocks).zip(xs64_blocks) {
            let ids = conic_ids(xs, xs64, down, turn, turn_turns, last);
            for (level, id) in block.iter_mut().zip(ids) {
                *level = solid[id];
            }
        }
        for (out, &x) in rest.iter_mut().zip(xs64_rest) {
            *out = solid[conic_step_exact(down, x, turn, last)];
        }
        return;
    }
    for ((block, xs), xs64) in blocks.iter_mut().zip(xs_blocks).zip(xs64_blocks) {
        let ids = conic_ids(xs, xs64, down, turn, turn_turns, last);
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (out, &x) in rest.iter_mut().zip(xs64_rest) {
        let id = conic_step_exact(down, x, turn, last);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

#[cold]
#[inline(never)]
fn radial_step_exact(x: f64, y: f64, down_sq: f64, safe: bool, last: usize) -> usize {
    let part = if safe { (x * x + down_sq).sqrt() } else { x.hypot(y) };
    let at = most(0.0, least(1.0, part)) * last as f64;
    let whole = at as usize;
    whole + usize::from(at - whole as f64 >= 0.5)
}

#[inline(always)]
fn radial_ids(
    xs: &[f32; LANES],
    xs64: &[f64; LANES],
    down: f64,
    down_sq: f64,
    safe: bool,
    last: usize,
) -> [usize; LANES] {
    if !safe {
        return std::array::from_fn(|i| radial_step_exact(xs64[i], down, down_sq, false, last));
    }
    let last_f = last as f32;
    let d2 = down_sq as f32;
    let half_guard = 0.0006_f32.max(last_f * 1.0e-6);
    let r_guard = 1e-5_f32.max(half_guard / last_f);
    let inner = 1.0 - r_guard;
    let mut rs = [0.0f32; LANES];
    for i in 0..LANES {
        let a = xs[i];
        rs[i] = (a * a + d2).sqrt();
    }
    let mut fracs = [0.0f32; LANES];
    let mut raw = [0u32; LANES];
    for i in 0..LANES {
        let at = rs[i] * last_f;
        let whole = at as u32;
        let f = at - whole as f32;
        fracs[i] = f;
        raw[i] = whole + u32::from(f >= 0.5);
    }
    let mut bad_mask = 0u16;
    for i in 0..LANES {
        let ok = rs[i] >= 1e-6_f32 && rs[i] < inner && (fracs[i] - 0.5).abs() > half_guard;
        bad_mask |= u16::from(!ok) << i;
    }
    let mut ids = raw.map(|id| id as usize);
    while bad_mask != 0 {
        let i = bad_mask.trailing_zeros() as usize;
        bad_mask &= bad_mask - 1;
        ids[i] = radial_step_exact(xs64[i], down, down_sq, true, last);
    }
    ids
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn over_table_radial(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    across_f32: &[f32],
    across: &[f64],
    down: f64,
    safe_across: bool,
) {
    if table.is_empty() {
        return;
    }
    let last = table.len() - 1;
    let down_ok = down.is_finite() && down.abs() < 1e100;
    let down_sq = if down_ok { down * down } else { f64::NAN };
    let safe = safe_across && down_ok;
    if down_sq >= 1.0 {
        if all_opaque && value == 1.0 && let Some(solid) = precomputed {
            out.fill(solid[last]);
        } else {
            let c = if value == 1.0 { table[last] } else { times(table[last], value) };
            if c[3] > 0.0 {
                over_color(out, c, lut);
            }
        }
        return;
    }
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let (xs_blocks, _) = across_f32.as_chunks::<LANES>();
    let (xs64_blocks, xs64_rest) = across.as_chunks::<LANES>();
    let is_block_outside = |p0: f64, p1: f64| {
        safe && ((p0 >= 0.0 && p1 >= 0.0) || (p0 <= 0.0 && p1 <= 0.0)) && {
            let m = p0.abs().min(p1.abs());
            m * m + down_sq >= 1.0
        }
    };
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        let last_px = solid[last];
        for ((block, xs), xs64) in blocks.iter_mut().zip(xs_blocks).zip(xs64_blocks) {
            if is_block_outside(xs64[0], xs64[LANES - 1]) {
                block.fill(last_px);
                continue;
            }
            let ids = radial_ids(xs, xs64, down, down_sq, safe, last);
            for (level, id) in block.iter_mut().zip(ids) {
                *level = solid[id];
            }
        }
        for (out, &x) in rest.iter_mut().zip(xs64_rest) {
            *out = solid[radial_step_exact(x, down, down_sq, safe, last)];
        }
        return;
    }
    for ((block, xs), xs64) in blocks.iter_mut().zip(xs_blocks).zip(xs64_blocks) {
        if is_block_outside(xs64[0], xs64[LANES - 1]) {
            let c = if value == 1.0 { table[last] } else { times(table[last], value) };
            if c[3] > 0.0 {
                over_color(block, c, lut.as_deref_mut());
            }
            continue;
        }
        let ids = radial_ids(xs, xs64, down, down_sq, safe, last);
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (out, &x) in rest.iter_mut().zip(xs64_rest) {
        let id = radial_step_exact(x, down, down_sq, safe, last);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

pub(crate) fn over_table(
    out: &mut [Level],
    value: f32,
    table: &[Color],
    precomputed: Option<&[Level]>,
    all_opaque: bool,
    mut lut: Option<&mut Table>,
    index: impl Fn(usize) -> usize,
) {
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let whole = blocks.len() * LANES;
    if all_opaque && value == 1.0 && let Some(solid) = precomputed {
        for (n, block) in blocks.iter_mut().enumerate() {
            let base = n * LANES;
            for (lane, level) in block.iter_mut().enumerate() {
                *level = solid[index(base + lane)];
            }
        }
        for (lane, out) in rest.iter_mut().enumerate() {
            *out = solid[index(whole + lane)];
        }
        return;
    }
    for (n, block) in blocks.iter_mut().enumerate() {
        let base = n * LANES;
        let ids: [usize; LANES] = std::array::from_fn(|lane| index(base + lane));
        blend_table_block(block, ids, value, table, precomputed, all_opaque, lut.as_deref_mut());
    }
    for (lane, out) in rest.iter_mut().enumerate() {
        let id = index(whole + lane);
        let source = if value == 1.0 { table[id] } else { times(table[id], value) };
        if source[3] > 0.0 {
            *out = if source[3] == 1.0 || *out == [0; 4] {
                if value == 1.0 && let Some(solid) = precomputed {
                    solid[id]
                } else {
                    levels(times(source, 255.0))
                }
            } else {
                over(source, *out)
            };
        }
    }
}

pub(crate) fn over_levels(out: &mut [Level], first: i64, runs: &[Run], sources: &[Level]) {
    let (mut last, mut result) = (([[0; 4]; LANES], [0.0; LANES], [[0; 4]; LANES]), [[0; 4]; LANES]);
    in_parts(out, first, runs, |index, parts, block| {
        let levels = padded(&sources[index..]);
        let alpha = levels.map(|pixel| pixel[3]);
        if alpha == [0; LANES] {
            return;
        }
        let full = *parts == [1.0; LANES];
        if full && alpha == [255; LANES] {
            *block = levels;
            return;
        }
        let levels = levels.map(|level| {
            let level = u32::from_le_bytes(level);
            if level >> 24 > 0 { level.to_le_bytes() } else { [0; 4] }
        });
        if full {
            put_over(block, &levels, 0);
        } else {
            if last != (levels, *parts, *block) {
                last = (levels, *parts, *block);
                put_parts(block, &colors(&levels), parts);
                result = *block;
            }
            *block = result;
        }
    });
}

pub(crate) fn over_runs(out: &mut [Level], first: i64, runs: &[Run], source: impl Fn(usize) -> Colors) {
    in_parts(out, first, runs, |index, parts, block| put_parts(block, &source(index), parts));
}

fn in_parts(out: &mut [Level], first: i64, mut runs: &[Run], mut work: impl FnMut(usize, &[f32; LANES], &mut Levels)) {
    if let [run] = runs
        && run.start <= first
        && run.end >= first + out.len() as i64
    {
        if run.value != 0.0 {
            let parts = [run.value; LANES];
            in_blocks(out, |index, block| work(index, &parts, block));
        }
        return;
    }
    in_blocks(out, |index, block| {
        let start = first + index as i64;
        let end = start + LANES as i64;
        while runs.first().is_some_and(|run| run.end <= start) {
            runs = &runs[1..];
        }
        let mut parts = [0.0; LANES];
        for run in runs.iter().take_while(|run| run.start < end) {
            parts[(run.start.max(start) - start) as usize..(run.end.min(end) - start) as usize].fill(run.value);
        }
        if parts != [0.0; LANES] {
            work(index, &parts, block);
        }
    });
}

#[inline(always)]
fn put_parts(out: &mut Levels, source: &Colors, parts: &[f32; LANES]) {
    for ((out, source), &part) in out.iter_mut().zip(source.as_chunks::<4>().0).zip(parts) {
        let source = times(*source, part);
        let level = over(source, *out);
        *out = if source[3] > 0.0 { level } else { *out };
    }
}

#[inline(always)]
fn mask_block(block: &mut Levels, masks: &[u8; LANES]) {
    let (chunks, _) = masks.as_chunks::<8>();
    let lo = u64::from_ne_bytes(chunks[0]);
    let hi = u64::from_ne_bytes(chunks[1]);
    if (lo & hi) == u64::MAX {
        return;
    }
    if (lo | hi) == 0 {
        block.fill([0; 4]);
        return;
    }
    for (level, &m) in block.iter_mut().zip(masks) {
        *level = scale_level(*level, u16::from(m));
    }
}

#[inline(always)]
fn scale_level(level: Level, amount: u16) -> Level {
    level.map(|channel| {
        let product = u16::from(channel) * amount + 128;
        ((product + (product >> 8)) >> 8) as u8
    })
}

#[inline(always)]
fn faded(level: Level, part: f32) -> Level {
    if part < 1.0 {
        if part > 0.0 { levels(color(level).map(|value| value * part * 255.0)) } else { [0; 4] }
    } else {
        level
    }
}

#[cfg(test)]
mod tests {
    use super::{Table, over, over_color, over_table, over_table_axial};
    use crate::grid::{Color, Level, levels, times};

    fn scalar_over_table(out: &mut [Level], value: f32, table: &[Color], index: impl Fn(usize) -> usize) {
        for (i, pixel) in out.iter_mut().enumerate() {
            let source = times(table[index(i)], value);
            if source[3] > 0.0 {
                *pixel = over(source, *pixel);
            }
        }
    }

    #[test]
    fn transitions_match_the_scalar_mix_for_every_byte_pair_and_flat_runs() {
        use super::Canvas;
        use crate::grid::{color, mix};

        let mut old = Canvas::new(-3, 5, 273, 257).unwrap();
        let mut new = old.empty();
        for y in 0..257 {
            for x in 0..273 {
                let (a, b) = (y as u8, x.min(255) as u8);
                old.pixels[y * 273 + x] = [a, a, 255 - a, a / 2];
                new.pixels[y * 273 + x] = if y == 256 { old.pixels[y * 273 + x] } else { [b, 255 - b, a, b] };
            }
        }
        old.used = old.whole.clone();
        new.used = new.whole.clone();
        for part in [0.0, 0.37, 0.5, 0.875, 1.0, 1.2, f32::NAN] {
            let mut shown = new.clone();
            shown.cross(&old, part);
            for ((&a, &b), &actual) in old.pixels.iter().zip(&new.pixels).zip(&shown.pixels) {
                assert_eq!(actual, levels(times(mix(color(a), color(b), part), 255.0)));
            }
        }
    }

    #[test]
    fn clear_tiles_check_every_channel_in_blocks_and_short_rows() {
        use super::{Area, Canvas, LANES};

        for width in [1, LANES - 1, LANES, LANES + 1, LANES * 3 + 7] {
            let mut canvas = Canvas::new(-13, 5, width + 12, 7).unwrap();
            let area = Area { columns: -8..-8 + width as i64, rows: 6..10 };
            let mut bytes = vec![0; width * 4 * 4];
            canvas.replace_rect(&area, &bytes, width);
            assert!(canvas.is_clear());
            for i in 0..bytes.len() {
                bytes[i] = 1;
                canvas.replace_rect(&area, &bytes, width);
                assert!(!canvas.is_clear(), "width {width}, byte {i}");
                bytes[i] = 0;
            }
            canvas.replace_rect(&area, &bytes, width);
            assert!(canvas.is_clear());
        }
    }

    #[test]
    fn alpha_stencils_match_fading_for_every_byte_pair() {
        use super::{Canvas, faded};
        let mut kept = Canvas::new(-3, 5, 256, 256).unwrap();
        let mut stencil = kept.empty();
        let source: Vec<_> = (0..=255u8).map(|n| [n, 255 - n, n / 2, n]).collect();
        let mask: Vec<_> = (0..=255u8).flat_map(|a| [[0, 0, 0, a]; 256]).collect();
        assert!(kept.replace_bytes(source.repeat(256).as_flattened()));
        assert!(stencil.replace_bytes(mask.as_flattened()));
        let mut dropped = kept.clone();
        kept.keep_alpha(&stencil);
        dropped.drop_alpha(&stencil);
        for (index, [_, _, _, alpha]) in mask.into_iter().enumerate() {
            let pixel = source[index % 256];
            assert_eq!(kept.pixels[index], faded(pixel, f32::from(alpha) / 255.0));
            assert_eq!(dropped.pixels[index], faded(pixel, f32::from(255 - alpha) / 255.0));
        }
    }

    #[test]
    fn combining_pixels_is_clipped_to_both_canvas_origins() {
        use super::{Area, Canvas};
        let mut base = Canvas::new(-4, 2, 8, 6).unwrap();
        let mut over = Canvas::new(-2, 0, 3, 5).unwrap();
        assert!(base.replace_bytes(&[12; 8 * 6 * 4]));
        assert!(over.replace_bytes(&[41; 3 * 5 * 4]));
        base.combine_pixels(&Area { columns: -1..4, rows: 1..4 }, &over, |a, b| {
            std::array::from_fn(|i| a[i] + b[i])
        });
        for row in 2..8 {
            for col in -4..4 {
                let expected = if (-1..1).contains(&col) && (2..4).contains(&row) { 53 } else { 12 };
                assert_eq!(base.line(row, &(col..col + 1)), &[[expected; 4]]);
            }
        }
    }

    #[test]
    fn picture_rows_match_scalar_blending_across_block_boundaries() {
        use super::{LANES, Run, over_levels};
        use crate::grid::color;

        let first = -7;
        for len in 1..=3 * LANES + 1 {
            for alpha in [Some(255), Some(0), None] {
                let source: Vec<_> = (0..len)
                    .map(|i| {
                        let a = alpha.unwrap_or([0, 1, 80, 254, 255][i % 5]);
                        [i as u8, 27, 90, a]
                    })
                    .collect();
                for (inset, value) in [(0, 1.), (0, 0.6), (0, 0.), (1, 1.)] {
                    let run = Run { start: first + inset, end: first + len as i64, value };
                    let mut row = vec![[23, 65, 19, 145]; len];
                    let mut expected = row.clone();
                    for (dst, &src) in expected.iter_mut().zip(&source).skip(inset as usize) {
                        if src[3] != 0 && value > 0. {
                            *dst = over(times(color(src), value), *dst);
                        }
                    }
                    over_levels(&mut row, first, &[run], &source);
                    assert_eq!(row, expected);
                }
            }
        }
    }

    #[test]
    fn over_color_matches_scalar_across_lengths_and_backgrounds() {
        let sources: [Color; 4] = [
            [0.2, 0.4, 0.6, 0.75],
            [0.1, 0.0, 0.3, 0.35],
            [0.8, 0.5, 0.2, 1.0],
            [0.0, 0.0, 0.0, 0.0],
        ];
        let mut lut = Table::default();
        for &source in &sources {
            for len in [1usize, 7, 16, 31, 32, 65] {
                for mode in 0..3 {
                    let initial: Vec<Level> = (0..len)
                        .map(|i| match mode {
                            0 => [0; 4],
                            1 => [40, 120, 200, 255],
                            _ => [(i * 17) as u8, (i * 31) as u8, (i * 53) as u8, ((i * 29) | 1) as u8],
                        })
                        .collect();
                    let mut expected = initial.clone();
                    if source[3] > 0.0 {
                        for pixel in &mut expected {
                            *pixel = over(source, *pixel);
                        }
                    }
                    let mut with_lut = initial.clone();
                    over_color(&mut with_lut, source, Some(&mut lut));
                    assert_eq!(with_lut, expected);
                    let mut without_lut = initial;
                    over_color(&mut without_lut, source, None);
                    assert_eq!(without_lut, expected);
                }
            }
        }
    }

    #[test]
    fn over_table_and_axial_match_scalar_across_stops_and_backgrounds() {
        let table: Vec<Color> = (0..64)
            .map(|i| {
                let a = match i {
                    0..=15 => 0.0,
                    16..=47 => (i - 15) as f32 / 33.0,
                    _ => 1.0,
                };
                [0.25 * a, 0.6 * a, 0.9 * a, a]
            })
            .collect();
        let precomputed: Vec<Level> = table.iter().map(|&c| levels(times(c, 255.0))).collect();
        let step_fn = |part: f64| {
            let at = part.clamp(0.0, 1.0) * 63.0;
            let whole = at as usize;
            whole + usize::from(at - whole as f64 >= 0.5)
        };
        let mut lut = Table::default();
        for value in [1.0f32, 0.5] {
            for mode in 0..3 {
                let initial: Vec<Level> = (0..99)
                    .map(|i| match mode {
                        0 => [0; 4],
                        1 => [30, 90, 150, 220],
                        _ => [(i * 13) as u8, (i * 29) as u8, (i * 47) as u8, (i * 7) as u8],
                    })
                    .collect();
                let across: Vec<f64> = (0..99).map(|i| i as f64 * 0.02 - 0.4).collect();
                let down = 0.05;
                let inv_length = 1.0;

                let mut expected = initial.clone();
                scalar_over_table(&mut expected, value, &table, |at| step_fn((across[at] + down) * inv_length));

                let mut got_axial = initial.clone();
                over_table_axial(
                    &mut got_axial,
                    value,
                    &table,
                    Some(&precomputed),
                    false,
                    Some(&mut lut),
                    &across,
                    down,
                    inv_length,
                    step_fn,
                );
                assert_eq!(got_axial, expected);

                let mut got_general = initial;
                over_table(
                    &mut got_general,
                    value,
                    &table,
                    Some(&precomputed),
                    false,
                    Some(&mut lut),
                    |at| step_fn((across[at] + down) * inv_length),
                );
                assert_eq!(got_general, expected);
            }
        }
    }

    #[test]
    fn over_table_conic_matches_exact_atan2_across_edge_cases() {
        use super::{conic_ids, conic_step_exact, over_table_conic, LANES};
        use std::f64::consts::PI;

        let special_xs = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            1e-200,
            -1e-200,
            1e-40,
            1e200,
            -1e200,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            0.5,
            -0.5,
            0.7071067811865476,
            -0.7071067811865476,
        ];
        let special_ys = [0.0, -0.0, 1.0, -1.0, 1e-200, 1e200, f64::INFINITY, f64::NAN, 0.3, -0.7];
        let turns = [0.0, -PI, PI, 2.0 * PI, 0.7, -2.3, 12345.6789, f64::NAN, f64::INFINITY];
        let xs_f32: [f32; LANES] = special_xs.map(|x| x as f32);
        for &turn in &turns {
            let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
            for &y in &special_ys {
                let got = conic_ids(&xs_f32, &special_xs, y, turn, turn_turns, 1023);
                for (i, &x) in special_xs.iter().enumerate() {
                    let want = conic_step_exact(y, x, turn, 1023);
                    assert_eq!(got[i], want, "edge x={x} y={y} turn={turn}");
                }
            }
        }
        assert_eq!(conic_step_exact(f64::NAN, 1.0, 0.0, 1023), 1023);
        assert_eq!(conic_step_exact(1.0, f64::NAN, 0.0, 1023), 1023);
        assert_eq!(conic_step_exact(1.0, 1.0, f64::NAN, 1023), 1023);
        for &(x, y) in &[(1e-45_f64, 2e-45_f64), (3.4e-42, 1.3e-42), (2e-45, 6e-46)] {
            let xs64 = [x; LANES];
            let xs32 = xs64.map(|v| v as f32);
            let got = conic_ids(&xs32, &xs64, y, 0.0, 0.0, 1023);
            let want = conic_step_exact(y, x, 0.0, 1023);
            assert!(got.iter().all(|&id| id == want), "subnormal x={x} y={y}: {got:?} vs {want}");
        }
        {
            let xs64 = [1.0_f64; LANES];
            let xs32 = xs64.map(|v| v as f32);
            let turn = 0.336_251_179_8;
            let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
            let got = conic_ids(&xs32, &xs64, 0.877, turn, turn_turns, 16383);
            let want = conic_step_exact(0.877, 1.0, turn, 16383);
            assert!(got.iter().all(|&id| id == want), "large last: {got:?} vs {want}");
        }
        let mut empty_out = [[7, 8, 9, 255]; 4];
        over_table_conic(&mut empty_out, 1.0, &[], None, true, None, &[1.0; 4], &[1.0; 4], 0.5, 0.0, 0.0);
        assert_eq!(empty_out, [[7, 8, 9, 255]; 4]);
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        for &turn in &[0.0, 0.7, -1.2345, 3.141592653589793, 2.1] {
            let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
            for _ in 0..2000 {
                let y = ((next() >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
                let xs64: [f64; LANES] = std::array::from_fn(|_| {
                    ((next() >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
                });
                let xs32 = xs64.map(|x| x as f32);
                let got = conic_ids(&xs32, &xs64, y, turn, turn_turns, 1023);
                for i in 0..LANES {
                    assert_eq!(got[i], conic_step_exact(y, xs64[i], turn, 1023));
                }
            }
        }
        let table: Vec<Color> = (0..1024)
            .map(|i| {
                let t = i as f32 / 1023.0;
                [t * 0.8, (1.0 - t) * 0.7, 0.5 * (t + 0.2), if i % 3 == 0 { 1.0 } else { 0.65 }]
            })
            .collect();
        let precomputed: Vec<Level> = table.iter().map(|&c| levels(times(c, 255.0))).collect();
        let across: Vec<f64> = (0..99).map(|i| (i as f64 + 0.5) / 99.0 - 0.5).collect();
        let across_f32: Vec<f32> = across.iter().map(|&x| x as f32).collect();
        let mut lut = Table::default();
        for value in [1.0f32, 0.6] {
            for down in [-0.35, 0.0, 0.27] {
                let turn = 0.7;
                let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
                let initial: Vec<Level> =
                    (0..99).map(|i| [(i * 11) as u8, (i * 23) as u8, (i * 37) as u8, 220]).collect();
                let mut expected = initial.clone();
                scalar_over_table(&mut expected, value, &table, |at| {
                    conic_step_exact(down, across[at], turn, 1023)
                });
                let mut got = initial;
                over_table_conic(
                    &mut got,
                    value,
                    &table,
                    Some(&precomputed),
                    false,
                    Some(&mut lut),
                    &across_f32,
                    &across,
                    down,
                    turn,
                    turn_turns,
                );
                assert_eq!(got, expected);
            }
        }
        let mut opaque_got = vec![[0u8; 4]; 99];
        let mut opaque_want = vec![[0u8; 4]; 99];
        let turn = 1.4;
        let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
        over_table_conic(
            &mut opaque_got,
            1.0,
            &table,
            Some(&precomputed),
            true,
            Some(&mut lut),
            &across_f32,
            &across,
            0.13,
            turn,
            turn_turns,
        );
        for (i, pixel) in opaque_want.iter_mut().enumerate() {
            *pixel = precomputed[conic_step_exact(0.13, across[i], turn, 1023)];
        }
        assert_eq!(opaque_got, opaque_want);
    }

    #[test]
    fn replace_rect_matches_replace_across_randomized_subrects() {
        use super::{Area, Canvas};
        let mut seed: u64 = 0x517c_c1b7_2722_0a95;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        for case in 0..200 {
            let ox = (next() % 41) as i64 - 20;
            let oy = (next() % 41) as i64 - 20;
            let w = (next() % 64) as usize + 1;
            let h = (next() % 64) as usize + 1;
            let mut got = Canvas::new(ox, oy, w, h).unwrap();
            let mut want = Canvas::new(ox, oy, w, h).unwrap();
            let init: Vec<u8> = (0..w * h * 4).map(|_| (next() >> 32) as u8).collect();
            got.replace_bytes(&init);
            want.replace_bytes(&init);

            let ax = ox + (next() % (w as u64 + 16)) as i64 - 8;
            let ay = oy + (next() % (h as u64 + 16)) as i64 - 8;
            let aw = (next() % 48) as usize + 1;
            let ah = (next() % 48) as usize + 1;
            let stride = aw + (next() % 13) as usize;
            let src_bgra: Vec<u8> = (0..stride * ah * 4).map(|_| (next() >> 24) as u8).collect();
            let area = Area {
                columns: ax..ax + aw as i64,
                rows: ay..ay + ah as i64,
            };

            let mut packed = vec![0u8; aw * ah * 4];
            for y in 0..ah {
                packed[y * aw * 4..(y + 1) * aw * 4]
                    .copy_from_slice(&src_bgra[y * stride * 4..y * stride * 4 + aw * 4]);
            }
            let mut other = Canvas::new(ax, ay, aw, ah).unwrap();
            other.replace_bytes(&packed);
            want.replace(&area, &other);
            got.replace_rect(&area, &src_bgra, stride);

            assert_eq!(got.bytes(), want.bytes(), "pixel mismatch in case {case}");
            assert_eq!(got.used(), want.used(), "used area mismatch in case {case}");
        }
    }

    #[test]
    fn byte_part_table_matches_exact_division() {
        for i in 0..=255u8 {
            assert_eq!(super::BYTE_PART[usize::from(i)].to_bits(), (f32::from(i) / 255.0).to_bits());
        }
    }

    #[test]
    fn fill_mask_and_fill_rect_match_fill_across_edges_and_coverage() {
        use super::{Area, Canvas};
        use crate::runs::{Run, Runs};

        let fill_with_runs = |canvas: &mut Canvas, area: &Area, source: Color, mask: &[u8], stride: usize| {
            let mut rows = Runs::default();
            rows.top = area.rows.start;
            let width = (area.columns.end - area.columns.start) as usize;
            for y in area.rows.clone() {
                let start = (y - area.rows.start) as usize * stride;
                let row = &mask[start..start + width];
                let mut x = area.columns.start;
                for same in row.chunk_by(|a, b| a == b) {
                    let end = x + same.len() as i64;
                    if same[0] != 0 {
                        rows.runs.push(Run { start: x, end, value: f32::from(same[0]) / 255.0 });
                    }
                    x = end;
                }
                rows.ends.push(rows.runs.len());
            }
            canvas.fill(source, &rows);
        };

        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        for case in 0..80 {
            let ox = (next() % 21) as i64 - 10;
            let oy = (next() % 21) as i64 - 10;
            let w = (next() % 64) as usize + 1;
            let h = (next() % 48) as usize + 1;
            let mut got = Canvas::new(ox, oy, w, h).unwrap();
            let mut want = Canvas::new(ox, oy, w, h).unwrap();
            if case % 3 != 0 {
                let init: Vec<u8> = (0..w * h * 4).map(|_| (next() >> 32) as u8).collect();
                got.replace_bytes(&init);
                want.replace_bytes(&init);
            }
            let ax = ox + (next() % (w as u64 + 16)) as i64 - 8;
            let ay = oy + (next() % (h as u64 + 16)) as i64 - 8;
            let aw = (next() % 80) as usize + 1;
            let ah = (next() % 48) as usize + 1;
            let stride = aw + (next() % 9) as usize;
            let mask: Vec<u8> = match case % 5 {
                0 => vec![0; stride * ah],
                1 => vec![255; stride * ah],
                2 => (0..stride * ah).map(|i| (i % 256) as u8).collect(),
                3 => (0..stride * ah).map(|i| if i % 13 < 9 { 0 } else { ((i * 37) % 256) as u8 }).collect(),
                _ => (0..stride * ah).map(|_| (next() >> 40) as u8).collect(),
            };
            let a = match case % 4 {
                0 => 0.0,
                1 => 1.0,
                _ => ((next() % 254) + 1) as f32 / 255.0,
            };
            let source = [
                ((next() % 256) as f32 / 255.0) * a,
                ((next() % 256) as f32 / 255.0) * a,
                ((next() % 256) as f32 / 255.0) * a,
                a,
            ];
            let area = Area { columns: ax..ax + aw as i64, rows: ay..ay + ah as i64 };
            got.fill_mask(&area, source, &mask, stride);
            fill_with_runs(&mut want, &area, source, &mask, stride);
            assert_eq!(got.bytes(), want.bytes(), "fill_mask mismatch in case {case}");
            if case % 3 == 0 && case % 5 == 0 {
                assert!(got.used().is_empty(), "empty mask expanded used in case {case}");
            }

            let mut got_rect = Canvas::new(ox, oy, w, h).unwrap();
            let mut want_rect = Canvas::new(ox, oy, w, h).unwrap();
            let full_mask = vec![255u8; aw * ah];
            got_rect.fill_rect(&area, source);
            fill_with_runs(&mut want_rect, &area, source, &full_mask, aw);
            assert_eq!(got_rect.bytes(), want_rect.bytes(), "fill_rect mismatch in case {case}");
            assert_eq!(got_rect.used(), want_rect.used(), "fill_rect used mismatch in case {case}");
        }

        let area = Area { columns: 0..512, rows: 0..512 };
        let mut big_got = Canvas::new(0, 0, 512, 512).unwrap();
        let mut big_want = Canvas::new(0, 0, 512, 512).unwrap();
        let mut big_mask = vec![0u8; 512 * 512];
        for y in 16..496 {
            for x in 20..492 {
                big_mask[y * 512 + x] = ((x * 7 + y * 13) % 256) as u8;
            }
        }
        let source = [0.2 * 0.6, 0.5 * 0.6, 0.9 * 0.6, 0.6];
        big_got.fill_mask(&area, source, &big_mask, 512);
        fill_with_runs(&mut big_want, &area, source, &big_mask, 512);
        assert_eq!(big_got.bytes(), big_want.bytes());
        assert_eq!(big_got.used(), &Area { columns: 20..492, rows: 16..496 });

        let mut big_zero = Canvas::new(0, 0, 512, 512).unwrap();
        big_zero.fill_mask(&area, source, &vec![0u8; 512 * 512], 512);
        assert!(big_zero.used().is_empty());
        assert!(big_zero.is_clear());

        let par_area = Area { columns: 0..1024, rows: 0..512 };
        let mut par_got = Canvas::new(0, 0, 1024, 512).unwrap();
        let mut par_want = Canvas::new(0, 0, 1024, 512).unwrap();
        let mut par_mask = vec![0u8; 1024 * 512];
        for y in 12..500 {
            for x in 24..1000 {
                par_mask[y * 1024 + x] = ((x * 5 + y * 11) % 256) as u8;
            }
        }
        par_got.fill_mask(&par_area, source, &par_mask, 1024);
        fill_with_runs(&mut par_want, &par_area, source, &par_mask, 1024);
        assert_eq!(par_got.bytes(), par_want.bytes());
        assert_eq!(par_got.used(), &Area { columns: 24..1000, rows: 12..500 });

        let mut extreme = Canvas::new(0, 0, 8, 8).unwrap();
        extreme.fill_mask(&Area { columns: i64::MIN..i64::MAX, rows: 0..1 }, source, &[255; 8], 8);
        assert!(extreme.used().is_empty());
    }

    #[test]
    fn bytes_mut_clear_image_from_pixels_and_clone_rect() {
        use super::{Area, Canvas};

        let pixels = vec![[10, 20, 30, 255], [40, 50, 60, 128], [70, 80, 90, 255], [1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]];
        let mut canvas = Canvas::from_pixels(-2, 3, 3, 2, pixels.clone()).unwrap();
        assert_eq!((canvas.width(), canvas.height()), (3, 2));
        assert_eq!(canvas.pixels(), &pixels);
        assert_eq!(canvas.image().size(), [3, 2]);
        assert_eq!(canvas.image().row(1)[2], [9, 10, 11, 12]);
        assert!(Canvas::from_pixels(0, 0, 3, 2, vec![[0; 4]; 5]).is_none());

        let from_bytes = Canvas::from_bytes(-2, 3, 3, 2, canvas.bytes()).unwrap();
        assert_eq!(from_bytes.bytes(), canvas.bytes());
        assert!(Canvas::from_bytes(0, 0, 3, 2, &[0; 12]).is_none());

        let cropped = canvas.clone_rect(&Area { columns: -1..5, rows: 3..4 }).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (2, 1));
        assert_eq!(cropped.whole(), &Area { columns: 0..2, rows: 0..1 });
        assert_eq!(cropped.pixels(), &[[40, 50, 60, 128], [70, 80, 90, 255]]);
        assert!(canvas.clone_rect(&Area { columns: 10..20, rows: 0..10 }).is_none());

        canvas.clear();
        assert!(canvas.used().is_empty());
        assert!(canvas.is_clear());
        let empty_crop = canvas.clone_rect(&Area { columns: -2..1, rows: 3..5 }).unwrap();
        assert!(empty_crop.used().is_empty());
        assert!(empty_crop.is_clear());

        canvas.bytes_mut()[0..4].copy_from_slice(&[9, 8, 7, 6]);
        assert_eq!(canvas.used(), canvas.whole());
        assert_eq!(canvas.pixels()[0], [9, 8, 7, 6]);
        canvas.pixels_mut()[5] = [1, 2, 3, 4];
        assert_eq!(canvas.pixels()[5], [1, 2, 3, 4]);
    }

    #[test]
    fn apply_mask_and_fill_masked_match_reference() {
        use super::{Area, Canvas, faded};
        use crate::runs::Runs;

        let mut canvas = Canvas::new(0, 0, 16, 16).unwrap();
        let init: Vec<[u8; 4]> = (0..256).map(|i| [i as u8, 255 - i as u8, (i / 2) as u8, i as u8]).collect();
        let mask: Vec<u8> = (0..256).map(|i| [0, 1, 64, 127, 128, 254, 255][i % 7]).collect();
        canvas.replace_bytes(init.as_flattened());
        canvas.apply_mask(&mask);
        for (i, (&px, &m)) in init.iter().zip(&mask).enumerate() {
            let expected = if m == 0 { [0; 4] } else if m == 255 { px } else { faded(px, f32::from(m) / 255.0) };
            assert_eq!(canvas.pixels()[i], expected, "apply_mask at {i}");
        }

        let mut got = Canvas::new(-2, 1, 10, 8).unwrap();
        let mut want = Canvas::new(-2, 1, 10, 8).unwrap();
        let bg: Vec<u8> = (0..10 * 8 * 4).map(|i| ((i * 19) % 251) as u8).collect();
        got.replace_bytes(&bg);
        want.replace_bytes(&bg);
        let mut cov = Runs::new(2);
        cov.add(-1, 6, 0.5);
        cov.end_row();
        cov.add(0, 8, 1.0);
        cov.end_row();
        let mask: Vec<u8> = (0..80).map(|i| if i % 5 == 0 { 0 } else if i % 5 == 1 { 255 } else { ((i * 37) % 255) as u8 }).collect();
        let source = [0.2, 0.4, 0.6, 0.8];
        got.fill_masked(source, &cov, &mask);

        let mut combined = Runs::new(1);
        for row in 1..9 {
            for run in cov.row(row) {
                for col in run.start.max(-2)..run.end.min(8) {
                    let m = mask[(row - 1) as usize * 10 + (col + 2) as usize];
                    if m > 0 {
                        combined.add(col, col + 1, run.value * (f32::from(m) / 255.0));
                    }
                }
            }
            combined.end_row();
        }
        want.fill(source, &combined);
        assert_eq!(got.bytes(), want.bytes());
        let mut untouched = Canvas::new(0, 0, 4, 4).unwrap();
        untouched.fill_masked(source, &Runs::new(0), &[255; 3]);
        assert!(untouched.used().is_empty());
        assert_eq!(want.whole(), &Area { columns: -2..8, rows: 1..9 });
    }

    #[test]
    fn mask_block_and_scale_level_match_exact_division_across_edge_widths() {
        use super::{Area, Canvas, scale_level};

        for amount in 0..=255u16 {
            for ch in 0..=255u8 {
                let expected = ((u16::from(ch) * amount + 127) / 255) as u8;
                assert_eq!(scale_level([ch; 4], amount), [expected; 4], "ch={ch} amount={amount}");
            }
        }

        let reference = |px: [u8; 4], amount: u8| -> [u8; 4] {
            let a = u16::from(amount);
            px.map(|c| ((u16::from(c) * a + 127) / 255) as u8)
        };

        for width in [1usize, 15, 16, 17, 33, 64] {
            let height = 6usize;
            let init: Vec<[u8; 4]> = (0..width * height)
                .map(|i| [(i * 17) as u8, (i * 31 + 5) as u8, 255u8.wrapping_sub((i * 13) as u8), (i * 7 + 3) as u8])
                .collect();
            let mask: Vec<u8> = (0..width * height)
                .map(|i| {
                    let y = i / width;
                    match y {
                        0 => 0,
                        1 => 255,
                        2 => if i % 16 < 8 { 0 } else { 255 },
                        _ => ((i * 53 + 11) % 256) as u8,
                    }
                })
                .collect();
            let stencil_bytes: Vec<u8> = mask.iter().flat_map(|&a| [1, 2, 3, a]).collect();
            let stencil = Canvas::from_bytes(-5, -2, width, height, &stencil_bytes).unwrap();

            let mut applied = Canvas::from_pixels(-5, -2, width, height, init.clone()).unwrap();
            let mut kept = Canvas::from_pixels(-5, -2, width, height, init.clone()).unwrap();
            let mut dropped = Canvas::from_pixels(-5, -2, width, height, init.clone()).unwrap();
            applied.apply_mask(&mask);
            kept.keep_alpha(&stencil);
            dropped.drop_alpha(&stencil);
            for (i, (&px, &m)) in init.iter().zip(&mask).enumerate() {
                assert_eq!(applied.pixels()[i], reference(px, m), "apply w={width} i={i}");
                assert_eq!(kept.pixels()[i], reference(px, m), "keep w={width} i={i}");
                assert_eq!(dropped.pixels()[i], reference(px, 255 - m), "drop w={width} i={i}");
            }
        }

        let mut sub = Canvas::new(-3, 2, 24, 5).unwrap();
        let bg = vec![[11, 22, 33, 44]; 24 * 5];
        sub.replace_bytes(bg.as_flattened());
        sub.used = Area { columns: 0..19, rows: 3..5 };
        let sub_mask: Vec<u8> = (0..24 * 5).map(|i| [0, 255, 128, 73][i % 4]).collect();
        let sub_stencil_bytes: Vec<u8> = sub_mask.iter().flat_map(|&a| [0, 0, 0, a]).collect();
        let sub_stencil = Canvas::from_bytes(-3, 2, 24, 5, &sub_stencil_bytes).unwrap();
        let mut sub_kept = sub.clone();
        sub.apply_mask(&sub_mask);
        sub_kept.keep_alpha(&sub_stencil);
        for y in 0..5 {
            for x in 0..24 {
                let i = y * 24 + x;
                let inside = (0..19).contains(&(x as i64 - 3)) && (3..5).contains(&(y as i64 + 2));
                let expected = if inside { reference(bg[i], sub_mask[i]) } else { bg[i] };
                assert_eq!(sub.pixels()[i], expected, "sub apply ({x}, {y})");
                assert_eq!(sub_kept.pixels()[i], expected, "sub keep ({x}, {y})");
            }
        }
    }

    #[test]
    fn over_table_radial_matches_scalar_reference_bit_for_bit() {
        use super::{over_table_radial, Table};
        use crate::grid::{Color, Level, levels, times};
        use crate::number::{least, most};

        let table: Vec<Color> = (0..1024)
            .map(|i| {
                let t = i as f32 / 1023.0;
                [t * 0.8, (1.0 - t) * 0.9, ((i * 17) % 256) as f32 / 255.0 * 0.7, 0.3 + 0.7 * t]
            })
            .collect();
        let opaque_table: Vec<Color> = table.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
        let opaque_solid: Vec<Level> = opaque_table.iter().map(|&c| levels(times(c, 255.0))).collect();
        let trans_solid: Vec<Level> = table.iter().map(|&c| levels(times(c, 255.0))).collect();
        let step_ref = |x: f64, y: f64, safe: bool, last: usize| {
            let part = if safe && y.abs() < 1e100 { (x * x + y * y).sqrt() } else { x.hypot(y) };
            let at = most(0.0, least(1.0, part)) * last as f64;
            let whole = at as usize;
            whole + usize::from(at - whole as f64 >= 0.5)
        };

        let mut empty_out = [[11, 22, 33, 44]; 16];
        over_table_radial(&mut empty_out, 1.0, &[], None, true, None, &[0.0; 16], &[0.0; 16], 0.0, true);
        assert_eq!(empty_out, [[11, 22, 33, 44]; 16]);

        let one = [[0.2f32, 0.4, 0.6, 1.0]];
        let one_solid = [levels(times(one[0], 255.0))];
        let mut one_out = [[0; 4]; 19];
        let one_xs: Vec<f64> = (0..19).map(|i| (i as f64 - 9.0) * 0.2).collect();
        let one_xs32: Vec<f32> = one_xs.iter().map(|&v| v as f32).collect();
        over_table_radial(&mut one_out, 1.0, &one, Some(&one_solid), true, None, &one_xs32, &one_xs, 0.0, true);
        assert_eq!(one_out, [one_solid[0]; 19]);

        for len in [1usize, 15, 16, 17, 33, 129] {
            for &down in &[0.0, -0.0, 1e-10, 0.00048875855, 0.5, 0.70710678, 0.9999999, 1.0, 1.5, -2.0] {
                for &(start, step) in &[(-1.4, 2.8 / len as f64), (1.4, -2.8 / len as f64), (0.99, 0.01), (-1.5, 0.005)] {
                    let xs: Vec<f64> = (0..len).map(|i| start + i as f64 * step).collect();
                    let xs32: Vec<f32> = xs.iter().map(|&v| v as f32).collect();
                    for &(all_opaque, value, use_pre) in &[
                        (true, 1.0f32, true),
                        (true, 1.0, false),
                        (true, 0.5, true),
                        (false, 1.0, true),
                        (false, 0.65, false),
                    ] {
                        let tbl = if all_opaque { &opaque_table } else { &table };
                        let pre = use_pre.then_some(if all_opaque { &opaque_solid[..] } else { &trans_solid[..] });
                        let bg: Vec<Level> = (0..len).map(|i| [(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 180]).collect();
                        let mut got = bg.clone();
                        let mut want = bg;
                        let mut lut = Table::default();
                        over_table_radial(&mut got, value, tbl, pre, all_opaque, Some(&mut lut), &xs32, &xs, down, true);
                        scalar_over_table(&mut want, value, tbl, |i| step_ref(xs[i], down, true, tbl.len() - 1));
                        assert_eq!(got, want, "len={len} down={down} start={start} opq={all_opaque} val={value}");
                    }
                }
            }
        }

        let special_xs = [
            0.0, -0.0, 1e-40, 1e-12, 1e-6, 0.5 / 1023.0, (0.5 / 1023.0_f64).next_down(), (0.5 / 1023.0_f64).next_up(),
            0.999, 1.0_f64.next_down(), 1.0, 1.0_f64.next_up(), 1e19, 1e100, f64::INFINITY, f64::NAN,
        ];
        let special_xs32 = special_xs.map(|v| v as f32);
        for &down in &[0.0, 0.25, 1.0, 1e100, f64::INFINITY, f64::NAN] {
            let mut got = [[20, 40, 60, 200]; 16];
            let mut want = got;
            over_table_radial(&mut got, 1.0, &opaque_table, Some(&opaque_solid), true, None, &special_xs32, &special_xs, down, false);
            scalar_over_table(&mut want, 1.0, &opaque_table, |i| step_ref(special_xs[i], down, false, opaque_table.len() - 1));
            assert_eq!(got, want, "special down={down}");
        }
    }
}
