use super::audio::lock;
#[cfg(target_os = "linux")]
use super::{drag_out, portal, previewer};
#[cfg(target_os = "windows")]
use super::{pictures::local_item, processes, workspace::workspace_path};
#[cfg(target_os = "windows")]
use loom_win32_shell::{
    assistive::owned_window,
    preview::{PreviewHost, is_safe_regular_file, preview_handler_clsid, validate_path},
};
use safer_ffi::prelude::*;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::{mem, sync::Mutex};
#[cfg(target_os = "windows")]
use winsafe::HWND;

type Ended = extern "C" fn(u32, bool);

#[cfg(target_os = "windows")]
static HOST: Mutex<Option<PreviewHost>> = Mutex::new(None);
static PREVIEWS: Mutex<Previews> = Mutex::new(Previews { shown: None, waits: false, visible: false });

#[derive(Debug, PartialEq)]
enum Place {
    Previewer(String),
    #[cfg(target_os = "windows")]
    Folder,
}

#[derive(Clone, Copy)]
struct Preview {
    id: u32,
    ended: Ended,
}

impl Preview {
    fn end(self, refused: bool) {
        (self.ended)(self.id, refused);
    }
}

struct Previews {
    shown: Option<Preview>,
    waits: bool,
    visible: bool,
}

impl Previews {
    fn finish(&mut self) -> Option<Preview> {
        self.shown.take()
    }

    fn open(&mut self, preview: Preview) -> Option<Preview> {
        self.waits = true;
        self.shown.replace(preview)
    }

    fn replied(&mut self, id: u32, accepted: bool) -> Option<Preview> {
        self.shown.filter(|shown| shown.id == id && mem::take(&mut self.waits) && !accepted)?;
        self.finish()
    }

    fn changed(&mut self, visible: bool) -> Option<Preview> {
        let closed = mem::replace(&mut self.visible, visible) && !visible;
        if closed { self.finish() } else { None }
    }

    fn hide(&mut self) -> Option<Preview> {
        let hidden = self.finish();
        self.visible &= hidden.is_none();
        hidden
    }
}

#[cfg(target_os = "windows")]
fn share_item(path: &str) -> bool {
    let Some(names) = path.strip_prefix(r"\\") else { return false };
    let mut folders = names.split('\\').skip(1);
    let share = folders.next().unwrap_or_default().to_ascii_lowercase();
    folders.next().is_some() && share != "pipe" && share != "mailslot" && local_item(&format!(r"C:\{names}"))
}

#[cfg(target_os = "windows")]
fn place(address: &str) -> Option<Place> {
    let path = workspace_path(address).filter(|_| !address.ends_with('/'))?;
    if share_item(&path) {
        return Some(Place::Folder);
    }
    local_item(&path).then_some(Place::Previewer(path))
}

#[cfg(target_os = "linux")]
fn place(address: &str) -> Option<Place> {
    let path = portal::file_path(address)?;
    std::fs::metadata(&path).ok()?.is_file().then(|| Place::Previewer(drag_out::uri(Path::new(&path))))
}

fn visibility_changed(visible: bool) {
    let closed = lock(&PREVIEWS).changed(visible);
    if let Some(preview) = closed {
        preview.end(false);
    }
}

#[cfg(target_os = "windows")]
fn dpi(owner: u64) -> u32 {
    owned_window(owner)
        .and_then(|window| processes::find(window.0 as u64))
        .unwrap_or_else(HWND::GetDesktopWindow)
        .GetDpiForWindow()
        .max(96)
}

#[cfg(target_os = "windows")]
fn show_file(path: String, title: String, owner: u64, reply: impl FnOnce(bool) + Send + Clone + 'static) {
    let can_preview = validate_path(&path).is_some_and(|extension| is_safe_regular_file(&path) && preview_handler_clsid(&extension).is_some());
    let mut host = lock(&HOST);
    if host.is_none() && can_preview {
        *host = PreviewHost::start(visibility_changed);
    }
    let answer = reply.clone();
    let started = host.as_ref().is_some_and(|host| host.show(path, title, owner, dpi(owner), reply));
    drop(host);
    if !started {
        answer(false);
    }
}

#[cfg(target_os = "linux")]
fn show_file(uri: String, _title: String, _owner: u64, reply: impl FnOnce(bool) + Send + 'static) {
    previewer::show(uri, visibility_changed, reply);
}

#[cfg(target_os = "windows")]
fn hide_host() {
    if let Some(host) = lock(&HOST).as_ref() {
        host.hide();
    }
}

#[cfg(target_os = "linux")]
fn hide_host() {
    previewer::hide();
}

#[ffi_export]
pub fn loom_file_preview_show(id: u32, owner: u64, address: char_p::Ref<'_>, title: char_p::Ref<'_>, ended: Ended) {
    let preview = Preview { id, ended };
    let path = match place(address.to_str()) {
        Some(Place::Previewer(path)) => path,
        elsewhere => {
            loom_file_preview_hide();
            return preview.end(elsewhere.is_some());
        }
    };
    let previous = lock(&PREVIEWS).open(preview);
    if let Some(previous) = previous {
        previous.end(false);
    }
    show_file(path, title.to_string(), owner, move |accepted| {
        let refused = lock(&PREVIEWS).replied(id, accepted);
        if let Some(preview) = refused {
            preview.end(true);
        }
    });
}

#[ffi_export]
pub fn loom_file_preview_hide() {
    let Some(preview) = lock(&PREVIEWS).hide() else { return };
    hide_host();
    preview.end(false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::media::tests::exclusive;
    #[cfg(target_os = "windows")]
    use crate::desktop::pasteboard::windows::file_address;
    use std::sync::mpsc::{Receiver, Sender, channel};
    #[cfg(target_os = "windows")]
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process, thread,
        time::{Duration, Instant},
    };
    #[cfg(target_os = "windows")]
    use winsafe::co;

    static ENDS: Mutex<Option<Sender<(u32, bool)>>> = Mutex::new(None);

    extern "C" fn ended(id: u32, refused: bool) {
        if let Some(ends) = lock(&ENDS).as_ref() {
            let _ = ends.send((id, refused));
        }
    }

    fn fresh() -> Previews {
        Previews { shown: None, waits: false, visible: false }
    }

    fn preview(id: u32) -> Preview {
        Preview { id, ended }
    }

    fn id(preview: Option<Preview>) -> Option<u32> {
        preview.map(|preview| preview.id)
    }

    fn stop() {
        #[cfg(target_os = "windows")]
        {
            let host = lock(&HOST).take();
            drop(host);
        }
        *lock(&PREVIEWS) = fresh();
    }

    fn listen() -> Receiver<(u32, bool)> {
        stop();
        let (send, ends) = channel();
        *lock(&ENDS) = Some(send);
        ends
    }

    fn show(id: u32, address: &str, title: &str) {
        let (address, title) = (char_p::Box::try_from(address.to_owned()).unwrap(), char_p::Box::try_from(title.to_owned()).unwrap());
        loom_file_preview_show(id, 0, address.as_ref(), title.as_ref(), ended);
    }

    #[cfg(target_os = "windows")]
    fn file(name: &str, content: &[u8]) -> (PathBuf, String) {
        let file = env::temp_dir().join(format!("loom-preview-{}-{name}", process::id()));
        fs::write(&file, content).unwrap();
        let address = address(&file);
        (file, address)
    }

    #[cfg(target_os = "windows")]
    fn address(file: &Path) -> String {
        file_address(file.to_str().unwrap()).unwrap()
    }

    #[cfg(target_os = "windows")]
    fn becomes(done: impl Fn() -> bool) -> bool {
        let begun = Instant::now();
        while !done() && begun.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[cfg(target_os = "windows")]
    fn accepted() -> bool {
        becomes(|| {
            let previews = lock(&PREVIEWS);
            !previews.waits && previews.visible
        })
    }

    #[test]
    fn a_closed_window_ends_the_preview_once() {
        let mut previews = fresh();
        assert_eq!(id(previews.open(preview(1))), None);
        assert_eq!(id(previews.replied(1, true)), None);
        assert_eq!([false, true, false, false].map(|visible| id(previews.changed(visible))), [None, None, Some(1), None]);
    }

    #[test]
    fn replacing_a_preview_closes_the_previous_and_ignores_its_late_answer() {
        let mut previews = fresh();
        previews.open(preview(1));
        previews.changed(true);
        assert_eq!(id(previews.open(preview(2))), Some(1));
        assert_eq!(id(previews.replied(1, false)), None);
        assert_eq!(id(previews.changed(false)), Some(2));
    }

    #[test]
    fn hiding_ends_the_preview_once_and_ignores_its_late_answer() {
        let mut previews = fresh();
        assert_eq!(id(previews.hide()), None);
        previews.open(preview(1));
        assert_eq!(id(previews.hide()), Some(1));
        assert_eq!(id(previews.replied(1, false)), None);
        assert_eq!(id(previews.hide()), None);
    }

    #[test]
    fn closing_the_hidden_window_does_not_end_the_next_preview() {
        let mut previews = fresh();
        previews.open(preview(1));
        previews.changed(true);
        assert_eq!(id(previews.hide()), Some(1));
        previews.open(preview(2));
        assert_eq!(id(previews.changed(false)), None);
        assert_eq!(id(previews.hide()), Some(2));
    }

    #[test]
    fn only_the_first_answer_can_refuse_a_file() {
        let mut previews = fresh();
        previews.open(preview(1));
        assert_eq!(id(previews.replied(1, false)), Some(1));
        assert_eq!(id(previews.replied(1, false)), None);
        previews.open(preview(2));
        assert_eq!(id(previews.replied(2, true)), None);
        assert_eq!(id(previews.replied(2, false)), None);
        assert_eq!(id(previews.shown), Some(2));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn local_files_are_previewed_and_network_files_are_shown_in_their_folder() {
        for (address, path) in [("file:///C:/Docs/a%20%231.pdf", r"C:\Docs\a #1.pdf"), ("file://localhost/D:/Media/photo.png", r"D:\Media\photo.png")] {
            assert_eq!(place(address), Some(Place::Previewer(path.to_owned())), "{address}");
        }
        for address in ["file://Mac/Home/Downloads/a%20b.pdf", "file:////Mac/Home/Downloads/a%20b.pdf"] {
            assert_eq!(place(address), Some(Place::Folder), "{address}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn folders_shares_and_remote_addresses_are_rejected() {
        let mut rejected = ["https://telegram.org/a.pdf", "file:///C:/", "file://server/share", "file://server/pipe/a.pdf", "file:///tmp/a.pdf", "file:///C:/Docs/"]
            .map(str::to_owned)
            .to_vec();
        for folder in ["file://server/share/", "file:///C:/Docs/"] {
            for name in [
                "folder/", "CON.txt", "../a.pdf", "a%2Fb.pdf", "a.pdf:stream", "a%00b.pdf", "a%7Fb.pdf", "a%5Cb.pdf", "%2e%2e/a.pdf", "./a.pdf", "a.pdf?x=1",
                "a.pdf#top",
            ] {
                rejected.push(format!("{folder}{name}"));
            }
        }
        for address in rejected {
            assert_eq!(place(&address), None, "{address}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_file_that_is_not_previewed_ends_the_open_preview_first() {
        let _guard = exclusive();
        let ends = listen();
        for (id, address, refused) in [(2, "file://server/mailslot/b.pdf", false), (3, "file://Mac/Home/b.pdf", true)] {
            *lock(&PREVIEWS) = Previews { shown: Some(preview(1)), waits: false, visible: true };
            show(id, address, "b");
            assert_eq!(ends.try_iter().collect::<Vec<_>>(), [(1, false), (id, refused)]);
            assert!(!lock(&PREVIEWS).visible);
        }
        stop();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn files_that_no_previewer_reads_are_refused_without_a_window() {
        let _guard = exclusive();
        let ends = listen();
        let (unknown, unknown_address) = file("a.loom_nonexistent_ext_999", b"unknown");
        for address in [unknown_address.as_str(), "file:///C:/nonexistent/missing.rtf"] {
            show(1, address, "Title");
        }
        fs::remove_file(unknown).unwrap();
        assert_eq!(ends.try_iter().collect::<Vec<_>>(), [(1, true); 2]);
        assert!(lock(&HOST).is_none() && lock(&PREVIEWS).shown.is_none());
        stop();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_minimized_preview_comes_back_for_the_next_file() {
        let _guard = exclusive();
        if preview_handler_clsid(".rtf").is_none() {
            return;
        }
        let ends = listen();
        let (file, address) = file("minimized.rtf", br"{\rtf1\ansi Hello again.\par}");
        let name = format!("loom_minimized_preview_{}", process::id());

        show(1, &address, &name);
        assert!(accepted());
        let window = HWND::FindWindow(None, Some(&name)).unwrap().unwrap();
        window.ShowWindow(co::SW::SHOWMINNOACTIVE);
        assert!(window.IsIconic());
        show(2, &address, &name);
        assert!(accepted());
        let minimized = window.IsIconic();

        stop();
        let _ = fs::remove_file(&file);
        assert!(!minimized);
        assert_eq!(ends.try_iter().collect::<Vec<_>>(), [(1, false)]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn ffi_previews_real_rtf_and_hides_cleanly() {
        let _guard = exclusive();
        if preview_handler_clsid(".rtf").is_none() {
            return;
        }
        let ends = listen();
        let (file, address) = file("real.rtf", br"{\rtf1\ansi Hello FFI preview.\par}");
        let name = format!("loom_real_preview_{}", process::id());

        show(42, &address, &name);
        assert!(accepted());
        let window = HWND::FindWindow(None, Some(&name)).unwrap().unwrap();
        assert!(window.IsWindowVisible());
        loom_file_preview_hide();
        assert!(becomes(|| !window.IsWindowVisible()));
        show(43, &address, &name);
        assert!(accepted());
        assert!(window.IsWindowVisible());

        stop();
        let _ = fs::remove_file(&file);
        assert_eq!(ends.try_iter().collect::<Vec<_>>(), [(42, false)]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_files_are_previewed_and_folders_or_remote_addresses_are_rejected() {
        let folder = crate::desktop::test_folder::TestFolder::new();
        folder.write("report #1.pdf", "pdf");
        let file = folder.path("report #1.pdf");
        let expected = drag_out::uri(Path::new(&file));
        assert_eq!(place(&expected), Some(Place::Previewer(expected.clone())));
        let localhost = expected.replacen("file://", "file://localhost", 1);
        assert_eq!(place(&localhost), Some(Place::Previewer(expected)));
        assert_eq!(place(&drag_out::uri(Path::new(&folder.path("")))), None);
        for rejected in [
            "https://telegram.org/a.pdf",
            "file://remote/tmp/a.pdf",
            "file:///tmp/definitely-missing-loom-preview-file",
            "file:///tmp/a.pdf?x=1",
            "file:///tmp/a.pdf#top",
            "file:///tmp/a%2Fb.pdf",
            "file:///tmp/a%00b.pdf",
        ] {
            assert_eq!(place(rejected), None, "{rejected}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_is_not_previewed_ends_the_open_preview_first() {
        let _guard = exclusive();
        let ends = listen();
        let folder = crate::desktop::test_folder::TestFolder::new();
        folder.write("present.txt", "ok");
        for (id, address) in [(2, drag_out::uri(Path::new(&folder.path("")))), (3, "https://telegram.org/a.pdf".to_owned())] {
            *lock(&PREVIEWS) = Previews { shown: Some(preview(1)), waits: false, visible: true };
            show(id, &address, "b");
            assert_eq!(ends.try_iter().collect::<Vec<_>>(), [(1, false), (id, false)]);
            assert!(!lock(&PREVIEWS).visible);
        }
        stop();
    }
}
