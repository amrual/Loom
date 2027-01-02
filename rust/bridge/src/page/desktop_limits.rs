use super::stage::{Stage, within};
use loom_compiler::Trust;
use loom_runtime::{display::MotionLimits, model::Trust as Access, session::Input};

fn open(source: &str, trust: Trust) -> Stage {
    let document = super::form_tests::compiled(source, trust).unwrap().document;
    let access = match trust {
        Trust::Untrusted => 0,
        Trust::User => 1,
        Trust::App => 2,
    };
    Stage::open_document(source, document, access)
}

fn pair(modifiers: &str) -> (Stage, Stage) {
    let source = format!(r##"state on = false
        ZStack(alignment: .topLeading) {{
            Rect().fill("#ff0000").frame(width: 40, height: 40){modifiers}.id("box")
        }}.fillWidth().fillHeight()"##);
    let mut limited = open(&source, Trust::Untrusted);
    let mut free = open(&source, Trust::App);
    limited.draw(0., &[]);
    free.draw(0., &[]);
    (limited, free)
}

#[test]
fn an_untrusted_timeline_of_sixty_seconds_ends_at_ten_seconds() {
    let (mut limited, mut free) = pair(r#".offset(x: 5).keyframes(x: [0, 100], duration: 60, curve: "linear")"#);
    limited.draw(5., &[]);
    free.draw(5., &[]);
    within(limited.look("box").offset[0], 50., 0.5);
    within(free.look("box").offset[0], 100. / 12., 0.5);
    limited.draw(11., &[]);
    within(limited.look("box").offset[0], 5., 0.01);
    assert_eq!(limited.draw(12., &[]), None);
    assert!(free.draw(12., &[]).is_some());
}

/// A playing voice message: its wave, its time and the ring of a round video share one timeline.
fn playing(trust: Trust, duration: &str) -> Stage {
    let mut stage = open(&format!(r##"let texts = map(range(101), second => str(second))
        ZStack(alignment: .topLeading) {{
            Rect().fill("#ff0000").frame(width: 200, height: 10).keyframes(width: [0, 180], duration: {duration}, curve: "linear", since: 1).id("wave")
            Path("M0 0 H100").frame(width: 100, height: 10).border("#ff0000", 2)
                .keyframes(strokeEnd: [0, 1], lineWidth: [0, 180], duration: {duration}, curve: "linear", since: 1).id("ring")
            Text("x").keyframes(text: texts, duration: {duration}, since: 1).id("time")
        }}.fillWidth().fillHeight()"##), trust);
    stage.draw(0., &[]);
    stage
}

fn played(stage: &mut Stage, seconds: f64) -> Option<(f64, f64, usize)> {
    stage.draw(1. + seconds, &[]);
    let time = stage.element("time");
    let text = stage.page(|live| live.page.snapshot().unwrap().layout.letters(time)?.text.parse().ok())?;
    let (wave, ring) = (stage.look("wave").frame.width, stage.look("ring").border);
    Some((wave, ring, text))
}

#[test]
fn a_timeline_longer_than_a_minute_keeps_its_pace() {
    for trust in [Trust::App, Trust::User] {
        for (duration, length) in [("59", 59.), ("180", 180.), ("600", 600.), ("5000", 600.)] {
            let mut stage = playing(trust, duration);
            for share in [0.1, 0.33, 0.34, 0.9, 0.995] {
                let (wave, ring, text) = played(&mut stage, length * share).unwrap();
                within(wave, 180. * share, 0.01);
                within(ring, 180. * share, 0.01);
                assert_eq!(text, (101. * share) as usize, "{duration} {share}");
            }
            assert_eq!(played(&mut stage, length + 1.), None, "{duration}");
            assert_eq!(stage.draw(length + 3., &[]), None, "{duration}");
        }
    }
    let mut limited = playing(Trust::Untrusted, "180");
    within(played(&mut limited, 5.).unwrap().0, 90., 0.01);
    assert_eq!(played(&mut limited, 11.), None);
}

#[test]
fn an_untrusted_timeline_stops_after_a_hundred_repeats() {
    let (mut limited, mut free) = pair(r#".keyframes(opacity: [1, 0.5], duration: 1, curve: "linear", repeat: 1000)"#);
    assert!(limited.draw(99.5, &[]).is_some());
    assert!(limited.played(99.5).is_none(), "a loop with an end stays with the page");
    assert_eq!(limited.drawn_until(101., &[]), None);
    assert!(limited.played(101.).is_none());
    assert!(free.drawn_until(101., &[]).is_some());
    assert!(free.played(101.).is_some());
}

#[test]
fn animation_of_a_thousand_seconds_runs_ten_seconds_for_an_untrusted_document() {
    let (mut limited, mut free) = pair(".offset(x: on ? 100 : 0).animation(1000)");
    limited.draw(1., &[("on", Input::Bool(true))]);
    free.draw(1., &[("on", Input::Bool(true))]);
    limited.draw(12., &[]);
    free.draw(12., &[]);
    within(limited.look("box").offset[0], 100., 0.01);
    assert!(free.look("box").offset[0] < 50.);
}

#[test]
fn the_page_sets_the_limits_of_its_trust() {
    for (trust, access, limits) in [
        (Trust::Untrusted, Access::Untrusted, MotionLimits::UNTRUSTED),
        (Trust::User, Access::User, MotionLimits::USER),
        (Trust::App, Access::App, MotionLimits::TRUSTED),
    ] {
        let mut stage = open(r#"Text("a")"#, trust);
        stage.size = [100.; 2];
        stage.draw(0., &[]);
        let actual = stage.page(|live| live.page.session().trust());
        assert_eq!(actual, access);
        assert_eq!(MotionLimits::of(actual), limits);
    }
}

#[test]
fn surface_wallpaper_stops_at_the_untrusted_duration() {
    let mut stage = open(r##"state phase = 0
        ZStack { Rect().frame(width: 100, height: 100).gradient(colors: ["#7FA381", "#FFF5C5", "#336F55", "#FBE37D"], type: "wallpaper", phase: phase, duration: 60).id("paper") }
    "##, Trust::Untrusted);
    stage.size = [300.; 2];
    stage.draw(0., &[]);
    assert!(stage.draw(1., &[("phase", Input::Int(1))]).is_some());
    let end = 1. + MotionLimits::UNTRUSTED.duration;
    assert!(stage.draw(end - 0.001, &[]).is_some());
    assert_eq!(stage.draw(end, &[]), None);
}

#[test]
fn surface_replication_and_reveal_accept_both_extreme_inputs() {
    let mut stage = open(r#"state many = pow(10, 30)
        VStack {
            ZStack { Circle().frame(width: 6, height: 6).fill("red") }.frame(width: 60, height: 60).replicate(count: many, rotation: 30).id("ring")
            Text("abc").keyframes(reveal: [0, many], duration: 1).id("text")
        }
    "#, Trust::Untrusted);
    stage.size = [300.; 2];
    stage.draw(0., &[]);
    stage.draw(0.5, &[("many", Input::Double(-1e30))]);
    assert_eq!(stage.draw(2., &[]), None);
}
