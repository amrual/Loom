use super::*;

pub struct Rearranged {
    pub before: u32,
    pub order: Vec<Range<u32>>,
    pub lists: Vec<InstanceId>,
    pub dirty: Vec<u32>,
    pub reused_in_fresh: bool,
    pub from_list_ops: bool,
}

struct Edit {
    list: u32,
    id: InstanceId,
    window: rows::Window,
    kept: Vec<Range<u32>>,
    dropped: Vec<Range<u32>>,
    added: Vec<(u32, u32)>,
}

struct Placed {
    at: u32,
    edit: usize,
    rows: Range<u32>,
}

impl Edit {
    fn between(frame: &FrameState, list: &rows::List, id: InstanceId, window: rows::Window) -> Self {
        let mut reused = match &frame.rearranged {
            Some(previous) if previous.lists == [id] => frame.reused.as_slice(),
            _ => &[],
        };
        let mut edit = Self {
            list: list.instance,
            id,
            kept: Vec::new(),
            dropped: Vec::new(),
            added: Vec::new(),
            window: rows::Window::default(),
        };
        let mut wanted = window.indices().peekable();
        let mut at = list.instance as usize + 1;
        while let Some(row) = frame.instances.get(at).filter(|row| row.parent == Some(list.instance)) {
            let index = row.row_index.unwrap_or_default();
            let start = at;
            at += 1;
            if let Some((range, rest)) = reused.split_first()
                && range.start as usize == at
            {
                at = range.end as usize;
                reused = rest;
            } else {
                while frame.instances.get(at).is_some_and(|i| i.parent.is_some_and(|p| p > list.instance)) {
                    at += 1;
                }
            }
            let inside = |i: &Instance| i.parent.is_some_and(|p| p > list.instance);
            debug_assert!(frame.instances[start + 1..at].iter().all(inside) && !frame.instances.get(at).is_some_and(inside));
            while let Some(new) = wanted.next_if(|&new| new < index) {
                edit.added.push((start as u32, new));
            }
            let rows = start as u32..at as u32;
            match wanted.next_if_eq(&index) {
                Some(_) => edit.kept.push(rows),
                None => edit.dropped.push(rows),
            }
        }
        edit.added.extend(wanted.map(|new| (at as u32, new)));
        edit.window = window;
        edit
    }

    fn changes(&self) -> bool {
        !self.added.is_empty() || !self.dropped.is_empty()
    }
}


#[derive(Default)]
struct Apart {
    tables: Tables,
    above: Vec<u32>,
    locals: usize,
}

impl Apart {
    fn open(tables: Tables, frame: &FrameState, edits: &[Edit]) -> (Self, Vec<u32>) {
        let mut apart = Self { tables, ..Self::default() };
        let lists = edits.iter().map(|edit| if edit.added.is_empty() { 0 } else { apart.place(frame, edit.list) }).collect();
        apart.locals = apart.tables.locals.len();
        (apart, lists)
    }

    fn place(&mut self, frame: &FrameState, at: u32) -> u32 {
        let mut item = frame.instances[at as usize];
        item.parent = item.parent.map(|parent| self.place(frame, parent));
        item.properties = TableRange::default();
        let locals = item.locals.slice(&frame.locals).unwrap_or_default();
        item.locals.start = self.tables.locals.len() as u32;
        self.tables.locals.extend_from_slice(locals);
        self.tables.instances.push(item);
        self.above.push(at);
        self.above.len() as u32 - 1
    }

    fn swap(&mut self, frame: &mut FrameState) {
        std::mem::swap(&mut self.tables.instances, &mut frame.instances);
        std::mem::swap(&mut self.tables.properties, &mut frame.properties);
        std::mem::swap(&mut self.tables.locals, &mut frame.locals);
        std::mem::swap(&mut self.tables.watches, &mut frame.watches);
        std::mem::swap(&mut self.tables.dependencies, &mut frame.dependencies);
    }

    fn splice(mut self, frame: &mut FrameState, rows: &mut [Placed], first: InstanceId) -> Tables {
        let (above, old) = (self.above.len(), frame.instances.len());
        let shift = old as i64 - above as i64;
        let moved = |at: u32| (i64::from(at) + shift) as u32;
        let properties = frame.properties.len() as u32;
        let locals = frame.locals.len() as i64 - self.locals as i64;
        frame.instances.extend_from_slice(&self.tables.instances[above..]);
        for item in &mut frame.instances[old..] {
            item.parent = item.parent.map(|at| self.above.get(at as usize).copied().unwrap_or_else(|| moved(at)));
            if item.properties.count > 0 {
                item.properties.start += properties;
            }
            if item.locals.count > 0 {
                item.locals.start = (i64::from(item.locals.start) + locals) as u32;
            }
        }
        frame.properties.extend_from_slice(&self.tables.properties);
        frame.locals.extend_from_slice(&self.tables.locals[self.locals..]);
        frame.watches.extend(self.tables.watches.drain(..).map(|watch| changes::Watch {
            instance: moved(watch.instance),
            property: watch.property + properties as usize,
            ..watch
        }));
        frame.dependencies.append(&mut self.tables.dependencies, shift, properties as usize);
        for (id, list) in &mut frame.lists {
            if id.0 >= first.0 {
                list.instance = moved(list.instance);
            }
        }
        for block in rows {
            block.rows = moved(block.rows.start)..moved(block.rows.end);
        }
        self.close()
    }

    fn close(mut self) -> Tables {
        self.tables.instances.clear();
        self.tables.properties.clear();
        self.tables.locals.clear();
        self.tables.watches.clear();
        self.tables.dependencies.clear();
        self.tables
    }
}

pub(super) struct Marks {
    pub(super) arena: crate::values::ArenaMark,
    pub(super) instances: usize,
    pub(super) properties: usize,
    pub(super) locals: usize,
    pub(super) watches: usize,
    pub(super) consumers: usize,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Piece {
    old_start: u32,
    old_end: u32,
    new_start: u32,
    prop_shift: i64,
}

pub(super) enum PieceMap {
    Inline { items: [Piece; 8], len: usize },
    Heap(Vec<Piece>),
}

impl PieceMap {
    fn from_inline(mut items: [Piece; 8], len: usize) -> Self {
        items[..len].sort_unstable_by_key(|p| p.old_start);
        Self::Inline { items, len }
    }

    fn from_heap(mut pieces: Vec<Piece>) -> Self {
        pieces.sort_unstable_by_key(|p| p.old_start);
        Self::Heap(pieces)
    }

    #[inline]
    fn as_slice(&self) -> &[Piece] {
        match self {
            Self::Inline { items, len } => &items[..*len],
            Self::Heap(items) => items,
        }
    }

    #[inline]
    fn find(&self, at: u32) -> Option<&Piece> {
        let slice = self.as_slice();
        if slice.len() <= 8 {
            for piece in slice {
                if at < piece.old_end {
                    return (at >= piece.old_start).then_some(piece);
                }
            }
            None
        } else {
            let i = slice.partition_point(|p| p.old_end <= at);
            slice.get(i).filter(|p| at >= p.old_start)
        }
    }

    #[inline]
    fn find_cached(&self, cursor: &mut usize, at: u32) -> Option<&Piece> {
        let slice = self.as_slice();
        if let Some(piece) = slice.get(*cursor)
            && at >= piece.old_start
            && at < piece.old_end
        {
            return Some(piece);
        }
        if let Some(piece) = slice.get(*cursor + 1)
            && at >= piece.old_start
            && at < piece.old_end
        {
            *cursor += 1;
            return Some(piece);
        }
        if slice.len() <= 8 {
            for (i, piece) in slice.iter().enumerate() {
                if at < piece.old_end {
                    if at >= piece.old_start {
                        *cursor = i;
                        return Some(piece);
                    }
                    return None;
                }
            }
            None
        } else {
            let i = slice.partition_point(|p| p.old_end <= at);
            let piece = slice.get(i).filter(|p| at >= p.old_start)?;
            *cursor = i;
            Some(piece)
        }
    }

    #[inline]
    pub(super) fn place(&self, at: u32) -> Option<u32> {
        let piece = self.find(at)?;
        Some(piece.new_start + (at - piece.old_start))
    }

    #[inline]
    fn follow_cached(&self, cursor: &mut usize, instance: u32, property: usize) -> Option<(u32, usize)> {
        let piece = self.find_cached(cursor, instance)?;
        let to = piece.new_start + (instance - piece.old_start);
        Some((to, (property as i64 + piece.prop_shift) as usize))
    }
}

fn compact_spans<T: Copy>(buf: &mut WindowTable<T>, spans: &[(u32, u32)], new_len: usize) {
    let mut prefix_spans = 0;
    let mut prefix_dst = 0usize;
    for &(start, end) in spans {
        if start as usize == prefix_dst {
            prefix_dst += (end - start) as usize;
            prefix_spans += 1;
        } else {
            break;
        }
    }
    let tail = &spans[prefix_spans..];
    if tail.is_empty() {
        buf.truncate(new_len);
        return;
    }

    let mut dst = prefix_dst;
    let mut in_place = true;
    for &(start, end) in tail {
        let len = (end - start) as usize;
        if start as usize != dst && (start as usize) < new_len {
            in_place = false;
            break;
        }
        dst += len;
    }
    if in_place {
        let mut dst = prefix_dst;
        for &(start, end) in tail {
            let len = (end - start) as usize;
            if start as usize != dst {
                buf.copy_within(start as usize..end as usize, dst);
            }
            dst += len;
        }
        buf.truncate(new_len);
        return;
    }

    if buf.slide(prefix_dst, tail, new_len) {
        return;
    }
    let (items, scratch) = buf.for_reorder(new_len);
    reorder_spans(items, scratch, prefix_dst, tail, new_len);
    scratch.clear();
    buf.truncate(new_len);
}

fn reorder_spans<T: Copy>(
    buf: &mut [T],
    scratch: &mut Vec<T>,
    prefix_dst: usize,
    tail: &[(u32, u32)],
    new_len: usize,
) {
    let mut left_count = 0;
    let mut dst_after_left = prefix_dst;
    let mut prev_end = 0u32;
    for &(start, end) in tail {
        if (start as usize) >= dst_after_left && (left_count == 0 || start >= prev_end) {
            dst_after_left += (end - start) as usize;
            prev_end = end;
            left_count += 1;
        } else {
            break;
        }
    }
    let tail_total = new_len - prefix_dst;
    let saved_tail_len = new_len - dst_after_left;
    if left_count > 0 && saved_tail_len * 2 <= tail_total {
        if saved_tail_len > scratch.capacity() && saved_tail_len > 256 {
            scratch.reserve_exact(saved_tail_len);
        } else {
            scratch.reserve(saved_tail_len);
        }
        for &(start, end) in &tail[left_count..] {
            scratch.extend_from_slice(&buf[start as usize..end as usize]);
        }
        let mut dst = prefix_dst;
        for &(start, end) in &tail[..left_count] {
            let len = (end - start) as usize;
            if start as usize != dst {
                buf.copy_within(start as usize..end as usize, dst);
            }
            dst += len;
        }
        if !scratch.is_empty() {
            buf[dst_after_left..new_len].copy_from_slice(scratch);
        }
        return;
    }

    let mut head_end = 0;
    let mut dst = prefix_dst;
    while head_end < tail.len() && dst < tail[head_end].0 as usize {
        dst += (tail[head_end].1 - tail[head_end].0) as usize;
        head_end += 1;
    }
    let mut mid_end = head_end;
    let mut mid_dst = dst;
    let mut prev_src_end = 0u32;
    while mid_end < tail.len() {
        let (start, end) = tail[mid_end];
        if mid_dst >= start as usize && (mid_end == head_end || start >= prev_src_end) {
            mid_dst += (end - start) as usize;
            prev_src_end = end;
            mid_end += 1;
        } else {
            break;
        }
    }
    let shifted_len = mid_dst - dst;
    let saved_len = tail_total - shifted_len;
    if shifted_len > saved_len && shifted_len > 0 {
        let saved_head_len = dst - prefix_dst;
        let saved_back_len = new_len - mid_dst;
        let need = saved_head_len + saved_back_len;
        if need > scratch.capacity() && need > 256 {
            scratch.reserve_exact(need);
        } else {
            scratch.reserve(need);
        }
        for &(start, end) in &tail[..head_end] {
            scratch.extend_from_slice(&buf[start as usize..end as usize]);
        }
        for &(start, end) in &tail[mid_end..] {
            scratch.extend_from_slice(&buf[start as usize..end as usize]);
        }
        let mut cur_dst = mid_dst;
        for &(start, end) in tail[head_end..mid_end].iter().rev() {
            let len = (end - start) as usize;
            cur_dst -= len;
            if start as usize != cur_dst {
                buf.copy_within(start as usize..end as usize, cur_dst);
            }
        }
        if saved_head_len > 0 {
            buf[prefix_dst..dst].copy_from_slice(&scratch[..saved_head_len]);
        }
        if saved_back_len > 0 {
            buf[mid_dst..new_len].copy_from_slice(&scratch[saved_head_len..]);
        }
        return;
    }

    let mut left_end = head_end;
    let mut left_dst = dst;
    let mut prev_left_end = 0u32;
    while left_end < tail.len() {
        let (start, end) = tail[left_end];
        if left_dst <= start as usize && (left_end == head_end || start >= prev_left_end) {
            left_dst += (end - start) as usize;
            prev_left_end = end;
            left_end += 1;
        } else {
            break;
        }
    }
    let left_shifted = left_dst - dst;
    if left_shifted > tail_total - left_shifted && left_shifted > 0 {
        let saved_head_len = dst - prefix_dst;
        let saved_back_len = new_len - left_dst;
        let need = saved_head_len + saved_back_len;
        if need > scratch.capacity() && need > 256 {
            scratch.reserve_exact(need);
        } else {
            scratch.reserve(need);
        }
        for &(start, end) in &tail[..head_end] {
            scratch.extend_from_slice(&buf[start as usize..end as usize]);
        }
        for &(start, end) in &tail[left_end..] {
            scratch.extend_from_slice(&buf[start as usize..end as usize]);
        }
        let mut cur_dst = dst;
        for &(start, end) in &tail[head_end..left_end] {
            let len = (end - start) as usize;
            if start as usize != cur_dst {
                buf.copy_within(start as usize..end as usize, cur_dst);
            }
            cur_dst += len;
        }
        if saved_head_len > 0 {
            buf[prefix_dst..dst].copy_from_slice(&scratch[..saved_head_len]);
        }
        if saved_back_len > 0 {
            buf[left_dst..new_len].copy_from_slice(&scratch[saved_head_len..]);
        }
        return;
    }

    if tail_total > scratch.capacity() && tail_total > 256 {
        scratch.reserve_exact(tail_total);
    } else {
        scratch.reserve(tail_total);
    }
    for &(start, end) in tail {
        scratch.extend_from_slice(&buf[start as usize..end as usize]);
    }
    buf[prefix_dst..new_len].copy_from_slice(scratch);
}

struct RangeMove {
    old_start: u32,
    old_end: u32,
    new_start: u32,
    new_end: u32,
    prop_end: usize,
    prop_shift: i64,
    local_shift: i64,
}

#[derive(Default)]
pub(super) struct ArrangeScratch {
    inst_spans: Vec<(u32, u32)>,
    prop_spans: Vec<(u32, u32)>,
    local_spans: Vec<(u32, u32)>,
    moves: Vec<RangeMove>,
}

impl ArrangeScratch {
    fn clear(&mut self) {
        self.inst_spans.clear();
        self.prop_spans.clear();
        self.local_spans.clear();
        self.moves.clear();
    }

    pub(super) fn trim(&mut self) {
        if self.moves.capacity() > 256 {
            *self = Self::default();
        } else {
            self.clear();
        }
    }
}

impl FrameState {
    pub(super) fn marks(&self) -> Marks {
        Marks {
            arena: self.arena.mark(),
            instances: self.instances.len(),
            properties: self.properties.len(),
            locals: self.locals.len(),
            watches: self.watches.len(),
            consumers: self.dependencies.len(),
        }
    }

    pub(super) fn return_to(&mut self, marks: Marks) {
        self.arena.rewind_to(marks.arena);
        self.instances.truncate(marks.instances);
        self.properties.truncate(marks.properties);
        self.locals.truncate(marks.locals);
        self.watches.truncate(marks.watches);
        self.dependencies.truncate(marks.consumers);
        self.lists
            .retain(|_, list| (list.instance as usize) < marks.instances);
    }

    pub(super) fn arrange(&mut self, order: &[Range<u32>], count: usize) -> PieceMap {
        let mut scratch = std::mem::take(&mut self.arrange);
        scratch.clear();
        let mut inline_pieces = [Piece::default(); 8];
        let use_inline = order.len() <= 8;
        let mut heap_pieces = if use_inline {
            Vec::new()
        } else {
            Vec::with_capacity(order.len())
        };

        let mut next_inst = 0u32;
        let mut next_prop = 0usize;
        let mut next_local = 0usize;

        for (piece_index, range) in order.iter().enumerate() {
            let items = &self.instances[range.start as usize..range.end as usize];
            let span = |of: fn(&Instance) -> TableRange| {
                let mut used = items.iter().map(of).filter(|r| r.count > 0);
                let first = used.next().unwrap_or_default();
                let last = used.next_back().unwrap_or(first);
                first.start..last.start + last.count
            };
            let (used, scopes) = (span(|i| i.properties), span(|i| i.locals));
            let prop_shift = if used.start < used.end {
                scratch.prop_spans.push((used.start, used.end));
                let shift = next_prop as i64 - i64::from(used.start);
                next_prop += (used.end - used.start) as usize;
                shift
            } else {
                0
            };
            let local_shift = if scopes.start < scopes.end {
                scratch.local_spans.push((scopes.start, scopes.end));
                let shift = next_local as i64 - i64::from(scopes.start);
                next_local += (scopes.end - scopes.start) as usize;
                shift
            } else {
                0
            };
            let len = range.end - range.start;
            let new_start = next_inst;
            next_inst += len;
            scratch.inst_spans.push((range.start, range.end));
            let piece = Piece {
                old_start: range.start,
                old_end: range.end,
                new_start,
                prop_shift,
            };
            if use_inline {
                inline_pieces[piece_index] = piece;
            } else {
                heap_pieces.push(piece);
            }
            scratch.moves.push(RangeMove {
                old_start: range.start,
                old_end: range.end,
                new_start,
                new_end: next_inst,
                prop_end: next_prop,
                prop_shift,
                local_shift,
            });
        }

        let map = if use_inline {
            PieceMap::from_inline(inline_pieces, order.len())
        } else {
            PieceMap::from_heap(heap_pieces)
        };

        compact_spans(&mut self.instances, &scratch.inst_spans, count);
        compact_spans(&mut self.properties, &scratch.prop_spans, next_prop);
        compact_spans(&mut self.locals, &scratch.local_spans, next_local);

        let mut untouched_prefix = 0u32;
        let mut untouched_prop = 0usize;
        for m in &scratch.moves {
            if m.old_start == untouched_prefix
                && m.new_start == untouched_prefix
                && m.prop_shift == 0
                && m.local_shift == 0
            {
                untouched_prefix = m.new_end;
                untouched_prop = m.prop_end;
            } else {
                break;
            }
        }

        let parents_stable = scratch
            .moves
            .iter()
            .all(|m| (m.old_start as usize) >= count || m.old_start == m.new_start);

        for m in &scratch.moves {
            if m.new_end <= untouched_prefix {
                continue;
            }
            if parents_stable
                && m.old_start == m.new_start
                && m.prop_shift == 0
                && m.local_shift == 0
            {
                debug_assert!(
                    self.instances[m.new_start as usize..m.new_end as usize]
                        .iter()
                        .all(|item| item.parent.is_none_or(|p| map.place(p) == Some(p)))
                );
                continue;
            }
            let inst_delta = i64::from(m.new_start) - i64::from(m.old_start);
            for item in &mut self.instances[m.new_start as usize..m.new_end as usize] {
                if let Some(parent) = item.parent {
                    item.parent = if parent < untouched_prefix {
                        Some(parent)
                    } else if parent >= m.old_start && parent < m.old_end {
                        Some((i64::from(parent) + inst_delta) as u32)
                    } else {
                        map.place(parent)
                    };
                }
                if item.properties.count == 0 {
                    item.properties.start = 0;
                } else if m.prop_shift != 0 {
                    item.properties.start =
                        (i64::from(item.properties.start) + m.prop_shift) as u32;
                }
                if item.locals.count == 0 {
                    item.locals.start = 0;
                } else if m.local_shift != 0 {
                    item.locals.start = (i64::from(item.locals.start) + m.local_shift) as u32;
                }
            }
        }

        let mut dep_cursor = 0usize;
        self.dependencies.follow(untouched_prop, |instance, property| {
            map.follow_cached(&mut dep_cursor, instance, property)
        });
        if !self.watches.is_empty() {
            let mut prev = 0;
            let mut sorted = true;
            let mut watch_cursor = 0usize;
            self.watches.retain_mut(|watch| {
                if let Some((instance, property)) =
                    map.follow_cached(&mut watch_cursor, watch.instance, watch.property)
                {
                    if property < prev {
                        sorted = false;
                    }
                    prev = property;
                    watch.instance = instance;
                    watch.property = property;
                    true
                } else {
                    false
                }
            });
            if !sorted {
                self.watches.sort_by_key(|watch| watch.property);
            }
        }
        self.lists.retain(|_, list| {
            let to = map.place(list.instance);
            list.instance = to.unwrap_or_default();
            to.is_some()
        });
        scratch.trim();
        self.arrange = scratch;
        map
    }
}

impl Turn<'_, '_> {
    fn add_window(&mut self, edit: usize, plan: &Edit, at: u32, placed: &mut Vec<Placed>) -> Result<()> {
        let list = self.state.lists.get(&plan.id).ok_or(Error::InvalidReference)?;
        let items = list.items;
        let owner = self.state.instances[at as usize];
        let node = *self
            .doc
            .tree
            .node(owner.node)
            .ok_or(Error::InvalidReference)?;
        let mut scope = owner
            .locals
            .slice(&self.state.locals)
            .ok_or(Error::InvalidReference)?
            .to_vec();
        let mut depth = 0;
        let mut above = owner.parent;
        while let Some(at) = above {
            let instance = &self.state.instances[at as usize];
            depth += usize::from(instance.row_index.is_none());
            above = instance.parent;
        }
        for run in plan.added.chunk_by(|a, b| a.0 == b.0) {
            let start = self.state.instances.len() as u32;
            let rows = run.iter().map(|&(_, row)| row);
            self.add_rows(at, node, items, &mut scope, depth, rows)?;
            placed.push(Placed {
                at: run[0].0,
                edit,
                rows: start..self.state.instances.len() as u32,
            });
        }
        Ok(())
    }
}

fn ordered(count: u32, edits: &[Edit], mut placed: Vec<Placed>, order: &mut Vec<Range<u32>>) {
    let mut sorted;
    let dropped = if let [edit] = edits {
        &edit.dropped
    } else {
        placed.sort_by_key(|p| (p.at, std::cmp::Reverse(p.edit)));
        sorted = edits.iter().flat_map(|e| e.dropped.iter().cloned()).collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|range| range.start);
        &sorted
    };
    order.reserve(2 * placed.len() + 1);
    let mut from = 0;
    let mut placed = placed.into_iter().peekable();
    for gap in dropped.iter().cloned().chain(std::iter::once(count..count)) {
        while let Some(block) = placed.next_if(|block| block.at <= gap.start) {
            if from < block.at {
                order.push(from..block.at);
            }
            if !block.rows.is_empty() {
                order.push(block.rows);
            }
            from = block.at;
        }
        if from < gap.start {
            order.push(from..gap.start);
        }
        from = gap.end;
    }
}

impl Session<'_> {
    pub(super) fn update_windows(&mut self, events: &[Event<'_>]) -> Result<()> {
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(Error::Limit("revision"))?;
        let mut budget = Budget::for_trust(self.trust);
        let mut edits: Vec<Edit>;
        if let [event] = events {
            let (id, range, retained) = match event {
                Event::Rows(id, range) => (*id, range, &[][..]),
                Event::RowsWith(id, range, retained) => (*id, range, *retained),
                _ => return Err(Error::InvalidReference),
            };
            budget.charge(1 + retained.len())?;
            let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
            let window = rows::Window::checked(list.count, range.clone(), retained)?;
            budget.charge(window.range.len() + window.retained.len())?;
            edits = Vec::with_capacity(1);
            edits.push(Edit::between(&self.frame, list, id, window));
        } else {
            let mut windows = HashMap::new();
            for event in events {
                let (id, range, retained) = match event {
                    Event::Rows(id, range) => (*id, range, &[][..]),
                    Event::RowsWith(id, range, retained) => (*id, range, *retained),
                    _ => return Err(Error::InvalidReference),
                };
                budget.charge(1 + retained.len())?;
                let list = self.frame.lists.get(&id).ok_or(Error::InvalidReference)?;
                let window = rows::Window::checked(list.count, range.clone(), retained)?;
                windows.insert(id, (list.instance, window));
            }
            let mut windows: Vec<_> = windows.into_iter().collect();
            windows.sort_unstable_by_key(|(_, (at, _))| *at);
            edits = Vec::with_capacity(windows.len());
            let mut dropped: Vec<Range<u32>> = Vec::new();
            for (id, (at, window)) in windows {
                if !dropped.is_empty() {
                    dropped.retain(|rows| rows.end > at);
                    if dropped.iter().any(|rows| rows.start <= at) {
                        continue;
                    }
                }
                let list = &self.frame.lists[&id];
                budget.charge(window.range.len() + window.retained.len())?;
                let edit = Edit::between(&self.frame, list, id, window);
                if !edit.dropped.is_empty() {
                    dropped.extend(edit.dropped.iter().filter(|rows| rows.end > at).cloned());
                }
                edits.push(edit);
            }
        }
        let count = self.frame.instances.len();
        let leaving = edits.iter().flat_map(|e| &e.dropped).map(|r| r.len()).sum();
        let marks = self.frame.marks();
        self.frame.leaving = leaving;
        let first = InstanceId(self.next_identity);
        let (mut apart, lists) = Apart::open(std::mem::take(&mut self.spare), &self.frame, &edits);
        self.frame.elsewhere = count - apart.above.len().min(count);
        apart.swap(&mut self.frame);
        budget.swap_calls_with(&mut self.calls);
        let mut turn = Turn {
            ids: Identities::new(self.next_identity),
            windows: HashMap::new(),
            budget,
            animation_ms: 0,
            action_steps: 0,
            handler_depth: 0,
            exclusive: None,
            prior: None,
            target: None,
            observed: None,
            before: None,
            patched: None,
            doc: &self.document,
            hosts: &self.hosts,
            trust: self.trust,
            state: &mut self.frame,
        };
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut placed = Vec::new();
            for (at, edit) in edits.iter().enumerate() {
                if !edit.added.is_empty() {
                    turn.add_window(at, edit, lists[at], &mut placed)?;
                }
            }
            turn.budget.check_time()?;
            Ok((placed, turn.ids.next()))
        }))
        .unwrap_or(Err(Error::PageFault));
        turn.budget.swap_calls_with(&mut self.calls);
        self.frame.leaving = 0;
        self.frame.elsewhere = 0;
        apart.swap(&mut self.frame);
        let (mut placed, next_identity) = match built {
            Ok(built) => built,
            Err(error) => {
                self.calls.clear();
                self.spare = apart.close();
                self.frame.lists.retain(|id, _| id.0 < first.0);
                self.frame.return_to(marks);
                return Err(error);
            }
        };
        self.next_identity = next_identity;
        self.spare = apart.splice(&mut self.frame, &mut placed, first);
        self.frame.reused.clear();
        let (mut order, mut lists) = self.frame.rearranged.take()
            .filter(|old| old.order.capacity() <= 256 && old.lists.capacity() <= 256)
            .map(|old| (old.order, old.lists))
            .unwrap_or_default();
        order.clear();
        lists.clear();
        lists.extend(edits.iter().filter(|edit| edit.changes()).map(|edit| edit.id));
        if lists.is_empty() {
            order.push(0..count as u32);
        } else {
            ordered(count as u32, &edits, placed, &mut order);
            let left = self.frame.instances.len() - leaving;
            let moved = self.frame.arrange(&order, left);
            for edit in &edits {
                let kept = &edit.kept;
                let rows = kept.iter().filter(|r| r.len() > 1);
                if let Some(piece) = kept.first().and_then(|r| moved.find(r.start))
                    && kept.last().is_some_and(|r| r.end <= piece.old_end)
                {
                    let at = |i| piece.new_start + (i - piece.old_start);
                    self.frame.reused.extend(rows.map(|r| at(r.start) + 1..at(r.end)));
                } else {
                    for row in rows {
                        if let Some(start) = moved.place(row.start) {
                            let end = moved.place(row.end - 1).unwrap_or(start);
                            self.frame.reused.push(start + 1..end + 1);
                        }
                    }
                }
            }
            self.frame.local_plan = None;
        }
        let news = Rearranged {
            before: count as u32,
            order,
            lists,
            dirty: Vec::new(),
            reused_in_fresh: false,
            from_list_ops: false,
        };
        for edit in edits {
            if let Some(list) = self.frame.lists.get_mut(&edit.id) {
                list.window = edit.window;
            }
        }
        self.frame.changed = None;
        self.frame.altered = None;
        self.frame.rearranged = Some(news);
        if !self.projecting {
            self.frame.effects.clear();
            self.frame.animation_ms = 0;
        }
        let base = self.row_window_base;
        let resources = self.row_resource_base;
        self.accept_revision(revision);
        self.row_window_base = base;
        self.row_resource_base = resources;
        Ok(())
    }
}

#[test]
fn row_order_skips_empty_spans_and_keeps_inner_insertions_first() {
    let edit = |dropped| Edit {
        list: 0,
        id: InstanceId(1),
        window: rows::Window::default(),
        kept: Vec::new(),
        added: Vec::new(),
        dropped,
    };
    let block = |at, edit, rows| Placed { at, edit, rows };
    let mut order = Vec::with_capacity(8);
    let buffer = order.as_ptr();
    let single = [edit(vec![2..4, 4..6])];
    let placed = vec![block(2, 0, 10..12), block(4, 0, 12..12), block(10, 0, 12..13)];
    ordered(10, &single, placed, &mut order);
    assert_eq!(order, [0..2, 10..12, 6..10, 12..13]);
    order.clear();
    let both = [edit(vec![6..8, 9..10]), edit(vec![2..4])];
    let placed = vec![block(6, 0, 10..12), block(6, 1, 12..14)];
    ordered(10, &both, placed, &mut order);
    assert_eq!(order, [0..2, 4..6, 12..14, 10..12, 8..9]);
    assert_eq!(order.as_ptr(), buffer);
}

#[test]
fn reordering_keeps_the_window_offset_until_an_append_needs_it() {
    let mut table = WindowTable::default();
    let values: Vec<u32> = (0..128).collect();
    table.extend_from_slice(&values);
    compact_spans(&mut table, &[(24, 128)], 104);
    let start = table.as_ptr();
    compact_spans(&mut table, &[(0, 6), (63, 100), (6, 63), (100, 104)], 104);
    let expected = [&values[24..30], &values[87..124], &values[30..87], &values[124..]].concat();
    assert_eq!(&*table, expected);
    assert_eq!(table.as_ptr(), start);

    table.extend_from_within(0..24);
    let all = [&expected[..], &expected[..24]].concat();
    assert_eq!(&*table, all);
    compact_spans(&mut table, &[(0, 40), (0, 128)], 168);
    assert_eq!(&*table, [&all[..40], &all[..]].concat());
}

#[test]
fn making_front_room_keeps_the_prefix_and_suffix_after_a_slide() {
    let mut table = WindowTable::default();
    table.reserve(128);
    let values: Vec<u32> = (0..100).collect();
    table.extend_from_slice(&values);
    assert!(table.slide(3, &[(90, 100), (3, 70), (80, 90)], 90));
    let expected = [&values[..3], &values[90..], &values[3..70], &values[80..90]].concat();
    assert_eq!(&*table, expected);
}

#[test]
fn prepending_moves_an_overlapping_prefix_from_the_live_offset() {
    let mut table = WindowTable::default();
    table.reserve(160);
    let values: Vec<u32> = (0..100).collect();
    table.extend_from_slice(&values);
    assert!(table.slide(0, &[(4, 100)], 96));
    assert!(table.slide(40, &[(86, 96), (40, 80), (81, 86)], 95));
    let expected = [&values[4..44], &values[90..], &values[44..84], &values[85..90]].concat();
    assert_eq!(&*table, expected);
}

#[test]
fn row_windows_preserve_table_order_across_direction_changes() {
    let mut table = WindowTable::default();
    let mut expected: Vec<u32> = (0..80).collect();
    table.extend_from_slice(&expected);
    let mut next = 80;
    for round in 0..400 {
        let size = 1 + round % 9;
        let end = expected.len() as u32;
        for _ in 0..size {
            table.push(next);
            expected.push(next);
            next += 1;
        }
        let spans = match (round / 20) % 4 {
            0 => vec![(0, 5), (5 + size, end), (end, end + size)],
            1 => vec![(0, 5), (end, end + size), (5, end - size - 3), (end - 3, end)],
            2 => vec![(0, 5), (5 + size, end - 3), (end, end + size), (end - 3, end)],
            _ => vec![(0, 5), (end, end + size), (5, end - size)],
        };
        expected = spans.iter().flat_map(|&(a, b)| expected[a as usize..b as usize].iter().copied()).collect();
        compact_spans(&mut table, &spans, expected.len());
        assert_eq!(&*table, expected.as_slice());
    }
    table.clear();
    table.extend_from_slice(&[0, 1, 2, 3, 4, 5, 90, 6, 7]);
    assert!(table.slide(1, &[(3, 6), (7, 9), (6, 7)], 7));
    assert_eq!(&*table, &[0, 3, 4, 5, 6, 7, 90]);
    table.clear();
    table.extend_from_slice(&[1, 2, 3]);
    compact_spans(&mut table, &[(1, 3)], 2);
    assert_eq!(&*table, &[2, 3]);
    compact_spans(&mut table, &[], 0);
    assert!(table.is_empty());
}

#[test]
fn compact_spans_handles_in_place_multi_hole_and_single_row_shrink() {
    let mut table = WindowTable::default();
    let mut expected: Vec<u32> = (0..120).collect();
    table.extend_from_slice(&expected);
    let mut next = 120u32;

    for _ in 0..4 {
        let end = expected.len() as u32;
        for _ in 0..10 {
            table.push(next);
            expected.push(next);
            next += 1;
        }
        let spans = vec![(0, 5), (15, end), (end, end + 10)];
        expected = spans
            .iter()
            .flat_map(|&(a, b)| expected[a as usize..b as usize].iter().copied())
            .collect();
        compact_spans(&mut table, &spans, expected.len());
        assert_eq!(&*table, expected.as_slice());
    }

    let base_len = expected.len() as u32;
    for _ in 0..18 {
        table.push(next);
        expected.push(next);
        next += 1;
    }
    let spans = vec![
        (0, 10),
        (base_len, base_len + 6),
        (16, 40),
        (base_len + 6, base_len + 12),
        (46, 90),
        (base_len + 12, base_len + 18),
        (96, base_len),
    ];
    let want: Vec<u32> = spans
        .iter()
        .flat_map(|&(a, b)| expected[a as usize..b as usize].iter().copied())
        .collect();
    compact_spans(&mut table, &spans, want.len());
    assert_eq!(&*table, want.as_slice());
    expected = want;

    let base_len = expected.len() as u32;
    for _ in 0..3 {
        table.push(next);
        expected.push(next);
        next += 1;
    }
    let shrink_spans = vec![(0, 12), (base_len, base_len + 3), (22, base_len)];
    let want: Vec<u32> = shrink_spans
        .iter()
        .flat_map(|&(a, b)| expected[a as usize..b as usize].iter().copied())
        .collect();
    compact_spans(&mut table, &shrink_spans, want.len());
    assert_eq!(&*table, want.as_slice());
}
