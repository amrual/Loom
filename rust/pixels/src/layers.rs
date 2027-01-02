use crate::bilinear::Bilinear;
use crate::blocks::{Colors, HALVES, LANES, alphas, colors, each, padded, spread};
use crate::canvas::{Area, Canvas, over_color, over_levels, over_runs, over_table, over_table_axial};
use crate::grid::{Color, Image, Level, Spot, Spots, levels, times};
use crate::number::{least, most};
use crate::outline::{Element, Pen, Point, chorded, dashed, outline_placed, polylines, stroke_buffer, trimmed};
use crate::round::{Round, shaped};
use crate::runs::{Runs, push_placed_polygon_edges, push_polygon_edges};
use crate::sampler::sampled;
use crate::shape::Place;
use std::f64::consts::PI;
use std::ops::Range;

const STEPS: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub image: Image<'a>,
    pub corner: Point,
    pub size: Point,
    pub is_nearest: bool,
    pub tint: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    Axial,
    Radial,
    Conic,
}

#[derive(Clone, Copy, Debug)]
pub struct Gradient<'a> {
    pub spread: Spread,
    pub size: Point,
    pub start: Point,
    pub end: Point,
    pub colors: &'a [[f32; 4]],
    pub places: Option<&'a [f64]>,
}

pub(crate) struct Picture<'a> {
    look: &'a Look<'a>,
    inverse: &'a Place,
    coverage: Runs,
    area: Area,
    scale: Point,
    spots: Vec<Spot>,
    is_whole: bool,
    all_whole: bool,
}

#[derive(Default)]
pub(crate) struct Mixed {
    rows: [Option<usize>; 2],
    lines: [Vec<Colors>; 2],
    level_row: Option<(usize, i64, usize)>,
    levels: Vec<Level>,
}

impl<'a> Picture<'a> {
    pub fn new(look: &'a Look, area: &Area, inverse: &'a Place, frame: &Round, clip: Option<&Round>) -> Self {
        let coverage = if look.size[0] > 0.0 && look.size[1] > 0.0 {
            let shapes: Vec<&Round> = std::iter::once(frame).chain(clip).collect();
            shaped(area, inverse, &shapes, |point| {
                let covered = frame.coverage(point);
                clip.map_or(covered, |clip| covered * clip.coverage(point))
            })
        } else {
            Runs::new(area.rows.start)
        };
        let scale = [look.image.width as f64 / look.size[0], look.image.height as f64 / look.size[1]];
        let area = coverage.area();
        let mut result =
            Self { look, inverse, coverage, area, scale, spots: Vec::new(), is_whole: false, all_whole: false };
        if inverse.is_upright() {
            let spot = |column: i64| {
                let at = result.place(inverse.center(column, 0)[0], 0);
                Spot::new(at, look.image.width, look.is_nearest)
            };
            result.spots = result.area.columns.clone().map(spot).collect();
            result.all_whole = look.tint.is_none() && result.spots.iter().all(|spot| spot.blend == 0.0);
            result.is_whole =
                result.all_whole && result.spots.windows(2).all(|pair| pair[1].first == pair[0].first + 1);
        }
        result
    }

    pub fn area(&self) -> &Area {
        &self.area
    }

    #[inline(always)]
    fn place(&self, at: f64, axis: usize) -> f64 {
        let at = (at - self.look.corner[axis]) * self.scale[axis];
        if self.look.is_nearest {
            most(0.0, least(at, [self.look.image.width, self.look.image.height][axis] as f64))
        } else {
            most(-1e9, least(1e9, at))
        }
    }

    pub fn paint(&self, state: &mut Mixed, row: i64, first: i64, out: &mut [Level]) {
        let (image, runs) = (&self.look.image, self.coverage.row(row));
        if runs.is_empty() {
            return;
        }
        if !self.inverse.is_upright() {
            return over_runs(out, first, runs, |index| self.turned(first + index as i64, row));
        }
        let down = Spot::new(self.place(self.inverse.center(0, row)[1], 1), image.height, self.look.is_nearest);
        let spots = &self.spots[(first - self.area.columns.start) as usize..][..out.len()];
        if self.all_whole && down.blend == 0.0 && !spots.is_empty() {
            if self.is_whole {
                return over_levels(out, first, runs, &image.row(down.first)[spots[0].first..]);
            }
            let key = (down.first, first, out.len());
            if state.level_row != Some(key) {
                let row_levels = image.row(down.first);
                state.levels.clear();
                state.levels.extend(spots.iter().map(|spot| row_levels[spot.first]));
                state.level_row = Some(key);
            }
            return over_levels(out, first, runs, &state.levels);
        }
        for row in [down.first, down.second] {
            if state.rows[row % 2] != Some(row) {
                state.rows[row % 2] = Some(row);
                let levels = image.row(row);
                state.lines[row % 2].clear();
                state.lines[row % 2].extend(spots.chunks(LANES).map(|spots| {
                    let spots: [Spot; LANES] = padded(spots);
                    let parts = spread(&spots.map(|spot| spot.blend));
                    let left = colors(&spots.map(|spot| levels[spot.first]));
                    let right = colors(&spots.map(|spot| levels[spot.second]));
                    each(|index| left[index] * (1.0 - parts[index]) + right[index] * parts[index])
                }));
            }
        }
        let [upper, lower] = [down.first, down.second].map(|row| &state.lines[row % 2]);
        over_runs(out, first, runs, |index| {
            let (upper, lower) = (&upper[index / LANES], &lower[index / LANES]);
            self.tinted(each(|index| upper[index] * (1.0 - down.blend) + lower[index] * down.blend))
        });
    }

    fn turned(&self, first: i64, row: i64) -> Colors {
        let (left, y) = (first as f64, row as f64 + 0.5);
        let Place { a, b, c, d, tx, ty } = *self.inverse;
        let image = &self.look.image;
        let spots = |axis: usize, step: f64, shift: f64, origin: f64, count: usize| {
            let places = HALVES.map(|half| self.place(step * (left + half) + shift + origin, axis));
            Spots::new(&places, count, self.look.is_nearest)
        };
        self.tinted(sampled(image, &spots(0, a, c * y, tx, image.width), &spots(1, b, d * y, ty, image.height)))
    }

    fn tinted(&self, colors: Colors) -> Colors {
        match self.look.tint {
            Some(tint) => {
                let alphas = alphas(&colors);
                each(|index| tint[index % 4] * alphas[index])
            }
            None => colors,
        }
    }
}

fn bilinear(area: &Area, [width, height]: [usize; 2], [l, t, r, b]: [f32; 4]) -> Option<Bilinear> {
    if area.is_empty() || !(r > l && b > t) || width == 0 || height == 0 {
        return None;
    }
    let sx = 1.0 / ((r - l) / width as f32);
    let sy = 1.0 / ((b - t) / height as f32);
    let shift = [-l * sx, -t * sy];
    if ![sx, sy, shift[0], shift[1]].into_iter().all(f32::is_finite) || sx == 0.0 || sy == 0.0 {
        return None;
    }
    Some(Bilinear::new(area.columns.clone(), area.rows.clone(), [width, height], [sx, sy], shift))
}

impl Canvas {
    pub fn draw_image(&mut self, look: &Look, area: &Area, inverse: &Place, frame: &Round, clip: Option<&Round>) {
        let picture = Picture::new(look, area, inverse, frame, clip);
        self.change_with(picture.area(), 4, |state, row, first, line| picture.paint(state, row, first, line));
    }

    pub fn draw_bilinear(&mut self, image: Image, area: &Area, rect: [f32; 4], opacity: f32) {
        if !(opacity > 0.0 && opacity.is_finite()) {
            return;
        }
        let area = self.whole().shared(area);
        let Some(plan) = bilinear(&area, image.size(), rect) else { return };
        self.change_with(&area, 4, |lines, y, _, out| plan.paint(lines, y, |row| image.row(row), out, opacity, None));
    }

    pub fn draw_scaled_gradient(&mut self, gradient: &Gradient, area: &Area, rect: [f32; 4]) -> Option<()> {
        let area = self.whole().shared(area);
        if !gradient.size.iter().all(|&n| n >= 1. && n <= i32::MAX as f64 && n.fract() == 0.) {
            return None;
        }
        let size = gradient.size.map(|n| n as usize);
        let Some(mut plan) = bilinear(&area, size, rect) else { return Some(()) };
        let [columns, rows] = plan.crop_source();
        let mut texture = Canvas::new(columns.start as i64, rows.start as i64, columns.len(), rows.len())?;
        let round = Round {
            middle: gradient.size.map(|n| n / 2.0),
            size: gradient.size,
            radius: 0.0,
            corners: [false; 4],
            continuous: false,
            unit: 1.0,
        };
        let inverse = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
        let source = texture.whole().clone();
        texture.draw_gradient(gradient, &source, &inverse, &round);
        self.change_with(&area, 4, |lines, y, _, out| {
            plan.paint(lines, y, |row| texture.line(row as i64, &source.columns), out, 1., None);
        });
        Some(())
    }

    pub fn shade_alpha(
        &mut self,
        colors: &[[f32; 4]],
        places: &[f64],
        parameter: impl Fn(f64, f64) -> Option<f64> + Sync,
    ) {
        let area = self.used().clone();
        if colors.is_empty() || area.is_empty() {
            return;
        }
        let table = ramp_table(colors, Some(places));
        let count = (area.columns.end - area.columns.start) * (area.rows.end - area.rows.start);
        let opaque: Option<[Level; STEPS]> =
            (count >= 4 * STEPS as i64).then(|| std::array::from_fn(|i| levels(times(table[i], 255.0))));
        self.change_with(&area, 4, |(), row, first, line| {
            for (x, pixel) in (first..).zip(line) {
                if pixel[3] != 0 {
                    let part = parameter(x as f64 + 0.5, row as f64 + 0.5);
                    *pixel = part.map_or([0; 4], |value| {
                        let index = (value.clamp(0., 1.) * (STEPS - 1) as f64).round() as usize;
                        match (&opaque, pixel[3]) {
                            (Some(bytes), 255) => bytes[index],
                            (_, alpha) => levels(times(table[index], f32::from(alpha))),
                        }
                    });
                }
            }
        });
    }

    pub fn draw_gradient(&mut self, gradient: &Gradient, area: &Area, inverse: &Place, round: &Round) {
        if !(gradient.size[0] > 0.0 && gradient.size[1] > 0.0) || gradient.colors.is_empty() {
            return;
        }
        let coverage = shaped(area, inverse, &[round], |point| round.coverage(point));
        self.fill_gradient(gradient, inverse, coverage);
    }

    pub fn fill_gradient(&mut self, gradient: &Gradient, inverse: &Place, coverage: Runs) {
        self.fill_gradient_with(gradient, inverse, &coverage, None);
    }

    pub fn fill_gradient_masked(&mut self, gradient: &Gradient, inverse: &Place, coverage: &Runs, mask: &[u8]) {
        if gradient.colors.is_empty() || !coverage.is_sound() || mask.len() != self.width() * self.height() {
            return;
        }
        self.fill_gradient_with(gradient, inverse, coverage, Some(mask));
    }

    fn fill_gradient_with(&mut self, gradient: &Gradient, inverse: &Place, coverage: &Runs, mask: Option<&[u8]>) {
        let table = ramp_table(gradient.colors, gradient.places);
        let along: Point = std::array::from_fn(|axis| gradient.end[axis] - gradient.start[axis]);
        let (length, turn) = (along[0] * along[0] + along[1] * along[1], along[1].atan2(along[0]));
        let index = |column: i64, row: i64| {
            let point = inverse.center(column, row);
            let [x, y]: Point = std::array::from_fn(|axis| point[axis] / gradient.size[axis] - gradient.start[axis]);
            let part = match gradient.spread {
                Spread::Axial if length > 0.0 => (x * along[0] + y * along[1]) / length,
                Spread::Axial => 0.0,
                Spread::Radial if along[0] != 0.0 && along[1] != 0.0 => (x / along[0]).hypot(y / along[1]),
                Spread::Radial => 1.0,
                Spread::Conic => {
                    let angle = (y.atan2(x) - turn) / (2.0 * PI);
                    angle - angle.floor()
                }
            };
            step(part)
        };
        let color = |column: i64, row: i64| table[index(column, row)];
        let is_straight = gradient.spread == Spread::Axial && inverse.is_upright();
        let bounds = coverage.area();
        let all_opaque = table.iter().all(|color| color[3] == 1.0);
        if mask.is_none()
            && is_straight
            && along.contains(&0.0)
            && (all_opaque || self.used().shared(&bounds).is_empty())
            && coverage.runs.iter().all(|run| run.value == 1.0)
        {
            let pixel = |x, y| {
                let mut result = [0; 4];
                over_color(std::slice::from_mut(&mut result), color(x, y), None);
                result
            };
            if along[0] == 0.0 {
                self.change_runs(coverage, 0, |_, y, _, _, out| out.fill(pixel(bounds.columns.start, y)));
            } else {
                let Area { columns, rows } = self.whole().shared(&bounds);
                let line: Vec<_> = columns.clone().map(|x| pixel(x, rows.start)).collect();
                self.change_runs(coverage, 0, |_, _, x, _, out| {
                    let start = (x - columns.start) as usize;
                    out.copy_from_slice(&line[start..start + out.len()]);
                });
            }
            return;
        }
        let Area { columns, rows } = bounds;
        let by_parts = inverse.is_upright()
            && !columns.is_empty()
            && !rows.is_empty()
            && match gradient.spread {
                Spread::Axial => length > 0.0,
                Spread::Radial => along[0] != 0.0 && along[1] != 0.0,
                Spread::Conic => true,
            };
        let across: Vec<f64> = if by_parts {
            columns
                .clone()
                .map(|column| {
                    let x = inverse.center(column, rows.start)[0] / gradient.size[0] - gradient.start[0];
                    match gradient.spread {
                        Spread::Axial => x * along[0],
                        Spread::Radial => x / along[0],
                        Spread::Conic => x,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let across_f32: Vec<f32> = if matches!(gradient.spread, Spread::Conic | Spread::Radial) && by_parts {
            across.iter().map(|&x| x as f32).collect()
        } else {
            Vec::new()
        };
        let down = |row: i64| {
            let y = inverse.center(columns.start, row)[1] / gradient.size[1] - gradient.start[1];
            match gradient.spread {
                Spread::Axial => y * along[1],
                Spread::Radial => y / along[1],
                Spread::Conic => y,
            }
        };
        let is_vertical = is_straight && along[0] == 0.0;
        let use_precomputed = !is_vertical && (columns.end - columns.start) * (rows.end - rows.start) >= 256;
        let mut precomputed_arr = [[0u8; 4]; STEPS];
        if use_precomputed {
            for (dst, &c) in precomputed_arr.iter_mut().zip(&table) {
                *dst = levels(times(c, 255.0));
            }
        }
        let precomputed = use_precomputed.then_some(&precomputed_arr[..]);
        let shared: Vec<usize> = if is_straight && along[1] == 0.0 && !rows.is_empty() {
            columns.clone().map(|column| index(column, rows.start)).collect()
        } else {
            Vec::new()
        };
        let inv_length = if length > 0.0 { 1.0 / length } else { 0.0 };
        let safe_across =
            gradient.spread == Spread::Radial && by_parts && across.iter().all(|a| a.abs() < 1e100);
        let effort = match gradient.spread {
            Spread::Conic => 12,
            Spread::Radial => 4,
            Spread::Axial => 2,
        };
        let paint_span = |lut: &mut crate::canvas::Table, row: i64, first: i64, value: f32, out: &mut [Level]| {
            let base = (first - columns.start) as usize;
            if is_vertical {
                over_color(out, times(color(columns.start, row), value), None);
            } else if !shared.is_empty() {
                let row_ids = &shared[base..base + out.len()];
                over_table(out, value, &table, precomputed, all_opaque, Some(lut), |at| row_ids[at]);
            } else if by_parts {
                let down = down(row);
                let row_across = &across[base..base + out.len()];
                match gradient.spread {
                    Spread::Axial => {
                        over_table_axial(
                            out,
                            value,
                            &table,
                            precomputed,
                            all_opaque,
                            Some(lut),
                            row_across,
                            down,
                            inv_length,
                            step,
                        );
                    }
                    Spread::Radial => {
                        crate::canvas::over_table_radial(
                            out,
                            value,
                            &table,
                            precomputed,
                            all_opaque,
                            Some(lut),
                            &across_f32[base..base + out.len()],
                            row_across,
                            down,
                            safe_across,
                        );
                    }
                    Spread::Conic => {
                        let turn_turns = (turn * (1.0 / (2.0 * PI))).rem_euclid(1.0) as f32;
                        crate::canvas::over_table_conic(
                            out,
                            value,
                            &table,
                            precomputed,
                            all_opaque,
                            Some(lut),
                            &across_f32[base..base + out.len()],
                            row_across,
                            down,
                            turn,
                            turn_turns,
                        );
                    }
                }
            } else {
                over_table(out, value, &table, precomputed, all_opaque, Some(lut), |at| {
                    index(first + at as i64, row)
                });
            }
        };
        match mask {
            None => {
                self.change_runs(coverage, effort, |lut, row, first, value, out| {
                    paint_span(lut, row, first, value, out);
                });
            }
            Some(mask) => {
                let canvas_width = self.width();
                let whole_left = self.whole().columns.start;
                let whole_top = self.whole().rows.start;
                self.change_runs(coverage, effort, |lut, row, first, value, out| {
                    let mask_start = (row - whole_top) as usize * canvas_width + (first - whole_left) as usize;
                    let mask_row = &mask[mask_start..mask_start + out.len()];
                    let len = mask_row.len();
                    let mut x = 0;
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
                        let eff = if cov == 255 {
                            value
                        } else {
                            value * crate::canvas::BYTE_PART[usize::from(cov)]
                        };
                        if eff > 0.0 {
                            paint_span(lut, row, first + start as i64, eff, &mut out[start..x]);
                        }
                    }
                });
            }
        }
    }

    pub fn fill_path(&mut self, path: &[Element], color: [f32; 4], even_odd: bool, place: &Place, unit: f64) {
        let area = self.whole().clone();
        self.fill_path_in(path, color, even_odd, place, unit, &area, false);
    }

    pub fn fill_path_layered(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        even_odd: bool,
        place: &Place,
        unit: f64,
        clip: &Area,
    ) {
        self.fill_path_in(path, color, even_odd, place, unit, clip, true);
    }

    fn fill_path_in(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        even_odd: bool,
        place: &Place,
        unit: f64,
        clip: &Area,
        quantized: bool,
    ) {
        if color[3] > 0.0 && unit > 0.0 && unit.is_finite() {
            let area = self.whole().shared(clip);
            if area.is_empty() {
                return;
            }
            let lines = polylines(path, unit);
            let (left, top) = (area.columns.start as f64, area.rows.start as f64);
            let total_edges: usize = lines.iter().map(|line| line.points.len()).sum();
            let mut edges = Vec::with_capacity(total_edges);
            for line in &lines {
                push_placed_polygon_edges(&line.points, place, left, top, &mut edges);
            }
            if quantized {
                self.fill_edges_direct::<true>(edges, even_odd, &area, color);
            } else {
                let whole = self.whole().clone();
                if area == whole {
                    self.fill_edges_direct::<false>(edges, even_odd, &whole, color);
                } else {
                    self.fill_edges_direct::<false>(edges, even_odd, &area, color);
                }
            }
        }
    }

    pub fn stroke_path(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        pen: &Pen,
        kept: Range<f64>,
        dash: &[f64],
        place: &Place,
        unit: f64,
    ) {
        let area = self.whole().clone();
        self.stroke_path_in(path, color, pen, kept, dash, 0.0, place, unit, &area, false);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_path_offset(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        pen: &Pen,
        kept: Range<f64>,
        dash: &[f64],
        offset: f64,
        place: &Place,
        unit: f64,
    ) {
        let area = self.whole().clone();
        self.stroke_path_in(path, color, pen, kept, dash, offset, place, unit, &area, false);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_path_layered(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        pen: &Pen,
        kept: Range<f64>,
        dash: &[f64],
        place: &Place,
        unit: f64,
        clip: &Area,
    ) {
        self.stroke_path_in(path, color, pen, kept, dash, 0.0, place, unit, clip, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke_path_in(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        pen: &Pen,
        kept: Range<f64>,
        dash: &[f64],
        offset: f64,
        place: &Place,
        unit: f64,
        clip: &Area,
        quantized: bool,
    ) {
        if color[3] > 0.0 && pen.width > 0.0 && unit > 0.0 && unit.is_finite() {
            let area = self.whole().shared(clip);
            if area.is_empty() {
                return;
            }
            let mut lines = trimmed(polylines(path, unit), kept.start, kept.end);
            if !dash.is_empty() {
                lines = dashed(lines, dash, offset, &polylines(&chorded(path), 1.0));
            }
            let (left, top) = (area.columns.start as f64, area.rows.start as f64);
            let total_pts: usize = lines.iter().map(|line| line.points.len()).sum();
            let mut edges = stroke_buffer(total_pts, pen.vertices_per_point(unit));
            outline_placed(&lines, pen, unit, place, |polygon| {
                push_polygon_edges(polygon, left, top, &mut edges);
            });
            if quantized {
                self.fill_edges_direct::<true>(edges, false, &area, color);
            } else {
                self.fill_edges_direct::<false>(edges, false, &area, color);
            }
        }
    }
}

fn step(part: f64) -> usize {
    let at = most(0.0, least(1.0, part)) * (STEPS - 1) as f64;
    let whole = at as usize;
    whole + usize::from(at - whole as f64 >= 0.5)
}

fn ramp_table(colors: &[Color], places: Option<&[f64]>) -> [Color; STEPS] {
    let (Some(&first), Some(&last)) = (colors.first(), colors.last()) else { return [[0.0; 4]; STEPS] };
    let places = places.filter(|places| places.len() == colors.len());
    let denom = (colors.len() - 1).max(1) as f64;
    let place_at = |i: usize| match places {
        Some(p) => p[i],
        None => i as f64 / denom,
    };
    let mut table = [[0.0; 4]; STEPS];
    let mut segment = 0;
    let p0 = place_at(0);
    for (i, slot) in table.iter_mut().enumerate() {
        let at = i as f64 / (STEPS - 1) as f64;
        while segment + 1 < colors.len() && at >= place_at(segment + 1) {
            segment += 1;
        }
        let mut color = if at < p0 { first } else { last };
        if at >= p0 && segment + 1 < colors.len() {
            let p_cur = place_at(segment);
            let span = place_at(segment + 1) - p_cur;
            let part = if span > 0.0 { (at - p_cur) / span } else { 1.0 } as f32;
            color = crate::grid::mix(colors[segment], colors[segment + 1], part);
        }
        *slot = crate::ramp::premultiplied(color);
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::over_color;
    use crate::ink::{Ink, Outline};
    use crate::outline::{Cap, Join};

    fn draw_gradient_reference(canvas: &mut Canvas, gradient: &Gradient, area: &Area, inverse: &Place, round: &Round) {
        if !(gradient.size[0] > 0.0 && gradient.size[1] > 0.0) || gradient.colors.is_empty() {
            return;
        }
        let table = ramp_table(gradient.colors, gradient.places);
        let along: Point = std::array::from_fn(|axis| gradient.end[axis] - gradient.start[axis]);
        let coverage = shaped(area, inverse, &[round], |point| round.coverage(point));
        let (length, turn) = (along[0] * along[0] + along[1] * along[1], along[1].atan2(along[0]));
        canvas.change_runs(&coverage, 1, |_lut, row, first, value, out| {
            for (at, pixel) in out.iter_mut().enumerate() {
                let point = inverse.center(first + at as i64, row);
                let [x, y]: Point = std::array::from_fn(|axis| point[axis] / gradient.size[axis] - gradient.start[axis]);
                let part = match gradient.spread {
                    Spread::Axial if length > 0.0 => (x * along[0] + y * along[1]) / length,
                    Spread::Axial => 0.0,
                    Spread::Radial if along[0] != 0.0 && along[1] != 0.0 => (x / along[0]).hypot(y / along[1]),
                    Spread::Radial => 1.0,
                    Spread::Conic => {
                        let angle = (y.atan2(x) - turn) / (2.0 * PI);
                        angle - angle.floor()
                    }
                };
                over_color(std::slice::from_mut(pixel), times(table[step(part)], value), None);
            }
        });
    }

    #[test]
    fn axial_rows_match_individual_pixels_with_clipping_and_underpaint() {
        let area = Area { columns: -7..92, rows: -4..21 };
        let inverse = Place { a: -1., b: 0., c: 0., d: 1., tx: 92., ty: 4. };
        let round = Round {
            middle: [49.5, 12.5], size: [99., 25.], radius: 0., corners: [true; 4], unit: 1., continuous: false,
        };
        for radius in [0., 8.5] {
            let round = Round { radius, ..round };
            for end in [[1., 0.], [0., 1.], [0., 0.]] {
                for alpha in [0., 0.43, 1.] {
                    let colors = [[1., 0.3, 0.4, alpha], [0., 0.8, 1., 1.]];
                    let gradient = Gradient {
                        spread: Spread::Axial, size: round.size, start: [0.; 2], end, colors: &colors, places: None,
                    };
                    let mut got = Canvas::new(-3, -6, 82, 30).unwrap();
                    let mut want = got.empty();
                    for _ in 0..2 {
                        got.draw_gradient(&gradient, &area, &inverse, &round);
                        draw_gradient_reference(&mut want, &gradient, &area, &inverse, &round);
                        assert_eq!(got.used(), want.used());
                        assert_eq!(got.bytes(), want.bytes());
                    }
                }
            }
        }
    }

    struct TestRng(u64);
    impl TestRng {
        fn u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0
        }
        fn f64(&mut self) -> f64 {
            ((self.u64() >> 40) as f64) / ((1u32 << 24) as f64)
        }
    }

    #[test]
    fn vector_shades_match_scalar_coverage_and_keep_the_drawn_area() {
        let colors = [[1., 0., 0., 0.6], [0.3, 0.7, 0., 1.], [0., 0., 1., 0.2]];
        let places = [0., 0.25, 1.];
        let table = ramp_table(&colors, Some(&places));
        for side in [13, 64, 81] {
            let mut canvas = Canvas::new(-20, 2, 115, 100).unwrap();
            let area = Area { columns: -7..-7 + side, rows: 9..9 + side };
            let mask: Vec<_> = (0..side * side).map(|i| [if i % 3 == 0 { 255 } else { i as u8 }; 4]).collect();
            canvas.replace_rect(&area, mask.as_flattened(), side as usize);
            let parameter = |x: f64, y: f64| (x > -4.).then_some((x + y - 15.) / 80.);
            canvas.shade_alpha(&colors, &places, parameter);
            assert_eq!(canvas.used(), &area);
            for y in area.rows.clone() {
                for (x, pixel) in area.columns.clone().zip(canvas.line(y, &area.columns)) {
                    let alpha = mask[((y - 9) * side + x + 7) as usize][3];
                    let expected = parameter(x as f64 + 0.5, y as f64 + 0.5).map_or([0; 4], |t| {
                        levels(times(table[step(t)], f32::from(alpha)))
                    });
                    assert_eq!(*pixel, expected);
                }
            }
        }
    }

    #[test]
    fn randomized_gradients_match_scalar_reference() {
        let mut rng = TestRng(0x1234_5678_9abc_def0);
        let spreads = [Spread::Axial, Spread::Radial, Spread::Conic];
        for case in 0..180 {
            let spread = spreads[case % 3];
            let ox = if case % 4 == 0 { -7 } else { 0 };
            let oy = if case % 5 == 0 { -5 } else { 0 };
            let w = 20 + (rng.u64() % 36) as i64;
            let h = 20 + (rng.u64() % 36) as i64;
            let area = Area { columns: ox..ox + w, rows: oy..oy + h };
            let stops = 1 + (rng.u64() % 5) as usize;
            let colors: Vec<Color> = (0..stops)
                .map(|_| {
                    let a = if case % 3 == 0 { 1.0 } else { 0.2 + 0.8 * rng.f64() as f32 };
                    [rng.f64() as f32, rng.f64() as f32, rng.f64() as f32, a]
                })
                .collect();
            let mut places: Vec<f64> = (0..stops).map(|_| rng.f64()).collect();
            places.sort_by(f64::total_cmp);
            let use_places = case % 2 == 0;
            let gradient = Gradient {
                spread,
                size: [w as f64, h as f64],
                start: [rng.f64(), rng.f64()],
                end: [rng.f64(), rng.f64()],
                colors: &colors,
                places: use_places.then_some(&places[..]),
            };
            let inverse = if case % 4 == 3 {
                let (s, c) = (rng.f64() * 2.0 * PI).sin_cos();
                Place { a: c, b: s, c: -s, d: c, tx: 2.0, ty: -3.0 }
            } else {
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: -ox as f64, ty: -oy as f64 }
            };
            let round = Round {
                middle: [w as f64 * 0.5, h as f64 * 0.5],
                size: [w as f64 * 0.9, h as f64 * 0.9],
                radius: 4.0 + rng.f64() * 8.0,
                corners: [true, case % 2 == 0, true, case % 3 != 0],
                unit: 1.0 + rng.f64(),
                continuous: case % 2 == 0,
            };
            let mut got = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let mut want = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let bg = [0.25_f32, 0.35, 0.45, if case % 2 == 0 { 0.8 } else { 0.0 }];
            if bg[3] > 0.0 {
                let full = shaped(&area, &inverse, &[&round], |_| 1.0);
                got.fill(bg, &full);
                want.fill(bg, &full);
            }
            got.draw_gradient(&gradient, &area, &inverse, &round);
            draw_gradient_reference(&mut want, &gradient, &area, &inverse, &round);
            assert_eq!(got.bytes(), want.bytes(), "gradient diff on case {case} ({spread:?})");
        }
    }

    #[test]
    fn randomized_path_fill_stroke_and_ink_match_scalar_reference() {
        let mut rng = TestRng(0xdead_beef_cafe_babe);
        let caps = [Cap::Butt, Cap::Round, Cap::Square];
        let joins = [Join::Miter, Join::Round, Join::Bevel];
        for case in 0..120 {
            let ox = if case % 3 == 0 { -9 } else { 0 };
            let oy = if case % 4 == 0 { -7 } else { 0 };
            let w = 36 + (rng.u64() % 28) as i64;
            let h = 36 + (rng.u64() % 28) as i64;
            let mut elems = Vec::new();
            let contours = 1 + (rng.u64() % 2) as usize;
            for _ in 0..contours {
                elems.push(Element::Move([rng.f64() * w as f64, rng.f64() * h as f64]));
                for _ in 0..(3 + rng.u64() % 5) {
                    if rng.u64().is_multiple_of(2) {
                        elems.push(Element::Curve(
                            [rng.f64() * w as f64, rng.f64() * h as f64],
                            [rng.f64() * w as f64, rng.f64() * h as f64],
                            [rng.f64() * w as f64, rng.f64() * h as f64],
                        ));
                    } else {
                        elems.push(Element::Line([rng.f64() * w as f64, rng.f64() * h as f64]));
                    }
                }
                if rng.u64().is_multiple_of(2) {
                    elems.push(Element::Close);
                }
            }
            let place = if case % 3 == 1 {
                let (s, c) = (rng.f64() * 2.0 * PI).sin_cos();
                Place { a: c, b: s, c: -s, d: c, tx: ox as f64 + w as f64 * 0.4, ty: oy as f64 + h as f64 * 0.4 }
            } else {
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: ox as f64, ty: oy as f64 }
            };
            let pen = Pen {
                width: 1.5 + rng.f64() * 4.5,
                cap: caps[case % 3],
                join: joins[(case / 3) % 3],
                miter_limit: 2.0 + rng.f64() * 8.0,
            };
            let color = [rng.f64() as f32, rng.f64() as f32, rng.f64() as f32, 0.3 + 0.7 * rng.f64() as f32];
            let unit = 1.0 + rng.f64();
            let dash: &[f64] = if case % 3 == 0 { &[5.0, 3.0] } else { &[] };
            let trim = if case % 4 == 1 { 0.1..0.85 } else { 0.0..1.0 };

            let mut got_fill = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let mut want_fill = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let even_odd = case % 2 == 1;
            got_fill.fill_path(&elems, color, even_odd, &place, unit);
            let lines = polylines(&elems, unit);
            let polys: Vec<Vec<Point>> =
                lines.iter().map(|line| line.points.iter().map(|&[x, y]| place.point(x, y)).collect()).collect();
            let cov = crate::runs::fill(&polys, even_odd, want_fill.whole());
            want_fill.fill(color, &cov);
            assert_eq!(got_fill.bytes(), want_fill.bytes(), "fill_path diff on case {case}");

            let mut got_stroke = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let mut want_stroke = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            got_stroke.stroke_path(&elems, color, &pen, trim.clone(), dash, &place, unit);
            let mut stroke_lines = trimmed(polylines(&elems, unit), trim.start, trim.end);
            if !dash.is_empty() {
                stroke_lines = dashed(stroke_lines, dash, 0.0, &polylines(&chorded(&elems), 1.0));
            }
            let mut stroke_polys = Vec::new();
            outline_placed(&stroke_lines, &pen, unit, &place, |poly| stroke_polys.push(poly.to_vec()));
            let stroke_cov = crate::runs::fill(&stroke_polys, false, want_stroke.whole());
            want_stroke.fill(color, &stroke_cov);
            assert_eq!(got_stroke.bytes(), want_stroke.bytes(), "stroke_path diff on case {case}");

            let area = Area { columns: ox..ox + w, rows: oy..oy + h };
            let mut ink = Ink::new(Canvas::new(ox, oy, w as usize, h as usize).unwrap(), &area);
            ink.clip(&Outline::Path { elements: &elems, place, unit });
            ink.stroke(&elems, color, &pen, dash, &place, unit);
            let mut ref_canvas = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let clip_cov = crate::runs::fill(&polys, false, &area).in_levels();
            let mut ink_lines = polylines(&elems, unit);
            if !dash.is_empty() {
                ink_lines = dashed(ink_lines, dash, 0.0, &polylines(&chorded(&elems), 1.0));
            }
            let mut ink_polys = Vec::new();
            outline_placed(&ink_lines, &pen, unit, &place, |poly| ink_polys.push(poly.to_vec()));
            let ink_cov = crate::runs::fill(&ink_polys, false, &area).in_levels().masked(&clip_cov);
            ref_canvas.fill(color, &ink_cov);
            assert_eq!(ink.canvas().bytes(), ref_canvas.bytes(), "ink diff on case {case}");
        }
    }

    #[test]
    fn layered_path_matches_offscreen_composite_and_tight_used() {
        let mut rng = TestRng(0xa1b2_c3d4_e5f6_0718);
        for case in 0..48 {
            let ox = if case % 3 == 0 { -11 } else { 0 };
            let oy = if case % 4 == 0 { -7 } else { 0 };
            let w = 48 + (rng.u64() % 24) as i64;
            let h = 48 + (rng.u64() % 24) as i64;
            let mut elems = Vec::new();
            elems.push(Element::Move([rng.f64() * w as f64, rng.f64() * h as f64]));
            for _ in 0..6 {
                if rng.u64().is_multiple_of(2) {
                    elems.push(Element::Curve(
                        [rng.f64() * w as f64, rng.f64() * h as f64],
                        [rng.f64() * w as f64, rng.f64() * h as f64],
                        [rng.f64() * w as f64, rng.f64() * h as f64],
                    ));
                } else {
                    elems.push(Element::Line([rng.f64() * w as f64, rng.f64() * h as f64]));
                }
            }
            elems.push(Element::Close);
            let place = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: ox as f64, ty: oy as f64 };
            let a = match case % 4 {
                0 => 1.0_f32,
                1 => 0.0,
                _ => (1 + (rng.u64() % 254)) as f32 / 255.0,
            };
            let color = [
                (rng.u64() % 256) as f32 / 255.0 * a,
                (rng.u64() % 256) as f32 / 255.0 * a,
                (rng.u64() % 256) as f32 / 255.0 * a,
                a,
            ];
            let clip = Area {
                columns: ox + 6..ox + w - 8,
                rows: oy + 5..oy + h - 7,
            };
            let pen = Pen {
                width: 2.5,
                cap: Cap::Round,
                join: Join::Miter,
                miter_limit: 4.0,
            };
            let mut got = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let mut want = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            if case % 2 == 0 {
                let bg: Vec<u8> = (0..(w * h * 4) as usize).map(|i| ((i * 37 + case * 13) % 256) as u8).collect();
                got.replace_bytes(&bg);
                want.replace_bytes(&bg);
            }
            got.fill_path_layered(&elems, color, case % 2 == 1, &place, 1.0, &clip);
            let mut layer = Canvas::new(
                clip.columns.start,
                clip.rows.start,
                (clip.columns.end - clip.columns.start) as usize,
                (clip.rows.end - clip.rows.start) as usize,
            )
            .unwrap();
            layer.fill_path(&elems, color, case % 2 == 1, &place, 1.0);
            want.composite(&layer, 1.0);
            assert_eq!(got.bytes(), want.bytes(), "layered fill diff on case {case}");

            let mut got_s = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            let mut want_s = Canvas::new(ox, oy, w as usize, h as usize).unwrap();
            if case % 2 == 0 {
                let bg: Vec<u8> = (0..(w * h * 4) as usize).map(|i| ((i * 29 + case * 7) % 256) as u8).collect();
                got_s.replace_bytes(&bg);
                want_s.replace_bytes(&bg);
            }
            got_s.stroke_path_layered(&elems, color, &pen, 0.0..1.0, &[], &place, 1.0, &clip);
            let mut layer_s = Canvas::new(
                clip.columns.start,
                clip.rows.start,
                (clip.columns.end - clip.columns.start) as usize,
                (clip.rows.end - clip.rows.start) as usize,
            )
            .unwrap();
            layer_s.stroke_path(&elems, color, &pen, 0.0..1.0, &[], &place, 1.0);
            want_s.composite(&layer_s, 1.0);
            assert_eq!(got_s.bytes(), want_s.bytes(), "layered stroke diff on case {case}");
        }

        let mut c = Canvas::new(0, 0, 128, 128).unwrap();
        let rect = [
            Element::Move([20.0, 30.0]),
            Element::Line([90.0, 30.0]),
            Element::Line([90.0, 80.0]),
            Element::Line([20.0, 80.0]),
            Element::Close,
        ];
        let place = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
        c.fill_path(&rect, [0.5, 0.5, 0.5, 1.0], false, &place, 1.0);
        assert_eq!(c.used(), &Area { columns: 20..90, rows: 30..80 });
    }

    #[test]
    fn parallel_fill_path_matches_runs_fill_deterministically() {
        let count = 900usize;
        let height = 440.0_f64;
        let mut elems = Vec::with_capacity(count + 2);
        for index in 0..count {
            let x = (index * 7919 % 641) as f64 / 2.0 - 10.0;
            let y = (index as f64 * height / count as f64 * 4.0).round() / 4.0
                - if index.is_multiple_of(2) { 40.0 } else { 0.0 };
            if index == 0 {
                elems.push(Element::Move([x, y]));
            } else {
                elems.push(Element::Line([x, y]));
            }
        }
        elems.push(Element::Close);
        let place = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
        let color = [0.2 * 0.7, 0.6 * 0.7, 0.9 * 0.7, 0.7];
        for even_odd in [false, true] {
            let mut got = Canvas::new(0, 0, 300, 400).unwrap();
            let mut want = Canvas::new(0, 0, 300, 400).unwrap();
            got.fill_path(&elems, color, even_odd, &place, 1.0);
            let lines = polylines(&elems, 1.0);
            let polys: Vec<Vec<Point>> = lines.iter().map(|line| line.points.clone()).collect();
            let cov = crate::runs::fill(&polys, even_odd, want.whole());
            want.fill(color, &cov);
            assert_eq!(got.bytes(), want.bytes(), "parallel fill mismatch even_odd={even_odd}");
            assert!(!got.used().is_empty());
        }
    }

    #[test]
    fn fill_gradient_masked_matches_combined_runs_coverage() {
        let colors = [[1.0, 0.2, 0.1, 0.8], [0.1, 0.6, 1.0, 1.0]];
        let area = Area { columns: -4..28, rows: -2..22 };
        let inverse = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 4.0, ty: 2.0 };
        let mask: Vec<u8> = (0..32 * 24)
            .map(|i| if i % 7 == 0 { 0 } else if i % 7 == 1 { 255 } else { ((i * 29) % 255) as u8 })
            .collect();
        let rect = vec![[-2.0, 0.0], [26.0, 0.0], [26.0, 20.0], [-2.0, 20.0]];
        let cov = crate::runs::fill(&[rect], false, &area);
        let mut combined = Runs::new(-2);
        for row in -2..22 {
            for run in cov.row(row) {
                for col in run.start.max(-4)..run.end.min(28) {
                    let m = mask[(row + 2) as usize * 32 + (col + 4) as usize];
                    if m > 0 {
                        combined.add(col, col + 1, run.value * (f32::from(m) / 255.0));
                    }
                }
            }
            combined.end_row();
        }
        for spread in [Spread::Axial, Spread::Radial, Spread::Conic] {
            let gradient = Gradient {
                spread,
                size: [32.0, 24.0],
                start: [0.2, 0.2],
                end: [0.8, 0.9],
                colors: &colors,
                places: None,
            };
            let mut got = Canvas::new(-4, -2, 32, 24).unwrap();
            let mut want = Canvas::new(-4, -2, 32, 24).unwrap();
            let bg: Vec<u8> = (0..32 * 24 * 4).map(|i| ((i * 17) % 251) as u8).collect();
            got.replace_bytes(&bg);
            want.replace_bytes(&bg);
            got.fill_gradient_masked(&gradient, &inverse, &cov, &mask);
            want.fill_gradient(&gradient, &inverse, combined.clone());
            assert_eq!(got.bytes(), want.bytes(), "gradient masked mismatch for {spread:?}");
        }
    }

    #[test]
    fn whole_picture_fast_path_matches_float_path_across_edges() {
        let (sw, sh) = (37usize, 29usize);
        let mut src = vec![0u8; sw * sh * 4];
        let mut rng = TestRng(0xfeed_face_cafe_0001);
        for (i, px) in src.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let a = match i % 11 {
                0 => 0u8,
                1 | 2 | 3 => 255u8,
                _ => (1 + (rng.u64() % 254)) as u8,
            };
            let c = |v: u64| (v % (u64::from(a) + 1)) as u8;
            *px = [c(rng.u64()), c(rng.u64()), c(rng.u64()), a];
        }
        let image = Image::new(&src, sw, sh, sw * 4).unwrap();
        let bg: Vec<u8> = (0..80 * 64 * 4).map(|i| ((i * 31 + 17) % 251) as u8).collect();
        let cases: &[(Place, [f64; 2], bool, Option<[f32; 4]>, f64, Area)] = &[
            (
                Place { a: -1.0, b: 0.0, c: 0.0, d: 1.0, tx: 37.0, ty: 0.0 },
                [37.0, 29.0],
                false,
                None,
                0.0,
                Area { columns: 0..37, rows: 0..29 },
            ),
            (
                Place { a: -1.0, b: 0.0, c: 0.0, d: -1.0, tx: 37.0, ty: 29.0 },
                [37.0, 29.0],
                false,
                None,
                6.5,
                Area { columns: -5..45, rows: -4..35 },
            ),
            (
                Place { a: 0.5, b: 0.0, c: 0.0, d: 0.5, tx: 0.0, ty: 0.0 },
                [37.0, 29.0],
                true,
                None,
                8.0,
                Area { columns: 0..80, rows: 0..64 },
            ),
            (
                Place { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: 1.0, ty: 0.0 },
                [37.0, 29.0],
                true,
                None,
                0.0,
                Area { columns: 0..24, rows: 0..18 },
            ),
            (
                Place { a: 0.37, b: 0.0, c: 0.0, d: 0.43, tx: -3.0, ty: -2.0 },
                [37.0, 29.0],
                true,
                None,
                5.25,
                Area { columns: 0..72, rows: 0..56 },
            ),
            (
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: -8.0, ty: -6.0 },
                [37.0, 29.0],
                false,
                None,
                4.0,
                Area { columns: 0..53, rows: 0..41 },
            ),
            (
                Place { a: -1.0, b: 0.0, c: 0.0, d: 1.0, tx: 37.0, ty: 0.0 },
                [37.0, 29.0],
                true,
                Some([0.9, 0.2, 0.3, 0.8]),
                3.0,
                Area { columns: 0..37, rows: 0..29 },
            ),
            (
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: f64::NAN, ty: 0.0 },
                [37.0, 29.0],
                true,
                None,
                0.0,
                Area { columns: 0..16, rows: 0..12 },
            ),
            (
                Place { a: f64::INFINITY, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 },
                [37.0, 29.0],
                true,
                None,
                0.0,
                Area { columns: 0..16, rows: 0..12 },
            ),
            (
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 },
                [0.0, 29.0],
                true,
                None,
                0.0,
                Area { columns: 0..16, rows: 0..12 },
            ),
            (
                Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 },
                [f64::NAN, 29.0],
                true,
                None,
                0.0,
                Area { columns: 0..16, rows: 0..12 },
            ),
        ];
        for (idx, (inverse, size, is_nearest, tint, radius, area)) in cases.iter().enumerate() {
            let look = Look { image, corner: [0.0, 0.0], size: *size, is_nearest: *is_nearest, tint: *tint };
            let frame = Round {
                middle: [size[0] * 0.5, size[1] * 0.5],
                size: *size,
                radius: *radius,
                corners: [true, idx % 2 == 0, true, idx % 3 != 0],
                unit: 1.0,
                continuous: idx % 2 == 0,
            };
            let w = (area.columns.end - area.columns.start) as usize;
            let h = (area.rows.end - area.rows.start) as usize;
            let mut got = Canvas::new(area.columns.start, area.rows.start, w, h).unwrap();
            let mut want = Canvas::new(area.columns.start, area.rows.start, w, h).unwrap();
            if idx % 2 == 0 {
                let slice: Vec<u8> = bg.iter().copied().cycle().take(w * h * 4).collect();
                got.replace_bytes(&slice);
                want.replace_bytes(&slice);
            }
            let pic = Picture::new(&look, area, inverse, &frame, None);
            got.change_with(pic.area(), 4, |state, row, first, line| pic.paint(state, row, first, line));
            let slow = Picture { is_whole: false, all_whole: false, ..Picture::new(&look, area, inverse, &frame, None) };
            want.change_with(slow.area(), 4, |state, row, first, line| slow.paint(state, row, first, line));
            assert_eq!(got.bytes(), want.bytes(), "whole picture mismatch on case {idx}");
        }
    }
}
