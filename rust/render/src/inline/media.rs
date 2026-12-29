use loom_motion::{Point, Rect, modal::intersection};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub frame: Rect,
    pub bounds: Rect,
    pub concealed: bool,
}

fn union(a: Rect, b: Rect) -> Rect {
    if a.is_null() {
        return b;
    }
    if b.is_null() {
        return a;
    }
    let x = a.min_x().min(b.min_x());
    let y = a.min_y().min(b.min_y());
    Rect::new(x, y, a.max_x().max(b.max_x()) - x, a.max_y().max(b.max_y()) - y)
}

pub fn place(
    rect: Rect,
    origin: Point,
    bounds: Option<Rect>,
    spoiler: bool,
    revealed: bool,
) -> Placement {
    let frame = rect.moved(origin.x, origin.y);
    Placement {
        frame,
        bounds: bounds.map_or(frame, |previous| union(previous, frame)),
        concealed: spoiler && !revealed,
    }
}

pub fn intersects(frame: Rect, visible: Rect) -> bool {
    intersection(frame, visible).is_some()
}

pub fn concealed(frame: Rect, spoiler: Rect) -> bool {
    intersects(Rect::new(frame.mid_x(), frame.mid_y(), 1., 1.), spoiler)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    pub all: bool,
    pub partial: bool,
}

pub fn visibility(bounds: Rect, visible: Rect) -> Visibility {
    let padded = bounds.inset(-0.01, -0.01);
    let all = !padded.is_null()
        && !visible.is_null()
        && padded.min_x() >= visible.min_x()
        && padded.min_y() >= visible.min_y()
        && padded.max_x() <= visible.max_x()
        && padded.max_y() <= visible.max_y();
    Visibility {
        all,
        partial: !all && intersects(padded, visible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_tracks_the_union_and_the_spoiler_state_without_rounding() {
        let start = Point { x: 1.25, y: -3.5 };
        for scale in [1., 1.5, 2.] {
            let item = Rect::new(4. / scale, 8. / scale, 12. / scale, 16. / scale);
            let first = place(item, start, None, true, false);
            let frame = Rect::new(
                1.25 + 4. / scale, -3.5 + 8. / scale, 12. / scale, 16. / scale,
            );
            assert_eq!(first.frame, frame);
            assert_eq!(first.bounds, frame);
            assert!(first.concealed);
            let next = place(
                Rect::new(-8., -16., 4., 4.), start, Some(first.bounds), false, false,
            );
            assert_eq!(next.frame, Rect::new(-6.75, -19.5, 4., 4.));
            assert_eq!(
                next.bounds,
                Rect::new(-6.75, -19.5, frame.max_x() + 6.75, frame.max_y() + 19.5)
            );
            let revealed = place(item, start, None, true, true);
            assert!(!revealed.concealed && !next.concealed);
            assert_eq!(revealed.bounds, frame);
        }
    }

    #[test]
    fn a_null_item_does_not_expand_the_playback_bounds() {
        let origin = Point::default();
        let frame = Rect::new(20., -18., 36., 24.);
        let first = place(Rect::NULL, origin, None, false, false);
        assert!(first.bounds.is_null());
        let next = place(frame, origin, Some(first.bounds), false, true);
        assert_eq!(next.bounds, frame);
        assert_eq!(place(Rect::NULL, origin, Some(frame), false, false).bounds, frame);
        assert_eq!(visibility(Rect::NULL, frame), Visibility::default());
        assert_eq!(visibility(frame, Rect::NULL), Visibility::default());
    }

    #[test]
    fn spoilers_cover_a_one_point_square_at_the_center() {
        let frame = Rect::new(10., 0., 20., 20.);
        for scale in [1., 1.5, 2.] {
            let step = 1. / scale;
            assert!(concealed(frame, Rect::new(20.75, 10.75, step, step)));
            assert!(!concealed(frame, Rect::new(20., 11. + step, step, step)));
            assert!(!concealed(frame, Rect::new(0., 0., 20. - step, 20.)));
            assert!(concealed(frame, Rect::new(15., 0., 20., 20.)));
        }
        assert!(!concealed(frame, Rect::NULL));
    }

    #[test]
    fn visibility_uses_the_transformed_group_and_checks_individual_frames_at_the_edge() {
        let left = Rect::new(4., 2., 12., 12.);
        let right = Rect::new(54., 2., 12., 12.);
        let group = union(left, right);
        let all = Visibility { all: true, partial: false };
        let partial = Visibility { all: false, partial: true };
        for scale in [1., 1.5, 2.] {
            let delta = 1. / scale;
            let bounds = group.moved(delta, 100.);
            let clip = Rect::new(0., 100., 30., 50.);
            assert_eq!(visibility(bounds, Rect::new(0., 0., 100., 50.)), Visibility::default());
            assert_eq!(visibility(bounds, Rect::new(0., 100., 100., 50.)), all);
            assert_eq!(visibility(bounds, clip), partial);
            assert!(intersects(left.moved(delta, 100.), clip));
            assert!(!intersects(right.moved(delta, 100.), clip));
            assert_eq!(visibility(bounds, bounds), partial);
            assert_eq!(visibility(bounds, bounds.inset(-0.02, -0.02)), all);
        }
    }
}
