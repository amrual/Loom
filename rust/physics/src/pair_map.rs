#[inline(always)]
pub const fn pair_key(a: i32, b: i32) -> u64 {
    if a < b {
        ((a as u32 as u64) << 32) | (b as u32 as u64)
    } else {
        ((b as u32 as u64) << 32) | (a as u32 as u64)
    }
}

#[derive(Clone, Debug)]
pub struct PairMap {
    keys: Vec<u64>,
    values: Vec<i32>,
    mask: usize,
    count: usize,
}

impl Default for PairMap {
    fn default() -> Self {
        Self::new()
    }
}

impl PairMap {
    pub const EMPTY: u64 = u64::MAX;

    pub fn new() -> Self {
        Self::with_capacity(256)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        let mut n = 16usize;
        let target = capacity.saturating_mul(2);
        while n < target {
            n <<= 1;
        }
        Self {
            keys: vec![Self::EMPTY; n],
            values: vec![-1; n],
            mask: n - 1,
            count: 0,
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline(always)]
    pub fn bytes(&self) -> usize {
        (self.mask + 1) * 12
    }

    #[inline(always)]
    fn hash(k: u64) -> usize {
        let mut x = k.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 29;
        x as usize
    }

    #[inline(always)]
    pub fn find(&self, k: u64) -> i32 {
        if k == Self::EMPTY {
            return -1;
        }
        let mut i = Self::hash(k) & self.mask;
        loop {
            let s = self.keys[i];
            if s == k {
                return self.values[i];
            }
            if s == Self::EMPTY {
                return -1;
            }
            i = (i + 1) & self.mask;
        }
    }

    pub fn insert(&mut self, k: u64, v: i32) {
        if k == Self::EMPTY {
            return;
        }
        if (self.count + 1) * 2 > self.mask + 1 {
            self.rehash((self.mask + 1) * 2);
        }
        let mut i = Self::hash(k) & self.mask;
        while self.keys[i] != Self::EMPTY && self.keys[i] != k {
            i = (i + 1) & self.mask;
        }
        if self.keys[i] == Self::EMPTY {
            self.count += 1;
        }
        self.keys[i] = k;
        self.values[i] = v;
    }

    #[inline(always)]
    pub fn update(&mut self, k: u64, v: i32) {
        if k == Self::EMPTY {
            return;
        }
        let mut i = Self::hash(k) & self.mask;
        while self.keys[i] != k {
            if self.keys[i] == Self::EMPTY {
                return;
            }
            i = (i + 1) & self.mask;
        }
        self.values[i] = v;
    }

    pub fn remove(&mut self, k: u64) {
        if k == Self::EMPTY {
            return;
        }
        let mut i = Self::hash(k) & self.mask;
        while self.keys[i] != k {
            if self.keys[i] == Self::EMPTY {
                return;
            }
            i = (i + 1) & self.mask;
        }
        self.count -= 1;
        let mut j = i;
        loop {
            j = (j + 1) & self.mask;
            if self.keys[j] == Self::EMPTY {
                break;
            }
            let home = Self::hash(self.keys[j]) & self.mask;
            let between = if i <= j {
                i < home && home <= j
            } else {
                i < home || home <= j
            };
            if between {
                continue;
            }
            self.keys[i] = self.keys[j];
            self.values[i] = self.values[j];
            i = j;
        }
        self.keys[i] = Self::EMPTY;
        self.values[i] = -1;
    }

    pub fn clear(&mut self) {
        self.keys.fill(Self::EMPTY);
        self.values.fill(-1);
        self.count = 0;
    }

    fn rehash(&mut self, n: usize) {
        let old_keys = core::mem::replace(&mut self.keys, vec![Self::EMPTY; n]);
        let old_values = core::mem::replace(&mut self.values, vec![-1; n]);
        self.mask = n - 1;
        self.count = 0;
        for (k, v) in old_keys.into_iter().zip(old_values) {
            if k != Self::EMPTY {
                self.insert(k, v);
            }
        }
    }
}
