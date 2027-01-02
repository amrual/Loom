use crate::geometry::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Geometry,
    Index,
}

#[derive(Clone, Copy)]
struct Extent {
    low: f64,
    high: f64,
}

const MIN_UNSCALED: f64 = 1e-130;
const MAX_UNSCALED: f64 = 1e150;

impl Extent {
    fn include(&mut self, x: f64) {
        if x < self.low {
            self.low = x;
        }
        if x >= self.high {
            self.high = x;
        }
    }

    fn quad(&mut self, p: f64, q: f64, r: f64) {
        let scale = p.abs().max(q.abs()).max(r.abs());
        if scale == 0. {
            return;
        }
        let factor = if !(MIN_UNSCALED..=MAX_UNSCALED).contains(&scale) { scale } else { 1. };
        let (p, q, r) = if factor == 1. { (p, q, r) } else { (p / factor, q / factor, r / factor) };
        let a = p - 2. * q + r;
        if a == 0. {
            return;
        }
        let t = (p - q) / a;
        if t > 0. && t < 1. {
            self.include((p + t * (2. * (q - p) + t * a)) * factor);
        }
    }

    fn cubic(&mut self, p: f64, q: f64, r: f64, s: f64) {
        let scale = p.abs().max(q.abs()).max(r.abs()).max(s.abs());
        if scale == 0. {
            return;
        }
        let factor = if !(MIN_UNSCALED..=MAX_UNSCALED).contains(&scale) { scale } else { 1. };
        let (p, q, r, s) =
            if factor == 1. { (p, q, r, s) } else { (p / factor, q / factor, r / factor, s / factor) };
        let a = s - p + 3. * (q - r);
        let b = p - 2. * q + r;
        let c = q - p;
        let mut consider = |t: f64| {
            if t > 0. && t < 1. {
                self.include((p + t * (3. * c + t * (3. * b + t * a))) * factor);
            }
        };
        if a == 0. {
            if b != 0. {
                consider(-c / (2. * b));
            }
            return;
        }
        let d = b * b - a * c;
        if d < 0. {
            return;
        }
        let k = if b < 0. { -b + d.sqrt() } else { -b - d.sqrt() };
        if k != 0. {
            consider(k / a);
            consider(c / k);
        }
    }
}

pub fn path_bounds(
    verbs: &[u8],
    mut coordinates: impl ExactSizeIterator<Item = [f64; 2]>,
    moves: bool,
) -> Result<Option<Rect>, Error> {
    let mut bounds = [Extent { low: f64::INFINITY, high: f64::NEG_INFINITY }; 2];
    let mut last = [0.; 2];
    let mut start = last;
    for &verb in verbs {
        let mut point = || {
            let [x, y] = coordinates.next().ok_or(Error::Index)?;
            if x.is_finite() && y.is_finite() { Ok([x, y]) } else { Err(Error::Geometry) }
        };
        let end = match verb {
            0 => {
                start = point()?;
                last = start;
                if moves {
                    for i in 0..2 {
                        bounds[i].include(start[i]);
                    }
                }
                continue;
            }
            1 => point()?,
            2 => {
                let control = point()?;
                let end = point()?;
                for i in 0..2 {
                    bounds[i].quad(last[i], control[i], end[i]);
                }
                end
            }
            3 => {
                let first = point()?;
                let second = point()?;
                let end = point()?;
                for i in 0..2 {
                    bounds[i].cubic(last[i], first[i], second[i], end[i]);
                }
                end
            }
            4 => {
                last = start;
                continue;
            }
            _ => return Err(Error::Geometry),
        };
        for i in 0..2 {
            bounds[i].include(last[i]);
            bounds[i].include(end[i]);
        }
        last = end;
    }
    if coordinates.len() != 0 {
        return Err(Error::Index);
    }
    let [x, y] = bounds;
    Ok((x.low <= x.high).then_some(Rect { x: x.low, y: y.low, width: x.high - x.low, height: y.high - y.low }))
}
