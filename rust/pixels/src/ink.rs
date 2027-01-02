use crate::canvas::{Area, Canvas, over_levels};
use crate::grid::{Image, Level, Spot, color, mixed};
use crate::layers::{Look, Mixed, Picture};
use crate::number::{least, most};
use crate::outline::{Element, Pen, Point, chorded, dashed, outline_placed, polylines, stroke_buffer};
use crate::round::Round;
use crate::runs::{Run, Runs, fill_edges, push_placed_polygon_edges, push_polygon_edges};
use crate::shape::{Bounds, Path, Place};
use std::ops::Range;

#[derive(Clone, Debug)]
struct State {
    area: Area,
    cover: Option<Runs>,
}

#[derive(Clone, Debug)]
pub struct Ink {
    canvas: Canvas,
    state: State,
    saved: Vec<State>,
}

#[derive(Clone, Copy, Debug)]
pub enum Outline<'a> {
    Rect([f64; 4]),
    Path { elements: &'a [Element], place: Place, unit: f64 },
}

struct Cover {
    area: Area,
    runs: Runs,
}

fn whole(low: f64, high: f64) -> Range<i64> {
    low.floor() as i64..high.ceil() as i64
}

impl Ink {
    pub fn new(canvas: Canvas, area: &Area) -> Self {
        let state = State { area: canvas.whole().shared(area), cover: None };
        Self { canvas, state, saved: Vec::new() }
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    pub fn into_canvas(self) -> Canvas {
        self.canvas
    }

    pub fn canvas_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    pub fn area(&self) -> &Area {
        &self.state.area
    }

    pub fn save(&mut self) {
        self.saved.push(self.state.clone());
    }

    pub fn restore(&mut self) {
        if let Some(state) = self.saved.pop() {
            self.state = state;
        }
    }

    pub fn fill(&mut self, shape: &Outline, color: [f32; 4]) {
        if let (Outline::Rect(edges), None) = (shape, &self.state.cover)
            && edges.iter().all(|&edge| edge as i32 as f64 == edge)
        {
            self.canvas.fill_rect(&self.state.area.shared(&around(*edges)), color);
            return;
        }
        let cover = self.cover(shape);
        self.blend(color, cover);
    }

    pub fn stroke(&mut self, path: &[Element], color: [f32; 4], pen: &Pen, dash: &[f64], place: &Place, unit: f64) {
        if !(pen.width > 0.0 && unit > 0.0) {
            return;
        }
        let area = self.state.area.clone();
        if area.is_empty() {
            return;
        }
        let mut lines = polylines(path, unit);
        if !dash.is_empty() {
            lines = dashed(lines, dash, 0.0, &polylines(&chorded(path), 1.0));
        }
        let total_pts: usize = lines.iter().map(|line| line.points.len()).sum();
        let (left, top) = (area.columns.start as f64, area.rows.start as f64);
        let mut edges = stroke_buffer(total_pts, pen.vertices_per_point(unit));
        outline_placed(&lines, pen, unit, place, |polygon| {
            push_polygon_edges(polygon, left, top, &mut edges);
        });
        let cover = (!edges.is_empty()).then(|| Cover { runs: fill_edges(edges, false, &area).in_levels(), area });
        self.blend(color, cover);
    }

    pub fn clip(&mut self, shape: &Outline) {
        if let (Outline::Rect(edges), None) = (shape, &self.state.cover)
            && edges.iter().all(|edge| (edge - edge.round()).abs() < 0.001)
        {
            self.state.area = self.state.area.shared(&around(*edges));
            return;
        }
        let cover = self.cover(shape);
        self.narrow(cover);
    }

    pub fn clip_mask(&mut self, mask: &Image, frame: [f64; 4], corner: Point, edge: &Round, inverse: &Place) {
        let area = self.state.area.shared(&around(frame));
        if !(edge.size[0] > 0.0 && edge.size[1] > 0.0 && edge.unit > 0.0) || area.is_empty() {
            return self.narrow(None);
        }
        let scale = [mask.width as f64 / edge.size[0], mask.height as f64 / edge.size[1]];
        let spot = |at: f64, count: usize| Spot::new(most(-1e9, least(1e9, at)), count, false);
        let rows = |at: f64| {
            let y = spot((corner[1] - at) * scale[1], mask.height);
            (mask.row(y.first), mask.row(y.second), y.blend)
        };
        let mut runs = Runs::new(area.rows.start);
        for row in area.rows.clone() {
            let [outer, inner] = edge.reach(inverse, row, &area.columns);
            let level = edge.coverage(inverse.center(inner.start, row));
            let fixed = (inverse.b == 0.0).then(|| rows(inverse.center(0, row)[1]));
            for column in outer {
                let point = inverse.center(column, row);
                let inside = if inner.contains(&column) { level } else { edge.coverage(point) };
                if inside > 0.0 {
                    let x = spot((point[0] - corner[0]) * scale[0], mask.width);
                    let (upper, lower, down) = fixed.unwrap_or_else(|| rows(point[1]));
                    let alpha = if x.blend == 0.0 && down == 0.0 {
                        color(upper[x.first])[3]
                    } else {
                        mixed(upper, lower, &x, down)[3]
                    };
                    runs.add(column, column + 1, inside * alpha);
                }
            }
            runs.end_row();
        }
        self.narrow(Some(Cover { area, runs }));
    }

    pub fn composite(&mut self, image: &Image, left: i64, top: i64) {
        let columns = left..left.saturating_add(image.width as i64);
        let area = self.state.area.shared(&Area { columns, rows: top..top.saturating_add(image.height as i64) });
        self.paint(&area, 1, |(), row, first, runs, line| {
            over_levels(line, first, runs, &image.row((row - top) as usize)[(first - left) as usize..]);
        });
    }

    pub fn draw_image(&mut self, look: &Look, frame: [f64; 4], inverse: &Place, edge: &Round) {
        let area = self.state.area.shared(&around(frame));
        let picture = Picture::new(look, &area, inverse, edge, None);
        self.paint(picture.area(), 4, |(mixed, levels): &mut (Mixed, Vec<Level>), row, first, runs, line| {
            levels.clear();
            levels.resize(line.len(), [0; 4]);
            picture.paint(mixed, row, first, levels);
            over_levels(line, first, runs, levels);
        });
    }

    fn paint<State: Default>(
        &mut self,
        area: &Area,
        effort: usize,
        work: impl Fn(&mut State, i64, i64, &[Run], &mut [Level]) + Sync,
    ) {
        let cover = self.state.cover.as_ref();
        let area = cover.map_or(area.clone(), |cover| area.shared(&cover.area()));
        self.canvas.change_with(&area, effort, |state, row, first, line| {
            let whole = [Run { start: first, end: first + line.len() as i64, value: 1.0 }];
            work(state, row, first, cover.map_or(&whole, |cover| cover.row(row)), line);
        });
    }

    fn blend(&mut self, color: [f32; 4], cover: Option<Cover>) {
        if let Some(Cover { runs, .. }) = cover {
            let runs = self.masked(runs);
            self.canvas.fill(color, &runs);
        }
    }

    fn masked(&self, runs: Runs) -> Runs {
        match &self.state.cover {
            Some(cover) => runs.masked(cover),
            None => runs,
        }
    }

    fn narrow(&mut self, cover: Option<Cover>) {
        self.state = match cover {
            Some(Cover { area, runs }) => State { area, cover: Some(self.masked(runs)) },
            None => State { area: Area { columns: 0..0, rows: 0..0 }, cover: None },
        };
    }

    fn cover(&self, shape: &Outline) -> Option<Cover> {
        match *shape {
            Outline::Rect(edges) => self.cover_rect(edges),
            Outline::Path { elements, place, unit } => {
                let lines = polylines(elements, unit);
                let mut bounds = Path::new(false);
                for line in &lines {
                    for &[x, y] in &line.points {
                        let point = place.point(x, y);
                        if point[0].is_finite() && point[1].is_finite() {
                            bounds.join(point, [0.0; 2]);
                        }
                    }
                }
                let Bounds { min_x, min_y, max_x, max_y, .. } = bounds.bounds()?;
                let area = self.state.area.shared(&around([min_x, min_y, max_x, max_y]));
                if area.is_empty() {
                    return None;
                }
                let (left, top) = (area.columns.start as f64, area.rows.start as f64);
                let total_pts: usize = lines.iter().map(|line| line.points.len()).sum();
                let mut edges = Vec::with_capacity(total_pts);
                for line in &lines {
                    push_placed_polygon_edges(&line.points, &place, left, top, &mut edges);
                }
                Some(Cover { runs: fill_edges(edges, false, &area).in_levels(), area })
            }
        }
    }

    fn cover_rect(&self, [left, top, right, bottom]: [f64; 4]) -> Option<Cover> {
        let area = self.state.area.shared(&around([left, top, right, bottom]));
        if area.is_empty() {
            return None;
        }
        let part = |low: f64, high: f64, at: i64| most(0.0, least(high, (at + 1) as f64) - most(low, at as f64));
        let (mut runs, mut last) = (Runs::new(area.rows.start), None);
        for row in area.rows.clone() {
            let down = part(top, bottom, row);
            if last == Some(down) {
                runs.repeat_row();
                continue;
            }
            for column in area.columns.clone() {
                runs.add(column, column + 1, (part(left, right, column) * down) as f32);
            }
            runs.end_row();
            last = Some(down);
        }
        Some(Cover { area, runs })
    }
}

fn around([left, top, right, bottom]: [f64; 4]) -> Area {
    Area { columns: whole(left, right), rows: whole(top, bottom) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_fills_match_coverage_runs_with_clips_and_masks() {
        let canvas = Canvas::new(-4, -3, 21, 13).unwrap();
        for masked in [false, true] {
            let mut ink = Ink::new(canvas.empty(), canvas.whole());
            ink.clip(&Outline::Rect([-3., -2., 14., 8.]));
            if masked {
                ink.clip(&Outline::Rect([-1.75, -0.5, 11.25, 6.75]));
            }
            let mut reference = ink.clone();
            for edges in [
                [-2., 0., 4., 1.],
                [-6., -1., 9., 7.],
                [10., 2., 18., 9.],
                [-8., -3., 20., 14.],
                [4., 2., 4., 6.],
                [18., 0., 23., 5.],
                [6., 4., 1., 2.],
                [0.0005, 0., 4., 2.],
                [-0.25, 0.5, 9.75, 4.25],
            ] {
                for color in [[0.; 4], [0.2, 0.1, 0.4, 0.5], [0.3, 0.6, 0.9, 1.]] {
                    ink.fill(&Outline::Rect(edges), color);
                    reference.blend(color, reference.cover_rect(edges));
                    assert_eq!(ink.canvas().pixels(), reference.canvas().pixels(), "{edges:?} {masked}");
                    assert_eq!(ink.canvas().used(), reference.canvas().used(), "{edges:?} {masked}");
                }
            }
        }
    }

    #[test]
    fn clipped_masks_match_individual_samples_at_the_edges_and_inside() {
        let bytes: Vec<_> = (0..11 * 72).map(|i| (i * 37 + i / 5) as u8).collect();
        let mask = Image::new(&bytes, 17, 11, 72).unwrap();
        let canvas = Canvas::new(-4, -3, 25, 19).unwrap();
        let area = canvas.whole();
        let upright = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };
        for inverse in [
            upright,
            Place { a: 0.75, d: -0.5, tx: 1.25, ty: 9.1, ..upright },
            Place { a: -1., c: 0.2, tx: 16.5, ..upright },
            Place { b: 0.3, c: -0.3, ty: -1.2, ..upright },
        ] {
            for (radius, continuous) in [(0., false), (3.7, false), (2., true)] {
                let edge =
                    Round { middle: [8.5, 5.5], size: [17., 11.], radius, corners: [true; 4], unit: 1., continuous };
                let mut ink = Ink::new(canvas.empty(), area);
                ink.clip_mask(&mask, [-4., -3., 21., 16.], [0., 11.], &edge, &inverse);
                let mut expected = Runs::new(area.rows.start);
                for row in area.rows.clone() {
                    for col in area.columns.clone() {
                        let point = inverse.center(col, row);
                        let x = Spot::new(point[0], mask.width, false);
                        let y = Spot::new(11. - point[1], mask.height, false);
                        let alpha = mixed(mask.row(y.first), mask.row(y.second), &x, y.blend)[3];
                        expected.add(col, col + 1, edge.coverage(point) * alpha);
                    }
                    expected.end_row();
                }
                assert_eq!(ink.state.cover, Some(expected));
            }
        }
    }
}
