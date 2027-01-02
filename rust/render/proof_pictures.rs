use super::{HostPicture, still, super::{Pixmap, frame}};
use loom_media::{loom_media_close, loom_media_open_bytes};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::Write,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 4096 * 4096 * 4 + 20;
const MAX_THEME_BYTES: u64 = 32 << 20;
const MAX_NAME: usize = 120;
const THEME_SCALE: f64 = 2.;

fn packet(bytes: &[u8]) -> Option<(u32, u32, f64, &[u8])> {
    let (header, pixels) = bytes.split_at_checked(20)?;
    if &header[..4] != b"LPIB" {
        return None;
    }
    let width = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let height = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let scale = f64::from_le_bytes(header[12..20].try_into().ok()?);
    if !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || !(0.125..=16.).contains(&scale)
        || pixels.len() != width as usize * height as usize * 4
    {
        return None;
    }
    Some((width, height, scale, pixels))
}

fn kept(width: u32, height: u32, scale: f64, pixels: &[u8]) -> Option<HostPicture> {
    let made = still::loom_image_derive(pixels.into(), width, None);
    (made.id != 0).then_some(HostPicture {
        id: made.id,
        ticket: made.ticket,
        width: f64::from(width) / scale,
        height: f64::from(height) / scale,
        ..Default::default()
    })
}

fn load(root: &Path, name: &str, dark: bool) -> Option<HostPicture> {
    if name.is_empty() || name.len() > MAX_NAME {
        return None;
    }
    let mut key = String::with_capacity(name.len() * 2);
    for byte in name.bytes() {
        write!(key, "{byte:02x}").ok()?;
    }
    let file = File::open(root.join(if dark { "night" } else { "day" }).join(key)).ok()?;
    let len = file.metadata().ok()?.len();
    if !(20..=MAX_BYTES).contains(&len) {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len as usize).ok()?;
    file.take(len + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() != len as usize {
        return None;
    }
    let (width, height, scale, pixels) = packet(&bytes)?;
    kept(width, height, scale, pixels)
}

struct ThemePictures {
    folder: PathBuf,
    seen: HashMap<String, Option<HostPicture>>,
}

thread_local! {
    static THEME: RefCell<Option<ThemePictures>> = const { RefCell::new(None) };
}

pub(crate) fn set_theme_pictures(folder: Option<&Path>) {
    THEME.set(folder.map(|folder| ThemePictures {
        folder: folder.to_owned(),
        seen: HashMap::new(),
    }));
}

impl Drop for ThemePictures {
    fn drop(&mut self) {
        for picture in self.seen.values().flatten() {
            still::loom_image_close_derived(still::DerivedImage { id: picture.id, ticket: picture.ticket });
        }
    }
}

fn theme_pixels(folder: &Path, name: &str) -> Option<Pixmap> {
    let path = folder.join(format!("{name}.png"));
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_THEME_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(MAX_THEME_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_THEME_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let media = loom_media_open_bytes(bytes.as_slice().into());
    let pixels = frame(media, 0., u32::MAX);
    loom_media_close(media);
    pixels
}

pub(super) fn theme_picture(name: &str) -> Option<HostPicture> {
    if name.is_empty() || name == ".." || name.len() > MAX_NAME
        || name.contains(|c: char| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return None;
    }
    THEME.with_borrow_mut(|theme| {
        let ThemePictures { folder, seen } = theme.as_mut()?;
        let picture = (*seen.entry(name.to_owned()).or_insert_with(|| {
            let pixels = theme_pixels(folder, name)?;
            kept(pixels.width, pixels.height, THEME_SCALE, pixels.bytes())
        }))?;
        Some(HostPicture { ticket: 0, ..picture })
    })
}

pub(super) fn picture(name: &str, dark: bool) -> Option<HostPicture> {
    load(
        Path::new(&std::env::var_os("LOOM_PROOF_PICTURE_CATALOG")?),
        name,
        dark,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_packets_keep_premultiplied_rows_and_point_scale() {
        let mut bytes = b"LPIB".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(2f64.to_le_bytes());
        bytes.extend([0, 99, 128, 128, 43, 21, 11, 255]);
        let (w, h, scale, pixels) = packet(&bytes).unwrap();
        assert_eq!((w, h, scale), (2, 1, 2.));
        assert_eq!(pixels, [0, 99, 128, 128, 43, 21, 11, 255]);
        assert!(packet(&bytes[..27]).is_none());
        bytes[12..20].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(packet(&bytes).is_none());
    }
}
