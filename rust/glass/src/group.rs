use crate::{Rect, rect_ops};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub enabled: bool,
    pub recycle: bool,
}

pub fn update(existing: Option<f64>, spacing: f64, has_factory: bool, has_host: bool) -> Update {
    let enabled = spacing >= 0. && has_factory && has_host;
    let recycle = existing.is_some_and(|old| !enabled || old != spacing);
    Update { enabled, recycle }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ancestor {
    pub candidate: bool,
    pub ascend: bool,
}

pub fn ancestor(depth: usize, spacing: f64, interactive: bool) -> Ancestor {
    const LIMIT: usize = 64;
    let blends = spacing > 0.;
    Ancestor {
        candidate: depth < LIMIT && spacing == 0.,
        ascend: depth < LIMIT - 1 && !blends && !interactive,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Neighbor {
    pub covered: bool,
    pub check_paint: bool,
    pub enter: bool,
    pub check_clip: bool,
}

pub fn neighbor(own: Rect, target: Rect, loom: bool, member: bool) -> Neighbor {
    let intersects = rect_ops::intersects(own, target);
    let overlaps = intersects && !member;
    Neighbor {
        covered: overlaps && !loom,
        check_paint: overlaps && loom,
        enter: loom && intersects,
        check_clip: loom && !intersects,
    }
}

pub const TIER_LIMIT: usize = 3;

pub fn above(tier: usize, placed: Rect, frame: Rect, spacing: f64) -> usize {
    let gap = spacing + 0.5;
    if !rect_ops::is_null(placed) && rect_ops::intersects(rect_ops::inset(placed, -gap, -gap), frame) {
        tier + 1
    } else {
        0
    }
}

pub fn retained_width(current: Rect, next: Rect, spacing: f64) -> f64 {
    if spacing > 0. && current.height == next.height && current.width > 0. && next.width > 0. {
        current.width
    } else {
        next.width
    }
}

pub fn fitting_width(width: f64, next: Rect, pane: Rect) -> f64 {
    if width != next.width && !rect_ops::is_null(pane) && (pane.x < 0. || pane.y < 0.
        || pane.x + pane.width > width.min(next.width) || pane.y + pane.height > next.height)
    {
        next.width
    } else {
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_spacing_can_join_before_an_interactive_or_depth_boundary() {
        for (depth, spacing, interactive, expected) in [
            (0, -1., false, (false, true)),
            (0, 0.25, false, (false, false)),
            (0, -0., false, (true, true)),
            (0, f64::NAN, false, (false, true)),
            (1, -1., true, (false, false)),
            (1, 0., true, (true, false)),
            (62, 0., false, (true, true)),
            (63, 0., false, (true, false)),
            (64, 0., false, (false, false)),
        ] {
            let step = ancestor(depth, spacing, interactive);
            assert_eq!((step.candidate, step.ascend), expected);
        }
    }

    #[test]
    fn coverage_skips_member_paint_but_still_checks_its_children() {
        let target = Rect::new(1.5, 0., 2., 2.);
        let near = Rect::new(0., 0., 1.75, 2.);
        let far = Rect::new(0., 0., 1.25, 2.);
        for (own, loom, member, expected) in [
            (near, false, false, (true, false, false, false)),
            (near, false, true, (false, false, false, false)),
            (near, true, false, (false, true, true, false)),
            (near, true, true, (false, false, true, false)),
            (far, false, false, (false, false, false, false)),
            (far, true, false, (false, false, false, true)),
            (rect_ops::NULL, true, true, (false, false, false, true)),
        ] {
            let step = neighbor(own, target, loom, member);
            assert_eq!((step.covered, step.check_paint, step.enter, step.check_clip), expected);
        }
    }

    #[test]
    fn a_group_is_recycled_when_its_spacing_or_its_host_goes() {
        for (old, next, factory, host, expected) in [
            (None, 0.5, true, true, (true, false)),
            (Some(0.5), 0.5, true, true, (true, false)),
            (Some(0.5), 0.75, true, true, (true, true)),
            (Some(0.), 0.5, true, true, (true, true)),
            (Some(0.5), 0., true, true, (true, true)),
            (Some(0.), -0., true, true, (true, false)),
            (Some(0.), 0.5, false, true, (false, true)),
            (Some(0.5), 0.5, true, false, (false, true)),
            (Some(0.), -1., true, true, (false, true)),
            (Some(0.5), f64::NAN, true, true, (false, true)),
        ] {
            let result = update(old, next, factory, host);
            assert_eq!((result.enabled, result.recycle), expected);
        }
    }

    #[test]
    fn only_blending_width_changes_wait_and_all_members_must_fit_both_widths() {
        let next = Rect::new(0., 0., 100., 40.);
        for (width, height, spacing, expected) in [
            (100., 40., 5., 100.), (80., 40., 5., 80.), (120., 40., 5., 120.),
            (80., 40., 0., 100.), (80., 50., 5., 100.), (0., 40., 5., 100.),
        ] {
            assert_eq!(retained_width(Rect::new(0., 0., width, height), next, spacing), expected);
        }
        assert_eq!(retained_width(next, Rect::new(0., 0., 0., 40.), 4.), 0.);
        assert_eq!(fitting_width(80., next, rect_ops::NULL), 80.);
        assert_eq!(fitting_width(80., next, Rect::new(10., 5., 70., 30.)), 80.);
        assert_eq!(fitting_width(80., next, Rect::new(10., 5., 80., 30.)), 100.);
        assert_eq!(fitting_width(120., next, Rect::new(10., 5., 100., 30.)), 100.);
    }

    #[test]
    fn tiers_require_half_a_point_beyond_spacing_and_skip_unplaced_panes() {
        let frame = Rect::new(0., 0., 20., 20.);
        for spacing in [0., 8.] {
            assert_eq!(above(0, Rect::new(20.4 + spacing, 0., 20., 20.), frame, spacing), 1);
            assert_eq!(above(1, Rect::new(20.6 + spacing, 0., 20., 20.), frame, spacing), 0);
            assert_eq!(above(1, rect_ops::NULL, frame, spacing), 0);
        }
    }
}
