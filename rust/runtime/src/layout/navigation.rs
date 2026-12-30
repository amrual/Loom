use super::page::PageLayout;
use crate::{
    identity::InstanceId,
    model::Value,
    session::{Input, Session},
    values::Arena,
};
use loom_motion::{Curve, CurveKind, Flight, Jump, NavigationPlan, clamped};
use std::collections::HashMap;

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
    row: Option<Box<Row>>,
}

#[derive(Default)]
pub(crate) struct Navigations {
    next: u64,
    moving: HashMap<u64, Navigation>,
}

pub(crate) struct Row {
    key: Value,
    storage: Arena,
    hint: Option<(InstanceId, u32)>,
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
            hint: None,
        }))
    }

    pub(crate) fn target(
        &mut self,
        layout: &PageLayout,
        session: &mut Session<'_>,
        order: &Order,
        limit: f64,
    ) -> Option<f64> {
        let scroll = layout.live(InstanceId(order.owner))?;
        layout.pin_groups(scroll).find_map(|(list, origin, rows)| {
            let hint = self.hint.filter(|h| h.0 == list).map(|h| h.1);
            let index = session
                .held_row_index(list, self.key, &self.storage, hint)
                .ok()??;
            let top = rows.offsets.get(index as usize)?;
            self.hint = Some((list, index));
            Some(clamped(origin + top - order.row_offset, limit))
        })
    }
}

impl Navigations {
    pub(crate) fn cancel(&mut self, owner: InstanceId) {
        self.moving.remove(&owner.0);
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
        if animate
            && let Some(previous) = self.moving.get(&order.owner)
            && let Some(flight) = &previous.flight
            && previous.row.as_ref().map(|r| r.hint) == row.as_ref().map(|r| r.hint)
            && flight.to == target
            && (if order.layer { flight.to } else { flight.shown }) == old
        {
            answer.join = true;
            answer.ticket = previous.ticket;
            return answer;
        }
        if let Some(previous) = self.moving.remove(&order.owner) {
            answer.replaced = previous.ticket;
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
                order.owner,
                Navigation {
                    ticket,
                    order,
                    flight: None,
                    row,
                },
            );
        }
        answer
    }

    pub(crate) fn place(
        &mut self,
        ticket: Ticket,
        layout: &PageLayout,
        session: &mut Session<'_>,
        before: f64,
        placed: f64,
        limit: f64,
        scale: f64,
        now: f64,
    ) -> Frame {
        self.update(ticket, |motion| {
            let aim = if let Some(row) = &mut motion.row {
                let Some(target) = row.target(layout, session, &motion.order, limit) else {
                    return Frame::default();
                };
                Some(target)
            } else {
                None
            };
            let mut frame = motion.place(before, placed, limit, scale, now, aim);
            frame.bottom = NavigationPlan::is_settled(frame.offset, limit);
            frame
        })
    }

    pub(crate) fn advance(
        &mut self,
        ticket: Ticket,
        layout: &PageLayout,
        session: &mut Session<'_>,
        current: f64,
        limit: f64,
        now: f64,
    ) -> Frame {
        self.update(ticket, |motion| {
            if let Some(row) = &mut motion.row
                && (motion.order.layer
                    || motion
                        .flight
                        .as_ref()
                        .is_some_and(|flight| now >= flight.end()))
            {
                let Some(target) = row.target(layout, session, &motion.order, limit) else {
                    return Frame::default();
                };
                motion.order.target = target;
                if let Some(flight) = &mut motion.flight {
                    flight.to = target;
                }
            }
            let mut frame = motion.advance(current, limit, now);
            frame.bottom = NavigationPlan::is_settled(frame.offset, limit);
            frame
        })
    }

    fn update(&mut self, ticket: Ticket, body: impl FnOnce(&mut Navigation) -> Frame) -> Frame {
        let Some(motion) = self
            .moving
            .get_mut(&ticket.owner)
            .filter(|m| m.ticket == ticket)
        else {
            return Frame::default();
        };
        let result = body(motion);
        if !result.active {
            self.moving.remove(&ticket.owner);
        }
        result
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

    fn advance(&mut self, current: f64, limit: f64, now: f64) -> Frame {
        let Some(flight) = &mut self.flight else {
            return Frame::default();
        };
        if !current.is_finite() {
            return Frame::default();
        }
        if self.order.layer {
            return Frame {
                landed: NavigationPlan::is_settled(current, self.order.target),
                ..Default::default()
            };
        }
        if current != flight.shown {
            return Frame::default();
        }
        flight.shown = clamped(flight.place(now), limit);
        if now >= flight.end() {
            return Frame {
                apply: true,
                offset: flight.shown,
                landed: NavigationPlan::is_settled(flight.shown, self.order.target),
                ..Default::default()
            };
        }
        Frame {
            apply: true,
            ..Self::frame(flight, now)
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
