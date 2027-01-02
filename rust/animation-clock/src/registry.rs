#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Subscriber {
    id: usize,
    interval: f64,
    fast: bool,
    timestamp: f64,
    started: bool,
    paused: f64,
    removed: bool,
}

impl Subscriber {
    pub fn new(id: usize, max_fps: f64, fast: bool, initial_timestamp: Option<f64>) -> Self {
        let interval = Self::interval(max_fps);
        let mut subscriber = Self { id, interval, fast, ..Self::default() };
        subscriber.set_last(initial_timestamp);
        subscriber
    }

    pub fn interval(max_fps: f64) -> f64 {
        if max_fps > 0.0 { 1.0 / max_fps } else { 0.0 }
    }

    fn wait(&self, now: f64) -> f64 {
        if self.started && self.interval > 0.0 { self.interval * 0.9 - (now - self.timestamp) } else { 0.0 }
    }

    pub fn next_tick(&self, now: f64) -> f64 {
        now + self.wait(now)
    }

    pub fn notify(&mut self, now: f64) -> Option<Due> {
        if self.wait(now) <= 0.0 {
            let dt = if self.started { now - self.timestamp - self.paused } else { 0.0 };
            self.set_last(Some(now));
            Some(Due { dt, fast: self.fast })
        } else {
            None
        }
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn pause(&mut self, seconds: f64) {
        if seconds == f64::INFINITY {
            self.set_last(None);
        } else {
            self.paused += seconds;
        }
    }

    pub fn set_last(&mut self, last: Option<f64>) {
        self.timestamp = last.unwrap_or_default();
        self.started = last.is_some();
        self.paused = 0.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub dt: f64,
    pub fast: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FrameClockRegistry {
    subscribers: Vec<Subscriber>,
    next_id: usize,
    deliveries: usize,
    removed: bool,
    snapshots: Vec<Delivery>,
}

impl FrameClockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn live(&self) -> impl Iterator<Item = &Subscriber> {
        self.subscribers.iter().filter(|subscriber| !subscriber.removed)
    }

    fn live_mut(&mut self) -> impl Iterator<Item = &mut Subscriber> {
        self.subscribers.iter_mut().filter(|subscriber| !subscriber.removed)
    }

    pub fn count(&self) -> usize {
        if self.removed { self.live().count() } else { self.subscribers.len() }
    }

    pub fn is_empty(&self) -> bool {
        self.live().next().is_none()
    }

    pub fn max_rate(&self) -> f32 {
        Self::rate_limit(self.live().map(|subscriber| subscriber.interval))
    }

    pub fn shortest_interval(&self) -> f64 {
        Self::shortest(self.live().map(|subscriber| subscriber.interval))
    }

    pub fn rate_limit(intervals: impl Iterator<Item = f64>) -> f32 {
        let interval = Self::shortest(intervals);
        if interval == 0.0 { 0.0 } else { (1.0 / interval) as f32 }
    }

    fn shortest(intervals: impl Iterator<Item = f64>) -> f64 {
        let mut shortest = None;
        for interval in intervals {
            if interval == 0.0 {
                return 0.0;
            }
            if shortest.is_none_or(|old| interval < old) {
                shortest = Some(interval);
            }
        }
        shortest.unwrap_or(1.0 / 60.0)
    }

    pub fn wants_fast(&self) -> bool {
        self.live().any(|subscriber| subscriber.fast)
    }

    pub fn requested_rate(&self, screen_rate: f32) -> f32 {
        if self.wants_fast() { screen_rate } else { Self::request(false, self.max_rate(), screen_rate) }
    }

    pub fn request(fast: bool, limit: f32, screen_rate: f32) -> f32 {
        if !fast && limit > 0.0 { limit } else { screen_rate }
    }

    pub fn next_tick(&self, now: f64) -> Option<f64> {
        let mut earliest: Option<f64> = None;
        for subscriber in self.live() {
            let due = subscriber.next_tick(now);
            if earliest.is_none_or(|time| due < time) {
                earliest = Some(due);
            }
        }
        earliest
    }

    pub fn add(&mut self, max_fps: f64, fast: bool, initial_timestamp: Option<f64>) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.subscribers.push(Subscriber::new(id, max_fps, fast, initial_timestamp));
        id
    }

    pub fn remove(&mut self, id: usize) {
        self.remove_index(id);
    }

    pub fn remove_index(&mut self, id: usize) -> Option<usize> {
        let at = self.subscribers.binary_search_by_key(&id, |subscriber| subscriber.id).ok()?;
        if self.subscribers[at].removed { return None }
        let index = if self.removed {
            self.subscribers[..at].iter().filter(|s| !s.removed).count()
        } else {
            at
        };
        if self.deliveries > 0 {
            self.subscribers[at].removed = true;
            self.removed = true;
        } else {
            self.subscribers.remove(at);
        }
        Some(index)
    }

    pub fn reset_last_timestamps(&mut self, timestamp: Option<f64>) {
        for subscriber in self.live_mut() {
            subscriber.set_last(timestamp);
        }
    }

    pub fn pause(&mut self, seconds: f64) {
        for subscriber in self.live_mut() {
            subscriber.pause(seconds);
        }
    }

    pub fn begin_delivery(&mut self) -> Vec<usize> {
        self.deliveries += 1;
        let mut ids = Vec::with_capacity(self.subscribers.len());
        ids.extend(self.live().map(|subscriber| subscriber.id));
        ids
    }

    pub fn open_snapshot(&mut self) {
        // Appends preserve indices until the outermost delivery ends. Only a
        // nested delivery after a removal needs to skip holes in the array.
        let snapshot = if self.removed {
            let ids = self.begin_delivery();
            Delivery { count: ids.len(), ids: Some(ids) }
        } else {
            self.deliveries += 1;
            Delivery { count: self.subscribers.len(), ids: None }
        };
        self.snapshots.push(snapshot);
    }

    pub fn close_snapshot(&mut self) {
        if self.snapshots.pop().is_some() {
            self.end_delivery();
        }
    }

    pub fn next_due(&mut self, start: usize, now: f64, bracketed: bool) -> Option<(usize, usize, Due)> {
        if !bracketed && start == 0 {
            if !self.removed
                && let [only] = self.subscribers.as_mut_slice()
            {
                return only.notify(now).map(|due| (0, only.id, due));
            }
            self.open_snapshot();
        }
        let count = self.snapshots.last()?.count;
        let next = (start..count).find_map(|index| {
            if let Some(ids) = &self.snapshots.last()?.ids {
                let id = ids[index];
                return self.notify(id, now).map(|due| (index, id, due));
            }
            let subscriber = self.subscribers.get_mut(index)?;
            subscriber.notify(now).map(|due| (index, subscriber.id, due))
        });
        if !bracketed && next.is_none_or(|(index, _, _)| index + 1 == count) {
            self.close_snapshot();
        }
        next
    }

    pub fn notify(&mut self, id: usize, now: f64) -> Option<Due> {
        let offset = id.checked_sub(self.subscribers.first()?.id)?;
        let at = if self.subscribers.get(offset).is_some_and(|subscriber| subscriber.id == id) {
            offset
        } else {
            self.subscribers.binary_search_by_key(&id, |subscriber| subscriber.id).ok()?
        };
        self.subscribers[at].notify(now)
    }

    pub fn end_delivery(&mut self) {
        self.deliveries -= 1;
        if self.deliveries == 0 && self.removed {
            self.removed = false;
            self.subscribers.retain(|subscriber| !subscriber.removed);
        }
    }
}

#[derive(Clone, Debug)]
struct Delivery {
    count: usize,
    ids: Option<Vec<usize>>,
}
