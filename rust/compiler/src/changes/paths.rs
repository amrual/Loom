//! The real path of a file, as plain `/`-separated text on every system.

use std::path::{Component, Path, PathBuf};

/// A real path in the form Swift's `URL.path` has on Windows: no `\\?\` verbatim prefix, `\\?\UNC\server\share`
/// as `//server/share`, and `/` for every separator. Pure text, so it can be checked on every system.
pub fn windows_form(text: &str) -> String {
    let rest = if let Some(unc) = text.strip_prefix(r"\\?\UNC\").or_else(|| text.strip_prefix("//?/UNC/")) {
        format!("//{unc}")
    } else if let Some(plain) =
        text.strip_prefix(r"\\?\").or_else(|| text.strip_prefix(r"\\.\")).or_else(|| text.strip_prefix("//?/"))
    {
        plain.to_string()
    } else {
        text.to_string()
    };
    rest.replace('\\', "/")
}

/// The text of a path as the live registry compares it: `/`-separated. Only Windows needs the change, as
/// `\` is an ordinary file name character elsewhere.
pub fn path_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) { windows_form(&text) } else { text.into_owned() }
}

/// `URL.resolvedFile`: standardize, then resolve the symbolic links that exist.
pub fn resolved_file(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if !normal.pop() {
                    normal.push("..");
                }
            }
            Component::CurDir => {}
            other => normal.push(other.as_os_str()),
        }
    }
    if let Ok(real) = std::fs::canonicalize(&normal) {
        return native(real);
    }
    match (normal.parent().and_then(|parent| std::fs::canonicalize(parent).ok()), normal.file_name()) {
        (Some(parent), Some(name)) => native(parent).join(name),
        _ => normal,
    }
}

/// On Windows, a real path rewritten by [`windows_form`]; anywhere else, the path itself.
pub fn native(path: PathBuf) -> PathBuf {
    if cfg!(windows) { PathBuf::from(path_text(&path)) } else { path }
}

#[cfg(test)]
mod tests {
    use super::windows_form;

    #[test]
    fn windows_forms_become_swift_paths() {
        assert_eq!(windows_form(r"\\?\C:\Users\me\Loom"), "C:/Users/me/Loom");
        assert_eq!(windows_form(r"C:\Users\me\Loom\a.loom"), "C:/Users/me/Loom/a.loom");
        assert_eq!(windows_form(r"\\?\UNC\server\share\Loom"), "//server/share/Loom");
        assert_eq!(windows_form(r"\\.\C:\Loom"), "C:/Loom");
        assert_eq!(windows_form(r"C:\Loom/a\b.loom"), "C:/Loom/a/b.loom");
        assert_eq!(windows_form("/Users/me/Loom"), "/Users/me/Loom");
        assert_eq!(windows_form(""), "");
    }
}
