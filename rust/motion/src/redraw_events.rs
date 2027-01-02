mod inner {
    use std::{
        cell::RefCell,
        collections::{HashMap, HashSet},
    };

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct ClockStats {
        pub starts: u32,
        pub restarts: u32,
        pub restarts_create: u32,
        pub restarts_back: u32,
        pub drops: u32,
        pub uploads: u32,
        pub uploads_new: u32,
        pub frame0_asks: u32,
        pub last_back: Option<(String, usize, usize, usize)>,
    }

    #[derive(Default)]
    struct State {
        stats: ClockStats,
        seen_clocks: HashSet<u64>,
        dropped_keys: HashSet<(u64, String)>,
        last_frame: HashMap<(u64, u64, String), (usize, f64)>,
        seen_uploads: HashSet<u64>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn mix_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    fn hash_clock(owner: u64, element: u64, key: &str, shared: bool) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        h = mix_bytes(h, &owner.to_le_bytes());
        h = mix_bytes(h, &[u8::from(shared)]);
        h = mix_bytes(h, &element.to_le_bytes());
        mix_bytes(h, key.as_bytes())
    }

    fn hash_upload(key: &str, width: u32, height: u32, index: usize) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        h = mix_bytes(h, key.as_bytes());
        h = mix_bytes(h, &width.to_le_bytes());
        h = mix_bytes(h, &height.to_le_bytes());
        mix_bytes(h, &(index as u64).to_le_bytes())
    }

    pub fn on_clock_create(owner: u64, element: u64, key: &str, shared: bool) {
        STATE.with_borrow_mut(|state| {
            state.stats.starts = state.stats.starts.saturating_add(1);
            let h = hash_clock(owner, element, key, shared);
            let was_dropped = !shared && state.dropped_keys.contains(&(owner, key.to_owned()));
            if !state.seen_clocks.insert(h) || was_dropped {
                state.stats.restarts = state.stats.restarts.saturating_add(1);
                state.stats.restarts_create = state.stats.restarts_create.saturating_add(1);
            }
        });
    }

    pub fn on_clock_drop(owner: u64, key: &str) {
        STATE.with_borrow_mut(|state| {
            state.stats.drops = state.stats.drops.saturating_add(1);
            if !key.is_empty() {
                state.dropped_keys.insert((owner, key.to_owned()));
            }
        });
    }

    pub fn on_show_frame(owner: u64, element: u64, key: &str, shown: usize, total: usize, repeats: bool, now: f64, rate: u32) {
        if total <= 1 {
            return;
        }
        STATE.with_borrow_mut(|state| {
            let entry = state.last_frame.entry((owner, element, key.to_owned())).or_insert((shown, now));
            let (prev, prev_now) = *entry;
            if shown < prev {
                let dt = (now - prev_now).max(0.);
                let advanced = dt * f64::from(rate.max(1));
                let wrapped = if repeats {
                    advanced + 2. >= (total.saturating_sub(prev) + shown) as f64
                } else {
                    prev + 4 >= total && shown <= 4
                };
                if !wrapped {
                    state.stats.restarts = state.stats.restarts.saturating_add(1);
                    state.stats.restarts_back = state.stats.restarts_back.saturating_add(1);
                    state.stats.last_back = Some((key.to_owned(), prev, shown, total));
                }
            }
            if shown != prev {
                *entry = (shown, now);
            }
        });
    }

    pub fn on_frame_ask(first: usize) {
        if first == 0 {
            STATE.with_borrow_mut(|state| {
                state.stats.frame0_asks = state.stats.frame0_asks.saturating_add(1);
            });
        }
    }

    pub fn on_deliver(key: &str, width: u32, height: u32, index: usize) {
        STATE.with_borrow_mut(|state| {
            state.stats.uploads = state.stats.uploads.saturating_add(1);
            let h = hash_upload(key, width, height, index);
            if state.seen_uploads.insert(h) {
                state.stats.uploads_new = state.stats.uploads_new.saturating_add(1);
            }
        });
    }

    pub fn take() -> ClockStats {
        STATE.with_borrow_mut(|state| std::mem::take(&mut state.stats))
    }

    pub fn reset() {
        STATE.with_borrow_mut(|state| *state = State::default());
    }
}

pub use inner::*;
