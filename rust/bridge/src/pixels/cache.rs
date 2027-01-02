use std::collections::{HashMap, HashSet};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Policy {
    pub(crate) count: isize,
    pub(crate) bytes: isize,
    pub(crate) volatile: isize,
    pub(crate) idle: f64,
    pub(crate) grace: f64,
    pub(crate) park_after: f64,
    pub(crate) sweep: f64,
}

#[derive(Clone, Copy)]
struct Pressure {
    resident: bool,
    parked: bool,
}

impl Policy {
    pub fn resolved(mut self, automatic: bool) -> Self {
        if automatic {
            self.volatile = self.bytes.saturating_mul(4);
        }
        self
    }

    fn pressure(self, count: isize, cost: isize, parked: isize) -> Pressure {
        Pressure {
            resident: count > self.count || cost > self.bytes,
            parked: parked > self.volatile,
        }
    }

    pub fn over_limit(self, count: isize, cost: isize, parked: isize) -> bool {
        let pressure = self.pressure(count, cost, parked);
        pressure.resident || pressure.parked
    }

    pub fn evictable(self, resident: bool, count: isize, cost: isize, parked: isize) -> bool {
        let pressure = self.pressure(count, cost, parked);
        if resident {
            pressure.resident
        } else {
            pressure.parked
        }
    }

    pub fn expired(self, used: f64, closed: Option<f64>, now: f64) -> bool {
        now - used >= self.idle || closed.is_some_and(|time| now - time >= self.grace)
    }

    pub fn can_park(self, sample: bool, rejected: bool) -> bool {
        self.park_after.is_finite() && !sample && !rejected
    }

    pub fn idle(self, used: f64, now: f64) -> bool {
        now - used >= self.park_after
    }

    pub fn due(
        self,
        earliest: f64,
        used: f64,
        closed: Option<f64>,
        purged: bool,
        parks: bool,
        now: f64,
    ) -> f64 {
        if purged {
            return 0.;
        }
        let mut due = earliest;
        let mut before = |time: f64| {
            let delay = time - now;
            if delay < due {
                due = delay;
            }
        };
        before(used + self.idle);
        if let Some(closed) = closed {
            before(closed + self.grace);
        }
        if parks {
            before(used + self.park_after);
        }
        due
    }

    pub fn delay(self, due: f64) -> f64 {
        let due = if due >= 0. { due } else { 0. };
        if due >= self.sweep { due } else { self.sweep }
    }

    pub fn exit(self, remaining: isize) -> u8 {
        if remaining > 0 {
            0
        } else if self.grace <= 0. {
            1
        } else {
            2
        }
    }
}

pub fn evicts(orphaned: bool, used: f64, other_orphaned: bool, other_used: f64) -> bool {
    if orphaned != other_orphaned {
        orphaned
    } else {
        used < other_used
    }
}

fn place_slice(bytes: &mut usize, length: usize, limit: usize) -> u8 {
    if *bytes == 0 || bytes.checked_add(length).is_none_or(|total| total > limit) {
        *bytes = length;
        1
    } else {
        *bytes += length;
        2
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Picture {
    pub image: usize,
    pub cost: isize,
    pub sample: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Probe {
    pub owners: usize,
    pub generation: u64,
    pub used: f64,
    pub storable: bool,
    pub purged: bool,
    pub prepared: bool,
    pub rejected: bool,
    pub park: bool,
    pub release: bool,
    pub region: u8,
    pub padding: u8,
}

const INDIVIDUAL: isize = 8 * 1024;
const SHARED_REGION_LIMIT: usize = 256 * 1024;

struct Entry {
    key: isize,
    picture: Picture,
    generation: u64,
    used: f64,
    scopes: Vec<isize>,
    closed: Option<f64>,
    rejected: bool,
}

pub struct Book {
    policy: Policy,
    keys: HashMap<isize, usize>,
    slots: Vec<Option<Entry>>,
    vacant: Vec<usize>,
    images: HashMap<usize, Vec<usize>>,
    scopes: HashMap<isize, HashSet<usize>>,
    generation: u64,
    resident: isize,
    parked: isize,
    parked_count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Change {
    pub slot: usize,
    pub removed: usize,
    pub count: usize,
    pub parked_count: usize,
    pub capacity: usize,
    pub resident: isize,
    pub parked: isize,
    pub freed: isize,
    pub delay: f64,
    pub keep_timer: bool,
    pub found: bool,
    pub orphaned: bool,
}

impl Book {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            keys: HashMap::new(),
            slots: Vec::new(),
            vacant: Vec::new(),
            images: HashMap::new(),
            scopes: HashMap::new(),
            generation: 0,
            resident: 0,
            parked: 0,
            parked_count: 0,
        }
    }

    #[cfg(test)]
    pub fn volatile_limit(&self) -> isize {
        self.policy.volatile
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn totals(&self) -> Change {
        Change {
            count: self.keys.len(),
            parked_count: self.parked_count,
            capacity: self.slots.len(),
            resident: self.resident,
            parked: self.parked,
            delay: f64::INFINITY,
            ..Change::default()
        }
    }

    pub fn first_delay(&self) -> f64 {
        let delay = self.policy.idle.min(self.policy.park_after);
        if delay.is_finite() {
            self.policy.delay(delay)
        } else {
            f64::INFINITY
        }
    }

    pub fn lookup(&mut self, key: isize, now: Option<f64>) -> Option<usize> {
        let slot = *self.keys.get(&key)?;
        if let Some(now) = now {
            let entry = self.slots[slot].as_mut()?;
            if entry.picture.image != 0 {
                entry.used = now;
            }
        }
        Some(slot)
    }

    fn forget(&mut self, image: usize, slot: usize) {
        if let Some(slots) = self.images.get_mut(&image) {
            slots.retain(|&s| s != slot);
            if slots.is_empty() {
                self.images.remove(&image);
            }
        }
    }

    fn remove(&mut self, slot: usize) {
        let Some(entry) = self.slots[slot].take() else {
            return;
        };
        self.keys.remove(&entry.key);
        self.vacant.push(slot);
        if entry.picture.image == 0 {
            self.parked -= entry.picture.cost;
            self.parked_count -= 1;
        } else {
            self.forget(entry.picture.image, slot);
            self.resident -= entry.picture.cost;
        }
        for scope in entry.scopes {
            if let Some(slots) = self.scopes.get_mut(&scope) {
                slots.remove(&slot);
                if slots.is_empty() {
                    self.scopes.remove(&scope);
                }
            }
        }
    }

    pub fn write(
        &mut self,
        key: isize,
        picture: Picture,
        restoring: bool,
        now: f64,
        mut release: impl FnMut(usize),
    ) -> Option<usize> {
        let slot;
        if restoring {
            slot = *self.keys.get(&key)?;
            let entry = self.slots[slot].as_mut()?;
            if entry.picture.image != 0 || picture.image == 0 {
                return None;
            }
            entry.picture.image = picture.image;
            entry.used = now;
            self.parked -= entry.picture.cost;
            self.parked_count -= 1;
            self.resident += entry.picture.cost;
        } else {
            if let Some(&old) = self.keys.get(&key) {
                self.remove(old);
                release(old);
            }
            if picture.image == 0 {
                return None;
            }
            slot = self.vacant.pop().unwrap_or_else(|| {
                self.slots.push(None);
                self.slots.len() - 1
            });
            self.generation += 1;
            self.slots[slot] = Some(Entry {
                key,
                picture,
                generation: self.generation,
                used: now,
                scopes: Vec::new(),
                closed: None,
                rejected: false,
            });
            self.keys.insert(key, slot);
            self.resident += picture.cost;
        }
        self.images.entry(picture.image).or_default().push(slot);
        self.evict(|removed| {
            if removed != slot || restoring {
                release(removed);
            }
        });
        self.slots[slot].is_some().then_some(slot)
    }

    pub fn attach(&mut self, image: usize, scope: isize, now: f64) -> bool {
        let Some(slots) = self.images.get(&image) else {
            return false;
        };
        if scope != 0 {
            for &slot in slots {
                let Some(entry) = self.slots[slot].as_mut() else {
                    continue;
                };
                entry.used = now;
                entry.closed = None;
                if self.scopes.entry(scope).or_default().insert(slot) {
                    entry.scopes.push(scope);
                }
            }
        }
        true
    }

    pub fn close(&mut self, scope: isize, now: f64, mut release: impl FnMut(usize)) -> bool {
        let Some(slots) = self.scopes.remove(&scope) else {
            return false;
        };
        let mut orphaned = false;
        for slot in slots {
            let Some(entry) = self.slots[slot].as_mut() else {
                continue;
            };
            entry.scopes.retain(|&s| s != scope);
            match self.policy.exit(entry.scopes.len() as isize) {
                1 => {
                    self.remove(slot);
                    release(slot);
                }
                2 => {
                    entry.closed = Some(now);
                    orphaned = true;
                }
                _ => {}
            }
        }
        orphaned
    }

    fn evict(&mut self, mut release: impl FnMut(usize)) {
        let mut count = (self.keys.len() - self.parked_count) as isize;
        if !self.policy.over_limit(count, self.resident, self.parked) {
            return;
        }
        let eligible = |entry: &Entry| {
            self.policy
                .evictable(entry.picture.image != 0, count, self.resident, self.parked)
        };
        let mut first: Option<(usize, &Entry)> = None;
        for (slot, item) in self.slots.iter().enumerate() {
            let Some(entry) = item else { continue };
            if eligible(entry)
                && first.is_none_or(|(_, other)| {
                    evicts(
                        entry.closed.is_some(),
                        entry.used,
                        other.closed.is_some(),
                        other.used,
                    )
                })
            {
                first = Some((slot, entry));
            }
        }
        let Some((slot, first)) = first else { return };
        count -= isize::from(first.picture.image != 0);
        self.remove(slot);
        release(slot);
        if !self.policy.over_limit(count, self.resident, self.parked) {
            return;
        }
        let mut remaining: Vec<_> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| {
                let entry = item.as_ref()?;
                Some((
                    slot,
                    entry.closed.is_none(),
                    entry.used,
                    entry.picture.image != 0,
                ))
            })
            .collect();
        remaining.sort_unstable_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| a.2.total_cmp(&b.2))
                .then(a.0.cmp(&b.0))
        });
        for (slot, _, _, resident) in remaining {
            if !self.policy.over_limit(count, self.resident, self.parked) {
                break;
            }
            if self
                .policy
                .evictable(resident, count, self.resident, self.parked)
            {
                count -= isize::from(resident);
                self.remove(slot);
                release(slot);
            }
        }
    }

    fn delay(&self, now: f64, probes: &[Probe]) -> f64 {
        let mut earliest = f64::INFINITY;
        for (item, probe) in self.slots.iter().zip(probes) {
            let Some(entry) = item else { continue };
            let resident = entry.picture.image != 0;
            let parks = resident
                && probe.storable
                && self.policy.can_park(entry.picture.sample, entry.rejected);
            earliest = self.policy.due(
                earliest,
                entry.used,
                entry.closed,
                !resident && probe.purged,
                parks,
                now,
            );
        }
        if earliest.is_finite() {
            self.policy.delay(earliest)
        } else {
            f64::INFINITY
        }
    }

    pub fn sweep(
        &mut self,
        now: f64,
        pressure: bool,
        finishing: bool,
        probes: &mut [Probe],
    ) -> Change {
        let mut freed = 0;
        let mut shared_bytes = 0;
        for (slot, probe) in probes.iter_mut().enumerate() {
            probe.park = false;
            probe.release = false;
            probe.region = 0;
            probe.padding = 0;
            let Some(entry) = self.slots[slot].as_mut() else {
                continue;
            };
            let image = entry.picture.image;
            let sole = image != 0 && probe.owners <= self.images[&image].len();
            if finishing {
                if probe.generation != entry.generation {
                    continue;
                }
                if probe.rejected {
                    entry.rejected = true;
                } else if probe.prepared && sole && probe.used == entry.used {
                    probe.park = true;
                }
                continue;
            }
            if !pressure
                && (self.policy.expired(entry.used, entry.closed, now)
                    || image == 0 && probe.purged)
            {
                probe.release = true;
                continue;
            }
            if !sole {
                continue;
            }
            let parks =
                probe.storable && self.policy.can_park(entry.picture.sample, entry.rejected);
            if pressure && (!parks || entry.picture.cost < INDIVIDUAL) {
                freed += entry.picture.cost;
                probe.release = true;
            } else if parks && (pressure || self.policy.idle(entry.used, now)) {
                probe.generation = entry.generation;
                probe.used = entry.used;
                probe.park = true;
                let bytes = entry.picture.cost as usize;
                probe.padding = ((64 - bytes % 64) % 64) as u8;
                if bytes < INDIVIDUAL as usize {
                    probe.region = place_slice(&mut shared_bytes, bytes, SHARED_REGION_LIMIT);
                }
            }
        }
        for (slot, probe) in probes.iter().enumerate() {
            if probe.release {
                self.remove(slot);
            } else if finishing && probe.park {
                let Some(entry) = self.slots[slot].as_mut() else {
                    continue;
                };
                let image = std::mem::take(&mut entry.picture.image);
                self.resident -= entry.picture.cost;
                self.parked += entry.picture.cost;
                self.parked_count += 1;
                self.forget(image, slot);
            }
        }
        if finishing {
            self.evict(|slot| probes[slot].release = true);
        }
        Change {
            freed,
            delay: self.delay(now, probes),
            ..self.totals()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: Policy = Policy {
        count: 2,
        bytes: 100,
        volatile: 400,
        idle: 60.,
        grace: 15.,
        park_after: 30.,
        sweep: 5.,
    };

    #[test]
    fn pressure_and_eviction_are_specific_to_the_storage_tier() {
        assert!(!POLICY.over_limit(2, 100, 400));
        for (n, cost, parked, resident) in [
            (3, 100, 400, true),
            (2, 101, 400, true),
            (1, 50, 401, false),
        ] {
            assert!(POLICY.over_limit(n, cost, parked));
            assert!(POLICY.evictable(resident, n, cost, parked));
            assert!(!POLICY.evictable(!resident, n, cost, parked));
        }
        assert!(evicts(true, 9., false, 1.));
        assert!(!evicts(false, 1., true, 9.));
        assert!(evicts(false, 1., false, 2.));
        assert!(!evicts(true, 2., true, 2.));
    }

    #[test]
    fn idle_and_orphan_times_expire_independently() {
        assert!(!POLICY.expired(100., None, 159.));
        assert!(POLICY.expired(100., None, 160.));
        assert!(!POLICY.expired(100., Some(105.), 119.));
        assert!(POLICY.expired(100., Some(105.), 120.));
        assert_eq!(POLICY.exit(2), 0);
        assert_eq!(POLICY.exit(0), 2);
        assert_eq!(
            Policy {
                grace: 0.,
                ..POLICY
            }
            .exit(0),
            1
        );
    }

    #[test]
    fn the_first_sweep_accounts_for_purge_parking_grace_and_minimum_delay() {
        let due = |closed, purged, parks| POLICY.due(100., 100., closed, purged, parks, 110.);
        assert_eq!(due(None, false, false), 50.);
        assert_eq!(due(None, false, true), 20.);
        assert_eq!(due(Some(105.), false, true), 10.);
        assert_eq!(due(Some(105.), true, true), 0.);
        assert_eq!(POLICY.delay(-1.), 5.);
        assert_eq!(POLICY.delay(11.), 11.);
        assert_eq!(POLICY.due(-2., 100., Some(105.), false, true, 110.), -2.);
    }

    #[test]
    fn buffers_rejections_and_infinite_timeouts_suppress_parking() {
        assert!(POLICY.can_park(false, false));
        assert!(!POLICY.can_park(true, false));
        assert!(!POLICY.can_park(false, true));
        assert!(
            !Policy {
                park_after: f64::INFINITY,
                ..POLICY
            }
            .can_park(false, false)
        );
        assert!(!POLICY.idle(100., 129.));
        assert!(POLICY.idle(100., 130.));
    }

    #[test]
    fn packing_keeps_whole_entries_even_when_sums_do_not_fit_a_host_integer() {
        let pack = |input: &[isize], limit: isize| {
            let mut ends = Vec::new();
            let mut used = 0;
            for (index, &length) in input.iter().enumerate() {
                if place_slice(&mut used, length as usize, limit as usize) == 1 && index > 0 {
                    ends.push(index);
                }
            }
            if !input.is_empty() { ends.push(input.len()); }
            ends
        };
        assert!(pack(&[], 10).is_empty());
        assert_eq!(pack(&[4, 6], 10), [2]);
        assert_eq!(pack(&[4, 6, 1], 10), [2, 3]);
        assert_eq!(pack(&[4, 7, 3, 1], 10), [1, 3, 4]);
        assert_eq!(pack(&[20, 1, 20], 10), [1, 2, 3]);
        assert_eq!(pack(&[isize::MAX, 1, isize::MAX], isize::MAX), [1, 2, 3]);
    }

    #[test]
    fn limits_are_exclusive_and_separate_for_resident_and_parked_entries() {
        assert!(!POLICY.over_limit(2, 100, 400));
        assert!(POLICY.over_limit(3, 0, 0));
        assert!(POLICY.over_limit(0, 101, 0));
        assert!(POLICY.over_limit(0, 0, 401));
        assert!(POLICY.evictable(true, 3, 0, 0));
        assert!(!POLICY.evictable(false, 3, 101, 400));
        assert!(!POLICY.evictable(true, 2, 100, 401));
        assert!(POLICY.evictable(false, 0, 0, 401));
        let empty = Policy {
            count: 0,
            bytes: 0,
            volatile: 0,
            ..POLICY
        };
        assert!(empty.over_limit(1, 0, 0));
        let endless = Policy {
            count: isize::MAX,
            bytes: isize::MAX,
            volatile: isize::MAX,
            ..POLICY
        };
        assert!(!endless.over_limit(isize::MAX, isize::MAX, isize::MAX));
    }

    #[test]
    fn entries_expire_when_idle_or_when_the_grace_of_a_closed_scope_ends() {
        assert!(!POLICY.expired(100., None, 159.));
        assert!(POLICY.expired(100., None, 160.));
        assert!(!POLICY.expired(100., Some(110.), 124.));
        assert!(POLICY.expired(100., Some(110.), 125.));
        let endless = Policy {
            idle: f64::INFINITY,
            grace: f64::INFINITY,
            ..POLICY
        };
        assert!(!endless.expired(0., Some(0.), 1e12));
        assert!(Policy { idle: 0., ..POLICY }.expired(5., None, 5.));
    }

    #[test]
    fn only_plain_entries_of_a_parking_cache_park() {
        let never = Policy {
            park_after: f64::INFINITY,
            ..POLICY
        };
        assert!(POLICY.can_park(false, false));
        assert!(!POLICY.can_park(true, false));
        assert!(!POLICY.can_park(false, true));
        assert!(!never.can_park(false, false));
        assert!(!POLICY.idle(100., 129.));
        assert!(POLICY.idle(100., 130.));
        assert!(!never.idle(0., 1e12));
    }

    #[test]
    fn the_next_sweep_follows_the_nearest_deadline() {
        let due = |earliest, closed, purged, parks| {
            POLICY.due(earliest, 100., closed, purged, parks, 110.)
        };
        assert_eq!(due(f64::INFINITY, None, false, false), 50.);
        assert_eq!(due(f64::INFINITY, None, false, true), 20.);
        assert_eq!(due(f64::INFINITY, Some(108.), false, false), 13.);
        assert_eq!(due(3., Some(108.), false, true), 3.);
        assert_eq!(due(f64::INFINITY, None, true, false), 0.);
        assert_eq!(due(-4., None, true, false), 0.);
        assert_eq!(POLICY.delay(due(f64::INFINITY, None, false, false)), 50.);
        assert_eq!(POLICY.delay(-4.), 5.);
        assert_eq!(POLICY.delay(2.), 5.);
        let endless = Policy {
            idle: f64::INFINITY,
            ..POLICY
        };
        assert_eq!(
            endless.due(f64::INFINITY, 0., None, false, false, 1.),
            f64::INFINITY
        );
    }

    #[test]
    fn an_entry_leaves_only_with_its_last_scope() {
        let grace = |grace| Policy { grace, ..POLICY };
        assert_eq!(POLICY.exit(2), 0);
        assert_eq!(grace(0.).exit(1), 0);
        assert_eq!(POLICY.exit(0), 2);
        assert_eq!(grace(0.).exit(0), 1);
        assert_eq!(grace(-1.).exit(0), 1);
        assert_eq!(grace(f64::INFINITY).exit(0), 2);
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;

    fn book() -> Book {
        Book::new(Policy {
            count: 10,
            bytes: 1000,
            volatile: 1000,
            idle: 60.,
            grace: 5.,
            park_after: 20.,
            sweep: 1.,
        })
    }

    fn put(book: &mut Book, key: isize, image: usize, cost: isize, now: f64) -> Vec<usize> {
        let mut removed = Vec::new();
        book.write(
            key,
            Picture {
                image,
                cost,
                sample: false,
            },
            false,
            now,
            |slot| removed.push(slot),
        );
        removed
    }

    fn inspect(book: &mut Book, now: f64) -> Vec<Probe> {
        let mut probes = vec![
            Probe {
                owners: 1,
                storable: true,
                ..Probe::default()
            };
            book.slots.len()
        ];
        book.sweep(now, false, false, &mut probes);
        probes
    }

    fn park(book: &mut Book, slot: usize) {
        let mut probes = vec![Probe::default(); book.slots.len()];
        let entry = book.slots[slot].as_ref().unwrap();
        probes[slot] = Probe {
            owners: 1,
            generation: entry.generation,
            used: entry.used,
            prepared: true,
            ..Probe::default()
        };
        book.sweep(entry.used, false, true, &mut probes);
        assert!(probes[slot].park);
    }

    #[test]
    fn replacement_forgets_the_old_picture_and_assigns_a_new_generation() {
        let mut b = book();
        assert!(put(&mut b, 1, 21, 10, 0.).is_empty());
        assert_eq!(put(&mut b, 1, 22, 30, 1.), [0]);
        assert!(!b.images.contains_key(&21));
        assert_eq!(b.images[&22], [0]);
        assert_eq!(b.resident, 30);
        assert_eq!(b.slots[0].as_ref().unwrap().generation, 2);
    }

    #[test]
    fn one_picture_can_be_shared_by_two_keys() {
        let mut b = book();
        put(&mut b, 1, 21, 10, 0.);
        put(&mut b, 2, 21, 10, 0.);
        assert_eq!(b.images[&21].len(), 2);
        assert_eq!(put(&mut b, 1, 0, 0, 0.), [0]);
        assert_eq!(b.images[&21], [1]);
        assert_eq!(put(&mut b, 2, 0, 0, 0.), [1]);
        assert!(!b.images.contains_key(&21));
        assert!(put(&mut b, 2, 0, 0, 0.).is_empty());
        assert_eq!(b.resident, 0);
    }

    #[test]
    fn a_read_moves_the_oldest_picture_back_and_eviction_continues_until_both_limits_hold() {
        let mut b = book();
        b.policy.count = 3;
        b.policy.bytes = 100;
        for key in 1..=3 {
            put(&mut b, key, key as usize, 20, key as f64);
        }
        assert_eq!(b.lookup(1, Some(9.)), Some(0));
        assert_eq!(put(&mut b, 4, 4, 20, 10.), [1]);
        assert_eq!(put(&mut b, 5, 5, 90, 11.), [2, 0, 3]);
        assert_eq!(b.keys.len(), 1);
        assert_eq!(b.lookup(5, None), Some(1));
    }

    #[test]
    fn an_orphan_leaves_before_an_older_picture() {
        let mut b = book();
        b.policy.count = 2;
        put(&mut b, 1, 1, 1, 0.);
        put(&mut b, 2, 2, 1, 0.);
        b.attach(1, 7, 1.);
        b.attach(2, 8, 2.);
        assert!(b.close(8, 3., |_| unreachable!()));
        assert_eq!(put(&mut b, 3, 3, 1, 4.), [1]);
    }

    #[test]
    fn only_a_current_candidate_can_park_and_restore_once() {
        let mut b = book();
        put(&mut b, 1, 12, 40, 0.);
        let mut probes = inspect(&mut b, 20.);
        assert!(probes[0].park);
        for (generation, used) in [(1, 5.), (2, 0.)] {
            probes[0].generation = generation;
            probes[0].used = used;
            probes[0].prepared = true;
            b.sweep(20., false, true, &mut probes);
            assert!(!probes[0].park);
        }
        park(&mut b, 0);
        probes[0].generation = 1;
        b.sweep(20., false, true, &mut probes);
        assert!(!probes[0].park);
        assert_eq!((b.resident, b.parked), (0, 40));
        assert!(!b.images.contains_key(&12));
        let image = Picture {
            image: 17,
            cost: 40,
            sample: false,
        };
        assert_eq!(b.write(1, image, true, 9., |_| unreachable!()), Some(0));
        assert_eq!((b.resident, b.parked), (40, 0));
        assert_eq!(b.slots[0].as_ref().unwrap().used, 9.);
        assert_eq!(b.images[&17], [0]);
        assert_eq!(
            b.write(
                1,
                Picture { image: 19, ..image },
                true,
                10.,
                |_| unreachable!()
            ),
            None
        );
        assert_eq!(b.images[&17], [0]);
    }

    #[test]
    fn parked_pictures_have_a_separate_budget() {
        let mut b = book();
        b.policy.count = 1;
        b.policy.bytes = 100;
        b.policy.volatile = 50;
        for key in 1..=3 {
            put(&mut b, key, key as usize, 30, key as f64);
            let slot = b.keys[&key];
            park(&mut b, slot);
            assert_eq!(b.keys.len(), 1);
            assert!(b.keys.contains_key(&key));
            assert_eq!(b.parked, 30);
        }
    }

    #[test]
    fn closing_a_scope_preserves_what_the_other_one_shows() {
        for grace in [5., 0.] {
            let mut b = book();
            b.policy.grace = grace;
            put(&mut b, 1, 1, 1, 0.);
            put(&mut b, 2, 2, 1, 0.);
            b.attach(1, 1, 1.);
            b.attach(1, 2, 1.);
            b.attach(2, 1, 1.);
            let mut released = Vec::new();
            assert_eq!(b.close(1, 2., |s| released.push(s)), grace > 0.);
            assert_eq!(released, if grace > 0. { vec![] } else { vec![1] });
            assert_eq!(b.keys.contains_key(&2), grace > 0.);
            assert_eq!(b.slots[b.keys[&1]].as_ref().unwrap().closed, None);
            assert!(!b.close(1, 3., |_| unreachable!()));
        }
    }

    #[test]
    fn redisplay_clears_the_grace_deadline() {
        let mut b = book();
        put(&mut b, 1, 1, 1, 0.);
        b.attach(1, 1, 0.);
        b.close(1, 10., |_| unreachable!());
        assert_eq!(b.slots[0].as_ref().unwrap().closed, Some(10.));
        b.attach(1, 2, 12.);
        assert!(!inspect(&mut b, 16.)[0].release);
        b.close(2, 16., |_| unreachable!());
        assert!(inspect(&mut b, 21.)[0].release);
        assert!(b.keys.is_empty());
    }

    #[test]
    fn idle_and_purged_pictures_expire() {
        let mut b = book();
        for key in 1..=4 {
            put(
                &mut b,
                key,
                key as usize,
                1,
                if key == 1 { 0. } else { 50. },
            );
        }
        park(&mut b, 1);
        park(&mut b, 2);
        let mut probes = [Probe::default(); 4];
        probes[1].purged = true;
        b.sweep(60., false, false, &mut probes);
        assert_eq!(probes.map(|p| p.release), [true, true, false, false]);
        assert_eq!(b.keys.len(), 2);
        assert!(b.keys.contains_key(&3) && b.keys.contains_key(&4));
    }

    #[test]
    fn the_next_sweep_follows_the_earliest_deadline() {
        let mut b = book();
        assert_eq!(b.delay(0., &[]), f64::INFINITY);
        put(&mut b, 1, 1, 1, 0.);
        put(&mut b, 2, 2, 1, 10.);
        let mut probes = [Probe::default(); 2];
        assert_eq!(b.delay(10., &probes), 50.);
        probes[0].storable = true;
        assert_eq!(b.delay(10., &probes), 10.);
        assert_eq!(b.delay(200., &probes), 1.);
    }

    #[test]
    fn only_the_same_generation_is_rejected() {
        let mut b = book();
        put(&mut b, 1, 1, 1, 0.);
        for generation in [9, 1] {
            let mut probe = [Probe {
                generation,
                rejected: true,
                ..Probe::default()
            }];
            b.sweep(0., false, true, &mut probe);
            assert_eq!(b.slots[0].as_ref().unwrap().rejected, generation == 1);
        }
    }

    #[test]
    fn late_parking_cannot_touch_a_reused_slot_or_an_image_read_during_copy() {
        let mut b = book();
        b.policy.bytes = 20_000;
        put(&mut b, 1, 21, 9000, 0.);
        put(&mut b, 2, 22, 9000, 0.);
        let mut probes = inspect(&mut b, 22.);
        for p in &mut probes {
            assert!(p.park);
            p.prepared = true;
        }
        put(&mut b, 1, 23, 9000, 0.);
        b.lookup(2, Some(23.));
        b.sweep(24., false, true, &mut probes);
        assert!(probes.iter().all(|p| !p.park));
        assert_eq!(b.resident, 18_000);
    }

    #[test]
    fn small_slices_share_a_region_across_individual_images_and_break_after_256_kib() {
        let mut b = book();
        b.policy.bytes = 1 << 20;
        b.policy.count = 100;
        for key in 1..=67 {
            let bytes = match key { 2 => 8192, 66 => 127, 67 => 8191, _ => 4096 };
            put(&mut b, key, key as usize, bytes, 0.);
        }
        let probes = inspect(&mut b, 21.);
        assert!(probes.iter().all(|p| p.park));
        assert_eq!(probes[0].region, 1);
        assert_eq!(probes[1].region, 0);
        assert!(probes[2..65].iter().all(|p| p.region == 2 && p.padding == 0));
        assert_eq!((probes[65].region, probes[65].padding), (1, 1));
        assert_eq!((probes[66].region, probes[66].padding), (2, 1));
        assert_eq!(std::mem::size_of::<Probe>(), 32);
    }

    #[test]
    fn memory_pressure_only_parks_large_unshared_eligible_pictures() {
        let mut b = book();
        b.policy.bytes = 100_000;
        for key in 1..=5 {
            put(
                &mut b,
                key,
                key as usize,
                if key == 1 { 8191 } else { 8192 },
                0.,
            );
        }
        b.slots[2].as_mut().unwrap().picture.sample = true;
        b.slots[3].as_mut().unwrap().rejected = true;
        let mut probes = [Probe {
            owners: 1,
            storable: true,
            ..Probe::default()
        }; 5];
        probes[4].owners = 2;
        let change = b.sweep(1., true, false, &mut probes);
        assert_eq!(change.freed, 8191 + 2 * 8192);
        assert_eq!(probes.map(|p| p.release), [true, false, true, true, false]);
        assert_eq!(probes.map(|p| p.park), [false, true, false, false, false]);
        assert_eq!(change.count, 2);
    }

    #[test]
    fn an_existing_reference_prevents_a_late_park_and_reused_slots_forget_their_scopes() {
        let mut b = book();
        put(&mut b, 5, 47, 42, 0.);
        b.attach(47, 1, 0.);
        let mut probes = inspect(&mut b, 21.);
        probes[0].prepared = true;
        probes[0].owners = 2;
        b.sweep(21., false, true, &mut probes);
        assert!(!probes[0].park);
        put(&mut b, 5, 59, 42, 23.);
        assert!(!b.close(1, 24., |_| unreachable!()));
        assert!(b.scopes.is_empty());
        assert_eq!(b.lookup(5, None), Some(0));
    }

    #[test]
    fn an_oversize_replacement_releases_only_the_previous_native_slot() {
        let mut b = book();
        put(&mut b, 1, 1, 1, 1.);
        assert_eq!(put(&mut b, 1, 2, 1001, 2.), [0]);
        assert_eq!(b.totals().count, 0);
        assert_eq!(b.resident, 0);
        assert!(b.images.is_empty());
        assert_eq!(b.first_delay(), 20.);
        b.policy.park_after = f64::INFINITY;
        assert_eq!(b.first_delay(), 60.);
        b.policy.idle = f64::INFINITY;
        assert_eq!(b.first_delay(), f64::INFINITY);
    }

    #[test]
    fn memory_pressure_compares_both_keys_with_the_same_picture_retain_count() {
        let mut b = book();
        put(&mut b, 1, 21, 256, 0.);
        put(&mut b, 2, 21, 256, 0.);
        let mut probes = [Probe {
            owners: 3,
            storable: true,
            ..Probe::default()
        }; 2];
        assert_eq!(b.sweep(0., true, false, &mut probes).count, 2);
        for probe in &mut probes {
            probe.owners = 2;
        }
        let change = b.sweep(0., true, false, &mut probes);
        assert_eq!((change.count, change.freed), (0, 512));
        assert!(probes.iter().all(|probe| probe.release));
        assert!(b.images.is_empty());
    }
}
