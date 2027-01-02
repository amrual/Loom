mod access;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod address;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod answer;
#[cfg(target_os = "linux")]
mod activation;
#[cfg(target_os = "linux")]
mod awake;
#[cfg(target_os = "windows")]
#[path = "awake/windows.rs"]
mod awake;
mod audio;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod camera;
#[cfg(target_os = "linux")]
mod capture_devices;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod appearance;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod assistive;
#[cfg(target_os = "windows")]
mod capabilities;
#[cfg(target_os = "windows")]
#[path = "capture_devices/windows.rs"]
mod capture_devices;
#[cfg(target_os = "windows")]
mod hello;
#[cfg(target_os = "windows")]
mod passkey_creation;
mod clipboard;
mod inherited;
#[cfg(any(target_os = "windows", test))]
mod dialog_rules;
#[cfg(target_os = "windows")]
mod dialogs;
#[cfg(target_os = "windows")]
mod arrangement;
#[cfg(target_os = "windows")]
mod displays;
mod backdrop;
mod blend;
mod drag_out;
mod door;
mod drops;
#[cfg(any(target_os = "windows", test))]
mod badge;
mod carry;
mod blur;
#[cfg(target_os = "linux")]
mod bus;
mod field;
mod fonts;
mod frame;
mod frame_log;
#[cfg(feature = "redraw_log")]
pub(crate) mod redraw_log;
#[cfg(any(target_os = "windows", test))]
mod file_name;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod device_model;
#[cfg(target_os = "linux")]
mod file_types;
#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod icon_theme;
#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod test_folder;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod desktop_program;
#[cfg(target_os = "linux")]
mod entries;
#[cfg(target_os = "windows")]
#[path = "entries/windows.rs"]
mod entries;
#[cfg(target_os = "linux")]
mod fprint;
mod glass;
mod glide;
mod group;
mod held_keys;
mod idle;
mod image_cache;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod kept_sounds;
#[cfg(target_os = "linux")]
mod keyboard;
#[cfg(target_os = "linux")]
mod launcher;
#[cfg(target_os = "windows")]
mod layouts;
#[cfg(target_os = "windows")]
mod location;
#[cfg(feature = "capture")]
mod lifecycle;
mod loom_shader;
mod media;
#[cfg(target_os = "linux")]
mod memory;
#[cfg(target_os = "linux")]
mod microphone;
#[cfg(target_os = "linux")]
mod monitors;
#[cfg(target_os = "windows")]
mod network;
mod page_json;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod page_keys;
mod panes;
#[cfg(target_os = "linux")]
mod parent;
mod passes;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod pasteboard;
#[cfg(all(test, not(any(target_os = "linux", target_os = "windows"))))]
mod pasteboard {
    type Contents = Vec<(String, std::sync::Arc<[u8]>)>;
    pub(super) mod windows;
}
#[cfg(target_os = "windows")]
mod pictures;
mod pinch;
mod place;
mod pointer;
mod pointer_lock;
#[cfg(target_os = "windows")]
mod movie;
#[cfg(target_os = "linux")]
mod notifications;
#[cfg(target_os = "windows")]
mod notify_icon;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod now_playing;
#[cfg(target_os = "linux")]
mod player;
#[cfg(feature = "desktop")]
pub mod program;
#[cfg(target_os = "linux")]
mod programs;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod power;
#[cfg(target_os = "linux")]
mod previewer;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod proxy;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod preview;
#[cfg(target_os = "windows")]
mod processes;
#[cfg(target_os = "linux")]
mod process_usage;
#[cfg(target_os = "windows")]
mod protection;
#[cfg(target_os = "windows")]
mod resources;
mod screen_reader;
#[cfg(target_os = "windows")]
mod screen_sources;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod screens;
mod scroll;
#[cfg(target_os = "linux")]
mod search;
#[cfg(target_os = "linux")]
mod secrets;
#[cfg(target_os = "linux")]
mod selection;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod session;
mod shade;
mod shader;
mod shader_code;
mod shader_fill;
mod shader_texture;
#[cfg(target_os = "windows")]
mod share;
mod shield;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod shortcuts;
mod silhouette;
#[cfg(target_os = "linux")]
mod sound_player;
#[cfg(target_os = "linux")]
mod sound_theme;
#[cfg(target_os = "windows")]
mod sound_rate;
#[cfg(target_os = "windows")]
mod sounds;
#[cfg(target_os = "windows")]
mod speaker;
#[cfg(target_os = "windows")]
mod speech;
mod spelling;
mod stage;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod still;
mod stay;
mod surface;
#[cfg(target_os = "windows")]
mod taskbar;
mod text;
#[cfg(target_os = "linux")]
mod thumbnails;
#[cfg(target_os = "windows")]
mod time_zone;
#[cfg(target_os = "windows")]
mod toast_rules;
#[cfg(target_os = "windows")]
mod toasts;
mod touch;
#[cfg(target_os = "windows")]
mod trace;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod tray_menu;
mod turn;
#[cfg(target_os = "windows")]
mod transport;
#[cfg(target_os = "windows")]
mod transport_rules;
#[cfg(target_os = "linux")]
mod wayland_queue;
#[cfg(target_os = "windows")]
mod web;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod web_address;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod web_page;
#[cfg(any(target_os = "windows", all(target_os = "linux", test)))]
mod web_visits;
#[cfg(target_os = "linux")]
mod webkit;
mod window;
#[cfg(target_os = "windows")]
mod window_handle;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod window_icon;
#[cfg(target_os = "windows")]
mod windows_microphone;
mod wheel_press;
mod wm;
#[cfg(target_os = "windows")]
mod workspace;

#[cfg(feature = "capture")]
pub fn surface_lifecycle() -> bool {
    lifecycle::check()
}

#[cfg(feature = "desktop")]
pub use stage::runtime_render;
#[cfg(all(test, feature = "capture"))]
mod tooltip_modal_box_tests;
#[cfg(all(test, feature = "capture"))]
#[path = "../../../../rust/render/row_replay_tests.rs"]
mod row_replay_tests;
