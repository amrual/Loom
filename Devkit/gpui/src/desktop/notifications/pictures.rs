use crate::desktop::{drag_out::uri, pasteboard::png};
use std::{
    env,
    fs::{self, DirBuilder},
    hash::{BuildHasher, RandomState},
    os::unix::fs::DirBuilderExt,
    path::{self, Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const SIDE: u32 = 96;
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 4 * 1024 * 1024;

static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) struct Picture {
    path: PathBuf,
    uri: String,
}

fn default_cache_dir() -> Option<PathBuf> {
    let cache = env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    cache.or_else(|| Some(env::home_dir()?.join(".cache")))
}

pub(super) fn start_in(cache: &Path) -> Option<PathBuf> {
    let root = cache.join("org.telegram.desktop-notifications");
    let pid = std::process::id().to_string();
    let folder = root.join(&pid);
    DirBuilder::new().recursive(true).mode(0o700).create(&root).ok()?;
    if !fs::symlink_metadata(&root).ok()?.file_type().is_dir() {
        return None;
    }
    for entry in fs::read_dir(&root).ok()?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.parse::<i32>().is_err() {
            continue;
        }
        if name == pid || !Path::new("/proc").join(name).exists() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let _ = fs::remove_dir_all(entry.path());
            } else {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    DirBuilder::new().mode(0o700).create(&folder).ok()?;
    Some(folder)
}

pub(super) fn init_folder() -> Option<&'static Path> {
    FOLDER.get_or_init(|| default_cache_dir().and_then(|cache| start_in(&cache))).as_deref()
}

pub(super) fn is_valid(width: u32, height: u32, bytes: usize) -> bool {
    width > 0
        && height > 0
        && width.max(height) <= MAX_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
        && (width as usize).checked_mul(height as usize).and_then(|pixels| pixels.checked_mul(4)) == Some(bytes)
}

fn prepare(width: u32, height: u32, premultiplied: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if !is_valid(width, height, premultiplied.len()) {
        return None;
    }
    let side = width.max(height);
    if side <= SIDE {
        return Some((width, height, premultiplied.to_vec()));
    }
    let small_width = ((u64::from(width) * u64::from(SIDE) + u64::from(side) / 2) / u64::from(side)).max(1) as u32;
    let small_height = ((u64::from(height) * u64::from(SIDE) + u64::from(side) / 2) / u64::from(side)).max(1) as u32;
    let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, premultiplied.to_vec())?;
    let resized = image::imageops::resize(&source, small_width, small_height, image::imageops::FilterType::Triangle);
    Some((small_width, small_height, resized.into_raw()))
}

impl Picture {
    pub(super) fn new_in(folder: &Path, width: u32, height: u32, premultiplied: &[u8]) -> Option<Self> {
        let (width, height, pixels) = prepare(width, height, premultiplied)?;
        let encoded = png(width, height, &pixels)?;
        let absolute = path::absolute(folder).ok()?;
        let index = NEXT.fetch_add(1, Ordering::Relaxed);
        let file = absolute.join(format!("{index}-{:016x}.png", RandomState::new().hash_one(index)));
        fs::write(&file, encoded).ok()?;
        Some(Self { uri: uri(&file), path: file })
    }

    pub(super) fn new(width: u32, height: u32, premultiplied: &[u8]) -> Option<Self> {
        Self::new_in(init_folder()?, width, height, premultiplied)
    }

    pub(super) fn uri(&self) -> &str {
        &self.uri
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
