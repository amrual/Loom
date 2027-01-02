use super::box_model::Size;
use super::page::{HintChange, PreviousHints};
use super::style::max;
use super::tree::{NIL, Point};
use crate::hashing::Map;
use crate::session::Edit;
use std::ops::Range;

pub const NONE_ROW: usize = usize::MAX;
pub const DEFAULT_ROW: f64 = 44.0;

#[inline(always)]
pub fn stored(height: f64) -> f64 {
    if height == 0.0 { -0.0 } else { height }
}

#[inline(always)]
pub(super) fn from_hint(height: f64) -> f64 {
    if height >= 0. { stored(height) } else { 0. }
}

fn prior_hint(changes: &[HintChange], old: usize, hint: &impl Fn(usize) -> f64) -> f64 {
    let index = changes.partition_point(|change| matches!(change, HintChange::Row(at, _) if *at < old));
    match changes.get(index) {
        Some(HintChange::Row(at, before)) if *at == old => from_hint(*before),
        _ => hint(old),
    }
}

#[inline(always)]
pub fn is_measured(height: f64) -> bool {
    height.to_bits() != 0
}

#[inline(always)]
pub fn known(height: f64, estimate: f64) -> f64 {
    if is_measured(height) { height } else { estimate }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cells {
    pub columns: usize,
    pub width: f64,
    pub spacing: f64,
    pub row_spacing: f64,
    pub total: f64,
    pub height: f64,
}

impl Cells {
    #[inline(always)]
    pub fn x(&self, column: usize) -> f64 {
        column as f64 * (self.width + self.spacing)
    }
}

pub struct Rows {
    pub elements: Vec<u32>,
    pub offsets: Vec<f64>,
    pub heights: Vec<f64>,
    pub headers: Vec<usize>,
    pub estimate: f64,
    pub header_estimate: f64,
    pub base: f64,
    pub total: f64,
    pub valid: bool,
    pub offsets_placed: bool,
    pub placed: bool,
    pub full_grid: bool,
    pub placed_origin: Point,
    pub placed_width: f64,
    pub placed_proposal: Size,
    pub place_from: usize,
    pub place_through: Option<usize>,
    pub reflow_from: usize,
    pub reflow_through: Option<usize>,
    pub cells: Option<Cells>,
    pub anchor: Option<GridAnchor>,
    pub pinned: u32,
}

#[derive(Clone, Debug)]
pub struct GridAnchor {
    pub scroll: u32,
    pub offset: f64,
    pub candidates: Vec<(u32, usize, f64)>,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            elements: Vec::new(),
            offsets: Vec::new(),
            heights: Vec::new(),
            headers: Vec::new(),
            estimate: 0.0,
            header_estimate: 0.0,
            base: 0.0,
            total: 0.0,
            valid: false,
            offsets_placed: false,
            placed: false,
            full_grid: false,
            placed_origin: Point::default(),
            placed_width: 0.0,
            placed_proposal: Size::default(),
            place_from: NONE_ROW,
            place_through: None,
            reflow_from: NONE_ROW,
            reflow_through: None,
            cells: None,
            anchor: None,
            pinned: NIL,
        }
    }
}

enum Queue {
    Empty,
    One(usize),
    Many { head: usize, tail: usize },
}

struct Waiting {
    by_key: Map<u64, Queue>,
    links: Vec<(usize, usize)>,
}

impl Waiting {
    fn of(known: &[u64], among: impl IntoIterator<Item = usize>, capacity: usize) -> Self {
        let mut by_key: Map<u64, Queue> = if capacity == 0 {
            Map::default()
        } else {
            Map::with_capacity_and_hasher(capacity, Default::default())
        };
        let mut links = Vec::new();
        for at in among {
            by_key
                .entry(known[at])
                .and_modify(|queue| match queue {
                    Queue::Empty => *queue = Queue::One(at),
                    Queue::One(first) => {
                        let head = links.len();
                        let tail = head + 1;
                        links.push((*first, tail));
                        links.push((at, usize::MAX));
                        *queue = Queue::Many { head, tail };
                    }
                    Queue::Many { tail, .. } => {
                        let next = links.len();
                        links[*tail].1 = next;
                        links.push((at, usize::MAX));
                        *tail = next;
                    }
                })
                .or_insert(Queue::One(at));
        }
        Self { by_key, links }
    }

    fn pop(&mut self, key: u64) -> Option<usize> {
        let queue = self.by_key.get_mut(&key)?;
        match queue {
            Queue::Empty => None,
            Queue::One(at) => {
                let first = *at;
                *queue = Queue::Empty;
                Some(first)
            }
            Queue::Many { head, .. } => {
                let (at, next) = self.links[*head];
                if next == usize::MAX {
                    *queue = Queue::Empty;
                } else {
                    *head = next;
                }
                Some(at)
            }
        }
    }
}

struct Sources {
    aligned: Range<usize>,
    rest: Vec<usize>,
}

impl Sources {
    fn get(&self, at: usize) -> Option<usize> {
        if at < self.aligned.len() {
            return Some(self.aligned.start + at);
        }
        self.rest.get(at - self.aligned.len()).copied().filter(|&i| i != usize::MAX)
    }
}

impl Rows {
    fn sources(&self, known: &[u64], old: Range<usize>, keys: &[u64], in_place: bool) -> Sources {
        let prefix = if in_place {
            known[old.clone()].iter().zip(keys).take_while(|(a, b)| a == b).count()
        } else {
            0
        };
        let aligned = old.start..old.start + prefix;
        let old = aligned.end..old.end;
        let keys = &keys[prefix..];
        if old.is_empty() || keys.is_empty() {
            return Sources { aligned, rest: Vec::new() };
        }
        let mut sources = vec![usize::MAX; keys.len()];
        let mut waiting = if in_place {
            let mut left = Vec::new();
            let mut next = old.start;
            for (source, key) in sources.iter_mut().zip(keys) {
                let rest = &known[next..old.end];
                if rest.first() != Some(key) && rest.get(1) == Some(key) {
                    left.push(next);
                    next += 1;
                }
                if known[next..old.end].first() == Some(key) {
                    *source = next;
                    next += 1;
                }
            }
            let capacity = left.len() + (old.end - next);
            Waiting::of(known, left.into_iter().chain(next..old.end), capacity)
        } else {
            let is_built = |&at: &usize| self.elements.get(at).is_some_and(|&row| row != NIL);
            Waiting::of(known, old.filter(is_built), 0)
        };
        for (source, &key) in sources.iter_mut().zip(keys) {
            if *source == usize::MAX && let Some(index) = waiting.pop(key) {
                *source = index;
            }
        }
        Sources { aligned, rest: sources }
    }

    pub fn count(&self) -> usize {
        self.elements.len()
    }

    pub fn resolved_estimate(&self) -> f64 {
        if self.estimate > 0.0 { self.estimate } else { DEFAULT_ROW }
    }

    pub fn invalidate_offsets(&mut self) {
        self.valid = false;
        self.offsets_placed = false;
    }

    pub fn request_reflow(&mut self, first: usize, last: usize, count_changed: bool) {
        let shifts = count_changed && self.reflow_from != NONE_ROW;
        self.reflow_from = self.reflow_from.min(first);
        self.reflow_through = if shifts {
            Some(NONE_ROW)
        } else {
            Some(self.reflow_through.map_or(last, |r| r.max(last)))
        };
    }

    pub fn follow(
        &mut self,
        known: &[u64],
        keys: &[u64],
        count: usize,
        edit: Option<Edit>,
        in_place: bool,
        hint: impl Fn(usize) -> f64,
    ) {
        self.follow_with_hints(known, keys, count, edit, in_place, hint, None);
    }

    pub(super) fn follow_with_hints(
        &mut self,
        known: &[u64],
        keys: &[u64],
        count: usize,
        edit: Option<Edit>,
        in_place: bool,
        hint: impl Fn(usize) -> f64,
        history: Option<&PreviousHints>,
    ) {
        if let Some(anchor) = &mut self.anchor
            && known.len() == self.elements.len() && keys.len() == count
        {
            anchor.candidates.retain_mut(|(row, at, _)| {
                let Some(key) = known.get(*at) else {
                    return false;
                };
                let Some(next) = keys
                    .get(*at)
                    .filter(|k| *k == key)
                    .map(|_| *at)
                    .or_else(|| keys.iter().position(|k| k == key))
                else {
                    return false;
                };
                *row = NIL;
                *at = next;
                true
            });
            if anchor.candidates.is_empty() {
                self.anchor = None;
            }
        }
        let laid = self.offsets.len() == self.heights.len() && self.valid;
        let steady = laid && self.heights.len() == known.len() && !known.is_empty() && count > 0;
        let (previous, sparse): (&[f64], Option<&[HintChange]>) = match history {
            Some(PreviousHints::Full(old)) => (old, None),
            Some(PreviousHints::Changes(changes)) if !matches!(changes.first(), Some(HintChange::Range(..))) => {
                (&[], Some(changes))
            }
            _ => (&[], None),
        };
        let refresh = !previous.is_empty() && keys.len() == count;
        let changed = |old: usize, after: f64| {
            previous.len() != known.len() || from_hint(previous[old]).to_bits() != after.to_bits()
        };
        let middle = edit
            .filter(|edit| !refresh && steady && keys.len() == count && (in_place || edit.is_local(known.len(), count)))
            .is_some_and(|edit| self.splice(known, keys, edit, in_place, &hint, sparse));
        if refresh && steady && known == keys {
            for at in 0..count {
                let after = hint(at);
                if after.to_bits() != self.heights[at].to_bits() && changed(at, after) {
                    self.replace_height(at, after);
                }
            }
        } else if !middle {
            let sources = self.sources(known, 0..known.len(), keys, in_place || refresh);
            let retained = |at: usize| {
                let old = sources.get(at)?;
                let &height = self.heights.get(old)?;
                if let Some(changes) = sparse {
                    let after = hint(at);
                    if prior_hint(changes, old, &hint).to_bits() != after.to_bits() {
                        return Some(after);
                    }
                } else if refresh {
                    let after = hint(at);
                    if changed(old, after) {
                        return Some(after);
                    }
                }
                Some(height)
            };
            self.heights = (0..count).map(|at| retained(at).unwrap_or_else(|| hint(at))).collect();
            self.offsets.clear();
            self.valid = false;
            self.placed = false;
            self.full_grid = false;
        }
        self.elements.clear();
        if count > self.elements.capacity() {
            self.elements.reserve_exact(count + (count / 8).max(64));
        }
        self.elements.resize(count, NIL);
    }

    fn replace_height(&mut self, at: usize, after: f64) {
        if self.elements[at] != NIL {
            self.placed = false;
        }
        self.heights[at] = after;
        self.request_reflow(at, at, false);
    }

    fn splice(
        &mut self,
        known: &[u64],
        keys: &[u64],
        edit: Edit,
        in_place: bool,
        hint: impl Fn(usize) -> f64,
        sparse: Option<&[HintChange]>,
    ) -> bool {
        let Edit { start, old_end, new_end } = edit;
        let kept = if in_place && sparse.is_some() {
            known[..start] == keys[..start] && known[old_end..] == keys[new_end..]
        } else {
            (0..start).chain(old_end..known.len()).all(|at| {
                let now = edit.place(at).unwrap_or(at);
                self.elements[at] == NIL || known[at] == keys[now]
            })
        };
        if !kept {
            return false;
        }
        if let Some(changes) = sparse
            && old_end == new_end
            && known[start..old_end] == keys[start..new_end]
        {
            for change in changes {
                if let HintChange::Row(at, _) = *change {
                    let after = hint(at);
                    if after.to_bits() != self.heights[at].to_bits() {
                        self.replace_height(at, after);
                    }
                }
            }
            return true;
        }
        let sources = self.sources(known, start..old_end, &keys[start..new_end], in_place);
        let middle: Vec<f64> = (start..new_end)
            .map(|at| {
                let hinted = hint(at);
                match sources.get(at - start) {
                    Some(old) if sparse.is_some_and(|changes| prior_hint(changes, old, &hint).to_bits() == hinted.to_bits()) => {
                        self.heights[old]
                    }
                    Some(old) if sparse.is_none() && !is_measured(hinted) => self.heights[old],
                    Some(old) if self.heights[old].to_bits() != hinted.to_bits() => {
                        self.placed = false;
                        hinted
                    }
                    _ => hinted,
                }
            })
            .collect();
        if new_end > old_end {
            crate::values::room(&mut self.heights, new_end - old_end);
        }
        self.heights.splice(start..old_end, middle);
        let moved = old_end != new_end;
        if moved {
            if new_end > old_end {
                crate::values::room(&mut self.offsets, new_end - old_end);
            }
            self.offsets.splice(start..old_end, std::iter::repeat_n(0.0, new_end - start));
        }
        if new_end > start || old_end > start {
            self.request_reflow(start, new_end.saturating_sub(1), moved);
        }
        true
    }

    pub fn clear_reflow(&mut self) {
        self.reflow_from = NONE_ROW;
        self.reflow_through = None;
    }

    pub fn shift(&mut self, by: f64) {
        for offset in &mut self.offsets {
            *offset += by;
        }
        self.base += by;
        self.total += by;
        self.placed = false;
        self.full_grid = false;
    }

    pub fn sync_total(&mut self) {
        let count = self.offsets.len();
        self.full_grid = false;
        self.total = if count == 0 || self.heights.len() != count {
            self.base
        } else {
            self.offsets[count - 1] + known(self.heights[count - 1], self.resolved_estimate())
        };
    }

    pub fn finish_placement(&mut self, origin: Point, width: f64, proposal: Size) {
        self.placed = true;
        self.place_from = NONE_ROW;
        self.place_through = None;
        self.placed_origin = origin;
        self.placed_width = width;
        self.placed_proposal = proposal;
    }

    pub fn refill(&mut self, spacing: f64) {
        let n = self.count();
        if n == 0 || self.heights.len() != n {
            return;
        }
        let estimate = self.resolved_estimate();
        self.offsets.resize(n, 0.0);
        let scale = -0.5 * estimate;
        let bias = 0.5 * estimate + spacing;
        let mut running = 0.0;
        let mut extent = 0.0;
        let mut first_short = None;
        for (index, (&height, offset)) in self.heights.iter().zip(&mut self.offsets).enumerate() {
            if first_short.is_none() && height < 0.25 && is_measured(height) {
                first_short = Some(index);
            }
            extent = (if height >= 0.25 { 1.0 } else { -1.0 }) * scale + bias + height;
            *offset = if self.base == 0.0 { running } else { running + self.base };
            running += extent;
        }
        self.full_grid = false;
        self.total = self.offsets[n - 1] + extent - spacing;
        if let Some(short) = first_short {
            self.reflow(short, self.offsets[short], n - 1, spacing);
        }
    }

    pub fn reflow(&mut self, from: usize, start: f64, through: usize, spacing: f64) -> bool {
        let count = self.offsets.len();
        if count != self.heights.len() || from >= count || through < from {
            return false;
        }
        let estimate = self.resolved_estimate();
        let end = through.min(count - 1) + 1;
        let mut y = start;
        for (offset, &height) in self.offsets[from..end].iter_mut().zip(&self.heights[from..end]) {
            *offset = y;
            y += known(height, estimate) + spacing;
        }
        self.full_grid = false;
        if end == count {
            self.total = y - spacing;
            return false;
        }
        let shift = y - self.offsets[end];
        if shift == 0.0 {
            return false;
        }
        self.total += shift;
        for offset in &mut self.offsets[end..] {
            *offset += shift;
        }
        true
    }

    pub fn section_start(&self, index: usize) -> (usize, bool) {
        let after = self.headers.partition_point(|&h| h <= index);
        match after.checked_sub(1).map(|at| self.headers[at]) {
            None => (0, false),
            Some(header) if header == index => (index, true),
            Some(header) => (header + 1, false),
        }
    }

    pub fn row_start(&self, index: usize) -> usize {
        let Some(cells) = self.cells else { return index };
        let (start, header) = self.section_start(index);
        if header { index } else { start + (index - start) / cells.columns * cells.columns }
    }

    pub fn column(&self, index: usize, columns: usize) -> Option<usize> {
        if self.headers.is_empty() {
            return Some(index % columns);
        }
        let (start, header) = self.section_start(index);
        (!header).then(|| (index - start) % columns)
    }

    pub fn has_taller_sibling(&self, height: f64, index: usize, columns: usize) -> bool {
        let Some(column) = self.column(index, columns) else { return false };
        let first = index - column;
        let after = self.headers.partition_point(|&h| h <= index);
        let end = self.headers.get(after).copied().unwrap_or(usize::MAX);
        let limit = (first + columns).min(end).min(self.heights.len());
        (first..limit).any(|i| i != index && self.heights[i] >= height)
    }

    pub fn each_cell(&mut self, mut height: impl FnMut(usize, f64) -> f64) {
        let mut headers = self.headers.iter().copied().peekable();
        for (index, slot) in self.heights.iter_mut().enumerate() {
            if headers.next_if_eq(&index).is_none() {
                *slot = height(index, *slot);
            }
        }
        self.full_grid = false;
    }

    pub fn fill_grid(&mut self, from: usize, g: &Cells) {
        let n = self.heights.len();
        self.offsets.resize(n, 0.0);
        self.full_grid = false;
        if n == 0 {
            self.total = 0.0;
            return;
        }
        let estimate = if g.height > 0.0 { g.height } else { self.resolved_estimate() };
        let header_estimate =
            if self.header_estimate > 0.0 { self.header_estimate } else { estimate };
        let uniform = g.height > 0.0;
        let row_start = if from == 0 { 0 } else { self.row_start(from.min(n - 1)) };
        let mut y = 0.0;
        if row_start > 0 {
            let start = self.row_start(row_start - 1);
            let header = start == row_start - 1 && self.section_start(start).1;
            let tallest = if uniform && !header {
                g.height
            } else {
                let guess = if header { header_estimate } else { estimate };
                self.heights[start..row_start].iter().fold(0.0, |tallest, &height| max(tallest, known(height, guess)))
            };
            y = self.offsets[start] + tallest + g.row_spacing;
        }
        let columns = g.columns;
        let first = self.headers.partition_point(|&h| h < row_start);
        let mut i = row_start;
        for section in first..=self.headers.len() {
            let end = self.headers.get(section).copied().unwrap_or(n);
            if uniform && end == n {
                let pitch = g.height + g.row_spacing;
                let first_index = i;
                let rows = (n - i).div_ceil(columns);
                for (row, line) in self.offsets[i..n].chunks_mut(columns).enumerate() {
                    let offset = if first_index == 0 {
                        row as f64 * pitch
                    } else {
                        y + row as f64 * pitch
                    };
                    line.fill(offset);
                }
                y += rows as f64 * pitch;
                break;
            }
            while i < end {
                let stop = (i + columns).min(end);
                self.offsets[i..stop].fill(y);
                let mut tallest = g.height;
                if !uniform {
                    tallest = 0.0;
                    for &height in &self.heights[i..stop] {
                        tallest = max(tallest, known(height, estimate));
                    }
                }
                y += tallest + g.row_spacing;
                i = stop;
            }
            if i < n {
                self.offsets[i] = y;
                y += known(self.heights[i], header_estimate) + g.row_spacing;
                i += 1;
            }
        }
        self.total = max(0.0, y - g.row_spacing);
        self.full_grid = uniform && row_start == 0 && !self.headers.is_empty();
    }

    pub(crate) fn covering_rows(&self, clip: crate::model::Frame, origin: f64, travel: f64) -> Option<crate::model::Frame> {
        let top = clip.y - origin;
        let bottom = top + clip.height;
        if clip.height <= 0. || bottom <= self.base || top >= self.total {
            return None;
        }
        let mut first = self.index_at(top)?;
        let mut end = self.offsets.partition_point(|&y| y < bottom);
        let prepared = |i: usize| self.elements[i] != NIL && self.heights.get(i).is_some_and(|&h| is_measured(h));
        for _ in 0..4 {
            if travel > 0. && end < self.count() && prepared(end) && self.offsets[end] - bottom < clip.height * 0.4 {
                end += 1;
            } else if travel < 0. && first > 0 && prepared(first - 1) && top - self.offsets[first] < clip.height * 0.4 {
                first -= 1;
            } else {
                break;
            }
        }
        let above = (top - self.offsets[first]).clamp(0., clip.height);
        let below = (self.offsets.get(end).copied().unwrap_or(self.total) - bottom).clamp(0., clip.height);
        Some(crate::model::Frame { y: clip.y - above, height: clip.height + above + below, ..clip })
    }

    pub fn index_at(&self, y: f64) -> Option<usize> {
        if self.offsets.is_empty() || self.offsets.len() != self.count() {
            return None;
        }
        Some(self.offsets.partition_point(|&offset| offset <= y).saturating_sub(1))
    }

    pub fn has_cells(&self) -> bool {
        self.cells.is_some()
    }

    pub fn cell_at(&self, point: Point) -> Option<usize> {
        let cells = self.cells?;
        let last = self.index_at(max(point.y, *self.offsets.first()?))?;
        let (start, is_header) = self.section_start(last);
        if is_header {
            return Some(last);
        }
        let start = last - (last - start) % cells.columns;
        let pitch = cells.width + cells.spacing;
        if pitch == 0.0 || point.x.is_nan() {
            return Some(start);
        }
        let column = ((point.x + cells.spacing / 2.0) / pitch).clamp(0.0, (cells.columns - 1) as f64) as usize;
        Some((start + column).min(last))
    }
}

#[cfg(test)]
mod hint_tests {
    use super::*;

    fn apply_reflow(rows: &mut Rows) {
        let from = rows.reflow_from;
        let through = rows.reflow_through.unwrap().min(rows.count() - 1).max(from);
        let start = if from == 0 {
            rows.base
        } else {
            rows.offsets[from - 1] + rows.heights[from - 1]
        };
        rows.reflow(from, start, through, 0.0);
        rows.clear_reflow();
    }

    #[test]
    fn a_collapsed_row_replaces_an_unknown_height_even_when_the_key_stays() {
        let mut rows = Rows::default();
        rows.elements = vec![NIL; 3];
        rows.heights = vec![10., 0., 30.];
        rows.offsets = vec![0., 10., 54.];
        rows.estimate = 44.;
        rows.total = 84.;
        rows.valid = true;
        rows.placed = true;
        let keys = [1, 2, 3];
        rows.follow(&keys, &keys, 3, Some(Edit { start: 1, old_end: 2, new_end: 2 }), true, |at| {
            assert_eq!(at, 1);
            stored(0.)
        });
        apply_reflow(&mut rows);
        assert!(is_measured(rows.heights[1]));
        assert_eq!(rows.offsets, [0., 10., 10.]);
        assert_eq!(rows.total, 40.);
    }

    #[test]
    fn refreshed_hints_follow_keys_and_keep_unrelated_measurements() {
        let mut rows = Rows::default();
        rows.elements = vec![NIL; 3];
        rows.heights = vec![30., stored(0.), 20.];
        rows.offsets = vec![0., 30., 30.];
        rows.valid = true;
        let hints = [20., 25., 20.];
        let previous = PreviousHints::Full(vec![20.; 3]);
        rows.follow_with_hints(&[1, 2, 3], &[2, 3, 1], 3, None, true, |i| hints[i], Some(&previous));
        assert_eq!(rows.heights, [0., 25., 30.]);
        assert!(is_measured(rows.heights[0]));
    }

    #[test]
    fn replacing_a_realized_height_with_a_hint_requires_measurement() {
        let mut rows = Rows::default();
        rows.elements = vec![3, 4];
        rows.heights = vec![82.0, 10.0];
        rows.offsets = vec![0.0, 82.0];
        rows.valid = true;
        rows.placed = true;
        rows.follow(&[1, 2], &[1, 2], 2, Some(Edit {start: 0, old_end: 1, new_end: 1}), false, |_| 81.0);
        assert!(!rows.placed);
        assert_eq!(rows.heights, [81.0, 10.0]);
    }

    #[test]
    fn deletion_reflows_the_rows_after_the_removed_range() {
        let mut rows = Rows::default();
        rows.elements = (0..6).collect();
        rows.heights = vec![10.0; 6];
        rows.offsets = vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        rows.valid = true;
        rows.placed = true;
        rows.follow(
            &[0, 1, 2, 3, 4, 5],
            &[0, 1, 4, 5],
            4,
            Some(Edit {
                start: 2,
                old_end: 4,
                new_end: 2,
            }),
            false,
            |_| 10.0,
        );
        assert_eq!(rows.offsets, [0.0, 10.0, 40.0, 50.0]);
        assert_eq!(rows.reflow_from, 2);
        assert_eq!(rows.reflow_through, Some(1));
        apply_reflow(&mut rows);
        assert_eq!(rows.offsets, [0.0, 10.0, 20.0, 30.0]);
    }

    #[test]
    fn insertion_reflows_the_shifted_suffix_and_height_change_reflows_the_tail() {
        let mut rows = Rows::default();
        rows.elements = (0..6).collect();
        rows.heights = vec![10.0; 6];
        rows.offsets = vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        rows.valid = true;
        rows.placed = true;
        rows.follow(
            &[0, 1, 2, 3, 4, 5],
            &[0, 1, 9, 2, 3, 4, 5],
            7,
            Some(Edit {
                start: 2,
                old_end: 2,
                new_end: 3,
            }),
            false,
            |_| 10.0,
        );
        assert_eq!(rows.reflow_through, Some(2));
        apply_reflow(&mut rows);
        assert_eq!(rows.offsets, [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);

        rows.elements = (0..7).collect();
        rows.heights = vec![10.0; 7];
        rows.offsets = vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
        rows.valid = true;
        rows.placed = true;
        rows.follow(
            &[0, 1, 9, 2, 3, 4, 5],
            &[0, 1, 9, 2, 3, 4, 5],
            7,
            Some(Edit {
                start: 2,
                old_end: 3,
                new_end: 3,
            }),
            false,
            |at| if at == 2 { 20.0 } else { 0.0 },
        );
        assert_eq!(rows.reflow_through, Some(2));
        apply_reflow(&mut rows);
        assert_eq!(rows.offsets, [0.0, 10.0, 20.0, 40.0, 50.0, 60.0, 70.0]);
    }

    #[test]
    fn aligned_height_sources_need_no_entries_even_with_an_inserted_tail() {
        let rows = Rows::default();
        let known = [90, 10, 20, 10];
        let keys = [10, 20, 10, 30];
        for end in 1..=known.len() {
            let sources = rows.sources(&known, 1..end, &keys, true);
            assert_eq!(sources.rest.capacity(), 0);
            for at in 0..=keys.len() {
                assert_eq!(sources.get(at), (at + 1 < end).then_some(at + 1));
            }
        }
        assert_eq!(rows.sources(&known, 1..4, &[], false).rest.capacity(), 0);
    }

    #[test]
    fn a_moved_duplicate_keeps_its_source_after_the_aligned_rows() {
        let mut rows = Rows::default();
        let known = [90, 10, 20, 10, 30, 10, 20];
        rows.elements = vec![0, 1, 2, NIL, 4, 5, 6];
        let keys = [10, 20, 30, 10, 10, 20, 90];
        let sources = rows.sources(&known, 1..7, &keys, true);
        assert_eq!(sources.aligned, 1..3);
        assert_eq!(sources.rest.len(), 5);
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(|i| sources.get(i)), [Some(1), Some(2), Some(4), Some(5), Some(3), Some(6), None]);
        let built = rows.sources(&known, 1..7, &keys, false);
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(|i| built.get(i)), [Some(1), Some(2), Some(4), Some(5), None, Some(6), None]);
    }

    #[test]
    fn waiting_preserves_fifo_order_for_unique_and_duplicate_keys() {
        let known = [10, 20, 10, 30, 10, 20];
        let mut waiting = Waiting::of(&known, 0..known.len(), known.len());
        assert_eq!(waiting.pop(30), Some(3));
        assert_eq!(waiting.pop(30), None);
        assert_eq!(waiting.pop(10), Some(0));
        assert_eq!(waiting.pop(10), Some(2));
        assert_eq!(waiting.pop(10), Some(4));
        assert_eq!(waiting.pop(10), None);
        assert_eq!(waiting.pop(20), Some(1));
        assert_eq!(waiting.pop(20), Some(5));
        assert_eq!(waiting.pop(20), None);
        assert_eq!(waiting.pop(99), None);
    }

    #[test]
    fn grid_anchor_drops_deleted_candidates_and_remaps_survivors_across_edits() {
        let mut rows = Rows::default();
        rows.elements = vec![10, 11, 12, 13];
        rows.heights = vec![50.0; 4];
        rows.offsets = vec![0.0, 50.0, 100.0, 150.0];
        rows.valid = true;
        rows.anchor = Some(GridAnchor {
            scroll: 7,
            offset: 45.0,
            candidates: vec![(10, 0, 5.0), (11, 1, 55.0), (12, 2, 105.0)],
        });

        rows.follow(&[100, 101, 102, 103], &[101, 102, 103], 3, None, false, |_| 50.0);
        rows.follow(&[101, 102, 103], &[999, 101, 102, 103], 4, None, false, |_| 50.0);
        let anchor = rows.anchor.as_ref().unwrap();
        assert_eq!(anchor.candidates, vec![(NIL, 1, 55.0), (NIL, 2, 105.0)]);

        rows.follow(&[999, 101, 102, 103], &[999, 102, 103], 3, None, false, |_| 50.0);
        let anchor = rows.anchor.as_ref().unwrap();
        assert_eq!(anchor.candidates, vec![(NIL, 1, 105.0)]);

        rows.follow(&[999, 102, 103], &[999, 103], 2, None, false, |_| 50.0);
        assert!(rows.anchor.is_none());
    }
}
