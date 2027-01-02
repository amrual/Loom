use super::{Node, Presenter, SCROLL_THUMB, PROTECTED, Sink, Style, Tree, find, is_root, send, send_style};
use loom_runtime::{display::{Command, Effect, Step}, hashing::Map, layout::tree::Kind, page::{ScrollMark, Snapshot}};
use std::{collections::HashSet, sync::Mutex};

const FIXED: usize = 24;

pub(super) struct Plan {
    scroll: u32,
    planes: Vec<Plane>,
    #[cfg(test)]
    range: [f64; 2],
    shown: f64,
    pub(super) slid: Option<f64>,
}

struct Plane {
    parent: u64,
    parent_at: usize,
    fixed: Vec<(u64, usize)>,
}

pub(super) struct Slid<'a> {
    plan: Option<&'a Plan>,
    inside: &'a Map<u64, bool>,
}

impl<'a> Slid<'a> {
    pub(super) fn of(plan: Option<&'a Plan>, inside: &'a Map<u64, bool>) -> Self { Self { plan: plan.filter(|plan| plan.slid.is_some()), inside } }

    pub(super) fn distance(&self, id: u64) -> f64 {
        self.plan.filter(|_| self.inside.get(&id) == Some(&true)).and_then(|plan| plan.slid).unwrap_or(0.)
    }
}

impl Plan {
    pub(super) fn moved(&self, id: u64) -> bool {
        self.slid.is_some() && self.planes.iter().any(|p| p.parent == id || p.fixed.iter().any(|&(fixed, _)| fixed == id))
    }
}

type Free = (Vec<u32>, [f64; 2]);

pub(super) struct Drawn {
    mark: ScrollMark,
    free: Free,
}

impl Drawn {
    pub(super) fn of(s: &Snapshot<'_, '_>) -> Option<Self> {
        let mark = s.scroll_mark()?;
        let free = s.layout.slides_freely(s.session, mark.scroll, s.display.surface()?.0)?;
        Some(Self { mark, free })
    }
}

pub(super) struct Scrolled {
    distance: f64,
    thumbs: Vec<(usize, Node)>,
}

pub(super) fn thumb(s: &Snapshot<'_, '_>, cmd: &Command, operands: impl FnOnce() -> Vec<f64>) -> Option<Node> {
    let Step::Group { effect: Effect::Clip(shell), .. } = cmd.step else { return None };
    let item = s.session.instances().get(cmd.instance as usize).filter(|item| item.kind == Kind::Scroll as u8)?;
    let (knob, color, clock) = s.layout.native_scroller(cmd.element, shell.frame)?;
    let mut node = Node { identity: item.identity.0, instance: cmd.instance, style: Style { kind: 4, color, ..Style::default() }, operands: operands(), ..Node::default() };
    node.style.shell(knob);
    node.style.flags |= 2;
    if let Some([start, duration]) = clock {
        node.style.flags |= 512 | 64;
        node.operands.extend([7., 0., 2., start, duration, 0., 1.,
                              8., 0., 1., 0., 0., 1., 1.,
                              8., 1., 0., 0., 0., 1., 1.]);
    }
    if let Some(([start, duration], from)) = s.layout.scroller_turn(cmd.element) {
        node.style.flags |= 512;
        let [_, _, width, height] = node.style.frame;
        for (path, from, to) in [(5., width - from, 0.), (18., from / 2., knob.radii[0])] {
            node.operands.extend([7., path, 2., start, duration, 0., 1.,
                                  8., 0., from, 0., 0., 0.58, 1.,
                                  8., 1., to, 0., 0., 0.58, 1.]);
        }
        node.operands.extend([7., 20., 2., start, duration, 0., 1.,
                              8., 0., 1., 0., 0., 0.58, 1.,
                              0., 0., 0., from, height, 0., 0.,
                              8., 1., 1., 0., 0., 0.58, 1.,
                              0., 0., 0., width, height, 0., 0.]);
    }
    Some(node)
}

impl Presenter {
    pub(super) fn scrolled(&mut self, s: &Snapshot<'_, '_>, scale: f64) -> Option<Scrolled> {
        let drawn = self.drawn.as_ref()?;
        if !s.effects.is_empty() || !self.routes.is_empty() { return None }
        let distance = s.scrolled_since(&drawn.mark)?;
        if distance < drawn.free.1[0] || distance > drawn.free.1[1] || ((distance * scale).round() - distance * scale).abs() > 1e-3 {
            return None;
        }
        let scroll = s.layout.instance(drawn.mark.scroll)?;
        if self.slide.is_none() {
            super::recycle(&mut self.inside);
            self.slide = plan(&self.previous, s, scroll, &drawn.free, &mut self.inside);
        }
        let plan = self.slide.as_ref().filter(|plan| plan.scroll == scroll)?;
        let mut left = self.previous.places.iter().filter(|(key, _)| key.1 & !PROTECTED == SCROLL_THUMB).count();
        let mut thumbs = Vec::new();
        for cmd in &s.display.drawing()?.commands {
            let Some(mut next) = thumb(s, cmd, Vec::new) else { continue };
            let at = self.previous.places.iter().position(|(key, _)| key.0 == next.identity && key.1 & !PROTECTED == SCROLL_THUMB)?;
            let (id, before) = &self.previous.nodes[at];
            (next.style.shift, next.style.inner) = (before.style.shift, before.style.inner);
            left = left.checked_sub(1)?;
            if next != *before {
                if cmd.instance != scroll || plan.planes.iter().any(|plane| plane.fixed.iter().any(|fixed| fixed.0 == *id)) { return None }
                thumbs.push((at, next));
            }
        }
        (left == 0).then_some(Scrolled { distance, thumbs })
    }

    pub(super) fn show(&mut self, Scrolled { distance, thumbs }: Scrolled, ctx: usize, sink: Sink) {
        for (at, node) in &thumbs { send(sink, ctx, 0, self.previous.nodes[*at].0, node); }
        send_style(sink, ctx, 1, 0, &Style::default());
        for (at, node) in thumbs {
            send(sink, ctx, 2, self.previous.nodes[at].0, &node);
            self.previous.nodes[at].1 = node;
        }
        if let Some(plan) = &mut self.slide { plan.shown = distance; }
        self.move_planes(distance, ctx, sink);
        send_style(sink, ctx, 5, 0, &Style::default());
    }

    pub(super) fn settle(&mut self, ctx: usize, sink: Sink) -> bool {
        let Some(distance) = self.slide.as_ref().filter(|plan| plan.slid.is_some_and(|slid| slid != plan.shown)).map(|plan| plan.shown) else { return false };
        send_style(sink, ctx, 1, 0, &Style::default());
        self.move_planes(distance, ctx, sink);
        send_style(sink, ctx, 5, 0, &Style::default());
        true
    }

    fn move_planes(&mut self, distance: f64, ctx: usize, sink: Sink) {
        let Some(plan) = &mut self.slide else { return };
        plan.slid = Some(distance);
        for plane in &plan.planes {
            let inner = if let Some((id, node)) = self.previous.nodes.get_mut(plane.parent_at) {
                let old = node.style.inner;
                node.style.inner[1] += distance;
                let inner = node.style.inner;
                send_style(sink, ctx, if is_root(*id) { 9 } else { 8 }, *id, &node.style);
                node.style.inner = old;
                inner
            } else {
                [0.; 2]
            };
            for &(_, at) in &plane.fixed {
                if let Some((id, node)) = self.previous.nodes.get_mut(at) {
                    let old = node.style.shift;
                    node.style.shift = inner;
                    send_style(sink, ctx, 8, *id, &node.style);
                    node.style.shift = old;
                }
            }
        }
    }
}

fn plan(tree: &Tree, s: &Snapshot<'_, '_>, scroll: u32, (pinned, _range): &Free, inside: &mut Map<u64, bool>) -> Option<Plan> {
    if tree.viewport_effects {
        return None;
    }
    let element = s.layout.element(scroll as usize)?;
    inside.extend(tree
        .nodes
        .iter()
        .map(|(id, node)| {
            let own = (!is_root(*id)).then(|| s.layout.element(node.instance as usize)).flatten();
            (*id, own.is_some_and(|e| {
                s.layout.is_inside(e, element) && !pinned.iter().any(|&view| e == view || s.layout.is_inside(e, view))
            }))
        }));
    let holders = tree
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, (id, node))| !inside[id] && node.children.iter().any(|child| inside.get(child) == Some(&true)));
    let mut planes: Vec<Plane> = Vec::new();
    for (parent_at, (parent, node)) in holders {
        if !node.style.slides_inside() {
            return None;
        }
        if let Some(first) = planes.first() {
            let original = &tree.nodes[first.parent_at].1;
            let of_scroll = |n: &super::Node| n.instance == scroll && (n.style.kind == 4 || n.style.kind == 5 && n.style.flags == super::LIST_CONTENT);
            if !(of_scroll(node) && of_scroll(original)) && !(super::ROOTS.contains(parent) && super::ROOTS.contains(&first.parent)) {
                return None;
            }
        }
        let fixed_ids: Vec<u64> = node.children.iter().copied().filter(|child| inside.get(child) != Some(&true)).collect();
        if fixed_ids.len() > FIXED {
            return None;
        }
        let mut fixed = Vec::with_capacity(fixed_ids.len());
        if !fixed_ids.is_empty() {
            for (at, (id, node)) in tree.nodes.iter().enumerate() {
                if fixed_ids.contains(id) {
                    if matches!(node.style.kind, 24 | 25) {
                        return None;
                    }
                    fixed.push((*id, at));
                }
            }
        }
        planes.push(Plane { parent: *parent, parent_at, fixed });
    }
    (!planes.is_empty()).then_some(Plan {
        scroll,
        planes,
        #[cfg(test)]
        range: *_range,
        shown: 0.,
        slid: None,
    })
}

#[cfg(test)]
pub(crate) fn slide(handle: u64, page: u64, scroll: u32, distance: f64, scale: f64, ctx: usize, sink: Sink) -> Option<bool> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    let state = &mut *state;
    let stamp = state.stamp?;
    if !distance.is_finite() || ((distance * scale).round() - distance * scale).abs() > 1e-3 {
        return Some(false);
    }
    if state.slide.as_ref().is_none_or(|plan| plan.scroll != scroll) {
        if state.slide.as_ref().is_some_and(|plan| plan.slid.is_some()) {
            return Some(false);
        }
        let previous = &state.previous;
        state.slide = crate::with_page_snapshot(page, |s| {
            if (s.session_id, s.revision) != (stamp.0, stamp.1) { return None }
            let free = s.layout.slides_freely(s.session, s.layout.element(scroll as usize)?, s.display.surface()?.0)?;
            plan(previous, &s, scroll, &free, &mut state.inside)
        })?;
        super::recycle(&mut state.inside);
    }
    let Some(plan) = &state.slide else { return Some(false) };
    let distance = plan.shown + distance;
    if distance < plan.range[0] || distance > plan.range[1] {
        return Some(false);
    }
    send_style(sink, ctx, 1, 0, &Style::default());
    state.move_planes(distance, ctx, sink);
    send_style(sink, ctx, 5, 0, &Style::default());
    Some(true)
}

#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub struct SlideMove {
    pub(crate) distance: f64,
    pub(crate) bounce: f64,
    pub(crate) scroll: u32,
    pub(crate) missing: bool,
    pub(crate) vertical: bool,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlideTurn {
    pub(crate) distance: f64,
    pub(crate) revision: u64,
    pub(crate) scroll: u32,
    pub(crate) slid: bool,
    pub(crate) render: bool,
    pub(crate) due: bool,
}

#[cfg(test)]
impl SlideTurn {
    pub(crate) const RENDER: Self = Self { distance: 0., revision: 0, scroll: u32::MAX, slid: false, render: true, due: false };
}

#[cfg(test)]
pub(crate) fn turn(handle: u64, page: u64, moves: &[SlideMove], (slid, shown): (u32, f64), scale: f64, now: f64, ctx: usize, sink: Sink) -> SlideTurn {
    let mut moved = None;
    for one in moves.iter() {
        let step = crate::scroll::Slide::step(one.distance, one.missing, moved.is_some(), one.vertical, one.bounce, scale);
        match step.action {
            1 => moved = Some((one.scroll, step.distance)),
            2 => return SlideTurn::RENDER,
            _ => {}
        }
    }
    let (scroll, distance) = moved.unwrap_or((slid, 0.));
    let turns = scroll != u32::MAX && distance != shown;
    if turns && slide(handle, page, scroll, distance, scale, ctx, sink) != Some(true) {
        return SlideTurn::RENDER;
    }
    match crate::page::slide_due(page, now) {
        Some((due, revision)) => SlideTurn { distance, revision, scroll, slid: turns, render: false, due },
        None => SlideTurn::RENDER,
    }
}

pub(crate) fn inside(handle: u64, page: u64, node: u32, ordinal: u32, ctx: usize, sink: Sink) -> Option<()> {
    let top = inside_layers(handle, page, node, ordinal)?;
    send(sink, ctx, 10, 0, &super::Node { children: top, ..super::Node::default() });
    Some(())
}

pub(super) fn inside_layers(handle: u64, page: u64, node: u32, ordinal: u32) -> Option<Vec<u64>> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    let stamp = state.stamp?;
    crate::with_page_snapshot(page, |s| {
        if (s.session_id, s.revision) != (stamp.0, stamp.1) {
            return None;
        }
        let list = s.session.instances();
        if node == u32::MAX - 1 {
            use loom_runtime::layout::tree::Kind;
            return Some(state.previous.nodes.iter().filter_map(|(id, n)| {
                let kind = list.get(n.instance as usize)?.kind;
                (n.style.kind == 4 && matches!(Kind::from_code(kind), Some(Kind::Scroll | Kind::HScroll))).then_some(*id)
            }).collect());
        }
        let is_scroll = node == u32::MAX || node == u32::MAX - 3;
        let at = if is_scroll || node == u32::MAX - 2 {
            ordinal as usize
        } else {
            (0..list.len()).filter(|&at| list[at].node.0 == node).find(|&at| super::name(list, at) == ordinal)?
        };
        let element = s.layout.element(at)?;
        let pinned = s.display.surface().and_then(|surface| s.layout.slides_freely(s.session, element, surface.0));
        let mut pinned = pinned.map(|(views, _)| views).filter(|_| is_scroll).unwrap_or_default();
        if is_scroll {
            state.flight_origins.retain(|&(id, y)| {
                let Some(row) = list.iter().position(|item| item.identity.0 == id).and_then(|at| s.layout.element(at)) else {
                    return false;
                };
                if (super::frame_on_page(&s.layout.layout.tree, row).y - y).abs() > 0.5 {
                    return false;
                }
                pinned.push(row);
                true
            });
        }
        let shared = node == u32::MAX && pinned.is_empty() && state.routes.is_empty();
        let track = if shared {
            state.previous.nodes.iter().find_map(|(id, n)| {
                (n.instance == ordinal && n.style.kind == 5 && n.style.flags == super::LIST_CONTENT).then_some(*id)
            })
        } else { None };
        Some(state.previous.topmost(|id, instance| {
            track == Some(id) || !is_root(id)
                && s.layout.element(instance as usize).is_some_and(|e| {
                    (!is_scroll && e == element || s.layout.is_inside(e, element))
                        && !pinned.iter().any(|&view| e == view || s.layout.is_inside(e, view))
                })
        }))
    })?
}

impl Tree {
    fn topmost(&self, is_inside: impl Fn(u64, u32) -> bool) -> Vec<u64> {
        let inside: HashSet<u64> = self.nodes.iter().filter(|(id, node)| is_inside(*id, node.instance)).map(|(id, _)| *id).collect();
        let holders = self.nodes.iter().filter(|(id, _)| !inside.contains(id));
        holders.flat_map(|(_, node)| &node.children).copied().filter(|child| inside.contains(child)).collect()
    }
}

#[test]
fn only_the_outermost_layers_of_a_row_are_named() {
    let node = |instance, children: &[u64]| super::Node { instance, children: children.to_vec(), ..super::Node::default() };
    let mut tree = Tree::default();
    tree.nodes = vec![(0, node(0, &[1, 4])), (1, node(1, &[2, 5])), (2, node(2, &[3])), (3, node(2, &[])), (4, node(2, &[])), (5, node(3, &[]))];
    assert_eq!(tree.topmost(|_, instance| instance == 2), [4, 2]);
    assert!(tree.topmost(|_, instance| instance == 9).is_empty());
}
