pub mod apply;
pub use apply::{Edit, Findings, Fix, apply, repair, repair_with};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_new_keeps_single_bom_when_after_strips_it() {
        let path = std::path::Path::new("card.loom");
        let before = "\u{feff}VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after);
        assert_eq!(change.before, before);
        assert_eq!(change.after, "\u{feff}VStack {\n    Text(\"World\")\n}\n");
        assert!(!change.after.starts_with("\u{feff}\u{feff}"));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
        assert!(!change.diff.contains("-VStack {"));
    }

    #[test]
    fn change_new_avoids_double_bom_when_after_preserves_it() {
        let path = std::path::Path::new("card.loom");
        let before = "\u{feff}VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "\u{feff}VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after.clone());
        assert_eq!(change.before, before);
        assert_eq!(change.after, after);
        assert!(!change.after.starts_with("\u{feff}\u{feff}"));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
        assert!(!change.diff.contains("-VStack {"));
    }

    #[test]
    fn change_new_leaves_non_bom_input_unchanged() {
        let path = std::path::Path::new("card.loom");
        let before = "VStack {\n    Text(\"Hello\")\n}\n".to_string();
        let after = "VStack {\n    Text(\"World\")\n}\n".to_string();
        let change = Change::new(path, before.clone(), after.clone());
        assert_eq!(change.before, before);
        assert_eq!(change.after, after);
        assert!(!change.after.starts_with('\u{feff}'));
        assert!(!change.diff.contains('\u{feff}'));
        assert!(change.diff.contains("-    Text(\"Hello\")"));
        assert!(change.diff.contains("+    Text(\"World\")"));
    }
}

pub struct Change {
    pub path: std::path::PathBuf,
    pub before: String,
    pub after: String,
    pub diff: String,
}

impl Change {
    pub fn new(path: &std::path::Path, before: String, after: String) -> Self {
        let has_bom = before.starts_with('\u{feff}');
        let old = before.strip_prefix('\u{feff}').unwrap_or(&before);
        let new = if has_bom {
            after.strip_prefix('\u{feff}').unwrap_or(&after)
        } else {
            &after
        };
        let diff = crate::diff::short(
            old,
            new,
            &path.file_name().unwrap_or_default().to_string_lossy(),
        );
        let after = if has_bom {
            format!("\u{feff}{new}")
        } else {
            after
        };
        Self {
            path: path.into(),
            before,
            after,
            diff,
        }
    }

    pub fn write(&self, folder: &std::path::Path) -> Result<(), String> {
        use std::{
            fs,
            io::Write,
            sync::atomic::{AtomicU64, Ordering},
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let target = self.path.canonicalize().map_err(|e| e.to_string())?;
        let root = folder.canonicalize().map_err(|e| e.to_string())?;
        if !target.starts_with(&root) || target == root {
            return Err(format!(
                "it is a link that leads out of {}",
                folder.display()
            ));
        }
        let parent = target.parent().ok_or("missing target directory")?;
        if fs::metadata(parent)
            .map_err(|e| e.to_string())?
            .permissions()
            .readonly()
        {
            return Err(format!("{} is read-only", parent.display()));
        }
        let stale = "it changed during the check";
        let same = || fs::read(&target).is_ok_and(|v| v == self.before.as_bytes());
        if !same() {
            return Err(stale.into());
        }
        let permissions = fs::metadata(&target)
            .map_err(|e| e.to_string())?
            .permissions();
        let (tmp, mut file) = loop {
            let temp = target.with_file_name(format!(
                ".loom-fix-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let result = (|| {
            file.write_all(self.after.as_bytes())
                .map_err(|e| e.to_string())?;
            file.set_permissions(permissions)
                .map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            if !same() || self.path.canonicalize().ok().as_ref() != Some(&target) {
                return Err(stale.into());
            }
            fs::rename(&tmp, &target).map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}
