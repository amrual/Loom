#[cfg(test)]
mod tests;

const RING: usize = 1024;
const NONE: u32 = u32::MAX;
const NOTHING: u128 = u128::MAX;

#[derive(Clone, Copy)]
struct Waiting {
    score: f32,
    cost: f32,
    node: u32,
    next: u32,
}

pub(crate) struct BucketQueue {
    held: u128,
    sorted: Vec<u128>,
    late: Vec<u128>,
    overflow: Vec<u128>,
    far: Vec<Waiting>,
    free: u32,
    heads: Vec<u32>,
    waiting: usize,
    current: u32,
    per_unit: f32,
}

impl Default for BucketQueue {
    fn default() -> Self {
        Self {
            held: NOTHING,
            sorted: Vec::new(),
            late: Vec::new(),
            overflow: Vec::new(),
            far: Vec::new(),
            free: NONE,
            heads: vec![NONE; RING],
            waiting: 0,
            current: 0,
            per_unit: 0.0,
        }
    }
}

fn key(node: u32, score: f32, cost: f32) -> u128 {
    u128::from(score.to_bits()) << 64 | u128::from(!cost.to_bits()) << 32 | u128::from(node)
}

impl BucketQueue {
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.sorted.capacity()
            + self.late.capacity()
            + self.overflow.capacity()
            + self.far.capacity()
            + self.heads.capacity()
    }

    pub(crate) fn start(&mut self, score: f32, per_unit: f32) {
        self.held = NOTHING;
        self.sorted.clear();
        self.late.clear();
        self.overflow.clear();
        if self.waiting > 0 {
            if self.far.len() < RING / 16 {
                for item in &self.far {
                    self.heads[(item.score * self.per_unit) as usize % RING] = NONE;
                }
            } else {
                self.heads.fill(NONE);
            }
            self.waiting = 0;
        }
        self.far.clear();
        self.free = NONE;
        self.current = (score * per_unit) as u32;
        self.per_unit = per_unit;
    }

    #[inline]
    pub(crate) fn push(&mut self, node: u32, score: f32, cost: f32, per_unit: f32) {
        let bucket = (score * per_unit) as u32;
        if bucket <= self.current {
            let entry = key(node, score, cost);
            let worse = entry.max(self.held);
            self.held = entry.min(self.held);
            if worse != NOTHING {
                self.late.push(worse);
                rise(&mut self.late);
            }
            return;
        }
        if bucket - self.current >= RING as u32 {
            self.overflow.push(key(node, score, cost));
            rise(&mut self.overflow);
            return;
        }
        let head = &mut self.heads[bucket as usize % RING];
        let item = Waiting { score, cost, node, next: *head };
        if let Some(slot) = self.far.get_mut(self.free as usize) {
            *head = self.free;
            self.free = slot.next;
            *slot = item;
        } else {
            *head = self.far.len() as u32;
            self.far.push(item);
        }
        self.waiting += 1;
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<(u32, f32)> {
        if self.held == NOTHING && self.sorted.is_empty() && self.late.is_empty() {
            self.advance()?;
        }
        let sorted = self.sorted.last().copied().unwrap_or(NOTHING);
        let late = self.late.first().copied().unwrap_or(NOTHING);
        let first = self.held.min(sorted).min(late);
        if first == self.held {
            self.held = NOTHING;
        } else if first == sorted {
            self.sorted.pop();
        } else {
            pop_min(&mut self.late);
        }
        Some((first as u32, f32::from_bits(!((first >> 32) as u32))))
    }

    fn overflow_bucket(&self) -> Option<u32> {
        self.overflow
            .first()
            .map(|&entry| (f32::from_bits((entry >> 64) as u32) * self.per_unit) as u32)
    }

    fn advance(&mut self) -> Option<()> {
        let next_overflow = self.overflow_bucket();
        if self.waiting == 0 {
            self.current = next_overflow?;
        } else {
            loop {
                self.current += 1;
                if self.heads[self.current as usize % RING] != NONE
                    || next_overflow.is_some_and(|bucket| bucket <= self.current)
                {
                    break;
                }
            }
        }
        let head = &mut self.heads[self.current as usize % RING];
        let mut index = std::mem::replace(head, NONE);
        while let Some(slot) = self.far.get_mut(index as usize) {
            self.sorted.push(key(slot.node, slot.score, slot.cost));
            let next = std::mem::replace(&mut slot.next, self.free);
            self.free = index;
            index = next;
        }
        self.waiting -= self.sorted.len();
        while self.overflow_bucket().is_some_and(|bucket| bucket <= self.current) {
            if let Some(entry) = pop_min(&mut self.overflow) {
                self.sorted.push(entry);
            }
        }
        self.sorted.sort_unstable_by(|a, b| b.cmp(a));
        Some(())
    }
}

fn pop_min(entries: &mut Vec<u128>) -> Option<u128> {
    if entries.is_empty() {
        return None;
    }
    let first = entries[0];
    let last = entries.pop()?;
    if let Some(top) = entries.first_mut() {
        *top = last;
        sink(entries);
    }
    Some(first)
}

fn rise(entries: &mut [u128]) {
    let mut index = entries.len() - 1;
    let item = entries[index];
    while index > 0 {
        let parent = (index - 1) / 2;
        if item >= entries[parent] {
            break;
        }
        entries[index] = entries[parent];
        index = parent;
    }
    entries[index] = item;
}

fn sink(entries: &mut [u128]) {
    let item = entries[0];
    let mut index = 0;
    loop {
        let mut child = index * 2 + 1;
        if child >= entries.len() {
            break;
        }
        child += usize::from(child + 1 < entries.len() && entries[child + 1] < entries[child]);
        if entries[child] >= item {
            break;
        }
        entries[index] = entries[child];
        index = child;
    }
    entries[index] = item;
}
