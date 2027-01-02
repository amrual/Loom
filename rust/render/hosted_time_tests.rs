use super::*;

const PLAIN: [f64; 2] = [20., 20.];
const SHRINKS: [f64; 2] = [20., 60.];

fn at(time: f64, act: impl Fn(&mut Page) + 'static) -> Step {
    Box::new(move |page| {
        act(page);
        page.next = time;
    })
}

fn press(point: [f64; 2], now: f64) -> impl Fn(&mut Page) {
    move |page| {
        page.now = now;
        page.down(point);
    }
}

fn lift(point: [f64; 2], now: f64) -> impl Fn(&mut Page) {
    move |page| {
        page.now = now;
        page.up(point);
    }
}

fn compare(known: &mut impl Iterator<Item = Vec<u8>>, steps: impl Fn() -> Vec<Step>, moves: &[bool]) {
    let source = r#"
        VStack(spacing: 0) {
            Rect().fill(.red).frame(width: 200, height: 40).onTap {}
            Rect().fill(.blue).frame(width: 200, height: 40).pressScale(0.5).pressOpacity(1).onTap {}
            Spacer()
        }.fillWidth().fillHeight()
    "#;
    let draw = |count| {
        let mut page = Page::open(source, SIZE);
        (page.flags, page.next) = (SHARP, 0.);
        play(page, steps().into_iter().take(count).collect()).1
    };
    let plain = known.next().unwrap();
    assert!(draw(0) == plain);
    for (index, moves) in moves.iter().enumerate() {
        let known = known.next().unwrap();
        assert_eq!(known != plain, *moves, "step {index}");
        assert!(draw(index + 1) == known, "step {index}");
    }
}

#[test]
fn a_press_after_a_rest_shrinks_from_the_moment_it_happens() {
    let _guard = exclusive();
    let mut known = frames("RustHostedTimeTests.testAPressAfterARestShrinksFromTheMomentItHappens").into_iter();
    let steps = || {
        vec![
            at(1., |_| ()), at(10.02, press(SHRINKS, 10.)), at(10.06, |_| ()), at(12., |_| ()), at(20.02, lift(SHRINKS, 20.)), at(20.06, |_| ()),
            at(22., |_| ()),
        ]
    };
    compare(&mut known, steps, &[false, true, true, true, true, true, false]);
    assert!(known.next().is_none());
}

#[test]
fn a_click_between_two_pictures_looks_as_recorded() {
    let _guard = exclusive();
    let mut known = frames("RustHostedTimeTests.testAClickBetweenTwoPicturesLooksAsInSwift").into_iter();
    for (point, shows) in [(PLAIN, false), (SHRINKS, true)] {
        let click = move |page: &mut Page| {
            press(point, 1.001)(page);
            lift(point, 1.04)(page);
        };
        let steps = || vec![at(1., |_| ()), at(1.05, click), at(1.08, |_| ()), at(3., |_| ())];
        compare(&mut known, steps, &[false, shows, shows, false]);
    }
    assert!(known.next().is_none());
}

#[test]
fn dust_stays_as_it_was_while_its_window_is_inactive_and_goes_on_from_there() {
    const ACTIVE: i64 = RESTING | 512;
    let _guard = exclusive();
    let media = |still: bool| format!("Rect().frame(width: 120, height: 80).particles(style: \"spoiler\", stationary: {still}, revealed: false)");
    for view in [media(true), media(false), "Text { Span(\"Hidden words\").spoiler() }.font(24)".into()] {
        let shown = |times: &[(f64, i64)]| {
            let mut page = Page::open(&format!("ZStack {{ {view} }}.fillWidth().fillHeight().background(\"#808080\")"), [200., 160.]);
            (page.next, page.flags) = times[0];
            play(page, times[1..].iter().map(|&time| Box::new(move |page: &mut Page| (page.next, page.flags) = time) as Step).collect()).1
        };
        let times = [(1., ACTIVE), (1.5, ACTIVE), (2., SHARP), (4., SHARP), (10., ACTIVE), (10.25, ACTIVE)];
        let before = shown(&times[..2]);
        for (count, stays) in [(1, false), (3, true), (4, true), (5, true), (6, false)] {
            assert_eq!(shown(&times[..count]) == before, stays, "{view} {count}");
        }
    }
}

#[test]
fn a_scene_that_moves_without_its_page_looks_as_in_whole_frames() {
    use crate::desktop::stage::{scene_count, scene_tick};
    let _guard = exclusive();
    window::loom_host_scene_draw_ms(1.);
    let half = |motion: &str| format!(r##"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {{ Mesh(.box).material(.unlit("#ff0000")){motion} }}.frame(width: 100, height: 200)"##);
    let scenes = format!("HStack(spacing: 0) {{ {}; {} }}", half(".move([1, 0, 0]).spin([0, 90, 45])"), half(".spin([0, 0, 90])"));
    let times = [0.05, 0.1, 0.15];
    for (look, count) in [("", 2), (".offset(y: 90)", 2), (".blur(3)", 0), (".mask { Rect().fill(\"#ffffff\").cornerRadius(40) }", 0)] {
        let draw = |drawn: Option<Box<dyn Fn(&Page) + Send>>, times: &[f64]| {
            let mut page = Page::open(&format!("ZStack {{ {scenes}{look} }}.frame(width: 198, height: 198).clip()"), SIZE);
            (page.next, page.drawn) = (0.02, drawn);
            play(page, times.iter().map(|&time| at(time, |_| ())).collect()).1
        };
        let steps = Box::new(move |page: &Page| {
            assert_eq!(scene_count(page.id), count);
            for time in times {
                (0..count).for_each(|index| assert_eq!(scene_tick(page.id, index, time - 0.02), Some(1. / 60.)));
            }
        });
        let whole = draw(None, &times);
        assert!(whole != draw(None, &[]), "{look}");
        assert!(whole == draw(Some(steps), if count > 0 { &[] } else { &times[..] }), "{look}");
    }
    window::loom_host_scene_draw_ms(0.);
}
