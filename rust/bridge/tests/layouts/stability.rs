use super::*;
use loom_runtime::{
    layout::request::{Aim, ScrollRequest},
    page::Scroll,
    session::Event,
};

impl SplitMix {
    fn seeded(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(0x1234_5678))
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len())]
    }

    fn between(&mut self, start: usize, end: usize) -> usize {
        start + self.below(end - start + 1)
    }

    fn region(&mut self, first: usize, end: usize, count: usize) -> usize {
        match self.below(4) {
            0 => self.between(0, first),
            1 => self.between(first, end),
            2 => self.between(end, count),
            _ => self.between(0, count),
        }
    }

    fn new_row(&mut self, next: &mut i64, sticky: f64) -> Row {
        let height = self.pick(&[22., 30., 44., 44., 44., 60., 90., 130., 0., 37.5]);
        *next += 1;
        Row { id: *next, height, sticky: self.unit() < sticky, tint: self.below(2) }
    }
}

struct Row {
    id: i64,
    height: f64,
    sticky: bool,
    tint: usize,
}

fn publish(view: &mut View, items: &[Row], animated: bool, held: bool) {
    let scroll = view.first(Kind::Scroll);
    let offset = view.offset(scroll)[1];
    let limit = view.furthest(scroll);
    let bottom = view.tree().anchors_bottom(scroll);
    let edge = if bottom { view.tree().sticks_to_bottom(scroll) } else { offset <= 0.5 };
    let moving = view.page.snapshot().unwrap().layout.scroll_goal(scroll).is_some();
    let rows = view.element(view.lists()[0]);
    let origin = view.frame(rows)[1] - offset;
    let snap = view.page.snapshot().unwrap();
    let pinned = snap.layout.header_at(rows, snap.viewport, offset).filter(|h| h.1 > 0.).map(|h| h.0);
    let candidates: Vec<_> = view
        .session()
        .instances()
        .iter()
        .filter_map(|row| {
            let model::Value::Int(key) = row.row_key? else { return None };
            let index = row.row_index? as usize;
            let state = view.tree().rows(rows);
            let y = state.offsets[index] + origin;
            let height = state.heights[index];
            if pinned == row.row_index || height <= 0.5 || y + height <= 0.5 || y >= 600. {
                return None;
            }
            Some((items.iter().position(|r| r.id == key)?, y))
        })
        .collect();
    let fields: Vec<_> = items
        .iter()
        .map(|row| {
            [
                ("id", Input::Int(row.id)),
                ("h", Input::Double(row.height)),
                ("s", Input::Bool(row.sticky)),
                ("c", Input::Text(if row.tint % 2 == 0 { "#3366cc" } else { "#66cc33" })),
            ]
        })
        .collect();
    let rows: Vec<_> = fields.iter().map(|r| Input::Record(r)).collect();
    view.page.set_structural_animation(if animated { 0.2 } else { 0. });
    view.page.step(&[Event::Set(model::SlotId(0), Input::List(&rows))], &[], view.surface, &mut view.letters).unwrap();
    if moving || held || offset < 0. || offset > limit {
        return;
    }
    let scroll = view.first(Kind::Scroll);
    let after = view.offset(scroll)[1];
    if edge {
        let goal = if bottom { view.furthest(scroll) } else { 0. };
        assert!((after - goal).abs() <= 0.5, "offset {after} expected edge {goal}");
        return;
    }
    let mut lengths = vec![1; candidates.len()];
    for i in (0..lengths.len()).rev() {
        for j in i + 1..lengths.len() {
            if candidates[j].0 > candidates[i].0 {
                lengths[i] = lengths[i].max(lengths[j] + 1);
            }
        }
    }
    if let Some(best) = lengths.iter().max() {
        let (i, y) = candidates[lengths.iter().position(|len| len == best).unwrap()];
        let target = view.frame(view.element(view.lists()[0]))[1] + view.geometry().offsets[i] - y;
        if (-0.01..=view.furthest(scroll) + 0.01).contains(&target) {
            assert!(
                (after - target).abs() <= 0.500001,
                "anchor row {i} at {after}, expected {target} at {} candidates {candidates:?} before {offset} limit {limit}",
                view.surface.now
            );
        }
    }
}

fn visible(view: &View, items: &[Row]) -> Vec<(usize, f64)> {
    let positions = view.tops();
    items
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let y = *positions.get(&format!("r{}", row.id))?;
            (row.height >= 0.5 && y + row.height > 0.5 && y < 599.5).then_some((i, y))
        })
        .collect()
}

fn check_rows(view: &View, items: &[Row], spacing: usize, label: &str) {
    let state = view.geometry();
    assert_eq!(state.elements.len(), items.len(), "{label}");
    let scroll = view.first(Kind::Scroll);
    let offset = view.offset(scroll)[1];
    let list = view.element(view.lists()[0]);
    let snapshot = view.page.snapshot().unwrap();
    let origin = view.frame(list)[1] - offset;
    let header = snapshot.layout.header_at(list, snapshot.viewport, offset);
    let fills: std::collections::HashSet<_> = snapshot
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .filter_map(|command| matches!(command.step, loom_runtime::display::Step::Fill { .. }).then_some(command.element))
        .collect();
    let mut next = 0.;
    for (i, row) in items.iter().enumerate() {
        let y = state.offsets[i];
        assert!((y - next).abs() <= 0.01, "{label} row {i} at {y}, expected {next}");
        next += known(state.heights[i], state.estimate) + spacing as f64;
        if state.elements[i] == NIL {
            if loom_runtime::layout::rows::is_measured(state.heights[i]) && row.height > 0.5 {
                assert!(origin + y >= 599.5 || origin + y + row.height <= 0.5, "{label} missing row {i}");
            }
            continue;
        }
        let at = view.children(state.elements[i])[0];
        let frame = view.frame(at);
        if origin + y < 599.5 && origin + y + row.height > 0.5 && row.height > 0.5 && !snapshot.moves_on {
            assert!(fills.contains(&at), "{label} row {i} missing its fill");
        }
        assert_eq!(frame[3], row.height, "{label} height of {i}");
        assert!((frame[1] - y).abs() <= 0.01, "{label} row {i} at {} instead of {y}", frame[1]);
        if let Some((pinned, shift, _)) = header
            && pinned as usize == i
        {
            assert!(row.sticky, "{label} pinned {i}");
            let following = (i + 1..items.len()).find(|&j| items[j].sticky);
            let limit = following.map_or(state.total, |j| state.offsets[j]);
            let expected = (-origin).min(limit - row.height).max(y);
            assert!((y + shift - expected).abs() <= 0.500001, "{label} pinned {i} at {} expected {expected}", y + shift);
        }
    }
}

fn step(view: &mut View, frames: usize) {
    for _ in 0..frames {
        view.surface.now += 1. / 120.;
        if view.page.snapshot().unwrap().moves_on {
            view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
        }
    }
}

fn pan(view: &mut View, items: &[Row], distance: f64, label: &str) {
    let before = visible(view, items);
    let instance = view.page.scroll_instance(Some("feed")).unwrap();
    view.page.step(&[], &[Scroll { instance, distance }], view.surface, &mut view.letters).unwrap();
    let scroll = view.first(Kind::Scroll);
    let y = view.offset(scroll)[1];
    if y > 0.01 && y < view.furthest(scroll) - 0.01 {
        for (i, place) in visible(view, items) {
            if let Some((_, start)) = before.iter().find(|(j, _)| *j == i)
                && !items[i].sticky
            {
                assert!((place - start + distance).abs() <= 0.500001, "{label} pan {distance} row {i} {start} -> {place}");
            }
        }
    }
}

fn edit(view: &mut View, items: &mut Vec<Row>, rng: &mut SplitMix, next: &mut i64, kind: usize, animated: bool, held: Option<i64>) {
    let seen = visible(view, items);
    let n = items.len();
    let (first, end) = (seen.first().map_or(0, |r| r.0), seen.last().map_or(0, |r| r.0 + 1));
    let region = |rng: &mut SplitMix| rng.region(first, end, n);
    match kind {
        0..=17 | 100 => {
            let at = region(rng);
            let count = if kind != 100 && rng.unit() < 0.2 { rng.between(2, 40) } else { 1 };
            items.splice(at..at, (0..count).map(|_| rng.new_row(next, if kind == 100 { 0. } else { 0.06 })));
        }
        18..=31 | 101 if n > 4 => {
            let at = region(rng).min(n - 1);
            if Some(items[at].id) == held {
                return;
            }
            let count = if kind != 101 && rng.unit() < 0.2 { rng.between(2, 20) } else { 1 };
            items.drain(at..n.min(at + count));
        }
        32..=37 if n > 2 => {
            let row = items.remove(region(rng).min(n - 1));
            items.insert(region(rng).min(n - 1), row);
        }
        38..=55 | 102 if n > 0 => {
            let count = if kind != 102 && rng.unit() < 0.3 { rng.between(2, if held.is_some() { 10 } else { 8 }) } else { 1 };
            let picks: Vec<_> = (0..count).map(|_| region(rng).min(n - 1)).collect();
            for i in picks {
                let heights = [0., 22., 30., 44., 60., 90., 130., 200., 51.5, 300.];
                let h =
                    if kind == 102 { rng.pick(&[22., 44., 90., 150.]) } else { rng.pick(&heights[..if held.is_some() { 10 } else { 9 }]) };
                if Some(items[i].id) != held {
                    items[i].height = h
                }
            }
        }
        56..=59 => {
            for item in &mut *items {
                item.tint += 1
            }
        }
        _ => return,
    }
    publish(view, items, animated, held.is_some());
}

fn mid_gesture(view: &mut View, items: &mut Vec<Row>, rng: &mut SplitMix, next: &mut i64) {
    let animated = rng.unit() < 0.75;
    let kind = 100 + rng.below(3);
    edit(view, items, rng, next, kind, animated, None);
}

fn bottom(view: &mut View) {
    let aim = Aim::Offset(view.furthest(view.first(Kind::Scroll)));
    view.page.request_scroll(ScrollRequest { id: "feed".into(), aim, animated: true, duration: None });
    view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
}

fn stream(kind: &str, seed: u64, steps: usize) {
    let mut rng = SplitMix::seeded(seed);
    let (chat, spacing, count, sticky) = match kind {
        "top" => (false, [0, 0, 4][seed as usize % 3], rng.below(401), seed % 4 == 0),
        "chat" => (true, 4 * (seed as usize % 2), rng.below(201), false),
        "open" => (seed % 2 == 1, 4 * (seed as usize / 2 % 2), rng.between(20, 600), false),
        "aichat" => (true, 0, rng.between(3, 60), false),
        _ => (seed % 2 == 1, 0, rng.between(20, 300), kind == "elastic-responsive" && seed % 3 == 0),
    };
    let mut items: Vec<_> = (0..count)
        .map(|i| Row {
            id: i as i64 + 1,
            height: rng.pick(&[22., 30., 44., 44., 60., 90., 0., 37.5]),
            sticky: rng.unit() < if sticky { 0.1 } else { 0. },
            tint: i % 2,
        })
        .collect();
    let mut next = count as i64;
    let anchor = if chat { "(anchor: .bottom)" } else { "" };
    let source = format!(
        r##"state items = []
ScrollView{anchor} {{
    List(spacing: {spacing}) {{
        for item in items key item.id {{
            if item.s {{
                Rect().fill("#808080").frame(height: item.h).fillWidth().id("r\(item.id)").sticky()
            }} else {{
                Rect().fill(item.c).frame(height: item.h).fillWidth().id("r\(item.id)")
            }}
        }}
    }}
}}.id("feed")"##
    );
    let mut view = View::new(&source, &[], Opening { size: [400., 600.], ..CHAT });
    view.surface.now = 1000.;
    let mut held = None;
    if kind == "open" {
        let id = rng.pick(&items.iter().filter(|r| r.height > 0.).map(|r| r.id).collect::<Vec<_>>());
        let y = rng.below(521) as f64;
        view.page.hold_row(view.page.scroll_instance(Some("feed")), Some(Input::Int(id)), y, false).unwrap();
        held = Some((id, y));
    }
    publish(&mut view, &items, true, held.is_some());
    let mut streaming = None;
    let mut typing = None;
    let mut extras = vec![];
    for turn in 0..=steps {
        let label = format!("{kind} seed {seed} turn {turn}");
        check_rows(&view, &items, spacing, &label);
        if let Some((id, y)) = &mut held {
            let scroll = view.first(Kind::Scroll);
            let offset = view.offset(scroll)[1];
            let i = items.iter().position(|r| r.id == *id).unwrap();
            let origin = view.frame(view.element(view.lists()[0]))[1];
            let place = origin + view.geometry().offsets[i] - offset;
            if (-0.01..=view.furthest(scroll) + 0.01).contains(&(offset + place - *y)) {
                assert!((place - *y).abs() <= 0.500001, "{label} held {id} at {place}, expected {y}");
                assert_ne!(view.geometry().elements[i], NIL, "{label}");
            } else {
                *y = place;
            }
        }
        if turn == steps {
            break;
        }
        let wait = match kind {
            "top" | "chat" => {
                let animated = rng.unit() < 0.75;
                let action = rng.below(100);
                match action {
                    0..=59 => edit(&mut view, &mut items, &mut rng, &mut next, action, animated, None),
                    60..=62 => {
                        view.surface.viewport.width = rng.pick(&[320., 400., 480., 360.]);
                        view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
                    }
                    63..=74 => {
                        let dy = rng.below(181) as f64 - 90. + if rng.unit() < 0.3 { 0.5 } else { 0. };
                        pan(&mut view, &items, dy, &label);
                    }
                    75..=82 => {
                        let mut velocity = rng.below(12001) as f64 - 6000.;
                        for _ in 0..rng.between(10, 90) {
                            pan(&mut view, &items, velocity / 120., &label);
                            velocity *= 0.95;
                            if rng.unit() < 0.12 {
                                mid_gesture(&mut view, &mut items, &mut rng, &mut next)
                            }
                            step(&mut view, 1);
                        }
                    }
                    83..=86 if !items.is_empty() => {
                        let id = items[rng.below(items.len())].id;
                        view.page.reveal_row(&format!("r{id}"), 1., true, false);
                        view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
                    }
                    83..=86 => continue,
                    87..=89 => bottom(&mut view),
                    _ => {
                        for _ in 0..rng.below(4) {
                            mid_gesture(&mut view, &mut items, &mut rng, &mut next)
                        }
                    }
                }
                40
            }
            "open" => {
                let animated = rng.unit() < 0.6;
                let id = held.map(|(id, _)| id);
                match rng.below(100) {
                    0..=54 => edit(&mut view, &mut items, &mut rng, &mut next, 38, animated, id),
                    55..=74 => {
                        let page: Vec<_> = (0..rng.between(10, 60)).map(|_| rng.new_row(&mut next, 0.)).collect();
                        let at = if rng.unit() < 0.5 { 0 } else { items.len() };
                        items.splice(at..at, page);
                        publish(&mut view, &items, animated, held.is_some());
                    }
                    75..=84 => edit(&mut view, &mut items, &mut rng, &mut next, 101, animated, id),
                    _ => {}
                }
                30
            }
            "aichat" => {
                let animated = rng.unit() < 0.9;
                let action = rng.below(100);
                match action {
                    0..=39 if streaming.is_some() => {
                        items.iter_mut().find(|r| Some(r.id) == streaming).unwrap().height += rng.between(4, 48) as f64
                    }
                    40..=47 if typing.is_some() => {
                        items.retain(|r| Some(r.id) != typing);
                        typing = None;
                    }
                    48..=57 if !extras.is_empty() && rng.unit() < 0.4 => {
                        let id = extras.remove(0);
                        items.retain(|r| r.id != id);
                    }
                    48..=57 if !extras.is_empty() && rng.unit() < 0.5 => {
                        items.iter_mut().find(|r| Some(&r.id) == extras.last()).unwrap().height = rng.pick(&[80., 160., 240., 60.]);
                    }
                    0..=63 => {
                        next += 1;
                        let mut at = items.len();
                        let height = match action {
                            0..=39 => {
                                streaming = Some(next);
                                22.
                            }
                            40..=47 => {
                                typing = Some(next);
                                30.
                            }
                            48..=57 => {
                                extras.push(next);
                                let h = rng.pick(&[90., 140., 200.]);
                                at = at.saturating_sub(rng.below(3));
                                h
                            }
                            _ => {
                                streaming = None;
                                rng.pick(&[44., 60., 90.])
                            }
                        };
                        items.insert(at, Row { id: next, height, sticky: false, tint: 0 });
                    }
                    64..=71 => bottom(&mut view),
                    72..=81 => pan(&mut view, &items, rng.below(221) as f64 - 160., &label),
                    82..=85 => {
                        items.splice(0..0, (0..rng.between(5, 30)).map(|_| rng.new_row(&mut next, 0.)));
                    }
                    _ => {}
                }
                if action < 64 || (82..86).contains(&action) {
                    publish(&mut view, &items, animated, held.is_some())
                }
                step(&mut view, rng.below(37));
                continue;
            }
            _ => {
                match rng.below(100) {
                    0..=24 => {
                        let distance = rng.between(10, 120) as f64;
                        let top = rng.unit() < if chat { 0.3 } else { 0.6 };
                        let scroll = view.first(Kind::Scroll);
                        let edge = if top { 0. } else { view.furthest(scroll) };
                        let to_edge = edge - view.offset(scroll)[1];
                        pan(&mut view, &items, to_edge, &label);
                        step(&mut view, 1);
                        for k in 1..=4 {
                            let scroll = view.first(Kind::Scroll);
                            let d = distance * k as f64 / 4.;
                            let y = if top { -d } else { view.furthest(scroll) + d };
                            view.scroll(scroll, [0., y], true);
                            view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
                            assert!(
                                (view.offset(scroll)[1] - y).abs() <= 0.01,
                                "{label} offset {} expected {y} limit {}",
                                view.offset(scroll)[1],
                                view.furthest(scroll)
                            );
                        }
                        for _ in 0..rng.below(7) {
                            mid_gesture(&mut view, &mut items, &mut rng, &mut next);
                            step(&mut view, rng.below(5));
                        }
                        for left in (1..=rng.between(4, 20)).rev() {
                            let scroll = view.first(Kind::Scroll);
                            let start = view.offset(scroll)[1];
                            let end = start.clamp(0., view.furthest(scroll));
                            let pull = (start - end) * (1. - 1. / left as f64).powi(3);
                            let y = end + pull;
                            let limit = view.furthest(scroll);
                            view.scroll(scroll, [0., y], true);
                            view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
                            let expected = if pull > 0. && pull <= 0.5 {
                                view.furthest(scroll)
                            } else if pull > 0. {
                                view.furthest(scroll) + pull
                            } else {
                                y
                            };
                            assert!(
                                (view.offset(scroll)[1] - expected).abs() <= 0.01,
                                "{label} offset {} expected {expected} from {start} to {y} limit {limit} became {}",
                                view.offset(scroll)[1],
                                view.furthest(scroll)
                            );
                            if rng.unit() < 0.15 {
                                mid_gesture(&mut view, &mut items, &mut rng, &mut next)
                            }
                            step(&mut view, 1);
                        }
                    }
                    25..=69 => mid_gesture(&mut view, &mut items, &mut rng, &mut next),
                    _ => pan(&mut view, &items, rng.below(181) as f64 - 90., &label),
                }
                20
            }
        };
        if rng.unit() >= 0.3 {
            step(&mut view, rng.between(1, wait))
        }
    }
    step(&mut view, 40);
    check_rows(&view, &items, spacing, kind);
}

#[test]
fn keyed_rows_survive_seeded_edits_and_scrolls() {
    let number = |name, default| std::env::var(name).ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(default);
    let start = number("LIST_FUZZ_SEED", 1);
    for kind in ["elastic", "open", "elastic-responsive", "aichat", "top", "chat"] {
        for seed in start..start + number("LIST_FUZZ_SEEDS", 6) {
            stream(kind, seed, number("LIST_FUZZ_STEPS", 120) as usize);
        }
    }
}

#[test]
fn keyed_row_regressions() {
    for (kind, steps, seeds) in [
        ("top", 60, &[288, 398, 488, 700, 560, 1025, 952, 1360, 1425, 841, 2090, 2152, 2318, 1669, 678][..]),
        ("elastic", 60, &[161, 185]),
        ("chat", 60, &[1512, 1739, 1829, 204]),
        ("top", 120, &[30028, 30029, 30064, 40021, 40024, 40088, 30099, 40103, 50054, 50072, 60004]),
        ("chat", 120, &[30014, 30027, 40003, 40025, 30074, 50024, 50053, 50077, 50097, 60034]),
        ("elastic", 120, &[40054]),
        ("top", 100, &[3, 4, 1, 12, 16, 13]),
        ("chat", 100, &[19, 5]),
    ] {
        for &seed in seeds {
            stream(kind, seed, steps)
        }
    }
}

const SECTIONS: &str = include_str!("../../../../Tests/Fixtures/section-scroll.loom");
const VARIABLE: &str = include_str!("../../../../Tests/Fixtures/section-scroll-variable.loom");

fn update(view: &mut View, now: f64, tick: Option<i64>) {
    view.surface.now = now;
    if let Some(tick) = tick {
        view.set("tick", tick);
    }
    for _ in 0..9 {
        let frame = view.page.step(&[], &[], view.surface, &mut view.letters).unwrap();
        let session = frame.session;
        let told = session.effects().iter().find_map(|effect| {
            if let loom_runtime::host::Effect::Emit { name, args, .. } = effect
                && session.values().string(*name).unwrap() == "section"
            {
                return Some(session.values().text(args[0]).unwrap().parse::<i64>().unwrap());
            }
            None
        });
        let Some(section) = told else { return };
        view.set("told", section);
    }
    panic!("an offset change did not settle in fewer than ten updates");
}

fn jump(view: &mut View, now: f64, y: f64, animated: bool) {
    update(view, now, None);
    let owner = view.identity(view.named("feed"));
    if animated {
        let (shown, viewport, limit) = view.page.scroll_room(owner).unwrap();
        let order = loom_runtime::layout::navigation::Order {
            page: 1, owner: owner.0, old: shown, presented: shown, target: y,
            viewport, limit, duration: 1., animated: true, ..Default::default()
        };
        let decision = view.page.request_navigation(order, None);
        assert!(decision.accepted);
        if decision.ticket.number != 0 && !decision.join {
            view.page.place_navigation(decision.ticket, shown, decision.target, limit, 1., 0.);
        }
    } else {
        view.page.interrupt_scroll(owner, false).unwrap();
        view.page.release_row("feed");
        view.page.request_scroll(ScrollRequest {
            id: "feed".into(), aim: Aim::Offset(y), animated: false, duration: None,
        });
    }
    update(view, now, None);
}

#[test]
fn section_offsets_emit_once_during_a_flight() {
    let mut view = View::new(SECTIONS, &[], Opening { size: [300., 400.], ..CHAT });
    let mut labels = vec![];
    for (i, target) in [8000, 900, 5200].into_iter().enumerate() {
        let start = (i * 10 + 1) as f64;
        jump(&mut view, start, target as f64, true);
        update(&mut view, start + 0.1, Some(i as i64 + 1));
        let (goal, _) = view.page.scroll_landing(view.identity(view.named("feed"))).unwrap();
        assert!((goal - target as f64).abs() <= 0.5);
        labels.push(view.property_of("label"));
    }
    assert_eq!(labels, ["tick 1 section 8 told 8", "tick 2 section 0 told 0", "tick 3 section 5 told 5"]);
    assert_eq!(view.value("seen"), list([8, 0, 5].map(Value::Int)));
}

#[test]
fn section_offsets_after_twenty_seeded_flights_match_instant_changes() {
    let mut rng = SplitMix::seeded(7);
    let open = || View::new(SECTIONS, &[], Opening { size: [300., 400.], ..CHAT });
    let (mut flying, mut still) = (open(), open());
    let mut differences = Vec::new();
    for i in 0..20 {
        let start = (i * 10 + 1) as f64;
        let target = rng.between(0, 15_600) as f64;
        let mut moments: Vec<_> = (0..rng.between(1, 3)).map(|_| rng.unit()).collect();
        moments.sort_by(f64::total_cmp);
        jump(&mut flying, start, target, true);
        for (change, moment) in moments.iter().enumerate() {
            update(&mut flying, start + moment, Some(i * 10 + change as i64));
        }
        update(&mut flying, start + 2., None);
        assert!(flying.page.scroll_landing(flying.identity(flying.named("feed"))).is_none());
        jump(&mut still, start, target, false);
        update(&mut still, start + 2., Some(i * 10 + moments.len() as i64 - 1));
        for key in ["tick", "offset", "section", "seen", "told"] {
            if flying.value(key) != still.value(key) {
                differences.push((i, key));
            }
        }
        for name in ["feed", "tabs"] {
            assert_eq!(flying.visible(flying.named(name)), still.visible(still.named(name)), "jump {i}, {name}");
        }
        assert_eq!(flying.property_of("label"), still.property_of("label"));
    }
    assert!(differences.is_empty(), "{differences:?}");
}

#[test]
fn section_offsets_follow_corrections_to_the_estimated_row_height() {
    let mut view = View::new(VARIABLE, &[], Opening { size: [300., 400.], ..CHAT });
    let mut corrected = 0;
    for (i, target) in [1736., 4122., 9584., 6200.].into_iter().enumerate() {
        let start = (i * 10 + 1) as f64;
        jump(&mut view, start, target, i % 2 == 0);
        update(&mut view, start + 2., None);
        let actual = view.offset(view.named("feed"))[1];
        if actual != target { corrected += 1 }
        assert!((view.value("offset").text().parse::<f64>().unwrap() - actual).abs() <= 0.01);
        assert_eq!(view.property_of("label"), format!("section {}", (actual / 100.) as i64));
    }
    assert!(corrected > 0);
}

#[test]
fn unpinned_headers_return_to_their_own_row() {
    let source = include_str!("../../../../Tests/Fixtures/unpinned-header.loom");
    let mut view = View::new(source, &[], Opening { size: [400., 600.], ..CHAT });
    let items: Vec<_> = (0..200).map(|i| Row {
        id: i, height: if i % 10 == 0 { 30. } else { 44. }, sticky: i % 10 == 0, tint: 0,
    }).collect();
    publish(&mut view, &items, false, false);
    for (distance, pinned) in [(100., 0), (400., 10)] {
        let instance = view.page.scroll_instance(Some("feed")).unwrap();
        view.page.step(&[], &[Scroll { instance, distance }], view.surface, &mut view.letters).unwrap();
        let snap = view.page.snapshot().unwrap();
        let list = view.element(view.lists()[0]);
        let offset = view.offset(view.named("feed"))[1];
        let header = snap.layout.header_at(list, snap.viewport, offset).unwrap();
        assert_eq!(header.0, pinned);
        check_rows(&view, &items, 0, "unpinned header");
    }
}
