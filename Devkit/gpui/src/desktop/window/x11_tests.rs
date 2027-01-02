use super::{
    super::{
        drag_out, field, pasteboard, place,
        window_icon::loom_window_icon_push,
        wm::{LoomHostLimits, make_borderless, loom_host_limit_window, loom_host_stay_on_top},
    },
    loom_host_attend, loom_host_paste, install_hooks, loom_host_run, loom_host_signal,
};
use std::{
    env,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME,
    connection::Connection as _,
    properties::WmSizeHints,
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _,
            CreateWindowAux, EventMask, GrabMode, GrabStatus, MapState, PropMode,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
        },
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const PATIENCE: Duration = Duration::from_secs(10);
const CELL: &str = "a cell of a table";

static PASTED: AtomicBool = AtomicBool::new(false);
static RESETS: AtomicBool = AtomicBool::new(false);
static LOWERS: AtomicBool = AtomicBool::new(false);
static GROWS: AtomicBool = AtomicBool::new(false);
static PRESSES: Mutex<Vec<u32>> = Mutex::new(Vec::new());

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        MANAGER_COPY,
        TARGETS,
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _MOTIF_WM_HINTS,
        _NET_WM_ICON,
        _NET_WM_MOVERESIZE,
        _NET_WM_NAME,
        _NET_WM_PING,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        PNG: b"image/png",
    }
}

pub struct Desktop {
    connection: RustConnection,
    root: Window,
    atoms: Atoms,
}

pub struct Opened<'a> {
    desktop: &'a Desktop,
    pub window: Window,
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        self.desktop.ask(self.window, self.desktop.atoms.WM_DELETE_WINDOW);
    }
}

impl Desktop {
    fn connect() -> Self {
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("DISPLAY").unwrap());
        let (connection, index) = RustConnection::connect(None).unwrap();
        let root = connection.setup().roots[index].root;
        let atoms = Atoms::new(&connection).unwrap().reply().unwrap();
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        connection.change_window_attributes(root, &events).unwrap().check().unwrap();
        Self { connection, root, atoms }
    }

    fn event(&self, end: Instant) -> Option<Event> {
        while Instant::now() < end {
            if let Some(event) = self.connection.poll_for_event().unwrap() {
                return Some(event);
            }
            thread::sleep(Duration::from_millis(2));
        }
        None
    }

    pub fn window(&self, title: &str) -> Opened<'_> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            for window in self.connection.query_tree(self.root).unwrap().reply().unwrap().children {
                let name = self.connection.get_property(false, window, self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING, 0, 64).unwrap().reply();
                if name.is_ok_and(|name| name.value == title.as_bytes()) {
                    return Opened { desktop: self, window };
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("no window {title}");
    }

    fn ask(&self, window: Window, protocol: Atom) {
        let request = ClientMessageEvent::new(32, window, self.atoms.WM_PROTOCOLS, [protocol, CURRENT_TIME, window, 0, 0]);
        self.connection.send_event(false, window, EventMask::NO_EVENT, request).unwrap().check().unwrap();
    }

    fn message(&self, kind: Atom, window: Window) -> [u32; 5] {
        let end = Instant::now() + PATIENCE;
        let found = std::iter::from_fn(|| self.event(end)).find_map(|event| match event {
            Event::ClientMessage(message) if message.type_ == kind && message.window == window => Some(message.data.as_data32()),
            _ => None,
        });
        found.expect("no message for the window manager")
    }

    fn click(&self, kind: u8) {
        self.connection.xtest_fake_input(kind, 1, 0, x11rb::NONE, 0, 0, 0).unwrap().check().unwrap();
    }

    fn width(&self, window: Window) -> u16 {
        self.connection.get_geometry(window).unwrap().reply().unwrap().width
    }

    fn icon(&self, window: Window, shown: bool) -> Vec<u32> {
        let end = Instant::now() + PATIENCE;
        loop {
            let icon = self.connection.get_property(false, window, self.atoms._NET_WM_ICON, AtomEnum::CARDINAL, 0, 3).unwrap().reply().unwrap();
            let icon: Vec<u32> = icon.value32().into_iter().flatten().collect();
            if icon.is_empty() != shown || Instant::now() > end {
                return icon;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn set_resources(&self, resources: &str) {
        let (root, connection) = (self.root, &self.connection);
        connection.change_property8(PropMode::REPLACE, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, resources.as_bytes()).unwrap().check().unwrap();
    }

    fn copy_cell(&self) {
        let window = self.connection.generate_id().unwrap();
        self.connection.create_window(0, window, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        self.connection.set_selection_owner(window, self.atoms.CLIPBOARD, CURRENT_TIME).unwrap().check().unwrap();
    }

    fn answer_saved(&self, request: SelectionRequestEvent) {
        let notice = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: request.property,
        };
        self.connection.send_event(false, request.requestor, EventMask::NO_EVENT, notice).unwrap().check().unwrap();
    }

    fn answer(&self, request: SelectionRequestEvent) {
        let (connection, atoms, property) = (&self.connection, &self.atoms, request.property);
        let offered = if request.target == atoms.TARGETS {
            connection.change_property32(PropMode::REPLACE, request.requestor, property, AtomEnum::ATOM, &[atoms.PNG, atoms.UTF8_STRING]).unwrap().check().is_ok()
        } else {
            let bytes = if request.target == atoms.PNG { b"\x89PNG".as_slice() } else { CELL.as_bytes() };
            connection.change_property8(PropMode::REPLACE, request.requestor, property, request.target, bytes).unwrap().check().is_ok()
        };
        let notice = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if offered { property } else { AtomEnum::NONE.into() },
        };
        connection.send_event(false, request.requestor, EventMask::NO_EVENT, notice).unwrap().check().unwrap();
    }
}

extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
extern "C" fn mouse(kind: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {
    if kind == 1 {
        drag_out::loom_host_drag_file(c"/tmp/a b.png".into());
    }
}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}

pub fn run<T: Send>(title: &str, check: impl FnOnce(&Desktop, Window) -> T + Send) -> T {
    run_with(title, frame, mouse, check)
}

fn run_with<T: Send>(
    title: &str,
    frame: extern "C" fn(f32, f32, f32, f64),
    mouse: extern "C" fn(u32, f32, f32, u32, u32, u32),
    check: impl FnOnce(&Desktop, Window) -> T + Send,
) -> T {
    let desktop = Desktop::connect();
    thread::scope(|scope| {
        let checked = scope.spawn(|| {
            let opened = desktop.window(title);
            check(&desktop, opened.window)
        });
        install_hooks(frame, mouse, scroll, key);
        assert!(loom_host_run(std::ffi::CString::new(title).unwrap().as_c_str().into(), 480., 320., c"".into()));
        checked.join().unwrap()
    })
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_window_follows_the_scale_of_the_desktop() {
    let widths = run("Scale", |desktop, window| {
        let before = desktop.width(window);
        desktop.set_resources("Xft.dpi:\t192\n");
        let end = Instant::now() + PATIENCE;
        while desktop.width(window) == before && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        let after = desktop.width(window);
        desktop.set_resources("Xft.dpi:\t96\n");
        (before, after)
    });
    assert_eq!(widths, (480, 960));
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_window_tells_the_window_manager_that_it_still_responds() {
    let answered = run("Ping", |desktop, window| {
        desktop.ask(window, desktop.atoms._NET_WM_PING);
        let end = Instant::now() + PATIENCE;
        std::iter::from_fn(|| desktop.event(end)).any(|event| {
            matches!(event, Event::ClientMessage(answer) if answer.window == desktop.root && answer.data.as_data32()[..3] == [desktop.atoms._NET_WM_PING, CURRENT_TIME, window])
        })
    });
    assert!(answered);
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_copied_cell_is_pasted_as_text_and_not_as_its_picture() {
    extern "C" fn edited(kind: u32, _: u32, _: u32, _: u32, _: safer_ffi::prelude::char_p::Raw, _: u32, _: u32, _: u32) {
        PASTED.fetch_or(kind == 4, Ordering::Relaxed);
    }
    extern "C" fn rect(_: u32, _: u32, _: u32) -> field::LoomHostRect {
        field::LoomHostRect::default()
    }
    extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
        0
    }
    field::loom_host_text_input(edited, rect, index);
    field::loom_host_field(1, false, c"".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 1., 16.);
    let table = Desktop::connect();
    table.copy_cell();
    loom_host_paste(false);
    let asked = run("Paste", |_, _| {
        let (mut asked, end) = (Vec::new(), Instant::now() + PATIENCE);
        while !PASTED.load(Ordering::Relaxed) && Instant::now() < end {
            if let Some(Event::SelectionRequest(request)) = table.event(Instant::now() + Duration::from_millis(50)) {
                asked.push(request.target);
                table.answer(request);
            }
        }
        asked
    });
    assert_eq!(asked, [table.atoms.TARGETS, table.atoms.UTF8_STRING]);
    assert!(PASTED.load(Ordering::Relaxed));
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_window_opens_with_the_chosen_icon_and_gives_it_back() {
    extern "C" fn reset() {
        if RESETS.swap(false, Ordering::Relaxed) {
            loom_window_icon_push(0, 0, (&[][..]).into());
        }
    }
    loom_window_icon_push(1, 1, (&[0, 0, 255, 255][..]).into());
    loom_host_attend(reset);
    let icons = run("Icon", |desktop, window| {
        let chosen = desktop.icon(window, true);
        RESETS.store(true, Ordering::Relaxed);
        loom_host_signal();
        [chosen, desktop.icon(window, false)]
    });
    assert_eq!(icons, [vec![16, 16, 0xff00_00ff], Vec::new()]);
}

fn quit_with_a_copy(manager: &Desktop, answers: bool) -> (Option<Vec<u8>>, Duration) {
    extern "C" fn schedule(offer: extern "C" fn()) {
        offer();
    }
    let (connection, atoms) = (&manager.connection, &manager.atoms);
    let own = connection.generate_id().unwrap();
    connection.create_window(0, own, manager.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
    connection.set_selection_owner(own, atoms.CLIPBOARD_MANAGER, CURRENT_TIME).unwrap().check().unwrap();
    assert!(pasteboard::loom_pasteboard_connect(schedule));
    thread::scope(|scope| {
        let keeper = scope.spawn(|| {
            let end = Instant::now() + PATIENCE;
            let mut asked = None;
            while let Some(event) = manager.event(end) {
                match event {
                    Event::SelectionRequest(request) if request.selection == atoms.CLIPBOARD_MANAGER => {
                        if !answers {
                            break;
                        }
                        connection.convert_selection(own, atoms.CLIPBOARD, atoms.UTF8_STRING, atoms.MANAGER_COPY, CURRENT_TIME).unwrap().check().unwrap();
                        asked = Some(request);
                    }
                    Event::SelectionNotify(copy) if copy.selection == atoms.CLIPBOARD => {
                        let copied = connection.get_property(true, own, atoms.MANAGER_COPY, AtomEnum::ANY, 0, 64).unwrap().reply().unwrap().value;
                        manager.answer_saved(asked.take().unwrap());
                        return Some(copied);
                    }
                    _ => {}
                }
            }
            None
        });
        let closed = run("Keep", |_, _| {
            assert!(pasteboard::loom_pasteboard_declare((&[][..]).into(), true) > 0);
            assert!(pasteboard::loom_pasteboard_set(c"public.utf8-plain-text".into(), true, CELL.as_bytes().into()));
            Instant::now()
        });
        let took = closed.elapsed();
        connection.set_selection_owner(x11rb::NONE, atoms.CLIPBOARD_MANAGER, CURRENT_TIME).unwrap().check().unwrap();
        (keeper.join().unwrap(), took)
    })
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn what_was_copied_is_handed_to_the_clipboard_manager_at_quit() {
    assert_eq!(quit_with_a_copy(&Desktop::connect(), true).0.as_deref(), Some(CELL.as_bytes()));
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_silent_clipboard_manager_does_not_hold_the_quit() {
    let took = quit_with_a_copy(&Desktop::connect(), false).1;
    assert!(took < Duration::from_secs(9), "{took:?}");
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_window_tells_the_window_manager_its_limits_and_that_it_has_no_border() {
    make_borderless(0);
    loom_host_limit_window(0, LoomHostLimits { least_width: 160., least_height: 90., most_width: 640., most_height: 360., ratio_width: 16., ratio_height: 9. });
    let (border, hints) = run("Limits", |desktop, window| {
        let end = Instant::now() + PATIENCE;
        loop {
            let hints = WmSizeHints::get_normal_hints(&desktop.connection, window).unwrap().reply().unwrap();
            if hints.is_some_and(|hints| hints.aspect.is_some()) || Instant::now() > end {
                let kind = desktop.atoms._MOTIF_WM_HINTS;
                let border = desktop.connection.get_property(false, window, kind, kind, 0, 5).unwrap().reply().unwrap();
                return (border.value32().into_iter().flatten().collect::<Vec<_>>(), hints);
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
    let hints = hints.expect("no limits");
    assert_eq!(border.get(..3), Some(&[2, 0, 0][..]));
    assert_eq!((hints.min_size, hints.max_size), (Some((160, 90)), Some((640, 360))));
    let (least, most) = hints.aspect.unwrap();
    assert_eq!([(least.numerator, least.denominator), (most.numerator, most.denominator)], [(4000, 2273), (4000, 2228)]);
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn an_ordinary_window_keeps_the_least_size_it_opened_with() {
    extern "C" fn grow() {
        if GROWS.swap(false, Ordering::Relaxed) {
            loom_host_limit_window(0, LoomHostLimits { least_width: 300., least_height: 200., ..Default::default() });
        }
    }
    loom_host_attend(grow);
    loom_host_limit_window(0, LoomHostLimits { least_width: 200., least_height: 100., ..Default::default() });
    let least = run("Least", |desktop, window| {
        let least = || WmSizeHints::get_normal_hints(&desktop.connection, window).unwrap().reply().unwrap().and_then(|hints| hints.min_size);
        let end = Instant::now() + PATIENCE;
        while least().is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        let opened = least();
        GROWS.store(true, Ordering::Relaxed);
        loom_host_signal();
        while GROWS.load(Ordering::Relaxed) && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        thread::sleep(Duration::from_millis(300));
        [opened, least()]
    });
    assert!(!GROWS.load(Ordering::Relaxed));
    assert_eq!(least, [Some((200, 100)); 2]);
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_window_asks_to_stay_above_the_others_and_stops_asking() {
    extern "C" fn lower() {
        if LOWERS.swap(false, Ordering::Relaxed) {
            loom_host_stay_on_top(0, false);
        }
    }
    loom_host_attend(lower);
    loom_host_stay_on_top(0, true);
    let (above, asked) = run("Above", |desktop, window| {
        let raised = desktop.message(desktop.atoms._NET_WM_STATE, window);
        LOWERS.store(true, Ordering::Relaxed);
        loom_host_signal();
        (desktop.atoms._NET_WM_STATE_ABOVE, [raised, desktop.message(desktop.atoms._NET_WM_STATE, window)])
    });
    assert_eq!(asked, [[1, above, 0, 1, 0], [0, above, 0, 1, 0]]);
}

#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn the_release_after_a_move_by_the_window_manager_is_heard_once() {
    const PLACE: u32 = 9;
    extern "C" fn moved(_: f32, _: f32) {
        PRESSES.lock().unwrap().push(PLACE);
    }
    extern "C" fn mouse(kind: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {
        if kind == 1 {
            place::loom_host_drag_window();
        }
        if [1, 2].contains(&kind) {
            PRESSES.lock().unwrap().push(kind);
        }
    }
    place::loom_host_on_corner(moved);
    let heard = || PRESSES.lock().unwrap().clone();
    let (carried, let_go) = run_with("Carried", frame, mouse, |desktop, window| {
        let connection = &desktop.connection;
        let end = Instant::now() + PATIENCE;
        while connection.get_window_attributes(window).unwrap().reply().unwrap().map_state != MapState::VIEWABLE {
            assert!(Instant::now() < end, "the window stays hidden");
            thread::sleep(Duration::from_millis(5));
        }
        connection.warp_pointer(x11rb::NONE, window, 0, 0, 0, 0, 100, 100).unwrap().check().unwrap();
        desktop.click(BUTTON_PRESS_EVENT);
        desktop.message(desktop.atoms._NET_WM_MOVERESIZE, window);
        while connection.grab_pointer(false, desktop.root, EventMask::BUTTON_RELEASE, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, CURRENT_TIME).unwrap().reply().unwrap().status != GrabStatus::SUCCESS {
            assert!(Instant::now() < end, "the pointer stays with the window");
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(500));
        let carried = heard();
        PRESSES.lock().unwrap().clear();
        connection.warp_pointer(x11rb::NONE, window, 0, 0, 0, 0, 130, 120).unwrap().check().unwrap();
        desktop.click(BUTTON_RELEASE_EVENT);
        connection.ungrab_pointer(CURRENT_TIME).unwrap().check().unwrap();
        thread::sleep(Duration::from_millis(20));
        connection.configure_window(window, &ConfigureWindowAux::new().x(60).y(40)).unwrap().check().unwrap();
        thread::sleep(Duration::from_millis(200));
        let let_go = heard();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(heard(), let_go);
        (carried, let_go)
    });
    assert_eq!((carried.last(), let_go), (Some(&1), vec![PLACE, 2]));
}

#[cfg(feature = "capture")]
#[test]
#[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
fn a_video_picture_shows_without_any_input() {
    use super::{super::media, loom_host_page_begin, loom_host_page_place, tests::open_page};
    use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64};
    static PAGE: AtomicU64 = AtomicU64::new(0);
    static VIDEO: AtomicU32 = AtomicU32::new(0);
    static SHADE: AtomicU8 = AtomicU8::new(0);
    extern "C" fn video(_: f32, _: f32, scale: f32, time: f64) {
        loom_host_page_begin();
        assert!(loom_host_page_place(PAGE.load(Ordering::Relaxed), 120., 90., scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0).success);
        assert!(media::loom_image_paint(VIDEO.load(Ordering::Relaxed), time, 200., 100., 100., 100., 200., 100., 100., 100., 0., 0., 0., 0., 0, 1., 1., None));
    }
    extern "C" fn push() {
        let shade = SHADE.swap(0, Ordering::Relaxed);
        if shade > 0 {
            let pixels = [shade, shade, shade, 255].repeat(16);
            assert!(media::push_rows(VIDEO.load(Ordering::Relaxed), 4, 4, 16, Some(pixels.as_slice().into()), true, 0., 0., 0., 0.));
        }
    }
    PAGE.store(open_page("4c4f4f4d040001000000000000011500020a0003500b000350000000000700", 1., true, false), Ordering::Relaxed);
    let handle = media::loom_image_create();
    assert!(media::show_snapshot(handle, 4, 4, [240, 240, 240, 255].repeat(16)));
    VIDEO.store(handle, Ordering::Relaxed);
    loom_host_attend(push);
    let shades = [240, 60, 120, 180];
    let shown = run_with("Video", video, mouse, |desktop, window| {
        shades.map(|shade| {
            if shade != shades[0] {
                thread::sleep(Duration::from_millis(500));
                SHADE.store(shade, Ordering::Relaxed);
                loom_host_signal();
            }
            let end = Instant::now() + PATIENCE;
            loop {
                let pixel = desktop.connection.get_image(x11rb::protocol::xproto::ImageFormat::Z_PIXMAP, window, 250, 150, 1, 1, !0).unwrap().reply();
                let blue = pixel.map_or(0, |pixel| pixel.data[0]);
                if blue == shade || Instant::now() > end {
                    return blue;
                }
                thread::sleep(Duration::from_millis(20));
            }
        })
    });
    assert_eq!(shown, shades);
}
