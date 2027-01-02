use crate::desktop::appearance::LoomAppearance;
use rustix::{
    event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::{Errno, write},
};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    mem::MaybeUninit,
    os::{fd::OwnedFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
};
use zbus::{message::Message, zvariant::Value};

pub const INTERFACE: &str = "org.freedesktop.portal.Settings";
pub const NAMESPACE: &str = "org.freedesktop.appearance";
pub const GNOME: &str = "org.gnome.desktop.interface";
const PRIMARY_PASTE: &str = "gtk-enable-primary-paste";
const ANIMATIONS: &str = "enable-animations";
const COLOR_SCHEME: &str = "color-scheme";
const ACCENT: &str = "accent-color";
const REDUCED_MOTION: &str = "reduced-motion";
const CONTRAST: &str = "contrast";
const DARK: u32 = 1;
const BODY_LIMIT: usize = 64 << 10;
const FILE_LIMIT: u64 = 1 << 20;
const POLL_SECONDS: i64 = 10;
const GTK4: &str = "gtk-4.0/settings.ini";
const MOTION_KEY: &str = "[Settings]gtk-interface-reduced-motion";
const IGNORED_DESKTOPS: [&str; 7] = ["GNOME", "X-Cinnamon", "MATE", "Budgie", "Unity", "Pantheon", "COSMIC"];
const WATCH_FILES: [&str; 4] = [
    "kdeglobals",
    "gtk-3.0/settings.ini",
    GTK4,
    "xfce4/xfconf/xfce-perchannel-xml/xsettings.xml",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PortalAppearance {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub color_scheme: u32,
    pub has_accent: bool,
    pub reduced_motion: bool,
    pub high_contrast: bool,
}

impl From<PortalAppearance> for LoomAppearance {
    fn from(told: PortalAppearance) -> Self {
        let PortalAppearance { red, green, blue, color_scheme, has_accent, reduced_motion, high_contrast } = told;
        Self { red, green, blue, alpha: has_accent.into(), dark: color_scheme == DARK, reduced_motion, reduced_transparency: high_contrast }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PortalSnapshot {
    pub color_scheme: Option<u32>,
    pub accent_color: Option<[f64; 3]>,
    pub enable_animations: Option<bool>,
    pub high_contrast: Option<bool>,
}

fn number(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(number) => Some(*number),
        _ => None,
    }
}

fn valid_accent(color: [f64; 3]) -> Option<[f64; 3]> {
    color.iter().all(|part| (0. ..=1.).contains(part)).then_some(color)
}

fn accent(value: &Value<'_>) -> Option<[f64; 3]> {
    let Value::Structure(color) = value else { return None };
    let [Value::F64(red), Value::F64(green), Value::F64(blue)] = color.fields() else { return None };
    valid_accent([*red, *green, *blue])
}

pub fn merge(portal: Option<PortalSnapshot>, files: Option<PortalSnapshot>) -> PortalAppearance {
    let color_scheme = portal
        .and_then(|snapshot| snapshot.color_scheme)
        .filter(|scheme| matches!(scheme, 1 | 2))
        .or_else(|| files.and_then(|snapshot| snapshot.color_scheme).filter(|scheme| matches!(scheme, 1 | 2)))
        .unwrap_or(0);
    let accent = portal
        .and_then(|snapshot| snapshot.accent_color)
        .and_then(valid_accent)
        .or_else(|| files.and_then(|snapshot| snapshot.accent_color).and_then(valid_accent));
    let [red, green, blue] = accent.unwrap_or_default();
    let animations_enabled = portal.and_then(|snapshot| snapshot.enable_animations) != Some(false)
        && files.and_then(|snapshot| snapshot.enable_animations) != Some(false);
    let high_contrast = portal.and_then(|snapshot| snapshot.high_contrast) == Some(true);
    PortalAppearance {
        red,
        green,
        blue,
        color_scheme,
        has_accent: accent.is_some(),
        reduced_motion: !animations_enabled,
        high_contrast,
    }
}

pub fn read_snapshot(message: &Message) -> Option<PortalSnapshot> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let namespaces: HashMap<&str, HashMap<&str, Value>> = body.deserialize().ok()?;
    let value = |key| namespaces.get(NAMESPACE).and_then(|values| values.get(key));
    let color_scheme = value(COLOR_SCHEME).and_then(number).filter(|scheme| matches!(scheme, 1 | 2));
    let accent_color = value(ACCENT).and_then(accent);
    let animations = namespaces.get(GNOME).and_then(|values| values.get(ANIMATIONS)).and_then(|value| match value {
        Value::Bool(enabled) => Some(*enabled),
        _ => None,
    });
    let motion = value(REDUCED_MOTION).and_then(number);
    let enable_animations = motion.map(|motion| motion != 1).or(animations);
    let high_contrast = value(CONTRAST).and_then(number).map(|contrast| contrast == 1);
    Some(PortalSnapshot {
        color_scheme,
        accent_color,
        enable_animations,
        high_contrast,
    })
}

#[cfg(test)]
pub fn read(message: &Message) -> Option<PortalAppearance> {
    read_snapshot(message).map(|snapshot| merge(Some(snapshot), None))
}

pub fn primary_paste(message: &Message) -> bool {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return true;
    }
    let namespaces = body.deserialize::<HashMap<&str, HashMap<&str, Value>>>().ok();
    namespaces.as_ref().and_then(|all| all.get(GNOME)?.get(PRIMARY_PASTE)) != Some(&Value::Bool(false))
}

pub fn changed(message: &Message) -> bool {
    let body = message.body();
    body.data().len() <= BODY_LIMIT
        && body
            .deserialize::<(&str, &str, Value)>()
            .is_ok_and(|(namespace, key, _)| match namespace {
                NAMESPACE => [COLOR_SCHEME, ACCENT, REDUCED_MOTION, CONTRAST].contains(&key),
                GNOME => [PRIMARY_PASTE, ANIMATIONS].contains(&key),
                _ => false,
            })
}

#[derive(Clone, Debug)]
struct ThemeFiles {
    desktops: Vec<String>,
    directories: Vec<PathBuf>,
    theme_override: Option<String>,
}

impl ThemeFiles {
    fn from_env() -> Option<Self> {
        let environment: HashMap<String, String> = env::vars().collect();
        let home = environment.get("HOME").cloned().unwrap_or_default();
        Self::new(&environment, &home)
    }

    fn new(environment: &HashMap<String, String>, home: &str) -> Option<Self> {
        let desktops: Vec<String> = environment
            .get("XDG_CURRENT_DESKTOP")
            .map(String::as_str)
            .unwrap_or_default()
            .split(':')
            .map(str::to_owned)
            .collect();
        if desktops.iter().any(|desktop| IGNORED_DESKTOPS.contains(&desktop.as_str())) {
            return None;
        }
        let value = |name: &str| environment.get(name).filter(|text| !text.is_empty()).cloned();
        let user = value("XDG_CONFIG_HOME")
            .filter(|path| path.starts_with('/'))
            .or_else(|| (!home.is_empty()).then(|| format!("{home}/.config")));
        let mut directories = Vec::new();
        if let Some(user) = user {
            directories.push(PathBuf::from(user));
        }
        let system = value("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".to_owned());
        for dir in system.split(':').filter(|path| path.starts_with('/')) {
            directories.push(PathBuf::from(dir));
        }
        let theme_override = value("GTK_THEME");
        Some(Self { desktops, directories, theme_override })
    }

    fn watched_files(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for directory in &self.directories {
            for name in WATCH_FILES {
                let candidate = directory.join(name);
                if let Ok(resolved) = fs::canonicalize(&candidate)
                    && resolved != candidate
                {
                    paths.push(resolved);
                }
                paths.push(candidate);
            }
        }
        paths
    }

    fn read(&self) -> PortalSnapshot {
        if self.desktops.iter().any(|desktop| desktop == "KDE") {
            self.plasma()
        } else {
            self.gtk()
        }
    }

    fn plasma(&self) -> PortalSnapshot {
        let settings = self.values(&["kdeglobals"]);
        let is_dark = settings
            .get("[Colors:Window]BackgroundNormal")
            .and_then(|value| is_dark_color(value))
            .or_else(|| settings.get("[General]ColorScheme").map(|value| is_dark_name(value)));
        let accent_color = settings
            .get("[Colors:Selection]BackgroundNormal")
            .and_then(|value| selection_color(value));
        let enable_animations = settings
            .get("[KDE]AnimationDurationFactor")
            .and_then(|value| value.parse::<f64>().ok())
            .map(|factor| factor > 0.0);
        PortalSnapshot {
            color_scheme: is_dark.map(|dark| if dark { 1 } else { 2 }),
            accent_color,
            enable_animations,
            high_contrast: None,
        }
    }

    fn gtk(&self) -> PortalSnapshot {
        let settings = self.values(&["gtk-3.0/settings.ini", GTK4]);
        let flag = |key: &str| {
            settings
                .get(&format!("[Settings]{key}"))
                .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        };
        let theme_name = if self.desktops.iter().any(|desktop| desktop == "XFCE") {
            self.xfce_theme()
        } else {
            None
        }
        .or_else(|| settings.get("[Settings]gtk-theme-name").cloned());
        let theme = theme_name.as_deref().map(is_dark_name);
        let is_dark = self.theme_override.as_deref().map(is_dark_name).or_else(|| {
            if theme == Some(true) {
                Some(true)
            } else {
                flag("gtk-application-prefer-dark-theme").or(theme)
            }
        });
        let enable_animations = if settings.get(MOTION_KEY).map(String::as_str) == Some("reduce") {
            Some(false)
        } else {
            flag("gtk-enable-animations")
        };
        PortalSnapshot {
            color_scheme: is_dark.map(|dark| if dark { 1 } else { 2 }),
            accent_color: None,
            enable_animations,
            high_contrast: None,
        }
    }

    fn xfce_theme(&self) -> Option<String> {
        for directory in &self.directories {
            for line in read_lines(&directory.join("xfce4/xfconf/xfce-perchannel-xml/xsettings.xml")) {
                if !line.contains("name=\"ThemeName\"") {
                    continue;
                }
                let mut parts = line.split(" value=\"");
                let _before = parts.next();
                if let (Some(rest), None) = (parts.next(), parts.next())
                    && let Some(theme) = rest.split('"').find(|segment| !segment.is_empty())
                {
                    return Some(theme.to_owned());
                }
            }
        }
        None
    }

    fn values(&self, files: &[&str]) -> HashMap<String, String> {
        let mut values = HashMap::new();
        for directory in &self.directories {
            for file in files {
                let mut group = String::new();
                let mut motion: Option<String> = None;
                for line in read_lines(&directory.join(file)) {
                    if line.starts_with('[') {
                        group = line;
                    } else if !line.starts_with('#')
                        && let Some((lhs, rhs)) = line.split_once('=')
                    {
                        let key = format!("{group}{}", lhs.trim());
                        if values.contains_key(&key) {
                            continue;
                        }
                        let value = rhs.trim().to_owned();
                        if key == MOTION_KEY {
                            if *file == GTK4 && group == "[Settings]" {
                                motion = Some(value);
                            }
                        } else {
                            values.insert(key, value);
                        }
                    }
                }
                if let Some(motion) = motion.filter(|value| value == "reduce" || value == "no-preference") {
                    values.insert(MOTION_KEY.to_owned(), motion);
                }
            }
        }
        values
    }
}

fn read_lines(path: &Path) -> Vec<String> {
    let Ok(metadata) = fs::metadata(path) else { return Vec::new() };
    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return Vec::new();
    }
    let Ok(data) = fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&data);
    text.split(['\n', '\r'])
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

fn is_dark_name(name: &str) -> bool {
    name.to_lowercase()
        .split(|character: char| !character.is_alphabetic())
        .any(|part| part.ends_with("dark"))
}

fn rgb(color: &str) -> Option<(u8, u8, u8)> {
    if let Some(digits) = color.strip_prefix('#') {
        if !matches!(digits.len(), 3 | 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        return if digits.len() == 3 {
            Some((((value >> 8) * 17) as u8, (((value >> 4) & 15) * 17) as u8, ((value & 15) * 17) as u8))
        } else {
            Some((((value >> 16) & 255) as u8, ((value >> 8) & 255) as u8, (value & 255) as u8))
        };
    }
    let fields: Vec<&str> = color.split(',').collect();
    if !matches!(fields.len(), 3 | 4) {
        return None;
    }
    let mut components = [0u8; 4];
    for (slot, field) in components.iter_mut().zip(fields.iter()) {
        let value = field.trim();
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *slot = value.parse::<u8>().ok()?;
    }
    Some((components[0], components[1], components[2]))
}

fn selection_color(color: &str) -> Option<[f64; 3]> {
    let (red, green, blue) = rgb(color)?;
    Some([f64::from(red) / 255.0, f64::from(green) / 255.0, f64::from(blue) / 255.0])
}

fn is_dark_color(color: &str) -> Option<bool> {
    let (red, green, blue) = rgb(color)?;
    Some((u32::from(red) * 11 + u32::from(green) * 16 + u32::from(blue) * 5) / 32 < 192)
}

const WATCH_MASK: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::DELETE)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MODIFY)
    .union(WatchFlags::CLOSE_WRITE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::MOVE_SELF)
    .union(WatchFlags::ATTRIB);

struct WatchSet {
    fd: OwnedFd,
    watches: HashMap<PathBuf, (i32, (u64, u64))>,
}

impl WatchSet {
    fn new() -> Option<Self> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        Some(Self { fd, watches: HashMap::new() })
    }

    fn remove_path(&mut self, path: &Path) {
        if let Some((wd, _)) = self.watches.remove(path)
            && !self.watches.values().any(|(other, _)| *other == wd)
        {
            let _ = inotify::remove_watch(&self.fd, wd);
        }
    }

    fn drop_descriptors(&mut self, gone: &HashSet<i32>, remove_kernel: &HashSet<i32>) {
        self.watches.retain(|_, (wd, _)| !gone.contains(wd));
        for wd in remove_kernel {
            let _ = inotify::remove_watch(&self.fd, *wd);
        }
    }

    fn follow(&mut self, files: &[PathBuf]) {
        for file in files {
            let Some(parent) = file.parent() else { continue };
            loop {
                let mut added_ancestor = None;
                let mut previous: Option<&Path> = None;
                for dir in parent.ancestors() {
                    if dir.as_os_str().is_empty() {
                        break;
                    }
                    let Ok(metadata) = fs::metadata(dir) else {
                        self.remove_path(dir);
                        previous = Some(dir);
                        continue;
                    };
                    let identity = (metadata.dev(), metadata.ino());
                    if self.watches.get(dir).map(|(_, old)| *old) != Some(identity) {
                        self.remove_path(dir);
                        if let Ok(wd) = inotify::add_watch(&self.fd, dir, WATCH_MASK) {
                            self.watches.insert(dir.to_path_buf(), (wd, identity));
                            if dir != parent {
                                added_ancestor = previous;
                            }
                        }
                    }
                    if self.watches.contains_key(dir) {
                        break;
                    }
                    previous = Some(dir);
                }
                if !added_ancestor.is_some_and(Path::exists) {
                    break;
                }
            }
        }
    }

    fn drain(&mut self) {
        let mut buffer = [MaybeUninit::<u8>::uninit(); 4096];
        let mut gone = HashSet::new();
        let mut remove_kernel = HashSet::new();
        let mut reader = inotify::Reader::new(&self.fd, &mut buffer);
        loop {
            match reader.next() {
                Ok(event) => {
                    let flags = event.events();
                    if flags.intersects(ReadFlags::DELETE_SELF | ReadFlags::MOVE_SELF | ReadFlags::IGNORED) {
                        gone.insert(event.wd());
                        if flags.contains(ReadFlags::MOVE_SELF) && !flags.contains(ReadFlags::IGNORED) {
                            remove_kernel.insert(event.wd());
                        }
                    }
                }
                Err(Errno::AGAIN) | Err(Errno::INTR) => break,
                Err(_) => break,
            }
        }
        if !gone.is_empty() {
            self.drop_descriptors(&gone, &remove_kernel);
        }
    }
}

pub struct FileWatch(OwnedFd);

impl FileWatch {
    pub fn start(files: impl Fn() -> Vec<PathBuf> + Send + 'static, mut changed: impl FnMut() + Send + 'static) -> Option<Self> {
        let stop = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).ok()?;
        let stop_reader = stop.try_clone().ok()?;
        let mut watch = WatchSet::new();
        if let Some(set) = watch.as_mut() {
            set.follow(&files());
        }
        thread::Builder::new()
            .name("loom-files".into())
            .spawn(move || {
                let fallback = Timespec { tv_sec: POLL_SECONDS, tv_nsec: 0 };
                loop {
                    let ready = if let Some(set) = watch.as_ref().filter(|set| !set.watches.is_empty()) {
                        let mut fds = [PollFd::new(&stop_reader, PollFlags::IN), PollFd::new(&set.fd, PollFlags::IN)];
                        match poll(&mut fds, None) {
                            Err(Errno::INTR) => continue,
                            Err(_) => break,
                            Ok(_) if fds[0].revents().contains(PollFlags::IN) => break,
                            Ok(_) => fds[1].revents().contains(PollFlags::IN),
                        }
                    } else {
                        let mut fds = [PollFd::new(&stop_reader, PollFlags::IN)];
                        match poll(&mut fds, Some(&fallback)) {
                            Err(Errno::INTR) => continue,
                            Err(_) => break,
                            Ok(_) if fds[0].revents().contains(PollFlags::IN) => break,
                            Ok(_) => true,
                        }
                    };
                    if ready {
                        if let Some(set) = watch.as_mut() {
                            set.drain();
                            set.follow(&files());
                        }
                        changed();
                    }
                }
            })
            .ok()?;
        Some(Self(stop))
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        let _ = write(&self.0, &1u64.to_ne_bytes());
    }
}

#[derive(Debug)]
struct AppearanceState {
    portal: Option<PortalSnapshot>,
    files: Option<ThemeFiles>,
    generation: u64,
    current: PortalAppearance,
}

impl AppearanceState {
    fn new(files: Option<ThemeFiles>) -> Self {
        let initial = files.as_ref().map(ThemeFiles::read);
        Self {
            portal: None,
            files,
            generation: 0,
            current: merge(None, initial),
        }
    }

    fn current(&self) -> PortalAppearance {
        self.current
    }

    fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    fn apply_portal(&mut self, generation: u64, snapshot: Option<PortalSnapshot>, files: Option<PortalSnapshot>) -> Option<PortalAppearance> {
        if generation != self.generation {
            return None;
        }
        self.portal = snapshot;
        self.commit(files)
    }

    fn refresh_files(&mut self, files: Option<PortalSnapshot>) -> Option<PortalAppearance> {
        self.commit(files)
    }

    fn clear_portal(&mut self, files: Option<PortalSnapshot>) -> Option<PortalAppearance> {
        self.generation += 1;
        self.portal = None;
        self.commit(files)
    }

    fn commit(&mut self, files: Option<PortalSnapshot>) -> Option<PortalAppearance> {
        let next = merge(self.portal, files);
        if next == self.current {
            return None;
        }
        self.current = next;
        Some(next)
    }
}

struct Tracker {
    state: AppearanceState,
    watch: Option<FileWatch>,
    notify: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Tracker {
    fn from_env() -> Self {
        Self {
            state: AppearanceState::new(ThemeFiles::from_env()),
            watch: None,
            notify: None,
        }
    }
}

static TRACKER: Mutex<Option<Tracker>> = Mutex::new(None);

fn tracker_lock() -> std::sync::MutexGuard<'static, Option<Tracker>> {
    TRACKER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn current() -> PortalAppearance {
    let files_to_refresh = {
        let mut slot = tracker_lock();
        let tracker = slot.get_or_insert_with(Tracker::from_env);
        if tracker.watch.is_some() {
            return tracker.state.current();
        }
        tracker.state.files.clone()
    };
    let snapshot = files_to_refresh.as_ref().map(ThemeFiles::read);
    let mut slot = tracker_lock();
    let tracker = slot.get_or_insert_with(Tracker::from_env);
    let _ = tracker.state.refresh_files(snapshot);
    tracker.state.current()
}

pub fn watch(notify: impl Fn() + Send + Sync + 'static) {
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(notify);
    let files = {
        let mut slot = tracker_lock();
        let tracker = slot.get_or_insert_with(Tracker::from_env);
        tracker.notify = Some(notify);
        if tracker.watch.is_some() {
            return;
        }
        tracker.state.files.clone()
    };
    let Some(files) = files else { return };
    let started = FileWatch::start(move || files.watched_files(), refresh_from_files);
    if let Some(started) = started {
        let mut slot = tracker_lock();
        let tracker = slot.get_or_insert_with(Tracker::from_env);
        if tracker.watch.is_none() {
            tracker.watch = Some(started);
        }
    }
}

fn refresh_from_files() {
    let files = {
        let slot = tracker_lock();
        let Some(tracker) = slot.as_ref() else { return };
        tracker.state.files.clone()
    };
    let snapshot = files.as_ref().map(ThemeFiles::read);
    let notify = {
        let mut slot = tracker_lock();
        let Some(tracker) = slot.as_mut() else { return };
        if tracker.state.refresh_files(snapshot).is_some() {
            tracker.notify.clone()
        } else {
            None
        }
    };
    if let Some(notify) = notify {
        notify();
    }
}

pub fn next_generation() -> u64 {
    let mut slot = tracker_lock();
    slot.get_or_insert_with(Tracker::from_env).state.next_generation()
}

pub fn apply_portal(generation: u64, snapshot: Option<PortalSnapshot>) -> bool {
    let files = {
        let mut slot = tracker_lock();
        let tracker = slot.get_or_insert_with(Tracker::from_env);
        if tracker.state.generation != generation {
            return false;
        }
        tracker.state.files.clone()
    };
    let files_snapshot = files.as_ref().map(ThemeFiles::read);
    let mut slot = tracker_lock();
    slot.get_or_insert_with(Tracker::from_env)
        .state
        .apply_portal(generation, snapshot, files_snapshot)
        .is_some()
}

pub fn clear_portal() -> bool {
    let files = {
        let mut slot = tracker_lock();
        let tracker = slot.get_or_insert_with(Tracker::from_env);
        tracker.state.files.clone()
    };
    let files_snapshot = files.as_ref().map(ThemeFiles::read);
    let mut slot = tracker_lock();
    slot.get_or_insert_with(Tracker::from_env)
        .state
        .clear_portal(files_snapshot)
        .is_some()
}

#[cfg(test)]
pub fn reset_for_test() {
    let previous = {
        let mut slot = tracker_lock();
        slot.replace(Tracker {
            state: AppearanceState::new(None),
            watch: None,
            notify: None,
        })
    };
    drop(previous);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test_folder::TestFolder;
    use std::{
        os::unix::fs::symlink,
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };
    use zbus::zvariant::DynamicType;

    fn message<B: serde::Serialize + DynamicType>(body: &B) -> Message {
        Message::signal("/org/freedesktop/portal/desktop", INTERFACE, "SettingChanged").unwrap().build(body).unwrap()
    }

    fn settings<const N: usize>(values: [(&str, Value<'_>); N]) -> Option<PortalAppearance> {
        read(&message(&HashMap::from([(NAMESPACE, HashMap::from(values))])))
    }

    fn change(namespace: &str, key: &str) -> bool {
        changed(&message(&(namespace, key, Value::from(1u32))))
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Channel {
        Appearance,
        DisplayOptions,
    }

    type ObserverEntry = (Channel, Arc<dyn Fn() + Send + Sync>);

    struct ObserverHarness {
        state: Mutex<AppearanceState>,
        observers: Mutex<(u64, HashMap<u64, ObserverEntry>)>,
        deliver: Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>,
        pending: Mutex<Vec<u64>>,
    }

    struct Token {
        id: u64,
        harness: Arc<ObserverHarness>,
    }

    impl Token {
        fn cancel(&self) {
            let removed = self.harness.observers.lock().unwrap().1.remove(&self.id);
            drop(removed);
        }
    }

    impl Drop for Token {
        fn drop(&mut self) {
            self.cancel();
        }
    }

    impl ObserverHarness {
        fn new(files: Option<ThemeFiles>, deliver: impl Fn(Box<dyn FnOnce() + Send>) + Send + Sync + 'static) -> Arc<Self> {
            let harness = Arc::new(Self {
                state: Mutex::new(AppearanceState::new(files)),
                observers: Mutex::new((0, HashMap::new())),
                deliver: Arc::new(deliver),
                pending: Mutex::new(Vec::new()),
            });
            harness.request();
            harness
        }

        fn immediate(files: Option<ThemeFiles>) -> Arc<Self> {
            Self::new(files, |work| work())
        }

        fn request(&self) {
            let generation = self.state.lock().unwrap().next_generation();
            self.pending.lock().unwrap().push(generation);
        }

        fn pending_count(&self) -> usize {
            self.pending.lock().unwrap().len()
        }

        fn reply(self: &Arc<Self>, snapshot: Option<PortalSnapshot>) {
            let generation = self.pending.lock().unwrap().remove(0);
            let files = self.state.lock().unwrap().files.clone();
            let file_snapshot = files.as_ref().map(ThemeFiles::read);
            let change = {
                let mut state = self.state.lock().unwrap();
                let previous = state.current();
                state.apply_portal(generation, snapshot, file_snapshot).map(|next| (previous, next))
            };
            if let Some((previous, next)) = change {
                self.notify_diff(previous, next);
            }
        }

        fn send_and_reply(self: &Arc<Self>, snapshot: Option<PortalSnapshot>) {
            self.request();
            self.reply(snapshot);
        }

        fn poll_files(self: &Arc<Self>) {
            let files = self.state.lock().unwrap().files.clone();
            let file_snapshot = files.as_ref().map(ThemeFiles::read);
            let change = {
                let mut state = self.state.lock().unwrap();
                let previous = state.current();
                state.refresh_files(file_snapshot).map(|next| (previous, next))
            };
            if let Some((previous, next)) = change {
                self.notify_diff(previous, next);
            }
        }

        fn current(&self) -> PortalAppearance {
            self.state.lock().unwrap().current()
        }

        fn observe(self: &Arc<Self>, channel: Channel, handler: impl Fn() + Send + Sync + 'static) -> Token {
            let mut lock = self.observers.lock().unwrap();
            lock.0 += 1;
            let id = lock.0;
            lock.1.insert(id, (channel, Arc::new(handler)));
            Token { id, harness: Arc::clone(self) }
        }

        fn notify_diff(self: &Arc<Self>, previous: PortalAppearance, next: PortalAppearance) {
            let appearance_changed = (previous.color_scheme == 1) != (next.color_scheme == 1)
                || previous.has_accent != next.has_accent
                || (previous.has_accent && (previous.red, previous.green, previous.blue) != (next.red, next.green, next.blue));
            let display_changed = previous.reduced_motion != next.reduced_motion || previous.high_contrast != next.high_contrast;
            let ids: Vec<u64> = {
                let lock = self.observers.lock().unwrap();
                lock.1
                    .iter()
                    .filter(|(_, (channel, _))| match channel {
                        Channel::Appearance => appearance_changed,
                        Channel::DisplayOptions => display_changed,
                    })
                    .map(|(id, _)| *id)
                    .collect()
            };
            if ids.is_empty() {
                return;
            }
            let weak = Arc::downgrade(self);
            (self.deliver)(Box::new(move || {
                let Some(harness) = weak.upgrade() else { return };
                for id in ids {
                    let handler = harness.observers.lock().unwrap().1.get(&id).map(|(_, handler)| Arc::clone(handler));
                    if let Some(handler) = handler {
                        handler();
                    }
                }
            }));
        }
    }

    fn theme_files(folder: &TestFolder, desktop: &str, extra: &[(&str, &str)]) -> Option<ThemeFiles> {
        let mut environment = HashMap::from([
            ("XDG_CURRENT_DESKTOP".to_owned(), desktop.to_owned()),
            ("XDG_CONFIG_DIRS".to_owned(), format!("relative:{}", folder.path("system"))),
        ]);
        for (key, value) in extra {
            environment.insert((*key).to_owned(), (*value).to_owned());
        }
        ThemeFiles::new(&environment, &folder.path(""))
    }

    fn scheme(folder: &TestFolder, desktop: &str, extra: &[(&str, &str)]) -> Option<u32> {
        theme_files(folder, desktop, extra)?.read().color_scheme
    }

    #[test]
    fn settings_are_read_together() {
        let values = [
            ("color-scheme", Value::from(1u32)),
            ("accent-color", Value::from((0.25, 0.5, 1.))),
            ("reduced-motion", Value::from(1u32)),
            ("contrast", Value::from(1u32)),
        ];
        let expected = PortalAppearance { red: 0.25, green: 0.5, blue: 1., color_scheme: 1, has_accent: true, reduced_motion: true, high_contrast: true };
        assert_eq!(settings(values), Some(expected));
        let told = LoomAppearance { red: 0.25, green: 0.5, blue: 1., alpha: 1., dark: true, reduced_motion: true, reduced_transparency: true };
        assert_eq!(LoomAppearance::from(expected), told);
        for color_scheme in [0, 2] {
            assert_eq!(LoomAppearance::from(PortalAppearance { color_scheme, ..PortalAppearance::default() }), LoomAppearance::default());
        }
    }

    #[test]
    fn missing_settings_have_no_preference() {
        assert_eq!(settings([]), Some(PortalAppearance::default()));
        assert_eq!(read(&message(&HashMap::<&str, HashMap<&str, Value>>::new())), Some(PortalAppearance::default()));
        let other = HashMap::from([("org.gnome.desktop.interface", HashMap::from([("color-scheme", Value::from(1u32))]))]);
        assert_eq!(read(&message(&other)), Some(PortalAppearance::default()));
    }

    #[test]
    fn unknown_values_have_no_preference() {
        let scheme = |value: Value<'_>| settings([("color-scheme", value)]).unwrap().color_scheme;
        assert_eq!(scheme(Value::from(2u32)), 2);
        assert_eq!(scheme(Value::from(3u32)), 0);
        assert_eq!(scheme(Value::from("dark")), 0);
        assert_eq!(scheme(Value::from(1i32)), 0);
        let motion = |value: Value<'_>| settings([("reduced-motion", value)]).unwrap().reduced_motion;
        assert!(!motion(Value::from(0u32)));
        assert!(!motion(Value::from(2u32)));
        assert!(!motion(Value::from(true)));
        let contrast = |value: Value<'_>| settings([("contrast", value)]).unwrap().high_contrast;
        assert!(contrast(Value::from(1u32)));
        assert!(!contrast(Value::from(0u32)));
        assert!(!contrast(Value::from(2u32)));
        assert!(!contrast(Value::from(true)));
    }

    #[test]
    fn an_invalid_accent_is_unset_and_keeps_the_other_settings() {
        let dark = PortalAppearance { color_scheme: 1, ..PortalAppearance::default() };
        let accents = [
            Value::from((-0.01, 0., 0.)),
            Value::from((0., 1.01, 0.)),
            Value::from((0., 0., f64::NAN)),
            Value::from((f64::INFINITY, 0., 0.)),
            Value::from((0., 0.)),
            Value::from((0., 0., 0., 1.)),
            Value::from((0u32, 0u32, 0u32)),
            Value::from("#3584e4"),
        ];
        for accent in accents {
            assert_eq!(settings([("color-scheme", Value::from(1u32)), ("accent-color", accent)]), Some(dark));
        }
        let black = PortalAppearance { has_accent: true, ..PortalAppearance::default() };
        assert_eq!(settings([("accent-color", Value::from((0., 0., 0.)))]), Some(black));
    }

    #[test]
    fn malformed_replies_are_dropped() {
        assert_eq!(read(&message(&1u32)), None);
        assert_eq!(read(&message(&HashMap::from([(NAMESPACE, "dark")]))), None);
        assert_eq!(settings([("color-scheme", Value::from(1u32)), ("other", Value::from("a".repeat(BODY_LIMIT)))]), None);
    }

    #[test]
    fn primary_paste_is_off_only_when_the_desktop_says_so() {
        let paste = |value: Value<'_>| primary_paste(&message(&HashMap::from([(GNOME, HashMap::from([(PRIMARY_PASTE, value)]))])));
        assert!(!paste(Value::from(false)));
        assert!(paste(Value::from(true)));
        assert!(paste(Value::from(0u32)));
        assert!(primary_paste(&message(&HashMap::<&str, HashMap<&str, Value>>::new())));
        assert!(changed(&message(&(GNOME, PRIMARY_PASTE, Value::from(false)))));
    }

    fn reduced(portal: Option<Value<'_>>, animations: Option<Value<'_>>) -> bool {
        let portal = portal.into_iter().map(|value| (REDUCED_MOTION, value)).collect::<HashMap<_, _>>();
        let gnome = animations.into_iter().map(|value| (ANIMATIONS, value)).collect::<HashMap<_, _>>();
        read(&message(&HashMap::from([(NAMESPACE, portal), (GNOME, gnome)]))).unwrap().reduced_motion
    }

    #[test]
    fn switched_off_animations_reduce_motion_where_the_portal_has_no_preference_key() {
        assert!(reduced(None, Some(Value::from(false))));
        assert!(!reduced(None, Some(Value::from(true))));
        assert!(!reduced(None, None));
        let alone = HashMap::from([(GNOME, HashMap::from([(ANIMATIONS, Value::from(false))]))]);
        assert!(read(&message(&alone)).unwrap().reduced_motion);
    }

    #[test]
    fn the_portals_own_motion_preference_wins() {
        assert!(!reduced(Some(Value::from(0u32)), Some(Value::from(false))));
        assert!(!reduced(Some(Value::from(2u32)), Some(Value::from(false))));
        assert!(reduced(Some(Value::from(1u32)), Some(Value::from(true))));
    }

    #[test]
    fn a_motion_setting_of_a_wrong_type_is_not_a_setting() {
        assert!(reduced(Some(Value::from(true)), Some(Value::from(false))));
        assert!(!reduced(None, Some(Value::from(0u32))));
        assert!(!reduced(None, Some(Value::from("false"))));
        assert!(reduced(Some(Value::from(1u32)), Some(Value::from(0u32))));
    }

    #[test]
    fn a_change_of_the_animation_switch_is_reported() {
        assert!(change(GNOME, ANIMATIONS));
        assert!(!change(NAMESPACE, ANIMATIONS));
    }

    #[test]
    fn only_used_settings_report_a_change() {
        for key in ["color-scheme", "accent-color", "reduced-motion", "contrast"] {
            assert!(change(NAMESPACE, key));
            assert!(!change("org.gnome.desktop.interface", key));
        }
        assert!(!change(NAMESPACE, "text-size"));
        assert!(!changed(&message(&(NAMESPACE, "color-scheme"))));
        assert!(!changed(&message(&(NAMESPACE, "color-scheme", Value::from("a".repeat(BODY_LIMIT))))));
    }

    #[test]
    fn missing_portal_and_keys_keep_defaults() {
        let harness = ObserverHarness::immediate(None);
        assert_eq!(harness.pending_count(), 1);
        assert_eq!(harness.current(), PortalAppearance::default());

        let notifications = Arc::new(AtomicUsize::new(0));
        let count_a = Arc::clone(&notifications);
        let count_d = Arc::clone(&notifications);
        let _appearance = harness.observe(Channel::Appearance, move || {
            count_a.fetch_add(1, Ordering::Relaxed);
        });
        let _display = harness.observe(Channel::DisplayOptions, move || {
            count_d.fetch_add(1, Ordering::Relaxed);
        });
        harness.reply(None);
        assert_eq!(notifications.load(Ordering::Relaxed), 0);
        assert_eq!(harness.current().color_scheme, 0);
        assert!(!harness.current().has_accent);
        assert!(!harness.current().reduced_motion);

        harness.send_and_reply(Some(PortalSnapshot::default()));
        assert_eq!(notifications.load(Ordering::Relaxed), 0);
        assert_eq!(harness.current().color_scheme, 0);
        assert!(!harness.current().has_accent);
        assert!(!harness.current().reduced_motion);
    }

    #[test]
    fn maps_values() {
        let accent = [0.2, 0.4, 0.6];
        let harness = ObserverHarness::immediate(None);
        harness.reply(None);
        let appearance_changes = Arc::new(AtomicUsize::new(0));
        let display_changes = Arc::new(AtomicUsize::new(0));
        let a_count = Arc::clone(&appearance_changes);
        let d_count = Arc::clone(&display_changes);
        let _a = harness.observe(Channel::Appearance, move || {
            a_count.fetch_add(1, Ordering::Relaxed);
        });
        let _d = harness.observe(Channel::DisplayOptions, move || {
            d_count.fetch_add(1, Ordering::Relaxed);
        });

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(1),
            accent_color: Some(accent),
            enable_animations: Some(false),
            high_contrast: None,
        }));
        let current = harness.current();
        assert_eq!(current.color_scheme, 1);
        assert!(current.has_accent);
        assert!((current.red - 0.2).abs() < 1e-12);
        assert!((current.green - 0.4).abs() < 1e-12);
        assert!((current.blue - 0.6).abs() < 1e-12);
        assert!(current.reduced_motion);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 1);
        assert_eq!(display_changes.load(Ordering::Relaxed), 1);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(2),
            accent_color: Some(accent),
            enable_animations: Some(true),
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 2);
        assert!(!harness.current().reduced_motion);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 2);
        assert_eq!(display_changes.load(Ordering::Relaxed), 2);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(0),
            accent_color: None,
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 0);
        assert!(!harness.current().has_accent);
        assert!(!harness.current().reduced_motion);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 3);
        assert_eq!(display_changes.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn unknown_schemes_and_out_of_range_colors_mean_no_preference() {
        let accent = [0.2, 0.4, 0.6];
        for color in [[-0.1, 0.5, 0.5], [1.2, 0.5, 0.5], [f64::NAN, 0.5, 0.5]] {
            let harness = ObserverHarness::immediate(None);
            harness.reply(Some(PortalSnapshot {
                color_scheme: Some(1),
                accent_color: Some(accent),
                enable_animations: None,
                high_contrast: None,
            }));
            let changes = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&changes);
            let _token = harness.observe(Channel::Appearance, move || {
                count.fetch_add(1, Ordering::Relaxed);
            });

            harness.send_and_reply(Some(PortalSnapshot {
                color_scheme: Some(1),
                accent_color: Some(color),
                enable_animations: None,
                high_contrast: None,
            }));
            assert_eq!(harness.current().color_scheme, 1);
            assert!(!harness.current().has_accent);
            assert_eq!(changes.load(Ordering::Relaxed), 1);

            harness.send_and_reply(Some(PortalSnapshot {
                color_scheme: Some(7),
                accent_color: Some(color),
                enable_animations: None,
                high_contrast: None,
            }));
            assert_eq!(harness.current().color_scheme, 0);
            assert_eq!(changes.load(Ordering::Relaxed), 2);
        }
    }

    #[test]
    fn cancelling_an_observer_can_release_another_observation() {
        let harness = ObserverHarness::immediate(None);
        harness.reply(None);
        let nested = harness.observe(Channel::Appearance, || {});
        let outer = harness.observe(Channel::Appearance, move || {
            let _keep = &nested;
        });
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            outer.cancel();
            done_tx.send(()).unwrap();
        });
        done_rx.recv_timeout(Duration::from_secs(2)).expect("nested observer cancellation stalled");
    }

    #[test]
    fn notifies_once_per_real_change_and_honors_cancellation() {
        let accent = [0.2, 0.4, 0.6];
        let harness = ObserverHarness::immediate(None);
        harness.reply(None);
        let first = Arc::new(AtomicUsize::new(0));
        let second = Arc::new(AtomicUsize::new(0));
        let display = Arc::new(AtomicUsize::new(0));
        let (f, s, d) = (Arc::clone(&first), Arc::clone(&second), Arc::clone(&display));
        let token = harness.observe(Channel::Appearance, move || {
            f.fetch_add(1, Ordering::Relaxed);
        });
        let _second_token = harness.observe(Channel::Appearance, move || {
            s.fetch_add(1, Ordering::Relaxed);
        });
        let display_token = harness.observe(Channel::DisplayOptions, move || {
            d.fetch_add(1, Ordering::Relaxed);
        });

        let dark = PortalSnapshot {
            color_scheme: Some(1),
            accent_color: Some(accent),
            enable_animations: Some(false),
            high_contrast: None,
        };
        harness.send_and_reply(Some(dark));
        assert_eq!([first.load(Ordering::Relaxed), second.load(Ordering::Relaxed), display.load(Ordering::Relaxed)], [1, 1, 1]);
        harness.send_and_reply(Some(dark));
        assert_eq!([first.load(Ordering::Relaxed), second.load(Ordering::Relaxed), display.load(Ordering::Relaxed)], [1, 1, 1]);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(1),
            accent_color: Some([0.7, 0.4, 0.6]),
            enable_animations: Some(false),
            high_contrast: None,
        }));
        assert_eq!([first.load(Ordering::Relaxed), second.load(Ordering::Relaxed), display.load(Ordering::Relaxed)], [2, 2, 1]);

        token.cancel();
        display_token.cancel();
        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(2),
            accent_color: Some(accent),
            enable_animations: Some(true),
            high_contrast: None,
        }));
        assert_eq!([first.load(Ordering::Relaxed), second.load(Ordering::Relaxed), display.load(Ordering::Relaxed)], [2, 3, 1]);
    }

    #[test]
    fn cancelling_an_appearance_callback_releases_its_display_observation() {
        let harness = ObserverHarness::immediate(None);
        let display = harness.observe(Channel::DisplayOptions, || panic!("cancelled display callback"));
        let token = harness.observe(Channel::Appearance, move || {
            display.cancel();
            panic!("cancelled appearance callback");
        });
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            token.cancel();
            done_tx.send(()).unwrap();
        });
        done_rx.recv_timeout(Duration::from_secs(2)).expect("cancellation stalled");
        harness.reply(Some(PortalSnapshot {
            color_scheme: Some(1),
            accent_color: None,
            enable_animations: Some(false),
            high_contrast: None,
        }));
    }

    #[test]
    fn cancellation_before_queued_delivery_skips_the_handler() {
        let queued: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>> = Arc::new(Mutex::new(Vec::new()));
        let queue_ref = Arc::clone(&queued);
        let harness = ObserverHarness::new(None, move |work| {
            queue_ref.lock().unwrap().push(work);
        });
        harness.reply(None);
        let first = Arc::new(AtomicUsize::new(0));
        let second = Arc::new(AtomicUsize::new(0));
        let (f, s) = (Arc::clone(&first), Arc::clone(&second));
        let token = harness.observe(Channel::Appearance, move || {
            f.fetch_add(1, Ordering::Relaxed);
        });
        let _second_token = harness.observe(Channel::Appearance, move || {
            s.fetch_add(1, Ordering::Relaxed);
        });
        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(1),
            accent_color: None,
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(queued.lock().unwrap().len(), 1);
        token.cancel();
        let job = queued.lock().unwrap().remove(0);
        job();
        assert_eq!([first.load(Ordering::Relaxed), second.load(Ordering::Relaxed)], [0, 1]);
    }

    #[test]
    fn restart_rereads_and_ignores_stale_replies() {
        let accent = [0.2, 0.4, 0.6];
        let harness = ObserverHarness::immediate(None);
        harness.reply(None);
        let changes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&changes);
        let _token = harness.observe(Channel::Appearance, move || {
            count.fetch_add(1, Ordering::Relaxed);
        });

        harness.request();
        harness.request();
        assert_eq!(harness.pending_count(), 2);

        harness.reply(Some(PortalSnapshot {
            color_scheme: Some(2),
            accent_color: None,
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 0);
        assert_eq!(changes.load(Ordering::Relaxed), 0);

        harness.reply(Some(PortalSnapshot {
            color_scheme: Some(1),
            accent_color: Some(accent),
            enable_animations: Some(false),
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 1);
        assert!(harness.current().has_accent);
        assert_eq!([harness.current().red, harness.current().green, harness.current().blue], accent);
        assert_eq!(changes.load(Ordering::Relaxed), 1);

        harness.request();
        assert_eq!(harness.pending_count(), 1);
        harness.reply(Some(PortalSnapshot {
            color_scheme: Some(0),
            accent_color: None,
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 0);
        assert!(!harness.current().has_accent);
        assert_eq!(changes.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn gtk_settings_choose_the_scheme() {
        let folder = TestFolder::new();
        assert_eq!(theme_files(&folder, "sway", &[]).unwrap().read(), PortalSnapshot::default());
        let cases = [
            ("gtk-theme-name=Adwaita-dark", 1),
            ("gtk-theme-name = Mint-Y-Dark-Aqua", 1),
            ("gtk-theme-name=Arc-Darker", 2),
            ("gtk-theme-name=Adwaita", 2),
            ("gtk-theme-name=Adwaita\ngtk-application-prefer-dark-theme=1", 1),
            ("gtk-application-prefer-dark-theme=TRUE", 1),
            ("gtk-theme-name=Adwaita-dark\ngtk-application-prefer-dark-theme=0", 1),
            ("#gtk-theme-name=Adwaita-dark\ngtk-application-prefer-dark-theme=false", 2),
        ];
        for (body, expected) in cases {
            folder.write(".config/gtk-3.0/settings.ini", &format!("[Settings]\r\n{body}\r\n"));
            assert_eq!(scheme(&folder, "sway", &[]), Some(expected), "{body}");
        }
        assert_eq!(scheme(&folder, "sway", &[("GTK_THEME", "Adwaita:dark")]), Some(1));
        folder.write(".config/gtk-3.0/settings.ini", "[Other]\ngtk-theme-name=Adwaita-dark\n");
        assert_eq!(scheme(&folder, "sway", &[]), None);
        folder.write("system/gtk-3.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        assert_eq!(scheme(&folder, "sway", &[]), Some(1));
        assert_eq!(scheme(&folder, "sway", &[("GTK_THEME", "Adwaita")]), Some(2));
        folder.write("own/gtk-4.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita\n");
        let own = folder.path("own");
        assert_eq!(scheme(&folder, "sway", &[("XDG_CONFIG_HOME", &own)]), Some(2));
    }

    #[test]
    fn gtk4_motion_uses_the_last_entry_of_the_first_valid_file() {
        let folder = TestFolder::new();
        let user = ".config/gtk-4.0/settings.ini";
        let system = "system/gtk-4.0/settings.ini";
        let key = "gtk-interface-reduced-motion";
        let settings = theme_files(&folder, "sway", &[]).unwrap();
        folder.write(".config/gtk-3.0/settings.ini", &format!("[Settings]\n{key}=reduce"));
        for value in ["", "1", "REDUCE", "true", "reduce-more"] {
            folder.write(user, &format!("[Settings]\n{key}={value}\n#{key}=reduce\n[Other]\n{key}=reduce"));
            assert_eq!(settings.read().enable_animations, None, "{value}");
        }
        folder.write(system, &format!("[Settings]\n{key} = reduce "));
        assert_eq!(settings.read().enable_animations, Some(false));
        assert_eq!(theme_files(&folder, "KDE", &[]).unwrap().read().enable_animations, None);
        folder.write(user, "[Settings]gtk-\ninterface-reduced-motion=no-preference");
        assert_eq!(settings.read().enable_animations, Some(false));
        folder.write(user, &format!("[Settings]\n{key}=reduce\n{key}=no-preference"));
        assert_eq!(settings.read().enable_animations, None);
        folder.write(user, &format!("[Settings]\ngtk-enable-animations=true\n{key}=no-preference"));
        assert_eq!(settings.read().enable_animations, Some(true));
        folder.write(user, &format!("[Settings]\n{key}=no-preference\n{key}=unknown"));
        assert_eq!(settings.read().enable_animations, Some(false));
        folder.write(system, &format!("[Settings]\n{key}=no-preference"));
        folder.write(user, &format!("[Settings]\n{key}=reduce\n{key}=unknown"));
        assert_eq!(settings.read().enable_animations, None);
        folder.write(user, &format!("[Settings]\n{key}=no-preference\n{key}=reduce"));
        assert_eq!(settings.read().enable_animations, Some(false));
    }

    #[test]
    fn gtk4_motion_changes_only_notify_when_the_effective_preference_changes() {
        let folder = TestFolder::new();
        let path = ".config/gtk-4.0/settings.ini";
        let harness = ObserverHarness::immediate(theme_files(&folder, "sway", &[]));
        harness.reply(None);
        let motions = Arc::new(Mutex::new(Vec::new()));
        let motions_ref = Arc::clone(&motions);
        let harness_ref = Arc::clone(&harness);
        let _display = harness.observe(Channel::DisplayOptions, move || {
            motions_ref.lock().unwrap().push(harness_ref.current().reduced_motion);
        });
        let _appearance = harness.observe(Channel::Appearance, || panic!("motion changed the theme"));
        assert!(!harness.current().reduced_motion);

        folder.write(path, "[Settings]\ngtk-enable-animations=true\ngtk-interface-reduced-motion=reduce");
        harness.poll_files();
        harness.poll_files();
        assert_eq!(*motions.lock().unwrap(), vec![true]);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: None,
            accent_color: None,
            enable_animations: Some(true),
            high_contrast: None,
        }));
        assert!(harness.current().reduced_motion);

        folder.write(path, "[Settings]\ngtk-enable-animations=true");
        harness.poll_files();
        assert_eq!(*motions.lock().unwrap(), vec![true, false]);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: None,
            accent_color: None,
            enable_animations: Some(false),
            high_contrast: None,
        }));
        folder.write(path, "[Settings]\ngtk-interface-reduced-motion=no-preference");
        harness.poll_files();
        assert!(harness.current().reduced_motion);

        folder.write(path, "[Settings]\ngtk-enable-animations=0\ngtk-interface-reduced-motion=no-preference");
        harness.send_and_reply(None);
        assert!(harness.current().reduced_motion);
        assert_eq!(*motions.lock().unwrap(), vec![true, false, true]);
    }

    #[test]
    fn xfce_theme_comes_before_the_gtk_file() {
        let folder = TestFolder::new();
        folder.write(".config/gtk-3.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita\n");
        folder.write(
            ".config/xfce4/xfconf/xfce-perchannel-xml/xsettings.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<channel name=\"xsettings\" version=\"1.0\">\n  <property name=\"Net\" type=\"empty\">\n    <property name=\"ThemeName\" type=\"string\" value=\"Greybird-dark\"/>\n    <property name=\"IconThemeName\" type=\"string\" value=\"elementary\"/>\n  </property>\n</channel>\n",
        );
        assert_eq!(scheme(&folder, "XFCE", &[]), Some(1));
        assert_eq!(scheme(&folder, "i3", &[]), Some(2));
    }

    #[test]
    fn plasma_uses_its_colors_and_animation_speed() {
        let folder = TestFolder::new();
        folder.write(".config/gtk-3.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        assert_eq!(scheme(&folder, "KDE", &[]), None);
        folder.write("system/kdeglobals", "[General]\nColorScheme=BreezeDark\n\n[KDE]\nAnimationDurationFactor=0\n");
        assert_eq!(
            theme_files(&folder, "KDE", &[]).unwrap().read(),
            PortalSnapshot {
                color_scheme: Some(1),
                accent_color: None,
                enable_animations: Some(false),
                high_contrast: None,
            }
        );
        for (color, expected) in [
            ("239,240,241", 2),
            ("32,35,38", 1),
            ("192,192,192", 2),
            ("191,191,191,255", 1),
            ("300,0,0", 1),
            ("255,255,255,x", 1),
        ] {
            folder.write(
                ".config/kdeglobals",
                &format!("[Colors:View]\nBackgroundNormal=0,0,0\n[Colors:Window]\nBackgroundNormal={color}\n[KDE]\nAnimationDurationFactor=0.5\n"),
            );
            assert_eq!(
                theme_files(&folder, "KDE", &[]).unwrap().read(),
                PortalSnapshot {
                    color_scheme: Some(expected),
                    accent_color: None,
                    enable_animations: Some(true),
                    high_contrast: None,
                },
                "{color}"
            );
        }
    }

    #[test]
    fn plasma_hex_colors_match_byte_triples() {
        let folder = TestFolder::new();
        for accent in ["#369", "#336699", "#80336699"] {
            folder.write(".config/kdeglobals", &format!("[Colors:Window]\nBackgroundNormal=#c0C0c0\n[Colors:Selection]\nBackgroundNormal={accent}"));
            assert_eq!(
                theme_files(&folder, "KDE", &[]).unwrap().read(),
                PortalSnapshot {
                    color_scheme: Some(2),
                    accent_color: Some([0.2, 0.4, 0.6]),
                    enable_animations: None,
                    high_contrast: None,
                },
                "{accent}"
            );
        }
        folder.write(".config/kdeglobals", "[Colors:Window]\nBackgroundNormal=#ffBFBFBF");
        assert_eq!(scheme(&folder, "KDE", &[]), Some(1));
    }

    #[test]
    fn plasma_selection_color_uses_the_first_configured_byte_triple() {
        let folder = TestFolder::new();
        let selection = "[Colors:Selection]\nBackgroundNormal=";
        folder.write(".config/kdeglobals", "[General]\nAccentColor=1,2,3\n[Colors:Window]\nBackgroundNormal=4,5,6\n");
        assert_eq!(theme_files(&folder, "KDE", &[]).unwrap().read().accent_color, None);
        folder.write("system/kdeglobals", &format!("{selection}0,255,0"));
        assert_eq!(theme_files(&folder, "KDE", &[]).unwrap().read().accent_color, Some([0.0, 1.0, 0.0]));
        folder.write(".config/kdeglobals", &format!("{selection} 51, 102,153 , 42\n"));
        assert_eq!(theme_files(&folder, "KDE", &[]).unwrap().read().accent_color, Some([0.2, 0.4, 0.6]));
        assert_eq!(theme_files(&folder, "sway", &[]).unwrap().read().accent_color, None);
        for value in ["", "#", "#1234", "#12xz56", "#+12345", "1,2", "1,,2,3", "1,2,3,", "1,2,3,4,5", "1,2,+3", "-1,2,3", "1,2,x", "256,0,0", "1,2,3,256", "1,2,3,x"] {
            folder.write(".config/kdeglobals", &format!("{selection}{value}"));
            assert_eq!(theme_files(&folder, "KDE", &[]).unwrap().read().accent_color, None, "{value}");
        }
    }

    #[test]
    fn plasma_accent_tracks_file_changes_when_the_portal_has_no_valid_color() {
        let folder = TestFolder::new();
        let selection = "[Colors:Selection]\nBackgroundNormal=";
        let path = ".config/kdeglobals";
        folder.write(path, &format!("{selection}51,102,153,0"));
        let harness = ObserverHarness::immediate(theme_files(&folder, "KDE", &[]));
        harness.reply(None);
        let appearance_changes = Arc::new(AtomicUsize::new(0));
        let display_changes = Arc::new(AtomicUsize::new(0));
        let (a_ref, d_ref) = (Arc::clone(&appearance_changes), Arc::clone(&display_changes));
        let _a = harness.observe(Channel::Appearance, move || {
            a_ref.fetch_add(1, Ordering::Relaxed);
        });
        let _d = harness.observe(Channel::DisplayOptions, move || {
            d_ref.fetch_add(1, Ordering::Relaxed);
        });

        let first = [0.2, 0.4, 0.6];
        assert!(harness.current().has_accent);
        assert_eq!([harness.current().red, harness.current().green, harness.current().blue], first);

        folder.write(path, &format!("{selection}51,102,153,255"));
        harness.poll_files();
        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: None,
            accent_color: Some(first),
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 0);

        let portal = [1.0, 0.0, 0.0];
        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: None,
            accent_color: Some(portal),
            enable_animations: None,
            high_contrast: None,
        }));
        folder.write(path, &format!("{selection}0,0,255"));
        harness.poll_files();
        assert_eq!([harness.current().red, harness.current().green, harness.current().blue], portal);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 1);

        for red in [f64::NAN, f64::INFINITY, -1.0, 2.0] {
            harness.send_and_reply(Some(PortalSnapshot {
                color_scheme: None,
                accent_color: Some([red, 0.0, 0.0]),
                enable_animations: None,
                high_contrast: None,
            }));
            assert_eq!([harness.current().red, harness.current().green, harness.current().blue], [0.0, 0.0, 1.0]);
            assert_eq!(appearance_changes.load(Ordering::Relaxed), 2);
        }
        harness.send_and_reply(Some(PortalSnapshot::default()));
        harness.send_and_reply(None);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 2);

        folder.write(path, &format!("{selection}0,255,0"));
        harness.poll_files();
        harness.poll_files();
        assert_eq!(harness.current().green, 1.0);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 3);

        fs::remove_file(folder.path(path)).unwrap();
        harness.poll_files();
        assert!(!harness.current().has_accent);
        assert_eq!([appearance_changes.load(Ordering::Relaxed), display_changes.load(Ordering::Relaxed)], [4, 0]);
    }

    #[test]
    fn portal_switch_to_light_uses_only_the_available_plasma_accent() {
        for has_color in [false, true] {
            let folder = TestFolder::new();
            if has_color {
                folder.write(".config/kdeglobals", "[Colors:Selection]\nBackgroundNormal=0,0,255");
            }
            let harness = ObserverHarness::immediate(theme_files(&folder, "KDE", &[]));
            harness.reply(Some(PortalSnapshot {
                color_scheme: Some(1),
                accent_color: Some([0.25, 0.5, 1.0]),
                enable_animations: Some(false),
                high_contrast: None,
            }));
            let appearance_changes = Arc::new(AtomicUsize::new(0));
            let display_changes = Arc::new(AtomicUsize::new(0));
            let (a_ref, d_ref) = (Arc::clone(&appearance_changes), Arc::clone(&display_changes));
            let _a = harness.observe(Channel::Appearance, move || {
                a_ref.fetch_add(1, Ordering::Relaxed);
            });
            let _d = harness.observe(Channel::DisplayOptions, move || {
                d_ref.fetch_add(1, Ordering::Relaxed);
            });

            harness.send_and_reply(Some(PortalSnapshot {
                color_scheme: Some(2),
                accent_color: None,
                enable_animations: None,
                high_contrast: None,
            }));
            assert_eq!(harness.current().color_scheme, 2);
            assert_eq!(harness.current().has_accent, has_color);
            if has_color {
                assert_eq!([harness.current().red, harness.current().green, harness.current().blue], [0.0, 0.0, 1.0]);
            }
            assert!(!harness.current().reduced_motion);
            assert_eq!([appearance_changes.load(Ordering::Relaxed), display_changes.load(Ordering::Relaxed)], [1, 1]);
        }
    }

    #[test]
    fn desktops_with_their_own_scheme_ignore_the_files() {
        let folder = TestFolder::new();
        for desktop in ["GNOME", "ubuntu:GNOME", "X-Cinnamon", "MATE", "Budgie", "Unity:Unity7:ubuntu", "Pantheon", "COSMIC"] {
            assert!(theme_files(&folder, desktop, &[]).is_none(), "{desktop}");
        }
    }

    #[test]
    fn files_fill_in_for_the_portal_and_follow_changes() {
        let folder = TestFolder::new();
        folder.write(".config/gtk-3.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita-dark\ngtk-enable-animations=0\n");
        let harness = ObserverHarness::immediate(theme_files(&folder, "sway", &[]));
        harness.reply(None);
        let appearance_changes = Arc::new(AtomicUsize::new(0));
        let display_changes = Arc::new(AtomicUsize::new(0));
        let (a_ref, d_ref) = (Arc::clone(&appearance_changes), Arc::clone(&display_changes));
        let _a = harness.observe(Channel::Appearance, move || {
            a_ref.fetch_add(1, Ordering::Relaxed);
        });
        let _d = harness.observe(Channel::DisplayOptions, move || {
            d_ref.fetch_add(1, Ordering::Relaxed);
        });

        assert_eq!(harness.current().color_scheme, 1);
        assert!(harness.current().reduced_motion);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(0),
            accent_color: None,
            enable_animations: Some(true),
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 1);
        assert!(harness.current().reduced_motion);
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 0);

        harness.send_and_reply(Some(PortalSnapshot {
            color_scheme: Some(2),
            accent_color: None,
            enable_animations: None,
            high_contrast: None,
        }));
        assert_eq!(harness.current().color_scheme, 2);
        harness.poll_files();
        assert_eq!(appearance_changes.load(Ordering::Relaxed), 1);

        harness.send_and_reply(None);
        assert_eq!(harness.current().color_scheme, 1);
        folder.write(".config/gtk-3.0/settings.ini", "[Settings]\ngtk-theme-name=Adwaita\n");
        harness.poll_files();
        harness.poll_files();
        assert_eq!(harness.current().color_scheme, 2);
        assert!(!harness.current().reduced_motion);
        assert_eq!([appearance_changes.load(Ordering::Relaxed), display_changes.load(Ordering::Relaxed)], [3, 1]);
    }

    fn wait_for_dark(state: &Mutex<AppearanceState>, dark: bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while (state.lock().unwrap().current().color_scheme == 1) != dark && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        (state.lock().unwrap().current().color_scheme == 1) == dark
    }

    fn watch_state(files: ThemeFiles) -> (Arc<Mutex<AppearanceState>>, FileWatch) {
        let state = Arc::new(Mutex::new(AppearanceState::new(Some(files.clone()))));
        let state_ref = Arc::clone(&state);
        let files_ref = files.clone();
        let watch = FileWatch::start(
            move || files.watched_files(),
            move || {
                let snapshot = files_ref.read();
                let _ = state_ref.lock().unwrap().refresh_files(Some(snapshot));
            },
        )
        .expect("inotify watch");
        (state, watch)
    }

    #[test]
    fn a_replaced_missing_or_linked_theme_file_is_seen_at_once() {
        let folder = TestFolder::new();
        fs::create_dir_all(folder.path("")).unwrap();
        let path = "missing/deep/gtk-3.0/settings.ini";
        let deep = folder.path("missing/deep");
        let files = theme_files(&folder, "sway", &[("XDG_CONFIG_HOME", &deep), ("XDG_CONFIG_DIRS", "/nonexistent")]).unwrap();
        let (state, _watch) = watch_state(files);
        assert_ne!(state.lock().unwrap().current().color_scheme, 1);

        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        assert!(wait_for_dark(&state, true), "file created in a folder that was missing");

        let file = PathBuf::from(folder.path(path));
        let replacement = PathBuf::from(folder.path("missing/deep/gtk-3.0/settings.ini.new"));
        fs::write(&replacement, "[Settings]\ngtk-theme-name=Adwaita\n").unwrap();
        fs::rename(&replacement, &file).unwrap();
        assert!(wait_for_dark(&state, false), "file replaced by a rename");
    }

    #[test]
    fn the_target_of_a_linked_theme_file_is_watched() {
        let folder = TestFolder::new();
        folder.write("elsewhere/dark.ini", "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        let file = PathBuf::from(folder.path(".config/gtk-3.0/settings.ini"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        symlink(folder.path("elsewhere/dark.ini"), &file).unwrap();
        let files = theme_files(&folder, "sway", &[]).unwrap();
        let (state, _watch) = watch_state(files);
        assert!(wait_for_dark(&state, true));

        folder.write("elsewhere/dark.ini", "[Settings]\ngtk-theme-name=Adwaita\n");
        assert!(wait_for_dark(&state, false), "target of the link changed");
    }

    #[test]
    fn a_theme_folder_removed_and_made_again_is_still_watched() {
        let folder = TestFolder::new();
        let path = ".config/gtk-3.0/settings.ini";
        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        let files = theme_files(&folder, "sway", &[]).unwrap();
        let (state, _watch) = watch_state(files);
        assert!(wait_for_dark(&state, true));

        let dir = PathBuf::from(folder.path(".config/gtk-3.0"));
        fs::remove_dir_all(&dir).unwrap();
        assert!(wait_for_dark(&state, false), "folder removed");

        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        assert!(wait_for_dark(&state, true), "folder made again");

        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita\n");
        assert!(wait_for_dark(&state, false), "file in the new folder changed");

        let moved = PathBuf::from(folder.path(".config/gtk-3.0.old"));
        fs::rename(&dir, &moved).unwrap();
        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita-dark\n");
        assert!(wait_for_dark(&state, true), "folder renamed and made again");

        folder.write(path, "[Settings]\ngtk-theme-name=Adwaita\n");
        assert!(wait_for_dark(&state, false), "file in the folder after the rename changed");
    }
}
