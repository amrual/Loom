use crate::blocks::{Colors, HALVES, LANES};
use crate::grid::{Color, mix};
use crate::number::{least, most, sort_by_place};
use crate::shape::Place;

pub(crate) struct Ramp {
    colors: Vec<Color>,
    stops: Option<Vec<f32>>,
    start: [f64; 2],
    axis: [f64; 2],
    place: Place,
}

impl Ramp {
    pub fn new(
        colors: &[Color],
        locations: Option<&[f64]>,
        start: [f64; 2],
        end: [f64; 2],
        place: Place,
    ) -> Option<Self> {
        let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
        let length = dx * dx + dy * dy;
        if colors.is_empty() || length <= 0.0 || !length.is_finite() {
            return None;
        }
        let axis = [dx / length, dy / length];
        let Some(places) = locations else {
            return Some(Self { colors: colors.to_vec(), stops: None, start, axis, place });
        };
        if places.len() != colors.len() || places.iter().any(|&place| !(place as f32).is_finite()) {
            return None;
        }
        let mut pairs: Vec<(Color, f64)> = colors.iter().copied().zip(places.iter().copied()).collect();
        sort_by_place(&mut pairs, |pair| pair.1);
        let (colors, stops) = pairs.into_iter().map(|(color, place)| (color, place as f32)).unzip();
        Some(Self { colors, stops: Some(stops), start, axis, place })
    }

    pub fn is_opaque(&self) -> bool {
        self.colors.iter().all(|color| color[3] == 1.0)
    }

    pub fn is_level(&self) -> bool {
        self.axis[0] == 0.0 && self.place.b == 0.0
    }

    pub fn colors(&self, first: usize, y: usize) -> Colors {
        let (left, row) = (first as f64, y as f64 + 0.5);
        let (across, down) = (self.place.c * row, self.place.d * row);
        let mut parts = [0.0; LANES];
        for (part, half) in parts.iter_mut().zip(HALVES) {
            let at = left + half;
            let x = self.place.a * at + across + self.place.tx;
            *part = self.part(x, self.place.b * at + down + self.place.ty);
        }
        let last = self.colors.len() - 1;
        let p0 = parts[0];
        if p0.is_finite() && parts[1..].iter().all(|&p| p.to_bits() == p0.to_bits()) {
            let position = self.position(p0);
            let index = (position as usize).min(last);
            return splat(self.between(index, position - index as f32));
        }
        let last_f = last as f32;
        let positions = if let Some(stops) = &self.stops {
            if stops.len() <= 1 {
                return splat(self.between(0, 0.0));
            }
            let ascending = parts.windows(2).all(|w| w[0] <= w[1]);
            let descending = !ascending && parts.windows(2).all(|w| w[0] >= w[1]);
            if (ascending || descending) && parts[0].is_finite() && parts[LANES - 1].is_finite() {
                let (lo, hi) = if ascending { (parts[0], parts[LANES - 1]) } else { (parts[LANES - 1], parts[0]) };
                let next = stops.partition_point(|&stop| stop <= lo);
                if next == 0 && hi < stops[0] {
                    return splat(self.between(0, 0.0));
                }
                if next == stops.len() {
                    let index = (last_f as usize).min(last);
                    return splat(self.between(index, last_f - index as f32));
                }
                if next > 0 && hi < stops[next] {
                    let base = (next - 1) as f32;
                    let start = stops[next - 1];
                    let span = stops[next] - start;
                    parts.map(|part| base + (part - start) / span)
                } else {
                    let mut positions = [0.0; LANES];
                    let mut k = next;
                    if ascending {
                        for i in 0..LANES {
                            let part = parts[i];
                            while k < stops.len() && stops[k] <= part {
                                k += 1;
                            }
                            positions[i] = position_at(stops, k, part, last_f);
                        }
                    } else {
                        for i in (0..LANES).rev() {
                            let part = parts[i];
                            while k < stops.len() && stops[k] <= part {
                                k += 1;
                            }
                            positions[i] = position_at(stops, k, part, last_f);
                        }
                    }
                    positions
                }
            } else {
                parts.map(|part| stop_position(stops, part, last_f))
            }
        } else {
            parts.map(|part| part * last_f)
        };
        let indices = positions.map(|position| (position as usize).min(last));
        let index = indices[0];
        let mut colors = [0.0; LANES * 4];
        if indices.iter().all(|&other| other == index) {
            let (from, to) = (self.colors[index], self.colors[(index + 1).min(last)]);
            for (color, position) in colors.as_chunks_mut().0.iter_mut().zip(positions) {
                *color = premultiplied(mix(from, to, position - index as f32));
            }
        } else {
            for ((color, position), index) in colors.as_chunks_mut().0.iter_mut().zip(positions).zip(indices) {
                *color = self.between(index, position - index as f32);
            }
        }
        colors
    }

    fn part(&self, x: f64, y: f64) -> f32 {
        let part = (x - self.start[0]) * self.axis[0] + (y - self.start[1]) * self.axis[1];
        most(0.0, least(1.0, part)) as f32
    }

    pub fn color(&self, x: usize, y: usize) -> Color {
        let point = self.place.point(x as f64 + 0.5, y as f64 + 0.5);
        let position = self.position(self.part(point[0], point[1]));
        let index = (position as usize).min(self.colors.len() - 1);
        self.between(index, position - index as f32)
    }

    fn between(&self, index: usize, part: f32) -> Color {
        premultiplied(mix(self.colors[index], self.colors[(index + 1).min(self.colors.len() - 1)], part))
    }

    fn position(&self, part: f32) -> f32 {
        let last = (self.colors.len() - 1) as f32;
        let Some(stops) = &self.stops else { return part * last };
        stop_position(stops, part, last)
    }
}

#[inline(always)]
fn splat(pixel: Color) -> Colors {
    let mut colors = [0.0; LANES * 4];
    for slot in colors.as_chunks_mut::<4>().0 {
        *slot = pixel;
    }
    colors
}

#[inline(always)]
fn position_at(stops: &[f32], next: usize, part: f32, last: f32) -> f32 {
    if next == 0 {
        0.0
    } else if next == stops.len() {
        last
    } else {
        let start = stops[next - 1];
        (next - 1) as f32 + (part - start) / (stops[next] - start)
    }
}

#[inline(always)]
fn stop_position(stops: &[f32], part: f32, last: f32) -> f32 {
    let next = if part.is_finite() {
        stops.partition_point(|&stop| stop <= part)
    } else {
        stops.iter().position(|&stop| stop > part).unwrap_or(stops.len())
    };
    position_at(stops, next, part, last)
}

pub fn premultiplied(color: Color) -> Color {
    let alpha = color[3];
    [color[0] * alpha, color[1] * alpha, color[2] * alpha, alpha]
}

#[cfg(test)]
mod tests {
    use super::Ramp;
    use crate::shape::Place;

    #[test]
    fn ramp_rejects_nonfinite_and_mismatched_stops() {
        let colors = [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        let identity = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
        let bad = [
            &[-1e308, 1e308][..],
            &[-1e308, 0.5][..],
            &[0.5, 1e308][..],
            &[f64::NAN, 1.0][..],
            &[f64::NEG_INFINITY, f64::INFINITY][..],
            &[0.0][..],
            &[0.0, 0.5, 1.0][..],
            &[][..],
        ];
        for stops in bad {
            assert!(Ramp::new(&colors, Some(stops), [0.0, 0.0], [10.0, 0.0], identity).is_none(), "{stops:?}");
        }
        let ramp = Ramp::new(&colors, Some(&[0.0, 1.0]), [0.0, 0.0], [10.0, 0.0], identity).unwrap();
        assert!(ramp.color(5, 0).iter().all(|value| value.is_finite()));
    }

    #[test]
    fn ramp_colors_stay_finite_for_extreme_f32_stops() {
        let colors = [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        let identity = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
        let stops = [-f64::from(f32::MAX), f64::from(f32::MAX)];
        let ramp = Ramp::new(&colors, Some(&stops), [0.0, 0.0], [10.0, 0.0], identity).unwrap();
        assert!(ramp.color(5, 0).iter().all(|value| value.is_finite()));
        assert!(ramp.colors(0, 0).iter().all(|value| value.is_finite()));
    }

    #[test]
    fn block_lookup_matches_linear_reference_bit_for_bit() {
        use super::{HALVES, LANES, premultiplied, stop_position};
        use crate::grid::mix;

        fn ref_colors(ramp: &Ramp, first: usize, y: usize) -> [f32; LANES * 4] {
            let (left, row) = (first as f64, y as f64 + 0.5);
            let (across, down) = (ramp.place.c * row, ramp.place.d * row);
            let mut parts = [0.0; LANES];
            for (part, half) in parts.iter_mut().zip(HALVES) {
                let at = left + half;
                let x = ramp.place.a * at + across + ramp.place.tx;
                *part = ramp.part(x, ramp.place.b * at + down + ramp.place.ty);
            }
            let last = ramp.colors.len() - 1;
            let last_f = last as f32;
            let positions = match &ramp.stops {
                None => parts.map(|part| part * last_f),
                Some(stops) => parts.map(|part| match stops.iter().position(|&stop| stop > part) {
                    None => last_f,
                    Some(0) => 0.0,
                    Some(next) => (next - 1) as f32 + (part - stops[next - 1]) / (stops[next] - stops[next - 1]),
                }),
            };
            let mut out = [0.0; LANES * 4];
            for (slot, pos) in out.as_chunks_mut::<4>().0.iter_mut().zip(positions) {
                let index = (pos as usize).min(last);
                *slot = premultiplied(mix(ramp.colors[index], ramp.colors[(index + 1).min(last)], pos - index as f32));
            }
            out
        }

        let palette = |count: usize| -> Vec<[f32; 4]> {
            (0..count)
                .map(|i| {
                    let t = i as f32 / count.max(1) as f32;
                    [t, 1.0 - t, (i as f32 * 0.37).fract(), 0.25 + 0.75 * ((i as f32 * 0.61).fract())]
                })
                .collect()
        };
        let identity = Place { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
        let reversed = Place { a: -1.0, b: 0.0, c: 0.0, d: 1.0, tx: 100.0, ty: 0.0 };
        let diagonal = Place { a: 0.75, b: -0.35, c: 0.25, d: 0.85, tx: -12.5, ty: 4.0 };
        let level = Place { a: 0.0, b: 0.0, c: 0.0, d: 1.0, tx: 5.0, ty: 0.0 };
        let stop_cases: Vec<Option<Vec<f64>>> = vec![
            None,
            Some(vec![0.5]),
            Some(vec![0.0, 1.0]),
            Some(vec![0.25, 0.75]),
            Some(vec![-2.0, -1.0]),
            Some(vec![2.0, 3.0]),
            Some(vec![0.5, 0.5, 0.5]),
            Some(vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0]),
            Some(vec![-0.25, 0.1, 0.2, 0.2, 0.45, 0.46, 0.8, 1.25]),
            Some((0..32).map(|i| i as f64 / 31.0).collect()),
            Some((0..256).map(|i| i as f64 / 255.0).collect()),
        ];
        for places in stop_cases {
            let count = places.as_ref().map_or(5, Vec::len);
            let colors = palette(count);
            for (start, end, place) in [
                ([0.0, 0.0], [100.0, 0.0], identity),
                ([100.0, 0.0], [0.0, 0.0], identity),
                ([20.0, 0.0], [28.0, 0.0], identity),
                ([0.0, 0.0], [200.0, 0.0], reversed),
                ([0.0, 0.0], [40.0, 30.0], diagonal),
                ([0.0, 0.0], [10.0, 0.0], level),
            ] {
                let ramp = Ramp::new(&colors, places.as_deref(), start, end, place).unwrap();
                for first in [0usize, 1, 7, 16, 20, 48, 84, 100, 150] {
                    let got = ramp.colors(first, 3);
                    let want = ref_colors(&ramp, first, 3);
                    for (i, (a, b)) in got.iter().zip(want).enumerate() {
                        assert_eq!(a.to_bits(), b.to_bits(), "count={count} first={first} lane={}", i / 4);
                    }
                }
                for x in [0usize, 5, 25, 50, 110] {
                    let pt = ramp.place.point(x as f64 + 0.5, 3.5);
                    let p = ramp.part(pt[0], pt[1]);
                    let pos = match &ramp.stops {
                        None => p * (count - 1) as f32,
                        Some(stops) => match stops.iter().position(|&s| s > p) {
                            None => (count - 1) as f32,
                            Some(0) => 0.0,
                            Some(next) => (next - 1) as f32 + (p - stops[next - 1]) / (stops[next] - stops[next - 1]),
                        },
                    };
                    let idx = (pos as usize).min(count - 1);
                    let want = premultiplied(mix(ramp.colors[idx], ramp.colors[(idx + 1).min(count - 1)], pos - idx as f32));
                    let got = ramp.color(x, 3);
                    for (a, b) in got.iter().zip(want) {
                        assert_eq!(a.to_bits(), b.to_bits());
                    }
                }
            }
        }
        let edge_stops = [0.0_f32, 0.25, 0.25, 0.75, 1.0];
        let last_f = (edge_stops.len() - 1) as f32;
        for &part in &[f32::NAN, f32::NEG_INFINITY, f32::INFINITY, -0.0, 0.0, 0.25, 0.75, 1.0] {
            let got = stop_position(&edge_stops, part, last_f);
            let want = match edge_stops.iter().position(|&s| s > part) {
                None => last_f,
                Some(0) => 0.0,
                Some(next) => (next - 1) as f32 + (part - edge_stops[next - 1]) / (edge_stops[next] - edge_stops[next - 1]),
            };
            assert_eq!(got.to_bits(), want.to_bits(), "part={part}");
        }
        let dup_one = Ramp::new(&palette(1), Some(&[0.5]), [0.0, 0.0], [10.0, 0.0], identity).unwrap();
        let got_one = dup_one.colors(0, 0);
        let want_one = ref_colors(&dup_one, 0, 0);
        for (a, b) in got_one.iter().zip(want_one) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
    }
}
