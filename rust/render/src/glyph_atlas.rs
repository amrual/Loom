use std::{collections::HashMap, sync::Arc};
use crate::{scene_pictures::AtlasCell, shader_texture::{MAX_SIDE, fits}};

#[derive(Clone, Copy, Default)]
pub struct Measurement {
    pub ink: Option<[f64; 4]>,
    pub advance: f64,
    pub ascent: f64,
    pub descent: f64,
}

pub struct Entry<T> {
    pub value: T,
    pub outline: Option<[f64; 4]>,
}

pub struct Plan<T> {
    pub entries: Vec<Entry<T>>,
    pub scale: f64,
    pub columns: usize,
    pub rows: usize,
    pub cell: [usize; 2],
    pub origin: [usize; 2],
}

pub fn scale(raw: f64) -> Option<f64> {
    raw.is_finite().then(|| raw.clamp(1., 4.))
}

fn outline([x, y, w, h]: [f64; 4], scale: f64) -> Option<[f64; 4]> {
    let x = ((x - 2. / scale) * scale).floor() / scale;
    let y = ((y - 2. / scale) * scale).floor() / scale;
    let w = ((w + 4. / scale) * scale + 1.).ceil() / scale;
    let h = ((h + 4. / scale) * scale + 1.).ceil() / scale;
    if !((x + w / 2.) as f32).is_finite() || !((y + h / 2.) as f32).is_finite()
        || w * scale >= isize::MAX as f64 || h * scale >= isize::MAX as f64
    {
        return None;
    }
    Some([x, y, w, h])
}

fn extent(value: f64, scale: f64) -> usize {
    ((value * scale).round() as usize).max(1)
}

impl<T> Plan<T> {
    pub fn new(raw_scale: f64, outlines: bool, input: impl Iterator<Item = (T, Measurement)>) -> Option<Self> {
        let scale = scale(raw_scale)?;
        let mut entries = Vec::with_capacity(input.size_hint().0);
        let (mut width, mut height) = (1, 1);
        let (mut left, mut right, mut top, mut bottom) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for (value, Measurement { ink, advance, ascent, descent }) in input {
            let rect = if outlines {
                let Some(rect) = ink.and_then(|bounds| outline(bounds, scale)) else { continue };
                width = width.max(extent(rect[2], scale));
                height = height.max(extent(rect[3], scale));
                Some(rect)
            } else {
                let [x, y, w, h] = ink.unwrap_or_default();
                if ![advance, ascent, descent, x, y, x + w, y + h].into_iter().all(f64::is_finite) {
                    return None;
                }
                left = left.min(x);
                right = right.max(advance).max(x + w);
                bottom = bottom.min(-descent).min(y);
                top = top.max(ascent).max(y + h);
                None
            };
            entries.push(Entry { value, outline: rect });
        }
        let count = entries.len();
        if count == 0 { return None }
        let (cell, origin) = if outlines {
            if width > MAX_SIDE - 2 || height > MAX_SIDE - 2 { return None }
            ([width + 2, height + 2], [1, 1])
        } else {
            let [l, r, t, b] = [-left, right, top, -bottom].map(|v| ((v + 1.) * scale).ceil() as usize);
            if l.max(r).max(t).max(b) > MAX_SIDE { return None }
            ([l + r, t + b], [l, t])
        };
        let widest = count.min(MAX_SIDE / cell[0]).min(16);
        for columns in (1..=widest).rev() {
            let rows = count.div_ceil(columns);
            if fits(columns * cell[0], rows.checked_mul(cell[1])?) {
                return Some(Self {
                    entries,
                    scale,
                    columns,
                    rows,
                    cell,
                    origin,
                });
            }
        }
        None
    }

    pub fn width(&self) -> usize { self.columns * self.cell[0] }
    pub fn height(&self) -> usize { self.rows * self.cell[1] }

    pub fn position(&self, index: usize) -> [usize; 2] {
        [index % self.columns * self.cell[0], index / self.columns * self.cell[1]]
    }

    pub fn cells(&self, mut glyph: impl FnMut(usize, &T) -> Arc<str>) -> (HashMap<Arc<str>, AtlasCell>, Vec<AtlasCell>) {
        let mut by_glyph = HashMap::with_capacity(self.entries.len());
        let mut ordered = Vec::with_capacity(self.entries.len());
        for (i, entry) in self.entries.iter().enumerate() {
            let cell = self.atlas_cell(i);
            by_glyph.insert(glyph(i, &entry.value), cell.clone());
            ordered.push(cell);
        }
        (by_glyph, ordered)
    }

    pub fn atlas_cell(&self, index: usize) -> AtlasCell {
        let [cx, cy] = self.position(index);
        let (w, h) = (self.width() as f32, self.height() as f32);
        if let Some([x, y, width, height]) = self.entries[index].outline {
            return AtlasCell {
                uv: [
                    (cx + self.origin[0]) as f32 / w,
                    (cy + self.origin[1]) as f32 / h,
                    extent(width, self.scale) as f32 / w,
                    extent(height, self.scale) as f32 / h,
                ],
                size: [width as f32, height as f32],
                offset: [(x + width / 2.) as f32, (y + height / 2.) as f32],
            };
        }
        let scale = self.scale as f32;
        let size = self.cell.map(|side| side as f32 / scale);
        AtlasCell {
            uv: [cx as f32 / w, cy as f32 / h, self.cell[0] as f32 / w, self.cell[1] as f32 / h],
            size,
            offset: std::array::from_fn(|i| size[i] / 2. - self.origin[i] as f32 / scale),
        }
    }
}

#[cfg(test)]
mod tests;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextCell {
    pub frame: [f64; 4],
    pub clip: [f64; 4],
    pub shift: [f64; 2],
    pub contents: [f64; 4],
}

impl TextCell {
    fn measure(&mut self, scale: f64, pad: f64) -> Option<()> {
        let [left, bottom, width, height] = self.frame;
        let [origin_x, origin_y] = self.shift;
        let x = ((origin_x + left) * scale).floor() - pad;
        let y = ((origin_y - (bottom + height)) * scale).floor() - pad;
        let w = ((origin_x + (left + width)) * scale).ceil() + pad - x;
        let h = ((origin_y - bottom) * scale).ceil() + pad - y;
        self.frame = [x / scale, y / scale, w / scale, h / scale];
        if !self.frame.iter().all(|side| side.is_finite()) { return None; }
        self.clip = [0., 0., w, h];
        self.shift = [-x, -y];
        Some(())
    }

    fn place(&mut self, x: usize, y: usize) {
        self.clip[0] = x as f64;
        self.clip[1] = y as f64;
        self.shift[0] += x as f64;
        self.shift[1] += y as f64;
    }

    fn normalize(&mut self, width: usize, height: usize) {
        let [x, y, w, h] = self.clip;
        self.contents = [x / width as f64, y / height as f64, w / width as f64, h / height as f64];
    }
}

pub fn text_grid(cells: &mut [TextCell], limit: usize, scale: f64, smooth: bool) -> Option<[usize; 2]> {
    if limit == 0 || limit > 4096 || cells.len() > 2000 || !scale.is_finite() || scale <= 0. {
        return None;
    }
    let mut widest = 0;
    let mut total = 0usize;
    for cell in &mut *cells {
        cell.measure(scale, if smooth { 3. } else { 2. })?;
        let [_, _, w, h] = cell.clip.map(|side| side as usize);
        if w == 0 || h == 0 || w > limit || h > limit {
            return None;
        }
        widest = widest.max(w);
        total = total.checked_add((w + 1) * (h + 1))?;
    }
    let side = limit.min(widest + 1.max(((total as f64).sqrt() * 1.15) as usize));
    let (mut x, mut y, mut row, mut width) = (0, 0, 0, 0);
    for cell in &mut *cells {
        let [_, _, w, h] = cell.clip.map(|side| side as usize);
        if x > 0 && x + w > side {
            x = 0;
            y += row + 1;
            row = 0;
        }
        if y + h > limit {
            return None;
        }
        cell.place(x, y);
        width = width.max(x + w);
        x += w + 1;
        row = row.max(h);
    }
    let height = y + row;
    for cell in cells {
        cell.normalize(width, height);
    }
    Some([width, height])
}

#[test]
fn packed_glyphs_stay_inside_and_apart() {
    let mut cells: Vec<_> = (0..60).map(|i| TextCell {
        frame: [0., 0., (1 + i * 7 % 23) as f64, (2 + i * 5 % 17) as f64],
        ..TextCell::default()
    }).collect();
    let [width, height] = text_grid(&mut cells, 4096, 1., false).unwrap();
    for (i, cell) in cells.iter().enumerate() {
        let [x, y, w, h] = cell.clip;
        assert_eq!([w, h], [(5 + i * 7 % 23) as f64, (6 + i * 5 % 17) as f64]);
        assert!(x >= 0. && y >= 0.);
        assert!(x + w <= width as f64 && y + h <= height as f64);
        for other in &cells[i + 1..] {
            let [l, t, a, b] = other.clip;
            assert!(x + w < l || l + a < x || y + h < t || t + b < y);
        }
    }
    assert!(text_grid(&mut cells, 20, 1., false).is_none());
    assert_eq!(text_grid(&mut [], 4096, 1., false), Some([0, 0]));
}

#[test]
fn atlas_cell_has_the_size_of_the_frame_in_pixels() {
    let mut cell = TextCell { frame: [-0.75, -5.75, 3.5, 3.5], ..TextCell::default() };
    cell.measure(2., 2.).unwrap();
    cell.place(12, 12);
    cell.normalize(48, 24);
    assert_eq!(cell.frame, [-2., 1., 6., 6.]);
    assert_eq!(cell.contents, [0.25, 0.5, 0.25, 0.5]);
}

#[test]
fn text_grid_rejects_an_oversized_or_invalid_sheet() {
    let mut cell = [TextCell { frame: [0., 1., 4093., 12.], ..TextCell::default() }];
    assert!(text_grid(&mut cell, 4096, 1., false).is_none());
    assert!(text_grid(&mut cell, 4097, 1., false).is_none());
    assert!(text_grid(&mut cell, 4096, f64::INFINITY, false).is_none());
    cell[0].frame = [0., 0., f64::NAN, 1.];
    assert!(text_grid(&mut cell, 4096, 1., false).is_none());
}
