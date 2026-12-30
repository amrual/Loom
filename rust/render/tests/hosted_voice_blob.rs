#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::{SlotId, Trust},
    session::{Event, Input},
    page::{Page, Surface},
};

struct Host;
impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer { unreachable!() }
    fn image(&mut self, _: &str) -> Size { Size::default() }
}

const BLOB: &str = "VoiceBlob(level: 0.5, animated: true).frame(width: 100, height: 100)";

fn open(source: &str) -> (Page<'static>, Surface) {
    let options = Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
    let surface = Surface { viewport: Size { width: 100., height: 100. }, renders_frames: true, ..Surface::default() };
    let page = Page::open_scene_only_with_environment(&bytes, Trust::App, &[], &[], Default::default(), surface, &mut Host).unwrap();
    (page, surface)
}

fn check(body: &str, times: &[f64], wakes: bool) {
    let (mut page, mut surface) = open(&format!("VStack(spacing: 0) {{ {body} }}"));
    for &time in times {
        surface.now = time;
        let snapshot = page.step(&[], &[], surface, &mut Host).unwrap();
        assert_eq!(snapshot.display.drawing().unwrap().next_wake(), wakes.then_some(1. / 60.), "{body} at {time}");
    }
}

#[test]
fn the_blob_below_the_window_needs_no_frames() {
    check(&format!("ScrollView {{ Rect().frame(width: 100, height: 110); {BLOB} }}.frame(width: 100, height: 100)"), &[0., 1.], false);
}

#[test]
fn the_blob_partly_inside_the_window_still_needs_frames() {
    check(&format!("ScrollView {{ Rect().frame(width: 100, height: 50); {BLOB} }}.frame(width: 100, height: 100)"), &[0., 1.], true);
}

#[test]
fn an_oversized_circle_can_reach_back_into_the_window() {
    check(r#"ScrollView {
        Rect().frame(width: 100, height: 110)
        VoiceBlob(level: 1, animated: true, blobs: [[1.5, 2], [0, 0], [0, 0]]).frame(width: 100, height: 100)
    }.frame(width: 100, height: 100)"#, &[0.], true);
}

#[test]
fn a_wide_circle_can_reach_up_into_the_window() {
    check(r#"ScrollView {
        Rect().frame(width: 100, height: 110)
        VoiceBlob(level: 1, animated: true, blobs: [[0.8, 1], [0, 0], [0, 0]]).frame(width: 100, height: 40)
    }.frame(width: 100, height: 100)"#, &[0.], true);
}

#[test]
fn a_wave_can_spring_past_the_edge_of_its_frame() {
    check(r#"ScrollView {
        Rect().frame(width: 100, height: 100)
        VoiceBlob(level: 0.45, animated: true, blobs: [[0, 0], [0, 0], [1, 1]]).frame(width: 100, height: 100)
    }.frame(width: 100, height: 100)"#, &[0., 0.237], true);
}

#[test]
fn a_hidden_blob_needs_no_frames() {
    check(&format!("{BLOB}.hidden(true)"), &[0., 1.], false);
}

#[test]
fn a_visible_blob_needs_frames() {
    check(BLOB, &[0., 1., 60.], true);
}

#[test]
fn a_shrinking_outline_keeps_moving_until_it_leaves_the_window() {
    let (mut page, mut surface) = open(r#"state height = 200
        VStack(spacing: 0) {
            ScrollView {
                Rect().frame(width: 100, height: 110)
                VoiceBlob(level: 0.5, animated: true).frame(width: 100, height: height).id("voice")
            }.frame(width: 100, height: 100)
        }"#);
    surface.now = 1.;
    let before = page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(before.display.drawing().unwrap().next_wake(), None);
    let change = [Event::Set(SlotId(0), Input::Int(100))];
    let resized = page.step(&change, &[], surface, &mut Host).unwrap();
    assert_eq!(resized.display.drawing().unwrap().next_wake(), Some(1. / 60.));
    surface.now = 2.;
    let after = page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(after.display.drawing().unwrap().next_wake(), None);
}

#[test]
fn a_wave_shrinking_during_its_first_spring_keeps_waking_until_it_can_reach_the_window() {
    let (mut page, mut surface) = open(r#"state height = 300
        VStack(spacing: 0) {
            ScrollView {
                Rect().frame(width: 100, height: 110)
                VoiceBlob(level: 0.5, animated: true).frame(width: 100, height: height).id("voice")
            }.frame(width: 100, height: 100)
        }"#);
    surface.now = 0.01;
    let before = page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(before.display.drawing().unwrap().next_wake(), None);
    let change = [Event::Set(SlotId(0), Input::Int(100))];
    let resized = page.step(&change, &[], surface, &mut Host).unwrap();
    let at_resize = resized.display.drawing().unwrap().next_wake();
    surface.now = 0.237;
    let peak = page.step(&[], &[], surface, &mut Host).unwrap();
    let at_peak = peak.display.drawing().unwrap().next_wake();
    assert_eq!((at_resize, at_peak), (Some(1. / 60.), Some(1. / 60.)));
    surface.now = 2.;
    let after = page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(after.display.drawing().unwrap().next_wake(), None);
}

#[test]
fn a_wave_resized_while_paused_can_reach_the_window_after_resuming() {
    let (mut page, mut surface) = open(r#"state height = 300
        state active = true
        VStack(spacing: 0) {
            ScrollView {
                Rect().frame(width: 100, height: 110)
                VoiceBlob(level: 0.5, animated: active).frame(width: 100, height: height).id("voice")
            }.frame(width: 100, height: 100)
        }"#);
    surface.now = 1.;
    let _ = page.step(&[], &[], surface, &mut Host).unwrap();
    let pause = [Event::Set(SlotId(1), Input::Bool(false))];
    let _ = page.step(&pause, &[], surface, &mut Host).unwrap();
    surface.now = 2.;
    let change = [Event::Set(SlotId(0), Input::Int(100))];
    let resized = page.step(&change, &[], surface, &mut Host).unwrap();
    assert_eq!(resized.display.drawing().unwrap().next_wake(), None);
    surface.now = 3.;
    let resume = [Event::Set(SlotId(1), Input::Bool(true))];
    let resumed = page.step(&resume, &[], surface, &mut Host).unwrap();
    assert_eq!(resumed.display.drawing().unwrap().next_wake(), Some(1. / 60.));
    surface.now = 4.;
    let after = page.step(&[], &[], surface, &mut Host).unwrap();
    assert_eq!(after.display.drawing().unwrap().next_wake(), None);
}
