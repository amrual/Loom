use crate::Rect;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RowTrack {
    pub previous: Rect,
    pub target: Rect,
    pub start: Rect,
    pub clip_from: Rect,
    pub clip_to: Rect,
    pub offset: f64,
    pub tolerance: f64,
    pub down: f64,
    pub held: f64,
    pub follow: f64,
    pub distance: f64,
    pub entry: isize,
    pub slides: bool,
    pub resizes: bool,
    pub hosted: bool,
    pub fade_in: bool,
    pub fade_out: bool,
    pub was_clipping: bool,
    pub clips: bool,
    pub inner: bool,
    pub viewport: bool,
    pub visible: bool,
    pub moves: bool,
    pub fades: bool,
    pub holds_parts: bool,
    pub unclip: bool,
    pub reshapes: bool,
    pub allows_clip: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RowPart {
    pub before: Rect,
    pub after: Rect,
    pub opacity: f64,
    pub inner_start: f64,
    pub inner_end: f64,
    pub dx: f64,
    pub dy: f64,
    pub native: bool,
    pub grows: bool,
    pub host_view: bool,
    pub path: u8,
    pub resize: bool,
    pub cancel_position: bool,
    pub fade: u8,
}

const STAYS: isize = 1;
const ENTERS: isize = 2;
const FADES: isize = 4;

fn clip(row: Rect, height: f64, down: f64) -> Rect {
    let y = if down > 0. { row.min_y() } else { row.max_y() - height };
    Rect::new(row.min_x() - row.width(), y, row.width() * 3., height)
}

impl RowTrack {
    pub fn plan(&mut self, entries: &[isize; 128], clipping: &[u8; 32], parts: &mut [RowPart]) {
        let captured = !self.previous.size.width.is_nan();
        let offset = !self.offset.is_nan();
        self.entry = entries[self.slides as usize | (self.resizes as usize) << 1
            | (captured as usize) << 2 | (offset as usize) << 3 | (self.hosted as usize) << 4
            | (self.fade_in as usize) << 5 | ((self.fade_in && self.fade_out) as usize) << 6];
        self.allows_clip = clipping[3 | (self.hosted as usize) << 2 | (self.was_clipping as usize) << 3
            | (self.clips as usize) << 4] != 0;
        let row = self.target;
        let target = row.moved(0., self.held);
        let entering = self.entry & ENTERS != 0;
        let stays = self.entry & STAYS != 0;
        self.moves = if stays { captured } else { entering && offset };
        self.start = if !self.moves { target } else if stays { self.previous } else { target.moved(0., self.offset * self.down) };
        let grows = captured && (self.previous.height() - target.height()).abs() > self.tolerance;
        self.reshapes = grows || captured && (self.previous.width() - target.width()).abs() > self.tolerance;
        self.holds_parts = self.moves && self.reshapes && !entering && self.inner;
        self.clips = self.resizes && grows && self.allows_clip;
        self.unclip = self.resizes && self.was_clipping && !self.clips;
        if self.clips {
            self.clip_from = clip(row, self.previous.height(), self.down);
            self.clip_to = clip(row, row.height(), self.down);
        }
        let distance = self.start.min_y() - target.min_y();
        self.fades = self.entry & FADES != 0;
        self.distance = distance;
        let moves_parts = self.moves && (self.start != target || self.visible);
        let known = |p: &RowPart| !p.before.size.width.is_nan() && !p.after.size.width.is_nan();
        let last = if moves_parts && self.viewport {
            parts.iter().filter(|p| !p.native && known(p)).reduce(|a, b| {
                if a.after.max_y() < b.after.max_y() { b } else { a }
            }).map(|p| (p.after.min_y(), p.before.min_y() - p.after.min_y() - self.held))
        } else { None };
        for part in parts {
            part.fade = if !self.fades || part.opacity <= 0. { 0 } else if part.opacity < 1. { 1 } else { 2 };
            if !self.moves { continue }
            let old = part.before;
            let settled = part.after.moved(0., self.held);
            let matched = known(part);
            if self.viewport && !part.native && (!matched || (old.min_y() - settled.min_y() - distance).abs() < 0.01) {
                self.follow = distance;
            }
            let shift = last.filter(|&(top, _)| part.after.min_y() >= top).map_or(distance, |(_, by)| by);
            part.inner_end = settled.min_y() - part.dy;
            part.inner_start = if matched { old.min_y() } else { settled.min_y() + shift };
            if part.native && stays && !entering && matched {
                part.path = 3;
                part.after = settled;
                part.dx = old.min_x() - settled.min_x();
                part.dy = old.min_y() - settled.min_y();
            } else if !part.native && moves_parts && matched {
                part.path = 2;
                part.cancel_position = self.resizes;
                let grows = self.resizes && part.grows;
                part.before = Rect::new(if self.resizes { old.mid_x() } else { settled.mid_x() },
                    if grows { old.mid_y() } else { old.min_y() }, 0., 0.);
                part.after = Rect::new(settled.mid_x(), if grows { settled.mid_y() } else { settled.min_y() }, 0., 0.);
                part.dx = part.before.min_x() - part.after.min_x();
                part.dy = part.before.min_y() - part.after.min_y() - distance;
            } else {
                part.dy = shift;
                part.path = if entering { 4 } else { 1 };
                part.before = Rect::new(0., shift, 0., self.start.height());
                part.resize = self.resizes && !entering && !part.native && part.host_view
                    && (self.start.height() - target.height()).abs() > 0.25;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(y: f64, height: f64) -> Rect {
        Rect::new(0., y, 50., height)
    }

    fn missing() -> Rect {
        Rect::new(0., 0., f64::NAN, 0.)
    }

    #[test]
    fn a_held_row_shifts_its_target_and_only_holds_inner_parts_during_a_reshape() {
        let target = Rect::new(5., 10., 20., 30.);
        for held in [0., 12.] {
            let mut row = RowTrack { target, held, ..Default::default() };
            row.plan(&[0; 128], &[0; 32], &mut []);
            assert_eq!(row.start, Rect::new(5., 10. + held, 20., 30.));
        }
        for (height, entry, inner, holds) in [(20., STAYS, true, true), (20., STAYS | ENTERS, true, false),
            (30., STAYS, true, false), (20., STAYS, false, false)] {
            let mut row = RowTrack { previous: Rect::new(5., 10., 20., height), target, inner, ..Default::default() };
            row.plan(&[entry; 128], &[0; 32], &mut []);
            assert_eq!(row.holds_parts, holds);
        }
    }

    #[test]
    fn a_row_starts_from_its_old_frame_or_its_offset() {
        let old = frame(10., 20.);
        let start = |entry, previous, offset, down| {
            let mut row = RowTrack { previous, target: frame(100., 20.), down, offset, ..Default::default() };
            row.plan(&[entry; 128], &[0; 32], &mut []);
            row.moves.then_some(row.start)
        };
        assert_eq!(start(STAYS | ENTERS, old, 30., 1.), Some(old));
        assert_eq!(start(STAYS | ENTERS, missing(), 30., 1.), None);
        assert_eq!(start(ENTERS, old, 30., 1.), Some(frame(130., 20.)));
        assert_eq!(start(ENTERS, old, 30., -1.), Some(frame(70., 20.)));
        assert_eq!(start(ENTERS, old, f64::NAN, 1.), None);
        assert_eq!(start(FADES, old, 30., 1.), None);
    }

    #[test]
    fn a_drawn_part_slides_by_its_middle_where_sizes_change() {
        let before = Rect::new(10., 100., 40., 20.);
        let after = Rect::new(50., 160., 60., 80.);
        for (resizes, grows, x, y, end) in [(false, false, 80., 100., 160.), (true, false, 30., 100., 160.), (true, true, 30., 110., 200.)] {
            let mut row = RowTrack { previous: before, target: after, resizes, ..Default::default() };
            let mut part = RowPart { before, after, grows, ..Default::default() };
            row.plan(&[STAYS; 128], &[0; 32], std::slice::from_mut(&mut part));
            assert_eq!(part.path, 2);
            assert_eq!(part.before, Rect::new(x, y, 0., 0.));
            assert_eq!(part.after, Rect::new(80., end, 0., 0.));
            assert_eq!(part.cancel_position, resizes);
        }
    }

    #[test]
    fn a_clip_covers_the_row_from_its_top_edge() {
        let target = Rect::new(10., 100., 50., 40.);
        for (height, down, y) in [(60., 1., 100.), (60., -1., 80.), (0., -1., 140.)] {
            let mut row = RowTrack { previous: frame(100., height), target, down, resizes: true, ..Default::default() };
            row.plan(&[STAYS; 128], &[1; 32], &mut []);
            assert!(row.clips);
            assert_eq!(row.clip_from, Rect::new(-40., y, 150., height));
            assert_eq!(row.clip_to, Rect::new(-40., 100., 150., 40.));
        }
    }

    #[test]
    fn a_native_starts_where_it_was_unless_its_row_enters() {
        let place = Rect::new(4., 60., 8., 8.);
        let native = |entry, previous, before| {
            let mut row = RowTrack { previous, ..Default::default() };
            let mut part = RowPart { before, native: true, ..Default::default() };
            row.plan(&[entry; 128], &[0; 32], std::slice::from_mut(&mut part));
            (part.path == 3).then_some(part.before)
        };
        let old = frame(50., 20.);
        for entry in [STAYS, STAYS | FADES] {
            assert_eq!(native(entry, old, place), Some(place));
            assert_eq!(native(entry, old, missing()), None);
            assert_eq!(native(entry, missing(), place), None);
        }
        for entry in [0, FADES, ENTERS, STAYS | ENTERS] {
            assert_eq!(native(entry, old, place), None);
        }
    }

    #[test]
    fn a_part_with_its_own_travel_slides_by_what_the_travel_leaves() {
        for travel in [0., -60., -23.] {
            let mut row = RowTrack { previous: frame(100., 160.), target: frame(40., 220.), visible: true, slides: true, resizes: true, ..Default::default() };
            let mut part = RowPart { before: frame(220., 20.), after: frame(220. + travel, 20.), dy: travel, ..Default::default() };
            row.plan(&[STAYS; 128], &[0; 32], std::slice::from_mut(&mut part));
            assert_eq!((part.path, part.before.min_y() - part.after.min_y()), (2, -travel));
            assert_eq!((part.inner_start, part.inner_end), (220., 220.));
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RowBatch {
    pub depth: usize,
    pub generation: u64,
    pub original: f64,
    pub raised: f64,
    pub margin: f64,
    pub restores: bool,
    pub capture: bool,
    pub finish: bool,
    pub animate: bool,
    pub clear: bool,
    pub ghost: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RowEvent {
    pub keep: f64,
    pub height: f64,
    pub token: u64,
    pub kind: u8,
    pub motion: bool,
    pub fading: bool,
    pub rescaling: bool,
    pub present: bool,
    pub fade_out: bool,
}

impl RowBatch {
    pub fn update(&mut self, event: RowEvent) {
        let RowEvent { kind, keep, height, token, motion, fading, rescaling, present, fade_out } = event;
        self.margin = f64::NAN;
        match kind {
            1 => {
                self.depth += 1;
                self.capture = self.depth == 1 && !rescaling;
            }
            2 => {
                self.generation = self.generation.wrapping_add(1);
                if keep < height {
                    if !self.restores || self.raised != keep {
                        self.original = keep;
                    }
                    self.restores = true;
                    self.raised = height;
                    self.margin = height;
                }
            }
            3 => {
                self.finish = self.depth == 1;
                self.depth = self.depth.saturating_sub(1);
                self.animate = self.finish && motion && !rescaling;
                self.clear = self.finish && fading && !rescaling;
                if self.finish && self.restores {
                    self.generation = self.generation.wrapping_add(1);
                }
            }
            4 if self.restores && token == self.generation => {
                self.restores = false;
                if self.raised == keep { self.margin = self.original; }
            }
            5 => self.ghost = self.animate && fade_out && !present,
            _ => {}
        }
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    impl RowBatch {
        fn raise(&mut self, keep: f64, height: f64) -> Option<f64> {
            self.update(RowEvent { kind: 1, ..Default::default() });
            self.update(RowEvent { kind: 2, keep, height, ..Default::default() });
            self.margin.is_finite().then_some(self.margin)
        }

        fn schedule(&mut self) -> Option<u64> {
            self.update(RowEvent { kind: 3, ..Default::default() });
            self.restores.then_some(self.generation)
        }

        fn restore(&mut self, token: u64, keep: f64) -> Option<f64> {
            self.update(RowEvent { kind: 4, token, keep, ..Default::default() });
            self.margin.is_finite().then_some(self.margin)
        }
    }

    #[test]
    fn the_keep_margin_is_raised_once_and_restored_by_the_last_motion() {
        let mut batch = RowBatch::default();
        assert_eq!(batch.raise(200., 200.), None);
        assert_eq!(batch.schedule(), None);
        assert_eq!(batch.raise(50., 200.), Some(200.));
        let first = batch.schedule().unwrap();
        assert_eq!(batch.raise(200., 300.), Some(300.));
        let second = batch.schedule().unwrap();
        assert_eq!(batch.restore(first, 300.), None);
        assert_eq!(batch.restore(second, 300.), Some(50.));
        assert!(!batch.restores);
        assert_eq!(batch.raise(50., 200.), Some(200.));
        let token = batch.schedule().unwrap();
        assert_eq!(batch.restore(token, 80.), None);
        assert!(!batch.restores);
    }

    #[test]
    fn a_keep_margin_the_host_sets_during_a_motion_is_kept() {
        let mut batch = RowBatch::default();
        assert_eq!(batch.raise(50., 200.), Some(200.));
        batch.schedule();
        assert_eq!(batch.raise(80., 200.), Some(200.));
        let token = batch.schedule().unwrap();
        assert_eq!(batch.restore(token, 200.), Some(80.));
    }

    #[test]
    fn a_margin_raised_again_while_a_restore_waits_still_comes_down() {
        let mut batch = RowBatch::default();
        assert_eq!(batch.raise(50., 200.), Some(200.));
        let first = batch.schedule().unwrap();
        assert_eq!(batch.raise(200., 300.), Some(300.));
        assert_eq!(batch.restore(first, 300.), None);
        let last = batch.schedule().unwrap();
        assert_eq!(batch.restore(last, 300.), Some(50.));
    }

    #[test]
    fn only_the_outer_change_plays_and_a_returning_row_never_leaves_a_ghost() {
        let mut batch = RowBatch::default();
        let begin = RowEvent { kind: 1, ..Default::default() };
        let finish = RowEvent { kind: 3, motion: true, fading: true, ..Default::default() };
        batch.update(begin);
        assert!(batch.capture);
        batch.update(begin);
        assert!(!batch.capture);
        batch.update(finish);
        assert!(!batch.finish && !batch.animate && !batch.clear);
        batch.update(finish);
        assert!(batch.finish && batch.animate && batch.clear);
        for (present, fade_out, ghost) in [(true, true, false), (false, false, false), (false, true, true)] {
            batch.update(RowEvent { kind: 5, present, fade_out, ..Default::default() });
            assert_eq!(batch.ghost, ghost);
        }
    }

    #[test]
    fn motion_and_cleanup_are_suppressed_while_rescaling() {
        for (motion, fading, rescaling, run) in [(true, false, false, true), (false, true, false, true),
            (true, true, true, false), (false, false, false, false)] {
            let mut batch = RowBatch::default();
            batch.update(RowEvent { kind: 1, rescaling, ..Default::default() });
            batch.update(RowEvent { kind: 3, motion, fading, rescaling, ..Default::default() });
            assert_eq!(batch.animate || batch.clear, run);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct HostedClip {
    pub frame: Rect,
    pub bounds: Rect,
    pub local: Rect,
    pub smooth: Rect,
    pub corners: [f64; 4],
    pub radius: f64,
    pub single_radius: f64,
    pub path_y: f64,
    pub scale_y: f64,
    pub layer_radius: f64,
    pub count: usize,
    pub flips_y: bool,
    pub overflows: bool,
    pub unlimited: bool,
    pub continuous: bool,
    pub adds: bool,
    pub matches: bool,
    pub rounded: bool,
    pub drawn: bool,
    pub finish: bool,
}

impl HostedClip {
    pub fn plan(&mut self) {
        if self.finish {
            self.rounded &= self.count == 1;
            self.drawn = self.count == 1 && self.matches && (self.layer_radius - self.single_radius).abs() < 0.5;
            return;
        }
        let r = self.bounds;
        let f = self.frame;
        let [a, b, c, d] = self.corners;
        let uniform = a == b && a == c && a == d;
        let maximum = a.max(b).max(c).max(d);
        let radius = if self.unlimited { maximum } else { maximum.min(r.width().min(r.height()) / 2.) };
        self.radius = radius;
        self.scale_y = if self.flips_y { -1. } else { 1. };
        self.path_y = if self.flips_y { f.max_y() - r.min_y() } else { r.min_y() - f.min_y() };
        self.local = r.moved(-f.min_x(), -f.min_y());
        if self.flips_y {
            self.local.origin.y = f.height() - self.local.max_y();
            self.corners = [c, d, a, b];
        }
        let covers = |dx, dy| {
            r.min_x() + dx <= f.min_x() && r.max_x() - dx >= f.max_x()
                && r.min_y() + dy <= f.min_y() && r.max_y() - dy >= f.max_y()
        };
        self.adds = self.overflows || !(covers(radius, 0.) || covers(0., radius));
        if !self.adds {
            return;
        }
        self.single_radius = radius;
        self.smooth = self.local;
        self.rounded = self.overflows && uniform && radius > 0. && self.continuous;
        self.matches = !self.overflows && uniform && self.local.min_x().abs() < 0.5
            && self.local.min_y().abs() < 0.5 && (r.width() - f.width()).abs() < 0.5
            && (r.height() - f.height()).abs() < 0.5;
    }
}

#[cfg(test)]
mod hosted_clip_tests {
    use super::*;

    const FRAME: Rect = Rect::new(100., 50., 40., 20.);

    fn clip(bounds: Rect, radius: f64, overflows: bool) -> HostedClip {
        HostedClip { frame: FRAME, bounds, corners: [radius; 4], overflows, ..HostedClip::default() }
    }

    #[test]
    fn radius_stops_at_half_the_short_side() {
        for (radius, unlimited, expected) in [(4., false, 4.), (40., false, 6.), (40., true, 40.)] {
            let mut c = clip(Rect::new(0., 0., 30., 12.), radius, false);
            c.unlimited = unlimited;
            c.plan();
            assert_eq!(c.radius, expected);
        }
    }

    #[test]
    fn inside_rounded_bounds_needs_no_clip() {
        for (dx, dy, radius, overflows, adds) in [
            (-8., 0., 8., false, false), (0., -8., 8., false, false),
            (-4., -4., 8., false, true), (1., 0., 0., false, true), (-50., -50., 0., true, true)
        ] {
            let mut c = clip(Rect::new(100. + dx, 50. + dy, 40. - 2. * dx, 20. - 2. * dy), radius, overflows);
            c.plan();
            assert_eq!(c.adds, adds);
        }
    }

    #[test]
    fn clip_and_path_use_view_coordinates() {
        let mut c = clip(Rect::new(90., 45., 30., 10.), 0., false);
        c.plan();
        assert_eq!(c.local, Rect::new(-10., -5., 30., 10.));
        assert_eq!((c.path_y, c.scale_y), (-5., 1.));
        c.flips_y = true;
        c.plan();
        assert_eq!(c.local, Rect::new(-10., 15., 30., 10.));
        assert_eq!((c.path_y, c.scale_y), (25., -1.));
        c.corners = [1., 2., 3., 4.];
        c.plan();
        assert_eq!(c.corners, [3., 4., 1., 2.]);
    }

    #[test]
    fn layer_with_same_corners_needs_no_mask() {
        for (x, layer, uniform, overflows, extra, drawn) in [
            (0., 6., true, false, 0, true), (0.4, 6.4, true, false, 0, true),
            (0., 7., true, false, 0, false), (1., 6., true, false, 0, false),
            (0., 6., false, false, 0, false), (0., 6., true, true, 0, false), (0., 6., true, false, 1, false)
        ] {
            let mut c = clip(FRAME.moved(x, 0.), 6., overflows);
            if !uniform { c.corners[0] = 4.; }
            c.plan();
            c.count = usize::from(c.adds) + extra;
            c.layer_radius = layer;
            c.finish = true;
            c.plan();
            assert_eq!(c.drawn, drawn);
        }
        let mut empty = HostedClip { finish: true, ..HostedClip::default() };
        empty.plan();
        assert!(!empty.drawn);
    }

    #[test]
    fn only_a_single_smooth_overflow_clip_is_continuous() {
        for (overflows, radius, uniform, continuous, before, after, expected) in [
            (true, 6., true, true, 0, 0, true), (false, 6., true, true, 0, 0, false),
            (true, 0., true, true, 0, 0, false), (true, 6., false, true, 0, 0, false),
            (true, 6., true, false, 0, 0, false), (true, 6., true, true, 1, 0, false),
            (true, 6., true, true, 0, 1, false),
        ] {
            let mut c = clip(FRAME, radius, overflows);
            c.continuous = continuous;
            if !uniform { c.corners[0] = 4.; }
            c.count = before;
            c.plan();
            c.count += usize::from(c.adds) + after;
            c.finish = true;
            c.plan();
            assert_eq!(c.rounded, expected);
            if c.rounded {
                assert_eq!(c.smooth, Rect::new(0., 0., 40., 20.));
                assert_eq!(c.single_radius, 6.);
            }
        }
    }
}
