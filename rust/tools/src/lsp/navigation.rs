use super::{
    names::{Annotation, Declaration, Kind, Qualification, Reference},
    server::{Open, range},
    text::Text,
};
use crate::{Value, files, protocol::object};
use loom_runtime::letters::letter_has_one_spelling;
use loom_strings::{canonical, equal};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, btree_map},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

pub fn file(uri: &str) -> Option<PathBuf> {
    let tail = after_prefix(uri, "file:")?;
    let path = match tail.strip_prefix("//") {
        Some(local) => after_prefix(local, "localhost").unwrap_or(local),
        None => tail,
    };
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return None;
    }
    let mut bytes = path.bytes();
    let mut out = Vec::new();
    while let Some(c) = bytes.next() {
        out.push(if c == b'%' {
            let a = (bytes.next()? as char).to_digit(16)?;
            let b = (bytes.next()? as char).to_digit(16)?;
            (16 * a + b) as u8
        } else {
            c
        });
    }
    let path = String::from_utf8(out).ok()?;
    let path = if cfg!(windows) && path.as_bytes().get(2) == Some(&b':') {
        &path[1..]
    } else {
        &path
    };
    Some(resolved(Path::new(path)))
}

fn after_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix.as_bytes()) {
        text.get(prefix.len()..)
    } else {
        None
    }
}

pub(super) fn resolved(path: &Path) -> PathBuf {
    let of_folder = |folder: &Path| {
        let rest = path.strip_prefix(folder).ok()?;
        Some(folder.canonicalize().ok()?.join(rest))
    };
    path.canonicalize()
        .ok()
        .or_else(|| path.ancestors().skip(1).find_map(of_folder))
        .unwrap_or_else(|| path.to_owned())
}

pub fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    let raw = path.to_string_lossy();
    #[cfg(not(unix))]
    let raw = raw.replace('\\', "/");
    let path = raw.strip_prefix("//?/").unwrap_or(&raw);
    let path = files::shown_path(path);
    if !path.starts_with('/') {
        out.push('/')
    }
    for c in path.bytes() {
        if c.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&c) {
            out.push(char::from(c))
        } else {
            out.push_str(&format!("%{c:02X}"))
        }
    }
    out
}

pub fn paths(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![root.to_owned()];
    let mut visited = 0;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if visited >= 50000 || out.len() >= 4000 {
                out.sort();
                return out;
            }
            visited += 1;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || matches!(&*name, "submodules" | "third-party" | "node_modules")
            {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(entry.path())
            } else if name.ends_with(".loom") {
                out.push(entry.path())
            }
        }
    }
    out.sort();
    out
}

pub(super) fn outline(doc: &Open) -> Value {
    fn symbol(text: &Text, d: &Declaration, children: Vec<Value>) -> Value {
        let name = if d.kind == Kind::Handler {
            format!("on {}", d.name)
        } else {
            d.name.clone()
        };
        let mut v = object([
            ("name", Value::string(&name)),
            ("kind", Value::Int(d.kind.symbol())),
            ("range", range(text, d.extent.start, d.extent.end)),
            ("selectionRange", range(text, d.range.start, d.range.end)),
        ]);
        if !children.is_empty()
            && let Value::Record(r) = &mut v
        {
            r.set("children", Value::list(children))
        }
        v
    }
    let mut groups: Vec<(&Declaration, Vec<Value>)> = Vec::new();
    for d in &doc.names().declarations {
        if d.depth == 0 {
            groups.push((d, vec![]))
        } else if matches!(
            d.kind,
            Kind::Component | Kind::Function | Kind::State | Kind::Constant
        ) && let Some((parent, children)) = groups.last_mut()
            && parent.extent.contains(&d.range.start)
        {
            children.push(symbol(&doc.text, d, vec![]))
        }
    }
    Value::list(
        groups
            .into_iter()
            .map(|(d, c)| symbol(&doc.text, d, c))
            .collect(),
    )
}

pub(super) struct ByPath<'a> {
    rest: RefCell<btree_map::Iter<'a, String, Rc<Open>>>,
    known: RefCell<HashMap<PathBuf, (&'a String, &'a Rc<Open>)>>,
}

impl<'a> ByPath<'a> {
    pub fn new(docs: &'a BTreeMap<String, Rc<Open>>) -> Self {
        Self {
            rest: RefCell::new(docs.iter()),
            known: RefCell::default(),
        }
    }
    pub(super) fn profile_module(&self, path: &Path) -> Result<String, String> {
        if let Some((_, doc)) = self.find(path) {
            return Ok(doc.text.source().into());
        }
        let resolved = path
            .canonicalize()
            .map_err(|e| files::read_error(path, e))?;
        if resolved != path {
            return Err("profile module path has changed".into());
        }
        crate::profile::module_source(path)
    }

    pub(super) fn unsaved_module(
        &self,
        root: &Path,
        name: &str,
        from: &Path,
    ) -> Option<(PathBuf, &'a str, &'a Rc<Open>)> {
        if name.len() > 512
            || !super::completion::relative_module_path(name)
            || name.contains('\\')
            || name.bytes().any(|b| b < 32)
        {
            return None;
        }
        let directory = from.parent()?.canonicalize().ok()?;
        if !directory.starts_with(root) {
            return None;
        }
        let path = directory.join(name);
        let target = path.parent()?.canonicalize().ok()?.join(path.file_name()?);
        if !target.starts_with(root)
            || !target
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return None;
        }
        let (uri, open) = self.find(&target)?;
        (open.text.as_str().len() <= 1 << 20).then_some((target, uri, open))
    }

    pub fn find(&self, path: &Path) -> Option<(&'a String, &'a Rc<Open>)> {
        let mut known = self.known.borrow_mut();
        if let Some(doc) = known.get(path) {
            return Some(*doc);
        }
        self.rest.borrow_mut().find_map(|doc| {
            let resolved = file(doc.0)?;
            let is_wanted = resolved == path;
            known.entry(resolved).or_insert(doc);
            is_wanted.then_some(doc)
        })
    }
}

#[derive(Clone)]
struct Document {
    uri: String,
    path: Option<PathBuf>,
    open: Rc<Open>,
}

type PreludeOf<'a> = dyn Fn(Option<&Path>) -> Option<(String, Rc<Open>)> + 'a;

#[derive(Eq, Hash, PartialEq)]
enum Source {
    File(PathBuf),
    Import(PathBuf, String),
    Prelude(Option<PathBuf>),
}

pub(super) struct Navigation<'a> {
    docs: &'a BTreeMap<String, Rc<Open>>,
    by_path: ByPath<'a>,
    module_paths: &'a BTreeMap<String, PathBuf>,
    cached: RefCell<HashMap<Source, Option<Rc<Document>>>>,
    prelude: &'a PreludeOf<'a>,
}

impl<'a> Navigation<'a> {
    pub fn new(
        docs: &'a BTreeMap<String, Rc<Open>>,
        prelude: &'a PreludeOf<'a>,
        module_paths: &'a BTreeMap<String, PathBuf>,
    ) -> Self {
        Self {
            docs,
            by_path: ByPath::new(docs),
            module_paths,
            cached: RefCell::new(HashMap::new()),
            prelude,
        }
    }
    fn opened(&self, uri: &str) -> Option<Document> {
        Some(Document {
            uri: uri.into(),
            path: file(uri),
            open: self.docs.get(uri)?.clone(),
        })
    }
    fn lookup(
        &self,
        key: Source,
        load: impl FnOnce() -> Option<Rc<Document>>,
    ) -> Option<Rc<Document>> {
        if let Some(found) = self.cached.borrow().get(&key) {
            return found.clone();
        }
        let found = load();
        if found.is_some() || !matches!(key, Source::File(_)) {
            self.cached.borrow_mut().insert(key, found.clone());
        }
        found
    }
    fn module(&self, path: &str, importer: Option<&Path>) -> Option<Rc<Document>> {
        if let Some(target) = self.module_paths.get(path) {
            return self.document(target.clone(), || self.by_path.profile_module(target).ok());
        }
        let from = importer?;
        let key = Source::Import(from.parent()?.to_owned(), path.into());
        self.lookup(key, || self.relative(path, from))
    }
    fn relative(&self, path: &str, from: &Path) -> Option<Rc<Document>> {
        let root = files::module_root(from);
        let Ok(target) = from.parent()?.join(path).canonicalize() else {
            let (target, uri, open) = self.by_path.unsaved_module(root, path, from)?;
            return Some(Rc::new(Document {
                uri: uri.into(),
                path: Some(target),
                open: open.clone(),
            }));
        };
        if !target.starts_with(root) || target == root {
            return None;
        }
        self.document(target, || {
            files::module(root, path, from.to_str())
                .ok()
                .map(|m| m.text)
        })
    }
    fn document(
        &self,
        target: PathBuf,
        read: impl FnOnce() -> Option<String>,
    ) -> Option<Rc<Document>> {
        self.lookup(Source::File(target.clone()), || {
            let source = read()?;
            let (uri, open) = match self.by_path.find(&target) {
                Some((uri, open)) => (uri.clone(), open.clone()),
                None => (uri(&target), Rc::new(Open::saved(source))),
            };
            Some(Rc::new(Document {
                uri,
                path: Some(target),
                open,
            }))
        })
    }
    fn place(&self, doc: &Document, r: &Reference) -> Option<(Document, Declaration)> {
        let names = doc.open.names();
        if matches!(
            r.qualification,
            Qualification::Event | Qualification::EventTarget
        ) {
            return names.resolve(r).map(|d| (doc.clone(), d.clone()));
        }
        let (r, member) = if r.owner.is_some() {
            let at = names
                .references
                .partition_point(|base| base.range.start < r.range.start);
            (&names.references[at.checked_sub(1)?], Some(r))
        } else {
            (r, None)
        };
        let shadowed = r.annotation.is_some_and(|a| a != Annotation::Declared)
            && self.open_modules(doc).any(|m| {
                m.open
                    .names()
                    .named("jsonDecode")
                    .any(|d| d.depth == 0 && d.kind == Kind::Function)
            });
        if shadowed && r.annotation == Some(Annotation::DecodeInput) {
            return None;
        }
        let type_annotation = r.annotation.is_some() && !shadowed;
        let local = names.binding(r, type_annotation).and_then(|d| {
            if d.range == r.range || names.imports.is_empty() {
                return Some(d);
            }
            let ordinary = if d.kind == Kind::Import {
                names.exported(r)
            } else {
                Some(d)
            };
            if r.qualification == Qualification::Bare {
                return ordinary;
            }
            let alias = names.named(&r.name).find(|d| d.kind == Kind::Import);
            let Some(alias) = alias else { return ordinary };
            if r.qualification != Qualification::Call
                && let Some(value) = ordinary
                && value.kind.is_value()
                && !(r.qualification == Qualification::ViewOrType
                    && !shadowed
                    && self.is_view_or_type(doc, r))
            {
                return Some(value);
            }
            Some(alias)
        });
        if let Some(member) = member {
            if local?.kind != Kind::Import {
                return None;
            }
            return self.imported(doc, r, member, type_annotation);
        }
        if let Some(d) = local {
            return Some((doc.clone(), d.clone()));
        }
        self.open_modules(doc)
            .find_map(|m| Self::exported(&m, r, type_annotation))
    }
    fn open_modules<'b>(&'b self, doc: &'b Document) -> impl Iterator<Item = Rc<Document>> + 'b {
        let imports = doc
            .open
            .names()
            .imports
            .iter()
            .filter(|i| i.alias.is_none())
            .filter_map(|i| self.module(&i.path, doc.path.as_deref()));
        let prelude = std::iter::once_with(|| {
            self.lookup(Source::Prelude(doc.path.clone()), || {
                let (uri, open) = (self.prelude)(doc.path.as_deref())?;
                Some(Rc::new(Document {
                    uri,
                    path: None,
                    open,
                }))
            })
        });
        imports.chain(prelude.flatten())
    }
    fn labelled(
        &self,
        doc: &Document,
        call: &Reference,
        label: &Reference,
    ) -> Option<(Document, Declaration)> {
        let (target, owner) = self.place(doc, call)?;
        if !matches!(owner.kind, Kind::Component | Kind::Function) {
            return None;
        }
        let d = target.open.names().parameter(&owner, &label.name)?.clone();
        Some((target, d))
    }
    fn at(&self, doc: &Document, offset: usize) -> Option<(Document, Declaration)> {
        let names = doc.open.names();
        if let Some(r) = names.at(offset) {
            return self.place(doc, r);
        }
        let (callee, label) = names.label_at(offset)?;
        self.labelled(doc, names.call_at(*callee)?, label)
    }
    fn imported(
        &self,
        doc: &Document,
        alias: &Reference,
        member: &Reference,
        type_annotation: bool,
    ) -> Option<(Document, Declaration)> {
        let import = doc
            .open
            .names()
            .imports
            .iter()
            .find(|i| i.alias.as_deref().is_some_and(|a| equal(a, &alias.name)))?;
        let module = self.module(&import.path, doc.path.as_deref())?;
        Self::exported(&module, member, type_annotation)
    }
    fn is_view_or_type(&self, doc: &Document, alias: &Reference) -> bool {
        let refs = &doc.open.names().references;
        let next = refs.partition_point(|r| r.range.start < alias.range.end);
        refs.get(next)
            .filter(|r| r.owner.as_ref() == Some(&alias.name))
            .and_then(|member| self.imported(doc, alias, member, member.annotation.is_some()))
            .is_some_and(|(_, d)| matches!(d.kind, Kind::Component | Kind::Type | Kind::Enum))
    }
    fn exported(
        doc: &Document,
        r: &Reference,
        type_annotation: bool,
    ) -> Option<(Document, Declaration)> {
        let d = doc.open.names().exported_for(r, type_annotation)?.clone();
        Some((doc.clone(), d))
    }
    fn location(doc: &Document, r: &std::ops::Range<usize>) -> Value {
        object([
            ("uri", Value::string(&doc.uri)),
            ("range", range(&doc.open.text, r.start, r.end)),
        ])
    }
    pub fn definition(&self, u: &str, offset: usize) -> Option<Value> {
        let doc = self.opened(u)?;
        let names = doc.open.names();
        if let Some(i) = names.import_at(offset) {
            return self
                .module(&i.path, doc.path.as_deref())
                .map(|m| Self::location(&m, &(0..0)));
        }
        let (target, d) = self.place(&doc, names.at(offset)?)?;
        if d.kind == Kind::Import
            && let Some(i) = target
                .open
                .names()
                .imports
                .iter()
                .find(|i| i.alias.as_ref() == Some(&d.name))
            && let Some(m) = self.module(&i.path, target.path.as_deref())
        {
            return Some(Self::location(&m, &(0..0)));
        }
        Some(Self::location(&target, &d.range))
    }
    pub fn references(&self, u: &str, offset: usize, include: bool) -> Option<Value> {
        const LIMIT: usize = 5000;
        let doc = self.opened(u)?;
        let (target, d) = self.at(&doc, offset)?;
        let owner = target
            .open
            .names()
            .parameters
            .get(&d.range.start)
            .and_then(|at| {
                let all = &target.open.names().declarations;
                all.iter().find(|o| o.range.start == *at && o.depth == 0)
            });
        let scoped = matches!(d.kind, Kind::Local | Kind::Parameter | Kind::TypeParameter);
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |other: &Document| {
            if !seen.insert(other.uri.clone()) {
                return false;
            }
            let room = LIMIT - out.len();
            let names = other.open.names();
            let same = |found: Option<(Document, Declaration)>| {
                found.is_some_and(|(p, found)| p.uri == target.uri && found == d)
            };
            let candidates = if !scoped {
                &names.references[..]
            } else if other.uri == target.uri {
                names.references_in_scope(&d)
            } else {
                &[]
            };
            let uses = candidates
                .iter()
                .filter(|r| equal(&r.name, &d.name))
                .filter(|r| include || other.uri != target.uri || r.range != d.range)
                .filter(|r| same(self.place(other, r)))
                .take(room)
                .map(|r| &r.range);
            let labels = names
                .labels
                .iter()
                .filter_map(|(callee, label)| {
                    let owner = owner?;
                    if !equal(&label.name, &d.name) {
                        return None;
                    }
                    let call = names.call_at(*callee)?;
                    (equal(&call.name, &owner.name) && same(self.labelled(other, call, label)))
                        .then_some(&label.range)
                })
                .take(room);
            let mut found: Vec<_> = uses.chain(labels).collect();
            found.sort_by_key(|r| r.start);
            out.extend(
                found
                    .into_iter()
                    .take(room)
                    .map(|r| Self::location(other, r)),
            );
            out.len() == LIMIT
        };
        if add(&target) {
            return Some(Value::list(out));
        }
        let shared = owner.or((d.depth == 0).then_some(&d));
        if let Some(shared) = shared.filter(|s| !matches!(s.kind, Kind::Import | Kind::Handler)) {
            let name = canonical(&shared.name);
            let ascii = name.is_ascii();
            let literal = name
                .split(|c| !letter_has_one_spelling(c))
                .max_by_key(|s| s.len())
                .unwrap_or_default();
            let mentions = |source: &str| {
                source.contains(literal)
                    && (literal.len() == name.len()
                        || source.contains(name.as_ref())
                        || (!ascii || source.contains('\u{212a}'))
                            && canonical(source).contains(name.as_ref()))
            };
            for (u, open) in self.docs {
                if mentions(open.text.as_str()) && add(&self.opened(u).unwrap()) {
                    return Some(Value::list(out));
                }
            }
            if let Some(file) = doc.path.as_deref() {
                let root = files::module_root(file);
                for path in paths(root) {
                    let Ok(relative) = path.strip_prefix(root) else {
                        continue;
                    };
                    let Ok(s) = files::module(root, &relative.to_string_lossy(), None) else {
                        continue;
                    };
                    if !mentions(&s.text) || self.by_path.find(Path::new(&s.id)).is_some() {
                        continue;
                    }
                    let other = Document {
                        uri: uri(Path::new(&s.id)),
                        path: Some(s.id.into()),
                        open: Rc::new(Open::saved(s.text)),
                    };
                    if add(&other) {
                        break;
                    }
                }
            }
        }
        Some(Value::list(out))
    }
}

#[test]
fn references_look_up_the_prelude_once_per_page_even_when_absent() {
    let page = "untitled:page";
    let other = uri(&std::env::temp_dir().join("other.loom"));
    let source = "Badge(title: \"a\")\nBadge(title: \"b\")";
    let opened = || Rc::new(Open::saved(source.into()));
    let docs = BTreeMap::from([(page.into(), opened()), (other, opened())]);
    let badge = Rc::new(Open::saved("component Badge(title) { Text(title) }".into()));
    let calls = std::cell::Cell::new(0);
    let prelude = |path: Option<&Path>| {
        calls.set(calls.get() + 1);
        path.is_none()
            .then(|| ("untitled:prelude".into(), badge.clone()))
    };
    for (offset, expected) in [(1, 3), (7, 4)] {
        calls.set(0);
        let modules = BTreeMap::new();
        let nav = Navigation::new(&docs, &prelude, &modules);
        let answer = nav.references(page, offset, true).unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(answer.as_list().unwrap().len(), expected);
    }
}

#[cfg(unix)]
#[test]
fn one_answer_resolves_each_path_once() {
    let folder = std::env::temp_dir().join(format!("loom-tools-by-path-{}", std::process::id()));
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let link = folder.join("page.loom");
    let turn = |target| {
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(folder.join(target), &link).unwrap()
    };
    fs::write(folder.join("one.loom"), "").unwrap();
    fs::write(folder.join("two.loom"), "").unwrap();
    let docs = BTreeMap::from([(uri(&link), Rc::new(Open::saved(String::new())))]);
    let finds = |answer: &ByPath, name| answer.find(&folder.join(name)).is_some();
    turn("one.loom");
    let answer = ByPath::new(&docs);
    assert!(finds(&answer, "one.loom"));
    turn("two.loom");
    assert!(finds(&answer, "one.loom") && !finds(&answer, "two.loom"));
    let next = ByPath::new(&docs);
    assert!(finds(&next, "two.loom") && !finds(&next, "one.loom"));

    let modules = BTreeMap::new();
    let from = folder.join("caller.loom");
    let nav = Navigation::new(&docs, &|_| None, &modules);
    let direct = nav.module("./two.loom", Some(&from)).unwrap();
    let linked = nav.module("./page.loom", Some(&from)).unwrap();
    assert!(Rc::ptr_eq(&direct, &linked));
    turn("one.loom");
    let again = nav.module("./page.loom", Some(&from)).unwrap();
    assert!(Rc::ptr_eq(&linked, &again));
    let next = Navigation::new(&docs, &|_| None, &modules);
    let moved = next.module("./page.loom", Some(&from)).unwrap();
    assert_eq!(moved.path, Some(folder.join("one.loom")));
    fs::remove_dir_all(folder).unwrap()
}
