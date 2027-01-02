use crate::{Id, Trust};
use loom_game::{NavGrid, NavShape, Point};

#[derive(Clone, Copy)]
pub struct NavLimits {
    pub cells: usize,
    pub shapes: usize,
    pub expanded: i64,
    pub queries_per_second: f64,
    pub work_per_second: f64,
}
impl Trust {
    pub fn navigation_limits(self) -> NavLimits {
        let (cells, shapes, expanded, queries, work) = match self {
            Self::Untrusted => (65536, 512, 20000, 120., 250000.),
            Self::User => (262144, 4096, 100000, 1200., 2500000.),
            Self::App => (1048576, 16384, 400000, 12000., 25000000.),
        };
        NavLimits {
            cells,
            shapes,
            expanded,
            queries_per_second: queries,
            work_per_second: work,
        }
    }
}
pub enum GridQuery {
    Path(Point, Point),
    Reachable(Point, Point),
    NearestFree(Point),
}
#[derive(Debug, PartialEq)]
pub enum GridAnswer {
    Path(Vec<[f64; 2]>),
    Reachable(bool),
    NearestFree([f64; 2]),
}
#[derive(Default)]
pub struct NavGrids {
    grids: Vec<(Id, NavGrid)>,
    last: Option<f64>,
    queries: f64,
    work: f64,
}
impl NavGrids {
    pub(crate) fn contains(&self, id: Id) -> bool {
        self.grids.iter().any(|p| p.0 == id)
    }
    pub fn remove(&mut self, id: Id) {
        self.grids.retain(|(i, _)| *i != id)
    }
    pub fn configure(
        &mut self,
        id: Id,
        trust: Trust,
        origin: Point,
        size: Point,
        cell: f32,
        blocked: &[NavShape],
        open: &[NavShape],
    ) -> bool {
        let limits = trust.navigation_limits();
        let blocked = &blocked[..blocked.len().min(limits.shapes)];
        let open = &open[..open.len().min(limits.shapes - blocked.len())];
        if let Some((_, grid)) = self.grids.iter_mut().find(|(i, _)| *i == id) {
            if grid.origin() == origin
                && grid.size() == size
                && grid.cell() == cell
                && grid.cell_count() <= limits.cells
            {
                self.work -= grid.update(blocked, open).max(0) as f64;
                return true;
            }
        }
        self.remove(id);
        let Some(mut grid) = NavGrid::new(origin, size, cell, limits.cells, None) else {
            return false;
        };
        grid.update(blocked, open);
        self.work -= grid.work().max(0) as f64;
        if self.grids.len() >= 8 {
            self.grids.clear()
        }
        self.grids.push((id, grid));
        true
    }
    pub fn query(
        &mut self,
        id: Id,
        trust: Trust,
        now: f64,
        query: GridQuery,
        radius: f32,
    ) -> Option<GridAnswer> {
        let limits = trust.navigation_limits();
        if !self.admit(limits, now) {
            return None;
        }
        self.answer(id, limits, query, radius)
    }
    pub(crate) fn admit(&mut self, limits: NavLimits, now: f64) -> bool {
        if !now.is_finite() {
            return false;
        }
        let elapsed = self.last.map_or(1., |t| (now - t).clamp(0., 1.));
        self.last = Some(self.last.unwrap_or(now).max(now));
        self.queries =
            (self.queries + elapsed * limits.queries_per_second).min(limits.queries_per_second);
        self.work = (self.work + elapsed * limits.work_per_second).min(limits.work_per_second);
        if self.queries < 1. || self.work <= 0. {
            return false;
        }
        self.queries -= 1.;
        true
    }
    pub(crate) fn answer(
        &mut self,
        id: Id,
        limits: NavLimits,
        query: GridQuery,
        radius: f32,
    ) -> Option<GridAnswer> {
        let (_, grid) = self.grids.iter_mut().find(|(i, _)| *i == id)?;
        let cost = grid.work();
        let radius = crate::scalar(radius.into(), 0.);
        let round = |p: Point| p.map(|v| (f64::from(v) * 1000.).round() / 1000.);
        let result = match query {
            GridQuery::Path(a, b) => grid
                .path(a, b, radius, limits.expanded, limits.expanded * 2)
                .map(|p| GridAnswer::Path(p.points.into_iter().map(round).collect())),
            GridQuery::Reachable(a, b) => Some(GridAnswer::Reachable(grid.reachable(a, b, radius))),
            GridQuery::NearestFree(p) => grid
                .nearest_free(p, radius)
                .map(|v| GridAnswer::NearestFree(round(v))),
        };
        self.work -= (grid.work() - cost).max(0) as f64;
        result
    }
}

#[cfg(test)]
impl NavGrids {
    pub(crate) fn only(&self) -> &NavGrid {
        let [(_, grid)] = &self.grids[..] else {
            panic!("{} grids", self.grids.len())
        };
        grid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_their_work_come_back_with_time() {
        let limits = Trust::Untrusted.navigation_limits();
        let mut grids = NavGrids::default();
        let mut admitted = |now| (0..200).filter(|_| grids.admit(limits, now)).count();
        assert_eq!([admitted(10.), admitted(10.5)], [120, 60]);
        grids.work = -limits.work_per_second / 2.;
        assert!(!grids.admit(limits, 10.6));
        assert!(grids.admit(limits, 11.2));
    }

    #[test]
    fn non_finite_timestamps_do_not_bypass_or_poison_budget() {
        let limits = Trust::Untrusted.navigation_limits();
        let mut grids = NavGrids::default();
        for _ in 0..120 {
            assert!(grids.admit(limits, 10.));
        }
        assert!(!grids.admit(limits, 10.));
        grids.work = -limits.work_per_second / 2.;
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!grids.admit(limits, bad), "{bad}");
        }
        assert!(!grids.admit(limits, 10.));
        assert_eq!(grids.last, Some(10.));
        assert!(grids.work < 0.);
        assert!(grids.admit(limits, 11.));

        let mut fresh = NavGrids::default();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!fresh.admit(limits, bad), "{bad}");
        }
        assert_eq!(fresh.last, None);
        assert!(fresh.admit(limits, 5.));
    }
}
