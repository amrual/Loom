use super::{PageHandle, find, packet};
pub(crate) use loom_runtime::layout::navigation::{Decision, Frame, Order, Ticket};
use loom_runtime::page::Page;

fn on_page<T: Default>(page: u64, body: impl FnOnce(&mut Page<'_>) -> T) -> T {
    let Some(handle) = find::<PageHandle>(page) else {
        return T::default();
    };
    let Ok(mut guard) = handle.try_lock() else {
        return T::default();
    };
    let Some(live) = guard.as_mut() else {
        return T::default();
    };
    body(&mut live.page)
}

pub(crate) fn decide(order: Order, key: &[u8]) -> Decision {
    on_page(order.page, |page| {
        if key.is_empty() {
            return page.request_navigation(order, None);
        }
        packet(key, |key| Some(page.request_navigation(order, Some(key)))).unwrap_or_default()
    })
}

pub(crate) fn install(
    ticket: Ticket,
    before: f64,
    placed: f64,
    limit: f64,
    scale: f64,
    now: f64,
) -> Frame {
    on_page(ticket.page, |page| {
        page.place_navigation(ticket, before, placed, limit, scale, now)
    })
}

pub(crate) fn displacement(ticket: Ticket, current: f64, limit: f64, now: f64) -> Frame {
    on_page(ticket.page, |page| {
        page.advance_navigation(ticket, current, limit, now)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decide(order: Order) -> Decision {
        super::decide(order, &[])
    }

    fn list() -> Order {
        use super::super::{motion_tests::test_page, with_page_snapshot};
        let page = test_page(r#"ScrollView { Rect().frame(width: 420, height: 2400) }.id("list")"#);
        let owner = with_page_snapshot(page, |s| s.session.instances()[0].identity.0).unwrap();
        Order {
            page,
            owner,
            old: 100.,
            presented: 100.,
            target: 300.,
            limit: 1040.,
            viewport: 1360.,
            duration: 1.,
            animated: true,
            timed: true,
            points: [0., 0., 1., 1.],
            ..Default::default()
        }
    }

    #[test]
    fn a_replacement_answers_once_and_an_old_alarm_cannot_end_it() {
        let start = list();
        let first = decide(start);
        assert!(first.accepted);
        assert_eq!(
            install(first.ticket, 100., 300., 1040., 2., 1.).offset,
            100.
        );
        let mid = displacement(first.ticket, 100., 1040., 1.5);
        assert_eq!(mid.offset, 200.);
        let next = decide(Order {
            old: mid.offset,
            presented: mid.offset,
            target: 100.,
            ..start
        });
        assert_eq!(next.replaced, first.ticket);
        assert_ne!(next.ticket, first.ticket);
        assert_eq!(
            install(next.ticket, 200., 100., 1040., 2., 1.5).offset,
            200.
        );
        let stale = displacement(first.ticket, 200., 1040., 2.);
        assert!(!stale.apply && !stale.active && !stale.landed);
        let half = displacement(next.ticket, 200., 1040., 2.);
        assert!(half.active && half.apply && half.offset == 150.);
        let end = displacement(next.ticket, 150., 1040., 2.5);
        assert!(!end.active && end.apply && end.landed && end.offset == 100.);
        let again = displacement(next.ticket, 100., 1040., 3.);
        assert!(!again.apply && !again.active && !again.landed);
        assert!(crate::free(start.page));
    }

    #[test]
    fn closing_a_page_disarms_its_flight_and_pending_layout() {
        let order = list();
        let first = decide(order);
        assert!(install(first.ticket, 100., 300., 1040., 2., 1.).active);
        assert!(crate::free(order.page));
        let end = displacement(first.ticket, 100., 1040., 2.);
        assert!(!end.active && !end.landed && !end.apply);
        assert!(!install(first.ticket, 100., 300., 1040., 2., 2.).active);
        assert!(!decide(order).accepted);
    }

    #[test]
    fn a_jump_ends_when_its_row_disappears() {
        use super::super::{
            Output,
            motion_tests::{packet, test_page},
            request_scroll, step, with_page_snapshot,
        };
        use loom_runtime::layout::request::{Aim, Anchor, ScrollRequest};
        let page = test_page(
            r#"
            state shown = true
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 420, height: 1800)
                    if shown { Rect().frame(width: 420, height: 60).id("row") }
                    Rect().frame(width: 420, height: 1800)
                }
            }.id("list")
        "#,
        );
        let goal = || {
            with_page_snapshot(page, |s| s.layout.scroll_goal(s.layout.element(0).unwrap()))
                .unwrap()
        };
        let jump = ScrollRequest {
            id: "row".into(),
            aim: Aim::Anchor(Anchor::Start, 0.),
            animated: true,
        };
        assert!(request_scroll(page, jump, None, true).unwrap().taken);
        for (shown, expected) in [(None, Some(1800.)), (Some(false), None), (Some(true), None)] {
            assert_eq!(
                step(page, Some(&packet(shown, None)), Output::Advance).state,
                crate::DONE
            );
            assert_eq!(goal(), expected);
        }
        assert!(crate::free(page));
    }

    #[test]
    fn layout_carries_the_shown_position_but_a_wheel_ends_the_jump() {
        let start = list();
        let ticket = decide(start).ticket;
        assert_eq!(install(ticket, 100., 300., 1040., 2., 1.).offset, 100.);
        assert_eq!(displacement(ticket, 100., 1040., 1.5).offset, 200.);
        let resumed = install(ticket, 200., 260., 1100., 2., 1.5);
        assert!(resumed.active && resumed.goal == 360. && resumed.end == 2.);
        assert_eq!(displacement(ticket, 260., 1100., 1.75).offset, 310.);
        let wheel = decide(Order {
            old: 310.,
            target: -7.,
            relative: true,
            animated: false,
            ..start
        });
        assert_eq!((wheel.target, wheel.replaced), (303., ticket));
        assert!(!displacement(ticket, 303., 1100., 2.).apply);
        let ticket = decide(start).ticket;
        assert!(install(ticket, 100., 300., 1040., 2., 3.).active);
        let stopped = install(ticket, 93., 153., 1100., 2., 3.25);
        assert!(!stopped.apply && !stopped.active && !stopped.landed);
        assert!(crate::free(start.page));
    }

    #[test]
    fn the_page_interrupts_only_the_list_the_person_grabs() {
        let order = list();
        let ticket = decide(order).ticket;
        assert!(install(ticket, 100., 300., 1040., 2., 1.).active);
        let grab = |keyed| {
            on_page(order.page, |page| {
                page.interrupt_scroll(loom_runtime::identity::InstanceId(order.owner), keyed)
            })
        };
        assert!(grab(true).is_some());
        assert_eq!(displacement(ticket, 100., 1040., 1.5).offset, 200.);
        assert!(grab(false).is_some());
        let next = displacement(ticket, 200., 1040., 2.);
        assert!(!next.active && !next.apply && !next.landed);
        assert!(crate::free(order.page));
    }
}
