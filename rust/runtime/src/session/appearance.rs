use super::*;
use crate::controls::{Point, batch::Pinch, tab_session::Report};
use crate::hashing::{Map, Set, WordHasher};
use crate::layout::{
    box_model::Size,
    page::{PageLayout, TextHost},
    tree::Kind,
};
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LazyAnchor {
    pub(crate) list: InstanceId,
    pub(crate) key: Vec<u8>,
    pub(crate) path: Vec<u32>,
    pub(crate) node: NodeId,
    pub(crate) origin: InstanceId,
}

#[derive(Clone)]
pub(super) struct View {
    pub id: InstanceId,
    pub leave: Option<ActionId>,
    pub magnify: Option<ActionId>,
    pub rotate: Option<ActionId>,
    pub locals: Vec<Value>,
    place: Option<Place>,
}

#[derive(Clone, Copy)]
struct Place {
    path: u64,
    row: InstanceId,
}

impl View {
    pub(super) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        Ok(Self {
            id: self.id,
            leave: self.leave,
            magnify: self.magnify,
            rotate: self.rotate,
            locals: self
                .locals
                .iter()
                .map(|&v| values.transfer(v, arena, 0))
                .collect::<Result<_>>()?,
            place: self.place,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Hovered {
    now: Option<View>,
    pub left: Option<View>,
}

impl Hovered {
    pub(super) fn is_empty(&self) -> bool {
        self.now.is_none() && self.left.is_none()
    }

    pub(super) fn views(&mut self) -> impl Iterator<Item = &mut View> {
        self.now.iter_mut().chain(&mut self.left)
    }

    pub(super) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut carry = |view: &Option<View>| view.as_ref().map(|view| view.transfer(values, arena)).transpose();
        Ok(Self { now: carry(&self.now)?, left: carry(&self.left)? })
    }
}

fn chosen(layout: &mut PageLayout, index: usize) -> Result<bool> {
    let mut element = layout.element(index).ok_or(Error::InvalidReference)?;
    let tree = &mut layout.layout.tree;
    while let Some(parent) = tree.host(element) {
        if tree.n(parent).kind == Kind::Fits {
            let alternatives = tree.laid(parent);
            let choice = tree.n(parent).choice as usize;
            if choice >= alternatives.len() {
                return Ok(false);
            }
            let selected = tree.id(alternatives, choice);
            if selected != element {
                if !tree.n(element).kind.transparent() {
                    return Ok(false);
                }
                let children = tree.laid(element);
                if !(0..children.len()).any(|i| tree.id(children, i) == selected) {
                    return Ok(false);
                }
            }
        }
        element = parent;
    }
    Ok(true)
}

impl Session<'_> {
    pub(crate) fn hold_focused(&mut self, instance: Option<u32>) {
        if let Some(at) = instance {
            self.frame.focused = self.instances().get(at as usize).and_then(|item| {
                if !matches!(Kind::from_code(item.kind), Some(Kind::TextField | Kind::SearchField | Kind::TokenField)) {
                    return None;
                }
                let props = item.properties.slice(self.properties())?;
                let action = props.iter().find(|p| p.key == 204)?.action?;
                let mut locals = item.locals.slice(&self.frame.locals)?.to_vec();
                locals.extend([Value::Bool(false), Value::Bool(false), Value::Bool(true)]);
                Some(View { id: item.identity, leave: Some(action), magnify: None, rotate: None, locals, place: None })
            });
        }
    }

    pub(crate) fn discard_focused(&mut self) {
        self.frame.focused = None;
    }

    pub(crate) fn hold_hovered(&mut self, instance: Option<u32>, last: Point) {
        self.frame.hovered.now = instance.and_then(|at| {
            let item = self.instances().get(at as usize)?;
            let props = item.properties.slice(self.properties())?;
            let leave = props.iter().find(|p| p.key == 160)?.action;
            let mut locals = item.locals.slice(&self.frame.locals)?.to_vec();
            locals.push(Value::Bool(false));
            if props.iter().any(|p| p.key == 289 && p.value == Value::Bool(true)) {
                locals.extend([Value::Double(last.x), Value::Double(last.y)]);
            }
            Some(View { id: item.identity, leave, magnify: None, rotate: None, locals, place: None })
        });
    }

    pub(crate) fn lose_hovered(&mut self) {
        self.frame.hovered.left = self.frame.hovered.now.take();
    }

    fn lazy_view(&self, at: u32, key: u16) -> Option<View> {
        let item = self.instances().get(at as usize)?;
        if !self.is_in_lazy_row(item) {
            return None;
        }
        let props = item.properties.slice(self.properties())?;
        let leave = props.iter().rev().find(|p| p.key == key)?.action?;
        let magnify = props.iter().rev().find(|p| p.key == 232).and_then(|p| p.action);
        let rotate = props.iter().rev().find(|p| p.key == 233).and_then(|p| p.action);
        Some(View {
            id: item.identity,
            leave: Some(leave),
            magnify,
            rotate,
            locals: item.locals.slice(&self.frame.locals)?.to_vec(),
            place: None,
        })
    }

    pub(crate) fn hold_dragged(&mut self, instance: Option<u32>, origin: Option<InstanceId>) {
        let Some(at) = instance else {
            self.frame.dragged = Hovered::default();
            return;
        };
        if let Some(origin) = origin
            && self.instances().get(at as usize).is_some_and(|item| item.identity != origin)
            && self.frame.dragged.now.as_ref().is_some_and(|view| view.id == origin)
        {
            self.frame.dragged.left = None;
            return;
        }
        self.frame.dragged = Hovered {
            now: self.lazy_view(at, 74),
            left: None,
        };
    }

    pub(crate) fn reattach_dragged(&mut self) {
        if let Some(view) = self.frame.dragged.left.take() {
            self.frame.dragged.now = Some(view);
        }
    }

    fn is_in_lazy_row<'s>(&'s self, mut item: &'s Instance) -> bool {
        while let Some(parent) = item.parent.and_then(|at| self.instances().get(at as usize)) {
            if self.frame.lists.contains_key(&parent.identity) {
                return item.row_key.is_some_and(|key| key != Value::Null);
            }
            item = parent;
        }
        false
    }

    fn place_in_lazy_row(&self, at: usize) -> Option<Place> {
        let mut path = WordHasher::default();
        let mut place = None;
        let mut item = self.instances().get(at)?;
        while let Some(parent) = item.parent.and_then(|at| self.instances().get(at as usize)) {
            item.node.hash(&mut path);
            crate::identity::encoded(self.values(), item.row_key.as_slice()).ok()?.hash(&mut path);
            if self.frame.lists.contains_key(&parent.identity) {
                item.row_key.filter(|&key| key != Value::Null)?;
                let mut path = path;
                parent.identity.hash(&mut path);
                let row = place.map_or(item.identity, |inner: Place| inner.row);
                place = Some(Place { path: path.finish(), row });
            }
            item = parent;
        }
        place
    }

    pub(crate) fn lose_dragged(&mut self) -> bool {
        self.frame.dragged.left = self.frame.dragged.now.take();
        self.frame.dragged.left.is_some()
    }

    pub(crate) fn hold_pressed(&mut self, instance: Option<u32>, origin: Option<InstanceId>) {
        let Some(at) = instance else {
            self.frame.pressed = Hovered::default();
            return;
        };
        if let Some(origin) = origin
            && self.instances().get(at as usize).is_some_and(|item| item.identity != origin)
            && self.frame.pressed.now.as_ref().is_some_and(|view| view.id == origin)
        {
            self.frame.pressed.left = None;
            return;
        }
        self.frame.pressed = Hovered {
            now: self.lazy_view(at, 234),
            left: None,
        };
    }

    pub(crate) fn reattach_pressed(&mut self) {
        if let Some(view) = self.frame.pressed.left.take() {
            self.frame.pressed.now = Some(view);
        }
    }

    pub(crate) fn lose_pressed(&mut self) -> bool {
        self.frame.pressed.left = self.frame.pressed.now.take();
        self.frame.pressed.left.is_some()
    }

    pub(crate) fn retain_pinched(&mut self, keep: impl Fn(Pinch) -> bool) {
        for kind in [Pinch::Magnify, Pinch::Rotate] {
            let slot = &mut self.frame.pinched[kind as usize];
            if slot.is_some() && !keep(kind) {
                *slot = None;
            }
        }
    }

    pub(crate) fn lazy_anchor(&self, instance: u32) -> Option<LazyAnchor> {
        let instances = self.instances();
        let target = instances.get(instance as usize)?;
        let node = target.node;
        let origin = target.identity;
        let mut path = Vec::new();
        let mut current = instance;
        while let Some(parent) = instances.get(current as usize)?.parent {
            let parent_item = instances.get(parent as usize)?;
            if self.frame.lists.contains_key(&parent_item.identity) {
                let key = instances[current as usize].row_key.filter(|&k| k != Value::Null)?;
                let encoded = crate::identity::encoded(self.values(), &[key]).ok()?;
                path.reverse();
                return Some(LazyAnchor {
                    list: parent_item.identity,
                    key: encoded,
                    path,
                    node,
                    origin,
                });
            }
            let mut child_index = 0u32;
            for sibling in &instances[parent as usize + 1..current as usize] {
                if sibling.parent == Some(parent) {
                    child_index += 1;
                }
            }
            path.push(child_index);
            current = parent;
        }
        None
    }

    fn row_key_above(&self, mut current: u32) -> Option<Vec<u8>> {
        let instances = self.instances();
        while let Some(parent) = instances.get(current as usize)?.parent {
            let parent_item = instances.get(parent as usize)?;
            if self.frame.lists.contains_key(&parent_item.identity) {
                let key = instances[current as usize].row_key.filter(|&k| k != Value::Null)?;
                return crate::identity::encoded(self.values(), &[key]).ok();
            }
            current = parent;
        }
        None
    }

    pub(crate) fn resolve_lazy_anchor(&self, current: Option<u32>, anchor: &LazyAnchor) -> Option<u32> {
        let instances = self.instances();
        if let Some(at) = current
            && self.row_key_above(at).as_deref() == Some(anchor.key.as_slice())
        {
            return Some(at);
        }
        let list = self.frame.lists.get(&anchor.list)?;
        let list_index = list.instance;
        if instances.get(list_index as usize)?.identity != anchor.list {
            return None;
        }
        let mut row = None;
        for (offset, item) in instances[list_index as usize + 1..].iter().enumerate() {
            if item.parent.is_none_or(|p| p < list_index) {
                break;
            }
            if item.parent == Some(list_index)
                && let Some(key) = item.row_key
                && key != Value::Null
                && crate::identity::encoded(self.values(), &[key]).ok().as_deref() == Some(anchor.key.as_slice())
            {
                row = Some(list_index + 1 + offset as u32);
                break;
            }
        }
        let mut candidate = row?;
        for &child_index in &anchor.path {
            let mut seen = 0u32;
            let mut next = None;
            for (offset, item) in instances[candidate as usize + 1..].iter().enumerate() {
                if item.parent.is_none_or(|p| p < candidate) {
                    break;
                }
                if item.parent == Some(candidate) {
                    if seen == child_index {
                        next = Some(candidate + 1 + offset as u32);
                        break;
                    }
                    seen += 1;
                }
            }
            candidate = next?;
        }
        (instances.get(candidate as usize)?.node == anchor.node).then_some(candidate)
    }

    pub(crate) fn take_scrolls(&mut self) -> Result<Vec<crate::layout::request::ScrollRequest>> {
        if self.frame.effects.is_empty() {
            return Ok(Vec::new());
        }
        let mut retained = 0;
        let mut budget = Budget::for_trust(self.trust);
        let mut requests = Vec::new();
        for index in 0..self.frame.effects.len() {
            if let Effect::Action { function, args, .. } = &self.frame.effects[index] {
                let id = self
                    .document
                    .functions
                    .get(*function as usize)
                    .ok_or(Error::InvalidReference)?;
                let name = self
                    .document
                    .constants
                    .string(*id)
                    .ok_or(Error::InvalidReference)?;
                if crate::host::scroll_arity(name).is_some() {
                    if let Some(request) =
                        crate::layout::request::ScrollRequest::read(self.values(), name, args)?
                    {
                        budget.charge(1 + self.frame.instances.len() + request.id.len())?;
                        requests.push(request);
                    }
                    continue;
                }
            }
            if index != retained {
                self.frame.effects.swap(index, retained);
            }
            retained += 1;
        }
        self.frame.effects.truncate(retained);
        Ok(requests)
    }

    pub(crate) fn dispatch_scrolls(&mut self, layout: &mut PageLayout) -> Result<()> {
        for request in self.take_scrolls()? {
            layout.scroll_to(request);
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        layout: &mut PageLayout,
        host: &mut impl TextHost,
        viewport: Size,
    ) -> Result<()> {
        for note in layout.sprite_notes.drain(..) {
            if self.instances().get(note.instance as usize).map(|i| i.identity) != Some(note.id) {
                continue;
            }
            let label = if note.event.is_some() { "spriteEvent" } else { "spriteEnd" };
            if self.has_handler(label) {
                let args = [Input::Text(note.event.as_deref().unwrap_or("")), Input::Text(&note.name), Input::Text(&note.clip)];
                self.step(&[Event::Handler(label, &args[usize::from(note.event.is_none())..])])?;
            }
        }
        self.report_tabs(layout)?;
        self.project(|session| session.publish_view_size(viewport))?;
        self.arrange(layout, host, viewport)
    }

    pub fn arrange(
        &mut self,
        layout: &mut PageLayout,
        host: &mut impl TextHost,
        proposal: Size,
    ) -> Result<()> {
        self.project(|session| {
            layout.show(session, host, proposal)?;
            if session.has_appearance {
                for _ in 0..4 {
                    if !session.appearance_handlers(layout, |s, i, frame| host.opening_scene(s, i, frame))? {
                        break;
                    }
                    layout.show(session, host, proposal)?;
                }
            }
            layout.note_tabs(session)
        })
    }

    pub(crate) fn report_tabs(&mut self, layout: &mut PageLayout) -> Result<()> {
        for report in layout.tabs.take_reports() {
            let index = |value| Input::Int(value as i64);
            let (name, args) = match report {
                Report::Preview(tab, animated) => ("tabPreview", [index(tab), Input::Bool(animated)]),
                Report::Select(tab, dragged) => ("tabSelect", [index(tab as isize), Input::Bool(dragged)]),
                Report::Repeat(tab) => ("tabRepeat", [index(tab as isize), Input::Null]),
                Report::Reorder(from, to) => ("tabReorder", [index(from as isize), index(to as isize)]),
            };
            let count = args.len() - usize::from(matches!(report, Report::Repeat(_)));
            if self.has_handler(name) {
                self.step(&[Event::Handler(name, &args[..count])])?;
            }
        }
        Ok(())
    }

    pub fn run_appearance_handlers(&mut self, layout: &mut PageLayout) -> Result<bool> {
        self.appearance_handlers(layout, |_, _, _| None)
    }

    fn appearance_handlers(&mut self, layout: &mut PageLayout, mut open: impl FnMut(&Self, usize, crate::model::Frame) -> Option<std::sync::Arc<dyn crate::host::SceneHost>>) -> Result<bool> {
        if !self.has_appearance || self.has_pending_changes() || self.document.program.operations.is_empty() {
            return Ok(false);
        }
        let check = (
            self.revision,
            layout.serial(),
            layout.layout.arrange_count,
            layout.layout.move_count,
        );
        if self.appeared == Some(check) {
            return Ok(false);
        }
        let mut known = Map::with_capacity_and_hasher(self.frame.views.len(), Default::default());
        known.extend(self.frame.views.iter().map(|v| (v.id, v.place)));
        let mut remaining = crate::values::STATE_BYTES;
        let mut active = Set::with_capacity_and_hasher(self.frame.views.len(), Default::default());
        let mut views = Vec::new();
        let mut entering = Vec::new();
        let facts = self.document.facts();
        for (i, item) in self.instances().iter().enumerate() {
            let props = item
                .properties
                .slice(self.properties())
                .ok_or(Error::InvalidReference)?;
            if !facts.may_appear(item.node) {
                continue;
            }
            let mut enter = false;
            let mut leave = None;
            for p in props {
                match p.key {
                    267 => enter = p.action.is_some(),
                    268 => leave = p.action,
                    _ => (),
                }
            }
            if !enter && leave.is_none() || !chosen(layout, i)? {
                continue;
            }
            active.insert(item.identity);
            let prior = known.get(&item.identity);
            let place = prior.map_or_else(|| self.place_in_lazy_row(i), |&place| place);
            if enter && prior.is_none() {
                if item.kind == Kind::Scene3D as u8 && !self.has_scene()
                    && let Some(element) = layout.element(i)
                    && let Some(world) = open(self, i, layout.layout.tree.n(element).frame)
                {
                    self.hosts.bind_scene(crate::host::SceneLink::Opening(item.identity.0, world))?;
                }
                entering.push((i as u32, place));
            }
            let mut locals = Vec::new();
            if leave.is_some() {
                let scope = item
                    .locals
                    .slice(&self.frame.locals)
                    .ok_or(Error::InvalidReference)?;
                for &value in scope {
                    self.values().charge_state(value, &mut remaining, 1)?;
                }
                locals.extend_from_slice(scope);
            }
            views.push(View {
                id: item.identity,
                leave,
                magnify: None,
                rotate: None,
                locals,
                place,
            });
        }
        let prior = std::mem::replace(&mut self.frame.views, views);
        let mut leaving: Vec<_> = prior
            .iter()
            .filter(|v| v.leave.is_some() && !active.contains(&v.id))
            .collect();
        let changed = entering.iter().filter_map(|&(_, place)| place).chain(leaving.iter().filter_map(|v| v.place));
        let mut holders: Map<u64, [Option<InstanceId>; 2]> = changed.map(|place| (place.path, [None; 2])).collect();
        if !holders.is_empty() {
            for (side, views) in [&prior, &self.frame.views].into_iter().enumerate() {
                for place in views.iter().filter_map(|v| v.place) {
                    if let Some(rows) = holders.get_mut(&place.path) {
                        rows[side].get_or_insert(place.row);
                    }
                }
            }
            let is_told = |place: Option<Place>| {
                place.is_none_or(|place| holders[&place.path].iter().flatten().all(|&row| row == place.row))
            };
            entering.retain(|&(_, place)| is_told(place));
            leaving.retain(|v| is_told(v.place));
        }
        let mut events: Vec<_> = entering.iter().map(|&(instance, _)| Event::Activate { instance, property: 267 }).collect();
        if events.is_empty() {
            if leaving.is_empty() {
                self.appeared = Some(check);
                return Ok(false);
            }
            events.push(Event::Refresh);
        }
        if let Err(error) = self.dispatch(&events, &leaving) {
            self.frame.views = prior;
            return Err(error);
        }
        self.give_actions();
        Ok(true)
    }
}
