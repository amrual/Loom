//! Which screen a file in the override folder belongs to.

use super::record::FILE_EXTENSION;

pub fn may_import_modules(source: &str) -> bool {
    source.contains(".loom") && source.contains("import")
}

pub fn is_template(name: &str) -> bool {
    name.ends_with(".default.loom") || name.ends_with(".default.loom.sig")
}

/// The screen id of an override, record or signature file; nil for anything else.
pub fn screen_id_of_file(name: &str) -> Option<String> {
    if name.starts_with('.') || is_template(name) {
        return None;
    }
    let base = name.strip_suffix(".sig").unwrap_or(name);
    let base = base
        .strip_suffix(format!(".{FILE_EXTENSION}").as_str())
        .filter(|_| base.ends_with(&format!(".loom.{FILE_EXTENSION}")))
        .unwrap_or(base);
    [".loom", ".loomb"].iter().find_map(|ext| base.strip_suffix(ext)).map(str::to_owned)
}
