use super::{
    Point,
    batch::{Change, Controls, Input, Scene, TimedInput},
    choice::ChoiceInput,
    chain::{Router, finite},
    scroll::ScrollPosition,
    stretch::{Stretch, bounce_speed, edges, held, overscroll, reaches},
    wheel::{Axis, Phase},
};
use crate::identity::InstanceId;
use loom_motion::Edges;

// The recorded answers of the unit tests come from Swift on Linux.
const LONGEST_HOLD: f64 = if cfg!(any(target_os = "linux", test)) {
    2.
} else {
    Router::TIMEOUT
};
const SMALLEST_PULL: f64 = 0.01;
const GLANCE: f64 = 0.1;

pub(super) struct Edge {
    pub instance: u32,
    glides: bool,
    point: Point,
    seen: Point,
    until: f64,
    placed: (f64, f64),
    stretch: Stretch,
    fling: Option<InstanceId>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Glide {
    pub owner: Option<InstanceId>,
    since: Option<f64>,
}

impl Edge {
    fn new(instance: u32, point: Point, s: ScrollPosition, now: f64) -> Self {
        Self {
            instance,
            glides: false,
            point,
            seen: point,
            until: now,
            placed: (s.value, 0.),
            stretch: Stretch::default(),
            fling: None,
        }
    }

    pub(super) fn is_held(&self) -> bool {
        self.stretch.settling.is_none()
    }

    pub(super) fn due(&self) -> Option<f64> {
        (self.is_held() && self.until.is_finite()).then_some(self.until)
    }

    pub(super) fn settling_bounce(&self) -> Option<(u32, loom_motion::GlidePlan)> {
        self.fling.is_none().then_some((self.instance, self.stretch.settling?))
    }

    fn is_placed(&self, s: ScrollPosition) -> bool {
        let over = overscroll(s.value, s.furthest);
        (over - self.placed.1).abs() < 0.5 && (over != 0. || s.value == self.placed.0)
    }
}

fn axis(s: ScrollPosition) -> Axis {
    if s.horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    }
}

fn stretches(s: ScrollPosition, track: Edges, delta: f64) -> bool {
    let at_edge = if delta > 0. {
        s.value <= 0.
    } else {
        s.value >= s.furthest
    };
    at_edge && reaches(track, s.value - delta)
}

fn distance(x: f64, y: f64) -> Point {
    Point {
        x: finite(x),
        y: finite(y),
    }
}

impl Scene<'_> {
    fn elastic(&self, instance: u32, bounces: bool) -> Option<(ScrollPosition, Edges)> {
        let t = self.targets.get(instance as usize)?;
        let s = t.scroll?;
        let p = t.scroll_policy;
        let mirrored = s.horizontal && t.rtl;
        let track = edges(
            s.furthest,
            s.viewport,
            bounces && p.elastic_start,
            bounces && p.elastic_end,
            mirrored,
            true,
        );
        Some((s, track))
    }
}

impl Controls {
    pub(super) fn track_fling(&mut self, scene: &mut Scene<'_>, event: &loom_motion::ScrollEvent, now: f64) {
        use loom_motion::{AxisMode, GestureVelocity, Phase};
        if event.momentum_phase != Phase::NONE {
            if self.wheel_pulled && let Some(monitor) = &mut self.trackpad {
                monitor.monitor(event);
                if matches!(event.momentum_phase, Phase::ENDED | Phase::CANCELLED)
                    && let Some(edge) = &self.edge
                    && let Some(plan) = &edge.stretch.settling
                    && monitor.momentum_end_freezes_glide(edge.placed.1.abs() * scene.scale >= 1.)
                {
                    self.step_edge(scene, plan.momentum_end_sample_time(now));
                    if self.edge.as_ref().is_some_and(|e| e.placed.1 == 0.) {
                        self.edge = None;
                    }
                }
            }
            return;
        }
        if matches!(event.phase, Phase::MAY_BEGIN | Phase::BEGAN) {
            if self.trackpad.is_some() && self.wheel_pulled {
                self.drop_edge(scene);
                self.wheel_pulled = false;
            }
            self.trackpad = Some(GestureVelocity::new(event.unaccelerated, event.timestamp, AxisMode::PerEvent));
            return;
        }
        let Some(monitor) = &mut self.trackpad else { return };
        monitor.monitor(event);
        let speed = -monitor.consume().velocity[1];
        if event.phase == Phase::ENDED && !self.reduces_motion && self.edge.is_none()
            && let Some(instance) = self.wheel_owner
            && let Some((s, track)) = scene.elastic(instance, true)
            && !s.horizontal
        {
            self.wheel_pulled = true;
            if speed != 0. {
                let mut edge = Edge::new(instance, self.scroll_point, s, now);
                edge.stretch.settle(s.value, speed, track, scene.scale, now);
                edge.fling = Some(scene.targets[instance as usize].identity);
                self.edge = Some(edge);
            }
        }
    }

    pub(super) fn follow_edge(
        &mut self,
        scene: &mut Scene<'_>,
        input: &mut TimedInput<'_>,
    ) -> bool {
        let now = input.time;
        if let Input::Wheel {
            point,
            phase: Phase::None,
            momentum: Phase::None,
            ..
        } = input.event
            && let Some(edge) = &mut self.edge
            && std::mem::replace(&mut edge.seen, point) != point
            && edge.point != point
        {
            self.release_edge(scene, now);
        }
        match input.event {
            Input::ReportSteps => self.step_edge(scene, now),
            Input::Hover { point, .. } | Input::MovePress { point, .. }
                if self.edge.as_ref().is_some_and(|edge| edge.point != point) =>
            {
                self.release_edge(scene, now);
            }
            Input::CancelScroll => {
                self.release_edge(scene, now);
            }
            Input::Wheel {
                point,
                dx,
                dy,
                phase,
                momentum: Phase::None,
                precise: true,
                ..
            } => {
                let pulls = match phase {
                    Phase::Cancelled => false,
                    Phase::Ended => dx != 0. || dy != 0.,
                    _ => true,
                };
                let taken = pulls && self.pull_edge(scene, point, distance(dx, dy), now);
                if pulls {
                    self.end_glide(taken);
                }
                if !matches!(phase, Phase::Ended | Phase::Cancelled) {
                    return taken;
                }
                // Fingers that lift from a held edge take the lift, however little the pull shows.
                if self.release_edge(scene, now)
                    && phase == Phase::Ended
                    && (dx, dy) == (0., 0.)
                    && !self.changes.contains(&Change::Consumed)
                {
                    self.changes.push(Change::Consumed);
                }
                if taken && let Input::Wheel { dx, dy, .. } = &mut input.event {
                    (*dx, *dy) = (0., 0.);
                }
            }
            Input::Wheel {
                point,
                dx,
                dy,
                momentum,
                ..
            } if momentum != Phase::None => {
                let taken = self.glide_edge(scene, point, distance(dx, dy), now);
                if taken && self.trackpad.is_some() {
                    self.changes.push(Change::Consumed);
                }
                return taken;
            }
            Input::Wheel { .. } => self.end_glide(false),
            _ => (),
        }
        false
    }

    fn end_glide(&mut self, pulled: bool) {
        self.wheel_pulled = pulled;
        if let Some(edge) = &mut self.edge {
            edge.glides = false;
        }
    }

    fn glide_edge(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) -> bool {
        if self.wheel_pulled {
            return true;
        }
        let Some(instance) = self
            .edge
            .as_ref()
            .filter(|edge| edge.glides && scene.elastic(edge.instance, !self.host_stops_bounce).is_some())
            .map(|edge| edge.instance)
        else {
            return false;
        };
        if d.x != 0. || d.y != 0. {
            self.glide_scroll(scene, instance, point, d, now);
        }
        true
    }

    pub(crate) fn glide_owner(&self) -> Option<InstanceId> {
        self.glide?.owner
    }

    pub(crate) fn running_glide(&self) -> Option<InstanceId> {
        self.edge.as_ref().and_then(|edge| edge.fling)
            .or_else(|| self.glide.filter(|glide| glide.since.is_some())?.owner)
    }

    pub(super) fn glide(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) {
        let Some((id, at)) = self.glide_owner()
            .filter(|_| d.x != 0. || d.y != 0.)
            .and_then(|id| Some((id, scene.targets.iter().position(|t| t.identity == id)?)))
        else {
            return self.stop_glide();
        };
        let instance = at as u32;
        if let Some(titles) = ChoiceInput::find(scene.choices, instance) {
            if !titles.turns(d.x) {
                return self.stop_glide();
            }
            self.scroll_titles(scene, id, d.x);
            self.changes.push(Change::Consumed);
        } else if self
            .walk
            .local_point(&scene.tree, scene.root, instance, point)
            .is_some()
        {
            self.glide_scroll(scene, instance, point, d, now);
        } else {
            self.stop_glide();
        }
    }

    pub(crate) fn holds_edge(&self, instance: u32) -> bool {
        self.edge.as_ref().is_some_and(|edge| edge.instance == instance)
    }

    pub(crate) fn passing_fling(&self, now: f64) -> Option<u32> {
        let edge = self.edge.as_ref()?;
        let plan = edge.stretch.settling.as_ref()?;
        (plan.speed(now) * GLANCE >= plan.edges().length).then_some(edge.instance)
    }

    pub(crate) fn is_settling_edge(&self, instances: &[crate::session::Instance], id: InstanceId) -> bool {
        self.edge.as_ref().is_some_and(|edge| {
            !edge.is_held()
                && instances
                    .get(edge.instance as usize)
                    .is_some_and(|entry| entry.identity == id)
        })
    }

    pub(crate) fn stop_glide(&mut self) {
        if let Some(glide) = &mut self.glide {
            *glide = Glide::default();
            if let Some(edge) = &mut self.edge {
                edge.glides = false;
            }
        }
    }

    fn glide_scroll(
        &mut self,
        scene: &mut Scene<'_>,
        instance: u32,
        point: Point,
        d: Point,
        now: f64,
    ) {
        let Some(mut s) = scene.visible_scroll(instance) else {
            return self.stop_glide();
        };
        let policy = scene.targets[instance as usize].scroll_policy;
        let turned = s.horizontal && !policy.horizontal_only && d.y != 0.;
        let delta = if s.horizontal && !turned { d.x } else { d.y };
        let before = s.value;
        let wanted = s.value - delta;
        s.settle(s.clamp(wanted));
        if self.edge.as_ref().is_some_and(|edge| edge.instance == instance) {
            self.edge = None;
        }
        self.wheel_pulled = (wanted - s.value).abs() > 1e-6;
        self.move_scroll(scene, instance, s);
        self.note_live_scroll(scene, instance, before, s, true, false, !turned && self.wheel_pulled, now);
        let last = self.glide.and_then(|glide| glide.since);
        if !self.wheel_pulled {
            if let Some(glide) = &mut self.glide {
                glide.since = Some(now);
            }
            self.changes.push(Change::Consumed);
            return;
        }
        self.stop_glide();
        if !turned
            && !self.reduces_motion
            && let Some((_, track)) = scene.elastic(instance, !self.host_stops_bounce)
            && stretches(s, track, delta)
        {
            self.drop_edge(scene);
            let mut edge = Edge::new(instance, point, s, now);
            let speed = bounce_speed(delta, now, last.unwrap_or(f64::NAN));
            edge.stretch.settle(s.value, speed, track, scene.scale, now);
            self.edge = Some(edge);
        }
    }

    fn pull_edge(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) -> bool {
        self.step_edge(scene, now);
        let Some((instance, is_held)) = self.edge.as_ref().map(|e| (e.instance, e.is_held()))
        else {
            return false;
        };
        let Some((s, _)) = scene.elastic(instance, !self.host_stops_bounce) else {
            return false;
        };
        let (along, across) = if s.horizontal { (d.x, d.y) } else { (d.y, d.x) };
        if !is_held
            && (along.abs() <= across.abs()
                || self.wheel_router.claimed(now)
                || self.hit(scene, point, |id, _| id == instance).is_none())
        {
            return false;
        }
        let id = scene.targets[instance as usize].identity;
        self.wheel_router.hold(axis(s), id, now);
        self.hold_edge(scene, along, now);
        let moved = scene.targets[instance as usize].scroll;
        if moved.is_some_and(|m| m.value != s.value && overscroll(m.value, m.furthest) == 0.) {
            self.edge = None;
        }
        true
    }

    pub(super) fn stretch_edge(
        &mut self,
        scene: &mut Scene<'_>,
        point: Point,
        delta: f64,
        along: Axis,
        owner: Option<u32>,
        now: f64,
    ) {
        if delta.abs() <= SMALLEST_PULL {
            return;
        }
        let found = owner.or_else(|| {
            self.hit(scene, point, |_, t| {
                !t.scroll_policy.pager
                    && t.scroll
                        .is_some_and(|s| s.furthest > 0. && axis(s) == along)
            })
            .or_else(|| {
                self.hit(scene, point, |_, t| {
                    let p = t.scroll_policy;
                    along == Axis::Vertical
                        && t.scroll.is_some_and(|s| !s.horizontal)
                        && (p.elastic_start || p.elastic_end)
                })
            })
            .map(|h| h.instance)
        });
        let Some((instance, (s, track))) = found.and_then(|id| Some((id, scene.elastic(id, !self.host_stops_bounce)?)))
        else {
            return;
        };
        if axis(s) != along || !stretches(s, track, delta) {
            return;
        }
        self.drop_edge(scene);
        self.edge = Some(Edge {
            glides: owner.is_some(),
            ..Edge::new(instance, point, s, now)
        });
        self.wheel_pulled = owner.is_none();
        self.hold_edge(scene, delta, now);
    }

    pub(crate) fn has_fingers_on_trackpad(&self) -> bool {
        cfg!(all(target_os = "macos", not(test))) && self.wheel_held
    }

    fn hold_edge(&mut self, scene: &mut Scene<'_>, delta: f64, now: f64) {
        let Some((edge, (s, track))) = self
            .edge
            .as_mut()
            .and_then(|e| scene.elastic(e.instance, !self.host_stops_bounce).map(|found| (e, found)))
        else {
            return;
        };
        edge.until = now
            + if self.host_rests {
                Router::TIMEOUT
            } else if cfg!(all(target_os = "macos", not(test))) && self.wheel_phased {
                f64::INFINITY
            } else {
                LONGEST_HOLD
            };
        let instance = edge.instance;
        let before = s.value;
        let offset = edge.stretch.pull(s.value, delta, track, scene.scale);
        self.place_edge(scene, s, offset);
        if let Some(moved) = scene.targets.get(instance as usize).and_then(|t| t.scroll) {
            self.note_live_scroll(scene, instance, before, moved, true, true, false, now);
        }
    }

    fn place_edge(&mut self, scene: &mut Scene<'_>, mut s: ScrollPosition, offset: f64) {
        let Some(edge) = &mut self.edge else { return };
        edge.placed = (offset, overscroll(offset, s.furthest));
        if offset != s.value {
            let instance = edge.instance;
            s.settle(offset);
            let fling = edge.fling.take();
            self.move_scroll(scene, instance, s);
            if let Some(edge) = &mut self.edge {
                edge.fling = fling;
            }
        }
    }

    pub(super) fn leave_fling(&mut self, instance: u32) {
        if let Some(edge) = self.edge.as_mut().filter(|edge| edge.instance == instance) {
            edge.fling = None;
        }
    }

    pub(crate) fn stop_fling(&mut self, scroll: InstanceId) {
        self.edge.take_if(|edge| edge.fling == Some(scroll));
    }

    /// Whether a held edge let go: the lift is then taken, even where the pull is too small to show.
    pub(super) fn release_edge(&mut self, scene: &mut Scene<'_>, now: f64) -> bool {
        // The fingers that lift tell how fast they were moving, once.
        let lifted = std::mem::take(&mut self.lift_speed);
        let Some(edge) = self.edge.as_mut().filter(|edge| edge.is_held()) else {
            return false;
        };
        if self.reduces_motion {
            self.drop_edge(scene);
        } else if let Some((s, track)) = scene.elastic(edge.instance, !self.host_stops_bounce) {
            let speed = if s.horizontal { lifted.x } else { lifted.y };
            edge.stretch.settle(s.value, speed, track, scene.scale, now);
        }
        true
    }

    fn step_edge(&mut self, scene: &mut Scene<'_>, now: f64) {
        let Some(edge) = &mut self.edge else { return };
        if edge.fling.is_some() && let Some((s, track)) = scene.elastic(edge.instance, !self.host_stops_bounce) {
            edge.stretch.carry(s.value - edge.placed.0, track);
            edge.placed = (s.value, overscroll(s.value, s.furthest));
        }
        let Some(edge) = &self.edge else { return };
        let found = scene.elastic(edge.instance, !self.host_stops_bounce)
            .filter(|(s, track)| edge.is_placed(*s) && held(*track, s.value) == s.value);
        let seen = self
            .walk
            .local_point(&scene.tree, scene.root, edge.instance, edge.point)
            .is_some();
        let Some((s, track)) = found.filter(|_| seen) else {
            return self.drop_edge(scene);
        };
        if edge.is_held() && now >= edge.until {
            self.release_edge(scene, now);
        }
        let Some(edge) = self.edge.as_mut().filter(|edge| !edge.is_held()) else {
            return;
        };
        edge.stretch.follow(track, overscroll(s.value, s.furthest));
        let Some(offset) = edge.stretch.settled_offset(now) else {
            return self.drop_edge(scene);
        };
        let rests = edge.is_held();
        self.place_edge(scene, s, offset);
        if rests {
            self.drop_edge(scene);
        }
    }

    pub(super) fn drop_edge(&mut self, scene: &mut Scene<'_>) {
        let Some(edge) = self.edge.take() else { return };
        if let Some((mut s, _)) = scene.elastic(edge.instance, !self.host_stops_bounce)
            && s.move_by(0.)
        {
            self.move_scroll(scene, edge.instance, s);
        }
    }
}

#[cfg(test)]
mod stretch_tests {
    use super::*;
    use crate::{
        binary::DecodeProfile,
        controls::page::ControlPage,
        document::decode,
        layout::{box_model::Size, page::PageLayout, tree::Kind},
        model::{Frame, Trust},
        session::Session,
    };

    fn with_scroll(
        kind: Kind,
        index: usize,
        test: impl FnOnce(&mut PageLayout, &Session<'_>, u32, u32),
    ) {
        let hex = include_str!("../../tests/fixtures/scroll-edge.txt")
            .lines()
            .next()
            .unwrap();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let session =
            Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.sync(&session).unwrap();
        let instance = session
            .instances()
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind == kind as u8)
            .nth(index)
            .unwrap()
            .0;
        let e = page.element(instance).unwrap();
        test(&mut page, &session, e, instance as u32);
    }

    #[test]
    fn the_scroll_axis_and_bounce_policy_determine_the_track() {
        for (kind, width, height, limit, length) in [
            (Kind::Scroll, 200., 350., 250., 100.),
            (Kind::HScroll, 500., 100., 300., 200.),
        ] {
            with_scroll(kind, 0, |page, session, e, instance| {
                let tree = &mut page.layout.tree;
                tree.m(e).frame = Frame {
                    width: 200.,
                    height: 100.,
                    ..Default::default()
                };
                tree.own_scroll(e).content = Size { width, height };
                let mut view = ControlPage::default();
                view.sync(session, page).unwrap();
                let scene = view.scene().unwrap();
                for bounces in [true, false] {
                    let (_, track) = scene.elastic(instance, bounces).unwrap();
                    let elastic = bounces && kind == Kind::Scroll;
                    assert_eq!(
                        track,
                        Edges {
                            furthest: limit,
                            length,
                            bounces_at_start: elastic,
                            bounces_at_end: elastic
                        }
                    );
                }
                if kind == Kind::Scroll {
                    for (offset, over) in [(-7., -7.), (0., 0.), (250., 0.), (262., 12.)] {
                        page.layout.tree.own_scroll(e).offset.y = offset;
                        view.sync(session, page).unwrap();
                        let (s, _) = view.scene().unwrap().elastic(instance, true).unwrap();
                        assert_eq!(overscroll(s.value, s.furthest), over);
                    }
                }
            });
        }
    }

    #[test]
    fn a_fling_flies_past_until_it_slows_down() {
        with_scroll(Kind::Scroll, 0, |page, session, e, instance| {
            page.layout.tree.m(e).frame = Frame { width: 200., height: 100., ..Default::default() };
            page.layout.tree.own_scroll(e).content = Size { width: 200., height: 90_000. };
            let mut view = ControlPage::default();
            view.sync(session, page).unwrap();
            let (s, track) = view.scene().unwrap().elastic(instance, true).unwrap();
            for (speed, passes) in [(6_000., true), (-6_000., true), (900., false)] {
                let mut edge = Edge::new(instance, Point::default(), s, 0.);
                edge.stretch.settle(40_000., speed, track, 1., 0.);
                let mut controls = Controls::default();
                controls.edge = Some(edge);
                assert_eq!(controls.passing_fling(0.01), passes.then_some(instance), "{speed}");
                assert_eq!(controls.passing_fling(60.), None, "{speed}");
            }
            assert_eq!(Controls::default().passing_fling(0.), None);
        });
    }

    #[test]
    fn a_settling_strip_follows_its_growing_content() {
        with_scroll(Kind::HScroll, 1, |page, session, e, instance| {
            let mut view = ControlPage::default();
            page.layout.tree.m(e).frame = Frame {
                width: 200.,
                height: 40.,
                ..Default::default()
            };
            page.layout.tree.own_scroll(e).content = Size {
                width: 500.,
                height: 40.,
            };
            for (offset, expected) in [(300., true), (100., false)] {
                page.layout.tree.own_scroll(e).offset.x = offset;
                view.sync(session, page).unwrap();
                let (s, track) = view.scene().unwrap().elastic(instance, true).unwrap();
                assert_eq!(stretches(s, track, -10.), expected);
            }
            page.layout.tree.own_scroll(e).offset.x = 320.;
            view.sync(session, page).unwrap();
            let (s, track) = view.scene().unwrap().elastic(instance, true).unwrap();
            let mut edge = Edge::new(instance, Point::default(), s, 0.);
            edge.stretch.settle(s.value, 0., track, 1., 0.);
            let mut controls = Controls::default();
            controls.edge = Some(edge);
            controls.place_edge(&mut view.scene().unwrap(), s, 320.);
            let strip = page.layout.tree.own_scroll(e);
            strip.content.width = 700.;
            strip.offset.x = 520.;
            view.sync(session, page).unwrap();
            let mut scene = view.scene().unwrap();
            controls.step_edge(&mut scene, 0.05);
            let offset = scene.targets[instance as usize].scroll.unwrap().value;
            assert!(offset > 500. && offset < 520.);
            assert!(controls.edge.is_some());
            controls.step_edge(&mut scene, 3.);
            assert_eq!(scene.targets[instance as usize].scroll.unwrap().value, 500.);
            assert!(controls.edge.is_none());
        });
    }

    #[test]
    fn a_held_edge_waits_for_its_deadline_and_settling_exposes_its_bounce() {
        with_scroll(Kind::Scroll, 0, |page, session, e, instance| {
            page.layout.tree.m(e).frame = Frame { width: 200., height: 100., ..Default::default() };
            page.layout.tree.own_scroll(e).content = Size { width: 200., height: 500. };
            let mut view = ControlPage::default();
            view.sync(session, page).unwrap();
            let mut scene = view.scene().unwrap();
            let mut controls = Controls::default();
            controls.stretch_edge(&mut scene, Point { x: 10., y: 10. }, 20., Axis::Vertical, None, 1.);
            assert!(controls.edge.is_some());
            assert!(!controls.steps_move(1.01));
            assert_eq!(controls.edge_due(), Some(1. + LONGEST_HOLD));
            assert!(controls.settling_bounce().is_none());
            assert!(controls.release_edge(&mut scene, 1.05));
            assert!(controls.steps_move(1.06));
            assert_eq!(controls.edge_due(), None);
            assert_eq!(controls.settling_bounce().map(|(at, _)| at), Some(instance));
        });
    }
}
