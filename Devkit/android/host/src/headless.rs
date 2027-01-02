use safer_ffi::prelude::*;

#[ffi_export]
pub fn loom_cursor_visible(_visible: bool) {}

#[ffi_export]
pub fn loom_host_on_tick(_tick: extern "C" fn() -> f64) {}

#[ffi_export]
pub fn loom_host_cut(_x: u32, _y: u32, _width: u32, _height: u32) {}

#[ffi_export]
pub fn loom_host_send_text(_kind: u32, _text: char_p::Ref<'_>, _start: u32, _end: u32) {}

#[ffi_export]
pub fn loom_host_send_mouse(_kind: u32, _x: f32, _y: f32, _secondary: bool, _clicks: u32) {}

#[ffi_export]
pub fn loom_host_send_scroll(_x: f32, _y: f32, _dx: f32, _dy: f32) {}

#[ffi_export]
pub fn loom_host_send_swipe(_x: f32, _y: f32, _dx: f32) {}

#[ffi_export]
pub fn loom_host_send_pinch(_x: f32, _y: f32, _scale: f32) {}

#[ffi_export]
pub fn loom_host_send_files(_x: f32, _y: f32, _paths: char_p::Ref<'_>, _released: bool) {}

#[ffi_export]
pub fn loom_host_send_key(_text: char_p::Ref<'_>, _typed: bool, _held: bool) -> bool {
    false
}

#[ffi_export]
pub fn loom_host_send_key_up(_text: char_p::Ref<'_>) -> bool {
    false
}

#[ffi_export]
pub fn loom_host_capture(
    _path: char_p::Ref<'_>,
    _width: f32,
    _height: f32,
    _scale: f32,
    _frame: extern "C" fn(f32, f32, f32, f64),
    _mouse: extern "C" fn(u32, f32, f32, u32, u32, u32),
    _scroll: extern "C" fn(f32, f32, f32, f32, bool, u32),
    _key: extern "C" fn(u32, u32, u32),
    _step: extern "C" fn(u32) -> f64,
) -> bool {
    false
}
