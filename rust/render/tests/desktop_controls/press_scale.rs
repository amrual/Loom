use crate::{
    desktop_input::{Screen, near},
    pointer::surface,
};
use loom_motion::press_remaining;
use loom_render::{Kind, page_paint::PagePaint};
use loom_runtime::{
    host::Reply,
    model::Frame,
    page::Surface,
    session::Input,
};

const REST: Frame = Frame { x: 60., y: 30., width: 100., height: 40. };

fn show(source: &str, surface: Surface) -> Screen {
    let mut screen = Screen::open(source, surface);
    screen.page.set_scene_only(true);
    screen.surface.resources += 1;
    screen.frame();
    screen
}

fn open(source: &str) -> Screen {
    show(source, surface(200., 100.))
}

fn button(modifiers: &str) -> String {
    format!(
        r#"
        ZStack(alignment: .topLeading) {{
            ZStack {{ Image("face").frame(width: 100, height: 40) }}.frame(width: 100, height: 40)
                .margin(leading: 60, top: 30).pressScale(0.5){modifiers}
        }}"#
    )
}

fn shown_with(modifiers: &str) -> Screen {
    open(&button(modifiers))
}

impl Screen {
    fn drawn_at(&mut self, time: f64, name: &str) -> Option<Frame> {
        self.frame_at(time);
        let shown = self.page.snapshot().unwrap();
        let paint = PagePaint::new(shown.session);
        let scene = shown.display.drawing().unwrap();
        let mut found = None;
        paint
            .visit_controls(shown.layout, scene, true, |kind| kind == Kind::Image, |_, _, layer, place, _, _, _| {
                if paint.shown_image_name(shown.layout, &layer)? == name {
                    found = Some(place.bounds(layer.frame));
                }
                Ok(())
            })
            .unwrap();
        found
    }

    fn face_at(&mut self, time: f64) -> Frame {
        self.drawn_at(time, "face").unwrap()
    }

    fn scale_at(&mut self, time: f64) -> f64 {
        self.face_at(time).width / 100.
    }

    fn scale_of(&mut self, time: f64, name: &str, width: f64) -> f64 {
        self.drawn_at(time, name).unwrap().width / width
    }

    fn scales_to(&mut self, time: f64, scale: f64) {
        let shown = self.scale_at(time);
        assert!(near(shown, scale, 1e-9), "{shown} is not {scale} at {time}");
    }

    fn hold_face(&mut self) {
        self.down(80., 50.);
    }

    fn free_face(&mut self) {
        self.up(80., 50.);
    }
}

#[test]
fn the_spring_matches_the_app_kit_press() {
    let (damped, ratio) = (38.28317_f64, 0.655913_f64);
    let (decay, wave) = (damped * ratio, damped * (1. - ratio * ratio).sqrt());
    for time in [0., 0.02, 0.05, 0.1, 0.2] {
        let expected = (-decay * time).exp() * ((wave * time).cos() + decay / wave * (wave * time).sin());
        assert!(near(press_remaining(time), expected, 0.001), "{time}");
    }
    assert_eq!(press_remaining(0.3), 0.);
    assert_ne!(press_remaining(0.29), 0.);
}

#[test]
fn a_press_scales_around_the_center_and_returns() {
    let mut screen = shown_with(".onTap { emit(\"tap\") }");
    assert_eq!(screen.face_at(0.), REST);
    screen.hold_face();
    screen.scales_to(0., 1.);
    screen.scales_to(0.05, 0.5 + 0.5 * press_remaining(0.05));
    screen.scales_to(0.3, 0.5);
    assert_eq!(screen.face_at(0.3), Frame { x: 85., y: 40., width: 50., height: 20. });
    screen.scales_to(5., 0.5);
    screen.free_face();
    assert_eq!(screen.events, ["tap"]);
    screen.scales_to(5., 0.5);
    screen.scales_to(5.05, 1. - 0.5 * press_remaining(0.05));
    assert_eq!(screen.face_at(5.31), REST);
}

#[test]
fn a_press_scales_around_the_anchor() {
    let mut screen = shown_with(".anchor(.topLeading).onTap { }");
    screen.hold_face();
    assert_eq!(screen.face_at(1.), Frame { x: 60., y: 30., width: 50., height: 20. });
}

#[test]
fn a_click_shorter_than_a_frame_still_shows_the_return() {
    let mut screen = shown_with(".onTap { }");
    screen.hold_face();
    screen.free_face();
    screen.scales_to(0., 0.5);
    screen.scales_to(0.4, 1.);
}

#[test]
fn a_release_in_the_middle_of_a_press_starts_at_the_pressed_scale() {
    let mut screen = shown_with(".onTap { }");
    screen.hold_face();
    screen.scales_to(0., 1.);
    let halfway = screen.scale_at(0.05);
    assert!(halfway > 0.55 && halfway < 0.95, "{halfway}");
    screen.free_face();
    screen.scales_to(0.05, 0.5);
    screen.scales_to(0.1, 1. - 0.5 * press_remaining(0.05));
    screen.scales_to(0.4, 1.);
}

#[test]
fn a_second_press_continues_from_the_current_scale() {
    let mut screen = shown_with(".onTap { }");
    screen.hold_face();
    screen.scales_to(1., 0.5);
    screen.free_face();
    screen.frame_at(1.);
    let returning = screen.scale_at(1.04);
    assert!(returning > 0.55 && returning < 0.95, "{returning}");
    screen.hold_face();
    screen.scales_to(1.04, returning);
    assert!(screen.scale_at(1.08) < returning);
    screen.scales_to(1.4, 0.5);
}

#[test]
fn dragging_away_returns_and_coming_back_presses_again() {
    let mut screen = shown_with(".onTap { emit(\"tap\") }");
    screen.hold_face();
    screen.frame_at(1.);
    screen.drag_to(5., 5.);
    screen.scales_to(1., 0.5);
    screen.scales_to(2., 1.);
    screen.drag_to(80., 50.);
    screen.scales_to(3., 0.5);
    screen.exit();
    screen.scales_to(4., 1.);
    screen.drag_to(80., 50.);
    screen.scales_to(5., 0.5);
    screen.drag_to(5., 5.);
    screen.up(5., 5.);
    screen.scales_to(6., 1.);
    assert!(screen.events.is_empty());
}

#[test]
fn a_menu_that_took_the_opening_press_does_not_start_a_second_spring_on_release() {
    use loom_runtime::controls::batch::Input as Touch;
    let point = crate::desktop_input::at(80., 50.);
    for transferred in [false, true] {
        let mut screen = shown_with(".tapOnPress().pressOpacity(1).onTap { emit(\"menu\") }");
        screen.hold_face();
        assert_eq!(screen.events, ["menu"]);
        screen.scales_to(0.05, 0.5 + 0.5 * press_remaining(0.05));
        screen.input(&[
            Touch::PressHandlerEnd { point: Some(point) },
            Touch::DragEnd { point, threshold: 3., modifiers: 0 },
            Touch::Release { point, window_local: None, cancelled: transferred },
        ]);
        assert_eq!(screen.events, ["menu"]);
        if transferred {
            assert_eq!(screen.face_at(0.05), REST);
            assert!(!screen.wakes());
        } else {
            screen.scales_to(0.1, 1. - 0.5 * press_remaining(0.05));
            assert!(screen.wakes());
        }
        assert_eq!(screen.face_at(0.4), REST);
    }
}

#[test]
fn a_lost_release_ends_the_press() {
    let mut screen = shown_with(".onTap { }");
    screen.hold_face();
    screen.scales_to(1., 0.5);
    screen.move_to(80., 50.);
    screen.scales_to(2., 1.);
    screen.drag_to(80., 50.);
    screen.scales_to(3., 1.);
}

#[test]
fn a_drag_ends_the_press() {
    let mut screen = shown_with(".onTap { }.onDrag { emit(\"drag\", ended) }");
    screen.hold_face();
    screen.scales_to(1., 0.5);
    screen.drag_to(90., 50.);
    screen.scales_to(2., 1.);
    screen.up(90., 50.);
    screen.scales_to(3., 1.);
    assert_eq!(screen.events, ["drag false", "drag true"]);
}

#[test]
fn a_long_press_stays_pressed_until_the_release() {
    let mut screen = shown_with(".onLongPress { emit(\"hold\") }");
    screen.hold_face();
    screen.hold_until(80., 50., 1.);
    screen.scales_to(1., 0.5);
    assert_eq!(screen.events, ["hold"]);
    screen.scales_to(2., 0.5);
    screen.free_face();
    screen.scales_to(3., 1.);
}

#[test]
fn disabled_and_busy_views_do_not_react() {
    for modifiers in [".onTap { }.disabled(true)", ".onTap { }.busy(true)"] {
        let mut screen = shown_with(modifiers);
        screen.hold_face();
        screen.scales_to(1., 1.);
        screen.free_face();
        screen.scales_to(1., 1.);
    }
    for modifiers in [".onTap { }.disabled(off)", ".onTap { }.busy(off)"] {
        let mut screen = open(&format!("state off = false\n{}", button(modifiers)));
        screen.hold_face();
        screen.scales_to(1., 0.5);
        screen.set("off", Input::Bool(true));
        screen.scales_to(1., 0.5);
        screen.scales_to(2., 1.);
        screen.set("off", Input::Bool(false));
        screen.drag_to(80., 50.);
        screen.scales_to(3., 1.);
    }
}

#[test]
fn only_the_innermost_view_is_pressed() {
    let mut screen = open(
        r#"
        ZStack(alignment: .topLeading) {
            Image("outer").frame(width: 200, height: 100)
            ZStack { Image("inner").frame(width: 50, height: 50) }.frame(width: 50, height: 50).margin(leading: 60, top: 30)
                .pressScale(0.5).onTap { }
        }.frame(width: 200, height: 100).pressScale(0.8).onTap { }"#,
    );
    screen.hold_face();
    assert_eq!(screen.scale_of(1., "inner", 50.), 0.5);
    assert_eq!(screen.scale_of(1., "outer", 200.), 1.);
    screen.free_face();
    screen.down(5., 5.);
    assert!(near(screen.scale_of(2., "outer", 200.), 0.8, 1e-9));
    assert!(near(screen.scale_of(2., "inner", 50.), 0.8, 1e-9));
}

#[test]
fn a_removed_row_does_not_leave_its_press_behind() {
    let mut screen = open(
        r#"
        state rows = ["a", "b"]
        on drop() { rows = ["b"] }
        VStack(spacing: 0) {
            for row in rows key row {
                ZStack { Image(row).frame(width: 200, height: 50) }.frame(width: 200, height: 50).pressScale(0.5).onTap { emit("tap", row) }
            }
        }"#,
    );
    screen.down(100., 20.);
    assert_eq!(screen.scale_of(1., "a", 200.), 0.5);
    screen.send("drop", &[]);
    assert_eq!(screen.scale_of(1., "b", 200.), 1.);
    assert!(screen.drawn_at(1., "a").is_none());
    screen.drag_to(101., 20.);
    assert_eq!(screen.scale_of(2., "b", 200.), 1.);
    screen.up(100., 20.);
    assert!(screen.events.is_empty());
    let row = screen.drawn_at(2., "b").unwrap();
    screen.down(row.x + row.width / 2., row.y + row.height / 2.);
    assert_eq!(screen.scale_of(3., "b", 200.), 0.5);
}

#[test]
fn hit_testing_and_layout_ignore_the_scale() {
    let mut screen = shown_with(".onPress { emit(\"press\", pressed, x, y) }.onTap { emit(\"tap\") }");
    screen.down(62., 32.);
    screen.scales_to(1., 0.5);
    let face = screen.face_at(1.);
    assert!(face.x > 62. && face.y > 32.);
    screen.up(62., 32.);
    assert_eq!(screen.events, ["press true 2 2", "press false 2 2", "tap"]);
}

#[test]
fn reduced_motion_changes_the_size_at_once() {
    let mut screen = show(&button(".onTap { }"), Surface { reduces_motion: true, ..surface(200., 100.) });
    screen.hold_face();
    screen.scales_to(0., 0.5);
    screen.free_face();
    screen.scales_to(0., 1.);
}

#[test]
fn interactive_glass_keeps_its_own_feedback() {
    let mut screen = shown_with(".glass(radius: 12, interactive: true).onTap { }");
    screen.hold_face();
    screen.frame_at(0.);
    let shown = screen.scale_at(2.);
    assert!(near(shown, 1.04, 0.0001), "{shown}");
}

#[test]
fn frames_are_requested_only_while_the_view_moves() {
    for reduces_motion in [false, true] {
        let mut screen = show(&button(".onTap { }"), Surface { reduces_motion, ..surface(200., 100.) });
        let wakes = |screen: &mut Screen, time| {
            screen.frame_at(time);
            screen.wakes()
        };
        assert!(!wakes(&mut screen, 0.));
        screen.hold_face();
        let shown = [0., 0.29, 0.31, 9.].map(|time| wakes(&mut screen, time));
        assert_eq!(shown, [!reduces_motion, !reduces_motion, false, false]);
        screen.free_face();
        assert_eq!([9., 9.31].map(|time| wakes(&mut screen, time)), [!reduces_motion, false]);
    }
}

#[test]
fn a_mark_created_while_inactive_waits_at_its_first_frame() {
    let source = r##"state typing = false
        VStack(alignment: .leading, spacing: 10) {
            ZStack(alignment: .topLeading) {
                if typing {
                    Rect().fill("#ff0000").frame(width: 10, height: 10)
                        .keyframes(x: [0, 100], duration: 2, curve: "linear", repeat: true)
                }
            }.frame(width: 120, height: 10, alignment: .topLeading)
        }"##;
    let mut screen = Screen::open(source, surface(200., 160.));
    screen.surface.inactive = true;
    screen.frame_at(0.5);
    screen.set_at(1., "typing", Input::Bool(true));
    let left = |screen: &mut Screen| screen.picture().pixels.chunks(200)
        .filter_map(|line| line.iter().position(|p| p[2] > 128 && p[1] < 128)).min().unwrap();
    for time in [1., 1.4, 1.9] {
        screen.frame_at(time);
        assert!(left(&mut screen) <= 1);
        assert_eq!(screen.page.motion_schedule(), (false, f64::INFINITY));
    }
    screen.surface.inactive = false;
    for frame in 0..=24 {
        screen.frame_at(1.9 + f64::from(frame) / 60.);
        assert!(screen.wakes());
    }
    assert!(left(&mut screen).abs_diff(20) <= 1);
}

#[test]
fn a_frame_source_limits_long_gaps_and_keeps_its_requested_rate() {
    for (argument, frames) in [
        ("", &[(0., 0), (0.1, 100), (60., 350), (60.1, 450)][..]),
        ("10", &[(0., 0), (0.05, 0), (0.1, 100), (0.15, 100), (0.2, 200)][..]),
    ] {
        let source = format!("import time\nstate ms = 0 from time.frame({argument})\nText(\"\\(ms)\")");
        let mut screen = Screen::initial(&source, surface(200., 100.));
        for &(now, expected) in frames {
            screen.frame_at(now);
            assert_eq!(screen.value("ms"), loom_runtime::model::Value::Int(expected), "{argument} at {now}");
        }
    }
}

fn with_media_clock(source: &str, replies: &'static [Reply<'static>]) -> Screen {
    use loom_runtime::{host::{Kind, NamedBinding}, model::Trust};
    let clock = NamedBinding {
        name: "time.media",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 0,
        max_arguments: 0,
        replies,
    };
    let source = format!("import time\nstate startedAt = 0.0\nstate shows = false\non play() {{ startedAt = time.media() }}\n{source}");
    Screen::with_bindings(&source, surface(320., 160.), &[clock])
}

fn sliding(since: &str) -> String {
    format!(r##"Rect().fill("#ff0000").frame(width: 20, height: 20)
        .keyframes(x: [0, 200], duration: 1, curve: "linear"{since}).id("box")"##)
}

fn slides(screen: &mut Screen, time: f64, expected: f64) {
    screen.frame_at(time);
    let shown = screen.page.snapshot().unwrap();
    let element = shown.layout.element(screen.page.named_instance("box").unwrap() as usize).unwrap();
    let x = shown.layout.moving_offset_delta(element)[0];
    assert!((x - expected).abs() <= 0.01, "{time} {x}");
}

fn start_sliding(screen: &mut Screen, media: f64) {
    screen.send("play", &[]);
    screen.settle();
    assert_eq!(screen.page.session().values().double(screen.value("startedAt")), Some(media));
}

#[test]
fn a_late_view_joins_the_media_timeline_only_with_since() {
    let mut screen = with_media_clock(&format!("ZStack(alignment: .topLeading) {{
        if shows {{ {} }} else {{ {} }}
    }}.fillWidth().fillHeight()", sliding(", since: startedAt"), sliding("")), &[Reply { arguments: &[], value: Input::Double(5001.) }]);
    screen.frame_at(1.);
    screen.page.align_media(5001.);
    start_sliding(&mut screen, 5001.);
    screen.set_at(1.5, "shows", Input::Bool(true));
    slides(&mut screen, 1.5, 100.);
    screen.set("shows", Input::Bool(false));
    screen.frame_at(1.6);
    screen.set_at(3., "shows", Input::Bool(true));
    slides(&mut screen, 3., 0.);
    slides(&mut screen, 3.25, 0.);

    let source = format!("ZStack(alignment: .topLeading) {{ {} }}.fillWidth().fillHeight()", sliding(""));
    let mut screen = Screen::initial(&source, Surface { now: 3., ..surface(320., 160.) });
    slides(&mut screen, 3., 0.);
    slides(&mut screen, 3.25, 50.);
}

#[test]
fn keyframes_play_from_the_call_after_an_idle_period_and_after_their_delay() {
    for (delay, shift) in [("", 0.), (", delay: 0.5", 0.5)] {
        let view = sliding(&format!(", since: startedAt{delay}"));
        let mut screen = with_media_clock(&format!("ZStack(alignment: .topLeading) {{ {view} }}.fillWidth().fillHeight()"), &[Reply { arguments: &[], value: Input::Double(5007.) }]);
        slides(&mut screen, 0., 0.);
        slides(&mut screen, 2., 0.);
        screen.page.align_media(5002.);
        screen.now = 7.;
        start_sliding(&mut screen, 5007.);
        slides(&mut screen, 7.25 + shift, 50.);
        slides(&mut screen, 7.75 + shift, 150.);
        slides(&mut screen, 9., 0.);
    }
}

#[test]
fn a_press_scale_is_reset_when_the_view_or_its_parent_is_hidden() {
    let mut seen = Vec::new();
    for (suffix, parent) in [(".hidden(off)", ""), ("", ".hidden(off)"), (".opacity(off ? 0 : 1)", ""), ("", ".opacity(off ? 0 : 1)")] {
        let mut screen = open(&format!(r#"
state off = false
ZStack {{ {} }}{parent}
"#, button(&format!(".onTap {{ emit(\"tap\") }}{suffix}"))));
        screen.hold_face();
        screen.scales_to(1., 0.5);
        screen.set("off", Input::Bool(true));
        screen.frame_at(1.1);
        screen.frame_at(2.);
        screen.set("off", Input::Bool(false));
        seen.push(screen.scale_at(3.));
        screen.free_face();
    }
    assert_eq!(seen, [1.;4]);
}
