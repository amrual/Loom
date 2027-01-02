//! The few `URL` path operations the live registry uses, on plain `/`-separated strings.

pub use loom_compiler::changes::paths::{native, path_text, resolved_file, windows_form};
use std::fs;
use std::path::{Path, PathBuf};

/// `URL.lastPathComponent`.
pub fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "" } else { "/" };
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// `URL.deletingLastPathComponent().path`.
pub fn directory_of(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) => "/".to_string(),
        Some(at) => trimmed[..at].to_string(),
        None if trimmed.is_empty() && !path.is_empty() => "/".to_string(),
        None => ".".to_string(),
    }
}

/// `URL.deletingPathExtension().path`: a name made only of a leading dot has no extension.
pub fn delete_extension(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(at) if at > 0 => {
            let keep = path.trim_end_matches('/');
            keep[..keep.len() - (name.len() - at)].to_string()
        }
        _ => path.to_string(),
    }
}

pub(super) fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

pub(super) fn enumerate(directory: &Path, visit: &mut dyn FnMut(&Path, bool)) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !hidden(path))
        .collect();
    entries.sort();
    for entry in entries {
        let is_directory = fs::symlink_metadata(&entry).is_ok_and(|info| info.is_dir());
        visit(&entry, is_directory);
        if is_directory {
            enumerate(&entry, visit);
        }
    }
}
