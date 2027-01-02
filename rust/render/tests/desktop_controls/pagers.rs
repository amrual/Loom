use crate::{
    desktop_input::{Host, Screen, at, near},
    pointer::surface,
};
use loom_runtime::{
    controls::{batch::Input as Touch, wheel::Phase},
    model::Value,
    page::{AccessAction, Scroll, Surface},
};

#[test]
fn a_pager_rests_on_its_selected_page_and_follows_the_finger() {
    let open = |page: usize, pages: usize, width: f64, right_to_left: bool| {
        let source = format!(
            "state page = {page}\nPager(selection: $page) {{ for i in range({pages}) key i {{ Rect().id(\"page\\(i)\") }} }}.padding(h: 10).id(\"pager\")"
        );
        Screen::open(
            &source,
            Surface {
                right_to_left,
                ..surface(width, 100.)
            },
        )
    };
    for (width, expected) in [(220., 200.), (20., 0.), (12., 0.)] {
        assert_eq!(open(0, 3, width, false).area("page0").width, expected);
    }
    let shift = |screen: &Screen| {
        let layout = screen.page.snapshot().unwrap().layout;
        layout
            .layout
            .tree
            .scroll(screen.element("pager"))
            .map_or(0., |state| state.pager_offset)
    };
    for right_to_left in [false, true] {
        for page in 0..3 {
            let screen = open(page, 3, 220., right_to_left);
            let slot = if right_to_left { 2 - page } else { page };
            assert_eq!(
                (screen.offset("pager").x, shift(&screen)),
                (slot as f64 * 200., 0.)
            );
        }
        let empty = open(2, 0, 220., right_to_left);
        assert_eq!((empty.offset("pager").x, shift(&empty)), (0., 0.));
        for offset in [-200., -70.5, 0., 35., 200., 60., -60.] {
            let mut screen = open(1, 3, 220., right_to_left);
            let finger = if right_to_left { -offset } else { offset };
            let instance = screen.page.named_instance("pager").unwrap();
            screen
                .page
                .step(
                    &[],
                    &[Scroll {
                        instance,
                        distance: -finger,
                    }],
                    screen.surface,
                    &mut Host,
                )
                .unwrap();
            assert_eq!(
                (screen.offset("pager").x, shift(&screen)),
                (200. - finger, offset),
                "{right_to_left}"
            );
            assert_eq!(screen.value("page"), Value::Int(1));
        }
    }
}

#[test]
fn revealing_a_view_ends_the_slide_of_its_strip() {
    let source = r#"
        state tab = 0
        on show(t) { tab = t }
        ScrollView(.horizontal, reveal: "tab-\(tab)", justify: .center) {
            HStack(spacing: 0) { for i in range(20) key i { Rect().frame(width: 50, height: 40).id("tab-\(i)").accessibility("Tab \(i)", role: "button") } }
        }.fillWidth()"#;
    let mut screen = Screen::open(source, surface(200., 200.));
    let tab = screen.page.named_instance("tab-10").map(|at| screen.page.session().instances()[at as usize].identity).unwrap();
    screen.send("show", &[6]);
    screen.frame();
    let start = screen.place("tab-10").x;
    screen.frame_at(0.05);
    let moving = screen.place("tab-10").x;
    assert!(moving < start && moving > 200., "{start} {moving}");
    assert!(screen.act_on(tab, AccessAction::Reveal(None)));
    for seconds in [0.05, 1.05] {
        screen.frame_at(seconds);
        assert_eq!(screen.place("tab-10").x, 150.);
    }
}

#[test]
fn a_second_swipe_takes_a_pager_out_of_its_glide() {
    let mut screen = Screen::open(
        r#"state page = 0
        Pager(selection: $page) { Rect(); Rect(); Rect() }.frame(width: 300, height: 100).id("pager")"#,
        surface(300., 100.),
    );
    let swipe = |screen: &mut Screen, dx: f64, phase: Phase| {
        screen.input(&[Touch::PagerWheel { point: at(150., 75.), dx, dy: 0., phase, momentum: Phase::None, inverted: true }]);
    };
    screen.frame_at(1.);
    swipe(&mut screen, 0., Phase::Began);
    for time in [1.01, 1.02] {
        screen.now = time;
        swipe(&mut screen, -60., Phase::Changed);
    }
    screen.now = 2.;
    swipe(&mut screen, 0., Phase::Ended);
    screen.moves = true;
    screen.frame_at(2.);
    screen.frame_at(2.05);
    let shown = screen.offset("pager").x;
    assert!(shown > 120. && shown < 300., "{shown}");
    swipe(&mut screen, 0., Phase::Began);
    swipe(&mut screen, 30., Phase::Changed);
    assert!(near(screen.offset("pager").x, shown - 30., 0.001), "{} {shown}", screen.offset("pager").x);
    screen.frame_at(2.1);
    assert!(near(screen.offset("pager").x, shown - 30., 0.001), "the page stays under the finger");
    screen.now = 2.12;
    swipe(&mut screen, 30., Phase::Changed);
    screen.frame_at(3.);
    assert!(near(screen.offset("pager").x, shown - 60., 0.001), "{} {shown}", screen.offset("pager").x);
    screen.now = 4.;
    swipe(&mut screen, 0., Phase::Ended);
    screen.moves = true;
    screen.frame_at(4.);
    screen.frame_at(5.);
    assert_eq!(screen.offset("pager").x % 300., 0.);
}

#[test]
fn a_fling_and_a_value_bound_swipe_select_the_next_page() {
    let source = r#"
state page = 0
state pos = 0.0
state anim = false
state positions = []
VStack(spacing: 0) {
    Segments(titles: ["One", "Two", "Three"], selected: page, position: pos, compact: true).frame(width: 300, height: 30).id("tabs")
    Pager(selection: $page) {
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\(i)").frame(height: 40) } } }.id("p0")
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\(i)").frame(height: 40) } } }.id("p1")
        ScrollView { VStack(spacing: 0) { for i in range(30) { Text("c\(i)").frame(height: 40) } } }.id("p2")
    }.onPage {
        pos = position
        anim = animated
        positions.append(position)
    }.fillWidth().fillHeight().id("pager")
}
on key(name) { if name == "tab" { page = (page + 1) % 3 } }
"#;
    let by_value = source
        .replace("Pager(selection: $page) {", "Pager(selection: page) {")
        .replace("}.onPage {", "}.onChange { page = newValue }.onPage {");
    for (doc, travel, end) in [(source, -30., 60.), (by_value.as_str(), -60., 600.)] {
        let mut screen = Screen::open(doc, Surface { host_row_tracks: true, host_window_input: true, ..surface(400., 330.) });
        for (ms, dx, phase) in [
            (0., 0., Phase::Began),
            (16., travel, Phase::Changed),
            (32., travel, Phase::Changed),
            (48., travel, Phase::Changed),
            (end, 0., Phase::Ended),
        ] {
            screen.now = 3000. + ms / 1000.;
            screen.input(&[Touch::Wheel { precise: true, modifiers: 0,
                point: at(200., 180.), dx, dy: 0., phase, momentum: Phase::None, inverted: true,
            }]);
        }
        assert_eq!(screen.value("page"), Value::Int(1), "{travel}, {end}");
    }
}
