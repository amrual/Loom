#![forbid(unsafe_code)]

use crate::{find, keep};
use loom_audio_payload::{Error, Limits, decode_file};
use loom_wire_bytes::json::Scanner;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

const MOST_FILES: usize = 256;
const MANIFEST_LIMIT: usize = 1 << 20;
const FILE_LIMIT: usize = 32 << 20;
const DEFAULT_MOST_BYTES: usize = 128 << 20;
const LATE_SECONDS: f64 = 0.35;
const ADVICE: &str = ", --sounds can name its file";
const SCOPE_PREFIX: &str = "loom-sound-files:";
const EXTENSIONS: [&str; 11] = [
    "wav", "caf", "m4a", "aac", "flac", "mp3", "ogg", "oga", "aiff", "aif", "aifc",
];

static UNKNOWN: LazyLock<Arc<Mutex<HashSet<String>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(HashSet::new())));

type Warn = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
struct Reporter {
    unknown: Arc<Mutex<HashSet<String>>>,
    warn: Warn,
}

impl Reporter {
    fn standard() -> Self {
        Self {
            unknown: Arc::clone(&UNKNOWN),
            warn: Arc::new(|message| {
                let _ = writeln!(io::stderr(), "LoomDesktop: {message}");
            }),
        }
    }

    fn warn(&self, message: String) {
        (self.warn)(message);
    }

    fn report_unknown(&self, name: &str, advice: &str) {
        let mut seen = self.unknown.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() < MOST_FILES && seen.insert(name.to_owned()) {
            drop(seen);
            self.warn(format!("no sound \"{name}\"{advice}"));
        }
    }
}

enum WaiterTarget {
    Ticket(u64),
    #[cfg(test)]
    Channel(std::sync::mpsc::Sender<Option<Arc<[u8]>>>),
}

struct Waiter {
    name: String,
    asked: Instant,
    target: WaiterTarget,
}

impl Waiter {
    fn ticket(name: &str, ticket: u64) -> Self {
        Self {
            name: name.to_owned(),
            asked: Instant::now(),
            target: WaiterTarget::Ticket(ticket),
        }
    }

    fn finish(self, payload: Option<&Arc<[u8]>>) {
        match self.target {
            WaiterTarget::Ticket(ticket) => {
                let _ = crate::sounds::deliver(ticket, payload.map_or(&[], |data| data));
            }
            #[cfg(test)]
            WaiterTarget::Channel(sender) => {
                let _ = sender.send(payload.cloned());
            }
        }
    }
}

struct State {
    is_started: bool,
    left: Vec<(PathBuf, Vec<String>)>,
    waiting: HashSet<String>,
    payloads: HashMap<String, Arc<[u8]>>,
    requests: HashMap<String, Vec<Waiter>>,
}

struct SoundFiles {
    paths: HashMap<String, PathBuf>,
    canonical_folder: Option<PathBuf>,
    most_bytes: usize,
    advice: String,
    reporter: Reporter,
    stopped: AtomicBool,
    state: Mutex<State>,
}

struct KeptSoundFiles(Arc<SoundFiles>);

impl Drop for KeptSoundFiles {
    fn drop(&mut self) {
        self.0.stop();
    }
}

pub fn open_sounds(path: &Path, is_found: bool, starts: bool) -> Result<u64, String> {
    let files = SoundFiles::new(path, is_found, DEFAULT_MOST_BYTES, ADVICE, Reporter::standard());
    let files = Arc::new(files.map_err(|reason| if is_found { format!("no own sounds: {reason}") } else { reason })?);
    if starts {
        files.prepare();
    }
    Ok(keep(|_| 0, || Some(KeptSoundFiles(files))).id)
}

pub(crate) fn scope(files: u64) -> String {
    format!("{SCOPE_PREFIX}{files}")
}

pub(crate) fn report_unknown(name: &str) {
    Reporter::standard().report_unknown(name, ADVICE);
}

pub(crate) fn request(scope: &str, name: &str, ticket: u64) -> bool {
    let Some(id) = scope
        .strip_prefix(SCOPE_PREFIX)
        .and_then(|value| value.parse::<u64>().ok())
    else {
        return false;
    };
    let Some(kept) = find::<KeptSoundFiles>(id) else {
        return false;
    };
    kept.0.load(name, Waiter::ticket(name, ticket));
    true
}

impl SoundFiles {
    fn new(
        source: &Path,
        is_found: bool,
        most_bytes: usize,
        advice: &str,
        reporter: Reporter,
    ) -> Result<Self, String> {
        let source_text = source.to_string_lossy();
        if source_text.is_empty() || source_text.contains('\0') {
            return Err(format!(
                "--sounds expected a file of at most {} MiB at {}",
                MANIFEST_LIMIT >> 20,
                source.display()
            ));
        }
        let is_folder = fs::metadata(source).is_ok_and(|meta| meta.is_dir());
        let (paths, canonical_folder) = if is_folder {
            (folder(source)?, None)
        } else {
            manifest(source, is_found)?
        };
        let mut grouped: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
        for (name, path) in &paths {
            grouped.entry(path.clone()).or_default().push(name.clone());
        }
        if grouped.len() > MOST_FILES {
            return Err(format!("--sounds accepts at most {MOST_FILES} files"));
        }
        for name in paths.keys() {
            if !is_valid_name(name) {
                return Err(format!(
                    "--sounds cannot use the name {name}: it needs 1 to 200 bytes, no slash, no dot at the start and no builtin:"
                ));
            }
        }
        let left = grouped
            .into_iter()
            .map(|(path, mut names)| {
                names.sort();
                (path, names)
            })
            .collect();
        let waiting = paths.keys().cloned().collect();
        Ok(Self {
            paths,
            canonical_folder,
            most_bytes,
            advice: advice.to_owned(),
            reporter,
            stopped: AtomicBool::new(false),
            state: Mutex::new(State {
                is_started: false,
                left,
                waiting,
                payloads: HashMap::new(),
                requests: HashMap::new(),
            }),
        })
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    fn prepare(self: &Arc<Self>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.is_started {
            return;
        }
        state.is_started = true;
        drop(state);
        let worker = Arc::clone(self);
        let started = thread::Builder::new()
            .name("loom-sound-files".into())
            .spawn(move || worker.decode());
        if started.is_err() {
            self.decode();
        }
    }

    fn next(&self) -> Option<(PathBuf, Vec<String>)> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.left.is_empty() || (self.stopped.load(Ordering::Relaxed) && state.requests.is_empty()) {
            return None;
        }
        let index = state
            .left
            .iter()
            .position(|(_, names)| names.iter().any(|name| state.requests.contains_key(name)))
            .unwrap_or(0);
        Some(state.left.remove(index))
    }

    fn decode(&self) {
        let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
        for path in self.paths.values() {
            sizes
                .entry(path.clone())
                .or_insert_with(|| fs::metadata(path).map(|meta| meta.len()).unwrap_or(0));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state
                .left
                .sort_by(|(a, _), (b, _)| (sizes.get(a).copied().unwrap_or(0), a).cmp(&(sizes.get(b).copied().unwrap_or(0), b)));
        }
        let mut room = self.most_bytes;
        while let Some((path, names)) = self.next() {
            let payload = match self.read_and_decode(&path, &names, room) {
                Ok(decoded) => {
                    room = room.saturating_sub(decoded.len());
                    Some(Arc::from(decoded))
                }
                Err(reason) => {
                    self.reporter
                        .warn(format!("no sound for \"{}\": {reason}", names.join("\", \"")));
                    None
                }
            };
            let asked = {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let mut asked = Vec::new();
                for name in &names {
                    if let Some(data) = &payload {
                        state.payloads.insert(name.clone(), Arc::clone(data));
                    }
                    state.waiting.remove(name);
                    if let Some(waiters) = state.requests.remove(name) {
                        asked.extend(waiters);
                    }
                }
                asked
            };
            for waiter in asked {
                self.finish_waiter(waiter, payload.as_ref());
            }
        }
        let leftover = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.waiting.clear();
            let drained: Vec<Waiter> = state.requests.drain().flat_map(|(_, waiters)| waiters).collect();
            drained
        };
        for waiter in leftover {
            waiter.finish(None);
        }
    }

    fn read_and_decode(&self, path: &Path, names: &[String], room: usize) -> Result<Vec<u8>, String> {
        if let Some(root) = &self.canonical_folder {
            match fs::canonicalize(path) {
                Ok(resolved) if is_inside(root, &resolved) => {}
                Ok(_) => {
                    return Err(format!(
                        "the file of \"{}\" is outside of {}, only --sounds accepts that",
                        names.join("\", \""),
                        root.display()
                    ));
                }
                Err(_) if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) => {
                    return Err(format!(
                        "the file of \"{}\" is outside of {}, only --sounds accepts that",
                        names.join("\", \""),
                        root.display()
                    ));
                }
                Err(_) => {}
            }
        }
        let raw = read_file(path, FILE_LIMIT)?;
        decode_bytes(&raw, room).map_err(|error| self.reason(error, path))
    }

    fn reason(&self, error: Error, path: &Path) -> String {
        match error {
            Error::LimitExceeded => format!(
                "{} is longer than ten minutes, or it does not fit into {} MiB of decoded sound with the others",
                path.display(),
                self.most_bytes >> 20
            ),
            Error::BadFormat => format!(
                "cannot read {} (badFormat), a sound has 8 to 48 kHz and one or two channels",
                path.display()
            ),
            other => format!("cannot read {} ({})", path.display(), error_name(other)),
        }
    }

    fn finish_waiter(&self, waiter: Waiter, payload: Option<&Arc<[u8]>>) {
        let late = waiter.asked.elapsed().as_secs_f64();
        if payload.is_some() && late >= LATE_SECONDS {
            self.reporter.warn(format!(
                "\"{}\" was ready {late:.1} s after it was asked for: a loop or music starts now, a sound that plays once is dropped",
                waiter.name
            ));
        }
        waiter.finish(payload);
    }

    #[cfg(test)]
    fn payload_data(self: &Arc<Self>, name: &str) -> Option<Arc<[u8]>> {
        if !self.paths.contains_key(name) {
            self.reporter.report_unknown(name, &self.advice);
            return None;
        }
        self.prepare();
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .payloads
            .get(name)
            .cloned()
    }

    fn load(self: &Arc<Self>, name: &str, waiter: Waiter) {
        if !self.paths.contains_key(name) {
            self.reporter.report_unknown(name, &self.advice);
            waiter.finish(None);
            return;
        }
        self.prepare();
        let immediate = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.waiting.contains(name) {
                state
                    .requests
                    .entry(name.to_owned())
                    .or_default()
                    .push(waiter);
                return;
            }
            state.payloads.get(name).cloned()
        };
        waiter.finish(immediate.as_ref());
    }
}

fn is_valid_name(name: &str) -> bool {
    (1..=200).contains(&name.len())
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && !name.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
        && !name.starts_with("builtin:")
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path))
            .map_err(|error| format!("cannot read {} ({error})", path.display()))
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn resolve_symlinks(path: &Path) -> Option<PathBuf> {
    if let Ok(resolved) = fs::canonicalize(path) {
        return Some(resolved);
    }
    let mut suffix = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if fs::symlink_metadata(&current).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return None;
        }
        let name = current.file_name()?.to_os_string();
        suffix.push(name);
        if !current.pop() {
            return None;
        }
        if let Ok(mut resolved) = fs::canonicalize(&current) {
            for part in suffix.into_iter().rev() {
                resolved.push(part);
            }
            return Some(resolved);
        }
    }
}

fn is_inside(folder: &Path, file: &Path) -> bool {
    file != folder && file.starts_with(folder)
}

fn parse_manifest_json(bytes: &[u8]) -> Option<HashMap<String, String>> {
    let utf16 = match bytes {
        [0xff, 0xfe, rest @ ..] => Some((rest, true)),
        [0xfe, 0xff, rest @ ..] => Some((rest, false)),
        [_, 0, ..] => Some((bytes, true)),
        [0, _, ..] => Some((bytes, false)),
        _ => None,
    };
    let decoded;
    let bytes = if let Some((data, little_endian)) = utf16 {
        let (pairs, rest) = data.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let unit = if little_endian { u16::from_le_bytes } else { u16::from_be_bytes };
        decoded = char::decode_utf16(pairs.iter().copied().map(unit)).collect::<Result<String, _>>().ok()?;
        decoded.as_bytes()
    } else {
        bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
    };
    let mut scanner = Scanner::new(bytes, false);
    scanner.skip_whitespace();
    if !scanner.take(b'{') {
        return None;
    }
    scanner.skip_whitespace();
    let mut map = HashMap::new();
    if !scanner.take(b'}') {
        loop {
            scanner.skip_whitespace();
            let key = scanner.read_string(false)?;
            if !scanner.take_member_separator() {
                return None;
            }
            let value = scanner.read_string(false)?;
            map.insert(key.into_owned(), value.into_owned());
            if scanner.take_container_end(b'}', false)? {
                break;
            }
        }
    }
    scanner.skip_whitespace();
    scanner.is_at_end().then_some(map)
}

fn manifest(file: &Path, is_found: bool) -> Result<(HashMap<String, PathBuf>, Option<PathBuf>), String> {
    let abs_file = absolute(file)?;
    let raw_folder = abs_file.parent().unwrap_or_else(|| Path::new("/"));
    let norm_folder = normalize_path(raw_folder);
    let data = read_file(&abs_file, MANIFEST_LIMIT)?;
    let entries = parse_manifest_json(&data)
        .ok_or_else(|| format!("{} does not map names to files", file.display()))?;
    let canonical_folder = if is_found {
        Some(
            resolve_symlinks(&norm_folder)
                .ok_or_else(|| format!("{} does not map names to files", file.display()))?,
        )
    } else {
        None
    };
    let mut files = HashMap::with_capacity(entries.len());
    for (name, raw) in entries {
        if raw.is_empty() || raw.contains('\0') {
            return Err(if is_found {
                format!(
                    "the file of \"{name}\" is outside of {}, only --sounds accepts that",
                    raw_folder.display()
                )
            } else {
                format!("--sounds expected a file of at most {} MiB at {raw}", FILE_LIMIT >> 20)
            });
        }
        let joined = if Path::new(&raw).is_absolute() {
            PathBuf::from(&raw)
        } else {
            raw_folder.join(&raw)
        };
        let norm_path = normalize_path(&joined);
        if let Some(root) = &canonical_folder {
            let resolved = resolve_symlinks(&norm_path);
            if !is_inside(&norm_folder, &norm_path)
                || !resolved.as_deref().is_some_and(|resolved| is_inside(root, resolved))
            {
                return Err(format!(
                    "the file of \"{name}\" is outside of {}, only --sounds accepts that",
                    raw_folder.display()
                ));
            }
        }
        files.insert(name, norm_path);
    }
    Ok((files, canonical_folder))
}

fn folder(dir: &Path) -> Result<HashMap<String, PathBuf>, String> {
    let abs_dir = normalize_path(&absolute(dir)?);
    let entries = fs::read_dir(&abs_dir)
        .map_err(|error| format!("cannot read {} ({error})", dir.display()))?;
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read {} ({error})", dir.display()))?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_sound = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()));
        if is_sound {
            files.push((name.to_owned(), normalize_path(&path)));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut names: HashMap<String, PathBuf> = HashMap::new();
    for (name, path) in &files {
        names.entry(name.clone()).or_insert_with(|| path.clone());
    }
    let mut by_stem: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for (name, path) in &files {
        if let Some(stem) = Path::new(name).file_stem().and_then(|stem| stem.to_str()) {
            by_stem.entry(stem.to_owned()).or_default().push(path.clone());
        }
    }
    for (stem, group) in by_stem {
        if group.len() == 1 && !names.contains_key(&stem) {
            names.insert(stem, group[0].clone());
        }
    }
    Ok(names)
}

fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let failure = || {
        format!(
            "--sounds expected a file of at most {} MiB at {}",
            limit >> 20,
            path.display()
        )
    };
    let file = File::open(path).map_err(|_| failure())?;
    let meta = file.metadata().map_err(|_| failure())?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(failure());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {} ({error})", path.display()))?;
    if bytes.len() > limit {
        return Err(failure());
    }
    Ok(bytes)
}

fn decode_bytes(input: &[u8], room: usize) -> Result<Vec<u8>, Error> {
    let room = i64::try_from(room).unwrap_or(i64::MAX);
    let limits = Limits {
        max_payload_bytes: Limits::STANDARD.max_payload_bytes.min(room),
        ..Limits::STANDARD
    };
    decode_file(input, limits).and_then(|payload| payload.encode())
}

fn error_name(error: Error) -> &'static str {
    match error {
        Error::Truncated => "truncated",
        Error::BadMagic => "badMagic",
        Error::UnsupportedVersion => "unsupportedVersion",
        Error::BadFormat => "badFormat",
        Error::LimitExceeded => "limitExceeded",
        Error::BadSamples => "badSamples",
        Error::TrailingBytes => "trailingBytes",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::tests as speaker_tests;
    use crate::{DONE, REFUSED, free};
    use loom_audio_mixer::Sound;
    use std::{
        sync::{
            atomic::{AtomicU32, Ordering},
            mpsc,
        },
        time::Duration,
    };

    struct TestFolder(PathBuf);

    impl TestFolder {
        fn new() -> Self {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "loom-sound-files-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
            let file = self.0.join(relative);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&file, bytes).unwrap();
            file
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct TestLog {
        messages: Arc<Mutex<Vec<String>>>,
        unknown: Arc<Mutex<HashSet<String>>>,
        unusable: Mutex<HashSet<String>>,
    }

    impl TestLog {
        fn new() -> Self {
            Self {
                messages: Arc::new(Mutex::new(Vec::new())),
                unknown: Arc::new(Mutex::new(HashSet::new())),
                unusable: Mutex::new(HashSet::new()),
            }
        }

        fn reporter(&self) -> Reporter {
            let messages = Arc::clone(&self.messages);
            Reporter {
                unknown: Arc::clone(&self.unknown),
                warn: Arc::new(move |text| {
                    messages.lock().unwrap().push(text);
                }),
            }
        }

        fn said(&self) -> Vec<String> {
            self.messages.lock().unwrap().clone()
        }

        fn open(&self, source: &Path, most_bytes: usize) -> Result<Arc<SoundFiles>, String> {
            SoundFiles::new(source, false, most_bytes, "", self.reporter()).map(Arc::new)
        }

        fn found(&self, file: &Path) -> Option<Arc<SoundFiles>> {
            match SoundFiles::new(file, true, DEFAULT_MOST_BYTES, "", self.reporter()) {
                Ok(files) => Some(Arc::new(files)),
                Err(reason) => {
                    if self.unusable.lock().unwrap().insert(file.to_string_lossy().into_owned()) {
                        self.reporter().warn(format!("no own sounds: {reason}"));
                    }
                    None
                }
            }
        }
    }

    fn wave(level: i16, seconds: f64) -> Vec<u8> {
        let count = (seconds * 8000.0) as usize;
        let data_bytes = (count * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(data_bytes + 36).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8000u32.to_le_bytes());
        out.extend_from_slice(&16000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for _ in 0..count {
            out.extend_from_slice(&level.to_le_bytes());
        }
        out
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Devkit/media/fixtures")
            .join(name);
        fs::read(&path).unwrap_or_else(|error| panic!("fixture {}: {error}", path.display()))
    }

    fn payload(files: &Arc<SoundFiles>, name: &str) -> Option<Arc<[u8]>> {
        let (send, receive) = mpsc::channel();
        files.load(
            name,
            Waiter {
                name: name.to_owned(),
                asked: Instant::now(),
                target: WaiterTarget::Channel(send),
            },
        );
        receive.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample.abs()).fold(0.0f32, f32::max)
    }

    fn json_escape(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                _ => out.push(ch),
            }
        }
        out
    }

    fn base64_decode(text: &str) -> Vec<u8> {
        let value = |byte: u8| -> Option<u32> {
            match byte {
                b'A'..=b'Z' => Some((byte - b'A') as u32),
                b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
                b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut index = 0;
        while index + 3 < bytes.len() {
            let a = value(bytes[index]).unwrap();
            let b = value(bytes[index + 1]).unwrap();
            let c = value(bytes[index + 2]);
            let d = value(bytes[index + 3]);
            out.push(((a << 2) | (b >> 4)) as u8);
            if let Some(c) = c {
                out.push((((b & 0xf) << 4) | (c >> 2)) as u8);
                if let Some(d) = d {
                    out.push((((c & 0x3) << 6) | d) as u8);
                }
            }
            index += 4;
        }
        out
    }

    #[test]
    fn a_file_becomes_a_payload_that_fits_or_the_name_of_its_error() {
        let mut sample =
            b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0"
                .to_vec();
        sample.extend(b"data\x08\0\0\0\0\0\0\x40\0\xc0\0\x80");
        let mut expected = b"TGA1\x01\0\x01\0\x40\x1f\0\0\x04\0\0\0".to_vec();
        expected.extend([0., 0.5, -0.5, -1f32].iter().flat_map(|v| v.to_le_bytes()));
        assert_eq!(decode_bytes(&sample, 32).unwrap(), expected);
        assert_eq!(decode_bytes(&sample, usize::MAX).unwrap(), expected);
        assert_eq!(decode_bytes(&sample, 31).unwrap_err(), Error::LimitExceeded);
        assert_eq!(decode_bytes(&sample[..40], 32).unwrap_err(), Error::Truncated);
        sample[24..28].copy_from_slice(&96000u32.to_le_bytes());
        assert_eq!(decode_bytes(&sample, 32).unwrap_err(), Error::BadFormat);
    }

    #[test]
    fn a_document_plays_its_own_sounds_from_the_manifest_beside_it() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        folder.write("sounds/a.wav", &wave(8192, 0.2));
        folder.write("sounds/b.m4a", &fixture("tone.m4a"));
        folder.write("sounds/c.caf", &fixture("tone.caf"));
        let map = folder.write(
            "sounds/sounds.json",
            br#"{"ding":"a.wav","song":"./b.m4a","bell":"c.caf"}"#,
        );
        let files = log.found(&map).expect("found manifest");
        for name in ["ding", "song", "bell"] {
            let decoded = payload(&files, name).unwrap_or_else(|| panic!("missing {name}"));
            assert!(decoded.starts_with(b"TGA1"), "{name}");
        }
        let speaker = speaker_tests::offline();
        let room = speaker.open();
        let kept = keep(|_| 0, || Some(KeptSoundFiles(Arc::clone(&files))));
        let scope = format!("{SCOPE_PREFIX}{}", kept.id);
        for name in ["ding", "song", "bell"] {
            assert_eq!(loudest(&speaker_tests::listen(&speaker, 0.05)), 0.0);
            speaker.with(room, |session| {
                session.expect(Sound {
                    name: name.into(),
                    key: name.into(),
                    loops: false,
                    ..Default::default()
                });
            });
            let ticket = speaker
                .request(room, Some(&scope), name, Limits::STANDARD)
                .unwrap();
            assert!(request(&scope, name, ticket));
            speaker_tests::settle(&speaker);
            assert!(loudest(&speaker_tests::listen(&speaker, 0.25)) > 0.2, "{name}");
            speaker_tests::listen(&speaker, 0.6);
        }
        assert!(free(kept.id));
        speaker.close(room);
        assert!(log.said().is_empty(), "{:?}", log.said());
    }

    #[test]
    fn a_missing_and_a_damaged_file_are_named_and_the_rest_plays() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let good = wave(8192, 0.2);
        folder.write("good.wav", &good);
        folder.write("cut.wav", &good[..60]);
        let map = folder.write(
            "map.json",
            br#"{"good":"good.wav","cut":"cut.wav","gone":"gone.wav"}"#,
        );
        let files = log.open(&map, DEFAULT_MOST_BYTES).unwrap();
        for name in ["cut", "gone"] {
            assert!(payload(&files, name).is_none(), "{name}");
        }
        assert!(payload(&files, "good").is_some());
        let speaker = speaker_tests::offline();
        let room = speaker.open();
        let kept = keep(|_| 0, || Some(KeptSoundFiles(Arc::clone(&files))));
        let scope = format!("{SCOPE_PREFIX}{}", kept.id);
        for name in ["cut", "gone"] {
            speaker.with(room, |session| {
                session.expect(Sound {
                    name: name.into(),
                    key: name.into(),
                    loops: false,
                    ..Default::default()
                });
            });
            if let Some(ticket) = speaker.request(room, Some(&scope), name, Limits::STANDARD) {
                assert!(request(&scope, name, ticket));
            }
        }
        speaker_tests::settle(&speaker);
        assert_eq!(loudest(&speaker_tests::listen(&speaker, 0.2)), 0.0);
        speaker.with(room, |session| {
            session.expect(Sound {
                name: "good".into(),
                key: "good".into(),
                loops: false,
                ..Default::default()
            });
        });
        let ticket = speaker
            .request(room, Some(&scope), "good", Limits::STANDARD)
            .unwrap();
        assert!(request(&scope, "good", ticket));
        speaker_tests::settle(&speaker);
        assert!(loudest(&speaker_tests::listen(&speaker, 0.25)) > 0.2);
        assert!(free(kept.id));
        speaker.close(room);
        let said = log.said();
        assert_eq!(said.len(), 2, "{said:?}");
        for name in ["cut", "gone"] {
            let prefix = format!("no sound for \"{name}\": ");
            let suffix = format!("{name}.wav");
            assert_eq!(
                said.iter()
                    .filter(|line| line.starts_with(&prefix) && line.contains(&suffix))
                    .count(),
                1,
                "{name}: {said:?}"
            );
        }
    }

    #[test]
    fn an_unknown_name_is_reported_once() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let map = folder.write("map.json", b"{}");
        let files = log.open(&map, DEFAULT_MOST_BYTES).unwrap();
        let name = format!("unknown-{}", std::process::id());
        for _ in 0..3 {
            assert!(payload(&files, &name).is_none());
        }
        assert_eq!(log.said(), vec![format!("no sound \"{name}\"")]);
        let speaker = speaker_tests::offline();
        let room = speaker.open();
        speaker.with(room, |session| {
            session.expect(Sound {
                name: "builtin:blip".into(),
                key: "builtin:blip".into(),
                loops: false,
                ..Default::default()
            });
        });
        speaker.make_builtin(room, "builtin:blip");
        assert!(loudest(&speaker_tests::listen(&speaker, 0.25)) > 0.1);
        speaker.close(room);
    }

    #[test]
    fn another_file_of_the_same_name_does_not_stop_the_screen() {
        let folder = TestFolder::new();
        for text in [
            r#"{"sprites":[{"file":"a.wav","start":0}]}"#,
            r#"["a.wav"]"#,
            "not JSON",
            "",
            r#"{"builtin:coin":"a.wav"}"#,
        ] {
            let log = TestLog::new();
            let map = folder.write("assets/sounds/sounds.json", text.as_bytes());
            assert!(log.found(&map).is_none(), "{text}");
            assert!(log.said().len() <= 1, "{text}: {:?}", log.said());
            assert!(log.open(&map, DEFAULT_MOST_BYTES).is_err(), "{text}");
        }
    }

    #[test]
    fn an_unusable_file_that_was_found_is_reported_once() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let map = folder.write("sounds/sounds.json", b"[]");
        assert!(log.found(&map).is_none());
        assert!(log.found(&map).is_none());
        let said = log.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("no own sounds: ") && said[0].contains("sounds.json"),
            "{}",
            said[0]
        );
    }

    #[test]
    fn a_manifest_with_a_byte_order_mark_names_its_files() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        folder.write("sounds/a.wav", &wave(8192, 0.2));
        let map = folder.write("sounds/sounds.json", b"\xef\xbb\xbf{\"ding\":\"a.wav\"}");
        assert!(payload(&log.open(&map, DEFAULT_MOST_BYTES).unwrap(), "ding").is_some());
        assert!(payload(&log.found(&map).unwrap(), "ding").is_some());
        assert_eq!(log.said(), [""; 0]);
    }

    #[test]
    fn a_utf16_manifest_names_its_files() {
        let folder = TestFolder::new();
        let file = folder.write("sounds/a.wav", &wave(8192, 0.2));
        for encode in [u16::to_le_bytes, u16::to_be_bytes] {
            for mark in ["\u{feff}", ""] {
                let text = format!("{mark} {{\"🔔\":\"a.wav\"}}");
                let mut bytes: Vec<_> = text.encode_utf16().flat_map(encode).collect();
                let map = folder.write("sounds/sounds.json", &bytes);
                for found in [false, true] {
                    let (files, _) = manifest(&map, found).unwrap();
                    assert_eq!(files["🔔"], file);
                }
                bytes.pop();
                assert!(parse_manifest_json(&bytes).is_none());
            }
        }
    }

    #[test]
    fn a_folder_names_its_files_with_and_without_the_extension() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        for name in ["jump.wav", "hit.wav", ".hidden.wav", "notes.txt"] {
            folder.write(name, &wave(8192, 0.2));
        }
        folder.write("hit.caf", &fixture("tone.caf"));
        let aiff = base64_decode("Rk9STQAAAGBBSUZDRlZFUgAAAASigFFAQ09NTQAAABgAAgAAAAgAEEANrEQAAAAAAAB0d29zAABTU05EAAAAKAAAAAAAAAAA2PDY8Pff6UEWzvmS550J4waMGjQle9xl9krsthU5/Qc=");
        for name in ["old.aiff", "older.aif", "small.aifc"] {
            folder.write(name, &aiff);
        }
        for name in ["bell.ogg", "ring.oga"] {
            folder.write(name, &fixture("tone.ogg"));
        }
        let files = log.open(&folder.0, DEFAULT_MOST_BYTES).unwrap();
        for name in [
            "jump",
            "jump.wav",
            "hit.wav",
            "hit.caf",
            "old",
            "older",
            "small.aifc",
            "bell",
            "ring",
        ] {
            assert!(payload(&files, name).is_some(), "{name}");
            assert!(files.payload_data(name).is_some(), "{name}");
        }
        for name in ["hit", ".hidden", "notes", "notes.txt"] {
            assert!(payload(&files, name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_loop_starts_when_its_file_is_decoded_and_nothing_waits_for_it() {
        struct Release(Option<std::sync::mpsc::Sender<()>>);
        impl Release {
            fn release(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send(());
                }
            }
        }
        impl Drop for Release {
            fn drop(&mut self) {
                self.release();
            }
        }
        let folder = TestFolder::new();
        folder.write("empty.wav", b"");
        folder.write("tone.m4a", &fixture("tone.m4a"));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let mut release = Release(Some(release_tx));
        let held_tx = Mutex::new(Some(held_tx));
        let release_rx = Mutex::new(release_rx);
        let reporter = Reporter {
            unknown: Arc::new(Mutex::new(HashSet::new())),
            warn: Arc::new(move |_| {
                if let Some(tx) = held_tx.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    let _ = tx.send(());
                    let _ = release_rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
                }
            }),
        };
        let files = Arc::new(
            SoundFiles::new(&folder.0, false, DEFAULT_MOST_BYTES, "", reporter).unwrap(),
        );
        files.prepare();
        held_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(files.payload_data("tone").is_none());
        let speaker = speaker_tests::offline();
        let room = speaker.open();
        let kept = keep(|_| 0, || Some(KeptSoundFiles(Arc::clone(&files))));
        let scope = format!("{SCOPE_PREFIX}{}", kept.id);
        speaker.with(room, |session| {
            session.expect(Sound {
                name: "tone".into(),
                key: "tone".into(),
                loops: true,
                ..Default::default()
            });
        });
        let ticket = speaker
            .request(room, Some(&scope), "tone", Limits::STANDARD)
            .unwrap();
        assert!(request(&scope, "tone", ticket));
        assert_eq!(loudest(&speaker_tests::listen(&speaker, 0.1)), 0.0);
        release.release();
        assert!(payload(&files, "tone").is_some());
        speaker_tests::settle(&speaker);
        assert!(loudest(&speaker_tests::listen(&speaker, 0.3)) > 0.2);
        assert!(free(kept.id));
        speaker.close(room);
    }

    #[test]
    fn a_file_that_was_found_names_only_files_of_its_folder() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let outside = folder.write("a.wav", &wave(8192, 0.2));
        folder.write("sounds/more/b.wav", &wave(8192, 0.2));
        let mut paths = vec![
            "../a.wav".to_owned(),
            outside.to_string_lossy().into_owned(),
            "more/../../a.wav".to_owned(),
        ];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, folder.path("sounds/link.wav")).unwrap();
            paths.push("link.wav".to_owned());
            std::os::unix::fs::symlink(
                folder.path("missing-outside.wav"),
                folder.path("sounds/dangling.wav"),
            )
            .unwrap();
        }
        let map = folder.path("sounds/sounds.json");
        for path in &paths {
            let json = format!("{{\"ding\":\"{}\"}}", json_escape(path));
            folder.write("sounds/sounds.json", json.as_bytes());
            assert!(log.found(&map).is_none(), "{path}");
            let explicit = log.open(&map, DEFAULT_MOST_BYTES).unwrap();
            assert!(payload(&explicit, "ding").is_some(), "{path}");
        }
        #[cfg(unix)]
        {
            folder.write("sounds/sounds.json", br#"{"ding":"dangling.wav"}"#);
            assert!(log.found(&map).is_none(), "dangling.wav");
        }
        assert_eq!(log.said().len(), 1, "{:?}", log.said());
        folder.write("sounds/sounds.json", br#"{"ding":"more/../more/b.wav"}"#);
        let allowed = log.found(&map).expect("normalized inside folder");
        assert!(payload(&allowed, "ding").is_some());
    }

    #[test]
    fn another_rate_says_what_is_allowed() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let mut fast = wave(8192, 0.2);
        fast[24..28].copy_from_slice(&[0, 0x77, 1, 0]);
        fast[28..32].copy_from_slice(&[0, 0xEE, 2, 0]);
        folder.write("fast.wav", &fast);
        let files = log.open(&folder.0, DEFAULT_MOST_BYTES).unwrap();
        assert!(payload(&files, "fast").is_none());
        let said = log.said();
        assert!(said.len() == 1 && said[0].contains("8 to 48 kHz"), "{said:?}");
    }

    #[test]
    fn names_that_could_never_play_are_refused() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        let long = "a".repeat(201);
        for name in [
            "builtin:coin",
            "",
            ".ding",
            "a/b",
            "a\\b",
            "a\u{0000}b",
            "a\u{0007}b",
            long.as_str(),
        ] {
            let escaped = name
                .replace('\\', "\\\\")
                .replace('\0', "\\u0000")
                .replace('\u{0007}', "\\u0007");
            let map = folder.write("map.json", format!("{{\"{escaped}\":\"a.wav\"}}").as_bytes());
            assert!(log.open(&map, DEFAULT_MOST_BYTES).is_err(), "{name:?}");
        }
        let entries: Vec<String> = (0..=MOST_FILES)
            .map(|i| format!("\"s{i}\":\"a{i}.wav\""))
            .collect();
        let too_many = folder.write("map.json", format!("{{{}}}", entries.join(",")).as_bytes());
        assert!(log.open(&too_many, DEFAULT_MOST_BYTES).is_err());
        assert!(log.open(&folder.path("absent.json"), DEFAULT_MOST_BYTES).is_err());
    }

    #[test]
    fn decoded_sound_is_limited_in_all() {
        let folder = TestFolder::new();
        let log = TestLog::new();
        for (name, seconds) in [("short", 1.0), ("long", 14.0), ("longer", 20.0)] {
            folder.write(&format!("{name}.wav"), &wave(8192, seconds));
        }
        let files = log.open(&folder.0, 1 << 20).unwrap();
        assert!(payload(&files, "short").is_some());
        assert!(payload(&files, "long").is_some());
        assert!(payload(&files, "longer").is_none());
        let said = log.said();
        assert_eq!(
            said.iter()
                .filter(|line| line.contains("\"longer\", \"longer.wav\"") && line.contains("1 MiB"))
                .count(),
            1,
            "{said:?}"
        );
    }

    #[test]
    fn a_tap_plays_a_sound_file_of_the_page() {
        use crate::{FunctionKind, Input, Opening, Trust, View, commands::control, input_page, open_page};
        let folder = TestFolder::new();
        folder.write("a.wav", &wave(8192, 0.2));
        let sounds = open_sounds(&folder.write("sounds.json", br#"{"ding":"a.wav"}"#), false, false).unwrap();
        let speaker = speaker_tests::offline();
        let source = "import audio\nRect().frame(width: 100, height: 100).onTap { audio.play(\"ding\") }";
        let libraries = loom_compiler::libraries::Libraries::standard();
        let options = loom_compiler::Options { trust: loom_compiler::Trust::App, prelude: None, libraries: &libraries, resolver: None, source_id: None, lints: false, pixels: false };
        let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let view = View {
            size: [100.; 2], scale: 1., now: 0., is_dark: false, is_right_to_left: false, is_fixture: false, is_capturing: false,
            is_active: true, is_key: true, reduces_transparency: true, reduces_motion: false, blurs: false, is_spoken: false, forbids_selection: false,
        };
        let action = |name| crate::NamedBinding { name, kind: FunctionKind::Action, access: Trust::Untrusted, min_arguments: 1, max_arguments: 4, replies: &[] };
        struct Silent;
        impl loom_runtime::host::LibraryHost for Silent {
            fn resolve(&self, _: &str, _: &[loom_runtime::model::Value], _: &mut loom_runtime::host::LibraryCall<'_, '_>) -> Result<(), loom_runtime::values::Error> {
                Ok(())
            }
        }
        let environment = crate::Environment::new(&[], &[]).unwrap().with_library_host(Arc::new(Silent));
        let (page, _) = open_page(Opening { bytes: &bytes, trust: Trust::App, state: &[], functions: &[action("audio.play")], environment, view, sounds: Some(Some(sounds)), fonts: &[] }).unwrap();
        let touch = |row: &[Input<'_>]| {
            let place = [Input::Double(50.), Input::Double(50.), Input::Int(0), Input::Bool(true)];
            view.with(|settings| input_page(page, &[settings, Input::List(&[]), Input::List(&place), Input::List(&[Input::List(row)])])).unwrap();
        };
        let at = Input::Double(50.);
        touch(&[Input::Int(control::PRESS), at, at, Input::Int(1)]);
        assert_eq!(loudest(&speaker_tests::listen(&speaker, 0.05)), 0.);
        touch(&[Input::Int(control::RELEASE), at, at, Input::Null, Input::Bool(false), Input::Int(1)]);
        assert!(crate::page_calls(page).is_empty());
        let since = std::time::Instant::now();
        while loudest(&speaker_tests::listen(&speaker, 0.05)) <= 0.2 {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(free(page) && free(sounds));
    }

    #[test]
    fn opened_sounds_answer_until_they_are_freed() {
        let folder = TestFolder::new();
        folder.write("ping.wav", &wave(8192, 0.2));
        let opened = open_sounds(&folder.0, false, false).unwrap();
        let scope = scope(opened);
        let speaker = speaker_tests::offline();
        let room = speaker.open();
        let ticket = speaker
            .request(room, Some(&scope), "ping", Limits::STANDARD)
            .unwrap();
        assert!(request(&scope, "ping", ticket));
        assert!(free(opened));
        assert!(!request(&scope, "ping", 0));
        speaker.close(room);

        let absent = folder.path("nope.json");
        let failed = open_sounds(&absent, false, false).unwrap_err();
        assert!(!failed.is_empty());
        assert_eq!(open_sounds(&absent, true, false).unwrap_err(), format!("no own sounds: {failed}"));
    }
}
