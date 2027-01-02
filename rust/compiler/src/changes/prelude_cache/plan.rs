use super::{Arc, BTreeMap, BTreeSet, Compiled, Entry, PreludeCache, StoredCopy, Table, documents::Documents};
use std::collections::VecDeque;

pub const MAX_RETRIES: usize = 3;
const BATCH: usize = 8;
const DECODED_COST_FACTOR: usize = 2;
const STASHED_TABLES: usize = 3;

pub type Ids = BTreeSet<String>;
pub type Served = BTreeMap<String, String>;

impl Table {
    pub fn empty(prelude: &str, components: &str) -> Self {
        Self {
            prelude: prelude.into(),
            components: components.into(),
            entries: BTreeMap::new(),
            ineligible: Ids::new(),
        }
    }

    fn matches(&self, key: &str, path: &str) -> bool {
        self.prelude == key && self.components == path
    }

    fn record(&mut self, id: &str, entry: Option<Entry>) {
        if let Some(entry) = entry {
            self.ineligible.remove(id);
            self.entries.insert(id.into(), entry);
        } else {
            self.entries.remove(id);
            self.ineligible.insert(id.into());
        }
    }

    fn missing(&self, open: &Served) -> Ids {
        open.iter()
            .filter(|(id, served)| match self.entries.get(*id) {
                Some(entry) => entry.served_key != **served,
                None => !self.ineligible.contains(*id),
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Summary {
    pub screens: usize,
    pub compiled: usize,
    pub cached: usize,
    pub failed: usize,
    pub skipped: usize,
    pub unaffected: usize,
    pub transient: Ids,
}

pub enum ResultKind {
    Skipped,
    Failed(String),
    Unaffected,
    Cached(Entry),
    Compiled(Entry),
}

#[derive(Default)]
pub struct Delivery {
    pub notify: bool,
    pub prewarm: bool,
    pub repaired_only: bool,
    pub drop: bool,
}

#[derive(Debug, PartialEq)]
pub enum Status<'a> {
    Inactive,
    Waiting,
    Unavailable,
    Changed,
    Failure(&'a str),
    Served,
    Document(&'a str),
}

pub struct Job {
    pub key: String,
    pub folder: String,
    pub modules: BTreeMap<String, String>,
    retries: usize,
}

impl Job {
    pub fn module(&mut self, path: &str, hash: String) {
        let relative = path.strip_prefix(&self.folder).unwrap_or(path);
        self.modules.insert(relative.into(), hash);
    }

    pub fn store(self, cache: &PreludeCache, id: &str, compiled: Compiled, bytes: &[u8]) -> Entry {
        let entry = Entry { key: self.key, served_key: String::new(), compiled };
        let mut copy = StoredCopy { entry, modules: self.modules };
        let stored = cache.store(id, &copy, bytes);
        if let Compiled::Memory(_) = copy.entry.compiled {
            copy.entry.compiled = if stored { Compiled::File } else { Compiled::Memory(Arc::new(bytes.to_vec())) };
        }
        copy.entry
    }
}

pub struct Pass {
    pub generation: usize,
    pub wanted: Option<Ids>,
    seed: Option<Arc<Table>>,
    open: Ids,
    first: VecDeque<usize>,
    later: VecDeque<(usize, String)>,
    queued: BTreeMap<String, usize>,
    batch: usize,
    jobs: BTreeMap<usize, Job>,
    pub summary: Summary,
    pub disk: Arc<PreludeCache>,
}

impl Pass {
    fn new(generation: usize, wanted: Option<Ids>, seed: Option<Arc<Table>>, disk: Arc<PreludeCache>) -> Self {
        Self {
            generation,
            wanted,
            seed,
            disk,
            open: Ids::new(),
            first: VecDeque::new(),
            later: VecDeque::new(),
            queued: BTreeMap::new(),
            batch: 0,
            jobs: BTreeMap::new(),
            summary: Summary::default(),
        }
    }

    pub fn list(&mut self, screens: &[String], open: Ids) {
        self.open = open;
        let mut missing = self.seed.as_ref().and_then(|_| self.wanted.clone()).unwrap_or_default();
        for (index, id) in screens.iter().enumerate() {
            if self.wanted.as_ref().is_some_and(|wanted| !wanted.contains(id)) {
                continue;
            }
            missing.remove(id);
            self.summary.screens += 1;
            if self.seed.is_some() || self.open.contains(id) {
                self.first.push_back(index);
            } else {
                self.later.push_back((index, id.clone()));
                if self.wanted.is_none() {
                    self.queued.insert(id.clone(), index);
                }
            }
        }
        if let Some(seed) = &mut self.seed {
            for id in missing {
                Arc::make_mut(seed).record(&id, None);
            }
        }
    }

    pub fn next_item(&mut self) -> Option<usize> {
        if let Some(index) = self.first.pop_front() {
            return Some(index);
        }
        while self.batch > 0 {
            self.batch -= 1;
            let (index, id) = self.later.pop_front()?;
            if self.wanted.is_some() {
                return Some(index);
            }
            if let Some(index) = self.queued.remove(&id) {
                return Some(index);
            }
        }
        None
    }

    pub fn compile(&mut self, index: usize, key: String, folder: &str) {
        let retries = self.jobs.get(&index).map_or(0, |job| job.retries);
        self.jobs.insert(index, Job { key, folder: folder.into(), modules: BTreeMap::new(), retries });
    }

    pub fn transient(&mut self, index: usize, id: &str) -> bool {
        if let Some(job) = self.jobs.get_mut(&index) {
            if self.seed.is_some() && job.retries < MAX_RETRIES {
                job.retries += 1;
                return true;
            }
            self.jobs.remove(&index);
            self.summary.transient.insert(id.into());
        }
        false
    }

    pub fn module(&mut self, index: usize, path: &str, hash: String) -> Option<()> {
        self.jobs.get_mut(&index)?.module(path, hash);
        Some(())
    }

    pub fn take_job(&mut self, index: usize) -> Option<Job> {
        self.jobs.remove(&index)
    }
}

struct Switch {
    open: Ids,
    table: Arc<Table>,
}

#[derive(Default)]
pub struct Plan {
    pub disk: Option<Arc<PreludeCache>>,
    pub generation: usize,
    pub current: Option<Arc<Table>>,
    pub documents: Documents,
    pub stashed: Vec<Arc<Table>>,
    staged: Option<Arc<Table>>,
    switches: BTreeMap<usize, Switch>,
    passes: BTreeMap<usize, Pass>,
    queue: Option<usize>,
    serial: usize,
    sources_unavailable: bool,
    retries: usize,
    rewarming: Ids,
    unreadable: Ids,
    pub compiles: usize,
}

impl Plan {
    pub fn retained_screens(&self) -> usize {
        self.current.as_ref().map_or(0, |t| t.entries.len() + t.ineligible.len()) + self.rewarming.len()
    }

    fn known(&self, key: &str, path: &str) -> Option<&Arc<Table>> {
        self.current.iter().chain(&self.stashed).find(|t| t.matches(key, path))
    }

    fn stash(&mut self, table: Arc<Table>) {
        self.stashed.retain(|t| !t.matches(&table.prelude, &table.components));
        if !table.entries.is_empty() || !table.ineligible.is_empty() {
            self.stashed.insert(0, table);
            self.stashed.truncate(STASHED_TABLES);
        }
    }

    pub fn clear(&mut self, notify: bool) -> Ids {
        let mut previous = Ids::new();
        if let Some(table) = self.current.take() {
            if notify {
                previous.extend(table.entries.keys().cloned());
            }
            if !table.entries.is_empty() || !table.ineligible.is_empty() {
                self.stash(table);
            }
        }
        self.rewarming.clear();
        self.queue = None;
        self.retries = 0;
        self.documents.purge();
        self.generation += 1;
        previous
    }

    pub fn restore(&mut self, key: &str, path: &str) -> bool {
        let stashed = self.stashed.iter().position(|t| t.matches(key, path)).map(|i| self.stashed.remove(i));
        self.current = self.staged.as_ref().filter(|t| t.matches(key, path)).cloned().or(stashed);
        self.documents.invalidate();
        self.current.is_some()
    }

    pub fn begin(&mut self, key: &str, path: &str, mut ids: Option<Ids>) -> Option<(usize, bool, Ids)> {
        let disk = self.disk.clone()?;
        let changed = !self.current.as_ref().is_some_and(|t| t.matches(key, path));
        let mut restored = Ids::new();
        if changed {
            self.clear(false);
            ids = None;
            if self.restore(key, path) {
                restored.extend(self.current.as_ref()?.entries.keys().cloned());
            } else {
                self.current = Some(Arc::new(Table::empty(key, path)));
            }
        }
        self.serial += 1;
        self.passes.insert(self.serial, Pass::new(self.generation, ids, None, disk));
        Some((self.serial, changed, restored))
    }

    pub fn prepared(&self, key: &str, path: &str, open: &Served) -> bool {
        open.is_empty() || self.known(key, path).is_some_and(|t| t.missing(open).is_empty())
    }

    pub fn prepare(&mut self, key: &str, path: &str, open: &Served) -> Option<usize> {
        let seed = self.known(key, path).cloned().unwrap_or_else(|| Arc::new(Table::empty(key, path)));
        let wanted = seed.missing(open);
        if wanted.is_empty() {
            return None;
        }
        self.serial += 1;
        self.passes.insert(self.serial, Pass::new(0, Some(wanted), Some(seed), self.disk.clone()?));
        Some(self.serial)
    }

    pub fn merge(&mut self, pass: usize) -> Option<Ids> {
        let pass = self.passes.remove(&pass)?;
        let seed = pass.seed?;
        let (key, path) = (&seed.prelude, &seed.components);
        let mut added = Ids::new();
        if let Some(current) = self.current.as_mut().filter(|t| t.matches(key, path)) {
            for (id, entry) in &seed.entries {
                if !current.entries.contains_key(id) && !current.ineligible.contains(id) {
                    Arc::make_mut(current).record(id, Some(entry.clone()));
                    added.insert(id.clone());
                }
            }
        } else if let Some(mut combined) = self.known(key, path).cloned() {
            for id in pass.wanted? {
                if seed.entries.contains_key(&id) || seed.ineligible.contains(&id) {
                    Arc::make_mut(&mut combined).record(&id, seed.entries.get(&id).cloned());
                }
            }
            self.stash(combined);
        } else {
            self.stash(seed);
        }
        Some(added)
    }

    pub fn stage(&mut self, key: &str, path: &str, open: Served) -> Option<(usize, Ids)> {
        if !self.prepared(key, path, &open) {
            return None;
        }
        let table = self.known(key, path).cloned().unwrap_or_else(|| Arc::new(Table::empty(key, path)));
        let open: Ids = open.into_keys().collect();
        let decode =
            open.iter().filter(|id| table.entries.get(*id).is_some_and(Entry::has_document)).cloned().collect();
        self.serial += 1;
        self.switches.insert(self.serial, Switch { open, table });
        Some((self.serial, decode))
    }

    pub fn confirm(&mut self, serial: usize, latest: &Served) -> bool {
        let Some(switch) = self.switches.remove(&serial) else { return false };
        if !latest.keys().all(|id| switch.open.contains(id)) || !switch.table.missing(latest).is_empty() {
            return false;
        }
        self.staged = Some(switch.table);
        true
    }

    pub fn cancel_switch(&mut self, serial: usize, broken: bool) {
        if let Some(switch) = self.switches.remove(&serial).filter(|_| broken) {
            self.stashed.retain(|t| !t.matches(&switch.table.prelude, &switch.table.components));
        }
    }

    pub fn unstage(&mut self) {
        self.staged = None;
    }

    pub fn pass(&mut self, serial: usize) -> Option<&mut Pass> {
        self.passes.get_mut(&serial).filter(|p| p.seed.is_some() || p.generation == self.generation)
    }

    pub fn list(&mut self, serial: usize, screens: &[String], open: Ids, limit: usize) -> Option<(bool, usize)> {
        let pass = self.pass(serial)?;
        pass.list(screens, open);
        let workers = pass.first.len().min(limit.max(1));
        let full = pass.wanted.is_none();
        if pass.seed.is_none() {
            self.sources_unavailable = false;
        }
        if full {
            self.queue = Some(serial);
        }
        Some((full, workers))
    }

    pub fn batch(&mut self, serial: usize, limit: usize) -> Option<usize> {
        let pass = self.pass(serial)?;
        if !pass.first.is_empty() {
            return None;
        }
        pass.batch = BATCH.min(pass.later.len());
        let workers = pass.batch.min(limit.max(1));
        if workers == 0 {
            self.close_queue(serial);
        }
        Some(workers)
    }

    pub fn opening(&mut self, id: &str) -> Option<(usize, usize)> {
        let serial = self.queue?;
        Some((serial, self.pass(serial)?.queued.remove(id)?))
    }

    fn close_queue(&mut self, serial: usize) {
        if self.queue == Some(serial) {
            self.queue = None;
        }
    }

    pub fn abandon(&mut self, serial: usize) {
        self.close_queue(serial);
        if let Some(pass) = self.passes.remove(&serial)
            && pass.generation == self.generation
            && pass.seed.is_none()
        {
            self.sources_unavailable = true;
            if let Some(ids) = pass.wanted {
                self.rewarming.retain(|id| !ids.contains(id));
            }
        }
    }

    pub fn complete(&mut self, serial: usize) -> Option<(Summary, bool)> {
        let pass = self.passes.remove(&serial)?;
        if pass.generation != self.generation {
            return None;
        }
        let mut summary = pass.summary;
        if summary.transient.is_empty() {
            self.retries = 0;
        } else if self.retries < MAX_RETRIES {
            self.retries += 1;
        } else {
            summary.transient.clear();
        }
        Some((summary, pass.wanted.is_none()))
    }

    pub fn status(&self, id: &str, served: &str, listing: bool) -> Status<'_> {
        let Some(table) = &self.current else {
            return if self.sources_unavailable { Status::Unavailable } else { Status::Waiting };
        };
        if listing && table.ineligible.contains(id) {
            return Status::Inactive;
        }
        let Some(entry) = table.entries.get(id) else {
            return if self.sources_unavailable { Status::Unavailable } else { Status::Waiting };
        };
        if entry.served_key != served {
            return Status::Changed;
        }
        match &entry.compiled {
            Compiled::Failure(reason) => Status::Failure(reason),
            Compiled::Served => Status::Served,
            _ => Status::Document(&entry.key),
        }
    }

    pub fn rewarm(&mut self, id: &str, unreadable: bool) -> bool {
        if unreadable {
            self.unreadable.insert(id.into());
        }
        self.rewarming.insert(id.into())
    }

    pub fn refuse(&mut self, id: &str) -> bool {
        if self.current.as_ref().is_some_and(|t| t.entries.contains_key(id)) {
            self.forget(id);
            return true;
        }
        false
    }

    fn forget(&mut self, id: &str) {
        self.documents.remove(id);
        if let Some(table) = &mut self.current {
            Arc::make_mut(table).record(id, None);
        }
        self.rewarming.remove(id);
    }

    pub fn record(
        &mut self,
        serial: usize,
        id: &str,
        served: &str,
        outcome: ResultKind,
        rebuilt: bool,
    ) -> Option<Delivery> {
        let pass = self.pass(serial)?;
        let mut result = Delivery::default();
        let entry = match outcome {
            ResultKind::Skipped => {
                pass.summary.skipped += 1;
                None
            }
            ResultKind::Failed(reason) => {
                pass.summary.failed += 1;
                Some(Entry { key: String::new(), served_key: served.into(), compiled: Compiled::Failure(reason) })
            }
            ResultKind::Unaffected => {
                pass.summary.unaffected += 1;
                Some(Entry { key: String::new(), served_key: served.into(), compiled: Compiled::Served })
            }
            ResultKind::Cached(mut entry) => {
                pass.summary.cached += 1;
                entry.served_key = served.into();
                Some(entry)
            }
            ResultKind::Compiled(mut entry) => {
                if matches!(entry.compiled, Compiled::Failure(_)) {
                    pass.summary.failed += 1;
                } else {
                    pass.summary.compiled += 1;
                }
                entry.served_key = served.into();
                Some(entry)
            }
        };
        if let Some(seed) = &mut pass.seed {
            Arc::make_mut(seed).record(id, entry);
            return Some(result);
        }
        let open = pass.open.contains(id);
        let table = self.current.as_mut()?;
        let Some(entry) = entry else {
            result.notify = table.entries.contains_key(id);
            result.drop = true;
            self.forget(id);
            return Some(result);
        };
        self.rewarming.remove(id);
        let repaired = self.unreadable.remove(id);
        let changed = rebuilt || table.entries.get(id) != Some(&entry);
        result.notify = changed || repaired;
        result.repaired_only = repaired && !changed;
        result.prewarm = result.notify && open && entry.has_document();
        if changed {
            self.documents.invalidate();
            if rebuilt || !self.documents.contains(id, &entry.key) {
                result.drop = self.documents.remove(id);
            }
            Arc::make_mut(table).record(id, Some(entry));
        }
        Some(result)
    }

    pub fn document(&self, id: &str, switch: Option<usize>) -> Option<&Entry> {
        let table = match switch {
            Some(serial) => &self.switches.get(&serial)?.table,
            None => self.current.as_ref()?,
        };
        table.entries.get(id).filter(|entry| entry.has_document())
    }

    pub fn keep(&mut self, id: &str, key: &str, size: usize, child: bool) -> Option<super::documents::Retention> {
        if self.document(id, None)?.key != key {
            return None;
        }
        Some(self.documents.keep(id, key, size.checked_mul(DECODED_COST_FACTOR)?, child))
    }

    pub fn children(&mut self, id: &str, names: &[String]) -> Option<Vec<String>> {
        Some(self.documents.children(id, names, &self.current.as_ref()?.entries))
    }
}
