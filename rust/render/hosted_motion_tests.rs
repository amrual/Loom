use super::*;

#[path = "hosted_flight_tests.rs"]
mod flights;

const SMALL: [u32; 2] = [240, 120];
const ACTIVE: i64 = 512;
const RED: u32 = 0xc0_2020;
const GREEN: u32 = 0x20_a020;
const BLUE: u32 = 0x20_20c0;

#[derive(Clone, Copy)]
struct Shape {
    frame: [f64; 4],
    color: [f64; 3],
    opacity: f64,
    radius: f64,
}

fn shape(color: u32, x: f64, y: f64, width: f64, height: f64) -> Shape {
    let color = [16, 8, 0].map(|by| f64::from(color >> by & 255));
    Shape { frame: [x, y, width, height], color, opacity: 1., radius: 0. }
}

impl Shape {
    fn covers(self, [x, y]: [f64; 2]) -> f64 {
        let [left, top, width, height] = self.frame;
        let [across, down] = [(x, left, left + width), (y, top, top + height)].map(|(at, from, to)| {
            let (from, to) = (from.round(), to.round());
            (at - (from + to) / 2.).abs() - (to - from) / 2. + self.radius
        });
        let far = if self.radius > 0. && across.min(down) > 0. { across.hypot(down) } else { across.max(down) };
        (0.5 + self.radius - far).clamp(0., 1.) * self.opacity
    }
}

fn painted(shapes: &[Shape]) -> impl Iterator<Item = [f64; 3]> {
    let [width, height] = SMALL;
    (0..width * height).map(move |at| {
        let at = [at % width, at / width].map(|at| f64::from(at) + 0.5);
        shapes.iter().fold([255.; 3], |under, shape| {
            let share = shape.covers(at);
            std::array::from_fn(|n| under[n] + (shape.color[n] - under[n]) * share)
        })
    })
}

struct Act {
    wait: f64,
    act: fn(&mut Page),
    looks: Vec<Shape>,
}

fn after(wait: f64, act: fn(&mut Page), looks: impl Into<Vec<Shape>>) -> Act {
    Act { wait, act, looks: looks.into() }
}

impl Page {
    fn call(&mut self, handler: &str) {
        self.send(&[int(1), text(handler), list(&[])]);
        assert_eq!(self.changed, [0], "{handler}");
    }

    fn stop(&mut self, path: &[i64]) {
        self.observe(&[text("landMotions"), list(&[plain(path)])]);
        self.tick();
    }

    fn conceal(&mut self, paths: &[Vec<u8>]) {
        self.observe(&[text("conceal"), list(paths), list(&[])]);
        self.tick();
    }

    fn hold_row(&mut self, path: Option<&[i64]>) {
        let path = path.map_or(vec![0], plain);
        self.observe(&[text("hold"), path, num(self.now)]);
        self.tick();
    }

    fn pulse(&mut self, name: &str) {
        let signs = list(&[list(&[int(0), text(name), num(self.now)])]);
        let tick = [b"LPI1".to_vec(), list(&[num(self.now), signs])].concat();
        assert_eq!(loom_bridge::loom_page_advance(self.id, tick.as_ptr(), tick.len()).state, 0);
    }
}

fn plain(path: &[i64]) -> Vec<u8> {
    way(&path.iter().flat_map(|&node| [Some(node), Some(0), None]).collect::<Vec<_>>())
}

fn open(views: &str) -> Page {
    let source = format!(
        r##"
            state on = false
            on turn() {{ on = !on }}
            on timed() {{ withAnimation(0.4) {{ on = !on }} }}
            ZStack(alignment: .topLeading) {{ {views} }}.fillWidth().fillHeight().background("#ffffff")
        "##
    );
    let mut page = Page::open(&source, SMALL.map(f64::from));
    (page.flags, page.next) = (SHARP, 1.);
    page
}

fn compare(name: &str, views: &str, acts: &[Act]) {
    assert!(watch(name, || open(views), acts) > 2, "{name}");
}

fn watch(name: &str, open: impl Fn() -> Page, acts: &[Act]) -> usize {
    let _guard = exclusive();
    let mut seen = std::collections::HashSet::new();
    for count in 1..=acts.len() {
        let steps = acts[..count].iter().map(|&Act { wait, act, .. }| {
            Box::new(move |page: &mut Page| {
                page.next = page.now + wait;
                act(page);
            }) as Step
        });
        let shown = pixels(&play(open(), steps.collect()).1);
        assert_eq!(shown.dimensions(), SMALL.into());
        for (at, (shown, known)) in shown.pixels().zip(painted(&acts[count - 1].looks)).enumerate() {
            let [r, g, b, a] = shown.0;
            let near = [r, g, b].into_iter().zip(known).all(|(shown, known)| (f64::from(shown) - known).abs() <= 3.);
            assert!(near && a == 255, "{name}, step {count}, x {}, y {}: {shown:?} is not {known:?}", at % 240, at / 240);
        }
        seen.insert(shown.into_raw());
    }
    seen.len()
}

#[test]
fn a_stopped_view_stands_at_its_place_and_its_neighbour_goes_on() {
    let bar = |id: &str, y: i32| {
        format!(
            r##"ZStack(alignment: .topLeading) {{
                Rect().fill(on ? "#20a020" : "#c02020").frame(width: on ? 100 : 40, height: 30).offset(x: on ? 100 : 0).animation("linear", duration: 1).id("{id}")
            }}.offset(y: {y})"##
        )
    };
    let bars = |glass: f64, other: f64| {
        [(glass, 10.), (other, 60.)].map(|(share, y)| {
            let [from, to] = [RED, GREEN].map(|color| shape(color, 100. * share, y, 40. + 60. * share, 30.));
            Shape { color: std::array::from_fn(|n| from.color[n] + (to.color[n] - from.color[n]) * share), ..from }
        })
    };
    let acts = [
        after(0.01, |page| page.call("turn"), bars(0., 0.)),
        after(0.5, |_| (), bars(0.5, 0.5)),
        after(0.1, |page| page.stop(&[4, 1, 0]), bars(1., 0.6)),
        after(0.2, |_| (), bars(1., 0.8)),
        after(1., |page| page.call("turn"), bars(1., 1.)),
        after(0.5, |_| (), bars(0.5, 0.5)),
        after(0.6, |_| (), bars(0., 0.)),
    ];
    compare("bars", &(bar("glass", 10) + "\n" + &bar("other", 60)), &acts);
}

#[test]
fn stopped_keyframes_stay_at_their_end_until_they_change() {
    let views = r##"Rect().fill("#c02020").frame(width: 40, height: 40).keyframes(opacity: on ? [0.2, 0.6] : [0, 1], duration: 1, curve: "linear").id("glass")"##;
    let shown = |opacity| [Shape { opacity, ..shape(RED, 0., 0., 40., 40.) }];
    let acts = [
        after(0.3, |_| (), shown(0.3)),
        after(0.1, |page| page.stop(&[1, 0]), shown(1.)),
        after(0.3, |_| (), shown(1.)),
        after(0.01, |page| page.call("turn"), shown(0.2)),
        after(0.4, |_| (), shown(0.36)),
    ];
    compare("keyframes", views, &acts);
}

#[test]
fn an_entering_view_that_is_stopped_is_shown_whole() {
    let views = r##"if on { Rect().fill("#c02020").frame(width: 40, height: 40).transition("slideRight/1/linear|fade/1/linear").id("glass") }"##;
    let shown = |x| [shape(RED, x, 0., 40., 40.)];
    let acts = [
        after(0.01, |page| page.call("turn"), shown(40.)),
        after(0.4, |_| (), shown(24.)),
        after(0.1, |page| page.stop(&[3, 2, 0]), shown(0.)),
        after(0.1, |_| (), shown(0.)),
    ];
    compare("entering", views, &acts);
}

#[test]
fn a_fading_view_that_is_stopped_is_shown_whole() {
    let views = r##"if on { Rect().fill("#c02020").frame(width: 40, height: 40).transition("fade/1/linear|fade/1/linear").id("glass") }"##;
    let shown = |opacity| [Shape { opacity, ..shape(RED, 0., 0., 40., 40.) }];
    let acts = [
        after(0.01, |page| page.call("turn"), shown(0.)),
        after(0.5, |_| (), shown(0.5)),
        after(0.1, |page| page.stop(&[3, 2, 0]), shown(1.)),
        after(0.1, |_| (), shown(1.)),
    ];
    compare("fading", views, &acts);
}

#[test]
fn views_come_and_go_without_a_fade_when_the_app_moves_them() {
    let views = r##"VStack(spacing: 2) { if on { Rect().fill("#c02020").frame(width: 60, height: 20).transition("fade/0.4/linear") } else { Rect().fill("#20a020").frame(width: 60, height: 40) } Rect().fill("#2020c0").frame(width: 60, height: 20) }"##;
    let (red, green, blue) = (shape(RED, 0., 0., 60., 20.), shape(GREEN, 0., 0., 60., 40.), |y| shape(BLUE, 0., y, 60., 20.));
    let (on, off) = (|y| [red, blue(y)], |y| [green, blue(y)]);
    let quiet: fn(&mut Page) = |page| {
        page.call("timed");
        page.observe(&[text("skipEntrances")]);
    };
    const EASED: f64 = 0.378_46;
    let acts = [
        after(0.01, quiet, on(42.)),
        after(0.1, |_| (), on(42. - 20. * EASED)),
        after(0.5, |_| (), on(22.)),
        after(0.01, quiet, off(22.)),
        after(0.1, |_| (), off(22. + 20. * EASED)),
        after(0.5, |_| (), off(42.)),
        after(0.01, |page| page.call("timed"), off(42.)),
        after(0.1, |_| (), [Shape { opacity: 0.25, ..red }, Shape { opacity: 0.75, ..green }, blue(42. - 20. * EASED)]),
    ];
    compare("quiet", views, &acts);
}

#[test]
fn a_view_that_the_app_points_out_pulses() {
    let views = r##"Rect().fill("#c02020").frame(width: 60, height: 20).opacity(0.8).id("row") Rect().fill("#2020c0").frame(width: 60, height: 20).offset(y: 40)"##;
    let turned = |from: f64, passed: f64| {
        let swing = (1000_f64 / 3.).sqrt() * passed.min(1. - passed);
        from + (0.5 - from) * (1. - (-swing).exp() * (1. + swing))
    };
    let shown = |opacity| [Shape { opacity, ..shape(RED, 0., 0., 60., 20.) }, shape(BLUE, 0., 40., 60., 20.)];
    let again = turned(0.8, 0.31);
    let acts = [
        after(0.01, |page| page.pulse("row"), shown(turned(0.8, 0.01))),
        after(0.1, |_| (), shown(turned(0.8, 0.11))),
        after(0.2, |_| (), shown(again)),
        after(0.01, |page| page.pulse("row"), shown(turned(again, 0.01))),
        after(0.1, |_| (), shown(turned(again, 0.11))),
        after(0.5, |_| (), shown(turned(again, 0.61))),
        after(0.5, |_| (), shown(0.8)),
    ];
    compare("pulse", views, &acts);
}

#[test]
fn a_view_that_the_app_hides_leaves_its_place_empty_until_it_is_shown() {
    let views = r##"HStack(spacing: 4) { ZStack { Rect().fill("#c02020").frame(width: 60, height: 40) Rect().fill("#2020c0").frame(width: 20, height: 20) }.id("photo") Rect().fill(on ? "#20a020" : "#a0a020").frame(width: 30, height: 40).id("next") VStack { Rect().fill("#c020c0").frame(width: 30, height: 20).opacity(0.5).id("blob") Rect().fill("#20c0c0").frame(width: 30, height: 20) } }"##;
    let shown = |on: bool, [photo, next, blob]: [bool; 3]| {
        let seen = |shape, seen| Shape { opacity: f64::from(u8::from(seen)), ..shape };
        [
            seen(shape(RED, 0., 4., 60., 40.), photo),
            seen(shape(BLUE, 20., 14., 20., 20.), photo),
            seen(shape(if on { GREEN } else { 0xa0_a020 }, 64., 4., 30., 40.), next),
            Shape { opacity: if blob { 0.5 } else { 0. }, ..shape(0xc0_20c0, 98., 0., 30., 20.) },
            shape(0x20_c0c0, 98., 28., 30., 20.),
        ]
    };
    const PHOTO: &[i64] = &[8, 7, 2];
    const NEXT: &[i64] = &[8, 7, 3];
    const BLOB: &[i64] = &[8, 7, 6, 4];
    let acts = [
        after(0.01, |page| page.conceal(&[plain(PHOTO), plain(BLOB)]), shown(false, [false, true, false])),
        after(0.2, |_| (), shown(false, [false, true, false])),
        after(0.01, |page| page.call("turn"), shown(true, [false, true, false])),
        after(0.01, |page| page.conceal(&[plain(BLOB)]), shown(true, [true, true, false])),
        after(0.01, |page| page.conceal(&[plain(BLOB), plain(NEXT)]), shown(true, [true, false, false])),
        after(0.01, |page| page.conceal(&[]), shown(true, [true; 3])),
    ];
    compare("hidden", views, &acts);
}

#[test]
fn a_hidden_row_of_a_list_stays_hidden_while_the_list_turns() {
    let views = r##"ScrollView { LazyVStack(spacing: 2) { for i in range(40) key i { Rect().fill(i % 2 == 0 ? "#c02020" : "#2020c0").frame(width: 100, height: 20).id("row" + str(i)) } } }.frame(width: 120, height: 100)"##;
    let shown = |scrolled: f64, hidden: i32, bar: f64| {
        let row = |row: i32| {
            let top = 22. * f64::from(row) - scrolled;
            let (top, end) = (top.max(0.), (top + 20.).min(100.));
            shape(if row % 2 == 0 { RED } else { BLUE }, 0., top, 120., end - top)
        };
        let rows = (0..6).filter(|&row| row != hidden).map(row).filter(|row| row.frame[3] > 0.);
        let bar = Shape { opacity: bar, radius: 1.5, ..shape(0, 115., 76. * scrolled / 778., 3., 24.) };
        rows.chain([bar]).collect::<Vec<_>>()
    };
    fn wheel(page: &mut Page, by: f64) {
        page.input(&[num(40.), num(40.), int(0)], &[list(&[int(3), num(40.), num(40.), num(0.), num(by), int(0), int(0), flag(true), int(0), flag(true)])]);
    }
    let hide: fn(&mut Page) = |page| {
        let row = [4, 0, -2, 3, 0, -2, 2, 0, -2, 1, 0, -2, 1, -1, 2, 0, 0, -2].map(|n| (n > -2).then_some(n));
        page.conceal(&[way(&row)]);
    };
    let acts = [
        after(0.01, hide, shown(0., 2, 0.)),
        after(0.05, |page| wheel(page, -30.), shown(30., 2, 0.35)),
        after(0.1, |_| (), shown(30., 2, 0.35)),
        after(0.05, |page| wheel(page, 30.), shown(0., 2, 0.35)),
        after(0.1, |_| (), shown(0., 2, 0.35)),
        after(0.01, |page| page.conceal(&[]), shown(0., -1, 0.35)),
    ];
    compare("row", views, &acts);
}

#[test]
fn a_row_that_the_app_presses_shrinks_and_comes_back() {
    let views = r##"Rect().fill("#c02020").frame(width: 100, height: 40).pressScale(0.8).id("row") Rect().fill("#2020c0").frame(width: 100, height: 40).pressScale(0.8).offset(y: 60).id("other")"##;
    let left = |passed: f64| {
        let (stiffness, damping) = (900_f64 / 5., 88. / (2. * 4500_f64.sqrt()));
        let lean = damping / (1. - damping * damping).sqrt();
        let settled = (1000. * (1. + lean)).ln() / (damping * stiffness.sqrt());
        let time = stiffness.sqrt() * settled / 0.3 * passed;
        let turn = time * (1. - damping * damping).sqrt();
        (-damping * time).exp() * (turn.cos() + lean * turn.sin())
    };
    let shown = |row: f64, other: f64| {
        [(RED, 20., row), (BLUE, 80., other)].map(|(color, y, scale)| shape(color, 50. - 50. * scale, y - 20. * scale, 100. * scale, 40. * scale))
    };
    let (down, up) = (|passed| 0.8 + 0.2 * left(passed), |passed| 1. - 0.2 * left(passed));
    const ROW: &[i64] = &[2, 0];
    const OTHER: &[i64] = &[2, 1];
    let acts = [
        after(0.01, |page| page.hold_row(Some(ROW)), shown(down(0.01), 1.)),
        after(0.05, |_| (), shown(down(0.06), 1.)),
        after(0.4, |_| (), shown(0.8, 1.)),
        after(0.01, |_| (), shown(0.8, 1.)),
        after(0.1, |_| (), shown(0.8, 1.)),
        after(0.01, |page| page.hold_row(None), shown(up(0.01), 1.)),
        after(0.05, |_| (), shown(up(0.06), 1.)),
        after(0.01, |page| page.hold_row(Some(OTHER)), shown(up(0.07), down(0.01))),
        after(0.4, |_| (), shown(1., 0.8)),
        after(0.01, |page| page.hold_row(None), shown(1., up(0.01))),
        after(0.6, |_| (), shown(1., 1.)),
    ];
    compare("press", views, &acts);
}

#[test]
fn the_app_reads_the_opacity_that_is_shown_and_a_loop_rests_in_a_quiet_window() {
    let opacity = |page: &mut Page| {
        let answer = page.observe(&[text("shownOpacity"), plain(&[1, 0])]);
        f64::from_le_bytes(answer.try_into().unwrap())
    };
    let near = |shown: f64, known: f64| assert!((shown - known).abs() < 0.001, "{shown} is not {known}");
    let mut page = open(r##"Rect().fill("#c02020").frame(width: 40, height: 40).opacity(on ? 0.2 : 1).animation("linear", duration: 1).id("row")"##);
    page.frame(1.);
    assert_eq!(opacity(&mut page), 1.);
    page.call("turn");
    for (time, known) in [(2., 1.), (2.5, 0.6), (3.5, 0.2)] {
        page.frame(time);
        near(opacity(&mut page), known);
    }
    drop(page);
    let _guard = exclusive();
    let views = r##"Rect().fill("#c02020").frame(width: 40, height: 40).keyframes(opacity: [0, 1], duration: 4, curve: "linear", repeat: true).id("row")"##;
    for (window, known) in [(ACTIVE, 0.25), (0, 0.)] {
        let shown = std::rc::Rc::new(RefCell::new(Vec::new()));
        let steps = [1.5, 2.5, 2.5].map(|next| {
            let shown = shown.clone();
            Box::new(move |page: &mut Page| {
                shown.borrow_mut().push(opacity(page));
                page.next = next;
            }) as Step
        });
        let mut page = open(views);
        page.flags |= window;
        play(page, steps.into());
        let shown = shown.borrow();
        near(shown[2] - shown[1], known);
    }
}

#[test]
fn what_the_app_does_to_a_view_shows_as_the_still_view_it_leaves() {
    let square = r##"Rect().fill("#c02020").frame(width: 40, height: 40)"##;
    let other = format!("\n{square}.pressScale(0.8).offset(y: 60).id(\"other\")");
    let page = |views: &str| {
        let source = format!(
            r##"
                state on = false
                on turn() {{ withAnimation(0.4) {{ on = !on }} }}
                ZStack(alignment: .topLeading) {{ {views} }}.fillWidth().fillHeight().background("#ffffff")
            "##
        );
        let mut page = Page::open(&source, SMALL.map(f64::from));
        (page.flags, page.next) = (SHARP, 1.);
        page
    };
    let shot = |views: &str, acts: &[fn(&mut Page)]| {
        let steps = acts.iter().map(|&act| {
            Box::new(move |page: &mut Page| {
                page.next = page.now + 0.1;
                act(page);
            }) as Step
        });
        pixels(&play(page(views), steps.collect()).1).into_raw()
    };
    let _guard = exclusive();
    let turn: fn(&mut Page) = |page| page.call("turn");
    let wait: fn(&mut Page) = |_| ();
    let press: fn(&mut Page) = |page| page.hold_row(Some(&[2, 0]));
    let release: fn(&mut Page) = |page| page.hold_row(None);
    let waits = [wait; 8];
    for (views, acts, still) in [
        (r#".offset(x: on ? 100 : 0).animation("linear", duration: 1)"#, vec![turn, wait, |page: &mut Page| page.stop(&[2, 0])], ".offset(x: 100)"),
        ("", vec![|page: &mut Page| page.conceal(&[plain(&[2, 0])])], ".opacity(0)"),
        ("", vec![|page: &mut Page| page.conceal(&[plain(&[2, 0])]), |page: &mut Page| page.conceal(&[])], ""),
        (".pressScale(0.8)", [&[press][..], &waits, &[release], &waits].concat(), ""),
    ] {
        let shown = shot(&format!("{square}{views}.id(\"row\"){other}"), &acts);
        assert!(shown == shot(&format!("{square}{still}{other}"), &[]), "{views}");
    }
    let entering = format!("if on {{ {square}.transition(\"fade/1/linear\") }}");
    let whole = shot(square, &[]);
    assert!(shot(&entering, &[turn, wait]) != whole);
    let quiet: fn(&mut Page) = |page| {
        page.call("turn");
        page.observe(&[text("skipEntrances")]);
    };
    assert!(shot(&entering, &[quiet, wait]) == whole);
    let mut dim = page(&format!("{square}.opacity(0.3).id(\"row\")"));
    dim.frame(1.);
    let opacity = f64::from_le_bytes(dim.observe(&[text("shownOpacity"), plain(&[1, 0])]).try_into().unwrap());
    assert!((opacity - 0.3).abs() < 0.001, "{opacity}");
    drop(dim);
    assert!(shot(&format!("{square}.id(\"row\")"), &[|page| page.pulse("row"), wait]) != whole);
}
