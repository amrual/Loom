use super::*;
use crate::binary::Constants;

const REALIGN_BUDGET: usize = 64;
const NEAR: usize = 8;
const COMPARED_DEPTH: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edit {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl Edit {
    pub fn is_nothing(self) -> bool {
        self.start == self.old_end && self.start == self.new_end
    }

    pub fn is_local(self, before: usize, now: usize) -> bool {
        (self.old_end - self.start) * 2 <= before && (self.new_end - self.start) * 2 <= now
    }

    pub(crate) fn compose(self, next: Self) -> Self {
        if self.is_nothing() {
            return next;
        }
        if next.is_nothing() {
            return self;
        }
        let start = self.start.min(next.start);
        if next.old_end <= self.new_end {
            Self {
                start,
                old_end: self.old_end,
                new_end: self.new_end - next.old_end + next.new_end,
            }
        } else {
            Self {
                start,
                old_end: self.old_end + (next.old_end - self.new_end),
                new_end: next.new_end,
            }
        }
    }

    pub fn place(self, row: usize) -> Option<usize> {
        if row < self.start {
            Some(row)
        } else if row >= self.old_end {
            Some(row - self.old_end + self.new_end)
        } else {
            None
        }
    }

    pub(crate) fn inserted(
        self,
        old: &[u64],
        shown: impl Iterator<Item = usize>,
        new: &[u64],
    ) -> std::ops::Range<usize> {
        let mut shown: Vec<_> = shown.filter_map(|row| Some((row, *old.get(row)?))).collect();
        shown.sort_unstable();
        let (Some(&(first, _)), Some(&(last, _))) = (shown.first(), shown.last()) else {
            return 0..0;
        };
        let keeps_key = |&(row, key): &(usize, u64)| {
            self.place(row).is_none_or(|row| new.get(row) == Some(&key))
        };
        let edit = if shown.iter().all(keeps_key) {
            self
        } else {
            Self {
                start: 0,
                old_end: old.len(),
                new_end: new.len(),
            }
        };
        let rows = &new[edit.start..edit.new_end];
        let mut keys: Vec<_> = shown.into_iter().map(|(_, key)| key).collect();
        keys.sort_unstable();
        let stays = |key: &u64| keys.binary_search(key).is_ok();
        let from = if first == 0 || first < edit.start {
            Some(0)
        } else {
            rows.iter().position(stays)
        };
        let to = if last + 1 == old.len() || last >= edit.old_end {
            Some(rows.len())
        } else {
            rows.iter().rposition(stays).map(|row| row + 1)
        };
        match (from, to) {
            (Some(from), Some(to)) => edit.start + from..edit.start + to,
            _ => 0..0,
        }
    }

    fn covering(self, count: usize, same: impl Fn(usize, usize) -> bool) -> Self {
        let compared = self.start.min(count - self.old_end);
        let mut before = compared..self.start;
        let mut after = self.old_end..count - compared;
        let start = before.find(|&i| !same(i, i)).unwrap_or(self.start);
        let moved = |i: usize| i - self.old_end + self.new_end;
        let old_end = after.rfind(|&i| !same(i, moved(i))).map_or(self.old_end, |i| i + 1);
        Self { start, old_end, new_end: moved(old_end) }
    }

    fn covering_slices(self, values: Values<'_>, old: &[Value], new: &[Value], count: usize) -> Self {
        let compared = self.start.min(count - self.old_end);
        let start = first_row_diff(values, &old[compared..self.start], &new[compared..self.start])
            .map_or(self.start, |off| compared + off);
        let after_len = (count - compared) - self.old_end;
        let old_end = last_row_diff(
            values,
            &old[self.old_end..self.old_end + after_len],
            &new[self.new_end..self.new_end + after_len],
        )
        .map_or(self.old_end, |off| self.old_end + off + 1);
        Self {
            start,
            old_end,
            new_end: old_end - self.old_end + self.new_end,
        }
    }

    pub(super) fn find(m: usize, n: usize, same: impl Fn(usize, usize) -> bool) -> Self {
        let limit = m.min(n);
        let edit = |start, old_end, new_end| Self {
            start,
            old_end,
            new_end,
        };
        let (mut front, mut back) = (0, 0);
        let (mut front_miss, mut back_miss) = (false, false);
        while front + back < limit {
            if !same(front, front) {
                front_miss = true;
                break;
            }
            front += 1;
            if front + back >= limit {
                break;
            }
            if !same(m - 1 - back, n - 1 - back) {
                back_miss = true;
                break;
            }
            back += 1;
        }
        if front_miss {
            let mut skipped = m.saturating_sub(n);
            let mut budget = REALIGN_BUDGET;
            while front + skipped < m - back && budget > 0 {
                let old = front + skipped;
                if same(old, old + n - m) {
                    return edit(front, old, old + n - m);
                }
                skipped += 1;
                budget -= 1;
            }
            if front + skipped < m - back {
                while front + back < limit && same(m - 1 - back, n - 1 - back) {
                    back += 1;
                }
            }
            return edit(front, m - back, n - back);
        }
        let mut start = front;
        if back_miss {
            start = (m - back).min(n - back);
            while start > front && !same(start - 1, start - 1) {
                start -= 1;
            }
        }
        edit(start, m - back, n - back)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Parts {
    pub edits: Vec<Edit>,
    pub touched: bool,
}

impl Parts {
    fn touched(rows: &[u32], covering: Edit) -> Self {
        let mut edits: Vec<Edit> = Vec::new();
        for row in rows.iter().map(|&row| row as usize).take_while(|&row| row < covering.old_end) {
            match edits.last_mut() {
                Some(last) if last.new_end == row => (last.old_end, last.new_end) = (row + 1, row + 1),
                _ => edits.push(Edit { start: row, old_end: row + 1, new_end: row + 1 }),
            }
        }
        let touched = covering.old_end == covering.new_end;
        if !touched {
            edits.push(Edit { start: covering.old_end, ..covering });
        }
        Self { edits, touched }
    }

    fn between(old: &[Value], new: &[Value], covering: Edit) -> Self {
        let Edit { start, old_end, new_end } = covering;
        let (mut i, mut j) = (start, start);
        let mut edits = Vec::new();
        let mut tries = REALIGN_BUDGET * REALIGN_BUDGET + old_end.max(new_end) - start;
        loop {
            let kept = super::changes::matching_prefix(&old[i..old_end], &new[j..new_end]);
            (i, j) = (i + kept, j + kept);
            if i == old_end && j == new_end {
                return Self { edits, touched: false };
            }
            let (before, now) = (old_end - i, new_end - j);
            let meets = |&(a, b): &(usize, usize)| {
                a < before && b < now && super::changes::same_handle(old[i + a], new[j + b])
            };
            let reach = REALIGN_BUDGET.min(before.max(now));
            let near = |far| (0..=far).flat_map(move |less| [(far, less), (less, far)]);
            let tail = (before.saturating_sub(now), now.saturating_sub(before));
            let (a, b) = Some(tail)
                .into_iter()
                .chain((1..=reach.min(NEAR)).flat_map(near))
                .chain((NEAR + 1..=reach).map(|far| (far, far)))
                .chain((NEAR + 1..=reach).flat_map(near))
                .take(if edits.len() < REALIGN_BUDGET { tries } else { 0 })
                .inspect(|_| tries -= 1)
                .find(meets)
                .unwrap_or((before, now));
            edits.push(Edit { start: j, old_end: j + a, new_end: j + b });
            (i, j) = (i + a, j + b);
        }
    }

    pub fn joined(self, place: bool, before: bool, count: usize) -> Vec<Edit> {
        let mut joined: Vec<Edit> = Vec::with_capacity(self.edits.len());
        for edit in self.edits.into_iter().filter(|edit| !edit.is_nothing()) {
            match joined.last_mut() {
                Some(last) if edit.start <= last.new_end || place && last.old_end != last.new_end => {
                    *last = last.compose(edit);
                }
                _ => joined.push(edit),
            }
        }
        for edit in joined.iter_mut().filter(|edit| before && edit.new_end < count) {
            (edit.old_end, edit.new_end) = (edit.old_end + 1, edit.new_end + 1);
        }
        joined
    }
}

pub(super) fn edit_from_touched(len: usize, touched: &[u32]) -> (Edit, Edit) {
    let start = touched[0] as usize;
    let end = *touched.last().unwrap() as usize + 1;
    let covering = Edit {
        start,
        old_end: end,
        new_end: end,
    };
    if end - start == 1 {
        return (covering, covering);
    }
    let back = len - end;
    let edit = if start <= back {
        let mut k = 0usize;
        while k < touched.len() && k < REALIGN_BUDGET && touched[k] as usize == start + k {
            k += 1;
        }
        if k < REALIGN_BUDGET && start + k < end {
            Edit {
                start,
                old_end: start + k,
                new_end: start + k,
            }
        } else {
            covering
        }
    } else {
        let mut k = touched.len();
        let mut s = end;
        while k > 0 && touched[k - 1] as usize == s - 1 {
            k -= 1;
            s -= 1;
        }
        Edit {
            start: s,
            old_end: end,
            new_end: end,
        }
    };
    (edit, covering)
}

pub(super) fn equal_rows<'a>(
    a: Values<'a>,
    seen: Value,
    b: Values<'a>,
    now: Value,
) -> impl Fn(usize, usize) -> bool + 'a {
    let (old, new) = (items(a, seen), items(b, now));
    let shared = std::ptr::eq(a.arena, b.arena);
    move |i, j| match (old, new) {
        (Some(old), Some(new)) => {
            shared && old[i] == new[j] || same(a, old[i], b, new[j], 0) == Some(true)
        }
        (None, None) => i == j,
        _ => false,
    }
}

#[inline(always)]
fn is_plain_same(value: Value, same_constants: bool) -> bool {
    match value {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Double(_) => true,
        Value::String(id) => same_constants && id.0 < crate::values::DYNAMIC,
        _ => false,
    }
}

#[cfg(test)]
thread_local! {
    static TEST_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn same(a: Values<'_>, x: Value, b: Values<'_>, y: Value, depth: usize) -> Option<bool> {
    #[cfg(test)]
    TEST_WALKS.with(|c| c.set(c.get() + 1));
    let same_constants = std::ptr::eq(a.constants, b.constants);
    let same_arena = std::ptr::eq(a.arena, b.arena) && same_constants;
    if x == y && (same_arena || is_plain_same(x, same_constants)) {
        return Some(true);
    }
    if depth > COMPARED_DEPTH {
        return None;
    }
    let all = |xs: &[Value], ys: &[Value]| {
        if xs.len() != ys.len() {
            return Some(false);
        }
        for (&x, &y) in xs.iter().zip(ys) {
            if x == y && (same_arena || is_plain_same(x, same_constants)) {
                continue;
            }
            let equal = match (x, y) {
                (Value::String(x), Value::String(y)) if depth < COMPARED_DEPTH => {
                    (same_constants && x == y && x.0 < crate::values::DYNAMIC)
                        || a.bytes(x).ok()? == b.bytes(y).ok()?
                }
                _ => same(a, x, b, y, depth + 1)?,
            };
            if !equal {
                return Some(false);
            }
        }
        Some(true)
    };
    Some(match (x, y) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Double(x), Value::Double(y)) => x == y || x.to_bits() == y.to_bits(),
        (Value::String(x), Value::String(y)) => {
            (same_constants && x == y && x.0 < crate::values::DYNAMIC)
                || a.string(x).ok()? == b.string(y).ok()?
        }
        (Value::List(x), Value::List(y)) => all(a.list(x).ok()?, b.list(y).ok()?)?,
        (Value::Record(x), Value::Record(y)) => {
            let ((ak, av), (bk, bv)) = (a.record(x).ok()?, b.record(y).ok()?);
            let keys_match = ak.len() == bk.len()
                && ((same_arena && (std::ptr::eq(ak.as_ptr(), bk.as_ptr()) || ak == bk))
                    || ak.iter().zip(bk).all(|(&x, &y)| {
                        (same_arena && x == y)
                            || (same_constants && x == y && x.0 < crate::values::DYNAMIC)
                            || a.string(x).ok() == b.string(y).ok()
                    }));
            keys_match && all(av, bv)?
        }
        (Value::Spans(x), Value::Spans(y)) => {
            let (x, y) = (a.spans(x).ok()?, b.spans(y).ok()?);
            let mut equal = x.plain == y.plain
                && x.runs.len() == y.runs.len()
                && ((same_arena && x.text == y.text)
                    || (same_constants && x.text == y.text && x.text.0 < crate::values::DYNAMIC)
                    || a.string(x.text).ok()? == b.string(y.text).ok()?);
            for (x, y) in x.runs.iter().zip(y.runs) {
                equal = equal
                    && x.location == y.location
                    && x.length == y.length
                    && same(a, x.attributes, b, y.attributes, depth + 1)?;
            }
            equal
        }
        _ => false,
    })
}

fn items(values: Values<'_>, list: Value) -> Option<&[Value]> {
    match list {
        Value::List(range) => values.list(range).ok(),
        _ => None,
    }
}

impl FrameState {
    pub(super) fn keep_seen(
        &mut self,
        before: &HashMap<InstanceId, rows::List>,
        prior: Option<Values<'_>>,
        constants: &Constants<'_>,
    ) -> Result<()> {
        for (id, list) in &mut self.lists {
            let Some(old) = before.get(id) else {
                continue;
            };
            if old.pending_edit.is_some() {
                continue;
            }
            let Some((seen, count)) = old.seen else {
                continue;
            };
            let Some(prior) = prior else {
                list.seen = Some((seen, count));
                continue;
            };
            let mark = self.arena.mark();
            let copy = prior.transfer(seen, &mut self.arena, 0)?;
            let values = Values {
                constants,
                arena: &self.arena,
            };
            let unchanged = count == list.count && items(values, copy) == items(values, list.items);
            list.seen = Some((if unchanged { list.items } else { copy }, count));
            if unchanged {
                self.arena.rewind(mark);
            }
        }
        Ok(())
    }
}

fn first_row_diff(values: Values<'_>, old: &[Value], new: &[Value]) -> Option<usize> {
    let n = old.len().min(new.len());
    let mut i = 0;
    while i < n {
        let matched = super::changes::matching_prefix(&old[i..n], &new[i..n]);
        i += matched;
        if i == n {
            return None;
        }
        if same(values, old[i], values, new[i], 0) != Some(true) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn last_row_diff(values: Values<'_>, old: &[Value], new: &[Value]) -> Option<usize> {
    let mut end = old.len().min(new.len());
    while end > 0 {
        let matched = super::changes::matching_suffix(&old[..end], &new[..end]);
        end -= matched;
        if end == 0 {
            return None;
        }
        let at = end - 1;
        if same(values, old[at], values, new[at], 0) != Some(true) {
            return Some(at);
        }
        end = at;
    }
    None
}

fn fast_patched_edit(
    m: usize,
    mut range: Range<usize>,
    trim: impl FnOnce(Range<usize>) -> Range<usize>,
    same_at: impl Fn(usize, usize) -> bool,
) -> (Edit, Edit) {
    range = trim(range);
    if range.start == range.end {
        let mid = m.div_ceil(2);
        let empty = Edit { start: mid, old_end: mid, new_end: mid };
        return (empty, empty);
    }
    let covering = Edit {
        start: range.start,
        old_end: range.end,
        new_end: range.end,
    };
    let edit = if range.end - range.start == 1 {
        covering
    } else {
        let back = m - range.end;
        if range.start <= back {
            let front = range.start;
            let mut skipped = 0;
            let mut budget = REALIGN_BUDGET;
            let mut found = None;
            while front + skipped < range.end && budget > 0 {
                let old = front + skipped;
                if same_at(old, old) {
                    found = Some(Edit {
                        start: front,
                        old_end: old,
                        new_end: old,
                    });
                    break;
                }
                skipped += 1;
                budget -= 1;
            }
            found.unwrap_or(covering)
        } else {
            let mut start = range.end;
            while start > range.start && !same_at(start - 1, start - 1) {
                start -= 1;
            }
            Edit {
                start,
                old_end: range.end,
                new_end: range.end,
            }
        }
    };
    debug_assert_eq!(
        (edit, covering),
        {
            let expected = Edit::find(m, m, &same_at);
            (expected, expected.covering(m, &same_at))
        }
    );
    (edit, covering)
}

impl Session<'_> {
    pub(crate) fn is_edited_in_place(&self, id: InstanceId) -> bool {
        self.frame.lists.get(&id).is_some_and(|list| list.is_edited_in_place)
    }

    pub fn row_edit(&mut self, id: InstanceId) -> Result<Option<Edit>> {
        Ok(self.row_edits(id)?.map(|(edit, ..)| edit))
    }

    pub(crate) fn row_edits(&mut self, id: InstanceId) -> Result<Option<(Edit, Edit, Parts)>> {
        let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
        let (seen, patched, pending, now, count) = (
            list.seen,
            list.patched.clone(),
            list.pending_edit,
            list.items,
            list.count,
        );
        if let Some((edit, covering)) = pending {
            let mut touched = None;
            if let Some(list) = self.frame.lists.get_mut(&id) {
                touched = list.pending_touched.take();
                list.pending_edit = None;
                list.patched = None;
                list.seen = Some((now, count));
            }
            let parts = touched.map_or_else(
                || Parts { edits: vec![covering], touched: false },
                |rows| Parts::touched(&rows, covering),
            );
            return Ok(Some((edit, covering, parts)));
        }
        let values = self.values();
        let edits = seen.map(|(seen, before)| {
            let m = before as usize;
            let n = count as usize;
            if m == n && super::changes::same_handle(seen, now) {
                let mid = m.div_ceil(2);
                let empty = Edit { start: mid, old_end: mid, new_end: mid };
                return (empty, empty, Parts::default());
            }
            let patched = patched.filter(|(base, range)| {
                *base == seen && m == n && range.start < range.end && range.end <= m
            });
            if let (Some(old), Some(new)) = (items(values, seen), items(values, now))
                && old.len() >= m
                && new.len() >= n
            {
                let same_at = |i: usize, j: usize| {
                    super::changes::same_handle(old[i], new[j])
                        || same(values, old[i], values, new[j], 0) == Some(true)
                };
                let (edit, covering) = if let Some((_, range)) = patched {
                    fast_patched_edit(
                        m,
                        range,
                        |mut r| {
                            match first_row_diff(values, &old[r.start..r.end], &new[r.start..r.end]) {
                                Some(off) => r.start += off,
                                None => r.start = r.end,
                            }
                            if r.start < r.end {
                                match last_row_diff(values, &old[r.start..r.end], &new[r.start..r.end]) {
                                    Some(off) => r.end = r.start + off + 1,
                                    None => r.end = r.start,
                                }
                            }
                            r
                        },
                        same_at,
                    )
                } else {
                    let edit = Edit::find(m, n, &same_at);
                    (edit, edit.covering_slices(values, old, new, m))
                };
                return (edit, covering, Parts::between(old, new, covering));
            }
            let same = equal_rows(values, seen, values, now);
            let (edit, covering) = if let Some((_, range)) = patched {
                fast_patched_edit(
                    m,
                    range,
                    |mut r| {
                        while r.start < r.end && same(r.start, r.start) {
                            r.start += 1;
                        }
                        while r.start < r.end && same(r.end - 1, r.end - 1) {
                            r.end -= 1;
                        }
                        r
                    },
                    &same,
                )
            } else {
                let edit = Edit::find(m, n, &same);
                (edit, edit.covering(m, same))
            };
            (edit, covering, Parts { edits: vec![covering], touched: false })
        });
        if let Some(list) = self.frame.lists.get_mut(&id) {
            list.seen = Some((now, count));
            list.patched = None;
        }
        Ok(edits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::values::Arena;

    #[test]
    fn a_row_compares_its_texts_in_one_walk() {
        let constants = Constants::from_strings(vec!["id", "title", "note"]);
        let (mut before, mut after) = (Arena::default(), Arena::default());
        before.app = true;
        after.app = true;
        let row = |arena: &mut Arena, note: &str| {
            Input::Record(&[("id", Input::Int(7)), ("title", Input::Text("a chat")), ("note", Input::Text(note))])
                .value(&constants, arena)
                .unwrap()
        };
        let old = row(&mut before, "hello");
        let equal = row(&mut after, "hello");
        let changed = row(&mut after, "bye");
        let a = Values { constants: &constants, arena: &before };
        let b = Values { constants: &constants, arena: &after };

        TEST_WALKS.with(|c| c.set(0));
        assert_eq!(same(a, old, b, equal, 0), Some(true));
        assert_eq!(TEST_WALKS.with(|c| c.get()), 1);
        assert_eq!(same(a, old, b, changed, 0), Some(false));
        assert_eq!(same(a, old, b, equal, COMPARED_DEPTH), None);
    }

    #[test]
    fn same_handles_shared_and_distinct_arenas_and_constants() {
        let c1 = Constants::from_strings(vec!["id", "text", "alpha"]);
        let c2 = Constants::from_strings(vec!["other", "text", "beta"]);
        let mut a1 = Arena::default();
        a1.app = true;
        let mut a2 = Arena::default();
        a2.app = true;

        let make = |c: &Constants<'_>, a: &mut Arena, text: &str, dyn_key: &str| {
            Input::Record(&[
                ("id", Input::Int(7)),
                ("text", Input::Text(text)),
                (dyn_key, Input::Double(f64::NAN)),
            ])
            .value(c, a)
            .unwrap()
        };
        let r1 = make(&c1, &mut a1, "alpha", "extra");
        let r2 = make(&c1, &mut a1, "alpha", "extra");
        let r3 = make(&c1, &mut a1, "alpha", "other_key");
        let r4 = make(&c1, &mut a2, "alpha", "extra");
        let r5 = make(&c2, &mut a2, "beta", "extra");

        let v1 = Values { constants: &c1, arena: &a1 };
        let v2_same_c = Values { constants: &c1, arena: &a2 };
        let v2_diff_c = Values { constants: &c2, arena: &a2 };

        assert_eq!(same(v1, r1, v1, r2, 0), Some(true));
        assert_eq!(same(v1, r1, v1, r3, 0), Some(false));
        assert_eq!(same(v1, r1, v2_same_c, r4, 0), Some(true));
        assert_eq!(same(v1, r1, v2_diff_c, r5, 0), Some(false));
        assert_eq!(
            same(
                v1,
                Value::String(StringId(0)),
                v2_diff_c,
                Value::String(StringId(0)),
                0,
            ),
            Some(false)
        );
        assert_eq!(
            same(
                v1,
                Value::String(StringId(1)),
                v2_diff_c,
                Value::String(StringId(1)),
                0,
            ),
            Some(true)
        );
    }

    #[test]
    fn covering_slices_matches_covering_across_doubles_distinct_handles_and_structural_edits() {
        let constants = Constants::from_strings(vec!["id", "val"]);
        let mut arena = Arena::default();
        arena.app = true;

        let make_rec = |arena: &mut Arena, id: i64, val: f64| {
            Input::Record(&[("id", Input::Int(id)), ("val", Input::Double(val))])
                .value(&constants, arena)
                .unwrap()
        };
        let nan_a = f64::from_bits(0x7ff8_0000_0000_0001);
        let nan_b = f64::from_bits(0x7ff8_0000_0000_0002);

        let base: Vec<Value> = (0..18).map(|i| make_rec(&mut arena, i, i as f64)).collect();
        let dup2 = make_rec(&mut arena, 2, 2.0);
        let dup15 = make_rec(&mut arena, 15, 15.0);
        let changed4 = make_rec(&mut arena, 4, 400.0);
        let changed13 = make_rec(&mut arena, 13, 1300.0);
        let extra_a = make_rec(&mut arena, 100, 1.0);
        let extra_b = make_rec(&mut arena, 101, 2.0);

        let mut same_len_multi = base.clone();
        same_len_multi[2] = dup2;
        same_len_multi[4] = changed4;
        same_len_multi[13] = changed13;
        same_len_multi[15] = dup15;

        let mut appended = base.clone();
        appended[2] = dup2;
        appended.push(extra_a);
        appended.push(extra_b);

        let mut prepended = vec![extra_a, extra_b];
        prepended.extend_from_slice(&base);
        prepended[17] = dup15;

        let mut removed = base.clone();
        removed.remove(6);
        removed.remove(6);

        let mut moved = base.clone();
        let item = moved.remove(14);
        moved.insert(3, item);

        let doubles_a = vec![
            Value::Double(-0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(2.0),
            Value::Double(nan_a),
            Value::Double(3.0),
        ];
        let doubles_b = vec![
            Value::Double(0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(9.0),
            Value::Double(nan_b),
            Value::Double(3.0),
        ];
        let doubles_same = vec![
            Value::Double(0.0),
            Value::Double(nan_a),
            Value::Double(1.0),
            Value::Double(2.0),
            Value::Double(nan_a),
            Value::Double(3.0),
        ];

        let values = Values { constants: &constants, arena: &arena };
        let pairs: &[(&[Value], &[Value])] = &[
            (&base, &base),
            (&base, &same_len_multi),
            (&base, &appended),
            (&base, &prepended),
            (&base, &removed),
            (&base, &moved),
            (&doubles_a, &doubles_b),
            (&doubles_a, &doubles_same),
        ];

        for &(old, new) in pairs {
            let same_fn = |i: usize, j: usize| {
                old[i] == new[j] || same(values, old[i], values, new[j], 0) == Some(true)
            };
            let edit = Edit::find(old.len(), new.len(), &same_fn);
            let want = edit.covering(old.len(), &same_fn);
            let got = edit.covering_slices(values, old, new, old.len());
            assert_eq!(got, want);
        }

        assert_eq!(first_row_diff(values, &doubles_a, &doubles_same), None);
        assert_eq!(last_row_diff(values, &doubles_a, &doubles_same), None);
        assert_eq!(first_row_diff(values, &doubles_a, &doubles_b), Some(3));
        assert_eq!(last_row_diff(values, &doubles_a, &doubles_b), Some(4));
    }
}
