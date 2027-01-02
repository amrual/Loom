use super::super::session;
use super::{Camera, Instant, LoomCameraFrame, LoomScreenShare};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use safer_ffi::prelude::*;
use std::{
    cell::Cell,
    io::{self, IoSlice},
    os::{fd::AsFd, unix::net::UnixStream},
    sync::{Mutex, PoisonError},
    time::Duration,
};
use x11rb::{
    connection::{Connection, RequestConnection},
    errors::ReplyError,
    protocol::{
        composite::{self, ConnectionExt as _},
        randr::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _},
        xproto::{self, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, VisualClass},
    },
    reexports::x11rb_protocol::xauth::{Family, get_auth},
    rust_connection::{DefaultStream, PollMode, RustConnection, Stream},
    utils::RawFdContainer,
};

#[cfg(test)]
mod tests;

const REPLY: Duration = Duration::from_secs(2);
const LARGEST_ANSWER: usize = 1 << 22;
const LARGEST_EDGE: usize = 4096;
const MONITORS: usize = 64;

static TILES: Mutex<()> = Mutex::new(());
static SELECTION: Mutex<()> = Mutex::new(());

struct Timed {
    stream: DefaultStream,
    deadline: Cell<Instant>,
}

impl Timed {
    fn new(socket: UnixStream) -> Option<Self> {
        let (stream, _) = DefaultStream::from_unix_stream(socket).ok()?;
        Some(Self { stream, deadline: Cell::new(Instant::now() + REPLY) })
    }
}

impl Stream for Timed {
    fn poll(&self, mode: PollMode) -> io::Result<()> {
        let flags = match mode {
            PollMode::Readable => PollFlags::IN,
            PollMode::Writable => PollFlags::OUT,
            PollMode::ReadAndWritable => PollFlags::IN | PollFlags::OUT,
        };
        loop {
            let left = self.deadline.get().saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let left = Timespec::try_from(left).map_err(|_| io::ErrorKind::InvalidInput)?;
            match poll(&mut [PollFd::from_borrowed_fd(self.stream.as_fd(), flags)], Some(&left)) {
                Ok(0) | Err(Errno::INTR) => {}
                Ok(_) => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn read(&self, buffer: &mut [u8], descriptors: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.stream.read(buffer, descriptors)
    }

    fn write(&self, buffer: &[u8], descriptors: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.deadline.set(Instant::now() + REPLY);
        self.stream.write(buffer, descriptors)
    }

    fn write_vectored(&self, buffers: &[IoSlice<'_>], descriptors: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.deadline.set(Instant::now() + REPLY);
        self.stream.write_vectored(buffers, descriptors)
    }
}

type Connected = RustConnection<Timed>;

#[derive(Debug, PartialEq)]
struct Display {
    number: u32,
    screen: usize,
}

impl Display {
    fn local(wayland: Option<&str>, session: Option<&str>, display: Option<&str>) -> Option<Self> {
        let wayland = wayland.is_some_and(|socket| !socket.is_empty())
            && session.map_or(display.is_none_or(str::is_empty), |session| session.starts_with("wayland"));
        if wayland {
            return None;
        }
        let (host, number) = display?.rsplit_once(':')?;
        if !matches!(host, "" | "unix") {
            return None;
        }
        let mut parts = number.split('.');
        let number = parts.next()?.parse().ok()?;
        let screen = parts.next().and_then(|screen| screen.parse().ok()).unwrap_or(0);
        Some(Self { number, screen })
    }

    fn current() -> Option<Self> {
        let read = |name| std::env::var(name).ok();
        Self::local(read("WAYLAND_DISPLAY").as_deref(), read("XDG_SESSION_TYPE").as_deref(), read("DISPLAY").as_deref())
    }

    fn connect(&self) -> Option<Server> {
        let socket = UnixStream::connect(format!("/tmp/.X11-unix/X{}", self.number)).ok()?;
        let host = std::fs::read("/proc/sys/kernel/hostname").unwrap_or_default();
        let cookie = u16::try_from(self.number).ok().and_then(|number| get_auth(Family::LOCAL, host.trim_ascii_end(), number).ok().flatten());
        let (name, data) = cookie.unwrap_or_default();
        Server::new(socket, self.screen, name, data)
    }
}

#[derive(Debug, PartialEq)]
struct Monitor {
    number: u32,
    name: String,
    primary: bool,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

fn ordered(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    monitors.retain(|monitor| monitor.width > 0 && monitor.height > 0);
    monitors.sort_by(|a, b| (a.x, a.y, &a.name).cmp(&(b.x, b.y, &b.name)));
    let covers = |start: i32, length: u32| start <= 0 && i64::from(start) + i64::from(length) > 0;
    let primary = monitors.iter().position(|monitor| monitor.primary);
    if let Some(primary) = primary.or_else(|| monitors.iter().position(|monitor| covers(monitor.x, monitor.width) && covers(monitor.y, monitor.height))) {
        monitors[..=primary].rotate_right(1);
    }
    monitors
}

#[derive(Debug, Default)]
struct Window {
    number: u32,
    process: Option<u32>,
    shown: bool,
    normal: Option<bool>,
    instance: String,
    skips_taskbar: bool,
    name: String,
    full_name: String,
    width: u32,
    height: u32,
}

#[derive(Debug, PartialEq)]
struct Source {
    number: u32,
    width: u32,
    height: u32,
    title: String,
}

impl Window {
    fn source(self, own: u32) -> Option<Source> {
        let normal = self.normal.unwrap_or(!matches!(self.instance.as_str(), "gnome-panel" | "desktop_window"));
        let listed = self.number != 0 && self.shown && normal && !self.skips_taskbar && self.process != Some(own);
        let has_name = !self.name.is_empty();
        let title = if self.full_name.is_empty() { self.name } else { self.full_name };
        (listed && has_name && title.chars().any(|c| !c.is_whitespace()) && self.width > 0 && self.height > 0).then_some(Source {
            number: self.number,
            width: self.width,
            height: self.height,
            title,
        })
    }
}

fn text(value: &[u8], latin1: bool) -> String {
    let bytes = value.split(|byte| *byte == 0).next().unwrap_or_default();
    if latin1 { bytes.iter().map(|byte| char::from(*byte)).collect() } else { String::from_utf8_lossy(bytes).into_owned() }
}

fn records(monitors: Vec<Monitor>, windows: Vec<Source>) -> Vec<u8> {
    let screens = ordered(monitors).into_iter().map(|monitor| Source { number: monitor.number, width: monitor.width, height: monitor.height, title: String::new() });
    screens
        .chain(windows)
        .flat_map(|source| [&source.number.to_le_bytes()[..], &source.width.to_le_bytes(), &source.height.to_le_bytes(), source.title.as_bytes(), &[0]].concat())
        .collect()
}

#[derive(Debug, PartialEq)]
struct Picture {
    width: usize,
    height: usize,
    bgrx: Vec<u8>,
}

fn fitted(width: usize, height: usize, limit: (usize, usize)) -> (usize, usize) {
    if width <= limit.0 && height <= limit.1 {
        (width, height)
    } else if width.saturating_mul(limit.1) > height.saturating_mul(limit.0) {
        (limit.0, (height.saturating_mul(limit.0) / width).max(1))
    } else {
        ((width.saturating_mul(limit.1) / height).max(1), limit.1)
    }
}

fn averaged(pixels: &[u8], from: (usize, usize), to: (usize, usize)) -> Vec<u8> {
    let span = |index: usize, length: usize, count: usize| {
        let start = index * length / count;
        start..((index + 1) * length / count).max(start + 1)
    };
    let mut result = Vec::with_capacity(to.0 * to.1 * 4);
    for y in 0..to.1 {
        let rows = span(y, from.1, to.1);
        for x in 0..to.0 {
            let columns = span(x, from.0, to.0);
            let count = rows.len() * columns.len();
            let mut sum = [0; 4];
            for row in rows.clone() {
                for pixel in pixels[(row * from.0 + columns.start) * 4..(row * from.0 + columns.end) * 4].as_chunks::<4>().0 {
                    sum.iter_mut().zip(pixel).for_each(|(sum, value)| *sum += usize::from(*value));
                }
            }
            result.extend(sum.map(|sum| ((sum + count / 2) / count) as u8));
        }
    }
    result
}

impl Picture {
    fn scaled(width: usize, height: usize, limit: (usize, usize), largest: usize, mut rows: impl FnMut(usize, usize) -> Option<Vec<u8>>) -> Option<Self> {
        if width.min(height).min(limit.0).min(limit.1) == 0 || width > largest / 4 {
            return None;
        }
        let (across, down) = fitted(width, height, limit);
        let most = largest / (width * 4);
        let mut bgrx = Vec::new();
        let mut line = 0;
        while line < down {
            let top = line * height / down;
            let next = down.min((line + 1).max((top + most) * down / height));
            let count = most.min(next * height / down - top);
            let strip = rows(top, count).filter(|strip| strip.len() == width * count * 4)?;
            bgrx.extend(averaged(&strip, (width, count), (across, next - line)));
            line = next;
        }
        Some(Self { width: across, height: down, bgrx })
    }

    fn planes(&self) -> Vec<u8> {
        let fixed = |value: f64| (value * 65536.).round() as i64;
        let (red, blue) = (0.2126, 0.0722);
        let weights = [red, 1. - red - blue, blue];
        let (light, colour): (f64, f64) = (219. / 255., 224. / 255.);
        let luma = weights.map(|weight| fixed(weight * light));
        let share = weights.map(fixed);
        let (across, down) = (fixed(colour / 2. / (1. - blue)), fixed(colour / 2. / (1. - red)));
        let component = |value: i64, gray: i64, scale: i64| {
            let product = ((value << 16) - gray) * scale;
            (128 + ((product + (1 << 33) + (product >> 63)) >> 34)).clamp(0, 255) as u8
        };
        let (width, height) = (self.width, self.height);
        let half = width.div_ceil(2);
        let first = width * height;
        let second = first + half * height.div_ceil(2);
        let mut planes = vec![0; second + half * height.div_ceil(2)];
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                let side = (x + 1).min(width - 1);
                let lower = (y + 1).min(height - 1);
                let mut sum = [0; 3];
                for place in [y * width + x, y * width + side, lower * width + x, lower * width + side] {
                    let pixel = [2, 1, 0].map(|channel| i64::from(self.bgrx[place * 4 + channel]));
                    planes[place] = (16 + ((pixel[0] * luma[0] + pixel[1] * luma[1] + pixel[2] * luma[2] + 32768) >> 16)).min(255) as u8;
                    sum.iter_mut().zip(pixel).for_each(|(sum, value)| *sum += value);
                }
                let gray = sum[0] * share[0] + sum[1] * share[1] + sum[2] * share[2];
                let chroma = y / 2 * half + x / 2;
                planes[first + chroma] = component(sum[2], gray, across);
                planes[second + chroma] = component(sum[0], gray, down);
            }
        }
        planes
    }
}

struct Pointer {
    left: i64,
    top: i64,
    width: usize,
    height: usize,
    bgra: Vec<u8>,
}

impl Pointer {
    fn draw(&self, rows: &mut [u8], first: usize, length: usize) {
        if self.bgra.len() < self.width * self.height * 4 {
            return;
        }
        let lines = 0..(rows.len() / (length * 4)) as i64;
        for y in 0..self.height {
            let line = self.top + y as i64 - first as i64;
            if !lines.contains(&line) {
                continue;
            }
            for x in 0..self.width {
                let column = self.left + x as i64;
                if !(0..length as i64).contains(&column) {
                    continue;
                }
                let source = &self.bgra[(y * self.width + x) * 4..][..4];
                let place = (line as usize * length + column as usize) * 4;
                let rest = 255 - u32::from(source[3]);
                for (target, color) in rows[place..place + 3].iter_mut().zip(source) {
                    *target = (u32::from(*color) + (u32::from(*target) * rest + 127) / 255).min(255) as u8;
                }
            }
        }
    }
}

struct Server {
    connection: Connected,
    root: u32,
    size: (u32, u32),
    visuals: Vec<(u32, u8)>,
    redirected: bool,
    open: Cell<bool>,
}

impl Server {
    fn new(socket: UnixStream, screen: usize, name: Vec<u8>, data: Vec<u8>) -> Option<Self> {
        let connection = RustConnection::connect_to_stream_with_auth_info(Timed::new(socket)?, screen, name, data).ok()?;
        let setup = connection.setup();
        let found = setup.roots.get(screen)?;
        let formats: Vec<u8> = setup
            .pixmap_formats
            .iter()
            .filter(|format| matches!(format.depth, 24 | 32) && format.bits_per_pixel == 32 && matches!(format.scanline_pad, 8 | 16 | 32))
            .map(|format| format.depth)
            .collect();
        let readable = setup.image_byte_order == ImageOrder::LSB_FIRST;
        let visuals = found
            .allowed_depths
            .iter()
            .filter(|depth| readable && formats.contains(&depth.depth))
            .flat_map(|depth| {
                depth
                    .visuals
                    .iter()
                    .filter(|visual| visual.class == VisualClass::TRUE_COLOR && [visual.red_mask, visual.green_mask, visual.blue_mask] == [0xff0000, 0xff00, 0xff])
                    .map(|visual| (visual.visual_id, depth.depth))
            })
            .collect();
        let (root, size) = (found.root, (found.width_in_pixels.into(), found.height_in_pixels.into()));
        Some(Self { connection, root, size, visuals, redirected: false, open: Cell::new(true) })
    }

    fn heard<T>(&self, ask: impl FnOnce(&Connected) -> Result<T, ReplyError>) -> Option<T> {
        if !self.open.get() {
            return None;
        }
        ask(&self.connection)
            .inspect_err(|error| {
                if matches!(error, ReplyError::ConnectionError(_)) {
                    self.open.set(false);
                }
            })
            .ok()
    }

    fn has(&self, extension: &'static str) -> bool {
        self.heard(|connection| Ok(connection.extension_information(extension)?.is_some())) == Some(true)
    }

    fn atom(&self, name: &str) -> u32 {
        self.heard(|connection| Ok(connection.intern_atom(true, name.as_bytes())?.reply()?.atom)).unwrap_or(0)
    }

    fn property(&self, window: u32, property: u32) -> (u32, Vec<u8>) {
        if property == 0 {
            return Default::default();
        }
        self.heard(|connection| {
            let reply = connection.get_property(false, window, property, AtomEnum::ANY, 0, 4096)?.reply()?;
            Ok((reply.type_, reply.value))
        })
        .unwrap_or_default()
    }

    fn numbers(&self, window: u32, property: u32) -> Vec<u32> {
        let (_, value) = self.property(window, property);
        value
            .chunks(4)
            .map(|chunk| {
                let mut number = [0; 4];
                number[..chunk.len()].copy_from_slice(chunk);
                u32::from_le_bytes(number)
            })
            .collect()
    }

    fn text(&self, window: u32, property: u32) -> String {
        let (kind, value) = self.property(window, property);
        text(&value, kind == u32::from(AtomEnum::STRING))
    }

    fn monitors(&self) -> Vec<Monitor> {
        let whole = || vec![Monitor { number: 0, name: String::new(), primary: false, x: 0, y: 0, width: self.size.0, height: self.size.1 }];
        let version = self
            .has(randr::X11_EXTENSION_NAME)
            .then(|| self.heard(|connection| connection.randr_query_version(1, 5)?.reply()))
            .flatten();
        if !version.is_some_and(|version| (version.major_version, version.minor_version) >= (1, 5)) {
            return whole();
        }
        let Some(list) = self.heard(|connection| Ok(connection.randr_get_monitors(self.root, true)?.reply()?.monitors)) else { return whole() };
        list.into_iter()
            .take(MONITORS)
            .map(|monitor| {
                let name = self.heard(|connection| Ok(connection.get_atom_name(monitor.name)?.reply()?.name));
                Monitor {
                    number: monitor.name,
                    name: String::from_utf8_lossy(&name.unwrap_or_default()).into_owned(),
                    primary: monitor.primary,
                    x: monitor.x.into(),
                    y: monitor.y.into(),
                    width: monitor.width.into(),
                    height: monitor.height.into(),
                }
            })
            .collect()
    }

    fn windows(&self, own: u32) -> Vec<Source> {
        let (stacking, list, state) = (self.atom("_NET_CLIENT_LIST_STACKING"), self.atom("_NET_CLIENT_LIST"), self.atom("WM_STATE"));
        let (kind, normal) = (self.atom("_NET_WM_WINDOW_TYPE"), self.atom("_NET_WM_WINDOW_TYPE_NORMAL"));
        let (states, skips) = (self.atom("_NET_WM_STATE"), self.atom("_NET_WM_STATE_SKIP_TASKBAR"));
        let (process, full_name) = (self.atom("_NET_WM_PID"), self.atom("_NET_WM_NAME"));
        let mut windows = self.numbers(self.root, stacking);
        if windows.is_empty() {
            windows = self.numbers(self.root, list);
        }
        windows
            .into_iter()
            .rev()
            .filter_map(|window| {
                let geometry = self.heard(|connection| connection.get_geometry(window)?.reply())?;
                let kinds = self.numbers(window, kind);
                Window {
                    number: window,
                    process: self.numbers(window, process).first().copied(),
                    shown: self.numbers(window, state).first() == Some(&1),
                    normal: (!kinds.is_empty()).then(|| kinds.contains(&normal)),
                    instance: self.text(window, AtomEnum::WM_CLASS.into()),
                    skips_taskbar: self.numbers(window, states).contains(&skips),
                    name: self.text(window, AtomEnum::WM_NAME.into()),
                    full_name: text(&self.property(window, full_name).1, false),
                    width: geometry.width.into(),
                    height: geometry.height.into(),
                }
                .source(own)
            })
            .collect()
    }

    fn monitor_picture(&self, number: u32, share: &LoomScreenShare, allowed: &dyn Fn() -> bool) -> Option<Picture> {
        let monitor = self.monitors().into_iter().find(|monitor| monitor.number == number)?;
        self.picture(self.root, (monitor.x, monitor.y), (monitor.width, monitor.height), share, allowed)
    }

    fn window_picture(&mut self, window: u32, share: &LoomScreenShare, allowed: &dyn Fn() -> bool) -> Option<Picture> {
        if !self.redirected {
            if !self.has(composite::X11_EXTENSION_NAME) {
                return None;
            }
            self.heard(|connection| connection.composite_query_version(0, 4)?.reply())?;
            let redirected = self.heard(|connection| connection.composite_redirect_window(window, composite::Redirect::AUTOMATIC)?.check());
            if redirected.is_none() {
                self.open.set(false);
                return None;
            }
        }
        let geometry = self.heard(|connection| connection.get_geometry(window)?.reply());
        self.redirected = geometry.is_some();
        let size = |geometry: xproto::GetGeometryReply| (u32::from(geometry.width), u32::from(geometry.height));
        let before = size(geometry?);
        let picture = self.picture(window, (0, 0), before, share, allowed)?;
        let after = self.heard(|connection| connection.get_geometry(window)?.reply())?;
        (size(after) == before).then_some(picture)
    }

    fn pointer(&self, drawable: u32, (x, y): (i32, i32)) -> Option<Pointer> {
        if !self.has(xfixes::X11_EXTENSION_NAME) {
            return None;
        }
        self.heard(|connection| connection.xfixes_query_version(4, 0)?.reply())?;
        let place = self.heard(|connection| connection.query_pointer(drawable)?.reply()).filter(|place| place.same_screen)?;
        let shape = self.heard(|connection| connection.xfixes_get_cursor_image()?.reply())?;
        Some(Pointer {
            left: i64::from(place.win_x) - i64::from(shape.xhot) - i64::from(x),
            top: i64::from(place.win_y) - i64::from(shape.yhot) - i64::from(y),
            width: shape.width.into(),
            height: shape.height.into(),
            bgra: shape.cursor_image.into_iter().flat_map(u32::to_le_bytes).collect(),
        })
    }

    fn picture(&self, drawable: u32, (x, y): (i32, i32), (width, height): (u32, u32), share: &LoomScreenShare, allowed: &dyn Fn() -> bool) -> Option<Picture> {
        let pointer = share.cursor.then(|| self.pointer(drawable, (x, y))).flatten();
        let limit = (share.width as usize, share.height as usize);
        Picture::scaled(width as usize, height as usize, limit, LARGEST_ANSWER, |top, count| {
            if !allowed() {
                return None;
            }
            let line = i16::try_from(i64::from(y) + top as i64).ok()?;
            let reply = self.heard(|connection| {
                connection.get_image(ImageFormat::Z_PIXMAP, drawable, x as i16, line, width as u16, count as u16, !0)?.reply()
            })?;
            if !self.visuals.contains(&(reply.visual, reply.depth)) || reply.data.len() != width as usize * count * 4 || !allowed() {
                return None;
            }
            let mut rows = reply.data;
            if let Some(pointer) = &pointer {
                pointer.draw(&mut rows, top, width as usize);
            }
            Some(rows)
        })
    }
}

struct Reader<C: Fn() -> Option<Server>> {
    connect: C,
    server: Option<Server>,
}

impl<C: Fn() -> Option<Server>> Reader<C> {
    fn picture(&mut self, share: &LoomScreenShare, allowed: &dyn Fn() -> bool) -> Option<Picture> {
        if !allowed() {
            self.server = None;
            return None;
        }
        if !self.server.as_ref().is_some_and(|server| server.open.get()) {
            self.server = (self.connect)();
        }
        let server = self.server.as_mut()?;
        match u32::try_from(share.window).ok()? {
            0 => server.monitor_picture(share.device, share, allowed),
            window => server.window_picture(window, share, allowed),
        }
    }
}

impl LoomScreenShare {
    fn follow(&self, stream: Camera, connect: impl Fn() -> Option<Server>, locked: impl Fn() -> bool) {
        let Ok(pause) = Duration::try_from_secs_f64(1. / self.frames_per_second) else { return };
        let turn = if self.frames_per_second <= 1. { &TILES } else { &SELECTION };
        let mut reader = Reader { connect, server: None };
        let mut shown = None;
        let mut next = Instant::now();
        while stream.active() {
            let picture = {
                let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
                reader.picture(self, &|| stream.active() && !locked())
            };
            let new = picture.filter(|picture| shown.as_ref() != Some(picture) && picture.width.max(picture.height) <= LARGEST_EDGE);
            if let Some(picture) = new {
                let time = stream.epoch.elapsed().as_nanos() as i64;
                let frame = LoomCameraFrame { width: picture.width as u32, height: picture.height as u32, time, ..Default::default() };
                stream.send(frame, &picture.planes());
                shown = Some(picture);
            }
            next = next.checked_add(pause).map_or(next, |next| next.max(Instant::now()));
            stream.wait_until(next);
        }
    }

    pub(super) fn run(&self, stream: Camera) -> u32 {
        if let Some(display) = Display::current() {
            self.follow(stream, || display.connect(), session::screen_locked);
        }
        0
    }
}

#[ffi_export]
pub fn loom_screen_share_sources(mut out: c_slice::Mut<'_, u8>) -> isize {
    let Some(display) = Display::current() else { return -1 };
    if out.is_empty() {
        return 0;
    }
    let records = display.connect().map_or_else(Vec::new, |server| records(server.monitors(), server.windows(std::process::id())));
    if let Some(target) = out.get_mut(..records.len()) {
        target.copy_from_slice(&records);
    }
    records.len() as isize
}
