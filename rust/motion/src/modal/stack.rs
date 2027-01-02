use super::order::{Member, order};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub window: u64,
    pub owner: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Default)]
pub struct Bindings {
    pub blocks: bool,
    pub preview: bool,
    pub escape: bool,
    pub enter: bool,
    pub any: bool,
    pub pointer: bool,
    pub priority: i64,
    pub closable: bool,
    pub accepts: bool,
    pub cancels: bool,
    pub loading: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    Opening,
    Presented,
    Closing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Button(u64),
    Region,
}

#[derive(Clone, Copy, Default)]
pub struct Presentation {
    pub animated: bool,
    pub full: bool,
    pub below: bool,
    pub button: bool,
    pub region: bool,
    pub dynamic: bool,
    pub placed: bool,
    pub standalone: &'static str,
    pub ask_button: bool,
    pub ask_region: bool,
    pub snapshot: bool,
    pub layer: Option<f64>,
    pub landing: bool,
    pub region_lands: bool,
}

#[derive(Clone, Copy)]
pub struct Sheet {
    pub id: Target,
    pub parent: u64,
    also: [Option<u64>; 2],
    pub overlay: bool,
    pub presentation: Presentation,
    pub bindings: Bindings,
    member: Member,
    pub phase: Phase,
    pending: Option<Source>,
    source: Option<Source>,
    hidden: bool,
    previous: Option<Focus>,
    took_keyboard: bool,
    returning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Root { id: Target, overlay: bool, covers: bool },
    Content(Target),
    Floating(u64),
}

#[derive(Clone, Copy)]
struct Focus {
    target: Target,
    inside: Option<Target>,
}

#[derive(Default)]
struct Window {
    layers: std::collections::BTreeMap<u64, Vec<Layer>>,
    focus: Option<Focus>,
    blur: Option<Target>,
}

#[derive(Default)]
pub struct Stack {
    entries: Vec<Sheet>,
    windows: std::collections::BTreeMap<u64, Window>,
}

#[derive(Default)]
pub struct Change {
    pub insert_before: Option<u64>,
    pub dimmed: Option<Target>,
    pub take_focus: Option<bool>,
    pub restore: Option<Target>,
    pub guard_return: bool,
    pub hide: Option<u64>,
    pub released: Option<u64>,
    pub region_hold: Option<bool>,
}

impl Stack {
    fn window(&mut self, window: u64) -> &mut Window {
        self.windows.entry(window).or_default()
    }

    fn prune(&mut self, window: u64) {
        if let Some(w) = self.windows.get_mut(&window) {
            w.layers.retain(|_, group| !group.is_empty());
            if w.layers.is_empty() && w.focus.is_none() && w.blur.is_none() {
                self.windows.remove(&window);
            }
        }
    }

    pub fn clear_focus(&mut self, window: u64) {
        self.window(window).focus = None;
        self.prune(window);
    }

    pub fn focused(&self, window: u64) -> Option<Target> {
        Some(self.windows.get(&window)?.focus?.target)
    }

    pub fn focus(&mut self, target: Target, inside: Option<Target>) {
        self.window(target.window).focus = Some(Focus { target, inside });
    }

    pub fn blur(&self, window: u64) -> Option<Target> {
        self.windows.get(&window)?.blur
    }

    pub fn layers(&self, window: u64, parent: u64) -> &[Layer] {
        self.windows.get(&window).and_then(|w| w.layers.get(&parent)).map_or(&[], Vec::as_slice)
    }

    pub fn sync_floating(&mut self, window: u64, parent: u64, views: &[u64]) {
        let layers = self.window(window).layers.entry(parent).or_default();
        layers.retain(|l| !matches!(l, Layer::Floating(id) if !views.contains(id)));
        for &view in views {
            if !layers.contains(&Layer::Floating(view)) {
                layers.push(Layer::Floating(view));
            }
        }
        self.prune(window);
    }

    pub fn floating(&mut self, window: u64, parent: u64, view: u64, shown: bool) {
        let layers = self.window(window).layers.entry(parent).or_default();
        layers.retain(|l| *l != Layer::Floating(view));
        if shown {
            layers.push(Layer::Floating(view));
        } else {
            self.prune(window);
        }
    }

    pub fn cover(&self, window: u64, parent: u64) -> Option<Target> {
        self.layers(window, parent).iter().rev().find_map(|layer| match layer {
            Layer::Root { id, covers: true, .. } => Some(*id),
            _ => None,
        })
    }

    pub fn covers(&self, window: u64) -> impl Iterator<Item = Target> {
        self.windows.get(&window).into_iter().flat_map(move |w| {
            w.layers.keys().filter_map(move |&parent| self.cover(window, parent))
        })
    }

    fn set_cover(&mut self, id: Target, parent: u64, value: bool) {
        if let Some(layers) = self.window(id.window).layers.get_mut(&parent) {
            for layer in layers {
                if let Layer::Root { id: root, covers, .. } = layer
                    && *root == id
                {
                    *covers = value;
                    break;
                }
            }
        }
    }

    pub fn sheet(&self, id: Target) -> Option<&Sheet> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn sheet_mut(&mut self, id: Target) -> Option<&mut Sheet> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn active(&self, window: u64) -> impl DoubleEndedIterator<Item = &Sheet> {
        self.entries.iter().filter(move |s| s.id.window == window && s.phase != Phase::Closing)
    }

    pub fn open(
        &mut self,
        id: Target,
        parent: u64,
        also: [Option<u64>; 2],
        overlay: bool,
        bindings: Bindings,
        member: Member,
    ) {
        if self.sheet(id).is_none() {
            self.entries.push(Sheet {
                id,
                parent,
                also,
                overlay,
                bindings,
                member,
                phase: Phase::Waiting,
                presentation: Presentation::default(),
                previous: None,
                took_keyboard: false,
                returning: false,
                pending: None,
                source: None,
                hidden: false,
            });
        }
    }

    fn shown(&self, window: u64) -> impl DoubleEndedIterator<Item = &Sheet> {
        self.entries.iter().filter(move |s| {
            s.phase != Phase::Closing && (s.id.window == window || s.also.contains(&Some(window)))
        })
    }

    pub fn navigation(&self, window: u64) -> (bool, Option<Target>) {
        (self.shown(window).next().is_some(), self.active(window).next_back().map(|s| s.id))
    }

    pub fn top_over(&self, window: u64, placed: bool, redirected: impl Fn(Target) -> bool) -> Option<Target> {
        self.entries.iter().rfind(|s| {
            s.phase != Phase::Closing && s.bindings.blocks && (!placed || s.member.attached)
                && (s.id.window == window || s.also.contains(&Some(window)) || redirected(s.id))
        }).map(|s| s.id)
    }

    pub fn top(&self, window: u64) -> Option<Target> {
        self.top_over(window, false, |_| false)
    }

    pub fn placed_top(&self, window: u64) -> Option<Target> {
        self.top_over(window, true, |_| false)
    }

    fn hand_over(&mut self, id: Target, closing: bool) -> (Option<Target>, Change) {
        let mut changing = -1;
        let mut members: Vec<_> = self
            .shown(id.window)
            .enumerate()
            .map(|(i, s)| {
                if s.id == id {
                    changing = i as isize;
                }
                Member {
                    here: s.id.window == id.window,
                    shown: true,
                    closing: false,
                    blocks: s.bindings.blocks,
                    ..s.member
                }
            })
            .collect();
        let result = order(&mut members, changing, closing);
        let target = |index: isize| self.shown(id.window).nth(usize::try_from(index).ok()?).map(|s| s.id);
        let (top, blur, dimmed) = (target(result.top), target(result.blur), target(result.dimmed));
        self.window(id.window).blur = blur;
        (top, Change { dimmed, ..Change::default() })
    }

    pub fn update_chrome(
        &mut self,
        id: Target,
        full: bool,
        blur: bool,
        alpha: f64,
        covers: bool,
        hidden: bool,
        appeared: bool,
    ) -> bool {
        let Some(sheet) = self.sheet(id) else { return false };
        let presented = appeared || sheet.phase == Phase::Presented;
        let member = sheet.member;
        let style_changed = (member.full, member.blur, member.alpha) != (full, blur, alpha);
        let placement_changed = presented && (sheet.phase != Phase::Presented
            || sheet.hidden != hidden
            || self.layers(id.window, sheet.parent).iter().any(|layer| {
                matches!(layer, Layer::Root { id: root, covers: was, .. } if *root == id && *was != (covers && !hidden))
            }));
        if style_changed {
            self.chrome(id, full, blur, alpha);
        }
        if placement_changed {
            self.appeared(id, covers, hidden);
        }
        style_changed || placement_changed
    }

    pub fn chrome(&mut self, id: Target, full: bool, blur: bool, alpha: f64) {
        if let Some(s) = self.entries.iter_mut().find(|s| s.id == id) {
            s.member = Member { full, blur, alpha, ..s.member };
            if s.member.attached && s.phase != Phase::Closing {
                self.hand_over(id, false);
            }
        }
    }

    pub fn ready(
        &mut self,
        id: Target,
        standalone: &str,
        source: Option<Source>,
        focus: Option<bool>,
    ) -> Change {
        let Some(index) = self.entries.iter().position(|s| s.id == id && s.phase == Phase::Waiting) else {
            return Change::default();
        };
        let sheet = self.entries[index];
        let window = self.window(id.window);
        let previous = window.focus;
        let take_focus = focus.filter(|_| !sheet.bindings.preview);
        if let Some(takes) = take_focus {
            window.focus = takes.then_some(Focus { target: id, inside: Some(id) });
            self.entries[index].previous = previous;
            self.entries[index].took_keyboard = true;
        }
        let layers = self.window(id.window).layers.entry(sheet.parent).or_default();
        let before = (!sheet.overlay)
            .then(|| {
                layers
                    .iter()
                    .position(|layer| matches!(layer, Layer::Root { overlay: true, .. }))
                    .or_else(|| layers.iter().position(|layer| matches!(layer, Layer::Floating(_))))
            })
            .flatten();
        let insert_before = before.map(|index| match layers[index] {
            Layer::Root { id, .. } => id.owner,
            Layer::Floating(id) => id,
            Layer::Content(_) => unreachable!(),
        });
        if standalone == "below" {
            layers.push(Layer::Content(id));
        }
        layers.insert(
            before.unwrap_or(layers.len()),
            Layer::Root { id, overlay: sheet.overlay, covers: false },
        );
        if standalone == "above" {
            layers.push(Layer::Content(id));
        }
        let sheet = &mut self.entries[index];
        sheet.phase = Phase::Opening;
        sheet.member.attached = true;
        sheet.pending = source;
        Change { insert_before, take_focus, ..self.hand_over(id, false).1 }
    }

    pub fn started(&mut self, id: Target, success: bool, callback: bool, live: bool) -> Change {
        let mut change = Change::default();
        if let Some(index) = self.entries.iter().position(|s| s.id == id && s.phase == Phase::Opening) {
            let source = self.entries[index].pending.take();
            if success && let Some(source) = source {
                match source {
                    Source::Button(button) => change.hide = (self.held(button) == 0).then_some(button),
                    Source::Region if callback => {
                        self.entries[index].presentation.region_lands = live;
                        change.region_hold = Some(true);
                    }
                    Source::Region => return change,
                }
                self.entries[index].source = Some(source);
            }
        }
        change
    }

    pub fn appeared(&mut self, id: Target, covers: bool, hidden: bool) {
        if let Some(s) = self
            .entries
            .iter_mut()
            .find(|s| s.id == id && matches!(s.phase, Phase::Opening | Phase::Presented))
        {
            s.phase = Phase::Presented;
            s.hidden = hidden;
            let parent = s.parent;
            self.set_cover(id, parent, covers && !hidden);
        }
    }

    pub fn policy(&mut self, id: Target, closable: bool, accepts: bool, cancels: bool, loading: bool) {
        if let Some(s) = self.entries.iter_mut().find(|s| s.id == id) {
            s.bindings = Bindings { closable, accepts, cancels, loading, ..s.bindings };
        }
    }

    pub fn held(&self, source: u64) -> usize {
        self.entries.iter().filter(|s| s.source == Some(Source::Button(source))).count()
    }

    fn release(&mut self, index: usize, change: &mut Change) {
        match self.entries[index].source.take() {
            Some(Source::Button(button)) => change.released = (self.held(button) == 0).then_some(button),
            Some(Source::Region) => change.region_hold = Some(false),
            None => (),
        }
    }

    pub fn cancel_landing(&mut self, id: Target) -> Change {
        let mut change = Change::default();
        if let Some(index) = self.entries.iter().position(|s| s.id == id && s.phase == Phase::Closing) {
            self.release(index, &mut change);
        }
        change
    }

    pub fn forget_window(&mut self, window: u64) {
        self.windows.remove(&window);
        self.entries.retain_mut(|sheet| {
            for other in &mut sheet.also {
                if *other == Some(window) {
                    *other = None;
                }
            }
            sheet.id.window != window
        });
    }

    pub fn forget(&mut self, target: Target) {
        let lost = |f: Focus| f.target == target || f.inside == Some(target);
        for s in &mut self.entries {
            if s.previous.is_some_and(lost) {
                s.previous = None;
            }
        }
        if let Some(window) = self.windows.get_mut(&target.window) {
            if window.focus.is_some_and(lost) {
                window.focus = None;
            }
        }
        self.prune(target.window);
    }

    fn restore(&mut self, index: usize, key: bool, top: Option<Target>) -> Option<Target> {
        let sheet = &mut self.entries[index];
        let id = sheet.id;
        let previous = sheet.previous.take()?;
        let target = previous.target;
        let current = self.window(id.window).focus;
        if !key
            || target.window != id.window
            || current.is_some_and(|f| f.inside != Some(id))
            || top.is_some_and(|top| Some(top) != previous.inside)
        {
            return None;
        }
        self.window(id.window).focus = Some(previous);
        Some(target)
    }

    fn bind_closing(&mut self, index: usize, returning: bool) -> usize {
        self.entries[index..].rotate_left(1);
        let index = self.entries.len() - 1;
        self.entries[index].phase = Phase::Closing;
        self.entries[index].returning = returning;
        index
    }

    pub fn close(&mut self, id: Target, key: bool, landing: bool) -> Change {
        let Some(index) = self.entries.iter().position(|s| s.id == id && s.phase != Phase::Closing) else {
            return Change::default();
        };
        let (top, mut change) = self.hand_over(id, true);
        let owns_keyboard = top == Some(id) && self.window(id.window).focus.is_none_or(|f| f.inside == Some(id));
        if !owns_keyboard {
            self.entries[index].previous = None;
        }
        let index = self.bind_closing(index, false);
        self.set_cover(id, self.entries[index].parent, false);
        if !landing {
            self.release(index, &mut change);
        }
        if let Some(top) = self.top(id.window) {
            change.restore = self.restore(index, key, Some(top));
        } else {
            change.guard_return = owns_keyboard && self.entries[index].took_keyboard;
        }
        change
    }

    pub fn gone(&mut self, id: Target, key: bool) -> Change {
        let Some(index) = self.entries.iter().position(|s| s.id == id) else {
            return Change::default();
        };
        let mut change = if self.entries[index].phase == Phase::Closing {
            Change { restore: self.restore(index, key, self.top(id.window)), ..Change::default() }
        } else {
            self.hand_over(id, true).1
        };
        self.release(index, &mut change);
        let parent = self.entries.remove(index).parent;
        if let Some(group) = self.window(id.window).layers.get_mut(&parent) {
            group.retain(|layer| !matches!(layer, Layer::Root { id: t, .. } | Layer::Content(t) if *t == id));
        }
        self.forget(id);
        change
    }

    pub fn hand_back(&mut self, id: Target, key: bool) -> Option<Target> {
        let index = self.entries.iter().position(|s| s.id == id && s.phase == Phase::Closing)?;
        let index = self.bind_closing(index, true);
        self.restore(index, key, self.top(id.window))
    }

    pub fn listeners(&self, window: u64, event: &str) -> (Option<&Sheet>, Option<Target>) {
        self.handlers(window, event, false)
    }

    pub fn recipient(&self, window: u64, event: &str, composing: bool) -> (Option<&Sheet>, Option<Target>) {
        if composing && event != "pointer" {
            return (None, None);
        }
        self.handlers(window, event, true)
    }

    fn handlers(&self, window: u64, event: &str, bound: bool) -> (Option<&Sheet>, Option<Target>) {
        let mut active = None;
        let mut guard = None;
        for (index, s) in self.entries.iter().enumerate().filter(|(_, s)| s.id.window == window) {
            let slot = if s.phase != Phase::Closing && (event == "escape" || !s.bindings.preview) {
                &mut active
            } else if event == "enter" && s.returning {
                &mut guard
            } else {
                continue;
            };
            let rank = (s.bindings.priority, index);
            if slot.is_none_or(|(best, _)| rank > best) {
                *slot = Some((rank, s));
            }
        }
        let active = active.filter(|(_, s)| !bound || match event {
            "escape" => s.bindings.escape,
            "enter" => s.bindings.enter,
            "any" => s.bindings.any,
            "pointer" => s.bindings.pointer,
            _ => false,
        });
        if let Some((rank, s)) = guard
            && active.is_none_or(|(best, _)| rank > best)
        {
            return (Some(s), None);
        }
        (active.map(|(_, s)| s), guard.map(|(_, s)| s.id))
    }

    pub fn closing_press(&self, window: u64) -> impl Iterator<Item = Target> {
        self.entries
            .iter()
            .rev()
            .filter(move |s| s.id.window == window && s.phase == Phase::Closing && !s.bindings.preview)
            .map(|s| s.id)
    }

    pub fn accessible(&self, window: u64) -> Option<Vec<Layer>> {
        let layers = self.layers(window, 0);
        let sheet = self
            .active(window)
            .rfind(|s| s.parent == 0 && s.bindings.blocks && !s.hidden && s.member.attached)?;
        let at =
            layers.iter().position(|layer| matches!(layer, Layer::Root { id, .. } if *id == sheet.id))?;
        let mut visible = layers[at..].to_vec();
        let content = Layer::Content(sheet.id);
        if layers[..at].contains(&content) {
            visible.insert(0, content);
        }
        Some(visible)
    }
}

#[test]
fn forgetting_a_modal_window_leaves_no_focus_layers_or_redirects() {
    let mut stack = Stack::default();
    let main = Target { window: 1, owner: 1, generation: 1 };
    let child = Target { window: 2, owner: 2, generation: 1 };
    stack.open(main, 0, [Some(2), Some(3)], true, Bindings::default(), Member::default());
    stack.open(child, 0, [None; 2], false, Bindings::default(), Member::default());
    stack.focus(child, None);
    stack.floating(2, 0, 7, true);
    stack.forget_window(2);
    assert!(!stack.windows.contains_key(&2));
    assert!(stack.sheet(child).is_none());
    assert!(!stack.navigation(2).0);
    assert!(stack.navigation(3).0);
    assert_eq!(stack.navigation(1).1, Some(main));
}

#[test]
fn closed_child_windows_leave_no_empty_records() {
    let mut stack = Stack::default();
    for window in 1..=64 {
        let id = Target { window, owner: 1, generation: 1 };
        let field = Target { owner: 2, ..id };
        if window % 2 == 0 {
            stack.focus(field, None);
        }
        stack.open(id, 42, [None; 2], false, Bindings::default(), Member { blur: true, ..Member::default() });
        stack.ready(id, "none", None, None);
        stack.close(id, true, false);
        stack.gone(id, true);
        if window % 2 == 0 {
            assert_eq!(stack.focused(window), Some(field));
            stack.forget(field);
        }
        assert!(stack.windows.is_empty());
        stack.floating(window, 42, 3, true);
        stack.floating(window, 42, 3, false);
    }
    assert!(stack.windows.is_empty());
}
