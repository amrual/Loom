use crate::canvas::Area;
use crate::number::{least, most};
use crate::runs::Runs;
use crate::shape::Place;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EdgeWidth {
    Fixed,
    Projected,
}

#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub middle: [f64; 2],
    pub size: [f64; 2],
    pub radius: f64,
    pub corners: [bool; 4],
    pub unit: f64,
    /// Corners follow Core Animation's continuous curve instead of a circle.
    pub continuous: bool,
}

impl Round {
    fn radius(&self) -> f64 {
        most(0.0, least(self.radius, least(self.size[0], self.size[1]) / 2.0))
    }

    pub(crate) fn coverage(&self, point: [f64; 2]) -> f32 {
        self.edge_coverage(point, EdgeWidth::Fixed, false)
    }

    fn edge_coverage(&self, point: [f64; 2], width: EdgeWidth, inner: bool) -> f32 {
        if !(self.size[0] > 0.0 && self.size[1] > 0.0) {
            return 0.0;
        }
        let corner = if point[1] < self.middle[1] { 0 } else { 2 } + if point[0] < self.middle[0] { 0 } else { 1 };
        let radius = if self.corners[corner] { self.radius() } else { 0.0 };
        if self.continuous && radius > 0.0 {
            let half = [self.size[0] / 2.0, self.size[1] / 2.0];
            let from_corner = [0, 1].map(|axis| (point[axis] - self.middle[axis]).abs() - half[axis]);
            let distance = continuous_distance(from_corner, half, radius);
            return most(0.0, least(1.0, 0.5 - distance * self.unit)) as f32;
        }
        let past = |axis: usize| (point[axis] - self.middle[axis]).abs() - (self.size[axis] / 2.0 - radius);
        let (across, down) = (past(0), past(1));
        let farther = most(across, down);
        let outside = if least(across, down) > 0.0 {
            if across < 1e100 && down < 1e100 {
                (across * across + down * down).sqrt()
            } else {
                across.hypot(down)
            }
        } else {
            most(farther, 0.0)
        };
        let distance = outside + least(farther, 0.0) - radius;
        let edge = if width == EdgeWidth::Projected && radius > 0.0 && across > 0.0 && down > 0.0 && outside > 0.0 {
            if inner && farther > radius {
                return 0.0;
            }
            across / outside + down / outside
        } else {
            1.0
        };
        most(0.0, least(1.0, 0.5 - distance * self.unit / edge)) as f32
    }

    pub(crate) fn reach(&self, inverse: &Place, row: i64, columns: &Range<i64>) -> [Range<i64>; 2] {
        let (y, soft) = (row as f64 + 0.5, 0.5 / self.unit);
        let lines = [[inverse.a, inverse.c * y, inverse.tx], [inverse.b, inverse.d * y, inverse.ty]];
        let far = most((columns.start as f64).abs(), (columns.end as f64).abs()) + 1.0;
        let slack: [f64; 2] = std::array::from_fn(|axis| {
            let [step, shift, origin] = lines[axis].map(f64::abs);
            (step * far + shift + origin + self.middle[axis].abs() + self.size[axis].abs() + soft) * 1e-12
        });
        if !(slack[0] + slack[1]).is_finite() {
            return [columns.clone(), columns.start..columns.start];
        }
        let within = |edges: [f64; 2]| {
            (0..2).fold((f64::NEG_INFINITY, f64::INFINITY), |(low, high), axis| {
                let [step, shift, origin] = lines[axis];
                let (start, limit) =
                    (step * 0.5 + shift + origin - self.middle[axis], self.size[axis] / 2.0 + edges[axis]);
                if limit < 0.0 || step == 0.0 && start.abs() > limit {
                    return (f64::INFINITY, f64::NEG_INFINITY);
                }
                if step == 0.0 {
                    return (low, high);
                }
                let (from, to) = ((-limit - start) / step, (limit - start) / step);
                (most(low, least(from, to)), least(high, most(from, to)))
            })
        };
        let inside = |low: f64, high: f64| {
            let start = (low as i64).clamp(columns.start, columns.end);
            start..(high as i64).clamp(start, columns.end)
        };
        if self.continuous && self.radius() > 0.0 && self.corners.contains(&true) {
            let outer = within([2.0 * soft + slack[0], 2.0 * soft + slack[1]]);
            let r = self.radius();
            let reach = CONTINUOUS_CORNER_REACH * r;
            let deep = most(reach, soft);
            let upright = inverse.is_upright() && self.corners == [true; 4];
            if inverse.is_upright() && self.unit > 0.0 && self.corners != [true; 4] && columns.end.saturating_sub(columns.start) > 32 {
                return self.reach_continuous_asym(lines, columns, soft, slack);
            }
            if upright && self.unit > 0.0 {
                let half = [self.size[0] / 2.0, self.size[1] / 2.0];
                let from_y = (lines[1][1] + lines[1][2] - self.middle[1]).abs() - half[1];
                let (out_x, in_x) = if from_y <= -reach - soft - slack[1] {
                    (2.0 * soft, -soft)
                } else if from_y >= 2.0 * soft + slack[1] {
                    return [columns.start..columns.start, columns.start..columns.start];
                } else {
                    let mut o_lo = -reach;
                    let mut o_hi = 2.0 * soft;
                    for _ in 0..10 {
                        let mid = 0.5 * (o_lo + o_hi);
                        if continuous_distance([mid, from_y], half, r) >= soft {
                            o_hi = mid;
                        } else {
                            o_lo = mid;
                        }
                    }
                    let in_x = if from_y > -soft - slack[1] {
                        -deep
                    } else if continuous_distance([-reach, from_y], half, r) > -soft {
                        -half[0] - 1.0
                    } else {
                        let mut i_lo = -reach;
                        let mut i_hi = 0.0;
                        for _ in 0..10 {
                            let mid = 0.5 * (i_lo + i_hi);
                            if continuous_distance([mid, from_y], half, r) <= -soft {
                                i_lo = mid;
                            } else {
                                i_hi = mid;
                            }
                        }
                        i_lo
                    };
                    (o_hi, in_x)
                };
                let outer = within([out_x + slack[0], 2.0 * soft + slack[1]]);
                let (low, high) = within([in_x - slack[0], 2.0 * soft - slack[1]]);
                return [inside(outer.0.floor() - 1.0, outer.1.ceil() + 2.0), inside(low.ceil() + 1.0, high.floor())];
            }
            let inner = if self.unit > 0.0 {
                let (low, high) = within([-deep - slack[0], -deep - slack[1]]);
                inside(low.ceil() + 1.0, high.floor())
            } else {
                columns.start..columns.start
            };
            return [inside(outer.0.floor() - 1.0, outer.1.ceil() + 2.0), inner];
        }
        let soft = if self.radius() > 0.0 {
            soft * std::f64::consts::SQRT_2
        } else {
            soft
        };
        let both = slack[0] + slack[1];
        let past = (lines[1][1] + lines[1][2] - self.middle[1]).abs() - self.size[1] / 2.0;
        let arc = |radius: f64, edge: f64, past: f64| match (past + radius, radius + edge) {
            (past, _) if past <= 0.0 => edge,
            (past, reach) if reach > past => (reach * reach - past * past).sqrt() - radius,
            _ => f64::NEG_INFINITY,
        };
        let radius = if self.corners == [true; 4] { self.radius() } else { 0.0 };
        let (deep, is_upright) = (-most(self.radius(), soft), inverse.is_upright());
        let across = if is_upright { arc(radius, soft + both, past - both) } else { soft };
        let outer = within([across + slack[0], soft + slack[1]]);
        let boxes = match is_upright {
            true => [[arc(self.radius(), -soft - both, past + both), -soft]; 2],
            false => [[deep, -soft], [-soft, deep]],
        };
        let inner = boxes.map(|[across, down]| {
            let (low, high) = within([across - slack[0], down - slack[1]]);
            inside(low.ceil() + 1.0, high.floor())
        });
        let [first, second] = inner;
        let inner = if first.end - first.start > second.end - second.start { first } else { second };
        [inside(outer.0.floor() - 1.0, outer.1.ceil() + 2.0), inner]
    }

    #[inline(never)]
    fn reach_continuous_asym(
        &self,
        lines: [[f64; 3]; 2],
        columns: &Range<i64>,
        soft: f64,
        slack: [f64; 2],
    ) -> [Range<i64>; 2] {
        let inside = |low: f64, high: f64| {
            let start = (low as i64).clamp(columns.start, columns.end);
            start..(high as i64).clamp(start, columns.end)
        };
        let within_x = |low_x: f64, high_x: f64, edge_y: f64| {
            let (start_y, limit_y) = (lines[1][0] * 0.5 + lines[1][1] + lines[1][2] - self.middle[1], self.size[1] / 2.0 + edge_y);
            if limit_y < 0.0 || start_y.abs() > limit_y || low_x > high_x {
                return (f64::INFINITY, f64::NEG_INFINITY);
            }
            let (step_x, start_x) = (lines[0][0], lines[0][0] * 0.5 + lines[0][1] + lines[0][2] - self.middle[0]);
            if step_x == 0.0 {
                return if start_x >= low_x && start_x <= high_x {
                    (f64::NEG_INFINITY, f64::INFINITY)
                } else {
                    (f64::INFINITY, f64::NEG_INFINITY)
                };
            }
            let (from, to) = ((low_x - start_x) / step_x, (high_x - start_x) / step_x);
            (least(from, to), most(from, to))
        };
        let r = self.radius();
        let reach = CONTINUOUS_CORNER_REACH * r;
        let deep = most(reach, soft);
        let half = [self.size[0] / 2.0, self.size[1] / 2.0];
        let y_at = lines[1][1] + lines[1][2];
        let from_y = (y_at - self.middle[1]).abs() - half[1];
        if from_y >= 2.0 * soft + slack[1] {
            return [columns.start..columns.start, columns.start..columns.start];
        }
        let row_base = if y_at < self.middle[1] { 0 } else { 2 };
        let (left_on, right_on) = (self.corners[row_base], self.corners[row_base + 1]);
        let (out_x, in_x) = if !left_on && !right_on {
            (soft, -soft)
        } else if from_y <= -reach - soft - slack[1] {
            (2.0 * soft, -soft)
        } else if from_y > 0.0 {
            (2.0 * soft, -deep)
        } else {
            let ext = CONTINUOUS_CORNER_REACH - 1.0;
            let blend_x = ((half[0] / r - 1.0) / ext).clamp(0.0, 1.0);
            let blend_y = ((half[1] / r - 1.0) / ext).clamp(0.0, 1.0);
            let (y_sq, y_slope) = continuous_axis(from_y, blend_y, r);
            let dist = |fx: f64| {
                let (x_sq, x_slope) = continuous_axis(fx, blend_x, r);
                let square = x_sq + y_sq;
                if square == 0.0 { most(fx, from_y) } else { (square - square.sqrt()) / (x_slope + y_slope) }
            };
            let (mut o_lo, mut o_hi) = (-reach, 2.0 * soft);
            for _ in 0..10 {
                let mid = 0.5 * (o_lo + o_hi);
                if dist(mid) >= soft { o_hi = mid; } else { o_lo = mid; }
            }
            let in_x = if from_y > -soft - slack[1] || soft > 0.5 * r {
                -deep
            } else if dist(-reach) > -soft {
                -half[0] - 1.0
            } else {
                let (mut i_lo, mut i_hi) = (-reach, 0.0);
                for _ in 0..10 {
                    let mid = 0.5 * (i_lo + i_hi);
                    if dist(mid) <= -soft { i_lo = mid; } else { i_hi = mid; }
                }
                i_lo
            };
            (o_hi, in_x)
        };
        let edge_y = if left_on || right_on { 2.0 * soft } else { soft };
        let mut lo_out = -(half[0] + if left_on { out_x } else { soft } + slack[0]);
        let mut hi_out = half[0] + if right_on { out_x } else { soft } + slack[0];
        if left_on != right_on {
            if left_on { lo_out = least(lo_out, -slack[0]); } else { hi_out = most(hi_out, slack[0]); }
        }
        let outer = within_x(lo_out, hi_out, edge_y + slack[1]);
        let inner = if from_y <= -soft - slack[1] {
            let mut lo_in = -(half[0] + if left_on { in_x } else { -soft } - slack[0]);
            let mut hi_in = half[0] + if right_on { in_x } else { -soft } - slack[0];
            if left_on != right_on && in_x < -half[0] {
                if left_on { lo_in = slack[0]; } else { hi_in = -slack[0]; }
            }
            let (low, high) = within_x(lo_in, hi_in, edge_y - slack[1]);
            inside(low.ceil() + 1.0, high.floor())
        } else {
            columns.start..columns.start
        };
        [inside(outer.0.floor() - 1.0, outer.1.ceil() + 2.0), inner]
    }
}

fn continuous_axis(from_corner: f64, blend: f64, radius: f64) -> (f64, f64) {
    let extension = CONTINUOUS_CORNER_REACH - 1.0;
    let circle = from_corner / radius + 1.0;
    let bend = ((1.14 - extension - circle) / 1.14).clamp(0.0, 1.0);
    let bend_squared = bend * bend;
    let curve = (circle + bend_squared * (0.28182 + bend * (0.672913 - 0.426068 * bend_squared))).max(0.0);
    let curve_slope = 1.0 - bend * (0.494421 + bend * (1.770824 - 1.868719 * bend_squared));
    let arc = circle.max(0.0);
    let arc_sq = arc * arc;
    (arc_sq + (curve * curve - arc_sq) * blend, (arc + (curve * curve_slope - arc) * blend) / radius)
}

/// How far from a corner a continuous curve leaves the edge, in radii.
const CONTINUOUS_CORNER_REACH: f64 = 1.528665;

/// The signed distance from a point to the edge of a box whose corners follow
/// Core Animation's continuous curve, scaled so that `0.5 - distance` is the
/// coverage of a pixel; the scale is the sum of the gradient's components, not
/// its length. `from_corner` is the vector from the corner to the point, with
/// the point mirrored into the bottom right quadrant. The curve is a circle
/// whose coordinates bend near the edges, so that it leaves an edge
/// `CONTINUOUS_CORNER_REACH` radii before the corner; along a side whose half
/// is shorter than that reach, it blends with the circle. This is
/// `continuous_corner_sdf` of the window's shader.
fn continuous_distance(from_corner: [f64; 2], half: [f64; 2], radius: f64) -> f64 {
    let extension = CONTINUOUS_CORNER_REACH - 1.0;
    let mut square = 0.0;
    let mut slope = 0.0;
    for axis in 0..2 {
        let circle = from_corner[axis] / radius + 1.0;
        let bend = ((1.14 - extension - circle) / 1.14).clamp(0.0, 1.0);
        let bend_squared = bend * bend;
        let curve = (circle + bend_squared * (0.28182 + bend * (0.672913 - 0.426068 * bend_squared))).max(0.0);
        let curve_slope = 1.0 - bend * (0.494421 + bend * (1.770824 - 1.868719 * bend_squared));
        let arc = circle.max(0.0);
        let blend = ((half[axis] / radius - 1.0) / extension).clamp(0.0, 1.0);
        let mix = |from: f64, to: f64| from + (to - from) * blend;
        square += mix(arc * arc, curve * curve);
        slope += mix(arc, curve * curve_slope) / radius;
    }
    if square == 0.0 {
        return most(from_corner[0], from_corner[1]);
    }
    (square - square.sqrt()) / slope
}

pub fn round_coverage(area: &Area, inverse: &Place, outer: &Round, inner: Option<&Round>) -> Runs {
    EdgeWidth::Fixed.coverage(area, inverse, outer, inner)
}

pub fn round_coverage_below(area: &Area, inverse: &Place, outer: &Round, inner: &Round, opacity: f32) -> Runs {
    EdgeWidth::Fixed.coverage_below(area, inverse, outer, inner, opacity)
}

impl EdgeWidth {
    pub fn coverage(self, area: &Area, inverse: &Place, outer: &Round, inner: Option<&Round>) -> Runs {
        match inner {
            Some(inner) => shaped(area, inverse, &[outer, inner], |point| {
                outer.edge_coverage(point, self, false) * (1.0 - inner.edge_coverage(point, self, true))
            }),
            None => shaped(area, inverse, &[outer], |point| outer.edge_coverage(point, self, false)),
        }
    }

    pub fn coverage_below(self, area: &Area, inverse: &Place, outer: &Round, inner: &Round, opacity: f32) -> Runs {
        shaped(area, inverse, &[outer, inner], |point| {
            let whole = outer.edge_coverage(point, self, false);
            let ring = opacity * (1.0 - inner.edge_coverage(point, self, true));
            let seen = 1.0 - whole * ring;
            if seen > 0.0 { whole * (1.0 - ring) / seen } else { 0.0 }
        })
    }
}

pub(crate) fn shaped(area: &Area, inverse: &Place, shapes: &[&Round], value: impl Fn([f64; 2]) -> f32) -> Runs {
    let mut result = Runs::new(area.rows.start);
    if area.is_empty() {
        return result;
    }
    let columns = &area.columns;
    if shapes.len() <= 2 {
        let mut reaches = [[0i64..0, 0i64..0], [0i64..0, 0i64..0]];
        let mut ends = [0i64; 10];
        let count = shapes.len();
        let end_count = count * 4 + 2;
        let repeats = inverse.is_upright() && count > 0 && shapes.iter().all(|shape| {
            shape.unit > 0.0 && (shape.corners == [true; 4] || shape.radius() == 0.0)
        });
        let mut same_row = false;
        for row in area.rows.clone() {
            let same = repeats && shapes.iter().all(|shape| {
                let down = (inverse.center(0, row)[1] - shape.middle[1]).abs() - shape.size[1] / 2.0;
                let reach = if shape.continuous { CONTINUOUS_CORNER_REACH * shape.radius() } else { shape.radius() };
                down <= -most(reach, 0.5 / shape.unit)
            });
            if same && same_row {
                result.repeat_row();
                continue;
            }
            same_row = same;
            let mut cursor = 0;
            for (slot, shape) in reaches[..count].iter_mut().zip(shapes) {
                *slot = shape.reach(inverse, row, columns);
                ends[cursor] = slot[0].start;
                ends[cursor + 1] = slot[0].end;
                ends[cursor + 2] = slot[1].start;
                ends[cursor + 3] = slot[1].end;
                cursor += 4;
            }
            ends[cursor] = columns.start;
            ends[cursor + 1] = columns.end;
            let row_ends = &mut ends[..end_count];
            row_ends.sort_unstable();
            let active = &reaches[..count];
            for pair in row_ends.windows(2) {
                let start = pair[0];
                let end = pair[1];
                if start >= end {
                    continue;
                }
                let is_level = active.iter().all(|[outer, inner]| inner.contains(&start) || !outer.contains(&start));
                if is_level {
                    result.add(start, end, value(inverse.center(start, row)));
                } else {
                    for column in start..end {
                        result.add(column, column + 1, value(inverse.center(column, row)));
                    }
                }
            }
            result.end_row();
        }
        return result;
    }
    let mut reaches: Vec<[Range<i64>; 2]> = Vec::with_capacity(shapes.len());
    let mut ends: Vec<i64> = Vec::with_capacity(shapes.len() * 4 + 2);
    for row in area.rows.clone() {
        reaches.clear();
        reaches.extend(shapes.iter().map(|shape| shape.reach(inverse, row, columns)));
        ends.clear();
        for [outer, inner] in &reaches {
            ends.extend([outer.start, outer.end, inner.start, inner.end]);
        }
        ends.extend([columns.start, columns.end]);
        ends.sort_unstable();
        for pair in ends.windows(2) {
            let is_level = reaches.iter().all(|[outer, inner]| inner.contains(&pair[0]) || !outer.contains(&pair[0]));
            if is_level && pair[0] < pair[1] {
                result.add(pair[0], pair[1], value(inverse.center(pair[0], row)));
            } else {
                (pair[0]..pair[1])
                    .for_each(|column| result.add(column, column + 1, value(inverse.center(column, row))));
            }
        }
        result.end_row();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Area, Place, Round, Runs, shaped};

    #[test]
    fn continuous_rect_spans_match_every_pixel_including_fractional_edges() {
        let area = Area { columns: -8..340, rows: -6..110 };
        for radius in [0.1, 5., 24., 32.] {
            for corners in [[true; 4], [true, false, false, true]] {
                for unit in [0.25, 1., 2.] {
                    for inverse in [
                        Place { a: 1., b: 0., c: 0., d: 1., tx: 0.3125, ty: -0.375 },
                        Place { a: -1., b: 0., c: 0., d: 1., tx: 328., ty: 0.125 },
                        Place { a: 0.95, b: 0.05, c: -0.05, d: 0.95, tx: 3.2, ty: -1. },
                    ] {
                        let round = Round { middle: [164., 50.], size: [320., 96.], radius, corners, unit, continuous: true };
                        let value = |point| round.coverage(point);
                        let mut expected = Runs::new(area.rows.start);
                        for row in area.rows.clone() {
                            for col in area.columns.clone() {
                                expected.add(col, col + 1, value(inverse.center(col, row)));
                            }
                            expected.end_row();
                        }
                        assert_eq!(shaped(&area, &inverse, &[&round], value), expected, "{round:?} {inverse:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn straight_sides_match_individual_samples_through_both_borders() {
        use super::EdgeWidth;
        let area = Area { columns: -4..44, rows: -3..89 };
        for step in [1., -1.] {
            let inverse = Place { a: 1., b: 0., c: 0., d: step, tx: 0.25, ty: if step > 0. { 0.125 } else { 86.375 } };
            for radius in [0., 6.25, 18.] {
                let outer = Round {
                    middle: [20., 43.],
                    size: [39.5, 85.5],
                    radius,
                    corners: [true; 4],
                    unit: 0.5,
                    continuous: false,
                };
                let inner = Round { middle: [21., 37.], size: [33., 69.], radius: 3.5, ..outer };
                for width in [EdgeWidth::Fixed, EdgeWidth::Projected] {
                    let mut expected = Runs::new(area.rows.start);
                    for row in area.rows.clone() {
                        for column in area.columns.clone() {
                            let p = inverse.center(column, row);
                            let value =
                                outer.edge_coverage(p, width, false) * (1. - inner.edge_coverage(p, width, true));
                            expected.add(column, column + 1, value);
                        }
                        expected.end_row();
                    }
                    assert_eq!(width.coverage(&area, &inverse, &outer, Some(&inner)), expected);
                }
            }
        }
    }

    #[test]
    fn continuous_asymmetric_corners_match_every_pixel() {
        let area = Area { columns: -4..164, rows: -4..84 };
        for mask in 1u8..15 {
            let corners = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0];
            for (width, height, radius, unit) in [
                (160., 76., 24., 1.),
                (160., 76., 38., 0.5),
                (50., 76., 38., 2.),
                (160., 12., 6., 0.5),
            ] {
                for inverse in [
                    Place { a: 1., b: 0., c: 0., d: 1., tx: 0.25, ty: -0.375 },
                    Place { a: -1., b: 0., c: 0., d: 1., tx: 160.125, ty: 0.125 },
                    Place { a: 1.25, b: 0., c: 0., d: -0.75, tx: -3.5, ty: 78.25 },
                ] {
                    let round = Round {
                        middle: [80., 38.],
                        size: [width, height],
                        radius,
                        corners,
                        unit,
                        continuous: true,
                    };
                    let mut expected = Runs::new(area.rows.start);
                    for row in area.rows.clone() {
                        for col in area.columns.clone() {
                            expected.add(col, col + 1, round.coverage(inverse.center(col, row)));
                        }
                        expected.end_row();
                    }
                    assert_eq!(
                        super::round_coverage(&area, &inverse, &round, None),
                        expected,
                        "{mask:#b} {width}x{height} r={radius} unit={unit} {inverse:?}"
                    );
                }
            }
        }
        let wide = Area { columns: i64::MIN..i64::MAX, rows: 0..1 };
        let tiny = Round { middle: [0., 0.5], size: [10., 10.], radius: 3., corners: [true, false, false, false], unit: 1., continuous: true };
        let _ = tiny.reach(&Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. }, 0, &wide.columns);
    }

    #[test]
    fn continuous_asymmetric_inner_bound_handles_high_soft_to_radius() {
        let cases = [
            (
                Area { columns: 0..250, rows: 90..93 },
                Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: -0.3 },
                Round { middle: [125., 120.], size: [240., 240.], radius: 60., corners: [true, false, false, false], unit: 1. / 180., continuous: true },
            ),
            (
                Area { columns: -2..44, rows: -2..44 },
                Place { a: 1., b: 0., c: 0., d: 1., tx: 0.125, ty: -0.25 },
                Round { middle: [20., 20.], size: [40., 40.], radius: 0.33, corners: [true, false, false, false], unit: 1., continuous: true },
            ),
        ];
        for (area, inverse, round) in cases {
            let mut expected = Runs::new(area.rows.start);
            for row in area.rows.clone() {
                for col in area.columns.clone() {
                    expected.add(col, col + 1, round.coverage(inverse.center(col, row)));
                }
                expected.end_row();
            }
            assert_eq!(super::round_coverage(&area, &inverse, &round, None), expected, "{round:?}");
        }
        let area = Area { columns: 0..160, rows: 0..160 };
        let inverse = Place { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: -0.3 };
        for ratio in [0.1, 0.3, 0.49, 0.5, 0.55, 1.0, 1.5, 2.0] {
            let radius = 40.0;
            let unit = 0.5 / (radius * ratio);
            for size in [[140., 140.], [140., 80.]] {
                let round = Round { middle: [70., 70.], size, radius, corners: [true, false, false, false], unit, continuous: true };
                let mut expected = Runs::new(area.rows.start);
                for row in area.rows.clone() {
                    for col in area.columns.clone() {
                        expected.add(col, col + 1, round.coverage(inverse.center(col, row)));
                    }
                    expected.end_row();
                }
                assert_eq!(super::round_coverage(&area, &inverse, &round, None), expected, "ratio={ratio} size={size:?}");
            }
        }
    }

    #[test]
    fn runs_of_a_row_are_equal_to_its_pixels_one_by_one() {
        let mut state = 5u64;
        let mut next = |count: u64| {
            state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            (state >> 33) % count
        };
        for turn in 0..20_000 {
            let mut part = |low: f64, high: f64| low + (high - low) * next(4097) as f64 / 4096.0;
            let mut round = || Round {
                middle: [part(-5.0, 45.0), part(-5.0, 25.0)],
                size: [part(0.0, 50.0), part(0.0, 30.0)],
                radius: part(-5.0, 25.0),
                corners: std::array::from_fn(|_| part(0.0, 1.0) < 0.8),
                unit: [1.0, 0.5, 2.0, 1e-3][part(0.0, 3.0) as usize],
                continuous: part(0.0, 1.0) < 0.3,
            };
            let shapes = [round(), round()];
            let [across, down] = [part(-2.0, 2.0), part(-2.0, 2.0)];
            let (b, c) = [(0.0, 0.0), (down, across), (1e-17, -1e-17), (0.0, 1e-9)][turn % 4];
            let inverse = Place { a: across, b, c, d: down, tx: part(-9.0, 40.0), ty: part(-9.0, 30.0) };
            let area = Area { columns: -3..45, rows: -2..7 };
            let value = |point| shapes[0].coverage(point) * (1.0 - shapes[1].coverage(point));
            let mut single = Runs::new(area.rows.start);
            for row in area.rows.clone() {
                for column in area.columns.clone() {
                    single.add(column, column + 1, value(inverse.center(column, row)));
                }
                single.end_row();
            }
            assert_eq!(shaped(&area, &inverse, &shapes.each_ref(), value), single, "{shapes:?} {inverse:?}");
        }
    }
}
