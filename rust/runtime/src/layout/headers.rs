use super::page::PageLayout;
use super::rows::{DEFAULT_ROW, is_measured};
use super::style::flag;
use super::tree::{Kind, NIL, Tree};
use super::window::Window;

struct Span {
    lead: f64,
    end: f64,
    mixed: bool,
}

struct Headers<'a> {
    layout: &'a PageLayout,
    rows: u32,
    facts: &'a crate::session::RowFacts,
}

fn first_shown(tree: &Tree, e: u32) -> Option<u32> {
    tree.children(e).iter().find_map(|&child| {
        if tree.style(child).has(flag::HIDDEN) {
            None
        } else if tree.n(child).kind.transparent() {
            first_shown(tree, child)
        } else {
            Some(child)
        }
    })
}

fn inset(tree: &Tree, rows: u32) -> f64 {
    let mut node = tree.host(rows);
    while let Some(at) = node {
        if tree.n(at).kind == Kind::Scroll {
            return tree.scroll(at).map_or(0.0, |s| s.inset_top);
        }
        node = tree.host(at);
    }
    0.0
}

impl Headers<'_> {
    fn views(&self, e: u32, visit: &mut impl FnMut(u32), mixed: &mut bool) {
        let tree = &self.layout.layout.tree;
        for &child in tree.children(e) {
            if tree.style(child).has(flag::HIDDEN) {
                continue;
            }
            let kind = tree.n(child).kind;
            if kind.transparent() && kind != Kind::ForEach {
                self.views(child, visit, mixed);
            } else if self.facts.sticky_nodes.contains(&self.layout.node(child)) {
                visit(child);
            } else {
                *mixed = true;
            }
        }
    }

    fn span(&self, index: usize) -> Span {
        let tree = &self.layout.layout.tree;
        let state = tree.rows(self.rows);
        let height = state.heights[index];
        let measured = is_measured(height);
        let estimated = if state.cells.is_some() && state.header_estimate > 0.0 {
            state.header_estimate
        } else if state.estimate > 0.0 {
            state.estimate
        } else {
            DEFAULT_ROW
        };
        let mut whole = Span {
            lead: 0.0,
            end: if measured { height } else { estimated },
            mixed: false,
        };
        let row = state.elements[index];
        if row == NIL {
            return whole;
        }
        let (mut header, mut bottom, mut mixed) = (None, f64::NEG_INFINITY, false);
        self.views(row, &mut |child| {
            header.get_or_insert(child);
            let frame = tree.n(child).frame;
            bottom = bottom.max(frame.y + frame.height + tree.style(child).margin.bottom);
        }, &mut mixed);
        whole.mixed = mixed && header.is_some();
        if !measured || !whole.mixed {
            return whole;
        }
        let (Some(header), Some(first)) = (header, first_shown(tree, row)) else {
            return whole;
        };
        let above = |e: u32| tree.n(e).frame.y - tree.style(e).margin.top;
        let top = above(first);
        let end = bottom.max(top) - top;
        if !(end > 0.0 && end <= whole.end) {
            return whole;
        }
        Span {
            lead: (above(header) - top).max(0.0),
            end,
            mixed: true,
        }
    }

    fn at(&self, top: f64) -> (usize, Option<Span>, Option<f64>) {
        let offsets = &self.layout.layout.tree.rows(self.rows).offsets;
        let found = self.facts.sticky.partition_point(|&row| offsets.get(row).is_some_and(|&o| o <= top));
        if found <= 1 {
            return (found, None, None);
        }
        let row = self.facts.sticky[found - 1];
        let span = self.span(row);
        let start = offsets[row] + span.lead;
        if start > top {
            (found - 1, None, Some(start))
        } else {
            (found, Some(span), None)
        }
    }

    fn start(&self, position: usize) -> Option<f64> {
        let row = *self.facts.sticky.get(position)?;
        let offset = *self.layout.layout.tree.rows(self.rows).offsets.get(row)?;
        Some(offset + self.span(row).lead)
    }
}

impl PageLayout {
    pub(super) fn header(&self, rows: u32, seen: &Window) -> Option<u32> {
        let (headers, top, _) = self.header_window(rows, seen)?;
        let (next, ..) = headers.at(top);
        Some(headers.facts.sticky[next.checked_sub(1)?] as u32)
    }

    pub(super) fn pinned(&self, rows: u32, seen: &Window) -> Option<u32> {
        self.sticking(rows, seen).and_then(|(row, moved, _)| (moved > 0.0).then_some(row))
    }

    fn header_window(&self, rows: u32, seen: &Window) -> Option<(Headers<'_>, f64, f64)> {
        let facts = &self.facts.get(&self.identity(rows))?.facts;
        let tree = &self.layout.tree;
        let list = tree.host(rows)?;
        if facts.sticky.is_empty() || seen.scroll.is_none() || seen.across || !seen.length.is_finite() {
            return None;
        }
        let state = tree.rows(rows);
        let settled = state.valid
            && state.offsets.len() == state.count()
            && state.heights.len() == state.count();
        let padding = tree.style(list).padding;
        let room = tree.n(list).frame.height - padding.top - padding.bottom;
        let end = if facts.fixed { state.total.max(room) } else { state.total };
        if !settled || seen.top >= end {
            return None;
        }
        Some((Headers { layout: self, rows, facts }, seen.top + inset(tree, rows), end))
    }

    fn sticking(&self, rows: u32, seen: &Window) -> Option<(u32, f64, bool)> {
        let (headers, top, end) = self.header_window(rows, seen)?;
        let state = self.layout.tree.rows(rows);
        let facts = headers.facts;
        let (next, measured, next_start) = headers.at(top);
        let row = facts.sticky[next.checked_sub(1)?];
        let span = measured.unwrap_or_else(|| headers.span(row));
        let origin = state.offsets[row];
        let mut y = top - span.lead;
        if !facts.fixed && let Some(start) = next_start.or_else(|| headers.start(next)) {
            y = y.min(start - span.end);
        }
        Some((row as u32, (y.min(end - span.end) - origin).max(0.0), span.mixed))
    }

    pub(super) fn pin_holds(&self, rows: u32, seen: &Window, pinned: &mut Vec<u32>) -> Option<[f64; 2]> {
        let (headers, top, end) = self.header_window(rows, seen)?;
        let state = self.layout.tree.rows(rows);
        let facts = headers.facts;
        let (next_pos, measured, next_start) = headers.at(top);
        let next_start = next_start.or_else(|| headers.start(next_pos));
        let next = next_start.map_or(f64::INFINITY, |start| start - top);
        let Some(position) = next_pos.checked_sub(1) else { return Some([f64::NEG_INFINITY, next]) };
        let row = facts.sticky[position];
        let span = measured.unwrap_or_else(|| headers.span(row));
        let origin = *state.offsets.get(row)?;
        let free = top - span.lead;
        let mut y = free;
        if !facts.fixed && let Some(next_start) = next_start {
            y = y.min(next_start - span.end);
        }
        let dy = (y.min(end - span.end) - origin).max(0.0);
        if origin + dy < free {
            return Some([origin + dy - free, next - 0.01]);
        }
        if dy <= 0. {
            let is_first = facts.sticky.first() == Some(&row);
            return Some([if is_first { f64::NEG_INFINITY } else { 0. }, 0.]);
        }
        let mut last = state.total - span.end;
        if !facts.fixed && next.is_finite() {
            last = last.min(next + top - span.end);
        }
        let row_element = *state.elements.get(row)?;
        if row_element == NIL {
            return None;
        }
        if span.mixed {
            headers.views(row_element, &mut |child| pinned.push(child), &mut false);
        } else {
            pinned.push(row_element);
        }
        Some([origin - free, (last - free).max(0.)])
    }

    pub fn row_facts(&self, id: crate::identity::InstanceId, revision: u64) -> Option<&crate::session::RowFacts> {
        if self.learned != revision { return None; }
        Some(&self.facts.get(&id)?.facts)
    }

    pub fn header_nodes(&self, rows: u32) -> &[u32] {
        self.facts.get(&self.identity(rows)).map_or(&[], |learned| &learned.facts.sticky_nodes)
    }

    pub fn has_headers(&self, rows: u32) -> bool {
        self.facts.get(&self.identity(rows)).is_some_and(|learned| !learned.facts.sticky.is_empty())
    }

    pub(crate) fn held_during_slide(&self, element: u32, slide: crate::page::Scroll) -> bool {
        let Some(scroll) = self.element(slide.instance as usize) else { return false };
        let tree = &self.layout.tree;
        let mut parent = tree.n(element).parent;
        while parent != NIL && parent != scroll {
            if tree.is_lazy(parent) && self.has_headers(parent)
                && let Some(seen) = self.window(parent, Default::default())
                && seen.scroll == Some(scroll)
            {
                let mut fixed = Vec::new();
                if let Some([lo, hi]) = self.pin_holds(parent, &seen, &mut fixed)
                    && (lo..=hi).contains(&slide.distance)
                    && fixed.into_iter().any(|part| part == element || self.is_inside(element, part))
                {
                    return true;
                }
            }
            parent = tree.n(parent).parent;
        }
        false
    }

    pub fn header_at(&self, rows: u32, viewport: super::box_model::Size, offset: f64) -> Option<(u32, f64, bool)> {
        let mut seen = self.window(rows, viewport)?;
        seen.top += offset - self.layout.tree.offset(seen.scroll?).y;
        self.sticking(rows, &seen)
    }

    pub fn row_window(&self, rows: u32, viewport: super::box_model::Size) -> (std::ops::Range<u32>, Option<(u32, f64, bool)>) {
        let Some(seen) = self.window(rows, viewport) else { return (0..0, None) };
        (self.shown_rows(rows, &seen), self.sticking(rows, &seen))
    }

}

pub(crate) enum PinnedViews {
    One([u32; 1]),
    Many(Vec<u32>),
}

impl PinnedViews {
    pub(crate) fn as_slice(&self) -> &[u32] {
        match self {
            Self::One(one) => one,
            Self::Many(many) => many,
        }
    }
}

pub(crate) enum HeldHeaders {
    One(PinnedViews, f64),
    Many(Vec<u32>, Vec<f64>),
}

impl HeldHeaders {
    pub(crate) fn views(&self) -> &[u32] {
        match self {
            Self::One(views, _) => views.as_slice(),
            Self::Many(views, _) => views,
        }
    }

    pub(crate) fn placed(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        self.views().iter().enumerate().map(|(i, &view)| {
            let shift = match self {
                Self::One(_, shift) => *shift,
                Self::Many(_, shifts) => shifts[i],
            };
            (view, shift)
        })
    }
}

impl PageLayout {
    fn only_groups(&self, e: u32) -> bool {
        let paint = &self.paints[e as usize];
        self.layout.tree.n(e).kind.transparent()
            && !self.layout.tree.style(e).has(flag::HIDDEN)
            && !self.concealed.holds(e)
            && paint.depth == 0.
            && paint.opacity == 1.
            && !paint.clips
            && !paint.masks
            && (self.effects.is_empty() || self.effects.get(&e).is_none())
    }

    pub(crate) fn header_host(&self, rows: u32) -> u32 {
        let mut at = rows;
        while self.only_groups(at) && self.layout.tree.n(at).parent != NIL {
            at = self.layout.tree.n(at).parent;
        }
        at
    }

    pub(crate) fn stacks_rows(&self, host: u32) -> bool {
        !self.layout.tree.n(host).kind.transparent() && self.is_layered(host)
    }

    pub(crate) fn held_headers(&self, host: u32) -> Option<HeldHeaders> {
        if !self.holds_headers {
            return None;
        }
        let tree = &self.layout.tree;
        let node = tree.n(host);
        if node.kind != Kind::ForEach && node.kids.is_empty() {
            return None;
        }
        let mut matched = self.lists.iter().copied().filter(|&rows| {
            tree.is_lazy(rows) && self.has_headers(rows) && self.header_host(rows) == host
        });
        let first = matched.next()?;
        let stacks = self.stacks_rows(host);
        let Some(second) = matched.next() else {
            let Some((mut views, shift)) = self.pinned_views_inline(first) else {
                return Some(HeldHeaders::Many(Vec::new(), Vec::new()));
            };
            if stacks && views.as_slice().iter().any(|&view| self.flattens_in_stack(view)) {
                let mut ordered = Vec::new();
                self.stacked_views(views.as_slice(), &mut ordered);
                views = PinnedViews::Many(ordered);
            }
            return Some(HeldHeaders::One(views, shift));
        };
        let mut lists: Vec<u32> = [first, second].into_iter().chain(matched).collect();
        lists.sort_unstable_by_key(|&rows| self.instance_of(rows));
        let mut ordered = Vec::new();
        let mut shifts = Vec::new();
        for rows in lists {
            let Some((views, shift)) = self.pinned_views_inline(rows) else { continue };
            if stacks {
                self.stacked_views(views.as_slice(), &mut ordered);
            } else {
                ordered.extend_from_slice(views.as_slice());
            }
            shifts.resize(ordered.len(), shift);
        }
        Some(HeldHeaders::Many(ordered, shifts))
    }

    fn pinned_row(&self, rows: u32) -> Option<(Headers<'_>, u32, f64, bool)> {
        let facts = &self.facts.get(&self.identity(rows))?.facts;
        if facts.sticky.is_empty() {
            return None;
        }
        let seen = self.window(rows, Default::default())?;
        let (index, dy, mixed) = self.sticking(rows, &seen)?;
        let row = *self.layout.tree.rows(rows).elements.get(index as usize)?;
        (row != NIL && dy > 0.0).then_some((Headers { layout: self, rows, facts }, row, dy, mixed))
    }

    pub(crate) fn has_pinned_views(&self, rows: u32) -> bool {
        self.pinned_row(rows).is_some()
    }

    pub(crate) fn pinned_views_inline(&self, rows: u32) -> Option<(PinnedViews, f64)> {
        let (headers, row, dy, mixed) = self.pinned_row(rows)?;
        if !mixed {
            return Some((PinnedViews::One([row]), dy));
        }
        let mut first = None;
        let mut many: Option<Vec<u32>> = None;
        headers.views(
            row,
            &mut |child| {
                if let Some(list) = &mut many {
                    list.push(child);
                } else if let Some(prev) = first {
                    many = Some(vec![prev, child]);
                } else {
                    first = Some(child);
                }
            },
            &mut false,
        );
        let views = if let Some(list) = many {
            PinnedViews::Many(list)
        } else {
            PinnedViews::One([first.unwrap_or(row)])
        };
        Some((views, dy))
    }

    pub fn pinned_views(&self, rows: u32) -> Option<(Vec<u32>, f64)> {
        let (views, dy) = self.pinned_views_inline(rows)?;
        Some((
            match views {
                PinnedViews::One(one) => vec![one[0]],
                PinnedViews::Many(many) => many,
            },
            dy,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::DecodeProfile;
    use crate::document::decode;
    use crate::layout::box_model::Size;
    use crate::layout::engine::TextAnswer;
    use crate::layout::page::{TextHost, TextItem};
    use crate::model::Trust;
    use crate::session::Session;

    struct Blank;

    impl TextHost for Blank {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer { size: Size::default(), reusable: true }
        }

        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    fn sticky_page() -> (PageLayout, u32, Window) {
        let hex = "4c4f4f4d0a00040008696e66696e697479037265640463656c6c00000000020102000702000003000605120c07020000030a060500081100050b0003280d00050111000502c600028800020013000001001700031d0005030a0003500b0003500013000001020f00012601010201031000022700060a03000302030403060308030a030c030e0310031228010001040d00032200030401000300c500035001050c00000106070000070000";
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let viewport = Size { width: 100.0, height: 80.0 };
        page.show(&mut session, &mut Blank, viewport).unwrap();
        let rows = page.lists.iter().copied().find(|&r| page.has_headers(r)).unwrap();
        let seen = page.window(rows, viewport).unwrap();
        (page, rows, seen)
    }

    #[test]
    fn asking_for_a_header_keeps_the_row_even_before_it_moves() {
        let (mut page, rows, mut seen) = sticky_page();
        let id = page.identity(rows);
        let sticky = page.facts[&id].facts.sticky.clone();
        let offsets = page.layout.tree.rows(rows).offsets.clone();
        for fixed in [false, true] {
            page.facts.get_mut(&id).unwrap().facts.fixed = fixed;
            for &row in &sticky {
                for delta in [-1.0, 0.0, 1.0] {
                    seen.top = offsets[row] + delta;
                    assert_eq!(page.header(rows, &seen), page.sticking(rows, &seen).map(|(row, ..)| row));
                }
            }
        }
        seen.top = offsets[sticky[0]];
        assert_eq!(page.header(rows, &seen), Some(sticky[0] as u32));
        assert_eq!(page.pinned(rows, &seen), None);
        page.layout.tree.rows_mut(rows).heights.clear();
        assert_eq!(page.header(rows, &seen), None);
    }

    #[test]
    fn pin_holds_rejects_unsettled_or_invalid_windows_before_measuring_headers() {
        let (mut page, rows, seen) = sticky_page();
        let viewport = Size { width: 100.0, height: 80.0 };
        let make = |page: &PageLayout, top, length, scroll, across| {
            let mut window = page.window(rows, viewport).unwrap();
            window.top = top;
            window.length = length;
            window.scroll = scroll;
            window.across = across;
            window
        };
        let (length, scroll) = (seen.length, seen.scroll);
        let mut pinned = Vec::new();
        let sticky = page.facts.get(&page.identity(rows)).unwrap().facts.sticky.clone();
        assert!(sticky.len() >= 2);
        {
            let state = page.layout.tree.rows_mut(rows);
            state.offsets[sticky[0]] = 50.0;
            state.offsets[sticky[1]] = 120.0;
            state.valid = false;
        }
        assert_eq!(page.pin_holds(rows, &make(&page, 0.0, length, scroll, false), &mut pinned), None);

        page.layout.tree.rows_mut(rows).valid = true;
        assert_eq!(page.pin_holds(rows, &make(&page, 0.0, length, scroll, true), &mut pinned), None);
        assert_eq!(page.pin_holds(rows, &make(&page, 0.0, length, None, false), &mut pinned), None);
        assert_eq!(page.pin_holds(rows, &make(&page, 0.0, f64::INFINITY, scroll, false), &mut pinned), None);
        let total = page.layout.tree.rows(rows).total;
        assert_eq!(page.pin_holds(rows, &make(&page, total + 10.0, length, scroll, false), &mut pinned), None);
        assert_eq!(page.pin_holds(rows, &make(&page, 0.0, length, scroll, false), &mut pinned), Some([f64::NEG_INFINITY, 50.0]));
    }

    #[test]
    fn pin_holds_does_not_index_missing_heights_when_unsettled() {
        let (mut page, rows, mut window) = sticky_page();
        let mut pinned = Vec::new();
        let sticky = page.facts.get(&page.identity(rows)).unwrap().facts.sticky.clone();
        assert!(sticky.len() >= 2);
        {
            let state = page.layout.tree.rows_mut(rows);
            state.offsets[sticky[0]] = 50.0;
            state.offsets[sticky[1]] = 120.0;
            state.heights.clear();
            state.valid = false;
        }
        window.top = 130.0;
        assert_eq!(page.pin_holds(rows, &window, &mut pinned), None);
    }
}
