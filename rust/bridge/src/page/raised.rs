//! Which views the page paints above the host's native views on Linux and Windows,
//! and whether a press at a point is theirs.

use loom_runtime::{hashing::Set, identity::InstanceId, layout::tree::Kind, model::Value, page::{Page, Snapshot}, values::Values};

const OPACITY: u16 = 22;
const HIDDEN: u16 = 41;
const OFFSET_X: u16 = 44;
const OFFSET_Y: u16 = 45;
const ABOVE_NATIVES: u16 = 201;
/// The host allows raised content inside its vertical scroll views, if media or hosted views follow them.
pub(super) const IN_SCROLLS: u64 = 1;
/// The host keeps later content over media that scrolls.
pub(super) const LIFTS: u64 = 2;
pub(super) const MEDIA_FOLLOWS: u64 = 4;
pub(super) const HOSTED_FOLLOWS: u64 = 8;

#[derive(Default)]
pub(super) struct State {
    marks: Set<InstanceId>,
    pub(super) unraised: Set<InstanceId>,
    host: u64,
    planes: Vec<InstanceId>,
}

#[derive(Clone, Copy, PartialEq)]
enum Plane {
    Root,
    Scroll(u32),
}

#[derive(Default)]
struct Above {
    raised: bool,
    in_scroll: bool,
}

fn prop(page: &Snapshot<'_, '_>, at: u32, key: u16) -> Option<Value> {
    let item = page.session.instances().get(at as usize)?;
    item.properties.slice(page.session.properties())?.iter().rev().find(|p| p.key == key).map(|p| p.value)
}

fn above(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> Option<Above> {
    let Some(value) = prop(page, at, ABOVE_NATIVES) else { return Some(Above::default()) };
    let Value::Record(record) = value else { return Some(Above { raised: values.truth(value).ok()?, in_scroll: false }) };
    let (names, fields) = values.record(record).ok()?;
    let field = |name| names.iter().position(|&key| values.string(key) == Ok(name)).and_then(|at| values.truth(fields[at]).ok());
    Some(Above { raised: field("value").unwrap_or(true), in_scroll: field("inScroll").unwrap_or(false) })
}

fn hidden(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> bool {
    prop(page, at, HIDDEN).is_some_and(|value| values.truth(value).unwrap_or(false))
}

fn kind(page: &Snapshot<'_, '_>, at: u32) -> Option<Kind> {
    Kind::from_code(page.session.instances().get(at as usize)?.kind)
}

fn parent(page: &Snapshot<'_, '_>, at: u32) -> Option<u32> {
    page.session.instances().get(at as usize)?.parent
}

/// The plane the ancestors of a view leave it: the root, one vertical scroll view, or none.
fn plane(page: &Snapshot<'_, '_>, at: u32, in_scroll: bool, in_lists: bool) -> Option<Plane> {
    let (mut scroll, mut list, mut horizontal) = (None, false, false);
    let mut next = parent(page, at);
    while let Some(x) = next {
        let kind = kind(page, x)?;
        let pager = || page.layout.element(x as usize).is_some_and(|e| page.layout.layout.tree.is_pager(e));
        if kind == Kind::List {
            if list || scroll.is_some() || !in_lists { return None }
            list = true;
        } else if in_scroll && (kind == Kind::HList || kind == Kind::HScroll && !pager()) {
            if scroll.is_some() || list { return None }
            horizontal = true;
        } else if matches!(kind, Kind::Scroll | Kind::HScroll | Kind::HList) {
            if scroll.is_some() || horizontal || kind != Kind::Scroll { return None }
            scroll = Some(x);
        }
        next = parent(page, x);
    }
    match scroll {
        Some(scroll) => Some(Plane::Scroll(scroll)),
        None => (!list).then_some(Plane::Root),
    }
}

/// The scroll view that content the host marked as lying over media moves with.
fn over_media(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> Option<Plane> {
    over_media_from(page, values, at).map(Plane::Scroll)
}

fn over_media_from(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> Option<u32> {
    let mut found = None;
    let mut next = parent(page, at);
    while let Some(x) = next {
        let raised = above(page, values, x)?.raised;
        if found.is_none() {
            match kind(page, x)? {
                Kind::HScroll | Kind::HList => return None,
                Kind::Scroll if raised => return None,
                Kind::Scroll => found = Some(x),
                _ => {}
            }
        } else if raised {
            return None;
        }
        next = parent(page, x);
    }
    found
}

fn wanted(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32, host: u64, marked: &Set<u32>) -> Option<Plane> {
    let own = above(page, values, at)?;
    if !own.raised {
        return if marked.contains(&at) { over_media(page, values, at) } else { None };
    }
    let in_scrolls = host & IN_SCROLLS != 0 && host & (MEDIA_FOLLOWS | HOSTED_FOLLOWS) != 0;
    match plane(page, at, own.in_scroll, in_scrolls && host & LIFTS != 0)? {
        Plane::Root => Some(Plane::Root),
        scroll => in_scrolls.then_some(scroll),
    }
}

pub(super) fn drawn(page: &mut Page<'_>, host: u64) -> Option<Set<u32>> {
    let page = page.snapshot().ok()?;
    let (values, marked) = (page.session.values(), Set::default());
    Some((0..page.session.instances().len() as u32).filter(|&at| wanted(&page, &values, at, host, &marked).is_some()).collect())
}

/// The views a press may belong to: those of the plane of `scroll`, or of the root.
/// With `part`, only views drawn over it and outside it: a native view inside that part
/// already lies under everything else of the part.
pub(super) fn views(page: &mut Page<'_>, state: &State, scroll: Option<u32>, part: Option<u32>) -> Option<Set<u32>> {
    let page = page.snapshot().ok()?;
    let values = page.session.values();
    let (host, marked) = (state.host, &marked(&page, &values, state));
    let target = scroll.map_or(Plane::Root, Plane::Scroll);
    let mut found = Set::default();
    for at in 0..page.session.instances().len() as u32 {
        if (above(&page, &values, at)?.raised || marked.contains(&at)) && wanted(&page, &values, at, host, marked) == Some(target) {
            found.insert(at);
        }
    }
    if let Some(part) = part {
        let (mut order, mut own) = (0_u32, None);
        let mut ranks = loom_runtime::hashing::Map::default();
        page.layout.visit_paint_order(|_, at| {
            if at == part { own = Some(order) }
            if found.contains(&at) { ranks.insert(at, order); }
            order += 1;
        });
        found.retain(|&at| {
            !std::iter::successors(Some(at), |&x| parent(&page, x)).any(|x| x == part)
                && ranks.get(&at).copied().unwrap_or(0) > own.unwrap_or(0)
        });
    }
    Some(found)
}

fn marked(page: &Snapshot<'_, '_>, values: &Values<'_>, state: &State) -> Set<u32> {
    if state.marks.is_empty() { Set::default() } else { marked_in(page, values, state, &Tree::new(page)) }
}

fn marked_in(page: &Snapshot<'_, '_>, values: &Values<'_>, state: &State, tree: &Tree) -> Set<u32> {
    state.marks.iter().filter_map(|&id| page.layout.mounted_instance(id)).filter(|&at| stays_over_media(page, values, tree, at)).collect()
}

struct Tree {
    children: Vec<Vec<u32>>,
    holds_media: Vec<bool>,
}

impl Tree {
    fn new(page: &Snapshot<'_, '_>) -> Self {
        let instances = page.session.instances();
        let mut tree = Tree { children: vec![Vec::new(); instances.len()], holds_media: vec![false; instances.len()] };
        for (at, item) in (0_u32..).zip(instances) {
            if let Some(parent) = item.parent { tree.children[parent as usize].push(at); }
            if item.kind == Kind::Media as u8 {
                for x in std::iter::successors(Some(at), |&x| parent(page, x)) {
                    if std::mem::replace(&mut tree.holds_media[x as usize], true) { break }
                }
            }
        }
        tree
    }
}

fn frame(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> Option<[f64; 4]> {
    let e = page.layout.element(at as usize)?;
    let f = page.layout.layout.tree.n(e).frame;
    let offset = |key| prop(page, at, key).and_then(|value| values.double(value)).unwrap_or(0.);
    Some([f.x + offset(OFFSET_X), f.y + offset(OFFSET_Y), f.width, f.height])
}

fn lift_stops(page: &Snapshot<'_, '_>, at: u32) -> bool {
    page.layout.element(at as usize).is_some_and(|e| page.layout.layout.tree.is_lazy(e))
        || matches!(kind(page, at), Some(Kind::Scroll | Kind::HScroll | Kind::List | Kind::HList))
}

fn keeps_lifted(page: &Snapshot<'_, '_>, values: &Values<'_>, at: u32) -> bool {
    let number = |key, plain: f64| prop(page, at, key).and_then(|value| values.double(value)).unwrap_or(plain);
    number(OPACITY, 1.) >= 1.
        && [81, 46, 146, 147].into_iter().all(|key| number(key, 1.) == 1.)
        && number(47, 0.) == 0.
        && [84, 78, 183].into_iter().all(|key| prop(page, at, key).is_none_or(|value| value == Value::Null))
}

fn stays_over_media(page: &Snapshot<'_, '_>, values: &Values<'_>, tree: &Tree, at: u32) -> bool {
    let mut current = at;
    while let Some(parent) = parent(page, current) {
        if lift_stops(page, parent) { break }
        if !keeps_lifted(page, values, parent) { return false }
        let mut after = false;
        for &sibling in &tree.children[parent as usize] {
            if after && !hidden(page, values, sibling) && tree.holds_media[sibling as usize] { return false }
            after |= sibling == current;
        }
        current = parent;
    }
    true
}

struct Marking<'a, 'b, 'c, 'd> {
    page: &'a Snapshot<'b, 'c>,
    values: &'a Values<'d>,
    tree: &'a Tree,
    state: &'a mut State,
    rect: [f64; 4],
    in_scroll: Option<bool>,
    raises: bool,
}

impl Marking<'_, '_, '_, '_> {
    fn identity(&self, at: u32) -> Option<InstanceId> {
        Some(self.page.session.instances().get(at as usize)?.identity)
    }

    fn transparent(&self, at: u32) -> bool {
        kind(self.page, at).is_some_and(Kind::transparent)
            && !self.page.layout.element(at as usize).is_some_and(|e| self.page.layout.layout.tree.is_lazy(e))
    }

    fn mark(&mut self, at: u32) -> bool {
        if hidden(self.page, self.values, at) || kind(self.page, at) == Some(Kind::Spacer) { return true }
        if self.transparent(at) {
            let tree = self.tree;
            return tree.children[at as usize].iter().all(|&child| self.mark(child));
        }
        let Some([x, y, width, height]) = frame(self.page, self.values, at) else { return true };
        let [left, top, wide, tall] = self.rect;
        if !(width > 0. && height > 0. && x < left + wide && left < x + width && y < top + tall && top < y + height) { return true }
        let Some(id) = self.identity(at) else { return true };
        if self.state.marks.contains(&id) { return true }
        if !*self.in_scroll.get_or_insert(self.raises) { return false }
        self.state.marks.insert(id);
        true
    }

    fn unmark(&mut self, at: u32) {
        if self.transparent(at) {
            let tree = self.tree;
            for &child in &tree.children[at as usize] { self.unmark(child); }
        } else if let Some(id) = self.identity(at) {
            self.state.marks.remove(&id);
        }
    }

    fn over(&mut self, media: u32) {
        let mut blocker = None;
        let mut at = media;
        while let Some(parent) = parent(self.page, at) {
            if lift_stops(self.page, parent) { break }
            if !keeps_lifted(self.page, self.values, parent) { blocker = Some(parent); }
            at = parent;
        }
        let Some(rect) = frame(self.page, self.values, media) else { return };
        self.rect = rect;
        let mut current = media;
        while let Some(parent) = parent(self.page, current) {
            if lift_stops(self.page, parent) { break }
            let tree = self.tree;
            let siblings = &tree.children[parent as usize];
            if siblings.len() > 1 && kind(self.page, parent) != Some(Kind::Fits) && siblings.last() != Some(&current)
                && let Some(index) = siblings.iter().position(|&s| s == current)
            {
                let mut start = index + 1;
                if blocker.is_none()
                    && let Some(last) = (index + 1..siblings.len()).rev()
                        .find(|&i| !hidden(self.page, self.values, siblings[i]) && tree.holds_media[siblings[i] as usize])
                {
                    start = last + 1;
                }
                let kept = if blocker.is_none() { start } else { siblings.len() };
                for &sibling in &siblings[index + 1..kept] { self.unmark(sibling); }
                if blocker.is_none() {
                    for &sibling in &siblings[start..] {
                        if !self.mark(sibling) { return }
                    }
                }
            }
            if !kind(self.page, parent).is_some_and(Kind::transparent)
                && let Some([x, y, ..]) = frame(self.page, self.values, parent)
            {
                self.rect[0] += x;
                self.rect[1] += y;
            }
            if blocker == Some(parent) { blocker = None; }
            current = parent;
        }
    }
}

pub(super) fn follows_scroll(host: u64, media: bool, layer: Option<Kind>) -> bool {
    layer == Some(Kind::Scroll) && (host & HOSTED_FOLLOWS != 0 || media && host & MEDIA_FOLLOWS != 0)
}

pub(super) fn container(page: &Snapshot<'_, '_>, at: u32, host: u64) -> Option<u32> {
    let media = host & MEDIA_FOLLOWS != 0 && kind(page, at) == Some(Kind::Media);
    if !follows_scroll(host, media, Some(Kind::Scroll)) { return None }
    std::iter::successors(parent(page, at), |&x| parent(page, x)).find(|&x| kind(page, x) == Some(Kind::Scroll))
}

pub(super) struct Hosted {
    pub scrolls: Vec<(InstanceId, Vec<InstanceId>)>,
    pub parts: Vec<(InstanceId, InstanceId)>,
    pub unraised: Vec<InstanceId>,
}

pub(super) fn hosted(page: &mut Page<'_>, state: &mut State, host: u64, media: &[InstanceId], slots: &[InstanceId]) -> Option<Hosted> {
    let page = page.snapshot().ok()?;
    let values = page.session.values();
    if state.host != host {
        state.marks.clear();
        state.host = host;
    }
    state.marks.retain(|&id| page.layout.mounted_instance(id).is_some());
    let hosted: Vec<u32> = slots.iter().filter_map(|&id| page.layout.mounted_instance(id)).collect();
    let tree = (host & LIFTS != 0 || !state.marks.is_empty()).then(|| Tree::new(&page));
    if host & LIFTS != 0 && let Some(tree) = &tree {
        for media in media.iter().filter_map(|&id| page.layout.mounted_instance(id)) {
            let raises = over_media_from(&page, &values, media).is_some();
            Marking { page: &page, values: &values, tree, state, rect: [0.; 4], in_scroll: None, raises }.over(media);
        }
    }
    let marked = tree.map_or_else(Set::default, |tree| marked_in(&page, &values, state, &tree));
    let identity = |at: u32| page.session.instances().get(at as usize).map(|item| item.identity);
    let order = std::cell::LazyCell::new(|| {
        let mut order = loom_runtime::hashing::Map::default();
        page.layout.visit_paint_order(|_, at| {
            let next = order.len();
            order.entry(at).or_insert(next);
        });
        order
    });
    let mut scrolls: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut parts = Vec::new();
    for &at in &hosted {
        let root = std::iter::successors(Some(at), |&x| parent(&page, x))
            .filter(|&x| above(&page, &values, x).is_some_and(|a| a.raised) && wanted(&page, &values, x, host, &marked) == Some(Plane::Root))
            .last();
        if let Some(part) = root { parts.push((at, part)); }
        let Some(scroll) = container(&page, at, host) else { continue };
        match scrolls.iter_mut().find(|(known, _)| *known == scroll) {
            Some((_, views)) => views.push(at),
            None => scrolls.push((scroll, vec![at])),
        }
    }
    parts.sort_by_key(|&(at, _)| order.get(&at).copied().unwrap_or(0));
    let mut unraised = Vec::new();
    for at in 0..page.session.instances().len() as u32 {
        if !above(&page, &values, at)?.raised { continue }
        let scroll = match wanted(&page, &values, at, host, &marked) {
            None => { unraised.extend(identity(at)); continue }
            Some(Plane::Scroll(scroll)) => scroll,
            Some(Plane::Root) => continue,
        };
        if scrolls.iter().any(|(known, _)| *known == scroll) { continue }
        let Some(over) = order.get(&scroll) else { continue };
        let behind: Vec<u32> = hosted.iter().copied().filter(|view| order.get(view).is_some_and(|rank| rank < over)).collect();
        if !behind.is_empty() { scrolls.push((scroll, behind)); }
    }
    state.unraised = unraised.iter().copied().collect();
    Some(Hosted {
        scrolls: scrolls.into_iter().filter_map(|(scroll, views)| Some((identity(scroll)?, views.into_iter().filter_map(identity).collect()))).collect(),
        parts: parts.into_iter().filter_map(|(view, part)| Some((identity(view)?, identity(part)?))).collect(),
        unraised,
    })
}

pub(super) enum Over {
    Scroll(InstanceId),
    Part(InstanceId),
}

pub(super) fn part(page: &mut Page<'_>, state: &State, scroll: Option<InstanceId>) -> Option<u8> {
    let Some(scroll) = scroll else {
        let uses = page.snapshot().ok()?.session.document().tree.properties.iter().any(|p| p.key == ABOVE_NATIVES);
        return Some(if uses { 2 } else { 0 });
    };
    let at = state.planes.iter().take(28).position(|&known| known == scroll);
    Some(at.map_or(0, |at| at as u8 + 3))
}

pub(super) fn draw_in(page: &mut Page<'_>, state: &mut State, planes: &[Over], presented: &[InstanceId]) -> Option<bool> {
    state.planes = planes.iter().map(|&(Over::Scroll(id) | Over::Part(id))| id).collect();
    let parts = {
        let page = page.snapshot().ok()?;
        let values = page.session.values();
        let marked = marked(&page, &values, state);
        let host = state.host;
        let count = page.session.instances().len() as u32;
        let raised: Vec<Option<Plane>> = (0..count).map(|at| {
            (above(&page, &values, at).is_some_and(|a| a.raised) || marked.contains(&at))
                .then(|| wanted(&page, &values, at, host, &marked)).flatten()
        }).collect();
        let over: Vec<(u32, usize)> = planes.iter().enumerate().filter_map(|(index, plane)| match plane {
            Over::Part(id) => Some((page.layout.mounted_instance(*id)?, index)),
            Over::Scroll(_) => None,
        }).collect();
        let mut parts = Vec::new();
        let mut put = |at: u32, index: usize| {
            if let Some(item) = page.session.instances().get(at as usize) { parts.push((item.identity, index)); }
        };
        if !planes.is_empty() {
            for (index, plane) in planes.iter().enumerate() {
                let Over::Scroll(id) = plane else { continue };
                let Some(scroll) = page.layout.mounted_instance(*id) else { continue };
                for at in (0..count).filter(|&at| raised[at as usize] == Some(Plane::Scroll(scroll))) { put(at, index); }
            }
            let mut passed = None;
            let mut waiting: Option<(u32, usize)> = None;
            page.layout.visit_paint_order(|_, at| {
                let inside = |root: u32| std::iter::successors(Some(at), |&x| parent(&page, x)).any(|x| x == root);
                if let Some((part, index)) = waiting && !inside(part) {
                    passed = Some(index);
                    waiting = None;
                }
                if let Some(index) = passed
                    && raised[at as usize] == Some(Plane::Root)
                    && !std::iter::successors(parent(&page, at), |&x| parent(&page, x)).any(|x| above(&page, &values, x).is_some_and(|a| a.raised))
                {
                    put(at, index);
                }
                if let Some(&(part, index)) = over.iter().find(|&&(part, _)| part == at) { waiting = Some((part, index)); }
            });
        }
        parts.extend(presented.iter().map(|&id| (id, planes.len())));
        parts
    };
    Some(page.raise_in_scrolls(parts))
}

#[cfg(test)]
mod tests;
