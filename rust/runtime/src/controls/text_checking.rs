pub const NOT_FOUND: isize = isize::MAX;
pub const SPELLING: isize = 1;
pub const GRAMMAR: isize = 2;
pub const QUOTE: u32 = 1;
pub const DASH: u32 = 2;
pub const CORRECTION: u32 = 4;
pub const REPLACEMENT: u32 = 8;
pub const DOT: f64 = 2.5;
const DOT_STEP: f64 = 4.;
const MOST_DOTS: usize = 1 << 20;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub location: isize,
    pub length: isize,
}

impl Span {
    pub const fn new(location: isize, length: isize) -> Self {
        Self { location, length }
    }

    pub fn end(self) -> isize {
        self.location.saturating_add(self.length)
    }

    pub fn clamp(self, length: isize) -> Self {
        let bound = length.max(0);
        let location = if self.location == NOT_FOUND { bound } else { self.location.clamp(0, bound) };
        Self { location, length: self.length.max(0).min(bound - location) }
    }

    fn union(self, other: Self) -> Self {
        let location = self.location.min(other.location);
        Self { location, length: self.end().max(other.end()).saturating_sub(location) }
    }

    fn overlaps(self, other: Self) -> bool {
        self.location.max(other.location) < self.end().min(other.end())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub pending: Option<Span>,
    pub skipped: Option<Span>,
}

impl Session {
    pub fn reset(&mut self) {
        self.pending = None;
        self.skipped = None;
    }

    pub fn record(&mut self, edited: Span, delta: isize, length: isize) {
        self.pending = Some(record_edit(self.pending, edited, delta, length));
    }

    pub fn take_pending(&mut self, composing: bool) -> Option<Span> {
        if composing {
            return None;
        }
        self.pending.take()
    }

    pub fn take_skipped(&mut self, selection: Span) -> Option<Span> {
        let skipped = self.skipped?;
        if !rechecks(skipped, selection) {
            return None;
        }
        self.skipped = None;
        Some(skipped)
    }
}

pub fn record_edit(pending: Option<Span>, edited: Span, delta: isize, length: isize) -> Span {
    let range = pending.map_or(edited, |pending| {
        let mut waiting = pending;
        if pending.location >= edited.location {
            waiting.location = pending.location.saturating_add(delta).max(0);
        } else if delta > 0 && delta <= edited.length && edited.end().saturating_sub(delta) < pending.end() {
            waiting.length = pending.length.saturating_add(delta);
        }
        waiting.union(edited)
    });
    range.clamp(length)
}

pub fn rechecks(skipped: Span, selection: Span) -> bool {
    selection.length != 0 || selection.location < skipped.location || selection.location > skipped.end()
}

pub fn classify(rows: &mut [isize], caret: Option<isize>, length: isize) -> (usize, Option<Span>) {
    let (rows, _) = rows.as_chunks_mut::<4>();
    let (mut count, mut skipped) = (0, None);
    for at in 0..rows.len() {
        let [mark, outer, location, extent] = rows[at];
        let range = Span::new(outer.saturating_add(location), extent);
        if mark == SPELLING && caret.is_some_and(|caret| range.location <= caret && range.end() >= caret) {
            skipped = Some(range);
            continue;
        }
        let flag = range.clamp(length);
        if flag.length > 0 && (mark == SPELLING || mark == GRAMMAR) {
            rows[count] = [mark, flag.location, flag.length, 0];
            count += 1;
        }
    }
    (count, skipped)
}

pub fn mark(state: isize) -> isize {
    if state & SPELLING != 0 {
        SPELLING
    } else {
        state & GRAMMAR
    }
}

#[derive(Default)]
pub struct Marks {
    runs: Vec<(Span, isize)>,
}

impl Marks {
    pub fn runs(&self) -> &[(Span, isize)] {
        &self.runs
    }

    pub fn at(&self, index: isize) -> Option<(Span, isize)> {
        let first = self.runs.partition_point(|(span, _)| span.end() <= index);
        self.runs.get(first).copied().filter(|(span, _)| span.location <= index)
    }

    pub fn misspelling(&self, index: isize) -> Option<Span> {
        [index, index.saturating_sub(1)].into_iter().find_map(|at| {
            self.at(at).and_then(|(span, state)| (state == SPELLING).then_some(span))
        })
    }

    fn split(&mut self, at: isize) -> usize {
        let i = self.runs.partition_point(|(span, _)| span.end() <= at);
        if let Some(&(span, state)) = self.runs.get(i)
            && span.location < at
        {
            self.runs[i].0.length = at - span.location;
            self.runs.insert(i + 1, (Span::new(at, span.end() - at), state));
            return i + 1;
        }
        i
    }

    fn join(&mut self, i: usize) {
        if i > 0 && i < self.runs.len() && self.runs[i - 1].1 == self.runs[i].1
            && self.runs[i - 1].0.end() == self.runs[i].0.location
        {
            let (right, _) = self.runs.remove(i);
            self.runs[i - 1].0.length += right.length;
        }
    }

    pub fn replace(&mut self, range: Span, delta: isize, state: isize) {
        if self.runs.is_empty() && state == 0 { return }
        let start = self.split(range.location);
        let end = self.split(range.end());
        self.runs.drain(start..end);
        if delta != 0 {
            for (span, _) in &mut self.runs[start..] {
                span.location = span.location.saturating_add(delta);
            }
        }
        if state != 0 && range.length > 0 {
            self.runs.insert(start, (range, state));
            self.join(start + 1);
        }
        self.join(start);
    }

    pub fn checked(&mut self, scope: Span, flags: &[isize]) {
        self.replace(scope, 0, 0);
        for &[state, location, length, _] in flags.as_chunks::<4>().0 {
            self.replace(Span::new(location, length), 0, mark(state));
        }
    }
}

pub fn next(words: impl IntoIterator<Item = Span>, selection: Span) -> Option<Span> {
    let start = selection.end();
    let mut first = None;
    for word in words {
        if word.location >= start { return Some(word) }
        first.get_or_insert(word);
    }
    first
}

pub fn typing_kinds(quote: bool, separator: bool, settings: u32) -> u32 {
    let boundary = if separator && !quote { CORRECTION | REPLACEMENT } else { 0 };
    let typed = if quote { QUOTE } else { 0 };
    settings & (typed | DASH | boundary)
}

pub fn plan(rows: &[isize], caret: isize, typed: isize, scope: Option<Span>, order: &mut [isize]) -> usize {
    let (rows, _) = rows.as_chunks::<3>();
    let before = caret.saturating_sub(typed);
    let span = |i: isize| {
        let [_, location, length] = rows[i as usize];
        Span::new(location, length)
    };
    let mut count = 0;
    for (at, &[kind, location, length]) in rows.iter().enumerate() {
        let range = Span::new(location, length);
        let fits = if let Some(scope) = scope {
            length == 0 || location >= scope.location && range.end() <= scope.end()
        } else {
            let fits = match kind {
                0 => location <= caret.saturating_sub(1) && range.end() >= caret,
                1 => range.end() >= before,
                2 | 3 => range.end() == before,
                _ => false,
            };
            fits && !order[..count].iter().any(|&i| span(i).overlaps(range))
        };
        if fits {
            let Some(slot) = order.get_mut(count) else { break };
            *slot = at as isize;
            count += 1;
        }
    }
    order[..count].sort_unstable_by_key(|&i| (std::cmp::Reverse(span(i).location), i));
    count
}

pub fn adjusted_caret(caret: isize, rows: &[isize], length: isize) -> isize {
    let (rows, _) = rows.as_chunks::<3>();
    let moved = rows.iter().fold(caret, |position, &[location, extent, replacement]| {
        if Span::new(location, extent).end() <= position {
            position.saturating_add(replacement).saturating_sub(extent)
        } else {
            position
        }
    });
    moved.min(length)
}

pub fn visit_dots(line: [f64; 2], baseline: f64, bounds: [f64; 2], inset: f64, origin: f64, mut visit: impl FnMut(f64, f64)) -> (f64, usize) {
    let y = (line[0] + baseline + 2.).min(line[1] - DOT) + origin;
    let (mut x, mut count) = (bounds[0] + inset, 0);
    while x + DOT <= bounds[1] + inset && count < MOST_DOTS {
        visit(x, y);
        count += 1;
        if x + DOT_STEP <= x {
            break;
        }
        x += DOT_STEP;
    }
    (y, count)
}

pub fn dots(line: [f64; 2], baseline: f64, bounds: [f64; 2], inset: f64, origin: f64, places: &mut [f64]) -> (f64, usize) {
    let mut places = places.iter_mut();
    visit_dots(line, baseline, bounds, inset, origin, |x, _| {
        if let Some(place) = places.next() { *place = x }
    })
}

#[cfg(test)]
#[path = "text_checking_tests.rs"]
mod tests;
