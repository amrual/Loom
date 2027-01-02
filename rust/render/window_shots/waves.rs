use super::*;
use crate::desktop::media;
use loom_render::motion::MediaEvent::{Ended, Loaded, Reached};

const WAVE: [f64; 2] = [64., 48.];

fn with_wave(work: impl FnOnce()) {
    let _guard = media::tests::exclusive();
    media::reset();
    let path = safer_ffi::char_p::new(media::tests::fixture("sample.gif"));
    let id = media::loom_image_open(path.as_ref());
    media::tests::wait_until(|| media::loom_image_state(id) == 1);
    page_tests::with_host_picture(id, WAVE, work);
    media::loom_image_close(id);
}

fn open(source: &str) -> Shown {
    Shown::open(source, 100., 80., 1.)
}

fn drawn(shown: &mut Shown, times: &[f64]) -> Shot {
    times.iter().map(|&now| {
        shown.at(now).shot();
        while media::wait() {
            media::tests::wait_until(|| true);
            shown.shot();
        }
        shown.shot()
    }).last().unwrap()
}

fn still(source: &str) -> Shot {
    drawn(&mut open(source), &[0.])
}

fn view(name: &str, look: &str) -> String {
    format!(r#"ZStack {{ Media("{name}"){look}.frame(width: 64, height: 48) }}"#)
}

fn wave(flags: &str) -> String {
    view(&format!("gif:wave{flags}"), "")
}

fn click(shown: &mut Shown, x: f64, y: f64) {
    let point = Point { x, y };
    shown.press(x, y).input(&[Touch::Release { point, window_local: None, cancelled: false }]);
}

#[test]
fn flags_pick_the_frame_of_an_animation() {
    with_wave(|| {
        let at = |flags: &str, now: f64| drawn(&mut open(&wave(flags)), &[0., now]);
        let [first, third, last] = ["", ":from=2", ":from=3"].map(|from| at(&format!(":still{from}"), 0.4));
        let empty = still("ZStack { }");
        assert_ne!(first, third);
        assert_ne!(first, empty);
        assert_ne!(still(&wave("")), empty);
        assert_eq!(at(":manual", 0.4), first);
        assert_eq!(at(":from=0:to=2:play=1", 7.45), third);
        assert_eq!(at(":once", 7.05), last);
    });
}

#[test]
fn an_animation_stands_still_in_an_inactive_window_and_goes_on_after_it() {
    with_wave(|| {
        for flags in ["", ":loop"] {
            let film = |frames: &[(f64, bool)]| {
                let mut shown = open(&wave(flags));
                let shots = frames.iter().map(|&(now, active)| {
                    shown.surface.inactive = !active;
                    drawn(&mut shown, &[now])
                });
                shots.last().unwrap()
            };
            let (first, later) = (film(&[(0., true)]), film(&[(0., true), (3.4, true)]));
            assert_ne!(first, later, "{flags}");
            let away = [(0., true), (3.4, true), (3.41, false), (103.91, false)];
            assert_eq!(film(&away), later, "{flags}");
            assert_eq!(film(&[&away[..], &[(103.93, true)]].concat()), later, "{flags}");
            assert_ne!(film(&[&away[..], &[(103.93, true), (104.2, true)]].concat()), later, "{flags}");
            assert_eq!(film(&[(0., false), (3.4, false)]), first, "{flags}");
        }
    });
}

#[test]
fn a_looped_picture_scrolled_out_of_sight_waits_for_its_return() {
    with_wave(|| {
        let page = r#"ScrollView { VStack(spacing: 0) { Media("gif:wave").frame(width: 64, height: 48); Rect().frame(width: 64, height: 900) } }.scrollIndicators(false).frame(width: 100, height: 80)"#;
        let after = |now: f64| drawn(&mut open(page), &[0., now]);
        let (first, left, later) = (still(page), after(0.15), after(0.75));
        assert_ne!(left, first);
        assert_ne!(left, later);
        let mut shown = open(page);
        drawn(&mut shown, &[0., 0.15]);
        shown.scroll(50., 40., -600.);
        let away = drawn(&mut shown, &[0.16, 0.76]);
        assert!(away != left && away != later);
        shown.scroll(50., 40., 600.);
        assert_eq!(drawn(&mut shown, &[0.77]), left);
        assert_eq!(drawn(&mut shown, &[0.93, 1.53]), later);
    });
}

#[test]
fn a_leaving_element_hears_nothing_from_its_player() {
    let source = r#"
        state on = true
        ZStack {
            if on { Media("gif:wave:from=1:to=2:at=2").frame(width: 64, height: 48).onChange { emit("media", newValue.event) }.transition("|fade/9/linear") }
            Rect().frame(width: 100, height: 80).onTap { on = false }
        }"#;
    with_wave(|| {
        let heard = [Loaded { frames: 4 }, Reached { frame: 2 }, Ended { frame: 2 }];
        for (leaves, expected) in [(false, &heard[..]), (true, &heard[..1])] {
            let mut shown = open(source);
            drawn(&mut shown, &[0.]);
            if leaves {
                click(&mut shown, 50., 40.);
            }
            let fading = drawn(&mut shown, &[0., 0.3, 0.7]);
            assert_ne!(fading, still("ZStack { }"));
            drawn(&mut shown, &[3.7]);
            let events: Vec<_> = std::iter::from_fn(|| shown.native.take_media_event()).map(|(_, event)| event).collect();
            assert_eq!(events, expected);
        }
    });
}

fn paints_in_the_color_of_its_element(name: &str) {
    let painted = |flag: &str, look: &str| still(&view(&format!("{name}{flag}"), look));
    let (own, red) = (painted("", ""), painted("", r##".tint("#FF0000")"##));
    assert_ne!(red, own, "{name}");
    for (flag, look, expected) in [
        (":tint", r##".color("#FF0000")"##, &red),
        ("", r##".color("#FF0000")"##, &own),
        (":tint", "", &own),
        (":tint", r##".color("#0000FF").tint("#FF0000")"##, &red),
        (":tint", r##".color("#FF0000").opacity(0.5)"##, &painted("", r##".tint("#FF0000").opacity(0.5)"##)),
    ] {
        assert_eq!(&painted(flag, look), expected, "{name}{flag}{look}");
    }
    assert_eq!(still(&format!(r##"{}.color("#FF0000")"##, view(&format!("{name}:tint"), ""))), own, "{name}");
    let [day, night] = [false, true].map(|dark| {
        let [flag, tint] = [(":tint", ".color(.accent)"), ("", ".tint(.accent)")].map(|(flag, look)| drawn(open(&view(&format!("{name}{flag}"), look)).dark(dark), &[0.]));
        assert_eq!(flag, tint, "{name} {dark}");
        flag
    });
    assert!(day != own && night != own && day != red && night != red, "{name}");
}

#[test]
fn the_tint_flag_paints_a_picture_in_the_color_of_its_element() {
    with_wave(|| paints_in_the_color_of_its_element("gif:wave:paused"));
    let _guard = media::tests::exclusive();
    let blue = resources::DecodedPicture::rgba(1, 1, &[0, 0, 255, 255]).unwrap();
    page_tests::with_host_picture(blue.handle().unwrap(), [1.; 2], || paints_in_the_color_of_its_element("app:badge"));
}

#[test]
fn a_tint_changes_while_its_picture_plays() {
    with_wave(|| {
        let film = |color: &str, tapped: &str| {
            let mut shown = open(&format!(r#"state ink = "{color}"
                HStack(spacing: 0) {{ Media("gif:wave:tint").color(ink).frame(width: 40, height: 30)
                Media("gif:wave").frame(width: 40, height: 30) }}.id("box").onTap {{ {tapped} }}"#));
            drawn(&mut shown, &[0.]);
            click(&mut shown, 50., 40.);
            drawn(&mut shown, &[0., 0.35])
        };
        let [red, blue] = ["#FF0000", "#0000FF"].map(|color| film(color, r#"emit("none")"#));
        assert_ne!(red, blue);
        assert_eq!(film("#FF0000", r##"ink = "#0000FF""##), blue);
    });
}
