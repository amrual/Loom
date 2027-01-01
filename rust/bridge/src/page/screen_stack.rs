use super::{Event, HashMap, Input, LivePage, Output, SlotId, Surface, integer, number, perform_frame};
use crate::navigation as nav;
use loom_motion::Phase;
use loom_motion::pages::{
    Direction, HeaderRows, NavigationMetrics, PageMetrics, Scroll, StageGeometry, SwipeBackPlan, SwipePhase,
    SwipeTracker,
};
use loom_motion::stack::{Change, Command, Plan, Push, ScreenStack, Style};
use std::collections::VecDeque;

const STANDARD_HEADER: (f64, &str) = (0.2, "easeOut");

mod events;
#[cfg(test)]
mod navigation_replay;

#[derive(Default)]
struct Screen {
    generation: u64,
    metrics: PageMetrics,
    disabled: bool,
    distance_only: bool,
    remove_on_exit: bool,
    immediate: bool,
    replace_in_split: bool,
    field: Option<u64>,
    layout: nav::Layout,
    bar: Option<f64>,
    real_bar: bool,
    reserved: Option<f64>,
    hosted: Option<f64>,
}

impl Screen {
    fn page(generation: Input<'_>, args: &[Input<'_>]) -> Option<(Self, Push)> {
        let mut screen = Self { generation: integer(generation)?, ..Default::default() };
        let (policy, remove_on_exit) = screen.options(args, true, false)?;
        screen.remove_on_exit = remove_on_exit;
        Some((screen, policy))
    }

    fn options(&mut self, args: &[Input<'_>], main: bool, always: bool) -> Option<(Push, bool)> {
        use Input::{Bool, Record, Text};
        let mut push = Push { animated: true, main, always, ..Default::default() };
        let mut remove_on_exit = false;
        let fields = match args {
            [] => return Some((push, false)),
            [Record(fields)] => fields,
            _ => return None,
        };
        for &(name, value) in *fields {
            match (name, value) {
                ("fullSlide", Bool(b)) => self.metrics.full_slide = b,
                ("disabled", Bool(b)) => self.disabled = b,
                ("distanceOnly", Bool(b)) => self.distance_only = b,
                ("keepLeft", n) => self.metrics.keep_left = nonnegative(n)?,
                ("left", n) => self.metrics.inset_left = nonnegative(n)?,
                ("opaque", Bool(b)) => self.metrics.opaque = b,
                ("right", n) => self.layout.right = nonnegative(n)?,
                ("top", n) => self.layout.top = nonnegative(n)?,
                ("bottom", n) => self.layout.bottom = nonnegative(n)?,
                ("keepTop", n) => self.layout.reserve = nonnegative(n)?,
                ("barHeight", n) => self.bar = Some(nonnegative(n)?),
                ("barIsReal", Bool(b)) => self.real_bar = b,
                ("extendsBehindHeaders", Bool(b)) => self.layout.behind = b,
                ("absorbsHeaderOverflow", Bool(b)) => self.layout.absorbs = b,
                ("reserved", n) => self.reserved = Some(nonnegative(n)?),
                ("hosted", n) => self.hosted = Some(nonnegative(n)?),
                ("animated", Bool(b)) => push.animated = b,
                ("clearStack", Bool(b)) => push.clears = b,
                ("removeOnExit", Bool(b)) => remove_on_exit = b,
                ("primary", Bool(b)) => push.primary = b,
                ("main", Bool(b)) => push.main = b,
                ("showsDefault", Bool(b)) => push.shows_default = b,
                ("replaceInSplit", Bool(b)) => self.replace_in_split = b,
                ("immediate", Bool(b)) => {
                    self.immediate = b;
                    push.immediate = b;
                }
                ("always", Bool(b)) => push.always = b,
                ("style", Text("pop")) => push.requested = Some(Style::Pop),
                ("style", Text("push")) => push.requested = Some(Style::Push),
                ("style", Text("none")) => push.requested = Some(Style::None),
                _ => return None,
            }
        }
        Some((push, remove_on_exit))
    }
}

struct Header {
    slot: u8,
    name: String,
    height: f64,
    real: f64,
    leaving: bool,
    entry: Option<f64>,
}

impl Header {
    fn slot(name: &str) -> Option<u8> {
        match name {
            "call" => Some(0),
            "audio" => Some(1),
            "additional" => Some(2),
            _ => None,
        }
    }
}

type Generation = (u64, u64);

#[derive(Default)]
struct Turns {
    number: i64,
    pending: bool,
    retired: Vec<(u64, Screen)>,
    releases: Option<HashMap<Generation, i64>>,
    replies: VecDeque<(i64, &'static str, Vec<Generation>)>,
}

impl Turns {
    fn begin(&mut self) {
        if self.pending && self.releases.is_some() {
            self.replies.push_back((self.number, "cancelled", Vec::new()));
        }
        self.number += 1;
        self.pending = true;
    }

    fn retain(&mut self, id: u64, generation: u64) {
        self.retired.retain(|(old, s)| (*old, s.generation) != (id, generation));
        if let Some(releases) = &mut self.releases {
            releases.remove(&(id, generation));
        }
    }

    fn finish(&mut self, stack: &ScreenStack) {
        if self.pending
            && !self
                .retired
                .iter()
                .any(|(id, s)| stack.layers().iter().any(|l| (l.screen, l.generation) == (*id, s.generation)))
        {
            if let Some(releases) = &mut self.releases {
                let retired: Vec<_> = self.retired.drain(..).map(|(id, s)| (id, s.generation)).collect();
                releases.extend(retired.iter().map(|&pair| (pair, self.number)));
                self.replies.push_back((self.number, "shown", retired));
            } else {
                self.retired.clear();
            }
            self.pending = false;
        }
    }

    fn reply(&mut self) -> Option<Vec<u8>> {
        use Input::{Int, List, Record, Text};
        let releases = self.releases.get_or_insert_default();
        let Some((turn, status, mut retired)) = self.replies.pop_front() else { return Some(Vec::new()) };
        retired.retain(|pair| releases.get(pair) == Some(&turn) && releases.remove(pair).is_some());
        let pairs: Vec<_> =
            retired.into_iter().map(|(id, generation)| [Int(id as i64), Int(generation as i64)]).collect();
        let retired: Vec<_> = pairs.iter().map(|p| List(p)).collect();
        let mut writer = super::frame::Writer(Vec::new());
        super::library::input(
            &mut writer,
            Record(&[("turn", Int(turn)), ("status", Text(status)), ("retired", List(&retired))]),
        )?;
        Some(writer.0)
    }
}

pub(super) struct Navigation {
    slot: SlotId,
    reservation: SlotId,
    tokens: usize,
    window: u64,
    root: u64,
    default_empty: Generation,
    main: bool,
    always: bool,
    base: f64,
    leading: f64,
    trailing: f64,
    reduced: bool,
    stack: ScreenStack,
    pending: Option<(Change, PageMetrics, PageMetrics)>,
    screens: HashMap<u64, Screen>,
    headers: Vec<Header>,
    installation: i64,
    snap_headers: bool,
    resized: bool,
    header_duration: f64,
    header_curve: String,
    section: Option<(f64, Option<f64>)>,
    curve: String,
    serial: u64,
    decision: Option<u64>,
    detached: Option<u64>,
    turns: Turns,
    events: Option<Box<events::Events>>,
    reserved: Option<(f64, f64)>,
    covered: bool,
    dirty: bool,
}

impl Navigation {
    fn active(&self) -> &Screen {
        &self.screens[&self.stack.order.displayed()]
    }

    fn header(&mut self, slot: u8, value: Option<(u64, f64, f64)>, reduced: bool) {
        let next = value.map(|(id, height, real)| Header {
            slot,
            name: format!("header:{id}"),
            height,
            real,
            leaving: false,
            entry: Some(0.),
        });
        if let Some(old) = self.headers.iter_mut().find(|h| h.slot == slot && !h.leaving) {
            if let Some(header) = &next
                && old.name == header.name
            {
                if (old.height, old.real) == (header.height, header.real) {
                    return;
                }
                self.snap_headers = true;
            }
            old.leaving = true;
            old.entry = None;
        }
        let returns = next.as_ref().is_some_and(|v| self.headers.iter().any(|h| h.name == v.name));
        self.headers
            .retain(|h| !(reduced && h.slot == slot && h.leaving) && next.as_ref().is_none_or(|v| v.name != h.name));
        if let Some(mut header) = next {
            if !reduced && !self.snap_headers && !returns {
                header.entry = None;
            }
            self.headers.push(header);
            self.headers.sort_by_key(|h| h.slot);
        }
        self.dirty = true;
    }

    fn heights(&self) -> (f64, f64) {
        let mut rows = HeaderRows::default();
        let mut height = 0.;
        for h in self.headers.iter().filter(|h| !h.leaving) {
            rows.add(h.height, h.real);
            height += h.height;
        }
        (height, rows.overflow())
    }

    fn screen(&self, id: u64, generation: Option<u64>) -> Option<&Screen> {
        let Some(generation) = generation else { return self.screens.get(&id) };
        self.screens.get(&id).filter(|s| s.generation == generation).or_else(|| {
            self.turns.retired.iter().find(|(old, s)| (*old, s.generation) == (id, generation)).map(|(_, s)| s)
        })
    }

    pub(super) fn turning(&self) -> bool {
        self.stack.moving()
    }

    fn reconcile(&mut self, width: f64) {
        let order = &self.stack.order;
        let previous = if self.stack.gesture.is_some() {
            order.previous()
        } else {
            order.screens().windows(2).rev().find(|pair| pair[1] == order.displayed()).map(|pair| pair[0])
        };
        let previous = previous.and_then(|id| self.screen(id, None).map(|s| (id, s.generation, s.metrics)));
        self.dirty |= self.stack.reconcile(width, previous);
    }

    fn first(&mut self, id: u64, screen: Screen) {
        self.root = id;
        self.stack.restart(id, screen.generation, screen.metrics);
        self.register(id, screen);
    }

    fn register(&mut self, id: u64, screen: Screen) {
        if self.screens.get(&id).is_some_and(|s| s.generation == screen.generation) {
            return;
        }
        self.release_previous();
        self.forget(id);
        self.turns.retain(id, screen.generation);
        self.screens.insert(id, screen);
    }

    fn forget(&mut self, id: u64) {
        if self.events.as_ref().is_some_and(|e| e.holding == Some(id)) {
            return;
        }
        if let Some(screen) = self.screens.remove(&id) {
            self.turns.retired.push((id, screen));
        }
    }

    fn retire_detached(&mut self, next: u64) {
        if let Some(id) = self.detached.take()
            && id != next
            && !self.stack.order.screens().contains(&id)
        {
            self.forget(id);
        }
    }

    fn to_root(&mut self, stage: StageGeometry, animated: bool) {
        if self.stack.order.screens().first() != Some(&self.root) {
            self.stack.order.apply(Command::Insert(self.root, 0));
        }
        self.truncate(stage, 1, animated, true);
    }

    fn truncate(&mut self, stage: StageGeometry, keep: usize, animated: bool, reverse: bool) {
        if !animated && self.events.is_some() {
            self.cancel_swipe(stage);
        }
        let mut removed = self.stack.order.screens()[keep..].to_vec();
        if keep != 0 && self.events.is_some() {
            for i in 0..removed.len() {
                self.removed(removed[if reverse { removed.len() - 1 - i } else { i }], !reverse);
            }
        }
        let outcome = self.stack.order.apply(Command::Keep(keep));
        if keep == 0 {
            self.release_previous();
            if self.events.is_some() {
                self.clear_events();
                let displayed = self.stack.order.displayed();
                for screen in self.screens.values_mut() {
                    screen.field = None;
                }
                if let Some(old) = self.screens.get(&displayed) {
                    self.stack.restart(displayed, old.generation, old.metrics);
                    self.stack.order.apply(Command::Drop(displayed));
                }
                self.detached = (displayed != self.root).then_some(displayed);
                removed.retain(|&id| id != self.root && id != displayed);
            } else {
                self.retire_detached(0);
                self.stack.clear();
            }
            self.pending = None;
        } else if outcome.show != 0 {
            self.show(stage, outcome.show, false, animated);
        }
        for id in removed {
            self.forget(id);
        }
    }

    fn show(&mut self, stage: StageGeometry, screen: u64, push: bool, animated: bool) {
        self.resized = false;
        let interactive = self.stack.gesture.is_some();
        let target = &self.screens[&screen];
        let base = if animated { self.base } else { 0. };
        let change = Change {
            push,
            interactive,
            attached: interactive,
            finger: self.stack.gesture.and_then(|_| {
                let active = self.stack.displayed();
                self.stack.layers().windows(2).find(|pair| std::ptr::eq(&pair[1], active)).map(|pair| pair[0].x)
            }),
            base,
            section: self.section.filter(|_| animated).map(|(duration, _)| duration),
            shift: self.section.and_then(|(_, shift)| shift),
            ..Default::default()
        };
        let previous = *self.stack.displayed();
        let outgoing = previous.metrics;
        let plan = Plan::new(stage, change, target.metrics, outgoing);
        self.pending = (plan.duration > 0.).then_some((change, target.metrics, outgoing));
        self.decision = None;
        self.stack.present(screen, target.generation, target.metrics, push, plan);
        self.shown(previous, plan, animated, stage.width);
        self.retire_detached(screen);
    }

    fn back(&mut self, stage: StageGeometry, style: Style, animated: bool, forced: bool) -> bool {
        if self.stack.order.locked() {
            return false;
        }
        let Some(&leaving) = self.stack.order.screens().last() else { return false };
        let outcome = self.stack.order.apply(Command::Back {
            style,
            animated,
            default_empty: self.default_empty(),
            main: self.main,
            always: self.always,
            forced,
        });
        if outcome.empty_back {
            self.notify(self.stack.order.displayed(), "empty");
            return false;
        }
        self.notify(leaving, "removed");
        self.show(stage, outcome.show, outcome.style == Style::Push, outcome.style != Style::None);
        self.forget(leaving);
        true
    }

    fn swipe_plan(&self, stage: StageGeometry) -> Option<SwipeBackPlan> {
        let previous = self.stack.order.previous()?;
        Some(SwipeBackPlan::new(
            stage,
            self.active().metrics,
            self.screens[&previous].metrics,
            self.section.and_then(|(_, shift)| shift),
        ))
    }

    fn swipe(
        &mut self,
        stage: StageGeometry,
        tracker: SwipeTracker,
        claimed: bool,
        animated: bool,
        defer: bool,
        phases: &mut Vec<u8>,
    ) -> bool {
        let phase = nav::write_phase(tracker.phase);
        let mut command = 0;
        let mut answer = false;
        loop {
            command = nav::navigate(tracker.direction == Direction::Back, phase, command, answer);
            match command {
                0 => return tracker.phase != SwipePhase::Began,
                1 => answer = self.stack.moving(),
                2 => answer = self.covered,
                3 => answer = claimed,
                4 => {
                    self.announce(phase);
                    phases.push(phase);
                }
                5 => {
                    answer =
                        self.stack.order.previous().is_some() && !self.active().disabled && !self.stack.order.locked()
                }
                6 => {
                    let Some(previous) = self.stack.order.previous() else { return false };
                    let x = stage.retreat(self.active().metrics.full_slide, Some(0.));
                    let page = &self.screens[&previous];
                    self.stack.begin_swipe(tracker, previous, page.generation, page.metrics, x);
                    return true;
                }
                7 | 12 => {
                    let Some(plan) = self.swipe_plan(stage) else { return false };
                    if command == 7 {
                        self.stack.track(tracker, plan);
                    } else {
                        let duration = self.section.map_or_else(|| stage.scaled(self.base), |(duration, _)| duration);
                        self.stack.cancel(plan, if animated { duration } else { 0. });
                    }
                }
                8 if defer && !self.covered => {
                    self.serial += 1;
                    self.decision = Some(self.serial);
                    phases.extend(self.serial.to_le_bytes());
                    return true;
                }
                8 => {
                    self.stack.order.apply(Command::Lock(false));
                }
                9 => {
                    self.back(stage, Style::Pop, true, true);
                }
                10 => answer = self.stack.gesture.is_some(),
                11 => {
                    self.swipe(stage, tracker.aborted(), false, false, false, phases);
                }
                _ => return false,
            }
        }
    }

    fn handle(&mut self, surface: Surface, stage: StageGeometry, args: &[Input<'_>]) -> Option<Vec<u8>> {
        use Input::{Bool, Text};
        let locked = self.stack.order.locked();
        let order = self.stack.order.screens();
        let depth = order.len() as isize;
        let displayed = self.stack.order.displayed();
        let mut result = vec![0];
        if let [Text("completion")] = args {
            return self.turns.reply();
        }
        let staging = depth > 0 && order.last() != Some(&displayed);
        if depth == 0
            && !matches!(args.first(), Some(Text("setRoot")) if self.events.is_some())
            && !matches!(
                args.first(),
                Some(Text("insert" | "push" | "header" | "hide" | "columns" | "covered" | "headerMotion" | "section"))
            )
            || staging && self.detached.is_none() && matches!(args.first(), Some(Text("scroll" | "removeFromStack")))
        {
            return Some(result);
        }
        let swiping = self.stack.gesture.is_some();
        let taken = match *args {
            [Text("push"), ref page @ ..] => self.push_screen(stage, self.opening(page, true)?)?,
            [Text("insert"), id, generation, index, ref extra @ ..] if !locked => {
                let (id, index) = (integer(id)?, integer::<isize>(index)?);
                let existing = order.contains(&id);
                let append = index == depth && !existing && (depth == 0 || id != self.root);
                let interior = !staging
                    && id != self.root
                    && id != displayed
                    && index > 0
                    && index < depth - isize::from(existing);
                if id == 0 || !(append || interior) {
                    return Some(result);
                }
                let screen = Screen::page(generation, extra)?.0;
                if id == displayed && self.screens.get(&id).is_some_and(|s| s.generation != screen.generation) {
                    return Some(result);
                }
                if self.detached == Some(id) {
                    self.detached = None;
                }
                if depth == 0 && self.stack.layers().is_empty() {
                    self.first(id, screen);
                } else {
                    self.stack.order.apply(Command::Insert(id, index));
                    self.register(id, screen);
                }
                true
            }
            [Text("setRoot"), id, generation, ref extra @ ..] if !locked => {
                let id = integer(id)?;
                let old = self.root;
                let displaced = order.first().copied().filter(|&first| first != id);
                if id == 0 || id == displayed && id != old {
                    return Some(result);
                }
                let (default, extra) = match extra {
                    [Bool(value), rest @ ..] => (*value, rest),
                    _ => (false, extra),
                };
                let screen = Screen::page(generation, extra)?.0;
                if default {
                    self.default_empty = (id, screen.generation);
                }
                self.register(id, screen);
                let showing_root = displayed == old || self.detached.is_some() && depth == 1;
                self.root = id;
                if let Some(first) = displaced {
                    self.invalidate_questions(first);
                    self.stack.order.apply(Command::Drop(first));
                }
                self.stack.order.apply(Command::Insert(id, 0));
                if showing_root {
                    self.show(stage, id, false, false);
                }
                if id != old {
                    self.forget(old);
                }
                if let Some(first) = displaced.filter(|&first| first != old) {
                    if first == displayed {
                        self.detached = Some(first);
                    } else {
                        self.forget(first);
                    }
                }
                true
            }
            [Text("columns"), leading, trailing] => {
                (self.leading, self.trailing) = (nonnegative(leading)?, nonnegative(trailing)?);
                self.dirty = true;
                return Some(Vec::new());
            }
            [Text("removeFromStack" | "removeUntil"), ..] if locked && self.events.is_none() => false,
            [Text("removeFromStack"), id, ref extra @ ..] => {
                let up_next = match extra {
                    [] => true,
                    [Bool(value)] => *value,
                    _ => return None,
                };
                let id = integer(id)?;
                if id != self.root
                    && self.stack.order.screens().iter().rev().take(2).any(|&page| page == id)
                    && let Some(swipe) = self.stack.gesture
                {
                    self.decision = None;
                    self.swipe(stage, swipe.aborted(), false, false, false, &mut Vec::new());
                }
                let change = self.stack.order.apply(Command::Remove { screen: id, empty: self.root, up_next });
                if change.drop_after == 0 {
                    if change.show == 0 {
                        return Some(result);
                    }
                    self.removed(id, false);
                } else if change.show != 0 {
                    self.stack.order.apply(Command::Drop(id));
                }
                if change.show != 0 {
                    self.show(stage, change.show, false, false);
                }
                if change.drop_after != 0 {
                    self.removed(id, true);
                }
                if id == self.stack.order.displayed() {
                    self.detached = Some(id);
                } else {
                    self.forget(id);
                }
                true
            }
            [Text("removeUntil"), id] => {
                let id = integer::<u64>(id)?;
                let keep = self.stack.order.screens().iter().position(|&i| i == id).unwrap_or(0) + 1;
                self.truncate(stage, keep, false, true);
                true
            }
            [Text("removeAll")] => {
                self.decision = None;
                self.truncate(stage, 0, false, false);
                true
            }
            [Text("back"), ref extra @ ..] => {
                let (options, _) = Screen::default().options(extra, self.main, self.always)?;
                self.back(stage, options.requested.unwrap_or(Style::Pop), options.animated, false)
            }
            [Text("root")] => {
                if nav::target(true, false, 0, false, depth, locked, displayed == self.root) != -2 {
                    return Some(result);
                }
                self.to_root(stage, true);
                true
            }
            [Text("key")] => {
                let route = nav::key_route(locked, self.covered, depth);
                if !route.consumes && !route.forwards {
                    self.back(stage, Style::Pop, true, false);
                }
                route.consumes || (!route.forwards && route.pops)
            }
            [Text("header"), id, height] => {
                let id = integer(id)?;
                let height = nonnegative(height)?;
                self.header(0, (height > 0.).then_some((id, height, height)), self.reduced || surface.reduces_motion);
                return Some(Vec::new());
            }
            [Text("header"), Text(slot), id, height, real] => {
                let header = (integer(id)?, nonnegative(height)?, nonnegative(real)?);
                self.header(Header::slot(slot)?, Some(header), self.reduced || surface.reduces_motion);
                return Some(Vec::new());
            }
            [Text("hide"), Text(slot), ref extra @ ..] => {
                let slot = Header::slot(slot)?;
                let animated = match extra {
                    [] => true,
                    [Bool(value)] => *value,
                    _ => return None,
                };
                if !self.headers.iter().any(|h| h.slot == slot && !h.leaving) {
                    return Some(Vec::new());
                }
                self.snap_headers |= !animated;
                self.header(slot, None, !animated || self.reduced || surface.reduces_motion);
                return Some(Vec::new());
            }
            [Text("headerMotion"), duration, Text(curve)] => {
                (self.header_duration, self.header_curve) = (finite(duration)?.max(0.), curve_name(curve)?);
                return Some(Vec::new());
            }
            [Text("headerMotion"), Input::Null] => {
                (self.header_duration, self.header_curve) = (STANDARD_HEADER.0, STANDARD_HEADER.1.to_owned());
                return Some(Vec::new());
            }
            [Text("section"), duration, shift, Text(curve)] => {
                let shift = if matches!(shift, Input::Null) { None } else { Some(finite(shift)?.max(0.)) };
                (self.section, self.curve) = (Some((finite(duration)?.max(0.), shift)), curve_name(curve)?);
                return Some(Vec::new());
            }
            [Text("section"), Input::Null] => {
                self.section = None;
                self.curve = "spring".to_owned();
                return Some(Vec::new());
            }
            [Text("abort")] => {
                self.decision = None;
                self.stack.gesture.is_some_and(|t| self.swipe(stage, t.aborted(), false, false, false, &mut result))
            }
            [Text("leave"), ticket, Bool(allowed)] => {
                if self.decision != Some(integer(ticket)?) {
                    return Some(result);
                }
                self.decision = None;
                if allowed && !self.covered {
                    self.stack.order.apply(Command::Lock(false));
                    self.back(stage, Style::Pop, true, true)
                } else {
                    self.swipe(stage, self.stack.gesture?.aborted(), false, false, false, &mut result)
                }
            }
            [Text("covered"), Bool(value)] => {
                self.covered = value;
                if value && self.decision.take().is_some() {
                    self.swipe(stage, self.stack.gesture?.aborted(), false, false, false, &mut result);
                    self.reconcile(stage.width);
                    self.dirty = true;
                }
                return Some(Vec::new());
            }
            [Text("field"), window, page, generation, field] => {
                if integer::<u64>(window)? != self.window
                    || integer::<u64>(page)? != displayed
                    || integer::<u64>(generation)? != self.active().generation
                    || locked
                    || self.covered && matches!(field, Input::Null)
                {
                    return Some(Vec::new());
                }
                let saved = &mut self.screens.get_mut(&displayed)?.field;
                if let Input::Null = field {
                    return Some(saved.take().map(|id| id.to_le_bytes().to_vec()).unwrap_or_default());
                }
                *saved = Some(integer(field)?);
                return Some(vec![1]);
            }
            [Text("scroll"), phase, x, y, time, Bool(claimed), ref extra @ ..] => {
                if self.decision.is_some() {
                    return Some(result);
                }
                let defer = match extra {
                    [] => false,
                    [Input::Null] => true,
                    _ => return None,
                };
                let rtl = surface.right_to_left;
                let event = Scroll { phase: Phase(integer(phase)?), x: number(x)?, y: number(y)?, time: number(time)? };
                let tracker = if event.phase == Phase::BEGAN {
                    SwipeTracker::begin(event, true, rtl)
                } else {
                    self.stack
                        .gesture
                        .and_then(|t| t.advanced(Some(event), true, rtl, stage.width, !self.active().distance_only))
                };
                tracker.is_some_and(|t| self.swipe(stage, t, claimed, true, defer, &mut result))
            }
            _ => return None,
        };
        let changed = taken
            && (matches!(
                args.first(),
                Some(Text("push" | "insert" | "setRoot" | "root" | "removeAll" | "removeFromStack" | "removeUntil"))
            ) || self.stack.order.screens().len() != depth as usize);
        if changed {
            self.turns.begin();
        }
        if changed || swiping != self.stack.gesture.is_some() {
            self.reconcile(stage.width);
        }
        self.dirty |= taken;
        result[0] = u8::from(taken);
        Some(result)
    }

    fn tell<T>(&self, surface: Surface, work: impl FnOnce(Event<'_>) -> T) -> T {
        use Input::{Bool, Double, List, Record, Text};
        let layers = self.stack.layers();
        let width = surface.viewport.width;
        let mut rows = HeaderRows::default();
        let (height, overflow) = self.heights();
        let reduced = self.reduced || surface.reduces_motion || self.header_duration == 0.;
        let headers: Vec<_> = self
            .headers
            .iter()
            .map(|h| {
                let travel = if reduced { 0. } else { h.entry.unwrap_or_default() };
                let top = if h.leaving { travel - h.real } else { rows.add(h.height, h.real) };
                [
                    ("slot", Text(&h.name)),
                    ("extent", Double(h.real)),
                    ("height", Double(h.height)),
                    ("y", Double(top)),
                    ("leaving", Bool(h.leaving)),
                    ("entry", Double(travel)),
                ]
            })
            .collect();
        let header_records: Vec<_> = headers.iter().map(|h| Record(h)).collect();
        let names: Vec<_> = layers
            .iter()
            .map(|l| {
                let key = format!("{}:{}", l.screen, l.generation);
                let back = if l.screen == self.root { "" } else { "+" };
                (
                    format!("page:{key}"),
                    format!("bar:{key}{back}"),
                    format!("backdrop:{key}"),
                    l.underlay.then(|| format!("underlay:{key}")),
                )
            })
            .collect();
        let pages: Vec<_> = layers
            .iter()
            .zip(&names)
            .filter_map(|(layer, (slot, bar, backdrop, underlay))| {
                let (x, alpha) = layer.origin.unwrap_or((layer.x, layer.backdrop));
                let screen = self.screen(layer.screen, Some(layer.generation))?;
                let columns = nav::columns(
                    width,
                    self.leading,
                    self.trailing,
                    layer.metrics.keep_left,
                    surface.right_to_left,
                    screen.reserved.unwrap_or_default(),
                    screen.hosted.unwrap_or_default(),
                    screen.reserved.is_some(),
                    screen.hosted.is_some(),
                );
                let pinned = layer.tied || layer.exposed;
                let layout = nav::Layout {
                    width,
                    height: surface.viewport.height,
                    host: width,
                    inset: height,
                    left: layer.metrics.inset_left,
                    requested: layer.metrics.keep_left,
                    show: !self.resized,
                    resize: self.resized,
                    tied: self.resized && pinned,
                    bar: screen.bar.unwrap_or_default(),
                    ..screen.layout
                };
                let frame = layout.frame();
                let rect = frame.rect;
                let x = if layer.origin.is_none() && layer.slide == 0. && self.stack.gesture.is_none() && !pinned {
                    rect.x
                } else {
                    x
                };
                let stage = StageGeometry::new(width);
                let copy = layer.exposed
                    && layers.iter().any(|other| {
                        !other.exposed && (other.screen, other.generation) == (layer.screen, layer.generation)
                    });
                Some([
                    ("instance", Input::Int(layer.instance as i64)),
                    ("copy", Bool(copy)),
                    ("slot", Text(slot)),
                    ("underlay", underlay.as_deref().map_or(Input::Null, Text)),
                    ("width", Double(rect.width)),
                    ("height", Double(rect.height)),
                    ("y", Double(rect.y)),
                    ("behind", Bool(layout.behind)),
                    ("absorbs", Bool(layout.absorbs && !layout.behind)),
                    ("tied", Bool(layout.tied)),
                    ("offset", Double(frame.offset)),
                    ("leading", Double(columns.leading)),
                    ("content", Double((rect.width - columns.leading - columns.trailing).max(0.))),
                    ("bar", Text(bar)),
                    ("barHeight", screen.bar.map_or(Input::Null, Double)),
                    ("real", Bool(screen.real_bar)),
                    ("backdrop", Text(backdrop)),
                    ("x", Double(stage.page_x(x, rect.width, surface.right_to_left))),
                    ("opacity", Double(layer.opacity.into())),
                    ("alpha", Double(alpha.into())),
                    ("slide", Double(if layer.origin.is_some() { 0. } else { layer.slide })),
                    ("fade", Double(layer.fade)),
                    ("shade", Double(layer.shade)),
                ])
            })
            .collect();
        let records: Vec<_> = pages.iter().map(|p| Record(p)).collect();
        let kept = if layers.is_empty() { 0. } else { self.active().metrics.kept_left(width) };
        let columns =
            nav::columns(width, self.leading, self.trailing, kept, surface.right_to_left, 0., 0., false, false);
        let top: f64 = self.headers.iter().filter(|h| !h.leaving && h.slot != 2).map(|h| h.height).sum();
        let main = [0., top, width - self.leading - self.trailing, surface.viewport.height - top].map(Double);
        let view = [
            ("mainPage", List(&main)),
            ("headerDuration", Double(self.header_duration)),
            ("headerCurve", Text(&self.header_curve)),
            ("pages", List(&records)),
            ("turn", Input::Int(self.turns.number)),
            ("installation", Input::Int(self.installation)),
            ("headers", List(&header_records)),
            ("height", Double(height)),
            ("overflow", Double(overflow)),
            ("width", Double(width)),
            ("stageHeight", Double(surface.viewport.height)),
            ("headerX", Double(columns.header_x)),
            ("headerWidth", Double(columns.width)),
            ("curve", Text(&self.curve)),
            ("section", Bool(self.section.is_some())),
            ("reduced", Bool(reduced || self.snap_headers)),
        ];
        work(Event::Set(self.slot, Record(&view)))
    }
}

fn curve_name(curve: &str) -> Option<String> {
    let name = match curve {
        "easeInEaseOut" => "easeInOut",
        "easeOutCirc" => "cubic-bezier(0, 0.55, 0.45, 1)",
        "desktop" => "cubic-bezier(0.16, 0.72, 0.24, 1)",
        name => name,
    };
    if name != "spring" {
        loom_runtime::display::named_timing(name)?;
    }
    Some(name.to_owned())
}

fn finite(input: Input<'_>) -> Option<f64> {
    number(input).filter(|v| v.is_finite())
}

fn nonnegative(input: Input<'_>) -> Option<f64> {
    finite(input).filter(|v| *v >= 0.)
}

pub(super) fn request(live: &mut LivePage, args: &[Input<'_>]) -> Option<Vec<u8>> {
    if let [Input::Text("open"), window, root, generation, base, Input::Bool(reduced), ref extra @ ..] = *args {
        let doc = live.page.session().document();
        let index = |name| doc.slots.iter().position(|s| doc.constants.string(s.name) == Some(name));
        let root = integer(root)?;
        if root == 0 {
            return Some(vec![0]);
        }
        let (screen, policy) = Screen::page(generation, extra)?;
        let mut nav = Navigation {
            slot: SlotId(index("navigation")?.try_into().ok()?),
            reservation: SlotId(index("reserved")?.try_into().ok()?),
            tokens: index("tokens")?,
            window: integer(window)?,
            root,
            default_empty: (root, screen.generation),
            main: policy.main,
            always: policy.always,
            base: nonnegative(base)?,
            leading: 0.,
            trailing: 0.,
            reduced,
            stack: ScreenStack::new(root, screen.generation, screen.metrics),
            pending: None,
            screens: HashMap::from([(root, screen)]),
            headers: Vec::new(),
            installation: live.screen_stack.as_ref().map_or(0, |n| n.installation + 1),
            snap_headers: false,
            resized: false,
            header_duration: STANDARD_HEADER.0,
            header_curve: STANDARD_HEADER.1.to_owned(),
            section: None,
            curve: "spring".to_owned(),
            serial: live.screen_stack.as_ref().map_or(0, |n| n.serial),
            decision: None,
            detached: None,
            turns: Turns::default(),
            events: None,
            reserved: None,
            covered: false,
            dirty: true,
        };
        if let Some(mut old) = live.screen_stack.take() {
            old.release_previous();
            old.retire_detached(0);
            for id in old.stack.order.screens().to_vec() {
                old.forget(id);
            }
            old.forget(old.root);
            nav.turns = old.turns;
            nav.turns.retain(root, nav.active().generation);
            nav.turns.begin();
        }
        live.screen_stack = Some(Box::new(nav));
        return Some(Vec::new());
    }
    let nav = live.screen_stack.as_mut()?;
    let stage = geometry(live.page.session(), nav, live.surface);
    if let [Input::Text("action"), rest @ ..] = args {
        return nav.action(live.surface, stage, rest);
    }
    nav.handle(live.surface, stage, args)
}

fn geometry(session: &super::Session<'_>, nav: &Navigation, surface: Surface) -> StageGeometry {
    let values = session.values();
    let depth = values.lookup(session.state()[nav.tokens], "navigationDepth").ok().and_then(|v| values.integer(v));
    StageGeometry {
        leading: nav.leading,
        trailing: nav.trailing,
        ..NavigationMetrics::tokens(depth, None, None).stage(surface.viewport.width)
    }
}

pub(super) fn render(
    nav: &mut Navigation,
    live: &mut LivePage,
    surface: Surface,
    events: &[Event<'_>],
    scrolls: &[super::Scroll],
    output: Output,
) -> Option<Option<Vec<u8>>> {
    if nav.deadline().is_some_and(|due| due <= surface.now) {
        nav.present_waiting(geometry(live.page.session(), nav, surface))?;
    }
    if surface.reduces_motion != live.surface.reduces_motion {
        if surface.reduces_motion {
            nav.installation += 1;
            nav.headers.retain(|h| !h.leaving);
            for h in &mut nav.headers {
                h.entry = Some(0.);
            }
        }
        nav.dirty = true;
    }
    if surface.viewport != live.surface.viewport {
        nav.resized = nav.pending.is_none();
        nav.dirty = true;
    }
    if nav.pending.is_some()
        && let Some(events) = nav.events.as_mut()
    {
        events.slide_end = surface.now + nav.stack.displayed().slide;
    }
    if let Some((change, incoming, outgoing)) = nav.pending.take()
        && surface.viewport.width != live.surface.viewport.width
    {
        let stage = geometry(live.page.session(), nav, surface);
        nav.stack.resize_pending(Plan::new(stage, change, incoming, outgoing));
    }
    if surface.viewport.width != live.surface.viewport.width {
        if let Some(tracker) = nav.stack.gesture
            && let Some(plan) = nav.swipe_plan(geometry(live.page.session(), nav, surface))
        {
            nav.stack.track(tracker, plan);
        }
        nav.reconcile(surface.viewport.width);
    }
    let height = nav.heights();
    if nav.headers.iter().any(|h| h.entry.is_none()) {
        let (reserved, overflow) = height;
        let (shown, extra) = nav.reserved.unwrap_or_default();
        let layout = live.page.snapshot().ok()?.layout;
        let mut rows = HeaderRows::default();
        for h in &mut nav.headers {
            if !h.leaving {
                let top = rows.add(h.height, h.real);
                h.entry.get_or_insert(top + h.real - reserved - overflow + shown + extra);
            } else if h.entry.is_none() {
                h.entry = Some(
                    live.page
                        .named_instance(&format!("{}:entry", h.name))
                        .and_then(|i| layout.element(i as usize))
                        .map_or(0., |e| -layout.moving_offset_delta(e)[1]),
                );
            }
        }
    }
    if nav.stack.layers().iter().any(|l| l.origin.is_some()) {
        nav.tell(surface, |seed| perform_frame(live, surface, &[seed], &[], Output::Advance))?;
        nav.stack.seeded();
    }
    let animates = nav.header_duration > 0.
        && !nav.snap_headers
        && !nav.headers.is_empty()
        && !nav.reduced
        && !surface.reduces_motion;
    let shown = if animates && (nav.dirty || nav.reserved != Some(height)) {
        let layout = live.page.snapshot().ok()?.layout;
        let sample = |name| {
            let id = live.page.named_instance(name)?;
            Some(layout.implicit_offset_at(layout.element(id as usize)?, surface.now)[1])
        };
        (sample("rows")?, sample("overflow")?)
    } else {
        height
    };
    if shown == height && nav.headers.iter().any(|h| h.leaving) {
        let layout = live.page.snapshot().ok()?.layout;
        nav.headers.retain(|h| {
            if !h.leaving {
                return true;
            }
            let finished =
                live.page.named_instance(&h.name).and_then(|i| layout.element(i as usize)).is_none_or(|e| {
                    layout.implicit_offset_at(e, surface.now)[1] == h.entry.unwrap_or_default() - h.real
                });
            nav.dirty |= finished;
            !finished
        });
    }
    let draw = |nav: &mut Navigation, live: &mut LivePage, shown: (f64, f64), events: &[Event<'_>], scrolls: &[_]| {
        let reservation = [("height", Input::Double(shown.0)), ("overflow", Input::Double(shown.1))];
        let mut events = std::borrow::Cow::Borrowed(events);
        if nav.reserved != Some(shown) {
            nav.reserved = Some(shown);
            events.to_mut().push(Event::Set(nav.reservation, Input::Record(&reservation)));
        }
        if !nav.dirty && live.surface.right_to_left == surface.right_to_left {
            return perform_frame(live, surface, &events, scrolls, output);
        }
        nav.tell(surface, |target| {
            let mut events = events.into_owned();
            events.push(target);
            perform_frame(live, surface, &events, scrolls, output)
        })
    };
    let frame = draw(nav, live, shown, events, scrolls)?;
    nav.snap_headers = false;
    let layout = live.page.snapshot().ok()?.layout;
    let rows = layout.element(live.page.named_instance("rows")? as usize)?;
    let tree = &layout.layout.tree;
    let pages = tree.n(rows).laid;
    if let Some(((id, generation), x)) = nav.events.as_mut().and_then(|e| e.arrival.as_mut())
        && let Some(i) = nav.stack.layers().iter().position(|l| (l.screen, l.generation) == (*id, *generation))
    {
        *x = layout.implicit_offset_at(tree.id(pages, i), surface.now)[0];
    }
    let mut slides = (0..pages.len()).map(|i| tree.id(pages, i));
    let moving = nav.stack.moving();
    nav.dirty = nav.stack.finish(|| {
        let slide = slides.next();
        let children = slide.map(|e| tree.children(e)).unwrap_or_default();
        let body = children.last().copied();
        let backdrop = children.iter().rev().nth(1).copied();
        [slide, body, backdrop].map(|e| e.is_some_and(|e| layout.implicit_motion(e)))
    });
    if moving {
        nav.reconcile(surface.viewport.width);
    }
    let settled = shown != height
        && !layout.implicit_motion(rows)
        && !layout.implicit_motion(layout.element(live.page.named_instance("overflow")? as usize)?);
    if !layout.implicit_motion(rows) {
        nav.headers.retain(|h| {
            if !h.leaving {
                return true;
            }
            let running = live
                .page
                .named_instance(&h.name)
                .and_then(|i| layout.element(i as usize))
                .is_some_and(|e| layout.implicit_motion(e));
            nav.dirty |= !running;
            running
        });
    }
    let frame = if nav.dirty || settled {
        let updated = draw(nav, live, if settled { height } else { shown }, &[], &[])?;
        nav.dirty = false;
        updated.or(frame)
    } else {
        frame
    };
    if !nav.stack.moving() {
        nav.finish_turn(surface.now);
    }
    Some(frame)
}
