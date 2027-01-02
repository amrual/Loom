use super::{
    decoders::is_valid_screen_id,
    record::{object, read_object, sha256_hex},
    rules::may_import_modules,
    signing::{self, KEY_LENGTH},
    storage::{regular_size, signature_path, write_atomically},
};
use crate::{Prelude, Record, Value, json::printed};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub mod documents;
pub mod plan;

const PREFIX_BYTES: usize = 4;
const MAX_FILE_BYTES: usize = 16 << 20;
const MAX_HEADER_BYTES: usize = 256 << 10;
const MAX_SIDECAR_BYTES: u64 = 256;
const OLDER_BYTES: u64 = 32 << 20;
const REMEMBERED_SKINS: usize = 3;
const REMEMBERED_CHANGES: usize = 2;
const COPY_SUFFIX: &str = ".loomc";
const SIGNATURE_SUFFIX: &str = ".sig";
const INDEX_NAME: &str = "launch.index";
const BUNDLED_PREFIX: &str = "bundled ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compiled {
    Memory(Arc<Vec<u8>>),
    File,
    Served,
    Failure(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub served_key: String,
    pub key: String,
    pub compiled: Compiled,
}

impl Entry {
    pub fn from_value(value: &Value) -> Option<Self> {
        let fields: Vec<&str> = value.as_list()?.iter().map(Value::as_str).collect::<Option<_>>()?;
        let (served_key, key, compiled) = match fields[..] {
            ["memory", served_key, key] => (served_key, key, Compiled::Memory(Arc::default())),
            ["file", served_key, key] => (served_key, key, Compiled::File),
            ["served", served_key, key] => (served_key, key, Compiled::Served),
            ["failure", served_key, key, reason] => (served_key, key, Compiled::Failure(reason.into())),
            _ => return None,
        };
        Some(Self { served_key: served_key.into(), key: key.into(), compiled })
    }

    pub fn value(&self) -> Value {
        let (kind, reason) = match &self.compiled {
            Compiled::Memory(_) => ("memory", None),
            Compiled::File => ("file", None),
            Compiled::Served => ("served", None),
            Compiled::Failure(reason) => ("failure", Some(reason.as_str())),
        };
        Value::list([kind, &self.served_key, &self.key].into_iter().chain(reason).map(Value::string).collect())
    }

    pub fn has_document(&self) -> bool {
        matches!(self.compiled, Compiled::File | Compiled::Memory(_))
    }

    fn is_listed(&self) -> bool {
        match self.compiled {
            Compiled::Memory(_) => false,
            Compiled::Served => true,
            Compiled::File | Compiled::Failure(_) => !self.key.is_empty(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub prelude: String,
    pub components: String,
    pub entries: BTreeMap<String, Entry>,
    pub ineligible: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredCopy {
    pub entry: Entry,
    pub modules: BTreeMap<String, String>,
}

pub struct Folder {
    pub path: PathBuf,
    pub abi: String,
    pub key: [u8; KEY_LENGTH],
}

impl Folder {
    fn is_bundled(&self) -> bool {
        self.abi.starts_with(BUNDLED_PREFIX)
    }

    fn index_name(&self, components: &str) -> Option<String> {
        if !self.is_bundled() {
            return Some(INDEX_NAME.into());
        }
        Some(format!("{}.{INDEX_NAME}", last_component(components)?))
    }

    fn index_components<'a>(&self, components: &'a str) -> Option<&'a str> {
        if self.is_bundled() { last_component(components) } else { Some(components) }
    }

    fn read(&self, name: &str, with_body: bool) -> Option<StoredFile> {
        let path = self.path.join(name);
        let size = usize::try_from(regular_size(&path)?).ok().filter(|&size| size <= MAX_FILE_BYTES)?;
        let mut file = fs::File::open(&path).ok()?;
        let mut prefix = [0; PREFIX_BYTES];
        file.read_exact(&mut prefix).ok()?;
        let length = header_size(prefix, size)?;
        let mut json = vec![0; length];
        file.read_exact(&mut json).ok()?;
        if !self.has_signed(&path, name, &json) {
            return None;
        }
        let header = read_object(&json)?;
        let body_bytes = body_size(&header)?;
        if payload_size(length, body_bytes)? != size {
            return None;
        }
        let mut body = Vec::new();
        if with_body {
            file.take(body_bytes as u64 + 1).read_to_end(&mut body).ok()?;
            let digest = header.get("body").and_then(Value::as_str)?;
            if body.len() != body_bytes || sha256_hex(&body) != digest {
                return None;
            }
        }
        Some(StoredFile { json, header, body })
    }

    fn has_signed(&self, path: &Path, name: &str, json: &[u8]) -> bool {
        let mut sidecar = Vec::new();
        let read = fs::File::open(signature_path(path))
            .and_then(|file| file.take(MAX_SIDECAR_BYTES).read_to_end(&mut sidecar));
        read.is_ok()
            && signing::decode(&sidecar)
                .is_some_and(|stored| signing::equal(&stored, &signing::mac(&self.key, name, json)))
    }

    fn write(&self, name: &str, json: &[u8], body: &[u8]) -> bool {
        let Some(payload) = payload(json, body) else {
            return false;
        };
        let path = self.path.join(name);
        let signature = signing::encode(&signing::mac(&self.key, name, json));
        fs::create_dir_all(&self.path).is_ok()
            && write_atomically(&path, &payload).is_ok()
            && write_atomically(&signature_path(&path), &signature).is_ok()
    }
}

struct StoredFile {
    json: Vec<u8>,
    header: Record,
    body: Vec<u8>,
}

pub struct Screen<'a> {
    pub id: &'a str,
    pub source: &'a str,
    pub folder: &'a str,
    pub prelude: &'a str,
    pub keeps_sensitive: bool,
}

pub enum Changes<'a> {
    Unknown,
    Kept,
    Between { base: &'a str, prelude: &'a str },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Copy(Entry),
    Unaffected,
    NeedsChanges,
    Nothing { key: String },
}

pub struct Build {
    pub abi: String,
    pub version: i64,
    pub trust: i64,
    pub refuses_sensitive: bool,
}

#[derive(Clone, Default)]
struct Progress {
    damaged: BTreeSet<String>,
    recent_skins: Vec<(String, BTreeSet<String>)>,
    stored_index: Option<Vec<u8>>,
    changes: Vec<(String, Arc<BTreeSet<String>>)>,
}

pub struct PreludeCache {
    build: Build,
    own: Option<Folder>,
    bundled: Option<Folder>,
    progress: Mutex<Progress>,
}

impl PreludeCache {
    pub fn new(build: Build, own: Option<Folder>, bundled: Option<Folder>, previous: Option<&Self>) -> Self {
        let own = own.filter(|own| bundled.as_ref().is_none_or(|bundled| !is_inside(&own.path, &bundled.path)));
        let mut progress = previous.map(|previous| previous.progress().clone()).unwrap_or_default();
        progress.damaged.clear();
        Self { build, own, bundled, progress: Mutex::new(progress) }
    }

    pub fn find(&self, screen: &Screen, changes: Changes) -> Found {
        match self.is_affected(screen, changes) {
            None => return Found::NeedsChanges,
            Some(false) => return Found::Unaffected,
            Some(true) => {}
        }
        let source = sha256_hex(screen.source.as_bytes());
        let find = |key: &str| {
            let copy = self.load(screen.id, key)?;
            copy.modules.iter().all(|(path, hash)| has_hash(screen.folder, path, hash)).then_some(copy.entry)
        };
        let key = self.key(&self.build.abi, screen, &source);
        let copy = find(&key).or_else(|| find(&self.key(&self.bundled.as_ref()?.abi, screen, &source)));
        copy.map_or(Found::Nothing { key }, Found::Copy)
    }

    fn key(&self, abi: &str, screen: &Screen, source: &str) -> String {
        let Build { version, trust, refuses_sensitive, .. } = self.build;
        let sensitive = if refuses_sensitive && !screen.keeps_sensitive { "refuses" } else { "allows" };
        let Screen { id, prelude, .. } = screen;
        let parts = format!(
            "loom-user-prelude-v{version}\n{abi}\ntrust {trust}\n{sensitive} sensitive\n{id}\n{prelude}\n{source}"
        );
        sha256_hex(parts.as_bytes())
    }

    fn is_affected(&self, screen: &Screen, changes: Changes) -> Option<bool> {
        let made = match changes {
            Changes::Unknown => return Some(true),
            _ if may_import_modules(screen.source) => return Some(true),
            Changes::Kept => None,
            Changes::Between { base, prelude } => {
                let (_, reaching) = Prelude::changes(base, prelude);
                Some(reaching.into_iter().map(str::to_owned).collect())
            }
        };
        let reaching = {
            let known = &mut self.progress().changes;
            if let Some(reaching) = made {
                known.retain(|(key, _)| key != screen.prelude);
                known.insert(0, (screen.prelude.into(), Arc::new(reaching)));
                known.truncate(REMEMBERED_CHANGES);
            }
            let (_, reaching) = known.iter().find(|(key, _)| key == screen.prelude)?;
            Arc::clone(reaching)
        };
        Some(!reaching.is_empty() && Prelude::identifiers(screen.source).any(|word| reaching.contains(word)))
    }

    pub fn load(&self, id: &str, key: &str) -> Option<StoredCopy> {
        let name = copy_name(key)?;
        let header = self.folder(key, &name)?.read(&name, false)?.header;
        if !self.describes(&header, id, key) {
            return None;
        }
        let compiled = match (header.get("failure"), header.get("unchanged")) {
            (Some(reason), _) => Compiled::Failure(reason.as_str()?.into()),
            (None, Some(Value::Bool(true))) => Compiled::Served,
            (None, None) => Compiled::File,
            _ => return None,
        };
        let entry = Entry { served_key: String::new(), key: key.into(), compiled };
        Some(StoredCopy { entry, modules: texts(header.get("modules")?)? })
    }

    pub fn document(&self, id: &str, key: &str) -> Option<Vec<u8>> {
        let name = copy_name(key)?;
        let file = self.folder(key, &name)?.read(&name, true);
        let body = file.filter(|file| has_body(&file.header) && self.describes(&file.header, id, key));
        if body.is_none() {
            self.discard(key);
        }
        body.map(|file| file.body)
    }

    pub fn store(&self, id: &str, copy: &StoredCopy, document: &[u8]) -> bool {
        let key = &copy.entry.key;
        let (Some(name), Some(own)) = (copy_name(key), &self.own) else {
            return false;
        };
        if self.bundled_copy(key, &name).is_some() {
            return false;
        }
        let modules = copy.modules.iter().map(|(path, hash)| (path.as_str(), Value::string(hash))).collect();
        let mut fields = vec![
            ("v", Value::Int(self.build.version)),
            ("id", Value::string(id)),
            ("key", Value::string(key)),
            ("modules", Value::Record(object(modules))),
        ];
        let body = match &copy.entry.compiled {
            Compiled::Memory(_) => {
                fields.push(("bytes", Value::Int(document.len() as i64)));
                fields.push(("body", Value::string(&sha256_hex(document))));
                document
            }
            Compiled::Failure(reason) => {
                fields.push(("failure", Value::string(reason)));
                &[]
            }
            Compiled::Served => {
                fields.push(("unchanged", Value::Bool(true)));
                &[]
            }
            Compiled::File => return false,
        };
        own.write(&name, printed(&Value::Record(object(fields))).as_bytes(), body)
    }

    pub fn discard(&self, key: &str) {
        let Some(name) = copy_name(key) else {
            return;
        };
        if self.bundled_copy(key, &name).is_some() {
            self.progress().damaged.insert(key.into());
        } else if let Some(own) = &self.own {
            let path = own.path.join(name);
            remove(&path);
            remove(&signature_path(&path));
        }
    }

    pub fn restore(&self, prelude: &str, components: &str, takes_other_builds: bool) -> Option<Table> {
        let other = self.own.as_ref().filter(|_| takes_other_builds);
        let places = [(self.own.as_ref(), false), (self.bundled.as_ref(), false), (other, true)];
        places.into_iter().find_map(|(folder, is_other)| {
            let folder = folder?;
            let file = folder.read(&folder.index_name(components)?, false)?;
            let table = self.table(&file.header, folder, prelude, components, is_other)?;
            self.progress().stored_index = Some(file.json);
            Some(table)
        })
    }

    pub fn store_index(&self, table: &Table) -> bool {
        let Some(own) = &self.own else {
            return false;
        };
        let (Some(name), Some(json)) = (own.index_name(&table.components), self.index(own, table)) else {
            return false;
        };
        if self.progress().stored_index.as_ref() == Some(&json) {
            return true;
        }
        let is_stored = own.write(&name, &json, &[]);
        if is_stored {
            self.progress().stored_index = Some(json);
        }
        is_stored
    }

    pub fn clean(&self, table: &Table, older: Vec<BTreeSet<String>>, is_skin: bool) {
        let Some(own) = &self.own else {
            return;
        };
        let active: BTreeSet<String> = table.entries.values().map(|entry| entry.key.clone()).collect();
        let recent = {
            let mut progress = self.progress();
            if is_skin {
                remember(&table.prelude, &active, &mut progress.recent_skins);
            }
            progress.recent_skins.clone()
        };
        let older = older.into_iter().chain(recent.into_iter().map(|(_, keys)| keys));
        let kept = kept_keys(active, older, OLDER_BYTES, |key| regular_size(&own.path.join(copy_name(key)?)));
        for entry in fs::read_dir(&own.path).into_iter().flatten().flatten() {
            if entry.file_name().to_str().and_then(copy_key).is_some_and(|key| !kept.contains(key)) {
                remove(&entry.path());
            }
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn bundled_copy(&self, key: &str, name: &str) -> Option<&Folder> {
        let bundled = self.bundled.as_ref()?;
        (bundled.path.join(name).exists() && !self.progress().damaged.contains(key)).then_some(bundled)
    }

    fn folder(&self, key: &str, name: &str) -> Option<&Folder> {
        self.bundled_copy(key, name).or(self.own.as_ref())
    }

    fn describes(&self, header: &Record, id: &str, key: &str) -> bool {
        is_int(header.get("v"), self.build.version) && is_text(header.get("id"), id) && is_text(header.get("key"), key)
    }

    fn index(&self, own: &Folder, table: &Table) -> Option<Vec<u8>> {
        let listed = table.entries.iter().filter(|(_, entry)| entry.is_listed());
        let entries: Vec<(&str, Value)> = listed.map(|(id, entry)| (id.as_str(), entry.value())).collect();
        if entries.is_empty() {
            return None;
        }
        let header = object(vec![
            ("v", Value::Int(self.build.version)),
            ("abi", Value::string(&own.abi)),
            ("trust", Value::Int(self.build.trust)),
            ("sensitive", Value::Bool(self.build.refuses_sensitive)),
            ("prelude", Value::string(&table.prelude)),
            ("components", Value::string(own.index_components(&table.components)?)),
            ("entries", Value::Record(object(entries))),
            ("ineligible", Value::list(table.ineligible.iter().map(|id| Value::string(id)).collect())),
            ("bytes", Value::Int(0)),
            ("body", Value::string(&sha256_hex(&[]))),
        ]);
        Some(printed(&Value::Record(header)).into_bytes())
    }

    fn table(
        &self,
        header: &Record,
        folder: &Folder,
        prelude: &str,
        components: &str,
        takes_other_builds: bool,
    ) -> Option<Table> {
        let abi = header.get("abi").and_then(Value::as_str)?;
        let matches = is_int(header.get("v"), self.build.version)
            && (abi == folder.abi || takes_other_builds)
            && is_int(header.get("trust"), self.build.trust)
            && matches!(header.get("sensitive"), Some(Value::Bool(value)) if *value == self.build.refuses_sensitive)
            && is_text(header.get("prelude"), prelude)
            && is_text(header.get("components"), folder.index_components(components)?);
        if !matches {
            return None;
        }
        let listed = header.get("entries")?.as_record()?;
        let entries = listed.iter().filter(|(id, _)| is_valid_screen_id(id)).filter_map(|(id, fields)| {
            let entry = Entry::from_value(fields).filter(Entry::is_listed)?;
            Some((id.to_string(), entry))
        });
        let ineligible = header.get("ineligible").and_then(Value::as_list).unwrap_or_default();
        let ineligible = ineligible.iter().filter_map(Value::as_str).filter(|id| is_valid_screen_id(id));
        Some(Table {
            prelude: prelude.into(),
            components: components.into(),
            entries: entries.collect(),
            ineligible: ineligible.map(str::to_owned).collect(),
        })
    }
}

pub fn texts(value: &Value) -> Option<BTreeMap<String, String>> {
    value.as_record()?.iter().map(|(key, text)| Some((key.to_string(), text.as_str()?.to_owned()))).collect()
}

fn has_hash(folder: &str, path: &str, hash: &str) -> bool {
    let file = if Path::new(path).is_absolute() { fs::read(path) } else { fs::read(format!("{folder}{path}")) };
    file.is_ok_and(|bytes| sha256_hex(&bytes) == hash)
}

fn is_int(value: Option<&Value>, expected: i64) -> bool {
    matches!(value, Some(Value::Int(number)) if *number == expected)
}

fn is_text(value: Option<&Value>, expected: &str) -> bool {
    value.and_then(Value::as_str) == Some(expected)
}

fn last_component(path: &str) -> Option<&str> {
    Path::new(path).file_name()?.to_str()
}

fn is_inside(path: &Path, folder: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    real(path).starts_with(real(folder))
}

fn payload_size(header: usize, body: usize) -> Option<usize> {
    if !(1..=MAX_HEADER_BYTES).contains(&header) {
        return None;
    }
    body.checked_add(PREFIX_BYTES + header).filter(|&size| size <= MAX_FILE_BYTES)
}

fn payload(json: &[u8], body: &[u8]) -> Option<Vec<u8>> {
    let mut payload = Vec::with_capacity(payload_size(json.len(), body.len())?);
    payload.extend_from_slice(&u32::try_from(json.len()).ok()?.to_be_bytes());
    payload.extend_from_slice(json);
    payload.extend_from_slice(body);
    Some(payload)
}

fn header_size(prefix: [u8; PREFIX_BYTES], file: usize) -> Option<usize> {
    let length = u32::from_be_bytes(prefix) as usize;
    payload_size(length, 0).filter(|&size| size <= file).map(|_| length)
}

fn has_body(header: &Record) -> bool {
    header.get("failure").is_none() && header.get("unchanged").is_none()
}

fn body_size(header: &Record) -> Option<usize> {
    if !has_body(header) {
        return Some(0);
    }
    match header.get("bytes")? {
        Value::Int(bytes) => usize::try_from(*bytes).ok(),
        _ => None,
    }
}

fn copy_name(key: &str) -> Option<String> {
    let is_plain = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric());
    is_plain.then(|| format!("{key}{COPY_SUFFIX}"))
}

fn copy_key(name: &str) -> Option<&str> {
    name.strip_suffix(SIGNATURE_SUFFIX).unwrap_or(name).strip_suffix(COPY_SUFFIX)
}

fn remember(skin: &str, keys: &BTreeSet<String>, recent: &mut Vec<(String, BTreeSet<String>)>) {
    recent.retain(|(known, _)| known != skin);
    recent.insert(0, (skin.into(), keys.clone()));
    recent.truncate(REMEMBERED_SKINS);
}

fn kept_keys(
    active: BTreeSet<String>,
    older: impl Iterator<Item = BTreeSet<String>>,
    mut room: u64,
    size: impl Fn(&str) -> Option<u64>,
) -> BTreeSet<String> {
    let mut kept = active;
    for key in older.flatten() {
        if kept.contains(&key) {
            continue;
        }
        if let Some(size) = size(&key).filter(|size| (1..=room).contains(size)) {
            room -= size;
            kept.insert(key);
        }
    }
    kept
}

fn remove(path: &Path) {
    let is_folder = fs::symlink_metadata(path).is_ok_and(|info| info.is_dir());
    let _ = if is_folder { fs::remove_dir_all(path) } else { fs::remove_file(path) };
}

#[cfg(test)]
mod tests;
