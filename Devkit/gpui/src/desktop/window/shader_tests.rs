use super::{loom_host_attend, loom_host_keep_shaders, loom_host_quit, install_hooks, loom_host_run, loom_host_signal};
use std::{
    env,
    ffi::CString,
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(60);

extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}
extern "C" fn leave() {
    loom_host_quit();
}

#[test]
#[ignore = "needs a visible desktop"]
fn a_program_keeps_its_glass_shaders_in_the_folder_it_names() {
    let folder = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(format!("loom-shaders-{}", std::process::id()));
    let kept = folder.clone();
    let waiting = thread::spawn(move || {
        let end = Instant::now() + PATIENCE;
        let count = || fs::read_dir(&kept).map_or(0, |files| files.flatten().filter(|file| file.path().extension().is_some_and(|kind| kind == "dxbc")).count());
        while count() == 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
        }
        loom_host_signal();
        count()
    });
    loom_host_attend(leave);
    loom_host_keep_shaders(CString::new(folder.to_str().unwrap()).unwrap().as_c_str().into());
    install_hooks(frame, mouse, scroll, key);
    let ended = loom_host_run(c"Loom shader test".into(), 300., 200., c"".into());
    let count = waiting.join().unwrap();
    let _ = fs::remove_dir_all(folder);
    assert!(ended && count > 0, "{count} shaders");
}
