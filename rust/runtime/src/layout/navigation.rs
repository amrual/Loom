use super::{
    box_model::Size,
    page::{PageLayout, TextHost},
    window::{furthest, position},
};
use crate::{
    identity::InstanceId,
    model::Value,
    session::{Input, Session},
    values::{Arena, Result},
};
use loom_motion::{Curve, CurveKind, Flight, Jump, NavigationPlan, clamped};

const SETTLING_ROUNDS: usize = 3;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Order {
    pub page: u64,
    pub owner: u64,
    pub old: f64,
    pub presented: f64,
    pub target: f64,
    pub viewport: f64,
    pub limit: f64,
    pub over: f64,
    pub row_offset: f64,
    pub duration: f64,
    pub points: [f64; 4],
    pub timed: bool,
    pub animated: bool,
    pub reduced: bool,
    pub relative: bool,
    pub layer: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticket {
    pub page: u64,
    pub owner: u64,
    pub number: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct Decision {
    pub ticket: Ticket,
    pub replaced: Ticket,
    pub target: f64,
    pub move_by: f64,
    pub ignore: bool,
    pub join: bool,
    pub accepted: bool,
    pub bottom: bool,
}

#[repr(C)]
#[derive(Default, Debug)]
pub struct Frame {
    pub offset: f64,
    pub goal: f64,
    pub displacement: f64,
    pub end: f64,
    pub delay: f64,
    pub active: bool,
    pub landed: bool,
    pub apply: bool,
    pub bottom: bool,
}

struct Navigation {
    ticket: Ticket,
    order: Order,
    flight: Option<Flight>,
    last_draw: f64,
    row: Option<Box<Row>>,
}

#[derive(Default)]
pub struct Navigations {
    next: u64,
    moving: Vec<Navigation>,
    landed: Vec<(u64, bool)>,
}

pub(crate) struct Row {
    key: Value,
    storage: Arena,
    hint: std::cell::Cell<Option<(InstanceId, u32)>>,
}

impl Row {
    pub(crate) fn new(session: &Session<'_>, input: Input<'_>) -> Option<Box<Self>> {
        let mut storage = Arena::default();
        let key = input
            .value(&session.document().constants, &mut storage)
            .ok()?;
        Some(Box::new(Self {
            key,
            storage,
            hint: Default::default(),
        }))
    }

    pub(crate) fn target(
        &self,
        layout: &PageLayout,
        session: &mut Session<'_>,
        order: &Order,
        limit: f64,
    ) -> Option<f64> {
        let scroll = layout.live(InstanceId(order.owner))?;
        layout.pin_groups(scroll).find_map(|(list, origin, rows)| {
            let hint = self.hint.get().filter(|h| h.0 == list).map(|h| h.1);
            let index = session
                .held_row_index(list, self.key, &self.storage, hint)
                .ok()??;
            let top = rows.offsets.get(index as usize)?;
            self.hint.set(Some((list, index)));
            Some(clamped(origin + top - order.row_offset, limit))
        })
    }
}

impl Navigations {
    fn index(&self, owner: u64) -> std::result::Result<usize, usize> {
        self.moving.binary_search_by_key(&owner, |motion| motion.ticket.owner)
    }

    pub(crate) fn cancel(&mut self, owner: InstanceId) {
        self.end(owner.0, false);
    }

    pub(crate) fn stop_placed(&mut self, owner: InstanceId) {
        if self.flight(owner).is_some() {
            self.end(owner.0, false);
        }
    }

    fn end(&mut self, owner: u64, landed: bool) {
        if let Ok(at) = self.index(owner)
            && let motion = self.moving.remove(at)
            && motion.is_drawn()
        {
            self.landed.push((motion.ticket.number, landed));
        }
    }

    pub(crate) fn has_replies(&self) -> bool {
        !self.landed.is_empty()
    }

    pub(crate) fn take_landed(&mut self) -> Vec<(u64, bool)> {
        std::mem::take(&mut self.landed)
    }

    pub(crate) fn begin(&mut self, now: f64) {
        for motion in self.moving.iter_mut().filter(|motion| motion.is_drawn()) {
            motion
                .flight
                .iter_mut()
                .for_each(|flight| flight.begin(now));
        }
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.moving.iter().any(Navigation::is_drawn)
    }

    pub(crate) fn flight(&self, owner: InstanceId) -> Option<&Flight> {
        self.moving
            .get(self.index(owner.0).ok()?)
            .filter(|motion| motion.is_drawn())?
            .flight
            .as_ref()
    }

    pub(crate) fn step<H: TextHost>(
        layout: &mut PageLayout,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
        now: f64,
        draws: bool,
    ) -> Result<()> {
        let mut at = 0;
        while let Some(motion) = layout.navigation.moving.get(at) {
            if motion.is_drawn()
                && let Some(landed) = Navigation::step(at, layout, session, host, viewport, now, draws)?
            {
                let ticket = layout.navigation.moving.remove(at).ticket;
                layout.navigation.landed.push((ticket.number, landed));
            } else {
                at += 1;
            }
        }
        Ok(())
    }

    pub(crate) fn request(&mut self, mut order: Order, row: Option<Box<Row>>) -> Decision {
        let old = order.old;
        order.target = clamped(
            if order.relative {
                old + order.target
            } else {
                order.target
            },
            order.limit,
        );
        let target = order.target;
        let animate =
            order.animated && !order.reduced && order.duration > 0. && order.duration.is_finite();
        let mut answer = Decision {
            accepted: true,
            target,
            bottom: NavigationPlan::is_settled(target, order.limit),
            move_by: target - old,
            ..Default::default()
        };
        if !order.relative
            && NavigationPlan::ignores_overscroll(animate, order.over, old, target, order.limit)
        {
            answer.ignore = true;
            return answer;
        }
        let index = self.index(order.owner);
        if animate
            && let Ok(at) = index
            && let previous = &self.moving[at]
            && let Some(flight) = &previous.flight
            && previous.row.as_ref().map(|r| r.hint.get()) == row.as_ref().map(|r| r.hint.get())
            && (flight.to == target
                || flight.goes_to_bottom()
                    && answer.bottom
                    && NavigationPlan::is_settled(flight.to, order.limit))
            && (if order.layer { flight.to } else { flight.shown }) == old
        {
            answer.join = true;
            answer.ticket = previous.ticket;
            return answer;
        }
        if let Ok(at) = index {
            answer.replaced = self.moving.remove(at).ticket;
        }
        if animate && !NavigationPlan::is_settled(old, target) {
            self.next = self.next.wrapping_add(1).max(1);
            let ticket = Ticket {
                page: order.page,
                owner: order.owner,
                number: self.next,
            };
            answer.ticket = ticket;
            self.moving.insert(
                index.unwrap_or_else(|at| at),
                Navigation {
                    ticket,
                    order,
                    flight: None,
                    last_draw: 0.,
                    row,
                },
            );
        }
        answer
    }

    pub(crate) fn place(
        layout: &mut PageLayout,
        ticket: Ticket,
        session: &mut Session<'_>,
        before: f64,
        placed: f64,
        limit: f64,
        scale: f64,
        now: f64,
    ) -> Frame {
        let Ok(at) = layout.navigation.index(ticket.owner) else { return Frame::default() };
        let motion = &layout.navigation.moving[at];
        if motion.ticket != ticket { return Frame::default() }
        let aim = if let Some(row) = &motion.row {
            let Some(target) = row.target(layout, session, &motion.order, limit) else {
                layout.navigation.end(ticket.owner, false);
                return Frame::default();
            };
            Some(target)
        } else {
            None
        };
        let mut frame = layout.navigation.moving[at].place(before, placed, limit, scale, now, aim);
        frame.bottom = NavigationPlan::is_settled(frame.offset, limit);
        if !frame.active { layout.navigation.end(ticket.owner, false); }
        frame
    }

    pub(crate) fn advance(
        layout: &mut PageLayout,
        ticket: Ticket,
        session: &mut Session<'_>,
        current: f64,
        limit: f64,
    ) -> Frame {
        let Ok(at) = layout.navigation.index(ticket.owner) else { return Frame::default() };
        let motion = &layout.navigation.moving[at];
        if motion.ticket != ticket { return Frame::default() }
        let target = motion.flight.as_ref().and_then(|_| match &motion.row {
            Some(row) => row.target(layout, session, &motion.order, limit),
            None => Some(motion.order.target),
        });
        layout.navigation.end(ticket.owner, false);
        Frame {
            landed: target.is_some_and(|target| NavigationPlan::is_settled(current, target)),
            ..Default::default()
        }
    }
}

impl Order {
    pub fn displacement(self, replacing: bool, placed: f64, scale: f64) -> (f64, bool) {
        let plan = NavigationPlan::new(Jump {
            old: self.old,
            presented: self.presented,
            target: self.target,
            viewport: self.viewport,
            furthest: self.limit,
            replacing,
            content: -self.old,
            duration: self.duration,
            now: 0.,
        });
        let far = plan.is_far_after_settling(self.presented, placed, self.viewport);
        let shift = NavigationPlan::displacement(plan.start(far), -self.target, scale);
        (shift, plan.to_bottom)
    }
}

impl Navigation {
    fn is_drawn(&self) -> bool {
        !self.order.layer && self.flight.is_some()
    }

    fn follow<'a>(
        at: usize,
        layout: &'a mut PageLayout,
        session: &mut Session<'_>,
        now: f64,
    ) -> Option<(u32, f64, &'a mut Flight)> {
        let motion = layout.navigation.moving.get(at)?;
        let scroll = layout.live(InstanceId(motion.ticket.owner))?;
        let tree = &layout.layout.tree;
        let limit = furthest(tree, scroll);
        let aim = match &motion.row {
            Some(row) => Some(row.target(layout, session, &motion.order, limit)?),
            None => None,
        };
        let current = position(tree, scroll);
        let flight = layout.navigation.moving.get_mut(at)?.flight.as_mut()?;
        flight.follow(current, limit, aim, now);
        Some((scroll, limit, flight))
    }

    fn step<H: TextHost>(
        at: usize,
        layout: &mut PageLayout,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
        now: f64,
        draws: bool,
    ) -> Result<Option<bool>> {
        let Some(motion) = layout.navigation.moving.get_mut(at) else { return Ok(None) };
        let now = now.max(motion.last_draw);
        if draws {
            motion.last_draw = now;
        }
        let mut ends = false;
        for _ in 0..=SETTLING_ROUNDS {
            let Some((scroll, limit, flight)) = Self::follow(at, layout, session, now) else {
                return Ok(Some(false));
            };
            ends = now >= flight.end();
            let next = clamped(flight.place(now), limit);
            if !draws && !ends || next == flight.shown {
                break;
            }
            let distance = next - flight.shown;
            layout.scroll_by(scroll, distance);
            if let Some(flight) = layout.navigation.moving.get_mut(at).and_then(|m| m.flight.as_mut()) {
                flight.shown = position(&layout.layout.tree, scroll);
            }
            session.show(layout, host, viewport)?;
            if !ends {
                Self::follow(at, layout, session, now);
                break;
            }
        }
        let Some(motion) = layout.navigation.moving.get(at) else { return Ok(None) };
        let to_end = motion.row.is_some() || motion.flight.as_ref().is_some_and(Flight::goes_to_bottom);
        Ok(motion.flight.as_ref().filter(|_| ends).map(|flight| {
            let target = if to_end { flight.to } else { motion.order.target };
            NavigationPlan::is_settled(flight.shown, target)
        }))
    }

    fn place(
        &mut self,
        before: f64,
        placed: f64,
        limit: f64,
        scale: f64,
        now: f64,
        aim: Option<f64>,
    ) -> Frame {
        if !placed.is_finite() {
            return Frame::default();
        }
        if let Some(flight) = &mut self.flight {
            if before != flight.shown {
                return Frame::default();
            }
            flight.start_by(now);
            flight.follow(placed, limit, aim, now);
            return Self::frame(flight, now);
        }
        let order = self.order;
        let placed = aim.unwrap_or(placed);
        let (shift, bottom) = order.displacement(order.presented != order.old, placed, scale);
        let from = placed - shift;
        let curve = if order.timed {
            Curve::new(CurveKind::Bezier(order.points), order.duration, 0.)
        } else {
            NavigationPlan::spring(order.duration)
        };
        let flight = self.flight.insert(Flight::new(
            from,
            placed,
            clamped(from, limit),
            bottom,
            curve,
            now,
        ));
        Frame {
            displacement: shift,
            apply: !order.layer,
            ..Self::frame(flight, now)
        }
    }

    fn frame(flight: &Flight, now: f64) -> Frame {
        Frame {
            offset: flight.shown,
            goal: flight.to,
            end: flight.end(),
            delay: (flight.end() - now).max(0.) + 0.05,
            active: true,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_motion::{Preset, REVEAL_DURATION, slide_curve};

    fn linear(from: f64, to: f64, bottom: bool) -> Flight {
        Flight::new(
            from,
            to,
            from,
            bottom,
            Curve::new(CurveKind::Preset(Preset::Linear), 2., 0.),
            8.,
        )
    }

    #[test]
    fn a_flight_goes_on_to_its_target_in_the_time_left() {
        let start = linear(60., 150., false);
        assert_eq!(start.place(9.), 105.);
        for (limit, offset, target) in [
            (400., 60., 150.),
            (400., 95., 185.),
            (400., 395., 400.),
            (150., 60., 150.),
            (30., 60., 30.),
            (30., 10., 30.),
            (30., -200., 0.),
        ] {
            let mut flight = start.clone();
            flight.follow(offset, limit, None, 9.);
            assert_eq!(
                [flight.to, flight.shown, flight.place(10.)],
                [target, offset, target]
            );
            let expected = if target == offset + 90. {
                target - 45.
            } else {
                offset
            };
            assert!((flight.place(9.) - expected).abs() < 1e-9);
            let mut late = start.clone();
            late.follow(offset, limit, None, 11.);
            assert_eq!(late.place(11.), target);
        }
    }

    #[test]
    fn a_flight_that_arrived_stays() {
        for (offset, stays) in [
            (150., true),
            (150.009, true),
            (149.991, true),
            (150.02, false),
            (149., false),
        ] {
            let mut flight = linear(offset, 200., true);
            flight.follow(offset, 150., None, 9.);
            assert!((flight.place(9.) - if stays { 150. } else { offset }).abs() < 1e-9);
        }
    }

    #[test]
    fn a_flight_to_the_bottom_follows_the_content() {
        let mut flight = linear(60., 200., true);
        flight.follow(90., 320., None, 9.);
        assert_eq!(
            [flight.to, flight.place(9.), flight.place(10.)],
            [320., 90., 320.]
        );
        assert_eq!(flight.end(), 10.);
        flight.follow(90., 320., Some(40.), 9.);
        assert_eq!(flight.to, 40.);
        flight.follow(0., 0., None, 9.);
        assert_eq!(flight.to, 0.);
    }

    #[test]
    fn a_scroll_settles_within_its_duration() {
        let curve = NavigationPlan::spring(REVEAL_DURATION);
        for (elapsed, progress) in [
            (0., 0.),
            (0.05, 0.3797),
            (0.1, 0.7397),
            (0.2, 0.9679),
            (0.3, 0.9967),
            (0.35, 1.),
        ] {
            assert!((curve.progress(elapsed) - progress).abs() <= 0.0001);
        }
        for duration in [0.05, 0.35, 2.] {
            assert!(
                (NavigationPlan::spring(duration).progress(duration * 0.9999) - 0.999).abs()
                    <= 0.0001
            );
        }
        assert_eq!(
            NavigationPlan::spring(0.01).kind,
            NavigationPlan::spring(0.05).kind
        );
    }

    #[test]
    fn a_strip_flight_steps_or_lands_immediately_with_reduced_motion() {
        let flight = Flight::new(0., 200., 0., false, slide_curve(REVEAL_DURATION), 0.);
        assert!(flight.end() > 0.1 && clamped(flight.place(0.1), 300.) > 0.);
        let mut page = Navigations::default();
        let instant = page.request(
            Order {
                animated: true,
                reduced: true,
                duration: REVEAL_DURATION,
                target: 200.,
                limit: 300.,
                ..Default::default()
            },
            None,
        );
        assert!(instant.accepted && instant.ticket.number == 0 && instant.target == 200.);
    }
}
