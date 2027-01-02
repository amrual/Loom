use super::{PREPARED, loom_host_attend, loom_host_quit, install_hooks, loom_host_run, loom_host_signal, platform, prepare};
use crate::desktop::media;
use std::cell::RefCell;
use winsafe::{EnumThreadWindows, GetCurrentThreadId};

thread_local! {
    static WHILE_OPEN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}
extern "C" fn attend() {
    WHILE_OPEN.set(platform_windows());
    loom_host_quit();
}

fn platform_windows() -> Vec<usize> {
    let mut found = Vec::new();
    let _ = EnumThreadWindows(GetCurrentThreadId(), |window| {
        if window.GetClassName().is_ok_and(|class| class == "GPUI::PlatformWindow") {
            found.push(window.ptr() as usize);
        }
        true
    });
    found
}

fn runs() -> bool {
    loom_host_signal();
    install_hooks(frame, mouse, scroll, key);
    loom_host_run(c"Prepared".into(), 480., 320., c"".into())
}

#[test]
fn the_window_opens_on_the_platform_that_was_prepared_when_the_host_attended() {
    let _guard = media::tests::exclusive();
    loom_host_attend(attend);
    let prepared = platform_windows();
    assert_eq!(prepared.len(), 1);
    loom_host_attend(attend);
    assert_eq!(platform_windows(), prepared);
    assert!(runs());
    assert_eq!(WHILE_OPEN.take(), prepared);
    assert!(runs(), "a second run creates its own platform");
    assert_eq!(WHILE_OPEN.take().len(), 1);
}

#[test]
fn a_platform_that_cannot_be_prepared_is_created_by_the_run() {
    let _guard = media::tests::exclusive();
    prepare(|| panic!("no platform yet"));
    assert!(PREPARED.take().is_none());
    assert!(platform_windows().is_empty());
    let created = platform();
    assert_eq!(platform_windows().len(), 1);
    drop(created);
}
