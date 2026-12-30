use crate::{scroll::ControlRect, vectors::LoomVectorPoint};
use loom_runtime::{
    controls::step_slider::Geometry,
    layout::box_model::{Insets, Size},
};

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(C)]
pub struct Track {
    width: f64,
    height: f64,
    count: isize,
    min_x: f64,
    line_width: f64,
    per: f64,
    leading: f64,
    trailing: f64,
    top: f64,
    shift: f64,
    start: f64,
    end: f64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Edges {
    leading: f64,
    trailing: f64,
    top: f64,
    bottom: f64,
}

const NOWHERE: ControlRect = ControlRect { x: f64::INFINITY, y: f64::INFINITY, width: 0., height: 0. };

pub fn step(index: isize) -> usize {
    index.max(0) as usize
}

fn size(p: LoomVectorPoint) -> Size {
    Size { width: p.x, height: p.y }
}

impl Track {
    pub fn new(extent: LoomVectorPoint, count: isize, edges: Edges, titled: bool, markers: &[f64], scale: f64) -> Self {
        let insets = Insets { top: edges.top, leading: edges.leading, bottom: edges.bottom, trailing: edges.trailing };
        let g = Geometry::new(size(extent), step(count), insets, titled, markers, scale);
        Self {
            width: g.size.width,
            height: g.size.height,
            count: g.count as isize,
            min_x: g.min_x,
            line_width: g.line_width,
            per: g.per,
            leading: g.insets.leading,
            trailing: g.insets.trailing,
            top: g.insets.top,
            shift: g.shift,
            start: g.start,
            end: g.end,
        }
    }

    pub fn geometry(self) -> Geometry {
        Geometry {
            size: Size { width: self.width, height: self.height },
            count: step(self.count),
            min_x: self.min_x,
            line_width: self.line_width,
            per: self.per,
            insets: Insets { top: self.top, leading: self.leading, bottom: 0., trailing: self.trailing },
            shift: self.shift,
            start: self.start,
            end: self.end,
        }
    }

    #[cfg(test)]
    fn press_area(self) -> ControlRect {
        self.geometry().press_area().map_or(NOWHERE, Into::into)
    }

    pub fn step_rect(self, index: isize) -> ControlRect {
        self.geometry().step_rects().nth(step(index)).map_or(NOWHERE, Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(count: isize, markers: &[f64]) -> Track {
        let edges = Edges { leading: 16., trailing: 16., top: 8., bottom: 8. };
        Track::new(LoomVectorPoint { x: 400., y: 60. }, count, edges, false, markers, 2.)
    }

    #[test]
    fn a_track_keeps_every_number_of_its_geometry() {
        let t = track(4, &[10., 20.]);
        let g = t.geometry();
        let again = Geometry::new(
            Size { width: 400., height: 60. },
            4,
            Insets { top: 8., leading: 16., bottom: 8., trailing: 16. },
            false,
            &[10., 20.],
            2.,
        );
        assert_eq!((g.min_x, g.line_width, g.per, g.shift, g.start, g.end), (again.min_x, again.line_width, again.per, again.shift, again.start, again.end));
        assert_eq!(g.count, 4);
        for index in 0..4 {
            assert_eq!(g.square(index), again.square(index));
            assert_eq!(g.thumb(index as f64 + 0.25), again.thumb(index as f64 + 0.25));
        }
        assert_eq!(g.marker(1, Size { width: 20., height: 14. }), again.marker(1, Size { width: 20., height: 14. }));
        assert_eq!(g.caption(Size { width: 30., height: 14. }), again.caption(Size { width: 30., height: 14. }));
        assert_eq!(g.press_area(), again.press_area());
        assert!(t == track(4, &[10., 20.]));
        assert!(t != track(5, &[10., 20.]));
    }

    #[test]
    fn a_titled_track_keeps_its_shift_without_the_bottom_inset() {
        let edges = Edges { leading: 0., trailing: 0., top: 4., bottom: 10. };
        let t = Track::new(LoomVectorPoint { x: 300., y: 80. }, 3, edges, true, &[], 1.);
        assert_eq!(t.shift, 14.);
        assert_eq!(t.geometry().line().y, ((80f64 - 2.) / 2.).round() + 14.);
    }

    #[test]
    fn a_count_below_zero_is_an_empty_track() {
        let t = track(-3, &[]);
        assert_eq!(t.count, 0);
        let area = t.press_area();
        assert!(area.x.is_infinite() && area.y.is_infinite() && area.width == 0. && area.height == 0.);
        assert!(t.step_rect(0).x.is_infinite());
        assert_eq!(t.geometry().marks(), 0..0);
    }

    #[test]
    fn a_step_below_zero_reads_as_the_first_step() {
        let t = track(4, &[]);
        assert_eq!(step(-2), 0);
        let rect = t.step_rect(3);
        assert_eq!((rect.width, rect.height), (20., 20.));
        assert!(t.step_rect(4).x.is_infinite());
    }
}
