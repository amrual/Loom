use std::ops::{Deref, DerefMut};

pub(super) struct WindowTable<T> {
    storage: Vec<T>,
    scratch: Vec<T>,
    start: usize,
}

impl<T> Default for WindowTable<T> {
    fn default() -> Self {
        Self {
            storage: Vec::new(),
            scratch: Vec::new(),
            start: 0,
        }
    }
}

impl<T> Deref for WindowTable<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.storage[self.start..]
    }
}

impl<T> DerefMut for WindowTable<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.storage[self.start..]
    }
}

impl<'a, T> IntoIterator for &'a WindowTable<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: Copy> WindowTable<T> {
    pub(super) fn clear(&mut self) {
        self.storage.clear();
        self.scratch.clear();
        self.start = 0;
    }

    pub(super) fn capacity_bytes(&self) -> usize {
        (self.storage.capacity() + self.scratch.capacity()) * size_of::<T>()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.storage.truncate(self.start + len);
    }

    pub(super) fn push(&mut self, value: T) {
        if self.storage.len() == self.storage.capacity() && self.start != 0 {
            self.pack();
        }
        self.storage.push(value);
    }

    pub(super) fn extend_from_slice(&mut self, values: &[T]) {
        if values.len() > self.storage.capacity() - self.storage.len() && self.start != 0 {
            self.pack();
        }
        self.storage.extend_from_slice(values);
    }

    pub(super) fn extend_from_within(&mut self, range: std::ops::Range<usize>) {
        let len = range.end - range.start;
        if len > self.storage.capacity() - self.storage.len() && self.start != 0 {
            self.pack();
        }
        let s = self.start;
        self.storage.extend_from_within(s + range.start..s + range.end);
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        if additional > self.storage.capacity() - self.storage.len() && self.start != 0 {
            self.pack();
        }
        self.storage.reserve(additional);
    }

    fn pack(&mut self) {
        let len = self.len();
        self.storage.copy_within(self.start.., 0);
        self.storage.truncate(len);
        self.start = 0;
    }

    pub(super) fn for_reorder(&mut self, len: usize) -> (&mut [T], &mut Vec<T>) {
        if len > self.len() {
            self.reserve(len - self.len());
            self.storage.resize(self.start + len, self.storage[self.start]);
        }
        (&mut self.storage[self.start..], &mut self.scratch)
    }

    pub(super) fn slide(&mut self, prefix: usize, spans: &[(u32, u32)], len: usize) -> bool {
        let first = spans[0].0 as usize;
        if first <= prefix || prefix >= len / 2 {
            return false;
        }
        if let [(a, b), (c, d), rest @ ..] = spans
            && *c as usize == prefix
            && *d <= *a
            && *b as usize == self.len()
            && rest.len() <= 1
            && rest.first().is_none_or(|(x, y)| x >= d && y <= a)
        {
            let added = (*b - *a) as usize;
            let head = self.start;
            if head < added {
                let room = (self.storage.capacity() - self.storage.len()).min(self.len() / 2);
                if room < added * 2 {
                    return false;
                }
                let end = self.storage.len();
                let split = end - room;
                self.storage.extend_from_within(split..);
                self.storage.copy_within(head + prefix..split, head + prefix + room);
                self.start += room;
            }
            let start = self.start;
            self.start -= added;
            self.storage.copy_within(head..head + prefix, self.start);
            self.storage
                .copy_within(start + first.., self.start + prefix);
            if let [(x, y)] = rest {
                self.storage.copy_within(
                    start + *x as usize..start + *y as usize,
                    start + *d as usize,
                );
            }
            self.truncate(len);
            return true;
        }
        if let [(_, kept), (added, end), (below, last)] = spans
            && below == kept
            && added == last
            && *end as usize == self.len()
        {
            self[*below as usize..].rotate_left((last - below) as usize);
        } else {
            let mut next = first;
            for &(a, b) in spans {
                if a as usize != next {
                    return false;
                }
                next = b as usize;
            }
        }
        let offset = first - prefix;
        self.copy_within(..prefix, offset);
        self.start += offset;
        self.truncate(len);
        true
    }
}
