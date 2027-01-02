use std::fmt;
use std::hint::spin_loop;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

const MOST_WORKERS: usize = 6;
const SPINS: usize = 1024;
const OVER: u64 = u64::MAX;

pub(crate) trait Work: Send + Sync + 'static {
    fn parts(&self, task: u32) -> (Range<usize>, bool);
    fn run(&self, task: u32, part: usize);
}

pub(crate) struct Shift<W> {
    pub work: W,
    workers: usize,
    stage: AtomicU64,
    done: AtomicUsize,
    broken: AtomicBool,
    claims: Vec<AtomicU32>,
}

trait Help: Send + Sync {
    fn help(&self, worker: usize);
}

struct Desk {
    turn: usize,
    workers: usize,
    shift: Option<Arc<dyn Help>>,
}

struct Crew {
    desk: Mutex<Desk>,
    turn: AtomicUsize,
    bell: Condvar,
}

struct End<'a, W> {
    shift: &'a Arc<Shift<W>>,
    crew: Option<&'static Crew>,
}

impl<W> Drop for End<'_, W> {
    fn drop(&mut self) {
        self.shift.stage.store(OVER, Ordering::Release);
        if let Some(crew) = self.crew {
            crew.desk().shift = None;
        }
        wait(|| Arc::strong_count(self.shift) == 1);
    }
}

impl<W> Shift<W> {
    fn new(work: W) -> Self {
        Self {
            work,
            workers: 1,
            stage: AtomicU64::new(OVER),
            done: AtomicUsize::new(0),
            broken: AtomicBool::new(false),
            claims: Vec::new(),
        }
    }
}

impl<W: Default> Default for Shift<W> {
    fn default() -> Self {
        Self::new(W::default())
    }
}

impl<W> fmt::Debug for Shift<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shift").field("workers", &self.workers).finish_non_exhaustive()
    }
}

pub(crate) fn most_workers() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| (thread::available_parallelism().map_or(2, usize::from) / 2).clamp(1, MOST_WORKERS))
}

fn wait(mut ready: impl FnMut() -> bool) {
    let mut spins = 0;
    while !ready() {
        spins += 1;
        if spins < SPINS { spin_loop() } else { thread::yield_now() }
    }
}

impl<W: Work> Shift<W> {
    pub fn bytes(&self) -> usize {
        self.claims.capacity() * size_of::<AtomicU32>()
    }

    pub fn work_mut(shift: &mut Arc<Self>) -> &mut W {
        &mut Self::own(shift).work
    }

    fn own(shift: &mut Arc<Self>) -> &mut Self {
        Arc::get_mut(shift).expect("Every worker has left")
    }

    pub fn run(shift: &mut Arc<Self>, workers: usize, parts: usize, lead: impl FnOnce(&Self)) {
        let own = Self::own(shift);
        own.workers = workers.clamp(1, most_workers());
        if own.workers == 1 {
            return lead(shift);
        }
        *own.stage.get_mut() = 0;
        *own.broken.get_mut() = false;
        own.claims.clear();
        own.claims.resize_with(parts, AtomicU32::default);
        let shared: &Arc<Self> = shift;
        let end = End { shift: shared, crew: Crew::call(shared.workers, shared.clone()) };
        lead(shared);
        drop(end);
    }

    pub fn stage(&self, task: u32) {
        let (parts, together) = self.work.parts(task);
        if self.workers == 1 || !together || parts.len() < 2 {
            parts.for_each(|part| self.work.run(task, part));
            return;
        }
        let count = parts.len();
        let number = (self.stage.load(Ordering::Relaxed) >> 32) + 1;
        self.done.store(0, Ordering::Relaxed);
        let stage = number << 32 | u64::from(task);
        self.stage.store(stage, Ordering::Release);
        self.take_parts(stage, 0);
        wait(|| {
            assert!(!self.broken.load(Ordering::Acquire));
            self.done.load(Ordering::Acquire) == count
        });
    }

    fn take_parts(&self, stage: u64, worker: usize) {
        let (number, task) = ((stage >> 32) as u32, stage as u32);
        let (parts, _) = self.work.parts(task);
        let own = parts.start + parts.len() * worker / self.workers;
        let mut finished = 0;
        for part in (own..parts.end).chain(parts.start..own) {
            let claim = &self.claims[part];
            if claim.load(Ordering::Relaxed) < number && claim.fetch_max(number, Ordering::AcqRel) < number {
                self.work.run(task, part);
                finished += 1;
            }
        }
        if finished > 0 {
            self.done.fetch_add(finished, Ordering::Release);
        }
    }
}

impl<W: Work> Help for Shift<W> {
    fn help(&self, worker: usize) {
        let helped = catch_unwind(AssertUnwindSafe(|| {
            let mut seen = 0;
            loop {
                let mut stage = seen;
                wait(|| {
                    stage = self.stage.load(Ordering::Acquire);
                    stage != seen
                });
                if stage == OVER {
                    return;
                }
                seen = stage;
                self.take_parts(stage, worker);
            }
        }));
        if helped.is_err() {
            self.broken.store(true, Ordering::Release);
        }
    }
}

impl Crew {
    fn call(workers: usize, shift: Arc<dyn Help>) -> Option<&'static Self> {
        static CREW: OnceLock<Crew> = OnceLock::new();
        static HIRED: OnceLock<()> = OnceLock::new();
        let crew = CREW.get_or_init(|| {
            let desk = Desk { turn: 0, workers: 0, shift: None };
            Self { desk: Mutex::new(desk), turn: AtomicUsize::new(0), bell: Condvar::new() }
        });
        HIRED.get_or_init(|| {
            for worker in 1..most_workers() {
                let name = format!("loom-physics-2d-{worker}");
                let _ = thread::Builder::new().name(name).stack_size(1 << 20).spawn(move || crew.attend(worker));
            }
        });
        let mut desk = crew.desk();
        if desk.shift.is_some() {
            return None;
        }
        *desk = Desk { turn: desk.turn + 1, workers, shift: Some(shift) };
        crew.turn.store(desk.turn, Ordering::Release);
        drop(desk);
        crew.bell.notify_all();
        Some(crew)
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn attend(&self, worker: usize) {
        let mut seen = 0;
        loop {
            let mut spins = 0;
            while self.turn.load(Ordering::Acquire) == seen && spins < SPINS {
                spins += 1;
                spin_loop();
            }
            let mut desk = self.desk();
            while desk.turn == seen {
                desk = self.bell.wait(desk).unwrap_or_else(PoisonError::into_inner);
            }
            seen = desk.turn;
            let shift = if worker < desk.workers { desk.shift.clone() } else { None };
            drop(desk);
            if let Some(shift) = shift {
                shift.help(worker);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: usize = 40;

    struct Sums {
        cells: Vec<Mutex<u64>>,
        breaks_at: u32,
    }

    impl Work for Sums {
        fn parts(&self, task: u32) -> (Range<usize>, bool) {
            (task as usize % 3..PARTS, task % 5 != 0)
        }

        fn run(&self, task: u32, part: usize) {
            assert!(task < self.breaks_at);
            let mut cell = self.cells[part].lock().unwrap_or_else(PoisonError::into_inner);
            *cell = cell.wrapping_mul(31).wrapping_add(u64::from(task));
        }
    }

    fn sums(workers: usize, tasks: u32, breaks_at: u32) -> Vec<u64> {
        let work = Sums { cells: (0..PARTS).map(|_| Mutex::new(1)).collect(), breaks_at };
        let mut shift = Arc::new(Shift::new(work));
        for _ in 0..3 {
            Shift::run(&mut shift, workers, PARTS, |shift| (0..tasks).for_each(|task| shift.stage(task)));
        }
        let cells = &Shift::work_mut(&mut shift).cells;
        cells.iter().map(|cell| *cell.lock().unwrap_or_else(PoisonError::into_inner)).collect()
    }

    static CREW_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn every_part_runs_once_in_every_stage() {
        let _guard = CREW_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let alone = sums(1, 400, 400);
        for workers in [2, 3, 6] {
            assert_eq!(sums(workers, 400, 400), alone);
        }
        thread::scope(|scope| {
            let others: Vec<_> = (0..4).map(|_| scope.spawn(|| sums(4, 400, 400))).collect();
            others.into_iter().for_each(|other| assert_eq!(other.join().unwrap(), alone));
        });
    }

    #[test]
    fn a_broken_part_ends_the_shift_and_the_next_one_works() {
        let _guard = CREW_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        for workers in [1, 4] {
            assert!(catch_unwind(AssertUnwindSafe(|| sums(workers, 40, 30))).is_err());
            assert_eq!(sums(workers, 40, 40), sums(1, 40, 40));
        }
    }

    #[test]
    fn reusing_a_shift_after_a_worker_panic_works() {
        if most_workers() < 2 {
            return;
        }
        let _guard = CREW_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        struct PanicOnHelper {
            runs: Vec<AtomicUsize>,
            should_panic: bool,
            helper_panicked: AtomicBool,
        }

        impl Work for PanicOnHelper {
            fn parts(&self, _task: u32) -> (Range<usize>, bool) {
                (0..PARTS, true)
            }

            fn run(&self, task: u32, part: usize) {
                if self.should_panic && task == 1 {
                    let is_helper = thread::current()
                        .name()
                        .is_some_and(|name| name.starts_with("loom-physics-2d-"));
                    if is_helper {
                        self.helper_panicked.store(true, Ordering::Release);
                        panic!("worker failure");
                    }
                    if part == 0 {
                        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
                        while !self.helper_panicked.load(Ordering::Acquire)
                            && std::time::Instant::now() < deadline
                        {
                            thread::yield_now();
                        }
                    }
                    return;
                }
                self.runs[part].fetch_add(1, Ordering::Relaxed);
            }
        }

        let mut shift = Arc::new(Shift::new(PanicOnHelper {
            runs: (0..PARTS).map(|_| AtomicUsize::new(0)).collect(),
            should_panic: true,
            helper_panicked: AtomicBool::new(false),
        }));
        let workers = most_workers().min(4);
        let mut saw_worker_panic = false;
        for _ in 0..100 {
            let result = catch_unwind(AssertUnwindSafe(|| {
                Shift::run(&mut shift, workers, PARTS, |shift| {
                    shift.stage(1);
                });
            }));
            if result.is_err() {
                saw_worker_panic = true;
                break;
            }
            thread::yield_now();
        }
        assert!(saw_worker_panic);
        assert!(Shift::work_mut(&mut shift).helper_panicked.load(Ordering::Acquire));
        assert_eq!(Arc::strong_count(&shift), 1);
        Shift::work_mut(&mut shift).should_panic = false;
        Shift::run(&mut shift, workers, PARTS, |shift| {
            shift.stage(2);
            shift.stage(3);
        });
        assert!(Shift::work_mut(&mut shift).runs.iter().all(|count| count.load(Ordering::Relaxed) == 2));
    }
}
