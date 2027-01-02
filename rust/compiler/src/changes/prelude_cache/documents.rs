use super::{BTreeMap, BTreeSet, Entry};

const PREWARMED_CHILDREN: usize = 4;

struct Document {
    id: String,
    key: String,
    cost: usize,
}

pub struct Documents {
    pub max_count: usize,
    pub max_cost: usize,
    retained: Vec<Document>,
    prewarming: BTreeSet<String>,
    settled: BTreeSet<String>,
    pub scans: usize,
}

impl Default for Documents {
    fn default() -> Self {
        Self {
            max_count: 16,
            max_cost: 3 << 20,
            retained: Vec::new(),
            prewarming: BTreeSet::new(),
            settled: BTreeSet::new(),
            scans: 0,
        }
    }
}

#[derive(Default)]
pub struct Retention {
    pub keep: bool,
    pub removed: Vec<String>,
}

impl Documents {
    pub fn count(&self) -> usize {
        self.retained.len()
    }

    pub fn cost(&self) -> usize {
        self.retained.iter().map(|item| item.cost).sum()
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.retained.iter().rposition(|item| item.id == id)
    }

    pub fn contains(&self, id: &str, key: &str) -> bool {
        self.position(id).is_some_and(|index| self.retained[index].key == key)
    }

    pub fn open(&mut self, id: &str, key: &str) -> bool {
        let Some(index) = self.position(id).filter(|&i| self.retained[i].key == key) else {
            return false;
        };
        if index + 1 != self.count() {
            let item = self.retained.remove(index);
            self.retained.push(item);
        }
        true
    }

    pub fn keep(&mut self, id: &str, key: &str, cost: usize, child: bool) -> Retention {
        let mut result = Retention::default();
        if self.contains(id, key) {
            return result;
        }
        if child && (self.count() >= self.max_count || self.cost().saturating_add(cost) > self.max_cost) {
            return result;
        }
        if self.remove(id) {
            result.removed.push(id.into());
        }
        if self.max_count == 0 || cost > self.max_cost {
            return result;
        }
        let mut room = self.max_cost - cost;
        let mut keep = 0;
        for item in self.retained.iter().rev().take(self.max_count - 1) {
            if item.cost > room {
                break;
            }
            room -= item.cost;
            keep += 1;
        }
        if keep < self.count() {
            self.invalidate();
            result.removed.extend(self.retained.drain(..self.retained.len() - keep).map(|item| item.id));
        }
        self.retained.push(Document { id: id.into(), key: key.into(), cost });
        result.keep = true;
        result
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let Some(index) = self.position(id) else { return false };
        self.retained.remove(index);
        self.invalidate();
        true
    }

    pub fn purge(&mut self) {
        self.retained.clear();
        self.invalidate();
    }

    pub fn invalidate(&mut self) {
        self.settled.clear();
    }

    pub fn settled(&self, id: &str, same_document: bool) -> bool {
        same_document && self.settled.contains(id)
    }

    pub fn children(&mut self, id: &str, names: &[String], entries: &BTreeMap<String, Entry>) -> Vec<String> {
        self.scans += 1;
        let wanted: Vec<_> = names
            .iter()
            .filter(|child| {
                *child != id
                    && !self.prewarming.contains(*child)
                    && entries
                        .get(*child)
                        .is_some_and(|entry| entry.has_document() && !self.contains(child, &entry.key))
            })
            .take(PREWARMED_CHILDREN)
            .cloned()
            .collect();
        if wanted.is_empty() || self.count() + wanted.len() > self.max_count {
            self.settled.insert(id.into());
            return Vec::new();
        }
        self.prewarming.extend(wanted.iter().cloned());
        wanted
    }

    pub fn finished(&mut self, id: &str) {
        self.prewarming.remove(id);
    }
}
