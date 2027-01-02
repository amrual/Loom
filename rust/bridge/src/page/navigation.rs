use super::{frame::Writer, input::number};
use loom_runtime::{
    identity::InstanceId,
    layout::navigation::{Order, Ticket},
    page::Page,
    session::Input,
};

pub(super) fn query(id: u64, page: &mut Page<'_>, request: &[Input<'_>]) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    match *request {
        [
            Input::Int(owner),
            old,
            presented,
            target,
            viewport,
            limit,
            over,
            duration,
            Input::Bool(animated),
            Input::Bool(reduced),
            Input::Bool(relative),
            Input::Bool(layer),
            timing,
            row,
        ] => {
            let (timed, points) = bezier(timing)?;
            let (row_offset, key) = held(row)?;
            let order = Order {
                page: id,
                owner: owner as u64,
                old: number(old)?,
                presented: number(presented)?,
                target: number(target)?,
                viewport: number(viewport)?,
                limit: number(limit)?,
                over: number(over)?,
                row_offset,
                duration: number(duration)?,
                points,
                timed,
                animated,
                reduced,
                relative,
                layer,
            };
            let d = page.request_navigation(order, key);
            w.u64(d.ticket.number)?;
            w.u64(d.replaced.number)?;
            w.floats(&[d.target, d.move_by])?;
            let bits = u8::from(d.accepted)
                | u8::from(d.ignore) << 1
                | u8::from(d.join) << 2
                | u8::from(d.bottom) << 3;
            w.byte(bits)?;
        }
        [Input::Int(owner), Input::Int(num), before, placed, limit, scale, now] => {
            let ticket = Ticket { page: id, owner: owner as u64, number: num as u64 };
            let f = page.place_navigation(
                ticket,
                number(before)?,
                number(placed)?,
                number(limit)?,
                number(scale)?,
                number(now)?,
            );
            w.floats(&[f.offset, f.goal, f.displacement, f.end, f.delay])?;
            let bits = u8::from(f.active)
                | u8::from(f.landed) << 1
                | u8::from(f.apply) << 2
                | u8::from(f.bottom) << 3;
            w.byte(bits)?;
        }
        [Input::Int(owner), Input::Int(num), current, limit] => {
            let ticket = Ticket { page: id, owner: owner as u64, number: num as u64 };
            let f = page.advance_navigation(ticket, number(current)?, number(limit)?);
            w.byte(u8::from(f.landed))?;
        }
        _ => return None,
    }
    Some(w.0)
}

fn bezier(timing: Input<'_>) -> Option<(bool, [f64; 4])> {
    match timing {
        Input::Null => Some((false, [0.; 4])),
        Input::List([x1, y1, x2, y2]) => {
            Some((true, [number(*x1)?, number(*y1)?, number(*x2)?, number(*y2)?]))
        }
        _ => None,
    }
}

fn held(row: Input<'_>) -> Option<(f64, Option<Input<'_>>)> {
    match row {
        Input::Null => Some((0., None)),
        Input::List([key, offset]) => Some((number(*offset)?, Some(*key))),
        _ => None,
    }
}

pub(super) fn fly(id: u64, page: &mut Page<'_>, owner: InstanceId, jump: &[Input<'_>]) -> Option<Vec<u8>> {
    Some(vec![u8::from(start_jump(id, page, owner, jump)? != 0)])
}

pub(super) fn start_jump(id: u64, page: &mut Page<'_>, owner: InstanceId, jump: &[Input<'_>]) -> Option<u64> {
    let &[target, duration, scale, timing, row] = jump else { return None };
    let (timed, points) = bezier(timing)?;
    let (row_offset, key) = held(row)?;
    let (shown, viewport, limit) = page.scroll_room(owner)?;
    let order = Order {
        page: id,
        owner: owner.0,
        old: shown,
        presented: shown,
        target: number(target)?,
        viewport,
        limit,
        row_offset,
        duration: number(duration)?,
        points,
        timed,
        animated: true,
        ..Default::default()
    };
    let decision = page.request_navigation(order, key);
    if !decision.accepted {
        return None;
    }
    if decision.ticket.number != 0 && !decision.join {
        page.place_navigation(decision.ticket, shown, decision.target, limit, number(scale)?, 0.);
    }
    Some(decision.ticket.number)
}

#[cfg(test)]
pub(crate) fn test_decide(
    order: Order,
    key: Option<Input<'_>>,
) -> loom_runtime::layout::navigation::Decision {
    use loom_runtime::layout::navigation::Decision;
    let pts = order.points.map(Input::Double);
    let timing = if order.timed { Input::List(&pts) } else { Input::Null };
    let row_items = [key.unwrap_or(Input::Null), Input::Double(order.row_offset)];
    let row = if key.is_some() { Input::List(&row_items) } else { Input::Null };
    let Some(bytes) = super::queries::query(
        order.page,
        &[
            Input::Text("scrollJump"),
            Input::Int(order.owner as i64),
            Input::Double(order.old),
            Input::Double(order.presented),
            Input::Double(order.target),
            Input::Double(order.viewport),
            Input::Double(order.limit),
            Input::Double(order.over),
            Input::Double(order.duration),
            Input::Bool(order.animated),
            Input::Bool(order.reduced),
            Input::Bool(order.relative),
            Input::Bool(order.layer),
            timing,
            row,
        ],
    ) else {
        return Decision::default();
    };
    let u64_at = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    let f64_at = |i| f64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    let (num, rep, bits) = (u64_at(0), u64_at(8), bytes[32]);
    let ticket = |n| {
        if n == 0 {
            Ticket::default()
        } else {
            Ticket { page: order.page, owner: order.owner, number: n }
        }
    };
    Decision {
        ticket: ticket(num),
        replaced: ticket(rep),
        target: f64_at(16),
        move_by: f64_at(24),
        accepted: bits & 1 != 0,
        ignore: bits & 2 != 0,
        join: bits & 4 != 0,
        bottom: bits & 8 != 0,
    }
}

#[cfg(test)]
pub(crate) fn test_install(
    ticket: Ticket,
    before: f64,
    placed: f64,
    limit: f64,
    scale: f64,
    now: f64,
) -> loom_runtime::layout::navigation::Frame {
    use loom_runtime::layout::navigation::Frame;
    let Some(bytes) = super::queries::query(
        ticket.page,
        &[
            Input::Text("scrollJump"),
            Input::Int(ticket.owner as i64),
            Input::Int(ticket.number as i64),
            Input::Double(before),
            Input::Double(placed),
            Input::Double(limit),
            Input::Double(scale),
            Input::Double(now),
        ],
    ) else {
        return Frame::default();
    };
    let f64_at = |i| f64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    let bits = bytes[40];
    Frame {
        offset: f64_at(0),
        goal: f64_at(8),
        displacement: f64_at(16),
        end: f64_at(24),
        delay: f64_at(32),
        active: bits & 1 != 0,
        landed: bits & 2 != 0,
        apply: bits & 4 != 0,
        bottom: bits & 8 != 0,
    }
}

#[cfg(test)]
fn test_landed(ticket: Ticket, current: f64, limit: f64) -> bool {
    super::queries::query(
        ticket.page,
        &[
            Input::Text("scrollJump"),
            Input::Int(ticket.owner as i64),
            Input::Int(ticket.number as i64),
            Input::Double(current),
            Input::Double(limit),
        ],
    )
    .is_some_and(|b| b.first().copied() == Some(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::stage::{Reply, Stage, near, numbers, packet as packed};
    use loom_runtime::layout::navigation::Decision;

    fn decide(order: Order) -> Decision {
        super::test_decide(order, None)
    }

    fn install(
        ticket: Ticket,
        before: f64,
        placed: f64,
        limit: f64,
        scale: f64,
        now: f64,
    ) -> loom_runtime::layout::navigation::Frame {
        super::test_install(ticket, before, placed, limit, scale, now)
    }

    fn list() -> (Stage, Order) {
        let mut stage =
            Stage::open(r#"ScrollView { Rect().frame(width: 420, height: 2400) }.id("list")"#);
        stage.size = [420., 1360.];
        stage.draw(0., &[]);
        stage.scroll("list", 100.);
        stage.draw(1., &[]);
        let order = Order {
            old: 100.,
            presented: 100.,
            target: 300.,
            ..order(&stage, 1.)
        };
        (stage, order)
    }

    fn order(stage: &Stage, duration: f64) -> Order {
        let old = stage.offset("list");
        Order {
            page: stage.id,
            owner: stage.identity("list"),
            old,
            presented: old,
            limit: limit(stage),
            viewport: stage.size[1],
            duration,
            animated: true,
            timed: true,
            points: [0., 0., 1., 1.],
            ..Default::default()
        }
    }

    fn limit(stage: &Stage) -> f64 {
        let list = stage.element("list");
        stage.page(|live| {
            live.page
                .snapshot()
                .unwrap()
                .layout
                .layout
                .tree
                .max_offset(list)
        })
    }

    fn landings(reply: &[u8]) -> Vec<(u64, bool)> {
        let mut reply = Reply(reply);
        reply.count();
        reply.number();
        for _ in 0..reply.count() {
            reply.count();
        }
        (0..reply.count())
            .map(|_| {
                assert_eq!(reply.byte(), 9);
                let number = reply.count() as u64 | (reply.count() as u64) << 32;
                (number, reply.byte() == 1)
            })
            .collect()
    }

    fn frame(stage: &mut Stage, now: f64) -> Vec<(u64, bool)> {
        moved(stage, now, &[])
    }

    fn moved(stage: &mut Stage, now: f64, scrolls: &[Input<'_>]) -> Vec<(u64, bool)> {
        stage.time = now;
        landings(&stage.ask(&[
            Input::Text("render"),
            Input::List(&stage.surface()),
            Input::List(scrolls),
        ]))
    }

    fn place(stage: &mut Stage, now: f64, moved: Option<f64>) -> Vec<(u64, bool)> {
        use Input::{Bool, Double, Int, List, Null, Text};
        stage.time = now;
        let row = [
            Int(0),
            Int(stage.identity("list") as i64),
            Double(0.),
            Double(moved.unwrap_or_else(|| stage.offset("list"))),
            Int(0),
            Int(-1),
            Double(0.),
            Double(f64::NAN),
            Bool(false),
            Bool(false),
        ];
        let options = [
            Bool(true),
            Bool(true),
            Bool(true),
            Int(250),
            Int(16384),
            Int(64),
            Bool(true),
            List(&[]),
        ];
        landings(&stage.ask(&[
            Text("place"),
            List(&stage.surface()),
            List(&options),
            List(&[List(&row)]),
            List(&[]),
            Bool(true),
            Int(0),
            Null,
        ]))
    }

    fn wheel(stage: &Stage, step: f64) {
        use Input::{Bool, Double, Int};
        let event = [
            Int(3),
            Double(200.),
            Double(200.),
            Double(0.),
            Double(step),
            Int(0),
            Int(0),
            Bool(true),
            Int(0),
            Bool(true),
        ];
        input(stage, &event);
    }

    fn input(stage: &Stage, event: &[Input<'_>]) {
        use Input::{Double, Int, List};
        let at = [Double(200.), Double(200.), Int(0)];
        let packet = packed(
            b"LPI1",
            &[
                List(&stage.surface()),
                List(&[]),
                List(&at),
                List(&[List(event)]),
            ],
        );
        let answer = crate::page::interaction::dispatch(stage.id, Some(&packet));
        assert_eq!(answer.state, crate::DONE);
        assert!(crate::free(answer.id));
    }

    fn asks_for_a_frame(stage: &Stage) -> bool {
        let answer = crate::page::motion(stage.id);
        let flags = crate::find::<Vec<u8>>(answer.id).unwrap()[0];
        assert!(crate::free(answer.id));
        flags & 1 != 0
    }

    fn fly(stage: &Stage, order: Order, key: Option<Input<'_>>, now: f64) -> u64 {
        let answer = super::test_decide(order, key);
        assert!(answer.accepted && !answer.ignore);
        if !answer.join {
            let placed = answer.target;
            let starts = install(answer.ticket, order.old, placed, order.limit, 1., now);
            assert_eq!(starts.active, answer.ticket.number != 0);
            assert_eq!(
                stage.offset("list"),
                if starts.active {
                    starts.offset
                } else {
                    order.old
                }
            );
        }
        answer.ticket.number
    }

    fn rows(scroller: &str) -> Stage {
        let mut stage = Stage::open(&format!(
            r#"
            state rows = []
            state extra = 0
            state mark = 0
            {scroller} {{ List(spacing: 0) {{ for row in rows key row {{
                Rect().opacity(mark == 0 ? 1 : 0.5).fillWidth().frame(height: row == 29 ? 40 + extra : 40).id("row" + str(row))
            }} }} }}.id("list")
            "#
        ));
        stage.draw(0., &[("rows", Input::List(&numbers(0..30)))]);
        stage
    }

    #[test]
    fn a_replacement_answers_once_and_an_old_alarm_cannot_end_it() {
        let (mut stage, start) = list();
        let first = decide(start);
        assert!(first.accepted);
        assert_eq!(
            install(first.ticket, 100., 300., 1040., 2., 1.).offset,
            100.
        );
        assert_eq!(frame(&mut stage, 1.5), []);
        near(stage.offset("list"), 200.);
        let next = decide(Order {
            old: 200.,
            presented: 200.,
            target: 100.,
            ..start
        });
        assert_eq!(next.replaced, first.ticket);
        assert_ne!(next.ticket, first.ticket);
        assert_eq!(
            install(next.ticket, 200., 100., 1040., 2., 1.5).offset,
            200.
        );
        assert!(!install(first.ticket, 200., 300., 1040., 2., 1.5).active);
        assert_eq!(frame(&mut stage, 2.), []);
        near(stage.offset("list"), 150.);
        assert_eq!(frame(&mut stage, 2.5), [(next.ticket.number, true)]);
        assert_eq!(stage.offset("list"), 100.);
        assert_eq!(frame(&mut stage, 3.), []);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn closing_a_page_disarms_its_flight_and_pending_layout() {
        let (stage, order) = list();
        let first = decide(order);
        assert!(install(first.ticket, 100., 300., 1040., 2., 1.).active);
        assert!(crate::free(order.page));
        assert!(!test_landed(first.ticket, 100., 1040.));
        assert!(!install(first.ticket, 100., 300., 1040., 2., 2.).active);
        assert!(!decide(order).accepted);
        assert!(!crate::free(stage.id));
    }

    #[test]
    fn layout_carries_the_shown_position_but_a_wheel_ends_the_jump() {
        let (mut stage, start) = list();
        let ticket = decide(start).ticket;
        assert_eq!(install(ticket, 100., 300., 1040., 2., 1.).offset, 100.);
        frame(&mut stage, 1.5);
        let shown = stage.offset("list");
        let resumed = install(ticket, shown, shown + 60., 1040., 2., 1.5);
        assert!(resumed.active && resumed.goal == 360. && resumed.end == 2.);
        frame(&mut stage, 1.75);
        near(stage.offset("list"), 310.);
        let wheel = decide(Order {
            old: 310.,
            target: -7.,
            relative: true,
            animated: false,
            ..start
        });
        assert_eq!((wheel.target, wheel.replaced), (303., ticket));
        assert_eq!(frame(&mut stage, 2.), []);
        near(stage.offset("list"), 310.);
        let old = stage.offset("list");
        let ticket = decide(Order {
            old,
            presented: old,
            ..start
        })
        .ticket;
        assert!(install(ticket, old, 300., 1040., 2., 3.).active);
        let stopped = install(ticket, 93., 153., 1040., 2., 3.25);
        assert!(!stopped.apply && !stopped.active && !stopped.landed);
        assert_eq!(frame(&mut stage, 3.5), [(ticket.number, false)]);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn the_page_interrupts_only_the_list_the_person_grabs() {
        let (mut stage, order) = list();
        let ticket = decide(order).ticket;
        assert!(install(ticket, 100., 300., 1040., 2., 1.).active);
        let grab = |keyed| {
            crate::page::queries::query(
                order.page,
                &[
                    Input::Text("scrollFlight"),
                    Input::Int(order.owner as i64),
                    Input::Bool(keyed),
                ],
            )
        };
        assert!(grab(true).is_some());
        assert_eq!(frame(&mut stage, 1.5), []);
        near(stage.offset("list"), 200.);
        assert!(grab(false).is_some());
        assert_eq!(frame(&mut stage, 2.), [(ticket.number, false)]);
        near(stage.offset("list"), 200.);
        assert!(crate::free(order.page));
    }

    #[test]
    fn touching_a_list_catches_a_glide_even_before_its_first_frame() {
        use Input::{Bool, Double, Int, Text};
        for phase in [None, Some(1), Some(32)] {
            let (mut stage, order) = list();
            let request = [Text("scrollFlight"), Int(order.owner as i64), Double(200.), Bool(true)];
            crate::page::queries::query(stage.id, &request).unwrap();
            assert_eq!(goal(&stage, "list"), Some(300.));
            if let Some(phase) = phase {
                input(&stage, &[Int(3), Double(200.), Double(200.), Double(0.), Double(0.), Int(phase), Int(0), Bool(true), Int(0), Bool(true)]);
            }
            frame(&mut stage, 2.);
            frame(&mut stage, 3.);
            near(stage.offset("list"), if phase.is_some() { 100. } else { 300. });
        }
    }

    #[test]
    fn touching_a_list_stops_its_jump_before_the_first_wheel_delta() {
        use Input::{Bool, Double, Int};
        for phase in [1, 32] {
            let (mut stage, order) = list();
            let number = fly(&stage, order, None, 1.);
            frame(&mut stage, 1.5);
            input(&stage, &[Int(3), Double(200.), Double(200.), Double(0.), Double(0.), Int(phase), Int(0), Bool(true), Int(0), Bool(true)]);
            assert_eq!(frame(&mut stage, 1.6), [(number, false)]);
            near(stage.offset("list"), 200.);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn the_smallest_wheel_step_or_a_move_by_the_app_stops_a_jump_where_it_is_shown() {
        for step in [-0.2, 0.2, -30.] {
            let (mut stage, order) = list();
            let number = fly(&stage, order, None, 1.);
            frame(&mut stage, 1.5);
            wheel(&stage, step);
            let stopped = stage.offset("list");
            assert!((stopped - 200.).abs() <= step.abs() + 1e-6, "{stopped}");
            assert_eq!(frame(&mut stage, 1.6), [(number, false)], "{step}");
            assert_eq!(frame(&mut stage, 3.), []);
            assert_eq!(stage.offset("list"), stopped);
            assert!(crate::free(stage.id));
        }
        let (mut stage, order) = list();
        let number = fly(&stage, order, None, 1.);
        frame(&mut stage, 1.5);
        assert_eq!(place(&mut stage, 1.5, None), []);
        assert_eq!(place(&mut stage, 1.6, Some(193.)), [(number, false)]);
        assert_eq!(frame(&mut stage, 3.), []);
        assert_eq!(stage.offset("list"), 193.);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn short_texts_sent_one_after_another_all_land_above_the_field() {
        for rate in [60., 165.] {
            for gap in [0.7, 0.1] {
                let mut stage = rows("ScrollView");
                stage.scroll("list", f64::MAX);
                stage.draw(1., &[]);
                let (mut asked, mut heard) = (Vec::new(), Vec::new());
                let mut texts = 0;
                let last = (6. * gap * rate) as usize + rate as usize;
                for tick in 0..last {
                    let now = 2. + tick as f64 / rate;
                    let since = tick as f64 / rate - gap * f64::from(texts);
                    if texts < 5 && since >= 0. {
                        stage.set("rows", Input::List(&numbers(0..31 + i64::from(texts))));
                        heard.extend(frame(&mut stage, now));
                        let order = Order {
                            target: limit(&stage),
                            timed: false,
                            ..order(&stage, 0.2)
                        };
                        texts += 1;
                        asked.push(fly(&stage, order, None, now));
                    } else if since < 0. && since + gap >= 0.05 && since + gap < 0.05 + 1. / rate {
                        let extra = f64::from(texts) * 9.4;
                        stage.set("extra", Input::Double(extra));
                    }
                    heard.extend(frame(&mut stage, now));
                }
                asked.dedup();
                asked.retain(|&number| number != 0);
                let wanted: Vec<_> = asked.iter().map(|&number| (number, true)).collect();
                assert_eq!(heard, wanted, "{rate} {gap}");
                near(stage.offset("list"), 35. * 40. + 5. * 9.4 - 200.);
                assert!(!asks_for_a_frame(&stage));
                assert!(crate::free(stage.id));
            }
        }
    }

    #[test]
    fn a_landing_is_measured_where_rows_and_height_moved_the_end() {
        let above: Vec<_> = (100..103).chain(0..30).collect();
        let below: Vec<_> = (0..34).collect();
        let few: Vec<_> = (0..20).collect();
        for (rows_then, size, target, key, lands, end) in [
            (above.clone(), 200., 1000., None, true, 1120.),
            (below.clone(), 200., 1000., None, true, 1160.),
            (few.clone(), 200., 1000., None, true, 600.),
            ((0..30).collect(), 160., 1000., None, true, 1040.),
            (above.clone(), 200., 480., Some(12), true, 600.),
            (above, 200., 480., None, false, 600.),
            (below, 200., 480., None, true, 480.),
            (few, 200., 880., None, false, 600.),
        ] {
            let mut stage = rows("ScrollView");
            stage.scroll("list", 400.);
            stage.draw(1., &[]);
            let order = Order {
                target,
                ..order(&stage, 1.)
            };
            let number = fly(&stage, order, key.map(Input::Int), 1.);
            assert!(asks_for_a_frame(&stage));
            assert_eq!(frame(&mut stage, 1.5), []);
            stage.set("rows", Input::List(&numbers(rows_then)));
            stage.size[1] = size;
            for now in [1.6, 1.8] {
                assert_eq!(frame(&mut stage, now), []);
            }
            assert_eq!(frame(&mut stage, 2.), [(number, lands)], "{target} {end}");
            near(stage.offset("list"), end);
            frame(&mut stage, 2.1);
            assert!(!asks_for_a_frame(&stage));
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn a_change_right_before_any_frame_does_not_drop_the_jump_to_the_end() {
        for scroller in ["ScrollView", "ScrollView(anchor: .bottom)"] {
            for rate in [60., 165.] {
                let frames = (0.2 * rate) as i32;
                for changed in
                    (1..=frames).filter(|tick| rate < 100. || tick % 3 == 0 || frames - tick < 3)
                {
                    for (change, added) in [
                        ("mark", 0.),
                        ("above", 40.),
                        ("extra", 0.45),
                        ("extra", 0.6),
                        ("extra", 30.),
                    ] {
                        let mut stage = rows(scroller);
                        stage.scroll("list", 963.);
                        stage.draw(1., &[]);
                        let order = Order {
                            target: 1000.,
                            timed: false,
                            ..order(&stage, 0.2)
                        };
                        let number = fly(&stage, order, None, 1.);
                        let mut heard = Vec::new();
                        for tick in 1..=frames + 2 {
                            if tick == changed {
                                let above: Vec<_> = (99..100).chain(0..30).collect();
                                match change {
                                    "mark" => stage.set("mark", Input::Int(1)),
                                    "above" => stage.set("rows", Input::List(&numbers(above))),
                                    _ => stage.set("extra", Input::Double(added)),
                                }
                                heard.extend(place(&mut stage, 1. + f64::from(tick) / rate, None));
                            }
                            heard.extend(frame(&mut stage, 1. + f64::from(tick) / rate));
                        }
                        assert_eq!(
                            heard,
                            [(number, true)],
                            "{scroller} {rate} {changed} {change} {added}"
                        );
                        near(stage.offset("list"), 1000. + added);
                        assert!(crate::free(stage.id));
                    }
                }
            }
        }
    }

    #[test]
    fn a_wheel_or_key_leaves_a_reply_for_the_next_host_step() {
        for key in [false, true] {
            let (mut stage, order) = list();
            let ticket = fly(&stage, order, None, 1.);
            assert_eq!(frame(&mut stage, 1.5), []);
            if key {
                input(&stage, &[Input::Int(4), Input::Text("down")]);
            } else {
                wheel(&stage, -10.);
            }
            let stopped = stage.offset("list");
            assert!(stopped > 200.);
            assert!(asks_for_a_frame(&stage));
            assert_eq!(frame(&mut stage, 1.6), [(ticket, false)]);
            assert_eq!(frame(&mut stage, 3.), []);
            near(stage.offset("list"), stopped);
            assert!(!asks_for_a_frame(&stage));
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn drawing_an_older_frame_after_arrangement_cannot_rewind_a_jump() {
        let (mut stage, order) = list();
        let ticket = fly(&stage, order, None, 1.);
        assert_eq!(frame(&mut stage, 1.5), []);
        near(stage.offset("list"), 200.);
        assert_eq!(frame(&mut stage, 1.25), []);
        near(stage.offset("list"), 200.);
        assert_eq!(frame(&mut stage, 2.), [(ticket, true)]);
        assert_eq!(frame(&mut stage, 2.), []);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn a_near_jump_covers_its_whole_way() {
        let (mut stage, order) = list();
        let number = fly(&stage, order, None, 1.);
        for (now, shown) in [(1., 100.), (1.25, 150.), (1.5, 200.)] {
            assert_eq!(frame(&mut stage, now), []);
            near(stage.offset("list"), shown);
        }
        assert_eq!(frame(&mut stage, 2.), [(number, true)]);
        assert_eq!(stage.offset("list"), 300.);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn the_start_the_page_gave_the_app_is_not_a_move_by_the_app() {
        for told in [100., 150.] {
            let (mut stage, order) = list();
            let number = fly(&stage, order, None, 1.);
            assert_eq!(frame(&mut stage, 1.25), []);
            assert_eq!(place(&mut stage, 1.25, Some(told)), []);
            near(stage.offset("list"), 150.);
            assert_eq!(frame(&mut stage, 2.), [(number, true)]);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn a_window_that_repeats_the_place_of_the_list_does_not_stop_the_jump() {
        for (last, step, lands) in [(33.3, 66.7, true), (0.1, 99.9, true), (100., 0.25, false)] {
            let (mut stage, order) = list();
            let number = fly(&stage, order, None, 1.);
            let instance = Input::Int(stage.instance("list").into());
            let told = [instance, Input::Double(step), Input::Double(last)];
            let heard = moved(&mut stage, 1.25, &[Input::List(&told)]);
            if lands {
                assert_eq!(heard, []);
                near(stage.offset("list"), 150.);
                assert_eq!(frame(&mut stage, 2.), [(number, true)]);
                near(stage.offset("list"), 300.);
            } else {
                assert_eq!(heard, [(number, false)]);
                near(stage.offset("list"), 100.25);
                assert!(!asks_for_a_frame(&stage));
            }
            assert!(crate::free(stage.id));
        }
    }

    fn jump(stage: &Stage, target: f64, row: Option<(Input<'_>, f64)>) -> Option<Vec<u8>> {
        let line = [0., 0., 1., 1.].map(Input::Double);
        let held = row.map(|(key, offset)| [key, Input::Double(offset)]);
        let held = held.as_ref().map_or(Input::Null, |row| Input::List(row));
        let order = [Input::Double(target), Input::Double(0.4), Input::Double(1.), Input::List(&line), held];
        let owner = Input::Int(stage.identity("list") as i64);
        crate::page::queries::query(stage.id, &[Input::Text("scrollFlight"), owner, Input::List(&order)])
    }

    fn goal(stage: &Stage, name: &str) -> Option<f64> {
        let view = crate::page::queries::query(stage.id, &[Input::Text("scrollView"), Input::Text(name)]).unwrap();
        view.get(80..88).map(|goal| f64::from_le_bytes(goal.try_into().unwrap()))
    }

    const FIELD_AND_ROWS: &str = r#"state name = "x"
ScrollView {
    VStack(spacing: 0) {
        for i in range(4) { Text("Row \(i)").frame(height: 40).fillWidth().id("r\(i)") }
        TextField("Name", text: $name).frame(height: 30).fillWidth().id("name")
        for i in range(60) { Text("Tail \(i)").frame(height: 40).fillWidth() }
    }
}"#;

    #[test]
    fn layer_scroll_touch_catches_a_linear_flight_before_the_first_delta() {
        use crate::page::{motion_tests::compiled, queries::query, stage::within};
        use Input::{Bool, Double, Int, List, Null, Text};
        let mut stage = Stage::open_document(FIELD_AND_ROWS, compiled(FIELD_AND_ROWS), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let id = stage.id;
        let scroll = || query(id, &[Text("scrollView"), Null]).unwrap();
        let offset = || Reply(&scroll()[16..]).number();
        let owner = Int(i64::from_le_bytes(scroll()[..8].try_into().unwrap()));
        let linear = [0., 0., 1., 1.].map(Double);
        let order = [Int(1600), Int(10), Int(1), List(&linear), Null];
        assert_eq!(query(id, &[Text("scrollFlight"), owner, List(&order)]), Some(vec![1]));
        frame(&mut stage, 1.);
        frame(&mut stage, 1.05);
        let shown = offset();
        for (phase, dy) in [(1, 0), (4, -25)] {
            input(&stage, &[Int(3), Int(100), Int(100), Int(0), Int(dy), Int(phase), Int(0), Bool(true), Int(0), Bool(true)]);
            assert!(scroll().get(80..88).is_none());
            within(offset(), shown - dy as f64, 2.);
        }
    }

    #[test]
    fn the_presented_scroll_reports_an_immediate_move() {
        use crate::page::{motion_tests::compiled, queries::query};
        use Input::{Bool, Double, Int, Null, Text};
        let mut stage = Stage::open_document(FIELD_AND_ROWS, compiled(FIELD_AND_ROWS), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let owner = stage.page(|live| {
            let instance = live.page.scroll_instance(None).unwrap();
            live.page.session().instances()[instance as usize].identity.0
        });
        query(stage.id, &[Text("scrollFlight"), Int(owner as i64), Double(120.), Bool(false)]).unwrap();
        frame(&mut stage, 1.);
        let scroll = query(stage.id, &[Text("scrollView"), Null]).unwrap();
        assert!((Reply(&scroll[16..]).number() - 120.).abs() <= 0.5);
    }

    #[test]
    fn programmatic_scroll_is_critically_damped_unless_given_linear_timing() {
        use crate::page::{motion_tests::compiled, queries::query};
        use Input::{Double, Int, List, Null, Text};
        let mut stage = Stage::open_document(FIELD_AND_ROWS, compiled(FIELD_AND_ROWS), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let id = stage.id;
        let scroll = || query(id, &[Text("scrollView"), Null]).unwrap();
        let owner = Int(i64::from_le_bytes(scroll()[..8].try_into().unwrap()));
        let offset = || Reply(&scroll()[16..]).number();
        let order = [Double(600.), Double(0.5), Double(1.), Null, Null];
        assert_eq!(query(id, &[Text("scrollFlight"), owner, List(&order)]), Some(vec![1]));
        frame(&mut stage, 1.);
        let mut previous = offset();
        for tick in 1..=60 {
            frame(&mut stage, 1. + tick as f64 / 120.);
            let current = offset();
            assert!(current >= previous && current <= 600., "{previous} -> {current}");
            previous = current;
        }
        assert!((previous - 600.).abs() <= 0.5);
        let line = [0., 0., 1., 1.].map(Double);
        let order = [Double(0.), Double(1.), Double(1.), List(&line), Null];
        assert_eq!(query(id, &[Text("scrollFlight"), owner, List(&order)]), Some(vec![1]));
        frame(&mut stage, 2.);
        frame(&mut stage, 2.5);
        assert!((offset() - 300.).abs() <= 1.);
    }

    #[test]
    fn a_page_that_draws_itself_jumps_on_the_curve_it_is_given_and_tells_where_it_goes() {
        let (mut stage, _) = list();
        assert_eq!(goal(&stage, "list"), None);
        assert_eq!(jump(&stage, 300., None), Some(vec![1]));
        assert_eq!((goal(&stage, "list"), stage.offset("list")), (Some(300.), 100.));
        frame(&mut stage, 5.);
        frame(&mut stage, 5.1);
        near(stage.offset("list"), 150.);
        assert_eq!(frame(&mut stage, 5.41).len(), 1);
        assert_eq!((goal(&stage, "list"), stage.offset("list")), (None, 300.));
        assert_eq!(jump(&stage, 300., None), Some(vec![0]));
    }

    #[test]
    fn a_jump_to_a_row_follows_the_row_when_rows_come_in_above_it() {
        let mut stage = rows("ScrollView");
        stage.size = [420., 400.];
        stage.draw(1., &[]);
        assert_eq!(jump(&stage, 0., Some((Input::Int(12), 30.))), Some(vec![1]));
        assert_eq!(goal(&stage, "list"), Some(450.));
        frame(&mut stage, 2.);
        let more: Vec<_> = (100..103).chain(0..30).collect();
        stage.draw(2.2, &[("rows", Input::List(&numbers(more)))]);
        frame(&mut stage, 2.5);
        assert_eq!((goal(&stage, "list"), stage.offset("list")), (None, 570.));
        assert_eq!(jump(&stage, 0., Some((Input::Int(999), 0.))), None);
    }

    #[test]
    fn a_key_step_during_a_jump_goes_on_from_its_destination() {
        let (mut stage, _) = list();
        jump(&stage, 300., None).unwrap();
        frame(&mut stage, 5.);
        frame(&mut stage, 5.1);
        let owner = Input::Int(stage.identity("list") as i64);
        crate::page::queries::query(stage.id, &[Input::Text("scrollFlight"), owner, Input::Double(40.), Input::Bool(true)]).unwrap();
        assert_eq!(goal(&stage, "list"), Some(340.));
    }

    #[test]
    fn a_jump_asked_before_the_first_frame_starts_with_that_frame() {
        let (mut stage, order) = list();
        let number = fly(&stage, order, None, 0.);
        assert_eq!(place(&mut stage, 0., None), []);
        for (now, offset) in [(40., 100.), (40.25, 150.), (40.75, 250.)] {
            assert_eq!(frame(&mut stage, now), []);
            near(stage.offset("list"), offset);
        }
        assert_eq!(frame(&mut stage, 41.), [(number, true)]);
        near(stage.offset("list"), 300.);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn a_jump_that_is_due_before_a_frame_leaves_the_other_list_alone() {
        for time in [0., 5.] {
            let part = "ScrollView { Rect().frame(width: 420, height: 2400) }.frame(height: 200)";
            let source =
                format!(r#"VStack(spacing: 0) {{ {part}.id("list") {part}.id("other") }}"#);
            let mut stage = Stage::open(&source);
            stage.size = [420., 400.];
            stage.draw(time, &[]);
            let order = Order {
                target: 300.,
                ..order(&stage, 0.4)
            };
            let other = Order {
                owner: stage.identity("other"),
                duration: 0.3,
                ..order
            };
            let first = fly(&stage, order, None, time);
            let second = fly(&stage, other, None, time);
            let shown = ["list", "other"].map(|name| stage.offset(name));
            let ticket = Ticket {
                page: stage.id,
                owner: order.owner,
                number: first,
            };
            install(ticket, shown[0], shown[0], limit(&stage), 1., -time - 0.4);
            assert_eq!(place(&mut stage, time, None), [(first, true)]);
            near(stage.offset("list"), 300.);
            near(stage.offset("other"), shown[1]);
            assert_eq!(
                frame(&mut stage, time + 1.),
                if time > 0. {
                    vec![(second, true)]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                frame(&mut stage, time + 1.3),
                if time > 0. {
                    vec![]
                } else {
                    vec![(second, true)]
                }
            );
            near(stage.offset("other"), 300.);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn a_window_that_repeats_an_older_place_does_not_stop_the_jump() {
        for (place, end) in [(100., 300.), (130., 130.)] {
            let (mut stage, order) = list();
            let number = fly(&stage, order, None, 1.);
            assert_eq!(frame(&mut stage, 1.25), []);
            near(stage.offset("list"), 150.);
            let instance = Input::Int(stage.instance("list").into());
            let stale = [instance, Input::Double(place - 150.), Input::Double(150.)];
            let mut heard = moved(&mut stage, 1.25, &[Input::List(&stale)]);
            heard.extend(frame(&mut stage, 2.));
            assert_eq!(heard, [(number, end == 300.)]);
            near(stage.offset("list"), end);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn a_wheel_step_as_tall_as_the_rows_that_arrived_still_moves_the_list() {
        let mut stage = rows("ScrollView");
        stage.scroll("list", 400.);
        stage.draw(1., &[]);
        let order = Order {
            target: 480.,
            ..order(&stage, 1.)
        };
        let number = fly(&stage, order, None, 1.);
        assert_eq!(frame(&mut stage, 1.5), []);
        let more: Vec<_> = (100..103).chain(0..30).collect();
        stage.set("rows", Input::List(&numbers(more)));
        assert_eq!(place(&mut stage, 1.5, None), []);
        near(stage.offset("list"), 560.);
        let instance = Input::Int(stage.instance("list").into());
        let wheel = [instance, Input::Double(120.), Input::Double(440.)];
        let heard = moved(&mut stage, 1.5, &[Input::List(&wheel)]);
        assert_eq!(heard, [(number, false)]);
        near(stage.offset("list"), 680.);
        assert!(crate::free(stage.id));
    }

    #[test]
    fn rows_that_arrive_or_leave_above_carry_the_jump() {
        for (rows_then, shift) in [
            ((100..103).chain(0..30).collect::<Vec<_>>(), 120.),
            ((3..30).collect(), -120.),
        ] {
            let mut stage = rows("ScrollView");
            stage.scroll("list", 400.);
            stage.draw(1., &[]);
            let order = Order {
                target: 480.,
                ..order(&stage, 1.)
            };
            let number = fly(&stage, order, None, 1.);
            assert_eq!(frame(&mut stage, 1.5), []);
            near(stage.offset("list"), 440.);
            near(top(&stage, "row12"), 40.);
            stage.set("rows", Input::List(&numbers(rows_then)));
            assert_eq!(place(&mut stage, 1.5, None), []);
            near(stage.offset("list"), 440. + shift);
            near(top(&stage, "row12"), 40.);
            let owner = loom_runtime::identity::InstanceId(order.owner);
            let landing = stage.page(|live| live.page.scroll_landing(owner));
            assert_eq!(landing, Some((480. + shift, 2.)));
            assert_eq!(frame(&mut stage, 1.75), []);
            near(stage.offset("list"), 460. + shift);
            assert_eq!(frame(&mut stage, 2.), [(number, false)]);
            near(stage.offset("list"), 480. + shift);
            near(top(&stage, "row12"), 0.);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn a_list_that_shrinks_under_a_jump_never_jumps_back() {
        for (target, left, end, lands) in [
            (900., 20, 600., false),
            (1000., 20, 600., true),
            (900., 3, 0., false),
        ] {
            let mut stage = rows("ScrollView");
            stage.scroll("list", 500.);
            stage.draw(1., &[]);
            let order = Order {
                target,
                ..order(&stage, 1.)
            };
            let number = fly(&stage, order, None, 1.);
            assert_eq!(frame(&mut stage, 1.5), []);
            assert!(stage.offset("list") > end);
            stage.set("rows", Input::List(&numbers(0..left)));
            let mut heard = place(&mut stage, 1.5, None);
            near(stage.offset("list"), end);
            for tick in 0..7 {
                heard.extend(frame(&mut stage, 1.5 + f64::from(tick) * 0.1));
                near(stage.offset("list"), end);
            }
            assert_eq!(heard, [(number, lands)]);
            let again = Order {
                old: end,
                presented: end,
                limit: limit(&stage),
                ..order
            };
            assert_eq!(fly(&stage, again, None, 3.), 0);
            assert!(!asks_for_a_frame(&stage));
            assert!(crate::free(stage.id));
        }
    }

    fn top(stage: &Stage, row: &str) -> f64 {
        let y = |name| {
            let asked = [Input::Text("rect"), Input::Text(name), Input::Bool(false)];
            let answer = crate::page::queries::query(stage.id, &asked).unwrap();
            f64::from_le_bytes(answer[8..16].try_into().unwrap())
        };
        y(row) - y("list")
    }

    fn tall(count: i64, height: &str, at: f64) -> Stage {
        let mut stage = Stage::open(&format!(
            r#"
            state rows = []
            ScrollView {{ List(spacing: 0) {{ for row in rows key row {{ Rect().fillWidth().frame(height: {height}) }} }} }}.id("list")
            "#
        ));
        stage.draw(0., &[("rows", Input::List(&numbers(0..count)))]);
        stage.scroll("list", at);
        stage.draw(1., &[]);
        stage
    }

    fn built(stage: &Stage) -> std::collections::HashSet<u32> {
        stage.page(|live| {
            let session = live.page.session();
            let (list, (_, window)) = (session.instances().iter())
                .find_map(|item| Some((item.identity, session.lazy_rows(item.identity)?)))
                .unwrap();
            window
                .chain(session.retained_rows(list).unwrap().iter().copied())
                .collect()
        })
    }

    #[test]
    fn a_far_jump_starts_one_viewport_away_and_builds_only_what_it_shows() {
        for (from, target) in [(90_000., 0.), (0., 90_000.), (0., 99_800.)] {
            let mut stage = tall(5000, "20", from);
            let order = Order {
                target,
                timed: false,
                ..order(&stage, 0.35)
            };
            let mut before = built(&stage);
            let number = fly(&stage, order, None, 1.);
            let (mut heard, mut shown, mut rows) =
                (Vec::new(), Vec::new(), std::collections::HashSet::new());
            for tick in 1..25 {
                heard.extend(frame(&mut stage, 1. + f64::from(tick) / 60.));
                shown.push(stage.offset("list"));
                let now = built(&stage);
                rows.extend(now.difference(&before).copied());
                before = now;
            }
            assert!(
                shown.iter().all(|offset| (offset - target).abs() <= 200.),
                "{shown:?}"
            );
            assert!(
                shown.is_sorted_by(|a, b| if from < target { a <= b } else { a >= b }),
                "{shown:?}"
            );
            shown.dedup();
            assert!(
                shown.len() > 5 && rows.len() < 80,
                "{} {}",
                shown.len(),
                rows.len()
            );
            assert_eq!(heard, [(number, true)]);
            assert_eq!(stage.offset("list"), target);
            assert!(crate::free(stage.id));
        }
    }

    #[test]
    fn rows_measured_on_the_way_do_not_end_the_jump() {
        let mut stage = tall(2000, "20 + row % 7 * 9", 30_000.);
        let number = fly(
            &stage,
            Order {
                target: 0.,
                timed: false,
                ..order(&stage, 0.35)
            },
            None,
            1.,
        );
        let (mut heard, mut shown) = (Vec::new(), Vec::new());
        for tick in 1..25 {
            heard.extend(frame(&mut stage, 1. + f64::from(tick) / 60.));
            shown.push(stage.offset("list"));
        }
        assert!(shown.is_sorted_by(|a, b| a >= b), "{shown:?}");
        shown.dedup();
        assert!(shown.len() > 5);
        assert_eq!((heard, stage.offset("list")), (vec![(number, true)], 0.));
        assert!(crate::free(stage.id));
    }

    #[test]
    fn a_page_nobody_draws_lands_once_the_time_is_over() {
        let (mut stage, order) = list();
        let number = fly(&stage, order, None, 1.);
        assert_eq!(place(&mut stage, 1.4, None), []);
        assert_eq!(stage.offset("list"), 100.);
        assert_eq!(place(&mut stage, 2.05, None), [(number, true)]);
        assert_eq!(stage.offset("list"), 300.);
        assert_eq!(place(&mut stage, 2.1, None), []);
        assert!(crate::free(stage.id));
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
            duration: None,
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
    fn scroll_jump_query_validates_inputs_and_handles_landing() {
        let (stage, order) = list();
        let bad = crate::page::queries::query(stage.id, &[Input::Text("scrollJump")]);
        assert_eq!(bad, None);
        let decided = super::test_decide(Order { layer: true, ..order }, None);
        assert!(decided.accepted && decided.ticket.number != 0);
        let installed = install(decided.ticket, 100., 300., 1040., 2., 0.);
        assert!(installed.active && !installed.apply && installed.displacement == 200.);
        assert!(!test_landed(decided.ticket, f64::NAN, 1040.));
        let second = super::test_decide(Order { layer: true, ..order }, None);
        assert!(install(second.ticket, 100., 300., 1040., 2., 0.).active);
        assert!(test_landed(second.ticket, 300., 1040.));
        assert!(!test_landed(second.ticket, 300., 1040.));
        assert!(!super::test_decide(order, Some(Input::Null)).accepted);
        assert!(crate::free(stage.id));
    }

    const FEED: &str = r##"
        state ids = range(0, 400)
        state tick = 0
        ZStack(alignment: .topLeading) {
            ScrollView {
                List(spacing: 0) {
                    for i in ids key i {
                        Rect().fill(i % 2 == 0 ? "#3366cc" : "#66cc33").frame(height: 40).fillWidth().onTap { tick = i }.id("row_\(i)")
                    }
                }.fillWidth()
            }.fillWidth().fillHeight().id("feed")
            Text("tick \(tick)").id("tick")
        }.fillWidth().fillHeight()
    "##;

    #[test]
    fn a_mac_jump_can_land_on_the_display_link_before_the_next_render() {
        use crate::page::queries::query;
        use Input::{Bool, Double, Int, List, Null, Text};
        let mut stage = Stage::ready_raw(r#"ScrollView { Rect().frame(width: 200, height: 2400) }.id("list")"#);
        stage.on_mac = true;
        stage.draw(1., &[]);
        let jump = [Int(400), Double(0.4), Int(1), Null, Null];
        assert_eq!(query(stage.id, &[Text("scrollFlight"), Text("list"), List(&jump), Bool(true), Bool(false)]).unwrap(), [1]);
        stage.draw(2., &[]);
        assert_eq!(crate::page::advance_display(stage.id, 2.5), Some(true));
        assert_eq!(stage.offset("list"), 400.);
        let reply = query(stage.id, &[Text("scrollView"), Null, Bool(true)]).unwrap();
        assert_eq!(reply[0] & 6, 6);
        assert_eq!(frame(&mut stage, 2.6), [(1, true)]);
        assert!(frame(&mut stage, 2.7).is_empty());
    }

    #[test]
    fn mac_page_jump_targets_a_scroll_that_just_appeared() {
        use Input::{Bool, Int, List, Null, Text};
        let mut stage = Stage::open(r#"
            state shown = false
            ZStack { if shown { ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight().id("feed") } }
        "#);
        stage.size = [200., 120.];
        stage.draw(0., &[]);
        assert!(stage.page(|live| live.page.named_instance("feed")).is_none());
        stage.draw(0., &[("shown", Bool(true))]);
        let order = [Int(200), Int(0), Int(1), Null, Null];
        let request = [Text("scrollFlight"), Text("feed"), List(&order), Bool(true), Bool(false)];
        assert_eq!(crate::page::queries::query(stage.id, &request), Some(vec![2]));
        frame(&mut stage, 0.);
        assert_eq!(stage.offset("feed"), 200.);
    }

    #[test]
    fn mac_page_jump_hits_the_moving_row_and_replaces_the_track() {
        use crate::page::queries::query;
        use Input::{Bool, Int, List, Null, Text};
        let mut stage = Stage::open_document(FEED, crate::page::motion_tests::compiled(FEED), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let id = stage.id;
        let line = [0., 0., 1., 1.].map(Input::Double);
        let jump = |target, duration| {
            let order = [Int(target), Int(duration), Int(1), List(&line), Null];
            query(id, &[Text("scrollFlight"), Text("feed"), List(&order), Bool(true), Bool(false)]).unwrap()
        };
        assert_eq!(jump(3200, 10), [1]);
        frame(&mut stage, 1.);
        assert_eq!(goal(&stage, "feed"), Some(3200.));
        let hit = query(id, &[Text("tap"), Int(100), Int(20), Bool(true)]).unwrap();
        assert_eq!(Reply(&hit).text(), "row_70");
        let before = stage.offset("feed");
        assert_eq!(jump(3000, 10), [1]);
        frame(&mut stage, 1.);
        crate::page::stage::within(stage.offset("feed"), before, 2.);
        assert_eq!(jump(0, 0), [2]);
        assert_eq!(goal(&stage, "feed"), None);
    }

    #[test]
    fn mac_page_jump_is_superseded_by_an_instant_move_through_the_next_updates() {
        use Input::{Bool, Double, Int, List, Null, Text};
        let mut stage = Stage::open_document(FEED, crate::page::motion_tests::compiled(FEED), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let id = stage.id;
        let jump = |target, duration| {
            let order = [Int(target), Double(duration), Int(1), Null, Null];
            let request = [Text("scrollFlight"), Text("feed"), List(&order), Bool(true), Bool(false)];
            crate::page::queries::query(id, &request).unwrap()
        };
        assert_eq!(jump(3000, 0.4), [1]);
        frame(&mut stage, 1.);
        frame(&mut stage, 1.1);
        assert_eq!(goal(&stage, "feed"), Some(3000.));
        assert_eq!(jump(600, 0.), [2]);
        frame(&mut stage, 1.1);
        assert_eq!(stage.offset("feed"), 600.);
        stage.draw(1.1, &[("tick", Int(1))]);
        assert_eq!(stage.offset("feed"), 600.);
        frame(&mut stage, 1.6);
        stage.draw(1.6, &[("tick", Int(2))]);
        assert_eq!(stage.offset("feed"), 600.);
    }

    #[test]
    fn feed_jump_keeps_its_deadline_through_one_or_many_updates() {
        use Input::{Double, Int, List, Null, Text};
        for (ticks, interval, end) in [(9, 0.03, 0.301), (1, 0.08, 0.4)] {
            let mut stage = Stage::open_document(FEED, crate::page::motion_tests::compiled(FEED), 0);
            stage.size = [300., 400.];
            stage.draw(0., &[]);
            let owner = Int(stage.identity("feed") as i64);
            let order = [Double(3000.), Double(0.3), Double(1.), Null, Null];
            let request = [Text("scrollFlight"), owner, List(&order)];
            assert_eq!(crate::page::queries::query(stage.id, &request), Some(vec![1]));
            frame(&mut stage, 1.);
            for tick in 1..=ticks {
                let now = 1. + interval * tick as f64;
                frame(&mut stage, now);
                stage.draw(now, &[("tick", Int(tick))]);
                assert_eq!(goal(&stage, "feed"), Some(3000.));
            }
            frame(&mut stage, 1. + end);
            assert_eq!(goal(&stage, "feed"), None);
            assert_eq!(stage.offset("feed"), 3000.);
        }
    }

    #[test]
    fn a_held_history_arrival_slides_to_the_new_bottom_from_the_previous_offset() {
        use crate::page::stage::within;
        use loom_runtime::{model::SlotId, session::ListOp};
        use Input::{Bool, Double, Int, List, Null, Record, Text};
        let mut stage = Stage::open(r##"state rows = []
            ScrollView(anchor: .bottom) {
                List(spacing: 0) {
                    for row in rows key row.k {
                        Rect().fill("#3366cc").frame(height: row.h).fillWidth().id("m\(row.k)")
                    }.rowHeight(row.h)
                }
            }.fillWidth().fillHeight().id("history")"##);
        stage.size = [300., 400.];
        stage.on_mac = true;
        stage.page(|live| live.page.set_structural_animation(0.2));
        let fields: Vec<_> = (1..=40).map(|k| [("k", Int(k)), ("h", Double(50.))]).collect();
        let rows: Vec<_> = fields.iter().map(|row| Record(row)).collect();
        stage.draw(1., &[("rows", List(&rows))]);
        let history = stage.element("history");
        let instance = stage.instance("history");
        let limit = |stage: &Stage| stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.max_offset(history));
        let before = stage.offset("history");
        within(before, limit(&stage), 0.5);
        stage.page(|live| {
            let page = &mut live.page;
            let (_, index, y) = page.snapshot().unwrap().layout.held_row_in_view(history, 0.).unwrap();
            page.hold_row(Some(instance), Some(Int(index as i64 + 1)), y, false).unwrap();
            page.set_structural_animation(0.);
            let record = Record(&[("k", Int(41)), ("h", Double(70.))]);
            let insert = ListOp::Insert { at: 40, record };
            assert!(page.with_session(|s| s.apply_list_ops(SlotId(0), None, &[insert])).unwrap());
        });
        stage.draw(1., &[]);
        stage.page(|live| {
            live.page.set_structural_animation(0.2);
            live.page.release_row("history");
        });
        let target = limit(&stage);
        let ease_out = [0., 0., 0.58, 1.].map(Double);
        let order = [Double(target), Double(0.2), Double(1.), List(&ease_out), Null];
        let request = [Text("scrollFlight"), Text("history"), List(&order), Bool(true), Bool(false)];
        assert_eq!(crate::page::queries::query(stage.id, &request), Some(vec![1]));
        let shown = stage.offset("history");
        within(shown, before, 0.5);
        within(goal(&stage, "history").unwrap(), target, 0.5);
        within(target - shown, 70., 0.5);
        for tick in 1..=3 {
            frame(&mut stage, 1. + f64::from(tick) * 0.02);
        }
        let later = stage.offset("history");
        within(goal(&stage, "history").unwrap(), target, 0.5);
        assert!(later > shown);
        assert!(target - later > 1.);
    }

    #[test]
    fn feed_jump_follows_the_new_bottom_without_moving_its_deadline() {
        use Input::{Double, Int, List, Null, Text};
        let mut stage = Stage::open_document(FEED, crate::page::motion_tests::compiled(FEED), 0);
        stage.size = [300., 400.];
        stage.draw(0., &[]);
        let owner = Int(stage.identity("feed") as i64);
        let feed = stage.element("feed");
        let limit = |stage: &Stage| stage.page(|live| live.page.snapshot().unwrap().layout.layout.tree.max_offset(feed));
        let line = [0., 0., 1., 1.].map(Double);
        let order = [Double(limit(&stage)), Double(2.), Double(1.), List(&line), Null];
        let request = [Text("scrollFlight"), owner, List(&order)];
        assert_eq!(crate::page::queries::query(stage.id, &request), Some(vec![1]));
        frame(&mut stage, 1.);
        let before = stage.offset("feed");
        stage.draw(1., &[("ids", List(&numbers(0..401)))]);
        let bottom = limit(&stage);
        assert_eq!(goal(&stage, "feed"), Some(bottom));
        crate::page::stage::within(stage.offset("feed"), before, 10.);
        frame(&mut stage, 3.001);
        assert_eq!(goal(&stage, "feed"), None);
        assert_eq!(stage.offset("feed"), bottom);
    }
}
