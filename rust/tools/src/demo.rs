use loom_compiler::{Record, Value, language::Fields};
use loom_wire_bytes::sha256::{DIGEST_LENGTH, digest};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 512;
const INVALID: &str = "unsupported demo manifest";

pub fn safe(path: &str) -> bool {
    path.len() <= 240
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'+'))
        })
}

fn pages(manifest: &Value) -> Option<&[Value]> {
    let entries = manifest.field("pages").as_list()?;
    (manifest.integer("format")? == 1 && entries.len() <= 512).then_some(entries)
}

fn modules(entry: &Value) -> Option<&[Value]> {
    match entry.field("modules") {
        Value::Null => Some(&[]),
        value => value.as_list().filter(|items| items.len() <= 64),
    }
}

fn page(entry: &Value, files: &mut BTreeSet<String>) -> Option<Value> {
    let path = entry.string("path")?;
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut result = Record::empty();
    for key in ["id", "title", "section", "summary", "path"] {
        result.set(key, Value::string(entry.string(key)?));
    }
    files.insert(path.into());
    let mut imports = Vec::new();
    let mut valid = safe(path);
    for module in modules(entry)? {
        let file = module.string("file")?;
        let relative = if folder.is_empty() {
            file.to_owned()
        } else {
            format!("{folder}/{file}")
        };
        valid &= safe(&relative);
        let mut m = Record::empty();
        m.set("import", Value::string(module.string("import")?));
        m.set("file", Value::string(&relative));
        imports.push(Value::Record(m));
        files.insert(relative);
    }
    result.set("modules", Value::list(imports));
    let mut images = Record::empty();
    if !matches!(entry.field("images"), Value::Null) {
        let entries = entry
            .field("images")
            .as_record()
            .filter(|record| record.len() <= 16)?;
        for (name, image) in entries.iter() {
            let file = image.as_str()?;
            files.insert(file.into());
            if safe(file) {
                images.set(name, image.clone());
            }
        }
    }
    result.set("images", Value::Record(images));
    Some(if valid {
        Value::Record(result)
    } else {
        Value::Null
    })
}

fn inventory(manifests: &[Value], reading: bool) -> Result<Value, String> {
    let mut files = BTreeSet::new();
    let mut items = Vec::new();
    for manifest in manifests {
        for entry in pages(manifest).ok_or(INVALID)? {
            let item = page(entry, &mut files).ok_or(INVALID)?;
            if reading && !matches!(item, Value::Null) {
                items.push(item);
            }
        }
    }
    if reading {
        return Ok(Value::list(items));
    }
    if files.len() > MAX_FILES || files.iter().any(|path| !safe(path)) {
        return Err(INVALID.into());
    }
    Ok(Value::list(
        files.iter().map(|file| Value::string(file)).collect(),
    ))
}

const REVISION: &str = ".catalog-revision-v1";
const VERSION_BYTES: usize = 40;
const MANIFESTS: [&str; 2] = ["engine-manifest.json", "telegram-manifest.json"];

fn read(file: &Path, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let input = fs::File::open(file).ok()?;
    let metadata = input.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    input.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

pub struct Transfer {
    directory: PathBuf,
    inventory: Vec<u8>,
    reuse: bool,
    total: usize,
    count: usize,
}

impl Transfer {
    pub fn open(folder: &str, revision: &str, reuse: bool) -> Option<Self> {
        let directory = PathBuf::from(folder);
        let name = directory.file_name()?.to_str()?;
        if !revision.is_empty()
            && (revision.len() != VERSION_BYTES
                || !revision
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        {
            return None;
        }
        let inventory = if reuse {
            if name != "current" || revision.is_empty() {
                return None;
            }
            let limit = VERSION_BYTES + DIGEST_LENGTH * (MANIFESTS.len() + MAX_FILES);
            let bytes = read(&directory.join(REVISION), limit)?;
            if !bytes.starts_with(revision.as_bytes()) {
                return None;
            }
            bytes
        } else {
            if !name.starts_with("staging-") || !safe(name) {
                return None;
            }
            fs::create_dir_all(directory.parent()?).ok()?;
            fs::create_dir(&directory).ok()?;
            revision.as_bytes().to_vec()
        };
        Some(Self {
            directory,
            inventory,
            reuse,
            total: 0,
            count: 0,
        })
    }

    pub fn next(&mut self, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        if name.is_empty() {
            if self.count < MANIFESTS.len() {
                return None;
            }
            if self.reuse {
                if self.inventory.len() != VERSION_BYTES + self.count * DIGEST_LENGTH {
                    return None;
                }
            } else if !self.inventory.is_empty() {
                let _ = fs::write(self.directory.join(REVISION), &self.inventory);
            }
            return Some(Vec::new());
        }
        if !safe(name) || self.count >= MANIFESTS.len() + MAX_FILES {
            return None;
        }
        let manifest = MANIFESTS.get(self.count);
        if manifest.is_some_and(|expected| name != *expected) {
            return None;
        }
        let file = self.directory.join(name);
        let limit = if manifest.is_some() {
            64 << 10
        } else {
            2 << 20
        };
        let cached = if self.reuse {
            Some(read(&file, limit)?)
        } else {
            None
        };
        let content = cached.as_deref().unwrap_or(bytes);
        if content.is_empty() || content.len() > limit || self.total + content.len() > 64 << 20 {
            return None;
        }
        if self.reuse {
            let at = VERSION_BYTES + self.count * DIGEST_LENGTH;
            if self.inventory.get(at..at + DIGEST_LENGTH)? != digest(content) {
                return None;
            }
        } else {
            fs::create_dir_all(file.parent()?).ok()?;
            fs::write(file, content).ok()?;
            if !self.inventory.is_empty() {
                self.inventory.extend_from_slice(&digest(content));
            }
        }
        self.count += 1;
        self.total += content.len();
        Some(cached.filter(|_| manifest.is_some()).unwrap_or_default())
    }
}

fn install(root: &Path, staging: &str, backup: &str) -> std::io::Result<()> {
    if !staging.starts_with("staging-")
        || !backup.starts_with("previous-")
        || [staging, backup]
            .iter()
            .any(|s| !safe(s) || s.contains('/'))
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let target = root.join("current");
    let previous = root.join(backup);
    let saved = target.exists();
    if saved {
        if previous.try_exists()? {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&target, &previous)?;
    }
    if let Err(error) = fs::rename(root.join(staging), &target) {
        if saved {
            let _ = fs::rename(&previous, &target);
        }
        return Err(error);
    }
    if saved {
        let _ = fs::remove_dir_all(previous);
    }
    Ok(())
}

pub fn request(input: &Value) -> Result<Value, String> {
    if let Some(path) = input.string("path") {
        return Ok(Value::Bool(safe(path)));
    }
    if let Some(root) = input.string("root") {
        install(
            Path::new(root),
            input.string("staging").ok_or(INVALID)?,
            input.string("backup").ok_or(INVALID)?,
        )
        .map_err(|e| e.to_string())?;
        return Ok(Value::Bool(true));
    }
    if let Some(manifests) = input.field("manifests").as_list() {
        return inventory(manifests, false);
    }
    inventory(std::slice::from_ref(input.field("manifest")), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_paths_are_relative_and_have_no_empty_or_hidden_parts() {
        assert!(safe("engine/layout/layout.loom"));
        for path in ["/etc/passwd", "engine/../../secret", "engine//x.loom", "./x.loom", ""] {
            assert!(!safe(path), "{path:?}");
        }
    }

    #[test]
    fn stored_revisions_require_every_file_in_order_with_no_extra_digests() {
        let root = std::env::temp_dir().join(format!(
            "demo-transfer-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let version = "a".repeat(40);
        let folder = root.join("staging-demo");
        let mut writer = Transfer::open(folder.to_str().unwrap(), &version, false).unwrap();
        let entries = [MANIFESTS[0], MANIFESTS[1], "module/a.loom"];
        assert!(writer.next("../bad", b"x").is_none());
        for file in entries {
            writer.next(file, file.as_bytes()).unwrap();
        }
        writer.next("", &[]).unwrap();
        install(&root, "staging-demo", "previous-demo").unwrap();
        let current = root.join("current");
        let open = || Transfer::open(current.to_str().unwrap(), &version, true).unwrap();
        let mut reader = open();
        assert!(reader.next(MANIFESTS[1], &[]).is_none());
        for name in MANIFESTS {
            assert_eq!(reader.next(name, &[]).unwrap(), name.as_bytes());
        }
        assert!(reader.next("", &[]).is_none());
        reader.next(entries[2], &[]).unwrap();
        reader.next("", &[]).unwrap();
        fs::write(current.join(entries[0]), b"changed").unwrap();
        assert!(open().next(entries[0], &[]).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transfer_collects_relative_modules_and_orders_duplicate_files_once() {
        let sample = br#"{"format":1,"pages":[{"id":"x","section":"s","title":"t","summary":"","path":"demo/a.loom","modules":[{"import":"m","file":"m.loom"}],"images":{"first":"z.png","second":"z.png"}}]}"#;
        let entry = loom_compiler::json::read(sample, 100, 12, true).unwrap();
        let files = inventory(&[entry.clone(), entry], false).unwrap();
        assert_eq!(
            files
                .as_list()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect::<Vec<_>>(),
            ["demo/a.loom", "demo/m.loom", "z.png"]
        );
    }

    #[test]
    fn bad_image_skipped_on_read_but_refuses_install() {
        let sample = br#"{"format":1,"pages":[{"id":"x","section":"s","title":"t","summary":"","path":"demo/a.loom","images":{"first":"../z.png","second":"z.png"}}]}"#;
        let manifest = loom_compiler::json::read(sample, 100, 12, true).unwrap();
        let documents = [manifest];
        assert!(inventory(&documents, false).is_err());
        let entries = inventory(&documents, true).unwrap();
        let images = entries.as_list().unwrap()[0].field("images");
        assert_eq!(images.string("first"), None);
        assert_eq!(images.string("second"), Some("z.png"));
    }
}
